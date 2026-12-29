// SPDX-License-Identifier: MPL-2.0
//! Diagrams as text: Mermaid flowcharts (`.mmd`) and Graphviz (`.dot`).
//!
//! Text keeps the shapes, their labels, containers, colors and connections.
//! Graphviz also keeps where the shapes are. Whatever comes from a diagram is
//! escaped, so that no label, name or link is ever read as code.
use super::odf::{key_of, number};
use crate::edit::{
    DiagramEdge, DiagramNode, DiagramPage, DiagramSession, NodeKind, Port, style_value,
};
use crate::import::{DashKind, MAX_ITEMS_PER_PAGE};
use crate::{Arrow, Box2, Color, INK};
use anyhow::{Result, ensure};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fmt::Write as _,
};

/// Containers in containers beyond this are written next to each other.
const DEEPEST: usize = 12;
/// This line tells that the outer groups of a Mermaid file are pages.
pub(crate) const PAGES: &str = "Rosoom: each outer subgraph is a page";

/// The look that text formats leave out, as they do not need to say it.
pub(crate) const LINE: Color = [30, 41, 59, 255];
pub(crate) const LINE_WIDTH: f32 = 1.5;
pub(crate) const THICK_WIDTH: f32 = 3.5;
pub(crate) const FONT_SIZE: f32 = 14.;
pub(crate) const FRAME_FILL: Color = [113, 158, 200, 20];

/// A link that is safe to open from a file: a page on the web or a mail address.
pub(crate) fn web_link(link: &str) -> Option<&str> {
    let link = link.trim();
    let safe = ["https://", "http://", "mailto:"].iter().any(|scheme| {
        let start = link.get(..scheme.len());
        start.is_some_and(|s| s.eq_ignore_ascii_case(scheme))
    });
    (safe && link.len() <= 4096 && !link.chars().any(char::is_control)).then_some(link)
}

/// A link without the characters that end a string or a line in these formats.
fn coded_link(link: &str) -> String {
    let mut out = String::with_capacity(link.len());
    for c in link.chars() {
        if matches!(
            c,
            '"' | ' ' | '<' | '>' | '{' | '}' | '|' | '\\' | '^' | '`' | ';'
        ) {
            out.push_str(&format!("%{:02X}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

fn hex(c: Color) -> String {
    if c[3] == 255 {
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
    }
}

/// The shapes of a page in the containers that hold them.
struct Tree<'a> {
    page: &'a DiagramPage,
    children: HashMap<Option<u64>, Vec<&'a DiagramNode>>,
    edges: Vec<Cow<'a, DiagramEdge>>,
    /// What each shape is called in the text.
    names: HashMap<u64, String>,
    /// Those that are written with others in them.
    nests: HashSet<u64>,
}

impl<'a> Tree<'a> {
    fn of(page: &'a DiagramPage) -> Result<Self> {
        let hidden = page.hidden();
        let shown: HashMap<u64, &DiagramNode> = page
            .nodes
            .iter()
            .filter(|n| !hidden.contains(&n.id))
            .map(|n| (n.id, n))
            .collect();
        let mut children: HashMap<Option<u64>, Vec<&DiagramNode>> = HashMap::new();
        for n in page.nodes.iter().filter(|n| shown.contains_key(&n.id)) {
            let parent = n.group_id.filter(|id| shown.contains_key(id));
            children.entry(parent).or_default().push(n);
        }
        // A line that ends nowhere has no words in these formats.
        let edges: Vec<_> = page
            .visible_edges()
            .filter(|e| {
                [e.from_node, e.to_node]
                    .iter()
                    .all(|end| end.is_some_and(|(id, _)| shown.contains_key(&id)))
            })
            .collect();
        ensure!(
            shown.len() + edges.len() <= MAX_ITEMS_PER_PAGE,
            "too many shapes for a text format"
        );
        Ok(Self {
            page,
            children,
            edges,
            names: HashMap::new(),
            nests: HashSet::new(),
        })
    }

    fn inside(&self, id: Option<u64>) -> &[&'a DiagramNode] {
        self.children.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The shapes of a container as the text nests them.
    fn items(&self, id: Option<u64>, depth: usize) -> Vec<&'a DiagramNode> {
        let mut out = Vec::new();
        for &n in self.inside(id) {
            out.push(n);
            if depth >= DEEPEST {
                out.extend(self.items_flat(n.id));
            }
        }
        out
    }

    fn items_flat(&self, id: u64) -> Vec<&'a DiagramNode> {
        let mut out = Vec::new();
        let mut open: Vec<_> = self.inside(Some(id)).iter().rev().copied().collect();
        while let Some(n) = open.pop() {
            out.push(n);
            open.extend(self.inside(Some(n.id)).iter().rev());
        }
        out
    }

    /// The label of an edge, with those that have a place of their own.
    fn label(edge: &DiagramEdge) -> String {
        let more = edge.labels.iter().map(|l| l.text.as_str());
        let all = std::iter::once(edge.label.as_str()).chain(more);
        let all: Vec<&str> = all.filter(|l| !l.trim().is_empty()).collect();
        all.join("\n")
    }

    /// Which way most connections go: `TD`, `BT`, `LR` or `RL`.
    fn direction(&self) -> &'static str {
        let boxes: HashMap<u64, Box2> = self.page.nodes.iter().map(|n| (n.id, n.bounds)).collect();
        // How many go on and back, and how far apart their shapes are.
        let (mut over, mut down) = ((0i32, 0i32, 0f64), (0i32, 0i32, 0f64));
        for e in &self.edges {
            let (Some((from, _)), Some((to, _))) = (e.from_node, e.to_node) else {
                continue;
            };
            let ends = (boxes.get(&from).copied(), boxes.get(&to).copied());
            let (Some(mut a), Some(mut b)) = ends else {
                continue;
            };
            if e.stroke.start_arrow && !e.stroke.end_arrow {
                std::mem::swap(&mut a, &mut b);
            }
            let count = |way: &mut (i32, i32, f64), a: (f32, f32), b: (f32, f32)| {
                let (on, back) = (b.0 - (a.0 + a.1), a.0 - (b.0 + b.1));
                if on >= 0. || back >= 0. {
                    way.0 += if on >= 0. { 1 } else { -1 };
                    way.1 += 1;
                    way.2 += f64::from(on.max(back));
                }
            };
            count(&mut over, (a.x, a.w), (b.x, b.w));
            count(&mut down, (a.y, a.h), (b.y, b.h));
        }
        let level = over
            .0
            .abs()
            .cmp(&down.0.abs())
            .then(over.1.cmp(&down.1))
            .then(over.2.total_cmp(&down.2))
            .is_gt();
        match (level, if level { over.0 } else { down.0 } < 0) {
            (true, false) => "LR",
            (true, true) => "RL",
            (false, false) => "TD",
            (false, true) => "BT",
        }
    }
}

/// A shape has others in it, or is made for that.
fn holds(tree: &Tree, n: &DiagramNode) -> bool {
    n.group || n.frame.is_some() || !tree.inside(Some(n.id)).is_empty()
}

fn bold(n: &DiagramNode) -> bool {
    style_value(&n.source_style, "fontStyle")
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(|v| v & 1 != 0)
}

fn dash_of(n: &DiagramNode) -> DashKind {
    if style_value(&n.source_style, "dashed") != Some("1") {
        return DashKind::Solid;
    }
    let first = style_value(&n.source_style, "dashPattern")
        .and_then(|p| p.split_whitespace().next()?.parse::<f32>().ok());
    if first.is_some_and(|v| v <= 2.) {
        DashKind::Dotted
    } else {
        DashKind::Dashed
    }
}

fn line_dash(e: &DiagramEdge) -> DashKind {
    match e.stroke.dash.first() {
        None => DashKind::Solid,
        Some(v) if *v <= 2.5 => DashKind::Dotted,
        Some(_) => DashKind::Dashed,
    }
}

/// The border and the inside of a shape, if they can be seen.
fn paint(n: &DiagramNode) -> (Option<Color>, Option<Color>) {
    let seen = |c: Color| (c[3] > 0).then_some(c);
    let fill = n.fill.and_then(seen).filter(|_| !n.group);
    let line = seen(n.stroke).filter(|_| n.stroke_width > 0. && !n.group);
    (fill, line)
}

// ---------------------------------------------------------------- Mermaid

/// A label between quotes in Mermaid.
fn mermaid_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len() + 2);
    out.push('"');
    if label.trim().is_empty() {
        out.push(' ');
    }
    for c in label.trim().chars() {
        match c {
            '"' => out.push_str("#quot;"),
            '<' => out.push_str("#lt;"),
            '>' => out.push_str("#gt;"),
            '&' => out.push_str("#amp;"),
            '#' | ';' | '%' | '{' | '}' | '\\' | '`' | '*' => {
                out.push_str(&format!("#{};", c as u32));
            }
            '\n' => out.push_str("<br/>"),
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A Mermaid flowchart (`.mmd`) with every page of the diagram.
pub fn write_mermaid(session: &DiagramSession) -> Result<String> {
    let views: Vec<_> = (0..session.pages().len())
        .map(|i| session.shown_page(i))
        .collect();
    let mut trees = views
        .iter()
        .map(|page| Tree::of(page))
        .collect::<Result<Vec<_>>>()?;
    let mut out = String::from("---\ntitle: \"");
    for c in views[0].name.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '%' => out.push_str("\\x25"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    writeln!(
        out,
        "\"\n---\nflowchart {}",
        trees.first().map_or("TD", Tree::direction)
    )?;
    let mut chart = Chart {
        out,
        count: 0,
        looks: Vec::new(),
    };
    let several = trees.len() > 1;
    if several {
        writeln!(chart.out, "%% {PAGES}")?;
    }
    for (i, tree) in trees.iter_mut().enumerate() {
        if several {
            let name = mermaid_label(&tree.page.name);
            writeln!(chart.out, "  subgraph p{}[{name}]", i + 1)?;
            writeln!(chart.out, "    direction {}", tree.direction())?;
        }
        chart.shapes(tree, None, usize::from(several), usize::from(several))?;
        if several {
            chart.out.push_str("  end\n");
        }
    }
    let mut lines = Vec::new();
    for tree in &trees {
        for e in &tree.edges {
            let look = chart.edge(tree, e)?;
            lines.push(look);
        }
    }
    for tree in &trees {
        chart.links(tree)?;
    }
    for (i, (look, names)) in chart.looks.iter().enumerate() {
        writeln!(chart.out, "  classDef s{} {look}", i + 1)?;
        writeln!(chart.out, "  class {} s{}", names.join(","), i + 1)?;
    }
    // Lines that look the same share one statement.
    let mut shared: Vec<(String, Vec<String>)> = Vec::new();
    let mut known: HashMap<String, usize> = HashMap::new();
    for (i, look) in lines.into_iter().enumerate() {
        if look.is_empty() {
            continue;
        }
        let at = *known.entry(look.clone()).or_insert_with(|| {
            shared.push((look, Vec::new()));
            shared.len() - 1
        });
        shared[at].1.push(i.to_string());
    }
    for (look, which) in shared {
        writeln!(chart.out, "  linkStyle {} {look}", which.join(","))?;
    }
    Ok(chart.out)
}

struct Chart {
    out: String,
    count: usize,
    /// Each look once, with the names of the shapes that have it.
    looks: Vec<(String, Vec<String>)>,
}

impl Chart {
    fn shapes(
        &mut self,
        tree: &mut Tree,
        parent: Option<u64>,
        depth: usize,
        indent: usize,
    ) -> Result<()> {
        for n in tree.items(parent, depth) {
            self.count += 1;
            let name = format!("n{}", self.count);
            let label = mermaid_label(&n.label);
            let space = "  ".repeat(indent + 1);
            let nests = holds(tree, n) && depth < DEEPEST;
            tree.names.insert(n.id, name.clone());
            if nests {
                writeln!(self.out, "{space}subgraph {name}[{label}]")?;
                self.shapes(tree, Some(n.id), depth + 1, indent + 1)?;
                writeln!(self.out, "{space}end")?;
            } else {
                writeln!(self.out, "{space}{name}{}", mermaid_shape(n, &label))?;
            }
            let look = mermaid_look(n, nests);
            if !look.is_empty() {
                match self.looks.iter_mut().find(|l| l.0 == look) {
                    Some(l) => l.1.push(name),
                    None => self.looks.push((look, vec![name])),
                }
            }
        }
        Ok(())
    }

    /// Writes a connection and gives back its look.
    fn edge(&mut self, tree: &Tree, e: &DiagramEdge) -> Result<String> {
        let name = |end: Option<(u64, Port)>| {
            end.and_then(|(id, _)| tree.names.get(&id))
                .map_or("", String::as_str)
        };
        let (mut from, mut to) = (name(e.from_node), name(e.to_node));
        let (mut start, mut end) = (
            e.stroke.start_arrow.then_some(e.stroke.start_kind),
            e.stroke.end_arrow.then_some(e.stroke.end_kind),
        );
        if end.is_none() && start.is_some() {
            std::mem::swap(&mut from, &mut to);
            std::mem::swap(&mut start, &mut end);
        }
        let dash = line_dash(e);
        let thick = dash == DashKind::Solid && e.stroke.width >= 3.;
        // Both ends have the same head in Mermaid, or the start has none.
        let (left, right) = match end {
            None => ("", ""),
            Some(Arrow::Oval | Arrow::Circle | Arrow::CirclePlus) => ("o", "o"),
            Some(Arrow::Cross) => ("x", "x"),
            Some(_) => ("<", ">"),
        };
        let left = if start.is_some() { left } else { "" };
        let body = match (dash == DashKind::Solid, thick, right) {
            (false, _, _) => "-.-",
            (true, true, "") => "===",
            (true, true, _) => "==",
            (true, false, "") => "---",
            (true, false, _) => "--",
        };
        write!(self.out, "  {from} {left}{body}{right}")?;
        let label = Tree::label(e);
        if !label.is_empty() {
            write!(self.out, "|{}|", mermaid_label(&label))?;
        }
        writeln!(self.out, " {to}")?;

        let mut look = Vec::new();
        if e.stroke.color != LINE {
            look.push(format!("stroke:{}", hex(e.stroke.color)));
        }
        let usual = if thick { THICK_WIDTH } else { LINE_WIDTH };
        if e.stroke.width != usual {
            look.push(format!("stroke-width:{}px", short(e.stroke.width)));
        }
        if dash == DashKind::Dashed {
            look.push("stroke-dasharray:6 4".to_owned());
        }
        if let Some(c) = e.label_color {
            look.push(format!("color:{}", hex(c)));
        }
        Ok(look.join(","))
    }

    fn links(&mut self, tree: &Tree) -> Result<()> {
        for n in &tree.page.nodes {
            let link = n.data.as_ref().and_then(|d| d.value("link"));
            if let (Some(name), Some(link)) = (tree.names.get(&n.id), link.and_then(web_link)) {
                writeln!(self.out, "  click {name} href \"{}\"", coded_link(link))?;
            }
        }
        Ok(())
    }
}

fn short(v: f32) -> String {
    number(f64::from((v * 100.).round() / 100.))
}

fn mermaid_shape(n: &DiagramNode, label: &str) -> String {
    let flipped = |k| style_value(&n.source_style, k) == Some("1");
    let turned = style_value(&n.source_style, "direction") == Some("west");
    let named = |shape: &str| format!("@{{ shape: {shape}, label: {label} }}");
    match (key_of(n), n.kind) {
        ("rectangle", NodeKind::RoundedRect) => {
            if n.radius.is_some_and(|r| r * 2. >= n.bounds.h - 1.) {
                format!("([{label}])")
            } else {
                format!("({label})")
            }
        }
        ("ellipse", _) => format!("(({label}))"),
        ("doubleEllipse", _) => format!("((({label})))"),
        ("rhombus", _) => format!("{{{label}}}"),
        ("cylinder" | "cylinder3" | "datastore", _) => format!("[({label})]"),
        ("hexagon", _) => format!("{{{{{label}}}}}"),
        ("process", _) => format!("[[{label}]]"),
        ("parallelogram", _) if flipped("flipH") => format!("[\\{label}\\]"),
        ("parallelogram", _) => format!("[/{label}/]"),
        ("trapezoid", _) if flipped("flipV") || turned => format!("[\\{label}/]"),
        ("trapezoid", _) => format!("[/{label}\\]"),
        ("step", _) => format!(">{label}]"),
        (key, _) => {
            let shape = MERMAID_SHAPES.iter().find(|(_, k)| *k == key);
            shape.map_or_else(|| format!("[{label}]"), |(name, _)| named(name))
        }
    }
}

/// Mermaid's names for the shapes that have no brackets of their own, and
/// draw.io's.
pub(crate) const MERMAID_SHAPES: [(&str, &str); 10] = [
    ("doc", "document"),
    ("tri", "triangle"),
    ("delay", "delay"),
    ("curv-trap", "display"),
    ("flag", "tape"),
    ("notch-rect", "card"),
    ("sl-rect", "manualInput"),
    ("bow-rect", "dataStorage"),
    ("win-pane", "internalStorage"),
    ("cross-circ", "sumEllipse"),
];

/// How a shape differs from one that Mermaid says nothing about.
fn mermaid_look(n: &DiagramNode, container: bool) -> String {
    let (fill, line) = paint(n);
    let usual = if container { FRAME_FILL } else { [255; 4] };
    let mut look = Vec::new();
    if fill != Some(usual) {
        look.push(format!("fill:{}", fill.map_or("none".to_owned(), hex)));
    }
    match line {
        None => look.push("stroke:none".to_owned()),
        Some(c) => {
            if c != LINE {
                look.push(format!("stroke:{}", hex(c)));
            }
            if n.stroke_width != LINE_WIDTH {
                look.push(format!("stroke-width:{}px", short(n.stroke_width)));
            }
            match dash_of(n) {
                DashKind::Solid => {}
                DashKind::Dashed => look.push("stroke-dasharray:6 4".to_owned()),
                DashKind::Dotted => look.push("stroke-dasharray:2 3".to_owned()),
            }
        }
    }
    if n.text_color != INK {
        look.push(format!("color:{}", hex(n.text_color)));
    }
    if n.font_size != FONT_SIZE {
        look.push(format!("font-size:{}px", short(n.font_size)));
    }
    if bold(n) {
        look.push("font-weight:bold".to_owned());
    }
    look.join(",")
}

// --------------------------------------------------------------- Graphviz

/// Text between quotes in Graphviz.
fn dot_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '&' => out.push_str("&amp;"),
            '%' => out.push_str("&#37;"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Pixels as points, of which an inch has 72.
fn points(v: f32) -> String {
    number(f64::from(v) * 0.75)
}

/// A Graphviz file (`.dot`, `.gv`): one graph for each page.
pub fn write_dot(session: &DiagramSession) -> Result<String> {
    let mut out = String::new();
    for i in 0..session.pages().len() {
        let page = session.shown_page(i);
        dot_page(&page, &mut out)?;
    }
    Ok(out)
}

fn dot_page(page: &DiagramPage, out: &mut String) -> Result<()> {
    let mut tree = Tree::of(page)?;
    writeln!(out, "digraph {} {{", dot_text(&page.name))?;
    let way = match tree.direction() {
        "TD" => "TB",
        way => way,
    };
    let edges = &tree.edges;
    let most = |n: usize| n > 0 && n * 2 >= edges.len();
    let lines = if most(edges.iter().filter(|e| e.curved).count()) {
        "curved"
    } else if most(edges.iter().filter(|e| e.orthogonal).count()) || edges.is_empty() {
        "ortho"
    } else {
        "line"
    };
    write!(
        out,
        "  graph [charset=\"UTF-8\", rankdir={way}, compound=true, splines={lines}, bb=\"0,0,{},{}\"",
        points(page.width),
        points(page.height)
    )?;
    if let Some(c) = page.background_color() {
        write!(out, ", bgcolor=\"{}\"", hex(c))?;
    }
    writeln!(out, "];")?;
    writeln!(
        out,
        "  node [shape=box, style=filled, fillcolor=\"#ffffff\", color=\"{0}\", fontcolor=\"{1}\", penwidth={2}, fontsize={3}, fixedsize=true];",
        hex(LINE),
        hex(INK),
        points(LINE_WIDTH),
        points(FONT_SIZE)
    )?;
    writeln!(
        out,
        "  edge [color=\"{0}\", penwidth={1}, fontsize={2}, arrowhead=vee];",
        hex(LINE),
        points(LINE_WIDTH),
        points(FONT_SIZE)
    )?;
    let mut count = 0;
    dot_shapes(&mut tree, None, 0, &mut count, out)?;
    for e in &tree.edges {
        dot_edge(&tree, e, out)?;
    }
    out.push_str("}\n");
    Ok(())
}

fn dot_url(n: &DiagramNode) -> Option<String> {
    let link = web_link(n.data.as_ref()?.value("link")?)?;
    Some(format!("\"{}\"", coded_link(link).replace('&', "&amp;")))
}

fn dot_shapes(
    tree: &mut Tree,
    parent: Option<u64>,
    depth: usize,
    count: &mut usize,
    out: &mut String,
) -> Result<()> {
    let space = "  ".repeat(depth + 1);
    let height = tree.page.height;
    for n in tree.items(parent, depth) {
        *count += 1;
        let name = format!("n{count}");
        let (fill, line) = paint(n);
        let b = n.bounds;
        let mut look = Vec::new();
        // Graphviz leaves out a container with nothing in it.
        let nests = depth < DEEPEST && !tree.inside(Some(n.id)).is_empty();
        let mut style = String::from("filled");
        if n.kind == NodeKind::RoundedRect && key_of(n) == "rectangle" {
            style.push_str(",rounded");
        }
        match dash_of(n) {
            DashKind::Solid => {}
            DashKind::Dashed => style.push_str(",dashed"),
            DashKind::Dotted => style.push_str(",dotted"),
        }
        if style != "filled" || nests {
            look.push(format!("style=\"{style}\""));
        }
        let color = |c: Option<Color>| c.map_or("transparent".to_owned(), hex);
        if fill != Some([255; 4]) || nests {
            look.push(format!("fillcolor=\"{}\"", color(fill)));
        }
        if line != Some(LINE) || nests {
            look.push(format!("color=\"{}\"", color(line)));
        }
        if n.text_color != INK || nests {
            look.push(format!("fontcolor=\"{}\"", hex(n.text_color)));
        }
        if (n.stroke_width != LINE_WIDTH && line.is_some()) || nests {
            look.push(format!("penwidth={}", points(n.stroke_width)));
        }
        if n.font_size != FONT_SIZE || nests {
            look.push(format!("fontsize={}", points(n.font_size)));
        }
        if bold(n) {
            look.push("fontname=\"Helvetica-Bold\"".to_owned());
        }
        if let Some(link) = dot_url(n) {
            look.push(format!("URL={link}"));
        }
        let label = dot_text(n.label.trim());
        tree.names.insert(n.id, name.clone());
        if nests {
            tree.nests.insert(n.id);
            writeln!(out, "{space}subgraph cluster_{name} {{")?;
            writeln!(
                out,
                "{space}  graph [label={label}, bb=\"{},{},{},{}\", {}];",
                points(b.x),
                points(height - b.y - b.h),
                points(b.x + b.w),
                points(height - b.y),
                look.join(", ")
            )?;
            dot_shapes(tree, Some(n.id), depth + 1, count, out)?;
            writeln!(out, "{space}}}")?;
            continue;
        }
        let shape = dot_shape(n);
        if shape != "box" {
            look.insert(0, format!("shape={shape}"));
        }
        let (x, y) = b.center();
        let mut all = vec![
            format!("label={label}"),
            format!("pos=\"{},{}!\"", points(x), points(height - y)),
            format!("width={}", number(f64::from(b.w) / 96.)),
            format!("height={}", number(f64::from(b.h) / 96.)),
        ];
        all.append(&mut look);
        writeln!(out, "{space}{name} [{}];", all.join(", "))?;
    }
    Ok(())
}

fn dot_shape(n: &DiagramNode) -> &'static str {
    let flipped = |k| style_value(&n.source_style, k) == Some("1");
    if n.kind == NodeKind::TextBox {
        return "plaintext";
    }
    match key_of(n) {
        "trapezoid" if flipped("flipV") => "invtrapezium",
        "triangle" if style_value(&n.source_style, "direction") == Some("south") => "invtriangle",
        key => DOT_SHAPES
            .iter()
            .find(|(_, k)| *k == key)
            .map_or("box", |(name, _)| name),
    }
}

/// Graphviz's names of shapes and draw.io's.
pub(crate) const DOT_SHAPES: [(&str, &str); 17] = [
    ("ellipse", "ellipse"),
    ("doublecircle", "doubleEllipse"),
    ("diamond", "rhombus"),
    ("cylinder", "cylinder3"),
    ("cylinder", "cylinder"),
    ("hexagon", "hexagon"),
    ("parallelogram", "parallelogram"),
    ("trapezium", "trapezoid"),
    ("triangle", "triangle"),
    ("octagon", "mxgraph.basic.octagon2"),
    ("pentagon", "mxgraph.basic.pentagon"),
    ("star", "star"),
    ("note", "note"),
    ("folder", "folder"),
    ("box3d", "cube"),
    ("cds", "step"),
    ("rarrow", "singleArrow"),
];

/// A side or corner of a shape as a point of the compass.
fn compass(port: Port) -> Option<&'static str> {
    if port == Port::Floating {
        return None;
    }
    let (x, y) = port.drawio_ratio();
    COMPASS
        .iter()
        .find(|(_, at)| *at == (x, y))
        .map(|(name, _)| *name)
}
pub(crate) const COMPASS: [(&str, (f32, f32)); 9] = [
    ("n", (0.5, 0.)),
    ("s", (0.5, 1.)),
    ("e", (1., 0.5)),
    ("w", (0., 0.5)),
    ("ne", (1., 0.)),
    ("nw", (0., 0.)),
    ("se", (1., 1.)),
    ("sw", (0., 1.)),
    ("c", (0.5, 0.5)),
];

fn dot_arrow(kind: Arrow) -> &'static str {
    match kind {
        Arrow::Triangle | Arrow::Block | Arrow::BlockThin | Arrow::DoubleBlock => "normal",
        Arrow::Open | Arrow::OpenThin | Arrow::Async | Arrow::OpenAsync => "open",
        Arrow::Diamond | Arrow::DiamondThin => "diamond",
        Arrow::Oval | Arrow::Circle | Arrow::CirclePlus | Arrow::HalfCircle => "dot",
        Arrow::Cross | Arrow::Dash | Arrow::BaseDash | Arrow::ErOne | Arrow::ErMandOne => "tee",
        Arrow::ErMany | Arrow::ErOneToMany | Arrow::ErZeroToMany => "crow",
        Arrow::ErZeroToOne => "odot",
        Arrow::Box => "box",
        Arrow::Classic | Arrow::ClassicThin | Arrow::Stealth => "vee",
    }
}

fn dot_edge(tree: &Tree, e: &DiagramEdge, out: &mut String) -> Result<()> {
    let mut all = Vec::new();
    let mut ends = Vec::new();
    for (end, cluster, side) in [
        (e.from_node, "ltail", "tailport"),
        (e.to_node, "lhead", "headport"),
    ] {
        let Some((id, port)) = end else {
            return Ok(());
        };
        let Some(name) = tree.names.get(&id) else {
            return Ok(());
        };
        // An edge joins shapes. One to a container goes to a shape in it, and
        // stops at the border.
        let mut leaf = id;
        while let Some(first) = tree.inside(Some(leaf)).first() {
            leaf = first.id;
        }
        let shape = tree.names.get(&leaf).unwrap_or(name);
        if tree.nests.contains(&id) {
            all.push(format!("{cluster}=cluster_{name}"));
            ends.push(shape.clone());
        } else {
            ends.push(name.clone());
        }
        if let Some(at) = compass(port) {
            all.push(format!("{side}={at}"));
        }
    }
    let label = Tree::label(e);
    if !label.is_empty() {
        all.push(format!("label={}", dot_text(&label)));
    }
    let s = &e.stroke;
    match (s.start_arrow, s.end_arrow) {
        (false, false) => all.push("dir=none".to_owned()),
        (true, false) => all.push("dir=back".to_owned()),
        (true, true) => all.push("dir=both".to_owned()),
        (false, true) => {}
    }
    if s.end_arrow && dot_arrow(s.end_kind) != "vee" {
        all.push(format!("arrowhead={}", dot_arrow(s.end_kind)));
    }
    if s.start_arrow {
        all.push(format!("arrowtail={}", dot_arrow(s.start_kind)));
    }
    match line_dash(e) {
        DashKind::Solid => {}
        DashKind::Dashed => all.push("style=dashed".to_owned()),
        DashKind::Dotted => all.push("style=dotted".to_owned()),
    }
    if s.color != LINE {
        all.push(format!("color=\"{}\"", hex(s.color)));
    }
    if s.width != LINE_WIDTH {
        all.push(format!("penwidth={}", points(s.width)));
    }
    if let Some(c) = e.label_color {
        all.push(format!("fontcolor=\"{}\"", hex(c)));
    }
    if let Some(size) = e.font_size {
        all.push(format!("fontsize={}", points(size)));
    }
    write!(out, "  {} -> {}", ends[0], ends[1])?;
    if !all.is_empty() {
        write!(out, " [{}]", all.join(", "))?;
    }
    out.push_str(";\n");
    Ok(())
}
