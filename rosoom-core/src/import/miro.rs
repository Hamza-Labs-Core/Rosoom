// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust offline Miro importer supporting Miro board JSON, `.rtb` backup
//! ZIP archives, and Miro SVG-with-metadata files.

use super::{
    DashKind, EdgeStyle, ImportSource, ImportedDiagram, MAX_IMPORT_JSON_BYTES, MAX_ITEMS_PER_PAGE,
    MAX_JSON_DEPTH, PageBuilder, RawEdge, RawShape, UnsupportedTracker, build_session,
    clean_html_text, ensure_json_depth, finite_f32, parse_color, with_opacity,
};
use crate::{Arrow, Color, INK, edit::NodeKind, formats::office::Package};
use anyhow::{Result, ensure};
use roxmltree::Node;
use serde_json::Value;
use std::collections::HashMap;

pub(super) fn import_rtb_zip(pkg: &Package<'_>) -> Result<Option<ImportedDiagram>> {
    let names: Vec<String> = pkg.names().map(str::to_string).collect();
    let board_entry = names
        .iter()
        .find(|n| {
            matches!(
                n.as_str(),
                "board.json" | "content.json" | "widgets.json" | "canvas.json"
            )
        })
        .or_else(|| {
            names.iter().find(|n| {
                n.ends_with("/board.json")
                    || n.ends_with("/content.json")
                    || n.ends_with("/widgets.json")
            })
        });
    let Some(entry) = board_entry else {
        return Ok(None);
    };

    let mut title_override: Option<String> = None;
    if let Some(meta_name) = names
        .iter()
        .find(|n| *n == "meta.json" || n.ends_with("/meta.json"))
        && let Ok(meta_bytes) = pkg.read(meta_name, 256 * 1024)
        && ensure_json_depth(&meta_bytes, MAX_JSON_DEPTH).is_ok()
        && let Ok(meta_val) = serde_json::from_slice::<Value>(&meta_bytes)
    {
        title_override = meta_val
            .get("title")
            .or_else(|| meta_val.get("name"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
    }

    let raw = pkg
        .read(entry, MAX_IMPORT_JSON_BYTES)
        .map_err(|e| anyhow::anyhow!("Miro RTB package read error: {e:?}"))?;
    ensure_json_depth(&raw, MAX_JSON_DEPTH)?;
    let val: Value = serde_json::from_slice(&raw)?;
    import_json(&val, title_override.as_deref()).map(Some)
}

pub(super) fn matches(val: &Value, ext_hint: Option<&str>) -> bool {
    if ext_hint == Some("rtb") {
        return true;
    }
    if let Some(arr) = val.as_array() {
        return array_looks_like_miro(arr);
    }
    let Some(obj) = val.as_object() else {
        return false;
    };
    for key in ["type", "source", "format", "app"] {
        if obj
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| s.to_ascii_lowercase().contains("miro"))
        {
            return true;
        }
    }
    if obj.get("board").is_some()
        && (obj.contains_key("items") || obj.contains_key("widgets") || obj.contains_key("data"))
    {
        return true;
    }
    for arr_key in ["items", "widgets", "data"] {
        if let Some(arr) = obj.get(arr_key).and_then(Value::as_array)
            && array_looks_like_miro(arr)
        {
            return true;
        }
    }
    false
}

fn array_looks_like_miro(arr: &[Value]) -> bool {
    arr.iter().take(12).any(|item| {
        let Some(o) = item.as_object() else {
            return false;
        };
        let t = o.get("type").and_then(Value::as_str).unwrap_or("");
        matches!(t, "sticky_note" | "sticker" | "app_card" | "connector")
            || (o.get("position").is_some()
                && o.get("geometry").is_some()
                && o.get("data").is_some())
    })
}

pub(super) fn import_svg(raw_xml: &str, root: Node<'_, '_>) -> Result<Option<ImportedDiagram>> {
    // 1. Check `<metadata>` or `<script type="application/json">` carrying Miro board JSON
    // (supporting plain text, XML-escaped JSON, CDATA sections, and inline HTML fragments).
    for node in root.descendants().filter(|n| n.is_element()) {
        let tag = node.tag_name().name();
        let is_meta = tag == "metadata"
            || (tag == "script"
                && node
                    .attribute("type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("application/json")));
        if !is_meta {
            continue;
        }
        let candidate = if node.first_element_child().is_none() {
            node.text()
        } else if let (Some(first), Some(last)) = (node.first_child(), node.last_child()) {
            raw_xml.get(first.range().start..last.range().end)
        } else {
            None
        };
        if let Some(txt) = candidate.map(str::trim)
            && (txt.starts_with('{') || txt.starts_with('['))
            && txt.len() <= MAX_IMPORT_JSON_BYTES
            && ensure_json_depth(txt.as_bytes(), MAX_JSON_DEPTH).is_ok()
            && let Ok(val) = serde_json::from_str::<Value>(txt)
            && matches(&val, None)
        {
            return import_json(&val, None).map(Some);
        }
    }

    // 2. Check SVG elements annotated with `data-miro-type` attributes.
    let mut miro_elems = Vec::new();
    for node in root.descendants().filter(|n| n.is_element()) {
        if let Some(mtype) = node
            .attribute("data-miro-type")
            .or_else(|| node.attribute("data-miro-widget"))
        {
            miro_elems.push((node, mtype));
        }
    }
    if miro_elems.is_empty() {
        return Ok(None);
    }

    let title = root.attribute("data-miro-board").unwrap_or("Miro Board");
    let mut page = PageBuilder::new(title);
    let mut unsupported = UnsupportedTracker::default();
    for (el, mtype) in miro_elems.into_iter().take(MAX_ITEMS_PER_PAGE) {
        let id = el
            .attribute("data-miro-id")
            .or_else(|| el.attribute("id"))
            .map(str::to_string);
        let x = el
            .attribute("x")
            .or_else(|| el.attribute("data-x"))
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(0.0);
        let y = el
            .attribute("y")
            .or_else(|| el.attribute("data-y"))
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(0.0);
        let w = el
            .attribute("width")
            .or_else(|| el.attribute("data-width"))
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(160.0);
        let h = el
            .attribute("height")
            .or_else(|| el.attribute("data-height"))
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(100.0);
        let label: String = el
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        match mtype {
            "connector" | "line" => {
                let from = el
                    .attribute("data-miro-start")
                    .map(|s| (s.to_string(), None));
                let to = el.attribute("data-miro-end").map(|s| (s.to_string(), None));
                if from.is_some() || to.is_some() {
                    page.add_edge(RawEdge {
                        from_ext: from,
                        to_ext: to,
                        label,
                        style: EdgeStyle::Orthogonal,
                        ..Default::default()
                    });
                }
            }
            "sticky_note" | "sticker" => {
                page.add_shape(RawShape {
                    ext_id: id,
                    kind: NodeKind::Rectangle,
                    custom_style: "shape=note;size=14;whiteSpace=wrap;html=0;".to_string(),
                    x,
                    y,
                    w,
                    h,
                    label,
                    fill: Some([255, 249, 177, 255]),
                    ..Default::default()
                });
            }
            "frame" => {
                page.add_shape(RawShape {
                    ext_id: id,
                    kind: NodeKind::RoundedRect,
                    x,
                    y,
                    w,
                    h,
                    label,
                    is_frame: true,
                    fill: Some([113, 158, 200, 20]),
                    stroke: [115, 149, 186, 255],
                    ..Default::default()
                });
            }
            "shape" | "card" | "text" => {
                page.add_shape(RawShape {
                    ext_id: id,
                    kind: if mtype == "text" {
                        NodeKind::TextBox
                    } else {
                        NodeKind::RoundedRect
                    },
                    x,
                    y,
                    w,
                    h,
                    label,
                    ..Default::default()
                });
            }
            other => unsupported.record_unknown_type(other),
        }
    }

    let session = build_session(vec![page])?;
    Ok(Some(ImportedDiagram {
        source: ImportSource::Miro,
        session,
        unsupported: unsupported.finish(),
    }))
}

pub(super) fn import_json(val: &Value, title_override: Option<&str>) -> Result<ImportedDiagram> {
    let title = title_override
        .or_else(|| {
            val.get("board")
                .and_then(|b| b.get("name").or_else(|| b.get("title")))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            val.get("title")
                .or_else(|| val.get("name"))
                .and_then(Value::as_str)
        })
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Miro Board");

    let empty = Vec::new();
    let items: &[Value] = if let Some(arr) = val.as_array() {
        arr
    } else if let Some(obj) = val.as_object() {
        obj.get("items")
            .or_else(|| obj.get("widgets"))
            .or_else(|| obj.get("data"))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&empty)
    } else {
        anyhow::bail!("Miro document must be a JSON object or array");
    };
    ensure!(
        items.len() <= MAX_ITEMS_PER_PAGE * 4,
        "Miro item count exceeds safety limit"
    );

    let mut page = PageBuilder::new(title);
    let mut unsupported = UnsupportedTracker::default();

    // First pass: resolve top-left world coordinates of frames so children with
    // `relativeTo: "parent_top_left"` land in their exact visual spot inside the frame.
    let mut frame_origins: HashMap<String, (f32, f32)> = HashMap::new();
    for item in items {
        let kind = item
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if kind == "frame"
            && let Some(id) = item_id(item)
        {
            let (fx, fy, _, _, _) = extract_miro_box(item, &HashMap::new());
            frame_origins.insert(id, (fx, fy));
        }
    }

    for item in items {
        let kind = item
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        match kind.as_str() {
            "frame" => {
                let id = item_id(item);
                let (x, y, w, h, rot) = extract_miro_box(item, &frame_origins);
                let data = item.get("data").unwrap_or(item);
                let label = data
                    .get("title")
                    .or_else(|| item.get("title"))
                    .and_then(Value::as_str)
                    .map(clean_html_text)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Frame".to_string());
                let fill = item
                    .get("style")
                    .and_then(|s| s.get("fillColor"))
                    .and_then(Value::as_str)
                    .and_then(miro_color)
                    .or(Some([113, 158, 200, 20]));
                page.add_shape(RawShape {
                    ext_id: id,
                    kind: NodeKind::RoundedRect,
                    x,
                    y,
                    w: w.max(120.0),
                    h: h.max(80.0),
                    rotation_deg: rot,
                    label,
                    fill,
                    stroke: [115, 149, 186, 255],
                    stroke_width: 1.5,
                    is_frame: true,
                    radius: Some(8.0),
                    ..Default::default()
                });
            }
            "sticky_note" | "sticker" => {
                let id = item_id(item);
                let parent = parent_id(item);
                let (x, y, w, h, rot) = extract_miro_box(item, &frame_origins);
                let data = item.get("data").unwrap_or(item);
                let label = data
                    .get("content")
                    .or_else(|| item.get("text"))
                    .and_then(Value::as_str)
                    .map(clean_html_text)
                    .unwrap_or_default();
                let style = item.get("style").unwrap_or(&Value::Null);
                let fill = style
                    .get("fillColor")
                    .or_else(|| style.get("backgroundColor"))
                    .and_then(Value::as_str)
                    .and_then(miro_color)
                    .unwrap_or([255, 249, 177, 255]);
                let stroke = darken_border(fill);
                let text_color = if luminance(fill) < 0.35 {
                    [248, 250, 252, 255]
                } else {
                    INK
                };
                page.add_shape(RawShape {
                    ext_id: id,
                    parent_ext_id: parent,
                    kind: NodeKind::Rectangle,
                    custom_style: "shape=note;size=14;whiteSpace=wrap;html=0;".to_string(),
                    x,
                    y,
                    w: w.max(80.0),
                    h: h.max(80.0),
                    rotation_deg: rot,
                    label,
                    fill: Some(fill),
                    stroke,
                    stroke_width: 1.0,
                    font_size: 14.0,
                    text_color,
                    ..Default::default()
                });
            }
            "card" | "app_card" => {
                let id = item_id(item);
                let parent = parent_id(item);
                let (x, y, w, h, rot) = extract_miro_box(item, &frame_origins);
                let data = item.get("data").unwrap_or(item);
                let card_title = data
                    .get("title")
                    .or_else(|| item.get("title"))
                    .and_then(Value::as_str)
                    .map(clean_html_text)
                    .unwrap_or_default();
                let desc = data
                    .get("description")
                    .or_else(|| item.get("description"))
                    .and_then(Value::as_str)
                    .map(clean_html_text)
                    .unwrap_or_default();
                let label = match (card_title.is_empty(), desc.is_empty()) {
                    (false, false) => format!("{card_title}\n{desc}"),
                    (false, true) => card_title,
                    (true, false) => desc,
                    (true, true) => String::new(),
                };
                let style = item.get("style").unwrap_or(&Value::Null);
                let stroke = style
                    .get("cardTheme")
                    .or_else(|| style.get("borderColor"))
                    .and_then(Value::as_str)
                    .and_then(miro_color)
                    .unwrap_or([37, 99, 235, 255]);
                let fill = style
                    .get("fillColor")
                    .and_then(Value::as_str)
                    .and_then(miro_color)
                    .unwrap_or([255, 255, 255, 255]);
                page.add_shape(RawShape {
                    ext_id: id,
                    parent_ext_id: parent,
                    kind: NodeKind::RoundedRect,
                    x,
                    y,
                    w: w.max(120.0),
                    h: h.max(70.0),
                    rotation_deg: rot,
                    label,
                    fill: Some(fill),
                    stroke,
                    stroke_width: 2.0,
                    font_size: 14.0,
                    radius: Some(8.0),
                    ..Default::default()
                });
            }
            "shape" => {
                let id = item_id(item);
                let parent = parent_id(item);
                let (x, y, w, h, rot) = extract_miro_box(item, &frame_origins);
                let data = item.get("data").unwrap_or(item);
                let shape_name = data
                    .get("shape")
                    .or_else(|| item.get("shape"))
                    .and_then(Value::as_str)
                    .unwrap_or("rectangle");
                let label = data
                    .get("content")
                    .or_else(|| item.get("text"))
                    .and_then(Value::as_str)
                    .map(clean_html_text)
                    .unwrap_or_default();
                let style = item.get("style").unwrap_or(&Value::Null);
                let fill_op = parse_numeric_str(style.get("fillOpacity")).unwrap_or(1.0);
                let border_op = parse_numeric_str(style.get("borderOpacity")).unwrap_or(1.0);
                let fill = style
                    .get("fillColor")
                    .or_else(|| style.get("backgroundColor"))
                    .and_then(Value::as_str)
                    .and_then(miro_color)
                    .map(|c| with_opacity(c, fill_op));
                let stroke = style
                    .get("borderColor")
                    .and_then(Value::as_str)
                    .and_then(miro_color)
                    .map(|c| with_opacity(c, border_op))
                    .unwrap_or([30, 41, 59, 255]);
                let stroke_width = parse_numeric_str(style.get("borderWidth")).unwrap_or(1.5);
                let dash = DashKind::from_name(style.get("borderStyle").and_then(Value::as_str));
                let font_size = parse_numeric_str(style.get("fontSize")).unwrap_or(14.0);
                let text_color = style
                    .get("color")
                    .and_then(Value::as_str)
                    .and_then(miro_color)
                    .unwrap_or(INK);
                let (node_kind, custom_style) = map_miro_shape(shape_name);

                page.add_shape(RawShape {
                    ext_id: id,
                    parent_ext_id: parent,
                    kind: node_kind,
                    custom_style,
                    x,
                    y,
                    w,
                    h,
                    rotation_deg: rot,
                    label,
                    fill,
                    stroke,
                    stroke_width,
                    dash,
                    font_size,
                    text_color,
                    radius: (node_kind == NodeKind::RoundedRect).then_some(8.0),
                    ..Default::default()
                });
            }
            "text" => {
                let id = item_id(item);
                let parent = parent_id(item);
                let (x, y, w, h, rot) = extract_miro_box(item, &frame_origins);
                let data = item.get("data").unwrap_or(item);
                let label = data
                    .get("content")
                    .or_else(|| item.get("text"))
                    .and_then(Value::as_str)
                    .map(clean_html_text)
                    .unwrap_or_default();
                if label.is_empty() {
                    continue;
                }
                let style = item.get("style").unwrap_or(&Value::Null);
                let font_size = parse_numeric_str(style.get("fontSize")).unwrap_or(16.0);
                let text_color = style
                    .get("color")
                    .or_else(|| style.get("textColor"))
                    .and_then(Value::as_str)
                    .and_then(miro_color)
                    .unwrap_or(INK);
                page.add_shape(RawShape {
                    ext_id: id,
                    parent_ext_id: parent,
                    kind: NodeKind::TextBox,
                    x,
                    y,
                    w: w.max(40.0),
                    h: h.max(font_size * 1.4),
                    rotation_deg: rot,
                    label,
                    fill: None,
                    stroke: [0, 0, 0, 0],
                    stroke_width: 0.0,
                    font_size,
                    text_color,
                    ..Default::default()
                });
            }
            "connector" | "line" => {
                if let Some(edge) = parse_miro_connector(item) {
                    page.add_edge(edge);
                }
            }
            "embed" | "preview" | "iframe" => {
                unsupported.record("Miro web embed", "محتوى ويب مضمّن في Miro");
            }
            "video" => {
                unsupported.record("Miro embedded video", "فيديو مضمّن في Miro");
            }
            "image" => {
                unsupported.record("Miro hosted image", "صورة مستضافة في Miro");
            }
            "document" => {
                unsupported.record("Miro embedded document", "مستند مضمّن في Miro");
            }
            "kanban" => {
                unsupported.record("Miro Kanban board widget", "لوحة كانبان في Miro");
            }
            "mindmap" | "mindmap_node" => {
                unsupported.record("Miro mindmap widget", "عنصر خريطة ذهنية في Miro");
            }
            "table" => {
                unsupported.record("Miro grid table widget", "جدول شبكي في Miro");
            }
            "mockup" => {
                unsupported.record("Miro wireframe widget", "عنصر نموذج أولي في Miro");
            }
            "" => {}
            other => {
                unsupported.record_unknown_type(other);
            }
        }
    }

    let session = build_session(vec![page])?;
    Ok(ImportedDiagram {
        source: ImportSource::Miro,
        session,
        unsupported: unsupported.finish(),
    })
}

fn item_id(item: &Value) -> Option<String> {
    item.get("id").and_then(|v| {
        v.as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .or_else(|| v.as_i64().map(|n| n.to_string()))
    })
}

fn parent_id(item: &Value) -> Option<String> {
    item.get("parent")
        .and_then(|p| {
            p.get("id")
                .and_then(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                })
                .or_else(|| p.as_str().map(str::to_string))
        })
        .or_else(|| {
            item.get("parentId")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .filter(|s| !s.trim().is_empty())
}

fn extract_miro_box(
    item: &Value,
    frame_origins: &HashMap<String, (f32, f32)>,
) -> (f32, f32, f32, f32, f32) {
    let pos = item.get("position").unwrap_or(item);
    let geom = item
        .get("geometry")
        .or_else(|| item.get("bounds"))
        .unwrap_or(item);
    let w = finite_f32(
        geom.get("width")
            .or_else(|| geom.get("w"))
            .and_then(Value::as_f64),
        160.0,
    )
    .abs()
    .max(12.0);
    let h = finite_f32(
        geom.get("height")
            .or_else(|| geom.get("h"))
            .and_then(Value::as_f64),
        100.0,
    )
    .abs()
    .max(12.0);
    let rot = finite_f32(
        geom.get("rotation")
            .or_else(|| item.get("rotation"))
            .and_then(Value::as_f64),
        0.0,
    );

    let mut px = finite_f32(pos.get("x").and_then(Value::as_f64), 0.0);
    let mut py = finite_f32(pos.get("y").and_then(Value::as_f64), 0.0);

    // Miro v2 items inside a parent frame often use `relativeTo: "parent_top_left"`.
    let rel_parent = pos
        .get("relativeTo")
        .and_then(Value::as_str)
        .is_some_and(|r| r.eq_ignore_ascii_case("parent_top_left"));
    if rel_parent
        && let Some(pid) = parent_id(item)
        && let Some(&(fx, fy)) = frame_origins.get(&pid)
    {
        px += fx;
        py += fy;
    }

    // Miro's default coordinate origin is `"center"` unless `"top_left"` is specified.
    let top_left = pos
        .get("origin")
        .and_then(Value::as_str)
        .is_some_and(|o| o.eq_ignore_ascii_case("top_left"))
        || (item.get("position").is_none() && item.get("bounds").is_none());
    let (x, y) = if top_left {
        (px, py)
    } else {
        (px - w * 0.5, py - h * 0.5)
    };
    (x, y, w, h, rot)
}

fn parse_miro_connector(item: &Value) -> Option<RawEdge> {
    let start_obj = item
        .get("startItem")
        .or_else(|| item.get("start"))
        .or_else(|| item.get("startWidget"));
    let end_obj = item
        .get("endItem")
        .or_else(|| item.get("end"))
        .or_else(|| item.get("endWidget"));
    let (from_ext, from_pt) = parse_miro_terminal(start_obj);
    let (to_ext, to_pt) = parse_miro_terminal(end_obj);
    if from_ext.is_none() && from_pt.is_none() && to_ext.is_none() && to_pt.is_none() {
        return None;
    }

    let style_obj = item.get("style").unwrap_or(&Value::Null);
    let shape_str = item
        .get("shape")
        .or_else(|| style_obj.get("lineType"))
        .and_then(Value::as_str)
        .unwrap_or("elbowed");
    let style = match shape_str.to_ascii_lowercase().as_str() {
        "curved" | "bezier" => EdgeStyle::Curved,
        "straight" => EdgeStyle::Straight,
        _ => EdgeStyle::Orthogonal,
    };

    let stroke = style_obj
        .get("strokeColor")
        .or_else(|| style_obj.get("lineColor"))
        .and_then(Value::as_str)
        .and_then(miro_color)
        .unwrap_or([30, 41, 59, 255]);
    let stroke_width = parse_numeric_str(
        style_obj
            .get("strokeWidth")
            .or_else(|| style_obj.get("thickness")),
    )
    .unwrap_or(2.0);
    let dash = DashKind::from_name(
        style_obj
            .get("strokeStyle")
            .or_else(|| style_obj.get("lineStyle"))
            .and_then(Value::as_str),
    );
    let start_arrow = map_miro_cap(
        style_obj.get("startStrokeCap").and_then(Value::as_str),
        false,
    );
    let end_arrow = map_miro_cap(style_obj.get("endStrokeCap").and_then(Value::as_str), true);

    let mut labels = Vec::new();
    let mut first_along = None;
    if let Some(caps) = item.get("captions").and_then(Value::as_array) {
        for cap in caps.iter().take(16) {
            if let Some(raw) = cap
                .get("content")
                .or_else(|| cap.get("text"))
                .and_then(Value::as_str)
            {
                let c = clean_html_text(raw);
                if !c.is_empty() {
                    if labels.is_empty()
                        && let Some(r) = parse_percent_or_ratio(cap.get("position"))
                    {
                        first_along = Some((r * 2.0 - 1.0).clamp(-1.0, 1.0));
                    }
                    labels.push(c);
                }
            }
        }
    } else if let Some(s) = item.get("text").and_then(Value::as_str) {
        let c = clean_html_text(s);
        if !c.is_empty() {
            labels.push(c);
        }
    }
    let label_along = if labels.len() == 1 { first_along } else { None };
    let font_size = parse_numeric_str(style_obj.get("fontSize"));
    let label_color = style_obj
        .get("color")
        .or_else(|| style_obj.get("textColor"))
        .and_then(Value::as_str)
        .and_then(miro_color);

    Some(RawEdge {
        from_ext,
        to_ext,
        from_pt,
        to_pt,
        label: labels.join("\n"),
        label_along,
        stroke,
        stroke_width,
        dash,
        start_arrow,
        end_arrow,
        style,
        font_size,
        label_color,
        ..Default::default()
    })
}

type ExtAnchor = (String, Option<(f32, f32)>);
type ParsedTerminal = (Option<ExtAnchor>, Option<(f32, f32)>);

fn parse_miro_terminal(term: Option<&Value>) -> ParsedTerminal {
    let Some(obj) = term.and_then(Value::as_object) else {
        return (None, None);
    };
    if let Some(id) = obj.get("id").and_then(|v| {
        v.as_str()
            .map(str::to_string)
            .or_else(|| v.as_i64().map(|n| n.to_string()))
    }) && !id.is_empty()
    {
        let ratio = if let Some(snap) = obj.get("snapTo").and_then(Value::as_str) {
            match snap.to_ascii_lowercase().as_str() {
                "top" => Some((0.5, 0.0)),
                "bottom" => Some((0.5, 1.0)),
                "left" => Some((0.0, 0.5)),
                "right" => Some((1.0, 0.5)),
                _ => None,
            }
        } else if let Some(pos) = obj.get("position").and_then(Value::as_object) {
            match (
                parse_percent_or_ratio(pos.get("x")),
                parse_percent_or_ratio(pos.get("y")),
            ) {
                (Some(rx), Some(ry)) => Some((rx, ry)),
                _ => None,
            }
        } else {
            None
        };
        return (Some((id, ratio)), None);
    }
    let pos = obj
        .get("position")
        .and_then(Value::as_object)
        .unwrap_or(obj);
    let px = pos.get("x").and_then(Value::as_f64).map(|v| v as f32);
    let py = pos.get("y").and_then(Value::as_f64).map(|v| v as f32);
    if let (Some(x), Some(y)) = (px, py)
        && x.is_finite()
        && y.is_finite()
    {
        return (None, Some((x, y)));
    }
    (None, None)
}

fn parse_percent_or_ratio(v: Option<&Value>) -> Option<f32> {
    match v? {
        Value::Number(n) => {
            let f = n.as_f64()? as f32;
            if !f.is_finite() {
                None
            } else if f > 1.0 && f <= 100.0 {
                Some((f / 100.0).clamp(0.0, 1.0))
            } else {
                Some(f.clamp(0.0, 1.0))
            }
        }
        Value::String(s) => {
            let trimmed = s.trim();
            if let Some(pct) = trimmed.strip_suffix('%') {
                let f = pct.trim().parse::<f32>().ok()?;
                f.is_finite().then_some((f / 100.0).clamp(0.0, 1.0))
            } else {
                let f = trimmed.parse::<f32>().ok()?;
                f.is_finite().then_some(f.clamp(0.0, 1.0))
            }
        }
        _ => None,
    }
}

fn parse_numeric_str(v: Option<&Value>) -> Option<f32> {
    match v? {
        Value::Number(n) => {
            let f = n.as_f64()? as f32;
            f.is_finite().then_some(f)
        }
        Value::String(s) => s
            .trim()
            .trim_end_matches("px")
            .parse::<f32>()
            .ok()
            .filter(|f| f.is_finite()),
        _ => None,
    }
}

fn miro_color(raw: &str) -> Option<Color> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "light_yellow" => Some([255, 249, 177, 255]),
        "yellow" => Some([245, 209, 40, 255]),
        "orange" => Some([255, 157, 72, 255]),
        "light_green" => Some([213, 246, 146, 255]),
        "green" => Some([201, 223, 86, 255]),
        "dark_green" => Some([147, 210, 117, 255]),
        "cyan" => Some([103, 198, 192, 255]),
        "light_pink" => Some([255, 206, 224, 255]),
        "pink" => Some([234, 148, 187, 255]),
        "violet" => Some([198, 162, 210, 255]),
        "red" => Some([242, 71, 38, 255]),
        "light_blue" => Some([166, 204, 245, 255]),
        "blue" => Some([108, 216, 250, 255]),
        "dark_blue" => Some([158, 169, 255, 255]),
        "gray" | "grey" => Some([230, 230, 230, 255]),
        "black" => Some([26, 26, 26, 255]),
        other => parse_color(other),
    }
}

fn darken_border(fill: Color) -> Color {
    [
        (u16::from(fill[0]) * 3 / 4) as u8,
        (u16::from(fill[1]) * 3 / 4) as u8,
        (u16::from(fill[2]) * 3 / 4) as u8,
        fill[3],
    ]
}

fn luminance(c: Color) -> f32 {
    (0.2126 * f32::from(c[0]) + 0.7152 * f32::from(c[1]) + 0.0722 * f32::from(c[2])) / 255.0
}

fn map_miro_shape(raw: &str) -> (NodeKind, String) {
    match raw.trim().to_ascii_lowercase().as_str() {
        "round_rectangle" | "rounded_rectangle" | "flow_chart_terminator" => {
            (NodeKind::RoundedRect, String::new())
        }
        "circle"
        | "ellipse"
        | "flow_chart_connector"
        | "flow_chart_or"
        | "flow_chart_summing_junction" => (NodeKind::Ellipse, String::new()),
        "rhombus" | "diamond" | "flow_chart_decision" => (NodeKind::Diamond, String::new()),
        "can" | "cylinder" | "flow_chart_magnetic_disk" | "flow_chart_online_storage" => {
            (NodeKind::Cylinder, String::new())
        }
        "parallelogram" | "flow_chart_input_output" => (NodeKind::Parallelogram, String::new()),
        "hexagon" | "flow_chart_preparation" => (
            NodeKind::Rectangle,
            "shape=hexagon;perimeter=hexagonPerimeter2;whiteSpace=wrap;html=0;".to_string(),
        ),
        "triangle" | "right_triangle" => (
            NodeKind::Rectangle,
            "triangle;whiteSpace=wrap;html=0;".to_string(),
        ),
        "cloud" => (
            NodeKind::Ellipse,
            "ellipse;shape=cloud;whiteSpace=wrap;html=0;".to_string(),
        ),
        "flow_chart_document" | "flow_chart_multidocument" => (
            NodeKind::Rectangle,
            "shape=document;whiteSpace=wrap;html=0;".to_string(),
        ),
        "wedge_round_rectangle_callout" | "callout" => (
            NodeKind::Rectangle,
            "shape=callout;whiteSpace=wrap;html=0;".to_string(),
        ),
        "flow_chart_note" | "note" => (
            NodeKind::Rectangle,
            "shape=note;size=14;whiteSpace=wrap;html=0;".to_string(),
        ),
        _ => (NodeKind::Rectangle, String::new()),
    }
}

fn map_miro_cap(raw: Option<&str>, default_arrow: bool) -> Option<Arrow> {
    let Some(s) = raw else {
        return default_arrow.then_some(Arrow::Classic);
    };
    match s.trim().to_ascii_lowercase().as_str() {
        "" | "none" => None,
        "arrow" | "open_arrow" => Some(Arrow::Open),
        "stealth" => Some(Arrow::Stealth),
        "triangle" | "filled_triangle" => Some(Arrow::Block),
        "diamond" | "filled_diamond" => Some(Arrow::Diamond),
        "oval" | "filled_oval" | "circle" => Some(Arrow::Oval),
        "erd_one" | "erd_only_one" => Some(Arrow::ErOne),
        "erd_many" | "erd_one_or_many" | "erd_zero_or_many" => Some(Arrow::ErMany),
        _ => Some(Arrow::Classic),
    }
}
