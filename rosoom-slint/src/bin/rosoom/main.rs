// SPDX-License-Identifier: MPL-2.0
// A GUI program on Windows: starting it from the Start menu opens no console
// window. `console` keeps the errors from being lost.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
use anyhow::{Context, Result};
use maktab_kit::console;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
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

fn finalize_snapshot_outcome(
    snapshot_requested: bool,
    outcome: Option<Result<(), String>>,
) -> Result<()> {
    if !snapshot_requested {
        return Ok(());
    }
    match outcome {
        Some(Ok(())) => Ok(()),
        Some(Err(err)) => anyhow::bail!("{err}"),
        None => anyhow::bail!("snapshot cancelled before output was written"),
    }
}

fn schedule_snapshot(
    ui: &rosoom_slint::ViewerWindow,
    output: PathBuf,
    install_dir: Option<PathBuf>,
    delay: std::time::Duration,
    outcome_slot: Rc<RefCell<Option<Result<(), String>>>>,
) {
    let weak = ui.as_weak();
    slint::Timer::single_shot(delay, move || {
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
            *outcome_slot.borrow_mut() = Some(result.map_err(|err| format!("{err:#}")));
            let _ = ui.hide();
        }
    });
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

#[cfg(test)]
#[test]
fn document_read_limit() {
    let path = std::env::temp_dir().join(format!(
        "rosoom-size-{}-{}.drawio",
        std::process::id(),
        line!()
    ));
    let f = std::fs::File::create_new(&path).unwrap();
    let size = rosoom_core::MAX_DOCUMENT_BYTES as u64;
    f.set_len(size - 1).unwrap();
    assert_eq!(read_file(&path).unwrap().len() as u64, size - 1);
    f.set_len(size + 1).unwrap();
    let err = read_file(&path).unwrap_err();
    assert_eq!(err.to_string(), rosoom_core::FILE_TOO_LARGE);
    assert_eq!(f.metadata().unwrap().len(), size + 1);
    drop(f);
    std::fs::remove_file(path).unwrap();
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    rosoom_core::read_document(path)
}

/// What a start of the app asks for. The shortcut passes no argument, and a
/// file opened from the desktop passes its path alone: both are for editing.
#[derive(Debug, PartialEq)]
enum Start {
    Edit(Option<PathBuf>),
    Snapshot {
        file: PathBuf,
        output: PathBuf,
        dark: bool,
    },
}

fn start(args: impl Iterator<Item = std::ffi::OsString>) -> Start {
    let mut args = args.peekable();
    let edit = args.next_if(|a| a == "edit" || a == "--edit").is_some();
    let file = args.next().map(PathBuf::from);
    match (file, args.next()) {
        (Some(file), Some(output)) if !edit => Start::Snapshot {
            file,
            output: output.into(),
            dark: args.next().is_some(),
        },
        (file, _) => Start::Edit(file),
    }
}

/// The window a document is opened in.
enum Opened {
    Editor(rosoom_slint::EditorWindow),
    /// Only for a drawing the editor cannot take, with the reason shown.
    Viewer(rosoom_slint::ViewerWindow),
}

impl Opened {
    fn run(self) -> Result<()> {
        // The window outlives the terminal the app was started from.
        console::detach();
        match self {
            Self::Editor(ui) => ui.run()?,
            Self::Viewer(ui) => ui.run()?,
        }
        Ok(())
    }
}

fn open(file: Option<&Path>) -> Result<Opened> {
    let error = match rosoom_slint::editor(file) {
        Ok(ui) => return Ok(Opened::Editor(ui)),
        Err(error) => error,
    };
    let file = file.context("Unable to open Rosoom / تعذّر فتح رسوم")?;
    let named = || format!("Unable to open {} / تعذّر فتح الملف", file.display());
    // A drawing the editor cannot take is still shown.
    let Ok(doc) = read_file(file).and_then(|bytes| rosoom_core::parse(&bytes)) else {
        return Err(error).with_context(named);
    };
    tracing::warn!(%error, "the editor cannot take this drawing; showing it");
    let ui = rosoom_slint::viewer_with_path(doc, Some(file.to_path_buf()))?;
    ui.set_status(
        if ui.get_rtl() {
            "للعرض فقط: يحتوي هذا المخطط على أجزاء لا يستطيع رسوم تحريرها."
        } else {
            "View only: this diagram has parts Rosoom cannot edit."
        }
        .into(),
    );
    Ok(Opened::Viewer(ui))
}

fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().is_some_and(|a| a == "--kubernetes-license") {
        println!(
            "Kubernetes resource icons (kubernetes/community)\n{}",
            include_str!("../../../../assets/kubernetes/LICENSE")
        );
        return Ok(());
    }
    let (file, picture, snapshot_dark) = match start(args) {
        Start::Edit(file) => return open(file.as_deref())?.run(),
        Start::Snapshot { file, output, dark } => (file, Some(output), dark),
    };
    let named = || format!("Unable to open {}", file.display());
    let bytes = read_file(&file).with_context(named)?;
    let opened_file = Some(file.clone());
    let doc = rosoom_core::parse(&bytes)?;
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
    let snapshot_requested = picture.is_some();
    let snapshot_outcome: Rc<RefCell<Option<Result<(), String>>>> = Rc::new(RefCell::new(None));
    if let Some(output) = picture {
        ui.set_dark(snapshot_dark);
        schedule_snapshot(
            &ui,
            output,
            install_dir,
            std::time::Duration::from_millis(700),
            snapshot_outcome.clone(),
        );
    }
    ui.run()?;
    finalize_snapshot_outcome(snapshot_requested, snapshot_outcome.borrow_mut().take())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortcut_and_an_opened_file_start_the_editor() {
        let start = |args: &[&str]| start(args.iter().map(std::ffi::OsString::from));
        // What the shortcut, the desktop and a restart after an update pass.
        assert_eq!(start(&[]), Start::Edit(None));
        assert_eq!(start(&["a.drawio"]), Start::Edit(Some("a.drawio".into())));
        assert_eq!(start(&["edit"]), Start::Edit(None));
        assert_eq!(
            start(&["--edit", "a.drawio"]),
            Start::Edit(Some("a.drawio".into()))
        );
        assert_eq!(
            start(&["a.drawio", "b.png", "dark"]),
            Start::Snapshot {
                file: "a.drawio".into(),
                output: "b.png".into(),
                dark: true
            }
        );

        i_slint_backend_testing::init_no_event_loop();
        assert!(matches!(open(None).unwrap(), Opened::Editor(_)));
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/example.drawio");
        assert!(matches!(open(Some(&example)).unwrap(), Opened::Editor(_)));
    }

    /// Every diagram of the repository that can be shown opens in the editor.
    #[test]
    fn diagrams_that_can_be_shown_can_be_edited() {
        fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                let name = entry.file_name();
                if path.is_dir() {
                    if name != "target" && name != ".git" {
                        walk(&path, found)
                    }
                } else if path.extension().is_some_and(|e| e == "drawio") {
                    found.push(path)
                }
            }
        }
        let mut found = vec![];
        walk(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join(".."),
            &mut found,
        );
        let shown = found.iter().filter_map(|p| Some((p, read_file(p).ok()?)));
        let shown: Vec<_> = shown
            .filter(|(_, b)| rosoom_core::parse(b).is_ok())
            .collect();
        assert!(!shown.is_empty());
        let refused: Vec<_> = shown
            .iter()
            .filter_map(|(p, b)| {
                let error = rosoom_core::edit::DiagramSession::from_drawio(b).err()?;
                Some(format!("{}: {error:#}", p.display()))
            })
            .collect();
        println!("{} shown, {} view only", shown.len(), refused.len());
        assert!(refused.is_empty(), "{refused:#?}");
    }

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

    #[test]
    fn snapshot_cancellation_before_publication_returns_error() {
        // 1. Direct outcome contract: None when requested is an error; Some(Ok(())) succeeds.
        let err = finalize_snapshot_outcome(true, None)
            .expect_err("closing before snapshot output must fail");
        assert!(
            err.to_string()
                .contains("snapshot cancelled before output was written"),
            "unexpected error: {err}"
        );
        assert!(finalize_snapshot_outcome(true, Some(Err("encode failed".into()))).is_err());
        assert!(finalize_snapshot_outcome(true, Some(Ok(()))).is_ok());
        assert!(finalize_snapshot_outcome(false, None).is_ok());

        // 2. End-to-end ViewerWindow closed before the 700ms snapshot timer fires.
        i_slint_backend_testing::init_no_event_loop();
        let base =
            std::env::temp_dir().join(format!("rosoom-cli-snap-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let install = base.join("install");
        let outside = base.join("outside");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let output = outside.join("cancelled.png");

        let doc = rosoom_core::parse(include_bytes!("../../../../docs/example.drawio")).unwrap();
        let ui = rosoom_slint::viewer_with_path(doc, None).unwrap();
        let outcome_slot: Rc<RefCell<Option<Result<(), String>>>> = Rc::new(RefCell::new(None));
        schedule_snapshot(
            &ui,
            output.clone(),
            Some(install),
            std::time::Duration::from_millis(700),
            outcome_slot.clone(),
        );
        ui.show().unwrap();
        // Close window immediately before the 700ms snapshot timer can publish the PNG.
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::CloseRequested);
        let _ = ui.hide();
        let _ = slint::quit_event_loop();

        assert!(
            !output.exists(),
            "cancelled snapshot must not leave output file"
        );
        let res = finalize_snapshot_outcome(true, outcome_slot.borrow_mut().take());
        let err = res.expect_err("cancelled snapshot must return Err (non-zero exit)");
        assert!(
            err.to_string()
                .contains("snapshot cancelled before output was written"),
            "unexpected cancellation error: {err}"
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
