// SPDX-License-Identifier: MPL-2.0
use super::*;

impl DiagramSession {
    fn check_page_name(&self, name: &str, old: usize) -> Result<()> {
        ensure!(
            !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control),
            "invalid page name"
        );
        ensure!(
            session_text_bytes(&self.pages) - old + name.len() <= MAX_SESSION_TEXT_BYTES,
            "text limit"
        );
        Ok(())
    }

    pub fn rename_page(&mut self, index: usize, name: &str) -> Result<()> {
        let name = name.trim();
        let page = self.pages.get(index).context("page")?;
        self.check_page_name(name, page.name.len())?;
        if name != page.name {
            ensure!(
                approx_pages_bytes(&self.pages) + name.len() <= MAX_HISTORY_BYTES,
                "undo budget"
            );
            self.checkpoint();
            self.pages[index].name = name.into();
        }
        Ok(())
    }

    // New unsaved pages otherwise get their draw.io IDs from their position.
    fn pin_pages(&mut self) {
        for i in 0..self.pages.len() {
            self.page_address(i);
        }
    }

    pub fn move_page(&mut self, from: usize, to: usize) -> Result<()> {
        ensure!(from < self.pages.len() && to < self.pages.len(), "page");
        if from != to {
            ensure!(
                approx_pages_bytes(&self.pages) <= MAX_HISTORY_BYTES,
                "undo budget"
            );
            self.checkpoint();
            self.pin_pages();
            let page = self.pages.remove(from);
            self.pages.insert(to, page);
        }
        Ok(())
    }

    pub fn copy_page(&mut self, index: usize, name: &str) -> Result<usize> {
        ensure!(self.pages.len() < MAX_PAGES, "page limit");
        let name = name.trim();
        self.check_page_name(name, 0)?;
        let source = self.pages.get(index).context("page")?;
        let mut copy = source.clone();
        copy.id = PageId::fresh();
        copy.name = name.into();
        // The imported XML overlay belongs to the original cell IDs only.
        copy.origin = Default::default();
        let mut next = self.next_id;
        let mut ids = HashMap::new();
        for id in
            copy.nodes
                .iter_mut()
                .map(|n| &mut n.id)
                .chain(copy.edges.iter_mut().flat_map(|e| {
                    std::iter::once(&mut e.id).chain(e.labels.iter_mut().map(|l| &mut l.id))
                }))
        {
            ids.insert(*id, next);
            *id = next;
            next = next.checked_add(1).context("id overflow")?;
        }
        let fix = |data: &mut Option<std::sync::Arc<CellData>>| {
            if let Some(data) = data {
                for (key, url) in &mut std::sync::Arc::make_mut(data).entries {
                    if key == "link"
                        && let Some(target) = url.strip_prefix('#')
                        && let Some(old) = source.link_cell(target)
                        && let Some(new) = ids.get(&old)
                    {
                        let prefix = if source.nodes.iter().any(|n| n.id == old) {
                            "n"
                        } else {
                            "e"
                        };
                        *url = format!("#{prefix}{new}");
                    }
                }
            }
        };
        for n in &mut copy.nodes {
            n.group_id = n.group_id.and_then(|id| ids.get(&id).copied());
            fix(&mut n.data);
        }
        for e in &mut copy.edges {
            e.group_id = e.group_id.and_then(|id| ids.get(&id).copied());
            for (id, _) in [&mut e.from_node, &mut e.to_node].into_iter().flatten() {
                *id = *ids.get(id).context("terminal")?;
            }
            fix(&mut e.data);
            for l in &mut e.labels {
                fix(&mut l.data);
            }
        }
        let extra = std::slice::from_ref(&copy);
        ensure!(
            session_text_bytes(&self.pages) + session_text_bytes(extra) <= MAX_SESSION_TEXT_BYTES
                && caption_bytes(self.pages.iter().flat_map(|p| &p.edges))
                    + caption_bytes(&copy.edges)
                    <= MAX_SESSION_TEXT_BYTES
                && approx_pages_bytes(&self.pages) + approx_pages_bytes(extra) <= MAX_HISTORY_BYTES,
            "copy exceeds budget"
        );
        self.checkpoint();
        self.pin_pages();
        self.next_id = next;
        self.pages.insert(index + 1, copy);
        self.page_address(index + 1);
        Ok(index + 1)
    }
}
