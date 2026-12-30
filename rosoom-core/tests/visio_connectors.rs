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
    let page = format!(
        "<PageContents><Shapes>{shapes}</Shapes><Connects>{links}</Connects></PageContents>"
    );
    vsdx::zip(&[
        ("visio/document.xml", b"<VisioDocument/>"),
        ("visio/pages/pages.xml", b"<Pages><Page ID='1'><PageSheet><Cell N='PageWidth' V='10'/><Cell N='PageHeight' V='10'/></PageSheet></Page></Pages>"),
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

#[test]
fn quadratic_nurbs_stays_an_editable_curve_without_accumulating_samples() {
    let route = outline(
        0,
        &[("NoFill", "1")],
        &[
            ("MoveTo", &["0", "0"]),
            (
                "NURBSTo",
                &["4", "0", "0", "1", "0", "1", "NURBS(1,2,1,1,2,3,0,1)"],
            ),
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
    let mut session = live(&drawing(&line, ""));
    for _ in 0..2 {
        let bytes = session.write_vsdx(None).unwrap();
        let xml = page_xml(&bytes);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let rows: Vec<_> = doc.descendants().filter_map(|n| n.attribute("T")).collect();
        assert_eq!(rows, ["MoveTo", "NURBSTo"]);
        session = live(&bytes);
        let edge = &session.pages()[0].edges[0];
        assert!(edge.curved);
        assert_eq!(edge.waypoints, [(480., 192.)]);
        let points = session.resolve_edge_points(0, edge.id).unwrap();
        assert_eq!(points[points.len() / 2], (480., 336.));
    }
}
