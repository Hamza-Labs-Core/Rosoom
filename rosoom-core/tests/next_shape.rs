// SPDX-License-Identifier: MPL-2.0
//! The next shape of a flow and its connector, in one step.
use rosoom_core::{
    Box2,
    edit::{DiagramSession, Next, NodeKind, Port, RouteKind},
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
    }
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
