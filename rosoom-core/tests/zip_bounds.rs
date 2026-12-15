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
