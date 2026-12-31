// SPDX-License-Identifier: MPL-2.0
//! OpenDocument drawings (ISO/IEC 26300, version 1.3): the package (`.odg`),
//! its template (`.otg`) and the flat file (`.fodg`).
//!
//! Everything is written as plain OpenDocument, for any program that reads it.
//! OpenDocument has no words for some of what a diagram holds, such as tags or
//! the way a line finds its bends, so Rosoom's own copy goes along in a part
//! of its own. A check says whether the drawing is still the one the copy was
//! made with. Once another program has changed it, the copy no longer counts.
use super::{escape_xml_attr, escape_xml_text, write_drawio};
use crate::edit::{
    DiagramEdge, DiagramNode, DiagramPage, DiagramSession, NodeKind, Port, label_rtl,
    resolve_page_connectors, rotate_point, style_value,
};
use crate::embedded::Content;
use crate::shapes::outline;
use crate::{Arrow, Box2, Color};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt::Write as _,
    io::{Cursor, Write as _},
};

const DRAWING: &str = "application/vnd.oasis.opendocument.graphics";
const TEMPLATE: &str = "application/vnd.oasis.opendocument.graphics-template";
/// The parts of a package that only Rosoom knows.
pub(crate) const COPY: &str = "Rosoom/diagram.drawio";
pub(crate) const CHECK: &str = "Rosoom/check";
/// The element of a flat file that only Rosoom knows.
pub(crate) const OWN: &str = "urn:rosoom:odf:1";
/// How many containers of a drawing are written as groups in groups. Readers
/// have a limit, and nobody looks deeper.
const DEEPEST: usize = 24;
/// Geometry is written in the grid that OpenDocument programs use themselves,
/// so that their own points on a shape fall on the same places.
const GRID: f32 = 21600.;

const SPACES: &str = concat!(
    r#" xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0""#,
    r#" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0""#,
    r#" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0""#,
    r#" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0""#,
    r#" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0""#,
    r#" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0""#,
    r#" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0""#,
    r#" xmlns:xlink="http://www.w3.org/1999/xlink""#,
    r#" xmlns:rosoom="urn:rosoom:odf:1""#,
    r#" office:version="1.3""#,
);
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

/// What tells whether a drawing is still as Rosoom wrote it.
pub(crate) fn check(parts: &[&[u8]]) -> String {
    let mut sum = crc32fast::Hasher::new();
    let mut length = 0;
    for part in parts {
        sum.update(part);
        length += part.len();
    }
    format!("{:08x}-{length}", sum.finalize())
}

/// An OpenDocument drawing (`.odg`).
pub fn write_odg(session: &DiagramSession) -> Result<Vec<u8>> {
    package(session, DRAWING)
}

/// An OpenDocument drawing template (`.otg`).
pub fn write_otg(session: &DiagramSession) -> Result<Vec<u8>> {
    package(session, TEMPLATE)
}

fn package(session: &DiagramSession, kind: &str) -> Result<Vec<u8>> {
    let drawio = write_drawio(session)?;
    let drawing = Drawing::of(session, false)?;
    let (common, own) = (drawing.common(), drawing.own_styles());
    let styles = format!(
        "{HEAD}<office:document-styles{SPACES}><office:styles>{common}</office:styles><office:automatic-styles>{}</office:automatic-styles><office:master-styles>{}</office:master-styles></office:document-styles>",
        drawing.layouts, drawing.masters
    );
    let content = format!(
        "{HEAD}<office:document-content{SPACES}><office:automatic-styles>{own}</office:automatic-styles><office:body><office:drawing>{}</office:drawing></office:body></office:document-content>",
        drawing.body
    );
    let meta = format!(
        "{HEAD}<office:document-meta{SPACES}>{}</office:document-meta>",
        meta()
    );
    let check = check(&[content.as_bytes(), styles.as_bytes()]);

    let mut manifest = format!(
        "{HEAD}<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\"><manifest:file-entry manifest:full-path=\"/\" manifest:version=\"1.3\" manifest:media-type=\"{kind}\"/>"
    );
    let mut entry = |name: &str, kind: &str| {
        write!(
            manifest,
            "<manifest:file-entry manifest:full-path=\"{name}\" manifest:media-type=\"{kind}\"/>"
        )
    };
    for name in ["content.xml", "styles.xml", "meta.xml"] {
        entry(name, "text/xml")?;
    }
    for picture in &drawing.pictures {
        entry(&picture.name, picture.mime)?;
    }
    entry(COPY, "application/vnd.jgraph.mxfile")?;
    entry(CHECK, "text/plain")?;
    manifest.push_str("</manifest:manifest>");

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    // The type is first and not compressed: that is how a file is recognized.
    part(&mut zip, "mimetype", kind.as_bytes(), false)?;
    part(&mut zip, "META-INF/manifest.xml", manifest.as_bytes(), true)?;
    part(&mut zip, "meta.xml", meta.as_bytes(), true)?;
    part(&mut zip, "styles.xml", styles.as_bytes(), true)?;
    part(&mut zip, "content.xml", content.as_bytes(), true)?;
    for picture in &drawing.pictures {
        part(&mut zip, &picture.name, &picture.bytes, false)?;
    }
    part(&mut zip, COPY, drawio.as_bytes(), true)?;
    part(&mut zip, CHECK, check.as_bytes(), true)?;
    let bytes = zip.finish()?.into_inner();
    ensure!(
        bytes.len() <= crate::MAX_DOCUMENT_BYTES,
        crate::FILE_TOO_LARGE
    );
    Ok(bytes)
}

fn part(
    zip: &mut zip::ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    data: &[u8],
    compress: bool,
) -> Result<()> {
    let method = if compress {
        zip::CompressionMethod::Deflated
    } else {
        zip::CompressionMethod::Stored
    };
    // Without a clock, the same diagram gives the same file.
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(method)
        .last_modified_time(zip::DateTime::default());
    zip.start_file(name, options)?;
    zip.write_all(data)?;
    Ok(())
}

/// A flat OpenDocument drawing (`.fodg`): one XML file with the pictures in it.
pub fn write_fodg(session: &DiagramSession) -> Result<String> {
    let drawio = write_drawio(session)?;
    let drawing = Drawing::of(session, true)?;
    let mut out = format!(
        "{HEAD}<office:document{SPACES} office:mimetype=\"{DRAWING}\">{}<office:styles>{}</office:styles><office:automatic-styles>{}{}</office:automatic-styles><office:master-styles>{}</office:master-styles><office:body><office:drawing>{}</office:drawing></office:body>",
        meta(),
        drawing.common(),
        drawing.layouts,
        drawing.own_styles(),
        drawing.masters,
        drawing.body
    );
    const END: &str = "</office:document>\n";
    let check = check(&[out.as_bytes(), END.as_bytes()]);
    write!(out, "<rosoom:diagram rosoom:check=\"{check}\">")?;
    for (i, line) in drawio.split('\r').enumerate() {
        if i > 0 {
            // Reading XML would turn it into another line end.
            out.push_str("&#13;");
        }
        escape_xml_text(line, &mut out);
    }
    out.push_str("</rosoom:diagram>");
    out.push_str(END);
    ensure!(
        out.len() <= crate::MAX_DOCUMENT_BYTES,
        crate::FILE_TOO_LARGE
    );
    Ok(out)
}

fn meta() -> String {
    format!(
        "<office:meta><meta:generator>Rosoom/{}</meta:generator></office:meta>",
        env!("CARGO_PKG_VERSION")
    )
}

struct Picture {
    name: String,
    mime: &'static str,
    bytes: Vec<u8>,
}

/// Styles of one family, each written once however many shapes use it.
#[derive(Default)]
struct Sheet {
    names: HashMap<String, String>,
    counts: HashMap<&'static str, usize>,
    xml: String,
}
impl Sheet {
    fn name(&mut self, prefix: &'static str, family: &str, body: String) -> String {
        let key = format!("{family} {body}");
        if let Some(name) = self.names.get(&key) {
            return name.clone();
        }
        let count = self.counts.entry(prefix).or_default();
        *count += 1;
        let name = format!("{prefix}{count}");
        self.xml.push_str(&format!(
            "<style:style style:name=\"{name}\" style:family=\"{family}\">{body}</style:style>"
        ));
        self.names.insert(key, name.clone());
        name
    }
}

struct Drawing {
    flat: bool,
    sheet: Sheet,
    /// Dashes, gradients and arrowheads by their name.
    tables: BTreeMap<String, String>,
    layouts: String,
    masters: String,
    body: String,
    pictures: Vec<Picture>,
    seen: HashMap<(u32, usize), usize>,
}

fn attr(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape_xml_attr(value, out);
    out.push('"');
}

/// A number without needless digits.
pub(super) fn number(v: f64) -> String {
    let text = format!("{v:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if matches!(text, "" | "-0" | "-") {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// Page pixels as points: 96 of them are an inch.
fn pt(v: f32) -> String {
    format!("{}pt", number(f64::from(v) * 0.75))
}

fn rgb(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn percent(alpha: u8) -> String {
    format!("{}%", (f32::from(alpha) / 2.55).round())
}

/// A name that a style or an attribute can have in XML.
fn plain_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 80
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The style of a shape as a file has it, also for one that Rosoom made.
pub(super) fn key_of(node: &DiagramNode) -> &str {
    if !node.source_style.is_empty() {
        return crate::shapes::key(&node.source_style);
    }
    match node.kind {
        NodeKind::Ellipse => "ellipse",
        NodeKind::Diamond => "rhombus",
        NodeKind::Cylinder => "cylinder3",
        NodeKind::Parallelogram => "parallelogram",
        NodeKind::TextBox => "text",
        NodeKind::Rectangle | NodeKind::RoundedRect => "rectangle",
    }
}

/// What OpenDocument calls a shape. One that it has no name for gets one of
/// Rosoom's, and other programs draw its outline.
fn shape_type(key: &str, style: &str) -> String {
    if key == outline::KEY {
        // Its outline says it all, for every program.
        return "non-primitive".to_owned();
    }
    let way = style_value(style, "direction").unwrap_or("east");
    let flipped = |k| style_value(style, k) == Some("1");
    let (over, down) = (flipped("flipH"), flipped("flipV"));
    let known = match (key, way, over, down) {
        ("triangle", "north", false, false) => "isosceles-triangle",
        ("triangle", "south", false, false) => "flowchart-merge",
        ("singleArrow", "east", true, false) => "left-arrow",
        (_, "east", false, false) => match key {
            "rhombus" => "diamond",
            "parallelogram" => "parallelogram",
            "trapezoid" => "trapezoid",
            "hexagon" => "hexagon",
            "mxgraph.basic.octagon2" => "octagon",
            "mxgraph.basic.pentagon" => "pentagon",
            "cylinder3" => "can",
            "cloud" => "cloud",
            "callout" => "rectangular-callout",
            "singleArrow" => "right-arrow",
            "doubleArrow" => "left-right-arrow",
            "step" => "chevron",
            "star" => "star5",
            "cross" => "cross",
            "cube" => "cube",
            "document" => "flowchart-document",
            "process" => "flowchart-predefined-process",
            "internalStorage" => "flowchart-internal-storage",
            "manualInput" => "flowchart-manual-input",
            "card" => "flowchart-card",
            "tape" => "flowchart-punched-tape",
            "offPageConnector" => "flowchart-off-page-connector",
            "orEllipse" => "flowchart-or",
            "sumEllipse" => "flowchart-summing-junction",
            "dataStorage" => "flowchart-stored-data",
            "delay" => "flowchart-delay",
            "display" => "flowchart-display",
            _ => "",
        },
        _ => "",
    };
    if !known.is_empty() {
        known.to_owned()
    } else if plain_key(key) {
        format!("rosoom-{key}")
    } else {
        "non-primitive".to_owned()
    }
}

/// The box of a shape that leans before it does: as high, and not as wide.
fn unleant(b: Box2, lean: f32) -> Box2 {
    let side = b.w * lean.abs();
    Box2::new(b.x + side / 2., b.y, b.w - side, b.h)
}

/// The drawn outline of a shape in the grid, and where its text goes. For one
/// that leans, that is the outline before the skew.
fn geometry(node: &DiagramNode, lean: f32) -> (String, String) {
    use usvg::tiny_skia_path::{PathSegment, Point};
    let all = node.bounds;
    let b = unleant(all, lean);
    let place = |p: Point| {
        let at = |v: f32, from: f32, size: f32| ((v - from) / size.max(0.01) * GRID).round() as i32;
        let aside = ((p.y - all.y) / all.h.max(0.01) - 0.5) * lean * all.w;
        format!(" {} {}", at(p.x - aside, b.x, b.w), at(p.y, b.y, b.h))
    };
    let mut path = String::new();
    let mut area = "0 0 21600 21600".to_owned();
    if let Ok(outline) = node.outline() {
        for layer in &outline.layers {
            let mut last = Point::from_xy(b.x, b.y);
            for segment in layer.path.segments() {
                match segment {
                    PathSegment::MoveTo(p) => {
                        path.push_str(" M");
                        path.push_str(&place(p));
                        last = p;
                    }
                    PathSegment::LineTo(p) => {
                        path.push_str(" L");
                        path.push_str(&place(p));
                        last = p;
                    }
                    PathSegment::QuadTo(c, p) => {
                        let part = |a: Point, b: Point| {
                            Point::from_xy(a.x + (b.x - a.x) * 2. / 3., a.y + (b.y - a.y) * 2. / 3.)
                        };
                        path.push_str(" C");
                        for p in [part(last, c), part(p, c), p] {
                            path.push_str(&place(p));
                        }
                        last = p;
                    }
                    PathSegment::CubicTo(c1, c2, p) => {
                        path.push_str(" C");
                        for p in [c1, c2, p] {
                            path.push_str(&place(p));
                        }
                        last = p;
                    }
                    PathSegment::Close => path.push_str(" Z"),
                }
            }
            if layer.fill.is_none() {
                path.push_str(" F");
            }
            if layer.stroke.is_none() {
                path.push_str(" S");
            }
            path.push_str(" N");
        }
        let t = outline.text_rect;
        if t.w > 1. && t.h > 1. && lean == 0. {
            let (from, to) = (
                place(Point::from_xy(t.x, t.y)),
                place(Point::from_xy(t.x + t.w, t.y + t.h)),
            );
            area = format!("{}{to}", from.trim_start());
        }
    }
    if path.is_empty() {
        path.push_str("M 0 0 L 21600 0 21600 21600 0 21600 Z N");
    }
    (path.trim_start().to_owned(), area)
}

/// The largest box with these proportions in the middle of another.
fn fitted(b: Box2, w: f32, h: f32) -> Box2 {
    let scale = (b.w / w.max(0.01)).min(b.h / h.max(0.01));
    let (x, y) = b.center();
    let (w, h) = (w * scale, h * scale);
    Box2::new(x - w / 2., y - h / 2., w, h)
}

/// An arrowhead by the name that draw.io has for it.
fn arrow_name(kind: Arrow) -> &'static str {
    match kind {
        Arrow::Open => "open",
        Arrow::OpenThin => "openThin",
        Arrow::Diamond => "diamond",
        Arrow::DiamondThin => "diamondThin",
        Arrow::Oval => "oval",
        Arrow::Circle => "circle",
        Arrow::Stealth | Arrow::Classic => "classic",
        Arrow::ClassicThin => "classicThin",
        Arrow::Triangle | Arrow::Block => "block",
        Arrow::BlockThin => "blockThin",
        Arrow::Async => "async",
        Arrow::OpenAsync => "openAsync",
        Arrow::DoubleBlock => "doubleBlock",
        Arrow::ErOne => "ERone",
        Arrow::ErMandOne => "ERmandOne",
        Arrow::ErMany => "ERmany",
        Arrow::ErOneToMany => "ERoneToMany",
        Arrow::ErZeroToOne => "ERzeroToOne",
        Arrow::ErZeroToMany => "ERzeroToMany",
        Arrow::Cross => "cross",
        Arrow::Dash => "dash",
        Arrow::CirclePlus => "circlePlus",
        Arrow::HalfCircle => "halfCircle",
        Arrow::Box => "box",
        Arrow::BaseDash => "baseDash",
    }
}

/// An arrowhead as OpenDocument draws one: a filled outline, tip at the top.
fn arrow_outline(name: &str, hollow: bool) -> (&'static str, &'static str) {
    match name {
        "open" | "openThin" | "async" | "openAsync" => {
            ("0 0 20 28", "M10 0l-10 26 3 2 7-19 7 19 3-2z")
        }
        "classic" | "classicThin" => ("0 0 20 30", "M10 0l-10 30 10-8 10 8z"),
        "diamond" | "diamondThin" if hollow => {
            ("0 0 20 30", "M10 0l-10 15 10 15 10-15zm0 5l7 10-7 10-7-10z")
        }
        "diamond" | "diamondThin" => ("0 0 20 30", "M10 0l-10 15 10 15 10-15z"),
        "oval" | "circle" | "circlePlus" | "halfCircle" | "ERzeroToOne" | "ERzeroToMany"
            if hollow =>
        {
            (
                "0 0 20 20",
                "M10 0c-6 0-10 4-10 10 0 6 4 10 10 10 6 0 10-4 10-10 0-6-4-10-10-10zm0 3c4 0 7 3 7 7 0 4-3 7-7 7-4 0-7-3-7-7 0-4 3-7 7-7z",
            )
        }
        "oval" | "circle" | "circlePlus" | "halfCircle" | "ERzeroToOne" | "ERzeroToMany" => (
            "0 0 20 20",
            "M10 0c-6 0-10 4-10 10 0 6 4 10 10 10 6 0 10-4 10-10 0-6-4-10-10-10z",
        ),
        "box" => ("0 0 20 20", "M0 0h20v20h-20z"),
        "cross" => (
            "0 0 20 20",
            "M0 2l2-2 8 8 8-8 2 2-8 8 8 8-2 2-8-8-8 8-2-2 8-8z",
        ),
        "dash" | "baseDash" | "ERone" | "ERmandOne" => ("0 0 20 10", "M0 4h20v2h-20z"),
        "ERmany" | "ERoneToMany" => ("0 0 20 30", "M0 0h2l7 16v-16h2v16l7-16h2l-9 22v8h-2v-8z"),
        "doubleBlock" => ("0 0 20 40", "M10 0l-10 20h10l-10 20h20l-10-20h10z"),
        _ if hollow => ("0 0 20 30", "M10 0l-10 30h20zm0 8l6 19h-12z"),
        _ => ("0 0 20 30", "M10 0l-10 30h20z"),
    }
}

/// Places on the border of shapes where connectors meet them, by shape.
type Glue = HashMap<u64, Vec<(u32, u32)>>;

/// The number that a point of a shape has. The first four are the sides, in
/// every OpenDocument program.
fn glue_id(port: Port, own: Option<&Vec<(u32, u32)>>) -> Option<usize> {
    match port {
        Port::North => Some(0),
        Port::West => Some(1),
        Port::South => Some(2),
        Port::East => Some(3),
        Port::Floating => None,
        Port::Center | Port::Fraction(..) => {
            let (x, y) = port.drawio_ratio();
            let at = (x.to_bits(), y.to_bits());
            Some(4 + own?.iter().position(|p| *p == at)?)
        }
    }
}

struct Letters<'a> {
    label: &'a str,
    runs: &'a [crate::label::Run],
    rtl: Option<bool>,
    size: f32,
    color: Color,
    font: &'a str,
    /// Bold, italic and underline, as draw.io counts them.
    bits: u8,
    align: &'static str,
}

/// The properties of letters. Arabic takes those that end in `complex`.
fn letter_props(size: Option<f32>, color: Option<Color>, font: Option<&str>, bits: u8) -> String {
    let mut out = String::from("<style:text-properties");
    if let Some(c) = color {
        attr(&mut out, "fo:color", &rgb(c));
    }
    if let Some(size) = size {
        for name in [
            "fo:font-size",
            "style:font-size-asian",
            "style:font-size-complex",
        ] {
            attr(&mut out, name, &pt(size));
        }
    }
    if let Some(font) = font.filter(|f| !f.is_empty()) {
        for name in [
            "fo:font-family",
            "style:font-family-asian",
            "style:font-family-complex",
        ] {
            attr(&mut out, name, font);
        }
    }
    if bits & 1 != 0 {
        for name in [
            "fo:font-weight",
            "style:font-weight-asian",
            "style:font-weight-complex",
        ] {
            attr(&mut out, name, "bold");
        }
    }
    if bits & 2 != 0 {
        for name in [
            "fo:font-style",
            "style:font-style-asian",
            "style:font-style-complex",
        ] {
            attr(&mut out, name, "italic");
        }
    }
    if bits & 4 != 0 {
        attr(&mut out, "style:text-underline-style", "solid");
        attr(&mut out, "style:text-underline-width", "auto");
        attr(&mut out, "style:text-underline-color", "font-color");
    }
    out.push_str("/>");
    out
}

/// Words of one line. Spaces that XML would fold are elements of their own.
fn words(text: &str, out: &mut String) {
    let mut rest = text;
    while !rest.is_empty() {
        let spaces = rest.len() - rest.trim_start_matches(' ').len();
        if spaces > 0 {
            let edge = rest.len() == text.len() || spaces == rest.len();
            if spaces == 1 && !edge {
                out.push(' ');
            } else {
                let mut left = spaces;
                while left > 0 {
                    let some = left.min(64);
                    out.push_str(&format!("<text:s text:c=\"{some}\"/>"));
                    left -= some;
                }
            }
            rest = &rest[spaces..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('\t') {
            out.push_str("<text:tab/>");
            rest = after;
            continue;
        }
        let end = rest.find([' ', '\t']).unwrap_or(rest.len());
        let clean: String = rest[..end].chars().filter(|c| !c.is_control()).collect();
        escape_xml_text(&clean, out);
        rest = &rest[end..];
    }
}

impl Drawing {
    fn of(session: &DiagramSession, flat: bool) -> Result<Self> {
        let mut drawing = Self {
            flat,
            sheet: Sheet::default(),
            tables: BTreeMap::new(),
            layouts: String::new(),
            masters: String::new(),
            body: String::new(),
            pictures: Vec::new(),
            seen: HashMap::new(),
        };
        let layers = drawing.layers(session);
        let mut sizes: Vec<(u32, u32)> = Vec::new();
        for (at, layers) in layers.iter().enumerate() {
            let page = &session.pages()[at];
            let size = (page.width.to_bits(), page.height.to_bits());
            let size = sizes.iter().position(|s| *s == size).unwrap_or_else(|| {
                sizes.push(size);
                sizes.len() - 1
            });
            drawing.page(session, at, size + 1, layers)?;
        }
        for (i, (w, h)) in sizes.into_iter().enumerate() {
            let (n, w, h) = (i + 1, f32::from_bits(w), f32::from_bits(h));
            let way = if w > h { "landscape" } else { "portrait" };
            write!(
                drawing.layouts,
                "<style:page-layout style:name=\"PM{n}\"><style:page-layout-properties fo:margin=\"0pt\" fo:page-width=\"{}\" fo:page-height=\"{}\" style:print-orientation=\"{way}\"/></style:page-layout>",
                pt(w),
                pt(h)
            )?;
            write!(
                drawing.masters,
                "<style:master-page style:name=\"Page{n}\" style:page-layout-name=\"PM{n}\"/>"
            )?;
        }
        Ok(drawing)
    }

    fn common(&self) -> String {
        self.tables.values().map(String::as_str).collect()
    }

    fn own_styles(&self) -> &str {
        &self.sheet.xml
    }

    /// The layers of all pages in one list, as OpenDocument has them, and the
    /// name of each in it. Two pages can share a layer when it looks the same.
    fn layers(&mut self, session: &DiagramSession) -> Vec<Vec<String>> {
        let mut known: Vec<(String, bool, bool)> = Vec::new();
        let names = session
            .pages()
            .iter()
            .map(|page| {
                let mut taken = HashSet::new();
                page.layers
                    .iter()
                    .enumerate()
                    .map(|(i, layer)| {
                        let own = match layer.name.as_str() {
                            // What every OpenDocument program calls the first.
                            "" if i == 0 => "layout".to_owned(),
                            "" => format!("Layer {}", i + 1),
                            name => name.to_owned(),
                        };
                        let mut name = own.clone();
                        for n in 2.. {
                            let same = known.iter().find(|k| k.0 == name);
                            let fits =
                                same.is_none_or(|k| (k.1, k.2) == (layer.hidden, layer.locked));
                            if fits && !taken.contains(&name) {
                                if same.is_none() {
                                    known.push((name.clone(), layer.hidden, layer.locked));
                                }
                                break;
                            }
                            name = format!("{own} ({n})");
                        }
                        taken.insert(name.clone());
                        name
                    })
                    .collect()
            })
            .collect();
        self.masters.push_str("<draw:layer-set>");
        for (name, hidden, locked) in known {
            self.masters.push_str("<draw:layer");
            attr(&mut self.masters, "draw:name", &name);
            if hidden {
                attr(&mut self.masters, "draw:display", "none");
            }
            if locked {
                attr(&mut self.masters, "draw:protected", "true");
            }
            self.masters.push_str("/>");
        }
        self.masters.push_str("</draw:layer-set>");
        names
    }

    fn page(
        &mut self,
        session: &DiagramSession,
        at: usize,
        size: usize,
        layers: &[String],
    ) -> Result<()> {
        // Other programs show and hide the layers themselves.
        let mut view = session.shown_page(at).into_owned();
        for layer in &mut view.layers {
            layer.hidden = false;
        }
        let page = &view;
        let fill = page.background_color().map_or_else(
            || "draw:fill=\"none\"".to_owned(),
            |c| {
                format!(
                    "draw:fill=\"solid\" draw:fill-color=\"{}\" draw:background-size=\"border\"",
                    rgb(c)
                )
            },
        );
        let style = self.sheet.name(
            "dp",
            "drawing-page",
            format!("<style:drawing-page-properties {fill}/>"),
        );
        self.body.push_str("<draw:page");
        attr(&mut self.body, "draw:name", &page.name);
        let id = format!("page{}", at + 1);
        for name in ["xml:id", "draw:id"] {
            attr(&mut self.body, name, &id);
        }
        attr(&mut self.body, "draw:style-name", &style);
        attr(
            &mut self.body,
            "draw:master-page-name",
            &format!("Page{size}"),
        );
        self.body.push('>');

        let hidden = page.hidden();
        let nodes: HashMap<u64, &DiagramNode> = page
            .nodes
            .iter()
            .filter(|n| !hidden.contains(&n.id))
            .map(|n| (n.id, n))
            .collect();
        let mut children: HashMap<Option<u64>, Vec<&DiagramNode>> = HashMap::new();
        for n in page.nodes.iter().filter(|n| nodes.contains_key(&n.id)) {
            let parent = n.group_id.filter(|id| nodes.contains_key(id));
            children.entry(parent).or_default().push(n);
        }
        let edges: Vec<_> = page.visible_edges().collect();
        let mut glue = Glue::new();
        for (id, port) in edges
            .iter()
            .flat_map(|e| [e.from_node, e.to_node])
            .flatten()
        {
            if matches!(port, Port::Center | Port::Fraction(..)) {
                let (x, y) = port.drawio_ratio();
                let point = (x.to_bits(), y.to_bits());
                let points = glue.entry(id).or_default();
                if !points.contains(&point) {
                    points.push(point);
                }
            }
        }
        let routes: HashMap<u64, Vec<(f32, f32)>> = resolve_page_connectors(page)
            .into_iter()
            .filter_map(|c| Some((c.edge?, c.points)))
            .collect();
        let scene = Scene {
            session,
            page,
            layers,
            children,
            glue,
        };
        for layer in 0..page.layers.len() {
            let top = scene.children.get(&None).into_iter().flatten();
            for node in top.filter(|n| n.layer == layer) {
                self.node(&scene, node, 0)?;
            }
            for edge in edges.iter().filter(|e| e.layer == layer) {
                self.edge(&scene, edge, routes.get(&edge.id), &nodes)?;
            }
        }
        self.body.push_str("</draw:page>");
        ensure!(
            self.body.len() <= crate::MAX_DOCUMENT_BYTES,
            crate::FILE_TOO_LARGE
        );
        Ok(())
    }

    /// A shape, with those in it. OpenDocument keeps them together in a group.
    fn node(&mut self, scene: &Scene, node: &DiagramNode, depth: usize) -> Result<()> {
        ensure!(depth < 64, "invalid frame depth or cycle");
        let inside = scene.children.get(&Some(node.id));
        let Some(inside) = inside else {
            if !node.is_mute() {
                self.shape(scene, node)?;
            }
            return Ok(());
        };
        let grouped = depth < DEEPEST;
        if grouped {
            self.body.push_str("<draw:g");
            if node.is_mute() {
                self.identity(scene, node);
            } else {
                attr(&mut self.body, "rosoom:container", &format!("n{}", node.id));
            }
            self.body.push('>');
            if node.is_mute() {
                self.glue_points(scene, node);
            }
        }
        if !node.is_mute() {
            self.shape(scene, node)?;
        }
        for child in inside {
            self.node(scene, child, depth + 1)?;
        }
        if grouped {
            self.body.push_str("</draw:g>");
        }
        Ok(())
    }

    fn identity(&mut self, scene: &Scene, node: &DiagramNode) {
        let id = format!("n{}", node.id);
        for name in ["xml:id", "draw:id"] {
            attr(&mut self.body, name, &id);
        }
        attr(&mut self.body, "draw:layer", &scene.layers[node.layer]);
    }

    fn glue_points(&mut self, scene: &Scene, node: &DiagramNode) {
        for (i, (x, y)) in scene.glue.get(&node.id).into_iter().flatten().enumerate() {
            // From the middle of the shape, in parts of its size.
            let part = |v: u32| number((f64::from(f32::from_bits(v)) - 0.5) * 100.);
            self.body.push_str(&format!(
                "<draw:glue-point draw:id=\"{}\" svg:x=\"{}%\" svg:y=\"{}%\"/>",
                i + 4,
                part(*x),
                part(*y)
            ));
        }
    }

    fn place(&mut self, b: Box2, turn: f32) {
        if turn.abs() <= 0.01 {
            for (name, v) in [("svg:x", b.x), ("svg:y", b.y)] {
                attr(&mut self.body, name, &pt(v));
            }
        } else {
            // Turned around its corner first, and then moved so that its middle
            // is where it was. The angle runs against the clock here.
            let (x, y) = b.center();
            let (dx, dy) = rotate_point((b.w / 2., b.h / 2.), (0., 0.), turn);
            let turned = format!(
                "rotate({:.8}) translate({} {})",
                -f64::from(turn).to_radians(),
                pt(x - dx),
                pt(y - dy)
            );
            attr(&mut self.body, "draw:transform", &turned);
        }
        for (name, v) in [("svg:width", b.w), ("svg:height", b.h)] {
            attr(&mut self.body, name, &pt(v));
        }
    }

    /// `place` for a shape that leans: from its corner to the side, then turned,
    /// and then moved so that its middle is where it was.
    fn place_leaning(&mut self, all: Box2, turn: f32, lean: f32) {
        let b = unleant(all, lean);
        let slope = lean * all.w / all.h.max(0.01);
        let (x, y) = all.center();
        let middle = (b.w / 2. + slope * b.h / 2., b.h / 2.);
        let (dx, dy) = rotate_point(middle, (0., 0.), turn);
        // The angles run against the clock here, that of the skew as well.
        let mut steps = format!("skewX({:.8})", -f64::from(slope).atan());
        if turn.abs() > 0.01 {
            steps.push_str(&format!(" rotate({:.8})", -f64::from(turn).to_radians()));
        }
        steps.push_str(&format!(" translate({} {})", pt(x - dx), pt(y - dy)));
        attr(&mut self.body, "draw:transform", &steps);
        for (name, v) in [("svg:width", b.w), ("svg:height", b.h)] {
            attr(&mut self.body, name, &pt(v));
        }
    }

    fn shape(&mut self, scene: &Scene, node: &DiagramNode) -> Result<()> {
        let link = scene.link(node.data.as_deref());
        if let Some(link) = &link {
            self.body
                .push_str("<draw:a xlink:type=\"simple\" xlink:show=\"new\"");
            attr(&mut self.body, "xlink:href", link);
            self.body.push('>');
        }
        self.drawn(scene, node)?;
        if link.is_some() {
            self.body.push_str("</draw:a>");
        }
        Ok(())
    }

    fn drawn(&mut self, scene: &Scene, node: &DiagramNode) -> Result<()> {
        let turn = if node.is_official_logo() {
            0.
        } else {
            node.rotation_deg
        };
        let words = letters_of(node);
        // A logo, a sign or a photo.
        let picture = match &node.picture {
            Some(pic) => match &pic.content {
                Content::Raster { original, mime, .. } => {
                    Some((pic.rect(node.bounds), *mime, original.to_vec(), pic.label))
                }
                Content::Svg(tree) => Some((
                    pic.rect(node.bounds),
                    "image/svg+xml",
                    svg_bytes(tree),
                    pic.label,
                )),
                _ => None,
            },
            None => node.logo()?.map(|tree| {
                let size = tree.size();
                let b = fitted(node.bounds, size.width(), size.height());
                (b, "image/svg+xml", svg_bytes(&tree), false)
            }),
        };
        if let Some((b, mime, bytes, beside)) = picture {
            if beside {
                self.outline(scene, node, turn, &words)?;
            }
            self.image(scene, (!beside).then_some(node), b, turn, mime, bytes);
            if !beside && !words.label.trim().is_empty() {
                self.caption(scene, node, &words);
            }
            return Ok(());
        }
        self.outline(scene, node, turn, &words)
    }

    fn image(
        &mut self,
        scene: &Scene,
        node: Option<&DiagramNode>,
        b: Box2,
        turn: f32,
        mime: &'static str,
        bytes: Vec<u8>,
    ) {
        let style = self.sheet.name(
            "gr",
            "graphic",
            "<style:graphic-properties draw:fill=\"none\" draw:stroke=\"none\"/>".to_owned(),
        );
        self.body.push_str("<draw:frame");
        attr(&mut self.body, "draw:style-name", &style);
        if let Some(node) = node {
            self.identity(scene, node);
        }
        self.place(b, turn);
        self.body.push('>');
        if self.flat {
            self.body.push_str("<draw:image><office:binary-data>");
            STANDARD.encode_string(&bytes, &mut self.body);
            self.body.push_str("</office:binary-data></draw:image>");
        } else {
            let key = (crc32fast::hash(&bytes), bytes.len());
            let same = self.seen.get(&key).copied();
            let same = same.filter(|i| self.pictures[*i].bytes == bytes);
            let index = same.unwrap_or_else(|| {
                let end = match mime {
                    "image/jpeg" => "jpg",
                    "image/gif" => "gif",
                    "image/webp" => "webp",
                    "image/bmp" => "bmp",
                    "image/svg+xml" => "svg",
                    _ => "png",
                };
                let index = self.pictures.len();
                self.pictures.push(Picture {
                    name: format!("Pictures/{:04}.{end}", index + 1),
                    mime,
                    bytes,
                });
                self.seen.insert(key, index);
                index
            });
            let name = &self.pictures[index].name;
            self.body.push_str(&format!(
                "<draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>"
            ));
        }
        if let Some(node) = node {
            self.glue_points(scene, node);
            self.about(node);
        }
        self.body.push_str("</draw:frame>");
    }

    /// The label of a picture, which OpenDocument has no place for on it.
    fn caption(&mut self, scene: &Scene, node: &DiagramNode, words: &Letters) {
        let b = node.caption_bounds();
        let anchor = if b.y >= node.bounds.y + node.bounds.h - 1. {
            "top"
        } else if b.y < node.bounds.y {
            "bottom"
        } else {
            "middle"
        };
        self.body.push_str("<draw:frame");
        attr(
            &mut self.body,
            "rosoom:caption-for",
            &format!("n{}", node.id),
        );
        self.text_frame(b, 0., words, anchor, &scene.layers[node.layer]);
    }

    /// The rest of a frame that has nothing but words in it.
    fn text_frame(&mut self, b: Box2, turn: f32, words: &Letters, anchor: &str, layer: &str) {
        let paint = "draw:fill=\"none\" draw:stroke=\"none\"";
        let style = self.look(paint, words, anchor, true);
        attr(&mut self.body, "draw:style-name", &style);
        attr(&mut self.body, "draw:layer", layer);
        self.place(b, turn);
        self.body.push_str("><draw:text-box>");
        self.paragraphs(words);
        self.body.push_str("</draw:text-box></draw:frame>");
    }

    /// What a program reads out for a shape, and shows when it is pointed at.
    fn about(&mut self, node: &DiagramNode) {
        let tooltip = node.data.as_deref().and_then(|d| d.value("tooltip"));
        for (name, text) in [
            ("title", tooltip.unwrap_or_default()),
            ("desc", node.description()),
        ] {
            if !text.trim().is_empty() {
                self.body.push_str(&format!("<svg:{name}>"));
                escape_xml_text(text, &mut self.body);
                self.body.push_str(&format!("</svg:{name}>"));
            }
        }
    }

    fn look(&mut self, paint: &str, words: &Letters, anchor: &str, wrap: bool) -> String {
        let wrap = if wrap { "wrap" } else { "no-wrap" };
        let mut body = format!(
            "<style:graphic-properties {paint} draw:textarea-horizontal-align=\"justify\" draw:textarea-vertical-align=\"{anchor}\" draw:auto-grow-height=\"false\" draw:auto-grow-width=\"false\" fo:wrap-option=\"{wrap}\" fo:padding=\"3pt\"/>"
        );
        body.push_str(&paragraph_props(words));
        body.push_str(&letter_props(
            Some(words.size),
            Some(words.color),
            Some(words.font),
            words.bits,
        ));
        self.sheet.name("gr", "graphic", body)
    }

    fn paragraphs(&mut self, words: &Letters) {
        if words.label.is_empty() {
            return;
        }
        let style = self.sheet.name("P", "paragraph", paragraph_props(words));
        let mut runs = Vec::new();
        let mut end = 0;
        for run in words.runs {
            let whole = words.label.get(run.range.clone()).is_some();
            if !whole || run.range.start < end || run.range.is_empty() {
                continue;
            }
            let bits = words.bits
                | u8::from(run.bold)
                | (u8::from(run.italic) << 1)
                | (u8::from(run.underline) << 2);
            if run.size.is_none() && run.color.is_none() && run.font.is_none() && bits == words.bits
            {
                continue;
            }
            let props = letter_props(run.size, run.color, run.font.as_deref(), bits);
            runs.push((end..run.range.start, None));
            runs.push((run.range.clone(), Some(self.sheet.name("T", "text", props))));
            end = run.range.end;
        }
        runs.push((end..words.label.len(), None));

        let open = format!("<text:p text:style-name=\"{style}\">");
        let mut out = open.clone();
        for (range, style) in runs {
            if range.is_empty() {
                continue;
            }
            for (i, line) in words.label[range].split('\n').enumerate() {
                if i > 0 {
                    out.push_str("</text:p>");
                    out.push_str(&open);
                }
                let line = line.trim_end_matches('\r');
                if line.is_empty() {
                    continue;
                }
                if let Some(style) = &style {
                    out.push_str(&format!("<text:span text:style-name=\"{style}\">"));
                }
                self::words(line, &mut out);
                if style.is_some() {
                    out.push_str("</text:span>");
                }
            }
        }
        out.push_str("</text:p>");
        self.body.push_str(&out);
    }

    fn dash(&mut self, dash: &[f32]) -> String {
        let on = dash.first().copied().unwrap_or(6.).max(0.1);
        let off = dash.get(1).copied().unwrap_or(on).max(0.1);
        let mut body = format!(
            "draw:style=\"rect\" draw:dots1=\"1\" draw:dots1-length=\"{}\"",
            pt(on)
        );
        if let Some(second) = dash.get(2).filter(|v| (**v - on).abs() > 0.01) {
            body.push_str(&format!(
                " draw:dots2=\"1\" draw:dots2-length=\"{}\"",
                pt(second.max(0.1))
            ));
        }
        body.push_str(&format!(" draw:distance=\"{}\"", pt(off)));
        self.table("stroke-dash", "Dash", &body)
    }

    /// An entry of the common styles, named after what is in it.
    fn table(&mut self, element: &str, prefix: &str, body: &str) -> String {
        let name = format!("Rosoom{prefix}{:08x}", crc32fast::hash(body.as_bytes()));
        self.tables
            .entry(name.clone())
            .or_insert_with(|| format!("<draw:{element} draw:name=\"{name}\" {body}/>"));
        name
    }

    fn stroke_props(&mut self, color: Color, width: f32, dash: &[f32]) -> String {
        if width <= 0. || color[3] == 0 {
            return "draw:stroke=\"none\"".to_owned();
        }
        let mut out = if dash.is_empty() {
            "draw:stroke=\"solid\"".to_owned()
        } else {
            let name = self.dash(dash);
            format!("draw:stroke=\"dash\" draw:stroke-dash=\"{name}\"")
        };
        out.push_str(&format!(
            " svg:stroke-width=\"{}\" svg:stroke-color=\"{}\"",
            pt(width),
            rgb(color)
        ));
        if color[3] < 255 {
            out.push_str(&format!(" svg:stroke-opacity=\"{}\"", percent(color[3])));
        }
        out
    }

    fn fill_props(&mut self, node: &DiagramNode) -> String {
        let Some(fill) = node.fill.filter(|c| c[3] > 0) else {
            return "draw:fill=\"none\"".to_owned();
        };
        let style: &str = &node.source_style;
        let end = style_value(style, "gradientColor").and_then(crate::formats::color);
        let mut out = if let Some(end) = end {
            // Tenths of a degree against the clock. 0 runs from top to bottom.
            let angle = match style_value(style, "gradientDirection") {
                Some("east") => 900,
                Some("north") => 1800,
                Some("west") => 2700,
                _ => 0,
            };
            let name = self.table(
                "gradient",
                "Gradient",
                &format!(
                    "draw:style=\"linear\" draw:start-color=\"{}\" draw:end-color=\"{}\" draw:start-intensity=\"100%\" draw:end-intensity=\"100%\" draw:angle=\"{angle}\" draw:border=\"0%\"",
                    rgb(fill),
                    rgb(end)
                ),
            );
            format!("draw:fill=\"gradient\" draw:fill-gradient-name=\"{name}\"")
        } else {
            "draw:fill=\"solid\"".to_owned()
        };
        out.push_str(&format!(" draw:fill-color=\"{}\"", rgb(fill)));
        if fill[3] < 255 {
            out.push_str(&format!(" draw:opacity=\"{}\"", percent(fill[3])));
        }
        out
    }

    fn outline(
        &mut self,
        scene: &Scene,
        node: &DiagramNode,
        turn: f32,
        words: &Letters,
    ) -> Result<()> {
        let key = key_of(node);
        let style: &str = &node.source_style;
        let anchor = match style_value(style, "verticalAlign") {
            Some("top") => "top",
            Some("bottom") => "bottom",
            None if node.frame.is_some() => "top",
            _ => "middle",
        };
        let width = if node.group || node.kind == NodeKind::TextBox && style.is_empty() {
            0.
        } else {
            node.stroke_width
        };
        let dash = if style_value(style, "dashed") == Some("1") {
            crate::formats::drawio::dash_of(style, node.stroke_width)
        } else {
            Vec::new()
        };
        let mut paint = if node.group {
            "draw:fill=\"none\"".to_owned()
        } else {
            self.fill_props(node)
        };
        paint.push(' ');
        paint.push_str(&self.stroke_props(node.stroke, width, &dash));
        if style_value(style, "shadow") == Some("1") {
            paint.push_str(" draw:shadow=\"visible\" draw:shadow-offset-x=\"2pt\" draw:shadow-offset-y=\"2pt\" draw:shadow-color=\"#808080\"");
        }
        let wrap = style.is_empty() || style_value(style, "whiteSpace") == Some("wrap");
        let look = self.look(&paint, words, anchor, wrap || node.frame.is_some());
        let element = match key {
            _ if node.group || node.kind == NodeKind::TextBox => "frame",
            "rectangle" => "rect",
            "ellipse" => "ellipse",
            _ => "custom-shape",
        };
        self.body.push_str(&format!("<draw:{element}"));
        attr(&mut self.body, "draw:style-name", &look);
        self.identity(scene, node);
        let lean = if element == "custom-shape" {
            outline::lean(style)
        } else {
            0.
        };
        if lean == 0. {
            self.place(node.bounds, turn);
        } else {
            self.place_leaning(node.bounds, turn, lean);
        }
        if element == "rect" && (node.kind == NodeKind::RoundedRect || node.radius.is_some()) {
            attr(
                &mut self.body,
                "draw:corner-radius",
                &pt(node.corner_radius()),
            );
        }
        self.body.push('>');
        if element == "frame" {
            self.body.push_str("<draw:text-box>");
            self.paragraphs(words);
            self.body.push_str("</draw:text-box>");
            self.glue_points(scene, node);
            self.about(node);
        } else {
            self.about(node);
            self.glue_points(scene, node);
            self.paragraphs(words);
        }
        if element == "custom-shape" {
            let (path, area) = geometry(node, lean);
            self.body
                .push_str("<draw:enhanced-geometry svg:viewBox=\"0 0 21600 21600\"");
            attr(&mut self.body, "draw:type", &shape_type(key, style));
            attr(&mut self.body, "draw:text-areas", &area);
            attr(&mut self.body, "draw:enhanced-path", &path);
            self.body.push_str("/>");
        }
        self.body.push_str(&format!("</draw:{element}>"));
        Ok(())
    }

    fn arrowhead(&mut self, end: &str, kind: Arrow, filled: bool, size: f32) -> String {
        let name = arrow_name(kind);
        let hollow = !filled && !matches!(name, "open" | "openThin" | "async" | "openAsync");
        let (area, outline) = arrow_outline(name, hollow);
        let name = format!("Rosoom-{name}{}", if hollow { "-hollow" } else { "" });
        self.tables.entry(name.clone()).or_insert_with(|| {
            format!(
                "<draw:marker draw:name=\"{name}\" svg:viewBox=\"{area}\" svg:d=\"{outline}\"/>"
            )
        });
        format!(
            " draw:marker-{end}=\"{name}\" draw:marker-{end}-width=\"{}\" draw:marker-{end}-center=\"false\"",
            pt(size)
        )
    }

    fn edge(
        &mut self,
        scene: &Scene,
        edge: &DiagramEdge,
        route: Option<&Vec<(f32, f32)>>,
        nodes: &HashMap<u64, &DiagramNode>,
    ) -> Result<()> {
        let stroke = &edge.stroke;
        let mut paint = String::from("draw:fill=\"none\" ");
        paint.push_str(&self.stroke_props(stroke.color, stroke.width, &stroke.dash));
        for (end, shown, kind, filled, size) in [
            (
                "start",
                stroke.start_arrow,
                stroke.start_kind,
                stroke.start_fill,
                stroke.start_size,
            ),
            (
                "end",
                stroke.end_arrow,
                stroke.end_kind,
                stroke.end_fill,
                stroke.end_size,
            ),
        ] {
            if shown {
                let size = size.unwrap_or(6.) + stroke.width * 1.5;
                paint.push_str(&self.arrowhead(end, kind, filled, size));
            }
        }
        let font = edge.label_font();
        let words = Letters {
            label: &edge.label,
            runs: &edge.runs,
            rtl: edge.rtl,
            size: edge.label_size(),
            color: edge.label_color.unwrap_or(crate::INK),
            font: &font,
            bits: edge.font_style,
            align: "center",
        };
        let look = self.look(&paint, &words, "middle", false);

        let end = |node: Option<(u64, Port)>, point: Option<(f32, f32)>, last: bool| {
            let route = route
                .and_then(|r| if last { r.last() } else { r.first() })
                .copied();
            let Some((id, port)) = node else {
                return point.or(route);
            };
            let own = nodes.get(&id).map(|n| port.anchor_on_node(n));
            if port == Port::Floating {
                route.or(own)
            } else {
                own.or(route)
            }
        };
        let from = end(edge.from_node, edge.from_point, false).context("missing route")?;
        let to = end(edge.to_node, edge.to_point, true).context("missing route")?;

        let link = scene.link(edge.data.as_deref());
        if let Some(link) = &link {
            self.body
                .push_str("<draw:a xlink:type=\"simple\" xlink:show=\"new\"");
            attr(&mut self.body, "xlink:href", link);
            self.body.push('>');
        }
        self.body.push_str("<draw:connector");
        attr(&mut self.body, "draw:style-name", &look);
        attr(&mut self.body, "draw:layer", &scene.layers[edge.layer]);
        let id = format!("e{}", edge.id);
        for name in ["xml:id", "draw:id"] {
            attr(&mut self.body, name, &id);
        }
        let angled = edge.orthogonal || edge.elbow_vertical.is_some() || edge.entity;
        let kind = if edge.curved {
            "curve"
        } else if angled {
            "standard"
        } else {
            "line"
        };
        attr(&mut self.body, "draw:type", kind);
        for (name, v) in [
            ("svg:x1", from.0),
            ("svg:y1", from.1),
            ("svg:x2", to.0),
            ("svg:y2", to.1),
        ] {
            attr(&mut self.body, name, &pt(v));
        }
        for (end, target) in [("start", edge.from_node), ("end", edge.to_node)] {
            let Some((id, port)) = target.filter(|(id, _)| nodes.contains_key(id)) else {
                continue;
            };
            attr(
                &mut self.body,
                &format!("draw:{end}-shape"),
                &format!("n{id}"),
            );
            if let Some(glue) = glue_id(port, scene.glue.get(&id)) {
                attr(
                    &mut self.body,
                    &format!("draw:{end}-glue-point"),
                    &glue.to_string(),
                );
            }
        }
        if !edge.waypoints.is_empty() && !edge.auto_route {
            // As LibreOffice writes it: in hundredths of a millimetre from the
            // corner of the page, with a view box that says the size alone.
            let hundredths = |v: f32| f64::from(v) * 2540. / 96.;
            let points: Vec<_> = std::iter::once(from)
                .chain(edge.waypoints.iter().copied())
                .chain([to])
                .map(|(x, y)| (hundredths(x), hundredths(y)))
                .collect();
            let mut d = String::new();
            for (i, (x, y)) in points.iter().enumerate() {
                d.push_str(if i == 0 { "M" } else { " L" });
                d.push_str(&format!("{} {}", number(*x), number(*y)));
            }
            let span = |at: fn(&(f64, f64)) -> f64| {
                let most = points.iter().map(at).fold(f64::NEG_INFINITY, f64::max);
                let least = points.iter().map(at).fold(f64::INFINITY, f64::min);
                (most - least).ceil() + 1.
            };
            attr(&mut self.body, "svg:d", &d);
            attr(
                &mut self.body,
                "svg:viewBox",
                &format!("0 0 {} {}", span(|p| p.0), span(|p| p.1)),
            );
        }
        self.body.push('>');
        if !edge.description().is_empty() {
            self.body.push_str("<svg:desc>");
            escape_xml_text(edge.description(), &mut self.body);
            self.body.push_str("</svg:desc>");
        }
        self.paragraphs(&words);
        self.body.push_str("</draw:connector>");
        if link.is_some() {
            self.body.push_str("</draw:a>");
        }
        // A connector has one label there. The others stand beside it.
        for label in &edge.labels {
            let Some((x, y)) = scene.page.label_point(edge.id, label.place) else {
                continue;
            };
            let more = Letters {
                label: &label.text,
                runs: &label.runs,
                rtl: label.rtl(),
                ..words
            };
            let longest = label.text.lines().map(|l| l.chars().count()).max();
            let w = longest.unwrap_or(1) as f32 * words.size * 0.7 + 12.;
            let h = label.text.lines().count().max(1) as f32 * words.size * 1.5 + 8.;
            self.body.push_str("<draw:frame");
            self.text_frame(
                Box2::new(x - w / 2., y - h / 2., w, h),
                0.,
                &more,
                "middle",
                &scene.layers[edge.layer],
            );
        }
        Ok(())
    }
}

struct Scene<'a> {
    session: &'a DiagramSession,
    page: &'a DiagramPage,
    layers: &'a [String],
    children: HashMap<Option<u64>, Vec<&'a DiagramNode>>,
    glue: Glue,
}

impl Scene<'_> {
    /// The link of a shape as OpenDocument has one. Only to a page or to the
    /// web: another program would follow whatever it is given.
    fn link(&self, data: Option<&crate::edit::CellData>) -> Option<String> {
        let link = data?.value("link")?.trim();
        if let Some(id) = link.strip_prefix("data:page/id,") {
            let pages = self.session.pages();
            let at = pages.iter().enumerate().position(|(i, p)| {
                p.diagram_id()
                    .map_or_else(|| id == format!("page-{}", i + 1), |own| own == id)
            })?;
            let name = &pages[at].name;
            let alone = pages.iter().filter(|p| p.name == *name).count() == 1;
            return Some(if alone {
                format!("#{name}")
            } else {
                format!("#page{}", at + 1)
            });
        }
        super::text::web_link(link).map(str::to_owned)
    }
}

fn paragraph_props(words: &Letters) -> String {
    let mut out = String::from("<style:paragraph-properties");
    attr(&mut out, "fo:text-align", words.align);
    if label_rtl(words.rtl, words.label) {
        attr(&mut out, "style:writing-mode", "rl-tb");
    } else if words.rtl == Some(false) {
        attr(&mut out, "style:writing-mode", "lr-tb");
    }
    out.push_str("/>");
    out
}

fn letters_of(node: &DiagramNode) -> Letters<'_> {
    let style: &str = &node.source_style;
    let align = match style_value(style, "align") {
        Some("left") => "left",
        Some("right") => "right",
        None if node.frame.is_some() => {
            if label_rtl(node.rtl, &node.label) {
                "right"
            } else {
                "left"
            }
        }
        _ => "center",
    };
    Letters {
        label: &node.label,
        runs: &node.runs,
        rtl: node.rtl,
        size: node.font_size,
        color: node.text_color,
        font: &node.font_family,
        bits: style_value(style, "fontStyle")
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(u8::from(node.headline)),
        align,
    }
}

fn svg_bytes(tree: &crate::SvgTree) -> Vec<u8> {
    tree.to_string(&usvg::WriteOptions::default()).into_bytes()
}
