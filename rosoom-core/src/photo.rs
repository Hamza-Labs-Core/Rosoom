// SPDX-License-Identifier: MPL-2.0
//! Pictures that are put into a diagram: read, turned upright, made smaller
//! when they are huge, and kept in the file itself as draw.io does.
use crate::edit::DiagramSession;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, codecs::jpeg::JpegEncoder,
    imageops::FilterType, metadata::Orientation,
};
use std::io::Cursor;

/// The kinds of files that can be inserted, without the dot.
pub const PICTURE_TYPES: &[&str] = &["png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp", "svg"];
/// Larger files are not read.
pub const MAX_PICTURE_BYTES: usize = 64 * 1024 * 1024;
pub const TOO_LARGE: &str = "The picture is too large";
/// Cameras go up to about this. It takes 400 MB while it is made smaller.
const MAX_PIXELS: u64 = 100_000_000;
/// A picture within these stays as it is.
const KEEP_BYTES: usize = 2 * 1024 * 1024;
const KEEP_PIXELS: u32 = 4 * 1024 * 1024;
/// The longer side of a photo that was made smaller.
const PHOTO_SIDE: u32 = 2048;
/// The longer side on the page of a new picture, at most.
const PLACED: f32 = 480.;

/// A picture ready to be put into a diagram.
#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    mime: &'static str,
    bytes: Vec<u8>,
    size: (f32, f32),
}

impl Photo {
    /// Read the contents of a picture file. Its name does not matter.
    pub fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= MAX_PICTURE_BYTES, TOO_LARGE);
        let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        if text.trim_ascii_start().starts_with(b"<") {
            let tree = crate::cloud::read_svg(text)?;
            let size = (tree.size().width(), tree.size().height());
            return Ok(Self {
                mime: "image/svg+xml",
                bytes: text.to_vec(),
                size,
            });
        }
        let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        let format = reader.format().context("not a picture")?;
        let mime = match format {
            ImageFormat::Png => "image/png",
            ImageFormat::Jpeg => "image/jpeg",
            ImageFormat::Gif => "image/gif",
            ImageFormat::WebP => "image/webp",
            ImageFormat::Bmp => "image/bmp",
            _ => bail!("not a picture"),
        };
        let mut decoder = reader.into_decoder()?;
        let (w, h) = decoder.dimensions();
        ensure!(u64::from(w) * u64::from(h) <= MAX_PIXELS, TOO_LARGE);
        let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let mut picture = DynamicImage::from_decoder(decoder)?;
        let photo = format == ImageFormat::Jpeg;
        let small = w * h <= KEEP_PIXELS && (!photo || w.max(h) <= PHOTO_SIDE);
        if small
            && bytes.len() <= KEEP_BYTES
            && format != ImageFormat::Bmp
            && turn == Orientation::NoTransforms
        {
            return Ok(Self {
                mime,
                bytes: if photo {
                    without_camera_data(bytes)
                } else {
                    bytes.to_vec()
                },
                size: (w as f32, h as f32),
            });
        }
        picture.apply_orientation(turn);
        Self::pack(picture, photo)
    }

    /// A picture from the clipboard: straight RGBA.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        ensure!(
            u64::from(width) * u64::from(height) <= MAX_PIXELS && width > 0 && height > 0,
            TOO_LARGE
        );
        let picture = image::RgbaImage::from_raw(width, height, rgba).context("not a picture")?;
        Self::pack(picture.into(), false)
    }

    fn pack(mut picture: DynamicImage, photo: bool) -> Result<Self> {
        let size = (picture.width() as f32, picture.height() as f32);
        let area = (KEEP_PIXELS as f32 / (size.0 * size.1)).sqrt();
        let side = PHOTO_SIDE as f32 / size.0.max(size.1);
        let mut shrink = |scale: f32| {
            if scale < 1. {
                let scaled = |v: f32| ((v * scale).floor() as u32).max(1);
                picture =
                    picture.resize_exact(scaled(size.0), scaled(size.1), FilterType::Triangle);
            }
        };
        shrink(if photo { side } else { area });
        let clear = picture.has_alpha() && picture.to_rgba8().pixels().any(|p| p.0[3] < 255);
        let jpeg = |picture: &DynamicImage| -> Result<Vec<u8>> {
            let mut out = Vec::new();
            picture
                .to_rgb8()
                .write_with_encoder(JpegEncoder::new_with_quality(&mut out, 88))?;
            Ok(out)
        };
        if photo {
            return Ok(Self {
                mime: "image/jpeg",
                bytes: jpeg(&picture)?,
                size,
            });
        }
        let mut png = Vec::new();
        let flat = if clear {
            DynamicImage::ImageRgba8(picture.to_rgba8())
        } else {
            DynamicImage::ImageRgb8(picture.to_rgb8())
        };
        flat.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)?;
        // A photo without a file, or in a file of another kind.
        if png.len() > KEEP_BYTES && !clear {
            return Ok(Self {
                mime: "image/jpeg",
                bytes: jpeg(&picture)?,
                size,
            });
        }
        ensure!(png.len() <= 12 * 1024 * 1024, TOO_LARGE);
        Ok(Self {
            mime: "image/png",
            bytes: png,
            size,
        })
    }

    /// The size on the page: its own, but not huge.
    pub fn placed(&self) -> (f32, f32) {
        let (w, h) = self.size;
        let scale = (PLACED / w.max(h)).min(1.);
        ((w * scale).max(1.), (h * scale).max(1.))
    }

    /// draw.io's style for a picture in the file.
    fn style(&self) -> String {
        format!(
            "shape=image;verticalLabelPosition=bottom;verticalAlign=top;aspect=fixed;imageAspect=0;image=data:{},{};",
            self.mime,
            STANDARD.encode(&self.bytes)
        )
    }

    /// A diagram with only this picture, to be pasted into another.
    pub fn document(&self) -> Result<DiagramSession> {
        let (w, h) = self.placed();
        DiagramSession::from_drawio(
            format!(
                r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="{}"><mxGeometry width="{w}" height="{h}" as="geometry"/></mxCell></root></mxGraphModel>"#,
                self.style()
            )
            .as_bytes(),
        )
    }
}

/// A JPEG without what the camera wrote about it, such as the place where it
/// was taken. A diagram is shared more widely than a photo album.
fn without_camera_data(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let Some(mut rest) = bytes.strip_prefix(b"\xff\xd8") else {
        return bytes.to_vec();
    };
    out.extend_from_slice(b"\xff\xd8");
    while let [0xff, kind, a, b, ..] = *rest {
        let len = 2 + usize::from(u16::from_be_bytes([a, b]));
        // The picture itself, or a marker without a length.
        if matches!(kind, 0xda | 0xd0..=0xd9 | 0x01 | 0xff) || len > rest.len() {
            break;
        }
        let (segment, after) = rest.split_at(len);
        if !matches!(kind, 0xe1 | 0xed) {
            out.extend_from_slice(segment);
        }
        rest = after;
    }
    out.extend_from_slice(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::write_drawio;

    fn colours(w: u32, h: u32) -> DynamicImage {
        image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 90])
        })
        .into()
    }

    fn file(picture: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Vec::new();
        picture
            .write_to(&mut Cursor::new(&mut out), format)
            .unwrap();
        out
    }

    /// A photo held upright: the sensor lies on its side.
    fn turned(jpeg: &[u8]) -> Vec<u8> {
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0".to_vec();
        exif.extend_from_slice(&[0; 4]);
        let mut out = b"\xff\xd8\xff\xe1".to_vec();
        out.extend_from_slice(&(exif.len() as u16 + 2).to_be_bytes());
        out.extend_from_slice(&exif);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    fn placed_and_reopened(photo: &Photo) -> DiagramSession {
        let doc = photo.document().unwrap();
        let saved = write_drawio(&doc).unwrap();
        let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        assert_eq!(again.pages()[0].nodes.len(), 1);
        assert!(saved.contains("aspect=fixed;"));
        again
    }

    #[test]
    fn every_kind_is_shown_and_kept() {
        let picture = colours(60, 40);
        for format in [
            ImageFormat::Png,
            ImageFormat::Jpeg,
            ImageFormat::Gif,
            ImageFormat::WebP,
        ] {
            let bytes = file(&picture, format);
            let photo = Photo::read(&bytes).unwrap();
            assert_eq!(photo.bytes, bytes, "{format:?}");
            assert_eq!(photo.placed(), (60., 40.));
            let doc = placed_and_reopened(&photo);
            let shown = doc.pages()[0].nodes[0].picture.clone().unwrap();
            assert!(
                matches!(shown.content, crate::embedded::Content::Raster { .. }),
                "{format:?}"
            );
        }
        let bmp = Photo::read(&file(&picture, ImageFormat::Bmp)).unwrap();
        assert_eq!(bmp.mime, "image/png");
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20"><rect width="9" height="9"/></svg>"#;
        assert_eq!(Photo::read(svg).unwrap().placed(), (30., 20.));
    }

    #[test]
    fn a_turned_photo_stands_upright() {
        let jpeg = turned(&file(&colours(60, 40), ImageFormat::Jpeg));
        let photo = Photo::read(&jpeg).unwrap();
        assert_eq!(photo.placed(), (40., 60.));
        assert!(!photo.bytes.windows(4).any(|w| w == b"Exif"));
        // The same file in a diagram of draw.io, which turns it too.
        let style = format!(
            "shape=image;image=data:image/jpeg,{};",
            STANDARD.encode(&jpeg)
        );
        let shown = crate::embedded::Budget::default().read(&style).unwrap();
        let crate::embedded::Content::Raster { width, height, .. } = shown.content else {
            panic!()
        };
        assert_eq!((width, height), (40, 60));
    }

    #[test]
    fn a_huge_photo_gets_smaller_and_the_place_goes() {
        let photo = Photo::read(&file(&colours(4000, 3000), ImageFormat::Jpeg)).unwrap();
        let small = image::load_from_memory(&photo.bytes).unwrap();
        assert_eq!((small.width(), small.height()), (2048, 1536));
        assert_eq!(photo.placed(), (480., 360.));
        placed_and_reopened(&photo);

        let plain = file(&colours(20, 10), ImageFormat::Jpeg);
        let mut tagged = b"\xff\xd8\xff\xe1\0\x0aGPS here".to_vec();
        tagged.extend_from_slice(&plain[2..]);
        assert_eq!(Photo::read(&tagged).unwrap().bytes, plain);
    }

    #[test]
    fn a_pasted_picture_keeps_what_is_clear() {
        let photo = Photo::from_rgba(2, 1, vec![255, 0, 0, 255, 0, 0, 0, 0]).unwrap();
        let back = image::load_from_memory(&photo.bytes).unwrap().to_rgba8();
        assert_eq!(back.as_raw(), &[255, 0, 0, 255, 0, 0, 0, 0]);
        assert!(Photo::from_rgba(2, 2, vec![0; 4]).is_err());
        assert!(Photo::from_rgba(0, 0, vec![]).is_err());
    }

    #[test]
    fn other_files_are_refused() {
        let png = file(&colours(30, 30), ImageFormat::Png);
        for bytes in [
            &b""[..],
            b"hello",
            b"%PDF-1.7",
            b"<html></html>",
            &png[..60],
        ] {
            assert!(Photo::read(bytes).is_err());
        }
        for cut in 0..40 {
            let jpeg = file(&colours(8, 8), ImageFormat::Jpeg);
            let _ = without_camera_data(&jpeg[..cut.min(jpeg.len())]);
        }
    }
}
