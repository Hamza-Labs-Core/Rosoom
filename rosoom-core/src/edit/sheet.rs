// SPDX-License-Identifier: MPL-2.0
//! Local `.xlsx` and `.csv` sheet data linking, value-driven data graphic rules
//! (text, fill/stroke colour, RTL-aware data bars, status badges), on-page legend,
//! and `.xlsx` / `.csv` shape data reports (#118).
//!
//! No file paths are persisted in documents, and nothing here reads a file or the
//! network on its own. Tables at a web address are in [`super::remote`].
use super::*;
use crate::write::escape_xml_attr;
use calamine::{Data, Reader, Xlsx};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt::Write as _,
    io::{Cursor, Write},
};

pub(crate) const GRAPHICS_KEY: &str = "rosoomDataGraphicsV1";
/// What a shape's label was before a text rule first wrote over it, so that the
/// next refresh still finds the shape by that label.
const LABEL_KEY: &str = "rosoomLabelKey";
pub(super) const MAX_SHEET_BYTES: usize = 8 * 1024 * 1024;
const MAX_DECOMPRESSED_BYTES: u128 = 64 * 1024 * 1024;
/// Rows below the one with the column names.
pub(super) const MAX_ROWS: usize = 4096;
pub(super) const MAX_COLS: usize = 64;

/// Parsed tabular data from a local `.xlsx` or `.csv` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetTable {
    /// Trimmed header names from the first non-empty row.
    pub headers: Vec<String>,
    /// Validated XML attribute names corresponding 1-to-1 with `headers`.
    pub attributes: Vec<String>,
    /// Data rows following the header row.
    pub rows: Vec<Vec<String>>,
}

/// Condition evaluated against a shape's property value.
#[derive(Clone, Debug, PartialEq)]
pub enum RuleCondition {
    Equals(String),
    NotEquals(String),
    Contains(String),
    AtLeast(f64),
    Below(f64),
    Between(f64, f64),
    NotEmpty,
}

/// Built-in status icon badge style for [`RuleGraphic::Icon`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeKind {
    Ok,
    Warning,
    Error,
    Info,
}

impl BadgeKind {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Ok => "✓",
            Self::Warning => "!",
            Self::Error => "✕",
            Self::Info => "i",
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::Info => "info",
        }
    }

    fn from_code(s: &str) -> Self {
        match s {
            "ok" => Self::Ok,
            "warning" => Self::Warning,
            "error" => Self::Error,
            _ => Self::Info,
        }
    }
}

/// Visual treatment applied when a [`DataGraphicRule`] matches a shape.
#[derive(Clone, Debug, PartialEq)]
pub enum RuleGraphic {
    Color {
        fill: Option<Color>,
        stroke: Option<Color>,
        text: Option<Color>,
    },
    Text {
        template: String,
    },
    DataBar {
        min: f64,
        max: f64,
        color: Color,
    },
    Icon {
        badge: BadgeKind,
        color: Color,
    },
}

/// One value-driven data graphic rule on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct DataGraphicRule {
    pub column: String,
    pub condition: RuleCondition,
    pub graphic: RuleGraphic,
    pub label: String,
}

/// Page-level sheet linking and data graphic configuration (excluding file paths).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetLinkConfig {
    /// Shape property (or `"label"` / `"التسمية"`) matched against `sheet_key`.
    pub shape_key: String,
    /// Sheet column header (or normalized name). Empty uses `shape_key` or column 0.
    pub sheet_key: String,
    /// Place and refresh an on-page Legend card summarizing active rules.
    pub show_legend: bool,
    /// Ordered data graphic rules evaluated on shapes.
    pub rules: Vec<DataGraphicRule>,
}

impl SheetTable {
    /// The place of the column that `config` matches shapes by.
    pub fn key_column(&self, config: &SheetLinkConfig) -> Option<usize> {
        key_column(self, config)
    }
}

impl SheetLinkConfig {
    pub fn is_empty(&self) -> bool {
        self.shape_key.trim().is_empty()
            && self.sheet_key.trim().is_empty()
            && !self.show_legend
            && self.rules.is_empty()
    }
}

/// Summary returned after linking or refreshing a sheet onto a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SheetLinkOutcome {
    pub matched_shapes: usize,
    pub unmatched_rows: usize,
    pub rules_applied: usize,
}

fn is_xml_start(c: char) -> bool {
    matches!(c, 'A'..='Z' | 'a'..='z' | '_' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}'
        | '\u{F8}'..='\u{2FF}' | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}'
        | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}'
        | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}'
        | '\u{10000}'..='\u{EFFFF}')
}

fn is_xml_more(c: char) -> bool {
    is_xml_start(c)
        || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}'
            | '\u{203F}'..='\u{2040}')
}

/// Convert an arbitrary English or Arabic sheet column header into a valid
/// `.drawio` `<object>` XML attribute name.
pub fn normalize_property_name(header: &str) -> Option<String> {
    let trimmed = header.trim().trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len() + 2);
    let mut prev_underscore = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !prev_underscore && !out.is_empty() {
                out.push('_');
                prev_underscore = true;
            }
        } else if is_xml_more(ch) {
            if out.is_empty() && !is_xml_start(ch) {
                out.push('_');
            }
            out.push(ch);
            prev_underscore = ch == '_';
        }
    }
    while out.ends_with('_') && out.len() > 1 {
        out.pop();
    }
    if out.is_empty() {
        return None;
    }
    if matches!(
        out.as_str(),
        "xmlns" | "id" | "label" | "placeholders" | GRAPHICS_KEY | LABEL_KEY | remote::LINK_KEY
    ) {
        out.insert(0, '_');
    }
    while out.len() > 128 {
        out.pop();
    }
    Some(out)
}

pub(super) fn clean_cell_value(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .filter(|&c| {
            matches!(c, '\n' | '\r' | '\t') || (c >= ' ' && !matches!(c, '\u{FFFE}' | '\u{FFFF}'))
        })
        .collect();
    while out.len() > 16 * 1024 {
        out.pop();
    }
    out.trim().to_owned()
}

/// Parse a local `.xlsx` or UTF-8 `.csv` byte slice into a validated [`SheetTable`].
pub fn parse_sheet_table(bytes: &[u8], xlsx: bool) -> Result<SheetTable> {
    table_from_rows(if xlsx {
        workbook_rows(bytes)?
    } else {
        delimited_rows(bytes, b',')?
    })
}

/// The rows of the first sheet of a workbook that have text.
pub(super) fn workbook_rows(bytes: &[u8]) -> Result<Vec<Vec<String>>> {
    ensure!(bytes.len() <= MAX_SHEET_BYTES, "sheet file too large");
    let archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(
        archive
            .decompressed_size()
            .is_some_and(|size| size <= MAX_DECOMPRESSED_BYTES),
        "workbook too large"
    );
    let mut book = Xlsx::new(Cursor::new(bytes))?;
    let name = book.sheet_names().into_iter().next().context("no sheet")?;
    let mut cells = book.worksheet_cells_reader(&name)?;
    let mut row_map: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    let mut total_bytes = 0usize;
    while let Some(cell) = cells.next_cell()? {
        let (r, c) = cell.get_position();
        let v = Data::from(cell.get_value().clone());
        ensure!(!matches!(v, Data::Error(_)), "sheet cell error");
        let text = clean_cell_value(&v.to_string());
        if text.is_empty() {
            continue;
        }
        ensure!(c < MAX_COLS as u32, "too many columns");
        total_bytes += text.len();
        ensure!(total_bytes <= MAX_SHEET_BYTES, "sheet text budget");
        ensure!(
            row_map.len() <= MAX_ROWS || row_map.contains_key(&r),
            "too many rows"
        );
        let row = row_map.entry(r).or_default();
        if row.len() <= c as usize {
            row.resize(c as usize + 1, String::new());
        }
        row[c as usize] = text;
    }
    Ok(row_map.into_values().collect())
}

/// The rows of UTF-8 text with one separator, such as `.csv` or `.tsv`.
pub(super) fn delimited_rows(bytes: &[u8], separator: u8) -> Result<Vec<Vec<String>>> {
    ensure!(bytes.len() <= MAX_SHEET_BYTES, "sheet file too large");
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(separator)
        .trim(csv::Trim::All)
        .from_reader(body);
    let mut raw_rows: Vec<Vec<String>> = Vec::new();
    let mut total_bytes = 0usize;
    for record in reader.records() {
        let record = record?;
        ensure!(record.len() <= MAX_COLS, "too many columns");
        let cleaned: Vec<String> = record.iter().map(clean_cell_value).collect();
        if cleaned.iter().any(|v| !v.is_empty()) {
            ensure!(raw_rows.len() <= MAX_ROWS, "too many rows");
            total_bytes += cleaned.iter().map(String::len).sum::<usize>();
            ensure!(total_bytes <= MAX_SHEET_BYTES, "sheet text budget");
            raw_rows.push(cleaned);
        }
    }
    Ok(raw_rows)
}

/// Make a table from rows whose first one has the column names.
pub(super) fn table_from_rows(mut raw_rows: Vec<Vec<String>>) -> Result<SheetTable> {
    ensure!(!raw_rows.is_empty(), "empty sheet");
    let header_row = raw_rows.remove(0);
    ensure!(raw_rows.len() <= MAX_ROWS, "too many rows");
    let mut headers = Vec::new();
    let mut attributes = Vec::new();
    let mut col_indices = Vec::new();
    let mut used_attrs: HashSet<String> = HashSet::new();
    for (col_idx, raw_h) in header_row.into_iter().enumerate() {
        let h = raw_h
            .trim()
            .trim_start_matches('\u{feff}')
            .trim()
            .to_owned();
        let Some(base_attr) = normalize_property_name(&h) else {
            continue;
        };
        let mut attr = base_attr.clone();
        let mut suffix = 2usize;
        while !used_attrs.insert(attr.clone()) {
            attr = format!("{base_attr}_{suffix}");
            suffix += 1;
        }
        headers.push(h);
        attributes.push(attr);
        col_indices.push(col_idx);
    }
    ensure!(!headers.is_empty(), "missing column headers");
    let rows = raw_rows
        .into_iter()
        .map(|row| {
            col_indices
                .iter()
                .map(|&idx| row.get(idx).cloned().unwrap_or_default())
                .collect()
        })
        .collect();
    Ok(SheetTable {
        headers,
        attributes,
        rows,
    })
}

pub(crate) fn parse_number(raw: &str) -> Option<f64> {
    let trimmed = raw.trim().trim_end_matches('%').trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    let mut normalized = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        match ch {
            '0'..='9' | '.' | '-' | '+' | 'e' | 'E' => normalized.push(ch),
            '\u{0660}'..='\u{0669}' => {
                normalized.push(char::from_u32(u32::from('0') + (ch as u32 - 0x0660))?);
            }
            '\u{06F0}'..='\u{06F9}' => {
                normalized.push(char::from_u32(u32::from('0') + (ch as u32 - 0x06F0))?);
            }
            '\u{066B}' => normalized.push('.'),
            ',' | '\u{066C}' | ' ' | '\u{00A0}' => {}
            _ => return None,
        }
    }
    normalized.parse::<f64>().ok().filter(|v| v.is_finite())
}

impl RuleCondition {
    pub fn matches(&self, value: &str) -> bool {
        let v = value.trim();
        match self {
            Self::Equals(expected) => {
                let e = expected.trim();
                v == e || v.to_lowercase() == e.to_lowercase()
            }
            Self::NotEquals(expected) => {
                let e = expected.trim();
                !v.is_empty() && v != e && v.to_lowercase() != e.to_lowercase()
            }
            Self::Contains(sub) => {
                let s = sub.trim();
                !s.is_empty() && v.to_lowercase().contains(&s.to_lowercase())
            }
            Self::AtLeast(min) => parse_number(v).is_some_and(|n| n >= *min),
            Self::Below(max) => parse_number(v).is_some_and(|n| n < *max),
            Self::Between(a, b) => {
                let (lo, hi) = (a.min(*b), a.max(*b));
                parse_number(v).is_some_and(|n| (lo..=hi).contains(&n))
            }
            Self::NotEmpty => !v.is_empty(),
        }
    }

    fn summary(&self, rtl: bool) -> String {
        match self {
            Self::Equals(v) => format!("= {v}"),
            Self::NotEquals(v) => format!("≠ {v}"),
            Self::Contains(v) => {
                if rtl {
                    format!("يحتوي {v}")
                } else {
                    format!("contains {v}")
                }
            }
            Self::AtLeast(n) => format!("≥ {n}"),
            Self::Below(n) => format!("< {n}"),
            Self::Between(a, b) => format!("{a}..{b}"),
            Self::NotEmpty => {
                if rtl {
                    "موجود".to_owned()
                } else {
                    "present".to_owned()
                }
            }
        }
    }
}

fn encode_config_json(cfg: &SheetLinkConfig) -> Option<String> {
    if cfg.is_empty() {
        return None;
    }
    let rules: Vec<serde_json::Value> = cfg
        .rules
        .iter()
        .take(64)
        .map(|r| {
            let cond = match &r.condition {
                RuleCondition::Equals(v) => serde_json::json!(["eq", v]),
                RuleCondition::NotEquals(v) => serde_json::json!(["ne", v]),
                RuleCondition::Contains(v) => serde_json::json!(["contains", v]),
                RuleCondition::AtLeast(n) => serde_json::json!(["ge", n]),
                RuleCondition::Below(n) => serde_json::json!(["lt", n]),
                RuleCondition::Between(a, b) => serde_json::json!(["between", a, b]),
                RuleCondition::NotEmpty => serde_json::json!(["nonempty"]),
            };
            let graphic = match &r.graphic {
                RuleGraphic::Color { fill, stroke, text } => {
                    serde_json::json!(["color", fill, stroke, text])
                }
                RuleGraphic::Text { template } => serde_json::json!(["text", template]),
                RuleGraphic::DataBar { min, max, color } => {
                    serde_json::json!(["bar", min, max, color])
                }
                RuleGraphic::Icon { badge, color } => {
                    serde_json::json!(["icon", badge.code(), color])
                }
            };
            serde_json::json!({
                "col": r.column,
                "cond": cond,
                "g": graphic,
                "lbl": r.label,
            })
        })
        .collect();
    serde_json::to_string(&serde_json::json!({
        "sk": cfg.shape_key,
        "tk": cfg.sheet_key,
        "leg": cfg.show_legend,
        "rules": rules,
    }))
    .ok()
    .filter(|s| s.len() <= 16 * 1024)
}

fn parse_color_json(v: &serde_json::Value) -> Option<Color> {
    let arr = v.as_array()?;
    if arr.len() != 4 {
        return None;
    }
    Some([
        u8::try_from(arr[0].as_u64()?).ok()?,
        u8::try_from(arr[1].as_u64()?).ok()?,
        u8::try_from(arr[2].as_u64()?).ok()?,
        u8::try_from(arr[3].as_u64()?).ok()?,
    ])
}

fn decode_config_json(raw: &str) -> Option<SheetLinkConfig> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let shape_key = v.get("sk")?.as_str().unwrap_or_default().to_owned();
    let sheet_key = v.get("tk")?.as_str().unwrap_or_default().to_owned();
    let show_legend = v.get("leg").and_then(|b| b.as_bool()).unwrap_or(false);
    let mut rules = Vec::new();
    if let Some(arr) = v.get("rules").and_then(|r| r.as_array()) {
        for item in arr.iter().take(64) {
            let column = item
                .get("col")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_owned();
            let label = item
                .get("lbl")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_owned();
            let Some(c_arr) = item.get("cond").and_then(|c| c.as_array()) else {
                continue;
            };
            let condition = match c_arr.first().and_then(|k| k.as_str())? {
                "eq" => RuleCondition::Equals(c_arr.get(1)?.as_str()?.to_owned()),
                "ne" => RuleCondition::NotEquals(c_arr.get(1)?.as_str()?.to_owned()),
                "contains" => RuleCondition::Contains(c_arr.get(1)?.as_str()?.to_owned()),
                "ge" => RuleCondition::AtLeast(c_arr.get(1)?.as_f64()?),
                "lt" => RuleCondition::Below(c_arr.get(1)?.as_f64()?),
                "between" => {
                    RuleCondition::Between(c_arr.get(1)?.as_f64()?, c_arr.get(2)?.as_f64()?)
                }
                "nonempty" => RuleCondition::NotEmpty,
                _ => continue,
            };
            let Some(g_arr) = item.get("g").and_then(|g| g.as_array()) else {
                continue;
            };
            let graphic = match g_arr.first().and_then(|k| k.as_str())? {
                "color" => RuleGraphic::Color {
                    fill: g_arr.get(1).and_then(parse_color_json),
                    stroke: g_arr.get(2).and_then(parse_color_json),
                    text: g_arr.get(3).and_then(parse_color_json),
                },
                "text" => RuleGraphic::Text {
                    template: g_arr.get(1)?.as_str()?.to_owned(),
                },
                "bar" => RuleGraphic::DataBar {
                    min: g_arr.get(1)?.as_f64()?,
                    max: g_arr.get(2)?.as_f64()?,
                    color: parse_color_json(g_arr.get(3)?)?,
                },
                "icon" => RuleGraphic::Icon {
                    badge: BadgeKind::from_code(g_arr.get(1)?.as_str()?),
                    color: parse_color_json(g_arr.get(2)?)?,
                },
                _ => continue,
            };
            rules.push(DataGraphicRule {
                column,
                condition,
                graphic,
                label,
            });
        }
    }
    Some(SheetLinkConfig {
        shape_key,
        sheet_key,
        show_legend,
        rules,
    })
}

/// Whether a rule or a key means the text on the shape and not a column.
pub(super) fn is_label(name: &str) -> bool {
    let name = name.trim();
    name.eq_ignore_ascii_case("label") || name == "التسمية"
}

/// The label that a text rule wrote over, while the rule's text is there.
fn label_key(node: &DiagramNode) -> Option<&str> {
    let data = node.data.as_deref().filter(|data| data.fills)?;
    data.value(LABEL_KEY).filter(|key| !key.trim().is_empty())
}

/// The person gave the shape another label, which is its key from now on.
pub(super) fn forget_label_key(node: &mut DiagramNode) {
    let Some(data) = &mut node.data else { return };
    if data.value(LABEL_KEY).is_some() {
        let data = std::sync::Arc::make_mut(data);
        data.entries.retain(|(name, _)| name != LABEL_KEY);
    }
}

fn node_property<'a>(node: &'a DiagramNode, key: &str) -> Option<&'a str> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return None;
    }
    if is_label(trimmed) {
        return Some(label_key(node).unwrap_or(&node.label).trim());
    }
    let d = node.data.as_deref()?;
    if let Some(v) = d.value(trimmed) {
        return Some(v);
    }
    if let Some(norm) = normalize_property_name(trimmed)
        && let Some(v) = d.value(&norm)
    {
        return Some(v);
    }
    d.entries
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(trimmed))
        .map(|(_, v)| v.as_str())
}

/// The column of `table` that `config` matches shapes by.
pub(super) fn key_column(table: &SheetTable, config: &SheetLinkConfig) -> Option<usize> {
    let wanted = if !config.sheet_key.trim().is_empty() {
        config.sheet_key.trim()
    } else {
        config.shape_key.trim()
    };
    if wanted.is_empty() {
        return Some(0);
    }
    let norm = normalize_property_name(wanted);
    table
        .headers
        .iter()
        .zip(&table.attributes)
        .position(|(h, a)| {
            h.eq_ignore_ascii_case(wanted)
                || a.eq_ignore_ascii_case(wanted)
                || norm.as_deref() == Some(a.as_str())
        })
}

/// The first row of each key, as it is written and in small letters.
struct KeyedRows<'a> {
    exact: HashMap<&'a str, usize>,
    folded: HashMap<String, usize>,
    /// How many rows have a key.
    keyed: usize,
}

impl<'a> KeyedRows<'a> {
    fn new(table: &'a SheetTable, key_col: usize) -> Self {
        let mut rows = Self {
            exact: HashMap::new(),
            folded: HashMap::new(),
            keyed: 0,
        };
        for (at, row) in table.rows.iter().enumerate() {
            let key = row.get(key_col).map(|key| key.trim()).unwrap_or_default();
            if !key.is_empty() {
                rows.keyed += 1;
                rows.exact.entry(key).or_insert(at);
                rows.folded.entry(key.to_lowercase()).or_insert(at);
            }
        }
        rows
    }

    fn row(&self, key: &str) -> Option<usize> {
        let exact = self.exact.get(key);
        exact
            .or_else(|| self.folded.get(&key.to_lowercase()))
            .copied()
    }
}

/// The shapes that can be changed and whose `shape_key` is the key of a row: the
/// place of each shape, and its row.
fn shape_rows(page: &DiagramPage, rows: &KeyedRows<'_>, shape_key: &str) -> Vec<(usize, usize)> {
    let hidden = page.hidden();
    page.nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| {
            !hidden.contains(&node.id)
                && !node.group
                && !node.locked
                && page.layers[node.layer].editable()
                && !steps::is_graphic_ornament(node)
                && !steps::is_legend_node(node)
        })
        .filter_map(|(at, node)| {
            let key = node_property(node, shape_key)?.trim();
            Some((at, rows.row(key)?))
        })
        .collect()
}

fn is_internal_data_key(key: &str) -> bool {
    key.starts_with("rosoom")
        || key.starts_with("visio")
        || matches!(key, "link" | "tooltip" | "description")
}

fn apply_graphics_in_place(
    trial: &mut DiagramSession,
    page: usize,
    config: &SheetLinkConfig,
    rtl: bool,
) -> Result<usize> {
    // Store or remove serialized config in page data.
    let mut p_data = trial.page_data(page);
    p_data.entries.retain(|(k, _)| k != GRAPHICS_KEY);
    if let Some(json) = encode_config_json(config) {
        p_data.entries.push((GRAPHICS_KEY.to_owned(), json));
    }
    trial.pages[page].data = (!p_data.is_empty()).then(|| std::sync::Arc::new(p_data));

    // Remember existing legend coordinates if the user placed one on this page.
    let mut legend_spot: Option<(Box2, usize)> = None;
    trial.pages[page].nodes.retain(|n| {
        if steps::is_graphic_ornament(n) {
            return false;
        }
        if steps::is_legend_node(n) {
            legend_spot = Some((n.bounds, n.layer));
            return false;
        }
        true
    });

    let mut rule_counts = vec![0usize; config.rules.len()];
    let mut total_applied = 0usize;
    let mut new_ornaments: Vec<DiagramNode> = Vec::new();
    let hidden = trial.pages[page].hidden();
    let host_count = trial.pages[page].nodes.len();

    for idx in 0..host_count {
        let can_edit = {
            let n = &trial.pages[page].nodes[idx];
            !hidden.contains(&n.id)
                && !n.group
                && !n.locked
                && trial.pages[page].layers[n.layer].editable()
                && !steps::is_graphic_ornament(n)
                && !steps::is_legend_node(n)
        };
        if !can_edit {
            continue;
        }
        let mut bar_added = false;
        let mut badge_added = false;
        for (r_idx, rule) in config.rules.iter().enumerate() {
            let val = node_property(&trial.pages[page].nodes[idx], &rule.column)
                .unwrap_or_default()
                .to_owned();
            if !rule.condition.matches(&val) {
                continue;
            }
            rule_counts[r_idx] += 1;
            total_applied += 1;
            match &rule.graphic {
                RuleGraphic::Color { fill, stroke, text } => {
                    let n = &mut trial.pages[page].nodes[idx];
                    if n.kind != NodeKind::TextBox {
                        if let Some(c) = fill {
                            n.fill = Some(*c);
                        }
                        if let Some(c) = stroke {
                            n.stroke = *c;
                        }
                    }
                    if let Some(c) = text {
                        n.text_color = *c;
                        n.plain_ink = false;
                    }
                }
                RuleGraphic::Text { template } => {
                    let n = &mut trial.pages[page].nodes[idx];
                    let (plain, runs) = crate::formats::drawio::content(template, false);
                    let mut d = n.data.as_deref().cloned().unwrap_or_default();
                    // Only the person's own label is worth keeping, not the text
                    // of this rule or of one before it.
                    if label_key(n).is_none() && !n.label.trim().is_empty() && n.label != plain {
                        d.entries.retain(|(name, _)| name != LABEL_KEY);
                        d.entries.push((LABEL_KEY.to_owned(), n.label.clone()));
                    }
                    n.label = plain;
                    n.runs = runs.into();
                    n.html_label = None;
                    n.html_edited = true;
                    d.fills = true;
                    n.data = Some(std::sync::Arc::new(d));
                }
                RuleGraphic::DataBar { min, max, color } if !bar_added => {
                    bar_added = true;
                    let host = &trial.pages[page].nodes[idx];
                    let host_id = host.id;
                    let host_layer = host.layer;
                    let b = host.bounds;
                    let num = parse_number(&val).unwrap_or(*min);
                    let denom = if (max - min).abs() < 1e-6 {
                        1.0
                    } else {
                        max - min
                    };
                    let frac = ((num - min) / denom).clamp(0.0, 1.0) as f32;
                    let pad = (b.w * 0.08).clamp(4.0, 10.0);
                    let track_w = (b.w - 2.0 * pad).max(8.0);
                    let bar_h = (b.h * 0.11).clamp(5.0, 9.0);
                    let bar_y = b.y + b.h - bar_h - 5.0;

                    let track_id = trial.alloc_id();
                    let mut track = DiagramNode::fresh(
                        track_id,
                        NodeKind::Rectangle,
                        Box2::new(b.x + pad, bar_y, track_w, bar_h),
                        String::new(),
                        host_layer,
                    );
                    track.group_id = Some(host_id);
                    track.fill = Some([226, 232, 240, 220]);
                    track.stroke = [148, 163, 184, 180];
                    track.stroke_width = 0.5;
                    track.data = Some(std::sync::Arc::new(CellData {
                        fills: false,
                        entries: vec![("rosoomGraphic".into(), "bar-track".into())],
                    }));
                    new_ornaments.push(track);

                    if frac > 0.0 {
                        let fill_w = (track_w * frac).max(2.0);
                        let fill_x = if rtl {
                            b.x + pad + track_w - fill_w
                        } else {
                            b.x + pad
                        };
                        let bar_id = trial.alloc_id();
                        let mut bar = DiagramNode::fresh(
                            bar_id,
                            NodeKind::Rectangle,
                            Box2::new(fill_x, bar_y, fill_w, bar_h),
                            String::new(),
                            host_layer,
                        );
                        bar.group_id = Some(host_id);
                        bar.fill = Some(*color);
                        bar.stroke = *color;
                        bar.stroke_width = 0.0;
                        bar.data = Some(std::sync::Arc::new(CellData {
                            fills: false,
                            entries: vec![("rosoomGraphic".into(), "bar".into())],
                        }));
                        new_ornaments.push(bar);
                    }
                }
                RuleGraphic::Icon { badge, color } if !badge_added => {
                    badge_added = true;
                    let host = &trial.pages[page].nodes[idx];
                    let host_id = host.id;
                    let host_layer = host.layer;
                    let b = host.bounds;
                    let size = 18.0f32;
                    let icon_x = if rtl {
                        b.x + 6.0
                    } else {
                        b.x + b.w - size - 6.0
                    };
                    let icon_id = trial.alloc_id();
                    let kind = if *badge == BadgeKind::Warning {
                        NodeKind::Diamond
                    } else {
                        NodeKind::Ellipse
                    };
                    let mut icon = DiagramNode::fresh(
                        icon_id,
                        kind,
                        Box2::new(icon_x, b.y + 6.0, size, size),
                        badge.symbol().to_owned(),
                        host_layer,
                    );
                    icon.group_id = Some(host_id);
                    icon.fill = Some(*color);
                    icon.stroke = [255, 255, 255, 255];
                    icon.stroke_width = 1.0;
                    icon.text_color = [255, 255, 255, 255];
                    icon.plain_ink = false;
                    icon.font_size = 11.0;
                    icon.headline = true;
                    icon.data = Some(std::sync::Arc::new(CellData {
                        fills: false,
                        entries: vec![("rosoomGraphic".into(), "icon".into())],
                    }));
                    new_ornaments.push(icon);
                }
                _ => {}
            }
        }
    }

    trial.pages[page].nodes.extend(new_ornaments);

    if config.show_legend && !config.rules.is_empty() {
        let mut lines = vec![if rtl {
            "مفتاح البيانات".to_owned()
        } else {
            "Legend".to_owned()
        }];
        for (rule, count) in config.rules.iter().zip(&rule_counts) {
            let mark = match &rule.graphic {
                RuleGraphic::Color { .. } => "■",
                RuleGraphic::DataBar { .. } => "▬",
                RuleGraphic::Icon { badge, .. } => badge.symbol(),
                RuleGraphic::Text { .. } => "¶",
            };
            let title = if !rule.label.trim().is_empty() {
                rule.label.trim().to_owned()
            } else {
                format!("{} {}", rule.column, rule.condition.summary(rtl))
            };
            lines.push(format!("{mark} {title} ({count})"));
        }
        let max_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(12);
        let w = (max_chars as f32 * 8.5 + 32.0).clamp(180.0, 360.0);
        let h = (lines.len() as f32 * 22.0 + 18.0).max(56.0);
        let (bounds, layer) = match legend_spot {
            Some((old, layer)) => (Box2::new(old.x, old.y, w, h), layer),
            None => {
                let x = if rtl {
                    24.0
                } else {
                    (trial.pages[page].width - w - 24.0).max(24.0)
                };
                let layer = trial.pages[page]
                    .layers
                    .iter()
                    .position(Layer::editable)
                    .unwrap_or(0);
                (Box2::new(x, 24.0, w, h), layer)
            }
        };
        let legend_id = trial.alloc_id();
        let mut legend = DiagramNode::fresh(
            legend_id,
            NodeKind::RoundedRect,
            bounds,
            lines.join("\n"),
            layer,
        );
        legend.rtl = Some(rtl);
        legend.fill = Some([248, 250, 252, 255]);
        legend.stroke = [100, 116, 139, 255];
        legend.stroke_width = 1.25;
        legend.font_size = 12.0;
        legend.text_color = [15, 23, 42, 255];
        legend.plain_ink = false;
        legend.data = Some(std::sync::Arc::new(CellData {
            fills: false,
            entries: vec![("rosoomGraphic".into(), "legend".into())],
        }));
        trial.pages[page].nodes.push(legend);
    }

    Ok(total_applied)
}

fn shape_kind_name(node: &DiagramNode, rtl: bool) -> &'static str {
    let style: &str = if node.source_style.is_empty() {
        node.kind.drawio_style()
    } else {
        &node.source_style
    };
    let key = crate::shapes::key(style);
    if let Some(entry) = crate::shapes::LIBRARY.iter().find(|e| e.key == key) {
        return if rtl { entry.ar } else { entry.en };
    }
    match (node.kind, rtl) {
        (NodeKind::Rectangle, true) => "مستطيل",
        (NodeKind::Rectangle, false) => "Rectangle",
        (NodeKind::RoundedRect, true) => "مستطيل مستدير",
        (NodeKind::RoundedRect, false) => "Rounded rectangle",
        (NodeKind::Ellipse, true) => "بيضاوي",
        (NodeKind::Ellipse, false) => "Ellipse",
        (NodeKind::Diamond, true) => "معين",
        (NodeKind::Diamond, false) => "Diamond",
        (NodeKind::Cylinder, true) => "أسطوانة",
        (NodeKind::Cylinder, false) => "Cylinder",
        (NodeKind::Parallelogram, true) => "متوازي أضلاع",
        (NodeKind::Parallelogram, false) => "Parallelogram",
        (NodeKind::TextBox, true) => "نص",
        (NodeKind::TextBox, false) => "Text",
    }
}

fn xlsx_col_name(mut col: usize) -> String {
    let mut out = Vec::with_capacity(3);
    loop {
        out.push(b'A' + (col % 26) as u8);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_else(|_| "A".to_owned())
}

fn escape_xlsx_text(s: &str, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
}

fn zip_part(
    zip: &mut zip::ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    data: impl AsRef<[u8]>,
) -> Result<()> {
    zip.start_file(
        name,
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated),
    )?;
    zip.write_all(data.as_ref())?;
    Ok(())
}

impl DiagramSession {
    /// Read the persisted sheet-linking & data-graphic rule configuration for `page`.
    pub fn sheet_config(&self, page: usize) -> SheetLinkConfig {
        self.pages
            .get(page)
            .and_then(|p| p.data.as_deref())
            .and_then(|d| d.value(GRAPHICS_KEY))
            .and_then(decode_config_json)
            .unwrap_or_default()
    }

    /// Update data graphic rules & legend on `page` against existing shape data as one undo step.
    pub fn set_sheet_config(
        &mut self,
        page: usize,
        config: &SheetLinkConfig,
        rtl: bool,
    ) -> Result<bool> {
        ensure!(!self.locked(), "locked diagram");
        ensure!(page < self.pages.len(), "page");
        let mut trial = self.without_history();
        apply_graphics_in_place(&mut trial, page, config, rtl)?;
        if trial.pages[page] == self.pages[page] {
            return Ok(false);
        }
        ensure!(
            session_text_bytes(&trial.pages) <= MAX_SESSION_TEXT_BYTES,
            "text budget"
        );
        crate::write::write_drawio(&trial)?;
        self.checkpoint();
        self.pages[page] = trial.pages.remove(page);
        self.next_id = trial.next_id;
        Ok(true)
    }

    /// Re-apply configured data graphics and refresh the on-page Legend on `page`.
    pub fn apply_data_graphics(&mut self, page: usize, rtl: bool) -> Result<usize> {
        ensure!(!self.locked(), "locked diagram");
        ensure!(page < self.pages.len(), "page");
        let cfg = self.sheet_config(page);
        let mut trial = self.without_history();
        let applied = apply_graphics_in_place(&mut trial, page, &cfg, rtl)?;
        if trial.pages[page] != self.pages[page] {
            ensure!(
                session_text_bytes(&trial.pages) <= MAX_SESSION_TEXT_BYTES,
                "text budget"
            );
            crate::write::write_drawio(&trial)?;
            self.checkpoint();
            self.pages[page] = trial.pages.remove(page);
            self.next_id = trial.next_id;
        }
        Ok(applied)
    }

    /// Explicitly link or refresh rows from a user-chosen `.xlsx` or `.csv` onto shapes on `page`
    /// by key, apply data graphic rules and optional Legend, and record a single undo step.
    pub fn link_sheet_data(
        &mut self,
        page: usize,
        bytes: &[u8],
        xlsx: bool,
        config: &SheetLinkConfig,
        rtl: bool,
    ) -> Result<SheetLinkOutcome> {
        ensure!(!self.locked(), "locked diagram");
        ensure!(page < self.pages.len(), "page");
        let table = parse_sheet_table(bytes, xlsx)?;
        self.link_rows(page, &table, None, config, rtl)
            .map(|(outcome, _)| outcome)
    }

    /// Put rows on the shapes of `page`. The second part of the answer is whether
    /// the page changed.
    pub(super) fn link_rows(
        &mut self,
        page: usize,
        table: &SheetTable,
        source: Option<&DataSource>,
        config: &SheetLinkConfig,
        rtl: bool,
    ) -> Result<(SheetLinkOutcome, bool)> {
        ensure!(page < self.pages.len(), "page");
        let key_col = key_column(table, config).context("missing key column in sheet")?;
        let shape_key = match config.shape_key.trim() {
            "" => table.attributes[key_col].clone(),
            key => key.to_owned(),
        };
        let rows = KeyedRows::new(table, key_col);

        let mut trial = self.without_history();
        let matches = shape_rows(&trial.pages[page], &rows, &shape_key);
        let matched_shapes = matches.len();
        let matched_rows: HashSet<usize> = matches.iter().map(|(_, row)| *row).collect();
        for (at, r_idx) in matches {
            let node = &mut trial.pages[page].nodes[at];
            let row = &table.rows[r_idx];
            let mut d = node.data.as_deref().cloned().unwrap_or_default();
            for (attr, cell_val) in table.attributes.iter().zip(row) {
                if let Some((_, existing)) = d.entries.iter_mut().find(|(k, _)| k == attr) {
                    existing.clone_from(cell_val);
                } else {
                    d.entries.push((attr.clone(), cell_val.clone()));
                }
            }
            node.data = (!d.is_empty()).then(|| std::sync::Arc::new(d));
        }

        let mut effective_cfg = config.clone();
        if effective_cfg.shape_key.trim().is_empty() {
            effective_cfg.shape_key = shape_key;
        }
        if source.is_some() {
            remote::store_source(&mut trial.pages[page], source, &table.attributes);
        }
        // Bars and badges are made again each time. A refresh that brings nothing
        // new must not add an undo step for that.
        let quiet = source.is_some()
            && trial.pages[page] == self.pages[page]
            && self.sheet_config(page) == effective_cfg;
        let rules_applied = apply_graphics_in_place(&mut trial, page, &effective_cfg, rtl)?;
        ensure!(
            session_text_bytes(&trial.pages) <= MAX_SESSION_TEXT_BYTES,
            "text budget"
        );
        crate::write::write_drawio(&trial)?;
        // Links to two addresses that are not saved look the same in the page.
        let other_link = trial.live_source_id(page) != self.live_source_id(page);
        let changed = other_link || (!quiet && trial.pages[page] != self.pages[page]);
        if changed {
            self.checkpoint();
            self.pages[page] = trial.pages.remove(page);
            self.next_id = trial.next_id;
        }
        let outcome = SheetLinkOutcome {
            matched_shapes,
            unmatched_rows: rows.keyed.saturating_sub(matched_rows.len()),
            rules_applied,
        };
        Ok((outcome, changed))
    }

    /// The rows of `table` that a shape on `page` has the key of.
    pub fn matched_rows(
        &self,
        page: usize,
        table: &SheetTable,
        config: &SheetLinkConfig,
    ) -> HashSet<usize> {
        let (Some(page), Some(key_col)) = (self.pages.get(page), key_column(table, config)) else {
            return HashSet::new();
        };
        let shape_key = match config.shape_key.trim() {
            "" => table.attributes[key_col].as_str(),
            key => key,
        };
        shape_rows(page, &KeyedRows::new(table, key_col), shape_key)
            .into_iter()
            .map(|(_, row)| row)
            .collect()
    }

    fn collect_shape_report_rows(
        &self,
        page: Option<usize>,
        rtl: bool,
    ) -> Result<Vec<Vec<String>>> {
        let range = match page {
            Some(idx) => {
                ensure!(idx < self.pages.len(), "page");
                idx..idx + 1
            }
            None => 0..self.pages.len(),
        };
        let mut prop_names: Vec<String> = Vec::new();
        let mut prop_seen: HashSet<String> = HashSet::new();
        let mut collected = Vec::new();

        for p_idx in range {
            let shown = self.shown_page(p_idx);
            let hidden = shown.hidden();
            let mut nodes: Vec<&DiagramNode> = shown
                .nodes
                .iter()
                .filter(|n| {
                    !hidden.contains(&n.id)
                        && !n.group
                        && !steps::is_graphic_ornament(n)
                        && !steps::is_legend_node(n)
                })
                .collect();
            steps::sort_nodes_reading_order(&mut nodes, rtl);
            for node in nodes {
                let mut map: HashMap<String, String> = HashMap::new();
                if let Some(d) = node.data.as_deref() {
                    for (k, v) in &d.entries {
                        if !is_internal_data_key(k) {
                            if prop_seen.insert(k.clone()) {
                                prop_names.push(k.clone());
                            }
                            map.insert(k.clone(), v.clone());
                        }
                    }
                }
                collected.push((
                    node.id.to_string(),
                    shown.name.clone(),
                    shape_kind_name(node, rtl).to_owned(),
                    node.label.trim().to_owned(),
                    map,
                ));
            }
        }

        let mut header: Vec<String> = if rtl {
            vec![
                "المعرف".into(),
                "الصفحة".into(),
                "النوع".into(),
                "التسمية".into(),
            ]
        } else {
            vec!["ID".into(), "Page".into(), "Shape".into(), "Label".into()]
        };
        header.extend(prop_names.iter().cloned());

        let mut table = Vec::with_capacity(collected.len() + 1);
        table.push(header);
        for (id, page_name, kind, label, mut props) in collected {
            let mut row = Vec::with_capacity(4 + prop_names.len());
            row.extend([id, page_name, kind, label]);
            for col in &prop_names {
                row.push(props.remove(col).unwrap_or_default());
            }
            table.push(row);
        }
        Ok(table)
    }

    /// Export a UTF-8 `.csv` report of shapes and their custom properties.
    pub fn export_shape_report_csv(&self, page: Option<usize>, rtl: bool) -> Result<Vec<u8>> {
        let rows = self.collect_shape_report_rows(page, rtl)?;
        let mut writer = csv::WriterBuilder::new().from_writer(Vec::new());
        for row in rows {
            writer.write_record(&row)?;
        }
        Ok(writer.into_inner()?)
    }

    /// Export an OOXML `.xlsx` workbook report of shapes and their custom properties.
    pub fn export_shape_report_xlsx(&self, page: Option<usize>, rtl: bool) -> Result<Vec<u8>> {
        let rows = self.collect_shape_report_rows(page, rtl)?;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));

        zip_part(
            &mut zip,
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
  <Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>
</Types>"#,
        )?;

        zip_part(
            &mut zip,
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#,
        )?;

        let sheet_title = if rtl {
            "بيانات الأشكال"
        } else {
            "Shape Data"
        };
        let mut escaped_title = String::new();
        escape_xml_attr(sheet_title, &mut escaped_title);
        zip_part(
            &mut zip,
            "xl/workbook.xml",
            format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="{escaped_title}" sheetId="1" r:id="rId1"/>
  </sheets>
</workbook>"#
            ),
        )?;

        zip_part(
            &mut zip,
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>
</Relationships>"#,
        )?;

        zip_part(
            &mut zip,
            "xl/styles.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="2">
    <font><sz val="11"/><name val="Calibri"/></font>
    <font><b/><sz val="11"/><name val="Calibri"/></font>
  </fonts>
  <fills count="1"><fill><patternFill patternType="none"/></fill></fills>
  <borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
  <cellXfs count="2">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
    <xf numFmtId="0" fontId="1" fillId="0" borderId="0" applyFont="1"/>
  </cellXfs>
</styleSheet>"#,
        )?;

        let mut strings: Vec<String> = Vec::new();
        let mut string_idx: HashMap<String, usize> = HashMap::new();
        let mut total_string_refs = 0usize;

        let mut sheet_xml = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        );
        if rtl {
            sheet_xml.push_str(
                r#"<sheetViews><sheetView workbookViewId="0" rightToLeft="1"/></sheetViews>"#,
            );
        }
        sheet_xml.push_str("<sheetData>");

        for (r_idx, row) in rows.iter().enumerate() {
            let excel_row = r_idx + 1;
            let style_attr = if r_idx == 0 { r#" s="1""# } else { "" };
            write!(sheet_xml, r#"<row r="{excel_row}">"#)?;
            for (c_idx, val) in row.iter().enumerate() {
                if val.is_empty() {
                    continue;
                }
                let cell_ref = format!("{}{excel_row}", xlsx_col_name(c_idx));
                if r_idx > 0
                    && c_idx >= 4
                    && let Ok(num) = val.parse::<f64>()
                    && num.is_finite()
                {
                    write!(
                        sheet_xml,
                        r#"<c r="{cell_ref}"{style_attr}><v>{num}</v></c>"#
                    )?;
                } else {
                    total_string_refs += 1;
                    let s_idx = match string_idx.get(val) {
                        Some(&i) => i,
                        None => {
                            let i = strings.len();
                            strings.push(val.clone());
                            string_idx.insert(val.clone(), i);
                            i
                        }
                    };
                    write!(
                        sheet_xml,
                        r#"<c r="{cell_ref}"{style_attr} t="s"><v>{s_idx}</v></c>"#
                    )?;
                }
            }
            sheet_xml.push_str("</row>");
        }
        sheet_xml.push_str("</sheetData></worksheet>");
        zip_part(&mut zip, "xl/worksheets/sheet1.xml", sheet_xml)?;

        let mut sst_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="{total_string_refs}" uniqueCount="{}">"#,
            strings.len()
        );
        for s in &strings {
            sst_xml.push_str(r#"<si><t xml:space="preserve">"#);
            escape_xlsx_text(s, &mut sst_xml);
            sst_xml.push_str("</t></si>");
        }
        sst_xml.push_str("</sst>");
        zip_part(&mut zip, "xl/sharedStrings.xml", sst_xml)?;

        Ok(zip.finish()?.into_inner())
    }
}
