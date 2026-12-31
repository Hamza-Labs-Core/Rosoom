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
    bodies: Vec<Body>,
    widest: f32,
}

fn grown(b: Box2, by: f32) -> Box2 {
    Box2::new(b.x - by, b.y - by, b.w + 2. * by, b.h + 2. * by)
}

/// The box of a shape, turned around its middle.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wall {
    b: Box2,
    sin: f32,
    cos: f32,
}

impl Wall {
    fn new(b: Box2, turn: f32) -> Self {
        let (sin, cos) = match turn.rem_euclid(360.) {
            // These are exact, and a box that is turned so is as it was.
            0. => (0., 1.),
            turn => turn.to_radians().sin_cos(),
        };
        Self { b, sin, cos }
    }

    fn grown(self, by: f32) -> Self {
        Self {
            b: grown(self.b, by),
            ..self
        }
    }

    fn turned(&self, (x, y): Point, sin: f32) -> Point {
        if sin == 0. && self.cos == 1. {
            return (x, y);
        }
        let (u, v) = self.b.center();
        let (x, y) = (x - u, y - v);
        (u + x * self.cos - y * sin, v + x * sin + y * self.cos)
    }

    /// A place on the page, as it lies to the box before that is turned.
    fn inward(&self, p: Point) -> Point {
        self.turned(p, -self.sin)
    }

    /// The box before it is turned. What only touches a turned one is not in
    /// it, whatever the rounding says.
    fn inside(&self) -> Box2 {
        if self.sin == 0. {
            self.b
        } else {
            grown(self.b, -0.01)
        }
    }

    fn corners(&self) -> [Point; 4] {
        let r = self.b;
        let (right, bottom) = (r.x + r.w, r.y + r.h);
        [(r.x, r.y), (right, r.y), (right, bottom), (r.x, bottom)].map(|p| self.turned(p, self.sin))
    }

    fn holds(&self, p: Point) -> bool {
        let ((x, y), b) = (self.inward(p), self.inside());
        x > b.x && x < b.x + b.w && y > b.y && y < b.y + b.h
    }

    /// Where a straight line comes into the inside, as a part of its length.
    /// None when it does not.
    fn entry(&self, a: Point, b: Point) -> Option<f32> {
        let (a, b, r) = (self.inward(a), self.inward(b), self.inside());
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

    /// The way straight out of the side that is nearest to a place, as well as
    /// a level or upright line can do that.
    fn out_of(&self, at: Point) -> PortDir {
        let ((x, y), r) = (self.inward(at), self.b);
        let sides = [
            ((x - r.x).abs(), (-1., 0.)),
            ((r.x + r.w - x).abs(), (1., 0.)),
            ((y - r.y).abs(), (0., -1.)),
            ((r.y + r.h - y).abs(), (0., 1.)),
        ];
        let nearest = sides.into_iter().min_by(|p, q| p.0.total_cmp(&q.0));
        let (u, v) = nearest.map_or((1., 0.), |side| side.1);
        let (x, y) = (u * self.cos - v * self.sin, u * self.sin + v * self.cos);
        if x.abs() >= y.abs() {
            if x < 0. { PortDir::West } else { PortDir::East }
        } else if y < 0. {
            PortDir::North
        } else {
            PortDir::South
        }
    }
}

/// A shape on the page.
#[derive(Clone, Copy)]
struct Body {
    /// The upright box around it.
    around: Box2,
    wall: Wall,
    id: u64,
}

fn free(path: &[Point], walls: &[Wall]) -> bool {
    path.windows(2)
        .all(|w| !walls.iter().any(|r| r.entry(w[0], w[1]).is_some()))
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
fn shortest(a: Point, b: Point, walls: &[Wall]) -> Option<Vec<Point>> {
    if free(&[a, b], walls) {
        return Some(vec![a, b]);
    }
    let mut places = vec![a, b];
    for r in walls {
        for p in r.corners() {
            if !walls.iter().any(|w| w.holds(p)) {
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
        let mut bodies: Vec<_> = page
            .nodes
            .iter()
            .filter(|n| !n.group && !lanes.contains(&n.id))
            .filter(|n| !hidden.contains(&n.id) && !page.layers[n.layer].hidden)
            .map(|n| Body {
                around: rotated_aabb(n.bounds, n.rotation_deg),
                wall: Wall::new(n.bounds, n.rotation_deg),
                id: n.id,
            })
            .filter(|n| n.around.w > 2. && n.around.h > 2.)
            .collect();
        bodies.sort_by(|a, b| a.around.x.total_cmp(&b.around.x));
        let widest = bodies.iter().map(|n| n.around.w).fold(0., f32::max);
        Some(Self { bodies, widest })
    }

    fn near(&self, area: Box2) -> impl Iterator<Item = &Body> {
        let first = self
            .bodies
            .partition_point(|n| n.around.x < area.x - self.widest);
        self.bodies[first..]
            .iter()
            .take_while(move |n| n.around.x <= area.x + area.w)
            .filter(move |n| {
                let b = n.around;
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
        self.near(area).find(|n| !ends.contains(&Some(n.id)))?;
        let own: Vec<Body> = self
            .near(area)
            .filter(|n| ends.contains(&Some(n.id)))
            .copied()
            .collect();
        // What holds an end or a bend is no obstacle, and neither is what lies
        // in one of the two shapes.
        let counts = |n: &&Body| {
            let inside = |o: &Body| {
                let b = grown(o.wall.b, 1.);
                n.wall.corners().iter().all(|p| {
                    let (x, y) = o.wall.inward(*p);
                    x >= b.x && y >= b.y && x <= b.x + b.w && y <= b.y + b.h
                })
            };
            !ends.contains(&Some(n.id))
                && !n.wall.holds(a)
                && !n.wall.holds(b)
                && !pins.iter().any(|p| n.wall.holds(*p))
                && !own.iter().any(inside)
        };
        let drawn = crate::arrow::drawn_points(&plain, kind);
        let blocked = self
            .near(hull(&drawn))
            .filter(counts)
            .any(|n| !free(&drawn, &[n.wall.grown(-1.)]));
        if !blocked {
            return None;
        }

        // Leave each shape square to its side before anything else, but turn
        // before the next shape and before the next place to come to.
        let stub = |at: Point, way: Way, end: usize, next: Point| {
            let dir = way.0.or_else(|| {
                let id = ends[end]?;
                let shape = own.iter().find(|n| n.id == id)?;
                Some(shape.wall.out_of(at))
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
                .filter_map(|n| n.wall.entry(at, seen))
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
            let room = |wall: Wall, places: &[Point]| {
                rooms.iter().copied().find(|by| {
                    let wall = wall.grown(*by);
                    !places.iter().any(|p| wall.holds(*p))
                })
            };
            let mut met: Vec<Wall> = own
                .iter()
                .filter_map(|n| Some(n.wall.grown(room(n.wall, &stops)?)))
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
                for n in self.near(grown(hull(&line), CLEAR)).filter(counts) {
                    let Some(by) = room(n.wall, &places) else {
                        // One that cannot be passed is only bad on the way.
                        if free(&line, &[n.wall.grown(-0.5)]) {
                            continue;
                        }
                        return None;
                    };
                    let r = n.wall.grown(by);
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
                    .all(|n| {
                        let by = room(n.wall, &places).unwrap_or(0.) - 1.;
                        free(&drawn, &[n.wall.grown(by.clamp(-0.5, NEAR))])
                    });
                // A curve that starts in a shape has to go through it.
                let apart = own.iter().all(|n| {
                    let wall = n.wall.grown(-1.);
                    let starts =
                        |(end, at): (&Option<u64>, &Point)| *end == Some(n.id) && wall.holds(*at);
                    ends.iter().zip(&[a, b]).any(starts) || free(&drawn, &[wall])
                });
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
