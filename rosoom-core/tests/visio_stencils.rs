// SPDX-License-Identifier: MPL-2.0
//! Visio stencils (`.vssx`, `.vssm`) and templates (`.vstx`, `.vstm`),
//! including Arabic master names, `.vsdx` visual parity, and inert macro detection.
use rosoom_core::{
    Box2, Fill, Item, Part, VisioStencil, edit::DiagramSession, parse, read_visio_stencil,
    visio_has_macros, write::write_drawio,
};
use std::io::{Cursor, Write};

#[path = "support/vsdx.rs"]
mod vsdx;
use vsdx::{BOX, Drawing, cells, outline, relations, shape};

fn zip_parts(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(vec![]));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in parts {
        out.start_file(*name, options).unwrap();
        out.write_all(bytes).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn sample_stencil(with_macros: bool) -> Vec<u8> {
    let styles = "<VisioDocument><StyleSheets><StyleSheet ID='1' NameU='Brand'><Cell N='FillForegnd' V='#CFFAFE'/><Cell N='LineColor' V='#0E7490'/><Cell N='LineWeight' V='0.03125'/></StyleSheet></StyleSheets></VisioDocument>";
    let masters_xml = concat!(
        "<Masters xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>",
        "<Master ID='1' Name='بوابة الدفع' NameU='Payment Gateway' Prompt='يعالج البطاقات'><Rel r:id='rId1'/></Master>",
        "<Master ID='2' Name='خادم ومخزن' NameU='Server Group'><Rel r:id='rId2'/></Master>",
        "<Master ID='3' Name='مسار معتمد' NameU='Approved Flow'><Rel r:id='rId3'/></Master>",
        "<Master ID='4' Name='Hidden Helper' NameU='Helper' Hidden='1'><Rel r:id='rId4'/></Master>",
        "</Masters>",
    );
    let masters_rels = relations(&[
        ("rId1", "master1.xml"),
        ("rId2", "master2.xml"),
        ("rId3", "master3.xml"),
        ("rId4", "master4.xml"),
    ]);
    let diamond_rows: &[(&str, &[&str])] = &[
        ("MoveTo", &["1|Width*0.5", "0|Height*0"]),
        ("LineTo", &["2|Width*1", "0.5|Height*0.5"]),
        ("LineTo", &["1|Width*0.5", "1|Height*1"]),
        ("LineTo", &["0|Width*0", "0.5|Height*0.5"]),
        ("LineTo", &["1|Width*0.5", "0|Height*0"]),
    ];
    let master1 = format!(
        "<MasterContents><Shapes>{}</Shapes></MasterContents>",
        shape(
            "ID='5' Type='Shape' FillStyle='1' LineStyle='1'",
            (4.2, 6.8),
            (2., 1.),
            &format!("{}<Text>بوابة</Text>", outline(0, &[], diamond_rows)),
        )
    );
    let left_box = shape(
        "ID='11' Type='Shape' FillStyle='1'",
        (0.75, 0.75),
        (1., 1.),
        &outline(0, &[], BOX),
    );
    let right_box = shape(
        "ID='12' Type='Shape' FillStyle='1'",
        (2.25, 0.75),
        (1., 1.),
        &outline(0, &[], BOX),
    );
    let master2 = format!(
        "<MasterContents><Shapes>{}</Shapes></MasterContents>",
        shape(
            "ID='10' Type='Group'",
            (1.5, 0.75),
            (3., 1.5),
            &format!("<Shapes>{left_box}{right_box}</Shapes>"),
        )
    );
    let master3 = format!(
        "<MasterContents><Shapes><Shape ID='20' Type='Shape' LineStyle='1'>{}<Text>اعتماد</Text></Shape></Shapes></MasterContents>",
        cells(&[
            ("BeginX", "0"),
            ("BeginY", "0.5"),
            ("EndX", "2.5"),
            ("EndY", "0.5"),
            ("EndArrow", "5"),
        ])
    );
    let master4 = format!(
        "<MasterContents><Shapes>{}</Shapes></MasterContents>",
        shape(
            "ID='30' Type='Shape'",
            (1., 1.),
            (1., 1.),
            &outline(0, &[], BOX)
        )
    );

    let mut parts: Vec<(&str, &[u8])> = vec![
        ("visio/document.xml", styles.as_bytes()),
        ("visio/masters/masters.xml", masters_xml.as_bytes()),
        (
            "visio/masters/_rels/masters.xml.rels",
            masters_rels.as_bytes(),
        ),
        ("visio/masters/master1.xml", master1.as_bytes()),
        ("visio/masters/master2.xml", master2.as_bytes()),
        ("visio/masters/master3.xml", master3.as_bytes()),
        ("visio/masters/master4.xml", master4.as_bytes()),
    ];
    let content_types = "<Types><Override PartName='/visio/vbaProject.bin' ContentType='application/vnd.ms-office.vbaProject'/></Types>";
    let fake_vba: &[u8] = b"\xD0\xCF\x11\xE0UNEXECUTED_MACRO_PAYLOAD_DO_NOT_RUN\x00\xFF";
    if with_macros {
        parts.push(("[Content_Types].xml", content_types.as_bytes()));
        parts.push(("visio/vbaProject.bin", fake_vba));
    }
    zip_parts(&parts)
}

#[test]
fn vssx_and_vssm_open_with_arabic_names_bilingual_search_and_inert_macros() {
    let vssx = sample_stencil(false);
    assert!(!visio_has_macros(&vssx));
    let stencil: VisioStencil = read_visio_stencil("أشكال الشركة", &vssx).unwrap();
    assert!(!stencil.has_macros);
    assert_eq!(stencil.name, "أشكال الشركة");
    // Hidden='1' helper master is excluded.
    assert_eq!(stencil.masters.len(), 3);
    assert_eq!(stencil.masters[0].name, "بوابة الدفع");
    assert_eq!(stencil.masters[0].universal, "Payment Gateway");

    // Bilingual search: Arabic (with and without hamza/tashkeel/ta-marbuta), English universal name, prompt, and group name.
    assert_eq!(stencil.matches("بوابه"), vec![0]);
    assert_eq!(stencil.matches("Payment"), vec![0]);
    assert_eq!(stencil.matches("بطاقات"), vec![0]);
    assert_eq!(stencil.matches("Server"), vec![1]);
    assert_eq!(stencil.matches("خادم"), vec![1]);
    assert_eq!(stencil.matches("Approved"), vec![2]);
    assert_eq!(stencil.matches("الشركه"), vec![0, 1, 2]);

    // Macro-enabled .vssm detects macros without ever executing or failing on vbaProject.bin.
    let vssm = sample_stencil(true);
    assert!(visio_has_macros(&vssm));
    let macro_stencil = read_visio_stencil("Macro Stencil", &vssm).unwrap();
    assert!(macro_stencil.has_macros);
    assert_eq!(macro_stencil.masters.len(), 3);
}

#[test]
fn stencil_master_shapes_match_vsdx_drawing_fidelity_and_roundtrip_to_drawio() {
    let vssx = sample_stencil(false);
    let stencil = read_visio_stencil("Company", &vssx).unwrap();

    // Compare the stencil master's lowered geometry and paint with the exact same master instantiated in a .vsdx drawing.
    let diamond_rows: &[(&str, &[&str])] = &[
        ("MoveTo", &["1|Width*0.5", "0|Height*0"]),
        ("LineTo", &["2|Width*1", "0.5|Height*0.5"]),
        ("LineTo", &["1|Width*0.5", "1|Height*1"]),
        ("LineTo", &["0|Width*0", "0.5|Height*0.5"]),
        ("LineTo", &["1|Width*0.5", "0|Height*0"]),
    ];
    let master_body = shape(
        "ID='5' Type='Shape'",
        (4.2, 6.8),
        (2., 1.),
        &format!(
            "{}{}<Text>بوابة</Text>",
            cells(&[
                ("FillForegnd", "#CFFAFE"),
                ("LineColor", "#0E7490"),
                ("LineWeight", "0.03125"),
            ]),
            outline(0, &[], diamond_rows)
        ),
    );
    let drawing = Drawing::default()
        .page(
            "ID='0' Name='P1'",
            &cells(&[("PageWidth", "2"), ("PageHeight", "1")]),
            "<Shape ID='1' Type='Shape' Master='1'><Cell N='PinX' V='1'/><Cell N='PinY' V='0.5'/></Shape>",
        )
        .master(1, &master_body);
    let vsdx_doc = parse(&drawing.write()).unwrap();

    let stencil_page = &stencil.masters[0].page;
    let vsdx_page = &vsdx_doc.pages[0];
    assert_eq!((stencil_page.width, stencil_page.height), (192., 96.));
    assert_eq!((vsdx_page.width, vsdx_page.height), (192., 96.));

    let shape_fill = |items: &[Item]| {
        items.iter().find_map(|item| match item {
            Item::Shape(s) => Some((
                s.fill.clone(),
                s.stroke.as_ref().map(|l| (l.color, l.width)),
                s.path.points().to_vec(),
            )),
            _ => None,
        })
    };
    let (s_fill, s_stroke, s_pts) = shape_fill(&stencil_page.items).unwrap();
    let (v_fill, v_stroke, v_pts) = shape_fill(&vsdx_page.items).unwrap();
    assert_eq!(s_fill, Some(Fill::Solid([0xCF, 0xFA, 0xFE, 255])));
    assert_eq!(s_fill, v_fill);
    assert_eq!(s_stroke, v_stroke);
    assert_eq!(s_pts.len(), v_pts.len());
    for (a, b) in s_pts.iter().zip(&v_pts) {
        assert!(
            (a.x - b.x).abs() < 1e-2 && (a.y - b.y).abs() < 1e-2,
            "{a:?} vs {b:?}"
        );
    }

    // Round-trip through editable DiagramSession -> .drawio -> DiagramSession.
    let valid_png = tiny_skia::Pixmap::new(1, 1).unwrap().encode_png().unwrap();
    let master_session =
        DiagramSession::convert_visio(std::iter::once(stencil_page), true, |_, b| {
            Ok((b, valid_png.clone()))
        })
        .unwrap();
    let mut target = DiagramSession::new_blank(800., 600.).unwrap();
    let pasted = target
        .paste_page(0, 0, &master_session.pages()[0], 120., 80.)
        .unwrap();
    assert_eq!(pasted.len(), 1);
    let xml = write_drawio(&target).unwrap();
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(reopened.pages()[0].nodes.len(), 1);
    assert_eq!(reopened.pages()[0].nodes[0].label, "بوابة");
    assert_eq!(
        reopened.pages()[0].nodes[0].bounds,
        Box2::new(120., 80., 192., 96.)
    );

    // 1D connector master converts into an editable connector edge.
    let line_session =
        DiagramSession::convert_visio(std::iter::once(&stencil.masters[2].page), true, |_, b| {
            Ok((b, vec![]))
        })
        .unwrap();
    assert_eq!(line_session.pages()[0].edges.len(), 1);
}

#[test]
fn vstx_and_vstm_templates_including_blank_pages_parse_and_flag_macros() {
    // Blank .vstm template with pages.xml declaring an empty page (no page1.xml) and vbaProject.bin.
    let pages_xml = "<Pages><Page ID='0' Name='قالب فارغ'><PageSheet><Cell N='PageWidth' V='11'/><Cell N='PageHeight' V='8.5'/></PageSheet></Page></Pages>";
    let vstm = zip_parts(&[
        ("visio/document.xml", b"<VisioDocument/>"),
        ("visio/pages/pages.xml", pages_xml.as_bytes()),
        ("visio/vbaProject.bin", b"FAKE_VBA_STREAM"),
    ]);
    assert!(visio_has_macros(&vstm));
    let doc = parse(&vstm).unwrap();
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].name, "قالب فارغ");
    assert_eq!((doc.pages[0].width, doc.pages[0].height), (1056., 816.));
    assert!(doc.unshown.iter().any(|u| u.part == Part::Macros));
    let session =
        DiagramSession::convert_visio(doc.pages.iter(), true, |_, b| Ok((b, vec![]))).unwrap();
    assert_eq!(session.pages().len(), 1);
    assert_eq!(session.pages()[0].name, "قالب فارغ");
}

#[test]
fn cyclic_or_damaged_stencil_masters_do_not_loop_or_panic() {
    let masters_xml = concat!(
        "<Masters xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>",
        "<Master ID='1' Name='Cycle A'><Rel r:id='a'/></Master>",
        "<Master ID='2' Name='Cycle B'><Rel r:id='b'/></Master>",
        "<Master ID='3' Name='Missing Rel'><Rel r:id='missing'/></Master>",
        "</Masters>",
    );
    let rels = relations(&[("a", "master1.xml"), ("b", "master2.xml")]);
    let m1 = "<MasterContents><Shapes><Shape ID='1' Master='2'><Cell N='Width' V='2'/><Cell N='Height' V='1'/></Shape></Shapes></MasterContents>";
    let m2 = "<MasterContents><Shapes><Shape ID='1' Master='1'><Cell N='Width' V='2'/><Cell N='Height' V='1'/></Shape></Shapes></MasterContents>";
    let bytes = zip_parts(&[
        ("visio/masters/masters.xml", masters_xml.as_bytes()),
        ("visio/masters/_rels/masters.xml.rels", rels.as_bytes()),
        ("visio/masters/master1.xml", m1.as_bytes()),
        ("visio/masters/master2.xml", m2.as_bytes()),
    ]);
    // Cyclic and missing-rel masters are bounded cleanly without infinite recursion or panic.
    let result = read_visio_stencil("Adversarial", &bytes);
    if let Ok(stencil) = result {
        assert!(stencil.masters.len() <= 3);
    }
}
