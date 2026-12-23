// SPDX-License-Identifier: MPL-2.0
use super::*;
use nosos_text::{
    Options, Span, Style,
    ttf_parser::{GlyphId, OutlineBuilder},
};

/// Shared office text layout. Without `bundled-fonts`, register trusted font
/// bytes with [`FontRegistry::register`] before laying out labels.
pub struct LocalText;

// Font outlines are y-up in font units. Map them directly to the page baseline.
struct Outline<'a> {
    path: &'a mut PathBuilder,
    x: f32,
    y: f32,
    scale: f32,
}
impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path
            .move_to(self.x + x * self.scale, self.y - y * self.scale)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path
            .line_to(self.x + x * self.scale, self.y - y * self.scale)
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.path.quad_to(
            self.x + a * self.scale,
            self.y - b * self.scale,
            self.x + x * self.scale,
            self.y - y * self.scale,
        )
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.path.cubic_to(
            self.x + a * self.scale,
            self.y - b * self.scale,
            self.x + c * self.scale,
            self.y - d * self.scale,
            self.x + x * self.scale,
            self.y - y * self.scale,
        )
    }
    fn close(&mut self) {
        self.path.close()
    }
}
impl LocalText {
    /// True if a label lost content to the input limit or the line budget.
    pub fn is_truncated(&self, t: &TextBox) -> Result<bool> {
        let (_, lines) = Self::lines(t)?;
        Ok(t.text.len() > 4096
            || (!t.text.trim().is_empty() && lines.is_empty())
            || lines.iter().any(|line| line.truncated))
    }

    fn lines(t: &TextBox) -> Result<(Box2, Vec<nosos_text::Line>)> {
        ensure!(t.size.is_finite() && t.size >= 1., "invalid text size");
        let [l, top, r, bottom] = t.insets;
        let b = Box2::new(
            t.bounds.x + l,
            t.bounds.y + top,
            t.bounds.w - l - r,
            t.bounds.h - top - bottom,
        );
        if b.w <= 0. || b.h <= 0. {
            return Ok((b, vec![]));
        }
        let source = &t.text[..t.text.floor_char_boundary(4096)];
        let resolve = |font: &str, bold: bool, italic: bool| {
            if font == "Alexandria" {
                nosos_text::FontRegistry::default().resolve(
                    font,
                    if bold { 700 } else { 400 },
                    italic,
                )
            } else {
                nosos_text::Font::resolve(font, bold, italic)
            }
        };

        let mut spans = Vec::new();
        for r in t.runs.iter().take(132) {
            ensure!(source.get(r.range.clone()).is_some(), "invalid run");
            spans.push(Span {
                range: r.range.clone(),
                style: Style {
                    size: r.size.unwrap_or(t.size),
                    font: resolve(
                        r.font.as_deref().unwrap_or(&t.font),
                        t.bold || r.bold,
                        t.italic || r.italic,
                    ),
                    ..Default::default()
                },
            });
        }
        if spans.is_empty() {
            spans.push(Span {
                range: 0..source.len(),
                style: Style {
                    size: t.size,
                    font: resolve(&t.font, t.bold, t.italic),
                    ..Default::default()
                },
            })
        }
        // Measure a single word before wrapping it. Keep genuine long text
        // readable, but let a short caption fit without a one-letter line.
        if !t.no_wrap && !source.is_empty() && !source.contains(char::is_whitespace) {
            let natural = nosos_text::layout(
                source,
                &spans,
                Options {
                    max_lines: 1,
                    width: 100000.,
                    eastern_digits: t.eastern_digits,
                    rtl: t.rtl,
                    ..Default::default()
                },
            )?;
            if let Some(line) = natural.first()
                && line.width > b.w
                && line.width <= b.w * 1.35
            {
                for span in &mut spans {
                    span.style.size = (span.style.size * (b.w - 0.5).max(1.) / line.width).max(1.);
                }
            }
        }
        let smallest = spans
            .iter()
            .map(|s| s.style.size)
            .reduce(f32::min)
            .unwrap_or(t.size);
        let limit = (b.h / (smallest * 1.3)).ceil().clamp(1., 128.) as usize;
        let lines = nosos_text::layout(
            source,
            &spans,
            Options {
                max_lines: if t.ellipsize { 1 } else { limit },
                ellipsis: t.ellipsize,
                width: if t.no_wrap && !t.ellipsize {
                    100000.
                } else {
                    b.w
                },
                eastern_digits: t.eastern_digits,
                rtl: t.rtl,
                ..Default::default()
            },
        )?;
        Ok((b, lines))
    }
}

impl TextEngine for LocalText {
    fn layout(&self, t: &TextBox) -> Result<Vec<Item>> {
        let (b, lines) = Self::lines(t)?;

        let (cx, cy) = b.center();
        let sizes: Vec<_> = lines
            .iter()
            .map(|line| {
                line.glyphs
                    .iter()
                    .map(|g| g.size)
                    .reduce(f32::max)
                    .unwrap_or(t.size)
            })
            .collect();
        let first = sizes.first().copied().unwrap_or(t.size);
        let extra = sizes.iter().skip(1).sum::<f32>() * 1.3;
        let mut baseline = match t.anchor {
            Anchor::Top => b.y + first,
            Anchor::Middle => cy + first * 0.30 - extra * 0.5,
            Anchor::Bottom => b.y + b.h - sizes.last().copied().unwrap_or(t.size) * 0.25 - extra,
        };
        let mut items = vec![];
        for (i, line) in lines.into_iter().enumerate() {
            let mut path = PathBuilder::new();
            let left = match t.align {
                Align::Left => b.x,
                Align::Center => cx - line.width / 2.,
                Align::Right => b.x + b.w - line.width,
            };
            // One path for a whole line keeps hundreds of edges active on each
            // scanline. Split at spaces, and inside very long words.
            let mut count = 0;
            let mut ink = t.color;
            let mut flush = |path: &mut PathBuilder, color| {
                if let Some(path) = std::mem::replace(path, PathBuilder::new()).finish() {
                    items.push(Item::Shape(Shape {
                        role: PresetPathFill::Normal,
                        rule: rosoom_core::FillRule::Winding,
                        path,
                        fill: Some(Fill::Solid(color)),
                        stroke: None,
                    }))
                }
            };
            for glyph in line.glyphs {
                let mut color = glyph
                    .span
                    .and_then(|i| t.runs.get(i))
                    .and_then(|r| r.color)
                    .unwrap_or(t.color);
                color[3] = t.color[3];
                if color != ink {
                    flush(&mut path, ink);
                    ink = color;
                }
                let face = glyph.font.try_face().context("no fonts registered")?;
                let mut outline = Outline {
                    path: &mut path,
                    x: left + glyph.x,
                    y: baseline + glyph.y,
                    scale: glyph.size / f32::from(face.units_per_em()),
                };
                let space = face
                    .outline_glyph(GlyphId(glyph.id), &mut outline)
                    .is_none();
                count += 1;
                if count >= 48 || (space && count >= 8) {
                    count = 0;
                    flush(&mut path, ink)
                }
            }
            flush(&mut path, ink);
            if t.underline && line.width > 0. {
                let y = baseline + t.size * 0.1;
                path.move_to(left, y);
                path.line_to(left + line.width, y);
                path.line_to(left + line.width, y + t.size * 0.06);
                path.line_to(left, y + t.size * 0.06);
                path.close();
                flush(&mut path, ink);
            }
            baseline += sizes.get(i + 1).copied().unwrap_or(t.size) * 1.3;
        }
        Ok(items)
    }
}
