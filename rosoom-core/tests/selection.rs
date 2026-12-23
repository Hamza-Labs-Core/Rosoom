// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Port},
    write::write_drawio,
};
#[test]
fn grouped_copy_paste_connectors_and_history() {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    let a = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(30., 40., 120., 72.),
            "طلب",
        )
        .unwrap();
    let b = s
        .add_node(
            0,
            NodeKind::Diamond,
            Box2::new(300., 40., 120., 72.),
            "Review",
        )
        .unwrap();
    let e = s
        .add_edge(0, (a, Port::East), (b, Port::West), true, "OK")
        .unwrap();
    s.toggle_dash(0, e).unwrap();
    let before = s.pages()[0].clone();
    let g = s.group_selection(0, &[a, b]).unwrap();
    assert_eq!(s.pages()[0].group_root(a), g);
    let xml = s.pages()[0].clipboard_xml(&[g], None).unwrap();
    assert!(xml.starts_with("<mxGraphModel"));
    let fragment = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(fragment.pages()[0].nodes.len(), 3);
    assert_eq!(fragment.pages()[0].edges.len(), 1);
    let mut reopened = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].selectable().len(), 1);
    let group = reopened.pages()[0].selectable()[0];
    let children = reopened.ungroup_selection(0, &[group]).unwrap();
    assert_eq!(children.len(), 2);
    let saved = write_drawio(&reopened).unwrap();
    let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(again.pages()[0].nodes.len(), 2);
    assert!(again.pages()[0].nodes.iter().all(|n| n.group_id.is_none()));
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
    let inserted = s.paste_page(0, 0, &fragment.pages()[0], 15., 100.).unwrap();
    assert_eq!(inserted.len(), 1);
    let page = &s.pages()[0];
    let pasted = page.edges.last().unwrap();
    assert_ne!(pasted.from_node.unwrap().0, a);
    assert_eq!(pasted.label, "OK");
    assert_eq!(pasted.stroke, page.edges[0].stroke);
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
    s.move_selection(0, &[a, b], 12., 19.).unwrap();
    assert_eq!(s.pages()[0].nodes[0].bounds.x, 42.);
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
    s.remove_selection(0, &[a, b]).unwrap();
    assert!(s.pages()[0].edges.is_empty());
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
}

#[test]
fn layers_and_attached_edges_survive_cross_file_transfer() {
    let mut s = DiagramSession::new_blank(640., 480.).unwrap();
    s.change_layer(
        0,
        1,
        rosoom_core::edit::Layer {
            name: "Review".into(),
            hidden: false,
            locked: false,
        },
    )
    .unwrap();
    let a = s
        .add_node(0, NodeKind::Ellipse, Box2::new(50., 50., 60., 60.), "A")
        .unwrap();
    let b = s
        .insert_node(0, 1, NodeKind::Diamond, Box2::new(250., 50., 60., 60.), "B")
        .unwrap();
    s.add_edge(0, (a, Port::East), (b, Port::West), true, "")
        .unwrap();
    let xml = s.pages()[0].clipboard_xml(&[a, b], None).unwrap();
    let clip = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let mut dest = DiagramSession::new_blank(640., 480.).unwrap();
    dest.add_page("Other", 640., 480.).unwrap();
    let ids = dest.paste_page(1, 0, &clip.pages()[0], 100., 40.).unwrap();
    let p = &dest.pages()[1];
    assert_ne!(p.nodes[0].layer, p.nodes[1].layer);
    assert_eq!(p.edges[0].to_node.unwrap().0, ids[1]);
    assert_eq!(p.nodes[0].bounds.x, 150.);
    assert!(dest.undo());
    assert_eq!(dest.pages()[1].layers.len(), 1);
    assert!(dest.pages()[1].nodes.is_empty());
}

#[test]
fn regrouping_inside_a_frame_keeps_coordinates_after_save() {
    let mut doc = DiagramSession::new_blank(900., 700.).unwrap();
    doc.add_frame(0, Box2::new(40., 70., 700., 500.), "Network")
        .unwrap();
    for x in [150., 350.] {
        doc.add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(x, 180., 120., 65.),
            "Node",
        )
        .unwrap();
    }
    let reopen = |doc: &DiagramSession| {
        DiagramSession::from_drawio(write_drawio(doc).unwrap().as_bytes()).unwrap()
    };
    let mut doc = reopen(&doc);
    let children = |doc: &DiagramSession| {
        doc.pages()[0]
            .nodes
            .iter()
            .filter(|n| n.label == "Node")
            .map(|n| n.id)
            .collect::<Vec<_>>()
    };
    let ids = children(&doc);
    doc.group_selection(0, &ids).unwrap();
    let mut grouped = reopen(&doc);
    let group = grouped.pages()[0]
        .nodes
        .iter()
        .find(|n| n.group)
        .unwrap()
        .id;
    grouped.ungroup_selection(0, &[group]).unwrap();
    for doc in [reopen(&doc), reopen(&grouped)] {
        let boxes: Vec<_> = doc.pages()[0]
            .nodes
            .iter()
            .filter(|n| n.label == "Node")
            .map(|n| (n.bounds.x, n.bounds.y))
            .collect();
        assert_eq!(boxes, [(150., 180.), (350., 180.)]);
    }
}
