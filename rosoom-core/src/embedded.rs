// SPDX-License-Identifier: MPL-2.0
//! Offline draw.io pictures. No file, URL or nested image resolver.
use crate::{Box2, Item, SvgTree, TextBox};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Content {
    Svg(SvgTree),
    Raster {
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
        original: Arc<[u8]>,
        mime: &'static str,
        ratio: f32,
    },
    Link(String),
    Unavailable(String),
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    pub content: Content,
    /// Immutable draw.io style including the original URI, even if decoding failed.
    pub style: Arc<str>,
    pub label: bool,
    size: (f32, f32),
    spacing: f32,
    align: (i8, i8),
    pad: f32,
    preserve: bool,
    position: i8,
}
#[derive(Default)]
pub(crate) struct Budget {
    bytes: usize,
    pixels: u64,
    count: usize,
}
pub(crate) fn source(raw: &str) -> Option<(&str, &str)> {
    let s = raw
        .rsplit_once(";image=")
        .map(|(_, v)| v)
        .or_else(|| raw.strip_prefix("image="))?;
    Some(s.split_once(';').unwrap_or((s, "")))
}

const MIB: usize = 1024 * 1024;
const LIMIT: &str = "Image limit exceeded / تجاوزت الصورة الحد المسموح";
const INVALID: &str = "Damaged image / بيانات الصورة تالفة";
const UNSUPPORTED: &str = "Unsupported format / تنسيق غير مدعوم";
const UNSAFE: &str = "SVG refused / تعذّرت قراءة الصورة المتجهة";

fn dimensions(w: u32, h: u32) -> Result<()> {
    ensure!(
        (1..=16384).contains(&w)
            && (1..=16384).contains(&h)
            && u64::from(w) * u64::from(h) <= 16_777_216,
        LIMIT
    );
    Ok(())
}
fn raster(mime: &str, bytes: &[u8]) -> Result<tiny_skia::Pixmap> {
    if mime == "data:image/png" {
        ensure!(
            bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
            INVALID
        );
        dimensions(
            u32::from_be_bytes(bytes[16..20].try_into()?),
            u32::from_be_bytes(bytes[20..24].try_into()?),
        )?;
        return tiny_skia::Pixmap::decode_png(bytes).context(INVALID);
    }
    use zune_jpeg::{
        JpegDecoder,
        zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
    };
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(16384)
        .set_max_height(16384);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder
        .decode_headers()
        .map_err(|_| anyhow::anyhow!(INVALID))?;
    let (w, h) = decoder.dimensions().context(INVALID)?;
    dimensions(w as u32, h as u32)?;
    let rgba = decoder.decode().map_err(|_| anyhow::anyhow!(INVALID))?;
    tiny_skia::Pixmap::from_vec(
        rgba,
        tiny_skia::IntSize::from_wh(w as u32, h as u32).context(INVALID)?,
    )
    .context(INVALID)
}

impl Budget {
    fn decode(&mut self, url: &str, tail: &str) -> Result<Content> {
        if !url.starts_with("data:") {
            ensure!(url.len() <= 4096, LIMIT);
            return Ok(Content::Link(url.into()));
        }
        let (mime, payload) = if let Some(pair) = url.split_once(',') {
            pair
        } else {
            let body = tail.strip_prefix("base64,").context(INVALID)?;
            (url, body.split(';').next().unwrap_or(""))
        };
        ensure!(
            matches!(
                mime,
                "data:image/svg+xml" | "data:image/png" | "data:image/jpeg" | "data:image/jpg"
            ),
            UNSUPPORTED
        );
        let svg = mime == "data:image/svg+xml";
        ensure!(
            payload.len()
                <= if svg {
                    crate::cloud::MAX_ART_BYTES * 3
                } else {
                    16 * MIB
                },
            LIMIT
        );
        ensure!(
            self.bytes + payload.len() <= 64 * MIB && self.count < 1024,
            LIMIT
        );
        self.bytes += payload.len();
        self.count += 1;
        let bytes = if svg && (payload.starts_with('%') || payload.starts_with('<')) {
            percent_encoding::percent_decode_str(payload).collect::<Vec<_>>()
        } else {
            STANDARD.decode(payload).context(INVALID)?
        };
        if svg {
            return Ok(Content::Svg(
                crate::cloud::read_svg(&bytes).context(UNSAFE)?,
            ));
        }
        ensure!(self.pixels < 32 * 1024 * 1024, LIMIT);
        let original = raster(mime, &bytes)?;
        let (w, h) = (original.width(), original.height());
        let scale = (4096. / w.max(h) as f32)
            .min((4194304. / (w * h) as f32).sqrt())
            .min(1.);
        let width = ((w as f32 * scale).floor() as u32).max(1);
        let height = ((h as f32 * scale).floor() as u32).max(1);
        self.pixels += u64::from(width) * u64::from(height);
        ensure!(self.pixels <= 32 * 1024 * 1024, LIMIT);
        let reduced = if scale < 1. {
            let mut out = tiny_skia::Pixmap::new(width, height).context(LIMIT)?;
            let paint = tiny_skia::PixmapPaint {
                quality: tiny_skia::FilterQuality::Bilinear,
                ..Default::default()
            };
            out.draw_pixmap(
                0,
                0,
                original.as_ref(),
                &paint,
                tiny_skia::Transform::from_scale(width as f32 / w as f32, height as f32 / h as f32),
                None,
            );
            out
        } else {
            original
        };
        Ok(Content::Raster {
            width,
            height,
            rgba: reduced.take().into(),
            ratio: w as f32 / h as f32,
            original: bytes.into(),
            mime: if mime == "data:image/png" {
                "image/png"
            } else {
                "image/jpeg"
            },
        })
    }
    pub fn read(&mut self, raw: &str) -> Option<Arc<Picture>> {
        if !raw.contains("image=") {
            return None;
        }
        let (url, tail) = source(raw)?;
        if matches!(url, "" | "none") {
            return None;
        }
        let get = |k: &str| {
            raw.rsplit(';')
                .filter_map(|v| v.split_once('='))
                .find(|(name, _)| *name == k)
                .map(|(_, v)| v)
        };
        let content = self.decode(url, tail).unwrap_or_else(|reason| {
            Content::Unavailable(format!(
                "This picture can't be shown / تعذّر عرض هذه الصورة\n{reason}"
            ))
        });
        let n = |k, default| {
            get(k)
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(default)
                .clamp(0., 8192.)
        };
        Some(Arc::new(Picture {
            style: raw.into(),
            content,
            label: get("shape") == Some("label") || raw.starts_with("label;"),
            size: (n("imageWidth", 24.), n("imageHeight", 24.)),
            spacing: n(
                if get("imageAlign") == Some("right") {
                    "spacingRight"
                } else {
                    "spacingLeft"
                },
                0.,
            ),
            pad: n("spacing", 1.) + 5.,
            preserve: get("imageAspect") != Some("0"),
            align: (
                match get("imageAlign") {
                    Some("right") => 1,
                    Some("center") => 0,
                    _ => -1,
                },
                match get("imageVerticalAlign") {
                    Some("top") => -1,
                    Some("bottom") => 1,
                    _ => 0,
                },
            ),
            position: match get("verticalLabelPosition") {
                Some("top") => -1,
                Some("bottom") => 1,
                _ => 0,
            },
        }))
    }
}
impl Picture {
    pub fn rect(&self, b: Box2) -> Box2 {
        if self.label {
            let w = self.size.0.min(b.w).max(0.01);
            let h = self.size.1.min(b.h).max(0.01);
            let offset = |space: f32, side: i8| match side {
                0 => space / 2.,
                1 => (space - self.pad).max(0.),
                _ => self.pad.min(space.max(0.)),
            };
            return Box2::new(
                b.x + offset(b.w - w, self.align.0),
                b.y + offset(b.h - h, self.align.1),
                w,
                h,
            );
        }
        if !self.preserve {
            return b;
        }
        let ratio = match &self.content {
            Content::Raster { ratio, .. } => *ratio,
            Content::Svg(tree) => tree.size().width() / tree.size().height(),
            _ => return b,
        };
        let w = b.w.min(b.h * ratio);
        let h = b.h.min(b.w / ratio);
        Box2::new(b.x + (b.w - w) / 2., b.y + (b.h - h) / 2., w, h)
    }
    pub fn caption(&self, mut b: Box2) -> Box2 {
        if self.label && self.align.0 != 0 {
            let inset = self.spacing.max(self.size.0 + 8.).min(b.w);
            if self.align.0 < 0 {
                b.x += inset;
            }
            b.w = (b.w - inset).max(1.);
        }
        if self.position != 0 {
            b.y += if self.position < 0 { -26. } else { b.h };
            b.h = 26.;
        } else if matches!(self.content, Content::Link(_) | Content::Unavailable(_)) {
            b.y += b.h / 2.;
            b.h /= 2.;
        }
        b
    }
    pub fn message_bounds(&self, b: Box2) -> Box2 {
        let area = if self.position == 0 { b.h / 2. } else { b.h };
        let height = area.min(if matches!(self.content, Content::Link(_)) {
            32.
        } else {
            52.
        });
        Box2::new(b.x, b.y + (area - height) / 2., b.w, height)
    }
    pub fn place(&self, items: &mut Vec<Item>, bounds: Box2) {
        let b = self.rect(bounds);
        match &self.content {
            Content::Svg(tree) => items.push(Item::Group {
                opacity: 1.,
                clip: None,
                transform: crate::Transform::from_row(
                    b.w / tree.size().width(),
                    0.,
                    0.,
                    b.h / tree.size().height(),
                    b.x,
                    b.y,
                ),
                items: vec![Item::Svg(tree.clone())],
            }),
            Content::Raster {
                width,
                height,
                rgba,
                ..
            } => {
                if let Some(rect) = tiny_skia::Rect::from_xywh(b.x, b.y, b.w, b.h) {
                    items.push(Item::Shape(crate::Shape {
                        role: crate::PresetPathFill::Normal,
                        rule: crate::FillRule::Winding,
                        path: tiny_skia::PathBuilder::from_rect(rect),
                        stroke: None,
                        fill: Some(crate::Fill::Image {
                            width: *width,
                            height: *height,
                            rgba: rgba.clone(),
                            repeat: false,
                        }),
                    }));
                }
            }
            Content::Link(url) | Content::Unavailable(url) => {
                items.push(Item::Placeholder {
                    bounds: b,
                    reference: url.clone(),
                });
                let bounds = self.message_bounds(b);
                if let Some(rect) =
                    tiny_skia::Rect::from_xywh(bounds.x + 1., bounds.y, bounds.w - 2., bounds.h)
                {
                    items.push(Item::Shape(crate::Shape {
                        role: crate::PresetPathFill::Normal,
                        rule: crate::FillRule::Winding,
                        path: tiny_skia::PathBuilder::from_rect(rect),
                        stroke: None,
                        fill: Some(crate::Fill::Solid([247, 249, 251, 255])),
                    }));
                }
                items.push(Item::Text(TextBox {
                    bounds,
                    text: url.chars().take(96).collect(),
                    size: if b.w >= 260. { 13. } else { 11. },
                    ..Default::default()
                }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cumulative_payload_limit_is_local() {
        let mut budget = Budget {
            bytes: 64 * MIB - 1,
            ..Default::default()
        };
        let picture = budget
            .read("shape=image;image=data:image/png,AAAA;")
            .unwrap();
        assert!(
            matches!(&picture.content,Content::Unavailable(message) if message.contains(LIMIT))
        );
    }
    #[test]
    fn large_picture_has_smaller_display_pixels_and_keeps_original_bytes() {
        let png = tiny_skia::Pixmap::new(4097, 16)
            .unwrap()
            .encode_png()
            .unwrap();
        let raw = format!(
            "shape=image;image=data:image/png,{};",
            STANDARD.encode(&png)
        );
        let picture = Budget::default().read(&raw).unwrap();
        let Content::Raster {
            width, original, ..
        } = &picture.content
        else {
            panic!()
        };
        assert_eq!(*width, 4096);
        assert_eq!(original.as_ref(), png);
    }
}
