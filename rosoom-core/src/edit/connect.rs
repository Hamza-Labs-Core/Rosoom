// SPDX-License-Identifier: MPL-2.0
//! Where connectors meet shapes, and the edits that attach, detach and
//! reverse them. A floating end follows its shape around the border, as in
//! draw.io; a fixed end stays on one point of it.
use super::*;
use usvg::tiny_skia_path::PathSegment;

type Point = (f32, f32);

/// Where one end of a connector goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Terminal {
    Node(u64, Port),
    Point(f32, f32),
}

/// What a file says about a fixed point besides its place on the shape:
/// an offset in pixels, and whether it may lie off the border.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Fixing {
    pub dx: f32,
    pub dy: f32,
    pub off_border: bool,
    pub explicit_perimeter: bool,
}

/// An attached end, resolved for the present place of its shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct End {
    pub id: u64,
    pub port: Port,
    pub at: Point,
}

/// The drawn line of a connector, with its curves and corners as short
/// segments. It is the line that is painted, picked and previewed.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub id: u64,
    pub points: Vec<Point>,
}

impl Route {
    /// The pieces of the line outside these boxes.
    pub fn outside(&self, boxes: &[Box2]) -> Vec<Vec<Point>> {
        let (mut runs, mut run) = (Vec::new(), Vec::new());
        for w in self.points.windows(2) {
            let on = |t: f32| {
                (
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                )
            };
            let mut hidden: Vec<_> = boxes
                .iter()
                .filter_map(|b| crate::arrow::segment_clip_aabb(w[0], w[1], *b))
                .collect();
            hidden.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut at = 0.;
            for (from, to) in hidden {
                if from > at {
                    if run.is_empty() {
                        run.push(on(at));
                    }
                    run.push(on(from));
                }
                if !run.is_empty() {
                    runs.push(std::mem::take(&mut run));
                }
                at = to.max(at);
            }
            if at < 1. {
                if run.is_empty() {
                    run.push(on(at));
                }
                run.push(w[1]);
            }
        }
        runs.push(run);
        runs.retain(|run| run.len() > 1);
        runs
    }

    /// How far a place is from the line.
    pub fn distance(&self, p: Point) -> f32 {
        self.points
            .windows(2)
            .map(|w| {
                let (x, y) = w[0];
                let (dx, dy) = (w[1].0 - x, w[1].1 - y);
                let t = (((p.0 - x) * dx + (p.1 - y) * dy) / (dx * dx + dy * dy).max(0.001))
                    .clamp(0., 1.);
                (p.0 - x - dx * t).hypot(p.1 - y - dy * t)
            })
            .fold(f32::INFINITY, f32::min)
    }
}

const SIDES: [Port; 4] = [Port::North, Port::East, Port::South, Port::West];
const QUARTERS: [(f32, f32); 8] = [
    (0.25, 0.),
    (0.75, 0.),
    (1., 0.25),
    (1., 0.75),
    (0.75, 1.),
    (0.25, 1.),
    (0., 0.75),
    (0., 0.25),
];

/// The border draw.io clips a connector to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Border {
    #[default]
    Box,
    Ellipse,
    Diamond,
    Drawn,
    /// A box that a line meets level or upright wherever it can, such as the
    /// bar of a sequence diagram.
    Level,
    /// The line below the head of a lifeline, with the height of the head and
    /// of the one repeated at the bottom.
    Lifeline {
        head: f32,
        foot: f32,
    },
}

impl Border {
    pub fn of(style: &str) -> Self {
        // A border that the style names, or that a style it names brings. Most
        // name none, and this runs for every shape of a file.
        if ["perimeter=", "ellipse", "rhombus", "Image"]
            .iter()
            .any(|part| style.contains(part))
        {
            match crate::formats::drawio::said(style, "perimeter") {
                Some("ellipsePerimeter") => return Self::Ellipse,
                Some("rhombusPerimeter") => return Self::Diamond,
                Some("rectanglePerimeter") => return Self::Box,
                Some("orthogonalPerimeter") => return Self::Level,
                Some("lifelinePerimeter") => {
                    let head = super::caption::style_value(style, "size")
                        .and_then(|v| v.trim().parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                        .unwrap_or(crate::figures::LIFELINE_HEAD)
                        .max(0.);
                    let twice = super::caption::style_value(style, "lifelineMirror") == Some("1");
                    let foot = if twice { head } else { 0. };
                    return Self::Lifeline { head, foot };
                }
                _ => {}
            }
        }
        match crate::shapes::key(style) {
            // A cloud meets its connectors on the ellipse around it, there too.
            "ellipse" | "cloud" => Self::Ellipse,
            "rhombus" => Self::Diamond,
            "triangle" | "hexagon" | "parallelogram" | "trapezoid" | "step" => Self::Drawn,
            _ => Self::Box,
        }
    }

    /// Are its sides those of its box?
    pub fn is_box(self) -> bool {
        matches!(self, Self::Box | Self::Level)
    }

    /// Does the place where a line meets it follow the height of the other end?
    pub fn keeps_level(self) -> bool {
        matches!(self, Self::Level | Self::Lifeline { .. })
    }

    /// Where the border faces `toward`, seen from the middle of the shape.
    pub fn meet(self, b: Box2, turn: f32, toward: Point, drawn: Option<&crate::Path>) -> Point {
        let c = b.center();
        let turned = turn.abs() > 0.01;
        let p = if turned {
            rotate_point(toward, c, -turn)
        } else {
            toward
        };
        let mut d = (p.0 - c.0, p.1 - c.1);
        if d.0.hypot(d.1) < 1e-3 {
            d = (1., 0.);
        }
        let (rx, ry) = ((b.w / 2.).max(1e-3), (b.h / 2.).max(1e-3));
        let boxed = 1. / (d.0.abs() / rx).max(d.1.abs() / ry);
        let t = match self {
            Self::Box | Self::Level | Self::Lifeline { .. } => boxed,
            Self::Ellipse => 1. / (d.0 / rx).hypot(d.1 / ry),
            Self::Diamond => 1. / (d.0.abs() / rx + d.1.abs() / ry),
            Self::Drawn => drawn
                .and_then(|path| leaves(path, c, d))
                .filter(|t| *t <= boxed * 1.01)
                .unwrap_or(boxed),
        };
        let mut at = (c.0 + d.0 * t, c.1 + d.1 * t);
        let (right, bottom) = (b.x + b.w, b.y + b.h);
        match self {
            Self::Level => {
                if (b.x..=right).contains(&p.0) {
                    at.0 = p.0;
                } else if (b.y..=bottom).contains(&p.1) {
                    at.1 = p.1;
                }
                // Toward a place beyond a corner, the line leaves at the corner.
                if p.0 < b.x {
                    at.0 = b.x;
                } else if p.0 > right {
                    at.0 = right;
                }
                if p.1 < b.y {
                    at.1 = b.y;
                } else if p.1 > bottom {
                    at.1 = bottom;
                }
            }
            Self::Lifeline { head, foot } => {
                at = (c.0, p.1.max(b.y + head).min(bottom - foot).max(b.y));
            }
            _ => {}
        }
        if turned {
            rotate_point(at, c, turn)
        } else {
            at
        }
    }
}

/// How a shape stands in its own box: draw.io's `direction`, then its flips.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pose {
    /// Left and right change places, and top and bottom.
    pub flip: (bool, bool),
    /// Quarter turns to the right that fixed points take with the shape.
    turns: u8,
    /// Fixed points on the border are mirrored with the shape as well.
    carried: bool,
    /// The sides that the right-angled lines of draw.io keep away from.
    barred: u8,
    rotate_constraints: bool,
}

impl Pose {
    pub fn of(style: &str) -> Self {
        let barred = if style.contains("portConstraint=") {
            super::orth::barred(super::caption::style_value(style, "portConstraint"))
        } else {
            0
        };
        let rotate_constraints = style.contains("portConstraintRotation=1")
            && super::caption::style_value(style, "portConstraintRotation") == Some("1");
        if !style.contains("flip") && !style.contains("direction=") {
            return Self {
                barred,
                rotate_constraints,
                ..Self::default()
            };
        }
        let is = |key: &str, value: &str| super::caption::style_value(style, key) == Some(value);
        Self {
            barred,
            rotate_constraints,
            flip: (is("flipH", "1"), is("flipV", "1")),
            turns: match super::caption::style_value(style, "direction") {
                _ if is("anchorPointDirection", "0") => 0,
                Some("south") => 1,
                Some("west") => 2,
                Some("north") => 3,
                _ => 0,
            },
            carried: is("legacyAnchorPoints", "0"),
        }
    }

    /// The place in the box that a fixed point of the style means.
    pub fn port(self, port: Port, off_border: bool) -> Port {
        if self == Self::default() || matches!(port, Port::Center | Port::Floating) {
            return port;
        }
        let (mut x, mut y) = port.drawio_ratio();
        for _ in 0..self.turns {
            (x, y) = (1. - y, x);
        }
        if self.carried || off_border {
            if self.flip.0 {
                x = 1. - x;
            }
            if self.flip.1 {
                y = 1. - y;
            }
        }
        Port::at(x, y)
    }
}

/// A shape as its connectors see it.
pub(crate) struct Site {
    pub pose: Pose,
    pub b: Box2,
    pub turn: f32,
    pub border: Border,
    /// The outline, for the borders that need it.
    pub drawn: Option<crate::Path>,
}

impl Site {
    /// The connector may choose different sides for its two terminals.
    pub(crate) fn barred(&self, constraint: Option<&str>) -> u8 {
        let mask = constraint.map_or(self.pose.barred, |v| super::orth::barred(Some(v)));
        if mask == 0 || !self.pose.rotate_constraints {
            return mask;
        }
        super::orth::transform(mask, self.pose.turns, self.pose.flip, self.turn)
    }

    pub fn of(n: &DiagramNode) -> Self {
        let plain = n.cloud_style.is_some() || n.picture.is_some() || n.frame.is_some() || n.group;
        let border = if let (None, Some(pic)) = (&n.cloud_style, &n.picture) {
            pic.border
        } else if plain {
            Border::Box
        } else if n.source_style.is_empty() {
            match n.kind {
                NodeKind::Ellipse => Border::Ellipse,
                NodeKind::Diamond => Border::Diamond,
                NodeKind::Parallelogram => Border::Drawn,
                _ => Border::Box,
            }
        } else {
            n.source_style.border()
        };
        let drawn = (border == Border::Drawn)
            .then(|| n.outline().ok())
            .flatten()
            .and_then(|g| g.layers.into_iter().next())
            .map(|layer| layer.path);
        let pose = match &n.picture {
            // Logos and signs always stand as they were drawn.
            _ if n.cloud_style.is_some() => Pose::default(),
            Some(pic) => pic.pose,
            None => n.source_style.pose(),
        };
        Self {
            pose,
            b: n.bounds,
            turn: n.rotation_deg,
            border,
            drawn,
        }
    }

    pub fn meet(&self, toward: Point) -> Point {
        self.border
            .meet(self.b, self.turn, toward, self.drawn.as_ref())
    }

    /// The box around the shape as it is turned.
    pub fn around(&self) -> Box2 {
        rotated_aabb(self.b, self.turn)
    }

    pub fn anchor(&self, port: Port) -> Point {
        let at = port.anchor_point(self.b);
        if self.turn.abs() > 0.01 {
            rotate_point(at, self.b.center(), self.turn)
        } else {
            at
        }
    }

    /// The place in the box that a fixed end is on.
    pub fn seen(&self, port: Port, fixing: Fixing) -> Port {
        self.pose.port(port, fixing.off_border)
    }

    /// Where a fixed end is on the page.
    pub fn fixed(&self, port: Port, fixing: Fixing) -> Point {
        self.placed(self.seen(port, fixing), fixing)
    }

    /// Where a place in the box is on the page.
    fn placed(&self, port: Port, fixing: Fixing) -> Point {
        let mut at = self.anchor(port);
        let (x, y) = port.drawio_ratio();
        if !fixing.off_border
            && port != Port::Center
            && (0. ..=1.).contains(&x)
            && (0. ..=1.).contains(&y)
            && (fixing.explicit_perimeter || !self.border.is_box())
            // The middle of a side is already on the border of these two.
            && !(SIDES.contains(&port)
                && matches!(self.border, Border::Ellipse | Border::Diamond))
        {
            at = self.meet(at);
        }
        (at.0 + fixing.dx, at.1 + fixing.dy)
    }

    /// The fixed point that is at this place on the border, however the shape is
    /// turned or mirrored.
    pub fn port_at(&self, at: Point) -> Option<Port> {
        if self.turn.abs() > 0.01 {
            return SIDES.into_iter().find(|p| self.is_at(*p, at));
        }
        let part = |v: f32, long: f32| {
            let v = v / long.max(1e-3);
            let near = [0., 0.5, 1.].into_iter().find(|n| (v - n).abs() < 1e-4);
            near.unwrap_or(v)
        };
        let (x, y) = (
            part(at.0 - self.b.x, self.b.w),
            part(at.1 - self.b.y, self.b.h),
        );
        [(x, y), (1. - x, y), (x, 1. - y), (1. - x, 1. - y)]
            .into_iter()
            .flat_map(|(x, y)| [(x, y), (y, x)])
            .map(|(x, y)| Port::at(x, y))
            .find(|p| self.is_at(*p, at))
    }

    fn is_at(&self, port: Port, at: Point) -> bool {
        let p = self.fixed(port, Fixing::default());
        (p.0 - at.0).abs() < 0.05 && (p.1 - at.1).abs() < 0.05
    }

    /// The middle of a side of the box.
    pub fn side(&self, port: Port) -> Point {
        self.placed(port, Fixing::default())
    }

    /// The side that faces a direction on the page.
    pub fn facing(&self, d: Point) -> Port {
        // Most shapes stand straight, and a longer way across or down settles it.
        if self.turn.abs() <= 0.01 && d.0.abs() != d.1.abs() {
            return match (d.0.abs() > d.1.abs(), d.0 > 0., d.1 > 0.) {
                (true, true, _) => Port::East,
                (true, false, _) => Port::West,
                (false, _, true) => Port::South,
                (false, _, false) => Port::North,
            };
        }
        let c = self.b.center();
        SIDES
            .into_iter()
            .map(|port| {
                let (x, y) = self.anchor(port);
                let (x, y) = (x - c.0, y - c.1);
                (port, (x * d.0 + y * d.1) / x.hypot(y).max(1e-3))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(Port::East, |(port, _)| port)
    }

    /// Where a floating end meets the shape, and the side it leaves from.
    /// `other` is the box or the point at the far end.
    pub fn floating(
        &self,
        (orthogonal, curved): (bool, bool),
        bend: Option<Point>,
        other: Option<Box2>,
    ) -> (Port, Point) {
        let b = self.b;
        let side = |d: Point| {
            let port = self.facing(d);
            (port, self.side(port))
        };
        let on_border = |to: Point| {
            let at = self.meet(to);
            let (x, y) = if self.turn.abs() > 0.01 {
                rotate_point(at, b.center(), -self.turn)
            } else {
                at
            };
            let port = Port::Fraction(((x - b.x) / b.w).to_bits(), ((y - b.y) / b.h).to_bits());
            (port, at)
        };
        let r = self.around();
        let c = r.center();
        if let Border::Lifeline { .. } = self.border {
            // A thin line: only the height of the other place counts.
            let Some(to) = bend.or(other.map(|o| o.center())) else {
                return (Port::Center, b.center());
            };
            let (port, at) = on_border(to);
            return if orthogonal || curved {
                (if to.0 < c.0 { Port::West } else { Port::East }, at)
            } else {
                (port, at)
            };
        }
        if let Some(p) = bend {
            if !orthogonal {
                return on_border(p);
            }
            let (inside_x, inside_y) = (
                (r.x..=r.x + r.w).contains(&p.0),
                (r.y..=r.y + r.h).contains(&p.1),
            );
            if inside_x != inside_y {
                // Leave in line with the bend, so the first leg is straight.
                let d = if inside_x {
                    (0., p.1 - c.1)
                } else {
                    (p.0 - c.0, 0.)
                };
                let port = self.facing(d);
                if !self.border.is_box() || self.turn.abs() > 0.01 {
                    return side(d);
                }
                let at = match port {
                    Port::North => (p.0, r.y),
                    Port::South => (p.0, r.y + r.h),
                    Port::West => (r.x, p.1),
                    _ => (r.x + r.w, p.1),
                };
                return (port, at);
            }
            if !inside_x {
                let (dx, dy) = (p.0 - c.0, p.1 - c.1);
                return side(if dx.abs() * r.h >= dy.abs() * r.w {
                    (dx, 0.)
                } else {
                    (0., dy)
                });
            }
        }
        let Some(other) = other else {
            return (Port::Center, b.center());
        };
        if orthogonal || curved {
            side(toward_box(r, other))
        } else {
            on_border(other.center())
        }
    }
}

/// Drop bends on the same place as the point before them, as draw.io does, so
/// the corner there is still rounded. The two ends always stay.
pub(crate) fn drop_repeats(points: &mut Vec<Point>) {
    if points.len() < 3 {
        return;
    }
    let same = |a: Point, b: Point| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
    let Some(end) = points.pop() else { return };
    points.dedup_by(|b, a| same(*a, *b));
    if points.len() > 1 && points.last().is_some_and(|p| same(*p, end)) {
        points.pop();
    }
    points.push(end);
}

/// The farthest place where a ray from `c` leaves a drawn outline, as a
/// multiple of `d`.
fn leaves(path: &crate::Path, c: Point, d: Point) -> Option<f32> {
    let mut best: Option<f32> = None;
    let mut cross = |p: Point, q: Point| {
        let (ex, ey) = (q.0 - p.0, q.1 - p.1);
        let det = d.0 * ey - d.1 * ex;
        if det.abs() < 1e-6 {
            return;
        }
        let (px, py) = (p.0 - c.0, p.1 - c.1);
        let t = (px * ey - py * ex) / det;
        let s = (px * d.1 - py * d.0) / det;
        if t > 0. && (-1e-4..=1.0001).contains(&s) {
            best = Some(best.map_or(t, |b| b.max(t)));
        }
    };
    let (mut first, mut last) = (c, c);
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                first = (p.x, p.y);
                last = first;
            }
            PathSegment::LineTo(p) => {
                cross(last, (p.x, p.y));
                last = (p.x, p.y);
            }
            PathSegment::QuadTo(m, p) => {
                let a = last;
                for i in 1..=8 {
                    let t = i as f32 / 8.;
                    let u = 1. - t;
                    let next = (
                        u * u * a.0 + 2. * u * t * m.x + t * t * p.x,
                        u * u * a.1 + 2. * u * t * m.y + t * t * p.y,
                    );
                    cross(last, next);
                    last = next;
                }
            }
            PathSegment::CubicTo(m, n, p) => {
                let a = last;
                for i in 1..=12 {
                    let next = crate::arrow::eval_cubic(
                        a,
                        (m.x, m.y),
                        (n.x, n.y),
                        (p.x, p.y),
                        i as f32 / 12.,
                    );
                    cross(last, next);
                    last = next;
                }
            }
            PathSegment::Close => {
                cross(last, first);
                last = first;
            }
        }
    }
    best
}

/// The direction from one box to another along the axis with more room.
fn toward_box(a: Box2, b: Box2) -> Point {
    let gap = |a0: f32, a1: f32, b0: f32, b1: f32| (b0 - a1).max(a0 - b1);
    let gx = gap(a.x, a.x + a.w, b.x, b.x + b.w);
    let gy = gap(a.y, a.y + a.h, b.y, b.y + b.h);
    let (dx, dy) = (b.center().0 - a.center().0, b.center().1 - a.center().1);
    let across = if gx.max(gy) > 0. {
        gx >= gy
    } else {
        dx.abs() >= dy.abs()
    };
    if across {
        (if dx >= 0. { 1. } else { -1. }, 0.)
    } else {
        (0., if dy >= 0. { 1. } else { -1. })
    }
}

/// How long the loop of a message to the same lifeline is.
const SELF_CALL: f32 = 30.;

/// Where lines can meet the shape: a lifeline has a line only.
fn message_reach(s: &Site) -> Box2 {
    let r = s.around();
    match s.border {
        Border::Lifeline { head, foot } => {
            Box2::new(r.center().0, r.y + head, 0., (r.h - head - foot).max(0.))
        }
        _ => r,
    }
}

/// Is a message between these a loop at the side of one lifeline?
pub(crate) fn on_one_line(a: &Site, b: &Site) -> bool {
    let (ra, rb) = (message_reach(a), message_reach(b));
    ra.x <= rb.x + rb.w && rb.x <= ra.x + ra.w
}

/// The bends of a message in a sequence diagram, as draw.io finds them: level
/// between two lifelines, and a loop at the side when both ends are on the
/// same one. `fixed` has the ends that stay on one place.
pub(crate) fn message_bends(
    sites: [Option<&Site>; 2],
    fixed: [Option<Point>; 2],
    bends: &[Point],
) -> Vec<Point> {
    let [Some(a), Some(b)] = sites else {
        return bends.to_vec();
    };
    if bends.len() > 2 {
        return bends.to_vec();
    }
    let (ra, rb) = (message_reach(a), message_reach(b));
    if on_one_line(a, b) {
        let first = bends.first();
        let from = fixed[0].or(first.copied()).map_or(a.b.center().1, |p| p.1);
        let to = fixed[1]
            .or(bends.get(1).copied())
            .map_or(from + SELF_CALL, |p| p.1);
        let x = first.map_or(ra.x + ra.w + SELF_CALL, |p| p.0);
        return vec![(x, from), (x, to)];
    }
    if bends.len() > 1 {
        return bends.to_vec();
    }
    let holds = |r: Box2, y: f32| (r.y..=r.y + r.h).contains(&y);
    let y = match fixed {
        [Some(_), Some(_)] => return Vec::new(),
        [Some(p), None] if holds(rb, p.1) => p.1,
        [None, Some(p)] if holds(ra, p.1) => p.1,
        [None, None] => {
            let (top, bottom) = (ra.y.max(rb.y), (ra.y + ra.h).min(rb.y + rb.h));
            if top > bottom {
                return Vec::new();
            }
            let wanted = bends
                .first()
                .map_or((a.b.center().1 + b.b.center().1) / 2., |p| p.1);
            wanted.clamp(top, bottom)
        }
        _ => return Vec::new(),
    };
    let x = if ra.x < rb.x {
        (ra.x + ra.w + rb.x) / 2.
    } else {
        (rb.x + rb.w + ra.x) / 2.
    };
    vec![(x, y)]
}

/// The line of draw.io's simple elbow. An end with a shape can meet it
/// anywhere, one without stays where it is.
pub(crate) fn elbow_line(
    ends: [(Point, Option<&Site>, bool); 2],
    vertical: bool,
    bends: &[Point],
) -> Vec<Point> {
    // Choose using the full shapes before replacing fixed ends with points.
    let vertical = match ends.map(|(_, site, _)| site.map(|s| s.b)) {
        [Some(a), Some(b)] => {
            // ElbowConnector tests the combined bounds. Outside both axes the
            // horizontal choice wins. A bend on the boundary keeps the named style.
            if let Some(&(x, y)) = bends.first() {
                x >= a.x.min(b.x)
                    && x <= (a.x + a.w).max(b.x + b.w)
                    && (vertical || y < a.y.min(b.y) || y > (a.y + a.h).max(b.y + b.h))
            } else {
                a.x.max(b.x) == (a.x + a.w).min(b.x + b.w)
                    || vertical && a.y.max(b.y) != (a.y + a.h).min(b.y + b.h)
            }
        }
        _ => vertical,
    };
    let [a, b] = ends.map(|(at, site, free)| match site {
        Some(site) if free => site.around(),
        _ => Box2::new(at.0, at.1, 0., 0.),
    });
    // Only the first bend counts, for the leg that both ends share.
    let mut line = drawio_elbow(a, b, vertical, &bends[..bends.len().min(1)]);
    for i in [1, 0] {
        let Some(site) = ends[i].1.filter(|s| ends[i].2 && !s.border.is_box()) else {
            continue;
        };
        if let Border::Lifeline { .. } = site.border
            && line.len() > 1
        {
            let last = line.len() - 1;
            let (at, next) = if i == 0 { (0, 1) } else { (last, last - 1) };
            line[at] = site.meet(line[next]);
        }
    }
    line
}

/// How far a line between tables goes sideways before it turns.
const ENTITY_STUB: f32 = 30.;

/// draw.io's line between two tables. It leaves both sideways, on the sides
/// that face each other, or goes around one side when they do not. For each
/// end: its place, its shape while it is free on it, and whether it has one.
pub(crate) fn entity_line(ends: [(Point, Option<&Site>, bool); 2]) -> Vec<Point> {
    let [a, b] = ends.map(|(at, site, _)| match site {
        Some(site) => site.around(),
        None => Box2::new(at.0, at.1, 0., 0.),
    });
    let left = [ends[0].2 && b.x + b.w < a.x, !ends[1].2 || a.x + a.w < b.x];
    let side = |r: Box2, left: bool| (if left { r.x } else { r.x + r.w }, r.center().1);
    let out = |p: Point, left: bool| p.0 + if left { -ENTITY_STUB } else { ENTITY_STUB };
    let (from, to) = (side(a, left[0]), side(b, left[1]));
    let (p, q) = (out(from, left[0]), out(to, left[1]));
    let mut line = vec![from];
    if left[0] == left[1] {
        let x = if left[0] { p.min(q) } else { p.max(q) };
        line.extend([(x, from.1), (x, to.1)]);
    } else if (p < q) == left[0] {
        let y = (from.1 + to.1) / 2.;
        line.extend([(p, from.1), (p, y), (q, y), (q, to.1)]);
    } else {
        line.extend([(p, from.1), (q, to.1)]);
    }
    line.push(to);
    line
}

impl DiagramEdge {
    pub(super) fn barred(&self, i: usize, site: &Site) -> u8 {
        let constraint = self.extra.as_deref().and_then(|style| {
            super::caption::style_value(style, ["sourcePortConstraint", "targetPortConstraint"][i])
        });
        site.barred(constraint)
    }

    /// Does it go the way that draw.io finds? A line from a file without bends,
    /// that Rosoom has not been asked to route.
    fn drawio_route(&self) -> bool {
        let same = self.from_node.map(|t| t.0) == self.to_node.map(|t| t.0);
        self.right_angled()
            && !self.auto_route
            && self.waypoints.is_empty()
            && !(same && self.from_node.is_some())
    }

    /// Its line, when it is one of draw.io's simple elbows or runs between
    /// two tables.
    pub(crate) fn elbow_path(
        &self,
        sites: [Option<&Site>; 2],
        at: [Point; 2],
    ) -> Option<Vec<Point>> {
        let terminals = [self.from_node, self.to_node];
        let free = |i: usize| {
            let free = matches!(terminals[i], Some((_, Port::Floating)));
            sites[i].filter(|_| free)
        };
        if self.entity && !self.curved {
            return Some(entity_line(std::array::from_fn(|i| {
                (at[i], free(i), sites[i].is_some())
            })));
        }
        let vertical = self.elbow_vertical.filter(|_| !self.curved)?;
        let ends = std::array::from_fn(|i| (at[i], sites[i], free(i).is_some()));
        Some(elbow_line(ends, vertical, &self.waypoints))
    }
}

/// Both ends of a connector where they are now. None for an end without a shape.
pub(crate) fn ends<'a>(
    edge: &DiagramEdge,
    node: impl Fn(u64) -> Option<&'a DiagramNode>,
) -> [Option<End>; 2] {
    let sites =
        [edge.from_node, edge.to_node].map(|t| t.and_then(|(id, _)| node(id)).map(Site::of));
    met_on(edge, sites.each_ref().map(Option::as_ref)).ends
}

/// The way a connector leaves each of its resolved ends.
pub(crate) fn ways<'a>(
    met: [Option<End>; 2],
    node: impl Fn(u64) -> Option<&'a DiagramNode>,
) -> [Way; 2] {
    met.map(|end| {
        end.and_then(|e| Some(way(e.port, node(e.id)?.rotation_deg)))
            .unwrap_or_default()
    })
}

/// A connector where its shapes are now: both ends, and the corners between
/// them that its bends make.
pub(crate) struct Met {
    pub ends: [Option<End>; 2],
    pub bends: Vec<Point>,
}

/// Is one of these a shape that keeps its lines level?
pub(crate) fn keep_level(sites: [Option<&Site>; 2]) -> bool {
    sites.into_iter().flatten().any(|s| s.border.keeps_level())
}

pub(crate) fn met_on(edge: &DiagramEdge, sites: [Option<&Site>; 2]) -> Met {
    let terminals = [edge.from_node, edge.to_node];
    let fixings = [edge.from_fixing, edge.to_fixing];
    let points = [edge.from_point, edge.to_point];
    let look = (edge.orthogonal, edge.curved);
    let bends = if edge.orthogonal && !edge.waypoints.is_empty() {
        let end = |i: usize| match (sites[i], terminals[i]) {
            (Some(s), Some((_, Port::Floating))) => (None, Some(s.around())),
            (Some(s), Some((_, port))) => (Some(s.fixed(port, fixings[i])), None),
            _ => (points[i], None),
        };
        super::route::right_angled(&edge.waypoints, [end(0), end(1)])
    } else if edge.drawio_route() {
        let tips = std::array::from_fn(|i| super::orth::Tip {
            body: sites[i].map(Site::around),
            at: match (sites[i], terminals[i]) {
                (Some(_), Some((_, Port::Floating))) => None,
                (Some(s), Some((_, port))) => Some(s.fixed(port, fixings[i])),
                _ => points[i],
            },
            barred: sites[i].map_or(0, |s| edge.barred(i, s)),
            jetty: edge.jetty[i],
        });
        super::orth::bends(tips, edge.segment).unwrap_or_default()
    } else if edge.sequence && !edge.curved {
        let fixed = std::array::from_fn(|i| match (sites[i], terminals[i]) {
            (_, Some((_, Port::Floating))) => None,
            (Some(s), Some((_, port))) => Some(s.fixed(port, fixings[i])),
            _ => None,
        });
        message_bends(sites, fixed, &edge.waypoints)
    } else {
        edge.waypoints.clone()
    };
    let meet = |i: usize, seen: Option<Point>| {
        let (id, port) = terminals[i]?;
        let site = sites[i]?;
        if port != Port::Floating {
            let at = site.fixed(port, fixings[i]);
            let port = site.seen(port, fixings[i]);
            return Some(End { id, port, at });
        }
        let j = 1 - i;
        let dot = |(x, y): Point| Box2::new(x, y, 0., 0.);
        let other = match (sites[j], terminals[j]) {
            (Some(m), Some((_, p))) if p != Port::Floating => Some(dot(m.fixed(p, fixings[j]))),
            (Some(m), _) => Some(m.around()),
            _ => points[j].map(dot),
        };
        let other = seen.map(dot).or(other);
        let bend = if i == 0 { bends.first() } else { bends.last() };
        let (port, at) = site.floating(look, bend.copied(), other);
        Some(End { id, port, at })
    };
    let mut ends: [Option<End>; 2] = [0, 1].map(|i| meet(i, None));
    if look == (false, false) && bends.is_empty() && keep_level(sites) {
        // The start goes by the place that the end has taken.
        if let Some(at) = ends[1].map(|e| e.at) {
            ends[0] = meet(0, Some(at));
        }
    }
    Met { ends, bends }
}

/// Read custom snap points only when showing or editing them. An empty
/// array deliberately disables the preset points.
pub(super) fn custom_ports(value: &str) -> Option<Vec<Port>> {
    let points: Vec<Vec<f32>> = serde_json::from_str(value).ok()?;
    points
        .into_iter()
        .map(|pt| {
            ((2..=5).contains(&pt.len())
                && (0. ..=1.).contains(&pt[0])
                && (0. ..=1.).contains(&pt[1]))
            .then(|| Port::at(pt[0], pt[1]))
        })
        .collect()
}

impl DiagramNode {
    /// The actual location of a fixed point, including the shape's pose.
    pub fn connection_at(&self, port: Port) -> Point {
        Site::of(self).fixed(port, Fixing::default())
    }

    /// Undo rotation and the style's coordinate transform before storing a drop.
    pub fn perimeter_port(&self, p: Point, reach: f32) -> Option<Port> {
        let site = Site::of(self);
        let at = site.meet(p);
        if (at.0 - p.0).hypot(at.1 - p.1) > reach {
            return None;
        }
        let b = site.b;
        let local = rotate_point(at, b.center(), -site.turn);
        let mut x = ((local.0 - b.x) / b.w).clamp(0., 1.);
        let mut y = ((local.1 - b.y) / b.h).clamp(0., 1.);
        if site.pose.carried {
            if site.pose.flip.0 {
                x = 1. - x;
            }
            if site.pose.flip.1 {
                y = 1. - y;
            }
        }
        for _ in 0..site.pose.turns {
            (x, y) = (y, 1. - x);
        }
        (x.is_finite() && y.is_finite()).then(|| Port::at(x, y))
    }

    /// Custom connection points in file order, or the middle of each side
    /// followed by the preset points between them.
    pub fn connection_points(&self) -> Vec<(Port, (f32, f32))> {
        let fraction = |(x, y): (f32, f32)| Port::Fraction(x.to_bits(), y.to_bits());
        let site = Site::of(self);
        if let Some(points) =
            super::caption::style_value(&self.source_style, "points").and_then(custom_ports)
        {
            return points
                .into_iter()
                .map(|port| (port, site.fixed(port, Fixing::default())))
                .collect();
        }
        if let Some(ratios) = crate::shapes::engineering::ports_of(&self.source_style) {
            return ratios
                .iter()
                .map(|&(x, y)| {
                    let port = Port::at(x, y);
                    (port, site.fixed(port, Fixing::default()))
                })
                .collect();
        }
        let mut ports = SIDES.to_vec();
        match site.border {
            Border::Ellipse | Border::Diamond => {
                let near = if site.border == Border::Ellipse {
                    0.5 - std::f32::consts::FRAC_1_SQRT_2 / 2.
                } else {
                    0.25
                };
                let far = 1. - near;
                ports.extend([(near, near), (far, near), (far, far), (near, far)].map(fraction));
            }
            _ if self.cloud_style.is_some() || self.picture.is_some() => {}
            _ => ports.extend(QUARTERS.map(fraction)),
        }
        ports
            .into_iter()
            .map(|port| (port, site.fixed(port, Fixing::default())))
            .collect()
    }
}

impl DiagramPage {
    pub(super) fn touching(&self, ids: [Option<(u64, Port)>; 2]) -> HashSet<u64> {
        let ids: Vec<u64> = ids.into_iter().flatten().map(|(id, _)| id).collect();
        self.edges
            .iter()
            .filter(|e| {
                [e.from_node, e.to_node]
                    .iter()
                    .flatten()
                    .any(|(id, _)| ids.contains(id))
            })
            .map(|e| e.id)
            .collect()
    }

    /// The drawn line of every visible connector, in stacking order.
    pub fn routes(&self) -> Vec<Route> {
        resolve_connectors(self, None, false)
            .into_iter()
            .filter_map(ResolvedConnector::route)
            .collect()
    }

    /// The drawn line of one connector.
    pub fn route(&self, id: u64) -> Option<Route> {
        let edge = self.edges.iter().find(|e| e.id == id)?;
        // Connectors that share a shape can spread their ends along its side.
        let mut near = self.touching([edge.from_node, edge.to_node]);
        near.insert(id);
        resolve_connectors(self, Some(&near), false)
            .into_iter()
            .find(|c| c.edge == Some(id))
            .and_then(ResolvedConnector::route)
    }

    /// The line a connector would get if this one took the place of the
    /// connector with the same number, or were added.
    pub fn preview(&self, edge: &DiagramEdge) -> Option<Route> {
        let hidden = self.hidden();
        let seen = |e: &DiagramEdge| e.to_folded(&hidden).unwrap_or_else(|| e.clone());
        let own = edge;
        let edge = &self
            .folded_line(&hidden, edge)
            .unwrap_or_else(|| self.routed(edge.clone()));
        let near = self.touching([edge.from_node, edge.to_node]);
        let mut placed = false;
        let mut edges: Vec<_> = self
            .edges
            .iter()
            .filter(|e| e.id == edge.id || (near.contains(&e.id) && !e.hidden(&hidden)))
            .map(|e| {
                if e.id == edge.id {
                    placed = true;
                    edge.clone()
                } else {
                    seen(e)
                }
            })
            .collect();
        if !placed {
            edges.push(edge.clone());
        }
        let used: HashSet<u64> = edges
            .iter()
            .flat_map(|e| [e.from_node, e.to_node])
            .flatten()
            .map(|(id, _)| id)
            .collect();
        let small = DiagramPage {
            id: self.id,
            live: Default::default(),
            hidden_tags: Default::default(),
            origin: Default::default(),
            visio_layers: Vec::new(),
            background: None,
            paper: Default::default(),
            name: String::new(),
            width: self.width,
            height: self.height,
            nodes: self
                .nodes
                .iter()
                .filter(|n| used.contains(&n.id))
                .cloned()
                .collect(),
            edges,
            layers: self.layers.clone(),
            data: None,
        };
        resolve_as_seen(&small, None, false, Some(own))
            .into_iter()
            .find(|c| c.edge == Some(edge.id))
            .and_then(ResolvedConnector::route)
    }

    /// A new connector between two places, not yet on the page.
    pub fn draft(
        &self,
        layer: usize,
        from: Terminal,
        to: Terminal,
        kind: RouteKind,
    ) -> DiagramEdge {
        let is_schematic = [from, to].into_iter().any(|t| match t {
            Terminal::Node(id, _) => self
                .nodes
                .iter()
                .find(|n| n.id == id)
                .is_some_and(|n| n.source_style.is_schematic()),
            Terminal::Point(..) => false,
        });
        let curved = !is_schematic && kind == RouteKind::Curved;
        let orthogonal = is_schematic || kind == RouteKind::RightAngled;
        let stroke = Stroke {
            color: if curved {
                [6, 182, 212, 255]
            } else {
                Stroke::default().color
            },
            width: if curved { 2.0 } else { Stroke::default().width },
            end_arrow: !is_schematic,
            ..Default::default()
        };
        let split = |t: Terminal| match t {
            Terminal::Node(id, port) => (Some((id, port)), None),
            Terminal::Point(x, y) => (None, Some((x, y))),
        };
        let (from_node, from_point) = split(from);
        let (to_node, to_point) = split(to);
        // On a dark page the usual ink would be lost.
        let plain_ink = self.loses(if curved { stroke.color } else { INK });
        let label_color = if plain_ink {
            Some(crate::plain_ink::BLACK)
        } else {
            curved.then_some(stroke.color)
        };
        DiagramEdge {
            html_label: None,
            runs: crate::label::kept(vec![]),
            lost_formatting: false,
            local_from: None,
            local_to: None,
            local_waypoints: None,
            from_fixing: Fixing::default(),
            to_fixing: Fixing::default(),
            group_id: None,
            id: u64::MAX,
            from_node,
            to_node,
            from_point,
            to_point,
            waypoints: Vec::new(),
            label: String::new(),
            place: Default::default(),
            hang: String::new(),
            labels: Vec::new(),
            along_curve: false,
            rtl: None,
            label_color,
            label_color_explicit: false,
            plain_ink,
            halo: None,
            font_size: None,
            font_family: "Alexandria".into(),
            font_style: 0,
            sleek: curved,
            stroke,
            orthogonal,
            elbow_vertical: None,
            sequence: false,
            entity: false,
            segment: false,
            jetty: [super::JETTY; 2],
            layer,
            curved,
            rounded: orthogonal.then_some(!is_schematic),
            auto_route: orthogonal,
            extra: None,
            locked: false,
            state: CellState::default(),
            data: None,
        }
    }

    fn check_terminal(&self, t: Terminal) -> Result<()> {
        match t {
            Terminal::Node(id, _) => ensure!(
                self.nodes.iter().any(|n| n.id == id),
                "connector endpoint node not found"
            ),
            Terminal::Point(x, y) => ensure!(
                x.is_finite() && y.is_finite() && x.abs() <= MAX_COORD && y.abs() <= MAX_COORD,
                "connector end outside canvas limits"
            ),
        }
        Ok(())
    }
}

impl ResolvedConnector {
    pub(super) fn route(self) -> Option<Route> {
        Some(Route {
            id: self.edge?,
            points: crate::arrow::drawn_points(&self.points, self.stroke.curve),
        })
    }
}

impl DiagramEdge {
    fn reverse(&mut self) {
        std::mem::swap(&mut self.from_node, &mut self.to_node);
        std::mem::swap(&mut self.from_point, &mut self.to_point);
        std::mem::swap(&mut self.from_fixing, &mut self.to_fixing);
        std::mem::swap(&mut self.local_from, &mut self.local_to);
        self.waypoints.reverse();
        if let Some(local) = &self.local_waypoints {
            self.local_waypoints = Some(local.iter().rev().copied().collect());
        }
        // The labels stay where they are drawn.
        self.place = self.place.reversed();
        for l in &mut self.labels {
            l.place = l.place.reversed();
        }
    }

    /// This connector with one end somewhere else.
    pub fn with_terminal(&self, start: bool, to: Terminal) -> Self {
        let mut e = self.clone();
        let (node, point) = match to {
            Terminal::Node(id, port) => (Some((id, port)), None),
            Terminal::Point(x, y) => (None, Some((x, y))),
        };
        if start {
            (e.from_node, e.from_point) = (node, point);
            e.from_fixing = Fixing::default();
            e.local_from = None;
        } else {
            (e.to_node, e.to_point) = (node, point);
            e.to_fixing = Fixing::default();
            e.local_to = None;
        }
        e
    }

    /// Where an end goes now.
    pub fn terminal(&self, start: bool) -> Option<Terminal> {
        let (node, point) = if start {
            (self.from_node, self.from_point)
        } else {
            (self.to_node, self.to_point)
        };
        node.map(|(id, port)| Terminal::Node(id, port))
            .or_else(|| point.map(|(x, y)| Terminal::Point(x, y)))
    }
}

impl DiagramSession {
    /// Connect two places, each on a shape or on the empty page.
    pub fn connect(
        &mut self,
        page: usize,
        layer: usize,
        from: Terminal,
        to: Terminal,
        kind: RouteKind,
        label: impl Into<String>,
    ) -> Result<u64> {
        let p = self.pages.get(page).context("page index out of bounds")?;
        ensure!(
            p.layers.get(layer).is_some_and(Layer::editable),
            "layer unavailable"
        );
        let label = label.into();
        ensure!(
            label.len() <= MAX_LABEL_BYTES,
            "edge label exceeds size limit"
        );
        ensure!(
            p.cells() + p.layers.len() - 1 < MAX_CELLS_PER_PAGE,
            "page cell limit exceeded"
        );
        ensure!(
            session_text_bytes(&self.pages).saturating_add(label.len()) <= MAX_SESSION_TEXT_BYTES,
            "session text budget exceeded"
        );
        p.check_terminal(from)?;
        p.check_terminal(to)?;
        let edge = self
            .draft(page, layer, from, to, kind)
            .context("page index out of bounds")?;
        let mut edge = p.routed(edge);
        edge.label = label;
        self.checkpoint();
        edge.id = self.alloc_id();
        let id = edge.id;
        self.pages[page].edges.push(edge);
        Ok(id)
    }

    /// Add a shape at the free end of a new connector, as one undo step. It
    /// takes the colours of `like`, if that is a plain shape.
    pub fn connect_new(
        &mut self,
        page: usize,
        layer: usize,
        from: Terminal,
        (shape, bounds): (NodeKind, Box2),
        like: Option<u64>,
        kind: RouteKind,
    ) -> Result<(u64, u64)> {
        let p = self.pages.get(page).context("page index out of bounds")?;
        p.check_terminal(from)?;
        ensure!(
            p.cells() + p.layers.len() < MAX_CELLS_PER_PAGE,
            "page cell limit exceeded"
        );
        let model = like
            .and_then(|id| p.nodes.iter().find(|n| n.id == id))
            .filter(|n| {
                n.kind != NodeKind::TextBox
                    && n.frame.is_none()
                    && !n.group
                    && n.cloud_style.is_none()
                    && n.picture.is_none()
            })
            .cloned();
        let node = self.insert_node(page, layer, shape, bounds, "")?;
        if shape != NodeKind::TextBox
            && let Some(m) = model
            && let Some(n) = self.pages[page].nodes.last_mut()
        {
            n.fill = m.fill;
            n.stroke = m.stroke;
            n.stroke_width = m.stroke_width;
            n.text_color = m.text_color;
            n.plain_ink = m.plain_ink;
            n.font_size = m.font_size;
            n.font_family = m.font_family;
        } else {
            self.dress_last(page);
        }
        let before = self.revision;
        let edge = match self.connect(
            page,
            layer,
            from,
            Terminal::Node(node, Port::Floating),
            kind,
            "",
        ) {
            Ok(edge) => edge,
            Err(error) => {
                self.undo();
                return Err(error);
            }
        };
        // Undo both at once: drop the step between them.
        if self.undo_stack.back().is_some_and(|s| s.revision == before)
            && let Some(step) = self.undo_stack.pop_back()
        {
            self.history_bytes = self.history_bytes.saturating_sub(step.approx_bytes);
        }
        Ok((edge, node))
    }

    /// Attach or detach one end. True when that changed anything.
    pub fn set_terminal(
        &mut self,
        page: usize,
        id: u64,
        start: bool,
        to: Terminal,
    ) -> Result<bool> {
        let index = self.edge_index(page, id)?;
        self.pages[page].check_terminal(to)?;
        let edge = &self.pages[page].edges[index];
        if edge.terminal(start) == Some(to) {
            return Ok(false);
        }
        let updated = self.pages[page].routed(edge.with_terminal(start, to));
        self.checkpoint();
        self.pages[page].edges[index] = updated;
        self.pages[page].refit();
        Ok(true)
    }

    /// Swap the ends. The arrowheads stay where they are along the line, so
    /// the arrow points the other way, as in draw.io.
    pub fn reverse_edge(&mut self, page: usize, id: u64) -> Result<()> {
        self.reverse_edges(page, &[id])
    }

    /// The same for several connectors in one step.
    pub fn reverse_edges(&mut self, page: usize, ids: &[u64]) -> Result<()> {
        ensure!(!ids.is_empty(), "select a connector");
        let indexes = ids
            .iter()
            .map(|id| self.edge_index(page, *id))
            .collect::<Result<Vec<_>>>()?;
        self.checkpoint();
        for index in indexes {
            self.pages[page].edges[index].reverse();
        }
        Ok(())
    }

    /// Move the free ends and the bends of a connector. False when both ends
    /// are attached and the line has no bends, so nothing can move.
    pub fn move_edge(&mut self, page: usize, id: u64, dx: f32, dy: f32) -> Result<bool> {
        self.move_edges(page, &[id], dx, dy)
    }

    /// The same for several connectors in one step. One to a folded shape stays:
    /// its own bends are not seen.
    pub fn move_edges(&mut self, page: usize, ids: &[u64], dx: f32, dy: f32) -> Result<bool> {
        let mut changed = Vec::new();
        for id in ids {
            let index = self.edge_index(page, *id)?;
            let p = &self.pages[page];
            if p.goes_to_folded(&p.edges[index]) {
                continue;
            }
            if let Some(edge) = self.moved_edge(page, index, dx, dy)? {
                changed.push((index, edge));
            }
        }
        if changed.is_empty() {
            return Ok(false);
        }
        self.checkpoint();
        for (index, edge) in changed {
            self.pages[page].edges[index] = edge;
        }
        self.pages[page].refit();
        Ok(true)
    }

    fn moved_edge(
        &self,
        page: usize,
        index: usize,
        dx: f32,
        dy: f32,
    ) -> Result<Option<DiagramEdge>> {
        let mut e = self.pages[page].edges[index].clone();
        let mut moved = false;
        for (x, y) in e
            .waypoints
            .iter_mut()
            .chain(e.from_point.iter_mut().filter(|_| e.from_node.is_none()))
            .chain(e.to_point.iter_mut().filter(|_| e.to_node.is_none()))
        {
            *x += dx;
            *y += dy;
            ensure!(
                x.is_finite() && y.is_finite() && x.abs() <= MAX_COORD && y.abs() <= MAX_COORD,
                "connector outside canvas limits"
            );
            moved = true;
        }
        if !moved {
            return Ok(None);
        }
        e.local_from = None;
        e.local_to = None;
        e.local_waypoints = None;
        // Moved by hand, it stays there.
        e.auto_route &= e.waypoints.is_empty();
        Ok(Some(e))
    }
}
