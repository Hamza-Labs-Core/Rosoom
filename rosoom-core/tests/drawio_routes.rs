// SPDX-License-Identifier: MPL-2.0
//! Right-angled lines without bends in a file go the way draw.io finds.
use rosoom_core::{
    edit::{DiagramPage, DiagramSession, RouteKind},
    write::write_drawio,
};

type Point = (f32, f32);

fn cell(id: &str, style: &str, [x, y, w, h]: [f32; 4]) -> String {
    format!(
        r#"<mxCell id="{id}" style="{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
    )
}

fn file(cells: &str, line: &str) -> String {
    format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}<mxCell id="e" style="{line}" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#
    )
}

fn corners(page: &DiagramPage) -> Vec<Point> {
    page.outline(&page.edges[0])
}

fn opened(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

/// The line between two plain boxes.
fn line(style: &str, a: [f32; 4], b: [f32; 4]) -> Vec<Point> {
    let cells = cell("a", "", a) + &cell("b", "", b);
    let xml = file(&cells, style);
    let s = opened(&xml);
    let path = corners(&s.pages()[0]);
    // The same after Rosoom has written the file.
    let again = opened(&write_drawio(&s).unwrap());
    assert_eq!(corners(&again.pages()[0]), path, "{style}");
    path
}

const ORTH: &str = "edgeStyle=orthogonalEdgeStyle;";
const HOME: [f32; 4] = [300., 300., 100., 40.];

#[test]
fn a_shape_beside_and_below_is_met_from_above() {
    // The two steps of the pools in the comparison, both ways around.
    for (to, corner, end) in [
        ([480., 400., 100., 40.], (530., 320.), (530., 400.)),
        ([120., 400., 100., 40.], (170., 320.), (170., 400.)),
        ([480., 200., 100., 40.], (530., 320.), (530., 240.)),
        ([120., 200., 100., 40.], (170., 320.), (170., 240.)),
    ] {
        let start = (if corner.0 > 350. { 400. } else { 300. }, 320.);
        assert_eq!(line(ORTH, HOME, to), [start, corner, end]);
    }
}

#[test]
fn shapes_that_overlap_across_or_down_get_a_bend_halfway() {
    assert_eq!(
        line(ORTH, HOME, [320., 400., 100., 40.]),
        [(350., 340.), (350., 370.), (370., 370.), (370., 400.)]
    );
    assert_eq!(
        line(ORTH, HOME, [500., 320., 100., 40.]),
        [(400., 320.), (450., 320.), (450., 340.), (500., 340.)]
    );
    // Level with each other, the line is straight.
    assert_eq!(
        line(ORTH, HOME, [500., 300., 100., 40.]),
        [(400., 320.), (500., 320.)]
    );
}

#[test]
fn fixed_ends_and_their_room_are_kept() {
    // Out at the right and in at the right: around the far side.
    let style = "edgeStyle=orthogonalEdgeStyle;exitX=1;exitY=0.5;entryX=1;entryY=0.5;";
    let below = [320., 400., 100., 40.];
    assert_eq!(
        line(style, HOME, below),
        [(400., 320.), (430., 320.), (430., 420.), (420., 420.)]
    );
    for (more, x) in [
        ("jettySize=auto;", 440.),
        ("jettySize=auto;endArrow=none;", 440.),
        ("targetJettySize=30;", 450.),
        ("endSize=14;jettySize=auto;", 450.),
    ] {
        let path = line(&format!("{style}{more}"), HOME, below);
        assert_eq!(path[1..3], [(x, 320.), (x, 420.)], "{more}");
    }
}

#[test]
fn a_shape_can_close_its_top_and_bottom() {
    let open = "portConstraint=eastwest;";
    let cells = cell("a", open, HOME) + &cell("b", open, [480., 400., 100., 40.]);
    let s = opened(&file(&cells, ORTH));
    assert_eq!(
        corners(&s.pages()[0]),
        [(400., 320.), (440., 320.), (440., 420.), (480., 420.)]
    );
}

#[test]
fn a_segment_line_goes_level_first() {
    let style = "edgeStyle=segmentEdgeStyle;";
    let to = [480., 400., 100., 40.];
    assert_eq!(
        line(style, HOME, to),
        [(400., 320.), (530., 320.), (530., 400.)]
    );
    // As high as the first shape while the second is beside it.
    let level = line(style, HOME, [500., 310., 100., 40.]);
    assert_eq!(
        (level[0], level[level.len() - 1]),
        ((400., 320.), (500., 320.))
    );
    assert!(level.iter().all(|p| p.1 == 320.), "{level:?}");
    // Where the corner would be inside the first shape, it runs straight: from
    // the middle, or to the place where it is fixed.
    for (more, to, x) in [
        ("", [320., 400., 100., 40.], 350.),
        ("", [320., 200., 100., 40.], 350.),
        ("entryX=0.25;entryY=0;", [320., 400., 100., 40.], 345.),
    ] {
        let path = line(&format!("{style}{more}"), HOME, to);
        let ends = if to[1] > 300. {
            (340., 400.)
        } else {
            (300., 240.)
        };
        assert_eq!(path[0], (x, ends.0), "{path:?}");
        assert_eq!(path[path.len() - 1], (x, ends.1), "{path:?}");
        assert!(path.iter().all(|p| p.0 == x), "{path:?}");
    }
    let cells = cell("a", "", HOME) + &cell("b", "", to);
    let mut s = opened(&file(&cells, style));
    let id = s.pages()[0].edges[0].id;
    assert_eq!(s.pages()[0].edges[0].route_kind(), RouteKind::RightAngled);
    assert!(write_drawio(&s).unwrap().contains("segmentEdgeStyle"));
    // Reset, it is a line that Rosoom routes.
    s.reset_route(0, id).unwrap();
    assert!(s.pages()[0].edges[0].finds_its_way());
    let xml = write_drawio(&s).unwrap();
    assert!(!xml.contains("segmentEdgeStyle") && xml.contains("orthogonalEdgeStyle"));
}

#[test]
fn the_line_follows_a_moved_shape() {
    let cells = cell("a", "", HOME) + &cell("b", "", [480., 400., 100., 40.]);
    let mut s = opened(&file(&cells, ORTH));
    let id = s.pages()[0].nodes[1].id;
    s.move_node(0, id, 40., 60.).unwrap();
    let page = &s.pages()[0];
    assert_eq!(corners(page), [(400., 320.), (570., 320.), (570., 460.)]);
    assert!(page.edges[0].waypoints.is_empty(), "no bends were added");
}

fn check_viewer(xml: &str, path: &[Point]) {
    let page = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
    let line = page.items.iter().find_map(|item| match item {
        rosoom_core::Item::Connector { points, .. } => Some(points),
        _ => None,
    });
    assert_eq!(line.unwrap().as_slice(), path);
}

#[test]
fn first_elbow_bend_can_override_the_named_direction() {
    let cells = cell("a", "", HOME) + &cell("b", "", [480., 400., 100., 40.]);
    for (style, x, y, vertical) in [
        ("horizontal", 440, 250, true),
        ("horizontal", 440, 500, true),
        ("vertical", 250, 370, false),
        ("vertical", 620, 370, false),
        ("vertical", 620, 250, false),
        ("vertical", 440, 370, true),
        ("horizontal", 440, 370, false),
    ] {
        let style = format!("edgeStyle=elbowEdgeStyle;elbow={style};rounded=0;endArrow=none;");
        let xml = file(&cells, &style).replace(
            r#"relative="1" as="geometry"/>"#,
            &format!(r#"relative="1" as="geometry"><Array as="points"><mxPoint x="{x}" y="{y}"/><mxPoint x="100" y="100"/></Array></mxGeometry>"#));
        let mut s = opened(&xml);
        let path = corners(&s.pages()[0]);
        let (x, y) = (x as f32, y as f32);
        let shared = if vertical {
            [(350., y), (530., y)]
        } else {
            [(x, 320.), (x, 420.)]
        };
        assert_eq!(path[1..3], shared);
        check_viewer(&xml, &path);
        let id = s.pages()[0].edges[0].id;
        let (grip, at) = s.pages()[0].grips(id)[0];
        let to = if vertical {
            (at.0 + 5., 375.)
        } else {
            (445., at.1 + 5.)
        };
        assert!(s.bend(0, id, grip, to, 0., false).unwrap());
        let after = corners(&s.pages()[0]);
        assert_eq!(
            after[1..3],
            if vertical {
                [(350., to.1), (530., to.1)]
            } else {
                [(to.0, 320.), (to.0, 420.)]
            }
        );
        assert!(s.undo());
        assert_eq!(corners(&s.pages()[0]), path);
        assert!(s.redo());
        assert_eq!(corners(&s.pages()[0]), after);
        assert_eq!(
            corners(&opened(&write_drawio(&s).unwrap()).pages()[0]),
            after
        );
    }
}

#[test]
fn a_shape_can_turn_its_own_limit_independently_of_the_other_end() {
    let cells = cell(
        "a",
        "rotation=90;portConstraintRotation=1;portConstraint=north;",
        [330., 300., 40., 40.],
    ) + &cell("b", "portConstraint=west;", [480., 400., 100., 40.]);
    let xml = file(
        &cells,
        "edgeStyle=orthogonalEdgeStyle;rounded=0;endArrow=none;",
    );
    let s = opened(&xml);
    let path = corners(&s.pages()[0]);
    assert_eq!(
        path,
        [(370., 320.), (425., 320.), (425., 420.), (480., 420.)]
    );
    check_viewer(&xml, &path);
}

#[test]
fn edge_constraints_override_shape_sides_and_turn_with_each_end() {
    let style = "edgeStyle=orthogonalEdgeStyle;rounded=0;endArrow=none;sourcePortConstraint=south;targetPortConstraint=north;";
    for (pose, source, target) in [
        ("", (350., 340.), (530., 400.)),
        ("rotation=180;", (350., 340.), (530., 400.)),
        (
            "rotation=270;portConstraintRotation=1;",
            (370., 320.),
            (510., 420.),
        ),
        (
            "direction=north;portConstraintRotation=1;",
            (400., 320.),
            (480., 420.),
        ),
        (
            "direction=south;flipH=1;portConstraintRotation=1;",
            (400., 320.),
            (480., 420.),
        ),
        (
            "flipV=1;portConstraintRotation=1;",
            (350., 300.),
            (530., 440.),
        ),
    ] {
        let shape = format!("portConstraint=eastwest;{pose}");
        let cells = cell("a", &shape, HOME) + &cell("b", &shape, [480., 400., 100., 40.]);
        let xml = file(&cells, style);
        let mut s = opened(&xml);
        let path = corners(&s.pages()[0]);
        assert_eq!(
            (path[0], *path.last().unwrap()),
            (source, target),
            "{pose} {path:?}"
        );
        check_viewer(&xml, &path);
        let id = s.pages()[0].nodes[0].id;
        s.move_node(0, id, 10., 0.).unwrap();
        let saved = write_drawio(&s).unwrap();
        for key in [
            "sourcePortConstraint=south",
            "targetPortConstraint=north",
            "portConstraint=eastwest",
        ] {
            assert!(saved.contains(key));
        }
        assert_eq!(corners(&opened(&saved).pages()[0]), corners(&s.pages()[0]));
    }
}
