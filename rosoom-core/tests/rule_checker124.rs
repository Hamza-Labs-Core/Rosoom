// SPDX-License-Identifier: MPL-2.0
//! Flowchart & BPMN diagram rule checker (#124):
//! loose connectors, steps without entry or exit, decisions/gateways missing
//! branch labels or with only 1 branch, start with incoming, end with outgoing,
//! unlabelled shapes, bilingual messages, and draw.io-compatible ignore persistence.
use rosoom_core::{
    Box2,
    edit::{Cell, DiagramRule, DiagramSession, NodeKind, Port, RouteKind, Terminal},
    panel,
    write::write_drawio,
};

fn add_bpmn(s: &mut DiagramSession, key: &str, x: f32, y: f32, label: &str) -> u64 {
    let entry = rosoom_core::shapes::LIBRARY
        .iter()
        .find(|e| e.key == key)
        .unwrap();
    s.insert_panel_node(
        0,
        0,
        &panel::Row::Shape(entry),
        Box2::new(x, y, 100., 60.),
        label,
    )
    .unwrap()
}

#[test]
fn detects_all_flowchart_and_bpmn_rule_violations_with_bilingual_messages() {
    let mut s = DiagramSession::new_blank(1400., 900.).unwrap();

    // 1. BPMN start event with an incoming edge
    let pre = add_bpmn(&mut s, "bpmnUser", 40., 40., "Pre");
    let start = add_bpmn(&mut s, "bpmnStart", 200., 40., "Start");
    s.add_edge(0, (pre, Port::East), (start, Port::West), false, "")
        .unwrap();

    // 2. Decision with 2 outgoing branches missing branch labels
    let decision = s
        .add_node(
            0,
            NodeKind::Diamond,
            Box2::new(380., 30., 120., 80.),
            "Approved?",
        )
        .unwrap();
    s.add_edge(0, (start, Port::East), (decision, Port::West), false, "")
        .unwrap();

    // 3. Process step without exit
    let dead_end = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(580., 20., 140., 60.),
            "Archive",
        )
        .unwrap();
    // Unlabelled branch 1 -> dead_end
    s.add_edge(
        0,
        (decision, Port::North),
        (dead_end, Port::West),
        false,
        "",
    )
    .unwrap();

    // 4. BPMN end event with an outgoing edge
    let end_ev = add_bpmn(&mut s, "bpmnEnd", 580., 120., "Done");
    // Unlabelled branch 2 -> end_ev
    s.add_edge(0, (decision, Port::South), (end_ev, Port::West), false, "")
        .unwrap();
    let after_end = s
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(780., 120., 140., 60.),
            "After end",
        )
        .unwrap();
    s.add_edge(0, (end_ev, Port::East), (after_end, Port::West), false, "")
        .unwrap();

    // 5. Gateway with only 1 outgoing branch (and 1 incoming)
    let single_gw = add_bpmn(&mut s, "bpmnXor", 40., 260., "Check");
    let gw_in = add_bpmn(&mut s, "bpmnStart", 40., 170., "Begin 2");
    let gw_out = add_bpmn(&mut s, "bpmnEnd", 240., 260., "End 2");
    s.add_edge(0, (gw_in, Port::South), (single_gw, Port::North), false, "")
        .unwrap();
    s.add_edge(
        0,
        (single_gw, Port::East),
        (gw_out, Port::West),
        false,
        "Yes",
    )
    .unwrap();

    // 6. Unlabelled process step (also without entry or exit)
    let blank_step = s
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(40., 420., 140., 60.),
            "   ",
        )
        .unwrap();

    // 7. Loose / unconnected connector
    let loose_edge = s
        .connect(
            0,
            0,
            Terminal::Node(after_end, Port::East),
            Terminal::Point(1040., 150.),
            RouteKind::Straight,
            "Loose",
        )
        .unwrap();

    let findings = s.check_rules(None);
    let has =
        |cell: Cell, rule: DiagramRule| findings.iter().any(|f| f.cell == cell && f.rule == rule);

    assert!(has(Cell::Shape(pre), DiagramRule::StepWithoutEntry));
    assert!(has(Cell::Shape(start), DiagramRule::StartWithIncoming));
    assert!(has(
        Cell::Shape(decision),
        DiagramRule::GatewayMissingBranchLabels
    ));
    assert!(has(Cell::Shape(dead_end), DiagramRule::StepWithoutExit));
    assert!(has(Cell::Shape(end_ev), DiagramRule::EndWithOutgoing));
    assert!(has(
        Cell::Shape(single_gw),
        DiagramRule::GatewaySingleBranch
    ));
    assert!(has(Cell::Shape(blank_step), DiagramRule::UnlabelledShape));
    assert!(has(Cell::Line(loose_edge), DiagramRule::LooseConnector));

    // Every finding carries non-empty English AND Arabic messages.
    for f in &findings {
        assert!(!f.message_en.trim().is_empty(), "{f:?}");
        assert!(!f.message_ar.trim().is_empty(), "{f:?}");
    }
}

#[test]
fn valid_parallel_and_merge_gateways_pass_and_ignores_persist_in_drawio() {
    let mut s = DiagramSession::new_blank(1200., 600.).unwrap();
    let start = add_bpmn(&mut s, "bpmnStart", 40., 120., "Start");
    // Parallel split gateway needs no Yes/No branch labels!
    let split = add_bpmn(&mut s, "mxgraph.bpmn.gateway2", 200., 120., "Split");
    let t1 = add_bpmn(&mut s, "bpmnUser", 380., 40., "Task A");
    let t2 = add_bpmn(&mut s, "bpmnService", 380., 200., "Task B");
    // Merge gateway has 2 incoming and 1 outgoing — valid join!
    let join = add_bpmn(&mut s, "mxgraph.bpmn.gateway2", 560., 120., "Join");
    let end_ev = add_bpmn(&mut s, "bpmnEnd", 740., 120., "Finish");

    s.add_edge(0, (start, Port::East), (split, Port::West), false, "")
        .unwrap();
    s.add_edge(0, (split, Port::North), (t1, Port::West), false, "")
        .unwrap();
    s.add_edge(0, (split, Port::South), (t2, Port::West), false, "")
        .unwrap();
    s.add_edge(0, (t1, Port::East), (join, Port::North), false, "")
        .unwrap();
    s.add_edge(0, (t2, Port::East), (join, Port::South), false, "")
        .unwrap();
    s.add_edge(0, (join, Port::East), (end_ev, Port::West), false, "")
        .unwrap();

    assert!(
        s.check_rules(None).is_empty(),
        "valid BPMN flow must report zero violations: {:?}",
        s.check_rules(None)
    );

    // Now add two intentional findings: an unlabelled step without exit and another unlabelled step.
    let orphan1 = s
        .add_node(0, NodeKind::Rectangle, Box2::new(40., 360., 120., 60.), "")
        .unwrap();
    let orphan2 = s
        .add_node(0, NodeKind::Rectangle, Box2::new(240., 360., 120., 60.), "")
        .unwrap();
    s.add_edge(0, (start, Port::South), (orphan1, Port::North), false, "")
        .unwrap();
    s.add_edge(0, (start, Port::South), (orphan2, Port::North), false, "")
        .unwrap();

    // Ignore StepWithoutExit ONLY on orphan1, and ignore UnlabelledShape across the whole page.
    assert!(
        s.ignore_finding(0, Cell::Shape(orphan1), DiagramRule::StepWithoutExit)
            .unwrap()
    );
    assert!(s.ignore_rule(0, DiagramRule::UnlabelledShape).unwrap());

    let remaining = s.check_rules(Some(0));
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].cell, Cell::Shape(orphan2));
    assert_eq!(remaining[0].rule, DiagramRule::StepWithoutExit);

    // Round-trip through .drawio keeps both the cell ignore and the page rule ignore!
    let xml = write_drawio(&s).unwrap();
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(
        reopened.ignored_rules(0),
        vec![DiagramRule::UnlabelledShape]
    );
    assert_eq!(reopened.check_rules(Some(0)).len(), 1);

    // Undo / clear restores findings cleanly.
    let mut reopened = reopened;
    assert!(reopened.clear_ignored_rules(0).unwrap());
    assert!(reopened.check_rules(Some(0)).len() >= 4);
}
