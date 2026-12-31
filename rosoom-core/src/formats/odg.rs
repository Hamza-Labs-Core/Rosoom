// SPDX-License-Identifier: MPL-2.0
//! Editable OpenDocument Drawing (`.odg`) importer (`Closes #116`).
//!
//! Converts ODG pages, master page layouts, layers, styles (including parent
//! style inheritance, gradients, dashes, and markers), shapes, groups,
//! port-attached connectors, embedded images, hyperlinks, and bilingual/RTL
//! text into an editable [`DiagramSession`] while recording any unsupported
//! ODF constructs honestly in [`Unshown`].
use super::office::{Package, Unread};
use super::*;
use crate::edit::DiagramSession;
use crate::shapes::outline;
use crate::write::escape_xml_attr;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

const MAX_ODG_PAGES: usize = 64;
const MAX_ODG_CELLS: usize = 20_000;
const MAX_ODG_DEPTH: usize = 32;
const MAX_STYLE_HOPS: usize = 16;
const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;
const MAX_UNSHOWN: usize = 512;
/// A shape takes several elements here where draw.io has one cell.
const MAX_ODF_NODES: u32 = 600_000;

#[derive(Clone, Debug, Default)]
struct OdgGradient {
    start: Option<Color>,
    end: Option<Color>,
    angle_deg: f32,
    radial: bool,
}

#[derive(Clone, Debug)]
struct PageLayout {
    width: f32,
    height: f32,
    background: Option<Color>,
}

#[derive(Clone, Debug, Default)]
struct MasterPage {
    layout: Option<String>,
    style: Option<String>,
}

#[derive(Clone, Debug)]
struct OdgLayer {
    name: String,
    visible: bool,
    locked: bool,
}

#[derive(Clone, Debug, Default)]
struct RawStyle {
    parent: Option<String>,
    is_default: bool,
    fill_mode: Option<String>,
    fill_color: Option<Color>,
    fill_gradient: Option<String>,
    fill_opacity: Option<f32>,
    stroke_mode: Option<String>,
    stroke_dash: Option<String>,
    stroke_color: Option<Color>,
    stroke_width: Option<f32>,
    stroke_opacity: Option<f32>,
    marker_start: Option<String>,
    marker_end: Option<String>,
    shadow: Option<bool>,
    h_align: Option<String>,
    v_align: Option<String>,
    text_align: Option<String>,
    writing_mode: Option<String>,
    font_color: Option<Color>,
    font_size: Option<f32>,
    font_family: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
}

#[derive(Clone, Debug, Default)]
struct ResolvedStyle {
    fill_mode: Option<String>,
    fill_color: Option<Color>,
    fill_gradient: Option<String>,
    fill_opacity: Option<f32>,
    stroke_mode: Option<String>,
    stroke_dash: Option<String>,
    stroke_color: Option<Color>,
    stroke_width: Option<f32>,
    stroke_opacity: Option<f32>,
    marker_start: Option<String>,
    marker_end: Option<String>,
    shadow: bool,
    h_align: Option<String>,
    v_align: Option<String>,
    text_align: Option<String>,
    rtl: Option<bool>,
    font_color: Option<Color>,
    font_size: Option<f32>,
    font_family: Option<String>,
    bold: bool,
    italic: bool,
    underline: bool,
}

#[derive(Default)]
struct OdgCatalog {
    gradients: HashMap<String, OdgGradient>,
    /// Lengths in page pixels, or none where the file leaves them open.
    dashes: HashMap<String, Vec<f32>>,
    markers: HashMap<String, &'static str>,
    layouts: HashMap<String, PageLayout>,
    masters: HashMap<String, MasterPage>,
    layers: Vec<OdgLayer>,
    styles: HashMap<(String, String), RawStyle>,
    named_styles: HashMap<String, RawStyle>,
    defaults: HashMap<String, RawStyle>,
    font_decls: HashMap<String, String>,
}

impl OdgCatalog {
    fn ingest(&mut self, root: Node) {
        for n in root.descendants().filter(Node::is_element) {
            match tag(n) {
                "font-face" => {
                    if let (Some(name), Some(family)) = (
                        field(n, "name"),
                        field(n, "font-family").or_else(|| field(n, "name")),
                    ) {
                        let clean = family.trim_matches(['\'', '"']).to_owned();
                        if !clean.is_empty() {
                            self.font_decls.insert(name.to_owned(), clean);
                        }
                    }
                }
                "gradient" => {
                    if let Some(name) = field(n, "name") {
                        let angle = field(n, "angle").map_or(0., parse_odg_angle);
                        let radial = matches!(
                            field(n, "style"),
                            Some("radial" | "ellipsoid" | "square" | "rectangular")
                        );
                        self.gradients.insert(
                            name.to_owned(),
                            OdgGradient {
                                start: field(n, "start-color").and_then(color),
                                end: field(n, "end-color").and_then(color),
                                angle_deg: angle,
                                radial,
                            },
                        );
                    }
                }
                "stroke-dash" => {
                    if let Some(name) = field(n, "name") {
                        self.dashes.insert(name.to_owned(), parse_dash(n));
                    }
                }
                "marker" => {
                    if let Some(name) = field(n, "name") {
                        self.markers.insert(name.to_owned(), classify_marker(name));
                    }
                }
                "page-layout" => {
                    if let Some(name) = field(n, "name")
                        && let Some(props) =
                            n.children().find(|c| tag(*c) == "page-layout-properties")
                    {
                        let w = field(props, "page-width")
                            .and_then(|v| num(v).ok())
                            .unwrap_or(794.)
                            .clamp(1., crate::edit::MAX_COORD);
                        let h = field(props, "page-height")
                            .and_then(|v| num(v).ok())
                            .unwrap_or(1123.)
                            .clamp(1., crate::edit::MAX_COORD);
                        let bg = field(props, "background-color").and_then(color);
                        self.layouts.insert(
                            name.to_owned(),
                            PageLayout {
                                width: w,
                                height: h,
                                background: bg,
                            },
                        );
                    }
                }
                "master-page" => {
                    if let Some(name) = field(n, "name") {
                        self.masters.insert(
                            name.to_owned(),
                            MasterPage {
                                layout: field(n, "page-layout-name").map(str::to_owned),
                                style: field(n, "style-name").map(str::to_owned),
                            },
                        );
                    }
                }
                "layer" if n.parent_element().is_some_and(|p| tag(p) == "layer-set") => {
                    if let Some(name) = field(n, "name")
                        && !name.is_empty()
                        && self.layers.len() < 256
                        && !self.layers.iter().any(|l| l.name == name)
                    {
                        let visible = field(n, "display") != Some("none");
                        let locked = matches!(field(n, "protected"), Some("true" | "1"));
                        self.layers.push(OdgLayer {
                            name: truncate_utf8(name, 128),
                            visible,
                            locked,
                        });
                    }
                }
                "default-style" => {
                    if let Some(family) = field(n, "family") {
                        let raw = parse_raw_style(n, true, &self.font_decls);
                        self.defaults.insert(family.to_owned(), raw);
                    }
                }
                "style" => {
                    if let Some(name) = field(n, "name") {
                        let family = field(n, "family").unwrap_or("graphic").to_owned();
                        let raw = parse_raw_style(n, false, &self.font_decls);
                        self.named_styles.insert(name.to_owned(), raw.clone());
                        self.styles.insert((family, name.to_owned()), raw);
                    }
                }
                _ => {}
            }
        }
    }

    fn resolve(&self, family: &str, name: Option<&str>) -> ResolvedStyle {
        let mut chain: Vec<&RawStyle> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut cur = name;
        for _ in 0..MAX_STYLE_HOPS {
            let Some(style_name) = cur.filter(|s| !s.is_empty()) else {
                break;
            };
            if !seen.insert(style_name) {
                break;
            }
            let found = self
                .styles
                .get(&(family.to_owned(), style_name.to_owned()))
                .or_else(|| self.named_styles.get(style_name));
            let Some(raw) = found else {
                break;
            };
            chain.push(raw);
            cur = raw.parent.as_deref();
        }
        if let Some(def) = self.defaults.get(family) {
            chain.push(def);
        }

        let mut out = ResolvedStyle::default();
        for raw in chain.into_iter().rev() {
            if let Some(v) = &raw.fill_mode {
                out.fill_mode = Some(v.clone());
            }
            if let Some(v) = raw.fill_color {
                out.fill_color = Some(v);
            }
            if let Some(v) = &raw.fill_gradient {
                out.fill_gradient = Some(v.clone());
            }
            if let Some(v) = raw.fill_opacity {
                out.fill_opacity = Some(v);
            }
            if let Some(v) = &raw.stroke_mode {
                out.stroke_mode = Some(v.clone());
            }
            if let Some(v) = &raw.stroke_dash {
                out.stroke_dash = Some(v.clone());
            }
            if let Some(v) = raw.stroke_color {
                out.stroke_color = Some(v);
            }
            if let Some(v) = raw.stroke_width {
                out.stroke_width = Some(v);
            }
            if let Some(v) = raw.stroke_opacity {
                out.stroke_opacity = Some(v);
            }
            if let Some(v) = &raw.marker_start {
                out.marker_start = Some(v.clone());
            }
            if let Some(v) = &raw.marker_end {
                out.marker_end = Some(v.clone());
            }
            if let Some(v) = raw.shadow {
                out.shadow = v;
            }
            if let Some(v) = &raw.h_align {
                out.h_align = Some(v.clone());
            }
            if let Some(v) = &raw.v_align {
                out.v_align = Some(v.clone());
            }
            if let Some(v) = &raw.text_align {
                out.text_align = Some(v.clone());
            }
            if !raw.is_default
                && let Some(wm) = raw.writing_mode.as_deref()
            {
                match wm {
                    "rl-tb" | "rl" | "tb-rl" => out.rtl = Some(true),
                    "lr-tb" | "lr" => out.rtl = Some(false),
                    _ => {}
                }
            }
            if let Some(v) = raw.font_color {
                out.font_color = Some(v);
            }
            if let Some(v) = raw.font_size {
                out.font_size = Some(v);
            }
            if let Some(v) = &raw.font_family {
                out.font_family = Some(v.clone());
            }
            if let Some(v) = raw.bold {
                out.bold = v;
            }
            if let Some(v) = raw.italic {
                out.italic = v;
            }
            if let Some(v) = raw.underline {
                out.underline = v;
            }
        }
        out
    }
}

fn parse_raw_style(node: Node, is_default: bool, font_decls: &HashMap<String, String>) -> RawStyle {
    let mut raw = RawStyle {
        parent: field(node, "parent-style-name").map(str::to_owned),
        is_default,
        ..Default::default()
    };
    for child in node.children().filter(Node::is_element) {
        match tag(child) {
            "graphic-properties" | "drawing-page-properties" => {
                raw.fill_mode = field(child, "fill").map(str::to_owned).or(raw.fill_mode);
                raw.fill_color = field(child, "fill-color")
                    .and_then(color)
                    .or(raw.fill_color);
                raw.fill_gradient = field(child, "fill-gradient-name")
                    .map(str::to_owned)
                    .or(raw.fill_gradient);
                raw.fill_opacity = field(child, "opacity")
                    .and_then(parse_percent)
                    .or(raw.fill_opacity);
                raw.stroke_mode = field(child, "stroke")
                    .map(str::to_owned)
                    .or(raw.stroke_mode);
                raw.stroke_dash = field(child, "stroke-dash")
                    .map(str::to_owned)
                    .or(raw.stroke_dash);
                raw.stroke_color = field(child, "stroke-color")
                    .and_then(color)
                    .or(raw.stroke_color);
                raw.stroke_width = field(child, "stroke-width")
                    .and_then(|v| num(v).ok())
                    .map(|w| w.clamp(0., 64.))
                    .or(raw.stroke_width);
                raw.stroke_opacity = field(child, "stroke-opacity")
                    .and_then(parse_percent)
                    .or(raw.stroke_opacity);
                raw.marker_start = field(child, "marker-start")
                    .map(str::to_owned)
                    .or(raw.marker_start);
                raw.marker_end = field(child, "marker-end")
                    .map(str::to_owned)
                    .or(raw.marker_end);
                if let Some(sh) = field(child, "shadow") {
                    raw.shadow = Some(sh == "visible");
                }
                raw.h_align = field(child, "textarea-horizontal-align")
                    .map(str::to_owned)
                    .or(raw.h_align);
                raw.v_align = field(child, "textarea-vertical-align")
                    .map(str::to_owned)
                    .or(raw.v_align);
            }
            "paragraph-properties" => {
                raw.text_align = field(child, "text-align")
                    .map(str::to_owned)
                    .or(raw.text_align);
                raw.writing_mode = field(child, "writing-mode")
                    .map(str::to_owned)
                    .or(raw.writing_mode);
            }
            "text-properties" => {
                raw.font_color = field(child, "color").and_then(color).or(raw.font_color);
                raw.font_size = field(child, "font-size")
                    .filter(|v| !v.ends_with('%'))
                    .and_then(|v| num(v).ok())
                    .map(|s| s.clamp(1., 256.))
                    .or(raw.font_size);
                let family = field(child, "font-family")
                    .or_else(|| field(child, "font-family-complex"))
                    .map(|f| f.trim_matches(['\'', '"']).to_owned())
                    .or_else(|| {
                        field(child, "font-name")
                            .or_else(|| field(child, "font-name-complex"))
                            .and_then(|n| font_decls.get(n).cloned().or_else(|| Some(n.to_owned())))
                    });
                if let Some(fam) = family.filter(|f| !f.is_empty()) {
                    raw.font_family = Some(fam);
                }
                if let Some(w) = field(child, "font-weight") {
                    raw.bold = Some(w == "bold" || w.parse::<u16>().is_ok_and(|n| n >= 600));
                }
                if let Some(st) = field(child, "font-style") {
                    raw.italic = Some(matches!(st, "italic" | "oblique"));
                }
                if let Some(u) = field(child, "text-underline-style") {
                    raw.underline = Some(u != "none" && !u.is_empty());
                }
            }
            _ => {}
        }
    }
    raw
}

fn parse_percent(v: &str) -> Option<f32> {
    let v = v.trim();
    if let Some(pct) = v.strip_suffix('%') {
        let n = pct.trim().parse::<f32>().ok()?;
        n.is_finite().then(|| n.clamp(0., 100.))
    } else {
        let n = v.parse::<f32>().ok()?;
        n.is_finite().then(|| (n * 100.).clamp(0., 100.))
    }
}

fn parse_odg_angle(v: &str) -> f32 {
    let v = v.trim();
    if let Some(d) = v.strip_suffix("deg") {
        d.trim().parse::<f32>().unwrap_or(0.)
    } else if let Some(g) = v.strip_suffix("grad") {
        g.trim().parse::<f32>().unwrap_or(0.) * 0.9
    } else if let Some(r) = v.strip_suffix("rad") {
        r.trim().parse::<f32>().unwrap_or(0.).to_degrees()
    } else {
        // ODF unitless gradient angle is in 1/10th of a degree.
        v.parse::<f32>().unwrap_or(0.) * 0.1
    }
}

/// The dots, dashes and gaps of a line, if the file gives their lengths.
fn parse_dash(n: Node) -> Vec<f32> {
    let length = |key: &str| {
        field(n, key)
            .filter(|v| !v.ends_with('%'))
            .and_then(|v| num(v).ok())
            .filter(|v| (0.05..=1000.).contains(v))
    };
    let count = |key: &str| {
        let count = field(n, key).and_then(|v| v.parse::<usize>().ok());
        count.unwrap_or(0).min(4)
    };
    let Some(gap) = length("distance") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (dots, long) in [("dots1", "dots1-length"), ("dots2", "dots2-length")] {
        for _ in 0..count(dots) {
            let Some(length) = length(long) else {
                return Vec::new();
            };
            out.extend([length, gap]);
        }
    }
    out
}

/// The arrowheads that Rosoom writes, by the names draw.io has for them.
const OWN_MARKERS: [&str; 25] = [
    "open",
    "openThin",
    "diamond",
    "diamondThin",
    "oval",
    "circle",
    "classic",
    "classicThin",
    "block",
    "blockThin",
    "async",
    "openAsync",
    "doubleBlock",
    "ERone",
    "ERmandOne",
    "ERmany",
    "ERoneToMany",
    "ERzeroToOne",
    "ERzeroToMany",
    "cross",
    "dash",
    "circlePlus",
    "halfCircle",
    "box",
    "baseDash",
];

fn classify_marker(name: &str) -> &'static str {
    if let Some(own) = name.strip_prefix("Rosoom-") {
        let own = own.strip_suffix("-hollow").unwrap_or(own);
        if let Some(known) = OWN_MARKERS.iter().find(|k| **k == own) {
            return known;
        }
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("diamond") {
        "diamond"
    } else if lower.contains("circle") || lower.contains("oval") || lower.contains("dot") {
        "oval"
    } else if lower.contains("line") || lower.contains("open") {
        "open"
    } else if lower.contains("square") || lower.contains("box") {
        "box"
    } else if lower.contains("dimension") || lower.contains("dash") {
        "dash"
    } else if lower.contains("double") {
        "doubleBlock"
    } else {
        "block"
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    s[..s.floor_char_boundary(max_bytes)].to_owned()
}

fn attr(out: &mut String, key: &str, value: &str) {
    out.push(' ');
    out.push_str(key);
    out.push_str("=\"");
    escape_xml_attr(value, out);
    out.push('"');
}

fn hex_rgb(c: Color) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

#[derive(Clone, Copy)]
struct LocalTransform {
    matrix: Transform,
    rotation_deg: f32,
    skewed: bool,
}

impl LocalTransform {
    fn identity() -> Self {
        Self {
            matrix: Transform::identity(),
            rotation_deg: 0.,
            skewed: false,
        }
    }
}

/// An angle of a transform in radians. That is also what programs mean by a
/// number without a unit.
fn angle(v: &str) -> Result<f32> {
    use std::f32::consts::PI;
    let v = v.trim();
    // "grad" has "rad" at its end.
    let (number, unit) = [("deg", PI / 180.), ("grad", PI / 200.), ("rad", 1.)]
        .into_iter()
        .find_map(|(name, unit)| v.strip_suffix(name).map(|v| (v, unit)))
        .unwrap_or((v, 1.));
    let a = number.trim().parse::<f32>()? * unit;
    ensure!(a.is_finite() && a.abs() <= 100000., "invalid angle");
    Ok(a)
}

fn parse_element_transform(n: Node, outer: LocalTransform) -> Result<LocalTransform> {
    let Some(spec) = field(n, "transform") else {
        return Ok(outer);
    };
    let mut t = Transform::identity();
    let mut rot_deg = 0.0_f32;
    let mut skewed = false;
    for cmd in spec.split(')') {
        let Some((op, args)) = cmd.split_once('(') else {
            continue;
        };
        let op = op.trim();
        let turns = matches!(op, "rotate" | "skewX" | "skewY");
        let vals = args
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(if turns { angle } else { num })
            .collect::<Result<Vec<_>>>()?;
        let step = match (op, vals.as_slice()) {
            ("rotate", [r]) => {
                // The angles of a file run against the clock, those of a skew
                // as well. LibreOffice reads and writes them so.
                let deg = -r.to_degrees();
                rot_deg += deg;
                Transform::from_rotate(deg)
            }
            ("translate", [x, y]) => Transform::from_translate(*x, *y),
            ("translate", [x]) => Transform::from_translate(*x, 0.),
            ("scale", [x, y]) => Transform::from_scale(*x, *y),
            ("scale", [x]) => Transform::from_scale(*x, *x),
            ("skewX", [a]) => {
                if a.abs() > 1e-4 {
                    skewed = true;
                }
                Transform::from_skew((-a).tan(), 0.)
            }
            ("skewY", [a]) => {
                if a.abs() > 1e-4 {
                    skewed = true;
                }
                Transform::from_skew(0., (-a).tan())
            }
            ("matrix", [a, b, c, d, x, y]) => {
                // Detect shear when columns are not orthogonal.
                if (a * c + b * d).abs() > 1e-3 {
                    skewed = true;
                } else {
                    rot_deg += b.atan2(*a).to_degrees();
                }
                Transform::from_row(*a, *b, *c, *d, *x, *y)
            }
            _ => continue,
        };
        t = step.pre_concat(t);
    }
    let combined = outer.matrix.pre_concat(t);
    ensure!(
        combined.is_valid()
            && max_scale(combined) <= 10000.
            && combined.tx.abs() <= 100000.
            && combined.ty.abs() <= 100000.,
        "ODF transform out of bounds"
    );
    Ok(LocalTransform {
        matrix: combined,
        rotation_deg: (outer.rotation_deg + rot_deg).rem_euclid(360.),
        skewed: outer.skewed || skewed,
    })
}

fn map_point(t: Transform, (x, y): (f32, f32)) -> (f32, f32) {
    let mut pt = usvg::tiny_skia_path::Point::from_xy(x, y);
    t.map_point(&mut pt);
    (
        pt.x.clamp(-crate::edit::MAX_COORD, crate::edit::MAX_COORD),
        pt.y.clamp(-crate::edit::MAX_COORD, crate::edit::MAX_COORD),
    )
}

fn place_box(local: Box2, tf: LocalTransform) -> (Box2, f32) {
    if tf.matrix.is_identity() {
        return (local, 0.);
    }
    // Map the shape center and preserve unrotated width/height scaled by matrix axes,
    // letting draw.io `rotation` rotate around the center cleanly!
    let center = map_point(tf.matrix, local.center());
    let sx = tf.matrix.sx.hypot(tf.matrix.ky).max(0.01);
    let sy = tf.matrix.kx.hypot(tf.matrix.sy).max(0.01);
    let (w, h) = (local.w * sx, local.h * sy);
    let rot = if tf.rotation_deg.abs() < 0.05 || (tf.rotation_deg - 360.).abs() < 0.05 {
        0.
    } else {
        tf.rotation_deg
    };
    (Box2::new(center.0 - w * 0.5, center.1 - h * 0.5, w, h), rot)
}

/// A shape that leans: how, and which way it is turned besides.
#[derive(Clone, Copy)]
struct Leaning {
    lean: outline::Lean,
    turn: f32,
}

/// What a skew does to a shape with an outline. A transform is a turn after a
/// lean to the side, whatever steps it was written in.
fn leaning(n: Node, local: Box2, tf: LocalTransform) -> Option<Leaning> {
    let drawn = matches!(
        tag(n),
        "rect" | "ellipse" | "circle" | "custom-shape" | "polygon" | "regular-polygon" | "path"
    );
    if !tf.skewed || !drawn {
        return None;
    }
    let m = tf.matrix;
    let turn = m.ky.atan2(m.sx);
    let (sin, cos) = turn.sin_cos();
    let wide = m.sx.hypot(m.ky);
    let (over, tall) = (cos * m.kx + sin * m.sy, cos * m.sy - sin * m.kx);
    let size = (local.w * wide, local.h * tall.abs());
    if size.0 < 0.01 || size.1 < 0.01 {
        return None;
    }
    Some(Leaning {
        lean: outline::Lean {
            size,
            shift: over / tall * size.1,
            mirror: tall < 0.,
        },
        turn: turn.to_degrees().rem_euclid(360.),
    })
}

/// `place_box` for any shape. One that leans gets the box around all of it.
fn place_shape(n: Node, local: Box2, tf: LocalTransform) -> (Box2, f32) {
    let Some(Leaning { lean, turn }) = leaning(n, local, tf) else {
        return place_box(local, tf);
    };
    let (x, y) = map_point(tf.matrix, local.center());
    let (w, h) = (lean.size.0 + lean.shift.abs(), lean.size.1);
    let turn = if turn.min(360. - turn) < 0.05 {
        0.
    } else {
        turn
    };
    (Box2::new(x - w * 0.5, y - h * 0.5, w, h), turn)
}

struct ExtractedText {
    text: String,
    style: ResolvedStyle,
}

struct ParaState {
    start: usize,
    trailing_pretty_space: bool,
}

struct TextCollector<'a> {
    out: String,
    eff: ResolvedStyle,
    applied_para: bool,
    applied_span: bool,
    seen_para: bool,
    para: Option<ParaState>,
    catalog: &'a OdgCatalog,
}

impl TextCollector<'_> {
    fn push_text(&mut self, raw: &str) {
        let Some(p) = self.para.as_mut() else {
            return;
        };
        if raw.is_empty() {
            return;
        }
        if !raw.contains(['\n', '\r']) {
            let room = crate::edit::MAX_LABEL_BYTES.saturating_sub(self.out.len());
            let slice = &raw[..raw.floor_char_boundary(room)];
            if !slice.is_empty() {
                self.out.push_str(slice);
                p.trailing_pretty_space = false;
            }
            return;
        }
        // Multi-line pretty-printed XML inside `<text:p>` / `<text:h>` (ODF 1.2 §6.1.2):
        // collapse ASCII whitespace runs into a single space while stripping paragraph-edge
        // indentation.
        let mut pending_space = false;
        for ch in raw.chars() {
            if self.out.len() >= crate::edit::MAX_LABEL_BYTES {
                break;
            }
            if matches!(ch, ' ' | '\t' | '\r' | '\n') {
                pending_space = true;
            } else {
                if pending_space
                    && self.out.len() > p.start
                    && !self.out.ends_with([' ', '\t', '\n'])
                {
                    self.out.push(' ');
                    p.trailing_pretty_space = true;
                    if self.out.len() >= crate::edit::MAX_LABEL_BYTES {
                        break;
                    }
                }
                pending_space = false;
                if self.out.len() + ch.len_utf8() <= crate::edit::MAX_LABEL_BYTES {
                    self.out.push(ch);
                    p.trailing_pretty_space = false;
                } else {
                    break;
                }
            }
        }
        if pending_space
            && self.out.len() > p.start
            && !self.out.ends_with([' ', '\t', '\n'])
            && self.out.len() < crate::edit::MAX_LABEL_BYTES
        {
            self.out.push(' ');
            p.trailing_pretty_space = true;
        }
    }

    fn walk(&mut self, n: Node) {
        for c in n.children() {
            if self.out.len() >= crate::edit::MAX_LABEL_BYTES {
                break;
            }
            if c.is_text() {
                if let Some(t) = c.text() {
                    self.push_text(t);
                }
                continue;
            }
            if !c.is_element() {
                continue;
            }
            match tag(c) {
                "p" | "h" => {
                    if let Some(outer) = self.para.as_mut()
                        && outer.trailing_pretty_space
                        && self.out.ends_with(' ')
                    {
                        self.out.pop();
                        outer.trailing_pretty_space = false;
                    }
                    if self.seen_para && self.out.len() < crate::edit::MAX_LABEL_BYTES {
                        self.out.push('\n');
                    }
                    self.seen_para = true;
                    if !self.applied_para
                        && let Some(sname) = field(c, "style-name")
                    {
                        let pstyle = self.catalog.resolve("paragraph", Some(sname));
                        merge_text_props(&mut self.eff, &pstyle);
                        self.applied_para = true;
                    }
                    let saved = self.para.replace(ParaState {
                        start: self.out.len(),
                        trailing_pretty_space: false,
                    });
                    self.walk(c);
                    if let Some(finished) = self.para.take()
                        && finished.trailing_pretty_space
                        && self.out.ends_with(' ')
                    {
                        self.out.pop();
                    }
                    self.para = saved;
                }
                "span" | "a" => {
                    if !self.applied_span
                        && let Some(sname) = field(c, "style-name")
                    {
                        let tstyle = self.catalog.resolve("text", Some(sname));
                        merge_text_props(&mut self.eff, &tstyle);
                        self.applied_span = true;
                    }
                    self.walk(c);
                }
                "line-break" | "br" => {
                    if let Some(p) = self.para.as_mut() {
                        if p.trailing_pretty_space && self.out.ends_with(' ') {
                            self.out.pop();
                        }
                        p.trailing_pretty_space = false;
                        if self.out.len() < crate::edit::MAX_LABEL_BYTES {
                            self.out.push('\n');
                        }
                    }
                }
                "tab" => {
                    if let Some(p) = self.para.as_mut() {
                        p.trailing_pretty_space = false;
                        if self.out.len() < crate::edit::MAX_LABEL_BYTES {
                            self.out.push('\t');
                        }
                    }
                }
                "s" => {
                    if let Some(p) = self.para.as_mut() {
                        p.trailing_pretty_space = false;
                        let count = field(c, "c")
                            .and_then(|v| v.parse::<usize>().ok())
                            .unwrap_or(1)
                            .min(64);
                        for _ in 0..count {
                            if self.out.len() >= crate::edit::MAX_LABEL_BYTES {
                                break;
                            }
                            self.out.push(' ');
                        }
                    }
                }
                "list" | "list-item" | "table" | "table-row" | "table-cell" => {
                    let saved = self.para.take();
                    self.walk(c);
                    self.para = saved;
                }
                // Skip non-label subtrees such as enhanced-geometry, glue-point, title/desc metadata.
                "enhanced-geometry" | "glue-point" | "title" | "desc" | "image" | "object"
                | "object-ole" | "applet" | "plugin" | "contour-polygon" | "contour-path" => {}
                _ => {
                    self.walk(c);
                }
            }
        }
    }
}

fn extract_text(node: Node, base_style: &ResolvedStyle, catalog: &OdgCatalog) -> ExtractedText {
    let mut collector = TextCollector {
        out: String::new(),
        eff: base_style.clone(),
        applied_para: false,
        applied_span: false,
        seen_para: false,
        para: None,
        catalog,
    };

    // For frames, prefer reading from text-box / table children.
    if tag(node) == "frame" {
        for child in node
            .children()
            .filter(|c| matches!(tag(*c), "text-box" | "table"))
        {
            collector.walk(child);
        }
    } else {
        collector.walk(node);
    }

    let trimmed = collector.out.trim_matches(['\r', '\n']).to_owned();
    ExtractedText {
        text: trimmed,
        style: collector.eff,
    }
}

fn merge_text_props(dst: &mut ResolvedStyle, src: &ResolvedStyle) {
    if src.text_align.is_some() {
        dst.text_align.clone_from(&src.text_align);
    }
    if src.rtl.is_some() {
        dst.rtl = src.rtl;
    }
    if src.font_color.is_some() {
        dst.font_color = src.font_color;
    }
    if src.font_size.is_some() {
        dst.font_size = src.font_size;
    }
    if src.font_family.is_some() {
        dst.font_family.clone_from(&src.font_family);
    }
    if src.bold {
        dst.bold = true;
    }
    if src.italic {
        dst.italic = true;
    }
    if src.underline {
        dst.underline = true;
    }
}

struct PendingEdge<'a> {
    node: Node<'a, 'a>,
    layer_cell: String,
    tf: LocalTransform,
    link: Option<String>,
}

type GluePoints = HashMap<String, (f32, f32)>;
type OdgShapeRecord = (String, Box2, GluePoints);

struct PageBuilder<'a, 'p> {
    page_idx: usize,
    pkg: Option<&'a Package<'p>>,
    catalog: &'a OdgCatalog,
    page_destinations: &'a HashMap<String, usize>,
    unshown: &'a mut Vec<Unshown>,
    layer_ids: HashMap<String, String>,
    default_layer_id: String,
    shape_map: HashMap<String, OdgShapeRecord>,
    pending_edges: Vec<PendingEdge<'a>>,
    cells_xml: String,
    next_cell: usize,
    pictures: usize,
    /// Shapes that hold the others of their group, and are drawn already.
    holders: Vec<Node<'a, 'a>>,
}

impl<'a, 'p> PageBuilder<'a, 'p> {
    fn note_unshown(&mut self, part: Part, name: &str) {
        if self.unshown.len() < MAX_UNSHOWN {
            self.unshown.push(Unshown {
                page: self.page_idx,
                part,
                name: name.chars().take(64).collect(),
            });
        }
    }

    fn alloc_id(&mut self, prefix: &str) -> String {
        self.next_cell += 1;
        format!("{prefix}{}", self.next_cell)
    }

    fn resolve_link(&mut self, raw_href: &str, shape_name: &str) -> Option<String> {
        let href = raw_href.trim();
        if href.is_empty() {
            return None;
        }
        if let Some(target) = href.strip_prefix('#') {
            let clean = target.trim();
            if let Some(&idx) = self.page_destinations.get(clean) {
                return Some(format!("data:page/id,odg-{idx}"));
            }
            // LibreOffice sometimes writes `#page2` (1-based).
            if let Some(num_str) = clean
                .strip_prefix("page")
                .or_else(|| clean.strip_prefix("Page"))
                .or_else(|| clean.strip_prefix("Slide"))
                && let Ok(one_based) = num_str.trim().parse::<usize>()
                && one_based >= 1
                && self.page_destinations.values().any(|&i| i == one_based - 1)
            {
                return Some(format!("data:page/id,odg-{}", one_based - 1));
            }
            self.note_unshown(Part::VisioLink, shape_name);
            return None;
        }
        if href.len() <= 4096
            && (href.starts_with("https://")
                || href.starts_with("http://")
                || href.starts_with("mailto:"))
        {
            return Some(href.to_owned());
        }
        self.note_unshown(Part::VisioLink, shape_name);
        None
    }

    fn shape_style(&self, n: Node) -> ResolvedStyle {
        let sname = field(n, "style-name").or_else(|| field(n, "text-style-name"));
        let mut st = self.catalog.resolve("graphic", sname);
        if let Some(ts) = field(n, "text-style-name") {
            let pst = self.catalog.resolve("paragraph", Some(ts));
            merge_text_props(&mut st, &pst);
        }
        if let Some(inline_fill) = field(n, "fill-color").and_then(color) {
            st.fill_mode = Some("solid".into());
            st.fill_color = Some(inline_fill);
        }
        if let Some(inline_stroke) = field(n, "stroke-color").and_then(color) {
            st.stroke_mode = Some("solid".into());
            st.stroke_color = Some(inline_stroke);
        }
        st
    }

    #[allow(clippy::too_many_arguments)]
    fn visit_children(
        &mut self,
        container: Node<'a, 'a>,
        parent_cell: &str,
        parent_offset: (f32, f32),
        inherited_layer: Option<&str>,
        outer_tf: LocalTransform,
        active_link: Option<&str>,
        depth: usize,
    ) -> Result<()> {
        if depth > MAX_ODG_DEPTH {
            self.note_unshown(Part::Shape, field(container, "name").unwrap_or(""));
            return Ok(());
        }
        for n in container.children().filter(Node::is_element) {
            if self.next_cell >= MAX_ODG_CELLS {
                self.note_unshown(Part::Rest, "");
                break;
            }
            // The holder of a group is drawn already, and so is a caption.
            let captioned = n.prev_sibling_element().and_then(|p| field(p, "id"));
            if self.holders.contains(&n) || captioned.is_some_and(|p| caption_owner(n) == Some(p)) {
                continue;
            }
            let name = field(n, "name")
                .or_else(|| field(n, "id"))
                .unwrap_or_default();
            match tag(n) {
                "forms" | "control" => {
                    self.note_unshown(Part::FormControl, name);
                }
                "scene" => {
                    self.note_unshown(Part::ThreeD, name);
                }
                "par" | "seq" | "animations" | "iterate" | "animate" | "set" | "animateMotion"
                | "animateColor" | "animateTransform" | "transitionFilter" | "audio" | "video" => {
                    self.note_unshown(Part::Animation, name);
                }
                "a" => {
                    let link = field(n, "href")
                        .and_then(|h| self.resolve_link(h, name))
                        .or_else(|| active_link.map(str::to_owned));
                    self.visit_children(
                        n,
                        parent_cell,
                        parent_offset,
                        inherited_layer,
                        outer_tf,
                        link.as_deref(),
                        depth + 1,
                    )?;
                }
                "g" => {
                    let Ok(tf) = parse_element_transform(n, outer_tf) else {
                        self.note_unshown(Part::Shape, name);
                        continue;
                    };
                    let layer_cell = field(n, "layer")
                        .and_then(|l| self.layer_ids.get(l).cloned())
                        .or_else(|| inherited_layer.map(str::to_owned))
                        .unwrap_or_else(|| self.default_layer_id.clone());
                    if let Some((outer, holder)) = group_holder(n) {
                        let actual_parent = if parent_cell.starts_with('g') {
                            parent_cell.to_owned()
                        } else {
                            layer_cell.clone()
                        };
                        let link = (outer != holder)
                            .then(|| field(outer, "href"))
                            .flatten()
                            .and_then(|h| self.resolve_link(h, name));
                        let link = link.as_deref().or(active_link);
                        let own = parse_element_transform(holder, tf).unwrap_or(tf);
                        if let Some((id, b)) =
                            self.emit_vertex(holder, &actual_parent, parent_offset, own, link, "g")?
                        {
                            self.holders.push(outer);
                            let done = self.visit_children(
                                n,
                                &id,
                                (b.x, b.y),
                                Some(&layer_cell),
                                tf,
                                active_link,
                                depth + 1,
                            );
                            self.holders.pop();
                            done?;
                            continue;
                        }
                    }
                    if let Some(gbox) = group_bounds(n, tf)
                        && crate::edit::validate_box(gbox).is_ok()
                    {
                        let gid = self.alloc_id("g");
                        if let Some(id) = field(n, "id") {
                            let glue = collect_custom_glue_points(n, gbox);
                            self.shape_map
                                .insert(id.to_owned(), (gid.clone(), gbox, glue));
                        }
                        let rel_x = gbox.x - parent_offset.0;
                        let rel_y = gbox.y - parent_offset.1;
                        let actual_parent = if parent_cell.starts_with('g') {
                            parent_cell
                        } else {
                            &layer_cell
                        };
                        write!(
                            self.cells_xml,
                            "<object id=\"{gid}\" label=\"\"><mxCell parent=\"{actual_parent}\" vertex=\"1\" style=\"group;\"><mxGeometry x=\"{rel_x}\" y=\"{rel_y}\" width=\"{}\" height=\"{}\" as=\"geometry\"/></mxCell></object>",
                            gbox.w, gbox.h
                        )?;
                        self.visit_children(
                            n,
                            &gid,
                            (gbox.x, gbox.y),
                            Some(&layer_cell),
                            tf,
                            active_link,
                            depth + 1,
                        )?;
                    } else {
                        self.visit_children(
                            n,
                            parent_cell,
                            parent_offset,
                            Some(&layer_cell),
                            tf,
                            active_link,
                            depth + 1,
                        )?;
                    }
                }
                "connector" | "line" | "polyline" => {
                    let Ok(tf) = parse_element_transform(n, outer_tf) else {
                        self.note_unshown(Part::Shape, name);
                        continue;
                    };
                    let layer_cell = field(n, "layer")
                        .and_then(|l| self.layer_ids.get(l).cloned())
                        .or_else(|| inherited_layer.map(str::to_owned))
                        .unwrap_or_else(|| self.default_layer_id.clone());
                    self.pending_edges.push(PendingEdge {
                        node: n,
                        layer_cell,
                        tf,
                        link: active_link.map(str::to_owned),
                    });
                }
                "rect" | "ellipse" | "circle" | "custom-shape" | "polygon" | "regular-polygon"
                | "path" | "frame" | "caption" | "measure" => {
                    let Ok(tf) = parse_element_transform(n, outer_tf) else {
                        self.note_unshown(Part::Shape, name);
                        continue;
                    };
                    let layer_cell = field(n, "layer")
                        .and_then(|l| self.layer_ids.get(l).cloned())
                        .or_else(|| inherited_layer.map(str::to_owned))
                        .unwrap_or_else(|| self.default_layer_id.clone());
                    let actual_parent = if parent_cell.starts_with('g') {
                        parent_cell.to_owned()
                    } else {
                        layer_cell
                    };
                    self.emit_vertex(n, &actual_parent, parent_offset, tf, active_link, "n")?;
                }
                "page-thumbnail" | "layer-set" | "notes" => {}
                _ => {}
            }
        }
        Ok(())
    }

    /// The cell of a shape and its box, or nothing if it cannot be shown.
    fn emit_vertex(
        &mut self,
        n: Node<'a, 'a>,
        parent_cell: &str,
        parent_offset: (f32, f32),
        tf: LocalTransform,
        active_link: Option<&str>,
        prefix: &str,
    ) -> Result<Option<(String, Box2)>> {
        let name = field(n, "name")
            .or_else(|| field(n, "id"))
            .unwrap_or_default();
        if field(n, "placeholder") == Some("true") {
            return Ok(None);
        }
        let Some(local_box) = element_local_box(n) else {
            self.note_unshown(Part::Shape, name);
            return Ok(None);
        };
        let (mut page_box, mut rot_deg) = place_shape(n, local_box, tf);
        if crate::edit::validate_box(page_box).is_err() {
            self.note_unshown(Part::Shape, name);
            return Ok(None);
        }

        let resolved = self.shape_style(n);
        let mut extracted = extract_text(n, &resolved, self.catalog);
        let mut below = false;
        if let Some(caption) = n.next_sibling_element()
            && caption_owner(caption).is_some_and(|id| field(n, "id") == Some(id))
        {
            let look = self.shape_style(caption);
            extracted = extract_text(caption, &look, self.catalog);
            below = look.v_align.as_deref() == Some("top");
        }
        let mut style = String::new();
        let mut is_textbox = false;
        let mut is_image = false;
        let leans = leaning(n, local_box, tf);
        // Words and pictures are shown upright.
        let mut upright = tf.skewed && leans.is_none();
        // What the shape is turned here to look as it is called.
        let mut extra_turn = 0.;

        match tag(n) {
            "rect" | "caption" => {
                let radius = field(n, "corner-radius")
                    .and_then(|v| num(v).ok())
                    .unwrap_or(0.);
                if radius > 0.5 {
                    let pct = ((radius / page_box.w.min(page_box.h).max(1.)) * 100.)
                        .round()
                        .clamp(4., 50.) as u32;
                    write!(style, "rounded=1;arcSize={pct};")?;
                } else {
                    style.push_str("rounded=0;");
                }
            }
            "ellipse" | "circle" => {
                style.push_str("ellipse;");
            }
            "custom-shape" => {
                let geom = n.children().find(|c| tag(*c) == "enhanced-geometry");
                let path = geom
                    .and_then(|g| field(g, "enhanced-path"))
                    .filter(|path| !path.trim().is_empty());
                let kind = match geom.and_then(|g| field(g, "type")) {
                    Some(kind) => kind,
                    // The standard says this for a shape without a name.
                    None if path.is_some() => "non-primitive",
                    None => "rectangle",
                };
                let equations = geom.map_or(0, |g| {
                    let all = g.children().filter(|c| tag(*c) == "equation");
                    all.count()
                });
                let own = own_shape_style(kind);
                let known = map_custom_shape_type(kind);
                let parts = path
                    .filter(|_| own.is_none())
                    .and_then(|path| outline::enhanced(path, geom.and_then(parse_viewbox)));
                // A known name says less than a path, unless that one is what
                // the name means.
                let usual = parts.as_ref().zip(known).is_some_and(|(parts, known)| {
                    let size = leans.map_or((page_box.w, page_box.h), |l| l.lean.size);
                    let here = outline::of_style(known.0, size, known.1);
                    let there = usual_path(kind).and_then(|path| outline::enhanced(path, None));
                    let same =
                        |other: Option<Vec<_>>| other.is_some_and(|o| outline::same(parts, &o));
                    same(here) || same(there)
                });
                let outline = parts
                    .filter(|_| !usual)
                    .and_then(|parts| outline::style(&parts, 0.));
                let mirror_h = geom
                    .is_some_and(|g| matches!(field(g, "mirror-horizontal"), Some("true" | "1")));
                let mirror_v =
                    geom.is_some_and(|g| matches!(field(g, "mirror-vertical"), Some("true" | "1")));
                if let Some(own) = own {
                    style.push_str(&own);
                } else if let Some(outline) = outline {
                    style.push_str(&outline);
                } else if let Some((mapped_style, extra_rot)) = known {
                    let modifiers = geom.and_then(|g| field(g, "modifiers"));
                    let calculated = path.is_none_or(|path| path.contains(['?', '$']));
                    let lost = is_adjusted(kind, modifiers)
                        || !calculated
                        || (path.is_some() || equations > 0) && !is_usual_formula(kind, equations);
                    if lost && !usual {
                        self.note_unshown(Part::CustomGeometry, name);
                    }
                    style.push_str(mapped_style);
                    extra_turn = extra_rot;
                    rot_deg = (rot_deg + extra_turn).rem_euclid(360.);
                    upright |= leans.is_some() && extra_turn != 0.;
                } else {
                    if equations > 0 || path.is_some() {
                        self.note_unshown(Part::CustomGeometry, name);
                    }
                    style.push_str("rounded=0;");
                }
                if mirror_h {
                    style.push_str("flipH=1;");
                }
                if mirror_v {
                    style.push_str("flipV=1;");
                }
            }
            "regular-polygon" => {
                let corners = field(n, "corners")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(4);
                let concave = matches!(field(n, "concave"), Some("true" | "1"));
                match (corners, concave) {
                    (3, _) => style.push_str("triangle;direction=north;"),
                    (4, false) => style.push_str("rhombus;"),
                    (4, true) => style.push_str("shape=mxgraph.basic.4_point_star_2;"),
                    (5, false) => style.push_str("shape=mxgraph.basic.pentagon;"),
                    (5, true) => style.push_str("shape=mxgraph.basic.star;"),
                    (6, false) => style.push_str("shape=hexagon;perimeter=hexagonPerimeter2;"),
                    (6, true) => style.push_str("shape=mxgraph.basic.6_point_star;"),
                    (8, false) => style.push_str("shape=mxgraph.basic.octagon2;"),
                    (_, true) => style.push_str("shape=mxgraph.basic.8_point_star;"),
                    _ => style.push_str("ellipse;"),
                }
            }
            "polygon" | "path" | "measure" => {
                style.push_str(classify_polygon_or_path(n));
            }
            "frame" => {
                // Inspect frame children: object/applet/plugin/media, image, or text-box.
                let mut handled = false;
                for child in n.children().filter(Node::is_element) {
                    match tag(child) {
                        "object" | "object-ole" | "applet" | "plugin" => {
                            if field(child, "mime-type").is_some_and(|m| {
                                m.contains("media") || m.contains("video") || m.contains("audio")
                            }) {
                                self.note_unshown(Part::Animation, name);
                            } else {
                                self.note_unshown(Part::Object, name);
                            }
                            style.push_str("rounded=0;");
                            handled = true;
                            break;
                        }
                        "image" => {
                            if field(child, "mime-type").is_some_and(|m| {
                                m.contains("media") || m.contains("video") || m.contains("audio")
                            }) {
                                self.note_unshown(Part::Animation, name);
                                style.push_str("rounded=0;");
                                handled = true;
                                break;
                            }
                            if let Some(img_style) = self.encode_frame_image(child, name)? {
                                style.push_str(&img_style);
                                is_image = true;
                                handled = true;
                                break;
                            } else {
                                style.push_str("rounded=0;");
                                handled = true;
                            }
                        }
                        _ => {}
                    }
                }
                if !handled {
                    let no_fill = resolved.fill_mode.as_deref() == Some("none")
                        || (resolved.fill_mode.is_none() && resolved.fill_color.is_none());
                    let no_stroke = resolved.stroke_mode.as_deref() == Some("none")
                        || (resolved.stroke_mode.is_none() && resolved.stroke_color.is_none());
                    if no_fill && no_stroke {
                        style.push_str("text;");
                        is_textbox = true;
                    } else {
                        style.push_str("rounded=0;");
                    }
                }
            }
            _ => style.push_str("rounded=0;"),
        }

        if let Some(Leaning { lean, .. }) = leans.filter(|l| !upright && l.lean.shift.abs() > 0.01)
        {
            match outline::leaning(&style, lean) {
                Some(own) => style = own,
                None => upright = true,
            }
        }
        if upright {
            self.note_unshown(Part::SkewTransform, name);
            // The box around the leaning shape is too wide for an upright one.
            let (placed, turn) = place_box(local_box, tf);
            if crate::edit::validate_box(placed).is_ok() {
                page_box = placed;
                rot_deg = (turn + extra_turn).rem_euclid(360.);
            }
        }

        if !is_image && !is_textbox {
            self.write_fill_and_stroke(&resolved, &mut style)?;
        } else if is_textbox {
            style.push_str("fillColor=none;strokeColor=none;");
        }

        if rot_deg.abs() >= 0.05 {
            write!(style, "rotation={rot_deg:.2};")?;
        }
        style.push_str("whiteSpace=wrap;html=0;");
        self.write_text_style(&extracted.style, &extracted.text, true, &mut style)?;
        if below {
            style.push_str("verticalLabelPosition=bottom;verticalAlign=top;");
        }

        let cell_id = self.alloc_id(prefix);
        if let Some(odg_id) = field(n, "id") {
            let custom_glues = collect_custom_glue_points(n, local_box);
            self.shape_map
                .insert(odg_id.to_owned(), (cell_id.clone(), page_box, custom_glues));
        }

        let rel_x = page_box.x - parent_offset.0;
        let rel_y = page_box.y - parent_offset.1;
        write!(self.cells_xml, "<object id=\"{cell_id}\"")?;
        attr(&mut self.cells_xml, "label", &extracted.text);
        if let Some(link) = active_link {
            attr(&mut self.cells_xml, "link", link);
        }
        if let Some(desc) = n
            .children()
            .find(|c| tag(*c) == "title" || tag(*c) == "desc")
            .and_then(|c| c.text())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            attr(&mut self.cells_xml, "tooltip", &truncate_utf8(desc, 1024));
        }
        write!(
            self.cells_xml,
            "><mxCell parent=\"{parent_cell}\" vertex=\"1\""
        )?;
        attr(&mut self.cells_xml, "style", &style);
        write!(
            self.cells_xml,
            "><mxGeometry x=\"{rel_x}\" y=\"{rel_y}\" width=\"{}\" height=\"{}\" as=\"geometry\"/></mxCell></object>",
            page_box.w, page_box.h
        )?;
        ensure!(
            self.cells_xml.len() <= crate::MAX_DOCUMENT_BYTES,
            "ODG expansion budget"
        );
        Ok(Some((cell_id, page_box)))
    }

    fn encode_frame_image(&mut self, img_node: Node, shape_name: &str) -> Result<Option<String>> {
        if let Some(bin) = img_node
            .children()
            .find(|c| tag(*c) == "binary-data")
            .and_then(|c| c.text())
        {
            let clean: String = bin.chars().filter(|c| !c.is_ascii_whitespace()).collect();
            if let Ok(raw) = STANDARD.decode(&clean)
                && raw.len() <= MAX_IMAGE_BYTES
                && let Some(mime) = sniff_image_mime(&raw)
            {
                self.pictures += 1;
                ensure!(self.pictures <= 1024, "picture limit");
                let mut s = format!(
                    "shape=image;aspect=variable;fillColor=none;strokeColor=none;image={mime},"
                );
                STANDARD.encode_string(&raw, &mut s);
                s.push(';');
                return Ok(Some(s));
            }
            self.note_unshown(Part::Picture(String::new()), shape_name);
            return Ok(None);
        }

        let Some(href) = field(img_node, "href") else {
            return Ok(None);
        };
        let href = href.trim();
        if href.contains(':') || href.starts_with('/') || href.starts_with("../") {
            self.note_unshown(Part::ExternalPicture, shape_name);
            return Ok(None);
        }
        let internal = href.trim_start_matches("./");
        let ext = internal
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "svm" | "emf" | "wmf" | "eps") {
            self.note_unshown(Part::Picture(ext.to_ascii_uppercase()), shape_name);
            return Ok(None);
        }
        let Some(pkg) = self.pkg else {
            self.note_unshown(Part::ExternalPicture, shape_name);
            return Ok(None);
        };
        let bytes = match pkg.read(internal, MAX_IMAGE_BYTES) {
            Ok(b) => b,
            Err(Unread::Large { together }) => {
                self.note_unshown(Part::Large { together }, shape_name);
                return Ok(None);
            }
            Err(Unread::Damaged) => {
                self.note_unshown(Part::Picture(ext.to_ascii_uppercase()), shape_name);
                return Ok(None);
            }
        };
        let mime = sniff_image_mime(&bytes).or(match ext.as_str() {
            "png" => Some("data:image/png"),
            "jpg" | "jpeg" => Some("data:image/jpeg"),
            "gif" => Some("data:image/gif"),
            "bmp" => Some("data:image/bmp"),
            "webp" => Some("data:image/webp"),
            "svg" => Some("data:image/svg+xml"),
            _ => None,
        });
        let Some(mime) = mime else {
            self.note_unshown(Part::Picture(ext.to_ascii_uppercase()), shape_name);
            return Ok(None);
        };
        self.pictures += 1;
        ensure!(self.pictures <= 1024, "picture limit");
        let mut s =
            format!("shape=image;aspect=variable;fillColor=none;strokeColor=none;image={mime},");
        STANDARD.encode_string(&bytes, &mut s);
        s.push(';');
        Ok(Some(s))
    }

    fn write_fill_and_stroke(&self, st: &ResolvedStyle, out: &mut String) -> Result<()> {
        match st.fill_mode.as_deref() {
            Some("none") => out.push_str("fillColor=none;"),
            Some("gradient") => {
                if let Some(gname) = st.fill_gradient.as_deref()
                    && let Some(grad) = self.catalog.gradients.get(gname)
                {
                    let c1 = grad.start.unwrap_or([0xE0, 0xF2, 0xFE, 255]);
                    let c2 = grad.end.unwrap_or([0x0E, 0x74, 0x90, 255]);
                    write!(
                        out,
                        "fillColor={};gradientColor={};",
                        hex_rgb(c1),
                        hex_rgb(c2)
                    )?;
                    if !grad.radial {
                        let dir = gradient_direction(grad.angle_deg);
                        if dir != "south" {
                            write!(out, "gradientDirection={dir};")?;
                        }
                    }
                } else if let Some(c) = st.fill_color {
                    write!(out, "fillColor={};", hex_rgb(c))?;
                }
            }
            _ => {
                if let Some(c) = st.fill_color {
                    write!(out, "fillColor={};", hex_rgb(c))?;
                }
            }
        }
        if let Some(op) = st.fill_opacity
            && (op - 100.).abs() > 0.5
        {
            write!(out, "fillOpacity={};", op.round() as u32)?;
        }

        match st.stroke_mode.as_deref() {
            Some("none") => out.push_str("strokeColor=none;"),
            _ => {
                if let Some(c) = st.stroke_color {
                    write!(out, "strokeColor={};", hex_rgb(c))?;
                }
                if let Some(w) = st.stroke_width {
                    write!(out, "strokeWidth={w};")?;
                }
                if let Some(op) = st.stroke_opacity
                    && (op - 100.).abs() > 0.5
                {
                    write!(out, "strokeOpacity={};", op.round() as u32)?;
                }
                if st.stroke_mode.as_deref() == Some("dash") {
                    out.push_str(&self.dash_style(st));
                }
            }
        }
        if st.shadow {
            out.push_str("shadow=1;");
        }
        Ok(())
    }

    /// The dashes of a line, as long as the file says.
    fn dash_style(&self, st: &ResolvedStyle) -> String {
        let name = st.stroke_dash.as_deref().unwrap_or_default();
        match self.catalog.dashes.get(name) {
            Some(dash) if !dash.is_empty() => super::drawio::dash_style(dash),
            _ => "dashed=1;".to_owned(),
        }
    }

    fn write_text_style(
        &self,
        st: &ResolvedStyle,
        text: &str,
        is_vertex: bool,
        out: &mut String,
    ) -> Result<()> {
        let mut bits = 0_u8;
        if st.bold {
            bits |= 1;
        }
        if st.italic {
            bits |= 2;
        }
        if st.underline {
            bits |= 4;
        }
        if bits != 0 {
            write!(out, "fontStyle={bits};")?;
        }
        if let Some(sz) = st.font_size {
            write!(out, "fontSize={};", sz.round() as u32)?;
        }
        if let Some(c) = st.font_color {
            write!(out, "fontColor={};", hex_rgb(c))?;
        }
        if let Some(fam) = st
            .font_family
            .as_deref()
            .filter(|f| !f.is_empty() && !f.contains([';', '"', '<', '>']))
        {
            write!(out, "fontFamily={fam};")?;
        }

        let effective_rtl = st
            .rtl
            .or_else(|| (!text.is_empty() && crate::edit::label_rtl(None, text)).then_some(true));
        if let Some(rtl) = effective_rtl {
            out.push_str(if rtl {
                "textDirection=rtl;"
            } else {
                "textDirection=ltr;"
            });
        }

        if is_vertex {
            let is_rtl = effective_rtl.unwrap_or(false);
            let h = st.text_align.as_deref().or(st.h_align.as_deref());
            let align = match h {
                Some("left") => Some("left"),
                Some("right") => Some("right"),
                Some("center" | "justify") => Some("center"),
                Some("start") => Some(if is_rtl { "right" } else { "left" }),
                Some("end") => Some(if is_rtl { "left" } else { "right" }),
                _ => None,
            };
            if let Some(a) = align
                && a != "center"
            {
                write!(out, "align={a};")?;
            }
            if let Some(va) = st.v_align.as_deref() {
                let mapped = match va {
                    "top" => Some("top"),
                    "bottom" => Some("bottom"),
                    "middle" | "center" => Some("middle"),
                    _ => None,
                };
                if let Some(v) = mapped
                    && v != "middle"
                {
                    write!(out, "verticalAlign={v};")?;
                }
            }
        }
        Ok(())
    }

    fn flush_edges(&mut self) -> Result<()> {
        let edges = std::mem::take(&mut self.pending_edges);
        for pending in edges {
            if self.next_cell >= MAX_ODG_CELLS {
                self.note_unshown(Part::Rest, "");
                break;
            }
            self.emit_edge(pending)?;
        }
        Ok(())
    }

    fn emit_edge(&mut self, pending: PendingEdge<'a>) -> Result<()> {
        let n = pending.node;
        let kind_tag = tag(n);
        let resolved = self.shape_style(n);
        let extracted = extract_text(n, &resolved, self.catalog);

        let (mut p1, mut p2, mut waypoints) = if kind_tag == "polyline" {
            let pts = parse_polygon_points(n, pending.tf.matrix);
            if pts.len() < 2 {
                return Ok(());
            }
            let first = pts[0];
            let last = pts[pts.len() - 1];
            let mid = pts[1..pts.len() - 1].to_vec();
            (first, last, mid)
        } else {
            let start = map_point(
                pending.tf.matrix,
                (
                    val(n, "x1", 0.).unwrap_or(0.),
                    val(n, "y1", 0.).unwrap_or(0.),
                ),
            );
            let end = map_point(
                pending.tf.matrix,
                (
                    val(n, "x2", 0.).unwrap_or(0.),
                    val(n, "y2", 0.).unwrap_or(0.),
                ),
            );
            let mids = parse_connector_waypoints(n, pending.tf.matrix);
            (start, end, mids)
        };

        let mut style = String::from("html=0;");
        let mut source_attr: Option<String> = None;
        let mut target_attr: Option<String> = None;

        if kind_tag == "connector" {
            if let Some(start_id) = field(n, "start-shape")
                && let Some((cell_id, sbox, custom)) = self.shape_map.get(start_id)
            {
                source_attr = Some(cell_id.clone());
                if let Some((gx, gy)) = resolve_glue_ratio(field(n, "start-glue-point"), custom) {
                    write!(style, "exitX={gx};exitY={gy};exitDx=0;exitDy=0;")?;
                    p1 = (sbox.x + gx * sbox.w, sbox.y + gy * sbox.h);
                }
            }
            if let Some(end_id) = field(n, "end-shape")
                && let Some((cell_id, ebox, custom)) = self.shape_map.get(end_id)
            {
                target_attr = Some(cell_id.clone());
                if let Some((gx, gy)) = resolve_glue_ratio(field(n, "end-glue-point"), custom) {
                    write!(style, "entryX={gx};entryY={gy};entryDx=0;entryDy=0;")?;
                    p2 = (ebox.x + gx * ebox.w, ebox.y + gy * ebox.h);
                }
            }

            match field(n, "type") {
                Some("line" | "lines") => {
                    style.push_str("rounded=0;");
                }
                Some("curve") => {
                    style.push_str("edgeStyle=orthogonalEdgeStyle;curved=1;");
                }
                _ => {
                    style.push_str("edgeStyle=orthogonalEdgeStyle;rounded=0;");
                }
            }
        } else {
            style.push_str("rounded=0;");
        }

        // Remove degenerate duplicate endpoints from waypoints.
        waypoints.retain(|&(wx, wy)| {
            (wx - p1.0).hypot(wy - p1.1) > 0.5 && (wx - p2.0).hypot(wy - p2.1) > 0.5
        });

        // Stroke color, width, dash, opacity, and arrowheads.
        if resolved.stroke_mode.as_deref() == Some("none") {
            style.push_str("strokeColor=none;");
        } else {
            let stroke_col = resolved.stroke_color.unwrap_or(INK);
            write!(style, "strokeColor={};", hex_rgb(stroke_col))?;
            if let Some(w) = resolved.stroke_width {
                write!(style, "strokeWidth={w};")?;
            }
            if let Some(op) = resolved.stroke_opacity
                && (op - 100.).abs() > 0.5
            {
                write!(style, "strokeOpacity={};", op.round() as u32)?;
                if !extracted.text.is_empty() {
                    write!(style, "textOpacity={};", op.round() as u32)?;
                }
            }
            if resolved.stroke_mode.as_deref() == Some("dash")
                || resolved
                    .stroke_dash
                    .as_deref()
                    .is_some_and(|d| !d.is_empty() || self.catalog.dashes.contains_key(d))
            {
                style.push_str(&self.dash_style(&resolved));
            }
        }

        let map_arrow = |marker: Option<&str>| -> &'static str {
            let Some(m) = marker.filter(|m| !m.is_empty() && *m != "none") else {
                return "none";
            };
            self.catalog
                .markers
                .get(m)
                .copied()
                .unwrap_or_else(|| classify_marker(m))
        };
        let start_arrow = map_arrow(resolved.marker_start.as_deref());
        let mut end_arrow = map_arrow(resolved.marker_end.as_deref());
        // Bare `<draw:connector>` without explicit style defaults to a classic end arrow.
        if kind_tag == "connector"
            && resolved.marker_end.is_none()
            && field(n, "style-name").is_none()
        {
            end_arrow = "block";
        }
        write!(style, "startArrow={start_arrow};endArrow={end_arrow};")?;
        let hollow = |marker: &Option<String>| {
            let own = marker.as_deref().and_then(|m| m.strip_prefix("Rosoom-"));
            own.is_some_and(|m| m.ends_with("-hollow"))
        };
        if start_arrow != "none" {
            let filled = start_arrow != "open" && !hollow(&resolved.marker_start);
            write!(style, "startFill={};", u8::from(filled))?;
        }
        if end_arrow != "none" {
            let filled = end_arrow != "open" && !hollow(&resolved.marker_end);
            write!(style, "endFill={};", u8::from(filled))?;
        }
        if resolved.shadow {
            style.push_str("shadow=1;");
        }

        self.write_text_style(&extracted.style, &extracted.text, false, &mut style)?;

        let edge_id = self.alloc_id("e");
        write!(self.cells_xml, "<object id=\"{edge_id}\"")?;
        attr(&mut self.cells_xml, "label", &extracted.text);
        if let Some(link) = pending.link.as_deref() {
            attr(&mut self.cells_xml, "link", link);
        }
        write!(
            self.cells_xml,
            "><mxCell parent=\"{}\" edge=\"1\"",
            pending.layer_cell
        )?;
        if let Some(src) = source_attr.as_deref() {
            attr(&mut self.cells_xml, "source", src);
        }
        if let Some(dst) = target_attr.as_deref() {
            attr(&mut self.cells_xml, "target", dst);
        }
        attr(&mut self.cells_xml, "style", &style);
        write!(
            self.cells_xml,
            "><mxGeometry relative=\"1\" as=\"geometry\"><mxPoint x=\"{}\" y=\"{}\" as=\"sourcePoint\"/><mxPoint x=\"{}\" y=\"{}\" as=\"targetPoint\"/>",
            p1.0, p1.1, p2.0, p2.1
        )?;
        if !waypoints.is_empty() {
            self.cells_xml.push_str("<Array as=\"points\">");
            for (wx, wy) in waypoints.into_iter().take(256) {
                write!(self.cells_xml, "<mxPoint x=\"{wx}\" y=\"{wy}\"/>")?;
            }
            self.cells_xml.push_str("</Array>");
        }
        self.cells_xml.push_str("</mxGeometry></mxCell></object>");
        ensure!(
            self.cells_xml.len() <= crate::MAX_DOCUMENT_BYTES,
            "ODG expansion budget"
        );
        Ok(())
    }
}

/// Where a gradient runs to. At 0 it starts at the top, and it turns against
/// the clock from there.
fn gradient_direction(angle_deg: f32) -> &'static str {
    let a = angle_deg.rem_euclid(360.);
    if !(45. ..315.).contains(&a) {
        "south"
    } else if (45. ..135.).contains(&a) {
        "east"
    } else if (135. ..225.).contains(&a) {
        "north"
    } else {
        "west"
    }
}

/// The picture that these words belong to, in a file from Rosoom.
fn caption_owner<'a>(n: Node<'a, '_>) -> Option<&'a str> {
    (tag(n) == "frame")
        .then(|| n.attribute((crate::write::OWN, "caption-for")))
        .flatten()
}

/// The shape of a group that holds the others, in a file from Rosoom, and what
/// it is in: itself or a link around it.
fn group_holder<'a>(g: Node<'a, 'a>) -> Option<(Node<'a, 'a>, Node<'a, 'a>)> {
    let id = g.attribute((crate::write::OWN, "container"))?;
    let outer = g.first_element_child()?;
    let holder = if tag(outer) == "a" {
        outer.first_element_child()?
    } else {
        outer
    };
    let drawn = matches!(tag(holder), "rect" | "ellipse" | "custom-shape" | "frame");
    (drawn && field(holder, "id") == Some(id)).then_some((outer, holder))
}

/// The style of a shape that OpenDocument has no name for.
fn own_shape_style(kind: &str) -> Option<String> {
    let key = kind.strip_prefix("rosoom-")?;
    let safe = !key.is_empty()
        && key.len() <= 80
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !safe {
        return None;
    }
    Some(match key {
        "swimlane" | "triangle" | "rhombus" | "ellipse" => format!("{key};"),
        // These follow from the cells in them, which are not known here.
        "table" | "tableRow" | "partialRectangle" | "group" | "text" | "image" | "label" => {
            "rounded=0;".to_owned()
        }
        _ => format!("shape={key};"),
    })
}

fn element_local_box(n: Node) -> Option<Box2> {
    if matches!(tag(n), "circle" | "ellipse")
        && field(n, "width").is_none()
        && let (Some(cx), Some(cy)) = (
            field(n, "cx").and_then(|v| num(v).ok()),
            field(n, "cy").and_then(|v| num(v).ok()),
        )
    {
        let rx = field(n, "rx")
            .or_else(|| field(n, "r"))
            .and_then(|v| num(v).ok())
            .unwrap_or(24.);
        let ry = field(n, "ry")
            .or_else(|| field(n, "r"))
            .and_then(|v| num(v).ok())
            .unwrap_or(rx);
        return (rx > 0. && ry > 0.).then_some(Box2::new(cx - rx, cy - ry, rx * 2., ry * 2.));
    }
    let x = val(n, "x", 0.).ok()?;
    let y = val(n, "y", 0.).ok()?;
    let w = val(n, "width", 96.).ok()?;
    let h = val(n, "height", 48.).ok()?;
    (w > 0. && h > 0.).then_some(Box2::new(x, y, w, h))
}

fn group_bounds(g: Node, outer_tf: LocalTransform) -> Option<Box2> {
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);

    fn scan(
        container: Node,
        tf: LocalTransform,
        min_x: &mut f32,
        min_y: &mut f32,
        max_x: &mut f32,
        max_y: &mut f32,
        depth: usize,
    ) {
        if depth > MAX_ODG_DEPTH {
            return;
        }
        for c in container.children().filter(Node::is_element) {
            let Ok(ctf) = parse_element_transform(c, tf) else {
                continue;
            };
            match tag(c) {
                "g" | "a" => scan(c, ctf, min_x, min_y, max_x, max_y, depth + 1),
                "rect" | "ellipse" | "circle" | "custom-shape" | "polygon" | "regular-polygon"
                | "path" | "frame" | "caption" | "measure" => {
                    if let Some(lb) = element_local_box(c) {
                        let (pb, _) = place_shape(c, lb, ctf);
                        *min_x = min_x.min(pb.x);
                        *min_y = min_y.min(pb.y);
                        *max_x = max_x.max(pb.x + pb.w);
                        *max_y = max_y.max(pb.y + pb.h);
                    }
                }
                _ => {}
            }
        }
    }

    scan(
        g, outer_tf, &mut min_x, &mut min_y, &mut max_x, &mut max_y, 0,
    );
    (min_x.is_finite() && min_y.is_finite()).then(|| {
        Box2::new(
            min_x,
            min_y,
            (max_x - min_x).max(1.),
            (max_y - min_y).max(1.),
        )
    })
}

fn map_custom_shape_type(kind: &str) -> Option<(&'static str, f32)> {
    let k = kind.strip_prefix("ooxml-").unwrap_or(kind);
    Some(match k {
        "rectangle" | "flowchart-process" | "rect" => ("rounded=0;", 0.),
        "round-rectangle" | "flowchart-alternate-process" | "roundRect" => ("rounded=1;", 0.),
        "flowchart-terminator" => ("rounded=1;arcSize=50;", 0.),
        "ellipse" | "circle" | "flowchart-connector" | "ring" => ("ellipse;", 0.),
        "diamond" | "flowchart-decision" => ("rhombus;", 0.),
        "parallelogram" | "flowchart-data" => {
            ("shape=parallelogram;perimeter=parallelogramPerimeter;", 0.)
        }
        "trapezoid" | "flowchart-manual-operation" => {
            ("shape=trapezoid;perimeter=trapezoidPerimeter;", 0.)
        }
        "hexagon" | "flowchart-preparation" => ("shape=hexagon;perimeter=hexagonPerimeter2;", 0.),
        "octagon" => ("shape=mxgraph.basic.octagon2;", 0.),
        "pentagon" => ("shape=mxgraph.basic.pentagon;", 0.),
        "isosceles-triangle" | "right-triangle" | "flowchart-extract" => {
            ("triangle;direction=north;", 0.)
        }
        "flowchart-merge" => ("triangle;direction=south;", 0.),
        "can" | "flowchart-magnetic-disk" | "flowchart-direct-access-storage" => {
            ("shape=cylinder3;size=15;", 0.)
        }
        "cloud" => ("shape=cloud;", 0.),
        "rectangular-callout"
        | "round-rectangular-callout"
        | "line-callout-1"
        | "line-callout-2" => ("shape=callout;perimeter=calloutPerimeter;", 0.),
        "oval-callout" => ("shape=mxgraph.basic.oval_callout;", 0.),
        "cloud-callout" => ("shape=mxgraph.basic.cloud_callout;", 0.),
        "right-arrow" => ("shape=singleArrow;", 0.),
        "left-arrow" => ("shape=singleArrow;flipH=1;", 0.),
        "down-arrow" => ("shape=singleArrow;", 90.),
        "up-arrow" => ("shape=singleArrow;", 270.),
        "left-right-arrow" => ("shape=doubleArrow;", 0.),
        "up-down-arrow" => ("shape=doubleArrow;", 90.),
        "chevron" => ("shape=step;perimeter=stepPerimeter;", 0.),
        "star4" => ("shape=mxgraph.basic.4_point_star_2;", 0.),
        "star5" | "star" => ("shape=mxgraph.basic.star;", 0.),
        "star6" => ("shape=mxgraph.basic.6_point_star;", 0.),
        "star8" | "star12" | "star24" => ("shape=mxgraph.basic.8_point_star;", 0.),
        "cross" => ("shape=cross;", 0.),
        "heart" => ("shape=mxgraph.basic.heart;", 0.),
        "smiley" => ("shape=mxgraph.basic.smiley;", 0.),
        "sun" => ("shape=mxgraph.basic.sun;", 0.),
        "moon" => ("shape=mxgraph.basic.moon;", 0.),
        "forbidden" => ("shape=mxgraph.basic.no_symbol;", 0.),
        "cube" => ("shape=cube;boundedLbl=1;", 0.),
        "paper" | "flowchart-document" => ("shape=document;", 0.),
        "flowchart-multidocument" => ("shape=mxgraph.flowchart.multi-document;", 0.),
        "flowchart-predefined-process" => ("shape=process;", 0.),
        "flowchart-internal-storage" => ("shape=internalStorage;", 0.),
        "flowchart-manual-input" => ("shape=manualInput;", 0.),
        "flowchart-card" => ("shape=card;", 0.),
        "flowchart-punched-tape" => ("shape=tape;", 0.),
        "flowchart-off-page-connector" => ("shape=offPageConnector;", 0.),
        "flowchart-or" => ("shape=orEllipse;", 0.),
        "flowchart-summing-junction" => ("shape=sumEllipse;", 0.),
        "flowchart-stored-data" | "flowchart-Stored-data" => ("shape=dataStorage;", 0.),
        "flowchart-delay" => ("shape=delay;", 0.),
        "flowchart-display" => ("shape=display;", 0.),
        _ => return None,
    })
}

/// The path that LibreOffice writes for a shape with a name, where the one of
/// [`map_custom_shape_type`] is the same shape but not the same line. All are in
/// a box of 21600.
fn usual_path(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "flowchart-terminator" => {
            "M 3470 21600 X 0 10800 3470 0 L 18130 0 X 21600 10800 18130 21600 Z N"
        }
        "flowchart-data" => "M 4230 0 L 21600 0 17370 21600 0 21600 Z N",
        "flowchart-manual-operation" => "M 0 0 L 21600 0 17250 21600 4350 21600 Z N",
        "flowchart-preparation" => {
            "M 4350 0 L 17250 0 21600 10800 17250 21600 4350 21600 0 10800 Z N"
        }
        "pentagon" => "M 10800 0 L 0 8260 4230 21600 17370 21600 21600 8260 Z N",
        "flowchart-magnetic-disk" => {
            "M 0 3400 Y 10800 0 21600 3400 L 21600 18200 Y 10800 21600 0 18200 Z N M 0 3400 Y 10800 6800 21600 3400 F N"
        }
        "star5" => {
            "M 10797 0 L 8278 8256 0 8256 6722 13405 4198 21600 10797 16580 17401 21600 14878 13405 21600 8256 13321 8256 Z N"
        }
        "flowchart-document" => {
            "M 0 0 L 21600 0 21600 17360 C 13050 17220 13340 20770 5620 21600 2860 21100 1850 20700 0 20120 Z N"
        }
        "flowchart-multidocument" => {
            "M 0 3600 L 1500 3600 1500 1800 3000 1800 3000 0 21600 0 21600 14409 20100 14409 20100 16209 18600 16209 18600 18009 C 11610 17893 11472 20839 4833 21528 2450 21113 1591 20781 0 20300 Z N M 1500 3600 F L 18600 3600 18600 16209 N M 3000 1800 F L 20100 1800 20100 14409 N"
        }
        "flowchart-predefined-process" => {
            "M 0 0 L 21600 0 21600 21600 0 21600 Z N M 2540 0 L 2540 21600 N M 19060 0 L 19060 21600 N"
        }
        "flowchart-internal-storage" => {
            "M 0 0 L 21600 0 21600 21600 0 21600 Z N M 4230 0 L 4230 21600 N M 0 4230 L 21600 4230 N"
        }
        "flowchart-manual-input" => "M 0 4300 L 21600 0 21600 21600 0 21600 Z N",
        "flowchart-card" => "M 4300 0 L 21600 0 21600 21600 0 21600 0 4300 Z N",
        "flowchart-punched-tape" => {
            "M 0 2230 C 820 3990 3410 3980 5370 4360 7430 4030 10110 3890 10690 2270 11440 300 14200 160 16150 0 18670 170 20690 390 21600 2230 L 21600 19420 C 20640 17510 18320 17490 16140 17240 14710 17370 11310 17510 10770 19430 10150 21150 7380 21290 5290 21600 3220 21250 610 21130 0 19420 Z N"
        }
        "flowchart-off-page-connector" => "M 0 0 L 21600 0 21600 17150 10800 21600 0 17150 Z N",
        "flowchart-or" => {
            "U 10800 10800 10800 10800 0 360 Z N M 0 10800 L 21600 10800 N M 10800 0 L 10800 21600 N"
        }
        "flowchart-summing-junction" => {
            "U 10800 10800 10800 10800 0 360 Z N M 3100 3100 L 18500 18500 N M 3100 18500 L 18500 3100 N"
        }
        "flowchart-stored-data" => {
            "M 3600 21600 X 0 10800 3600 0 L 21600 0 X 18000 10800 21600 21600 Z N"
        }
        "flowchart-delay" => "M 10800 0 X 21600 10800 10800 21600 L 0 21600 0 0 Z N",
        "flowchart-display" => {
            "M 3600 0 L 17800 0 X 21600 10800 17800 21600 L 3600 21600 0 10800 Z N"
        }
        _ => return None,
    })
}

/// Can this be the usual path of a shape with a name, when it is calculated with
/// so many equations? LibreOffice always writes the same number of them, and
/// the shapes that are not here have none.
fn is_usual_formula(kind: &str, equations: usize) -> bool {
    let usual = match kind {
        "ring" | "chevron" => 2,
        "smiley" => 3,
        "cross" => 4,
        "hexagon" | "star4" => 5,
        "trapezoid" => 7,
        "flowchart-alternate-process"
        | "isosceles-triangle"
        | "can"
        | "line-callout-1"
        | "line-callout-2"
        | "right-arrow"
        | "left-arrow"
        | "down-arrow"
        | "up-arrow" => 8,
        "octagon" => 9,
        "left-right-arrow" | "up-down-arrow" => 10,
        "round-rectangle" | "moon" => 11,
        "paper" => 12,
        "cube" => 13,
        "parallelogram" => 14,
        "forbidden" => 17,
        "cloud-callout" => 21,
        "rectangular-callout" | "round-rectangular-callout" => 42,
        "sun" => 55,
        "star8" | "star24" => 101,
        // All of these are calculated. Only their values can be changed there.
        _ => return kind.starts_with("ooxml-"),
    };
    equations == 0 || equations == usual
}

/// Does somebody have adjusted a shape with a name? Programs write the usual
/// values as well, and [`map_custom_shape_type`] knows the shape only as it is
/// with those.
fn is_adjusted(kind: &str, modifiers: Option<&str>) -> bool {
    // LibreOffice has two sets for some, one of them in its gallery.
    let usual: &[&[f32]] = match kind {
        "round-rectangle" => &[&[3600.]],
        "parallelogram" | "trapezoid" | "hexagon" | "cross" | "can" | "cube" | "ring" | "sun" => {
            &[&[5400.]]
        }
        "octagon" => &[&[5000.], &[6326.]],
        "isosceles-triangle" | "moon" => &[&[10800.]],
        "right-arrow" | "down-arrow" => &[&[16200., 5400.]],
        "left-arrow" | "up-arrow" => &[&[5400., 5400.]],
        "left-right-arrow" => &[&[4300., 5400.]],
        "up-down-arrow" => &[&[5400., 4300.]],
        "chevron" => &[&[16200.]],
        "paper" => &[&[18900.]],
        "smiley" => &[&[17520.], &[18520.]],
        "forbidden" => &[&[2700.]],
        "star4" => &[&[8100.]],
        "star8" | "star24" => &[&[2500.]],
        "rectangular-callout" | "round-rectangular-callout" => {
            &[&[1400., 25920.], &[6300., 24300.]]
        }
        "oval-callout" | "cloud-callout" => &[&[1350., 25920.], &[6300., 24300.]],
        "line-callout-1" => &[&[-8300., 24500., -1800., 4000.]],
        "line-callout-2" => &[&[-10000., 24500., -3600., 4000., -1800., 4000.]],
        "ooxml-roundRect" => &[&[16667.]],
        "ooxml-parallelogram" | "ooxml-trapezoid" | "ooxml-can" | "ooxml-cube" | "ooxml-sun" => {
            &[&[25000.]]
        }
        "ooxml-hexagon" => &[&[25000., 115470.]],
        "ooxml-octagon" => &[&[29289.]],
        "ooxml-pentagon" => &[&[105146., 110557.]],
        "ooxml-chevron" | "ooxml-moon" => &[&[50000.]],
        "ooxml-star4" => &[&[12500.]],
        "ooxml-star5" => &[&[19098., 105146., 110557.]],
        "ooxml-star6" => &[&[28868., 115470.]],
        "ooxml-star8" | "ooxml-star12" | "ooxml-star24" => &[&[37500.]],
        // No other shape has values.
        _ => &[],
    };
    let values: Vec<f32> = modifiers
        .unwrap_or_default()
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter_map(|v| v.parse().ok())
        .collect();
    // Nobody sees less than this.
    let near = |(a, b): (&f32, &f32)| (a - b).abs() <= 1. + b.abs() * 0.02;
    !values.is_empty()
        && !usual
            .iter()
            .any(|usual| values.len() == usual.len() && values.iter().zip(*usual).all(near))
}

fn classify_polygon_or_path(n: Node) -> &'static str {
    if let Some(points) = field(n, "points") {
        let count = points
            .split_whitespace()
            .filter(|pair| pair.contains(','))
            .take(16)
            .count();
        return match count {
            3 => "triangle;direction=north;",
            5 => "shape=mxgraph.basic.pentagon;",
            6 => "shape=hexagon;perimeter=hexagonPerimeter2;",
            8 => "shape=mxgraph.basic.octagon2;",
            _ => "rounded=0;",
        };
    }
    "rounded=0;"
}

fn collect_custom_glue_points(n: Node, local_box: Box2) -> HashMap<String, (f32, f32)> {
    let mut out = HashMap::new();
    for g in n.children().filter(|c| tag(*c) == "glue-point") {
        let Some(id) = field(g, "id") else {
            continue;
        };
        if let (Some(x), Some(y)) = (field(g, "x"), field(g, "y")) {
            // ODF glue-point coordinates can be percentages ("50%" / "-50%") relative to center or length offsets.
            let ratio = |raw: &str, span: f32| -> Option<f32> {
                if let Some(pct) = raw.trim().strip_suffix('%') {
                    let v = pct.trim().parse::<f32>().ok()?;
                    // ODF centered percentage (-50%..50%) or 0..100%.
                    let norm = if (-50.0..=50.0).contains(&v) {
                        0.5 + v / 100.
                    } else {
                        (v / 100.).clamp(0., 1.)
                    };
                    Some(norm.clamp(0., 1.))
                } else {
                    let px = num(raw).ok()?;
                    Some((0.5 + px / span.max(1.)).clamp(0., 1.))
                }
            };
            if let (Some(rx), Some(ry)) = (ratio(x, local_box.w), ratio(y, local_box.h)) {
                out.insert(id.to_owned(), (rx, ry));
            }
        }
    }
    out
}

fn resolve_glue_ratio(
    glue_attr: Option<&str>,
    custom: &HashMap<String, (f32, f32)>,
) -> Option<(f32, f32)> {
    let g = glue_attr?.trim();
    match g {
        "0" => Some((0.5, 0.0)), // Top (North)
        "1" => Some((0.0, 0.5)), // Left (West)
        "2" => Some((0.5, 1.0)), // Bottom (South)
        "3" => Some((1.0, 0.5)), // Right (East)
        other => custom.get(other).copied(),
    }
}

fn parse_viewbox(n: Node) -> Option<(f32, f32, f32, f32)> {
    let vb = field(n, "viewBox")?;
    let mut parts = vb
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f32>().ok());
    let (vx, vy, vw, vh) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (vw > 0. && vh > 0. && [vx, vy, vw, vh].iter().all(|v| v.is_finite()))
        .then_some((vx, vy, vw, vh))
}

fn parse_polygon_points(n: Node, tf: Transform) -> Vec<(f32, f32)> {
    let Some(points_str) = field(n, "points") else {
        return vec![];
    };
    let box_opt = element_local_box(n);
    let vb_opt = parse_viewbox(n);
    let mut pts = Vec::new();
    for pair in points_str.split_whitespace().take(512) {
        let Some((xs, ys)) = pair.split_once(',') else {
            continue;
        };
        let (Ok(px), Ok(py)) = (xs.parse::<f32>(), ys.parse::<f32>()) else {
            continue;
        };
        let local = if let (Some(b), Some((vx, vy, vw, vh))) = (box_opt, vb_opt) {
            (b.x + (px - vx) / vw * b.w, b.y + (py - vy) / vh * b.h)
        } else {
            (px, py)
        };
        pts.push(map_point(tf, local));
    }
    pts
}

fn parse_connector_waypoints(n: Node, tf: Transform) -> Vec<(f32, f32)> {
    let Some(d) = field(n, "d") else {
        return vec![];
    };
    let vb_opt = parse_viewbox(n);
    let sized = field(n, "width").is_some() && field(n, "height").is_some();
    let own_box = if sized { element_local_box(n) } else { None };
    let box_opt = own_box.or_else(|| {
        let (x1, y1, x2, y2) = (
            val(n, "x1", 0.).ok()?,
            val(n, "y1", 0.).ok()?,
            val(n, "x2", 0.).ok()?,
            val(n, "y2", 0.).ok()?,
        );
        let (min_x, min_y) = (x1.min(x2), y1.min(y2));
        let (w, h) = ((x2 - x1).abs(), (y2 - y1).abs());
        Some(Box2::new(min_x, min_y, w, h))
    });

    // Tokenize simple M / L / H / V path commands produced by LibreOffice / ODF connectors.
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in d.chars().take(16384) {
        if ch.is_ascii_alphabetic() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            tokens.push(ch.to_string());
        } else if ch == ',' || ch.is_ascii_whitespace() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else if ch == '-' && !cur.is_empty() && !cur.ends_with(['e', 'E']) {
            tokens.push(std::mem::take(&mut cur));
            cur.push(ch);
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }

    // LibreOffice writes the path in hundredths of a millimetre from the corner
    // of the page. The view box says only how large it is.
    const HUNDREDTH: f32 = 96. / 2540.;
    let first = |i: usize| tokens.get(i).and_then(|s| num(s).ok());
    let absolute = !sized
        && tokens.first().is_some_and(|t| t.eq_ignore_ascii_case("m"))
        && first(1).zip(first(2)).is_some_and(|(x, y)| {
            let start = (val(n, "x1", 0.), val(n, "y1", 0.));
            matches!(start, (Ok(a), Ok(b))
                if (x * HUNDREDTH - a).abs() < 2. && (y * HUNDREDTH - b).abs() < 2.)
        });

    let map_raw = |(rx, ry): (f32, f32)| -> (f32, f32) {
        if absolute {
            return map_point(tf, (rx * HUNDREDTH, ry * HUNDREDTH));
        }
        let local = if let (Some(b), Some((vx, vy, vw, vh))) = (box_opt, vb_opt) {
            let x = if b.w > 0.01 {
                b.x + (rx - vx) / vw * b.w
            } else {
                // 1/100th mm fallback in ODF viewBox
                b.x + (rx - vx) * HUNDREDTH
            };
            let y = if b.h > 0.01 {
                b.y + (ry - vy) / vh * b.h
            } else {
                b.y + (ry - vy) * HUNDREDTH
            };
            (x, y)
        } else {
            (rx, ry)
        };
        map_point(tf, local)
    };

    let mut raw_pts: Vec<(f32, f32)> = Vec::new();
    let mut idx = 0;
    let mut cmd = 'M';
    let mut last = (0.0_f32, 0.0_f32);
    while idx < tokens.len() && raw_pts.len() < 256 {
        let tok = &tokens[idx];
        if tok.len() == 1 && tok.as_bytes()[0].is_ascii_alphabetic() {
            cmd = tok.as_bytes()[0] as char;
            idx += 1;
            if matches!(cmd, 'Z' | 'z') {
                break;
            }
            continue;
        }
        let next_num = |at: usize| tokens.get(at).and_then(|s| num(s).ok());
        match cmd {
            'M' | 'L' => {
                let (Some(x), Some(y)) = (next_num(idx), next_num(idx + 1)) else {
                    break;
                };
                last = (x, y);
                raw_pts.push(map_raw(last));
                idx += 2;
                if cmd == 'M' {
                    cmd = 'L';
                }
            }
            'm' | 'l' => {
                let (Some(dx), Some(dy)) = (next_num(idx), next_num(idx + 1)) else {
                    break;
                };
                last = (last.0 + dx, last.1 + dy);
                raw_pts.push(map_raw(last));
                idx += 2;
                if cmd == 'm' {
                    cmd = 'l';
                }
            }
            'H' => {
                let Some(x) = next_num(idx) else { break };
                last.0 = x;
                raw_pts.push(map_raw(last));
                idx += 1;
            }
            'h' => {
                let Some(dx) = next_num(idx) else { break };
                last.0 += dx;
                raw_pts.push(map_raw(last));
                idx += 1;
            }
            'V' => {
                let Some(y) = next_num(idx) else { break };
                last.1 = y;
                raw_pts.push(map_raw(last));
                idx += 1;
            }
            'v' => {
                let Some(dy) = next_num(idx) else { break };
                last.1 += dy;
                raw_pts.push(map_raw(last));
                idx += 1;
            }
            'C' => {
                // Keep cubic endpoint so polyline waypoint chain stays connected.
                let (Some(x), Some(y)) = (next_num(idx + 4), next_num(idx + 5)) else {
                    break;
                };
                last = (x, y);
                raw_pts.push(map_raw(last));
                idx += 6;
            }
            'c' => {
                let (Some(dx), Some(dy)) = (next_num(idx + 4), next_num(idx + 5)) else {
                    break;
                };
                last = (last.0 + dx, last.1 + dy);
                raw_pts.push(map_raw(last));
                idx += 6;
            }
            _ => break,
        }
    }
    if raw_pts.len() <= 2 {
        vec![]
    } else {
        raw_pts[1..raw_pts.len() - 1].to_vec()
    }
}

fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("data:image/png")
    } else if bytes.starts_with(b"\xFF\xD8\xFF") {
        Some("data:image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("data:image/gif")
    } else if bytes.starts_with(b"BM") {
        Some("data:image/bmp")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("data:image/webp")
    } else {
        let trimmed = bytes
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .map_or(&[][..], |i| &bytes[i..]);
        (trimmed.starts_with(b"<svg") || trimmed.starts_with(b"<?xml"))
            .then_some("data:image/svg+xml")
    }
}

fn has_odf_macros_in_package(pkg: &Package) -> bool {
    pkg.names().any(|name| {
        let lower = name.to_ascii_lowercase();
        lower.starts_with("basic/")
            || lower.starts_with("scripts/")
            || lower.ends_with("vbaproject.bin")
    })
}

fn has_odf_macros_in_xml(root: Node) -> bool {
    root.descendants()
        .any(|n| tag(n) == "scripts" && n.children().any(|c| c.is_element()))
}

/// Rosoom's own copy of the diagram in a package, if no other program has
/// changed the drawing since.
pub(crate) fn own_copy(pkg: &Package) -> Option<String> {
    use crate::write::{CHECK, COPY, check};
    if !pkg.names().any(|n| n == COPY) {
        return None;
    }
    let expected = pkg.read(CHECK, 64).ok()?;
    let read = |name| pkg.read(name, crate::MAX_DOCUMENT_BYTES).ok();
    let (content, styles) = (read("content.xml")?, read("styles.xml")?);
    if check(&[&content, &styles]).as_bytes() != expected {
        return None;
    }
    String::from_utf8(read(COPY)?).ok()
}

/// The same in a flat file.
fn own_flat_copy<'a>(text: &str, root: Node<'a, '_>) -> Option<&'a str> {
    use crate::write::{OWN, check};
    let own = root
        .last_element_child()
        .filter(|n| n.has_tag_name((OWN, "diagram")))?;
    let range = own.range();
    let around = [
        &text.as_bytes()[..range.start],
        &text.as_bytes()[range.end..],
    ];
    (own.attribute((OWN, "check"))? == check(&around)).then(|| own.text())?
}

impl DiagramSession {
    /// Rosoom wrote this OpenDocument drawing, and no other program has changed
    /// it since. Then nothing is in it that a new one would lack.
    pub fn is_own_odg(bytes: &[u8]) -> bool {
        if bytes.starts_with(b"PK") {
            return Package::open(bytes).is_ok_and(|pkg| own_copy(&pkg).is_some());
        }
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        std::str::from_utf8(bytes).is_ok_and(|text| {
            parse_xml(text, MAX_ODF_NODES)
                .is_ok_and(|doc| own_flat_copy(text, doc.root_element()).is_some())
        })
    }

    /// Import an OpenDocument Drawing (`.odg` ZIP archive or flat ODF drawing
    /// XML) into a full editable [`DiagramSession`], returning the session and
    /// any unsupported ODF constructs omitted during conversion.
    pub fn from_odg(bytes: &[u8]) -> Result<(Self, Vec<Unshown>)> {
        ensure!(
            bytes.len() <= crate::MAX_DOCUMENT_BYTES,
            crate::FILE_TOO_LARGE
        );
        let mut unshown = Vec::new();
        let mut catalog = OdgCatalog::default();

        if bytes.starts_with(b"PK") {
            let pkg = Package::open(bytes)?;
            if has_odf_macros_in_package(&pkg) {
                unshown.push(Unshown {
                    page: 0,
                    part: Part::Macros,
                    name: String::new(),
                });
            } else if let Some(copy) = own_copy(&pkg)
                && let Ok(session) = Self::from_drawio(copy.as_bytes())
            {
                return Ok((session, unshown));
            }
            if let Ok(styles_bytes) = pkg.read("styles.xml", 4 * XML_LIMIT)
                && let Ok(styles_str) = String::from_utf8(styles_bytes)
                && let Ok(styles_doc) = parse_xml(&styles_str, USUAL.nodes)
            {
                catalog.ingest(styles_doc.root_element());
            }
            let content_bytes = pkg
                .read("content.xml", USUAL.xml)
                .map_err(|why| anyhow::anyhow!("content.xml: {why:?}"))?;
            let content_str = String::from_utf8(content_bytes)?;
            let content_doc = parse_xml(&content_str, MAX_ODF_NODES)?;
            let root = content_doc.root_element();
            if has_odf_macros_in_xml(root) && !unshown.iter().any(|u| u.part == Part::Macros) {
                unshown.push(Unshown {
                    page: 0,
                    part: Part::Macros,
                    name: String::new(),
                });
            }
            catalog.ingest(root);
            let mxfile = convert_odg_pages(root, Some(&pkg), &catalog, &mut unshown)?;
            let session = Self::from_drawio(mxfile.as_bytes())?;
            return Ok((session, unshown));
        }

        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let content_str = std::str::from_utf8(bytes)?;
        let content_doc = parse_xml(content_str, MAX_ODF_NODES)?;
        let root = content_doc.root_element();
        ensure!(
            matches!(tag(root), "document" | "document-content"),
            "not an OpenDocument drawing"
        );
        // A flat text or table is the same kind of file.
        ensure!(
            tag(root) == "document-content" || find_drawing(root),
            "not an OpenDocument drawing"
        );
        if has_odf_macros_in_xml(root) {
            unshown.push(Unshown {
                page: 0,
                part: Part::Macros,
                name: String::new(),
            });
        } else if let Some(copy) = own_flat_copy(content_str, root)
            && let Ok(session) = Self::from_drawio(copy.as_bytes())
        {
            return Ok((session, unshown));
        }
        catalog.ingest(root);
        let mxfile = convert_odg_pages(root, None, &catalog, &mut unshown)?;
        let session = Self::from_drawio(mxfile.as_bytes())?;
        Ok((session, unshown))
    }
}

/// Does this look like a flat OpenDocument file, by its first tag?
pub(crate) fn is_flat(text: &str) -> bool {
    let head = &text[..text.floor_char_boundary(4096)];
    head.contains("<office:document ")
}

/// Does this document hold a drawing, and not a text or a table?
fn find_drawing(root: Node) -> bool {
    let body = root.children().filter(|n| tag(*n) == "body");
    body.flat_map(|b| b.children()).any(|n| tag(n) == "drawing")
}

fn convert_odg_pages<'p>(
    root: Node,
    pkg: Option<&Package<'p>>,
    catalog: &OdgCatalog,
    unshown: &mut Vec<Unshown>,
) -> Result<String> {
    let all_pages: Vec<Node> = root
        .descendants()
        .filter(|n| {
            tag(*n) == "page"
                && !n
                    .ancestors()
                    .any(|a| matches!(tag(a), "master-styles" | "notes" | "handout-master"))
        })
        .collect();
    if all_pages.is_empty() && tag(root) == "document" {
        // Nobody has drawn in it yet.
        return Ok(concat!(
            r#"<mxfile><diagram id="odg-0" name="Page 1"><mxGraphModel pageWidth="794" "#,
            r#"pageHeight="1123"><root><mxCell id="0"/><mxCell id="1" parent="0"/></root>"#,
            r#"</mxGraphModel></diagram></mxfile>"#
        )
        .to_owned());
    }
    ensure!(!all_pages.is_empty(), "ODG document has no drawing pages");

    let mut page_destinations = HashMap::new();
    for (idx, pnode) in all_pages.iter().take(MAX_ODG_PAGES).enumerate() {
        let pname = field(*pnode, "name")
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Page {}", idx + 1));
        page_destinations.entry(pname).or_insert(idx);
        if let Some(pid) = field(*pnode, "id") {
            page_destinations.entry(pid.to_owned()).or_insert(idx);
        }
    }
    if all_pages.len() > MAX_ODG_PAGES {
        for extra in &all_pages[MAX_ODG_PAGES..] {
            if unshown.len() < MAX_UNSHOWN {
                unshown.push(Unshown {
                    page: MAX_ODG_PAGES - 1,
                    part: Part::Page,
                    name: field(*extra, "name")
                        .unwrap_or("")
                        .chars()
                        .take(64)
                        .collect(),
                });
            }
        }
    }

    let mut out = String::from("<mxfile>");
    for (page_idx, pnode) in all_pages.into_iter().take(MAX_ODG_PAGES).enumerate() {
        let raw_name = field(pnode, "name")
            .filter(|s| !s.is_empty())
            .map(|s| truncate_utf8(s, 128))
            .unwrap_or_else(|| format!("Page {}", page_idx + 1));

        let (mut width, mut height, mut background) = (794.0_f32, 1123.0_f32, None);
        let master = field(pnode, "master-page-name").and_then(|m| catalog.masters.get(m));
        if let Some(layout) = master
            .and_then(|m| m.layout.as_deref())
            .and_then(|l| catalog.layouts.get(l))
        {
            width = layout.width;
            height = layout.height;
            background = layout.background;
        }
        let page_style_name =
            field(pnode, "style-name").or_else(|| master.and_then(|m| m.style.as_deref()));
        if let Some(sname) = page_style_name {
            let pstyle = catalog.resolve("drawing-page", Some(sname));
            if pstyle.fill_mode.as_deref() == Some("none") {
                // Keep page-layout background if drawing-page itself did not paint over it.
            } else if let Some(bg) = pstyle.fill_color {
                background = Some(bg);
            }
        }

        out.push_str("<diagram");
        attr(&mut out, "id", &format!("odg-{page_idx}"));
        attr(&mut out, "name", &raw_name);
        write!(
            out,
            "><mxGraphModel pageWidth=\"{width}\" pageHeight=\"{height}\""
        )?;
        if let Some(bg) = background {
            attr(&mut out, "background", &hex_rgb(bg));
        }
        out.push_str("><root><mxCell id=\"0\"/>");

        // Build layers for this page (document-wide layer-set + any page-local layer-set + any ad-hoc layer names referenced on shapes).
        let mut layers: Vec<OdgLayer> = catalog.layers.clone();
        for local_layer in pnode
            .children()
            .filter(|c| tag(*c) == "layer-set")
            .flat_map(|ls| ls.children())
            .filter(|c| tag(*c) == "layer")
        {
            if let Some(lname) = field(local_layer, "name").filter(|s| !s.is_empty())
                && !layers.iter().any(|l| l.name == lname)
                && layers.len() < 256
            {
                layers.push(OdgLayer {
                    name: truncate_utf8(lname, 128),
                    visible: field(local_layer, "display") != Some("none"),
                    locked: matches!(field(local_layer, "protected"), Some("true" | "1")),
                });
            }
        }
        for used_layer in pnode
            .descendants()
            .filter(Node::is_element)
            .filter_map(|el| field(el, "layer"))
        {
            if !used_layer.is_empty()
                && !layers.iter().any(|l| l.name == used_layer)
                && layers.len() < 256
            {
                layers.push(OdgLayer {
                    name: truncate_utf8(used_layer, 128),
                    visible: true,
                    locked: false,
                });
            }
        }
        if layers.is_empty() {
            layers.push(OdgLayer {
                name: String::new(),
                visible: true,
                locked: false,
            });
        }

        let mut layer_ids = HashMap::new();
        let mut default_layer_id = String::from("1");
        for (li, layer) in layers.iter().enumerate() {
            let lid = format!("L{}", li + 1);
            if li == 0 {
                default_layer_id.clone_from(&lid);
            }
            if !layer.name.is_empty() {
                layer_ids.insert(layer.name.clone(), lid.clone());
            }
            write!(
                out,
                "<mxCell id=\"{lid}\" parent=\"0\" visible=\"{}\" locked=\"{}\"",
                u8::from(layer.visible),
                u8::from(layer.locked)
            )?;
            attr(&mut out, "value", &layer.name);
            out.push_str("/>");
        }
        // Prefer an unlocked, visible layer (`layout` if present) as fallback default layer.
        if let Some(layout_id) = layer_ids.get("layout") {
            default_layer_id.clone_from(layout_id);
        } else if let Some((idx, _)) = layers
            .iter()
            .enumerate()
            .find(|(_, l)| l.visible && !l.locked)
        {
            default_layer_id = format!("L{}", idx + 1);
        }

        let mut builder = PageBuilder {
            page_idx,
            pkg,
            catalog,
            page_destinations: &page_destinations,
            unshown,
            layer_ids,
            default_layer_id: default_layer_id.clone(),
            shape_map: HashMap::new(),
            pending_edges: Vec::new(),
            cells_xml: String::new(),
            next_cell: 0,
            pictures: 0,
            holders: Vec::new(),
        };
        builder.visit_children(
            pnode,
            &default_layer_id,
            (0., 0.),
            None,
            LocalTransform::identity(),
            None,
            0,
        )?;
        builder.flush_edges()?;
        out.push_str(&builder.cells_xml);
        out.push_str("</root></mxGraphModel></diagram>");
        ensure!(
            out.len() <= crate::MAX_DOCUMENT_BYTES,
            "ODG expansion budget"
        );
    }
    out.push_str("</mxfile>");
    Ok(out)
}
