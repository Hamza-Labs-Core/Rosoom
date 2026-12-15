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
        ensure!(t.text.len() <= 4096 && t.bounds.h > 0., "invalid text box");
        let mut lines = vec![];
        for paragraph in t.text.split('\n') {
            let spans = [Span {
                range: 0..paragraph.len(),
                style: Style {
                    size: t.size,
                    ..Default::default()
                },
            }];
            lines.extend(
                nosos_text::layout(
                    paragraph,
                    &spans,
                    Options {
                        width: t.bounds.w,
                        rtl: t.rtl,
                        ..Default::default()
                    },
                )
                .map_err(anyhow::Error::msg)?,
            );
            ensure!(lines.len() <= 512, "line limit");
        }
        let (cx, cy) = t.bounds.center();
        let leading = t.size * 1.3;
        let mut baseline = cy + t.size * 0.30 - (lines.len() as f32 - 1.) * leading * 0.5;
        let mut items = vec![];
        for line in lines {
            let mut path = PathBuilder::new();
            let left = cx - line.width / 2.;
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
