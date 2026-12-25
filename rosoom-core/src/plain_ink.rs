// SPDX-License-Identifier: MPL-2.0
//! Letters whose file names no colour. draw.io paints them black, which cannot
//! be read on a page that is dark itself. There they are white, as draw.io's
//! own are in its dark mode. Only what is shown changes, never the file.
use crate::{
    Color, Fill, Item, Page, Transform,
    picture::{contrast, over},
};
use usvg::tiny_skia_path::{Point, Rect};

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

/// Give these letters the colour they are shown in.
pub(crate) fn settle(page: &mut Page) {
    let mut under = dark_paper(page.background).map(|paper| Under {
        paper,
        fills: Vec::new(),
    });
    walk(&mut page.items, Transform::identity(), &mut under);
}

/// What was painted so far on a dark page.
struct Under {
    paper: Color,
    /// Each with the way from the page back to where its box is upright.
    fills: Vec<(Rect, Transform, Color)>,
}

impl Under {
    fn at(&self, at: Point) -> Color {
        let mut seen = Vec::new();
        for (b, back, fill) in self.fills.iter().rev() {
            let mut p = at;
            back.map_point(&mut p);
            if (b.left()..=b.right()).contains(&p.x) && (b.top()..=b.bottom()).contains(&p.y) {
                seen.push(*fill);
                if fill[3] == 255 {
                    break;
                }
            }
        }
        seen.iter().rev().fold(self.paper, |p, f| over(*f, p))
    }
}

/// One colour for a fill, if it has any.
fn tone(fill: &Fill) -> Option<Color> {
    match fill {
        Fill::Solid(c) => Some(*c),
        Fill::Linear { stops, .. } | Fill::Radial { stops, .. } if !stops.is_empty() => {
            let count = stops.len() as u32;
            Some(std::array::from_fn(|i| {
                (stops.iter().map(|(_, c)| u32::from(c[i])).sum::<u32>() / count) as u8
            }))
        }
        _ => None,
    }
}

fn walk(items: &mut [Item], at: Transform, under: &mut Option<Under>) {
    for item in items {
        match item {
            Item::Shape(shape) => {
                if let Some(under) = under
                    && let Some(fill) = shape.fill.as_ref().and_then(tone)
                    && fill[3] > 0
                    && let Some(back) = at.invert()
                {
                    under.fills.push((shape.path.bounds(), back, fill));
                }
            }
            Item::Text(text) if text.plain_ink => {
                text.plain_ink = false;
                if let Some(under) = under {
                    let (x, y) = text.bounds.center();
                    let mut middle = Point::from_xy(x, y);
                    at.map_point(&mut middle);
                    text.color = ink_on(text.color, under.at(middle));
                }
            }
            Item::Group {
                transform, items, ..
            } => walk(items, at.pre_concat(*transform), under),
            _ => {}
        }
    }
}
