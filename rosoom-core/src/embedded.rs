// SPDX-License-Identifier: MPL-2.0
//! Offline draw.io pictures. No file, URL or nested image resolver.
use crate::{Box2, Item, SvgTree, TextBox};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Content {
    Svg(SvgTree),
    Png {
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
    },
    Link(String),
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    pub content: Content,
    pub label: bool,
    pub raw: Arc<str>,
    size: (f32, f32),
    spacing: f32,
    position: i8,
}
#[derive(Default)]
pub(crate) struct Budget {
    bytes: usize,
    pixels: u64,
    count: usize,
}
impl Budget {
    pub fn read(&mut self, raw: &str) -> Result<Option<Arc<Picture>>> {
        if !raw.contains("image=") {
            return Ok(None);
        }
        let get = |k: &str| {
            raw.rsplit(';')
                .filter_map(|v| v.split_once('='))
                .find(|(name, _)| *name == k)
                .map(|(_, v)| v)
        };
        let Some(source) = raw
            .rsplit_once(";image=")
            .map(|(_, tail)| tail)
            .or_else(|| raw.strip_prefix("image="))
        else {
            return Ok(None);
        };
        let (url, tail) = source.split_once(';').unwrap_or((source, ""));
        if matches!(url, "" | "none") {
            return Ok(None);
        }
        self.count += 1;
        self.bytes += raw.len();
        ensure!(
            self.count <= 1024 && self.bytes <= 2 * 1024 * 1024,
            "image budget"
        );
        let content = if url.starts_with("data:") {
            // draw.io omits the optional ;base64 token on native data URIs.
            let (mime, payload) = if let Some(pair) = url.split_once(',') {
                pair
            } else {
                let body = tail.strip_prefix("base64,").context("invalid image data")?;
                (url, body.split(';').next().unwrap_or(""))
            };
            ensure!(
                payload.len() <= crate::cloud::MAX_ART_BYTES * 4,
                "encoded image limit"
            );
            let bytes = if mime == "data:image/svg+xml"
                && (payload.starts_with('%') || payload.starts_with('<'))
            {
                percent_encoding::percent_decode_str(payload).collect::<Vec<_>>()
            } else {
                STANDARD.decode(payload)?
            };
            ensure!(
                bytes.len() <= crate::cloud::MAX_ART_BYTES,
                "image size limit"
            );
            match mime {
                "data:image/svg+xml" => Content::Svg(crate::cloud::read_svg(&bytes)?),
                "data:image/png" => {
                    ensure!(
                        bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") && bytes.len() >= 24,
                        "invalid PNG header"
                    );
                    let dim = |i: usize| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap());
                    let (w, h) = (dim(16), dim(20));
                    ensure!(
                        (1..=4096).contains(&w) && (1..=4096).contains(&h),
                        "PNG dimensions"
                    );
                    let count = u64::from(w) * u64::from(h);
                    ensure!(count <= 4_194_304, "PNG image limit");
                    self.pixels += count;
                    ensure!(self.pixels <= 8_388_608, "PNG pixel budget");
                    Content::Png {
                        width: w,
                        height: h,
                        rgba: tiny_skia::Pixmap::decode_png(&bytes)?.take().into(),
                    }
                }
                _ => anyhow::bail!("unsupported embedded image"),
            }
        } else {
            ensure!(url.len() <= 4096, "reference limit");
            Content::Link(url.into())
        };
        let n = |k, default| {
            get(k)
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(default)
                .clamp(0., 8192.)
        };
        Ok(Some(Arc::new(Picture {
            content,
            raw: raw.into(),
            label: get("shape") == Some("label") || raw.starts_with("label;"),
            size: (n("imageWidth", 24.), n("imageHeight", 24.)),
            spacing: n("spacingLeft", 0.),
            position: match get("verticalLabelPosition") {
                Some("top") => -1,
                Some("bottom") => 1,
                _ => 0,
            },
        })))
    }
}
impl Picture {
    pub fn rect(&self, b: Box2) -> Box2 {
        if !self.label {
            return b;
        }
        let w = self.size.0.min(b.w).max(0.01);
        let h = self.size.1.min(b.h).max(0.01);
        Box2::new(
            b.x + 6f32.min((b.w - w).max(0.)),
            b.center().1 - h / 2.,
            w,
            h,
        )
    }
    pub fn caption(&self, mut b: Box2) -> Box2 {
        if self.label {
            let inset = self.spacing.max(self.size.0 + 8.).min(b.w);
            b.x += inset;
            b.w = (b.w - inset).max(1.);
        }
        if self.position != 0 {
            b.y += if self.position < 0 { -26. } else { b.h };
            b.h = 26.;
        } else if matches!(self.content, Content::Link(_)) {
            b.y += b.h / 2.;
            b.h /= 2.;
        }
        b
    }
    pub fn place(&self, items: &mut Vec<Item>, bounds: Box2) {
        let b = self.rect(bounds);
        match &self.content {
            Content::Svg(tree) => items.push(crate::cloud::place(tree.clone(), b)),
            Content::Png {
                width,
                height,
                rgba,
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
            Content::Link(url) => {
                items.push(Item::Placeholder {
                    bounds: b,
                    reference: url.clone(),
                });
                items.push(Item::Text(TextBox {
                    bounds: Box2::new(b.x, b.y, b.w, b.h / 2.),
                    text: url.chars().take(96).collect(),
                    size: 11.,
                    ..Default::default()
                }));
            }
        }
    }
}
