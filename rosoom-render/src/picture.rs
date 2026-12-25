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
    let canvas = Canvas {
        background: options.background(page),
        room: WHOLE,
        beside: false,
    };
    let output = paint_viewport(&p, w, h, transform, text, &|| false, canvas)?;
    ensure!(!output.partial, "incomplete picture export");
    Ok(output.pixmap)
}
#[cfg(all(test, feature = "bundled-fonts"))]
mod tests {
    use super::*;
    use rosoom_core::{edit::DiagramSession, write::*};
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
