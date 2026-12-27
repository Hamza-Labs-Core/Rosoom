// SPDX-License-Identifier: MPL-2.0
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::DeflateDecoder;
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Port},
    libraries::Books,
};
use std::io::Read;

#[test]
fn decode_as_drawio_and_paste_connected_shapes() -> Result<()> {
    let mut doc = DiagramSession::new_blank(900., 600.)?;
    let a = doc.add_node(0, NodeKind::Rectangle, Box2::new(10., 20., 90., 40.), "طلب")?;
    let b = doc.add_node(0, NodeKind::Ellipse, Box2::new(230., 20., 90., 40.), "قرار")?;
    doc.add_edge(0, (a, Port::East), (b, Port::West), false, "")?;
    let mut books = Books::default();
    books.add(0, "إجراء", doc.pages()[0].clipboard_xml(&[a, b], [])?)?;
    let bytes = books.export(0)?;

    // Decode independently of the library reader, in draw.io's wire order.
    let xml = roxmltree::Document::parse(std::str::from_utf8(&bytes)?)?;
    let root = xml.root_element();
    assert!(root.has_tag_name("mxlibrary"));
    let items: serde_json::Value = serde_json::from_str(root.text().unwrap())?;
    assert_eq!(items[0]["title"], "إجراء");
    let compressed = STANDARD.decode(items[0]["xml"].as_str().unwrap())?;
    let mut encoded = String::new();
    DeflateDecoder::new(compressed.as_slice()).read_to_string(&mut encoded)?;
    let model = percent_encoding::percent_decode_str(&encoded).decode_utf8()?;
    assert!(
        roxmltree::Document::parse(&model)?
            .root_element()
            .has_tag_name("mxGraphModel")
    );
    let source = DiagramSession::from_drawio(model.as_bytes())?;
    let ids = doc.paste_page(0, 0, &source.pages()[0], 0., 160.)?;
    assert_eq!(ids.len(), 2);
    assert!(!ids.contains(&a) && !ids.contains(&b));
    let page = &doc.pages()[0];
    assert_eq!(page.edges.len(), 2);
    let copy = &page.edges[1];
    assert!(ids.contains(&copy.from_node.unwrap().0));
    assert!(ids.contains(&copy.to_node.unwrap().0));
    assert!(doc.undo());
    assert_eq!(doc.pages()[0].nodes.len(), 2);
    assert_eq!(doc.pages()[0].edges.len(), 1);
    Ok(())
}
