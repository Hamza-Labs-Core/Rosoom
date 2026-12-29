// SPDX-License-Identifier: MPL-2.0
//! OpenDocument drawings (`.odg`, `.otg`, `.fodg`), written and read back.
//!
//! An OpenDocument file is checked twice. As Rosoom wrote it, nothing may be
//! lost. As another program sees it, without Rosoom's own copy, the structure
//! has to be there in plain OpenDocument.
use rosoom_core::{
    Arrow,
    edit::{DiagramEdge, DiagramNode, DiagramPage, DiagramSession, NodeKind, Port},
    parse,
    write::{write_drawio, write_fodg, write_odg, write_otg},
};
use std::io::{Cursor, Read, Write};

const DRAWING: &str = "application/vnd.oasis.opendocument.graphics";
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// Two pages with every kind of thing the format has a word for.
fn sample() -> DiagramSession {
    let vertex = |id: &str, parent: &str, label: &str, style: &str, b: [i32; 4]| {
        format!(
            r##"<mxCell id="{id}" parent="{parent}" vertex="1" value="{label}" style="{style}"><mxGeometry x="{}" y="{}" width="{}" height="{}" as="geometry"/></mxCell>"##,
            b[0], b[1], b[2], b[3]
        )
    };
    let look = "whiteSpace=wrap;html=0;fillColor=#BAE6FD;strokeColor=#0369A1;strokeWidth=2;fontSize=16;fontColor=#0F172A;";
    let mut cells = String::new();
    for (id, label, shape, b) in [
        ("rect", "Rectangle", "rounded=0;", [40, 40, 160, 60]),
        ("oval", "Ellipse", "ellipse;", [240, 40, 160, 60]),
        ("choice", "قرار", "rhombus;", [440, 40, 160, 80]),
        (
            "store",
            "Cylinder",
            "shape=cylinder3;size=15;",
            [640, 40, 100, 90],
        ),
        (
            "hex",
            "Hexagon",
            "shape=hexagon;perimeter=hexagonPerimeter2;",
            [40, 160, 160, 60],
        ),
        (
            "data",
            "Parallelogram",
            "shape=parallelogram;perimeter=parallelogramPerimeter;",
            [240, 160, 160, 60],
        ),
        ("actor", "Actor", "shape=umlActor;", [440, 160, 40, 80]),
        (
            "say",
            "Callout",
            "shape=callout;perimeter=calloutPerimeter;",
            [640, 160, 160, 90],
        ),
    ] {
        cells.push_str(&vertex(id, "1", label, &format!("{shape}{look}"), b));
    }
    cells.push_str(&vertex(
        "turned",
        "1",
        "Turned",
        &format!("rounded=0;{look}rotation=30;dashed=1;"),
        [40, 300, 160, 60],
    ));
    cells.push_str(&vertex(
        "words",
        "1",
        "ملاحظة حرة",
        "text;html=0;align=right;verticalAlign=top;fontSize=20;textDirection=rtl;fillColor=none;strokeColor=none;",
        [240, 300, 200, 40],
    ));
    cells.push_str(&vertex(
        "lane",
        "1",
        "Lane",
        "swimlane;startSize=30;fillColor=#E2E8F0;strokeColor=#334155;",
        [500, 300, 300, 200],
    ));
    cells.push_str(&vertex(
        "inlane",
        "lane",
        "In the lane",
        look,
        [40, 60, 120, 60],
    ));
    cells.push_str(&vertex("both", "1", "", "group;", [40, 420, 300, 100]));
    cells.push_str(&vertex("left", "both", "Left", look, [0, 0, 120, 100]));
    cells.push_str(&vertex("right", "both", "Right", look, [180, 0, 120, 100]));
    cells.push_str(&vertex(
        "photo",
        "1",
        "",
        &format!("shape=image;imageAspect=0;image=data:image/png,{PNG};"),
        [860, 40, 80, 80],
    ));
    cells.push_str(&vertex(
        "noted",
        "notes",
        "On a layer",
        look,
        [860, 160, 120, 60],
    ));
    for (id, label, from, to, style, points) in [
        (
            "e1",
            "نعم",
            "rect",
            "oval",
            "edgeStyle=orthogonalEdgeStyle;exitX=1;exitY=0.5;entryX=0;entryY=0.5;strokeColor=#DC2626;strokeWidth=3;endArrow=block;startArrow=diamond;",
            "",
        ),
        (
            "e2",
            "",
            "choice",
            "store",
            "dashed=1;strokeColor=#16A34A;endArrow=open;exitX=0.75;exitY=0.25;",
            "",
        ),
        (
            "e3",
            "bends",
            "hex",
            "data",
            "edgeStyle=orthogonalEdgeStyle;endArrow=none;exitX=0.5;exitY=1;entryX=0.5;entryY=1;",
            r#"<Array as="points"><mxPoint x="120" y="260"/><mxPoint x="320" y="260"/></Array>"#,
        ),
        ("e4", "", "left", "right", "curved=1;endArrow=oval;", ""),
    ] {
        cells.push_str(&format!(
            r#"<mxCell id="{id}" parent="1" edge="1" value="{label}" source="{from}" target="{to}" style="{style}"><mxGeometry relative="1" as="geometry">{points}</mxGeometry></mxCell>"#
        ));
    }
    let xml = format!(
        r##"<mxfile><diagram id="first" name="نظرة عامة"><mxGraphModel pageWidth="1200" pageHeight="800" background="#F8FAFC"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="notes" parent="0" value="ملاحظات" style="locked=1;"/>{cells}</root></mxGraphModel></diagram><diagram id="second" name="Details"><mxGraphModel pageWidth="600" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><object id="go" label="Back" link="data:page/id,first"><mxCell parent="1" vertex="1" style="rounded=1;arcSize=20;"><mxGeometry x="60" y="60" width="200" height="100" as="geometry"/></mxCell></object><mxCell id="free" parent="1" edge="1" style="endArrow=classic;"><mxGeometry relative="1" as="geometry"><mxPoint x="60" y="240" as="sourcePoint"/><mxPoint x="360" y="300" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"##
    );
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

fn entries(bytes: &[u8]) -> Vec<(String, bool, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut file = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            let stored = file.compression() == zip::CompressionMethod::Stored;
            (file.name().unwrap().to_string(), stored, data)
        })
        .collect()
}

fn text(bytes: &[u8], part: &str) -> String {
    let found = entries(bytes).into_iter().find(|e| e.0 == part);
    String::from_utf8(found.expect(part).2).unwrap()
}

/// The package as another program would leave it: with this change to its
/// content, and with or without the parts it does not know.
fn resaved(bytes: &[u8], keep: bool, change: impl Fn(String) -> String) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, stored, data) in entries(bytes) {
        if !keep && name.starts_with("Rosoom/") {
            continue;
        }
        let method = if stored {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        out.start_file(
            name.as_str(),
            zip::write::SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        if name == "content.xml" {
            out.write_all(change(String::from_utf8(data).unwrap()).as_bytes())
                .unwrap();
        } else {
            out.write_all(&data).unwrap();
        }
    }
    out.finish().unwrap().into_inner()
}

fn open(bytes: &[u8]) -> DiagramSession {
    let (session, unshown) = DiagramSession::from_odg(bytes).unwrap();
    assert!(unshown.is_empty(), "{unshown:?}");
    session
}

fn node<'a>(page: &'a DiagramPage, label: &str) -> &'a DiagramNode {
    let found = page.nodes.iter().find(|n| n.label == label);
    found.unwrap_or_else(|| panic!("no shape {label}"))
}

fn edge_between<'a>(page: &'a DiagramPage, from: &str, to: &str) -> &'a DiagramEdge {
    let (from, to) = (node(page, from).id, node(page, to).id);
    page.edges
        .iter()
        .find(|e| {
            e.from_node.is_some_and(|(id, _)| id == from)
                && e.to_node.is_some_and(|(id, _)| id == to)
        })
        .expect("the connector is attached at both ends")
}

/// What has to survive in plain OpenDocument, without Rosoom's own copy.
fn assert_structure(before: &DiagramSession, after: &DiagramSession) {
    assert_eq!(before.pages().len(), after.pages().len());
    for (a, b) in before.pages().iter().zip(after.pages()) {
        assert_eq!(a.name, b.name);
        assert!((a.width - b.width).abs() < 0.1 && (a.height - b.height).abs() < 0.1);
        assert_eq!(a.background_color(), b.background_color(), "{}", a.name);
        assert_eq!(a.edges.len(), b.edges.len(), "{}", a.name);
        assert_eq!(a.nodes.len(), b.nodes.len(), "{}", a.name);
        for n in a.nodes.iter().filter(|n| !n.label.is_empty()) {
            let m = node(b, &n.label);
            for (x, y) in [
                (n.bounds.x, m.bounds.x),
                (n.bounds.y, m.bounds.y),
                (n.bounds.w, m.bounds.w),
                (n.bounds.h, m.bounds.h),
            ] {
                assert!((x - y).abs() < 0.2, "{}: {x} is now {y}", n.label);
            }
            assert_eq!(n.kind, m.kind, "{}", n.label);
            assert!((n.rotation_deg - m.rotation_deg).abs() < 0.1, "{}", n.label);
            assert_eq!(n.fill, m.fill, "{}", n.label);
            if n.kind != NodeKind::TextBox {
                assert_eq!(n.stroke, m.stroke, "{}", n.label);
                assert!((n.stroke_width - m.stroke_width).abs() < 0.05);
            }
            assert!((n.font_size - m.font_size).abs() < 0.6, "{}", n.label);
            assert_eq!(n.group_id.is_some(), m.group_id.is_some(), "{}", n.label);
        }
    }
    let page = &after.pages()[0];
    // Which shape is which is in the file, not only how it looks.
    for (label, style) in [
        ("Hexagon", "hexagon"),
        ("Actor", "umlActor"),
        ("Callout", "callout"),
        ("Lane", "swimlane"),
    ] {
        let raw = &node(page, label).source_style;
        assert!(raw.contains(style), "{label}: {}", &**raw);
    }
    assert!(node(page, "Turned").source_style.contains("dashed=1"));
    // Arabic runs from right to left, and says so.
    assert_eq!(node(page, "قرار").rtl, Some(true));
    assert_eq!(node(page, "ملاحظة حرة").rtl, Some(true));
    // A container still holds its shapes.
    let lane = node(page, "Lane").id;
    assert_eq!(node(page, "In the lane").group_id, Some(lane));
    let pair = node(page, "Left").group_id;
    assert!(pair.is_some() && pair == node(page, "Right").group_id);
    // Layers, with what is on them.
    let layer = page.layers.iter().position(|l| l.name == "ملاحظات").unwrap();
    assert!(page.layers[layer].locked && !page.layers[layer].hidden);
    assert_eq!(node(page, "On a layer").layer, layer);

    let e = edge_between(page, "Rectangle", "Ellipse");
    assert_eq!(e.from_node.unwrap().1, Port::East);
    assert_eq!(e.to_node.unwrap().1, Port::West);
    assert_eq!((e.label.as_str(), e.rtl), ("نعم", Some(true)));
    assert!(e.orthogonal && !e.curved);
    assert_eq!(e.stroke.color, [0xDC, 0x26, 0x26, 255]);
    assert!((e.stroke.width - 3.).abs() < 0.05);
    assert!(e.stroke.start_arrow && e.stroke.end_arrow);
    assert_eq!(e.stroke.start_kind, Arrow::Diamond);

    let e = edge_between(page, "قرار", "Cylinder");
    assert!(!e.orthogonal && !e.stroke.dash.is_empty());
    assert_eq!(e.stroke.end_kind, Arrow::Open);
    assert!(!e.stroke.start_arrow);
    let (x, y) = e.from_node.unwrap().1.drawio_ratio();
    assert!((x - 0.75).abs() < 0.001 && (y - 0.25).abs() < 0.001);
    assert_eq!(e.to_node.unwrap().1, Port::Floating);

    let e = edge_between(page, "Hexagon", "Parallelogram");
    assert!(!e.stroke.end_arrow);
    assert_eq!(e.waypoints.len(), 2);
    for (a, b) in e.waypoints.iter().zip([(120., 260.), (320., 260.)]) {
        assert!((a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5, "{a:?}");
    }

    let e = edge_between(page, "Left", "Right");
    assert!(e.curved);
    assert_eq!(e.stroke.end_kind, Arrow::Oval);

    let free = &after.pages()[1].edges[0];
    assert_eq!((free.from_node, free.to_node), (None, None));
    let (from, to) = (free.from_point.unwrap(), free.to_point.unwrap());
    assert!((from.0 - 60.).abs() < 0.1 && (from.1 - 240.).abs() < 0.1);
    assert!((to.0 - 360.).abs() < 0.1 && (to.1 - 300.).abs() < 0.1);
    assert_eq!(after.pages()[1].links().len(), 1, "a link to a page");
}

#[test]
fn an_odg_package_is_laid_out_as_the_standard_asks() {
    let session = sample();
    let bytes = write_odg(&session).unwrap();
    let parts = entries(&bytes);
    // The type comes first and uncompressed, for programs that look at bytes.
    assert_eq!(parts[0].0, "mimetype");
    assert!(parts[0].1, "the type is not compressed");
    assert_eq!(parts[0].2, DRAWING.as_bytes());
    assert_eq!(&bytes[30..38], b"mimetype");
    assert_eq!(&bytes[38..38 + DRAWING.len()], DRAWING.as_bytes());

    let manifest = text(&bytes, "META-INF/manifest.xml");
    for (name, ..) in &parts {
        let listed = manifest.contains(&format!("manifest:full-path=\"{name}\""));
        let own = name == "mimetype" || name == "META-INF/manifest.xml";
        assert_eq!(listed, !own, "{name}");
    }
    for needed in ["content.xml", "styles.xml", "meta.xml"] {
        let xml = text(&bytes, needed);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let root = doc.root_element();
        let version = root.attributes().find(|a| a.name() == "version");
        assert_eq!(version.unwrap().value(), "1.3", "{needed}");
    }
    assert!(
        parts
            .iter()
            .any(|p| p.0.starts_with("Pictures/") && p.0.ends_with(".png"))
    );

    let content = text(&bytes, "content.xml");
    for word in [
        "<draw:page ",
        "<draw:rect ",
        "<draw:ellipse ",
        "<draw:custom-shape ",
        "<draw:frame ",
        "<draw:text-box",
        "<draw:g",
        "<draw:connector ",
        "draw:start-shape=",
        "draw:end-shape=",
        "draw:start-glue-point=",
        "<draw:glue-point ",
        "draw:type=\"diamond\"",
        "draw:type=\"can\"",
        "draw:enhanced-path=",
        "style:writing-mode=\"rl-tb\"",
        "draw:transform=\"rotate(",
    ] {
        assert!(content.contains(word), "{word}");
    }
}

#[test]
fn an_odg_file_loses_nothing_that_drawio_keeps() {
    let session = sample();
    let plain = DiagramSession::from_drawio(write_drawio(&session).unwrap().as_bytes()).unwrap();
    for bytes in [
        write_odg(&session).unwrap(),
        write_otg(&session).unwrap(),
        write_fodg(&session).unwrap().into_bytes(),
    ] {
        let reopened = open(&bytes);
        assert_eq!(reopened.pages(), plain.pages());
        // The preview shows the same as the editor.
        assert_eq!(
            parse(&bytes).unwrap().pages.len(),
            session.pages().len(),
            "seen without the editor"
        );
    }
}

#[test]
fn other_programs_get_the_whole_structure() {
    let session = sample();
    let odg = resaved(&write_odg(&session).unwrap(), false, |s| s);
    assert_structure(&session, &open(&odg));
    let fodg = write_fodg(&session).unwrap();
    assert!(fodg.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(fodg.contains(&format!("office:mimetype=\"{DRAWING}\"")));
    assert!(
        fodg.contains("<office:binary-data>"),
        "the picture is in it"
    );
    let changed = fodg.replacen("?>", "?><!-- saved elsewhere -->", 1);
    assert_structure(&session, &open(changed.as_bytes()));
}

#[test]
fn a_change_made_in_another_program_is_never_undone() {
    let session = sample();
    let rename = |xml: String| {
        assert!(xml.contains("Cylinder"));
        xml.replace("Cylinder", "Changed elsewhere")
    };
    let odg = resaved(&write_odg(&session).unwrap(), true, rename);
    let fodg = write_fodg(&session).unwrap();
    // Only what is seen changes. Rosoom's own copy is as it was.
    let fodg = fodg.replacen("Cylinder", "Changed elsewhere", 1);
    for bytes in [odg, fodg.into_bytes()] {
        let reopened = open(&bytes);
        node(&reopened.pages()[0], "Changed elsewhere");
        assert!(
            reopened.pages()[0]
                .nodes
                .iter()
                .all(|n| n.label != "Cylinder")
        );
    }
}

#[test]
fn the_same_diagram_gives_the_same_bytes() {
    let session = sample();
    assert_eq!(write_odg(&session).unwrap(), write_odg(&session).unwrap());
    assert_eq!(write_fodg(&session).unwrap(), write_fodg(&session).unwrap());
    let again = sample();
    assert_eq!(write_odg(&session).unwrap(), write_odg(&again).unwrap());
}

#[test]
fn a_template_says_that_it_is_one() {
    let bytes = write_otg(&sample()).unwrap();
    let kind = format!("{DRAWING}-template");
    assert_eq!(entries(&bytes)[0].2, kind.as_bytes());
    assert!(text(&bytes, "META-INF/manifest.xml").contains(&kind));
}

#[test]
fn labels_names_and_links_cannot_leave_their_place() {
    let hostile = r#""/><draw:page draw:name="x"/> & ]]> <script>&amp; '\u{1}"#;
    let mut session = DiagramSession::new_blank(800., 600.).unwrap();
    let bounds = rosoom_core::Box2::new(40., 40., 200., 80.);
    let id = session
        .add_node(
            0,
            NodeKind::Rectangle,
            bounds,
            format!("{hostile}\n  two  spaces\tand a tab"),
        )
        .unwrap();
    session.rename_page(0, "\"/><b> & صفحة").unwrap();
    let mut data = session.cell_data(0, id).unwrap();
    data.entries
        .push(("link".into(), "javascript:alert(1)".into()));
    session
        .set_data(
            0,
            rosoom_core::edit::DataChange {
                cell: Some((id, data)),
                ..Default::default()
            },
        )
        .unwrap();
    let label = session.pages()[0].nodes[0].label.clone();

    let odg = write_odg(&session).unwrap();
    let content = text(&odg, "content.xml");
    let doc = roxmltree::Document::parse(&content).unwrap();
    let count = |name: &str| {
        doc.descendants()
            .filter(|n| n.tag_name().name() == name)
            .count()
    };
    assert_eq!((count("page"), count("script"), count("b")), (1, 0, 0));
    assert!(!content.contains("javascript:"), "a script is no link");

    let fodg = write_fodg(&session).unwrap();
    let changed = fodg.replacen("?>", "?><!-- saved elsewhere -->", 1);
    for bytes in [resaved(&odg, false, |s| s), changed.into_bytes()] {
        let reopened = open(&bytes);
        assert_eq!(reopened.pages().len(), 1);
        assert_eq!(reopened.pages()[0].name, session.pages()[0].name);
        // Spaces, tabs and line ends stay where they are. Control characters
        // are not allowed in XML at all.
        let expected: String = label
            .chars()
            .filter(|c| *c >= ' ' || matches!(c, '\n' | '\t'))
            .collect();
        assert_eq!(reopened.pages()[0].nodes[0].label, expected);
    }
}

#[test]
fn a_flat_drawing_opens_and_other_flat_documents_do_not() {
    let flat = |body: &str| {
        format!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"><office:body>{body}</office:body></office:document>"#
        )
    };
    let drawing = flat(
        r#"<office:drawing><draw:page draw:name="P"><draw:rect svg:x="1cm" svg:y="1cm" svg:width="4cm" svg:height="2cm"/></draw:page></office:drawing>"#,
    );
    assert_eq!(parse(drawing.as_bytes()).unwrap().pages.len(), 1);
    assert_eq!(open(drawing.as_bytes()).pages()[0].nodes.len(), 1);
    // A drawing that nobody has drawn in yet is an empty page.
    let empty = flat("<office:drawing/>");
    assert_eq!(open(empty.as_bytes()).pages().len(), 1);
    // A letter or a table is no drawing.
    for body in ["<office:text/>", "<office:spreadsheet/>"] {
        assert!(parse(flat(body).as_bytes()).is_err());
        assert!(DiagramSession::from_odg(flat(body).as_bytes()).is_err());
    }
}

#[test]
fn a_damaged_own_copy_is_ignored() {
    let session = sample();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, _, data) in entries(&write_odg(&session).unwrap()) {
        out.start_file(name.as_str(), options).unwrap();
        if name.ends_with(".drawio") {
            out.write_all(b"<mxfile><diagram").unwrap();
        } else {
            out.write_all(&data).unwrap();
        }
    }
    let bytes = out.finish().unwrap().into_inner();
    assert_structure(&session, &open(&bytes));
}

#[test]
fn a_connector_from_another_program_keeps_its_bends() {
    // LibreOffice writes the path in hundredths of a millimetre, from the
    // corner of the page, and a view box that has only its size.
    let flat = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"><office:body><office:drawing><draw:page draw:name="P"><draw:connector svg:x1="2.54cm" svg:y1="2.54cm" svg:x2="7.62cm" svg:y2="5.08cm" svg:d="M2540 2540h2540v2540h2540" svg:viewBox="0 0 5081 2541"/></draw:page></office:drawing></office:body></office:document>"#;
    let session = open(flat.as_bytes());
    let bends = &session.pages()[0].edges[0].waypoints;
    assert_eq!(bends.len(), 2, "{bends:?}");
    for (a, b) in bends.iter().zip([(192., 96.), (192., 192.)]) {
        assert!((a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5, "{a:?}");
    }
}
