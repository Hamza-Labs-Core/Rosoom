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
        let leading = t.size * 1.3;
        let limit = (b.h / leading).ceil().clamp(1., 128.) as usize;
        let source = &t.text[..t.text.floor_char_boundary(4096)];
        let spans = [Span {
            range: 0..source.len(),
            style: Style {
                size: t.size,
                font: if t.font == "Alexandria" {
                    nosos_text::FontRegistry::default().resolve(
                        &t.font,
                        if t.bold { 700 } else { 400 },
                        t.italic,
                    )
                } else {
                    nosos_text::Font::resolve(&t.font, t.bold, t.italic)
                },
                ..Default::default()
            },
        }];
        let lines = nosos_text::layout(
            source,
            &spans,
            Options {
                max_lines: limit,
                width: b.w,
                eastern_digits: t.eastern_digits,
                rtl: t.rtl,
                ..Default::default()
            },
        )?;
        let (cx, cy) = b.center();
        let extra = (lines.len() as f32 - 1.) * leading;
        let mut baseline = match t.anchor {
            Anchor::Top => b.y + t.size,
            Anchor::Middle => cy + t.size * 0.30 - extra * 0.5,
            Anchor::Bottom => b.y + b.h - t.size * 0.25 - extra,
        };
        let mut items = vec![];
        for line in lines {
            let mut path = PathBuilder::new();
            let left = match t.align {
                Align::Left => b.x,
                Align::Center => cx - line.width / 2.,
                Align::Right => b.x + b.w - line.width,
            };
            // One path for a whole line keeps hundreds of edges active on each
            // scanline. Split at spaces, and inside very long words.
            let mut count = 0;
            let mut flush = |path: &mut PathBuilder| {
                if let Some(path) = std::mem::replace(path, PathBuilder::new()).finish() {
                    items.push(Item::Shape(Shape {
                        role: PresetPathFill::Normal,
                        rule: rosoom_core::FillRule::Winding,
                        path,
                        fill: Some(Fill::Solid(t.color)),
                        stroke: None,
                    }))
                }
            };
            for glyph in line.glyphs {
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
                    flush(&mut path)
                }
            }
            flush(&mut path);
            if t.underline && line.width > 0. {
                let y = baseline + t.size * 0.1;
                path.move_to(left, y);
                path.line_to(left + line.width, y);
                path.line_to(left + line.width, y + t.size * 0.06);
                path.line_to(left, y + t.size * 0.06);
                path.close();
                flush(&mut path);
            }
            baseline += leading;
        }
        Ok(items)
    }
}
