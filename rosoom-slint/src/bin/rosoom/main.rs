// SPDX-License-Identifier: MPL-2.0
// A GUI program on Windows: starting it from the Start menu opens no console
// window. `console` keeps the errors from being lost.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
use anyhow::{Context, Result};
use maktab_kit::console;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    io::Read,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
};

/// The name of the app, for the title of a message box.
const APP: &str = "Rosoom · رسوم";

fn validate_snapshot_output(output: &Path, install_dir: Option<&Path>) -> Result<()> {
    let Some(dir) = install_dir else {
        anyhow::bail!(
            "Unable to determine Rosoom installation folder; refusing snapshot output to {}",
            output.display()
        );
    };
    if rosoom_slint::update::path_is_inside_dir(output, dir) {
        anyhow::bail!(
            "Refusing to write snapshot inside the Rosoom installation folder: {}",
            output.display()
        );
    }
    if std::fs::symlink_metadata(output).is_ok() {
        anyhow::bail!(
            "Refusing to overwrite existing snapshot file: {}",
            output.display()
        );
    }
    Ok(())
}

fn write_snapshot_png(png_bytes: &[u8], output: &Path, install_dir: Option<&Path>) -> Result<()> {
    validate_snapshot_output(output, install_dir)?;
    rosoom_core::write::create_atomic(png_bytes, output)
}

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
        let input = args.next().map(PathBuf::from);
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
        let file = PathBuf::from(file);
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
    let picture = args.next().map(PathBuf::from);
    let snapshot_dark = args.next().is_some();
    let install_dir = maktab_kit::update::default_install_dir("Rosoom").ok();
    if let Some(output) = picture.as_deref() {
        validate_snapshot_output(output, install_dir.as_deref())?;
    }
    let ui = rosoom_slint::viewer_with_path(doc, opened_file)?;
    let weak = ui.as_weak();
    ui.on_link(move |url| {
        if let Some(ui) = weak.upgrade() {
            ui.set_status(url)
        }
    });
    if picture.is_none() {
        // The window outlives the terminal the app was started from. A
        // snapshot is a command of the terminal, and stays with it.
        console::detach();
    }
    let snapshot_error: Rc<RefCell<Option<anyhow::Error>>> = Rc::new(RefCell::new(None));
    if let Some(output) = picture {
        ui.set_dark(snapshot_dark);
        let weak = ui.as_weak();
        let err_slot = snapshot_error.clone();
        slint::Timer::single_shot(std::time::Duration::from_millis(700), move || {
            if let Some(ui) = weak.upgrade() {
                let result = (|| -> Result<()> {
                    let snap = ui.window().take_snapshot()?;
                    let size = rosoom_render::sk::IntSize::from_wh(snap.width(), snap.height())
                        .ok_or_else(|| anyhow::anyhow!("empty snapshot"))?;
                    let pix = rosoom_render::sk::Pixmap::from_vec(snap.as_bytes().to_vec(), size)
                        .ok_or_else(|| anyhow::anyhow!("snapshot"))?;
                    let png = pix.encode_png()?;
                    write_snapshot_png(&png, &output, install_dir.as_deref())?;
                    Ok(())
                })();
                if let Err(err) = result {
                    *err_slot.borrow_mut() = Some(err);
                }
                let _ = ui.hide();
            }
        });
    }
    ui.run()?;
    if let Some(err) = snapshot_error.borrow_mut().take() {
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_output_rejects_install_dir_and_existing_files() {
        let base = std::env::temp_dir().join(format!("rosoom-cli-snap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let install = base.join("install");
        let outside = base.join("outside");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        // Missing install dir fails closed.
        let safe_new = outside.join("fresh.png");
        assert!(validate_snapshot_output(&safe_new, None).is_err());

        // Inside install dir (direct and via `..`) is rejected.
        let inside = install.join("snap.png");
        assert!(write_snapshot_png(b"png", &inside, Some(&install)).is_err());
        assert!(!inside.exists());

        let traversal = outside.join("..").join("install").join("escape.png");
        assert!(write_snapshot_png(b"png", &traversal, Some(&install)).is_err());
        assert!(!install.join("escape.png").exists());

        // Fresh path outside install dir succeeds atomically.
        write_snapshot_png(b"png-bytes", &safe_new, Some(&install)).unwrap();
        assert_eq!(std::fs::read(&safe_new).unwrap(), b"png-bytes");

        // Existing path outside install dir is NOT overwritten.
        assert!(write_snapshot_png(b"clobber", &safe_new, Some(&install)).is_err());
        assert_eq!(std::fs::read(&safe_new).unwrap(), b"png-bytes");

        let _ = std::fs::remove_dir_all(&base);
    }
}
