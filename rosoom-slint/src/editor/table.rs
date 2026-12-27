// SPDX-License-Identifier: MPL-2.0
//! Tables by hand: which part a click picks, the keys inside a table, writing
//! in a cell, and the commands for rows.
use super::*;
use rosoom_core::edit::{TableEdit, TablePart, TableText, new_table_size};

impl Editor {
    fn part(&self, id: u64) -> Option<TablePart> {
        self.active().table_part(id)
    }

    /// The part of a table or list that is selected alone.
    fn chosen_part(&self) -> Option<(u64, TablePart)> {
        match self.cursor.nodes[..] {
            [id] if self.cursor.edge.is_none() => Some((id, self.part(id)?)),
            _ => None,
        }
    }

    /// A row of a table is connected at its two ends only.
    pub(super) fn is_row(&self, id: u64) -> bool {
        self.part(id).is_some_and(|p| p.row == Some(id))
    }

    /// One cell is selected. Nothing for connecting then covers its neighbors.
    pub(super) fn in_cell(&self) -> bool {
        self.chosen_part().is_some_and(|(_, p)| p.cell.is_some())
    }

    /// Tables place their rows and cells and pools their lanes, so nothing else
    /// can.
    pub(super) fn is_placed(&self) -> bool {
        self.chosen_part().is_some_and(|(_, p)| p.row.is_some())
            || self.chosen_lane().is_some_and(|(_, p)| p.lane.is_some())
    }

    /// The row to go on with when the selected one goes.
    pub(super) fn next_row(&self) -> Option<u64> {
        let (id, part) = self.chosen_part()?;
        let rows = self.active().table_rows(part.table);
        let at = rows.iter().position(|v| *v == id)?;
        let near = rows.get(at + 1).or(at.checked_sub(1).map(|i| &rows[i]));
        Some(near.copied().unwrap_or(part.table))
    }

    /// Paste in the selected part of a table, if the copy fits there.
    pub(super) fn paste_in_part(&mut self, copied: &DiagramPage) -> Result<bool> {
        let Some((id, _)) = self.chosen_part() else {
            return Ok(false);
        };
        if self.in_cell()
            && let [n] = copied.nodes.as_slice()
            && copied.edges.is_empty()
            && n.kind == NodeKind::TextBox
            && n.label.contains(['\t', '\n'])
        {
            self.session
                .edit_table(self.page, id, TableEdit::Paste(&n.label), self.rtl)?;
            return Ok(true);
        }
        let made = self.session.paste_in_table(self.page, id, copied)?;
        if let Some(id) = made {
            self.cursor = Cursor {
                nodes: vec![id],
                ..Default::default()
            };
        }
        Ok(made.is_some())
    }

    /// Alt and a drag copy the row to where it is let go.
    pub(super) fn drop_copy(&mut self, dy: f32) -> Result<bool> {
        let Some((id, _)) = self.chosen_part().filter(|(_, p)| p.row.is_some()) else {
            return Ok(false);
        };
        let row = self.session.copy_table_row(self.page, id, dy)?;
        self.cursor.nodes = vec![row];
        Ok(true)
    }

    fn parent_group(&self, id: u64) -> Option<u64> {
        let parent = self.shape(self.shape(id)?.group_id?)?;
        (parent.group && !parent.locked && self.active().layers[parent.layer].editable())
            .then_some(parent.id)
    }

    /// Walk back from a table to the child immediately inside the chosen group.
    fn toward_table(&self, group: u64, mut child: u64) -> Option<u64> {
        // Match the depth limit in DiagramPage::group_root.
        for _ in 0..64 {
            let parent = self.parent_group(child)?;
            if parent == group {
                return Some(child);
            }
            child = parent;
        }
        None
    }

    fn chosen_group(&self) -> Option<u64> {
        match self.cursor.nodes[..] {
            [id] if self.cursor.edge.is_none() && self.shape(id)?.group => Some(id),
            _ => None,
        }
    }

    fn first_table_step(&self, group: u64) -> Option<u64> {
        let page = self.active();
        page.visible_tables()
            .filter(|n| n.group_id.is_some() && !n.locked && page.layers[n.layer].editable())
            .find_map(|n| self.toward_table(group, n.id))
    }

    /// What a press on this shape selects, and what a click without a drag goes
    /// on to: first the table, then the row, then the cell.
    pub(super) fn table_pick(&self, hit: u64, shift: bool) -> (u64, Option<u64>) {
        if let Some(picked) = self.pool_pick(hit, shift) {
            return picked;
        }
        let page = self.active();
        let Some(part) = self.part(hit) else {
            return (page.group_root(hit), None);
        };
        let whole = page.group_root(part.table);
        if shift {
            return (whole, None);
        }
        if let Some(group) = self.chosen_group()
            && let Some(child) = self.toward_table(group, part.table)
        {
            tracing::trace!(
                input = "click",
                nested = child != part.table,
                "enter grouped table"
            );
            return (group, Some(child));
        }
        let Some(row) = part.row else {
            // Clicking the title while inside the table stays at table level.
            if self
                .chosen_part()
                .is_some_and(|(_, p)| p.table == part.table)
            {
                return (part.table, None);
            }
            return (whole, None);
        };
        match self.chosen_part() {
            Some((id, _)) if id == part.table => (id, Some(row)),
            Some((id, now)) if now.table == part.table => match (now.row, now.cell) {
                (Some(r), None) if r == row => (id, part.cell),
                (Some(_), None) => (row, None),
                _ => (part.cell.unwrap_or(row), None),
            },
            _ => (whole, None),
        }
    }

    /// Write in the cell under a double click.
    pub(super) fn cell_double(&mut self, p: Point) -> bool {
        let Some(hit) = self.session.hit_test_node(self.page, p.0, p.1) else {
            return false;
        };
        self.write_cell(hit, None)
    }

    /// Keys on a selected cell write in it.
    pub(super) fn type_in_cell(&mut self, first: Option<String>) -> bool {
        self.chosen_part()
            .is_some_and(|(id, _)| self.write_cell(id, first))
    }

    /// Can text be written right into this one: a cell, or a row without cells?
    fn takes_text(&self, id: u64) -> bool {
        self.part(id).is_some_and(|p| {
            p.cell.is_some() || p.row.is_some() && self.active().table_cells(id).is_empty()
        })
    }

    fn write_cell(&mut self, id: u64, first: Option<String>) -> bool {
        if !self.takes_text(id) {
            return false;
        }
        let Some(n) = self.active().nodes.iter().find(|n| n.id == id) else {
            return false;
        };
        let typing = label::Typing::in_cell(n, first);
        self.cursor = Cursor {
            nodes: vec![id],
            typing: Some(typing),
            ..Default::default()
        };
        true
    }

    /// Every place for text in a table, in reading order.
    fn places(&self, table: u64, rtl: bool) -> Vec<u64> {
        let page = self.active();
        let mut list = Vec::new();
        for row in page.table_rows(table) {
            let mut cells = page.table_cells(row);
            if rtl {
                cells.reverse();
            }
            if cells.is_empty() {
                list.push(row);
            }
            list.extend(cells);
        }
        list
    }

    /// A key inside a table. None when the key is not about the table.
    pub(super) fn table_key(&mut self, key: Nav, rtl: bool) -> Result<Option<bool>> {
        if key == Nav::Accept
            && let Some(group) = self.chosen_group()
            && let Some(child) = self.first_table_step(group)
        {
            tracing::trace!(input = "enter", "enter grouped table");
            self.cursor = Cursor {
                nodes: vec![child],
                ..Default::default()
            };
            return Ok(Some(true));
        }
        let Some((id, part)) = self.chosen_part() else {
            return Ok(None);
        };
        // Enter at the last level edits the cell or a list row in place.
        if key == Nav::Accept && self.write_cell(id, None) {
            tracing::trace!(list_row = part.cell.is_none(), "edit table selection");
            return Ok(Some(true));
        }
        let page = self.active();
        let rtl = page.table_rtl(part.table, rtl);
        let step = |list: &[u64], by: isize| {
            let at = list.iter().position(|v| *v == id)?;
            list.get(at.checked_add_signed(by)?).copied()
        };
        let next = match (key, part.row, part.cell) {
            (Nav::Accept, None, _) if self.is_shut(id) => None,
            (Nav::Accept, None, _) => page.table_rows(id).first().copied(),
            (Nav::Accept, Some(_), None) => {
                let mut cells = page.table_cells(id);
                if rtl {
                    cells.reverse();
                }
                cells.first().copied()
            }
            (Nav::Next | Nav::Previous, Some(_), cell) => {
                let list = if cell.is_some() {
                    self.places(part.table, rtl)
                } else {
                    page.table_rows(part.table)
                };
                let by = if key == Nav::Next { 1 } else { -1 };
                let next = step(&list, by);
                if next.is_none() {
                    // On to what comes before or after the table.
                    self.cursor.nodes = vec![page.group_root(part.table)];
                    if key == Nav::Previous {
                        return Ok(Some(true));
                    }
                    return Ok(None);
                }
                next
            }
            (Nav::Up | Nav::Down, Some(row), None) => {
                self.session
                    .nudge_table_row(self.page, row, key == Nav::Down)?;
                return Ok(Some(true));
            }
            (Nav::Left | Nav::Right, Some(_), None) => return Ok(Some(true)),
            (Nav::Left | Nav::Right, Some(row), Some(_)) => {
                let by = if key == Nav::Right { 1 } else { -1 };
                step(&page.table_cells(row), by).or(Some(id))
            }
            (Nav::Up | Nav::Down, Some(row), Some(_)) => {
                let rows = page.table_rows(part.table);
                let x = self.shape(id).context("cell")?.bounds.center().0;
                let by = if key == Nav::Down { 1 } else { -1 };
                let other = rows
                    .iter()
                    .position(|v| *v == row)
                    .and_then(|at| rows.get(at.checked_add_signed(by)?));
                other
                    .and_then(|row| {
                        let cells = page.table_cells(*row);
                        cells
                            .iter()
                            .copied()
                            .find(|&cell| {
                                self.shape(cell)
                                    .is_some_and(|n| x < n.bounds.x + n.bounds.w)
                            })
                            .or_else(|| cells.last().copied())
                    })
                    .or(Some(id))
            }
            _ => None,
        };
        Ok(next.map(|id| {
            self.cursor = Cursor {
                nodes: vec![id],
                ..Default::default()
            };
            true
        }))
    }

    /// Escape retraces the steps through the table and its enclosing groups.
    pub(super) fn leave_part(&mut self) -> bool {
        let out = if let Some((id, part)) = self.chosen_part() {
            match (part.row, part.cell) {
                (Some(row), Some(_)) => Some(row),
                (Some(_), None) => Some(part.table),
                _ => self.parent_group(id),
            }
        } else {
            self.chosen_group().and_then(|id| self.parent_group(id))
        };
        let Some(out) = out else { return false };
        self.cursor.nodes = vec![out];
        true
    }

    pub(super) fn grid_command(&mut self, cmd: Command) -> Result<()> {
        let (id, _) = self.chosen_part().context("select a cell")?;
        let fill = match self.shape(id).and_then(|n| n.fill) {
            Some([207, 240, 250, 255]) => Some([254, 235, 179, 255]),
            Some([254, 235, 179, 255]) => Some([206, 244, 214, 255]),
            Some([206, 244, 214, 255]) => None,
            _ => Some([207, 240, 250, 255]),
        };
        let op = match cmd {
            Command::ColumnAdd => TableEdit::AddColumn,
            Command::ColumnRemove => TableEdit::RemoveColumn,
            Command::ColumnLeft => TableEdit::MoveLeft,
            Command::ColumnRight => TableEdit::MoveRight,
            Command::CellMerge => TableEdit::MergeNext,
            Command::CellSplit => TableEdit::Split,
            Command::RowHeader => TableEdit::Header,
            Command::RowFill => TableEdit::RowFill(fill),
            Command::ColumnFill => TableEdit::ColumnFill(fill),
            _ => unreachable!(),
        };
        let chosen = self.session.edit_table(self.page, id, op, self.rtl)?;
        self.cursor.nodes = vec![chosen];
        Ok(())
    }

    pub(super) fn row_command(&mut self, cmd: Command) -> Result<()> {
        if self.lane_command(cmd)? {
            return Ok(());
        }
        let (id, part) = self.chosen_part().context("select a table")?;
        let page = self.page;
        // Stay in the same column of the other row.
        let column = part
            .row
            .filter(|_| part.cell.is_some())
            .and_then(|row| self.active().table_cells(row).iter().position(|v| *v == id));
        let chosen = match cmd {
            Command::RowSort => {
                self.session.sort_members(page, id)?;
                None
            }
            Command::RowAdd => Some(self.session.add_table_row(page, id, true, false)?),
            Command::RowRemove => {
                let row = part.row.context("select a row")?;
                let rows = self.active().table_rows(part.table);
                let at = rows.iter().position(|v| *v == row).context("row")?;
                self.session.remove_selection(page, &[row])?;
                let near = rows.get(at + 1).or(at.checked_sub(1).map(|i| &rows[i]));
                Some(near.copied().unwrap_or(part.table))
            }
            _ => {
                let row = part.row.context("select a row")?;
                self.session
                    .nudge_table_row(page, row, cmd == Command::RowDown)?;
                None
            }
        };
        tracing::debug!(operation = ?cmd, "edited table row");
        if let Some(row) = chosen {
            let cell = column.and_then(|i| self.active().table_cells(row).get(i).copied());
            self.cursor = Cursor {
                nodes: vec![cell.unwrap_or(row)],
                ..Default::default()
            };
        }
        Ok(())
    }

    /// Another row with the same words, for a row or one of its cells.
    pub(super) fn duplicate_row(&mut self) -> Result<Option<u64>> {
        match self.chosen_part() {
            Some((id, part)) if part.row.is_some() => self
                .session
                .add_table_row(self.page, id, true, true)
                .map(Some),
            _ => Ok(None),
        }
    }

    /// What the panel says about the selected part of a table.
    pub(super) fn table_selection(&self, s: &mut Selection) {
        let Some((id, part)) = self.chosen_part() else {
            return;
        };
        let rows = self.active().table_rows(part.table);
        s.table = if part.cell.is_some() {
            3
        } else if part.row.is_some() {
            2
        } else {
            1
        };
        s.can_sort_members =
            rows.len() > 1
                && !self.is_shut(part.table)
                && self.active().nodes.iter().any(|n| {
                    n.id == part.table && n.source_style.contains("childLayout=stackLayout")
                });
        s.can_add_row = !rows.is_empty() && !self.is_shut(part.table);
        s.writable = self.takes_text(id);
        if let Some(at) = part.row.and_then(|r| rows.iter().position(|v| *v == r)) {
            s.can_remove_row = rows.len() > 1;
            s.can_raise_row = at > 0;
            s.can_lower_row = at + 1 < rows.len();
            // They stay straight in their table, where it puts them.
            s.placed = true;
            s.can_flip = false;
            s.can_turn = false;
        }
    }

    /// The words of a row, one after the other.
    pub(super) fn row_words(&self, id: u64) -> Option<String> {
        self.part(id)?.row?;
        let page = self.active();
        let words: Vec<_> = page
            .table_cells(id)
            .into_iter()
            .filter_map(|c| page.nodes.iter().find(|n| n.id == c))
            .map(|n| n.label.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|t| !t.is_empty())
            .collect();
        (!words.is_empty()).then(|| words.join(" "))
    }

    pub(super) fn describe_part(&self, rtl: bool) -> Option<String> {
        let (id, part) = self.chosen_part()?;
        let page = self.active();
        let words = |id: u64| {
            let n = page.nodes.iter().find(|n| n.id == id)?;
            let label = n.label.split_whitespace().collect::<Vec<_>>().join(" ");
            let text = if label.is_empty() {
                self.row_words(id)
            } else {
                Some(label)
            };
            text.map(|t| format!(" «\u{2068}{t}\u{2069}»"))
        };
        let text = words(id).unwrap_or_else(|| (if rtl { "، فارغ" } else { ", empty" }).into());
        let rows = page.table_rows(part.table);
        let count = rows.len();
        let Some(row) = part.row else {
            let name = words(id).unwrap_or_default();
            if let Some(role) = page
                .nodes
                .iter()
                .find(|n| n.id == id)
                .and_then(|n| rosoom_core::shapes::entry(&n.source_style))
                .filter(|e| e.group == "UML")
            {
                return Some(if rtl {
                    format!("{}{name}، عدد الأعضاء: {count}", role.ar)
                } else {
                    format!("{}{name}, members: {count}", role.en)
                });
            }
            return Some(if rtl {
                format!("جدول{name}، عدد الصفوف: {count}")
            } else {
                format!("Table{name}, rows: {count}")
            });
        };
        let at = rows.iter().position(|v| *v == row)? + 1;
        if part.cell.is_none() {
            return Some(if rtl {
                format!("الصف {at} من {count}{text}")
            } else {
                format!("Row {at} of {count}{text}")
            });
        }
        let mut cells = page.table_cells(row);
        if page.table_rtl(part.table, rtl) {
            cells.reverse();
        }
        let column = cells.iter().position(|v| *v == id)? + 1;
        let mut text = text;
        if self.shape(row)?.source_style.contains("rosoomHeader=1;") {
            text.push_str(if rtl {
                "، صف العناوين"
            } else {
                ", header row"
            });
        }
        if self.shape(id)?.source_style.contains("rosoomSplit=") {
            text.push_str(if rtl {
                "، خلية مدمجة"
            } else {
                ", merged cell"
            });
        }
        Some(if rtl {
            format!("الصف {at}، العمود {column}{text}")
        } else {
            format!("Row {at}, column {column}{text}")
        })
    }

    /// Put a new table with a few rows around the middle of this box.
    pub(super) fn place_table(&mut self, ui: &EditorWindow, b: Box2) -> Result<u64> {
        let rtl = ui.get_rtl();
        let rows = [
            ["PK", "id", "integer"],
            ["", "name", "text"],
            ["", "created_at", "date"],
        ];
        let (w, h) = new_table_size(rows.len());
        let (x, y) = b.center();
        self.session.insert_table(
            self.page,
            ui.get_layer() as usize,
            (x - w / 2., y - h / 2.),
            &TableText {
                title: if rtl { "جدول" } else { "Table" },
                rows: &rows,
                rtl,
            },
        )
    }
}
