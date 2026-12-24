// SPDX-License-Identifier: MPL-2.0
//! Pools: lanes that stay together while they are added, removed, moved and
//! resized, and shapes that go from lane to lane.
use rosoom_core::{
    Box2,
    edit::{DiagramNode, DiagramPage, DiagramSession, NodeKind, PoolText, new_pool_size},
    write::write_drawio,
};

fn with_pool(down: bool, rtl: bool) -> (DiagramSession, u64) {
    let mut s = DiagramSession::new_blank(1200., 900.).unwrap();
    let text = PoolText {
        title: "Order",
        lanes: &["Sales", "Stock", "Shipping"],
        down,
        rtl,
    };
    let id = s.insert_pool(0, 0, (100., 80.), &text).unwrap();
    (s, id)
}

fn page(s: &DiagramSession) -> &DiagramPage {
    &s.pages()[0]
}

fn node(s: &DiagramSession, id: u64) -> &DiagramNode {
    page(s).nodes.iter().find(|n| n.id == id).unwrap()
}

fn names(s: &DiagramSession, pool: u64) -> Vec<String> {
    let lanes = page(s).pool_lanes(pool).into_iter();
    lanes.map(|id| node(s, id).label.clone()).collect()
}

/// The lanes fill the pool beside its title without a gap.
fn check(s: &DiagramSession, pool: u64, down: bool) {
    let p = node(s, pool).bounds;
    let mut at = if down { p.y } else { p.x };
    let title = 32.;
    if down {
        at += title;
    }
    for id in page(s).pool_lanes(pool) {
        let b = node(s, id).bounds;
        if down {
            assert!((b.y - at).abs() < 0.01, "{b:?} at {at}");
            assert_eq!((b.x, b.w), (p.x, p.w));
            at += b.h;
        } else {
            assert!((b.x - at).abs() < 0.01, "{b:?} at {at}");
            assert_eq!((b.y, b.h), (p.y + title, p.h - title));
            at += b.w;
        }
    }
    let end = if down { p.y + p.h } else { p.x + p.w };
    assert!((at - end).abs() < 0.01, "{at} {end}");
}

fn step(s: &mut DiagramSession, lane: u64) -> u64 {
    let (x, y) = node(s, lane).bounds.center();
    let b = Box2::new(x - 40., y - 20., 80., 40.);
    let id = s.add_node(0, NodeKind::Rectangle, b, "Step").unwrap();
    assert_eq!(node(s, id).group_id, Some(lane));
    id
}

fn reopened(s: &DiagramSession) -> DiagramSession {
    DiagramSession::from_drawio(write_drawio(s).unwrap().as_bytes()).unwrap()
}

#[test]
fn a_new_pool_has_its_lanes_across_or_down() {
    for (down, rtl) in [(true, false), (true, true), (false, false), (false, true)] {
        let (mut s, pool) = with_pool(down, rtl);
        let (w, h) = new_pool_size(3, down);
        assert_eq!(node(&s, pool).bounds, Box2::new(100., 80., w, h));
        check(&s, pool, down);
        // Side by side and right to left, the first lane is on the right.
        let expected = if rtl && !down {
            ["Shipping", "Stock", "Sales"]
        } else {
            ["Sales", "Stock", "Shipping"]
        };
        assert_eq!(names(&s, pool), expected);
        let lane = page(&s).pool_lanes(pool)[0];
        let part = page(&s).pool_part(lane).unwrap();
        assert_eq!((part.pool, part.lane, part.down), (pool, Some(lane), down));
        assert!(page(&s).table_part(lane).is_none());
        // Selected as one.
        assert_eq!(page(&s).selectable(), [pool]);
        s.undo();
        assert!(page(&s).nodes.is_empty());
    }
}

#[test]
fn lanes_are_added_moved_and_removed_with_their_shapes() {
    for down in [true, false] {
        let (mut s, pool) = with_pool(down, false);
        let lanes = page(&s).pool_lanes(pool);
        let shape = step(&mut s, lanes[1]);
        let offset = |s: &DiagramSession| {
            let (a, b) = (node(s, shape).bounds, node(s, lanes[1]).bounds);
            (a.x - b.x, a.y - b.y)
        };
        let was = offset(&s);
        let new = s.add_lane(0, lanes[0], true, "Billing").unwrap();
        assert_eq!(names(&s, pool), ["Sales", "Billing", "Stock", "Shipping"]);
        assert_eq!(node(&s, new).label, "Billing");
        check(&s, pool, down);
        assert_eq!(offset(&s), was);
        s.add_lane(0, pool, false, "First").unwrap();
        s.add_lane(0, pool, true, "Last").unwrap();
        assert_eq!(names(&s, pool).first().unwrap(), "First");
        assert_eq!(names(&s, pool).last().unwrap(), "Last");
        check(&s, pool, down);
        for _ in 0..2 {
            s.undo();
        }

        // Dropped on the first lane, it takes its place.
        let far = if down { (0., -250.) } else { (-420., 0.) };
        s.move_selection(0, &[lanes[1]], far.0, far.1).unwrap();
        assert_eq!(names(&s, pool), ["Stock", "Sales", "Billing", "Shipping"]);
        check(&s, pool, down);
        assert_eq!(offset(&s), was);
        // A little is not enough, and a lane does not leave its pool.
        let little = if down { (300., 20.) } else { (20., 300.) };
        s.move_selection(0, &[lanes[1]], little.0, little.1)
            .unwrap();
        assert_eq!(names(&s, pool), ["Stock", "Sales", "Billing", "Shipping"]);
        assert!(s.nudge_lane(0, lanes[1], true).unwrap());
        assert!(!s.nudge_lane(0, lanes[0], false).unwrap());
        assert_eq!(names(&s, pool), ["Sales", "Stock", "Billing", "Shipping"]);
        // The file has them in this order too.
        let again = reopened(&s);
        let id = page(&again).nodes.iter().find(|n| n.label == "Order");
        assert_eq!(names(&again, id.unwrap().id), names(&s, pool));

        let before = node(&s, pool).bounds;
        s.remove_selection(0, &[lanes[1]]).unwrap();
        assert_eq!(names(&s, pool), ["Sales", "Billing", "Shipping"]);
        check(&s, pool, down);
        assert!(page(&s).nodes.iter().all(|n| n.id != shape));
        s.undo();
        assert_eq!(node(&s, pool).bounds, before);
        assert_eq!(offset(&s), was);
    }
}

#[test]
fn the_lines_of_a_deleted_lane_go_with_it() {
    use rosoom_core::edit::{Port, RouteKind, Terminal};
    let (mut s, pool) = with_pool(true, false);
    let lanes = page(&s).pool_lanes(pool);
    let steps = [0, 1, 2].map(|i| step(&mut s, lanes[i]));
    for [a, b] in [[0, 1], [1, 2], [0, 2]] {
        let end = |i: usize| Terminal::Node(steps[i], Port::Floating);
        s.connect(0, 0, end(a), end(b), RouteKind::RightAngled, "")
            .unwrap();
    }
    let kept = page(&s).edges[2].id;
    let before = page(&s).clone();
    s.remove_selection(0, &[lanes[1]]).unwrap();
    check(&s, pool, true);
    let edges = &page(&s).edges;
    assert_eq!(edges.iter().map(|e| e.id).collect::<Vec<_>>(), [kept]);
    assert!(s.undo());
    assert_eq!(*page(&s), before);
}

#[test]
fn a_copied_lane_goes_in_the_pool_with_its_shapes() {
    for down in [true, false] {
        let (mut s, pool) = with_pool(down, false);
        let lanes = page(&s).pool_lanes(pool);
        let first = step(&mut s, lanes[0]);
        let inset = node(&s, first).bounds.x - node(&s, lanes[0]).bounds.x;
        let before = page(&s).clone();
        let xml = page(&s).clipboard_xml(&[lanes[0]], None).unwrap();
        let copy = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let made = s.paste_in_pool(0, lanes[1], page(&copy)).unwrap().unwrap();
        check(&s, pool, down);
        assert_eq!(names(&s, pool), ["Sales", "Stock", "Sales", "Shipping"]);
        let mut inside = page(&s).nodes.iter().filter(|n| n.group_id == Some(made));
        let moved = inside.next().unwrap();
        assert_eq!(moved.label, "Step");
        assert!((moved.bounds.x - node(&s, made).bounds.x - inset).abs() < 0.01);
        assert!(inside.next().is_none());
        let again = reopened(&s);
        assert_eq!(page(&again).nodes.len(), page(&s).nodes.len());
        assert!(s.undo());
        assert_eq!(*page(&s), before);
        // Let go before the first one, after itself and at the end.
        for (by, place) in [(-150., 0), (30., 2), (900., 3)] {
            let copy = s.copy_lane(0, lanes[1], Some((by, by))).unwrap();
            check(&s, pool, down);
            assert_eq!(page(&s).pool_lanes(pool)[place], copy, "{by}");
            assert!(s.undo());
        }
        s.rotate_nodes(0, &[pool, lanes[0]], 30.).unwrap();
        assert_eq!(*page(&s), before);
        // A shape is not a lane.
        let xml = page(&s).clipboard_xml(&[first], None).unwrap();
        let copy = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        assert_eq!(s.paste_in_pool(0, lanes[1], page(&copy)).unwrap(), None);
    }
}

#[test]
fn a_new_size_moves_the_other_lanes_and_keeps_the_shapes() {
    for down in [true, false] {
        let (mut s, pool) = with_pool(down, false);
        let lanes = page(&s).pool_lanes(pool);
        let first = step(&mut s, lanes[0]);
        let last = step(&mut s, lanes[2]);
        let (a, b) = (node(&s, first).bounds, node(&s, last).bounds);
        let mut size = node(&s, lanes[0]).bounds;
        size.w += 60.;
        size.h += 50.;
        s.resize_node(0, lanes[0], size).unwrap();
        check(&s, pool, down);
        assert_eq!(node(&s, first).bounds, a);
        let moved = node(&s, last).bounds;
        assert_eq!((moved.w, moved.h), (b.w, b.h));
        let by = if down { (0., 50.) } else { (60., 0.) };
        assert_eq!((moved.x - b.x, moved.y - b.y), by);
        // The pool from its other corner: all lanes follow, and the last ends it.
        let mut whole = node(&s, pool).bounds;
        whole.x -= 30.;
        whole.y -= 20.;
        whole.w += 30.;
        whole.h += 20.;
        s.resize_node(0, pool, whole).unwrap();
        assert_eq!(node(&s, pool).bounds, whole);
        check(&s, pool, down);
        // It never gets smaller than its lanes.
        s.resize_node(
            0,
            pool,
            Box2 {
                w: 10.,
                h: 10.,
                ..whole
            },
        )
        .unwrap();
        check(&s, pool, down);
        assert!(
            lanes
                .iter()
                .all(|l| node(&s, *l).bounds.w >= 40. && node(&s, *l).bounds.h >= 39.9)
        );
    }
}

#[test]
fn a_shape_goes_from_lane_to_lane_and_out() {
    let (mut s, pool) = with_pool(true, false);
    let lanes = page(&s).pool_lanes(pool);
    let shape = step(&mut s, lanes[0]);
    assert_eq!(
        page(&s).landing(shape, (0., 120.)),
        Some(node(&s, lanes[1]).bounds)
    );
    s.move_selection(0, &[shape], 0., 120.).unwrap();
    assert_eq!(node(&s, shape).group_id, Some(lanes[1]));
    // Over the line between two lanes, its middle decides.
    s.move_selection(0, &[shape], 0., 50.).unwrap();
    assert_eq!(node(&s, shape).group_id, Some(lanes[1]));
    let again = reopened(&s);
    let step = page(&again)
        .nodes
        .iter()
        .find(|n| n.label == "Step")
        .unwrap();
    assert_eq!(
        node(&again, step.group_id.unwrap()).label,
        node(&s, lanes[1]).label
    );
    assert_eq!(step.bounds, node(&s, shape).bounds);
    // It moves with the pool.
    let at = node(&s, shape).bounds;
    s.move_selection(0, &[pool], 40., 30.).unwrap();
    assert_eq!(
        node(&s, shape).bounds,
        Box2 {
            x: at.x + 40.,
            y: at.y + 30.,
            ..at
        }
    );
    s.move_selection(0, &[shape], 0., 600.).unwrap();
    assert_eq!(node(&s, shape).group_id, None);
    assert_eq!(page(&s).landing(shape, (0., 0.)), None);
}

#[test]
fn a_locked_pool_does_not_change() {
    let (mut s, pool) = with_pool(true, false);
    let lane = page(&s).pool_lanes(pool)[0];
    let mut layer = page(&s).layers[0].clone();
    layer.locked = true;
    s.change_layer(0, 0, layer).unwrap();
    let before = page(&s).nodes.clone();
    assert!(s.add_lane(0, lane, true, "x").is_err());
    assert!(s.move_lane(0, lane, 2).is_err());
    assert!(s.remove_selection(0, &[lane]).is_err());
    assert_eq!(page(&s).nodes, before);
}
