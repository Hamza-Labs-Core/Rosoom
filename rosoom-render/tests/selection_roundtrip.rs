// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{edit::DiagramSession, write::write_drawio};
fn doc(cells: &str) -> DiagramSession {
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    );
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}
#[test]
fn zero_group() {
    let s = doc(
        r#"<mxCell id="g" parent="1" style="group;" vertex="1"><mxGeometry width="0" height="0" as="geometry"/></mxCell><mxCell id="child" parent="g" vertex="1" value="A"><mxGeometry x="30" y="15" width="60" height="40" as="geometry"/></mxCell>"#,
    );
    assert!(s.pages()[0].nodes.iter().any(|n| n.label == "A"));
}
#[test]
fn html_cut() {
    let mut s = doc(
        r#"<mxCell id="a" parent="1" vertex="1" value="&lt;b&gt;Keep me&lt;/b&gt;" style="html=1;"><mxGeometry x="30" y="15" width="60" height="40" as="geometry"/></mxCell>"#,
    );
    let id = s.pages()[0].nodes[0].id;
    let clip = s.pages()[0].clipboard_xml(&[id], None).unwrap();
    s.remove_selection(0, &[id]).unwrap();
    let p = DiagramSession::from_drawio(clip.as_bytes()).unwrap();
    s.paste_page(0, 0, &p.pages()[0], 30., 40.).unwrap();
    assert_eq!(s.pages()[0].nodes[0].label, "Keep me");
    roundtrip(&s);
    assert!(
        write_drawio(&s)
            .unwrap()
            .contains("&lt;b&gt;Keep me&lt;/b&gt;")
    );
}
fn three() -> DiagramSession {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    for x in [20., 150., 300.] {
        s.add_node(
            0,
            rosoom_core::edit::NodeKind::Rectangle,
            rosoom_core::Box2::new(x, 50., 80., 40.),
            "N",
        )
        .unwrap();
    }
    s
}
#[test]
fn group_rotate() {
    let mut s = three();
    let ids = s.pages()[0].selectable();
    let g = s.group_selection(0, &ids[..2]).unwrap();
    s.rotate_nodes(0, &[g, ids[2]], 30.).unwrap();
    let xml = write_drawio(&s).unwrap();
    let out = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(
        out.pages()[0]
            .nodes
            .iter()
            .filter(|n| n.rotation_deg == 30. && !n.group)
            .count(),
        1
    );
}
#[test]
fn nested() {
    let mut s = three();
    let ids = s.pages()[0].selectable();
    let g = s.group_selection(0, &ids[..2]).unwrap();
    let g2 = s.group_selection(0, &[g, ids[2]]).unwrap();
    let before = s.pages()[0].clone();
    s.move_selection(0, &[g2], 25., 10.).unwrap();
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
    assert!(s.redo());
    let p =
        DiagramSession::from_drawio(s.pages()[0].clipboard_xml(&[g2], None).unwrap().as_bytes())
            .unwrap();
    let mut dest = DiagramSession::new_blank(800., 600.).unwrap();
    dest.add_page("page", 800., 600.).unwrap();
    for _ in 0..2 {
        dest.paste_page(1, 0, &p.pages()[0], 15., 20.).unwrap();
    }
    let xml = write_drawio(&dest).unwrap();
    let out = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(out.pages()[1].nodes.len(), 10);
    assert_eq!(out.pages()[1].selectable().len(), 2);
}
#[test]
fn frame_delete() {
    let mut s = three();
    let original = s.pages()[0]
        .nodes
        .iter()
        .map(|n| n.bounds)
        .collect::<Vec<_>>();
    let f = s
        .add_frame(0, rosoom_core::Box2::new(3., 2., 500., 200.), "Frame")
        .unwrap();
    assert_eq!(
        s.pages()[0]
            .nodes
            .iter()
            .filter(|n| n.group_id == Some(f))
            .count(),
        3
    );
    s.remove_selection(0, &[f]).unwrap();
    assert_eq!(s.pages()[0].nodes.len(), 3);
    assert_eq!(
        s.pages()[0]
            .nodes
            .iter()
            .map(|n| n.bounds)
            .collect::<Vec<_>>(),
        original
    );
    roundtrip(&s);
}
#[test]
fn external_ends() {
    use rosoom_core::edit::Port;
    let mut s = three();
    let ids = s.pages()[0].selectable();
    let e = s
        .add_edge(0, (ids[0], Port::East), (ids[1], Port::West), false, "Link")
        .unwrap();
    let text = s.pages()[0].clipboard_xml(&[], Some(e)).unwrap();
    let p = DiagramSession::from_drawio(text.as_bytes()).unwrap();
    s.paste_page(0, 0, &p.pages()[0], 35., 40.).unwrap();
    let edge = &s.pages()[0].edges[1];
    assert_eq!(edge.from_node, None);
    assert_eq!(edge.to_node, None);
    assert_eq!(edge.from_point, Some((135., 110.)));
    assert_eq!(edge.to_point, Some((185., 110.)));
    assert!(s.undo());
    assert_eq!(s.pages()[0].edges.len(), 1);
    assert!(s.redo());
    assert_eq!(s.pages()[0].edges.len(), 2);
}
#[test]
fn untouched() {
    let raw = r#"<mxCell id="keep" parent="1" value="A &amp; B" custom="yes" vertex="1"><mxGeometry x="10" y="15" width="60" height="40" as="geometry"/></mxCell>"#;
    let mut s = doc(raw);
    let a = s
        .add_node(
            0,
            rosoom_core::edit::NodeKind::Rectangle,
            rosoom_core::Box2::new(200., 30., 80., 40.),
            "A",
        )
        .unwrap();
    let b = s.duplicate_selection(0, 0, &[a], None, (130., 0.)).unwrap()[0];
    s.group_selection(0, &[a, b]).unwrap();
    assert!(write_drawio(&s).unwrap().contains(raw));
}
#[test]
fn layers() {
    for hidden in [true, false] {
        let mut s = three();
        let ids = s.pages()[0].selectable();
        s.change_layer(
            0,
            0,
            rosoom_core::edit::Layer {
                name: "base".into(),
                hidden,
                locked: !hidden,
            },
        )
        .unwrap();
        assert!(s.pages()[0].selectable().is_empty());
        assert!(s.remove_selection(0, &ids).is_err());
        assert!(s.group_selection(0, &ids).is_err());
        assert!(s.pages()[0].clipboard_xml(&ids, None).is_err());
    }
}

#[test]
fn picture() {
    let s = doc(
        r#"<mxCell id="img" parent="1" vertex="1" style="shape=image;aspect=fixed;image=data:image/png,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAEUlEQVR4nGP4z8DwH4QZYAwAR8oH+WdZbrcAAAAASUVORK5CYII=;"><mxGeometry x="15" y="15" width="64" height="64" as="geometry"/></mxCell>"#,
    );
    let xml = s.pages()[0]
        .clipboard_xml(&s.pages()[0].selectable(), None)
        .unwrap();
    let p = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let mut dest = three();
    dest.paste_page(0, 0, &p.pages()[0], 10., 10.).unwrap();
    let saved = write_drawio(&dest).unwrap();
    let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert!(write_drawio(&reopened).unwrap().contains("data:image/png,"));
    assert!(saved.contains("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAEUlEQVR4nGP4z8DwH4QZYAwAR8oH+WdZbrcAAAAASUVORK5CYII="));
}

fn roundtrip(s: &DiagramSession) {
    let xml = write_drawio(s).unwrap();
    let out = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let view = |d: &DiagramSession| {
        let mut v = d.pages()[0]
            .nodes
            .iter()
            .map(|n| {
                (
                    n.label.clone(),
                    n.bounds,
                    n.group,
                    n.rotation_deg,
                    n.stroke,
                    n.group_id.is_some(),
                )
            })
            .collect::<Vec<_>>();
        v.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        v
    };
    assert_eq!(view(s), view(&out));
}
#[test]
fn selection_commands_reopen() {
    let mut s = three();
    let ids = s.pages()[0].selectable();
    let before = s.pages()[0].clone();
    s.move_selection(0, &ids[..2], 11., 15.).unwrap();
    roundtrip(&s);
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
    assert!(s.redo());
    s.set_selection_stroke(0, &ids[..2], [1, 2, 3, 255])
        .unwrap();
    roundtrip(&s);
    let g = s.group_selection(0, &ids[..2]).unwrap();
    roundtrip(&s);
    let copies = s
        .duplicate_selection(0, 0, &[g], None, (350., 25.))
        .unwrap();
    roundtrip(&s);
    s.remove_selection(0, &copies).unwrap();
    assert_eq!(s.pages()[0].nodes.len(), 4);
    roundtrip(&s);
    s.ungroup_selection(0, &[g]).unwrap();
    roundtrip(&s);
    let clip = s.pages()[0].clipboard_xml(&ids, None).unwrap();
    s.remove_selection(0, &ids).unwrap();
    roundtrip(&s);
    let p = DiagramSession::from_drawio(clip.as_bytes()).unwrap();
    s.paste_page(0, 0, &p.pages()[0], 5., 7.).unwrap();
    roundtrip(&s);
}

#[test]
fn cut_frame_transfers_contents_once() {
    let mut s = three();
    let f = s
        .add_frame(0, rosoom_core::Box2::new(1., 1., 550., 300.), "F")
        .unwrap();
    let before = s.pages()[0].clone();
    assert!(
        s.cut_selection(0, &[f], None, |_| anyhow::bail!("clipboard unavailable"))
            .is_err()
    );
    assert_eq!(s.pages()[0], before);
    let mut clip = String::new();
    s.cut_selection(0, &[f], None, |xml| {
        clip = xml;
        Ok(())
    })
    .unwrap();
    assert!(s.pages()[0].nodes.is_empty());
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
    assert!(s.redo());
    let fragment = DiagramSession::from_drawio(clip.as_bytes()).unwrap();
    s.paste_page(0, 0, &fragment.pages()[0], 0., 310.).unwrap();
    assert_eq!(s.pages()[0].nodes.len(), 4);
    roundtrip(&s);
}
