// SPDX-License-Identifier: MPL-2.0
//! Where the letters of a label are on the page, to write in a shape: the
//! place of the caret, of the selected words, and the letter under a point.
use super::*;
use nosos_text::{Affinity, Line};
use std::ops::Range;

type Point = (f32, f32);

/// A line as it is drawn, before the label and its shape are turned.
#[derive(Clone, Debug)]
struct Row {
    /// Its part of the text.
    text: Range<usize>,
    /// The last place for the caret: before the space where a line is broken.
    stop: usize,
    /// Where the text of its box starts.
    from: usize,
    left: f32,
    top: f32,
    height: f32,
    line: Line,
}

/// The caret as it is drawn. Where Arabic and English meet, one place in the
/// text has two on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub row: usize,
    /// The place in the text.
    pub at: usize,
    /// How many letters of the row are to the left of the caret.
    pub left: usize,
}

/// The drawn lines of the label of a shape.
#[derive(Clone, Debug, Default)]
pub struct LabelRows {
    rows: Vec<Row>,
    /// Turned around these points, one after the other.
    turns: Vec<(Point, f32)>,
}

impl Row {
    /// How far the caret is from the start of the line.
    fn x(&self, at: usize) -> f32 {
        let at = at.clamp(self.text.start, self.text.end) - self.from;
        let carets = &self.line.carets;
        let after = |c: &&nosos_text::Caret| c.byte == at && c.affinity == Affinity::Upstream;
        // Inside a letter of several bytes it is the start of that letter.
        let near = || {
            carets
                .iter()
                .filter(|c| c.byte <= at)
                .max_by_key(|c| c.byte)
        };
        let there = carets.iter().find(after);
        let there = there.or_else(|| carets.iter().find(|c| c.byte == at));
        there.or_else(near).map_or(0., |c| c.x)
    }

    /// How many letters are drawn in the row.
    fn letters(&self) -> usize {
        self.line.carets.len() / 2
    }

    /// The places at the left and at the right side of a letter, counted from
    /// the left. None for a line break and the space where a line is broken.
    fn letter(&self, letter: usize) -> Option<(usize, usize)> {
        let sides = self.line.carets.get(2 * letter..2 * letter + 2)?;
        let (a, b) = (self.from + sides[0].byte, self.from + sides[1].byte);
        let shown = a.min(b) >= self.text.start && a.max(b) <= self.stop;
        shown.then_some((a, b))
    }

    /// How far the caret is from the start of the line, with this many letters
    /// to its left.
    fn side(&self, left: usize) -> f32 {
        let carets = &self.line.carets;
        let before = left.checked_sub(1).filter(|i| self.letter(*i).is_some());
        let caret = before.and_then(|i| carets.get(2 * i + 1));
        let caret = caret.or_else(|| carets.get(2 * left)).or(carets.last());
        caret.map_or(0., |c| c.x)
    }

    fn bottom(&self) -> f32 {
        self.top + self.height
    }
}

/// Append a smooth quadratic Bezier wavy underline from `a` to `b` in page coordinates.
pub fn wave_line(a: Point, b: Point, size: f32, path: &mut String) {
    use std::fmt::Write as _;
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if len < 1.0 || !len.is_finite() {
        return;
    }
    let step = (size * 0.22).clamp(2.2, 5.5);
    let amp = (size * 0.10).clamp(1.0, 2.4);
    let count = ((len / step).round() as usize).max(1);
    let half = len / (count as f32);
    let (ux, uy) = (dx / len, dy / len);
    let (nx, ny) = (-uy, ux);
    let _ = write!(path, "M{:.2} {:.2}", a.0, a.1);
    for k in 0..count {
        let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
        let mid = (k as f32 + 0.5) * half;
        let end = (k as f32 + 1.0) * half;
        let cx = a.0 + ux * mid + nx * amp * sign;
        let cy = a.1 + uy * mid + ny * amp * sign;
        let ex = a.0 + ux * end;
        let ey = a.1 + uy * end;
        let _ = write!(path, "Q{cx:.2} {cy:.2} {ex:.2} {ey:.2}");
    }
}

impl LabelRows {
    fn turn_point(&self, p: Point) -> Point {
        self.turns
            .iter()
            .fold(p, |pt, &(around, angle)| rotate_point(pt, around, angle))
    }

    /// Append wavy spellcheck underline SVG path segments covering byte `range`.
    pub fn wave(&self, range: Range<usize>, path: &mut String) {
        for row in &self.rows {
            let start = range.start.max(row.text.start);
            let end = range.end.min(row.text.end);
            if start < end {
                let y = row.top + row.height * 0.88;
                let size = (row.height / 1.3).max(8.0);
                for x in row.line.selection(start - row.from..end - row.from) {
                    if x.end > x.start + 0.5 {
                        let a = self.turn_point((row.left + x.start, y));
                        let b = self.turn_point((row.left + x.end, y));
                        wave_line(a, b, size, path);
                    }
                }
            }
        }
    }

    /// Axis-aligned page bounding box around byte `range`, used to anchor `SpellCard`.
    pub fn word_area(&self, range: Range<usize>) -> Option<Box2> {
        let boxes = self
            .selection(range)
            .into_iter()
            .map(|(b, angle)| rotated_aabb(b, angle));
        boxes
            .reduce(|a, b| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                let (r, d) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
                Box2::new(x, y, r - x, d - y)
            })
            .or_else(|| (!self.rows.is_empty()).then(|| self.area()))
    }

    /// The row that a place in the text is in.
    fn row_of(&self, at: usize) -> Option<usize> {
        let after = self.rows.iter().rposition(|r| r.text.start <= at);
        after.or((!self.rows.is_empty()).then_some(0))
    }

    /// How many rows there are.
    pub fn count(&self) -> usize {
        self.rows.len()
    }

    /// The first and the last place for the caret in a row.
    pub fn range(&self, row: usize) -> Range<usize> {
        self.rows.get(row).map_or(0..0, |r| r.text.start..r.stop)
    }

    /// How many letters are drawn in a row.
    pub fn letters(&self, row: usize) -> usize {
        self.rows.get(row).map_or(0, Row::letters)
    }

    /// The places at the left and at the right side of a letter of a row,
    /// counted from the left. None for one that the caret passes.
    pub fn letter(&self, row: usize, letter: usize) -> Option<(usize, usize)> {
        self.rows.get(row)?.letter(letter)
    }

    fn turned(&self, b: Box2) -> (Box2, f32) {
        let center = self.turns.iter().fold(b.center(), |p, (around, angle)| {
            rotate_point(p, *around, *angle)
        });
        let angle = self.turns.iter().map(|(_, angle)| angle).sum();
        let (x, y) = (center.0 - b.w / 2., center.1 - b.h / 2.);
        (Box2::new(x, y, b.w, b.h), angle)
    }

    /// The caret at a place in the text: a box without a width, and its turn.
    pub fn caret(&self, at: usize) -> Option<(Box2, f32)> {
        let row = &self.rows[self.row_of(at)?];
        let b = Box2::new(row.left + row.x(at), row.top, 0., row.height);
        Some(self.turned(b))
    }

    /// The boxes behind a part of the text. In a line with Arabic and English
    /// words these can be several.
    pub fn selection(&self, range: Range<usize>) -> Vec<(Box2, f32)> {
        let mut out = Vec::new();
        for row in &self.rows {
            let start = range.start.max(row.text.start);
            let end = range.end.min(row.text.end);
            if start < end {
                for x in row.line.selection(start - row.from..end - row.from) {
                    let b = Box2::new(row.left + x.start, row.top, x.end - x.start, row.height);
                    out.push(self.turned(b));
                }
            }
        }
        out
    }

    /// The place in the text that is nearest to a point on the page.
    pub fn hit(&self, p: Point) -> usize {
        let turns = self.turns.iter().rev();
        let (x, y) = turns.fold(p, |p, (around, angle)| rotate_point(p, *around, -*angle));
        let away = |r: &Row| (r.top - y).max(y - r.bottom()).max(0.);
        let near = |a: &&Row, b: &&Row| away(a).total_cmp(&away(b));
        self.rows.iter().min_by(near).map_or(0, |r| self.at(r, x))
    }

    fn at(&self, row: &Row, x: f32) -> usize {
        if row.line.carets.is_empty() {
            return row.text.start;
        }
        (row.from + row.line.hit(x - row.left).byte).clamp(row.text.start, row.stop)
    }

    /// The place above or below. None at the first and the last row.
    pub fn step(&self, from: Spot, down: bool) -> Option<usize> {
        let row = self.rows.get(from.row)?;
        let to = if down {
            from.row + 1
        } else {
            from.row.checked_sub(1)?
        };
        Some(self.at(self.rows.get(to)?, row.left + row.side(from.left)))
    }

    /// Where the caret is drawn at a place in the text when no arrow brought it
    /// there: beside the letter before it.
    pub fn spot(&self, at: usize) -> Option<Spot> {
        let row = self.row_of(at)?;
        Some(self.spot_in(row, at))
    }

    fn spot_in(&self, row: usize, at: usize) -> Spot {
        let r = &self.rows[row];
        // The sides of the letters from the left: the place, how many letters
        // are to the left there, and whether the letter ends there.
        let sides = || {
            let letters = (0..r.letters()).filter_map(move |i| Some((i, r.letter(i)?)));
            letters.flat_map(|(i, (a, b))| [(a, i, a > b), (b, i + 1, b > a)])
        };
        let after = at > r.text.start;
        let left = sides()
            .find(|(place, _, ends)| after && *ends && *place == at)
            .or_else(|| sides().find(|(place, ..)| *place == at))
            .or_else(|| {
                let later = sides().filter(|(place, ..)| *place > at);
                later.min_by_key(|(place, ..)| *place)
            })
            .or_else(|| sides().max_by_key(|(place, ..)| *place));
        let empty = if self.starts_right(row) {
            r.letters()
        } else {
            0
        };
        let left = left.map_or(empty, |(_, left, _)| left);
        Spot { row, at, left }
    }

    /// Is the row read from right to left? One without letters goes on in the
    /// way of the nearest before it, or else after it.
    pub fn starts_right(&self, row: usize) -> bool {
        let (before, after) = self.rows.split_at(row + 1);
        let mut near = before.iter().rev().chain(after);
        near.find(|r| r.stop > r.text.start)
            .is_some_and(|r| r.line.rtl)
    }

    /// The caret at a spot, as [`Self::caret`].
    pub fn caret_at(&self, spot: Spot) -> Option<(Box2, f32)> {
        let row = self.rows.get(spot.row)?;
        let b = Box2::new(row.left + row.side(spot.left), row.top, 0., row.height);
        Some(self.turned(b))
    }

    /// Where the left or the right arrow brings the caret: over one letter to the
    /// side it points to, or from the side of a row to the next or the last one.
    /// These are the rules of the kit (`maktab_kit::caret`).
    ///
    /// One key gets through all rows, whatever way these are read, and the other
    /// goes all the way back. For that the second value, whether the left arrow
    /// goes down, belongs to the next step. `anchor` is the start of a selection
    /// that is to grow. None when nothing is drawn.
    pub fn arrow(
        &self,
        from: Spot,
        right: bool,
        left_down: Option<bool>,
        anchor: Option<usize>,
    ) -> Option<(Spot, Option<bool>)> {
        if from.row >= self.rows.len() || self.rows.iter().all(|r| r.stop == r.text.start) {
            return None;
        }
        if let Some(to) = self.over(from, right) {
            return Some((self.outer(to, anchor), left_down));
        }
        let left_down = left_down.unwrap_or_else(|| self.starts_right(from.row));
        let row = if right != left_down {
            Some(from.row + 1).filter(|row| *row < self.rows.len())
        } else {
            from.row.checked_sub(1)
        };
        let to = row.map_or(from, |row| self.outer(self.enter(row, right), anchor));
        Some((to, Some(left_down)))
    }

    /// The one of two spots on the side an arrow points to: there it ends a
    /// selection.
    pub fn toward(&self, a: Spot, b: Spot, right: bool) -> Spot {
        let further = if a.row == b.row {
            (b.left > a.left) == right
        } else {
            (b.row > a.row) == (right != self.starts_right(a.row))
        };
        if further { b } else { a }
    }

    fn over(&self, from: Spot, right: bool) -> Option<Spot> {
        let row = &self.rows[from.row];
        let shown = |i: usize| Some((i, row.letter(i)?));
        let (left, at) = if right {
            let (i, (_, at)) = (from.left..row.letters()).find_map(shown)?;
            (i + 1, at)
        } else {
            let (i, (at, _)) = (0..from.left).rev().find_map(shown)?;
            (i, at)
        };
        Some(Spot { at, left, ..from })
    }

    /// Where a row is entered from the left, or else from the right.
    fn enter(&self, row: usize, from_left: bool) -> Spot {
        let r = &self.rows[row];
        let shown = |i: usize| Some((i, r.letter(i)?));
        let mut letters = 0..r.letters();
        let side = if from_left {
            let first = letters.find_map(shown);
            first.map(|(i, (at, _))| (i, at))
        } else {
            let last = letters.rev().find_map(shown);
            last.map(|(i, (_, at))| (i + 1, at))
        };
        match side {
            Some((left, at)) => Spot { row, at, left },
            None => self.spot_in(row, r.text.start),
        }
    }

    /// At the outer side of a row the place is the start or the end of the row,
    /// where a reader expects what is typed, also beside a number in an Arabic
    /// row. A growing selection keeps all that the caret passed.
    fn outer(&self, spot: Spot, anchor: Option<usize>) -> Spot {
        let row = &self.rows[spot.row];
        let side = |right| self.over(spot, right).is_none();
        let ends = [row.text.start, row.stop];
        if side(false) == side(true) || ends.contains(&spot.at) {
            return spot;
        }
        let at = ends[usize::from(side(false) == self.starts_right(spot.row))];
        match anchor {
            Some(from) if spot.at.abs_diff(from) >= at.abs_diff(from) => spot,
            _ => Spot { at, ..spot },
        }
    }

    /// The start or the end of the row, at its side.
    pub fn end(&self, from: Spot, end: bool) -> Spot {
        let Some(row) = self.rows.get(from.row) else {
            return from;
        };
        let at = if end { row.stop } else { row.text.start };
        let left = end == self.starts_right(from.row);
        Spot {
            at,
            ..self.enter(from.row, left)
        }
    }

    /// The box around all rows, as wide and high as one letter at least.
    pub fn area(&self) -> Box2 {
        let boxes = self.rows.iter().map(|r| {
            let b = Box2::new(r.left, r.top, r.line.width.max(1.), r.height);
            let (b, angle) = self.turned(b);
            rotated_aabb(b, angle)
        });
        let all = boxes.reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            let (right, bottom) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
            Box2::new(x, y, right - x, bottom - y)
        });
        all.unwrap_or_default()
    }

    fn add(&mut self, text: &TextBox, from: usize) {
        let lines = text.shaped_lines().unwrap_or_default();
        let sizes = text.line_sizes(&lines);
        let mut baseline = text.first_baseline(&sizes);
        let count = lines.len();
        for (i, line) in lines.into_iter().enumerate() {
            let size = sizes[i];
            let drawn = &text.text[line.range.clone()];
            let end = line.range.start + drawn.trim_end_matches('\n').len();
            let rest = &text.text[line.range.end..];
            let whole = end < line.range.end || rest.is_empty() || rest.starts_with('\n');
            let stop = if whole {
                end
            } else {
                line.range.start + drawn.trim_end().len()
            };
            self.rows.push(Row {
                text: from + line.range.start..from + end,
                stop: from + stop,
                from,
                left: text.left_at(line.range.start, line.width),
                top: baseline - size,
                height: size * 1.3,
                line,
            });
            baseline += sizes.get(i + 1).copied().unwrap_or(text.size) * 1.3;
        }
        // An empty label, and the row after a line break at the end.
        let last = self.rows.last().map(|r| r.text.start);
        let end = from + text.text.len();
        if count == 0 || (text.text.ends_with('\n') && last != Some(end)) {
            self.rows.push(Row {
                text: end..end,
                stop: end,
                from,
                left: text.left_at(text.text.len(), 0.),
                top: baseline - text.size,
                height: text.size * 1.3,
                line: Line::default(),
            });
        }
    }
}

impl DiagramPage {
    /// Where the letters of the label of a shape are. None for a group without
    /// a label.
    pub fn label_rows(&self, id: u64) -> Option<LabelRows> {
        let node = self.nodes.iter().find(|n| n.id == id && !n.is_mute())?;
        let mut bounds = node.caption_bounds();
        let plain = node.cloud_style.is_none() && node.art.is_none() && node.picture.is_none();
        if plain && node.kind != NodeKind::TextBox && node.frame.is_none() && !node.group {
            bounds = node.outline().ok()?.text_rect;
        }
        let (text, angle, second) =
            node.caption_text_with_math(bounds, &node.label, self.paper.math);
        let mut out = LabelRows::default();
        if angle != 0. {
            out.turns.push((text.bounds.center(), angle));
        }
        if node.rotation_deg.abs() > 0.01 {
            out.turns.push((node.bounds.center(), node.rotation_deg));
        }
        match node.sections(&text) {
            Some(sections) => {
                for (row, from) in sections.texts.iter().zip(sections.starts) {
                    out.add(row, from);
                }
            }
            None => out.add(&text, 0),
        }
        if let Some(second) = second {
            out.add(&second, text.text.len() + 1);
        }
        Some(out)
    }

    /// Drawn label rows for all visible connector captions on this page, resolved in one pass.
    pub fn all_edge_label_rows(&self) -> Vec<((u64, Option<u64>), LabelRows)> {
        if !self.edges.iter().any(DiagramEdge::has_labels) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for conn in resolve_page_connectors(self) {
            let Some(edge_id) = conn.edge else {
                continue;
            };
            for caption in conn.labels {
                let mut rows = LabelRows::default();
                if caption.angle != 0. {
                    rows.turns
                        .push((caption.text.bounds.center(), caption.angle));
                }
                rows.add(&caption.text, 0);
                out.push(((edge_id, caption.label), rows));
            }
        }
        out
    }

    /// Drawn label rows for a specific connector label (`None` for the connector's own label).
    pub fn edge_label_rows(&self, edge: u64, label: Option<u64>) -> Option<LabelRows> {
        self.all_edge_label_rows()
            .into_iter()
            .find_map(|(key, rows)| (key == (edge, label)).then_some(rows))
    }

    /// Drawn label rows for any shape or connector label.
    pub fn lettering_rows(&self, place: Lettering) -> Option<LabelRows> {
        match place {
            Lettering::Shape(id) => self.label_rows(id),
            Lettering::Line(edge, label) => self.edge_label_rows(edge, label),
        }
    }
}
