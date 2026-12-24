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
