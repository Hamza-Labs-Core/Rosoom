// SPDX-License-Identifier: MPL-2.0
//! Diagrams as text: Mermaid flowcharts (`.mmd`) and Graphviz (`.dot`), opened
//! from other tools, written, and read back.
use rosoom_core::{
    Arrow, Box2,
    edit::{DiagramPage, DiagramSession, NodeKind, Port},
    import::{ImportSource, ImportedDiagram, import_diagram},
    parse,
    write::{write_dot, write_mermaid},
};

const MERMAID: &str = r##"---
title: "مسار الطلب"
---
%% written by hand
flowchart LR
    start([Start]) --> check{"Is it [ok] | fine; yes?"}
    check -->|نعم| store[("قاعدة #quot;البيانات#quot;")]
    check -. no .-> fix[Fix it<br/>now]
    fix ==> check
    subgraph team ["فريق المراجعة"]
        direction TB
        a((A)) --- b{{B}}
        b --> c[/C/]
    end
    store --> team
    d1 & d2 --> e[[E]]
    x1 <--> x2
    x1 --x x3 --o x4
    classDef hot fill:#fee2e2,stroke:#dc2626,color:#7f1d1d,stroke-width:3px
    class store,fix hot
    style e fill:#dcfce7
    linkStyle 0 stroke:#2563eb,stroke-width:4px
    click start href "https://example.invalid/a" "Open"
"##;

const DOT: &str = r##"// written by hand
strict digraph "خطوات" {
  rankdir=LR; node [shape=box, style="rounded,filled", fillcolor="#e0f2fe"];
  /* a block
     comment */
  start [label="Say \"hi\"\nthen go", shape=ellipse];
  check [label="قرار؟", shape=diamond];
  store [label="Data", shape=cylinder, color=red, penwidth=3];
  start -> check -> store [label="نعم", color="#2563eb"];
  check -> start [style=dashed, arrowhead=diamond, arrowtail=dot, dir=both];
  subgraph cluster_team {
    label="Team"; node [shape=hexagon];
    a; b;
    a -> b [arrowhead=none];
  }
  {c d} -> a;
  store:e -> "node with spaces":w;
}
"##;

fn import(text: &str, name: &str) -> ImportedDiagram {
    let imported = import_diagram(text.as_bytes(), Some(name)).unwrap();
    imported.expect("a known format")
}

fn page(session: &DiagramSession) -> &DiagramPage {
    &session.pages()[0]
}

fn id(page: &DiagramPage, label: &str) -> u64 {
    let found = page.nodes.iter().find(|n| n.label == label);
    found.unwrap_or_else(|| panic!("no shape {label}")).id
}

fn edge<'a>(page: &'a DiagramPage, from: &str, to: &str) -> &'a rosoom_core::edit::DiagramEdge {
    let (from, to) = (id(page, from), id(page, to));
    page.edges
        .iter()
        .find(|e| e.from_node.map(|t| t.0) == Some(from) && e.to_node.map(|t| t.0) == Some(to))
        .expect("connected")
}

/// Shapes, labels, connections and containers, without places.
fn outline(session: &DiagramSession) -> Vec<Vec<String>> {
    let pages = session.pages().iter();
    pages
        .map(|p| {
            let name = |id: u64| p.nodes.iter().find(|n| n.id == id).unwrap().label.clone();
            let mut all: Vec<String> = p
                .nodes
                .iter()
                .map(|n| {
                    let inside = n.group_id.map(name);
                    format!("{:?} {:?} in {inside:?}", n.kind, n.label)
                })
                .chain(p.edges.iter().map(|e| {
                    let end = |t: Option<(u64, Port)>| t.map(|(id, _)| name(id));
                    format!(
                        "{:?} -> {:?} {:?} {} {} {}",
                        end(e.from_node),
                        end(e.to_node),
                        e.label,
                        e.stroke.start_arrow,
                        e.stroke.end_arrow,
                        !e.stroke.dash.is_empty()
                    )
                }))
                .collect();
            all.sort();
            all.insert(0, p.name.clone());
            all
        })
        .collect()
}

#[test]
fn a_mermaid_flowchart_opens_for_editing() {
    let imported = import(MERMAID, "plan.mmd");
    assert_eq!(imported.source, ImportSource::Mermaid);
    assert!(
        imported.unsupported.is_empty(),
        "{:?}",
        imported.unsupported
    );
    assert!(imported.can_be_saved_back());
    let p = page(&imported.session);
    assert_eq!(p.name, "مسار الطلب");
    let kind = |label: &str| p.nodes.iter().find(|n| n.label == label).unwrap().kind;
    assert_eq!(kind("Start"), NodeKind::RoundedRect);
    assert_eq!(kind("Is it [ok] | fine; yes?"), NodeKind::Diamond);
    assert_eq!(kind("قاعدة \"البيانات\""), NodeKind::Cylinder);
    assert_eq!(kind("A"), NodeKind::Ellipse);
    assert_eq!(kind("C"), NodeKind::Parallelogram);
    let yes = edge(p, "Is it [ok] | fine; yes?", "قاعدة \"البيانات\"");
    assert_eq!((yes.label.as_str(), yes.rtl), ("نعم", Some(true)));
    let no = edge(p, "Is it [ok] | fine; yes?", "Fix it\nnow");
    assert_eq!(no.label, "no");
    assert!(!no.stroke.dash.is_empty() && no.stroke.end_arrow);
    assert!(!edge(p, "A", "B").stroke.end_arrow);
    let both = edge(p, "x1", "x2");
    assert!(both.stroke.start_arrow && both.stroke.end_arrow);
    assert_eq!(edge(p, "x1", "x3").stroke.end_kind, Arrow::Cross);
    assert_eq!(edge(p, "x3", "x4").stroke.end_kind, Arrow::Oval);
    edge(p, "d1", "E");
    edge(p, "d2", "E");
    edge(p, "قاعدة \"البيانات\"", "فريق المراجعة");
    let team = id(p, "فريق المراجعة");
    for label in ["A", "B", "C"] {
        let n = p.nodes.iter().find(|n| n.label == label).unwrap();
        assert_eq!(n.group_id, Some(team));
    }
    let hot = p.nodes.iter().find(|n| n.label == "Fix it\nnow").unwrap();
    assert_eq!(hot.fill, Some([0xFE, 0xE2, 0xE2, 255]));
    assert_eq!(hot.stroke, [0xDC, 0x26, 0x26, 255]);
    let first = edge(p, "Start", "Is it [ok] | fine; yes?");
    assert_eq!(first.stroke.color, [0x25, 0x63, 0xEB, 255]);
    assert_eq!(p.links(), {
        let b = p.nodes.iter().find(|n| n.label == "Start").unwrap().bounds;
        vec![(b, "https://example.invalid/a".to_owned())]
    });
    // From left to right, as the first line says, and nothing on top of another.
    let at = |label: &str| p.nodes.iter().find(|n| n.label == label).unwrap().bounds;
    assert!(at("Start").x < at("Is it [ok] | fine; yes?").x);
    let alone: Vec<Box2> = p
        .nodes
        .iter()
        .filter(|n| n.group_id.is_none())
        .map(|n| n.bounds)
        .collect();
    for (i, a) in alone.iter().enumerate() {
        for b in &alone[i + 1..] {
            let apart =
                a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
            assert!(apart, "{a:?} {b:?}");
        }
    }
    assert_eq!(parse(MERMAID.as_bytes()).unwrap().pages.len(), 1);
}

#[test]
fn a_graphviz_file_opens_for_editing() {
    for name in ["plan.dot", "plan.gv"] {
        let imported = import(DOT, name);
        assert_eq!(imported.source, ImportSource::Graphviz);
        assert!(
            imported.unsupported.is_empty(),
            "{:?}",
            imported.unsupported
        );
        let p = page(&imported.session);
        assert_eq!(p.name, "خطوات");
        let node = |label: &str| p.nodes.iter().find(|n| n.label == label).unwrap();
        assert_eq!(node("Say \"hi\"\nthen go").kind, NodeKind::Ellipse);
        assert_eq!(node("قرار؟").kind, NodeKind::Diamond);
        assert_eq!(node("Data").kind, NodeKind::Cylinder);
        assert_eq!(node("Data").stroke, [255, 0, 0, 255]);
        assert_eq!(node("c").kind, NodeKind::RoundedRect);
        assert_eq!(node("c").fill, Some([0xE0, 0xF2, 0xFE, 255]));
        assert!(node("a").source_style.contains("hexagon"));
        let team = id(p, "Team");
        assert_eq!(node("a").group_id, Some(team));
        assert_eq!(node("b").group_id, Some(team));
        assert_eq!(edge(p, "Say \"hi\"\nthen go", "قرار؟").label, "نعم");
        assert_eq!(edge(p, "قرار؟", "Data").label, "نعم");
        let back = edge(p, "قرار؟", "Say \"hi\"\nthen go");
        assert!(back.stroke.start_arrow && back.stroke.end_arrow);
        assert_eq!(back.stroke.end_kind, Arrow::Diamond);
        assert_eq!(back.stroke.start_kind, Arrow::Oval);
        assert!(!edge(p, "a", "b").stroke.end_arrow);
        edge(p, "c", "a");
        edge(p, "d", "a");
        let port = edge(p, "Data", "node with spaces");
        assert_eq!(port.from_node.unwrap().1, Port::East);
        assert_eq!(port.to_node.unwrap().1, Port::West);
    }
    assert_eq!(parse(DOT.as_bytes()).unwrap().pages.len(), 1);
}

#[test]
fn what_opens_from_text_is_written_as_the_same_diagram() {
    for (text, name) in [(MERMAID, "a.mmd"), (DOT, "a.dot")] {
        let first = import(text, name).session;
        let mermaid = write_mermaid(&first).unwrap();
        let dot = write_dot(&first).unwrap();
        for (written, name) in [(&mermaid, "b.mermaid"), (&dot, "b.gv")] {
            let again = import(written, name);
            assert!(again.unsupported.is_empty(), "{written}");
            assert_eq!(outline(&again.session), outline(&first), "{written}");
        }
        // The same diagram, the same text, also after a round trip.
        assert_eq!(write_mermaid(&first).unwrap(), mermaid);
        let again = import(&mermaid, "b.mmd").session;
        assert_eq!(write_mermaid(&again).unwrap(), mermaid);
    }
}

#[test]
fn graphviz_text_keeps_where_the_shapes_are() {
    let mut session = DiagramSession::new_blank(900., 700.).unwrap();
    for (i, b) in [
        Box2::new(40., 60., 180., 70.),
        Box2::new(500., 400., 120., 90.),
    ]
    .into_iter()
    .enumerate()
    {
        session
            .add_node(0, NodeKind::Rectangle, b, format!("n{i}"))
            .unwrap();
    }
    let again = import(&write_dot(&session).unwrap(), "a.dot").session;
    for (a, b) in page(&session).nodes.iter().zip(&page(&again).nodes) {
        assert!((a.bounds.x - b.bounds.x).abs() < 0.5, "{:?}", b.bounds);
        assert!((a.bounds.y - b.bounds.y).abs() < 0.5, "{:?}", b.bounds);
        assert!((a.bounds.w - b.bounds.w).abs() < 0.5);
        assert!((a.bounds.h - b.bounds.h).abs() < 0.5);
    }
}

#[test]
fn every_page_is_written() {
    let mut session = DiagramSession::new_blank(400., 300.).unwrap();
    session.rename_page(0, "أولى").unwrap();
    session.add_page("Second \"page\"", 400., 300.).unwrap();
    for i in 0..2 {
        let b = Box2::new(40., 40., 120., 60.);
        session
            .add_node(i, NodeKind::Rectangle, b, format!("on {i}"))
            .unwrap();
    }
    for (text, name) in [
        (write_mermaid(&session).unwrap(), "a.mmd"),
        (write_dot(&session).unwrap(), "a.dot"),
    ] {
        let again = import(&text, name).session;
        assert_eq!(outline(&again), outline(&session), "{text}");
    }
}

#[test]
fn a_label_is_never_read_as_code() {
    let hostile = [
        "a\"]; b --> c",
        "end",
        "%%{init: {\"securityLevel\":\"loose\"}}%%",
        "]:::x\nclick n1 href \"javascript:alert(1)\"",
        "\" -> x [URL=\"javascript:alert(1)\"]; \"",
        "back\\slash\\",
        "\\N \\G &amp; &quot; #quot; #35;",
        "<b>bold</b> <script>x</script>",
        "سؤال «هل؟» \u{200f}[نعم|لا]",
        "`code` {curly} (round) /slash/",
    ];
    let mut session = DiagramSession::new_blank(1200., 900.).unwrap();
    let mut last = None;
    for (i, label) in hostile.iter().enumerate() {
        let b = Box2::new(40., 20. + 80. * i as f32, 300., 60.);
        let id = session.add_node(0, NodeKind::Rectangle, b, *label).unwrap();
        if let Some(from) = last {
            session
                .add_edge(0, (from, Port::South), (id, Port::North), true, *label)
                .unwrap();
        }
        last = Some(id);
    }
    for (text, name) in [
        (write_mermaid(&session).unwrap(), "a.mmd"),
        (write_dot(&session).unwrap(), "a.dot"),
    ] {
        assert!(!text.contains("%%{"), "{text}");
        let again = import(&text, name).session;
        assert_eq!(page(&again).nodes.len(), hostile.len(), "{text}");
        assert_eq!(page(&again).edges.len(), hostile.len() - 1);
        for label in hostile {
            assert!(
                page(&again).nodes.iter().any(|n| n.label == label),
                "{label}\n{text}"
            );
        }
        assert!(page(&again).links().is_empty());
    }
}

#[test]
fn only_safe_links_are_written() {
    let mut session = DiagramSession::new_blank(400., 300.).unwrap();
    for (i, link) in [
        "https://example.invalid/?a=\"b\"&c=%7Bd",
        "javascript:alert(1)",
        "file:///etc/passwd",
    ]
    .into_iter()
    .enumerate()
    {
        let b = Box2::new(20., 20. + 80. * i as f32, 120., 60.);
        let id = session
            .add_node(0, NodeKind::Rectangle, b, format!("n{i}"))
            .unwrap();
        let mut data = session.cell_data(0, id).unwrap();
        data.entries.push(("link".into(), link.into()));
        let change = rosoom_core::edit::DataChange {
            cell: Some((id, data)),
            ..Default::default()
        };
        session.set_data(0, change).unwrap();
    }
    for (text, name) in [
        (write_mermaid(&session).unwrap(), "a.mmd"),
        (write_dot(&session).unwrap(), "a.dot"),
    ] {
        assert!(text.contains("https://example.invalid/"));
        assert!(
            !text.contains("javascript:") && !text.contains("file:"),
            "{text}"
        );
        assert_eq!(page(&import(&text, name).session).links().len(), 1);
    }
}

#[test]
fn bad_text_is_refused_or_counted_and_never_hangs() {
    let refused = |text: &str, name: &str| import_diagram(text.as_bytes(), Some(name)).is_err();
    for text in [
        "",
        "hello",
        "digraph {",
        "digraph { a -> }",
        "digraph { a [label=\"open }",
    ] {
        assert!(refused(text, "a.dot"), "{text}");
    }
    for text in ["", "hello", "pie title Pets\n\"Dogs\" : 386"] {
        assert!(refused(text, "a.mmd"), "{text}");
    }
    let deep = format!("digraph {{ {} {} }}", "{".repeat(5000), "}".repeat(5000));
    assert!(refused(&deep, "a.dot"));
    let deep = format!("flowchart TD\n{}", "subgraph x\n".repeat(5000));
    assert!(refused(&deep, "a.mmd"));
    let long = format!("flowchart TD\n{}", "a-->".repeat(200_000));
    let _ = import_diagram(long.as_bytes(), Some("a.mmd"));
    // What cannot be shown is counted, and such a file is not saved over.
    let odd = import("flowchart TD\n a --> b\n what is this ???\n", "a.mmd");
    assert_eq!(odd.unsupported.iter().map(|u| u.count).sum::<usize>(), 1);
    assert!(!odd.can_be_saved_back());
}

#[test]
fn a_text_file_without_a_known_name_is_left_alone() {
    assert!(
        import_diagram(b"graph of a function", Some("notes.txt"))
            .unwrap()
            .is_none()
    );
    assert!(parse(b"plain words").is_err());
}
