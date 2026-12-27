// SPDX-License-Identifier: MPL-2.0
//! Tests for Story #127: draw.io plug-in & Visio VBA macro detection,
//! bilingual EN/AR notices, hostile-input safety, and lossless round-trip
//! preservation without ever executing scripts or macros.

use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::DeflateEncoder};
use rosoom_core::{
    edit::DiagramSession,
    parse,
    policy::{ScriptNotice, is_visio_extension, is_visio_macro_extension},
    write::write_drawio,
};
use std::io::{Cursor, Read, Write};

#[path = "support/vsdx.rs"]
mod vsdx;

#[test]
fn clean_diagrams_trigger_no_script_or_plugin_notice() {
    let clean_drawio = br#"<mxfile host="Rosoom"><diagram id="p1" name="Page-1"><mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n2" value="Safe Box" style="rounded=1;html=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;
    let notice = ScriptNotice::detect(clean_drawio, Some("drawio"));
    assert!(notice.is_empty(), "{notice:?}");
    assert_eq!(notice.message(false, false), "");
    assert_eq!(notice.message(true, false), "");

    let shape = vsdx::shape(
        "ID='1' Type='Shape'",
        (3.0, 3.0),
        (2.0, 1.0),
        &(vsdx::outline(0, &[], vsdx::BOX) + "<Text>Clean Visio</Text>"),
    );
    let clean_vsdx = vsdx::Drawing::default()
        .page(
            "ID='0' Name='Plan'",
            &vsdx::cells(&[("PageWidth", "8"), ("PageHeight", "6")]),
            &shape,
        )
        .write();
    let vsdx_notice = ScriptNotice::detect(&clean_vsdx, Some("vsdx"));
    assert!(vsdx_notice.is_empty(), "{vsdx_notice:?}");
}

#[test]
fn detects_drawio_plugins_scripts_and_preserves_them_untouched_on_save() {
    let xml = r#"<mxfile host="Electron" plugins="sql;replay" customPlugins="https://plugins.example.invalid/audit.js">
  <plugin url="https://plugins.example.invalid/extra.js"/>
  <diagram id="p1" name="Architecture" plugins="tags">
    <mxGraphModel pageWidth="900" pageHeight="600">
      <root>
        <mxCell id="0"/>
        <mxCell id="1" parent="0"/>
        <object id="a" label="API Gateway" link="javascript:window.runPlugin()">
          <mxCell style="rounded=1;html=0;" vertex="1" parent="1">
            <mxGeometry x="60" y="80" width="160" height="70" as="geometry"/>
          </mxCell>
        </object>
        <mxCell id="b" value="Database" style="rounded=1;html=0;" vertex="1" parent="1">
          <mxGeometry x="320" y="80" width="160" height="70" as="geometry"/>
        </mxCell>
      </root>
    </mxGraphModel>
  </diagram>
</mxfile>"#;

    let notice = ScriptNotice::detect(xml.as_bytes(), Some("drawio"));
    assert!(!notice.is_empty());
    assert_eq!(
        notice.plugins,
        vec![
            "sql",
            "replay",
            "https://plugins.example.invalid/audit.js",
            "https://plugins.example.invalid/extra.js",
            "tags",
        ]
    );
    assert_eq!(notice.scripts, 1);
    assert!(!notice.vba_macros);

    let en = notice.message(false, false);
    let ar = notice.message(true, false);
    assert!(
        en.contains("sql") && en.contains("kept untouched") && en.contains("never run"),
        "{en}"
    );
    assert!(
        ar.contains("sql") && ar.contains("تبقى كما هي") && ar.contains("لا يشغّلها رسوم"),
        "{ar}"
    );

    // Open in DiagramSession, edit node `b`, save back to .drawio, and verify
    // every plug-in attribute, <plugin> element, and untouched javascript: link stays intact!
    let mut session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let db_id = session.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "Database")
        .unwrap()
        .id;
    session
        .set_node_label(0, db_id, "قاعدة البيانات".into(), Some(true))
        .unwrap();
    session.move_node(0, db_id, 20.0, 15.0).unwrap();

    let saved = write_drawio(&session).unwrap();
    assert!(saved.contains(r#"plugins="sql;replay""#), "{saved}");
    assert!(
        saved.contains(r#"customPlugins="https://plugins.example.invalid/audit.js""#),
        "{saved}"
    );
    assert!(
        saved.contains(r#"<plugin url="https://plugins.example.invalid/extra.js"/>"#),
        "{saved}"
    );
    assert!(saved.contains(r#"plugins="tags""#), "{saved}");
    assert!(
        saved.contains(r#"link="javascript:window.runPlugin()""#),
        "{saved}"
    );
    assert!(saved.contains("قاعدة البيانات"), "{saved}");

    // Re-detecting on the saved file yields the exact same ScriptNotice!
    assert_eq!(
        ScriptNotice::detect(saved.as_bytes(), Some("drawio")),
        notice
    );
}

#[test]
fn detects_scripts_inside_compressed_drawio_diagrams_and_html_labels() {
    let inner = r#"<mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="x" value="&lt;div&gt;Hi&lt;script&gt;evil()&lt;/script&gt;&lt;/div&gt;" style="html=1;" vertex="1" parent="1"><mxGeometry x="20" y="20" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let encoded = percent_encoding::utf8_percent_encode(inner, percent_encoding::NON_ALPHANUMERIC)
        .to_string();
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(encoded.as_bytes()).unwrap();
    let compressed = STANDARD.encode(encoder.finish().unwrap());
    let wrapped =
        format!(r#"<mxfile><diagram id="d1" name="Compressed">{compressed}</diagram></mxfile>"#);

    let notice = ScriptNotice::detect(wrapped.as_bytes(), Some("drawio"));
    assert_eq!(notice.scripts, 1);
    assert!(notice.message(false, true).contains("never run in Rosoom"));
    assert!(notice.message(true, true).contains("لا يشغّلها رسوم"));
}

#[test]
fn detects_visio_vba_macros_and_preserves_vba_streams_untouched_on_roundtrip() {
    assert!(is_visio_extension("vsdx") && is_visio_extension("VSDM") && is_visio_extension("vstm"));
    assert!(is_visio_macro_extension("vsdm") && is_visio_macro_extension("VSSM"));
    assert!(!is_visio_macro_extension("vsdx"));

    // Build a realistic .vsdm package with macroEnabled ContentType + visio/vbaProject.bin + visio/vbaData.xml.
    let vba_binary: Vec<u8> = (0..=255u8).cycle().take(517).collect();
    let vba_data_xml = br#"<vbaData xmlns="http://schemas.microsoft.com/office/visio/2012/main"><module name="AutoOpen"/></vbaData>"#;
    let content_types = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/><Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.macroEnabled.main+xml"/><Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/><Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/><Override PartName="/visio/vbaData.xml" ContentType="application/vnd.ms-office.vbaData+xml"/></Types>"#;
    let root_rels = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/></Relationships>"#;
    let doc_xml = br#"<VisioDocument xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/>"#;
    let doc_rels = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/><Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>"#;
    let pages_xml = br#"<Pages xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><Page ID="1" Name="Macros"><PageSheet><Cell N="PageWidth" V="8"/><Cell N="PageHeight" V="6"/></PageSheet><Rel r:id="rId1"/></Page></Pages>"#;
    let pages_rels = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/></Relationships>"#;
    let shape = vsdx::shape(
        "ID='1' Type='Shape'",
        (3.0, 3.0),
        (2.0, 1.0),
        &(vsdx::outline(0, &[], vsdx::BOX) + "<Text>Macro Node</Text>"),
    );
    let page1_xml = format!(
        r#"<PageContents xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><Shapes>{shape}</Shapes></PageContents>"#
    );

    let vsdm = vsdx::zip(&[
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("visio/document.xml", doc_xml),
        ("visio/_rels/document.xml.rels", doc_rels),
        ("visio/pages/pages.xml", pages_xml),
        ("visio/pages/_rels/pages.xml.rels", pages_rels),
        ("visio/pages/page1.xml", page1_xml.as_bytes()),
        ("visio/vbaProject.bin", &vba_binary),
        ("visio/vbaData.xml", vba_data_xml),
    ]);

    // Detected both as .vsdm and even if renamed to .vsdx!
    let notice = ScriptNotice::detect(&vsdm, Some("vsdm"));
    assert!(notice.vba_macros);
    assert!(ScriptNotice::detect(&vsdm, Some("vsdx")).vba_macros);
    assert!(notice.message(false, false).contains("Visio VBA macros"));
    assert!(
        notice
            .message(true, false)
            .contains("وحدات ماكرو Visio VBA")
    );

    // Parse, convert to editable DiagramSession, edit the shape label, and write back!
    let parsed = parse(&vsdm).unwrap();
    let mut session =
        DiagramSession::convert_visio(parsed.pages.iter(), true, |_, b| Ok((b, Vec::new())))
            .unwrap();
    let nid = session.pages()[0].nodes[0].id;
    session
        .set_node_label(0, nid, "عقدة محدّثة".into(), Some(true))
        .unwrap();

    let saved = session.write_vsdx(Some(&vsdm)).unwrap();
    assert!(ScriptNotice::detect(&saved, Some("vsdm")).vba_macros);

    // Verify exact byte-for-byte preservation of vbaProject.bin, vbaData.xml, ContentType, and relationship!
    let mut archive = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
    let mut read_part = |name: &str| -> Vec<u8> {
        let mut entry = archive
            .by_name(name)
            .unwrap_or_else(|_| panic!("missing {name}"));
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        buf
    };
    assert_eq!(read_part("visio/vbaProject.bin"), vba_binary);
    assert_eq!(read_part("visio/vbaData.xml"), vba_data_xml);
    let saved_types = String::from_utf8(read_part("[Content_Types].xml")).unwrap();
    assert!(
        saved_types.contains("application/vnd.ms-visio.drawing.macroEnabled.main+xml"),
        "{saved_types}"
    );
    let saved_rels = String::from_utf8(read_part("visio/_rels/document.xml.rels")).unwrap();
    assert!(
        saved_rels.contains("http://schemas.microsoft.com/office/2006/relationships/vbaProject"),
        "{saved_rels}"
    );
}

#[test]
fn hostile_inputs_never_panic_script_detector() {
    for sample in [
        &b""[..],
        b"\x89PNG\r\n\x1a\ntruncated",
        b"PK\x03\x04corrupt-zip-header",
        b"\xff\xfe\xfdnot-utf8",
        b"<mxfile plugins=\"a;;b;\"><diagram>not-base64!!!</diagram></mxfile>",
        b"<svg content=\"&lt;mxfile plugins='sql'&gt;\"></svg>",
    ] {
        let _ = ScriptNotice::detect(sample, Some("vsdm"));
        let _ = ScriptNotice::detect(sample, None);
    }
}
