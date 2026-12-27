// SPDX-License-Identifier: MPL-2.0
use super::*;
use rosoom_core::{edit::DiagramPage, picture::PictureOptions};

/// Common PNG and copy-as-picture path. Source pixels are premultiplied RGBA.
pub fn picture(
    page: &DiagramPage,
    options: PictureOptions,
    w: u32,
    h: u32,
    text: &dyn TextEngine,
) -> Result<Pixmap> {
    picture_region(page, options, page.picture_bounds(), w, h, text)
}

/// Paint a caller-measured viewport with the same background and icon treatment.
pub fn picture_region(
    page: &DiagramPage,
    options: PictureOptions,
    view: Box2,
    w: u32,
    h: u32,
    text: &dyn TextEngine,
) -> Result<Pixmap> {
    let ready = Ready::new(page, options, view, w, h)?;
    ready.part(page, options, (w, h), 0, false, text)
}

/// The most pixels on a side of a picture: 7680 for 8K, and some room.
pub const LONGEST_SIDE: u32 = 8192;

/// A page made ready for a picture of it.
struct Ready {
    page: Page,
    transform: Transform,
}

impl Ready {
    fn new(
        page: &DiagramPage,
        options: PictureOptions,
        view: Box2,
        w: u32,
        h: u32,
    ) -> Result<Self> {
        ensure!(view.w > 0. && view.h > 0., "invalid picture viewport");
        let mut prepared = options.prepare(page);
        // Paint the entire cropped viewport once, including the padding.
        prepared.background = None;
        let p = prepared.lower_with_frame_ink(Some(options.frame_ink(page)))?;
        let scale = (w as f32 / view.w).min(h as f32 / view.h);
        let transform = Transform::from_row(
            scale,
            0.,
            0.,
            scale,
            (w as f32 - view.w * scale) / 2. - view.x * scale,
            (h as f32 - view.h * scale) / 2. - view.y * scale,
        );
        Ok(Self { page: p, transform })
    }

    /// The pixels from the row `top` on. With others `beside` it, the lines go
    /// on from one part into the next: see [`grid`].
    fn part(
        &self,
        page: &DiagramPage,
        options: PictureOptions,
        (w, h): (u32, u32),
        top: u32,
        beside: bool,
        text: &dyn TextEngine,
    ) -> Result<Pixmap> {
        let canvas = Canvas {
            background: options.background(page),
            room: WHOLE,
            beside,
        };
        let mut there = self.transform;
        if beside {
            // On a whole pixel. That is at most half a pixel aside, the same in
            // every part, and patterns lie on the pixels as they do on a page.
            (there.tx, there.ty) = ((there.tx + 0.5).floor(), (there.ty + 0.5).floor());
        }
        let there = there.post_translate(0., -(top as f32));
        let output = paint_viewport(&self.page, w, h, there, text, &|| false, canvas)?;
        ensure!(!output.partial, "incomplete picture export");
        Ok(output.pixmap)
    }
}

/// A PNG file of a part of a page, `w` by `h` pixels. It is drawn and written
/// in strips, so that a picture of any size needs the memory of one strip, at
/// most 32 MiB and about as much again while it is drawn, and that of the file.
pub fn picture_png(
    page: &DiagramPage,
    options: PictureOptions,
    view: Box2,
    (w, h): (u32, u32),
    text: &dyn TextEngine,
) -> Result<Vec<u8>> {
    use std::io::Write;
    ensure!(
        (1..=LONGEST_SIDE).contains(&w) && (1..=LONGEST_SIDE).contains(&h),
        "the picture is too large"
    );
    let ready = Ready::new(page, options, view, w, h)?;
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let description = page.descriptions(view);
    if !description.is_empty() {
        encoder.add_itxt_chunk("Description".into(), description)?;
    }
    let mut writer = encoder.write_header()?;
    let mut rows = writer.stream_writer()?;
    let strip = (PIXELS / u64::from(w)) as u32;
    let mut line = Vec::with_capacity(4 * w as usize);
    for top in (0..h).step_by(strip as usize) {
        let part = ready.part(page, options, (w, strip.min(h - top)), top, strip < h, text)?;
        for row in part.pixels().chunks_exact(w as usize) {
            line.clear();
            for pixel in row {
                let c = pixel.demultiply();
                line.extend([c.red(), c.green(), c.blue(), c.alpha()]);
            }
            rows.write_all(&line)?;
        }
    }
    rows.finish()?;
    writer.finish()?;
    Ok(file)
}
#[cfg(all(test, feature = "bundled-fonts"))]
mod tests {
    use super::*;
    use rosoom_core::{edit::DiagramSession, write::*};
    #[test]
    fn unicode_description_in_png_and_pdf() -> Result<()> {
        use rosoom_core::edit::{CellData, DataChange};
        let mut s = DiagramSession::new_blank(100., 100.)?;
        s.set_data(
            0,
            DataChange {
                page: Some(CellData {
                    entries: vec![("description".into(), "رسم".into())],
                    ..Default::default()
                }),
                ..Default::default()
            },
        )?;
        let page = &s.pages()[0];
        let bytes = picture_png(
            page,
            Default::default(),
            page.picture_bounds(),
            (100, 100),
            &LocalText,
        )?;
        let reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
        let chunk = &reader.info().utf8_text[0];
        assert_eq!(chunk.keyword, "Description");
        assert_eq!(chunk.get_text()?, "رسم");
        let pdf = crate::export_pdf(page, Default::default(), &LocalText)?;
        assert!(String::from_utf8_lossy(&pdf).contains("/Alt <FEFF063106330645>"));
        Ok(())
    }

    #[test]
    fn transparent_exports() -> Result<()> {
        for (lang, bytes) in [
            (
                "ar",
                include_bytes!("../../docs/orders-ar.drawio").as_slice(),
            ),
            (
                "en",
                include_bytes!("../../docs/orders-en.drawio").as_slice(),
            ),
        ] {
            let s = DiagramSession::from_drawio(bytes)?;
            let source = write_drawio(&s)?;
            let page = &s.pages()[0];
            use rosoom_core::picture::Background;
            for (target, name) in [
                (Background::Any, "any"),
                (Background::Light, "light"),
                (Background::Dark, "dark"),
            ] {
                let opts = PictureOptions { target };
                let svg = write_svg_with_options(&s, 0, opts)?;
                assert!(!svg.contains("id=\"page-background\""));
                let pix = picture(page, opts, 1440, 800, &LocalText)?;
                assert_eq!(pix.pixel(0, 0).unwrap().alpha(), 0);
                let png = pix.encode_png()?;
                assert_eq!(Pixmap::decode_png(&png)?.pixel(0, 0).unwrap().alpha(), 0);
                if let Ok(dir) = std::env::var("ROSOOM_EXPORT") {
                    let mut sheet = Pixmap::new(1440, 800).unwrap();
                    for (i, c) in [
                        [255; 4],
                        [232, 236, 244, 255],
                        [27, 30, 37, 255],
                        [255, 203, 50, 255],
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let mut cell = Pixmap::new(720, 400).unwrap();
                        cell.fill(rgba(c));
                        cell.draw_pixmap(
                            0,
                            0,
                            pix.as_ref(),
                            &sk::PixmapPaint::default(),
                            Transform::from_scale(0.5, 0.5),
                            None,
                        );
                        sheet.draw_pixmap(
                            i as i32 % 2 * 720,
                            i as i32 / 2 * 400,
                            cell.as_ref(),
                            &sk::PixmapPaint::default(),
                            Transform::identity(),
                            None,
                        );
                    }
                    let path =
                        std::path::Path::new(&dir).join(format!("paste-{lang}-{}.png", name));
                    std::fs::write(path, sheet.encode_png()?)?;
                }
            }
            assert_eq!(write_drawio(&s)?, source);
            let opts = PictureOptions {
                target: Background::White,
            };
            assert_eq!(
                picture(page, opts, 720, 400, &LocalText)?
                    .pixel(0, 0)
                    .unwrap()
                    .alpha(),
                255
            );
            assert!(write_svg_with_options(&s, 0, opts)?.contains("id=\"page-background\""));
        }
        Ok(())
    }
}
