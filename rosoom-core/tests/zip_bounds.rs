// SPDX-License-Identifier: MPL-2.0
use std::io::{Cursor, Write};
#[test]
fn forged_size() {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    z.start_file(
        "content.xml",
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated),
    )
    .unwrap();
    write!(
        z,
        "<document-content><page>{}</page></document-content>",
        " ".repeat(50000)
    )
    .unwrap();
    let mut bytes = z.finish().unwrap().into_inner();
    let cd = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    bytes[cd + 20..cd + 24].copy_from_slice(&500u32.to_le_bytes());
    assert!(
        rosoom_core::parse(&bytes).is_err(),
        "forged compressed size accepted"
    )
}
#[test]
fn padded_png() {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
    write!(z, "<mxGraphModel>{}</mxGraphModel>", " ".repeat(100000)).unwrap();
    let mut chunk = b"zTXtmxfile\0\0".to_vec();
    chunk.extend(z.finish().unwrap());
    chunk.resize(1200, 0);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(((chunk.len() - 4) as u32).to_be_bytes());
    png.extend(&chunk);
    png.extend(crc32fast::hash(&chunk).to_be_bytes());
    assert!(rosoom_core::parse(&png).is_err(), "padded zTXt accepted")
}

#[test]
fn formula_dimensions() {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in [
        (
            "pages",
            "<Pages><Page><Cell N='PageWidth' V='=GUARD(8.5)'/><Cell N='PageHeight' V='=GUARD(11)'/></Page></Pages>",
        ),
        ("page1", "<PageContents><Shape/></PageContents>"),
    ] {
        z.start_file(
            format!("visio/pages/{name}.xml"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        z.write_all(body.as_bytes()).unwrap()
    }
    let d = rosoom_core::parse(&z.finish().unwrap().into_inner()).unwrap();
    assert_eq!((d.pages[0].width, d.pages[0].height), (816., 1056.))
}
