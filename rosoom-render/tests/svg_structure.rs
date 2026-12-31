// SPDX-License-Identifier: MPL-2.0
//! An SVG has the layers and groups of its page, for other programs.
use rosoom_core::{
    edit::DiagramSession,
    parse,
    picture::PictureOptions,
    write::{portable_svg, write_drawio, write_svg},
};
use rosoom_render::{LocalText, editable_svg, interactive_html};
use roxmltree::{Document, Node};

const INKSCAPE: &str = "http://www.inkscape.org/namespaces/inkscape";

fn drawing() -> DiagramSession {
    let shape = |id: &str, parent: &str, style: &str, x: i32, y: i32| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="80" height="40" as="geometry"/></mxCell>"#
        )
    };
    let group = |id: &str, parent: &str, x: i32| {
        format!(
            r#"<mxCell id="{id}" value="" style="group;" vertex="1" connectable="0" parent="{parent}"><mxGeometry x="{x}" y="20" width="300" height="160" as="geometry"/></mxCell>"#
        )
    };
    let line = |parent: &str| {
        format!(
            r#"<mxCell id="line" value="yes" edge="1" parent="{parent}" source="One" target="Two"><mxGeometry relative="1" as="geometry"/></mxCell>"#
        )
    };
    let cells = [
        shape("Alone", "1", "rounded=0;", 20, 300),
        group("outer", "1", 20),
        shape("One", "outer", "rounded=0;", 10, 10),
        group("inner", "outer", 100),
        shape("Two", "inner", "ellipse;", 60, 60),
        shape("Last", "1", "rounded=0;", 200, 300),
        line("outer"),
        r#"<mxCell id="notes" value="Notes &amp; &quot;more&quot;" parent="0"/>"#.to_owned(),
        shape("Note", "notes", "rounded=0;", 400, 300),
        r#"<mxCell id="secret" value="Secret" visible="0" parent="0"/>"#.to_owned(),
        shape("Hidden", "secret", "rounded=0;", 400, 20),
    ];
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" value="Main" parent="0"/>{}</root></mxGraphModel>"#,
        cells.concat()
    );
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

/// The groups around what has this title, from the outside.
fn groups_of<'a>(svg: &'a Document, title: &str) -> Vec<&'a str> {
    let found = svg
        .descendants()
        .find(|n| {
            n.has_tag_name(("http://www.w3.org/2000/svg", "title")) && n.text() == Some(title)
        })
        .unwrap_or_else(|| panic!("no {title}"));
    let mut groups: Vec<_> = found
        .ancestors()
        .filter_map(|n| n.attribute("data-rosoom-group"))
        .collect();
    groups.reverse();
    groups
}

#[test]
fn layers_and_groups_are_elements() {
    let svg = editable_svg(&drawing(), 0).unwrap();
    let doc = Document::parse(&svg).unwrap();
    let layers: Vec<Node> = doc
        .descendants()
        .filter(|n| n.attribute("data-rosoom-layer").is_some())
        .collect();
    let named = |name: &str| {
        let layer = layers
            .iter()
            .find(|n| n.attribute((INKSCAPE, "label")) == Some(name));
        *layer.unwrap_or_else(|| panic!("no layer {name}"))
    };
    for layer in &layers {
        assert_eq!(layer.attribute((INKSCAPE, "groupmode")), Some("layer"));
    }
    let (main, notes) = (named("Main"), named("Notes & \"more\""));
    let holds = |layer: Node, title: &str| layer.descendants().any(|n| n.text() == Some(title));
    assert!(holds(main, "Alone") && holds(main, "Two") && !holds(main, "Note"));
    assert!(holds(notes, "Note") && !holds(notes, "Alone"));
    assert!(!layers.iter().any(|layer| holds(*layer, "Hidden")));

    // Groups inside each other, and nothing else in them.
    assert!(groups_of(&doc, "Alone").is_empty());
    assert!(groups_of(&doc, "Last").is_empty());
    let one = groups_of(&doc, "One");
    let two = groups_of(&doc, "Two");
    assert_eq!((one.len(), two.len()), (1, 2));
    assert_eq!(one[0], two[0]);
    assert_eq!(groups_of(&doc, "yes"), one);
}

#[test]
fn the_picture_and_the_diagram_stay_the_same() {
    let session = drawing();
    let svg = editable_svg(&session, 0).unwrap();
    // The parts are in the order in which they are painted.
    let at = |title: &str| {
        let title = format!("<title>{title}</title>");
        svg.find(&title).unwrap_or_else(|| panic!("no {title}"))
    };
    let order = ["Alone", "One", "Two", "Last", "yes", "Note"].map(at);
    assert!(order.is_sorted(), "{order:?}");
    let again = DiagramSession::from_drawio(svg.as_bytes()).unwrap();
    assert_eq!(
        write_drawio(&again).unwrap(),
        write_drawio(&session).unwrap()
    );
}

/// Pictures without the diagram, as they are exported.
fn pictures(session: &DiagramSession) -> [String; 2] {
    let page = session.shown_page(0);
    let portable = portable_svg(
        &page,
        page.picture_bounds(),
        PictureOptions::default(),
        (600, 400),
        &LocalText,
        None,
    );
    [write_svg(session, 0).unwrap(), portable.unwrap()]
}

/// A picture on its own has them too, but nothing of what is hidden.
#[test]
fn a_picture_on_its_own_has_layers_and_groups() {
    for svg in pictures(&drawing()) {
        let doc = Document::parse(&svg).unwrap();
        let layers: Vec<_> = doc
            .descendants()
            .filter(|n| n.attribute("data-rosoom-layer").is_some())
            .map(|n| n.attribute((INKSCAPE, "label")).unwrap())
            .collect();
        assert_eq!(layers, ["Main", "Notes & \"more\""]);
        assert!(!svg.contains("Secret") && !svg.contains("Hidden"), "{svg}");
        assert!(!svg.contains("content="));
        assert!(groups_of(&doc, "Alone").is_empty());
        let (one, two) = (groups_of(&doc, "One"), groups_of(&doc, "Two"));
        assert_eq!((one.len(), two.len()), (1, 2));
        assert_eq!((one[0], groups_of(&doc, "yes")), (two[0], one));
        assert_eq!(parse(svg.as_bytes()).unwrap().pages.len(), 1);
    }
}

/// The name of a layer is only a name, whatever words are in it.
#[test]
fn a_layer_can_have_any_name() {
    let name = "var(x) url(http://example.com/a) <b> javascript:1";
    let mut session = drawing();
    let mut layer = session.pages()[0].layers[0].clone();
    layer.name = name.into();
    session.change_layer(0, 0, layer).unwrap();
    for svg in pictures(&session) {
        let doc = Document::parse(&svg).unwrap();
        assert!(
            doc.descendants()
                .any(|n| n.attribute((INKSCAPE, "label")) == Some(name))
        );
        parse(svg.as_bytes()).unwrap();
    }
}

/// The picture of the first page in a page for a browser. It is in the JSON of
/// an attribute.
fn web_picture(html: &str) -> String {
    // HTML can say "hidden" without a value, and XML cannot.
    let start = html.find("<div hidden data-page=").unwrap() + "<div hidden ".len();
    let end = start + html[start..].find("</div>").unwrap() + "</div>".len();
    let page = &html[start..end];
    let page = format!("<div {page}");
    let page = Document::parse(&page).unwrap();
    let json = page.root_element().attribute("data-page").unwrap();
    // Quotes in a string are escaped, so this is no part of one.
    let key = r#""svg":""#;
    let mut rest = json[json.find(key).unwrap() + key.len()..].chars();
    let mut svg = String::new();
    loop {
        match rest.next().unwrap() {
            '"' => return svg,
            '\\' => svg.push(match rest.next().unwrap() {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => {
                    let code: String = rest.by_ref().take(4).collect();
                    char::from_u32(u32::from_str_radix(&code, 16).unwrap()).unwrap()
                }
                other => other,
            }),
            other => svg.push(other),
        }
    }
}

/// The page for a browser has its own element around each shape.
#[test]
fn a_web_page_has_whole_groups() {
    let svg = web_picture(&interactive_html(&drawing(), false).unwrap());
    let doc = Document::parse(&svg).unwrap();
    assert_eq!(groups_of(&doc, "Two").len(), 2);
    let cells: Vec<_> = doc
        .descendants()
        .filter(|n| n.attribute("data-cell").is_some())
        .collect();
    assert!(cells.len() > 4, "{svg}");
    for cell in cells {
        // A group is around the whole of a shape, and never in one.
        assert!(
            !cell
                .descendants()
                .any(|n| n.attribute("data-rosoom-group").is_some())
        );
    }
}
