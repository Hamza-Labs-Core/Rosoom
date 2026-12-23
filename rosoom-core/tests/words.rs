//! Labels are broken between words, never inside one, as in draw.io.
use rosoom_core::{Item, edit::DiagramSession};

#[test]
fn a_word_wider_than_its_shape_stays_whole() {
    for (style, text, size) in [
        (
            "shape=mxgraph.flowchart.preparation;whiteSpace=wrap;",
            "Preparation",
            (130., 80.),
        ),
        (
            "whiteSpace=wrap;html=1;",
            "International orders",
            (40., 80.),
        ),
        (
            "whiteSpace=wrap;align=left;spacingLeft=4;",
            "Internationalization",
            (40., 80.),
        ),
    ] {
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="w" value="{text}" style="{style}" vertex="1" parent="1"><mxGeometry x="400" y="40" width="{}" height="{}" as="geometry"/></mxCell></root></mxGraphModel>"#,
            size.0, size.1
        );
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let editor = session.pages()[0].lower().unwrap();
        let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
        for (name, page) in [("editor", editor), ("viewer", viewer)] {
            let text = page
                .items
                .iter()
                .find_map(|i| match i {
                    Item::Text(t) if t.text == text => Some(t),
                    _ => None,
                })
                .expect("the label");
            let lines = text.shaped_lines().unwrap();
            assert_eq!(
                lines.len(),
                text.text.split(' ').count(),
                "{name}: {}",
                text.text
            );
        }
    }
}
