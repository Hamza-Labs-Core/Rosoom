// SPDX-License-Identifier: MPL-2.0
//! Letters without a colour in the file: draw.io's black, or white where the
//! page is dark. A save still leaves the colour out.
use rosoom_core::{
    Color, Item,
    edit::{DiagramSession, Lettering, Retype},
    picture::{Background, PictureOptions},
    write::{write_drawio, write_svg_with_options},
};

const BLACK: Color = [0, 0, 0, 255];
const WHITE: Color = [255; 4];
const NAMED: Color = [0x23, 0x39, 0x52, 255];
const DARK: &str = r##" background="#1C1F24""##;
const LIGHT: &str = r##" background="#FFFFFF""##;
/// Everything here but the two last ones names no colour for its letters.
const WORDS: [&str; 10] = [
    "Shape",
    "Night",
    "Free",
    "Revise",
    "No",
    "many",
    "نعم",
    "Inside",
    "Named text",
    "Named line",
];

fn file(background: &str) -> String {
    let shape = |id: &str, style: &str, [x, y, w, h]: [i32; 4]| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        )
    };
    let line = |id: &str, style: &str, [x, y, right]: [i32; 3]| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="{style}" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="{x}" y="{y}" as="sourcePoint"/><mxPoint x="{right}" y="{y}" as="targetPoint"/></mxGeometry></mxCell>"#
        )
    };
    let own = "curved=1;html=0;strokeWidth=2.5;strokeColor=#698EFF;rosoomAutoCurve=1;";
    let cells = [
        shape("Shape", "rounded=1;html=0;", [40, 40, 120, 60]),
        shape("Night", "html=0;fillColor=#102030;", [240, 40, 120, 60]),
        shape("Free", "text;html=0;", [440, 40, 120, 40]),
        shape("Named text", "text;html=0;fontColor=#233952;", [640, 40, 120, 40]),
        // A light shape under the label of a line.
        shape("Room", "html=0;fillColor=#FFF2CC;verticalAlign=top;", [500, 300, 360, 250]),
        line("Revise", own, [40, 180, 400]),
        line("نعم", own, [40, 240, 400]),
        line("No", "html=0;strokeColor=#698EFF;", [40, 300, 400]),
        line("Named line", &format!("{own}fontColor=#233952;"), [40, 360, 400]),
        line("Inside", own, [520, 440, 840]),
        r#"<mxCell id="many" value="many" style="edgeLabel;html=0;" vertex="1" connectable="0" parent="No"><mxGeometry x="0.7" relative="1" as="geometry"/></mxCell>"#.into(),
    ]
    .concat();
    format!(
        r#"<mxGraphModel{background} pageWidth="900" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    )
}

fn ink(items: &[Item], word: &str) -> Option<Color> {
    items.iter().find_map(|item| match item {
        Item::Text(t) if t.text == word => Some(t.color),
        Item::Group { items, .. } => ink(items, word),
        _ => None,
    })
}

/// The colours in the viewer and in the editor.
fn inks(xml: &str) -> [Vec<Color>; 2] {
    let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let editor = session.pages()[0].lower().unwrap();
    [viewer, editor].map(|page| {
        let one = |word: &&str| ink(&page.items, word).unwrap_or_else(|| panic!("no {word}"));
        WORDS.iter().map(one).collect()
    })
}

/// What a dark page of the file makes of each of the words.
fn on_dark() -> Vec<Color> {
    let mut colors = vec![WHITE; 8];
    // These two are on a light shape.
    colors[0] = BLACK;
    colors[7] = BLACK;
    colors.extend([NAMED; 2]);
    colors
}

#[test]
fn letters_without_a_colour_are_black_on_a_light_page() {
    let mut black = vec![BLACK; 8];
    black.extend([NAMED; 2]);
    for background in ["", LIGHT] {
        for shown in inks(&file(background)) {
            assert_eq!(shown, black, "{background}");
        }
    }
}

#[test]
fn letters_without_a_colour_are_white_on_a_dark_page() {
    for shown in inks(&file(DARK)) {
        assert_eq!(shown, on_dark());
    }
}

#[test]
fn a_picture_has_the_same_letters_as_the_screen() {
    let s = DiagramSession::from_drawio(file(DARK).as_bytes()).unwrap();
    for target in [Background::Any, Background::White, Background::Dark] {
        let svg = write_svg_with_options(&s, 0, PictureOptions { target }).unwrap();
        // The named ones follow the picture's own rules.
        for (word, color) in WORDS.iter().zip(on_dark()).take(8) {
            // The first one is the title of the label, for screen readers.
            let end = svg.rfind(&format!(">{word}<")).unwrap();
            let text = &svg[svg[..end].rfind("<text").unwrap()..end];
            let (_, fill) = text.split_once("fill=\"#").unwrap();
            let [_, r, g, b] = u32::from_str_radix(&fill[..6], 16).unwrap().to_be_bytes();
            assert_eq!([r, g, b, 255], color, "{word} {target:?}");
        }
    }
}

#[test]
fn a_save_never_writes_the_colour_of_the_screen() {
    for background in ["", LIGHT, DARK] {
        let xml = file(background);
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        s.pages()[0].lower().unwrap();
        assert!(write_drawio(&s).unwrap().contains(&xml));
        let ids: Vec<_> = s.pages()[0].nodes.iter().map(|n| n.id).collect();
        for id in ids {
            s.move_node(0, id, 10., 10.).unwrap();
        }
        let lines: Vec<_> = s.pages()[0].edges.iter().map(|e| e.id).collect();
        for id in lines {
            s.set_edge_style(0, id, [255, 0, 0, 255], 2., (false, true))
                .unwrap();
        }
        let saved = write_drawio(&s).unwrap();
        assert_eq!(saved.matches("fontColor").count(), 2, "{saved}");
        assert_eq!(saved.matches("fontColor=#233952;").count(), 2, "{saved}");
        assert_eq!(inks(&saved)[1], inks(&xml)[1]);
    }
}

#[test]
fn a_colour_someone_chooses_stays() {
    let mut s = DiagramSession::from_drawio(file(DARK).as_bytes()).unwrap();
    let page = &s.pages()[0];
    let line = page.edges.iter().find(|e| e.label == "Revise").unwrap().id;
    let shape = page.nodes.iter().find(|n| n.label == "Free").unwrap().id;
    let both = [Lettering::Line(line, None), Lettering::Shape(shape)];
    // Black is what they had, but now it was asked for.
    assert!(s.retype(0, &both, &[Retype::Color(BLACK)]).unwrap());
    let shown = s.pages()[0].lower().unwrap();
    for word in ["Revise", "Free"] {
        assert_eq!(ink(&shown.items, word), Some(BLACK), "{word}");
    }
    let saved = write_drawio(&s).unwrap();
    assert_eq!(saved.matches("fontColor=#000000;").count(), 2, "{saved}");
    let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(again.pages()[0].lower().unwrap().items, shown.items);
}
