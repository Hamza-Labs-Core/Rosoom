// SPDX-License-Identifier: MPL-2.0
//! Animated GIF export for moving-dash connectors (`flowAnimation=1`) (#117).
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Port},
    picture::{PictureOptions, decode_gif_frames},
};
use rosoom_render::{LocalText, picture_gif};

#[test]
fn animated_gif_exports_multiple_looping_frames_with_moving_dashes() {
    let mut s = DiagramSession::new_blank(360., 140.).unwrap();
    let a = s
        .add_node(0, NodeKind::Rectangle, Box2::new(20., 40., 80., 50.), "A")
        .unwrap();
    let b = s
        .add_node(0, NodeKind::Rectangle, Box2::new(240., 40., 80., 50.), "B")
        .unwrap();
    let edge = s
        .add_edge(0, (a, Port::East), (b, Port::West), false, "")
        .unwrap();
    s.set_flow_animation(0, &[edge], true).unwrap();

    let page = s.shown_page(0);
    let view = page.picture_bounds();
    let gif_bytes = picture_gif(
        &page,
        PictureOptions::default(),
        view,
        (320, 120),
        &LocalText,
    )
    .unwrap();
    assert!(gif_bytes.starts_with(b"GIF89a"));

    let frames = decode_gif_frames(&gif_bytes).unwrap();
    assert!(
        frames.len() >= 8,
        "expected multi-frame GIF, got {}",
        frames.len()
    );
    assert_eq!((frames[0].0, frames[0].1), (320, 120));

    // Verify that the connector's dashes genuinely move between frames!
    let first_raw = &frames[0].2;
    let mid_raw = &frames[frames.len() / 3].2;
    assert_ne!(
        first_raw, mid_raw,
        "animated GIF frames must advance connector dash positions"
    );
}
