// SPDX-License-Identifier: MPL-2.0
//! Draw again only what an edit changed, for showing it while it is dragged.
use super::*;

/// More pieces than this are shown as one box around them.
const PIECES: usize = 1024;
/// A slanted line is covered by boxes of about this size.
const PIECE: f32 = 48.;

/// How far the ends of a connector and their heads reach at most from its
/// line. The longest heads, two blocks and a circle, are twice their size.
fn head_reach(s: &Stroke) -> f32 {
    let size = |size: Option<f32>| size.unwrap_or(s.arrow_size * s.width);
    let head = size(s.start_size).max(size(s.end_size)).max(6. * s.width);
    head.max(12.) * 2.5 + s.width * 8. + 12.
}

/// The places of the heads of a connector, from the heads themselves: their
/// size, kind and distance from the end all count.
fn heads(points: &[(f32, f32)], stroke: &Stroke, out: &mut Vec<sk::Rect>) -> Option<()> {
    let plain;
    let stroke = if stroke.dash.is_empty() {
        stroke
    } else {
        // The dashes are of no matter here.
        plain = Stroke {
            dash: Default::default(),
            ..stroke.clone()
        };
        &plain
    };
    let built = cached_build_connector(points, stroke, None, 1).ok()?;
    let filled = built.head_blanks.iter().flatten().chain(&built.head_fills);
    out.extend(filled.filter_map(|p| grown(p.bounds(), 2.)));
    // Their corners may be sharp, up to four times half the line.
    let line = built.head_stroke_width * 2. + 2.;
    out.extend(
        built
            .head_strokes
            .iter()
            .filter_map(|p| grown(p.bounds(), line)),
    );
    Some(())
}

/// How far a connector reaches from its line.
fn shaft_reach(s: &Stroke) -> f32 {
    2. * s.body_width() + s.width * s.miter.clamp(2., 32.) / 2. + s.jump.map_or(0., |j| j.size) + 2.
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

/// A box with all of a placeholder: half of its border is outside of it.
pub(super) fn placeholder_reach(bounds: Box2) -> Option<sk::Rect> {
    let border = preset("rect", bounds, &[]).ok()?;
    let by = border.iter().filter_map(|s| s.stroke.as_ref());
    grown(box_rect(bounds)?, by.map(shaft_reach).fold(0., f32::max))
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
        Item::Placeholder { bounds, .. } => placeholder_reach(*bounds),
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
    let by = shaft_reach(stroke);
    let ends = [points.first(), points.last()].into_iter().flatten();
    if heads(points, stroke, out).is_some() {
        out.extend(ends.filter_map(|end| around(&[*end], by)));
    } else {
        out.extend(ends.filter_map(|end| around(&[*end], head_reach(stroke))));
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
    beside: bool,
}

impl<'a> Parts<'a> {
    pub fn of(page: &'a Page) -> Self {
        let items = page.items.iter();
        Self {
            page,
            reach: items.map(|i| reach(i, Transform::identity(), 0)).collect(),
            beside: false,
        }
    }

    /// For a picture that [`render_tile`] draws, one of several side by side.
    pub fn beside_others(self, beside: bool) -> Self {
        Self { beside, ..self }
    }

    /// The pixels that [`render_whole`] gives in some `places` of a picture of
    /// the page at `scale`. The picture and the places are given by their left
    /// and top, in pixels of the page, and their size. Outside of the places
    /// the returned picture is not complete.
    ///
    /// A place is not drawn on a canvas of its own. Edges are cut where a
    /// canvas ends and rounded there again, so a slanted line would come out a
    /// little different on both sides, and a thin one up to a pixel aside. On
    /// the canvas of the whole picture the pixels are the same ones.
    ///
    /// The shadows of a Visio page are the one exception. All of a picture
    /// share a store of work, and those for which nothing is left are not
    /// drawn. A part has the same store for fewer shadows. So on a page with
    /// more shadows than the whole picture has work for, a part can show one
    /// that the whole picture leaves out, and so can one of several pictures
    /// side by side. As long as all of them fit, the pixels are the same.
    pub fn draw(
        &self,
        (left, top, w, h): (i32, i32, u32, u32),
        places: &[(i32, i32, u32, u32)],
        scale: f32,
        text: &dyn TextEngine,
    ) -> Result<Pixmap> {
        ensure!(scale.is_finite() && scale > 0., "invalid scale");
        // Thin lines are moved to whole pixels, so look a little further.
        let area = |&(left, top, w, h): &(i32, i32, u32, u32)| {
            sk::Rect::from_ltrb(
                (left as f32 - 3.) / scale,
                (top as f32 - 3.) / scale,
                (left as f32 + w as f32 + 3.) / scale,
                (top as f32 + h as f32 + 3.) / scale,
            )
        };
        let areas: Option<Vec<_>> = places.iter().map(area).collect();
        let areas = areas.context("invalid part")?;
        let all = areas.iter().copied();
        let all = all.reduce(|a, b| a.join(&b).unwrap_or(a));
        let touch = |r: &sk::Rect, area: &sk::Rect| {
            r.left() <= area.right()
                && r.right() >= area.left()
                && r.top() <= area.bottom()
                && r.bottom() >= area.top()
        };
        let meets = |r: &sk::Rect| {
            all.is_some_and(|all| touch(r, &all)) && areas.iter().any(|area| touch(r, area))
        };
        let mut part = Page::new(&self.page.name, self.page.width, self.page.height);
        part.background = self.page.background;
        let items = self.page.items.iter().zip(&self.reach);
        part.items = items
            .filter(|(_, r)| r.as_ref().is_some_and(meets))
            .map(|(item, _)| item.clone())
            .collect();
        let at = |left: i32, top: i32| {
            Transform::from_row(scale, 0., 0., scale, -(left as f32), -(top as f32))
        };
        if self.beside {
            // Such a picture is the same on every canvas, so take a small one.
            let mut whole = Pixmap::new(w, h).context("empty canvas")?;
            let edge = |first: i32, from: i32, size: u32| {
                (i64::from(from) - i64::from(first)).clamp(0, i64::from(size)) as u32
            };
            let x = |v| edge(left, v, w);
            let y = |v| edge(top, v, h);
            let end = |v: i32, size: u32| v.saturating_add_unsigned(size);
            let l = places.iter().map(|p| x(p.0)).min().unwrap_or(0);
            let t = places.iter().map(|p| y(p.1)).min().unwrap_or(0);
            let r = places.iter().map(|p| x(end(p.0, p.2))).max().unwrap_or(0);
            let b = places.iter().map(|p| y(end(p.1, p.3))).max().unwrap_or(0);
            if r > l && b > t {
                let there = at(left + l as i32, top + t as i32);
                let small = render_tile(&part, r - l, b - t, there, text, &|| false, false)?;
                put_pixels(&small.pixmap, 0, &mut whole, (l, t));
            }
            return Ok(whole);
        }
        let there = at(left, top);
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

    /// The pixels of `places`, drawn alone, are exactly those of the page.
    fn same_as_whole(page: &Page, scale: f32, places: &[(i32, i32, u32, u32)], what: &str) {
        let (left, top, w, h) = (12, 9, 1300, 1000);
        let there = Transform::from_row(scale, 0., 0., scale, -(left as f32), -(top as f32));
        for beside in [false, true] {
            let whole = if beside {
                let tile = render_tile(page, w, h, there, &LocalText, &|| false, false);
                tile.unwrap().pixmap
            } else {
                render_whole(page, w, h, there, &LocalText, &|| false).unwrap()
            };
            let parts = Parts::of(page).beside_others(beside);
            let part = parts
                .draw((left, top, w, h), places, scale, &LocalText)
                .unwrap();
            for &(x0, y0, pw, ph) in places {
                for y in y0..y0 + ph as i32 {
                    for x in x0..x0 + pw as i32 {
                        let (x, y) = ((x - left) as u32, (y - top) as u32);
                        let (part, whole) = (part.pixel(x, y), whole.pixel(x, y));
                        assert_eq!(part, whole, "{what} at {x}, {y}, beside others: {beside}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_border_of_a_placeholder_is_covered() {
        let blank = |x: f32, y: f32| Item::Placeholder {
            bounds: Box2::new(x, y, 60., 40.),
            reference: "Blank".into(),
        };
        let (before, after) = (page(vec![blank(20., 20.)]), page(vec![blank(50.3, 45.7)]));
        let places = changed_places(&before, &after).unwrap();
        for scale in [5., 10.] {
            let there = Transform::from_scale(scale, scale);
            let shot =
                |p: &Page| render_whole(p, 1300, 1000, there, &LocalText, &|| false).unwrap();
            let (a, b) = (shot(&before), shot(&after));
            let mut differ = 0;
            for (i, (p, q)) in a.pixels().iter().zip(b.pixels()).enumerate() {
                if p != q {
                    differ += 1;
                    let at = (
                        ((i % 1300) as f32 + 0.5) / scale,
                        ((i / 1300) as f32 + 0.5) / scale,
                    );
                    assert!(
                        places.iter().any(|r| r.contains(at.0, at.1)),
                        "differs at {at:?}, {scale} pixels to a unit"
                    );
                }
            }
            assert!(differ > 500, "{scale}");
            // Only the border is left of the bounds and above them.
            let edge = (20. * scale) as i32;
            let what = format!("a placeholder at {scale}");
            let left = (edge - 7, edge + 30, 3, 40);
            let above = (edge + 30, edge - 7, 40, 3);
            same_as_whole(&before, scale, &[left], &what);
            same_as_whole(&before, scale, &[above], &what);
            // In a group that is seen through it is on a layer of its own.
            let through = page(vec![Item::Group {
                opacity: 0.5,
                transform: Transform::identity(),
                clip: None,
                items: before.items.clone(),
            }]);
            same_as_whole(&through, scale, &[left, above], &what);
            let shot = shot(&through);
            let border = shot.pixel(edge as u32 - 2, edge as u32 + 40).unwrap();
            let paper = shot.pixel(4, 4).unwrap();
            assert_ne!(border, paper, "the border in a group at {scale}");
        }
    }

    #[test]
    fn many_shadows_are_the_same_in_parts_and_in_the_whole() {
        let shadow = |i: usize| {
            let (column, row) = ((i % 40) as f32, (i / 40) as f32);
            let (x, y) = (20. + column * 21.3, 15. + row * 13.7);
            let layers = (0..4).map(|at| {
                let more = at as f32 * 1.5;
                let place = Box2::new(x - more, y - more, 24. + 2. * more, 16. + 2. * more);
                Item::Shape(Shape {
                    fill: Some(Fill::Solid([0, 0, 0, 40])),
                    stroke: None,
                    ..preset("rect", place, &[]).unwrap().remove(0)
                })
            });
            Item::Shadow(layers.collect())
        };
        let page = page((0..1_900).map(shadow).collect());
        // At the larger scale they take most of the work that there is.
        for scale in [1., 1.25] {
            let what = format!("shadows at {scale}");
            let some = [(268, 265, 128, 128), (524, 393, 128, 128)];
            same_as_whole(&page, scale, &some, &what);
            // One at the border of a shadow, where only its edge is.
            same_as_whole(&page, scale, &[(300, 300, 2, 90)], &what);
        }
    }

    #[test]
    fn a_part_has_the_pixels_of_the_whole() {
        for curve in [
            ConnectorCurve::Straight,
            ConnectorCurve::Rounded { radius: 12. },
            ConnectorCurve::Curved,
            ConnectorCurve::SmoothCubic,
        ] {
            for width in [0.5, 1., 3., 9.] {
                let mut item = line(&BENT, curve);
                if let Item::Connector { stroke, .. } = &mut item {
                    stroke.width = width;
                }
                let page = page(vec![item, line(&[(60., 20.), (700., 610.)], curve)]);
                for scale in [0.75, 1., 1.5] {
                    let what = format!("{curve:?} {width} at {scale}");
                    // One square alone, and some at once.
                    same_as_whole(&page, scale, &[(268, 265, 256, 256)], &what);
                    let some = [
                        (12, 9, 256, 256),
                        (524, 265, 256, 256),
                        (524, 521, 256, 256),
                    ];
                    same_as_whole(&page, scale, &some, &what);
                }
            }
        }
    }

    #[test]
    fn a_large_head_is_covered_across_the_border_of_a_square() {
        use rosoom_core::Arrow::*;
        for kind in [
            Triangle,
            DoubleBlock,
            Circle,
            CirclePlus,
            Diamond,
            Open,
            HalfCircle,
            ErZeroToMany,
        ] {
            for (size, width, space, sleek) in [
                (30., 1., 0., false),
                (30., 1., 25., false),
                (64., 6., 0., false),
                (30., 1., 25., true),
            ] {
                let head = |y: f32| Item::Connector {
                    points: vec![(40., y), (600., y + 90.)],
                    stroke: Stroke {
                        width,
                        color: [20, 60, 200, 255],
                        end_arrow: true,
                        end_kind: kind,
                        end_size: Some(size),
                        end_space: space,
                        start_arrow: true,
                        start_kind: kind,
                        start_size: Some(size),
                        start_space: space,
                        sleek,
                        ..Default::default()
                    },
                };
                let what = format!("{kind:?} {size} {width} {space} {sleek}");
                let (before, after) = (page(vec![head(200.)]), page(vec![head(330.)]));
                let places = changed_places(&before, &after).unwrap();
                let shot = |p: &Page| {
                    render_whole(p, 900, 700, Transform::identity(), &LocalText, &|| false).unwrap()
                };
                let (a, b) = (shot(&before), shot(&after));
                for (i, (p, q)) in a.pixels().iter().zip(b.pixels()).enumerate() {
                    let at = ((i % 900) as f32 + 0.5, (i / 900) as f32 + 0.5);
                    assert!(
                        p == q || places.iter().any(|r| r.contains(at.0, at.1)),
                        "{what} differs at {at:?}"
                    );
                }
                // The heads lie on both sides of 524 and of 265 or 521.
                for x in [12, 268, 524] {
                    for y in [9, 265, 521] {
                        same_as_whole(&after, 1., &[(x, y, 256, 256)], &what);
                    }
                }
            }
        }
    }
}
