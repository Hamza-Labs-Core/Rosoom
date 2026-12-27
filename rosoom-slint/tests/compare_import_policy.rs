// SPDX-License-Identifier: MPL-2.0
//! End-to-end Slint UI, keyboard, RTL, screen-reader, and round-trip tests for:
//! - Story #122: Non-destructive multi-page diagram comparison & canvas overlay
//! - Story #123: Offline importers (Excalidraw, GraphML, Gliffy, Lucidchart, Miro)
//! - Story #127: Plug-in & Visio VBA macro notice + lossless preservation

use i_slint_backend_testing::ElementHandle;
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Port},
    policy::ScriptNotice,
    write::write_drawio,
};
use rosoom_slint::{EditorWindow, editor, finish_painting};
use slint::{
    ComponentHandle, Model, PhysicalSize,
    platform::{Key, WindowEvent},
};
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

#[path = "support/vsdx.rs"]
mod vsdx;

include!("support/speak.rs");

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("rosoom-p3-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, content).unwrap();
        path
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
}

fn start(file: Option<&Path>, arabic: bool) -> EditorWindow {
    thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
    BACKEND.with(|()| ());
    speak(arabic);
    let ui = editor(file).unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    ui.show().unwrap();
    if ui.get_rtl() != arabic {
        ui.invoke_toggle_language();
    }
    wait();
    finish_painting(&ui);
    ui
}

fn tap_key(ui: &EditorWindow, key: impl Into<slint::SharedString>) {
    let text = key.into();
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    wait();
}

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for &(name, data) in entries {
            zw.start_file(name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }
    buf.into_inner()
}

#[test]
fn compare_versions_highlights_changes_navigates_across_pages_and_never_mutates_files() {
    let dir = Folder::new("compare-ui");

    // Baseline v1 on disk (2 pages)
    let mut v1 = DiagramSession::new_blank(1000.0, 700.0).unwrap();
    v1.rename_page(0, "Architecture").unwrap();
    let n1 = v1
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(80.0, 100.0, 160.0, 70.0),
            "Gateway",
        )
        .unwrap();
    let n2 = v1
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(340.0, 100.0, 150.0, 70.0),
            "Legacy Auth",
        )
        .unwrap();
    v1.add_edge(0, (n1, Port::East), (n2, Port::West), true, "HTTP")
        .unwrap();
    let p2 = v1.add_page("Storage", 1000.0, 700.0).unwrap();
    v1.add_node(
        p2,
        NodeKind::Cylinder,
        Box2::new(120.0, 140.0, 140.0, 80.0),
        "Primary DB",
    )
    .unwrap();
    let v1_bytes = write_drawio(&v1).unwrap().into_bytes();
    let v1_path = dir.file("v1.drawio", &v1_bytes);

    // Active v2 on disk: moved Gateway, deleted Legacy Auth, modified Storage DB + added Arabic cache
    let mut v2 = DiagramSession::from_drawio(&v1_bytes).unwrap();
    let g_id = v2.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "Gateway")
        .unwrap()
        .id;
    let l_id = v2.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "Legacy Auth")
        .unwrap()
        .id;
    v2.move_node(0, g_id, 60.0, 40.0).unwrap();
    v2.delete_node(0, l_id).unwrap();
    let db_id = v2.pages()[1]
        .nodes
        .iter()
        .find(|n| n.label == "Primary DB")
        .unwrap()
        .id;
    v2.set_node_label(1, db_id, "قاعدة البيانات الرئيسية", Some(true))
        .unwrap();
    v2.add_node(
        1,
        NodeKind::RoundedRect,
        Box2::new(420.0, 140.0, 160.0, 70.0),
        "ذاكرة مؤقتة",
    )
    .unwrap();
    let v2_bytes = write_drawio(&v2).unwrap().into_bytes();
    let v2_path = dir.file("v2.drawio", &v2_bytes);

    let ui = start(Some(&v2_path), false);
    assert!(!ui.get_compare_open());
    assert_eq!(ui.get_compare_boxes().row_count(), 0);

    // Compare active v2 against v1 on disk
    ui.invoke_compare_file(v1_path.to_string_lossy().as_ref().into());
    wait();
    assert!(ui.get_compare_open());
    let rows = ui.get_compare_rows();
    assert!(rows.row_count() >= 4, "expected multi-page diff rows");
    assert!(ui.get_compare_header().contains("v1.drawio"));
    assert!(
        ui.get_compare_boxes().row_count() >= 2,
        "page 1 canvas overlay must show moved and removed ghost highlights"
    );

    // Accessibility: screen-reader announcement is populated and list items expose accessible labels.
    let first_announcement = ui.get_compare_announcement().to_string();
    assert!(first_announcement.contains("1 of "), "{first_announcement}");
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &first_announcement)
            .next()
            .is_some(),
        "screen reader live region & list item must expose exact change summary"
    );

    // Keyboard DownArrow navigates through changes and jumps across pages to Storage (page 1)!
    let target_storage_row = (0..rows.row_count())
        .find(|&i| rows.row_data(i).unwrap().detail.contains("ذاكرة مؤقتة"))
        .expect("added Arabic node on page 2 must be in change list");
    for _ in 0..target_storage_row {
        tap_key(&ui, Key::DownArrow);
    }
    assert_eq!(ui.get_compare_row(), target_storage_row as i32);
    assert_eq!(
        ui.get_page(),
        1,
        "keyboard navigation must switch to page 2"
    );
    assert_eq!(ui.get_selection().label.as_str(), "ذاكرة مؤقتة");

    // Switch to Arabic (RTL): change list, header, and announcement update to Arabic!
    ui.invoke_toggle_language();
    wait();
    assert!(ui.get_rtl());
    assert!(ui.get_compare_header().contains("فرق"));
    assert!(ui.get_compare_announcement().contains("من"));

    // Escape closes Compare mode and clears canvas diff overlay.
    tap_key(&ui, Key::Escape);
    assert!(!ui.get_compare_open());
    assert_eq!(ui.get_compare_boxes().row_count(), 0);

    // Non-mutation guarantee: neither file on disk was modified and session is still clean!
    assert!(!ui.get_dirty());
    assert_eq!(fs::read(&v1_path).unwrap(), v1_bytes);
    assert_eq!(fs::read(&v2_path).unwrap(), v2_bytes);
}

#[test]
fn opens_all_five_foreign_formats_surfaces_bilingual_notices_and_saves_clean_drawio() {
    let dir = Folder::new("importers-ui");

    let excalidraw = dir.file(
        "arch.excalidraw",
        r##"{
          "type": "excalidraw",
          "elements": [
            { "id": "r1", "type": "rectangle", "x": -100, "y": -50, "width": 160, "height": 70, "roundness": { "type": 3 } },
            { "id": "t1", "type": "text", "x": -80, "y": -30, "width": 120, "height": 30, "text": "خدمة الدفع", "containerId": "r1" },
            { "id": "e1", "type": "embeddable", "x": 200, "y": 0, "width": 200, "height": 120 }
          ]
        }"##,
    );
    let graphml = dir.file(
        "flow.graphml",
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <graphml xmlns="http://graphml.graphdrawing.org/xmlns">
          <key id="d0" for="node" attr.name="label" attr.type="string"/>
          <graph id="G" edgedefault="directed">
            <node id="a"><data key="d0">Start</data></node>
            <node id="b"><data key="d0">النهاية</data></node>
            <edge source="a" target="b"/>
          </graph>
        </graphml>"#,
    );
    let gliffy = dir.file(
        "stage.gliffy",
        r##"{
          "contentType": "application/gliffy+json",
          "stage": {
            "width": 800, "height": 600,
            "objects": [
              { "id": 1, "uid": "com.gliffy.shape.flowchart.flowchart_v1.default.process", "x": 60, "y": 80, "width": 140, "height": 70,
                "graphic": { "type": "Shape", "Shape": { "fillColor": "#ffffff", "strokeColor": "#1e293b", "strokeWidth": 2 } },
                "children": [{ "id": 2, "graphic": { "type": "Text", "Text": { "html": "<p>Gliffy Node</p>" } } }]
              }
            ]
          }
        }"##,
    );
    let lucid_zip = make_zip(&[(
        "document.json",
        br#"{ "version": 1, "pages": [{ "id": "p1", "title": "Main", "shapes": [{ "id": "s1", "type": "process", "boundingBox": { "x": 40, "y": 50, "w": 140, "h": 60 }, "text": "Lucid Step" }], "lines": [] }] }"#,
    )]);
    let lucid = dir.file("doc.lucid", &lucid_zip);
    let rtb_zip = make_zip(&[(
        "board.json",
        r#"{ "type": "miro", "board": { "name": "Miro" }, "items": [{ "id": "m1", "type": "sticky_note", "data": { "content": "ملاحظة ميرو" }, "position": { "x": 200, "y": 150, "origin": "center" }, "geometry": { "width": 160, "height": 140 } }] }"#.as_bytes(),
    )]);
    let miro = dir.file("board.rtb", &rtb_zip);

    let ui = start(Some(&excalidraw), false);
    assert!(!ui.get_view_only());
    assert!(
        !ui.get_can_replace(),
        "imported file must not overwrite foreign source in place"
    );
    assert_eq!(ui.get_nodes(), 1);
    assert!(
        ui.get_unshown().contains("Excalidraw") && ui.get_unshown().contains("embed"),
        "EN unsupported widget notice must be shown: {}",
        ui.get_unshown()
    );
    assert!(
        ui.get_unshown_ar().contains("Excalidraw") && ui.get_unshown_ar().contains("غير مدعومة"),
        "AR unsupported widget notice must be shown: {}",
        ui.get_unshown_ar()
    );

    // Save imported Excalidraw diagram cleanly as `.drawio` and verify draw.io round-trip!
    let saved_drawio = dir.0.join("exported-from-excalidraw.drawio");
    ui.invoke_write_file(saved_drawio.to_string_lossy().as_ref().into(), false);
    wait();
    let reopened = DiagramSession::from_drawio(&fs::read(&saved_drawio).unwrap()).unwrap();
    assert_eq!(reopened.pages()[0].nodes[0].label, "خدمة الدفع");

    // Open remaining 4 formats directly in EditorWindow!
    for (path, expected_nodes) in [(&graphml, 2), (&gliffy, 1), (&lucid, 1), (&miro, 1)] {
        ui.invoke_open_file(path.to_string_lossy().as_ref().into());
        wait();
        finish_painting(&ui);
        assert!(!ui.get_view_only(), "failed editable open for {path:?}");
        assert_eq!(
            ui.get_nodes(),
            expected_nodes,
            "wrong node count for {path:?}"
        );
    }
}

#[test]
fn surfaces_accessible_bilingual_plugin_and_vba_macro_notices_and_preserves_bytes_on_save() {
    let dir = Folder::new("policy-ui");

    // 1. draw.io file requesting external plug-ins
    let plugin_xml = r#"<mxfile host="Electron" plugins="sql;replay" customPlugins="https://plugins.example.invalid/custom.js">
  <diagram id="p1" name="Page-1">
    <mxGraphModel pageWidth="800" pageHeight="600">
      <root>
        <mxCell id="0"/>
        <mxCell id="1" parent="0"/>
        <mxCell id="n1" value=" Safe Node " style="rounded=1;html=0;" vertex="1" parent="1">
          <mxGeometry x="80" y="80" width="160" height="70" as="geometry"/>
        </mxCell>
      </root>
    </mxGraphModel>
  </diagram>
</mxfile>"#;
    let plugin_file = dir.file("with-plugins.drawio", plugin_xml);

    let ui = start(Some(&plugin_file), false);
    let en_notice = ui.get_policy_notice().to_string();
    assert!(
        en_notice.contains("never run") && en_notice.contains("kept untouched"),
        "{en_notice}"
    );
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &en_notice)
            .next()
            .is_some(),
        "policy banner must be announced to screen readers"
    );

    // Switch to Arabic: banner switches live to Arabic RTL wording!
    ui.invoke_toggle_language();
    wait();
    let ar_notice = ui.get_policy_notice().to_string();
    assert!(
        ar_notice.contains("لا يشغّلها") && ar_notice.contains("تبقى كما هي"),
        "{ar_notice}"
    );

    // Dismiss via F6 -> Escape keyboard flow, then save an edit and verify plug-ins stay intact!
    tap_key(&ui, Key::F6);
    tap_key(&ui, Key::Escape);
    assert_eq!(ui.get_policy_notice().as_str(), "");

    let saved_copy = dir.0.join("resaved-plugins.drawio");
    ui.invoke_write_file(saved_copy.to_string_lossy().as_ref().into(), false);
    wait();
    let saved_str = fs::read_to_string(&saved_copy).unwrap();
    assert!(saved_str.contains(r#"plugins="sql;replay""#), "{saved_str}");
    assert!(
        saved_str.contains(r#"customPlugins="https://plugins.example.invalid/custom.js""#),
        "{saved_str}"
    );

    // 2. Macro-enabled Visio `.vsdm` package containing `visio/vbaProject.bin`
    let vba_payload = b"D0CF11E0-INERT-VBA-MACRO-STREAM-BYTES";
    let content_types = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/><Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.macroEnabled.main+xml"/><Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/><Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/></Types>"#;
    let root_rels = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/></Relationships>"#;
    let doc_xml = br#"<VisioDocument xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/>"#;
    let doc_rels = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/><Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>"#;
    let pages_xml = br#"<Pages xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><Page ID="1" Name="Sheet"><PageSheet><Cell N="PageWidth" V="8"/><Cell N="PageHeight" V="6"/></PageSheet><Rel r:id="rId1"/></Page></Pages>"#;
    let pages_rels = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/></Relationships>"#;
    let shape = vsdx::shape(
        "ID='1' Type='Shape'",
        (3.0, 4.0),
        (2.0, 1.0),
        &(vsdx::outline(0, &[], vsdx::BOX) + "<Text>Macro Box</Text>"),
    );
    let page1_xml = format!(
        r#"<PageContents xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><Shapes>{shape}</Shapes></PageContents>"#
    );
    let vsdm_bytes = vsdx::zip(&[
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("visio/document.xml", doc_xml),
        ("visio/_rels/document.xml.rels", doc_rels),
        ("visio/pages/pages.xml", pages_xml),
        ("visio/pages/_rels/pages.xml.rels", pages_rels),
        ("visio/pages/page1.xml", page1_xml.as_bytes()),
        ("visio/vbaProject.bin", vba_payload),
    ]);
    let vsdm_file = dir.file("macros.vsdm", &vsdm_bytes);

    ui.invoke_toggle_language(); // Back to EN
    ui.invoke_open_file(vsdm_file.to_string_lossy().as_ref().into());
    wait();
    finish_painting(&ui);
    assert!(
        !ui.get_view_only(),
        ".vsdm must open as editable Visio session"
    );
    let vba_notice = ui.get_policy_notice().to_string();
    assert!(
        vba_notice.contains("Visio VBA macros") && vba_notice.contains("never run"),
        "{vba_notice}"
    );

    let saved_vsdm = dir.0.join("resaved-macros.vsdm");
    ui.set_visio_approved(true);
    ui.invoke_write_file(saved_vsdm.to_string_lossy().as_ref().into(), false);
    wait();
    let saved_vsdm_bytes = fs::read(&saved_vsdm).unwrap();
    let roundtrip_notice = ScriptNotice::detect(&saved_vsdm_bytes, Some("vsdm"));
    assert!(
        roundtrip_notice.vba_macros,
        "saved .vsdm must retain vbaProject.bin"
    );
}
