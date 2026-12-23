// SPDX-License-Identifier: MPL-2.0
//! Save and reopen the edits exercised by the cloud diagram review.
use rosoom_core::{edit::DiagramSession, write::write_drawio};

fn reopen(doc: &DiagramSession) -> anyhow::Result<DiagramSession> {
    DiagramSession::from_drawio(write_drawio(doc)?.as_bytes())
}

#[test]
fn stacking_order_survives_both_actions() -> anyhow::Result<()> {
    let xml=br#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
    <object id="a" label="First" custom="retained"><mxCell vertex="1" parent="1"><mxGeometry x="40" y="40" width="80" height="50"/></mxCell></object>
    <mxCell id="b" value="Second" vertex="1" parent="1"><mxGeometry x="60" y="50" width="80" height="50"/></mxCell>
    </root></mxGraphModel>"#;
    let mut doc = DiagramSession::from_drawio(xml)?;
    let first = doc.pages()[0].nodes[0].id;
    doc.bring_to_front(0, first)?;
    let saved = write_drawio(&doc)?;
    assert!(saved.contains(r#"custom="retained""#));
    let mut again = reopen(&doc)?;
    assert_eq!(again.pages()[0].nodes[1].label, "First");
    let id = again.pages()[0].nodes[1].id;
    again.send_to_back(0, id)?;
    assert_eq!(reopen(&again)?.pages()[0].nodes[0].label, "First");
    Ok(())
}

#[test]
fn imported_child_moves_once_and_container_delete_is_atomic() -> anyhow::Result<()> {
    for style in ["group", "rounded=1;container=1;html=0;"] {
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="g" style="{style}" vertex="1" parent="1"><mxGeometry x="100" y="100" width="200" height="200"/></mxCell>
        <mxCell id="k" value="Pod" style="ellipse;" vertex="1" parent="g"><mxGeometry x="20" y="30" width="64" height="64"/></mxCell></root></mxGraphModel>"#
        );
        let mut doc = DiagramSession::from_drawio(xml.as_bytes())?;
        let pod = |s: &DiagramSession| {
            s.pages()[0]
                .nodes
                .iter()
                .find(|n| n.label == "Pod")
                .map(|n| (n.id, n.bounds))
                .unwrap()
        };
        let (id, b) = pod(&doc);
        assert_eq!((b.x, b.y), (120., 130.));
        doc.move_node(0, id, 10., -5.)?;
        let (_, b) = pod(&reopen(&doc)?);
        assert_eq!((b.x, b.y), (130., 125.));
        if let Some(parent) = doc.pages()[0].nodes.iter().find(|n| n.id != id) {
            let before = doc.pages().to_vec();
            doc.delete_node(0, parent.id)?;
            assert!(doc.pages()[0].nodes.is_empty());
            assert!(reopen(&doc)?.pages()[0].nodes.is_empty());
            assert!(doc.undo());
            assert_eq!(doc.pages(), before);
        } else {
            assert_eq!(style, "group");
        }
    }
    Ok(())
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
fn panel_keeps_bare_ellipse_first() {
    use rosoom_core::{
        Box2,
        cloud::{Artwork, Icon},
        edit::NodeKind,
        panel::Row,
    };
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
    s.add_panel_node(0, &Row::Cloud(&custom), Box2::new(40., 40., 64., 64.), "")
        .unwrap();
    let xml = write_drawio(&s).unwrap();

    assert!(
        xml.contains("style=\"ellipse;"),
        "expected ellipse first: {xml}"
    );
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(
        reopened.pages()[0].nodes[0].kind,
        NodeKind::Ellipse,
        "bare ellipse token no longer recognized!"
    );
}
