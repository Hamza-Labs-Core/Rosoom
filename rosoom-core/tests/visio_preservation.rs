// SPDX-License-Identifier: MPL-2.0
#[path = "support/vsdx.rs"]
mod vsdx;

use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Port},
    parse,
};
use std::io::{Cursor, Read};
use vsdx::{BOX, Drawing, outline, shape};

fn live(bytes: &[u8]) -> DiagramSession {
    let doc = parse(bytes).unwrap();
    DiagramSession::convert_visio(doc.pages.iter(), true, |_, b| {
        let mut png = Cursor::new(vec![]);
        image::RgbaImage::new(2, 2).write_to(&mut png, image::ImageFormat::Png)?;
        Ok((b, png.into_inner()))
    })
    .unwrap()
}

fn read(bytes: &[u8], path: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name(path).unwrap().read_to_string(&mut xml).unwrap();
    xml
}

const EXTRA: &str =
    "<Section N='User'><Row N='Test'><Cell N='Value' V='7' F='Width+5'/></Row></Section>";
const PAGE: &str = "visio/pages/page1.xml";

#[test]
fn opaque_parts_relationships_and_unedited_groups_survive_verbatim() {
    let inner = shape(
        "ID='52' MasterShape='9'",
        (1., 1.),
        (1., 1.),
        &outline(0, &[], BOX),
    );
    let group = shape(
        "ID='17' Type='Group' Master='4'",
        (2., 2.),
        (2., 2.),
        &format!("{EXTRA}<Shapes>{inner}</Shapes>"),
    );
    let multi = shape(
        "ID='77'",
        (6., 3.),
        (2., 2.),
        &(outline(0, &[], BOX) + &outline(1, &[], BOX)),
    );
    let page = format!("<PageContents><Shapes>{group}{multi}</Shapes></PageContents>");
    let parts: Vec<(&str,&[u8])> = vec![
        ("visio/document.xml", b"<VisioDocument><Colors/><DocumentSettings/><StyleSheets/><FaceNames/><DocumentSheet/></VisioDocument>"),
        ("visio/pages/pages.xml", b"<Pages><Page ID='91' Name='A'><Rel id='pg'/></Page></Pages>"),
        ("visio/pages/_rels/pages.xml.rels", b"<Relationships><Relationship Id='pg' Target='page1.xml'/></Relationships>"),
        ("visio/pages/_rels/page1.xml.rels", b"<Relationships><Relationship Id='rId5' Target='../media/photo.png'/></Relationships>"),
        ("_rels/.rels", b"<Relationships><Relationship Id='doc' Target='visio/document.xml'/></Relationships>"),
        ("visio/_rels/document.xml.rels", b"<Relationships><Relationship Id='m' Target='masters/masters.xml'/></Relationships>"),
        ("[Content_Types].xml", b"<Types><Default Extension='bin' ContentType='application/octet-stream'/><Override PartName='/visio/document.xml' ContentType='application/vnd.ms-visio.template.main+xml'/></Types>"),
        ("visio/masters/masters.xml", b"<Masters/>"),
        ("visio/masters/master4.xml", b"<MasterContents/>"),
        ("visio/masters/_rels/master4.xml.rels", b"<Relationships/>"),
        ("visio/media/photo.png", b"opaque"),
        ("visio/embeddings/object.bin", b"embedded"),
        ("visio/windows.xml", b"<Windows/>"),
        ("docProps/core.xml", b"<properties/>"),
        ("customXml/nested/meta.xml", b"<meta/>"),
        ("visio/theme/theme1.xml", b"<theme/>"),
        ("visio/vbaProject.bin", b"macro"),
        (PAGE, page.as_bytes()),
    ];
    let bytes = vsdx::zip(&parts);
    let mut session = live(&bytes);
    let saved = session.write_vsdx(Some(&bytes)).unwrap();
    for (name, data) in parts {
        assert_eq!(read(&saved, name).as_bytes(), data, "{name}");
    }
    session
        .add_node(0, NodeKind::Ellipse, Box2::new(30., 30., 60., 60.), "new")
        .unwrap();
    let saved = session.write_vsdx(Some(&bytes)).unwrap();
    let xml = read(&saved, PAGE);
    assert!(xml.contains(&group) && xml.contains(&multi));
    assert!(!xml.contains("ForeignData"));
}

#[test]
fn only_edited_cells_override_a_master_and_formulas() {
    let body = outline(0, &[], BOX)
        + EXTRA
        + "<Cell N='LineWeight' V='0.02' F='Height/50'/><Text>Old</Text>";
    let node = shape(
        "ID='42' Master='8' LineStyle='3' FillStyle='2' TextStyle='7'",
        (2., 2.),
        (2., 1.),
        &body,
    );
    let bytes = Drawing::default()
        .master(
            8,
            &shape("ID='1'", (1., 1.), (2., 1.), &outline(0, &[], BOX)),
        )
        .page("ID='9' Name='Plan'", "", &node)
        .write();
    let mut session = live(&bytes);
    let id = session.pages()[0].nodes[0].id;
    session.move_node(0, id, 96., -48.).unwrap();
    session
        .set_node_label(0, id, "New & revised", None)
        .unwrap();
    session
        .set_node_style(0, id, Some(Some([18, 52, 86, 255])), None, None)
        .unwrap();
    session.rotate_node(0, id, 30.).unwrap();
    let saved = session.write_vsdx(Some(&bytes)).unwrap();
    let xml = read(&saved, PAGE);
    for kept in [
        EXTRA,
        "F='Height/50'",
        "F='Width*0.5'",
        "New &amp; revised",
        "#123456",
        "Master='8' LineStyle='3' FillStyle='2' TextStyle='7'",
    ] {
        assert!(xml.contains(kept), "{kept}: {xml}");
    }
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let cell = |key| {
        doc.descendants()
            .find(|n| n.attribute("N") == Some(key))
            .unwrap()
            .attribute("V")
            .unwrap()
            .parse::<f32>()
            .unwrap()
    };
    assert_eq!((cell("PinX"), cell("PinY")), (3., 2.5));
    assert!((cell("Angle") + 30f32.to_radians()).abs() < 0.0001);
    assert_eq!(
        read(&saved, "visio/masters/master8.xml"),
        read(&bytes, "visio/masters/master8.xml")
    );
}

#[test]
fn page_changes_follow_original_relationships_and_shape_ids() {
    let a = shape("ID='4'", (2., 2.), (2., 1.), &outline(0, &[], BOX));
    let b = shape("ID='76'", (5., 2.), (2., 1.), &outline(0, &[], BOX));
    let bytes = Drawing::default()
        .page("ID='15' Name='First'", "", &a)
        .page("ID='27' Name='Delete'", "", &b)
        .page("ID='61' Name='Last'", "", &(a.clone() + &b))
        .write();
    let mut session = live(&bytes);
    session.delete_page(1).unwrap();
    session.move_page(1, 0).unwrap();
    session.rename_page(0, "A & B").unwrap();
    let ids: Vec<_> = session.pages()[0].nodes.iter().map(|n| n.id).collect();
    session.delete_node(0, ids[1]).unwrap();
    let new = session
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(400., 200., 96., 96.),
            "added",
        )
        .unwrap();
    session
        .add_edge(0, (ids[0], Port::East), (new, Port::West), false, "")
        .unwrap();
    session.add_page("New", 800., 600.).unwrap();
    let saved = session.write_vsdx(Some(&bytes)).unwrap();
    let pages = read(&saved, "visio/pages/pages.xml");
    let doc = roxmltree::Document::parse(&pages).unwrap();
    let ids: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("Page"))
        .map(|n| n.attribute("ID").unwrap())
        .collect();
    assert_eq!(&ids[..2], ["61", "15"]);
    assert!(!ids.contains(&"27"));
    assert_eq!(
        read(&saved, "visio/pages/page3.xml"),
        read(&bytes, "visio/pages/page3.xml")
    );
    assert!(!read(&saved, "visio/pages/_rels/pages.xml.rels").contains("page2.xml"));
    let xml = read(&saved, PAGE);
    assert!(!xml.contains("ID='76'"));
    assert!(xml.contains("ToSheet=\"4\""));
    let reopened = live(&saved);
    assert_eq!(reopened.pages()[0].name, "A & B");
    assert_eq!(reopened.pages()[0].nodes.len(), 2);
    assert_eq!(
        reopened.pages()[0].edges[0].from_node.unwrap().0,
        reopened.pages()[0].nodes[0].id
    );
}

#[test]
fn grouping_then_reopening_and_ungrouping_preserves_each_original_once() {
    let a = shape(
        "ID='10' Master='5'",
        (2., 2.),
        (2., 1.),
        &(outline(0, &[], BOX) + EXTRA),
    );
    let b = shape("ID='12'", (6., 2.), (2., 1.), &outline(0, &[], BOX));
    let bytes = Drawing::default()
        .page("ID='9' Name='Test'", "", &(a + &b))
        .write();
    let mut session = live(&bytes).without_history();
    let ids: Vec<_> = session.pages()[0].nodes.iter().map(|n| n.id).collect();
    session.group_selection(0, &ids).unwrap();
    let grouped = session.write_vsdx(Some(&bytes)).unwrap();
    let xml = read(&grouped, PAGE);
    assert_eq!(xml.matches("<Shape ").count(), 3, "{xml}");
    assert!(xml.contains("Master='5'") && xml.contains(EXTRA));
    let mut session = live(&grouped);
    let group = session.pages()[0]
        .nodes
        .iter()
        .find_map(|n| n.group_id)
        .unwrap();
    session.ungroup_selection(0, &[group]).unwrap();
    let saved = session.write_vsdx(Some(&grouped)).unwrap();
    let xml = read(&saved, PAGE);
    assert!(xml.contains("Master='5'") && xml.contains(EXTRA));
    let doc = roxmltree::Document::parse(&xml).unwrap();
    for id in ["10", "12"] {
        let mut shapes = doc
            .descendants()
            .filter(|n| n.has_tag_name("Shape") && n.attribute("ID") == Some(id));
        assert!(
            shapes
                .next()
                .unwrap()
                .ancestors()
                .skip(1)
                .all(|n| !n.has_tag_name("Shape"))
        );
        assert!(shapes.next().is_none());
    }
}

#[test]
fn moved_and_new_members_use_original_sparse_layer_indices() {
    let layers = "<Section N='Layer'><Row IX='0'><Cell N='Name' V='Walls'/></Row><Row IX='17'><Cell N='Name' V='Doors'/></Row></Section>";
    let a = shape("ID='10'", (2., 2.), (2., 1.), &outline(0, &[], BOX));
    let b = shape(
        "ID='12'",
        (6., 2.),
        (2., 1.),
        &(outline(0, &[], BOX) + "<Cell N='LayerMember' V='17'/>"),
    );
    let bytes = Drawing::default()
        .page("ID='9' Name='Test'", layers, &(a + &b))
        .write();
    let mut session = live(&bytes);
    let id = session.pages()[0].nodes[0].id;
    session.move_to_layer(0, 1, &[id], &[]).unwrap();
    let mut layer = session.pages()[0].layers[1].clone();
    layer.name = "Outer".into();
    session.change_layer(0, 1, layer.clone()).unwrap();
    session.reorder_layer(0, 1, 2).unwrap();
    layer.name = "New".into();
    session.change_layer(0, 3, layer).unwrap();
    let added = session
        .insert_node(
            0,
            3,
            NodeKind::Rectangle,
            Box2::new(50., 50., 96., 48.),
            "new",
        )
        .unwrap();
    session
        .add_edge(0, (id, Port::East), (added, Port::West), false, "")
        .unwrap();
    let edge = session.pages()[0].edges[0].id;
    session.move_to_layer(0, 1, &[], &[edge]).unwrap();
    let saved = session.write_vsdx(Some(&bytes)).unwrap();
    let xml = read(&saved, PAGE);
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let members: Vec<_> = doc
        .descendants()
        .filter(|n| n.attribute("N") == Some("LayerMember"))
        .map(|n| n.attribute("V").unwrap())
        .collect();
    assert_eq!(members.iter().filter(|&&ix| ix == "17").count(), 2);
    assert!(members.contains(&"0"));
    let reopened = live(&saved);
    let page = &reopened.pages()[0];
    assert_eq!(page.layers[page.nodes[0].layer].name, "Outer");
    assert_eq!(page.layers[page.nodes[1].layer].name, "Doors");
    assert_eq!(page.layers[page.nodes[2].layer].name, "New");
    assert_eq!(page.layers[page.edges[0].layer].name, "Doors");
}
