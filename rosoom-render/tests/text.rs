// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{Box2, INK, Item, TextBox, TextEngine};
use rosoom_render::LocalText;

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
