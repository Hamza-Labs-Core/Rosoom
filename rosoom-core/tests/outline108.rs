// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{edit::DiagramSession, write::write_drawio};

const A: (f32, f32) = (10., 20.);
const B: (f32, f32) = (35., 60.);
const C: (f32, f32) = (90., 20.);
const D: (f32, f32) = (100., 50.);

fn blank() -> DiagramSession {
    DiagramSession::new_blank(800., 600.).unwrap()
}

#[test]
fn native_drawio_lines_keep_all_controls_and_no_arrows() {
    for (points, curve) in [
        (vec![A, B, C], false),
        (vec![A, B, C, A], false),
        (vec![D, C, B, A], true),
    ] {
        let mut s = blank();
        let id = s.draw_outline(0, 0, &points, curve).unwrap();
        let rendered = s.resolve_edge_points(0, id).unwrap();
        let xml = write_drawio(&s).unwrap();
        let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let e = &reopened.pages()[0].edges[0];
        assert_eq!(e.curved, curve);
        assert_eq!(reopened.outline_points(0, e.id).unwrap(), points);
        assert_eq!(reopened.resolve_edge_points(0, e.id).unwrap(), rendered);
        assert!(s.undo());
        assert!(s.pages()[0].edges.is_empty());
        assert!(s.redo());
        assert_eq!(s.outline_points(0, id).unwrap(), points);
    }
}

#[test]
fn edits_join_and_split_are_individual_history_steps() {
    let mut s = blank();
    let id = s.draw_outline(0, 0, &[A, C], false).unwrap();
    s.edit_outline(0, id, &[A, B, C], None).unwrap();
    let other = s.draw_outline(0, 0, &[D, C], false).unwrap();
    s.join_outlines(0, id, other).unwrap();
    assert_eq!(s.outline_points(0, id).unwrap(), [A, B, C, D]);
    assert!(s.undo());
    assert_eq!(s.pages()[0].edges.len(), 2);
    assert!(s.redo());
    s.edit_outline(0, id, &[A, B, C, D], Some(2)).unwrap();
    assert_eq!(s.outline_points(0, id).unwrap(), [A, B, C]);
    let tail = s.pages()[0].edges[1].id;
    assert_eq!(s.outline_points(0, tail).unwrap(), [C, D]);
    assert!(s.undo());
    assert_eq!(s.outline_points(0, id).unwrap(), [A, B, C, D]);
    assert!(s.redo());
    assert_eq!(s.outline_points(0, tail).unwrap(), [C, D]);
}

#[test]
fn opening_a_polygon_and_rejected_edits_preserve_redo() {
    let mut s = blank();
    let id = s.draw_outline(0, 0, &[A, B, C, A], false).unwrap();
    s.edit_outline(0, id, &[A, B, C, A], Some(1)).unwrap();
    assert_eq!(s.outline_points(0, id).unwrap(), [B, C, A]);
    assert!(s.undo());
    let revision = s.revision();
    for bad in [
        vec![],
        vec![A],
        vec![A, B, A],
        vec![A, (f32::NAN, 0.)],
        vec![A, (60000., 0.)],
        vec![A; 1003],
    ] {
        assert!(s.edit_outline(0, id, &bad, None).is_err());
    }
    assert!(s.edit_outline(0, id, &[A, B, C], Some(0)).is_err());
    assert!(s.join_outlines(0, id, id).is_err());
    assert_eq!(s.revision(), revision);
    assert!(s.redo());
}

#[test]
fn locked_layer_and_invalid_cut_cannot_change_history() {
    let mut s = blank();
    let id = s.draw_outline(0, 0, &[A, B, C], true).unwrap();
    let rev = s.revision();
    assert!(s.edit_outline(0, id, &[A, B, C], Some(1)).is_err());
    assert_eq!(s.revision(), rev);
    let mut layer = s.pages()[0].layers[0].clone();
    layer.locked = true;
    s.change_layer(0, 0, layer).unwrap();
    let rev = s.revision();
    assert!(s.draw_outline(0, 0, &[A, B], false).is_err());
    assert!(s.edit_outline(0, id, &[A, C], None).is_err());
    assert_eq!(s.revision(), rev);
}
