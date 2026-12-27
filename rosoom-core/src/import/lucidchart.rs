// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust offline Lucidchart (`.lucid` ZIP package, Standard Import/Export JSON,
//! and Lucidchart GraphML/draw.io export bundle) importer.

use super::{
    DashKind, EdgeStyle, ImportSource, ImportedDiagram, MAX_IMPORT_JSON_BYTES,
    MAX_IMPORT_XML_BYTES, MAX_ITEMS_PER_PAGE, MAX_JSON_DEPTH, PageBuilder, RawEdge, RawShape,
    UnsupportedTracker, build_session, clean_html_text, ensure_json_depth, finite_f32, graphml,
    parse_color,
};
use crate::{
    Arrow, Color, INK,
    edit::{DiagramSession, NodeKind},
    formats::office::Package,
};
use anyhow::{Result, ensure};
use serde_json::Value;

pub(super) fn import_zip(pkg: &Package<'_>) -> Result<Option<ImportedDiagram>> {
    let names: Vec<String> = pkg.names().map(str::to_string).collect();

    // 1. Standard `.lucid` package with `document.json` (or `chart.json`).
    if let Some(doc_entry) = names
        .iter()
        .find(|n| matches!(n.as_str(), "document.json" | "chart.json" | "lucid.json"))
    {
        let raw = pkg
            .read(doc_entry, MAX_IMPORT_JSON_BYTES)
            .map_err(|e| anyhow::anyhow!("Lucidchart package read error: {e:?}"))?;
        ensure_json_depth(&raw, MAX_JSON_DEPTH)?;
        let val: Value = serde_json::from_slice(&raw)?;
        return import_json(&val).map(Some);
    }

    // 2. Multi-file Lucidchart package with `pages/*.json`.
    let mut page_files: Vec<String> = names
        .iter()
        .filter(|n| n.starts_with("pages/") && n.ends_with(".json"))
        .cloned()
        .collect();
    if !page_files.is_empty() {
        page_files.sort();
        let mut unsupported = UnsupportedTracker::default();
        let mut builders = Vec::new();
        for (idx, p_name) in page_files.into_iter().take(64).enumerate() {
            let raw = pkg
                .read(&p_name, MAX_IMPORT_JSON_BYTES)
                .map_err(|e| anyhow::anyhow!("Lucidchart page read error: {e:?}"))?;
            ensure_json_depth(&raw, MAX_JSON_DEPTH)?;
            let p_val: Value = serde_json::from_slice(&raw)?;
            builders.push(parse_page(&p_val, idx, &mut unsupported)?);
        }
        let session = build_session(builders)?;
        return Ok(Some(ImportedDiagram {
            source: ImportSource::Lucidchart,
            session,
            unsupported: unsupported.finish(),
        }));
    }

    // 3. Lucidchart export bundle wrapping `.graphml` or `.drawio`.
    if let Some(gml_entry) = names.iter().find(|n| n.ends_with(".graphml")) {
        let raw = pkg
            .read(gml_entry, MAX_IMPORT_XML_BYTES)
            .map_err(|e| anyhow::anyhow!("Lucidchart GraphML read error: {e:?}"))?;
        let text = std::str::from_utf8(&raw)?;
        let doc = crate::formats::parse_xml(text, 80_000)?;
        let mut imported = graphml::import(doc.root_element())?;
        imported.source = ImportSource::Lucidchart;
        return Ok(Some(imported));
    }

    if let Some(dio_entry) = names
        .iter()
        .find(|n| n.ends_with(".drawio") || n.ends_with(".dio"))
    {
        let raw = pkg
            .read(dio_entry, MAX_IMPORT_XML_BYTES)
            .map_err(|e| anyhow::anyhow!("Lucidchart draw.io export read error: {e:?}"))?;
        let session = DiagramSession::from_drawio(&raw)?;
        return Ok(Some(ImportedDiagram {
            source: ImportSource::Lucidchart,
            session,
            unsupported: Vec::new(),
        }));
    }

    Ok(None)
}

pub(super) fn matches(val: &Value, ext_hint: Option<&str>) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    if ext_hint == Some("lucid") {
        return true;
    }
    for key in ["product", "source", "app"] {
        if obj
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| s.to_ascii_lowercase().contains("lucid"))
        {
            return true;
        }
    }
    if obj.contains_key("lucidVersion") {
        return true;
    }
    let Some(pages) = obj.get("pages").and_then(Value::as_array) else {
        return false;
    };
    pages.first().and_then(Value::as_object).is_some_and(|p| {
        p.contains_key("shapes")
            || p.contains_key("lines")
            || p.contains_key("blocks")
            || (obj.get("version").is_some() && p.contains_key("items"))
    })
}

pub(super) fn import_json(val: &Value) -> Result<ImportedDiagram> {
    let obj = val
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("Lucidchart root must be a JSON object"))?;
    let mut unsupported = UnsupportedTracker::default();
    let mut builders = Vec::new();

    if let Some(pages) = obj.get("pages").and_then(Value::as_array) {
        for (idx, p) in pages.iter().take(64).enumerate() {
            builders.push(parse_page(p, idx, &mut unsupported)?);
        }
    } else {
        builders.push(parse_page(val, 0, &mut unsupported)?);
    }

    let session = build_session(builders)?;
    Ok(ImportedDiagram {
        source: ImportSource::Lucidchart,
        session,
        unsupported: unsupported.finish(),
    })
}

fn parse_page(p: &Value, idx: usize, unsupported: &mut UnsupportedTracker) -> Result<PageBuilder> {
    let title = p
        .get("title")
        .or_else(|| p.get("name"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("Page {}", idx + 1));
    let mut page = PageBuilder::new(&title);

    if let Some(bg) = p
        .get("backgroundColor")
        .or_else(|| p.get("settings").and_then(|s| s.get("fillColor")))
        .and_then(Value::as_str)
        .and_then(parse_color)
    {
        page.background = Some(format!("#{:02x}{:02x}{:02x}", bg[0], bg[1], bg[2]));
    }

    let shapes_val = p
        .get("shapes")
        .or_else(|| p.get("blocks"))
        .or_else(|| p.get("items"))
        .and_then(Value::as_array);
    if let Some(shapes) = shapes_val {
        ensure!(
            shapes.len() <= MAX_ITEMS_PER_PAGE * 2,
            "Lucidchart shape count exceeds safety limit"
        );
        for item in shapes {
            // If `items` mixes shapes and lines, route lines to `parse_line`.
            if item.get("endpoint1").is_some()
                || item.get("lineType").is_some()
                || item
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| matches!(t, "line" | "connector"))
            {
                if let Some(edge) = parse_line(item) {
                    page.add_edge(edge);
                }
                continue;
            }
            parse_shape(item, &mut page, unsupported);
        }
    }

    if let Some(lines) = p
        .get("lines")
        .or_else(|| p.get("connectors"))
        .and_then(Value::as_array)
    {
        ensure!(
            lines.len() <= MAX_ITEMS_PER_PAGE * 2,
            "Lucidchart line count exceeds safety limit"
        );
        for ln in lines {
            if let Some(edge) = parse_line(ln) {
                page.add_edge(edge);
            }
        }
    }

    Ok(page)
}

fn parse_shape(item: &Value, page: &mut PageBuilder, unsupported: &mut UnsupportedTracker) {
    let raw_type = item
        .get("type")
        .or_else(|| item.get("class"))
        .and_then(Value::as_str)
        .unwrap_or("rectangle");

    if let Some((en, ar)) = unsupported_lucid_widget(raw_type) {
        unsupported.record(en, ar);
        return;
    }

    let ext_id = item.get("id").and_then(|v| {
        v.as_str()
            .map(str::to_string)
            .or_else(|| v.as_i64().map(|n| n.to_string()))
    });
    let parent_ext_id = item
        .get("parentId")
        .or_else(|| item.get("containerId"))
        .or_else(|| item.get("groupId"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let bbox = item
        .get("boundingBox")
        .or_else(|| item.get("geometry"))
        .unwrap_or(item);
    let x = finite_f32(bbox.get("x").and_then(Value::as_f64), 0.0);
    let y = finite_f32(bbox.get("y").and_then(Value::as_f64), 0.0);
    let w = finite_f32(
        bbox.get("w")
            .or_else(|| bbox.get("width"))
            .and_then(Value::as_f64),
        140.0,
    );
    let h = finite_f32(
        bbox.get("h")
            .or_else(|| bbox.get("height"))
            .and_then(Value::as_f64),
        70.0,
    );
    let rotation = finite_f32(
        bbox.get("rotation")
            .or_else(|| item.get("rotation"))
            .and_then(Value::as_f64),
        0.0,
    );

    let label = extract_lucid_text(item);
    let style = item.get("style").unwrap_or(&Value::Null);
    let rounding = style
        .get("rounding")
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .filter(|v| v.is_finite() && *v > 0.0);

    let (mut kind, custom_style, is_frame) = map_lucid_shape(raw_type);
    if kind == NodeKind::Rectangle && rounding.is_some() && custom_style.is_empty() {
        kind = NodeKind::RoundedRect;
    }

    let fill = parse_lucid_fill(style.get("fill"), kind, is_frame, &custom_style);
    let stroke_obj = style.get("stroke");
    let stroke = stroke_obj
        .and_then(|s| s.get("color").and_then(Value::as_str))
        .or_else(|| style.get("strokeColor").and_then(Value::as_str))
        .and_then(parse_color)
        .unwrap_or(if is_frame {
            [115, 149, 186, 255]
        } else {
            [30, 41, 59, 255]
        });
    let stroke_width = finite_f32(
        stroke_obj
            .and_then(|s| s.get("width").and_then(Value::as_f64))
            .or_else(|| style.get("strokeWidth").and_then(Value::as_f64)),
        if kind == NodeKind::TextBox { 0.0 } else { 1.5 },
    );
    let dash = DashKind::from_name(
        stroke_obj
            .and_then(|s| s.get("style").and_then(Value::as_str))
            .or_else(|| style.get("strokeStyle").and_then(Value::as_str)),
    );
    let font_size = finite_f32(
        item.get("fontSize")
            .or_else(|| style.get("fontSize"))
            .and_then(Value::as_f64),
        14.0,
    );
    let text_color = style
        .get("textColor")
        .or_else(|| style.get("fontColor"))
        .and_then(Value::as_str)
        .and_then(parse_color)
        .unwrap_or(INK);

    page.add_shape(RawShape {
        ext_id,
        parent_ext_id,
        kind,
        custom_style,
        x,
        y,
        w,
        h,
        rotation_deg: rotation,
        label,
        fill,
        stroke,
        stroke_width,
        dash,
        font_size,
        text_color,
        is_frame,
        radius: rounding.or_else(|| (kind == NodeKind::RoundedRect).then_some(8.0)),
        ..Default::default()
    });
}

fn parse_line(ln: &Value) -> Option<RawEdge> {
    let ep1 = ln.get("endpoint1").or_else(|| ln.get("source"));
    let ep2 = ln.get("endpoint2").or_else(|| ln.get("target"));
    let (from_ext, from_pt, start_arrow) = parse_endpoint(ep1, false);
    let (to_ext, to_pt, end_arrow) = parse_endpoint(ep2, true);
    if from_ext.is_none() && from_pt.is_none() && to_ext.is_none() && to_pt.is_none() {
        return None;
    }

    let line_type = ln
        .get("lineType")
        .or_else(|| ln.get("shape"))
        .and_then(Value::as_str)
        .unwrap_or("elbow");
    let style = match line_type.to_ascii_lowercase().as_str() {
        "curved" | "bezier" => EdgeStyle::Curved,
        "straight" | "linear" => EdgeStyle::Straight,
        _ => EdgeStyle::Orthogonal,
    };

    let stroke_obj = ln
        .get("stroke")
        .or_else(|| ln.get("style").and_then(|s| s.get("stroke")));
    let stroke = stroke_obj
        .and_then(|s| s.get("color").and_then(Value::as_str))
        .or_else(|| ln.get("strokeColor").and_then(Value::as_str))
        .and_then(parse_color)
        .unwrap_or([30, 41, 59, 255]);
    let stroke_width = finite_f32(
        stroke_obj
            .and_then(|s| s.get("width").and_then(Value::as_f64))
            .or_else(|| ln.get("strokeWidth").and_then(Value::as_f64)),
        1.5,
    );
    let dash = DashKind::from_name(
        stroke_obj
            .and_then(|s| s.get("style").and_then(Value::as_str))
            .or_else(|| ln.get("strokeStyle").and_then(Value::as_str)),
    );

    let mut waypoints = Vec::new();
    if let Some(wps) = ln
        .get("waypoints")
        .or_else(|| ln.get("vertices"))
        .or_else(|| ln.get("jointPoints"))
        .and_then(Value::as_array)
    {
        for wp in wps.iter().take(256) {
            if let Some(obj) = wp.as_object() {
                let wx = finite_f32(obj.get("x").and_then(Value::as_f64), f32::NAN);
                let wy = finite_f32(obj.get("y").and_then(Value::as_f64), f32::NAN);
                if wx.is_finite() && wy.is_finite() {
                    waypoints.push((wx, wy));
                }
            } else if let Some(arr) = wp.as_array()
                && arr.len() >= 2
            {
                let wx = finite_f32(arr[0].as_f64(), f32::NAN);
                let wy = finite_f32(arr[1].as_f64(), f32::NAN);
                if wx.is_finite() && wy.is_finite() {
                    waypoints.push((wx, wy));
                }
            }
        }
    }

    let (label, label_along) = extract_line_label(ln.get("text").or_else(|| ln.get("labels")));

    Some(RawEdge {
        from_ext,
        to_ext,
        from_pt,
        to_pt,
        waypoints,
        label,
        label_along,
        stroke,
        stroke_width,
        dash,
        start_arrow,
        end_arrow,
        style,
        ..Default::default()
    })
}

type ExtAnchor = (String, Option<(f32, f32)>);
type ParsedEndpoint = (Option<ExtAnchor>, Option<(f32, f32)>, Option<Arrow>);

fn parse_endpoint(ep: Option<&Value>, default_arrow: bool) -> ParsedEndpoint {
    let Some(obj) = ep.and_then(Value::as_object) else {
        return (None, None, default_arrow.then_some(Arrow::Classic));
    };
    let arrow = map_lucid_arrow(obj.get("style").and_then(Value::as_str), default_arrow);
    if let Some(sid) = obj
        .get("shapeId")
        .or_else(|| obj.get("id"))
        .or_else(|| obj.get("node"))
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        })
        && !sid.is_empty()
    {
        let ratio = obj
            .get("position")
            .and_then(Value::as_object)
            .and_then(|pos| {
                let rx = pos.get("x")?.as_f64()? as f32;
                let ry = pos.get("y")?.as_f64()? as f32;
                (rx.is_finite() && ry.is_finite())
                    .then_some((rx.clamp(0.0, 1.0), ry.clamp(0.0, 1.0)))
            });
        return (Some((sid, ratio)), None, arrow);
    }
    let pos_source = obj.get("position").unwrap_or(ep.unwrap_or(&Value::Null));
    let px = pos_source
        .get("x")
        .and_then(Value::as_f64)
        .map(|v| v as f32);
    let py = pos_source
        .get("y")
        .and_then(Value::as_f64)
        .map(|v| v as f32);
    if let (Some(x), Some(y)) = (px, py)
        && x.is_finite()
        && y.is_finite()
    {
        return (None, Some((x, y)), arrow);
    }
    (None, None, arrow)
}

fn extract_lucid_text(item: &Value) -> String {
    if let Some(s) = item.get("text").and_then(Value::as_str) {
        let cleaned = clean_html_text(s);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    if let Some(areas) = item.get("textAreas").and_then(Value::as_array) {
        let mut parts = Vec::new();
        for area in areas.iter().take(16) {
            if let Some(s) = area
                .get("text")
                .or_else(|| area.get("value"))
                .and_then(Value::as_str)
            {
                let c = clean_html_text(s);
                if !c.is_empty() {
                    parts.push(c);
                }
            }
        }
        if !parts.is_empty() {
            return parts.join("\n");
        }
    }
    if let Some(title) = item.get("title").and_then(Value::as_str) {
        return clean_html_text(title);
    }
    String::new()
}

fn extract_line_label(val: Option<&Value>) -> (String, Option<f32>) {
    let Some(v) = val else {
        return (String::new(), None);
    };
    if let Some(s) = v.as_str() {
        return (clean_html_text(s), None);
    }
    if let Some(arr) = v.as_array() {
        let mut labels = Vec::new();
        let mut first_pos = None;
        for entry in arr.iter().take(16) {
            if let Some(s) = entry.as_str() {
                let c = clean_html_text(s);
                if !c.is_empty() {
                    labels.push(c);
                }
            } else if let Some(obj) = entry.as_object()
                && let Some(s) = obj
                    .get("text")
                    .or_else(|| obj.get("value"))
                    .and_then(Value::as_str)
            {
                let c = clean_html_text(s);
                if !c.is_empty() {
                    if labels.is_empty()
                        && let Some(pos) = obj.get("position").and_then(Value::as_f64)
                    {
                        first_pos = Some((pos as f32 * 2.0 - 1.0).clamp(-1.0, 1.0));
                    }
                    labels.push(c);
                }
            }
        }
        let along = if labels.len() == 1 { first_pos } else { None };
        return (labels.join("\n"), along);
    }
    (String::new(), None)
}

fn parse_lucid_fill(
    val: Option<&Value>,
    kind: NodeKind,
    is_frame: bool,
    custom_style: &str,
) -> Option<Color> {
    if let Some(v) = val {
        if let Some(s) = v.as_str() {
            return parse_color(s);
        }
        if let Some(obj) = v.as_object() {
            if obj
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|t| t.eq_ignore_ascii_case("none"))
            {
                return None;
            }
            if let Some(c) = obj.get("color").and_then(Value::as_str) {
                return parse_color(c);
            }
        }
    }
    if kind == NodeKind::TextBox {
        None
    } else if is_frame {
        Some([113, 158, 200, 20])
    } else if custom_style.contains("shape=note") {
        Some([254, 240, 138, 255])
    } else {
        Some([255, 255, 255, 255])
    }
}

fn unsupported_lucid_widget(raw: &str) -> Option<(&'static str, &'static str)> {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "jiracard" | "jira" => Some(("Lucidchart Jira card", "بطاقة Jira في Lucidchart")),
        "salesforcerecord" | "salesforce" => {
            Some(("Salesforce record widget", "عنصر سجل Salesforce"))
        }
        "datatable" | "smarttable" | "orgchartsmarttable" | "dynamicmatrix" => Some((
            "Lucidchart smart data table",
            "جدول بيانات ذكي في Lucidchart",
        )),
        "video" | "embed" | "iframe" => Some(("embedded media widget", "عنصر وسائط مضمّن")),
        "hotspot" => Some(("interactive hotspot", "نقطة تفاعلية")),
        "image" => Some(("external image widget", "عنصر صورة خارجية")),
        _ => None,
    }
}

fn map_lucid_shape(raw: &str) -> (NodeKind, String, bool) {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("container") || lower.contains("swimlane") || lower.contains("frame") {
        (NodeKind::RoundedRect, String::new(), true)
    } else if lower.contains("decision") || lower.contains("diamond") || lower.contains("rhombus") {
        (NodeKind::Diamond, String::new(), false)
    } else if lower.contains("terminator")
        || lower.contains("ellipse")
        || lower.contains("circle")
        || lower.contains("oval")
    {
        (NodeKind::Ellipse, String::new(), false)
    } else if lower.contains("database") || lower.contains("cylinder") {
        (NodeKind::Cylinder, String::new(), false)
    } else if lower.contains("parallelogram") || lower == "data" || lower == "datablock" {
        (NodeKind::Parallelogram, String::new(), false)
    } else if lower.contains("text") {
        (NodeKind::TextBox, String::new(), false)
    } else if lower.contains("note") || lower.contains("sticky") {
        (
            NodeKind::Rectangle,
            "shape=note;size=14;whiteSpace=wrap;html=0;".to_string(),
            false,
        )
    } else if lower.contains("document") {
        (
            NodeKind::Rectangle,
            "shape=document;whiteSpace=wrap;html=0;".to_string(),
            false,
        )
    } else if lower.contains("hexagon") || lower.contains("preparation") {
        (
            NodeKind::Rectangle,
            "shape=hexagon;perimeter=hexagonPerimeter2;whiteSpace=wrap;html=0;".to_string(),
            false,
        )
    } else if lower.contains("cloud") {
        (
            NodeKind::Ellipse,
            "ellipse;shape=cloud;whiteSpace=wrap;html=0;".to_string(),
            false,
        )
    } else if lower.contains("triangle") {
        (
            NodeKind::Rectangle,
            "triangle;whiteSpace=wrap;html=0;".to_string(),
            false,
        )
    } else if lower.contains("round") || lower.contains("card") {
        (NodeKind::RoundedRect, String::new(), false)
    } else {
        (NodeKind::Rectangle, String::new(), false)
    }
}

fn map_lucid_arrow(raw: Option<&str>, default_arrow: bool) -> Option<Arrow> {
    let Some(s) = raw else {
        return default_arrow.then_some(Arrow::Classic);
    };
    match s.trim().to_ascii_lowercase().as_str() {
        "" | "none" => None,
        "openarrow" | "open" | "linedarrow" => Some(Arrow::Open),
        "hollowtriangle" | "filledtriangle" | "block" => Some(Arrow::Block),
        "diamond" | "hollowdiamond" | "filleddiamond" => Some(Arrow::Diamond),
        "circle" | "oval" | "hollowcircle" | "filledcircle" => Some(Arrow::Oval),
        "one" | "oneandonlyone" => Some(Arrow::ErOne),
        "many" | "zeroormany" | "oneormany" => Some(Arrow::ErMany),
        _ => Some(Arrow::Classic),
    }
}
