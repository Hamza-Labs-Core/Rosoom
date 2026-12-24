//! Labels are broken between words, never inside one, as in draw.io.
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{
    Box2, Item,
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
    let plain = shown("text;whiteSpace=wrap;html=1;verticalAlign=top;");
    assert!(plain[0].1 > 50, "{plain:?}");
    assert_eq!(plain.map(|(lines, _)| lines), [2; 2]);
    assert_eq!(shown(&format!("{life}spacingTop=36;")), plain);
    // Without room in the head, a name in its middle grows both ways.
    let middle = life.replace("verticalAlign=top;", "size=10;");
    let whole = shown("text;whiteSpace=wrap;html=1;verticalAlign=middle;");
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
        if text.contains('\n') {
            let below = rows.step(0, true).unwrap();
            assert!(below > text.find('\n').unwrap());
            assert_eq!(rows.step(0, false), None);
        }
        assert_eq!(rows.end(0, false), 0);
    }
}

#[test]
fn an_arrow_brings_the_caret_to_its_side() {
    let rows = |text: &str| {
        let mut s = DiagramSession::new_blank(900., 600.).unwrap();
        let shape = Box2::new(100., 100., 240., 120.);
        let id = s.add_node(0, NodeKind::Rectangle, shape, text).unwrap();
        s.pages()[0].label_rows(id).unwrap()
    };
    let x = |rows: &rosoom_core::edit::LabelRows, at| rows.caret(at).unwrap().0.x;
    let to = |rows: &rosoom_core::edit::LabelRows, at, right| rows.beside(at, at, right, false);
    let english = rows("abc\nde");
    assert_eq!(to(&english, 0, true), Some(1));
    assert_eq!(to(&english, 0, false), Some(0));
    // Over the end of a row to the next one, and back.
    assert_eq!(to(&english, 3, true), Some(4));
    assert_eq!(to(&english, 4, false), Some(3));
    let arabic = rows("بحر\nيد");
    assert_eq!(to(&arabic, 0, false), Some(2));
    assert_eq!(to(&arabic, 2, true), Some(0));
    assert_eq!(to(&arabic, 6, false), Some(7));
    assert_eq!(to(&arabic, 7, true), Some(6));
    // A selection ends at that side of it.
    assert_eq!(arabic.beside(0, 4, false, false), Some(4));
    assert_eq!(arabic.beside(0, 4, true, false), Some(0));
    assert_eq!(english.beside(0, 2, true, false), Some(2));
    assert_eq!(english.beside(0, 2, true, true), Some(3));
    // With both languages in a row it never turns back.
    for text in ["Order طلب 7 now", "طلب Order 7 جديد"] {
        let mixed = rows(text);
        let ways = [
            (false, 0),
            (false, text.len()),
            (true, 0),
            (true, text.len()),
        ];
        for (right, from) in ways {
            let mut at = from;
            for _ in 0..=text.len() {
                let next = to(&mixed, at, right).unwrap();
                if next == at {
                    break;
                }
                assert!(
                    (x(&mixed, next) > x(&mixed, at)) == right,
                    "{text} {at} {next}"
                );
                at = next;
            }
            assert_eq!(to(&mixed, at, right), Some(at), "{text}");
        }
    }
    // Nothing is drawn, so the field does as it likes.
    assert_eq!(rows("").beside(0, 0, true, false), None);
}
