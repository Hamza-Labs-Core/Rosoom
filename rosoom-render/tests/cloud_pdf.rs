// SPDX-License-Identifier: MPL-2.0
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{
    edit::DiagramSession,
    picture::{Background, PictureOptions},
    write::write_svg_with_options,
};
use rosoom_render::{LocalText, export_pdf, picture};

#[test]
fn pdf_preserves_page_background() {
    let xml = r##"<mxGraphModel background="#112233" pageWidth="400" pageHeight="200"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" value="Light Text" style="shape=text;fontColor=#ffffff;fontSize=16;"><mxGeometry x="20" y="20" width="160" height="40" as="geometry"/></mxCell></root></mxGraphModel>"##;
    let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let opts = PictureOptions {
        target: Background::Any,
    };

    let svg = write_svg_with_options(&s, 0, opts).unwrap();
    assert!(svg.contains("#112233"));

    let png_pix = picture(&s.pages()[0], opts, 400, 200, &LocalText).unwrap();
    let px = png_pix.pixel(0, 0).unwrap();
    assert_eq!(
        (px.red(), px.green(), px.blue(), px.alpha()),
        (0x11, 0x22, 0x33, 255)
    );

    let pdf = export_pdf(&s.pages()[0], opts, &LocalText).unwrap();
    let marker = b"/Subtype /Image";
    let obj4_pos = pdf.windows(marker.len()).position(|w| w == marker).unwrap();
    let stream_tag = b"stream\n";
    let stream_start = pdf[obj4_pos..]
        .windows(stream_tag.len())
        .position(|w| w == stream_tag)
        .unwrap()
        + obj4_pos
        + stream_tag.len();
    let end_tag = b"\nendstream";
    let stream_end = pdf[stream_start..]
        .windows(end_tag.len())
        .position(|w| w == end_tag)
        .unwrap()
        + stream_start;
    let mut dec = flate2::read::ZlibDecoder::new(&pdf[stream_start..stream_end]);
    let mut rgb = Vec::new();
    std::io::Read::read_to_end(&mut dec, &mut rgb).unwrap();
    assert_eq!(&rgb[0..3], &[17, 34, 51], "PDF background differs");
}
#[test]
fn reopened_svg_paints_embedded_png_in_place() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" data-rosoom-export="1" width="400" height="300" viewBox="120 40 400 300"><g><image xmlns:xlink="http://www.w3.org/1999/xlink" x="320" y="120" width="64" height="64" xlink:href="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGO4w6P0HwAE3AIKgem0gwAAAABJRU5ErkJggg=="/></g></svg>"#;
    let doc = rosoom_core::parse(svg.as_bytes()).unwrap();
    let pix = rosoom_render::render(&doc.pages[0], 400, 300, &LocalText).unwrap();
    assert_eq!(pix.pixel(230, 110).unwrap().red(), 220);
    assert!(
        pix.data()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| **px == [220, 12, 34, 255])
            .count()
            > 100
    );
}
