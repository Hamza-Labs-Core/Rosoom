// SPDX-License-Identifier: MPL-2.0
//! Editable Visio connectors. Coordinates live on the edge, while row numbers,
//! knot vectors and weights travel with the existing Visio copy metadata.
use super::outline::Outline;
use crate::edit::{DiagramEdge, DiagramNode, Port, curve_controls, style_value, way};
use std::collections::{BTreeMap, HashMap};

type Point = (f32, f32);
/// First point in the control polygon, degree, knots, weights. The final
/// knot is repeated implicitly, as in a ShapeSheet NURBSTo row.
pub(super) type Span = (usize, usize, Vec<f64>, Vec<f64>);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Route {
    pub points: Vec<Point>,
    pub spans: Vec<Span>,
}

fn spans(edge: &DiagramEdge) -> Option<Vec<Span>> {
    let text = edge.data.as_ref()?.value("visioSplines")?;
    let (count, spans): (usize, Vec<Span>) = serde_json::from_str(text).ok()?;
    // The copy is editable. A new number of bends invalidates old row indices.
    if count != edge.waypoints.len() + 2 || spans.is_empty() {
        return None;
    }
    let mut last = 0;
    for (start, degree, knots, weights) in &spans {
        if *start < last
            || !(1..=25).contains(degree)
            || weights.len() <= *degree
            || !(3..=super::outline::KNOTS).contains(&weights.len())
            || knots.len() != weights.len() + 1
            || !knots.is_sorted()
            || weights.iter().any(|&w| w <= 0. || w > 1e6)
            || knots.iter().any(|k| k.abs() > 1e6)
        {
            return None;
        }
        last = start.checked_add(weights.len() - 1)?;
        if last >= count {
            return None;
        }
    }
    Some(spans)
}

fn polygon(edge: &DiagramEdge, a: Point, b: Point) -> Vec<Point> {
    std::iter::once(a)
        .chain(edge.waypoints.iter().copied())
        .chain([b])
        .collect()
}

pub(crate) fn spline_points(edge: &DiagramEdge, a: Point, b: Point) -> Option<Vec<Point>> {
    let spans = spans(edge)?;
    let points: Vec<_> = polygon(edge, a, b)
        .into_iter()
        .map(|(x, y)| (f64::from(x), f64::from(y)))
        .collect();
    Outline::sample(&points, &spans)
}

/// Match the importer's elbow rule so saved vertices reopen as right angles.
pub(super) fn orthogonal(points: &[Point]) -> bool {
    points.len() > 2
        && points.windows(3).all(|p| {
            (p[0].0 == p[1].0 && p[1].1 == p[2].1) || (p[0].1 == p[1].1 && p[1].0 == p[2].0)
        })
}

impl Route {
    pub fn polyline(edge: &DiagramEdge, resolved: Vec<Point>) -> Self {
        // The router can coalesce closely spaced manual vertices. Prefer the
        // originals only while both live endpoints still fit those elbows.
        let manual = edge.orthogonal
            && !edge.auto_route
            && !edge.waypoints.is_empty()
            && edge
                .data
                .as_deref()
                .is_some_and(|d| d.value("visioShape").is_some());
        let points = manual
            .then(|| polygon(edge, resolved[0], resolved[resolved.len() - 1]))
            .filter(|p| orthogonal(p))
            .unwrap_or(resolved);
        Self {
            points,
            spans: vec![],
        }
    }

    pub fn for_edge(
        nodes: &HashMap<u64, &DiagramNode>,
        edge: &DiagramEdge,
        a: Point,
        b: Point,
        walls: Option<&crate::edit::Walls>,
    ) -> Self {
        if let Some(spans) = spans(edge) {
            return Self {
                points: polygon(edge, a, b),
                spans,
            };
        }
        let ways = [edge.from_node, edge.to_node].map(|end| {
            end.and_then(|(id, port)| nodes.get(&id).map(|n| way(port, n.rotation_deg)))
                .unwrap_or_default()
        });
        let detour = walls.and_then(|walls| walls.around(edge, [a, b], ways, &edge.waypoints));
        if detour.is_none() && edge.waypoints.is_empty() {
            let [p, q] = curve_controls(a, b, ways);
            return Self {
                points: vec![a, p, q, b],
                spans: vec![(0, 3, vec![0., 0., 0., 0., 1.], vec![1.; 4])],
            };
        }
        // Draw.io joins successive quadratic segments at the midpoint of
        // adjacent controls, a clamped uniform quadratic B-spline.
        let points = match detour {
            Some(detour) => std::iter::once(a).chain(detour.points).chain([b]).collect(),
            None => polygon(edge, a, b),
        };
        let n = points.len();
        let knots = [0., 0., 0.]
            .into_iter()
            .chain((1..=n - 2).map(|k| k as f64))
            .collect();
        Self {
            points,
            spans: vec![(0, 2, knots, vec![1.; n])],
        }
    }
}

#[derive(Default)]
pub(super) struct Ports {
    pub rows: BTreeMap<u32, Point>,
    indices: HashMap<Port, u32>,
    next: u32,
}

impl Ports {
    pub fn new(data: Option<&crate::edit::CellData>) -> Self {
        let mut rows: BTreeMap<u32, Point> = data
            .and_then(|d| d.value("visioConnections"))
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        rows.retain(|ix, (x, y)| {
            *ix <= i32::MAX as u32 - 100 && x.abs() <= 100_000. && y.abs() <= 100_000.
        });
        let mut indices = HashMap::new();
        for (&ix, &(x, y)) in &rows {
            indices.entry(Port::at(x, y)).or_insert(ix);
        }
        Self {
            rows,
            indices,
            next: 0,
        }
    }

    /// Reuse the original row when several ports coincide. A center selected
    /// without a connection row is whole-shape glue.
    pub fn attach(&mut self, edge: &DiagramEdge, end: bool, port: Port) -> Option<u32> {
        if port == Port::Floating {
            return None;
        }
        let key = if end { "visioEntryRow" } else { "visioExitRow" };
        let saved = edge
            .extra
            .as_deref()
            .and_then(|s| style_value(s, key))
            .and_then(|s| s.parse().ok());
        let ratio = port.drawio_ratio();
        if let Some(ix) = saved
            && self.rows.get(&ix) == Some(&ratio)
        {
            return Some(ix);
        }
        if port == Port::Center {
            return None;
        }
        if let Some(&ix) = self.indices.get(&port) {
            return Some(ix);
        }
        while self.rows.contains_key(&self.next) {
            self.next += 1;
        }
        self.rows.insert(self.next, ratio);
        self.indices.insert(port, self.next);
        Some(self.next)
    }
}
