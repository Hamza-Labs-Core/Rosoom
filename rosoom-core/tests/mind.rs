// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    edit::{DiagramSession, Mind::*},
    write::write_drawio,
};

#[test]
fn keyboard_tree_survives_drawio_and_undo() -> anyhow::Result<()> {
    let mut d = DiagramSession::new_blank(800., 600.)?;
    let root = d.import_map(0, 0, "Plan\n  A\n    One\n  B", false)?;
    let a = d.mind(0, root, First, false)?;
    let b = d.mind(0, a, Next, false)?;
    d.mind(0, a, FoldBranch, false)?;
    assert!(d.pages()[0].nodes[2].state.hidden);
    d.mind(0, b, MoveUp, false)?;
    d.mind(0, a, Colour, false)?;
    assert_eq!(d.pages()[0].nodes[1].stroke, d.pages()[0].nodes[2].stroke);
    let xml = write_drawio(&d)?;
    assert!(xml.contains("visible=\"0\""));
    let mut loaded = DiagramSession::from_drawio(xml.as_bytes())?;
    let root = loaded.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "Plan")
        .unwrap()
        .id;
    assert_eq!(loaded.map_text(0, root)?, "Plan\n\tB\n\tA\n\t\tOne");
    let a = loaded.mind(0, root, First, false)?;
    let a = loaded.mind(0, a, Next, false)?;
    loaded.mind(0, a, FoldBranch, false)?;
    assert!(loaded.pages()[0].nodes.iter().all(|n| !n.state.hidden));
    let child = loaded.mind(0, a, Child, false)?;
    loaded.mind(0, child, Sibling, false)?;
    assert_eq!(loaded.pages()[0].edges.len(), 5);
    assert!(loaded.undo());
    assert_eq!(loaded.pages()[0].edges.len(), 4);
    Ok(())
}

#[test]
fn arabic_starts_on_right_and_bad_input_is_atomic() -> anyhow::Result<()> {
    let mut d = DiagramSession::new_blank(800., 600.)?;
    for bad in ["", "A\nB", "A\n\t\tC", "A\n B"] {
        assert!(d.import_map(0, 0, bad, true).is_err());
        assert!(!d.can_undo());
    }
    let text = "خطة\n\tهدف\n\t\tموعد";
    let root = d.import_map(0, 0, text, true)?;
    let p = &d.pages()[0];
    assert!(p.nodes.windows(2).all(|n| n[0].bounds.x > n[1].bounds.x));
    assert_eq!(d.map_text(0, root)?, text);
    assert!(d.mind(0, root, Sibling, true).is_err());
    assert!(d.undo());
    assert!(d.pages()[0].nodes.is_empty());
    Ok(())
}

#[test]
fn nested_folds_survive_reopening_and_cycles_are_rejected() -> anyhow::Result<()> {
    use rosoom_core::edit::Port;
    let mut d = DiagramSession::new_blank(800., 600.)?;
    let root = d.import_map(0, 0, "R\n\tA\n\t\tX\n\tB", false)?;
    let a = d.mind(0, root, First, false)?;
    d.mind(0, a, FoldBranch, false)?;
    d.mind(0, root, FoldBranch, false)?;
    d.fold(0, root, false)?;
    assert!(d.pages()[0].nodes[2].state.hidden);
    d.mind(0, a, Child, false)?;
    assert!(d.pages()[0].nodes.iter().all(|n| !n.state.hidden));
    d.add_edge(0, (a, Port::West), (root, Port::East), false, "")?;
    let rev = d.revision();
    assert!(d.mind(0, a, Child, false).is_err());
    assert_eq!(rev, d.revision());
    Ok(())
}

#[test]
fn builtin_map_keeps_its_heading() -> anyhow::Result<()> {
    let template = rosoom_core::templates::BUILTINS
        .iter()
        .find(|t| t.id == "mind-map")
        .unwrap();
    for rtl in [false, true] {
        let mut d = template.instantiate(rtl, false)?;
        let p = &d.pages()[0];
        let heading = p.nodes[1].bounds;
        let idea = p.edges[0].from_node.unwrap().0;
        d.mind(0, idea, Child, rtl)?;
        assert_eq!(d.pages()[0].nodes[1].bounds, heading);
    }
    Ok(())
}
