// SPDX-License-Identifier: MPL-2.0
//! Pictures that are shown side by side have to go on in each other.
//!
//! The rasterizer cuts every edge where its canvas ends and rounds it there
//! again. So one line, drawn on two canvases, is a little different on both
//! sides of the border, and a thin one can be a whole pixel aside. Here the
//! edges are rounded and cut before that, at places that belong to the page
//! and not to the canvas. The canvas is larger than the picture by [`MARGIN`],
//! and a piece is shorter than that, so what the rasterizer still cuts is
//! never seen.
use super::*;
use rosoom_core::usvg::tiny_skia_path::PathSegment;

/// Edges are cut at every multiple of this many pixels.
pub(crate) const CELL: i64 = 16;
/// A canvas is so much larger on every side than its picture.
pub(crate) const MARGIN: u32 = 34;
/// A side that the rasterizer takes in one piece, with room for the margin.
pub(crate) const SIDE: u32 = 8000;
/// The rasterizer counts in parts of a pixel as small as this.
const UNIT: i64 = 256;
/// A curve is drawn with straight steps, at most so far from it, in pixels.
const FLAT: f64 = 1. / 64.;
/// More places than this are too much for one path. They take about 40 MiB.
pub(crate) const MOST: usize = 500_000;
/// After so many places it asks whether to go on.
const ASK: usize = 1 << 14;

/// How many places may still be made.
pub(crate) struct Count<'a> {
    pub left: usize,
    pub cancel: &'a dyn Fn() -> bool,
}

impl Count<'_> {
    fn take(&mut self, places: usize) -> Result<()> {
        let before = self.left;
        let Some(left) = before.checked_sub(places) else {
            self.left = 0;
            return Err(WorkLimit.into());
        };
        self.left = left;
        ensure!(before / ASK == left / ASK || !(self.cancel)(), "cancelled");
        Ok(())
    }
}

/// A place on the page in units.
type Spot = (i64, i64);

pub(crate) struct Grid {
    /// Where the pixel 0, 0 of the page is on the canvas.
    pub origin: (i32, i32),
    pub size: (u32, u32),
}

/// A line of places. A closed one ends where it starts.
struct Line {
    spots: Vec<Spot>,
    closed: bool,
}

fn spot((x, y): (f64, f64)) -> Spot {
    let unit = |v: f64| (v.clamp(-1e9, 1e9) * UNIT as f64 + 0.5).floor() as i64;
    (unit(x), unit(y))
}

fn put(line: &mut Vec<Spot>, at: Spot) {
    if line.last() != Some(&at) {
        line.push(at);
    }
}

/// The multiples of `step` between two places, in the order from `a` to `b`,
/// as far as they are on the canvas.
fn stops(a: i64, b: i64, (low, high): (i64, i64), step: i64) -> impl Iterator<Item = i64> {
    let (from, to) = (a.min(b).max(low), a.max(b).min(high));
    let count = if from <= to {
        to.div_euclid(step) - from.div_euclid(step) + 1
    } else {
        0
    };
    let first = from.div_euclid(step) * step;
    let last = first + (count - 1) * step;
    (0..count)
        .map(move |i| {
            if a < b {
                first + i * step
            } else {
                last - i * step
            }
        })
        .filter(move |v| *v > a.min(b) && *v < a.max(b))
}

impl Grid {
    /// Straight lines instead of the path, on the page.
    fn lines(&self, path: &Path, tr: Transform, count: &mut Count) -> Result<Vec<Line>> {
        // Without the place of the canvas, so that it is the same on each.
        let (tx, ty) = (
            f64::from(tr.tx) - f64::from(self.origin.0),
            f64::from(tr.ty) - f64::from(self.origin.1),
        );
        let at = |p: Point| {
            let (x, y) = (f64::from(p.x), f64::from(p.y));
            (
                x * f64::from(tr.sx) + y * f64::from(tr.kx) + tx,
                x * f64::from(tr.ky) + y * f64::from(tr.sy) + ty,
            )
        };
        // Half of how fast the direction of a curve changes.
        let turn = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
            (a.0 - 2. * b.0 + c.0).hypot(a.1 - 2. * b.1 + c.1)
        };
        let steps = |far: f64| ((far / FLAT).sqrt().ceil().clamp(1., 256.)) as usize;
        let mut lines = Vec::new();
        let mut line: Vec<Spot> = Vec::new();
        let (mut start, mut last) = ((0., 0.), (0., 0.));
        let mut end = |line: &mut Vec<Spot>, closed: bool| {
            let spots = std::mem::take(line);
            if spots.len() > 1 {
                lines.push(Line { spots, closed });
            }
        };
        for segment in path.segments() {
            match segment {
                PathSegment::MoveTo(p) => {
                    end(&mut line, false);
                    start = at(p);
                    last = start;
                    line.push(spot(start));
                }
                PathSegment::LineTo(p) => {
                    last = at(p);
                    put(&mut line, spot(last));
                    count.take(1)?;
                }
                PathSegment::QuadTo(b, c) => {
                    let (a, b, c) = (last, at(b), at(c));
                    let n = steps(turn(a, b, c) / 4.);
                    count.take(n)?;
                    for i in 1..n {
                        let t = i as f64 / n as f64;
                        let u = 1. - t;
                        let v = |a: f64, b: f64, c: f64| u * u * a + 2. * u * t * b + t * t * c;
                        put(&mut line, spot((v(a.0, b.0, c.0), v(a.1, b.1, c.1))));
                    }
                    put(&mut line, spot(c));
                    last = c;
                }
                PathSegment::CubicTo(b, c, d) => {
                    let (a, b, c, d) = (last, at(b), at(c), at(d));
                    let n = steps(turn(a, b, c).max(turn(b, c, d)) * 0.75);
                    count.take(n)?;
                    for i in 1..n {
                        let t = i as f64 / n as f64;
                        let u = 1. - t;
                        let v = |a: f64, b: f64, c: f64, d: f64| {
                            u * u * u * a + 3. * u * t * (u * b + t * c) + t * t * t * d
                        };
                        put(
                            &mut line,
                            spot((v(a.0, b.0, c.0, d.0), v(a.1, b.1, c.1, d.1))),
                        );
                    }
                    put(&mut line, spot(d));
                    last = d;
                }
                PathSegment::Close => {
                    put(&mut line, spot(start));
                    end(&mut line, true);
                    last = start;
                    line.push(spot(start));
                }
            }
        }
        end(&mut line, false);
        Ok(lines)
    }

    /// The canvas in units of the page: from left to right, or top to bottom.
    fn reach(&self) -> [(i64, i64); 2] {
        let along = |origin: i32, size: u32| {
            let low = -i64::from(origin) * UNIT;
            (low, low + i64::from(size) * UNIT)
        };
        [
            along(self.origin.0, self.size.0),
            along(self.origin.1, self.size.1),
        ]
    }

    /// Go from `a` to `b` with a stop at each border of a cell. A thin line
    /// stops only along its longer side, where the rasterizer takes it up
    /// again without a trace.
    fn cut(
        &self,
        (a, b): (Spot, Spot),
        thin: bool,
        cuts: &mut Vec<(f64, Spot)>,
        out: &mut Vec<Spot>,
        count: &mut Count,
    ) -> Result<()> {
        let [wide, high] = self.reach();
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let beside = |a: i64, b: i64, (low, high): (i64, i64)| a.max(b) < low || a.min(b) > high;
        // A level or upright edge is the same wherever it is cut. Only a very
        // long thin one is halved by the rasterizer.
        let straight = dx == 0 || dy == 0;
        if !beside(a.0, b.0, wide) && !beside(a.1, b.1, high) && (thin || !straight) {
            let step = CELL * UNIT * if straight { 16 } else { 1 };
            cuts.clear();
            if !thin || dx.abs() > dy.abs() {
                cuts.extend(stops(a.0, b.0, wide, step).map(|x| {
                    let t = (x - a.0) as f64 / dx as f64;
                    (t, (x, a.1 + (t * dy as f64).round() as i64))
                }));
            }
            if !thin || dx.abs() <= dy.abs() {
                cuts.extend(stops(a.1, b.1, high, step).map(|y| {
                    let t = (y - a.1) as f64 / dy as f64;
                    (t, (a.0 + (t * dx as f64).round() as i64, y))
                }));
            }
            count.take(cuts.len())?;
            if !thin {
                cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            for (_, at) in cuts.iter() {
                put(out, *at);
            }
        }
        put(out, b);
        Ok(())
    }

    /// Back on the canvas. This is exact wherever something can be seen.
    fn place(&self, (x, y): Spot) -> (f32, f32) {
        let on = |v: i64, origin: i32| ((v + i64::from(origin) * UNIT) as f64 / UNIT as f64) as f32;
        (on(x, self.origin.0), on(y, self.origin.1))
    }

    fn pieces(
        &self,
        line: &Line,
        thin: bool,
        cuts: &mut Vec<(f64, Spot)>,
        count: &mut Count,
    ) -> Result<Vec<Spot>> {
        let mut out = vec![line.spots[0]];
        for pair in line.spots.windows(2) {
            self.cut((pair[0], pair[1]), thin, cuts, &mut out, count)?;
        }
        Ok(out)
    }

    fn push(&self, builder: &mut PathBuilder, spots: &[Spot]) {
        for (i, at) in spots.iter().enumerate() {
            let (x, y) = self.place(*at);
            if i == 0 {
                builder.move_to(x, y);
            } else {
                builder.line_to(x, y);
            }
        }
    }

    /// A path to fill on the canvas, without a transform. None when it has no
    /// area.
    pub fn filled(&self, path: &Path, tr: Transform, count: &mut Count) -> Result<Option<Path>> {
        let (mut builder, mut cuts) = (PathBuilder::new(), Vec::new());
        for mut line in self.lines(path, tr, count)? {
            // The rasterizer would close it with an edge that is not cut.
            let first = line.spots[0];
            put(&mut line.spots, first);
            let spots = self.pieces(&line, false, &mut cuts, count)?;
            self.push(&mut builder, &spots);
        }
        Ok(builder.finish())
    }

    /// Paths to draw as thin lines, each with at most `most` places if it can
    /// be taken apart, and whether it is closed and so has no ends.
    pub fn thin(
        &self,
        path: &Path,
        tr: Transform,
        most: usize,
        count: &mut Count,
    ) -> Result<Vec<(Path, bool)>> {
        let mut out = Vec::new();
        let mut cuts = Vec::new();
        let mut builder = PathBuilder::new();
        let mut of = false;
        for line in self.lines(path, tr, count)? {
            if !builder.is_empty() && (of != line.closed || builder.len() > most) {
                let full = std::mem::replace(&mut builder, PathBuilder::new());
                out.extend(full.finish().map(|p| (p, of)));
            }
            of = line.closed;
            let spots = self.pieces(&line, true, &mut cuts, count)?;
            self.push(&mut builder, &spots);
        }
        out.extend(builder.finish().map(|p| (p, of)));
        Ok(out)
    }

    /// May a band end below this row of the canvas?
    pub fn ends_at(&self, row: usize) -> bool {
        (row as i64 + 1 - i64::from(self.origin.1)).rem_euclid(CELL) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: Color = [20, 60, 200, 255];

    /// Lines of every kind, slanted ones among them, and round shapes.
    fn page() -> Page {
        let mut page = Page::new("p", 700., 700.);
        let curves = [
            ConnectorCurve::Straight,
            ConnectorCurve::Curved,
            ConnectorCurve::Rounded { radius: 12. },
            ConnectorCurve::SmoothCubic,
        ];
        for (i, width) in [0.4, 0.75, 1., 2., 7.].into_iter().enumerate() {
            for (k, curve) in curves.into_iter().enumerate() {
                let by = (i * 4 + k) as f32 * 9.;
                page.items.push(Item::Connector {
                    points: vec![
                        (20. + by, 15.),
                        (640., 90. + by),
                        (45., 330. + by),
                        (600. - by, 690.),
                    ],
                    stroke: Stroke {
                        width,
                        color: INK,
                        end_arrow: true,
                        curve,
                        dash: if k == 1 { vec![6., 4.] } else { vec![] },
                        ..Default::default()
                    },
                });
            }
        }
        for (i, kind) in ["ellipse", "roundRect", "diamond"].into_iter().enumerate() {
            let b = Box2::new(30.3 + 210. * i as f32, 210.7, 170.4, 230.2);
            let mut shape = preset(kind, b, &[]).unwrap().remove(0);
            shape.fill = Some(Fill::Solid([240, 200, 120, 255]));
            shape.stroke = Some(Stroke {
                width: 1.5,
                color: INK,
                ..Default::default()
            });
            page.items.push(Item::Shape(shape));
        }
        page
    }

    fn tile(page: &Page, place: (i32, i32, u32, u32), scale: f32) -> Pixmap {
        tile_from(page, place, scale, 0.)
    }

    /// With the page starting so far from its place.
    fn tile_from(
        page: &Page,
        (x, y, w, h): (i32, i32, u32, u32),
        scale: f32,
        start: f32,
    ) -> Pixmap {
        let there = Transform::from_row(scale, 0., 0., scale, start - x as f32, start - y as f32);
        render_tile(page, w, h, there, &LocalText, &|| false, false)
            .unwrap()
            .pixmap
    }

    #[test]
    fn pictures_side_by_side_go_on_in_each_other() {
        let page = page();
        for scale in [0.8, 1., 1.5] {
            let side = (700. * scale) as u32;
            let whole = tile(&page, (0, 0, side, side), scale);
            let mut ink = 0;
            for (w, h) in [(side, 101), (97, side), (211, 173)] {
                for top in (0..side).step_by(h as usize) {
                    for left in (0..side).step_by(w as usize) {
                        let (tw, th) = (w.min(side - left), h.min(side - top));
                        let part = tile(&page, (left as i32, top as i32, tw, th), scale);
                        for (y, row) in part.pixels().chunks_exact(tw as usize).enumerate() {
                            let from = (top as usize + y) * side as usize + left as usize;
                            let there = &whole.pixels()[from..from + tw as usize];
                            let x = row.iter().zip(there).position(|(a, b)| a != b);
                            let at = (left, top as usize + y);
                            assert_eq!(x, None, "{scale}: a tile of {w} by {h}, row {at:?}");
                            ink += row.iter().filter(|p| p.alpha() > 0).count();
                        }
                    }
                }
            }
            assert!(ink > 10_000);
        }
    }

    /// The largest difference between a picture and its tiles, of 255 levels.
    fn seam(page: &Page, side: u32, scale: f32, start: f32) -> u8 {
        let whole = tile_from(page, (0, 0, side, side), scale, start);
        let mut most = 0;
        let mut ink = 0;
        for (w, h) in [(side, 101), (97, side)] {
            for top in (0..side).step_by(h as usize) {
                for left in (0..side).step_by(w as usize) {
                    let place = (
                        left as i32,
                        top as i32,
                        w.min(side - left),
                        h.min(side - top),
                    );
                    let part = tile_from(page, place, scale, start);
                    let row = 4 * place.2 as usize;
                    for (y, line) in part.data().chunks_exact(row).enumerate() {
                        let from = 4 * ((top as usize + y) * side as usize + left as usize);
                        for (a, b) in line.iter().zip(&whole.data()[from..from + row]) {
                            most = most.max(a.abs_diff(*b));
                            ink += usize::from(*a > 0);
                        }
                    }
                }
            }
        }
        assert!(
            ink > 1000 || !cfg!(feature = "bundled-fonts"),
            "nothing drawn"
        );
        most
    }

    #[test]
    fn a_page_that_starts_half_a_pixel_aside_has_no_seams() {
        for start in [0.5, -0.5, 3.5] {
            assert_eq!(seam(&page(), 700, 1., start), 0, "{start}");
        }
    }

    #[test]
    fn every_paint_goes_on_in_the_next_picture() {
        let round = |b: Box2, fill: Fill| {
            let mut shape = preset("ellipse", b, &[]).unwrap().remove(0);
            shape.fill = Some(fill);
            Item::Shape(shape)
        };
        let (b, c) = (
            Box2::new(20.3, 30.7, 330., 290.),
            Box2::new(90.2, 60.4, 280., 300.),
        );
        let stops = || vec![(0., [255, 80, 0, 255]), (1., [0, 90, 255, 120])];
        let solid = Fill::Solid([20, 160, 90, 130]);
        let group = |opacity, clip, items| Item::Group {
            opacity,
            transform: Transform::from_rotate_at(7., 200., 200.),
            clip,
            items,
        };
        let clip = preset("diamond", c, &[]).unwrap().remove(0).path;
        // A group in a group, each with a transform of its own.
        let nested = |items| {
            let inner = Item::Group {
                opacity: 0.7,
                transform: Transform::from_row(0.93, 0.11, -0.07, 0.88, 13.37, 9.71),
                clip: Some(clip.clone()),
                items,
            };
            group(0.8, None, vec![inner])
        };
        // The shape and its outline are moved to whole pixels.
        let framed = {
            let mut shape = preset("roundRect", b, &[]).unwrap().remove(0);
            shape.fill = Some(solid.clone());
            shape.stroke = Some(Stroke {
                width: 1.5,
                color: INK,
                ..Default::default()
            });
            Item::Group {
                opacity: 0.6,
                transform: Transform::from_translate(7.77, 3.33),
                clip: None,
                items: vec![Item::Shape(shape)],
            }
        };
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="400"><g opacity="0.6" transform="rotate(11 200 200) translate(3.3 5.7)"><circle cx="170" cy="180" r="140" fill="#14A05A"/><path d="M40 60 L360 330" stroke="#143CC8" stroke-width="7"/></g></svg>"##;
        let svg = usvg::Tree::from_str(svg, &Default::default()).unwrap();
        let rgba: Vec<u8> = (0..32 * 32)
            .flat_map(|i| [(i % 32 * 8) as u8, (i / 32 * 8) as u8, 90, 255])
            .collect();
        let image = |repeat| Fill::Image {
            width: 32,
            height: 32,
            rgba: rgba.clone().into(),
            repeat,
        };
        let linear = Fill::Linear {
            start: (20., 30.),
            end: (350., 320.),
            stops: stops(),
        };
        let radial = Fill::Radial {
            center: (180., 170.),
            radius: 170.,
            stops: stops(),
        };
        let hatch = Fill::Hatch {
            foreground: INK,
            background: [240, 243, 247, 255],
            tile: rosoom_core::hatch::FALLING,
        };
        let text = Item::Text(TextBox {
            bounds: Box2::new(15., 20., 350., 330.),
            text: "Payment الدفع ".repeat(60),
            size: 17.,
            color: INK,
            ..Default::default()
        });
        // Colors that change from place to place are worked out from where a
        // pixel is on its canvas. That number has 24 bits, so the last level
        // of 255 may be another one. Nobody can see that.
        for (name, item, most) in [
            ("see-through", round(b, solid.clone()), 0),
            (
                "clip",
                group(1., Some(clip.clone()), vec![round(b, solid.clone())]),
                0,
            ),
            (
                "group",
                group(
                    0.6,
                    None,
                    vec![round(b, solid.clone()), round(c, solid.clone())],
                ),
                0,
            ),
            ("nested groups", nested(vec![round(b, solid.clone())]), 0),
            ("frame in a group", framed, 0),
            ("SVG group", Item::Svg(SvgTree(std::sync::Arc::new(svg))), 0),
            ("shadow", Item::Shadow(vec![round(c, solid.clone())]), 0),
            (
                "shadow in groups",
                Item::Shadow(vec![nested(vec![round(c, solid)])]),
                0,
            ),
            ("text", text, 0),
            ("linear", round(b, linear), 1),
            ("radial", round(b, radial), 1),
            ("picture", round(b, image(false)), 1),
            ("repeated picture", round(b, image(true)), 1),
            ("hatch", round(b, hatch), 1),
        ] {
            let mut page = Page::new("p", 400., 400.);
            page.items.push(item);
            for scale in [0.8, 1., 1.1, 1.25, 1.5, 1.7] {
                let seen = seam(&page, (400. * scale) as u32, scale, 0.);
                assert!(seen <= most, "{name} at {scale}: {seen} levels");
            }
        }
    }

    /// A line that goes from side to side so often, nearly level.
    fn zigzag(points: usize, w: f32, h: f32) -> Path {
        let mut line = PathBuilder::new();
        line.move_to(0., 1.);
        for i in 1..points {
            let x = if i % 2 == 0 { 0. } else { w };
            line.line_to(x, 1. + (h - 2.) * i as f32 / points as f32);
        }
        line.finish().unwrap()
    }

    #[test]
    fn a_path_with_too_many_cuts_is_drawn_without_them() {
        let path = zigzag(149_000, 7600., 1000.);
        let grid = Grid {
            origin: (0, 0),
            size: (7680, 1092),
        };
        let asked = std::cell::Cell::new(0);
        let go_on = || {
            asked.set(asked.get() + 1);
            false
        };
        let mut count = Count {
            left: MOST,
            cancel: &go_on,
        };
        let cut = grid.filled(&path, Transform::identity(), &mut count);
        assert!(cut.unwrap_err().is::<WorkLimit>());
        assert!(count.left == 0 && asked.get() >= MOST / ASK - 1);
        // It ends soon when nobody waits for it any more.
        let mut count = Count {
            left: MOST,
            cancel: &|| true,
        };
        let cut = grid.thin(&path, Transform::identity(), 4096, &mut count);
        assert!(!cut.unwrap_err().is::<WorkLimit>() && count.left > MOST - 3 * ASK);

        // The page still opens, and looks as it does on one canvas.
        let mut page = Page::new("p", 1000., 400.);
        for width in [None, Some(2.)] {
            page.items = vec![Item::Shape(Shape {
                path: zigzag(20_000, 990., 390.),
                fill: width.is_none().then_some(Fill::Solid(INK)),
                stroke: width.map(|width| Stroke {
                    width,
                    color: INK,
                    ..Default::default()
                }),
                rule: rosoom_core::FillRule::EvenOdd,
                role: rosoom_core::PresetPathFill::Normal,
            })];
            let there = Transform::identity();
            let usual = render_whole(&page, 1000, 400, there, &LocalText, &|| false).unwrap();
            let grid = tile(&page, (0, 0, 1000, 400), 1.);
            let sum = |p: &Pixmap| p.pixels().iter().map(|p| u64::from(p.alpha())).sum::<u64>();
            let (a, b) = (sum(&usual), sum(&grid));
            assert!(
                a > 1_000_000 && a.abs_diff(b) * 50 < a,
                "{width:?}: {a}, {b}"
            );
        }
    }

    #[test]
    fn many_paths_with_too_many_cuts_share_what_may_be_cut() {
        let mut page = Page::new("p", 1000., 400.);
        let mut shape = preset("rect", Box2::new(0., 0., 1., 1.), &[])
            .unwrap()
            .remove(0);
        shape.path = zigzag(20_000, 990., 390.);
        shape.fill = Some(Fill::Solid([20, 60, 200, 3]));
        shape.stroke = None;
        page.items = vec![Item::Shape(shape); 100];
        let asked = std::cell::Cell::new(0);
        let go_on = || {
            asked.set(asked.get() + 1);
            false
        };
        let there = Transform::identity();
        // Not refused, and nothing is left out.
        let tile = render_tile(&page, 1000, 400, there, &LocalText, &go_on, false).unwrap();
        assert!(!tile.partial && tile.pixmap.pixels().iter().any(|p| p.alpha() > 0));
        // Cutting asks each time it has made so many places. Alone, every path
        // would come to its own limit.
        let shared = (WORK * WHOLE as f64 / f64::from(POINT)) as usize / ASK;
        let alone = 100 * (MOST / ASK);
        assert!(shared + 1000 < alone, "{shared}, {alone}");
        assert!(asked.get() < shared + 1000, "{} times", asked.get());
    }

    #[test]
    fn the_grid_does_not_change_what_is_drawn() {
        let page = page();
        for scale in [1., 2.] {
            let side = (700. * scale) as u32;
            let there = Transform::from_scale(scale, scale);
            let usual = render_whole(&page, side, side, there, &LocalText, &|| false).unwrap();
            let grid = tile(&page, (0, 0, side, side), scale);
            let (mut sum, mut ink) = (0u64, 0u64);
            for (a, b) in usual.pixels().iter().zip(grid.pixels()) {
                sum += u64::from(a.alpha().abs_diff(b.alpha()));
                ink += u64::from(a.alpha());
            }
            // Only the last bits of the edges differ.
            assert!(sum * 50 < ink, "{sum} of {ink}");
        }
    }

    #[test]
    fn a_picture_wider_than_the_rasterizer_takes_is_in_one_piece() {
        let mut page = Page::new("p", 8192., 60.);
        page.items = vec![Item::Connector {
            points: vec![(3., 2.), (8180., 57.)],
            stroke: Stroke {
                width: 3.,
                color: INK,
                ..Default::default()
            },
        }];
        let whole = tile(&page, (0, 0, 8192, 60), 1.);
        let middle = tile(&page, (3990, 0, 220, 60), 1.);
        for y in 0..60 {
            for x in 0..220 {
                assert_eq!(middle.pixel(x, y), whole.pixel(3990 + x, y));
            }
        }
    }
}
