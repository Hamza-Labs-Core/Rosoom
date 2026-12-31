// SPDX-License-Identifier: MPL-2.0
//! Plug-in and VBA macro detection (#127): detect draw.io plug-ins, `<script>`
//! elements, `javascript:` URIs, and Visio VBA macro streams without ever
//! executing or fetching them, and build accessible bilingual EN/AR notices.

use crate::formats::{USUAL, office::Package};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::DeflateDecoder;
use roxmltree::{Document as Xml, Node};
use std::io::Read;

/// Maximum plug-in identifiers listed by name before summarizing the rest.
const MAX_PLUGIN_NAMES: usize = 8;
/// Maximum byte length of a single displayed plug-in identifier.
const MAX_PLUGIN_NAME_BYTES: usize = 96;

/// Untrusted plug-ins, scripts, or macros detected in an opened diagram file.
///
/// Rosoom never fetches or runs any of these constructs; they remain inert in
/// memory and are preserved untouched when saving back to the original format.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptNotice {
    /// Requested draw.io plug-in names or URLs (`plugins=...`, `customPlugins=...`).
    pub plugins: Vec<String>,
    /// Embedded `<script>` tags, HTML `<script` fragments, or `javascript:` links.
    pub scripts: usize,
    /// Visio VBA macro project or macro-enabled package (`vbaProject.bin`, `.vsdm`/`.vssm`/`.vstm`).
    pub vba_macros: bool,
}

/// True when `ext` (case-insensitive, without leading dot) is a Visio OPC package extension.
pub fn is_visio_extension(ext: &str) -> bool {
    matches!(
        ext.trim_start_matches('.').to_ascii_lowercase().as_str(),
        "vsdx" | "vsdm" | "vssx" | "vssm" | "vstx" | "vstm"
    )
}

/// True when `ext` (case-insensitive, without leading dot) is a macro-enabled Visio extension.
pub fn is_visio_macro_extension(ext: &str) -> bool {
    matches!(
        ext.trim_start_matches('.').to_ascii_lowercase().as_str(),
        "vsdm" | "vssm" | "vstm"
    )
}

/// True when a ZIP part path inside a Visio package belongs to an embedded VBA macro project.
pub(crate) fn is_visio_vba_part(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "visio/vbaproject.bin"
            | "visio/vbaprojectsignature.bin"
            | "visio/vbadata.xml"
            | "visio/_rels/vbaproject.bin.rels"
    )
}

impl ScriptNotice {
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty() && self.scripts == 0 && !self.vba_macros
    }

    /// Inspect `bytes` (and optional file extension / filename) for draw.io plug-ins,
    /// `<script>` tags, `javascript:` URIs, or Visio VBA macros without mutating or
    /// executing anything. Never panics on malformed or hostile bytes.
    pub fn detect(bytes: &[u8], extension_or_name: Option<&str>) -> Self {
        let mut out = Self::default();
        if bytes.is_empty() || bytes.len() > crate::MAX_DOCUMENT_BYTES {
            return out;
        }
        let ext = extension_or_name.map(|s| {
            s.rsplit_once('.')
                .map_or(s, |(_, e)| e)
                .to_ascii_lowercase()
        });
        if ext.as_deref().is_some_and(is_visio_macro_extension) && bytes.starts_with(b"PK") {
            out.vba_macros = true;
        }
        if bytes.starts_with(b"PK") {
            detect_zip(bytes, &mut out);
            return out;
        }
        let extracted;
        let text = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            let Ok(xml) = crate::formats::drawio::png(bytes) else {
                return out;
            };
            extracted = xml;
            extracted.as_str()
        } else if crate::formats::pdf::is(bytes) {
            let Ok(xml) = crate::formats::pdf::diagram(bytes) else {
                return out;
            };
            extracted = xml;
            extracted.as_str()
        } else if let Ok(s) = std::str::from_utf8(bytes) {
            s
        } else {
            return out;
        };
        detect_xml_text(text, 0, &mut out);
        out
    }

    /// Accessible, BiDi-safe notice in English (`rtl = false`) or Arabic (`rtl = true`).
    /// Returns an empty string when [`Self::is_empty`] is true.
    pub fn message(&self, rtl: bool, view_only: bool) -> String {
        if self.is_empty() {
            return String::new();
        }
        let tail = match (rtl, view_only) {
            (false, false) => "kept untouched in the file on save, never run in Rosoom.",
            (false, true) => "never run in Rosoom; the file on disk stays untouched.",
            (true, false) => "تبقى كما هي في الملف عند الحفظ ولا يشغّلها رسوم أبدًا.",
            (true, true) => "لا يشغّلها رسوم أبدًا ويبقى الملف على القرص دون تغيير.",
        };
        let mut parts = Vec::new();
        if !self.plugins.is_empty() {
            let shown = format_plugin_list(&self.plugins, rtl);
            parts.push(if rtl {
                format!("إضافات مطلوبة ({shown})")
            } else {
                format!("plug-ins requested ({shown})")
            });
        }
        if self.scripts > 0 {
            parts.push(if rtl {
                if self.scripts == 1 {
                    "نص برمجي مضمّن (1)".to_owned()
                } else {
                    format!("نصوص برمجية مضمّنة ({})", self.scripts)
                }
            } else if self.scripts == 1 {
                "embedded script (1)".to_owned()
            } else {
                format!("embedded scripts ({})", self.scripts)
            });
        }
        if self.vba_macros {
            parts.push(if rtl {
                "وحدات ماكرو Visio VBA".to_owned()
            } else {
                "Visio VBA macros".to_owned()
            });
        }
        if rtl {
            format!("تنبيه الأمان — {}: {tail}", parts.join("، "))
        } else {
            let joined = parts.join(", ");
            let mut chars = joined.chars();
            let head = match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            };
            format!("{head}: {tail}")
        }
    }

    fn push_plugin(&mut self, raw: &str) {
        for item in raw
            .split([';', ','])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let clean: String = item.chars().filter(|c| !c.is_control()).collect();
            if clean.is_empty() {
                continue;
            }
            let cut = clean.floor_char_boundary(MAX_PLUGIN_NAME_BYTES);
            let entry = if cut < clean.len() {
                format!("{}…", &clean[..cut])
            } else {
                clean
            };
            if !self.plugins.contains(&entry) && self.plugins.len() < 64 {
                self.plugins.push(entry);
            }
        }
    }
}

fn format_plugin_list(plugins: &[String], rtl: bool) -> String {
    let take = plugins.len().min(MAX_PLUGIN_NAMES);
    let quoted: Vec<String> = plugins[..take]
        .iter()
        .map(|name| {
            if rtl {
                format!("«\u{2068}{name}\u{2069}»")
            } else {
                format!("“\u{2068}{name}\u{2069}”")
            }
        })
        .collect();
    let sep = if rtl { "، " } else { ", " };
    let mut out = quoted.join(sep);
    if plugins.len() > take {
        let more = plugins.len() - take;
        if rtl {
            out.push_str(&format!(" +{more}"));
        } else {
            out.push_str(&format!(" +{more} more"));
        }
    }
    out
}

fn detect_zip(bytes: &[u8], out: &mut ScriptNotice) {
    let Ok(pkg) = Package::open(bytes) else {
        return;
    };
    for name in pkg.names() {
        let lower = name.to_ascii_lowercase();
        if is_visio_vba_part(&lower)
            || lower.ends_with("/vbaproject.bin")
            || lower == "vbaproject.bin"
        {
            out.vba_macros = true;
            return;
        }
    }
    if let Ok(types_bytes) = pkg.read("[Content_Types].xml", 512 * 1024)
        && let Ok(types_str) = std::str::from_utf8(&types_bytes)
        && (contains_ascii_nocase(types_str.as_bytes(), b"vbaproject")
            || contains_ascii_nocase(types_str.as_bytes(), b"macroenabled"))
    {
        out.vba_macros = true;
    }
}

/// Fast ASCII case-insensitive substring search starting at `from`, with zero heap allocation.
fn find_ascii_nocase(haystack: &[u8], from: usize, needle_lower: &[u8]) -> Option<usize> {
    if needle_lower.is_empty() || haystack.len().saturating_sub(from) < needle_lower.len() {
        return None;
    }
    let first = needle_lower[0];
    let first_upper = first.to_ascii_uppercase();
    let end = haystack.len() - needle_lower.len();
    let mut i = from;
    while i <= end {
        let b = haystack[i];
        if (b == first || b == first_upper)
            && haystack[i..i + needle_lower.len()]
                .iter()
                .zip(needle_lower)
                .all(|(a, b)| a.to_ascii_lowercase() == *b)
        {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Fast ASCII case-insensitive substring scan with zero heap allocation.
fn contains_ascii_nocase(haystack: &[u8], needle_lower: &[u8]) -> bool {
    find_ascii_nocase(haystack, 0, needle_lower).is_some()
}

/// True only when `bytes` contains an `<svg ... content=...>` wrapper or a `<diagram>`
/// element whose body is non-XML text (such as deflate+base64 draw.io diagram data).
/// Avoids re-parsing large uncompressed `<mxfile>` documents when no script/plug-in
/// keyword appears anywhere in the raw XML.
fn might_have_compressed_diagram(bytes: &[u8]) -> bool {
    let head_end = bytes.len().min(1024);
    if contains_ascii_nocase(&bytes[..head_end], b"<svg")
        && contains_ascii_nocase(bytes, b"content=")
    {
        return true;
    }
    let mut cursor = 0;
    while let Some(pos) = find_ascii_nocase(bytes, cursor, b"<diagram") {
        let after_tag = pos + b"<diagram".len();
        cursor = after_tag;
        let Some(&next) = bytes.get(after_tag) else {
            break;
        };
        if !next.is_ascii_whitespace() && next != b'>' && next != b'/' {
            continue;
        }
        // Advance to closing '>' of `<diagram ...>`, respecting quoted attribute values.
        let mut i = after_tag;
        let mut quote = 0u8;
        while i < bytes.len() {
            let c = bytes[i];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'>' {
                break;
            }
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let self_closing = i > after_tag && bytes[i - 1] == b'/';
        cursor = i + 1;
        if self_closing {
            continue;
        }
        let mut body = i + 1;
        while body < bytes.len() && bytes[body].is_ascii_whitespace() {
            body += 1;
        }
        if let Some(&first_body) = bytes.get(body)
            && first_body != b'<'
        {
            return true;
        }
    }
    false
}

fn detect_xml_text(text: &str, depth: usize, out: &mut ScriptNotice) {
    if depth > 2 {
        return;
    }
    let raw = text.as_bytes();
    let has_keyword = contains_ascii_nocase(raw, b"plugin")
        || contains_ascii_nocase(raw, b"script")
        || contains_ascii_nocase(raw, b"javascript:");
    if !has_keyword && !might_have_compressed_diagram(raw) {
        return;
    }
    let Ok(doc) = Xml::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: USUAL.nodes,
            allow_dtd: false,
            ..Default::default()
        },
    ) else {
        return;
    };
    let root = doc.root_element();
    if root.tag_name().name() == "svg"
        && let Some(content) = root.attribute("content")
        && content.len() <= USUAL.file
    {
        detect_xml_text(content, depth + 1, out);
    }
    inspect_tree(root, has_keyword, out);
}

fn inspect_tree(root: Node<'_, '_>, inspect_outer: bool, out: &mut ScriptNotice) {
    let mut total_expanded = 0usize;
    if inspect_outer {
        for node in root.descendants().filter(|n| n.is_element()) {
            inspect_element(node, out);
        }
    }
    if root.tag_name().name() == "mxfile" {
        for (index, diagram) in root
            .children()
            .filter(|n| crate::preserve::is_page(*n))
            .enumerate()
        {
            if index >= 64 {
                break;
            }
            if !inspect_outer {
                inspect_element(diagram, out);
            }
            if diagram.first_element_child().is_none()
                && let Some(payload) = diagram.text().map(str::trim)
                && !payload.is_empty()
                && !payload.starts_with('<')
                && let Some(expanded) =
                    expand_compressed_diagram(payload, USUAL.file.saturating_sub(total_expanded))
            {
                total_expanded = total_expanded.saturating_add(expanded.len());
                let raw = expanded.as_bytes();
                if (contains_ascii_nocase(raw, b"plugin")
                    || contains_ascii_nocase(raw, b"script")
                    || contains_ascii_nocase(raw, b"javascript:"))
                    && let Ok(inner) = Xml::parse_with_options(
                        &expanded,
                        roxmltree::ParsingOptions {
                            nodes_limit: USUAL.nodes,
                            allow_dtd: false,
                            ..Default::default()
                        },
                    )
                {
                    for node in inner
                        .root_element()
                        .descendants()
                        .filter(|n| n.is_element())
                    {
                        inspect_element(node, out);
                    }
                }
            }
        }
    }
}

fn expand_compressed_diagram(payload: &str, budget: usize) -> Option<String> {
    if budget == 0 || payload.len() > USUAL.file {
        return None;
    }
    let compact: String = payload.split_whitespace().collect();
    let decoded = STANDARD.decode(compact).ok()?;
    let limit = budget.min(decoded.len().saturating_mul(150));
    let mut stream = DeflateDecoder::new(&decoded[..]);
    let mut raw = Vec::new();
    stream
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut raw)
        .ok()?;
    if raw.len() > limit || (raw.len() as u64) > stream.total_in().saturating_mul(150) {
        return None;
    }
    if raw.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'<') {
        String::from_utf8(raw).ok()
    } else {
        percent_encoding::percent_decode(&raw)
            .decode_utf8()
            .ok()
            .map(|s| s.into_owned())
    }
}

fn inspect_element(node: Node<'_, '_>, out: &mut ScriptNotice) {
    let name = node.tag_name().name();
    if name.eq_ignore_ascii_case("script") {
        out.scripts = out.scripts.saturating_add(1);
    } else if name.eq_ignore_ascii_case("plugin") {
        if let Some(url) = node
            .attribute("url")
            .or_else(|| node.attribute("src"))
            .or_else(|| node.attribute("name"))
            .or_else(|| node.attribute("id"))
        {
            out.push_plugin(url);
        } else if let Some(text) = node.text().map(str::trim).filter(|s| !s.is_empty()) {
            out.push_plugin(text);
        } else {
            out.push_plugin("plugin");
        }
    }
    for attr in node.attributes() {
        let key = attr.name();
        let val = attr.value().trim();
        if val.is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("plugins")
            || key.eq_ignore_ascii_case("plugin")
            || key.eq_ignore_ascii_case("customplugins")
            || key.eq_ignore_ascii_case("pluginurl")
        {
            out.push_plugin(val);
            continue;
        }
        if matches!(key, "link" | "href") && starts_with_javascript_scheme(val) {
            out.scripts = out.scripts.saturating_add(1);
            continue;
        }
        if matches!(key, "value" | "label") && contains_html_script(val) {
            out.scripts = out.scripts.saturating_add(1);
        }
    }
}

fn starts_with_javascript_scheme(s: &str) -> bool {
    let trimmed = s.trim_start();
    trimmed
        .get(..11)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("javascript:"))
}

fn contains_html_script(s: &str) -> bool {
    let raw = s.as_bytes();
    contains_ascii_nocase(raw, b"<script") || contains_ascii_nocase(raw, b"&lt;script")
}
