// SPDX-License-Identifier: MPL-2.0
//! Pixel-rendering verification for specialist shape libraries (#119, #120, #125).

use rosoom_core::{
    Box2,
    edit::{DiagramSession, PlanUnit, Port, RouteKind, Terminal},
    panel::{Row, search},
    parse,
    write::write_drawio,
};
use rosoom_render::{LocalText, render};

fn find_row(group: &str, query: &str) -> Row<'static> {
    search(query, Some(group), &[], &[])
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("missing {query} in {group}"))
}

#[test]
fn specialist_diagrams_render_visible_ink_and_round_trip_drawio_viewer() {
    let mut doc = DiagramSession::new_blank(900., 600.).unwrap();
    let mut paper = doc.pages()[0].paper.clone();
    paper.plan_scale = 100.;
    paper.plan_unit = PlanUnit::Meter;
    paper.arabic_digits = true;
    doc.setup_page(0, 900., 600., Some("#FFFFFF".into()), paper, false)
        .unwrap();

    // Story #119 shapes
    doc.insert_panel_node(
        0,
        0,
        &find_row("ArchiMate", "Business process"),
        Box2::new(30., 30., 140., 64.),
        "Order fulfilment",
    )
    .unwrap();
    doc.insert_panel_node(
        0,
        0,
        &find_row("SysML", "SysML requirement"),
        Box2::new(210., 30., 150., 76.),
        "REQ-01",
    )
    .unwrap();
    doc.insert_panel_node(
        0,
        0,
        &find_row("Value stream", "Supermarket"),
        Box2::new(400., 30., 90., 76.),
        "",
    )
    .unwrap();

    // Story #120 floor plan walls + dimension with Arabic-Indic digits
    doc.insert_panel_node(
        0,
        0,
        &find_row("Floor plan", "mxgraph.floorplan.wall"),
        Box2::new(40., 180., 300., 10.),
        "",
    )
    .unwrap();
    doc.insert_panel_node(
        0,
        0,
        &find_row("Floor plan", "mxgraph.floorplan.wall"),
        Box2::new(185., 180., 10., 140.),
        "",
    )
    .unwrap();
    doc.insert_panel_node(
        0,
        0,
        &find_row("Floor plan", "mxgraph.floorplan.dimension"),
        Box2::new(40., 140., 300., 30.),
        "",
    )
    .unwrap();

    // Story #125 circuit with T-junction solder dot
    let r1 = doc
        .insert_panel_node(
            0,
            0,
            &find_row("Electrical", "mxgraph.electrical.resistors.resistor_1"),
            Box2::new(40., 400., 80., 28.),
            "R1",
        )
        .unwrap();
    let r2 = doc
        .insert_panel_node(
            0,
            0,
            &find_row("Electrical", "mxgraph.electrical.resistors.resistor_1"),
            Box2::new(280., 400., 80., 28.),
            "R2",
        )
        .unwrap();
    let gnd = doc
        .insert_panel_node(
            0,
            0,
            &find_row(
                "Electrical",
                "mxgraph.electrical.signal_sources.protective_earth",
            ),
            Box2::new(186., 500., 28., 32.),
            "",
        )
        .unwrap();
    doc.connect(
        0,
        0,
        Terminal::Node(r1, Port::East),
        Terminal::Node(r2, Port::West),
        RouteKind::RightAngled,
        "",
    )
    .unwrap();
    doc.connect(
        0,
        0,
        Terminal::Node(gnd, Port::North),
        Terminal::Point(200., 414.),
        RouteKind::RightAngled,
        "",
    )
    .unwrap();

    let lowered = doc.pages()[0].lower().unwrap();
    let pix = render(&lowered, 900, 600, &LocalText).unwrap();
    assert!(pix.pixels().iter().any(|p| p.red() < 120));

    // Direct draw.io viewer path (`parse`) renders the saved XML cleanly too.
    let xml = write_drawio(&doc).unwrap();
    let parsed = parse(xml.as_bytes()).unwrap();
    assert_eq!(parsed.pages.len(), 1);
    let viewer_pix = render(&parsed.pages[0], 900, 600, &LocalText).unwrap();
    assert!(viewer_pix.pixels().iter().any(|p| p.red() < 120));
}
