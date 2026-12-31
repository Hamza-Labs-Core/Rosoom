// SPDX-License-Identifier: MPL-2.0
//! A curve that Rosoom shapes goes around the shapes between its ends.
use rosoom_core::{
    Box2, Item,
    edit::{DiagramSession, Grip, NodeKind, Port, RouteKind, Terminal},
    write::write_drawio,
};

type Point = (f32, f32);

const FAR: Box2 = Box2 {
    x: 250.,
    y: 400.,
    w: 100.,
    h: 80.,
};
const BETWEEN: Box2 = Box2 { y: 80., ..FAR };

/// A curve from A to B, and another shape. Its ids are always the same.
fn drawing(other: Box2) -> (DiagramSession, u64, u64) {
    let mut s = DiagramSession::new_blank(700., 600.).unwrap();
    let mut shape = |b, label| s.add_node(0, NodeKind::Rectangle, b, label).unwrap();
    let a = shape(Box2::new(20., 100., 80., 40.), "A");
    let b = shape(Box2::new(500., 100., 80., 40.), "B");
    let c = shape(other, "C");
    let line = s
        .connect(
            0,
            0,
            Terminal::Node(a, Port::East),
            Terminal::Node(b, Port::West),
            RouteKind::Curved,
            "",
        )
        .unwrap();
    (s, line, c)
}

fn path(s: &DiagramSession, line: u64) -> Vec<Point> {
    s.resolve_edge_points(0, line).unwrap()
}

/// Is a part of the line inside the box?
fn through(path: &[Point], b: Box2) -> bool {
    path.windows(2).any(|w| {
        (0..=20).any(|i| {
            let t = i as f32 / 20.;
            let x = w[0].0 + (w[1].0 - w[0].0) * t;
            let y = w[0].1 + (w[1].1 - w[0].1) * t;
            x > b.x && x < b.x + b.w && y > b.y && y < b.y + b.h
        })
    })
}

fn close(a: &[Point], b: &[Point]) -> bool {
    let near = |(p, q): (&Point, &Point)| (p.0 - q.0).abs() < 0.1 && (p.1 - q.1).abs() < 0.1;
    a.len() == b.len() && a.iter().zip(b).all(near)
}

fn reopened(s: &DiagramSession) -> DiagramSession {
    DiagramSession::from_drawio(write_drawio(s).unwrap().as_bytes()).unwrap()
}

#[test]
fn a_curve_goes_around_a_shape_between_its_ends() {
    let (s, line, _) = drawing(BETWEEN);
    let way = path(&s, line);
    assert_eq!((way[0], way[way.len() - 1]), ((100., 120.), (500., 120.)));
    assert!(!through(&way, BETWEEN), "{way:?}");
    // It does not go back through the shapes that it connects either.
    for own in [
        Box2::new(20., 100., 79., 40.),
        Box2::new(501., 100., 79., 40.),
    ] {
        assert!(!through(&way, own), "{way:?}");
    }
    // Nobody bent it.
    assert!(s.pages()[0].edges[0].waypoints.is_empty());
    // The page that is drawn says the same.
    let shown = s.pages()[0].lower().unwrap();
    let drawn = shown.items.iter().find_map(|item| match item {
        Item::Connector { points, .. } => Some(points.clone()),
        _ => None,
    });
    let drawn = drawn.expect("no connector");
    assert!(drawn.len() > 4, "{drawn:?}");
}

#[test]
fn a_free_curve_keeps_its_shape() {
    let (s, line, _) = drawing(FAR);
    let way = path(&s, line);
    assert!(way.iter().all(|p| (p.1 - 120.).abs() < 0.01), "{way:?}");
    assert!(!write_drawio(&s).unwrap().contains("rosoomDetour"));
}

#[test]
fn a_detour_is_found_again_after_a_save() {
    let (s, line, _) = drawing(BETWEEN);
    let xml = write_drawio(&s).unwrap();
    // draw.io gets the way as points of a curve.
    assert!(xml.contains("rosoomDetour="), "{xml}");
    assert!(xml.contains(r#"<Array as="points">"#), "{xml}");
    let mut again = reopened(&s);
    let edge = &again.pages()[0].edges[0];
    assert!(edge.waypoints.is_empty(), "{:?}", edge.waypoints);
    assert!(close(&path(&again, edge.id), &path(&s, line)));
    assert_eq!(write_drawio(&again).unwrap(), xml);
    // It is not held to that way: without the shape it is straight again.
    let other = again.pages()[0].nodes.iter().find(|n| n.label == "C");
    let other = other.unwrap().id;
    again.delete_node(0, other).unwrap();
    let way = path(&again, again.pages()[0].edges[0].id);
    assert!(way.iter().all(|p| (p.1 - 120.).abs() < 0.01), "{way:?}");
}

#[test]
fn a_bend_made_by_hand_stays_and_the_rest_goes_around() {
    let wall = Box2::new(300., 150., 80., 60.);
    let (mut s, line, _) = drawing(wall);
    let pin = (200., 240.);
    assert!(s.bend(0, line, Grip::Leg(0), pin, 0., false).unwrap());
    let pins = s.pages()[0].edges[0].waypoints.clone();
    assert_eq!(pins, [pin]);
    let way = path(&s, line);
    assert!(!through(&way, wall), "{way:?}");
    assert!(way.iter().any(|p| p.1 > 200.), "it left the bend: {way:?}");
    let again = reopened(&s);
    let edge = &again.pages()[0].edges[0];
    assert_eq!(edge.waypoints, pins);
    assert!(close(&path(&again, edge.id), &way));
}

#[test]
fn a_bend_in_a_shape_is_where_somebody_wants_it() {
    let (mut s, line, _) = drawing(BETWEEN);
    let inside = (300., 100.);
    s.bend(0, line, Grip::Leg(0), inside, 0., false).unwrap();
    assert!(through(&path(&s, line), BETWEEN));
}

#[test]
fn a_curve_from_drawio_looks_as_it_does_there() {
    let shape = |id: &str, x: i32, y: i32, w: i32, h: i32| {
        format!(
            r#"<mxCell id="{id}" style="html=1;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        )
    };
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}{}<mxCell id="l" style="curved=1;html=1;exitX=1;exitY=0.5;entryX=0;entryY=0.5;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#,
        shape("a", 20, 100, 80, 40),
        shape("b", 500, 100, 80, 40),
        shape("c", 250, 80, 100, 80),
    );
    let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert!(through(&path(&s, s.pages()[0].edges[0].id), BETWEEN));
}

#[test]
fn a_curve_follows_a_shape_that_comes_into_its_way() {
    let (now, line, c) = drawing(FAR);
    let (next, ..) = drawing(BETWEEN);
    let page = &now.pages()[0];
    assert!(page.has_followers(&[c]));
    assert_eq!(page.changed_routes(&next.pages()[0]).len(), 1);
    // A shape that stays out of its way changes nothing.
    let (aside, ..) = drawing(Box2::new(250., 420., 100., 80.));
    assert!(page.changed_routes(&aside.pages()[0]).is_empty());
    assert_eq!(path(&next, line)[0], (100., 120.));
}

fn shrunk(b: Box2, by: f32) -> Box2 {
    Box2::new(b.x + by, b.y + by, b.w - 2. * by, b.h - 2. * by)
}

/// The curve touches neither the two shapes nor any of these.
fn assert_past(way: &[Point], walls: &[Box2]) {
    let ends = [
        Box2::new(20., 100., 80., 40.),
        Box2::new(500., 100., 80., 40.),
    ];
    assert_eq!((way[0], way[way.len() - 1]), ((100., 120.), (500., 120.)));
    for wall in walls.iter().chain(&ends) {
        assert!(!through(way, shrunk(*wall, 1.)), "{wall:?}: {way:?}");
    }
}

/// A curve turns before it comes to a shape that is right at its port.
#[test]
fn a_curve_goes_around_a_shape_near_its_port() {
    for gap in [1., 10., 21., 31.] {
        for x in [100. + gap, 500. - gap - 80.] {
            let wall = Box2::new(x, 80., 80., 80.);
            let (s, line, _) = drawing(wall);
            assert_past(&path(&s, line), &[wall]);
        }
    }
}

/// Shapes that touch an end, or lie over it, do not stop the search.
#[test]
fn a_shape_beside_an_end_does_not_stop_the_search() {
    for beside in [
        // Along the way out of the port, 1 and 2 below it.
        Box2::new(101., 121., 60., 40.),
        Box2::new(101., 122., 60., 40.),
        // Beside the way into the other shape.
        Box2::new(439., 79., 60., 40.),
    ] {
        let (mut s, line, _) = drawing(BETWEEN);
        s.add_node(0, NodeKind::Rectangle, beside, "D").unwrap();
        assert_past(&path(&s, line), &[BETWEEN, beside]);
    }
    // One that holds the end cannot be passed. The other still can.
    let (mut s, line, _) = drawing(BETWEEN);
    let over = Box2::new(90., 105., 20., 30.);
    s.add_node(0, NodeKind::Rectangle, over, "D").unwrap();
    assert_past(&path(&s, line), &[BETWEEN]);
}

#[test]
fn a_curve_follows_a_shape_that_turns_or_goes() {
    // It lies below the line, and stands in it once it is turned.
    let below = Box2::new(200., 130., 200., 20.);
    let (now, line, c) = drawing(below);
    let (mut next, ..) = drawing(below);
    next.rotate_node(0, c, 90.).unwrap();
    let ways =
        |a: &DiagramSession, b: &DiagramSession| a.pages()[0].changed_routes(&b.pages()[0]).len();
    assert_eq!((ways(&now, &next), ways(&next, &now)), (1, 1));
    assert_past(&path(&next, line), &[Box2::new(290., 40., 20., 200.)]);

    let (now, line, c) = drawing(BETWEEN);
    let (mut next, ..) = drawing(BETWEEN);
    next.delete_node(0, c).unwrap();
    assert_eq!((ways(&now, &next), ways(&next, &now)), (1, 1));
    let way = path(&next, line);
    assert!(way.iter().all(|p| (p.1 - 120.).abs() < 0.01), "{way:?}");
}

/// The ends of a curve can be at shapes that are turned. What is in the upright
/// box around such a shape is not all in the shape.
#[test]
fn a_curve_goes_around_from_a_turned_shape() {
    let source = Box2::new(20., 100., 80., 40.);
    let target = Box2::new(500., 100., 80., 40.);
    // The way as the shape sees it when it is upright.
    let seen_by = |way: &[Point], b: Box2, turn: f32| -> Vec<Point> {
        let (x, y) = (b.x + b.w / 2., b.y + b.h / 2.);
        let (sin, cos) = (-turn).to_radians().sin_cos();
        way.iter()
            .map(|p| (p.0 - x, p.1 - y))
            .map(|(u, v)| (x + u * cos - v * sin, y + u * sin + v * cos))
            .collect()
    };
    for (first, second) in [
        (30., 0.),
        (45., 0.),
        (330., 0.),
        (90., 0.),
        (0., 30.),
        (30., 45.),
    ] {
        let (mut s, line, _) = drawing(BETWEEN);
        for (label, turn) in [("A", first), ("B", second)] {
            let nodes = &s.pages()[0].nodes;
            let id = nodes.iter().find(|n| n.label == label).unwrap().id;
            s.rotate_node(0, id, turn).unwrap();
        }
        let way = path(&s, line);
        assert!(
            !through(&way, shrunk(BETWEEN, 1.)),
            "{first} {second}: {way:?}"
        );
        for (b, turn) in [(source, first), (target, second)] {
            let way = seen_by(&way, b, turn);
            assert!(!through(&way, shrunk(b, 1.)), "{first} {second}: {way:?}");
        }
    }
}
