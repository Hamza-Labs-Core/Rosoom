// SPDX-License-Identifier: MPL-2.0
//! The next shape of a flow and its connector, in one step.
use rosoom_core::{
    Box2,
    edit::{DiagramSession, Next, NodeKind, Port, RouteKind, Terminal},
    write::write_drawio,
};

const RIGHT: (f32, f32) = (1., 0.);
const DOWN: (f32, f32) = (0., 1.);

fn one() -> (DiagramSession, u64) {
    let mut s = DiagramSession::new_blank(1000., 800.).unwrap();
    let b = Box2::new(100., 100., 140., 60.);
    let id = s.add_node(0, NodeKind::Diamond, b, "Approved?").unwrap();
    (s, id)
}

fn bounds(s: &DiagramSession, id: u64) -> Box2 {
    let nodes = &s.pages()[0].nodes;
    nodes.iter().find(|n| n.id == id).unwrap().bounds
}

fn step(s: &mut DiagramSession, id: u64, dir: (f32, f32), rtl: bool) -> u64 {
    let next = s.pages()[0].next_to(id, dir, rtl).unwrap();
    s.add_next(0, id, next, RouteKind::Straight).unwrap().1
}

#[test]
fn a_copy_and_its_connector_are_one_step() {
    let (mut s, id) = one();
    let (fill, stroke) = ([10, 20, 30, 255], [40, 50, 60, 255]);
    s.set_node_style(0, id, Some(Some(fill)), Some(stroke), None)
        .unwrap();
    let new = step(&mut s, id, RIGHT, false);
    let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    for page in [&s.pages()[0], &again.pages()[0]] {
        let [first, second] = &page.nodes[..] else {
            panic!("{}", page.nodes.len());
        };
        assert_eq!(second.kind, NodeKind::Diamond);
        assert_eq!((second.fill, second.stroke), (first.fill, first.stroke));
        assert_eq!(second.bounds, Box2::new(320., 100., 140., 60.));
        assert_eq!(second.label, "");
        let edge = &page.edges[0];
        assert_eq!(edge.from_node, Some((first.id, Port::Floating)));
        assert_eq!(edge.to_node, Some((second.id, Port::Floating)));
    }
    assert_eq!(s.pages()[0].nodes[1].id, new);
    assert!(s.undo());
    assert_eq!((s.pages()[0].nodes.len(), s.pages()[0].edges.len()), (1, 0));
    assert!(s.redo());
    assert_eq!((s.pages()[0].nodes.len(), s.pages()[0].edges.len()), (2, 1));
}

#[test]
fn several_from_one_shape_stand_beside_each_other() {
    let (mut s, id) = one();
    let first = step(&mut s, id, RIGHT, false);
    let second = step(&mut s, id, RIGHT, false);
    let third = step(&mut s, id, RIGHT, false);
    assert_eq!(bounds(&s, second), Box2::new(320., 190., 140., 60.));
    assert_eq!(bounds(&s, third), Box2::new(320., 10., 140., 60.));
    // Below, the second one goes on as the text runs.
    let below = step(&mut s, first, DOWN, true);
    assert!(bounds(&s, below).y > bounds(&s, second).y);
    let (mut s, id) = one();
    s.move_node(0, id, 300., 0.).unwrap();
    for (rtl, x) in [(false, 570.), (true, 230.)] {
        step(&mut s, id, DOWN, rtl);
        let beside = step(&mut s, id, DOWN, rtl);
        assert_eq!(bounds(&s, beside), Box2::new(x, 240., 140., 60.));
        assert!(s.undo() && s.undo());
    }
}

#[test]
fn a_shape_that_is_there_is_connected() {
    let (mut s, id) = one();
    let b = Box2::new(350., 90., 120., 80.);
    let there = s.add_node(0, NodeKind::Ellipse, b, "Pay").unwrap();
    let page = &s.pages()[0];
    assert_eq!(page.next_to(id, RIGHT, false), Some(Next::Shape(there)));
    assert_eq!(step(&mut s, id, RIGHT, false), there);
    assert_eq!((s.pages()[0].nodes.len(), s.pages()[0].edges.len()), (2, 1));
    // Once connected, the next one is new, and clear of it.
    let new = bounds_of_next(&s, id);
    assert!(new.y >= b.y + b.h || new.y + new.h <= b.y, "{new:?}");
}

fn bounds_of_next(s: &DiagramSession, id: u64) -> Box2 {
    match s.pages()[0].next_to(id, RIGHT, false).unwrap() {
        Next::Copy(b) => b,
        Next::Shape(id) => panic!("shape {id}"),
        Next::Choose(b) => panic!("a list at {b:?}"),
    }
}

/// Imported shapes: number, style, parent and the place in it.
fn imported(cells: &[(u32, &str, u32, [i32; 4])]) -> DiagramSession {
    let cells: String = cells
        .iter()
        .map(|(id, style, parent, [x, y, w, h])| {
            format!(r#"<mxCell id="{id}" value="S{id}" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#)
        })
        .collect();
    let xml = format!(
        r#"<mxGraphModel pageWidth="1000" pageHeight="800"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    );
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

fn labeled(s: &DiagramSession, label: &str) -> u64 {
    let nodes = &s.pages()[0].nodes;
    nodes.iter().find(|n| n.label == label).unwrap().id
}

#[test]
fn what_a_shape_is_in_is_not_its_neighbor() {
    let lane = (2, "swimlane;startSize=30;", 1, [0, 0, 600, 400]);
    let back = (2, "rounded=0;html=1;", 1, [0, 0, 600, 400]);
    for (around, parent) in [(lane, 2), (back, 1)] {
        let mut s = imported(&[around, (3, "rounded=1;", parent, [40, 100, 120, 60])]);
        let id = labeled(&s, "S3");
        let lane = Box2::new(0., 0., 600., 400.);
        assert_eq!(bounds_of_next(&s, id), Box2::new(240., 100., 120., 60.));
        let mut boxes = vec![bounds(&s, id)];
        for _ in 0..3 {
            let new = step(&mut s, id, RIGHT, false);
            let b = bounds(&s, new);
            assert!(lane.contains(b.x, b.y) && lane.contains(b.x + b.w, b.y + b.h));
            assert!(!boxes.contains(&b));
            boxes.push(b);
        }
    }
}

#[test]
fn the_lane_beside_is_no_place_to_connect_to() {
    let s = imported(&[
        (2, "swimlane;startSize=30;", 1, [0, 0, 200, 400]),
        (3, "swimlane;startSize=30;", 1, [200, 0, 400, 400]),
        (4, "rounded=1;", 2, [40, 100, 120, 60]),
    ]);
    let next = bounds_of_next(&s, labeled(&s, "S4"));
    assert!(next.x + next.w <= 200. && next.y >= 180., "{next:?}");
}

#[test]
fn what_holds_shapes_is_not_copied_without_them() {
    let plain = "rounded=1;";
    for style in ["swimlane;startSize=30;", "shape=table;startSize=30;", plain] {
        let mut s = imported(&[
            (2, style, 1, [100, 100, 300, 200]),
            (3, plain, 2, [40, 100, 120, 60]),
        ]);
        let id = labeled(&s, "S2");
        let next = s.pages()[0].next_to(id, RIGHT, false).unwrap();
        assert_eq!(next, Next::Choose(Box2::new(480., 160., 140., 80.)));
        assert!(s.add_next(0, id, next, RouteKind::Straight).is_err());
        assert!(!s.can_undo() && s.pages()[0].nodes.len() == 2);
    }
    let mut s = DiagramSession::new_blank(1000., 800.).unwrap();
    let frame = s
        .add_frame(0, Box2::new(100., 100., 300., 200.), "Office")
        .unwrap();
    let next = s.pages()[0].next_to(frame, DOWN, false);
    assert_eq!(next, Some(Next::Choose(Box2::new(180., 380., 140., 80.))));
}

#[test]
fn a_row_of_a_table_leads_to_a_row_and_is_not_copied() {
    let table = "shape=table;startSize=30;container=1;collapsible=0;childLayout=tableLayout;";
    let row = "shape=tableRow;horizontal=0;startSize=0;fillColor=none;";
    let cell = "shape=partialRectangle;fillColor=none;";
    let mut s = imported(&[
        (2, table, 1, [50, 50, 200, 90]),
        (3, row, 2, [0, 30, 200, 30]),
        (4, cell, 3, [0, 0, 200, 30]),
        (5, row, 2, [0, 60, 200, 30]),
        (6, cell, 5, [0, 0, 200, 30]),
        (7, table, 1, [380, 50, 200, 90]),
        (8, row, 7, [0, 30, 200, 30]),
        (9, cell, 8, [0, 0, 200, 30]),
        (10, row, 7, [0, 60, 200, 30]),
        (11, cell, 10, [0, 0, 200, 30]),
    ]);
    let page = s.pages()[0].clone();
    let [first, second] = page.table_rows(labeled(&s, "S2"))[..] else {
        panic!("rows");
    };
    let there = page.table_rows(labeled(&s, "S7"));
    assert_eq!(
        page.next_to(first, RIGHT, false),
        Some(Next::Shape(there[0]))
    );
    assert_eq!(
        page.next_to(second, RIGHT, false),
        Some(Next::Shape(there[1]))
    );
    assert_eq!(
        page.next_to(there[1], (-1., 0.), false),
        Some(Next::Shape(second))
    );
    // A row has no place over or under it, and a cell has none at all.
    assert_eq!(page.next_to(first, DOWN, false), None);
    assert_eq!(page.next_to(page.table_cells(first)[0], RIGHT, false), None);

    let nodes = page.nodes.len();
    assert_eq!(step(&mut s, first, RIGHT, false), there[0]);
    // The table and a row that is connected offer the list, off both tables.
    for id in [first, labeled(&s, "S2")] {
        let next = s.pages()[0].next_to(id, RIGHT, false).unwrap();
        let Next::Choose(b) = next else {
            panic!("{next:?}");
        };
        for name in ["S2", "S7"] {
            let t = bounds(&s, labeled(&s, name));
            assert!(
                b.x >= t.x + t.w || t.x >= b.x + b.w || b.y >= t.y + t.h || t.y >= b.y + b.h,
                "{b:?} is on {t:?}"
            );
        }
        assert!(s.add_next(0, id, next, RouteKind::Straight).is_err());
    }
    assert_eq!(
        (s.pages()[0].nodes.len(), s.pages()[0].edges.len()),
        (nodes, 1)
    );
}

#[test]
fn a_copy_in_a_frame_stays_in_it() {
    let mut s = DiagramSession::new_blank(1000., 800.).unwrap();
    let frame = s
        .add_frame(0, Box2::new(100., 100., 400., 400.), "Office")
        .unwrap();
    let b = Box2::new(320., 200., 140., 60.);
    let id = s.add_node(0, NodeKind::Ellipse, b, "Desk").unwrap();
    let parent = |s: &DiagramSession, id: u64| {
        let nodes = &s.pages()[0].nodes;
        nodes.iter().find(|n| n.id == id).unwrap().group_id
    };
    assert_eq!(parent(&s, id), Some(frame));
    // To the right there is no room in the frame, but there is below.
    let new = step(&mut s, id, RIGHT, false);
    assert_eq!(parent(&s, new), Some(frame), "{:?}", bounds(&s, new));
    // Once the frame is full, the next ones go out of it.
    let more: Vec<u64> = (0..6).map(|_| step(&mut s, id, RIGHT, false)).collect();
    assert_eq!(parent(&s, *more.last().unwrap()), None);
}

#[test]
fn on_a_full_page_the_way_goes_on() {
    let mut s = DiagramSession::new_blank(500., 300.).unwrap();
    let b = Box2::new(10., 120., 100., 60.);
    let id = s.add_node(0, NodeKind::Rectangle, b, "First").unwrap();
    let wall = Box2::new(130., 0., 360., 300.);
    let wall = s.add_node(0, NodeKind::Rectangle, wall, "Wall").unwrap();
    for y in [0., 240.] {
        let b = Box2::new(0., y, 110., 50.);
        s.add_node(0, NodeKind::Rectangle, b, "Stop").unwrap();
    }
    s.connect(
        0,
        0,
        rosoom_core::edit::Terminal::Node(id, Port::Floating),
        rosoom_core::edit::Terminal::Node(wall, Port::Floating),
        RouteKind::Straight,
        "",
    )
    .unwrap();
    let next = bounds_of_next(&s, id);
    assert!(next.x >= 490. && next.y == 120., "{next:?}");
}

#[test]
fn a_new_shape_stays_on_the_page_and_off_the_others() {
    for (x, y) in [(0., 0.), (860., 0.), (0., 740.), (860., 740.), (430., 300.)] {
        for dir in [RIGHT, DOWN, (-1., 0.), (0., -1.)] {
            let (mut s, id) = one();
            s.move_node(0, id, x - 100., y - 100.).unwrap();
            for _ in 0..6 {
                step(&mut s, id, dir, false);
            }
            let boxes: Vec<_> = s.pages()[0].nodes.iter().map(|n| n.bounds).collect();
            for (i, a) in boxes.iter().enumerate() {
                assert!(a.x >= 0. && a.y >= 0. && a.x + a.w <= 1000. && a.y + a.h <= 800.);
                for b in &boxes[..i] {
                    let apart = a.x >= b.x + b.w
                        || b.x >= a.x + a.w
                        || a.y >= b.y + b.h
                        || b.y >= a.y + a.h;
                    assert!(apart, "{dir:?} from {x}, {y}: {a:?} on {b:?}");
                }
            }
        }
    }
}

#[test]
fn connected_from_either_end_or_a_line_stops_at_a_locked_line() {
    let (mut s, a) = one();
    let b = step(&mut s, a, RIGHT, false);
    let c = step(&mut s, b, DOWN, false);
    let d = s
        .add_node(0, NodeKind::Ellipse, Box2::new(700., 500., 80., 80.), "")
        .unwrap();
    let page = &s.pages()[0];
    let lines = page.open_lines();
    assert_eq!(page.same_kind(a), vec![a, b, c]);
    assert_eq!(page.same_kind(d), vec![d]);
    assert_eq!(page.connected(&[c], &[]), (vec![a, b, c], lines.clone()));
    assert_eq!(
        page.connected(&[], &lines[..1]),
        (vec![a, b, c], lines.clone())
    );
    assert_eq!(
        page.connected(&[a, d], &[]),
        (vec![a, b, c, d], lines.clone())
    );
    assert_eq!(page.connected(&[], &[]), (vec![], vec![]));
    s.lock(0, &[], &lines[..1], true).unwrap();
    let page = &s.pages()[0];
    assert_eq!(page.connected(&[a], &[]), (vec![a], vec![]));
    assert_eq!(page.connected(&[b], &[]), (vec![b, c], vec![lines[1]]));
    s.lock(0, &[b], &[], true).unwrap();
    assert_eq!(s.pages()[0].same_kind(a), vec![a, c]);
}

#[test]
fn cycles_and_free_ends_are_selected_once_and_deleted_together() {
    let (mut s, a) = one();
    let b = step(&mut s, a, RIGHT, false);
    let c = step(&mut s, b, DOWN, false);
    s.add_edge(0, (c, Port::Floating), (a, Port::Floating), false, "")
        .unwrap();
    let end = s
        .connect(
            0,
            0,
            Terminal::Node(b, Port::Floating),
            Terminal::Point(700., 90.),
            RouteKind::Straight,
            "",
        )
        .unwrap();
    let page = &s.pages()[0];
    let (nodes, lines) = page.connected(&[], &[end]);
    assert_eq!(nodes, vec![a, b, c]);
    assert_eq!(lines, page.open_lines());
    assert_eq!(lines.len(), 4);
    s.remove_cells(0, &nodes, &lines).unwrap();
    assert!(s.pages()[0].nodes.is_empty() && s.pages()[0].edges.is_empty());
    s.undo();
    assert_eq!(s.pages()[0].connected(&[a], &[]), (nodes, lines));
    s.hide(0, &[], &[end]).unwrap();
    assert!(!s.pages()[0].connected(&[a], &[]).1.contains(&end));
}

#[test]
fn a_link_to_a_group_member_selects_the_group_as_one_unit() {
    let (mut s, a) = one();
    let b = step(&mut s, a, RIGHT, false);
    let c = step(&mut s, b, DOWN, false);
    let group = s.group_selection(0, &[a, b]).unwrap();
    let page = &s.pages()[0];
    assert_eq!(
        page.connected(&[c], &[]),
        (page.selectable(), page.open_lines())
    );
    assert!(page.connected(&[c], &[]).0.contains(&group));
}
