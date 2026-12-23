// SPDX-License-Identifier: MPL-2.0
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{
    Box2,
    cloud::RESOURCES,
    edit::DiagramSession,
    picture::{Background, PictureOptions},
    write::write_drawio,
};
use rosoom_render::{LocalText, picture};

#[test]
fn passing_png_logo_integrity_and_transparency() {
    let mut s = DiagramSession::new_blank(400., 300.).unwrap();
    let pod = RESOURCES
        .iter()
        .find(|i| &*i.id == "kubernetes.pod")
        .unwrap();
    let id = s.drop_icon(0, 0, pod, 40., 40., true).unwrap();
    s.resize_node(0, id, Box2::new(40., 40., 160., 64.))
        .unwrap();
    let before = write_drawio(&s).unwrap();

    for target in [
        Background::Any,
        Background::Light,
        Background::Dark,
        Background::White,
    ] {
        let pix = picture(
            &s.pages()[0],
            PictureOptions { target },
            400,
            300,
            &LocalText,
        )
        .unwrap();
        let corner_alpha = pix.pixel(0, 0).unwrap().alpha();
        assert_eq!(
            corner_alpha,
            if target == Background::White { 255 } else { 0 }
        );

        let mut blue_xs = Vec::new();
        let mut blue_ys = Vec::new();
        for y in 0..pix.height() {
            for x in 0..pix.width() {
                let p = pix.pixel(x, y).unwrap();
                if p.alpha() > 200
                    && p.red().abs_diff(50) <= 6
                    && p.green().abs_diff(108) <= 6
                    && p.blue().abs_diff(229) <= 6
                {
                    blue_xs.push(x);
                    blue_ys.push(y);
                }
            }
        }
        assert!(blue_xs.len() > 200, "Kubernetes blue missing on {target:?}");
        let bw = (*blue_xs.iter().max().unwrap() - *blue_xs.iter().min().unwrap()) as f32;
        let bh = (*blue_ys.iter().max().unwrap() - *blue_ys.iter().min().unwrap()) as f32;
        let ratio = bw / bh.max(1.0);
        assert!(
            ratio > 0.85 && ratio < 1.25,
            "Kubernetes logo stretched on {target:?}: ratio={ratio}"
        );
    }
    assert_eq!(write_drawio(&s).unwrap(), before);
}

#[test]
fn dark_dropped_sign_must_not_render_cyan_on_white_png() {
    let mut s = DiagramSession::new_blank(240., 240.).unwrap();
    s.drop_symbol(0, "Database", 60., 60., true).unwrap();

    let pix = picture(
        &s.pages()[0],
        PictureOptions {
            target: Background::White,
        },
        240,
        240,
        &LocalText,
    )
    .unwrap();

    let mut dark_cyan_pixels = 0usize;
    let mut sign_ink_pixels = 0usize;
    for y in 0..pix.height() {
        for x in 0..pix.width() {
            let p = pix.pixel(x, y).unwrap();
            if p.red() < 60 && p.green() > 190 && p.blue() > 205 {
                dark_cyan_pixels += 1;
            }
            if p.red().abs_diff(70) <= 15
                && p.green().abs_diff(142) <= 15
                && p.blue().abs_diff(173) <= 15
            {
                sign_ink_pixels += 1;
            }
        }
    }
    assert!(
        dark_cyan_pixels == 0 && sign_ink_pixels > 20,
        "White PNG export rendered DARK_SIGN_INK (#28cfde, {dark_cyan_pixels} px) instead of SIGN_INK (#468ead, {sign_ink_pixels} px)!"
    );
}
