// SPDX-License-Identifier: MPL-2.0
//! Bounded inline formatting. No DOM, external resources or script execution.
use crate::{Align, Color, TextBox};
use std::ops::Range;
use std::sync::{Arc, LazyLock};

mod format;
mod list;
mod rewrite;
mod rows;
pub(crate) use format::put_look;
pub use list::{ListKey, list_key, mark};
pub(crate) use list::{marks, toggle_list};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub range: Range<usize>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub font: Option<String>,
    pub size: Option<f32>,
    pub color: Option<Color>,
    pub link: Option<String>,
}
/// Two that are equal have the same hash, as far as sizes are numbers.
impl std::hash::Hash for Run {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.range.hash(state);
        (self.bold, self.italic, self.underline).hash(state);
        self.font.hash(state);
        // The two zeros are equal.
        self.size.map(|s| (s + 0.).to_bits()).hash(state);
        (self.color, &self.link).hash(state);
    }
}
/// Keep the runs of a label so that its copies share them. Most labels have
/// none, and all of those share one empty list: every edit copies many of them.
pub(crate) fn kept(runs: Vec<Run>) -> Arc<Vec<Run>> {
    static NONE: LazyLock<Arc<Vec<Run>>> = LazyLock::new(Default::default);
    if runs.is_empty() {
        return NONE.clone();
    }
    Arc::new(runs)
}
fn attr<'a>(mut s: &'a str, key: &str) -> Option<&'a str> {
    while !s.trim_start().is_empty() {
        s = s.trim_start();
        let end = s
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(s.len());
        let name = &s[..end];
        s = s[end..].trim_start();
        let Some(tail) = s.strip_prefix('=') else {
            if key == "reversed" && name.eq_ignore_ascii_case(key) {
                return Some("");
            }
            continue;
        };
        let tail = tail.trim_start();
        let (value, rest) = if let Some(c @ ('\'' | '"')) = tail.chars().next() {
            tail[1..].split_once(c)?
        } else {
            tail.split_once(char::is_whitespace).unwrap_or((tail, ""))
        };
        if name.eq_ignore_ascii_case(key) {
            return Some(value);
        }
        s = rest;
    }
    None
}
fn apply(run: &mut Run, k: &str, v: &str) {
    let v = v.trim();
    match k.trim() {
        "font-weight" => {
            run.bold = match v.parse::<f32>() {
                Ok(weight) => weight >= 600.,
                Err(_) => matches!(v, "bold" | "bolder"),
            }
        }
        "font-style" => run.italic = v.starts_with("italic") || v.starts_with("oblique"),
        "text-decoration" | "text-decoration-line" => {
            run.underline |= v.split_whitespace().any(|w| w == "underline")
        }
        "color" => {
            run.color = v
                .parse::<svgtypes::Color>()
                .ok()
                .map(|c| [c.red, c.green, c.blue, c.alpha])
                .or_else(|| crate::formats::color(v))
                .or(run.color)
        }
        "font-family" if v.len() <= 96 => run.font = Some(v.trim_matches(['\'', '"']).into()),
        "font-size" => {
            if let Ok(n) = v.trim_end_matches("px").parse::<f32>()
                && n.is_finite()
            {
                run.size = Some(n.clamp(1., 512.))
            }
        }
        _ => {}
    }
}
/// False when the label is full and something is left out.
fn push(t: &mut TextBox, run: &Run, value: &str) -> bool {
    let start = t.text.len();
    let fits = &value[..value.floor_char_boundary(4096 - start)];
    let whole = fits.len() == value.len();
    t.text.push_str(fits);
    if fits.is_empty() {
        return whole;
    }
    if t.runs.len() >= 128 {
        if let Some(last) = t.runs.last_mut() {
            last.range.end = t.text.len();
        }
        return whole;
    }
    if let Some(last) = t.runs.last_mut()
        && last.range.end == start
        && last.bold == run.bold
        && last.italic == run.italic
        && last.underline == run.underline
        && last.font == run.font
        && last.size == run.size
        && last.color == run.color
        && last.link == run.link
    {
        last.range.end = t.text.len();
    } else {
        t.runs.push(Run {
            range: start..t.text.len(),
            ..run.clone()
        });
    }
    whole
}
fn tag_parts(tag: &str) -> (&str, &str) {
    let tag = tag.trim_end_matches('/');
    tag.split_once(char::is_whitespace).unwrap_or((tag, ""))
}

fn end_of_tag(input: &str) -> Option<usize> {
    let mut quoted = None;
    for (i, c) in input.char_indices() {
        if let Some(q) = quoted {
            if c == q {
                quoted = None;
            }
        } else if matches!(c, '\'' | '"') {
            quoted = Some(c);
        } else if c == '>' {
            return Some(i);
        }
    }
    None
}
/// What `read` comes across, with the place in the text where it is.
enum Seen<'a> {
    /// A piece of text and where it is in the markup.
    Text(Range<usize>, Range<usize>),
    /// A `<br>`, and where its line break is in the text.
    Break(Range<usize>, usize),
    /// The bullet or the number of a row, after the row was opened.
    Mark(Range<usize>),
    /// The next tag that opens or closes, and where it is in the markup.
    Tag(Range<usize>),
    Open(&'a str, &'a str, usize),
    Close(&'a str, usize),
}

pub fn rich(t: &mut TextBox, raw: &str) {
    read(t, raw, &mut |_| {});
}

/// Add `text`, a part of the markup `raw`.
fn piece(t: &mut TextBox, run: &Run, raw: &str, text: &str, seen: &mut dyn FnMut(Seen)) -> bool {
    let start = t.text.len();
    let whole = push(t, run, &html_escape::decode_html_entities(text));
    let at = text.as_ptr() as usize - raw.as_ptr() as usize;
    seen(Seen::Text(at..at + text.len(), start..t.text.len()));
    whole
}

fn read(t: &mut TextBox, raw: &str, seen: &mut dyn FnMut(Seen)) {
    read_all(t, raw, seen);
    let end = t.text.trim_end_matches('\n').len();
    cut(t, end);
}

/// Keep the text up to `end`.
fn cut(t: &mut TextBox, end: usize) {
    t.text.truncate(end);
    t.runs.retain(|r| r.range.start < end);
    if let Some(r) = t.runs.last_mut() {
        r.range.end = end;
    }
}

/// The label is too long to be read to its end, so its words must not change:
/// the rest of them would go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TooLong;

impl std::fmt::Display for TooLong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the label is too long to be changed")
    }
}
impl std::error::Error for TooLong {}

/// The requested text would discard markup that cannot be reconstructed.
#[derive(Clone, Copy, Debug)]
pub struct UnsafeEdit;

impl std::fmt::Display for UnsafeEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cannot preserve the structure of this label")
    }
}
impl std::error::Error for UnsafeEdit {}

/// Is there more in the markup than `rich` reads?
pub(crate) fn is_cut(raw: &str) -> bool {
    !read_all(&mut TextBox::default(), raw, &mut |_| {})
}

/// What a label has besides words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Inside {
    pub list: bool,
    pub table: bool,
    /// A line from side to side.
    pub rule: bool,
    pub picture: bool,
}

pub(crate) fn inside(raw: &str) -> Inside {
    let mut out = Inside::default();
    read_all(&mut TextBox::default(), raw, &mut |s| {
        if let Seen::Open(name, ..) = s {
            match name {
                "li" => out.list = true,
                "table" | "td" | "th" => out.table = true,
                "hr" => out.rule = true,
                "img" => out.picture = true,
                _ => {}
            }
        }
    });
    out
}

/// Lists and tables, and what they are made of.
const NEST: [&str; 11] = [
    "ul", "ol", "li", "table", "thead", "tbody", "tfoot", "tr", "td", "th", "caption",
];

fn is_white(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_whitespace())
}

/// The name of the tag at the start, with the slash of one that closes.
fn next_tag(tail: &str) -> &str {
    let name = tail.strip_prefix('/').unwrap_or(tail);
    let rest = name.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
    &tail[..tail.len() - rest.len()]
}

/// The words between two tags in a row of a list or in a cell, without the
/// white space that only sets out the markup: the one between two blocks, and
/// line breaks with their indent beside a block. Other spaces were written.
fn in_a_row<'a>(text: &'a str, before: &str, after: &str) -> &'a str {
    let bare = |tag: &str| tag.strip_prefix('/').unwrap_or(tag).to_ascii_lowercase();
    let is_block = |name: &str| NEST.contains(&name) || matches!(name, "div" | "p" | "hr");
    let (open, close) = (bare(before), bare(after));
    let (starts, ends) = (is_block(&open), is_block(&close));
    // A space in an empty row is one that somebody typed.
    let empty = open == close && !before.starts_with('/') && after.starts_with('/');
    if starts && ends && !empty && is_white(text) {
        return &text[text.len()..];
    }
    let mut out = text;
    if starts || open == "br" {
        let rest = out.trim_ascii_start();
        if out[..out.len() - rest.len()].contains('\n') {
            out = rest;
        }
    }
    if ends || close == "br" {
        let kept = out.trim_ascii_end().len();
        if let Some(i) = out[kept..].find('\n') {
            out = &out[..kept + i];
        }
    }
    out
}

/// A space that was typed is written so that it is not seen as indent. `words`
/// is markup for the place between `head` and `tail`, in a row or a cell.
fn typed(mut words: String, head: &str, tail: &str) -> String {
    let head = head.trim_ascii_end();
    let open = head.rfind('<').filter(|_| head.ends_with('>'));
    let before = open.map_or("", |i| next_tag(&head[i + 1..]));
    let after = tail.trim_ascii_start().strip_prefix('<');
    let after = after.map_or("", next_tag);
    if is_white(&words) && in_a_row(&words, before, after).is_empty() {
        first_as_entity(&mut words, 0);
    }
    words
}

/// The white space at this place as `&#32;`. How much longer that is.
fn first_as_entity(markup: &mut String, at: usize) -> usize {
    let long = markup.len();
    if let Some(b) = markup.as_bytes().get(at).copied()
        && b.is_ascii_whitespace()
    {
        markup.replace_range(at..=at, &format!("&#{b};"));
    }
    markup.len() - long
}

/// Markup that was made anew and has no indent: all its spaces were typed.
fn all_typed(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some((words, tail)) = rest.split_once('<') {
        let words = typed(words.to_owned(), &out, &rest[words.len()..]);
        out.push_str(&words);
        let end = end_of_tag(tail).map_or(tail.len(), |i| i + 1);
        out.push('<');
        out.push_str(&tail[..end]);
        rest = &tail[end..];
    }
    out + rest
}

/// Count direct items for reversed lists without a start, in opening order.
fn list_counts(mut input: &str) -> Vec<i64> {
    let mut counts = Vec::new();
    let mut stack = Vec::new();
    while let Some((_, tail)) = input.split_once('<') {
        if let Some(comment) = tail.strip_prefix("!--") {
            input = comment.split_once("-->").map_or("", |(_, rest)| rest);
            continue;
        }
        let Some(end) = end_of_tag(tail) else { break };
        input = &tail[end + 1..];
        let (name, _) = tag_parts(tail[..end].trim_end());
        match name.to_ascii_lowercase().as_str() {
            "ol" | "ul" => {
                stack.push(counts.len());
                counts.push(0);
            }
            "/ol" | "/ul" => {
                stack.pop();
            }
            "li" => {
                if let Some(&i) = stack.last() {
                    counts[i] += 1;
                }
            }
            _ => {}
        }
    }
    counts
}

fn ordinal(mut n: i64, kind: &str) -> String {
    let mut out = String::new();
    match kind {
        "a" | "A" if n > 0 => {
            while n > 0 {
                n -= 1;
                out.insert(0, (b'A' + (n % 26) as u8) as char);
                n /= 26;
            }
        }
        "i" | "I" if (1..4000).contains(&n) => {
            for (value, digits) in [
                (1000, "M"),
                (900, "CM"),
                (500, "D"),
                (400, "CD"),
                (100, "C"),
                (90, "XC"),
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ] {
                while n >= value {
                    out.push_str(digits);
                    n -= value;
                }
            }
        }
        _ => return n.to_string(),
    }
    if matches!(kind, "a" | "i") {
        out.make_ascii_lowercase();
    }
    out
}

/// A line of its own in bold letters, as in draw.io's text box.
fn is_heading(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

/// `read` with the line breaks at the end. False when some text is left out.
fn read_all(t: &mut TextBox, raw: &str, seen: &mut dyn FnMut(Seen)) -> bool {
    t.text.clear();
    t.runs.clear();
    let mut run = Run::default();
    let mut stack = Vec::new();
    let mut input = &raw[..raw.floor_char_boundary(16384)];
    let mut whole = input.len() == raw.len();
    let mut lists = Vec::new();
    let mut counts = if input.to_ascii_lowercase().contains("reversed") {
        list_counts(input)
    } else {
        Vec::new()
    }
    .into_iter();
    let number = |attrs: &str, key: &str| attr(attrs, key)?.trim().parse::<i64>().ok();
    // The lists and tables that are open, with their rows and cells.
    let mut nest: Vec<String> = Vec::new();
    // Where the last mark ends.
    let mut marked = None;
    // The tag before the text that is read.
    let mut before = String::new();
    let mut ignored = 0usize;
    while !input.is_empty() && t.text.len() < 4096 {
        let (head, tail) = match input.split_once('<') {
            Some((head, tail)) => (head, Some(tail)),
            None => (input, None),
        };
        // White space between the rows of a list or a table is no text.
        let words = match nest.last().map(String::as_str) {
            None => Some(head),
            Some("li" | "td" | "th" | "caption") => {
                Some(in_a_row(head, &before, tail.map_or("", next_tag)))
            }
            Some(_) => Some(head).filter(|head| !is_white(head)),
        };
        if let Some(words) = words {
            whole &= piece(t, &run, raw, words, seen);
        }
        let Some(tail) = tail else {
            input = "";
            break;
        };
        input = tail;
        if let Some(comment) = tail.strip_prefix("!--") {
            input = comment.split_once("-->").map_or("", |(_, rest)| rest);
            before.clear();
            continue;
        }
        if !tail.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            before.clear();
            whole &= push(t, &run, "<");
            continue;
        }
        let Some(i) = end_of_tag(tail) else {
            whole &= push(t, &run, "<");
            whole &= push(t, &run, &html_escape::decode_html_entities(tail));
            break;
        };
        let tag = tail[..i].trim_end();
        input = &tail[i + 1..];
        let (name, attrs) = tag_parts(tag);
        let name = name.to_ascii_lowercase();
        before.clone_from(&name);
        if tag.ends_with('/') && !matches!(name.as_str(), "br" | "hr") {
            continue;
        }
        if matches!(name.as_str(), "script" | "style") {
            let close = format!("</{name}");
            let Some(i) = input.to_ascii_lowercase().find(&close) else {
                break;
            };
            input = input[i..].split_once('>').map_or("", |(_, tail)| tail);
            continue;
        }
        if name == "br"
            || ((matches!(
                name.as_str(),
                "div" | "/div" | "p" | "/p" | "li" | "/li" | "tr" | "/tr" | "hr"
            ) || is_heading(&name)
                // A line break that follows in the markup is enough.
                || name.strip_prefix('/').is_some_and(is_heading)
                    && !input.starts_with(['\r', '\n']))
                && !t.text.is_empty()
                && !t.text.ends_with('\n')
                // The first paragraph of a row stands beside its mark.
                && !(marked == Some(t.text.len()) && matches!(name.as_str(), "div" | "p")))
        {
            if name == "br" {
                let at = tail.as_ptr() as usize - raw.as_ptr() as usize;
                seen(Seen::Break(at - 1..at + i + 1, t.text.len()));
            }
            whole &= push(t, &run, "\n");
        }
        let at = tail.as_ptr() as usize - raw.as_ptr() as usize;
        seen(Seen::Tag(at - 1..at + i + 1));
        match name.strip_prefix('/') {
            Some(name) => seen(Seen::Close(name, t.text.len())),
            None => seen(Seen::Open(&name, attrs, t.text.len())),
        }
        if matches!(name.as_str(), "td" | "th") && !t.text.is_empty() && !t.text.ends_with('\n') {
            whole &= push(t, &run, " ");
        }
        if matches!(name.as_str(), "ol" | "ul") {
            let count = counts.next().unwrap_or(1);
            let reversed = attr(attrs, "reversed").is_some();
            let first = number(attrs, "start").unwrap_or(if reversed { count } else { 1 });
            let kind = attr(attrs, "type").unwrap_or("1");
            lists.push((name == "ol").then_some((first, if reversed { -1 } else { 1 }, kind)));
        } else if matches!(name.as_str(), "/ol" | "/ul") {
            lists.pop();
        }
        if name == "li" {
            let start = t.text.len();
            if let Some(Some((n, step, kind))) = lists.last_mut() {
                *n = number(attrs, "value").unwrap_or(*n);
                whole &= push(t, &run, &format!("{}. ", ordinal(*n, kind)));
                *n = n.saturating_add(*step);
            } else {
                whole &= push(t, &run, "• ");
            }
            marked = Some(t.text.len());
            seen(Seen::Mark(start..t.text.len()));
        }
        if let Some(name) = name.strip_prefix('/') {
            if let Some(i) = nest.iter().rposition(|open| open == name) {
                nest.truncate(i);
            }
        } else if NEST.contains(&name.as_str()) {
            nest.push(name.clone());
        }
        if let Some(close) = name.strip_prefix('/') {
            if ignored > 0 {
                ignored -= 1;
            } else if let Some(pos) = stack
                .iter()
                .rposition(|(tag, _): &(String, Run)| tag == close)
            {
                run = stack[pos].1.clone();
                stack.truncate(pos);
            }
            continue;
        }
        if !matches!(
            name.as_str(),
            "b" | "strong" | "i" | "em" | "u" | "ins" | "span" | "font" | "a" | "div" | "p" | "li"
        ) && !is_heading(&name)
        {
            continue;
        }
        if stack.len() >= 24 {
            ignored += 1;
            continue;
        }
        stack.push((name.clone(), run.clone()));
        match name.as_str() {
            "b" | "strong" => run.bold = true,
            "i" | "em" => run.italic = true,
            "u" | "ins" => run.underline = true,
            name if is_heading(name) => run.bold = true,
            "a" => {
                if let Some(url) = attr(attrs, "href").filter(|v| {
                    v.len() <= 512 && (v.starts_with("https://") || v.starts_with("http://"))
                }) {
                    run.link = Some(url.replace("&amp;", "&"));
                    run.color = Some([0, 118, 174, 255]);
                }
            }
            "font" => {
                for (name, prop) in [
                    ("face", "font-family"),
                    ("color", "color"),
                    ("size", "font-size"),
                ] {
                    if let Some(v) = attr(attrs, name) {
                        if name == "size" {
                            if let Ok(level) = v.parse::<i16>() {
                                let level = if v.starts_with(['+', '-']) {
                                    level.saturating_add(3)
                                } else {
                                    level
                                };
                                run.size = Some(
                                    [10., 13., 16., 18., 24., 32., 48.]
                                        [level.clamp(1, 7) as usize - 1],
                                );
                            }
                        } else {
                            apply(&mut run, prop, v)
                        }
                    }
                }
            }
            _ => {}
        }
        if let Some(css) = attr(attrs, "style") {
            for (k, v) in css.split(';').filter_map(|s| s.split_once(':')) {
                apply(&mut run, k, v)
            }
        }
    }
    // What is left may be nothing but the ends of elements.
    let mut rest = TextBox::default();
    whole
        && (t.text.len() < 4096
            || (read_all(&mut rest, input, &mut |_| {}) && rest.text.is_empty()))
}
/// A label from top to bottom, as a browser lays out its paragraphs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Block {
    Text {
        range: Range<usize>,
        /// None for the side that the label has.
        align: Option<Align>,
        left: f32,
        right: f32,
    },
    /// The largest of the margins that touch counts.
    Margin(f32),
    Space(f32),
    /// A line from side to side.
    Rule {
        height: f32,
        color: Color,
        left: f32,
        right: f32,
    },
}

/// Does a label have a line between its parts?
pub(crate) fn has_rule(html: &str) -> bool {
    html.match_indices('<').any(|(i, _)| {
        html.as_bytes()
            .get(i + 1..i + 3)
            .is_some_and(|tag| tag.eq_ignore_ascii_case(b"hr"))
    })
}

fn css(attrs: &str) -> impl Iterator<Item = (&str, &str)> {
    attr(attrs, "style")
        .unwrap_or_default()
        .split(';')
        .filter_map(|d| d.split_once(':'))
        .map(|(k, v)| (k.trim(), v.trim()))
}

/// A length in pixels, for letters of the size `em`.
fn length(v: &str, em: f32) -> Option<f32> {
    let v = v.trim();
    let n = match v.strip_suffix("em") {
        Some(n) => n.trim().parse::<f32>().ok()? * em,
        None => v.strip_suffix("px").unwrap_or(v).trim().parse().ok()?,
    };
    n.is_finite().then(|| n.clamp(0., 1000.))
}

/// The top, right, bottom and left of `margin` or `padding`.
fn sides(attrs: &str, name: &str, em: f32, usual: [f32; 4]) -> [f32; 4] {
    let mut out = usual;
    for (key, value) in css(attrs) {
        let Some(side) = key.strip_prefix(name) else {
            continue;
        };
        if side.is_empty() {
            let v: Vec<_> = value
                .split_whitespace()
                .filter_map(|v| length(v, em))
                .collect();
            out = match v[..] {
                [all] => [all; 4],
                [y, x] => [y, x, y, x],
                [top, x, bottom] => [top, x, bottom, x],
                [top, right, bottom, left] => [top, right, bottom, left],
                _ => out,
            };
        } else if let Some(i) = ["-top", "-right", "-bottom", "-left"]
            .iter()
            .position(|s| *s == side)
            && let Some(v) = length(value, em)
        {
            out[i] = v;
        }
    }
    out
}

/// A paragraph that is still open.
struct Level {
    name: String,
    align: Option<Align>,
    left: f32,
    right: f32,
    /// The padding and the margin below it.
    below: (f32, f32),
    /// A height of its own, for one without text, and how many blocks there
    /// were before it.
    height: Option<f32>,
    before: usize,
}

struct Blocks {
    out: Vec<Block>,
    open: Vec<Level>,
    /// Where the text that has no block yet starts.
    start: usize,
    /// Is there a `<br>` in it?
    broke: bool,
    em: f32,
}

impl Blocks {
    fn around(&self) -> (Option<Align>, f32, f32) {
        self.open
            .last()
            .map_or((None, 0., 0.), |l| (l.align, l.left, l.right))
    }

    /// The text up to `at` belongs to the paragraph that is open.
    fn flush(&mut self, text: &str, at: usize) {
        let mut range = self.start..at;
        self.start = at;
        let broke = std::mem::take(&mut self.broke);
        // The end of a paragraph adds no line of its own.
        let piece = &text[range.clone()];
        let piece = piece.strip_suffix('\n').unwrap_or(piece);
        range.end = range.start + piece.len();
        if !broke {
            // White space between two paragraphs.
            let bare = |c: char| c.is_ascii_whitespace();
            range.start += piece.len() - piece.trim_start_matches(bare).len();
            range.end = range.start + piece.trim_matches(bare).len();
            if range.is_empty() {
                return;
            }
        }
        let (align, left, right) = self.around();
        self.out.push(Block::Text {
            range,
            align,
            left,
            right,
        });
    }

    fn open(&mut self, name: &str, attrs: &str) {
        let em = self.em;
        let (mut align, left, right) = self.around();
        if name == "hr" {
            let [top, r, bottom, l] = sides(attrs, "margin", em, [em / 2., 0., em / 2., 0.]);
            let solid = css(attrs).any(|(k, v)| k.starts_with("border") && v.contains("solid"));
            let color = css(attrs)
                .find(|(k, _)| *k == "border-color")
                .map(|(_, v)| v)
                .or_else(|| attr(attrs, "color"))
                .and_then(crate::formats::color)
                .unwrap_or(if solid {
                    [128, 128, 128, 255]
                } else {
                    [154, 154, 154, 255]
                });
            let height = attr(attrs, "size")
                .and_then(|v| length(v, em))
                .unwrap_or(2.)
                .max(1.);
            self.out.push(Block::Margin(top));
            self.out.push(Block::Rule {
                height,
                color,
                left: left + l,
                right: right + r,
            });
            self.out.push(Block::Margin(bottom));
            return;
        }
        if self.open.len() >= 24 {
            return;
        }
        let usual = if name == "p" { em } else { 0. };
        let margin = sides(attrs, "margin", em, [usual, 0., usual, 0.]);
        let padding = sides(attrs, "padding", em, [0.; 4]);
        let wanted = css(attrs)
            .filter(|(k, _)| *k == "text-align")
            .last()
            .map(|(_, v)| v)
            .or_else(|| attr(attrs, "align"));
        align = match wanted {
            Some("left") => Some(Align::Left),
            Some("center") => Some(Align::Center),
            Some("right") => Some(Align::Right),
            _ => align,
        };
        self.out.push(Block::Margin(margin[0]));
        if padding[0] > 0. {
            self.out.push(Block::Space(padding[0]));
        }
        self.open.push(Level {
            name: name.into(),
            align,
            left: left + margin[3] + padding[3],
            right: right + margin[1] + padding[1],
            below: (padding[2], margin[2]),
            height: css(attrs)
                .find(|(k, _)| *k == "height")
                .and_then(|(_, v)| length(v, em)),
            before: self.out.len(),
        });
    }

    fn close(&mut self, name: &str) {
        let Some(i) = self.open.iter().rposition(|l| l.name == name) else {
            return;
        };
        let level = &self.open[i];
        let ((space, margin), height) = (level.below, level.height);
        let empty = self.out.len() == level.before;
        self.open.truncate(i);
        let space = space + height.filter(|_| empty).unwrap_or(0.);
        if space > 0. {
            self.out.push(Block::Space(space));
        }
        self.out.push(Block::Margin(margin));
    }
}

/// The text of a label, and its paragraphs with the lines between them.
pub(crate) fn parts(html: &str, em: f32) -> (String, Vec<Block>) {
    let mut t = TextBox::default();
    // Collect first: the text is complete only at the end.
    enum Step {
        Break,
        Open(String, String),
        Close(String),
    }
    let mut steps = Vec::new();
    let mut mark = 0..0;
    read(&mut t, html, &mut |s| match s {
        Seen::Mark(at) => mark = at,
        Seen::Break(_, at) => steps.push((at, Step::Break)),
        Seen::Open(name @ ("p" | "div" | "hr"), attrs, at) => {
            // The mark of a row is a part of its first paragraph.
            let beside = name != "hr" && !mark.is_empty() && mark.end == at;
            let at = if beside { mark.start } else { at };
            steps.push((at, Step::Open(name.into(), attrs.into())));
        }
        Seen::Close(name @ ("p" | "div"), at) => steps.push((at, Step::Close(name.into()))),
        _ => {}
    });
    let mut blocks = Blocks {
        out: Vec::new(),
        open: Vec::new(),
        start: 0,
        broke: false,
        em,
    };
    for (at, step) in steps {
        // Line breaks at the end of a label are left out of its text.
        let at = at.min(t.text.len());
        match step {
            Step::Break => blocks.broke = true,
            Step::Open(name, attrs) => {
                blocks.flush(&t.text, at);
                blocks.open(&name, &attrs);
            }
            Step::Close(name) => {
                blocks.flush(&t.text, at);
                blocks.close(&name);
            }
        }
    }
    blocks.flush(&t.text, t.text.len());
    (t.text, blocks.out)
}

// Update only values consumed by the rich label parser. Keep original links,
// text, unrecognised attributes and the enclosing markup byte for byte.
pub(crate) fn recolor(html: &str, map: impl Fn(Color) -> Color) -> Option<std::sync::Arc<str>> {
    let mut out = String::new();
    let mut copied = 0;
    let mut rest = html;
    while let Some((_, after)) = rest.split_once('<') {
        let Some(end) = end_of_tag(after) else { break };
        let tag = &after[..end];
        rest = &after[end + 1..];
        let Some((name, attrs)) = tag.split_once(char::is_whitespace) else {
            continue;
        };
        let font = if name.eq_ignore_ascii_case("font") {
            attr(attrs, "color")
        } else {
            None
        };
        let css = attr(attrs, "style")
            .unwrap_or_default()
            .split(';')
            .filter_map(|s| s.split_once(':'))
            .filter(|(k, _)| k.trim() == "color")
            .map(|(_, v)| v);
        let mut values = font.into_iter().chain(css).collect::<Vec<_>>();
        values.sort_by_key(|v| v.as_ptr());
        for raw in values {
            let v = raw.trim();
            let mut run = Run::default();
            apply(&mut run, "color", v);
            let Some(c) = run.color else { continue };
            let next = map(c);
            if next == c {
                continue;
            }
            let i = v.as_ptr() as usize - html.as_ptr() as usize;
            out.push_str(&html[copied..i]);
            let [r, g, b, a] = next;
            out.push_str(&format!("#{r:02x}{g:02x}{b:02x}"));
            if a < 255 {
                out.push_str(&format!("{a:02x}"));
            }
            copied = i + v.len();
        }
    }
    if copied == 0 {
        return None;
    }
    out.push_str(&html[copied..]);
    Some(out.into())
}

/// Something that formatting inside a label can say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    Bold,
    Italic,
    Underline,
    Font,
    Size,
    Color,
    Link,
}

/// Does this property of a style say what `css` does?
fn says(key: &str, css: &str) -> bool {
    key.eq_ignore_ascii_case(css)
        || css == "text-decoration" && key.eq_ignore_ascii_case("text-decoration-line")
}

/// A `text-decoration` as two: the line under the words, and those through and
/// over them. Each keeps its color and the like.
fn lines_of(value: &str) -> (Option<String>, Option<String>) {
    let is = |word: &str, line: &str| word.eq_ignore_ascii_case(line);
    let under = |w: &str| is(w, "underline");
    let other = |w: &str| is(w, "line-through") || is(w, "overline");
    let only = |mine: &dyn Fn(&str) -> bool, not: &dyn Fn(&str) -> bool| {
        let words = || value.split_whitespace();
        let kept: Vec<_> = words().filter(|w| !not(w)).collect();
        words().any(mine).then(|| kept.join(" "))
    };
    (only(&under, &other), only(&other, &under))
}

/// The markup without one kind of formatting, or None when it has none of it.
/// Everything else stays byte for byte. A `<b>` becomes a `<span>`, so that
/// its attributes and its end still fit.
pub(crate) fn without(html: &str, part: Part) -> Option<String> {
    let (tags, css, font): (&[&str], &str, Option<&str>) = match part {
        Part::Bold => (&["b", "strong"], "font-weight", None),
        Part::Italic => (&["i", "em"], "font-style", None),
        Part::Underline => (&["u", "ins"], "text-decoration", None),
        Part::Font => (&[], "font-family", Some("face")),
        Part::Size => (&[], "font-size", Some("size")),
        Part::Color => (&[], "color", Some("color")),
        Part::Link => (&["a"], "", None),
    };
    let at = |s: &str| s.as_ptr() as usize - html.as_ptr() as usize;
    let mut cuts: Vec<(Range<usize>, String)> = Vec::new();
    let mut rest = html;
    while let Some((_, after)) = rest.split_once('<') {
        if let Some(comment) = after.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, tail)| tail);
            continue;
        }
        if !after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            rest = after;
            continue;
        }
        let Some(end) = end_of_tag(after) else { break };
        let tag = &after[..end];
        rest = &after[end + 1..];
        let (name, attrs) = tag_parts(tag);
        let bare = name.strip_prefix('/').unwrap_or(name);
        if tags.iter().any(|t| bare.eq_ignore_ascii_case(t)) {
            cuts.push((at(bare)..at(bare) + bare.len(), "span".into()));
        }
        if part == Part::Bold && is_heading(&bare.to_ascii_lowercase()) {
            // It stays a line of its own.
            cuts.push((at(bare)..at(bare) + bare.len(), "div".into()));
        }
        if let Some(key) = font.filter(|_| bare.eq_ignore_ascii_case("font"))
            && let Some(value) = attr(attrs, key)
        {
            // From the name of the attribute to the quote after its value.
            let start = at(value) - at(attrs);
            let head = attrs[..start].trim_end_matches(['\'', '"']);
            let head = head.trim_end().trim_end_matches('=').trim_end();
            let from = at(attrs) + head.len() - key.len();
            let mut to = at(value) + value.len();
            if attrs[..start].ends_with(['\'', '"']) {
                to += 1;
            }
            cuts.push((from..to, String::new()));
        }
        if let Some(style) = attr(attrs, "style") {
            let left = |d: &str| {
                let own = d.split_once(':');
                match own.filter(|(k, _)| says(k.trim(), css)) {
                    Some((k, v)) if part == Part::Underline => {
                        let (under, others) = lines_of(v);
                        if under.is_none() {
                            return Some(d.to_owned());
                        }
                        others.map(|v| format!("{k}: {v}"))
                    }
                    Some(_) => None,
                    None => Some(d.to_owned()),
                }
            };
            let kept: Vec<_> = style.split(';').filter_map(left).collect();
            let kept = kept.join(";");
            if kept != style {
                cuts.push((at(style)..at(style) + style.len(), kept));
            }
        }
    }
    if cuts.is_empty() {
        return None;
    }
    cuts.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(html.len());
    let mut copied = 0;
    for (range, new) in cuts {
        out.push_str(&html[copied..range.start]);
        out.push_str(&new);
        copied = range.end;
    }
    out.push_str(&html[copied..]);
    Some(out)
}

/// A label after an edit.
pub(crate) struct Changed {
    pub html: Arc<str>,
    pub runs: Vec<Run>,
    /// What it reads as. The rows of a list are numbered in their order, and a
    /// table has all of its cells, whatever was written.
    pub text: String,
}

/// Change the text of a label from `old` to `new` and keep its markup. Never
/// edit tag attributes (in particular link targets). True when a table or the
/// like had to go. None when the label is too large.
pub(crate) fn replace_text(raw: &str, old: &str, new: &str) -> Option<(Changed, bool)> {
    let same = rewrite::same(old, new);
    let has_list = list::has_list(raw);
    let written = if has_list {
        list::written_marks(raw)
    } else {
        0
    };
    // A new row of a list must not be a row of words that only looks like one.
    let real = |c: &Changed| !has_list || list::written_marks(&c.html) <= written;
    // Several changes are not one long one: each belongs to its own words.
    rewrite::one_by_one(raw, old, new, &same)
        .filter(real)
        .or_else(|| replace_part(raw, old, new, false).filter(real))
        .or_else(|| replace_rows(raw, old, new).filter(real))
        .or_else(|| rewrite::mixed(raw, old, new, &same).filter(real))
        .map(|changed| (changed, false))
        .or_else(|| {
            if !has_list {
                return None;
            }
            let anew = list::by_rows(raw, old, new, &same);
            if anew.as_ref().is_some_and(|(_, dropped)| !dropped) {
                return anew;
            }
            // The rows made anew would cost a line, a picture or a table.
            let kept = rows::in_place(raw, old, new, &same).filter(real);
            kept.map(|changed| (changed, false)).or(anew)
        })
        .or_else(|| rewrite::rebuild(raw, old, new, &same))
}

fn replace_rows(raw: &str, old: &str, new: &str) -> Option<Changed> {
    if old.matches('\n').count() != new.matches('\n').count() {
        return None;
    }
    // Several rows changed: one after the other.
    let mut last: Option<Changed> = None;
    for (i, row) in new.split('\n').enumerate() {
        let (raw, from) = last
            .as_ref()
            .map_or((raw, old), |c| (&*c.html, c.text.as_str()));
        let mut rows: Vec<&str> = from.split('\n').collect();
        let now = rows.get_mut(i)?;
        if *now == row {
            continue;
        }
        *now = row;
        last = Some(replace_part(raw, from, &rows.join("\n"), false)?);
    }
    last
}

/// The first of the ways to see a change that the markup allows. With `mixed`
/// also new words for some that look different.
fn replace_part(raw: &str, old: &str, new: &str, mixed: bool) -> Option<Changed> {
    let start = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let tail = old[start..]
        .chars()
        .rev()
        .zip(new[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let mut pieces = Vec::new();
    let (mut depth, mut links) = (0usize, 0usize);
    let around = |name: &str| !matches!(name, "br" | "hr");
    let mut open: Vec<String> = Vec::new();
    let between = |open: &[String]| {
        open.last().is_some_and(|name| {
            matches!(
                name.as_str(),
                "ul" | "ol" | "table" | "thead" | "tbody" | "tfoot" | "tr"
            )
        })
    };
    let in_row = |open: &[String]| {
        let near = open.iter().rfind(|name| NEST.contains(&name.as_str()));
        near.is_some_and(|name| matches!(name.as_str(), "li" | "td" | "th" | "caption"))
    };
    read_all(&mut TextBox::default(), raw, &mut |s| match s {
        Seen::Text(at, text) => pieces.push(Piece {
            at,
            text,
            depth,
            link: links > 0,
            between: between(&open),
            in_row: in_row(&open),
        }),
        Seen::Break(at, n) => pieces.push(Piece {
            at,
            text: n..n + 1,
            depth,
            link: links > 0,
            between: between(&open),
            in_row: in_row(&open),
        }),
        Seen::Open(name, ..) if around(name) => {
            depth += 1;
            if !matches!(name, "img" | "input" | "wbr" | "col") {
                open.push(name.to_owned());
            }
            links += usize::from(name == "a");
        }
        Seen::Close(name, _) if around(name) => {
            depth = depth.saturating_sub(1);
            if let Some(i) = open.iter().rposition(|n| n == name) {
                open.truncate(i);
            }
            links = links.saturating_sub(usize::from(name == "a"));
        }
        _ => {}
    });
    let gone = start..old.len() - tail;
    // The last cells of a row of a table went with a line break.
    let row_gone = old[gone.clone()].contains('\n') && without_empty(raw, "tr").is_none();
    changes(old, gone, &new[start..new.len() - tail])
        .into_iter()
        .flat_map(|(gone, added)| {
            places(raw, &pieces, &gone)
                .into_iter()
                .filter_map(|touched| change(raw, &pieces, touched, (&gone, &added), mixed))
                .collect::<Vec<_>>()
        })
        // A line break at the end of a paragraph shows only with another.
        .flat_map(|(html, at)| {
            let mut more = html.clone();
            more.insert_str(at, "<br>");
            // A row of a list goes with its bullet.
            let shorter = without_empty(&html, "li").map(without_empty_lists);
            let rows = row_gone.then(|| without_empty(&html, "tr")).flatten();
            rows.into_iter().chain([html, more]).chain(shorter)
        })
        // An empty last row goes without a trace: it is not in the text.
        .chain([raw.to_owned()])
        .find_map(|html| fits(html, new))
}

/// The markup without lists that have no rows left.
fn without_empty_lists(mut html: String) -> String {
    let mut from = 0;
    loop {
        let lower = html.to_ascii_lowercase();
        let ends = ["</ul>", "</ol>"];
        let next = ends.iter().filter_map(|e| lower[from..].find(e)).min();
        let Some(end) = next.map(|i| from + i) else {
            return html;
        };
        from = end + 5;
        let head = lower[..end].trim_end();
        let start = head.rfind('<').filter(|i| {
            let tag = &head[*i..];
            tag.ends_with('>') && (tag.starts_with("<ul") || tag.starts_with("<ol"))
        });
        if let Some(start) = start {
            html.replace_range(start..from, "");
            from = start;
        }
    }
}

/// The markup without the rows of a list (`li`) or a table (`tr`) that have no
/// words. None when each of them has some.
fn without_empty(html: &str, name: &str) -> Option<String> {
    let (tag_start, tag_end) = (format!("<{name}"), format!("</{name}>"));
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let (mut copied, mut from) = (0, 0);
    while let Some(start) = lower[from..].find(&tag_start).map(|i| from + i) {
        from = start + 3;
        let Some(end) = lower[from..].find(&tag_end).map(|i| from + i) else {
            break;
        };
        let tag = lower[from..].starts_with(|c: char| c == '>' || c.is_whitespace());
        let Some(open) = end_of_tag(&html[from..end]).filter(|_| tag) else {
            continue;
        };
        let inside = from + open + 1..end;
        let within = &lower[inside.clone()];
        if within.contains(&tag_start) || within.contains("<img") {
            continue;
        }
        let mut words = TextBox::default();
        rich(&mut words, &html[inside]);
        if words.text.trim().is_empty() {
            out.push_str(&html[copied..start]);
            copied = end + tag_end.len();
        }
        from = end;
    }
    (copied > 0).then(|| out + &html[copied..])
}

/// The markup with its formatting, if it reads as `text`.
fn fits(html: String, text: &str) -> Option<Changed> {
    if html.len() > 16384 {
        return None;
    }
    // While a row is typed the text can end with a line break, and there must
    // be one in the markup to go on from.
    let mut parsed = TextBox::default();
    let mut numbers = Vec::new();
    let mut cells = false;
    let whole = read_all(&mut parsed, &html, &mut |s| match s {
        Seen::Mark(at) => numbers.push(at),
        Seen::Open("td" | "th", ..) => cells = true,
        _ => {}
    });
    if !whole {
        return None;
    }
    // Only decimal placeholders may differ from the regenerated number.
    // A changed lettered prefix may be ordinary text typed over the mark.
    numbers.retain(|at| list::decimal_mark(&parsed.text[at.clone()]).is_some());
    let end = reads_as(&parsed.text, &numbers, cells, text)?;
    cut(&mut parsed, end);
    Some(Changed {
        html: html.into(),
        runs: parsed.runs,
        text: parsed.text,
    })
}

/// Where the text of the markup ends, if it is `wanted`. The numbers of a list
/// may be other ones, and a cell without words leaves the space before it.
fn reads_as(text: &str, numbers: &[Range<usize>], cells: bool, wanted: &str) -> Option<usize> {
    let read = text.trim_end_matches('\n');
    let want = wanted.trim_end_matches('\n');
    let end = read.len() + wanted.len() - want.len();
    if text.len() < end {
        return None;
    }
    if read == want {
        return Some(end);
    }
    if (numbers.is_empty() && !cells) || read.matches('\n').count() != want.matches('\n').count() {
        return None;
    }
    let mut at = 0;
    let same = read.split('\n').zip(want.split('\n')).all(|(row, want)| {
        let start = at;
        at += row.len() + 1;
        let number = numbers.iter().find(|n| n.start == start);
        row == want
            || number.is_some_and(|n| {
                let mark = list::decimal_mark(want);
                mark.is_some_and(|m| row[n.len()..] == want[m..])
            })
            || (cells && row.trim_end_matches(' ') == want.trim_end_matches(' '))
    });
    same.then_some(end)
}

pub(crate) fn markup(text: &str) -> String {
    html_escape::encode_text(text).replace('\n', "<br>")
}

/// A part of the markup that makes text, and what it makes.
#[derive(PartialEq)]
struct Piece {
    at: Range<usize>,
    text: Range<usize>,
    /// How many elements are around it.
    depth: usize,
    link: bool,
    /// Right in a list or a table, where no words belong.
    between: bool,
    /// In a row of a list or a cell, where white space can be indent.
    in_row: bool,
}

/// The pieces that an edit of the text touches. Something new in an empty row
/// can go to several places: into a paragraph rather than between two.
fn places<'a>(raw: &str, pieces: &'a [Piece], gone: &Range<usize>) -> Vec<Vec<&'a Piece>> {
    if !gone.is_empty() {
        let touched = |p: &&Piece| {
            let real = !(p.between && p.text.is_empty());
            real && p.text.start < gone.end && p.text.end > gone.start
        };
        return vec![pieces.iter().filter(touched).collect()];
    }
    let mut here: Vec<_> = pieces
        .iter()
        .filter(|p| {
            !raw[p.at.clone()].starts_with('<')
                && p.text.start <= gone.start
                && gone.start <= p.text.end
                && !(p.between && p.text.is_empty())
        })
        .collect();
    // Next to other letters if there are some.
    if let Some(p) = here.iter().find(|p| !p.text.is_empty()) {
        return vec![vec![p]];
    }
    here.sort_by_key(|p| std::cmp::Reverse(p.depth));
    here.truncate(8);
    here.into_iter().map(|p| vec![p]).collect()
}

/// The ways to see a change. A new row between two others can be the end of the
/// first or the start of the second, and only one of them may be possible in the
/// markup. The end of the first comes first, so that a row stays in its part.
/// Of two equal rows the later one goes, as the text before it did not change.
fn changes(old: &str, gone: Range<usize>, added: &str) -> Vec<(Range<usize>, String)> {
    let (mut gone, mut added) = (gone, added.to_owned());
    let mut out = vec![(gone.clone(), added.clone())];
    // Only something new, or something that goes, can be seen in another way.
    while added.is_empty() != gone.is_empty() && out.len() < 8 {
        let moves = if added.is_empty() {
            &old[gone.clone()]
        } else {
            added.as_str()
        };
        let Some(c) = moves.chars().next_back() else {
            break;
        };
        if !old[..gone.start].ends_with(c) {
            break;
        }
        gone = gone.start - c.len_utf8()..gone.end - c.len_utf8();
        if !added.is_empty() {
            added.pop();
            added.insert(0, c);
        }
        let moves = if added.is_empty() {
            &old[gone.clone()]
        } else {
            added.as_str()
        };
        if moves.starts_with('\n') {
            let later = added.is_empty() && old[out[0].0.clone()].starts_with('\n');
            out.insert(usize::from(later), (gone.clone(), added.clone()));
        } else if moves.ends_with('\n') {
            out.push((gone.clone(), added.clone()));
        }
    }
    out
}

/// The markup with `added` in the place of the text `gone`, and where in the
/// markup it ends. `pieces` has every text and line break, first its place in
/// the markup and then in the text.
fn change(
    raw: &str,
    pieces: &[Piece],
    touched: Vec<&Piece>,
    (gone, added): (&Range<usize>, &str),
    mixed: bool,
) -> Option<(String, usize)> {
    let is_text = |at: &Range<usize>| !raw[at.clone()].starts_with('<');
    // New words for differently formatted ones, or for the whole label: see
    // first whether each row can be changed for itself.
    let texts = touched
        .iter()
        .filter(|p| is_text(&p.at) && !p.text.is_empty());
    if !mixed
        && texts.count() > 1
        && (!added.is_empty()
            || pieces
                .iter()
                .all(|p| p.text.is_empty() || touched.contains(&p)))
    {
        return None;
    }
    let home = if mixed {
        rewrite::home(&touched, gone, |p| is_text(&p.at))
    } else {
        0
    };
    let mut out = String::with_capacity(raw.len() + added.len());
    let mut copied = 0;
    let mut end = None;
    for (i, piece) in touched.into_iter().enumerate() {
        let Piece { at, text, .. } = piece;
        out.push_str(&raw[copied..at.start]);
        copied = at.end;
        if piece.in_row && text.is_empty() && i == home {
            // Spaces that only stood between two tags are none of the text.
            let kept = out.trim_ascii_end().len();
            if out[..kept].ends_with('>') && !out[kept..].contains('\n') {
                out.truncate(kept);
            }
        }
        let from = out.len();
        let (mut before, mut after) = (String::new(), String::new());
        if is_text(at) {
            let whole = html_escape::decode_html_entities(&raw[at.clone()]);
            before = markup(whole.get(..gone.start.saturating_sub(text.start))?);
            after = markup(whole.get((gone.end - text.start).min(whole.len())..)?);
        }
        out.push_str(&before);
        if i == home {
            out.push_str(&markup(added));
            end = Some(out.len());
        }
        out.push_str(&after);
        // Beside the indent of the markup a space would be a part of it.
        let indent = out[..from].ends_with(|c: char| c.is_ascii_whitespace());
        let words = &out[from..];
        let lost = piece.in_row
            && is_text(at)
            && typed(words.to_owned(), &raw[..at.start], &raw[at.end..]) != words;
        if lost || (indent && words.starts_with(' ')) {
            let more = first_as_entity(&mut out, from);
            end = end.map(|end| if end > from { end + more } else { end });
        }
    }
    out.push_str(&raw[copied..]);
    Some((out, end?))
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_kind_of_formatting_goes_and_the_rest_stays() {
        use super::{Part::*, without};
        let src = r#"<b class="x">A</b> <font face='Arial' size="5" color=red>1 &lt; 2</font><!-- <b> --><span style="font-size:18px; color: red">ب</span>"#;
        let mut plain = src.to_owned();
        for (part, want) in [
            (
                Bold,
                r#"<span class="x">A</span> <font face='Arial' size="5" color=red>1 &lt; 2</font><!-- <b> --><span style="font-size:18px; color: red">ب</span>"#,
            ),
            (
                Size,
                r#"<span class="x">A</span> <font face='Arial'  color=red>1 &lt; 2</font><!-- <b> --><span style=" color: red">ب</span>"#,
            ),
            (
                Color,
                r#"<span class="x">A</span> <font face='Arial'  >1 &lt; 2</font><!-- <b> --><span style="">ب</span>"#,
            ),
            (
                Font,
                r#"<span class="x">A</span> <font   >1 &lt; 2</font><!-- <b> --><span style="">ب</span>"#,
            ),
        ] {
            plain = without(&plain, part).unwrap();
            assert_eq!(plain, want, "{part:?}");
            assert!(without(&plain, part).is_none());
        }
        assert!(without(src, Italic).is_none());
        for odd in [
            "<",
            "<b",
            "<font size",
            "<font size=",
            "<font size='",
            "a < b",
            "</b>",
            "<b/>",
        ] {
            let _ = [Bold, Size].map(|p| without(odd, p));
        }
    }
    #[test]
    fn recolor_inline_ink_only() {
        let src = r##"<a href="https://example.org/#000000"><font color="#000000"><span style="font-size:18px; color: black">#000000</span></font></a>"##;
        let changed = super::recolor(src, |_| [120, 120, 120, 255]).unwrap();
        assert_eq!(
            &*changed,
            r##"<a href="https://example.org/#000000"><font color="#787878"><span style="font-size:18px; color: #787878">#000000</span></font></a>"##
        );
    }
    use super::*;
    #[test]
    fn mixed() {
        let mut t = TextBox::default();
        rich(
            &mut t,
            "<b>الطلب 123</b><br><span style='color:#08c;font-size:14px'>Review</span>",
        );
        assert_eq!(t.text, "الطلب 123\nReview");
        assert!(t.runs[0].bold);
        assert_eq!(t.runs.last().unwrap().color, Some([0, 136, 204, 255]));
    }
    #[test]
    fn bounded() {
        let mut t = TextBox::default();
        for input in [
            "<b>".repeat(20000),
            "ض".repeat(20000),
            "<a href='javascript:void(0)'>X</a>".repeat(5000),
        ] {
            rich(&mut t, &input);
            assert!(
                t.text.len() <= 4096
                    && t.runs.len() <= 132
                    && t.runs.iter().all(|r| r.link.is_none())
            );
        }
    }
}
