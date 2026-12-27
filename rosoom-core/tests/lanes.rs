// SPDX-License-Identifier: MPL-2.0
//! Pools: lanes that stay together while they are added, removed, moved and
//! resized, and shapes that go from lane to lane.
use rosoom_core::{
    Box2,
    edit::{
        DiagramNode, DiagramPage, DiagramSession, NodeKind, PoolText, Port, RouteKind, Terminal,
        new_pool_size,
    },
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

/// The place of these labels in the saved file, in its order.
fn in_file(s: &DiagramSession, labels: &[&str]) -> Vec<String> {
    let again = reopened(s);
    let all = page(&again).nodes.iter().map(|n| n.label.clone());
    all.filter(|l| labels.contains(&l.as_str())).collect()
}

#[test]
fn the_file_has_the_lanes_in_their_order() {
    let all = ["Sales", "Billing", "Stock", "Shipping"];
    let (mut s, pool) = with_pool(true, false);
    let lanes = page(&s).pool_lanes(pool);
    // Its shape stands after all the lanes.
    step(&mut s, lanes[0]);
    s.add_lane(0, lanes[0], true, "Billing").unwrap();
    assert_eq!(in_file(&s, &all), all);
    s.undo();
    let copy = s.copy_lane(0, lanes[0], None).unwrap();
    s.set_node_label(0, copy, "Billing", None).unwrap();
    assert_eq!(in_file(&s, &all), all);
    assert_eq!(names(&s, pool), all);
}

#[test]
fn a_shape_from_before_the_pool_is_seen_in_a_lane() {
    let mut s = DiagramSession::new_blank(1200., 900.).unwrap();
    let old = Box2::new(900., 700., 80., 40.);
    let [a, b] = [0., 100.].map(|x| {
        let b = Box2 {
            x: old.x + x,
            ..old
        };
        s.add_node(0, NodeKind::Rectangle, b, "Old").unwrap()
    });
    let text = PoolText {
        title: "Order",
        lanes: &["Sales", "Stock"],
        down: true,
        rtl: false,
    };
    let pool = s.insert_pool(0, 0, (100., 80.), &text).unwrap();
    let lane = page(&s).pool_lanes(pool)[0];
    let before = page(&s).clone();
    s.move_selection(0, &[a], -500., -530.).unwrap();
    let (x, y) = node(&s, a).bounds.center();
    assert_eq!(node(&s, a).group_id, Some(lane));
    assert_eq!(s.hit_test_node(0, x, y), Some(a));
    let after = page(&s).clone();
    assert!(s.undo());
    assert_eq!(*page(&s), before);
    assert!(s.redo());
    assert_eq!(*page(&s), after);
    s.undo();
    // Both at once, and by a new place in the panel.
    s.move_selection(0, &[a, b], -500., -530.).unwrap();
    for id in [a, b] {
        let (x, y) = node(&s, id).bounds.center();
        assert_eq!(s.hit_test_node(0, x, y), Some(id));
    }
    s.undo();
    let place = Box2::new(300., 170., 80., 40.);
    s.resize_node(0, a, place).unwrap();
    let (x, y) = place.center();
    assert_eq!(s.hit_test_node(0, x, y), Some(a));
    assert!(s.undo());
    assert_eq!(*page(&s), before);
}

#[test]
fn a_pool_in_a_pool_keeps_its_lanes_together() {
    let cell = |id: &str, parent: &str, style: &str, [x, y, w, h]: [i32; 4]| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="swimlane;startSize=20;{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        )
    };
    let stack = "childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}{}{}{}</root></mxGraphModel>"#,
        cell("outer", "1", stack, [40, 40, 400, 340]),
        cell("inner", "outer", stack, [0, 20, 400, 220]),
        cell("a", "inner", "horizontal=0;", [0, 20, 400, 100]),
        cell("b", "inner", "horizontal=0;", [0, 120, 400, 100]),
        cell("c", "outer", "horizontal=0;", [0, 240, 400, 100]),
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let [outer, inner, a, b, c] = ["outer", "inner", "a", "b", "c"]
        .map(|name| page(&s).nodes.iter().find(|n| n.label == name).unwrap().id);
    assert_eq!(page(&s).pool_path(b), [outer, inner, b]);
    let place = |s: &DiagramSession, id| {
        let b = node(s, id).bounds;
        (b.x, b.y, b.w, b.h)
    };
    let before = page(&s).clone();
    // The pool gets wider: every lane does.
    let whole = node(&s, outer).bounds;
    s.resize_node(0, outer, Box2 { w: 500., ..whole }).unwrap();
    for id in [outer, inner, a, b, c] {
        assert_eq!(node(&s, id).bounds.w, 500.);
    }
    s.undo();
    // The inner pool gets higher: its last lane fills it, and the next makes room.
    let own = node(&s, inner).bounds;
    s.resize_node(0, inner, Box2 { h: 260., ..own }).unwrap();
    assert_eq!(place(&s, b), (40., 180., 400., 140.));
    assert_eq!(place(&s, c), (40., 320., 400., 100.));
    assert_eq!(place(&s, outer), (40., 40., 400., 380.));
    s.undo();
    // So it does for a new lane, a wider lane and a removed one.
    s.add_lane(0, a, true, "new").unwrap();
    assert_eq!(place(&s, inner), (40., 60., 400., 320.));
    assert_eq!(place(&s, c), (40., 380., 400., 100.));
    assert_eq!(place(&s, outer), (40., 40., 400., 440.));
    s.undo();
    let lane = node(&s, a).bounds;
    s.resize_node(0, a, Box2 { w: 460., ..lane }).unwrap();
    for id in [outer, inner, a, b, c] {
        assert_eq!(node(&s, id).bounds.w, 460.);
    }
    s.undo();
    s.remove_selection(0, &[a]).unwrap();
    assert_eq!(place(&s, c), (40., 180., 400., 100.));
    assert_eq!(place(&s, outer), (40., 40., 400., 240.));
    s.undo();
    // Lanes of both pools at once.
    s.remove_selection(0, &[a, c]).unwrap();
    assert_eq!(place(&s, b), (40., 80., 400., 100.));
    assert_eq!(place(&s, inner), (40., 60., 400., 120.));
    assert_eq!(place(&s, outer), (40., 40., 400., 140.));
    s.undo();
    // It gets no smaller than its lanes can.
    s.resize_node(0, inner, Box2 { h: 30., ..own }).unwrap();
    assert_eq!(place(&s, a).3, 40.);
    assert_eq!(place(&s, b), (40., 120., 400., 40.));
    assert_eq!(place(&s, c), (40., 160., 400., 100.));
    s.undo();
    // A copy of it has copies of its lanes.
    let copy = s.copy_lane(0, inner, None).unwrap();
    assert_eq!(names(&s, copy), ["a", "b"]);
    assert_eq!(names(&s, outer), ["inner", "inner", "c"]);
    s.undo();
    assert_eq!(*page(&s), before);
    // After a pool comes a plain lane, which takes shapes.
    let new = s.add_lane(0, inner, true, "new").unwrap();
    assert_eq!(names(&s, outer), ["inner", "new", "c"]);
    step(&mut s, new);
}

#[test]
fn untouched_lanes_are_written_back_as_they_were() {
    let stack = "childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;own=7;";
    let mut body = String::from(r#"<root><mxCell id="0"/><mxCell id="1" parent="0"/>"#);
    for (id, parent, style, [y, h]) in [
        ("outer", "1", stack, [40, 340]),
        ("inner", "outer", stack, [20, 220]),
        ("a", "inner", "horizontal=0;", [20, 100]),
        ("b", "inner", "horizontal=0;", [120, 100]),
        ("c", "outer", "horizontal=0;", [240, 100]),
        ("step", "c", "rounded=1;", [20, 40]),
    ] {
        let kind = if id == "step" {
            ""
        } else {
            "swimlane;startSize=20;"
        };
        body.push_str(&format!(
            r#"<mxCell id="{id}" value="{id}" style="{kind}{style}" vertex="1" parent="{parent}"><mxGeometry x="0" y="{y}" width="400" height="{h}" as="geometry"/></mxCell>"#
        ));
    }
    body.push_str("</root>");
    let file = format!("<mxGraphModel>{body}</mxGraphModel>");
    let s = DiagramSession::from_drawio(file.as_bytes()).unwrap();
    let saved = write_drawio(&s).unwrap();
    for cell in body.split_inclusive("</mxCell>") {
        assert!(saved.contains(cell), "{cell}\n{saved}");
    }
}

#[test]
fn the_next_shape_stays_in_the_lane() {
    let (mut s, pool) = with_pool(true, false);
    let lane = page(&s).pool_lanes(pool)[1];
    let first = step(&mut s, lane);
    let next = page(&s).next_to(first, (1., 0.), false).unwrap();
    let (_, new) = s.add_next(0, first, next, RouteKind::RightAngled).unwrap();
    assert_eq!(node(&s, new).group_id, Some(lane));
    let (x, y) = node(&s, new).bounds.center();
    assert_eq!(s.hit_test_node(0, x, y), Some(new));
}

type Point = (f32, f32);

fn corners(s: &DiagramSession, line: u64) -> Vec<Point> {
    let edge = page(s).edges.iter().find(|e| e.id == line).unwrap();
    page(s).outline(edge)
}

/// The parts between two bends: does each run upright, and where.
fn middles(path: &[Point]) -> Vec<(bool, f32)> {
    let inner = &path[1..path.len() - 1];
    let part = |w: &[Point]| {
        let upright = (w[0].0 - w[1].0).abs() < 0.01;
        assert!(upright || (w[0].1 - w[1].1).abs() < 0.01, "{path:?}");
        (upright, if upright { w[0].0 } else { w[0].1 })
    };
    inner.windows(2).map(part).collect()
}

/// How close a part between two bends comes to a border beside it.
fn least_gap(s: &DiagramSession, pool: u64, path: &[Point]) -> f32 {
    let mut borders = page(s).pool_lanes(pool);
    borders.push(pool);
    let mut least = f32::INFINITY;
    for (upright, at) in middles(path) {
        for id in &borders {
            let b = node(s, *id).bounds;
            let sides = if upright {
                [b.x, b.x + b.w]
            } else {
                [b.y, b.y + b.h]
            };
            for side in sides {
                least = least.min((side - at).abs());
            }
        }
    }
    least
}

/// A step of this size in the middle of a lane, moved along the lane.
fn step_at(s: &mut DiagramSession, lane: u64, down: bool, along: f32, size: Point) -> u64 {
    let (x, y) = node(s, lane).bounds.center();
    let (x, y) = if down { (x + along, y) } else { (x, y + along) };
    let b = Box2::new(x - size.0 / 2., y - size.1 / 2., size.0, size.1);
    s.add_node(0, NodeKind::Rectangle, b, "Step").unwrap()
}

/// The sides through which a line goes to the next lane.
fn sides(down: bool, rtl: bool) -> [Port; 2] {
    match (down, rtl) {
        (true, _) => [Port::South, Port::North],
        (false, false) => [Port::East, Port::West],
        (false, true) => [Port::West, Port::East],
    }
}

/// A right-angled line drawn as in the window, where it finds its own way.
fn draw_line(s: &mut DiagramSession, from: (u64, Port), to: (u64, Port)) -> u64 {
    let [from, to] = [from, to].map(|(id, port)| Terminal::Node(id, port));
    s.connect(0, 0, from, to, RouteKind::RightAngled, "")
        .unwrap()
}

/// Steps in the first two lanes, and the line from the first to the second.
fn two_steps(down: bool, rtl: bool, size: Point) -> (DiagramSession, u64, [u64; 2], u64) {
    let (mut s, pool) = with_pool(down, rtl);
    let mut lanes = page(&s).pool_lanes(pool);
    if rtl && !down {
        lanes.reverse();
    }
    let a = step_at(&mut s, lanes[0], down, -100., size);
    let b = step_at(&mut s, lanes[1], down, 100., size);
    let [from, to] = sides(down, rtl);
    let line = draw_line(&mut s, (a, from), (b, to));
    (s, pool, [a, b], line)
}

const WAYS: [(bool, bool); 4] = [(true, false), (true, true), (false, false), (false, true)];

#[test]
fn a_line_to_the_next_lane_keeps_off_the_border() {
    for (down, rtl) in WAYS {
        let (mut s, pool, [a, b], line) = two_steps(down, rtl, (80., 40.));
        let path = corners(&s, line);
        assert_eq!(path.len(), 4, "{path:?}");
        let gap = least_gap(&s, pool, &path);
        assert!((gap - 8.).abs() < 0.02, "{down} {rtl}: {gap} {path:?}");
        // The same line is there after the file was closed.
        let again = reopened(&s);
        let other = again.pages()[0].outline(&again.pages()[0].edges[0]);
        assert_eq!(middles(&other), middles(&path));

        // Along the lane the line stays where it is.
        for by in [-30., -10., 5., 40.] {
            let (dx, dy) = if down { (by, 0.) } else { (0., by) };
            s.move_node(0, b, dx, dy).unwrap();
            assert_eq!(middles(&corners(&s, line)), middles(&path));
            s.undo();
        }
        // Toward the next lane it goes over the border once, and not back.
        let border = node(&s, a).bounds.center();
        let mut last = None;
        let mut changes = 0;
        for by in 0..=50 {
            let by = by as f32 * if rtl && !down { -1. } else { 1. };
            let (dx, dy) = if down { (0., by) } else { (by, 0.) };
            if by != 0. {
                s.move_node(0, a, dx, dy).unwrap();
            }
            let now = corners(&s, line);
            let gap = least_gap(&s, pool, &now);
            assert!(gap > 7.98, "{down} {rtl} {by}: {gap} {now:?}");
            let from = if down { border.1 } else { border.0 };
            let half = if down { 60. } else { 100. };
            let over = (middles(&now)[0].1 - from).abs() > half;
            changes += usize::from(last.is_some_and(|was| was != over));
            last = Some(over);
            if by != 0. {
                s.undo();
            }
        }
        assert_eq!((last, changes), (Some(true), 1), "{down} {rtl}");
    }
}

#[test]
fn without_room_a_line_keeps_the_widest_gap() {
    for (down, rtl) in WAYS {
        // 10 from each step to the border, of which a bend needs 8.
        let size = if down { (80., 100.) } else { (180., 40.) };
        let (s, pool, _, line) = two_steps(down, rtl, size);
        let path = corners(&s, line);
        assert_eq!(path.len(), 4, "{path:?}");
        let gap = least_gap(&s, pool, &path);
        assert!((gap - 2.).abs() < 0.02, "{down} {rtl}: {gap} {path:?}");
    }
}

#[test]
fn a_line_crosses_the_lane_between_two_others() {
    for (down, rtl) in WAYS {
        let (mut s, pool, [a, b], _) = two_steps(down, rtl, (80., 40.));
        let mut lanes = page(&s).pool_lanes(pool);
        if rtl && !down {
            lanes.reverse();
        }
        let c = step_at(&mut s, lanes[2], down, -100., (80., 40.));
        let [from, to] = sides(down, rtl);
        let line = draw_line(&mut s, (a, from), (c, to));
        assert_eq!(corners(&s, line).len(), 2, "straight across");
        // The other line shares the port, then turns toward the second lane.
        // Explicit spacing must also leave the through line straight.
        s.reroute_connectors(0).unwrap();
        assert_eq!(corners(&s, line).len(), 2, "straight after rerouting");
        // A step in the way is still gone around, inside the pool.
        let to = node(&s, a).bounds.center();
        let at = node(&s, b).bounds.center();
        let by = if down {
            (to.0 - at.0, 0.)
        } else {
            (0., to.1 - at.1)
        };
        s.move_node(0, b, by.0, by.1).unwrap();
        let path = corners(&s, line);
        assert!(path.len() > 2, "{path:?}");
        let p = node(&s, pool).bounds;
        for (x, y) in &path {
            assert!(p.contains(*x, *y), "{down} {rtl}: {path:?}");
        }
        assert!(least_gap(&s, pool, &path) > 7.98, "{down} {rtl}: {path:?}");
    }
}

#[test]
fn a_line_keeps_off_the_edge_of_a_pool() {
    for rtl in [false, true] {
        // From the last lane to a step as far below the pool.
        let (mut s, pool) = with_pool(true, rtl);
        let lane = *page(&s).pool_lanes(pool).last().unwrap();
        let a = step_at(&mut s, lane, true, -100., (80., 40.));
        let b = Box2::new(500., 80. + 392. + 40., 80., 40.);
        let b = s.add_node(0, NodeKind::Rectangle, b, "After").unwrap();
        assert_eq!(node(&s, b).group_id, None);
        let ends = ((a, Port::South), (b, Port::North));
        let line = draw_line(&mut s, ends.0, ends.1);
        let path = corners(&s, line);
        assert_eq!(path.len(), 4, "{path:?}");
        assert!(least_gap(&s, pool, &path) > 7.98, "{path:?}");

        // A line from a step back to itself.
        let edge = node(&s, pool).bounds;
        let place = Box2::new(edge.x + edge.w - 24. - 80., 140., 80., 40.);
        let c = s.add_node(0, NodeKind::Rectangle, place, "Again").unwrap();
        let ends = ((c, Port::East), (c, Port::South));
        let line = draw_line(&mut s, ends.0, ends.1);
        let path = corners(&s, line);
        assert_eq!(path.len(), 5, "{path:?}");
        assert!(least_gap(&s, pool, &path) > 7.98, "{path:?}");
    }
}

#[test]
fn a_line_keeps_off_the_edge_of_a_table_and_its_title() {
    let file = |style: &str| {
        format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="t" value="Orders" style="{style}strokeColor=#000000;" vertex="1" parent="1"><mxGeometry x="100" y="100" width="400" height="200" as="geometry"/></mxCell></root></mxGraphModel>"#
        )
    };
    for style in ["shape=table;startSize=60;", "swimlane;startSize=60;"] {
        let mut s = DiagramSession::from_drawio(file(style).as_bytes()).unwrap();
        // Across the line below the title, and across the bottom edge.
        for (from, to, border) in [
            ((120., 110.), (400., 180.), 160.),
            ((120., 250.), (400., 320.), 300.),
        ] {
            let [from, to] = [from, to].map(|(x, y)| {
                let place = Box2::new(x, y, 60., 30.);
                s.add_node(0, NodeKind::Rectangle, place, "").unwrap()
            });
            let ends = ((from, Port::South), (to, Port::North));
            let line = draw_line(&mut s, ends.0, ends.1);
            let path = corners(&s, line);
            let parts = middles(&path);
            assert_eq!(parts.len(), 1, "{path:?}");
            assert_eq!(parts[0], (false, border - 8.), "{style} {path:?}");
        }
    }
}

/// Does a level or upright part of the line run through the box?
fn through(path: &[Point], b: Box2) -> bool {
    path.windows(2).any(|w| {
        w[0].0.min(w[1].0) < b.x + b.w
            && w[0].0.max(w[1].0) > b.x
            && w[0].1.min(w[1].1) < b.y + b.h
            && w[0].1.max(w[1].1) > b.y
    })
}

#[test]
fn a_detour_keeps_off_the_names_of_the_lanes() {
    let (mut s, pool) = with_pool(false, false);
    let lanes: Vec<Box2> = page(&s)
        .pool_lanes(pool)
        .into_iter()
        .map(|id| node(&s, id).bounds)
        .collect();
    // Right below the titles. The one between is tall, so the way over it,
    // through the title, is the shorter one.
    let mut at = |i: usize, h: f32| {
        let b = Box2::new(lanes[i].x + 60., lanes[i].y + 38., 80., h);
        s.add_node(0, NodeKind::Rectangle, b, "Step").unwrap()
    };
    let (a, _, c) = (at(0, 40.), at(1, 90.), at(2, 40.));
    let line = draw_line(&mut s, (a, Port::East), (c, Port::West));
    let path = corners(&s, line);
    assert!(path.len() > 2, "{path:?}");
    for lane in lanes {
        let name = Box2::new(lane.x + lane.w / 2. - 15., lane.y + 9., 30., 14.);
        assert!(!through(&path, name), "{name:?} {path:?}");
    }
}

#[test]
fn a_line_from_a_step_to_itself_is_not_moved_onto_another() {
    let (mut s, pool) = with_pool(true, false);
    let edge = node(&s, pool).bounds;
    let right = edge.x + edge.w - 24.;
    let place = Box2::new(right - 80., 140., 80., 40.);
    let c = s.add_node(0, NodeKind::Rectangle, place, "Again").unwrap();
    // Just inside the edge of the pool, where the line would go.
    let other = Box2::new(right + 11., 186., 8., 10.);
    s.add_node(0, NodeKind::Rectangle, other, "").unwrap();
    let line = draw_line(&mut s, (c, Port::East), (c, Port::South));
    let path = corners(&s, line);
    assert_eq!(path.len(), 5, "{path:?}");
    assert!(!through(&path, other), "{path:?}");
    assert!(least_gap(&s, pool, &path) > 7.98, "{path:?}");
}

#[test]
fn the_next_shape_needs_no_room_from_the_other_lanes() {
    let (mut s, pool) = with_pool(true, false);
    let lane = page(&s).pool_lanes(pool)[1];
    let place = Box2::new(160., 250., 140., 80.);
    let first = s.add_node(0, NodeKind::Rectangle, place, "A").unwrap();
    let next = page(&s).next_to(first, (1., 0.), false).unwrap();
    let (_, new) = s.add_next(0, first, next, RouteKind::RightAngled).unwrap();
    assert_eq!(node(&s, new).group_id, Some(lane));
}

/// Three lanes, two steps in the first one and a line that is in that lane too.
fn with_line() -> (DiagramSession, [u64; 4], [u64; 2]) {
    let mut cells = String::new();
    let stack = "childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    for (id, parent, style, [x, y, w, h]) in [
        ("p", "1", stack, [100, 80, 640, 392]),
        ("A", "p", "horizontal=0;", [0, 32, 640, 120]),
        ("B", "p", "horizontal=0;", [0, 152, 640, 120]),
        ("C", "p", "horizontal=0;", [0, 272, 640, 120]),
        ("s1", "A", "", [80, 40, 80, 40]),
        ("s2", "A", "", [300, 40, 80, 40]),
    ] {
        let kind = if id.len() == 1 {
            "swimlane;startSize=32;swimlaneFillColor=#FFFFFF;"
        } else {
            ""
        };
        cells.push_str(&format!(
            r#"<mxCell id="{id}" value="{id}" style="{kind}{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        ));
    }
    let file = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}<mxCell id="e" style="" edge="1" parent="A" source="s1" target="s2"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#
    );
    let s = DiagramSession::from_drawio(file.as_bytes()).unwrap();
    let id = |name: &str| page(&s).nodes.iter().find(|n| n.label == name).unwrap().id;
    let (lanes, steps) = (["p", "A", "B", "C"].map(id), ["s1", "s2"].map(id));
    (s, lanes, steps)
}

#[test]
fn a_line_goes_along_to_the_lane_of_its_steps() {
    let (mut s, [pool, a, b, _], steps) = with_line();
    let before = page(&s).clone();
    assert_eq!(before.edges[0].group_id, Some(a));
    // In its own lane, nothing changes.
    s.move_selection(0, &steps, 10., 0.).unwrap();
    assert_eq!(page(&s).edges[0].group_id, Some(a));
    s.undo();
    s.move_selection(0, &steps, 0., 120.).unwrap();
    assert!(steps.iter().all(|id| node(&s, *id).group_id == Some(b)));
    assert_eq!(page(&s).edges[0].group_id, Some(b));
    let copy = s.copy_lane(0, a, None).unwrap();
    assert_eq!(page(&s).edges.len(), 1);
    assert!(page(&s).nodes.iter().all(|n| n.group_id != Some(copy)));
    s.undo();
    s.remove_selection(0, &[a]).unwrap();
    assert_eq!(page(&s).edges.len(), 1);
    let again = reopened(&s);
    let line = &page(&again).edges[0];
    assert!(line.from_node.is_some() && line.to_node.is_some());
    s.undo();
    s.undo();
    assert_eq!(*page(&s), before);
    // One after the other: in between, only the pool holds both.
    for (step, holder) in [(steps[0], pool), (steps[1], b)] {
        s.move_selection(0, &[step], 0., 120.).unwrap();
        assert_eq!(page(&s).edges[0].group_id, Some(holder));
    }
    s.remove_selection(0, &[a]).unwrap();
    assert_eq!(page(&s).edges.len(), 1);
}

#[test]
fn a_line_in_a_lane_without_its_steps_outlives_the_lane() {
    let (s, _, _) = with_line();
    // A file can have it that way already.
    let xml = write_drawio(&s).unwrap();
    let moved = xml.replacen(r#"edge="1" parent="A""#, r#"edge="1" parent="C""#, 1);
    assert_ne!(xml, moved);
    let mut s = DiagramSession::from_drawio(moved.as_bytes()).unwrap();
    let find =
        |s: &DiagramSession, name: &str| page(s).nodes.iter().find(|n| n.label == name).unwrap().id;
    let (pool, last) = (find(&s, "p"), find(&s, "C"));
    assert_eq!(page(&s).edges[0].group_id, Some(last));
    let copy = s.copy_lane(0, last, None).unwrap();
    assert_eq!(page(&s).edges.len(), 1);
    assert_ne!(copy, last);
    s.undo();
    s.remove_selection(0, &[last]).unwrap();
    let edges = &page(&s).edges;
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].group_id, Some(pool));
    assert!(edges[0].from_node.is_some() && edges[0].to_node.is_some());
}

#[test]
fn a_lane_does_not_get_smaller_than_its_shapes() {
    for down in [true, false] {
        let (mut s, pool) = with_pool(down, false);
        let lanes = page(&s).pool_lanes(pool);
        let first = step(&mut s, lanes[0]);
        let last = step(&mut s, lanes[2]);
        let covers = |s: &DiagramSession, lane: u64, shape: u64| {
            let (l, b) = (node(s, lane).bounds, node(s, shape).bounds);
            b.x + b.w <= l.x + l.w + 0.01 && b.y + b.h <= l.y + l.h + 0.01
        };
        for id in [lanes[0], lanes[2], pool] {
            let b = node(&s, id).bounds;
            let small = Box2 {
                w: 10.,
                h: 10.,
                ..b
            };
            s.resize_node(0, id, small).unwrap();
            check(&s, pool, down);
            assert!(covers(&s, lanes[0], first) && covers(&s, lanes[2], last));
        }
        // An empty one still does.
        let b = node(&s, lanes[1]).bounds;
        let small = if down {
            Box2 { h: 10., ..b }
        } else {
            Box2 { w: 10., ..b }
        };
        s.resize_node(0, lanes[1], small).unwrap();
        let b = node(&s, lanes[1]).bounds;
        assert!(((if down { b.h } else { b.w }) - 40.).abs() < 0.01);
    }
}

/// Where the cell with this id is in the file.
fn at(xml: &str, id: &str) -> usize {
    xml.find(&format!(r#"<mxCell id="{id}""#)).unwrap()
}

#[test]
fn no_lane_covers_a_line_in_the_file() {
    let (mut s, _, steps) = with_line();
    let untouched = write_drawio(&s).unwrap();
    // As draw.io has it: every step after its lane, and the line after them.
    let cells: Vec<&str> = untouched.split_inclusive("</mxCell>").collect();
    let cell = |id: &str| {
        let found = cells
            .iter()
            .find(|c| c.contains(&format!(r#"<mxCell id="{id}""#)));
        let found = found.unwrap();
        &found[found.find(&format!(r#"<mxCell id="{id}""#)).unwrap()..]
    };
    let label = r#"<mxCell id="text" value="Yes" style="edgeLabel;" vertex="1" connectable="0" parent="e"><mxGeometry relative="1" as="geometry"/></mxCell>"#;
    let body = ["p", "A", "s1", "s2", "e", "text", "B", "C"]
        .map(|id| if id == "text" { label } else { cell(id) })
        .join("\n");
    let file = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{body}</root></mxGraphModel>"#
    );
    let mut s2 = DiagramSession::from_drawio(file.as_bytes()).unwrap();
    assert!(write_drawio(&s2).unwrap().contains(&body));
    let find =
        |s: &DiagramSession, name: &str| page(s).nodes.iter().find(|n| n.label == name).unwrap().id;
    let second = find(&s2, "s2");
    for (s, step) in [(&mut s, steps[1]), (&mut s2, second)] {
        s.move_selection(0, &[step], 0., 240.).unwrap();
        let xml = write_drawio(s).unwrap();
        assert!(at(&xml, "e") > at(&xml, "C"), "{xml}");
        assert_eq!(xml.matches(r#"<mxCell id="e""#).count(), 1);
        let again = reopened(s);
        assert_eq!(page(&again).nodes.len(), page(s).nodes.len());
        let line = &page(&again).edges[0];
        assert!(line.from_node.is_some() && line.to_node.is_some());
        s.undo();
    }
    // Where it was, it stays.
    s2.move_selection(0, &[second], 10., 0.).unwrap();
    let xml = write_drawio(&s2).unwrap();
    assert!(at(&xml, "e") < at(&xml, "B"));
    s2.undo();
    s2.move_selection(0, &[second], 0., 240.).unwrap();
    let xml = write_drawio(&s2).unwrap();
    assert!(at(&xml, "text") > at(&xml, "C"));
    s2.undo();
    assert!(write_drawio(&s2).unwrap().contains(&body));

    // A line of the pool, and another lane with steps.
    let own = file.replacen(r#"edge="1" parent="A""#, r#"edge="1" parent="p""#, 1);
    assert_ne!(own, file);
    let mut s = DiagramSession::from_drawio(own.as_bytes()).unwrap();
    let a = find(&s, "A");
    let copy = s.copy_lane(0, a, None).unwrap();
    let xml = write_drawio(&s).unwrap();
    assert!(at(&xml, "e") > at(&xml, "C"), "{xml}");
    let new = format!(r#"<mxCell id="n{copy}""#);
    assert!(at(&xml, "e") > xml.find(&new).unwrap(), "{xml}");
}

#[test]
fn the_next_shape_keeps_off_a_title_at_the_side() {
    for rtl in [false, true] {
        let (mut s, pool) = with_pool(true, rtl);
        let lane = page(&s).pool_lanes(pool)[1];
        let b = node(&s, lane).bounds;
        // The place beside it is in the lane, but on its title.
        let x = if rtl { b.x + b.w - 290. } else { b.x + 190. };
        let place = Box2::new(x, b.y + 20., 100., 80.);
        let first = s.add_node(0, NodeKind::Rectangle, place, "A").unwrap();
        let way = if rtl { (1., 0.) } else { (-1., 0.) };
        let next = page(&s).next_to(first, way, rtl).unwrap();
        let (_, new) = s.add_next(0, first, next, RouteKind::RightAngled).unwrap();
        let new = node(&s, new).bounds;
        let (from, to) = if rtl {
            (b.x, b.x + b.w - 32.)
        } else {
            (b.x + 32., b.x + b.w)
        };
        assert!(new.x >= from && new.x + new.w <= to, "{new:?}");
    }
}

/// A pool with the lanes A, B and C, and these cells written right after A.
fn with_loose(cells: &str, more: i32) -> DiagramSession {
    let stack = "childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    let cell = |id: &str, parent: &str, style: &str, y: i32, h: i32| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="swimlane;startSize=32;swimlaneFillColor=#FFFFFF;{style}" vertex="1" parent="{parent}"><mxGeometry x="0" y="{y}" width="640" height="{h}" as="geometry"/></mxCell>"#
        )
    };
    let file = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" parent="0"/>{}{}{cells}{}{}</root></mxGraphModel>"#,
        cell("p", "1", stack, 0, 392 + more),
        cell("A", "p", "horizontal=0;", 32, 120),
        cell("B", "p", "horizontal=0;", 152 + more, 120),
        cell("C", "p", "horizontal=0;", 272 + more, 120),
    );
    DiagramSession::from_drawio(file.as_bytes()).unwrap()
}

fn plain(id: &str, parent: &str, [x, y, w, h]: [i32; 4]) -> String {
    format!(
        r#"<mxCell id="{id}" value="{id}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
    )
}

fn named(s: &DiagramSession, name: &str) -> u64 {
    let nodes = &page(s).nodes;
    nodes.iter().find(|n| n.label == name).unwrap().id
}

#[test]
fn lanes_in_another_order_cover_no_other_shape() {
    let own = plain("own", "p", [60, 60, 80, 40]);
    let above = plain("above", "2", [200, 60, 80, 40]);
    let mut s = with_loose(&(own + &above), 0);
    let [pool, a, own, above] = ["p", "A", "own", "above"].map(|n| named(&s, n));
    let before = page(&s).clone();
    let in_front = |s: &DiagramSession| {
        let place = |id| page(s).nodes.iter().position(|n| n.id == id).unwrap();
        for lane in page(s).pool_lanes(pool) {
            assert!(place(own) > place(lane) && place(above) > place(lane));
        }
        let xml = write_drawio(s).unwrap();
        for lane in ["A", "B", "C"] {
            assert!(at(&xml, "own") > at(&xml, lane), "{xml}");
        }
    };
    s.move_lane(0, a, 2).unwrap();
    assert_eq!(names(&s, pool), ["B", "C", "A"]);
    in_front(&s);
    // The one in the pool goes along with the lane under it.
    let old = |id| before.nodes.iter().find(|n| n.id == id).unwrap().bounds;
    let moved = node(&s, own).bounds;
    assert_eq!((moved.y, moved.h), (old(own).y + 240., old(own).h));
    assert_eq!(node(&s, own).group_id, Some(pool));
    assert_eq!(node(&s, above).bounds, old(above));
    let again = reopened(&s);
    assert_eq!(node(&again, named(&again, "own")).bounds, moved);
    s.undo();
    assert_eq!(*page(&s), before);
    s.add_lane(0, a, false, "new").unwrap();
    in_front(&s);
    assert_eq!(node(&s, own).bounds.y, old(own).y + 120.);
    // The lane does not get too small for it.
    let b = node(&s, a).bounds;
    s.resize_node(0, a, Box2 { h: 10., ..b }).unwrap();
    let (lane, shape) = (node(&s, a).bounds, node(&s, own).bounds);
    assert_eq!(lane.y + lane.h, shape.y + shape.h);
}

#[test]
fn a_shape_among_the_lanes_keeps_its_place_there() {
    let mut s = with_loose(&plain("strip", "p", [0, 152, 640, 40]), 40);
    let [pool, a, b, strip] = ["p", "A", "B", "strip"].map(|n| named(&s, n));
    let before = page(&s).clone();
    let stack = |s: &DiagramSession, ids: &[(u64, f32)]| {
        let mut y = node(s, pool).bounds.y + 32.;
        for &(id, h) in ids {
            let b = node(s, id).bounds;
            assert_eq!((b.y, b.h, b.w), (y, h, 640.));
            y += h;
        }
        let end = node(s, pool).bounds;
        assert_eq!(end.y + end.h, y);
    };
    let c = named(&s, "C");
    stack(&s, &[(a, 120.), (strip, 40.), (b, 120.), (c, 120.)]);
    s.move_lane(0, a, 1).unwrap();
    stack(&s, &[(strip, 40.), (b, 120.), (a, 120.), (c, 120.)]);
    s.undo();
    s.move_lane(0, c, 1).unwrap();
    stack(&s, &[(a, 120.), (strip, 40.), (c, 120.), (b, 120.)]);
    s.undo();
    let new = s.add_lane(0, a, true, "new").unwrap();
    stack(
        &s,
        &[(a, 120.), (new, 120.), (strip, 40.), (b, 120.), (c, 120.)],
    );
    s.undo();
    s.remove_selection(0, &[a]).unwrap();
    stack(&s, &[(strip, 40.), (b, 120.), (c, 120.)]);
    s.undo();
    s.remove_selection(0, &[strip]).unwrap();
    stack(&s, &[(a, 120.), (b, 120.), (c, 120.)]);
    s.undo();
    assert_eq!(*page(&s), before);
}

#[test]
fn a_pool_without_lanes_is_still_a_pool() {
    for (down, rtl) in [(true, false), (true, true), (false, false)] {
        let (mut s, pool) = with_pool(down, rtl);
        let lanes = page(&s).pool_lanes(pool);
        let steps = [0, 1].map(|i| step(&mut s, lanes[i]));
        let end = |i: usize| {
            rosoom_core::edit::Terminal::Node(steps[i], rosoom_core::edit::Port::Floating)
        };
        s.connect(0, 0, end(0), end(1), RouteKind::RightAngled, "")
            .unwrap();
        let before = page(&s).clone();
        let xml = page(&s).clipboard_xml(&[lanes[0]], None).unwrap();
        let copy = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        s.remove_selection(0, &lanes).unwrap();
        let bounds = node(&s, pool).bounds;
        assert_eq!((page(&s).nodes.len(), page(&s).edges.len()), (1, 0));
        assert_eq!(bounds, before.nodes[0].bounds);
        // Also in the file.
        let mut again = reopened(&s);
        let id = page(&again).nodes[0].id;
        assert!(page(&again).pool_part(id).is_some_and(|p| p.lane.is_none()));
        assert_eq!(page(&again).table_part(id), None);
        let wide = Box2 {
            w: bounds.w + 40.,
            ..bounds
        };
        again.resize_node(0, id, wide).unwrap();
        assert_eq!(node(&again, id).bounds, wide);
        let name = if rtl { "المسار 1" } else { "Lane 1" };
        let new = again.add_lane(0, id, true, name).unwrap();
        assert_eq!(names(&again, id), [name]);
        check(&again, id, down);
        assert_eq!(node(&again, id).bounds, wide);
        step(&mut again, new);
        let flipped = node(&again, new).source_style.contains("flipH=1");
        assert_eq!(flipped, rtl && down);
        again.add_lane(0, new, true, "next").unwrap();
        check(&again, id, down);
        // A copied lane goes in it as well, and the pool gets as long as that.
        let made = s.paste_in_pool(0, pool, page(&copy)).unwrap().unwrap();
        assert_eq!(page(&s).pool_lanes(pool), [made]);
        check(&s, pool, down);
        assert_eq!(page(&s).nodes.len(), 3);
        s.undo();
        s.undo();
        assert_eq!(*page(&s), before);
    }
    // Nor does a shape that is left in it change that.
    let mut s = with_loose(&plain("own", "p", [60, 60, 80, 40]), 0);
    let ids = ["p", "A", "B", "C", "own"].map(|n| named(&s, n));
    let place = node(&s, ids[4]).bounds;
    s.remove_selection(0, &ids[1..4]).unwrap();
    let mut s = reopened(&s);
    let [pool, own] = ["p", "own"].map(|n| named(&s, n));
    let new = s.add_lane(0, pool, true, "new").unwrap();
    assert_eq!(names(&s, pool), ["new"]);
    check(&s, pool, true);
    assert_eq!(node(&s, own).bounds, place);
    let at = |id| page(&s).nodes.iter().position(|n| n.id == id).unwrap();
    assert!(at(own) > at(new));
    // An empty list of rows is none.
    let list = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="c" value="c" style="swimlane;childLayout=stackLayout;horizontal=1;startSize=26;horizontalStack=0;resizeParent=1;resizeParentMax=0;resizeLast=0;collapsible=1;marginBottom=0;" vertex="1" parent="1"><mxGeometry width="140" height="26" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let s = DiagramSession::from_drawio(list.as_bytes()).unwrap();
    let id = page(&s).nodes[0].id;
    assert_eq!(page(&s).pool_part(id), None);
    assert!(page(&s).table_part(id).is_some());
}

/// A pool with a pool in it, and a lane below that one, which is `more` lower.
fn with_inner(cells: &str, more: i32) -> DiagramSession {
    nested(cells, more, false)
}

fn nested(cells: &str, more: i32, three: bool) -> DiagramSession {
    let stack = "childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    let cell = |id: &str, parent: &str, style: &str, y: i32, h: i32| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="swimlane;startSize=32;{style}" vertex="1" parent="{parent}"><mxGeometry x="0" y="{y}" width="640" height="{h}" as="geometry"/></mxCell>"#
        )
    };
    let file = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}{}{}{}{cells}</root></mxGraphModel>"#,
        if three {
            cell("root", "1", stack, 0, 576 + more)
                + &cell("outer", "root", stack, 32, 424 + more)
                + &cell("tail", "root", "horizontal=0;", 456 + more, 120)
        } else {
            cell("outer", "1", stack, 0, 424 + more)
        },
        cell("inner", "outer", stack, 32, 272),
        cell("a", "inner", "horizontal=0;", 32, 120),
        cell("b", "inner", "horizontal=0;", 152, 120),
        cell("B", "outer", "horizontal=0;", 304 + more, 120),
    );
    DiagramSession::from_drawio(file.as_bytes()).unwrap()
}

#[test]
fn refilling_an_inner_pool_keeps_its_place_in_every_ancestor() {
    for three in [false, true] {
        let mut s = nested("", 0, three);
        let ids = ["a", "b"].map(|name| named(&s, name));
        s.remove_selection(0, &ids).unwrap();
        let mut s = reopened(&s);
        let [outer, inner, sibling] = ["outer", "inner", "B"].map(|name| named(&s, name));
        let empty = page(&s).clone();
        assert_eq!(page(&s).lane_target(inner).unwrap().pool, inner);
        assert_eq!(page(&s).pool_part(inner).unwrap().pool, outer);
        // At three levels "outer" is itself a lane of "root".
        for target in [sibling, outer].into_iter().take(if three { 1 } else { 2 }) {
            let added = s.add_lane(0, target, true, "beside").unwrap();
            assert_eq!(page(&s).pool_lanes(outer), [inner, sibling, added]);
            assert!(page(&s).pool_lanes(inner).is_empty());
            assert!(s.undo());
            assert_eq!(*page(&s), empty);
        }

        // A copy longer than the available room moves every following lane.
        let (source, pool) = with_pool(true, true);
        let xml = page(&source)
            .clipboard_xml(&page(&source).pool_lanes(pool), None)
            .unwrap();
        let copy = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        for paste in [false, true] {
            let made = if paste {
                s.paste_in_pool(0, inner, page(&copy)).unwrap().unwrap()
            } else {
                s.add_lane(0, inner, true, "المسار 1").unwrap()
            };
            assert_eq!(node(&s, made).group_id, Some(inner));
            assert!(node(&s, made).source_style.contains("flipH=1"));
            assert_eq!(page(&s).pool_lanes(inner).len(), if paste { 3 } else { 1 });
            let filled = page(&s).clone();
            let again = reopened(&s);
            for doc in [&s, &again] {
                let inner = named(doc, "inner");
                assert_eq!(names(doc, named(doc, "outer")), ["inner", "B"]);
                assert_eq!(names(doc, inner), names(&s, named(&s, "inner")));
                let path = page(doc).pool_path(inner);
                assert_eq!(path.len(), if three { 3 } else { 2 });
                for pool in path {
                    check(doc, pool, true);
                    let n = node(doc, pool);
                    let old = empty.nodes.iter().find(|v| v.label == n.label).unwrap();
                    assert_eq!(n.bounds.h, old.bounds.h + if paste { 120. } else { 0. });
                }
            }
            assert!(s.undo());
            assert_eq!(*page(&s), empty);
            assert!(s.redo());
            assert_eq!(*page(&s), filled);
            assert!(s.undo());
        }
    }
}

#[test]
fn a_pool_in_a_pool_that_grows_takes_the_shapes_below_it_along() {
    let own = |y| plain("own", "outer", [60, y, 80, 40]);
    let strip = plain("strip", "outer", [0, 304, 640, 40]);
    for (cells, more, moving) in [
        (own(330), 0, &["B", "own"][..]),
        (strip + &own(370), 40, &["strip", "B", "own"][..]),
    ] {
        let mut s = with_inner(&cells, more);
        let before = page(&s).clone();
        let old = |id| before.nodes.iter().find(|n| n.id == id).unwrap().bounds;
        let b = named(&s, "b");
        for higher in [false, true] {
            if higher {
                let now = node(&s, b).bounds;
                let next = Box2 { h: 240., ..now };
                s.resize_node(0, b, next).unwrap();
            } else {
                s.add_lane(0, b, true, "new").unwrap();
            }
            for name in moving {
                let id = named(&s, name);
                let was = old(id);
                let y = was.y + 120.;
                assert_eq!(node(&s, id).bounds, Box2 { y, ..was }, "{name}");
            }
            let [outer, last] = ["outer", "B"].map(|n| node(&s, named(&s, n)).bounds);
            assert_eq!(outer.y + outer.h, last.y + last.h);
            s.undo();
            assert_eq!(*page(&s), before);
        }
        // Wider: what fills the pool still does.
        let outer = named(&s, "outer");
        let was = node(&s, outer).bounds;
        let now = node(&s, b).bounds;
        s.resize_node(0, b, Box2 { w: 700., ..now }).unwrap();
        for name in moving.iter().filter(|n| **n != "own") {
            assert_eq!(node(&s, named(&s, name)).bounds.w, 700., "{name}");
        }
        assert_eq!(node(&s, outer).bounds, Box2 { w: 700., ..was });
    }
}

#[test]
fn no_shape_ends_up_outside_when_a_lane_goes() {
    // It lies on the last lane.
    let mut s = with_loose(&plain("own", "p", [60, 300, 80, 40]), 0);
    let [pool, a, b, c, own] = ["p", "A", "B", "C", "own"].map(|n| named(&s, n));
    let place = node(&s, own).bounds;
    let copy = page(&s).clipboard_xml(&[a], None).unwrap();
    let copy = DiagramSession::from_drawio(copy.as_bytes()).unwrap();
    let covered = |s: &DiagramSession| {
        assert_eq!(node(s, own).bounds, place);
        let end = node(s, pool).bounds;
        assert_eq!(end.y + end.h, place.y + place.h);
        check(s, pool, true);
    };
    s.remove_selection(0, &[c]).unwrap();
    covered(&s);
    s.undo();
    // A pasted lane is only 120 high.
    s.remove_selection(0, &[a, b, c]).unwrap();
    s.paste_in_pool(0, pool, page(&copy)).unwrap().unwrap();
    covered(&s);
}

#[test]
fn text_in_the_title_or_below_a_pool_is_no_lane() {
    let cells = plain("top", "p", [0, 0, 640, 30]) + &plain("below", "p", [0, 400, 640, 30]);
    let mut s = with_loose(&cells, 0);
    let ids = ["top", "below", "A"].map(|n| named(&s, n));
    let old = ids.map(|id| node(&s, id).bounds);
    s.move_lane(0, ids[2], 2).unwrap();
    assert_eq!(node(&s, ids[0]).bounds, old[0]);
    assert_eq!(node(&s, ids[1]).bounds, old[1]);
    let pool = named(&s, "p");
    check(&s, pool, true);
    // Nor does it keep the pool from getting shorter.
    s.remove_selection(0, &[ids[2]]).unwrap();
    check(&s, pool, true);
    assert_eq!(node(&s, pool).bounds.h, 272.);
}

#[test]
fn a_list_without_rows_or_with_narrow_ones_is_no_pool() {
    let list = |rows: &str| {
        let file = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="c" value="c" style="swimlane;childLayout=stackLayout;horizontal=1;startSize=26;horizontalStack=0;resizeParent=1;" vertex="1" parent="1"><mxGeometry width="140" height="78" as="geometry"/></mxCell>{rows}</root></mxGraphModel>"#
        );
        DiagramSession::from_drawio(file.as_bytes()).unwrap()
    };
    for rows in [String::new(), plain("row", "c", [0, 26, 100, 26])] {
        let s = list(&rows);
        let id = named(&s, "c");
        assert_eq!(page(&s).pool_part(id), None);
        assert!(page(&s).table_part(id).is_some_and(|p| p.row.is_none()));
    }
}
