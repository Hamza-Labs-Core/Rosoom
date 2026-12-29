// SPDX-License-Identifier: MPL-2.0
//! Mermaid flowcharts (`.mmd`) as diagrams. Nothing in the text is run: a line
//! that cannot be shown is counted and left out.
use super::{
    DashKind, EdgeStyle, ImportSource, ImportedDiagram, MAX_ITEMS_PER_PAGE, PageBuilder, RawEdge,
    RawShape, UnsupportedTracker, build_session, drawn, fit_label, parse_color,
};
use crate::edit::{MAX_PAGES, NodeKind};
use crate::layout::Direction;
use crate::write::{FRAME_FILL, MERMAID_SHAPES, PAGES, THICK_WIDTH, web_link};
use crate::{Arrow, Color};
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashMap;

/// Groups in groups beyond this are refused.
const DEEPEST: usize = 16;

/// What a text says it is in its first line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Flowchart,
    /// A sequence or class diagram.
    Other,
}

fn direction(word: &str) -> Option<Direction> {
    Some(match word {
        "TD" | "TB" | "v" => Direction::Down,
        "BT" | "^" => Direction::Up,
        "LR" | ">" => Direction::LeftToRight,
        "RL" | "<" => Direction::RightToLeft,
        _ => return None,
    })
}

/// Recognizes Mermaid text. Without a name that says so, only a first line
/// that is nothing else counts.
pub(super) fn kind(text: &str, named: bool) -> Option<Kind> {
    let (_, text) = front_matter(text);
    let first = Statements::new(text).find_map(|s| match s {
        Statement::Text(s) => Some(s),
        _ => None,
    })?;
    let mut words = first.split_whitespace();
    match words.next()? {
        "flowchart" | "graph" | "flowchart-elk" => {
            let way = words.next();
            let clear = match way {
                Some(way) => direction(way).is_some() && words.next().is_none(),
                None => first.starts_with("flowchart"),
            };
            (named || clear).then_some(Kind::Flowchart)
        }
        "sequenceDiagram" | "classDiagram" if words.next().is_none() => Some(Kind::Other),
        _ => None,
    }
}

pub(super) fn import(text: &str, kind: Kind) -> Result<ImportedDiagram> {
    match kind {
        Kind::Flowchart => flowchart(text),
        Kind::Other => other(text),
    }
}

/// Sequence and class diagrams come in as the app inserts them.
#[cfg(not(target_arch = "wasm32"))]
fn other(text: &str) -> Result<ImportedDiagram> {
    let (head, body) = front_matter(text);
    let mut session = crate::edit::DiagramSession::new_blank(400., 300.)?;
    session.insert_input(body, false, None, false)?;
    session.delete_page(0)?;
    if let Some(title) = head.title {
        let title = super::sanitize_inline(&title, 120);
        if !title.is_empty() {
            session.rename_page(0, &title)?;
        }
    }
    session.reset_imported_history();
    Ok(ImportedDiagram {
        source: ImportSource::MermaidOther,
        session,
        unsupported: Vec::new(),
    })
}
#[cfg(target_arch = "wasm32")]
fn other(_: &str) -> Result<ImportedDiagram> {
    bail!("only flowcharts can be opened here")
}

#[derive(Default)]
struct Head {
    title: Option<String>,
    settings: bool,
}

/// The lines between `---` at the top, and the text after them.
fn front_matter(text: &str) -> (Head, &str) {
    let mut head = Head::default();
    let Some(rest) = text.trim_start().strip_prefix("---") else {
        return (head, text);
    };
    let Some((first, rest)) = rest.split_once('\n') else {
        return (head, text);
    };
    if !first.trim().is_empty() {
        return (head, text);
    }
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        at += line.len();
        let line = line.trim_end();
        if line == "---" {
            return (head, &rest[at..]);
        }
        if let Some(title) = line.strip_prefix("title:") {
            head.title = Some(yaml_text(title.trim()));
        } else if line.starts_with("config:") {
            head.settings = true;
        }
    }
    (Head::default(), text)
}

/// One value of the YAML at the top.
fn yaml_text(raw: &str) -> String {
    if let Some(body) = raw.strip_prefix('\'') {
        return body.strip_suffix('\'').unwrap_or(body).replace("''", "'");
    }
    let Some(body) = raw.strip_prefix('"') else {
        return raw.to_owned();
    };
    let body = body.strip_suffix('"').unwrap_or(body);
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let digits = match chars.next() {
            Some('x') => 2,
            Some('u') => 4,
            Some('n' | 't') => {
                out.push(' ');
                continue;
            }
            Some(c) => {
                out.push(c);
                continue;
            }
            None => break,
        };
        let code: String = chars.by_ref().take(digits).collect();
        if let Some(c) = u32::from_str_radix(&code, 16).ok().and_then(char::from_u32) {
            out.push(c);
        }
    }
    out
}

enum Statement<'a> {
    Text(&'a str),
    /// `%%{init: …}%%` changes the look of the whole chart.
    Settings,
    /// The line that Rosoom writes when the outer groups are pages.
    Pages,
}

/// The statements of a chart: a line each, or less with `;` between them.
struct Statements<'a> {
    text: &'a str,
    /// No quote follows any more that could end a string.
    open_end: bool,
}

impl<'a> Statements<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            open_end: false,
        }
    }

    /// Where the statement at the start of the text ends.
    fn end(&mut self) -> usize {
        let bytes = self.text.as_bytes();
        let (mut depth, mut pipe) = (0usize, false);
        // The braces of `@{ … }` may have line ends in them.
        let mut block = None;
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'"' if !self.open_end => match self.text[i + 1..].find('"') {
                    Some(n) => i += n + 1,
                    None => self.open_end = true,
                },
                b'\n' if block.is_none() => return i,
                b';' if depth == 0 && !pipe => return i,
                b'|' => pipe = !pipe,
                b'(' | b'[' | b'{' => {
                    if i > 0 && bytes[i] == b'{' && bytes[i - 1] == b'@' {
                        block = Some(depth);
                    }
                    depth += 1;
                }
                b')' | b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    if block == Some(depth) {
                        block = None;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        bytes.len()
    }
}

impl<'a> Iterator for Statements<'a> {
    type Item = Statement<'a>;

    fn next(&mut self) -> Option<Statement<'a>> {
        loop {
            self.text = self
                .text
                .trim_start_matches(|c: char| c.is_whitespace() || c == ';');
            if self.text.is_empty() {
                return None;
            }
            if self.text.starts_with("%%{") {
                let end = self.text.find("}%%").map_or(self.text.len(), |i| i + 3);
                self.text = &self.text[end..];
                return Some(Statement::Settings);
            }
            if let Some(comment) = self.text.strip_prefix("%%") {
                let end = comment.find('\n').unwrap_or(comment.len());
                let own = comment[..end].trim() == PAGES;
                self.text = &comment[end..];
                if own {
                    return Some(Statement::Pages);
                }
                continue;
            }
            let end = self.end();
            let (now, rest) = self.text.split_at(end);
            self.text = rest;
            return Some(Statement::Text(now.trim_end()));
        }
    }
}

/// A label as Mermaid shows it: `#35;` and `&amp;` are characters, `<br/>` is
/// the end of a line, and other tags are left out.
fn label(raw: &str) -> String {
    let raw = raw.trim();
    let raw = raw
        .strip_prefix('`')
        .and_then(|r| r.strip_suffix('`'))
        .unwrap_or(raw);
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        if c == '<' && after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            if let Some(end) = after.find('>') {
                let tag = after[..end].trim_matches('/').trim();
                if tag.eq_ignore_ascii_case("br") {
                    out.push('\n');
                }
                rest = &after[end + 1..];
                continue;
            }
            // No tag ends any more. What is left is text.
            out.push_str(rest);
            break;
        }
        if matches!(c, '#' | '&')
            && let Some((found, len)) = entity(after)
        {
            out.push_str(&found);
            rest = &after[len..];
            continue;
        }
        if c == '*' && after.starts_with('*') {
            rest = &after[1..];
            continue;
        }
        out.push(c);
        rest = after;
    }
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    lines.join("\n").trim().to_owned()
}

/// The character that `35;`, `#35;` or `quot;` stands for, and its length.
pub(super) fn entity(after: &str) -> Option<(String, usize)> {
    let end = after.bytes().take(32).position(|b| b == b';')?;
    let name = after[..end].trim_start_matches('#');
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let raw = if name.starts_with(|c: char| c.is_ascii_digit())
        || (after.starts_with('#') && name.starts_with(['x', 'X']))
    {
        format!("&#{name};")
    } else {
        format!("&{name};")
    };
    let found = html_escape::decode_html_entities(&raw);
    (found != raw).then(|| (found.into_owned(), end + 1))
}

struct Vertex<'a> {
    id: &'a str,
    /// draw.io's name of the shape, more of its style, and the label.
    shape: Option<(&'static str, &'static str, String)>,
    classes: Vec<&'a str>,
    /// A shape that Rosoom does not know.
    unknown: Option<String>,
}

#[derive(Clone, Default)]
struct Link {
    start: Option<Arrow>,
    end: Option<Arrow>,
    dotted: bool,
    thick: bool,
    label: String,
}

struct Reader<'a> {
    text: &'a str,
}

fn mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{200c}' | '\u{200d}')
}

impl<'a> Reader<'a> {
    fn space(&mut self) {
        self.text = self.text.trim_start();
    }

    fn eat(&mut self, token: &str) -> bool {
        let rest = self.text.strip_prefix(token);
        if let Some(rest) = rest {
            self.text = rest;
        }
        rest.is_some()
    }

    fn id(&mut self) -> Result<&'a str> {
        let mut chars = self.text.char_indices().peekable();
        let mut end = self.text.len();
        while let Some((i, c)) = chars.next() {
            let next = chars.peek().map(|c| c.1);
            let fine = c.is_alphanumeric()
                || mark(c)
                || matches!(c, '_' | '.' | '/' | '+' | '!' | '?' | '$')
                || (c == '-' && next.is_some_and(|n| n.is_alphanumeric() || n == '_'));
            if !fine {
                end = i;
                break;
            }
        }
        let (id, rest) = self.text.split_at(end);
        ensure!(!id.is_empty(), "a shape needs a name");
        self.text = rest;
        Ok(id)
    }

    /// The text up to one of these ends, with or without quotes around it.
    fn body(&mut self, ends: &[&'static str]) -> Result<(String, &'static str)> {
        let quoted = self.text.trim_start().strip_prefix('"');
        let text = if let Some(rest) = quoted {
            let (text, rest) = rest.split_once('"').context("a quote is open")?;
            self.text = rest.trim_start();
            text
        } else {
            let at = ends.iter().filter_map(|e| self.text.find(e)).min();
            let (text, rest) = self.text.split_at(at.context("a bracket is open")?);
            self.text = rest;
            text
        };
        let end = ends.iter().find(|e| self.text.starts_with(**e));
        let end = *end.context("a bracket is open")?;
        self.text = &self.text[end.len()..];
        Ok((label(text), end))
    }

    fn vertex(&mut self) -> Result<Vertex<'a>> {
        self.space();
        let mut found = Vertex {
            id: self.id()?,
            shape: None,
            classes: Vec::new(),
            unknown: None,
        };
        if self.text.starts_with("@{") {
            self.named_shape(&mut found)?;
        } else if self.eat("[/") {
            let (text, end) = self.body(&["/]", "\\]"])?;
            let shape = if end == "/]" {
                "parallelogram"
            } else {
                "trapezoid"
            };
            found.shape = Some((shape, "", text));
        } else if self.eat("[\\") {
            let (text, end) = self.body(&["\\]", "/]"])?;
            found.shape = Some(if end == "\\]" {
                ("parallelogram", "flipH=1;", text)
            } else {
                ("trapezoid", "flipV=1;", text)
            });
        } else {
            for (open, close, shape) in [
                ("(((", ")))", "doubleEllipse"),
                ("([", "])", "stadium"),
                ("((", "))", "circle"),
                ("(", ")", "rounded"),
                ("[[", "]]", "process"),
                ("[(", ")]", "cylinder3"),
                ("[", "]", "rectangle"),
                ("{{", "}}", "hexagon"),
                ("{", "}", "rhombus"),
                (">", "]", "step"),
            ] {
                if self.eat(open) {
                    let (text, _) = self.body(&[close])?;
                    found.shape = Some((shape, "", text));
                    break;
                }
            }
        }
        while self.eat(":::") {
            found.classes.push(self.id()?);
        }
        Ok(found)
    }

    /// `id@{ shape: doc, label: "…" }`
    fn named_shape(&mut self, found: &mut Vertex<'a>) -> Result<()> {
        self.eat("@{");
        let (mut shape, mut text) = ("rect".to_owned(), None);
        loop {
            self.text = self
                .text
                .trim_start_matches(|c: char| c.is_whitespace() || c == ',');
            if self.eat("}") {
                break;
            }
            let (key, rest) = self.text.split_once(':').context("a value is missing")?;
            self.text = rest.trim_start();
            let value = if let Some(rest) = self.text.strip_prefix('"') {
                let (value, rest) = rest.split_once('"').context("a quote is open")?;
                self.text = rest;
                value
            } else {
                let end = self.text.find([',', '}', '\n']);
                let (value, rest) = self.text.split_at(end.context("a brace is open")?);
                self.text = rest;
                value.trim()
            };
            match key.trim() {
                "shape" => shape = value.to_ascii_lowercase(),
                "label" => text = Some(label(value)),
                other => found.unknown = Some(other.to_owned()),
            }
        }
        let known = MERMAID_SHAPES.iter().find(|(name, _)| *name == shape);
        let key = match shape.as_str() {
            "rect" | "proc" | "process" | "rectangle" => "rectangle",
            "rounded" | "event" => "rounded",
            "stadium" | "pill" | "terminal" => "stadium",
            "circle" | "circ" => "circle",
            "dbl-circ" | "double-circle" => "doubleEllipse",
            "diam" | "diamond" | "decision" | "question" => "rhombus",
            "hex" | "hexagon" | "prepare" => "hexagon",
            "cyl" | "cylinder" | "database" | "db" => "cylinder3",
            "fr-rect" | "subproc" | "subprocess" | "subroutine" | "framed-rectangle" => "process",
            "lean-r" | "lean-right" | "in-out" => "parallelogram",
            "trap-b" | "trapezoid" | "trapezoid-bottom" | "priority" => "trapezoid",
            "odd" => "step",
            "text" => "text",
            "document" => "document",
            "triangle" | "extract" => "triangle",
            _ => {
                if known.is_none() {
                    found.unknown = Some(shape.clone());
                }
                known.map_or("rectangle", |(_, key)| key)
            }
        };
        let text = text.unwrap_or_else(|| found.id.to_owned());
        found.shape = Some((key, "", text));
        Ok(())
    }

    fn head(&mut self) -> Option<Arrow> {
        for (token, arrow) in [
            (">", Arrow::Classic),
            ("x", Arrow::Cross),
            ("o", Arrow::Oval),
        ] {
            if self.eat(token) {
                return Some(arrow);
            }
        }
        None
    }

    fn run(&mut self, c: char) -> usize {
        let rest = self.text.trim_start_matches(c);
        let count = self.text.len() - rest.len();
        self.text = rest;
        count
    }

    /// The text of a link written into it, up to where its line goes on.
    fn inner(&mut self, on: &str) -> Result<String> {
        let rest = self.text.trim_start();
        let from = match rest.strip_prefix('"').and_then(|r| r.find('"')) {
            Some(end) => self.text.len() - rest.len() + end + 2,
            None => 0,
        };
        let end = from + self.text[from..].find(on).context("a link is open")?;
        let (text, rest) = self.text.split_at(end);
        self.text = rest;
        let text = text.trim();
        let plain = text.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
        Ok(label(plain.unwrap_or(text)))
    }

    fn link(&mut self) -> Result<Link> {
        self.space();
        let mut link = Link::default();
        let body = self.text.trim_start_matches(['<', 'x', 'o']);
        if self.text.len() - body.len() == 1
            && ["--", "-.", "=="].iter().any(|b| body.starts_with(b))
        {
            link.start = Some(match self.text.as_bytes()[0] {
                b'<' => Arrow::Classic,
                b'x' => Arrow::Cross,
                _ => Arrow::Oval,
            });
            self.text = body;
        }
        if self.eat("-.") {
            link.dotted = true;
            self.run('.');
            if !self.eat("-") {
                link.label = self.inner(".-")?;
                self.run('.');
                self.run('-');
            }
            link.end = self.head();
        } else if self.text.starts_with("--") || self.text.starts_with("==") {
            link.thick = self.text.starts_with('=');
            let c = if link.thick { '=' } else { '-' };
            let count = self.run(c);
            link.end = self.head();
            if link.end.is_none() && count == 2 {
                link.label = self.inner(if link.thick { "==" } else { "--" })?;
                self.run(c);
                link.end = self.head();
            }
        } else {
            bail!("a link was expected");
        }
        self.space();
        if self.eat("|") {
            link.label = self.body(&["|"])?.0;
        }
        Ok(link)
    }
}

/// Shapes with `&` between them, and the links between such lists.
fn chain(text: &str) -> Result<(Vec<Vec<Vertex<'_>>>, Vec<Link>)> {
    let mut reader = Reader { text };
    let (mut lists, mut links) = (Vec::new(), Vec::new());
    loop {
        let mut list = vec![reader.vertex()?];
        loop {
            reader.space();
            if !reader.eat("&") {
                break;
            }
            list.push(reader.vertex()?);
        }
        lists.push(list);
        if reader.text.is_empty() {
            return Ok((lists, links));
        }
        links.push(reader.link()?);
    }
}

/// How something looks, as far as a text says it.
#[derive(Clone, Default)]
struct Look {
    fill: Option<Option<Color>>,
    stroke: Option<Option<Color>>,
    width: Option<f32>,
    color: Option<Color>,
    size: Option<f32>,
    bold: Option<bool>,
    dash: Option<DashKind>,
}

fn pixels(value: &str) -> Option<f32> {
    let number = value.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let v = number.trim().parse::<f32>().ok()?;
    (v.is_finite() && v >= 0.).then_some(v)
}

impl Look {
    fn read(text: &str) -> Self {
        let mut look = Self::default();
        let mut depth = 0;
        let mut after = ' ';
        let parts = text.split(|c| {
            let escaped = after == '\\';
            after = c;
            depth += i32::from(c == '(') - i32::from(c == ')');
            c == ',' && depth == 0 && !escaped
        });
        for (key, value) in parts.filter_map(|p| p.split_once(':')) {
            let value = value.trim().trim_end_matches("!important").trim();
            match key.trim() {
                "fill" => look.fill = Some(parse_color(value)),
                "stroke" => look.stroke = Some(parse_color(value)),
                "stroke-width" => look.width = pixels(value),
                "color" => look.color = parse_color(value),
                "font-size" => look.size = pixels(value),
                "font-weight" => {
                    look.bold = Some(
                        value.starts_with("bold") || value.parse::<u16>().is_ok_and(|w| w >= 600),
                    );
                }
                "stroke-dasharray" => {
                    let mut lengths = value.split(|c: char| !(c.is_ascii_digit() || c == '.'));
                    let first = lengths.find_map(|v| v.parse::<f32>().ok());
                    look.dash = Some(match first {
                        Some(v) if v > 2.5 => DashKind::Dashed,
                        Some(v) if v > 0. => DashKind::Dotted,
                        _ => DashKind::Solid,
                    });
                }
                _ => {}
            }
        }
        look
    }

    fn over(&mut self, other: &Self) {
        self.fill = other.fill.or(self.fill);
        self.stroke = other.stroke.or(self.stroke);
        self.width = other.width.or(self.width);
        self.color = other.color.or(self.color);
        self.size = other.size.or(self.size);
        self.bold = other.bold.or(self.bold);
        self.dash = other.dash.or(self.dash);
    }
}

struct Item<'a> {
    id: String,
    page: usize,
    parent: Option<usize>,
    shape: &'static str,
    more: &'static str,
    label: String,
    group: bool,
    classes: Vec<&'a str>,
    look: Look,
    link: Option<String>,
}

struct Page {
    name: String,
    way: Direction,
    count: usize,
}

#[derive(Clone, Copy)]
enum Open {
    Page,
    Group(usize),
}

struct Chart<'a> {
    pages: Vec<Page>,
    page: usize,
    /// The outer groups are pages.
    paged: bool,
    open: Vec<Open>,
    items: Vec<Item<'a>>,
    ids: HashMap<String, usize>,
    links: Vec<(usize, usize, Link)>,
    looks: HashMap<&'a str, Look>,
    line_look: Look,
    line_looks: Vec<(usize, Look)>,
    unsupported: UnsupportedTracker,
}

impl<'a> Chart<'a> {
    fn parent(&self) -> Option<usize> {
        match self.open.last() {
            Some(Open::Group(i)) => Some(*i),
            _ => None,
        }
    }

    fn counted(&mut self, page: usize) -> Result<()> {
        let count = &mut self.pages[page].count;
        *count += 1;
        ensure!(*count <= MAX_ITEMS_PER_PAGE, "too many shapes and links");
        Ok(())
    }

    /// The shape with this name, new if there is none.
    fn item(&mut self, id: &str) -> Result<usize> {
        if let Some(&i) = self.ids.get(id) {
            // Within a group, a mention of a loose shape puts it there.
            let parent = self.parent().filter(|p| *p != i);
            let item = &mut self.items[i];
            if item.parent.is_none() && !item.group && item.page == self.page {
                item.parent = parent;
            }
            return Ok(i);
        }
        self.counted(self.page)?;
        let i = self.items.len();
        self.items.push(Item {
            id: id.to_owned(),
            page: self.page,
            parent: self.parent(),
            shape: "rectangle",
            more: "",
            label: id.to_owned(),
            group: false,
            classes: Vec::new(),
            look: Look::default(),
            link: None,
        });
        self.ids.insert(id.to_owned(), i);
        Ok(i)
    }

    fn place(&mut self, vertex: Vertex<'a>) -> Result<usize> {
        let i = self.item(vertex.id)?;
        let item = &mut self.items[i];
        if let Some((shape, more, label)) = vertex.shape
            && !item.group
        {
            (item.shape, item.more, item.label) = (shape, more, label);
        }
        item.classes.extend(vertex.classes);
        if let Some(name) = vertex.unknown {
            self.unsupported.record_unknown_type(&name);
        }
        Ok(i)
    }

    fn subgraph(&mut self, rest: &str) -> Result<()> {
        ensure!(self.open.len() < DEEPEST, "groups in groups are too deep");
        let rest = rest.trim();
        let mut reader = Reader { text: rest };
        let id = reader.id().unwrap_or_default();
        reader.space();
        let (id, title) = if !id.is_empty() && reader.eat("[") {
            (id, reader.body(&["]"])?.0)
        } else {
            let plain = rest.strip_prefix('"').and_then(|r| r.strip_suffix('"'));
            (rest, label(plain.unwrap_or(rest)))
        };
        if self.paged && self.open.is_empty() {
            ensure!(self.pages.len() < MAX_PAGES, "too many pages");
            self.pages.push(Page {
                name: title,
                way: self.pages[0].way,
                count: 0,
            });
            self.page = self.pages.len() - 1;
            self.open.push(Open::Page);
            return Ok(());
        }
        // One without a name of its own is never the end of a link.
        let taken = self.ids.get(id).is_some_and(|i| self.items[*i].group);
        let own;
        let id = if id.is_empty() || taken {
            own = format!("subgraph {}", self.items.len());
            &own
        } else {
            id
        };
        let i = self.item(id)?;
        // A link may have named it before it began. It must not be in itself.
        ensure!(
            !self
                .open
                .iter()
                .any(|o| matches!(o, Open::Group(g) if *g == i)),
            "a group in itself"
        );
        let item = &mut self.items[i];
        item.group = true;
        item.label = title;
        self.open.push(Open::Group(i));
        Ok(())
    }

    fn click(&mut self, rest: &str) -> Option<()> {
        let (id, rest) = rest.trim().split_once(char::is_whitespace)?;
        let rest = rest.trim_start();
        let rest = rest.strip_prefix("href").unwrap_or(rest).trim_start();
        let link = rest.strip_prefix('"')?.split_once('"')?.0;
        let i = *self.ids.get(id)?;
        self.items[i].link = Some(web_link(link)?.to_owned());
        Some(())
    }

    fn statement(&mut self, text: &'a str) -> Result<()> {
        let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        match word {
            "subgraph" => return self.subgraph(rest),
            "end" if rest.is_empty() => {
                match self.open.pop() {
                    Some(Open::Page) => self.page = 0,
                    Some(Open::Group(_)) => {}
                    None => self.unsupported.record("unknown line", "سطر غير معروف"),
                }
                return Ok(());
            }
            "direction" if direction(rest.trim()).is_some() => {
                if matches!(self.open[..], [Open::Page])
                    && let Some(way) = direction(rest.trim())
                {
                    self.pages[self.page].way = way;
                }
                return Ok(());
            }
            "classDef" => {
                if let Some((names, look)) = rest.trim().split_once(char::is_whitespace) {
                    let look = Look::read(look);
                    for name in names.split(',') {
                        self.looks.insert(name.trim(), look.clone());
                    }
                }
                return Ok(());
            }
            "class" => {
                if let Some((ids, class)) = rest.trim().rsplit_once(char::is_whitespace) {
                    for id in ids.split(',') {
                        if let Some(&i) = self.ids.get(id.trim()) {
                            self.items[i].classes.push(class);
                        }
                    }
                }
                return Ok(());
            }
            "style" => {
                if let Some((ids, look)) = rest.trim().split_once(char::is_whitespace) {
                    let look = Look::read(look);
                    for id in ids.split(',') {
                        let i = self.item(id.trim())?;
                        self.items[i].look.over(&look);
                    }
                }
                return Ok(());
            }
            "linkStyle" => {
                if let Some((which, look)) = rest.trim().split_once(char::is_whitespace) {
                    let look = Look::read(look);
                    for which in which.split(',') {
                        match which.trim().parse::<usize>() {
                            Ok(i) if i < self.links.len() => {
                                self.line_looks.push((i, look.clone()));
                            }
                            Ok(_) => {}
                            Err(_) => self.line_look.over(&look),
                        }
                    }
                }
                return Ok(());
            }
            "click" => {
                if self.click(rest).is_none() {
                    self.unsupported.record("click action", "إجراء عند النقر");
                }
                return Ok(());
            }
            "accTitle:" | "accDescr:" | "accTitle" | "accDescr" => {
                self.unsupported
                    .record("description for screen readers", "وصف لقارئ الشاشة");
                return Ok(());
            }
            _ => {}
        }
        let Ok((lists, links)) = chain(text) else {
            self.unsupported.record("unknown line", "سطر غير معروف");
            return Ok(());
        };
        let mut before: Vec<usize> = Vec::new();
        let mut links = links.into_iter();
        for list in lists {
            let mut now = Vec::with_capacity(list.len());
            for vertex in list {
                now.push(self.place(vertex)?);
            }
            if !before.is_empty()
                && let Some(link) = links.next()
            {
                for &from in &before {
                    for &to in &now {
                        self.counted(self.items[from].page)?;
                        self.links.push((from, to, link.clone()));
                    }
                }
            }
            before = now;
        }
        Ok(())
    }
}

fn flowchart(text: &str) -> Result<ImportedDiagram> {
    let (head, text) = front_matter(text);
    let mut chart = Chart {
        pages: vec![Page {
            name: head.title.unwrap_or_default(),
            way: Direction::Down,
            count: 0,
        }],
        page: 0,
        paged: false,
        open: Vec::new(),
        items: Vec::new(),
        ids: HashMap::new(),
        links: Vec::new(),
        looks: HashMap::new(),
        line_look: Look::default(),
        line_looks: Vec::new(),
        unsupported: UnsupportedTracker::default(),
    };
    let settings = |chart: &mut Chart| chart.unsupported.record("settings", "إعدادات");
    if head.settings {
        settings(&mut chart);
    }
    let mut started = false;
    for statement in Statements::new(text) {
        match statement {
            Statement::Settings => settings(&mut chart),
            Statement::Pages => chart.paged |= chart.items.is_empty() && chart.open.is_empty(),
            Statement::Text(text) if !started => {
                started = true;
                // `flowchart LR`, and the way may be missing.
                if let Some(way) = text.split_whitespace().nth(1) {
                    chart.pages[0].way = direction(way).context("unknown direction")?;
                }
            }
            Statement::Text(text) => chart.statement(text)?,
        }
    }
    ensure!(started, "an empty chart");
    ensure!(chart.open.is_empty(), "a group has no end");
    build(chart)
}

fn build(mut chart: Chart) -> Result<ImportedDiagram> {
    let mut pages: Vec<PageBuilder> = chart
        .pages
        .iter()
        .map(|page| {
            let mut builder = PageBuilder::new(&page.name);
            builder.flow = Some(page.way);
            builder
        })
        .collect();
    let usual = chart.looks.get("default").cloned().unwrap_or_default();
    for item in &chart.items {
        let mut look = if item.group {
            Look::default()
        } else {
            usual.clone()
        };
        for class in &item.classes {
            if let Some(found) = chart.looks.get(class) {
                look.over(found);
            }
        }
        look.over(&item.look);
        pages[item.page].add_shape(shape(item, &look, &chart.items));
    }
    let mut looks: HashMap<usize, Look> = HashMap::new();
    for (i, look) in &chart.line_looks {
        looks.entry(*i).or_default().over(look);
    }
    for (i, (from, to, link)) in chart.links.iter().enumerate() {
        let (from, to) = (&chart.items[*from], &chart.items[*to]);
        if from.page != to.page {
            chart
                .unsupported
                .record("link between pages", "وصلة بين صفحتين");
            continue;
        }
        let mut look = chart.line_look.clone();
        if let Some(own) = looks.get(&i) {
            look.over(own);
        }
        let mut edge = RawEdge {
            from_ext: Some((from.id.clone(), None)),
            to_ext: Some((to.id.clone(), None)),
            label: link.label.clone(),
            start_arrow: link.start,
            end_arrow: link.end,
            style: EdgeStyle::Orthogonal,
            label_color: look.color,
            ..Default::default()
        };
        if link.dotted {
            edge.dash = DashKind::Dotted;
        }
        if let Some(dash) = look.dash {
            edge.dash = dash;
        }
        if link.thick {
            edge.stroke_width = THICK_WIDTH;
        }
        if let Some(width) = look.width {
            edge.stroke_width = width;
        }
        if let Some(Some(color)) = look.stroke {
            edge.stroke = color;
        }
        pages[from.page].add_edge(edge);
    }
    if chart.paged && pages.len() > 1 && pages[0].shapes.is_empty() {
        pages.remove(0);
    }
    Ok(ImportedDiagram {
        source: ImportSource::Mermaid,
        session: build_session(pages)?,
        unsupported: chart.unsupported.finish(),
    })
}

fn shape(item: &Item, look: &Look, items: &[Item]) -> RawShape {
    let mut raw = RawShape {
        ext_id: Some(item.id.clone()),
        parent_ext_id: item.parent.map(|p| items[p].id.clone()),
        label: item.label.clone(),
        link: item.link.clone(),
        is_frame: item.group,
        ..Default::default()
    };
    if let Some(size) = look.size {
        raw.font_size = size.clamp(6., 96.);
    }
    if let Some(color) = look.color {
        raw.text_color = color;
    }
    if let Some(width) = look.width {
        raw.stroke_width = width;
    }
    if let Some(stroke) = look.stroke {
        match stroke {
            Some(color) => raw.stroke = color,
            None => raw.stroke_width = 0.,
        }
    }
    raw.dash = look.dash.unwrap_or_default();
    raw.bold = look.bold == Some(true);
    if item.group {
        raw.kind = NodeKind::RoundedRect;
        raw.radius = Some(8.);
        raw.fill = look.fill.unwrap_or(Some(FRAME_FILL));
        return raw;
    }
    if let Some(fill) = look.fill {
        raw.fill = fill;
    }
    let bare = look.fill == Some(None) && look.stroke == Some(None);
    let key = match item.shape {
        "rectangle" if bare => "text",
        key => key,
    };
    (raw.kind, raw.custom_style) = drawn(key, item.more);
    (raw.w, raw.h) = fit_label(&raw.label, raw.font_size, key);
    match key {
        "rounded" => raw.radius = Some(8.),
        "stadium" => raw.radius = Some(raw.h / 2.),
        "text" => (raw.fill, raw.stroke_width) = (None, 0.),
        _ => {}
    }
    raw
}
