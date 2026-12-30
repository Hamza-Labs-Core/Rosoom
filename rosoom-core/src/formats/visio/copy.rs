// SPDX-License-Identifier: MPL-2.0
//! Build a normal draw.io source so edits go through the same source overlay
//! as a reopened copy, including extension attributes on the layers.
use crate::{
    Box2, Page,
    edit::{DiagramSession, comments},
    write::escape_xml_attr,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{collections::HashMap, fmt::Write};

fn attr(out: &mut String, key: &str, value: &str) {
    out.push(' ');
    out.push_str(key);
    out.push_str("=\"");
    escape_xml_attr(value, out);
    out.push('"');
}

fn comments(out: &mut String, notes: Vec<(bool, Vec<&comments::Message>)>) -> Result<()> {
    if !notes.is_empty() {
        attr(out, comments::KEY, &serde_json::to_string(&notes)?);
    }
    Ok(())
}

impl DiagramSession {
    /// Take a copy, leaving the Visio source untouched. The renderer supplies
    /// transparent PNG ink for each shape and its rectangle in page units.
    pub fn from_visio<'a>(
        pages: impl Iterator<Item = &'a Page>,
        paint: impl FnMut(&Page, Box2) -> Result<(Box2, Vec<u8>)>,
    ) -> Result<Self> {
        Self::convert_visio(pages, false, paint)
    }
    pub fn convert_visio<'a>(
        pages: impl Iterator<Item = &'a Page>,
        live: bool,
        mut paint: impl FnMut(&Page, Box2) -> Result<(Box2, Vec<u8>)>,
    ) -> Result<Self> {
        let mut out = String::from("<mxfile>");
        let mut pictures = 0;
        for page in pages {
            let info = page.visio.as_ref().context("not a Visio page")?;
            out.push_str("<diagram");
            attr(&mut out, "name", &page.name);
            attr(
                &mut out,
                "id",
                page.diagram_id.as_deref().context("missing page id")?,
            );
            write!(
                out,
                "><mxGraphModel pageWidth=\"{}\" pageHeight=\"{}\"><root><object id=\"0\"",
                page.width, page.height
            )?;
            attr(&mut out, "visioScale", &info.scale.to_string());
            if live {
                let first = info
                    .layers
                    .iter()
                    .rposition(|l| l.index.is_none())
                    .unwrap_or(0);
                attr(&mut out, "visioFirstLayer", &first.to_string());
                let starts: Vec<_> = info
                    .layers
                    .iter()
                    .enumerate()
                    .filter_map(|(i, l)| l.index.is_none().then_some(i))
                    .collect();
                attr(
                    &mut out,
                    "visioLayerStarts",
                    &serde_json::to_string(&starts)?,
                );
                for (i, _l) in info.layers.iter().enumerate().filter(|(_, l)| !l.print) {
                    attr(&mut out, &format!("visioPrint{i}"), "0");
                }
            }
            if info.background {
                attr(&mut out, "visioBackground", "1");
            }
            if !info.backgrounds.is_empty() {
                attr(
                    &mut out,
                    "visioBackgrounds",
                    &serde_json::to_string(&info.backgrounds)?,
                );
            }
            let mut ids = HashMap::new();
            for (i, s) in info.shapes.iter().enumerate() {
                if let Some(id) = s.id {
                    ids.entry((s.source, id)).or_insert(i);
                }
            }
            let mut notes: HashMap<_, Vec<_>> = HashMap::new();
            for (source, (id, message)) in info.note_sources.iter().zip(&page.comments) {
                let target = id.and_then(|id| ids.get(&(*source, id)).copied());
                notes
                    .entry(target)
                    .or_default()
                    .push((false, vec![message]));
            }
            comments(&mut out, notes.remove(&None).unwrap_or_default())?;
            out.push_str("><mxCell/></object>");
            for (i, layer) in info.layers.iter().enumerate() {
                write!(
                    out,
                    "<mxCell parent=\"0\" id=\"{}\" visible=\"{}\" locked=\"{}\" visioPrint=\"{}\"",
                    i + 1,
                    u8::from(layer.visible),
                    u8::from(layer.locked),
                    u8::from(layer.print)
                )?;
                if let Some(ix) = layer.index {
                    attr(&mut out, "visioIndex", &ix.to_string());
                }
                attr(&mut out, "value", &layer.name);
                out.push_str("/>");
            }
            for (i, shape) in info.shapes.iter().enumerate() {
                let mut part = Page::new("", page.width, page.height);
                part.items = shape
                    .ink
                    .iter()
                    .map(|&at| page.items.get(at).cloned().context("missing Visio ink"))
                    .collect::<Result<_>>()?;
                part.items.extend_from_slice(&shape.hidden);
                let mut b = shape.bounds;
                let mut style = String::new();
                let mut label = String::new();
                let mut html = 0;
                let mut edge = None;
                let mut native = false;
                let mut parent = (shape.layer + 1).to_string();
                let mut offset = (0., 0.);
                if live {
                    if let Some(p) = shape.parent {
                        parent = format!("s{p}");
                        let r = info.shapes[p].bounds;
                        offset = (r.x, r.y);
                    }
                    part.items.retain(|item| {
                        if let Some(t) = words(item) {
                            if t.runs.is_empty() {
                                label.push_str(&t.text);
                            } else {
                                html = 1;
                                for run in &t.runs {
                                    let Some(text) = t.text.get(run.range.clone()) else {
                                        continue;
                                    };
                                    let mut value =
                                        html_escape::encode_text(text).replace('\n', "<br>");
                                    for (on, tag) in
                                        [(run.bold, "b"), (run.italic, "i"), (run.underline, "u")]
                                    {
                                        if on {
                                            value = format!("<{tag}>{value}</{tag}>");
                                        }
                                    }
                                    label.push_str(&format!(
                                        "<span style='font-size:{}px;color:{}'>{value}</span>",
                                        run.size.unwrap_or(t.size),
                                        rgb(run.color.unwrap_or(t.color))
                                    ));
                                }
                            }
                            let bits = u8::from(t.bold)
                                + 2 * u8::from(t.italic)
                                + 4 * u8::from(t.underline);
                            let dir = if crate::edit::label_rtl(t.rtl, &t.text) {
                                "rtl"
                            } else {
                                "ltr"
                            };
                            style.push_str(&format!(
                                "fontStyle={bits};fontSize={};fontColor={};textDirection={dir};",
                                t.size,
                                rgb(t.color)
                            ));
                            false
                        } else {
                            true
                        }
                    });
                    if shape.group {
                        style.push_str("shape=group;");
                    }
                    match part.items.as_slice() {
                        [crate::Item::Connector { points, stroke }] if points.len() >= 2 => {
                            edge = Some(points);
                            line(&mut style, stroke)?;
                            native = true;
                        }
                        [crate::Item::Shape(s)] if simple(s, b).is_some() => {
                            style.push_str(simple(s, b).unwrap());
                            if let Some(crate::Fill::Solid(c)) = &s.fill {
                                write!(
                                    style,
                                    "fillColor={};fillOpacity={};",
                                    rgb(*c),
                                    percent(c[3])
                                )?;
                            } else {
                                style.push_str("fillColor=none;");
                            }
                            if let Some(stroke) = &s.stroke {
                                line(&mut style, stroke)?;
                            } else {
                                style.push_str("strokeColor=none;");
                            }
                            native = true;
                        }
                        _ => {}
                    }
                }
                let png = if native || (live && part.items.is_empty()) {
                    vec![]
                } else {
                    let (bounds, bytes) = paint(&part, b)?;
                    b = bounds;
                    bytes
                };
                write!(out, "<object id=\"s{i}\"")?;
                for (key, value) in &shape.data.entries {
                    attr(&mut out, key, value);
                }
                if live && !shape.connections.is_empty() {
                    attr(
                        &mut out,
                        "visioConnections",
                        &serde_json::to_string(&shape.connections)?,
                    );
                }
                if edge.is_some()
                    && let Some(route) = &shape.route
                    && !route.spans.is_empty()
                {
                    attr(
                        &mut out,
                        "visioSplines",
                        &serde_json::to_string(&(route.points.len(), &route.spans))?,
                    );
                }
                comments(&mut out, notes.remove(&Some(i)).unwrap_or_default())?;
                if live {
                    attr(&mut out, "label", &label);
                    if !png.is_empty() {
                        attr(&mut out, "visioFallback", "1");
                    }
                }
                write!(out, "><mxCell parent=\"{parent}\"")?;
                if let Some(points) = edge {
                    out.push_str(" edge=\"1\"");
                    let points = shape.route.as_ref().map_or(points, |route| &route.points);
                    if shape
                        .route
                        .as_ref()
                        .is_some_and(|route| !route.spans.is_empty())
                    {
                        style.push_str("curved=1;");
                    } else {
                        // Keep square corners. Only alternating axis-aligned legs are
                        // orthogonal hints, other polylines are literal waypoints.
                        style.push_str(if shape.route.is_some() {
                            "rounded=1;"
                        } else {
                            "rounded=0;"
                        });
                        if points.len() > 2
                            && points.windows(3).all(|p| {
                                (p[0].0 == p[1].0 && p[1].1 == p[2].1)
                                    || (p[0].1 == p[1].1 && p[1].0 == p[2].0)
                            })
                        {
                            style.push_str("edgeStyle=orthogonalEdgeStyle;");
                        }
                    }
                    for (end, key, prefix) in [(false, "source", "exit"), (true, "target", "entry")]
                    {
                        if let Some(id) = shape.id
                            && let Some((node, row)) = info.glue.get(&(shape.source, id, end))
                            && let Some(index) = ids.get(&(shape.source, *node))
                            && *index != i
                        {
                            attr(&mut out, key, &format!("s{index}"));
                            if let Some(ix) = row
                                && let Some((x, y)) = info.shapes[*index].connections.get(ix)
                            {
                                let row = if end { "visioEntryRow" } else { "visioExitRow" };
                                write!(
                                    style,
                                    "{prefix}X={x};{prefix}Y={y};{prefix}Perimeter=0;{row}={ix};"
                                )?;
                            }
                        }
                    }
                    attr(&mut out, "style", &format!("html={html};{style}"));
                    out.push_str("><mxGeometry relative=\"1\" as=\"geometry\">");
                    for (key, (x, y)) in [
                        ("sourcePoint", points[0]),
                        ("targetPoint", points[points.len() - 1]),
                    ] {
                        write!(
                            out,
                            "<mxPoint as=\"{key}\" x=\"{}\" y=\"{}\"/>",
                            x - offset.0,
                            y - offset.1
                        )?;
                    }
                    out.push_str("<Array as=\"points\">");
                    for (x, y) in &points[1..points.len() - 1] {
                        write!(
                            out,
                            "<mxPoint x=\"{}\" y=\"{}\"/>",
                            x - offset.0,
                            y - offset.1
                        )?;
                    }
                    out.push_str("</Array></mxGeometry></mxCell></object>");
                    ensure!(out.len() <= crate::MAX_DOCUMENT_BYTES, "copy too large");
                    continue;
                }
                write!(out, " vertex=\"1\" style=\"html={html};")?;
                if !native {
                    out.push_str("fillColor=none;strokeColor=none;");
                }
                out.push_str(&style);
                b.x -= offset.0;
                b.y -= offset.1;
                if !png.is_empty() {
                    pictures += 1;
                    ensure!(
                        pictures <= 1024 && png.len() <= 12 * 1024 * 1024,
                        "picture limit"
                    );
                    out.push_str("shape=image;aspect=variable;image=data:image/png,");
                    STANDARD.encode_string(png, &mut out);
                    out.push(';');
                }
                write!(
                    out,
                    "\"><mxGeometry as=\"geometry\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></mxCell></object>",
                    b.x, b.y, b.w, b.h
                )?;
                ensure!(out.len() <= crate::MAX_DOCUMENT_BYTES, "copy too large");
            }
            out.push_str("</root></mxGraphModel></diagram>");
        }
        out.push_str("</mxfile>");
        let mut session = Self::from_drawio(out.as_bytes())?;
        if !live {
            session.mark_unsaved();
        }
        Ok(session)
    }
}

fn words(item: &crate::Item) -> Option<&crate::TextBox> {
    match item {
        crate::Item::Text(t) => Some(t),
        crate::Item::Group { items, .. } if items.len() == 1 => words(&items[0]),
        _ => None,
    }
}
fn percent(alpha: u8) -> u32 {
    (u32::from(alpha) * 100 + 127) / 255
}
pub(super) fn rgb(c: crate::Color) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}
fn line(s: &mut String, l: &crate::Stroke) -> Result<()> {
    let tip = |yes: bool, kind| {
        if !yes {
            "none"
        } else {
            match kind {
                crate::Arrow::Open => "open",
                crate::Arrow::Diamond => "diamond",
                crate::Arrow::Oval => "oval",
                crate::Arrow::Classic => "classic",
                _ => "block",
            }
        }
    };
    write!(
        s,
        "strokeColor={};strokeWidth={};strokeOpacity={};dashed={};startArrow={};endArrow={};",
        rgb(l.color),
        l.width,
        percent(l.color[3]),
        u8::from(!l.dash.is_empty()),
        tip(l.start_arrow, l.start_kind),
        tip(l.end_arrow, l.end_kind)
    )?;
    Ok(())
}
fn simple(s: &crate::Shape, b: Box2) -> Option<&'static str> {
    if !matches!(s.fill, None | Some(crate::Fill::Solid(_))) {
        return None;
    }
    let pts = s.path.points();
    let close = |a: f32, b: f32| (a - b).abs() < 0.05;
    if (4..=5).contains(&pts.len())
        && pts.iter().all(|p| {
            (close(p.x, b.x) || close(p.x, b.x + b.w)) && (close(p.y, b.y) || close(p.y, b.y + b.h))
        })
    {
        return Some("");
    }
    let ellipse =
        |x: f32, y: f32| ((x - b.x) / b.w * 2. - 1.).powi(2) + ((y - b.y) / b.h * 2. - 1.).powi(2);
    if pts.len() >= 8
        && pts
            .iter()
            .all(|p| (0.95..=1.34).contains(&ellipse(p.x, p.y)))
    {
        return Some("shape=ellipse;");
    }
    None
}
