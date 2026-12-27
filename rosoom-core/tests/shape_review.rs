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

#[test]
fn poster_handles_change_the_outline_and_survive_history_and_drawio() {
    use rosoom_core::shapes::{geometry, handles};
    for (key, group) in [
        ("singleArrow", "Arrows"),
        ("doubleArrow", "Arrows"),
        ("mxgraph.arrows2.arrow", "Arrows"),
        ("mxgraph.arrows2.twoWayArrow", "Arrows"),
        ("mxgraph.arrows2.stylisedArrow", "Arrows"),
        ("mxgraph.arrows2.sharpArrow", "Arrows"),
        ("mxgraph.infographic.barCallout", "Infographics"),
        ("step", "Infographics"),
        ("mxgraph.infographic.ribbonSimple", "Infographics"),
        ("mxgraph.infographic.flag", "Infographics"),
        ("corner", "Advanced"),
        ("tee", "Advanced"),
        ("cross", "Advanced"),
    ] {
        assert!(LIBRARY.iter().any(|e| e.key == key && e.group == group));
        assert!(!handles(key).is_empty());
        for &name in handles(key) {
            let mut s = open(&format!("shape={key};custom=keep;flipH=1;"));
            let n = &s.pages()[0].nodes[0];
            let (id, b) = (n.id, n.bounds);
            let before = geometry(&n.source_style, b).unwrap();
            s.set_shape_handle(0, id, name, 0.37).unwrap();
            let after = geometry(&s.pages()[0].nodes[0].source_style, b).unwrap();
            assert_ne!(before, after, "{key} {name}");
            assert!(s.undo());
            assert_eq!(
                before,
                geometry(&s.pages()[0].nodes[0].source_style, b).unwrap()
            );
            assert!(s.redo());
            let xml = write_drawio(&s).unwrap();
            assert!(xml.contains("custom=keep;") && xml.contains(&format!("{name}=0.37;")));
            let again = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            let n = &again.pages()[0].nodes[0];
            assert_eq!(n.bounds, b);
            assert_eq!(after, geometry(&n.source_style, b).unwrap());
        }
    }
}
#[test]
fn mirrored_head_and_fixed_signs() {
    let mut s = open("shape=singleArrow;flipH=1;");
    let id = s.pages()[0].nodes[0].id;
    s.move_shape_handle(0, id, "arrowSize", (50., 230.))
        .unwrap();
    assert!(write_drawio(&s).unwrap().contains("arrowSize=0.25;"));
    assert!(
        LIBRARY
            .iter()
            .any(|e| e.group == "Signs" && e.key == "mxgraph.signs.safety.no_entry")
    );
}

#[test]
fn mockups_keep_editable_labels_and_mirrored_paths() {
    use rosoom_core::{
        Box2,
        edit::DiagramSession,
        panel::{Row, search, size},
        shapes::{entry, geometry},
        write::{write_drawio, write_svg},
    };
    for (rtl, query) in [(false, "Mockups"), (true, "نماذج الواجهات")] {
        let rows = search(query, Some("Mockups"), &[], &[]);
        assert_eq!(rows.len(), 10);
        for row in rows {
            let Row::Shape(e) = row else { panic!() };
            let (w, h) = size(e.key).unwrap();
            let b = Box2::new(30., 40., w, h);
            let mut doc = DiagramSession::new_blank(800., 800.).unwrap();
            let id = doc.insert_mockup(0, 0, e.key, b, rtl).unwrap();
            let label = if rtl { "حفظ" } else { "Save" };
            doc.set_node_label(0, id, label, Some(rtl)).unwrap();
            let xml = write_drawio(&doc).unwrap();
            assert!(xml.contains("shape=stencil("));
            let opened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            let n = &opened.pages()[0].nodes[0];
            assert_eq!(n.label, label);
            assert_eq!(entry(&n.source_style).unwrap().key, e.key);
            assert_eq!(n.source_style.contains("flipH=1"), rtl);
            let geo = geometry(&n.source_style, b).unwrap();
            assert_eq!(geo.layers.len(), 2);
            assert_eq!(
                geo,
                geometry(&doc.pages()[0].nodes[0].source_style, b).unwrap()
            );
            if rtl {
                assert_ne!(geo.layers, geometry(e.key, b).unwrap().layers);
            }
            let svg = write_svg(&opened, 0).unwrap();
            assert!(svg.matches("<path ").count() >= 2);
        }
    }
}
