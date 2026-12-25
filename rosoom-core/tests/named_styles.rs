//! The styles of draw.io's `default.xml`, which a cell names without a value,
//! such as `icon;`. Each one looks as in draw.io, and a save leaves it alone.
use rosoom_core::{
    Align, Anchor, Color, Fill, Item, Page, TextBox,
    edit::{DiagramSession, Lettering, Retype},
    write::write_drawio,
};

const NONE: &str = "fillColor=none;gradientColor=none;strokeColor=none;";
const SIZE: &str = r#"x="40" y="40" width="120" height="60""#;
/// A square of 8×8.
const SVG: &str = "image=data:image/svg+xml,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI4IiBoZWlnaHQ9IjgiPjxyZWN0IHdpZHRoPSI4IiBoZWlnaHQ9IjgiLz48L3N2Zz4=;";

/// Every named style and what it stands for, from `default.xml`.
fn styles() -> Vec<(String, String)> {
    let bottom = "labelBackgroundColor=default;verticalAlign=top;verticalLabelPosition=bottom;";
    let label = "fontStyle=1;align=left;verticalAlign=middle;spacing=2;spacingLeft=52;imageWidth=42;imageHeight=42;rounded=1;";
    let icon = "align=center;imageAlign=center;verticalLabelPosition=bottom;verticalAlign=top;labelBackgroundColor=default;spacing=0;spacingLeft=0;spacingTop=6;fontStyle=0;imageWidth=48;imageHeight=48;";
    let mut all =
        vec![
        ("text", format!("{NONE}align=left;verticalAlign=top;")),
        (
            "edgeLabel",
            format!("{NONE}align=left;verticalAlign=top;labelBackgroundColor=default;fontSize=11;"),
        ),
        ("label", format!("shape=label;{label}")),
        ("icon", format!("shape=label;{label}{icon}")),
        (
            "swimlane",
            "shape=swimlane;fontSize=12;fontStyle=1;startSize=23;".into(),
        ),
        ("ellipse", "shape=ellipse;perimeter=ellipsePerimeter;".into()),
        ("rhombus", "shape=rhombus;perimeter=rhombusPerimeter;".into()),
        (
            "triangle",
            "shape=triangle;perimeter=trianglePerimeter;".into(),
        ),
        (
            "line",
            "shape=line;strokeWidth=4;labelBackgroundColor=default;verticalAlign=top;spacingTop=8;"
                .into(),
        ),
        ("image", format!("shape=image;{bottom}")),
        (
            "roundImage",
            format!("shape=image;{bottom}perimeter=ellipsePerimeter;"),
        ),
        (
            "rhombusImage",
            format!("shape=image;{bottom}perimeter=rhombusPerimeter;"),
        ),
        ("fancy", "shadow=1;glass=1;".into()),
    ]
        .into_iter()
        .map(|(name, says)| (name.to_owned(), says))
        .collect::<Vec<_>>();
    for (name, end, fill, line) in [
        ("gray", "#B3B3B3", "#F5F5F5", "#666666"),
        ("blue", "#7EA6E0", "#DAE8FC", "#6C8EBF"),
        ("green", "#97D077", "#D5E8D4", "#82B366"),
        ("turquoise", "#67AB9F", "#D5E8D4", "#6A9153"),
        ("yellow", "#FFD966", "#FFF2CC", "#D6B656"),
        ("orange", "#FFA500", "#FFCD28", "#D79B00"),
        ("red", "#EA6B66", "#F8CECC", "#B85450"),
        ("pink", "#B5739D", "#E6D0DE", "#996185"),
        ("purple", "#8C6C9C", "#E1D5E7", "#9673A6"),
    ] {
        let paint = format!("gradientColor={end};fillColor={fill};strokeColor={line};");
        all.push((name.into(), format!("shadow=1;glass=1;{paint}")));
        all.push((format!("plain-{name}"), paint));
    }
    all
}

/// One cell, and a line that meets it from below on the left.
fn file(style: &str, value: &str) -> String {
    format!(
        r##"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="{value}" style="{style}" vertex="1" parent="1"><mxGeometry {SIZE} as="geometry"/></mxCell><mxCell id="e" style="html=0;" edge="1" parent="1" source="a"><mxGeometry relative="1" as="geometry"><mxPoint x="0" y="300" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"##
    )
}

fn open(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

fn viewer(xml: &str) -> Page {
    rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0)
}

fn both(xml: &str) -> [Page; 2] {
    [viewer(xml), open(xml).pages()[0].lower().unwrap()]
}

fn text(page: &Page, words: &str) -> TextBox {
    let found = page.items.iter().find_map(|i| match i {
        Item::Text(t) if t.text == words => Some(t.clone()),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no text {words}: {:?}", page.items))
}

/// All that can be seen of a page.
fn seen(page: &Page) -> Vec<&Item> {
    let shown = |i: &&Item| !matches!(i, Item::Shape(s) if s.fill.is_none() && s.stroke.is_none());
    page.items.iter().filter(shown).collect()
}

/// From where the letters begin at their left and upper side.
fn corner(t: &TextBox) -> (f32, f32) {
    (t.bounds.x + t.insets[0], t.bounds.y + t.insets[1])
}

/// Where a picture is, and how much larger than its 8 pixels.
fn picture(page: &Page) -> (f32, f32, f32) {
    let found = page.items.iter().find_map(|i| match i {
        Item::Group {
            transform, items, ..
        } if matches!(items[..], [Item::Svg(_)]) => {
            Some((transform.tx, transform.ty, transform.sx))
        }
        _ => None,
    });
    found.expect("a picture")
}

#[test]
fn a_named_style_is_the_same_as_its_keys() {
    for (name, says) in styles() {
        // The name can be anywhere, and what comes after it still counts.
        for (named, written) in [
            (format!("{name};html=0;"), format!("{says}html=0;")),
            (format!("html=0;{name};"), format!("html=0;{says}")),
            (
                format!("html=0;{name};fontStyle=2;align=right;strokeColor=#112233;"),
                format!("html=0;{says}fontStyle=2;align=right;strokeColor=#112233;"),
            ),
            (
                format!("align=right;fontStyle=4;{name};html=0;"),
                format!("align=right;fontStyle=4;{says}html=0;"),
            ),
        ] {
            for picture in ["", SVG] {
                let picture = if matches!(&*name, "label" | "icon") || name.ends_with("mage") {
                    picture
                } else {
                    ""
                };
                let a = both(&file(&format!("{named}{picture}"), "Shape"));
                let b = both(&file(&format!("{written}{picture}"), "Shape"));
                for (a, b) in a.iter().zip(&b) {
                    let (a, b) = (seen(a), seen(b));
                    assert_eq!(a.len(), b.len(), "{named}: {a:?} {b:?}");
                    for (a, b) in a.into_iter().zip(b) {
                        if matches!(a, Item::Group { .. }) {
                            continue; // Pictures have a test of their own.
                        }
                        assert_eq!(a, b, "{named}");
                    }
                }
            }
        }
    }
}

#[test]
fn text_is_where_drawio_puts_it() {
    use {Align::*, Anchor::*};
    // draw.io leaves 2 px around a text, and 5 more above one at the top.
    for (style, align, anchor, left, top, size, bold) in [
        ("text;", Left, Top, Some(42.), Some(47.), 12., false),
        ("edgeLabel;", Left, Top, Some(42.), Some(47.), 11., false),
        ("label;", Left, Middle, Some(94.), None, 12., true),
        // Below the shape.
        ("icon;", Center, Top, None, Some(111.), 12., false),
        ("line;", Center, Top, None, Some(55.), 12., false),
        ("group;", Center, Top, None, Some(47.), 12., false),
        ("swimlane;", Center, Middle, None, None, 12., true),
        ("ellipse;", Center, Middle, None, None, 12., false),
        ("blue;", Center, Middle, None, None, 12., false),
    ] {
        for page in both(&file(style, "Shape")) {
            let t = text(&page, "Shape");
            assert_eq!((t.align, t.anchor), (align, anchor), "{style}");
            assert_eq!((t.size, t.bold), (size, bold), "{style}");
            let (x, y) = corner(&t);
            // Rosoom keeps the text of every rounded box out of its corners.
            let off = if matches!(style, "label;" | "icon;") {
                3.
            } else {
                0.01
            };
            assert!(left.is_none_or(|v| (x - v).abs() < off), "{style}: {x}");
            assert!(top.is_none_or(|v| (y - v).abs() < off), "{style}: {y}");
            if style == "swimlane;" {
                // In the middle of a title of 23 px.
                assert!((t.bounds.center().1 - 51.5).abs() < 0.01, "{t:?}");
            }
        }
    }
}

#[test]
fn a_shape_without_a_named_style_has_its_text_in_the_same_place_after_a_save() {
    for style in [
        "html=1;fillColor=#DAE8FC;",
        "",
        "blue;",
        "rounded=0;html=0;",
    ] {
        let mut s = open(&file(style, "Shape"));
        let id = s.pages()[0].nodes[0].id;
        let left = [Retype::Align(Align::Left)];
        assert!(s.retype(0, &[Lettering::Shape(id)], &left).unwrap());
        let saved = write_drawio(&s).unwrap();
        assert!(
            saved.contains(&format!(r#"style="{style}align=left;""#)),
            "{saved}"
        );
        let place = |s: &DiagramSession| corner(&text(&s.pages()[0].lower().unwrap(), "Shape"));
        assert_eq!(place(&s), (42., 40.), "{style}");
        assert_eq!(place(&open(&saved)), (42., 40.), "{style}");
    }
}

#[test]
fn a_named_style_does_not_move_what_is_in_it() {
    for holder in ["group;", "text;", "label;", "swimlane;", "blue;", "html=0;"] {
        let cell = |id: &str, parent: &str, style: &str| {
            format!(
                r#"<mxCell id="{id}" value="" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="30" y="20" width="200" height="150" as="geometry"/></mxCell>"#
            )
        };
        let cells =
            cell("a", "1", holder) + &cell("b", "a", holder) + &cell("c", "b", "rounded=0;");
        let xml = format!(
            r#"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
        );
        for page in both(&xml) {
            let last = page.items.iter().rev().find_map(|i| match i {
                Item::Shape(s) => Some(s.path.bounds()),
                _ => None,
            });
            let b = last.expect("the inner box");
            for (is, want) in [(b.left(), 90.), (b.top(), 60.), (b.right(), 290.)] {
                assert!((is - want).abs() < 0.1, "{holder}: {b:?}");
            }
        }
    }
}

#[test]
fn a_flat_line_shows_its_name() {
    for height in ["1", "10"] {
        let size = format!(r#"height="{height}""#);
        let xml = file("line;", "Phase").replace(r#"height="60""#, &size);
        for page in both(&xml) {
            let t = text(&page, "Phase");
            assert!((corner(&t).1 - 55.).abs() < 0.01, "{height}");
        }
    }
}

#[test]
fn outlines_and_colours_are_those_of_the_name() {
    let (white, black): (Color, Color) = ([255; 4], [0, 0, 0, 255]);
    let (pale, blue) = ([0xDA, 0xE8, 0xFC, 255], [0x6C, 0x8E, 0xBF, 255]);
    for (style, fill, border) in [
        ("text;", None, None),
        ("edgeLabel;", None, None),
        ("group;", None, None),
        ("html=0;group;", None, None),
        ("html=1;group;", None, None),
        ("label;", Some(white), Some((black, 1.))),
        ("icon;", Some(white), Some((black, 1.))),
        ("html=0;ellipse;", Some(white), Some((black, 1.))),
        ("blue;", Some(pale), Some((blue, 1.))),
        ("plain-blue;", Some(pale), Some((blue, 1.))),
        ("fancy;", Some(white), Some((black, 1.))),
    ] {
        for page in both(&file(style, "")) {
            let shape = page.items.iter().find_map(|i| match i {
                Item::Shape(s) if s.fill.is_some() || s.stroke.is_some() => Some(s),
                _ => None,
            });
            let color = shape.and_then(|s| match &s.fill {
                Some(Fill::Solid(c)) => Some(*c),
                Some(Fill::Linear { stops, .. }) => Some(stops[0].1),
                _ => None,
            });
            assert_eq!(color, fill, "{style}");
            let line = shape.and_then(|s| s.stroke.as_ref());
            assert_eq!(line.map(|s| (s.color, s.width)), border, "{style}");
            // An empty shape does not show the name of its style.
            assert!(
                !page.items.iter().any(|i| matches!(i, Item::Text(_))),
                "{style}"
            );
        }
    }
    for page in both(&file("line;", "")) {
        let width = page.items.iter().find_map(|i| match i {
            Item::Shape(s) => s.stroke.as_ref().map(|s| s.width),
            _ => None,
        });
        assert_eq!(width, Some(4.));
    }
}

#[test]
fn a_picture_has_the_size_and_place_of_its_style() {
    for (name, place, align, left, top) in [
        // 42 px, 7 from the left, with the text beside it.
        (
            "label;",
            Some((47., 49., 42. / 8.)),
            Align::Left,
            Some(94.),
            None,
        ),
        // 48 px in the middle, with the text below the shape.
        (
            "icon;",
            Some((76., 46., 6.)),
            Align::Center,
            None,
            Some(111.),
        ),
        // As large as fits, with the text below it.
        (
            "image;",
            Some((70., 40., 7.5)),
            Align::Center,
            None,
            Some(107.),
        ),
        (
            "roundImage;",
            Some((70., 40., 7.5)),
            Align::Center,
            None,
            Some(107.),
        ),
        // What a file says itself counts in the editor too.
        (
            "shape=label;align=left;spacingLeft=60;",
            None,
            Align::Left,
            Some(102.),
            None,
        ),
        (
            "shape=image;",
            Some((70., 40., 7.5)),
            Align::Center,
            None,
            None,
        ),
    ] {
        for page in both(&file(&format!("{name}{SVG}"), "Shape")) {
            let (x, y, scale) = picture(&page);
            if let Some((px, py, size)) = place {
                let near = |a: f32, b: f32| (a - b).abs() < 0.01;
                assert!(
                    near(x, px) && near(y, py) && near(scale, size),
                    "{name}: {x} {y} {scale}"
                );
            }
            let t = text(&page, "Shape");
            assert_eq!(t.align, align, "{name}");
            let (x, y) = corner(&t);
            assert!(left.is_none_or(|v| (x - v).abs() < 0.01), "{name}: {x}");
            assert!(top.is_none_or(|v| (y - v).abs() < 0.01), "{name}: {y}");
        }
    }
}

#[test]
fn a_line_stops_at_the_border_of_a_named_picture() {
    let start = |style: &str| {
        both(&file(&format!("{style}{SVG}"), "")).map(|page| {
            let points = page.items.iter().find_map(|i| match i {
                Item::Connector { points, .. } => Some(points[0]),
                _ => None,
            });
            let (x, y) = points.expect("the line");
            // How far out it is, with the border of the box at 1.
            ((x - 100.) / 60., (y - 70.) / 30.)
        })
    };
    for (x, y) in start("roundImage;") {
        assert!((x.hypot(y) - 1.).abs() < 0.02, "{x} {y}");
    }
    for (x, y) in start("rhombusImage;") {
        assert!((x.abs() + y.abs() - 1.).abs() < 0.02, "{x} {y}");
    }
    for (x, y) in start("image;") {
        assert!((x.abs().max(y.abs()) - 1.).abs() < 0.02, "{x} {y}");
    }
}

/// A line at 200 with a further label in its middle.
fn labelled(line: &str, label: &str) -> String {
    format!(
        r##"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" style="{line}" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="40" y="200" as="sourcePoint"/><mxPoint x="400" y="200" as="targetPoint"/></mxGeometry></mxCell><mxCell id="l" value="More" style="{label}" vertex="1" connectable="0" parent="e"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"##
    )
}

#[test]
fn a_label_on_a_line_begins_at_its_point() {
    for (label, size) in [("edgeLabel;", 11.), ("text;", 12.)] {
        for page in both(&labelled("html=0;", label)) {
            let t = text(&page, "More");
            assert_eq!(
                (t.align, t.anchor, t.size),
                (Align::Left, Anchor::Top, size)
            );
            let (x, y) = corner(&t);
            assert!(
                (x - 222.).abs() < 0.01 && (y - 207.).abs() < 0.01,
                "{x} {y}"
            );
        }
    }
    // draw.io writes these two in every label of its own.
    let centred = "edgeLabel;align=center;verticalAlign=middle;";
    for page in both(&labelled("html=0;", centred)) {
        let (x, y) = text(&page, "More").bounds.center();
        assert!(
            (x - 220.).abs() < 0.01 && (y - 200.).abs() < 0.01,
            "{x} {y}"
        );
    }
}

fn line_look(page: &Page) -> (Color, f32) {
    let found = page.items.iter().find_map(|i| match i {
        Item::Connector { stroke, .. } => Some((stroke.color, stroke.width)),
        _ => None,
    });
    found.expect("a line")
}

#[test]
fn a_line_has_the_colour_of_its_named_style() {
    let blue = [0x6C, 0x8E, 0xBF, 255];
    for page in both(&labelled("html=0;blue;", "text;")) {
        assert_eq!(line_look(&page), (blue, 1.));
    }
    // One that gets another colour keeps it, and so does its copy.
    let mut s = open(&labelled("html=0;blue;", "text;"));
    let id = s.pages()[0].edges[0].id;
    let red = [255, 0, 0, 255];
    s.set_edge_style(0, id, red, 1., (false, true)).unwrap();
    s.duplicate_selection(0, 0, &[], [id], (0., 50.)).unwrap();
    let again = open(&write_drawio(&s).unwrap());
    assert_eq!(again.pages()[0].edges.len(), 2);
    for e in &again.pages()[0].edges {
        assert_eq!(e.stroke.color, red);
    }
}

#[test]
fn a_save_writes_no_default_into_a_named_style() {
    let mut names: Vec<String> = styles().into_iter().map(|(name, _)| name).collect();
    names.push("group".into());
    // A group without a label too.
    let bare = ("group".to_owned(), "");
    for (name, words) in names.into_iter().map(|name| (name, "Shape")).chain([bare]) {
        for style in [format!("{name};"), format!("html=0;{name};myKey=7;")] {
            let xml = file(&style, words);
            let mut s = open(&xml);
            assert!(write_drawio(&s).unwrap().contains(&xml), "{style}");
            let id = s.pages()[0].nodes[0].id;
            s.move_node(0, id, 10., 0.).unwrap();
            let saved = write_drawio(&s).unwrap();
            assert!(saved.contains(r#"x="50""#), "{saved}");
            assert!(saved.contains(&format!(r#"style="{style}""#)), "{saved}");
        }
    }
    for label in ["edgeLabel;", "text;"] {
        let xml = labelled("html=0;blue;", label);
        assert!(write_drawio(&open(&xml)).unwrap().contains(&xml), "{label}");
    }
    // A wide arrow, on a connector as in draw.io and on a shape.
    for style in ["arrow;", "html=1;arrow;endSize=30;"] {
        let line = file("html=0;", "Shape").replacen(
            r#"id="e" style="html=0;""#,
            &format!(r#"id="e" style="{style}""#),
            1,
        );
        for xml in [line, file(style, "Shape")] {
            assert_eq!(xml.matches(style).count(), 1);
            assert!(write_drawio(&open(&xml)).unwrap().contains(&xml), "{xml}");
        }
    }
}

#[test]
fn a_change_writes_only_its_own_key() {
    for name in ["label;", "swimlane;", "ellipse;", "line;", "blue;"] {
        let mut s = open(&file(name, "Shape"));
        let id = s.pages()[0].nodes[0].id;
        s.set_node_style(0, id, None, Some([0, 128, 0, 255]), None)
            .unwrap();
        let saved = write_drawio(&s).unwrap();
        let style = format!(r#"style="{name}strokeColor=#008000;""#);
        assert!(saved.contains(&style), "{saved}");
        assert_eq!(open(&saved).pages()[0].nodes[0].stroke, [0, 128, 0, 255]);
    }
    for name in ["text;", "label;"] {
        let mut s = open(&file(name, "Shape"));
        let whose = Lettering::Shape(s.pages()[0].nodes[0].id);
        // It is at the left already.
        let left = [Retype::Align(Align::Left)];
        assert!(!s.retype(0, &[whose], &left).unwrap(), "{name}");
        let centre = [Retype::Align(Align::Center)];
        assert!(s.retype(0, &[whose], &centre).unwrap(), "{name}");
        let saved = write_drawio(&s).unwrap();
        let style = format!(r#"style="{name}align=center;""#);
        assert!(saved.contains(&style), "{saved}");
        for page in both(&saved) {
            assert_eq!(text(&page, "Shape").align, Align::Center, "{name}");
        }
    }
}

#[test]
fn a_copy_of_a_named_style_looks_the_same() {
    let places = |s: &DiagramSession| -> Vec<_> {
        let page = s.pages()[0].lower().unwrap();
        let texts = page.items.iter().filter_map(|i| match i {
            Item::Text(t) => Some((t.align, t.anchor, t.bold, t.size, corner(t))),
            _ => None,
        });
        texts.collect()
    };
    let group = ("group".to_owned(), String::new());
    for (name, _) in styles().into_iter().chain([group]) {
        for picture in ["", SVG] {
            if !picture.is_empty() && !matches!(&*name, "label" | "icon") && !name.ends_with("mage")
            {
                continue;
            }
            let name = format!("{name};{picture}");
            let mut s = open(&file(&name, "Shape"));
            let id = s.pages()[0].nodes[0].id;
            s.duplicate_selection(0, 0, &[id], [], (0., 200.)).unwrap();
            // On the screen, and in the file.
            for places in [places(&s), places(&open(&write_drawio(&s).unwrap()))] {
                let [(align, anchor, bold, size, (x, y)), copy] = places[..] else {
                    panic!("{name}: {places:?}")
                };
                assert_eq!((copy.0, copy.1), (align, anchor), "{name}");
                assert_eq!((copy.2, copy.3), (bold, size), "{name}");
                let (u, v) = copy.4;
                let near = (u - x).abs() < 0.01 && (v - y - 200.).abs() < 0.01;
                assert!(near, "{name}: {places:?}");
            }
        }
    }
}

#[test]
fn undo_brings_a_named_style_back_as_it_was() {
    let group = ("group".to_owned(), String::new());
    for (name, _) in styles().into_iter().chain([group]) {
        let xml = file(&format!("{name};"), "Shape");
        let mut s = open(&xml);
        let (page, first) = (s.pages()[0].clone(), write_drawio(&s).unwrap());
        assert!(first.contains(&xml), "{name}");
        let id = page.nodes[0].id;
        let changes = [Retype::Italic(true), Retype::Align(Align::Right)];
        s.move_node(0, id, 10., 10.).unwrap();
        assert!(s.retype(0, &[Lettering::Shape(id)], &changes).unwrap());
        if !matches!(&*name, "text" | "edgeLabel" | "group") {
            s.set_node_style(0, id, None, Some([0, 128, 0, 255]), None)
                .unwrap();
        }
        s.duplicate_selection(0, 0, &[id], [], (0., 200.)).unwrap();
        let changed = write_drawio(&s).unwrap();
        assert_ne!(changed, first, "{name}");
        while s.undo() {}
        assert_eq!(s.pages()[0], page, "{name}");
        assert_eq!(write_drawio(&s).unwrap(), first, "{name}");
        while s.redo() {}
        assert_eq!(write_drawio(&s).unwrap(), changed, "{name}");
    }
}
