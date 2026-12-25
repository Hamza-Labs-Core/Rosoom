// SPDX-License-Identifier: MPL-2.0
//! A held arrow key moves the selection as one step to undo.
use rosoom_core::{
    Box2,
    edit::{Cell, DiagramSession, Grip, Held, MAX_UNDO_STEPS, NodeKind, Port, RouteKind, Terminal},
};
use std::time::Duration;

const RIGHT: (i8, i8) = (1, 0);
const DOWN: (i8, i8) = (0, 1);

/// A keyboard: it says when a key goes down and when it repeats.
#[derive(Default)]
struct Keys {
    now: Duration,
}

impl Keys {
    fn send(
        &mut self,
        s: &mut DiagramSession,
        way: (i8, i8),
        cells: &[Cell],
        repeats: bool,
        after: u64,
        edit: impl FnOnce(&mut DiagramSession),
    ) {
        self.now += Duration::from_millis(after);
        let held = Held {
            way,
            page: 0,
            cells: cells.to_vec(),
        };
        s.press(held, repeats, self.now);
        edit(s);
        s.pressed();
    }

    /// Hold a key down for this many moves of one shape or more.
    fn hold(&mut self, s: &mut DiagramSession, way: (i8, i8), ids: &[u64], moves: usize) {
        let cells: Vec<Cell> = ids.iter().map(|id| Cell::Shape(*id)).collect();
        for i in 0..moves {
            let after = if i == 1 { 500 } else { 33 };
            self.send(s, way, &cells, i > 0, after, |s| {
                s.move_selection(0, ids, f32::from(way.0) * 5., f32::from(way.1) * 5.)
                    .unwrap();
            });
        }
    }
}

fn steps(s: &DiagramSession) -> usize {
    let mut s = s.clone();
    let mut steps = 0;
    while s.undo() {
        steps += 1;
    }
    steps
}

fn two() -> (DiagramSession, [u64; 2]) {
    let mut s = DiagramSession::new_blank(2000., 2000.).unwrap();
    let ids = [(100., 100.), (400., 300.)].map(|(x, y)| {
        s.add_node(0, NodeKind::Rectangle, Box2::new(x, y, 120., 80.), "")
            .unwrap()
    });
    (s, ids)
}

/// Undo and redo take the whole step, and nothing is left behind.
fn assert_one_step(s: &mut DiagramSession, before: &DiagramSession, what: &str) {
    assert_eq!(steps(s), steps(before) + 1, "{what}");
    let after = s.pages().to_vec();
    assert!(after != before.pages(), "{what}");
    assert!(s.undo(), "{what}");
    assert!(s.pages() == before.pages(), "{what}: undone");
    assert_eq!(s.revision(), before.revision(), "{what}");
    assert!(s.redo(), "{what}");
    assert!(s.pages() == after, "{what}: redone");
}

#[test]
fn a_held_key_is_one_step_however_long() {
    for all in [false, true] {
        let (mut s, ids) = two();
        let before = s.clone();
        let ids = if all { &ids[..] } else { &ids[..1] };
        Keys::default().hold(&mut s, RIGHT, ids, MAX_UNDO_STEPS + 20);
        let x = 100. + 5. * (MAX_UNDO_STEPS + 20) as f32;
        assert_eq!(s.pages()[0].nodes[0].bounds.x, x);
        assert_one_step(&mut s, &before, "held");
    }
}

#[test]
fn what_starts_a_new_step() {
    let (new, ids) = two();
    let had = steps(&new);
    let [a, b] = ids;
    let mut keys = Keys::default();
    // A new press of the same key.
    let mut s = new.clone();
    keys.hold(&mut s, RIGHT, &[a], 5);
    keys.hold(&mut s, RIGHT, &[a], 5);
    assert_eq!(steps(&s), had + 2);
    // Another key or another selection, also when it says that it repeats.
    let mut s = new.clone();
    let move_on = |s: &mut DiagramSession| s.move_selection(0, &[a], 0., 5.).unwrap();
    keys.hold(&mut s, RIGHT, &[a], 5);
    keys.send(&mut s, DOWN, &[Cell::Shape(a)], true, 33, move_on);
    assert_eq!(steps(&s), had + 2);
    keys.send(&mut s, DOWN, &[Cell::Shape(b)], true, 33, move_on);
    assert_eq!(steps(&s), had + 3);
    // The order of the selection does not count.
    let [ab, ba] = [[a, b], [b, a]].map(|ids| ids.map(Cell::Shape));
    keys.send(&mut s, DOWN, &ab, true, 33, move_on);
    keys.send(&mut s, DOWN, &ba, true, 33, move_on);
    assert_eq!(steps(&s), had + 4);
    // A pause.
    keys.send(&mut s, DOWN, &ba, true, 3001, move_on);
    assert_eq!(steps(&s), had + 5);
    keys.send(&mut s, DOWN, &ba, true, 3000, move_on);
    assert_eq!(steps(&s), had + 5);
    // The pointer was used.
    s.let_go();
    keys.send(&mut s, DOWN, &ba, true, 33, move_on);
    assert_eq!(steps(&s), had + 6);
    // Something else was done, or this was undone.
    s.set_node_label(0, a, "New", None).unwrap();
    keys.send(&mut s, DOWN, &ba, true, 33, move_on);
    assert_eq!(steps(&s), had + 8);
    assert!(s.undo() && s.redo());
    keys.send(&mut s, DOWN, &ba, true, 33, move_on);
    assert_eq!(steps(&s), had + 9);
    // Without a key every move is a step, as before.
    move_on(&mut s);
    move_on(&mut s);
    assert_eq!(steps(&s), had + 11);
}

#[test]
fn a_key_that_moved_nothing_joins_nothing() {
    let (mut s, [a, _]) = two();
    let had = steps(&s);
    let mut keys = Keys::default();
    let cells = [Cell::Shape(a)];
    keys.send(&mut s, RIGHT, &cells, false, 33, |_| {});
    keys.send(&mut s, RIGHT, &cells, true, 33, |s| {
        s.move_selection(0, &[a], 5., 0.).unwrap();
    });
    assert_eq!(steps(&s), had + 1);
    assert!(s.undo());
    assert_eq!(s.pages()[0].nodes[0].bounds.x, 100.);
}

#[test]
fn connectors_and_their_bends_too() {
    let (mut s, _) = two();
    let (from, to) = (Terminal::Point(100., 600.), Terminal::Point(500., 700.));
    let e = s.connect(0, 0, from, to, RouteKind::Straight, "").unwrap();
    s.bend(0, e, Grip::Leg(0), (300., 500.), 0., false).unwrap();
    let mut keys = Keys::default();
    let before = s.clone();
    for i in 0..10 {
        keys.send(&mut s, DOWN, &[Cell::Line(e)], i > 0, 33, |s| {
            assert!(s.move_edges(0, &[e], 0., 5.).unwrap());
        });
    }
    assert_eq!(s.pages()[0].edges[0].waypoints, [(300., 550.)]);
    assert_one_step(&mut s, &before, "line");
    let before = s.clone();
    for i in 0..10u8 {
        let to = (305. + 5. * f32::from(i), 550.);
        keys.send(&mut s, RIGHT, &[Cell::Line(e)], i > 0, 33, |s| {
            assert!(s.bend(0, e, Grip::Bend(0), to, 0., false).unwrap());
        });
    }
    assert_one_step(&mut s, &before, "bend");
}

#[test]
fn a_line_that_gives_way_later_is_put_back() {
    // The shape comes into the way of a line only after some moves.
    let mut s = DiagramSession::new_blank(2000., 2000.).unwrap();
    let [a, b, c] = [(100., 300.), (600., 300.), (350., 40.)].map(|(x, y)| {
        s.add_node(0, NodeKind::Rectangle, Box2::new(x, y, 100., 80.), "")
            .unwrap()
    });
    let [from, to] = [(a, Port::East), (b, Port::West)].map(|(id, p)| Terminal::Node(id, p));
    s.connect(0, 0, from, to, RouteKind::RightAngled, "")
        .unwrap();
    let before = s.clone();
    let line = |s: &DiagramSession| s.pages()[0].edges[0].waypoints.clone();
    let mut keys = Keys::default();
    keys.hold(&mut s, DOWN, &[c], 2);
    assert_eq!(line(&s), line(&before));
    let mut s = before.clone();
    keys.hold(&mut s, DOWN, &[c], 50);
    assert_ne!(line(&s), line(&before));
    assert_one_step(&mut s, &before, "line in the way");
}

#[test]
fn a_shape_that_enters_a_frame_on_the_way() {
    // The frame is painted after the shape, which goes above it once inside.
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" style="html=0;" vertex="1" parent="1"><mxGeometry x="20" y="200" width="60" height="40" as="geometry"/></mxCell><mxCell id="f" value="Frame" style="swimlane;startSize=20;" vertex="1" parent="1"><mxGeometry x="200" y="100" width="400" height="300" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let a = s.pages()[0].nodes[0].id;
    let before = s.clone();
    Keys::default().hold(&mut s, RIGHT, &[a], 60);
    let page = &s.pages()[0];
    let node = page.nodes.iter().find(|n| n.id == a).unwrap();
    assert!(node.group_id.is_some());
    assert_eq!(page.nodes[1].id, a);
    assert_one_step(&mut s, &before, "into the frame");
}

#[test]
fn a_save_while_the_key_is_held() {
    let (mut s, [a, _]) = two();
    s.mark_saved();
    let before = s.clone();
    let mut keys = Keys::default();
    let cells = [Cell::Shape(a)];
    for i in 0..10 {
        keys.send(&mut s, RIGHT, &cells, i > 0, 33, |s| {
            s.move_selection(0, &[a], 5., 0.).unwrap();
        });
        assert!(s.is_dirty());
        if i == 4 {
            s.mark_saved();
            assert!(!s.is_dirty());
        }
    }
    // It is still one step. What was saved is on neither side of it, so the
    // diagram has unsaved changes on both.
    assert_one_step(&mut s, &before, "saved on the way");
    assert!(s.is_dirty());
    assert!(s.undo());
    assert!(s.is_dirty());
    // Saved at the end, it is clean there again.
    assert!(s.redo());
    s.mark_saved();
    assert!(s.undo() && s.is_dirty());
    assert!(s.redo() && !s.is_dirty());
}
