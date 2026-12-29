// SPDX-License-Identifier: MPL-2.0
//! Letters without a colour in the file: draw.io's black, or white where what
//! lies under them is dark. A save still leaves the colour out.
use rosoom_core::{
    Color, Item, TextBox,
    edit::{Cell, DiagramSession, Lettering, Retype},
    picture::{Background, PictureOptions},
    write::{write_drawio, write_svg_with_options},
};

const BLACK: Color = [0, 0, 0, 255];
const WHITE: Color = [255; 4];
const NAMED: Color = [0x23, 0x39, 0x52, 255];
const DARK: &str = r##" background="#1C1F24""##;
const LIGHT: &str = r##" background="#FFFFFF""##;
const SVG: &str = "PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI4IiBoZWlnaHQ9IjgiPjxyZWN0IHdpZHRoPSI4IiBoZWlnaHQ9IjgiLz48L3N2Zz4=";
/// Letters without a colour, and the one they have on a dark page.
const PLAIN: [(&str, Color); 18] = [
    ("Shape", BLACK),
    ("Night", WHITE),
    ("Free", WHITE),
    ("Revise", WHITE),
    ("No", WHITE),
    ("many", WHITE),
    ("نعم", WHITE),
    ("Inside", BLACK),
    // The title bar is light, and what is below it shows the page.
    ("Lane", BLACK),
    ("Table", BLACK),
    // These stand on the page, next to a light shape.
    ("Beside", WHITE),
    ("Below", WHITE),
    ("Round", BLACK),
    // In the box of the round shape, but not on it.
    ("Corner", WHITE),
    // On a picture they go by the picture, which is black here. The label of
    // `shape=image` is there too: draw.io's `defaultVertex` puts it in the
    // middle of the cell, and only the style named `image` puts it below.
    ("Photo", WHITE),
    ("Over", WHITE),
    // This one asks to be below its picture, so it stands on the page.
    ("Caption", WHITE),
    ("Turned", WHITE),
];
const NAMES: [&str; 2] = ["Named text", "Named line"];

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
        shape("Lane", "swimlane;startSize=30;html=0;fillColor=#FFF2CC;", [40, 420, 200, 120]),
        shape(
            "Table",
            "shape=table;startSize=30;container=1;collapsible=0;childLayout=tableLayout;html=0;fillColor=#DAE8FC;",
            [280, 420, 180, 120],
        ),
        shape(
            "Beside",
            "html=0;fillColor=#FFF2CC;labelPosition=right;align=left;",
            [40, 600, 80, 50],
        ),
        shape(
            "Below",
            "html=0;fillColor=#FFF2CC;verticalLabelPosition=bottom;verticalAlign=top;",
            [300, 600, 80, 50],
        ),
        shape("Round", "ellipse;html=0;", [500, 580, 240, 160]),
        shape("Corner", "text;html=0;align=center;verticalAlign=middle;", [502, 582, 60, 16]),
        shape(
            "Photo",
            &format!("shape=image;html=0;image=data:image/svg+xml,{SVG};"),
            [760, 600, 120, 80],
        ),
        shape(
            "Caption",
            &format!("shape=image;html=0;verticalLabelPosition=bottom;verticalAlign=top;image=data:image/svg+xml,{SVG};"),
            [760, 740, 120, 80],
        ),
        shape(
            "Over",
            "text;html=0;align=center;verticalAlign=middle;",
            [780, 620, 80, 40],
        ),
        // Its label is turned away from the shape.
        shape(
            "Turned",
            "html=0;fillColor=#FFF2CC;labelPosition=right;align=left;rotation=90;",
            [60, 740, 80, 50],
        ),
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
        r#"<mxGraphModel{background} pageWidth="900" pageHeight="960"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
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
        let plain = PLAIN.iter().map(|(word, _)| word);
        plain.chain(&NAMES).map(one).collect()
    })
}

/// What a dark page of the file makes of each of the words.
fn on_dark() -> Vec<Color> {
    let mut colors: Vec<_> = PLAIN.iter().map(|(_, color)| *color).collect();
    colors.extend([NAMED; 2]);
    colors
}

#[test]
fn letters_without_a_colour_are_black_on_a_light_page() {
    // But not on what is dark itself.
    let on_light = |word: &str| match word {
        "Night" | "Photo" | "Over" => WHITE,
        _ => BLACK,
    };
    let mut wanted: Vec<_> = PLAIN.iter().map(|(word, _)| on_light(word)).collect();
    wanted.extend([NAMED; 2]);
    for background in ["", LIGHT] {
        for shown in inks(&file(background)) {
            assert_eq!(shown, wanted, "{background}");
        }
    }
}

#[test]
fn letters_without_a_colour_are_white_on_a_dark_page() {
    for shown in inks(&file(DARK)) {
        assert_eq!(shown, on_dark());
    }
}

/// The letters of a large box count, not the middle of the box.
#[test]
fn letters_have_the_colour_for_what_is_under_them() {
    for (style, [x, y]) in [
        ("text;html=0;", [40, 40]),
        ("text;html=0;align=right;verticalAlign=bottom;", [360, 300]),
        ("text;html=0;align=center;", [200, 40]),
        ("text;html=0;verticalAlign=middle;", [40, 170]),
    ] {
        // A white shape under the middle of the box, then one under the letters.
        for ([x, y], color) in [([200, 170], WHITE), ([x, y], BLACK)] {
            let xml = format!(
                r##"<mxGraphModel{DARK} pageWidth="640" pageHeight="480"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="under" value="" style="html=0;fillColor=#FFFFFF;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="80" height="40" as="geometry"/></mxCell><mxCell id="a" value="Free" style="{style}" vertex="1" parent="1"><mxGeometry x="40" y="40" width="400" height="300" as="geometry"/></mxCell></root></mxGraphModel>"##
            );
            let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
            let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            let editor = session.pages()[0].lower().unwrap();
            for page in [viewer, editor] {
                assert_eq!(ink(&page.items, "Free"), Some(color), "{style} {x} {y}");
            }
        }
    }
}

#[test]
fn a_picture_has_the_same_letters_as_the_screen() {
    let s = DiagramSession::from_drawio(file(DARK).as_bytes()).unwrap();
    for target in [Background::Any, Background::White, Background::Dark] {
        let svg = write_svg_with_options(&s, 0, PictureOptions { target }).unwrap();
        // The named ones follow the picture's own rules.
        for (word, color) in PLAIN {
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

/// An editor can tell letters without a colour from black ones.
#[test]
fn letters_without_a_colour_are_told_from_black_ones() {
    let open = |xml: &str| DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let plain = |s: &DiagramSession, label: &str| {
        let page = &s.pages()[0];
        let node = page.nodes.iter().find(|n| n.label == label);
        let line = || page.edges.iter().find(|e| e.label == label).unwrap();
        node.map_or_else(|| line().plain_ink(), |n| n.plain_ink())
    };
    for background in [LIGHT, DARK] {
        let mut s = open(&file(background));
        for (label, is_plain) in [
            ("Free", true),
            ("Revise", true),
            ("Named text", false),
            ("Named line", false),
        ] {
            assert_eq!(plain(&s, label), is_plain, "{label} {background}");
        }
        let page = &s.pages()[0];
        let free = page.nodes.iter().find(|n| n.label == "Free").unwrap().id;
        s.set_node_ink(0, free, BLACK).unwrap();
        assert!(!plain(&s, "Free"), "{background}");
        let saved = write_drawio(&s).unwrap();
        assert_eq!(saved.matches("fontColor=#000000;").count(), 1, "{saved}");
        let again = open(&saved);
        assert!(!plain(&again, "Free") && plain(&again, "Revise"));
        // One step back it has none again, also in the file.
        assert!(s.undo());
        assert!(plain(&s, "Free"), "{background}");
        assert!(!write_drawio(&s).unwrap().contains("fontColor=#000000"));
    }
}

/// Letters that are to take over a colour where there is none.
const HEIRS: [&str; 5] = ["Alone", "Boxed", "Twice", "Grouped", "Arrow"];

fn heirs() -> String {
    let shape = |id: &str, style: &str, parent: &str, y: i32| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="10" y="{y}" width="120" height="40" as="geometry"/></mxCell>"#
        )
    };
    let holder = |id: &str, style: &str, y: i32| {
        format!(
            r#"<mxCell id="{id}" value="" style="{style}" vertex="1" parent="1"><mxGeometry x="40" y="{y}" width="300" height="110" as="geometry"/></mxCell>"#
        )
    };
    let bare = "html=0;fillColor=none;";
    let asks = "text;html=0;fontColor=inherit;";
    let cells = [
        shape("Alone", asks, "1", 10),
        holder("box", &format!("{bare}container=1;"), 60),
        shape("Boxed", asks, "box", 10),
        holder("asking", &format!("{bare}container=1;fontColor=inherit;"), 180),
        shape("Twice", asks, "asking", 10),
        holder("g", "group", 300),
        shape("Grouped", asks, "g", 10),
        holder("black", &format!("{bare}container=1;fontColor=#000000;"), 420),
        shape("Black", asks, "black", 10),
        r#"<mxCell id="Arrow" value="Arrow" style="html=0;fontColor=inherit;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="40" y="600" as="sourcePoint"/><mxPoint x="400" y="600" as="targetPoint"/></mxGeometry></mxCell>"#.into(),
    ]
    .concat();
    format!(
        r#"<mxGraphModel{DARK} pageWidth="640" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    )
}

/// The words that ask for a colour: as a file has them, and as a person writes it into
/// their style. A file keeps its own `inherit` as it is, the other one is written anew.
fn asking() -> [DiagramSession; 2] {
    let from_file = DiagramSession::from_drawio(heirs().as_bytes()).unwrap();
    let silent = heirs().replace("text;html=0;fontColor=inherit;", "text;html=0;");
    let silent = silent.replace(
        r#"value="Arrow" style="html=0;fontColor=inherit;"#,
        r#"value="Arrow" style="html=0;"#,
    );
    assert_eq!(silent.matches("inherit").count(), 1);
    let mut written = DiagramSession::from_drawio(silent.as_bytes()).unwrap();
    for word in HEIRS.into_iter().chain(["Black"]) {
        let cell = cell_of(&written, word);
        let style = written.pages()[0].style_text(cell).unwrap() + "fontColor=inherit;";
        assert!(written.set_style_text(0, cell, &style).unwrap(), "{word}");
    }
    [from_file, written]
}

fn cell_of(s: &DiagramSession, word: &str) -> Cell {
    match letters_of(s, word) {
        Lettering::Shape(id) => Cell::Shape(id),
        Lettering::Line(id, _) => Cell::Line(id),
    }
}

/// The colour that is shown, and whether the letters have none of their own.
fn seen(s: &DiagramSession, word: &str) -> (Color, bool) {
    let page = &s.pages()[0];
    let node = page.nodes.iter().find(|n| n.label == word);
    let line = || page.edges.iter().find(|e| e.label == word).unwrap();
    let plain = node.map_or_else(|| line().plain_ink(), |n| n.plain_ink());
    (ink(&page.lower().unwrap().items, word).unwrap(), plain)
}

fn letters_of(s: &DiagramSession, word: &str) -> Lettering {
    let page = &s.pages()[0];
    let node = page.nodes.iter().find(|n| n.label == word);
    let line = || page.edges.iter().find(|e| e.label == word).unwrap().id;
    node.map_or_else(|| Lettering::Line(line(), None), |n| Lettering::Shape(n.id))
}

fn reopened(s: &DiagramSession) -> DiagramSession {
    DiagramSession::from_drawio(write_drawio(s).unwrap().as_bytes()).unwrap()
}

#[test]
fn a_chosen_black_is_kept_where_there_was_no_colour_to_inherit() {
    for (word, mut s) in HEIRS.into_iter().flat_map(|w| asking().map(|s| (w, s))) {
        assert_eq!(seen(&s, word), (WHITE, true), "{word}");
        let letters = letters_of(&s, word);
        assert!(s.retype(0, &[letters], &[Retype::Color(BLACK)]).unwrap());
        assert_eq!(seen(&s, word), (BLACK, false), "{word}");
        let again = reopened(&s);
        assert_eq!(seen(&again, word), (BLACK, false), "{word}");
        // The others go on without one.
        for other in HEIRS.iter().filter(|other| **other != word) {
            assert_eq!(seen(&again, other), (WHITE, true), "{word}: {other}");
        }
        assert!(s.undo());
        assert_eq!(seen(&s, word), (WHITE, true), "{word}");
        assert_eq!(seen(&reopened(&s), word), (WHITE, true), "{word}");
    }
}

#[test]
fn a_black_that_is_inherited_stays_so() {
    for mut s in asking() {
        assert_eq!(seen(&s, "Black"), (BLACK, false));
        let Lettering::Shape(id) = letters_of(&s, "Black") else {
            panic!("a shape");
        };
        s.move_node(0, id, 5., 5.).unwrap();
        let saved = write_drawio(&s).unwrap();
        let cell = &saved[saved.find(r#"value="Black""#).unwrap()..];
        let style = &cell[..cell.find('>').unwrap()];
        assert!(style.contains("fontColor=inherit;"), "{style}");
        assert_eq!(seen(&reopened(&s), "Black"), (BLACK, false));
    }
}

/// Written here, `inherit` stands for what was there then.
#[test]
fn letters_without_a_colour_stay_so_when_their_holder_gets_black() {
    let [_, mut s] = asking();
    let boxed = s.pages()[0].nodes.iter().find(|n| n.label == "Boxed");
    let holder = boxed.unwrap().group_id.unwrap();
    s.set_node_ink(0, holder, BLACK).unwrap();
    assert_eq!(seen(&s, "Boxed"), (WHITE, true));
    assert_eq!(seen(&reopened(&s), "Boxed"), (WHITE, true));
}

#[test]
fn a_style_that_asks_for_a_colour_that_is_not_there_has_none() {
    for word in ["Alone", "Boxed", "Twice", "Arrow"] {
        let mut s = DiagramSession::from_drawio(heirs().as_bytes()).unwrap();
        let cell = cell_of(&s, word);
        let asked = s.pages()[0].style_text(cell).unwrap();
        s.retype(0, &[letters_of(&s, word)], &[Retype::Color(NAMED)])
            .unwrap();
        assert_eq!(seen(&s, word), (NAMED, false), "{word}");
        let named = s.pages()[0].style_text(cell).unwrap();
        let ink = named.split(';').find(|p| p.starts_with("fontColor="));
        let back = named.replace(ink.unwrap(), "fontColor=inherit");
        assert!(s.set_style_text(0, cell, &back).unwrap(), "{word}: {asked}");
        assert_eq!(seen(&s, word), (WHITE, true), "{word}");
        assert_eq!(seen(&reopened(&s), word), (WHITE, true), "{word}");
    }
}

/// The way back from a colour, as "Automatic" in other editors.
#[test]
fn a_colour_can_be_taken_away_again() {
    let named = |s: &DiagramSession| {
        let all = [letters_of(s, "Named text"), letters_of(s, "Named line")];
        all.map(|letters| s.pages()[0].plain_inks().get(&letters).copied())
    };
    for (background, shown) in [(LIGHT, BLACK), (DARK, WHITE)] {
        let mut s = DiagramSession::from_drawio(file(background).as_bytes()).unwrap();
        let line = s.pages()[0].edges.iter().find(|e| e.label == "No").unwrap();
        let many = Lettering::Line(line.id, Some(line.labels[0].id));
        s.retype(0, &[many], &[Retype::Color(NAMED)]).unwrap();
        assert_eq!(named(&s), [None; 2]);
        let all = [
            letters_of(&s, "Named text"),
            letters_of(&s, "Named line"),
            many,
        ];
        assert!(s.retype(0, &all, &[Retype::NoColor]).unwrap());
        assert!(!s.retype(0, &all, &[Retype::NoColor]).unwrap());
        let seen_on_dark = (background == DARK).then_some(WHITE);
        assert_eq!(named(&s), [seen_on_dark; 2]);
        let saved = write_drawio(&s).unwrap();
        assert!(!saved.contains("fontColor"), "{saved}");
        for s in [&s, &reopened(&s)] {
            for word in ["Named text", "Named line"] {
                assert_eq!(seen(s, word), (shown, true), "{word} {background}");
            }
            let page = s.pages()[0].lower().unwrap();
            assert_eq!(ink(&page.items, "many"), Some(shown), "{background}");
        }
        assert!(s.undo());
        assert_eq!(seen(&s, "Named text"), (NAMED, false));
        assert_eq!(seen(&s, "Named line"), (NAMED, false));
    }
}

/// Also from words inside the label, and where a holder has a colour to pass on.
#[test]
fn a_colour_inside_a_label_goes_too() {
    let mut s = DiagramSession::from_drawio(heirs().as_bytes()).unwrap();
    let black = letters_of(&s, "Black");
    assert!(s.retype(0, &[black], &[Retype::NoColor]).unwrap());
    assert_eq!(seen(&s, "Black"), (WHITE, true));
    assert_eq!(seen(&reopened(&s), "Black"), (WHITE, true));

    let xml = format!(
        r##"<mxGraphModel{DARK} pageWidth="640" pageHeight="480"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="one &lt;font color=&quot;#ff0000&quot;&gt;two&lt;/font&gt;" style="text;html=1;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="200" height="40" as="geometry"/></mxCell></root></mxGraphModel>"##
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let letters = letters_of(&s, "one two");
    assert!(s.retype(0, &[letters], &[Retype::NoColor]).unwrap());
    let saved = write_drawio(&s).unwrap();
    assert!(!saved.contains("ff0000"), "{saved}");
}

/// draw.io shows `fontColor=red` in red, so that is a colour of its own.
#[test]
fn a_colour_can_have_a_name() {
    let text = file(DARK).replace("#233952", "red");
    let mut s = DiagramSession::from_drawio(text.as_bytes()).unwrap();
    for word in NAMES {
        assert_eq!(seen(&s, word), ([255, 0, 0, 255], false), "{word}");
    }
    let id = s.pages()[0].nodes.iter().find(|n| n.label == NAMES[0]);
    let id = id.unwrap().id;
    s.move_node(0, id, 5., 5.).unwrap();
    assert_eq!(seen(&reopened(&s), NAMES[0]), ([255, 0, 0, 255], false));
    // These are no colours.
    for word in ["none", "default", "transparent", "reddish"] {
        let text = file(DARK).replace("#233952", word);
        let s = DiagramSession::from_drawio(text.as_bytes()).unwrap();
        assert_eq!(seen(&s, NAMES[0]), (WHITE, true), "{word}");
    }
}

/// Black for some words of a label without a colour is a colour as well.
#[test]
fn some_words_can_be_black_on_a_dark_page() {
    let colors = |s: &DiagramSession| -> Vec<Option<Color>> {
        let node = s.pages()[0].nodes.iter().find(|n| n.label == "Free");
        let mut text = TextBox::default();
        rosoom_core::label::rich(&mut text, node.unwrap().html_label.as_deref().unwrap());
        text.runs.iter().map(|run| run.color).collect()
    };
    let mut s = DiagramSession::from_drawio(file(DARK).as_bytes()).unwrap();
    let Lettering::Shape(id) = letters_of(&s, "Free") else {
        panic!("a shape");
    };
    let black = Retype::Color(BLACK);
    assert!(s.retype_words(0, id, 0..2, &black).unwrap());
    assert_eq!(colors(&s), [Some(BLACK), None]);
    assert_eq!(colors(&reopened(&s)), [Some(BLACK), None]);
    assert!(s.retype_words(0, id, 0..2, &Retype::NoColor).unwrap());
    assert!(colors(&s).iter().all(Option::is_none));
}

/// One text of each word, over what `cells` has.
fn over(background: &str, cells: &str, words: &[(&str, [i32; 4])]) -> String {
    let texts: String = words
        .iter()
        .map(|(word, [x, y, w, h])| {
            format!(
                r#"<mxCell id="{word}" value="{word}" style="text;html=0;align=center;verticalAlign=middle;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
            )
        })
        .collect();
    format!(
        r#"<mxGraphModel{background} pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}{texts}</root></mxGraphModel>"#
    )
}

fn boxed(style: &str, [x, y, w, h]: [i32; 4]) -> String {
    format!(
        r#"<mxCell id="b{x}-{y}" value="" style="html=0;strokeColor=none;{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
    )
}

/// The colour of the letters and of the line around them, in the viewer and in
/// the editor. Both are the same.
fn look(xml: &str, word: &str) -> (Color, Option<Color>) {
    fn find(items: &[Item], word: &str) -> Option<(Color, Option<Color>)> {
        items.iter().find_map(|item| match item {
            Item::Text(t) if t.text == word => Some((t.color, t.halo)),
            Item::Group { items, .. } => find(items, word),
            _ => None,
        })
    }
    let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let editor = session.pages()[0].lower().unwrap();
    let [viewer, editor] = [viewer, editor].map(|page| find(&page.items, word).unwrap());
    assert_eq!(viewer, editor, "{word}: the viewer and the editor");
    // The page says the same, but leaves out what is as usual on a light page.
    let page = &session.pages()[0];
    let whose = letters_of(&session, word);
    let told = page.plain_looks().get(&whose).map(|l| (l.color, l.halo));
    let usual = (BLACK, None);
    let dark = xml.contains(DARK);
    assert_eq!(told, (dark || editor != usual).then_some(editor), "{word}");
    assert_eq!(
        page.plain_inks().get(&whose).copied(),
        told.map(|(color, _)| color)
    );
    editor
}

#[test]
fn letters_on_a_gradient_go_by_the_colour_where_they_are() {
    let [en, ar, both] = ["Early", "متأخر", "Between"];
    let words = [
        (en, [50, 60, 80, 30]),
        (ar, [660, 60, 80, 30]),
        (both, [350, 60, 100, 30]),
    ];
    for background in ["", LIGHT, DARK] {
        for (direction, from, to) in [
            ("east", "#FFFFFF", "#101010"),
            ("west", "#101010", "#FFFFFF"),
        ] {
            let style =
                format!("fillColor={from};gradientColor={to};gradientDirection={direction};");
            let xml = over(background, &boxed(&style, [40, 40, 720, 80]), &words);
            assert_eq!(look(&xml, en), (BLACK, None), "{background} {direction}");
            assert_eq!(look(&xml, ar), (WHITE, None), "{background} {direction}");
        }
        // Steep: light under the first letters and dark under the last ones.
        let steep = boxed(
            "fillColor=#FFFFFF;gradientColor=#000000;gradientDirection=east;",
            [380, 40, 40, 80],
        );
        let (color, halo) = look(&over(background, &steep, &words), both);
        let other = if color == BLACK { WHITE } else { BLACK };
        assert_eq!(halo, Some(other), "{background}");
    }
}

#[test]
fn letters_on_a_picture_go_by_its_colours() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let picture = |marks: &str, place| {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40">{marks}</svg>"#
        );
        let style = format!(
            "shape=image;imageAspect=0;image=data:image/svg+xml,{};",
            STANDARD.encode(svg)
        );
        boxed(&style, place)
    };
    let dark = r##"<rect width="80" height="40" fill="#102030"/>"##;
    let light = r##"<rect width="80" height="40" fill="#F0E8D8"/>"##;
    let half = r##"<rect width="80" height="40" fill="#F0E8D8"/><g transform="translate(40 0)"><rect width="40" height="40" fill="#102030"/></g>"##;
    let faint = r##"<g opacity="0.1"><rect width="80" height="40" fill="#000000"/></g>"##;
    let place = [40, 40, 240, 120];
    for word in ["Harbour", "الميناء"] {
        let words = [(word, [100, 80, 120, 40])];
        for (marks, on_light, on_dark) in [
            (dark, (WHITE, None), (WHITE, None)),
            (light, (BLACK, None), (BLACK, None)),
            // What can be seen through shows the page.
            (faint, (BLACK, None), (WHITE, None)),
        ] {
            for (background, wanted) in [("", on_light), (LIGHT, on_light), (DARK, on_dark)] {
                let xml = over(background, &picture(marks, place), &words);
                assert_eq!(look(&xml, word), wanted, "{word} {marks} {background}");
            }
        }
        let xml = over(DARK, &picture(half, place), &words);
        let (color, halo) = look(&xml, word);
        assert_eq!(halo, Some(if color == BLACK { WHITE } else { BLACK }));
    }
}

#[test]
fn letters_on_dark_and_light_have_a_line_around_them() {
    let night = boxed("fillColor=#102030;", [40, 40, 200, 100]);
    let paper = boxed("fillColor=#FFFFFF;", [40, 40, 200, 100]);
    for word in ["Crossing", "تقاطع"] {
        // Its middle is just inside of the shape, or just outside.
        for (x, inside) in [(178, true), (182, false)] {
            let words = [(word, [x, 70, 120, 40])];
            let light = look(&over(LIGHT, &night, &words), word);
            let dark = look(&over(DARK, &paper, &words), word);
            let (white, black) = ((WHITE, Some(BLACK)), (BLACK, Some(WHITE)));
            assert_eq!(light, if inside { white } else { black }, "{word} {x}");
            assert_eq!(dark, if inside { black } else { white }, "{word} {x}");
        }
        // All of it on one of them.
        for (x, on_light, on_dark) in [(80, WHITE, BLACK), (400, BLACK, WHITE)] {
            let words = [(word, [x, 70, 120, 40])];
            assert_eq!(look(&over(LIGHT, &night, &words), word), (on_light, None));
            assert_eq!(look(&over(DARK, &paper, &words), word), (on_dark, None));
        }
    }
}

#[test]
fn a_picture_file_has_the_line_and_the_diagram_does_not() {
    let night = boxed("fillColor=#102030;", [40, 40, 200, 100]);
    let xml = over(
        "",
        &night,
        &[
            ("Crossing", [178, 70, 120, 40]),
            ("Night", [60, 70, 80, 40]),
        ],
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    for target in [
        Background::Light,
        Background::White,
        Background::Dark,
        Background::Any,
    ] {
        let svg = write_svg_with_options(&s, 0, PictureOptions { target }).unwrap();
        roxmltree::Document::parse(&svg).unwrap();
        // White letters can be read next to the shape when the page is dark.
        let known = target != Background::Dark;
        assert_eq!(svg.contains(r#"paint-order="stroke""#), known, "{target:?}");
        let end = svg.rfind(">Night<").unwrap();
        let text = &svg[svg[..end].rfind("<text").unwrap()..end];
        assert!(
            text.to_uppercase().contains("FILL=\"#FFFFFF\""),
            "{target:?}: {text}"
        );
    }
    assert!(write_drawio(&s).unwrap().contains(&xml));
    let id = s.pages()[0].nodes[1].id;
    s.move_node(0, id, 1., 1.).unwrap();
    assert!(!write_drawio(&s).unwrap().contains("fontColor"));
}

/// New shapes and connectors on a page of the file that is dark.
#[test]
fn what_is_new_can_be_read_on_a_dark_page() {
    use rosoom_core::{
        Box2, INK,
        edit::{NodeKind, RouteKind, Terminal},
    };
    let kinds = [
        RouteKind::Straight,
        RouteKind::RightAngled,
        RouteKind::Curved,
    ];
    for (en, word) in [(true, "Revise"), (false, "مراجعة")] {
        let xml = over(DARK, "", &[]);
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let place = |y| Box2::new(40., y, 160., 60.);
        let shape = s
            .insert_shape(0, 0, NodeKind::Rectangle, place(40.), word)
            .unwrap();
        let text = s
            .insert_shape(0, 0, NodeKind::TextBox, place(140.), word)
            .unwrap();
        let mut lines = Vec::new();
        for (i, kind) in kinds.into_iter().enumerate() {
            let y = 300. + 100. * i as f32;
            let ends = [Terminal::Point(40., y), Terminal::Point(400., y)];
            lines.push(s.connect(0, 0, ends[0], ends[1], kind, word).unwrap());
        }
        let looks = s.pages()[0].plain_looks();
        // On its own white, and on the page.
        assert_eq!(looks[&Lettering::Shape(shape)].color, BLACK);
        assert_eq!(looks[&Lettering::Shape(text)].color, WHITE);
        for id in &lines[..2] {
            assert_eq!(looks[&Lettering::Line(*id, None)].color, WHITE);
        }
        // A curved one is written in its own light blue.
        assert!(!looks.contains_key(&Lettering::Line(lines[2], None)));
        let saved = write_drawio(&s).unwrap();
        assert_eq!(saved.matches("fontColor=").count(), 1, "{en}: {saved}");
        let again = reopened(&s);
        let shown = |s: &DiagramSession| {
            let mut all: Vec<_> = s.pages()[0].plain_looks().into_values().collect();
            all.sort_by_key(|look| look.color);
            all
        };
        assert_eq!(shown(&again), shown(&s));
        // A colour that someone picks is written as always.
        s.retype(0, &[Lettering::Shape(text)], &[Retype::Color(NAMED)])
            .unwrap();
        assert!(write_drawio(&s).unwrap().contains("fontColor=#233952"));
    }
    // On a light page they are Rosoom's own dark blue, as ever.
    for background in ["", LIGHT] {
        let mut s = DiagramSession::from_drawio(over(background, "", &[]).as_bytes()).unwrap();
        let place = Box2::new(40., 40., 160., 60.);
        s.insert_shape(0, 0, NodeKind::Rectangle, place, "Revise")
            .unwrap();
        let node = &s.pages()[0].nodes[0];
        assert_eq!((node.text_color, node.plain_ink()), (INK, false));
        let ends = [Terminal::Point(40., 300.), Terminal::Point(400., 300.)];
        s.connect(0, 0, ends[0], ends[1], RouteKind::Straight, "Yes")
            .unwrap();
        assert!(!s.pages()[0].edges[0].plain_ink());
        assert_eq!(ink(&s.pages()[0].lower().unwrap().items, "Yes"), Some(INK));
    }
}

#[test]
fn the_style_for_new_shapes_counts_more_than_the_page() {
    use rosoom_core::{Box2, edit::NodeKind};
    let mut s = DiagramSession::from_drawio(file(DARK).as_bytes()).unwrap();
    let named = cell_of(&s, "Named text");
    let style = s.pages()[0].style_of(named).unwrap();
    s.set_default_style(style);
    let place = Box2::new(40., 880., 160., 60.);
    let id = s
        .insert_shape(0, 0, NodeKind::TextBox, place, "New")
        .unwrap();
    let node = s.pages()[0].nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!((node.text_color, node.plain_ink()), (NAMED, false));
}
