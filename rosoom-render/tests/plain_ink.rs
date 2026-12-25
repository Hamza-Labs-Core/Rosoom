// SPDX-License-Identifier: MPL-2.0
//! Letters without a colour in the file, in a PNG of a page that is dark itself.
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{
    Box2, Color, Item,
    edit::DiagramSession,
    picture::{Background, PictureOptions},
    write::write_svg_with_options,
};
use rosoom_render::{LocalText, picture_region};

/// The darkest and the lightest pixel of a part of the picture.
fn tones(s: &DiagramSession, target: Background, part: Box2) -> (u8, u8) {
    let (w, h) = (2 * part.w as u32, 2 * part.h as u32);
    let page = &s.pages()[0];
    let options = PictureOptions { target };
    let pix = picture_region(page, options, part, w, h, &LocalText).unwrap();
    let light = pix.pixels().iter().map(|p| p.green());
    (light.clone().min().unwrap(), light.max().unwrap())
}

#[test]
fn titles_are_dark_on_a_light_bar_and_letters_on_the_page_are_white() {
    let cell = |word: &str, style: &str, x: i32| {
        format!(
            r#"<mxCell id="{word}" value="{word}" style="html=0;strokeColor=none;{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="40" width="160" height="100" as="geometry"/></mxCell>"#
        )
    };
    let cells = cell("Lane", "swimlane;startSize=30;fillColor=#FFF2CC;", 40)
        + &cell(
            "Table",
            "shape=table;startSize=30;container=1;childLayout=tableLayout;fillColor=#FFF2CC;",
            240,
        )
        + &cell(
            "Beside",
            "fillColor=#FFF2CC;labelPosition=right;align=left;",
            440,
        )
        + r#"<mxCell id="line" value="Revise" style="html=0;strokeColor=none;rosoomAutoCurve=1;curved=1;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="40" y="220" as="sourcePoint"/><mxPoint x="240" y="220" as="targetPoint"/></mxGeometry></mxCell>"#;
    let xml = format!(
        r##"<mxGraphModel background="#1C1F24" pageWidth="900" pageHeight="300"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"##
    );
    let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    for target in [Background::Any, Background::White, Background::Dark] {
        for (title, x) in [("Lane", 50.), ("Table", 250.)] {
            // Green is 0xF2 in the bar, so more than that would be white letters.
            let (dark, light) = tones(&s, target, Box2::new(x, 44., 140., 22.));
            assert!(dark < 60 && light <= 0xF2, "{title}: {dark} to {light}");
        }
        for (label, part) in [
            ("Beside", Box2::new(602., 70., 80., 40.)),
            ("Revise", Box2::new(100., 205., 80., 30.)),
        ] {
            // Green is 0x1F in the page, so less than that would be black letters.
            let (dark, light) = tones(&s, target, part);
            assert!(dark >= 0x1F && light > 230, "{label}: {dark} to {light}");
        }
    }
}

/// The colour of every text of a page.
fn inks(items: &[Item], found: &mut Vec<Color>) {
    for item in items {
        match item {
            Item::Text(t) => found.push(t.color),
            Item::Group { items, .. } => inks(items, found),
            _ => {}
        }
    }
}

/// Letters are black where they are seen on white, and white on the dark page:
/// in the viewer, the editor, a PNG and an SVG.
fn check(case: &str, cells: &str, black: bool) {
    let xml = format!(
        r##"<mxGraphModel background="#1C1F24" pageWidth="640" pageHeight="480"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"##
    );
    let color = if black { [0, 0, 0, 255] } else { [255; 4] };
    let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
    let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    for (name, page) in [
        ("viewer", viewer),
        ("editor", s.pages()[0].lower().unwrap()),
    ] {
        let mut found = Vec::new();
        inks(&page.items, &mut found);
        assert_eq!(found, [color], "{case}: {name}");
    }
    // Nothing but black letters is darker than the page, whose green is 0x1F.
    let (dark, _) = tones(&s, Background::Any, Box2::new(0., 0., 640., 480.));
    assert_eq!(dark < 0x1F, black, "{case}: PNG, {dark}");
    let options = PictureOptions {
        target: Background::Any,
    };
    let svg = write_svg_with_options(&s, 0, options).unwrap();
    let texts: Vec<_> = svg.split("<text ").skip(1).collect();
    assert!(!texts.is_empty(), "{case}: SVG");
    let fill = if black { "000000" } else { "FFFFFF" };
    for text in texts {
        let (_, rest) = text.split_once("fill=\"#").unwrap();
        assert!(
            rest[..6].eq_ignore_ascii_case(fill),
            "{case}: SVG, {}",
            &rest[..6]
        );
    }
}

fn cell(value: &str, style: &str, [x, y, w, h]: [i32; 4]) -> String {
    format!(
        r#"<mxCell id="c{x}-{y}-{w}" value="{value}" style="html=0;strokeColor=none;{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
    )
}

const LINES: &str =
    "one&#10;two&#10;three&#10;four&#10;five&#10;six&#10;seven&#10;eight&#10;nine&#10;ten";
const LONG: &str =
    "A name of many words that goes on and on, far past both of the sides of the shape";

#[test]
fn letters_that_are_cut_off_do_not_count() {
    let shape = [200, 100, 120, 60];
    for style in [
        "",
        "align=left;",
        "align=right;",
        "rotation=90;",
        "rotation=30;",
    ] {
        for side in ["top", "middle", "bottom"] {
            let style = format!("{style}verticalAlign={side};");
            check(&style, &cell(LINES, &style, shape), true);
            let wrapped = format!("{style}whiteSpace=wrap;");
            check(&wrapped, &cell(LONG, &wrapped, shape), true);
            let one = format!("{style}whiteSpace=nowrap;");
            check(&one, &cell(LONG, &one, shape), true);
        }
    }
}

#[test]
fn letters_beside_their_shape_and_on_connectors_count_where_they_are() {
    let white = |place| cell("", "fillColor=#FFFFFF;", place);
    // Turned with its shape: the letters come to the upper right.
    let turned = cell("Turned", "text;rotation=90;", [100, 60, 400, 300]);
    check("turned", &(white([410, 2, 50, 70]) + &turned), true);
    check("turned away", &(white([260, 190, 80, 40]) + &turned), false);
    let upright = cell("Up", "horizontal=0;verticalAlign=top;", [200, 100, 120, 60]);
    check("written upwards", &upright, true);

    for words in ["Below", LINES] {
        let style = "verticalLabelPosition=bottom;verticalAlign=top;";
        let below = cell(words, style, [200, 100, 120, 60]);
        check("below", &below, false);
        check(
            "below, on white",
            &(white([190, 162, 140, 200]) + &below),
            true,
        );
    }

    let line = |value: &str| {
        format!(
            r##"<mxCell id="line" value="{value}" style="html=0;strokeColor=#FFFFFF;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="40" y="240" as="sourcePoint"/><mxPoint x="400" y="240" as="targetPoint"/></mxGeometry></mxCell>"##
        )
    };
    check(
        "connector",
        &(white([170, 220, 100, 40]) + &line("Yes")),
        true,
    );
    check(
        "connector away",
        &(white([170, 270, 100, 40]) + &line("Yes")),
        false,
    );
    // This label begins at the middle of the line, and does not lie on it.
    let label = line("")
        + r#"<mxCell id="label" value="Often" style="edgeLabel;html=0;" vertex="1" connectable="0" parent="line"><mxGeometry relative="1" as="geometry"/></mxCell>"#;
    check("label", &(white([222, 243, 80, 40]) + &label), true);
    check("label away", &(white([120, 200, 99, 80]) + &label), false);
}

/// An Arabic text from right to left. The rows below its box are not drawn, so
/// only what is under the others counts.
#[test]
fn arabic_letters_that_are_cut_off_do_not_count() {
    let rows = "طلب جديد&#10;قيد المراجعة&#10;تمت الموافقة&#10;الدفع&#10;الشحن&#10;التسليم&#10;الإغلاق&#10;الأرشيف&#10;النهاية&#10;ملاحظات";
    // A little larger than the text, so that all of its rows are on white.
    let white = cell("", "fillColor=#FFFFFF;", [190, 90, 140, 80]);
    for side in ["", "align=right;", "align=center;"] {
        let style = format!("text;textDirection=rtl;{side}");
        // The name of the style comes first, as draw.io writes it.
        let text = cell(rows, &style, [200, 100, 120, 60]).replace(
            "html=0;strokeColor=none;text;",
            "text;html=0;strokeColor=none;",
        );
        check(&style, &(white.clone() + &text), true);
        check(&style, &text, false);
        // White below the box is under none of the letters that are seen.
        let below = cell("", "fillColor=#FFFFFF;", [190, 164, 140, 200]);
        check(&style, &(below + &text), false);
    }
}
