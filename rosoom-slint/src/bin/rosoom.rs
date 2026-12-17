// SPDX-License-Identifier: MPL-2.0
use anyhow::Result;
use slint::ComponentHandle;
use std::io::Read;
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mut args = args.peekable();
    if args.peek().is_some_and(|a| a == "edit" || a == "--edit") {
        args.next();
        let input = args.next().map(std::path::PathBuf::from);
        let ui = rosoom_slint::editor(input.as_deref()).map_err(|_| {
            anyhow::anyhow!("Unable to open editable diagram / تعذر فتح الرسم للتحرير")
        })?;
        ui.run()?;
        return Ok(());
    }
    let mut bytes = vec![];
    if let Some(file) = args.next() {
        std::fs::File::open(file)?
            .take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
    } else {
        bytes.extend_from_slice(include_bytes!("../../../docs/example.drawio"))
    }
    let doc = rosoom_core::parse(&bytes)?;
    let ui = rosoom_slint::viewer(doc)?;
    let weak = ui.as_weak();
    ui.on_link(move |url| {
        if let Some(ui) = weak.upgrade() {
            ui.set_status(url)
        }
    });
    if let Some(output) = args.next() {
        ui.set_dark(args.next().is_some());
        let weak = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(700), move || {
            if let Some(ui) = weak.upgrade() {
                let result = (|| -> Result<()> {
                    let snap = ui.window().take_snapshot()?;
                    let size = rosoom_render::sk::IntSize::from_wh(snap.width(), snap.height())
                        .ok_or_else(|| anyhow::anyhow!("empty snapshot"))?;
                    let pix = rosoom_render::sk::Pixmap::from_vec(snap.as_bytes().to_vec(), size)
                        .ok_or_else(|| anyhow::anyhow!("snapshot"))?;
                    pix.save_png(output)?;
                    Ok(())
                })();
                if let Err(err) = result {
                    eprintln!("{err}")
                }
                let _ = ui.hide();
            }
        });
    }
    ui.run()?;
    Ok(())
}
