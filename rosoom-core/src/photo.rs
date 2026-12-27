// SPDX-License-Identifier: MPL-2.0
//! Pictures that are put into a diagram: read, turned upright, made smaller
//! when they are huge, and kept in the file itself as draw.io does.
use crate::edit::DiagramSession;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops::FilterType,
    metadata::Orientation,
};
use std::io::Cursor;

mod private;
mod vector;
pub use vector::{Draw, UNREADABLE_SVG};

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
/// The longest side that a diagram can show.
const LONGEST: u32 = 16384;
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
    /// Read the contents of a picture file. Its name does not matter. An SVG
    /// file with masks, filters and the like needs `draw`.
    pub fn read(bytes: &[u8], draw: Draw) -> Result<Self> {
        ensure!(bytes.len() <= MAX_PICTURE_BYTES, TOO_LARGE);
        let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        if text.trim_ascii_start().starts_with(b"<") {
            let (drawing, size) = vector::read(std::str::from_utf8(text)?, draw)?;
            return Ok(match drawing {
                vector::Vector::Simple(svg) => Self {
                    mime: "image/svg+xml",
                    bytes: svg.into_bytes(),
                    size,
                },
                vector::Vector::Painted(picture) => Self {
                    size,
                    ..Self::pack(picture.into(), false, None)?
                },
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
        // The colours of a photo mean nothing without it. Only the kind for red,
        // green and blue fits what is written again.
        let profile = decoder.icc_profile().ok().flatten();
        let profile = profile.filter(|p| p.len() <= 1024 * 1024 && p.get(16..20) == Some(b"RGB "));
        let mut picture = DynamicImage::from_decoder(decoder)?;
        let photo = format == ImageFormat::Jpeg;
        let small = w * h <= KEEP_PIXELS && w.max(h) <= if photo { PHOTO_SIDE } else { LONGEST };
        if small
            && bytes.len() <= KEEP_BYTES
            && format != ImageFormat::Bmp
            && turn == Orientation::NoTransforms
            && let Some(bytes) = private::strip(bytes, format)
        {
            return Ok(Self {
                mime,
                bytes,
                size: (w as f32, h as f32),
            });
        }
        picture.apply_orientation(turn);
        Self::pack(picture, photo, profile)
    }

    /// Keep a whole staff list small enough to embed in a diagram.
    pub(crate) fn portrait(&self) -> Result<Self> {
        let image = image::load_from_memory(&self.bytes)?;
        Self::pack(image.thumbnail(96, 96), false, None)
    }

    /// A picture from the clipboard: straight RGBA.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        ensure!(
            u64::from(width) * u64::from(height) <= MAX_PIXELS && width > 0 && height > 0,
            TOO_LARGE
        );
        let picture = image::RgbaImage::from_raw(width, height, rgba).context("not a picture")?;
        Self::pack(picture.into(), false, None)
    }

    fn pack(mut picture: DynamicImage, photo: bool, profile: Option<Vec<u8>>) -> Result<Self> {
        let size = (picture.width() as f32, picture.height() as f32);
        let area = (KEEP_PIXELS as f32 / (size.0 * size.1))
            .sqrt()
            .min(LONGEST as f32 / size.0.max(size.1));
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
            let mut encoder = JpegEncoder::new_with_quality(&mut out, 88);
            if let Some(profile) = &profile {
                let _ = encoder.set_icc_profile(profile.clone());
            }
            picture.to_rgb8().write_with_encoder(encoder)?;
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
        let mut encoder = PngEncoder::new(&mut png);
        if let Some(profile) = &profile {
            let _ = encoder.set_icc_profile(profile.clone());
        }
        flat.write_with_encoder(encoder)?;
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
    pub(crate) fn uri(&self) -> String {
        format!("data:{};base64,{}", self.mime, STANDARD.encode(&self.bytes))
    }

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
            let photo = read(&bytes).unwrap();
            assert_eq!(photo.bytes, bytes, "{format:?}");
            assert_eq!(photo.placed(), (60., 40.));
            let doc = placed_and_reopened(&photo);
            let shown = doc.pages()[0].nodes[0].picture.clone().unwrap();
            assert!(
                matches!(shown.content, crate::embedded::Content::Raster { .. }),
                "{format:?}"
            );
        }
        let bmp = read(&file(&picture, ImageFormat::Bmp)).unwrap();
        assert_eq!(bmp.mime, "image/png");
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20"><rect width="9" height="9"/></svg>"#;
        assert_eq!(read(svg).unwrap().placed(), (30., 20.));
    }

    #[test]
    fn a_turned_photo_stands_upright() {
        let jpeg = turned(&file(&colours(60, 40), ImageFormat::Jpeg));
        let photo = read(&jpeg).unwrap();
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
        let photo = read(&file(&colours(4000, 3000), ImageFormat::Jpeg)).unwrap();
        let small = image::load_from_memory(&photo.bytes).unwrap();
        assert_eq!((small.width(), small.height()), (2048, 1536));
        assert_eq!(photo.placed(), (480., 360.));
        placed_and_reopened(&photo);

        let plain = file(&colours(20, 10), ImageFormat::Jpeg);
        let mut tagged = b"\xff\xd8\xff\xe1\0\x0aGPS here".to_vec();
        tagged.extend_from_slice(&plain[2..]);
        assert_eq!(read(&tagged).unwrap().bytes, plain);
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
            assert!(read(bytes).is_err());
        }
        for format in KINDS {
            let whole = file(&colours(8, 8), format);
            for cut in 0..whole.len() {
                let _ = private::strip(&whole[..cut], format);
            }
        }
    }

    const KINDS: [ImageFormat; 4] = [
        ImageFormat::Png,
        ImageFormat::Jpeg,
        ImageFormat::Gif,
        ImageFormat::WebP,
    ];

    /// The same file with notes in every place that a program may use.
    fn noted(plain: &[u8], format: ImageFormat) -> Vec<u8> {
        let mut out = plain.to_vec();
        match format {
            ImageFormat::Png => {
                let mut notes = Vec::new();
                for kind in [b"tEXt", b"eXIf", b"iTXt", b"tIME"] {
                    notes.extend_from_slice(&11u32.to_be_bytes());
                    notes.extend_from_slice(kind);
                    notes.extend_from_slice(b"SECRET home");
                    let mut sum = !0u32;
                    for byte in kind.iter().chain(b"SECRET home") {
                        sum ^= u32::from(*byte);
                        for _ in 0..8 {
                            sum = (sum >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(sum & 1));
                        }
                    }
                    notes.extend_from_slice(&(!sum).to_be_bytes());
                }
                // Behind the header.
                out.splice(33..33, notes);
            }
            ImageFormat::Jpeg => {
                let mut notes = Vec::new();
                for kind in [0xe1, 0xed, 0xfe, 0xe5] {
                    notes.extend_from_slice(&[0xff, kind, 0, 13]);
                    notes.extend_from_slice(b"SECRET home");
                }
                out.splice(2..2, notes);
            }
            ImageFormat::Gif => {
                let last = out.len() - 1;
                out.splice(last..last, *b"\x21\xfe\x0bSECRET home\0");
            }
            ImageFormat::WebP => {
                for kind in [b"EXIF", b"XMP "] {
                    out.extend_from_slice(kind);
                    out.extend_from_slice(&11u32.to_le_bytes());
                    out.extend_from_slice(b"SECRET home\0");
                }
                let size = out.len() as u32 - 8;
                out[4..8].copy_from_slice(&size.to_le_bytes());
            }
            _ => unreachable!(),
        }
        out.extend_from_slice(b"SECRET behind the end");
        out
    }

    #[test]
    fn notes_do_not_come_into_the_diagram() {
        for format in KINDS {
            let plain = file(&colours(20, 10), format);
            let bytes = noted(&plain, format);
            let photo = read(&bytes).unwrap();
            let left = photo.bytes.windows(6).any(|w| w == b"SECRET");
            assert!(!left, "{format:?}");
            // It is the same picture, not one written again.
            assert_eq!(photo.bytes, plain, "{format:?}");
            placed_and_reopened(&photo);
        }
    }

    #[test]
    fn colours_keep_their_profile() {
        let mut profile = vec![7; 200];
        profile[16..20].copy_from_slice(b"RGB ");
        let with_profile = |w: u32, h: u32| {
            let mut out = Vec::new();
            let mut encoder = JpegEncoder::new_with_quality(&mut out, 90);
            encoder.set_icc_profile(profile.clone()).unwrap();
            colours(w, h).write_with_encoder(encoder).unwrap();
            out
        };
        // Kept as it is, and made smaller.
        for (w, h) in [(60, 40), (2400, 30)] {
            let photo = read(&with_profile(w, h)).unwrap();
            let reader = ImageReader::new(Cursor::new(&photo.bytes)).with_guessed_format();
            let mut decoder = reader.unwrap().into_decoder().unwrap();
            assert_eq!(decoder.icc_profile().unwrap(), Some(profile.clone()));
        }
    }

    #[test]
    fn a_very_long_picture_can_be_shown() {
        let png = file(&colours(20000, 4), ImageFormat::Png);
        let photo = read(&png).unwrap();
        assert_eq!(photo.placed().0, 480.);
        let doc = placed_and_reopened(&photo);
        let shown = doc.pages()[0].nodes[0].picture.clone().unwrap();
        assert!(matches!(
            shown.content,
            crate::embedded::Content::Raster { .. }
        ));
    }

    #[test]
    fn svg_files_of_other_programs_are_taken() {
        let svg = |inside: &str| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="30" height="20">{inside}</svg>"#
            )
        };
        // A style is worked into the shapes.
        let styled = svg(r#"<style>.a{fill:red}</style><rect class="a" width="9" height="9"/>"#);
        let photo = read(styled.as_bytes()).unwrap();
        assert_eq!(photo.mime, "image/svg+xml");
        assert_eq!(photo.placed(), (30., 20.));
        assert!(String::from_utf8_lossy(&photo.bytes).contains("#ff0000"));
        placed_and_reopened(&photo);
        // So is an entity that names something of the program.
        let declared = format!(
            r#"<?xml version="1.0"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [<!ENTITY red "red">]>{}"#,
            svg(r#"<rect fill="&red;" width="9" height="9"/>"#)
        );
        assert!(read(declared.as_bytes()).is_ok());
        // What only a painted picture has goes to `draw`.
        for part in [
            r##"<clipPath id="c"><circle r="5"/></clipPath><rect clip-path="url(#c)" width="9" height="9"/>"##,
            r##"<filter id="f"><feGaussianBlur stdDeviation="2"/></filter><rect filter="url(#f)" width="9" height="9"/>"##,
            r##"<mask id="m"><rect width="5" height="5" fill="white"/></mask><rect mask="url(#m)" width="9" height="9"/>"##,
            r##"<pattern id="p" width=".5" height=".5"><rect width="2" height="2"/></pattern><rect fill="url(#p)" width="9" height="9"/>"##,
        ] {
            let file = svg(part);
            let paint = |_: &usvg::Tree, w: u32, h: u32| Some(vec![90; (w * h * 4) as usize]);
            let photo = Photo::read(file.as_bytes(), &paint).unwrap();
            assert_eq!(photo.mime, "image/png", "{part}");
            assert_eq!(photo.placed(), (30., 20.));
            assert!(read(file.as_bytes()).is_err());
        }
    }

    #[test]
    fn an_svg_loses_its_notes_and_scripts() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" width="30" height="20" inkscape:export-filename="C:/SECRET/plan.png"><!-- SECRET --><title>SECRET</title><metadata>SECRET</metadata><script>SECRET</script><a href="https://example.com/SECRET"><rect width="9" height="9" onclick="SECRET" data-name="SECRET" inkscape:label="SECRET"/></a></svg>"#;
        let photo = read(svg.as_bytes()).unwrap();
        let text = String::from_utf8(photo.bytes.clone()).unwrap();
        assert!(
            !text.contains("SECRET") && !text.contains("inkscape"),
            "{text}"
        );
        assert!(text.contains("<path"));
        placed_and_reopened(&photo);
    }

    #[test]
    fn an_svg_that_cannot_be_read_says_so() {
        let mut nested = r#"<g id="g0"><rect width="1" height="1"/></g>"#.to_string();
        for i in 1..40 {
            let before = i - 1;
            nested.push_str(&format!(
                r##"<g id="g{i}"><use xlink:href="#g{before}"/><use xlink:href="#g{before}"/></g>"##
            ));
        }
        for part in [
            r#"<image href="https://example.com/a.png" width="9" height="9"/>"#,
            r#"<image xlink:href="C:/a.png" width="9" height="9"/>"#,
            r#"<foreignObject width="9" height="9"><p xmlns="http://www.w3.org/1999/xhtml">Text</p></foreignObject>"#,
            &nested,
        ] {
            let file = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="30" height="20">{part}</svg>"#
            );
            let error = read(file.as_bytes()).unwrap_err().to_string();
            assert_eq!(error, UNREADABLE_SVG, "{}", &part[..60]);
        }
    }

    fn read(bytes: &[u8]) -> Result<Photo> {
        Photo::read(bytes, &|_, _, _| None)
    }
}
