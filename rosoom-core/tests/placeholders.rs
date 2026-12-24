// SPDX-License-Identifier: MPL-2.0
//! `%name%` shows a value on screen and in exports, and stays in the file.
use rosoom_core::{
    Item, Page,
    edit::DiagramSession,
    write::{write_drawio, write_svg},
};

fn texts(page: &Page) -> Vec<String> {
    fn walk(items: &[Item], out: &mut Vec<String>) {
        for item in items {
            match item {
                Item::Text(t) => out.push(t.text.clone()),
                Item::Group { items, .. } => walk(items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&page.items, &mut out);
    out
}

fn has(page: &Page, text: &str) -> bool {
    texts(page).iter().any(|t| t == text)
}

const VARS: &str = r#"{"project":"مشروع ألفا","owner":"File","year":2027}"#;

fn file() -> String {
    let vars = VARS.replace('"', "&quot;");
    let page = |name: &str, cells: &str| {
        format!(
            r#"<diagram name="{name}" id="{name}"><mxGraphModel pageWidth="800" pageHeight="600"><root><object id="0" label="" client="Acme"><mxCell/></object><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel></diagram>"#
        )
    };
    let shape = |id: &str, label: &str, more: &str, style: &str, parent: &str, y: i32| {
        format!(
            r#"<object id="{id}" label="{label}" {more}><mxCell style="rounded=0;whiteSpace=wrap;{style}" vertex="1" parent="{parent}"><mxGeometry x="40" y="{y}" width="200" height="50" as="geometry"/></mxCell></object>"#
        )
    };
    let first = [
        shape("a", "%project% %year%", r#"placeholders="1""#, "", "1", 20),
        shape("b", "%owner%", r#"placeholders="1" owner="Cell""#, "", "1", 100),
        shape("c", "%client% %page% %pagenumber%/%pagecount%", r#"placeholders="1""#, "", "1", 180),
        shape("d", "%project%", "", "", "1", 260),
        shape("e", "&lt;b&gt;%project%&lt;/b&gt; %none%", r#"placeholders="1""#, "html=1;", "1", 340),
        r#"<object id="l" label="%owner%!" placeholders="1"><mxCell style="edgeStyle=none;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell></object>"#.into(),
    ]
    .concat();
    let second = shape("a", "%pagenumber%", r#"placeholders="1""#, "", "1", 20);
    format!(
        r#"<mxfile host="app.diagrams.net" vars="{vars}">{}{}</mxfile>"#,
        page("الأولى", &first),
        page("Two", &second)
    )
}

const SHOWN: [&str; 6] = [
    "مشروع ألفا 2027",
    "Cell",
    "Acme الأولى 1/2",
    "%project%",
    "مشروع ألفا %none%",
    "File!",
];

#[test]
fn values_show_in_the_editor_the_viewer_and_exports() {
    let xml = file();
    let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let edited = s.to_document().unwrap();
    let viewed = rosoom_core::parse(xml.as_bytes()).unwrap();
    for (name, doc) in [("editor", &edited), ("viewer", &viewed)] {
        for text in SHOWN {
            let page = &doc.pages[0];
            assert!(has(page, text), "{name}: {text} in {:?}", texts(page));
        }
        assert!(has(&doc.pages[1], "2"), "{name}");
    }
    let svg = write_svg(&s, 0).unwrap();
    assert!(svg.contains("Acme") && !svg.contains("%client%"), "{svg}");
    // The label to edit is still the one with the names.
    assert_eq!(s.pages()[0].nodes[0].label, "%project% %year%");
    assert_eq!(s.shown_page(0).nodes[0].label, SHOWN[0]);
}

#[test]
fn the_file_keeps_its_names_and_values() {
    let mut s = DiagramSession::from_drawio(file().as_bytes()).unwrap();
    let id = s.pages()[0].nodes[0].id;
    s.set_node_label(0, id, "%project% / %owner%", None)
        .unwrap();
    let shown = "مشروع ألفا / File";
    assert_eq!(s.shown_page(0).nodes[0].label, shown);
    let saved = write_drawio(&s).unwrap();
    assert!(saved.contains(&VARS.replace('"', "&quot;")), "{saved}");
    for name in ["%project% / %owner%", "%client% %page%", "%pagenumber%"] {
        assert!(saved.contains(name), "{name}\n{saved}");
    }
    let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(again.shown_page(0).nodes[0].label, shown);
    assert!(s.undo());
    assert_eq!(s.shown_page(0).nodes[0].label, SHOWN[0]);
}

#[test]
fn damaged_values_neither_hang_nor_grow() {
    // Variables that are not an object, and a huge value.
    let huge = "x".repeat(20_000);
    let xml = file()
        .replace(&VARS.replace('"', "&quot;"), "[1,2")
        .replace(r#"client="Acme""#, &format!(r#"client="{huge}""#));
    let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(s.shown_page(0).nodes[0].label, "%project% %year%");
    assert!(s.shown_page(0).nodes[2].label.len() < 100);
    assert!(write_drawio(&s).unwrap().contains(&huge));
}

#[test]
fn a_locked_file_says_so_and_stays_locked() {
    let locked = file().replacen("<mxfile ", r#"<mxfile locked="1" "#, 1);
    assert!(
        !DiagramSession::from_drawio(file().as_bytes())
            .unwrap()
            .locked()
    );
    let s = DiagramSession::from_drawio(locked.as_bytes()).unwrap();
    assert!(s.locked());
    assert!(write_drawio(&s).unwrap().contains(r#"locked="1""#));
}

/// While a label is written it shows its names, as the caret stands in them.
#[test]
fn a_label_that_is_written_shows_its_names() {
    let s = DiagramSession::from_drawio(file().as_bytes()).unwrap();
    let ids: Vec<u64> = s.pages()[0].nodes.iter().map(|n| n.id).collect();
    let shown = s.shown_page_with(0, Some(ids[0]));
    assert_eq!(shown.nodes[0].label, "%project% %year%");
    assert_eq!(shown.nodes[1].label, SHOWN[1]);
    assert!(s.has_values(0, ids[0]) && !s.has_values(0, ids[3]));
}
