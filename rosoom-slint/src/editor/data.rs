// SPDX-License-Identifier: MPL-2.0
//! The names and values of a shape or a connector, of the page and of the file:
//! the window that lists them, and what labels show for the clock and the name
//! of the file.
use super::*;
use rosoom_core::edit::{BadData, CellData, DataChange};

type Entries = Vec<(String, String)>;

// It stays when another drawing opens in the window. The clipboard keeps what
// is on it.
thread_local! {static COPIED: RefCell<Entries> = const {RefCell::new(Vec::new())};}

/// The date and the time of now, as labels show them.
fn now() -> rosoom_core::Now {
    let now = chrono::Local::now();
    let (date, time) = (now.format("%Y-%m-%d"), now.format("%H:%M"));
    rosoom_core::Now {
        both: format!("{date} {time}"),
        date: date.to_string(),
        time: time.to_string(),
    }
}

/// What the placeholders for the file and the clock stand for.
pub(super) fn shown(file: Option<&Path>) -> rosoom_core::Shown {
    rosoom_core::Shown {
        file_name: file.map(|file| file_name(file).to_owned()),
        now: Some(now),
    }
}

/// Where a text begins: 1 at the right, -1 at the left, 0 without any letter.
pub(super) fn side(text: &str) -> i32 {
    match (label_rtl(None, text), text.chars().any(char::is_alphabetic)) {
        (true, _) => 1,
        (false, true) => -1,
        _ => 0,
    }
}

fn rows(entries: &[(String, String)]) -> ModelRc<DataRow> {
    model(entries.iter().map(|(name, value)| DataRow {
        name: name.as_str().into(),
        value: value.as_str().into(),
    }))
}

/// The list as it is in the window. A row without any text is none, and the
/// space around a new name is no part of it.
fn entries(rows: &ModelRc<DataRow>, old: &[(String, String)]) -> Entries {
    let known = |name: &str| old.iter().any(|(n, _)| n == name);
    let kept = |row: &DataRow| {
        !row.name.trim().is_empty() || !row.value.is_empty() || known(row.name.as_str())
    };
    let rows = rows.iter().filter(kept).map(|row| {
        let name = row.name.as_str();
        let name = if known(name) { name } else { name.trim() };
        (name.to_owned(), row.value.to_string())
    });
    rows.collect()
}

fn list(ui: &EditorWindow, tab: i32) -> ModelRc<DataRow> {
    match tab {
        0 => ui.get_data_shape(),
        1 => ui.get_data_page(),
        _ => ui.get_data_file(),
    }
}

/// Fill in what the window asks for.
pub(super) fn wire(ui: &EditorWindow) {
    ui.on_data_side(|text| side(&text));
    let weak = ui.as_weak();
    ui.on_named_row(move |tab, key| {
        let Some(w) = weak.upgrade() else { return -1 };
        let model = list(&w, tab);
        if let Some(index) = model.iter().position(|row| row.name.trim() == key.as_str()) {
            return index as i32;
        }
        let Some(rows) = model.as_any().downcast_ref::<VecModel<DataRow>>() else {
            return -1;
        };
        let index = rows.row_count();
        rows.push(DataRow {
            name: key,
            value: Default::default(),
        });
        index as i32
    });
    let weak = ui.as_weak();
    ui.on_data_add(move |tab| {
        let Some(w) = weak.upgrade() else { return };
        if let Some(rows) = list(&w, tab).as_any().downcast_ref::<VecModel<DataRow>>() {
            rows.push(DataRow::default());
        }
    });
    let weak = ui.as_weak();
    ui.on_data_remove(move |tab, row| {
        let Some(w) = weak.upgrade() else { return };
        if let Some(rows) = list(&w, tab).as_any().downcast_ref::<VecModel<DataRow>>()
            && let Ok(row) = usize::try_from(row)
            && row < rows.row_count()
        {
            rows.remove(row);
        }
    });
}

/// What is wrong with a list, for the person who wrote it.
fn problem(bad: &BadData, rtl: bool) -> String {
    // A name keeps its own direction, and a long one is cut.
    let quoted = |name: &str| {
        let name: String = name.chars().take(40).collect();
        format!("\u{2068}{name}\u{2069}")
    };
    match bad {
        BadData::Name(name) if name.is_empty() && rtl => "اكتب اسمًا لكل بيان.".into(),
        BadData::Name(name) if name.is_empty() => "Give every entry a name.".into(),
        BadData::Name(name) if rtl => format!(
            "لا يصلح «{}» اسمًا. استخدم الحروف والأرقام و_ و- والنقطة، بلا مسافات، وابدأ بحرف.",
            quoted(name)
        ),
        BadData::Name(name) => format!(
            "“{}” cannot be a name. Use letters, digits, _, - and dots, without spaces, and begin with a letter.",
            quoted(name)
        ),
        BadData::Reserved(name) if rtl => {
            format!(
                "يستخدم draw.io الاسم «{}» لنفسه. اختر اسمًا آخر.",
                quoted(name)
            )
        }
        BadData::Reserved(name) => {
            format!(
                "draw.io uses the name “{}” itself. Choose another one.",
                quoted(name)
            )
        }
        BadData::Twice(name) if rtl => format!("الاسم «{}» مكرر.", quoted(name)),
        BadData::Twice(name) => format!("The name “{}” is there twice.", quoted(name)),
        BadData::Value(name) if rtl => format!(
            "قيمة «{}» أطول من المسموح أو فيها رمز لا يمكن حفظه.",
            quoted(name)
        ),
        BadData::Value(name) => format!(
            "The value of “{}” is too long or has a character that cannot be saved.",
            quoted(name)
        ),
        BadData::TooMany if rtl => "لا يمكن حفظ أكثر من 1000 بيان.".into(),
        BadData::TooMany => "There can be at most 1,000 entries.".into(),
        BadData::TooLarge if rtl => "سيصبح الملف أكبر من أن يُحفظ. اختصر بعض القيم.".into(),
        BadData::TooLarge => {
            "The file would be too large to save. Make some values shorter.".into()
        }
        BadData::TooManyParts if rtl => "سيصبح في الملف عناصر أكثر مما يستطيع رسوم حفظه.".into(),
        BadData::TooManyParts => "The file would have more parts than Rosoom can save.".into(),
        BadData::Unreadable if rtl => "في هذا الملف قيم لا يستطيع رسوم قراءتها.".into(),
        BadData::Unreadable => "This file has values that Rosoom cannot read.".into(),
    }
}

impl Editor {
    /// What the first list is of, and its kind in the window. Nothing when
    /// several things are selected.
    fn data_cell(&self) -> Option<(u64, i32)> {
        match (&self.cursor.nodes[..], &self.chosen()[..]) {
            ([shape], []) => Some((*shape, 1)),
            ([], [line]) => match self.cursor.label {
                Some(Some(label)) => Some((label, 3)),
                _ => Some((*line, 2)),
            },
            _ => None,
        }
    }

    /// The names and values of what is selected, if it has any.
    fn copyable(&self) -> Option<Entries> {
        let (id, _) = self.data_cell()?;
        let mut data = self.session.cell_data(self.page, id)?;
        // Pasting properties must never replace a discussion on the destination.
        data.entries
            .retain(|(name, _)| name != rosoom_core::edit::comments::KEY);
        Some(data.entries).filter(|entries| !entries.is_empty())
    }

    pub(super) fn data_selection(&self, ui: &EditorWindow, s: &mut Selection) {
        let target = self
            .data_cell()
            .map(|(id, _)| id)
            .or(match self.cursor.fixed.as_slice() {
                [id] => Some(*id),
                _ => None,
            });
        self.focus_target(ui, target);
        s.can_copy_data = self.copyable().is_some();
        ui.set_data_copied(COPIED.with_borrow(|entries| !entries.is_empty()));
    }

    pub(super) fn copy_data(&self) {
        if let Some(entries) = self.copyable() {
            tracing::debug!(count = entries.len(), "copied data");
            COPIED.set(entries);
        }
    }

    /// Give everything that is selected the copied names and values.
    pub(super) fn paste_data(&mut self, ui: &EditorWindow) -> Result<()> {
        let entries = COPIED.with_borrow(Clone::clone);
        let cells = match self.data_cell() {
            Some((id, _)) => vec![id],
            None => {
                let shapes = self.cursor.nodes.iter().copied();
                shapes.chain(self.chosen()).collect()
            }
        };
        let done = self.session.paste_data(self.page, &cells, &entries);
        tracing::debug!(targets = cells.len(), accepted = done.is_ok(), "paste data");
        if let Err(error) = &done
            && let Some(bad) = error.downcast_ref::<BadData>()
        {
            // Nothing has changed.
            ui.set_error(problem(bad, ui.get_rtl()).into());
            return Ok(());
        }
        done.map(|_| ())
    }

    /// Open the window with the lists as they are now.
    pub(super) fn open_data(&mut self, ui: &EditorWindow) {
        // What is locked shows its data, but it cannot be changed.
        let locked = match (self.data_cell(), &self.cursor.fixed[..]) {
            (None, [id]) => Some((*id, if self.shape(*id).is_some() { 1 } else { 2 })),
            _ => None,
        };
        let cell = self.data_cell().or(locked).and_then(|(id, kind)| {
            let data = self.session.cell_data(self.page, id)?;
            Some((data, kind))
        });
        let kind = cell.as_ref().map_or(0, |(_, kind)| *kind);
        let data = cell.map(|(data, _)| data).unwrap_or_default();
        let file = self.session.file_data();
        tracing::debug!(kind, locked = locked.is_some(), "opened data editor");
        ui.set_data_kind(kind);
        ui.set_data_locked(locked.is_some());
        ui.set_data_fills(data.fills);
        ui.set_data_shape(rows(&data.entries));
        ui.set_data_page(rows(&self.session.page_data(self.page).entries));
        ui.set_data_unreadable(file.is_none());
        ui.set_data_file(rows(&file.unwrap_or_default()));
        ui.set_data_problem(Default::default());
        ui.set_data_go(-1);
        ui.set_data_tab(i32::from(kind == 0));
        ui.set_data_open(true);
    }

    /// Use the lists of the window, as one step to undo. When one cannot be
    /// used, nothing changes, and the window shows it and says why.
    pub(super) fn apply_data(&mut self, ui: &EditorWindow) -> std::result::Result<(), String> {
        let page = self.page;
        let cell = self.data_cell().filter(|_| ui.get_data_kind() > 0);
        let cell = cell.and_then(|(id, _)| Some((id, self.session.cell_data(page, id)?)));
        let cell = cell.map(|(id, old)| {
            let entries = entries(&ui.get_data_shape(), &old.entries);
            let fills = ui.get_data_fills();
            (id, CellData { fills, entries })
        });
        if let Some((id, data)) = &cell {
            let old = self.session.cell_data(page, *id).unwrap_or_default();
            if data.entries.iter().any(|entry| {
                entry.0 == "link"
                    && !entry.1.is_empty()
                    && !old.entries.contains(entry)
                    && links::preview(
                        &entry.1,
                        self.current_file
                            .as_deref()
                            .or(Some(Path::new("drawing.drawio"))),
                    )
                    .is_none()
            }) {
                return Err(if ui.get_rtl() {
                    "تحقّق من عنوان الرابط أو نوع الملف."
                } else {
                    "Check the link address or file type."
                }
                .into());
            }
        }
        let own = self.session.page_data(page);
        let own = CellData {
            entries: entries(&ui.get_data_page(), &own.entries),
            ..own
        };
        let file = self.session.file_data();
        let file = file.map(|old| entries(&ui.get_data_file(), &old));
        // File data can contain private names and values. Trace only the count.
        let file_entries = file.as_ref().map(Vec::len);
        let change = DataChange {
            cell,
            page: Some(own),
            file,
        };
        let before = self.session.clone();
        let done = self.session.set_data(page, change.clone());
        let Err(error) = done.and_then(|changed| {
            self.sync(ui)?;
            tracing::debug!(changed, ?file_entries, "applied data");
            Ok(())
        }) else {
            return Ok(());
        };
        // Only the validation category is safe to log, never the underlying error.
        tracing::debug!(reason = ?error.downcast_ref::<BadData>(), "data not applied");
        self.session = before;
        let _ = self.sync(ui);
        let rtl = ui.get_rtl();
        let Some(bad) = error.downcast_ref::<BadData>() else {
            return Err(if rtl {
                "تعذّر حفظ البيانات. لم يتغيّر شيء."
            } else {
                "Could not save the data. Nothing was changed."
            }
            .into());
        };
        self.show_problem(ui, change, bad);
        Err(problem(bad, rtl))
    }

    /// Go to the list and the row that cannot be used.
    fn show_problem(&self, ui: &EditorWindow, change: DataChange, bad: &BadData) {
        let none = DataChange::default;
        let parts = [
            DataChange {
                cell: change.cell,
                ..none()
            },
            DataChange {
                page: change.page,
                ..none()
            },
            DataChange {
                file: change.file,
                ..none()
            },
        ];
        let wrong = |part: &DataChange| {
            let tried = self.session.clone().set_data(self.page, part.clone());
            tried.is_err()
        };
        let Some(tab) = parts.iter().position(wrong) else {
            return;
        };
        let tab = tab as i32;
        ui.set_data_tab(tab);
        let (BadData::Name(name)
        | BadData::Reserved(name)
        | BadData::Twice(name)
        | BadData::Value(name)) = bad
        else {
            // The keys go on in the list that is shown now.
            ui.set_data_go(0);
            return;
        };
        let rows: Vec<_> = list(ui, tab).iter().collect();
        let wrong = |row: &DataRow| {
            let blank = row.name.trim().is_empty() && row.value.is_empty();
            !blank && (row.name == name.as_str() || row.name.trim() == name)
        };
        if let Some(row) = rows.iter().rposition(wrong) {
            ui.set_data_go(row as i32);
        }
    }
}

impl Editor {
    pub(super) fn tag_action(&mut self, ui: &EditorWindow, op: i32, tag: &str) -> Result<()> {
        let ids = || {
            self.cursor
                .nodes
                .iter()
                .copied()
                .chain(self.chosen())
                .collect::<Vec<_>>()
        };
        match op {
            1 | 2 => {
                let selected = ids();
                self.session
                    .assign_tag(self.page, &selected, tag, op == 1)?;
            }
            3 | 4 => {
                self.session.filter_tag(self.page, tag, op == 3)?;
                self.cursor = Cursor::default();
            }
            5 | 6 => {
                let before = ids();
                let found: std::collections::HashSet<_> = self
                    .active()
                    .tagged_cells()
                    .filter(|(_, s)| s.split_whitespace().any(|t| t == tag))
                    .map(|(id, _)| id)
                    .collect();
                if op == 5 {
                    self.cursor = Cursor {
                        nodes: self
                            .active()
                            .selectable()
                            .into_iter()
                            .filter(|id| found.contains(id))
                            .collect(),
                        ..Default::default()
                    };
                } else {
                    let lines = self.active().open_lines();
                    self.choose(lines.into_iter().filter(|id| found.contains(id)));
                }
                let after = self
                    .cursor
                    .nodes
                    .iter()
                    .copied()
                    .chain(self.chosen())
                    .collect();
                self.session.record_tag_selection(self.page, before, after);
            }
            _ => {}
        }
        let selected: std::collections::HashSet<_> = self
            .cursor
            .nodes
            .iter()
            .copied()
            .chain(self.chosen())
            .collect();
        ui.set_tag_selection(!selected.is_empty());
        let page = self.active();
        let mut rows = std::collections::BTreeMap::<&str, bool>::new();
        for (index, source) in self.session.pages().iter().enumerate() {
            for (id, s) in source.tagged_cells() {
                for name in s.split_whitespace() {
                    *rows.entry(name).or_default() |= index == self.page && selected.contains(&id);
                }
            }
        }
        for name in page.hidden_tags() {
            rows.entry(name).or_default();
        }
        ui.set_tag_rows(model(rows.into_iter().map(|(name, on)| {
            let status = match (ui.get_rtl(), on, page.hidden_tags().contains(name)) {
                (true, true, true) => "محدد · مخفي",
                (true, true, false) => "محدد",
                (true, false, true) => "مخفي",
                (false, true, true) => "Selected · Hidden",
                (false, true, false) => "Selected",
                (false, false, true) => "Hidden",
                _ => "",
            };
            DataRow {
                name: name.into(),
                value: status.into(),
            }
        })));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_begins_where_its_first_letter_belongs() {
        for (text, begins) in [
            ("owner", -1),
            ("المالك", 1),
            ("2027 عمّان", 1),
            ("10.0.0.1", 0),
            ("", 0),
        ] {
            assert_eq!(side(text), begins, "{text}");
        }
    }

    #[test]
    fn empty_rows_and_spaces_are_left_out_but_not_those_of_the_file() {
        let pair = |n: &str, v: &str| (n.to_owned(), v.to_owned());
        let old = [pair(" odd ", "1"), pair("", "")];
        let shown = [
            pair(" odd ", "1"),
            pair("", ""),
            pair(" owner ", " Sara "),
            pair(" ", "lost?"),
        ];
        let read = entries(&rows(&shown), &old);
        let wanted = [
            pair(" odd ", "1"),
            pair("", ""),
            pair("owner", " Sara "),
            pair("", "lost?"),
        ];
        assert_eq!(read, wanted);
        assert!(entries(&rows(&shown[1..2]), &[]).is_empty());
    }

    #[test]
    fn the_clock_reads_like_a_date_and_a_time() {
        let now = now();
        assert_eq!(now.both, format!("{} {}", now.date, now.time));
        let shape = |text: &str| text.replace(|c: char| c.is_ascii_digit(), "0");
        assert_eq!(
            (shape(&now.date), shape(&now.time)),
            ("0000-00-00".into(), "00:00".into())
        );
    }
}
