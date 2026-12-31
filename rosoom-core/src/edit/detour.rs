// SPDX-License-Identifier: MPL-2.0
//! The way of a curve past the shapes between its ends. The bends that people
//! made stay where they are, and only the parts between them go around.
use super::*;

type Point = (f32, f32);

/// How far a detour keeps from a shape, and how near a curve may come to it.
const CLEAR: f32 = 12.;
const NEAR: f32 = 2.;
/// What it keeps from a shape that an end or a bend is near to.
const ROOMS: [f32; 5] = [CLEAR, NEAR + 1., NEAR, 0.5, 0.];
/// How far it leaves a shape before it turns.
const STUB: f32 = 20.;
/// More shapes on the way than this are not worth the search.
const MOST: usize = 24;
/// How far before and after a corner its bow starts, from wide to tight.
const BOWS: [f32; 6] = [96., 48., 24., 12., 6., 3.];

/// The points that shape a curve on its way past other shapes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Detour {
    pub points: Vec<Point>,
    /// Which of them are bends that somebody made.
    pub pins: Vec<usize>,
}

/// What can be in the way of the curves of a page.
pub(crate) struct Walls {
    /// By their left side.
    boxes: Vec<(Box2, u64)>,
    widest: f32,
}

fn grown(b: Box2, by: f32) -> Box2 {
    Box2::new(b.x - by, b.y - by, b.w + 2. * by, b.h + 2. * by)
}

fn holds(b: Box2, (x, y): Point) -> bool {
    x > b.x && x < b.x + b.w && y > b.y && y < b.y + b.h
}

/// Where a straight line comes into the inside of a box, as a part of its
/// length. None when it does not.
fn entry(a: Point, b: Point, r: Box2) -> Option<f32> {
    let (mut from, mut to) = (0_f32, 1_f32);
    for (at, step, low, high) in [
        (a.0, b.0 - a.0, r.x, r.x + r.w),
        (a.1, b.1 - a.1, r.y, r.y + r.h),
    ] {
        if step.abs() < 1e-6 {
            if at <= low || at >= high {
                return None;
            }
            continue;
        }
        let (p, q) = ((low - at) / step, (high - at) / step);
        from = from.max(p.min(q));
        to = to.min(p.max(q));
    }
    (to - from > 1e-5).then_some(from)
}

fn free(path: &[Point], walls: &[Box2]) -> bool {
    path.windows(2)
        .all(|w| !walls.iter().any(|r| entry(w[0], w[1], *r).is_some()))
}

fn hull(points: &[Point]) -> Box2 {
    let (mut low, mut high) = (points[0], points[0]);
    for p in points {
        low = (low.0.min(p.0), low.1.min(p.1));
        high = (high.0.max(p.0), high.1.max(p.1));
    }
    Box2::new(low.0, low.1, high.0 - low.0, high.1 - low.1)
}

fn far(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The point this much of the way from one to the other, but not past half.
fn toward(a: Point, b: Point, by: f32) -> Point {
    let t = (by / far(a, b).max(1e-3)).min(0.5);
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// The shortest way from one point to another past `walls`.
fn shortest(a: Point, b: Point, walls: &[Box2]) -> Option<Vec<Point>> {
    if free(&[a, b], walls) {
        return Some(vec![a, b]);
    }
    let mut places = vec![a, b];
    for r in walls {
        let (right, bottom) = (r.x + r.w, r.y + r.h);
        for p in [(r.x, r.y), (right, r.y), (right, bottom), (r.x, bottom)] {
            if !walls.iter().any(|w| holds(*w, p)) {
                places.push(p);
            }
        }
    }
    let mut best = vec![f32::INFINITY; places.len()];
    let mut before = vec![usize::MAX; places.len()];
    let mut done = vec![false; places.len()];
    best[0] = 0.;
    loop {
        let next = (0..places.len())
            .filter(|i| !done[*i] && best[*i].is_finite())
            .min_by(|i, j| {
                (best[*i] + far(places[*i], b)).total_cmp(&(best[*j] + far(places[*j], b)))
            })?;
        if next == 1 {
            break;
        }
        done[next] = true;
        for i in (1..places.len()).filter(|i| !done[*i]) {
            let cost = best[next] + far(places[next], places[i]);
            if cost < best[i] && free(&[places[next], places[i]], walls) {
                best[i] = cost;
                before[i] = next;
            }
        }
    }
    let mut path = vec![b];
    let mut at = 1;
    while before[at] != usize::MAX {
        at = before[at];
        path.push(places[at]);
    }
    path.reverse();
    Some(path)
}

impl Walls {
    /// For every curve of a page.
    pub fn of(page: &DiagramPage) -> Option<Self> {
        Self::past(page, page.edges.iter())
    }

    /// None when none of these curves looks for a way around anything.
    pub fn past<'a>(
        page: &DiagramPage,
        mut edges: impl Iterator<Item = &'a DiagramEdge>,
    ) -> Option<Self> {
        if !edges.any(seeks) {
            return None;
        }
        let hidden = page.hidden();
        let lanes = page.all_lanes();
        let mut boxes: Vec<_> = page
            .nodes
            .iter()
            .filter(|n| !n.group && !lanes.contains(&n.id))
            .filter(|n| !hidden.contains(&n.id) && !page.layers[n.layer].hidden)
            .map(|n| (rotated_aabb(n.bounds, n.rotation_deg), n.id))
            .filter(|(b, _)| b.w > 2. && b.h > 2.)
            .collect();
        boxes.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        let widest = boxes.iter().map(|(b, _)| b.w).fold(0., f32::max);
        Some(Self { boxes, widest })
    }

    fn near(&self, area: Box2) -> impl Iterator<Item = &(Box2, u64)> {
        let first = self
            .boxes
            .partition_point(|(b, _)| b.x < area.x - self.widest);
        self.boxes[first..]
            .iter()
            .take_while(move |(b, _)| b.x <= area.x + area.w)
            .filter(move |(b, _)| {
                b.x + b.w >= area.x && b.y <= area.y + area.h && b.y + b.h >= area.y
            })
    }

    /// The way of a curve from `a` to `b` that would go through a shape. None
    /// when it is free as it is, or when there is no way around.
    pub fn around(
        &self,
        edge: &DiagramEdge,
        [a, b]: [Point; 2],
        ways: [Way; 2],
        pins: &[Point],
    ) -> Option<Detour> {
        if !seeks(edge) || pins.len() > MOST {
            return None;
        }
        let (plain, kind) = if pins.is_empty() {
            let [p, q] = curve_controls(a, b, ways);
            (vec![a, p, q, b], ConnectorCurve::SmoothCubic)
        } else {
            let all = std::iter::once(a).chain(pins.iter().copied()).chain([b]);
            (all.collect(), ConnectorCurve::Curved)
        };
        let ends = [edge.from_node, edge.to_node].map(|end| end.map(|(id, _)| id));
        // A curve stays between the points that shape it.
        let area = grown(hull(&plain), 1.);
        self.near(area).find(|(_, id)| !ends.contains(&Some(*id)))?;
        let own: Vec<(Box2, u64)> = self
            .near(area)
            .filter(|(_, id)| ends.contains(&Some(*id)))
            .copied()
            .collect();
        // What holds an end or a bend is no obstacle, and neither is what lies
        // in one of the two shapes.
        let counts = |(r, id): &&(Box2, u64)| {
            let inside = |(o, _): &(Box2, u64)| {
                r.x >= o.x - 1.
                    && r.y >= o.y - 1.
                    && r.x + r.w <= o.x + o.w + 1.
                    && r.y + r.h <= o.y + o.h + 1.
            };
            !ends.contains(&Some(*id))
                && !holds(*r, a)
                && !holds(*r, b)
                && !pins.iter().any(|p| holds(*r, *p))
                && !own.iter().any(inside)
        };
        let drawn = crate::arrow::drawn_points(&plain, kind);
        let blocked = self
            .near(hull(&drawn))
            .filter(counts)
            .any(|(r, _)| !free(&drawn, &[grown(*r, -1.)]));
        if !blocked {
            return None;
        }

        // Leave each shape square to its side before anything else, but turn
        // before the next shape and before the next place to come to.
        let stub = |at: Point, way: Way, end: usize, next: Point| {
            let dir = way.0.or_else(|| {
                let id = ends[end]?;
                let (r, _) = own.iter().find(|(_, other)| *other == id)?;
                [
                    ((at.0 - r.x).abs(), PortDir::West),
                    ((r.x + r.w - at.0).abs(), PortDir::East),
                    ((at.1 - r.y).abs(), PortDir::North),
                    ((r.y + r.h - at.1).abs(), PortDir::South),
                ]
                .into_iter()
                .min_by(|p, q| p.0.total_cmp(&q.0))
                .map(|(_, d)| d)
            });
            let ahead = |by: f32| match dir {
                Some(PortDir::East) => (at.0 + by, at.1),
                Some(PortDir::West) => (at.0 - by, at.1),
                Some(PortDir::South) => (at.0, at.1 + by),
                Some(PortDir::North) => (at.0, at.1 - by),
                None => at,
            };
            let seen = ahead(STUB + CLEAR);
            let gap = self
                .near(hull(&[at, seen]))
                .filter(counts)
                .filter_map(|(r, _)| entry(at, seen, *r))
                .fold(1., f32::min)
                * (STUB + CLEAR);
            let most = STUB.min(far(at, next) / 2.);
            ahead((gap - CLEAR).max(gap / 2.).min(most))
        };
        let out = stub(a, ways[0], 0, pins.first().copied().unwrap_or(b));
        let back = stub(b, ways[1], 1, pins.last().copied().unwrap_or(a));
        let stops: Vec<Point> = std::iter::once(out)
            .chain(pins.iter().copied())
            .chain([back])
            .collect();
        let places: Vec<Point> = stops.iter().copied().chain([a, b]).collect();
        // Narrow passages are only for a curve that has no other way.
        [0, 1, 3].into_iter().find_map(|from| {
            let rooms = &ROOMS[from..];
            // As much room as there is where a place is near a shape.
            let room = |r: Box2, places: &[Point]| {
                rooms.iter().copied().find(|by| {
                    let r = grown(r, *by);
                    !places.iter().any(|p| holds(r, *p))
                })
            };
            let mut met: Vec<Box2> = own
                .iter()
                .filter_map(|(r, _)| Some(grown(*r, room(*r, &stops)?)))
                .collect();
            let mut path: Vec<(Point, Option<usize>)> = Vec::new();
            // Only what is met on the way is worth going around.
            loop {
                path.clear();
                for (i, w) in stops.windows(2).enumerate() {
                    let leg = shortest(w[0], w[1], &met)?;
                    let skip = usize::from(i > 0);
                    let last = leg.len() - 1;
                    for (k, p) in leg.into_iter().enumerate().skip(skip) {
                        let pin = (k == last && i < pins.len()).then_some(i);
                        path.push((p, pin));
                    }
                }
                let line: Vec<Point> = path.iter().map(|(p, _)| *p).collect();
                let found = met.len();
                for (r, _) in self.near(hull(&line)).filter(counts) {
                    let Some(by) = room(*r, &places) else {
                        // One that cannot be passed is only bad on the way.
                        if free(&line, &[grown(*r, -0.5)]) {
                            continue;
                        }
                        return None;
                    };
                    let r = grown(*r, by);
                    if !free(&line, &[r]) && !met.contains(&r) {
                        met.push(r);
                    }
                }
                if met.len() == found {
                    break;
                }
                if met.len() > MOST {
                    return None;
                }
            }

            let corners: Vec<Point> = std::iter::once(a)
                .chain(path.iter().map(|(p, _)| *p))
                .chain([b])
                .collect();
            std::iter::once(None).chain(BOWS.map(Some)).find_map(|bow| {
                let (mut points, mut kept) = (Vec::new(), Vec::new());
                let push = |points: &mut Vec<Point>, p: Point| {
                    if far(*points.last().unwrap_or(&a), p) > 0.5 {
                        points.push(p);
                    }
                };
                for (i, (p, pin)) in path.iter().enumerate() {
                    if let Some(by) = bow {
                        push(&mut points, toward(*p, corners[i], by));
                    }
                    if pin.is_some() {
                        // Always a point of its own, so that it comes back.
                        kept.push(points.len());
                        points.push(*p);
                    } else {
                        push(&mut points, *p);
                    }
                    if let Some(by) = bow {
                        push(&mut points, toward(*p, corners[i + 2], by));
                    }
                }
                // The end itself says where the curve comes to.
                while points.last().is_some_and(|p| far(*p, b) <= 0.5)
                    && kept.last().is_none_or(|k| k + 1 < points.len())
                {
                    points.pop();
                }
                if points.is_empty() {
                    return None;
                }
                let whole: Vec<Point> = std::iter::once(a)
                    .chain(points.iter().copied())
                    .chain([b])
                    .collect();
                let drawn = crate::arrow::drawn_points(&whole, ConnectorCurve::Curved);
                // A bow comes a little nearer than the corner in it.
                let clear = self
                    .near(grown(hull(&drawn), NEAR))
                    .filter(counts)
                    .all(|(r, _)| {
                        let by = room(*r, &places).unwrap_or(0.) - 1.;
                        free(&drawn, &[grown(*r, by.clamp(-0.5, NEAR))])
                    });
                let apart = own.iter().all(|(r, _)| free(&drawn, &[grown(*r, -1.)]));
                (clear && apart).then_some(Detour { points, pins: kept })
            })
        })
    }
}

/// Does Rosoom look for the way of this curve? One from another program looks
/// as it does there.
pub(crate) fn seeks(edge: &DiagramEdge) -> bool {
    let spline = |d: &CellData| d.value("visioSplines").is_some();
    edge.curved && edge.sleek && !edge.data.as_deref().is_some_and(spline)
}

/// Where a file keeps the mark of the points of a detour, and which of them
/// somebody made.
pub(crate) const DETOUR_MARK: &str = "rosoomDetour";
pub(crate) const DETOUR_PINS: &str = "rosoomPins";

/// The bends that were made by hand, from the points of a detour in a file.
/// None when another program has moved them since.
pub(crate) fn pins_of(mark: &str, pins: Option<&str>, points: &[Point]) -> Option<Vec<Point>> {
    if points.is_empty() || !is_route(mark, points) {
        return None;
    }
    pins.unwrap_or_default()
        .split(',')
        .filter(|i| !i.is_empty())
        .map(|i| points.get(i.parse::<usize>().ok()?).copied())
        .collect()
}
