// SPDX-License-Identifier: MPL-2.0
//! A connector that finds its own way still does after its file was saved.
use rosoom_core::{
    Box2, Item,
    edit::{Cell, DiagramEdge, DiagramSession, Grip, NodeKind, Port, RouteKind, Terminal},
    write::write_drawio,
};

type Point = (f32, f32);

/// The kinds of line that draw.io has, all without bends.
const STYLES: [&str; 9] = [
    "html=1;",
    "curved=1;html=1;",
    "edgeStyle=orthogonalEdgeStyle;html=1;",
    "edgeStyle=orthogonalEdgeStyle;curved=1;html=1;",
    "edgeStyle=segmentEdgeStyle;html=1;",
    "edgeStyle=elbowEdgeStyle;html=1;",
    "edgeStyle=elbowEdgeStyle;elbow=vertical;html=1;",
    "edgeStyle=entityRelationEdgeStyle;html=1;",
    "edgeStyle=sequenceEdgeStyle;html=1;",
];

#[derive(Clone, Copy, Debug)]
enum Ends {
    Attached,
    StartFree,
    EndFree,
    BothFree,
}

const ENDS: [Ends; 4] = [
    Ends::Attached,
    Ends::StartFree,
    Ends::EndFree,
    Ends::BothFree,
];

/// A file from draw.io: a line between two shapes, and a third shape.
fn file(style: &str, points: &str) -> String {
    let shape = |id: &str, x: i32, y: i32| {
        format!(
            r#"<mxCell id="{id}" style="html=1;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="80" height="40" as="geometry"/></mxCell>"#
        )
    };
    format!(
        r#"<mxfile><diagram id="p" name="P"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}{}{}</root></mxGraphModel></diagram></mxfile>"#,
        shape("a", 10, 20),
        shape("b", 200, 20),
        shape("c", 500, 400),
        line(style, points)
    )
}

fn line(style: &str, points: &str) -> String {
    format!(
        r#"<mxCell id="l" style="{style}" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry">{points}</mxGeometry></mxCell>"#
    )
}

fn open(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

fn edge(s: &DiagramSession) -> &DiagramEdge {
    &s.pages()[0].edges[0]
}

fn drawn(s: &DiagramSession) -> Vec<Point> {
    s.pages()[0].route(edge(s).id).unwrap().points
}

/// Put the ends of the only connector in place.
fn set(s: &mut DiagramSession, ends: Ends) {
    let e = edge(s).id;
    let (start, end) = (Terminal::Point(150., 220.), Terminal::Point(420., 260.));
    match ends {
        Ends::Attached => {
            let a = s.pages()[0].nodes[0].id;
            s.move_node(0, a, 30., 140.).unwrap();
        }
        Ends::StartFree => assert!(s.set_terminal(0, e, true, start).unwrap()),
        Ends::EndFree => assert!(s.set_terminal(0, e, false, end).unwrap()),
        Ends::BothFree => {
            assert!(s.set_terminal(0, e, true, start).unwrap());
            assert!(s.set_terminal(0, e, false, end).unwrap());
        }
    }
}

fn assert_same_line(a: &[Point], b: &[Point], what: &str) {
    let same = a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(p, q)| (p.0 - q.0).abs() < 0.02 && (p.1 - q.1).abs() < 0.02);
    assert!(same, "{what}: {a:?} is not {b:?}");
}

/// Everything that saving may not change.
fn assert_same(s: &DiagramSession, was: &DiagramSession, what: &str) {
    let look = |e: &DiagramEdge| {
        let size = e.font_size.unwrap_or(if e.sleek { 14. } else { 12. });
        (
            (e.route_kind(), e.finds_its_way(), e.bent_by_hand()),
            (e.sleek, size, e.font_family.clone()),
            (e.stroke.start_size, e.stroke.end_size),
        )
    };
    assert_eq!(look(edge(s)), look(edge(was)), "{what}");
    let (now, before) = (&edge(s).waypoints, &edge(was).waypoints);
    assert_same_line(now, before, what);
    assert_same_line(&drawn(s), &drawn(was), what);
}

/// The same file, with these bends for its only connector.
fn with_points(xml: &str, points: &str) -> String {
    let (start, rest) = xml.split_once(r#"<Array as="points">"#).unwrap();
    let (_, end) = rest.split_once("</Array>").unwrap();
    format!("{start}{points}{end}")
}

/// The line that the viewer draws.
fn viewed(xml: &str) -> String {
    let doc = rosoom_core::parse(xml.as_bytes()).unwrap();
    let mut items = doc.pages[0].items.iter();
    let line = items.find(|i| matches!(i, Item::Connector { .. }));
    format!("{:?}", line.expect("a connector"))
}

#[test]
fn a_line_from_draw_io_goes_on_finding_its_way() {
    for style in STYLES {
        for ends in ENDS {
            let what = format!("{style} {ends:?}");
            let mut s = open(&file(style, ""));
            set(&mut s, ends);
            assert!(edge(&s).waypoints.is_empty(), "{what}");
            // Twice, with a change between them.
            for round in 0..2 {
                let what = format!("{what}, round {round}");
                let xml = write_drawio(&s).unwrap();
                assert!(!xml.contains("rosoomAutoCurve"), "{what}");
                let mut again = open(&xml);
                assert_same(&again, &s, &what);
                assert_eq!(edge(&again).stroke, edge(&s).stroke, "{what}");
                assert_eq!(write_drawio(&again).unwrap(), xml, "{what}");
                if style.contains("curved=1") {
                    // The points are for draw.io, and the viewer knows that.
                    assert!(xml.contains("rosoomCurve="), "{what}: {xml}");
                    assert_eq!(viewed(&xml), viewed(&with_points(&xml, "")), "{what}");
                }
                for s in [&mut s, &mut again] {
                    let b = s.pages()[0].nodes[1].id;
                    s.move_node(0, b, 25., 35.).unwrap();
                }
                assert_same(&again, &s, &what);
                s = again;
            }
        }
    }
}

#[test]
fn a_line_made_here_goes_on_finding_its_way() {
    let sides = [
        (Port::Floating, Port::Floating),
        (Port::South, Port::South),
        (Port::East, Port::North),
        (
            Port::Fraction(0.25f32.to_bits(), 1f32.to_bits()),
            Port::Floating,
        ),
    ];
    for kind in [
        RouteKind::Straight,
        RouteKind::RightAngled,
        RouteKind::Curved,
    ] {
        for (from, to) in sides {
            for ends in ENDS {
                let mut s = DiagramSession::new_blank(1000., 800.).unwrap();
                let [a, b] = [(100., 100.), (500., 330.)].map(|(x, y)| {
                    let bounds = Box2::new(x, y, 120., 80.);
                    s.add_node(0, NodeKind::Rectangle, bounds, "").unwrap()
                });
                let (from, to) = (Terminal::Node(a, from), Terminal::Node(b, to));
                s.connect(0, 0, from, to, kind, "").unwrap();
                set(&mut s, ends);
                for round in 0..2 {
                    let what = format!("{kind:?} {from:?} {to:?} {ends:?}, round {round}");
                    let xml = write_drawio(&s).unwrap();
                    let mut again = open(&xml);
                    assert!(!edge(&again).bent_by_hand(), "{what}");
                    assert_same(&again, &s, &what);
                    if kind == RouteKind::Curved {
                        assert!(edge(&again).waypoints.is_empty(), "{what}");
                        assert_eq!(viewed(&xml), viewed(&with_points(&xml, "")), "{what}");
                    }
                    let b = again.pages()[0].nodes[1].id;
                    again.move_node(0, b, 25., 35.).unwrap();
                    s = again;
                }
            }
        }
    }
}

/// A curve from draw.io that was changed here and saved.
fn saved(ends: Ends) -> String {
    let mut s = open(&file("curved=1;html=1;", ""));
    set(&mut s, ends);
    write_drawio(&s).unwrap()
}

#[test]
fn points_that_draw_io_moved_are_kept() {
    let theirs = [(300., 60.), (420., 420.)];
    let array = r#"<Array as="points"><mxPoint x="300" y="60"/><mxPoint x="420" y="420"/></Array>"#;
    for ends in ENDS {
        let xml = with_points(&saved(ends), array);
        let mut s = open(&xml);
        assert_eq!(edge(&s).waypoints, theirs, "{ends:?}");
        assert_ne!(viewed(&xml), viewed(&with_points(&xml, "")), "{ends:?}");
        // They stay through other changes.
        let b = s.pages()[0].nodes[1].id;
        s.move_node(0, b, 0., 30.).unwrap();
        let mut s = open(&write_drawio(&s).unwrap());
        assert_eq!(edge(&s).waypoints, theirs, "{ends:?}");
        // Until somebody asks for the automatic way again.
        let e = edge(&s).id;
        assert!(s.reset_route(0, e).unwrap());
        let again = open(&write_drawio(&s).unwrap());
        assert_same(&again, &s, &format!("{ends:?}"));
        assert!(edge(&again).waypoints.is_empty(), "{ends:?}");
    }
}

#[test]
fn a_curve_that_draw_io_moved_as_a_whole_is_still_automatic() {
    // Every point goes 40 to the right, as when the line is dragged there.
    let xml = saved(Ends::BothFree);
    let mut parts = xml.split(r#"<mxPoint x=""#);
    let mut moved = parts.next().unwrap().to_owned();
    for part in parts {
        let (x, rest) = part.split_once('"').unwrap();
        let x = x.parse::<f32>().unwrap() + 40.;
        moved.push_str(&format!(r#"<mxPoint x="{x}"{rest}"#));
    }
    assert!(edge(&open(&moved)).waypoints.is_empty());
    assert_eq!(viewed(&moved), viewed(&with_points(&moved, "")));
    // A shape that was moved there takes its line along here.
    let xml = saved(Ends::StartFree);
    let moved = xml.replace(r#"x="200" y="20""#, r#"x="260" y="90""#);
    assert_ne!(moved, xml);
    let (s, bare) = (open(&moved), open(&with_points(&moved, "")));
    assert_same(&s, &bare, "moved shape");
}

#[test]
fn files_from_before_stay_as_they_are() {
    let points =
        r#"<Array as="points"><mxPoint x="184.2" y="220"/><mxPoint x="240" y="120.8"/></Array>"#;
    for (points, bends) in [(points, 2), ("", 0)] {
        let xml = file("curved=1;html=1;", points);
        let mut s = open(&xml);
        assert_eq!(edge(&s).waypoints.len(), bends);
        let c = s.pages()[0].nodes[2].id;
        s.move_node(0, c, 10., 10.).unwrap();
        // The line has not changed, so nothing is written for it.
        let saved = write_drawio(&s).unwrap();
        assert!(saved.contains(&line("curved=1;html=1;", points)), "{saved}");
    }
}

#[test]
fn a_bend_made_by_hand_takes_the_mark_away() {
    let mut s = open(&saved(Ends::StartFree));
    let before = write_drawio(&s).unwrap();
    let e = edge(&s).id;
    let style = s.pages()[0].style_text(Cell::Line(e)).unwrap();
    assert!(!style.contains("rosoomCurve"), "{style}");
    assert!(s.bend(0, e, Grip::Leg(0), (300., 300.), 4., false).unwrap());
    let bent = write_drawio(&s).unwrap();
    assert!(!bent.contains("rosoomCurve"), "{bent}");
    let again = open(&bent);
    assert_eq!(edge(&again).waypoints, [(300., 300.)]);
    assert!(!edge(&again).sleek);
    // Undone, the file is what it was.
    assert!(s.undo());
    assert!(edge(&s).waypoints.is_empty());
    assert_eq!(write_drawio(&s).unwrap(), before);
}

#[test]
fn a_copy_of_a_curve_finds_its_way_too() {
    for ends in ENDS {
        let mut s = open(&saved(ends));
        let e = edge(&s).id;
        let ids: Vec<u64> = s.pages()[0].nodes[..2].iter().map(|n| n.id).collect();
        let copied = open(&s.pages()[0].clipboard_xml(&ids, [e]).unwrap());
        let copy = edge(&copied);
        assert!(copy.waypoints.is_empty() && !copy.sleek, "{ends:?}");
        assert_eq!(copy.font_size, edge(&s).font_size, "{ends:?}");
        s.paste_page(0, 0, &copied.pages()[0], 0., 300.).unwrap();
        let again = open(&write_drawio(&s).unwrap());
        let lines = &again.pages()[0].edges;
        assert_eq!(lines.len(), 2, "{ends:?}");
        for line in lines {
            assert!(line.waypoints.is_empty() && !line.sleek, "{ends:?}");
        }
        assert_same(&again, &s, &format!("{ends:?}"));
    }
}

#[test]
fn a_curve_in_a_group_is_still_automatic() {
    let mut s = open(&file("curved=1;html=1;", ""));
    let ids: Vec<u64> = s.pages()[0].nodes[..2].iter().map(|n| n.id).collect();
    let group = s.group_selection(0, &ids).unwrap();
    let mut again = open(&write_drawio(&s).unwrap());
    assert!(edge(&again).group_id.is_some());
    assert_same(&again, &s, "grouped");
    // It goes along with the group, from both files.
    let same = again.pages()[0].nodes.iter().find(|n| n.group).unwrap().id;
    for (s, id) in [(&mut s, group), (&mut again, same)] {
        s.move_node(0, id, 33.3, 47.7).unwrap();
        let moved = open(&write_drawio(s).unwrap());
        assert!(edge(&moved).waypoints.is_empty());
        assert_same(&moved, s, "moved");
    }
    again.ungroup_selection(0, &[same]).unwrap();
    let loose = open(&write_drawio(&again).unwrap());
    assert!(edge(&loose).waypoints.is_empty());
    assert_same(&loose, &again, "ungrouped");
}

/// Two shapes and a curve between these sides of them, made here and saved.
fn made(from: Port, to: Port) -> String {
    let mut s = DiagramSession::new_blank(1000., 800.).unwrap();
    let [a, b] = [(100., 20.), (420., 220.)].map(|(x, y)| {
        s.add_node(0, NodeKind::Rectangle, Box2::new(x, y, 120., 80.), "")
            .unwrap()
    });
    let (from, to) = (Terminal::Node(a, from), Terminal::Node(b, to));
    s.connect(0, 0, from, to, RouteKind::Curved, "").unwrap();
    write_drawio(&s).unwrap()
}

/// The connector as the file has it, to the letter.
fn line_cell(xml: &str) -> &str {
    let at = xml.find(r#" edge="1""#).unwrap();
    let start = xml[..at].rfind("<mxCell").unwrap();
    let end = at + xml[at..].find("</mxCell>").unwrap();
    &xml[start..end]
}

/// The same file as a version without the mark wrote it.
fn unmarked(xml: &str) -> String {
    let (start, rest) = xml.split_once("rosoomCurve=").unwrap();
    format!("{start}{}", rest.split_once(';').unwrap().1)
}

fn array([a, b]: [Point; 2]) -> String {
    format!(
        r#"<Array as="points"><mxPoint x="{}" y="{}"/><mxPoint x="{}" y="{}"/></Array>"#,
        a.0, a.1, b.0, b.1
    )
}

/// Points in the middle, from side to side and from bottom to bottom. An
/// earlier version wrote its own points there.
const HALFWAY: [(Port, Port, [Point; 2]); 2] = [
    (Port::East, Port::West, [(320., 60.), (320., 260.)]),
    (Port::South, Port::South, [(160., 200.), (480., 200.)]),
];

#[test]
fn points_that_somebody_put_halfway_are_kept() {
    for (from, to, halfway) in HALFWAY {
        let made = made(from, to);
        // Also in a line that is not Rosoom's own.
        for xml in [made.replace("rosoomAutoCurve=1;", ""), made] {
            assert!(edge(&open(&xml)).waypoints.is_empty(), "{from:?}");
            let xml = with_points(&xml, &array(halfway));
            assert_eq!(edge(&open(&xml)).waypoints, halfway, "{from:?}");
            assert_ne!(viewed(&xml), viewed(&with_points(&xml, "")), "{from:?}");
        }
    }
}

#[test]
fn an_older_file_of_our_own_is_read_as_before() {
    for (from, to, halfway) in HALFWAY {
        let xml = unmarked(&made(from, to));
        for xml in [with_points(&xml, &array(halfway)), xml] {
            let mut s = open(&xml);
            assert!(edge(&s).waypoints.is_empty(), "{from:?}");
            assert_eq!(viewed(&xml), viewed(&with_points(&xml, "")), "{from:?}");
            assert_eq!(line_cell(&write_drawio(&s).unwrap()), line_cell(&xml));
            // Changed, it gets the mark.
            let b = s.pages()[0].nodes[1].id;
            s.move_node(0, b, 40., 30.).unwrap();
            let xml = write_drawio(&s).unwrap();
            assert!(xml.contains("rosoomCurve="), "{from:?}");
            assert_same(&open(&xml), &s, &format!("{from:?}"));
        }
    }
}

/// Move the first of the two points by this much, as draw.io does.
fn one_moved(xml: &str, by: f32) -> String {
    let (start, points) = xml.split_once(r#"<Array as="points">"#).unwrap();
    let (space, point) = points.split_once(r#"<mxPoint x=""#).unwrap();
    let (x, rest) = point.split_once('"').unwrap();
    let x = x.parse::<f32>().unwrap() + by;
    format!(r#"{start}<Array as="points">{space}<mxPoint x="{x}"{rest}"#)
}

#[test]
fn one_point_that_was_moved_keeps_both() {
    for ends in ENDS {
        for by in [-3., 40.] {
            let xml = one_moved(&saved(ends), by);
            let mut s = open(&xml);
            let theirs = edge(&s).waypoints.clone();
            assert_eq!(theirs.len(), 2, "{ends:?}");
            assert_ne!(viewed(&xml), viewed(&with_points(&xml, "")), "{ends:?}");
            // Bent on here, the old mark goes.
            let e = edge(&s).id;
            let to = (theirs[0].0, theirs[0].1 + 80.);
            assert!(s.bend(0, e, Grip::Bend(0), to, 0., false).unwrap());
            let xml = write_drawio(&s).unwrap();
            assert!(!xml.contains("rosoomCurve"), "{ends:?}: {xml}");
            assert_same(&open(&xml), &s, &format!("{ends:?}"));
        }
    }
}

#[test]
fn a_flipped_curve_is_still_automatic() {
    let own = made(Port::East, Port::North);
    for xml in ENDS.map(saved).into_iter().chain([own]) {
        let mut s = open(&xml);
        let e = edge(&s).id;
        s.reverse_edge(0, e).unwrap();
        let xml = write_drawio(&s).unwrap();
        let again = open(&xml);
        assert!(edge(&again).waypoints.is_empty(), "{xml}");
        assert_same(&again, &s, &xml);
        assert_eq!(viewed(&xml), viewed(&with_points(&xml, "")));
    }
}

#[test]
fn the_mark_and_its_points_are_written_together() {
    let shape = |id: &str, parent: &str, [x, y, w, h]: [i32; 4]| {
        format!(
            r#"<mxCell id="{id}" style="html=1;container={};" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#,
            i32::from(id == "g")
        )
    };
    let style = "curved=1;html=1;exitX=1;exitY=0.5;entryX=0;entryY=0.5;";
    let xml = format!(
        r#"<mxfile><diagram id="p" name="P"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}{}{}</root></mxGraphModel></diagram></mxfile>"#,
        shape("g", "1", [40, 40, 600, 400]),
        shape("a", "g", [10, 20, 80, 40]),
        shape("b", "g", [200, 20, 80, 40]),
        line(style, "").replace(r#"parent="1""#, r#"parent="g""#),
    );
    let mut s = open(&xml);
    let a = s.pages()[0].nodes[1].id;
    s.move_node(0, a, 30., 140.).unwrap();
    let xml = write_drawio(&s).unwrap();
    // draw.io moves a shape and leaves the points. The curve follows here.
    let moved = xml.replace(r#"x="200" y="20""#, r#"x="300" y="90""#);
    assert_ne!(moved, xml);
    let mut s = open(&moved);
    assert!(edge(&s).waypoints.is_empty());
    // Nothing changes inside the group when it moves, but the mark does.
    let g = s.pages()[0].nodes[0].id;
    s.move_node(0, g, 50., 60.).unwrap();
    let xml = write_drawio(&s).unwrap();
    let again = open(&xml);
    assert!(edge(&again).waypoints.is_empty(), "{xml}");
    assert_same(&again, &s, "group moved");
}

/// Bend the only connector, which has no bends yet, in these two places.
fn bend_twice(s: &mut DiagramSession, to: [Point; 2]) {
    let e = edge(s).id;
    for (i, to) in to.into_iter().enumerate() {
        assert!(s.bend(0, e, Grip::Leg(i), to, 0., false).unwrap());
    }
    assert_eq!(edge(s).waypoints, to);
}

#[test]
fn our_own_curve_that_was_bent_halfway_keeps_its_bends() {
    for (from, to, halfway) in HALFWAY {
        let made = made(from, to);
        // Bent here in one go, or bent near it here and then in draw.io.
        let mut here = open(&made);
        bend_twice(&mut here, halfway);
        let mut near = open(&made);
        bend_twice(&mut near, halfway.map(|(x, y)| (x + 7., y - 4.)));
        let near = write_drawio(&near).unwrap();
        let snapped = with_points(&near, &array(halfway));
        for xml in [write_drawio(&here).unwrap(), snapped] {
            let mut s = open(&xml);
            for round in 0..2 {
                let what = format!("{from:?}, round {round}");
                assert_eq!(edge(&s).waypoints, halfway, "{what}");
                assert!(edge(&s).sleek, "{what}");
                let xml = write_drawio(&s).unwrap();
                assert_ne!(viewed(&xml), viewed(&with_points(&xml, "")), "{what}");
                let again = open(&xml);
                assert_same(&again, &s, &what);
                s = again;
                // A change to something else of it, so that it is written.
                let b = s.pages()[0].nodes[1].id;
                s.move_node(0, b, 0., 10.).unwrap();
            }
            // Asked for, the automatic way comes back and stays.
            let e = edge(&s).id;
            assert!(s.reset_route(0, e).unwrap());
            let again = open(&write_drawio(&s).unwrap());
            assert!(edge(&again).waypoints.is_empty(), "{from:?}");
            assert_same(&again, &s, "reset");
        }
    }
}

#[test]
fn bends_exactly_where_our_curve_goes_are_the_same_line() {
    // Nothing is lost when it counts as automatic: it is drawn the same.
    let made = made(Port::East, Port::West);
    let mut s = open(&made);
    bend_twice(&mut s, [(316., 60.), (324., 260.)]);
    let xml = write_drawio(&s).unwrap();
    let again = open(&xml);
    assert!(edge(&again).waypoints.is_empty());
    assert_same(&again, &open(&made), "same line");
    assert_eq!(viewed(&xml), viewed(&made));
}

#[test]
fn custom_points_follow_the_shape_and_offsets_follow_the_flip() {
    let style = concat!(
        "exitX=0.125;exitY=0;exitDx=3;exitDy=2;exitPerimeter=1;",
        "entryX=0;entryY=0.5;entryPerimeter=0;"
    );
    let xml = file(style, "").replacen("html=1;", "html=1;points=[[0.125,0],[1,0.5]];", 1);
    let mut s = open(&xml);
    let a = &s.pages()[0].nodes[0];
    let points = a.connection_points();
    assert_eq!(points.len(), 2);
    assert_eq!(points[0].1, (20., 20.));
    assert_eq!(a.perimeter_port((20., 20.), 1.), Some(points[0].0));
    assert_eq!(a.perimeter_port((50., 40.), 1.), None);
    let id = a.id;
    assert!(
        s.stir_nodes(0, &[id], rosoom_core::edit::Motion::FlipAcross)
            .unwrap()
    );
    let saved = write_drawio(&s).unwrap();
    for part in [
        "exitPerimeter=1;",
        "entryPerimeter=0;",
        "exitDx=-3;",
        "exitDy=2;",
        "points=[[0.125,0],[1,0.5]]",
    ] {
        assert!(saved.contains(part), "{part}: {saved}");
    }
    let again = open(&saved);
    let page = &again.pages()[0];
    assert_eq!(page.nodes[0].connection_points()[0].1, (80., 20.));
    assert_eq!(page.outline(edge(&again))[0], (77., 22.));
    assert!(s.undo());
    assert_eq!(s.pages()[0].nodes[0].connection_points(), points);
}

#[test]
fn shared_corridors_are_separated_in_one_undo_step() {
    let style = "edgeStyle=orthogonalEdgeStyle;exitX=1;exitY=0.5;entryX=0;entryY=0.5;";
    let xml = file(style, "").replace(
        "</root>",
        &format!(
            "{}</root>",
            line(style, "").replace("id=\"l\"", "id=\"second\"")
        ),
    );
    let mut s = open(&xml);
    let before = write_drawio(&s).unwrap();
    assert!(s.reroute_connectors(0).unwrap() > 0);
    let page = &s.pages()[0];
    let paths: Vec<_> = page.edges.iter().map(|e| page.outline(e)).collect();
    assert_ne!(paths[0], paths[1]);
    assert!(
        paths[1]
            .windows(2)
            .all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1)
    );
    let saved = write_drawio(&s).unwrap();
    let again = open(&saved);
    let page = &again.pages()[0];
    assert_eq!(page.outline(&page.edges[1]), paths[1]);
    assert!(s.undo());
    assert_eq!(write_drawio(&s).unwrap(), before);
    assert!(s.redo());
    assert_eq!(write_drawio(&s).unwrap(), saved);
}

#[test]
fn a_new_parallel_line_keeps_clear_of_the_middle_shape() {
    let xml = file("html=1;", "")
        .replace("x=\"200\"", "x=\"450\"")
        .replace("x=\"500\" y=\"400\"", "x=\"220\" y=\"20\"");
    let mut s = open(&xml);
    let first = s.pages()[0].nodes[0].id;
    let last = s.pages()[0].nodes[1].id;
    for _ in 0..2 {
        s.connect(
            0,
            0,
            Terminal::Node(first, Port::East),
            Terminal::Node(last, Port::West),
            RouteKind::RightAngled,
            "",
        )
        .unwrap();
    }
    let page = &s.pages()[0];
    let paths: Vec<_> = page.edges[1..].iter().map(|e| page.outline(e)).collect();
    assert_ne!(paths[0], paths[1]);
    for path in paths {
        for leg in path.windows(2) {
            let [(x, y), (u, v)] = [leg[0], leg[1]];
            assert!(x == u || y == v);
            assert!(x.max(u) <= 220. || x.min(u) >= 300. || y.max(v) <= 20. || y.min(v) >= 60.);
        }
    }
}
