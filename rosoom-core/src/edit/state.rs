// SPDX-License-Identifier: MPL-2.0
//! Locked, hidden and folded shapes and lines, as draw.io files have them.
use super::*;
use crate::shapes;

/// What draw.io's **Lock** writes. Any of the first three keeps a cell as it is.
const LOCKS: [&str; 7] = [
    "locked",
    "movable",
    "editable",
    "resizable",
    "rotatable",
    "deletable",
    "connectable",
];

/// What a file says about one shape or line besides its look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CellState {
    /// Locked itself. What is in it is locked with it.
    pub locked: bool,
    /// Hidden itself. What is in it is hidden with it.
    pub hidden: bool,
    /// It can be folded, and maybe is.
    pub fold: Option<Fold>,
}

/// The sign that a container is folded, on the screen only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoldSign {
    pub id: u64,
    /// Its place on the page.
    pub at: Box2,
    /// How far it is from the sides of its container, across and down.
    pub room: (f32, f32),
    /// It can be unfolded: it is not locked.
    pub opens: bool,
}

/// A container that is folded or has been before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fold {
    pub folded: bool,
    /// Its size when it is folded, or when it is open: the one it has not now.
    pub other: Option<(f32, f32)>,
}

impl CellState {
    /// Does the style keep people from changing the cell?
    pub(crate) fn locks(style: &str) -> bool {
        // Few files lock anything.
        ["locked=", "movable=", "editable="]
            .iter()
            .any(|k| style.contains(k))
            && (matches!(style_value(style, "locked"), Some("1" | "true"))
                || style_value(style, "movable") == Some("0")
                || style_value(style, "editable") == Some("0"))
    }

    pub(crate) fn folded(&self) -> bool {
        self.fold.is_some_and(|f| f.folded)
    }

    /// The part of the style that says so, for draw.io.
    pub(crate) fn style(&self) -> &'static str {
        if self.locked {
            "movable=0;resizable=0;rotatable=0;deletable=0;editable=0;connectable=0;locked=1;"
        } else {
            ""
        }
    }

    pub(crate) fn attributes(&self) -> &'static str {
        match (self.hidden, self.folded()) {
            (false, false) => "",
            (true, false) => r#" visible="0""#,
            (false, true) => r#" collapsed="1""#,
            (true, true) => r#" visible="0" collapsed="1""#,
        }
    }
}

/// The style without what locks a cell.
pub(crate) fn unlocked(style: &str) -> String {
    let lock = |part: &&str| {
        let key = part.split_once('=').map(|(k, _)| k);
        key.is_none_or(|k| !LOCKS.contains(&k))
    };
    style.split_inclusive(';').filter(lock).collect()
}

/// The shapes that are not seen, because they are hidden or in something that is
/// hidden or folded.
pub(crate) struct Hidden {
    nodes: HashSet<u64>,
    /// The folded shape that a line to a shape in it goes to.
    folded_in: HashMap<u64, u64>,
    /// Folded shapes themselves.
    folded: HashSet<u64>,
}

impl std::ops::Deref for Hidden {
    type Target = HashSet<u64>;
    fn deref(&self) -> &HashSet<u64> {
        &self.nodes
    }
}

impl Hidden {
    /// Is this shape not seen because the one around it is folded? Not for a
    /// cloud frame, a hidden layer, or a shape that is hidden itself.
    pub(crate) fn in_folded(&self, id: u64) -> bool {
        self.folded_in.contains_key(&id)
    }
}

/// Does an upright box meet a box that is turned around its middle?
fn meets_turned(a: Box2, b: Box2, deg: f32) -> bool {
    // Two boxes are apart if they are along the sides of one of them.
    let apart = |a: Box2, b: Box2| {
        let ((ax, ay), (bx, by)) = (a.center(), b.center());
        (ax - bx).abs() >= (a.w + b.w) / 2. || (ay - by).abs() >= (a.h + b.h) / 2.
    };
    let (x, y) = rotate_point(a.center(), b.center(), -deg);
    let turned = rotated_aabb(Box2::new(x - a.w / 2., y - a.h / 2., a.w, a.h), -deg);
    !apart(a, rotated_aabb(b, deg)) && !apart(turned, b)
}

impl DiagramNode {
    /// Is this place in the shape as it is turned?
    pub fn contains_point(&self, x: f32, y: f32) -> bool {
        let (x, y) = if self.rotation_deg.abs() > 0.01 && !self.is_official_logo() {
            rotate_point((x, y), self.bounds.center(), -self.rotation_deg)
        } else {
            (x, y)
        };
        self.bounds.contains(x, y)
    }
}

impl DiagramPage {
    /// Shapes in the visible hierarchy, computing folded and hidden descendants once.
    pub fn visible_nodes(&self) -> impl Iterator<Item = &DiagramNode> {
        let hidden = self.hidden();
        self.nodes
            .iter()
            .filter(move |node| !hidden.contains(&node.id))
    }

    pub(crate) fn hidden(&self) -> Hidden {
        // Every move asks for this, and on most pages nothing is hidden.
        let (mut nodes, mut folded, mut roots) = (HashSet::new(), HashSet::new(), Vec::new());
        for n in &self.nodes {
            let own = n.state.hidden || self.filtered(n.tags());
            if own || self.layers[n.layer].hidden {
                nodes.insert(n.id);
            }
            if n.state.folded() {
                folded.insert(n.id);
            }
            if own || n.state.folded() || n.frame == Some(true) {
                roots.push(n.id);
            }
        }
        nodes.extend(self.below(roots));
        if !self.hidden_tags.is_empty() {
            nodes.extend(
                self.edges
                    .iter()
                    .filter(|e| self.filtered(e.tags()))
                    .map(|e| e.id),
            );
        }
        let mut folded_in = HashMap::new();
        if !folded.is_empty() {
            let index: HashMap<_, _> = self.nodes.iter().map(|n| (n.id, n)).collect();
            for id in &nodes {
                let mut next = index.get(id);
                for _ in 0..=64 {
                    let Some(n) = next else { break };
                    if !nodes.contains(&n.id) {
                        if folded.contains(&n.id) {
                            folded_in.insert(*id, n.id);
                        }
                        break;
                    }
                    if n.state.hidden
                        || self.filtered(n.tags())
                        || n.frame == Some(true)
                        || self.layers[n.layer].hidden
                    {
                        break;
                    }
                    next = n.group_id.and_then(|id| index.get(&id));
                }
            }
        }
        Hidden {
            nodes,
            folded_in,
            folded,
        }
    }

    /// Whether `hidden` has this shape, without looking at all the others.
    pub fn is_hidden(&self, node: &DiagramNode) -> bool {
        if node.state.hidden || self.filtered(node.tags()) || self.layers[node.layer].hidden {
            return true;
        }
        let mut next = node.group_id;
        for _ in 0..=64 {
            let Some(around) = next.and_then(|id| self.nodes.iter().find(|n| n.id == id)) else {
                return false;
            };
            if around.state.hidden
                || self.filtered(around.tags())
                || around.state.folded()
                || around.frame == Some(true)
            {
                return true;
            }
            next = around.group_id;
        }
        false
    }

    /// Lock what is in a locked shape with it, and nothing else.
    pub(crate) fn relock(&mut self) {
        if !self.nodes.iter().any(|n| n.state.locked || n.locked)
            && !self.edges.iter().any(|e| e.state.locked || e.locked)
        {
            return;
        }
        let own: Vec<u64> = self
            .nodes
            .iter()
            .filter(|n| n.state.locked)
            .map(|n| n.id)
            .collect();
        let mut locked = self.below(own.clone());
        locked.extend(own);
        for n in &mut self.nodes {
            n.locked = locked.contains(&n.id);
        }
        for e in &mut self.edges {
            e.locked = e.state.locked || e.group_id.is_some_and(|id| locked.contains(&id));
        }
    }

    /// Is what is in this shape picked with it?
    pub(crate) fn is_whole(&self, holder: &DiagramNode) -> bool {
        holder.group || self.table_part(holder.id).is_some()
    }

    /// What to unlock for this shape or line: the outermost that is locked
    /// itself. None for one in a group or a table that is not locked.
    pub fn lock_of(&self, id: u64) -> Option<u64> {
        if let Some(e) = self.edges.iter().find(|e| e.id == id) {
            let around = e.group_id.and_then(|id| self.lock_of(id));
            return around.or(e.state.locked.then_some(id));
        }
        let mut found = None;
        let mut next = Some(id);
        for _ in 0..=64 {
            let Some(id) = next else { return found };
            let n = self.nodes.iter().find(|n| n.id == id)?;
            if !n.locked {
                return found.filter(|_| !self.is_whole(n));
            }
            if n.state.locked {
                found = Some(id);
            }
            next = n.group_id;
        }
        found
    }

    /// The first thing around this shape or line that is not locked: a click on
    /// a locked shape in such a group or table means that.
    pub fn open_around(&self, id: u64) -> Option<u64> {
        let edge = self.edges.iter().find(|e| e.id == id);
        let node = |id: u64| self.nodes.iter().find(|n| n.id == id);
        let mut next = match edge {
            Some(e) => e.group_id,
            None => node(id)?.group_id,
        };
        for _ in 0..=64 {
            let n = node(next?)?;
            if !n.locked {
                return Some(n.id);
            }
            next = n.group_id;
        }
        None
    }

    /// The topmost shape that is seen at this place, locked or not.
    pub(crate) fn seen_at(&self, x: f32, y: f32) -> Option<&DiagramNode> {
        self.topmost(x, y, |_| true)
    }

    /// The topmost shape with a look of its own at this place, locked or not:
    /// also one in a group, a cell or a lane.
    pub fn shape_at(&self, x: f32, y: f32) -> Option<u64> {
        self.topmost(x, y, |n| !n.group).map(|n| n.id)
    }

    fn topmost(
        &self,
        x: f32,
        y: f32,
        counts: impl Fn(&DiagramNode) -> bool,
    ) -> Option<&DiagramNode> {
        let hidden = self.hidden();
        let mut hits = self.nodes.iter().rev().filter(|n| {
            if hidden.contains(&n.id) || !self.layers[n.layer].editable() || !counts(n) {
                return false;
            }
            n.contains_point(x, y)
        });
        if self.layers.len() == 1 {
            hits.next()
        } else {
            hits.min_by_key(|n| std::cmp::Reverse(n.layer))
        }
    }

    /// Connectors below this layer are covered by a shape at the pointer.
    pub fn line_floor(&self, x: f32, y: f32) -> usize {
        if self.layers.len() == 1 {
            0
        } else {
            self.seen_at(x, y).map_or(0, |n| n.layer)
        }
    }

    /// The locked shape at this place, if it is the topmost there.
    pub fn locked_at(&self, x: f32, y: f32) -> Option<u64> {
        self.lock_of(self.seen_at(x, y)?.id)
    }

    /// The shapes and lines that are locked themselves and seen.
    pub fn locked_cells(&self) -> Vec<u64> {
        let hidden = self.hidden();
        let open = |layer: usize| self.layers[layer].editable();
        let shapes = self
            .nodes
            .iter()
            .filter(|n| n.state.locked && open(n.layer) && !hidden.contains(&n.id))
            .map(|n| n.id);
        let lines = self
            .edges
            .iter()
            .filter(|e| e.state.locked && open(e.layer) && !e.hidden(&hidden))
            .map(|e| e.id);
        shapes.chain(lines).collect()
    }

    /// Is anything locked that can be unlocked?
    pub fn has_locked(&self) -> bool {
        (self.nodes.iter().any(|n| n.state.locked) || self.edges.iter().any(|e| e.state.locked))
            && !self.locked_cells().is_empty()
    }

    /// The lines that are seen and can be changed.
    pub fn open_lines(&self) -> Vec<u64> {
        let hidden = self.hidden();
        self.edges
            .iter()
            .filter(|e| !e.locked && self.layers[e.layer].editable() && !e.hidden(&hidden))
            .map(|e| e.id)
            .collect()
    }

    /// Keep only the shapes that are seen and can be changed.
    pub fn retain_open(&self, ids: &mut Vec<u64>) {
        if ids.is_empty() {
            return;
        }
        let hidden = self.hidden();
        let open: HashSet<u64> = self
            .nodes
            .iter()
            .filter(|n| !n.locked && self.layers[n.layer].editable() && !hidden.contains(&n.id))
            .map(|n| n.id)
            .collect();
        ids.retain(|id| open.contains(id));
    }

    /// How many shapes and lines are hidden on their own, not with their layer,
    /// and can be shown.
    pub fn hidden_cells(&self) -> usize {
        self.nodes.iter().filter(|n| self.can_show(n)).count()
            + self.edges.iter().filter(|e| self.can_show_line(e)).count()
    }

    fn can_show_line(&self, e: &DiagramEdge) -> bool {
        e.state.hidden && !self.layers[e.layer].locked
    }

    /// A lane in something folded, or on a hidden layer, waits until that is seen:
    /// only then its pool can make room. One in a locked pool waits until that is
    /// unlocked.
    fn can_show(&self, n: &DiagramNode) -> bool {
        if !n.state.hidden || self.layers[n.layer].locked {
            return false;
        }
        if n.source_style.lanes() == lane::Lanes::None {
            return true;
        }
        if self.layers[n.layer].hidden {
            return false;
        }
        let mut next = n.group_id;
        for _ in 0..=64 {
            let Some(around) = next.and_then(|id| self.nodes.iter().find(|n| n.id == id)) else {
                break;
            };
            if around.locked || around.state.folded() || around.frame == Some(true) {
                return false;
            }
            next = around.group_id;
        }
        true
    }

    /// The signs at the folded containers that are seen.
    pub fn fold_signs(&self) -> Vec<FoldSign> {
        let folded = |n: &&DiagramNode| n.state.folded() || n.frame == Some(true);
        let count = self.nodes.iter().filter(folded).count();
        if count == 0 {
            return Vec::new();
        }
        let hidden = self.hidden();
        let seen = |n: &DiagramNode| !hidden.contains(&n.id) && !self.layers[n.layer].hidden;
        // A shape in front of the sign covers it, as it does the title.
        let covers = |n: &DiagramNode, at: Box2| {
            let filled = n.fill.is_some_and(|c| c[3] > 0);
            (filled || n.picture.is_some() || n.cloud_style.is_some())
                && seen(n)
                && meets_turned(at, n.bounds, n.rotation_deg)
        };
        // Index only when enough signs share the cost of the grid.
        let boxes: Vec<_> = if count > 8 {
            self.nodes
                .iter()
                .map(|n| rotated_aabb(n.bounds, n.rotation_deg))
                .collect()
        } else {
            Vec::new()
        };
        let index = (!boxes.is_empty()).then(|| crate::arrow::SpatialIndex::new(&boxes, &[]));
        let mut signs = Vec::with_capacity(count);
        for (i, n) in self.nodes.iter().enumerate() {
            if !folded(&n) || !seen(n) {
                continue;
            }
            let at = n.fold_sign();
            if index.as_ref().map_or_else(
                || self.nodes[i + 1..].iter().any(|n| covers(n, at)),
                |grid| grid.covered(at, i, |j| covers(&self.nodes[j], at)),
            ) {
                continue;
            }
            let b = rotated_aabb(n.bounds, n.rotation_deg);
            signs.push(FoldSign {
                id: n.id,
                at,
                room: (
                    (at.x - b.x).min(b.x + b.w - at.x - at.w).max(0.),
                    (at.y - b.y).min(b.y + b.h - at.y - at.h).max(0.),
                ),
                opens: !n.locked && self.layers[n.layer].editable(),
            });
        }
        signs
    }

    /// Follow hidden sibling vertices only. A separately folded child keeps
    /// its own branch closed, just as it does in a native map.
    fn open_branch(&self, root: &DiagramNode) -> Option<Self> {
        let siblings: HashMap<_, _> = self
            .nodes
            .iter()
            .filter(|n| n.layer == root.layer && n.group_id == root.group_id && n.state.hidden)
            .map(|n| (n.id, n))
            .collect();
        let mut children = HashMap::<_, Vec<_>>::new();
        for e in &self.edges {
            if let (Some((from, _)), Some((to, _))) = (e.from_node, e.to_node)
                && let Some(child) = siblings.get(&to)
            {
                children.entry(from).or_default().push((*child, e.id));
            }
        }
        let mut pending = vec![root.id];
        let mut show = HashSet::new();
        let mut links = HashSet::new();
        while let Some(id) = pending.pop() {
            if let Some(branch) = children.get(&id) {
                for (child, edge) in branch {
                    links.insert(*edge);
                    if show.insert(child.id) && !child.state.folded() {
                        pending.push(child.id);
                    }
                }
            }
        }
        if show.is_empty() {
            return None;
        }
        let mut page = self.clone();
        for n in &mut page.nodes {
            if n.id == root.id {
                n.state.fold = None;
            }
            if show.contains(&n.id) {
                n.state.hidden = false;
            }
        }
        for e in &mut page.edges {
            if links.contains(&e.id) {
                e.state.hidden = false;
            }
        }
        Some(page)
    }

    /// Is this shape folded? None if it can't be.
    pub fn folding(&self, id: u64) -> Option<bool> {
        let n = self.nodes.iter().find(|n| n.id == id && !n.locked)?;
        if n.frame.is_some() {
            return n.frame;
        }
        if n.state.folded() {
            return Some(true);
        }
        // As in draw.io, also when nothing is in it. Tables keep their rows, and a
        // size to fold to is no sign: draw.io writes one in many table cells.
        let style = |key| style_value(&n.source_style, key);
        let contains = match shapes::key(&n.source_style) {
            "swimlane" => style("container") != Some("0"),
            "table" => false,
            _ => style("container") == Some("1") && !n.group,
        };
        (contains && style("collapsible") != Some("0") && style("resizable") != Some("0"))
            .then_some(false)
    }
}

impl DiagramSession {
    /// Lock or unlock shapes and lines. What is in a shape goes with it.
    pub fn lock(&mut self, page: usize, nodes: &[u64], edges: &[u64], lock: bool) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
        let nodes: HashSet<_> = nodes.iter().copied().collect();
        let edges: HashSet<_> = edges.iter().copied().collect();
        let there =
            |layer: usize, state: &CellState| p.layers[layer].editable() && state.locked != lock;
        ensure!(
            p.nodes
                .iter()
                .any(|n| nodes.contains(&n.id) && there(n.layer, &n.state))
                || p.edges
                    .iter()
                    .any(|e| edges.contains(&e.id) && there(e.layer, &e.state)),
            "nothing to lock or unlock"
        );
        self.checkpoint();
        let p = &mut self.pages[page];
        let layers = &p.layers;
        for n in p.nodes.iter_mut().filter(|n| nodes.contains(&n.id)) {
            if layers[n.layer].editable() {
                n.state.locked = lock;
            }
        }
        for e in p.edges.iter_mut().filter(|e| edges.contains(&e.id)) {
            if layers[e.layer].editable() {
                e.state.locked = lock;
            }
        }
        p.relock();
        Ok(())
    }

    /// Hide shapes and lines, with what is in them.
    pub fn hide(&mut self, page: usize, nodes: &[u64], edges: &[u64]) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
        let nodes: HashSet<_> = nodes.iter().copied().collect();
        let edges: HashSet<_> = edges.iter().copied().collect();
        let free = |locked: bool, layer: usize| !locked && p.layers[layer].editable();
        ensure!(
            nodes.len() + edges.len() > 0
                && p.nodes
                    .iter()
                    .filter(|n| nodes.contains(&n.id))
                    .all(|n| free(n.locked, n.layer))
                && p.edges
                    .iter()
                    .filter(|e| edges.contains(&e.id))
                    .all(|e| free(e.locked, e.layer)),
            "nothing to hide"
        );
        let all = p.all_lanes();
        let lanes: Vec<u64> = nodes
            .iter()
            .copied()
            .filter(|id| all.contains(id))
            .collect();
        let closed = if lanes.is_empty() {
            None
        } else {
            Some(p.lanes_hidden(&lanes)?)
        };
        self.checkpoint();
        let p = &mut self.pages[page];
        if let Some(closed) = closed {
            *p = closed;
        }
        for n in p.nodes.iter_mut().filter(|n| nodes.contains(&n.id)) {
            n.state.hidden = true;
        }
        for e in p.edges.iter_mut().filter(|e| edges.contains(&e.id)) {
            e.state.hidden = true;
        }
        Ok(())
    }

    /// Show every shape and line of a page that was hidden on its own. Pools make
    /// room for their lanes. What is on a locked layer stays as it is.
    pub fn show_hidden(&mut self, page: usize) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
        ensure!(p.hidden_cells() > 0, "nothing is hidden");
        let all = p.all_lanes();
        let ids = p.nodes.iter().filter(|n| p.can_show(n)).map(|n| n.id);
        let (lanes, shapes): (Vec<u64>, Vec<u64>) = ids.partition(|id| all.contains(id));
        let shapes: HashSet<_> = shapes.into_iter().collect();
        let mut shown = p.clone();
        for n in shown.nodes.iter_mut().filter(|n| shapes.contains(&n.id)) {
            n.state.hidden = false;
        }
        for (e, old) in shown.edges.iter_mut().zip(&p.edges) {
            e.state.hidden &= !p.can_show_line(old);
        }
        if !lanes.is_empty() {
            shown = shown.lanes_shown(&lanes)?;
        }
        self.checkpoint();
        self.pages[page] = shown;
        Ok(())
    }

    /// Fold a container to its title, or open it again. It gets the size it had
    /// that way before, and its corner stays.
    pub fn fold(&mut self, page: usize, id: u64, fold: bool) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
        ensure!(p.folding(id) == Some(!fold), "cannot fold or unfold this");
        let at = p.nodes.iter().position(|n| n.id == id).context("shape")?;
        let n = &p.nodes[at];
        ensure!(p.layers[n.layer].editable(), "node is locked");
        if n.frame.is_some() {
            return self.fold_frame(page, id, fold);
        }
        // The plus sign on a mind map opens the same branch as Space.
        if !fold
            && let Some((_, port)) = p
                .edges
                .iter()
                .filter(|e| e.state.hidden)
                .filter_map(|e| e.from_node)
                .find(|(source, _)| *source == id)
            && self.idea_info(page, id).is_ok()
        {
            self.mind(page, id, Mind::FoldBranch, port == Port::West)?;
            return Ok(());
        }
        // Imported maps may hide just the vertices, leaving their edges visible.
        if !fold
            && n.state.fold.is_some_and(|f| f.other.is_none())
            && let Some(opened) = p.open_branch(n)
        {
            self.checkpoint();
            self.pages[page] = opened;
            return Ok(());
        }
        let old = n.bounds;
        let (w, h) = match n.state.fold.and_then(|f| f.other) {
            Some(size) => size,
            None if fold => p.title_size(n),
            // The file does not say how big it was.
            None => p.opened_size(id),
        };
        let mut b = Box2::new(old.x, old.y, w, h);
        if n.rotation_deg != 0. {
            let corner = |r: Box2| rotate_point((r.x, r.y), r.center(), n.rotation_deg);
            let (x, y) = corner(old);
            let (u, v) = corner(b);
            b.x += x - u;
            b.y += y - v;
        }
        validate_box(b)?;
        let mut updated = p.clone();
        if fold {
            updated.adopt(id);
        }
        let nodes = &updated.nodes;
        let at = nodes.iter().position(|n| n.id == id).context("shape")?;
        // While a lane is folded, the lanes in it keep their sizes.
        let state = Some(Fold {
            folded: true,
            other: Some((old.w, old.h)),
        });
        updated.nodes[at].state.fold = state;
        if let Some(next) = updated.lane_folded(id, b)? {
            updated = next;
        } else {
            updated.nodes[at].sized(b);
        }
        // Laying out the lanes keeps the order of the shapes.
        updated.nodes[at].state.fold = state.map(|f| Fold { folded: fold, ..f });
        updated.settle(&[id]);
        if !fold {
            updated.restore_routes(p);
        }
        self.checkpoint();
        self.pages[page] = updated;
        Ok(())
    }
}

impl DiagramPage {
    /// The lines to shapes in folded ones, as they are seen. Rosoom's own route
    /// goes to the folded shape. The line itself keeps the bends for when it is
    /// open again.
    pub(crate) fn folded_lines(
        &self,
        hidden: &Hidden,
        only: Option<&HashSet<u64>>,
    ) -> HashMap<u64, DiagramEdge> {
        if hidden.folded_in.is_empty() {
            return HashMap::new();
        }
        let mut lines: HashMap<u64, DiagramEdge> = self
            .edges
            .iter()
            .filter(|e| only.is_none_or(|ids| ids.contains(&e.id)))
            .filter(|e| !e.hidden(hidden) && !self.layers[e.layer].hidden)
            .filter_map(|e| Some((e.id, e.to_folded(hidden)?)))
            .collect();
        if lines.values().any(|e| e.auto_route) {
            let still = HashMap::new();
            let scene = super::route::Scene::unlabelled(self, &still);
            super::route::begin_routes(only.is_none());
            for own in &self.edges {
                if let Some(e) = lines.get_mut(&own.id) {
                    scene.route_to_folded(e, own.folded_ends(hidden));
                }
            }
        }
        lines
    }

    /// One line as it is seen, if it goes to a folded shape.
    pub(crate) fn folded_line(&self, hidden: &Hidden, own: &DiagramEdge) -> Option<DiagramEdge> {
        let mut e = own.to_folded(hidden)?;
        let still = HashMap::new();
        super::route::begin_routes(false);
        super::route::Scene::unlabelled(self, &still)
            .route_to_folded(&mut e, own.folded_ends(hidden));
        Some(e)
    }

    /// Does this line go to a folded shape, because its own one is in it?
    pub(crate) fn goes_to_folded(&self, e: &DiagramEdge) -> bool {
        self.nodes.iter().any(|n| n.state.folded()) && e.to_folded(&self.hidden()).is_some()
    }

    /// Room for all that is in a folded shape.
    pub(super) fn opened_size(&self, id: u64) -> (f32, f32) {
        let Some(n) = self.nodes.iter().find(|n| n.id == id) else {
            return (0., 0.);
        };
        let b = n.bounds;
        let inside = self.nodes.iter();
        let inside = inside.filter(|c| c.group_id == Some(id) && !c.state.hidden);
        // Lanes fill their pool.
        let room = if self.pool_lanes(id).is_empty() {
            10.
        } else {
            0.
        };
        inside.fold((b.w, b.h), |(w, h), c| {
            let c = c.seen_bounds();
            (w.max(c.x + c.w - b.x + room), h.max(c.y + c.h - b.y + room))
        })
    }

    /// The size of a container that was never folded, once it is: its title.
    fn title_size(&self, n: &DiagramNode) -> (f32, f32) {
        let title = style_value(&n.source_style, "startSize")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| *v >= 1.)
            .unwrap_or(23.);
        let b = n.bounds;
        let upright = style_value(&n.source_style, "horizontal") == Some("0");
        match self.pool_part(n.id).filter(|p| p.lane.is_some()) {
            // The title goes along the side that gets short, and needs some of it.
            Some(p) if p.down == upright => {
                let letters = n.label.lines().map(|l| l.chars().count()).max();
                let long = letters.unwrap_or(0) as f32 * n.font_size * 0.6 + 12.;
                let long = long.max(60.);
                if p.down {
                    (b.w, b.h.min(long))
                } else {
                    (b.w.min(long), b.h)
                }
            }
            _ if upright => (title.min(b.w), b.h),
            _ => (b.w, title.min(b.h)),
        }
    }
}

impl DiagramNode {
    /// Where the sign that it is folded goes: a few pixels from the name, where
    /// there is room for it.
    fn fold_sign(&self) -> Box2 {
        const GAP: f32 = 4.;
        let b = self.bounds;
        let size = 14f32.min(b.w.min(b.h) - 4.).max(4.);
        let titled = self.source_style.titled();
        let title = self
            .source_style
            .at(self.kind, self.radius, b)
            .ok()
            .filter(|_| titled)
            .map_or(b, |g| g.text_rect);
        let upright = titled && style_value(&self.source_style, "horizontal") == Some("0");
        let rtl = label_rtl(self.rtl, &self.label);
        let name = super::route::name_in(self, title);
        let (x, y) = name.center();
        let (x, y) = (x - size / 2., y - size / 2.);
        let left = (name.x - GAP - size, y);
        let right = (name.x + name.w + GAP, y);
        let places = if self.frame.is_some() {
            // Its name and its picture are at the other corner.
            vec![(b.x + b.w - 2. * GAP - size, b.y + 2. * GAP)]
        } else if upright {
            vec![
                (x, name.y - GAP - size),
                (x, name.y + name.h + GAP),
                (title.x + title.w + GAP, y),
                (title.x - GAP - size, y),
            ]
        } else {
            let below = (x, title.y + title.h + GAP);
            if rtl {
                vec![right, left, below]
            } else {
                vec![left, right, below]
            }
        };
        let fits = |(x, y): &(f32, f32)| {
            *x >= b.x + 2.
                && *y >= b.y + 2.
                && x + size <= b.x + b.w - 2.
                && y + size <= b.y + b.h - 2.
        };
        // The name fills it: over the end of the name, never over what is beside
        // the container.
        let over = if upright {
            // The name runs up, so a name from right to left ends below.
            let end = if rtl { b.y + b.h - 2. - size } else { b.y + 2. };
            (x.min(b.x + b.w - 2. - size).max(b.x + 2.), end)
        } else {
            let end = if rtl { b.x + 2. } else { b.x + b.w - 2. - size };
            (end, b.center().1 - size / 2.)
        };
        let (x, y) = places.into_iter().find(fits).unwrap_or(over);
        let at = (x + size / 2., y + size / 2.);
        let (x, y) = if self.rotation_deg == 0. {
            at
        } else {
            rotate_point(at, b.center(), self.rotation_deg)
        };
        Box2::new(x - size / 2., y - size / 2., size, size)
    }
}

impl DiagramEdge {
    /// Is the line hidden, or in something hidden or folded, or does it end at a
    /// shape that is not seen?
    pub(crate) fn hidden(&self, hidden: &Hidden) -> bool {
        if self.state.hidden
            || hidden.contains(&self.id)
            || self
                .group_id
                .is_some_and(|id| hidden.folded.contains(&id) || hidden.contains(&id))
        {
            return true;
        }
        let ends = [self.from_node, self.to_node].map(|t| t.map(|(id, _)| id));
        if ends
            .iter()
            .flatten()
            .any(|id| hidden.contains(id) && !hidden.folded_in.contains_key(id))
        {
            return true;
        }
        // Both ends in the same folded shape, or one in it and one at it.
        let seen = ends.map(|id| id.map(|id| *hidden.folded_in.get(&id).unwrap_or(&id)));
        seen[0].is_some()
            && seen[0] == seen[1]
            && ends
                .iter()
                .flatten()
                .any(|id| hidden.folded_in.contains_key(id))
    }

    /// Which of the two ends are at a folded shape, instead of one in it.
    fn folded_ends(&self, hidden: &Hidden) -> [bool; 2] {
        [self.from_node, self.to_node]
            .map(|end| end.is_some_and(|(id, _)| hidden.folded_in.contains_key(&id)))
    }

    /// The line as it is seen: one to a shape in a folded one goes to that one,
    /// to the same point of its border, as in draw.io.
    pub(crate) fn to_folded(&self, hidden: &Hidden) -> Option<Self> {
        let shown = |end: Option<(u64, Port)>| {
            end.and_then(|(id, port)| Some((*hidden.folded_in.get(&id)?, port)))
        };
        let (from, to) = (shown(self.from_node), shown(self.to_node));
        if from.is_none() && to.is_none() {
            return None;
        }
        let mut e = self.clone();
        e.from_node = from.or(e.from_node);
        e.to_node = to.or(e.to_node);
        Some(e)
    }
}
