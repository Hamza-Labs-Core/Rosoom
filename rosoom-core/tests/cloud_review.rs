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
    assert!(xml.contains("shape=image;aspect=fixed;image=data:image/svg+xml,"));
    assert!(xml.contains("rosoomSign=Database;"));
    assert!(!xml.contains("shape=mxgraph.rosoom."));
    let mut r = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let nodes = &r.pages()[0].nodes;
    assert_eq!(nodes[0].rotation_deg, 0.);
    assert_eq!(nodes[0].rtl, Some(false));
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
            .contains("shape=mxgraph.rosoom.Database;")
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
    // Bends drawn by hand stay when a shape moves, and so does the kind of line.
    let moved = &s.pages()[0].edges[i];
    assert_eq!(
        (&moved.waypoints, moved.orthogonal),
        (&edge.waypoints, edge.orthogonal)
    );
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

#[test]
fn release_license_matches_the_bundled_art() {
    let notice = include_str!("../../packaging/KUBERNETES-LICENSE.txt");
    assert!(
        notice
            .replace("\r\n", "\n")
            .ends_with(&include_str!("../../assets/kubernetes/LICENSE").replace("\r\n", "\n"))
    );
    assert!(
        include_str!("../../.github/workflows/release.yml")
            .contains("packaging/KUBERNETES-LICENSE.txt")
    );
    assert!(
        include_str!("../../rosoom-slint/src/editor.slint")
            .contains("text: root.kubernetes-license;")
    );
}

#[test]
fn resizing_cannot_turn_a_child_into_its_own_ancestor() {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    let outer = s
        .add_frame(0, Box2::new(0., 0., 400., 400.), "Region")
        .unwrap();
    s.add_frame(0, Box2::new(50., 50., 300., 300.), "Cluster")
        .unwrap();
    s.resize_node(0, outer, Box2::new(60., 60., 100., 100.))
        .unwrap();
    s.move_node(0, outer, 1., 0.).unwrap();
    assert_eq!(s.pages()[0].nodes[0].group_id, None);
    let saved = write_drawio(&s).unwrap();
    DiagramSession::from_drawio(saved.as_bytes()).unwrap();
}

#[test]
fn folded_children_stay_attached() {
    let mut s = DiagramSession::new_blank(600., 400.).unwrap();
    let frame = s
        .add_frame(0, Box2::new(20., 20., 300., 250.), "Cluster")
        .unwrap();
    let c = s.drop_symbol(0, "Database", 60., 80., false).unwrap();
    let other = s.drop_symbol(0, "Storage", 410., 80., false).unwrap();
    s.fold_frame(0, frame, true).unwrap();
    s.move_node(0, c, 0., 0.).unwrap();
    s.align_nodes(0, &[c, other], AlignOp::Right).unwrap();
    assert_eq!(s.pages()[0].nodes[1].group_id, Some(frame));
    assert_eq!(s.pages()[0].nodes[1].bounds.x, 60.);
}
#[test]
fn source_cells_keep_markup_colours_and_unedited_styles() {
    let raw = r#"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="k1" value="&lt;b&gt;API &amp;lt;v2&amp;gt;&lt;/b&gt;" style="aspect=fixed;sketch=0;html=1;dashed=0;fillColor=#d93025;strokeColor=#111111;shape=mxgraph.kubernetes.icon;prIcon=pod;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="64" height="64" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(raw.as_bytes()).unwrap();
    let id = s.pages()[0].nodes[0].id;
    assert_eq!(s.pages()[0].nodes[0].label, "API <v2>");
    assert!(write_drawio(&s).unwrap().contains(raw));
    s.rotate_node(0, id, 45.).unwrap();
    let saved = write_drawio(&s).unwrap();
    assert!(saved.contains(raw));
    assert_eq!(
        DiagramSession::from_drawio(saved.as_bytes())
            .unwrap()
            .pages()[0]
            .nodes[0]
            .label,
        "API <v2>"
    );
    s.set_node_label(0, id, "API <v3>", None).unwrap();
    let saved = write_drawio(&s).unwrap();
    assert_eq!(
        DiagramSession::from_drawio(saved.as_bytes())
            .unwrap()
            .pages()[0]
            .nodes[0]
            .label,
        "API <v3>"
    );
}
#[test]
fn transparent_signs_retain_alpha_and_viewbox() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut s = DiagramSession::new_blank(400., 200.).unwrap();
    let id = s.drop_symbol(0, "Database", 40., 40., false).unwrap();
    s.set_node_style(0, id, None, Some([17, 34, 51, 128]), None)
        .unwrap();
    let xml = write_drawio(&s).unwrap();
    let data = xml
        .split_once("image=data:image/svg+xml,")
        .unwrap()
        .1
        .split(';')
        .next()
        .unwrap();
    let decoded = String::from_utf8(STANDARD.decode(data).unwrap()).unwrap();
    assert!(decoded.contains(r#"viewBox="0 0 24 24""#));
    assert!(decoded.contains(r#"stroke-opacity="0.5020""#));
}
#[test]
fn portable_styles_and_runtime_art() {
    use rosoom_core::cloud::Artwork;
    let get = |code: &str| RESOURCES.iter().find(|i| i.id.as_ref() == code).unwrap();
    let role = get("kubernetes.c-role");
    assert!(role.style.contains("rosoomKube=c-role;"));
    let vpa = get("kubernetes.vpa");
    assert!(vpa.style.contains("rosoomKube=vpa;"));
    let mut s = DiagramSession::new_blank(400., 200.).unwrap();
    s.drop_icon(0, 0, vpa, 10., 10., false).unwrap();
    let mut custom = role.clone();
    custom.style = "shape=ellipse;fillColor=#eeeeee;strokeColor=#333333;".into();
    custom.light=Artwork::Bytes(br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="8"/></svg>"#.as_slice().into());
    let id = s.drop_icon(0, 0, &custom, 100., 40., true).unwrap();
    s.rotate_node(0, id, 45.).unwrap();
    s.set_node_ink(0, id, [200, 10, 10, 255]).unwrap();
    let xml = write_drawio(&s).unwrap();
    for key in ["rotation=45;", "textDirection=rtl;", "fontColor=#c80a0a;"] {
        assert!(xml.contains(key));
    }
}

#[test]
fn cloud_frame_scales_only_its_own_layer() {
    let mut s = DiagramSession::new_blank(900., 700.).unwrap();
    s.change_layer(
        0,
        1,
        rosoom_core::edit::Layer {
            name: "Network".into(),
            hidden: false,
            locked: false,
        },
    )
    .unwrap();
    for layer in [0, 1] {
        s.insert_node(
            0,
            layer,
            NodeKind::Rectangle,
            Box2::new(60., 70., 40., 30.),
            "VM",
        )
        .unwrap();
    }
    let frame = s
        .insert_frame(0, 1, Box2::new(20., 20., 300., 200.), "VNet")
        .unwrap();
    s.resize_node(0, frame, Box2::new(30., 40., 600., 400.))
        .unwrap();
    let vm = |layer| {
        s.pages()[0]
            .nodes
            .iter()
            .find(|n| n.label == "VM" && n.layer == layer)
            .unwrap()
    };
    assert_eq!(vm(0).group_id, None);
    assert_eq!(vm(0).bounds.x, 60.);
    assert_eq!(vm(1).group_id, Some(frame));
    let b = vm(1).bounds;
    assert_eq!((b.x, b.y, b.w, b.h), (110., 140., 80., 60.));
    let saved = write_drawio(&s).unwrap();
    DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert!(s.undo());
    assert_eq!(s.pages()[0].nodes[1].bounds.w, 40.);
}
