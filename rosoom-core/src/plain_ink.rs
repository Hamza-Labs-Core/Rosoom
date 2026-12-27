// SPDX-License-Identifier: MPL-2.0
//! Letters whose file names no colour. draw.io paints them black, which cannot
//! be read on a page that is dark itself. There they are white, as draw.io's
//! own are in its dark mode. Only what is shown changes, never the file.
use crate::{
    Color, Fill, FillRule, Item, Page, Shape, Transform,
    picture::{contrast, over},
};
use std::collections::HashMap;
use usvg::tiny_skia_path::{PathSegment, Point, Rect};

pub(crate) const BLACK: Color = [0, 0, 0, 255];
const WHITE: Color = [255; 4];
/// What small letters need. White has it wherever black does not.
const TEXT_RATIO: f64 = 4.5;

/// The colour of a page that black letters cannot be read on.
pub(crate) fn dark_paper(background: Option<Color>) -> Option<Color> {
    let paper = over(background?, WHITE);
    (contrast(BLACK, paper) < TEXT_RATIO).then_some(paper)
}

/// Black or white, whichever can be read there, as clear as the ink was.
pub(crate) fn ink_on(ink: Color, under: Color) -> Color {
    if contrast(BLACK, under) < TEXT_RATIO {
        [255, 255, 255, ink[3]]
    } else {
        ink
    }
}

/// Give these letters the colour they are shown in. On a dark page it says which
/// one the first letters of each item have, by the place of the item.
pub(crate) fn settle(page: &mut Page) -> Vec<(usize, Color)> {
    let mut under = dark_paper(page.background).map(Under::new);
    let mut found = Vec::new();
    for (i, item) in page.items.iter_mut().enumerate() {
        let mut first = None;
        walk(item, Transform::identity(), &mut under, &mut first);
        found.extend(first.map(|color| (i, color)));
    }
    found
}

/// Something that was painted, with the way from the page back to it.
struct Cover<'a> {
    bounds: Rect,
    back: Transform,
    /// None for a picture, which has no one colour.
    fill: Option<(&'a Shape, Color)>,
}

impl Cover<'_> {
    fn holds(&self, mut at: Point) -> bool {
        self.back.map_point(&mut at);
        let b = self.bounds;
        (b.left()..=b.right()).contains(&at.x)
            && (b.top()..=b.bottom()).contains(&at.y)
            && self.fill.is_none_or(|(shape, _)| inside(shape, at))
    }
}

/// The page is looked at in squares of this size.
const SQUARE: f32 = 128.;
/// What takes more squares than this is looked at everywhere.
const MOST_SQUARES: i64 = 64;

/// What was painted so far on a dark page. A place is asked for once per label
/// and frame, so only what is near it is looked at.
struct Under<'a> {
    paper: Color,
    covers: Vec<Cover<'a>>,
    near: HashMap<(i64, i64), Vec<usize>, crate::edit::ById>,
    wide: Vec<usize>,
}

fn square(x: f32, y: f32) -> (i64, i64) {
    let part = |v: f32| (v / SQUARE).floor().clamp(-1e9, 1e9) as i64;
    (part(x), part(y))
}

impl<'a> Under<'a> {
    fn new(paper: Color) -> Self {
        Self {
            paper,
            covers: Vec::new(),
            near: HashMap::default(),
            wide: Vec::new(),
        }
    }

    fn add(&mut self, bounds: Rect, at: Transform, fill: Option<(&'a Shape, Color)>) {
        let (Some(back), Some(seen)) = (at.invert(), bounds.transform(at)) else {
            return;
        };
        let index = self.covers.len();
        self.covers.push(Cover { bounds, back, fill });
        let (left, top) = square(seen.left(), seen.top());
        let (right, bottom) = square(seen.right(), seen.bottom());
        if (right - left + 1).saturating_mul(bottom - top + 1) > MOST_SQUARES {
            return self.wide.push(index);
        }
        for x in left..=right {
            for y in top..=bottom {
                self.near.entry((x, y)).or_default().push(index);
            }
        }
    }

    /// The colour of a place. None on a picture.
    fn at(&self, at: Point) -> Option<Color> {
        let near = self.near.get(&square(at.x, at.y));
        let mut near = near.map_or(&[][..], Vec::as_slice);
        let mut wide = self.wide.as_slice();
        let mut seen = Vec::new();
        // From the top one down.
        while let Some(&index) = near.last().max(wide.last()) {
            let list = if near.last() == Some(&index) {
                &mut near
            } else {
                &mut wide
            };
            let all = *list;
            *list = &all[..all.len() - 1];
            let cover = &self.covers[index];
            if cover.holds(at) {
                let (_, fill) = cover.fill?;
                seen.push(fill);
                if fill[3] == 255 {
                    break;
                }
            }
        }
        Some(seen.iter().rev().fold(self.paper, |p, f| over(*f, p)))
    }
}

/// Whether a place is in the outline of a shape, not only in its box.
fn inside(shape: &Shape, at: Point) -> bool {
    // How often a line to the right of the place meets the outline.
    let mut turns = 0;
    let mut leg = |a: Point, b: Point| {
        if (a.y <= at.y) != (b.y <= at.y) && a.x + (at.y - a.y) / (b.y - a.y) * (b.x - a.x) > at.x {
            turns += if b.y > a.y { 1 } else { -1 };
        }
    };
    let (mut start, mut last) = (Point::zero(), Point::zero());
    for segment in shape.path.segments() {
        let ends = match segment {
            PathSegment::MoveTo(p) => {
                leg(last, start);
                (start, last) = (p, p);
                continue;
            }
            PathSegment::LineTo(p) => {
                leg(last, p);
                last = p;
                continue;
            }
            PathSegment::Close => {
                leg(last, start);
                last = start;
                continue;
            }
            // The same curve with four points.
            PathSegment::QuadTo(b, c) => {
                let near = |p: Point| {
                    Point::from_xy(p.x + (b.x - p.x) * 2. / 3., p.y + (b.y - p.y) * 2. / 3.)
                };
                [last, near(last), near(c), c]
            }
            PathSegment::CubicTo(b, c, d) => [last, b, c, d],
        };
        // A curve is between its points, so this one is above or below the place.
        if ends.iter().all(|p| p.y <= at.y) || ends.iter().all(|p| p.y > at.y) {
            last = ends[3];
            continue;
        }
        for step in 1..=8u8 {
            let t = f32::from(step) / 8.;
            let u = 1. - t;
            let parts = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
            let mut to = Point::zero();
            for (end, part) in ends.iter().zip(parts) {
                to.x += end.x * part;
                to.y += end.y * part;
            }
            leg(last, to);
            last = to;
        }
    }
    leg(last, start);
    match shape.rule {
        FillRule::Winding => turns != 0,
        FillRule::EvenOdd => turns % 2 != 0,
    }
}

/// One colour for a fill. None for a picture.
fn tone(fill: &Fill) -> Option<Color> {
    match fill {
        Fill::Solid(c) => Some(*c),
        Fill::Linear { stops, .. } | Fill::Radial { stops, .. } => {
            let count = stops.len().max(1) as u32;
            Some(std::array::from_fn(|i| {
                (stops.iter().map(|(_, c)| u32::from(c[i])).sum::<u32>() / count) as u8
            }))
        }
        Fill::Hatch {
            foreground,
            background,
            tile,
        } => Some(crate::hatch::mean(*foreground, *background, tile)),
        Fill::Image { .. } | Fill::Photo(_) => None,
    }
}

fn walk<'a>(
    item: &'a mut Item,
    at: Transform,
    under: &mut Option<Under<'a>>,
    first: &mut Option<Color>,
) {
    match item {
        Item::Shape(shape) => {
            let shape: &Shape = shape;
            if let (Some(under), Some(fill)) = (under, &shape.fill) {
                let color = tone(fill);
                if color.is_none_or(|c| c[3] > 0) {
                    under.add(shape.path.bounds(), at, color.map(|c| (shape, c)));
                }
            }
        }
        Item::Text(text) if text.plain_ink => {
            text.plain_ink = false;
            if let Some(under) = under {
                let (x, y) = text.letters_middle();
                let mut middle = Point::from_xy(x, y);
                at.map_point(&mut middle);
                // On a picture they stay black, as in draw.io.
                if let Some(color) = under.at(middle) {
                    text.color = ink_on(text.color, color);
                }
                first.get_or_insert(text.color);
            }
        }
        Item::Group {
            transform, items, ..
        } => {
            for item in items {
                walk(item, at.pre_concat(*transform), under, first);
            }
        }
        Item::Svg(tree) => {
            let size = tree.size();
            let bounds = Rect::from_xywh(0., 0., size.width(), size.height());
            if let (Some(under), Some(bounds)) = (under, bounds) {
                under.add(bounds, at, None);
            }
        }
        Item::Placeholder { bounds: b, .. } => {
            let bounds = Rect::from_xywh(b.x, b.y, b.w, b.h);
            if let (Some(under), Some(bounds)) = (under, bounds) {
                under.add(bounds, at, None);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PathBuilder, PresetPathFill};

    /// Every frame of a drag asks for every label. Each looks at what is near
    /// it, however much there is on the page.
    #[test]
    fn a_label_looks_only_at_what_is_near_it() {
        let shapes: Vec<_> = (0..5000u16)
            .map(|i| {
                let (x, y) = (f32::from(i % 50) * 75., f32::from(i / 50) * 50.);
                Shape {
                    role: PresetPathFill::Normal,
                    rule: FillRule::Winding,
                    path: PathBuilder::from_rect(Rect::from_xywh(x, y, 64., 36.).unwrap()),
                    fill: Some(Fill::Solid([255; 4])),
                    stroke: None,
                }
            })
            .collect();
        let mut under = Under::new(BLACK);
        for shape in &shapes {
            under.add(
                shape.path.bounds(),
                Transform::identity(),
                Some((shape, WHITE)),
            );
        }
        assert!(under.wide.is_empty());
        let most = under.near.values().map(Vec::len).max();
        assert!(most.is_some_and(|most| most <= 20), "{most:?}");
        assert_eq!(under.at(Point::from_xy(80., 60.)), Some(WHITE));
        assert_eq!(under.at(Point::from_xy(70., 60.)), Some(BLACK));
    }
}
