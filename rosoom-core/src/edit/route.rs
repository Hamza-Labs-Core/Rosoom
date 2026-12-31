// SPDX-License-Identifier: MPL-2.0
//! The way a connector takes between its ends: right-angled lines through the
//! bends of a file, automatic routes around other shapes, and moving, adding
//! and removing bends by hand.
use super::connect::{Met, met_on};
use super::*;
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::rc::Rc;

type Point = (f32, f32);

/// How a connector runs from one end to the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RouteKind {
    Straight,
    RightAngled,
    #[default]
    Curved,
}

/// A part of a selected connector that can be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// One of the bends.
    Bend(usize),
    /// The middle of a leg: dragging it adds a bend.
    Leg(usize),
    /// A leg of a right-angled line, which moves sideways. True when it is upright.
    Segment(usize, bool),
}

/// How far an automatic route keeps from other shapes, and from labels.
const CLEAR: f32 = 12.;
const LABEL_CLEAR: f32 = 4.;
/// How far it leaves a shape before the first bend.
const STUB: f32 = 20.;
/// What a bend costs, as a length.
const BEND: f32 = 48.;
/// How far a part between two bends keeps from a border that runs beside it.
const BORDER_CLEAR: f32 = 8.;
/// The least length of a leg next to a bend.
const LEG: f32 = 8.;
/// How round the corners of a right-angled line are.
pub(super) const CORNER: f32 = 10.;
const DIRS: [(PortDir, Point); 4] = [
    (PortDir::East, (1., 0.)),
    (PortDir::South, (0., 1.)),
    (PortDir::West, (-1., 0.)),
    (PortDir::North, (0., -1.)),
];

fn vector(d: PortDir) -> Point {
    DIRS.iter()
        .find(|(dir, _)| *dir == d)
        .map_or((1., 0.), |(_, v)| *v)
}

fn same(a: Point, b: Point) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
}

fn length(path: &[Point]) -> f32 {
    path.windows(2)
        .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
        .sum()
}

/// Where a file keeps the mark of the two points that shape an automatic curve.
/// They are there for draw.io. An automatic route has `rosoomRoute`.
pub(crate) const CURVE_MARK: &str = "rosoomCurve";

/// What a file keeps beside an automatic route: the bends that Rosoom gave it.
/// A line whose bends are others was bent since, in another program.
pub(crate) fn route_mark(bends: &[Point]) -> String {
    if bends.is_empty() {
        return "0".into();
    }
    let short = |v: f32| ((v * 10.).round() / 10.).to_string();
    let numbers: Vec<_> = bends.iter().flat_map(|p| [p.0, p.1]).map(short).collect();
    numbers.join(",")
}

pub(crate) fn is_route(mark: &str, bends: &[Point]) -> bool {
    if bends.is_empty() {
        return mark == "0";
    }
    let mut numbers = mark.split(',').map(str::parse::<f32>);
    bends.iter().flat_map(|p| [p.0, p.1]).all(|v| {
        numbers
            .next()
            .is_some_and(|n| n.is_ok_and(|n| (n - v).abs() < 0.5))
    }) && numbers.next().is_none()
}

/// Remove points that lie on a straight, level or upright run.
pub(super) fn corners(path: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(path.len());
    for &p in path {
        if out.last().is_some_and(|q| same(*q, p)) {
            continue;
        }
        if let [.., a, b] = out[..] {
            let level = (a.1 - b.1).abs() < 0.01 && (b.1 - p.1).abs() < 0.01;
            let upright = (a.0 - b.0).abs() < 0.01 && (b.0 - p.0).abs() < 0.01;
            if level || upright {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

/// Two places that say where a straight line runs. With one, draw.io takes the
/// line to the middle of a shape that it may meet anywhere, with a small step.
/// The first counts for that, so it is as far as it can be from both shapes.
fn on_line(p: Point, q: Point) -> [Point; 2] {
    let at = |part: f32| (p.0 + (q.0 - p.0) * part, p.1 + (q.1 - p.1) * part);
    [at(0.5), at(0.75)]
}

/// The corners of a right-angled line through the bends of a file, between
/// two ends that are each a place, or a shape the line may meet anywhere.
/// This is the rule draw.io follows, so a file looks the same in both.
pub(crate) fn right_angled(
    bends: &[Point],
    ends: [(Option<Point>, Option<Box2>); 2],
) -> Vec<Point> {
    let mut hints = bends.to_vec();
    let [(start, _), (end, _)] = ends;
    let align = |hint: Option<&mut Point>, to: Option<Point>| {
        if let (Some(hint), Some(to)) = (hint, to) {
            if (hint.0 - to.0).abs() < 1. {
                hint.0 = to.0;
            }
            if (hint.1 - to.1).abs() < 1. {
                hint.1 = to.1;
            }
        }
    };
    align(hints.first_mut(), start);
    align(hints.last_mut(), end);
    let (Some(&first), Some(&last)) = (hints.first(), hints.last()) else {
        return Vec::new();
    };
    let beside = |(at, shape): (Option<Point>, Option<Box2>), p: Point| match (at, shape) {
        (Some(at), _) => (at.1 == p.1, at.0 == p.0),
        (None, Some(b)) => (
            (b.y..=b.y + b.h).contains(&p.1),
            (b.x..=b.x + b.w).contains(&p.0),
        ),
        _ => (false, false),
    };
    // Does the first leg run level? Ask the start, and the end if that is unclear.
    let mut level = true;
    let mut skip = 0;
    match beside(ends[0], first) {
        (across, along) if across == along => {
            // A bend on the start itself says nothing.
            skip = usize::from(across && start.is_some());
            let back = beside(ends[1], last);
            if back.0 || back.1 {
                level = if (hints.len() - skip).is_multiple_of(2) {
                    back.0
                } else {
                    back.1
                };
            }
        }
        (across, _) => level = across,
    }
    let middle = |(at, shape): (Option<Point>, Option<Box2>)| at.or(shape.map(|b| b.center()));
    let mut out = Vec::with_capacity(hints.len() + 2);
    let Some(mut at) = middle(ends[0]) else {
        return hints;
    };
    let outside = |end: (Option<Point>, Option<Box2>), hint: Point, level: bool| {
        let (across, along) = beside(end, hint);
        if level { !across } else { !along }
    };
    if outside(ends[0], first, level) {
        out.push(if level {
            (at.0, first.1)
        } else {
            (first.0, at.1)
        });
    }
    if level {
        at.1 = first.1;
    } else {
        at.0 = first.0;
    }
    let mut hint = first;
    for &next in &hints[skip..] {
        level = !level;
        hint = next;
        if level {
            at.1 = hint.1;
        } else {
            at.0 = hint.0;
        }
        out.push(at);
    }
    if let Some(to) = middle(ends[1])
        && outside(ends[1], hint, level)
    {
        out.push(if level {
            (to.0, hint.1)
        } else {
            (hint.0, to.1)
        });
    }
    // A floating end leaves its shape after the last bend inside it.
    let holds = |(at, shape): (Option<Point>, Option<Box2>), p: Point| {
        at.is_none() && shape.is_some_and(|b| b.contains(p.0, p.1))
    };
    let inside = out.iter().take_while(|p| holds(ends[0], **p)).count();
    out.drain(..inside);
    while out.last().is_some_and(|p| holds(ends[1], *p)) {
        out.pop();
    }
    out.dedup_by(|b, a| (a.0 - b.0).abs() < 1. && (a.1 - b.1).abs() < 1.);
    if let Some(end) = end
        && out
            .last()
            .is_some_and(|p| (p.0 - end.0).abs() <= 1. && (p.1 - end.1).abs() <= 1.)
    {
        out.pop();
        align(out.last_mut(), Some(end));
    }
    out
}

/// Where a route can leave a shape, and the shape itself, which it stays out of.
struct Exit {
    from: Vec<(Point, Option<PortDir>)>,
    body: Option<Box2>,
    /// The line can slide along the sides of this box.
    slides: bool,
    /// Its corners are so round that a line keeps farther from them.
    round: bool,
    /// The least length of the leg at this end when the line has bends.
    far: f32,
    /// How far a longer search goes out before the first bend.
    stub: f32,
    /// No leg may be shorter than that, or shorter than `LEG` between bends.
    strict: bool,
}

impl Exit {
    fn constrain(&mut self, barred: u8) {
        if barred != 0 && self.from.len() > 1 {
            let allowed = |d: Option<PortDir>| d.is_none_or(|dir| orth::allows(barred, dir));
            // A malformed constraint must not leave the router with no exits.
            if self.from.iter().any(|(_, d)| allowed(*d)) {
                self.from.retain(|(_, d)| allowed(*d));
                self.slides = false;
            }
        }
    }

    fn of(site: Option<&Site>, port: Port, fixing: Fixing, point: Option<Point>) -> Option<Self> {
        let Some(site) = site else {
            return Some(Self {
                from: vec![(point?, None)],
                body: None,
                slides: false,
                round: false,
                far: LEG,
                stub: STUB,
                strict: false,
            });
        };
        let body = Some(site.around());
        if port == Port::Floating {
            return Some(Self {
                from: DIRS
                    .map(|(dir, d)| {
                        let at = site.side(site.facing(d));
                        (at, Some(dir))
                    })
                    .to_vec(),
                body,
                slides: site.border.is_box() && site.turn.abs() < 0.01,
                round: false,
                far: LEG,
                stub: STUB,
                strict: false,
            });
        }
        let (x, y) = site.seen(port, fixing).drawio_ratio();
        let dir = port_exit_dir(x, y, site.turn);
        Some(Self {
            from: vec![(site.fixed(port, fixing), dir)],
            // From the middle of a shape the line has to cross it.
            body: body.filter(|_| dir.is_some()),
            slides: false,
            round: false,
            far: LEG,
            stub: STUB,
            strict: false,
        })
    }

    /// Where a line can meet a folded shape: straight across from a place where
    /// it leaves the other one, a leg to the side of that, or in the middle of
    /// a side. `step` is the length of that leg.
    fn folded(site: &Site, toward: &[(Point, Option<PortDir>)], step: f32) -> Self {
        let b = site.around();
        let square = site.border.is_box() && site.turn.abs() < 0.01;
        let mut from = Vec::new();
        for (dir, d) in DIRS {
            from.push((site.side(site.facing(d)), Some(dir)));
            if !square {
                continue;
            }
            // Along the top and the bottom, x changes.
            let along = d.0 == 0.;
            let (low, long) = if along { (b.x, b.w) } else { (b.y, b.h) };
            let inset = corner_room(long, false);
            for (p, exit) in toward {
                let out = exit.map_or((0., 0.), vector);
                let v = if along {
                    p.0 + out.0 * step
                } else {
                    p.1 + out.1 * step
                };
                if !(low + inset..=low + long - inset).contains(&v) {
                    continue;
                }
                let at = match dir {
                    PortDir::East => (b.x + b.w, v),
                    PortDir::West => (b.x, v),
                    PortDir::South => (v, b.y + b.h),
                    PortDir::North => (v, b.y),
                };
                if !from.iter().any(|(p, _)| same(*p, at)) {
                    from.push((at, Some(dir)));
                }
            }
        }
        Self {
            from,
            body: Some(b),
            slides: false,
            round: false,
            far: LEG,
            stub: STUB,
            strict: true,
        }
    }

    /// All the places where a line can leave, and the shape.
    fn hull(&self) -> Box2 {
        let dot = |(x, y): Point| Box2::new(x, y, 0., 0.);
        let first = self.body.unwrap_or(dot(self.from[0].0));
        self.from.iter().fold(first, |b, (p, _)| union(b, dot(*p)))
    }

    fn middle(&self) -> Point {
        self.body.map_or_else(|| self.from[0].0, |b| b.center())
    }
}

/// How far from its corners a line can meet a side of this length. On a short
/// one, as of a title alone, it goes nearly to the corner, but not to a `round`
/// one: the line would end beside the shape.
fn corner_room(side: f32, round: bool) -> f32 {
    if side >= 40. {
        8.
    } else if round {
        side / 4.
    } else {
        (side / 4.).min(2.5)
    }
}

fn grown(b: Box2, by: f32) -> Box2 {
    Box2::new(b.x - by, b.y - by, b.w + 2. * by, b.h + 2. * by)
}

fn union(a: Box2, b: Box2) -> Box2 {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (right, bottom) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Box2::new(x, y, right - x, bottom - y)
}

fn meets(a: Box2, b: Box2) -> bool {
    a.x <= b.x + b.w && b.x <= a.x + a.w && a.y <= b.y + b.h && b.y <= a.y + a.h
}

/// Does a level or upright leg pass through the inside of a box?
fn crosses(a: Point, b: Point, r: Box2) -> bool {
    a.0.min(b.0) < r.x + r.w - 0.01
        && a.0.max(b.0) > r.x + 0.01
        && a.1.min(b.1) < r.y + r.h - 0.01
        && a.1.max(b.1) > r.y + 0.01
}

fn blocked(a: Point, b: Point, walls: &[Box2]) -> bool {
    walls.iter().any(|r| crosses(a, b, *r))
}

fn blocked_path(path: &[Point], walls: &[Box2]) -> bool {
    path.windows(2).any(|w| blocked(w[0], w[1], walls))
}

/// A whole path keeps out of both shapes and of everything in the way.
fn clean(path: &[Point], ends: [&Exit; 2], walls: &[Box2]) -> bool {
    let legs = path.len() - 1;
    let square = path
        .windows(2)
        .all(|w| (w[0].0 - w[1].0).abs() < 0.01 || (w[0].1 - w[1].1).abs() < 0.01);
    let turns_back = path.windows(3).any(|w| {
        let (a, b) = (
            (w[1].0 - w[0].0, w[1].1 - w[0].1),
            (w[2].0 - w[1].0, w[2].1 - w[1].1),
        );
        a.0 * b.0 + a.1 * b.1 < -0.01
    });
    square
        && !turns_back
        && path.windows(2).enumerate().all(|(i, w)| {
            !blocked(w[0], w[1], walls)
                && (0..2).all(|k| {
                    let own = if k == 0 { i == 0 } else { i + 1 == legs };
                    ends[k]
                        .body
                        .is_none_or(|b| !crosses(w[0], w[1], if own { b } else { grown(b, 2.) }))
                })
        })
}

/// Has every leg room for its head and its corners?
fn roomy(path: &[Point], ends: [&Exit; 2]) -> bool {
    let legs = path.len().saturating_sub(1);
    if legs == 1 {
        // Without a corner, the head needs no more than itself.
        return length(path) >= ends[0].far.max(ends[1].far) - CORNER;
    }
    legs > 0
        && path.windows(2).enumerate().all(|(i, w)| {
            let first = if i == 0 { ends[0].far } else { LEG };
            let last = if i + 1 == legs { ends[1].far } else { LEG };
            length(w) >= first.max(last) - 0.01
        })
}

/// The middle between two places, but as far from each as it needs.
fn between(a: f32, b: f32, far: [f32; 2]) -> f32 {
    let on = (b - a).signum();
    let (low, high) = (a + on * far[0], b - on * far[1]);
    let middle = (a + b) / 2.;
    if (high - low) * on >= 0. {
        middle.clamp(low.min(high), low.max(high))
    } else {
        middle
    }
}

/// A leg that leaves or reaches a shape goes away from its side, far enough
/// for a bend.
fn leaves_well(from: Point, to: Point, dir: Option<PortDir>, far: f32) -> bool {
    dir.is_none_or(|d| {
        let (x, y) = vector(d);
        (to.0 - from.0) * x + (to.1 - from.1) * y >= far - 0.01
    })
}

fn cost(path: &[Point]) -> f32 {
    length(path) + BEND * path.len().saturating_sub(2) as f32
}

/// A route with at most two bends, when nothing is in the way of one.
fn simple(ends: [&Exit; 2], walls: &[Box2]) -> Option<Vec<Point>> {
    let mut best: Option<(f32, Vec<Point>)> = None;
    let far = ends.map(|e| e.far);
    let strict = ends.iter().any(|e| e.strict);
    let mut offer = |path: Vec<Point>, dirs: [Option<PortDir>; 2]| {
        let path = corners(&path);
        if path.len() < 2 {
            return;
        }
        let n = path.len();
        // A straight line to a folded shape goes into its side, not along it.
        let least = if strict { 1. } else { 0. };
        let far = if n == 2 { [least; 2] } else { far };
        let price = cost(&path);
        if best.as_ref().is_none_or(|(c, _)| price < c - 0.5)
            && leaves_well(path[0], path[1], dirs[0], far[0])
            && leaves_well(path[n - 1], path[n - 2], dirs[1], far[1])
            && (!strict || roomy(&path, ends))
            && clean(&path, ends, walls)
        {
            best = Some((price, path));
        }
    };
    // Straight across, where the two sides face each other.
    if let [Some(a), Some(b)] = ends.map(|e| e.body)
        && ends.iter().any(|e| e.slides)
    {
        let range = |i: usize, level: bool| {
            let (r, at) = (if i == 0 { a } else { b }, ends[i].from[0].0);
            if ends[i].slides {
                let inset = corner_room(if level { r.h } else { r.w }, ends[i].round);
                if level {
                    (r.y + inset, r.y + r.h - inset)
                } else {
                    (r.x + inset, r.x + r.w - inset)
                }
            } else if level {
                (at.1, at.1)
            } else {
                (at.0, at.0)
            }
        };
        for level in [true, false] {
            let ((l0, h0), (l1, h1)) = (range(0, level), range(1, level));
            let (low, high) = (l0.max(l1), h0.min(h1));
            if low > high {
                continue;
            }
            let place = |v: f32| v.clamp(low, high);
            let (ca, cb) = (ends[0].middle(), ends[1].middle());
            let at = if level {
                place((ca.1 + cb.1) / 2.)
            } else {
                place((ca.0 + cb.0) / 2.)
            };
            let side = |i: usize, dir: PortDir| {
                let r = if i == 0 { a } else { b };
                let own = ends[i].from.iter().find(|(_, d)| *d == Some(dir))?;
                Some(match dir {
                    _ if !ends[i].slides => own.0,
                    PortDir::East => (r.x + r.w, at),
                    PortDir::West => (r.x, at),
                    PortDir::South => (at, r.y + r.h),
                    PortDir::North => (at, r.y),
                })
            };
            let dirs = match (level, if level { cb.0 >= ca.0 } else { cb.1 >= ca.1 }) {
                (true, true) => [PortDir::East, PortDir::West],
                (true, false) => [PortDir::West, PortDir::East],
                (false, true) => [PortDir::South, PortDir::North],
                (false, false) => [PortDir::North, PortDir::South],
            };
            if let (Some(p), Some(q)) = (side(0, dirs[0]), side(1, dirs[1])) {
                offer(vec![p, q], dirs.map(Some));
            }
        }
    }
    for &(p, from) in &ends[0].from {
        for &(q, to) in &ends[1].from {
            let (mx, my) = (between(p.0, q.0, far), between(p.1, q.1, far));
            for middle in [
                vec![],
                vec![(q.0, p.1)],
                vec![(p.0, q.1)],
                vec![(mx, p.1), (mx, q.1)],
                vec![(p.0, my), (q.0, my)],
            ] {
                let path = std::iter::once(p).chain(middle).chain([q]).collect();
                offer(path, [from, to]);
            }
        }
    }
    best.map(|(_, path)| path)
}

/// The shortest route with few bends on the lines beside the shapes in the way.
fn search(ends: [&Exit; 2], walls: &[Box2]) -> Option<Vec<Point>> {
    let stub = |i: usize, (p, dir): (Point, Option<PortDir>)| match dir {
        Some(d) => outward_stub_point(p, d, ends[i].body, ends[1 - i].body, ends[i].stub),
        None => p,
    };
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for (i, end) in ends.iter().enumerate() {
        for &exit in &end.from {
            let p = stub(i, exit);
            xs.push(p.0);
            ys.push(p.1);
        }
        if let Some(b) = end.body {
            let b = grown(b, end.stub);
            xs.extend([b.x, b.x + b.w]);
            ys.extend([b.y, b.y + b.h]);
        }
    }
    let (a, b) = (ends[0].middle(), ends[1].middle());
    xs.push((a.0 + b.0) / 2.);
    ys.push((a.1 + b.1) / 2.);
    for r in walls {
        xs.extend([r.x, r.x + r.w]);
        ys.extend([r.y, r.y + r.h]);
    }
    for v in [&mut xs, &mut ys] {
        v.sort_by(f32::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    }
    let index = |v: &[f32], x: f32| v.partition_point(|a| *a < x - 0.005).min(v.len() - 1);
    let (nx, ny) = (xs.len(), ys.len());
    let bodies: Vec<Box2> = ends
        .iter()
        .filter_map(|e| e.body)
        .map(|b| grown(b, 2.))
        .collect();
    let state = |x: usize, y: usize, d: usize| (y * nx + x) * 4 + d;
    let mut price = vec![f32::INFINITY; nx * ny * 4];
    let mut before = vec![usize::MAX; nx * ny * 4];
    let mut open = BinaryHeap::new();
    // Tenths of a pixel keep the order exact and the same on every computer.
    let key = |v: f32| (v * 10.).round() as u64;
    let mut starts = HashMap::new();
    for &exit in &ends[0].from {
        let p = stub(0, exit);
        if blocked(exit.0, p, walls) {
            continue;
        }
        let far = length(&[exit.0, p]);
        for (d, (dir, _)) in DIRS.iter().enumerate() {
            if exit.1.is_some_and(|e| e != *dir) {
                continue;
            }
            let s = state(index(&xs, p.0), index(&ys, p.1), d);
            if far < price[s] {
                price[s] = far;
                starts.insert(s, exit.0);
                open.push(Reverse((key(far), s)));
            }
        }
    }
    let goals: Vec<_> = ends[1]
        .from
        .iter()
        .filter_map(|&exit| {
            let p = stub(1, exit);
            (!blocked(p, exit.0, walls)).then(|| {
                (
                    index(&xs, p.0),
                    index(&ys, p.1),
                    exit.1.map(opposite_dir),
                    exit.0,
                    length(&[p, exit.0]),
                )
            })
        })
        .collect();
    let mut best: Option<(f32, usize, Point)> = None;
    while let Some(Reverse((k, s))) = open.pop() {
        if k > key(price[s]) {
            continue;
        }
        if best.is_some_and(|(c, ..)| price[s] >= c) {
            break;
        }
        let (d, x, y) = (s % 4, s / 4 % nx, s / 4 / nx);
        for &(gx, gy, arrive, end, far) in &goals {
            if (gx, gy) != (x, y) || arrive == Some(opposite_dir(DIRS[d].0)) {
                continue;
            }
            let bend = if arrive.is_none_or(|a| a == DIRS[d].0) {
                0.
            } else {
                BEND
            };
            let total = price[s] + far + bend;
            if best.is_none_or(|(c, ..)| total < c) {
                best = Some((total, s, end));
            }
        }
        for (n, (dir, (dx, dy))) in DIRS.iter().enumerate() {
            if *dir == opposite_dir(DIRS[d].0) {
                continue;
            }
            let (Some(u), Some(v)) = (
                x.checked_add_signed(*dx as isize).filter(|u| *u < nx),
                y.checked_add_signed(*dy as isize).filter(|v| *v < ny),
            ) else {
                continue;
            };
            let (p, q) = ((xs[x], ys[y]), (xs[u], ys[v]));
            let next =
                price[s] + (q.0 - p.0).abs() + (q.1 - p.1).abs() + if n == d { 0. } else { BEND };
            let t = state(u, v, n);
            if next < price[t] - 0.01 && !blocked(p, q, walls) && !blocked(p, q, &bodies) {
                price[t] = next;
                before[t] = s;
                open.push(Reverse((key(next), t)));
            }
        }
    }
    let (_, mut s, end) = best?;
    let mut path = vec![end];
    loop {
        path.push((xs[s / 4 % nx], ys[s / 4 / nx]));
        if before[s] == usize::MAX {
            path.push(*starts.get(&s)?);
            break;
        }
        s = before[s];
    }
    path.reverse();
    Some(corners(&path))
}

/// The best route past `walls`, which are the boxes of everything else.
fn around_walls(ends: [&Exit; 2], walls: &[Box2]) -> Option<Vec<Point>> {
    around_near(ends, walls, &mut Box2::default())
}

/// `around_walls`, which adds to `asked` where it looked for walls. One that is
/// not there makes no difference to the route.
fn around_near(ends: [&Exit; 2], walls: &[Box2], asked: &mut Box2) -> Option<Vec<Point>> {
    // A route with few bends stays between the two shapes.
    let around = union(ends[0].hull(), ends[1].hull());
    *asked = union(*asked, around);
    let near: Vec<Box2> = walls
        .iter()
        .filter(|b| meets(around, **b))
        .copied()
        .collect();
    if let Some(path) = simple(ends, &near) {
        return Some(path);
    }
    // Only what is met on the way is worth going around.
    let mut met: Vec<Box2> = Vec::new();
    for _ in 0..12 {
        let path = search(ends, &met)?;
        for &(x, y) in &path {
            *asked = union(*asked, Box2::new(x, y, 0., 0.));
        }
        let found = met.len();
        for r in walls {
            if path.windows(2).any(|w| crosses(w[0], w[1], *r)) && !met.contains(r) {
                met.push(*r);
            }
        }
        if met.len() == found {
            return Some(path);
        }
        if met.len() > 64 {
            break;
        }
    }
    None
}

/// The best route with room in every leg. The shortest one of all can lack
/// that, so then each pair of places is tried.
fn roomy_route(ends: [&Exit; 2], walls: &[Box2], asked: &mut Box2) -> Option<Vec<Point>> {
    let fits = |path: &Vec<Point>| roomy(path, ends) && clean(path, ends, walls);
    // Without any route, no pair has one either.
    let path = around_near(ends, walls, asked)?;
    if fits(&path) {
        return Some(path);
    }
    let only = |e: &Exit, place| Exit {
        from: vec![place],
        body: e.body,
        slides: false,
        round: e.round,
        far: e.far,
        stub: e.stub,
        strict: e.strict,
    };
    let mut best: Option<Vec<Point>> = None;
    for a in &ends[0].from {
        for b in &ends[1].from {
            let apart = (a.0.0 - b.0.0).abs() + (a.0.1 - b.0.1).abs();
            if best.as_ref().is_some_and(|path| cost(path) <= apart) {
                continue;
            }
            let a = only(ends[0], *a);
            let path = around_near([&a, &only(ends[1], *b)], walls, asked).filter(fits);
            if let Some(path) = path
                && best.as_ref().is_none_or(|b| cost(&path) < cost(b) - 0.5)
            {
                best = Some(path);
            }
        }
    }
    best
}

/// `roomy_route` to a folded shape. With `level`, a straight line also counts
/// that does not leave from the middle of the other shape.
fn folded_route(
    exits: &mut [Exit; 2],
    level: bool,
    walls: &[Box2],
    asked: &mut Box2,
) -> Option<Vec<Point>> {
    let path = roomy_route([&exits[0], &exits[1]], walls, asked);
    if !level || path.as_ref().is_some_and(|path| path.len() == 2) {
        return path;
    }
    for e in exits.iter_mut() {
        e.slides = true;
    }
    let straight = simple([&exits[0], &exits[1]], walls).filter(|path| path.len() == 2);
    for e in exits.iter_mut() {
        e.slides = false;
    }
    straight.or(path)
}

/// The most routes to folded shapes that are kept, and the most walls with them.
const KEPT_ROUTES: usize = 16_000;
const KEPT_WALLS: usize = 200_000;

/// A route to a folded shape that was found before.
struct Kept {
    /// Where the search looked for walls, and those that it found there.
    asked: Box2,
    walls: Vec<Box2>,
    path: Option<Vec<Point>>,
    number: u64,
    /// The last drawing of a whole page that used it, if any.
    used: Option<u64>,
}

#[derive(Default)]
struct KeptRoutes {
    /// By the ends of the route.
    routes: HashMap<Rc<[u32]>, VecDeque<Kept>>,
    /// The oldest first, about: one that has to stay moves to the back. Some of
    /// them can be gone already, and count until they get to the front.
    order: VecDeque<(Rc<[u32]>, u64)>,
    /// How many walls there are in all of `routes`.
    walls: usize,
    /// The number of the next route.
    next: u64,
    /// The number of this drawing of a whole page, or of the last one.
    pass: u64,
    /// The whole page is being drawn, not only some of its lines.
    whole: bool,
}

impl KeptRoutes {
    fn begin(&mut self, whole: bool) {
        self.whole = whole;
        self.pass += u64::from(whole);
    }

    fn find(&mut self, ends: &[u32], walls: &[Box2]) -> Option<Option<Vec<Point>>> {
        let pass = self.whole.then_some(self.pass);
        let same = |k: &&mut Kept| walls.iter().filter(|w| meets(k.asked, **w)).eq(&k.walls);
        let kept = self.routes.get_mut(ends)?.iter_mut().find(same)?;
        kept.used = pass.or(kept.used);
        Some(kept.path.clone())
    }

    /// Keep a route, if there is room for it in these limits.
    fn keep(
        &mut self,
        ends: Vec<u32>,
        (asked, walls): (Box2, Vec<Box2>),
        path: Option<Vec<Point>>,
        limits: (usize, usize),
    ) {
        if !self.make_room(walls.len(), limits) {
            return;
        }
        let ends: Rc<[u32]> = ends.into();
        let number = self.next;
        self.next += 1;
        self.walls += walls.len();
        self.order.push_back((ends.clone(), number));
        let same_ends = self.routes.entry(ends).or_default();
        same_ends.push_back(Kept {
            asked,
            walls,
            path,
            number,
            used: self.whole.then_some(self.pass),
        });
        // With names in the way and without, before a drag and during it.
        if same_ends.len() > 4
            && let Some(old) = same_ends.pop_front()
        {
            self.walls -= old.walls.len();
        }
    }

    /// Drop the oldest routes until there is room for one with `more` walls.
    /// Those of the last drawing of the page stay: when a page needs more than
    /// fits, dropping them would leave none that the next drawing can use. What a
    /// drag needs for its own lines does not stay.
    fn make_room(&mut self, more: usize, (routes, walls): (usize, usize)) -> bool {
        let mut spared = 0;
        while self.order.len() >= routes || self.walls + more > walls {
            let Some((ends, number)) = self.order.pop_front() else {
                return false;
            };
            let Some(same_ends) = self.routes.get_mut(&ends) else {
                continue;
            };
            let Some(at) = same_ends.iter().position(|k| k.number == number) else {
                continue;
            };
            if same_ends[at].used.is_some_and(|used| used + 1 >= self.pass) {
                self.order.push_back((ends, number));
                spared += 1;
                if spared == 8 {
                    return false;
                }
                continue;
            }
            if let Some(old) = same_ends.remove(at) {
                self.walls -= old.walls.len();
            }
            if same_ends.is_empty() {
                self.routes.remove(&ends);
            }
        }
        true
    }
}

thread_local! {
    /// Pages are copied for a preview or for dark colors, so this is not in the
    /// page.
    static KEPT: RefCell<KeptRoutes> = RefCell::default();
}

/// Free the routes to folded shapes that are kept for the next drawing of a
/// page. For when a file is closed.
pub fn forget_routes() {
    KEPT.take();
}

/// Lines to folded shapes are about to be routed: those of the `whole` page, or
/// only some of them, as in a drag.
pub(super) fn begin_routes(whole: bool) {
    KEPT.with_borrow_mut(|kept| kept.begin(whole));
}

/// `folded_route`, or what it found before for the same ends, as long as
/// nothing changed where it looked. That is always the route it would find now.
fn kept_route(exits: &mut [Exit; 2], level: bool, walls: &[Box2]) -> Option<Vec<Point>> {
    let mut key = vec![u32::from(level)];
    for e in exits.iter() {
        // The count keeps the places of one end apart from the other's.
        key.push(e.from.len() as u32);
        key.extend([e.slides, e.round, e.strict].map(u32::from));
        key.extend([e.far, e.stub].map(f32::to_bits));
        let body = e.body.map(|b| [b.x, b.y, b.w, b.h].map(f32::to_bits));
        key.push(body.is_some().into());
        key.extend(body.into_iter().flatten());
        for ((x, y), dir) in &e.from {
            let dir = dir.map_or(u32::MAX, |d| d as u32);
            key.extend([x.to_bits(), y.to_bits(), dir]);
        }
    }
    if let Some(path) = KEPT.with_borrow_mut(|kept| kept.find(&key, walls)) {
        return path;
    }
    let mut asked = union(exits[0].hull(), exits[1].hull());
    let path = folded_route(exits, level, walls, &mut asked);
    // A little more, for what rounding takes off.
    let asked = grown(asked, 1.);
    let near = walls
        .iter()
        .filter(|w| meets(asked, **w))
        .copied()
        .collect();
    let limits = (KEPT_ROUTES, KEPT_WALLS);
    KEPT.with_borrow_mut(|kept| kept.keep(key, (asked, near), path.clone(), limits));
    path
}

/// A level or upright line that a lane, a pool or another container draws.
struct Rule {
    upright: bool,
    at: f32,
    from: f32,
    to: f32,
}

/// Move the parts between two bends off the borders that run beside them, no
/// farther than it takes. Where there is not enough room, they go where the
/// gap is widest. `fits` says whether a line can run like this at all, and
/// `stops` are the places, across and down, where something is in the way.
fn spaced(
    mut path: Vec<Point>,
    rules: &[Rule],
    stops: [&[f32]; 2],
    fits: impl Fn(&[Point]) -> bool,
) -> Vec<Point> {
    let far = length(&path) + 2. * STUB;
    let mut moved = false;
    for i in 1..path.len().saturating_sub(2) {
        let (a, b) = (path[i], path[i + 1]);
        let upright = (a.0 - b.0).abs() < 0.01;
        if upright == ((a.1 - b.1).abs() < 0.01) {
            continue;
        }
        let along = |p: Point| if upright { p.1 } else { p.0 };
        let across = |p: Point| if upright { p.0 } else { p.1 };
        let (low, high) = (along(a).min(along(b)), along(a).max(along(b)));
        let beside: Vec<f32> = rules
            .iter()
            .filter(|r| r.upright == upright && r.from < high && low < r.to)
            .map(|r| r.at)
            .collect();
        let gap = |v: f32| {
            let near = beside.iter().map(|at| (at - v).abs());
            near.fold(BORDER_CLEAR, f32::min)
        };
        let now = across(a);
        if gap(now) >= BORDER_CLEAR - 0.01 {
            continue;
        }
        let near = |v: &f32| (v - now).abs() < 100.;
        let mut places: Vec<f32> = beside
            .iter()
            .flat_map(|at| [at - BORDER_CLEAR, at + BORDER_CLEAR])
            .chain(stops[usize::from(!upright)].iter().copied())
            .filter(near)
            .collect();
        let mut sorted: Vec<f32> = beside.iter().copied().filter(near).collect();
        sorted.sort_by(f32::total_cmp);
        places.extend(sorted.windows(2).map(|w| (w[0] + w[1]) / 2.));
        // As close on both sides, it stays with the shape it comes from. That
        // must not hang on a rounding error, or it would jump while dragged.
        let home = across(path[0]) - now;
        let price = |v: f32| (v - now).abs() - f32::from((v - now) * home > 0.);
        let mut best = (gap(now), 0., None);
        for v in places {
            let (room, price) = (gap(v), price(v));
            let better =
                room > best.0 + 0.1 || room > best.0 - 0.1 && best.2.is_some() && price < best.1;
            if !better {
                continue;
            }
            let mut other = path.clone();
            for p in &mut other[i..=i + 1] {
                *(if upright { &mut p.0 } else { &mut p.1 }) = v;
            }
            if length(&other) <= far && fits(&other) {
                best = (room, price, Some(other));
            }
        }
        if let Some(other) = best.2 {
            path = other;
            moved = true;
        }
    }
    if moved { corners(&path) } else { path }
}

/// Where the name of a lane, a pool or a table is written.
fn name_box(n: &DiagramNode, b: Box2) -> Option<Box2> {
    if n.label.trim().is_empty() || !n.source_style.titled() || n.rotation_deg != 0. {
        return None;
    }
    Some(name_in(
        n,
        n.source_style.at(n.kind, n.radius, b).ok()?.text_rect,
    ))
}

/// About how much of its title the name of a shape takes.
pub(super) fn name_in(n: &DiagramNode, title: Box2) -> Box2 {
    let letters = n.label.lines().map(|l| l.chars().count()).max();
    let letters = letters.unwrap_or(0);
    let long = letters as f32 * n.font_size * 0.6;
    let high = n.label.lines().count() as f32 * n.font_size * 1.4;
    let upright = style_value(&n.source_style, "horizontal") == Some("0");
    let (w, h) = if upright { (high, long) } else { (long, high) };
    let (w, h) = (w.min(title.w), h.min(title.h));
    let (x, y) = title.center();
    let x = match crate::formats::drawio::said(&n.source_style, "align") {
        Some("left") if !upright => title.x + w / 2.,
        Some("right") if !upright => title.x + title.w - w / 2.,
        _ => x,
    };
    Box2::new(x - w / 2., y - h / 2., w, h)
}

/// A page as automatic routes see it, with some shapes already moved.
pub(crate) struct Scene<'a> {
    page: &'a DiagramPage,
    moved: &'a HashMap<u64, Box2>,
    index: HashMap<u64, usize>,
    /// Every shape in the way, and how far it was moved.
    shapes: Vec<(u64, Box2, Point)>,
    /// Those of them that were moved.
    movers: Vec<Box2>,
    labels: Vec<(u64, Box2)>,
    /// Lanes are parts of a pool: a line between two of them crosses others.
    lanes: HashSet<u64>,
    /// The shapes that hold others, by their place on the page.
    holders: Vec<usize>,
    hidden: super::state::Hidden,
}

impl<'a> Scene<'a> {
    pub fn new(page: &'a DiagramPage, moved: &'a HashMap<u64, Box2>) -> Self {
        Self::seen(page, moved, true)
    }

    /// Without the labels of other lines, which need all lines to be drawn.
    pub fn unlabelled(page: &'a DiagramPage, moved: &'a HashMap<u64, Box2>) -> Self {
        Self::seen(page, moved, false)
    }

    fn seen(page: &'a DiagramPage, moved: &'a HashMap<u64, Box2>, labels: bool) -> Self {
        let hidden = page.hidden();
        let place = |n: &DiagramNode| moved.get(&n.id).copied().unwrap_or(n.bounds);
        let shapes: Vec<_> = page
            .nodes
            .iter()
            .filter(|n| !n.group && !hidden.contains(&n.id) && !page.layers[n.layer].hidden)
            .map(|n| {
                let mut b = rotated_aabb(place(n), n.rotation_deg);
                if (n.cloud_style.is_some() || n.picture.is_some()) && !n.label.trim().is_empty() {
                    // The caption below a picture.
                    b.h += n.font_size.max(8.) * 1.4 * n.label.lines().count() as f32 + 4.;
                }
                let to = place(n);
                (n.id, b, (to.x - n.bounds.x, to.y - n.bounds.y))
            })
            .collect();
        let labelled = |e: &&DiagramEdge| labels && e.has_labels() && !e.hidden(&hidden);
        let named: HashSet<u64> = page.edges.iter().filter(labelled).map(|e| e.id).collect();
        let labels = if named.is_empty() || named.len() > 400 {
            Vec::new()
        } else {
            resolve_connectors(page, Some(&named), true)
                .into_iter()
                .flat_map(ResolvedConnector::spots)
                .map(|spot| (spot.edge, spot.bounds))
                .collect()
        };
        Self {
            page,
            moved,
            index: page
                .nodes
                .iter()
                .enumerate()
                .map(|(i, n)| (n.id, i))
                .collect(),
            movers: shapes
                .iter()
                .filter(|(id, ..)| moved.contains_key(id))
                .map(|(_, b, _)| *b)
                .collect(),
            shapes,
            labels,
            lanes: page.all_lanes(),
            holders: page
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| {
                    (n.takes_shapes() || n.source_style.titled())
                        && !hidden.contains(&n.id)
                        && !page.layers[n.layer].hidden
                })
                .map(|(i, _)| i)
                .collect(),
            hidden,
        }
    }

    /// The straight lines that the containers around here draw, and any other
    /// shape that an end of the connector lies in.
    fn rules(&self, own: [Option<u64>; 2], ends: [&Exit; 2], path: &[Point]) -> Vec<Rule> {
        let dot = |(x, y): Point| Box2::new(x, y, 0., 0.);
        let area = path.iter().fold(dot(path[0]), |b, p| union(b, dot(*p)));
        let area = grown(area, BORDER_CLEAR);
        let held = |b: Box2| {
            ends.iter().any(|e| {
                let (x, y) = e.middle();
                b.contains(x, y)
            })
        };
        let around = self
            .shapes
            .iter()
            .filter(|(id, b, _)| !own.contains(&Some(*id)) && held(*b))
            .filter_map(|(id, ..)| self.index.get(id).copied());
        let mut rules = Vec::new();
        for i in self.holders.iter().copied().chain(around) {
            let n = &self.page.nodes[i];
            let b = self.moved.get(&n.id).copied().unwrap_or(n.bounds);
            let shown = n.stroke_width > 0. || n.fill.is_some();
            // Turned a little, or round, it has no border that runs like a line.
            let turn = n.rotation_deg.rem_euclid(90.);
            let square = turn.min(90. - turn) < 0.01 && n.source_style.border().is_box();
            let r = rotated_aabb(b, n.rotation_deg);
            if !shown || !square || !meets(r, area) || own.contains(&Some(n.id)) {
                continue;
            }
            let mut line = |upright: bool, at: f32, from: f32, to: f32| {
                rules.push(Rule {
                    upright,
                    at,
                    from,
                    to,
                });
            };
            for at in [r.x, r.x + r.w] {
                line(true, at, r.y, r.y + r.h);
            }
            for at in [r.y, r.y + r.h] {
                line(false, at, r.x, r.x + r.w);
            }
            // The line below or beside the title.
            if n.source_style.titled()
                && n.rotation_deg == 0.
                && let Ok(g) = n.source_style.at(n.kind, n.radius, b)
            {
                let t = g.text_rect;
                for at in [t.x, t.x + t.w] {
                    line(true, at, b.y, b.y + b.h);
                }
                for at in [t.y, t.y + t.h] {
                    line(false, at, b.x, b.x + b.w);
                }
            }
        }
        rules
    }

    /// The names of the lanes, and of what an end lies in. The rest of these
    /// shapes is not in the way of a line.
    fn names(&self, ends: [&Exit; 2]) -> Vec<Box2> {
        let named = self.holders.iter().filter_map(|i| {
            let n = &self.page.nodes[*i];
            let b = self.moved.get(&n.id).copied().unwrap_or(n.bounds);
            let holds = |e: &Exit| {
                let (x, y) = e.middle();
                b.contains(x, y)
            };
            if !self.lanes.contains(&n.id) && !ends.into_iter().any(holds) {
                return None;
            }
            Some(grown(name_box(n, b)?, LABEL_CLEAR))
        });
        named
            .filter(|r| {
                let on = |e: &&Exit| e.from.iter().any(|(p, _)| r.contains(p.0, p.1));
                !ends.iter().any(on)
            })
            .collect()
    }

    /// The route, clear of the borders of what the connector lies in.
    fn off_borders(
        &self,
        edge: &DiagramEdge,
        ends: [&Exit; 2],
        walls: &[Box2],
        path: Vec<Point>,
    ) -> Vec<Point> {
        let n = path.len();
        if n < 4 {
            return path;
        }
        let own = [edge.from_node, edge.to_node].map(|t| t.map(|(id, _)| id));
        let rules = self.rules(own, ends, &path);
        if rules.is_empty() {
            return path;
        }
        // What the route runs into already keeps it from nothing, but it stays
        // off the shape that stands in the room around a wall.
        let walls: Vec<Box2> = walls
            .iter()
            .flat_map(|r| [*r, grown(*r, 1. - CLEAR)])
            .filter(|r| r.w > 0. && r.h > 0. && !blocked_path(&path, &[*r]))
            .collect();
        let walls = &walls[..];
        let itself = own[0].is_some() && own[0] == own[1];
        let bodies = || ends.into_iter().filter_map(|e| e.body);
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        let near = [2., 8.].into_iter();
        let around = near.flat_map(|by| bodies().map(move |b| grown(b, by)));
        for r in walls.iter().copied().chain(around) {
            xs.extend([r.x, r.x + r.w]);
            ys.extend([r.y, r.y + r.h]);
        }
        for (p, far) in [(path[0], ends[0].far), (path[n - 1], ends[1].far)] {
            xs.extend([p.0 - far, p.0 + far]);
            ys.extend([p.1 - far, p.1 + far]);
        }
        let dirs = [(0, path[0]), (1, path[n - 1])].map(|(i, p)| {
            let exit = ends[i].from.iter().find(|(at, _)| same(*at, p));
            exit.and_then(|(_, dir)| *dir)
        });
        spaced(path, &rules, [&xs, &ys], |path| {
            let n = path.len();
            if itself {
                // Its ends touch the shape, the rest goes around it.
                return path.windows(2).enumerate().all(|(i, w)| {
                    let by = if i == 0 || i + 2 == n { 0. } else { 8. };
                    bodies().all(|b| !crosses(w[0], w[1], grown(b, by)))
                }) && !blocked_path(path, walls);
            }
            leaves_well(path[0], path[1], dirs[0], ends[0].far)
                && leaves_well(path[n - 1], path[n - 2], dirs[1], ends[1].far)
                && (!ends.iter().any(|e| e.strict) || roomy(path, ends))
                && clean(path, ends, walls)
        })
    }

    fn site(&self, id: u64) -> Option<Site> {
        let node = &self.page.nodes[*self.index.get(&id)?];
        Some(match self.moved.get(&id) {
            Some(b) if *b != node.bounds => {
                let mut node = node.clone();
                node.bounds = *b;
                Site::of(&node)
            }
            _ => Site::of(node),
        })
    }

    /// Does the outline of this shape, in the box `b`, stay away from its corners?
    fn round(&self, id: u64, b: Box2) -> bool {
        let Some(n) = self.index.get(&id).map(|i| &self.page.nodes[*i]) else {
            return false;
        };
        let style = &n.source_style;
        let rounded = if style.is_empty() {
            match n.kind {
                NodeKind::Rectangle | NodeKind::TextBox => false,
                NodeKind::RoundedRect => true,
                _ => return true,
            }
        } else {
            match crate::shapes::key(style) {
                "rectangle" | "text" | "partialRectangle" | "process" | "internalStorage"
                | "swimlane" | "table" => {
                    crate::formats::drawio::said(style, "rounded") == Some("1")
                }
                _ => return true,
            }
        };
        // Up to here, a line close to the corner ends a pixel off at most.
        rounded && n.corner_radius_in(b) > 6.
    }

    fn walls(&self, edge: &DiagramEdge, ends: [&Exit; 2], labels: bool) -> Vec<Box2> {
        let own = [edge.from_node, edge.to_node].map(|t| t.map(|(id, _)| id));
        let clear = |b: Box2, id: u64| {
            !own.contains(&Some(id))
                && !ends.iter().any(|e| {
                    let (x, y) = e.middle();
                    // What holds an end, and what an end holds, is not in the way.
                    b.contains(x, y)
                        || e.from.len() == 1 && b.contains(e.from[0].0.0, e.from[0].0.1)
                        || e.body.is_some_and(|r| {
                            r.contains(b.x, b.y) && r.contains(b.x + b.w, b.y + b.h)
                        })
                })
        };
        // Keep less room where a shape stands close to an end.
        let room = |b: Box2, wide: f32| {
            let near = ends
                .iter()
                .flat_map(|e| {
                    let b = grown(b, wide);
                    e.from.iter().filter(move |(p, _)| b.contains(p.0, p.1))
                })
                .next()
                .is_some();
            grown(b, if near { 1. } else { wide })
        };
        let shapes = self
            .shapes
            .iter()
            .filter(|(id, b, _)| !self.lanes.contains(id) && clear(*b, *id))
            .map(|(_, b, _)| room(*b, CLEAR));
        let labels = self
            .labels
            .iter()
            .filter(|(id, _)| labels && *id != edge.id)
            .map(|(_, b)| room(*b, LABEL_CLEAR));
        shapes.chain(labels).collect()
    }

    /// Where a connector can leave the shape at its start, or at its end.
    fn exit(&self, edge: &DiagramEdge, i: usize, site: Option<&Site>) -> Option<Exit> {
        let (node, fixing, point) = if i == 0 {
            (edge.from_node, edge.from_fixing, edge.from_point)
        } else {
            (edge.to_node, edge.to_fixing, edge.to_point)
        };
        let port = node.map_or(Port::Center, |(_, port)| port);
        let mut exit = Exit::of(site, port, fixing, point)?;
        if let (true, Some((id, _)), Some(site)) = (exit.slides, node, site) {
            exit.round = self.round(id, site.b);
        }
        if let Some(site) = site {
            exit.constrain(edge.barred(i, site));
        }
        Some(exit)
    }

    /// The bends of an automatic connector where its shapes are now. A route
    /// keeps its form until another one is clearly better.
    pub fn bends(&self, edge: &DiagramEdge) -> Vec<Point> {
        // After an endpoint moves, bends to the hidden child would take
        // draw.io past the folded title. Let it route to the visible end.
        // The empty route still carries rosoomRoute=0 for reopening.
        if [edge.from_node, edge.to_node]
            .into_iter()
            .flatten()
            .any(|(id, _)| self.hidden.in_folded(id))
            && !edge.hidden(&self.hidden)
        {
            return Vec::new();
        }
        let sites = [edge.from_node, edge.to_node].map(|t| t.and_then(|(id, _)| self.site(id)));
        let exits = [0, 1].map(|i| self.exit(edge, i, sites[i].as_ref()));
        let [Some(from), Some(to)] = &exits else {
            return edge.waypoints.clone();
        };
        if let (Some((a, _)), Some((b, _))) = (edge.from_node, edge.to_node)
            && a == b
            && let Some(site) = &sites[0]
        {
            let ends = [from, to];
            let mut walls = self.walls(edge, ends, true);
            walls.extend(self.names(ends));
            let path = self.off_borders(edge, ends, &walls, loop_around(site.around(), ends));
            return path[1..path.len() - 1].to_vec();
        }
        let ends = [from, to];
        let mut found = None;
        let names = self.names(ends);
        for labels in [true, false] {
            if labels && self.labels.is_empty() && names.is_empty() {
                continue;
            }
            let mut walls = self.walls(edge, ends, labels);
            if labels {
                walls.extend(&names);
            }
            if let Some(best) = around_walls(ends, &walls) {
                let path = match kept(&edge.waypoints, ends, &walls) {
                    Some(old)
                        if old.len() <= best.len()
                            && length(&old) <= length(&best) * 1.15 + STUB =>
                    {
                        old
                    }
                    _ => best,
                };
                found = Some(self.off_borders(edge, ends, &walls, path));
                break;
            }
        }
        let path = found.unwrap_or_else(|| {
            // Boxed in: at least stay clear of the two shapes themselves.
            let path = around_walls(ends, &[]).unwrap_or_else(|| {
                let (p, q) = (from.from[0], to.from[0]);
                let middle = orthogonal_elbows(p.0, q.0, p.1, q.1, from.body, to.body);
                std::iter::once(p.0).chain(middle).chain([q.0]).collect()
            });
            let mut walls = self.walls(edge, ends, true);
            walls.extend(&names);
            self.off_borders(edge, ends, &walls, path)
        });
        let n = path.len();
        if n > 2 {
            path[1..n - 1].to_vec()
        } else if let [p, q] = path[..]
            && (from.slides || to.slides)
            && ![from.middle(), to.middle()].iter().all(|c| {
                (c.0 - p.0).abs().max((c.0 - q.0).abs()) < 0.01
                    || (c.1 - p.1).abs().max((c.1 - q.1).abs()) < 0.01
            })
        {
            // It says where it runs, unless that is from one middle to the
            // other.
            on_line(p, q).to_vec()
        } else {
            Vec::new()
        }
    }

    /// Separate parallel runs when drawing or rerouting. Check the resolved path, since a
    /// floating terminal can slide when its first or last bend moves.
    fn separate(&self, edge: &mut DiagramEdge, used: &[Vec<Point>]) {
        if used.is_empty() {
            return;
        }
        let page = self.page;
        let mut path = corners(&page.outline(edge));
        if path.len() < 2 {
            return;
        }
        let sites = [edge.from_node, edge.to_node].map(|t| t.and_then(|(id, _)| self.site(id)));
        let [Some(a), Some(b)] = [0, 1].map(|i| self.exit(edge, i, sites[i].as_ref())) else {
            return;
        };
        let ends = [&a, &b];
        let mut walls = self.walls(edge, ends, true);
        walls.extend(self.names(ends));
        let straight = path.len() == 2;
        let shared = |p: Point, q: Point| {
            let vertical = (p.0 - q.0).abs() < 0.01;
            let axes = |v: Point| if vertical { v } else { (v.1, v.0) };
            let ((x, y), (_, z)) = (axes(p), axes(q));
            used.iter().any(|line| {
                line.windows(2).enumerate().any(|(i, w)| {
                    // A line that branches away from a common port may share
                    // its first or last leg. Keep the through line straight.
                    // Two coincident straight lines still need separate runs.
                    if straight
                        && line.len() > 2
                        && ((i == 0 && (same(w[0], p) || same(w[0], q)))
                            || (i + 2 == line.len() && (same(w[1], p) || same(w[1], q))))
                    {
                        return false;
                    }
                    let ((u, v), (s, t)) = (axes(w[0]), axes(w[1]));
                    (u - s).abs() < 0.01
                        && (u - x).abs() < LEG - 0.01
                        && y.max(z).min(v.max(t)) - y.min(z).max(v.min(t)) > 1.
                })
            })
        };
        let last = path.len() - 2;
        for i in 0..=last {
            let (p, q) = (path[i], path[i + 1]);
            if !shared(p, q) {
                continue;
            }
            let vertical = (p.0 - q.0).abs() < 0.01;
            let slide = (i != 0 || a.slides) && (i != last || b.slides);
            if !slide && !straight {
                continue;
            }
            for step in [1., -1., 2., -2., 3., -3., 4., -4.] {
                let shift = |v: Point| {
                    if vertical {
                        (v.0 + LEG * step, v.1)
                    } else {
                        (v.0, v.1 + LEG * step)
                    }
                };
                let mut trial = path.clone();
                let mut run = i;
                if slide {
                    trial[i] = shift(p);
                    trial[i + 1] = shift(q);
                } else {
                    // Keep short common stubs at two fixed terminals.
                    let distance = length(&path);
                    if distance < 2. * STUB + LEG {
                        break;
                    }
                    let dx = (q.0 - p.0) * STUB / distance;
                    let dy = (q.1 - p.1) * STUB / distance;
                    let (s, t) = ((p.0 + dx, p.1 + dy), (q.0 - dx, q.1 - dy));
                    trial = vec![p, s, shift(s), shift(t), t, q];
                    run = 2;
                }
                if shared(trial[run], trial[run + 1])
                    || !clean(&trial, ends, &walls)
                    || !roomy(&trial, ends)
                {
                    continue;
                }
                let mut candidate = edge.clone();
                candidate.waypoints = if trial.len() == 2 {
                    on_line(trial[0], trial[1]).to_vec()
                } else {
                    trial[1..trial.len() - 1].to_vec()
                };
                let actual = corners(&page.outline(&candidate));
                if actual.len() == trial.len()
                    && actual.iter().zip(&trial).all(|(&v, &w)| same(v, w))
                {
                    *edge = candidate;
                    path = trial;
                    break;
                }
            }
        }
    }

    /// Give an automatic connector its route.
    pub fn route(&self, edge: &mut DiagramEdge) {
        if !edge.auto_route {
            return;
        }
        let bends = self.bends(edge);
        if bends != edge.waypoints {
            edge.waypoints = bends;
            edge.local_waypoints = None;
        }
    }

    /// Give an automatic connector its route to a folded shape at the ends in
    /// `folded`. It may meet any side of that, straight and with room for its
    /// head.
    pub(super) fn route_to_folded(&self, edge: &mut DiagramEdge, folded: [bool; 2]) {
        if !edge.auto_route {
            return;
        }
        let Some(path) = self.folded_path(edge, folded) else {
            return self.route(edge);
        };
        let n = path.len();
        for (i, at) in [path[0], path[n - 1]].into_iter().enumerate() {
            let end = if i == 0 {
                &mut edge.from_node
            } else {
                &mut edge.to_node
            };
            let Some((id, port)) = end else { continue };
            // A floating end would leave from the middle of its shape, with a
            // step to a straight line beside that.
            if !(folded[i] || n == 2 && *port == Port::Floating) {
                continue;
            }
            let Some(place) = self.site(*id).and_then(|s| s.port_at(at)) else {
                return self.route(edge);
            };
            *port = place;
            if i == 0 {
                edge.from_fixing = Fixing::default();
            } else {
                edge.to_fixing = Fixing::default();
            }
        }
        edge.waypoints = path[1..n - 1].to_vec();
        edge.local_waypoints = None;
    }

    fn folded_path(&self, edge: &DiagramEdge, folded: [bool; 2]) -> Option<Vec<Point>> {
        let nodes = [edge.from_node, edge.to_node].map(|t| t.map(|(id, _)| id));
        if nodes[0] == nodes[1] {
            return None;
        }
        let sites = nodes.map(|id| id.and_then(|id| self.site(id)));
        let mut stroke = edge.stroke.clone();
        stroke.sleek = edge.sleek;
        let far = [stroke.start_arrow, stroke.end_arrow].map(f32::from);
        let far = [0, 1].map(|i| {
            // The line itself ends where the border begins.
            far[i] * crate::arrow::head_size(&stroke, i == 0).0 + CORNER + 2.
        });
        // From the middle of its sides, if the other end is folded as well.
        let open = |i: usize| {
            let site = sites[i].as_ref();
            if folded[i] {
                Exit::of(site, Port::Floating, Fixing::default(), None)
            } else {
                self.exit(edge, i, site)
            }
        };
        let (first, last) = (open(0)?, open(1)?);
        let mut exits = [first, last];
        let toward = [exits[1].from.clone(), exits[0].from.clone()];
        let mut slides = [false; 2];
        for (i, exit) in exits.iter_mut().enumerate() {
            slides[i] = exit.slides;
            if folded[i] {
                let step = far[1 - i].max(STUB);
                *exit = Exit::folded(sites[i].as_ref()?, &toward[i], step);
                exit.constrain(edge.barred(i, sites[i].as_ref()?));
            }
            exit.slides = false;
            exit.far = far[i];
        }
        let ends = [&exits[0], &exits[1]];
        let shapes = self.walls(edge, ends, true);
        let mut names = self.names(ends);
        names.retain(|r| {
            // The title of the folded shape itself reaches to its border.
            let (x, y) = r.center();
            !ends
                .iter()
                .any(|e| e.strict && e.body.is_some_and(|b| b.contains(x, y)))
        });
        let named: Vec<Box2> = shapes.iter().chain(&names).copied().collect();
        let mut around = vec![&shapes[..]];
        if !names.is_empty() {
            around.insert(0, &named);
        }
        let level = slides[0] && slides[1];
        // Full room, then less at the other shape, then less at both.
        let eased = [0, 1].map(|i| if folded[i] { far[i] } else { LEG });
        let steps = [far, eased, [LEG; 2]];
        let mut find = |step: usize, walls: &[Box2]| {
            for (exit, far) in exits.iter_mut().zip(steps[step]) {
                exit.far = far;
                exit.stub = if step == 0 { far.max(STUB) } else { far };
            }
            let path = kept_route(&mut exits, level, walls)?;
            Some(self.off_borders(edge, [&exits[0], &exits[1]], walls, path))
        };
        if let Some(path) = around.iter().find_map(|walls| find(0, walls)) {
            return Some(path);
        }
        // Close to each other, straight is best, with a short line.
        let short = |path: &Vec<Point>| path.len() == 2;
        if let Some(path) = find(2, &shapes).filter(short) {
            return Some(path);
        }
        let less = [1, 2];
        less.into_iter()
            .find_map(|step| around.iter().find_map(|walls| find(step, walls)))
            // Something is in the way of all of them.
            .or_else(|| (0..steps.len()).find_map(|step| find(step, &[])))
    }

    /// Does the drawn line of a connector run through a shape that moved here?
    /// One to a shape in a folded one waits with its bends: opening that finds
    /// them again.
    pub(super) fn disturbed(&self, edge: &DiagramEdge) -> bool {
        let ends = [edge.from_node, edge.to_node];
        if ends
            .iter()
            .flatten()
            .any(|(id, _)| self.hidden.in_folded(*id))
        {
            return false;
        }
        // Most lines are nowhere near. Their course cannot leave this box.
        let mut reach: Option<Box2> = None;
        for b in [edge.from_node, edge.to_node]
            .iter()
            .flatten()
            .filter_map(|(id, _)| {
                let b = self.page.nodes[*self.index.get(id)?].bounds;
                let b = self.moved.get(id).copied().unwrap_or(b);
                // Turned, a shape takes more room.
                Some(grown(b, b.w.max(b.h) / 2.))
            })
            .chain(
                [edge.from_point, edge.to_point]
                    .into_iter()
                    .flatten()
                    .chain(edge.waypoints.iter().copied())
                    .map(|(x, y)| Box2::new(x, y, 0., 0.)),
            )
        {
            reach = Some(reach.map_or(b, |r| union(r, b)));
        }
        let Some(reach) = reach.map(|r| grown(r, STUB + CLEAR)) else {
            return false;
        };
        let near: Vec<Box2> = self
            .movers
            .iter()
            .filter(|b| meets(reach, **b))
            .map(|b| grown(*b, CLEAR / 2.))
            .collect();
        !near.is_empty() && blocked_path(&self.course(edge), &near)
    }

    /// Did both shapes of a connector go the same way, and its line with them
    /// without running into a shape that did not?
    pub(super) fn carried(&self, edge: &DiagramEdge) -> bool {
        let by = |end: Option<(u64, Port)>| {
            let (id, _) = end?;
            let (b, to) = (
                self.page.nodes[*self.index.get(&id)?].bounds,
                self.moved.get(&id)?,
            );
            (b.w == to.w && b.h == to.h).then_some((to.x - b.x, to.y - b.y))
        };
        let (Some(shift), Some(other)) = (by(edge.from_node), by(edge.to_node)) else {
            return false;
        };
        if !same(shift, other) || shift == (0., 0.) {
            return false;
        }
        let walls: Vec<Box2> = self
            .shapes
            .iter()
            .filter(|(.., by)| !same(*by, shift))
            .map(|(_, b, _)| grown(*b, CLEAR / 2.))
            .collect();
        walls.is_empty() || !blocked_path(&self.course(edge), &walls)
    }

    /// The corners of a connector where its shapes are now.
    fn course(&self, edge: &DiagramEdge) -> Vec<Point> {
        let sites = [edge.from_node, edge.to_node].map(|t| t.and_then(|(id, _)| self.site(id)));
        let Met { ends, bends } = met_on(edge, sites.each_ref().map(Option::as_ref));
        let first = ends[0].map(|e| e.at).or(edge.from_point);
        let last = ends[1].map(|e| e.at).or(edge.to_point);
        first.into_iter().chain(bends).chain(last).collect()
    }
}

/// The route it had, fitted to where the shapes are now.
fn kept(old: &[Point], ends: [&Exit; 2], walls: &[Box2]) -> Option<Vec<Point>> {
    let n = old.len();
    let exit = |i: usize, level: bool, toward: Point| {
        let ahead = |(p, d): &(Point, Option<PortDir>)| {
            let (dx, dy) = (toward.0 - p.0, toward.1 - p.1);
            match d.map(vector) {
                Some((x, y)) => (x != 0.) == level && dx * x + dy * y > 0.,
                None => true,
            }
        };
        ends[i].from.iter().copied().find(ahead)
    };
    let path = if n == 1 {
        // A corner. A straight line is found again as easily.
        let forms = ends[0].from.iter().flat_map(|a| {
            ends[1]
                .from
                .iter()
                .flat_map(move |b| [(b.0.0, a.0.1), (a.0.0, b.0.1)].map(|corner| (*a, corner, *b)))
        });
        let (a, corner, b) = forms
            .filter(|(a, corner, b)| {
                leaves_well(a.0, *corner, a.1, 8.) && leaves_well(b.0, *corner, b.1, 8.)
            })
            .min_by(|(_, p, _), (_, q, _)| {
                let far = |p: &Point| (p.0 - old[0].0).hypot(p.1 - old[0].1);
                far(p).total_cmp(&far(q))
            })?;
        vec![a.0, corner, b.0]
    } else if n >= 2 {
        let upright = |a: Point, b: Point| (a.0 - b.0).abs() < (a.1 - b.1).abs();
        let mut mid = old.to_vec();
        // The first and last legs stand across the legs next to them.
        let level = [upright(old[0], old[1]), upright(old[n - 1], old[n - 2])];
        let a = exit(0, level[0], old[0])?;
        let b = exit(1, level[1], old[n - 1])?;
        for (at, i, level) in [(a.0, 0, level[0]), (b.0, n - 1, level[1])] {
            if level {
                mid[i].1 = at.1;
            } else {
                mid[i].0 = at.0;
            }
        }
        if !leaves_well(a.0, mid[0], a.1, 8.) || !leaves_well(b.0, mid[n - 1], b.1, 8.) {
            return None;
        }
        std::iter::once(a.0).chain(mid).chain([b.0]).collect()
    } else {
        return None;
    };
    let path = corners(&path);
    (path.len() > 2 && clean(&path, ends, walls)).then_some(path)
}

/// A connector from a shape to itself goes around one of its corners. From
/// one end to the other.
fn loop_around(b: Box2, ends: [&Exit; 2]) -> Vec<Point> {
    let out = grown(b, 24.);
    let place = |e: &Exit, other: Option<PortDir>, prefer: PortDir| {
        let fixed = (e.from.len() == 1).then(|| e.from[0]);
        fixed
            .and_then(|(p, d)| Some((p, d?)))
            .or_else(|| {
                let dir = if other == Some(prefer) {
                    PortDir::East
                } else {
                    prefer
                };
                let at = e.from.iter().find(|(_, d)| *d == Some(dir))?;
                Some((at.0, dir))
            })
            .unwrap_or(((b.x + b.w, b.center().1), PortDir::East))
    };
    let only = |e: &Exit| if e.from.len() == 1 { e.from[0].1 } else { None };
    let (p, from) = place(ends[0], only(ends[1]), PortDir::East);
    let (q, to) = place(ends[1], Some(from), PortDir::North);
    let edge = |p: Point, d: PortDir| match d {
        PortDir::East => (out.x + out.w, p.1),
        PortDir::West => (out.x, p.1),
        PortDir::South => (p.0, out.y + out.h),
        PortDir::North => (p.0, out.y),
    };
    let (s, t) = (edge(p, from), edge(q, to));
    let level = |d: PortDir| matches!(d, PortDir::East | PortDir::West);
    let mut path = vec![s];
    match (level(from), level(to)) {
        (true, false) => path.push((s.0, t.1)),
        (false, true) => path.push((t.0, s.1)),
        (true, true) if s.0 != t.0 => path.extend([(s.0, out.y), (t.0, out.y)]),
        (false, false) if s.1 != t.1 => {
            path.extend([(out.x + out.w, s.1), (out.x + out.w, t.1)]);
        }
        // Both ends on one side.
        _ => {}
    }
    path.push(t);
    std::iter::once(p)
        .chain(corners(&path))
        .chain([q])
        .collect()
}

impl DiagramPage {
    /// Route the automatic connectors again that hang on a moved shape, or
    /// that one now stands on. Gives those that changed.
    pub(crate) fn rerouted(&self, moved: &HashMap<u64, Box2>) -> Vec<(usize, Vec<Point>)> {
        if moved.is_empty() || !self.edges.iter().any(|e| e.auto_route) {
            return Vec::new();
        }
        let scene = Scene::new(self, moved);
        self.edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.auto_route && self.layers[e.layer].editable())
            .filter(|(_, e)| {
                [e.from_node, e.to_node]
                    .iter()
                    .flatten()
                    .any(|(id, _)| moved.contains_key(id))
                    || !e.locked && scene.disturbed(e)
            })
            .map(|(i, e)| (i, scene.bends(e)))
            .filter(|(i, bends)| *bends != self.edges[*i].waypoints)
            .collect()
    }

    /// Route the connectors of shapes that were just changed in place.
    /// Groups without a size of their own fit what is in them first.
    pub(crate) fn settle(&mut self, changed: &[u64]) {
        let mut changed = changed.to_vec();
        changed.extend(self.fit_groups());
        if changed.is_empty() || !self.edges.iter().any(|e| e.auto_route) {
            return;
        }
        let moved = self
            .nodes
            .iter()
            .filter(|n| changed.contains(&n.id))
            .map(|n| (n.id, n.bounds))
            .collect();
        let routes = self.rerouted(&moved);
        if routes.is_empty() {
            return;
        }
        for (i, bends) in routes {
            self.edges[i].waypoints = bends;
            self.edges[i].local_waypoints = None;
        }
        // Their bends can reach out of the group that they are in.
        self.fit_groups();
    }

    /// Recompute automatic bends omitted while the child was folded away.
    pub(super) fn restore_routes(&mut self, old: &Self) {
        let pending = |e: &DiagramEdge| e.auto_route && e.waypoints.is_empty();
        if !self.edges.iter().any(pending) {
            return;
        }
        let before = old.hidden();
        let still = HashMap::new();
        let scene = Scene::new(self, &still);
        let changes: Vec<_> = self
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| pending(e) && !e.hidden(&scene.hidden))
            .filter(|(_, e)| {
                [e.from_node, e.to_node]
                    .into_iter()
                    .flatten()
                    .any(|(id, _)| before.in_folded(id) && !scene.hidden.in_folded(id))
            })
            .map(|(i, e)| (i, scene.bends(e)))
            .collect();
        for (i, bends) in changes {
            self.edges[i].waypoints = bends;
            self.edges[i].local_waypoints = None;
        }
    }

    /// This connector with its automatic route, if it has one.
    pub(crate) fn routed(&self, mut edge: DiagramEdge) -> DiagramEdge {
        if edge.auto_route {
            let moved = HashMap::new();
            let scene = Scene::new(self, &moved);
            scene.route(&mut edge);
            // Preview and commit a new line against the same neighbours.
            // Moves use rerouted() and never walk these corridors.
            if edge.id == u64::MAX && !self.edges.is_empty() {
                let neighbours = self.touching([edge.from_node, edge.to_node]);
                let used: Vec<_> = self
                    .edges
                    .iter()
                    .filter(|e| {
                        e.right_angled()
                            && !self.layers[e.layer].hidden
                            && !e.hidden(&scene.hidden)
                            && neighbours.contains(&e.id)
                    })
                    .map(|e| corners(&self.outline(e)))
                    .collect();
                scene.separate(&mut edge, &used);
            }
        }
        edge
    }

    /// The corners of a connector from one end to the other, without its curves.
    pub fn outline(&self, edge: &DiagramEdge) -> Vec<(f32, f32)> {
        let node = |id: u64| self.nodes.iter().find(|n| n.id == id);
        let sites =
            [edge.from_node, edge.to_node].map(|t| t.and_then(|(id, _)| node(id)).map(Site::of));
        let shapes = [edge.from_node, edge.to_node].map(|t| t.and_then(|(id, _)| node(id)));
        let Met { ends, bends } = met_on(edge, sites.each_ref().map(Option::as_ref));
        let start = ends[0].map(|e| e.at).or(edge.from_point);
        let stop = ends[1].map(|e| e.at).or(edge.to_point);
        let (Some(start), Some(stop)) = (start, stop) else {
            return Vec::new();
        };
        if let Some(line) = edge.elbow_path(sites.each_ref().map(Option::as_ref), [start, stop]) {
            return line;
        }
        let mut path = vec![start];
        if edge.orthogonal && bends.is_empty() && !edge.curved {
            let dir = |i: usize| {
                let (x, y) = ends[i]?.port.drawio_ratio();
                port_exit_dir(x, y, shapes[i]?.rotation_deg)
            };
            let around = |i: usize| sites[i].as_ref().map(Site::around);
            path.extend(orthogonal_elbows(
                start,
                stop,
                dir(0),
                dir(1),
                around(0),
                around(1),
            ));
        } else {
            path.extend(bends);
        }
        path.push(stop);
        path
    }

    /// The places where a selected connector can be bent: each bend and the
    /// middle of each leg. None for one to a folded shape: its own bends are
    /// not seen.
    pub fn grips(&self, id: u64) -> Vec<(Grip, (f32, f32))> {
        let Some(edge) = self.edges.iter().find(|e| e.id == id) else {
            return Vec::new();
        };
        if self.goes_to_folded(edge) {
            return Vec::new();
        }
        let path = self.outline(edge);
        let middle = |w: &[Point]| ((w[0].0 + w[1].0) / 2., (w[0].1 + w[1].1) / 2.);
        if edge.right_angled() {
            return corners(&path)
                .windows(2)
                .enumerate()
                .filter(|(_, w)| length(w) >= 4.)
                .map(|(i, w)| {
                    let upright = (w[0].0 - w[1].0).abs() < (w[0].1 - w[1].1).abs();
                    (Grip::Segment(i, upright), middle(w))
                })
                .collect();
        }
        if edge.elbow() {
            if edge.is_held(&path) {
                return Vec::new();
            }
            // One part moves: the leg that both ends share.
            let shared = (path.len().max(2) - 2) / 2;
            return path
                .get(shared..shared + 2)
                .map(|w| (Grip::Bend(0), middle(w)))
                .into_iter()
                .collect();
        }
        if edge.curved && edge.waypoints.is_empty() {
            let route = self.route(id).map(|r| r.points).unwrap_or_default();
            return route
                .get(route.len() / 2)
                .map(|p| (Grip::Leg(0), *p))
                .into_iter()
                .collect();
        }
        let legs = path
            .windows(2)
            .enumerate()
            .filter(|(_, w)| length(w) >= 4.)
            .map(|(i, w)| (Grip::Leg(i), middle(w)));
        // A line between tables has no bends of its own until one is made.
        let bends = edge
            .waypoints
            .iter()
            .filter(|_| !edge.entity)
            .enumerate()
            .map(|(i, p)| (Grip::Bend(i), *p));
        bends.chain(legs).collect()
    }

    /// The part of a connector to drag from a place on its line.
    pub fn grip_at(&self, id: u64, p: (f32, f32), reach: f32) -> Option<Grip> {
        let edge = self.edges.iter().find(|e| e.id == id)?;
        if self.goes_to_folded(edge) {
            return None;
        }
        let grips = self.grips(id);
        let far = |q: Point| (p.0 - q.0).hypot(p.1 - q.1);
        let near = grips
            .iter()
            .filter(|(_, at)| far(*at) <= reach)
            .min_by(|a, b| far(a.1).total_cmp(&far(b.1)))
            .map(|(grip, _)| *grip);
        if near.is_some() {
            return near;
        }
        if edge.elbow() {
            return (!edge.is_held(&self.outline(edge))).then_some(Grip::Bend(0));
        }
        if edge.curved && edge.waypoints.is_empty() {
            return Some(Grip::Leg(0));
        }
        let path = self.outline(edge);
        let path = if edge.right_angled() {
            corners(&path)
        } else {
            path
        };
        let from = |w: &[Point]| {
            Route {
                id,
                points: w.to_vec(),
            }
            .distance(p)
        };
        let (i, w) = path
            .windows(2)
            .enumerate()
            .min_by(|a, b| from(a.1).total_cmp(&from(b.1)))?;
        Some(if edge.right_angled() {
            Grip::Segment(i, (w[0].0 - w[1].0).abs() < (w[0].1 - w[1].1).abs())
        } else {
            Grip::Leg(i)
        })
    }

    /// Does this message go back to the lifeline it comes from?
    fn is_loop(&self, edge: &DiagramEdge) -> bool {
        let site = |end: Option<(u64, Port)>| {
            let node = self.nodes.iter().find(|n| Some(n.id) == end.map(|e| e.0));
            node.map(Site::of)
        };
        let sites = [site(edge.from_node), site(edge.to_node)];
        matches!(&sites, [Some(a), Some(b)] if super::connect::on_one_line(a, b))
    }

    /// A connector with one part dragged to `to`. It settles on the places
    /// where the line gets straight within `snap`, and Shift (`level`) keeps
    /// a leg level or upright.
    pub fn bent(
        &self,
        id: u64,
        grip: Grip,
        to: (f32, f32),
        snap: f32,
        level: bool,
    ) -> Option<DiagramEdge> {
        let mut edge = self.edges.iter().find(|e| e.id == id)?.clone();
        let path = self.outline(&edge);
        if path.len() < 2 {
            return None;
        }
        let near = |v: f32, places: &mut dyn Iterator<Item = f32>| {
            places
                .filter(|p| (p - v).abs() <= snap)
                .min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs()))
                .unwrap_or(v)
        };
        edge.local_waypoints = None;
        edge.auto_route = false;
        edge.entity = false;
        if edge.elbow() {
            let bends = &path[1..path.len() - 1];
            // Carry the displayed direction into the gap, where the bend
            // no longer overrides the style. Messages have their own rules.
            if edge.elbow_vertical.is_some()
                && let [a, b] = bends
            {
                edge.elbow_vertical = Some(a.1 == b.1);
            }
            edge.waypoints = match bends {
                // The loop of a message to itself keeps its two heights.
                [a, b] if edge.sequence && self.is_loop(&edge) => {
                    vec![(to.0, a.1), (to.0, b.1)]
                }
                // The two bends of another message have one handle between
                // them, so they move together and keep their shape. With more
                // bends, each has a handle and moves alone: see `elbow`.
                [a, b] if edge.sequence => {
                    let (dx, dy) = (to.0 - (a.0 + b.0) / 2., to.1 - (a.1 + b.1) / 2.);
                    vec![(a.0 + dx, a.1 + dy), (b.0 + dx, b.1 + dy)]
                }
                _ => vec![to],
            };
            return Some(edge);
        }
        if let Grip::Segment(i, upright) = grip {
            let path = corners(&path);
            let (a, b) = (*path.get(i)?, *path.get(i + 1)?);
            let across = |p: &Point| if upright { p.0 } else { p.1 };
            let old = across(&a);
            let others = path
                .iter()
                .enumerate()
                .filter(|(k, _)| *k != i && *k != i + 1)
                .map(|(_, p)| across(p))
                .chain([old]);
            let v = near(across(&to), &mut others.collect::<Vec<_>>().into_iter());
            if (v - old).abs() < 0.01 {
                return self.edges.iter().find(|e| e.id == id).cloned();
            }
            let put = |p: Point| if upright { (v, p.1) } else { (p.0, v) };
            let mut mid = Vec::with_capacity(path.len() + 2);
            let mut ends = [path[0], path[path.len() - 1]];
            let last = path.len() - 1;
            for (k, p) in path.iter().enumerate() {
                let moves = k == i || k == i + 1;
                if k > 0 && k < last {
                    mid.push(if moves { put(*p) } else { *p });
                    continue;
                }
                if !moves {
                    continue;
                }
                // An end leg. A free or fixed end stays: step aside from it.
                let site = [edge.from_node, edge.to_node][usize::from(k == last)]
                    .filter(|(_, port)| *port == Port::Floating)
                    .and_then(|(id, _)| self.nodes.iter().find(|n| n.id == id))
                    .map(Site::of);
                let slides = site.is_some_and(|s| {
                    let r = s.around();
                    s.border.is_box()
                        && s.turn.abs() < 0.01
                        && if upright {
                            (r.x..=r.x + r.w).contains(&v)
                        } else {
                            (r.y..=r.y + r.h).contains(&v)
                        }
                });
                if slides {
                    ends[usize::from(k == last)] = put(*p);
                    continue;
                }
                let toward = if k == 0 { b } else { a };
                let far = length(&[*p, toward]);
                let step = STUB.min(far / 3.);
                let (dx, dy) = ((toward.0 - p.0) / far, (toward.1 - p.1) / far);
                let aside = (p.0 + dx * step, p.1 + dy * step);
                if k == 0 {
                    mid.extend([aside, put(aside)]);
                } else {
                    mid.extend([put(aside), aside]);
                }
            }
            let whole = std::iter::once(ends[0]).chain(mid.iter().copied());
            let whole: Vec<Point> = whole.chain([ends[1]]).collect();
            edge.waypoints = match &corners(&whole)[..] {
                [p, q] => on_line(*p, *q).to_vec(),
                [_, inner @ .., _] => inner.to_vec(),
                _ => return None,
            };
            return Some(edge);
        }
        let mut bends = if edge.curved && edge.waypoints.is_empty() {
            Vec::new()
        } else {
            path[1..path.len() - 1].to_vec()
        };
        let i = match grip {
            Grip::Bend(i) if i < bends.len() => i,
            Grip::Leg(i) if i <= bends.len() => {
                bends.insert(i, to);
                i
            }
            _ => return None,
        };
        let before = if i == 0 { path[0] } else { bends[i - 1] };
        let after = bends.get(i + 1).copied().unwrap_or(path[path.len() - 1]);
        let mut at = to;
        if level {
            if (at.0 - before.0).abs() < (at.1 - before.1).abs() {
                at.0 = before.0;
            } else {
                at.1 = before.1;
            }
        } else {
            let (dx, dy) = (after.0 - before.0, after.1 - before.1);
            let long = dx * dx + dy * dy;
            let t = ((at.0 - before.0) * dx + (at.1 - before.1) * dy) / long.max(0.01);
            let on = (before.0 + dx * t, before.1 + dy * t);
            if !edge.curved && (0. ..=1.).contains(&t) && (at.0 - on.0).hypot(at.1 - on.1) <= snap {
                // Back in line with its neighbours, a bend is no bend.
                bends.remove(i);
                edge.waypoints = bends;
                return Some(edge);
            }
            at.0 = near(at.0, &mut [before.0, after.0].into_iter());
            at.1 = near(at.1, &mut [before.1, after.1].into_iter());
        }
        bends[i] = at;
        edge.waypoints = bends;
        Some(edge)
    }
}

impl DiagramEdge {
    pub(crate) fn right_angled(&self) -> bool {
        self.orthogonal && !self.curved && self.elbow_vertical.is_none()
    }

    /// draw.io's simple elbow or a message of a sequence diagram: one part of
    /// it moves.
    fn elbow(&self) -> bool {
        let message = self.sequence && self.waypoints.len() <= 2;
        (self.elbow_vertical.is_some() || message) && !self.curved
    }

    /// A message that a fixed end keeps where it is.
    fn is_held(&self, path: &[Point]) -> bool {
        let fixed = |end: Option<(u64, Port)>| end.is_some_and(|(_, p)| p != Port::Floating);
        self.sequence && path.len() < 4 && (fixed(self.from_node) || fixed(self.to_node))
    }

    /// Forget the bends. A right-angled line finds its way from now on.
    pub(crate) fn find_own_way(&mut self) {
        self.waypoints.clear();
        self.local_waypoints = None;
        self.auto_route = self.right_angled();
        self.segment &= !self.auto_route;
    }

    /// Does Rosoom find a way around the shapes for it?
    pub fn finds_its_way(&self) -> bool {
        self.auto_route
    }

    /// Does it have bends that no automatic route made?
    pub fn bent_by_hand(&self) -> bool {
        !self.auto_route && !self.waypoints.is_empty()
    }

    pub fn route_kind(&self) -> RouteKind {
        if self.curved {
            RouteKind::Curved
        } else if self.orthogonal || self.elbow_vertical.is_some() || self.sequence || self.entity {
            RouteKind::RightAngled
        } else {
            RouteKind::Straight
        }
    }

    pub(crate) fn set_kind(&mut self, kind: RouteKind) {
        if kind == self.route_kind() {
            return;
        }
        if self.auto_route {
            // These bends were never drawn by hand.
            self.waypoints.clear();
            self.local_waypoints = None;
        }
        self.auto_route = false;
        self.sequence = false;
        self.entity = false;
        self.segment = false;
        self.curved = kind == RouteKind::Curved;
        self.orthogonal = kind == RouteKind::RightAngled && self.elbow_vertical.is_none();
        match kind {
            RouteKind::Curved => {
                self.sleek = true;
                if self.label_color.is_none() {
                    self.label_color = Some(self.stroke.color);
                }
            }
            RouteKind::RightAngled => {
                self.sleek = false;
                self.auto_route = self.orthogonal && self.waypoints.is_empty();
            }
            RouteKind::Straight => {
                self.sleek = false;
                self.elbow_vertical = None;
            }
        }
    }
}

impl DiagramPage {
    /// Whether a connector may change its course when these shapes move.
    pub fn has_followers(&self, ids: &[u64]) -> bool {
        if self.edges.is_empty() {
            return false;
        }
        let mut moving = self.below(ids.to_vec());
        moving.extend(ids);
        let on = |id: &u64| moving.contains(id);
        self.edges.iter().any(|e| {
            e.auto_route
                || super::detour::seeks(e)
                || e.group_id.as_ref().is_some_and(on)
                || [e.from_node, e.to_node]
                    .iter()
                    .flatten()
                    .any(|(id, _)| on(id))
        })
    }
}

impl DiagramSession {
    fn change_edge(&mut self, page: usize, id: u64, edge: DiagramEdge) -> Result<bool> {
        let index = self.edge_index(page, id)?;
        for (x, y) in &edge.waypoints {
            ensure!(
                x.is_finite() && y.is_finite() && x.abs() <= MAX_COORD && y.abs() <= MAX_COORD,
                "bend outside canvas limits"
            );
        }
        ensure!(edge.waypoints.len() <= 1000, "too many bends");
        let edge = self.pages[page].routed(edge);
        if edge == self.pages[page].edges[index] {
            return Ok(false);
        }
        self.checkpoint();
        self.pages[page].edges[index] = edge;
        self.pages[page].refit();
        Ok(true)
    }

    /// Drag one part of a connector. See [`DiagramPage::bent`].
    pub fn bend(
        &mut self,
        page: usize,
        id: u64,
        grip: Grip,
        to: (f32, f32),
        snap: f32,
        level: bool,
    ) -> Result<bool> {
        self.edge_index(page, id)?;
        let Some(edge) = self.pages[page].bent(id, grip, to, snap, level) else {
            return Ok(false);
        };
        self.change_edge(page, id, edge)
    }

    /// Take one bend out. A right-angled line closes up over the leg.
    pub fn remove_bend(&mut self, page: usize, id: u64, grip: Grip) -> Result<bool> {
        let index = self.edge_index(page, id)?;
        let mut edge = self.pages[page].edges[index].clone();
        match grip {
            Grip::Bend(i) if i < edge.waypoints.len() => {
                edge.waypoints.remove(i);
            }
            Grip::Segment(i, _) => {
                let path = corners(&self.pages[page].outline(&edge));
                let mut mid = path[1..path.len().max(2) - 1].to_vec();
                if mid.len() <= 2 {
                    return self.reset_route(page, id);
                }
                // A leg and one of its corners go. The rest meets again.
                let i = i.clamp(1, mid.len() - 1);
                mid.drain(i - 1..=i);
                edge.waypoints = mid;
            }
            _ => return Ok(false),
        }
        edge.local_waypoints = None;
        edge.auto_route = false;
        self.change_edge(page, id, edge)
    }

    /// Recompute ordinary orthogonal lines together, including manual bends.
    /// Locked lines reserve their corridors. One undo restores the entire page.
    pub fn reroute_connectors(&mut self, page: usize) -> Result<usize> {
        let sheet = self.pages.get(page).context("page index out of bounds")?;
        let moved = HashMap::new();
        let scene = Scene::new(sheet, &moved);
        let hidden = &scene.hidden;
        let eligible = |e: &DiagramEdge| {
            e.right_angled()
                && !e.entity
                && !e.sequence
                && !e.hidden(hidden)
                && e.to_folded(hidden).is_none()
        };
        let editable = |e: &DiagramEdge| !e.locked && sheet.layers[e.layer].editable();
        let mut used: Vec<_> = sheet
            .edges
            .iter()
            .filter(|e| eligible(e) && !editable(e) && !sheet.layers[e.layer].hidden)
            .map(|e| corners(&sheet.outline(e)))
            .collect();
        let mut changes = Vec::new();
        for (i, old) in sheet
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| eligible(e) && editable(e))
        {
            let mut edge = old.clone();
            edge.find_own_way();
            scene.route(&mut edge);
            scene.separate(&mut edge, &used);
            used.push(corners(&sheet.outline(&edge)));
            ensure!(
                edge.waypoints.len() <= 1000
                    && edge
                        .waypoints
                        .iter()
                        .all(|(x, y)| x.abs() <= MAX_COORD && y.abs() <= MAX_COORD),
                "invalid route"
            );
            if edge != *old {
                changes.push((i, edge));
            }
        }
        let count = changes.len();
        if count > 0 {
            self.checkpoint();
            for (i, edge) in changes {
                self.pages[page].edges[i] = edge;
            }
        }
        Ok(count)
    }

    /// Forget the bends drawn by hand.
    pub fn reset_route(&mut self, page: usize, id: u64) -> Result<bool> {
        let index = self.edge_index(page, id)?;
        let mut edge = self.pages[page].edges[index].clone();
        edge.find_own_way();
        self.change_edge(page, id, edge)
    }

    /// Straight, right-angled or curved. Bends drawn by hand stay.
    pub fn set_route_kind(&mut self, page: usize, id: u64, kind: RouteKind) -> Result<bool> {
        let index = self.edge_index(page, id)?;
        let mut edge = self.pages[page].edges[index].clone();
        edge.set_kind(kind);
        self.change_edge(page, id, edge)
    }

    pub fn set_rounded(&mut self, page: usize, id: u64, rounded: bool) -> Result<bool> {
        let index = self.edge_index(page, id)?;
        let mut edge = self.pages[page].edges[index].clone();
        edge.rounded = Some(rounded);
        self.change_edge(page, id, edge)
    }

    /// How a connector passes over the connectors below it.
    pub fn set_jump(&mut self, page: usize, id: u64, jump: Option<crate::Jump>) -> Result<bool> {
        let index = self.edge_index(page, id)?;
        let mut edge = self.pages[page].edges[index].clone();
        edge.stroke.jump = jump;
        self.change_edge(page, id, edge)
    }

    /// The connectors of a drawing as they will be after an edit that is not
    /// made yet, for showing them while something is dragged.
    pub fn trial(
        &self,
        page: usize,
        edit: impl FnOnce(&mut DiagramSession) -> Result<()>,
    ) -> Vec<Route> {
        let Some(now) = self.pages.get(page) else {
            return Vec::new();
        };
        let mut session = Self::of_page(now.clone());
        if edit(&mut session).is_err() {
            return Vec::new();
        }
        now.changed_routes(&session.pages[0])
    }
}

impl DiagramPage {
    /// The connectors of `next`, this page after an edit, that are not where
    /// they were.
    pub fn changed_routes(&self, next: &DiagramPage) -> Vec<Route> {
        let now = self;
        let before: HashMap<u64, &DiagramNode> = now.nodes.iter().map(|n| (n.id, n)).collect();
        let moved: HashSet<u64> = next
            .nodes
            .iter()
            .filter(|n| {
                before
                    .get(&n.id)
                    .is_none_or(|b| b.bounds != n.bounds || b.rotation_deg != n.rotation_deg)
            })
            .map(|n| n.id)
            .collect();
        // A curve goes another way when something else is in it now, or when
        // what was in it is gone.
        let differs = !moved.is_empty() || next.nodes.len() != now.nodes.len();
        let walls = [now, next].map(|page| Walls::of(page).filter(|_| differs));
        let after: HashMap<u64, &DiagramNode> = if walls[1].is_some() {
            next.nodes.iter().map(|n| (n.id, n)).collect()
        } else {
            HashMap::new()
        };
        let goes_around = |e: &DiagramEdge| {
            super::detour::seeks(e)
                && walls[1].is_some()
                && edge_points_with(e, |id| before.get(&id).copied(), walls[0].as_ref())
                    != edge_points_with(e, |id| after.get(&id).copied(), walls[1].as_ref())
        };
        let changed: HashSet<u64> = next
            .edges
            .iter()
            .zip(&now.edges)
            .filter(|(e, old)| {
                e != old
                    || [e.from_node, e.to_node]
                        .iter()
                        .flatten()
                        .any(|(id, _)| moved.contains(id))
                    || goes_around(e)
            })
            .map(|(e, _)| e.id)
            .collect();
        resolve_connectors(next, Some(&changed), false)
            .into_iter()
            .filter_map(ResolvedConnector::route)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_is_kept_until_something_near_it_changes() {
        let exit = |from, body, strict| Exit {
            from,
            body: Some(body),
            slides: false,
            round: false,
            far: 22.,
            stub: 22.,
            strict,
        };
        let step = vec![((100., 50.), Some(PortDir::East))];
        let lane = vec![
            ((300., 165.), Some(PortDir::West)),
            ((450., 150.), Some(PortDir::North)),
        ];
        let mut exits = [
            exit(step, Box2::new(0., 20., 100., 60.), false),
            exit(lane, Box2::new(300., 150., 300., 30.), true),
        ];
        let (near, far) = (
            Box2::new(190., 40., 40., 60.),
            Box2::new(900., 900., 50., 50.),
        );
        forget_routes();
        let searches = || KEPT.with_borrow(|kept| kept.order.len());
        for (walls, expected) in [
            (vec![], 1),
            (vec![], 1),
            (vec![far], 1),
            (vec![near], 2),
            (vec![far, near], 2),
            (vec![], 2),
        ] {
            let path = kept_route(&mut exits, false, &walls);
            assert!(path.is_some());
            assert_eq!(searches(), expected, "{walls:?}");
            let new = folded_route(&mut exits, false, &walls, &mut Box2::default());
            assert_eq!(path, new, "{walls:?}");
        }
        // The ends moved.
        exits[0].far += 1.;
        kept_route(&mut exits, false, &[]);
        assert_eq!(searches(), 3);
        forget_routes();
        assert_eq!(searches(), 0);
    }

    #[test]
    fn the_oldest_routes_make_room_but_not_those_of_the_last_pass() {
        let wall = Box2::new(0., 0., 1., 1.);
        let walls = |n: usize| vec![wall; n];
        let keep = |kept: &mut KeptRoutes, ends: u32, n: usize| {
            kept.keep(vec![ends], (wall, walls(n)), None, (6, 100));
            let held = kept.routes.values().flatten();
            assert_eq!(kept.walls, held.map(|k| k.walls.len()).sum::<usize>());
            assert!(kept.walls <= 100 && kept.order.len() <= 6);
        };
        let has =
            |kept: &mut KeptRoutes, ends: u32, n: usize| kept.find(&[ends], &walls(n)).is_some();
        // Dragging: the ends are new in each pass, and the last ones stay.
        let mut kept = KeptRoutes::default();
        for i in 0..20 {
            kept.begin(true);
            keep(&mut kept, i, 30);
            assert!(has(&mut kept, i, 30));
        }
        assert!(!has(&mut kept, 0, 30) && has(&mut kept, 18, 30));
        // Without walls, their number has a limit.
        for i in 100..120 {
            kept.begin(true);
            keep(&mut kept, i, 0);
        }
        assert!(!has(&mut kept, 18, 30) && !has(&mut kept, 100, 0));
        assert!(has(&mut kept, 119, 0));
        // More than fits, also with the pages drawn again and again.
        let mut kept = KeptRoutes::default();
        for pass in 0..5 {
            kept.begin(true);
            let mut found = 0;
            for i in 0..5 {
                if has(&mut kept, i, 30) {
                    found += 1;
                } else {
                    keep(&mut kept, i, 30);
                }
            }
            assert_eq!(found, if pass == 0 { 0 } else { 3 }, "pass {pass}");
        }
        // Drawing one line again and again, as in a drag, leaves the others.
        let mut kept = KeptRoutes::default();
        kept.begin(true);
        for i in 0..3 {
            keep(&mut kept, i, 30);
        }
        for i in 10..30 {
            kept.begin(false);
            keep(&mut kept, i, 5);
            keep(&mut kept, i, 0);
        }
        assert!(has(&mut kept, 29, 0) && !has(&mut kept, 10, 0));
        kept.begin(true);
        assert!((0..3).all(|i| has(&mut kept, i, 30)));
        // One that is larger than all the room, and several with the same ends.
        let mut kept = KeptRoutes::default();
        keep(&mut kept, 1, 101);
        assert!(!has(&mut kept, 1, 101));
        for n in 0..6 {
            keep(&mut kept, 1, n);
        }
        assert_eq!(kept.routes.values().flatten().count(), 4);
        assert!(!has(&mut kept, 1, 1) && has(&mut kept, 1, 5));
    }
}
