// SPDX-License-Identifier: MPL-2.0
//! New words for a label whose parts look different. Words that stay keep how
//! they look, and new ones look like those that they replace.
use super::{Changed, Piece, Seen, fits, read_all, replace_part};
use crate::TextBox;
use std::ops::Range;

/// More steps of comparing than this are not worth the wait.
const STEPS: usize = 1_000_000;
/// More changes than this in one edit are seen as one.
const CHANGES: usize = 32;

/// Also new words for some that look different.
pub(super) fn mixed(raw: &str, old: &str, new: &str, same: &[Same]) -> Option<Changed> {
    if same.is_empty() {
        return None;
    }
    in_place(raw, old, new, same)
}

/// Several changes in one edit, each in its own place. None for a single one.
pub(super) fn one_by_one(raw: &str, old: &str, new: &str, same: &[Same]) -> Option<Changed> {
    if changes(old, new, same).len() < 2 {
        return None;
    }
    in_place(raw, old, new, same)
}

/// A part that is in both texts, and where it is in them.
pub(super) type Same = (Range<usize>, Range<usize>);

/// What is between the parts that stay.
pub(super) fn changes(old: &str, new: &str, same: &[Same]) -> Vec<Same> {
    let end = (old.len()..old.len(), new.len()..new.len());
    let mut from = (0, 0);
    let mut out = Vec::new();
    for (o, n) in same.iter().chain([&end]) {
        if from != (o.start, n.start) {
            out.push((from.0..o.start, from.1..n.start));
        }
        from = (o.end, n.end);
    }
    out
}

/// One change after the other, each inside the markup that is there. The last
/// comes first, so that the places of the others stay.
fn in_place(raw: &str, old: &str, new: &str, same: &[Same]) -> Option<Changed> {
    let changes = changes(old, new, same);
    if changes.len() > CHANGES {
        return None;
    }
    let mut now = old.to_owned();
    let mut last: Option<Changed> = None;
    for (o, n) in changes.into_iter().rev() {
        // What was changed so far is behind this, so it is where it was.
        let next = format!("{}{}{}", now.get(..o.start)?, &new[n], now.get(o.end..)?);
        let html = last.as_ref().map_or(raw, |c| &c.html);
        let changed = replace_part(html, &now, &next, true)?;
        now.clone_from(&changed.text);
        last = Some(changed);
    }
    last
}

/// Words, and every other character for itself.
fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let word = rest
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(rest.len());
        let (head, tail) = rest.split_at(word.max(first.len_utf8()));
        out.push(head);
        rest = tail;
    }
    out
}

/// How much a part says about what belongs together.
fn weight(word: &str) -> u16 {
    match word {
        w if w.starts_with(char::is_alphanumeric) => 3,
        // Only a space says nothing.
        "\n" => 2,
        w if w.starts_with(char::is_whitespace) => 1,
        _ => 2,
    }
}

/// The parts of a text that an edit left alone, in their order. A space alone
/// is nothing to go by, except at the start and at the end.
pub(super) fn same(old: &str, new: &str) -> Vec<Same> {
    let (a, b) = (words(old), words(new));
    let head = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (rows, columns) = (a.len() - head - tail, b.len() - head - tail);
    let mut pairs: Vec<(usize, usize)> = (0..head).map(|i| (i, i)).collect();
    if (rows + 1) * (columns + 1) <= STEPS {
        // The best that can still come from every place on.
        let mut best = vec![0u16; (rows + 1) * (columns + 1)];
        let at = |i: usize, j: usize| i * (columns + 1) + j;
        for i in (0..rows).rev() {
            for j in (0..columns).rev() {
                let skip = best[at(i + 1, j)].max(best[at(i, j + 1)]);
                let word = a[head + i];
                best[at(i, j)] = if word == b[head + j] {
                    skip.max(best[at(i + 1, j + 1)] + weight(word))
                } else {
                    skip
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < rows && j < columns {
            let word = a[head + i];
            if word == b[head + j] && best[at(i, j)] == best[at(i + 1, j + 1)] + weight(word) {
                pairs.push((head + i, head + j));
                (i, j) = (i + 1, j + 1);
            } else if best[at(i + 1, j)] >= best[at(i, j + 1)] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    pairs.extend((0..tail).map(|i| (head + rows + i, head + columns + i)));
    let starts = |words: &[&str]| -> Vec<usize> {
        let mut at = 0;
        let ends = words.iter().map(|w| {
            at += w.len();
            at
        });
        std::iter::once(0).chain(ends).collect()
    };
    let (from, to) = (starts(&a), starts(&b));
    let mut out: Vec<(Same, u16)> = Vec::new();
    for (i, j) in pairs {
        let weight = weight(a[i]);
        match out.last_mut() {
            Some(((o, n), most)) if o.end == from[i] && n.end == to[j] => {
                (o.end, n.end) = (from[i + 1], to[j + 1]);
                *most = weight.max(*most);
            }
            _ => out.push(((from[i]..from[i + 1], to[j]..to[j + 1]), weight)),
        }
    }
    out.retain(|((o, n), most)| {
        *most > 1 || (o.start, n.start) == (0, 0) || (o.end, n.end) == (old.len(), new.len())
    });
    out.into_iter().map(|(same, _)| same).collect()
}

/// An element of the markup.
pub(super) struct Element {
    pub name: String,
    /// The tag that opens it, as it is in the file.
    pub open: String,
    pub kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    /// It changes how words look.
    Words,
    /// A row without a look of its own.
    Row,
    /// A paragraph with margins, a side or something else.
    Paragraph,
    /// A list or a row of it.
    List,
    /// A part of a table.
    Grid,
}

pub(super) fn kind(name: &str, attrs: &str) -> Kind {
    match name {
        "div" if attrs.trim().is_empty() => Kind::Row,
        "div" | "p" | "center" | "blockquote" | "pre" | "section" | "h1" | "h2" | "h3" | "h4"
        | "h5" | "h6" => Kind::Paragraph,
        "ul" | "ol" | "li" => Kind::List,
        "dl" | "dt" | "dd" | "table" | "thead" | "tbody" | "tfoot" | "caption" | "tr" | "td"
        | "th" => Kind::Grid,
        _ => Kind::Words,
    }
}

/// A piece of the text with the elements around it, from the outside in.
pub(super) struct Part {
    pub text: Range<usize>,
    pub is_break: bool,
    pub around: Vec<usize>,
}

/// What a label is made of.
pub(super) struct Markup {
    pub elements: Vec<Element>,
    pub parts: Vec<Part>,
    /// The marks of the rows of lists, each with the elements around it.
    pub marks: Vec<(Range<usize>, Vec<usize>)>,
    /// Something that has no words and would go: a line, a picture, a comment.
    pub drawn: bool,
}

impl Markup {
    pub fn read(raw: &str) -> Self {
        let mut elements: Vec<Element> = Vec::new();
        let mut parts: Vec<Part> = Vec::new();
        let mut marks = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        let mut drawn = raw.contains("<!--");
        read_all(&mut TextBox::default(), raw, &mut |s| match s {
            Seen::Text(_, text) => parts.push(Part {
                text,
                is_break: false,
                around: open.clone(),
            }),
            Seen::Break(_, at) => parts.push(Part {
                text: at..at + 1,
                is_break: true,
                around: open.clone(),
            }),
            Seen::Mark(at) => marks.push((at, open.clone())),
            Seen::Tag(_) => {}
            Seen::Open("br" | "wbr", ..) => {}
            Seen::Open("hr" | "img" | "input" | "style" | "script", ..) => drawn = true,
            Seen::Open(name, attrs, _) => {
                let attrs = attrs.trim();
                let gap = if attrs.is_empty() { "" } else { " " };
                open.push(elements.len());
                elements.push(Element {
                    name: name.into(),
                    open: format!("<{name}{gap}{attrs}>"),
                    kind: kind(name, attrs),
                });
            }
            Seen::Close(name, _) => {
                if let Some(i) = open.iter().rposition(|e| elements[*e].name == name) {
                    open.truncate(i);
                }
            }
        });
        Self {
            elements,
            parts,
            marks,
            drawn,
        }
    }

    fn link(&self, p: &Part) -> bool {
        p.around.iter().any(|e| self.elements[*e].name == "a")
    }

    /// The part that a letter of the old text is in, or the one next to it.
    pub fn owner(&self, at: usize) -> Option<usize> {
        let parts = &self.parts;
        let words = |p: &Part| !p.is_break && !p.text.is_empty();
        let inside = parts.iter().position(|p| p.text.contains(&at));
        let next = || parts.iter().position(|p| p.text.start >= at && words(p));
        let before = || parts.iter().rposition(words);
        inside.or_else(next).or_else(before)
    }

    /// The look of what was there first. A link that goes as a whole does not
    /// get the new words, unless there is nothing else.
    fn instead(&self, gone: &Range<usize>) -> Option<usize> {
        let over = |p: &Part| !p.is_break && p.text.start < gone.end && p.text.end > gone.start;
        let whole = |p: &Part| p.text.start >= gone.start && p.text.end <= gone.end;
        self.parts
            .iter()
            .position(|p| over(p) && !(self.link(p) && whole(p)))
            .or_else(|| self.parts.iter().position(over))
    }
}

/// A piece of the new text and the part of the old label that it looks like.
type Look = (Range<usize>, Option<usize>);

/// The new text in pieces.
pub(super) fn pieces(m: &Markup, old: &str, new: &str, same: &[Same]) -> Option<Vec<Look>> {
    let mut pieces: Vec<Look> = Vec::new();
    let mut add = |range: Range<usize>, part: Option<usize>| match pieces.last_mut() {
        Some((last, p)) if *p == part => last.end = range.end,
        _ => pieces.push((range, part)),
    };
    let mut stays = same.iter().peekable();
    let mut left = changes(old, new, same).into_iter().peekable();
    while stays.peek().is_some() || left.peek().is_some() {
        let change = match (stays.peek(), left.peek()) {
            (Some((_, s)), Some((_, l))) => (l.start, l.end) <= (s.start, s.start),
            (None, _) => true,
            _ => false,
        };
        if change {
            let (gone, added) = left.next()?;
            if added.is_empty() {
                continue;
            }
            let after_a_letter = gone.start > 0 && !old[..gone.start].ends_with('\n');
            let look = m
                .instead(&gone)
                .or_else(|| m.owner(gone.start - usize::from(after_a_letter)));
            add(added, look);
        } else {
            let (o, n) = stays.next()?;
            for (i, c) in old[o.clone()].char_indices() {
                let at = n.start + i;
                add(at..at + c.len_utf8(), m.owner(o.start + i));
            }
        }
    }
    Some(pieces)
}

/// The label made anew from its words, with the formatting around each of
/// them. The paragraph around all of them stays too. True when something that
/// is no formatting of words went: a list, a table, or a line between two
/// parts.
pub(super) fn rebuild(raw: &str, old: &str, new: &str, same: &[Same]) -> Option<(Changed, bool)> {
    let m = Markup::read(raw);
    let pieces = pieces(&m, old, new, same)?;
    let Markup {
        elements,
        parts,
        drawn,
        ..
    } = &m;
    let blank = new.trim().is_empty();
    let used: Vec<&[usize]> = if blank {
        // All is gone. What is written next looks like the first word.
        m.instead(&(0..old.len()))
            .map(|p| parts[p].around.as_slice())
            .into_iter()
            .collect()
    } else {
        let worded = pieces
            .iter()
            .filter(|(range, _)| !new[range.clone()].trim().is_empty());
        let part = worded.filter_map(|(_, p)| *p);
        part.map(|p| parts[p].around.as_slice()).collect()
    };
    let common = used.iter().skip(1).fold(
        used.first().map_or(&[][..], |first| first),
        |common, around| {
            let n = common.iter().zip(*around).take_while(|(a, b)| a == b);
            &common[..n.count()]
        },
    );
    let kept = |e: &usize| match elements[*e].kind {
        Kind::Words => true,
        Kind::Paragraph | Kind::Row => common.contains(e),
        Kind::List | Kind::Grid => false,
    };
    // The bullets are a part of the text, so a list goes with all of it.
    let list = |e: &Element| e.kind == Kind::List;
    let grid = elements
        .iter()
        .any(|e| e.kind == Kind::Grid || (list(e) && !blank));
    let lost = used
        .iter()
        .flat_map(|around| around.iter())
        .any(|e| !kept(e) && elements[*e].kind != Kind::Row && !list(&elements[*e]));
    let dropped = *drawn || grid || lost;

    let mut out = String::with_capacity(raw.len().min(16384));
    let mut inside: Vec<usize> = Vec::new();
    let mut enter = |out: &mut String, around: Vec<usize>| {
        let n = inside.iter().zip(&around).take_while(|(a, b)| a == b);
        let n = n.count();
        for e in inside.drain(n..).rev() {
            out.push_str(&format!("</{}>", elements[e].name));
        }
        for e in &around[n..] {
            out.push_str(&elements[*e].open);
        }
        inside = around;
    };
    let frame: Vec<usize> = common.iter().copied().filter(kept).collect();
    let is_block = |e: &usize| elements[*e].kind != Kind::Words;
    let blocks = frame.iter().rposition(is_block).map_or(0, |i| i + 1);
    let blocks = frame[..blocks].to_vec();
    enter(&mut out, frame);
    for (range, part) in pieces {
        let text = &new[range];
        // A line break looks the same everywhere.
        if !text.trim_matches('\n').is_empty() {
            let around = part.map_or(&[][..], |p| &parts[p].around);
            let mut around: Vec<usize> = around.iter().copied().filter(kept).collect();
            // Spaces from another paragraph come into this one: to leave it
            // would break the line.
            if !around.starts_with(&blocks) && text.trim().is_empty() {
                around.retain(|e| !is_block(e) && !blocks.contains(e));
                around.splice(0..0, blocks.iter().copied());
            }
            enter(&mut out, around);
        }
        out.push_str(&super::markup(text));
    }
    enter(&mut out, Vec::new());
    Some((fits(out, new)?, dropped))
}

/// Which of the pieces that go gets the new words, for `change`.
pub(super) fn home(
    touched: &[&Piece],
    gone: &Range<usize>,
    is_text: impl Fn(&Piece) -> bool,
) -> usize {
    let words = |p: &Piece| is_text(p) && !p.text.is_empty();
    let whole = |p: &Piece| p.text.start >= gone.start && p.text.end <= gone.end;
    touched
        .iter()
        .position(|p| words(p) && !(p.link && whole(p)))
        .or_else(|| touched.iter().position(|p| words(p)))
        .unwrap_or(0)
}
