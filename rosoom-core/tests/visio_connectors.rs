// SPDX-License-Identifier: MPL-2.0
//! The XML and the editable route must agree even after a second save.
#[path = "support/vsdx.rs"]
mod vsdx;

use rosoom_core::{
    edit::{DiagramSession, Port},
    parse,
};
use std::io::{Cursor, Read};
use vsdx::{BOX, connector, outline, shape};

fn drawing(shapes: &str, links: &str) -> Vec<u8> {
    drawing_with_height(shapes, links, 10)
}

fn drawing_with_height(shapes: &str, links: &str, height: u32) -> Vec<u8> {
    let pages = format!(
        "<Pages><Page ID='1'><PageSheet><Cell N='PageWidth' V='10'/><Cell N='PageHeight' V='{height}'/></PageSheet></Page></Pages>"
    );
    let page = format!(
        "<PageContents><Shapes>{shapes}</Shapes><Connects>{links}</Connects></PageContents>"
    );
    vsdx::zip(&[
        ("visio/document.xml", b"<VisioDocument/>"),
        ("visio/pages/pages.xml", pages.as_bytes()),
        ("visio/pages/page1.xml", page.as_bytes()),
    ])
}

fn live(bytes: &[u8]) -> DiagramSession {
    let doc = parse(bytes).unwrap();
    DiagramSession::convert_visio(doc.pages.iter(), true, |_, _| {
        panic!("expected native geometry")
    })
    .unwrap()
}

fn page_xml(bytes: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("visio/pages/page1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn boxes(rows: &str) -> String {
    let body = outline(0, &[], BOX) + rows;
    shape("ID='1'", (2., 5.), (2., 2.), &body) + &shape("ID='2'", (8., 5.), (2., 2.), &body)
}

fn check_link(
    doc: &roxmltree::Document,
    edge: u64,
    end: &str,
    target: u64,
    row: Option<(u32, f32, f32)>,
) {
    let link = doc
        .descendants()
        .find(|n| {
            n.has_tag_name("Connect")
                && n.attribute("FromSheet") == Some(edge.to_string().as_str())
                && n.attribute("FromCell") == Some(format!("{end}X").as_str())
        })
        .unwrap();
    assert_eq!(link.attribute("ToSheet").unwrap(), target.to_string());
    let Some((ix, x, y)) = row else {
        assert_eq!(link.attribute("ToCell"), Some("PinX"));
        assert_eq!(link.attribute("ToPart"), Some("3"));
        return;
    };
    assert_eq!(
        link.attribute("ToCell").unwrap(),
        format!("Connections.X{}", ix + 1)
    );
    assert_eq!(link.attribute("ToPart").unwrap(), (100 + ix).to_string());
    let shape = |id: u64| {
        doc.descendants()
            .find(|n| n.has_tag_name("Shape") && n.attribute("ID") == Some(id.to_string().as_str()))
            .unwrap()
    };
    let section = shape(target)
        .children()
        .find(|n| n.attribute("N") == Some("Connection"))
        .unwrap();
    let row = section
        .children()
        .find(|n| n.attribute("IX") == Some(ix.to_string().as_str()))
        .unwrap();
    for (key, value) in [("X", x), ("Y", y)] {
        let cell = row
            .children()
            .find(|n| n.attribute("N") == Some(key))
            .unwrap();
        assert_eq!(cell.attribute("V").unwrap().parse::<f32>().unwrap(), value);
        let tip = shape(edge)
            .children()
            .find(|n| n.attribute("N") == Some(format!("{end}{key}").as_str()))
            .unwrap();
        assert!(
            tip.attribute("F")
                .unwrap()
                .contains(&format!("Sheet.{target}!Connections.X{}", ix + 1))
        );
    }
}

#[test]
fn static_ports_keep_their_row_even_at_the_center_and_follow_a_move() {
    // Use a different order from both the compass and the edges.
    let ports = [
        (1., 0., Port::South),
        (0., 1., Port::West),
        (1., 2., Port::North),
        (2., 1., Port::East),
        (1., 1., Port::Center),
        (
            0.5,
            1.5,
            Port::Fraction(0.25f32.to_bits(), 0.25f32.to_bits()),
        ),
    ];
    let mut rows = String::from("<Section N='Connection'>");
    for (ix, (x, y, _)) in ports.iter().enumerate() {
        rows += &format!("<Row IX='{ix}'><Cell N='X' V='{x}'/><Cell N='Y' V='{y}'/></Row>");
    }
    let mut shapes = boxes(&(rows + "</Section>"));
    let mut links = String::new();
    for (i, ix) in [3, 0, 5, 2, 1, 4].into_iter().enumerate() {
        let id = i + 3;
        let (x, y, _) = ports[ix];
        shapes += &connector(
            &format!("ID='{id}'"),
            &[(1. + f64::from(x), 4. + f64::from(y)), (8., 5.)],
            "",
        );
        links += &format!(
            "<Connect FromSheet='{id}' FromCell='BeginX' FromPart='9' ToSheet='1' ToCell='Connections.X{}' ToPart='{}'/><Connect FromSheet='{id}' FromCell='EndX' FromPart='12' ToSheet='2' ToCell='PinX' ToPart='3'/>",
            ix + 1,
            100 + ix
        );
    }
    let mut session = live(&drawing(&shapes, &links));
    for _ in 0..2 {
        let bytes = session.write_vsdx(None).unwrap();
        let xml = page_xml(&bytes);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let page = &session.pages()[0];
        for (edge, ix) in page.edges.iter().zip([3, 0, 5, 2, 1, 4]) {
            let (x, y, _) = ports[ix];
            check_link(
                &doc,
                edge.id,
                "Begin",
                page.nodes[0].id,
                Some((ix as u32, x, y)),
            );
            check_link(&doc, edge.id, "End", page.nodes[1].id, None);
        }
        session = live(&bytes);
        session
            .move_node(0, session.pages()[0].nodes[0].id, 24., -12.)
            .unwrap();
        let page = &session.pages()[0];
        assert_eq!(page.edges.len(), 6);
        for (edge, ix) in page.edges.iter().zip([3, 0, 5, 2, 1, 4]) {
            let port = ports[ix].2;
            assert_eq!(edge.from_node, Some((page.nodes[0].id, port)));
            assert_eq!(edge.to_node, Some((page.nodes[1].id, Port::Floating)));
            assert_eq!(
                session.resolve_edge_points(0, edge.id).unwrap()[0],
                port.anchor_on_node(&page.nodes[0])
            );
        }
    }
}

#[test]
fn manual_elbows_and_new_static_ports_survive_two_saves() {
    let line = connector(
        "ID='3'",
        &[(3., 5.), (4., 5.), (4., 7.), (6., 7.), (6., 5.), (7., 5.)],
        "",
    );
    let mut session = live(&drawing(&(boxes("") + &line), ""));
    let page = &session.pages()[0];
    session
        .add_edge(
            0,
            (page.nodes[0].id, Port::East),
            (page.nodes[1].id, Port::West),
            false,
            "",
        )
        .unwrap();
    for _ in 0..2 {
        let bytes = session.write_vsdx(None).unwrap();
        let xml = page_xml(&bytes);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let page = &session.pages()[0];
        check_link(
            &doc,
            page.edges[1].id,
            "Begin",
            page.nodes[0].id,
            Some((0, 2., 1.)),
        );
        check_link(
            &doc,
            page.edges[1].id,
            "End",
            page.nodes[1].id,
            Some((0, 0., 1.)),
        );
        session = live(&bytes);
        let edge = &session.pages()[0].edges[0];
        assert!(edge.orthogonal);
        assert_eq!(
            edge.waypoints,
            [(384., 480.), (384., 288.), (576., 288.), (576., 480.)]
        );
    }
}

fn nurbs(args: &str) -> DiagramSession {
    let route = outline(
        0,
        &[("NoFill", "1")],
        &[
            ("MoveTo", &["0", "0"]),
            ("NURBSTo", &["4", "0", "0", "1", "0", "1", args]),
        ],
    );
    let line = shape(
        "ID='3'",
        (5., 5.),
        (4., 0.),
        &format!(
            "<Cell N='BeginX' V='3'/><Cell N='BeginY' V='5'/><Cell N='EndX' V='7'/><Cell N='EndY' V='5'/>{route}"
        ),
    );
    live(&drawing(&line, ""))
}

#[test]
fn quadratic_nurbs_stays_an_editable_curve_without_accumulating_samples() {
    let mut session = nurbs("NURBS(1,2,1,1,2,3,0,1)");
    for _ in 0..2 {
        let bytes = session.write_vsdx(None).unwrap();
        let xml = page_xml(&bytes);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let rows: Vec<_> = doc.descendants().filter_map(|n| n.attribute("T")).collect();
        assert_eq!(rows, ["MoveTo", "NURBSTo"]);
        let e = doc
            .descendants()
            .find(|n| n.attribute("N") == Some("E"))
            .unwrap();
        assert_eq!(e.attribute("V"), Some("NURBS(1,2,1,1,2,3,0,1)"));
        assert_eq!(e.attribute("F"), e.attribute("V"));
        session = live(&bytes);
        let edge = &session.pages()[0].edges[0];
        assert!(edge.curved);
        assert_eq!(edge.waypoints, [(480., 192.)]);
        let points = session.resolve_edge_points(0, edge.id).unwrap();
        assert_eq!(points[points.len() / 2], (480., 336.));
    }
}

#[test]
fn excessive_degree_keeps_the_weighted_quadratic() {
    // Losing the rational weight would turn the midpoint into y=336.
    let mut session = nurbs("NURBS(1,3,1,1,2,3,0,0.5)");
    for _ in 0..2 {
        let edge = &session.pages()[0].edges[0];
        let points = session.resolve_edge_points(0, edge.id).unwrap();
        assert_eq!(points[points.len() / 2], (480., 384.));
        let bytes = session.write_vsdx(None).unwrap();
        let xml = page_xml(&bytes);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let row = doc
            .descendants()
            .find(|n| n.attribute("T") == Some("NURBSTo"))
            .unwrap();
        let e = row
            .children()
            .find(|n| n.attribute("N") == Some("E"))
            .unwrap();
        assert_eq!(e.attribute("F"), Some("NURBS(1,2,1,1,2,3,0,0.5)"));
        session = live(&bytes);
    }
}

#[test]
fn spline_without_an_inner_control_is_exported_as_a_line() {
    let session = nurbs("NURBS(1,1,1,1)");
    let bytes = session.write_vsdx(None).unwrap();
    let xml = page_xml(&bytes);
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let rows: Vec<_> = doc.descendants().filter_map(|n| n.attribute("T")).collect();
    assert_eq!(rows, ["MoveTo", "LineTo"]);
    assert!(!xml.contains("NURBS("));
    let reopened = live(&bytes);
    let edge = &reopened.pages()[0].edges[0];
    assert!(!edge.curved);
    assert_eq!(
        reopened.resolve_edge_points(0, edge.id).unwrap(),
        [(288., 480.), (672., 480.)]
    );
}

#[test]
fn moved_static_end_keeps_the_visible_right_angles() {
    let rows = "<Section N='Connection'><Row IX='0'><Cell N='X' V='2'/><Cell N='Y' V='1'/></Row><Row IX='1'><Cell N='X' V='0'/><Cell N='Y' V='1'/></Row></Section>";
    let line = connector(
        "ID='3'",
        &[(3., 5.), (4., 5.), (4., 7.), (6., 7.), (6., 5.), (7., 5.)],
        "",
    );
    let links = "<Connect FromSheet='3' FromCell='BeginX' ToSheet='1' ToCell='Connections.X1' ToPart='100'/><Connect FromSheet='3' FromCell='EndX' ToSheet='2' ToCell='Connections.X2' ToPart='101'/>";
    for moved in [0, 1] {
        let mut session = live(&drawing(&(boxes(rows) + &line), links));
        session
            .move_node(0, session.pages()[0].nodes[moved].id, 0., 48.)
            .unwrap();
        let edge = &session.pages()[0].edges[0];
        let expected = session.resolve_edge_points(0, edge.id).unwrap();
        assert!(
            expected
                .windows(2)
                .all(|s| s[0].0 == s[1].0 || s[0].1 == s[1].1)
        );
        for _ in 0..2 {
            session = live(&session.write_vsdx(None).unwrap());
            let edge = &session.pages()[0].edges[0];
            assert_eq!(edge.waypoints, expected[1..expected.len() - 1]);
            assert!(edge.orthogonal);
            assert_eq!(session.resolve_edge_points(0, edge.id).unwrap(), expected);
        }
    }
}

#[test]
fn fractional_shape_position_keeps_the_exact_side_midpoint() {
    let body = outline(0, &[], BOX)
        + "<Section N='Connection'><Row IX='0'><Cell N='X' V='2'/><Cell N='Y' V='0.65'/></Row></Section>";
    let target = shape("ID='1'", (2., 4.7), (2., 1.3), &body);
    let line = connector("ID='2'", &[(3., 4.7), (7., 4.7)], "");
    let links = "<Connect FromSheet='2' FromCell='BeginX' ToSheet='1' ToCell='Connections.X1' ToPart='100'/>";
    let mut session = live(&drawing_with_height(&(target + &line), links, 11));
    for _ in 0..2 {
        let page = &session.pages()[0];
        assert_eq!(
            page.edges[0].from_node,
            Some((page.nodes[0].id, Port::East))
        );
        let bytes = session.write_vsdx(None).unwrap();
        let xml = page_xml(&bytes);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let section = doc
            .descendants()
            .find(|n| n.attribute("N") == Some("Connection"))
            .unwrap();
        let y = section
            .descendants()
            .find(|n| n.attribute("N") == Some("Y"))
            .unwrap();
        assert_eq!(y.attribute("F"), Some("Height*0.5"));
        session = live(&bytes);
    }
}

#[test]
fn automatic_curve_uses_the_rotated_terminal_direction() {
    let mut session = live(&drawing(&boxes(""), ""));
    let nodes = &session.pages()[0].nodes;
    let (a, b) = (nodes[0].id, nodes[1].id);
    session.rotate_node(0, a, 90.).unwrap();
    let id = session
        .insert_edge(0, 0, (a, Port::East), (b, Port::South), (false, true), "")
        .unwrap();
    let before = session.resolve_edge_points(0, id).unwrap();
    let reopened = live(&session.write_vsdx(None).unwrap());
    let edge = &reopened.pages()[0].edges[0];
    assert!(edge.curved);
    let after = reopened.resolve_edge_points(0, edge.id).unwrap();
    let (x, y) = before[before.len() / 2];
    let (u, v) = after[after.len() / 2];
    assert!(y > before[0].1 && (x - u).hypot(y - v) < 0.01);
}

#[test]
fn patched_page_keeps_source_ids_and_prunes_detached_glue() {
    let line = connector(
        "ID='90' LineStyle='7'",
        &[(3., 5.), (4., 5.), (4., 7.), (6., 7.), (6., 5.), (7., 5.)],
        "",
    );
    let source = drawing(
        &(boxes("") + &line),
        "<Connect FromSheet='90' FromCell='EndX' ToSheet='2' ToCell='PinX' ToPart='3'/>",
    );
    let mut session = live(&source);
    let page = &session.pages()[0];
    let (a, b) = (page.nodes[0].id, page.nodes[1].id);
    session
        .add_edge(0, (a, Port::East), (b, Port::Center), false, "")
        .unwrap();
    let saved = session.write_vsdx(Some(&source)).unwrap();
    let xml = page_xml(&saved);
    assert!(xml.contains(&line));
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let added = doc
        .descendants()
        .find(|n| n.has_tag_name("Connect") && n.attribute("ToSheet") == Some("1"))
        .unwrap()
        .attribute("FromSheet")
        .unwrap()
        .parse()
        .unwrap();
    check_link(&doc, added, "Begin", 1, Some((0, 2., 1.)));
    check_link(&doc, added, "End", 2, None);
    session.delete_node(0, b).unwrap();
    let xml = page_xml(&session.write_vsdx(Some(&source)).unwrap());
    let doc = roxmltree::Document::parse(&xml).unwrap();
    assert!(
        !doc.descendants()
            .any(|n| n.attribute("ToSheet") == Some("2"))
    );
    assert!(xml.contains("LineStyle='7'"));
}

#[test]
fn edited_spline_in_original_package_keeps_formula_and_shape_identity() {
    let base = nurbs("NURBS(1,2,1,1,2,3,0,1)").write_vsdx(None).unwrap();
    let xml = page_xml(&base).replace("<Shape ID=", "<Shape NameU='Curve' ID=");
    let source = drawing(
        xml.split_once("<Shapes>")
            .unwrap()
            .1
            .split_once("</Shapes>")
            .unwrap()
            .0,
        "",
    );
    let mut session = live(&source);
    let id = session.pages()[0].edges[0].id;
    session.move_edge(0, id, 24., 24.).unwrap();
    let saved = session.write_vsdx(Some(&source)).unwrap();
    let xml = page_xml(&saved);
    assert!(xml.contains("NameU='Curve'") && xml.contains("F=\"NURBS("));
    assert!(live(&saved).pages()[0].edges[0].curved);
}
