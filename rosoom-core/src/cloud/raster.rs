// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::embedded::{Budget, Content, Picture};
use anyhow::Context;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::io::Cursor;
#[derive(Clone, Debug, PartialEq)]
pub struct Raster(pub(crate) Arc<Picture>);
impl Raster {
    pub(crate) fn memory(&self) -> usize {
        let Content::Raster { rgba, original, .. } = &self.0.content else {
            unreachable!()
        };
        self.0.style.len() + original.len() + rgba.len()
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= 2 * 1024 * 1024, "PNG file size limit");
        let d = png::Decoder::new_with_limits(
            Cursor::new(bytes),
            png::Limits {
                bytes: 8 * 1024 * 1024,
            },
        );
        let reader = d.read_info()?;
        let info = reader.info();
        let (width, height) = (info.width, info.height);
        ensure!(
            width <= 2048
                && height <= 2048
                && width * height <= 1048576
                && info.animation_control.is_none(),
            "PNG size or animation"
        );
        let style = format!(
            "shape=image;imageAspect=1;image=data:image/png,{};",
            STANDARD.encode(bytes)
        );
        let mut budget = Budget::for_logo();
        let picture = budget.read(&style).context("PNG style")?;
        ensure!(
            matches!(picture.content, Content::Raster { .. }),
            "Invalid PNG"
        );
        Ok(Self(picture))
    }
    /// Premultiplied pixels for offline library previews.
    pub fn pixels(&self) -> (&[u8], u32, u32) {
        let Content::Raster {
            rgba,
            width,
            height,
            ..
        } = &self.0.content
        else {
            unreachable!()
        };
        (rgba, *width, *height)
    }
    pub fn item(&self, bounds: crate::Box2) -> Result<Item> {
        let mut items = Vec::new();
        self.0.place(&mut items, bounds);
        items.pop().context("PNG placement")
    }
    pub(crate) fn data(&self) -> &str {
        self.0
            .style
            .split_once("image/png,")
            .unwrap()
            .1
            .trim_end_matches(';')
    }
}
#[test]
fn png_limits() {
    let mut bytes = Vec::new();
    let mut e = png::Encoder::new(&mut bytes, 1, 1);
    e.set_color(png::ColorType::Rgba);
    e.write_header()
        .unwrap()
        .write_image_data(&[255, 0, 0, 128])
        .unwrap();
    let png = Raster::decode(&bytes).unwrap();
    let Content::Raster { rgba, .. } = &png.0.content else {
        panic!()
    };
    assert_eq!(rgba.as_ref(), &[128, 0, 0, 128]);
    assert!(Raster::decode(&bytes[..16]).is_err());
    assert!(Raster::decode(&vec![0; 2097153]).is_err());
}
