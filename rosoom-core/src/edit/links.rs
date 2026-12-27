// SPDX-License-Identifier: MPL-2.0
//! Draw.io cell destinations, sub-pages and PDF link areas.
use super::*;

/// As long as a link of a drawing can be, and as many as a page can have.
const LONGEST: usize = 4096;
const MOST: usize = 1024;

fn usable(link: &str) -> Option<&str> {
    let link = link.trim();
    (!link.is_empty() && link.len() <= LONGEST).then_some(link)
}

impl DiagramPage {
    /// The original draw.io diagram identifier used by data:page/id links.
    pub fn diagram_id(&self) -> Option<&str> {
        self.origin.diagram_id()
    }

    /// Where the shapes with a link are that are shown, and their links.
    pub fn links(&self) -> Vec<(Box2, String)> {
        let link = |n: &DiagramNode| usable(n.data.as_ref()?.value("link")?).map(str::to_owned);
        let hidden = self.hidden();
        let shown = self.nodes.iter().filter(|n| !hidden.contains(&n.id));
        shown
            .filter_map(|n| {
                let link = link(n)?;
                let (b, middle) = (n.bounds, n.bounds.center());
                let corners = [
                    (b.x, b.y),
                    (b.x + b.w, b.y),
                    (b.x + b.w, b.y + b.h),
                    (b.x, b.y + b.h),
                ]
                .map(|corner| rotate_point(corner, middle, n.rotation_deg));
                let least = |at: fn(&(f32, f32)) -> f32| {
                    corners.iter().map(at).fold(f32::INFINITY, f32::min)
                };
                let most = |at: fn(&(f32, f32)) -> f32| {
                    corners.iter().map(at).fold(f32::NEG_INFINITY, f32::max)
                };
                let (x, y) = (least(|p| p.0), least(|p| p.1));
                let area = Box2::new(x, y, most(|p| p.0) - x, most(|p| p.1) - y);
                Some((area, link))
            })
            .take(MOST)
            .collect()
    }

    /// Resolve a draw.io fragment against the original ids, including UserObjects.
    pub fn link_cell(&self, target: &str) -> Option<u64> {
        let original = self.origin.original_key(target);
        let key = original.as_deref().unwrap_or(target);
        let id = key.strip_prefix(['n', 'e'])?.parse().ok()?;
        if original.is_none() && self.origin.contains_node(id) {
            return None;
        }
        if key.starts_with('n') {
            self.nodes.iter().any(|n| n.id == id).then_some(id)
        } else {
            self.edges.iter().any(|e| e.id == id).then_some(id)
        }
    }
}

impl DiagramSession {
    pub(super) fn page_address(&mut self, index: usize) -> String {
        if let Some(id) = self.pages[index].diagram_id() {
            return format!("data:page/id,{id}");
        }
        let mut id = format!("page-{}", index + 1);
        while self
            .pages
            .iter()
            .any(|p| p.diagram_id() == Some(id.as_str()))
        {
            id.push('_');
        }
        self.pages[index].origin.1 = Some(id.clone());
        format!("data:page/id,{id}")
    }

    fn put_link(&mut self, page: usize, id: u64, url: String) -> Result<()> {
        let mut data = self.cell_data(page, id).context("missing cell")?;
        data.entries.retain(|(name, _)| name != "link");
        data.entries.push(("link".into(), url));
        self.set_data(
            page,
            DataChange {
                cell: Some((id, data)),
                ..Default::default()
            },
        )?;
        Ok(())
    }

    /// Copy the selection and its internal connectors. The first selected
    /// shape remains the entry point, retaining all its incoming connections.
    pub fn create_subpage(
        &mut self,
        parent: usize,
        ids: &[u64],
        edges: &[u64],
        name: &str,
        back: &str,
    ) -> Result<usize> {
        let entry = *ids.first().context("select a shape")?;
        let source = self.pages.get(parent).context("page")?;
        let fragment = source.fragment(ids, edges.iter().copied())?;
        let bounds = fragment.selection_bounds(ids).context("selection")?;
        let mut trial = self.trial_copy(parent);
        trial.pages.clone_from(&self.pages);
        let page = trial.add_page(name, source.width, source.height)?;
        trial.paste_page(page, 0, &fragment, 24. - bounds.x, 92. - bounds.y)?;
        let crumb = trial.insert_node(
            page,
            0,
            NodeKind::Rectangle,
            Box2::new(24., 20., 220., 44.),
            back,
        )?;
        let up = trial.page_address(parent);
        let down = trial.page_address(page);
        trial.put_link(parent, entry, down)?;
        trial.put_link(page, crumb, up)?;
        ensure!(
            approx_pages_bytes(&trial.pages) <= MAX_HISTORY_BYTES,
            "sub-page exceeds undo budget"
        );
        self.checkpoint();
        self.pages = trial.pages;
        self.next_id = trial.next_id;
        Ok(page)
    }
}
