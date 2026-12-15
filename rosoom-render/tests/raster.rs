use rosoom_core::*;
use rosoom_render::*;
#[test]
fn svg_matches_resvg() {
    let s = r##"<svg xmlns="http://www.w3.org/2000/svg" width="180" height="120"><defs><linearGradient id="sky"><stop stop-color="#056093"/><stop offset="1" stop-color="#69cdbe"/></linearGradient></defs><path fill="url(#sky)" d="M8 98 Q38 -40 90 60 T172 20 L172 108 H8Z"/></svg>"##;
    let p = &parse(s.as_bytes()).unwrap().pages[0];
    let actual = render(p, 180, 120, &LocalText).unwrap();
    let mut expected = sk::Pixmap::new(180, 120).unwrap();
    expected.fill(sk::Color::WHITE);
    let tree = usvg::Tree::from_str(s, &Default::default()).unwrap();
    resvg::render(&tree, Transform::identity(), &mut expected.as_mut());
    assert_eq!(actual.data(), expected.data());
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/curve.png");
    if std::env::var_os("ROSOOM_BLESS").is_some() {
        actual.save_png(file).unwrap();
    }
    let golden = sk::Pixmap::load_png(file).unwrap();
    assert!(
        golden
            .data()
            .iter()
            .zip(actual.data())
            .all(|(a, b)| a.abs_diff(*b) <= 1)
    );
}
#[test]
fn image_pattern_clip_and_translation() {
    let b = Box2::new(0., 0., 20., 20.);
    let mut s = preset("rect", b, &[]).unwrap().remove(0);
    s.fill = Some(Fill::Image {
        width: 1,
        height: 1,
        rgba: vec![235, 12, 20, 255].into(),
        repeat: true,
    });
    let clip = preset("rect", Box2::new(0., 0., 10., 20.), &[])
        .unwrap()
        .remove(0)
        .path;
    let mut p = Page::new("clip", 40., 40.);
    p.items.push(Item::Group {
        items: vec![Item::Shape(s)],
        clip: Some(clip),
        transform: Transform::from_translate(10., 10.),
    });
    let pix = render(&p, 40, 40, &LocalText).unwrap();
    assert_eq!(pix.pixel(15, 15).unwrap().green(), 12);
    for x in [5, 25] {
        assert_eq!(pix.pixel(x, 15).unwrap().green(), 255)
    }
}
#[test]
fn invalid_dash_and_transform() {
    let mut p = Page::new("bad", 100., 100.);
    p.items.push(Item::Connector {
        points: vec![(0., 0.), (100., 100.)],
        stroke: Stroke {
            dash: vec![0.00001, 0.00001],
            ..Default::default()
        },
    });
    assert!(render(&p, 100, 100, &LocalText).is_err());
    assert!(viewport(&p, 30, 30, Transform::from_scale(f32::NAN, 1.), &LocalText).is_err());
}
