// SPDX-License-Identifier: MPL-2.0
//! Find shapes and connectors by their labels and their data, on all pages, and
//! go to one of them. In a view-only drawing, find the words that are shown.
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
    let detail = detail.map(|(name, value)| {
        // Both keep their own directions, so the line needs one: the name's, or
        // an Arabic name would come after its value.
        let right = match super::data::side(name) {
            0 => rtl,
            side => side > 0,
        };
        let mark = if right { "\u{200f}" } else { "" };
        format!("{mark}{}: {}", line(name), line(value))
    });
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

/// `found` is more than `MOST` when there are more than are shown.
fn count(query: &str, found: usize, rtl: bool) -> String {
    match (found, rtl) {
        _ if query.trim().is_empty() => String::new(),
        (0, true) => "لا نتائج".into(),
        (0, false) => "No results".into(),
        (n, true) if n > MOST => format!("تظهر أول {MOST} نتيجة"),
        (n, false) if n > MOST => format!("Showing the first {MOST} results"),
        (n, true) => format!("عدد النتائج: {n}"),
        (n, false) => format!("Results: {n}"),
    }
}

/// The words on the pages of a view-only drawing that hold all of `query`, one
/// more than are shown at most. Its data is not known.
fn search(pages: &[Viewed], query: &str, from: usize) -> Vec<FoundRow> {
    let query = fold(query);
    let asked: Vec<_> = query.split_whitespace().collect();
    if asked.is_empty() {
        return Vec::new();
    }
    let order = (0..pages.len()).map(|i| (from + i) % pages.len());
    let words = order.flat_map(|page| {
        let words = pages[page].words().iter().enumerate();
        words.map(move |(at, (_, text))| (page, at, text))
    });
    words
        .filter(|(_, _, text)| {
            let text = fold(text);
            asked.iter().all(|word| text.contains(word))
        })
        .take(MOST + 1)
        .map(|(page, at, text)| FoundRow {
            key: format!("{page} {at}").into(),
            title: line(text).into(),
            detail: Default::default(),
            page: if pages.len() > 1 {
                line(&pages[page].page.name).into()
            } else {
                Default::default()
            },
        })
        .collect()
}

// Walk each container before its children, without changing document z-order.
// Only the outline dialog pays for indexing or sorting.
fn outline_rows(session: &DiagramSession, query: &str, rtl: bool) -> Vec<FoundRow> {
    use std::collections::HashMap;
    let query = fold(query);
    let mut rows = Vec::new();
    for index in 0..session.pages().len() {
        let page = session.shown_page(index);
        let mut children: HashMap<_, Vec<_>> = HashMap::new();
        for node in page.visible_nodes() {
            children
                .entry((node.layer, node.group_id))
                .or_default()
                .push(node);
        }
        // Reverse each sibling list so the stack pops in reading order.
        for siblings in children.values_mut() {
            siblings.sort_by(|a, b| {
                let horizontal = a.bounds.x.total_cmp(&b.bounds.x);
                b.bounds
                    .y
                    .total_cmp(&a.bounds.y)
                    .then(if rtl {
                        horizontal
                    } else {
                        horizontal.reverse()
                    })
                    .then(b.id.cmp(&a.id))
            });
        }
        for (layer, info) in page.layers.iter().enumerate() {
            let mut stack = Vec::new();
            let name = if !info.name.trim().is_empty() {
                line(&info.name)
            } else if rtl {
                format!("طبقة {}", layer + 1)
            } else {
                format!("Layer {}", layer + 1)
            };
            for node in children.remove(&(layer, None)).unwrap_or_default() {
                stack.push((node, name.clone()));
            }
            while let Some((node, path)) = stack.pop() {
                let title = if !node.label.trim().is_empty() {
                    line(&node.label)
                } else {
                    let kind = match (node.group, rtl) {
                        (true, true) => "مجموعة",
                        (true, false) => "Group",
                        (false, true) => "شكل",
                        (false, false) => "Shape",
                    };
                    format!("{kind} {}", node.id)
                };
                let text = fold(&format!("{} {} {} {}", page.name, path, title, node.label));
                if query.split_whitespace().all(|word| text.contains(word)) {
                    rows.push(FoundRow {
                        key: format!("{index} {}", node.id).into(),
                        title: title.as_str().into(),
                        detail: path.as_str().into(),
                        page: line(&page.name).into(),
                    });
                }
                if let Some(nested) = children.remove(&(layer, Some(node.id))) {
                    let path = format!("{path} / {title}");
                    stack.extend(nested.into_iter().map(|child| (child, path.clone())));
                }
            }
        }
    }
    rows
}

fn reader_rows(session: &DiagramSession, query: &str, rtl: bool) -> Vec<FoundRow> {
    let query = fold(query);
    let mut rows = Vec::new();
    let missing = if rtl {
        "الوصف مفقود"
    } else {
        "Missing description"
    };
    for index in 0..session.pages().len() {
        let page = session.shown_page(index);
        let name = line(&page.name);
        let mut add = |id: String,
                       title: String,
                       description: &str,
                       label: &str,
                       size: f32,
                       ratio: f64,
                       connection: String| {
            let mut detail = Vec::new();
            if !connection.is_empty() {
                detail.push(connection);
            }
            if !description.is_empty() {
                detail.push(format!("\u{2068}{description}\u{2069}"));
            } else if detail.is_empty() {
                detail.push(missing.to_owned());
            }
            if !label.trim().is_empty() {
                if size < 12. {
                    detail.push(if rtl { "نص صغير" } else { "Small text" }.to_owned());
                }
                if ratio < if size >= 24. { 3. } else { 4.5 } {
                    detail.push(
                        if rtl {
                            "تباين ضعيف"
                        } else {
                            "Weak contrast"
                        }
                        .to_owned(),
                    );
                }
            }
            let detail = detail.join(". ");
            let text = fold(&format!("{name} {title} {detail}"));
            if query.split_whitespace().all(|word| text.contains(word)) {
                rows.push(FoundRow {
                    key: format!("{index} {id}").into(),
                    title: title.into(),
                    detail: detail.into(),
                    page: name.as_str().into(),
                });
            }
        };
        let number = index + 1;
        add(
            "page".into(),
            if rtl {
                format!("صفحة {number}")
            } else {
                format!("Page {number}")
            },
            page.description(),
            "",
            0.,
            0.,
            String::new(),
        );
        let mut nodes: Vec<_> = page.visible_nodes().collect();
        nodes.sort_by(|a, b| {
            let x = a.bounds.x.total_cmp(&b.bounds.x);
            a.bounds
                .y
                .total_cmp(&b.bounds.y)
                .then(if rtl { x.reverse() } else { x })
                .then(a.id.cmp(&b.id))
        });
        let page_math = page.paper.math;
        let mut names = std::collections::HashMap::new();
        for (i, node) in nodes.into_iter().enumerate() {
            let number = i + 1;
            let step = if rtl {
                format!("خطوة {number}")
            } else {
                format!("Step {number}")
            };
            let spoken = if node.cell_math(page_math) && rosoom_core::math::has_math(&node.label) {
                rosoom_core::math::spoken_label(&node.label, rtl)
            } else {
                node.label.clone()
            };
            let title = format!("{step} {}", line(&spoken));
            names.insert(node.id, title.clone());
            add(
                node.id.to_string(),
                title,
                node.description(),
                &node.label,
                node.font_size,
                page.label_contrast(node.text_color, node.fill),
                String::new(),
            );
        }
        for edge in page.visible_edges() {
            let end = |id: Option<u64>| {
                id.and_then(|id| names.get(&id))
                    .map(String::as_str)
                    .unwrap_or(if rtl { "طرف حر" } else { "Free end" })
            };
            let from = end(edge.from_node.map(|t| t.0));
            let to = end(edge.to_node.map(|t| t.0));
            let connection = if rtl {
                format!("من {from} إلى {to}")
            } else {
                format!("From {from} to {to}")
            };
            let kind = if rtl { "موصل" } else { "Connection" };
            let edge_spoken =
                if edge.cell_math(page_math) && rosoom_core::math::has_math(&edge.label) {
                    rosoom_core::math::spoken_label(&edge.label, rtl)
                } else {
                    edge.label.clone()
                };
            add(
                edge.id.to_string(),
                format!("{kind} {}", line(&edge_spoken)),
                edge.description(),
                &edge.label,
                edge.font_size.unwrap_or(12.),
                page.label_contrast(edge.label_color.unwrap_or([0, 0, 0, 255]), None),
                connection,
            );
        }
    }
    rows
}

impl Editor {
    /// Open the search with what was asked for last.
    pub(super) fn open_find(&self, ui: &EditorWindow) {
        ui.set_outline_open(false);
        let old = usize::try_from(ui.get_found_row());
        let old = old.ok().and_then(|row| ui.get_found().row_data(row));
        self.show_found(ui, &ui.get_find_query());
        // The same one is marked, so that the next one is one key away.
        let same = |row: FoundRow| old.as_ref().is_some_and(|old| old.key == row.key);
        let row = ui.get_found().iter().position(same);
        ui.set_found_row(row.unwrap_or(0) as i32);
        ui.set_find_open(true);
    }

    fn options(&self, ui: &EditorWindow) -> rosoom_core::edit::LabelQuery {
        rosoom_core::edit::LabelQuery {
            page: ui.get_current_only().then_some(self.page),
            match_case: ui.get_match_case(),
            exact_marks: ui.get_exact_marks(),
            whole_word: ui.get_whole_word(),
        }
    }

    pub(super) fn replace_found(&mut self, ui: &EditorWindow, all: bool) -> Result<()> {
        ensure!(
            ui.get_replace_mode() && ui.get_find_open() && !ui.get_outline_open(),
            "search closed"
        );
        let options = self.options(ui);
        let selected = ui.get_found_row() as usize;
        let result = self.session.replace_labels(
            &ui.get_find_query(),
            &ui.get_replacement(),
            options,
            (!all).then_some(selected),
        )?;
        self.show_found(ui, &ui.get_find_query());
        let len = ui.get_found().row_count();
        if !all && len > 0 {
            ui.set_found_row(((selected + usize::from(result.changed == 0)) % len) as i32);
        }
        let (n, k, l) = (result.changed, result.skipped, result.simplified);
        ui.set_found_count(
            if ui.get_rtl() {
                format!("استُبدل {n}، تُخطّي {k}، بُسّط تنسيق {l}")
            } else {
                format!("Replaced {n} · Skipped {k} · Formatting simplified {l}")
            }
            .into(),
        );
        Ok(())
    }

    pub(super) fn show_found(&self, ui: &EditorWindow, query: &str) {
        let rtl = ui.get_rtl();
        if ui.get_outline_open() && self.view.is_none() {
            if ui.get_reader_open() {
                let rows = reader_rows(&self.session, query, rtl);
                let n = rows.len();
                tracing::debug!(rows = n, "diagram accessibility check");
                ui.set_found_count(
                    if rtl {
                        format!("فحص إمكانية الوصول: {n}")
                    } else {
                        format!("Accessibility check: {n} items")
                    }
                    .into(),
                );
                ui.set_found(model(rows.into_iter()));
                ui.set_found_row(0);
                return;
            }
            let rows = outline_rows(&self.session, query, rtl);
            let n = rows.len();
            let count = if rtl {
                format!("الأشكال: {n}")
            } else {
                format!("Shapes: {n}")
            };
            tracing::debug!(filtered = !query.trim().is_empty(), "shape outline");
            ui.set_found_count(count.into());
            ui.set_found(model(rows.into_iter()));
            ui.set_found_row(0);
            return;
        }
        if ui.get_replace_mode() && self.view.is_none() {
            let hits = self.session.label_hits(query, self.options(ui));
            let n = hits.len();
            ui.set_found_count(
                if n == 0 {
                    count(query, 0, rtl)
                } else if rtl {
                    format!("النتائج: {n}")
                } else {
                    format!("Matches: {n}")
                }
                .into(),
            );
            // Occurrences in a single label share their strings, even for
            // a one-letter query in a very long label.
            let mut previous = None;
            let mut cached = FoundRow::default();
            ui.set_found(model(hits.into_iter().map(|hit| {
                if previous != Some((hit.page, hit.id)) {
                    previous = Some((hit.page, hit.id));
                    cached = FoundRow {
                        key: format!("{} {}", hit.page, hit.id).into(),
                        title: line(&hit.preview).into(),
                        page: line(&self.session.pages()[hit.page].name).into(),
                        detail: Default::default(),
                    };
                }
                cached.clone()
            })));
            ui.set_found_row(0);
            return;
        }
        let mut rows: Vec<_> = match &self.view {
            Some(pages) => search(pages, query, self.page),
            None => {
                let found = self.session.find(query, self.page, MOST + 1, &fold);
                let pages = self.session.pages();
                found.iter().map(|found| row(found, pages, rtl)).collect()
            }
        };
        ui.set_found_count(count(query, rows.len(), rtl).into());
        rows.truncate(MOST);
        ui.set_found(model(rows.into_iter()));
        ui.set_found_row(0);
    }

    /// Select what the list calls `key`, and bring it into view.
    pub(super) fn go_to(&mut self, ui: &EditorWindow, key: &str) -> Result<()> {
        let (index, id) = key.split_once(' ').context("key")?;
        let index: usize = index.parse()?;
        if id == "page" && self.view.is_none() {
            let page = self.session.pages().get(index).context("page")?;
            return self.show_place(
                ui,
                index,
                Cursor::default(),
                (page.width, page.height),
                None,
            );
        }
        let id: u64 = id.parse()?;
        if let Some(pages) = &self.view {
            let page = pages.get(index).context("page")?;
            let (place, _) = page.words().get(id as usize).context("no such words")?;
            let (place, size) = (*place, (page.page.width, page.page.height));
            let cursor = Cursor {
                found: Some((index, place)),
                ..Default::default()
            };
            return self.show_place(ui, index, cursor, size, Some(place));
        }
        let page = self.session.pages().get(index).context("page")?;
        let (bounds, open, own, layer, cursor) =
            if let Some(n) = page.nodes.iter().find(|n| n.id == id) {
                let mut nodes = vec![id];
                page.retain_open(&mut nodes);
                let cursor = Cursor {
                    nodes,
                    ..Default::default()
                };
                let open = !cursor.nodes.is_empty();
                (Some(n.bounds), open, id, n.layer, cursor)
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
                let bounds = spot.map(|spot| spot.bounds);
                (bounds, open, edge.id, edge.layer, cursor)
            };
        let on_locked_layer = page.layers[layer].locked;
        let cursor = if open {
            cursor
        } else if on_locked_layer {
            // Nothing there can be picked, locked itself or not.
            Cursor::default()
        } else if let Some(lock) = page.lock_of(own) {
            // What is locked is picked too, to unlock it.
            Cursor {
                fixed: vec![lock],
                ..Default::default()
            }
        } else {
            // It goes with the group or the table that it is in, as with a click.
            Cursor {
                nodes: page.open_around(own).into_iter().collect(),
                ..Default::default()
            }
        };
        let size = (page.width, page.height);
        self.show_place(ui, index, cursor, size, bounds)?;
        if ui.get_find_open()
            && !ui.get_outline_open()
            && let Some(bounds) = bounds
        {
            let (x, y) = bounds.center();
            let scale = ui.get_scale();
            ui.invoke_pan_view((size.0 / 2. - x) * scale, (size.1 / 2. - y) * scale);
        }
        if on_locked_layer {
            let text = if ui.get_rtl() {
                "هذا على طبقة مقفلة. ألغِ قفل الطبقة لتحدده."
            } else {
                "This is on a locked layer. Unlock the layer to select it."
            };
            ui.set_error(text.into());
        }
        Ok(())
    }

    /// Go to a page of this size, select what `cursor` says, and bring `place`
    /// into view.
    pub(super) fn show_place(
        &mut self,
        ui: &EditorWindow,
        index: usize,
        cursor: Cursor,
        size: (f32, f32),
        place: Option<Box2>,
    ) -> Result<()> {
        let before = (self.page, std::mem::replace(&mut self.cursor, cursor));
        self.page = index;
        if let Err(error) = self.sync(ui) {
            (self.page, self.cursor) = before;
            return Err(error);
        }
        // Another page is shown whole.
        if index == before.0
            && (ui.get_zoom() > 0. || ui.get_pan_x() != 0. || ui.get_pan_y() != 0.)
            && let Some(bounds) = place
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
        // It begins at the right with the name.
        let detail = "\u{200f}\u{2068}المالك\u{2069}: \u{2068}منى\u{2069}";
        assert_eq!(shown.detail, detail);
        for (name, rtl, begins) in [
            ("owner", true, "\u{2068}owner"),
            ("7", true, "\u{200f}\u{2068}7"),
            ("7", false, "\u{2068}7"),
        ] {
            let entry = Some((name.into(), "منى".into()));
            let found = Found {
                entry,
                ..found.clone()
            };
            let shown = row(&found, session.pages(), rtl);
            assert!(shown.detail.starts_with(begins), "{:?}", shown.detail);
        }
        assert_eq!(shown.page, "", "there is only one page");
        assert!(line(&"x".repeat(9000)).len() < 300);
    }

    #[test]
    fn the_number_of_results_is_said() {
        for (query, found, rtl, said) in [
            (" ", 0, false, ""),
            ("a", 0, false, "No results"),
            ("a", 3, false, "Results: 3"),
            ("a", 200, false, "Results: 200"),
            ("a", 201, false, "Showing the first 200 results"),
            ("a", 0, true, "لا نتائج"),
        ] {
            assert_eq!(count(query, found, rtl), said);
        }
    }
}
