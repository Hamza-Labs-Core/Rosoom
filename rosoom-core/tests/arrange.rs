// SPDX-License-Identifier: MPL-2.0
//! Even rows, equal sizes, flips, quarter turns and the order of shapes.
use rosoom_core::{
    Box2,
    edit::{AlignOp, DiagramSession, Motion, Order, Port, Spread},
    write,
};

/// A page with these cells, each `(id, parent, style, box)`.
fn file(cells: &[(&str, &str, &str, [f32; 4])], more: &str) -> String {
    let cells: String = cells
        .iter()
        .map(|(id, parent, style, [x, y, w, h])| {
            let name = if *style == "group;" { "" } else { id };
            format!(
                r#"<mxCell id="{id}" value="{name}" style="{style}" parent="{parent}" vertex="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>
"#
            )
        })
        .collect();
    format!(
        r#"<mxfile><diagram id="d" name="Page-1"><mxGraphModel pageWidth="1000" pageHeight="800"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
{cells}{more}</root></mxGraphModel></diagram></mxfile>"#
    )
}

fn open(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

fn id(s: &DiagramSession, name: &str) -> u64 {
    let page = &s.pages()[0];
    page.nodes.iter().find(|n| n.label == name).unwrap().id
}

fn ids(s: &DiagramSession, names: &[&str]) -> Vec<u64> {
    names.iter().map(|n| id(s, n)).collect()
}

fn at(s: &DiagramSession, name: &str) -> Box2 {
    let page = &s.pages()[0];
    page.nodes.iter().find(|n| n.label == name).unwrap().bounds
}

fn near(a: Box2, b: [f32; 4]) {
    let same = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(
        same(a.x, b[0]) && same(a.y, b[1]) && same(a.w, b[2]) && same(a.h, b[3]),
        "{a:?} is not {b:?}"
    );
}

fn names(s: &DiagramSession) -> String {
    let page = &s.pages()[0];
    page.nodes.iter().map(|n| n.label.as_str()).collect()
}

fn saved(s: &DiagramSession) -> String {
    write::write_drawio(s).unwrap()
}

/// The corners of the first triangle of an exported picture.
fn corners(s: &DiagramSession) -> Vec<(f32, f32)> {
    let svg = write::write_svg(s, 0).unwrap();
    let (_, rest) = svg.split_once(r#"<polygon points=""#).unwrap();
    let (points, _) = rest.split_once('"').unwrap();
    points
        .split_whitespace()
        .map(|p| p.split_once(',').unwrap())
        .map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap()))
        .collect()
}

const BOX: &str = "rounded=0;whiteSpace=wrap;html=1;";

#[test]
fn a_row_gets_equal_gaps_or_equal_distances() {
    let xml = file(
        &[
            ("A", "1", BOX, [0., 0., 100., 40.]),
            ("C", "1", BOX, [500., 90., 100., 40.]),
            ("B", "1", BOX, [130., 30., 200., 40.]),
            // Turned by a quarter: 40 wide and 100 high as it is seen.
            (
                "D",
                "1",
                &format!("{BOX}rotation=90;"),
                [320., 0., 100., 40.],
            ),
        ],
        "",
    );
    let mut s = open(&xml);
    let all = ids(&s, &["C", "A", "D", "B"]);
    assert!(s.spread_nodes(0, &all, Spread::GapsAcross).unwrap());
    // 600 less 440 of shapes leaves three gaps of 53.33.
    near(at(&s, "A"), [0., 0., 100., 40.]);
    near(at(&s, "B"), [153.333, 30., 200., 40.]);
    near(at(&s, "D"), [376.667, 0., 100., 40.]);
    near(at(&s, "C"), [500., 90., 100., 40.]);
    // Again there is nothing to do, and nothing to undo.
    assert!(!s.spread_nodes(0, &all, Spread::GapsAcross).unwrap());
    s.undo();
    near(at(&s, "B"), [130., 30., 200., 40.]);
    assert!(!s.can_undo());

    assert!(s.spread_nodes(0, &all, Spread::CentresAcross).unwrap());
    let middles: Vec<f32> = ["A", "B", "D", "C"].map(|n| at(&s, n).center().0).to_vec();
    for (got, want) in middles.iter().zip([50., 216.667, 383.333, 550.]) {
        assert!((got - want).abs() < 0.01, "{middles:?}");
    }
    s.undo();
    let two = ids(&s, &["A", "B"]);
    assert!(!s.spread_nodes(0, &two, Spread::GapsDown).unwrap());
}

#[test]
fn turned_shapes_are_lined_up_as_they_are_seen() {
    let turned = format!("{BOX}rotation=90;");
    let xml = file(
        &[
            ("A", "1", BOX, [200., 0., 100., 40.]),
            ("B", "1", &turned, [400., 200., 100., 40.]),
        ],
        "",
    );
    let mut s = open(&xml);
    let both = ids(&s, &["A", "B"]);
    s.align_nodes(0, &both, AlignOp::Left).unwrap();
    // B is 40 wide, so its box starts 30 further left.
    near(at(&s, "B"), [170., 200., 100., 40.]);
    // The same width as it is seen: B's own height.
    assert!(s.match_size(0, &both, (true, false)).unwrap());
    let b = at(&s, "B");
    assert_eq!((b.w, b.h), (100., 100.));
    assert!(
        (b.x - 200.).abs() < 0.01 && (b.y - 170.).abs() < 0.01,
        "{b:?}"
    );
}

#[test]
fn shapes_take_the_size_of_the_first_one() {
    let xml = file(
        &[
            ("A", "1", BOX, [0., 0., 120., 60.]),
            ("B", "1", BOX, [200., 0., 80., 30.]),
            (
                "C",
                "1",
                &format!("{BOX}aspect=fixed;"),
                [400., 0., 40., 40.],
            ),
        ],
        "",
    );
    let mut s = open(&xml);
    let all = ids(&s, &["A", "B", "C"]);
    assert!(s.match_size(0, &all, (false, true)).unwrap());
    near(at(&s, "B"), [200., 0., 80., 60.]);
    near(at(&s, "C"), [400., 0., 60., 60.]);
    s.undo();
    assert!(s.match_size(0, &all, (true, true)).unwrap());
    near(at(&s, "B"), [200., 0., 120., 60.]);
    // Locked proportions fit inside the size.
    near(at(&s, "C"), [400., 0., 60., 60.]);
    assert!(!s.match_size(0, &all, (true, true)).unwrap());
    let from_c = ids(&s, &["C", "A"]);
    assert!(s.match_size(0, &from_c, (true, false)).unwrap());
    near(at(&s, "A"), [0., 0., 60., 60.]);
}

#[test]
fn a_flip_is_written_as_draw_io_writes_it() {
    let style = "triangle;whiteSpace=wrap;html=1;myKey=7;rotation=30;";
    let xml = file(
        &[
            ("A", "1", style, [100., 100., 80., 60.]),
            (
                "T",
                "1",
                "text;html=1;align=center;",
                [300., 100., 80., 30.],
            ),
        ],
        "",
    );
    let mut s = open(&xml);
    let a = ids(&s, &["A"]);
    assert_eq!(s.pages()[0].arrangeable(&a), [1, 1, 1, 1]);
    assert!(s.stir_nodes(0, &a, Motion::FlipAcross).unwrap());
    let out = saved(&s);
    assert!(out.contains("flipH=1") && out.contains("legacyAnchorPoints=0"));
    assert!(
        out.contains("myKey=7") && out.contains("rotation=330"),
        "{out}"
    );
    let again = open(&out);
    assert_eq!(again.pages()[0].nodes[0].rotation_deg, 330.);
    // The tip points the other way.
    let tip = |s: &DiagramSession| {
        let on = |p: &&(f32, f32)| (p.0 - 100.).abs() < 0.01;
        corners(s).iter().filter(on).count()
    };
    assert_eq!((tip(&open(&xml)), tip(&again)), (2, 1));
    assert!(s.stir_nodes(0, &a, Motion::FlipAcross).unwrap());
    assert!(!saved(&s).contains("flipH"));
    s.undo();
    s.undo();
    assert_eq!(saved(&s), saved(&open(&xml)));
    // Letters are never mirrored, so there is nothing to flip.
    let text = ids(&s, &["T"]);
    assert_eq!(s.pages()[0].arrangeable(&text), [1, 1, 0, 1]);
    assert!(!s.stir_nodes(0, &text, Motion::FlipDown).unwrap());
    assert!(s.stir_nodes(0, &text, Motion::TurnLeft).unwrap());
    assert!(saved(&s).contains("rotation=270"));
}

/// A group with two shapes, a line between them with a bend, and one outside.
fn grouped() -> String {
    file(
        &[
            ("G", "1", "group;", [100., 100., 200., 100.]),
            ("A", "G", BOX, [0., 0., 40., 20.]),
            ("B", "G", BOX, [140., 60., 60., 40.]),
            ("O", "1", BOX, [500., 100., 60., 40.]),
        ],
        r#"<mxCell id="e" style="html=1;exitX=1;exitY=0.5;exitDx=0;exitDy=0;entryX=0;entryY=0.5;entryDx=0;entryDy=0;" edge="1" parent="G" source="A" target="B"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="90" y="10"/></Array></mxGeometry></mxCell>
"#,
    )
}

fn group_of(s: &DiagramSession) -> u64 {
    s.pages()[0].nodes.iter().find(|n| n.group).unwrap().id
}

fn line(s: &DiagramSession) -> Vec<(f32, f32)> {
    let page = &s.pages()[0];
    page.outline(&page.edges[0])
}

fn along(points: &[(f32, f32)], want: &[(f32, f32)]) {
    assert_eq!(points.len(), want.len(), "{points:?}");
    for (p, w) in points.iter().zip(want) {
        assert!((p.0 - w.0).hypot(p.1 - w.1) < 0.01, "{points:?}");
    }
}

#[test]
fn a_group_is_flipped_with_all_it_holds() {
    let mut s = open(&grouped());
    let g = [group_of(&s)];
    along(&line(&s), &[(140., 110.), (190., 110.), (240., 180.)]);
    assert!(s.stir_nodes(0, &g, Motion::FlipAcross).unwrap());
    near(at(&s, "A"), [260., 100., 40., 20.]);
    near(at(&s, "B"), [100., 160., 60., 40.]);
    near(at(&s, "O"), [500., 100., 60., 40.]);
    // The line is the mirror image, and it still is after saving.
    let mirrored = [(260., 110.), (210., 110.), (160., 180.)];
    along(&line(&s), &mirrored);
    along(&line(&open(&saved(&s))), &mirrored);
    assert!(s.stir_nodes(0, &g, Motion::FlipAcross).unwrap());
    along(&line(&s), &[(140., 110.), (190., 110.), (240., 180.)]);
    s.undo();
    s.undo();
    assert_eq!(saved(&s), saved(&open(&grouped())));
}

#[test]
fn a_group_turns_around_its_middle() {
    let mut s = open(&grouped());
    let g = [group_of(&s)];
    assert!(s.stir_nodes(0, &g, Motion::TurnRight).unwrap());
    let page = &s.pages()[0];
    let group = page.nodes.iter().find(|n| n.group).unwrap();
    near(group.bounds, [150., 50., 100., 200.]);
    // A was at the top left, so now it is at the top right.
    let a = page.nodes.iter().find(|n| n.label == "A").unwrap();
    near(a.seen_bounds(), [230., 50., 20., 40.]);
    along(&line(&s), &[(240., 90.), (240., 140.), (170., 190.)]);
    along(
        &line(&open(&saved(&s))),
        &[(240., 90.), (240., 140.), (170., 190.)],
    );
    for _ in 0..3 {
        assert!(s.stir_nodes(0, &g, Motion::TurnRight).unwrap());
    }
    near(at(&s, "A"), [100., 100., 40., 20.]);
    along(&line(&s), &[(140., 110.), (190., 110.), (240., 180.)]);
    assert!(s.stir_nodes(0, &g, Motion::TurnLeft).unwrap());
    let page = &s.pages()[0];
    let a = page.nodes.iter().find(|n| n.label == "A").unwrap();
    near(a.seen_bounds(), [150., 210., 20., 40.]);
}

#[test]
fn fixed_points_of_mirrored_shapes_are_where_draw_io_puts_them() {
    // The line starts at a quarter of the top side of a shape of 100 by 40.
    let start = |style: &str, line_style: &str| {
        let xml = file(
            &[("A", "1", &format!("{BOX}{style}"), [100., 100., 100., 40.])],
            &format!(
                r#"<mxCell id="e" style="edgeStyle=none;html=1;exitX=0.25;exitY=0;exitDx=0;exitDy=0;{line_style}" edge="1" parent="1" source="A"><mxGeometry relative="1" as="geometry"><mxPoint x="600" y="500" as="targetPoint"/></mxGeometry></mxCell>"#
            ),
        );
        let s = open(&xml);
        line(&s)[0]
    };
    let near = |got: (f32, f32), want: (f32, f32)| {
        assert!(
            (got.0 - want.0).hypot(got.1 - want.1) < 0.01,
            "{got:?} {want:?}"
        );
    };
    near(start("", ""), (125., 100.));
    // Older files keep the point in its place when the shape is flipped.
    near(start("flipH=1;", ""), (125., 100.));
    near(start("flipH=1;legacyAnchorPoints=0;", ""), (175., 100.));
    near(start("flipH=1;", "exitPerimeter=0;"), (175., 100.));
    near(start("flipV=1;legacyAnchorPoints=0;", ""), (125., 140.));
    // A quarter turn to the right takes the top to the right side.
    near(start("direction=south;", ""), (200., 110.));
    near(start("direction=west;", ""), (175., 140.));
    near(start("direction=north;", ""), (100., 130.));
    near(
        start("direction=south;anchorPointDirection=0;", ""),
        (125., 100.),
    );
    near(
        start("direction=south;flipH=1;legacyAnchorPoints=0;", ""),
        (100., 110.),
    );
}

#[test]
fn a_shape_turned_by_its_direction_flips_left_to_right() {
    // The tip points down; flipping left to right leaves it there.
    let tip = |style: &str| {
        let xml = file(
            &[("A", "1", &format!("triangle;{style}"), [0., 0., 80., 60.])],
            "",
        );
        let on = |p: &&(f32, f32)| (p.1 - 60.).abs() < 0.01;
        corners(&open(&xml)).iter().filter(on).count()
    };
    assert_eq!(tip("direction=south;"), 1);
    assert_eq!(tip("direction=south;flipH=1;"), 1);
    assert_eq!(tip("direction=south;flipV=1;"), 2);
}

#[test]
fn one_step_passes_the_next_shape_that_it_touches() {
    let xml = file(
        &[
            ("A", "1", BOX, [0., 0., 100., 100.]),
            ("B", "1", BOX, [500., 0., 100., 100.]),
            ("C", "1", BOX, [50., 50., 100., 100.]),
            ("D", "1", BOX, [80., 80., 100., 100.]),
        ],
        "",
    );
    let mut s = open(&xml);
    let a = ids(&s, &["A"]);
    assert!(s.order_nodes(0, &a, Order::Forward).unwrap());
    assert_eq!(names(&s), "BCAD");
    assert!(s.order_nodes(0, &a, Order::Forward).unwrap());
    assert_eq!(names(&s), "BCDA");
    assert!(!s.order_nodes(0, &a, Order::Forward).unwrap());
    assert!(s.order_nodes(0, &a, Order::Backward).unwrap());
    assert_eq!(names(&s), "BCAD");
    s.undo();
    s.undo();
    s.undo();
    assert_eq!(names(&s), "ABCD");
    // Several keep their own order, and that is one step.
    let two = ids(&s, &["C", "A"]);
    assert!(s.order_nodes(0, &two, Order::Front).unwrap());
    assert_eq!(names(&s), "BDAC");
    assert!(s.order_nodes(0, &two, Order::Back).unwrap());
    assert_eq!(names(&s), "ACBD");
    s.undo();
    s.undo();
    assert_eq!(names(&s), "ABCD");
    // Saved in that order.
    s.order_nodes(0, &a, Order::Front).unwrap();
    assert_eq!(names(&open(&saved(&s))), "BCDA");
}

#[test]
fn a_group_steps_with_what_it_holds() {
    let mut s = open(&grouped());
    let g = [group_of(&s)];
    assert!(s.order_nodes(0, &g, Order::Front).unwrap());
    assert!(names(&s).ends_with("AB"), "{}", names(&s));
    let page = &s.pages()[0];
    let place = |id: u64| page.nodes.iter().position(|n| n.id == id).unwrap();
    assert!(place(id(&s, "O")) < place(g[0]) && place(g[0]) < place(id(&s, "A")));
    // Inside the group only its own shapes count.
    let a = ids(&s, &["A"]);
    assert!(s.order_nodes(0, &a, Order::Forward).unwrap());
    assert!(!s.order_nodes(0, &a, Order::Forward).unwrap());
    assert!(names(&s).ends_with("BA"));
}

#[test]
fn locked_and_hidden_shapes_stay() {
    let xml = file(
        &[
            ("A", "1", BOX, [0., 0., 50., 50.]),
            ("L", "2", BOX, [70., 0., 90., 50.]),
            ("B", "1", BOX, [300., 0., 50., 50.]),
        ],
        r#"<mxCell id="2" value="Locked" style="locked=1;" parent="0"/>"#,
    );
    let mut s = open(&xml);
    assert!(s.pages()[0].layers[1].locked);
    let all = ids(&s, &["A", "L", "B"]);
    assert!(!s.spread_nodes(0, &all, Spread::GapsAcross).unwrap());
    assert!(!s.match_size(0, &all, (true, true)).unwrap());
    let l = ids(&s, &["L"]);
    for motion in [
        Motion::FlipAcross,
        Motion::FlipDown,
        Motion::TurnLeft,
        Motion::TurnRight,
    ] {
        assert!(!s.stir_nodes(0, &l, motion).unwrap());
    }
    assert!(!s.order_nodes(0, &l, Order::Front).unwrap());
    assert_eq!(s.pages()[0].arrangeable(&l), [0; 4]);
    assert!(!s.can_undo());
    assert!(s.stir_nodes(9, &l, Motion::TurnLeft).is_err());
}

#[test]
fn a_mirrored_picture_is_drawn_mirrored() {
    // Red on the left half, blue on the right.
    let rgba = (0..40 * 20)
        .flat_map(|i| {
            if i % 40 < 20 {
                [200, 30, 30, 255]
            } else {
                [30, 30, 200, 255]
            }
        })
        .collect();
    let photo = rosoom_core::photo::Photo::from_rgba(40, 20, rgba).unwrap();
    let mut s = photo.document().unwrap();
    let id = s.pages()[0].nodes[0].id;
    let b = s.pages()[0].nodes[0].bounds;
    // The left half stays, and then it is flipped to the right.
    let left = Box2::new(b.x, b.y, b.w / 2., b.h);
    assert!(s.crop_picture(0, id, left).unwrap());
    assert!(s.stir_nodes(0, &[id], Motion::FlipAcross).unwrap());
    let (all, part) = s.pages()[0].crop_boxes(id).unwrap();
    near(part, [b.x, b.y, b.w / 2., b.h]);
    near(all, [b.x - b.w / 2., b.y, b.w, b.h]);
    let svg = write::write_svg(&s, 0).unwrap();
    assert!(svg.contains("scale(-1 1)"), "{svg}");
    let out = saved(&s);
    assert!(out.contains("flipH=1") && out.contains("clipPath=inset(0% 50% 0% 0%)"));
    let mut again = open(&out);
    let id = again.pages()[0].nodes[0].id;
    let (all, _) = again.pages()[0].crop_boxes(id).unwrap();
    near(all, [b.x - b.w / 2., b.y, b.w, b.h]);
    // Showing all of it again gives the whole box back.
    assert!(again.crop_picture(0, id, all).unwrap());
    assert!(!saved(&again).contains("clipPath="));
    assert!(again.stir_nodes(0, &[id], Motion::FlipAcross).unwrap());
    assert!(!saved(&again).contains("flipH="));
}

#[test]
fn logos_stay_as_they_were_drawn() {
    let logo = r#"shape=mxgraph.kubernetes.icon2;prIcon=pod;html=1;"#;
    let xml = file(
        &[
            ("G", "1", "group;", [0., 0., 200., 100.]),
            ("K", "G", logo, [0., 0., 50., 48.]),
            ("B", "G", BOX, [150., 0., 50., 40.]),
        ],
        "",
    );
    let mut s = open(&xml);
    let k = ids(&s, &["K"]);
    let node = |s: &DiagramSession| {
        let nodes = &s.pages()[0].nodes;
        nodes.iter().find(|n| n.label == "K").unwrap().clone()
    };
    assert!(node(&s).is_official_logo());
    let alone = open(&file(&[("K", "1", logo, [0., 0., 50., 48.])], ""));
    let only = [alone.pages()[0].nodes[0].id];
    assert_eq!(alone.pages()[0].arrangeable(&only), [1, 1, 0, 0]);
    assert!(!s.stir_nodes(0, &k, Motion::FlipAcross).unwrap());
    let g = [group_of(&s)];
    for motion in [Motion::FlipAcross, Motion::TurnRight] {
        assert!(s.stir_nodes(0, &g, motion).unwrap());
    }
    let after = node(&s);
    assert_eq!((after.rotation_deg, after.bounds.w), (0., 50.));
    assert!(!saved(&s).contains("prIcon=pod;html=1;flipH"));
}

#[test]
fn ports_keep_their_names_on_plain_shapes() {
    let s = open(&file(&[("A", "1", BOX, [0., 0., 100., 40.])], ""));
    let points = s.pages()[0].nodes[0].connection_points();
    assert_eq!(points[0], (Port::North, (50., 0.)));
    let mut s = open(&file(&[("A", "1", BOX, [0., 0., 100., 40.])], ""));
    let id = s.pages()[0].nodes[0].id;
    s.stir_nodes(0, &[id], Motion::FlipDown).unwrap();
    let points = s.pages()[0].nodes[0].connection_points();
    assert_eq!(points[0], (Port::North, (50., 40.)));
}
