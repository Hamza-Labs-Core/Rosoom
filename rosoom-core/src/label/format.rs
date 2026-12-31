// SPDX-License-Identifier: MPL-2.0
//! Another look for a part of a label, as in draw.io's text panel. All other
//! markup stays as it is.
use super::rewrite::{Kind, kind};
use super::{
    Changed, Part, Seen, attr, css, end_of_tag, fits, is_heading, lines_of, read_all, says,
    tag_parts, without,
};
use crate::TextBox;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
enum What {
    /// Words, and where they are in the text.
    Text(Range<usize>),
    Open(String),
    Close(String),
    /// A line break, a picture, a comment and the like.
    Other,
}

/// A piece of the markup.
#[derive(Clone, Debug)]
struct Token {
    src: String,
    what: What,
    /// It was not there before.
    made: bool,
}

impl Token {
    fn open(src: &str) -> Self {
        Self {
            src: src.to_owned(),
            what: What::Open(name_of(src)),
            made: true,
        }
    }

    /// The end of the element that starts with this tag.
    fn close(src: &str) -> Self {
        let name = name_of(src);
        Self {
            src: format!("</{name}>"),
            what: What::Close(name),
            made: true,
        }
    }
}

/// The inside of a tag.
fn parts_of(src: &str) -> (&str, &str) {
    let inside = src.strip_prefix('<').unwrap_or(src);
    tag_parts(inside.strip_suffix('>').unwrap_or(inside).trim_end())
}

fn name_of(src: &str) -> String {
    parts_of(src).0.to_ascii_lowercase()
}

/// It is more than a look of words: a paragraph, a list or a cell.
fn is_block(src: &str) -> bool {
    kind(&name_of(src), parts_of(src).1) != Kind::Words
}

fn tokens(raw: &str) -> Vec<Token> {
    let mut texts = BTreeMap::new();
    read_all(&mut TextBox::default(), raw, &mut |s| {
        if let Seen::Text(at, text) = s
            && !at.is_empty()
        {
            texts.insert(at.start, (at.end, text));
        }
    });
    let mut out = Vec::new();
    let mut at = 0;
    while at < raw.len() {
        let rest = &raw[at..];
        let (end, what) = if let Some((end, text)) = texts.remove(&at) {
            (end, What::Text(text))
        } else if let Some(tail) = rest.strip_prefix('<') {
            let is_tag = tail.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
            if tail.starts_with("!--") {
                let end = rest.find("-->").map_or(raw.len(), |i| at + i + 3);
                (end, What::Other)
            } else if let Some(i) = end_of_tag(tail).filter(|_| is_tag) {
                let tag = tail[..i].trim_end();
                let name = tag_parts(tag).0.to_ascii_lowercase();
                let alone = matches!(
                    name.as_str(),
                    "br" | "wbr" | "hr" | "img" | "input" | "col" | "script" | "style"
                );
                let what = if tag.ends_with('/') || alone {
                    What::Other
                } else if let Some(name) = name.strip_prefix('/') {
                    What::Close(name.to_owned())
                } else {
                    What::Open(name)
                };
                (at + i + 2, what)
            } else {
                (at + 1, What::Other)
            }
        } else {
            // The indent of the markup, up to the words after it.
            let end = rest.find('<').map_or(raw.len(), |i| at + i);
            let words = texts.range(at..).next().map(|(start, _)| *start);
            (words.map_or(end, |start| end.min(start)), What::Other)
        };
        out.push(Token {
            src: raw[at..end].to_owned(),
            what,
            made: false,
        });
        at = end;
    }
    out
}

/// Where in a piece of the markup its text has this many bytes.
fn place(src: &str, bytes: usize) -> Option<usize> {
    let (mut at, mut read) = (0, 0);
    while read < bytes {
        let rest = &src[at..];
        let c = rest.chars().next()?;
        let entity = (c == '&').then(|| rest.find(';')).flatten();
        let entity = entity.filter(|i| *i <= 32).and_then(|i| {
            let text = html_escape::decode_html_entities(&rest[..=i]);
            (text != rest[..=i]).then_some((i + 1, text.len()))
        });
        let (step, long) = entity.unwrap_or((c.len_utf8(), c.len_utf8()));
        at += step;
        read += long;
    }
    (read == bytes).then_some(at)
}

/// The text broken where the range starts and ends.
fn split(tokens: Vec<Token>, range: &Range<usize>) -> Option<Vec<Token>> {
    let mut out = Vec::with_capacity(tokens.len() + 2);
    for token in tokens {
        let What::Text(text) = &token.what else {
            out.push(token);
            continue;
        };
        let mut from = (0, text.start);
        for cut in [range.start, range.end, text.end] {
            if cut <= from.1 || cut > text.end {
                continue;
            }
            let to = if cut == text.end {
                token.src.len()
            } else {
                place(&token.src, cut - text.start)?
            };
            out.push(Token {
                src: token.src.get(from.0..to)?.to_owned(),
                what: What::Text(from.1..cut),
                made: false,
            });
            from = (to, cut);
        }
    }
    Some(out)
}

fn carries(src: &str, part: Part) -> bool {
    if part == Part::Link {
        return name_of(src) == "a";
    }
    without(src, part).is_some()
}

/// The tag without this formatting. None when nothing is left of it.
fn stripped(src: &str, part: Part) -> Option<String> {
    if !carries(src, part) {
        return Some(src.to_owned());
    }
    if part == Part::Link {
        return None;
    }
    let left = without(src, part)?;
    let (name, attrs) = parts_of(&left);
    let bare = name.eq_ignore_ascii_case("span") || name.eq_ignore_ascii_case("font");
    let no_style = attr(attrs, "style").is_none_or(|v| v.trim_matches([';', ' ']).is_empty());
    let others = attrs.matches('=').count() - usize::from(attr(attrs, "style").is_some());
    (!(bare && no_style && others == 0)).then_some(left)
}

/// The formatting of a paragraph as a tag for its words.
fn lowered(src: &str, part: Part) -> String {
    if !is_block(src) {
        return src.to_owned();
    }
    let key = match part {
        Part::Bold => "font-weight",
        Part::Italic => "font-style",
        Part::Underline => "text-decoration",
        Part::Font => "font-family",
        Part::Size => "font-size",
        Part::Color => "color",
        Part::Link => "",
    };
    let all = css(parts_of(src).1).filter(|(k, _)| says(k, key));
    let all = all.filter_map(|(k, v)| match part {
        // A line through the words stays with the paragraph.
        Part::Underline => lines_of(v).0.map(|v| format!("{k}: {v};")),
        _ => Some(format!("{k}: {v};")),
    });
    let mut style: String = all.collect();
    if part == Part::Bold && is_heading(&name_of(src)) && style.is_empty() {
        style.push_str("font-weight: bold;");
    }
    // A quote of the other kind can be in the name of a font.
    let quote = if style.contains('"') { '\'' } else { '"' };
    format!("<span style={quote}{style}{quote}>")
}

/// The new markup. Tags that end and start again at the same place are one.
#[derive(Default)]
struct Out {
    tokens: Vec<Token>,
    open: Vec<usize>,
    /// For the end of an element, where it starts.
    starts: Vec<Option<usize>>,
}

impl Out {
    fn push(&mut self, token: Token) {
        let last = self.tokens.len().checked_sub(1);
        let mut from = None;
        let made = token.made || last.is_some_and(|i| self.tokens[i].made);
        match &token.what {
            What::Open(_) => {
                let ended = self.starts.last().copied().flatten();
                if let Some(start) = ended.filter(|_| made && !is_block(&token.src))
                    && self.tokens[start].src == token.src
                {
                    self.drop_last();
                    self.open.push(start);
                    return;
                }
                self.open.push(self.tokens.len());
            }
            What::Close(name) => {
                let same = |o: &usize| self.tokens[*o].what == What::Open(name.clone());
                if let Some(at) = self.open.iter().rposition(same) {
                    let start = self.open[at];
                    let inner = at + 1 == self.open.len();
                    self.open.truncate(at);
                    if made && Some(start) == last && !is_block(&self.tokens[start].src) {
                        self.drop_last();
                        return;
                    }
                    from = inner.then_some(start);
                }
            }
            What::Text(_) | What::Other => {}
        }
        self.tokens.push(token);
        self.starts.push(from);
    }

    fn drop_last(&mut self) {
        self.tokens.pop();
        self.starts.pop();
    }
}

/// The label with a new tag around a part of its text, in place of the
/// formatting of that kind that is there. Without a tag, that only goes.
pub(crate) fn put_look(
    raw: &str,
    text: &str,
    range: &Range<usize>,
    part: Part,
    tag: Option<&str>,
) -> Option<Changed> {
    let tokens = split(tokens(raw), range)?;
    // The elements around each piece of text, and where they end.
    let mut open: Vec<usize> = Vec::new();
    let mut around: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut ends: HashMap<usize, usize> = HashMap::new();
    for (i, token) in tokens.iter().enumerate() {
        match &token.what {
            What::Open(_) => open.push(i),
            What::Close(name) => {
                let same = |o: &usize| tokens[*o].what == What::Open(name.clone());
                if let Some(at) = open.iter().rposition(same) {
                    ends.insert(i, open[at]);
                    open.truncate(at);
                }
            }
            What::Text(_) => {
                around.insert(i, open.clone());
            }
            What::Other => {}
        }
    }
    let block = |i: &usize| is_block(&tokens[*i].src);
    let picked =
        |what: &What| matches!(what, What::Text(t) if t.start < range.end && t.end > range.start);
    let inner = |path: &[usize]| path.iter().rposition(block).map_or(0, |at| at + 1);
    // What gives a whole paragraph this look gives it to the words instead.
    let mut moved: Vec<usize> = Vec::new();
    for (i, path) in &around {
        if picked(&tokens[*i].what) {
            let outer = path[..inner(path)].iter();
            let carriers = outer.filter(|e| carries(&tokens[**e].src, part));
            for e in carriers {
                if !moved.contains(e) {
                    moved.push(*e);
                }
            }
        }
    }

    let mut out = Out::default();
    for (i, token) in tokens.iter().enumerate() {
        if moved.contains(&i) {
            if block(&i) {
                out.push(Token {
                    src: without(&token.src, part)?,
                    ..token.clone()
                });
            }
            continue;
        }
        if ends.get(&i).is_some_and(|o| moved.contains(o) && !block(o)) {
            continue;
        }
        let Some(path) = around.get(&i) else {
            out.push(token.clone());
            continue;
        };
        let inner = inner(path);
        let mut before: Vec<String> = Vec::new();
        let mut after: Vec<String> = Vec::new();
        for (at, e) in path.iter().enumerate() {
            let src = &tokens[*e].src;
            if moved.contains(e) {
                after.push(lowered(src, part));
            } else if at >= inner {
                before.push(src.clone());
                after.push(src.clone());
            }
        }
        if picked(&token.what) {
            after = after.iter().filter_map(|s| stripped(s, part)).collect();
            if let Some(tag) = tag {
                // A link has a color of its own, so another one goes in it.
                let at = if part == Part::Color { after.len() } else { 0 };
                after.insert(at, tag.to_owned());
            }
        }
        let same = before.iter().zip(&after).take_while(|(a, b)| a == b);
        let same = same.count();
        for src in before[same..].iter().rev() {
            out.push(Token::close(src));
        }
        for src in &after[same..] {
            out.push(Token::open(src));
        }
        out.push(token.clone());
        for src in after[same..].iter().rev() {
            out.push(Token::close(src));
        }
        for src in &before[same..] {
            out.push(Token::open(src));
        }
    }
    let html: String = out.tokens.into_iter().map(|t| t.src).collect();
    fits(html, text)
}
