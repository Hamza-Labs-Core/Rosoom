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
                let (b, png) = paint(&part, shape.bounds)?;
                write!(out, "<object id=\"s{i}\"")?;
                for (key, value) in &shape.data.entries {
                    attr(&mut out, key, value);
                }
                comments(&mut out, notes.remove(&Some(i)).unwrap_or_default())?;
                write!(
                    out,
                    "><mxCell vertex=\"1\" parent=\"{}\" style=\"html=0;fillColor=none;strokeColor=none;",
                    shape.layer + 1
                )?;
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
        session.mark_unsaved();
        Ok(session)
    }
}
