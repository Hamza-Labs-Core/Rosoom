// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2,
    edit::{Cell, DataChange, DiagramSession},
    panel::{Row, search},
    shapes,
    write::{write_drawio, write_svg},
};

#[test]
fn architecture_cells_keep_their_roles_and_visible_data() {
    for (group, count) in [
        ("C4", 6),
        ("Data flow", 4),
        ("Threat model", 3),
        ("Integration patterns", 4),
    ] {
        let rows = search("", Some(group), &[], &[]);
        assert_eq!(rows.len(), count);
        for row in rows {
            let Row::Shape(e) = row else { panic!() };
            for rtl in [false, true] {
                let mut s = DiagramSession::new_blank(800., 600.).unwrap();
                let cell = s
                    .insert_architecture(0, 0, e.key, Box2::new(30., 40., 240., 140.), rtl)
                    .unwrap();
                let id = match cell {
                    Cell::Shape(id) | Cell::Line(id) => id,
                };
                let data = s.cell_data(0, id).unwrap();
                assert!(data.fills);
                assert!(
                    data.entries
                        .contains(&("architectureRole".into(), e.key.into()))
                );
                let xml = write_drawio(&s).unwrap();
                let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
                let p = reopened.shown_page(0);
                let label = if matches!(e.key, "c4Relation" | "dfdFlow") {
                    assert!(p.nodes.is_empty());
                    let edge = &p.edges[0];
                    assert!(
                        edge.from_point.is_some()
                            && edge.to_point.is_some()
                            && edge.stroke.end_arrow
                    );
                    assert_eq!(edge.rtl, Some(rtl));
                    &edge.label
                } else {
                    let n = &p.nodes[0];
                    assert_eq!(shapes::entry(&n.source_style).unwrap().key, e.key);
                    assert!(n.source_style.contains("whiteSpace=wrap"));
                    if rtl {
                        assert!(n.source_style.contains("align=right"));
                    }
                    assert_eq!(n.rtl, Some(rtl));
                    &n.label
                };
                assert!(label.contains('\n') && !label.contains('%'), "{label}");
                assert!(label.contains(if rtl { e.ar } else { e.en }));
                assert!(s.undo());
                assert!(s.pages()[0].nodes.is_empty() && s.pages()[0].edges.is_empty());
                assert!(s.redo());
                assert_eq!(s.cell_data(0, id).unwrap(), data);
            }
        }
    }
}

#[test]
fn edited_description_reaches_svg_and_drawio() {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    let Cell::Shape(id) = s
        .insert_architecture(0, 0, "c4System", Box2::new(30., 40., 180., 190.), true)
        .unwrap()
    else {
        panic!()
    };
    let mut data = s.cell_data(0, id).unwrap();
    data.entries
        .iter_mut()
        .find(|(k, _)| k == "description")
        .unwrap()
        .1 = "الفواتير والمشتريات وطلبات العملاء في جميع الفروع".into();
    s.set_data(
        0,
        DataChange {
            cell: Some((id, data)),
            ..Default::default()
        },
    )
    .unwrap();
    let xml = write_drawio(&s).unwrap();
    let again = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert!(again.shown_page(0).nodes[0].label.contains("الفواتير"));
    let svg = write_svg(&again, 0).unwrap();
    assert!(svg.contains("الفواتير") && svg.contains("direction=\"rtl\""));
    assert_eq!(
        shapes::entry("shape=ellipse;rosoomArchitecture=c4System;")
            .unwrap()
            .key,
        "ellipse"
    );
}
