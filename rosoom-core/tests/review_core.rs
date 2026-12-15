// SPDX-License-Identifier: MPL-2.0
// Review reproductions. Each test asserts the CORRECT behaviour, so a failure is a defect.
use rosoom_core::*;
use std::io::{Cursor, Write};

fn zip_files(files: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        z.start_file(
            *name,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        z.write_all(data.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}
fn shapes(items: &[Item]) -> Vec<&Shape> {
    items
        .iter()
        .flat_map(|i| match i {
            Item::Shape(s) => vec![s],
            Item::Group { items, .. } => shapes(items),
            _ => vec![],
        })
        .collect()
}
fn texts(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn r01_horizontal_bent_connector_rejects_document() {
    let x = r#"<spTree><cxnSp><spPr><xfrm><off x="0" y="0"/><ext cx="952500" cy="0"/></xfrm><prstGeom prst="bentConnector3"/></spPr></cxnSp></spTree>"#;
    parse(x.as_bytes()).expect("zero-height connector must not fail the document");
}
#[test]
fn r02_preset_line_zero_height() {
    preset("line", Box2::new(0., 0., 100., 0.), &[]).expect("horizontal line preset");
}
#[test]
fn r03_powerpoint_cnvpr_extlst_hijacks_extent() {
    let x = r#"<sp><nvSpPr><cNvPr id="4" name="Box"><extLst><ext uri="{FF2B5EF4-FFF2-40B4-BE49-F238E27FC236}"/></extLst></cNvPr></nvSpPr><spPr><xfrm><off x="952500" y="952500"/><ext cx="1905000" cy="952500"/></xfrm><prstGeom prst="rect"/></spPr></sp>"#;
    let d = parse(x.as_bytes()).unwrap();
    let b = shapes(&d.pages[0].items)[0].path.bounds();
    assert_eq!((b.width(), b.height()), (200., 100.), "got {b:?}");
}
#[test]
fn r04_two_pictures_fail_document() {
    let x = r#"<spTree><pic><spPr><xfrm><off x="0" y="0"/><ext cx="952500" cy="952500"/></xfrm><prstGeom prst="rect"/></spPr></pic><pic><spPr><xfrm><off x="952500" y="0"/><ext cx="952500" cy="952500"/></xfrm><prstGeom prst="rect"/></spPr></pic></spTree>"#;
    parse(x.as_bytes()).expect("two pictures");
}
#[test]
fn r05_nofill_shape_gets_line_colour() {
    let x = r#"<sp><spPr><prstGeom prst="rect"/><noFill/><ln><solidFill><srgbClr val="FF0000"/></solidFill></ln></spPr></sp>"#;
    let d = parse(x.as_bytes()).unwrap();
    let f = &shapes(&d.pages[0].items)[0].fill;
    assert!(f.is_none(), "noFill shape painted as {f:?}");
}
#[test]
fn r06_flipped_line_direction() {
    let x = r#"<cxnSp><spPr><xfrm flipV="1"><off x="0" y="0"/><ext cx="952500" cy="952500"/></xfrm><prstGeom prst="line"/></spPr></cxnSp>"#;
    let d = parse(x.as_bytes()).unwrap();
    let Item::Connector { points, .. } = &d.pages[0].items[0] else {
        panic!()
    };
    assert_eq!(points[0], (0., 100.), "flipV ignored: {points:?}");
}
#[test]
fn r07_hlinkclick_relationship_id_returned_as_url() {
    let x = r#"<sp xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><nvSpPr><cNvPr id="2" name="L"><hlinkClick r:id="rId7"/></cNvPr></nvSpPr><spPr><prstGeom prst="rect"/></spPr></sp>"#;
    let d = parse(x.as_bytes()).unwrap();
    assert_ne!(d.pages[0].hit(50., 50.), Some("rId7"));
}
#[test]
fn r08_embedded_blip_reported_as_external() {
    let x = r#"<sp xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><spPr><prstGeom prst="rect"/><blipFill><blip r:embed="rId2"/></blipFill></spPr></sp>"#;
    let d = parse(x.as_bytes()).unwrap();
    assert!(
        d.external.is_empty(),
        "internal part listed as external: {:?}",
        d.external
    );
}
#[test]
fn r09_paragraphs_glued_together() {
    let x = r#"<sp><spPr><prstGeom prst="rect"/></spPr><txBody><p><r><t>مرحبا</t></r></p><p><r><t>بالعالم</t></r></p></txBody></sp>"#;
    let d = parse(x.as_bytes()).unwrap();
    let t = texts(&d.pages[0].items);
    assert!(
        t[0].contains('\n') || t[0].contains(' '),
        "paragraphs merged: {t:?}"
    );
}
#[test]
fn r10_drawio_html_br_and_entities() {
    let x = r#"<mxGraphModel><root><mxCell id="a" vertex="1" style="html=1;" value="سطر&lt;br&gt;ثاني&amp;nbsp;نص"><mxGeometry width="80" height="40"/></mxCell></root></mxGraphModel>"#;
    let d = parse(x.as_bytes()).unwrap();
    let t = texts(&d.pages[0].items);
    assert_eq!(t[0], "سطر\nثاني\u{a0}نص");
}
#[test]
fn r11_drawio_edge_to_edge_fails_document() {
    let x = r#"<mxGraphModel><root><mxCell id="a" vertex="1"><mxGeometry x="0" y="0" width="80" height="40"/></mxCell><mxCell id="b" vertex="1"><mxGeometry x="200" y="0" width="80" height="40"/></mxCell><mxCell id="e1" edge="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell><mxCell id="e2" edge="1" source="e1" target="b"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#;
    parse(x.as_bytes()).expect("edge attached to an edge");
}
#[test]
fn r12_drawio_zero_width_vertex_fails_document() {
    let x = r#"<mxGraphModel><root><mxCell id="a" vertex="1" style="text;"><mxGeometry x="0" y="0" width="0" height="20"/></mxCell></root></mxGraphModel>"#;
    parse(x.as_bytes()).expect("zero-width text cell");
}
#[test]
fn r13_long_arabic_label_fails_document() {
    let v = "ب".repeat(2100); // 4200 bytes, 2100 characters
    let x = format!(
        r#"<mxGraphModel><root><mxCell id="a" vertex="1" value="{v}"><mxGeometry width="300" height="300"/></mxCell></root></mxGraphModel>"#
    );
    parse(x.as_bytes()).expect("a long label should be truncated, not fatal");
}
#[test]
fn r14_vsdx_group_children_not_transformed() {
    let page = "<PageContents><Shapes><Shape Type='Group'><Cell N='PinX' V='6'/><Cell N='PinY' V='6'/><Cell N='Width' V='2'/><Cell N='Height' V='2'/><Shapes><Shape><Cell N='PinX' V='1'/><Cell N='PinY' V='1'/><Cell N='Width' V='1'/><Cell N='Height' V='1'/></Shape></Shapes></Shape></Shapes></PageContents>";
    let d = parse(&zip_files(&[("visio/pages/page1.xml", page)])).unwrap();
    let b = shapes(&d.pages[0].items)[0].path.bounds();
    // Child pin (1,1) in a 2x2 group pinned at (6,6) => page pin (6,6) => left 5.5in = 528px
    assert_eq!(
        b.left(),
        528.,
        "group child placed at local coordinates: {b:?}"
    );
}
#[test]
fn r15_vsdx_ignores_page_height() {
    let pages = "<Pages><Page ID='0' NameU='A4'><PageSheet><Cell N='PageWidth' V='8.27'/><Cell N='PageHeight' V='11.69'/></PageSheet></Page></Pages>";
    let page = "<PageContents><Shapes><Shape><Cell N='PinX' V='1'/><Cell N='PinY' V='11.19'/><Cell N='Width' V='1'/><Cell N='Height' V='1'/></Shape></Shapes></PageContents>";
    let d = parse(&zip_files(&[
        ("visio/pages/pages.xml", pages),
        ("visio/pages/page1.xml", page),
    ]))
    .unwrap();
    let b = shapes(&d.pages[0].items)[0].path.bounds();
    assert!(
        b.top() >= 0.,
        "shape at top of A4 page lands above the canvas: {b:?}"
    );
    assert_eq!(d.pages[0].name, "A4");
}
#[test]
fn r16_odg_transform_ignored() {
    let x = "<document-content><page name='P'><rect width='2cm' height='1cm' transform='rotate (0.5) translate (5cm 5cm)'/></page></document-content>";
    let d = parse(x.as_bytes()).unwrap();
    let b = shapes(&d.pages[0].items)[0].path.bounds();
    assert!(b.left() > 100., "draw:transform ignored, shape at {b:?}");
}
#[test]
fn r17_odg_embedded_picture_listed_external() {
    let x = "<document-content><page name='P'><frame x='1cm' y='1cm' width='2cm' height='2cm'><image href='Pictures/1.png'/></frame></page></document-content>";
    let d = parse(x.as_bytes()).unwrap();
    assert!(
        d.external.is_empty(),
        "package-internal picture reported external: {:?}",
        d.external
    );
}
#[test]
fn r18_duplicate_zip_entries_double_pages() {
    let c = "<document-content><page name='P'><rect/></page></document-content>";
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("content.xml", o).unwrap();
    z.write_all(c.as_bytes()).unwrap();
    // zip crate refuses duplicate names; patch the second name afterwards.
    z.start_file("content.xmm", o).unwrap();
    z.write_all(c.as_bytes()).unwrap();
    let mut b = z.finish().unwrap().into_inner();
    let pat = b"content.xmm";
    let mut i = 0;
    while let Some(p) = b[i..].windows(pat.len()).position(|w| w == pat) {
        b[i + p + 10] = b'l';
        i += p + 1;
    }
    assert!(
        parse(&b).is_err(),
        "duplicate central directory filename accepted"
    );
}
#[test]
fn r19_zip_claims_many_entries_is_fast() {
    // EOCD with 65535 entries, cd size 0xFFFFFFF0, offset 0.
    let mut b = b"PK\x05\x06\0\0\0\0\xff\xff\xff\xff\xf0\xff\xff\xff\0\0\0\0\0\0".to_vec();
    b.splice(0..0, std::iter::repeat_n(0u8, 64));
    let t = std::time::Instant::now();
    let _ = parse(&b);
    assert!(t.elapsed().as_secs_f32() < 1.0);
}
#[test]
fn r26_drawio_edge_label_becomes_box_at_origin() {
    let x = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" vertex="1" parent="1"><mxGeometry x="100" y="100" width="80" height="40" as="geometry"/></mxCell><mxCell id="b" vertex="1" parent="1"><mxGeometry x="400" y="100" width="80" height="40" as="geometry"/></mxCell><mxCell id="e" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell><mxCell id="l" value="نعم" style="edgeLabel;html=1;align=center;" vertex="1" connectable="0" parent="e"><mxGeometry x="-0.2" relative="1" as="geometry"><mxPoint as="offset"/></mxGeometry></mxCell></root></mxGraphModel>"#;
    let d = parse(x.as_bytes()).unwrap();
    let boxes: Vec<_> = shapes(&d.pages[0].items)
        .iter()
        .map(|s| s.path.bounds())
        .collect();
    assert_eq!(
        boxes.len(),
        2,
        "edge label rendered as an extra shape: {boxes:?}"
    );
}
#[test]
fn r27_drawio_edge_value_dropped() {
    let x = r#"<mxGraphModel><root><mxCell id="a" vertex="1"><mxGeometry x="100" y="100" width="80" height="40"/></mxCell><mxCell id="b" vertex="1"><mxGeometry x="400" y="100" width="80" height="40"/></mxCell><mxCell id="e" edge="1" source="a" target="b" value="لا"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let d = parse(x.as_bytes()).unwrap();
    assert!(
        texts(&d.pages[0].items).iter().any(|t| t == "لا"),
        "edge label lost"
    );
}
fn bb(name: &str, adj: &[(&str, f64)]) -> Vec<(f32, f32, f32, f32)> {
    preset(name, Box2::new(0., 0., 200., 100.), adj)
        .unwrap()
        .iter()
        .map(|s| {
            let b = s.path.bounds();
            (
                b.left().round(),
                b.top().round(),
                b.right().round(),
                b.bottom().round(),
            )
        })
        .collect()
}
#[test]
fn r29_preset_spot_checks() {
    eprintln!("arc default {:?}", bb("arc", &[]));
    eprintln!(
        "arc 0..90 {:?}",
        bb("arc", &[("adj1", 0.), ("adj2", 5400000.)])
    );
    eprintln!("pie default {:?}", bb("pie", &[]));
    eprintln!("blockArc default {:?}", bb("blockArc", &[]));
    eprintln!("rightArrow default {:?}", bb("rightArrow", &[]));
    eprintln!("chord default {:?}", bb("chord", &[]));
    eprintln!(
        "can layers {}",
        preset("can", Box2::new(0., 0., 200., 100.), &[])
            .unwrap()
            .len()
    );
    eprintln!(
        "star5 adj 19098 {:?}",
        bb(
            "star5",
            &[("adj", 19098.), ("hf", 105146.), ("vf", 110557.)]
        )
    );
    // ECMA: arc default adj1=16200000 adj2=0 -> top-right quarter of the ellipse.
    assert_eq!(bb("arc", &[])[0], (100., 0., 200., 50.));
    assert_eq!(
        bb("arc", &[("adj1", 0.), ("adj2", 5400000.)])[0],
        (100., 50., 200., 100.)
    );
}
