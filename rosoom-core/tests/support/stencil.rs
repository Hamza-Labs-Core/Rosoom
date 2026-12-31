// SPDX-License-Identifier: MPL-2.0
//! Writes Visio stencils of any size for the tests.
#![allow(dead_code)]
use std::io::{Cursor, Write};

/// What the fake macros of a stencil say. It must not get anywhere.
pub const MACROS: &[u8] = b"\xD0\xCF\x11\xE0UNEXECUTED_MACRO_PAYLOAD\x00\xFF";

/// A stencil with one box for each English and Arabic name.
pub fn stencil(names: &[(&str, &str)], macros: bool) -> Vec<u8> {
    const LINKS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut add = |name: &str, bytes: &[u8]| {
        zip.start_file(name, options).unwrap();
        zip.write_all(bytes).unwrap();
    };
    let (mut list, mut links) = (String::new(), String::new());
    for (i, (en, ar)) in names.iter().enumerate() {
        let id = i + 1;
        list +=
            &format!("<Master ID='{id}' Name='{ar}' NameU='{en}'><Rel r:id='rId{id}'/></Master>");
        links +=
            &format!("<Relationship Id='rId{id}' Type='{LINKS}/master' Target='master{id}.xml'/>");
        let cells: String = [
            ("PinX", "1"),
            ("PinY", "0.5"),
            ("Width", "2"),
            ("Height", "1"),
            ("LocPinX", "1"),
            ("LocPinY", "0.5"),
            ("FillForegnd", "#CFFAFE"),
            ("LineColor", "#0E7490"),
        ]
        .iter()
        .map(|(name, value)| format!("<Cell N='{name}' V='{value}'/>"))
        .collect();
        let corners = [("0", "0"), ("1", "0"), ("1", "1"), ("0", "1"), ("0", "0")];
        let rows: String = corners
            .iter()
            .enumerate()
            .map(|(at, (x, y))| {
                let kind = if at == 0 { "RelMoveTo" } else { "RelLineTo" };
                let at = at + 1;
                format!(
                    "<Row T='{kind}' IX='{at}'><Cell N='X' V='{x}'/><Cell N='Y' V='{y}'/></Row>"
                )
            })
            .collect();
        let master = format!(
            "<MasterContents><Shapes><Shape ID='5' Type='Shape'>{cells}<Section N='Geometry' IX='0'>{rows}</Section><Text>{ar}</Text></Shape></Shapes></MasterContents>"
        );
        add(&format!("visio/masters/master{id}.xml"), master.as_bytes());
    }
    add("visio/document.xml", b"<VisioDocument/>");
    add(
        "visio/masters/masters.xml",
        format!("<Masters xmlns:r='{LINKS}'>{list}</Masters>").as_bytes(),
    );
    add(
        "visio/masters/_rels/masters.xml.rels",
        format!("<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'>{links}</Relationships>")
            .as_bytes(),
    );
    if macros {
        add(
            "[Content_Types].xml",
            b"<Types><Override PartName='/visio/vbaProject.bin' ContentType='application/vnd.ms-office.vbaProject'/></Types>",
        );
        add("visio/vbaProject.bin", MACROS);
    }
    zip.finish().unwrap().into_inner()
}

/// A stencil with this many numbered boxes.
pub fn many(count: usize, macros: bool) -> Vec<u8> {
    let names: Vec<(String, String)> = (1..=count)
        .map(|i| (format!("Rack unit {i:04}"), format!("وحدة {i:04}")))
        .collect();
    let names: Vec<(&str, &str)> = names.iter().map(|(en, ar)| (&**en, &**ar)).collect();
    stencil(&names, macros)
}
