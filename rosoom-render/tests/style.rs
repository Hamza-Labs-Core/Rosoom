// SPDX-License-Identifier: MPL-2.0
use rosoom_core::*;
use rosoom_render::*;
#[test]
fn metadata_and_styles() {
    let mut p = parse(b"<sp><prstGeom prst='cube'/></sp>")
        .unwrap()
        .pages
        .remove(0);
    assert_eq!(p, p.clone());
    let details = preset_geometry("rect", Box2::new(10., 20., 100., 50.), &[]).unwrap();
    assert_eq!(details.text_rect, Box2::new(10., 20., 100., 50.));
    assert_eq!(details.sites.len(), 4);
    let mut shaded = false;
    for item in &mut p.items {
        if let Item::Shape(s) = item {
            shaded |= matches!(s.role, PresetPathFill::Darken | PresetPathFill::DarkenLess);
            s.rule = FillRule::EvenOdd;
            if let Some(st) = &mut s.stroke {
                st.cap = LineCap::Round;
                st.join = LineJoin::Bevel;
                st.miter = 4.;
                st.dash_offset = 1.;
                st.end_kind = Arrow::Diamond;
                st.arrow_size = 5.;
            }
        }
    }
    assert!(shaded);
    let mut s = details.layers[0].clone();
    s.fill = Some(Fill::Radial {
        center: (60., 45.),
        radius: 50.,
        stops: vec![(0., [0, 0, 0, 255]), (1., [255; 4])],
    });
    p.items = vec![Item::Group {
        clip: None,
        transform: Transform::identity(),
        items: vec![Item::Shape(s)],
        opacity: 0.5,
    }];
    let pix = render(&p, 320, 180, &LocalText).unwrap();
    assert!((120..140).contains(&pix.pixel(60, 45).unwrap().red()));
}
#[test]
fn text_styles() {
    let p=parse("<sp><spPr><prstGeom prst='rect'/></spPr><txBody><bodyPr anchor='t' lIns='95250'/><p><pPr rtl='1' algn='r'/><r><rPr b='1' i='1'><latin typeface='Arial'/></rPr><t>مرحبا</t></r></p></txBody></sp>".as_bytes()).unwrap().pages.remove(0);
    render(&p, 320, 180, &LocalText).unwrap();
    let Item::Text(t) = &p.items[1] else { panic!() };
    assert_eq!(t.rtl, Some(true));
    assert_eq!(t.align, Align::Right);
    assert_eq!(t.anchor, Anchor::Top);
    assert_eq!(t.insets[0], 10.);
    assert!(t.bold && t.italic);
    assert_eq!(t.font, "Arial");
}
