// SPDX-License-Identifier: MPL-2.0
//! The Visio drawings that the tests of the reader write.
#![allow(dead_code)]
#[path = "../../../rosoom-core/tests/support/vsdx.rs"]
mod written;
pub use written::*;

/// A small picture of hills, made here.
pub fn photo() -> Vec<u8> {
    let (width, height) = (360, 240);
    let mut picture = rosoom_render::sk::Pixmap::new(width, height).unwrap();
    let pixels = picture.data_mut().as_chunks_mut::<4>().0;
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let (x, y) = (i as f32 % width as f32, (i / width as usize) as f32);
        let hill = |high: f32, long: f32, start: f32| y > high + 26. * (x / long + start).sin();
        *pixel = if hill(180., 48., 0.) {
            [15, 118, 110, 255]
        } else if hill(130., 62., 2.) {
            [94, 178, 172, 255]
        } else {
            [207, 240, 250, 255]
        };
    }
    picture.encode_png().unwrap()
}
