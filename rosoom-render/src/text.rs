// SPDX-License-Identifier: MPL-2.0
use super::*;
use nosos_text::ttf_parser::{GlyphId, OutlineBuilder};

/// Shared office text layout. Without `bundled-fonts`, register trusted font
/// bytes with [`FontRegistry::register`] before laying out labels.
pub struct LocalText;

/// How far a letter leans, for its height: a font without letters of its own
/// for italic text is slanted.
pub(crate) fn slant(t: &TextBox, glyph: &Glyph) -> f32 {
    let run = glyph.span.and_then(|i| t.runs.get(i));
    let italic = t.italic || run.is_some_and(|r| r.italic);
    let own = || glyph.font.try_face().is_none_or(|f| f.is_italic());
    if italic && !own() { 0.2 } else { 0. }
}

/// The color of a letter.
pub(crate) fn ink(t: &TextBox, glyph: &Glyph) -> Color {
    let run = glyph.span.and_then(|i| t.runs.get(i));
    let mut color = run.and_then(|r| r.color).unwrap_or(t.color);
    color[3] = t.color[3];
    color
}

/// The lines under a row of text, or under some of its words: from where to
/// where beside its left end, the size of the letters and the color.
pub(crate) fn underlines(t: &TextBox, line: &Line) -> Vec<(f32, f32, f32, Color)> {
    if t.underline {
        let color = line.glyphs.last().map_or(t.color, |g| ink(t, g));
        let whole = (0., line.width, t.size, color);
        return Vec::from_iter((line.width > 0.).then_some(whole));
    }
    let mut under: Vec<(f32, f32, f32, Color)> = Vec::new();
    for glyph in &line.glyphs {
        let run = glyph.span.and_then(|i| t.runs.get(i));
        if !run.is_some_and(|r| r.underline) {
            continue;
        }
        let color = ink(t, glyph);
        let (from, to) = (glyph.x, glyph.x + glyph.advance);
        match under.last_mut() {
            Some((_, end, size, c))
                if (*end - from).abs() < 0.5 && *size == glyph.size && *c == color =>
            {
                *end = to;
            }
            _ => under.push((from, to, glyph.size, color)),
        }
    }
    under
}

// Font outlines are y-up in font units. Map them directly to the page baseline.
struct Outline<'a> {
    path: &'a mut PathBuilder,
    x: f32,
    y: f32,
    scale: f32,
    /// For a font without letters of its own for italic text.
    slant: f32,
}
impl Outline<'_> {
    fn x(&self, x: f32, y: f32) -> f32 {
        self.x + (x + y * self.slant) * self.scale
    }
}
impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.x(x, y), self.y - y * self.scale)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.x(x, y), self.y - y * self.scale)
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.path.quad_to(
            self.x(a, b),
            self.y - b * self.scale,
            self.x(x, y),
            self.y - y * self.scale,
        )
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.path.cubic_to(
            self.x(a, b),
            self.y - b * self.scale,
            self.x(c, d),
            self.y - d * self.scale,
            self.x(x, y),
            self.y - y * self.scale,
        )
    }
    fn close(&mut self) {
        self.path.close()
    }
}
impl TextEngine for LocalText {
    fn layout(&self, t: &TextBox) -> Result<Vec<Item>> {
        let lines = t.shaped_lines()?;
        let b = t.content_box();
        let cx = b.center().0;
        let sizes = t.line_sizes(&lines);
        let mut baseline = t.first_baseline(&sizes);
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
            let mut now = t.color;
            let under = underlines(t, &line);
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
                let color = ink(t, &glyph);
                if color != now {
                    flush(&mut path, now);
                    now = color;
                }
                let face = glyph.font.try_face().context("no fonts registered")?;
                let mut outline = Outline {
                    slant: slant(t, &glyph),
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
                    flush(&mut path, now)
                }
            }
            flush(&mut path, now);
            for (from, to, size, color) in under {
                let y = baseline + size * 0.1;
                path.move_to(left + from, y);
                path.line_to(left + to, y);
                path.line_to(left + to, y + size * 0.06);
                path.line_to(left + from, y + size * 0.06);
                path.close();
                flush(&mut path, color);
            }
            baseline += sizes.get(i + 1).copied().unwrap_or(t.size) * 1.3;
        }
        Ok(items)
    }
}
