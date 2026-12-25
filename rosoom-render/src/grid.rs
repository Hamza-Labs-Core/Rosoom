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
/// More places than this are too much for one path.
const MOST: usize = 2_000_000;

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
    fn lines(&self, path: &Path, tr: Transform) -> Result<Vec<Line>> {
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
        let mut count = 0;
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
                    count += 1;
                }
                PathSegment::QuadTo(b, c) => {
                    let (a, b, c) = (last, at(b), at(c));
                    let n = steps(turn(a, b, c) / 4.);
                    for i in 1..n {
                        let t = i as f64 / n as f64;
                        let u = 1. - t;
                        let v = |a: f64, b: f64, c: f64| u * u * a + 2. * u * t * b + t * t * c;
                        put(&mut line, spot((v(a.0, b.0, c.0), v(a.1, b.1, c.1))));
                    }
                    put(&mut line, spot(c));
                    last = c;
                    count += n;
                }
                PathSegment::CubicTo(b, c, d) => {
                    let (a, b, c, d) = (last, at(b), at(c), at(d));
                    let n = steps(turn(a, b, c).max(turn(b, c, d)) * 0.75);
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
                    count += n;
                }
                PathSegment::Close => {
                    put(&mut line, spot(start));
                    end(&mut line, true);
                    last = start;
                    line.push(spot(start));
                }
            }
            if count > MOST {
                return Err(WorkLimit.into());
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
    fn cut(&self, a: Spot, b: Spot, thin: bool, cuts: &mut Vec<(f64, Spot)>, out: &mut Vec<Spot>) {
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
            if !thin {
                cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            for (_, at) in cuts.iter() {
                put(out, *at);
            }
        }
        put(out, b);
    }

    /// Back on the canvas. This is exact wherever something can be seen.
    fn place(&self, (x, y): Spot) -> (f32, f32) {
        let on = |v: i64, origin: i32| ((v + i64::from(origin) * UNIT) as f64 / UNIT as f64) as f32;
        (on(x, self.origin.0), on(y, self.origin.1))
    }

    fn pieces(&self, line: &Line, thin: bool, cuts: &mut Vec<(f64, Spot)>) -> Vec<Spot> {
        let mut out = vec![line.spots[0]];
        for pair in line.spots.windows(2) {
            self.cut(pair[0], pair[1], thin, cuts, &mut out);
        }
        out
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
    pub fn filled(&self, path: &Path, tr: Transform) -> Result<Option<Path>> {
        let (mut builder, mut cuts) = (PathBuilder::new(), Vec::new());
        for mut line in self.lines(path, tr)? {
            // The rasterizer would close it with an edge that is not cut.
            let first = line.spots[0];
            put(&mut line.spots, first);
            let spots = self.pieces(&line, false, &mut cuts);
            self.push(&mut builder, &spots);
        }
        Ok(builder.finish())
    }

    /// Paths to draw as thin lines, each with at most `most` places if it can
    /// be taken apart, and whether it is closed and so has no ends.
    pub fn thin(&self, path: &Path, tr: Transform, most: usize) -> Result<Vec<(Path, bool)>> {
        let mut out = Vec::new();
        let mut cuts = Vec::new();
        let mut builder = PathBuilder::new();
        let mut of = false;
        for line in self.lines(path, tr)? {
            if !builder.is_empty() && (of != line.closed || builder.len() > most) {
                let full = std::mem::replace(&mut builder, PathBuilder::new());
                out.extend(full.finish().map(|p| (p, of)));
            }
            of = line.closed;
            let spots = self.pieces(&line, true, &mut cuts);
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

    fn tile(page: &Page, (x, y, w, h): (i32, i32, u32, u32), scale: f32) -> Pixmap {
        let there = Transform::from_row(scale, 0., 0., scale, -(x as f32), -(y as f32));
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
