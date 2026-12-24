// SPDX-License-Identifier: MPL-2.0
//! The next shape of a flow: a copy beside a shape, with a connector to it.
use super::*;

/// Between a shape and the next one, on the page.
const GAP: f32 = 80.;
/// Between two shapes that come from the same one.
const BESIDE: f32 = 30.;
/// The least that is left around a new shape.
const ROOM: f32 = 20.;

/// What a step to one side of a shape comes to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    /// A copy goes here. The box is the one that is seen, also when the shape
    /// is turned.
    Copy(Box2),
    /// This shape is there already and has no connector to the first yet.
    Shape(u64),
}

fn apart(a: Box2, b: Box2, room: f32) -> bool {
    a.x >= b.x + b.w + room
        || b.x >= a.x + a.w + room
        || a.y >= b.y + b.h + room
        || b.y >= a.y + a.h + room
}

impl DiagramPage {
    /// The next place on the side `(dx, dy)` of a shape. When it is taken by a
    /// shape that is connected already, the new one goes beside that: below
    /// it, or after it as the text runs.
    pub fn next_to(&self, id: u64, (dx, dy): (f32, f32), rtl: bool) -> Option<Next> {
        let node = self.nodes.iter().find(|n| n.id == id && !n.group)?;
        let from = node.seen_bounds();
        let hidden = self.hidden();
        let others: Vec<(&DiagramNode, Box2)> = self
            .nodes
            .iter()
            .filter(|n| n.id != id && !n.group && n.frame.is_none() && !hidden.contains(&n.id))
            .map(|n| (n, n.seen_bounds()))
            .collect();
        let step = |dx: f32, dy: f32| {
            let (x, y) = (dx * (from.w + GAP), dy * (from.h + GAP));
            Box2::new(from.x + x, from.y + y, from.w, from.h)
        };
        let asked = step(dx, dy);
        let open: HashSet<u64> = self.selectable().into_iter().collect();
        let linked = |other: u64| {
            self.edges.iter().any(|e| {
                let ends = [e.from_node, e.to_node].map(|end| end.map(|(id, _)| id));
                ends == [Some(id), Some(other)] || ends == [Some(other), Some(id)]
            })
        };
        let center = asked.center();
        let over = |b: &Box2| {
            let (x, y) = b.center();
            asked.contains(x, y) || b.contains(center.0, center.1)
        };
        let there = others
            .iter()
            .filter(|(n, b)| n.kind != NodeKind::TextBox && open.contains(&n.id) && over(b))
            .map(|(n, b)| {
                let (x, y) = b.center();
                ((x - center.0).hypot(y - center.1), n.id)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, other)) = there.filter(|(_, other)| !linked(*other)) {
            return Some(Next::Shape(other));
        }
        // A shape that is not on the page itself has no page to stay on.
        let inside = from.x >= 0.
            && from.y >= 0.
            && from.x + from.w <= self.width
            && from.y + from.h <= self.height;
        let on_page = |b: Box2| {
            if !inside {
                return b;
            }
            Box2::new(
                b.x.min(self.width - b.w).max(0.),
                b.y.min(self.height - b.h).max(0.),
                b.w,
                b.h,
            )
        };
        let side = if dx == 0. && rtl { -1. } else { 1. };
        let beside = (0..=8).flat_map(|n| {
            let n = n as f32 * side;
            [n, -n].map(|n| {
                let across = (dy.abs() * n, dx.abs() * n);
                Box2::new(
                    asked.x + across.0 * (from.w + BESIDE),
                    asked.y + across.1 * (from.h + BESIDE),
                    from.w,
                    from.h,
                )
            })
        });
        let elsewhere = [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)].map(|(dx, dy)| step(dx, dy));
        let clear = |b: &Box2| {
            apart(*b, from, ROOM) && others.iter().all(|(_, other)| apart(*b, *other, ROOM))
        };
        let place = beside.chain(elsewhere).map(on_page).find(clear);
        Some(Next::Copy(place.unwrap_or(asked)))
    }
}

impl DiagramSession {
    /// Add what `next_to` found, with a connector, in one step to undo. Gives
    /// the connector and the shape at its other end.
    pub fn add_next(
        &mut self,
        page: usize,
        id: u64,
        next: Next,
        kind: RouteKind,
    ) -> Result<(u64, u64)> {
        let p = self.pages.get(page).context("page index out of bounds")?;
        let node = p.nodes.iter().find(|n| n.id == id && !n.group);
        let node = node.context("node not found")?;
        let layer = node.layer;
        let from = Terminal::Node(id, Port::Floating);
        let to = |id| Terminal::Node(id, Port::Floating);
        p.check_terminal(from)?;
        let place = match next {
            Next::Shape(other) => {
                let edge = self.connect(page, layer, from, to(other), kind, "")?;
                return Ok((edge, other));
            }
            Next::Copy(place) => place,
        };
        ensure!(
            p.cells() + p.layers.len() < MAX_CELLS_PER_PAGE,
            "page cell limit exceeded"
        );
        let seen = node.seen_bounds();
        let mut copy = node.clone();
        copy.group_id = None;
        // An empty text box could not be seen. The name of a service, and a
        // label with lines in it, are part of the shape.
        let words = copy.kind == NodeKind::TextBox
            || copy.cloud_style.is_some()
            || copy
                .html_label
                .as_deref()
                .is_some_and(crate::label::has_rule);
        if !words {
            copy.label.clear();
            copy.html_label = None;
            copy.runs = Default::default();
            copy.lost_formatting = false;
        }
        let (dx, dy) = (place.x - seen.x, place.y - seen.y);
        let new = self.paste_nodes(page, layer, &[copy], dx, dy)?[0];
        let before = self.revision;
        match self.connect(page, layer, from, to(new), kind, "") {
            Ok(edge) => {
                // Undo both at once: drop the step between them.
                if self.undo_stack.back().is_some_and(|s| s.revision == before)
                    && let Some(step) = self.undo_stack.pop_back()
                {
                    self.history_bytes = self.history_bytes.saturating_sub(step.approx_bytes);
                }
                Ok((edge, new))
            }
            Err(error) => {
                self.undo();
                Err(error)
            }
        }
    }
}
