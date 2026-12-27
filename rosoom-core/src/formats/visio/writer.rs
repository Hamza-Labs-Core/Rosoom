// SPDX-License-Identifier: MPL-2.0
//! Emit Visio OPC parts from the editable page model.
use super::{Package, copy::rgb};
use crate::{
    Color,
    edit::{CellData, DiagramSession, NodeKind, label_rtl},
    write::escape_xml_attr,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    fmt::Write as _,
    io::{Cursor, Write},
};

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
fn geometry(out: &mut String, points: impl Iterator<Item = (f32, f32)>, open: bool) {
    out.push_str(r#"<Section N="Geometry" IX="0">"#);
    cell(out, "NoFill", u8::from(open));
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
            && !matches!(
                key.as_str(),
                "link" | "tooltip" | "description" | crate::edit::comments::KEY
            )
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
#[derive(Default)]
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
impl DiagramSession {
    pub fn write_vsdx(&self, original: Option<&[u8]>) -> Result<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
        let main_type = original
            .and_then(original_visio_main_content_type)
            .unwrap_or("application/vnd.ms-visio.drawing.main+xml");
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
                let mut out = format!(r#"<PageContents xmlns="{NS}" xmlns:r="{OFFICE}"><Shapes>"#);
                let mut media = START.to_owned();
                let mut glue = String::new();
                let mut children: HashMap<_, Vec<_>> = HashMap::new();
                for n in &page.nodes {
                    if (skip..end).contains(&n.layer) {
                        children.entry(n.group_id).or_default().push(n);
                    }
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
                    let id = n.id;
                    let b = n.bounds;
                    let (w, h) = (b.w / 96., b.h / 96.);
                    let data = n.data.as_deref();
                    notes.add(data, p, Some(id))?;
                    let mut foreign = String::new();
                    if let Some(pic) = &n.picture
                        && let crate::embedded::Content::Raster { original, mime, .. } =
                            &pic.content
                    {
                        let (ext, compression) = match *mime {
                            "image/jpeg" => ("jpg", "JPEG"),
                            "image/gif" => ("gif", "GIF"),
                            "image/bmp" => ("bmp", "BMP"),
                            "image/webp" => ("webp", "WEBP"),
                            _ => ("png", "PNG"),
                        };
                        let file = format!("image{p}_{id}.{ext}");
                        part(&mut zip, &format!("visio/media/{file}"), original.as_ref())?;
                        rel(
                            &mut media,
                            id as usize,
                            &format!("{OFFICE}/image"),
                            &format!("../media/{file}"),
                        );
                        foreign = format!(
                            r#"<ForeignData ForeignType="Bitmap" CompressionType="{compression}"><Rel r:id="rId{id}"/></ForeignData>"#
                        );
                    }
                    let nested = children.remove(&Some(id)).unwrap_or_default();
                    let kind = if !nested.is_empty() {
                        "Group"
                    } else if !foreign.is_empty() {
                        "Foreign"
                    } else {
                        "Shape"
                    };
                    write!(out, r#"<Shape ID="{id}" Type="{kind}">"#)?;
                    for (k, v) in [
                        ("PinX", (b.x - left) / 96. + w / 2.),
                        ("PinY", (bottom - b.y) / 96. - h / 2.),
                        ("Width", w),
                        ("Height", h),
                        ("LocPinX", w / 2.),
                        ("LocPinY", h / 2.),
                        ("Angle", -n.rotation_deg.to_radians()),
                    ] {
                        cell(&mut out, k, v);
                    }
                    if n.layer != skip || !page.layers[skip].name.is_empty() {
                        cell(&mut out, "LayerMember", n.layer);
                    }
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
                        geometry(&mut out, points.into_iter(), false);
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
                    if nested.is_empty() {
                        out.push_str("</Shape>");
                    } else {
                        out.push_str("<Shapes>");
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
                for e in page.edges.iter().filter(|e| (skip..end).contains(&e.layer)) {
                    let id = e.id;
                    let route = self.resolve_edge_points(at, id).context("missing route")?;
                    ensure!(route.len() >= 2, "short route");
                    let (x, y) = route[0];
                    let (u, v) = route[route.len() - 1];
                    write!(out, r#"<Shape ID="{id}" Type="Shape">"#)?;
                    let (a, b, c, d) = (
                        x / 96.,
                        (page.height - y) / 96.,
                        u / 96.,
                        (page.height - v) / 96.,
                    );
                    for (k, val) in [
                        ("PinX", a),
                        ("PinY", b),
                        ("LocPinX", 0.),
                        ("LocPinY", 0.),
                        ("Width", c - a),
                        ("Height", d - b),
                        ("BeginX", a),
                        ("BeginY", b),
                        ("EndX", c),
                        ("EndY", d),
                    ] {
                        cell(&mut out, k, val);
                    }
                    if e.layer != skip || !page.layers[skip].name.is_empty() {
                        cell(&mut out, "LayerMember", e.layer);
                    }
                    cell(&mut out, "FillPattern", 0);
                    line(
                        &mut out,
                        e.stroke.color,
                        e.stroke.width,
                        !e.stroke.dash.is_empty(),
                    );
                    for (k, arrow, kind, node, ix) in [
                        (
                            "Begin",
                            e.stroke.start_arrow,
                            e.stroke.start_kind,
                            e.from_node,
                            9,
                        ),
                        ("End", e.stroke.end_arrow, e.stroke.end_kind, e.to_node, 12),
                    ] {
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
                        if let Some((target, _)) = node {
                            write!(
                                glue,
                                r#"<Connect FromSheet="{id}" FromCell="{k}X" FromPart="{ix}" ToSheet="{target}" ToCell="PinX" ToPart="3"/>"#
                            )?;
                        }
                    }
                    geometry(
                        &mut out,
                        route
                            .iter()
                            .map(|(px, py)| ((px - x) / 96., (y - py) / 96.)),
                        true,
                    );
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
                }
                write!(out, "</Shapes><Connects>{glue}</Connects></PageContents>")?;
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
        if let Some(bytes) = original {
            let package = Package::open(bytes)?;
            let mut room = crate::MAX_DOCUMENT_BYTES;
            let mut rid = 3;
            let mut has_bin_default = false;
            for name in package
                .names()
                .filter(|name| passive(name) || crate::policy::is_visio_vba_part(name))
            {
                let bytes = package
                    .read(name, room)
                    .map_err(|_| anyhow::anyhow!("Visio part limit"))?;
                room = room.checked_sub(bytes.len()).context("Visio part limit")?;
                let lower = name.to_ascii_lowercase();
                if lower == "visio/vbaproject.bin" {
                    if !has_bin_default {
                        types.push_str(
                            r#"<Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/>"#,
                        );
                        has_bin_default = true;
                    }
                    let target = &name["visio/".len()..];
                    rel(
                        &mut doc,
                        rid,
                        "http://schemas.microsoft.com/office/2006/relationships/vbaProject",
                        target,
                    );
                    rid += 1;
                } else if lower == "visio/vbaprojectsignature.bin" {
                    write!(
                        types,
                        r#"<Override PartName="/{name}" ContentType="application/vnd.ms-office.vbaProjectSignature"/>"#
                    )?;
                } else if lower == "visio/vbadata.xml" {
                    write!(
                        types,
                        r#"<Override PartName="/{name}" ContentType="application/vnd.ms-office.vbaData+xml"/>"#
                    )?;
                } else if passive(name)
                    && let Some(target) = name.strip_prefix("visio/")
                {
                    write!(
                        types,
                        r#"<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#
                    )?;
                    rel(&mut doc, rid, &format!("{OFFICE}/theme"), target);
                    rid += 1;
                }
                part(&mut zip, name, bytes)?;
            }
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
fn passive(name: &str) -> bool {
    ["visio/theme/", "customXml/"].iter().any(|p| {
        name.strip_prefix(*p)
            .and_then(|s| s.strip_suffix(".xml"))
            .is_some_and(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
    })
}

fn original_visio_main_content_type(bytes: &[u8]) -> Option<&'static str> {
    let pkg = Package::open(bytes).ok()?;
    let has_vba = pkg.names().any(crate::policy::is_visio_vba_part);
    if let Ok(raw) = pkg.read("[Content_Types].xml", 512 * 1024)
        && let Ok(xml) = std::str::from_utf8(&raw)
        && let Ok(doc) = roxmltree::Document::parse(xml)
    {
        for node in doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "Override")
        {
            if node.attribute("PartName") == Some("/visio/document.xml")
                && let Some(ct) = node.attribute("ContentType")
            {
                return Some(match ct {
                    "application/vnd.ms-visio.drawing.macroEnabled.main+xml" => {
                        "application/vnd.ms-visio.drawing.macroEnabled.main+xml"
                    }
                    "application/vnd.ms-visio.stencil.macroEnabled.main+xml" => {
                        "application/vnd.ms-visio.stencil.macroEnabled.main+xml"
                    }
                    "application/vnd.ms-visio.template.macroEnabled.main+xml" => {
                        "application/vnd.ms-visio.template.macroEnabled.main+xml"
                    }
                    "application/vnd.ms-visio.stencil.main+xml" => {
                        "application/vnd.ms-visio.stencil.main+xml"
                    }
                    "application/vnd.ms-visio.template.main+xml" => {
                        "application/vnd.ms-visio.template.main+xml"
                    }
                    _ if has_vba => "application/vnd.ms-visio.drawing.macroEnabled.main+xml",
                    _ => "application/vnd.ms-visio.drawing.main+xml",
                });
            }
        }
    }
    has_vba.then_some("application/vnd.ms-visio.drawing.macroEnabled.main+xml")
}

impl DiagramSession {
    /// Count source constructs before replacing their evaluated appearance.
    pub fn visio_losses(&self, original: Option<&[u8]>, unshown: usize, rtl: bool) -> String {
        let mut counts = [0usize; 8];
        counts[0] = unshown;
        if let Some(bytes) = original
            && let Ok(pkg) = Package::open(bytes)
        {
            let mut room = crate::MAX_DOCUMENT_BYTES;
            for name in pkg.names().filter(|s| {
                s.ends_with(".xml") && !passive(s) && !crate::policy::is_visio_vba_part(s)
            }) {
                let Ok(xml) = pkg.read(name, room) else {
                    counts[1] += 1;
                    continue;
                };
                room = room.saturating_sub(xml.len());
                let Some(doc) = std::str::from_utf8(&xml)
                    .ok()
                    .and_then(|s| roxmltree::Document::parse(s).ok())
                else {
                    counts[1] += 1;
                    continue;
                };
                for n in doc.descendants().filter(|n| n.is_element()) {
                    if let Some(f) = n.attribute("F")
                        && !f.is_empty()
                        && f != "Inh"
                    {
                        counts[2] += 1;
                    }
                    if n.attribute("V") == Some("Themed")
                        || n.attribute("N")
                            .is_some_and(|s| s.starts_with("Shdw") || s.starts_with("Glow"))
                    {
                        counts[3] += 1;
                    }
                    if n.has_tag_name("Shape") && n.has_attribute("Master") {
                        counts[4] += 1;
                    }
                    if n.has_tag_name("Section")
                        && !matches!(
                            n.attribute("N"),
                            Some(
                                "Layer"
                                    | "Geometry"
                                    | "Character"
                                    | "Paragraph"
                                    | "Hyperlink"
                                    | "Property"
                            )
                        )
                    {
                        counts[1] += 1;
                    }
                }
            }
        }
        for page in self.pages() {
            for n in &page.nodes {
                if n.art.is_some()
                    || n.cloud_style.is_some()
                    || n.frame.is_some()
                    || n.source_style.has_effects()
                    || matches!(n.kind, NodeKind::Cylinder | NodeKind::RoundedRect)
                    || n.data
                        .as_deref()
                        .is_some_and(|d| d.value("visioFallback").is_some())
                {
                    counts[5] += 1;
                }
                if n.html_label.is_some() || n.lost_formatting {
                    counts[6] += 1;
                }
            }
            for e in &page.edges {
                counts[7] += e.labels.len();
                if e.html_label.is_some() || e.lost_formatting {
                    counts[6] += 1;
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
                "صيغ ستصبح قيماً ثابتة",
                "تأثيرات وسمات ستُبسّط",
                "ارتباطات بالقوالب ستُفصل",
                "أشكال ستُبسّط أو تتحول إلى صور",
                "تسميات سيفقد نصها بعض التنسيق",
                "تسميات إضافية ستُحذف",
            ]
        } else {
            [
                "Unshown parts omitted",
                "Metadata or sections omitted",
                "Formulas saved as values",
                "Theme or effect cells simplified",
                "Master references detached",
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
