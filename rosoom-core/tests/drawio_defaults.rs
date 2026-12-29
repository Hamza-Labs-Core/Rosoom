//! A cell that leaves a style key out looks as it does in draw.io, and a save
//! still leaves the key out.
use rosoom_core::{
    Arrow, Box2, Color, Fill, Item, Stroke, TextBox, edit::DiagramSession, write::write_drawio,
};

const BLACK: Color = [0, 0, 0, 255];
const WHITE: Color = [255; 4];

fn file(shape: &str, line: &str) -> String {
    format!(
        r##"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="Shape"{shape} vertex="1" parent="1"><mxGeometry x="40" y="40" width="120" height="60" as="geometry"/></mxCell><mxCell id="e" value="Line"{line} edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="40" y="200" as="sourcePoint"/><mxPoint x="400" y="200" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"##
    )
}

struct Look {
    fill: Option<Color>,
    border: Option<Stroke>,
    shape_text: TextBox,
    line: Stroke,
    line_text: TextBox,
}

/// The same file in the viewer and in the editor.
fn looks(xml: &str) -> [Look; 2] {
    let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let editor = session.pages()[0].lower().unwrap();
    [viewer, editor].map(|page| {
        let text = |name: &str| {
            let found = page.items.iter().find_map(|i| match i {
                Item::Text(t) if t.text == name => Some(t.clone()),
                _ => None,
            });
            found.unwrap_or_else(|| panic!("no text {name}"))
        };
        let shape = page.items.iter().find_map(|i| match i {
            Item::Shape(s) => Some(s),
            _ => None,
        });
        Look {
            fill: shape.and_then(|s| match s.fill {
                Some(Fill::Solid(c)) => Some(c),
                Some(Fill::Linear { ref stops, .. }) => Some(stops[0].1),
                _ => None,
            }),
            border: shape.and_then(|s| s.stroke.clone()),
            shape_text: text("Shape"),
            line: page
                .items
                .iter()
                .find_map(|i| match i {
                    Item::Connector { stroke, .. } => Some(stroke.clone()),
                    _ => None,
                })
                .expect("a line"),
            line_text: text("Line"),
        }
    })
}

#[test]
fn missing_keys_look_like_drawio() {
    for (shape, line) in [
        ("", ""),
        (r#" style="""#, r#" style="""#),
        (r#" style="ellipse;html=0;""#, r#" style="html=0;""#),
        (
            r#" style="fillColor=default;strokeColor=default;fontColor=default;""#,
            r#" style="strokeColor=default;fontColor=default;""#,
        ),
    ] {
        for look in looks(&file(shape, line)) {
            assert_eq!(look.fill, Some(WHITE), "{shape}");
            let border = look.border.unwrap();
            assert_eq!((border.color, border.width), (BLACK, 1.), "{shape}");
            assert_eq!(look.shape_text.color, BLACK, "{shape}");
            assert_eq!(look.shape_text.size, 12., "{shape}");
            assert_eq!((look.line.color, look.line.width), (BLACK, 1.), "{line}");
            assert!(look.line.end_arrow && !look.line.start_arrow, "{line}");
            assert_eq!(look.line.end_kind, Arrow::Classic, "{line}");
            assert_eq!(look.line_text.color, BLACK, "{line}");
            assert_eq!(look.line_text.size, 11., "{line}");
        }
    }
}

#[test]
fn values_and_named_styles_still_win() {
    let shape = r##" style="ellipse;fillColor=#112233;strokeColor=#445566;strokeWidth=3;fontColor=#778899;fontSize=20;""##;
    let line = r##" style="strokeColor=#445566;strokeWidth=3;fontColor=#778899;fontSize=20;endArrow=block;""##;
    for look in looks(&file(shape, line)) {
        assert_eq!(look.fill, Some([0x11, 0x22, 0x33, 255]));
        assert_eq!(look.border.unwrap().width, 3.);
        assert_eq!(look.shape_text.size, 20.);
        assert_eq!(look.line.end_kind, Arrow::Triangle);
        assert_eq!(look.line.color, [0x44, 0x55, 0x66, 255]);
        assert_eq!(look.line_text.color, [0x77, 0x88, 0x99, 255]);
        assert_eq!(look.line_text.size, 20.);
    }
    // draw.io applies names and values in order, so the later one wins.
    let blue = [0xda, 0xe8, 0xfc, 255];
    let red = [255, 0, 0, 255];
    for (style, fill) in [
        ("ellipse;blue;", blue),
        ("ellipse;plain-blue;", blue),
        ("ellipse;blue;fillColor=#ff0000;", red),
        ("ellipse;fillColor=#ff0000;blue;", blue),
        ("ellipse;fillColor=light-dark(#ff0000, #00ff00);", red),
        (
            "ellipse;fillColor=light-dark(rgb(255, 0, 0), rgb(0, 255, 0));",
            red,
        ),
        ("ellipse;fillColor=rgb(255,0,0);", red),
        ("ellipse;fillColor=rgb(255,0);", [255; 4]),
    ] {
        for look in looks(&file(&format!(r#" style="{style}""#), "")) {
            assert_eq!(look.fill, Some(fill), "{style}");
        }
    }
    for look in looks(&file(r#" style="ellipse;fillColor=none;""#, "")) {
        assert_eq!(look.fill, None);
    }
    for look in looks(&file(r#" style="text;""#, "")) {
        assert!(look.fill.is_none() && look.border.is_none());
    }
}

/// A line in red with a further label that names neither size nor colour.
#[test]
fn a_further_label_has_its_own_defaults() {
    let more = r#"<mxCell id="l" value="More" style="edgeLabel;html=1;" vertex="1" connectable="0" parent="e"><mxGeometry x="0.5" relative="1" as="geometry"/></mxCell></root>"#;
    let line = r##" style="strokeColor=#ff0000;fontColor=#ff0000;fontSize=20;""##;
    let xml = file("", line).replace("</root>", more);
    let more = |page: rosoom_core::Page| {
        let text = page.items.into_iter().find_map(|i| match i {
            Item::Text(t) if t.text == "More" => Some(t),
            _ => None,
        });
        let text = text.expect("the further label");
        (text.size, text.color)
    };
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(more(s.pages()[0].lower().unwrap()), (11., BLACK));
    let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
    assert_eq!(more(viewer), (11., BLACK));
    // One made here names both, so draw.io shows the same.
    let place = rosoom_core::edit::Place {
        along: -0.5,
        ..Default::default()
    };
    let e = s.pages()[0].edges[0].id;
    s.add_label(0, e, place, "New").unwrap();
    let saved = write_drawio(&s).unwrap();
    let new = &saved[saved.find("value=\"New\"").unwrap()..];
    let new = &new[..new.find("vertex=").unwrap()];
    assert!(
        new.contains("fontSize=20") && new.contains("fontColor=#FF0000"),
        "{new}"
    );
}

#[test]
fn a_shape_that_is_bold_by_name_can_be_made_plain() {
    use rosoom_core::edit::{Lettering, Retype};
    for name in ["swimlane;", "label;"] {
        let xml = file(&format!(r#" style="{name}""#), "");
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let shape = Lettering::Shape(s.pages()[0].nodes[0].id);
        assert!(s.pages()[0].typeface(shape).unwrap().bold, "{name}");
        assert!(s.retype(0, &[shape], &[Retype::Bold(false)]).unwrap());
        let s = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
        let shape = Lettering::Shape(s.pages()[0].nodes[0].id);
        assert!(!s.pages()[0].typeface(shape).unwrap().bold, "{name}");
    }
}

#[test]
fn a_save_does_not_write_the_defaults() {
    for (shape, line) in [
        ("", ""),
        (r#" style="ellipse;html=0;""#, r#" style="html=0;""#),
        (r#" style="text;""#, r#" style="endArrow=none;""#),
    ] {
        let xml = file(shape, line);
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        assert!(write_drawio(&s).unwrap().contains(&xml), "{shape}");
        let id = s.pages()[0].nodes[0].id;
        s.move_node(0, id, 10., 0.).unwrap();
        let saved = write_drawio(&s).unwrap();
        for key in [
            "fillColor",
            "strokeColor",
            "strokeWidth",
            "fontColor",
            "fontSize",
        ] {
            assert!(!saved.contains(key), "{key}: {saved}");
        }
    }
}

#[test]
fn a_recoloured_line_keeps_its_label_ink() {
    let xml = file("", "");
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = s.pages()[0].edges[0].id;
    s.set_edge_style(0, id, [255, 0, 0, 255], 2., (false, true))
        .unwrap();
    assert_eq!(s.pages()[0].edges[0].label_color, Some(BLACK));
}

#[test]
fn text_keeps_the_distance_drawio_gives_it() {
    // Centred text has the same space on both sides, so it stays in the middle.
    for (style, x, y) in [
        ("align=center;verticalAlign=middle;", 0., 0.),
        ("align=left;verticalAlign=top;", 2., 7.),
        ("align=right;verticalAlign=bottom;", 0., -3.),
        ("align=left;verticalAlign=top;spacing=0;", 0., 5.),
        ("align=left;verticalAlign=top;overflow=fill;", 0., 0.),
    ] {
        for look in looks(&file(&format!(r#" style="{style}""#), "")) {
            let b = look.shape_text.bounds;
            assert_eq!((b.x, b.y), (40. + x, 40. + y), "{style}");
            let side = f32::from(style.ends_with("top;") || style.ends_with("bottom;")) * 2.;
            assert_eq!(b.w, 120. - side, "{style}");
            assert_eq!(b.h, 60., "a small label keeps its lines");
        }
    }
}

#[test]
fn a_line_label_breaks_only_where_the_file_says_so() {
    let long = "A much longer label than one hundred and twenty pixels";
    for (style, wraps) in [("html=1;", false), ("html=1;whiteSpace=wrap;", true)] {
        let xml = file("", &format!(r#" style="{style}""#))
            .replace("value=\"Line\"", &format!("value=\"{long}\""));
        let page = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
        let text = page.items.iter().find_map(|i| match i {
            Item::Text(t) if t.text == long => Some(t),
            _ => None,
        });
        assert_eq!(text.unwrap().no_wrap, !wraps, "{style}");
    }
}

#[test]
fn a_label_beside_its_shape_has_room_for_its_text() {
    let flat = r#"width="160" height="10" as="geometry"/>"#;
    let named = |style: &str, size: &str, label: &str| {
        let xml = file(&format!(r#" style="{style}""#), "");
        let xml = xml.replace("value=\"Shape\"", &format!("value=\"{label}\""));
        let from = xml.find("width=").unwrap();
        let to = from + xml[from..].find("/>").unwrap() + 2;
        let xml = format!("{}{size}{}", &xml[..from], &xml[to..]);
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let pages = [
            rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0),
            session.pages()[0].lower().unwrap(),
        ];
        pages.map(|page| {
            let text = page.items.into_iter().find_map(|i| match i {
                Item::Text(t) if t.text == label => Some(t),
                _ => None,
            });
            text.expect("the label")
        })
    };
    let below = "line;verticalLabelPosition=bottom;verticalAlign=top;";
    let above = "line;verticalLabelPosition=top;verticalAlign=bottom;";
    for t in named(below, flat, "Phase") {
        assert!(t.bounds.h >= t.size * 1.2, "{:?}", t.bounds);
    }
    for t in named(above, flat, "Phase") {
        // It ends at the line, not in it.
        assert!(t.bounds.h >= t.size * 1.2 && t.bounds.y + t.bounds.h <= 40.);
    }
    let long = "A label that needs three lines or more below a line as short as this";
    for t in named(below, flat, long) {
        assert!(t.bounds.h >= t.size * 1.3 * 3., "{:?}", t.bounds);
        assert_eq!(t.bounds.w, 160.);
    }
    let bracket = "shape=curlyBracket;labelPosition=left;align=right;whiteSpace=nowrap;";
    let narrow = r#"width="20" height="120" as="geometry"/>"#;
    for t in named(bracket, narrow, "Curly bracket") {
        // As wide as its text (66 to 73, by font), not 20 as the shape.
        assert!(t.no_wrap && t.bounds.w > 60., "{:?}", t.bounds);
        assert!(
            (t.bounds.x + t.bounds.w - 40.).abs() <= 3.,
            "{:?}",
            t.bounds
        );
    }
}

/// A word keeps together also where its own letters are larger or bold.
#[test]
fn a_formatted_word_is_not_broken_in_a_narrow_shape() {
    for (html, plain) in [
        (
            "Our <font style=\"font-size: 24px\">wonderful</font> plan",
            "Our wonderful plan",
        ),
        (
            "The <b>internationalization</b> team",
            "The internationalization team",
        ),
        (
            "خطة <font style=\"font-size: 24px\">الاستقلالية</font> الجديدة",
            "خطة الاستقلالية الجديدة",
        ),
        ("فريق <b>المستشفيات</b> الجديد", "فريق المستشفيات الجديد"),
    ] {
        let html = html
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;");
        for width in (30..150).step_by(4) {
            let xml = format!(
                r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="{html}" style="html=1;whiteSpace=wrap;" vertex="1" parent="1"><mxGeometry x="200" y="40" width="{width}" height="200" as="geometry"/></mxCell></root></mxGraphModel>"#
            );
            let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            for page in [
                rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0),
                session.pages()[0].lower().unwrap(),
            ] {
                let mut texts = page.items.into_iter().filter_map(|i| match i {
                    Item::Text(t) if t.text == plain => Some(t),
                    _ => None,
                });
                let text = texts.next().expect("the label");
                // The tests for the web have no fonts.
                let Ok(lines) = text.shaped_lines() else {
                    return;
                };
                for line in &lines[1..] {
                    let at = line.range.start;
                    let before = plain[..at].chars().next_back();
                    assert_eq!(before, Some(' '), "{width}: {plain} is broken at {at}");
                }
            }
        }
    }
}

#[test]
fn a_waypoint_is_a_dot_in_the_colour_of_its_line() {
    let red = [255, 0, 0, 255];
    for (style, color) in [
        ("shape=waypoint;fillColor=none;strokeColor=#ff0000;", red),
        ("shape=waypoint;fillColor=#00ff00;strokeColor=#ff0000;", red),
        ("shape=waypoint;size=6;", BLACK),
    ] {
        for look in looks(&file(&format!(r#" style="{style}""#), "")) {
            assert_eq!(look.fill, Some(color), "{style}");
            assert_eq!(look.border.unwrap().color, color, "{style}");
        }
    }
}

/// The line is level at 200, with its middle at 220.
#[test]
fn a_line_label_hangs_from_its_point() {
    for (style, x, y) in [
        ("", 160., 186.),
        ("verticalAlign=bottom;", 160., 169.),
        ("verticalAlign=top;", 160., 207.),
        ("verticalAlign=bottom;spacing=0;", 160., 171.),
        ("align=left;", 222., 186.),
        ("align=right;", 100., 186.),
        // A point has no sides to stand at.
        ("labelPosition=left;align=right;", 100., 186.),
    ] {
        for along in [0., 0.5] {
            let xml = file("", &format!(r#" style="html=1;{style}""#)).replace(
                r#"<mxGeometry relative="1""#,
                &format!(r#"<mxGeometry x="{along}" relative="1""#),
            );
            let [viewer, editor] = looks(&xml).map(|look| look.line_text.bounds);
            let (x, y) = (x + along * 180., y);
            assert!(
                (viewer.x - x).abs() < 0.01 && (viewer.y - y).abs() < 0.01,
                "{style} at {along}: {viewer:?}"
            );
            assert!(
                (editor.x - x).abs() < 0.01 && (editor.y - y).abs() < 0.01,
                "{style} at {along}: {editor:?}"
            );
            // A label that is dragged is drawn where it will be.
            let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            let (page, edge) = (&s.pages()[0], &s.pages()[0].edges[0]);
            let spot = page.label_spot(edge.id, None, edge.place).unwrap();
            let drawn = page.label_spots()[0].bounds;
            assert!(
                (spot.bounds.x - drawn.x).abs() < 0.01 && (spot.bounds.y - drawn.y).abs() < 0.01,
                "{style} at {along}"
            );
        }
    }
}

#[test]
fn a_line_is_cut_only_where_its_label_is() {
    for (style, cut) in [
        ("", true),
        ("align=left;", true),
        ("verticalAlign=bottom;", false),
        ("verticalAlign=top;", false),
    ] {
        for look in looks(&file("", &format!(r#" style="html=1;{style}""#))) {
            let gap = look.line.label_gap.expect("a place for the label");
            let covers = gap.y < 200. && gap.y + gap.h > 200.;
            assert_eq!(covers, cut, "{style}: {gap:?}");
            if style == "align=left;" {
                assert!((gap.x - 221.).abs() < 0.01, "{gap:?}");
            }
        }
    }
}

#[test]
fn the_side_of_a_line_label_is_kept() {
    let xml = file(
        "",
        r#" style="html=1;verticalAlign=bottom;align=left;spacingBottom=3;""#,
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let at = |s: &DiagramSession| s.pages()[0].label_spots()[0].bounds;
    let before = at(&s);
    let id = s.pages()[0].edges[0].id;
    s.set_edge_style(0, id, [255, 0, 0, 255], 2., (false, true))
        .unwrap();
    let saved = write_drawio(&s).unwrap();
    for key in ["verticalAlign=bottom;", "align=left;", "spacingBottom=3;"] {
        assert!(saved.contains(key), "{key}");
    }
    let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(at(&again), before);
    // The cell of a copy is all Rosoom's own writing.
    s.duplicate_selection(0, 0, &[], [id], (0., 50.)).unwrap();
    let copied = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    let spots = copied.pages()[0].label_spots();
    let moved = Box2::new(before.x, before.y + 50., before.w, before.h);
    assert_eq!(spots.len(), 2);
    assert_eq!([spots[0].bounds, spots[1].bounds], [before, moved]);
}
