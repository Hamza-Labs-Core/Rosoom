// SPDX-License-Identifier: MPL-2.0
//! A PDF with the whole diagram in it opens for editing: one from Rosoom, and
//! those that draw.io has made over the years.
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Port},
    parse,
    policy::ScriptNotice,
    refusal::Refusal,
    write::{drawio_for_pdf, write_drawio},
};
use std::io::Write;

fn drawing() -> DiagramSession {
    let mut s = DiagramSession::new_blank(600., 400.).unwrap();
    let mut shape = |x, label| {
        let b = Box2::new(x, 40., 120., 60.);
        s.add_node(0, NodeKind::Rectangle, b, label).unwrap()
    };
    let (a, b) = (shape(40., "Orders (new)"), shape(300., "الطلبات"));
    s.add_edge(0, (a, Port::East), (b, Port::West), false, "50% \\ \"a\"")
        .unwrap();
    s.add_page("الثانية", 300., 200.).unwrap();
    s
}

fn xml(s: &DiagramSession) -> String {
    let xml = write_drawio(s).unwrap();
    xml[xml.find("<mxfile").unwrap()..].trim_end().to_owned()
}

fn zipped(data: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    out.write_all(data).unwrap();
    out.finish().unwrap()
}

/// A PDF whose first object is a page of something else.
fn pdf(object: &[u8]) -> Vec<u8> {
    let mut out =
        b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n1 0 obj\n<</Length 9/Filter/FlateDecode>>\nstream\n"
            .to_vec();
    out.extend(b"not a zip\nendstream\nendobj\n2 0 obj\n");
    out.extend(object);
    out.extend(b"\nendobj\ntrailer\n<</Root 3 0 R>>\n%%EOF\n");
    out
}

fn stream(dictionary: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<<{dictionary}/Length {}>>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

const FILE: &str = "/Type/EmbeddedFile/Subtype/application#2Fvnd.jgraph.mxfile";

fn hex(text: &str) -> String {
    let units = std::iter::once(0xFEFF).chain(text.encode_utf16());
    units.map(|unit| format!("{unit:04X}")).collect()
}

#[test]
fn every_kind_of_pdf_with_a_diagram_opens() {
    let session = drawing();
    let xml = xml(&session);
    let encoded = utf8_percent_encode(&xml, NON_ALPHANUMERIC).to_string();
    let plain = xml
        .replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\051");
    let packed = format!("2 0 3 9 <</Title(a)/Subject <{}>>>", hex(&encoded));
    let files = [
        (
            "attached",
            pdf(&stream(
                &format!("{FILE}/Filter/FlateDecode"),
                &drawio_for_pdf(&session).unwrap(),
            )),
        ),
        (
            "the type at the end",
            pdf(&stream(
                "/Filter/FlateDecode/Subtype/application#2fvnd.jgraph.mxfile",
                &zipped(xml.as_bytes()),
            )),
        ),
        ("as it is", pdf(&stream(FILE, xml.as_bytes()))),
        (
            "the subject",
            pdf(format!("<</Title(a)/Subject ({encoded})>>").as_bytes()),
        ),
        ("letters", pdf(format!("<</Subject({plain})>>").as_bytes())),
        (
            "packed",
            pdf(&stream(
                "/Type/ObjStm/N 2/First 8/Filter/FlateDecode",
                &zipped(packed.as_bytes()),
            )),
        ),
    ];
    for (name, bytes) in files {
        let read = DiagramSession::from_drawio(&bytes);
        let read = read.unwrap_or_else(|error| panic!("{name}: {error:#}"));
        assert_eq!(read.pages().len(), 2, "{name}");
        assert_eq!(self::xml(&read), xml, "{name}");
        // It can be shown as well.
        assert_eq!(parse(&bytes).unwrap().pages.len(), 2, "{name}");
    }
}

#[test]
fn a_pdf_without_a_diagram_says_so() {
    let bomb = zipped(&vec![b'<'; 100 * 1024 * 1024]);
    for (name, bytes) in [
        ("nothing", b"%PDF-1.4".to_vec()),
        ("words", pdf(b"<</Subject (About orders)>>")),
        ("an open end", pdf(b"<</Subject (%3Cmxfile")),
        ("another file", pdf(&stream(FILE, b"a letter"))),
        (
            "a damaged file",
            pdf(&stream(&format!("{FILE}/Filter/FlateDecode"), b"abc")),
        ),
        (
            "too much",
            pdf(&stream(&format!("{FILE}/Filter/FlateDecode"), &bomb)),
        ),
    ] {
        let error = DiagramSession::from_drawio(&bytes).expect_err(name);
        assert_eq!(Refusal::of(&error), Some(Refusal::NoDiagram), "{name}");
        assert!(parse(&bytes).is_err(), "{name}");
    }
}

#[test]
fn a_cut_or_changed_pdf_is_no_trouble() {
    let whole = pdf(&stream(
        &format!("{FILE}/Filter/FlateDecode"),
        &drawio_for_pdf(&drawing()).unwrap(),
    ));
    for end in (0..whole.len()).step_by(7) {
        let _ = DiagramSession::from_drawio(&whole[..end]);
        let mut changed = whole.clone();
        changed[end] ^= 0x15;
        let _ = DiagramSession::from_drawio(&changed);
    }
}

#[test]
fn what_a_diagram_wants_to_run_is_told_for_a_pdf_too() {
    let plugin = xml(&drawing()).replacen("<mxfile", r#"<mxfile plugins="sql""#, 1);
    let direct = ScriptNotice::detect(plugin.as_bytes(), Some("a.drawio"));
    let bytes = pdf(&stream(FILE, plugin.as_bytes()));
    assert!(!direct.is_empty());
    assert_eq!(ScriptNotice::detect(&bytes, Some("a.pdf")), direct);
}

/// The subject can be an object of its own, as every string of a PDF.
#[test]
fn a_subject_can_be_in_its_own_object() {
    let session = drawing();
    let xml = xml(&session);
    let encoded = utf8_percent_encode(&xml, NON_ALPHANUMERIC).to_string();
    let info = "<</Title(a)/Subject 7 0 R/Author(b)>>\nendobj\n17 0 obj\n(About orders)";
    let direct = pdf(format!("{info}\nendobj\n7 0 obj\n({encoded})").as_bytes());
    let packed = "2 0 3 9 <</Title(a)/Subject 7 0 R>>";
    let packed = stream(
        "/Type/ObjStm/N 2/First 8/Filter/FlateDecode",
        &zipped(packed.as_bytes()),
    );
    let packed = [
        &packed[..],
        format!("\nendobj\n7 0 obj\n<{}>", hex(&encoded)).as_bytes(),
    ]
    .concat();
    for (name, bytes) in [("direct", direct), ("packed", pdf(&packed))] {
        let read = DiagramSession::from_drawio(&bytes);
        let read = read.unwrap_or_else(|error| panic!("{name}: {error:#}"));
        assert_eq!(self::xml(&read), xml, "{name}");
    }
    // One step, and only to what is there.
    for objects in [
        "<</Subject 7 0 R>>".to_owned(),
        "<</Subject 7 0 R>>\nendobj\n7 0 obj\n7 0 R".to_owned(),
        format!("<</Subject 7 0 R>>\nendobj\n7 0 obj\n8 0 R\nendobj\n8 0 obj\n({encoded})"),
        format!("<</Subject 7 0 R>>\nendobj\n17 0 obj\n({encoded})"),
    ] {
        let error = DiagramSession::from_drawio(&pdf(objects.as_bytes())).expect_err(&objects);
        assert_eq!(Refusal::of(&error), Some(Refusal::NoDiagram), "{objects}");
    }
}

/// Many files in one PDF take no more than one file may.
#[test]
fn all_streams_share_one_limit() {
    let half = zipped(&vec![b' '; rosoom_core::MAX_DOCUMENT_BYTES / 2 + 1024]);
    let packed = |data: &[u8]| stream(&format!("{FILE}/Filter/FlateDecode"), data);
    let diagram = drawio_for_pdf(&drawing()).unwrap();
    let file = |halves: usize| {
        let mut objects = Vec::new();
        for _ in 0..halves {
            objects.extend(packed(&half));
            objects.extend(b"\nendobj\n5 0 obj\n");
        }
        objects.extend(packed(&diagram));
        pdf(&objects)
    };
    assert_eq!(
        DiagramSession::from_drawio(&file(1)).unwrap().pages().len(),
        2
    );
    let error = DiagramSession::from_drawio(&file(2)).expect_err("two halves");
    assert_eq!(Refusal::of(&error), Some(Refusal::NoDiagram));
}

/// The word in an object without a stream says nothing about the next one.
#[test]
fn a_stream_of_another_object_is_not_taken() {
    let xml = xml(&drawing());
    let mut objects = format!("<<{FILE}>>\nendobj\n5 0 obj\n").into_bytes();
    objects.extend(stream("", xml.as_bytes()));
    let error = DiagramSession::from_drawio(&pdf(&objects)).expect_err("another object");
    assert_eq!(Refusal::of(&error), Some(Refusal::NoDiagram));
}
