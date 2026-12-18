// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{Box2, INK, Item, TextBox, TextEngine};
use rosoom_render::LocalText;

#[test]
fn svg_text_uses_only_supplied_font_bytes() {
    use rosoom_core::SvgFonts;

    assert!(SvgFonts::from_bytes([]).is_err());
    assert!(SvgFonts::from_bytes([vec![0; 12]]).is_err());
    let carlito = nosos_text::Font::resolve("Carlito", false, false);
    let fonts = SvgFonts::from_bytes([carlito.face().raw_face().data.to_vec()]).unwrap();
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
