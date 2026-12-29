// SPDX-License-Identifier: MPL-2.0
//! Graphviz files (`.dot`, `.gv`) as diagrams, a page for each graph. Shapes
//! that the file places stay where they are. Others are laid out.
use super::{
    DashKind, EdgeStyle, ImportSource, ImportedDiagram, MAX_ITEMS_PER_PAGE, PageBuilder, RawEdge,
    RawShape, UnsupportedTracker, build_session, clean_html_text, drawn, fit_label,
    mermaid::entity, parse_color,
};
use crate::edit::{MAX_PAGES, NodeKind};
use crate::layout::Direction;
use crate::write::{COMPASS, DOT_SHAPES, FRAME_FILL, web_link};
use crate::{Arrow, Box2, Color};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::{HashMap, HashSet},
    iter::Peekable,
    rc::Rc,
};

/// Groups in groups beyond this are refused.
const DEEPEST: usize = 64;

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// A name or a value, and whether it stands as it is, without quotes.
    Word(String, bool),
    Html(String),
    Mark(char),
    Arrow,
    Line,
}

struct Lexer<'a> {
    text: &'a str,
    at: usize,
}

impl Lexer<'_> {
    fn space(&mut self) -> Result<()> {
        loop {
            let rest = &self.text[self.at..];
            let trimmed = rest.trim_start();
            self.at += rest.len() - trimmed.len();
            let line_start = self.text[..self.at].ends_with('\n') || self.at == 0;
            if trimmed.starts_with("//") || (trimmed.starts_with('#') && line_start) {
                self.at += trimmed.find('\n').unwrap_or(trimmed.len());
            } else if let Some(comment) = trimmed.strip_prefix("/*") {
                self.at += comment.find("*/").context("a comment is open")? + 4;
            } else {
                return Ok(());
            }
        }
    }

    fn quoted(&mut self) -> Result<String> {
        let mut out = String::new();
        let rest = &self.text[self.at + 1..];
        let mut chars = rest.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => {
                    self.at += i + 2;
                    return Ok(out);
                }
                '\\' => match chars.next() {
                    Some((_, '"')) => out.push('"'),
                    Some((_, '\n')) => {}
                    Some((_, c)) => {
                        out.push('\\');
                        out.push(c);
                    }
                    None => break,
                },
                c => out.push(c),
            }
        }
        bail!("a quote is open")
    }

    fn html(&mut self) -> Result<String> {
        let rest = &self.text[self.at..];
        let mut depth = 0usize;
        for (i, c) in rest.bytes().enumerate() {
            match c {
                b'<' => depth += 1,
                b'>' => {
                    depth -= 1;
                    if depth == 0 {
                        self.at += i + 1;
                        return Ok(rest[1..i].to_owned());
                    }
                }
                _ => {}
            }
        }
        bail!("a tag is open")
    }

    fn token(&mut self) -> Result<Option<Token>> {
        self.space()?;
        let rest = &self.text[self.at..];
        let Some(c) = rest.chars().next() else {
            return Ok(None);
        };
        if rest.starts_with("->") || rest.starts_with("--") {
            self.at += 2;
            return Ok(Some(if rest.starts_with("->") {
                Token::Arrow
            } else {
                Token::Line
            }));
        }
        if matches!(c, '{' | '}' | '[' | ']' | ';' | ',' | '=' | ':' | '+') {
            self.at += 1;
            return Ok(Some(Token::Mark(c)));
        }
        if c == '"' {
            return Ok(Some(Token::Word(self.quoted()?, false)));
        }
        if c == '<' {
            return Ok(Some(Token::Html(self.html()?)));
        }
        let number = c.is_ascii_digit() || matches!(c, '-' | '.');
        let end = rest
            .char_indices()
            .find(|&(i, c)| {
                !(if number {
                    c.is_ascii_digit() || c == '.' || (i == 0 && c == '-')
                } else {
                    c.is_ascii_alphanumeric() || c == '_' || !c.is_ascii()
                })
            })
            .map_or(rest.len(), |(i, _)| i);
        ensure!(end > 0, "an unknown character");
        self.at += end;
        Ok(Some(Token::Word(rest[..end].to_owned(), true)))
    }
}

impl Iterator for Lexer<'_> {
    type Item = Result<Token>;
    fn next(&mut self) -> Option<Result<Token>> {
        let token = self.token();
        if token.is_err() {
            // One error is enough.
            self.at = self.text.len();
        }
        token.transpose()
    }
}

fn is_word(token: &Token, word: &str) -> bool {
    matches!(token, Token::Word(w, true) if w.eq_ignore_ascii_case(word))
}

/// Text that begins as a graph does, and so is nothing else.
pub(super) fn is_dot(text: &str) -> bool {
    let mut tokens = Lexer { text, at: 0 }.map_while(Result::ok).take(4);
    let mut first = tokens.next();
    if first.as_ref().is_some_and(|t| is_word(t, "strict")) {
        first = tokens.next();
    }
    if !first.is_some_and(|t| is_word(&t, "graph") || is_word(&t, "digraph")) {
        return false;
    }
    match tokens.next() {
        Some(Token::Mark('{')) => true,
        Some(Token::Word(..)) => tokens.next() == Some(Token::Mark('{')),
        _ => false,
    }
}

/// The attributes that a diagram can show.
const KNOWN: [&str; 30] = [
    "arrowhead",
    "arrowtail",
    "bb",
    "bgcolor",
    "color",
    "dir",
    "fillcolor",
    "fontcolor",
    "fontname",
    "fontsize",
    "headlabel",
    "headport",
    "height",
    "href",
    "image",
    "label",
    "lhead",
    "ltail",
    "penwidth",
    "peripheries",
    "pos",
    "rankdir",
    "shape",
    "splines",
    "style",
    "taillabel",
    "tailport",
    "URL",
    "width",
    "xlabel",
];

#[derive(Debug)]
struct Value {
    text: String,
    html: bool,
}

#[derive(Clone, Debug, Default)]
struct Attributes(HashMap<&'static str, Rc<Value>>);

impl Attributes {
    fn set(&mut self, name: &str, value: Value) {
        if let Some(known) = KNOWN.iter().find(|k| **k == name) {
            self.0.insert(*known, Rc::new(value));
        }
    }
    fn over(&mut self, other: &Self) {
        for (name, value) in &other.0 {
            self.0.insert(*name, value.clone());
        }
    }
    fn get(&self, name: &str) -> Option<&str> {
        let value = self.0.get(name)?.text.trim();
        (!value.is_empty()).then_some(value)
    }
    fn number(&self, name: &str) -> Option<f32> {
        self.get(name)?
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
    }
    fn color(&self, name: &str) -> Option<Option<Color>> {
        // The first of a list, without its share.
        let first = self.get(name)?.split([':', ';']).next()?.trim();
        // `/scheme/name` is a color of a scheme, usually the one of the web.
        let first = first.rsplit('/').next()?;
        if first.eq_ignore_ascii_case("transparent") || first.eq_ignore_ascii_case("none") {
            return Some(None);
        }
        parse_color(first).map(Some)
    }
}

#[derive(Default)]
struct Style {
    filled: bool,
    rounded: bool,
    unseen: bool,
    bold: bool,
    dash: DashKind,
}

fn style(attributes: &Attributes) -> Style {
    let mut style = Style::default();
    for word in attributes.get("style").unwrap_or("").split(',') {
        match word.trim() {
            "filled" | "radial" => style.filled = true,
            "rounded" => style.rounded = true,
            "invis" => style.unseen = true,
            "bold" => style.bold = true,
            "dashed" => style.dash = DashKind::Dashed,
            "dotted" => style.dash = DashKind::Dotted,
            _ => {}
        }
    }
    style
}

struct Shape {
    id: String,
    cluster: Option<usize>,
    attributes: Attributes,
}

struct Cluster {
    id: String,
    parent: Option<usize>,
    attributes: Attributes,
}

struct Edge {
    from: (usize, Option<String>),
    to: (usize, Option<String>),
    directed: bool,
    attributes: Attributes,
}

/// What holds while a group is read.
#[derive(Clone, Default)]
struct Scope {
    cluster: Option<usize>,
    nodes: Rc<Attributes>,
    edges: Rc<Attributes>,
}

#[derive(Clone, Copy)]
enum Item {
    Shape(usize),
    Cluster(usize),
}

#[derive(Default)]
struct Graph {
    name: String,
    directed: bool,
    strict: bool,
    attributes: Attributes,
    order: Vec<Item>,
    shapes: Vec<Shape>,
    ids: HashMap<String, usize>,
    clusters: Vec<Cluster>,
    cluster_ids: HashMap<String, usize>,
    edges: Vec<Edge>,
    pairs: HashMap<(usize, usize), usize>,
}

/// One end of an edge: a shape with its port, or all shapes of a group.
type Ends = Vec<(usize, Option<String>)>;

struct Parser<'a> {
    tokens: Peekable<Lexer<'a>>,
    graph: Graph,
}

impl Parser<'_> {
    fn peek(&mut self) -> Result<Option<&Token>> {
        if self.tokens.peek().is_some_and(Result::is_err) {
            self.tokens.next().transpose()?;
        }
        Ok(self.tokens.peek().and_then(|t| t.as_ref().ok()))
    }

    fn take(&mut self) -> Result<Token> {
        self.tokens.next().context("the text ends too early")?
    }

    fn eat(&mut self, mark: char) -> Result<bool> {
        let found = self.peek()? == Some(&Token::Mark(mark));
        if found {
            self.take()?;
        }
        Ok(found)
    }

    fn expect(&mut self, mark: char) -> Result<()> {
        ensure!(self.eat(mark)?, "{mark} is missing");
        Ok(())
    }

    /// A name or a value. `"a" + "b"` is one string.
    fn value(&mut self) -> Result<Value> {
        let (mut text, html) = match self.take()? {
            Token::Word(text, _) => (text, false),
            Token::Html(text) => (text, true),
            _ => bail!("a name was expected"),
        };
        while !html && self.eat('+')? {
            match self.take()? {
                Token::Word(more, _) => text.push_str(&more),
                _ => bail!("a string was expected"),
            }
        }
        Ok(Value { text, html })
    }

    /// All `[name=value, …]` lists that follow.
    fn attributes(&mut self) -> Result<Attributes> {
        let mut all = Attributes::default();
        while self.eat('[')? {
            while !self.eat(']')? {
                if self.eat(',')? || self.eat(';')? {
                    continue;
                }
                let name = self.value()?.text;
                let value = if self.eat('=')? {
                    self.value()?
                } else {
                    Value {
                        text: "true".to_owned(),
                        html: false,
                    }
                };
                all.set(&name, value);
            }
        }
        Ok(all)
    }

    fn graph_attributes(&mut self, cluster: Option<usize>) -> &mut Attributes {
        match cluster {
            Some(i) => &mut self.graph.clusters[i].attributes,
            None => &mut self.graph.attributes,
        }
    }

    fn graph(mut self) -> Result<(Graph, Self)> {
        let mut word = self.take()?;
        if is_word(&word, "strict") {
            self.graph.strict = true;
            word = self.take()?;
        }
        self.graph.directed = is_word(&word, "digraph");
        ensure!(
            self.graph.directed || is_word(&word, "graph"),
            "a graph was expected"
        );
        if self.peek()? != Some(&Token::Mark('{')) {
            self.graph.name = plain(&self.value()?.text, "", "");
        }
        self.expect('{')?;
        self.statements(&mut Scope::default(), true, 0)?;
        let next = Parser {
            tokens: self.tokens,
            graph: Graph::default(),
        };
        Ok((self.graph, next))
    }

    /// Everything up to `}`, and the shapes that it names.
    fn statements(&mut self, scope: &mut Scope, root: bool, depth: usize) -> Result<Vec<usize>> {
        ensure!(depth <= DEEPEST, "groups in groups are too deep");
        let mut named = Vec::new();
        loop {
            while self.eat(';')? || self.eat(',')? {}
            if self.eat('}')? {
                return Ok(named);
            }
            let word = match self.peek()? {
                Some(Token::Word(w, true)) => w.to_ascii_lowercase(),
                Some(Token::Mark('{')) => "subgraph".to_owned(),
                Some(_) => String::new(),
                None => bail!("the text ends too early"),
            };
            if matches!(word.as_str(), "node" | "edge" | "graph") {
                self.take()?;
                let all = self.attributes()?;
                match word.as_str() {
                    "node" => Rc::make_mut(&mut scope.nodes).over(&all),
                    "edge" => Rc::make_mut(&mut scope.edges).over(&all),
                    // A group that is no cluster has no look of its own.
                    _ if root || scope.cluster.is_some() => {
                        self.graph_attributes(scope.cluster).over(&all);
                    }
                    _ => {}
                }
                continue;
            }
            let (first, single) = if word == "subgraph" {
                (self.group(scope, depth)?, false)
            } else {
                let id = self.value()?.text;
                if self.eat('=')? {
                    let value = self.value()?;
                    if root || scope.cluster.is_some() {
                        self.graph_attributes(scope.cluster).set(&id, value);
                    }
                    continue;
                }
                let port = self.port()?;
                let i = self.shape(id, scope)?;
                (vec![(i, port)], true)
            };
            named.extend(first.iter().map(|e| e.0));
            if matches!(self.peek()?, Some(Token::Arrow | Token::Line)) {
                self.edges(first, scope, depth, &mut named)?;
            } else if single {
                let own = self.attributes()?;
                self.graph.shapes[first[0].0].attributes.over(&own);
            }
        }
    }

    /// `:port`, `:port:side` or `:side`. Only a side can be shown.
    fn port(&mut self) -> Result<Option<String>> {
        let mut side = None;
        while self.eat(':')? {
            side = Some(self.value()?.text);
        }
        Ok(side)
    }

    fn shape(&mut self, id: String, scope: &Scope) -> Result<usize> {
        let graph = &mut self.graph;
        if let Some(&i) = graph.ids.get(&id) {
            // A cluster takes a shape from one that is around it.
            let mut around = scope.cluster;
            let now = graph.shapes[i].cluster;
            while around.is_some() && around != now {
                around = around.and_then(|c| graph.clusters[c].parent);
            }
            if around == now {
                graph.shapes[i].cluster = scope.cluster;
            }
            return Ok(i);
        }
        let i = graph.shapes.len();
        graph.ids.insert(id.clone(), i);
        graph.shapes.push(Shape {
            id,
            cluster: scope.cluster,
            attributes: (*scope.nodes).clone(),
        });
        graph.order.push(Item::Shape(i));
        self.counted()?;
        Ok(i)
    }

    fn counted(&self) -> Result<()> {
        ensure!(
            self.graph.order.len() + self.graph.edges.len() <= MAX_ITEMS_PER_PAGE,
            "too many shapes and edges"
        );
        Ok(())
    }

    /// `subgraph name { … }` or `{ … }`
    fn group(&mut self, scope: &Scope, depth: usize) -> Result<Ends> {
        let mut inner = scope.clone();
        if self.peek()? != Some(&Token::Mark('{')) {
            self.take()?;
            if self.peek()? != Some(&Token::Mark('{')) {
                let id = self.value()?.text;
                if id.starts_with("cluster") {
                    let graph = &mut self.graph;
                    let known = graph.cluster_ids.get(&id).copied();
                    inner.cluster = Some(known.unwrap_or_else(|| {
                        let i = graph.clusters.len();
                        graph.cluster_ids.insert(id.clone(), i);
                        graph.order.push(Item::Cluster(i));
                        graph.clusters.push(Cluster {
                            id,
                            parent: scope.cluster,
                            attributes: Attributes::default(),
                        });
                        i
                    }));
                    self.counted()?;
                }
            }
        }
        if !self.eat('{')? {
            // A group that was written before may be named again.
            return Ok(Vec::new());
        }
        let named = self.statements(&mut inner, false, depth + 1)?;
        let mut seen = HashSet::new();
        Ok(named
            .into_iter()
            .filter(|i| seen.insert(*i))
            .map(|i| (i, None))
            .collect())
    }

    fn edges(
        &mut self,
        first: Ends,
        scope: &Scope,
        depth: usize,
        named: &mut Vec<usize>,
    ) -> Result<()> {
        let mut from = first;
        let start = self.graph.edges.len();
        let mut merged = Vec::new();
        while matches!(self.peek()?, Some(Token::Arrow | Token::Line)) {
            let directed = self.take()? == Token::Arrow;
            let group = match self.peek()? {
                Some(Token::Mark('{')) => true,
                Some(token) => is_word(token, "subgraph"),
                None => false,
            };
            let to = if group {
                self.group(scope, depth)?
            } else {
                let id = self.value()?.text;
                let port = self.port()?;
                vec![(self.shape(id, scope)?, port)]
            };
            named.extend(to.iter().map(|e| e.0));
            for a in &from {
                for b in &to {
                    let mut pair = (a.0, b.0);
                    if !directed && pair.0 > pair.1 {
                        pair = (pair.1, pair.0);
                    }
                    if self.graph.strict {
                        if let Some(&i) = self.graph.pairs.get(&pair) {
                            merged.push(i);
                            continue;
                        }
                        self.graph.pairs.insert(pair, self.graph.edges.len());
                    }
                    self.graph.edges.push(Edge {
                        from: a.clone(),
                        to: b.clone(),
                        directed,
                        attributes: (*scope.edges).clone(),
                    });
                    self.counted()?;
                }
            }
            from = to;
        }
        let own = self.attributes()?;
        for i in (start..self.graph.edges.len()).chain(merged) {
            self.graph.edges[i].attributes.over(&own);
        }
        Ok(())
    }
}

/// Text as Graphviz shows it: `\n` ends a line, `\N` and `\G` are the names of
/// the shape and the graph, and `&amp;` is a character.
fn plain(text: &str, node: &str, graph: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        if c == '\\' {
            let Some(next) = rest.chars().next() else {
                break;
            };
            rest = &rest[next.len_utf8()..];
            match next {
                'n' | 'l' | 'r' => out.push('\n'),
                'N' => out.push_str(node),
                'G' => out.push_str(graph),
                c => out.push(c),
            }
        } else if c == '&'
            && let Some((found, len)) = entity(rest)
        {
            out.push_str(&found);
            rest = &rest[len..];
        } else {
            out.push(c);
        }
    }
    out.trim().to_owned()
}

/// The text of a record without the braces around its fields.
fn record(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut port = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push(c);
                out.extend(chars.next());
            }
            '<' => port = true,
            '>' => port = false,
            _ if port => {}
            '|' => out.push_str("\\n"),
            '{' | '}' => {}
            c => out.push(c),
        }
    }
    out
}

pub(super) fn import(text: &str) -> Result<ImportedDiagram> {
    let mut unsupported = UnsupportedTracker::default();
    let mut pages = Vec::new();
    let mut parser = Parser {
        tokens: Lexer { text, at: 0 }.peekable(),
        graph: Graph::default(),
    };
    while pages.is_empty() || parser.peek()?.is_some() {
        ensure!(pages.len() < MAX_PAGES, "too many graphs");
        let (graph, next) = parser.graph()?;
        parser = next;
        pages.push(page(&graph, &mut unsupported));
    }
    Ok(ImportedDiagram {
        source: ImportSource::Graphviz,
        session: build_session(pages)?,
        unsupported: unsupported.finish(),
    })
}

/// Points as pixels, of which an inch has 96.
fn pixels(points: f32) -> f32 {
    points * 4. / 3.
}

fn numbers<const N: usize>(text: &str) -> Option<[f32; N]> {
    let mut out = [0f32; N];
    let mut parts = text.trim().trim_end_matches('!').split(',');
    for v in &mut out {
        *v = parts.next()?.trim().parse().ok()?;
        if !v.is_finite() {
            return None;
        }
    }
    Some(out)
}

/// The label of something, without what only markup says.
fn label(
    attributes: &Attributes,
    name: &'static str,
    id: &str,
    graph: &Graph,
    unsupported: &mut UnsupportedTracker,
) -> Option<String> {
    let value = attributes.0.get(name)?;
    if value.html {
        unsupported.record("HTML label", "تسمية HTML");
        return Some(clean_html_text(&value.text));
    }
    Some(plain(&value.text, id, &graph.name))
}

fn letters(raw: &mut RawShape, attributes: &Attributes) {
    if let Some(size) = attributes.number("fontsize") {
        raw.font_size = pixels(size).clamp(6., 96.);
    }
    if let Some(Some(color)) = attributes.color("fontcolor") {
        raw.text_color = color;
    }
    let font = attributes.get("fontname").unwrap_or("");
    raw.bold = font.to_ascii_lowercase().contains("bold");
}

fn border(raw: &mut RawShape, attributes: &Attributes, style: &Style) {
    if let Some(color) = attributes.color("color") {
        match color {
            Some(color) => raw.stroke = color,
            None => raw.stroke_width = 0.,
        }
    }
    if raw.stroke_width > 0. {
        if let Some(width) = attributes.number("penwidth") {
            raw.stroke_width = pixels(width);
        } else if style.bold {
            raw.stroke_width = pixels(2.);
        }
    }
    if style.unseen || attributes.number("peripheries") == Some(0.) {
        raw.stroke_width = 0.;
    }
    raw.dash = style.dash;
}

fn page(graph: &Graph, unsupported: &mut UnsupportedTracker) -> PageBuilder {
    let title = label(&graph.attributes, "label", "", graph, unsupported)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| graph.name.clone());
    let mut builder = PageBuilder::new(&title);
    if let Some(Some(c)) = graph.attributes.color("bgcolor") {
        builder.background = Some(format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
    }

    // The middle of each shape, if the file has one for all of them.
    let places: Option<Vec<[f32; 2]>> = graph
        .shapes
        .iter()
        .map(|s| numbers(s.attributes.get("pos")?))
        .collect();
    let places = places.filter(|p| !p.is_empty());
    let sheet = graph.attributes.get("bb").and_then(numbers::<4>);
    let mut shapes: Vec<RawShape> = graph
        .shapes
        .iter()
        .map(|s| shape(s, graph, unsupported))
        .collect();
    let mut frames: Vec<RawShape> = graph
        .clusters
        .iter()
        .map(|c| frame(c, graph, unsupported))
        .collect();
    if let Some(places) = places {
        // Graphviz counts from the bottom left.
        let highest = places
            .iter()
            .zip(&shapes)
            .map(|(p, s)| pixels(p[1]) + s.h / 2.);
        let top = sheet.map_or_else(|| highest.fold(0., f32::max) + 40., |b| pixels(b[3]));
        let left = sheet.map_or(0., |b| pixels(b[0]));
        for (raw, p) in shapes.iter_mut().zip(&places) {
            raw.x = pixels(p[0]) - left - raw.w / 2.;
            raw.y = top - pixels(p[1]) - raw.h / 2.;
        }
        if let Some(b) = sheet {
            builder.explicit_size = Some((pixels(b[2] - b[0]), pixels(b[3] - b[1])));
        }
        // From the inner clusters out: around what is in them.
        let mut around: Vec<Option<Box2>> = vec![None; frames.len()];
        let join = |around: &mut Vec<Option<Box2>>, at: Option<usize>, b: Box2| {
            let Some(at) = at else { return };
            around[at] = Some(around[at].map_or(b, |a| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                let (right, low) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
                Box2::new(x, y, right - x, low - y)
            }));
        };
        for (raw, s) in shapes.iter().zip(&graph.shapes) {
            let b = Box2::new(raw.x, raw.y, raw.w, raw.h);
            join(&mut around, s.cluster, b);
        }
        for (i, cluster) in graph.clusters.iter().enumerate().rev() {
            let own = cluster.attributes.get("bb").and_then(numbers::<4>);
            let b = match (own, around[i]) {
                (Some([x0, y0, x1, y1]), _) => Box2::new(
                    pixels(x0) - left,
                    top - pixels(y1),
                    pixels(x1 - x0),
                    pixels(y1 - y0),
                ),
                (None, Some(b)) => Box2::new(b.x - 24., b.y - 44., b.w + 48., b.h + 68.),
                (None, None) => Box2::new(0., 0., 120., 60.),
            };
            let raw = &mut frames[i];
            (raw.x, raw.y, raw.w, raw.h) = (b.x, b.y, b.w, b.h);
            join(&mut around, cluster.parent, b);
        }
    } else {
        builder.flow = Some(match graph.attributes.get("rankdir") {
            Some("LR") => Direction::LeftToRight,
            Some("RL") => Direction::RightToLeft,
            Some("BT") => Direction::Up,
            _ => Direction::Down,
        });
    }

    let (mut shapes, mut frames) = (shapes.into_iter(), frames.into_iter());
    for item in &graph.order {
        let raw = match item {
            Item::Shape(_) => shapes.next(),
            Item::Cluster(_) => frames.next(),
        };
        if let Some(raw) = raw {
            builder.add_shape(raw);
        }
    }
    let route = match graph.attributes.get("splines") {
        Some("line" | "false" | "polyline") => EdgeStyle::Straight,
        Some("curved") => EdgeStyle::Curved,
        _ => EdgeStyle::Orthogonal,
    };
    for e in &graph.edges {
        builder.add_edge(edge(e, route, graph, unsupported));
    }
    builder
}

fn cluster_key(graph: &Graph, i: usize) -> String {
    // A shape may have the same name.
    format!("{}\n", graph.clusters[i].id)
}

fn frame(cluster: &Cluster, graph: &Graph, unsupported: &mut UnsupportedTracker) -> RawShape {
    let all = &cluster.attributes;
    let mut raw = RawShape {
        ext_id: Some(format!("{}\n", cluster.id)),
        parent_ext_id: cluster.parent.map(|i| cluster_key(graph, i)),
        kind: NodeKind::RoundedRect,
        radius: Some(8.),
        is_frame: true,
        label: label(all, "label", &cluster.id, graph, unsupported).unwrap_or_default(),
        link: link(all, unsupported),
        fill: Some(FRAME_FILL),
        ..Default::default()
    };
    let style = style(all);
    let fill = all.color("fillcolor").filter(|_| style.filled);
    if let Some(fill) = fill.or_else(|| all.color("bgcolor")) {
        raw.fill = fill;
    } else if style.filled
        && let Some(fill) = all.color("color")
    {
        raw.fill = fill;
    }
    letters(&mut raw, all);
    border(&mut raw, all, &style);
    raw
}

fn link(attributes: &Attributes, unsupported: &mut UnsupportedTracker) -> Option<String> {
    let raw = attributes.get("URL").or_else(|| attributes.get("href"))?;
    let raw = plain(raw, "", "");
    let link = web_link(&raw).map(str::to_owned);
    if link.is_none() {
        unsupported.record("link", "رابط");
    }
    link
}

fn shape(shape: &Shape, graph: &Graph, unsupported: &mut UnsupportedTracker) -> RawShape {
    let all = &shape.attributes;
    let style = style(all);
    let name = all.get("shape").unwrap_or("ellipse").to_ascii_lowercase();
    let mut raw = RawShape {
        ext_id: Some(shape.id.clone()),
        parent_ext_id: shape.cluster.map(|i| cluster_key(graph, i)),
        link: link(all, unsupported),
        ..Default::default()
    };
    let (key, more) = match name.as_str() {
        "box" | "rect" | "rectangle" | "square" if style.rounded => ("rounded", ""),
        "box" | "rect" | "rectangle" | "square" => ("rectangle", ""),
        "mrecord" => ("rounded", ""),
        "record" => ("rectangle", ""),
        "none" | "plaintext" | "plain" | "underline" => ("text", ""),
        "oval" | "ellipse" | "egg" => ("ellipse", ""),
        "circle" | "point" | "mcircle" => ("circle", ""),
        "mdiamond" => ("rhombus", ""),
        "msquare" => ("rectangle", ""),
        "invtrapezium" => ("trapezoid", "flipV=1;"),
        "invtriangle" => ("triangle", "direction=south;"),
        name => match DOT_SHAPES.iter().find(|(n, _)| *n == name) {
            Some((_, key)) => (*key, ""),
            None => {
                unsupported.record_unknown_type(name);
                (
                    if style.rounded {
                        "rounded"
                    } else {
                        "rectangle"
                    },
                    "",
                )
            }
        },
    };
    if matches!(name.as_str(), "record" | "mrecord")
        && let Some(value) = all.0.get("label").filter(|v| !v.html)
    {
        if value.text.contains(['|', '{', '<']) {
            unsupported.record("record field", "حقل سجل");
        }
        raw.label = plain(&record(&value.text), &shape.id, &graph.name);
    } else {
        raw.label =
            label(all, "label", &shape.id, graph, unsupported).unwrap_or_else(|| shape.id.clone());
    }
    if name == "point" {
        raw.label.clear();
    }
    if let Some(more) = label(all, "xlabel", &shape.id, graph, unsupported) {
        unsupported.record("outer label", "تسمية خارجية");
        raw.label = format!("{}\n{more}", raw.label).trim().to_owned();
    }
    if all.get("image").is_some() {
        unsupported.record("image", "صورة");
    }
    letters(&mut raw, all);
    border(&mut raw, all, &style);
    if style.filled {
        raw.fill = all
            .color("fillcolor")
            .or_else(|| all.color("color"))
            .unwrap_or(Some([211, 211, 211, 255]));
    }
    if style.unseen {
        raw.fill = None;
        raw.label.clear();
    }
    (raw.kind, raw.custom_style) = drawn(key, more);
    (raw.w, raw.h) = fit_label(&raw.label, raw.font_size, key);
    if key == "text" {
        raw.stroke_width = 0.;
        if !style.filled {
            raw.fill = None;
        }
    }
    // Without a place, the size is of use only if it was asked for exactly.
    let inches = |name| all.number(name).filter(|v| *v > 0.).map(|v| v * 96.);
    let placed = all.get("pos").is_some();
    for (own, side) in [
        (inches("width"), &mut raw.w),
        (inches("height"), &mut raw.h),
    ] {
        if let Some(own) = own {
            *side = if placed { own } else { own.max(*side) };
        }
    }
    if key == "rounded" {
        raw.radius = Some(8.);
    }
    raw
}

/// The head that Graphviz calls this. Of several, the first counts.
fn arrow(name: &str) -> Option<Arrow> {
    let name = name.trim();
    if matches!(name, "none" | "nonenone") {
        return None;
    }
    if name == "open" {
        return Some(Arrow::Open);
    }
    let plain = name.trim_start_matches('o');
    let plain = plain.strip_prefix(['l', 'r']).unwrap_or(plain);
    let known = [
        ("normal", Arrow::Block),
        ("inv", Arrow::Block),
        ("empty", Arrow::Block),
        ("vee", Arrow::Classic),
        ("diamond", Arrow::Diamond),
        ("dot", Arrow::Oval),
        ("tee", Arrow::Cross),
        ("crow", Arrow::ErMany),
        ("box", Arrow::Box),
        ("curve", Arrow::HalfCircle),
        ("icurve", Arrow::HalfCircle),
        ("halfopen", Arrow::Open),
    ];
    let found = known.iter().find(|(n, _)| plain.starts_with(n));
    Some(found.map_or(Arrow::Classic, |(_, kind)| *kind))
}

fn edge(
    e: &Edge,
    route: EdgeStyle,
    graph: &Graph,
    unsupported: &mut UnsupportedTracker,
) -> RawEdge {
    let all = &e.attributes;
    let end = |end: &(usize, Option<String>), cluster: &str, side: &str| {
        let own = all.get(side).map(|s| s.rsplit(':').next().unwrap_or(s));
        let side = own.or(end.1.as_deref());
        let at = COMPASS.iter().find(|(name, _)| Some(*name) == side);
        let cluster = all
            .get(cluster)
            .and_then(|name| graph.cluster_ids.get(name))
            .map(|i| cluster_key(graph, *i));
        let id = cluster.unwrap_or_else(|| graph.shapes[end.0].id.clone());
        Some((id, at.map(|(_, at)| *at)))
    };
    let mut raw = RawEdge {
        from_ext: end(&e.from, "ltail", "tailport"),
        to_ext: end(&e.to, "lhead", "headport"),
        style: route,
        start_arrow: None,
        end_arrow: None,
        ..Default::default()
    };
    let way = all
        .get("dir")
        .unwrap_or(if e.directed { "forward" } else { "none" });
    let head = |name| all.get(name).map_or(Some(Arrow::Classic), arrow);
    if matches!(way, "forward" | "both") {
        raw.end_arrow = head("arrowhead");
    }
    if matches!(way, "back" | "both") {
        raw.start_arrow = head("arrowtail");
    }
    raw.label = label(all, "label", "", graph, unsupported).unwrap_or_default();
    for name in ["xlabel", "headlabel", "taillabel"] {
        if let Some(more) = label(all, name, "", graph, unsupported).filter(|l| !l.is_empty()) {
            unsupported.record("label at an end", "تسمية عند الطرف");
            raw.label = format!("{}\n{more}", raw.label).trim().to_owned();
        }
    }
    let style = style(all);
    raw.dash = style.dash;
    if let Some(Some(color)) = all.color("color") {
        raw.stroke = color;
    }
    if let Some(width) = all.number("penwidth") {
        raw.stroke_width = pixels(width);
    } else if style.bold {
        raw.stroke_width = pixels(2.);
    }
    if style.unseen {
        raw.stroke = [0; 4];
        raw.label.clear();
        (raw.start_arrow, raw.end_arrow) = (None, None);
    }
    let size = all.number("fontsize").map(pixels);
    raw.font_size = size.filter(|v| (v - RawShape::default().font_size).abs() > 0.01);
    raw.label_color = all.color("fontcolor").flatten();
    raw
}
