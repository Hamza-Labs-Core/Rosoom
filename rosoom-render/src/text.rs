// SPDX-License-Identifier: MPL-2.0
use super::*;
use nosos_text::{
    Options, Span, Style,
    ttf_parser::{GlyphId, OutlineBuilder},
};

/// Shared office text layout with local, bundled typefaces.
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
        // Limit input before calling the paragraph shaper, even for one-character lines.
        let columns = (b.w / t.size * 4.).ceil().clamp(1., 4096.) as usize;
        let source = &t.text[..t.text.floor_char_boundary(4096)];
        let mut lines = vec![];
        for paragraph in source.split('\n') {
            if lines.len() >= limit {
                break;
            }
            let cap = (limit - lines.len()) * columns;
            let paragraph = &paragraph[..paragraph
                .char_indices()
                .nth(cap)
                .map_or(paragraph.len(), |(i, _)| i)];
            let spans = [Span {
                range: 0..paragraph.len(),
                style: Style {
                    size: t.size,
                    font: nosos_text::Font::resolve(&t.font, t.bold, t.italic),
                    ..Default::default()
                },
            }];
            lines.extend(
                nosos_text::layout(
                    paragraph,
                    &spans,
                    Options {
                        width: b.w,
                        eastern_digits: t.eastern_digits,
                        rtl: t.rtl,
                        ..Default::default()
                    },
                )
                .map_err(anyhow::Error::msg)?,
            );
            lines.truncate(limit);
        }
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
            for glyph in line.glyphs {
                let face = glyph.font.face();
                let mut outline = Outline {
                    path: &mut path,
                    x: left + glyph.x,
                    y: baseline + glyph.y,
                    scale: glyph.size / f32::from(face.units_per_em()),
                };
                face.outline_glyph(GlyphId(glyph.id), &mut outline);
            }
            if let Some(path) = path.finish() {
                items.push(Item::Shape(Shape {
                    role: PresetPathFill::Normal,
                    rule: rosoom_core::FillRule::Winding,
                    path,
                    fill: Some(Fill::Solid(t.color)),
                    stroke: None,
                }))
            }
            baseline += leading;
        }
        Ok(items)
    }
}
