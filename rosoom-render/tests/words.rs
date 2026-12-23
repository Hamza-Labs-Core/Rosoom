//! Labels are broken between words, never inside one, as in draw.io.
#![cfg(feature = "bundled-fonts")]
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

fn label(style: &str, height: u32) -> rosoom_core::Page {
    let xml = format!(
        r#"<mxGraphModel pageWidth="300" pageHeight="100"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="w" value="Curly bracket" style="{style}" vertex="1" parent="1"><mxGeometry x="200" y="20" width="60" height="{height}" as="geometry"/></mxCell></root></mxGraphModel>"#
    );
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    session.pages()[0].lower().unwrap()
}

#[test]
fn a_label_is_measured_again_once_its_font_is_there() {
    let style = "shape=curlyBracket;labelPosition=left;align=right;whiteSpace=nowrap;fontFamily=Alexandria;fontStyle=1;fontSize=14;";
    label(style, 60);
    rosoom_render::FontRegistry::default()
        .register(
            "Alexandria",
            700,
            false,
            include_bytes!("../../rosoom-slint/fonts/Alexandria-Bold.ttf"),
            0,
        )
        .unwrap();
    let page = label(style, 60);
    let Some(Item::Text(t)) = page.items.last() else {
        panic!()
    };
    let line = &t.shaped_lines().unwrap()[0];
    assert!(line.width <= t.content_box().w, "{} is cut", line.width);
}

#[test]
fn negative_spacing_does_not_cut_a_label() {
    let ink = |spacing: i32| {
        let page = label(
            &format!(
                "shape=note;size=14;whiteSpace=nowrap;align=left;verticalAlign=top;spacingTop={spacing};strokeColor=none;fillColor=none;"
            ),
            60,
        );
        let map = rosoom_render::render(&page, 300, 100, &rosoom_render::LocalText).unwrap();
        map.pixels().iter().filter(|p| p.red() < 128).count()
    };
    let whole = ink(0);
    assert!(whole > 50, "{whole}");
    assert_eq!(ink(-10), whole);
}
