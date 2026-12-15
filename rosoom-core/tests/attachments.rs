// SPDX-License-Identifier: MPL-2.0
use rosoom_core::*;
use std::io::{Cursor, Write};
fn zip_file(name: &str, data: &str) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    z.start_file(
        name,
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated),
    )
    .unwrap();
    z.write_all(data.as_bytes()).unwrap();
    z.finish().unwrap().into_inner()
}
#[test]
fn odg() {
    let d=parse(&zip_file("content.xml","<document-content><page name='One'><ellipse x='1in' width='2cm'><p>رسم</p></ellipse></page><page name='Two'><line x2='1in'/></page></document-content>")).unwrap();
    assert_eq!(d.pages.len(), 2);
    let Item::Shape(s) = &d.pages[0].items[0] else {
        panic!()
    };
    assert_eq!(s.path.bounds().left(), 96.);
    assert!((s.path.bounds().width() - 192. / 2.54).abs() < 0.01);
    assert!(matches!(&d.pages[0].items[1],Item::Text(t) if t.text=="رسم"));
}
#[test]
fn vsdx() {
    let d=parse(&zip_file("visio/pages/page1.xml","<PageContents><Shapes><Shape><Cell N='PinX' V='2'/><Cell N='PinY' V='5'/><Text>رسم</Text></Shape></Shapes></PageContents>")).unwrap();
    let Item::Shape(s) = &d.pages[0].items[0] else {
        panic!()
    };
    let b = s.path.bounds();
    assert_eq!(
        (b.left(), b.top(), b.width(), b.height()),
        (144., 552., 96., 48.)
    );
}
#[test]
fn zip_safety() {
    for (name, content) in [
        ("../content.xml", "<page/>"),
        ("/content.xml", "<page/>"),
        ("content.xml", &" ".repeat(100000)),
        ("content.xml", "<!DOCTYPE a [<!ENTITY b 'oops'>]><a>&b;</a>"),
    ] {
        assert!(parse(&zip_file(name, content)).is_err());
    }
}
#[test]
fn png_metadata() {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    let chunk =
        b"tEXtmxfile\0%3Cmxfile%3E%3Cdiagram%3E%3CmxGraphModel/%3E%3C/diagram%3E%3C/mxfile%3E";
    bytes.extend_from_slice(&((chunk.len() - 4) as u32).to_be_bytes());
    bytes.extend_from_slice(chunk);
    bytes.extend_from_slice(&crc32fast::hash(chunk).to_be_bytes());
    assert_eq!(parse(&bytes).unwrap().pages.len(), 1);
    bytes.pop();
    assert!(parse(&bytes).is_err());
}
#[test]
fn link_is_inert() {
    let d=parse(br#"<mxGraphModel><mxCell vertex="1" link="https://example.test"><mxGeometry x="5" y="8" width="80" height="60"/></mxCell></mxGraphModel>"#).unwrap();
    assert_eq!(d.pages[0].hit(7., 9.), Some("https://example.test"));
    assert_eq!(d.pages[0].hit(0., 0.), None);
}
#[test]
fn drawingml_gradient_and_arrows() {
    let d=parse(br#"<spTree><sp><prstGeom prst="roundRect"><gd name="adj" fmla="val 40000"/></prstGeom><gradFill><srgbClr val="990000"/><srgbClr val="FFFFFF"/></gradFill></sp><cxnSp><prstGeom prst="line"/><ln><tailEnd type="triangle"/></ln></cxnSp></spTree>"#).unwrap();
    assert!(matches!(
        &d.pages[0].items[0],
        Item::Shape(Shape {
            fill: Some(Fill::Linear { .. }),
            ..
        })
    ));
    assert!(matches!(&d.pages[0].items[1],Item::Connector{stroke,..} if stroke.end_arrow));
}
