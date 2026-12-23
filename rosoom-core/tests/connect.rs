// SPDX-License-Identifier: MPL-2.0
//! Where connectors meet their shapes, and attaching and detaching them.
use rosoom_core::{
    Box2,
    edit::{DiagramPage, DiagramSession, NodeKind, Port, Route, RouteKind, Terminal},
    write::write_drawio,
};

const STRAIGHT: RouteKind = RouteKind::Straight;
const SQUARE: RouteKind = RouteKind::RightAngled;
const CURVED: RouteKind = RouteKind::Curved;

fn pair(kind: NodeKind, to: Box2) -> (DiagramSession, u64, u64) {
    let mut s = DiagramSession::new_blank(1000., 800.).unwrap();
    let a = s
        .add_node(0, kind, Box2::new(100., 100., 120., 80.), "A")
        .unwrap();
    let b = s.add_node(0, NodeKind::Rectangle, to, "B").unwrap();
    (s, a, b)
}

fn floating(id: u64) -> Terminal {
    Terminal::Node(id, Port::Floating)
}

fn route(page: &DiagramPage, id: u64) -> Route {
    page.route(id).unwrap()
}

fn near(a: (f32, f32), b: (f32, f32)) {
    assert!((a.0 - b.0).hypot(a.1 - b.1) < 0.6, "{a:?} is not {b:?}");
}

fn reopen(s: &DiagramSession) -> DiagramSession {
    DiagramSession::from_drawio(write_drawio(s).unwrap().as_bytes()).unwrap()
}

#[test]
fn a_floating_line_meets_the_drawn_border() {
    for (kind, start) in [
        // 45 degrees down from the middle of 120 by 80, at 160, 140.
        (NodeKind::Rectangle, (200., 180.)),
        (NodeKind::Ellipse, (193.28, 173.28)),
        (NodeKind::Diamond, (184., 164.)),
    ] {
        let (mut s, a, b) = pair(kind, Box2::new(500., 500., 80., 40.));
        // The middle of B is at 540, 520: 45 degrees from the middle of A.
        let e = s
            .connect(0, 0, floating(a), floating(b), STRAIGHT, "")
            .unwrap();
        let r = route(&s.pages()[0], e);
        near(r.points[0], start);
        near(*r.points.last().unwrap(), (520., 500.));
        // It is the same after saving, without a fixed point in the file.
        let xml = write_drawio(&s).unwrap();
        assert!(!xml.contains("exitX") && !xml.contains("entryX"), "{xml}");
        let again = reopen(&s);
        let edge = &again.pages()[0].edges[0];
        assert_eq!(edge.from_node.unwrap().1, Port::Floating);
        assert_eq!(route(&again.pages()[0], edge.id).points, r.points);
    }
}

#[test]
fn a_right_angled_line_changes_sides_as_shapes_move() {
    for look in [SQUARE, CURVED] {
        let (mut s, a, b) = pair(NodeKind::Rectangle, Box2::new(500., 100., 120., 80.));
        let e = s.connect(0, 0, floating(a), floating(b), look, "").unwrap();
        let ends = |s: &DiagramSession| {
            let r = route(&s.pages()[0], e);
            (r.points[0], *r.points.last().unwrap())
        };
        let (start, end) = ends(&s);
        near(start, (220., 140.));
        near(end, (500., 140.));
        s.move_selection(0, &[b], -400., 400.).unwrap();
        let (start, end) = ends(&s);
        near(start, (160., 180.));
        near(end, (160., 500.));
        // A size change keeps the ends on the border as well.
        s.resize_node(0, a, Box2::new(100., 100., 120., 200.))
            .unwrap();
        near(ends(&s).0, (160., 300.));
    }
}

#[test]
fn fixed_points_lie_on_the_border_and_follow_the_shape() {
    for kind in [
        NodeKind::Rectangle,
        NodeKind::RoundedRect,
        NodeKind::Ellipse,
        NodeKind::Diamond,
        NodeKind::Parallelogram,
        NodeKind::Cylinder,
    ] {
        let (mut s, a, b) = pair(kind, Box2::new(500., 100., 120., 80.));
        let shape = s.pages()[0].nodes[0].clone();
        let points = shape.connection_points();
        assert!(points.len() >= 8, "{kind:?}");
        for (port, at) in points {
            let mut s = s.clone();
            let e = s
                .connect(0, 0, Terminal::Node(a, port), floating(b), STRAIGHT, "")
                .unwrap();
            near(route(&s.pages()[0], e).points[0], at);
            s.move_selection(0, &[a], 30., 50.).unwrap();
            near(route(&s.pages()[0], e).points[0], (at.0 + 30., at.1 + 50.));
            let again = reopen(&s);
            assert_eq!(again.pages()[0].edges[0].from_node, Some((a, port)));
        }
        // Half way to a corner, a diamond's border runs through the quarter.
        if kind == NodeKind::Diamond {
            let quarter = Port::Fraction(0.25f32.to_bits(), 0.25f32.to_bits());
            assert!(shape.connection_points().contains(&(quarter, (130., 120.))));
        }
        s.delete_node(0, b).unwrap();
    }
}

#[test]
fn preview_is_the_final_line() {
    let (mut s, a, b) = pair(NodeKind::Diamond, Box2::new(480., 330., 120., 80.));
    // Neighbours share the sides, where curves spread out.
    for _ in 0..2 {
        s.connect(0, 0, floating(a), floating(b), CURVED, "")
            .unwrap();
    }
    let targets = [
        floating(b),
        Terminal::Node(b, Port::North),
        Terminal::Point(700., 90.),
    ];
    for look in [STRAIGHT, SQUARE, CURVED] {
        for from in [
            floating(a),
            Terminal::Node(a, Port::East),
            Terminal::Point(20., 30.),
        ] {
            for to in targets {
                let page = &s.pages()[0];
                let shown = page.preview(&page.draft(0, from, to, look)).unwrap();
                let mut done = s.clone();
                let e = done.connect(0, 0, from, to, look, "").unwrap();
                assert_eq!(route(&done.pages()[0], e).points, shown.points);
                // Moving an end of an existing connector shows its result too.
                let page = &done.pages()[0];
                let edge = page.edges.iter().find(|v| v.id == e).unwrap();
                let moved = Terminal::Point(400., 60.);
                let shown = page.preview(&edge.with_terminal(false, moved)).unwrap();
                assert!(done.set_terminal(0, e, false, moved).unwrap());
                assert_eq!(route(&done.pages()[0], e).points, shown.points);
                assert!(!done.set_terminal(0, e, false, moved).unwrap());
            }
        }
    }
}

#[test]
fn every_connector_edit_is_one_step() {
    let (mut s, a, b) = pair(NodeKind::RoundedRect, Box2::new(500., 100., 120., 80.));
    let same = |s: &DiagramSession, page: &DiagramPage| assert_eq!(&s.pages()[0], page);
    let empty = s.pages()[0].clone();
    let (e, c) = s
        .connect_new(
            0,
            0,
            floating(a),
            (NodeKind::Diamond, Box2::new(100., 400., 120., 80.)),
            Some(a),
            CURVED,
        )
        .unwrap();
    assert_eq!((s.pages()[0].nodes.len(), s.pages()[0].edges.len()), (3, 1));
    assert_eq!(s.pages()[0].edges[0].to_node, Some((c, Port::Floating)));
    let both = s.pages()[0].clone();
    assert!(s.undo());
    same(&s, &empty);
    assert!(s.redo());
    same(&s, &both);

    s.set_terminal(0, e, false, Terminal::Node(b, Port::West))
        .unwrap();
    let attached = s.pages()[0].clone();
    s.reverse_edge(0, e).unwrap();
    let edge = &s.pages()[0].edges[0];
    assert_eq!(edge.from_node, Some((b, Port::West)));
    assert_eq!(edge.to_node, Some((a, Port::Floating)));
    assert!(edge.stroke.end_arrow && !edge.stroke.start_arrow);
    assert!(s.undo());
    same(&s, &attached);
    assert!(s.undo());
    same(&s, &both);

    // Attached at both ends, there is nothing to move, and no empty step.
    let revision = s.revision();
    assert!(!s.move_edge(0, e, 5., 5.).unwrap());
    assert_eq!(s.revision(), revision);
    s.set_terminal(0, e, false, Terminal::Point(300., 300.))
        .unwrap();
    assert!(s.move_edge(0, e, 5., -5.).unwrap());
    assert_eq!(s.pages()[0].edges[0].to_point, Some((305., 295.)));
}

#[test]
fn bad_ends_change_nothing() {
    let (mut s, a, _) = pair(NodeKind::Rectangle, Box2::new(500., 100., 120., 80.));
    let before = s.pages()[0].clone();
    let revision = s.revision();
    for to in [
        floating(9999),
        Terminal::Point(f32::NAN, 3.),
        Terminal::Point(3., 1e9),
    ] {
        assert!(s.connect(0, 0, floating(a), to, CURVED, "").is_err());
        let new = (NodeKind::Rectangle, Box2::new(10., 10., 50., 50.));
        assert!(s.connect_new(0, 0, to, new, None, CURVED).is_err());
    }
    assert!(
        s.connect(0, 7, floating(a), Terminal::Point(3., 3.), CURVED, "")
            .is_err()
    );
    assert_eq!(s.pages()[0], before);
    assert_eq!(s.revision(), revision);
}

#[test]
fn a_deleted_or_uncopied_shape_leaves_the_end_in_place() {
    for port in [Port::Floating, Port::East] {
        let (mut s, a, b) = pair(NodeKind::Ellipse, Box2::new(500., 300., 120., 80.));
        let e = s
            .connect(0, 0, Terminal::Node(a, port), floating(b), STRAIGHT, "")
            .unwrap();
        let start = route(&s.pages()[0], e).points[0];
        s.delete_node(0, a).unwrap();
        near(route(&s.pages()[0], e).points[0], start);
        assert!(s.pages()[0].edges[0].from_node.is_none());
    }
}

const FILE: &str = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="a" value="A" style="ellipse;html=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="120" height="80" as="geometry"/></mxCell>
<mxCell id="b" value="B" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="400" y="240" width="120" height="80" as="geometry"/></mxCell>
<mxCell id="free" style="edgeStyle=orthogonalEdgeStyle;html=0;jettySize=auto;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="held" style="html=0;exitX=0;exitY=0;exitDx=0;exitDy=0;entryX=0.25;entryY=0.5;entryDx=7;entryDy=-3;entryPerimeter=0;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>"##;

fn cell<'a>(xml: &'a str, id: &str) -> &'a str {
    let start = xml.find(&format!("<mxCell id=\"{id}\"")).unwrap();
    &xml[start..start + xml[start..].find("</mxCell>").unwrap()]
}

#[test]
fn draw_io_fixings_are_followed_and_kept() {
    let mut s = DiagramSession::from_drawio(FILE.as_bytes()).unwrap();
    let page = &s.pages()[0];
    let held = page.edges[1].id;
    let r = route(page, held);
    // The corner of the box around an ellipse is moved onto the ellipse.
    near(r.points[0], (57.57, 51.72));
    // This point is inside the shape on purpose, and shifted.
    near(*r.points.last().unwrap(), (437., 277.));

    // Moving a shape leaves both connectors exactly as they were written.
    let a = page.nodes[0].id;
    s.move_selection(0, &[a], 10., 20.).unwrap();
    let xml = write_drawio(&s).unwrap();
    for id in ["free", "held"] {
        assert_eq!(cell(&xml, id), cell(FILE, id));
    }
    // Another colour keeps the way it is attached.
    s.set_edge_style(0, held, [200, 0, 0, 255], 2., (false, false))
        .unwrap();
    let xml = write_drawio(&s).unwrap();
    let style = cell(&xml, "held");
    for part in ["entryX=0.25", "entryDx=7", "entryDy=-3", "entryPerimeter=0"] {
        assert!(style.contains(part), "{part} is missing: {style}");
    }
    assert_eq!(cell(&xml, "free"), cell(FILE, "free"));
    // A new place for the end replaces all of it.
    let b = s.pages()[0].nodes[1].id;
    s.set_terminal(0, held, false, floating(b)).unwrap();
    let xml = write_drawio(&s).unwrap();
    assert!(
        !cell(&xml, "held").contains("entry"),
        "{}",
        cell(&xml, "held")
    );
}

#[test]
fn a_repeated_bend_draws_like_a_single_one() {
    let file = |bends: &str| {
        format!(
            r#"<mxfile><diagram id="p" name="P"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" style="html=0;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="20" y="20" as="sourcePoint"/><mxPoint x="200" y="200" as="targetPoint"/><Array as="points">{bends}</Array></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"#
        )
    };
    let bend = r#"<mxPoint x="200" y="20"/>"#;
    let end = r#"<mxPoint x="200" y="200"/>"#;
    let one = file(bend);
    for many in [bend.repeat(2), format!("{}{end}", bend.repeat(3))] {
        let many = file(&many);
        let drawn = |xml: &str| {
            let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            let page = &s.pages()[0];
            route(page, page.edges[0].id).points
        };
        assert_eq!(drawn(&one), drawn(&many));
        let seen = |xml: &str| {
            let d = rosoom_core::parse(xml.as_bytes()).unwrap();
            d.pages[0]
                .items
                .iter()
                .find_map(|i| match i {
                    rosoom_core::Item::Connector { points, .. } => Some(points.clone()),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(seen(&one), seen(&many));
        assert!(seen(&many).len() == 3);
        // The file keeps the bends it came with.
        let s = DiagramSession::from_drawio(many.as_bytes()).unwrap();
        assert!(
            write_drawio(&s)
                .unwrap()
                .matches(r#"x="200" y="20""#)
                .count()
                > 1
        );
    }
}

#[test]
fn a_moved_end_forgets_its_old_fixed_point() {
    let file = |source: &str| {
        format!(
            r#"<mxGraphModel pageWidth="900" pageHeight="900"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="A" style="rounded=0;" vertex="1" parent="1"><mxGeometry x="50" y="50" width="100" height="100" as="geometry"/></mxCell><mxCell id="b" value="B" style="rounded=0;" vertex="1" parent="1"><mxGeometry x="500" y="50" width="100" height="100" as="geometry"/></mxCell><mxCell id="e" style="note=kept;exitX=1;exitY=0.5;exitDx=0;exitDy=0;entryX=0;entryY=0.5;entryDx=0;entryDy=0;"{source} edge="1" parent="1" target="b"><mxGeometry relative="1" as="geometry"><mxPoint x="300" y="400" as="sourcePoint"/></mxGeometry></mxCell></root></mxGraphModel>"#
        )
    };
    let shape = |s: &DiagramSession, name: &str| {
        let nodes = &s.pages()[0].nodes;
        nodes.iter().find(|n| n.label == name).unwrap().id
    };
    // The start was free, then it is dropped anywhere on A.
    let mut s = DiagramSession::from_drawio(file("").as_bytes()).unwrap();
    let e = s.pages()[0].edges[0].id;
    let a = floating(shape(&s, "A"));
    s.set_terminal(0, e, true, a).unwrap();
    let xml = write_drawio(&s).unwrap();
    assert!(!xml.contains("exit"), "{xml}");
    assert!(xml.contains("note=kept;") && xml.contains("entryX=0;entryY=0.5;"));
    let edge = reopen(&s).pages()[0].edges[0].clone();
    assert_eq!(edge.from_node.unwrap().1, Port::Floating);
    assert_eq!(edge.to_node.unwrap().1, Port::West);
    // Turned around, the end that was free has nothing fixed either.
    let mut s = DiagramSession::from_drawio(file("").as_bytes()).unwrap();
    s.reverse_edge(0, e).unwrap();
    let xml = write_drawio(&s).unwrap();
    assert!(!xml.contains("entry") && xml.contains("exitX=0;"), "{xml}");
    // From a point of one shape to anywhere on another.
    let mut s = DiagramSession::from_drawio(file(r#" source="a""#).as_bytes()).unwrap();
    let e = s.pages()[0].edges[0].id;
    let b = floating(shape(&s, "B"));
    s.set_terminal(0, e, true, b).unwrap();
    assert!(!write_drawio(&s).unwrap().contains("exit"));
}

#[test]
fn a_connector_meets_the_border_that_the_style_names() {
    // From far below on the right to a shape of 100 by 100 around 100, 100.
    let end = |style: &str| {
        let xml = format!(
            r#"<mxGraphModel pageWidth="900" pageHeight="900"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" style="{style}" vertex="1" parent="1"><mxGeometry x="50" y="50" width="100" height="100" as="geometry"/></mxCell><mxCell id="e" style="endArrow=none;" edge="1" parent="1" target="a"><mxGeometry relative="1" as="geometry"><mxPoint x="500" y="500" as="sourcePoint"/></mxGeometry></mxCell></root></mxGraphModel>"#
        );
        let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let page = &s.pages()[0];
        *page.outline(&page.edges[0]).last().unwrap()
    };
    let round = 100. + 50. * std::f32::consts::FRAC_1_SQRT_2;
    for (style, want) in [
        ("shape=orEllipse;perimeter=ellipsePerimeter;", round),
        ("ellipse;shape=doubleEllipse;", round),
        (
            "shape=mxgraph.basic.donut;perimeter=ellipsePerimeter;",
            round,
        ),
        ("shape=orEllipse;", 150.),
        ("rounded=0;perimeter=rhombusPerimeter;", 125.),
        ("ellipse;perimeter=rectanglePerimeter;", 150.),
    ] {
        let (x, y) = end(style);
        let near = (x - want).abs() < 0.05 && (y - want).abs() < 0.05;
        assert!(near, "{style} {x} {y}, not {want}");
    }
}
