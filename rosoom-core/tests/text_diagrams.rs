// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    edit::{DiagramSession, NodeKind, Port},
    write::write_drawio,
};

fn blank() -> DiagramSession {
    DiagramSession::new_blank(960., 640.).unwrap()
}

fn reopen(s: &DiagramSession) -> DiagramSession {
    let xml = write_drawio(s).unwrap();
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

#[test]
fn sql_dialects_and_forward_references() {
    for (left, right) in [("[", "]"), ("\x60", "\x60"), ("\"", "\""), ("", "")] {
        let sql = format!(
            "-- test\r\nCREATE TABLE IF NOT EXISTS {left}orders{right} (
            id INTEGER PRIMARY KEY, user_id BIGINT REFERENCES users(id),
            amount DECIMAL(10,2) DEFAULT 0, note TEXT DEFAULT 'a,b) REFERENCES ghost',
            CONSTRAINT fk FOREIGN KEY (user_id,id) REFERENCES users(id,tenant)
        ); /* CREATE TABLE fake */ create table users (id int, tenant int);"
        );
        let mut s = blank();
        let page = s.generate_diagram(0, &sql, false).unwrap();
        let s = reopen(&s);
        assert_eq!(s.diagram_source(page).as_deref(), Some(sql.as_str()));
        let p = &s.pages()[page];
        assert_eq!((p.nodes.len(), p.edges.len()), (2, 2));
        assert!(p.nodes[0].label.contains("amount"));
        assert!(
            p.edges
                .iter()
                .all(|e| e.from_node.unwrap().0 == p.nodes[0].id
                    && e.to_node.unwrap().0 == p.nodes[1].id)
        );
    }
}

#[test]
fn source_and_native_edits_travel_together() {
    let first = "flowchart LR\nA[Start] -->|go| B{Ready} --> C((Done))";
    let second = "graph TD; A --> B";
    let mut s = blank();
    let i = s.generate_diagram(0, first, false).unwrap();
    assert_eq!(i, 1);
    assert!(s.undo());
    assert_eq!(s.pages().len(), 1);
    assert!(s.redo());
    let mut s = reopen(&s);
    assert_eq!(s.pages()[i].nodes.len(), 3);
    assert_eq!(s.pages()[i].edges[0].label, "go");
    let id = s.pages()[i].nodes[0].id;
    s.move_node(i, id, 25., 0.).unwrap();
    let original = s.pages()[i].nodes[0].bounds.x;
    assert_eq!(s.generate_diagram(i, second, false).unwrap(), i);
    assert_eq!(s.pages().len(), 2);
    assert!(s.undo());
    assert_eq!(s.diagram_source(i).as_deref(), Some(first));
    assert_eq!(s.pages()[i].nodes[0].bounds.x, original);
    assert!(s.redo());
    let s = reopen(&s);
    assert_eq!(s.diagram_source(i).as_deref(), Some(second));
    assert_eq!(s.pages()[i].nodes.len(), 2);
    assert!(s.pages()[0].nodes.is_empty());
}

#[test]
fn plantuml_classes_actors_and_arabic() {
    let mut s = blank();
    let i = s
        .generate_diagram(
            0,
            "@startuml\nclass Parent {\n +name: String\n}\nclass Child\nParent <|-- Child\n@enduml",
            true,
        )
        .unwrap();
    let p = &s.pages()[i];
    assert!(p.nodes[0].label.contains("+name"));
    assert!(p.nodes[0].bounds.x > p.nodes[1].bounds.x);
    assert_eq!(p.edges[0].to_node.unwrap().0, p.nodes[0].id);
    let source = "@startuml\nactor \"عميل\" as U\nusecase \"طلب\" as O\nU --> O\n@enduml";
    s.generate_diagram(i, source, false).unwrap();
    let s = reopen(&s);
    let p = &s.pages()[i];
    assert_eq!(p.nodes.len(), 2);
    assert_eq!(p.nodes[0].label, "عميل");
    assert_eq!(p.nodes[1].kind, NodeKind::Ellipse);
    assert!(p.nodes[0].bounds.x > p.nodes[1].bounds.x);
    assert_eq!(s.diagram_source(i).as_deref(), Some(source));
}

#[test]
fn ordered_messages_and_branching_activity() {
    let mut s = blank();
    let i = s
        .generate_diagram(
            0,
            "@startuml\nparticipant A\nparticipant B\nA -> B: request\nB --> A: response\n@enduml",
            false,
        )
        .unwrap();
    let p = &s.pages()[i];
    assert_eq!(p.edges[1].label, "response");
    let time = |i: usize| match p.edges[i].from_node.unwrap().1 {
        Port::Fraction(_, y) => f32::from_bits(y),
        _ => panic!(),
    };
    assert!(time(0) < time(1));
    s.generate_diagram(i,"@startuml\nstart\n:Read;\nif (OK?) then (yes)\n:Save;\nelse (no)\n:Retry;\nendif\nstop\n@enduml",false).unwrap();
    let p = &s.pages()[i];
    assert_eq!(p.nodes[2].kind, NodeKind::Diamond);
    assert_eq!(p.edges.len(), 6);
    assert!(p.edges.iter().any(|e| e.label == "no"));
    assert_ne!(p.nodes[3].bounds.x, p.nodes[4].bounds.x);
}

#[test]
fn rejected_source_never_changes_history_or_echoes_text() {
    let mut s = blank();
    let i = s.generate_diagram(0, "graph RL; A --> B", false).unwrap();
    let rev = s.revision();
    for input in [
        "CREATE TABLE secret (id INT",
        "@startuml\n!include https://secret\n@enduml",
        "flowchart LR\nsecret -->",
        "@startuml\nclass secret {",
        &"secret".repeat(3000),
    ] {
        let err = s.generate_diagram(i, input, false).unwrap_err();
        assert!(!format!("{err:?}").contains("secret"));
        assert_eq!(s.revision(), rev);
    }
    assert!(s.undo());
    assert_eq!(s.pages().len(), 1);
}

#[test]
fn later_constraints_and_locked_pages() {
    let mut s = blank();
    let sql = "CREATE TABLE public.parent (id int);
             CREATE TABLE public.child (pid int);
             ALTER TABLE ONLY public.child ADD CONSTRAINT fk
             FOREIGN KEY (pid) REFERENCES public.parent(id);";
    let i = s.generate_diagram(0, sql, false).unwrap();
    let p = &s.pages()[i];
    assert_eq!(p.edges.len(), 1);
    let id = p.nodes[0].id;
    assert_eq!(p.edges[0].to_node.unwrap().0, id);
    s.lock(i, &[id], &[], true).unwrap();
    let revision = s.revision();
    assert!(
        s.generate_diagram(i, "graph LR; other --> node", false)
            .is_err()
    );
    assert_eq!(s.revision(), revision);
    assert_eq!(s.diagram_source(i).as_deref(), Some(sql));
}

#[test]
fn mermaid_classes_sequences_and_self_references() {
    for source in [
        "sequenceDiagram\nAlice->>Bob: Ask\nBob-->>Alice: Reply",
        "classDiagram\nclass Animal {\n+name\n}\nAnimal <|-- Dog",
        "CREATE TABLE employee (id INT, manager INT REFERENCES employee(id))",
    ] {
        let mut s = blank();
        let page = s.generate_diagram(0, source, false).unwrap();
        let s = reopen(&s);
        assert_eq!(s.diagram_source(page).as_deref(), Some(source));
        for edge in &s.pages()[page].edges {
            assert!(edge.from_node.is_some() && edge.to_node.is_some());
        }
        assert!(!s.pages()[page].edges.is_empty());
    }
}

#[test]
fn insert_arabic_pages_round_trip_as_native_cells() {
    for (table, source) in [
        (false, "flowchart RL\nA[الإدارة] -->|يشرف| B[التصميم]"),
        (true, "معرف,الاسم,المدير\n1,الإدارة,\n2,التصميم,1"),
        (true, "من\tإلى\tتسمية\nالإدارة\tالتصميم\tيشرف"),
    ] {
        let mut session = blank();
        let page = session.insert_input(source, table, None, false).unwrap();
        assert_eq!(page, 1);
        assert!(session.undo());
        assert_eq!(session.pages().len(), 1);
        assert!(session.redo());
        let copy = reopen(&session);
        let p = &copy.pages()[page];
        assert_eq!(p.nodes.len(), 2);
        assert_eq!(p.nodes[0].label, "الإدارة");
        assert!(p.nodes[0].bounds.x > p.nodes[1].bounds.x);
        assert_eq!(p.edges[0].from_node.unwrap().0, p.nodes[0].id);
        let bytes = copy.write_vsdx(None).unwrap();
        assert_eq!(rosoom_core::parse(&bytes).unwrap().pages.len(), 2);
    }
}

#[test]
fn flow_styles_groups_sequence_and_tables() {
    let mut s = blank();
    let src = "graph BT\nsubgraph Sales\nA([Start]) --- B[[Process]] -.-> C[(DB)]\nend\nC ==>|go| D{{Check}} -- yes --> E((End))";
    let i = s.insert_input(src, false, None, false).unwrap();
    let p = &s.pages()[i];
    assert_eq!(p.nodes.len(), 6);
    assert_eq!(p.nodes[2].kind, NodeKind::Cylinder);
    assert_eq!(p.nodes[0].group_id, Some(p.nodes[5].id));
    assert_eq!(p.edges[2].stroke.line_width, Some(4.));
    assert_eq!(p.edges[3].label, "yes");
    let src = "sequenceDiagram\nactor A as Alice\nparticipant B\nloop work\nA->>B: ping\nNote over B: wait\nB-->>A: pong\nend";
    let i = s.insert_input(src, false, Some(true), false).unwrap();
    let p = &s.pages()[i];
    assert_eq!(p.nodes[0].label, "Alice");
    assert!(p.nodes.iter().any(|n| n.label == "wait"));
    assert_eq!(p.edges.len(), 2);
    for src in [
        "|from|to|label|\n|---|---|---|\n|A|B|go|",
        "id,label,parent\n2,\"A, B\",1\n1,C,",
    ] {
        assert_eq!(
            DiagramSession::preview_input(src, true, false).unwrap(),
            (2, 1)
        );
    }
}

#[test]
fn malformed_or_excessive_input_preserves_history() {
    let mut s = blank();
    for (src, table) in [
        ("graph TD\nA -->", false),
        ("graph LR\nA[", false),
        ("id,parent\n1,2\n2,1", true),
        ("from,to\nA", true),
    ] {
        assert!(s.insert_input(src, table, None, false).is_err());
        assert!(
            DiagramSession::preview_input(src, table, true)
                .unwrap_err()
                .to_string()
                .contains("السطر")
        );
    }
    let wide = (0..129)
        .map(|i| format!("N{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    for src in [
        "x".repeat(12289),
        format!("graph LR\n{wide}"),
        format!("graph TD\n{}", "A-->B\n".repeat(257)),
    ] {
        assert!(s.insert_input(&src, false, None, false).is_err());
    }
    assert!(!s.can_undo());
}
