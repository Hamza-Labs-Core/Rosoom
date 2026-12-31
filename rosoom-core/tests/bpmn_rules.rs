// SPDX-License-Identifier: MPL-2.0
//! The checks for BPMN 2.0: which flows go where. Dashed lines and lanes of
//! other diagrams are left alone, and the first eight checks stay as they were.
use rosoom_core::{
    edit::{Cell, DiagramRule, DiagramSession},
    write::write_drawio,
};

const TASK: &str = "shape=mxgraph.bpmn.task2;whiteSpace=wrap;rectStyle=rounded;size=10;html=1;container=1;expand=0;collapsible=0;taskMarker=user;";
const POOL: &str = "swimlane;startSize=20;horizontal=0;html=1;";
const SEQUENCE: &str = "endArrow=blockThin;endFill=1;html=1;";
const MESSAGE: &str = "dashed=1;dashPattern=8 4;endArrow=blockThin;endFill=1;startArrow=oval;startFill=0;startSize=8;html=1;";
const ASSOCIATION: &str = "dashed=1;dashPattern=1 3;strokeWidth=2;endArrow=none;html=1;";

fn event(outline: &str, symbol: &str) -> String {
    format!(
        "shape=mxgraph.bpmn.event;perimeter=ellipsePerimeter;html=1;outline={outline};symbol={symbol};"
    )
}

fn shape(id: &str, parent: &str, style: &str, [x, y, w, h]: [i32; 4]) -> String {
    format!(
        r#"<mxCell id="{id}" value="{id}" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
    )
}

fn line(id: &str, style: &str, from: &str, to: &str) -> String {
    format!(
        r#"<mxCell id="{id}" value="{id}" style="{style}" edge="1" parent="1" source="{from}" target="{to}"><mxGeometry relative="1" as="geometry"/></mxCell>"#
    )
}

fn open(cells: &[String]) -> DiagramSession {
    let xml = format!(
        r#"<mxfile><diagram id="p" name="P"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}</root></mxGraphModel></diagram></mxfile>"#,
        cells.concat()
    );
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

/// The new findings, each with the label of its shape or line.
fn found(s: &DiagramSession) -> Vec<(String, &'static str)> {
    let page = &s.pages()[0];
    let name = |cell: Cell| match cell {
        Cell::Shape(id) => page
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .label
            .clone(),
        Cell::Line(id) => page
            .edges
            .iter()
            .find(|e| e.id == id)
            .unwrap()
            .label
            .clone(),
    };
    let old = [
        "loose-connector",
        "no-entry",
        "no-exit",
        "gateway-labels",
        "gateway-branches",
        "start-incoming",
        "end-outgoing",
        "unlabelled-shape",
    ];
    let mut all: Vec<_> = s
        .check_rules(None)
        .into_iter()
        .filter(|f| !old.contains(&f.rule.code()))
        .map(|f| {
            assert!(!f.message_en.is_empty() && f.message_en.is_ascii());
            assert!(
                f.message_ar
                    .contains(|c: char| ('\u{620}'..'\u{64B}').contains(&c))
            );
            (name(f.cell), f.rule.code())
        })
        .collect();
    all.sort();
    all
}

fn is(found: &[(String, &str)], expected: &[(&str, &str)]) {
    let found: Vec<_> = found.iter().map(|(a, b)| (a.as_str(), *b)).collect();
    assert_eq!(found, expected);
}

/// Two pools, with two tasks in each.
fn pools() -> Vec<String> {
    vec![
        shape("Shop", "1", POOL, [20, 20, 500, 140]),
        shape("Order", "Shop", TASK, [60, 40, 100, 60]),
        shape("Pack", "Shop", TASK, [260, 40, 100, 60]),
        shape("Bank", "1", POOL, [20, 200, 500, 140]),
        shape("Check", "Bank", TASK, [60, 40, 100, 60]),
        shape("Pay", "Bank", TASK, [260, 40, 100, 60]),
    ]
}

#[test]
fn flows_know_the_borders_of_a_pool() {
    let mut cells = pools();
    cells.extend([
        line("inside", SEQUENCE, "Order", "Pack"),
        line("across", SEQUENCE, "Order", "Check"),
        line("mail", MESSAGE, "Pack", "Pay"),
        line("note", MESSAGE, "Check", "Pay"),
        line("link", ASSOCIATION, "Order", "Pay"),
    ]);
    is(
        &found(&open(&cells)),
        &[
            ("across", "sequence-across-pools"),
            ("note", "message-inside-pool"),
        ],
    );
}

#[test]
fn a_message_can_start_and_follow_a_process() {
    let mut cells = pools();
    cells.extend([
        shape(
            "Go",
            "Shop",
            &event("standard", "message"),
            [10, 50, 40, 40],
        ),
        shape("Done", "Bank", &event("end", "message"), [420, 50, 40, 40]),
        line("start", SEQUENCE, "Go", "Order"),
        line("finish", SEQUENCE, "Pay", "Done"),
        line("reply", MESSAGE, "Done", "Go"),
    ]);
    let codes: Vec<_> = open(&cells)
        .check_rules(None)
        .into_iter()
        .map(|f| f.rule.code())
        .collect();
    assert!(!codes.contains(&"start-incoming"), "{codes:?}");
    assert!(!codes.contains(&"end-outgoing"), "{codes:?}");
}

#[test]
fn an_event_gateway_leads_to_events() {
    let gateway = "shape=mxgraph.bpmn.gateway2;perimeter=rhombusPerimeter;html=1;background=none;outline=catching;symbol=multiple;gwType=none;";
    let receive = TASK.replace("taskMarker=user", "taskMarker=receive");
    let unnamed = |id: &str, to: &str| {
        line(id, SEQUENCE, "Wait", to).replace(&format!(r#"value="{id}""#), r#"value="""#)
    };
    let cells = [
        shape("Before", "1", TASK, [20, 100, 100, 60]),
        shape("Wait", "1", gateway, [200, 100, 50, 50]),
        shape("Timer", "1", &event("catching", "timer"), [340, 20, 40, 40]),
        shape("Letter", "1", &receive, [340, 100, 100, 60]),
        shape("Work", "1", TASK, [340, 200, 100, 60]),
        line("a", SEQUENCE, "Before", "Wait"),
        unnamed("b", "Timer"),
        unnamed("c", "Letter"),
    ];
    // The events say which way it goes, so the lines need no label.
    let good = open(&cells);
    is(&found(&good), &[]);
    let labels = |s: &DiagramSession| {
        let mut all = s.check_rules(None).into_iter();
        all.any(|f| f.rule == DiagramRule::GatewayMissingBranchLabels)
    };
    assert!(!labels(&good));
    let mut cells = cells.to_vec();
    cells.push(line("x", SEQUENCE, "Wait", "Work"));
    is(&found(&open(&cells)), &[("Wait", "event-gateway-target")]);
}

#[test]
fn a_boundary_event_only_starts_a_flow() {
    let undo = TASK.replace("taskMarker=user", "taskMarker=user;isLoopComp=1");
    let base = [
        shape("Book", "1", TASK, [20, 100, 100, 60]),
        shape("Late", "1", &event("boundInt", "timer"), [40, 145, 30, 30]),
        shape(
            "Undo",
            "1",
            &event("boundInt", "compensation"),
            [80, 145, 30, 30],
        ),
        shape("Remind", "1", TASK, [20, 260, 100, 60]),
        shape("Cancel", "1", &undo, [200, 260, 100, 60]),
        line("late", SEQUENCE, "Late", "Remind"),
    ];
    let with = |more: &[String]| found(&open(&[&base[..], more].concat()));
    is(&with(&[line("undo", ASSOCIATION, "Undo", "Cancel")]), &[]);
    is(
        &with(&[
            line("undo", SEQUENCE, "Undo", "Cancel"),
            line("back", SEQUENCE, "Remind", "Late"),
        ]),
        &[
            ("Late", "boundary-incoming"),
            ("Undo", "compensation-sequence"),
        ],
    );
}

#[test]
fn empty_pools_and_sub_processes_are_found() {
    let open_sub = TASK.replace(
        "taskMarker=user",
        "taskMarker=abstract;bpmnShapeType=subprocess",
    );
    let closed = format!("{open_sub}isLoopSub=1;");
    let mut cells = pools();
    cells.extend([
        shape("Empty", "1", POOL, [20, 400, 500, 140]),
        shape("Lane", "Empty", POOL, [20, 0, 480, 140]),
        shape("Open", "1", &open_sub, [600, 20, 200, 120]),
        shape("Closed", "1", &closed, [600, 200, 200, 120]),
        shape("Full", "1", &open_sub, [600, 400, 200, 120]),
        shape("Step", "Full", TASK, [20, 20, 100, 60]),
        // A closed pool, which only gets messages.
        shape("Partner", "1", POOL, [20, 600, 500, 60]),
        shape("Side", "Partner", POOL, [20, 0, 480, 60]),
        line("mail", MESSAGE, "Pay", "Partner"),
    ]);
    is(
        &found(&open(&cells)),
        &[("Empty", "empty-container"), ("Open", "empty-container")],
    );
}

#[test]
fn other_diagrams_keep_their_dashes_and_lanes() {
    // Teams in lanes, with a dashed line in one of them and lines between.
    let plain = "rounded=1;whiteSpace=wrap;html=1;";
    let cells = [
        shape("Team A", "1", POOL, [20, 20, 500, 140]),
        shape("One", "Team A", plain, [60, 40, 100, 60]),
        shape("Two", "Team A", plain, [260, 40, 100, 60]),
        shape("Team B", "1", POOL, [20, 200, 500, 140]),
        shape("Three", "Team B", plain, [60, 40, 100, 60]),
        shape(
            "List",
            "1",
            "swimlane;startSize=26;html=1;",
            [600, 20, 160, 80],
        ),
        line("a", "dashed=1;html=1;", "One", "Two"),
        line("b", "html=1;", "Two", "Three"),
    ];
    is(&found(&open(&cells)), &[]);
}

#[test]
fn a_new_check_can_be_ignored_in_the_file() {
    let mut cells = pools();
    cells.push(line("across", SEQUENCE, "Order", "Check"));
    let mut s = open(&cells);
    let finding = s
        .check_rules(None)
        .into_iter()
        .find(|f| f.rule.code() == "sequence-across-pools")
        .expect("no finding");
    let again = |s: &DiagramSession| {
        DiagramSession::from_drawio(write_drawio(s).unwrap().as_bytes()).unwrap()
    };
    let mut page = again(&s);
    assert!(s.ignore_finding(0, finding.cell, finding.rule).unwrap());
    is(&found(&again(&s)), &[]);
    assert!(page.ignore_rule(0, finding.rule).unwrap());
    let page = again(&page);
    assert_eq!(page.ignored_rules(0), [finding.rule]);
    is(&found(&page), &[]);
}

#[test]
fn every_check_has_a_code_of_its_own() {
    let codes: Vec<_> = DiagramRule::ALL.iter().map(|rule| rule.code()).collect();
    // Files have these in them.
    assert_eq!(
        codes[..8],
        [
            "loose-connector",
            "no-entry",
            "no-exit",
            "gateway-labels",
            "gateway-branches",
            "start-incoming",
            "end-outgoing",
            "unlabelled-shape",
        ]
    );
    assert_eq!(
        codes[8..],
        [
            "sequence-across-pools",
            "message-inside-pool",
            "event-gateway-target",
            "boundary-incoming",
            "compensation-sequence",
            "empty-container",
        ]
    );
}

fn codes(cells: &[String]) -> Vec<&'static str> {
    let findings = open(cells).check_rules(None);
    findings.into_iter().map(|f| f.rule.code()).collect()
}

/// A pool whose steps nobody knows is drawn empty.
#[test]
fn a_closed_pool_sends_and_gets_messages() {
    let steps = |parent: &str| {
        [
            shape(
                "Go",
                parent,
                &event("standard", "message"),
                [30, 50, 40, 40],
            ),
            shape("Order", parent, TASK, [120, 40, 100, 60]),
            shape("Done", parent, &event("end", "message"), [300, 50, 40, 40]),
            line("first", SEQUENCE, "Go", "Order"),
            line("last", SEQUENCE, "Order", "Done"),
            shape("Client", "1", POOL, [20, 300, 500, 60]),
        ]
    };
    // With and without a pool around the steps.
    for cells in [
        [
            &[shape("Shop", "1", POOL, [20, 20, 500, 140])][..],
            &steps("Shop"),
        ]
        .concat(),
        steps("1").to_vec(),
    ] {
        // The circle of a message can be missing.
        for message in [
            MESSAGE,
            "dashed=1;dashPattern=8 4;endArrow=blockThin;html=1;",
        ] {
            let mut cells = cells.clone();
            cells.push(line("ask", message, "Client", "Go"));
            cells.push(line("answer", message, "Done", "Client"));
            let found = codes(&cells);
            for code in [
                "start-incoming",
                "end-outgoing",
                "sequence-across-pools",
                "message-inside-pool",
                "empty-container",
            ] {
                assert!(!found.contains(&code), "{found:?}");
            }
        }
        // Only messages go there.
        let mut cells = cells.clone();
        cells.push(line("wrong", SEQUENCE, "Order", "Client"));
        is(&found(&open(&cells)), &[("wrong", "sequence-across-pools")]);
    }
}

#[test]
fn empty_lanes_of_other_diagrams_are_left_alone() {
    let plain = "swimlane;startSize=26;html=1;";
    let cells = [
        shape("Orders", "1", plain, [20, 20, 160, 80]),
        shape("Customers", "1", plain, [300, 20, 160, 80]),
        shape("Note", "1", "rounded=0;html=1;", [600, 20, 160, 80]),
        line("a", "html=1;", "Orders", "Customers"),
        line("b", "dashed=1;html=1;", "Customers", "Orders"),
        line("c", "html=1;", "Customers", "Note"),
    ];
    is(&found(&open(&cells)), &[]);
}

/// The rules for all that comes after an event-based gateway together.
#[test]
fn what_an_event_gateway_waits_for_belongs_together() {
    let gateway = "shape=mxgraph.bpmn.gateway2;perimeter=rhombusPerimeter;html=1;background=none;outline=catching;symbol=multiple;gwType=none;";
    let receive = TASK.replace("taskMarker=user", "taskMarker=receive");
    let catching =
        |id: &str, symbol: &str, y| shape(id, "1", &event("catching", symbol), [340, y, 40, 40]);
    let base = [
        shape("Before", "1", TASK, [20, 100, 100, 60]),
        shape("Wait", "1", gateway, [200, 100, 50, 50]),
        catching("Timer", "timer", 20),
        line("a", SEQUENCE, "Before", "Wait"),
        line("b", SEQUENCE, "Wait", "Timer"),
    ];
    let letter = [
        shape("Letter", "1", &receive, [340, 200, 100, 60]),
        line("c", SEQUENCE, "Wait", "Letter"),
    ];
    let mail = [
        catching("Mail", "message", 100),
        line("d", SEQUENCE, "Wait", "Mail"),
    ];
    let with = |more: &[&[String]]| {
        let cells = [&base[..], &more.concat()].concat();
        found(&open(&cells))
    };
    let wrong = [("Wait", "event-gateway-target")];
    is(&with(&[&letter]), &[]);
    is(&with(&[&mail]), &[]);
    // The task and the event would wait for the same message.
    is(&with(&[&letter, &mail]), &wrong);
    // Nothing else leads there, but a message comes from outside.
    is(
        &with(&[&mail, &[line("e", SEQUENCE, "Before", "Mail")]]),
        &wrong,
    );
    let client = [
        shape("Client", "1", POOL, [20, 500, 500, 60]),
        line("f", MESSAGE, "Client", "Mail"),
        line("g", ASSOCIATION, "Before", "Mail"),
    ];
    is(&with(&[&mail, &client]), &[]);
    // The task has no event on its border, wherever the file keeps that.
    let late = event("boundInt", "timer");
    for (parent, place) in [("1", [360, 245, 30, 30]), ("Letter", [20, 45, 30, 30])] {
        let late = [shape("Late", parent, &late, place)];
        is(&with(&[&letter, &late]), &wrong);
    }
    let apart = [
        shape("Other", "1", TASK, [600, 200, 100, 60]),
        shape("Late", "1", &late, [620, 245, 30, 30]),
    ];
    is(&with(&[&letter, &apart]), &[]);
    // It cannot wait for several events at the same time.
    let several = [
        catching("All", "parallelMultiple", 300),
        line("h", SEQUENCE, "Wait", "All"),
    ];
    is(&with(&[&several]), &wrong);
}

/// A closed pool tells what the next one is, wherever their lines are in the
/// file.
#[test]
fn closed_pools_are_known_by_each_other() {
    let message = "dashed=1;dashPattern=8 4;endArrow=blockThin;html=1;";
    let shapes = [
        shape("Go", "1", &event("standard", "message"), [30, 50, 40, 40]),
        shape("Client", "1", POOL, [20, 200, 500, 60]),
        shape("Bank", "1", POOL, [20, 300, 500, 60]),
        shape("Shop", "1", POOL, [20, 400, 500, 60]),
    ];
    let mut lines = vec![
        line("ask", message, "Client", "Go"),
        line("one", SEQUENCE, "Client", "Bank"),
        line("two", SEQUENCE, "Bank", "Shop"),
    ];
    for _ in 0..2 {
        is(
            &found(&open(&[&shapes[..], &lines].concat())),
            &[
                ("one", "sequence-across-pools"),
                ("two", "sequence-across-pools"),
            ],
        );
        lines.reverse();
    }
    // Without a step of BPMN these are only lanes.
    is(&found(&open(&[&shapes[1..], &lines[1..]].concat())), &[]);
}
