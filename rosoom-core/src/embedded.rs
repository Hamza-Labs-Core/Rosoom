// SPDX-License-Identifier: MPL-2.0
//! Offline draw.io pictures. No file, URL or nested image resolver.
use crate::{Box2, Item, SvgTree, TextBox, crop::Crop};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageDecoder, metadata::Orientation};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Content {
    Svg(SvgTree),
    Raster {
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
        screen: Arc<ScreenPhoto>,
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
    /// draw.io's `clipPath`, as it is written.
    pub clip: Option<Arc<str>>,
    pub crop: Option<Crop>,
    /// Its proportions stay when it is resized.
    pub fixed: bool,
    pub pose: crate::edit::Pose,
    /// The border that its connectors meet.
    pub border: crate::edit::Border,
    /// The parts of the style that say where in [`Self::caption`] the label is.
    pub words: Arc<str>,
}
/// What a style says about where a label is, besides on which side.
const WORDS: [&str; 11] = [
    "align",
    "verticalAlign",
    "spacing",
    "spacingTop",
    "spacingBottom",
    "spacingLeft",
    "spacingRight",
    "whiteSpace",
    "overflow",
    "horizontal",
    "textRotation",
];
pub(crate) struct Budget {
    /// The most bytes of all pictures together.
    most: usize,
    bytes: usize,
    /// Pixels kept for the screen, and those that were read for them.
    pixels: u64,
    decoded: u64,
    count: usize,
    logo: bool,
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
/// All pictures of a file together, for the screen: 128 MB.
const SHOWN_PIXELS: u64 = 32 * 1024 * 1024;
/// Every picture gets this much, however many there are before it.
const LEAST_PIXELS: u64 = 64 * 64;
/// A small file can hold huge empty pictures, which take long to read.
const READ_PIXELS: u64 = 256 * 1024 * 1024;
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
    if !matches!(mime, "data:image/jpeg" | "data:image/jpg") {
        return other(mime, bytes);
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
    // Phones write a photo as the sensor saw it, and say how to turn it.
    let turn = decoder
        .exif()
        .and_then(|exif| Orientation::from_exif_chunk(exif))
        .unwrap_or(Orientation::NoTransforms);
    pixmap(
        image::RgbaImage::from_raw(w as u32, h as u32, rgba).context(INVALID)?,
        turn,
    )
}

/// The first picture of a GIF, a WebP or a BMP file.
fn other(mime: &str, bytes: &[u8]) -> Result<tiny_skia::Pixmap> {
    let format = match mime {
        "data:image/gif" => image::ImageFormat::Gif,
        "data:image/webp" => image::ImageFormat::WebP,
        _ => image::ImageFormat::Bmp,
    };
    let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut decoder = reader.into_decoder().context(INVALID)?;
    let (w, h) = decoder.dimensions();
    dimensions(w, h)?;
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let picture = image::DynamicImage::from_decoder(decoder).context(INVALID)?;
    pixmap(picture.into_rgba8(), turn)
}

fn pixmap(picture: image::RgbaImage, turn: Orientation) -> Result<tiny_skia::Pixmap> {
    let mut picture = image::DynamicImage::from(picture);
    picture.apply_orientation(turn);
    let (w, h) = (picture.width(), picture.height());
    let mut rgba = picture.into_rgba8().into_raw();
    for p in rgba.as_chunks_mut::<4>().0 {
        if p[3] < 255 {
            let c = tiny_skia::ColorU8::from_rgba(p[0], p[1], p[2], p[3]).premultiply();
            *p = [c.red(), c.green(), c.blue(), c.alpha()];
        }
    }
    tiny_skia::Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(w, h).context(INVALID)?)
        .context(INVALID)
}

impl Default for Budget {
    fn default() -> Self {
        Self::of(crate::MAX_DOCUMENT_BYTES)
    }
}
impl Budget {
    pub(crate) fn for_logo() -> Self {
        Self {
            logo: true,
            ..Self::default()
        }
    }
    pub fn of(most: usize) -> Self {
        Self {
            most,
            bytes: 0,
            pixels: 0,
            decoded: 0,
            count: 0,
            logo: false,
        }
    }
    /// The file is a recovery copy. It has the pictures that the window had,
    /// however many those became.
    fn wide(&self) -> bool {
        self.most > crate::MAX_DOCUMENT_BYTES
    }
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
                "data:image/svg+xml"
                    | "data:image/png"
                    | "data:image/jpeg"
                    | "data:image/jpg"
                    | "data:image/gif"
                    | "data:image/webp"
                    | "data:image/bmp"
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
            self.bytes + payload.len() <= self.most && (self.count < 1024 || self.wide()),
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
        self.raster(mime, bytes)
    }
    /// A picture made of pixels, with as many of them as there is room for.
    pub fn raster(&mut self, mime: &str, bytes: Vec<u8>) -> Result<Content> {
        ensure!(self.decoded < READ_PIXELS || self.wide(), LIMIT);
        let original = raster(mime, &bytes)?;
        let (w, h) = (original.width(), original.height());
        self.decoded += u64::from(w) * u64::from(h);
        // With many pictures, the later ones are shown with fewer pixels.
        let most = if self.pixels < SHOWN_PIXELS / 2 {
            4_194_304
        } else {
            (SHOWN_PIXELS.saturating_sub(self.pixels) / 16).max(LEAST_PIXELS)
        } as f32;
        let scale = (4096. / w.max(h) as f32)
            .min((most / (w * h) as f32).sqrt())
            .min(1.);
        let width = ((w as f32 * scale).floor() as u32).max(1);
        let height = ((h as f32 * scale).floor() as u32).max(1);
        self.pixels += u64::from(width) * u64::from(height);
        // Retain the colour for dark mode without decoding on the UI thread.
        let mut sum = [0u64; 4];
        let mut count = 0;
        for pixel in original
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .step_by(((w * h) as usize / 1024).max(1))
        {
            for (total, component) in sum.iter_mut().zip(pixel) {
                *total += u64::from(*component);
            }
            count += 1;
        }
        let [r, g, b, a] = sum;
        let channel = |v: u64| ((v * 255 + a / 2) / a) as u8;
        let average = (a > 0).then(|| {
            [
                channel(r),
                channel(g),
                channel(b),
                ((a + count / 2) / count) as u8,
            ]
        });
        let rgba: Arc<[u8]> = if self.logo {
            shrink(original, width, height)?
        } else {
            Arc::from([])
        };
        let bytes: Arc<[u8]> = bytes.into();
        let screen = ScreenPhoto {
            identity: Arc::new(()),
            source_pixels: (w * h) as usize,
            average,
            bytes: bytes.clone(),
            width,
            height,
            mime: match mime {
                "data:image/png" => "data:image/png",
                "data:image/gif" => "data:image/gif",
                "data:image/webp" => "data:image/webp",
                "data:image/bmp" => "data:image/bmp",
                _ => "data:image/jpeg",
            },
        };
        Ok(Content::Raster {
            width,
            height,
            rgba,
            screen: Arc::new(screen),
            ratio: w as f32 / h as f32,
            original: bytes,
            mime: match mime {
                "data:image/png" => "image/png",
                "data:image/gif" => "image/gif",
                "data:image/webp" => "image/webp",
                "data:image/bmp" => "image/bmp",
                _ => "image/jpeg",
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
        // The picture itself can be long, and says nothing about these.
        let mut brief = String::new();
        for part in raw.split(';') {
            if !part.starts_with("image=") && !part.starts_with("base64,") {
                brief.push_str(part);
                brief.push(';');
            }
        }
        let get = |k: &str| crate::formats::drawio::said(&brief, k);
        let label = match get("shape") {
            Some(shape) => shape == "label",
            None => brief.split(';').any(|v| matches!(v, "label" | "icon")),
        };
        // `caption` leaves the room at the side of the picture already.
        let beside = match get("imageAlign") {
            _ if !label => "",
            Some("center") => "",
            Some("right") => "spacingRight",
            _ => "spacingLeft",
        };
        let words: String = WORDS
            .iter()
            .filter(|k| **k != beside)
            .filter_map(|k| Some(format!("{k}={};", get(k)?)))
            .collect();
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
            label,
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
            clip: get("clipPath").map(Into::into),
            crop: get("clipPath").and_then(Crop::read),
            fixed: get("aspect") == Some("fixed"),
            pose: crate::edit::Pose::of(&brief),
            border: match crate::edit::Border::of(&brief) {
                border @ (crate::edit::Border::Ellipse | crate::edit::Border::Diamond) => border,
                _ => crate::edit::Border::Box,
            },
            words: words.into(),
        }))
    }
}
impl Picture {
    /// The same picture with another value in its style.
    pub fn with_style(&self, key: &str, value: Option<&str>) -> Self {
        let mut style = self.style.to_string();
        crate::edit::set_style(&mut style, key, value);
        let mut new = self.clone();
        new.style = style.into();
        match key {
            "clipPath" => {
                new.clip = value.map(Into::into);
                new.crop = value.and_then(Crop::read);
            }
            "aspect" => new.fixed = value == Some("fixed"),
            "flipH" | "flipV" | "legacyAnchorPoints" => {
                new.pose = crate::edit::Pose::of(&new.style)
            }
            _ => {}
        }
        new
    }
    /// What mirrors the picture in its box. A message is never mirrored.
    pub fn mirror(&self, b: Box2) -> Option<crate::Transform> {
        let (across, down) = self.pose.flip;
        let (x, y) = b.center();
        (self.is_shown() && (across || down)).then(|| {
            crate::Transform::from_row(
                if across { -1. } else { 1. },
                0.,
                0.,
                if down { -1. } else { 1. },
                if across { 2. * x } else { 0. },
                if down { 2. * y } else { 0. },
            )
        })
    }
    /// Where a part of the picture is in a box that mirrors it, or the other
    /// way around.
    pub fn mirrored(&self, part: Box2, b: Box2) -> Box2 {
        let mut out = part;
        if self.is_shown() {
            if self.pose.flip.0 {
                out.x = 2. * b.x + b.w - part.x - part.w;
            }
            if self.pose.flip.1 {
                out.y = 2. * b.y + b.h - part.y - part.h;
            }
        }
        out
    }
    /// Its pixels are here, not only a link or a message.
    pub fn is_shown(&self) -> bool {
        matches!(self.content, Content::Svg(_) | Content::Raster { .. })
    }
    /// Where all of it is drawn, also what a crop hides.
    pub fn whole(&self, b: Box2) -> Box2 {
        let shown = self.rect(b);
        match self.crop {
            Some(crop) if self.label => crop.whole(shown),
            Some(crop) => self.fit(crop.whole(shown)),
            None => shown,
        }
    }
    /// The part of the page that it takes.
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
        if self.crop.is_some() && self.is_shown() {
            return b;
        }
        self.fit(b)
    }
    fn fit(&self, b: Box2) -> Box2 {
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
        let Some(transform) = self.mirror(bounds) else {
            return self.place_upright(items, bounds);
        };
        let mut inner = Vec::new();
        self.place_upright(&mut inner, bounds);
        items.push(Item::Group {
            opacity: 1.,
            transform,
            clip: None,
            items: inner,
        });
    }
    fn place_upright(&self, items: &mut Vec<Item>, bounds: Box2) {
        let shown = self.rect(bounds);
        let clip = self
            .crop
            .filter(|_| self.is_shown())
            .and_then(|crop| crop.outline(shown));
        if clip.is_none() {
            return self.fill(items, shown);
        }
        let mut inner = Vec::new();
        self.fill(&mut inner, self.whole(bounds));
        items.push(Item::Group {
            opacity: 1.,
            transform: crate::Transform::identity(),
            clip,
            items: inner,
        });
    }
    /// Draw all of it into a box.
    pub fn fill(&self, items: &mut Vec<Item>, b: Box2) {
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
                screen,
                ..
            } => {
                if let Some(rect) = tiny_skia::Rect::from_xywh(b.x, b.y, b.w, b.h) {
                    items.push(Item::Shape(crate::Shape {
                        role: crate::PresetPathFill::Normal,
                        rule: crate::FillRule::Winding,
                        path: tiny_skia::PathBuilder::from_rect(rect),
                        stroke: None,
                        fill: Some(if rgba.is_empty() {
                            crate::Fill::Photo(screen.clone())
                        } else {
                            crate::Fill::Image {
                                width: *width,
                                height: *height,
                                rgba: rgba.clone(),
                                repeat: false,
                            }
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

fn shrink(original: tiny_skia::Pixmap, width: u32, height: u32) -> Result<Arc<[u8]>> {
    let (w, h) = (original.width(), original.height());
    let reduced = if (width, height) != (w, h) {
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

    Ok(reduced.take().into())
}

/// Scenes and undo snapshots retain only encoded data. Renderers borrow the
/// display pixels for a single paint so that eviction actually releases them.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenPhoto {
    bytes: Arc<[u8]>,
    identity: Arc<()>,
    source_pixels: usize,
    average: Option<crate::Color>,
    mime: &'static str,
    width: u32,
    height: u32,
}

type Pixels = (Arc<[u8]>, u32, u32);
struct PhotoCache {
    entries: std::collections::VecDeque<(std::sync::Weak<()>, Pixels)>,
    used: usize,
    limit: usize,
    #[cfg(test)]
    peak: usize,
}

impl PhotoCache {
    const fn new(pixels: usize) -> Self {
        Self {
            entries: std::collections::VecDeque::new(),
            used: 0,
            limit: pixels * 4,
            #[cfg(test)]
            peak: 0,
        }
    }
    #[cfg(test)]
    fn contains(&self, p: &ScreenPhoto) -> bool {
        self.entries
            .iter()
            .any(|(key, _)| key.ptr_eq(&Arc::downgrade(&p.identity)))
    }
    fn show(&mut self, p: &ScreenPhoto) -> Result<&Pixels> {
        let key = Arc::downgrade(&p.identity);
        if let Some(i) = self.entries.iter().position(|(k, _)| k.ptr_eq(&key)) {
            let hit = self.entries.remove(i).unwrap();
            self.entries.push_back(hit);
        } else {
            // Only visible draws touch the queue. Under pressure, leave space for
            // additional visible photos instead of rotating full-size buffers.
            let mut w = p.width;
            let mut h = p.height;
            let desired = w as usize * h as usize * 4;
            // Reserve the full source and one extra output for Vec to Arc.
            // The cache lock serializes these transient allocations.
            let room = self.limit.checked_sub(p.source_pixels * 4).context(LIMIT)?;
            if self.used + 2 * desired > room {
                let share = (room / (self.entries.len() + 2) / 4).max(1);
                while (w * h) as usize > share {
                    w = w.div_ceil(2);
                    h = h.div_ceil(2);
                }
            }
            let size = (w * h) as usize * 4;
            while self.used + 2 * size > room || self.entries.len() >= 1024 {
                let (_, old) = self.entries.pop_front().context(LIMIT)?;
                self.used -= old.0.len();
            }
            let decoded = raster(p.mime, &p.bytes)?;
            #[cfg(test)]
            {
                let live: usize = self.entries.iter().map(|(_, v)| v.0.len()).sum();
                self.peak = self.peak.max(live + decoded.data().len() + 2 * size);
            }
            let pixels = shrink(decoded, w, h)?;
            self.used += pixels.len();
            self.entries.push_back((key, (pixels, w, h)));
            #[cfg(test)]
            {
                self.peak = self
                    .peak
                    .max(self.entries.iter().map(|(_, v)| v.0.len()).sum());
            }
        }
        Ok(&self.entries.back().unwrap().1)
    }
}

impl ScreenPhoto {
    pub fn average(&self) -> Option<crate::Color> {
        self.average
    }
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    pub fn with_pixels<T>(&self, paint: impl FnOnce(&Arc<[u8]>, u32, u32) -> T) -> Result<T> {
        static CACHE: std::sync::Mutex<PhotoCache> =
            std::sync::Mutex::new(PhotoCache::new(SHOWN_PIXELS as usize));
        let mut cache = CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (pixels, w, h) = cache.show(self)?;
        Ok(paint(pixels, *w, *h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cumulative_payload_limit_is_local() {
        let mut budget = Budget {
            bytes: crate::MAX_DOCUMENT_BYTES - 1,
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
    fn many_pictures_are_all_shown() {
        let png = tiny_skia::Pixmap::new(2048, 2048)
            .unwrap()
            .encode_png()
            .unwrap();
        let raw = format!(
            "shape=image;image=data:image/png,{};",
            STANDARD.encode(&png)
        );
        let mut budget = Budget::default();
        let widths: Vec<u32> = (0..40)
            .map(|_| match budget.read(&raw).unwrap().content {
                Content::Raster { width, .. } => width,
                _ => 0,
            })
            .collect();
        assert_eq!(widths[..4], [2048; 4]);
        assert!(widths.iter().all(|w| *w >= 256), "{widths:?}");
        assert!(budget.pixels <= SHOWN_PIXELS);
        for _ in 0..20 {
            budget.read(&raw).unwrap();
        }
        assert!(budget.pixels <= SHOWN_PIXELS);
    }
    #[test]
    fn a_crop_shows_only_its_part() {
        let png = tiny_skia::Pixmap::new(40, 20)
            .unwrap()
            .encode_png()
            .unwrap();
        let raw = format!(
            "shape=image;aspect=fixed;clipPath=inset(0% 50% 0% 0%);image=data:image/png,{};",
            STANDARD.encode(&png)
        );
        let picture = Budget::default().read(&raw).unwrap();
        assert!(picture.fixed);
        let b = Box2::new(10., 10., 20., 20.);
        assert_eq!(picture.rect(b), b);
        assert_eq!(picture.whole(b), Box2::new(10., 10., 40., 20.));
        let mut items = Vec::new();
        picture.place(&mut items, b);
        let [Item::Group { clip, .. }] = items.as_slice() else {
            panic!()
        };
        assert_eq!(clip.as_ref().unwrap().bounds().width(), 20.);
        let plain = picture.with_style("clipPath", None);
        assert!(plain.crop.is_none() && !plain.style.contains("clipPath"));
        assert!(plain.style.contains("image=data:image/png,"));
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

    #[test]
    fn photos_share_a_bounded_lru() {
        let mut cache = PhotoCache::new(5 * 64 * 64);
        let png = tiny_skia::Pixmap::new(64, 64)
            .unwrap()
            .encode_png()
            .unwrap();
        let photos: Vec<_> = (0..12)
            .map(|_| ScreenPhoto {
                identity: Arc::new(()),
                source_pixels: 64 * 64,
                average: None,
                bytes: png.clone().into(),
                mime: "data:image/png",
                width: 64,
                height: 64,
            })
            .collect();
        for i in [0, 1, 2, 0, 3, 4, 5, 6] {
            cache.show(&photos[i]).unwrap();
        }
        assert!(cache.contains(&photos[0]));
        assert!(!cache.contains(&photos[1]));
        for p in &photos {
            let (pixels, w, h) = cache.show(p).unwrap();
            assert_eq!(pixels.len(), (w * h * 4) as usize);
        }
        assert!(cache.entries.back().unwrap().1.1 < 64);
        assert!(cache.peak <= 5 * 64 * 64 * 4);
    }
}
