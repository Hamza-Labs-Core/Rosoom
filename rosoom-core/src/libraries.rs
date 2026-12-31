// SPDX-License-Identifier: MPL-2.0
//! Personal draw.io libraries. Index zero is always the scratch pad.
use crate::{
    MAX_DOCUMENT_BYTES,
    edit::DiagramSession,
    photo::{Draw, Photo},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

/// The most entries in one library, so that a whole stencil fits in it.
const MAX_ENTRIES: usize = crate::MAX_STENCIL_MASTERS;

#[derive(Clone)]
pub struct Books(Vec<(String, Vec<Value>)>);
impl Default for Books {
    fn default() -> Self {
        Self(vec![Default::default()])
    }
}

fn validate(items: &[Value]) -> Result<()> {
    ensure!(items.len() <= MAX_ENTRIES, "too many entries");
    for item in items {
        ensure!(
            item["xml"].as_str().is_some_and(|s| !s.is_empty())
                || item["data"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("data:image/")),
            "expected a graph or embedded picture"
        );
    }
    Ok(())
}

impl Books {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= MAX_DOCUMENT_BYTES, "library size");
        let books = Self(serde_json::from_slice(bytes)?);
        ensure!(
            books.0.first().is_some_and(|v| v.0.is_empty()),
            "missing scratch pad"
        );
        for (_, items) in &books.0 {
            validate(items)?;
        }
        Ok(books)
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec(&self.0)?;
        ensure!(bytes.len() <= MAX_DOCUMENT_BYTES, "library size");
        Ok(bytes)
    }
    pub fn count(&self) -> usize {
        self.0.len()
    }
    pub fn name(&self, i: usize) -> &str {
        &self.0[i].0
    }
    pub fn title(&self, i: usize, j: usize) -> &str {
        self.0[i].1[j]["title"].as_str().unwrap_or_default()
    }
    pub fn matches(&self, i: usize, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        (0..self.0[i].1.len())
            .filter(|&j| self.title(i, j).to_lowercase().contains(&query))
            .collect()
    }
    pub fn create(&mut self, name: &str) -> Result<()> {
        ensure!(!name.trim().is_empty(), "empty library name");
        self.0.push((name.trim().into(), vec![]));
        Ok(())
    }
    pub fn rename(&mut self, i: usize, name: &str) -> Result<()> {
        ensure!(i > 0 && !name.trim().is_empty(), "invalid name");
        self.0[i].0 = name.trim().into();
        Ok(())
    }
    pub fn reorder(&mut self, i: usize, to: usize) -> Result<()> {
        ensure!(i > 0 && to > 0 && to < self.count(), "fixed scratch pad");
        self.0.swap(i, to);
        Ok(())
    }
    pub fn delete(&mut self, i: usize) -> Result<()> {
        ensure!(i > 0, "fixed scratch pad");
        self.0.remove(i);
        Ok(())
    }
    pub fn remove(&mut self, i: usize, j: usize) {
        self.0[i].1.remove(j);
    }
    pub fn import(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        ensure!(bytes.len() <= MAX_DOCUMENT_BYTES, "library size");
        let doc = roxmltree::Document::parse_with_options(
            std::str::from_utf8(bytes)?,
            roxmltree::ParsingOptions {
                nodes_limit: 16,
                ..Default::default()
            },
        )?;
        let root = doc.root_element();
        ensure!(
            root.has_tag_name("mxlibrary") && !root.children().any(|n| n.is_element()),
            "expected mxlibrary"
        );
        let items: Vec<Value> = serde_json::from_str(root.text().context("missing entries")?)?;
        validate(&items)?;
        self.create(name)?;
        self.0.last_mut().unwrap().1 = items;
        Ok(())
    }
    pub fn export(&self, i: usize) -> Result<Vec<u8>> {
        let json = serde_json::to_string(&self.0[i].1)?
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let data = format!("<mxlibrary>{json}</mxlibrary>");
        ensure!(data.len() <= MAX_DOCUMENT_BYTES, "library size");
        Ok(data.into_bytes())
    }
    pub fn add(&mut self, i: usize, title: &str, xml: String) -> Result<()> {
        let items = &mut self.0[i].1;
        ensure!(items.len() < MAX_ENTRIES, "library full");
        let doc = DiagramSession::from_drawio(xml.as_bytes())?;
        let page = &doc.pages()[0];
        let (w, h) = page
            .selection_bounds(&page.nodes.iter().map(|n| n.id).collect::<Vec<_>>())
            .map_or((80., 80.), |b| (b.w.max(1.), b.h.max(1.)));
        let mut diagram = format!("<diagram>{xml}</diagram>");
        crate::write::compress_page(&mut diagram)?;
        let encoded = &diagram["<diagram>".len()..diagram.len() - "</diagram>".len()];
        items.push(json!({"title":title,"w":w,"h":h,"aspect":"fixed","xml":encoded}));
        Ok(())
    }
    pub fn document(&self, i: usize, j: usize, draw: Draw<'_>) -> Result<DiagramSession> {
        let item = &self.0[i].1[j];
        if let Some(xml) = item["xml"].as_str() {
            if xml.trim_start().starts_with("<mxGraphModel") {
                return DiagramSession::from_drawio(xml.as_bytes());
            }
            ensure!(
                xml.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=\r\n".contains(&b)),
                "invalid compressed graph"
            );
            return DiagramSession::from_drawio(
                format!("<mxfile><diagram>{xml}</diagram></mxfile>").as_bytes(),
            );
        }
        let (mime, data) = item["data"]
            .as_str()
            .and_then(|s| s.split_once(','))
            .context("missing picture")?;
        ensure!(mime.starts_with("data:image/"), "embedded images only");
        let bytes = if data.starts_with(['%', '<']) {
            percent_encoding::percent_decode_str(data).collect()
        } else {
            STANDARD.decode(data)?
        };
        Photo::read(&bytes, draw)?.document()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exchange() -> Result<()> {
        let mut books = Books::default();
        books.add(0,"قسم & <أ>",r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1"><mxGeometry width="80" height="40" as="geometry"/></mxCell></root></mxGraphModel>"#.into())?;
        let bytes = books.export(0)?;
        let mut other = Books::default();
        other.import("شركات", &bytes)?;
        assert_eq!(other.matches(1, "قسم"), [0]);
        assert_eq!(
            other.document(1, 0, &|_, _, _| None)?.pages()[0]
                .nodes
                .len(),
            1
        );
        assert_eq!(other.export(1)?, bytes);
        assert_eq!(Books::read(&other.encode()?)?.name(1), "شركات");
        Ok(())
    }
    #[test]
    fn imported_metadata_survives_and_scratch_is_fixed() -> Result<()> {
        let mut books = Books::default();
        let data = r#"<mxlibrary>[{"title":"A &amp; B","xml":"&lt;mxGraphModel&gt;&lt;root&gt;&lt;mxCell id='0'/&gt;&lt;mxCell id='1' parent='0'/&gt;&lt;/root&gt;&lt;/mxGraphModel&gt;","w":90,"h":20,"custom":true}]</mxlibrary>"#;
        books.import("work", data.as_bytes())?;
        assert_eq!(books.matches(1, "a & b"), [0]);
        assert!(String::from_utf8(books.export(1)?)?.contains(r#""custom":true"#));
        assert!(books.rename(0, "other").is_err());
        assert!(books.delete(0).is_err());
        assert!(books.reorder(1, 0).is_err());
        books.document(1, 0, &|_, _, _| None)?;
        Ok(())
    }
    #[test]
    fn reject_invalid_without_replacing() {
        let mut books = Books::default();
        for bytes in [
            "<mxfile/>",
            "<mxlibrary>[{}]</mxlibrary>",
            "<mxlibrary>[</mxlibrary>",
        ] {
            assert!(books.import("bad", bytes.as_bytes()).is_err());
        }
        assert_eq!(books.count(), 1);
        assert!(Books::read(b"[]").is_err());
    }
}
