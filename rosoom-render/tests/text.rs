// SPDX-License-Identifier: MPL-2.0
#![cfg(feature = "bundled-fonts")]

use rosoom_core::{Box2, INK, Item, TextBox, TextEngine};
use rosoom_render::LocalText;

fn carlito_bytes() -> Vec<u8> {
    nosos_text::Font::resolve("Carlito", false, false)
        .try_face()
        .expect("bundled Carlito")
        .raw_face()
        .data
        .to_vec()
}

#[test]
fn svg_text_uses_only_supplied_font_bytes() {
    use rosoom_core::SvgFonts;

    assert!(SvgFonts::from_bytes([]).is_err());
    assert!(SvgFonts::from_bytes([vec![0; 12]]).is_err());
    let fonts = SvgFonts::from_bytes([carlito_bytes()]).unwrap();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40">
        <text x="5" y="25" font-family="Unavailable">Rosoom</text>
    </svg>"#;
    let doc = fonts.parse(svg).unwrap();
    let page = &doc.pages[0];
    let Item::Svg(tree) = &page.items[0] else {
        panic!("expected SVG")
    };
    assert_eq!(tree.fontdb().len(), 1);
    let pix = rosoom_render::render(page, 120, 40, &LocalText).unwrap();
    assert!(pix.pixels().iter().any(|p| p.red() < 255));
}

#[test]
fn svg_fonts_enforces_cumulative_limits() {
    use rosoom_core::{MAX_SVG_FONT_BYTES, MAX_SVG_FONT_FACES, MAX_SVG_FONT_FILES, SvgFonts};

    let carlito = carlito_bytes();

    // Iterator with lower-bound size_hint 0 verifies the in-loop file limit.
    let mut remaining = MAX_SVG_FONT_FILES + 1;
    let sample = carlito.clone();
    let too_many = std::iter::from_fn(move || {
        remaining = remaining.checked_sub(1)?;
        Some(sample.clone())
    });
    let err = SvgFonts::from_bytes(too_many)
        .err()
        .expect("expected file limit error");
    assert!(
        err.to_string().contains("file limit"),
        "unexpected error: {err}"
    );

    // Cumulative bytes across a valid first file and a second file exceeding total budget.
    let err = SvgFonts::from_bytes([carlito.clone(), vec![0u8; MAX_SVG_FONT_BYTES]])
        .err()
        .expect("expected byte limit error");
    assert!(
        err.to_string().contains("byte limit"),
        "unexpected error: {err}"
    );

    // Cumulative faces across a valid single-face font and a collection declaring MAX_SVG_FONT_FACES.
    let mut ttc = Vec::with_capacity(12 + MAX_SVG_FONT_FACES * 4);
    ttc.extend_from_slice(b"ttcf");
    ttc.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    ttc.extend_from_slice(&(MAX_SVG_FONT_FACES as u32).to_be_bytes());
    ttc.resize(12 + MAX_SVG_FONT_FACES * 4, 0);
    let err = SvgFonts::from_bytes([carlito, ttc])
        .err()
        .expect("expected face limit error");
    assert!(
        err.to_string().contains("face limit"),
        "unexpected error: {err}"
    );
}

#[test]
fn direction_changes_mixed_run_order() {
    let mut t = TextBox {
        bounds: Box2::new(0., 0., 320., 60.),
        text: "Rosoom رسوم 123".into(),
        size: 20.,
        color: INK,
        rtl: Some(true),
        ..Default::default()
    };
    let outlines = |t: &TextBox| {
        let items = LocalText.layout(t).unwrap();
        let Item::Shape(s) = &items[0] else {
            panic!("expected glyph outlines")
        };
        s.path.points().to_vec()
    };
    let rtl = outlines(&t);
    assert!(rtl.len() > 50);
    t.rtl = Some(false);
    assert_ne!(rtl, outlines(&t));
}
#[test]
fn wrapped_arabic() {
    let t = TextBox {
        bounds: Box2::new(0., 0., 80., 180.),
        text: "رسوم ومخططات باللغة العربية".into(),
        size: 18.,
        color: INK,
        rtl: None,
        ..Default::default()
    };
    assert!(LocalText.layout(&t).unwrap().len() > 1);
}
