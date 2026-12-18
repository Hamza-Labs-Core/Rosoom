// SPDX-License-Identifier: MPL-2.0
#![cfg(not(feature = "bundled-fonts"))]

use rosoom_core::{Box2, Item, Page, TextBox, TextEngine};
use rosoom_render::{FontRegistry, LocalText, render};

// Registration is process-wide. Keep both states in this isolated test binary.
#[test]
fn layout_and_render_after_registration() -> anyhow::Result<()> {
    let label = TextBox {
        bounds: Box2::new(0., 0., 64., 40.),
        text: "I".into(),
        size: 24.,
        ..Default::default()
    };
    let err = LocalText.layout(&label).unwrap_err();
    assert_eq!(err.downcast_ref(), Some(&nosos_text::Error::Font));

    // Synthetic TrueType fixture with a single rectangular glyph for U+0049.
    let bytes = std::fs::read("tests/fixtures/test-ink.ttf")?;
    FontRegistry::default().register("Carlito", 400, false, &bytes, 0)?;
    assert!(matches!(
        LocalText.layout(&label)?.as_slice(),
        [Item::Shape(_)]
    ));

    let mut page = Page::new("label", 64., 40.);
    page.items.push(Item::Text(label));
    let pixmap = render(&page, 64, 40, &LocalText)?;
    assert!(pixmap.pixels().iter().any(|pixel| pixel.red() < 255));
    Ok(())
}
