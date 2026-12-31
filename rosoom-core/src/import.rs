// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust, offline, memory-bounded importers for Excalidraw, GraphML,
//! Gliffy, Lucidchart, and Miro diagram exports (Story #123).
//!
//! No importer ever makes network requests or executes embedded scripts.
//! Unsupported vendor-specific widgets are counted honestly in English and
//! Arabic so users see an exact, BiDi-safe summary when opening a file.

mod dot;
mod excalidraw;
mod gliffy;
mod graphml;
mod lucidchart;
mod mermaid;
mod miro;

use crate::{
    Arrow, Box2, Color, INK,
    edit::{
        CellData, DiagramEdge, DiagramNode, DiagramPage, DiagramSession, Layer, MAX_COORD,
        MAX_LABEL_BYTES, MAX_PAGES, MAX_SESSION_TEXT_BYTES, NodeKind, Paper, Port, RouteKind,
        Terminal, label_rtl,
    },
};
use anyhow::{Result, bail, ensure};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};

/// Maximum JSON payload accepted by offline importers (16 MiB).
pub(crate) const MAX_IMPORT_JSON_BYTES: usize = 16 * 1024 * 1024;
/// Maximum XML payload accepted by direct GraphML / Miro-SVG import (8 MiB).
pub(crate) const MAX_IMPORT_XML_BYTES: usize = 8 * 1024 * 1024;
/// Maximum Mermaid or Graphviz text accepted (4 MiB).
pub(crate) const MAX_IMPORT_TEXT_BYTES: usize = 4 * 1024 * 1024;
/// Maximum JSON nesting depth before parsing (protects 1 MiB Windows thread stacks).
pub(crate) const MAX_JSON_DEPTH: usize = 64;
/// Maximum shapes + connectors imported per page.
pub(crate) const MAX_ITEMS_PER_PAGE: usize = 4_000;
/// Maximum polyline/freedraw waypoints retained on a single connector or outline.
pub(crate) const MAX_WAYPOINTS: usize = 256;

/// Recognized third-party diagram tool format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportSource {
    Excalidraw,
    GraphMl,
    Gliffy,
    Lucidchart,
    Miro,
    /// A flowchart written as Mermaid text.
    Mermaid,
    /// Another chart written as Mermaid text, such as a sequence diagram.
    MermaidOther,
    Graphviz,
}

impl ImportSource {
    pub fn name_en(self) -> &'static str {
        match self {
            Self::Excalidraw => "Excalidraw",
            Self::GraphMl => "GraphML",
            Self::Gliffy => "Gliffy",
            Self::Lucidchart => "Lucidchart",
            Self::Miro => "Miro",
            Self::Mermaid | Self::MermaidOther => "Mermaid",
            Self::Graphviz => "Graphviz",
        }
    }

    pub fn name_ar(self) -> &'static str {
        self.name_en()
    }
}

/// Count and bilingual description of an unsupported vendor-specific widget omitted during import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsupportedWidget {
    pub name_en: String,
    pub name_ar: String,
    pub count: usize,
}

/// Result of importing a third-party diagram file offline into an editable [`DiagramSession`].
#[derive(Clone, Debug)]
pub struct ImportedDiagram {
    pub source: ImportSource,
    pub session: DiagramSession,
    pub unsupported: Vec<UnsupportedWidget>,
}

impl ImportedDiagram {
    pub fn has_unsupported(&self) -> bool {
        !self.unsupported.is_empty()
    }

    /// The file can be written again from the diagram: its format has a writer,
    /// and all that was in it is shown.
    pub fn can_be_saved_back(&self) -> bool {
        matches!(self.source, ImportSource::Mermaid | ImportSource::Graphviz)
            && self.unsupported.is_empty()
    }

    /// Accessible bilingual notice listing omitted vendor-specific widgets, or `""` when none were omitted.
    pub fn unsupported_notice(&self, rtl: bool) -> String {
        if self.unsupported.is_empty() {
            return String::new();
        }
        let src = if rtl {
            self.source.name_ar()
        } else {
            self.source.name_en()
        };
        if rtl {
            let list = self
                .unsupported
                .iter()
                .map(|u| format!("{} {}", u.count, u.name_ar))
                .collect::<Vec<_>>()
                .join("، ");
            format!(
                "تم الاستيراد من \u{2068}{src}\u{2069} دون اتصال. عناصر غير مدعومة لم تُستورد: {list}."
            )
        } else {
            let list = self
                .unsupported
                .iter()
                .map(|u| format!("{} {}", u.count, u.name_en))
                .collect::<Vec<_>>()
                .join(", ");
            format!("Imported from {src} offline. Unsupported widgets omitted: {list}.")
        }
    }

    /// Concise status line describing the imported diagram and, if it cannot go
    /// back into its own file, the `.drawio` save target.
    pub fn status_summary(&self, rtl: bool) -> String {
        let shapes: usize = self.session.pages().iter().map(|p| p.nodes.len()).sum();
        let edges: usize = self.session.pages().iter().map(|p| p.edges.len()).sum();
        let src = self.source.name_en();
        if self.can_be_saved_back() {
            return if rtl {
                format!("تم الفتح من \u{2068}{src}\u{2069} ({shapes} شكل، {edges} موصل)")
            } else {
                format!("Opened from {src} ({shapes} shapes, {edges} connectors)")
            };
        }
        if rtl {
            format!(
                "تم الاستيراد من \u{2068}{src}\u{2069} ({shapes} شكل، {edges} موصل) — احفظ بصيغة \u{2068}.drawio\u{2069}"
            )
        } else {
            format!("Imported from {src} ({shapes} shapes, {edges} connectors) — Save as .drawio")
        }
    }
}

/// Inspect `bytes` (and optional `file_name` hint) and import supported foreign formats
/// (`Excalidraw`, `GraphML`, `Gliffy`, `Lucidchart`, `Miro`, `Mermaid`, `Graphviz`).
///
/// Returns `Ok(None)` when `bytes` is a native Rosoom/draw.io/Visio/SVG/Office document
/// rather than one of these formats.
pub fn import_diagram(bytes: &[u8], file_name: Option<&str>) -> Result<Option<ImportedDiagram>> {
    ensure!(
        bytes.len() <= crate::MAX_DOCUMENT_BYTES,
        crate::FILE_TOO_LARGE
    );
    let ext = file_name
        .and_then(|n| n.rsplit_once('.'))
        .map(|(_, e)| e.trim().to_ascii_lowercase());
    let ext_str = ext.as_deref();
    let foreign_ext = matches!(
        ext_str,
        Some(
            "excalidraw"
                | "graphml"
                | "gliffy"
                | "gon"
                | "lucid"
                | "rtb"
                | "mmd"
                | "mermaid"
                | "dot"
                | "gv"
        )
    );

    if bytes.starts_with(b"PK") {
        let imported = import_zip_package(bytes)?;
        if imported.is_none() && matches!(ext_str, Some("lucid" | "rtb")) {
            bail!("unrecognized archive structure");
        }
        return Ok(imported);
    }

    let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let trimmed = stripped.trim_ascii_start();
    if trimmed.is_empty() {
        if foreign_ext {
            bail!("empty diagram file");
        }
        return Ok(None);
    }

    if trimmed.starts_with(b"{") || trimmed.starts_with(b"[") {
        let imported = import_json_bytes(stripped, ext_str)?;
        if imported.is_none() && foreign_ext {
            bail!("unsupported JSON diagram schema");
        }
        return Ok(imported);
    }

    if trimmed.starts_with(b"<") {
        let text = match std::str::from_utf8(stripped) {
            Ok(s) => s,
            Err(e) => {
                if foreign_ext {
                    return Err(e.into());
                }
                return Ok(None);
            }
        };
        if matches!(ext_str, Some("graphml")) || looks_like_graphml(text) {
            ensure!(
                text.len() <= MAX_IMPORT_XML_BYTES,
                crate::formats::XML_TOO_LARGE
            );
            let doc = crate::formats::parse_xml(text, 80_000)?;
            if doc.root_element().tag_name().name() == "graphml" {
                return import_graphml_node(doc.root_element()).map(Some);
            }
            if matches!(ext_str, Some("graphml")) {
                bail!("expected <graphml> root element");
            }
        }
        if looks_like_miro_svg(text) && text.len() <= MAX_IMPORT_XML_BYTES {
            let doc = crate::formats::parse_xml(text, 60_000)?;
            if doc.root_element().tag_name().name() == "svg"
                && let Some(imported) = import_miro_svg_node(text, doc.root_element())?
            {
                return Ok(Some(imported));
            }
        }
        if foreign_ext {
            bail!("unexpected XML root for requested diagram format");
        }
        return Ok(None);
    }

    if let Some(imported) = import_text(stripped, ext_str)? {
        return Ok(Some(imported));
    }
    if foreign_ext {
        bail!("unrecognized diagram file content");
    }
    Ok(None)
}

/// A diagram written as text: Mermaid or Graphviz. Without a file name that
/// says so, only text that can be nothing else is taken for one.
pub(crate) fn import_text(bytes: &[u8], ext: Option<&str>) -> Result<Option<ImportedDiagram>> {
    let (mermaid, dot) = (
        matches!(ext, Some("mmd" | "mermaid")),
        matches!(ext, Some("dot" | "gv")),
    );
    let Ok(text) = std::str::from_utf8(bytes) else {
        ensure!(!mermaid && !dot, "the text is not UTF-8");
        return Ok(None);
    };
    let kind = if dot {
        None
    } else {
        mermaid::kind(text, mermaid)
    };
    if kind.is_none() && !dot && (mermaid || !dot::is_dot(text)) {
        return Ok(None);
    }
    ensure!(bytes.len() <= MAX_IMPORT_TEXT_BYTES, "the text is too long");
    match kind {
        Some(kind) => mermaid::import(text, kind).map(Some),
        None => dot::import(text).map(Some),
    }
}

/// A shape by the name that draw.io has for it, and the style it needs.
pub(crate) fn drawn(key: &str, more: &str) -> (NodeKind, String) {
    let kind = match key {
        "rounded" | "stadium" => NodeKind::RoundedRect,
        "ellipse" | "circle" => NodeKind::Ellipse,
        "rhombus" => NodeKind::Diamond,
        "cylinder" | "cylinder3" => NodeKind::Cylinder,
        "parallelogram" => NodeKind::Parallelogram,
        "text" => NodeKind::TextBox,
        _ => NodeKind::Rectangle,
    };
    let style = match key {
        "parallelogram" if !more.is_empty() => {
            "shape=parallelogram;perimeter=parallelogramPerimeter;whiteSpace=wrap;".to_owned()
        }
        "hexagon" => "shape=hexagon;perimeter=hexagonPerimeter2;whiteSpace=wrap;".to_owned(),
        "trapezoid" => "shape=trapezoid;perimeter=trapezoidPerimeter;whiteSpace=wrap;".to_owned(),
        "step" => "shape=step;perimeter=stepPerimeter;whiteSpace=wrap;".to_owned(),
        "doubleEllipse" => "ellipse;shape=doubleEllipse;whiteSpace=wrap;".to_owned(),
        "triangle" if more.is_empty() => "triangle;whiteSpace=wrap;direction=north;".to_owned(),
        "triangle" => "triangle;whiteSpace=wrap;".to_owned(),
        "rectangle" => String::new(),
        key if kind == NodeKind::Rectangle => format!("shape={key};whiteSpace=wrap;"),
        _ => String::new(),
    };
    (kind, style + more)
}

/// Room for a label, for a shape that comes without a size.
pub(crate) fn fit_label(label: &str, font: f32, key: &str) -> (f32, f32) {
    const WIDEST: usize = 28;
    let lines = || label.lines().map(|l| l.chars().count().max(1));
    let columns = lines().max().unwrap_or(1).min(WIDEST) as f32;
    let rows = lines().map(|n| n.div_ceil(WIDEST)).sum::<usize>().max(1) as f32;
    let (w, h) = (columns * font * 0.62, rows * font * 1.4);
    let (w, h) = match key {
        "rhombus" | "triangle" => (w * 1.6 + 32., h * 1.8 + 32.),
        "ellipse" | "circle" | "doubleEllipse" | "hexagon" | "trapezoid" | "parallelogram"
        | "step" | "cloud" => (w * 1.25 + 40., h * 1.3 + 32.),
        "cylinder" | "cylinder3" => (w + 40., h + 56.),
        "text" => (w + 16., h + 12.),
        _ => (w + 40., h + 32.),
    };
    if matches!(key, "circle" | "doubleEllipse") {
        let side = w.max(h).max(64.);
        return (side, side);
    }
    (w.clamp(96., 640.), h.clamp(52., 4000.))
}

pub(crate) fn import_zip_package(bytes: &[u8]) -> Result<Option<ImportedDiagram>> {
    let pkg = crate::formats::office::Package::open(bytes)?;
    let has_native_office = pkg.names().any(|n| {
        n == "content.xml"
            || n.starts_with("visio/")
            || n.starts_with("word/")
            || n.starts_with("ppt/")
            || n.starts_with("xl/")
    });
    if has_native_office {
        return Ok(None);
    }
    if let Some(lucid) = lucidchart::import_zip(&pkg)? {
        return Ok(Some(lucid));
    }
    if let Some(rtb) = miro::import_rtb_zip(&pkg)? {
        return Ok(Some(rtb));
    }
    Ok(None)
}

pub(crate) fn import_json_bytes(
    bytes: &[u8],
    ext_hint: Option<&str>,
) -> Result<Option<ImportedDiagram>> {
    ensure!(
        bytes.len() <= MAX_IMPORT_JSON_BYTES,
        "JSON diagram too large"
    );
    ensure_json_depth(bytes, MAX_JSON_DEPTH)?;
    let val: serde_json::Value = serde_json::from_slice(bytes)?;

    if excalidraw::matches(&val, ext_hint) {
        return excalidraw::import(&val).map(Some);
    }
    if gliffy::matches(&val, ext_hint) {
        return gliffy::import(&val).map(Some);
    }
    if lucidchart::matches(&val, ext_hint) {
        return lucidchart::import_json(&val).map(Some);
    }
    if miro::matches(&val, ext_hint) {
        return miro::import_json(&val, None).map(Some);
    }
    Ok(None)
}

pub(crate) fn import_graphml_node(root: Node<'_, '_>) -> Result<ImportedDiagram> {
    graphml::import(root)
}

pub(crate) fn import_miro_svg_node(
    raw_xml: &str,
    root: Node<'_, '_>,
) -> Result<Option<ImportedDiagram>> {
    if !looks_like_miro_svg(raw_xml) {
        return Ok(None);
    }
    miro::import_svg(raw_xml, root)
}

fn looks_like_graphml(text: &str) -> bool {
    let head = &text[..text.floor_char_boundary(2048)];
    head.contains("<graphml")
}

fn looks_like_miro_svg(text: &str) -> bool {
    let head = &text[..text.floor_char_boundary(8192)];
    (head.contains("<svg") || head.contains(":svg"))
        && (text.contains("miro") || text.contains("Miro"))
}

/// Fast `O(N)` byte scan rejecting deeply nested JSON before `serde_json` recurses on the call stack.
pub(crate) fn ensure_json_depth(bytes: &[u8], max_depth: usize) -> Result<()> {
    let mut in_str = false;
    let mut escape = false;
    let mut depth = 0usize;
    for &b in bytes {
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' | b'[' => {
                depth += 1;
                ensure!(depth <= max_depth, "JSON nesting exceeds safety limit");
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DashKind {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

impl DashKind {
    pub fn from_name(raw: Option<&str>) -> Self {
        let Some(s) = raw else {
            return Self::Solid;
        };
        let lower = s.trim().to_ascii_lowercase();
        if lower.contains("dot") {
            Self::Dotted
        } else if lower.contains("dash") || lower.contains(',') {
            Self::Dashed
        } else {
            Self::Solid
        }
    }

    pub fn stroke_dash(self) -> Vec<f32> {
        match self {
            Self::Solid => Vec::new(),
            Self::Dashed => vec![6.0, 4.0],
            Self::Dotted => vec![2.0, 3.0],
        }
    }

    pub fn drawio_tokens(self) -> &'static str {
        match self {
            Self::Solid => "",
            Self::Dashed => "dashed=1;",
            Self::Dotted => "dashed=1;dashPattern=1 2;",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum EdgeStyle {
    #[default]
    Straight,
    Orthogonal,
    Curved,
    Outline,
}

#[derive(Default)]
pub(crate) struct UnsupportedTracker {
    items: Vec<UnsupportedWidget>,
    index: HashMap<String, usize>,
}

impl UnsupportedTracker {
    pub fn record(&mut self, name_en: &str, name_ar: &str) {
        let clean_en = sanitize_inline(name_en, 48);
        let clean_ar = sanitize_inline(name_ar, 64);
        if clean_en.is_empty() {
            return;
        }
        if let Some(&idx) = self.index.get(&clean_en) {
            self.items[idx].count = self.items[idx].count.saturating_add(1);
            return;
        }
        if self.items.len() >= 16 {
            let fallback_en = "other vendor widgets".to_string();
            if let Some(&idx) = self.index.get(&fallback_en) {
                self.items[idx].count = self.items[idx].count.saturating_add(1);
            } else {
                let idx = self.items.len();
                self.index.insert(fallback_en.clone(), idx);
                self.items.push(UnsupportedWidget {
                    name_en: fallback_en,
                    name_ar: "عناصر أخرى خاصة بالأداة".to_string(),
                    count: 1,
                });
            }
            return;
        }
        let idx = self.items.len();
        self.index.insert(clean_en.clone(), idx);
        self.items.push(UnsupportedWidget {
            name_en: clean_en,
            name_ar: if clean_ar.is_empty() {
                "عنصر غير مدعوم".to_string()
            } else {
                clean_ar
            },
            count: 1,
        });
    }

    pub fn record_unknown_type(&mut self, raw_type: &str) {
        let clean = sanitize_inline(raw_type, 32);
        if clean.is_empty() {
            self.record("vendor widget", "عنصر خاص بالأداة");
        } else {
            self.record(
                &format!("\u{2068}{clean}\u{2069} widget"),
                &format!("عنصر \u{2068}{clean}\u{2069}"),
            );
        }
    }

    pub fn finish(self) -> Vec<UnsupportedWidget> {
        self.items
    }
}

pub(crate) fn sanitize_inline(raw: &str, max_bytes: usize) -> String {
    let filtered: String = raw
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    let trimmed = filtered.trim();
    trimmed[..trimmed.floor_char_boundary(max_bytes)].to_string()
}

pub(crate) fn truncate_label(raw: &str, remaining_budget: &mut usize) -> String {
    let cleaned: String = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect();
    let trimmed = cleaned.trim();
    let cap = MAX_LABEL_BYTES.min(*remaining_budget);
    let end = trimmed.floor_char_boundary(cap);
    *remaining_budget = remaining_budget.saturating_sub(end);
    trimmed[..end].to_string()
}

/// Strip HTML markup from rich text labels (Gliffy, Miro, Lucidchart) while preserving line breaks.
pub(crate) fn clean_html_text(raw: &str) -> String {
    if !raw.contains('<') && !raw.contains('&') {
        return raw.trim().to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '<' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                if tag.len() < 32 {
                    tag.push(tc);
                }
            }
            let lower = tag.trim().to_ascii_lowercase();
            let name = lower
                .trim_start_matches('/')
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('/');
            let is_closing = lower.starts_with('/');
            if name == "br"
                || (is_closing
                    && matches!(
                        name,
                        "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                    ))
            {
                if !out.ends_with('\n') && !out.is_empty() {
                    out.push('\n');
                }
            } else if !is_closing && name == "li" && !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push(ch);
        }
    }
    let decoded = html_escape::decode_html_entities(&out);
    let normalized = decoded.replace('\u{00a0}', " ");
    normalized
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Parse CSS/hex/rgba colors (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(..)`, `rgba(..)`, named).
pub(crate) fn parse_color(raw: &str) -> Option<Color> {
    let s = raw.trim();
    if s.is_empty()
        || s.eq_ignore_ascii_case("none")
        || s.eq_ignore_ascii_case("transparent")
        || s.eq_ignore_ascii_case("null")
    {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.is_ascii() {
            return None;
        }
        return match hex.len() {
            3 => {
                let v = u16::from_str_radix(hex, 16).ok()?;
                Some([
                    ((v >> 8) * 17) as u8,
                    (((v >> 4) & 15) * 17) as u8,
                    ((v & 15) * 17) as u8,
                    255,
                ])
            }
            4 => {
                let v = u16::from_str_radix(hex, 16).ok()?;
                Some([
                    ((v >> 12) * 17) as u8,
                    (((v >> 8) & 15) * 17) as u8,
                    (((v >> 4) & 15) * 17) as u8,
                    ((v & 15) * 17) as u8,
                ])
            }
            6 => {
                let v = u32::from_str_radix(hex, 16).ok()?;
                Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255])
            }
            8 => {
                let v = u32::from_str_radix(hex, 16).ok()?;
                Some([(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8])
            }
            _ => None,
        };
    }
    if let Some(inner) = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("RGBA("))
        .and_then(|v| v.strip_suffix(')'))
    {
        let mut parts = inner.split(',').map(str::trim);
        let r = parts.next()?.parse::<f32>().ok()?.clamp(0.0, 255.0) as u8;
        let g = parts.next()?.parse::<f32>().ok()?.clamp(0.0, 255.0) as u8;
        let b = parts.next()?.parse::<f32>().ok()?.clamp(0.0, 255.0) as u8;
        let a_raw = parts.next()?.parse::<f32>().ok()?;
        let a = if a_raw <= 1.0 {
            (a_raw.clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            a_raw.clamp(0.0, 255.0).round() as u8
        };
        return if a == 0 { None } else { Some([r, g, b, a]) };
    }
    crate::formats::color(s)
}

pub(crate) fn with_opacity(mut c: Color, factor: f32) -> Color {
    if factor.is_finite() {
        let next = (f32::from(c[3]) * factor.clamp(0.0, 1.0)).round() as u8;
        c[3] = next.max(if c[3] > 0 && factor > 0.01 { 1 } else { 0 });
    }
    c
}

pub(crate) fn downsample_points(pts: Vec<(f32, f32)>, max_pts: usize) -> Vec<(f32, f32)> {
    if pts.len() <= max_pts || max_pts < 2 {
        return pts;
    }
    let mut out = Vec::with_capacity(max_pts);
    let last = pts.len() - 1;
    for i in 0..max_pts {
        let idx = (i * last) / (max_pts - 1);
        let pt = pts[idx];
        if out.last().copied() != Some(pt) {
            out.push(pt);
        }
    }
    if out.last().copied() != pts.last().copied()
        && let Some(&end) = pts.last()
    {
        if out.len() >= max_pts {
            out.pop();
        }
        out.push(end);
    }
    out
}

pub(crate) fn finite_f32(v: Option<f64>, default: f32) -> f32 {
    v.map(|x| x as f32)
        .filter(|x| x.is_finite() && x.abs() <= 1.0e8)
        .unwrap_or(default)
}

#[derive(Clone, Debug)]
pub(crate) struct RawShape {
    pub ext_id: Option<String>,
    pub parent_ext_id: Option<String>,
    pub group_ext_ids: Vec<String>,
    pub kind: NodeKind,
    pub custom_style: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rotation_deg: f32,
    pub label: String,
    pub fill: Option<Color>,
    pub stroke: Color,
    pub stroke_width: f32,
    pub dash: DashKind,
    pub font_size: f32,
    pub text_color: Color,
    pub bold: bool,
    pub is_frame: bool,
    pub layer: usize,
    pub radius: Option<f32>,
    /// A page on the web or a mail address that it opens.
    pub link: Option<String>,
}

impl Default for RawShape {
    fn default() -> Self {
        Self {
            ext_id: None,
            parent_ext_id: None,
            group_ext_ids: Vec::new(),
            kind: NodeKind::Rectangle,
            custom_style: String::new(),
            x: 0.0,
            y: 0.0,
            w: 120.0,
            h: 60.0,
            rotation_deg: 0.0,
            label: String::new(),
            fill: Some([255, 255, 255, 255]),
            stroke: [30, 41, 59, 255],
            stroke_width: 1.5,
            dash: DashKind::Solid,
            font_size: 14.0,
            text_color: INK,
            bold: false,
            is_frame: false,
            layer: 0,
            radius: None,
            link: None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RawEdge {
    pub from_ext: Option<(String, Option<(f32, f32)>)>,
    pub to_ext: Option<(String, Option<(f32, f32)>)>,
    pub from_pt: Option<(f32, f32)>,
    pub to_pt: Option<(f32, f32)>,
    pub waypoints: Vec<(f32, f32)>,
    pub label: String,
    pub label_along: Option<f32>,
    pub stroke: Color,
    pub stroke_width: f32,
    pub dash: DashKind,
    pub start_arrow: Option<Arrow>,
    pub end_arrow: Option<Arrow>,
    pub style: EdgeStyle,
    pub font_size: Option<f32>,
    pub label_color: Option<Color>,
    pub layer: usize,
}

impl Default for RawEdge {
    fn default() -> Self {
        Self {
            from_ext: None,
            to_ext: None,
            from_pt: None,
            to_pt: None,
            waypoints: Vec::new(),
            label: String::new(),
            label_along: None,
            stroke: [30, 41, 59, 255],
            stroke_width: 1.5,
            dash: DashKind::Solid,
            start_arrow: None,
            end_arrow: Some(Arrow::Classic),
            style: EdgeStyle::Straight,
            font_size: None,
            label_color: None,
            layer: 0,
        }
    }
}

pub(crate) struct PageBuilder {
    pub name: String,
    pub background: Option<String>,
    pub explicit_size: Option<(f32, f32)>,
    pub layers: Vec<Layer>,
    pub shapes: Vec<RawShape>,
    pub edges: Vec<RawEdge>,
    pub needs_auto_layout: bool,
    /// The text says which way it goes, and not where the shapes are.
    pub flow: Option<crate::layout::Direction>,
}

impl PageBuilder {
    pub fn new(name: &str) -> Self {
        let clean = sanitize_inline(name, 120);
        Self {
            name: if clean.is_empty() {
                "Page 1".to_string()
            } else {
                clean
            },
            background: None,
            explicit_size: None,
            layers: vec![Layer {
                name: String::new(),
                hidden: false,
                locked: false,
            }],
            shapes: Vec::new(),
            edges: Vec::new(),
            needs_auto_layout: false,
            flow: None,
        }
    }

    pub fn can_add_item(&self) -> bool {
        self.shapes.len() + self.edges.len() < MAX_ITEMS_PER_PAGE
    }

    pub fn add_shape(&mut self, mut shape: RawShape) {
        if !self.can_add_item() {
            return;
        }
        if !shape.x.is_finite() {
            shape.x = 0.0;
        }
        if !shape.y.is_finite() {
            shape.y = 0.0;
        }
        let min_dim = if shape.kind == NodeKind::TextBox {
            12.0
        } else {
            8.0
        };
        shape.w = if shape.w.is_finite() {
            shape.w.abs().clamp(min_dim, 24_000.0)
        } else {
            120.0
        };
        shape.h = if shape.h.is_finite() {
            shape.h.abs().clamp(min_dim, 24_000.0)
        } else {
            60.0
        };
        // Enforce aspect ratio bounds required by `validate_box`.
        if shape.w / shape.h > 500.0 {
            shape.h = (shape.w / 500.0).max(min_dim);
        } else if shape.h / shape.w > 500.0 {
            shape.w = (shape.h / 500.0).max(min_dim);
        }
        shape.rotation_deg = if shape.rotation_deg.is_finite() {
            shape.rotation_deg.rem_euclid(360.0)
        } else {
            0.0
        };
        shape.stroke_width = if shape.stroke_width.is_finite() {
            shape.stroke_width.clamp(0.0, 32.0)
        } else {
            1.5
        };
        shape.font_size = if shape.font_size.is_finite() {
            shape.font_size.clamp(6.0, 128.0)
        } else {
            14.0
        };
        if shape.layer >= self.layers.len() {
            shape.layer = 0;
        }
        self.shapes.push(shape);
    }

    pub fn add_edge(&mut self, mut edge: RawEdge) {
        if !self.can_add_item() {
            return;
        }
        edge.waypoints.retain(|(x, y)| {
            x.is_finite() && y.is_finite() && x.abs() <= 1.0e8 && y.abs() <= 1.0e8
        });
        if edge.waypoints.len() > MAX_WAYPOINTS {
            edge.waypoints = downsample_points(edge.waypoints, MAX_WAYPOINTS);
        }
        edge.from_pt = edge.from_pt.filter(|(x, y)| {
            x.is_finite() && y.is_finite() && x.abs() <= 1.0e8 && y.abs() <= 1.0e8
        });
        edge.to_pt = edge.to_pt.filter(|(x, y)| {
            x.is_finite() && y.is_finite() && x.abs() <= 1.0e8 && y.abs() <= 1.0e8
        });
        edge.stroke_width = if edge.stroke_width.is_finite() {
            edge.stroke_width.clamp(0.5, 32.0)
        } else {
            1.5
        };
        if edge.layer >= self.layers.len() {
            edge.layer = 0;
        }
        self.edges.push(edge);
    }
}

pub(crate) fn build_session(mut builders: Vec<PageBuilder>) -> Result<DiagramSession> {
    if builders.is_empty() {
        builders.push(PageBuilder::new("Page 1"));
    }
    if builders.len() > MAX_PAGES {
        builders.truncate(MAX_PAGES);
    }

    let mut text_budget = MAX_SESSION_TEXT_BYTES.saturating_sub(4096);
    let mut next_id = 2u64;
    let mut pages = Vec::with_capacity(builders.len());
    let mut layout_pages = Vec::new();
    let mut flow_pages = Vec::new();

    for (page_idx, mut b) in builders.into_iter().enumerate() {
        text_budget = text_budget.saturating_sub(b.name.len());
        if b.needs_auto_layout && !b.shapes.is_empty() {
            let cols = ((b.shapes.len() as f32).sqrt().ceil() as usize).max(1);
            for (i, s) in b.shapes.iter_mut().enumerate() {
                let col = i % cols;
                let row = i / cols;
                s.x = 80.0 + col as f32 * 240.0;
                s.y = 80.0 + row as f32 * 140.0;
            }
            layout_pages.push(page_idx);
        }
        if let Some(way) = b.flow.filter(|_| !b.shapes.is_empty()) {
            // Everything starts in the same corner of what holds it.
            for s in &mut b.shapes {
                let inner = s.parent_ext_id.is_some();
                (s.x, s.y) = if inner { (56., 84.) } else { (32., 32.) };
            }
            flow_pages.push((page_idx, way));
        }

        // Compute global coordinate extents across shapes and edge points.
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for s in &b.shapes {
            min_x = min_x.min(s.x);
            min_y = min_y.min(s.y);
            max_x = max_x.max(s.x + s.w);
            max_y = max_y.max(s.y + s.h);
        }
        for e in &b.edges {
            for &(px, py) in e
                .from_pt
                .iter()
                .chain(e.to_pt.iter())
                .chain(e.waypoints.iter())
            {
                min_x = min_x.min(px);
                min_y = min_y.min(py);
                max_x = max_x.max(px);
                max_y = max_y.max(py);
            }
        }

        let (scale, shift_x, shift_y) = if min_x.is_finite() && max_x.is_finite() {
            let span_w = (max_x - min_x).max(1.0);
            let span_h = (max_y - min_y).max(1.0);
            let max_span = span_w.max(span_h);
            let sc = if max_span > 36_000.0 {
                36_000.0 / max_span
            } else {
                1.0
            };
            let sx = if min_x * sc < 24.0 || max_x * sc > 42_000.0 {
                60.0 - min_x * sc
            } else {
                0.0
            };
            let sy = if min_y * sc < 24.0 || max_y * sc > 42_000.0 {
                60.0 - min_y * sc
            } else {
                0.0
            };
            (sc, sx, sy)
        } else {
            (1.0, 0.0, 0.0)
        };

        let map_pt = |(x, y): (f32, f32)| -> (f32, f32) {
            (
                (x * scale + shift_x).clamp(-MAX_COORD + 10.0, MAX_COORD - 10.0),
                (y * scale + shift_y).clamp(-MAX_COORD + 10.0, MAX_COORD - 10.0),
            )
        };

        let content_max_x = if max_x.is_finite() {
            max_x * scale + shift_x + 80.0
        } else {
            1200.0
        };
        let content_max_y = if max_y.is_finite() {
            max_y * scale + shift_y + 80.0
        } else {
            800.0
        };
        let (exp_w, exp_h) = b
            .explicit_size
            .filter(|&(w, h)| w.is_finite() && h.is_finite() && w >= 200.0 && h >= 200.0)
            .unwrap_or((1200.0, 800.0));
        let page_w = content_max_x
            .max(exp_w.min(24_000.0))
            .clamp(400.0, 48_000.0);
        let page_h = content_max_y
            .max(exp_h.min(24_000.0))
            .clamp(300.0, 48_000.0);

        let mut ext_to_id: HashMap<String, u64> = HashMap::new();
        let mut built_nodes: Vec<(DiagramNode, Option<String>, Vec<String>)> =
            Vec::with_capacity(b.shapes.len());

        for s in b.shapes {
            let (nx, ny) = map_pt((s.x, s.y));
            let mut nw = (s.w * scale).clamp(8.0, 36_000.0);
            let mut nh = (s.h * scale).clamp(8.0, 36_000.0);
            if nw / nh > 500.0 {
                nh = (nw / 500.0).max(8.0);
            } else if nh / nw > 500.0 {
                nw = (nh / 500.0).max(8.0);
            }
            let bounds = Box2::new(
                nx.clamp(-40_000.0, 48_000.0 - nw.min(20_000.0)),
                ny.clamp(-40_000.0, 48_000.0 - nh.min(20_000.0)),
                nw,
                nh,
            );
            let id = next_id;
            next_id += 1;
            if let Some(ext) = &s.ext_id
                && !ext.is_empty()
            {
                ext_to_id.entry(ext.clone()).or_insert(id);
            }

            let label = truncate_label(&s.label, &mut text_budget);
            let is_rtl = (!label.is_empty() && label_rtl(None, &label)).then_some(true);
            let mut node = DiagramNode::fresh(id, s.kind, bounds, label, s.layer);
            node.headline = false;
            node.rotation_deg = s.rotation_deg;
            node.rtl = is_rtl;
            node.fill = s.fill;
            node.stroke = s.stroke;
            node.stroke_width = if s.kind == NodeKind::TextBox && s.custom_style.is_empty() {
                0.0
            } else {
                s.stroke_width
            };
            node.font_size = s.font_size;
            node.text_color = s.text_color;
            if let Some(link) = s.link {
                text_budget = text_budget.saturating_sub(link.len());
                node.data = Some(std::sync::Arc::new(CellData {
                    entries: vec![("link".to_owned(), link)],
                    ..Default::default()
                }));
            }
            if s.is_frame {
                node.frame = Some(false);
                node.radius = Some(s.radius.unwrap_or(8.0));
            } else if let Some(r) = s.radius {
                node.radius = Some((r * scale).clamp(1.0, 200.0));
            }

            let dash_tokens = s.dash.drawio_tokens();
            if !s.custom_style.is_empty() || !dash_tokens.is_empty() || s.bold {
                let mut st = if s.custom_style.is_empty() {
                    s.kind.drawio_style().to_string()
                } else {
                    s.custom_style
                };
                if !st.ends_with(';') {
                    st.push(';');
                }
                st.push_str(dash_tokens);
                if s.bold && !st.contains("fontStyle=") {
                    st.push_str("fontStyle=1;");
                }
                node.source_style = st.into();
            }

            built_nodes.push((node, s.parent_ext_id, s.group_ext_ids));
        }

        // Synthesize Excalidraw `groupIds` (where >= 2 siblings share an outermost group id).
        let mut group_members: HashMap<String, Vec<usize>> = HashMap::new();
        for (idx, (_, _, gids)) in built_nodes.iter().enumerate() {
            if let Some(outer) = gids.last()
                && !outer.is_empty()
                && !ext_to_id.contains_key(outer)
            {
                group_members.entry(outer.clone()).or_default().push(idx);
            }
        }
        let mut synth_groups: Vec<(String, DiagramNode)> = Vec::new();
        let mut sorted_group_keys: Vec<String> = group_members
            .keys()
            .filter(|k| group_members[*k].len() >= 2)
            .cloned()
            .collect();
        sorted_group_keys.sort();
        for gkey in sorted_group_keys {
            if built_nodes.len() + synth_groups.len() >= MAX_ITEMS_PER_PAGE {
                break;
            }
            let members = &group_members[&gkey];
            let mut gx0 = f32::INFINITY;
            let mut gy0 = f32::INFINITY;
            let mut gx1 = f32::NEG_INFINITY;
            let mut gy1 = f32::NEG_INFINITY;
            let mut shared_parent: Option<String> = None;
            let mut layer = 0usize;
            for (mi, &idx) in members.iter().enumerate() {
                let nb = built_nodes[idx].0.bounds;
                gx0 = gx0.min(nb.x);
                gy0 = gy0.min(nb.y);
                gx1 = gx1.max(nb.x + nb.w);
                gy1 = gy1.max(nb.y + nb.h);
                if mi == 0 {
                    shared_parent.clone_from(&built_nodes[idx].1);
                    layer = built_nodes[idx].0.layer;
                } else if shared_parent != built_nodes[idx].1 {
                    shared_parent = None;
                }
            }
            let gid = next_id;
            next_id += 1;
            ext_to_id.insert(gkey.clone(), gid);
            let mut gnode = DiagramNode::fresh(
                gid,
                NodeKind::Rectangle,
                Box2::new(gx0, gy0, (gx1 - gx0).max(8.0), (gy1 - gy0).max(8.0)),
                String::new(),
                layer,
            );
            gnode.group = true;
            gnode.fill = None;
            gnode.stroke = [0, 0, 0, 0];
            gnode.stroke_width = 0.0;
            gnode.headline = false;
            for &idx in members {
                built_nodes[idx].1 = Some(gkey.clone());
            }
            synth_groups.push((shared_parent.unwrap_or_default(), gnode));
        }

        let mut all_nodes: Vec<(DiagramNode, Option<String>)> = synth_groups
            .into_iter()
            .map(|(p, n)| (n, (!p.is_empty()).then_some(p)))
            .chain(built_nodes.into_iter().map(|(n, p, _)| (n, p)))
            .collect();

        // Assign `group_id` from `parent_ext_id` and break any cycles or excessive depth (> 16).
        for (node, p_ext) in &mut all_nodes {
            if let Some(ext) = p_ext
                && let Some(&pid) = ext_to_id.get(ext)
                && pid != node.id
            {
                node.group_id = Some(pid);
            }
        }
        let parent_map: HashMap<u64, Option<u64>> =
            all_nodes.iter().map(|(n, _)| (n.id, n.group_id)).collect();
        for (node, _) in &mut all_nodes {
            let mut seen = HashSet::new();
            seen.insert(node.id);
            let mut cur = node.group_id;
            let mut depth = 0usize;
            let mut bad = false;
            while let Some(pid) = cur {
                depth += 1;
                if depth > 16 || !seen.insert(pid) || !parent_map.contains_key(&pid) {
                    bad = true;
                    break;
                }
                cur = parent_map.get(&pid).copied().flatten();
            }
            if bad {
                node.group_id = None;
            }
        }

        // Topological parent-first ordering so every parent precedes its children.
        let by_id: HashMap<u64, usize> = all_nodes
            .iter()
            .enumerate()
            .map(|(i, (n, _))| (n.id, i))
            .collect();
        let mut emitted = vec![false; all_nodes.len()];
        let mut ordered_nodes: Vec<DiagramNode> = Vec::with_capacity(all_nodes.len());
        for i in 0..all_nodes.len() {
            let mut chain = Vec::new();
            let mut cur = i;
            while !emitted[cur] {
                chain.push(cur);
                if let Some(pid) = all_nodes[cur].0.group_id
                    && let Some(&p_idx) = by_id.get(&pid)
                    && !emitted[p_idx]
                {
                    cur = p_idx;
                } else {
                    break;
                }
            }
            for &idx in chain.iter().rev() {
                if !emitted[idx] {
                    emitted[idx] = true;
                    ordered_nodes.push(all_nodes[idx].0.clone());
                }
            }
        }

        let mut page = DiagramPage {
            id: crate::edit::PageId::fresh(),
            live: Default::default(),
            hidden_tags: Default::default(),
            origin: Default::default(),
            visio_layers: Vec::new(),
            background: b.background,
            paper: Paper::default(),
            name: b.name,
            width: page_w,
            height: page_h,
            nodes: ordered_nodes,
            edges: Vec::with_capacity(b.edges.len()),
            layers: b.layers,
            data: None,
        };

        let resolve_end = |ext: Option<(String, Option<(f32, f32)>)>,
                           fallback_pt: Option<(f32, f32)>|
         -> Option<Terminal> {
            if let Some((ref id_str, ratio)) = ext
                && let Some(&nid) = ext_to_id.get(id_str)
            {
                let port = match ratio {
                    Some((rx, ry)) if rx.is_finite() && ry.is_finite() => {
                        Port::at(rx.clamp(0.0, 1.0), ry.clamp(0.0, 1.0))
                    }
                    _ => Port::Floating,
                };
                return Some(Terminal::Node(nid, port));
            }
            fallback_pt.map(|pt| {
                let (px, py) = map_pt(pt);
                Terminal::Point(px, py)
            })
        };

        for raw_e in b.edges {
            let is_outline = raw_e.style == EdgeStyle::Outline;
            let from_term = resolve_end(raw_e.from_ext, raw_e.from_pt);
            let to_term = resolve_end(raw_e.to_ext, raw_e.to_pt);
            let (Some(from_t), Some(to_t)) = (from_term, to_term) else {
                continue;
            };
            let route_kind = match raw_e.style {
                EdgeStyle::Curved => RouteKind::Curved,
                EdgeStyle::Orthogonal => RouteKind::RightAngled,
                EdgeStyle::Straight | EdgeStyle::Outline => RouteKind::Straight,
            };
            let mut edge: DiagramEdge = page.draft(raw_e.layer, from_t, to_t, route_kind);
            edge.id = next_id;
            next_id += 1;
            let label = truncate_label(&raw_e.label, &mut text_budget);
            edge.rtl = (!label.is_empty() && label_rtl(None, &label)).then_some(true);
            edge.label = label;
            if let Some(along) = raw_e.label_along
                && along.is_finite()
            {
                edge.place.along = along.clamp(-1.0, 1.0);
            }
            edge.waypoints = raw_e.waypoints.into_iter().map(map_pt).collect();
            if is_outline
                && matches!((from_t, to_t), (Terminal::Point(ax, ay), Terminal::Point(bx, by)) if (ax - bx).abs() < 1e-3 && (ay - by).abs() < 1e-3)
                && edge.waypoints.is_empty()
            {
                edge.to_point = Some((from_t_xy(from_t).0 + 1.5, from_t_xy(from_t).1));
            }
            edge.auto_route = edge.orthogonal && edge.waypoints.is_empty();
            edge.sleek = route_kind == RouteKind::Curved && !is_outline;
            edge.rounded = if is_outline {
                Some(false)
            } else if edge.orthogonal {
                Some(true)
            } else {
                None
            };
            edge.stroke.color = raw_e.stroke;
            edge.stroke.width = raw_e.stroke_width;
            edge.stroke.dash = raw_e.dash.stroke_dash();
            edge.stroke.start_arrow = !is_outline && raw_e.start_arrow.is_some();
            edge.stroke.start_kind = raw_e.start_arrow.unwrap_or_default();
            edge.stroke.end_arrow = !is_outline && raw_e.end_arrow.is_some();
            edge.stroke.end_kind = raw_e.end_arrow.unwrap_or_default();
            edge.font_size = raw_e.font_size.map(|s| s.clamp(6.0, 96.0));
            edge.label_color = raw_e.label_color;
            edge.label_color_explicit = raw_e.label_color.is_some();
            page.edges.push(edge);
        }

        pages.push(page);
    }

    let mut session = DiagramSession::from_imported_pages(pages, next_id)?;
    for page_idx in layout_pages {
        if session.pages()[page_idx].nodes.len() >= 2 {
            let rtl_nodes = session.pages()[page_idx]
                .nodes
                .iter()
                .filter(|n| n.rtl == Some(true))
                .count();
            let labeled = session.pages()[page_idx]
                .nodes
                .iter()
                .filter(|n| !n.label.is_empty())
                .count();
            let layout = if labeled > 0 && rtl_nodes * 2 >= labeled {
                crate::layout::Layout::RightToLeft
            } else {
                crate::layout::Layout::Layered
            };
            let _ = session.auto_layout(page_idx, layout);
        }
    }
    for (page, way) in flow_pages {
        session.flow_layout(page, way)?;
    }
    session.reset_imported_history();
    Ok(session)
}

fn from_t_xy(t: Terminal) -> (f32, f32) {
    match t {
        Terminal::Point(x, y) => (x, y),
        Terminal::Node(_, _) => (0.0, 0.0),
    }
}
