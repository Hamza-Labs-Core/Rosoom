// SPDX-License-Identifier: MPL-2.0
//! Letters without a colour in the file, in a PNG of a page that is dark itself.
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{
    Box2,
    edit::DiagramSession,
    picture::{Background, PictureOptions},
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
