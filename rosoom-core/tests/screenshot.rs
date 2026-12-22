// SPDX-License-Identifier: MPL-2.0
use base64::{Engine, engine::general_purpose::STANDARD};
use rosoom_core::{edit::DiagramSession, parse, write::write_drawio};
use std::time::Instant;

#[test]
#[ignore = "large in-memory screenshot benchmark, run with --release --ignored --nocapture"]
fn screenshot_open() {
    // A stored RGB PNG makes the input byte count stable across encoder versions.
    use std::io::Write;
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        png.extend((data.len() as u32).to_be_bytes());
        let start = png.len();
        png.extend(kind);
        png.extend(data);
        png.extend(crc32fast::hash(&png[start..]).to_be_bytes());
    };
    let mut header = 1024u32.to_be_bytes().repeat(2);
    header.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &header);
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::none());
    for y in 0..1024 {
        let mut row = vec![0];
        for x in 0..1024 {
            row.extend(if y < 60 || x < 180 {
                [32, 41, 57]
            } else if y % 64 < 3 {
                [98, 149, 182]
            } else {
                [234, 238, 245]
            });
        }
        z.write_all(&row).unwrap();
    }
    chunk(b"IDAT", &z.finish().unwrap());
    chunk(b"IEND", &[]);
    let encoded = STANDARD.encode(&png);
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="p" vertex="1" parent="1" style="shape=image;image=data:image/png,{encoded};"><mxGeometry width="520" height="520" as="geometry"/></mxCell></root></mxGraphModel>"#
    );
    let mut v = vec![];
    let mut e = vec![];
    for _ in 0..5 {
        let start = Instant::now();
        let doc = parse(xml.as_bytes());
        v.push(start.elapsed());
        let start = Instant::now();
        let session = DiagramSession::from_drawio(xml.as_bytes());
        e.push(start.elapsed());
        assert!(doc.is_ok() && session.is_ok());
    }
    v.sort();
    e.sort();
    println!(
        "PNG {} bytes viewer {:?} editor {:?}",
        png.len(),
        v[2],
        e[2]
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = s.pages()[0].nodes[0].id;
    s.move_node(0, id, 1., 0.).unwrap();
    assert!(write_drawio(&s).unwrap().contains(&encoded));
}
