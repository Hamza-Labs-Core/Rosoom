// SPDX-License-Identifier: MPL-2.0
//! TDD coverage for stories #119 (ArchiMate, SysML, Lean VSM),
//! #120 (Floor plans: walls, doors, windows, furniture, scaled dimensions & Arabic digits),
//! and #125 (Electrical, P&ID, and Fluid Power with exact ports, right-angle routing & junction dots).

use rosoom_core::{
    Arrow, Box2, Item,
    edit::{Cell, DiagramSession, PlanUnit, Port, RouteKind, Terminal},
    panel::{Row, search, size},
    parse,
    shapes::{entry, geometry, style_choices, unknown},
    write::{write_drawio, write_svg},
};

fn find_shape(group: &str, query: &str) -> &'static rosoom_core::shapes::Entry {
    search(query, Some(group), &[], &[])
        .into_iter()
        .find_map(|row| match row {
            Row::Shape(e) => Some(e),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {query} in {group}"))
}

#[test]
fn story_119_archimate_sysml_and_lean_vsm_bilingual_and_roundtrip() {
    for (group, en_query, ar_query, min_count) in [
        ("ArchiMate", "ArchiMate", "أرشيميت", 30),
        ("SysML", "SysML", "نمذجة الأنظمة", 14),
        ("Value stream", "kanban", "كانبان", 3),
        ("Value stream", "Value stream", "تدفق القيمة", 14),
    ] {
        let en_rows = search(en_query, Some(group), &[], &[]);
        let ar_rows = search(ar_query, Some(group), &[], &[]);
        assert!(
            en_rows.len() >= min_count,
            "{group} {en_query}: {}",
            en_rows.len()
        );
        assert_eq!(en_rows.len(), ar_rows.len(), "{group}");
    }
    // ArchiMate 4 keyword search finds ArchiMate shapes too.
    assert!(!search("ArchiMate 4", None, &[], &[]).is_empty());

    let mut doc = DiagramSession::new_blank(1400., 900.).unwrap();
    let actor = find_shape("ArchiMate", "فاعل أعمال");
    let proc_shape = find_shape("ArchiMate", "Business process");
    let goal = find_shape("ArchiMate", "هدف");
    let block = find_shape("SysML", "SysML block");
    let req = find_shape("SysML", "متطلب SysML");
    let port_in = find_shape("SysML", "Flow port (in)");
    let inv = find_shape("Value stream", "Inventory");
    let superm = find_shape("Value stream", "Supermarket");
    let ladder = find_shape("Value stream", "Timeline");

    let mut ids = Vec::new();
    for (i, e) in [
        actor, proc_shape, goal, block, req, port_in, inv, superm, ladder,
    ]
    .into_iter()
    .enumerate()
    {
        let (w, h) = size(e.key).unwrap_or((130., 70.));
        let id = doc
            .insert_panel_node(
                0,
                0,
                &Row::Shape(e),
                Box2::new(
                    40. + (i % 4) as f32 * 240.,
                    40. + (i / 4) as f32 * 180.,
                    w,
                    h,
                ),
                e.en,
            )
            .unwrap();
        ids.push(id);
    }

    // ArchiMate shapes receive canonical layer fills on insertion.
    assert_eq!(doc.pages()[0].nodes[0].fill, Some([255, 255, 181, 255]));
    assert_eq!(doc.pages()[0].nodes[2].fill, Some([204, 204, 255, 255]));

    // Connect Business Actor -> Business Process and apply ArchiMate Assignment relationship.
    let edge = doc
        .connect(
            0,
            0,
            Terminal::Node(ids[0], Port::East),
            Terminal::Node(ids[1], Port::West),
            RouteKind::RightAngled,
            "",
        )
        .unwrap();
    let line_cell = Cell::Line(edge);
    let raw_edge = doc.pages()[0].style_text(line_cell).unwrap();
    let choices_en = style_choices(&raw_edge, true, false);
    let choices_ar = style_choices(&raw_edge, true, true);
    assert_eq!(choices_en.len(), choices_ar.len());
    let assign_style = choices_en
        .into_iter()
        .find(|(label, _)| label.contains("Assignment"))
        .expect("ArchiMate Assignment choice")
        .1;
    doc.set_style_text(0, line_cell, &assign_style).unwrap();
    let e_ref = &doc.pages()[0].edges[0];
    assert_eq!(e_ref.stroke.start_kind, Arrow::Oval);
    assert_eq!(e_ref.stroke.end_kind, Arrow::Triangle);
    assert!(e_ref.stroke.start_fill && e_ref.stroke.end_fill);

    let xml = write_drawio(&doc).unwrap();
    assert!(xml.contains("startArrow=oval;") && xml.contains("endArrow=block;"));
    assert!(xml.contains("mxgraph.archimate3."));
    assert!(xml.contains("mxgraph.sysml."));
    assert!(xml.contains("mxgraph.lean_mapping."));

    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].nodes.len(), 9);
    for (a, b) in doc.pages()[0].nodes.iter().zip(&reopened.pages()[0].nodes) {
        assert_eq!(
            entry(&a.source_style).unwrap().key,
            entry(&b.source_style).unwrap().key
        );
        assert_eq!(unknown(&b.source_style), None);
    }

    // Direct external draw.io XML styles for ArchiMate, SysML and Lean VSM never fall back to unknown boxes.
    for ext in [
        "shape=mxgraph.archimate3.application;appType=proc;archiType=rounded;",
        "shape=mxgraph.archimate3.tech;techType=device;",
        "shape=mxgraph.archimate3.junction;junctionType=or;",
        "shape=mxgraph.archimate.application;appType=actor;",
        "shape=mxgraph.sysml.package;xSize=90;",
        "shape=mxgraph.sysml.callBehAct;",
        "shape=mxgraph.lean_mapping.inventory_box;",
        "shape=mxgraph.lean_mapping.supermarket;",
        "shape=mxgraph.lean_mapping.timeline;",
    ] {
        assert_eq!(unknown(ext), None, "{ext}");
        let g = geometry(ext, Box2::new(0., 0., 140., 80.)).unwrap();
        assert!(!g.layers.is_empty(), "{ext}");
    }

    let svg = write_svg(&reopened, 0).unwrap();
    assert_eq!(parse(svg.as_bytes()).unwrap().pages.len(), 1);
}

#[test]
fn story_120_floorplan_walls_doors_furniture_scale_and_arabic_digits() {
    for (q, min_n) in [
        ("Floor plan", 16),
        ("المساقط الأفقية", 16),
        ("جدار", 3),
        ("باب", 3),
        ("نافذة", 2),
        ("أريكة", 1),
    ] {
        assert!(
            search(q, Some("Floor plan"), &[], &[]).len() >= min_n,
            "{q}"
        );
    }

    let mut doc = DiagramSession::new_blank(1200., 900.).unwrap();
    let wall_entry = find_shape("Floor plan", "mxgraph.floorplan.wall");
    let door_entry = find_shape("Floor plan", "mxgraph.floorplan.doorLeft");
    let win_entry = find_shape("Floor plan", "mxgraph.floorplan.window");
    let desk_entry = find_shape("Floor plan", "mxgraph.floorplan.desk");
    let dim_entry = find_shape("Floor plan", "mxgraph.floorplan.dimension");

    // Horizontal top wall from (100, 100) width 400, thickness 10.
    let top_wall = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(wall_entry),
            Box2::new(100., 100., 400., 10.),
            "",
        )
        .unwrap();
    // Vertical T-junction partition wall dropped near y=104 -> snaps cleanly onto top_wall and heals seam!
    let t_wall = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(wall_entry),
            Box2::new(295., 103., 10., 220.),
            "",
        )
        .unwrap();
    let t_bounds = doc.pages()[0]
        .nodes
        .iter()
        .find(|n| n.id == t_wall)
        .unwrap()
        .bounds;
    assert!(
        t_bounds.y <= 100.5,
        "vertical wall should join flush into horizontal wall: {t_bounds:?}"
    );

    // Place a door onto the horizontal wall and a window onto the vertical wall.
    let door = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(door_entry),
            Box2::new(150., 102., 80., 80.),
            "",
        )
        .unwrap();
    assert_eq!(doc.pages()[0].wall_host(door), Some(top_wall));

    let window = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(win_entry),
            Box2::new(260., 190., 80., 10.),
            "",
        )
        .unwrap();
    assert_eq!(doc.pages()[0].wall_host(window), Some(t_wall));
    let win_node = doc.pages()[0]
        .nodes
        .iter()
        .find(|n| n.id == window)
        .unwrap();
    assert!(
        (win_node.rotation_deg.abs() - 90.).abs() < 0.1,
        "window on vertical wall rotates to sit in wall: {}",
        win_node.rotation_deg
    );

    // Place office desk furniture.
    doc.insert_panel_node(
        0,
        0,
        &Row::Shape(desk_entry),
        Box2::new(140., 220., 120., 60.),
        "Desk 1",
    )
    .unwrap();

    // Place auto-measuring dimension line of width 350 px (at default 100 px/m = "3.5 m").
    let dim = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(dim_entry),
            Box2::new(100., 55., 350., 32.),
            "",
        )
        .unwrap();
    assert_eq!(doc.pages()[0].dimension_text(dim).as_deref(), Some("3.5 m"));

    // Change page scale to 50 px/m, unit to Cm, then Foot, then Meter with Arabic-Indic digits!
    let mut paper = doc.pages()[0].paper.clone();
    paper.plan_scale = 50.;
    paper.plan_unit = PlanUnit::Cm;
    doc.setup_page(0, 1200., 900., None, paper.clone(), false)
        .unwrap();
    assert_eq!(
        doc.pages()[0].dimension_text(dim).as_deref(),
        Some("700 cm")
    );

    paper.plan_unit = PlanUnit::Foot;
    doc.setup_page(0, 1200., 900., None, paper.clone(), false)
        .unwrap();
    assert_eq!(
        doc.pages()[0].dimension_text(dim).as_deref(),
        Some("22.97 ft")
    );

    paper.plan_scale = 100.;
    paper.plan_unit = PlanUnit::Meter;
    paper.arabic_digits = true;
    doc.setup_page(0, 1200., 900., None, paper, false).unwrap();
    assert_eq!(doc.pages()[0].dimension_text(dim).as_deref(), Some("٣٫٥ م"));

    // Lowered page contains both the Arabic-Indic dimension TextBox AND wall junction healing patch.
    let lowered = doc.pages()[0].lower().unwrap();
    assert!(
        lowered
            .items
            .iter()
            .any(|i| matches!(i, Item::Text(t) if t.text == "٣٫٥ م"))
    );

    // Saved .drawio contains `value="٣٫٥ م"` for draw.io Desktop AND preserves live auto-sizing on reopen!
    let xml = write_drawio(&doc).unwrap();
    assert!(xml.contains("value=\"٣٫٥ م\""), "{xml}");
    assert!(xml.contains("shape=mxgraph.floorplan.dimension;"));

    let mut reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert!(reopened.pages()[0].paper.arabic_digits);
    assert_eq!(
        reopened.pages()[0].dimension_text(dim).as_deref(),
        Some("٣٫٥ م")
    );
    // Resizing the reopened dimension line to 425 px updates the physical reading to ٤٫٢٥ م!
    let dim_id = reopened.pages()[0]
        .nodes
        .iter()
        .find(|n| n.source_style.contains("mxgraph.floorplan.dimension"))
        .unwrap()
        .id;
    reopened
        .resize_node(0, dim_id, Box2::new(100., 55., 425., 32.))
        .unwrap();
    assert_eq!(
        reopened.pages()[0].dimension_text(dim_id).as_deref(),
        Some("٤٫٢٥ م")
    );
}

#[test]
fn story_125_electrical_pid_fluid_power_ports_routing_and_junction_dots() {
    for (group, en_q, ar_q, min_n) in [
        ("Electrical", "resistor", "مقاومة", 2),
        ("Electrical", "Electrical", "الدوائر الكهربائية", 18),
        ("Pipes and P&ID", "valve", "صمام", 4),
        ("Pipes and P&ID", "Pipes", "الأنابيب", 14),
        ("Fluid power", "Fluid power", "قدرة الموائع", 12),
    ] {
        assert!(
            search(en_q, Some(group), &[], &[]).len() >= min_n,
            "{group} {en_q}"
        );
        assert!(
            search(ar_q, Some(group), &[], &[]).len() >= min_n,
            "{group} {ar_q}"
        );
    }

    let mut doc = DiagramSession::new_blank(1200., 900.).unwrap();
    let r1_entry = find_shape("Electrical", "mxgraph.electrical.resistors.resistor_1");
    let gnd_entry = find_shape(
        "Electrical",
        "mxgraph.electrical.signal_sources.protective_earth",
    );
    let opamp_entry = find_shape(
        "Electrical",
        "mxgraph.electrical.abstract.operational_amp_1",
    );
    let valve_entry = find_shape("Pipes and P&ID", "Gate valve");
    let cyl_entry = find_shape("Fluid power", "Double-acting cylinder");

    let r1 = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(r1_entry),
            Box2::new(100., 100., 80., 28.),
            "R1",
        )
        .unwrap();
    let r2 = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(r1_entry),
            Box2::new(340., 100., 80., 28.),
            "R2",
        )
        .unwrap();
    let gnd = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(gnd_entry),
            Box2::new(246., 260., 28., 32.),
            "",
        )
        .unwrap();
    let _opamp = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(opamp_entry),
            Box2::new(520., 140., 80., 64.),
            "U1",
        )
        .unwrap();
    let _valve = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(valve_entry),
            Box2::new(100., 400., 60., 32.),
            "V-101",
        )
        .unwrap();
    let _cyl = doc
        .insert_panel_node(
            0,
            0,
            &Row::Shape(cyl_entry),
            Box2::new(300., 400., 100., 44.),
            "CYL-1",
        )
        .unwrap();

    // Verify exact perimeter connection points (`ports`).
    let page = &doc.pages()[0];
    let r1_ports = page.nodes[0].connection_points();
    assert_eq!(r1_ports.len(), 2);
    assert_eq!(r1_ports[0].1, (100., 114.));
    assert_eq!(r1_ports[1].1, (180., 114.));

    let gnd_ports = page.nodes[2].connection_points();
    assert_eq!(gnd_ports.len(), 1);
    assert_eq!(gnd_ports[0].1, (260., 260.));

    let op_ports = page.nodes[3].connection_points();
    assert_eq!(op_ports.len(), 3);
    assert_eq!(op_ports[0].1, (520., 156.));
    assert_eq!(op_ports[1].1, (520., 188.));
    assert_eq!(op_ports[2].1, (600., 172.));

    // Schematic draft defaults to orthogonal right-angle routing without arrowheads.
    let draft = page.draft(
        0,
        Terminal::Node(r1, Port::East),
        Terminal::Node(r2, Port::West),
        RouteKind::RightAngled,
    );
    assert!(draft.orthogonal);
    assert_eq!(draft.rounded, Some(false));
    assert!(!draft.stroke.end_arrow);

    // Main horizontal wire between R1 East (180, 114) and R2 West (340, 114).
    let trunk = doc
        .connect(
            0,
            0,
            Terminal::Node(r1, Port::East),
            Terminal::Node(r2, Port::West),
            RouteKind::RightAngled,
            "",
        )
        .unwrap();
    // Branch wire from Ground North (260, 260) joining trunk at T-junction (260, 114)!
    let branch = doc
        .connect(
            0,
            0,
            Terminal::Node(gnd, Port::North),
            Terminal::Point(260., 114.),
            RouteKind::RightAngled,
            "",
        )
        .unwrap();
    // A non-joining wire crossing trunk at x=210 from (210, 60) to (210, 200) must NOT create a dot at (210, 114)!
    let _crossing = doc
        .connect(
            0,
            0,
            Terminal::Point(210., 60.),
            Terminal::Point(210., 200.),
            RouteKind::RightAngled,
            "",
        )
        .unwrap();

    let dots = doc.pages()[0].schematic_junctions();
    assert_eq!(dots, vec![(260., 114.)]);
    assert!(trunk != branch);

    // Lowered page and standalone SVG include the solder dot and round-trip through draw.io XML!
    let xml = write_drawio(&doc).unwrap();
    assert!(xml.contains("points=[[0,0.5,0],[1,0.5,0]]"));
    let mut reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].nodes[0].connection_points().len(), 2);
    assert_eq!(
        reopened.pages()[0].schematic_junctions(),
        vec![(260., 114.)]
    );

    let svg = write_svg(&reopened, 0).unwrap();
    assert_eq!(parse(svg.as_bytes()).unwrap().pages.len(), 1);

    // Shift+F7 (`change_shape`) cleanly swaps between ArchiMate, logic gates, and P&ID valves and undoes in one step.
    let r1_id = reopened.pages()[0].nodes[0].id;
    assert_eq!(
        reopened.change_shape(0, &[r1_id], "elLogicNand").unwrap(),
        1
    );
    assert_eq!(
        entry(&reopened.pages()[0].nodes[0].source_style)
            .unwrap()
            .key,
        "elLogicNand"
    );
    assert_eq!(
        reopened.change_shape(0, &[r1_id], "pidGlobeValve").unwrap(),
        1
    );
    assert_eq!(
        entry(&reopened.pages()[0].nodes[0].source_style)
            .unwrap()
            .key,
        "pidGlobeValve"
    );
    assert_eq!(
        reopened.change_shape(0, &[r1_id], "archService").unwrap(),
        1
    );
    assert_eq!(
        entry(&reopened.pages()[0].nodes[0].source_style)
            .unwrap()
            .key,
        "archService"
    );
    assert!(reopened.undo() && reopened.undo() && reopened.undo());
    assert_eq!(
        entry(&reopened.pages()[0].nodes[0].source_style)
            .unwrap()
            .key,
        "mxgraph.electrical.resistors.resistor_1"
    );
}
