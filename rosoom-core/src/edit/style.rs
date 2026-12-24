// SPDX-License-Identifier: MPL-2.0
//! The style of shapes and connectors as a whole: copied from one to others,
//! kept for new ones, cleared, and read and written as draw.io's text.
use super::typeface::{BOLD, ITALIC, UNDERLINE};
use super::*;
use crate::formats::drawio;

/// What shapes give each other besides colours and letters, by draw.io's names.
const PAINT: [&str; 22] = [
    "shadow",
    "dashed",
    "dashPattern",
    "fixDash",
    "gradientColor",
    "gradientDirection",
    "swimlaneFillColor",
    "glass",
    "labelBackgroundColor",
    "labelBorderColor",
    "comic",
    "sketch",
    "fillWeight",
    "hachureGap",
    "hachureAngle",
    "jiggle",
    "disableMultiStroke",
    "disableMultiStrokeFill",
    "fillStyle",
    "curveFitting",
    "simplification",
    "comicStyle",
];

/// Where a label is in its shape.
const SIDES: [&str; 7] = [
    "align",
    "verticalAlign",
    "spacing",
    "spacingTop",
    "spacingBottom",
    "spacingLeft",
    "spacingRight",
];

/// The same for connectors, of what Rosoom only keeps for draw.io.
const LINE_PAINT: [&str; 13] = [
    "shadow",
    "labelBackgroundColor",
    "labelBorderColor",
    "comic",
    "sketch",
    "jiggle",
    "disableMultiStroke",
    "curveFitting",
    "simplification",
    "comicStyle",
    "flowAnimation",
    "flowAnimationDuration",
    "flowAnimationDirection",
];

/// What the text of a style leaves out, because something else says it: what
/// the label has inside, a frame, and bends that Rosoom finds.
const APART: [&str; 3] = ["html", "rosoomFrame", "rosoomRoute"];

/// More would not be read back from a file.
const MAX_STYLE: usize = 3800;

/// A shape or a connector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cell {
    Shape(u64),
    Line(u64),
}

/// The look of a shape or a connector, for others to take over.
#[derive(Clone, Debug)]
pub struct CellStyle(Model);

#[derive(Clone, Debug)]
enum Model {
    Shape(Box<DiagramNode>),
    Line(Box<DiagramEdge>),
}

/// The styles that new shapes, text boxes and connectors get.
#[derive(Clone, Debug, Default)]
pub(super) struct Defaults {
    shape: Option<CellStyle>,
    text: Option<CellStyle>,
    line: Option<CellStyle>,
}

/// The part of a written style that means nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadStyle(pub String);

impl std::fmt::Display for BadStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "not a style: {}", self.0)
    }
}
impl std::error::Error for BadStyle {}

struct Letters {
    font: String,
    size: f32,
    color: Color,
    bits: u8,
}

impl Letters {
    fn changes(&self) -> Vec<Retype> {
        let mut all = vec![
            Retype::Size(self.size),
            Retype::Color(self.color),
            Retype::Bold(self.bits & BOLD != 0),
            Retype::Italic(self.bits & ITALIC != 0),
            Retype::Underline(self.bits & UNDERLINE != 0),
        ];
        if !self.font.is_empty() {
            all.push(Retype::Font(self.font.clone()));
        }
        all
    }
}

/// Give a style these keys of another one.
fn copy_keys<'a>(to: &mut String, from: &str, keys: impl IntoIterator<Item = &'a str>) {
    let before = to.clone();
    let (want, have) = (drawio::shape_style(from), drawio::shape_style(&before));
    let names: Vec<&str> = before.split(';').filter(|p| !p.contains('=')).collect();
    let names = names.join(";");
    let named = drawio::shape_style(&names);
    for key in keys {
        let value = want.get(key).copied().filter(|v| *v != "inherit");
        if value == have.get(key).copied() {
            continue;
        }
        // A name such as `blue;` would still say something else.
        let value = value.or(named.contains_key(key).then_some("none"));
        set_style(to, key, value);
    }
}

impl DiagramNode {
    /// Is it more than a group, a picture or an icon?
    fn is_plain(&self) -> bool {
        !self.group && self.cloud_style.is_none() && self.picture.is_none() && self.art.is_none()
    }

    /// Does it have an outline and a fill of its own?
    fn painted(&self) -> bool {
        self.kind != NodeKind::TextBox && self.is_plain()
    }

    fn letters(&self) -> Letters {
        Letters {
            font: self.font_family.clone(),
            size: self.font_size,
            color: self.text_color,
            bits: self.font_bits(),
        }
    }

    fn set_letters(&mut self, letters: &Letters) -> Result<()> {
        for change in letters.changes() {
            self.retype(&change)?;
        }
        if letters.font.is_empty() {
            self.font_family.clear();
            if self.cloud_style.is_none() && style_value(&self.source_style, "fontFamily").is_some()
            {
                let mut style = self.source_style.to_string();
                set_style(&mut style, "fontFamily", None);
                self.source_style = style.into();
            }
        }
        Ok(())
    }

    /// Take over the look, not the kind of shape, the text or its direction.
    fn wear(&mut self, from: &CellStyle, corners: bool) -> Result<()> {
        let n = match &from.0 {
            Model::Shape(n) => n,
            Model::Line(e) => {
                self.set_letters(&e.letters())?;
                if self.painted() && e.stroke.width > 0. {
                    self.stroke = e.stroke.color;
                    self.stroke_width = e.stroke.width;
                    let mut style = self.own_style().to_owned();
                    let dash = drawio::dash_style(&e.stroke.dash);
                    copy_keys(&mut style, &dash, ["dashed", "dashPattern", "fixDash"]);
                    self.set_source(style)?;
                }
                return Ok(());
            }
        };
        self.set_letters(&n.letters())?;
        let mut style = self.own_style().to_owned();
        let theirs = n.own_style();
        let texts = self.kind == NodeKind::TextBox && n.kind == NodeKind::TextBox;
        if self.painted() && n.painted() {
            self.fill = n.fill;
            self.stroke = n.stroke;
            self.stroke_width = n.stroke_width;
            copy_keys(&mut style, theirs, PAINT);
            // The colours have it, and draw.io would count it twice.
            set_style(&mut style, "opacity", None);
            if corners && crate::shapes::key(&style) == crate::shapes::key(theirs) {
                copy_keys(&mut style, theirs, ["rounded", "arcSize"]);
                self.radius = n.radius;
                let boxes = |k| matches!(k, NodeKind::Rectangle | NodeKind::RoundedRect);
                if boxes(self.kind) && boxes(n.kind) {
                    self.kind = n.kind;
                }
            }
        } else if !texts {
            return Ok(());
        }
        if self.aligns() && n.aligns() && self.source_style.titled() == n.source_style.titled() {
            copy_keys(&mut style, theirs, SIDES);
        }
        self.set_source(style)
    }

    fn set_source(&mut self, style: String) -> Result<()> {
        if style != self.own_style() {
            ensure!(style.len() <= MAX_STYLE, "style limit");
            self.source_style = style.into();
        }
        Ok(())
    }

    /// Look like a new shape again. The corners say what shape it is, so they
    /// stay.
    fn clear_look(&mut self) -> Result<()> {
        let mut plain = Self::fresh(0, self.kind, self.bounds, String::new(), 0);
        if table::is_part(self) {
            // Its table shows through.
            plain.fill = None;
        }
        // The name of an icon or a picture is no title.
        plain.headline = self.painted() || self.kind == NodeKind::TextBox;
        self.wear(&CellStyle(Model::Shape(Box::new(plain))), false)
    }
}

impl DiagramEdge {
    fn letters(&self) -> Letters {
        Letters {
            font: self.font_family.clone(),
            size: self.label_size(),
            color: self.label_color.unwrap_or(INK),
            bits: self.font_style,
        }
    }

    fn set_letters(&mut self, letters: &Letters) -> Result<()> {
        for change in letters.changes() {
            self.retype(None, &change)?;
        }
        if letters.font.is_empty() {
            self.font_family.clear();
        }
        Ok(())
    }

    /// Take over the look, not the route, the texts or their direction.
    fn wear_style(&mut self, from: &CellStyle) -> Result<()> {
        let e = match &from.0 {
            Model::Line(e) => e,
            Model::Shape(n) => {
                self.set_letters(&n.letters())?;
                if n.painted() && n.stroke_width > 0. {
                    self.stroke.color = n.stroke;
                    self.stroke.width = n.stroke_width;
                    self.stroke.dash = drawio::dash_of(n.own_style(), n.stroke_width);
                }
                return Ok(());
            }
        };
        self.set_letters(&e.letters())?;
        // A label in the colour of its line goes on doing so.
        self.label_color = e.label_color;
        self.label_color_explicit = e.label_color_explicit;
        let (to, from) = (&mut self.stroke, &e.stroke);
        to.color = from.color;
        to.width = from.width;
        to.dash = from.dash.clone();
        (to.start_arrow, to.end_arrow) = (from.start_arrow, from.end_arrow);
        (to.start_kind, to.end_kind) = (from.start_kind, from.end_kind);
        (to.start_fill, to.end_fill) = (from.start_fill, from.end_fill);
        (to.start_size, to.end_size) = (from.start_size, from.end_size);
        to.jump = from.jump;
        if !self.curved {
            self.rounded = e.rounded.or(self.rounded);
        }
        let bare = e.uncut().then_some("none");
        if bare.is_some() != self.uncut() {
            set_style(&mut self.hang, "labelBackgroundColor", bare);
            if self.hang == ";" {
                self.hang.clear();
            }
        }
        let mut extra = self.extra.as_deref().unwrap_or_default().to_owned();
        let theirs = e.extra.as_deref().unwrap_or_default();
        copy_keys(&mut extra, theirs, LINE_PAINT);
        self.extra = (!extra.trim_matches(';').is_empty()).then(|| extra.into());
        Ok(())
    }
}

impl DiagramPage {
    /// Can its look be copied? A group has none.
    pub fn has_style(&self, cell: Cell) -> bool {
        match cell {
            Cell::Shape(id) => self.nodes.iter().any(|n| n.id == id && !n.group),
            Cell::Line(id) => self.edges.iter().any(|e| e.id == id),
        }
    }

    /// Can its style be edited as text? See [`Self::style_text`].
    pub fn has_style_text(&self, cell: Cell) -> bool {
        match cell {
            Cell::Shape(id) => self.nodes.iter().any(|n| n.id == id && n.is_plain()),
            Cell::Line(_) => self.has_style(cell),
        }
    }

    /// The look of a shape or a connector. None for a group, which has none.
    pub fn style_of(&self, cell: Cell) -> Option<CellStyle> {
        Some(CellStyle(match cell {
            Cell::Shape(id) => {
                let mut n = self.nodes.iter().find(|n| n.id == id && !n.group)?.clone();
                n.label.clear();
                n.html_label = None;
                n.runs = Default::default();
                Model::Shape(Box::new(n))
            }
            Cell::Line(id) => {
                let mut e = self.edges.iter().find(|e| e.id == id)?.clone();
                e.label.clear();
                e.html_label = None;
                e.runs = Default::default();
                e.labels.clear();
                Model::Line(Box::new(e))
            }
        }))
    }

    /// The style as draw.io's text, without what is not part of the look. None
    /// for a group, and for a picture or an icon: theirs is the picture itself.
    pub fn style_text(&self, cell: Cell) -> Option<String> {
        match cell {
            Cell::Shape(id) => {
                let n = self.nodes.iter().find(|n| n.id == id)?;
                n.style_text(self.width, self.height).ok()
            }
            Cell::Line(id) => {
                let e = self.edges.iter().find(|e| e.id == id)?;
                self.line_text(e).ok()
            }
        }
    }

    /// This connector alone on a page, with plain boxes at its ends.
    fn line_text(&self, edge: &DiagramEdge) -> Result<String> {
        let mut page = blank(self.width, self.height)?;
        let ends = [edge.from_node, edge.to_node].into_iter().flatten();
        for (id, _) in ends {
            if page.nodes.iter().any(|n| n.id == id) {
                continue;
            }
            let end = self.nodes.iter().find(|n| n.id == id).context("no end")?;
            let end = DiagramNode::fresh(id, NodeKind::Rectangle, end.bounds, String::new(), 0);
            page.nodes.push(end);
        }
        let mut e = edge.clone();
        e.label.clear();
        e.html_label = None;
        e.runs = Default::default();
        e.labels.clear();
        e.group_id = None;
        e.layer = 0;
        e.state = CellState::default();
        page.edges.push(e);
        written(&page, "edge")
    }
}

impl DiagramNode {
    fn style_text(&self, width: f32, height: f32) -> Result<String> {
        ensure!(self.is_plain(), "a picture or a group");
        let mut page = blank(width, height)?;
        let mut n = self.clone();
        n.html_label = None;
        n.html_edited = false;
        n.lost_formatting = false;
        n.group_id = None;
        n.local_position = None;
        n.layer = 0;
        n.state = CellState::default();
        page.nodes.push(n);
        written(&page, "vertex")
    }
}

/// A page with nothing on it.
fn blank(width: f32, height: f32) -> Result<DiagramPage> {
    let mut s = DiagramSession::new_blank(width, height)?;
    s.pages.pop().context("no page")
}

/// The style of the only shape or connector of a page, as a file would have it.
fn written(page: &DiagramPage, role: &str) -> Result<String> {
    let xml = crate::write::canonical_page(page, 0, false)?;
    let doc = roxmltree::Document::parse(&xml)?;
    let mut cells = doc.descendants();
    let cell = cells.find(|n| n.attribute(role) == Some("1"));
    let style = cell.and_then(|n| n.attribute("style")).context("cell")?;
    let mut text = tidy(style);
    // One opacity for all of it says the same as three.
    if let Some(all) = style_value(&text, "opacity").map(str::to_owned) {
        for key in ["fillOpacity", "strokeOpacity", "textOpacity"] {
            if style_value(&text, key) == Some(all.as_str()) {
                set_style(&mut text, key, None);
            }
        }
    }
    Ok(text)
}

/// A style without spaces around its parts, and with each key once: the last
/// one, which is the one that counts.
fn tidy(text: &str) -> String {
    let parts: Vec<(&str, Option<&str>)> = text
        .split([';', '\n', '\r'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (k.trim(), Some(v.trim())),
            None => (p, None),
        })
        .collect();
    let last: HashMap<&str, usize> = parts
        .iter()
        .enumerate()
        .filter(|(_, (_, v))| v.is_some())
        .map(|(i, (k, _))| (*k, i))
        .collect();
    let mut out = String::new();
    for (i, (key, value)) in parts.iter().enumerate() {
        match value {
            None => out.push_str(key),
            Some(v) if last.get(key) == Some(&i) && !APART.contains(key) => {
                out.push_str(key);
                out.push('=');
                out.push_str(v);
            }
            Some(_) => continue,
        }
        out.push(';');
    }
    out
}

/// Stop at the first part that is new and means nothing. What Rosoom does not
/// know stays in the file for draw.io, so only wrong values are found.
fn check(text: &str, before: &str) -> Result<()> {
    let known: HashSet<&str> = before.split(';').collect();
    for part in text.split(';').filter(|p| !known.contains(p)) {
        let Some((key, value)) = part.split_once('=') else {
            // A group, an icon or a label is not something to change into.
            if matches!(part, "group" | "edgeLabel") {
                bail!(BadStyle(part.into()));
            }
            continue;
        };
        let number = || value.parse::<f32>().ok().filter(|v| v.is_finite());
        let within = |low: f32, high: f32| number().is_some_and(|v| (low..=high).contains(&v));
        let good = match key {
            "" => false,
            "fillColor"
            | "strokeColor"
            | "fontColor"
            | "gradientColor"
            | "swimlaneFillColor"
            | "labelBackgroundColor"
            | "labelBorderColor" => {
                matches!(value, "none" | "default") || crate::formats::color(value).is_some()
            }
            "fontSize" => within(1., 256.),
            "strokeWidth" => within(0., 64.),
            "opacity" | "fillOpacity" | "strokeOpacity" | "textOpacity" => within(0., 100.),
            "rotation" | "arcSize" | "spacing" | "spacingTop" | "spacingBottom" | "spacingLeft"
            | "spacingRight" => number().is_some_and(|v| v.abs() <= MAX_COORD),
            "startSize" | "endSize" | "jumpSize" => number().is_some_and(|v| v >= 0.),
            "exitX" | "exitY" | "entryX" | "entryY" | "exitDx" | "exitDy" | "entryDx"
            | "entryDy" => number().is_some_and(|v| v.abs() <= 1000.),
            "fontStyle" => value.parse::<u8>().is_ok(),
            "edgeStyle" => matches!(
                value,
                "none"
                    | "orthogonalEdgeStyle"
                    | "segmentEdgeStyle"
                    | "elbowEdgeStyle"
                    | "entityRelationEdgeStyle"
                    | "sequenceEdgeStyle"
            ),
            // A picture has its own command.
            "image" => false,
            _ => true,
        };
        if !good || part.chars().any(char::is_control) {
            bail!(BadStyle(part.into()));
        }
    }
    // Locking has its own command, which also tells the shapes inside.
    if CellState::locks(text) && !CellState::locks(before) {
        let lock = text.split(';').find(|p| CellState::locks(p));
        bail!(BadStyle(lock.unwrap_or("locked=1").into()));
    }
    Ok(())
}

/// Read cells as a file has them.
fn read(cells: &str) -> Result<DiagramPage> {
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    );
    let (mut pages, _) = drawio::editable(xml.as_bytes())?;
    pages.pop().context("no page")
}

fn vertex(id: u64, b: Box2, style: &str) -> String {
    let mut out = format!(r#"<mxCell id="c{id}" parent="1" vertex="1" style=""#);
    crate::write::escape_xml_attr(style, &mut out);
    let Box2 { x, y, w, h } = b;
    out + &format!(
        r#""><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
    )
}

/// Take over what is not the same in two readings. What the text cannot say
/// stays as it is this way.
macro_rules! take {
    ($to:ident, $old:ident, $new:ident: $($field:ident),+) => {
        $(if $old.$field != $new.$field {
            $to.$field = $new.$field;
        })+
    };
}

impl DiagramNode {
    fn read_style(&mut self, before: &str, text: &str) -> Result<()> {
        let one = |style: &str| -> Result<DiagramNode> {
            let page = read(&vertex(1, self.bounds, style))?;
            page.nodes.into_iter().next().context("no shape")
        };
        let (old, new) = (one(before)?, one(text)?);
        if new.group || new.picture.is_some() || new.cloud_style.is_some() || new.art.is_some() {
            // It would be another thing, not another look.
            let name = text
                .split(';')
                .find(|p| !before.split(';').any(|q| q == *p));
            bail!(BadStyle(name.unwrap_or_default().into()));
        }
        // Rosoom shows no box around a text, and the file would lose it.
        if new.kind == NodeKind::TextBox {
            for key in ["fillColor", "strokeColor", "strokeWidth"] {
                let value = style_value(text, key).unwrap_or("none");
                if !matches!(value, "none" | "0") && Some(value) != style_value(before, key) {
                    bail!(BadStyle(format!("{key}={value}")));
                }
            }
        }
        take!(self, old, new: kind, source_style, fill, stroke, stroke_width, font_size,
            font_family, text_color, radius, headline, rtl, rotation_deg);
        ensure!(self.source_style.len() <= MAX_STYLE, "style limit");
        Ok(())
    }
}

impl DiagramEdge {
    /// True when it may need another route.
    fn read_style(&mut self, ends: &[(u64, Box2)], before: &str, text: &str) -> Result<bool> {
        let one = |style: &str| -> Result<DiagramEdge> {
            let mut cells: String = ends.iter().map(|(id, b)| vertex(*id, *b, "")).collect();
            cells += r#"<mxCell id="line" parent="1" edge="1" style=""#;
            crate::write::escape_xml_attr(style, &mut cells);
            cells.push('"');
            for (role, end) in [("source", self.from_node), ("target", self.to_node)] {
                if let Some((id, _)) = end {
                    cells += &format!(r#" {role}="c{id}""#);
                }
            }
            cells += r#"><mxGeometry relative="1" as="geometry">"#;
            for role in ["sourcePoint", "targetPoint"] {
                cells += &format!(r#"<mxPoint x="0" y="0" as="{role}"/>"#);
            }
            cells += "</mxGeometry></mxCell>";
            read(&cells)?.edges.pop().context("no connector")
        };
        let (old, new) = (one(before)?, one(text)?);
        let way = |e: &DiagramEdge| {
            let angled = (e.orthogonal, e.elbow_vertical, e.segment);
            (angled, e.sequence, e.entity, e.curved)
        };
        let ends = |e: &DiagramEdge| (e.from_node, e.to_node, e.from_fixing, e.to_fixing, e.jetty);
        let turned = way(&old) != way(&new);
        let moved = turned || ends(&old) != ends(&new);
        for (to, was, now) in [
            (&mut self.from_node, old.from_node, new.from_node),
            (&mut self.to_node, old.to_node, new.to_node),
        ] {
            if let (Some((_, port)), true, Some((_, new))) = (to.as_mut(), was != now, now) {
                *port = new;
            }
        }
        take!(self, old, new: stroke, orthogonal, elbow_vertical, sequence, entity, segment,
            jetty, curved, rounded, label_color, label_color_explicit, font_size, font_family,
            font_style, sleek, hang, rtl, along_curve, extra, from_fixing, to_fixing);
        if turned {
            if self.auto_route {
                // These bends were never drawn by hand.
                self.waypoints.clear();
                self.local_waypoints = None;
            }
            self.auto_route =
                self.orthogonal && !self.segment && !self.curved && self.waypoints.is_empty();
        }
        Ok(moved)
    }
}

impl DiagramSession {
    /// Give shapes and connectors a style, all in one step to undo. False when
    /// that changes nothing.
    pub fn paste_style(&mut self, page: usize, cells: &[Cell], style: &CellStyle) -> Result<bool> {
        self.change_looks(
            page,
            cells,
            |n| n.wear(style, true),
            |e| e.wear_style(style),
        )
    }

    /// Make shapes and connectors look as new ones do in Rosoom.
    pub fn clear_style(&mut self, page: usize, cells: &[Cell]) -> Result<bool> {
        let blank = blank(100., 100.)?;
        self.change_looks(page, cells, DiagramNode::clear_look, |e| {
            let (a, b) = (Terminal::Point(0., 0.), Terminal::Point(9., 9.));
            let mut plain = blank.draft(0, a, b, e.route_kind());
            // Rounded corners are part of the route a file asks for.
            plain.rounded = e.rounded;
            e.wear_style(&CellStyle(Model::Line(Box::new(plain))))
        })
    }

    fn change_looks(
        &mut self,
        page: usize,
        cells: &[Cell],
        shape: impl Fn(&mut DiagramNode) -> Result<()>,
        line: impl Fn(&mut DiagramEdge) -> Result<()>,
    ) -> Result<bool> {
        let sheet = self.pages.get(page).context("page index out of bounds")?;
        let mut shapes = HashSet::new();
        let mut lines = HashSet::new();
        for cell in cells {
            match cell {
                Cell::Shape(id) => shapes.insert(*id),
                Cell::Line(id) => lines.insert(*id),
            };
        }
        // A group has no look: this is for what is in it.
        let groups = sheet.nodes.iter();
        let groups = groups.filter(|n| n.group && shapes.contains(&n.id));
        let inside = sheet.below(groups.map(|n| n.id).collect());
        shapes.extend(inside);
        let open = |layer: usize| sheet.layers[layer].editable();
        let mut nodes = Vec::new();
        for (at, n) in sheet.nodes.iter().enumerate() {
            if n.group || n.locked || !shapes.contains(&n.id) || !open(n.layer) {
                continue;
            }
            let mut new = n.clone();
            shape(&mut new)?;
            if new != *n {
                nodes.push((at, new));
            }
        }
        let mut edges = Vec::new();
        for (at, e) in sheet.edges.iter().enumerate() {
            if e.locked || !lines.contains(&e.id) || !open(e.layer) {
                continue;
            }
            let mut new = e.clone();
            line(&mut new)?;
            if new != *e {
                edges.push((at, new));
            }
        }
        if nodes.is_empty() && edges.is_empty() {
            return Ok(false);
        }
        self.checkpoint();
        for (at, node) in nodes {
            self.pages[page].nodes[at] = node;
        }
        for (at, edge) in edges {
            self.pages[page].edges[at] = edge;
        }
        Ok(true)
    }

    /// New shapes, text boxes or connectors get this style, whichever it is of.
    pub fn set_default_style(&mut self, style: CellStyle) {
        let place = match &style.0 {
            Model::Line(_) => &mut self.defaults.line,
            Model::Shape(n) if n.kind == NodeKind::TextBox => &mut self.defaults.text,
            Model::Shape(_) => &mut self.defaults.shape,
        };
        *place = Some(style);
    }

    /// New shapes and connectors look as Rosoom makes them again.
    pub fn clear_default_styles(&mut self) {
        self.defaults = Defaults::default();
        self.look = None;
    }

    pub fn has_default_style(&self) -> bool {
        let d = &self.defaults;
        d.shape.is_some() || d.text.is_some() || d.line.is_some()
    }

    /// A new connector in the style for new ones, or like the one changed last.
    pub(super) fn dress_line(&self, edge: &mut DiagramEdge) {
        let mut new = edge.clone();
        if let Some(style) = &self.defaults.line {
            if new.wear_style(style).is_ok() {
                *edge = new;
            }
        } else if let Some(look) = &self.look {
            edge.wear(look);
        }
    }

    /// Give the shape added last the style for new ones.
    pub(super) fn dress_last(&mut self, page: usize) {
        let Some(node) = self.pages[page].nodes.last_mut() else {
            return;
        };
        let text = node.kind == NodeKind::TextBox;
        let d = &self.defaults;
        if let Some(style) = if text { &d.text } else { &d.shape } {
            let mut new = node.clone();
            let corners = matches!(&style.0, Model::Shape(n) if n.kind == new.kind);
            if new.wear(style, corners).is_ok() {
                *node = new;
            }
        }
    }

    /// Add a shape in the style for new ones.
    pub fn insert_shape(
        &mut self,
        page: usize,
        layer: usize,
        kind: NodeKind,
        bounds: Box2,
        label: impl Into<String>,
    ) -> Result<u64> {
        let id = self.insert_node(page, layer, kind, bounds, label)?;
        self.dress_last(page);
        Ok(id)
    }

    /// Give a shape or a connector the style in this text. False when that
    /// changes nothing. A part that means nothing is a [`BadStyle`].
    pub fn set_style_text(&mut self, page: usize, cell: Cell, text: &str) -> Result<bool> {
        let sheet = self.pages.get(page).context("page index out of bounds")?;
        let before = sheet.style_text(cell).context("no style to edit")?;
        let text = tidy(text);
        ensure!(text.len() <= MAX_STYLE, "style limit");
        if text == before {
            return Ok(false);
        }
        check(&text, &before)?;
        match cell {
            Cell::Shape(id) => {
                let at = sheet.nodes.iter().position(|n| n.id == id);
                let at = at.context("node not found")?;
                let mut node = sheet.nodes[at].clone();
                ensure!(
                    !node.locked && sheet.layers[node.layer].editable(),
                    "node not found"
                );
                node.read_style(&before, &text)?;
                if node == sheet.nodes[at] {
                    return Ok(false);
                }
                self.checkpoint();
                self.pages[page].nodes[at] = node;
            }
            Cell::Line(id) => {
                let at = self.edge_index(page, id)?;
                let mut edge = sheet.edges[at].clone();
                let terminals = [edge.from_node, edge.to_node];
                let mut ends = Vec::new();
                for n in &sheet.nodes {
                    if terminals.iter().flatten().any(|(id, _)| *id == n.id) {
                        ends.push((n.id, n.bounds));
                    }
                }
                if edge.read_style(&ends, &before, &text)? {
                    let still = HashMap::new();
                    Scene::new(sheet, &still).route(&mut edge);
                }
                if edge == sheet.edges[at] {
                    return Ok(false);
                }
                self.checkpoint();
                self.pages[page].edges[at] = edge;
            }
        }
        Ok(true)
    }
}
