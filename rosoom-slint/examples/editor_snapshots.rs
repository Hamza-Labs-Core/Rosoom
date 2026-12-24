// SPDX-License-Identifier: MPL-2.0
//! Capture the editor in Arabic and English, light and dark, with the
//! software renderer and without opening a window.
//! Optional arguments: `[width height [output-folder]]`, 1360×840 in the
//! working directory by default.
use anyhow::{Context, Result};
use rosoom_slint::{Gesture, editor};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::{ComponentHandle, Rgb8Pixel};
use std::rc::Rc;

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let width: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(1360);
    let height: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(840);
    let folder = std::path::PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&folder)?;

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone())))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    window.set_size(slint::PhysicalSize::new(width, height));
    let ui = editor(Some(std::path::Path::new("docs/example.drawio")))?;
    ui.show()?;
    ui.invoke_pointer(Gesture::Down, 510., 200., false);
    ui.invoke_pointer(Gesture::Up, 510., 200., false);
    for (name, rtl, dark) in [
        ("light", true, false),
        ("dark", true, true),
        ("english", false, false),
        ("english-dark", false, true),
    ] {
        if ui.get_rtl() != rtl {
            ui.invoke_toggle_language();
        }
        if ui.get_dark() != dark {
            ui.invoke_toggle_theme();
        }
        slint::platform::update_timers_and_animations();
        let mut pixels = vec![Rgb8Pixel::default(); (width * height) as usize];
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width as usize);
        });
        let rgba: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b, 255]).collect();
        let size = rosoom_render::sk::IntSize::from_wh(width, height).context("empty size")?;
        rosoom_render::sk::Pixmap::from_vec(rgba, size)
            .context("RGBA pixels")?
            .save_png(folder.join(format!("editor-{name}.png")))?;
    }
    Ok(())
}
