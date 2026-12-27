// SPDX-License-Identifier: MPL-2.0
//! Moving connectors (`flowAnimation=1`) and step-by-step presentation (#117):
//! dash offset animation, SVG CSS animation with reduced-motion media query,
//! RTL reading-order steps, explicit step/tag/layer steps, and draw.io round-trip.
use rosoom_core::{
    Box2,
    edit::{Cell, DiagramSession, NodeKind, Port, StepSource},
    write::{write_drawio, write_svg},
};

fn open(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

#[test]
fn flow_animation_parses_advances_dash_phase_and_emits_svg_css() {
    let xml = r##"<mxfile><diagram id="p1" name="Flow"><mxGraphModel pageWidth="800" pageHeight="400"><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="a" value="Source" style="rounded=1;html=0;" vertex="1" parent="1"><mxGeometry x="40" y="80" width="140" height="60" as="geometry"/></mxCell>
      <mxCell id="b" value="Target" style="rounded=1;html=0;" vertex="1" parent="1"><mxGeometry x="380" y="80" width="140" height="60" as="geometry"/></mxCell>
      <mxCell id="e1" value="" style="edgeStyle=orthogonalEdgeStyle;html=0;flowAnimation=1;flowAnimationDuration=600;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell>
      <mxCell id="e2" value="" style="edgeStyle=none;html=0;dashed=1;dashPattern=10 6;flowAnimation=1;flowAnimationDirection=reverse;" edge="1" parent="1" source="b" target="a"><mxGeometry relative="1" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"##;

    let session = open(xml);
    let page = &session.pages()[0];
    assert!(page.has_flow_animation());

    let anim1 = page.edges[0].flow_animation().expect("e1 animated");
    assert_eq!(anim1.duration_ms, 600.0);
    assert!(!anim1.reverse);

    let anim2 = page.edges[1].flow_animation().expect("e2 animated");
    assert_eq!(anim2.duration_ms, 500.0);
    assert!(anim2.reverse);

    // Phase 0 vs Phase 150ms produce distinct dash offsets in opposite directions
    // and move the actual emitted vector dash geometry along the connector shaft.
    let at_zero = page.with_flow_phase(0.0);
    let at_quarter = page.with_flow_phase(150.0);
    assert_ne!(
        at_zero.edges[0].stroke.dash_offset,
        at_quarter.edges[0].stroke.dash_offset
    );
    assert!(
        at_quarter.edges[0].stroke.dash_offset < 0.0,
        "forward flow shifts stroke-dashoffset negative"
    );
    assert!(
        at_quarter.edges[1].stroke.dash_offset > 0.0,
        "reverse flow shifts stroke-dashoffset positive"
    );

    let lowered_zero = at_zero.lower().unwrap();
    let lowered_quarter = at_quarter.lower().unwrap();
    assert_ne!(lowered_zero.items, lowered_quarter.items);

    // SVG export emits CSS @keyframes dash animation + prefers-reduced-motion media query,
    // and can still be parsed back by Rosoom's strict standalone SVG validator!
    let svg = write_svg(&session, 0).unwrap();
    assert!(svg.contains("@keyframes rosoom-flow"), "{svg}");
    assert!(svg.contains("prefers-reduced-motion: reduce"), "{svg}");
    assert!(svg.contains("stroke-dasharray="), "{svg}");
    rosoom_core::parse(svg.as_bytes()).expect("animated SVG opens cleanly in viewer");

    // Round-trip through draw.io XML keeps flowAnimation attributes intact.
    let saved = write_drawio(&session).unwrap();
    assert!(saved.contains("flowAnimation=1"));
    assert!(saved.contains("flowAnimationDuration=600"));
    assert!(saved.contains("flowAnimationDirection=reverse"));
}

#[test]
fn toggling_flow_animation_is_undoable_and_round_trips() {
    let mut s = DiagramSession::new_blank(600., 400.).unwrap();
    let a = s
        .add_node(0, NodeKind::Rectangle, Box2::new(40., 60., 120., 60.), "A")
        .unwrap();
    let b = s
        .add_node(0, NodeKind::Rectangle, Box2::new(320., 60., 120., 60.), "B")
        .unwrap();
    let e = s
        .add_edge(0, (a, Port::East), (b, Port::West), false, "")
        .unwrap();
    assert!(!s.pages()[0].has_flow_animation());

    assert!(s.set_flow_animation(0, &[e], true).unwrap());
    assert!(s.pages()[0].has_flow_animation());
    assert!(!s.set_flow_animation(0, &[e], true).unwrap());

    let saved = write_drawio(&s).unwrap();
    let reopened = open(&saved);
    assert!(reopened.pages()[0].has_flow_animation());

    assert!(s.undo());
    assert!(!s.pages()[0].has_flow_animation());
    assert!(s.redo());
    assert!(s.pages()[0].has_flow_animation());

    assert!(s.set_flow_animation(0, &[e], false).unwrap());
    assert!(!s.pages()[0].has_flow_animation());
}

#[test]
fn step_playback_follows_rtl_for_arabic_diagrams_and_ltr_for_english() {
    let mut s = DiagramSession::new_blank(900., 400.).unwrap();
    // Three shapes on the same row: left (x=60), middle (x=360), right (x=660).
    let left = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(60., 80., 160., 60.),
            "التسليم",
        )
        .unwrap();
    let mid = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(360., 80., 160., 60.),
            "المراجعة",
        )
        .unwrap();
    let right = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(660., 80., 160., 60.),
            "استلام الطلب",
        )
        .unwrap();
    let e1 = s
        .add_edge(0, (right, Port::West), (mid, Port::East), false, "")
        .unwrap();
    let e2 = s
        .add_edge(0, (mid, Port::West), (left, Port::East), false, "")
        .unwrap();

    let page = &s.pages()[0];
    assert!(page.is_rtl_flow(), "Arabic labels mark diagram flow as RTL");

    // In RTL, automatic steps go right -> middle -> left.
    let (source_rtl, steps_rtl) = page.presentation_steps(true);
    assert_eq!(source_rtl, StepSource::ReadingOrder);
    assert_eq!(steps_rtl.len(), 3);
    assert_eq!(steps_rtl[0].nodes, vec![right]);
    assert!(steps_rtl[0].edges.is_empty());
    assert_eq!(steps_rtl[1].nodes, vec![mid]);
    assert_eq!(steps_rtl[1].edges, vec![e1]);
    assert_eq!(steps_rtl[2].nodes, vec![left]);
    assert_eq!(steps_rtl[2].edges, vec![e2]);

    // Step 0 shows only the rightmost shape; Step 1 reveals middle + connector e1.
    let frame0 = page.at_step(0, true);
    assert_eq!(frame0.visible_nodes().count(), 1);
    assert_eq!(frame0.visible_edges().count(), 0);
    let frame1 = page.at_step(1, true);
    assert_eq!(frame1.visible_nodes().count(), 2);
    assert_eq!(frame1.visible_edges().count(), 1);

    // In LTR, automatic steps on the same row go left -> middle -> right.
    let (_, steps_ltr) = page.presentation_steps(false);
    assert_eq!(steps_ltr[0].nodes, vec![left]);
    assert_eq!(steps_ltr[1].nodes, vec![mid]);
    assert_eq!(steps_ltr[2].nodes, vec![right]);
}

#[test]
fn explicit_step_numbers_and_drawio_tags_round_trip_with_user_objects() {
    let xml = r#"<mxfile><diagram id="p1" name="Steps"><mxGraphModel pageWidth="800" pageHeight="400"><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <UserObject id="u1" label="Second" tags="important step2"><mxCell style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="40" y="60" width="120" height="60" as="geometry"/></mxCell></UserObject>
      <object id="u2" label="First" step="1"><mxCell style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="300" y="60" width="120" height="60" as="geometry"/></mxCell></object>
      <mxCell id="u3" value="Unassigned" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="540" y="60" width="120" height="60" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"#;

    let mut s = open(xml);
    let [n_second, n_first, n_third] = [0, 1, 2].map(|i| s.pages()[0].nodes[i].id);
    assert_eq!(s.cell_step(0, Cell::Shape(n_first)), Some(1));
    assert_eq!(s.cell_step(0, Cell::Shape(n_second)), Some(2));
    assert_eq!(s.cell_step(0, Cell::Shape(n_third)), None);

    // Assign step 3 to u3 and update u1 to step 4 while keeping its "important" tag.
    assert!(
        s.set_cells_step(0, &[Cell::Shape(n_third)], Some(3))
            .unwrap()
    );
    assert!(
        s.set_cells_step(0, &[Cell::Shape(n_second)], Some(4))
            .unwrap()
    );

    let (source, steps) = s.pages()[0].presentation_steps(false);
    assert_eq!(source, StepSource::Explicit);
    assert_eq!(
        steps
            .iter()
            .map(|g| (g.number, g.nodes[0]))
            .collect::<Vec<_>>(),
        vec![(1, n_first), (3, n_third), (4, n_second)]
    );

    let saved = write_drawio(&s).unwrap();
    assert!(saved.contains("<UserObject "), "{saved}");
    assert!(saved.contains("important"), "{saved}");
    assert!(saved.contains("step4"), "{saved}");
    assert!(saved.contains("step=\"3\""), "{saved}");
    assert!(saved.contains("tags=\"step3\""), "{saved}");

    let reopened = open(&saved);
    let [r_second, r_first, r_third] = [0, 1, 2].map(|i| reopened.pages()[0].nodes[i].id);
    assert_eq!(reopened.cell_step(0, Cell::Shape(r_first)), Some(1));
    assert_eq!(reopened.cell_step(0, Cell::Shape(r_third)), Some(3));
    assert_eq!(reopened.cell_step(0, Cell::Shape(r_second)), Some(4));

    // Clearing step removes step attribute and stepN tag while preserving user tags.
    assert!(s.set_cells_step(0, &[Cell::Shape(n_second)], None).unwrap());
    assert_eq!(s.cell_step(0, Cell::Shape(n_second)), None);
    let data = s.cell_data(0, n_second).unwrap();
    assert_eq!(
        data.entries,
        vec![("tags".to_owned(), "important".to_owned())]
    );
}

#[test]
fn multi_layer_diagram_without_cell_steps_plays_layer_by_layer() {
    let xml = r#"<mxfile><diagram id="p1" name="Layers"><mxGraphModel pageWidth="800" pageHeight="400"><root>
      <mxCell id="0"/>
      <mxCell id="1" value="Base network" parent="0"/>
      <mxCell id="2" value="Failover path" parent="0"/>
      <mxCell id="a" value="Primary" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="40" y="60" width="120" height="60" as="geometry"/></mxCell>
      <mxCell id="b" value="Standby" style="rounded=0;html=0;" vertex="1" parent="2"><mxGeometry x="240" y="60" width="120" height="60" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"#;
    let s = open(xml);
    let (source, steps) = s.pages()[0].presentation_steps(false);
    assert_eq!(source, StepSource::Layers);
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0].label, "Base network");
    assert_eq!(steps[1].label, "Failover path");
}
