// SPDX-License-Identifier: MPL-2.0
//! OpenDocument drawings (`.odg`, `.otg`, `.fodg`), written and read back.
//!
//! An OpenDocument file is checked twice. As Rosoom wrote it, nothing may be
//! lost. As another program sees it, without Rosoom's own copy, the structure
//! has to be there in plain OpenDocument.
use rosoom_core::{
    Arrow, Part,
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

/// A flat drawing of another program with these shapes.
fn flat(shapes: &str) -> String {
    format!(
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:drawing><draw:page draw:name="P">{shapes}</draw:page></office:drawing></office:body></office:document>"#
    )
}

/// The corners of the drawn outline on the page, before it is turned.
fn outline(node: &DiagramNode) -> Vec<(f32, f32)> {
    let drawn = rosoom_core::shapes::geometry(&node.source_style, node.bounds).unwrap();
    let points = drawn.layers[0].path.points();
    points.iter().map(|p| (p.x, p.y)).collect()
}

fn assert_near(found: &[(f32, f32)], expected: &[(f32, f32)], most: f32) {
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for (a, b) in found.iter().zip(expected) {
        let near = (a.0 - b.0).abs() < most && (a.1 - b.1).abs() < most;
        assert!(near, "{found:?} is not {expected:?}");
    }
}

/// The file as another program sees it, without the copy of Rosoom.
fn as_others(session: &DiagramSession) -> DiagramSession {
    open(&resaved(&write_odg(session).unwrap(), false, |xml| xml))
}

#[test]
fn a_leaning_shape_keeps_its_corners() {
    // Half as far to the side as it is high: 2in x 1in at (2in, 2in). As in
    // LibreOffice, the bottom goes to the right for an angle below zero.
    let session = open(
        flat(r#"<draw:rect svg:width="2in" svg:height="1in" draw:transform="skewX(-0.46364761) translate(2in 2in)"><text:p>Lean</text:p></draw:rect>"#)
            .as_bytes(),
    );
    let leaning = node(&session.pages()[0], "Lean");
    let corners = [(192., 192.), (384., 192.), (432., 288.), (240., 288.)];
    assert_near(&outline(leaning), &corners, 0.05);
    assert_eq!(leaning.rotation_deg, 0.);

    let content = text(&write_odg(&session).unwrap(), "content.xml");
    for part in [
        r#"draw:transform="skewX(-0.4636"#,
        "translate(",
        r#"draw:type="non-primitive""#,
        r#"svg:viewBox="0 0 21600 21600""#,
        r#"draw:enhanced-path="M 0 0 L 21600 0"#,
    ] {
        assert!(content.contains(part), "no {part} in {content}");
    }
    let again = as_others(&session);
    let again = node(&again.pages()[0], "Lean");
    assert_near(&outline(again), &corners, 0.1);
    // A draw.io file has the same shape.
    let drawio = write_drawio(&session).unwrap();
    assert!(drawio.contains("shape=stencil("), "{drawio}");
    let drawio = DiagramSession::from_drawio(drawio.as_bytes()).unwrap();
    assert_near(&outline(node(&drawio.pages()[0], "Lean")), &corners, 0.05);
}

#[test]
fn a_shape_can_lean_and_turn() {
    let session = open(
        flat(r#"<draw:ellipse svg:width="2in" svg:height="1in" draw:transform="skewX(-0.3) rotate(-0.5235988) translate(4in 3in)"><text:p>Both</text:p></draw:ellipse>"#)
            .as_bytes(),
    );
    let before = node(&session.pages()[0], "Both");
    assert!((before.rotation_deg - 30.).abs() < 0.01);
    let content = text(&write_odg(&session).unwrap(), "content.xml");
    let start = content.find(r#"draw:transform="skewX("#);
    let transform = &content[start.expect("no skew")..];
    let lean: f32 = transform.split(['(', ')']).nth(1).unwrap().parse().unwrap();
    assert!((lean + 0.3).abs() < 1e-4, "{transform}");
    let transform = &transform[..transform.find(")\"").unwrap()];
    assert!(transform.contains(" rotate(-0.5235"), "{transform}");
    assert!(transform.contains(" translate("), "{transform}");
    let again = as_others(&session);
    let after = node(&again.pages()[0], "Both");
    assert!((after.rotation_deg - before.rotation_deg).abs() < 0.05);
    assert_near(&outline(after), &outline(before), 0.2);
}

/// A rectangle of 2in x 1in with this transform.
fn placed(transform: &str) -> DiagramSession {
    let shape = format!(
        r#"<draw:rect svg:width="2in" svg:height="1in" draw:transform="{transform}"><text:p>Lean</text:p></draw:rect>"#
    );
    open(flat(&shape).as_bytes())
}

/// The corners of the drawn outline where people see them.
fn turned(session: &DiagramSession) -> Vec<(f32, f32)> {
    let node = node(&session.pages()[0], "Lean");
    let b = node.bounds;
    let (x, y) = (b.x + b.w / 2., b.y + b.h / 2.);
    let (sin, cos) = node.rotation_deg.to_radians().sin_cos();
    outline(node)
        .into_iter()
        .map(|(a, b)| (a - x, b - y))
        .map(|(a, b)| (x + a * cos - b * sin, y + a * sin + b * cos))
        .collect()
}

#[test]
fn shapes_lean_the_way_of_libreoffice() {
    for (transform, corners) in [
        (
            "skewX(0.46364761) translate(2in 2in)",
            [(192., 192.), (384., 192.), (336., 288.), (144., 288.)],
        ),
        (
            "skewY(-0.46364761) translate(2in 2in)",
            [(192., 192.), (384., 288.), (384., 384.), (192., 288.)],
        ),
        (
            "skewY(0.46364761) translate(2in 2in)",
            [(192., 192.), (384., 96.), (384., 192.), (192., 288.)],
        ),
        // First it leans, then it turns, then it moves.
        (
            "skewX(-0.3) rotate(-30deg) translate(4in 3in)",
            [
                (384., 288.),
                (550.277, 384.),
                (527.994, 481.986),
                (361.718, 385.986),
            ],
        ),
    ] {
        let session = placed(transform);
        assert_near(&turned(&session), &corners, 0.2);
        assert_near(&turned(&as_others(&session)), &corners, 0.4);
    }
}

#[test]
fn an_angle_can_have_a_unit() {
    let corners = [(192., 192.), (384., 192.), (432., 288.), (240., 288.)];
    for angle in [
        "-0.46364761",
        "-0.46364761rad",
        "-26.565051deg",
        "-29.516724grad",
    ] {
        let session = placed(&format!("skewX({angle}) translate(2in 2in)"));
        assert_near(&turned(&session), &corners, 0.1);
    }
    for angle in ["-0.5235988", "-30deg", "-33.333333grad", "-0.5235988rad"] {
        let session = placed(&format!("rotate({angle}) translate(4in 3in)"));
        let turn = node(&session.pages()[0], "Lean").rotation_deg;
        assert!((turn - 30.).abs() < 0.01, "{angle}: {turn}");
    }
}

/// A custom shape of 2in x 1in at (1in, 1in) with this geometry.
fn custom(geometry: &str) -> (DiagramSession, Vec<Part>) {
    let shape = format!(
        r#"<draw:custom-shape svg:x="1in" svg:y="1in" svg:width="2in" svg:height="1in"><text:p>Go</text:p>{geometry}</draw:custom-shape>"#
    );
    let (session, unshown) = DiagramSession::from_odg(flat(&shape).as_bytes()).unwrap();
    (session, unshown.into_iter().map(|u| u.part).collect())
}

/// A shape that is shown upright does not get the wide box of a leaning one.
#[test]
fn an_upright_shape_keeps_its_own_size() {
    let shape = r#"<draw:custom-shape svg:width="2in" svg:height="1in" draw:transform="skewX(-0.46364761) translate(2in 2in)"><text:p>Down</text:p><draw:enhanced-geometry draw:type="down-arrow"/></draw:custom-shape>"#;
    let (session, unshown) = DiagramSession::from_odg(flat(shape).as_bytes()).unwrap();
    let parts: Vec<_> = unshown.iter().map(|u| &u.part).collect();
    assert_eq!(parts, [&Part::SkewTransform]);
    let down = node(&session.pages()[0], "Down");
    let b = down.bounds;
    assert!((b.w - 192.).abs() < 0.05, "{b:?}");
    let middle = [(b.x + b.w / 2., b.y + b.h / 2.)];
    assert_near(&middle, &[(312., 240.)], 0.05);
    assert_eq!(down.rotation_deg, 90.);
}

#[test]
fn a_path_says_more_than_the_name_of_a_shape() {
    let corners = [
        (96., 96.),
        (230.4, 96.),
        (288., 144.),
        (230.4, 192.),
        (96., 192.),
    ];
    let path =
        r#"svg:viewBox="0 0 100 50" draw:enhanced-path="M 0 0 L 70 0 100 25 70 50 0 50 Z N""#;
    for name in [
        // The standard says that it has no usual outline then.
        "",
        r#"draw:type="rectangle""#,
        r#"draw:type="something-new""#,
        r#"draw:type="right-arrow" draw:modifiers="12000 4000""#,
    ] {
        let (session, unshown) = custom(&format!("<draw:enhanced-geometry {name} {path}/>"));
        assert_eq!(unshown, [], "{name}");
        assert_near(&outline(node(&session.pages()[0], "Go")), &corners, 0.05);
    }
}

#[test]
fn a_shape_without_a_path_is_what_its_name_says() {
    let box_path = r#"draw:enhanced-path="M 0 0 L 21600 0 21600 21600 0 21600 0 0 Z N""#;
    for (geometry, style) in [
        (String::new(), "rounded=0;"),
        ("<draw:enhanced-geometry/>".into(), "rounded=0;"),
        (
            format!(r#"<draw:enhanced-geometry draw:type="rectangle" {box_path}/>"#),
            "rounded=0;",
        ),
        // With the usual values nothing is lost, and nothing is said.
        (
            r#"<draw:enhanced-geometry draw:type="right-arrow" draw:modifiers="16200 5400"/>"#
                .into(),
            "shape=singleArrow;",
        ),
    ] {
        let (session, unshown) = custom(&geometry);
        assert_eq!(unshown, [], "{geometry}");
        let go = node(&session.pages()[0], "Go");
        assert!(go.source_style.contains(style), "{geometry}");
        assert!(!go.source_style.contains("stencil("), "{geometry}");
    }
}

/// A name that is known does not hide the outline that the file says.
#[test]
fn a_literal_path_counts_more_than_a_known_name() {
    let path =
        r#"svg:viewBox="0 0 100 50" draw:enhanced-path="M 50 0 L 100 20 80 50 20 50 0 20 Z N""#;
    let corners = [
        (192., 96.),
        (288., 134.4),
        (249.6, 192.),
        (134.4, 192.),
        (96., 134.4),
    ];
    for name in [
        "diamond",
        "flowchart-decision",
        "flowchart-document",
        "ellipse",
        "ooxml-diamond",
        "down-arrow",
    ] {
        let geometry = format!(r#"<draw:enhanced-geometry draw:type="{name}" {path}/>"#);
        let (session, unshown) = custom(&geometry);
        assert_eq!(unshown, [], "{name}");
        let go = node(&session.pages()[0], "Go");
        assert_near(&outline(go), &corners, 0.05);
        assert_eq!(go.rotation_deg, 0., "{name}");
    }
    // This one has no shape like it in draw.io.
    let (session, unshown) = custom(
        r#"<draw:enhanced-geometry draw:type="right-triangle" draw:enhanced-path="M 0 0 L 21600 21600 0 21600 Z N"/>"#,
    );
    assert_eq!(unshown, []);
    let corners = [(96., 96.), (288., 192.), (96., 192.)];
    assert_near(&outline(node(&session.pages()[0], "Go")), &corners, 0.05);
}

/// The usual outlines are still known by their names, as LibreOffice writes
/// them and wherever they start.
#[test]
fn a_usual_path_keeps_the_known_shape() {
    for (name, path, style) in [
        (
            "diamond",
            "M 10800 0 L 21600 10800 10800 21600 0 10800 10800 0 Z N",
            "rhombus;",
        ),
        (
            "flowchart-decision",
            "M 0 10800 L 10800 0 21600 10800 10800 21600 0 10800 Z N",
            "rhombus;",
        ),
        (
            "rectangle",
            "M 0 21600 L 21600 21600 21600 0 0 0 Z N",
            "rounded=0;",
        ),
        ("ellipse", "U 10800 10800 10800 10800 0 360 Z N", "ellipse;"),
        (
            "flowchart-terminator",
            "M 3470 21600 X 0 10800 3470 0 L 18130 0 X 21600 10800 18130 21600 Z N",
            "rounded=1;arcSize=50;",
        ),
        (
            "flowchart-document",
            "M 0 0 L 21600 0 21600 17360 C 13050 17220 13340 20770 5620 21600 2860 21100 1850 20700 0 20120 Z N",
            "shape=document;",
        ),
        (
            "flowchart-or",
            "U 10800 10800 10800 10800 0 360 Z N M 0 10800 L 21600 10800 N M 10800 0 L 10800 21600 N",
            "shape=orEllipse;",
        ),
    ] {
        let geometry =
            format!(r#"<draw:enhanced-geometry draw:type="{name}" draw:enhanced-path="{path}"/>"#);
        let (session, unshown) = custom(&geometry);
        assert_eq!(unshown, [], "{name}");
        let raw = &node(&session.pages()[0], "Go").source_style;
        assert!(raw.contains(style), "{name}: {}", &**raw);
        assert!(!raw.contains("stencil("), "{name}: {}", &**raw);
    }
}

/// How an outline is painted is a part of it.
#[test]
fn a_usual_path_with_other_paint_is_kept() {
    let geometry = |paint: &str| {
        format!(
            r#"<draw:enhanced-geometry draw:type="diamond" draw:enhanced-path="M 10800 0 L 21600 10800 10800 21600 0 10800 Z {paint} N"/>"#
        )
    };
    for (paint, filled, lined) in [("F", false, true), ("S", true, false)] {
        let (session, unshown) = custom(&geometry(paint));
        assert_eq!(unshown, [], "{paint}");
        let go = node(&session.pages()[0], "Go");
        let raw = &go.source_style;
        assert!(raw.contains("shape=stencil("), "{paint}: {}", &**raw);
        let drawn = rosoom_core::shapes::geometry(raw, go.bounds).unwrap();
        let layer = &drawn.layers[0];
        assert_eq!(
            (layer.fill.is_some(), layer.stroke.is_some()),
            (filled, lined),
            "{paint}"
        );
    }
}

/// A shape without a fill or a line is still the shape that it was, although
/// its path says so as well.
#[test]
fn a_shape_without_paint_keeps_its_name() {
    let look = |id: &str, shape: &str, paint: &str, y: u32| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="{shape}{paint}" vertex="1" parent="1"><mxGeometry x="40" y="{y}" width="160" height="80" as="geometry"/></mxCell>"#
        )
    };
    let hexagon = "shape=hexagon;perimeter=hexagonPerimeter2;";
    let cells = [
        look("Lines", hexagon, "fillColor=none;strokeColor=#0369A1;", 40),
        look("Color", hexagon, "fillColor=#BAE6FD;strokeColor=none;", 140),
        look("Disk", "shape=cylinder3;size=15;", "fillColor=none;", 240),
    ]
    .concat();
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    );
    let again = as_others(&DiagramSession::from_drawio(xml.as_bytes()).unwrap());
    for (label, style) in [
        ("Lines", "shape=hexagon;"),
        ("Color", "shape=hexagon;"),
        ("Disk", "shape=cylinder3;"),
    ] {
        let raw = &node(&again.pages()[0], label).source_style;
        assert!(raw.contains(style), "{label}: {}", &**raw);
    }
}

/// `count` equations of a custom shape.
fn equations(count: usize) -> String {
    (0..count)
        .map(|i| format!(r#"<draw:equation draw:name="f{i}" draw:formula="left+{i}"/>"#))
        .collect()
}

/// Rosoom calculates nothing, so it does not say that nothing is lost.
#[test]
fn what_is_calculated_is_told_for_a_known_name() {
    for (name, modifiers, path, count) in [
        // LibreOffice has no equations for these.
        ("pentagon", "", "M ?f0 0 L 21600 8260 0 8260 Z N", 1),
        ("flowchart-decision", "", "M ?f0 0 L 21600 10800 Z N", 1),
        ("rectangle", "", "M ?f0 0 L 21600 10800 Z N", 1),
        ("star5", "", "M ?f0 0 L 21600 10800 Z N", 0),
        // It has some for these, but they can be others.
        ("hexagon", "5400", "M ?f0 0 L ?f1 0 Z N", 5),
        ("flowchart-alternate-process", "", "M ?f0 0 L ?f1 0 Z N", 8),
        ("right-arrow", "16200 5400", "M ?f0 0 L ?f1 0 Z N", 8),
        ("right-arrow", "16200 5400", "M 0 $1 L $0 $1 Z N", 0),
        ("ooxml-hexagon", "25000 115470", "M ?f0 0 L ?f1 0 Z N", 24),
        ("round-rectangle", "3600", "M ?f7 0 X 0 ?f8 Z N", 0),
        // These have other values.
        ("hexagon", "5400 7", "M ?f0 0 L ?f1 0 Z N", 5),
        ("flowchart-document", "5400", "M ?f0 0 L ?f1 0 Z N", 0),
        // This path has a step that is not known here.
        ("diamond", "", "M 0 0 V 1 2 3 4 5 6 7 8 N", 0),
    ] {
        let geometry = format!(
            r#"<draw:enhanced-geometry draw:type="{name}" draw:modifiers="{modifiers}" draw:enhanced-path="{path}">{}</draw:enhanced-geometry>"#,
            equations(count)
        );
        let (session, unshown) = custom(&geometry);
        assert_eq!(unshown, [Part::CustomGeometry], "{geometry}");
        // It is shown as the shape that the name means.
        let raw = &node(&session.pages()[0], "Go").source_style;
        assert!(!raw.contains("stencil("), "{geometry}");
    }
    let geometry = format!(
        r#"<draw:enhanced-geometry draw:type="hexagon">{}</draw:enhanced-geometry>"#,
        equations(1)
    );
    let (session, unshown) = custom(&geometry);
    assert_eq!(unshown, [Part::CustomGeometry]);
    let raw = &node(&session.pages()[0], "Go").source_style;
    assert!(raw.contains("shape=hexagon;"), "{}", &**raw);
}

#[test]
fn an_adjusted_shape_that_is_calculated_is_told() {
    for geometry in [
        r#"draw:type="round-rectangle" draw:modifiers="10000" draw:enhanced-path="M ?f7 0 X 0 ?f8 Z N""#,
        r#"draw:type="right-arrow" draw:modifiers="5000 9000" draw:enhanced-path="M 0 $1 L $0 $1 Z N""#,
    ] {
        let (_, unshown) = custom(&format!("<draw:enhanced-geometry {geometry}/>"));
        assert_eq!(unshown, [Part::CustomGeometry], "{geometry}");
    }
}

#[test]
fn a_custom_outline_of_another_program_is_kept() {
    let arrow = r#"<draw:custom-shape svg:x="1in" svg:y="1in" svg:width="2in" svg:height="1in"><text:p>Go</text:p><draw:enhanced-geometry draw:type="non-primitive" svg:viewBox="0 0 100 50" draw:enhanced-path="M 0 0 L 70 0 100 25 70 50 0 50 Z N"/></draw:custom-shape>"#;
    let session = open(flat(arrow).as_bytes());
    let corners = [
        (96., 96.),
        (230.4, 96.),
        (288., 144.),
        (230.4, 192.),
        (96., 192.),
    ];
    assert_near(&outline(node(&session.pages()[0], "Go")), &corners, 0.05);
    let again = as_others(&session);
    assert_near(&outline(node(&again.pages()[0], "Go")), &corners, 0.1);
}

#[test]
fn a_calculated_outline_is_still_told() {
    for path in ["M ?f0 0 L 100 50 Z N", "M 0 0 V 1 2 3 4 5 6 7 8 N"] {
        let shape = format!(
            r#"<draw:custom-shape svg:x="1in" svg:y="1in" svg:width="2in" svg:height="1in"><text:p>Sum</text:p><draw:enhanced-geometry draw:type="non-primitive" draw:enhanced-path="{path}"/></draw:custom-shape>"#
        );
        let (session, unshown) = DiagramSession::from_odg(flat(&shape).as_bytes()).unwrap();
        assert_eq!(unshown.len(), 1, "{path}: {unshown:?}");
        assert_eq!(node(&session.pages()[0], "Sum").bounds.w, 192.);
    }
}
