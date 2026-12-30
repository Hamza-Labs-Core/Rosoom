// SPDX-License-Identifier: MPL-2.0
//! The outline of a shape: the rows of one geometry section, in inches from
//! the bottom left corner of the shape.
use super::connectors::{Route, Span};
use super::sheet::{Names, Row, Section, number};
use crate::PathBuilder;
use std::f64::consts::{FRAC_PI_2, TAU};

pub(super) type P = (f64, f64);

/// Points of one curve row, and of all lines that are drawn for it.
pub(super) const KNOTS: usize = 4096;
const STEPS: usize = 24;
/// Lines for one part of a spline. It is drawn with these, so there are enough
/// of them to look round on a large screen.
const SPLINE_STEPS: usize = 64;
const TINY: f64 = 1e-9;
/// Steps of all outlines of a file, and the numbers that curves are given by. A
/// curve of a high degree counts more often, because it takes longer.
pub(super) const POINTS: usize = 2_000_000;

#[derive(Debug)]
enum Step {
    Line(P),
    /// A line that is a small part of a curve.
    Chord(P),
    Cubic(P, P, P),
}

/// Lines and curves that are drawn without lifting the pen.
#[derive(Debug)]
pub(super) struct Run {
    start: P,
    steps: Vec<Step>,
    // The range of tessellated steps corresponding to an original NURBSTo.
    curves: Vec<Curve>,
    pub closed: bool,
}

#[derive(Debug)]
struct Curve {
    steps: std::ops::Range<usize>,
    controls: Vec<P>,
    span: Span,
}

#[derive(Debug, Default)]
pub(super) struct Outline<'a> {
    pub hidden: bool,
    pub filled: bool,
    pub lined: bool,
    pub runs: Vec<Run>,
    /// Two points of each line that has no end.
    pub endless: Vec<(P, P)>,
    /// Rows that cannot be read.
    pub unknown: Vec<&'a str>,
    /// There was no room for all of it.
    pub cut: bool,
    left: usize,
}

struct Spline {
    points: Vec<P>,
    knots: Vec<f64>,
    last: f64,
    degree: f64,
}

impl Run {
    fn end(&self) -> P {
        match self.steps.last() {
            Some(Step::Line(p) | Step::Chord(p) | Step::Cubic(_, _, p)) => *p,
            None => self.start,
        }
    }
    pub fn trace(&self, path: &mut PathBuilder, at: impl Fn(P) -> (f32, f32)) {
        let (x, y) = at(self.start);
        path.move_to(x, y);
        for step in &self.steps {
            match step {
                Step::Line(p) | Step::Chord(p) => {
                    let (x, y) = at(*p);
                    path.line_to(x, y);
                }
                Step::Cubic(a, b, c) => {
                    let ((ax, ay), (bx, by), (x, y)) = (at(*a), at(*b), at(*c));
                    path.cubic_to(ax, ay, bx, by, x, y);
                }
            }
        }
        if self.closed {
            path.close();
        }
    }
    /// Put an arc where two straight lines meet. It takes no more than half of
    /// each, so that the arcs at both ends of a line have room.
    fn round(&mut self, radius: f64) {
        let mut out: Vec<Step> = Vec::with_capacity(2 * self.steps.len());
        let mut from = self.start;
        // The last line of a closed run meets the first one.
        let first = match self.steps.first() {
            Some(Step::Line(p)) if self.closed => Some(*p),
            _ => None,
        };
        let mut steps = std::mem::take(&mut self.steps).into_iter().peekable();
        while let Some(step) = steps.next() {
            let Step::Line(corner) = step else {
                if let Step::Chord(p) | Step::Cubic(_, _, p) = step {
                    from = p;
                }
                out.push(step);
                continue;
            };
            let last = steps.peek().is_none();
            let next = match steps.peek() {
                Some(Step::Line(p)) => Some(*p),
                Some(_) => None,
                None => first,
            };
            match next.and_then(|next| arc_between(from, corner, next, radius)) {
                Some((start, a, b, end)) => {
                    out.extend([Step::Line(start), Step::Cubic(a, b, end)]);
                    if last {
                        self.start = end;
                    }
                }
                None => out.push(Step::Line(corner)),
            }
            from = corner;
        }
        self.steps = out;
    }
    /// Recover the control polygon for editing while keeping the viewer's
    /// sampling independent of the editable copy.
    pub fn route(&self, map: super::Map, rounded: bool) -> Option<Route> {
        if !rounded
            && self.curves.is_empty()
            && !self.steps.iter().any(|s| matches!(s, Step::Cubic(..)))
        {
            return None;
        }
        let mut points = vec![self.start];
        let mut spans = vec![];
        let mut curves = self.curves.iter().peekable();
        let mut i = 0;
        while i < self.steps.len() {
            let start = points.len() - 1;
            if let Some(c) = curves.next_if(|c| c.steps.start == i) {
                let mut span = c.span.clone();
                span.0 = start;
                spans.push(span);
                points.extend_from_slice(&c.controls);
                i = c.steps.end;
                continue;
            }
            match self.steps[i] {
                Step::Line(p) | Step::Chord(p) => points.push(p),
                Step::Cubic(a, b, p) => {
                    spans.push((start, 3, vec![0., 0., 0., 0., 1.], vec![1.; 4]));
                    points.extend([a, b, p]);
                }
            }
            i += 1;
        }
        if !points.iter().all(|&p| super::in_reach(map.at(p))) {
            return None;
        }
        Some(Route {
            points: points.into_iter().map(|p| super::to_page(map, p)).collect(),
            spans,
        })
    }

    /// Its corners, and points along its curves.
    pub fn flat(&self) -> impl Iterator<Item = P> + '_ {
        let mut from = self.start;
        let rest = self.steps.iter().flat_map(move |step| {
            let start = from;
            let (count, curve) = match step {
                Step::Line(p) | Step::Chord(p) => (1, (start, *p, *p)),
                Step::Cubic(a, b, c) => (STEPS, (*a, *b, *c)),
            };
            from = curve.2;
            (1..=count).map(move |i| {
                if i == count {
                    return curve.2;
                }
                let t = i as f64 / count as f64;
                let s = 1. - t;
                let (p, q, r, u) = (s * s * s, 3. * s * s * t, 3. * s * t * t, t * t * t);
                let mix = |a: f64, b: f64, c: f64, d: f64| a * p + b * q + c * r + d * u;
                (
                    mix(start.0, curve.0.0, curve.1.0, curve.2.0),
                    mix(start.1, curve.0.1, curve.1.1, curve.2.1),
                )
            })
        });
        std::iter::once(self.start).chain(rest)
    }
}

impl<'a> Outline<'a> {
    /// `points` are the ones that the file has used.
    pub fn read(section: &Section<'a>, (w, h): P, names: &Names, points: &mut usize) -> Self {
        let mut out = Outline {
            hidden: section.is_on("NoShow"),
            filled: !section.is_on("NoFill"),
            lined: !section.is_on("NoLine"),
            left: POINTS.saturating_sub(*points),
            ..Default::default()
        };
        if out.hidden {
            return out;
        }
        let mut spline: Option<Spline> = None;
        for row in section.rows.values() {
            if out.cut {
                break;
            }
            if row.kind != "SplineKnot"
                && let Some(spline) = spline.take()
            {
                out.spline(spline);
            }
            if out.row(row, &mut spline, (w, h), names).is_none() {
                out.unknown.push(row.kind);
                // Go on from where the row ends, when it says that.
                let get = |key: &str| row.cells.get(key)?.length(names);
                if let (Some(x), Some(y)) = (get("X"), get("Y")) {
                    let part = row.kind.starts_with("Rel");
                    out.move_to(if part { (x * w, y * h) } else { (x, y) });
                }
            }
        }
        if let Some(spline) = spline {
            out.spline(spline);
        }
        out.runs.retain(|run| !run.steps.is_empty());
        for run in &mut out.runs {
            let (a, b) = (run.start, run.end());
            run.closed = (a.0 - b.0).hypot(a.1 - b.1) < 1e-4;
        }
        *points = POINTS - out.left;
        out
    }

    /// Round the corners between straight lines.
    pub fn round(&mut self, radius: f64) {
        if radius > TINY {
            self.runs.iter_mut().for_each(|run| run.round(radius));
        }
    }

    /// Draw what a row says. `None` when it cannot be read.
    fn row(
        &mut self,
        row: &Row<'a>,
        spline: &mut Option<Spline>,
        (w, h): P,
        names: &Names,
    ) -> Option<()> {
        let get = |key: &str| row.cells.get(key).and_then(|c| c.length(names));
        let point = |x: &str, y: &str| Some((get(x)?, get(y)?));
        let part = |x: &str, y: &str| point(x, y).map(|(x, y)| (x * w, y * h));
        let list = |key: &str| row.cells.get(key).map_or("", |c| c.v);
        match row.kind {
            "MoveTo" => self.move_to(point("X", "Y")?),
            "RelMoveTo" => self.move_to(part("X", "Y")?),
            "LineTo" => self.line_to(point("X", "Y")?),
            "RelLineTo" => self.line_to(part("X", "Y")?),
            "ArcTo" => {
                let (from, to, bow) = (self.end()?, point("X", "Y")?, get("A")?);
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let long = dx.hypot(dy).max(TINY);
                // Seen along the way, a positive bow is on the right.
                let top = (
                    (from.0 + to.0) / 2. + bow * dy / long,
                    (from.1 + to.1) / 2. - bow * dx / long,
                );
                self.arc(top, to, 0., 1.);
            }
            "EllipticalArcTo" => {
                let ratio = get("D").filter(|d| *d > 0.)?;
                self.end()?;
                self.arc(point("A", "B")?, point("X", "Y")?, get("C")?, ratio);
            }
            "RelEllipticalArcTo" => {
                let ratio = get("D").filter(|d| *d > 0.)?;
                self.end()?;
                self.arc(part("A", "B")?, part("X", "Y")?, get("C")?, ratio);
            }
            "RelCubBezTo" => {
                let curve = (part("A", "B")?, part("C", "D")?, part("X", "Y")?);
                self.cubic(curve.0, curve.1, curve.2)?;
            }
            "RelQuadBezTo" => {
                let (from, c, to) = (self.end()?, part("A", "B")?, part("X", "Y")?);
                let near = |p: P| {
                    let at = |p: f64, c: f64| p + (c - p) * 2. / 3.;
                    (at(p.0, c.0), at(p.1, c.1))
                };
                self.cubic(near(from), near(to), to)?;
            }
            "Ellipse" => {
                let (c, a, b) = (point("X", "Y")?, point("A", "B")?, point("C", "D")?);
                self.ellipse(c, a, b);
            }
            "InfiniteLine" => {
                let line = (point("X", "Y")?, point("A", "B")?);
                if self.spend(1) {
                    self.endless.push(line);
                }
            }
            "PolylineTo" => {
                let (to, v) = (point("X", "Y")?, arguments(list("A"), "POLYLINE")?);
                self.end()?;
                if !self.spend(v.len()) {
                    return Some(());
                }
                let (kinds, points) = v.split_at_checked(2)?;
                let (kx, ky) = (unit(kinds[0], w), unit(kinds[1], h));
                for p in points.as_chunks::<2>().0 {
                    self.line_to((p[0] * kx, p[1] * ky));
                }
                self.line_to(to);
            }
            "NURBSTo" => {
                let (from, to) = (self.end()?, point("X", "Y")?);
                let v = arguments(list("E"), "NURBS")?;
                if !self.spend(v.len()) {
                    return Some(());
                }
                let (head, inner) = v.split_at_checked(4)?;
                let (kx, ky) = (unit(head[2], w), unit(head[3], h));
                let mut points = vec![(from.0, from.1, get("D")?)];
                let mut knots = vec![get("C")?];
                for p in inner.as_chunks::<4>().0 {
                    points.push((p[0] * kx, p[1] * ky, p[3]));
                    knots.push(p[2]);
                }
                points.push((to.0, to.1, get("B")?));
                knots.extend([get("A")?, head[0]]);
                let start = self.runs.last()?.steps.len();
                let degree = self.curve(&points, knots.clone(), head[1])?;
                let run = self.runs.last_mut()?;
                // A two-point spline has no inner tuple for the NURBS formula.
                // Keep its straight step, without a curve span.
                if points.len() >= 3 && run.steps.len() > start && !self.cut {
                    run.curves.push(Curve {
                        steps: start..run.steps.len(),
                        controls: points.iter().skip(1).map(|p| (p.0, p.1)).collect(),
                        span: (0, degree, knots, points.iter().map(|p| p.2).collect()),
                    });
                }
            }
            "SplineStart" => {
                let (from, next) = (self.end()?, point("X", "Y")?);
                *spline = Some(Spline {
                    points: vec![from, next],
                    knots: vec![get("B")?, get("A")?],
                    last: get("C")?,
                    degree: get("D")?,
                });
            }
            "SplineKnot" => {
                let (p, knot) = (point("X", "Y")?, get("A")?);
                let spline = spline.as_mut()?;
                if spline.points.len() < KNOTS {
                    spline.points.push(p);
                    spline.knots.push(knot);
                }
            }
            _ => return None,
        }
        Some(())
    }

    /// Every point that the outline is made of.
    pub fn points(&self) -> impl Iterator<Item = P> + '_ {
        self.runs.iter().flat_map(|run| {
            std::iter::once(run.start).chain(run.steps.iter().flat_map(|step| match step {
                Step::Line(p) | Step::Chord(p) => [*p; 3],
                Step::Cubic(a, b, c) => [*a, *b, *c],
            }))
        })
    }

    fn end(&self) -> Option<P> {
        self.runs.last().map(Run::end)
    }
    /// Take from what is left for the file.
    fn spend(&mut self, points: usize) -> bool {
        match self.left.checked_sub(points) {
            Some(left) => self.left = left,
            None => self.cut = true,
        }
        !self.cut
    }
    pub(super) fn sample(points: &[P], spans: &[Span]) -> Option<Vec<(f32, f32)>> {
        let mut out = Outline {
            left: 100_000,
            ..Default::default()
        };
        out.move_to(*points.first()?);
        let mut at = 0;
        for (start, degree, knots, weights) in spans {
            for &p in &points[at + 1..=*start] {
                out.line_to(p);
            }
            at = start + weights.len() - 1;
            let controls: Vec<_> = points[*start..=at]
                .iter()
                .zip(weights)
                .map(|(&(x, y), &w)| (x, y, w))
                .collect();
            out.curve(&controls, knots.clone(), *degree as f64)?;
            if out.cut {
                return None;
            }
        }
        for &p in &points[at + 1..] {
            out.line_to(p);
        }
        (!out.cut).then(|| out.runs[0].flat().map(super::single).collect())
    }

    fn move_to(&mut self, start: P) {
        if !self.spend(1) {
            return;
        }
        self.runs.push(Run {
            start,
            steps: vec![],
            curves: vec![],
            closed: false,
        });
    }
    /// The first row may be a line: it starts in the corner.
    fn step(&mut self, step: Step) {
        if !self.spend(1) {
            return;
        }
        if self.runs.is_empty() {
            self.move_to((0., 0.));
        }
        if let Some(run) = self.runs.last_mut() {
            run.steps.push(step);
        }
    }
    fn line_to(&mut self, p: P) {
        self.step(Step::Line(p));
    }
    fn cubic(&mut self, a: P, b: P, c: P) -> Option<()> {
        self.end()?;
        self.step(Step::Cubic(a, b, c));
        Some(())
    }

    /// The part of an ellipse from where the pen is, through a point, to
    /// another. One axis is turned by `angle` and `ratio` times the other.
    fn arc(&mut self, through: P, to: P, angle: f64, ratio: f64) {
        let Some(from) = self.end() else { return };
        // Turned back and pressed together it is a circle.
        let (sin, cos) = angle.sin_cos();
        let round = |(x, y): P| ((x * cos + y * sin) / ratio, y * cos - x * sin);
        let back = |(x, y): P| {
            let x = x * ratio;
            (x * cos - y * sin, x * sin + y * cos)
        };
        let (a, b, c) = (round(from), round(through), round(to));
        let (bx, by) = (b.0 - a.0, b.1 - a.1);
        let (cx, cy) = (c.0 - a.0, c.1 - a.1);
        let area = 2. * (bx * cy - by * cx);
        let (bb, cc) = (bx * bx + by * by, cx * cx + cy * cy);
        // Three points on a line.
        if area.abs() <= 1e-7 * (bb + cc) {
            return self.line_to(to);
        }
        let middle = (
            a.0 + (cy * bb - by * cc) / area,
            a.1 + (bx * cc - cx * bb) / area,
        );
        let radius = (a.0 - middle.0).hypot(a.1 - middle.1);
        let turn = |p: P| (p.1 - middle.1).atan2(p.0 - middle.0);
        let first = turn(a);
        let mut sweep = (turn(c) - first).rem_euclid(TAU);
        // Clockwise when the point on the way is to the left of the chord.
        if area < 0. {
            sweep -= TAU;
        }
        let count = (sweep.abs() / FRAC_PI_2).ceil().clamp(1., 4.);
        let part = sweep / count;
        let reach = radius * 4. / 3. * (part / 4.).tan();
        let on = |t: f64| (middle.0 + radius * t.cos(), middle.1 + radius * t.sin());
        for i in 0..count as usize {
            let (t, u) = (first + part * i as f64, first + part * (i + 1) as f64);
            let (p, q) = (on(t), on(u));
            let end = if i + 1 == count as usize { to } else { back(q) };
            self.step(Step::Cubic(
                back((p.0 - reach * t.sin(), p.1 + reach * t.cos())),
                back((q.0 + reach * u.sin(), q.1 - reach * u.cos())),
                end,
            ));
        }
    }

    /// From the middle and the ends of both axes.
    fn ellipse(&mut self, middle: P, a: P, b: P) {
        const REACH: f64 = 0.552_284_749_830_793_4;
        let (u, v) = (
            (a.0 - middle.0, a.1 - middle.1),
            (b.0 - middle.0, b.1 - middle.1),
        );
        let on = |s: f64, t: f64| (middle.0 + u.0 * s + v.0 * t, middle.1 + u.1 * s + v.1 * t);
        self.move_to(on(1., 0.));
        for (s, t) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)] {
            // A quarter from (s, t) to (-t, s).
            self.step(Step::Cubic(
                on(s - t * REACH, t + s * REACH),
                on(-t + s * REACH, s + t * REACH),
                on(-t, s),
            ));
        }
    }

    fn spline(&mut self, spline: Spline) {
        let points: Vec<_> = spline.points.iter().map(|p| (p.0, p.1, 1.)).collect();
        let mut knots = spline.knots;
        knots.push(spline.last);
        if self.curve(&points, knots, spline.degree).is_none() {
            self.unknown.push("SplineStart");
        }
    }

    /// A rational B-spline, drawn as short lines. A file leaves out that the
    /// last knot is there several times.
    fn curve(
        &mut self,
        points: &[(f64, f64, f64)],
        mut knots: Vec<f64>,
        degree: f64,
    ) -> Option<usize> {
        if !(1. ..=25.).contains(&degree) || points.len() > KNOTS {
            return None;
        }
        let degree = (degree as usize).min(points.len() - 1);
        knots.resize(points.len() + degree + 1, *knots.last()?);
        let good = knots.iter().all(|k| k.is_finite())
            && knots.is_sorted()
            && points.iter().all(|p| p.2 > 0. && p.2.is_finite());
        if !good {
            return None;
        }
        // Fewer steps for each part when there are many.
        let steps = (KNOTS / points.len()).clamp(2, SPLINE_STEPS);
        let lines = (points.len() - degree) * if degree == 1 { 1 } else { steps };
        if !self.spend(lines * (degree * degree / 16)) || lines > self.left {
            self.cut = true;
            return Some(degree);
        }
        let mut work = Vec::with_capacity(degree + 1);
        for span in degree..points.len() {
            let (from, to) = (knots[span], knots[span + 1]);
            if to - from <= TINY {
                continue;
            }
            let steps = if degree == 1 { 1 } else { steps };
            for i in 1..=steps {
                let at = from + (to - from) * i as f64 / steps as f64;
                // De Boor, with the weight as a third coordinate.
                work.clear();
                work.extend(
                    points[span - degree..=span]
                        .iter()
                        .map(|(x, y, w)| [x * w, y * w, *w]),
                );
                for level in 1..=degree {
                    for j in (level..=degree).rev() {
                        let low = knots[span - degree + j];
                        let high = knots[span + 1 + j - level];
                        let t = if high - low > 0. {
                            (at - low) / (high - low)
                        } else {
                            0.
                        };
                        let before = work[j - 1];
                        for (v, before) in work[j].iter_mut().zip(before) {
                            *v = before + (*v - before) * t;
                        }
                    }
                }
                let [x, y, w] = work[degree];
                self.step(Step::Chord((x / w, y / w)));
            }
        }
        let (x, y, _) = points[points.len() - 1];
        let end = self.end()?;
        if (end.0 - x).hypot(end.1 - y) > TINY {
            self.line_to((x, y));
        }
        // The editable route must use the same effective degree as the viewer.
        Some(degree)
    }
}

/// The arc that rounds a corner: where it begins, the two points that bend it,
/// and where it ends.
fn arc_between(from: P, corner: P, to: P, radius: f64) -> Option<(P, P, P, P)> {
    let way = |a: P, b: P| {
        let long = (b.0 - a.0).hypot(b.1 - a.1);
        (long > TINY).then_some(((b.0 - a.0) / long, (b.1 - a.1) / long, long))
    };
    let (u, v) = (way(from, corner)?, way(corner, to)?);
    let turn = (u.0 * v.0 + u.1 * v.1).clamp(-1., 1.).acos();
    // Straight on, or straight back.
    if !(1e-3..std::f64::consts::PI - 1e-3).contains(&turn) {
        return None;
    }
    let half = (turn / 2.).tan();
    let cut = (radius * half).min(u.2 / 2.).min(v.2 / 2.);
    let bend = cut - cut / half * 4. / 3. * (turn / 4.).tan();
    let before = |by: f64| (corner.0 - u.0 * by, corner.1 - u.1 * by);
    let after = |by: f64| (corner.0 + v.0 * by, corner.1 + v.1 * by);
    Some((before(cut), before(bend), after(bend), after(cut)))
}

/// 0 for a part of the size, 1 for inches.
fn unit(kind: f64, size: f64) -> f64 {
    if kind == 0. { size } else { 1. }
}

/// The numbers of `NAME(1, 2, 3)`.
fn arguments(value: &str, name: &str) -> Option<Vec<f64>> {
    let inner = value
        .trim()
        .strip_prefix(name)?
        .trim_start()
        .strip_prefix('(')?
        .strip_suffix(')')?;
    let numbers: Option<Vec<f64>> = inner.split(',').take(4 * KNOTS).map(number).collect();
    numbers
}
