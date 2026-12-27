// SPDX-License-Identifier: MPL-2.0
//! Labels with a list. Its marks, `• ` and `1. `, are a part of the text that
//! is edited, and here they become rows of the list again.
use super::rewrite::{Element, Kind, Markup, Same, pieces};
use super::rows::again;
use super::{Changed, Seen, all_typed, cut, inside, read_all};
use crate::TextBox;
use std::ops::Range;

pub(super) fn decimal_mark(row: &str) -> Option<usize> {
    let (prefix, _) = row.split_once(". ")?;
    prefix.parse::<i64>().ok().map(|_| prefix.len() + 2)
}

/// How long the mark is that a row starts with.
pub fn mark(row: &str) -> Option<usize> {
    let bullet = "• ";
    if row.starts_with(bullet) {
        return Some(bullet.len());
    }
    let (prefix, _) = row.split_once(". ")?;
    let letters =
        (1..=15).contains(&prefix.len()) && prefix.bytes().all(|b| b.is_ascii_alphabetic());
    (letters || prefix.parse::<i64>().is_ok()).then_some(prefix.len() + 2)
}

pub(super) fn has_list(raw: &str) -> bool {
    inside(raw).list
}

/// Where the rows of lists start in the text.
pub(crate) fn marks(raw: &str) -> Vec<usize> {
    let mut out = Vec::new();
    read_all(&mut TextBox::default(), raw, &mut |s| {
        if let Seen::Mark(at) = s {
            out.push(at.start);
        }
    });
    out
}

/// Rows that start with a mark and are no row of a list.
pub(super) fn written_marks(raw: &str) -> usize {
    let mut t = TextBox::default();
    let mut marks = Vec::new();
    read_all(&mut t, raw, &mut |s| {
        if let Seen::Mark(at) = s {
            marks.push(at.start);
        }
    });
    let mut at = 0;
    t.text
        .split('\n')
        .filter(|row| {
            let start = at;
            at += row.len() + 1;
            mark(row).is_some() && marks.binary_search(&start).is_err()
        })
        .count()
}

/// A key that means something else in a list than in other text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListKey {
    /// A new row, with a mark of its own. In an empty one the list ends.
    Enter,
    /// Right after a mark: the row leaves the list.
    Backspace,
    /// At the end of a row: the next one joins it.
    Delete,
}

/// The text after a key in a label that has a list, and the place of the
/// caret. None when the key does what it always does.
pub fn list_key(text: &str, selected: Range<usize>, key: ListKey) -> Option<(String, usize)> {
    let before = text.get(..selected.start)?;
    let after = text.get(selected.end..)?;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let row = text[start..].split('\n').next()?;
    let own = mark(row);
    let mut out = text.to_owned();
    match key {
        ListKey::Enter => {
            let own = own.filter(|m| selected.start >= start + m)?;
            if row.len() == own && selected.is_empty() {
                out.replace_range(start..start + own, "");
                return Some((out, start));
            }
            let number = row[..own].strip_suffix(". ");
            let next = match number.and_then(|n| n.parse::<i64>().ok()) {
                Some(n) => format!("\n{}. ", n.saturating_add(1)),
                None => format!("\n{}", &row[..own]),
            };
            out.replace_range(selected.clone(), &next);
            Some((out, selected.start + next.len()))
        }
        ListKey::Backspace => {
            let own = own.filter(|m| selected == (start + m..start + m))?;
            out.replace_range(start..start + own, "");
            Some((out, start))
        }
        ListKey::Delete => {
            let own = mark(after.strip_prefix('\n')?).filter(|_| selected.is_empty())?;
            out.replace_range(selected.start..selected.start + 1 + own, "");
            Some((out, selected.start))
        }
    }
}

/// A row of the new text.
struct Row {
    text: Range<usize>,
    /// Where its words start, after the mark.
    body: usize,
    marked: bool,
    /// The part of the old label that its first word is from.
    source: Option<usize>,
    /// The elements around its place in the list, with the `li`.
    item: Option<Vec<usize>>,
    /// The same, when only its mark is from the old label.
    by_mark: Option<Vec<usize>>,
}

/// What is left of old marks inside the new text, in front of the words that
/// followed them.
fn remnants(marks: &[(Range<usize>, Vec<usize>)], same: &[Same], new: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for (mark, _) in marks {
        let Some(i) = same.iter().position(|(o, _)| o.contains(&mark.end)) else {
            continue;
        };
        let (o, n) = &same[i];
        let end = n.start + mark.end - o.start;
        let mut start = end - (mark.end - o.start.max(mark.start));
        for (o, n) in same[..i].iter().rev() {
            if n.end != start || o.end <= mark.start {
                break;
            }
            start -= (o.end - mark.start).min(n.len());
        }
        // A space between two words is one, wherever it was before.
        let row_start = new[..start].is_empty() || new[..start].ends_with('\n');
        if row_start || !new[start..end].trim().is_empty() {
            out.push(start..end);
        }
    }
    out
}

/// The markup made anew row by row, with the lists that the text shows. True
/// when something else had to go: a line, a picture, a paragraph in a row.
pub(super) fn by_rows(raw: &str, old: &str, new: &str, same: &[Same]) -> Option<(Changed, bool)> {
    rebuilt(raw, old, new, same, None)
}

/// Rows that become rows of a list.
struct Make {
    rows: Vec<usize>,
    ordered: bool,
}

/// Bullets or numbers for the rows of a part of the text. When all of them
/// have these, they go. True when something else had to go.
pub(crate) fn toggle_list(
    raw: &str,
    old: &str,
    picked: &Range<usize>,
    ordered: bool,
) -> Option<(Changed, bool)> {
    let mut marks = Vec::new();
    read_all(&mut TextBox::default(), raw, &mut |s| {
        if let Seen::Mark(at) = s {
            marks.push(at);
        }
    });
    struct Line {
        text: Range<usize>,
        /// Where its words start.
        body: usize,
        /// Is it in the text that was picked, and does it have such a mark?
        touched: bool,
        done: bool,
    }
    let mut lines = Vec::new();
    let mut at = 0;
    for row in old.split('\n') {
        let text = at..at + row.len();
        at = text.end + 1;
        let mark = marks.iter().find(|m| m.start == text.start);
        lines.push(Line {
            body: mark.map_or(text.start, |m| m.end.min(text.end)),
            touched: text.start <= picked.end && text.end >= picked.start,
            done: mark.is_some() && row.starts_with('•') != ordered,
            text,
        });
    }
    let words = |l: &Line| !old[l.body..l.text.end].trim().is_empty();
    if lines.iter().any(|l| l.touched && words(l)) {
        for line in &mut lines {
            line.touched &= words(line);
        }
    }
    let on = lines.iter().any(|l| l.touched && !l.done);
    let mut new = String::with_capacity(old.len() + 16);
    let mut same: Vec<Same> = Vec::new();
    let mut rows = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let mut from = line.text.start;
        if line.touched && !(on && line.done) {
            from = line.body;
            if on {
                rows.push(i);
                new.push_str(if ordered { "1. " } else { "• " });
            }
        }
        let end = (line.text.end + 1).min(old.len());
        let start = new.len();
        new.push_str(&old[from..end]);
        match same.last_mut() {
            Some((o, n)) if (o.end, n.end) == (from, start) => (o.end, n.end) = (end, new.len()),
            _ if from < end => same.push((from..end, start..new.len())),
            _ => {}
        }
    }
    let make = on.then_some(Make { rows, ordered });
    rebuilt(raw, old, &new, &same, make.as_ref())
}

fn rebuilt(
    raw: &str,
    old: &str,
    new: &str,
    same: &[Same],
    make: Option<&Make>,
) -> Option<(Changed, bool)> {
    if new.trim().is_empty() {
        return None;
    }
    let mut m = Markup::read(raw);
    if let Some(make) = make {
        for name in [if make.ordered { "ol" } else { "ul" }, "li"] {
            m.elements.push(Element {
                name: name.into(),
                open: format!("<{name}>"),
                kind: Kind::List,
            });
        }
    }
    let m = m;
    if m.elements.iter().any(|e| e.kind == Kind::Grid) {
        return None;
    }
    let looks = pieces(&m, old, new, same)?;
    // The diff may match the trailing dot and space of a replaced marker.
    // Keep that punctuation with the typed word when the row leaves the list.
    let mut gone = remnants(&m.marks, same, new);
    let from = |at: usize| {
        let (o, n) = same.iter().find(|(_, n)| n.contains(&at))?;
        Some(o.start + at - n.start)
    };
    let name = |e: &usize| m.elements[*e].name.as_str();
    let is_block = |e: &usize| m.elements[*e].kind != Kind::Words;
    let is_list = |e: &usize| matches!(name(e), "ul" | "ol");
    // Up to the row of the list that this is in.
    let item = |path: &[usize]| {
        let li = path.iter().rposition(|e| name(e) == "li")?;
        Some(path[..=li].to_vec())
    };

    let mut rows: Vec<Row> = Vec::new();
    // The rows of the old list whose words are still in a row.
    let mut taken: Vec<usize> = Vec::new();
    let mut at = 0;
    for line in new.split('\n') {
        let start = at;
        at += line.len() + 1;
        let origin = from(start);
        let old_mark = origin.and_then(|o| m.marks.iter().find(|(mark, _)| mark.contains(&o)));
        // What was only written like a row of a list stays that.
        let own = mark(line).filter(|&len| {
            if line.starts_with(|c: char| c.is_ascii_alphabetic()) {
                let prefix = &line[..len];
                let generated = old_mark.is_some_and(|(range, _)| &old[range.clone()] == prefix);
                // Enter copies the previous mark until the list is renumbered.
                let copied = origin.is_none()
                    && rows
                        .last()
                        .is_some_and(|row| row.marked && &new[row.text.start..row.body] == prefix);
                if !generated && !copied {
                    gone.retain(|g| g.end <= start || g.start >= start + len);
                    return false;
                }
            }
            origin.is_none() || old_mark.is_some()
        });
        let body = start + own.unwrap_or(0);
        let source = new[body..start + line.len()]
            .char_indices()
            .map(|(i, c)| (body + i, c))
            .filter(|(i, c)| !c.is_whitespace() && !gone.iter().any(|g| g.contains(i)))
            .find_map(|(i, _)| from(i))
            .and_then(|o| m.owner(o));
        let by_words = source
            .and_then(|p| item(&m.parts[p].around))
            .filter(|_| own.is_some());
        taken.extend(by_words.iter().filter_map(|path| path.last()));
        rows.push(Row {
            text: start..start + line.len(),
            body,
            marked: own.is_some(),
            source,
            by_mark: old_mark
                .filter(|_| own.is_some() && by_words.is_none())
                .map(|(_, path)| path.clone()),
            item: by_words,
        });
    }
    let is_gone = |at: usize| gone.iter().any(|g| g.contains(&at));
    // All marks look the same, so a new row can have got the mark of the next
    // one. It belongs to the row before it.
    for row in &mut rows {
        let free = |path: &Vec<usize>| path.last().is_some_and(|li| !taken.contains(li));
        row.item = row.item.take().or(row.by_mark.take().filter(free));
    }
    let mut lost = m.drawn;
    if let Some(Make { rows: make, .. }) = make {
        let list = m.elements.len() - 2;
        let (first, last) = (*make.first()?, *make.last()?);
        // The list next to them goes on.
        let near = rows.iter().take(last + 2).skip(first.saturating_sub(1));
        let near = near.filter_map(|r| r.item.as_ref()).find(|path| {
            let kind = path.iter().rev().nth(1);
            kind.is_some_and(|e| name(e) == name(&list))
        });
        // Else a new one, in the paragraph that is around all of them.
        let around = |i: &usize| {
            let path = &m.parts[rows[*i].source?].around;
            let end = path.iter().rposition(is_block).map_or(0, |at| at + 1);
            let end = path.iter().position(is_list).unwrap_or(end);
            Some(&path[..end])
        };
        let mut all = make.iter().filter_map(around);
        let first = all.next().unwrap_or_default();
        let common = all.fold(first, |common, path| {
            let same = common.iter().zip(path).take_while(|(a, b)| a == b);
            &common[..same.count()]
        });
        let path = near.cloned().unwrap_or_else(|| {
            let mut path = common.to_vec();
            path.extend([list, list + 1]);
            path
        });
        lost |= make.iter().filter_map(around).any(|around| {
            let gone = |e: &usize| m.elements[*e].kind == Kind::Paragraph && !path.contains(e);
            around.iter().any(gone)
        });
        for i in make {
            rows[*i].item = Some(path.clone());
        }
    }

    let mut out = String::with_capacity(raw.len().min(16384));
    let mut want = String::with_capacity(new.len());
    let mut inside: Vec<usize> = Vec::new();
    let mut opened = std::collections::HashSet::new();
    // The elements of the row before, without those of its words.
    let mut last: Vec<usize> = Vec::new();
    // How the text ends so far, as an element adds a line break only if there
    // is something before it.
    let (mut empty, mut broken) = (true, false);
    // A mark without words: a paragraph would stand beside it.
    let mut bare = false;
    for i in 0..rows.len() {
        let mut marked = rows[i].marked;
        let mut base = Vec::new();
        if marked {
            let next = || {
                let more = rows[i + 1..].iter().take_while(|r| r.marked);
                more.filter_map(|r| r.item.clone()).next()
            };
            match rows[i].item.clone().or_else(|| item(&last)).or_else(next) {
                Some(path) => {
                    let own = path.last().copied();
                    // A row that is gone cannot hold others.
                    base = path;
                    base.retain(|e| name(e) != "li" || Some(*e) == own || inside.contains(e));
                }
                None => marked = false,
            }
        }
        let Row { text, body, .. } = &rows[i];
        let body = if marked { *body } else { text.start };
        if !marked {
            let line_break = || {
                let at = from(text.start.checked_sub(1)?)?;
                let part = m
                    .parts
                    .iter()
                    .find(|p| p.is_break && p.text.contains(&at))?;
                Some(part.around.as_slice())
            };
            let blank = new[text.clone()].trim().is_empty();
            let open = |path: &[usize]| path.iter().all(|e| name(e) != "li" || inside.contains(e));
            let path: &[usize] = match rows[i].source {
                Some(p) => &m.parts[p].around,
                None => match line_break().filter(|path| open(path)) {
                    Some(path) => path,
                    None => &last,
                },
            };
            let from_break = rows[i].source.is_none() && line_break().is_some_and(open);
            let mut end = path.iter().rposition(is_block).map_or(0, |i| i + 1);
            // Out of the list, unless it goes on with an open row of it.
            let leaves = !open(path)
                || path[..end].last().is_some_and(is_list)
                || (blank && rows[i].source.is_none() && !from_break);
            if leaves && let Some(list) = path.iter().position(is_list) {
                end = list;
            }
            base = path[..end].to_vec();
        }

        let mut added = false;
        if i > 0 && !marked && base == last {
            out.push_str("<br>");
        } else {
            let same = inside.iter().zip(&base).take_while(|(a, b)| a == b).count();
            // Every mark starts a row of its own.
            let same = same.min(base.len() - usize::from(marked));
            let breaks = |e: &usize| matches!(name(e), "div" | "p" | "li");
            let opens = |e: &usize| breaks(e) && (!bare || name(e) == "li");
            let ends = !empty && !broken;
            added = ends && (inside[same..].iter().any(breaks) || base[same..].iter().any(opens));
            for e in inside.drain(same..).rev() {
                out.push_str(&format!("</{}>", m.elements[e].name));
            }
            if i > 0 && !added {
                out.push_str("<br>");
            }
            for e in &base[same..] {
                // One that goes on after a break counts from its own start.
                if opened.insert(*e) {
                    out.push_str(&m.elements[*e].open);
                } else {
                    out.push_str(&again(&m.elements[*e].open));
                }
            }
            inside = base.clone();
        }
        if i > 0 {
            (empty, broken) = (false, true);
            want.push('\n');
        }
        if marked {
            want.push('\0');
        }
        let mut some = marked;
        bare = marked;
        for (range, part) in &looks {
            let (start, end) = (range.start.max(body), range.end.min(text.end));
            if start >= end {
                continue;
            }
            let words: String = new[start..end]
                .char_indices()
                .filter(|(i, _)| !is_gone(start + i))
                .map(|(_, c)| c)
                .collect();
            if words.is_empty() {
                continue;
            }
            let mut around = base.clone();
            let look = part.map_or(&[][..], |p| &m.parts[p].around);
            around.extend(look.iter().filter(|e| !is_block(e) && !base.contains(e)));
            let same = inside.iter().zip(&around).take_while(|(a, b)| a == b);
            let same = same.count();
            for e in inside.drain(same..).rev() {
                out.push_str(&format!("</{}>", m.elements[e].name));
            }
            for e in &around[same..] {
                out.push_str(&m.elements[*e].open);
            }
            inside = around;
            out.push_str(&super::markup(&words));
            want.push_str(&words);
            (some, bare) = (true, false);
        }
        if some {
            (empty, broken) = (false, false);
        } else if added && i + 1 == rows.len() {
            // A row to go on from, after the list.
            out.push_str("<br>");
        }
        last = base;
    }
    for e in inside.into_iter().rev() {
        out.push_str(&format!("</{}>", m.elements[e].name));
    }
    // A paragraph inside a row went too.
    let paragraph = m.parts.iter().any(|p| {
        let mut inner = p.around.iter().skip_while(|e| name(e) != "li");
        !p.text.is_empty() && inner.any(|e| m.elements[*e].kind == Kind::Paragraph)
    });
    let lost = lost || paragraph;
    settle(out, &want).map(|changed| (changed, lost))
}

/// The markup, if it reads as `want`, where every mark is a zero.
fn settle(html: String, want: &str) -> Option<Changed> {
    let html = all_typed(&html);
    if html.len() > 16384 {
        return None;
    }
    let mut parsed = TextBox::default();
    let mut marks = Vec::new();
    read_all(&mut parsed, &html, &mut |s| {
        if let Seen::Mark(at) = s {
            marks.push(at);
        }
    });
    let mut read = parsed.text.clone();
    for mark in marks.into_iter().rev() {
        read.get(mark.clone())?;
        read.replace_range(mark, "\0");
    }
    let trimmed = |s: &str| s.trim_end_matches('\n').len();
    if read[..trimmed(&read)] != want[..trimmed(want)] {
        return None;
    }
    let end = trimmed(&parsed.text) + want.len() - trimmed(want);
    if parsed.text.len() < end {
        return None;
    }
    cut(&mut parsed, end);
    Some(Changed {
        html: html.into(),
        runs: parsed.runs,
        text: parsed.text,
    })
}
