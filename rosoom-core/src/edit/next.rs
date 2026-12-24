// SPDX-License-Identifier: MPL-2.0
//! The next shape of a flow: a copy beside a shape, with a connector to it.
use super::*;

/// Between a shape and the next one, on the page.
const GAP: f32 = 80.;
/// Between two shapes that come from the same one.
const BESIDE: f32 = 30.;
/// The least that is left around a new shape.
const ROOM: f32 = 20.;
/// The title of a frame or a lane.
const TITLE: f32 = 30.;
/// The size of a shape beside one that is not copied.
const PLAIN: (f32, f32) = (140., 80.);

/// What a step to one side of a shape comes to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    /// A copy goes here. The box is the one that is seen, also when the shape
    /// is turned.
    Copy(Box2),
    /// This shape is there already and has no connector to the first yet.
    Shape(u64),
    /// A copy would leave out what is in the shape: a lane, a table or a
    /// frame. A shape chosen from a list can go here.
    Choose(Box2),
}

fn apart(a: Box2, b: Box2, room: f32) -> bool {
    a.x >= b.x + b.w + room
        || b.x >= a.x + a.w + room
        || a.y >= b.y + b.h + room
        || b.y >= a.y + a.h + room
}

fn holds(a: Box2, b: Box2) -> bool {
    a.contains(b.x, b.y) && a.contains(b.x + b.w, b.y + b.h)
}

/// The room in a lane or a frame beside its title, which is above or at a side.
/// It has all of `from`, a shape that is there already.
fn untitled(holder: &DiagramNode, from: Box2) -> Box2 {
    let style = |key| style_value(&holder.source_style, key);
    let title = style("startSize").and_then(|v| v.parse().ok());
    let title = title
        .filter(|v: &f32| v.is_finite())
        .unwrap_or(TITLE)
        .max(TITLE);
    let b = holder.bounds;
    let mut free = b;
    if style("horizontal") != Some("0") {
        free.y = (b.y + title).min(from.y.max(b.y));
        free.h = b.y + b.h - free.y;
    } else if style("flipH") == Some("1") {
        let end = (b.x + b.w - title).max((from.x + from.w).min(b.x + b.w));
        free.w = end - b.x;
    } else {
        free.x = (b.x + title).min(from.x.max(b.x));
        free.w = b.x + b.w - free.x;
    }
    free
}

impl DiagramPage {
    /// Is the shape made to have others in it, or does it have some?
    fn holds_shapes(&self, node: &DiagramNode) -> bool {
        let first = node.source_style.split(';').next().unwrap_or_default();
        node.frame.is_some()
            || first == "swimlane"
            || self.table_part(node.id).is_some()
            || self.nodes.iter().any(|n| n.group_id == Some(node.id))
    }

    /// The next place on the side `(dx, dy)` of a shape. When it is taken by a
    /// shape that is connected already, the new one goes beside that: below
    /// it, or after it as the text runs. A row of a table has places at its
    /// two sides only, where another row can be, and a cell has none.
    pub fn next_to(&self, id: u64, (dx, dy): (f32, f32), rtl: bool) -> Option<Next> {
        let node = self.nodes.iter().find(|n| n.id == id && !n.group)?;
        let from = node.seen_bounds();
        let whole = !self.holds_shapes(node);
        let part = self.table_part(id).filter(|p| p.row.is_some());
        if part.is_some_and(|p| p.cell.is_some() || dy != 0.) {
            return None;
        }
        // Lines go from row to row.
        let rows: HashSet<u64> = if part.is_some() {
            let tables = self.selectable().into_iter();
            tables.flat_map(|t| self.linkable_rows(t)).collect()
        } else {
            HashSet::new()
        };
        let (w, h) = if whole { (from.w, from.h) } else { PLAIN };
        // What the shape is in. That is no neighbor of it.
        let mut around: Vec<u64> = Vec::new();
        let mut home = None;
        let mut parent = node.group_id;
        while let Some(id) = parent.filter(|id| !around.contains(id)) {
            around.push(id);
            let holder = self.nodes.iter().find(|n| n.id == id);
            // Nothing new goes in a table by itself.
            let place = holder.filter(|n| !n.group && part.is_none());
            home = home.or(place.map(|n| (n.id, untitled(n, from))));
            parent = holder.and_then(|n| n.group_id);
        }
        let hidden = self.hidden();
        let others: Vec<(&DiagramNode, Box2)> = self
            .nodes
            .iter()
            .filter(|n| n.id != id && !n.group && !hidden.contains(&n.id))
            .filter(|n| !around.contains(&n.id))
            .map(|n| (n, n.seen_bounds()))
            .filter(|(_, b)| !holds(*b, from))
            .collect();
        let (mid_x, mid_y) = from.center();
        // `far` places away on that side, and `across` places beside it.
        let step = |(dx, dy): (f32, f32), far: f32, across: f32| {
            let away =
                |room: f32, size: f32| room / 2. + GAP + size / 2. + (far - 1.) * (size + GAP);
            let x = mid_x + dx * away(from.w, w) + dy.abs() * across * (w + BESIDE);
            let y = mid_y + dy * away(from.h, h) + dx.abs() * across * (h + BESIDE);
            Box2::new(x - w / 2., y - h / 2., w, h)
        };
        let asked = step((dx, dy), 1., 0.);
        let mut open: HashSet<u64> = self.selectable().into_iter().collect();
        open.extend(&rows);
        let linked = |other: u64| {
            self.edges.iter().any(|e| {
                let ends = [e.from_node, e.to_node].map(|end| end.map(|(id, _)| id));
                ends == [Some(id), Some(other)] || ends == [Some(other), Some(id)]
            })
        };
        let center = asked.center();
        // Another lane is only meant when it is all there, not when the place
        // is somewhere in it.
        let over = |n: &DiagramNode, b: &Box2| {
            let (x, y) = b.center();
            asked.contains(x, y)
                || b.contains(center.0, center.1) && (rows.contains(&n.id) || !self.holds_shapes(n))
        };
        let there = others
            .iter()
            .filter(|(n, _)| n.kind != NodeKind::TextBox || rows.contains(&n.id))
            .filter(|(n, b)| n.frame.is_none() && over(n, b))
            .filter(|(n, _)| open.contains(&n.id))
            .filter(|(n, _)| rows.is_empty() || self.linkable_rows(n.id).is_empty())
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
        let row = |far: f32| {
            (0..=8).flat_map(move |n| [n as f32 * side, -n as f32 * side].map(|n| (far, n)))
        };
        let places = || {
            let elsewhere = [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)];
            let near = row(1.).map(|(far, n)| step((dx, dy), far, n));
            near.chain(elsewhere.map(|dir| step(dir, 1., 0.)))
                .chain(
                    (2..=8)
                        .flat_map(|far| row(far as f32))
                        .map(|(far, n)| step((dx, dy), far, n)),
                )
                .map(on_page)
        };
        // Beside a row is beside its table.
        let table = part.and_then(|p| self.nodes.iter().find(|n| n.id == p.table));
        let whole_from = table.map_or(from, |t| t.seen_bounds());
        let clear = |b: &Box2| {
            apart(*b, whole_from, ROOM) && others.iter().all(|(_, other)| apart(*b, *other, ROOM))
        };
        // The lanes beside this one need no room from what is in it.
        let lanes = home.map(|_| self.all_lanes()).unwrap_or_default();
        let in_lane = home.is_some_and(|(id, _)| lanes.contains(&id));
        let clear_inside = |b: &Box2| {
            let mut others = others
                .iter()
                .filter(|(n, _)| !in_lane || !lanes.contains(&n.id));
            apart(*b, whole_from, ROOM) && others.all(|(_, other)| apart(*b, *other, ROOM))
        };
        // What is in a lane or a frame goes on in it while there is room, and
        // not over its title.
        let at_home =
            home.and_then(|(_, home)| places().find(|b| holds(home, *b) && clear_inside(b)));
        // On a full page further that way, and over its border at last.
        let further = || {
            (1..=64)
                .map(|far| step((dx, dy), far as f32, 0.))
                .find(clear)
        };
        let place = at_home
            .or_else(|| places().find(clear))
            .or_else(further)
            .unwrap_or(asked);
        Some(if whole {
            Next::Copy(place)
        } else {
            Next::Choose(place)
        })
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
        let place = match next {
            Next::Shape(other) => {
                let edge = self.connect(page, layer, from, to(other), kind, "")?;
                return Ok((edge, other));
            }
            Next::Copy(place) => place,
            Next::Choose(_) => bail!("choose a shape first"),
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
        // Its names and values, and its link, are of the first shape. Words that
        // stay still show the values of the page and the file.
        let fills = words && copy.data.as_ref().is_some_and(|d| d.fills);
        copy.data = fills.then(|| {
            std::sync::Arc::new(CellData {
                fills,
                ..Default::default()
            })
        });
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
