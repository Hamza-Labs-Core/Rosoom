// SPDX-License-Identifier: MPL-2.0
//! Layer indices follow draw.io root order, from back to front.
use super::*;

impl DiagramPage {
    fn remap_layers(&mut self, map: impl Fn(usize) -> usize) {
        for n in &mut self.nodes {
            n.layer = map(n.layer);
        }
        for e in &mut self.edges {
            e.layer = map(e.layer);
        }
    }

    pub fn layer_selection(&self, layer: usize) -> (Vec<u64>, Vec<u64>) {
        let nodes: HashSet<_> = self.selectable().into_iter().collect();
        let lines: HashSet<_> = self.open_lines().into_iter().collect();
        (
            self.nodes
                .iter()
                .filter(|n| n.layer == layer && nodes.contains(&n.id))
                .map(|n| n.id)
                .collect(),
            self.edges
                .iter()
                .filter(|e| e.layer == layer && lines.contains(&e.id))
                .map(|e| e.id)
                .collect(),
        )
    }

    /// Resolve routes against the whole page before separating paint passes.
    pub(crate) fn paint_layers(
        &self,
    ) -> impl Iterator<Item = (impl Iterator<Item = &DiagramNode>, Vec<ResolvedConnector>)> {
        let lines = resolve_page_connectors(self);
        let single = self.layers.len() <= 1;
        let mut buckets: Vec<(Vec<&DiagramNode>, Vec<ResolvedConnector>)> = Vec::new();
        let mut only = None;
        if single {
            only = Some((Vec::new(), lines));
        } else {
            buckets.resize_with(self.layers.len(), Default::default);
            for n in &self.nodes {
                buckets[n.layer].0.push(n);
            }
            for line in lines {
                buckets[line.layer].1.push(line);
            }
        }
        let plain = if single { self.nodes.as_slice() } else { &[] };
        only.into_iter()
            .chain(buckets)
            .map(move |(nodes, lines)| (plain.iter().chain(nodes), lines))
    }
}

impl DiagramSession {
    /// A transient print or picture view. Unspecified layers retain visibility.
    pub fn output_layers(&self, page: usize, included: &[bool]) -> Self {
        let mut copy = self.without_history();
        if let Some(p) = copy.pages.get_mut(page) {
            for (l, &show) in p.layers.iter_mut().zip(included) {
                l.hidden = !show;
            }
        }
        copy
    }

    pub fn reorder_layer(&mut self, page: usize, from: usize, to: usize) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
        ensure!(from < p.layers.len() && to < p.layers.len(), "layer");
        if from == to {
            return Ok(());
        }
        self.checkpoint();
        let p = &mut self.pages[page];
        if !p.visio_layers.is_empty() {
            p.visio_layers.resize(p.layers.len(), None);
            let source = p.visio_layers.remove(from);
            p.visio_layers.insert(to, source);
        }
        let l = p.layers.remove(from);
        p.layers.insert(to, l);
        p.remap_layers(|i| {
            if i == from {
                to
            } else if from < i && i <= to {
                i - 1
            } else if to <= i && i < from {
                i + 1
            } else {
                i
            }
        });
        Ok(())
    }

    /// Keep content on the specified pre-deletion index, or remove it.
    pub fn delete_layer(&mut self, page: usize, index: usize, keep: Option<usize>) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
        ensure!(
            p.layers.len() > 1 && !p.layers.get(index).context("layer")?.locked,
            "last or locked layer"
        );
        if let Some(i) = keep {
            ensure!(
                i != index && !p.layers.get(i).context("destination")?.locked,
                "invalid destination"
            );
        } else {
            ensure!(
                !p.nodes.iter().any(|n| n.layer == index && n.locked)
                    && !p.edges.iter().any(|e| e.layer == index && e.locked),
                "locked content"
            );
        }
        self.checkpoint();
        let p = &mut self.pages[page];
        if keep.is_none() {
            let ids = p
                .nodes
                .iter()
                .filter(|n| n.layer == index)
                .map(|n| n.id)
                .collect();
            p.edges.retain(|e| e.layer != index);
            Self::remove_page_nodes(p, &ids);
            p.refit();
        }
        if index < p.visio_layers.len() {
            p.visio_layers.remove(index);
        }
        p.layers.remove(index);
        p.remap_layers(|i| {
            let dest = if i == index { keep.unwrap_or(0) } else { i };
            dest - usize::from(dest > index)
        });
        Ok(())
    }

    pub fn move_to_layer(
        &mut self,
        page: usize,
        layer: usize,
        nodes: &[u64],
        edges: &[u64],
    ) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
        ensure!(
            p.layers.get(layer).is_some_and(Layer::editable),
            "destination"
        );
        let mut ids: HashSet<_> = nodes.iter().copied().collect();
        ids.extend(p.below(nodes.to_vec()));
        let mut lines: HashSet<_> = edges.iter().copied().collect();
        lines.extend(
            p.edges
                .iter()
                .filter(|e| e.group_id.is_some_and(|g| ids.contains(&g)))
                .map(|e| e.id),
        );
        ensure!(!ids.is_empty() || !lines.is_empty(), "empty selection");
        ensure!(
            p.nodes
                .iter()
                .filter(|n| ids.contains(&n.id) && !n.locked && p.layers[n.layer].editable())
                .count()
                == ids.len()
                && p.edges
                    .iter()
                    .filter(|e| lines.contains(&e.id) && !e.locked && p.layers[e.layer].editable())
                    .count()
                    == lines.len(),
            "locked or missing cell"
        );
        self.checkpoint();
        let p = &mut self.pages[page];
        for n in p.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
            if n.layer != layer && n.group_id.is_some_and(|g| !ids.contains(&g)) {
                n.group_id = None;
                n.local_position = None;
            }
            n.layer = layer;
        }
        for e in p.edges.iter_mut().filter(|e| lines.contains(&e.id)) {
            if e.layer != layer && e.group_id.is_some_and(|g| !ids.contains(&g)) {
                e.group_id = None;
                e.local_from = None;
                e.local_to = None;
                e.local_waypoints = None;
            }
            e.layer = layer;
        }
        p.refit();
        Ok(())
    }

    /// Stage on a history-free copy to reuse paste validation and ID mapping.
    pub fn duplicate_layer(&mut self, page: usize, index: usize) -> Result<usize> {
        let p = self.pages.get(page).context("page")?;
        let original = p.layers.get(index).context("layer")?.clone();
        let at = p.layers.len();
        let mut copy = self.without_history();
        copy.change_layer(
            page,
            at,
            Layer {
                name: original.name.clone(),
                hidden: false,
                locked: false,
            },
        )?;
        let nodes: Vec<_> = p
            .nodes
            .iter()
            .filter(|n| n.layer == index)
            .cloned()
            .collect();
        let ids: HashSet<_> = nodes.iter().map(|n| n.id).collect();
        let mut edges: Vec<_> = p
            .edges
            .iter()
            .filter(|e| e.layer == index)
            .cloned()
            .collect();
        // Only internal terminals need remapping. Restore outside links afterwards.
        for e in &mut edges {
            e.from_node = e.from_node.filter(|(id, _)| ids.contains(id));
            e.to_node = e.to_node.filter(|(id, _)| ids.contains(id));
        }
        if !nodes.is_empty() || !edges.is_empty() {
            copy.paste_cells(page, at, &nodes, &edges, (0., 0.), &[])?;
        }
        let dest = &mut copy.pages[page];
        ensure!(dest.cells() + at <= MAX_CELLS_PER_PAGE, "cell limit");
        for (e, old) in dest.edges[p.edges.len()..]
            .iter_mut()
            .zip(p.edges.iter().filter(|e| e.layer == index))
        {
            e.from_node = e.from_node.or(old.from_node);
            e.to_node = e.to_node.or(old.to_node);
        }
        dest.layers[at] = original;
        dest.relock();
        self.checkpoint();
        self.next_id = copy.next_id;
        self.pages[page] = copy.pages.swap_remove(page);
        Ok(at)
    }
}
