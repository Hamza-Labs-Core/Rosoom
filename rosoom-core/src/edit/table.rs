// SPDX-License-Identifier: MPL-2.0
//! Tables and lists whose rows stand one below the other. The table keeps its
//! rows together: adding, removing, moving or resizing one places the others.
use super::*;
mod grid;
use crate::{Path, PathBuilder, PresetPathFill, Shape};
pub use grid::TableEdit;

/// How a shape places what is in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Holds {
    #[default]
    Loose,
    /// Rows with cells, and whether lines are drawn between them.
    Table { rows: bool, columns: bool },
    /// Rows without cells.
    List,
}

impl Holds {
    pub(crate) fn of(raw: &str) -> Self {
        match style_value(raw, "childLayout") {
            Some("tableLayout") => Self::Table {
                rows: style_value(raw, "rowLines") != Some("0"),
                columns: style_value(raw, "columnLines") != Some("0"),
            },
            Some("stackLayout") if style_value(raw, "horizontalStack") == Some("0") => Self::List,
            _ => Self::Loose,
        }
    }
}

/// Where a shape is in a table or a list. Only the table is there for the
/// table itself, and a list has no cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TablePart {
    pub table: u64,
    pub row: Option<u64>,
    pub cell: Option<u64>,
}

/// The words of a new table.
pub struct TableText<'a> {
    pub title: &'a str,
    /// Key, name and type of every row.
    pub rows: &'a [[&'a str; 3]],
    /// The key is on the right.
    pub rtl: bool,
}

const LEAST: f32 = 8.;
/// How far from a folded container a copy goes that has no place in it.
const BESIDE: f32 = 40.;
const ROW: f32 = 30.;
const COLUMNS: [f32; 3] = [44., 120., 96.];

/// The size of a new table with this many rows.
pub fn new_table_size(rows: usize) -> (f32, f32) {
    (COLUMNS.iter().sum(), ROW * (rows as f32 + 1.))
}

/// The lines between the rows and columns of a table: where one part ends and
/// another one follows.
pub(crate) fn lines_between(rows: &[(Box2, Vec<Box2>)], across: bool, down: bool) -> Option<Path> {
    let parts = || {
        rows.iter().flat_map(|(row, cells)| {
            if cells.is_empty() {
                std::slice::from_ref(row)
            } else {
                cells.as_slice()
            }
        })
    };
    let bottom = parts().map(|b| b.y + b.h).fold(f32::MIN, f32::max);
    let right = parts().map(|b| b.x + b.w).fold(f32::MIN, f32::max);
    let mut path = PathBuilder::new();
    let mut draw = |mut lines: Vec<(f32, f32, f32)>, across: bool| {
        lines.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut joined: Vec<(f32, f32, f32)> = Vec::new();
        for (at, from, to) in lines {
            match joined.last_mut() {
                Some(l) if (l.0 - at).abs() < 0.01 && from <= l.2 + 0.01 => l.2 = l.2.max(to),
                _ => joined.push((at, from, to)),
            }
        }
        for (at, from, to) in joined {
            if across {
                path.move_to(from, at);
                path.line_to(to, at);
            } else {
                path.move_to(at, from);
                path.line_to(at, to);
            }
        }
    };
    if across {
        let ends = parts().map(|b| (b.y + b.h, b.x, b.x + b.w));
        draw(ends.filter(|l| l.0 < bottom - 0.5).collect(), true);
    }
    if down {
        let ends = parts().map(|b| (b.x + b.w, b.y, b.y + b.h));
        draw(ends.filter(|l| l.0 < right - 0.5).collect(), false);
    }
    path.finish()
}

/// These lines as something to paint.
pub(crate) fn painted_lines(path: Path, color: Color, width: f32) -> Shape {
    Shape {
        role: PresetPathFill::None,
        rule: Default::default(),
        path,
        fill: None,
        stroke: Some(Stroke {
            color,
            width,
            ..Stroke::default()
        }),
    }
}

fn is_lane(n: &DiagramNode) -> bool {
    n.source_style.lanes() != lane::Lanes::None
}

fn is_row(n: &DiagramNode) -> bool {
    style_value(&n.source_style, "shape") == Some("tableRow")
}

fn is_cell(n: &DiagramNode) -> bool {
    style_value(&n.source_style, "shape") == Some("partialRectangle")
}

/// A row or a cell, which has no colour of its own at first.
pub(super) fn is_part(n: &DiagramNode) -> bool {
    is_row(n) || is_cell(n)
}

/// Lines meet the rows of a list only at the sides.
fn sideways(n: &DiagramNode) -> bool {
    style_value(&n.source_style, "portConstraint") == Some("eastwest")
}

impl DiagramNode {
    /// The line below the key and the line under its name are its own: a copy
    /// goes without them.
    fn plain(&mut self, row: bool) {
        let mut style = self.source_style.to_string();
        if row {
            set_style(&mut style, "rosoomHeader", None);
        }
        if row && style_value(&style, "bottom") == Some("1") {
            set_style(&mut style, "bottom", Some("0"));
        }
        let font = style_value(&style, "fontStyle").and_then(|v| v.parse::<u8>().ok());
        if font.is_some_and(|v| v & 4 != 0) {
            set_style(&mut style, "fontStyle", Some("0"));
            self.headline = false;
        }
        self.source_style = style.into();
    }

    fn holds(&self) -> Holds {
        self.source_style.holds()
    }

    pub(super) fn wipe(&mut self) {
        self.label.clear();
        self.html_label = None;
        self.runs = Default::default();
        self.lost_formatting = false;
        self.data = None;
        self.state = Default::default();
        self.locked = false;
    }

    /// Another size in the same place. Other shapes keep the outline they share.
    pub(super) fn sized(&mut self, b: Box2) {
        self.local_position = self.local_after_move(b, self.group_id);
        self.source_style = self.source_style.to_string().into();
        self.bounds = b;
    }
}

impl DiagramPage {
    /// The inner lines of every table, by the last shape in the table: they are
    /// painted over what is in it.
    pub(crate) fn table_lines(&self, hidden: &HashSet<u64>) -> HashMap<u64, Vec<Shape>> {
        let mut found = HashMap::new();
        let ruled = |n: &DiagramNode| {
            matches!(n.holds(), Holds::Table { rows, columns } if rows || columns)
                && n.stroke_width > 0.
        };
        if !self.nodes.iter().any(ruled) {
            return found;
        }
        let shown = || self.nodes.iter().filter(|n| !hidden.contains(&n.id));
        let parents: HashMap<_, _> = self.nodes.iter().map(|n| (n.id, n.group_id)).collect();
        let mut inside: HashMap<u64, Vec<&DiagramNode>> = HashMap::new();
        let mut last = HashMap::new();
        for n in shown() {
            if let Some(id) = n.group_id {
                inside.entry(id).or_default().push(n);
            }
            let mut holder = n.group_id;
            for _ in 0..64 {
                let Some(id) = holder else { break };
                last.insert(id, n.id);
                holder = parents.get(&id).copied().flatten();
            }
        }
        for n in shown().filter(|n| ruled(n)) {
            let Holds::Table { rows, columns } = n.holds() else {
                continue;
            };
            let boxes = |id| {
                let list = inside.get(&id).into_iter().flatten();
                list.map(|n| (n.id, n.bounds)).collect::<Vec<_>>()
            };
            let parts: Vec<_> = boxes(n.id)
                .into_iter()
                .map(|(id, b)| (b, boxes(id).into_iter().map(|(_, b)| b).collect()))
                .collect();
            if let Some(path) = lines_between(&parts, rows, columns) {
                let after = last.get(&n.id).copied().unwrap_or(n.id);
                let lines = painted_lines(path, n.stroke, n.stroke_width);
                found.entry(after).or_insert_with(Vec::new).push(lines);
            }
        }
        found
    }

    fn node(&self, id: u64) -> Option<&DiagramNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// How this shape places what is in it. Lanes in a pool are not rows: each
    /// holds shapes of its own, which stay where they are.
    fn holds(&self, n: &DiagramNode) -> Holds {
        let lane = |c: &DiagramNode| c.group_id == Some(n.id) && is_lane(c);
        match n.holds() {
            Holds::List if self.nodes.iter().any(lane) || self.is_empty_pool(n) => Holds::Loose,
            holds => holds,
        }
    }

    // For removal a nested list is also a row. A swimlane list can look
    // like a pool just because one of its rows is itself a swimlane.
    pub(super) fn list_parent(&self, id: u64) -> Option<u64> {
        let parent = self.node(self.node(id)?.group_id?)?;
        if parent.holds() != Holds::List {
            return None;
        }
        let rows = || self.nodes.iter().filter(|n| n.group_id == Some(parent.id));
        let list = self.holds(parent) == Holds::List
            || lane::is_list_style(&parent.source_style)
            || (rows().any(|n| !is_lane(n) && n.bounds.w >= parent.bounds.w - 1.)
                && rows()
                    .filter(|n| is_lane(n))
                    .all(|n| n.holds() == Holds::List));
        list.then_some(parent.id)
    }

    /// Visible tables and lists in page order, excluding pools.
    pub fn visible_tables(&self) -> impl Iterator<Item = &DiagramNode> {
        self.visible_nodes()
            .filter(|n| self.holds(n) != Holds::Loose)
    }

    /// The table or list a shape belongs to.
    pub fn table_part(&self, id: u64) -> Option<TablePart> {
        let n = self.node(id)?;
        let part = |table, row, cell| Some(TablePart { table, row, cell });
        if self.holds(n) != Holds::Loose {
            return part(id, None, None);
        }
        let row = self.node(n.group_id?)?;
        if self.holds(row) != Holds::Loose {
            return part(row.id, Some(id), None);
        }
        let table = self.node(row.group_id?)?;
        matches!(table.holds(), Holds::Table { .. })
            .then(|| part(table.id, Some(row.id), Some(id)))
            .flatten()
    }

    /// Is this a table or a pool, or part of one?
    pub(super) fn in_table(&self, n: &DiagramNode) -> bool {
        (n.group_id.is_some() || n.holds() != Holds::Loose || is_lane(n))
            && (self.table_part(n.id).is_some() || self.pool_part(n.id).is_some())
    }

    /// Is a row, a cell or a lane among these?
    pub(super) fn has_part(&self, ids: &[u64]) -> bool {
        let table = self.nodes.iter().any(|n| n.holds() != Holds::Loose);
        let lanes = self.all_lanes();
        ids.iter().any(|id| {
            lanes.contains(id) || table && self.table_part(*id).is_some_and(|p| p.row.is_some())
        })
    }

    /// Is a table, a list or a pool among these?
    pub fn has_table(&self, ids: &HashSet<u64>) -> bool {
        self.nodes.iter().any(|n| {
            ids.contains(&n.id)
                && (n.holds() != Holds::Loose && self.holds(n) != Holds::Loose
                    || is_lane(n) && self.pool_part(n.id).is_some())
        })
    }

    fn inside_by(&self, holder: u64, place: impl Fn(Box2) -> f32) -> Vec<u64> {
        let mut found: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| n.group_id == Some(holder))
            .collect();
        found.sort_by(|a, b| place(a.bounds).total_cmp(&place(b.bounds)));
        found.into_iter().map(|n| n.id).collect()
    }
    /// The rows of a table or list from top to bottom.
    pub fn table_rows(&self, table: u64) -> Vec<u64> {
        self.inside_by(table, |b| b.y)
    }
    /// The rows of a table that a line can go to by keyboard, if it is one.
    pub fn linkable_rows(&self, id: u64) -> Vec<u64> {
        match self.node(id).map(|n| self.holds(n)) {
            Some(Holds::Table { .. } | Holds::List) => self.table_rows(id),
            _ => Vec::new(),
        }
    }
    /// The cells of a row from left to right.
    pub fn table_cells(&self, row: u64) -> Vec<u64> {
        self.inside_by(row, |b| b.x)
    }

    /// Every row and cell of the tables and lists on this page.
    pub fn table_insides(&self) -> HashSet<u64> {
        let holders: HashMap<_, _> = self
            .nodes
            .iter()
            .filter(|n| n.holds() != Holds::Loose && self.holds(n) != Holds::Loose)
            .map(|n| (n.id, n.holds()))
            .collect();
        if holders.is_empty() {
            return HashSet::new();
        }
        let mut found = HashSet::new();
        let mut rows = HashSet::new();
        for n in &self.nodes {
            if let Some(holder) = n.group_id.and_then(|id| holders.get(&id)) {
                found.insert(n.id);
                if *holder != Holds::List {
                    rows.insert(n.id);
                }
            }
        }
        for n in &self.nodes {
            if n.group_id.is_some_and(|id| rows.contains(&id)) {
                found.insert(n.id);
            }
        }
        found
    }

    fn box_of(&self, id: u64) -> Result<Box2> {
        Ok(self.node(id).context("node not found")?.bounds)
    }

    /// The space between two rows of a list.
    fn row_gap(&self, table: u64) -> f32 {
        let list = self.node(table).filter(|n| n.holds() == Holds::List);
        list.and_then(|n| style_value(&n.source_style, "stackSpacing")?.parse().ok())
            .filter(|v: &f32| (0. ..=1000.).contains(v))
            .unwrap_or(0.)
    }

    /// The rows of this table one below the other, from this height on, in this
    /// order and with these heights. The table gets the height given for it.
    fn stacked(&self, table: u64, top: f32, rows: &[(u64, f32)], height: f32) -> Result<Self> {
        let at: HashMap<_, _> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        let gap = self.row_gap(table);
        let mut y = top;
        let mut moved = Vec::new();
        for (id, h) in rows {
            let i = *at.get(id).context("node not found")?;
            let mut b = self.nodes[i].bounds;
            if (b.y - y).abs() > 0.001 {
                b.y = y;
                moved.push((i, b));
            }
            y += h + gap;
        }
        let mut page = if moved.is_empty() {
            self.clone()
        } else {
            self.translated(&moved)?
        };
        let mut touched = Vec::new();
        for &(id, h) in rows {
            let row = page.nodes[at[&id]].bounds;
            if (row.h - h).abs() < 0.001 {
                continue;
            }
            let k = h / row.h;
            for cell in page.table_cells(id) {
                let n = &mut page.nodes[at[&cell]];
                let mut b = n.bounds;
                b.y = row.y + (b.y - row.y) * k;
                b.h *= k;
                validate_box(b)?;
                n.sized(b);
                touched.push(cell);
            }
            let n = &mut page.nodes[at[&id]];
            n.sized(Box2 { h, ..row });
            touched.push(id);
        }
        let n = &mut page.nodes[*at.get(&table).context("node not found")?];
        if (n.bounds.h - height).abs() > 0.001 {
            let b = Box2 {
                h: height,
                ..n.bounds
            };
            validate_box(b)?;
            n.sized(b);
            touched.push(table);
        }
        if !touched.is_empty() {
            page.settle(&touched);
        }
        Ok(page)
    }

    /// Every side of the table and of what is in it at its new place across.
    fn spread(&self, table: u64, place: impl Fn(f32) -> f32) -> Result<Self> {
        let rows = self.table_rows(table);
        let cells: Vec<_> = rows.iter().flat_map(|&id| self.table_cells(id)).collect();
        let parts = cells.iter().chain(&rows).chain([&table]).copied();
        self.with_sides(parts, &cells, |_, b| (place(b.x), place(b.x + b.w)))
    }

    /// These parts of tables with another left and right side.
    fn with_sides(
        &self,
        parts: impl Iterator<Item = u64>,
        cells: &[u64],
        sides: impl Fn(u64, Box2) -> (f32, f32),
    ) -> Result<Self> {
        let changed = |id: u64| {
            let i = self.nodes.iter().position(|n| n.id == id)?;
            let b = self.nodes[i].bounds;
            let (x, end) = sides(id, b);
            let next = Box2::new(x, b.y, end - x, b.h);
            (next != b).then_some((i, next))
        };
        let next: Vec<_> = parts.filter_map(changed).collect();
        for &(_, b) in &next {
            validate_box(b)?;
        }
        // A cell takes along what is in it. Rows and tables only get wider.
        let moved: Vec<_> = next
            .iter()
            .copied()
            .filter(|&(i, b)| cells.contains(&self.nodes[i].id) && b.x != self.nodes[i].bounds.x)
            .collect();
        let mut page = if moved.is_empty() {
            self.clone()
        } else {
            self.translated(&moved)?
        };
        let mut touched = Vec::new();
        for (i, b) in next {
            page.nodes[i].sized(b);
            touched.push(page.nodes[i].id);
        }
        if !touched.is_empty() {
            page.settle(&touched);
        }
        Ok(page)
    }

    /// A table, a row or a cell with another size, and all that goes with it.
    /// None for a table without rows, which is a shape like any other, and for a
    /// folded one: its rows keep the size they have when it is open.
    fn table_resized(&self, id: u64, next: Box2) -> Result<Option<Self>> {
        let Some(part) = self.table_part(id) else {
            return Ok(None);
        };
        let rows = self.table_rows(part.table);
        let (Some(&first), Some(old), Some(table)) =
            (rows.first(), self.node(id), self.node(part.table))
        else {
            return Ok(None);
        };
        if part.row.is_none() && table.state.folded() {
            return Ok(None);
        }
        let old = old.bounds;
        let is_list = table.holds() == Holds::List;
        let mut whole = table.bounds;
        let mut page = std::borrow::Cow::Borrowed(self);
        if part.row.is_none() && (next.x, next.y) != (old.x, old.y) {
            let i = self.nodes.iter().position(|n| n.id == id).context("node")?;
            whole = Box2 {
                x: next.x,
                y: next.y,
                ..whole
            };
            page = std::borrow::Cow::Owned(self.translated(&[(i, whole)])?);
        }
        let mut heights = Vec::new();
        for &row in &rows {
            heights.push((row, page.box_of(row)?.h));
        }
        let gap = self.row_gap(part.table);
        let top = page.box_of(first)?.y;
        let content = |rows: &[(u64, f32)]| -> f32 {
            rows.iter().map(|r| r.1).sum::<f32>() + gap * (rows.len() - 1) as f32
        };
        let before = content(&heights);
        let mut height = whole.h;
        if let Some(row) = part.row {
            // A cell ends where its row ends.
            let grown = next.h - old.h;
            for (id, h) in &mut heights {
                if *id == row {
                    *h = (*h + grown).max(LEAST);
                }
            }
            height += content(&heights) - before;
        } else if is_list {
            height = next.h.max(top - whole.y + before);
        } else {
            let room = (next.h - (whole.h - before)).max(LEAST * rows.len() as f32);
            for (_, h) in &mut heights {
                *h *= room / before;
            }
            height += content(&heights) - before;
        }
        let page = page.stacked(part.table, top, &heights, height)?;
        let grown = next.w - old.w;
        if grown == 0. || (part.row.is_some() && part.cell.is_none()) {
            return Ok(Some(page));
        }
        let left = whole.x;
        let ends = left + whole.w;
        let last = heights
            .iter()
            .flat_map(|r| page.table_cells(r.0))
            .filter_map(|id| Some(page.node(id)?.bounds))
            .filter(|b| b.x + b.w > ends - 0.5)
            .map(|b| b.w)
            .fold(f32::INFINITY, f32::min);
        let table = page.node(part.table).context("node")?;
        let narrowest = heights
            .iter()
            .filter_map(|r| Some(page.node(r.0)?.bounds))
            .map(|b| (b.x + b.w, b.w))
            .fold((ends, whole.w), |a, b| (a.0.min(b.0), a.1.min(b.1)));
        // From here on everything moves by the same amount.
        let edge = if part.cell.is_some() {
            Some((old.x + old.w, grown.max(LEAST - old.w)))
        } else if is_list {
            Some((narrowest.0, grown.max(LEAST - narrowest.1)))
        } else if style_value(&table.source_style, "resizeLast") == Some("1") && last + grown >= 20.
        {
            Some((ends, grown))
        } else {
            None
        };
        let k = next.w.max(LEAST) / whole.w;
        page.spread(part.table, |x| match edge {
            Some((edge, by)) if x > edge - 0.5 => x + by,
            Some(_) => x,
            None => left + (x - left) * k,
        })
        .map(Some)
    }

    /// This page with new rows at this place among the rows of the table. The
    /// shapes in `added` are the rows with what is in them.
    fn with_rows(
        &self,
        table: u64,
        place: usize,
        added: Vec<DiagramNode>,
        new: &[u64],
    ) -> Result<Self> {
        let rows = self.table_rows(table);
        let (first, before) = (*rows.first().context("no rows")?, place.checked_sub(1));
        let next_to = before.and_then(|i| rows.get(i)).copied().unwrap_or(first);
        let inside = self.below(vec![next_to]);
        let mine = |n: &DiagramNode| n.id == next_to || inside.contains(&n.id);
        let at = if before.is_some() {
            self.nodes.iter().rposition(mine).map(|i| i + 1)
        } else {
            self.nodes.iter().position(mine)
        };
        let at = at.context("row")?;
        let mut heights = Vec::new();
        for &id in &rows {
            heights.push((id, self.box_of(id)?.h));
        }
        let mut height = self.box_of(table)?.h;
        for (i, id) in new.iter().enumerate() {
            let row = added.iter().find(|n| n.id == *id).context("new row")?;
            heights.insert(place + i, (*id, row.bounds.h));
            height += row.bounds.h + self.row_gap(table);
        }
        let mut grown = self.clone();
        grown.nodes.splice(at..at, added);
        grown.stacked(table, self.box_of(first)?.y, &heights, height)
    }

    /// These loose rows in the table, with its columns.
    fn joined(&self, table: u64, like: u64, place: usize, new: &[u64]) -> Result<Self> {
        let mut inside = self.below(new.to_vec());
        inside.extend(new);
        let mut page = self.clone();
        let (mut added, rest): (Vec<_>, Vec<_>) =
            page.nodes.into_iter().partition(|n| inside.contains(&n.id));
        page.nodes = rest;
        for n in &mut added {
            let row = new.contains(&n.id);
            if row {
                n.group_id = Some(table);
            }
            n.local_position = None;
            if is_row(n) || is_cell(n) {
                n.plain(row);
            }
        }
        let page = page.with_rows(table, place, added, new)?;
        let mut wanted = HashMap::new();
        let mut cells = Vec::new();
        let columns = page.table_cells(like);
        for &row in new {
            for (id, &column) in page.table_cells(row).into_iter().zip(&columns) {
                wanted.insert(id, page.box_of(column)?);
                cells.push(id);
            }
            wanted.insert(row, page.box_of(like)?);
        }
        let parts = cells.iter().chain(new).copied();
        page.with_sides(parts, &cells, |id, b| {
            let b = wanted.get(&id).copied().unwrap_or(b);
            (b.x, b.x + b.w)
        })
    }

    /// Put the rows and what is in them in this order, also in the file. Any other
    /// shape that was in front of one of them stays in front of all.
    pub(super) fn sort_rows(&mut self, rows: &[u64]) {
        let mut owner = HashMap::new();
        for (i, &row) in rows.iter().enumerate() {
            owner.insert(row, i);
            owner.extend(self.below(vec![row]).into_iter().map(|id| (id, i)));
        }
        let mine = |n: &DiagramNode| owner.contains_key(&n.id);
        let Some(first) = self.nodes.iter().position(mine) else {
            return;
        };
        let (mut rows, others): (Vec<_>, Vec<_>) =
            self.nodes.split_off(first).into_iter().partition(mine);
        rows.sort_by_key(|n| owner[&n.id]);
        self.nodes.extend(rows);
        self.nodes.extend(others);
    }

    /// Which place a row takes when it is let go this much lower. It passes a
    /// row once it covers half of it.
    fn row_place(&self, part: TablePart, row: u64, dy: f32) -> Result<usize> {
        let b = self.box_of(row)?;
        let edge = if dy > 0. { b.y + b.h } else { b.y } + dy;
        let mut place = 0;
        for id in self.table_rows(part.table) {
            place += usize::from(id != row && self.box_of(id)?.center().1 < edge);
        }
        Ok(place)
    }
}

impl DiagramSession {
    fn part_of(&self, page: usize, id: u64) -> Result<(&DiagramPage, TablePart)> {
        let p = self.pages.get(page).context("page")?;
        let part = p.table_part(id).context("not in a table")?;
        let n = p.node(part.table).context("node not found")?;
        ensure!(!n.locked && p.layers[n.layer].editable(), "node is locked");
        ensure!(!n.state.folded(), "a folded table");
        Ok((p, part))
    }

    /// Paste beside a folded container, which has no place for it to be seen.
    /// Returns the last new shape.
    pub(super) fn paste_beside(
        &mut self,
        page: usize,
        holder: u64,
        source: &DiagramPage,
    ) -> Result<Option<u64>> {
        let holder = self.pages[page].node(holder).context("container")?;
        let (b, layer) = (holder.seen_bounds(), holder.layer);
        let from = source.nodes.first().context("empty selection")?.bounds;
        let (dx, dy) = (b.x + b.w + BESIDE - from.x, b.y - from.y);
        let made = self.paste_page(page, layer, source, dx, dy)?;
        Ok(made.last().copied())
    }

    /// Put a real table on the page: a title, and rows with a key, a name and a
    /// type that can be edited, added, removed and moved.
    pub fn insert_table(
        &mut self,
        page: usize,
        layer: usize,
        (x, y): (f32, f32),
        text: &TableText,
    ) -> Result<u64> {
        let (width, height) = new_table_size(text.rows.len());
        let ink = "strokeColor=#06B6D4;strokeWidth=1.5;fontColor=#233952;fontSize=14;fontFamily=Alexandria;";
        let mut xml =
            String::from("<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/>");
        let mut cell = |id: &str, parent: &str, value: &str, style: &str, b: Box2| {
            xml.push_str(&format!("<mxCell id=\"{id}\" parent=\"{parent}\" value=\""));
            crate::write::escape_xml_attr(value, &mut xml);
            xml.push_str(&format!(
                "\" style=\"{style}{ink}\" vertex=\"1\"><mxGeometry x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" as=\"geometry\"/></mxCell>",
                b.x, b.y, b.w, b.h
            ));
        };
        cell(
            "t",
            "1",
            text.title,
            &format!(
                "shape=table;rosoomRtl={};startSize=30;container=1;collapsible=1;childLayout=tableLayout;fixedRows=1;rowLines=0;fontStyle=1;align=center;resizeLast=1;whiteSpace=wrap;fillColor=#FFFFFF;",
                u8::from(text.rtl)
            ),
            Box2::new(0., 0., width, height),
        );
        for (r, words) in text.rows.iter().enumerate() {
            let key = r == 0;
            let row = format!("r{r}");
            let style = format!(
                "shape=tableRow;horizontal=0;startSize=0;swimlaneHead=0;swimlaneBody=0;collapsible=0;dropTarget=0;points=[[0,0.5],[1,0.5]];portConstraint=eastwest;top=0;left=0;right=0;bottom={};fillColor=none;",
                u8::from(key)
            );
            let top = ROW * (r as f32 + 1.);
            cell(&row, "t", "", &style, Box2::new(0., top, width, ROW));
            let mut x = 0.;
            for c in 0..3 {
                let c = if text.rtl { 2 - c } else { c };
                let place = match (c, text.rtl) {
                    (0, _) => "align=center;",
                    (_, false) => "align=left;spacingLeft=6;",
                    (_, true) => "align=right;spacingRight=6;",
                };
                let font = match (c, key) {
                    (0, true) => 1,
                    (1, true) => 5,
                    _ => 0,
                };
                let style = format!(
                    "shape=partialRectangle;connectable=0;top=0;left=0;bottom=0;right=0;overflow=hidden;whiteSpace=wrap;fontStyle={font};{place}fillColor=none;"
                );
                cell(
                    &format!("c{r}-{c}"),
                    &row,
                    words[c],
                    &style,
                    Box2::new(x, 0., COLUMNS[c], ROW),
                );
                x += COLUMNS[c];
            }
        }
        xml.push_str("</root></mxGraphModel>");
        let made = Self::from_drawio(xml.as_bytes())?;
        let ids = self.paste_page(page, layer, &made.pages[0], x, y)?;
        ids.first().copied().context("empty table")
    }

    /// Add an empty row like this one, below or above it. For the table itself
    /// the row comes last. A copy has the words of this one. Returns the new row.
    pub fn add_table_row(&mut self, page: usize, id: u64, below: bool, copy: bool) -> Result<u64> {
        let (p, part) = self.part_of(page, id)?;
        let rows = p.table_rows(part.table);
        let like = part.row.or(rows.last().copied()).context("no rows")?;
        let place = rows.iter().position(|r| *r == like).context("no rows")?;
        let place = place + usize::from(below || part.row.is_none());
        self.new_row(page, part.table, like, place, copy)
    }

    /// Copy a row to where it is let go, this much lower. Returns the copy.
    pub fn copy_table_row(&mut self, page: usize, id: u64, dy: f32) -> Result<u64> {
        let (p, part) = self.part_of(page, id)?;
        let row = part.row.context("not a row")?;
        let b = p.box_of(row)?;
        let edge = if dy > 0. { b.y + b.h } else { b.y } + dy;
        let mut place = 0;
        // Unlike a row that moves, the first one keeps its place.
        for id in p.table_rows(part.table) {
            place += usize::from(p.box_of(id)?.center().1 < edge);
        }
        self.new_row(page, part.table, row, place, true)
    }

    fn new_row(
        &mut self,
        page: usize,
        table: u64,
        like: u64,
        place: usize,
        copy: bool,
    ) -> Result<u64> {
        let p = &self.pages[page];
        let cells = p.table_cells(like);
        let words = |id: &u64| p.node(*id).map_or(0, |n| n.label.len());
        let words = if copy {
            words(&like) + cells.iter().map(words).sum::<usize>()
        } else {
            0
        };
        let layer = p.node(like).context("row")?.layer;
        self.check_insert(page, layer, cells.len() + 1, words)?;
        let row = self.next_id;
        let mut next = row;
        let is_list = p.node(table).is_some_and(|n| n.holds() == Holds::List);
        let mut added = Vec::new();
        for &id in [like].iter().chain(&cells) {
            let mut n = p.node(id).context("node not found")?.clone();
            n.id = next;
            next = next.checked_add(1).context("id overflow")?;
            if id != like {
                n.group_id = Some(row);
            }
            n.local_position = None;
            if !copy {
                n.wipe();
            }
            // Underlined rows of a list are static members, and stay so.
            if !is_list {
                n.plain(id == like);
            }
            added.push(n);
        }
        let grown = p.with_rows(table, place, added, &[row])?;
        self.checkpoint();
        self.next_id = next;
        self.pages[page] = grown;
        Ok(row)
    }

    /// Paste copied rows below the selected one, or at the end of the selected
    /// table. Copied text goes in the selected cell. None when the copy does not
    /// fit there: then it is a shape like any other. Returns what to select.
    pub fn paste_in_table(
        &mut self,
        page: usize,
        id: u64,
        source: &DiagramPage,
    ) -> Result<Option<u64>> {
        let Some(p) = self.pages.get(page).filter(|p| p.table_part(id).is_some()) else {
            return Ok(None);
        };
        ensure!(!source.hides_a_label(), Refusal::BareLabel);
        let part = p.table_part(id).context("not in a table")?;
        let rows = p.table_rows(part.table);
        let Some(like) = part.row.or(rows.last().copied()) else {
            return Ok(None);
        };
        let model = p.node(like).context("row")?;
        let mut roots = source.nodes.iter().filter(|n| n.group_id.is_none());
        let (Some(first), true) = (source.nodes.first(), source.edges.is_empty()) else {
            return Ok(None);
        };
        let text = source.nodes.len() == 1 && (first.kind == NodeKind::TextBox || is_cell(first));
        if part.cell.is_some() && text {
            self.part_of(page, id)?;
            let made = self.paste_page(page, model.layer, source, 0., 0.)?;
            let nodes = &mut self.pages[page].nodes;
            let at = nodes.iter().position(|n| made.contains(&n.id));
            let words = nodes.remove(at.context("pasted text")?);
            let cell = nodes.iter_mut().find(|n| n.id == id).context("cell")?;
            cell.label = words.label;
            cell.html_label = words.html_label;
            cell.runs = words.runs;
            cell.lost_formatting = words.lost_formatting;
            cell.html_edited = true;
            return Ok(Some(id));
        }
        let columns = p.table_cells(like).len();
        let is_table = p.node(part.table).is_some_and(|n| n.holds() != Holds::List);
        let fits = |n: &DiagramNode| {
            if is_table {
                is_row(n) && source.table_cells(n.id).len() == columns
            } else {
                !is_row(n)
                    && (n.kind == NodeKind::TextBox && model.kind == NodeKind::TextBox
                        || sideways(n) && sideways(model))
            }
        };
        if !roots.all(fits) {
            return Ok(None);
        }
        if p.node(part.table).is_some_and(|n| n.state.folded()) {
            return self.paste_beside(page, part.table, source);
        }
        self.part_of(page, id)?;
        let place = rows.iter().position(|r| *r == like).context("row")? + 1;
        let (layer, to) = (model.layer, model.bounds);
        let from = first.bounds;
        let made = self.paste_page(page, layer, source, to.x - from.x, to.y - from.y)?;
        let joined = self.pages[page].joined(part.table, like, place, &made);
        match joined {
            Ok(next) => self.pages[page] = next,
            Err(e) => {
                self.undo();
                return Err(e);
            }
        }
        Ok(made.last().copied())
    }

    /// Stable, case-insensitive member order. A separator in an imported
    /// list stays between its original compartments.
    pub fn sort_members(&mut self, page: usize, id: u64) -> Result<bool> {
        let (p, part) = self.part_of(page, id)?;
        let table = p.node(part.table).context("class")?;
        ensure!(p.holds(table) == Holds::List, "select a list");
        let mut rows = p.table_rows(part.table);
        let original = rows.clone();
        let members: HashMap<_, _> = p
            .nodes
            .iter()
            .filter(|n| n.group_id == Some(part.table))
            .map(|n| (n.id, n))
            .collect();
        ensure!(members.values().all(|n| !n.locked), "locked member");
        for section in rows.split_mut(|id| crate::shapes::key(&members[id].source_style) == "line")
        {
            section.sort_by_cached_key(|id| {
                let label = members[id]
                    .label
                    .trim()
                    .trim_start_matches(['+', '-', '#', '~'])
                    .trim_start();
                (label.contains('('), label.to_lowercase())
            });
        }
        if rows == original {
            return Ok(false);
        }
        let heights: Vec<_> = rows.iter().map(|id| (*id, members[id].bounds.h)).collect();
        let mut next = p.stacked(
            part.table,
            members[&original[0]].bounds.y,
            &heights,
            table.bounds.h,
        )?;
        next.sort_rows(&rows);
        self.checkpoint();
        self.pages[page] = next;
        Ok(true)
    }

    /// Give a row another place among the rows. False when it is there already.
    pub fn move_table_row(&mut self, page: usize, id: u64, place: usize) -> Result<bool> {
        let (p, part) = self.part_of(page, id)?;
        let row = part.row.context("not a row")?;
        let mut rows = p.table_rows(part.table);
        let from = rows.iter().position(|r| *r == row).context("not a row")?;
        let place = place.min(rows.len() - 1);
        if from == place {
            return Ok(false);
        }
        let top = p.box_of(rows[0])?.y;
        rows.remove(from);
        rows.insert(place, row);
        let mut heights = Vec::new();
        for &id in &rows {
            heights.push((id, p.box_of(id)?.h));
        }
        let mut next = p.stacked(part.table, top, &heights, p.box_of(part.table)?.h)?;
        next.sort_rows(&rows);
        self.checkpoint();
        self.pages[page] = next;
        Ok(true)
    }

    /// One place up or down. False at the end.
    pub fn nudge_table_row(&mut self, page: usize, id: u64, down: bool) -> Result<bool> {
        let (p, part) = self.part_of(page, id)?;
        let row = part.row.context("not a row")?;
        let rows = p.table_rows(part.table);
        let from = rows.iter().position(|r| *r == row).context("not a row")?;
        match if down {
            Some(from + 1)
        } else {
            from.checked_sub(1)
        } {
            Some(place) => self.move_table_row(page, row, place),
            None => Ok(false),
        }
    }

    /// Rows and cells stay in their table: a row that is dragged takes the place
    /// it is let go at. None when nothing of the selection is in a table.
    pub(super) fn drag_table_rows(
        &mut self,
        page: usize,
        ids: &[u64],
        dy: f32,
    ) -> Result<Option<Vec<u64>>> {
        let p = self.pages.get(page).context("page")?;
        if !p.nodes.iter().any(|n| n.holds() != Holds::Loose) {
            return Ok(None);
        }
        let mut kept = Vec::new();
        let mut dragged = Vec::new();
        for &id in ids {
            match p.table_part(id) {
                Some(part) if part.row.is_some() => dragged.push(part),
                _ => kept.push(id),
            }
        }
        if dragged.is_empty() {
            return Ok(None);
        }
        if let ([part], []) = (dragged.as_slice(), kept.as_slice())
            && let Some(row) = part.row
        {
            let place = p.row_place(*part, row, dy)?;
            self.move_table_row(page, row, place)?;
        }
        Ok(Some(kept))
    }

    pub(super) fn resize_table(&mut self, page: usize, id: u64, b: Box2) -> Result<bool> {
        let old = &self.pages[page];
        let Some(next) = old.table_resized(id, b)? else {
            return Ok(false);
        };
        // A row has no place or width of its own.
        if next
            .nodes
            .iter()
            .map(|n| n.bounds)
            .eq(old.nodes.iter().map(|n| n.bounds))
        {
            return Ok(true);
        }
        self.checkpoint();
        self.pages[page] = next;
        Ok(true)
    }

    /// Take a selection off the page. Rows close up behind a removed one and
    /// take their lines along: a loose end would point at the next row. A cell
    /// only loses its text, and a table keeps its last row, empty.
    pub(super) fn remove_with_rows(&mut self, page: usize, ids: &[u64]) -> Result<bool> {
        let p = self.pages.get(page).context("page")?;
        if !p.nodes.iter().any(|n| n.holds() != Holds::Loose) {
            return Ok(false);
        }
        let chosen: HashSet<_> = ids.iter().copied().collect();
        let mut gone = Vec::new();
        let mut wiped = Vec::new();
        let mut removed = Vec::new();
        let mut shorter: Vec<u64> = Vec::new();
        // Cut includes descendants in the selection. Only their outermost
        // selected list takes up space in a surviving stack.
        let lists = p
            .nodes
            .iter()
            .filter(|n| chosen.contains(&n.id) && n.holds() == Holds::List)
            .map(|n| n.id)
            .collect();
        let inside = p.below(lists);
        for &id in ids {
            if inside.contains(&id) {
                continue;
            }
            let part = p
                .list_parent(id)
                .map(|table| TablePart {
                    table,
                    row: Some(id),
                    cell: None,
                })
                .or_else(|| p.table_part(id));
            match part {
                Some(TablePart {
                    table,
                    row: Some(row),
                    cell,
                }) => {
                    if chosen.contains(&table) {
                        continue;
                    }
                    if cell.is_some() {
                        if !chosen.contains(&row) {
                            wiped.push(id);
                        }
                        continue;
                    }
                    removed.push(id);
                    let rows = p.table_rows(table);
                    let is_table = p.node(table).is_some_and(|n| n.holds() != Holds::List);
                    if is_table && rows[0] == id && rows.iter().all(|r| chosen.contains(r)) {
                        wiped.push(id);
                        wiped.extend(p.table_cells(id));
                    } else {
                        gone.push(id);
                    }
                    if !shorter.contains(&table) {
                        shorter.push(table);
                    }
                }
                _ => gone.push(id),
            }
        }
        if shorter.is_empty() && wiped.is_empty() {
            return Ok(false);
        }
        let locked = |id: &u64| {
            p.node(*id)
                .is_none_or(|n| n.locked || !p.layers[n.layer].editable())
        };
        ensure!(!wiped.iter().any(locked), "node is locked");
        let mut ends = p.below(removed.clone());
        ends.extend(removed);
        let mut lines = HashSet::new();
        for e in &p.edges {
            let on = |t: Option<(u64, Port)>| t.is_some_and(|(id, _)| ends.contains(&id));
            if !e.locked && (on(e.from_node) || on(e.to_node)) {
                ensure!(p.layers[e.layer].editable(), "a line is locked");
                lines.insert(e.id);
            }
        }
        // Size each stack before its parent. Two removals in different
        // branches must contribute to the same outer layout exactly once.
        let mut levels = HashMap::new();
        for mut table in shorter {
            for level in 0..64 {
                let depth = levels.entry(table).or_insert(0);
                *depth = (*depth).max(level);
                let Some(parent) = p.list_parent(table) else {
                    break;
                };
                if chosen.contains(&parent) {
                    break;
                }
                table = parent;
            }
        }
        let mut order: Vec<_> = levels.into_iter().collect();
        order.sort_unstable_by_key(|&(table, level)| (level, table));
        let mut plans = Vec::new();
        let mut resized = HashMap::new();
        for (table, _) in order {
            let rows = p.table_rows(table);
            let gap = p.row_gap(table);
            let mut height = p.box_of(table)?.h;
            let mut kept = Vec::new();
            for &id in &rows {
                let h = p.box_of(id)?.h;
                if gone.contains(&id) {
                    height -= h + gap;
                } else {
                    let now = resized.get(&id).copied().unwrap_or(h);
                    height += now - h;
                    kept.push((id, now));
                }
            }
            let height = height.max(1.);
            resized.insert(table, height);
            plans.push((table, p.box_of(rows[0])?.y, kept, height));
        }
        let mut edits = std::collections::HashMap::new();
        for n in p
            .nodes
            .iter()
            .filter(|n| wiped.contains(&n.id) && !n.label.is_empty())
        {
            edits.insert(
                n.id,
                prepare_label(n.html_label.as_deref(), &n.label, String::new())?,
            );
        }
        if !gone.is_empty() {
            self.take_away(page, &gone)?;
        } else if !edits.is_empty() || !lines.is_empty() {
            self.checkpoint();
        } else {
            return Ok(true);
        }
        let p = &mut self.pages[page];
        p.edges.retain(|e| !lines.contains(&e.id));
        for n in &mut p.nodes {
            let Some(edit) = edits.remove(&n.id) else {
                continue;
            };
            n.html_edited = true;
            update_label(
                &mut n.label,
                &mut n.html_label,
                &mut n.runs,
                &mut n.lost_formatting,
                edit,
            );
        }
        for (table, top, rows, height) in plans {
            match self.pages[page].stacked(table, top, &rows, height) {
                Ok(next) => self.pages[page] = next,
                Err(e) => {
                    self.undo();
                    return Err(e);
                }
            }
        }
        Ok(true)
    }
}
