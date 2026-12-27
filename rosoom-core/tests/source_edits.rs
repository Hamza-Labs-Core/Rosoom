use rosoom_core::{
    Box2,
    cloud::{Artwork, Icon},
    edit::{AlignOp, DiagramSession, NodeKind},
    write::write_drawio,
};
#[test]
fn appending_a_shape_keeps_edge_labels_in_their_original_slots() -> anyhow::Result<()> {
    let source = include_str!("../../tests/drawio-compare/fixtures/05-edge-labels.drawio");
    let mut session = DiagramSession::from_drawio(source.as_bytes())?;
    session.add_node(
        0,
        NodeKind::Rectangle,
        Box2::new(900., 10., 60., 30.),
        "New",
    )?;
    let saved = write_drawio(&session)?;
    let original_cells = source
        .split_once("<root>")
        .unwrap()
        .1
        .split_once("</root>")
        .unwrap()
        .0;
    assert!(saved.contains(original_cells.trim()), "{saved}");
    Ok(())
}

#[test]
fn zorder_round_trip() {
    let raw = r#"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="First" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="80" height="50" as="geometry"/></mxCell><mxCell id="b" value="Second" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="60" y="50" width="80" height="50" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(raw.as_bytes()).unwrap();
    let a_id = s.pages()[0].nodes[0].id;
    s.bring_to_front(0, a_id).unwrap();
    assert_eq!(
        s.pages()[0].nodes[1].label,
        "First",
        "in-memory z-order updated"
    );
    let saved = write_drawio(&s).unwrap();
    let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(
        reopened.pages()[0].nodes[0].label,
        "Second",
        "z-order edit was silently lost on save: {saved}"
    );
    assert_eq!(reopened.pages()[0].nodes[1].label, "First");
}

#[test]
fn nonframe_offset_deletion_and_undo() {
    let group_xml = r#"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="g" value="" style="group" vertex="1" parent="1"><mxGeometry x="100" y="100" width="200" height="200" as="geometry"/></mxCell><mxCell id="k1" value="Pod" style="shape=mxgraph.kubernetes.icon2;prIcon=pod;fillColor=#326ce5;strokeColor=#ffffff;html=0;" vertex="1" parent="g"><mxGeometry x="20" y="30" width="64" height="64" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(group_xml.as_bytes()).unwrap();
    fn pod(session: &DiagramSession) -> &rosoom_core::edit::DiagramNode {
        session.pages()[0]
            .nodes
            .iter()
            .find(|n| n.label == "Pod")
            .unwrap()
    }
    assert!(s.pages()[0].nodes.iter().any(|n| n.group));
    let id = pod(&s).id;
    assert_eq!(pod(&s).bounds.x, 120.0);
    s.move_node(0, id, 10.0, 0.0).unwrap();
    assert_eq!(pod(&s).bounds.x, 130.0);
    let saved = write_drawio(&s).unwrap();
    let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(pod(&reopened).bounds.x, 130.0, "child moved twice: {saved}");

    let container_xml = r#"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="c1" value="VPC" style="rounded=1;container=1;html=0;" vertex="1" parent="1"><mxGeometry x="100" y="100" width="200" height="200" as="geometry"/></mxCell><mxCell id="k1" value="Pod" style="shape=mxgraph.kubernetes.icon2;prIcon=pod;fillColor=#326ce5;strokeColor=#ffffff;html=0;" vertex="1" parent="c1"><mxGeometry x="20" y="30" width="64" height="64" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let mut s2 = DiagramSession::from_drawio(container_xml.as_bytes()).unwrap();
    let c1_id = s2.pages()[0].nodes[0].id;
    s2.delete_node(0, c1_id).unwrap();
    let saved2 = write_drawio(&s2).unwrap();
    assert!(s2.pages()[0].nodes.is_empty());
    assert!(
        DiagramSession::from_drawio(saved2.as_bytes())
            .unwrap()
            .pages()[0]
            .nodes
            .is_empty()
    );
    s2.undo();
    assert!(write_drawio(&s2).unwrap().contains(container_xml));
}

#[test]
fn new_frame_precedes_existing_child() {
    let raw = r#"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="u" value="Pod" style="shape=mxgraph.kubernetes.icon2;prIcon=pod;fillColor=#326ce5;strokeColor=#ffffff;html=0;" vertex="1" parent="1"><mxGeometry x="100" y="100" width="64" height="64" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(raw.as_bytes()).unwrap();
    s.add_frame(0, Box2::new(50., 50., 200., 200.), "Cluster")
        .unwrap();
    let saved = write_drawio(&s).unwrap();
    assert!(
        saved.find("value=\"Pod\"").unwrap() > saved.find("value=\"Cluster\"").unwrap(),
        "child before parent: {saved}"
    );
}

#[test]
fn bare_shape_first() {
    let custom = Icon {
        set: "custom".into(),
        id: "custom.oval".into(),
        en: "Oval".into(),
        ar: "بيضاوي".into(),
        style: "ellipse;fillColor=#eeeeee;strokeColor=#333333;".into(),
        keywords: "oval".into(),
        size: (64, 64),
        drawio: vec![],
        light: Artwork::Bytes(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><circle cx="12" cy="12" r="8"/></svg>"#
                .as_slice()
                .into(),
        ),
        dark: None,
    };
    let mut s = DiagramSession::new_blank(400., 200.).unwrap();
    s.drop_icon(0, 0, &custom, 40., 40., false).unwrap();
    let xml = write_drawio(&s).unwrap();
    assert!(
        xml.contains("style=\"ellipse;html=0;"),
        "expected ellipse first: {xml}"
    );
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(
        reopened.pages()[0].nodes[0].kind,
        NodeKind::Ellipse,
        "bare ellipse token no longer recognized!"
    );
}

#[test]
fn align_ignores_hidden_children() {
    let mut s = DiagramSession::new_blank(600., 400.).unwrap();
    let f = s
        .add_frame(0, Box2::new(20., 20., 300., 250.), "Cluster")
        .unwrap();
    let c = s.drop_symbol(0, "Database", 60., 80., false).unwrap();
    let other = s.drop_symbol(0, "Storage", 410., 80., false).unwrap();
    s.fold_frame(0, f, true).unwrap();
    s.align_nodes(0, &[c, other], AlignOp::Left).unwrap();
    assert_eq!(
        s.pages()[0]
            .nodes
            .iter()
            .find(|n| n.id == other)
            .unwrap()
            .bounds
            .x,
        410.0
    );
}
#[test]
fn inline_graph_keeps_its_surrounding_whitespace_after_edit() {
    let before = "\r\n  <!-- before -->\r\n\t    ";
    let after = "\n\t<!-- after -->\n  ";
    let xml = format!(
        r#"<mxfile><diagram id="p" name="Page">{before}<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="v" parent="1" vertex="1" value="Box"><mxGeometry x="30" y="40" width="50" height="60" as="geometry"/></mxCell></root></mxGraphModel>{after}</diagram></mxfile>"#
    );
    let mut session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = session.pages()[0].nodes[0].id;
    session.move_node(0, id, 5., 0.).unwrap();
    let saved = write_drawio(&session).unwrap();
    assert!(saved.contains(&format!(">{before}<mxGraphModel")));
    assert!(saved.contains(&format!("</mxGraphModel>{after}</diagram>")));
    let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].nodes[0].bounds.x, 35.);
    assert_eq!(write_drawio(&reopened).unwrap(), saved);
}

#[test]
fn nested_frame_resize_preserves_fractional_offsets_exactly() {
    // Reduced from seed 7. Scaling the world x first used to give 231.24242
    // in the editor and 231.24243 after reading the parent-relative geometry.
    let mut s = DiagramSession::new_blank(720., 500.).unwrap();
    let outer = s
        .add_frame(0, Box2::new(25., 25., 495., 220.), "Outer")
        .unwrap();
    let inner = s
        .add_frame(0, Box2::new(28., 25., 492., 220.), "Inner")
        .unwrap();
    s.add_node(
        0,
        NodeKind::Rectangle,
        Box2::new(230., 80., 48., 40.),
        "Box",
    )
    .unwrap();
    assert_eq!(s.pages()[0].nodes.last().unwrap().group_id, Some(inner));
    s.resize_node(0, outer, Box2::new(25., 25., 498., 221.))
        .unwrap();
    let saved = write_drawio(&s).unwrap();
    let opened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    for n in &s.pages()[0].nodes {
        let other = opened.pages()[0]
            .nodes
            .iter()
            .find(|v| v.label == n.label)
            .unwrap();
        assert_eq!(n.bounds, other.bounds, "{}", n.label);
    }
    assert_eq!(write_drawio(&opened).unwrap(), saved);
}

#[test]
fn edits_preserve_geometry_hierarchy_and_untouched_cells() {
    let untouched = r#"<mxCell vertex="1" id="fixed" parent="1" value="Keep" style="rounded=0;html=0;custom=untouched;"><mxGeometry x="600" y="30" width="40" height="40" as="geometry"/></mxCell>"#;
    let mut xml = format!(
        r#"<mxGraphModel pageWidth="720" pageHeight="500"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{untouched}"#
    );
    for i in 0..5 {
        xml += &format!(
            r#"<mxCell id="v{i}" vertex="1" parent="1" value="Box{i}" style="rounded=0;html=0;"><mxGeometry x="{}" y="80" width="48" height="40" as="geometry"/></mxCell>"#,
            50 + i * 90
        );
    }
    xml += r#"<mxCell id="note" vertex="1" parent="1" value="&lt;b&gt;Review&lt;/b&gt; 123" style="shape=note;size=12;html=1;"><mxGeometry x="60" y="135" width="120" height="70" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let initial = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    for seed in 1..=300u32 {
        let mut rng = seed;
        let mut next = || {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            rng >> 8
        };
        let mut s = initial.clone();
        for step in 0..14 {
            let editable: Vec<_> = s.pages()[0]
                .nodes
                .iter()
                .filter(|n| n.label != "Keep")
                .collect();
            if editable.is_empty() {
                break;
            }
            let n = editable[next() as usize % editable.len()];
            let id = n.id;
            let b = n.bounds;
            match next() % 11 {
                0 => s
                    .move_node(0, id, (next() % 15) as f32 - 7., (next() % 9) as f32 - 4.)
                    .unwrap(),
                1 => s
                    .resize_node(0, id, Box2::new(b.x, b.y, b.w + 3., b.h + 1.))
                    .unwrap(),
                2 => s.bring_to_front(0, id).unwrap(),
                3 => s.send_to_back(0, id).unwrap(),
                4 => s.delete_node(0, id).unwrap(),
                5 => {
                    s.add_frame(
                        0,
                        Box2::new(20. + step as f32, 25., 500. - step as f32, 220.),
                        &format!("Frame{step}"),
                    )
                    .unwrap();
                }
                6 => {
                    s.add_node(
                        0,
                        NodeKind::Ellipse,
                        Box2::new(42., 50., 80., 48.),
                        format!("Oval{step}"),
                    )
                    .unwrap();
                }
                7 => s
                    .set_node_label(0, id, format!("طلب {step} & <review>"), Some(true))
                    .unwrap(),
                8 => {
                    use rosoom_core::layout::Layout;
                    let mut arranged = s.clone();
                    arranged
                        .auto_layout(
                            0,
                            [Layout::LeftToRight, Layout::RightToLeft, Layout::Tree]
                                [next() as usize % 3],
                        )
                        .unwrap();
                    let xml = write_drawio(&arranged).unwrap();
                    let opened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
                    let bounds = |d: &DiagramSession| {
                        let mut nodes: Vec<_> = d.pages()[0]
                            .nodes
                            .iter()
                            .map(|n| (n.label.clone(), n.bounds))
                            .collect();
                        nodes.sort_by(|a, b| a.0.cmp(&b.0));
                        nodes
                    };
                    assert_eq!(bounds(&arranged), bounds(&opened), "layout seed {seed}");
                }
                9 if n.source_style.contains("shape=note") => s
                    .set_shape_handle(0, id, "size", 4. + (next() % 24) as f32)
                    .unwrap(),
                _ => s
                    .set_node_label(0, id, format!("Edited{step}"), Some(false))
                    .unwrap(),
            }
        }
        let saved = write_drawio(&s).unwrap();
        assert!(saved.contains(untouched), "seed {seed}");
        let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        let snapshot = |doc: &DiagramSession| {
            let nodes = &doc.pages()[0].nodes;
            let mut rows: Vec<_> = nodes
                .iter()
                .map(|n| {
                    (
                        n.label.clone(),
                        n.html_label.clone(),
                        n.bounds,
                        n.frame,
                        n.group_id
                            .map(|id| nodes.iter().find(|p| p.id == id).unwrap().label.clone()),
                    )
                })
                .collect();
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            rows
        };
        assert_eq!(snapshot(&s), snapshot(&reopened), "seed {seed}");
        assert_eq!(write_drawio(&reopened).unwrap(), saved, "seed {seed}");
    }
}

#[test]
fn grouped_waypoints_and_detached_ends_keep_local_coordinates() {
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
    <mxCell id="c" parent="1" vertex="1" style="container=1;"><mxGeometry x="50" y="60" width="360" height="240" as="geometry"/></mxCell>
    <mxCell id="g" parent="c" vertex="1" style="group"><mxGeometry x="25" y="35" width="310" height="180" as="geometry"/></mxCell>
    <mxCell id="e" edge="1" parent="g"><mxGeometry relative="1" as="geometry"><mxPoint x="10" y="20" as="sourcePoint"/><mxPoint x="100" y="110" as="targetPoint"/><Array as="points"><mxPoint x="40" y="90"/></Array></mxGeometry></mxCell>
    </root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let parent = s.pages()[0].nodes[0].id;
    s.move_node(0, parent, 10., 12.).unwrap();
    let saved = write_drawio(&s).unwrap();
    let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    let edge = &reopened.pages()[0].edges[0];
    assert_eq!(edge.from_point, Some((95., 127.)));
    assert_eq!(edge.waypoints, [(125., 197.)]);
    assert_eq!(edge.to_point, Some((185., 217.)));
    s.delete_node(0, parent).unwrap();
    let saved = write_drawio(&s).unwrap();
    assert!(!saved.contains("style=\"group\""));
    assert!(
        DiagramSession::from_drawio(saved.as_bytes())
            .unwrap()
            .pages()[0]
            .edges
            .is_empty()
    );
    assert!(s.undo());
    assert_eq!(s.pages()[0].edges[0].waypoints, edge.waypoints);
}

#[test]
fn grouped_detached_edge_without_geometry() {
    let no_geom_xml = r#"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="g" value="" style="group" vertex="1" parent="1"><mxGeometry x="100" y="100" width="300" height="200" as="geometry"/></mxCell>
      <mxCell id="a" value="A" style="rounded=0;html=0;" vertex="1" parent="g"><mxGeometry x="10" y="10" width="60" height="40" as="geometry"/></mxCell>
      <mxCell id="b" value="B" style="rounded=0;html=0;" vertex="1" parent="g"><mxGeometry x="150" y="100" width="60" height="40" as="geometry"/></mxCell>
      <mxCell id="e" edge="1" parent="g" source="a" target="b" style="html=0;"/>
    </root></mxGraphModel>"#;
    let mut s2 = DiagramSession::from_drawio(no_geom_xml.as_bytes()).unwrap();
    let a2 = s2.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "A")
        .unwrap()
        .id;
    s2.delete_node(0, a2).unwrap();
    let expected_from2 = s2.pages()[0].edges[0].from_point.unwrap();
    let saved2 = write_drawio(&s2).unwrap();
    let reopened2 = DiagramSession::from_drawio(saved2.as_bytes()).unwrap();
    assert_eq!(
        reopened2.pages()[0].edges[0].from_point,
        Some(expected_from2),
        "edge without <mxGeometry> inside group double-shifted sourcePoint: {saved2}"
    );
}

#[test]
fn detached_endpoint_cannot_move_past_coordinate_limit() {
    let raw = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
    <mxCell id="c" vertex="1" parent="1" style="container=1;"><mxGeometry x="20" y="10" width="100" height="100" as="geometry"/></mxCell>
    <mxCell id="e" edge="1" parent="c"><mxGeometry relative="1" as="geometry"><mxPoint x="49979" y="20" as="sourcePoint"/><mxPoint x="100" y="110" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(raw.as_bytes()).unwrap();
    let id = s.pages()[0].nodes[0].id;
    assert!(s.move_node(0, id, 5., 0.).is_err());
    assert!(!s.can_undo());
    assert!(write_drawio(&s).unwrap().contains(raw));
}

#[test]
fn reorder_after_reparent_or_wrap() -> anyhow::Result<()> {
    fn order(s: &DiagramSession) -> String {
        s.pages()[0]
            .nodes
            .iter()
            .map(|n| n.label.as_str())
            .collect()
    }
    for wrap in [false, true] {
        let mut s = DiagramSession::new_blank(800., 600.)?;
        let shape = |x| Box2::new(x, 90., 100., 60.);
        let frame = Box2::new(10., 10., 400., 300.);
        let a = s.add_node(
            0,
            NodeKind::Rectangle,
            shape(if wrap { 90. } else { 510. }),
            "A",
        )?;
        if !wrap {
            s.add_frame(0, frame, "F")?;
        }
        let b = s.add_node(0, NodeKind::Rectangle, shape(90.), "B")?;
        if wrap {
            s.add_frame(0, frame, "F")?;
        } else {
            s.move_node(0, a, -420., 0.)?;
        }
        let initial = order(&s);
        s.bring_to_front(0, a)?;
        for (expected, top) in [("FBA", a), ("FAB", b)] {
            if top == b {
                s.send_to_back(0, a)?;
            }
            assert_eq!(order(&s), expected);
            assert_eq!(s.hit_test_node(0, 120., 120.), Some(top));
            let xml = write_drawio(&s)?;
            let opened = DiagramSession::from_drawio(xml.as_bytes())?;
            assert_eq!(order(&opened), expected);
            let hit = opened.hit_test_node(0, 120., 120.).unwrap();
            assert_eq!(opened.pages()[0].nodes.last().unwrap().id, hit);
        }
        assert!(s.undo());
        assert_eq!(order(&s), "FBA");
        assert!(s.undo());
        assert_eq!(order(&s), initial);
        assert!(s.redo());
        assert_eq!(order(&s), "FBA");
    }
    Ok(())
}

#[test]
fn moving_nested_frames_preserves_source_coordinates() -> anyhow::Result<()> {
    for (x, y) in [
        ("20.1", "17.30"),
        ("25.002", "34.5678"),
        ("20.99991", "10.12500"),
    ] {
        let child = format!(
            r#"<mxCell id="a" value="A" vertex="1" parent="inner"><mxGeometry x="{x}" y="{y}" width="80" height="40" as="geometry"/></mxCell>"#
        );
        let inner = r#"<mxCell id="inner" style="rosoomFrame=0;" vertex="1" parent="f"><mxGeometry x="15.7" y="30.33" width="200" height="120" as="geometry"/></mxCell>"#;
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="f" style="rosoomFrame=0;" vertex="1" parent="1"><mxGeometry x="10" y="10" width="500" height="320" as="geometry"/></mxCell>{inner}{child}</root></mxGraphModel>"#
        );
        let mut s = DiagramSession::from_drawio(xml.as_bytes())?;
        let ids: Vec<_> = s.pages()[0].nodes.iter().map(|n| n.id).collect();
        for dx in [300., 23000., -20000.] {
            s.move_node(0, ids[0], dx, dx)?;
            let saved = write_drawio(&s)?;
            assert!(saved.contains(&child) && saved.contains(inner), "{saved}");
        }
        s.move_node(0, ids[1], 30., 25.)?;
        let saved = write_drawio(&s)?;
        assert!(saved.contains(&child) && !saved.contains(inner));
        s.move_node(0, ids[2], 5., 0.)?;
        assert!(!write_drawio(&s)?.contains(&child));
        assert!(s.undo());
        assert_eq!(write_drawio(&s)?, saved);
    }
    Ok(())
}

#[test]
fn frame_connector_preserves_original_endpoints_and_waypoint_xml() {
    let edge = r#"<mxCell id="e" edge="1" parent="f"><mxGeometry relative="1" as="geometry"><mxPoint x="20.1" y="40.25" as="sourcePoint"/><mxPoint x="120.3" y="80.1" as="targetPoint"/><Array as="points"><mxPoint x="95.7" y="50.80"/></Array></mxGeometry></mxCell>"#;
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="f" value="F" style="rosoomFrame=0;" vertex="1" parent="1"><mxGeometry x="10" y="10" width="400" height="300" as="geometry"/></mxCell>{edge}</root></mxGraphModel>"#
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = s.pages()[0].nodes[0].id;
    s.move_node(0, id, 300., 0.).unwrap();
    let saved = write_drawio(&s).unwrap();
    assert!(saved.contains(edge), "{saved}");
    s.move_node(0, id, 13700., 15000.).unwrap();
    assert!(write_drawio(&s).unwrap().contains(edge));
    assert!(s.undo());
    assert_eq!(write_drawio(&s).unwrap(), saved);
    assert!(s.redo());
    assert!(write_drawio(&s).unwrap().contains(edge));
}

#[test]
fn formatted_text_budget_counts_visible_text_once() -> anyhow::Result<()> {
    use std::fmt::Write;
    let mut xml = String::from(
        r#"<mxGraphModel pageWidth="4000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#,
    );
    for i in 0..2000 {
        write!(
            xml,
            r#"<mxCell id="n{i}" value="&lt;span style='font-weight:bold;color:#123456'&gt;Node&lt;/span&gt; &lt;font color='#dd0000'&gt;{i}&lt;/font&gt;" vertex="1" style="rounded=1;html=1;" parent="1"><mxGeometry x="{}" y="{}" width="64" height="36" as="geometry"/></mxCell>"#,
            i % 50 * 75,
            i / 50 * 50
        )?;
    }
    xml.push_str("</root></mxGraphModel>");
    let mut s = DiagramSession::from_drawio(xml.as_bytes())?;
    assert_eq!(s.pages()[0].nodes.len(), 2000);
    let id = s.pages()[0].nodes[0].id;
    s.move_node(0, id, 1., 1.)?;
    let saved = write_drawio(&s)?;
    assert!(saved.contains("&lt;span style='font-weight:bold;color:#123456'&gt;Node"));
    Ok(())
}

#[test]
fn editing_after_breaks_preserves_markup_and_links() -> anyhow::Result<()> {
    for (breaks, lines) in [("<br>", "\n"), ("<br/><BR /><br class='gap'>", "\n\n\n")] {
        let raw = format!("<i>First</i>{breaks}<a href='https://example.org/Old'><b>Old</b></a>");
        let value = raw.replace('<', "&lt;").replace('>', "&gt;");
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" vertex="1" parent="1" value="{value}" style="html=1;textDirection=ltr;"><mxGeometry width="140" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#
        );
        let mut s = DiagramSession::from_drawio(xml.as_bytes())?;
        let id = s.pages()[0].nodes[0].id;
        let label = format!("First{lines}New");
        s.set_node_label(0, id, &label, None)?;
        assert!(!s.lost_label_formatting());
        let saved = write_drawio(&s)?;
        let reopened = DiagramSession::from_drawio(saved.as_bytes())?;
        let node = &reopened.pages()[0].nodes[0];
        assert_eq!(node.label, label);
        assert_eq!(
            node.html_label.as_deref(),
            Some(raw.replace(">Old<", ">New<").as_str())
        );
        assert!(s.undo());
        assert_eq!(
            s.pages()[0].nodes[0].html_label.as_deref(),
            Some(raw.as_str())
        );
    }
    Ok(())
}

#[test]
fn direction_keeps_markup_and_safe_edits_preserve_links() -> anyhow::Result<()> {
    let value = "&lt;a href='https://example.org/Old'&gt;&lt;b&gt;Old&lt;/b&gt;&lt;/a&gt; tail";
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" vertex="1" parent="1" value="{value}" style="html=1;textDirection=ltr;"><mxGeometry width="140" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes())?;
    let id = s.pages()[0].nodes[0].id;
    let mut other = DiagramSession::new_blank(800., 600.)?;
    other.paste_nodes(0, 0, &s.pages()[0].nodes, 40., 40.)?;
    let pasted = write_drawio(&other)?;
    let copy = DiagramSession::from_drawio(pasted.as_bytes())?;
    assert_eq!(
        copy.pages()[0].nodes[0].html_label,
        s.pages()[0].nodes[0].html_label
    );
    s.set_node_label(0, id, "", None)?;
    let empty = write_drawio(&s)?;
    assert_eq!(
        DiagramSession::from_drawio(empty.as_bytes())?.pages()[0].nodes[0].label,
        ""
    );
    assert!(s.undo());
    s.set_node_label(0, id, "Old tail", Some(true))?;
    let saved = write_drawio(&s)?;
    assert!(
        saved.contains(value) && saved.contains("textDirection=rtl"),
        "{saved}"
    );
    s.set_node_label(0, id, "A & B tail", Some(true))?;
    let saved = write_drawio(&s)?;
    assert!(saved.contains("https://example.org/Old"));
    let reloaded = DiagramSession::from_drawio(saved.as_bytes())?;
    assert_eq!(reloaded.pages()[0].nodes[0].label, "A & B tail");
    assert!(!s.lost_label_formatting());
    s.set_node_label(0, id, "Replacement", None)?;
    // The words of the link are gone, and so is the link.
    let saved = write_drawio(&s)?;
    assert!(!saved.contains("https://example.org/Old") && !s.lost_label_formatting());
    assert!(s.undo());
    assert!(write_drawio(&s)?.contains("https://example.org/Old"));
    Ok(())
}

#[test]
fn table_lists_and_edge_markup() -> anyhow::Result<()> {
    use rosoom_core::{Item, TextBox, label::rich};
    let mut t = TextBox::default();
    rich(
        &mut t,
        "<table><tr><th>Item</th><th>Count</th></tr><tr><td>A</td><td>12</td></tr></table>",
    );
    assert_eq!(t.text, "Item Count\nA 12");
    rich(
        &mut t,
        "<ol><li>Alpha</li><li>Beta<ul><li>nested</li></ul></li><li>Gamma</li></ol>",
    );
    assert_eq!(t.text, "1. Alpha\n2. Beta\n• nested\n3. Gamma");
    let xml=br#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" edge="1" parent="1" value="&lt;font color='#ff0000'&gt;STOP&lt;/font&gt;" style="html=1;fontSize=18;"><mxGeometry relative="1" as="geometry"><mxPoint x="40" y="120" as="sourcePoint"/><mxPoint x="400" y="120" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(xml)?;
    let id = s.pages()[0].edges[0].id;
    s.set_edge_label(0, id, "STOP".into(), Some(true))?;
    let saved = write_drawio(&s)?;
    assert!(saved.contains("&lt;font color='#ff0000'&gt;STOP&lt;/font&gt;"));
    for p in [
        s.pages()[0].lower()?,
        rosoom_core::parse(saved.as_bytes())?.pages.remove(0),
    ] {
        assert!(p.items.iter().any(|i|matches!(i,Item::Text(t) if t.runs.first().and_then(|r|r.color)==Some([255,0,0,255]))));
    }
    Ok(())
}

/// The first line, and what stands around the pages, stay as they were.
#[test]
fn everything_around_the_pages_is_written_back() {
    let page = |name: &str, beside: &str| {
        format!(
            r#"<diagram name="{name}" id="{name}"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/></root></mxGraphModel>{beside}</diagram>"#
        )
    };
    let vars = r#"vars='{"project":"مشروع &gt; Alpha","عميل":"شركة &amp; Co"}'"#;
    let xml = format!(
        r#"<!-- above --><?note here?><mxfile xmlns:app="urn:app" host="app.diagrams.net" {vars} locked="1" pageScale='0.7' math="1" extFonts="Cairo^https://example.org/a?b&amp;c" app:own="a > b" pages="2"><!-- kept --><app:first note="1"/>{}{}<settings><item key="ع"/></settings></mxfile><!-- below -->"#,
        page("One", ""),
        page("Two", "<app:beside/>"),
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    for count in [2, 3, 3] {
        let saved = write_drawio(&s).unwrap();
        for kept in [
            vars,
            r#"xmlns:app="urn:app" host="Rosoom""#,
            r#"locked="1" pageScale='0.7' math="1""#,
            r#"extFonts="Cairo^https://example.org/a?b&amp;c""#,
            r#"app:own="a > b""#,
            "<!-- above -->",
            "<?note here?>",
            "<!-- kept -->",
            "<!-- below -->",
            r#"<app:first note="1"/>"#,
            "<app:beside/>",
            r#"<settings><item key="ع"/></settings>"#,
        ] {
            assert_eq!(saved.matches(kept).count(), 1, "{kept}\n{saved}");
        }
        assert!(saved.contains(&format!("pages=\"{count}\">")), "{saved}");
        assert!(!saved.contains("app.diagrams.net"));
        let at = |part: &str| saved.find(part).unwrap();
        assert!(at("<app:first") < at("<diagram") && at("</diagram>") < at("<settings>"));
        assert!(at("<!-- above") < at("<mxfile") && at("</mxfile>") < at("<!-- below"));
        s = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        if s.pages().len() == 2 {
            s.add_page("Three", 800., 600.).unwrap();
        }
    }
    // A bare model has no first line of its own.
    let bare =
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/></root></mxGraphModel>"#;
    let s = DiagramSession::from_drawio(bare.as_bytes()).unwrap();
    assert!(
        write_drawio(&s)
            .unwrap()
            .contains("<mxfile host=\"Rosoom\">\n")
    );
}

const MIXED: &str = r#"<mxfile host="app.diagrams.net" vars='{"مشروع":"ألف"}'><!-- أعلى --><diagram name="المخطط الأول" id="one"><mxGraphModel dx="1" dy="2" grid="0"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="hid" value="مخفية" parent="0" visible="0"/><mxCell id="lock" value="Locked" parent="0" locked="1"/><UserObject id="a" label="مرحبا &amp; أهلًا" tooltip="تلميح" owner="س"><mxCell style="rounded=0;html=0;align=right;textDirection=rtl;future=1;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="120" height="60" as="geometry"/></mxCell></UserObject><mxCell id="b" value="Beside" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="200" y="40" width="120" height="60" as="geometry"/></mxCell><mxCell id="c" value="خلف" style="ellipse;html=0;" vertex="1" parent="hid"><mxGeometry x="40" y="200" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram><diagram name="Second" id="two"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="d" value="Only here" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="10" y="10" width="80" height="40" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;

/// Hidden and locked layers and right-to-left text stay as they were
/// through an edit, undo and redo. Undo gives back the same file.
#[test]
fn hidden_and_arabic_content_survives_edits_and_undo() {
    let mut s = DiagramSession::from_drawio(MIXED.as_bytes()).unwrap();
    let untouched = write_drawio(&s).unwrap();
    let id = s.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label.starts_with("مرحبا"))
        .unwrap()
        .id;
    s.move_node(0, id, 30., 0.).unwrap();
    let moved = write_drawio(&s).unwrap();
    assert_eq!(moved.replacen(r#"x="70""#, r#"x="40""#, 1), untouched);
    for kept in [
        r#"<mxCell id="hid" value="مخفية" parent="0" visible="0"/>"#,
        r#"<mxCell id="lock" value="Locked" parent="0" locked="1"/>"#,
        r#"label="مرحبا &amp; أهلًا" tooltip="تلميح" owner="س""#,
        "align=right;textDirection=rtl;future=1;",
        "<!-- أعلى -->",
    ] {
        assert_eq!(moved.matches(kept).count(), 1, "{kept}\n{moved}");
    }
    assert!(s.undo());
    assert_eq!(write_drawio(&s).unwrap(), untouched);
    assert!(s.redo());
    assert_eq!(write_drawio(&s).unwrap(), moved);
    let again = DiagramSession::from_drawio(moved.as_bytes()).unwrap();
    assert_eq!(write_drawio(&again).unwrap(), moved);
    // A hidden shape stays hidden when another one is changed.
    let hidden = MIXED.replacen(r#"<mxCell id="b""#, r#"<mxCell id="b" visible="0""#, 1);
    assert_ne!(hidden, MIXED);
    let mut s = DiagramSession::from_drawio(hidden.as_bytes()).unwrap();
    s.move_node(0, id, 30., 0.).unwrap();
    let expected = moved.replacen(r#"<mxCell id="b""#, r#"<mxCell id="b" visible="0""#, 1);
    assert_eq!(write_drawio(&s).unwrap(), expected);
}

/// A damaged file is refused, or it opens and can be saved and opened again.
#[test]
fn a_damaged_file_never_breaks_a_save() {
    let check = |bytes: &[u8], what: &str| {
        let Ok(s) = DiagramSession::from_drawio(bytes) else {
            return false;
        };
        let saved = write_drawio(&s).unwrap_or_else(|e| panic!("{what}: {e:#}"));
        let again = DiagramSession::from_drawio(saved.as_bytes())
            .unwrap_or_else(|e| panic!("{what}: {e:#}\n{saved}"));
        assert_eq!(again.pages().len(), s.pages().len(), "{what}");
        true
    };
    let bytes = MIXED.as_bytes();
    assert!(check(bytes, "whole"));
    for at in (0..bytes.len()).step_by(7) {
        assert!(!check(&bytes[..at], "cut"), "half a file opened: {at}");
        let mut without = bytes.to_vec();
        without.remove(at);
        check(&without, &format!("without byte {at}"));
        let mut changed = bytes.to_vec();
        changed[at] = b'x';
        check(&changed, &format!("x at {at}"));
    }
}

#[test]
fn replacing_a_web_font_only_patches_the_two_style_keys() {
    use rosoom_core::edit::{Lettering, Retype};
    let model = r#"<mxGraphModel>
    <root>  <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="a" value="Title" style="rounded=0;custom=keep;fontFamily=Web;fontSource=https://example.org/web;" vertex="1" parent="1"><mxGeometry width="120" height="60" as="geometry"/></mxCell>
    </root>
  </mxGraphModel>"#;
    let xml = format!("<mxfile><diagram name=\"Page\">  \n  {model}\n   </diagram></mxfile>");
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = s.pages()[0].nodes[0].id;
    s.retype(0, &[Lettering::Shape(id)], &[Retype::Font("Local".into())])
        .unwrap();
    let expected = model.replace(
        "fontFamily=Web;fontSource=https://example.org/web;",
        "fontFamily=Local;",
    );
    assert!(
        write_drawio(&s)
            .unwrap()
            .contains(&format!("  \n  {expected}\n   </diagram>"))
    );
}
