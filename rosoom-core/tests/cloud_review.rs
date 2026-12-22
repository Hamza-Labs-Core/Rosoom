// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2, Item,
    cloud::{RESOURCES, SIGN_INK},
    edit::{AlignOp, DiagramSession, NodeKind, Port},
    parse,
    write::{write_drawio, write_svg},
};

#[test]
fn portable_and_editable() {
    let mut s = DiagramSession::new_blank(640., 400.).unwrap();
    let p = s.drop_icon(0, 0, &RESOURCES[0], 40., 40., true).unwrap();
    let d = s.drop_symbol(0, "Database", 200., 40., false).unwrap();
    s.rotate_node(0, p, 45.).unwrap();
    s.rotate_node(0, d, 30.).unwrap();
    s.set_node_ink(0, p, [200, 10, 10, 255]).unwrap();
    s.set_node_style(0, d, None, Some([17, 34, 51, 255]), None)
        .unwrap();
    let xml = write_drawio(&s).unwrap();
    assert!(xml.contains("shape=image;image=data:image/svg+xml,"));
    assert!(xml.contains("rosoomSign=Database;"));
    assert!(!xml.contains("shape=mxgraph.rosoom."));
    let mut r = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let nodes = &r.pages()[0].nodes;
    assert_eq!(nodes[0].rotation_deg, 45.);
    assert_eq!(nodes[0].rtl, Some(true));
    assert_eq!(nodes[0].text_color, [200, 10, 10, 255]);
    assert_eq!(nodes[0].font_size, 15.);
    assert_eq!(nodes[1].rotation_deg, 30.);
    assert_eq!(nodes[1].stroke, [17, 34, 51, 255]);
    r.set_node_style(0, nodes[1].id, None, Some(SIGN_INK), None)
        .unwrap();
    let xml = write_drawio(&r).unwrap();
    assert_eq!(xml.matches("strokeColor=").count(), 2);
    assert_eq!(
        DiagramSession::from_drawio(xml.as_bytes()).unwrap().pages()[0].nodes[1].stroke,
        SIGN_INK
    );
    assert!(write_svg(&r, 0).unwrap().contains("<path "));
}

#[test]
fn all_resources_export() {
    let s = DiagramSession::from_drawio(include_bytes!("../../docs/kubernetes-resources.drawio"))
        .unwrap();
    assert_eq!(s.pages()[0].nodes.len(), 31);
    let xml = write_drawio(&s).unwrap();
    assert!(xml.contains("prIcon=c_role;"));
    assert!(xml.contains("rosoomKube=vpa;"));
    assert!(xml.contains("fillColor=#326ce5;strokeColor=#ffffff;"));
    let svg = write_svg(&s, 0).unwrap();
    assert!(svg.len() > 32768);
    assert!(svg.matches("<path ").count() >= 31);
}

#[test]
fn move_bends_and_undo() {
    let mut s = DiagramSession::from_drawio(include_bytes!("../../docs/orders-en.drawio")).unwrap();
    assert!(!s.import_simplified());
    assert!(
        write_drawio(&s)
            .unwrap()
            .contains("verticalAlign=top;align=left")
    );
    let id = |label: &str| {
        s.pages()[0]
            .nodes
            .iter()
            .find(|n| n.label == label)
            .unwrap()
            .id
    };
    let cluster = id("Orders cluster");
    let edge = s.pages()[0]
        .edges
        .iter()
        .find(|e| {
            e.from_node.map(|x| x.0) == Some(id("Orders service"))
                && e.to_node.map(|x| x.0) == Some(id("Pod 01"))
        })
        .unwrap()
        .id;
    let before = s.resolve_edge_points(0, edge).unwrap();
    assert_eq!(before.len(), 4);
    s.move_node(0, cluster, 100., 50.).unwrap();
    let after = s.resolve_edge_points(0, edge).unwrap();
    for i in [1, 2] {
        assert_eq!(after[i], (before[i].0 + 100., before[i].1 + 50.));
    }
    assert!(s.undo());
    assert_eq!(before, s.resolve_edge_points(0, edge).unwrap());
}

#[test]
fn frame_hierarchy() {
    let mut s = DiagramSession::new_blank(1200., 800.).unwrap();
    let inner = s
        .add_frame(0, Box2::new(50., 50., 200., 200.), "Cluster")
        .unwrap();
    let outer = s
        .add_frame(0, Box2::new(0., 0., 500., 500.), "Region")
        .unwrap();
    let child = s.drop_symbol(0, "Database", 100., 100., false).unwrap();
    let node = |s: &DiagramSession, id| {
        s.pages()[0]
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .clone()
    };
    assert_eq!(node(&s, outer).group_id, None);
    assert_eq!(node(&s, inner).group_id, Some(outer));
    assert_eq!(node(&s, child).group_id, Some(inner));
    s.move_node(0, inner, 600., 0.).unwrap();
    assert_eq!(node(&s, inner).group_id, None);
    assert!(s.undo());
    let other = s
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(300., 300., 80., 40.),
            "ref",
        )
        .unwrap();
    s.align_nodes(0, &[inner, other], AlignOp::Right).unwrap();
    assert_eq!(node(&s, child).bounds.x, node(&s, inner).bounds.x + 50.);
    s.delete_node(0, inner).unwrap();
    assert_eq!(node(&s, child).group_id, Some(outer));
}

#[test]
fn fold_in_viewer() {
    let mut s = DiagramSession::new_blank(600., 400.).unwrap();
    let f = s
        .add_frame(0, Box2::new(20., 20., 300., 250.), "Cluster")
        .unwrap();
    let a = s.drop_symbol(0, "Database", 60., 80., false).unwrap();
    let b = s.drop_symbol(0, "Storage", 400., 80., false).unwrap();
    s.add_edge(0, (a, Port::East), (b, Port::West), false, "")
        .unwrap();
    s.bring_to_front(0, f).unwrap();
    s.fold_frame(0, f, true).unwrap();
    let xml = write_drawio(&s).unwrap();
    assert!(xml.contains("collapsed=\"1\""));
    assert!(xml.find("Cluster").unwrap() < xml.find("Database").unwrap());
    let doc = parse(xml.as_bytes()).unwrap();
    let items = &doc.pages[0].items;
    assert!(!items.iter().any(|i| matches!(i, Item::Connector { .. })));
    assert_eq!(
        items
            .iter()
            .filter(|i| matches!(i, Item::Group { .. }))
            .count(),
        1
    );
}

#[test]
fn dark_preview_and_old_signs() {
    let mut s = DiagramSession::new_blank(300., 200.).unwrap();
    s.drop_symbol(0, "Database", 40., 40., true).unwrap();
    let doc = s.to_document().unwrap();
    let Item::Group { items, .. } = &doc.pages[0].items[0] else {
        panic!()
    };
    let Item::Svg(tree) = &items[0] else { panic!() };
    let svg = tree.to_string(&Default::default());
    assert!(svg.contains("#28cfde") || svg.contains("rgb(40, 207, 222)"));
    let old=br#"<mxGraphModel pageWidth="300" pageHeight="200"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="shape=mxgraph.rosoom.Database;"><mxGeometry x="40" y="40" width="56" height="56" as="geometry"/></mxCell></root></mxGraphModel>"#;
    assert!(
        write_drawio(&DiagramSession::from_drawio(old).unwrap())
            .unwrap()
            .contains("rosoomSign=Database;")
    );
}

#[test]
fn later_parent_and_reroute() {
    let mut s = DiagramSession::new_blank(600., 400.).unwrap();
    let f = s
        .add_frame(0, Box2::new(100., 100., 300., 200.), "Cluster")
        .unwrap();
    s.add_node(
        0,
        NodeKind::Rectangle,
        Box2::new(150., 150., 60., 40.),
        "box",
    )
    .unwrap();
    s.bring_to_front(0, f).unwrap();
    let mut xml = write_drawio(&s).unwrap();
    let start = xml.find("<mxCell id=\"n").unwrap();
    let middle = xml[start..].find("</mxCell>").unwrap() + start + 9;
    let end = xml[middle..].find("</mxCell>").unwrap() + middle + 9;
    xml.replace_range(
        start..end,
        &format!("{}{}", &xml[middle..end], &xml[start..middle]),
    );
    let doc = parse(xml.as_bytes()).unwrap();
    assert!(doc.pages[0].items.iter().any(
        |i| matches!(i,Item::Text(t) if t.text=="box" && t.bounds.x==150. && t.bounds.y==150.)
    ));
    let mut s = DiagramSession::from_drawio(include_bytes!("../../docs/orders-en.drawio")).unwrap();
    let i = s.pages()[0]
        .edges
        .iter()
        .position(|e| !e.waypoints.is_empty())
        .unwrap();
    let edge = s.pages()[0].edges[i].clone();
    s.move_node(0, edge.from_node.unwrap().0, 10., 10.).unwrap();
    assert!(s.pages()[0].edges[i].waypoints.is_empty() && s.pages()[0].edges[i].orthogonal);
    assert!(s.undo());
    assert_eq!(edge, s.pages()[0].edges[i]);
}

#[test]
fn resource_uses_active_layer() {
    let mut s = DiagramSession::new_blank(600., 400.).unwrap();
    s.change_layer(
        0,
        1,
        rosoom_core::edit::Layer {
            name: "Services".into(),
            hidden: false,
            locked: false,
        },
    )
    .unwrap();
    s.add_frame(0, Box2::new(10., 10., 400., 300.), "Other layer")
        .unwrap();
    s.drop_icon(0, 1, &RESOURCES[0], 40., 40., false).unwrap();
    let xml = write_drawio(&s).unwrap();
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let n = &session.pages()[0].nodes[1];
    assert_eq!(n.layer, 1);
    assert_eq!(n.group_id, None);
}
