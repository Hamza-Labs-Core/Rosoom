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
    png_with_diagram(page, options, view, (w, h), text, None)
}

/// A picture of one page as SVG with the whole diagram in it, so that Rosoom
/// and draw.io open it for editing.
pub fn editable_svg(session: &rosoom_core::edit::DiagramSession, page: usize) -> Result<String> {
    ensure!(page < session.pages().len(), "no such page");
    let xml = rosoom_core::write::write_drawio(session)?;
    let diagram = xml[xml.find("<mxfile").unwrap_or(0)..].trim();
    let page = session.shown_page(page);
    let shown = page.lower()?;
    let view = ink_bounds(&shown, &LocalText).map_or_else(
        || Box2::new(0., 0., shown.width.ceil(), shown.height.ceil()),
        |r| {
            let (x, y) = (r.left().floor(), r.top().floor());
            let (right, low) = (r.right().ceil(), r.bottom().ceil());
            Box2::new(x, y, (right - x).max(1.), (low - y).max(1.))
        },
    );
    let size = (view.w as u32, view.h as u32);
    let svg = rosoom_core::write::portable_svg(
        &page,
        view,
        PictureOptions::default(),
        size,
        &LocalText,
        Some(diagram),
    )?;
    ensure!(
        svg.len() <= rosoom_core::MAX_DOCUMENT_BYTES,
        rosoom_core::FILE_TOO_LARGE
    );
    Ok(svg)
}

pub fn png_with_diagram(
    page: &DiagramPage,
    options: PictureOptions,
    view: Box2,
    (w, h): (u32, u32),
    text: &dyn TextEngine,
    xml: Option<&str>,
) -> Result<Vec<u8>> {
    ensure!(
        (1..=LONGEST_SIDE).contains(&w) && (1..=LONGEST_SIDE).contains(&h),
        "the picture is too large"
    );
    let ready = Ready::new(page, options, view, w, h)?;
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if let Some(xml) = xml {
        encoder.add_text_chunk("mxfile".into(), rosoom_core::picture::png_metadata(xml))?;
    }
    let description = page.descriptions(view);
    if !description.is_empty() {
        encoder.add_itxt_chunk("Description".into(), description)?;
    }
    let mut writer = encoder.write_header()?;
    let mut rows = writer.stream_writer()?;
    ready.write_rows(page, options, (w, h), text, &mut rows)?;
    rows.finish()?;
    writer.finish()?;
    Ok(file)
}
impl Ready {
    fn write_rows(
        &self,
        page: &DiagramPage,
        options: PictureOptions,
        (w, h): (u32, u32),
        text: &dyn TextEngine,
        rows: &mut impl std::io::Write,
    ) -> Result<()> {
        let strip = (PIXELS / u64::from(w)) as u32;
        let mut line = Vec::with_capacity(4 * w as usize);
        for top in (0..h).step_by(strip as usize) {
            let part = self.part(page, options, (w, strip.min(h - top)), top, strip < h, text)?;
            for row in part.pixels().chunks_exact(w as usize) {
                line.clear();
                for pixel in row {
                    let c = pixel.demultiply();
                    line.extend([c.red(), c.green(), c.blue(), c.alpha()]);
                }
                rows.write_all(&line)?;
            }
        }
        Ok(())
    }
}

/// JPEG and VP8L encoders need a contiguous input, but paint in bounded strips.
pub fn picture_encoded(
    page: &DiagramPage,
    options: PictureOptions,
    view: Box2,
    (w, h): (u32, u32),
    text: &dyn TextEngine,
    webp: bool,
) -> Result<Vec<u8>> {
    ensure!(
        (1..=LONGEST_SIDE).contains(&w) && (1..=LONGEST_SIDE).contains(&h),
        "invalid raster"
    );
    let ready = Ready::new(page, options, view, w, h)?;
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    ready.write_rows(page, options, (w, h), text, &mut pixels)?;
    rosoom_core::picture::encode_picture(&pixels, (w, h), webp)
}

/// Multi-frame animated GIF export for `flowAnimation=1` connectors and stepped pages.
pub fn picture_gif(
    page: &DiagramPage,
    options: PictureOptions,
    view: Box2,
    (w, h): (u32, u32),
    text: &dyn TextEngine,
) -> Result<Vec<u8>> {
    const FLOW_FRAMES: usize = 10;
    const MAX_GIF_TOTAL_PIXELS: u64 = 32 * 1024 * 1024;
    ensure!(
        (1..=LONGEST_SIDE).contains(&w) && (1..=LONGEST_SIDE).contains(&h),
        "invalid raster"
    );
    // Composite over opaque paper so GIF's 1-bit transparency never leaves jagged fringes.
    let mut opaque = page.clone();
    if opaque.background_color().is_none_or(|c| c[3] != 255) {
        let paper = if options.target == rosoom_core::picture::Background::Dark {
            "#1b1e25"
        } else {
            "#ffffff"
        };
        opaque.background = Some(paper.to_owned());
    }
    let render_frame = |p: &DiagramPage| -> Result<Vec<u8>> {
        let ready = Ready::new(p, options, view, w, h)?;
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        ready.write_rows(p, options, (w, h), text, &mut pixels)?;
        Ok(pixels)
    };
    let one_pixels = u64::from(w) * u64::from(h);
    if opaque.has_flow_animation() {
        ensure!(
            one_pixels * (FLOW_FRAMES as u64) <= MAX_GIF_TOTAL_PIXELS,
            "animated GIF exceeds pixel budget"
        );
        let period = opaque.flow_period_ms();
        let delay_ms = (period / FLOW_FRAMES as f32).round().clamp(20.0, 1000.0) as u32;
        let mut frames = Vec::with_capacity(FLOW_FRAMES);
        for k in 0..FLOW_FRAMES {
            let phased = opaque.with_flow_phase(period * (k as f32) / (FLOW_FRAMES as f32));
            frames.push(render_frame(&phased)?);
        }
        return rosoom_core::picture::encode_gif(&frames, (w, h), delay_ms);
    }
    let rtl = opaque.is_rtl_flow();
    let (src, steps) = opaque.presentation_steps(rtl);
    if matches!(
        src,
        rosoom_core::edit::StepSource::Explicit | rosoom_core::edit::StepSource::Layers
    ) && steps.len() > 1
        && steps.len() <= 24
        && one_pixels * (steps.len() as u64) <= MAX_GIF_TOTAL_PIXELS
    {
        let mut frames = Vec::with_capacity(steps.len());
        for idx in 0..steps.len() {
            frames.push(render_frame(&opaque.at_step(idx, rtl))?);
        }
        return rosoom_core::picture::encode_gif(&frames, (w, h), 800);
    }
    let single = render_frame(&opaque)?;
    rosoom_core::picture::encode_gif(&[single], (w, h), 500)
}
#[cfg(all(test, feature = "bundled-fonts"))]
mod tests {
    use super::*;
    use rosoom_core::{edit::DiagramSession, write::*};
    /// Every letter of an Arabic label is an element of its own there.
    #[test]
    fn a_large_arabic_diagram_is_an_editable_svg_too() -> Result<()> {
        let mut session = DiagramSession::new_blank(5000., 4000.)?;
        for i in 0..2000 {
            let (x, y) = ((i % 50) as f32 * 98. + 10., (i / 50) as f32 * 98. + 10.);
            let kind = rosoom_core::edit::NodeKind::Rectangle;
            let label = format!("طلب رقم {i}");
            session.add_node(0, kind, Box2::new(x, y, 70., 50.), &label)?;
        }
        let svg = editable_svg(&session, 0)?;
        let again = DiagramSession::from_drawio(svg.as_bytes())?;
        assert_eq!(again.pages()[0].nodes.len(), 2000);
        Ok(())
    }

    #[test]
    fn an_editable_svg_holds_every_page() -> Result<()> {
        let mut session = DiagramSession::new_blank(240., 120.)?;
        for (page, label) in ["أولى", "<b>\"two\"</b>"].into_iter().enumerate() {
            let kind = rosoom_core::edit::NodeKind::Ellipse;
            session.add_node(page, kind, Box2::new(10., 10., 200., 60.), label)?;
            if page == 0 {
                session.add_page("two", 100., 80.)?;
            }
        }
        for page in 0..2 {
            let svg = editable_svg(&session, page)?;
            assert_eq!(svg, editable_svg(&session, page)?);
            let again = DiagramSession::from_drawio(svg.as_bytes())?;
            assert_eq!(again.pages().len(), 2);
            assert_eq!(again.pages()[1].nodes[0].label, "<b>\"two\"</b>");
            assert!(!svg.contains("<b>"));
        }
        assert!(editable_svg(&session, 2).is_err());
        // A page with nothing on it is still a picture.
        let empty = DiagramSession::new_blank(240., 120.)?;
        assert!(DiagramSession::from_drawio(editable_svg(&empty, 0)?.as_bytes()).is_ok());
        Ok(())
    }

    #[test]
    fn editable_png_and_portable_svg() -> Result<()> {
        let mut session = DiagramSession::new_blank(240., 120.)?;
        session.add_node(
            0,
            rosoom_core::edit::NodeKind::TextBox,
            Box2::new(10., 10., 200., 60.),
            "مرحبا %20",
        )?;
        session.add_page("two", 100., 80.)?;
        let xml = write_drawio(&session)?;
        let xml = xml[xml.find("<mxfile").unwrap()..].trim();
        let page = &session.pages()[0];
        let view = page.picture_bounds();
        let png = png_with_diagram(
            page,
            Default::default(),
            view,
            (240, 120),
            &LocalText,
            Some(xml),
        )?;
        let reader = png::Decoder::new(std::io::Cursor::new(&png)).read_info()?;
        let text = &reader.info().uncompressed_latin1_text[0];
        assert_eq!(text.keyword, "mxfile");
        assert!(text.text.starts_with("%3Cmxfile"));
        let svg = portable_svg(
            page,
            view,
            Default::default(),
            (240, 120),
            &LocalText,
            Some(xml),
        )?;
        assert!(svg.contains("content=\"&lt;mxfile"));
        let doc = roxmltree::Document::parse(&svg)?;
        assert_eq!(doc.root_element().attribute("content"), Some(xml));
        assert!(doc.descendants().any(|n| n.has_tag_name("path")
            && n.ancestors().any(|g| {
                g.attribute("clip-path")
                    .is_some_and(|v| v.starts_with("url(#glyph"))
            })));
        assert!(!svg.contains("<text "));
        for bytes in [png.as_slice(), svg.as_bytes()] {
            let mut reopened = DiagramSession::from_drawio(bytes)?;
            assert_eq!(reopened.pages().len(), 2);
            let node = &reopened.pages()[0].nodes[0];
            assert_eq!(node.label, "مرحبا %20");
            reopened.set_node_label(0, node.id, "edited", None)?;
            assert!(write_drawio(&reopened)?.contains("edited"));
        }
        Ok(())
    }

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
