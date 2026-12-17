// SPDX-License-Identifier: MPL-2.0
//! Capture both shell directions with the real software renderer for CI review.
use anyhow::{Context, Result};
use rosoom_slint::{Gesture, editor};
use slint::ComponentHandle;

fn main() -> Result<()> {
    let ui = editor(Some(std::path::Path::new("docs/example.drawio")))?;
    ui.show()?;
    ui.window().set_size(slint::LogicalSize::new(1360., 840.));
    ui.invoke_pointer(Gesture::Down, 510., 200., false);
    ui.invoke_pointer(Gesture::Up, 510., 200., false);
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(500), move || {
        let ui = weak.unwrap();
        for (name, rtl, dark) in [
            ("light", true, false),
            ("dark", true, true),
            ("english", false, false),
        ] {
            ui.set_rtl(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let snap = ui.window().take_snapshot().expect("capture editor");
            let size = rosoom_render::sk::IntSize::from_wh(snap.width(), snap.height())
                .expect("nonempty snapshot");
            rosoom_render::sk::Pixmap::from_vec(snap.as_bytes().to_vec(), size)
                .expect("RGBA pixels")
                .save_png(format!("editor-{name}.png"))
                .expect("save snapshot");
        }
        ui.hide().unwrap();
    });
    ui.run().context("editor snapshot window")
}
