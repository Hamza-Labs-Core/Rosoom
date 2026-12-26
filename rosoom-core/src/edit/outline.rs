// SPDX-License-Identifier: MPL-2.0
//! Unattached draw.io lines. A repeated last point closes an outline.
use super::*;

type Point = (f32, f32);

/// Preview draw.io's quadratic segments from their endpoints and controls.
pub fn outline_curve(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if points.len() < 3 {
        return points.to_vec();
    }
    curve(
        points[0],
        points[points.len() - 1],
        &points[1..points.len() - 1],
        [Way::default(); 2],
    )
}

fn validate(points: &[Point]) -> Result<()> {
    ensure!((2..=1002).contains(&points.len()), "invalid point count");
    ensure!(
        points
            .iter()
            .all(|&(x, y)| x.abs() <= MAX_COORD && y.abs() <= MAX_COORD),
        "point outside canvas"
    );
    ensure!(points.windows(2).any(|w| w[0] != w[1]), "empty stroke");
    ensure!(
        points.first() != points.last() || points.len() >= 4,
        "short polygon"
    );
    Ok(())
}

fn assign(edge: &mut DiagramEdge, points: &[Point]) {
    edge.from_point = points.first().copied();
    edge.to_point = points.last().copied();
    edge.waypoints = points[1..points.len() - 1].to_vec();
    edge.local_from = None;
    edge.local_to = None;
    edge.local_waypoints = None;
    edge.auto_route = false;
    edge.sleek = false;
}

impl DiagramSession {
    pub fn draw_outline(
        &mut self,
        page: usize,
        layer: usize,
        points: &[Point],
        curved: bool,
    ) -> Result<u64> {
        validate(points)?;
        let (x, y) = points[0];
        let (u, v) = points[points.len() - 1];
        let id = self.connect(
            page,
            layer,
            Terminal::Point(x, y),
            Terminal::Point(u, v),
            if curved {
                RouteKind::Curved
            } else {
                RouteKind::Straight
            },
            "",
        )?;
        let edge = self.pages[page].edges.last_mut().unwrap();
        assign(edge, points);
        edge.stroke.end_arrow = false;
        edge.rounded = Some(false);
        Ok(id)
    }

    pub fn outline_points(&self, page: usize, id: u64) -> Result<Vec<Point>> {
        let i = self.edge_index(page, id)?;
        let e = &self.pages[page].edges[i];
        ensure!(
            e.group_id.is_none()
                && e.from_node.is_none()
                && e.to_node.is_none()
                && !e.orthogonal
                && !e.entity
                && !e.sequence
                && !e.segment
                && !e.stroke.start_arrow
                && !e.stroke.end_arrow
                && e.from_point.is_some()
                && e.to_point.is_some(),
            "select an unattached outline"
        );
        let points: Vec<_> = e
            .from_point
            .into_iter()
            .chain(e.waypoints.iter().copied())
            .chain(e.to_point)
            .collect();
        validate(&points)?;
        Ok(points)
    }

    /// Apply a draft and optionally break the line at an interior vertex.
    pub fn edit_outline(
        &mut self,
        page: usize,
        id: u64,
        points: &[Point],
        cut: Option<usize>,
    ) -> Result<()> {
        let old = self.outline_points(page, id)?;
        validate(points)?;
        let i = self.edge_index(page, id)?;
        let mut tail = None;
        let mut head = points.to_vec();
        if let Some(k) = cut {
            let e = &self.pages[page].edges[i];
            ensure!(!e.curved, "cut straight outlines only");
            if points.first() == points.last() {
                head.pop();
                ensure!(k < head.len(), "invalid vertex");
                head.rotate_left(k);
            } else {
                ensure!(k > 0 && k < points.len() - 1, "choose an interior point");
                ensure!(
                    self.pages[page].cells() + self.pages[page].layers.len() - 1
                        < MAX_CELLS_PER_PAGE,
                    "page full"
                );
                ensure!(
                    e.data.is_none() && e.label.is_empty() && e.labels.is_empty(),
                    "labelled line"
                );
                let mut second = e.clone();
                validate(&points[k..])?;
                assign(&mut second, &points[k..]);
                tail = Some(second);
                head.truncate(k + 1);
            }
            validate(&head)?;
        }
        if old == head && tail.is_none() {
            return Ok(());
        }
        self.checkpoint();
        assign(&mut self.pages[page].edges[i], &head);
        if let Some(mut e) = tail {
            e.id = self.alloc_id();
            self.pages[page].edges.push(e);
        }
        Ok(())
    }

    /// Orient both lines to bridge the nearest pair of ends, keeping the first style.
    pub fn join_outlines(&mut self, page: usize, a: u64, b: u64) -> Result<()> {
        ensure!(a != b, "choose two lines");
        let mut first = self.outline_points(page, a)?;
        let mut second = self.outline_points(page, b)?;
        let i = self.edge_index(page, a)?;
        let j = self.edge_index(page, b)?;
        let edges = &self.pages[page].edges;
        ensure!(
            edges[i].layer == edges[j].layer
                && !edges[i].curved
                && !edges[j].curved
                && edges[j].data.is_none()
                && edges[j].label.is_empty()
                && edges[j].labels.is_empty()
                && first.first() != first.last()
                && second.first() != second.last(),
            "choose two open lines"
        );
        let mut best = (f32::INFINITY, false, false);
        for flip in [false, true] {
            for reverse in [false, true] {
                let p = first[if flip { 0 } else { first.len() - 1 }];
                let q = second[if reverse { second.len() - 1 } else { 0 }];
                let d = (p.0 - q.0).hypot(p.1 - q.1);
                if d < best.0 {
                    best = (d, flip, reverse);
                }
            }
        }
        if best.1 {
            first.reverse();
        }
        if best.2 {
            second.reverse();
        }
        first.extend_from_slice(&second[usize::from(best.0 == 0.)..]);
        validate(&first)?;
        self.checkpoint();
        assign(&mut self.pages[page].edges[i], &first);
        self.pages[page].edges.remove(j);
        Ok(())
    }
}
