// SPDX-License-Identifier: MPL-2.0
//! The bytes as a page, a master and the style sheets of a Visio drawing. In a
//! package they would nearly never get past its checksums.
#![no_main]
use libfuzzer_sys::fuzz_target;
use std::io::{Cursor, Write};

const LINKS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fuzz_target!(|data: &[u8]| {
    let list = |tag: &str, entry: &str| {
        format!("<{tag} xmlns:r='{LINKS}'><{entry} ID='1'><Rel r:id='a'/></{entry}></{tag}>")
    };
    let link = |target: &str| {
        format!("<Relationships><Relationship Id='a' Target='{target}'/></Relationships>")
    };
    let (pages, masters) = (list("Pages", "Page"), list("Masters", "Master"));
    let (to_page, to_master) = (link("page1.xml"), link("master1.xml"));
    let parts = [
        ("visio/document.xml", data),
        ("visio/pages/pages.xml", pages.as_bytes()),
        ("visio/pages/_rels/pages.xml.rels", to_page.as_bytes()),
        ("visio/pages/page1.xml", data),
        ("visio/masters/masters.xml", masters.as_bytes()),
        ("visio/masters/_rels/masters.xml.rels", to_master.as_bytes()),
        ("visio/masters/master1.xml", data),
    ];
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in parts {
        zip.start_file(name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let doc = rosoom_core::parse(&bytes).expect("a bad part stops the file");
    let _ = rosoom_render::render(&doc.pages[0], 256, 256, &rosoom_render::LocalText);
});
