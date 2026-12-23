// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{Item, Page, Stroke, Transform, parse};
use rosoom_render::{LocalText, ink_bounds, viewport};

#[test]
fn background_paints_but_never_expands_a_crop() -> anyhow::Result<()> {
    let xml = br##"<mxGraphModel pageWidth="800" pageHeight="460" background="#345678">
        <root><mxCell vertex="1" style="fillColor=none;strokeColor=none;" value="  ">
        <mxGeometry x="0" y="0" width="2000" height="2000"/></mxCell></root></mxGraphModel>"##;
    let page = &parse(xml)?.pages[0];
    assert!(ink_bounds(page, &LocalText).is_none());
    let pix = viewport(page, 16, 16, Transform::identity(), &LocalText)?;
    assert_eq!(&pix.data()[0..4], &[0x34, 0x56, 0x78, 255]);
    Ok(())
}

#[test]
fn a_thin_border_falls_on_whole_pixels() {
    let xml = br##"<mxGraphModel><root><mxCell vertex="1" style="strokeWidth=1;">
        <mxGeometry x="30" y="40" width="100" height="50"/></mxCell></root></mxGraphModel>"##;
    let p = parse(xml).unwrap().pages.remove(0);
    let frame = rosoom_render::drawio_bounds(&p, &LocalText).unwrap();
    // The centre of the border is half a pixel from the picture's grid.
    assert_eq!((frame.left(), frame.top()), (28.5, 38.5));
    assert_eq!((frame.width(), frame.height()), (103.5, 53.5));
}

#[test]
fn arrow_extends_across_its_shaft() {
    let mut p = Page::new("", 500., 500.);
    p.items.push(Item::Connector {
        points: vec![(30., 50.), (130., 50.)],
        stroke: Stroke {
            end_arrow: true,
            width: 2.,
            arrow_size: 10.,
            ..Default::default()
        },
    });
    let b = ink_bounds(&p, &LocalText).unwrap();
    assert_eq!((b.left(), b.right()), (28., 132.));
    let frame = rosoom_render::drawio_bounds(&p, &LocalText).unwrap();
    assert_eq!((frame.left(), frame.right()), (9., 151.));
    let Item::Connector { points, stroke } = &p.items[0] else {
        unreachable!()
    };
    let painted = rosoom_core::arrow::build_connector(points, stroke).unwrap();
    let head = painted.head_fills.first().unwrap().bounds();
    assert!(b.height() > 4.);
    assert!(b.top() <= head.top() && b.bottom() >= head.bottom());
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn wrap_width_is_not_visible_ink() {
    use rosoom_core::{Box2, TextBox};
    let mut page = Page::new("", 180., 60.);
    page.items.push(Item::Text(TextBox {
        bounds: Box2::new(0., 0., 180., 60.),
        text: "Customers".into(),
        ..Default::default()
    }));
    let b = ink_bounds(&page, &LocalText).unwrap();
    assert!(b.width() < 100. && b.height() < 40.);
    assert!(b.left() > 35. && b.top() > 10.);
}
