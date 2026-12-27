// SPDX-License-Identifier: MPL-2.0
//! Bending connectors by hand, automatic routes, and what a file keeps of both.
use rosoom_core::{
    Box2, Jump, JumpKind,
    edit::{DiagramPage, DiagramSession, Grip, NodeKind, Port, RouteKind, Terminal},
    write::write_drawio,
};

type Point = (f32, f32);
const KINDS: [RouteKind; 3] = [
    RouteKind::Straight,
    RouteKind::RightAngled,
    RouteKind::Curved,
];

/// A at 100, 100 and B at 500, 300, both 120 by 80.
fn pair(kind: RouteKind) -> (DiagramSession, [u64; 2], u64) {
    let mut s = DiagramSession::new_blank(1200., 900.).unwrap();
    let [a, b] = [(100., 100.), (500., 300.)].map(|(x, y)| {
        s.add_node(0, NodeKind::Rectangle, Box2::new(x, y, 120., 80.), "")
            .unwrap()
    });
    let e = s.connect(0, 0, floating(a), floating(b), kind, "").unwrap();
    (s, [a, b], e)
}

fn floating(id: u64) -> Terminal {
    Terminal::Node(id, Port::Floating)
}

fn reopen(s: &DiagramSession) -> DiagramSession {
    DiagramSession::from_drawio(write_drawio(s).unwrap().as_bytes()).unwrap()
}

fn route(page: &DiagramPage, id: u64) -> Vec<Point> {
    page.route(id).unwrap().points
}

fn corners(page: &DiagramPage, id: u64) -> Vec<Point> {
    page.outline(page.edges.iter().find(|e| e.id == id).unwrap())
}

fn grip(page: &DiagramPage, id: u64, wanted: Grip) -> Point {
    let grips = page.grips(id);
    grips
        .iter()
        .find(|(g, _)| *g == wanted)
        .unwrap_or_else(|| panic!("{wanted:?} is not one of {grips:?}"))
        .1
}

/// Every point of one line is close to the other line, and the ends agree.
fn same_line(a: &[Point], b: &[Point]) -> bool {
    let far = |p: Point, line: &[Point]| {
        rosoom_core::edit::Route {
            id: 0,
            points: line.to_vec(),
        }
        .distance(p)
    };
    let ends = |v: &[Point]| [v[0], v[v.len() - 1]];
    a.iter().all(|p| far(*p, b) < 1.)
        && b.iter().all(|p| far(*p, a) < 1.)
        && ends(a)
            .iter()
            .zip(ends(b))
            .all(|(p, q)| (p.0 - q.0).hypot(p.1 - q.1) < 1.)
}

fn square(path: &[Point]) -> bool {
    path.windows(2)
        .all(|w| (w[0].0 - w[1].0).abs() < 0.02 || (w[0].1 - w[1].1).abs() < 0.02)
}

#[test]
fn a_leg_becomes_a_bend_and_a_bend_goes_away() {
    for kind in [RouteKind::Straight, RouteKind::Curved] {
        let (mut s, [a, _], e) = pair(kind);
        assert!(s.bend(0, e, Grip::Leg(0), (400., 150.), 4., false).unwrap());
        assert_eq!(s.pages()[0].edges[0].waypoints, [(400., 150.)]);
        assert_eq!(grip(&s.pages()[0], e, Grip::Bend(0)), (400., 150.));
        // It stays when a shape moves, and in the file.
        s.move_node(0, a, 0., 60.).unwrap();
        assert_eq!(s.pages()[0].edges[0].waypoints, [(400., 150.)]);
        let again = reopen(&s);
        assert_eq!(again.pages()[0].edges[0].waypoints, [(400., 150.)]);
        assert!(s.undo());
        // A second one, on the leg after the first.
        assert!(s.bend(0, e, Grip::Leg(1), (450., 500.), 4., false).unwrap());
        assert_eq!(s.pages()[0].edges[0].waypoints.len(), 2);
        assert!(s.remove_bend(0, e, Grip::Bend(0)).unwrap());
        assert_eq!(s.pages()[0].edges[0].waypoints, [(450., 500.)]);
        assert!(s.reset_route(0, e).unwrap());
        assert!(s.pages()[0].edges[0].waypoints.is_empty());
        assert!(!s.reset_route(0, e).unwrap(), "nothing left to reset");
        // Each was one step.
        for bends in [1, 2, 1, 0] {
            assert!(s.undo());
            assert_eq!(s.pages()[0].edges[0].waypoints.len(), bends);
        }
    }
}

#[test]
fn bends_settle_in_line_and_level() {
    let mut s = DiagramSession::new_blank(1000., 800.).unwrap();
    let (from, to) = (Terminal::Point(100., 100.), Terminal::Point(500., 100.));
    let e = s.connect(0, 0, from, to, RouteKind::Straight, "").unwrap();
    // On the line there is no bend, and nothing to undo.
    let before = s.revision();
    assert!(!s.bend(0, e, Grip::Leg(0), (300., 103.), 6., false).unwrap());
    assert_eq!(s.revision(), before);
    s.bend(0, e, Grip::Leg(0), (300., 200.), 6., false).unwrap();
    // Close to the upright through its neighbour, it settles on that.
    s.bend(0, e, Grip::Bend(0), (104., 260.), 6., false)
        .unwrap();
    assert_eq!(s.pages()[0].edges[0].waypoints, [(100., 260.)]);
    // Shift keeps the leg before it level or upright, from any distance.
    s.bend(0, e, Grip::Bend(0), (400., 160.), 6., true).unwrap();
    assert_eq!(s.pages()[0].edges[0].waypoints, [(400., 100.)]);
    s.bend(0, e, Grip::Bend(0), (300., 200.), 0., false)
        .unwrap();
    // Back on the line, the bend is gone.
    s.bend(0, e, Grip::Bend(0), (310., 104.), 6., false)
        .unwrap();
    assert!(s.pages()[0].edges[0].waypoints.is_empty());
}

#[test]
fn a_leg_of_a_right_angled_line_slides() {
    let (mut s, [a, _], e) = pair(RouteKind::RightAngled);
    let page = &s.pages()[0];
    assert!(page.edges[0].finds_its_way() && square(&corners(page, e)));
    let upright = page
        .grips(e)
        .into_iter()
        .find(|(g, _)| matches!(g, Grip::Segment(_, true)));
    let (part, at) = upright.expect("an upright part");
    // Not moved, nothing changes: the route stays automatic.
    let before = s.revision();
    assert!(!s.bend(0, e, part, at, 6., false).unwrap());
    assert_eq!(s.revision(), before);
    assert!(s.bend(0, e, part, (at.0 + 60., 777.), 6., false).unwrap());
    let page = &s.pages()[0];
    let path = corners(page, e);
    assert!(square(&path) && !page.edges[0].finds_its_way(), "{path:?}");
    assert!(path.iter().any(|p| (p.0 - at.0 - 60.).abs() < 0.02));
    // The shape moves, the leg stays where it was put.
    s.move_node(0, a, -40., 20.).unwrap();
    let path = corners(&s.pages()[0], e);
    assert!(square(&path), "{path:?}");
    assert!(path.iter().any(|p| (p.0 - at.0 - 60.).abs() < 0.02));
    s.reset_route(0, e).unwrap();
    assert!(s.pages()[0].edges[0].finds_its_way());
}

#[test]
fn automatic_routes_go_around_and_stay_calm() {
    let mut s = DiagramSession::new_blank(1200., 900.).unwrap();
    let [a, b] = [100., 700.].map(|x| {
        s.add_node(0, NodeKind::Rectangle, Box2::new(x, 300., 120., 80.), "")
            .unwrap()
    });
    let e = s
        .connect(0, 0, floating(a), floating(b), RouteKind::RightAngled, "")
        .unwrap();
    assert_eq!(
        corners(&s.pages()[0], e).len(),
        2,
        "straight when it can be"
    );
    let wall = Box2::new(400., 240., 100., 200.);
    let c = s.add_node(0, NodeKind::Rectangle, wall, "").unwrap();
    let crosses = |s: &DiagramSession, b: Box2| {
        route(&s.pages()[0], e).windows(2).any(|w| {
            (0..=20).any(|i| {
                let t = i as f32 / 20.;
                let (x, y) = (
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                );
                x > b.x && x < b.x + b.w && y > b.y && y < b.y + b.h
            })
        })
    };
    // Nudging the new shape makes the connector look where it is.
    s.move_node(0, c, 1., 0.).unwrap();
    assert!(!crosses(&s, wall), "{:?}", corners(&s.pages()[0], e));
    let around = corners(&s.pages()[0], e);
    assert!(square(&around) && around.len() <= 6, "{around:?}");
    // Small moves do not make it jump to another way around.
    for _ in 0..8 {
        s.move_node(0, a, 0., 3.).unwrap();
        let now = corners(&s.pages()[0], e);
        assert_eq!(now.len(), around.len(), "{now:?} was {around:?}");
        assert!(square(&now) && !crosses(&s, wall));
    }
    // It opens as it was saved.
    let again = reopen(&s);
    let page = &again.pages()[0];
    assert!(same_line(
        &route(page, page.edges[0].id),
        &route(&s.pages()[0], e)
    ));
}

/// A wide shape, and one beside each of its sides that it only partly faces.
fn partly_facing() -> [(Box2, Box2, bool); 4] {
    let (wide, tall) = (
        Box2::new(300., 300., 300., 30.),
        Box2::new(300., 300., 30., 300.),
    );
    [
        (wide, Box2::new(660., 277., 100., 60.), true),
        (wide, Box2::new(140., 277., 100., 60.), true),
        (tall, Box2::new(277., 660., 60., 100.), false),
        (tall, Box2::new(277., 140., 60., 100.), false),
    ]
}

/// The line, also after it is saved and in the viewer.
fn everywhere(s: &DiagramSession) -> [Vec<Point>; 3] {
    let again = reopen(s);
    let viewed = rosoom_core::parse(write_drawio(s).unwrap().as_bytes()).unwrap();
    let line = viewed.pages[0].items.iter().find_map(|i| match i {
        rosoom_core::Item::Connector { points, .. } => Some(points.clone()),
        _ => None,
    });
    let of = |s: &DiagramSession| route(&s.pages()[0], s.pages()[0].edges[0].id);
    [of(s), of(&again), line.expect("a connector")]
}

#[test]
fn a_straight_line_has_no_step_where_shapes_partly_face() {
    let mut wrong = Vec::new();
    for (a, b, level) in partly_facing() {
        let across = |p: &Point| if level { p.1 } else { p.0 };
        for turned in [false, true] {
            for fixed in [false, true] {
                let mut s = DiagramSession::new_blank(1200., 900.).unwrap();
                let mut ids = [a, b].map(|b| s.add_node(0, NodeKind::Rectangle, b, "").unwrap());
                let mut ends = ids.map(floating);
                if fixed {
                    // At the middle of the small shape, on the side that faces.
                    let port = match (level, b.x > a.x, b.y > a.y) {
                        (true, true, _) => Port::West,
                        (true, false, _) => Port::East,
                        (false, _, true) => Port::North,
                        (false, _, false) => Port::South,
                    };
                    ends[1] = Terminal::Node(ids[1], port);
                }
                if turned {
                    ids.reverse();
                    ends.reverse();
                }
                let [from, to] = ends;
                let e = s
                    .connect(0, 0, from, to, RouteKind::RightAngled, "")
                    .unwrap();
                let mut check = |s: &DiagramSession, when: &str, at: Option<f32>| {
                    for path in everywhere(s) {
                        let straight = path
                            .iter()
                            .all(|p| (across(p) - at.unwrap_or(across(&path[0]))).abs() < 0.02);
                        if !straight {
                            wrong.push(format!("{when}, turned {turned}, fixed {fixed}: {path:?}"));
                        }
                    }
                };
                check(&s, "drawn", None);
                assert!(s.pages()[0].edges[0].finds_its_way());
                if fixed {
                    continue;
                }
                // Put somewhere else by hand, it is still straight.
                let (part, at) = s.pages()[0].grips(e)[0];
                let to = if level { (at.0, 322.) } else { (322., at.1) };
                assert!(s.bend(0, e, part, to, 0.5, false).unwrap());
                check(&s, "dragged", Some(322.));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Where the ends are round, a line close to a corner would stop beside the
/// shape. This one is 36 high, with half circles at its ends.
#[test]
fn a_line_stays_off_the_round_corners_of_a_low_shape() {
    let mut straight = 0;
    for y in (230..=350).step_by(5) {
        let mut s = DiagramSession::new_blank(1200., 900.).unwrap();
        let pill = Box2::new(300., 300., 300., 36.);
        let pill = s.add_node(0, NodeKind::RoundedRect, pill, "").unwrap();
        s.set_radius(0, pill, 18.).unwrap();
        let other = Box2::new(660., y as f32, 100., 60.);
        let other = s.add_node(0, NodeKind::Rectangle, other, "").unwrap();
        let (from, to) = (floating(pill), floating(other));
        s.connect(0, 0, from, to, RouteKind::RightAngled, "")
            .unwrap();
        for path in everywhere(&s) {
            let level = path.iter().all(|p| (p.1 - path[0].1).abs() < 0.02);
            straight += usize::from(level);
            // It leaves the right side, or the middle of the top or the bottom.
            let (x, y) = path[0];
            assert!(x < 590. || (308.9..=327.1).contains(&y), "{path:?}");
        }
    }
    assert!(straight >= 3, "some lines are straight");
}

#[test]
fn a_part_that_gets_level_with_its_neighbours_keeps_the_other_corners() {
    let bends = [
        (160., 60.),
        (300., 60.),
        (300., 20.),
        (450., 20.),
        (450., 60.),
        (560., 60.),
    ];
    let xml = drawn_elsewhere("edgeStyle=orthogonalEdgeStyle;html=0;", &bends);
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let e = s.pages()[0].edges[0].id;
    let grips = s.pages()[0].grips(e);
    let (part, at) = *grips.iter().find(|(_, at)| at.1 == 20.).unwrap();
    assert!(s.bend(0, e, part, (at.0, 59.), 4., false).unwrap());
    let expected = [(160., 100.), (160., 60.), (560., 60.), (560., 300.)];
    assert_eq!(corners(&s.pages()[0], e), expected);
    assert_eq!(corners(&reopen(&s).pages()[0], e), expected);
}

#[test]
fn a_part_that_gets_level_with_its_neighbours_leaves_the_last_leg() {
    let points: String = [(200, 30), (200, 100), (300, 100), (300, 210)]
        .map(|(x, y)| format!(r#"<mxPoint x="{x}" y="{y}"/>"#))
        .concat();
    let cell = |id: &str, [x, y, w, h]: [i32; 4]| {
        format!(
            r#"<mxCell id="{id}" style="html=0;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        )
    };
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}<mxCell id="e" style="edgeStyle=orthogonalEdgeStyle;html=0;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"><Array as="points">{points}</Array></mxGeometry></mxCell></root></mxGraphModel>"#,
        cell("a", [0, 0, 100, 60]),
        cell("b", [400, 180, 100, 100])
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let e = s.pages()[0].edges[0].id;
    let grips = s.pages()[0].grips(e);
    let (part, at) = *grips.iter().find(|(_, at)| at.1 == 100.).unwrap();
    assert!(s.bend(0, e, part, (at.0, 31.), 4., false).unwrap());
    let expected = [(100., 30.), (300., 30.), (300., 210.), (400., 210.)];
    assert_eq!(corners(&s.pages()[0], e), expected);
    assert_eq!(corners(&reopen(&s).pages()[0], e), expected);
}

#[test]
fn a_line_back_to_its_own_shape_goes_around_it() {
    let mut s = DiagramSession::new_blank(1000., 800.).unwrap();
    let b = Box2::new(300., 300., 160., 100.);
    let a = s.add_node(0, NodeKind::Rectangle, b, "").unwrap();
    let e = s
        .connect(
            0,
            0,
            Terminal::Node(a, Port::East),
            Terminal::Node(a, Port::South),
            RouteKind::RightAngled,
            "",
        )
        .unwrap();
    let path = corners(&s.pages()[0], e);
    assert!(square(&path) && path.len() >= 4, "{path:?}");
    for w in path.windows(2) {
        let (x, y) = ((w[0].0 + w[1].0) / 2., (w[0].1 + w[1].1) / 2.);
        let inside = x > b.x && x < b.x + b.w && y > b.y && y < b.y + b.h;
        assert!(!inside, "{path:?} runs through its shape");
    }
}

#[test]
fn a_curve_between_two_bottoms_bows_out() {
    let mut s = DiagramSession::new_blank(1000., 800.).unwrap();
    let [a, b] = [100., 500.].map(|x| {
        s.add_node(0, NodeKind::Rectangle, Box2::new(x, 100., 120., 80.), "")
            .unwrap()
    });
    let e = s
        .connect(
            0,
            0,
            Terminal::Node(a, Port::South),
            Terminal::Node(b, Port::South),
            RouteKind::Curved,
            "",
        )
        .unwrap();
    let drawn = route(&s.pages()[0], e);
    let low = drawn.iter().fold(0f32, |v, p| v.max(p.1));
    assert!(low > 200. && low < 300., "{low}");
    // The file has two points for draw.io. Rosoom knows them again.
    let xml = write_drawio(&s).unwrap();
    assert!(xml.contains("rosoomAutoCurve=1"));
    let again = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let page = &again.pages()[0];
    assert!(page.edges[0].waypoints.is_empty());
    assert!(same_line(&route(page, page.edges[0].id), &drawn));
    // So does the viewer.
    let viewed = rosoom_core::parse(xml.as_bytes()).unwrap();
    let line = viewed.pages[0].items.iter().find_map(|i| match i {
        rosoom_core::Item::Connector { points, .. } => Some(points.clone()),
        _ => None,
    });
    let line = line.expect("a connector");
    assert!(
        line.iter().map(|p| p.1).fold(0., f32::max) > 200.,
        "{line:?}"
    );
}

#[test]
fn the_kind_and_the_looks_of_a_route_are_kept() {
    let (mut s, _, e) = pair(RouteKind::Straight);
    s.bend(0, e, Grip::Leg(0), (400., 150.), 4., false).unwrap();
    for kind in [RouteKind::Curved, RouteKind::RightAngled] {
        assert!(s.set_route_kind(0, e, kind).unwrap());
        assert!(!s.set_route_kind(0, e, kind).unwrap());
        assert_eq!(s.pages()[0].edges[0].route_kind(), kind);
        assert_eq!(reopen(&s).pages()[0].edges[0].route_kind(), kind);
        assert!(!s.pages()[0].edges[0].waypoints.is_empty(), "{kind:?}");
    }
    let arc = Jump {
        kind: JumpKind::Arc,
        size: Jump::SIZE,
    };
    assert!(s.set_jump(0, e, Some(arc)).unwrap());
    assert!(s.set_rounded(0, e, false).unwrap());
    let xml = write_drawio(&s).unwrap();
    assert!(xml.contains("jumpStyle=arc") && xml.contains("rounded=0"));
    let opened = reopen(&s);
    let edge = &opened.pages()[0].edges[0];
    assert_eq!((edge.stroke.jump, edge.rounded), (Some(arc), Some(false)));
}

#[test]
fn a_simple_elbow_has_one_part_to_move() {
    let xml = r#"<mxfile><diagram id="p" name="P"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" vertex="1" parent="1" style="html=0;"><mxGeometry x="100" y="100" width="100" height="60" as="geometry"/></mxCell><mxCell id="b" vertex="1" parent="1" style="html=0;"><mxGeometry x="500" y="300" width="100" height="60" as="geometry"/></mxCell><mxCell id="e" style="edgeStyle=elbowEdgeStyle;elbow=horizontal;html=0;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let e = s.pages()[0].edges[0].id;
    let grips = s.pages()[0].grips(e);
    assert_eq!(grips.len(), 1, "{grips:?}");
    let (part, at) = grips[0];
    assert!((at.0 - 350.).abs() < 1., "{at:?}");
    assert!(s.bend(0, e, part, (420., at.1), 0., false).unwrap());
    let path = corners(&s.pages()[0], e);
    assert!(square(&path) && path.iter().any(|p| p.0 == 420.));
    let again = write_drawio(&s).unwrap();
    assert!(again.contains("elbowEdgeStyle") && again.contains(r#"x="420""#));
}

#[test]
fn the_line_shown_while_a_shape_moves_is_the_one_drawn() {
    for kind in KINDS {
        let (mut s, [a, _], e) = pair(kind);
        let shown = s.trial(0, |s| s.move_node(0, a, 70., 210.));
        assert_eq!(shown.len(), 1);
        s.move_node(0, a, 70., 210.).unwrap();
        assert_eq!(shown[0].points, route(&s.pages()[0], e), "{kind:?}");
    }
}

/// Any part of any connector dragged anywhere leaves a line that is still
/// right-angled if it was, and that a file brings back.
#[test]
fn dragged_lines_survive_a_file() {
    let mut seed = 7u32;
    let mut random = |range: f32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 * range
    };
    for round in 0..120 {
        let mut s = DiagramSession::new_blank(1200., 900.).unwrap();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let at = Box2::new(
                random(1000.).round(),
                random(700.).round(),
                60. + random(100.).round(),
                40. + random(80.).round(),
            );
            shapes.push(s.add_node(0, NodeKind::Rectangle, at, "").unwrap());
        }
        let kind = KINDS[round % 3];
        let ports = [Port::Floating, Port::East, Port::South, Port::West];
        let mut end = |i: usize| Terminal::Node(shapes[i], ports[random(4.) as usize % 4]);
        let (from, to) = (end(0), end(1));
        let e = s.connect(0, 0, from, to, kind, "").unwrap();
        for step in 0..4 {
            let grips = s.pages()[0].grips(e);
            if grips.is_empty() {
                break;
            }
            let (part, at) = grips[random(grips.len() as f32) as usize % grips.len()];
            let to = (
                (at.0 + random(300.) - 150.).round(),
                (at.1 + random(300.) - 150.).round(),
            );
            s.bend(0, e, part, to, 6., false).unwrap();
            let page = &s.pages()[0];
            let path = corners(page, e);
            assert!(path.len() >= 2 && path.iter().all(|p| p.0.is_finite() && p.1.is_finite()));
            if kind == RouteKind::RightAngled {
                assert!(square(&path), "{round}.{step} {part:?} to {to:?}: {path:?}");
            }
            let again = reopen(&s);
            let page = &again.pages()[0];
            let (was, now) = (route(&s.pages()[0], e), route(page, page.edges[0].id));
            assert!(
                same_line(&was, &now),
                "{round}.{step} {kind:?} {part:?} to {to:?}\n{was:?}\n{now:?}"
            );
        }
    }
}

/// The viewer draws a curve through the bends made by hand, as the editor does.
#[test]
fn a_bent_curve_opens_bent() {
    for bends in 1..=3 {
        let (mut s, _, e) = pair(RouteKind::Curved);
        for i in 0..bends {
            let to = (300. + 60. * i as f32, 500. + 40. * i as f32);
            s.bend(0, e, Grip::Leg(i), to, 0., false).unwrap();
        }
        let viewed = rosoom_core::parse(write_drawio(&s).unwrap().as_bytes()).unwrap();
        let low = viewed.pages[0].items.iter().find_map(|i| match i {
            rosoom_core::Item::Connector { points, .. } => {
                Some(points.iter().map(|p| p.1).fold(0., f32::max))
            }
            _ => None,
        });
        let drawn = route(&s.pages()[0], e);
        let expected = drawn.iter().map(|p| p.1).fold(0., f32::max);
        assert!(
            (low.unwrap() - expected).abs() < 2.,
            "{bends}: {low:?} not {expected}"
        );
    }
}

/// A connector as draw.io writes it, between the two shapes of `pair`.
fn drawn_elsewhere(style: &str, bends: &[Point]) -> String {
    let points: String = bends
        .iter()
        .map(|(x, y)| format!(r#"<mxPoint x="{x}" y="{y}"/>"#))
        .collect();
    let shape = |id: &str, x: f32, y: f32| {
        format!(
            r#"<mxCell id="{id}" style="html=0;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="120" height="80" as="geometry"/></mxCell>"#
        )
    };
    format!(
        r#"<mxfile><diagram id="p" name="P"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}<mxCell id="e" style="{style}" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"><Array as="points">{points}</Array></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"#,
        shape("a", 100., 100.),
        shape("b", 500., 300.)
    )
}

const DETOUR: [Point; 4] = [(160., 40.), (400., 40.), (400., 500.), (560., 500.)];

#[test]
fn bends_drawn_in_another_program_are_kept() {
    // Rosoom made the route, and draw.io bent it later: it leaves the key.
    let (s, ..) = pair(RouteKind::RightAngled);
    let xml = write_drawio(&s).unwrap();
    let key = xml.split("rosoomRoute=").nth(1).unwrap();
    let key = key.split(';').next().unwrap();
    assert!(reopen(&s).pages()[0].edges[0].finds_its_way());
    let style = format!("edgeStyle=orthogonalEdgeStyle;html=0;rosoomRoute={key};");
    let xml = drawn_elsewhere(&style, &DETOUR);
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert!(!s.pages()[0].edges[0].finds_its_way());
    for i in 0..2 {
        let id = s.pages()[0].nodes[i].id;
        s.move_node(0, id, 10., 0.).unwrap();
        assert_eq!(s.pages()[0].edges[0].waypoints, DETOUR);
    }
    let again = reopen(&s);
    assert_eq!(again.pages()[0].edges[0].waypoints, DETOUR);
    // Reset, Rosoom finds the way again, also after the file is opened.
    let e = s.pages()[0].edges[0].id;
    assert!(s.reset_route(0, e).unwrap());
    assert!(reopen(&s).pages()[0].edges[0].finds_its_way());
}

#[test]
fn a_line_without_an_edge_style_runs_straight_from_bend_to_bend() {
    let bends = [(300., 60.), (420., 420.)];
    let style = "edgeStyle=orthogonalEdgeStyle;noEdgeStyle=1;orthogonal=1;html=0;";
    let xml = drawn_elsewhere(style, &bends);
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let e = s.pages()[0].edges[0].id;
    assert_eq!(s.pages()[0].edges[0].route_kind(), RouteKind::Straight);
    assert_eq!(corners(&s.pages()[0], e)[1..3], bends);
    // Moved, it is still what it was, in both programs.
    let a = s.pages()[0].nodes[0].id;
    s.move_node(0, a, 10., 0.).unwrap();
    assert!(write_drawio(&s).unwrap().contains("noEdgeStyle=1"));
    assert_eq!(corners(&reopen(&s).pages()[0], e)[1..3], bends);
    // Made right-angled, the key has to go, or draw.io would not follow.
    s.set_route_kind(0, e, RouteKind::RightAngled).unwrap();
    let saved = write_drawio(&s).unwrap();
    assert!(!saved.contains("noEdgeStyle") && saved.contains("edgeStyle=orthogonalEdgeStyle"));
    assert!(square(&corners(&reopen(&s).pages()[0], e)));
}

#[test]
fn a_route_goes_along_with_both_of_its_shapes() {
    let (mut s, [a, b], e) = pair(RouteKind::RightAngled);
    let before = corners(&s.pages()[0], e);
    s.move_selection(0, &[a, b], 30., 40.).unwrap();
    let moved: Vec<Point> = before.iter().map(|p| (p.0 + 30., p.1 + 40.)).collect();
    assert!(same_line(&corners(&s.pages()[0], e), &moved));
    assert!(s.pages()[0].edges[0].finds_its_way());
    // A shape that stayed is in the way of it now.
    s.add_node(0, NodeKind::Rectangle, Box2::new(360., 420., 80., 80.), "")
        .unwrap();
    s.move_selection(0, &[a, b], 0., 200.).unwrap();
    let path = corners(&s.pages()[0], e);
    assert!(square(&path), "{path:?}");
    for w in path.windows(2) {
        let (x0, x1) = (w[0].0.min(w[1].0), w[0].0.max(w[1].0));
        let (y0, y1) = (w[0].1.min(w[1].1), w[0].1.max(w[1].1));
        assert!(
            x1 <= 360. || x0 >= 440. || y1 <= 420. || y0 >= 500.,
            "{path:?}"
        );
    }
}

#[test]
fn connector_profiles_and_crossings_survive_drawio() {
    use rosoom_core::{LineShape, edit::Restyle};
    let (mut s, _, id) = pair(RouteKind::Straight);
    for (shape, name) in [
        (LineShape::Link, "link"),
        (LineShape::FlexArrow, "flexArrow"),
    ] {
        for (kind, key) in [
            (JumpKind::Arc, "arc"),
            (JumpKind::Gap, "gap"),
            (JumpKind::Sharp, "sharp"),
            (JumpKind::Line, "line"),
        ] {
            s.restyle(
                0,
                &[id],
                &[
                    Restyle::LineShape(shape),
                    Restyle::LineWidth(16.),
                    Restyle::JumpKind(Some(kind)),
                    Restyle::JumpSize(11.),
                    Restyle::Spacing {
                        start: true,
                        distance: 7.5,
                    },
                    Restyle::Spacing {
                        start: false,
                        distance: 13.,
                    },
                    Restyle::Width(3.),
                    Restyle::FixedDash(false),
                    Restyle::Pattern(vec![1., 2., 4., 2.]),
                ],
            )
            .unwrap();
            let xml = write_drawio(&s).unwrap();
            assert!(xml.contains(&format!("shape={name};width=16;")));
            assert!(xml.contains(&format!("jumpStyle={key};jumpSize=11;")));
            for token in [
                "sourcePerimeterSpacing=7.5;",
                "targetPerimeterSpacing=13;",
                "fixDash=0;dashPattern=1 2 4 2;",
            ] {
                assert!(xml.contains(token), "{token} in {xml}");
            }
            let reopened = reopen(&s);
            let line = &reopened.pages()[0].edges[0].stroke;
            assert_eq!(line.jump, Some(Jump { kind, size: 11. }));
            assert_eq!((line.line_shape, line.line_width), (shape, Some(16.)));
            assert_eq!((line.start_space, line.end_space), (7.5, 13.));
            assert_eq!(line.dash, [3., 6., 12., 6.]);
            assert!(!line.fixed_dash);
        }
    }
    s.restyle(
        0,
        &[id],
        &[
            Restyle::LineShape(LineShape::Connector),
            Restyle::JumpKind(None),
            Restyle::Width(2.),
        ],
    )
    .unwrap();
    assert_eq!(reopen(&s).pages()[0].edges[0].stroke.dash, [2., 4., 8., 4.]);
    s.restyle(0, &[id], &[Restyle::FixedDash(true), Restyle::Width(4.)])
        .unwrap();
    let file = write_drawio(&s).unwrap();
    assert!(file.contains("fixDash=1;dashPattern=2 4 8 4;"));
    assert!(!file.contains("shape=flexArrow") && !file.contains("jumpStyle="));
    for change in [
        Restyle::JumpSize(f32::NAN),
        Restyle::LineWidth(0.),
        Restyle::Spacing {
            start: false,
            distance: -1.,
        },
        Restyle::Pattern(vec![0.]),
    ] {
        assert!(s.restyle(0, &[id], &[Restyle::Width(1.), change]).is_err());
        assert_eq!(write_drawio(&s).unwrap(), file);
    }
}

#[test]
fn drawio_marker_names_fills_and_sizes_are_independent() {
    use rosoom_core::edit::Restyle;
    for marker in [
        "classic",
        "classicThin",
        "block",
        "blockThin",
        "open",
        "openThin",
        "oval",
        "diamond",
        "diamondThin",
        "cross",
        "async",
        "openAsync",
        "ERone",
        "ERmandOne",
        "ERmany",
        "ERoneToMany",
        "ERzeroToOne",
        "ERzeroToMany",
        "dash",
        "box",
        "circle",
        "circlePlus",
        "baseDash",
        "doubleBlock",
        "halfCircle",
    ] {
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" parent="1" edge="1" style="startArrow={marker};endArrow={marker};startSpacing=4;endSpacing=9;endFill=0;"><mxGeometry relative="1" as="geometry"><mxPoint x="10" y="20" as="sourcePoint"/><mxPoint x="200" y="20" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#
        );
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let id = s.pages()[0].edges[0].id;
        s.restyle(
            0,
            &[id],
            &[
                Restyle::HeadFill {
                    start: true,
                    filled: false,
                },
                Restyle::HeadFill {
                    start: false,
                    filled: true,
                },
                Restyle::HeadSize {
                    start: true,
                    size: Some(8.),
                },
                Restyle::HeadSize {
                    start: false,
                    size: Some(14.),
                },
            ],
        )
        .unwrap();
        let file = write_drawio(&s).unwrap();
        assert!(file.contains(&format!("startArrow={marker};endArrow={marker};")));
        let again = reopen(&s);
        let line = &again.pages()[0].edges[0].stroke;
        assert!(!line.start_fill && line.end_fill);
        assert_eq!((line.start_size, line.end_size), (Some(8.), Some(14.)));
        assert_eq!((line.start_space, line.end_space), (4., 9.));
    }
}
