// SPDX-License-Identifier: MPL-2.0
//! Cell edits use draw.io's row children and their actual geometry. Build and
//! validate the replacement before publishing it as a single undo step.
use super::*;

#[derive(Clone, Copy, Debug)]
pub enum TableEdit<'a> {
    AddColumn,
    RemoveColumn,
    MoveLeft,
    MoveRight,
    MergeNext,
    Split,
    Header,
    RowFill(Option<Color>),
    ColumnFill(Option<Color>),
    Paste(&'a str),
}

impl DiagramPage {
    /// Older files have no direction of their own.
    pub fn table_rtl(&self, table: u64, fallback: bool) -> bool {
        match self
            .node(table)
            .and_then(|n| style_value(&n.source_style, "rosoomRtl"))
        {
            Some("1") => true,
            Some("0") => false,
            _ => fallback,
        }
    }
}

struct Row {
    node: DiagramNode,
    cells: Vec<DiagramNode>,
}

fn blank(template: &DiagramNode, next: &mut u64) -> Result<DiagramNode> {
    let mut n = template.clone();
    n.id = *next;
    *next = next.checked_add(1).context("id overflow")?;
    n.local_position = None;
    n.wipe();
    n.plain(false);
    Ok(n)
}

fn write_cell(cell: &mut DiagramNode, value: String) -> Result<()> {
    ensure!(value.len() <= MAX_LABEL_BYTES, "cell text too long");
    let edit = prepare_label(cell.html_label.as_deref(), &cell.label, value)?;
    cell.html_edited = true;
    update_label(
        &mut cell.label,
        &mut cell.html_label,
        &mut cell.runs,
        &mut cell.lost_formatting,
        edit,
    );
    Ok(())
}

fn mark(n: &mut DiagramNode, key: &str, value: Option<&str>) {
    let mut style = n.source_style.to_string();
    set_style(&mut style, key, value);
    n.source_style = style.into();
}

impl Row {
    fn merge(&mut self, at: usize, rtl: bool) -> Result<()> {
        let other = at
            .checked_add_signed(if rtl { -1 } else { 1 })
            .filter(|&i| i < self.cells.len())
            .context("no next cell")?;
        let neighbor = self.cells.remove(other);
        let cell = &mut self.cells[at.min(other)];
        ensure!(
            style_value(&cell.source_style, "rosoomSplit").is_none()
                && style_value(&neighbor.source_style, "rosoomSplit").is_none(),
            "split merged cells first"
        );
        let text = [cell.label.as_str(), neighbor.label.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        write_cell(cell, text)?;
        let width = cell.bounds.w + neighbor.bounds.w;
        let left = if rtl {
            neighbor.bounds.w
        } else {
            cell.bounds.w
        };
        mark(cell, "rosoomSplit", Some(&(left / width).to_string()));
        cell.bounds.w = width;
        Ok(())
    }

    fn split(&mut self, at: usize, rtl: bool, next: &mut u64) -> Result<()> {
        let cell = &mut self.cells[at];
        let fraction = style_value(&cell.source_style, "rosoomSplit")
            .and_then(|s| s.parse::<f32>().ok())
            .context("select a merged cell")?;
        let left = cell.bounds.w * fraction;
        let right = cell.bounds.w - left;
        ensure!(left > 0. && right > 0., "invalid cell widths");
        mark(cell, "rosoomSplit", None);
        let mut new = blank(cell, next)?;
        (cell.bounds.w, new.bounds.w) = if rtl { (right, left) } else { (left, right) };
        self.cells.insert(at + usize::from(!rtl), new);
        Ok(())
    }
}

fn paste(
    rows: &mut Vec<Row>,
    r: usize,
    c: usize,
    rtl: bool,
    text: &str,
    next: &mut u64,
    room: usize,
) -> Result<()> {
    let lines: Vec<_> = text.lines().take(room + 1).collect();
    let width = lines
        .iter()
        .map(|s| s.split('\t').count())
        .max()
        .context("empty clipboard")?;
    let start = if rtl { rows[r].cells.len() - 1 - c } else { c };
    let columns = rows[r].cells.len().max(start + width);
    let height = rows.len().max(r + lines.len());
    ensure!(
        height.saturating_mul(columns + 1) <= room,
        "page cell limit exceeded"
    );
    for row in rows.iter_mut() {
        if rtl {
            row.cells.reverse();
        }
        while row.cells.len() < columns {
            let cell = blank(row.cells.last().context("empty row")?, next)?;
            row.cells.push(cell);
        }
    }
    while rows.len() < height {
        let last = rows.last().context("empty table")?;
        let mut node = blank(&last.node, next)?;
        node.plain(true);
        let mut cells = Vec::new();
        for n in &last.cells {
            let mut cell = blank(n, next)?;
            cell.group_id = Some(node.id);
            cells.push(cell);
        }
        rows.push(Row { node, cells });
    }
    for (row, line) in rows[r..].iter_mut().zip(lines) {
        for (cell, word) in row.cells[start..].iter_mut().zip(line.split('\t')) {
            write_cell(cell, word.to_owned())?;
        }
    }
    if rtl {
        for row in rows {
            row.cells.reverse();
        }
    }
    Ok(())
}

impl DiagramSession {
    /// Return the cell to focus after the edit. Left and right are physical,
    /// while insertion, merging and spreadsheet paste follow reading order.
    pub fn edit_table(
        &mut self,
        page: usize,
        id: u64,
        op: TableEdit<'_>,
        fallback_rtl: bool,
    ) -> Result<u64> {
        use TableEdit::*;
        let (p, part) = self.part_of(page, id)?;
        let row = part.row.context("select a cell")?;
        let mut table = p.node(part.table).context("table")?.clone();
        let rtl = p.table_rtl(table.id, fallback_rtl);
        let mut rows = Vec::new();
        let mut old = HashSet::new();
        let mut children: HashMap<u64, Vec<&DiagramNode>> = HashMap::new();
        for n in &p.nodes {
            if let Some(parent) = n.group_id {
                children.entry(parent).or_default().push(n);
            }
        }
        let mut ordered = children.remove(&table.id).context("no rows")?;
        ordered.sort_by(|a, b| a.bounds.y.total_cmp(&b.bounds.y));
        for row_node in ordered {
            let node = row_node.clone();
            let mut cells: Vec<_> = children
                .remove(&node.id)
                .context("empty table row")?
                .into_iter()
                .cloned()
                .collect();
            cells.sort_by(|a, b| a.bounds.x.total_cmp(&b.bounds.x));
            for n in std::iter::once(&node).chain(&cells) {
                ensure!(
                    !n.locked && p.layers[n.layer].editable(),
                    "locked table part"
                );
                old.insert(n.id);
            }
            rows.push(Row { node, cells });
        }
        let r = rows.iter().position(|a| a.node.id == row).context("row")?;
        let c = rows[r]
            .cells
            .iter()
            .position(|n| n.id == id)
            .context("select a cell")?;
        let mut focus = id;
        let mut next = self.next_id;
        let mut delta = 0.;
        let mut growth: f32 = 0.;
        let aligned = rows.iter().all(|a| {
            a.cells.len() == rows[r].cells.len()
                && a.cells.iter().zip(&rows[r].cells).all(|(x, y)| {
                    (x.bounds.x - y.bounds.x).abs() < 0.01
                        && (x.bounds.w - y.bounds.w).abs() < 0.01
                        && style_value(&x.source_style, "rosoomSplit").is_none()
                })
        });
        match op {
            MergeNext => rows[r].merge(c, rtl)?,
            Split => rows[r].split(c, rtl, &mut next)?,
            RowFill(fill) => {
                for n in &mut rows[r].cells {
                    n.fill = fill;
                }
            }
            Header => {
                let on = style_value(&rows[r].node.source_style, "rosoomHeader") != Some("1");
                mark(&mut rows[r].node, "rosoomHeader", on.then_some("1"));
                for cell in &mut rows[r].cells {
                    cell.headline = on;
                    mark(cell, "fontStyle", Some(if on { "1" } else { "0" }));
                }
            }
            Paste(text) => {
                ensure!(aligned, "split merged cells before pasting");
                ensure!(text.len() <= MAX_SESSION_TEXT_BYTES, "clipboard too large");
                let room =
                    MAX_CELLS_PER_PAGE.saturating_sub(p.cells() - old.len() + p.layers.len() - 1);
                let before = rows.len();
                let width = rows[r].cells.len();
                paste(&mut rows, r, c, rtl, text, &mut next, room)?;
                growth = rows[before..]
                    .iter()
                    .map(|a| a.node.bounds.h + p.row_gap(table.id))
                    .sum();
                delta = (rows[r].cells.len() - width) as f32
                    * rows[r].cells[if rtl { 0 } else { width - 1 }].bounds.w;
            }
            _ => {
                ensure!(aligned, "split merged cells before editing columns");
                for a in &mut rows {
                    let cells = &mut a.cells;
                    match op {
                        AddColumn => {
                            let new = blank(&cells[c], &mut next)?;
                            delta = new.bounds.w;
                            if a.node.id == row {
                                focus = new.id;
                            }
                            cells.insert(c + usize::from(!rtl), new);
                        }
                        RemoveColumn => {
                            ensure!(cells.len() > 1, "keep one column");
                            delta = -cells.remove(c).bounds.w;
                            if a.node.id == row {
                                focus = cells[c.min(cells.len() - 1)].id;
                            }
                        }
                        MoveLeft | MoveRight => {
                            let by = if matches!(op, MoveLeft) { -1 } else { 1 };
                            let to = c
                                .checked_add_signed(by)
                                .filter(|&i| i < cells.len())
                                .context("edge of table")?;
                            cells.swap(c, to);
                        }
                        ColumnFill(fill) => cells[c].fill = fill,
                        _ => unreachable!(),
                    }
                }
            }
        }
        let mut replacement = Vec::new();
        let mut y = rows[0].node.bounds.y;
        let gap = p.row_gap(table.id);
        let shift = if rtl { -delta } else { 0. };
        table.sized(Box2 {
            x: table.bounds.x + shift,
            w: table.bounds.w + delta,
            h: table.bounds.h + growth,
            ..table.bounds
        });
        replacement.push(table);
        for mut a in rows {
            let b = a.node.bounds;
            let mut x = b.x + shift;
            a.node.sized(Box2 {
                x,
                y,
                w: b.w + delta,
                ..b
            });
            a.node.local_position = None;
            replacement.push(a.node);
            for mut cell in a.cells {
                cell.sized(Box2 {
                    x,
                    y,
                    ..cell.bounds
                });
                cell.local_position = None;
                x += cell.bounds.w;
                replacement.push(cell);
            }
            y += b.h + gap;
        }
        let mut changed = Vec::new();
        let mut bytes = 0usize;
        for n in &replacement {
            validate_box(n.bounds)?;
            bytes = bytes.saturating_add(n.label.len());
            changed.push(n.id);
        }
        old.insert(part.table);
        let previous: usize = p
            .nodes
            .iter()
            .filter(|n| old.contains(&n.id))
            .map(|n| n.label.len())
            .sum();
        self.check_insert(
            page,
            replacement[0].layer,
            replacement.len().saturating_sub(old.len()),
            bytes.saturating_sub(previous),
        )?;
        let kept: HashSet<_> = changed.iter().copied().collect();
        let removed = |i| old.contains(&i) && !kept.contains(&i);
        ensure!(
            !p.edges.iter().any(|e| [e.from_node, e.to_node]
                .into_iter()
                .flatten()
                .any(|(i, _)| removed(i))),
            "disconnect the cell first"
        );
        ensure!(
            !p.nodes
                .iter()
                .any(|n| !old.contains(&n.id) && n.group_id.is_some_and(|i| old.contains(&i))),
            "nested table contents"
        );
        let mut result = p.clone();
        let at = result
            .nodes
            .iter()
            .take_while(|n| !old.contains(&n.id))
            .count();
        result.nodes.retain(|n| !old.contains(&n.id));
        result.nodes.splice(at..at, replacement);
        result.settle(&changed);
        self.checkpoint();
        self.pages[page] = result;
        self.next_id = next;
        Ok(focus)
    }
}
