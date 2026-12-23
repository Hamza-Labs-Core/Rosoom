//! Boxes of class diagrams, and the ends of the lines between them.
use rosoom_core::{
    Align, Arrow, Item, Page, Stroke, TextBox,
    arrow::build_connector,
    edit::DiagramSession,
    write::{write_drawio, write_svg},
};

const CLASS: &str = r#"<p style="margin: 0px; margin-top: 4px; text-align: center;"><b>Order</b></p><hr /><p style="margin: 0px; margin-left: 4px;">+ id: Int<br/>+ total: Money</p><hr /><p style="margin: 0px; margin-left: 4px;">+ pay()</p>"#;

fn file(html: &str, style: &str, height: u32) -> String {
    let value = html
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="c" value="{value}" style="{style}" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="{height}" as="geometry"/></mxCell></root></mxGraphModel>"#
    )
}

const FILL: &str =
    "verticalAlign=top;align=left;overflow=fill;fontSize=12;fontFamily=Helvetica;html=1;";

fn pages(xml: &str) -> [Page; 2] {
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    [
        session.pages()[0].lower().unwrap(),
        rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0),
    ]
}

/// The texts of a page, the heights of the lines in the label, and whether
/// something is cut.
fn seen(items: &[Item]) -> (Vec<TextBox>, Vec<f32>, bool) {
    let (mut texts, mut rules, mut cut) = (Vec::new(), Vec::new(), false);
    for item in items {
        match item {
            Item::Text(t) => texts.push(t.clone()),
            Item::Shape(s) if s.fill.is_none() && s.path.bounds().height() == 0. => {
                let b = s.path.bounds();
                assert_eq!((b.left(), b.right()), (40., 200.));
                rules.push(b.top());
            }
            Item::Group { items, clip, .. } => {
                let inner = seen(items);
                texts.extend(inner.0);
                rules.extend(inner.1);
                cut |= inner.2 || clip.is_some();
            }
            _ => {}
        }
    }
    (texts, rules, cut)
}

fn near(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05)
}

#[test]
fn a_class_box_has_lines_between_its_parts() {
    let xml = file(CLASS, FILL, 110);
    for page in pages(&xml) {
        let (texts, rules, cut) = seen(&page.items);
        // As a browser lays it out: 4 above the name, 14.4 for a row, and half
        // a letter on both sides of a line, which is 2 high.
        assert!(near(&rules, &[64.9, 107.7]), "{rules:?}");
        assert!(!cut);
        let rows: Vec<_> = texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(rows, ["Order", "+ id: Int", "+ total: Money", "+ pay()"]);
        assert_eq!(texts[0].align, Align::Center);
        assert_eq!(texts[0].content_box().center().0, 120.);
        assert!(texts[0].runs[0].bold);
        for t in &texts[1..] {
            assert_eq!((t.align, t.content_box().x), (Align::Left, 44.));
        }
        let tops: Vec<_> = texts.iter().map(|t| t.content_box().y).collect();
        assert!((tops[2] - tops[1] - 14.4).abs() < 0.01, "{tops:?}");
    }
    let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let svg = write_svg(&session, 0).unwrap();
    assert_eq!(svg.matches(r##"stroke="#9a9a9a""##).count(), 2, "{svg}");
    assert!(svg.contains("+ total: Money"));
}

#[test]
fn margins_and_spacers_are_those_of_a_browser() {
    // The class box of draw.io's own shapes.
    let html = r#"<p style="margin:0px;margin-top:4px;text-align:center;"><i>&lt;&lt;Interface&gt;&gt;</i><br/><b>Pay</b></p><hr size="1" style="border-style:solid;"/><div style="height:2px;"></div><hr>x"#;
    let [page, _] = pages(&file(html, FILL, 110));
    let (texts, rules, _) = seen(&page.items);
    // 40 + 4 + 2 * 14.4 + 6 for the first. Then 1, 6, 2 and 6 to the second.
    assert!(near(&rules, &[79.3, 94.3]), "{rules:?}");
    assert_eq!(texts[0].text, "<<Interface>>");
    assert_eq!(texts[1].align, Align::Center);
    // An empty row stays, white space between two paragraphs does not.
    let html = "<p>a</p>\n  <p><br></p><hr><div>b</div>";
    let [page, _] = pages(&file(html, FILL, 110));
    let (_, rules, _) = seen(&page.items);
    // Margins of one letter that touch count once: 12 + 14.4 + 12 + 14.4 + 12.
    assert!(near(&rules, &[105.3]), "{rules:?}");
}

#[test]
fn a_label_is_cut_only_where_the_file_says_so() {
    for (style, expected) in [
        (FILL.to_owned(), true),
        (FILL.replace("overflow=fill;", ""), false),
    ] {
        for page in pages(&file(CLASS, &style, 50)) {
            let (texts, rules, cut) = seen(&page.items);
            assert_eq!((texts.len(), rules.len(), cut), (4, 2, expected));
        }
    }
}

#[test]
fn a_class_box_in_arabic_reads_from_the_right() {
    let html = CLASS
        .replace("margin-left: 4px;", "margin-right: 4px;")
        .replace("Order", "طلب")
        .replace("+ pay()", "+ دفع()");
    let style = FILL.replace("align=left", "align=right");
    for page in pages(&file(&html, &style, 110)) {
        let (texts, ..) = seen(&page.items);
        assert_eq!(texts[3].rtl, Some(true));
        assert_eq!(texts[3].align, Align::Right);
        let b = texts[3].content_box();
        assert_eq!(b.x + b.w, 196.);
        assert_eq!(texts[1].rtl, Some(false));
    }
}

#[test]
fn editing_a_row_keeps_the_box() {
    let xml = file(CLASS, FILL, 130);
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = s.pages()[0].nodes[0].id;
    let label = s.pages()[0].nodes[0].label.clone();
    let value = xml
        .split_once("value=\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .unwrap()
        .0;
    assert!(write_drawio(&s).unwrap().contains(value));
    assert_eq!(label, "Order\n+ id: Int\n+ total: Money\n+ pay()");
    for (new, first_part) in [
        (label.replace("total", "sum"), 2),
        (label.replace("Money", "Money\n+ paid: Bool"), 3),
        (label.replace("Order", "Purchase"), 2),
        (label.replace("+ id: Int\n", ""), 1),
        (label.replace("\n+ total: Money", ""), 1),
        (label.replace("Int", "Text").replace("pay", "cancel"), 2),
        (label.replace("Int\n", "Int\n\n"), 3),
        (label.replace("Money\n", "Money\n\n"), 3),
    ] {
        s.set_node_label(0, id, &new, None).unwrap();
        assert!(!s.lost_label_formatting(), "{new}");
        let page = s.pages()[0].lower().unwrap();
        let (texts, rules, _) = seen(&page.items);
        let rows: Vec<_> = texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(rows.join("\n"), new);
        let height = first_part as f32 * 14.4 + 14.;
        assert!(near(&[rules[1] - rules[0]], &[height]), "{rules:?}");
        let saved = write_drawio(&s).unwrap();
        let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        assert_eq!(again.pages()[0].nodes[0].label, new);
        assert!(s.undo());
    }
}

fn head(kind: Arrow, filled: bool, size: f32) -> (rosoom_core::usvg::tiny_skia_path::Rect, f32) {
    let stroke = Stroke {
        width: 1.,
        end_arrow: true,
        end_kind: kind,
        end_fill: filled,
        end_size: Some(size),
        ..Stroke::default()
    };
    let built = build_connector(&[(0., 0.), (200., 0.)], &stroke).unwrap();
    let path = built.head_fills.first().or(built.head_strokes.first());
    let line = built.shaft_paths[0].bounds().right();
    (path.unwrap().bounds(), line)
}

#[test]
fn heads_of_draw_io_lines_have_its_size() {
    // The path of a hollow head is `size` and the width of the line long, and
    // its border ends where the line does.
    let (b, line) = head(Arrow::Diamond, false, 14.);
    assert!(near(
        &[b.left(), b.right(), b.height(), line],
        &[184.293, 199.293, 15., 184.293]
    ));
    let (b, line) = head(Arrow::Block, false, 16.);
    assert!(near(
        &[b.left(), b.right(), b.height(), line],
        &[181.882, 198.882, 17., 181.882]
    ));
    let (b, line) = head(Arrow::DiamondThin, false, 14.);
    assert!(near(
        &[b.right(), b.width(), b.height()],
        &[199.014, 15., 8.82]
    ));
    assert!(near(&[line], &[184.014]));
    // draw.io also strokes a filled one, so it is larger by that border.
    let (b, line) = head(Arrow::Diamond, true, 14.);
    assert!(near(
        &[b.right(), b.width(), b.height()],
        &[200., 16.414, 16.414]
    ));
    assert!(line > b.left() && line < b.right());
    let (b, _) = head(Arrow::Open, false, 12.);
    assert!(near(
        &[b.right(), b.width(), b.height()],
        &[198.882, 13., 13.]
    ));
}

#[test]
fn a_line_keeps_the_distance_that_the_file_asks_for() {
    let xml = |ends: &str| {
        format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" style="strokeColor=none;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="100" height="40" as="geometry"/></mxCell><mxCell id="b" style="strokeColor=none;" vertex="1" parent="1"><mxGeometry x="300" y="0" width="100" height="40" as="geometry"/></mxCell><mxCell id="e" style="endArrow=none;sourcePerimeterSpacing=5;targetPerimeterSpacing=8;{ends}" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#
        )
    };
    for (ends, expected) in [("", [105., 292.]), ("exitX=1;exitY=0.5;", [100., 292.])] {
        for page in pages(&xml(ends)) {
            let line = page.items.iter().find_map(|i| match i {
                Item::Connector { points, stroke } => Some(build_connector(points, stroke)),
                _ => None,
            });
            let b = line.unwrap().unwrap().shaft_paths[0].bounds();
            assert!(near(&[b.left(), b.right()], &expected), "{ends} {b:?}");
        }
    }
}
