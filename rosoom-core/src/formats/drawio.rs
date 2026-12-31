// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::edit::fit::Fit;
use crate::edit::table::{Holds, lines_between, painted_lines};
use crate::sections::{Flow, Sections};
use crate::write::Purpose;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::{DeflateDecoder, ZlibDecoder};
/// A number of a place or a size. One that is too large says so.
fn val(n: Node, k: &str, default: f32) -> Result<f32> {
    let Some(v) = field(n, k) else {
        return Ok(default);
    };
    num(v).map_err(|error| too_large(v, error, Refusal::Far))
}
/// Give this reason for a number that is one, but is too large.
fn too_large(v: &str, error: anyhow::Error, why: Refusal) -> anyhow::Error {
    let digits = v
        .trim()
        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .parse::<f32>();
    if digits.is_ok() {
        error.context(why)
    } else {
        error
    }
}
fn decode(b: &[u8]) -> Result<String> {
    Ok(percent_encoding::percent_decode(b)
        .decode_utf8()?
        .into_owned())
}
fn expand(r: impl Read, len: usize) -> Result<Vec<u8>> {
    read_limit(r, XML_LIMIT.min(len * 150))
}
pub(super) fn metadata(data: &[u8]) -> Result<String> {
    if data.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'<') {
        return Ok(std::str::from_utf8(data)?.to_owned());
    }
    decode(data)
}

fn compressed_metadata(z: &[u8]) -> Result<String> {
    let mut stream = ZlibDecoder::new(z);
    let data = expand(&mut stream, z.len())?;
    ensure!(
        data.len() as u64 <= stream.total_in() * 150,
        "PNG expansion ratio"
    );
    metadata(&data)
}

pub fn png(mut b: &[u8]) -> Result<String> {
    b = &b[8..];
    while b.len() >= 12 {
        let len = u32::from_be_bytes(b[..4].try_into()?) as usize;
        ensure!(len <= b.len() - 12, "short PNG chunk");
        let data = &b[8..8 + len];
        if let Some(body) = data.strip_prefix(b"mxfile\0") {
            ensure!(
                crc32fast::hash(&b[4..8 + len])
                    == u32::from_be_bytes(b[8 + len..12 + len].try_into()?),
                "PNG CRC"
            );
            match &b[4..8] {
                b"tEXt" => return metadata(body),
                b"iTXt" => {
                    let [flag, 0, rest @ ..] = body else {
                        bail!("PNG compression")
                    };
                    let text = rest.splitn(3, |&v| v == 0).nth(2).context("PNG language")?;
                    match flag {
                        0 => return metadata(text),
                        1 => return compressed_metadata(text),
                        _ => bail!("PNG compression"),
                    }
                }
                b"zTXt" => {
                    let z = body.strip_prefix(&[0]).context("PNG compression")?;
                    return compressed_metadata(z);
                }
                _ => (),
            }
        }
        b = &b[len + 12..];
    }
    bail!("no draw.io PNG metadata")
}
pub fn load(d: &mut Document, root: Node, shown: &crate::Shown) -> Result<()> {
    load_cached(d, root, &HashMap::new(), shown)
}
pub(super) fn load_cached(
    d: &mut Document,
    root: Node,
    cache: &HashMap<&str, &str>,
    outside: &crate::Shown,
) -> Result<()> {
    let mut images = crate::embedded::Budget::default();
    let vars = crate::placeholders::file_vars(root);
    let count = root
        .children()
        .filter(|n| crate::preserve::is_page(*n))
        .count();
    let mut diagrams = root.children().filter(|n| crate::preserve::is_page(*n));
    let mut number = 0;
    visit_models(root, &USUAL, |m, name| {
        number += 1;
        let page = crate::placeholders::Page::new(name, number, count.max(1), &vars, outside);
        model(d, m, &page, &mut images, cache)?;
        if let Some(last) = d.pages.last_mut() {
            last.diagram_id = diagrams
                .next()
                .and_then(|n| n.attribute("id"))
                .map(str::to_owned);
        }
        Ok(())
    })
}

fn visit_models(
    root: Node,
    room: &Room,
    mut visit: impl FnMut(Node, &str) -> Result<()>,
) -> Result<()> {
    if tag(root) == "mxGraphModel" {
        return visit(root, "1");
    }
    ensure!(tag(root) == "mxfile", "expected mxfile");
    let mut total = 0;
    for (index, n) in root
        .children()
        .filter(|n| crate::preserve::is_page(*n))
        .enumerate()
    {
        ensure!(index < 64, Refusal::Large);

        let name = crate::preserve::unqualified(n, "name").map_or("Diagram", |a| a.value());
        if let Some(m) = n.children().find(|c| {
            c.has_tag_name("mxGraphModel") && c.tag_name().namespace() == n.tag_name().namespace()
        }) {
            total += m.range().len();
            ensure!(total <= room.file, Refusal::Large);
            visit(m, name)?
        } else {
            let text = n.text().context("empty diagram")?.trim();
            let source = if text.starts_with('<') {
                text.to_string()
            } else {
                let z = STANDARD.decode(text.split_whitespace().collect::<String>())?;
                {
                    let mut stream = DeflateDecoder::new(&z[..]);
                    let data = read_limit(&mut stream, (room.file - total).min(z.len() * 150))?;
                    ensure!(data.len() as u64 <= stream.total_in() * 150, Refusal::Large);
                    decode(&data)?
                }
            };
            total += source.len();
            ensure!(total <= room.file, Refusal::Large);
            let expanded = document_xml(&source, room)?;
            visit(expanded.root_element(), name)?
        }
    }
    Ok(())
}
fn bounds(n: Node) -> Result<Box2> {
    let mut b = Box2::new(
        val(n, "x", 0.)?,
        val(n, "y", 0.)?,
        val(n, "width", 80.)?,
        val(n, "height", 40.)?,
    );
    if let Some(raw) = n.parent().and_then(|p| field(p, "style"))
        && raw.contains("rosoomPad")
        && raw.contains("image=data:image/")
    {
        let st = style(raw);
        // Padding is optional metadata. Invalid hints must not hide the
        // underlying picture or move otherwise valid geometry out of bounds.
        let pad = |key, pos: f32, size: f32| {
            st.get(key)
                .and_then(|v| num(v).ok())
                .filter(|v| {
                    v.is_finite()
                        && *v >= 0.
                        && size + 2. * *v <= 100000.
                        && (pos - *v).abs() <= 100000.
                })
                .unwrap_or(0.)
        };
        let dx = pad("rosoomPadX", b.x, b.w);
        let dy = pad("rosoomPadY", b.y, b.h);
        b = Box2::new(b.x - dx, b.y - dy, b.w + 2. * dx, b.h + 2. * dy);
    }
    Ok(b)
}
type Style<'a> = HashMap<&'a str, &'a str>;
/// mxShape multiplies the canvas alpha by the fill or stroke alpha.
/// mxText paints on a separate canvas with its own opacity.
pub(crate) fn paint_percent(whole: Option<&str>, part: Option<&str>) -> Option<f32> {
    let percent = |v: &str| num(v).ok().map(|n| n.clamp(0., 100.));
    match (whole.and_then(percent), part.and_then(percent)) {
        (Some(a), Some(b)) => Some(a * b / 100.),
        (a, b) => a.or(b),
    }
}

fn opacity(st: &Style, key: &str) -> Option<f32> {
    let whole = if key == "textOpacity" {
        None
    } else {
        st.get("opacity").copied()
    };
    paint_percent(whole, st.get(key).copied())
}

fn painted(mut color: Color, st: &Style, key: &str) -> Color {
    if let Some(pct) = opacity(st, key) {
        color[3] = (pct / 100. * 255.).round() as u8;
    }
    color
}

fn style(s: &str) -> Style<'_> {
    s.split(';')
        .filter_map(|pair| pair.split_once('='))
        .collect()
}
/// The style of a connector. `noEdgeStyle` puts its edge style out of use: the
/// line runs straight from bend to bend.
fn edge_style(s: &str) -> (Style<'_>, bool, bool) {
    let (mut sketch, mut shadow) = (false, false);
    let mut st = collect_style(s, |key, value| match key {
        "sketch" => sketch = value == "1",
        "shadow" => shadow = value == "1",
        _ => {}
    });
    if st.get("noEdgeStyle") == Some(&"1") {
        st.remove("edgeStyle");
    }
    (st, sketch, shadow)
}

/// Both the read-only picture and the editor use the same endpoint offsets.
fn read_fixing(st: &Style, dx: &str, dy: &str, perimeter: &str) -> crate::edit::Fixing {
    let offset = |key: &str| {
        st.get(key)
            .and_then(|v| num(v).ok())
            .filter(|v| v.abs() <= 100000.)
            .unwrap_or(0.)
    };
    let flag = st.get(perimeter);
    crate::edit::Fixing {
        explicit_perimeter: flag == Some(&"1"),
        dx: offset(dx),
        dy: offset(dy),
        off_border: flag == Some(&"0"),
    }
}

/// What draw.io's own stylesheet (`styles/default.xml`, version 33.0.6) says
/// about a key that a cell leaves out. The colours are its light page. Only the
/// picture uses these: a save still leaves the missing key out.
mod sheet {
    use crate::Color;
    pub const FILL: Color = [255; 4];
    pub const INK: Color = [0, 0, 0, 255];
    pub const LINE_WIDTH: f32 = 1.;
    pub const SHAPE_TEXT: f32 = 12.;
    pub const LINE_TEXT: f32 = 11.;
    /// Around every text (`mxText`), and what the app adds above text at the
    /// top and below text at the bottom (`Graph.js`).
    pub const SPACING: f32 = 2.;
    pub const SPACE_ABOVE: f32 = 5.;
    pub const SPACE_BELOW: f32 = 1.;

    type Row = (&'static str, &'static str);
    /// The styles that a cell names without a value, such as `blue;`, with the
    /// keys of `default.xml` that Rosoom reads.
    pub fn named(name: &str) -> &'static [Row] {
        macro_rules! paint {
            ($fancy:ident, $fill:literal, $end:literal, $line:literal) => {
                if $fancy {
                    &[
                        ("shadow", "1"),
                        ("glass", "1"),
                        ("fillColor", $fill),
                        ("gradientColor", $end),
                        ("strokeColor", $line),
                    ]
                } else {
                    &[
                        ("fillColor", $fill),
                        ("gradientColor", $end),
                        ("strokeColor", $line),
                    ]
                }
            };
        }
        match name {
            "text" => &[
                ("fillColor", "none"),
                ("gradientColor", "none"),
                ("strokeColor", "none"),
                ("align", "left"),
                ("verticalAlign", "top"),
            ],
            "edgeLabel" => &[
                ("fillColor", "none"),
                ("gradientColor", "none"),
                ("strokeColor", "none"),
                ("align", "left"),
                ("verticalAlign", "top"),
                ("labelBackgroundColor", "default"),
                ("fontSize", "11"),
            ],
            "label" => &[
                ("fontStyle", "1"),
                ("align", "left"),
                ("verticalAlign", "middle"),
                ("spacing", "2"),
                ("spacingLeft", "52"),
                ("imageWidth", "42"),
                ("imageHeight", "42"),
                ("rounded", "1"),
            ],
            "icon" => &[
                ("fontStyle", "0"),
                ("align", "center"),
                ("imageAlign", "center"),
                ("verticalLabelPosition", "bottom"),
                ("verticalAlign", "top"),
                ("labelBackgroundColor", "default"),
                ("spacing", "0"),
                ("spacingLeft", "0"),
                ("spacingTop", "6"),
                ("imageWidth", "48"),
                ("imageHeight", "48"),
                ("rounded", "1"),
            ],
            "swimlane" => &[
                ("shape", "swimlane"),
                ("fontSize", "12"),
                ("fontStyle", "1"),
                ("startSize", "23"),
            ],
            "group" => &[
                ("verticalAlign", "top"),
                ("fillColor", "none"),
                ("gradientColor", "none"),
                ("strokeColor", "none"),
            ],
            "ellipse" => &[("shape", "ellipse"), ("perimeter", "ellipsePerimeter")],
            "rhombus" => &[("shape", "rhombus"), ("perimeter", "rhombusPerimeter")],
            "triangle" => &[("shape", "triangle"), ("perimeter", "trianglePerimeter")],
            "line" => &[
                ("shape", "line"),
                ("strokeWidth", "4"),
                ("labelBackgroundColor", "default"),
                ("verticalAlign", "top"),
                ("spacingTop", "8"),
            ],
            "image" => &[
                ("shape", "image"),
                ("labelBackgroundColor", "default"),
                ("verticalAlign", "top"),
                ("verticalLabelPosition", "bottom"),
            ],
            "roundImage" => &[
                ("shape", "image"),
                ("labelBackgroundColor", "default"),
                ("verticalAlign", "top"),
                ("verticalLabelPosition", "bottom"),
                ("perimeter", "ellipsePerimeter"),
            ],
            "rhombusImage" => &[
                ("shape", "image"),
                ("labelBackgroundColor", "default"),
                ("verticalAlign", "top"),
                ("verticalLabelPosition", "bottom"),
                ("perimeter", "rhombusPerimeter"),
            ],
            "arrow" => &[
                ("shape", "arrow"),
                ("edgeStyle", "none"),
                ("fillColor", "default"),
            ],
            "fancy" => &[("shadow", "1"), ("glass", "1")],
            _ => {
                let plain = name.strip_prefix("plain-");
                let fancy = plain.is_none();
                match plain.unwrap_or(name) {
                    "gray" => paint!(fancy, "#F5F5F5", "#B3B3B3", "#666666"),
                    "blue" => paint!(fancy, "#DAE8FC", "#7EA6E0", "#6C8EBF"),
                    "green" => paint!(fancy, "#D5E8D4", "#97D077", "#82B366"),
                    "turquoise" => paint!(fancy, "#D5E8D4", "#67AB9F", "#6A9153"),
                    "yellow" => paint!(fancy, "#FFF2CC", "#FFD966", "#D6B656"),
                    "orange" => paint!(fancy, "#FFCD28", "#FFA500", "#D79B00"),
                    "red" => paint!(fancy, "#F8CECC", "#EA6B66", "#B85450"),
                    "pink" => paint!(fancy, "#E6D0DE", "#B5739D", "#996185"),
                    "purple" => paint!(fancy, "#E1D5E7", "#8C6C9C", "#9673A6"),
                    _ => &[],
                }
            }
        }
    }
    /// What this named style says about a key.
    pub fn of(name: &str, key: &str) -> Option<&'static str> {
        named(name).iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
    }
    /// Does this named style say how the letters look, or where they are?
    pub fn letters(name: &str) -> bool {
        named(name).iter().any(|(k, _)| {
            matches!(*k, "align" | "verticalAlign" | "fontStyle") || k.starts_with("spacing")
        })
    }
}
/// What a style says about a key, itself or by a style that it names. The
/// later of the two counts.
pub(crate) fn said<'a>(raw: &'a str, key: &str) -> Option<&'a str> {
    raw.rsplit(';').find_map(|part| match part.split_once('=') {
        Some((k, value)) => (k == key).then_some(value),
        None => sheet::of(part, key),
    })
}
/// Resolve paint flags alongside the existing opacity scan, once per shared style.
pub(crate) fn paint_flags(raw: &str) -> (bool, bool) {
    let mut opacity = false;
    let mut effects = false;
    for part in raw.split(';') {
        match part.split_once('=') {
            Some(("opacity", _)) => opacity = true,
            Some(("gradientColor", value)) if value != "none" => effects = true,
            Some(("shadow" | "glass" | "sketch" | "dashed", "1")) => effects = true,
            None if !part.is_empty() => {
                effects |= sheet::named(part).iter().any(|(key, _)| {
                    matches!(
                        *key,
                        "gradientColor" | "shadow" | "glass" | "sketch" | "dashed"
                    )
                })
            }
            _ => {}
        }
    }
    (opacity, effects)
}
/// The shape that a part of a style asks for.
pub(crate) fn shape_in(part: &str) -> Option<&str> {
    match part.split_once('=') {
        Some((key, value)) => (key == "shape").then_some(value),
        None => sheet::of(part, "shape"),
    }
}
/// Is this the name of a style that says how a box looks, not what shape it is?
pub(crate) fn only_look(name: &str) -> bool {
    !matches!(name, "text" | "group")
        && !sheet::named(name).is_empty()
        && sheet::of(name, "shape").is_none()
}
/// What to write for a key that a style is to say no more, though a style that
/// it names does.
pub(crate) fn unsaid(key: &str) -> &'static str {
    match key {
        "align" => "center",
        "verticalAlign" => "middle",
        "spacing" => "2",
        "rounded" | "shadow" | "glass" => "0",
        _ if key.starts_with("spacing") => "0",
        _ => "none",
    }
}
/// A shape's style with the named styles filled in. As in draw.io, the later
/// of a name and a value wins.
pub(crate) fn shape_style(raw: &str) -> Style<'_> {
    collect_style(raw, |_, _| {})
}

fn collect_style(raw: &str, mut visit: impl FnMut(&str, &str)) -> Style<'_> {
    let mut st = Style::new();
    for part in raw.split(';') {
        if let Some((key, value)) = part.split_once('=') {
            visit(key, value);
            st.insert(key, value);
        } else {
            for &(key, value) in sheet::named(part) {
                visit(key, value);
                st.insert(key, value);
            }
        }
    }
    st
}
/// The color that draw.io uses for a key that a style leaves out.
pub(crate) fn unsaid_color(key: &str) -> Color {
    if key == "fillColor" {
        sheet::FILL
    } else {
        sheet::INK
    }
}
/// `inherit` stands for what the holder of a cell has.
fn inherit<'a>(st: &mut Style<'a>, cell: Node<'a, '_>, cells: &HashMap<&'a str, Node<'a, '_>>) {
    let asked: Vec<&str> = st
        .iter()
        .filter(|(_, v)| **v == "inherit")
        .map(|(k, _)| *k)
        .collect();
    for key in asked {
        st.remove(key);
        let mut holder = field(cell, "parent").and_then(|id| cells.get(id));
        for _ in 0..64 {
            let Some(c) = holder.filter(|c| field(**c, "vertex") == Some("1")) else {
                break;
            };
            let raw = field(*c, "style").unwrap_or("");
            // A group has no colours to pass on, only those that it says itself.
            let own = if crate::shapes::key(raw) == "group" {
                style(raw)
            } else {
                shape_style(raw)
            };
            match own.get(key) {
                Some(&"inherit") => holder = field(*c, "parent").and_then(|id| cells.get(id)),
                Some(v) => {
                    st.insert(key, v);
                    break;
                }
                None => break,
            }
        }
    }
}
pub(crate) fn content(raw: &str, html: bool) -> (String, Vec<crate::label::Run>) {
    if !html || (raw.len() <= 4096 && !raw.contains(['<', '&', '\n'])) {
        return (raw.to_owned(), Vec::new());
    }
    let mut t = TextBox::default();
    crate::label::rich(&mut t, raw);
    (t.text, t.runs)
}
fn display_label(
    raw: &str,
    st: &Style,
    cache: &HashMap<&str, &str>,
) -> (String, Vec<crate::label::Run>) {
    let html = st.get("html") == Some(&"1");
    if html && let Some(text) = cache.get(raw) {
        return ((*text).to_owned(), Vec::new());
    }
    content(raw, html)
}
fn caption(
    p: &mut Page,
    b: Box2,
    raw: &str,
    st: &Style,
    cache: &HashMap<&str, &str>,
) -> Result<()> {
    caption_with_default_size(
        p,
        b,
        display_label(raw, st, cache),
        raw,
        st,
        sheet::SHAPE_TEXT,
        false,
    )
}
/// How a label with lines between its parts is laid out.
fn flow(st: &Style) -> Flow {
    let overflow = st.get("overflow").copied().unwrap_or_default();
    Flow {
        fill: overflow == "fill",
        cut: matches!(overflow, "fill" | "hidden" | "width"),
        wrap: st.get("whiteSpace") == Some(&"wrap"),
    }
}
/// The label of a shape, if it has lines between its parts.
pub(crate) fn sections(t: &TextBox, html: &str, source: &str) -> Option<Sections> {
    crate::label::has_rule(html)
        .then(|| Sections::of(t, html, flow(&shape_style(source))))
        .flatten()
}
#[allow(clippy::too_many_arguments)]
fn caption_with_default_size(
    p: &mut Page,
    b: Box2,
    (text, runs): (String, Vec<crate::label::Run>),
    raw: &str,
    st: &Style,
    default_size: f32,
    page_math: bool,
) -> Result<()> {
    if text.trim().is_empty() {
        return Ok(());
    }
    label(
        p,
        b,
        &text,
        st.get("fontSize")
            .and_then(|s| num(s).ok())
            .unwrap_or(default_size),
    )?;
    if let Some(Item::Text(t)) = p.items.last_mut() {
        t.math = page_math;
        t.runs = runs;
        t.color = sheet::INK;
        t.plain_ink = st.get("fontColor").and_then(|v| color(v)).is_none();
        let angle = apply_style(t, st);
        let (x, y) = t.bounds.center();
        let sections = (st.get("html") == Some(&"1"))
            .then(|| Sections::of(t, raw, flow(st)))
            .flatten();
        let items = match sections {
            Some(sections) => {
                p.items.pop();
                sections.into_items()
            }
            None if angle != 0. => vec![p.items.pop().unwrap()],
            None => return Ok(()),
        };
        if angle == 0. {
            p.items.extend(items);
        } else {
            p.items.push(Item::Group {
                items,
                opacity: 1.,
                clip: None,
                transform: Transform::from_rotate_at(angle, x, y),
            });
        }
    }
    Ok(())
}
/// Give a label of a connector the look its style asks for. Gives its turn.
/// Without a size of its own it hangs from a point.
pub(crate) fn label_style(t: &mut TextBox, source: &str, from: Option<(f32, f32)>) -> f32 {
    let mut st = shape_style(source);
    if let Some(at) = from {
        t.bounds = hung(&mut st, at, (t.bounds.w, t.bounds.h));
    }
    apply_style(t, &st)
}
/// The box of a label that hangs from a point on a line. As in draw.io the text
/// begins there, ends there or has its middle there, as its alignment says.
fn hung(st: &mut Style, (x, y): (f32, f32), (w, h): (f32, f32)) -> Box2 {
    // A point has no sides for the text to stand at.
    st.remove("labelPosition");
    st.remove("verticalLabelPosition");
    let (align, anchor) = if turned(st) {
        Default::default()
    } else {
        alignment(st)
    };
    Box2::new(
        match align {
            Align::Left => x,
            Align::Center => x - w / 2.,
            Align::Right => x - w,
        },
        match anchor {
            Anchor::Top => y,
            Anchor::Middle => y - h / 2.,
            Anchor::Bottom => y - h,
        },
        w,
        h,
    )
}
fn turned(st: &Style) -> bool {
    st.get("horizontal") == Some(&"0")
        || ["rotation", "textRotation"]
            .iter()
            .any(|k| st.get(k).is_some_and(|v| num(v).is_ok_and(|v| v != 0.)))
}
fn alignment(st: &Style) -> (Align, Anchor) {
    (
        match st.get("align").copied() {
            Some("left") => Align::Left,
            Some("right") => Align::Right,
            _ => Align::Center,
        },
        match st.get("verticalAlign").copied() {
            Some("top") => Anchor::Top,
            Some("bottom") => Anchor::Bottom,
            _ => Anchor::Middle,
        },
    )
}
/// The part of a connector's style that says how its own label hangs. Empty
/// for one with its middle on the line.
fn hang_style(st: &Style) -> String {
    let bare = if st.get("labelBackgroundColor") == Some(&"none") {
        "labelBackgroundColor=none;"
    } else {
        ""
    };
    let wrapped = st.get("whiteSpace") == Some(&"wrap") && st.contains_key("labelWidth");
    if turned(st) || (alignment(st) == Default::default() && !wrapped) {
        return bare.into();
    }
    let hang: String = [
        "align",
        "verticalAlign",
        "spacing",
        "spacingTop",
        "spacingBottom",
        "spacingLeft",
        "spacingRight",
    ]
    .iter()
    .filter_map(|k| Some(format!("{k}={};", st.get(k)?)))
    .collect();
    if wrapped {
        format!(
            "{hang}{bare}whiteSpace=wrap;labelWidth={};",
            st["labelWidth"]
        )
    } else {
        hang + bare
    }
}
/// The size and ink of a further label of a connector that names none.
pub(crate) fn label_defaults(source: &str, sleek: bool) -> (f32, Color) {
    if sleek {
        (14., sheet::INK)
    } else if source.split(';').any(|v| v == "edgeLabel") {
        (sheet::LINE_TEXT, sheet::INK)
    } else {
        (sheet::SHAPE_TEXT, sheet::INK)
    }
}
/// Bold, italic and underlined, from the style or from a style it names.
pub(crate) fn font_bits(source: &str) -> Option<u8> {
    let bits = |v: &str| v.trim().parse().unwrap_or(0);
    source
        .split(';')
        .filter_map(|part| match part.split_once('=') {
            Some((key, value)) => (key == "fontStyle").then(|| bits(value)),
            None => sheet::of(part, "fontStyle").map(bits),
        })
        .next_back()
}
pub(crate) fn edit_style(t: &mut TextBox, source: &str) -> f32 {
    // Shape-only styles have no label properties. Avoid allocating a style
    // table on every frame for the common unformatted shapes.
    if crate::shapes::plain(source)
        || source.split(';').all(|v| {
            (!v.contains('=') && !sheet::letters(v))
                || v == "whiteSpace=wrap"
                || v.starts_with("rounded=")
                || v == "html=1"
                || (v.starts_with("shape=") && !matches!(v, "shape=umlLifeline" | "shape=line"))
        })
    {
        t.insets = [0.; 4];
        keep_words(t);
        return 0.;
    }
    let st = shape_style(source);
    apply_style(t, &st)
}
/// Marks, in memory only, a label that already stands where it belongs.
const PLACED: &str = "\0placed";
fn apply_style(t: &mut TextBox, st: &Style) -> f32 {
    let b = t.bounds;
    (t.align, t.anchor) = alignment(st);
    match st.get("math").copied() {
        Some("1" | "true") => t.math = true,
        Some("0" | "false") => t.math = false,
        _ => {}
    }
    t.rtl = match st.get("textDirection").copied() {
        Some("rtl") => Some(true),
        Some("ltr") => Some(false),
        _ => t.rtl,
    };
    if let Some(font) = st.get("fontFamily") {
        t.font = (*font).into();
    }
    let bits = st
        .get("fontStyle")
        .and_then(|s| s.parse::<u8>().ok())
        .unwrap_or(0);
    t.bold |= bits & 1 != 0;
    t.italic = bits & 2 != 0;
    t.underline = bits & 4 != 0;
    t.color = st
        .get("fontColor")
        .and_then(|s| color(s))
        .unwrap_or(t.color);
    t.color = painted(t.color, st, "textOpacity");

    let n = |k: &str| {
        st.get(k)
            .and_then(|s| num(s).ok())
            .unwrap_or(0.)
            .clamp(-10000., 10000.)
    };
    t.insets =
        ["spacingLeft", "spacingTop", "spacingRight", "spacingBottom"].map(|k| n("spacing") + n(k));
    t.no_wrap = st.get("whiteSpace") == Some(&"nowrap");
    t.bounds.x += match st.get("labelPosition").copied() {
        Some("left") => -b.w,
        Some("right") => b.w,
        _ => 0.,
    };
    t.bounds.y += match st.get("verticalLabelPosition").copied() {
        Some("top") => -b.h,
        Some("bottom") => b.h,
        _ => 0.,
    };
    if !st.contains_key(PLACED)
        && st.get("horizontal") != Some(&"0")
        && (matches!(st.get("labelPosition"), Some(&("left" | "right")))
            || matches!(st.get("verticalLabelPosition"), Some(&("top" | "bottom"))))
    {
        fit_beside(t);
    }
    // Move the text down or up instead of shrinking its box, so a small label
    // keeps its lines.
    // Rosoom's own frames and the captions of cloud icons place themselves.
    if !st.contains_key("rosoomFrame")
        && !st.contains_key(PLACED)
        && !matches!(st.get("overflow"), Some(&("fill" | "width")))
    {
        let spacing = if st.contains_key("spacing") {
            0.
        } else {
            sheet::SPACING
        };
        if t.align != Align::Center {
            // The far side stays where it is: that is where long text is cut.
            let side = spacing.min(t.bounds.w / 4.);
            t.bounds.w -= side;
            if t.align == Align::Left {
                t.bounds.x += side;
            }
        }
        t.bounds.y += match t.anchor {
            Anchor::Top => spacing + sheet::SPACE_ABOVE,
            Anchor::Bottom => -spacing - sheet::SPACE_BELOW,
            _ => 0.,
        };
    }
    if st.get("horizontal") == Some(&"0") {
        // Lay out in the title's local axes before rotating its glyphs.
        let (cx, cy) = t.bounds.center();
        t.bounds = Box2::new(cx - b.h / 2., cy - b.w / 2., b.h, b.w);
        let space = ((b.w - t.size).max(0.) / 2.).floor();
        t.insets[1] = t.insets[1].min(space);
        t.insets[3] = t.insets[3].min(space);
    }
    let angle = n("textRotation")
        + if st.get("horizontal") == Some(&"0") {
            -90.
        } else {
            0.
        };
    if !st.contains_key("rosoomFrame")
        && !matches!(st.get("overflow"), Some(&("hidden" | "fill" | "width")))
    {
        let was = t.bounds.center();
        keep_words(t);
        // A flat line has no room for its label either.
        if matches!(st.get("shape"), Some(&("umlLifeline" | "line"))) {
            keep_lines(t);
        }
        if angle != 0. {
            // The text turns around the middle of its box. When that has moved,
            // the box moves too, so that the text stays where it was.
            let now = t.bounds.center();
            let (dx, dy) = (now.0 - was.0, now.1 - was.1);
            let (sin, cos) = angle.to_radians().sin_cos();
            t.bounds.x += dx * cos - dy * sin - dx;
            t.bounds.y += dx * sin + dy * cos - dy;
        }
    }
    angle
}
/// Letters of scripts that are written without spaces between words.
fn unspaced(c: char) -> bool {
    matches!(
        c,
        '\u{e00}'..='\u{eff}'
            | '\u{1000}'..='\u{109f}'
            | '\u{1780}'..='\u{17ff}'
            | '\u{2e80}'..='\u{d7ff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{3ffff}'
    )
}
/// A part of a text on one line, with the letters that it has there.
fn piece(t: &TextBox, range: std::ops::Range<usize>) -> TextBox {
    let runs = t.runs.iter().filter_map(|run| {
        let from = run.range.start.max(range.start);
        let to = run.range.end.min(range.end);
        (from < to).then(|| crate::label::Run {
            range: from - range.start..to - range.start,
            ..run.clone()
        })
    });
    TextBox {
        runs: runs.collect(),
        text: t.text[range].into(),
        no_wrap: true,
        ..t.clone()
    }
}
/// The largest letters of a text.
fn largest(t: &TextBox) -> f32 {
    let sizes = t.runs.iter().filter_map(|run| run.size);
    sizes.fold(t.size, f32::max)
}
/// A word that is wider than its shape stays whole and sticks out, as in
/// draw.io. The box grows for it, since text is broken and cut there.
fn keep_words(t: &mut TextBox) {
    let room = t.content_box().w;
    if t.no_wrap || room <= 0. {
        return;
    }
    // A label of one word that is a little too wide gets smaller letters.
    let single = !t.text.contains(char::is_whitespace);
    let limit = if single { room * 1.35 } else { room };
    if t.has_math() {
        let wide = crate::math::scan_math_spans(&t.text)
            .into_iter()
            .map(|s| piece(t, s.outer).natural_width())
            .fold(0f32, f32::max);
        if wide > limit {
            let more = wide + 0.5 - room;
            t.bounds.w += more;
            t.bounds.x -= match t.align {
                Align::Left => 0.,
                Align::Center => more / 2.,
                Align::Right => more,
            };
        }
        return;
    }
    let mut wide = 0f32;
    let size = largest(t);
    for word in t.text.split_whitespace().take(200) {
        for part in word.split_inclusive('-') {
            // Measure only what may be too wide. Some scripts have no spaces
            // and break between any two letters.
            if part.chars().count() as f32 * size * 1.1 <= limit || part.chars().any(unspaced) {
                continue;
            }
            let start = part.as_ptr() as usize - t.text.as_ptr() as usize;
            wide = wide.max(piece(t, start..start + part.len()).natural_width());
        }
    }
    if wide <= limit {
        return;
    }
    let more = wide + 0.5 - room;
    t.bounds.w += more;
    t.bounds.x -= match t.align {
        Align::Left => 0.,
        Align::Center => more / 2.,
        Align::Right => more,
    };
}
/// The name of a lifeline stands at its head but may be taller, or begin below
/// it. The box grows for all its lines, since text is cut there.
fn keep_lines(t: &mut TextBox) {
    let tall = TextBox {
        bounds: Box2 {
            h: 100000.,
            ..t.bounds
        },
        ..t.clone()
    };
    let more = tall.lines_height() - t.content_box().h;
    if more <= 0. {
        return;
    }
    t.bounds.h += more;
    t.bounds.y -= match t.anchor {
        Anchor::Top => 0.,
        Anchor::Middle => more / 2.,
        Anchor::Bottom => more,
    };
}
/// A label beside its shape may need more room than the shape has: a flat line
/// or a narrow bracket. Its box grows away from the shape, since text is cut at
/// the box and draw.io does not cut it.
fn fit_beside(t: &mut TextBox) {
    let (_, tall) = crate::arrow::estimate_label_size(&t.text, t.size);
    let edges = t.insets[0] + t.insets[2] + 4.;
    let natural = t.natural_width() + edges;
    // A line breaks between words, never inside one.
    let wide = if t.no_wrap || t.has_math() {
        natural
    } else {
        t.text
            .split_whitespace()
            .take(200)
            .map(|w| {
                let start = w.as_ptr() as usize - t.text.as_ptr() as usize;
                piece(t, start..start + w.len()).natural_width() + edges
            })
            .fold(0., f32::max)
    };
    let b = &mut t.bounds;
    let more = (wide - b.w).max(0.);
    b.w += more;
    b.x -= match t.align {
        Align::Left => 0.,
        Align::Center => more / 2.,
        Align::Right => more,
    };
    let mut lines = 1.;
    if !t.no_wrap {
        // Whole words go to the next line, so lines are not full.
        lines = (natural * 1.3 / b.w.max(1.)).ceil().clamp(1., 128.);
    }
    let tall = tall.max(t.size * 1.3) * lines + t.insets[1] + t.insets[3];
    let more = (tall - b.h).max(0.);
    b.h += more;
    b.y -= match t.anchor {
        Anchor::Top => 0.,
        Anchor::Middle => more / 2.,
        Anchor::Bottom => more,
    };
}
pub(crate) fn edge_position(pts: &[(f32, f32)], fraction: f32, normal: f32) -> (f32, f32) {
    let length = |w: &[(f32, f32)]| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
    let mut left = pts.windows(2).map(length).sum::<f32>() * fraction.clamp(0., 1.);
    for w in pts.windows(2) {
        let len = length(w);
        if len > 0. && left <= len {
            let (dx, dy) = ((w[1].0 - w[0].0) / len, (w[1].1 - w[0].1) / len);
            return (
                w[0].0 + dx * left + dy * normal,
                w[0].1 + dy * left - dx * normal,
            );
        }
        left -= len
    }
    pts[pts.len() - 1]
}
#[allow(clippy::too_many_arguments)]
fn edge_label(
    p: &mut Page,
    c: Node,
    filled: Option<String>,
    [points, measured]: [&[(f32, f32)]; 2],
    stroke: &mut Stroke,
    spatial: Option<&crate::arrow::SpatialIndex<'_>>,
    self_edge_idx: Option<usize>,
    cache: &HashMap<&str, &str>,
    page_math: bool,
) -> Result<()> {
    let raw = filled.as_deref().unwrap_or_else(|| cell_label(c));
    let own = field(c, "style").unwrap_or("");
    let mut st = shape_style(own);
    if stroke.sleek {
        // Rosoom's own lines have another usual size, also with `edgeLabel;`.
        match style(own).get("fontSize") {
            Some(&size) => st.insert("fontSize", size),
            None => st.remove("fontSize"),
        };
    }
    let (text, runs) = display_label(raw, &st, cache);
    if text.trim().is_empty() {
        return Ok(());
    }
    let g = c.children().find(|n| tag(*n) == "mxGeometry").unwrap_or(c);
    let rel = field(g, "relative") == Some("1");
    let (x, y) = (val(g, "x", 0.)?, val(g, "y", 0.)?);
    let offset = g.children().find(|n| field(*n, "as") == Some("offset"));
    let (ox, oy) = if let Some(o) = offset {
        (val(o, "x", 0.)?, val(o, "y", 0.)?)
    } else {
        (0., 0.)
    };
    let default_fs = if stroke.sleek {
        14.
    } else if field(c, "vertex") == Some("1")
        && !field(c, "style").is_some_and(|s| s.split(';').any(|v| v == "edgeLabel"))
    {
        sheet::SHAPE_TEXT
    } else {
        sheet::LINE_TEXT
    };
    let font_size = st
        .get("fontSize")
        .and_then(|s| num(s).ok())
        .unwrap_or(default_fs);
    let label_visible = opacity(&st, "textOpacity").is_none_or(|pct| pct > 0.);
    let centered_on_line = x.abs() < 0.01 && y.abs() < 0.01 && ox.abs() < 0.01 && oy.abs() < 0.01;
    let mut cuts = false;
    let (a, b) = if centered_on_line {
        let placed = crate::arrow::place_edge_label_indexed(
            points,
            stroke,
            &text,
            font_size,
            spatial,
            self_edge_idx,
        );
        if label_visible && stroke.label_gap.is_none() {
            let whole = placed.short && st.get("labelBackgroundColor") == Some(&"none");
            stroke.label_gap = placed.gap.filter(|_| !whole);
            cuts = true;
        }
        placed.center
    } else if rel {
        let (a, b) = edge_position(measured, (x + 1.) / 2., y);
        (a + ox, b + oy)
    } else {
        let (a, b) = edge_position(measured, 0.5, 0.);
        (a + x + ox, b + y + oy)
    };
    let (mut w, mut h) = (
        val(g, "width", 120.)?.max(1.),
        val(g, "height", 28.)?.max(1.),
    );
    // A further label can have a size. A connector's own never does.
    let sized = field(c, "edge") != Some("1")
        && ["width", "height"]
            .iter()
            .all(|k| val(g, k, 0.).is_ok_and(|v| v > 0.));
    let (tw, th) = crate::arrow::estimate_label_size(&text, font_size);
    // As wide as in the editor, so that it has the same lines.
    let usual = if stroke.sleek { "Alexandria" } else { "" };
    let cell_math = match st.get("math").copied() {
        Some("1" | "true") => true,
        Some("0" | "false") => false,
        _ => page_math,
    };
    let natural = || {
        let look = TextBox {
            text: text.clone(),
            runs: runs.clone(),
            size: font_size,
            font: (*st.get("fontFamily").unwrap_or(&usual)).into(),
            bold: st
                .get("fontStyle")
                .and_then(|v| v.parse::<u8>().ok())
                .is_some_and(|v| v & 1 != 0),
            math: cell_math,
            ..Default::default()
        };
        look.natural_width()
    };
    if !sized && stroke.sleek {
        w = w.max(natural().max(tw) + 12.0);
        h = h.max(th + 8.0);
    } else {
        // draw.io neither breaks nor cuts such a label. Text is cut at its box.
        // Measure only what may be too wide.
        if !sized
            && st.get("whiteSpace") != Some(&"wrap")
            && (cell_math || text.chars().count() as f32 * font_size * 1.1 + 12.0 > w)
        {
            w = w.max(natural() + 12.0);
        }
        h = h.max(th);
    }
    let bounds = if sized {
        // draw.io puts the corner of such a label there.
        Box2::new(a, b, w, h)
    } else {
        hung(&mut st, (a, b), (w, h))
    };
    let before_len = p.items.len();
    caption_with_default_size(p, bounds, (text, runs), "", &st, default_fs, page_math)?;
    // draw.io breaks a line's label only where the file says so.
    let wrap = stroke.sleek || st.get("whiteSpace") == Some(&"wrap");
    for item in &mut p.items[before_len..] {
        if let Item::Text(t) = item {
            t.no_wrap |= !wrap;
            if stroke.sleek && t.font.is_empty() {
                t.font = "Alexandria".into();
            }
        }
    }
    // The line is cut where the letters are.
    if label_visible && let Some(Item::Text(t)) = p.items[before_len..].last() {
        let pad = if stroke.sleek {
            4.0 + stroke.width * 0.5
        } else {
            1.0
        };
        let b = crate::edit::letters(t, stroke.sleek);
        let room = Box2::new(b.x - pad, b.y - pad, b.w + 2. * pad, b.h + 2. * pad);
        if cuts {
            stroke.label_gap = stroke.label_gap.map(|_| room);
        } else if st.get("labelBackgroundColor") != Some(&"none") {
            stroke.gaps.push(room);
        }
    }
    Ok(())
}
fn wrapper<'a, 'b>(cell: Node<'a, 'b>) -> Node<'a, 'b> {
    cell.parent_element()
        .filter(|n| matches!(tag(*n), "object" | "UserObject"))
        .unwrap_or(cell)
}

/// Whether the cell is locked, hidden or folded.
fn cell_state(cell: Node, style: &str) -> Result<CellState> {
    let folded = matches!(field(cell, "collapsed"), Some("1" | "true"));
    let other = cell
        .children()
        .find(|n| tag(*n) == "mxGeometry")
        .and_then(|g| {
            g.children()
                .find(|n| field(*n, "as") == Some("alternateBounds"))
        });
    let other = match other {
        Some(b) => {
            let size = (val(b, "width", 0.)?, val(b, "height", 0.)?);
            Some(size).filter(|(w, h)| *w > 0. && *h > 0. && w.max(*h) <= crate::edit::MAX_COORD)
        }
        None => None,
    };
    Ok(CellState {
        locked: matches!(field(cell, "locked"), Some("1" | "true")) || CellState::locks(style),
        hidden: matches!(field(cell, "visible"), Some("0" | "false")),
        fold: (!style.contains("rosoomFrame=") && (folded || other.is_some()))
            .then_some(Fold { folded, other }),
    })
}

fn cell_id<'a>(cell: Node<'a, '_>) -> Option<&'a str> {
    field(cell, "id").or_else(|| field(wrapper(cell), "id"))
}

/// The groups that are as large as what is in them, as draw.io works it out:
/// those that say so, and those that have no size that can be used. `model` has
/// the cells in it.
fn fitted<'a, 'b>(
    model: Node<'a, 'b>,
    cells: impl Iterator<Item = Node<'a, 'b>> + Clone,
    parents: &HashMap<&'a str, Node<'a, 'b>>,
) -> HashMap<&'a str, (Box2, Fit)> {
    fn geometry<'c, 'd>(cell: Node<'c, 'd>) -> Option<Node<'c, 'd>> {
        cell.children().find(|n| tag(*n) == "mxGeometry")
    }
    // Most pages have none, and it takes long to look at the style of each cell.
    let text = &model.document().input_text()[model.range()];
    if memchr::memmem::find(text.as_bytes(), b"group").is_none() {
        return HashMap::new();
    }
    let corner = |g: Node| Some((val(g, "x", 0.).ok()?, val(g, "y", 0.).ok()?));
    let is_vertex = |c: Node| field(c, "vertex") == Some("1");
    let origin = |cell: Node| {
        let (mut x, mut y) = (0., 0.);
        let mut next = Some(cell);
        for _ in 0..=64 {
            let Some(c) = next else { break };
            if is_vertex(c) {
                let (dx, dy) = corner(geometry(c)?)?;
                (x, y) = (x + dx, y + dy);
            }
            next = field(c, "parent").and_then(|id| parents.get(id)).copied();
        }
        Some((x, y))
    };
    let mut groups = Vec::new();
    for c in cells.clone().filter(|c| is_vertex(*c)) {
        let raw = field(c, "style").unwrap_or_default();
        if !raw.contains("group")
            || crate::shapes::key(raw) != "group"
            || matches!(field(c, "collapsed"), Some("1" | "true"))
        {
            continue;
        }
        let found = || {
            let (id, g) = (cell_id(c)?, geometry(c)?);
            let at = origin(c).filter(|_| field(g, "relative") != Some("1"))?;
            let sized = field(g, "width").is_some()
                && field(g, "height").is_some()
                && bounds(g).is_ok_and(|b| {
                    crate::edit::validate_box(Box2::new(at.0, at.1, b.w, b.h)).is_ok()
                });
            (!sized || said(raw, "transparentBounds") == Some("1")).then(|| {
                let fit = Fit::new(at, Fit::room(said(raw, "groupPadding")));
                (id, field(c, "parent"), fit)
            })
        };
        groups.extend(found());
    }
    if groups.is_empty() {
        return HashMap::new();
    }
    let origins: HashMap<&str, (f32, f32)> = groups
        .iter()
        .map(|(id, _, fit)| (*id, fit.origin()))
        .collect();
    let mut parts = Vec::new();
    for c in cells {
        let Some((holder, g)) = field(c, "parent").zip(geometry(c)) else {
            continue;
        };
        let Some(&(x, y)) = origins.get(holder) else {
            continue;
        };
        if field(c, "edge") == Some("1") {
            let place = |p: Node| corner(p).map(|(px, py)| (x + px, y + py));
            let free = |end: &str, role: &str| {
                let mut points = g.children().filter(|_| field(c, end).is_none());
                points
                    .find(|p| field(*p, "as") == Some(role))
                    .and_then(place)
            };
            let ends = [free("source", "sourcePoint"), free("target", "targetPoint")];
            let bends = g
                .descendants()
                .filter(|n| tag(*n) == "mxPoint" && field(*n, "as").is_none())
                .filter_map(place);
            parts.extend(crate::edit::fit::points(bends, ends).map(|b| (holder, b)));
        } else if is_vertex(c)
            && field(g, "relative") != Some("1")
            && !cell_id(c).is_some_and(|id| origins.contains_key(id))
            && let Ok(mut b) = bounds(g)
        {
            (b.x, b.y) = (b.x + x, b.y + y);
            parts.push((holder, b));
        }
    }
    let mut boxes = crate::edit::fit::boxes(&groups, parts);
    groups
        .into_iter()
        .filter_map(|(id, _, fit)| Some((id, (boxes.remove(id)?, fit))))
        .collect()
}

fn cell_label<'a>(cell: Node<'a, '_>) -> &'a str {
    let label = field(cell, "value")
        .or_else(|| field(wrapper(cell), "label"))
        .unwrap_or_default();
    if let Some(raw) = field(cell, "style")
        && raw.contains("rosoomServiceLabel=1;")
        && let Some((title, caption)) = label.rsplit_once('\n')
        && crate::cloud::display_name(raw).as_deref() == Some(caption)
    {
        return title;
    }
    label
}

/// Where the label of an edge, or a label that is a child of one, is on it.
fn label_place(cell: Node) -> Option<crate::edit::Place> {
    let g = cell.children().find(|n| tag(*n) == "mxGeometry")?;
    if field(g, "relative") != Some("1") {
        return None;
    }
    let offset = g.children().find(|n| field(*n, "as") == Some("offset"));
    let part = |n: Option<Node>, key| n.map_or(Some(0.), |n| val(n, key, 0.).ok());
    let place = crate::edit::Place {
        along: part(Some(g), "x")?,
        away: part(Some(g), "y")?,
        offset: (part(offset, "x")?, part(offset, "y")?),
    };
    place.valid().then_some(place)
}

/// A child of an edge that is nothing but text at a place on it.
fn edge_caption(cell: Node, raw: &str, st: &Style) -> Option<crate::edit::EdgeLabel> {
    let named = matches!(raw.split(';').next(), Some("edgeLabel" | "text"));
    let bare = |key| match st.get(key) {
        Some(v) => *v == "none",
        None => named,
    };
    let html = st.get("html") == Some(&"1");
    let value = cell_label(cell);
    let g = cell.children().find(|n| tag(*n) == "mxGeometry")?;
    let size = |key| match field(g, key) {
        Some(v) => num(v).ok().filter(|v| (0.0..=10000.).contains(v)).map(Some),
        None => Some(None),
    };
    if !bare("fillColor")
        || !bare("strokeColor")
        || st.contains_key("image")
        || st
            .get("shape")
            .is_some_and(|s| !matches!(*s, "text" | "label"))
        || matches!(field(cell, "visible"), Some("0" | "false"))
        || value.trim().is_empty()
        // Markup is read as far as there is room, like that of a shape.
        || !html && value.len() > crate::edit::MAX_LABEL_BYTES
    {
        return None;
    }
    let (text, runs) = content(value, html);
    (text.len() <= crate::edit::MAX_LABEL_BYTES && !text.trim().is_empty()).then_some(
        crate::edit::EdgeLabel {
            id: 0,
            text,
            place: label_place(cell)?,
            html: html.then(|| value.into()),
            runs: crate::label::kept(runs),
            lost_formatting: false,
            style: raw.into(),
            halo: None,
            size: (size("width")?, size("height")?),
            data: crate::placeholders::data(cell),
        },
    )
}

type Endpoint = (
    (f32, f32),
    Option<(Box2, f32)>,
    bool,
    Option<crate::edit::PortDir>,
);
fn artwork(raw: &str, key: &str) -> (Option<&'static crate::cloud::Icon>, Option<&'static str>) {
    if crate::shapes::plain(raw) {
        return (None, None);
    }
    (
        crate::cloud::from_style(raw).or_else(|| crate::cloud::resolve(key)),
        crate::cloud::style_sign(raw).or_else(|| crate::cloud::sign_key(key)),
    )
}
fn cell_target(cell: Node, bounds: Box2, line: &[(f32, f32)]) -> crate::CellTarget {
    let value = |key: &str| {
        field(cell, key)
            .or_else(|| field(wrapper(cell), key))
            .unwrap_or_default()
            .to_owned()
    };
    crate::CellTarget {
        id: value("id"),
        bounds,
        line: line.to_vec(),
        link: value("link"),
        hint: value("tooltip"),
    }
}

#[cfg(test)]
thread_local! {static TABLE_VISITS:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}

fn model(
    d: &mut Document,
    m: Node,
    place: &crate::placeholders::Page,
    images: &mut crate::embedded::Budget,
    cache: &HashMap<&str, &str>,
) -> Result<()> {
    ensure!(tag(m) == "mxGraphModel", "expected graph");
    // A fragment can name an otherwise plain shape. Keep those IDs on
    // interactive pages, but allocate no hit targets for ordinary drawings.
    let xml = &m.document().input_text()[m.range()];
    let interactive = xml.contains("link") || xml.contains("tooltip");
    let fields = crate::placeholders::Fields::capture(m);
    let shown = |cell: Node| -> Option<String> {
        fields
            .as_ref()?
            .fill(cell_id(cell)?, cell_label(cell), place)
    };
    let mut p = Page::new(
        place.name,
        val(m, "pageWidth", 850.)?,
        val(m, "pageHeight", 1100.)?,
    );
    ensure!(
        m.descendants()
            .filter(|n| tag(*n) == "mxCell")
            .nth(USUAL.cells)
            .is_none(),
        "cell limit"
    );
    let mut boxes = HashMap::new();
    let mut viewer_outlines = HashMap::new();
    let mut viewer_style = None;
    let mut rotations: HashMap<&str, f32> = HashMap::new();
    let mut vertex_meta: HashMap<&str, (f32, bool)> = HashMap::new();
    let mut poses: HashMap<&str, crate::edit::Pose> = HashMap::new();
    let mut borders: HashMap<&str, (crate::edit::Border, Option<crate::Path>)> = HashMap::new();
    let cells = m.descendants().filter(|n| tag(*n) == "mxCell");
    // Resolve ancestors before painting. A parent may be later in z-order.
    let parents: HashMap<_, _> = cells
        .clone()
        .filter_map(|c| cell_id(c).map(|id| (id, c)))
        .collect();
    let mut hidden = std::collections::HashSet::new();
    let mut offsets = HashMap::new();
    for c in cells.clone() {
        let Some(id) = cell_id(c) else {
            continue;
        };
        if matches!(field(c, "visible"), Some("0" | "false")) {
            hidden.insert(id);
        }
        let mut cursor = field(c, "parent");
        let (mut dx, mut dy) = (0., 0.);
        for _ in 0..64 {
            let Some(parent) = cursor.and_then(|k| parents.get(k)).copied() else {
                break;
            };
            if matches!(field(parent, "visible"), Some("0" | "false"))
                || matches!(field(parent, "collapsed"), Some("1" | "true"))
                || field(parent, "style").is_some_and(|raw| {
                    // A plain group is never one of Rosoom's own frames.
                    raw.split(';').any(|p| p == "rosoomFrame=1")
                        && crate::shapes::key(raw) != "group"
                })
            {
                hidden.insert(id);
                break;
            }
            if field(parent, "vertex") == Some("1")
                && let Some(g) = parent.children().find(|n| tag(*n) == "mxGeometry")
            {
                dx += val(g, "x", 0.)?;
                dy += val(g, "y", 0.)?;
            }
            cursor = field(parent, "parent");
        }
        offsets.insert(id, (dx, dy));
    }
    let fits = fitted(m, cells.clone(), &parents);
    let cells = cells.filter(|n| {
        ![cell_id(*n), field(*n, "source"), field(*n, "target")]
            .into_iter()
            .flatten()
            .any(|id| hidden.contains(id))
    });
    p.background = field(m, "background").and_then(color);
    let paper = crate::edit::Paper::read(m, images);
    let page_math = paper.math;
    paper.paint(&mut p.items);
    let mut viewer_walls: Vec<(Box2, &str, Color, f32)> = Vec::new();
    let mut viewer_has_schematic = false;
    let edge_ids: std::collections::HashSet<_> = cells
        .clone()
        .filter(|n| field(*n, "edge") == Some("1"))
        .filter_map(|n| field(n, "id"))
        .collect();
    // The last cell of every table: its inner lines are painted after that one.
    let ruled = |n: &Node| {
        field(*n, "vertex") == Some("1")
            && field(*n, "style").is_some_and(|raw| {
                // Few files have tables. Only those pay for reading the style.
                raw.contains("tableLayout")
                    && matches!(Holds::of(raw), Holds::Table { rows, columns } if rows || columns)
            })
    };
    let mut table_ends: HashMap<&str, &str> = HashMap::new();
    let mut children: HashMap<&str, Vec<Node>> = HashMap::new();
    let mut ending: HashMap<&str, Vec<&str>> = HashMap::new();
    if cells.clone().any(|c| ruled(&c)) {
        for c in cells.clone().filter(|n| field(*n, "vertex") == Some("1")) {
            if let Some(id) = field(c, "parent") {
                children.entry(id).or_default().push(c);
            }
            let mut holder = Some(c);
            for _ in 0..64 {
                let Some(n) = holder else { break };
                if let Some((id, last)) = cell_id(n).zip(cell_id(c)).filter(|_| ruled(&n)) {
                    table_ends.insert(id, last);
                }
                holder = field(n, "parent").and_then(|id| parents.get(id)).copied();
            }
        }
    }
    for (table, last) in table_ends {
        ending.entry(last).or_default().push(table);
    }
    let mut labels: HashMap<&str, Vec<Node>> = HashMap::new();
    for c in cells.clone().filter(|n| field(*n, "vertex") == Some("1")) {
        if let Some(id) = field(c, "parent").filter(|id| edge_ids.contains(id)) {
            labels.entry(id).or_default().push(c);
            continue;
        }
        let Some(mut b) = c
            .children()
            .find(|n| tag(*n) == "mxGeometry")
            .and_then(|g| bounds(g).ok())
        else {
            continue;
        };
        if let Some((fit, _)) = cell_id(c).and_then(|id| fits.get(id)) {
            b = *fit;
        } else if let Some(&(dx, dy)) = cell_id(c).and_then(|id| offsets.get(id)) {
            b.x += dx;
            b.y += dy;
        }
        if b.x.abs() > 100000. || b.y.abs() > 100000. {
            continue;
        }
        b.w = b.w.max(1.);
        b.h = b.h.max(1.);
        let wrapper = wrapper(c);
        if let Some(id) = field(c, "id").or_else(|| field(wrapper, "id")) {
            boxes.insert(id, b);
        }
        let raw = field(c, "style").unwrap_or("");
        // A run of identical vertices can share the parsed declarations.
        // Only inherited colors and pre-positioned captions need local edits.
        if viewer_style.as_ref().is_none_or(|(key, _)| *key != raw) {
            viewer_style = Some((raw, shape_style(raw)));
        }
        let mut st = std::borrow::Cow::Borrowed(&viewer_style.as_ref().unwrap().1);
        if raw.contains("=inherit") {
            inherit(st.to_mut(), c, &parents);
        }
        let key = st
            .get("shape")
            .copied()
            .unwrap_or_else(|| raw.split(';').next().unwrap_or(""));
        let (icon, sign) = artwork(raw, key);
        let product = crate::cloud::display_name(raw);
        let rot = st
            .get("rotation")
            .filter(|_| icon.is_none() && !crate::cloud::embedded_logo(raw))
            .and_then(|v| num(v).ok())
            .filter(|r| r.is_finite() && r.abs() > 0.01);
        if let (Some(id), Some(r)) = (field(c, "id").or_else(|| field(wrapper, "id")), rot) {
            rotations.insert(id, r);
        }
        let pose = crate::edit::Pose::of(raw);
        if pose != Default::default()
            && icon.is_none()
            && sign.is_none()
            && !crate::cloud::embedded_logo(raw)
            && let Some(id) = field(c, "id").or_else(|| field(wrapper, "id"))
        {
            poses.insert(id, pose);
        }
        let apply_opacity = |col, key: &str| painted(col, &st, key);
        let mut label_bounds = b;
        let mut fallback = None;
        let item_start = p.items.len();
        let picture = if sign.is_none()
            && icon.is_none()
            && (product.is_none() || crate::cloud::has_product_picture(raw))
        {
            images.read(raw)
        } else {
            None
        };
        if let Some(name) = sign {
            p.items.push(crate::cloud::place(
                crate::cloud::colored_symbol(
                    name,
                    apply_opacity(
                        st.get("rosoomStroke")
                            .and_then(|s| color(s))
                            .unwrap_or(crate::cloud::SIGN_INK),
                        "strokeOpacity",
                    ),
                )?,
                b,
            ));
        } else if let Some(icon) = icon {
            p.items.push(crate::cloud::place(icon.light.load()?, b));
        } else if picture.as_ref().is_some_and(|p| !p.label) {
            // Placed below, after the optional label background.
        } else if product.is_some() {
            p.items
                .push(crate::cloud::placeholder(raw, b, crate::cloud::SIGN_INK)?);
        } else if key != "text" && key != "group" {
            // Image data belongs to Picture. Only the label's background needs an outline.
            let raw = if picture.is_some() {
                if st.get("rounded") == Some(&"1") {
                    "rounded=1;"
                } else {
                    "rounded=0;"
                }
            } else {
                raw
            };
            let outline = viewer_outlines
                .entry((raw, b.w.to_bits(), b.h.to_bits()))
                .or_insert_with(|| crate::shapes::ShapeStyle::from(raw.to_owned()));
            let Ok(g) = outline.at(crate::edit::NodeKind::Rectangle, None, b) else {
                continue;
            };
            label_bounds = g.text_rect;
            fallback = crate::shapes::unknown(raw);
            let form = crate::shapes::key(raw);
            if crate::shapes::engineering::is_known(form) {
                viewer_has_schematic = true;
            }
            if crate::shapes::floorplan::is_wall_key(form) && rot.is_none() {
                let wall_fill = if st.get("fillColor") == Some(&"none") {
                    crate::shapes::floorplan::WALL_FILL
                } else {
                    let fc = st.get("fillColor").and_then(|v| color(v));
                    apply_opacity(fc.unwrap_or(sheet::FILL), "fillOpacity")
                };
                let sw = st
                    .get("strokeWidth")
                    .and_then(|v| num(v).ok())
                    .unwrap_or(sheet::LINE_WIDTH)
                    .clamp(0.0, 512.);
                viewer_walls.push((b, raw, wall_fill, sw));
            }
            let shapes = g.layers;
            let stroke_w = st
                .get("strokeWidth")
                .and_then(|v| num(v).ok())
                .unwrap_or(sheet::LINE_WIDTH)
                .clamp(0.0, 512.);
            let effective_sw = if stroke_w == 0.0 || st.get("strokeColor") == Some(&"none") {
                0.0
            } else {
                stroke_w
            };
            if let Some(id) = field(c, "id").or_else(|| field(wrapper, "id")) {
                vertex_meta.insert(id, (effective_sw, form == "rhombus"));
                let border = crate::edit::Border::of(raw);
                let drawn = shapes
                    .first()
                    .filter(|_| border == crate::edit::Border::Drawn)
                    .map(|layer| layer.path.clone());
                borders.insert(id, (border, drawn));
            }
            for (i, mut s) in shapes.into_iter().enumerate() {
                if crate::figures::cube_overlay(form, raw, &s) {
                    p.items.push(Item::Shape(s));
                    continue;
                }
                if st.get("fillColor") == Some(&"none") {
                    s.fill = None
                } else {
                    let c = st.get("fillColor").and_then(|v| color(v));
                    s.recolor(apply_opacity(c.unwrap_or(sheet::FILL), "fillOpacity"))
                }
                crate::figures::tint(form, raw, i, &mut s);
                if s.stroke.is_some() {
                    if stroke_w == 0.0 || st.get("strokeColor") == Some(&"none") {
                        s.stroke = None;
                    } else {
                        let c = st.get("strokeColor").and_then(|v| color(v));
                        s.stroke = Some(Stroke {
                            color: apply_opacity(c.unwrap_or(sheet::INK), "strokeOpacity"),
                            width: stroke_w,
                            ..Default::default()
                        });
                    }
                }
                crate::figures::dot(form, raw, i, &mut s);
                if crate::shapes::might_be_specialist(form) {
                    if form.starts_with("mxgraph.bpmn.") {
                        crate::shapes::bpmn::ink(raw, i, &mut s);
                    } else {
                        crate::shapes::enterprise::ink(form, i, &mut s);
                        crate::shapes::floorplan::ink(form, i, &mut s);
                        crate::shapes::engineering::ink(form, i, &mut s);
                    }
                }
                if let Some(border) = &mut s.stroke {
                    border.preserve_border = st.get("rounded") == Some(&"1");
                }
                if !outline.has_effects() {
                    p.items.push(Item::Shape(s));
                    continue;
                }
                crate::effects::paint(&mut s, raw, b);
                p.items.extend(
                    crate::effects::finish(s, raw, b)
                        .flat_map(|layer| crate::effects::items(layer, raw)),
                )
            }
        }
        if let Some(image) = &picture {
            if let crate::embedded::Content::Link(url) = &image.content
                && d.external.len() < 1024
            {
                d.external.push(url.clone());
            }
            image.place(&mut p.items, b);
            if product.is_none()
                && image.border != crate::edit::Border::Box
                && let Some(id) = field(c, "id").or_else(|| field(wrapper, "id"))
            {
                borders.insert(id, (image.border, None));
            }
        }
        if interactive {
            p.targets.push(cell_target(c, b, &[]));
        }
        if let Some(url) = field(c, "link").or_else(|| field(wrapper, "link")) {
            reference(d, &mut p, b, url, true)?
        }
        let filled = shown(c);
        let value = filled.as_deref().unwrap_or_else(|| cell_label(c));
        if icon.is_some() || sign.is_some() || product.is_some() || picture.is_some() {
            // Picture::caption reserves the image-side spacing already.
            if picture.as_ref().is_some_and(|image| image.label) {
                match st.get("imageAlign").copied() {
                    Some("center") => {}
                    Some("right") => {
                        st.to_mut().remove("spacingRight");
                    }
                    _ => {
                        st.to_mut().remove("spacingLeft");
                    }
                }
            }
            // The picture or cloud caption already positioned this label.
            st.to_mut().remove("verticalLabelPosition");
            st.to_mut().remove("labelPosition");
            if icon.is_some() || sign.is_some() || product.is_some() {
                // These leave their own gap below the picture.
                st.to_mut().insert(PLACED, "1");
            }
        }
        let auto_dim = if value.is_empty()
            && crate::shapes::floorplan::is_dimension_key(crate::shapes::key(raw))
        {
            crate::shapes::floorplan::dimension_label_for(
                raw,
                b,
                paper.plan_scale,
                paper.plan_unit,
                paper.arabic_digits,
            )
        } else {
            None
        };
        let value = if let Some(dim) = auto_dim.as_deref() {
            dim
        } else if value.is_empty() {
            fallback.unwrap_or("")
        } else {
            value
        };
        let label = display_label(value, &st, cache);
        let name = crate::cloud::service_name(raw, &label.0);
        let mut bounds = if icon.is_some() || sign.is_some() || product.is_some() {
            crate::cloud::caption(b, raw)
        } else if let Some(image) = &picture {
            image.caption(b)
        } else {
            label_bounds
        };
        let mut service_bounds = bounds;
        if name.is_some() && !label.0.trim().is_empty() {
            let gap = crate::cloud::service_gap(
                raw,
                st.get("fontSize")
                    .and_then(|s| num(s).ok())
                    .unwrap_or(sheet::SHAPE_TEXT),
            );
            if bounds.y < b.y {
                bounds.y -= gap;
            } else {
                service_bounds.y += gap;
            }
        }
        caption_with_default_size(
            &mut p,
            bounds,
            label,
            value,
            &st,
            sheet::SHAPE_TEXT,
            page_math,
        )?;
        if let Some(service) = name {
            let mut service_style = st.into_owned();
            service_style.insert("html", "0");
            service_style.insert("textDirection", "ltr");
            caption(&mut p, service_bounds, &service, &service_style, cache)?;
        }
        if let Some(rot) = rot {
            let items = p.items.split_off(item_start);
            if !items.is_empty() {
                let (cx, cy) = b.center();
                p.items.push(Item::Group {
                    opacity: 1.0,
                    transform: Transform::from_rotate_at(rot, cx, cy),
                    clip: None,
                    items,
                });
            }
        }
        for &table in (!ending.is_empty())
            .then(|| cell_id(c))
            .flatten()
            .and_then(|id| ending.get(id))
            .into_iter()
            .flatten()
        {
            let inside = |holder: &str| {
                let held = children.get(holder).into_iter().flatten().copied();
                #[cfg(test)]
                let held = held.inspect(|_| TABLE_VISITS.set(TABLE_VISITS.get() + 1));
                let boxed =
                    held.filter_map(|n| cell_id(n).and_then(|id| Some((id, *boxes.get(id)?))));
                boxed.collect::<Vec<_>>()
            };
            let rows: Vec<_> = inside(table)
                .into_iter()
                .map(|(id, b)| (b, inside(id).into_iter().map(|(_, b)| b).collect()))
                .collect();
            let Some(cell) = parents.get(table).copied() else {
                continue;
            };
            let raw = field(cell, "style").unwrap_or("");
            let Holds::Table {
                rows: across,
                columns: down,
            } = Holds::of(raw)
            else {
                continue;
            };
            let mut st = shape_style(raw);
            inherit(&mut st, cell, &parents);
            let width = st
                .get("strokeWidth")
                .and_then(|v| num(v).ok())
                .unwrap_or(sheet::LINE_WIDTH)
                .clamp(0., 512.);
            if width == 0. || st.get("strokeColor") == Some(&"none") {
                continue;
            }
            let ink = st.get("strokeColor").and_then(|v| color(v));
            let ink = painted(ink.unwrap_or(sheet::INK), &st, "strokeOpacity");
            if let Some(path) = lines_between(&rows, across, down) {
                p.items.push(Item::Shape(painted_lines(path, ink, width)));
            }
        }
        ensure!(p.items.len() <= USUAL.scene / 32, "shape limit");
    }
    let mut vertex_num_ids: HashMap<&str, u64> = HashMap::new();
    for (next_vid, &id) in (1u64..).zip(boxes.keys()) {
        vertex_num_ids.insert(id, next_vid);
    }

    let parse_port = |st: &Style, x_key: &str, y_key: &str| -> Option<crate::edit::Port> {
        let rx = st.get(x_key).and_then(|v| num(v).ok())?;
        let ry = st.get(y_key).and_then(|v| num(v).ok())?;
        match (rx, ry) {
            (0.5, 0.0) => Some(crate::edit::Port::North),
            (0.5, 1.0) => Some(crate::edit::Port::South),
            (0.0, 0.5) => Some(crate::edit::Port::West),
            (1.0, 0.5) => Some(crate::edit::Port::East),
            (0.5, 0.5) => Some(crate::edit::Port::Center),
            _ => None,
        }
    };

    // Where a fixed point is in the box of a mirrored shape.
    let seen = |id: &str, st: &Style, x_key: &str, at: (f32, f32)| {
        let Some(pose) = poses.get(id) else {
            return at;
        };
        let off = if x_key == "exitX" {
            "exitPerimeter"
        } else {
            "entryPerimeter"
        };
        pose.port(crate::edit::Port::at(at.0, at.1), st.get(off) == Some(&"0"))
            .drawio_ratio()
    };

    struct RawEdge<'a, 'b> {
        cell: Node<'a, 'b>,
        st: Style<'a>,
        src: Endpoint,
        dst: Endpoint,
        /// Where each end meets its shape, and whether it leaves up or down.
        met: [((f32, f32), Option<crate::edit::PortDir>, bool); 2],
        waypoints: Vec<(f32, f32)>,
        /// The line of a simple elbow.
        elbow: Option<Vec<(f32, f32)>>,
        stroke: Stroke,
        is_auto_curve: bool,
    }

    let mut raw_edges: Vec<RawEdge> = Vec::new();
    let mut multi_inputs: Vec<crate::arrow::MultiEdgeInput> = Vec::new();

    for c in cells.filter(|n| field(*n, "edge") == Some("1")) {
        let visual = field(c, "style").unwrap_or("");
        let (st, sketch, shadow) = edge_style(visual);
        // Points of a line in a container count from the corner of that one.
        let (dx, dy) = cell_id(c)
            .and_then(|id| offsets.get(id))
            .copied()
            .unwrap_or_default();
        let resolve_end = |key: &str, x_key: &str, y_key: &str| -> Result<Endpoint> {
            if let Some(id) = field(c, key)
                && let Some(&b) = boxes.get(id)
            {
                let rot = rotations.get(id).copied().unwrap_or(0.0);
                if let (Some(rx), Some(ry)) = (
                    st.get(x_key).and_then(|v| num(v).ok()),
                    st.get(y_key).and_then(|v| num(v).ok()),
                ) && (0.0..=1.0).contains(&rx)
                    && (0.0..=1.0).contains(&ry)
                {
                    let (rx, ry) = seen(id, &st, x_key, (rx, ry));
                    let local = (b.x + b.w * rx, b.y + b.h * ry);
                    let pt = if rot.abs() > 0.01 {
                        crate::edit::rotate_point(local, b.center(), rot)
                    } else {
                        local
                    };
                    let dir = crate::edit::port_exit_dir(rx, ry, rot);
                    return Ok((pt, Some((b, rot)), true, dir));
                }
                return Ok((b.center(), Some((b, rot)), false, None));
            }
            let attr = format!("{key}Point");
            let pt = c
                .descendants()
                .find(|n| field(*n, "as") == Some(&attr))
                .context("missing endpoint")?;
            let at = (dx + val(pt, "x", 0.)?, dy + val(pt, "y", 0.)?);
            Ok((at, None, true, None))
        };
        let (Ok(src), Ok(dst)) = (
            resolve_end("source", "exitX", "exitY"),
            resolve_end("target", "entryX", "entryY"),
        ) else {
            continue;
        };
        let mut waypoints = Vec::new();
        for pt in c
            .descendants()
            .filter(|n| tag(*n) == "mxPoint" && field(*n, "as").is_none())
        {
            if let (Ok(x), Ok(y)) = (val(pt, "x", 0.), val(pt, "y", 0.)) {
                waypoints.push((dx + x, dy + y))
            }
        }
        let mut stroke = edge_stroke(&st);
        if sketch {
            stroke.sketch = crate::effects::sketch(visual);
        }
        stroke.shadow = shadow;
        let is_sleek = st.get("rosoomAutoCurve") == Some(&"1");
        let mut is_auto_curve = is_sleek && st.get("curved") == Some(&"1");
        stroke.sleek = is_sleek;
        if is_sleek {
            if let Some(sz) = stroke.end_size {
                let expected = crate::arrow::sleek_drawio_marker_size(&stroke, stroke.end_kind);
                if (sz - expected).abs() <= 0.15 {
                    stroke.end_size = None;
                }
            }
            if let Some(sz) = stroke.start_size {
                let expected = crate::arrow::sleek_drawio_marker_size(&stroke, stroke.start_kind);
                if (sz - expected).abs() <= 0.15 {
                    stroke.start_size = None;
                }
            }
        }
        let vertex_inset = |cell_key: &str, x_key: &str, y_key: &str| -> f32 {
            let Some(id) = field(c, cell_key) else {
                return 0.0;
            };
            let Some(&(sw, is_diamond)) = vertex_meta.get(id) else {
                return 0.0;
            };
            if sw <= 0.0 {
                return 0.0;
            }
            let half = sw * 0.5;
            if is_diamond && let Some(&b) = boxes.get(id) {
                let rx = st.get(x_key).and_then(|v| num(v).ok());
                let ry = st.get(y_key).and_then(|v| num(v).ok());
                let w = b.w.max(1.0);
                let h = b.h.max(1.0);
                let hyp = w.hypot(h);
                if rx == Some(0.0) || rx == Some(1.0) {
                    return (half * (hyp / h)).min(half * 4.0);
                }
                if ry == Some(0.0) || ry == Some(1.0) {
                    return (half * (hyp / w)).min(half * 4.0);
                }
            }
            half
        };
        stroke.start_inset = vertex_inset("source", "exitX", "exitY");
        stroke.end_inset = vertex_inset("target", "entryX", "entryY");
        if field(c, "source").is_none() || st.contains_key("exitX") {
            stroke.start_space = 0.;
        }
        if field(c, "target").is_none() || st.contains_key("entryX") {
            stroke.end_space = 0.;
        }

        let make_att = |cell_key: &str,
                        x_key: &str,
                        y_key: &str,
                        ep: &Endpoint|
         -> Option<crate::arrow::PortAttachment> {
            let id = field(c, cell_key)?;
            let &nid = vertex_num_ids.get(id)?;
            let &(sw, is_diamond) = vertex_meta.get(id)?;
            let (b, rot) = ep.1?;
            parse_port(&st, x_key, y_key)?;
            let ratio = |key: &str| st.get(key).and_then(|v| num(v).ok());
            let (x, y) = seen(id, &st, x_key, (ratio(x_key)?, ratio(y_key)?));
            let port = crate::edit::Port::at(x, y);
            Some(crate::arrow::PortAttachment {
                node_id: nid,
                is_diamond,
                bounds: b,
                rotation_deg: rot,
                stroke_width: sw,
                port,
                anchor: ep.0,
            })
        };
        multi_inputs.push(crate::arrow::MultiEdgeInput {
            from: make_att("source", "exitX", "exitY", &src),
            to: make_att("target", "entryX", "entryY", &dst),
            from_point: src.1.is_none().then_some(src.0),
            to_point: dst.1.is_none().then_some(dst.0),
            stroke: stroke.clone(),
            sleek: is_sleek,
        });
        let sites = [("source", &src), ("target", &dst)].map(|(key, end)| {
            let (b, turn) = end.1?;
            let (border, drawn) = field(c, key)
                .and_then(|id| borders.get(id))
                .cloned()
                .unwrap_or((crate::edit::Border::Box, None));
            Some(crate::edit::Site {
                pose: field(c, key)
                    .and_then(|id| poses.get(id))
                    .copied()
                    .unwrap_or_default(),
                b,
                turn,
                border,
                drawn,
            })
        });
        let fixed = |site: &crate::edit::Site, i: usize| {
            let (x, y, off) = [
                ("exitX", "exitY", "exitPerimeter"),
                ("entryX", "entryY", "entryPerimeter"),
            ][i];
            let ratio = |key: &str| st.get(key).and_then(|v| num(v).ok()).unwrap_or(0.5);
            let port = parse_port(&st, x, y).unwrap_or(crate::edit::Port::Fraction(
                ratio(x).to_bits(),
                ratio(y).to_bits(),
            ));
            let (dx, dy) = [("exitDx", "exitDy"), ("entryDx", "entryDy")][i];
            let fixing = read_fixing(&st, dx, dy, off);
            (
                site.fixed(port, fixing),
                site.seen(port, fixing).is_vertical(),
            )
        };
        let right_angled = right_angled(&st);
        // Rosoom's own route can be a straight line, which has no bends.
        let own = st
            .get("rosoomRoute")
            .is_some_and(|mark| crate::edit::is_route(mark, &waypoints));
        let one = field(c, "source").is_some() && field(c, "source") == field(c, "target");
        let meet = |bends: &[(f32, f32)], i: usize, seen: Option<(f32, f32)>| {
            let (end, other) = [(&src, &dst), (&dst, &src)][i];
            let Some(site) = &sites[i] else {
                return (end.0, end.3, false);
            };
            if end.2 {
                let (at, upright) = fixed(site, i);
                return (at, end.3, upright);
            }
            let far = match &sites[1 - i] {
                Some(site) if !other.2 => site.around(),
                _ => Box2::new(other.0.0, other.0.1, 0., 0.),
            };
            let far = seen.map_or(far, |(x, y)| Box2::new(x, y, 0., 0.));
            let look = (right_angled, st.get("curved") == Some(&"1"));
            let bend = if i == 0 { bends.first() } else { bends.last() };
            let (port, at) = site.floating(look, bend.copied(), Some(far));
            let (x, y) = port.drawio_ratio();
            (
                at,
                crate::edit::port_exit_dir(x, y, site.turn),
                port.is_vertical(),
            )
        };
        if let Some(mark) = st.get(crate::edit::CURVE_MARK)
            && st.get("curved") == Some(&"1")
            && waypoints.len() == 2
        {
            // Rosoom's own two points for a curve, if they are still there.
            let met = [0, 1].map(|i| meet(&[], i, None));
            let ways = met.map(|end| (end.1, end.2));
            if crate::edit::own_curve(Some(mark), &waypoints, met[0].0, met[1].0, ways) {
                waypoints.clear();
            } else {
                // Bent by hand.
                is_auto_curve = false;
            }
        }
        if right_angled && waypoints.is_empty() && !own && !one && st.get("curved") != Some(&"1") {
            let jetty = jetties(&st, &stroke);
            let tips = std::array::from_fn(|i| {
                let end = [&src, &dst][i];
                let site = sites[i].as_ref();
                crate::edit::Tip {
                    body: site.map(crate::edit::Site::around),
                    at: match site {
                        Some(site) => end.2.then(|| fixed(site, i).0),
                        None => Some(end.0),
                    },
                    barred: site.map_or(0, |s| {
                        s.barred(
                            st.get(["sourcePortConstraint", "targetPortConstraint"][i])
                                .copied(),
                        )
                    }),
                    jetty: jetty[i],
                }
            });
            let segment = st.get("edgeStyle") == Some(&"segmentEdgeStyle");
            waypoints = crate::edit::drawio_bends(tips, segment).unwrap_or_default();
        } else if right_angled && !waypoints.is_empty() && !is_auto_curve {
            let end = |i: usize| {
                let end = [&src, &dst][i];
                match &sites[i] {
                    Some(site) if !end.2 => (None, Some(site.around())),
                    Some(site) => (Some(fixed(site, i).0), None),
                    None => (Some(end.0), None),
                }
            };
            waypoints = crate::edit::right_angled(&waypoints, [end(0), end(1)]);
        } else if st.get("edgeStyle") == Some(&"sequenceEdgeStyle")
            && st.get("curved") != Some(&"1")
        {
            let held = std::array::from_fn(|i| {
                let end = [&src, &dst][i];
                sites[i].as_ref().filter(|_| end.2).map(|s| fixed(s, i).0)
            });
            let sites = sites.each_ref().map(Option::as_ref);
            waypoints = crate::edit::message_bends(sites, held, &waypoints);
        }
        // The bends of an automatic curve are where Rosoom put them.
        let bends: &[(f32, f32)] = if is_auto_curve { &[] } else { &waypoints };
        let mut met = [0, 1].map(|i| meet(bends, i, None));
        if waypoints.is_empty()
            && !right_angled
            && st.get("curved") != Some(&"1")
            && crate::edit::keep_level(sites.each_ref().map(Option::as_ref))
        {
            // The start goes by the place that the end has taken.
            met[0] = meet(&[], 0, Some(met[1].0));
        }
        if is_auto_curve && !waypoints.is_empty() {
            let ways = met.map(|end| (end.1, end.2));
            if !crate::edit::own_curve(None, &waypoints, met[0].0, met[1].0, ways) {
                // Bent by hand.
                is_auto_curve = false;
                met = [0, 1].map(|i| meet(&waypoints, i, None));
            }
        }
        let free = |i: usize| sites[i].as_ref().filter(|_| ![&src, &dst][i].2);
        let way = st
            .get("edgeStyle")
            .filter(|_| st.get("curved") != Some(&"1"));
        let elbow = match way.copied() {
            Some("entityRelationEdgeStyle") => Some(crate::edit::entity_line(
                [0, 1].map(|i| (met[i].0, free(i), sites[i].is_some())),
            )),
            Some("elbowEdgeStyle") => Some(crate::edit::elbow_line(
                [0, 1].map(|i| (met[i].0, sites[i].as_ref(), free(i).is_some())),
                st.get("elbow") == Some(&"vertical"),
                &waypoints,
            )),
            _ => None,
        };
        raw_edges.push(RawEdge {
            cell: c,
            met,
            st,
            src,
            dst,
            waypoints,
            elbow,
            stroke,
            is_auto_curve,
        });
    }

    // Shared multi-port spreading & diamond-tip trunk merge (identical to `edit.rs`).
    let resolved = crate::arrow::resolve_shared_endpoints(&multi_inputs);

    struct StagedEdge<'a, 'b> {
        cell: Node<'a, 'b>,
        points: Vec<(f32, f32)>,
        label_pts: Vec<(f32, f32)>,
        /// The line that places of labels are measured on.
        measured: Vec<(f32, f32)>,
        stroke: Stroke,
    }
    let mut staged: Vec<StagedEdge> = Vec::with_capacity(raw_edges.len());
    for (ei, raw) in raw_edges.into_iter().enumerate() {
        let RawEdge {
            cell: c,
            st,
            src,
            dst,
            met,
            waypoints,
            elbow,
            mut stroke,
            is_auto_curve,
        } = raw;
        let start_ov = resolved.start_overrides.get(&ei).copied();
        let end_ov = resolved.end_overrides.get(&ei).copied();
        if let Some((_, inset, suppress)) = start_ov {
            stroke.start_inset = inset;
            if suppress {
                stroke.start_arrow = false;
                stroke.start_space = 0.;
            }
        }
        if let Some((_, inset, suppress)) = end_ov {
            stroke.end_inset = inset;
            if suppress {
                stroke.end_arrow = false;
                stroke.end_space = 0.;
            }
        }
        let start_pt = start_ov.map_or(met[0].0, |o| o.0);
        let end_pt = end_ov.map_or(met[1].0, |o| o.0);
        let ways = met.map(|end| (end.1, end.2));
        let mut points = Vec::new();
        if let Some(line) = elbow {
            points = line;
        } else if waypoints.is_empty() && right_angled(&st) {
            let start_box = src.1.map(|(b, r)| crate::edit::rotated_aabb(b, r));
            let end_box = dst.1.map(|(b, r)| crate::edit::rotated_aabb(b, r));
            points.push(start_pt);
            points.extend(crate::edit::orthogonal_elbows(
                start_pt, end_pt, met[0].1, met[1].1, start_box, end_box,
            ));
            points.push(end_pt);
        } else {
            points.push(start_pt);
            points.extend_from_slice(&waypoints);
            points.push(end_pt);
        }
        crate::edit::drop_repeats(&mut points);

        let shaped = points.clone();
        if is_auto_curve && points.len() >= 2 {
            let a = points[0];
            let b = points[points.len() - 1];
            let [c1, c2] = crate::edit::curve_controls(a, b, ways);
            points = vec![a, c1, c2, b];
            stroke.curve = crate::ConnectorCurve::SmoothCubic;
            stroke.sleek = true;
        } else if st.get("curved") == Some(&"1") {
            points = crate::edit::curve(points[0], points[points.len() - 1], &waypoints, ways);
        } else if st.get("rounded") != Some(&"0") && points.len() >= 3 {
            let radius = st
                .get("arcSize")
                .and_then(|v| num(v).ok())
                .unwrap_or(10.0)
                .clamp(1.0, 64.0);
            stroke.curve = crate::ConnectorCurve::Rounded { radius };
        }
        let id = field(c, "id").unwrap_or("");
        let label_pts = if stroke.curve == crate::ConnectorCurve::SmoothCubic && points.len() == 4 {
            crate::edit::curve(points[0], points[3], &[], ways)
        } else {
            points.clone()
        };
        // draw.io measures along the points that shape a curve.
        let measured = if st.get("curved") != Some(&"1") {
            points.clone()
        } else if st.get("curveGeometry") == Some(&"1") {
            label_pts.clone()
        } else if is_auto_curve {
            points.clone()
        } else {
            shaped
        };
        let (x, y) = edge_position(&label_pts, 0.5, 0.);
        if !id.is_empty() {
            boxes.insert(id, Box2::new(x, y, 0.001, 0.001));
        }
        staged.push(StagedEdge {
            cell: c,
            points,
            label_pts,
            measured,
            stroke,
        });
    }

    if staged.iter().any(|e| e.stroke.jump.is_some()) {
        let lines = staged.iter_mut().map(|e| (&e.points[..], &mut e.stroke));
        crate::arrow::mark_crossings(lines.collect());
    }

    let need_spatial = staged.iter().any(|e| {
        e.stroke.sleek
            && (!cell_label(e.cell).trim().is_empty()
                || field(e.cell, "id").is_some_and(|id| labels.contains_key(id)))
    });
    let node_boxes: Vec<Box2> = if need_spatial {
        boxes
            .iter()
            .filter(|(k, _)| !edge_ids.contains(*k))
            .map(|(k, &b)| {
                let rot = rotations.get(k).copied().unwrap_or(0.0);
                crate::edit::rotated_aabb(b, rot)
            })
            .collect()
    } else {
        Vec::new()
    };
    let edge_slices: Vec<&[(f32, f32)]> = if need_spatial {
        staged
            .iter()
            .map(|e| e.points.as_slice())
            .chain(resolved.trunks.iter().map(|(pts, ..)| pts.as_slice()))
            .collect()
    } else {
        Vec::new()
    };
    let spatial = need_spatial.then(|| crate::arrow::SpatialIndex::new(&node_boxes, &edge_slices));

    let mut staged_captions: Vec<(Option<Box2>, Vec<Box2>, Vec<Item>)> =
        Vec::with_capacity(staged.len());
    for (idx, e) in staged.iter().enumerate() {
        let id = field(e.cell, "id").unwrap_or("");
        if interactive && let Some(&(x, y)) = e.points.first() {
            let mut target = cell_target(e.cell, Box2::new(x - 4., y - 4., 8., 8.), &[]);
            if !target.link.is_empty() || !target.hint.is_empty() {
                target.line.clone_from(&e.points);
                p.targets.push(target);
            }
        }
        let mut captions = Page::new("", 1., 1.);
        let mut st_tmp = e.stroke.clone();
        let _ = edge_label(
            &mut captions,
            e.cell,
            shown(e.cell),
            [&e.points, &e.measured],
            &mut st_tmp,
            spatial.as_ref(),
            Some(idx),
            cache,
            page_math,
        );
        if let Some(children) = labels.remove(id) {
            ensure!(
                children.len() * e.label_pts.len() < 100000,
                "edge label work"
            );
            for child in children {
                let _ = edge_label(
                    &mut captions,
                    child,
                    shown(child),
                    [&e.label_pts, &e.measured],
                    &mut st_tmp,
                    spatial.as_ref(),
                    Some(idx),
                    cache,
                    page_math,
                );
            }
        }
        staged_captions.push((st_tmp.label_gap, st_tmp.gaps, captions.items));
    }
    drop(spatial);
    drop(edge_slices);

    if viewer_walls.len() >= 2 {
        p.items.extend(
            crate::shapes::floorplan::wall_seam_patches(&viewer_walls)
                .into_iter()
                .map(Item::Shape),
        );
    }
    let viewer_junction_dots = if viewer_has_schematic && staged.len() >= 2 {
        let inputs: Vec<_> = staged
            .iter()
            .filter(|e| e.points.len() >= 2 && e.stroke.width > 0.)
            .map(|e| {
                let free = [
                    field(e.cell, "source").is_none(),
                    field(e.cell, "target").is_none(),
                ];
                let oval = [
                    e.stroke.start_arrow
                        && e.stroke.start_kind == crate::Arrow::Oval
                        && e.stroke.start_fill,
                    e.stroke.end_arrow
                        && e.stroke.end_kind == crate::Arrow::Oval
                        && e.stroke.end_fill,
                ];
                crate::shapes::engineering::WireSegment {
                    pts: e.points.as_slice(),
                    free,
                    oval,
                    color: e.stroke.color,
                    width: e.stroke.width,
                }
            })
            .collect();
        let dots = crate::shapes::engineering::detect_junctions(&inputs);
        crate::shapes::engineering::junction_shapes(&dots)
    } else {
        Vec::new()
    };
    for (mut e, (gap, gaps, caption_items)) in staged.into_iter().zip(staged_captions) {
        e.stroke.label_gap = gap;
        e.stroke.gaps = gaps;
        if e.stroke.width > 0.0 {
            if e.stroke.shadow {
                crate::effects::connector_shadow(&mut p.items, &e.points, &e.stroke);
            }
            p.items.push(Item::Connector {
                points: e.points,
                stroke: e.stroke,
            });
        }
        p.items.extend(caption_items);
    }
    for (points, stroke, _) in resolved.trunks {
        if stroke.width > 0.0 {
            p.items.push(Item::Connector { points, stroke });
        }
    }
    p.items
        .extend(viewer_junction_dots.into_iter().map(Item::Shape));
    crate::plain_ink::settle(&mut p);
    push_page_with_limit(d, p, USUAL.scene)?;
    Ok(())
}

/// Does draw.io draw the line level and upright, through bends of any number?
fn right_angled(st: &Style) -> bool {
    matches!(
        st.get("edgeStyle").copied(),
        Some("orthogonalEdgeStyle" | "segmentEdgeStyle")
    )
}

/// How far draw.io keeps the first bend from each shape.
fn jetties(st: &Style, stroke: &Stroke) -> [f32; 2] {
    let any = st.get("jettySize").copied();
    let head = |on: bool, size: Option<f32>| on.then(|| size.unwrap_or(6.));
    [
        crate::edit::jetty(
            st.get("sourceJettySize").copied().or(any),
            head(stroke.start_arrow, stroke.start_size),
        ),
        crate::edit::jetty(
            st.get("targetJettySize").copied().or(any),
            head(stroke.end_arrow, stroke.end_size),
        ),
    ]
}

fn edge_stroke(st: &Style) -> Stroke {
    // The editor uses the stroke color for the label even when the line
    // itself is hidden. Keep the original label color in that case without
    // letting `strokeOpacity` hide visible text.
    let hidden_stroke = st.get("strokeColor") == Some(&"none");
    let mut edge_color = if hidden_stroke {
        st.get("fontColor")
    } else {
        st.get("strokeColor")
    }
    .and_then(|s| color(s))
    .unwrap_or(sheet::INK);
    let key = if hidden_stroke {
        "textOpacity"
    } else {
        "strokeOpacity"
    };
    edge_color = painted(edge_color, st, key);
    let width = if hidden_stroke {
        0.
    } else {
        st.get("strokeWidth")
            .and_then(|v| num(v).ok())
            .unwrap_or(sheet::LINE_WIDTH)
            .clamp(0.0, 512.)
    };
    let dash = if st.get("dashed") == Some(&"1") {
        let fixed = st.get("fixDash") == Some(&"1");
        let scale = if fixed { 1.0 } else { width.max(1.0) };
        let parsed: Vec<f32> = st
            .get("dashPattern")
            .map(|raw| {
                raw.split_whitespace()
                    .filter_map(|t| num(t).ok())
                    .filter(|v| *v > 0.0 && v.is_finite())
                    .take(16)
                    .map(|v| v.clamp(0.1, 8192.) * scale)
                    .collect()
            })
            .unwrap_or_default();
        if parsed.is_empty() {
            if st.get("rosoomAutoCurve") == Some(&"1") {
                vec![6., 4.]
            } else {
                vec![3. * scale; 2]
            }
        } else {
            parsed
        }
    } else {
        vec![]
    };
    let mut stroke = Stroke {
        width,
        line_shape: match st.get("shape").copied() {
            Some("link") => crate::LineShape::Link,
            Some("flexArrow") => crate::LineShape::FlexArrow,
            _ => crate::LineShape::Connector,
        },
        line_width: st
            .get("width")
            .and_then(|v| num(v).ok())
            .map(|v| v.clamp(1., 512.)),
        fixed_dash: st.get("fixDash").map_or(dash.is_empty(), |v| *v == "1"),
        color: edge_color,
        dash,
        start_arrow: st.get("startArrow").is_some_and(|v| *v != "none"),
        end_arrow: st.get("endArrow") != Some(&"none"),
        start_fill: st.get("startFill") != Some(&"0"),
        end_fill: st.get("endFill") != Some(&"0"),
        start_size: st
            .get("startSize")
            .and_then(|v| num(v).ok())
            .map(|v| v.clamp(1.0, 64.0)),
        end_size: st
            .get("endSize")
            .and_then(|v| num(v).ok())
            .map(|v| v.clamp(1.0, 64.0)),
        ..Default::default()
    };
    // Keep distances even when a fixed port temporarily overrides them.
    let space = |key: &str, alias: &str| {
        let of = |k: &str| st.get(k).and_then(|v| num(v).ok());
        (of("perimeterSpacing").unwrap_or_default()
            + of(key).or_else(|| of(alias)).unwrap_or_default())
        .clamp(0., 1000.)
    };
    stroke.start_space = space("sourcePerimeterSpacing", "startSpacing");
    stroke.end_space = space("targetPerimeterSpacing", "endSpacing");
    let arrow = |k| match st.get(k).copied() {
        Some("open") => Arrow::Open,
        Some("openThin") => Arrow::OpenThin,
        Some("diamond") => Arrow::Diamond,
        Some("diamondThin") => Arrow::DiamondThin,
        Some("oval") => Arrow::Oval,
        Some("circle") => Arrow::Circle,
        None | Some("classic") => Arrow::Classic,
        Some("classicThin") => Arrow::ClassicThin,
        Some("blockThin") => Arrow::BlockThin,
        Some("async") => Arrow::Async,
        Some("openAsync") => Arrow::OpenAsync,
        Some("doubleBlock") => Arrow::DoubleBlock,
        Some("circlePlus") => Arrow::CirclePlus,
        Some("halfCircle") => Arrow::HalfCircle,
        Some("box") => Arrow::Box,
        Some("cross") => Arrow::Cross,
        Some("dash") => Arrow::Dash,
        Some("baseDash") => Arrow::BaseDash,
        Some("ERone") => Arrow::ErOne,
        Some("ERmandOne") => Arrow::ErMandOne,
        Some("ERmany") => Arrow::ErMany,
        Some("ERoneToMany") => Arrow::ErOneToMany,
        Some("ERzeroToOne") => Arrow::ErZeroToOne,
        Some("ERzeroToMany") => Arrow::ErZeroToMany,
        _ => Arrow::Triangle,
    };
    stroke.jump = match st.get("jumpStyle").copied() {
        Some("arc") => Some(JumpKind::Arc),
        Some("gap") => Some(JumpKind::Gap),
        Some("sharp") => Some(JumpKind::Sharp),
        Some("line") => Some(JumpKind::Line),
        _ => None,
    }
    .map(|kind| Jump {
        kind,
        size: st
            .get("jumpSize")
            .and_then(|v| num(v).ok())
            .unwrap_or(Jump::SIZE)
            .clamp(2., 64.),
    });
    stroke.start_kind = arrow("startArrow");
    stroke.end_kind = arrow("endArrow");
    stroke
}

use crate::edit::{CellState, DiagramEdge, DiagramNode, DiagramPage, Fold, NodeKind, Port};
use crate::refusal::Refusal;
use crate::{Jump, JumpKind};

/// The dashes that this style gives a line of this width.
pub(crate) fn dash_of(raw: &str, width: f32) -> Vec<f32> {
    let width = width.to_string();
    let mut st = shape_style(raw);
    st.insert("strokeWidth", &width);
    st.remove("rosoomAutoCurve");
    edge_stroke(&st).dash
}

/// The part of a style that says these dashes.
pub(crate) fn dash_style(dash: &[f32]) -> String {
    if dash.is_empty() {
        return String::new();
    }
    let dash: Vec<String> = dash.iter().map(f32::to_string).collect();
    format!("dashed=1;fixDash=1;dashPattern={};", dash.join(" "))
}

/// The parts of a connector's style that the writer has no other place for.
/// A new way of the connector would not get along with `noEdgeStyle`.
fn spare_style(raw: &str) -> Option<std::sync::Arc<str>> {
    const READ: [&str; 52] = [
        "edgeStyle",
        "noEdgeStyle",
        "elbow",
        "html",
        "strokeColor",
        "strokeWidth",
        "strokeOpacity",
        "opacity",
        "fontSize",
        "fontFamily",
        "fontStyle",
        "fontColor",
        "textOpacity",
        "textDirection",
        "align",
        "verticalAlign",
        "spacing",
        "spacingTop",
        "spacingBottom",
        "spacingLeft",
        "spacingRight",
        "rounded",
        "curved",
        "curveGeometry",
        "rosoomAutoCurve",
        "rosoomAutoDot",
        "rosoomRoute",
        crate::edit::CURVE_MARK,
        crate::edit::DETOUR_MARK,
        crate::edit::DETOUR_PINS,
        "jettySize",
        "sourceJettySize",
        "targetJettySize",
        "width",
        "startSpacing",
        "endSpacing",
        "sourcePerimeterSpacing",
        "targetPerimeterSpacing",
        "perimeterSpacing",
        "jumpStyle",
        "jumpSize",
        "startArrow",
        "startFill",
        "startSize",
        "endArrow",
        "endFill",
        "endSize",
        "dashed",
        "fixDash",
        "dashPattern",
        "resizable",
        "rotatable",
    ];
    if raw.len() > 4096 {
        return None;
    }
    let spare = |part: &&str| match part.split_once('=') {
        Some(("shape", "link" | "flexArrow" | "connector")) => false,
        Some(("labelBackgroundColor", v)) => v != "none",
        Some(("opacity", _)) => true,
        Some(("strokeOpacity", _)) => raw.contains("opacity="),
        Some((k, _)) => {
            !READ.contains(&k)
                && !matches!(
                    k,
                    "locked" | "movable" | "editable" | "deletable" | "connectable"
                )
                && !(k.starts_with("exit") || k.starts_with("entry"))
        }
        None => !part.trim().is_empty(),
    };
    let mut parts = raw.split(';').filter(spare).peekable();
    parts.peek()?;
    let mut out = String::new();
    for part in parts {
        out.push_str(part);
        out.push(';');
    }
    Some(out.into())
}

fn direction(st: &Style) -> Option<bool> {
    match st.get("textDirection").copied() {
        Some("rtl") => Some(true),
        Some("ltr") => Some(false),
        _ => None,
    }
}

/// Only read the inert wrapper emitted by the offline viewer. Never parse HTML as XML.
pub(super) fn web_xml(bytes: &[u8]) -> Result<Option<String>> {
    if !bytes.starts_with(b"<!doctype html>") {
        return Ok(None);
    }
    let html = std::str::from_utf8(bytes)?;
    let (_, rest) = html
        .split_once(r#"<div class="mxgraph" data-mxgraph=""#)
        .context("missing diagram")?;
    let (attr, _) = rest.split_once('"').context("missing diagram")?;
    ensure!(!attr.contains('<'), "invalid wrapper");
    let fragment = format!(r#"<d a="{attr}"/>"#);
    let doc = parse_xml(&fragment, 8)?;
    let raw = doc.root_element().attribute("a").context("diagram")?;
    let mut object: serde_json::Value = serde_json::from_str(raw)?;
    match object.get_mut("xml").map(serde_json::Value::take) {
        Some(serde_json::Value::String(xml)) => Ok(Some(xml)),
        _ => bail!("missing XML"),
    }
}

/// Unwrap only once, before importing both the pages and the original XML overlay.
pub(crate) fn embedded(bytes: &[u8]) -> Result<Option<String>> {
    ensure!(bytes.len() <= USUAL.file, crate::FILE_TOO_LARGE);
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return png(bytes).map(Some);
    }
    if super::pdf::is(bytes) {
        return super::pdf::diagram(bytes).map(Some);
    }
    if let Some(xml) = web_xml(bytes)? {
        return Ok(Some(xml));
    }
    let prefix = &bytes[..bytes.len().min(4096)];
    if memchr::memmem::find(prefix, b"<mxfile").is_none()
        && memchr::memmem::find(prefix, b"<mxGraphModel").is_none()
        && memchr::memmem::find(bytes, b"<svg").is_some()
    {
        let outer = parse_xml(std::str::from_utf8(bytes)?, USUAL.nodes)?;
        let root = outer.root_element();
        if tag(root) == "svg" {
            return Ok(root.attribute("content").map(str::to_owned));
        }
    }
    Ok(None)
}

/// What the file holds around its pages, for the writer.
pub(crate) fn around(bytes: &[u8], room: &Room) -> Result<crate::preserve::Around> {
    let doc = document_xml(std::str::from_utf8(bytes)?, room)?;
    crate::preserve::Around::capture(doc.root_element())
}

/// Reuse the bounded XML/decompression path, but retain cell IDs and attachments
/// that would otherwise be lost when lowering to display items.
pub(crate) fn editable(bytes: &[u8], room: &Room) -> Result<(Vec<DiagramPage>, bool)> {
    editable_groups(bytes, true, room)
}

fn editable_groups(
    bytes: &[u8],
    keep_groups: bool,
    room: &Room,
) -> Result<(Vec<DiagramPage>, bool)> {
    let mut images = crate::embedded::Budget::of(room.file);
    let mut simplified = false;
    let mut remaining = room.scene;
    let mut spare_text = room.text;
    let doc = document_xml(std::str::from_utf8(bytes)?, room)?;
    let namespaces = crate::preserve::file_namespaces(doc.root_element());
    let mut diagrams = doc
        .root_element()
        .children()
        .filter(|n| crate::preserve::is_page(*n));
    let mut pages = Vec::new();
    let mut next_id = 2;
    visit_models(doc.root_element(), room, |m, name| {
        ensure!(tag(m) == "mxGraphModel", "expected graph");
        let cells = m.descendants().filter(|n| tag(*n) == "mxCell");
        ensure!(cells.clone().nth(room.cells).is_none(), Refusal::Large);
        let mut keys: HashMap<usize, String> = HashMap::new();
        let key_offset = |cell: Node| cell.range().start - m.range().start;
        let mut page = DiagramPage {
            id: crate::edit::PageId::fresh(),
            live: Default::default(),
            hidden_tags: Default::default(),
            origin: Default::default(),
            visio_layers: Vec::new(),
            background: field(m, "background").map(str::to_owned),
            paper: crate::edit::Paper::read(m, &mut images),
            name: name.to_owned(),
            width: val(m, "pageWidth", 850.)?,
            height: val(m, "pageHeight", 1100.)?,
            nodes: vec![],
            edges: vec![],
            layers: vec![],
            data: crate::placeholders::page_cell(m).and_then(crate::placeholders::data),
        };
        // Index first so parent offsets are independent of XML order. Bound
        // ancestor work even for cyclic or adversarial parent references.
        let mut indexed = HashMap::new();
        let mut layers = HashMap::new();
        let mut previous = None;
        for c in cells.clone() {
            let layer = field(c, "parent") == Some("0")
                && field(c, "vertex") != Some("1")
                && field(c, "edge") != Some("1");
            if layer {
                let name = cell_label(c);
                ensure!(name.len() <= 128, Refusal::LayerName);
                keys.insert(key_offset(c), (page.layers.len() + 1).to_string());
                layers.insert(cell_id(c).context("layer id")?, page.layers.len());
                if let Some(ix) = field(c, "visioIndex").and_then(|v| v.parse::<u32>().ok()) {
                    page.visio_layers.resize(page.layers.len(), None);
                    page.visio_layers
                        .push(Some((ix, field(c, "visioPrint") != Some("0"))));
                }
                page.layers.push(crate::edit::Layer {
                    name: name.to_owned(),
                    hidden: matches!(field(c, "visible"), Some("0" | "false")),
                    locked: matches!(field(c, "locked"), Some("1" | "true"))
                        || matches!(
                            style(field(c, "style").unwrap_or_default())
                                .get("locked")
                                .copied(),
                            Some("1" | "true")
                        ),
                });
            }
            if let Some(id) = cell_id(c) {
                ensure!(indexed.insert(id, c).is_none(), Refusal::SameId);
            }
            let raw = field(c, "style").unwrap_or_default();
            // Repeated vertices share the validation pass as well as the outline cache.
            if previous.as_ref().is_none_or(|(key, _)| *key != raw) {
                previous = Some((raw, style(raw)));
            }
            let st = &previous.as_ref().unwrap().1;
            ensure!(
                layer
                    || ["vertex", "edge"].iter().any(|k| field(c, k) == Some("1"))
                    || (!matches!(field(c, "visible"), Some("0" | "false"))
                        && !matches!(field(c, "collapsed"), Some("1" | "true"))),
                Refusal::Hidden
            );
            simplified |= (field(c, "edge") == Some("1")
                    && st.get("rounded") == Some(&"1")
                    && st.get("curved") != Some(&"1")
                    // Explicit waypoints now use the same rounded path in both views.
                    // Automatic orthogonal routing can still differ from draw.io.
                    && right_angled(st))
                || (field(c, "vertex") == Some("1")
                    && st.get("dashed") == Some(&"1")
                    && st.get("strokeColor") != Some(&"none")
                    && st.get("strokeWidth") != Some(&"0"))
                || st.get("html") == Some(&"1")
                || (!layer
                    && field(c, "vertex") != Some("1")
                    && field(c, "edge") != Some("1")
                    && !cell_label(c).is_empty());
        }
        if page.layers.is_empty() {
            page.layers.push(crate::edit::Layer {
                name: String::new(),
                hidden: false,
                locked: false,
            });
        }
        // Keep connector decorations and their descendants together in the
        // source overlay. Only direct text captions have editable geometry.
        let attached = |cell: Node| {
            let mut parent = field(cell, "parent");
            for depth in 1..=64 {
                let ancestor = *indexed.get(parent?)?;
                if field(ancestor, "edge") == Some("1") {
                    return Some(depth);
                }
                parent = field(ancestor, "parent");
            }
            None
        };
        let parent_offset = |cell: Node| -> Result<(f32, f32, usize)> {
            let mut parent = field(cell, "parent");
            let (mut x, mut y) = (0., 0.);
            for _ in 0..64 {
                let Some(id) = parent else {
                    return Ok((x, y, 0));
                };
                if let Some(&layer) = layers.get(id) {
                    return Ok((x, y, layer));
                }
                let Some(&p) = indexed.get(id) else {
                    ensure!(matches!(id, "0" | "1"), "missing parent");
                    return Ok((x, y, 0));
                };
                if field(p, "vertex") == Some("1") {
                    let geom = p
                        .children()
                        .find(|n| tag(*n) == "mxGeometry")
                        .context("missing parent geometry")?;
                    x += val(geom, "x", 0.)?;
                    y += val(geom, "y", 0.)?;
                }
                parent = field(p, "parent");
            }
            bail!(Refusal::Nested)
        };
        let mut ids = HashMap::new();
        let fits = fitted(m, cells.clone(), &indexed);
        let mut captions: HashMap<&str, Vec<(Node, crate::edit::EdgeLabel)>> = HashMap::new();
        let parents: std::collections::HashSet<&str> =
            cells.clone().filter_map(|c| field(c, "parent")).collect();
        let mut last_style = None;
        let mut outlines: HashMap<_, crate::shapes::ShapeStyle> = HashMap::new();

        for c in cells.clone().filter(|c| field(*c, "vertex") == Some("1")) {
            let raw = field(c, "style").unwrap_or_default();
            // Adjacent vertices often use identical draw.io style declarations.
            if last_style
                .as_ref()
                .is_none_or(|(previous, _)| *previous != raw)
            {
                last_style = Some((raw, shape_style(raw)));
            }
            let mut st = &last_style.as_ref().unwrap().1;
            let resolved;
            if raw.contains("=inherit") {
                let mut own = st.clone();
                inherit(&mut own, c, &indexed);
                resolved = own;
                st = &resolved;
            }
            let key = st
                .get("shape")
                .copied()
                .unwrap_or(raw.split(';').next().unwrap_or_default());
            if let Some(depth) = attached(c) {
                if depth > 1 {
                    simplified = true;
                    continue;
                }
                let label = edge_caption(c, raw, st)
                    .filter(|l| {
                        let id = cell_id(c);
                        spare_text >= l.text.len()
                            && id.is_some()
                            && !id.is_some_and(|id| parents.contains(id))
                    })
                    .zip(field(c, "parent"));
                if let Some((label, edge)) = label {
                    spare_text -= label.text.len();
                    captions.entry(edge).or_default().push((c, label));
                } else {
                    // Anything else on a connector stays in the original XML.
                    simplified = true;
                }
                continue;
            }
            let state = cell_state(c, raw)?;
            let fit = cell_id(c).and_then(|id| fits.get(id)).copied();
            if key == "group" {
                let geom = c
                    .children()
                    .find(|n| tag(*n) == "mxGeometry")
                    .context("missing group geometry")?;
                ensure!(field(geom, "relative") != Some("1"), Refusal::Relative);
                parent_offset(c)?;
                // Nothing can be in one without an ID.
                if !keep_groups || cell_id(c).is_none() {
                    let lost = keep_groups && !cell_label(c).trim().is_empty();
                    ensure!(!lost, "a group without an ID");
                    simplified = true;
                    continue;
                }
                let sized = field(geom, "width").is_some() && field(geom, "height").is_some();
                ensure!(sized || fit.is_some(), Refusal::Sizeless);
            }
            // A group is an invisible coordinate space. Only its label can be
            // seen. Ignore the rest, which the source overlay keeps as it is.
            // Its turn is for the label and for the connectors that meet it:
            // what is in it has a turn of its own, as in draw.io.
            let group = key == "group";
            let turn = st
                .get("rotation")
                .filter(|_| group)
                .and_then(|v| num(v).ok());
            let empty_style = Style::new();
            let (raw, st) = if group && cell_label(c).is_empty() {
                ("", &empty_style)
            } else {
                (raw, st)
            };
            let artful = if group { "" } else { raw };
            let (icon, sign) = artwork(artful, key);
            let product = crate::cloud::display_name(artful);
            let mut picture = if icon.is_none()
                && sign.is_none()
                && (product.is_none() || crate::cloud::has_product_picture(artful))
            {
                images.read(artful)
            } else {
                None
            };
            let kind = match key {
                "group" => NodeKind::Rectangle,
                "text" => NodeKind::TextBox,
                "ellipse" => NodeKind::Ellipse,
                "rhombus" => NodeKind::Diamond,
                "parallelogram" => NodeKind::Parallelogram,
                "cylinder" | "cylinder3" => NodeKind::Cylinder,
                "" | "rectangle" | "rect" => NodeKind::Rectangle,
                s if s.contains('=') => NodeKind::Rectangle,
                _ => NodeKind::Rectangle,
            };
            let kind = if kind == NodeKind::Rectangle && !group && st.get("rounded") == Some(&"1") {
                NodeKind::RoundedRect
            } else {
                kind
            };
            let geom = c
                .children()
                .find(|n| tag(*n) == "mxGeometry")
                .context("missing geometry")?;
            ensure!(field(geom, "relative") != Some("1"), Refusal::Relative);
            let (dx, dy, layer) = parent_offset(c)?;
            let b = if let Some((b, _)) = fit {
                b
            } else {
                let mut b = bounds(geom)?;
                b.x += dx;
                b.y += dy;
                ensure!(
                    !group || crate::edit::validate_box(b).is_ok(),
                    Refusal::Sizeless
                );
                b
            };
            ensure!(
                b.x.is_finite() && b.y.is_finite() && b.x.abs() <= 100000. && b.y.abs() <= 100000.,
                Refusal::Far
            );
            ids.insert(cell_id(c).context("missing id")?, (next_id, b));
            let paint = |key: &str, opacity: &str, default: Color| {
                let rgba = st.get(key).and_then(|v| color(v)).unwrap_or(default);
                painted(rgba, st, opacity)
            };
            let number = |key: &str, default: f32| {
                st.get(key).map_or(Ok(default), |v| {
                    num(v).map_err(|error| too_large(v, error, Refusal::Unusual))
                })
            };
            keys.insert(key_offset(c), format!("n{next_id}"));
            let art = if product.is_some()
                && let Some(crate::embedded::Content::Svg(tree)) =
                    picture.as_ref().map(|p| &p.content)
            {
                let tree = tree.clone();
                picture = None;
                Some(tree)
            } else {
                None
            };
            let (mut label, runs) = content(cell_label(c), st.get("html") == Some(&"1"));
            if st.get("rosoomDimAuto") == Some(&"1") {
                label.clear();
            }
            let mut node = DiagramNode {
                html_edited: false,
                runs: crate::label::kept(runs),
                lost_formatting: false,
                local_position: None,
                id: next_id,
                kind,
                source_style: if icon.is_some()
                    || sign.is_some()
                    || product.is_some()
                    || picture.is_some()
                {
                    Default::default()
                } else {
                    let key = (raw, b.w.to_bits(), b.h.to_bits());
                    match outlines.entry(key) {
                        std::collections::hash_map::Entry::Occupied(e) => e.get().clone(),
                        std::collections::hash_map::Entry::Vacant(e) => e
                            .insert(crate::shapes::ShapeStyle::from(
                                if matches!(raw, "rounded=1;" | "rounded=0;" | "") {
                                    raw.to_owned()
                                } else if CellState::locks(raw) {
                                    // The writer locks it again.
                                    crate::edit::unlocked(&crate::shapes::retain(raw)?)
                                } else {
                                    crate::shapes::retain(raw)?
                                },
                            ))
                            .clone(),
                    }
                },
                html_label: if st.get("html") == Some(&"1") {
                    Some(cell_label(c).into())
                } else {
                    None
                },
                bounds: b,
                fit: fit.map(|(_, fit)| Box::new(fit)),
                rotation_deg: if group {
                    turn.unwrap_or(0.)
                } else if icon.is_some() || crate::cloud::embedded_logo(raw) {
                    0.
                } else {
                    number("rotation", 0.)?
                },
                label,
                rtl: direction(st),
                fill: (kind != NodeKind::TextBox && st.get("fillColor") != Some(&"none"))
                    .then(|| paint("fillColor", "fillOpacity", sheet::FILL)),
                stroke: paint(
                    if sign.is_some() && st.contains_key("rosoomStroke") {
                        "rosoomStroke"
                    } else {
                        "strokeColor"
                    },
                    "strokeOpacity",
                    if sign.is_some() {
                        crate::cloud::SIGN_INK
                    } else {
                        sheet::INK
                    },
                ),
                stroke_width: if group
                    || kind == NodeKind::TextBox
                    || st.get("strokeColor") == Some(&"none")
                {
                    0.
                } else {
                    number("strokeWidth", sheet::LINE_WIDTH)?
                },
                font_size: number("fontSize", sheet::SHAPE_TEXT)?,
                font_family: st.get("fontFamily").copied().unwrap_or_default().into(),
                text_color: paint("fontColor", "textOpacity", sheet::INK),
                plain_ink: st.get("fontColor").and_then(|v| color(v)).is_none(),
                halo: false,
                locked: false,
                state,
                group,
                group_id: None,
                cloud_style: (icon.is_some() || sign.is_some() || product.is_some()).then(|| {
                    if CellState::locks(raw) {
                        crate::edit::unlocked(raw).into()
                    } else {
                        raw.into()
                    }
                }),
                art,
                picture,
                frame: st
                    .get("rosoomFrame")
                    .filter(|_| !group)
                    .map(|v| *v == "1" || matches!(field(c, "collapsed"), Some("1" | "true"))),
                layer,
                data: crate::placeholders::data(c),
                subtitle_color: None,
                headline: match st.get("rosoomTitle") {
                    Some(v) => *v == "1",
                    None => st.get("fontStyle") == Some(&"1"),
                },
                radius: if !group && st.get("absoluteArcSize") == Some(&"1") {
                    Some(number("arcSize", 20.)?.max(0.) * 0.5)
                } else {
                    None
                },
            };
            if group {
                node.fill = None;
                node.stroke = [0; 4];
            }
            if fit.is_some() {
                // The origin that it has is that of the file.
                node.settle_at(b);
            }
            page.nodes.push(node);
            next_id += 1;
        }
        // The closest ancestor in the editor. The source overlay keeps what it
        // has not.
        let editable_parent = |c: Node| {
            let mut parent = field(c, "parent");
            for _ in 0..64 {
                let key = parent?;
                if let Some(&(id, _)) = ids.get(key) {
                    return Some(id);
                }
                parent = field(*indexed.get(key)?, "parent");
            }
            None
        };
        let positions: HashMap<_, _> = page
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        for c in cells.clone().filter(|c| field(*c, "vertex") == Some("1")) {
            if let Some(&(id, _)) = cell_id(c).and_then(|k| ids.get(k))
                && let Some(node) = positions.get(&id).and_then(|&i| page.nodes.get_mut(i))
            {
                node.group_id = editable_parent(c);
            }
        }
        for c in cells.filter(|c| field(*c, "edge") == Some("1")) {
            if attached(c).is_some() {
                simplified = true;
                continue;
            }
            let (st, _, _) = edge_style(field(c, "style").unwrap_or_default());
            let (dx, dy, layer) = parent_offset(c)?;
            simplified |= field(c, "parent")
                .and_then(|id| indexed.get(id))
                .is_some_and(|p| field(*p, "vertex") == Some("1"));
            let (edge_label_text, runs) = content(cell_label(c), st.get("html") == Some(&"1"));
            if !edge_label_text.trim().is_empty() {
                let hidden_stroke = st.get("strokeColor") == Some(&"none");
                let eff_text_op = opacity(&st, "textOpacity").unwrap_or(100.);
                let eff_stroke_op = opacity(&st, "strokeOpacity").unwrap_or(100.);
                let has_label_overrides = [
                    "labelPosition",
                    "verticalLabelPosition",
                    "align",
                    "verticalAlign",
                    "labelBackgroundColor",
                    "labelBorderColor",
                    "whiteSpace",
                    "overflow",
                ]
                .iter()
                .any(|k| st.contains_key(k))
                    || [
                        "spacing",
                        "spacingTop",
                        "spacingBottom",
                        "spacingLeft",
                        "spacingRight",
                    ]
                    .iter()
                    .any(|k| st.get(k).is_some_and(|v| num(v).ok() != Some(0.0)))
                    || (!hidden_stroke && (eff_text_op - eff_stroke_op).abs() > 0.5)
                    || c.children()
                        .find(|n| tag(*n) == "mxGeometry")
                        .is_some_and(|g| {
                            field(g, "width").is_some_and(|v| num(v).ok() != Some(120.0))
                                || field(g, "height").is_some_and(|v| num(v).ok() != Some(28.0))
                        });
                simplified |= has_label_overrides;
            }
            let point = |pt: Node| -> Result<_> {
                let x = dx + val(pt, "x", 0.)?;
                let y = dy + val(pt, "y", 0.)?;
                ensure!(
                    x.is_finite() && y.is_finite() && x.abs() <= 100000. && y.abs() <= 100000.,
                    Refusal::Far
                );
                Ok((x, y))
            };
            let endpoint = |key: &str, terminal: &str, x: &str, y: &str| -> Result<_> {
                if let Some(id) = field(c, key) {
                    let &(node, b) = ids.get(id).with_context(|| {
                        // A decoration retained in the source has no editable
                        // bounds where another connector could terminate.
                        if indexed.get(id).is_some_and(|end| attached(*end).is_some()) {
                            return Refusal::OnConnector;
                        }
                        Refusal::NoEnd
                    })?;
                    let port = if let (Some(rx), Some(ry)) = (st.get(x), st.get(y)) {
                        match (num(rx)?, num(ry)?) {
                            (0.5, 0.) => Port::North,
                            (0.5, 1.) => Port::South,
                            (0., 0.5) => Port::West,
                            (1., 0.5) => Port::East,
                            (0.5, 0.5) => Port::Center,
                            // draw.io permits ports outside a shape, for example on a lifeline.
                            (x, y)
                                if (x * b.w + b.x).abs() <= 100000.
                                    && (y * b.h + b.y).abs() <= 100000. =>
                            {
                                Port::Fraction(x.to_bits(), y.to_bits())
                            }
                            _ => bail!(Refusal::Far),
                        }
                    } else {
                        Port::Floating
                    };
                    Ok((Some((node, port)), None))
                } else {
                    let pt = c
                        .descendants()
                        .find(|n| field(*n, "as") == Some(terminal))
                        .context(Refusal::NoEnd)?;
                    Ok((None, Some(point(pt)?)))
                }
            };
            let (from_node, from_point) = endpoint("source", "sourcePoint", "exitX", "exitY")?;
            let (to_node, to_point) = endpoint("target", "targetPoint", "entryX", "entryY")?;
            let waypoints = c
                .descendants()
                .filter(|n| tag(*n) == "mxPoint" && field(*n, "as").is_none())
                .map(point)
                .collect::<Result<Vec<_>>>()?;
            let rounded = match st.get("rounded").copied() {
                Some("1") => Some(true),
                Some("0") => Some(false),
                _ => None,
            };
            let is_sleek = st.get("rosoomAutoCurve") == Some(&"1");
            let mut st_stroke = edge_stroke(&st);
            match st.get("rosoomAutoDot").copied() {
                Some("start") => {
                    st_stroke.start_arrow = false;
                    st_stroke.start_size = None;
                }
                Some("end") => {
                    st_stroke.end_arrow = false;
                    st_stroke.end_size = None;
                }
                Some("both") => {
                    st_stroke.start_arrow = false;
                    st_stroke.start_size = None;
                    st_stroke.end_arrow = false;
                    st_stroke.end_size = None;
                }
                _ => {}
            }
            st_stroke.sleek = is_sleek;
            if is_sleek {
                if let Some(sz) = st_stroke.end_size {
                    let expected =
                        crate::arrow::sleek_drawio_marker_size(&st_stroke, st_stroke.end_kind);
                    if (sz - expected).abs() <= 0.15 {
                        st_stroke.end_size = None;
                    }
                }
                if let Some(sz) = st_stroke.start_size {
                    let expected =
                        crate::arrow::sleek_drawio_marker_size(&st_stroke, st_stroke.start_kind);
                    if (sz - expected).abs() <= 0.15 {
                        st_stroke.start_size = None;
                    }
                }
            }
            let named = st.get("fontColor").and_then(|v| color(v));
            let label_color = painted(named.unwrap_or(sheet::INK), &st, "textOpacity");
            let font_size = st
                .get("fontSize")
                .and_then(|v| num(v).ok())
                .filter(|v| v.is_finite() && *v > 0.0 && *v <= 256.0)
                // Rosoom's own lines have always left their size out.
                .or((!is_sleek).then_some(sheet::LINE_TEXT));
            let raw = field(c, "style").unwrap_or_default();
            let fixes = ["Dx=", "Dy=", "Perimeter="].iter().any(|k| raw.contains(k));
            let fixing = |dx: &str, dy: &str, perimeter: &str| {
                if !fixes {
                    return crate::edit::Fixing::default();
                }
                read_fixing(&st, dx, dy, perimeter)
            };
            keys.insert(key_offset(c), format!("e{next_id}"));
            // Another program can bend the line and leave the key as it was.
            let auto_route = st
                .get("rosoomRoute")
                .is_some_and(|mark| crate::edit::is_route(mark, &waypoints))
                && st.get("edgeStyle") == Some(&"orthogonalEdgeStyle")
                && st.get("curved") != Some(&"1");
            let mut edge = DiagramEdge {
                runs: crate::label::kept(runs),
                lost_formatting: false,
                html_label: (st.get("html") == Some(&"1")).then(|| cell_label(c).into()),
                local_from: None,
                local_to: None,
                local_waypoints: None,
                along_curve: st.get("curveGeometry") == Some(&"1"),
                from_fixing: fixing("exitDx", "exitDy", "exitPerimeter"),
                to_fixing: fixing("entryDx", "entryDy", "entryPerimeter"),
                group_id: editable_parent(c),
                id: next_id,
                from_node,
                to_node,
                from_point,
                to_point,
                waypoints,
                label: edge_label_text,
                place: label_place(c).unwrap_or_default(),
                hang: hang_style(&st),
                labels: Vec::new(),
                rtl: direction(&st),
                label_color: Some(label_color),
                label_color_explicit: true,
                plain_ink: named.is_none(),
                halo: None,
                font_size,
                font_family: st.get("fontFamily").copied().unwrap_or_default().into(),
                font_style: st
                    .get("fontStyle")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                sleek: is_sleek,
                orthogonal: right_angled(&st),
                segment: st.get("edgeStyle") == Some(&"segmentEdgeStyle"),
                jetty: jetties(&st, &st_stroke),
                elbow_vertical: (st.get("edgeStyle") == Some(&"elbowEdgeStyle"))
                    .then_some(st.get("elbow") == Some(&"vertical")),
                entity: st.get("edgeStyle") == Some(&"entityRelationEdgeStyle")
                    && st.get("curved") != Some(&"1"),
                sequence: st.get("edgeStyle") == Some(&"sequenceEdgeStyle")
                    && st.get("curved") != Some(&"1"),
                stroke: st_stroke,
                layer,
                curved: st.get("curved") == Some(&"1"),
                rounded,
                auto_route,
                extra: spare_style(raw),
                locked: false,
                state: CellState {
                    fold: None,
                    ..cell_state(c, field(c, "style").unwrap_or_default())?
                },
                data: crate::placeholders::data(c),
            };
            if edge.curved
                && let Some(mark) = st.get(crate::edit::DETOUR_MARK)
                && let pins = st.get(crate::edit::DETOUR_PINS).copied()
                && let Some(bends) = crate::edit::pins_of(mark, pins, &edge.waypoints)
            {
                // The rest of the points went around other shapes, and does so
                // again from here.
                edge.waypoints = bends;
            }
            let mark = st.get(crate::edit::CURVE_MARK).copied();
            if (is_sleek || mark.is_some()) && edge.curved && edge.waypoints.len() == 2 {
                // Rosoom wrote these two points for a curve it shapes itself,
                // unless another program has moved them since.
                let mut free = edge.clone();
                free.waypoints.clear();
                let met =
                    crate::edit::ends(&free, |id| positions.get(&id).map(|&i| &page.nodes[i]));
                let ways = crate::edit::ways(met, |id| positions.get(&id).map(|&i| &page.nodes[i]));
                if let (Some(a), Some(b)) = (
                    met[0].map(|e| e.at).or(free.from_point),
                    met[1].map(|e| e.at).or(free.to_point),
                ) && crate::edit::own_curve(mark, &edge.waypoints, a, b, ways)
                {
                    edge = free;
                }
            }
            next_id += 1;
            for (cell, mut label) in cell_id(c)
                .and_then(|id| captions.remove(id))
                .unwrap_or_default()
            {
                label.id = next_id;
                keys.insert(key_offset(cell), format!("l{next_id}"));
                next_id += 1;
                edge.labels.push(label);
            }
            page.edges.push(edge);
        }
        page.relock();
        // Rosoom shapes some curves itself, so their bends are not in the page.
        page.fit_groups();
        // Charge expanded geometry before retaining the page or decompressing
        // another. Drop the temporary scene immediately.
        simplified |= !captions.is_empty();
        let mut cost = scene_cost(&page.lower_unsettled(None, None)?.items);
        if cost > remaining && page.edges.iter().any(|e| !e.labels.is_empty()) {
            // Too much to show. The labels stay in the file, out of sight.
            page.edges.iter_mut().for_each(|e| e.labels.clear());
            keys.retain(|_, key| !key.starts_with('l'));
            simplified = true;
            cost = scene_cost(&page.lower_unsettled(None, None)?.items);
        }
        remaining = remaining.checked_sub(cost).context(Refusal::Large)?;
        page.origin = crate::preserve::Origin::capture(
            m,
            diagrams.next(),
            namespaces.clone(),
            crate::write::canonical_page(&page, pages.len(), Purpose::Opened)?,
            keys,
        )?;
        pages.push(page);
        Ok(())
    })
    .map_err(|error| match tag(doc.root_element()) {
        "mxfile" | "mxGraphModel" => Refusal::given(error),
        // Another kind of file, which can only be shown.
        _ => error,
    })?;
    Ok((pages, simplified))
}

#[test]
fn groups_accept_every_legacy_style_and_size() {
    use crate::edit::DiagramSession;
    let mut seed = 0xace5_u32;
    let values = [
        "0",
        "-1",
        "0.00000001",
        "1",
        "150",
        "5000000",
        "NaN",
        "oops",
        "99999999999",
        "",
    ];
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        values[(seed as usize >> 8) % values.len()]
    };
    let mut checked = 0;
    for i in 0..256 {
        let (w, h) = if i % 3 == 0 {
            ("150", "150")
        } else {
            (next(), next())
        };
        let attrs = if i == 0 {
            "fontSize=0;".to_owned()
        } else {
            format!(
                "fontSize={};fontStyle={};strokeWidth={};rounded=1;absoluteArcSize=1;arcSize={};html={};opacity={};labelPosition={};",
                next(),
                next(),
                next(),
                next(),
                next(),
                next(),
                next()
            )
        };
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="g" parent="1" style="group;{attrs}" vertex="1"><mxGeometry x="10" y="20" width="{w}" height="{h}" as="geometry"/></mxCell><mxCell id="child" parent="g" vertex="1" value="A"><mxGeometry x="30" y="15" width="60" height="40" as="geometry"/></mxCell></root></mxGraphModel>"#
        );
        if let Ok((legacy, _)) = editable_groups(xml.as_bytes(), false, &USUAL) {
            checked += 1;
            let current = DiagramSession::from_drawio(xml.as_bytes())
                .unwrap_or_else(|e| panic!("{xml}: {e}"));
            let page = &current.pages()[0];
            let child = page.nodes.iter().find(|n| n.label == "A").unwrap();
            assert_eq!(child.bounds, legacy[0].nodes[0].bounds);
            if i % 3 == 0 {
                assert!(page.nodes.iter().any(|n| n.group));
            }
        }
    }
    assert!(checked >= 200);
}

#[test]
fn hundreds_of_tables_visit_each_child_once() {
    fn visits(n: usize) -> usize {
        let mut xml =
            String::from("<mxGraphModel><root><mxCell id='0'/><mxCell id='1' parent='0'/>");
        for i in 0..n {
            for (id, parent, style) in [
                (
                    format!("t{i}"),
                    "1".into(),
                    "shape=table;childLayout=tableLayout;rowLines=1;columnLines=1;",
                ),
                (format!("r{i}"), format!("t{i}"), "shape=tableRow;"),
                (format!("a{i}"), format!("r{i}"), ""),
                (format!("b{i}"), format!("r{i}"), ""),
            ] {
                xml.push_str(&format!("<mxCell id='{id}' parent='{parent}' style='{style}' vertex='1'><mxGeometry width='40' height='20' as='geometry'/></mxCell>"));
            }
        }
        xml.push_str("</root></mxGraphModel>");
        TABLE_VISITS.set(0);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        load(
            &mut Document::default(),
            doc.root_element(),
            &Default::default(),
        )
        .unwrap();
        TABLE_VISITS.get()
    }
    assert_eq!(visits(200), 600);
    assert_eq!(visits(400), 1200);
}

#[cfg(test)]
mod containers {
    use super::*;
    use std::io::Write;
    #[test]
    fn all_png_text_forms_preserve_literal_percent_escapes() -> Result<()> {
        let raw = "<mxfile>%20 أهلا</mxfile>";
        for data in [raw.to_owned(), crate::picture::png_metadata(raw)] {
            let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
            encoder.write_all(data.as_bytes())?;
            let compressed = encoder.finish()?;
            for (kind, body) in [
                (b"tEXt", data.as_bytes().to_vec()),
                (b"zTXt", [&[0][..], &compressed].concat()),
                (b"iTXt", [&[0, 0, 0, 0][..], data.as_bytes()].concat()),
                (b"iTXt", [&[1, 0, 0, 0][..], &compressed].concat()),
            ] {
                let chunk = [kind.as_slice(), b"mxfile\0", &body].concat();
                let bytes = [
                    b"\x89PNG\r\n\x1a\n".as_slice(),
                    &((chunk.len() - 4) as u32).to_be_bytes(),
                    &chunk,
                    &crc32fast::hash(&chunk).to_be_bytes(),
                ]
                .concat();
                assert_eq!(png(&bytes)?, raw);
            }
        }
        Ok(())
    }
}
