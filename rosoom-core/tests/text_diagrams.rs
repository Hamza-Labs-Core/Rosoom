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
