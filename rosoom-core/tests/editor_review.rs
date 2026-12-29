// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Item,
    edit::{DiagramSession, Port, label_rtl},
    parse,
    write::{write_drawio, write_svg},
};

fn import(cells: &str) -> anyhow::Result<DiagramSession> {
    DiagramSession::from_drawio(
        format!("<mxGraphModel><root>{cells}</root></mxGraphModel>").as_bytes(),
    )
}

fn reopen(s: &DiagramSession) -> DiagramSession {
    DiagramSession::from_drawio(write_drawio(s).unwrap().as_bytes()).unwrap()
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn concurrent_publication_has_one_winner_and_never_replaces_it() {
    use rosoom_core::write::{create_atomic, save_drawio_atomic};
    use std::{fs, sync::Barrier, thread};
    let path = std::env::temp_dir().join(format!("rosoom-race-{}.drawio", std::process::id()));
    let barrier = Barrier::new(2);
    let publish = |data: &'static [u8]| {
        barrier.wait();
        create_atomic(data, &path).ok().map(|()| data)
    };
    let winner = thread::scope(|scope| {
        let worker = &publish;
        let a = scope.spawn(move || worker(b"external"));
        let b = publish(b"editor");
        a.join().unwrap().xor(b).expect("exactly one publication")
    });
    let s = DiagramSession::new_blank(200., 200.).unwrap();
    assert!(save_drawio_atomic(&s, &path, None).is_err());
    assert_eq!(fs::read(&path).unwrap(), winner);
    fs::remove_file(path).unwrap();
}

#[test]
fn nested_wrappers_flatten_with_warning_and_keep_labels_and_attachments() {
    let s = import(r#"
        <UserObject id="child" label="Review طلب"><mxCell vertex="1" parent="parent"><mxGeometry x="3" y="4"/></mxCell></UserObject>
        <object id="parent" label="Parent"><mxCell vertex="1" parent="group"><mxGeometry x="10" y="20"/></mxCell></object>
        <mxCell id="group" style="group;" vertex="1"><mxGeometry x="100" y="150"/></mxCell>
        <object id="linkage" label="Route"><mxCell edge="1" source="child" target="parent" parent="group">
          <mxGeometry><Array><mxPoint x="15" y="25"/></Array></mxGeometry>
        </mxCell></object>"#).unwrap();
    assert!(s.import_simplified());
    let layered =
        import(r#"<mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" parent="0"/>"#)
            .unwrap();
    assert!(!layered.import_simplified());
    assert_eq!(reopen(&layered).pages()[0].layers.len(), 2);
    let restored = reopen(&s);
    let page = &restored.pages()[0];
    // The group without a size stays one.
    assert_eq!(page.nodes.len(), 3);
    let group = page.nodes.iter().find(|n| n.group).unwrap();
    let named = |label: &str| page.nodes.iter().find(|n| n.label == label).unwrap();
    let (child, parent) = (named("Review طلب"), named("Parent"));
    assert_eq!((child.bounds.x, child.bounds.y), (113., 174.));
    assert_eq!(parent.group_id, Some(group.id));
    assert_eq!(page.edges[0].label, "Route");
    assert_eq!(page.edges[0].waypoints, [(115., 175.)]);
    assert_eq!(page.edges[0].from_node.unwrap().0, child.id);
    assert_eq!(page.edges[0].to_node.unwrap().0, parent.id);
    for attr in [r#"parent="n""#, r#"parent="missing""#] {
        assert!(
            import(&format!(
                r#"<mxCell vertex="1" id="n" {attr}><mxGeometry/></mxCell>"#
            ))
            .is_err()
        );
    }
    assert!(import(r#"<object id="n" link="https://example.org"><mxCell vertex="1"><mxGeometry/></mxCell></object>"#).is_ok());
}

#[test]
fn scene_limit_is_cumulative_for_both_readers() {
    // 4 x 17,000 rotated and labelled rectangles fit XML, cell and text caps.
    let mut page = String::from("<diagram><mxGraphModel><root>");
    for id in 0..17_000 {
        page.push_str(&format!(
            r#"<mxCell id="n{id}" value="Ten letters" style="rotation=15" vertex="1"><mxGeometry/></mxCell>"#
        ));
    }
    page.push_str("</root></mxGraphModel></diagram>");
    let small = format!("<mxfile>{page}</mxfile>");
    assert!(parse(small.as_bytes()).is_ok());
    assert!(DiagramSession::from_drawio(small.as_bytes()).is_ok());
    let big = format!("<mxfile>{}</mxfile>", page.repeat(4));
    assert!(
        parse(big.as_bytes())
            .unwrap_err()
            .to_string()
            .contains("expanded scene")
    );
    assert!(
        DiagramSession::from_drawio(big.as_bytes())
            .unwrap_err()
            .to_string()
            .contains("expanded scene")
    );
}

#[test]
fn bulk_delete_is_transactional_and_detaches_both_ends() {
    let mut s = import(
        r#"<mxCell id="a" vertex="1"><mxGeometry/></mxCell>
        <mxCell id="b" vertex="1"><mxGeometry x="140"/></mxCell>
        <mxCell edge="1" source="a" target="b"/>"#,
    )
    .unwrap();
    let before = s.pages().to_owned();
    let a = before[0].nodes[0].id;
    let b = before[0].nodes[1].id;
    assert!(s.delete_nodes(0, &[a, 999]).is_err());
    assert!(!s.can_undo());
    assert_eq!(s.pages(), before);
    s.delete_nodes(0, &[a, b]).unwrap();
    let e = &s.pages()[0].edges[0];
    assert_eq!(
        e.from_point,
        Some(Port::East.anchor_on_node(&before[0].nodes[0]))
    );
    assert_eq!(
        e.to_point,
        Some(Port::West.anchor_on_node(&before[0].nodes[1]))
    );
    assert!(s.undo());
    assert_eq!(s.pages(), before);
    assert!(s.redo());
    assert!(s.pages()[0].nodes.is_empty());
}

fn connector(style: &str) -> DiagramSession {
    import(&format!(
        r#"<mxCell edge="1" style="{style}" value="Review طلب">
        <mxGeometry><mxPoint x="10" y="20" as="sourcePoint"/><Array><mxPoint x="75" y="20"/></Array>
        <mxPoint x="75" y="140" as="targetPoint"/></mxGeometry></mxCell>"#
    ))
    .unwrap()
}

#[test]
fn dashed_arrows_use_viewer_geometry() {
    let s = connector("dashed=1;startArrow=diamond;endArrow=block;");
    let svg = write_svg(&s, 0).unwrap();
    assert!(!svg.contains("stroke-dasharray") && !svg.contains("marker"));
    assert!(svg.matches('M').count() > 10);
    // Both heads (start diamond at (10,20), end block at (75,140)) are emitted as real filled
    // vector paths in the prepared connector colour (draw.io's black, balanced), with zero SVG markers
    // or stroke-dasharray.
    let expected = rosoom_core::picture::balanced_ink([0, 0, 0, 255]);
    let tree = rosoom_core::usvg::Tree::from_str(&svg, &rosoom_core::usvg::Options::default())
        .expect("parse SVG");
    let mut head_boxes = Vec::new();
    fn collect_filled_heads(
        group: &rosoom_core::usvg::Group,
        expected: [u8; 4],
        out: &mut Vec<rosoom_core::usvg::Rect>,
    ) {
        for node in group.children() {
            match node {
                rosoom_core::usvg::Node::Path(p) => {
                    if let Some(fill) = p.fill()
                        && p.stroke().is_none()
                        && let rosoom_core::usvg::Paint::Color(c) = fill.paint()
                        && (c.red, c.green, c.blue) == (expected[0], expected[1], expected[2])
                    {
                        out.push(p.data().bounds());
                    }
                }
                rosoom_core::usvg::Node::Group(g) => collect_filled_heads(g, expected, out),
                _ => {}
            }
        }
    }
    collect_filled_heads(tree.root(), expected, &mut head_boxes);
    assert_eq!(
        head_boxes.len(),
        2,
        "expected 2 filled vector arrowhead shapes (start diamond + end block), got {head_boxes:?}"
    );
    let has_start = head_boxes.iter().any(|b| {
        (b.left() - 10.0).abs() <= 2.5 && ((b.top() + b.bottom()) * 0.5 - 20.0).abs() <= 2.5
    });
    let has_end = head_boxes.iter().any(|b| {
        ((b.left() + b.right()) * 0.5 - 75.0).abs() <= 2.5 && (b.bottom() - 140.0).abs() <= 2.5
    });
    assert!(
        has_start && has_end,
        "heads must sit at start (10,20) and end (75,140): {head_boxes:?}"
    );
    let doc = parse(svg.as_bytes()).unwrap();
    assert!(!doc.pages[0].items.is_empty());
}

#[test]
fn hidden_connectors_keep_the_label_only() {
    let s = connector("strokeColor=none;strokeWidth=4;fontColor=#225588;");
    let xml = write_drawio(&s).unwrap();
    assert!(xml.contains("strokeColor=none;"));
    for p in [
        s.pages()[0].lower().unwrap(),
        reopen(&s).pages()[0].lower().unwrap(),
        parse(xml.as_bytes()).unwrap().pages.remove(0),
    ] {
        assert!(
            matches!(&p.items[..], [Item::Text(t)] if t.text == "Review طلب" && t.color == [34,85,136,255])
        );
    }
}

#[test]
fn mixed_direction_stays_automatic_unless_forced() {
    let mut s =
        import(r#"<mxCell id="a" vertex="1" value="Review طلب"><mxGeometry/></mxCell>"#).unwrap();
    let restored = reopen(&s);
    let node = &restored.pages()[0].nodes[0];
    assert_eq!(node.rtl, None);
    assert!(!label_rtl(node.rtl, &node.label));
    assert!(write_svg(&s, 0).unwrap().contains("direction=\"ltr\""));
    s.set_node_label(0, node.id, "Review طلب", Some(true))
        .unwrap();
    assert_eq!(reopen(&s).pages()[0].nodes[0].rtl, Some(true));
    let e = connector("");
    assert_eq!(reopen(&e).pages()[0].edges[0].rtl, None);
    assert!(label_rtl(None, "طلب Review"));
}
