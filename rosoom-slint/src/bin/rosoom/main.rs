// SPDX-License-Identifier: MPL-2.0
// A GUI program on Windows: starting it from the Start menu opens no console
// window. `console` keeps the errors from being lost.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
use anyhow::{Context, Result};
use maktab_kit::console;
use slint::ComponentHandle;
use std::{io::Read, process::ExitCode};

/// The name of the app, for the title of a message box.
const APP: &str = "Rosoom · رسوم";

fn main() -> ExitCode {
    console::attach();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            console::fail(APP, &format!("{error:#}"));
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().is_some_and(|a| a == "edit" || a == "--edit") {
        args.next();
        let input = args.next().map(std::path::PathBuf::from);
        let ui = rosoom_slint::editor(input.as_deref()).map_err(|_| {
            anyhow::anyhow!("Unable to open editable diagram / تعذر فتح الرسم للتحرير")
        })?;
        // The window outlives the terminal the app was started from.
        console::detach();
        ui.run()?;
        return Ok(());
    }
    let mut bytes = vec![];
    let opened_file = if let Some(file) = args.next() {
        let file = std::path::PathBuf::from(file);
        let named = || format!("Unable to open {}", file.display());
        std::fs::File::open(&file)
            .with_context(named)?
            .take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .with_context(named)?;
        Some(file)
    } else {
        bytes.extend_from_slice(include_bytes!("../../../../docs/example.drawio"));
        None
    };
    let doc = rosoom_core::parse(&bytes)?;
    let ui = rosoom_slint::viewer_for_file(doc, opened_file.as_deref())?;
    let weak = ui.as_weak();
    ui.on_link(move |url| {
        if let Some(ui) = weak.upgrade() {
            ui.set_status(url)
        }
    });
    let picture = args.next();
    if picture.is_none() {
        // The window outlives the terminal the app was started from. A
        // snapshot is a command of the terminal, and stays with it.
        console::detach();
    }
    if let Some(output) = picture {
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
