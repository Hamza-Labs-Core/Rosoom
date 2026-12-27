// SPDX-License-Identifier: MPL-2.0
//! Slint UI integration, keyboard, accessibility, RTL, and reduced-motion tests
//! for moving connectors & step playback (#117), sheet data & reports (#118),
//! and Flowchart/BPMN rule checking (#124).
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use rosoom_core::edit::{Cell, DiagramSession};
use rosoom_slint::{EditorWindow, Gesture, SheetRuleRow, Tokens, editor};
use slint::{
    ComponentHandle, LogicalSize, Model, SharedString,
    platform::{Key, WindowEvent},
};
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

fn temp_path(tag: &str, ext: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("rosoom-p3-{tag}-{}-{n}.{ext}", std::process::id()))
}

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

struct Hand(EditorWindow);

impl Hand {
    fn with_xml(rtl: bool, xml: &str) -> Self {
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let path = temp_path("open", "drawio");
        std::fs::write(&path, xml).unwrap();
        let ui = editor(Some(&path)).unwrap();
        let _ = std::fs::remove_file(&path);
        if ui.get_rtl() != rtl {
            ui.invoke_toggle_language();
        }
        ui.global::<Tokens>().set_reduced_motion(false);
        ui.show().unwrap();
        // Tall enough that lower Inspector controls inside `scroller := Flickable`
        // stay within the Flickable viewport when the test backend walks accessibility.
        ui.window().set_size(LogicalSize::new(1360.0, 2400.0));
        ui.invoke_focus_editor();
        let hand = Self(ui);
        wait(5);
        hand.draw();
        hand
    }

    fn draw(&self) {
        let _ = ElementHandle::find_by_accessible_label(&self.0, "__layout__").count();
    }

    fn send(&self, event: WindowEvent) {
        self.0.window().dispatch_event(event);
    }

    fn with_mods(&self, mods: &[Key], key: impl Into<SharedString>) {
        let text = key.into();
        for m in mods {
            self.send(WindowEvent::KeyPressed { text: (*m).into() });
        }
        self.send(WindowEvent::KeyPressed { text: text.clone() });
        self.send(WindowEvent::KeyReleased { text });
        for m in mods.iter().rev() {
            self.send(WindowEvent::KeyReleased { text: (*m).into() });
        }
        wait(5);
        self.draw();
        wait(5);
    }

    fn key(&self, key: impl Into<SharedString>) {
        self.with_mods(&[], key);
    }

    fn click_page(&self, x: f32, y: f32) {
        self.0.invoke_pointer(Gesture::Down, x, y, false);
        self.0.invoke_pointer(Gesture::Up, x, y, false);
        wait(5);
        self.draw();
        wait(5);
    }

    fn press_button(&self, label: &str) {
        self.draw();
        let btn = ElementHandle::find_by_accessible_label(&self.0, label)
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .filter(|e| e.size().width > 0.0)
            .last()
            .unwrap_or_else(|| panic!("missing accessible button {label:?}"));
        btn.invoke_accessible_default_action();
        wait(5);
        self.draw();
        wait(5);
    }

    fn frame_bytes(&self) -> Vec<u8> {
        self.0
            .get_tiles()
            .iter()
            .flat_map(|t| t.art.to_rgba8_premultiplied().unwrap().as_bytes().to_vec())
            .collect()
    }

    fn export_to(&self, ext: &str) -> Vec<u8> {
        let path = temp_path("export", ext);
        self.0
            .invoke_write_file(path.to_str().unwrap().into(), true);
        if !self.0.get_save_warning().is_empty() {
            let confirm = if self.0.get_rtl() {
                "الاستبدال على أي حال"
            } else {
                "Replace anyway"
            };
            self.press_button(confirm);
        }
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        bytes
    }
}

#[test]
fn flow_animation_and_step_playback_respect_rtl_and_reduced_motion() {
    let ltr_xml = r##"<mxfile><diagram id="p" name="Flow"><mxGraphModel pageWidth="900" pageHeight="500"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="n1" value="Receive" style="rounded=1;html=0;" vertex="1" parent="1"><mxGeometry x="60" y="160" width="140" height="60" as="geometry"/></mxCell>
<mxCell id="n2" value="Review" style="rounded=1;html=0;" vertex="1" parent="1"><mxGeometry x="340" y="160" width="140" height="60" as="geometry"/></mxCell>
<mxCell id="n3" value="Approve" style="rounded=1;html=0;" vertex="1" parent="1"><mxGeometry x="620" y="160" width="140" height="60" as="geometry"/></mxCell>
<mxCell id="e1" value="" style="html=0;strokeWidth=3;" edge="1" parent="1" source="n1" target="n2"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="e2" value="" style="html=0;strokeWidth=3;" edge="1" parent="1" source="n2" target="n3"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>"##;

    let hand = Hand::with_xml(false, ltr_xml);
    // Select first connector at midpoint (270, 190) and enable flowAnimation via Inspector button.
    hand.click_page(270.0, 190.0);
    assert!(hand.0.get_selection().edge);
    assert!(!hand.0.get_selection().flow_animated);
    hand.press_button("Flow animation");
    assert!(hand.0.get_selection().flow_animated);
    assert!(hand.0.get_has_flow_animation());

    // When reduced-motion is false, timer ticks advance the connector dash phase on screen.
    let before_anim = hand.frame_bytes();
    for _ in 0..3 {
        wait(70);
    }
    let after_anim = hand.frame_bytes();
    assert_ne!(
        before_anim, after_anim,
        "moving connector dashes should animate when reduced-motion is false"
    );

    // When OS reduced-motion is enabled, connector dashes remain static across ticks.
    hand.0.global::<Tokens>().set_reduced_motion(true);
    hand.0.invoke_refresh_view();
    wait(10);
    let still_before = hand.frame_bytes();
    wait(240);
    hand.0.invoke_tick_flow();
    let still_after = hand.frame_bytes();
    assert_eq!(
        still_before, still_after,
        "connector dashes must not animate when reduced-motion is enabled"
    );

    // Step-by-step playback via F5 in LTR: RightArrow = Next, LeftArrow = Previous.
    hand.key(Key::F5);
    assert!(hand.0.get_steps_open());
    assert!(!hand.0.get_step_rtl());
    assert_eq!(hand.0.get_step_count(), 3);
    assert_eq!(hand.0.get_step_index(), 0);
    assert!(hand.0.get_step_status().contains("Step 1 of 3"));
    assert!(hand.0.get_step_status().contains("Receive"));

    let step1_pixels = hand.frame_bytes();
    hand.key(Key::RightArrow);
    assert_eq!(hand.0.get_step_index(), 1);
    assert!(hand.0.get_step_status().contains("Step 2 of 3"));
    assert!(hand.0.get_step_status().contains("Review"));
    assert_ne!(step1_pixels, hand.frame_bytes());

    hand.key(Key::LeftArrow);
    assert_eq!(hand.0.get_step_index(), 0);
    hand.press_button("Next step");
    assert_eq!(hand.0.get_step_index(), 1);
    hand.key(Key::Escape);
    assert!(!hand.0.get_steps_open());

    // Assign explicit step number on shape `n3` via Inspector and verify SVG + GIF + draw.io exports.
    hand.click_page(690.0, 190.0);
    assert!(hand.0.get_selection().node);
    hand.press_button("Assign or increase step number");
    assert_eq!(hand.0.get_selection().step_number, 1);

    let svg = String::from_utf8(hand.export_to("svg")).unwrap();
    assert!(svg.contains("@keyframes rosoom-flow"));
    assert!(svg.contains("prefers-reduced-motion: reduce"));

    let gif = hand.export_to("gif");
    assert!(gif.starts_with(b"GIF89a"));
    assert!(gif.len() > 256);

    let saved = DiagramSession::from_drawio(&hand.export_to("drawio")).unwrap();
    assert!(saved.pages()[0].has_flow_animation());
    let approve_id = saved.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "Approve")
        .unwrap()
        .id;
    assert_eq!(saved.cell_step(0, Cell::Shape(approve_id)), Some(1));

    // Arabic RTL diagram: rightmost shape is Step 1, LeftArrow advances right-to-left!
    let rtl_xml = r##"<mxfile><diagram id="ar" name="سير العمل"><mxGraphModel pageWidth="900" pageHeight="500"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="a1" value="استلام الطلب" style="rounded=1;html=0;" vertex="1" parent="1"><mxGeometry x="620" y="160" width="160" height="60" as="geometry"/></mxCell>
<mxCell id="a2" value="مراجعة" style="rounded=1;html=0;" vertex="1" parent="1"><mxGeometry x="360" y="160" width="160" height="60" as="geometry"/></mxCell>
<mxCell id="a3" value="اعتماد" style="rounded=1;html=0;" vertex="1" parent="1"><mxGeometry x="100" y="160" width="160" height="60" as="geometry"/></mxCell>
<mxCell id="ae1" value="" style="html=0;" edge="1" parent="1" source="a1" target="a2"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="ae2" value="" style="html=0;" edge="1" parent="1" source="a2" target="a3"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>"##;

    let ar_hand = Hand::with_xml(true, rtl_xml);
    ar_hand.key(Key::F5);
    assert!(ar_hand.0.get_steps_open());
    assert!(ar_hand.0.get_step_rtl());
    assert!(ar_hand.0.get_step_status().contains("الخطوة 1 من 3"));
    assert!(ar_hand.0.get_step_status().contains("استلام الطلب"));

    // In RTL mode, LeftArrow moves right-to-left to the NEXT step ("مراجعة").
    ar_hand.key(Key::LeftArrow);
    assert_eq!(ar_hand.0.get_step_index(), 1);
    assert!(ar_hand.0.get_step_status().contains("مراجعة"));

    // RightArrow moves back to the PREVIOUS step ("استلام الطلب").
    ar_hand.key(Key::RightArrow);
    assert_eq!(ar_hand.0.get_step_index(), 0);
    ar_hand.press_button("الخطوة التالية");
    assert_eq!(ar_hand.0.get_step_index(), 1);
    ar_hand.press_button("إنهاء العرض");
    assert!(!ar_hand.0.get_steps_open());
}

#[test]
fn sheet_data_linking_explicit_refresh_rtl_databars_legend_and_reports() {
    let ar_xml = r##"<mxfile><diagram id="p" name="خوادم"><mxGraphModel pageWidth="900" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<object label="خادم-1" host="srv-1" id="s1"><mxCell style="rounded=1;html=0;fillColor=#FFFFFF;strokeColor=#334155;" vertex="1" parent="1"><mxGeometry x="480" y="120" width="200" height="80" as="geometry"/></mxCell></object>
<object label="خادم-2" host="srv-2" id="s2"><mxCell style="rounded=1;html=0;fillColor=#FFFFFF;strokeColor=#334155;" vertex="1" parent="1"><mxGeometry x="160" y="120" width="200" height="80" as="geometry"/></mxCell></object>
</root></mxGraphModel></diagram></mxfile>"##;

    let hand = Hand::with_xml(true, ar_xml);
    hand.with_mods(&[Key::Control, Key::Shift], "M");
    assert!(hand.0.get_sheet_open() && hand.0.get_asking());
    assert!(
        ElementHandle::find_by_accessible_label(&hand.0, "بيانات من جدول والتقارير")
            .any(|e| e.accessible_role() == Some(AccessibleRole::Groupbox))
    );

    hand.0.set_sheet_shape_key("host".into());
    hand.0.set_sheet_column_key("المعرف".into());
    hand.0.set_sheet_show_legend(true);

    // Add colour rule on الحالة == نشط and RTL data-bar rule on الحمل (0..100).
    hand.0.set_sheet_draft(SheetRuleRow {
        column: "الحالة".into(),
        condition: 0,
        value: "نشط".into(),
        upper: Default::default(),
        graphic: 0,
        fill: "#DCFCE7".into(),
        stroke: "#15803D".into(),
        template: Default::default(),
        min_val: "0".into(),
        max_val: "100".into(),
        badge: 0,
        label: "نشط".into(),
        summary: Default::default(),
    });
    assert!(hand.0.invoke_sheet_rule_action(0, 0));

    hand.0.set_sheet_draft(SheetRuleRow {
        column: "الحمل".into(),
        condition: 6,
        value: Default::default(),
        upper: Default::default(),
        graphic: 2,
        fill: "#0EA5E9".into(),
        stroke: Default::default(),
        template: Default::default(),
        min_val: "0".into(),
        max_val: "100".into(),
        badge: 0,
        label: "نسبة الحمل".into(),
        summary: Default::default(),
    });
    assert!(hand.0.invoke_sheet_rule_action(0, 0));
    assert_eq!(hand.0.get_sheet_rules().row_count(), 2);

    let csv_path = temp_path("servers", "csv");
    std::fs::write(
        &csv_path,
        "المعرف,الحالة,الحمل\nsrv-1,نشط,50\nsrv-2,متوقف,25\n",
    )
    .unwrap();
    assert!(
        hand.0
            .invoke_sheet_link_file(csv_path.to_str().unwrap().into())
    );
    assert!(hand.0.get_sheet_can_refresh());

    let after_first = DiagramSession::from_drawio(&hand.export_to("drawio")).unwrap();
    let s1 = after_first.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "خادم-1")
        .unwrap();
    assert_eq!(s1.fill, Some([0xDC, 0xFC, 0xE7, 255]));

    // Verify RTL data bar on `s1` (`rosoomGraphic="bar"`, 50% of inner width) is anchored at the RIGHT side of `s1`!
    let bar = after_first.pages()[0]
        .nodes
        .iter()
        .find(|n| {
            n.group_id == Some(s1.id)
                && after_first.cell_data(0, n.id).is_some_and(|d| {
                    d.entries
                        .iter()
                        .any(|(k, v)| k == "rosoomGraphic" && v == "bar")
                })
        })
        .expect("data bar child node on s1");
    let left_gap = bar.bounds.x - s1.bounds.x;
    let right_gap = (s1.bounds.x + s1.bounds.w) - (bar.bounds.x + bar.bounds.w);
    assert!(
        right_gap < 20.0 && left_gap > 80.0,
        "RTL data bar must grow from the right edge (left_gap={left_gap}, right_gap={right_gap})"
    );
    // On-page Legend card exists.
    assert!(
        after_first.pages()[0]
            .nodes
            .iter()
            .any(|n| n.label.contains("نشط") && n.id != s1.id)
    );

    // Modify CSV on disk: must NOT auto-refresh until user explicitly clicks "تحديث من الجدول"!
    std::fs::write(
        &csv_path,
        "المعرف,الحالة,الحمل\nsrv-1,نشط,90\nsrv-2,نشط,80\n",
    )
    .unwrap();
    wait(1000);
    let before_explicit = DiagramSession::from_drawio(&hand.export_to("drawio")).unwrap();
    let s2_before = before_explicit.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "خادم-2")
        .unwrap();
    assert_eq!(
        s2_before.fill,
        Some([0xFF, 0xFF, 0xFF, 255]),
        "sheet data must never auto-refresh without explicit user action"
    );

    hand.press_button("تحديث من الجدول");
    let after_refresh = DiagramSession::from_drawio(&hand.export_to("drawio")).unwrap();
    let s2_after = after_refresh.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "خادم-2")
        .unwrap();
    assert_eq!(s2_after.fill, Some([0xDC, 0xFC, 0xE7, 255]));
    let _ = std::fs::remove_file(&csv_path);

    // Export CSV and XLSX Shape Data Reports and verify content + privacy of saved `.drawio` and `.vsdx`.
    let report_csv = temp_path("report", "csv");
    let report_xlsx = temp_path("report", "xlsx");
    assert!(
        hand.0
            .invoke_sheet_export_report(report_csv.to_str().unwrap().into(), false)
    );
    assert!(
        hand.0
            .invoke_sheet_export_report(report_xlsx.to_str().unwrap().into(), true)
    );
    let csv_text = std::fs::read_to_string(&report_csv).unwrap();
    let xlsx_bytes = std::fs::read(&report_xlsx).unwrap();
    let _ = std::fs::remove_file(&report_csv);
    let _ = std::fs::remove_file(&report_xlsx);
    assert!(csv_text.contains("التسمية") && csv_text.contains("خادم-1") && csv_text.contains("90"));
    let parsed_xlsx = rosoom_core::edit::parse_sheet_table(&xlsx_bytes, true).unwrap();
    assert!(parsed_xlsx.rows.len() >= 2);

    let drawio_xml = String::from_utf8(hand.export_to("drawio")).unwrap();
    assert!(
        !drawio_xml.contains("servers") && !drawio_xml.contains(".csv"),
        "local sheet file path must never be persisted in .drawio"
    );

    let vsdx_bytes = hand.export_to("vsdx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(vsdx_bytes)).unwrap();
    let mut page_xml = String::new();
    archive
        .by_name("visio/pages/page1.xml")
        .unwrap()
        .read_to_string(&mut page_xml)
        .unwrap();
    assert!(page_xml.contains(r#"Section N="Property""#));
    assert!(!page_xml.contains("rosoomDataGraphics"));

    hand.key(Key::Escape);
    assert!(!hand.0.get_sheet_open());
}

#[test]
fn rule_checker_keyboard_navigation_bilingual_labels_and_persistent_ignores() {
    let invalid_xml = r##"<mxfile><diagram id="p" name="Process"><mxGraphModel pageWidth="1000" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="start1" value="Start" style="shape=mxgraph.bpmn.event;perimeter=ellipsePerimeter;symbol=general;outline=standard;html=0;" vertex="1" parent="1"><mxGeometry x="80" y="180" width="50" height="50" as="geometry"/></mxCell>
<mxCell id="orphan" value="" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="80" y="40" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="gw" value="Approved?" style="rhombus;html=0;" vertex="1" parent="1"><mxGeometry x="260" y="165" width="100" height="80" as="geometry"/></mxCell>
<mxCell id="end1" value="End" style="shape=mxgraph.bpmn.event;perimeter=ellipsePerimeter;symbol=general;outline=end;html=0;" vertex="1" parent="1"><mxGeometry x="500" y="180" width="50" height="50" as="geometry"/></mxCell>
<mxCell id="after1" value="Extra" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="620" y="175" width="110" height="60" as="geometry"/></mxCell>
<mxCell id="e_bad_start" value="" style="html=0;" edge="1" parent="1" source="orphan" target="start1"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="e_start_gw" value="" style="html=0;" edge="1" parent="1" source="start1" target="gw"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="e_gw_end" value="" style="html=0;" edge="1" parent="1" source="gw" target="end1"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="e_after" value="" style="html=0;" edge="1" parent="1" source="end1" target="after1"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="e_loose" value="" style="html=0;" edge="1" parent="1" source="after1"><mxGeometry relative="1" as="geometry"><mxPoint x="790" y="205" as="targetPoint"/></mxGeometry></mxCell>
</root></mxGraphModel></diagram></mxfile>"##;

    let hand = Hand::with_xml(false, invalid_xml);
    hand.with_mods(&[Key::Control], Key::F9);
    assert!(hand.0.get_rules_open() && hand.0.get_asking());
    let initial_count = hand.0.get_rules_rows().row_count();
    assert!(
        initial_count >= 5,
        "expected >= 5 rule findings, got {initial_count}"
    );
    assert!(hand.0.get_rules_summary().contains("Issues found:"));
    assert!(
        ElementHandle::find_by_accessible_label(&hand.0, "Rule findings")
            .any(|e| e.accessible_role() == Some(AccessibleRole::List))
    );

    let codes: Vec<String> = hand
        .0
        .get_rules_rows()
        .iter()
        .map(|r| r.rule_code.to_string())
        .collect();
    for expected in [
        "loose-connector",
        "start-incoming",
        "end-outgoing",
        "gateway-branches",
        "unlabelled-shape",
    ] {
        assert!(
            codes.iter().any(|c| c == expected),
            "missing expected rule code {expected:?} in {codes:?}"
        );
    }

    // Switch language to Arabic while open and verify live bilingual refresh.
    hand.0.invoke_toggle_language();
    wait(5);
    hand.draw();
    assert!(hand.0.get_rules_summary().contains("المخالفات المكتشفة:"));

    // Navigate with DownArrow and ignore a single finding, then ignore an entire rule.
    hand.key(Key::DownArrow);
    assert_eq!(hand.0.get_rules_row(), 1);
    hand.press_button("تجاهل هذا العنصر");
    let after_cell_ignore = hand.0.get_rules_rows().row_count();
    assert_eq!(after_cell_ignore, initial_count - 1);

    hand.press_button("تجاهل القاعدة");
    let after_rule_ignore = hand.0.get_rules_rows().row_count();
    assert!(after_rule_ignore < after_cell_ignore);
    assert_eq!(hand.0.get_rules_ignored_count(), 2);

    // Save `.drawio`, reopen in a fresh window, and verify ignored items & rules persisted!
    let saved_bytes = hand.export_to("drawio");
    let saved_str = std::str::from_utf8(&saved_bytes).unwrap();
    let reopened = Hand::with_xml(false, saved_str);
    reopened.with_mods(&[Key::Control], Key::F9);
    assert_eq!(reopened.0.get_rules_rows().row_count(), after_rule_ignore);
    assert_eq!(reopened.0.get_rules_ignored_count(), 2);

    // Restore ignored brings all ignored findings & rules back.
    reopened.press_button("Restore ignored");
    assert_eq!(reopened.0.get_rules_ignored_count(), 0);
    assert_eq!(reopened.0.get_rules_rows().row_count(), initial_count);

    // Press Return to jump to and select the highlighted finding and close the dialog.
    reopened.key(Key::Return);
    assert!(!reopened.0.get_rules_open());
    assert!(reopened.0.get_selection().node || reopened.0.get_selection().edge);
}
