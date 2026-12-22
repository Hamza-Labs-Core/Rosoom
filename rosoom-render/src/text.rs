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
impl TextEngine for LocalText {
    fn layout(&self, t: &TextBox) -> Result<Vec<Item>> {
        self.shape(t, None, &mut None)
    }
}
impl LocalText {
    fn shape(
        &self,
        t: &TextBox,
        probe: Option<Point>,
        hit: &mut Option<usize>,
    ) -> Result<Vec<Item>> {
        ensure!(t.size.is_finite() && t.size >= 1., "invalid text size");
        let [l, top, r, bottom] = t.insets;
        let b = Box2::new(
            t.bounds.x + l,
            t.bounds.y + top,
            t.bounds.w - l - r,
            t.bounds.h - top - bottom,
        );
        if b.w <= 0. || b.h <= 0. {
            return Ok(vec![]);
        }

        let source = &t.text[..t.text.floor_char_boundary(4096)];
        #[cfg(feature = "bundled-fonts")]
        if t.font.eq_ignore_ascii_case("Alexandria")
            || t.runs.iter().any(|r| {
                r.font
                    .as_deref()
                    .is_some_and(|v| v.eq_ignore_ascii_case("Alexandria"))
            })
        {
            nosos_text::register_alexandria(include_bytes!("../../assets/fonts/Alexandria.ttf"))?;
        }
        #[cfg(feature = "bundled-fonts")]
        let resolve = nosos_text::Font::resolve;
        #[cfg(not(feature = "bundled-fonts"))]
        let resolve = |font: &str, bold: bool, italic: bool| {
            if font.eq_ignore_ascii_case("Alexandria") {
                return nosos_text::FontRegistry::default().resolve(
                    font,
                    if bold { 700 } else { 400 },
                    italic,
                );
            }
            nosos_text::Font::resolve(font, bold, italic)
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
                max_lines: limit,
                width: if t.no_wrap { 100000. } else { b.w },
                eastern_digits: t.eastern_digits,
                rtl: t.rtl,
                ..Default::default()
            },
        )?;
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
        // A smaller subtitle must still clear the descenders of a larger
        // heading. Keep single-size paragraphs at their original leading.
        let steps: Vec<_> = sizes
            .windows(2)
            .map(|pair| pair[0].max(pair[1]) * 1.3)
            .collect();
        let extra = steps.iter().sum::<f32>();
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
                if let Some(p) = probe {
                    let start = left + glyph.x;
                    let end = start + glyph.advance;
                    let y = baseline + glyph.y;
                    if p.x >= start.min(end)
                        && p.x < start.max(end)
                        && p.y >= y - glyph.size
                        && p.y <= y + glyph.size * 0.25
                    {
                        *hit = glyph.span;
                        return Ok(vec![]);
                    }
                    continue;
                }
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
            baseline += steps.get(i).copied().unwrap_or_default();
        }
        Ok(items)
    }
}

/// Resolve an inline URL from the same visual glyph advances used for paint.
/// Whole-cell links remain available when there is no inline target.
pub fn hit_link(page: &Page, x: f32, y: f32) -> Option<&str> {
    fn visit<'a>(items: &'a [Item], p: Point, depth: u8, budget: &mut usize) -> Option<&'a str> {
        if depth > 32 {
            return None;
        }
        for item in items.iter().rev() {
            match item {
                Item::Text(t)
                    if t.bounds.contains(p.x, p.y) && t.runs.iter().any(|r| r.link.is_some()) =>
                {
                    *budget = budget.checked_sub(1)?;
                    let mut index = None;
                    if LocalText.shape(t, Some(p), &mut index).is_ok()
                        && let Some(i) = index
                        && let Some(url) = t.runs.get(i).and_then(|r| r.link.as_deref())
                    {
                        return Some(url);
                    }
                }
                Item::Group {
                    items,
                    transform,
                    opacity,
                    clip: None,
                } if *opacity > 0. => {
                    if let Some(inv) = transform.invert() {
                        let mut q = p;
                        inv.map_point(&mut q);
                        if let Some(url) = visit(items, q, depth + 1, budget) {
                            return Some(url);
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }
    visit(&page.items, Point::from_xy(x, y), 0, &mut 8).or_else(|| page.hit(x, y))
}
#[cfg(all(test, feature = "bundled-fonts"))]
mod tests {
    use super::*;
    #[test]
    fn inline_target_is_smaller_than_label_and_rotates() {
        let mut page = Page::new("", 200., 200.);
        let mut t = TextBox {
            bounds: Box2::new(0., 80., 200., 40.),
            ..Default::default()
        };
        label::rich(&mut t, "<a href='https://example.org'>Review</a>");
        page.items.push(Item::Group {
            transform: Transform::from_rotate_at(90., 100., 100.),
            opacity: 1.,
            clip: None,
            items: vec![Item::Text(t)],
        });
        assert_eq!(hit_link(&page, 100., 100.), Some("https://example.org"));
        assert_eq!(hit_link(&page, 100., 20.), None);
        assert_eq!(hit_link(&page, 130., 100.), None);
    }
}
