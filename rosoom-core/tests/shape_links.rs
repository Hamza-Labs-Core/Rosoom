// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2,
    edit::{CellData, DataChange, DiagramSession, NodeKind, Port},
    write::write_drawio,
};

fn edit(s: &mut DiagramSession, id: u64, url: &str, hint: &str) {
    let mut data = s.cell_data(0, id).unwrap();
    data.entries
        .retain(|(name, _)| !matches!(name.as_str(), "link" | "tooltip"));
    for (key, value) in [("link", url), ("tooltip", hint)] {
        if !value.is_empty() {
            data.entries.push((key.into(), value.into()));
        }
    }
    s.set_data(
        0,
        DataChange {
            cell: Some((id, data)),
            ..Default::default()
        },
    )
    .unwrap();
}

fn value(data: CellData, key: &str) -> String {
    data.entries
        .into_iter()
        .find(|(name, _)| name == key)
        .unwrap()
        .1
}

fn sample() -> (DiagramSession, u64, u64, u64) {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    let a = s
        .insert_node(
            0,
            0,
            NodeKind::Rectangle,
            Box2::new(20., 20., 90., 60.),
            "A",
        )
        .unwrap();
    let b = s
        .insert_node(
            0,
            0,
            NodeKind::Rectangle,
            Box2::new(220., 20., 90., 60.),
            "B",
        )
        .unwrap();
    let e = s
        .insert_edge(0, 0, (a, Port::East), (b, Port::West), (false, false), "")
        .unwrap();
    (s, a, b, e)
}

#[test]
fn links_and_hints_survive_drawio_on_shapes_and_connectors() {
    let (mut s, a, b, e) = sample();
    let target = format!("#n{b}");
    for url in [
        "https://example.org/?a=1&b=2",
        "http://example.org",
        "mailto:a@example.org",
        "../notes/a file.pdf",
        "file:///tmp/a.txt",
        &target,
    ] {
        for id in [a, e] {
            edit(&mut s, id, url, "مرحبا & <world>");
        }
        let xml = write_drawio(&s).unwrap();
        let round = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let p = &round.pages()[0];
        assert_eq!(p.link_cell(&target[1..]), Some(p.nodes[1].id));
        for id in [p.nodes[0].id, p.edges[0].id] {
            let data = round.cell_data(0, id).unwrap();
            assert_eq!(value(data.clone(), "link"), url);
            assert_eq!(value(data, "tooltip"), "مرحبا & <world>");
        }
    }
    for id in [a, e] {
        edit(&mut s, id, "", "");
    }
    let xml = write_drawio(&s).unwrap();
    assert!(!xml.contains(" link=") && !xml.contains(" tooltip="));
}

#[test]
fn subpage_has_a_return_path_and_one_history_step() {
    let (mut s, a, b, _) = sample();
    edit(&mut s, a, "https://example.org", "process");
    let before = write_drawio(&s).unwrap();
    assert!(s.create_subpage(0, &[999], &[], "Bad", "Back").is_err());
    assert_eq!(write_drawio(&s).unwrap(), before);
    assert_eq!(
        s.create_subpage(0, &[a, b], &[], "Detail", "Back to parent page")
            .unwrap(),
        1
    );
    let after = write_drawio(&s).unwrap();
    assert!(s.undo());
    assert_eq!(write_drawio(&s).unwrap(), before);
    assert!(s.redo());
    assert_eq!(write_drawio(&s).unwrap(), after);
    let round = DiagramSession::from_drawio(after.as_bytes()).unwrap();
    let pages = round.pages();
    assert_eq!(pages[1].edges.len(), 1);
    assert_eq!(pages[1].nodes.len(), 3);
    let back = pages[1]
        .nodes
        .iter()
        .find(|n| n.label == "Back to parent page")
        .unwrap();
    for (page, id, dest) in [(0, pages[0].nodes[0].id, 1), (1, back.id, 0)] {
        assert_eq!(
            value(round.cell_data(page, id).unwrap(), "link"),
            format!("data:page/id,{}", pages[dest].diagram_id().unwrap())
        );
    }
    assert_eq!(
        value(round.cell_data(0, pages[0].nodes[0].id).unwrap(), "tooltip"),
        "process"
    );
}

#[test]
fn edit_original_ids_and_legacy_cell_attributes() {
    for cell in [
        r#"<UserObject id="box" label="A" link="old" tooltip="tip" other="keep"><mxCell vertex="1" parent="1"><mxGeometry width="80" height="40" as="geometry"/></mxCell></UserObject>"#,
        r#"<mxCell id="box" vertex="1" parent="1" value="A" link="old" tooltip="tip" other="keep"><mxGeometry width="80" height="40" as="geometry"/></mxCell>"#,
    ] {
        let xml = format!(
            r#"<mxfile><diagram name="P"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cell}</root></mxGraphModel></diagram></mxfile>"#
        );
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let id = s.pages()[0].link_cell("box").unwrap();
        assert_eq!(value(s.cell_data(0, id).unwrap(), "link"), "old");
        edit(&mut s, id, "#box", "new");
        let saved = write_drawio(&s).unwrap();
        assert!(!saved.contains("link=\"old\""));
        assert!(saved.contains("other=\"keep\""));
        let mut s = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        let id = s.pages()[0].link_cell("box").unwrap();
        edit(&mut s, id, "", "");
        let saved = write_drawio(&s).unwrap();
        assert!(!saved.contains(" link=") && !saved.contains(" tooltip="));
        s.create_subpage(0, &[id], &[], "Child", "Back").unwrap();
        let round = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
        assert!(round.pages()[0].diagram_id().is_some());
    }
}
