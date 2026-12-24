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

impl DiagramPage {
    pub(crate) fn hidden(&self) -> Hidden {
        let ids = |f: &dyn Fn(&DiagramNode) -> bool| -> Vec<u64> {
            self.nodes.iter().filter(|n| f(n)).map(|n| n.id).collect()
        };
        let own = ids(&|n| n.state.hidden);
        let folded: HashSet<u64> = ids(&|n| n.state.folded()).into_iter().collect();
        let mut roots = ids(&|n| n.frame == Some(true));
        roots.extend(&own);
        roots.extend(&folded);
        let mut nodes = self.below(roots);
        nodes.extend(own);
        nodes.extend(ids(&|n| self.layers[n.layer].hidden));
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
                    if n.state.hidden || n.frame == Some(true) || self.layers[n.layer].hidden {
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

    /// The topmost shape that is seen at this place, locked or not.
    pub(crate) fn seen_at(&self, x: f32, y: f32) -> Option<&DiagramNode> {
        let hidden = self.hidden();
        self.nodes.iter().rev().find(|n| {
            if hidden.contains(&n.id) || !self.layers[n.layer].editable() {
                return false;
            }
            let (lx, ly) = if n.rotation_deg.abs() > 0.01 {
                rotate_point((x, y), n.bounds.center(), -n.rotation_deg)
            } else {
                (x, y)
            };
            n.bounds.contains(lx, ly)
        })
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

    /// How many shapes and lines are hidden on their own, not with their layer.
    pub fn hidden_cells(&self) -> usize {
        self.nodes.iter().filter(|n| n.state.hidden).count()
            + self.edges.iter().filter(|e| e.state.hidden).count()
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
        // As in draw.io, also when nothing is in it. Tables keep their rows.
        let style = |key| style_value(&n.source_style, key);
        let contains = match shapes::key(&n.source_style) {
            "swimlane" => style("container") != Some("0"),
            "table" => false,
            _ => style("container") == Some("1") && !n.group,
        };
        ((n.state.fold.is_some() || contains)
            && style("collapsible") != Some("0")
            && style("resizable") != Some("0"))
        .then_some(false)
    }
}

impl DiagramSession {
    /// Lock or unlock shapes and lines. What is in a shape goes with it.
    pub fn lock(&mut self, page: usize, nodes: &[u64], edges: &[u64], lock: bool) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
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
        self.checkpoint();
        let p = &mut self.pages[page];
        for n in p.nodes.iter_mut().filter(|n| nodes.contains(&n.id)) {
            n.state.hidden = true;
        }
        for e in p.edges.iter_mut().filter(|e| edges.contains(&e.id)) {
            e.state.hidden = true;
        }
        Ok(())
    }

    /// Show every shape and line of a page that was hidden on its own.
    pub fn show_hidden(&mut self, page: usize) -> Result<()> {
        ensure!(
            self.pages.get(page).context("page")?.hidden_cells() > 0,
            "nothing is hidden"
        );
        self.checkpoint();
        let p = &mut self.pages[page];
        for n in &mut p.nodes {
            n.state.hidden = false;
        }
        for e in &mut p.edges {
            e.state.hidden = false;
        }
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
        let old = n.bounds;
        let (w, h) = match n.state.fold.and_then(|f| f.other) {
            Some(size) => size,
            None if fold => p.title_size(n),
            // The file does not say how big it was.
            None => p.opened_size(id),
        };
        let b = Box2::new(old.x, old.y, w, h);
        validate_box(b)?;
        let mut updated = p.clone();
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
        updated.nodes[at].state.fold = state.map(|f| Fold { folded: fold, ..f });
        updated.settle(&[id]);
        self.checkpoint();
        self.pages[page] = updated;
        Ok(())
    }
}

impl DiagramPage {
    /// Room for all that is in a folded shape.
    fn opened_size(&self, id: u64) -> (f32, f32) {
        let Some(n) = self.nodes.iter().find(|n| n.id == id) else {
            return (0., 0.);
        };
        let b = n.bounds;
        let inside = self.nodes.iter().filter(|c| c.group_id == Some(id));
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
                if p.down {
                    (b.w, b.h.min(60.))
                } else {
                    (b.w.min(60.), b.h)
                }
            }
            _ if upright => (title.min(b.w), b.h),
            _ => (b.w, title.min(b.h)),
        }
    }
}

impl DiagramEdge {
    /// Is the line hidden, or in something hidden or folded, or does it end at a
    /// shape that is not seen?
    pub(crate) fn hidden(&self, hidden: &Hidden) -> bool {
        if self.state.hidden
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
