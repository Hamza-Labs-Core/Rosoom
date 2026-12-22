// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{Fill, preset};
use std::io::Cursor;
#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    width: u32,
    height: u32,
    premultiplied: Arc<[u8]>,
    encoded: Arc<[u8]>,
}
impl Raster {
    pub(crate) fn size(&self) -> (f32, f32) {
        (self.width as f32, self.height as f32)
    }
    pub(crate) fn memory(&self) -> usize {
        self.encoded.len() + self.premultiplied.len()
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= 2 * 1024 * 1024, "PNG file size limit");
        let mut d = png::Decoder::new_with_limits(
            Cursor::new(bytes),
            png::Limits {
                bytes: 8 * 1024 * 1024,
            },
        );
        d.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = d.read_info()?;
        let info = reader.info();
        let (width, height) = (info.width, info.height);
        ensure!(
            width <= 2048
                && height <= 2048
                && width * height <= 1048576
                && info.animation_control.is_none(),
            "PNG size or animation"
        );
        let n = reader
            .output_buffer_size()
            .filter(|n| *n <= 4194304)
            .ok_or_else(|| anyhow::anyhow!("PNG size"))?;
        let mut buf = vec![0; n];
        let out = reader.next_frame(&mut buf)?;
        ensure!(
            out.width == width && out.height == height && out.bit_depth == png::BitDepth::Eight,
            "PNG frame"
        );
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for pixel in buf[..out.buffer_size()].chunks_exact(out.color_type.samples()) {
            rgba.extend_from_slice(&match *pixel {
                [g] => [g, g, g, 255],
                [g, a] => [g, g, g, a],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a] => [r, g, b, a],
                _ => bail!("PNG channel count"),
            });
        }
        let mut encoded = Vec::new();
        let mut encoder = png::Encoder::new(&mut encoded, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header()?.write_image_data(&rgba)?;
        for p in rgba.as_chunks_mut::<4>().0 {
            let a = u16::from(p[3]);
            for c in &mut p[..3] {
                *c = ((u16::from(*c) * a + 127) / 255) as u8;
            }
        }
        Ok(Self {
            width,
            height,
            premultiplied: rgba.into(),
            encoded: encoded.into(),
        })
    }
    pub fn item(&self, b: Box2) -> Result<Item> {
        let (w, h) = (self.width as f32, self.height as f32);
        let scale = (b.w / w).min(b.h / h);
        let (x, y) = b.center();
        let mut shape = preset(
            "rect",
            Box2::new(x - w * scale / 2., y - h * scale / 2., w * scale, h * scale),
            &[],
        )?
        .remove(0);
        shape.stroke = None;
        shape.fill = Some(Fill::Image {
            width: self.width,
            height: self.height,
            rgba: self.premultiplied.clone(),
            repeat: false,
        });
        Ok(Item::Shape(shape))
    }
    pub(crate) fn data(&self) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(&self.encoded)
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
    assert_eq!(
        &*Raster::decode(&bytes).unwrap().premultiplied,
        &[128, 0, 0, 128]
    );
    assert!(Raster::decode(&bytes[..16]).is_err());
    assert!(Raster::decode(&vec![0; 2097153]).is_err());
}
