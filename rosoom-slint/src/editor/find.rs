// SPDX-License-Identifier: MPL-2.0
//! Find shapes and connectors by their labels and their data, on all pages, and
//! go to one of them.
use super::*;
use maktab_kit::guide::fold;
use rosoom_core::edit::{DiagramEdge, Found};

/// As many as anyone would look through.
const MOST: usize = 200;

/// A text on one line, in its own direction.
fn line(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = words.chars().take(200).collect();
    format!("\u{2068}{cut}\u{2069}")
}

fn row(found: &Found, pages: &[DiagramPage], rtl: bool) -> FoundRow {
    let title = if !found.label.trim().is_empty() {
        line(&found.label)
    } else {
        match (found.line, rtl) {
            (None, true) => "شكل بلا تسمية",
            (None, false) => "Shape without a label",
            (Some(_), true) => "موصل بلا تسمية",
            (Some(_), false) => "Connector without a label",
        }
        .into()
    };
    let detail = found.entry.as_ref();
    let detail = detail.map(|(name, value)| format!("{}: {}", line(name), line(value)));
    FoundRow {
        key: format!("{} {}", found.page, found.id).into(),
        title: title.into(),
        detail: detail.unwrap_or_default().into(),
        page: if pages.len() > 1 {
            line(&pages[found.page].name).into()
        } else {
            Default::default()
        },
    }
}

fn count(query: &str, found: usize, rtl: bool) -> String {
    match (found, rtl) {
        _ if query.trim().is_empty() => String::new(),
        (0, true) => "لا نتائج".into(),
        (0, false) => "No results".into(),
        (MOST.., true) => format!("تظهر أول {MOST} نتيجة"),
        (MOST.., false) => format!("Showing the first {MOST} results"),
        (n, true) => format!("عدد النتائج: {n}"),
        (n, false) => format!("Results: {n}"),
    }
}

impl Editor {
    /// Open the search with what was asked for last.
    pub(super) fn open_find(&self, ui: &EditorWindow) {
        let old = usize::try_from(ui.get_found_row());
        let old = old.ok().and_then(|row| ui.get_found().row_data(row));
        self.show_found(ui, &ui.get_find_query());
        // The same one is marked, so that the next one is one key away.
        let same = |row: FoundRow| old.as_ref().is_some_and(|old| old.key == row.key);
        let row = ui.get_found().iter().position(same);
        ui.set_found_row(row.unwrap_or(0) as i32);
        ui.set_find_open(true);
    }

    pub(super) fn show_found(&self, ui: &EditorWindow, query: &str) {
        let rtl = ui.get_rtl();
        let found = self.session.find(query, self.page, MOST, &fold);
        let pages = self.session.pages();
        ui.set_found(model(found.iter().map(|found| row(found, pages, rtl))));
        ui.set_found_count(count(query, found.len(), rtl).into());
        ui.set_found_row(0);
    }

    /// Select what the list calls `key`, and bring it into view.
    pub(super) fn go_to(&mut self, ui: &EditorWindow, key: &str) -> Result<()> {
        let (index, id) = key.split_once(' ').context("key")?;
        let (index, id): (usize, u64) = (index.parse()?, id.parse()?);
        let page = self.session.pages().get(index).context("page")?;
        let (bounds, open, line, cursor) = if let Some(n) = page.nodes.iter().find(|n| n.id == id) {
            let mut nodes = vec![id];
            page.retain_open(&mut nodes);
            let cursor = Cursor {
                nodes,
                ..Default::default()
            };
            (Some(n.bounds), !cursor.nodes.is_empty(), id, cursor)
        } else {
            let own = |e: &&DiagramEdge| e.id == id || e.labels.iter().any(|l| l.id == id);
            let edge = page.edges.iter().find(own).context("no such cell")?;
            let label = (edge.id != id).then_some(id);
            // The label if there is one, or else the middle of the line.
            let place = edge.label_place(label);
            let spot = place.and_then(|place| page.label_spot(edge.id, label, place));
            let cursor = Cursor {
                edge: Some(edge.id),
                label: label.map(Some),
                ..Default::default()
            };
            let open = page.open_lines().contains(&edge.id);
            (spot.map(|spot| spot.bounds), open, edge.id, cursor)
        };
        let lock = page.lock_of(line).filter(|_| !open);
        let size = (page.width, page.height);
        let cursor = if open {
            cursor
        } else {
            // What is locked is picked too, to unlock it.
            Cursor {
                fixed: lock.into_iter().collect(),
                ..Default::default()
            }
        };

        let before = (self.page, std::mem::replace(&mut self.cursor, cursor));
        self.page = index;
        if let Err(error) = self.sync(ui) {
            (self.page, self.cursor) = before;
            return Err(error);
        }
        // Another page is shown whole.
        if index == before.0
            && ui.get_zoom() > 0.
            && let Some(bounds) = bounds
        {
            let raster = ui.get_raster_scale();
            let seen = ui.invoke_page_crop(size.0, size.1, raster);
            let [left, top, w, h] =
                [seen.left, seen.top, seen.w, seen.h].map(|v| v as f32 / raster);
            let within = bounds.x >= left
                && bounds.y >= top
                && bounds.x + bounds.w <= left + w
                && bounds.y + bounds.h <= top + h;
            if !within {
                let (x, y) = bounds.center();
                let scale = ui.get_scale();
                ui.invoke_pan_view((size.0 / 2. - x) * scale, (size.1 / 2. - y) * scale);
            }
        }
        if !open && lock.is_none() {
            let text = if ui.get_rtl() {
                "هذا على طبقة مقفلة. ألغِ قفل الطبقة لتحدده."
            } else {
                "This is on a locked layer. Unlock the layer to select it."
            };
            ui.set_error(text.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_short_and_keeps_directions() {
        let found = Found {
            page: 0,
            id: 7,
            line: None,
            label: "File\nserver".into(),
            entry: Some(("المالك".into(), "منى".into())),
        };
        let session = DiagramSession::new_blank(800., 600.).unwrap();
        let shown = row(&found, session.pages(), false);
        assert_eq!(shown.key, "0 7");
        assert_eq!(shown.title, "\u{2068}File server\u{2069}");
        let detail = "\u{2068}المالك\u{2069}: \u{2068}منى\u{2069}";
        assert_eq!(shown.detail, detail);
        assert_eq!(shown.page, "", "there is only one page");
        assert!(line(&"x".repeat(9000)).len() < 300);
    }

    #[test]
    fn the_number_of_results_is_said() {
        for (query, found, rtl, said) in [
            (" ", 0, false, ""),
            ("a", 0, false, "No results"),
            ("a", 3, false, "Results: 3"),
            ("a", 200, false, "Showing the first 200 results"),
            ("a", 0, true, "لا نتائج"),
        ] {
            assert_eq!(count(query, found, rtl), said);
        }
    }
}
