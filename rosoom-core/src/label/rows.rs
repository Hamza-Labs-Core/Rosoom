// SPDX-License-Identifier: MPL-2.0
//! Keys in a list whose label has more than words: a line, a picture, a table
//! or a comment. The row is split, joined or taken out where it is, and the
//! rest of the markup stays letter for letter.
use super::list::mark;
use super::rewrite::{Same, changes};
use super::{Changed, Seen, attr, fits, in_a_row, is_white, list, read_all, replace_part, typed};
use crate::TextBox;
use std::ops::Range;

/// An element, and where its tags are in the markup.
struct Tag {
    name: String,
    open: Range<usize>,
    close: Option<Range<usize>>,
    /// The elements around it, from the outside in.
    around: Vec<usize>,
}

/// Some words, in the markup and in the text.
struct Words {
    at: Range<usize>,
    text: Range<usize>,
    around: Vec<usize>,
}

struct Scan {
    text: String,
    tags: Vec<Tag>,
    words: Vec<Words>,
    /// The mark of every row, and its `li`.
    marks: Vec<(Range<usize>, usize)>,
}

fn scan(raw: &str) -> Scan {
    let mut t = TextBox::default();
    let mut tags: Vec<Tag> = Vec::new();
    let (mut words, mut marks) = (Vec::new(), Vec::new());
    let mut open: Vec<usize> = Vec::new();
    let mut tag = 0..0;
    read_all(&mut t, raw, &mut |s| match s {
        Seen::Tag(at) => tag = at,
        Seen::Text(at, text) => words.push(Words {
            at,
            text,
            around: open.clone(),
        }),
        Seen::Mark(at) => marks.extend(open.last().map(|li| (at, *li))),
        Seen::Open("br" | "hr" | "img" | "input" | "wbr" | "col", ..) | Seen::Break(..) => {}
        Seen::Open(name, ..) => {
            tags.push(Tag {
                name: name.into(),
                open: tag.clone(),
                close: None,
                around: open.clone(),
            });
            open.push(tags.len() - 1);
        }
        Seen::Close(name, _) => {
            if let Some(i) = open.iter().rposition(|e| tags[*e].name == name) {
                tags[open[i]].close = Some(tag.clone());
                open.truncate(i);
            }
        }
    });
    Scan {
        text: t.text,
        tags,
        words,
        marks,
    }
}

/// A tag for one more element like it, without what is only for the first.
pub(super) fn again(tag: &str) -> String {
    let mut out = tag.to_owned();
    for key in ["value", "start", "id"] {
        let Some((_, attrs)) = out.split_once(char::is_whitespace) else {
            break;
        };
        let attrs = attrs.trim_end_matches('>');
        let Some(value) = attr(attrs, key) else {
            continue;
        };
        let at = value.as_ptr() as usize - out.as_ptr() as usize;
        let Some(name) = out[..at].rfind('=').map(|i| out[..i].trim_end().len()) else {
            continue;
        };
        let start = out[..name - key.len()].trim_end().len();
        let quoted = out[..at].ends_with(['"', '\'']);
        let end = at + value.len() + usize::from(quoted);
        out.replace_range(start..end, "");
    }
    out
}

impl Scan {
    /// The list of a row. None when the tags do not close as they should.
    fn list(&self, li: usize) -> Option<usize> {
        let list = *self.tags[li].around.last()?;
        let is_list = matches!(self.tags[list].name.as_str(), "ul" | "ol");
        let closed = self.tags[list].close.is_some() && self.tags[li].close.is_some();
        (is_list && closed).then_some(list)
    }

    /// Two rows instead of one, at a place in its words.
    fn split(&self, raw: &str, at: usize) -> Option<String> {
        let (mark, li) = self.marks.iter().rfind(|(m, _)| m.end <= at)?;
        self.list(*li)?;
        if self.text[mark.end..at].contains('\n') {
            return None;
        }
        // The end of the words before it rather than the start of the next.
        let here = self
            .words
            .iter()
            .filter(|w| w.text.start <= at && at <= w.text.end && w.around.contains(li))
            .min_by_key(|w| (w.text.is_empty(), w.text.start))?;
        let whole = html_escape::decode_html_entities(&raw[here.at.clone()]);
        let k = at - here.text.start;
        let (before, after) = if k == 0 {
            (String::new(), raw[here.at.clone()].to_owned())
        } else if k == whole.len() {
            (raw[here.at.clone()].to_owned(), String::new())
        } else {
            (
                super::markup(whole.get(..k)?),
                super::markup(whole.get(k..)?),
            )
        };
        let from = here.around.iter().position(|e| e == li)?;
        let mut out = raw[..here.at.start].to_owned();
        let end = format!("</{}>", self.tags[*here.around.last()?].name);
        out.push_str(&typed(before, &out, &end));
        for e in here.around[from..].iter().rev() {
            out.push_str(&format!("</{}>", self.tags[*e].name));
        }
        for e in &here.around[from..] {
            out.push_str(&again(&raw[self.tags[*e].open.clone()]));
        }
        out.push_str(&typed(after, &out, &raw[here.at.end..]));
        out.push_str(&raw[here.at.end..]);
        Some(out)
    }

    /// The row without a mark. The list ends before it and goes on after it.
    fn unwrap(&self, raw: &str, index: usize) -> Option<String> {
        let (mark, li) = &self.marks[index];
        let list = &self.tags[self.list(*li)?];
        let (list_end, row) = (list.close.clone()?, &self.tags[*li]);
        let row_end = row.close.clone()?;
        let words = self.text[mark.end..].split('\n').next()?;
        // An empty row needs something to be one.
        let filler = if words.trim().is_empty() { "<br>" } else { "" };
        let inner = in_a_row(&raw[row.open.end..row_end.start], "li", "/li");
        let (mut out, first) = (raw.to_owned(), &raw[list.open.end..row.open.start]);
        // From the back, so that the places before it stay.
        if is_white(&raw[row_end.end..list_end.start]) {
            out.replace_range(row_end.end..list_end.end, "");
        } else {
            out.insert_str(row_end.end, &again(&raw[list.open.clone()]));
        }
        // `<li` becomes `<div`, with its style.
        let tag = again(&raw[row.open.clone()]);
        let row_open = row.open.start;
        out.replace_range(
            row_open..row_end.end,
            &format!("<div{}{inner}{filler}</div>", &tag[3..]),
        );
        if is_white(first) {
            out.replace_range(list.open.start..row.open.start, "");
        } else {
            out.insert_str(row_open, &format!("</{}>", list.name));
        }
        Some(out)
    }

    /// The words of the row at the end of the row before it.
    fn join(&self, raw: &str, index: usize) -> Option<[String; 2]> {
        let (mark, li) = &self.marks[index];
        let list = &self.tags[self.list(*li)?];
        let (list_end, row) = (list.close.clone()?, &self.tags[*li]);
        let row_end = row.close.clone()?;
        let before = mark.start.checked_sub(1)?;
        // What it goes to is the last words there, or the empty row.
        let home = self
            .words
            .iter()
            .rfind(|w| w.at.end <= row.open.start && w.text.end == before)?;
        let mut to = home.at.end;
        for e in home.around.iter().rev() {
            let Tag { name, close, .. } = &self.tags[*e];
            let inline = matches!(
                name.as_str(),
                "b" | "strong" | "i" | "em" | "u" | "s" | "a" | "span" | "font" | "sub" | "sup"
            );
            match close {
                Some(close) if inline && close.start == to => to = close.end,
                _ => break,
            }
        }
        let inner = in_a_row(&raw[row.open.end..row_end.start], "li", "/li");
        let mut inner = inner.to_owned();
        let tag = again(&raw[row.open.clone()]);
        if tag.contains("style=") {
            inner = format!("<span{}{inner}</span>", &tag[3..]);
        }
        let mut out = raw.to_owned();
        let alone = is_white(&raw[list.open.end..row.open.start])
            && is_white(&raw[row_end.end..list_end.start]);
        out.replace_range(
            if alone {
                list.open.start..list_end.end
            } else {
                row.open.start..row_end.end
            },
            "",
        );
        let mut broken = out.clone();
        out.insert_str(to, &inner);
        broken.insert_str(to, &format!("{inner}<br>"));
        Some([out, broken])
    }
}

/// The label after some of its words changed, with its rows as they were.
fn words(now: Changed, gone: Range<usize>, added: &str) -> Option<Changed> {
    if now.text.get(gone.clone())? == added {
        return Some(now);
    }
    let mut new = now.text.clone();
    new.replace_range(gone, added);
    replace_part(&now.html, &now.text, &new, true)
}

/// All rows of the markup, also an empty one at its end.
fn read(html: String) -> Option<Changed> {
    let mut t = TextBox::default();
    read_all(&mut t, &html, &mut |_| {});
    // The end of the last element breaks the line for nobody.
    let end = t.text.trim_end_matches('\n').len();
    fits(html, &t.text[..end])
}

/// One way to see the change: new rows with a mark, a row that joins the one
/// before it, or one that loses its mark.
fn one(raw: &str, old: &str, gone: &Range<usize>, added: &str) -> Option<Changed> {
    let start = Changed {
        html: raw.into(),
        runs: Vec::new(),
        text: old.to_owned(),
    };
    let here = scan(raw);
    let away = &old[gone.clone()];
    if !away.contains('\n') {
        let own = |(m, _): &(Range<usize>, usize)| m == gone;
        if let Some(index) = here.marks.iter().position(own) {
            if !added.is_empty() {
                return None;
            }
            return read(here.unwrap(raw, index)?);
        }
        if !added.contains('\n') {
            return None;
        }
        let mut rows = added.split('\n');
        let first = rows.next()?;
        let mut now = words(start, gone.clone(), first)?;
        let mut at = gone.start + first.len();
        for row in rows {
            let body = &row[mark(row)?..];
            now = read(scan(&now.html).split(&now.html, at)?)?;
            let marks = scan(&now.html).marks;
            at = marks.iter().find(|(m, _)| m.start > at)?.0.end;
            now = words(now, at..at, body)?;
            at += body.len();
        }
        return Some(now);
    }
    // The end of one row, the mark of the next, and the start of its words.
    if added.contains('\n') {
        return None;
    }
    let next = gone.start + away.find('\n')? + 1;
    let index = here.marks.iter().position(|(m, _)| m.start == next)?;
    let (own, li) = &here.marks[index];
    // Remove complete intervening siblings in one pass, then join the
    // surviving endpoints. Re-read offsets because reversed lists renumber.
    let breaks = away.matches('\n').count();
    if breaks > 1 {
        let list = here.list(*li)?;
        let last = index + breaks - 1;
        let (end, last_li) = here.marks.get(last)?;
        if gone.end < end.end
            || end.start != gone.start + away.rfind('\n')? + 1
            || here.marks[index..=last]
                .iter()
                .any(|(_, id)| here.list(*id) != Some(list))
        {
            return None;
        }
        let mut html = raw.to_owned();
        let mut limit = here.tags[*last_li].open.start;
        for (_, id) in here.marks[index..last].iter().rev() {
            let row = &here.tags[*id];
            let close = row.close.as_ref()?;
            if !is_white(raw.get(close.end..limit)?) {
                return None;
            }
            limit = row.open.start;
        }
        html.replace_range(limit..here.tags[*last_li].open.start, "");
        let reduced = read(html)?;
        let marks = scan(&reduced.html).marks;
        let target = &marks.get(index)?.0;
        let from = target.start.checked_sub(next - gone.start)?;
        let to = target.end + (gone.end - end.end);
        let part = reduced.text.get(from..to)?;
        if part.matches('\n').count() != 1 {
            return None;
        }
        return one(&reduced.html, &reduced.text, &(from..to), added);
    }
    if gone.end < own.end {
        return None;
    }
    let now = words(start, own.end..gone.end, "")?;
    let now = words(now, gone.start..next - 1, added)?;
    let at = gone.start + added.len() + 1;
    let here = scan(&now.html);
    let index = here.marks.iter().position(|(m, _)| m.start == at)?;
    let mut want = now.text.clone();
    want.replace_range(at - 1..here.marks[index].0.end, "");
    here.join(&now.html, index)?
        .into_iter()
        .find_map(|html| fits(html, &want))
}

/// The changes made in their places. None when one is something else than new
/// words or the keys of a list.
pub(super) fn in_place(raw: &str, old: &str, new: &str, same: &[Same]) -> Option<Changed> {
    if let Some(done) = single(raw, old, new) {
        return Some(done);
    }
    let changes = changes(old, new, same);
    if !(2..=32).contains(&changes.len()) {
        return None;
    }
    let written = list::written_marks(raw);
    let mut now = Changed {
        html: raw.into(),
        runs: Vec::new(),
        text: old.to_owned(),
    };
    // From the back, so that the places before it stay.
    for (gone, added) in changes.into_iter().rev() {
        let mut next = now.text.clone();
        next.get(gone.clone())?;
        next.replace_range(gone, &new[added]);
        now = replace_part(&now.html, &now.text, &next, true)
            .filter(|c| list::written_marks(&c.html) <= written)
            .or_else(|| single(&now.html, &now.text, &next))?;
    }
    fits(now.html.to_string(), new)
}

fn single(raw: &str, old: &str, new: &str) -> Option<Changed> {
    let same = |(a, b): &(char, char)| a == b;
    let start: usize = old
        .chars()
        .zip(new.chars())
        .take_while(same)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let tail: usize = old[start..]
        .chars()
        .rev()
        .zip(new[start..].chars().rev())
        .take_while(same)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let mut gone = start..old.len() - tail;
    let mut added = new[start..new.len() - tail].to_owned();
    // A selection of entire rows can include their marks. No endpoint
    // text needs joining in this case.
    if added.is_empty() && old[gone.clone()].matches('\n').count() >= 2 {
        let here = scan(raw);
        let mut html = raw.to_owned();
        let mut limit = raw.len();
        for (mark, li) in here.marks.iter().rev() {
            let row = &here.tags[*li];
            if gone.start <= mark.start
                && mark.end <= gone.end
                && let Some(close) = &row.close
                && close.end <= limit
                && old[mark.end..].split('\n').next()?.len() <= gone.end - mark.end
            {
                html.replace_range(row.open.start..close.end, "");
                limit = row.open.start;
            }
        }
        if limit < raw.len()
            && let Some(done) = fits(html, new)
        {
            return Some(done);
        }
    }
    // The same change can be seen a few letters earlier: all marks are alike.
    for _ in 0..8 {
        if let Some(done) = one(raw, old, &gone, &added)
            && let Some(done) = fits(done.html.to_string(), new)
        {
            return Some(done);
        }
        if added.is_empty() == gone.is_empty() {
            return None;
        }
        let moves = if added.is_empty() {
            &old[gone.clone()]
        } else {
            added.as_str()
        };
        let c = moves.chars().next_back()?;
        if !old[..gone.start].ends_with(c) {
            return None;
        }
        gone = gone.start - c.len_utf8()..gone.end - c.len_utf8();
        if added.pop().is_some() {
            added.insert(0, c);
        }
    }
    None
}
