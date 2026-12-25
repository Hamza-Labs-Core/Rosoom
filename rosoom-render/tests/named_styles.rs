// SPDX-License-Identifier: MPL-2.0
//! The names of shapes with draw.io's named styles have lines to show. Where
//! they stand is tested in `rosoom-core/tests/named_styles.rs`.
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{Item, edit::DiagramSession};

/// How many lines the name of a shape has, in the viewer and in the editor.
fn lines(style: &str, height: u32) -> [usize; 2] {
    let xml = format!(
        r#"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="Phase" style="{style}" vertex="1" parent="1"><mxGeometry x="40" y="40" width="120" height="{height}" as="geometry"/></mxCell></root></mxGraphModel>"#
    );
    let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let editor = session.pages()[0].lower().unwrap();
    [viewer, editor].map(|page| {
        let text = page.items.iter().find_map(|i| match i {
            Item::Text(t) if t.text == "Phase" => Some(t),
            _ => None,
        });
        text.expect("the name").shaped_lines().unwrap().len()
    })
}

#[test]
fn names_have_a_line_to_show() {
    for style in [
        "text;",
        "edgeLabel;",
        "label;",
        "icon;",
        "line;",
        "swimlane;",
        "ellipse;",
        "blue;",
    ] {
        assert_eq!(lines(style, 60), [1, 1], "{style}");
    }
    // A flat line has no room of its own for its name.
    for height in [1, 10] {
        assert_eq!(lines("line;", height), [1, 1], "{height}");
    }
}
