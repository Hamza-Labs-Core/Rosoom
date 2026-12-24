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
    let (texts, rules, cut) = all(items);
    let rules = rules.into_iter().map(|r| {
        assert_eq!((r.0, r.1), (40., 200.));
        r.2
    });
    (texts, rules.collect(), cut)
}

/// The same with both ends of each line: left, right and height.
fn all(items: &[Item]) -> (Vec<TextBox>, Vec<(f32, f32, f32)>, bool) {
    let (mut texts, mut rules, mut cut) = (Vec::new(), Vec::new(), false);
    for item in items {
        match item {
            Item::Text(t) => texts.push(t.clone()),
            Item::Shape(s) if s.fill.is_none() && s.path.bounds().height() == 0. => {
                let b = s.path.bounds();
                rules.push((b.left(), b.right(), b.top()));
            }
            Item::Group { items, clip, .. } => {
                let inner = all(items);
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
    // draw.io's own 2 pixels of spacing are left out only by `overflow=fill`.
    for (style, expected, left) in [
        (FILL.to_owned(), true, 40.),
        (FILL.replace("overflow=fill;", ""), false, 42.),
    ] {
        for page in pages(&file(CLASS, &style, 50)) {
            let (texts, rules, cut) = all(&page.items);
            assert_eq!((texts.len(), rules.len(), cut), (4, 2, expected));
            assert!(rules.iter().all(|r| r.0 == left), "{rules:?}");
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

#[test]
fn typing_letter_by_letter_keeps_the_box() {
    for (row, typed) in [
        ("+ pay()", "+ go()"),
        ("Order", "Pay"),
        ("+ id: Int", "+ no"),
        ("+ total: Money", "- sum"),
    ] {
        let xml = file(CLASS, FILL, 130);
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let id = s.pages()[0].nodes[0].id;
        let label = s.pages()[0].nodes[0].label.clone();
        let (a, b) = label.split_once(row).unwrap();
        let erase = (0..row.len()).rev().map(|n| &row[..n]);
        let write = (1..=typed.len()).map(|n| &typed[..n]);
        for part in erase.chain(write) {
            s.set_node_label(0, id, format!("{a}{part}{b}"), None)
                .unwrap();
            assert!(!s.lost_label_formatting(), "{row}: {part:?}");
            let (_, rules, _) = seen(&s.pages()[0].lower().unwrap().items);
            assert_eq!(rules.len(), 2, "{row}: {part:?}");
        }
        // The new row is where the old one was.
        let (texts, ..) = seen(&s.pages()[0].lower().unwrap().items);
        let new = texts.iter().find(|t| t.text == typed).unwrap();
        assert_eq!(new.align == Align::Center, row == "Order");
        assert_eq!(new.runs.iter().any(|r| r.bold), row == "Order");
        let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
        assert_eq!(again.pages()[0].nodes[0].label, format!("{a}{typed}{b}"));
    }
}

#[test]
fn rows_typed_after_the_last_one_belong_to_its_part() {
    let xml = file(CLASS, FILL, 160);
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = s.pages()[0].nodes[0].id;
    let mut label = s.pages()[0].nodes[0].label.clone();
    for c in "\n+ a\n\n+ b".chars() {
        label.push(c);
        s.set_node_label(0, id, label.clone(), None).unwrap();
        assert!(!s.lost_label_formatting(), "{label:?}");
    }
    let (texts, rules, _) = seen(&s.pages()[0].lower().unwrap().items);
    assert_eq!(rules.len(), 2);
    assert_eq!(texts.last().unwrap().text, "+ b");
    assert_eq!(texts.last().unwrap().content_box().x, 44.);
    // And away again, with the whole last part.
    while label.len() > "Order\n+ id: Int\n+ total: Money".len() {
        label.pop();
        s.set_node_label(0, id, label.clone(), None).unwrap();
        assert!(!s.lost_label_formatting(), "{label:?}");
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
fn the_other_heads_have_draw_io_s_size_too() {
    let at = |kind, filled, size| {
        let (b, line) = head(kind, filled, size);
        [b.left(), b.right(), b.top(), b.bottom(), line]
    };
    // A dot is around the end of the line.
    let dot = [196., 204., -4., 4., 196.];
    assert!(near(&at(Arrow::Oval, false, 8.), &dot));
    assert!(near(&at(Arrow::Oval, true, 8.), &dot));
    // The radius of a circle is the size and the width of the line.
    let circle = [179., 199., -10., 10., 179.];
    for kind in [Arrow::Circle, Arrow::CirclePlus] {
        assert!(near(&at(kind, false, 9.), &circle));
        assert!(near(&at(kind, true, 9.), &circle));
    }
    // Bars and feet are the size, the line and one more.
    for (kind, expected) in [
        (Arrow::ErOne, [195., 195., -5., 5., 200.]),
        (Arrow::ErMandOne, [190., 195., -5., 5., 200.]),
        (Arrow::ErMany, [190., 200., -5., 5., 200.]),
        (Arrow::ErOneToMany, [190., 200., -5., 5., 200.]),
        (Arrow::ErZeroToMany, [181., 200., -5., 5., 181.]),
        (Arrow::ErZeroToOne, [181., 200., -5., 5., 181.]),
        (Arrow::Cross, [185., 195., -5., 5., 200.]),
        (Arrow::Dash, [185., 195., -5., 5., 200.]),
        (Arrow::BaseDash, [200., 200., -5., 5., 200.]),
        (Arrow::Box, [190., 200., -5., 5., 190.]),
        (Arrow::HalfCircle, [190., 200., -10., 10., 190.]),
    ] {
        let found = at(kind, false, 8.);
        assert!(near(&found, &expected), "{kind:?} {found:?}");
    }
    // Half a head is above a level line at both of its ends.
    let stroke = Stroke {
        width: 1.,
        start_arrow: true,
        start_kind: Arrow::OpenAsync,
        end_arrow: true,
        end_kind: Arrow::OpenAsync,
        ..Stroke::default()
    };
    let built = build_connector(&[(0., 0.), (200., 0.)], &stroke).unwrap();
    assert_eq!(built.head_strokes.len(), 2);
    for path in &built.head_strokes {
        assert!(near(
            &[path.bounds().top(), path.bounds().bottom()],
            &[-3.5, 0.]
        ));
    }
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

const HEADS: [Arrow; 23] = [
    Arrow::Triangle,
    Arrow::BlockThin,
    Arrow::Classic,
    Arrow::ClassicThin,
    Arrow::Open,
    Arrow::OpenThin,
    Arrow::Diamond,
    Arrow::DiamondThin,
    Arrow::Oval,
    Arrow::Circle,
    Arrow::CirclePlus,
    Arrow::HalfCircle,
    Arrow::Async,
    Arrow::OpenAsync,
    Arrow::DoubleBlock,
    Arrow::Box,
    Arrow::Cross,
    Arrow::Dash,
    Arrow::BaseDash,
    Arrow::ErMandOne,
    Arrow::ErOneToMany,
    Arrow::ErZeroToOne,
    Arrow::ErZeroToMany,
];

#[test]
fn the_ends_of_a_short_line_of_rosoom_leave_a_gap() {
    let area = |points: &[(f32, f32)], stroke: &Stroke| {
        let built = build_connector(points, stroke).unwrap();
        let paths = built.head_fills.iter().chain(&built.head_strokes);
        let bounds = paths.map(|p| p.compute_tight_bounds().unwrap());
        bounds
            .map(|b| (b.left(), b.right()))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
            .unwrap()
    };
    for start_kind in HEADS {
        for end_kind in HEADS {
            for (length, filled) in [(8., true), (8., false), (20., true), (20., false)] {
                let both = Stroke {
                    width: 1.,
                    sleek: true,
                    start_arrow: true,
                    start_kind,
                    start_fill: filled,
                    end_arrow: true,
                    end_kind,
                    end_fill: filled,
                    ..Stroke::default()
                };
                // As one line, and as one with a bend.
                for points in [
                    vec![(0., 0.), (length, 0.)],
                    vec![(0., 0.), (length / 2., 0.), (length, 0.)],
                ] {
                    // Both ends, told apart by the side of the middle they start on.
                    let built = build_connector(&points, &both).unwrap();
                    let mut paths = built.head_fills.clone();
                    paths.extend(built.head_strokes.clone());
                    let bounds = |p: &rosoom_core::Path| p.compute_tight_bounds().unwrap();
                    paths.sort_by(|a, b| {
                        let middle = |p| bounds(p).left() + bounds(p).right();
                        middle(a).total_cmp(&middle(b))
                    });
                    let start = (bounds(&paths[0]).left(), bounds(&paths[0]).right());
                    let last = bounds(paths.last().unwrap());
                    let case = format!("{start_kind:?} {end_kind:?} {length} {filled}");
                    assert!(start.1 + 1. <= last.left(), "{case}: {start:?} {last:?}");
                }
            }
        }
    }
    // One end alone stays on its line, and a long line has ends of full size.
    for kind in HEADS {
        let one = Stroke {
            width: 1.,
            sleek: true,
            end_arrow: true,
            end_kind: kind,
            end_fill: false,
            ..Stroke::default()
        };
        let (left, _) = area(&[(0., 0.), (9., 0.)], &one);
        assert!(left >= 0., "{kind:?} {left}");
        let (near, far) = (
            area(&[(0., 0.), (60., 0.)], &one),
            area(&[(0., 0.), (600., 0.)], &one),
        );
        assert!((near.1 - near.0 - far.1 + far.0).abs() < 0.01, "{kind:?}");
    }
}

/// draw.io never makes the ends of a line smaller, also where they overlap.
#[test]
fn the_ends_of_a_short_line_of_a_file_keep_their_size() {
    for kind in HEADS {
        for (filled, bend) in [(true, false), (false, false), (true, true), (false, true)] {
            let stroke = Stroke {
                width: 1.,
                start_arrow: true,
                start_kind: kind,
                start_fill: filled,
                start_size: Some(6.),
                end_arrow: true,
                end_kind: kind,
                end_fill: filled,
                end_size: Some(6.),
                ..Stroke::default()
            };
            // Where each part of the two ends begins and stops, from its own
            // end of the line. The start comes first in each list.
            let ends = |length: f32| {
                let mut points = vec![(0., 0.), (length, 0.)];
                if bend {
                    points.insert(1, (length / 2., 0.));
                }
                let built = build_connector(&points, &stroke).unwrap();
                let mut found = Vec::new();
                for paths in [&built.head_fills, &built.head_strokes] {
                    assert_eq!(paths.len() % 2, 0);
                    for (i, path) in paths.iter().enumerate() {
                        let b = path.compute_tight_bounds().unwrap();
                        let from = if i < paths.len() / 2 { 0. } else { length };
                        found.extend([b.left() - from, b.right() - from, b.height()]);
                    }
                }
                found
            };
            let long = ends(600.);
            assert!(!long.is_empty());
            for length in [20., 30.] {
                let short = ends(length);
                assert_eq!(short.len(), long.len());
                for (a, b) in short.iter().zip(&long) {
                    assert!(
                        (a - b).abs() < 0.01,
                        "{kind:?} {length}: {short:?} {long:?}"
                    );
                }
            }
        }
    }
}

/// The parts of a small hollow end stay apart.
#[test]
fn small_hollow_ends_of_rosoom_stay_open() {
    let stroke = Stroke {
        width: 2.,
        sleek: true,
        start_arrow: true,
        start_kind: Arrow::ErZeroToMany,
        start_fill: false,
        end_arrow: true,
        end_kind: Arrow::ErZeroToMany,
        end_fill: false,
        ..Stroke::default()
    };
    let end = |length| build_connector(&[(0., 0.), (length, 0.)], &stroke).unwrap();
    let (short, long) = (end(20.), end(200.));
    assert_eq!(long.head_stroke_width, 2.);
    assert!(short.head_stroke_width < 1.2, "{}", short.head_stroke_width);
}

#[test]
fn the_ring_of_a_zero_end_is_white_unless_the_file_empties_it() {
    let xml = |ends: &str| {
        format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" style="endArrow=ERzeroToMany;startArrow=ERzeroToOne;{ends}" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="20" y="40" as="sourcePoint"/><mxPoint x="220" y="40" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#
        )
    };
    let white = |ends: &str| {
        let s = DiagramSession::from_drawio(xml(ends).as_bytes()).unwrap();
        let svg = write_svg(&s, 0).unwrap();
        svg.matches(r##"fill="#ffffff" fill-opacity="1.000""##)
            .count()
    };
    for (ends, count) in [
        ("", 2),
        ("endFill=1;startFill=0;", 1),
        ("endFill=0;startFill=0;", 0),
    ] {
        for page in pages(&xml(ends)) {
            let Some(Item::Connector { points, stroke }) = page
                .items
                .iter()
                .find(|i| matches!(i, Item::Connector { .. }))
            else {
                panic!("no line")
            };
            let built = build_connector(points, stroke).unwrap();
            assert_eq!(built.head_blanks.iter().flatten().count(), count, "{ends}");
            // The white is exactly inside the ring.
            for blank in built.head_blanks.iter().flatten() {
                let b = blank.bounds();
                assert!((b.width() - b.height()).abs() < 0.01 && b.width() > 4.);
                assert!(
                    built
                        .head_strokes
                        .iter()
                        .any(|p| (p.bounds().left() - b.left()).abs() < 0.01
                            || (p.bounds().right() - b.right()).abs() < 0.01)
                );
            }
        }
        assert_eq!(
            white(ends),
            white("endFill=0;startFill=0;") + count,
            "{ends}"
        );
    }
}
