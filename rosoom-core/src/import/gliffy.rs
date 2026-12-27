// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust offline Gliffy (`.gliffy` / `.gon`) JSON diagram importer.

use super::{
    DashKind, EdgeStyle, ImportSource, ImportedDiagram, MAX_ITEMS_PER_PAGE, PageBuilder, RawEdge,
    RawShape, UnsupportedTracker, build_session, clean_html_text, finite_f32, parse_color,
    sanitize_inline, with_opacity,
};
use crate::{
    Arrow, Color, INK,
    edit::{Layer, NodeKind},
};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::collections::HashMap;

pub(super) fn matches(val: &Value, ext_hint: Option<&str>) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    if obj
        .get("contentType")
        .and_then(Value::as_str)
        .is_some_and(|c| c.to_ascii_lowercase().contains("gliffy"))
    {
        return true;
    }
    if matches!(ext_hint, Some("gliffy" | "gon"))
        && (obj.contains_key("stage") || obj.contains_key("pages"))
    {
        return true;
    }
    obj.get("stage")
        .and_then(Value::as_object)
        .is_some_and(|st| st.get("objects").is_some_and(Value::is_array))
}

#[derive(Default)]
struct ExtractedText {
    text: String,
    font_size: Option<f32>,
    color: Option<Color>,
    bold: bool,
}

pub(super) fn import(val: &Value) -> Result<ImportedDiagram> {
    let obj = val
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("Gliffy root must be a JSON object"))?;
    let mut unsupported = UnsupportedTracker::default();
    let mut builders = Vec::new();

    if let Some(pages_arr) = obj.get("pages").and_then(Value::as_array) {
        for (idx, p) in pages_arr.iter().take(64).enumerate() {
            let title = p
                .get("title")
                .or_else(|| p.get("name"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Page {}", idx + 1));
            let stage = p.get("stage").unwrap_or(p);
            builders.push(import_stage(stage, &title, &mut unsupported)?);
        }
    } else if let Some(stage) = obj.get("stage") {
        let title = obj
            .get("metadata")
            .and_then(|m| m.get("title"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Gliffy");
        builders.push(import_stage(stage, title, &mut unsupported)?);
    } else {
        anyhow::bail!("Gliffy document missing stage");
    }

    let session = build_session(builders)?;
    Ok(ImportedDiagram {
        source: ImportSource::Gliffy,
        session,
        unsupported: unsupported.finish(),
    })
}

fn import_stage(
    stage: &Value,
    title: &str,
    unsupported: &mut UnsupportedTracker,
) -> Result<PageBuilder> {
    let mut page = PageBuilder::new(title);
    if let Some(bg) = stage
        .get("background")
        .and_then(Value::as_str)
        .and_then(parse_color)
    {
        page.background = Some(format!("#{:02x}{:02x}{:02x}", bg[0], bg[1], bg[2]));
    }
    let sw = finite_f32(stage.get("width").and_then(Value::as_f64), 0.0);
    let sh = finite_f32(stage.get("height").and_then(Value::as_f64), 0.0);
    if sw >= 200.0 && sh >= 200.0 {
        page.explicit_size = Some((sw, sh));
    }

    let mut layer_map: HashMap<String, usize> = HashMap::new();
    if let Some(layers) = stage.get("layers").and_then(Value::as_array)
        && !layers.is_empty()
    {
        let mut parsed_layers = Vec::new();
        for l in layers.iter().take(32) {
            let name = sanitize_inline(l.get("name").and_then(Value::as_str).unwrap_or(""), 96);
            let visible = l.get("visible").and_then(Value::as_bool).unwrap_or(true);
            let locked = l.get("locked").and_then(Value::as_bool).unwrap_or(false);
            let idx = parsed_layers.len();
            if let Some(guid) = l.get("guid").and_then(Value::as_str) {
                layer_map.insert(guid.to_string(), idx);
            }
            parsed_layers.push(Layer {
                name,
                hidden: !visible,
                locked,
            });
        }
        if !parsed_layers.is_empty() {
            page.layers = parsed_layers;
        }
    }

    if let Some(objects) = stage.get("objects").and_then(Value::as_array) {
        ensure!(
            objects.len() <= MAX_ITEMS_PER_PAGE * 2,
            "Gliffy object count exceeds safety limit"
        );
        for item in objects {
            visit_object(item, 0.0, 0.0, None, 0, &layer_map, &mut page, unsupported);
        }
    }

    Ok(page)
}

#[allow(clippy::too_many_arguments)]
fn visit_object(
    item: &Value,
    ox: f32,
    oy: f32,
    parent_id: Option<&str>,
    depth: usize,
    layer_map: &HashMap<String, usize>,
    page: &mut PageBuilder,
    unsupported: &mut UnsupportedTracker,
) {
    if depth > 16 || !page.can_add_item() {
        return;
    }
    if item.get("hidden").and_then(Value::as_bool) == Some(true) {
        return;
    }

    let ext_id = value_id(item.get("id"));
    let uid = item.get("uid").and_then(Value::as_str).unwrap_or("");
    let x = ox + finite_f32(item.get("x").and_then(Value::as_f64), 0.0);
    let y = oy + finite_f32(item.get("y").and_then(Value::as_f64), 0.0);
    let w = finite_f32(item.get("width").and_then(Value::as_f64), 120.0);
    let h = finite_f32(item.get("height").and_then(Value::as_f64), 60.0);
    let rotation = finite_f32(item.get("rotation").and_then(Value::as_f64), 0.0);
    let layer = item
        .get("layerId")
        .and_then(Value::as_str)
        .and_then(|g| layer_map.get(g).copied())
        .unwrap_or(0);

    let graphic = item.get("graphic");
    let g_type = graphic
        .and_then(|g| g.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("");

    let children = item
        .get("children")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    // Collect attached Text children (Gliffy stores shape & line labels as child Text objects).
    let mut attached = ExtractedText::default();
    let mut non_text_children = Vec::new();
    for ch in children {
        let ch_gtype = ch
            .get("graphic")
            .and_then(|g| g.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if ch_gtype.eq_ignore_ascii_case("Text") {
            let extracted = extract_gliffy_text(ch.get("graphic"));
            if !extracted.text.is_empty() {
                if !attached.text.is_empty() {
                    attached.text.push('\n');
                }
                attached.text.push_str(&extracted.text);
                if attached.font_size.is_none() {
                    attached.font_size = extracted.font_size;
                }
                if attached.color.is_none() {
                    attached.color = extracted.color;
                }
                attached.bold |= extracted.bold;
            }
        } else {
            non_text_children.push(ch);
        }
    }

    match g_type {
        "Shape" => {
            let sh = graphic.and_then(|g| g.get("Shape")).unwrap_or(&Value::Null);
            let tid = sh.get("tid").and_then(Value::as_str).unwrap_or("");
            let opacity =
                finite_f32(sh.get("opacity").and_then(Value::as_f64), 1.0).clamp(0.0, 1.0);
            let fill = sh
                .get("fillColor")
                .and_then(Value::as_str)
                .and_then(parse_color)
                .map(|c| with_opacity(c, opacity));
            let stroke = sh
                .get("strokeColor")
                .and_then(Value::as_str)
                .and_then(parse_color)
                .map(|c| with_opacity(c, opacity))
                .unwrap_or([30, 41, 59, 255]);
            let stroke_width = finite_f32(sh.get("strokeWidth").and_then(Value::as_f64), 2.0);
            let dash = DashKind::from_name(sh.get("dashStyle").and_then(Value::as_str));
            let (kind, custom_style, is_frame) = map_gliffy_shape(uid, tid);

            page.add_shape(RawShape {
                ext_id: ext_id.clone(),
                parent_ext_id: parent_id.map(str::to_string),
                kind,
                custom_style,
                x,
                y,
                w,
                h,
                rotation_deg: rotation,
                label: attached.text,
                fill,
                stroke,
                stroke_width,
                dash,
                font_size: attached.font_size.unwrap_or(14.0),
                text_color: attached.color.unwrap_or(INK),
                bold: attached.bold,
                is_frame: is_frame || !non_text_children.is_empty(),
                layer,
                radius: (kind == NodeKind::RoundedRect).then_some(8.0),
                ..Default::default()
            });

            for ch in non_text_children {
                visit_object(
                    ch,
                    x,
                    y,
                    ext_id.as_deref(),
                    depth + 1,
                    layer_map,
                    page,
                    unsupported,
                );
            }
        }
        "Text" => {
            let own = extract_gliffy_text(graphic);
            let label = if !own.text.is_empty() {
                own.text
            } else {
                attached.text
            };
            if !label.is_empty() {
                page.add_shape(RawShape {
                    ext_id,
                    parent_ext_id: parent_id.map(str::to_string),
                    kind: NodeKind::TextBox,
                    x,
                    y,
                    w: w.max(32.0),
                    h: h.max(24.0),
                    rotation_deg: rotation,
                    label,
                    fill: None,
                    stroke: [0, 0, 0, 0],
                    stroke_width: 0.0,
                    font_size: own.font_size.or(attached.font_size).unwrap_or(14.0),
                    text_color: own.color.or(attached.color).unwrap_or(INK),
                    bold: own.bold || attached.bold,
                    layer,
                    ..Default::default()
                });
            }
        }
        "Line" => {
            let ln = graphic.and_then(|g| g.get("Line")).unwrap_or(&Value::Null);
            let stroke = ln
                .get("strokeColor")
                .and_then(Value::as_str)
                .and_then(parse_color)
                .unwrap_or([30, 41, 59, 255]);
            let stroke_width = finite_f32(ln.get("strokeWidth").and_then(Value::as_f64), 2.0);
            let dash = DashKind::from_name(ln.get("dashStyle").and_then(Value::as_str));
            let interp = ln
                .get("interpolationType")
                .and_then(Value::as_str)
                .unwrap_or("linear");
            let style = if interp.eq_ignore_ascii_case("orthogonal") {
                EdgeStyle::Orthogonal
            } else if matches!(interp, "cubic" | "bezier" | "curved") {
                EdgeStyle::Curved
            } else {
                EdgeStyle::Straight
            };
            let start_arrow = map_gliffy_arrow(ln.get("startArrow"));
            let end_arrow = map_gliffy_arrow(ln.get("endArrow"));

            let mut pts = Vec::new();
            if let Some(cp) = ln.get("controlPath").and_then(Value::as_array) {
                for p in cp.iter().take(512) {
                    if let Some(arr) = p.as_array()
                        && arr.len() >= 2
                    {
                        let px = x + finite_f32(arr[0].as_f64(), 0.0);
                        let py = y + finite_f32(arr[1].as_f64(), 0.0);
                        pts.push((px, py));
                    }
                }
            }
            let from_pt = pts.first().copied();
            let to_pt = pts.last().copied();
            let waypoints = if pts.len() > 2 {
                pts[1..pts.len() - 1].to_vec()
            } else {
                Vec::new()
            };

            let constraints = item.get("constraints");
            let from_ext = parse_gliffy_constraint(
                constraints.and_then(|c| c.get("startConstraint")),
                "StartPositionConstraint",
            );
            let to_ext = parse_gliffy_constraint(
                constraints.and_then(|c| c.get("endConstraint")),
                "EndPositionConstraint",
            );

            page.add_edge(RawEdge {
                from_ext,
                to_ext,
                from_pt,
                to_pt,
                waypoints,
                label: attached.text,
                stroke,
                stroke_width,
                dash,
                start_arrow,
                end_arrow,
                style,
                font_size: attached.font_size,
                label_color: attached.color,
                layer,
                ..Default::default()
            });
        }
        "Image" | "Svg" => {
            unsupported.record(
                "external or custom Gliffy graphic",
                "رسم أو صورة خارجية في Gliffy",
            );
        }
        "Mindmap" => {
            unsupported.record("Gliffy mindmap widget", "عنصر خريطة ذهنية في Gliffy");
        }
        "" if !non_text_children.is_empty() => {
            // Group container object without its own graphic.
            page.add_shape(RawShape {
                ext_id: ext_id.clone(),
                parent_ext_id: parent_id.map(str::to_string),
                kind: NodeKind::RoundedRect,
                x,
                y,
                w,
                h,
                rotation_deg: rotation,
                label: attached.text,
                fill: Some([113, 158, 200, 16]),
                stroke: [115, 149, 186, 180],
                stroke_width: 1.0,
                is_frame: true,
                layer,
                radius: Some(8.0),
                ..Default::default()
            });
            for ch in non_text_children {
                visit_object(
                    ch,
                    x,
                    y,
                    ext_id.as_deref(),
                    depth + 1,
                    layer_map,
                    page,
                    unsupported,
                );
            }
        }
        "" => {}
        other => {
            unsupported.record_unknown_type(other);
        }
    }
}

fn value_id(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn extract_gliffy_text(graphic: Option<&Value>) -> ExtractedText {
    let Some(t_obj) = graphic.and_then(|g| g.get("Text")) else {
        return ExtractedText::default();
    };
    let html = t_obj.get("html").and_then(Value::as_str).unwrap_or("");
    let text = clean_html_text(html);
    let lower = html.to_ascii_lowercase();
    let bold = lower.contains("<b>")
        || lower.contains("<strong>")
        || lower.contains("font-weight:bold")
        || lower.contains("font-weight: bold");
    let font_size = extract_inline_css(html, "font-size:")
        .and_then(|v| {
            v.trim_end_matches("px")
                .trim_end_matches("pt")
                .trim()
                .parse::<f32>()
                .ok()
        })
        .filter(|v| v.is_finite());
    let color = extract_inline_css(html, "color:").and_then(parse_color);
    ExtractedText {
        text,
        font_size,
        color,
        bold,
    }
}

fn extract_inline_css<'a>(html: &'a str, key: &str) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find(key) {
        let pos = search_from + rel;
        let prev = if pos > 0 {
            lower.as_bytes()[pos - 1]
        } else {
            b';'
        };
        // Avoid matching `background-color:` when searching for `color:`.
        if prev != b'-' {
            let start = pos + key.len();
            let rest = &html[start..];
            let end = rest.find([';', '"', '\'', '>']).unwrap_or(rest.len());
            return Some(rest[..end].trim());
        }
        search_from = pos + key.len();
    }
    None
}

fn parse_gliffy_constraint(
    c_obj: Option<&Value>,
    inner_key: &str,
) -> Option<(String, Option<(f32, f32)>)> {
    let obj = c_obj?;
    let inner = obj.get(inner_key).unwrap_or(obj);
    let node_id = value_id(inner.get("nodeId"))?;
    let px = inner.get("px").and_then(Value::as_f64).map(|v| v as f32);
    let py = inner.get("py").and_then(Value::as_f64).map(|v| v as f32);
    let ratio = match (px, py) {
        (Some(rx), Some(ry)) if rx.is_finite() && ry.is_finite() => {
            Some((rx.clamp(0.0, 1.0), ry.clamp(0.0, 1.0)))
        }
        _ => None,
    };
    Some((node_id, ratio))
}

fn map_gliffy_shape(uid: &str, tid: &str) -> (NodeKind, String, bool) {
    let combined = format!("{uid} {tid}").to_ascii_lowercase();
    if combined.contains("swimlane") || combined.contains("pool") || combined.contains("container")
    {
        (NodeKind::RoundedRect, String::new(), true)
    } else if combined.contains("decision")
        || combined.contains("diamond")
        || combined.contains("rhombus")
    {
        (NodeKind::Diamond, String::new(), false)
    } else if combined.contains("ellipse")
        || combined.contains("circle")
        || combined.contains("start_end")
        || combined.contains("terminator")
        || combined.contains("connector")
    {
        (NodeKind::Ellipse, String::new(), false)
    } else if combined.contains("database") || combined.contains("cylinder") {
        (NodeKind::Cylinder, String::new(), false)
    } else if combined.contains("input_output")
        || combined.contains("parallelogram")
        || combined.ends_with(".data")
    {
        (NodeKind::Parallelogram, String::new(), false)
    } else if combined.contains("document") {
        (
            NodeKind::Rectangle,
            "shape=document;whiteSpace=wrap;html=0;".to_string(),
            false,
        )
    } else if combined.contains("note") {
        (
            NodeKind::Rectangle,
            "shape=note;whiteSpace=wrap;html=0;".to_string(),
            false,
        )
    } else if combined.contains("hexagon") || combined.contains("preparation") {
        (
            NodeKind::Rectangle,
            "shape=hexagon;perimeter=hexagonPerimeter2;whiteSpace=wrap;html=0;".to_string(),
            false,
        )
    } else if combined.contains("triangle") {
        (
            NodeKind::Rectangle,
            "triangle;whiteSpace=wrap;html=0;".to_string(),
            false,
        )
    } else if combined.contains("cloud") {
        (
            NodeKind::Ellipse,
            "ellipse;shape=cloud;whiteSpace=wrap;html=0;".to_string(),
            false,
        )
    } else if combined.contains("round") {
        (NodeKind::RoundedRect, String::new(), false)
    } else {
        (NodeKind::Rectangle, String::new(), false)
    }
}

fn map_gliffy_arrow(v: Option<&Value>) -> Option<Arrow> {
    match v? {
        Value::Number(n) => match n.as_u64().unwrap_or(0) {
            0 => None,
            1 => Some(Arrow::Open),
            2 => Some(Arrow::Classic),
            3 | 4 => Some(Arrow::Block),
            5 | 6 => Some(Arrow::Diamond),
            7 | 8 => Some(Arrow::Oval),
            9..=16 => Some(Arrow::ErMany),
            _ => Some(Arrow::Classic),
        },
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "" | "none" | "0" => None,
            "open" | "1" => Some(Arrow::Open),
            "diamond" => Some(Arrow::Diamond),
            "circle" | "oval" => Some(Arrow::Oval),
            _ => Some(Arrow::Classic),
        },
        _ => None,
    }
}
