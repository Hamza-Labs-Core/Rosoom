// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2, Item,
    edit::{DiagramSession, Layer, NodeKind, Port},
    write::{write_drawio, write_svg},
};

#[test]
fn bilingual_contracts_round_trip() -> anyhow::Result<()> {
    for (dark, light) in [
        (
            include_str!("../../docs/اعتماد_العقود.drawio"),
            include_str!("../../docs/light/اعتماد_العقود.drawio"),
        ),
        (
            include_str!("../../docs/Contract_approval.drawio"),
            include_str!("../../docs/light/Contract_approval.drawio"),
        ),
    ] {
        assert_eq!(dark.matches("strokeColor=#4B5563;").count(), 6);
        assert_eq!(
            dark.replace("strokeColor=#4B5563;", "strokeColor=#B8C2D0;"),
            light
        );
        for bytes in [dark.as_bytes(), light.as_bytes()] {
            let session = DiagramSession::from_drawio(bytes)?;
            let page = &session.pages()[0];
            assert_eq!(
                (page.nodes.len(), page.edges.len(), page.layers.len()),
                (9, 10, 2)
            );
            assert!(
                page.edges
                    .iter()
                    .all(|e| e.curved && e.layer == 1 && e.stroke.end_arrow)
            );
            assert!(page.edges.iter().any(|e| !e.stroke.dash.is_empty()));
            assert!(page.nodes[0].label.contains('\n'));
            assert_eq!(page.nodes[0].radius, Some(10.));
            assert!(
                page.lower()?
                    .items
                    .iter()
                    .any(|i| matches!(i,Item::Text(t) if t.bold && t.font=="Alexandria"))
            );
            let reopened = DiagramSession::from_drawio(write_drawio(&session)?.as_bytes())?;
            assert_eq!(reopened.pages(), session.pages());
            assert!(write_svg(&session, 0)?.contains("font-weight=\"700\""));
        }
    }
    Ok(())
}

#[test]
fn layers_and_paths_survive_edit_history_and_save() -> anyhow::Result<()> {
    let mut s = DiagramSession::new_blank(600., 400.)?;
    let a = s.add_node(
        0,
        NodeKind::RoundedRect,
        Box2::new(20., 20., 120., 60.),
        "Check\n2 days",
    )?;
    let b = s.add_node(
        0,
        NodeKind::Diamond,
        Box2::new(320., 220., 120., 60.),
        "Sign?",
    )?;
    s.set_radius(0, a, 14.)?;
    let mut l = Layer {
        name: "A & B".into(),
        hidden: false,
        locked: false,
    };
    s.change_layer(0, 1, l.clone())?;
    let id = s.insert_edge(0, 1, (a, Port::East), (b, Port::West), (true, false), "")?;
    s.set_curve(0, id, true)?;
    s.toggle_dash(0, id)?;
    let path = s.resolve_edge_points(0, id).unwrap();
    assert_eq!(path[0], (140., 50.));
    assert_eq!(path.last(), Some(&(320., 250.)));
    assert!(path.len() > 10);
    l.hidden = true;
    l.locked = true;
    l.name = "Review".into();
    s.change_layer(0, 1, l)?;
    assert!(s.delete_edge(0, id).is_err());
    assert!(
        !s.pages()[0]
            .lower()?
            .items
            .iter()
            .any(|i| matches!(i, Item::Connector { .. }))
    );
    assert!(s.undo());
    assert!(s.redo());
    let xml = write_drawio(&s)?.replace("<mxGraphModel ", "<mxGraphModel background=\"#FFEEDD\" ");
    let restored = DiagramSession::from_drawio(xml.as_bytes())?;
    assert_eq!(
        restored.pages()[0].background_color(),
        Some([255, 238, 221, 255])
    );
    assert_eq!(restored.pages()[0].layers, s.pages()[0].layers);
    assert_eq!(restored.pages()[0].nodes[0].radius, Some(14.));
    let again = DiagramSession::from_drawio(write_drawio(&restored)?.as_bytes())?;
    assert_eq!(again.pages(), restored.pages());
    Ok(())
}
