// SPDX-License-Identifier: MPL-2.0
//! The style of shapes and connectors as a whole: copied from one to others,
//! kept for new ones, cleared, and read and written as draw.io's text.
use super::typeface::{BOLD, ITALIC, UNDERLINE};
use super::*;
use crate::formats::drawio;
use crate::write::Purpose;

/// What shapes give each other besides colours and letters, by draw.io's names.
const PAINT: [&str; 23] = [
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
    "math",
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

/// Connector paint keys stored alongside the structured stroke.
const LINE_PAINT: [&str; 15] = [
    "arcSize",
    "shadow",
    "labelBackgroundColor",
    "labelBorderColor",
    "math",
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

/// What else a style that is passed on says of a shape.
const SHAPE_KEYS: [&str; 10] = [
    "shape",
    "rounded",
    "arcSize",
    "absoluteArcSize",
    "strokeWidth",
    "fontSize",
    "fontFamily",
    "fontStyle",
    "rosoomTitle",
    "opacity",
];

/// The same of a connector.
const LINE_KEYS: [&str; 27] = [
    "shape",
    "width",
    "startSpacing",
    "endSpacing",
    "sourcePerimeterSpacing",
    "targetPerimeterSpacing",
    "perimeterSpacing",
    "rounded",
    "strokeWidth",
    "fontSize",
    "fontFamily",
    "fontStyle",
    "opacity",
    "dashed",
    "dashPattern",
    "fixDash",
    "startArrow",
    "startFill",
    "startSize",
    "endArrow",
    "endFill",
    "endSize",
    "jumpStyle",
    "jumpSize",
    "rosoomAutoCurve",
    "strokeOpacity",
    "textOpacity",
];

/// What the text of a style leaves out, because something else says it: what
/// the label has inside, a frame, and bends that Rosoom finds.
const APART: [&str; 4] = ["html", "rosoomFrame", "rosoomRoute", super::CURVE_MARK];

/// The colors that `inherit` can stand for: the ones of the holder.
const INKS: [&str; 3] = ["fillColor", "strokeColor", "fontColor"];

/// The parts that `opacity` is for.
pub(crate) const SHARES: [&str; 3] = ["fillOpacity", "strokeOpacity", "textOpacity"];

/// More would not be read back from a file.
const MAX_STYLE: usize = 3800;

/// A shape or a connector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

/// The first line of a style that is passed on as text.
const PASSED: &str = "rosoom-style 1";

/// The place of the shape whose letters are passed on.
const SPOT: Box2 = Box2 {
    x: 0.,
    y: 0.,
    w: 100.,
    h: 100.,
};

impl CellStyle {
    /// The same style for another program that runs, such as a second window.
    /// It has the look alone: no label, no data and no picture.
    pub fn to_text(&self) -> Result<String> {
        let letters = match &self.0 {
            Model::Shape(n) => {
                if n.is_plain() {
                    let mut n = n.clone();
                    (n.bounds.x, n.bounds.y) = (0., 0.);
                    let Box2 { w, h, .. } = n.bounds;
                    let text = n.style_text(1000., 1000.).map(|mut style| {
                        // The writer adds one for draw.io, which others would
                        // take over. That of a new shape counts.
                        let counts = n.source_style.is_empty() || n.source_style.has_spacing();
                        let room = style_value(&style, "spacing").map(str::to_owned);
                        set_style(&mut style, "spacing", None);
                        set_style(&mut style, "spacing", room.filter(|_| counts).as_deref());
                        let style = shape_look(&style);
                        format!("{PASSED}\nshape {w} {h}\n{style}\n")
                    });
                    if let Some(text) = text.ok().filter(|t| Self::from_text(t).is_some()) {
                        return Ok(text);
                    }
                }
                n.letters()
            }
            Model::Line(e) => {
                let mut page = blank(1000., 1000.)?;
                let (a, b) = (Terminal::Point(0., 0.), Terminal::Point(90., 90.));
                let mut plain = page.draft(0, a, b, e.route_kind());
                plain.wear_style(self)?;
                plain.rounded = e.rounded;
                plain.id = 2;
                page.edges.push(plain);
                let style = line_look(&written(&page, "edge")?);
                return Ok(format!("{PASSED}\nline 0 0\n{style}\n"));
            }
        };
        // A picture or an icon gives nothing else.
        let mut n = DiagramNode::fresh(2, NodeKind::TextBox, SPOT, String::new(), 0);
        n.set_letters(&letters)?;
        let style = shape_look(&n.style_text(1000., 1000.)?);
        Ok(format!("{PASSED}\nletters 0 0\n{style}\n"))
    }

    /// Read it again. None when it is no such text.
    pub fn from_text(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != PASSED {
            return None;
        }
        let mut about = lines.next()?.split(' ');
        let what = about.next()?;
        let mut side = || about.next()?.parse::<f32>().ok();
        let (w, h) = (side()?, side()?);
        let style = lines.next().filter(|s| s.len() <= 2 * MAX_STYLE)?;
        let shape = |bounds: Box2| {
            let page = read(&vertex(1, bounds, style)).ok()?;
            let n = page.nodes.into_iter().next()?;
            n.is_plain().then_some(n)
        };
        Some(Self(match what {
            "shape" => {
                let fits = |v: f32| v > 0. && v <= MAX_COORD;
                let bounds = (fits(w) && fits(h)).then(|| Box2::new(0., 0., w, h))?;
                Model::Shape(Box::new(shape(bounds)?))
            }
            "letters" => {
                let mut n = shape(SPOT)?;
                // Nothing with a look of its own, so only the letters count.
                (n.kind, n.group) = (NodeKind::Rectangle, true);
                Model::Shape(Box::new(n))
            }
            "line" => {
                let mut cell = r#"<mxCell id="line" parent="1" edge="1" style=""#.to_owned();
                crate::write::escape_xml_attr(style, &mut cell);
                cell += r#""><mxGeometry relative="1" as="geometry">"#;
                cell += r#"<mxPoint x="0" y="0" as="sourcePoint"/>"#;
                cell += r#"<mxPoint x="90" y="90" as="targetPoint"/>"#;
                cell += "</mxGeometry></mxCell>";
                Model::Line(Box::new(read(&cell).ok()?.edges.pop()?))
            }
            _ => return None,
        }))
    }
}

/// The parts of a shape's style that others take over. The rest can be about
/// the drawing, such as a name that somebody gave it.
fn shape_look(style: &str) -> String {
    use crate::shapes;
    let key = shapes::key(style);
    // Nothing else can become a group.
    let strange = key == "group" || shapes::unknown(style).is_some() && !shapes::titled(style);
    let named = style_value(style, "shape").is_some();
    let mut out = String::new();
    if strange {
        out.push_str("shape=other;");
    }
    for (at, part) in style.split(';').enumerate() {
        let used = match part.split_once('=') {
            Some(("shape", _)) => !strange,
            Some((key, _)) => {
                SHAPE_KEYS.contains(&key)
                    || PAINT.contains(&key)
                    || SIDES.contains(&key)
                    || INKS.contains(&key)
                    || SHARES.contains(&key)
            }
            // What shape it is, or a style that draw.io has a name for.
            None => {
                !part.is_empty()
                    && (at == 0 && !strange && !named || !drawio::shape_style(part).is_empty())
            }
        };
        if used {
            out.push_str(part);
            out.push(';');
        }
    }
    if !strange && shapes::key(&out) != key {
        // Another name has become the first part.
        out.insert_str(0, "rect;");
    }
    in_order(&out)
}

/// The same parts in an order that does not depend on how the style was made.
/// A name can say something else than a value before it, so all up to the last
/// name stays where it is.
fn in_order(style: &str) -> String {
    let parts: Vec<&str> = style.split(';').filter(|part| !part.is_empty()).collect();
    let name = parts.iter().rposition(|part| !part.contains('='));
    let (names, values) = parts.split_at(name.map_or(0, |at| at + 1));
    // The last value of a key counts.
    let values: std::collections::BTreeMap<_, _> = values
        .iter()
        .filter_map(|part| part.split_once('='))
        .collect();
    let names = names.iter().map(|name| format!("{name};"));
    let values = values.iter().map(|(key, value)| format!("{key}={value};"));
    names.chain(values).collect()
}

/// The same for a connector.
fn line_look(style: &str) -> String {
    let used = |part: &&str| {
        part.split_once('=').is_some_and(|(key, _)| {
            LINE_KEYS.contains(&key) || LINE_PAINT.contains(&key) || INKS[1..].contains(&key)
        })
    };
    let parts: Vec<&str> = style.split(';').filter(used).collect();
    in_order(&parts.join(";"))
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

/// What came of giving shapes and connectors a style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Worn {
    pub changed: bool,
    /// How many stay as they were.
    pub skipped: usize,
    /// Why they do.
    pub why: Unworn,
}

/// Why a shape or a connector did not take a style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unworn {
    LongStyle,
    LongLabel,
    /// It is locked.
    Locked,
    /// Something else, or not the same for all.
    #[default]
    Other,
}

impl Unworn {
    fn of(error: &anyhow::Error) -> Self {
        if error.is::<LongStyle>() {
            Self::LongStyle
        } else if error.is::<crate::label::TooLong>() {
            Self::LongLabel
        } else {
            Self::Other
        }
    }
}

/// The style would not be read back from a file.
#[derive(Clone, Copy, Debug)]
struct LongStyle;

impl std::fmt::Display for LongStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("style limit")
    }
}
impl std::error::Error for LongStyle {}

/// Reuse the source factors only while they still describe the actual paint.
/// Direct edits to an RGBA channel can supersede a previously imported factor.
pub(crate) fn matching_opacity(raw: &str, fill: Option<Color>, stroke: Color) -> bool {
    let Some(whole) = style_value(raw, "opacity") else {
        return false;
    };
    let matches = |key, c: Color| {
        drawio::paint_percent(Some(whole), style_value(raw, key))
            .is_some_and(|p| (p / 100. * 255.).round() as u8 == c[3])
    };
    fill.is_none_or(|c| matches("fillOpacity", c)) && matches("strokeOpacity", stroke)
}

/// Say the opacity of each part, and not of the whole as well: draw.io
/// multiplies the two. What the new style leaves out is as in the old one.
pub(crate) fn split_opacity(style: &mut String, from: &str) {
    for key in SHARES {
        if style_value(style, key).is_none() {
            let whole = if key == "textOpacity" {
                None
            } else {
                style_value(from, "opacity")
            };
            let own = drawio::paint_percent(whole, style_value(from, key)).map(|n| n.to_string());
            set_style(style, key, own.as_deref());
        }
    }
    set_style(style, "opacity", None);
}

fn rgb(color: Option<Color>) -> Option<[u8; 3]> {
    color.map(|[r, g, b, _]| [r, g, b])
}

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

    /// Also the font when it has none of its own, to clear one.
    fn all(&self) -> Vec<Retype> {
        let mut all = self.changes();
        if self.font.is_empty() {
            all.push(Retype::Font(String::new()));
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
        let value = value.or_else(|| named.contains_key(key).then(|| drawio::unsaid(key)));
        set_style(to, key, value);
    }
}

impl DiagramNode {
    /// Is it more than a group, a picture or an icon?
    fn is_plain(&self) -> bool {
        !self.group && self.cloud_style.is_none() && self.picture.is_none() && self.art.is_none()
    }

    /// The colors that show, in the order of [`INKS`].
    pub(crate) fn inks(&self) -> [Option<Color>; 3] {
        let stroke = (self.stroke_width > 0.).then_some(self.stroke);
        [self.fill, stroke, Some(self.text_color)]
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
            self.set_type(&change)?;
        }
        if letters.font.is_empty() {
            self.font_family.clear();
            if style_value(self.own_style(), "fontFamily").is_some() {
                let mut style = self.own_style().to_owned();
                set_style(&mut style, "fontFamily", None);
                if self.cloud_style.is_some() {
                    self.cloud_style = Some(style.into());
                } else {
                    self.source_style = style.into();
                }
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
                self.plain_ink = e.plain_ink();
                if self.painted() && e.stroke.width > 0. {
                    self.stroke = e.stroke.color;
                    self.stroke_width = e.stroke.width;
                    let mut style = self.own_style().to_owned();
                    let dash = drawio::dash_style(&e.stroke.dash);
                    copy_keys(&mut style, &dash, ["dashed", "dashPattern", "fixDash"]);
                    if style != self.own_style() {
                        ensure!(style.len() <= MAX_STYLE, LongStyle);
                        self.put_style(style);
                    }
                }
                return Ok(());
            }
        };
        self.set_letters(&n.letters())?;
        self.plain_ink = n.plain_ink();
        // A new shape has more room at its border than its style says.
        let whole = |n: &Self| {
            let mut style = n.own_style().to_owned();
            if n.source_style.is_empty() && n.aligns() && drawio::said(&style, "spacing").is_none()
            {
                set_style(&mut style, "spacing", Some("6"));
            }
            style
        };
        let before = whole(self);
        let mut style = before.clone();
        let theirs = &whole(n);
        let texts = self.kind == NodeKind::TextBox && n.kind == NodeKind::TextBox;
        if self.painted() && n.painted() {
            self.fill = n.fill;
            self.stroke = n.stroke;
            self.stroke_width = n.stroke_width;
            copy_keys(&mut style, theirs, PAINT);
            // The colors have it.
            for key in ["opacity", "fillOpacity", "strokeOpacity"] {
                set_style(&mut style, key, None);
            }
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
        if style != before {
            ensure!(style.len() <= MAX_STYLE, LongStyle);
            self.source_style = style.into();
        }
        Ok(())
    }

    fn set_source(&mut self, style: String) -> Result<()> {
        if style != self.own_style() {
            ensure!(style.len() <= MAX_STYLE, LongStyle);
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
        if !self.source_style.is_empty() && style_value(&self.source_style, "spacing") != Some("6")
        {
            // This one had the room of draw.io, or a room of its own.
            plain.source_style = self.kind.drawio_style().to_owned().into();
        }
        // The name of an icon or a picture is no title.
        plain.headline = self.painted() || self.kind == NodeKind::TextBox;
        for change in plain.letters().all() {
            self.clear_inside(&change)?;
        }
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

    fn set_letters(&mut self, letters: &Letters) {
        for change in letters.changes() {
            self.set_type(&change);
        }
        if letters.font.is_empty() {
            self.set_font("");
        }
    }

    /// Take over the look, not the route, the texts or their direction.
    fn wear_style(&mut self, from: &CellStyle) -> Result<()> {
        let e = match &from.0 {
            Model::Line(e) => e,
            Model::Shape(n) => {
                self.set_letters(&n.letters());
                self.plain_ink = n.plain_ink();
                if n.painted() && n.stroke_width > 0. {
                    self.stroke.color = n.stroke;
                    self.stroke.width = n.stroke_width;
                    self.stroke.dash = drawio::dash_of(n.own_style(), n.stroke_width);
                }
                return Ok(());
            }
        };
        self.set_letters(&e.letters());
        // A label in the colour of its line goes on doing so.
        self.label_color = e.label_color;
        self.label_color_explicit = e.label_color_explicit;
        self.plain_ink = e.plain_ink();
        let (to, from) = (&mut self.stroke, &e.stroke);
        to.color = from.color;
        to.width = from.width;
        to.dash = from.dash.clone();
        (to.start_arrow, to.end_arrow) = (from.start_arrow, from.end_arrow);
        (to.start_kind, to.end_kind) = (from.start_kind, from.end_kind);
        (to.start_fill, to.end_fill) = (from.start_fill, from.end_fill);
        (to.start_size, to.end_size) = (from.start_size, from.end_size);
        to.jump = from.jump;
        to.line_shape = from.line_shape;
        to.line_width = from.line_width;
        to.fixed_dash = from.fixed_dash;
        to.start_space = from.start_space;
        to.end_space = from.end_space;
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
        ensure!(extra.len() <= MAX_STYLE, LongStyle);
        self.extra = (!extra.trim_matches(';').is_empty()).then(|| extra.into());
        Ok(())
    }
}

impl DiagramPage {
    /// Canvas, fill, stroke and independent label percentages for the inspector.
    pub fn paint_opacities(&self, cell: Cell) -> [f32; 4] {
        let (raw, fill, stroke, label) = match cell {
            Cell::Shape(id) => {
                let Some(n) = self.nodes.iter().find(|n| n.id == id) else {
                    return [100.; 4];
                };
                (
                    n.source_style.has_opacity().then_some(&*n.source_style),
                    n.fill,
                    n.stroke,
                    n.text_color,
                )
            }
            Cell::Line(id) => {
                let Some(e) = self.edges.iter().find(|e| e.id == id) else {
                    return [100.; 4];
                };
                (
                    e.extra.as_deref(),
                    None,
                    e.stroke.color,
                    e.label_color.unwrap_or([255; 4]),
                )
            }
        };
        let percent = |c: Color| (f32::from(c[3]) / 2.55).round();
        if let Some(raw) = raw.filter(|raw| matching_opacity(raw, fill, stroke)) {
            let part = |key| drawio::paint_percent(None, style_value(raw, key)).unwrap_or(100.);
            [
                part("opacity"),
                part("fillOpacity"),
                part("strokeOpacity"),
                percent(label),
            ]
        } else {
            [
                100.,
                fill.map_or(100., percent),
                percent(stroke),
                percent(label),
            ]
        }
    }

    /// Inspect a paint key without serializing the page on every pointer move.
    pub fn effect(&self, cell: Cell, key: &str) -> Option<&str> {
        let raw: &str = match cell {
            Cell::Shape(id) => {
                let n = self.nodes.iter().find(|n| n.id == id)?;
                if key == "rounded" && n.kind == NodeKind::RoundedRect {
                    return Some("1");
                }
                &n.source_style
            }
            Cell::Line(id) => self.edges.iter().find(|e| e.id == id)?.extra.as_deref()?,
        };
        drawio::said(raw, key)
    }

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
                if n.source_style.is_empty() && self.origin.contains_node(id) {
                    // It has the room of draw.io, not that of a new shape.
                    n.source_style = n.kind.drawio_style().to_owned().into();
                }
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

    /// The color that `inherit` stands for in a shape or a connector with this
    /// holder. None for no color at all.
    fn passed_on(&self, key: &str, holder: Option<u64>) -> Option<Color> {
        let Some(n) = holder.and_then(|id| self.nodes.iter().find(|n| n.id == id)) else {
            return Some(drawio::unsaid_color(key));
        };
        if n.group {
            // It has no colors to pass on.
            return Some(drawio::unsaid_color(key));
        }
        match key {
            "fillColor" => n.fill,
            "strokeColor" => (n.stroke_width > 0.).then_some(n.stroke),
            _ => Some(n.text_color),
        }
    }

    /// Does this holder name no colour for letters? They are black or white then,
    /// by the page, which is not the same as the black that `passed_on` tells.
    fn passes_plain_ink(&self, holder: Option<u64>) -> bool {
        let holder = holder.and_then(|id| self.nodes.iter().find(|n| n.id == id));
        holder.is_none_or(|n| n.group || n.plain_ink())
    }

    /// Is this color still the one it was told to inherit? In a group it is
    /// written itself: a file can say `none` for the group. `plain` is for
    /// letters without a colour of their own.
    pub(crate) fn inherits(
        &self,
        style: &str,
        key: &str,
        holder: Option<u64>,
        own: Option<Color>,
        plain: bool,
    ) -> bool {
        style.contains("=inherit")
            && style_value(style, key) == Some("inherit")
            && !holder.is_some_and(|id| self.nodes.iter().any(|n| n.id == id && n.group))
            && rgb(self.passed_on(key, holder)) == rgb(own)
            && (key != "fontColor" || plain == self.passes_plain_ink(holder))
    }

    /// The same style with the colors themselves where it says `inherit`.
    fn with_colors(&self, style: &str, holder: Option<u64>) -> String {
        let mut out = style.to_owned();
        for key in INKS {
            if style_value(style, key) == Some("inherit") {
                let color = match rgb(self.passed_on(key, holder)) {
                    _ if key == "fontColor" && self.passes_plain_ink(holder) => "default".into(),
                    Some([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
                    None => "none".into(),
                };
                set_style(&mut out, key, Some(&color));
            }
        }
        out
    }

    /// The style as draw.io's text, without what is not part of the look. None
    /// for a group, and for a picture or an icon: theirs is the picture itself.
    pub fn style_text(&self, cell: Cell) -> Option<String> {
        match cell {
            Cell::Shape(id) => {
                let n = self.nodes.iter().find(|n| n.id == id)?;
                let mut text = n.style_text(self.width, self.height).ok()?;
                if n.source_style.is_empty() && self.origin.contains_node(id) {
                    // The usual look of a plain shape breaks lines, but the file
                    // does not say so for this one.
                    set_style(&mut text, "whiteSpace", None);
                }
                for (key, own) in INKS.into_iter().zip(n.inks()) {
                    if self.inherits(&n.source_style, key, n.group_id, own, n.plain_ink()) {
                        set_style(&mut text, key, Some("inherit"));
                    }
                }
                Some(text)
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
        if n.source_style.contains("=inherit") {
            // Without its holder these would be other colors.
            let mut style = n.source_style.to_string();
            for key in INKS {
                set_style(&mut style, key, None);
            }
            n.source_style = style.into();
        }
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
    let xml = crate::write::canonical_page(page, 0, Purpose::Shown)?;
    let doc = roxmltree::Document::parse(&xml)?;
    let mut cells = doc.descendants();
    let cell = cells.find(|n| n.attribute(role) == Some("1"));
    let style = cell.and_then(|n| n.attribute("style")).context("cell")?;
    // Equal fill and stroke values can still be independent slider settings.
    Ok(tidy(style))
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
                matches!(value, "none" | "default" | "inherit")
                    || crate::formats::color(value).is_some()
            }
            "fontSize" => within(1., 256.),
            "strokeWidth" => within(0., 64.),
            "opacity" | "fillOpacity" | "strokeOpacity" | "textOpacity" => within(0., 100.),
            "rotation" | "arcSize" | "spacing" | "spacingTop" | "spacingBottom" | "spacingLeft"
            | "spacingRight" => number().is_some_and(|v| v.abs() <= MAX_COORD),
            "startSize" | "endSize" | "jumpSize" => number().is_some_and(|v| v >= 0.),
            "exitX" | "exitY" | "entryX" | "entryY" | "exitDx" | "exitDy" | "entryDx"
            | "entryDy" => number().is_some_and(|v| v.abs() <= 1000.),
            "points" => super::connect::custom_ports(value).is_some(),
            "exitPerimeter" | "entryPerimeter" => matches!(value, "0" | "1"),
            "math" => matches!(value, "0" | "1" | "true" | "false"),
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
    let (mut pages, _) = drawio::editable(xml.as_bytes(), &crate::formats::USUAL)?;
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
    fn read_style(&mut self, sheet: &DiagramPage, before: &str, text: &str) -> Result<()> {
        let one = |style: &str| -> Result<DiagramNode> {
            let style = sheet.with_colors(style, self.group_id);
            let page = read(&vertex(1, self.bounds, &style))?;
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
        if new.rotation_deg != old.rotation_deg {
            // A table would turn without its rows.
            if sheet.in_table(self) {
                let part = text.split(';').find(|p| p.starts_with("rotation="));
                bail!(BadStyle(part.unwrap_or("rotation=0").into()));
            }
            self.rotation_deg = new.rotation_deg.rem_euclid(360.);
        }
        // Canonical style text supplies a spacing default for the writer. A
        // paint-only edit must not turn it into explicit padding on the label.
        let implicit_spacing = !self.source_style.has_spacing()
            && style_value(before, "spacing") == style_value(text, "spacing");
        take!(self, old, new: kind, source_style, fill, stroke, stroke_width, font_size,
            font_family, text_color, plain_ink, radius, headline, rtl);
        let own = if self.source_style.is_empty() {
            sheet.unsaid_style(self).to_owned()
        } else {
            self.source_style.to_string()
        };
        let mut style = own.clone();
        if implicit_spacing {
            set_style(&mut style, "spacing", None);
        }
        for key in INKS {
            // The writer says it for as long as the color is still that one.
            let asked = style_value(text, key).filter(|v| *v == "inherit");
            if asked.is_some() || style_value(&style, key) == Some("inherit") {
                set_style(&mut style, key, asked);
            }
        }
        if style != own {
            self.set_source(style)?;
        }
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
            jetty, curved, rounded, label_color, label_color_explicit, plain_ink, font_size,
            font_family, font_style, sleek, hang, rtl, along_curve, extra, from_fixing, to_fixing);
        let mut extra = self.extra.as_deref().unwrap_or_default().to_owned();
        for key in &INKS[1..] {
            let asked = style_value(text, key).filter(|v| *v == "inherit");
            set_style(&mut extra, key, asked);
        }
        self.extra = (!extra.trim_matches(';').is_empty()).then(|| extra.into());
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
    /// Give shapes and connectors a style, all in one step to undo. Formatting
    /// inside their labels stays.
    pub fn paste_style(&mut self, page: usize, cells: &[Cell], style: &CellStyle) -> Result<Worn> {
        self.change_looks(
            page,
            cells,
            |n| n.wear(style, true),
            |e| e.wear_style(style),
        )
    }

    /// Make shapes and connectors look as new ones do in Rosoom, also inside
    /// their labels.
    pub fn clear_style(&mut self, page: usize, cells: &[Cell]) -> Result<Worn> {
        let blank = blank(100., 100.)?;
        self.change_looks(page, cells, DiagramNode::clear_look, |e| {
            let (a, b) = (Terminal::Point(0., 0.), Terminal::Point(9., 9.));
            let mut plain = blank.draft(0, a, b, e.route_kind());
            // Rounded corners are part of the route a file asks for.
            plain.rounded = e.rounded;
            for change in plain.letters().all() {
                e.clear_inside(&change)?;
            }
            e.wear_style(&CellStyle(Model::Line(Box::new(plain))))
        })
    }

    fn change_looks(
        &mut self,
        page: usize,
        cells: &[Cell],
        shape: impl Fn(&mut DiagramNode) -> Result<()>,
        line: impl Fn(&mut DiagramEdge) -> Result<()>,
    ) -> Result<Worn> {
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
        // One that cannot take the style does not keep it from the others.
        let mut failed = Vec::new();
        let mut nodes = Vec::new();
        for (at, n) in sheet.nodes.iter().enumerate() {
            if n.group || !shapes.contains(&n.id) || !open(n.layer) {
                continue;
            }
            if n.locked {
                failed.push(Unworn::Locked);
                continue;
            }
            let mut new = n.clone();
            if let Err(error) = sheet.restyle(&mut new, &shape) {
                failed.push(Unworn::of(&error));
            } else if new != *n {
                nodes.push((at, new));
            }
        }
        let mut edges = Vec::new();
        for (at, e) in sheet.edges.iter().enumerate() {
            if !lines.contains(&e.id) || !open(e.layer) {
                continue;
            }
            if e.locked {
                failed.push(Unworn::Locked);
                continue;
            }
            let mut new = e.clone();
            if let Err(error) = line(&mut new) {
                failed.push(Unworn::of(&error));
            } else if new != *e {
                edges.push((at, new));
            }
        }
        let changed = !nodes.is_empty() || !edges.is_empty();
        if changed {
            self.checkpoint();
        }
        for (at, node) in nodes {
            self.pages[page].nodes[at] = node;
        }
        for (at, edge) in edges {
            self.pages[page].edges[at] = edge;
        }
        let why = failed.first().copied().unwrap_or_default();
        Ok(Worn {
            changed,
            skipped: failed.len(),
            why: if failed.iter().all(|w| *w == why) {
                why
            } else {
                Unworn::Other
            },
        })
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
        let mut text = tidy(text);
        ensure!(text.len() <= MAX_STYLE, "style limit");
        if text == before {
            return Ok(false);
        }
        check(&text, &before)?;
        if style_value(&before, "fontFamily") != style_value(&text, "fontFamily") {
            set_style(&mut text, "fontSource", None);
        }
        match cell {
            Cell::Shape(id) => {
                let at = sheet.nodes.iter().position(|n| n.id == id);
                let at = at.context("node not found")?;
                let mut node = sheet.nodes[at].clone();
                ensure!(
                    !node.locked && sheet.layers[node.layer].editable(),
                    "node not found"
                );
                node.read_style(sheet, &before, &text)?;
                let old = &sheet.nodes[at];
                if node == *old {
                    return Ok(false);
                }
                // Its connectors may meet it elsewhere.
                let turned = node.rotation_deg != old.rotation_deg
                    || node.kind != old.kind
                    || node.source_style.border() != old.source_style.border()
                    || node.source_style.pose() != old.source_style.pose();
                self.checkpoint();
                self.pages[page].nodes[at] = node;
                if turned {
                    self.pages[page].settle(&[id]);
                }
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

// Only the outline and its parameters travel from a library tile. In particular
// keep the cell's own points, label placement, paint, rotation and data.
fn outline_parameter(key: &str) -> bool {
    matches!(
        key,
        "shape"
            | "perimeter"
            | "rounded"
            | "arcSize"
            | "absoluteArcSize"
            | "size"
            | "fixedSize"
            | "double"
            | "margin"
            | "boundedLbl"
            | "left"
            | "right"
            | "top"
            | "bottom"
            | "darkOpacity"
            | "darkOpacity2"
            | "dx"
            | "dy"
            | "dx1"
            | "dx2"
            | "notch"
            | "feather"
            | "arrowWidth"
            | "jettyWidth"
            | "jettyHeight"
            | "umlStateSymbol"
            | "rosoomUml"
            | "rosoomChen"
            | "rosoomArchitecture"
            | "rosoomBpmn"
            | "rectStyle"
            | "outline"
            | "symbol"
            | "gwType"
            | "taskMarker"
            | "bpmnShapeType"
            | "bpmnTransferType"
            | "isCollection"
            | "isAdHoc"
            | "isLoopStandard"
            | "isLoopMultiParallel"
            | "isLoopMultiSeq"
            | "isLoopComp"
            | "isLoopSub"
            | "rosoomArchimate"
            | "rosoomEng"
            | "rosoomDimAuto"
            | "appType"
            | "archiType"
            | "techType"
            | "junctionType"
            | "portType"
            | "flowDir"
            | "flowType"
            | "wallThickness"
            | "xSize"
            | "operation"
            | "negating"
            | "elSignalType"
            | "valveType"
            | "actuator"
            | "mounting"
    )
}

impl DiagramSession {
    /// Change selected outlines in place. Stage every edit before taking the
    /// snapshot so a style limit cannot leave a partially converted selection.
    pub fn change_shape(&mut self, page: usize, ids: &[u64], key: &str) -> Result<usize> {
        use crate::panel::{Row, replacement};
        let entry = crate::shapes::LIBRARY
            .iter()
            .find(|e| e.key == key && replacement(e))
            .context("not a replacement shape")?;
        let raw = Row::Shape(entry).style().context("missing shape style")?;
        let mut outline = String::new();
        for part in raw.split(';').filter(|p| !p.is_empty()) {
            if part
                .split_once('=')
                .is_none_or(|(k, _)| outline_parameter(k))
            {
                outline.push_str(part);
                outline.push(';');
            }
        }
        let template = read(&vertex(1, SPOT, &outline))?
            .nodes
            .into_iter()
            .next()
            .context("missing outline")?;
        let sheet = self.pages.get(page).context("missing page")?;
        let selected: HashSet<_> = ids.iter().copied().collect();
        let parents: HashSet<_> = sheet.nodes.iter().filter_map(|n| n.group_id).collect();
        let mut edits = Vec::new();
        for (at, n) in sheet.nodes.iter().enumerate() {
            if !selected.contains(&n.id)
                || !n.is_plain()
                || n.locked
                || !sheet.layers[n.layer].editable()
                || parents.contains(&n.id)
                || n.source_style.titled()
                || sheet.in_table(n)
                || n.frame == Some(true)
                || n.source_style.lifeline_head().is_some()
                || crate::network::rack(crate::shapes::key(n.own_style()))
            {
                continue;
            }
            let mut style = outline.clone();
            let own: &str = if n.source_style.is_empty() {
                sheet.unsaid_style(n)
            } else {
                &n.source_style
            };
            for part in own.split(';').filter(|p| !p.is_empty()) {
                // Bare text and shape=text both describe the old outline. A
                // label-sized text box must also stop resizing to its contents.
                let keep = match part.split_once('=') {
                    None => drawio::only_look(part),
                    Some(("autosize" | "autoSize", "1" | "true"))
                        if n.kind == NodeKind::TextBox =>
                    {
                        false
                    }
                    Some((key, _)) => !outline_parameter(key),
                };
                if keep {
                    style.push_str(part);
                    style.push(';');
                }
            }
            let mut node = n.clone();
            node.set_source(style)?;
            node.kind = template.kind;
            node.radius = template.radius;
            if node != *n {
                edits.push((at, node));
            }
        }
        if edits.is_empty() {
            return Ok(0);
        }
        ensure!(
            approx_pages_bytes(&self.pages) <= MAX_HISTORY_BYTES,
            "shape change exceeds undo budget"
        );
        self.checkpoint();
        let sheet = &mut self.pages[page];
        let mut changed = Vec::with_capacity(edits.len());
        for (at, node) in edits {
            changed.push(node.id);
            sheet.nodes[at] = node;
        }
        sheet.settle(&changed);
        Ok(changed.len())
    }
}
