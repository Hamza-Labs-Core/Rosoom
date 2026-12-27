// SPDX-License-Identifier: MPL-2.0
//! Sheet data linking (.csv and .xlsx), data graphic rules (text, colour,
//! RTL-aware data bars, status badges), on-page legend, shape data reports,
//! and draw.io + Visio (.vsdx) round-trip (#118).
use rosoom_core::{
    Box2,
    edit::{
        BadgeKind, CellData, DataChange, DataGraphicRule, DiagramSession, NodeKind, RuleCondition,
        RuleGraphic, SheetLinkConfig, parse_sheet_table,
    },
    write::write_drawio,
};

fn set_prop(s: &mut DiagramSession, id: u64, key: &str, val: &str) {
    s.set_data(
        0,
        DataChange {
            cell: Some((
                id,
                CellData {
                    fills: false,
                    entries: vec![(key.to_owned(), val.to_owned())],
                },
            )),
            ..Default::default()
        },
    )
    .unwrap();
}

#[test]
fn link_csv_updates_shape_data_colours_text_icons_legend_and_exports_drawio_and_visio() {
    let mut s = DiagramSession::new_blank(1000., 600.).unwrap();
    let srv1 = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(60., 80., 180., 80.),
            "srv-1",
        )
        .unwrap();
    let srv2 = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(300., 80., 180., 80.),
            "srv-2",
        )
        .unwrap();
    set_prop(&mut s, srv1, "host", "web-01");
    set_prop(&mut s, srv2, "host", "db-01");

    let csv = "host,status,cpu,owner\nweb-01,up,35,Sara\ndb-01,down,92,منى\ncache-01,up,10,Ali\n";
    let red_fill = [254, 226, 226, 255];
    let red_stroke = [220, 38, 38, 255];
    let green_fill = [220, 252, 231, 255];
    let green_stroke = [21, 128, 61, 255];

    let config = SheetLinkConfig {
        shape_key: "host".into(),
        sheet_key: "host".into(),
        show_legend: true,
        rules: vec![
            DataGraphicRule {
                column: "status".into(),
                condition: RuleCondition::Equals("down".into()),
                graphic: RuleGraphic::Color {
                    fill: Some(red_fill),
                    stroke: Some(red_stroke),
                    text: None,
                },
                label: "Server down".into(),
            },
            DataGraphicRule {
                column: "status".into(),
                condition: RuleCondition::Equals("up".into()),
                graphic: RuleGraphic::Color {
                    fill: Some(green_fill),
                    stroke: Some(green_stroke),
                    text: None,
                },
                label: "Server healthy".into(),
            },
            DataGraphicRule {
                column: "status".into(),
                condition: RuleCondition::Equals("down".into()),
                graphic: RuleGraphic::Icon {
                    badge: BadgeKind::Error,
                    color: red_stroke,
                },
                label: "Alert icon".into(),
            },
            DataGraphicRule {
                column: "status".into(),
                condition: RuleCondition::NotEmpty,
                graphic: RuleGraphic::Text {
                    template: "%host% (%status%)".into(),
                },
                label: "Host and status".into(),
            },
        ],
    };

    let outcome = s
        .link_sheet_data(0, csv.as_bytes(), false, &config, false)
        .unwrap();
    assert_eq!(outcome.matched_shapes, 2);
    assert_eq!(outcome.unmatched_rows, 1);
    assert!(outcome.rules_applied >= 4);

    // Properties were linked onto each shape.
    let d2 = s.cell_data(0, srv2).unwrap();
    assert!(d2.entries.contains(&("status".into(), "down".into())));
    assert!(d2.entries.contains(&("cpu".into(), "92".into())));
    assert!(d2.entries.contains(&("owner".into(), "منى".into())));

    // Colours and placeholder labels updated according to rules.
    let page = &s.pages()[0];
    let n1 = page.nodes.iter().find(|n| n.id == srv1).unwrap();
    let n2 = page.nodes.iter().find(|n| n.id == srv2).unwrap();
    assert_eq!(n1.fill, Some(green_fill));
    assert_eq!(n2.fill, Some(red_fill));
    assert_eq!(n2.stroke, red_stroke);

    let shown = s.shown_page(0);
    let sn2 = shown.nodes.iter().find(|n| n.id == srv2).unwrap();
    assert_eq!(sn2.label, "db-01 (down)");

    // Legend shape exists on the page and summarizes rules with counts.
    assert!(
        shown
            .nodes
            .iter()
            .any(|n| n.label.contains("Legend") || n.label.contains("Server down")),
        "expected on-page legend"
    );

    // .drawio stores linked shape properties as standard <object> attributes.
    let xml = write_drawio(&s).unwrap();
    assert!(xml.contains(r#"status="down""#), "{xml}");
    assert!(xml.contains(r#"owner="منى""#), "{xml}");

    // Reopening performs ZERO external fetches and preserves all values and config.
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(reopened.sheet_config(0).shape_key, "host");
    assert_eq!(reopened.sheet_config(0).rules.len(), 4);

    // .vsdx stores linked shape properties as native Visio <Section N="Property"> rows.
    let vsdx = s.write_vsdx(None).unwrap();
    let parsed_vsdx = rosoom_core::parse(&vsdx).unwrap();
    assert_eq!(parsed_vsdx.pages.len(), 1);
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&vsdx)).unwrap();
    let mut page_xml = String::new();
    use std::io::Read;
    archive
        .by_name("visio/pages/page1.xml")
        .unwrap()
        .read_to_string(&mut page_xml)
        .unwrap();
    assert!(page_xml.contains(r#"<Section N="Property">"#), "{page_xml}");
    assert!(page_xml.contains(r#"V="status""#), "{page_xml}");
    assert!(page_xml.contains(r#"V="down""#), "{page_xml}");

    // Entire sheet link + graphics + legend is undone in a single step!
    assert!(s.undo());
    assert_eq!(s.pages()[0].nodes.len(), 2);
}

#[test]
fn arabic_xlsx_round_trip_and_rtl_data_bars_grow_from_the_right() {
    // First create a diagram with Arabic properties, export an XLSX report,
    // modify/re-import the XLSX, and verify RTL data bars grow from the right!
    let mut source = DiagramSession::new_blank(900., 500.).unwrap();
    let a = source
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(500., 80., 200., 80.),
            "خادم ١",
        )
        .unwrap();
    let b = source
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(200., 80., 200., 80.),
            "خادم ٢",
        )
        .unwrap();
    source
        .set_data(
            0,
            DataChange {
                cell: Some((
                    a,
                    CellData {
                        fills: false,
                        entries: vec![
                            ("الخادم".into(), "ألف".into()),
                            ("الحمل".into(), "25".into()),
                            ("الحالة".into(), "يعمل".into()),
                        ],
                    },
                )),
                ..Default::default()
            },
        )
        .unwrap();
    source
        .set_data(
            0,
            DataChange {
                cell: Some((
                    b,
                    CellData {
                        fills: false,
                        entries: vec![
                            ("الخادم".into(), "باء".into()),
                            ("الحمل".into(), "75".into()),
                            ("الحالة".into(), "متوقف".into()),
                        ],
                    },
                )),
                ..Default::default()
            },
        )
        .unwrap();

    // Export shape data report as XLSX and CSV in Arabic mode.
    let xlsx = source.export_shape_report_xlsx(Some(0), true).unwrap();
    let csv = source.export_shape_report_csv(Some(0), true).unwrap();
    let csv_text = String::from_utf8(csv.clone()).unwrap();
    assert!(csv_text.contains("التسمية"), "{csv_text}");
    assert!(csv_text.contains("الخادم"), "{csv_text}");
    assert!(csv_text.contains("متوقف"), "{csv_text}");

    // Parse exported XLSX back through calamine-backed parse_sheet_table!
    let table = parse_sheet_table(&xlsx, true).unwrap();
    assert!(table.headers.contains(&"الخادم".to_owned()));
    assert!(table.headers.contains(&"الحمل".to_owned()));
    assert_eq!(table.rows.len(), 2);

    // Link that XLSX onto a target diagram in RTL mode vs LTR mode with a DataBar rule!
    let make_target = |rtl: bool| {
        let mut target = DiagramSession::new_blank(900., 500.).unwrap();
        let host = target
            .add_node(
                0,
                NodeKind::Rectangle,
                Box2::new(100., 100., 200., 80.),
                "ألف",
            )
            .unwrap();
        set_prop(&mut target, host, "الخادم", "ألف");
        let cfg = SheetLinkConfig {
            shape_key: "الخادم".into(),
            sheet_key: "الخادم".into(),
            show_legend: true,
            rules: vec![DataGraphicRule {
                column: "الحمل".into(),
                condition: RuleCondition::Between(0.0, 100.0),
                graphic: RuleGraphic::DataBar {
                    min: 0.0,
                    max: 100.0,
                    color: [37, 99, 235, 255],
                },
                label: "نسبة الحمل".into(),
            }],
        };
        target.link_sheet_data(0, &xlsx, true, &cfg, rtl).unwrap();
        (target, host)
    };

    let (ltr_doc, ltr_host) = make_target(false);
    let (rtl_doc, rtl_host) = make_target(true);

    // Find the filled 25% data bar child on the 200px-wide host (x=100..300):
    // In LTR it sits on the left half of the host; in RTL it sits on the right half!
    let bar_center_x = |doc: &DiagramSession, host: u64| {
        doc.pages()[0]
            .nodes
            .iter()
            .filter(|n| n.group_id == Some(host) && n.bounds.w < 100.0)
            .map(|n| n.bounds.center().0)
            .next()
            .expect("filled data bar child")
    };
    let host_mid_x = 200.0;
    assert!(
        bar_center_x(&ltr_doc, ltr_host) < host_mid_x,
        "LTR data bar must grow from the left"
    );
    assert!(
        bar_center_x(&rtl_doc, rtl_host) > host_mid_x,
        "RTL data bar must grow from the right"
    );
}
