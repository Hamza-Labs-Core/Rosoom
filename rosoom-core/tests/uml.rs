// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Arrow, Box2,
    edit::{DiagramSession, UmlLine},
    panel::{self, Row},
    shapes,
    write::{write_drawio, write_svg},
};

fn place(key: &str, rtl: bool) -> (DiagramSession, u64) {
    let mut d = DiagramSession::new_blank(1000., 800.).unwrap();
    let (w, h) = panel::size(key).unwrap_or((120., 80.));
    let id = d
        .insert_uml(0, 0, key, Box2::new(50., 40., w, h), rtl)
        .unwrap();
    (d, id)
}

fn reopen(d: &DiagramSession) -> DiagramSession {
    DiagramSession::from_drawio(write_drawio(d).unwrap().as_bytes()).unwrap()
}

#[test]
fn every_uml_shape_is_named_drawable_and_editable() {
    for row in panel::search("", Some("UML"), &[], &[]) {
        let Row::Shape(e) = &row else { panic!() };
        for name in [e.en, e.ar] {
            assert!(
                panel::search(name, Some("UML"), &[], &[])
                    .iter()
                    .any(|r| matches!(r,Row::Shape(found) if found.key==e.key))
            );
        }
        for rtl in [true, false] {
            assert!(row.preview(rtl).unwrap().is_some(), "{}", e.key);
            let (mut d, _) = place(e.key, rtl);
            let restored = reopen(&d);
            assert_eq!(restored.pages()[0].nodes.len(), d.pages()[0].nodes.len());
            let root = &restored.pages()[0].nodes[0];
            assert_eq!(shapes::entry(&root.source_style).unwrap().key, e.key);
            assert!(write_svg(&restored, 0).unwrap().contains("<svg"));
            assert!(d.undo());
            assert!(d.pages()[0].nodes.is_empty());
            assert!(d.redo());
            assert_eq!(restored.pages()[0].nodes.len(), d.pages()[0].nodes.len());
        }
    }
}

#[test]
fn class_members_keep_identity_and_file_order() {
    for rtl in [true, false] {
        let (mut d, class) = place("umlClass", rtl);
        let rows = d.pages()[0].table_rows(class);
        assert_eq!(rows.len(), 2);
        let added = d.add_table_row(0, class, true, false).unwrap();
        d.set_node_label(0, added, "+ alpha: String", None).unwrap();
        assert!(d.sort_members(0, added).unwrap());
        let sorted = vec![added, rows[0], rows[1]];
        assert_eq!(d.pages()[0].table_rows(class), sorted);
        assert!(!d.sort_members(0, class).unwrap());
        assert!(d.undo());
        assert_eq!(d.pages()[0].table_rows(class)[2], added);
        assert!(d.redo());
        assert!(d.move_table_row(0, added, 1).unwrap());
        let saved = reopen(&d);
        let page = &saved.pages()[0];
        let rows = page.table_rows(page.nodes[0].id);
        assert_eq!(rows.len(), 3);
        let member = page.nodes.iter().find(|n| n.id == rows[1]).unwrap();
        assert_eq!(member.label, "+ alpha: String");
        assert!(
            member
                .source_style
                .contains(if rtl { "align=right" } else { "align=left" })
        );
    }
}

#[test]
fn sequence_direction_and_child_motion_survive_history() {
    for rtl in [true, false] {
        let (mut d, client) = place("umlSequence", rtl);
        let p = &d.pages()[0];
        let heads: Vec<_> = p.nodes.iter().filter(|n| n.group_id.is_none()).collect();
        assert_eq!(heads.len(), 2);
        assert_eq!(heads[0].bounds.x > heads[1].bounds.x, rtl);
        let bar = p.nodes.iter().find(|n| n.group_id == Some(client)).unwrap();
        let (id, old) = (bar.id, bar.bounds);
        assert_eq!(p.edges.len(), 2);
        assert_eq!(p.edges[0].from_node.unwrap().0, id);
        d.move_node(0, client, 24., 16.).unwrap();
        let position = |d: &DiagramSession| {
            d.pages()[0]
                .nodes
                .iter()
                .find(|n| n.id == id)
                .unwrap()
                .bounds
        };
        assert_eq!(position(&d).x, old.x + 24.);
        assert_eq!(position(&d).y, old.y + 16.);
        assert!(d.undo());
        assert_eq!(position(&d), old);
        assert!(d.redo());
        let again = reopen(&d);
        let p = &again.pages()[0];
        assert_eq!(p.nodes.iter().filter(|n| n.group_id.is_some()).count(), 2);
        for e in &p.edges {
            assert!(e.from_node.is_some() && e.to_node.is_some());
        }
    }
}

#[test]
fn relationship_presets_replace_both_ends_together() {
    let (mut d, _) = place("umlSequence", false);
    let id = d.pages()[0].edges[0].id;
    for (line, filled) in [(UmlLine::Aggregation, false), (UmlLine::Composition, true)] {
        assert!(d.restyle(0, &[id], &line.style()).unwrap());
        let again = reopen(&d);
        let s = &again.pages()[0].edges[0].stroke;
        assert!(s.start_arrow && !s.end_arrow);
        assert_eq!(s.start_kind, Arrow::DiamondThin);
        assert_eq!(s.start_fill, filled);
    }
    d.restyle(0, &[id], &UmlLine::Realization.style()).unwrap();
    let again = reopen(&d);
    let s = &again.pages()[0].edges[0].stroke;
    assert!(!s.start_arrow && s.end_arrow && !s.end_fill && !s.dash.is_empty());
    assert_eq!(s.end_kind, Arrow::BlockThin);
    assert!(d.undo());
    assert!(d.pages()[0].edges[0].stroke.start_arrow);
    assert!(d.redo());
    assert!(!d.pages()[0].edges[0].stroke.start_arrow);
}

#[test]
fn an_activation_dropped_on_a_stem_travels_with_its_participant() {
    let (mut d, life) = place("umlLifeline", false);
    let bar = d
        .insert_uml(0, 0, "umlActivation", Box2::new(94., 200., 12., 60.), false)
        .unwrap();
    let node = |d: &DiagramSession| {
        d.pages()[0]
            .nodes
            .iter()
            .find(|n| n.id == bar)
            .unwrap()
            .clone()
    };
    assert_eq!(node(&d).group_id, Some(life));
    d.move_selection(0, &[life], 50., 0.).unwrap();
    assert_eq!(node(&d).bounds.x, 144.);
    assert!(d.undo());
    assert_eq!(node(&d).bounds.x, 94.);
}
