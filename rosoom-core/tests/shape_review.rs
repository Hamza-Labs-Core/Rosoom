// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    edit::{DiagramSession, Layer},
    shapes::LIBRARY,
    write::{write_drawio, write_svg},
};
fn open(style: &str) -> DiagramSession {
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0" locked="1"/><mxCell id="v" style="{style}" vertex="1" parent="1"><mxGeometry x="20" y="200" width="120" height="80" as="geometry"/></mxCell></root></mxGraphModel>"#
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    s.change_layer(
        0,
        0,
        Layer {
            name: "Layer".into(),
            hidden: false,
            locked: false,
        },
    )
    .unwrap();
    s
}
#[test]
fn all_catalog_outlines_export() {
    for e in LIBRARY {
        let s = open(&format!("shape={};", e.key));
        let svg = write_svg(&s, 0).unwrap();
        assert!(
            svg.contains("<path ") || svg.contains("<polygon "),
            "{}",
            e.key
        );
        roxmltree::Document::parse(&svg).unwrap();
    }
}
#[test]
fn explicit_opaque_fill_and_unlocked_attribute_survive() {
    let mut s = open("rounded=1;opacity=50;fillColor=#ff0000;");
    let id = s.pages()[0].nodes[0].id;
    s.set_node_style(0, id, Some(Some([0, 255, 0, 255])), None, None)
        .unwrap();
    let r = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    assert!(!r.pages()[0].layers[0].locked);
    assert_eq!(r.pages()[0].nodes[0].fill, Some([0, 255, 0, 255]));
    assert_eq!(r.pages()[0].nodes[0].stroke[3], 128);
}
#[test]
fn bounded_handles_and_flipped_lane() {
    let mut s = open("shape=parallelogram;");
    let id = s.pages()[0].nodes[0].id;
    s.set_shape_handle(0, id, "size", 50000.).unwrap();
    assert!(write_drawio(&s).unwrap().contains("size=0.5;"));
    let mut s = open("swimlane;flipV=1;startSize=30;");
    let id = s.pages()[0].nodes[0].id;
    s.move_shape_handle(0, id, "startSize", (60., 260.))
        .unwrap();
    assert!(s.pages()[0].nodes[0].source_style.contains("startSize=20;"));
}

#[test]
fn replay_node_changes_across_structure_and_revision_boundaries() {
    let mut s = open("shape=note;");
    let id = s.pages()[0].nodes[0].id;
    let start = s.pages().to_vec();
    s.set_node_label(0, id, "Edited", Some(true)).unwrap();
    s.move_node(0, id, 10., 20.).unwrap();
    let moved = s.pages().to_vec();
    s.delete_node(0, id).unwrap();
    assert!(s.pages()[0].nodes.is_empty());
    assert!(s.undo());
    assert_eq!(s.pages(), moved);
    assert!(s.undo() && s.undo());
    assert_eq!(s.pages(), start);
    assert!(s.redo() && s.redo());
    assert_eq!(s.pages(), moved);
    assert!(s.redo() && s.undo());
    s.set_node_label(0, id, "New branch", None).unwrap();
    assert!(!s.can_redo());
    assert!(s.undo());
    assert_eq!(s.pages(), moved);
}
