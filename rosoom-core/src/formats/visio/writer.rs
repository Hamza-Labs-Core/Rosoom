// SPDX-License-Identifier: MPL-2.0
//! Emit Visio OPC parts from the editable page model.
use super::{
    Package,
    connectors::{Ports, Route},
    copy::rgb,
};
use crate::{
    Color,
    edit::{CellData, DiagramPage, DiagramSession, NodeKind, label_rtl},
    write::escape_xml_attr,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as FmtWrite,
    io::{Cursor, Write},
};

mod opc;
mod patch;

const NS: &str = "http://schemas.microsoft.com/office/visio/2012/main";
const REL: &str = "http://schemas.microsoft.com/visio/2010/relationships";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const START: &str =
    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">";
fn esc(s: &str) -> String {
    let mut out = String::new();
    escape_xml_attr(s, &mut out);
    out
}
fn cell(out: &mut String, n: &str, v: impl std::fmt::Display) {
    write!(out, r#"<Cell N="{n}" V="{}"/>"#, esc(&v.to_string())).unwrap();
}
// Only generated cell references and numeric literals go into these formulas.
fn formula(out: &mut String, key: &str, value: f32, expr: &str) {
    write!(out, r#"<Cell N="{key}" V="{value}" F="{expr}"/>"#).unwrap();
}

fn endpoint(
    out: &mut String,
    glue: &mut String,
    id: u64,
    end: bool,
    (x, y): (f32, f32),
    attachment: Option<(u64, Option<u32>)>,
) {
    let (key, part, trigger, other) = if end {
        ("End", 12, "EndTrigger", "BegTrigger")
    } else {
        ("Begin", 9, "BegTrigger", "EndTrigger")
    };
    let Some((target, row)) = attachment else {
        cell(out, &format!("{key}X"), x);
        cell(out, &format!("{key}Y"), y);
        return;
    };
    let (to, to_part, expr) = if let Some(ix) = row {
        let i = ix + 1;
        (
            format!("Connections.X{i}"),
            100 + ix,
            format!("PAR(PNT(Sheet.{target}!Connections.X{i},Sheet.{target}!Connections.Y{i}))"),
        )
    } else {
        formula(
            out,
            trigger,
            2.,
            &format!("_XFTRIGGER(Sheet.{target}!EventXFMod)"),
        );
        (
            "PinX".into(),
            3,
            format!("_WALKGLUE({trigger},{other},WalkPreference)"),
        )
    };
    formula(out, &format!("{key}X"), x, &expr);
    formula(out, &format!("{key}Y"), y, &expr);
    write!(glue, r#"<Connect FromSheet="{id}" FromCell="{key}X" FromPart="{part}" ToSheet="{target}" ToCell="{to}" ToPart="{to_part}"/>"#).unwrap();
}

fn connector_geometry(out: &mut String, route: &Route, dpi: f32) {
    out.push_str(r#"<Section N="Geometry" IX="0">"#);
    cell(out, "NoFill", 1);
    let (x, y) = route.points[0];
    let local = |(px, py): (f32, f32)| ((px - x) / dpi, (y - py) / dpi);
    let mut spans = route.spans.iter().peekable();
    let mut at = 0;
    let mut ix = 1;
    loop {
        let mut kind = if ix == 1 { "MoveTo" } else { "LineTo" };
        let span = spans.next_if(|s| s.0 + 1 == at).filter(|s| s.3.len() >= 3);
        if let Some((start, _, _, weights)) = span {
            kind = "NURBSTo";
            at = start + weights.len() - 1;
        }
        write!(out, r#"<Row IX="{ix}" T="{kind}">"#).unwrap();
        let (u, v) = local(route.points[at]);
        let last = at + 1 == route.points.len();
        if last {
            formula(out, "X", u, "Width");
            formula(out, "Y", v, "Height");
        } else {
            cell(out, "X", u);
            cell(out, "Y", v);
        }
        if let Some((start, degree, knots, weights)) = span {
            let n = weights.len();
            cell(out, "A", knots[n - 1]);
            cell(out, "B", weights[n - 1]);
            cell(out, "C", knots[0]);
            cell(out, "D", weights[0]);
            // Absolute local inches work even for horizontal/vertical curves.
            let mut args = format!("NURBS({},{degree},1,1", knots[n]);
            for i in 1..n - 1 {
                let (cx, cy) = local(route.points[start + i]);
                write!(args, ",{cx},{cy},{},{}", knots[i], weights[i]).unwrap();
            }
            args.push(')');
            write!(out, r#"<Cell N="E" V="{args}" F="{args}"/>"#).unwrap();
        }
        out.push_str("</Row>");
        if last {
            break;
        }
        ix += 1;
        at += 1;
    }
    out.push_str("</Section>");
}

fn rel(out: &mut String, id: usize, kind: &str, target: &str) {
    write!(
        out,
        r#"<Relationship Id="rId{id}" Type="{kind}" Target="{target}"/>"#
    )
    .unwrap();
}
fn part(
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
fn line(out: &mut String, c: Color, width: f32, dashed: bool) {
    cell(out, "LineColor", rgb(c));
    cell(out, "LineWeight", width / 96.);
    cell(out, "LineColorTrans", 1. - f32::from(c[3]) / 255.);
    cell(
        out,
        "LinePattern",
        if width <= 0. || c[3] == 0 {
            0
        } else if dashed {
            2
        } else {
            1
        },
    );
}
fn geometry(out: &mut String, points: impl Iterator<Item = (f32, f32)>) {
    out.push_str(r#"<Section N="Geometry" IX="0">"#);
    cell(out, "NoFill", 0);
    for (i, (x, y)) in points.enumerate() {
        let kind = if i == 0 { "MoveTo" } else { "LineTo" };
        write!(out, r#"<Row IX="{}" T="{kind}">"#, i + 1).unwrap();
        cell(out, "X", x);
        cell(out, "Y", y);
        out.push_str("</Row>");
    }
    out.push_str("</Section>");
}
fn caption(
    out: &mut String,
    text: &str,
    rtl: Option<bool>,
    size: f32,
    color: Color,
    bits: u8,
    runs: &[crate::label::Run],
) {
    if text.is_empty() {
        return;
    }
    out.push_str(r#"<Section N="Character"><Row IX="0">"#);
    cell(out, "Size", size / 96.);
    cell(out, "Color", rgb(color));
    cell(out, "Style", bits);
    out.push_str("</Row>");
    let mut body = String::new();
    let mut end = 0;
    for (i, run) in runs.iter().enumerate() {
        let Some(text_run) = text.get(run.range.clone()) else {
            continue;
        };
        let Some(gap) = text.get(end..run.range.start) else {
            continue;
        };
        let row = i + 1;
        write!(out, r#"<Row IX="{row}">"#).unwrap();
        cell(out, "Color", rgb(run.color.unwrap_or(color)));
        cell(out, "Size", run.size.unwrap_or(size) / 96.);
        cell(
            out,
            "Style",
            bits | u8::from(run.bold)
                | (u8::from(run.italic) << 1)
                | (u8::from(run.underline) << 2),
        );
        out.push_str("</Row>");
        write!(
            body,
            r#"{}<cp IX="{row}"/>{}<cp IX="0"/>"#,
            esc(gap),
            esc(text_run)
        )
        .unwrap();
        end = run.range.end;
    }
    body.push_str(&esc(&text[end..]));
    out.push_str(r#"</Section><Section N="Paragraph"><Row IX="0">"#);
    cell(out, "Flags", u8::from(label_rtl(rtl, text)));
    cell(out, "HorzAlign", 1);
    out.push_str(r#"</Row></Section><Text><cp IX="0"/><pp IX="0"/>"#);
    out.push_str(&body);
    out.push_str("</Text>");
}
fn properties(out: &mut String, data: Option<&CellData>) {
    let Some(data) = data else { return };
    let mut props = String::new();
    let mut links = String::new();
    let mut rows = std::collections::BTreeSet::new();
    let mut destinations = std::collections::BTreeSet::new();
    if data.value("link").is_some() {
        destinations.insert(1);
    }
    for (key, value) in &data.entries {
        if let Some(i) = ["visioLabel", "visioPrompt", "visioValue"]
            .iter()
            .find_map(|p| key.strip_prefix(*p)?.parse::<usize>().ok())
        {
            rows.insert(i);
        } else if let Some(i) = ["visioAddress", "visioSubAddress", "visioHint"]
            .iter()
            .find_map(|p| key.strip_prefix(*p)?.parse::<usize>().ok())
        {
            destinations.insert(i);
        } else if !key.starts_with("visio")
            && !key.starts_with("rosoom")
            && !matches!(key.as_str(), "link" | "tooltip" | "description")
        {
            let ix = props.len();
            write!(props, r#"<Row N="Custom{ix}">"#).unwrap();
            cell(&mut props, "Label", key);
            cell(&mut props, "Value", value);
            props.push_str("</Row>");
        }
    }
    for i in rows {
        write!(props, r#"<Row N="Field{i}">"#).unwrap();
        for name in ["Label", "Prompt", "Value"] {
            if let Some(v) = data.value(&format!("visio{name}{i}")) {
                cell(&mut props, name, v);
            }
        }
        props.push_str("</Row>");
    }
    for i in destinations {
        write!(links, r#"<Row N="Link{i}">"#).unwrap();
        let address = data.value(&format!("visioAddress{i}")).unwrap_or_default();
        let link = if i == 1 {
            data.value("link").unwrap_or(address)
        } else {
            address
        };
        cell(
            &mut links,
            "Address",
            if link.starts_with("data:page/") {
                ""
            } else {
                link
            },
        );
        for (key, n) in [("SubAddress", "SubAddress"), ("Hint", "Description")] {
            if let Some(v) = data.value(&format!("visio{key}{i}")) {
                cell(&mut links, n, v);
            }
        }
        links.push_str("</Row>");
    }
    for (name, rows) in [("Property", props), ("Hyperlink", links)] {
        if !rows.is_empty() {
            write!(out, r#"<Section N="{name}">{rows}</Section>"#).unwrap();
        }
    }
}
#[derive(Default, PartialEq)]
struct Notes {
    authors: String,
    body: String,
    count: usize,
}
impl Notes {
    fn add(&mut self, data: Option<&CellData>, page: usize, id: Option<u64>) -> Result<()> {
        let Some(raw) = data.and_then(|d| d.value(crate::edit::comments::KEY)) else {
            return Ok(());
        };
        let threads: Vec<crate::edit::comments::Thread> = serde_json::from_str(raw)?;
        for (_, messages) in threads {
            for (author, date, text) in messages {
                self.count += 1;
                let i = self.count;
                write!(
                    self.authors,
                    r#"<AuthorEntry ID="{i}" Name="{}"/>"#,
                    esc(&author)
                )?;
                let target = id.map(|n| format!(" ShapeID=\"{n}\"")).unwrap_or_default();
                write!(
                    self.body,
                    r#"<CommentEntry PageID="{page}"{target} AuthorID="{i}" CommentID="{i}" Date="{}">{}</CommentEntry>"#,
                    esc(&date),
                    esc(&text)
                )?;
            }
        }
        Ok(())
    }
}
type Archive = zip::ZipWriter<Cursor<Vec<u8>>>;

fn source_xml(xml: &str) -> Result<roxmltree::Document<'_>> {
    super::Left {
        all: super::NODES,
        kept: super::KEPT_NODES,
    }
    .page(xml)
    .map_err(|_| anyhow::anyhow!("invalid or oversized Visio XML"))
}

/// Both fresh and patched pages use the same route, port and cell serializer.
/// Only the output IDs change. Routing always uses editor IDs.
struct PageWriter {
    page: usize,
    dpi: f32,
    ids: HashMap<u64, u64>,
    layer_ids: Vec<Option<u32>>,
    imported: HashSet<u64>,
    rels: HashSet<String>,
    files: HashSet<String>,
    images: Vec<(String, String)>,
    media: String,
    image_bytes: usize,
}
impl PageWriter {
    fn new(page: usize) -> Self {
        Self {
            page,
            dpi: 96.,
            ids: HashMap::new(),
            layer_ids: Vec::new(),
            imported: HashSet::new(),
            rels: HashSet::new(),
            files: HashSet::new(),
            images: vec![],
            media: START.to_owned(),
            image_bytes: 0,
        }
    }

    fn sheet(&self, id: u64) -> u64 {
        self.ids.get(&id).copied().unwrap_or(id)
    }

    fn membership(&self, out: &mut String, page: &DiagramPage, skip: usize, layer: usize) {
        match self.layer_ids.get(layer) {
            Some(Some(ix)) => cell(out, "LayerMember", ix),
            None if layer != skip || !page.layers[skip].name.is_empty() => {
                cell(out, "LayerMember", layer)
            }
            _ => {}
        }
    }

    fn contents(
        &mut self,
        page: &DiagramPage,
        layers: std::ops::Range<usize>,
        notes: &mut Notes,
        zip: &mut Archive,
    ) -> Result<String> {
        let nodes: HashMap<_, _> = page.nodes.iter().map(|n| (n.id, n)).collect();
        let (skip, end) = (layers.start, layers.end);
        let p = self.page;
        let dpi = self.dpi;
        let mut out = format!(r#"<PageContents xmlns="{NS}" xmlns:r="{OFFICE}"><Shapes>"#);

        let mut glue = String::new();
        // A target can precede every connector that uses it. Allocate
        // rows for both ends before emitting any shape on this page.
        let mut ports = HashMap::new();
        let mut children: HashMap<_, Vec<_>> = HashMap::new();
        for n in &page.nodes {
            if (skip..end).contains(&n.layer) {
                ports.insert(n.id, Ports::new(n.data.as_deref()));
                children.entry(n.group_id).or_default().push(n);
            }
        }

        let mut attachments = HashMap::new();
        for edge in page.edges.iter().filter(|e| (skip..end).contains(&e.layer)) {
            for (end, node) in [(false, edge.from_node), (true, edge.to_node)] {
                if let Some((target, port)) = node
                    && let Some(table) = ports.get_mut(&target)
                {
                    let row = table.attach(edge, end, port);
                    attachments.insert((edge.id, end), (target, row));
                }
            }
        }
        // A connector can move into or out of a group together with its
        // terminals. Its endpoints are local, but glue remains page-wide.
        let mut edge_xml: HashMap<Option<u64>, String> = HashMap::new();
        let mut edge_bytes = 0;
        let walls = crate::edit::Walls::of(page);
        for e in page.edges.iter().filter(|e| (skip..end).contains(&e.layer)) {
            let id = self.sheet(e.id);
            let mut out = String::new();
            let parent = e.group_id.filter(|id| ports.contains_key(id));
            let (left, bottom) =
                parent
                    .and_then(|id| nodes.get(&id))
                    .map_or((0., page.height), |group| {
                        let b = group.bounds;
                        (b.x, b.y + b.h)
                    });
            let route =
                crate::edit::edge_points_with(e, |id| nodes.get(&id).copied(), walls.as_ref());
            ensure!(route.len() >= 2, "short route");
            let (x, y) = route[0];
            let (u, v) = route[route.len() - 1];
            write!(out, r#"<Shape ID="{id}" Type="Shape">"#)?;
            let (a, b, c, d) = (
                (x - left) / dpi,
                (bottom - y) / dpi,
                (u - left) / dpi,
                (bottom - v) / dpi,
            );
            formula(&mut out, "PinX", a, "BeginX");
            formula(&mut out, "PinY", b, "BeginY");
            cell(&mut out, "LocPinX", 0);
            cell(&mut out, "LocPinY", 0);
            formula(&mut out, "Width", c - a, "EndX-BeginX");
            formula(&mut out, "Height", d - b, "EndY-BeginY");
            self.membership(&mut out, page, skip, e.layer);
            cell(&mut out, "FillPattern", 0);
            line(
                &mut out,
                e.stroke.color,
                e.stroke.width,
                !e.stroke.dash.is_empty(),
            );
            for (end, arrow, kind, point) in [
                (false, e.stroke.start_arrow, e.stroke.start_kind, (a, b)),
                (true, e.stroke.end_arrow, e.stroke.end_kind, (c, d)),
            ] {
                let k = if end { "End" } else { "Begin" };
                endpoint(
                    &mut out,
                    &mut glue,
                    id,
                    end,
                    point,
                    attachments
                        .get(&(e.id, end))
                        .map(|&(target, row)| (self.sheet(target), row)),
                );
                cell(
                    &mut out,
                    &format!("{k}Arrow"),
                    if !arrow {
                        0
                    } else {
                        match kind {
                            crate::Arrow::Open => 1,
                            crate::Arrow::Diamond => 22,
                            crate::Arrow::Oval => 10,
                            crate::Arrow::Classic => 5,
                            _ => 2,
                        }
                    },
                );
            }
            let path = if e.curved {
                Route::for_edge(&nodes, e, (x, y), (u, v), walls.as_ref())
            } else {
                Route::polyline(e, route)
            };
            connector_geometry(&mut out, &path, dpi);
            let data = e.data.as_deref();
            notes.add(data, p, Some(id))?;
            properties(&mut out, data);
            caption(
                &mut out,
                &e.label,
                e.rtl,
                e.font_size.unwrap_or(12.),
                e.label_color.unwrap_or(crate::INK),
                e.font_style,
                &e.runs,
            );
            out.push_str("</Shape>");
            edge_bytes += out.len();
            ensure!(
                edge_bytes <= crate::MAX_DOCUMENT_BYTES,
                "Visio page too large"
            );
            edge_xml.entry(parent).or_default().push_str(&out);
        }
        let mut stack = Vec::new();
        for n in children.remove(&None).unwrap_or_default().into_iter().rev() {
            stack.push((Some(n), 0., page.height));
        }
        while let Some((node, left, bottom)) = stack.pop() {
            let Some(n) = node else {
                out.push_str("</Shapes></Shape>");
                continue;
            };
            let id = self.sheet(n.id);
            let b = n.bounds;
            let (w, h) = (b.w / dpi, b.h / dpi);
            let data = n.data.as_deref();
            notes.add(data, p, Some(id))?;
            let mut foreign = String::new();
            if !self.imported.contains(&n.id)
                && let Some(pic) = &n.picture
                && let crate::embedded::Content::Raster { original, mime, .. } = &pic.content
            {
                let (ext, compression) = match *mime {
                    "image/jpeg" => ("jpg", "JPEG"),
                    "image/gif" => ("gif", "GIF"),
                    "image/bmp" => ("bmp", "BMP"),
                    "image/webp" => ("webp", "WEBP"),
                    _ => ("png", "PNG"),
                };
                let mut rid = id as usize;
                while !self.rels.insert(format!("rId{rid}")) {
                    rid += 1;
                }
                let mut file = format!("image{p}_{id}.{ext}");
                while !self.files.insert(file.to_ascii_lowercase()) {
                    file.insert(0, '_');
                }
                self.image_bytes = self
                    .image_bytes
                    .checked_add(original.len())
                    .context("Visio media limit")?;
                ensure!(
                    self.image_bytes <= crate::MAX_DOCUMENT_BYTES,
                    "Visio media limit"
                );
                part(zip, &format!("visio/media/{file}"), original.as_ref())?;
                self.images.push((file.clone(), (*mime).to_owned()));
                rel(
                    &mut self.media,
                    rid,
                    &format!("{OFFICE}/image"),
                    &format!("../media/{file}"),
                );
                foreign = format!(
                    r#"<ForeignData ForeignType="Bitmap" CompressionType="{compression}"><Rel xmlns:r="{OFFICE}" r:id="rId{rid}"/></ForeignData>"#
                );
            }
            let nested = children.remove(&Some(n.id)).unwrap_or_default();
            let edges = edge_xml.remove(&Some(n.id));
            let kind = if !nested.is_empty() || edges.is_some() {
                "Group"
            } else if !foreign.is_empty() {
                "Foreign"
            } else {
                "Shape"
            };
            write!(out, r#"<Shape ID="{id}" Type="{kind}">"#)?;
            for (k, v) in [
                ("PinX", (b.x - left) / dpi + w / 2.),
                ("PinY", (bottom - b.y) / dpi - h / 2.),
                ("Width", w),
                ("Height", h),
                ("LocPinX", w / 2.),
                ("LocPinY", h / 2.),
                ("Angle", -n.rotation_deg.to_radians()),
            ] {
                cell(&mut out, k, v);
            }
            self.membership(&mut out, page, skip, n.layer);
            line(
                &mut out,
                n.stroke,
                n.stroke_width,
                n.source_style.split(';').any(|s| s == "dashed=1"),
            );
            cell(&mut out, "FillPattern", u8::from(n.fill.is_some()));
            if let Some(c) = n.fill {
                cell(&mut out, "FillForegnd", rgb(c));
                cell(&mut out, "FillForegndTrans", 1. - f32::from(c[3]) / 255.);
            }
            let table = &ports[&n.id];
            if !table.rows.is_empty() {
                out.push_str(r#"<Section N="Connection">"#);
                for (&ix, &(x, y)) in &table.rows {
                    write!(out, r#"<Row T="Connection" IX="{ix}">"#)?;
                    formula(&mut out, "X", w * x, &format!("Width*{x}"));
                    formula(&mut out, "Y", h * (1. - y), &format!("Height*{}", 1. - y));
                    cell(&mut out, "Type", 0);
                    out.push_str("</Row>");
                }
                out.push_str("</Section>");
            }
            if n.kind == NodeKind::Ellipse {
                out.push_str(r#"<Section N="Geometry" IX="0"><Row IX="1" T="Ellipse">"#);
                for (k, v) in [
                    ("X", w / 2.),
                    ("Y", h / 2.),
                    ("A", w),
                    ("B", h / 2.),
                    ("C", w / 2.),
                    ("D", h),
                ] {
                    cell(&mut out, k, v);
                }
                out.push_str("</Row></Section>");
            } else {
                let points = match n.kind {
                    NodeKind::Diamond => [
                        (w / 2., 0.),
                        (w, h / 2.),
                        (w / 2., h),
                        (0., h / 2.),
                        (w / 2., 0.),
                    ],
                    NodeKind::Parallelogram => {
                        [(0., 0.), (w * 0.8, 0.), (w, h), (w * 0.2, h), (0., 0.)]
                    }
                    _ => [(0., 0.), (w, 0.), (w, h), (0., h), (0., 0.)],
                };
                geometry(&mut out, points.into_iter());
            }
            properties(&mut out, data);
            caption(
                &mut out,
                &n.label,
                n.rtl,
                n.font_size,
                n.text_color,
                n.source_style
                    .split(';')
                    .find_map(|p| p.strip_prefix("fontStyle=")?.parse().ok())
                    .unwrap_or(u8::from(n.headline)),
                &n.runs,
            );
            out.push_str(&foreign);
            if nested.is_empty() && edges.is_none() {
                out.push_str("</Shape>");
            } else {
                out.push_str("<Shapes>");
                if let Some(edges) = edges {
                    out.push_str(&edges);
                }
                stack.push((None, 0., 0.));
                for child in nested.into_iter().rev() {
                    stack.push((Some(child), b.x, b.y + b.h));
                }
            }
            ensure!(
                out.len() <= crate::MAX_DOCUMENT_BYTES,
                "Visio page too large"
            );
        }
        if let Some(edges) = edge_xml.remove(&None) {
            out.push_str(&edges);
        }
        ensure!(
            out.len() <= crate::MAX_DOCUMENT_BYTES,
            "Visio page too large"
        );
        write!(out, "</Shapes><Connects>{glue}</Connects></PageContents>")?;

        Ok(out)
    }
}
impl DiagramSession {
    /// Pass the original import package for a round trip. A new drawing uses
    /// None. Never silently flatten a source without a matching import model.
    pub fn write_vsdx(&self, original: Option<&[u8]>) -> Result<Vec<u8>> {
        if let Some(bytes) = original {
            let base = self
                .visio_base
                .as_deref()
                .context("missing Visio import model")?;
            return opc::save(bytes, base, self.pages());
        }
        let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
        let main_type = "application/vnd.ms-visio.drawing.main+xml";
        let mut types = format!(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="jpg" ContentType="image/jpeg"/><Default Extension="gif" ContentType="image/gif"/><Default Extension="webp" ContentType="image/webp"/><Default Extension="bmp" ContentType="image/bmp"/><Override PartName="/visio/document.xml" ContentType="{main_type}"/><Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>"#,
        );
        let mut root = START.to_owned();
        rel(
            &mut root,
            1,
            &format!("{REL}/document"),
            "visio/document.xml",
        );
        part(&mut zip, "_rels/.rels", root + "</Relationships>")?;
        part(
            &mut zip,
            "visio/document.xml",
            format!(r#"<VisioDocument xmlns="{NS}" xmlns:r="{OFFICE}"/>"#),
        )?;
        let mut doc = START.to_owned();
        rel(&mut doc, 1, &format!("{REL}/pages"), "pages/pages.xml");
        let mut pages = format!(r#"<Pages xmlns="{NS}" xmlns:r="{OFFICE}">"#);
        let mut refs = START.to_owned();
        let mut notes = Notes::default();
        let mut p = 0;
        for (at, page) in self.pages().iter().enumerate() {
            let data = self.page_data(at);
            let backgrounds: Vec<String> = data
                .value("visioBackgrounds")
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default();
            let mut starts: Vec<usize> = data
                .value("visioLayerStarts")
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default();
            if starts.first() != Some(&0)
                || starts.len() != backgrounds.len() + 1
                || starts.len() > 64
                || starts.windows(2).any(|pair| pair[0] >= pair[1])
                || starts.last().is_some_and(|i| *i >= page.layers.len())
            {
                starts = vec![0];
            }
            starts.push(page.layers.len());
            for (index, range) in starts.windows(2).enumerate() {
                p += 1;
                let (skip, end) = (range[0], range[1]);
                let background = end < page.layers.len();
                let name = if background {
                    &backgrounds[index]
                } else {
                    notes.add(Some(&data), p, None)?;
                    &page.name
                };
                write!(
                    pages,
                    r#"<Page ID="{p}" Name="{}" Background="{}""#,
                    esc(name),
                    u8::from(background || data.value("visioBackground") == Some("1"))
                )?;
                if index > 0 {
                    write!(pages, r#" BackPage="{}""#, p - 1)?;
                }
                pages.push_str("><PageSheet>");
                cell(&mut pages, "PageWidth", page.width / 96.);
                cell(&mut pages, "PageHeight", page.height / 96.);
                pages.push_str(r#"<Section N="Layer">"#);
                for (i, l) in page.layers.iter().enumerate().take(end).skip(skip) {
                    if i == skip && l.name.is_empty() && !l.hidden && !l.locked {
                        continue;
                    }
                    write!(pages, r#"<Row IX="{i}">"#)?;
                    cell(&mut pages, "Name", &l.name);
                    cell(&mut pages, "Visible", u8::from(!l.hidden));
                    cell(&mut pages, "Lock", u8::from(l.locked));
                    cell(
                        &mut pages,
                        "Print",
                        data.value(&format!("visioPrint{i}")).unwrap_or("1"),
                    );
                    pages.push_str("</Row>");
                }
                write!(
                    pages,
                    r#"</Section></PageSheet><Rel r:id="rId{p}"/></Page>"#
                )?;
                rel(
                    &mut refs,
                    p,
                    &format!("{REL}/page"),
                    &format!("page{p}.xml"),
                );
                write!(
                    types,
                    r#"<Override PartName="/visio/pages/page{p}.xml" ContentType="application/vnd.ms-visio.page+xml"/>"#
                )?;
                let mut output = PageWriter::new(p);
                let out = output.contents(page, skip..end, &mut notes, &mut zip)?;
                let media = output.media;
                part(&mut zip, &format!("visio/pages/page{p}.xml"), out)?;
                if media != START {
                    part(
                        &mut zip,
                        &format!("visio/pages/_rels/page{p}.xml.rels"),
                        media + "</Relationships>",
                    )?;
                }
            }
        }
        if notes.count > 0 {
            rel(&mut doc, 2, &format!("{REL}/comments"), "comments.xml");
            types.push_str(r#"<Override PartName="/visio/comments.xml" ContentType="application/vnd.ms-visio.comments+xml"/>"#);
            part(
                &mut zip,
                "visio/comments.xml",
                format!(
                    r#"<Comments xmlns="{NS}"><AuthorList>{}</AuthorList><CommentList>{}</CommentList></Comments>"#,
                    notes.authors, notes.body
                ),
            )?;
        }
        part(&mut zip, "visio/pages/pages.xml", pages + "</Pages>")?;
        part(
            &mut zip,
            "visio/pages/_rels/pages.xml.rels",
            refs + "</Relationships>",
        )?;
        part(
            &mut zip,
            "visio/_rels/document.xml.rels",
            doc + "</Relationships>",
        )?;
        part(&mut zip, "[Content_Types].xml", types + "</Types>")?;
        let bytes = zip.finish()?.into_inner();
        ensure!(
            bytes.len() <= crate::MAX_DOCUMENT_BYTES,
            "Visio package too large"
        );
        ensure!(
            crate::parse(&bytes)?.pages.len() == self.pages().len(),
            "Visio page validation"
        );
        Ok(bytes)
    }
}
impl DiagramSession {
    /// Warn about edits that can replace formulas and rich formatting.
    pub fn visio_losses(&self, original: Option<&[u8]>, unshown: usize, rtl: bool) -> String {
        let mut counts = [0usize; 6];
        let mut imported = HashSet::new();
        if let Some(bytes) = original
            && let Some(base) = &self.visio_base
        {
            imported.extend(base.iter().flat_map(|page| page.nodes.iter().map(|n| n.id)));
            // Formula counts describe the source. Only edited cells can
            // replace them, including cells inherited from a master.
            if let Ok(pkg) = Package::open(bytes) {
                let mut room = crate::MAX_DOCUMENT_BYTES;
                for name in pkg
                    .names()
                    .filter(|s| s.starts_with("visio/") && s.ends_with(".xml"))
                {
                    let Ok(xml) = pkg.read(name, room) else {
                        continue;
                    };
                    room = room.saturating_sub(xml.len());
                    if let Some(doc) = std::str::from_utf8(&xml)
                        .ok()
                        .and_then(|s| source_xml(s).ok())
                    {
                        counts[2] += doc
                            .descendants()
                            .filter(|n| {
                                n.has_tag_name("Cell")
                                    && n.attribute("F")
                                        .is_some_and(|f| !f.is_empty() && f != "Inh")
                            })
                            .count();
                    }
                }
            }
        } else {
            counts[0] = unshown;
        }
        for page in self.pages() {
            for n in &page.nodes {
                if !imported.contains(&n.id)
                    && (n.art.is_some()
                        || n.cloud_style.is_some()
                        || n.frame.is_some()
                        || n.source_style.has_effects()
                        || matches!(n.kind, NodeKind::Cylinder | NodeKind::RoundedRect)
                        || n.data
                            .as_deref()
                            .is_some_and(|d| d.value("visioFallback").is_some()))
                {
                    counts[3] += 1;
                }
                if n.html_label.is_some() || n.lost_formatting {
                    counts[4] += 1;
                }
            }
            for e in &page.edges {
                counts[5] += e.labels.len();
                if e.html_label.is_some() || e.lost_formatting {
                    counts[4] += 1;
                }
            }
            counts[1] += page.data.as_deref().map_or(0, |d| {
                d.entries
                    .iter()
                    .filter(|(k, _)| !k.starts_with("visio") && k != crate::edit::comments::KEY)
                    .count()
            });
        }
        let names = if rtl {
            [
                "أجزاء غير معروضة",
                "بيانات وأقسام لن تُحفظ",
                "صيغ في الأصل (قد يحلّ تعديل الخلية محل صيغتها)",
                "أشكال ستُبسّط أو تتحول إلى صور",
                "تسميات سيفقد نصها بعض التنسيق",
                "تسميات إضافية ستُحذف",
            ]
        } else {
            [
                "Unshown parts omitted",
                "Metadata or sections omitted",
                "Formulas in the source (editing a cell can replace its formula)",
                "Shapes simplified or saved as pictures",
                "Labels losing rich formatting",
                "Extra edge labels omitted",
            ]
        };
        counts
            .into_iter()
            .zip(names)
            .filter(|(n, _)| *n > 0)
            .map(|(n, name)| format!("{name} ({n})"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}
