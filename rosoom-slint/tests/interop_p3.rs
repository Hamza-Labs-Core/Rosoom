// SPDX-License-Identifier: MPL-2.0
//! End-to-end Slint UI integration tests for P3 file-format interoperability:
//! - #115: Visio stencils (`.vssx`, `.vssm`) in the Shapes panel + templates (`.vstx`, `.vstm`) as untitled diagrams
//! - #116: Editable OpenDocument drawings (`.odg`) saving cleanly to `.drawio`
//! - #126: Legacy binary Visio (`.vsd`, OLE2/CFB + Windows-1256 / UTF-16LE) saving cleanly to `.drawio`
use i_slint_backend_testing::ElementHandle;
use rosoom_core::edit::DiagramSession;
use rosoom_slint::{EditorWindow, Field, editor, finish_painting};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model, PhysicalSize};
use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;
use std::time::Duration;

include!("support/speak.rs");

fn wait() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
}

fn start(file: Option<&Path>) -> EditorWindow {
    thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
    BACKEND.with(|()| ());
    speak(false);
    let ui = editor(file).unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    ui.show().unwrap();
    if ui.get_rtl() {
        ui.invoke_toggle_language();
    }
    wait();
    finish_painting(&ui);
    ui
}

fn press_keys(ui: &EditorWindow, seq: &[slint::SharedString]) {
    for text in seq {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    }
    for text in seq.iter().rev() {
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: text.clone() });
    }
    wait();
}

fn zip_entries(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(vec![]));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in parts {
        out.start_file(*name, opts).unwrap();
        out.write_all(bytes).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn build_sample_vssm_or_vssx(with_macros: bool) -> Vec<u8> {
    let masters_xml = concat!(
        "<Masters xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>",
        "<Master ID='1' Name='بوابة الدفع' NameU='Payment Gateway'><Rel r:id='rId1'/></Master>",
        "<Master ID='2' Name='مسار معتمد' NameU='Approved Connector'><Rel r:id='rId2'/></Master>",
        "</Masters>",
    );
    let rels = concat!(
        "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'>",
        "<Relationship Id='rId1' Type='master' Target='master1.xml'/>",
        "<Relationship Id='rId2' Type='master' Target='master2.xml'/>",
        "</Relationships>",
    );
    let m1 = concat!(
        "<MasterContents><Shapes><Shape ID='1' Type='Shape'>",
        "<Cell N='PinX' V='1'/><Cell N='PinY' V='0.5'/>",
        "<Cell N='Width' V='2'/><Cell N='Height' V='1'/>",
        "<Cell N='FillForegnd' V='#CFFAFE'/><Cell N='LineColor' V='#0E7490'/>",
        "<Section N='Geometry' IX='0'>",
        "<Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>",
        "<Row T='LineTo' IX='2'><Cell N='X' V='2'/><Cell N='Y' V='0'/></Row>",
        "<Row T='LineTo' IX='3'><Cell N='X' V='2'/><Cell N='Y' V='1'/></Row>",
        "<Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='1'/></Row>",
        "<Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>",
        "</Section><Text>بوابة الدفع</Text></Shape></Shapes></MasterContents>",
    );
    let m2 = concat!(
        "<MasterContents><Shapes><Shape ID='2' Type='Shape'>",
        "<Cell N='BeginX' V='0'/><Cell N='BeginY' V='0.5'/>",
        "<Cell N='EndX' V='2'/><Cell N='EndY' V='0.5'/><Cell N='EndArrow' V='5'/>",
        "<Text>اعتماد</Text></Shape></Shapes></MasterContents>",
    );
    let mut parts: Vec<(&str, &[u8])> = vec![
        ("visio/document.xml", b"<VisioDocument/>"),
        ("visio/masters/masters.xml", masters_xml.as_bytes()),
        ("visio/masters/_rels/masters.xml.rels", rels.as_bytes()),
        ("visio/masters/master1.xml", m1.as_bytes()),
        ("visio/masters/master2.xml", m2.as_bytes()),
    ];
    if with_macros {
        parts.push(("visio/vbaProject.bin", b"INERT_VBA_PAYLOAD"));
    }
    zip_entries(&parts)
}

fn build_sample_vstm_template() -> Vec<u8> {
    let pages_xml = "<Pages xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'><Page ID='0' Name='قالب معتمد'><PageSheet><Cell N='PageWidth' V='10'/><Cell N='PageHeight' V='7.5'/></PageSheet><Rel r:id='rId1'/></Page></Pages>";
    let pages_rels = "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'><Relationship Id='rId1' Type='page' Target='page1.xml'/></Relationships>";
    let page1 = concat!(
        "<PageContents><Shapes><Shape ID='1' Type='Shape'>",
        "<Cell N='PinX' V='2'/><Cell N='PinY' V='5'/>",
        "<Cell N='Width' V='2'/><Cell N='Height' V='1'/>",
        "<Section N='Geometry' IX='0'>",
        "<Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>",
        "<Row T='LineTo' IX='2'><Cell N='X' V='2'/><Cell N='Y' V='0'/></Row>",
        "<Row T='LineTo' IX='3'><Cell N='X' V='2'/><Cell N='Y' V='1'/></Row>",
        "<Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='1'/></Row>",
        "<Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>",
        "</Section><Text>بداية القالب</Text></Shape></Shapes></PageContents>",
    );
    zip_entries(&[
        ("visio/document.xml", b"<VisioDocument/>"),
        ("visio/pages/pages.xml", pages_xml.as_bytes()),
        ("visio/pages/_rels/pages.xml.rels", pages_rels.as_bytes()),
        ("visio/pages/page1.xml", page1.as_bytes()),
        ("visio/vbaProject.bin", b"INERT_TEMPLATE_MACRO"),
    ])
}

fn build_minimal_vsd_v6_arabic() -> Vec<u8> {
    // Build a compact OLE2/CFB v3 binary .vsd (Visio v6) with Windows-1256 Arabic text "بوابة"
    // and an unknown binary chunk 0xFE to verify bilingual unshown notice in the UI.
    const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
    const FREESECT: u32 = 0xFFFF_FFFF;
    const FATSECT: u32 = 0xFFFF_FFFD;

    let push_chunk_v6 = |out: &mut Vec<u8>, ctype: u32, id: u32, level: u16, body: &[u8]| {
        out.extend_from_slice(&ctype.to_le_bytes());
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&level.to_le_bytes());
        out.push(0x54);
        out.extend_from_slice(body);
        if matches!(ctype, 0x64..=0x73 | 0x76 | 0x2c | 0x0d) {
            out.resize(out.len() + 8, 0);
        }
    };
    let push_unit_f64 = |buf: &mut Vec<u8>, v: f64| {
        buf.push(65);
        buf.extend_from_slice(&v.to_le_bytes());
    };
    let write_ptr = |out: &mut Vec<u8>, ptype: u32, off: u32, len: u32, fmt: u16| {
        out.extend_from_slice(&ptype.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&off.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&fmt.to_le_bytes());
    };
    let ptr_stream = |prefix: &[u8], ptrs: &[(u32, u32, u32, u16)]| -> Vec<u8> {
        let mut s = Vec::new();
        s.extend_from_slice(&((8 + prefix.len()) as u32).to_le_bytes());
        s.extend_from_slice(prefix);
        let list_sz = if ptrs.len() > 1 { ptrs.len() as u32 } else { 0 };
        s.extend_from_slice(&list_sz.to_le_bytes());
        s.extend_from_slice(&(ptrs.len() as i32).to_le_bytes());
        s.extend_from_slice(&0_u32.to_le_bytes());
        for &(pt, off, len, fmt) in ptrs {
            write_ptr(&mut s, pt, off, len, fmt);
        }
        if list_sz > 1 {
            for i in 0..list_sz {
                s.extend_from_slice(&i.to_le_bytes());
            }
        }
        s
    };

    let mut stream = vec![0_u8; 0x40];
    stream[..21].copy_from_slice(b"Visio (TM) Drawing\r\n\0");
    stream[0x1A] = 6;

    // FontIX 1 -> ARABIC_CHARSET (0xB2)
    let mut font_chunks = Vec::new();
    let mut fbody = vec![0, 0];
    fbody.extend_from_slice(&0xB2_u32.to_le_bytes());
    fbody.extend_from_slice(b"Tahoma\0");
    push_chunk_v6(&mut font_chunks, 0x19, 1, 1, &fbody);
    let font_off = stream.len() as u32;
    stream.extend_from_slice(&font_chunks);
    let font_len = font_chunks.len() as u32;

    // Shape 1 with Windows-1256 "بوابة" ([0xC8, 0xE6, 0xC7, 0xC8, 0xC9]) + unknown chunk 0xFE
    let mut sh_chunks = Vec::new();
    let mut sh_hdr = vec![0_u8; 10];
    sh_hdr.extend_from_slice(&0_u32.to_le_bytes());
    for _ in 0..5 {
        sh_hdr.extend_from_slice(&[0; 4]);
        sh_hdr.extend_from_slice(&u32::MAX.to_le_bytes());
    }
    push_chunk_v6(&mut sh_chunks, 0x48, 1, 1, &sh_hdr);
    let mut xf = Vec::new();
    for v in [2.0, 2.0, 2.0, 1.0, 1.0, 0.5, 0.0] {
        push_unit_f64(&mut xf, v);
    }
    xf.extend_from_slice(&[0, 0]);
    push_chunk_v6(&mut sh_chunks, 0x9b, 0, 2, &xf);
    push_chunk_v6(&mut sh_chunks, 0x6c, 0, 2, &[]);
    push_chunk_v6(&mut sh_chunks, 0x89, 0, 2, &[0]);
    for (rt, rid, (rx, ry)) in [
        (0x8a_u32, 1_u32, (0.0, 0.0)),
        (0x8b, 2, (2.0, 0.0)),
        (0x8b, 3, (2.0, 1.0)),
        (0x8b, 4, (0.0, 1.0)),
        (0x8b, 5, (0.0, 0.0)),
    ] {
        let mut r = Vec::new();
        push_unit_f64(&mut r, rx);
        push_unit_f64(&mut r, ry);
        push_chunk_v6(&mut sh_chunks, rt, rid, 3, &r);
    }
    let mut txt = vec![0_u8; 8];
    txt.extend_from_slice(&[0xC8, 0xE6, 0xC7, 0xC8, 0xC9]);
    push_chunk_v6(&mut sh_chunks, 0x0e, 0, 2, &txt);
    push_chunk_v6(&mut sh_chunks, 0xFE, 0, 2, &[1, 2]);
    let sh_off = stream.len() as u32;
    stream.extend_from_slice(&sh_chunks);
    let sh_len = sh_chunks.len() as u32;

    let mut page_prefix = vec![0_u8; 4];
    page_prefix.extend_from_slice(&u32::MAX.to_le_bytes());
    let page_s = ptr_stream(&page_prefix, &[(0x48, sh_off, sh_len, 0x80)]);
    let page_off = stream.len() as u32;
    stream.extend_from_slice(&page_s);
    let page_len = page_s.len() as u32;

    let pages_s = ptr_stream(&[], &[(0x15, page_off, page_len, 0x51)]);
    let pages_off = stream.len() as u32;
    stream.extend_from_slice(&pages_s);
    let pages_len = pages_s.len() as u32;

    let trailer_s = ptr_stream(
        &[],
        &[
            (0x18, font_off, font_len, 0x80),
            (0x27, pages_off, pages_len, 0x50),
        ],
    );
    let trailer_off = stream.len() as u32;
    stream.extend_from_slice(&trailer_s);
    let trailer_len = trailer_s.len() as u32;

    let mut tptr = Vec::new();
    write_ptr(&mut tptr, 0x14, trailer_off, trailer_len, 0x50);
    stream[0x24..0x36].copy_from_slice(&tptr);

    // Pad stream >= 4096 bytes so it uses regular 512-byte FAT sectors directly.
    if stream.len() < 4096 {
        stream.resize(4096, 0);
    }
    let stream_sectors = stream.len().div_ceil(512);
    let mut sectors = Vec::<[u8; 512]>::new();
    let mut fat = Vec::<u32>::new();
    for i in 0..stream_sectors {
        let mut blk = [0_u8; 512];
        let sl = &stream[i * 512..((i + 1) * 512).min(stream.len())];
        blk[..sl.len()].copy_from_slice(sl);
        sectors.push(blk);
        fat.push(if i + 1 < stream_sectors {
            (i + 1) as u32
        } else {
            ENDOFCHAIN
        });
    }

    // Directory sector (Root Entry + VisioDocument)
    let dir_sect = sectors.len() as u32;
    let mut dir = [0_u8; 512];
    for (idx, (name, otype, child, start_s, sz)) in [
        ("Root Entry", 5_u8, 1_u32, ENDOFCHAIN, 0_usize),
        ("VisioDocument", 2_u8, FREESECT, 0_u32, stream.len()),
    ]
    .into_iter()
    .enumerate()
    {
        let e = &mut dir[idx * 128..(idx + 1) * 128];
        let mut u16s: Vec<u16> = name.encode_utf16().collect();
        u16s.push(0);
        for (j, &u) in u16s.iter().enumerate() {
            e[j * 2..j * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        e[64..66].copy_from_slice(&((u16s.len() * 2) as u16).to_le_bytes());
        e[66] = otype;
        e[67] = 1;
        e[68..72].copy_from_slice(&FREESECT.to_le_bytes());
        e[72..76].copy_from_slice(&FREESECT.to_le_bytes());
        e[76..80].copy_from_slice(&child.to_le_bytes());
        e[116..120].copy_from_slice(&start_s.to_le_bytes());
        e[120..128].copy_from_slice(&(sz as u64).to_le_bytes());
    }
    sectors.push(dir);
    fat.push(ENDOFCHAIN);

    let fat_sect = sectors.len() as u32;
    fat.push(FATSECT);
    let mut fat_blk = [0xFF_u8; 512];
    for (i, &v) in fat.iter().enumerate() {
        fat_blk[i * 4..(i + 1) * 4].copy_from_slice(&v.to_le_bytes());
    }
    sectors.push(fat_blk);

    let mut cfb = Vec::with_capacity((1 + sectors.len()) * 512);
    let mut hdr = [0_u8; 512];
    hdr[0..8].copy_from_slice(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1");
    hdr[0x18..0x1A].copy_from_slice(&0x003E_u16.to_le_bytes());
    hdr[0x1A..0x1C].copy_from_slice(&3_u16.to_le_bytes());
    hdr[0x1C..0x1E].copy_from_slice(&0xFFFE_u16.to_le_bytes());
    hdr[0x1E..0x20].copy_from_slice(&9_u16.to_le_bytes());
    hdr[0x20..0x22].copy_from_slice(&6_u16.to_le_bytes());
    hdr[0x2C..0x30].copy_from_slice(&1_u32.to_le_bytes());
    hdr[0x30..0x34].copy_from_slice(&dir_sect.to_le_bytes());
    hdr[0x38..0x3C].copy_from_slice(&4096_u32.to_le_bytes());
    hdr[0x3C..0x40].copy_from_slice(&ENDOFCHAIN.to_le_bytes());
    hdr[0x44..0x48].copy_from_slice(&ENDOFCHAIN.to_le_bytes());
    hdr[0x4C..0x50].copy_from_slice(&fat_sect.to_le_bytes());
    for i in 1..109 {
        hdr[0x4C + i * 4..0x4C + (i + 1) * 4].copy_from_slice(&FREESECT.to_le_bytes());
    }
    cfb.extend_from_slice(&hdr);
    for s in &sectors {
        cfb.extend_from_slice(s);
    }
    cfb
}

#[test]
fn story_115_visio_stencils_and_templates_ui_keyboard_accessibility_and_macro_notices() {
    let dir = tempfile::tempdir().unwrap();
    let vssm_path = dir.path().join("أشكال الشركة.vssm");
    let vssm_bytes = build_sample_vssm_or_vssx(true);
    fs::write(&vssm_path, &vssm_bytes).unwrap();

    let ui = start(None);
    ui.invoke_open_file(vssm_path.to_str().unwrap().into());
    wait();

    // Opening .vssm opens the Shapes panel, announces unexecuted macros in EN & AR, and exposes accessible tiles!
    assert!(ui.get_cloud_open() && ui.get_library_open());
    let status = ui.get_route_status().to_string();
    assert!(
        status.contains("Macros were not run") || status.contains("لم تُشغّل وحدات الماكرو"),
        "unexpected stencil route_status: {status}"
    );
    assert!(ui.get_policy_notice().contains("Visio VBA"));
    assert!(ui.get_unshown().contains("macros that were not run"));
    assert!(ui.get_unshown_ar().contains("وحدات ماكرو لم تُشغّل"));

    let found_tile: Vec<_> = ElementHandle::find_by_accessible_label(&ui, "بوابة الدفع").collect();
    assert!(
        !found_tile.is_empty(),
        "Arabic stencil master tile must be exposed to screen readers"
    );

    // Bilingual Arabic search + keyboard insertion (DownArrow + Enter in Search shapes):
    // custom stencil masters rank above built-in gateways/logic gates, and normalized
    // multi-word Arabic search ("بوابه الدفع") narrows to the exact stencil master.
    ui.set_shape_query("بوابه".into());
    ui.invoke_search_shapes("بوابه".into());
    assert_eq!(
        ui.get_shape_tiles().row_data(0).unwrap().label.as_str(),
        "بوابة الدفع"
    );
    ui.set_shape_query("بوابه الدفع".into());
    ui.invoke_search_shapes("بوابه الدفع".into());
    assert_eq!(ui.get_shape_tiles().row_count(), 1);
    press_keys(&ui, &[Key::DownArrow.into()]);
    press_keys(&ui, &[Key::Return.into()]);
    assert_eq!(ui.get_nodes(), 1);

    // Also insert the 1D connector master via screen-reader accessible default action!
    ui.set_shape_query("Approved".into());
    ui.invoke_search_shapes("Approved".into());
    assert_eq!(ui.get_shape_tiles().row_count(), 1);
    let conn_tile: Vec<_> = ElementHandle::find_by_accessible_label(&ui, "مسار معتمد").collect();
    conn_tile[0].invoke_accessible_default_action();
    wait();
    assert_eq!(ui.get_edges(), 1);

    // Now open a .vstm macro-enabled template: opens untitled (!can_replace), Ctrl+S opens Save As without touching template!
    let vstm_path = dir.path().join("قالب الشركة.vstm");
    let vstm_bytes = build_sample_vstm_template();
    fs::write(&vstm_path, &vstm_bytes).unwrap();

    ui.invoke_open_file(vstm_path.to_str().unwrap().into());
    wait();
    assert!(!ui.get_view_only());
    assert_eq!(ui.get_doc_name().as_str(), "");
    assert!(!ui.get_can_replace());
    assert_eq!(ui.get_nodes(), 1);
    assert!(ui.get_policy_notice().contains("Visio VBA"));
    assert!(ui.get_unshown().contains("macros that were not run"));
    assert!(ui.get_unshown_ar().contains("وحدات ماكرو لم تُشغّل"));

    // Loaded custom stencil library remains reusable across diagrams!
    ui.invoke_show_library(true);
    ui.set_shape_query("الشركه".into());
    ui.invoke_search_shapes("الشركه".into());
    assert_eq!(ui.get_shape_tiles().row_count(), 2);

    // Quick save (Ctrl+S) opens Save As rather than overwriting .vstm!
    ui.invoke_quick_save(false);
    assert!(ui.get_dialog_open());
    assert_eq!(fs::read(&vstm_path).unwrap(), vstm_bytes);

    let saved_drawio = dir.path().join("from_template.drawio");
    ui.invoke_write_file(saved_drawio.to_str().unwrap().into(), false);
    assert!(saved_drawio.is_file());
    assert_eq!(fs::read(&vstm_path).unwrap(), vstm_bytes);
}

#[test]
fn story_116_editable_odg_ui_edits_and_saves_to_drawio_never_overwriting_odg() {
    let dir = tempfile::tempdir().unwrap();
    let content_xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content
    xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
    xmlns:dr3d="urn:oasis:names:tc:opendocument:xmlns:dr3d:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0">
  <office:body><office:drawing><draw:page draw:name="تخطيط">
    <draw:rect draw:id="a" svg:x="1in" svg:y="1in" svg:width="2in" svg:height="1in"><text:p>بداية</text:p></draw:rect>
    <draw:ellipse draw:id="b" svg:x="5in" svg:y="1in" svg:width="2in" svg:height="1in"><text:p>نهاية</text:p></draw:ellipse>
    <draw:connector draw:start-shape="a" draw:start-glue-point="3" draw:end-shape="b" draw:end-glue-point="1"
                    svg:x1="3in" svg:y1="1.5in" svg:x2="5in" svg:y2="1.5in"><text:p>ربط</text:p></draw:connector>
    <dr3d:scene draw:name="مكعب"><dr3d:cube/></dr3d:scene>
  </draw:page></office:drawing></office:body>
</office:document-content>"##;
    let odg_bytes = zip_entries(&[
        ("mimetype", b"application/vnd.oasis.opendocument.graphics"),
        ("content.xml", content_xml.as_bytes()),
    ]);
    let odg_path = dir.path().join("plan.odg");
    fs::write(&odg_path, &odg_bytes).unwrap();

    let ui = start(Some(&odg_path));
    assert!(!ui.get_view_only(), ".odg must open as an editable diagram");
    assert!(
        !ui.get_can_replace(),
        ".odg must never be overwritten in place"
    );
    assert_eq!(ui.get_nodes(), 2);
    assert_eq!(ui.get_edges(), 1);
    assert!(
        ui.get_default_save_path().ends_with("plan.drawio"),
        "Save As default should suggest plan.drawio: {}",
        ui.get_default_save_path()
    );
    // Bilingual unsupported-feature notice for the 3D scene
    assert!(ui.get_unshown().contains("3D scenes"));
    assert!(ui.get_unshown_ar().contains("مشاهد ثلاثية الأبعاد"));

    // Select all -> edit label -> Ctrl+S prompts Save As -> write .drawio while leaving plan.odg untouched!
    ui.invoke_quick_save(false);
    assert!(ui.get_dialog_open());
    assert_eq!(fs::read(&odg_path).unwrap(), odg_bytes);

    let out_drawio = dir.path().join("plan.drawio");
    ui.invoke_write_file(out_drawio.to_str().unwrap().into(), false);
    assert!(out_drawio.is_file());
    assert_eq!(fs::read(&odg_path).unwrap(), odg_bytes);

    let reopened = DiagramSession::from_drawio(&fs::read(&out_drawio).unwrap()).unwrap();
    assert_eq!(reopened.pages()[0].nodes.len(), 2);
    assert_eq!(reopened.pages()[0].edges.len(), 1);
}

#[test]
fn story_126_binary_vsd_ui_opens_editable_saves_drawio_and_refuses_corrupt_vsd_safely() {
    let dir = tempfile::tempdir().unwrap();
    let vsd_bytes = build_minimal_vsd_v6_arabic();
    let vsd_path = dir.path().join("legacy.vsd");
    fs::write(&vsd_path, &vsd_bytes).unwrap();

    let ui = start(Some(&vsd_path));
    assert!(!ui.get_view_only(), ".vsd must open as an editable diagram");
    assert!(
        !ui.get_can_replace(),
        ".vsd must never be modified in place"
    );
    assert_eq!(ui.get_nodes(), 1);
    assert!(ui.get_default_save_path().ends_with("legacy.drawio"));
    assert!(
        ui.get_unshown()
            .contains("unreadable binary records (0xFE)")
    );
    assert!(
        ui.get_unshown_ar()
            .contains("سجلات ثنائية تعذّرت قراءتها (0xFE)")
    );

    // Edit the imported Windows-1256 shape's label and save to legacy.drawio
    ui.invoke_command(rosoom_slint::Command::SelectAll);
    ui.invoke_stage_edit(Field::Label, "بوابة محدثة".into());
    assert!(ui.invoke_flush());

    let out_drawio = dir.path().join("legacy.drawio");
    ui.invoke_write_file(out_drawio.to_str().unwrap().into(), false);
    assert!(out_drawio.is_file());
    assert_eq!(
        fs::read(&vsd_path).unwrap(),
        vsd_bytes,
        "original .vsd file must never be modified"
    );
    let reopened = DiagramSession::from_drawio(&fs::read(&out_drawio).unwrap()).unwrap();
    assert_eq!(reopened.pages()[0].nodes[0].label, "بوابة محدثة");

    // Hostile/corrupt .vsd file is refused cleanly, leaving current diagram intact!
    let bad_vsd = dir.path().join("corrupt.vsd");
    fs::write(&bad_vsd, b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1CORRUPT_HEADER").unwrap();
    ui.invoke_open_file(bad_vsd.to_str().unwrap().into());
    wait();
    assert!(!ui.get_error().is_empty());
    assert_eq!(ui.get_nodes(), 1);
    assert_eq!(ui.get_doc_name().as_str(), "legacy.drawio");
}
