// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust offline GraphML (`.graphml`) importer supporting both yEd
//! (`<y:ShapeNode>`, `<y:GroupNode>`, `<y:PolyLineEdge>`, etc.) and standard
//! `<node>` / `<edge>` GraphML with automatic hierarchical layout fallback.

use super::{
    DashKind, EdgeStyle, ImportSource, ImportedDiagram, PageBuilder, RawEdge, RawShape,
    UnsupportedTracker, build_session, parse_color,
};
use crate::{Arrow, INK, edit::NodeKind};
use anyhow::{Result, ensure};
use roxmltree::Node;
use std::collections::HashMap;

#[derive(Clone, Default)]
struct KeyDef {
    attr_name: String,
    yfiles_type: String,
    default_val: Option<String>,
}

pub(super) fn import(root: Node<'_, '_>) -> Result<ImportedDiagram> {
    ensure!(
        root.tag_name().name() == "graphml",
        "expected <graphml> root element"
    );

    let mut keys: HashMap<String, KeyDef> = HashMap::new();
    for child in root.children().filter(|n| n.is_element()) {
        if child.tag_name().name() == "key"
            && let Some(id) = child.attribute("id")
        {
            let attr_name = child
                .attribute("attr.name")
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let yfiles_type = child
                .attribute("yfiles.type")
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let default_val = child
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "default")
                .and_then(|d| d.text())
                .map(|t| t.trim().to_string())
                .filter(|s| !s.is_empty());
            keys.insert(
                id.to_string(),
                KeyDef {
                    attr_name,
                    yfiles_type,
                    default_val,
                },
            );
        }
    }

    let mut pages = Vec::new();
    let mut unsupported = UnsupportedTracker::default();
    let graphs: Vec<Node<'_, '_>> = root
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "graph")
        .collect();

    if graphs.is_empty() {
        pages.push(PageBuilder::new("Graph 1"));
    } else {
        for (idx, g) in graphs.into_iter().take(64).enumerate() {
            let title = g
                .attribute("id")
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Graph {}", idx + 1));
            let mut page = PageBuilder::new(&title);
            let mut positioned_count = 0usize;
            let mut node_geom: HashMap<String, (f32, f32, f32, f32)> = HashMap::new();
            collect_graph(
                g,
                None,
                0,
                &keys,
                &mut page,
                &mut positioned_count,
                &mut node_geom,
                &mut unsupported,
            );
            if !page.shapes.is_empty() && positioned_count * 2 < page.shapes.len() {
                page.needs_auto_layout = true;
            }
            pages.push(page);
        }
    }

    let session = build_session(pages)?;
    Ok(ImportedDiagram {
        source: ImportSource::GraphMl,
        session,
        unsupported: unsupported.finish(),
    })
}

#[allow(clippy::too_many_arguments)]
fn collect_graph(
    graph: Node<'_, '_>,
    parent_id: Option<&str>,
    depth: usize,
    keys: &HashMap<String, KeyDef>,
    page: &mut PageBuilder,
    positioned_count: &mut usize,
    node_geom: &mut HashMap<String, (f32, f32, f32, f32)>,
    unsupported: &mut UnsupportedTracker,
) {
    if depth > 16 {
        return;
    }
    let directed_default = graph
        .attribute("edgedefault")
        .map(|s| !s.eq_ignore_ascii_case("undirected"))
        .unwrap_or(true);

    for child in graph.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "node" => {
                if !page.can_add_item() {
                    continue;
                }
                let nid = child.attribute("id").unwrap_or("").trim().to_string();
                let nested_graph = child
                    .children()
                    .find(|c| c.is_element() && c.tag_name().name() == "graph");
                let (mut shape, has_pos) =
                    parse_node(child, &nid, keys, nested_graph.is_some(), unsupported);
                shape.parent_ext_id = parent_id.map(str::to_string);
                if has_pos {
                    *positioned_count += 1;
                    if !nid.is_empty() {
                        node_geom.insert(nid.clone(), (shape.x, shape.y, shape.w, shape.h));
                    }
                }
                page.add_shape(shape);
                if let Some(sub) = nested_graph {
                    collect_graph(
                        sub,
                        (!nid.is_empty()).then_some(nid.as_str()),
                        depth + 1,
                        keys,
                        page,
                        positioned_count,
                        node_geom,
                        unsupported,
                    );
                }
            }
            "edge" => {
                if !page.can_add_item() {
                    continue;
                }
                if let Some(edge) = parse_edge(child, directed_default, keys, node_geom) {
                    page.add_edge(edge);
                }
            }
            "hyperedge" => {
                unsupported.record("GraphML hyperedge", "حافة متعددة GraphML");
            }
            _ => {}
        }
    }
}

fn parse_node(
    node: Node<'_, '_>,
    nid: &str,
    keys: &HashMap<String, KeyDef>,
    has_subgraph: bool,
    unsupported: &mut UnsupportedTracker,
) -> (RawShape, bool) {
    let mut shape = RawShape {
        ext_id: (!nid.is_empty()).then(|| nid.to_string()),
        is_frame: has_subgraph,
        fill: Some([255, 255, 255, 255]),
        stroke: [30, 41, 59, 255],
        ..Default::default()
    };
    let mut has_x = false;
    let mut has_y = false;
    let mut explicit_label: Option<String> = None;
    let mut r_ch: Option<u8> = None;
    let mut g_ch: Option<u8> = None;
    let mut b_ch: Option<u8> = None;

    for data in node
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "data")
    {
        let kdef = data.attribute("key").and_then(|k| keys.get(k));
        if let Some(y_node) = find_yed_node_realizer(data) {
            apply_yed_node(
                y_node,
                &mut shape,
                &mut explicit_label,
                &mut has_x,
                &mut has_y,
                unsupported,
            );
            continue;
        }
        let val = data
            .text()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| kdef.and_then(|d| d.default_val.as_deref()));
        let Some(val) = val else {
            continue;
        };
        let attr = kdef.map(|d| d.attr_name.as_str()).unwrap_or("");
        match attr {
            "label" | "name" | "title" | "text" | "caption" | "value" | "v_label"
            | "node label" => {
                explicit_label = Some(val.to_string());
            }
            "description" if explicit_label.is_none() => {
                explicit_label = Some(val.to_string());
            }
            "x" => {
                if let Ok(v) = val.parse::<f32>()
                    && v.is_finite()
                {
                    shape.x = v;
                    has_x = true;
                }
            }
            "y" => {
                if let Ok(v) = val.parse::<f32>()
                    && v.is_finite()
                {
                    shape.y = v;
                    has_y = true;
                }
            }
            "width" | "w" | "size" => {
                if let Ok(v) = val.parse::<f32>()
                    && v.is_finite()
                    && v > 0.0
                {
                    shape.w = v.max(24.0);
                    if attr == "size" {
                        shape.h = v.max(24.0);
                    }
                }
            }
            "height" | "h" => {
                if let Ok(v) = val.parse::<f32>()
                    && v.is_finite()
                    && v > 0.0
                {
                    shape.h = v.max(24.0);
                }
            }
            "color" | "fill" | "fillcolor" => {
                if let Some(c) = parse_color(val) {
                    shape.fill = Some(c);
                }
            }
            "stroke" | "bordercolor" | "linecolor" => {
                if let Some(c) = parse_color(val) {
                    shape.stroke = c;
                }
            }
            "r" => r_ch = parse_channel(val),
            "g" => g_ch = parse_channel(val),
            "b" => b_ch = parse_channel(val),
            "shape" | "type" => {
                let (k, st) = map_shape_name(val);
                shape.kind = k;
                shape.custom_style = st;
            }
            _ => {}
        }
    }

    if let (Some(r), Some(g), Some(b)) = (r_ch, g_ch, b_ch) {
        shape.fill = Some([r, g, b, 255]);
    }

    shape.label = explicit_label.unwrap_or_else(|| nid.to_string());
    if !has_x && !has_y {
        // Estimate comfortable box width from label character count for unpositioned GraphML.
        let chars = shape.label.chars().count();
        shape.w = (chars as f32 * 9.5 + 44.0).clamp(120.0, 280.0);
        shape.h = 56.0;
        shape.kind = NodeKind::RoundedRect;
        shape.radius = Some(8.0);
    }
    (shape, has_x || has_y)
}

fn find_yed_node_realizer<'a, 'input>(data: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    for child in data.children().filter(|c| c.is_element()) {
        let name = child.tag_name().name();
        if name == "ProxyAutoBoundsNode"
            && let Some(realizers) = child
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "Realizers")
        {
            let active: usize = realizers
                .attribute("active")
                .and_then(|a| a.parse().ok())
                .unwrap_or(0);
            let mut elems = realizers.children().filter(|c| c.is_element());
            return elems
                .nth(active)
                .or_else(|| realizers.first_element_child());
        }
        if matches!(
            name,
            "ShapeNode"
                | "GenericNode"
                | "GroupNode"
                | "GenericGroupNode"
                | "TableNode"
                | "SVGNode"
                | "ImageNode"
                | "BevelNode"
        ) {
            return Some(child);
        }
    }
    None
}

fn apply_yed_node(
    y_node: Node<'_, '_>,
    shape: &mut RawShape,
    explicit_label: &mut Option<String>,
    has_x: &mut bool,
    has_y: &mut bool,
    unsupported: &mut UnsupportedTracker,
) {
    let tag = y_node.tag_name().name();
    if matches!(tag, "GroupNode" | "GenericGroupNode" | "TableNode") {
        shape.is_frame = true;
        shape.kind = NodeKind::RoundedRect;
        shape.radius = Some(8.0);
    } else if matches!(tag, "ImageNode" | "SVGNode") {
        unsupported.record("yEd embedded image/SVG resource", "مورد صورة أو SVG في yEd");
    }
    if let Some(cfg) = y_node.attribute("configuration") {
        let (k, st) = map_shape_name(cfg);
        shape.kind = k;
        shape.custom_style = st;
    }

    let mut labels = Vec::new();
    for child in y_node.children().filter(|c| c.is_element()) {
        match child.tag_name().name() {
            "Geometry" => {
                if let Some(x) = child.attribute("x").and_then(|v| v.parse::<f32>().ok())
                    && x.is_finite()
                {
                    shape.x = x;
                    *has_x = true;
                }
                if let Some(y) = child.attribute("y").and_then(|v| v.parse::<f32>().ok())
                    && y.is_finite()
                {
                    shape.y = y;
                    *has_y = true;
                }
                if let Some(w) = child.attribute("width").and_then(|v| v.parse::<f32>().ok())
                    && w.is_finite()
                    && w > 0.0
                {
                    shape.w = w;
                }
                if let Some(h) = child
                    .attribute("height")
                    .and_then(|v| v.parse::<f32>().ok())
                    && h.is_finite()
                    && h > 0.0
                {
                    shape.h = h;
                }
            }
            "Fill" => {
                let transparent = child
                    .attribute("transparent")
                    .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                    || child
                        .attribute("hasColor")
                        .is_some_and(|v| v.eq_ignore_ascii_case("false"));
                if transparent {
                    shape.fill = None;
                } else if let Some(c) = child.attribute("color").and_then(parse_color) {
                    shape.fill = Some(c);
                }
            }
            "BorderStyle" => {
                let has_color = !child
                    .attribute("hasColor")
                    .is_some_and(|v| v.eq_ignore_ascii_case("false"));
                if !has_color {
                    shape.stroke_width = 0.0;
                } else {
                    if let Some(c) = child.attribute("color").and_then(parse_color) {
                        shape.stroke = c;
                    }
                    if let Some(w) = child.attribute("width").and_then(|v| v.parse::<f32>().ok())
                        && w.is_finite()
                    {
                        shape.stroke_width = w.clamp(0.0, 32.0);
                    }
                    shape.dash = DashKind::from_name(child.attribute("type"));
                }
            }
            "NodeLabel" => {
                if let Some(txt) = child.text().map(str::trim).filter(|s| !s.is_empty()) {
                    labels.push(txt.to_string());
                    if let Some(fs) = child
                        .attribute("fontSize")
                        .and_then(|v| v.parse::<f32>().ok())
                        && fs.is_finite()
                    {
                        shape.font_size = fs.clamp(6.0, 96.0);
                    }
                    if let Some(tc) = child.attribute("textColor").and_then(parse_color) {
                        shape.text_color = tc;
                    }
                    if child
                        .attribute("fontStyle")
                        .is_some_and(|s| s.to_ascii_lowercase().contains("bold"))
                    {
                        shape.bold = true;
                    }
                }
            }
            "Shape" => {
                if let Some(st_type) = child.attribute("type") {
                    let (k, st) = map_shape_name(st_type);
                    shape.kind = k;
                    shape.custom_style = st;
                    if k == NodeKind::RoundedRect {
                        shape.radius = Some(8.0);
                    }
                }
            }
            _ => {}
        }
    }
    if !labels.is_empty() {
        *explicit_label = Some(labels.join("\n"));
    } else if y_node
        .children()
        .any(|c| c.tag_name().name() == "NodeLabel")
    {
        *explicit_label = Some(String::new());
    }
    let _ = INK;
}

fn parse_edge(
    edge_node: Node<'_, '_>,
    directed_default: bool,
    keys: &HashMap<String, KeyDef>,
    node_geom: &HashMap<String, (f32, f32, f32, f32)>,
) -> Option<RawEdge> {
    let src = edge_node.attribute("source")?.trim();
    let dst = edge_node.attribute("target")?.trim();
    if src.is_empty() || dst.is_empty() {
        return None;
    }
    let directed = edge_node
        .attribute("directed")
        .map(|s| s.eq_ignore_ascii_case("true"))
        .unwrap_or(directed_default);

    let mut edge = RawEdge {
        from_ext: Some((src.to_string(), None)),
        to_ext: Some((dst.to_string(), None)),
        end_arrow: directed.then_some(Arrow::Classic),
        ..Default::default()
    };

    for data in edge_node
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "data")
    {
        if let Some(y_edge) = data.children().find(|c| {
            c.is_element()
                && matches!(
                    c.tag_name().name(),
                    "PolyLineEdge"
                        | "ArcEdge"
                        | "BezierEdge"
                        | "QuadCurveEdge"
                        | "SplineEdge"
                        | "GenericEdge"
                )
        }) {
            apply_yed_edge(y_edge, src, dst, node_geom, &mut edge);
            continue;
        }
        let kdef = data.attribute("key").and_then(|k| keys.get(k));
        let val = data
            .text()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| kdef.and_then(|d| d.default_val.as_deref()));
        let Some(val) = val else {
            continue;
        };
        let attr = kdef.map(|d| d.attr_name.as_str()).unwrap_or("");
        if matches!(
            attr,
            "label"
                | "name"
                | "relation"
                | "text"
                | "caption"
                | "e_label"
                | "edge label"
                | "weight"
        ) && (edge.label.is_empty() || attr != "weight")
        {
            edge.label = val.to_string();
        } else if matches!(attr, "color" | "stroke")
            && let Some(c) = parse_color(val)
        {
            edge.stroke = c;
        }
    }

    Some(edge)
}

fn apply_yed_edge(
    y_edge: Node<'_, '_>,
    src: &str,
    dst: &str,
    node_geom: &HashMap<String, (f32, f32, f32, f32)>,
    edge: &mut RawEdge,
) {
    let tag = y_edge.tag_name().name();
    if matches!(
        tag,
        "ArcEdge" | "BezierEdge" | "QuadCurveEdge" | "SplineEdge"
    ) {
        edge.style = EdgeStyle::Curved;
    }
    let mut labels = Vec::new();
    for child in y_edge.children().filter(|c| c.is_element()) {
        match child.tag_name().name() {
            "Path" => {
                if let (Some(sx), Some(sy)) = (
                    child.attribute("sx").and_then(|v| v.parse::<f32>().ok()),
                    child.attribute("sy").and_then(|v| v.parse::<f32>().ok()),
                ) && (sx.abs() > 0.5 || sy.abs() > 0.5)
                    && let Some(&(_, _, w, h)) = node_geom.get(src)
                    && w > 1.0
                    && h > 1.0
                {
                    edge.from_ext = Some((
                        src.to_string(),
                        Some((
                            (0.5 + sx / w).clamp(0.0, 1.0),
                            (0.5 + sy / h).clamp(0.0, 1.0),
                        )),
                    ));
                }
                if let (Some(tx), Some(ty)) = (
                    child.attribute("tx").and_then(|v| v.parse::<f32>().ok()),
                    child.attribute("ty").and_then(|v| v.parse::<f32>().ok()),
                ) && (tx.abs() > 0.5 || ty.abs() > 0.5)
                    && let Some(&(_, _, w, h)) = node_geom.get(dst)
                    && w > 1.0
                    && h > 1.0
                {
                    edge.to_ext = Some((
                        dst.to_string(),
                        Some((
                            (0.5 + tx / w).clamp(0.0, 1.0),
                            (0.5 + ty / h).clamp(0.0, 1.0),
                        )),
                    ));
                }
                for pt in child
                    .children()
                    .filter(|c| c.is_element() && c.tag_name().name() == "Point")
                {
                    if let (Some(px), Some(py)) = (
                        pt.attribute("x").and_then(|v| v.parse::<f32>().ok()),
                        pt.attribute("y").and_then(|v| v.parse::<f32>().ok()),
                    ) && px.is_finite()
                        && py.is_finite()
                    {
                        edge.waypoints.push((px, py));
                    }
                }
            }
            "LineStyle" => {
                if let Some(c) = child.attribute("color").and_then(parse_color) {
                    edge.stroke = c;
                }
                if let Some(w) = child.attribute("width").and_then(|v| v.parse::<f32>().ok())
                    && w.is_finite()
                {
                    edge.stroke_width = w.clamp(0.5, 32.0);
                }
                edge.dash = DashKind::from_name(child.attribute("type"));
            }
            "Arrows" => {
                edge.start_arrow = map_yed_arrow(child.attribute("source"));
                edge.end_arrow = map_yed_arrow(child.attribute("target"));
            }
            "EdgeLabel" => {
                if let Some(txt) = child.text().map(str::trim).filter(|s| !s.is_empty()) {
                    labels.push(txt.to_string());
                    if let Some(fs) = child
                        .attribute("fontSize")
                        .and_then(|v| v.parse::<f32>().ok())
                        && fs.is_finite()
                    {
                        edge.font_size = Some(fs.clamp(6.0, 96.0));
                    }
                    if let Some(tc) = child.attribute("textColor").and_then(parse_color) {
                        edge.label_color = Some(tc);
                    }
                }
            }
            "BendStyle" => {
                if child
                    .attribute("smoothed")
                    .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                {
                    edge.style = EdgeStyle::Curved;
                }
            }
            _ => {}
        }
    }
    if !labels.is_empty() {
        edge.label = labels.join("\n");
    }
}

fn parse_channel(raw: &str) -> Option<u8> {
    if let Ok(i) = raw.parse::<u16>() {
        return Some(i.min(255) as u8);
    }
    let f = raw.parse::<f32>().ok()?;
    if !f.is_finite() {
        return None;
    }
    if f <= 1.0 {
        Some((f.clamp(0.0, 1.0) * 255.0).round() as u8)
    } else {
        Some(f.clamp(0.0, 255.0).round() as u8)
    }
}

fn map_shape_name(raw: &str) -> (NodeKind, String) {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("round") || lower.contains("terminator") {
        (NodeKind::RoundedRect, String::new())
    } else if lower.contains("ellipse") || lower.contains("circle") || lower.contains("oval") {
        (NodeKind::Ellipse, String::new())
    } else if lower.contains("diamond") || lower.contains("rhombus") || lower.contains("decision") {
        (NodeKind::Diamond, String::new())
    } else if lower.contains("cylinder")
        || lower.contains("database")
        || lower.contains("data_store")
    {
        (NodeKind::Cylinder, String::new())
    } else if lower.contains("parallelogram") || lower.contains("data") {
        (NodeKind::Parallelogram, String::new())
    } else if lower.contains("hexagon") {
        (
            NodeKind::Rectangle,
            "shape=hexagon;perimeter=hexagonPerimeter2;whiteSpace=wrap;html=0;".to_string(),
        )
    } else if lower.contains("triangle") {
        (
            NodeKind::Rectangle,
            "triangle;whiteSpace=wrap;html=0;".to_string(),
        )
    } else if lower.contains("cloud") {
        (
            NodeKind::Ellipse,
            "ellipse;shape=cloud;whiteSpace=wrap;html=0;".to_string(),
        )
    } else if lower.contains("document") {
        (
            NodeKind::Rectangle,
            "shape=document;whiteSpace=wrap;html=0;".to_string(),
        )
    } else if lower.contains("note") {
        (
            NodeKind::Rectangle,
            "shape=note;whiteSpace=wrap;html=0;".to_string(),
        )
    } else {
        (NodeKind::Rectangle, String::new())
    }
}

fn map_yed_arrow(raw: Option<&str>) -> Option<Arrow> {
    match raw.unwrap_or("none").trim() {
        "" | "none" => None,
        "plain" | "short" => Some(Arrow::Open),
        "white_delta" | "transparent_circle" => Some(Arrow::Block),
        "diamond" | "white_diamond" => Some(Arrow::Diamond),
        "circle" => Some(Arrow::Oval),
        "dash" | "t_shape" => Some(Arrow::BaseDash),
        "crows_foot_many" | "crows_foot_many_optional" => Some(Arrow::ErMany),
        "crows_foot_one" | "crows_foot_one_mandatory" => Some(Arrow::ErOne),
        _ => Some(Arrow::Classic),
    }
}
