// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2,
    edit::{Cell, DiagramSession, PoolText, Port},
    panel::{Row, size},
    shapes::{LIBRARY, bpmn::choices, geometry, unknown},
    write::{write_drawio, write_svg},
};

fn choose(raw: &str, edge: bool, label: &str) -> String {
    choices(raw, edge, false)
        .into_iter()
        .find(|(name, _)| name == label)
        .unwrap()
        .1
}

#[test]
fn palette_and_picker_work_in_both_languages() {
    for e in LIBRARY.iter().filter(|e| e.group == "BPMN") {
        let raw = Row::Shape(e).style().unwrap();
        assert_eq!(unknown(&raw), None);
        let (w, h) = size(e.key).unwrap();
        let b = Box2::new(0., 0., w, h);
        let en = choices(&raw, false, false);
        let ar = choices(&raw, false, true);
        assert_eq!(en.len(), ar.len());
        assert!(en.len() > 40);
        for ((name, s), (translated, t)) in en.iter().zip(&ar) {
            assert_ne!(name, translated);
            assert_eq!(s, t);
        }
        assert_eq!(
            geometry(&raw, b).unwrap(),
            geometry(&format!("{raw}textDirection=rtl;"), b).unwrap()
        );
    }
}

#[test]
fn event_and_flow_survive_edit_save_and_svg_export() {
    let mut doc = DiagramSession::new_blank(900., 600.).unwrap();
    let mut add = |key: &str, x: f32| {
        let entry = LIBRARY.iter().find(|e| e.key == key).unwrap();
        doc.insert_panel_node(
            0,
            0,
            &Row::Shape(entry),
            Box2::new(x, 120., 48., 48.),
            "طلب",
        )
        .unwrap()
    };
    let start = add("bpmnTimer", 500.);
    let end = add("bpmnEnd", 100.);
    let edge = doc
        .add_edge(0, (start, Port::West), (end, Port::East), false, "")
        .unwrap();
    let cell = Cell::Shape(start);
    let raw = doc.pages()[0].style_text(cell).unwrap();
    let boundary = choose(&raw, false, "Non-interrupting boundary");
    doc.set_style_text(0, cell, &boundary).unwrap();
    let svg = write_svg(&doc, 0).unwrap();
    assert!(!svg.contains("stroke-dasharray"));
    let paths = roxmltree::Document::parse(&svg).unwrap();
    let dashed_rings = paths
        .descendants()
        .filter(|n| {
            n.has_tag_name("path") && n.attribute("d").is_some_and(|d| d.matches('M').count() > 3)
        })
        .count();
    assert!(
        dashed_rings >= 2,
        "both boundary rings must have visible gaps"
    );
    assert_eq!(rosoom_core::parse(svg.as_bytes()).unwrap().pages.len(), 1);
    let line = Cell::Line(edge);
    let raw = doc.pages()[0].style_text(line).unwrap();
    doc.set_style_text(0, line, &choose(&raw, true, "Message flow"))
        .unwrap();
    let svg = write_svg(&doc, 0).unwrap();
    assert!(!svg.contains("stroke-dasharray"));
    assert_eq!(rosoom_core::parse(svg.as_bytes()).unwrap().pages.len(), 1);
    let xml = write_drawio(&doc).unwrap();
    for option in [
        "symbol=timer",
        "outline=boundNonint",
        "startArrow=oval",
        "endArrow=blockThin",
    ] {
        assert!(xml.contains(option), "{option}");
    }
    let again = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let page = &again.pages()[0];
    assert_eq!(page.nodes[0].label, "طلب");
    assert!(page.nodes[0].bounds.x > page.nodes[1].bounds.x);
    assert_eq!(page.edges[0].from_node.unwrap().0, page.nodes[0].id);
    assert_eq!(page.edges[0].to_node.unwrap().0, page.nodes[1].id);
}

#[test]
fn markers_compose_and_associations_keep_routing() {
    let s = "shape=mxgraph.bpmn.task2;taskMarker=user;isLoopStandard=1;strokeColor=#112233;";
    let parallel = choose(s, false, "Toggle parallel instances");
    let comp = choose(&parallel, false, "Toggle compensation");
    assert!(!comp.contains("isLoopStandard=1"));
    for part in [
        "taskMarker=user",
        "isLoopMultiParallel=1",
        "isLoopComp=1",
        "strokeColor=#112233",
    ] {
        assert!(comp.contains(part));
    }
    let changed = choose(&comp, false, "Exclusive gateway");
    assert!(changed.contains("gwType=exclusive"));
    assert!(!changed.contains("taskMarker"));
    let line = choose(
        "edgeStyle=orthogonalEdgeStyle;endArrow=block;",
        true,
        "Directed association",
    );
    assert!(line.contains("edgeStyle=orthogonalEdgeStyle;"));
    assert!(line.contains("endArrow=openThin;"));
    assert!(!line.contains("endArrow=block;"));
}

#[test]
fn arabic_pool_starts_on_the_right() {
    let mut doc = DiagramSession::new_blank(900., 600.).unwrap();
    doc.insert_pool(
        0,
        0,
        (10., 10.),
        &PoolText {
            title: "الطلب",
            lanes: &["أول", "ثان"],
            down: false,
            rtl: true,
        },
    )
    .unwrap();
    let page = &doc.pages()[0];
    let x = |label: &str| {
        page.nodes
            .iter()
            .find(|n| n.label == label)
            .unwrap()
            .bounds
            .x
    };
    assert!(x("أول") > x("ثان"));
}
