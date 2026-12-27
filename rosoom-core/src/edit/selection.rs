// SPDX-License-Identifier: MPL-2.0
use super::*;

impl DiagramEdge {
    // A new parent means a new local coordinate space. Keep world coordinates
    // and let the writer derive offsets from the new frame or group.
    fn reparent_selection(&mut self, parent: Option<u64>) {
        if self.group_id != parent {
            self.local_from = None;
            self.local_to = None;
            self.local_waypoints = None;
            self.group_id = parent;
        }
    }

    /// Whether it joins at least one shape, and no other ones than these.
    pub(super) fn joins_only(&self, these: impl Fn(u64) -> bool) -> bool {
        let mut ends = [self.from_node, self.to_node]
            .into_iter()
            .flatten()
            .peekable();
        ends.peek().is_some() && ends.all(|(id, _)| these(id))
    }

    /// When its shapes went to another lane or frame, a line that was in the old
    /// one goes to the nearest that both are in. A line on the page stays there.
    pub(super) fn follow(&mut self, moved: &HashMap<u64, (f32, f32)>, holders: &Holders) {
        let (Some(_), Some((from, _)), Some((to, _))) =
            (self.group_id, self.from_node, self.to_node)
        else {
            return;
        };
        if !moved.contains_key(&from) && !moved.contains_key(&to) {
            return;
        }
        let above = |id: u64| {
            let up = |id: &u64| holders.get(id).and_then(|(parent, _)| *parent);
            std::iter::successors(up(&id), up).take(64)
        };
        let shared = above(from)
            .find(|id| above(to).any(|other| other == *id))
            .filter(|id| {
                holders
                    .get(id)
                    .is_some_and(|(_, layer)| *layer == self.layer)
            });
        self.reparent_selection(shared);
    }
}

/// What each shape is in, and its layer.
pub(super) type Holders = HashMap<u64, (Option<u64>, usize)>;

impl DiagramPage {
    pub(super) fn holders(&self) -> Holders {
        let of = |n: &DiagramNode| (n.id, (n.group_id, n.layer));
        self.nodes.iter().map(of).collect()
    }

    /// What can be selected at once. The rows and cells of a table go with it,
    /// and so do the lanes of a pool.
    pub fn selectable(&self) -> Vec<u64> {
        let hidden = self.hidden();
        let mut inside = self.table_insides();
        inside.extend(self.all_lanes());
        let groups: HashSet<_> = self
            .nodes
            .iter()
            .filter(|n| n.group)
            .map(|n| n.id)
            .collect();
        self.nodes
            .iter()
            .filter(|n| {
                !n.locked
                    && self.layers[n.layer].editable()
                    && !hidden.contains(&n.id)
                    && !inside.contains(&n.id)
                    && !n.group_id.is_some_and(|p| groups.contains(&p))
            })
            .map(|n| n.id)
            .collect()
    }

    /// Shapes with the same geometry as the active shape, regardless of paint or text.
    pub fn same_kind(&self, id: u64) -> Vec<u64> {
        let Some(seed) = self.nodes.iter().find(|n| n.id == id) else {
            return Vec::new();
        };
        let open: HashSet<_> = self.selectable().into_iter().collect();
        self.nodes
            .iter()
            .filter(|n| {
                open.contains(&n.id)
                    && n.kind == seed.kind
                    && n.group == seed.group
                    && n.frame.is_some() == seed.frame.is_some()
                    && n.cloud_style.as_deref() == seed.cloud_style.as_deref()
                    && n.art.is_some() == seed.art.is_some()
            })
            .map(|n| n.id)
            .collect()
    }

    /// Follow editable connectors in either direction. Return both lists in page order.
    pub fn connected(&self, shapes: &[u64], lines: &[u64]) -> (Vec<u64>, Vec<u64>) {
        let mut nodes = self.selectable();
        let mut edges = self.open_lines();
        let open: HashSet<_> = nodes.iter().copied().collect();
        let visible: HashSet<_> = edges.iter().copied().collect();
        // A connector can land on a member of a group, table or pool.
        // Walk up to the selectable unit without scanning the page at each end.
        let parents: HashMap<_, _> = self
            .nodes
            .iter()
            .filter(|n| !n.locked && self.layers[n.layer].editable())
            .filter_map(|n| Some((n.id, n.group_id?)))
            .collect();
        let owner = |mut id| {
            for _ in 0..=64 {
                if open.contains(&id) {
                    return Some(Cell::Shape(id));
                }
                id = *parents.get(&id)?;
            }
            None
        };
        let mut links = HashMap::<Cell, Vec<Cell>>::new();
        for e in self.edges.iter().filter(|e| visible.contains(&e.id)) {
            let line = Cell::Line(e.id);
            for (id, _) in [e.from_node, e.to_node].into_iter().flatten() {
                if let Some(shape) = owner(id) {
                    links.entry(shape).or_default().push(line);
                    links.entry(line).or_default().push(shape);
                }
            }
        }
        let mut pending: Vec<_> = shapes
            .iter()
            .copied()
            .filter_map(owner)
            .chain(lines.iter().copied().map(Cell::Line))
            .collect();
        let mut seen = HashSet::new();
        while let Some(cell) = pending.pop() {
            if seen.insert(cell)
                && let Some(adjacent) = links.get(&cell)
            {
                pending.extend_from_slice(adjacent);
            }
        }
        nodes.retain(|id| seen.contains(&Cell::Shape(*id)));
        edges.retain(|id| seen.contains(&Cell::Line(*id)));
        (nodes, edges)
    }

    pub fn group_root(&self, mut id: u64) -> u64 {
        for _ in 0..64 {
            let Some(parent) = self
                .nodes
                .iter()
                .find(|n| n.id == id)
                .and_then(|n| n.group_id)
            else {
                break;
            };
            if !self.nodes.iter().any(|n| n.id == parent && n.group) {
                break;
            }
            id = parent;
        }
        id
    }

    pub fn selection_bounds(&self, ids: &[u64]) -> Option<Box2> {
        self.bounds_for(ids, |n| n.bounds)
    }
    pub fn visible_selection_bounds(&self, ids: &[u64]) -> Option<Box2> {
        self.bounds_for(ids, DiagramNode::seen_bounds)
    }
    fn bounds_for(&self, ids: &[u64], bounds: impl Fn(&DiagramNode) -> Box2) -> Option<Box2> {
        let ids: HashSet<_> = ids.iter().copied().collect();
        self.nodes
            .iter()
            .filter(|n| ids.contains(&n.id))
            .map(bounds)
            .reduce(|a, b| {
                let x = a.x.min(b.x);
                let y = a.y.min(b.y);
                Box2::new(
                    x,
                    y,
                    (a.x + a.w).max(b.x + b.w) - x,
                    (a.y + a.h).max(b.y + b.h) - y,
                )
            })
    }

    /// A page of its own with these shapes, these connectors, and the connectors
    /// between the shapes.
    pub fn fragment(&self, ids: &[u64], edges: impl IntoIterator<Item = u64>) -> Result<Self> {
        let edges: HashSet<u64> = edges.into_iter().collect();
        let mut keep = self.below(ids.to_vec());
        keep.extend(ids);
        let mut p = self.clone();
        // Standalone fragments have no original XML overlay to restore pictures or HTML.
        p.origin = Default::default();
        p.paper = Default::default();
        p.data = None;
        p.nodes.retain(|n| keep.contains(&n.id));
        ensure!(
            p.nodes.len() == keep.len()
                && p.nodes
                    .iter()
                    .all(|n| !(n.locked && ids.contains(&n.id)) && self.layers[n.layer].editable()),
            "locked selection"
        );
        for n in &mut p.nodes {
            if n.group_id.is_some_and(|id| !keep.contains(&id)) {
                n.group_id = None;
                n.local_position = None;
            }
        }
        p.edges.retain(|e| {
            self.layers[e.layer].editable()
                && (edges.contains(&e.id)
                    || (e.from_node.is_some_and(|(id, _)| keep.contains(&id))
                        && e.to_node.is_some_and(|(id, _)| keep.contains(&id)))
                    || e.group_id.is_some_and(|id| keep.contains(&id))
                        && !e.joins_only(|id| !keep.contains(&id)))
        });
        for e in &mut p.edges {
            e.reparent_selection(e.group_id.filter(|id| keep.contains(id)));
            if [e.from_node, e.to_node]
                .iter()
                .all(|t| t.is_none_or(|(id, _)| keep.contains(&id)))
            {
                continue;
            }
            let met = ends(e, |id| self.nodes.iter().find(|n| n.id == id));
            // A copy of a piece keeps the bends it was drawn with.
            e.auto_route = false;
            for (end, (terminal, point, fixing)) in met.into_iter().zip([
                (&mut e.from_node, &mut e.from_point, &mut e.from_fixing),
                (&mut e.to_node, &mut e.to_point, &mut e.to_fixing),
            ]) {
                if terminal.is_some_and(|(id, _)| !keep.contains(&id)) {
                    *point = Some(end.context("terminal")?.at);
                    *terminal = None;
                    *fixing = Fixing::default();
                }
            }
        }
        ensure!(
            !p.nodes.is_empty() || !p.edges.is_empty(),
            "empty selection"
        );
        Ok(p)
    }

    /// Has the file a label of a group that is not shown here?
    pub fn hides_a_label(&self) -> bool {
        self.origin.hides_a_label()
    }

    pub fn clipboard_xml(
        &self,
        ids: &[u64],
        edges: impl IntoIterator<Item = u64>,
    ) -> Result<String> {
        self.fragment(ids, edges)?.fragment_xml()
    }

    fn fragment_xml(&self) -> Result<String> {
        let xml = crate::write::canonical_page(self, 0, true)?;
        let start = xml.find("<mxGraphModel").context("model")?;
        let end = xml.rfind("</mxGraphModel>").context("model")? + "</mxGraphModel>".len();
        let text = &xml[start..end];
        ensure!(
            text.len() <= crate::MAX_DOCUMENT_BYTES,
            crate::FILE_TOO_LARGE
        );
        DiagramSession::from_drawio(text.as_bytes())?;
        Ok(text.into())
    }
}

/// Has a group with this style a fill, a border or a picture that is seen?
fn is_painted(raw: &str) -> bool {
    let style = crate::formats::drawio::shape_style(raw);
    let said = |key: &str| style.get(key).is_some_and(|v| !matches!(*v, "none" | ""));
    // Rosoom writes its own groups with a border that is not seen.
    let is_nothing = |key: &str| {
        let value = style.get(key).and_then(|v| crate::formats::num(v).ok());
        value.is_some_and(|v| v <= 0.)
    };
    let seen =
        |color: &str, share: &str| said(color) && !is_nothing(share) && !is_nothing("opacity");
    seen("fillColor", "fillOpacity")
        || (seen("strokeColor", "strokeOpacity") && !is_nothing("strokeWidth"))
        || said("image")
}

impl DiagramSession {
    pub fn paste_page(
        &mut self,
        page: usize,
        layer: usize,
        source: &DiagramPage,
        dx: f32,
        dy: f32,
    ) -> Result<Vec<u64>> {
        // It is not among the nodes, so it would be left out.
        ensure!(!source.hides_a_label(), Refusal::BareLabel);
        let ids = self.paste_cells(
            page,
            layer,
            &source.nodes,
            &source.edges,
            (dx, dy),
            &source.layers,
        )?;
        Ok(ids
            .into_iter()
            .zip(&source.nodes)
            .filter_map(|(id, n)| n.group_id.is_none().then_some(id))
            .collect())
    }

    pub fn duplicate_selection(
        &mut self,
        page: usize,
        layer: usize,
        ids: &[u64],
        edges: impl IntoIterator<Item = u64>,
        delta: (f32, f32),
    ) -> Result<Vec<u64>> {
        let fragment = self.pages.get(page).context("page")?.fragment(ids, edges)?;
        self.paste_page(page, layer, &fragment, delta.0, delta.1)
    }

    /// Only remove the copied cells after the clipboard accepts the complete fragment.
    pub fn cut_selection(
        &mut self,
        page: usize,
        ids: &[u64],
        edges: impl IntoIterator<Item = u64>,
        copy: impl FnOnce(String) -> Result<()>,
    ) -> Result<()> {
        let fragment = self.pages.get(page).context("page")?.fragment(ids, edges)?;
        copy(fragment.fragment_xml()?)?;
        let nodes = fragment.nodes.iter().map(|n| n.id).collect::<Vec<_>>();
        let edges = fragment.edges.iter().map(|e| e.id).collect::<Vec<_>>();
        self.remove_cells(page, &nodes, &edges)
    }

    /// Delete a mixed selection in the same undo step, including dangling lines.
    pub fn remove_cells(&mut self, page: usize, nodes: &[u64], lines: &[u64]) -> Result<()> {
        if nodes.is_empty() {
            return self.delete_edges(page, lines);
        }
        let p = self.pages.get(page).context("page")?;
        let open: HashSet<_> = p.open_lines().into_iter().collect();
        let edges: HashSet<_> = lines
            .iter()
            .copied()
            .filter(|id| open.contains(id))
            .collect();
        self.remove_selection(page, nodes)?;
        self.pages[page]
            .edges
            .retain(|e| e.locked || !edges.contains(&e.id));
        Ok(())
    }

    pub fn remove_selection(&mut self, page: usize, ids: &[u64]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let pools = self.open_pools(page, ids)?;
        if !self.remove_with_rows(page, ids)? {
            self.take_away(page, ids)?;
        }
        self.close_pools(page, pools)
    }

    pub(super) fn take_away(&mut self, page: usize, ids: &[u64]) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
        let mut removed: HashSet<_> = ids.iter().copied().collect();
        let roots = p
            .nodes
            .iter()
            .filter(|n| removed.contains(&n.id) && n.frame.is_none())
            .map(|n| n.id)
            .collect();
        removed.extend(p.below(roots));
        let edges: HashSet<_> = p
            .edges
            .iter()
            .filter(|e| {
                // One that is locked stays, with free ends, as in draw.io.
                !e.locked
                    && p.layers[e.layer].editable()
                    && [e.from_node, e.to_node]
                        .iter()
                        .all(|v| v.is_some_and(|(id, _)| removed.contains(&id)))
            })
            .map(|e| e.id)
            .collect();
        self.delete_nodes_raw(page, ids)?;
        self.pages[page].edges.retain(|e| !edges.contains(&e.id));
        Ok(())
    }

    pub fn set_selection_stroke(&mut self, page: usize, ids: &[u64], stroke: Color) -> Result<()> {
        let ids: HashSet<_> = ids.iter().copied().collect();
        let nodes = &self.pages.get(page).context("page")?.nodes;
        ensure!(
            !ids.is_empty()
                && nodes
                    .iter()
                    .filter(|n| ids.contains(&n.id)
                        && !n.locked
                        && !n.group
                        && n.kind != NodeKind::TextBox
                        && !n.is_official_logo()
                        && self.pages[page].layers[n.layer].editable())
                    .count()
                    == ids.len(),
            "invalid stroke selection"
        );
        self.checkpoint();
        for n in &mut self.pages[page].nodes {
            if ids.contains(&n.id) {
                n.stroke = stroke;
            }
        }
        Ok(())
    }

    pub fn move_selection(&mut self, page: usize, ids: &[u64], dx: f32, dy: f32) -> Result<()> {
        if let Some(kept) = self.drag_table_rows(page, ids, dy)? {
            return if kept.is_empty() {
                Ok(())
            } else {
                self.move_selection(page, &kept, dx, dy)
            };
        }
        if let Some(kept) = self.drag_lanes(page, ids, (dx, dy))? {
            return if kept.is_empty() {
                Ok(())
            } else {
                self.move_selection(page, &kept, dx, dy)
            };
        }
        if let [id] = ids {
            return self.move_node(page, *id, dx, dy);
        }
        let p = self.pages.get(page).context("page")?;
        let mut moving: HashSet<_> = ids.iter().copied().collect();
        ensure!(
            !moving.is_empty() && moving.len() == ids.len(),
            "invalid selection"
        );
        moving.extend(p.below(ids.to_vec()));
        let positions: HashMap<_, _> = p
            .nodes
            .iter()
            .filter(|n| moving.contains(&n.id))
            .map(|n| (n.id, n.bounds))
            .collect();
        ensure!(positions.len() == moving.len(), "missing selection");
        let containers = p.containers();
        let mut delta = Movement::default();
        let mut moves = HashMap::new();
        for (i, n) in p
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| moving.contains(&n.id))
        {
            let locked = n.locked && ids.contains(&n.id);
            ensure!(!locked && p.layers[n.layer].editable(), "locked node");
            let mut b = n.bounds;
            b.x += dx;
            b.y += dy;
            validate_box(b)?;
            let (parent, local) = if let Some(parent) = n.group_id.and_then(|id| positions.get(&id))
            {
                (n.group_id, Some(n.relative_to(*parent)))
            } else {
                let parent = if n
                    .group_id
                    .is_some_and(|id| p.nodes.iter().any(|v| v.id == id && !v.takes_shapes()))
                {
                    n.group_id
                } else {
                    p.container_among(&containers, b, n.layer, &moving)
                };
                (parent, n.local_after_move(b, parent))
            };
            delta.nodes.push((i, b, parent, local));
            moves.insert(n.id, (dx, dy));
        }
        p.moved_edges(&mut delta, &moves, &positions)?;
        let bytes = delta.swap(&mut self.pages[page]);
        self.moved(page, delta, bytes);
        Ok(())
    }

    pub fn group_selection(&mut self, page: usize, ids: &[u64]) -> Result<u64> {
        let p = self.pages.get(page).context("page")?;
        let chosen: HashSet<_> = ids.iter().copied().collect();
        let first = p
            .nodes
            .iter()
            .find(|n| chosen.contains(&n.id))
            .context("empty selection")?;
        let (layer, parent) = (first.layer, first.group_id);
        ensure!(
            chosen.len() >= 2
                && p.nodes
                    .iter()
                    .filter(|n| chosen.contains(&n.id)
                        && n.layer == layer
                        && n.group_id == parent
                        && !n.locked)
                    .count()
                    == chosen.len(),
            "select siblings"
        );
        let b = p.selection_bounds(ids).context("bounds")?;
        let id = self.insert_node(page, layer, NodeKind::Rectangle, b, "")?;
        let p = &mut self.pages[page];
        let mut group = p.nodes.pop().unwrap();
        group.group = true;
        group.group_id = parent;
        group.fill = None;
        group.stroke = [0; 4];
        group.stroke_width = 0.;
        group.headline = false;
        let at = p.nodes.iter().position(|n| chosen.contains(&n.id)).unwrap();
        p.nodes.insert(at, group);
        for n in &mut p.nodes {
            if chosen.contains(&n.id) {
                n.group_id = Some(id);
                n.local_position = None;
            }
        }
        for e in &mut p.edges {
            if e.layer == layer
                && [e.from_node, e.to_node]
                    .iter()
                    .all(|end| end.is_some_and(|(id, _)| chosen.contains(&id)))
            {
                e.reparent_selection(Some(id));
            }
        }
        Ok(id)
    }

    pub fn ungroup_selection(&mut self, page: usize, ids: &[u64]) -> Result<Vec<u64>> {
        let p = self.pages.get(page).context("page")?;
        let groups: HashMap<_, _> = p
            .nodes
            .iter()
            .filter(|n| n.group && ids.contains(&n.id) && !n.locked && p.layers[n.layer].editable())
            .map(|n| (n.id, n.group_id))
            .collect();
        // One that is seen without its shapes stays, as in draw.io.
        let mut kept: Vec<u64> = p
            .origin
            .styles_of(|id| groups.contains_key(&id))
            .into_iter()
            .filter(|(_, style)| is_painted(style))
            .map(|(id, _)| id)
            .collect();
        ensure!(
            groups.len() > kept.len()
                || p.nodes
                    .iter()
                    .any(|n| n.group_id.is_some_and(|id| groups.contains_key(&id))),
            "no group"
        );
        ensure!(
            !p.edges.iter().any(|e| [e.from_node, e.to_node]
                .iter()
                .any(|v| v.is_some_and(|(id, _)| groups.contains_key(&id) && !kept.contains(&id)))),
            "attached group"
        );
        self.checkpoint();
        let p = &mut self.pages[page];
        p.nodes
            .retain(|n| !groups.contains_key(&n.id) || kept.contains(&n.id));
        // Several around each other can be taken apart at once.
        let above = |group: u64| {
            let mut parent = *groups.get(&group)?;
            while let Some(&next) = parent.and_then(|id| groups.get(&id)) {
                parent = next;
            }
            Some(parent)
        };
        let mut children = Vec::new();
        for n in &mut p.nodes {
            if let Some(parent) = n.group_id.and_then(above) {
                n.group_id = parent;
                n.local_position = None;
                children.push(n.id);
            }
        }
        for e in &mut p.edges {
            if let Some(parent) = e.group_id.and_then(above) {
                e.reparent_selection(parent);
            }
        }
        kept.retain(|id| !children.contains(id));
        children.extend(kept);
        Ok(children)
    }
}
