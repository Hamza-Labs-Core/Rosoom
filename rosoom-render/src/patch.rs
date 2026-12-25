// SPDX-License-Identifier: MPL-2.0
//! Draw again only what an edit changed, for showing it while it is dragged.
use super::*;

/// More pieces than this are shown as one box around them.
const PIECES: usize = 1024;
/// A slanted line is covered by boxes of about this size.
const PIECE: f32 = 48.;

/// How far the ends of a connector and their heads reach from its last points.
fn head_reach(s: &Stroke) -> f32 {
    let size = |size: Option<f32>| size.unwrap_or(s.arrow_size * s.width);
    let head = size(s.start_size).max(size(s.end_size)).max(6. * s.width);
    head.max(12.) * 1.5 + s.width * 2. + 4.
}

/// How far a connector reaches from its line.
fn shaft_reach(s: &Stroke) -> f32 {
    s.width * s.miter.clamp(2., 32.) / 2. + s.jump.map_or(0., |j| j.size) + 2.
}

fn grown(r: sk::Rect, by: f32) -> Option<sk::Rect> {
    sk::Rect::from_ltrb(r.left() - by, r.top() - by, r.right() + by, r.bottom() + by)
}

fn around(points: &[(f32, f32)], by: f32) -> Option<sk::Rect> {
    let (mut l, mut t) = (f32::INFINITY, f32::INFINITY);
    let (mut r, mut b) = (-l, -t);
    for &(x, y) in points {
        (l, t, r, b) = (l.min(x), t.min(y), r.max(x), b.max(y));
    }
    grown(sk::Rect::from_ltrb(l, t, r, b)?, by)
}

/// A box that holds all that an item paints, or None when it paints nothing.
fn reach(item: &Item, tr: Transform, depth: u8) -> Option<sk::Rect> {
    if depth > 64 {
        return None;
    }
    let all = |items: &[Item], tr: Transform| {
        let mut rects = items.iter().filter_map(|i| reach(i, tr, depth + 1));
        let first = rects.next()?;
        Some(rects.fold(first, |a, b| a.join(&b).unwrap_or(a)))
    };
    let own = match item {
        Item::Text(t) => box_rect(t.clip_box()),
        Item::Placeholder { bounds, .. } => box_rect(*bounds),
        Item::Svg(tree) => Some(tree.root().stroke_bounding_box()),
        Item::Shadow(items) => return all(items, tr),
        Item::Group {
            items, transform, ..
        } => return all(items, tr.pre_concat(*transform)),
        Item::Shape(s) => {
            let by = s.stroke.as_ref().map_or(0., shaft_reach);
            grown(s.path.bounds(), by)
        }
        // Every kind of curve stays within the points that make it.
        Item::Connector { points, stroke } => {
            around(points, head_reach(stroke).max(shaft_reach(stroke)))
        }
    };
    own?.transform(tr)
}

/// The places that an item covers. Those of a connector follow its line.
fn covers(item: &Item, out: &mut Vec<sk::Rect>) {
    let Item::Connector { points, stroke } = item else {
        out.extend(reach(item, Transform::identity(), 0));
        return;
    };
    let (by, head) = (shaft_reach(stroke), head_reach(stroke));
    for end in [points.first(), points.last()].into_iter().flatten() {
        out.extend(around(&[*end], head));
    }
    let line = arrow::drawn_points(points, stroke.curve);
    let mut from = 0;
    for i in 1..line.len() {
        // Short steps of a curve share a box.
        let part = &line[from..=i];
        let (w, h) = around(part, 0.).map_or((0., 0.), |r| (r.width(), r.height()));
        if i + 1 < line.len() && w.max(h) < PIECE {
            continue;
        }
        from = i;
        let [a, .., b] = *part else { continue };
        let steps = if part.len() == 2 && w.min(h) > 1. {
            (w.max(h) / PIECE).ceil().clamp(1., 1024.) as usize
        } else {
            out.extend(around(part, by));
            continue;
        };
        let at = |k: usize| {
            let t = k as f32 / steps as f32;
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        out.extend((0..steps).filter_map(|k| around(&[at(k), at(k + 1)], by)));
    }
}

/// Where two drawings of the same page differ, in page units. None when the
/// whole page has to be drawn again.
pub fn changed_places(before: &Page, after: &Page) -> Option<Vec<Box2>> {
    if (before.width, before.height, before.background)
        != (after.width, after.height, after.background)
    {
        return None;
    }
    let (a, b) = (&before.items[..], &after.items[..]);
    let mut out = Vec::new();
    if a.len() == b.len() {
        for (old, new) in a.iter().zip(b).filter(|(old, new)| old != new) {
            covers(old, &mut out);
            covers(new, &mut out);
        }
    } else {
        let first = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let (a, b) = (&a[first..], &b[first..]);
        let ends = a.iter().rev().zip(b.iter().rev());
        let last = ends.take_while(|(x, y)| x == y).count();
        for item in a[..a.len() - last].iter().chain(&b[..b.len() - last]) {
            covers(item, &mut out);
        }
    }
    if out.len() > PIECES {
        let whole = out.iter().copied().reduce(|a, b| a.join(&b).unwrap_or(a));
        out = whole.into_iter().collect();
    }
    let place = |r: sk::Rect| Box2::new(r.left(), r.top(), r.width(), r.height());
    Some(out.into_iter().map(place).collect())
}

/// A page of which parts are drawn. It knows where each item is, so that a
/// part takes only as much work as what lies in it.
pub struct Parts<'a> {
    page: &'a Page,
    reach: Vec<Option<sk::Rect>>,
}

impl<'a> Parts<'a> {
    pub fn of(page: &'a Page) -> Self {
        let items = page.items.iter();
        Self {
            page,
            reach: items.map(|i| reach(i, Transform::identity(), 0)).collect(),
        }
    }

    /// The pixels of one part of the page at `scale`, as [`render_whole`]
    /// draws them there. `left` and `top` are in pixels too.
    pub fn draw(
        &self,
        (left, top, w, h): (i32, i32, u32, u32),
        scale: f32,
        text: &dyn TextEngine,
    ) -> Result<Pixmap> {
        ensure!(scale.is_finite() && scale > 0., "invalid scale");
        // Thin lines are moved to whole pixels, so look a little further.
        let area = sk::Rect::from_ltrb(
            (left as f32 - 3.) / scale,
            (top as f32 - 3.) / scale,
            (left as f32 + w as f32 + 3.) / scale,
            (top as f32 + h as f32 + 3.) / scale,
        )
        .context("invalid part")?;
        let meets = |r: &sk::Rect| {
            r.left() <= area.right()
                && r.right() >= area.left()
                && r.top() <= area.bottom()
                && r.bottom() >= area.top()
        };
        let mut part = Page::new(&self.page.name, self.page.width, self.page.height);
        part.background = self.page.background;
        let items = self.page.items.iter().zip(&self.reach);
        part.items = items
            .filter(|(_, r)| r.as_ref().is_some_and(meets))
            .map(|(item, _)| item.clone())
            .collect();
        let there = Transform::from_row(scale, 0., 0., scale, -(left as f32), -(top as f32));
        render_whole(&part, w, h, there, text, &|| false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[(f32, f32)], curve: ConnectorCurve) -> Item {
        Item::Connector {
            points: points.to_vec(),
            stroke: Stroke {
                width: 3.,
                color: [20, 60, 200, 255],
                end_arrow: true,
                curve,
                ..Default::default()
            },
        }
    }

    fn page(items: Vec<Item>) -> Page {
        let mut page = Page::new("p", 900., 700.);
        page.items = items;
        page
    }

    const BENT: [(f32, f32); 4] = [(40., 60.), (400., 60.), (400., 500.), (820., 640.)];

    #[test]
    fn what_changed_is_covered_and_the_rest_is_not() {
        for curve in [
            ConnectorCurve::Straight,
            ConnectorCurve::Rounded { radius: 12. },
            ConnectorCurve::Curved,
            ConnectorCurve::SmoothCubic,
        ] {
            let mut moved = BENT;
            moved[2] = (430., 380.);
            let still = line(&[(60., 680.), (300., 620.)], curve);
            let before = page(vec![still.clone(), line(&BENT, curve)]);
            let after = page(vec![still, line(&moved, curve)]);
            let places = changed_places(&before, &after).unwrap();
            let there = Transform::from_scale(2., 2.);
            let shot =
                |p: &Page| render_whole(p, 1800, 1400, there, &LocalText, &|| false).unwrap();
            let (a, b) = (shot(&before), shot(&after));
            let mut differ = 0;
            for (i, (p, q)) in a.pixels().iter().zip(b.pixels()).enumerate() {
                if p != q {
                    differ += 1;
                    let at = ((i % 1800) as f32 / 2., (i / 1800) as f32 / 2.);
                    assert!(
                        places.iter().any(|r| r.contains(at.0, at.1)),
                        "{curve:?} differs at {at:?}"
                    );
                }
            }
            assert!(differ > 500, "{curve:?}");
            assert!(!places.iter().any(|r| r.contains(120., 660.)), "{curve:?}");
            // The empty side of the page is left alone.
            assert!(!places.iter().any(|r| r.contains(100., 400.)), "{curve:?}");
        }
        let one = page(vec![line(&BENT, ConnectorCurve::Curved)]);
        assert!(changed_places(&one, &one).unwrap().is_empty());
        let mut wide = one.clone();
        wide.width += 1.;
        assert!(changed_places(&one, &wide).is_none());
    }

    #[test]
    fn a_part_has_the_pixels_of_the_whole() {
        for curve in [
            ConnectorCurve::Rounded { radius: 12. },
            ConnectorCurve::Curved,
        ] {
            let page = page(vec![line(&BENT, curve)]);
            let there = Transform::from_scale(1.5, 1.5);
            let whole = render_whole(&page, 1350, 1050, there, &LocalText, &|| false).unwrap();
            let parts = Parts::of(&page);
            for top in (0..1050).step_by(210) {
                for left in (0..1350).step_by(270) {
                    let part = parts.draw((left, top, 270, 210), 1.5, &LocalText).unwrap();
                    for (i, p) in part.pixels().iter().enumerate() {
                        let (x, y) = (left as usize + i % 270, top as usize + i / 270);
                        let q = whole.pixels()[y * 1350 + x];
                        let near = |a: u8, b: u8| a.abs_diff(b) <= 4;
                        assert!(
                            near(p.alpha(), q.alpha())
                                && near(p.red(), q.red())
                                && near(p.blue(), q.blue()),
                            "{curve:?} at {x}, {y}: {p:?} is not {q:?}"
                        );
                    }
                }
            }
        }
    }
}
