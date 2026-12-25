//! Labels are broken between words, never inside one, as in draw.io.
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{
    Align, Box2, Item, Paragraph, TextBox,
    edit::{DiagramSession, NodeKind},
};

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

#[test]
fn each_paragraph_stands_at_its_own_side() {
    let text = "Title in the middle\nfirst line\nطلب جديد 7\n";
    let start = |part: &str| text.find(part).unwrap();
    let mut label = TextBox {
        bounds: Box2::new(100., 100., 300., 200.),
        text: text.into(),
        rtl: Some(false),
        runs: vec![rosoom_core::label::Run {
            range: start("first")..text.len(),
            bold: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let paragraph = |at, align, rtl| Paragraph {
        start: at,
        align,
        rtl: Some(rtl),
    };
    label.paragraphs = vec![
        paragraph(0, Align::Center, false),
        paragraph(start("first"), Align::Left, false),
        paragraph(start("طلب"), Align::Right, true),
    ];
    let lines = label.shaped_lines().unwrap();
    let parts: Vec<_> = lines.iter().map(|l| &text[l.range.clone()]).collect();
    assert_eq!(
        parts,
        ["Title in the middle\n", "first line\n", "طلب جديد 7\n"]
    );
    assert_eq!([false, false, true], [0, 1, 2].map(|i| lines[i].rtl));
    for line in &lines {
        let inside = |at: usize| (line.range.start..=line.range.end).contains(&at);
        assert!(line.glyphs.iter().all(|g| inside(g.byte)));
        assert!(line.carets.iter().all(|c| inside(c.byte)));
    }
    // The letters still know their run.
    assert!(lines[0].glyphs.iter().all(|g| g.span.is_none()));
    assert!(lines[1].glyphs.iter().all(|g| g.span == Some(0)));
    let lefts = lines
        .iter()
        .map(|l| label.left_at(l.range.start, l.width))
        .collect::<Vec<_>>();
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(near(lefts[0] + lines[0].width / 2., 250.), "{lefts:?}");
    assert!(near(lefts[1], 100.), "{lefts:?}");
    assert!(near(lefts[2] + lines[2].width, 400.), "{lefts:?}");

    // What does not fit is left out, as without paragraphs.
    label.bounds.h = 30.;
    let lines = label.shaped_lines().unwrap();
    assert_eq!(lines.len(), 2);
    assert!(lines[1].truncated);
}

#[test]
fn underlined_words_of_two_sizes_have_a_line_each() {
    let under = |size: Option<f32>| {
        let run = |range, size, color| rosoom_core::label::Run {
            range,
            size,
            color: Some(color),
            ..Default::default()
        };
        let label = TextBox {
            bounds: Box2::new(0., 0., 300., 100.),
            text: "Order today".into(),
            size: 40.,
            underline: true,
            runs: vec![
                run(0..6, None, [200, 0, 0, 255]),
                run(
                    6..11,
                    size,
                    [if size.is_some() { 0 } else { 200 }, 0, 0, 255],
                ),
            ],
            ..Default::default()
        };
        let items = rosoom_core::TextEngine::layout(&rosoom_render::LocalText, &label).unwrap();
        let lines = items.iter().filter_map(|item| match item {
            Item::Shape(s) if s.path.bounds().height() < 3. => {
                Some((s.path.bounds(), s.fill.clone()))
            }
            _ => None,
        });
        lines.collect::<Vec<_>>()
    };
    let lines = under(Some(20.));
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!((lines[0].0.height() - 2.4).abs() < 0.01, "{lines:?}");
    assert!((lines[1].0.height() - 1.2).abs() < 0.01, "{lines:?}");
    assert!((lines[0].0.right() - lines[1].0.left()).abs() < 0.5);
    assert_ne!(lines[0].1, lines[1].1);
    assert_eq!(under(None).len(), 1);
}

#[test]
fn a_long_label_of_a_line_is_not_cut() {
    for (text, style) in [
        ("ERmandOne / ERzeroToMany and more", ""),
        (
            "ERmandOne / ERzeroToMany and more",
            "fontStyle=1;align=left;",
        ),
        ("يصل الطلب إلى المخزن بعد موافقة المدير", ""),
    ] {
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" value="{text}" style="html=1;fontSize=14;strokeColor=none;{style}" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="20" y="60" as="sourcePoint"/><mxPoint x="580" y="60" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#
        );
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let editor = session.pages()[0].lower().unwrap();
        let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
        for (name, page) in [("editor", editor), ("viewer", viewer)] {
            let label = page
                .items
                .iter()
                .find_map(|i| match i {
                    Item::Text(t) => Some(t),
                    _ => None,
                })
                .expect("the label");
            let lines = label.shaped_lines().unwrap();
            assert_eq!(lines.len(), 1, "{name}: {text}");
            assert!(lines[0].width > 120., "longer than the usual box");
            assert!(
                lines[0].width <= label.content_box().w,
                "{name}: {text} is {} wide in {:?}",
                lines[0].width,
                label.content_box()
            );
        }
    }
}

#[test]
fn the_name_of_an_actor_shows_below_the_figure() {
    let shown = |style: &str| {
        let xml = format!(
            r#"<mxGraphModel pageWidth="300" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="w" value="Web customer" style="{style}" vertex="1" parent="1"><mxGeometry x="140" y="40" width="20" height="300" as="geometry"/></mxCell></root></mxGraphModel>"#
        );
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let editor = session.pages()[0].lower().unwrap();
        let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
        [editor, viewer].map(|page| {
            let lines = page
                .items
                .iter()
                .find_map(|i| match i {
                    Item::Text(t) => Some(t.shaped_lines().unwrap().len()),
                    _ => None,
                })
                .expect("the label");
            let map = rosoom_render::render(&page, 300, 400, &rosoom_render::LocalText).unwrap();
            let ink = map.pixels().iter().filter(|p| p.red() < 128).count();
            (lines, ink)
        })
    };
    let life = "shape=umlLifeline;participant=umlActor;perimeter=lifelinePerimeter;whiteSpace=wrap;html=1;verticalAlign=top;strokeColor=none;fillColor=none;";
    let plain = shown("text;align=center;whiteSpace=wrap;html=1;verticalAlign=top;");
    assert!(plain[0].1 > 50, "{plain:?}");
    assert_eq!(plain.map(|(lines, _)| lines), [2; 2]);
    assert_eq!(shown(&format!("{life}spacingTop=36;")), plain);
    // Without room in the head, a name in its middle grows both ways.
    let middle = life.replace("verticalAlign=top;", "size=10;");
    let whole = shown("text;align=center;whiteSpace=wrap;html=1;verticalAlign=middle;");
    assert_eq!(shown(&middle), whole);
}

#[test]
fn an_upright_name_stays_at_its_side_when_its_box_grows() {
    let left = |width: u32| {
        let xml = format!(
            r#"<mxGraphModel pageWidth="400" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="w" value="Shop" style="shape=umlLifeline;perimeter=lifelinePerimeter;whiteSpace=wrap;html=1;horizontal=0;verticalAlign=top;size=60;strokeColor=none;fillColor=none;" vertex="1" parent="1"><mxGeometry x="100" y="100" width="{width}" height="200" as="geometry"/></mxCell></root></mxGraphModel>"#
        );
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let page = session.pages()[0].lower().unwrap();
        let map = rosoom_render::render(&page, 400, 400, &rosoom_render::LocalText).unwrap();
        (0..map.pixels().len())
            .filter(|i| map.pixels()[*i].red() < 128)
            .map(|i| i % 400)
            .min()
            .expect("the name")
    };
    // Its top is at the left side, with and without room for the name.
    assert_eq!(left(4), left(100));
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

#[test]
fn a_long_name_in_a_cell_is_cut_at_the_cell() {
    let cell = Box2::new(144., 70., 120., 30.);
    for (name, align) in [
        ("international_customer_reference", "left;spacingLeft=6"),
        (
            "the name of a field with far too many words for one small cell",
            "left;spacingLeft=6",
        ),
        (
            "المرجع الدولي الكامل لكل عميل في كل بلد وكل مدينة",
            "right;spacingRight=6",
        ),
    ] {
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="w" value="{name}" style="shape=partialRectangle;connectable=0;top=0;left=0;bottom=0;right=0;overflow=hidden;whiteSpace=wrap;align={align};fillColor=none;fontSize=14;" vertex="1" parent="1"><mxGeometry x="{}" y="{}" width="{}" height="{}" as="geometry"/></mxCell></root></mxGraphModel>"#,
            cell.x, cell.y, cell.w, cell.h
        );
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let editor = session.pages()[0].lower().unwrap();
        let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
        for page in [editor, viewer] {
            let text = page.items.iter().find_map(|i| match i {
                Item::Text(t) => Some(t),
                _ => None,
            });
            // Nothing is painted outside this box.
            let b = text.expect("the label").clip_box();
            assert!(
                b.x >= cell.x
                    && b.y >= cell.y
                    && b.x + b.w <= cell.x + cell.w
                    && b.y + b.h <= cell.y + cell.h,
                "{name}: {b:?}"
            );
        }
        let svg = rosoom_core::write::write_svg(&session, 0).unwrap();
        assert!(svg.contains("clip-path"), "{name}");
    }
}

#[test]
fn every_place_in_the_text_has_a_place_on_the_page() {
    for (text, turn) in [
        ("Order 12\nNew", 0.),
        ("طلب رقم 12 جديد\nOrder", 0.),
        ("Order طلب 7", 30.),
    ] {
        let mut s = DiagramSession::new_blank(900., 600.).unwrap();
        let shape = Box2::new(100., 100., 240., 120.);
        let id = s.add_node(0, NodeKind::Rectangle, shape, text).unwrap();
        s.rotate_node(0, id, turn).unwrap();
        let rows = s.pages()[0].label_rows(id).unwrap();
        let area = rows.area();
        assert!(area.w > 1. && area.h > 1. && area.w < 300.);
        for (at, _) in text.char_indices() {
            let (caret, angle) = rows.caret(at).unwrap();
            assert_eq!(angle, turn);
            let (x, y) = caret.center();
            assert!((60. ..400.).contains(&x) && (60. ..260.).contains(&y));
            // Between an Arabic and an English word a place is drawn twice.
            let mixed = text.contains('ط');
            assert!(mixed || rows.hit((x, y)) == at, "{text:?} {at}");
        }
        let all: f32 = rows.selection(0..text.len()).iter().map(|b| b.0.w).sum();
        assert!(all > 10., "{text:?}");
        let first = rows.spot(0).unwrap();
        if text.contains('\n') {
            let below = rows.step(first, true).unwrap();
            assert!(below > text.find('\n').unwrap());
            assert_eq!(rows.step(first, false), None);
        }
        assert_eq!(rows.end(first, false).at, 0);
        let row = text.find('\n').unwrap_or(text.len());
        assert_eq!(rows.end(first, true).at, row);
    }
}

/// The label of a shape as it is drawn.
fn drawn(text: &str) -> rosoom_core::edit::LabelRows {
    let mut s = DiagramSession::new_blank(900., 600.).unwrap();
    let shape = Box2::new(100., 100., 240., 120.);
    let id = s.add_node(0, NodeKind::Rectangle, shape, text).unwrap();
    s.pages()[0].label_rows(id).unwrap()
}

#[test]
fn one_arrow_gets_through_the_whole_label_and_the_other_back() {
    for text in [
        "abc\nde",
        "بحر\nيد",
        "abc\nبحر",
        "بحر\nabc",
        "abc\nبحر\nde\nيد",
        "Order طلب 7 now",
        "طلب Order 7 جديد",
        "abc\nطلب Order 7",
        "طلب 12\nOrder طلب\nبحر",
        "abc\n\nبحر",
    ] {
        let rows = drawn(text);
        // Every side of a letter in each row.
        let all: usize = text.split('\n').map(|r| r.chars().count() + 1).sum();
        let start = rows.spot(0).unwrap();
        let end = rows.spot(text.len()).unwrap();
        for (from, way) in [(start, "on"), (end, "back")] {
            // The key that leaves the row there is the one to go on with.
            for right in [false, true] {
                let mut spots = vec![from];
                let mut down = None;
                loop {
                    let last = *spots.last().unwrap();
                    let (to, next) = rows.arrow(last, right, down, None).unwrap();
                    down = next;
                    if to == last {
                        break;
                    }
                    assert!(spots.len() < all, "{text:?} {way} goes round");
                    assert!(!spots.contains(&to), "{text:?} {way} comes back");
                    let place = |s| rows.caret_at(s).unwrap().0;
                    let (a, b) = (place(last), place(to));
                    if a.y == b.y {
                        assert!((b.x > a.x) == right, "{text:?} {last:?} {to:?}");
                    }
                    spots.push(to);
                }
                // The other key goes all the way back, over the same places.
                let mut back = vec![*spots.last().unwrap()];
                loop {
                    let last = *back.last().unwrap();
                    let (to, next) = rows.arrow(last, !right, down, None).unwrap();
                    down = next;
                    if to == last || back.len() > all {
                        break;
                    }
                    back.push(to);
                }
                assert!(back.len() >= spots.len(), "{text:?} {way}");
                for (a, b) in back.iter().zip(spots.iter().rev()) {
                    assert_eq!(rows.caret_at(*a), rows.caret_at(*b), "{text:?} {way}");
                }
            }
        }
        // From the outer side of the first row to the far side of the last.
        let rtl = text.starts_with(|c: char| c > '\u{600}');
        let mut spot = start;
        let mut down = None;
        let mut count = 1;
        while let Some((to, next)) = rows.arrow(spot, !rtl, down, None) {
            down = next;
            if to == spot {
                break;
            }
            (spot, count) = (to, count + 1);
            assert!(count <= all, "{text:?}");
        }
        assert_eq!(count, all, "{text:?}: every place once");
    }
}

#[test]
fn an_arrow_goes_to_its_side() {
    let to = |rows: &rosoom_core::edit::LabelRows, at, right| {
        let (to, _) = rows.arrow(rows.spot(at)?, right, None, None)?;
        Some(to.at)
    };
    let english = drawn("abc\nde");
    assert_eq!(to(&english, 0, true), Some(1));
    assert_eq!(to(&english, 0, false), Some(0));
    assert_eq!(to(&english, 3, true), Some(4));
    assert_eq!(to(&english, 4, false), Some(3));
    let arabic = drawn("بحر\nيد");
    assert_eq!(to(&arabic, 0, false), Some(2));
    assert_eq!(to(&arabic, 2, true), Some(0));
    assert_eq!(to(&arabic, 6, false), Some(7));
    assert_eq!(to(&arabic, 7, true), Some(6));
    // A selection ends at that side of it.
    let end = |rows: &rosoom_core::edit::LabelRows, right| {
        let (a, b) = (rows.spot(0).unwrap(), rows.spot(2).unwrap());
        rows.toward(a, b, right).at
    };
    assert_eq!((end(&english, true), end(&english, false)), (2, 0));
    assert_eq!((end(&arabic, true), end(&arabic, false)), (0, 2));
    // From below into the outer side of a row that ends with English words.
    let mixed = drawn("طلب PDF\nبحر");
    let below = mixed.spot("طلب PDF\n".len()).unwrap();
    let (spot, _) = mixed.arrow(below, true, None, None).unwrap();
    let sides = mixed.selection(0.."طلب PDF".len());
    let left = sides.iter().map(|b| b.0.x).fold(f32::MAX, f32::min);
    assert!((mixed.caret_at(spot).unwrap().0.x - left).abs() < 0.01);
    assert_eq!(spot.at, "طلب PDF".len());
    // Nothing is drawn, so the field does as it likes.
    assert_eq!(to(&drawn(""), 0, true), None);
}
