// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust offline Excalidraw (`.excalidraw` / `.excalidraw.json`) importer.

use super::{
    DashKind, EdgeStyle, ImportSource, ImportedDiagram, MAX_ITEMS_PER_PAGE, MAX_WAYPOINTS,
    PageBuilder, RawEdge, RawShape, UnsupportedTracker, build_session, downsample_points,
    finite_f32, parse_color, with_opacity,
};
use crate::{Arrow, Color, INK, edit::NodeKind};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(super) fn matches(val: &Value, ext_hint: Option<&str>) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    if obj
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|t| t.eq_ignore_ascii_case("excalidraw"))
    {
        return true;
    }
    if obj
        .get("source")
        .and_then(Value::as_str)
        .is_some_and(|s| s.to_ascii_lowercase().contains("excalidraw"))
        && obj.get("elements").is_some_and(Value::is_array)
    {
        return true;
    }
    ext_hint == Some("excalidraw") && obj.get("elements").is_some_and(Value::is_array)
}

#[derive(Clone)]
struct BoundLabel {
    text: String,
    font_size: Option<f32>,
    color: Option<Color>,
}

pub(super) fn import(val: &Value) -> Result<ImportedDiagram> {
    let obj = val
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("Excalidraw root must be a JSON object"))?;
    let elements = obj
        .get("elements")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("Excalidraw document missing elements array"))?;
    ensure!(
        elements.len() <= MAX_ITEMS_PER_PAGE * 4,
        "Excalidraw element count exceeds safety limit"
    );

    let mut page = PageBuilder::new("Excalidraw");
    if let Some(bg) = obj
        .get("appState")
        .and_then(|a| a.get("viewBackgroundColor"))
        .and_then(Value::as_str)
        .and_then(parse_color)
    {
        page.background = Some(format!("#{:02x}{:02x}{:02x}", bg[0], bg[1], bg[2]));
    }

    // Collect valid container IDs so bound text attaches to its parent shape/arrow,
    // while orphaned `containerId` text falls back to a standalone TextBox.
    let mut valid_containers: HashSet<String> = HashSet::new();
    for el in elements {
        if el.get("isDeleted").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let kind = el.get("type").and_then(Value::as_str).unwrap_or("");
        if matches!(
            kind,
            "rectangle" | "ellipse" | "diamond" | "frame" | "magicframe" | "arrow" | "line"
        ) && let Some(id) = el.get("id").and_then(Value::as_str)
            && !id.is_empty()
        {
            valid_containers.insert(id.to_string());
        }
    }

    let mut bound_labels: HashMap<String, BoundLabel> = HashMap::new();
    for el in elements {
        if el.get("isDeleted").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if el.get("type").and_then(Value::as_str) == Some("text")
            && let Some(cid) = el.get("containerId").and_then(Value::as_str)
            && valid_containers.contains(cid)
        {
            let txt = el
                .get("text")
                .or_else(|| el.get("originalText"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if !txt.is_empty() {
                let fs = el
                    .get("fontSize")
                    .and_then(Value::as_f64)
                    .map(|v| (v as f32).clamp(8.0, 96.0));
                let col = el
                    .get("strokeColor")
                    .and_then(Value::as_str)
                    .and_then(parse_color);
                bound_labels
                    .entry(cid.to_string())
                    .and_modify(|prev| {
                        prev.text.push('\n');
                        prev.text.push_str(txt);
                    })
                    .or_insert_with(|| BoundLabel {
                        text: txt.to_string(),
                        font_size: fs,
                        color: col,
                    });
            }
        }
    }

    let mut unsupported = UnsupportedTracker::default();

    for el in elements {
        if el.get("isDeleted").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let kind = el.get("type").and_then(Value::as_str).unwrap_or("");
        let id = el
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let x = finite_f32(el.get("x").and_then(Value::as_f64), 0.0);
        let y = finite_f32(el.get("y").and_then(Value::as_f64), 0.0);
        let w = finite_f32(el.get("width").and_then(Value::as_f64), 120.0);
        let h = finite_f32(el.get("height").and_then(Value::as_f64), 60.0);
        let angle_rad = finite_f32(el.get("angle").and_then(Value::as_f64), 0.0);
        let rotation_deg = angle_rad.to_degrees();
        let opacity =
            finite_f32(el.get("opacity").and_then(Value::as_f64), 100.0).clamp(0.0, 100.0) / 100.0;

        let stroke_base = el
            .get("strokeColor")
            .and_then(Value::as_str)
            .and_then(parse_color)
            .unwrap_or([30, 41, 59, 255]);
        let stroke = with_opacity(stroke_base, opacity);
        let fill = el
            .get("backgroundColor")
            .and_then(Value::as_str)
            .and_then(parse_color)
            .map(|c| with_opacity(c, opacity));
        let stroke_width = finite_f32(el.get("strokeWidth").and_then(Value::as_f64), 2.0);
        let dash = match el.get("strokeStyle").and_then(Value::as_str) {
            Some("dashed") => DashKind::Dashed,
            Some("dotted") => DashKind::Dotted,
            _ => DashKind::Solid,
        };
        let parent_frame = el
            .get("frameId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let group_ids: Vec<String> = el
            .get("groupIds")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .take(8)
                    .filter_map(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let inline_label = el
            .get("label")
            .and_then(|l| l.get("text"))
            .or_else(|| el.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let bound = id.as_ref().and_then(|k| bound_labels.get(k));

        match kind {
            "rectangle" | "ellipse" | "diamond" | "frame" | "magicframe" => {
                let is_frame = matches!(kind, "frame" | "magicframe");
                let has_roundness = el.get("roundness").is_some_and(|r| !r.is_null());
                let node_kind = match kind {
                    "ellipse" => NodeKind::Ellipse,
                    "diamond" => NodeKind::Diamond,
                    "frame" | "magicframe" => NodeKind::RoundedRect,
                    _ if has_roundness => NodeKind::RoundedRect,
                    _ => NodeKind::Rectangle,
                };
                let label = if is_frame {
                    el.get("name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                        .or_else(|| bound.map(|b| b.text.clone()))
                        .unwrap_or_else(|| "Frame".to_string())
                } else if let Some(b) = bound {
                    b.text.clone()
                } else {
                    inline_label.to_string()
                };

                if kind == "magicframe" {
                    unsupported.record("AI magic frame logic", "منطق الإطار الذكي");
                }
                page.add_shape(RawShape {
                    ext_id: id,
                    parent_ext_id: parent_frame,
                    group_ext_ids: group_ids,
                    kind: node_kind,
                    x: if w < 0.0 { x + w } else { x },
                    y: if h < 0.0 { y + h } else { y },
                    w: w.abs(),
                    h: h.abs(),
                    rotation_deg,
                    label,
                    fill: if is_frame && fill.is_none() {
                        Some([113, 158, 200, 20])
                    } else {
                        fill
                    },
                    stroke: if is_frame {
                        [115, 149, 186, 255]
                    } else {
                        stroke
                    },
                    stroke_width,
                    dash,
                    font_size: bound.and_then(|b| b.font_size).unwrap_or(15.0),
                    text_color: bound.and_then(|b| b.color).unwrap_or(INK),
                    is_frame,
                    radius: (node_kind == NodeKind::RoundedRect).then_some(10.0),
                    ..Default::default()
                });
            }
            "text" => {
                if el
                    .get("containerId")
                    .and_then(Value::as_str)
                    .is_some_and(|cid| valid_containers.contains(cid))
                {
                    continue;
                }
                let text = el
                    .get("text")
                    .or_else(|| el.get("originalText"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if text.is_empty() {
                    continue;
                }
                let font_size = finite_f32(el.get("fontSize").and_then(Value::as_f64), 16.0);
                page.add_shape(RawShape {
                    ext_id: id,
                    parent_ext_id: parent_frame,
                    group_ext_ids: group_ids,
                    kind: NodeKind::TextBox,
                    x,
                    y,
                    w: w.abs().max(24.0),
                    h: h.abs().max(font_size * 1.4),
                    rotation_deg,
                    label: text.to_string(),
                    fill: None,
                    stroke: [0, 0, 0, 0],
                    stroke_width: 0.0,
                    font_size,
                    text_color: stroke,
                    ..Default::default()
                });
            }
            "arrow" | "line" => {
                let pts = extract_relative_points(el, x, y, w, h);
                let from_pt = pts.first().copied();
                let to_pt = pts.last().copied();
                let mids = if pts.len() > 2 {
                    downsample_points(pts[1..pts.len() - 1].to_vec(), MAX_WAYPOINTS)
                } else {
                    Vec::new()
                };
                let start_bind = parse_binding(el.get("startBinding"));
                let end_bind = parse_binding(el.get("endBinding"));
                let is_arrow = kind == "arrow";
                let start_arrow = map_arrowhead(el.get("startArrowhead"), false);
                let end_arrow = map_arrowhead(el.get("endArrowhead"), is_arrow);
                let elbowed = el.get("elbowed").and_then(Value::as_bool) == Some(true);
                let has_roundness = el.get("roundness").is_some_and(|r| !r.is_null());
                let style = if !is_arrow
                    && start_bind.is_none()
                    && end_bind.is_none()
                    && start_arrow.is_none()
                    && end_arrow.is_none()
                {
                    EdgeStyle::Outline
                } else if elbowed {
                    EdgeStyle::Orthogonal
                } else if has_roundness && !mids.is_empty() {
                    EdgeStyle::Curved
                } else {
                    EdgeStyle::Straight
                };
                let label = bound
                    .map(|b| b.text.clone())
                    .unwrap_or_else(|| inline_label.to_string());
                page.add_edge(RawEdge {
                    from_ext: start_bind,
                    to_ext: end_bind,
                    from_pt,
                    to_pt,
                    waypoints: mids,
                    label,
                    stroke,
                    stroke_width,
                    dash,
                    start_arrow,
                    end_arrow,
                    style,
                    font_size: bound.and_then(|b| b.font_size),
                    label_color: bound.and_then(|b| b.color),
                    ..Default::default()
                });
            }
            "freedraw" => {
                let mut pts = extract_relative_points(el, x, y, w, h);
                if pts.len() == 1 {
                    pts.push((pts[0].0 + 1.5, pts[0].1));
                }
                if pts.len() >= 2 {
                    let pts = downsample_points(pts, MAX_WAYPOINTS);
                    let from_pt = pts.first().copied();
                    let to_pt = pts.last().copied();
                    let mids = if pts.len() > 2 {
                        pts[1..pts.len() - 1].to_vec()
                    } else {
                        Vec::new()
                    };
                    page.add_edge(RawEdge {
                        from_pt,
                        to_pt,
                        waypoints: mids,
                        stroke,
                        stroke_width,
                        dash,
                        start_arrow: None,
                        end_arrow: None,
                        style: EdgeStyle::Outline,
                        ..Default::default()
                    });
                }
            }
            "embeddable" | "iframe" => {
                unsupported.record("embedded web widget", "عنصر ويب مضمّن");
            }
            "image" => {
                unsupported.record("embedded or external image", "صورة مضمّنة أو خارجية");
            }
            "" => {}
            other => {
                unsupported.record_unknown_type(other);
            }
        }
    }

    let session = build_session(vec![page])?;
    Ok(ImportedDiagram {
        source: ImportSource::Excalidraw,
        session,
        unsupported: unsupported.finish(),
    })
}

fn extract_relative_points(el: &Value, ox: f32, oy: f32, w: f32, h: f32) -> Vec<(f32, f32)> {
    let Some(arr) = el.get("points").and_then(Value::as_array) else {
        return vec![(ox, oy), (ox + w, oy + h)];
    };
    let mut pts = Vec::with_capacity(arr.len().min(2048));
    let step = (arr.len() / 1024).max(1);
    for (idx, item) in arr.iter().enumerate() {
        if idx % step != 0 && idx + 1 != arr.len() {
            continue;
        }
        if let Some(pair) = item.as_array()
            && pair.len() >= 2
        {
            let dx = finite_f32(pair[0].as_f64(), 0.0);
            let dy = finite_f32(pair[1].as_f64(), 0.0);
            pts.push((ox + dx, oy + dy));
        }
    }
    if pts.len() < 2
        && let Some(&first) = pts.first()
    {
        pts.push((first.0 + w.max(1.5), first.1 + h));
    } else if pts.is_empty() {
        pts.push((ox, oy));
        pts.push((ox + w.max(1.5), oy + h));
    }
    pts
}

fn parse_binding(val: Option<&Value>) -> Option<(String, Option<(f32, f32)>)> {
    let obj = val?.as_object()?;
    let id = obj.get("elementId")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let ratio = obj
        .get("fixedPoint")
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 2)
        .and_then(|a| {
            let rx = a[0].as_f64()? as f32;
            let ry = a[1].as_f64()? as f32;
            (rx.is_finite() && ry.is_finite()).then_some((rx.clamp(0.0, 1.0), ry.clamp(0.0, 1.0)))
        });
    Some((id.to_string(), ratio))
}

fn map_arrowhead(val: Option<&Value>, default_arrow: bool) -> Option<Arrow> {
    match val {
        None if default_arrow => Some(Arrow::Open),
        None => None,
        Some(v) if v.is_null() => None,
        Some(v) => match v.as_str().unwrap_or("") {
            "" | "none" => None,
            "arrow" => Some(Arrow::Open),
            "triangle" | "triangle_outline" => Some(Arrow::Block),
            "diamond" | "diamond_outline" => Some(Arrow::Diamond),
            "dot" | "circle" | "circle_outline" => Some(Arrow::Oval),
            "bar" => Some(Arrow::BaseDash),
            "crowfoot_many" | "crows_foot_many" => Some(Arrow::ErMany),
            "crowfoot_one" => Some(Arrow::ErOne),
            "crowfoot_one_or_many" => Some(Arrow::ErOneToMany),
            _ => Some(Arrow::Open),
        },
    }
}
