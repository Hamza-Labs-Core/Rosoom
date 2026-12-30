// SPDX-License-Identifier: MPL-2.0
// A GUI program on Windows: starting it from the Start menu opens no console
// window. `console` keeps the errors from being lost.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod hub;
use anyhow::{Context, Result};
use maktab_kit::{
    console, settings,
    shared::{Choices, Theme},
    update::reopen,
};
use rosoom_slint::formats;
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
            "Unable to determine Rosoom installation folder; refusing output to {}",
            output.display()
        );
    };
    if rosoom_slint::update::path_is_inside_dir(output, dir) {
        anyhow::bail!(
            "Refusing to write inside the Rosoom installation folder: {}",
            output.display()
        );
    }
    if std::fs::symlink_metadata(output).is_ok() {
        anyhow::bail!("Refusing to overwrite existing file: {}", output.display());
    }
    Ok(())
}

fn write_snapshot_png(png_bytes: &[u8], output: &Path, install_dir: Option<&Path>) -> Result<()> {
    validate_snapshot_output(output, install_dir)?;
    rosoom_core::write::create_atomic(png_bytes, output)
}

fn snapshot_outcome(outcome: Option<Result<(), String>>) -> Result<()> {
    match outcome {
        Some(Ok(())) => Ok(()),
        Some(Err(err)) => anyhow::bail!("{err}"),
        None => anyhow::bail!("snapshot canceled before output was written"),
    }
}

fn schedule_snapshot(
    ui: &rosoom_slint::EditorWindow,
    output: PathBuf,
    install_dir: Option<PathBuf>,
    delay: std::time::Duration,
    outcome_slot: Rc<RefCell<Option<Result<(), String>>>>,
) {
    let weak = ui.as_weak();
    slint::Timer::single_shot(delay, move || {
        if let Some(ui) = weak.upgrade() {
            let result = (|| -> Result<()> {
                rosoom_slint::finish_painting(&ui);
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
    let args = std::env::args_os();
    if args.len() == 2
        && let Some(mode) = rosoom_core::hub::Mode::from_args(&args.collect::<Vec<_>>())
    {
        if !rosoom_core::hub::parent::authenticated() {
            tracing::info!(name:"ipc.result", accepted=false, "ipc.result");
            return ExitCode::FAILURE;
        }
        let kept = maktab_kit::recovery::folder("Rosoom");
        let Some(state) = kept.as_deref().and_then(Path::parent) else {
            return ExitCode::FAILURE;
        };
        return hub::run(mode, state, &mut hub::SignedOut);
    }
    console::attach();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("the app ended with an error");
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

#[cfg(test)]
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
    /// Write the diagram of the file in the format of the output.
    Convert {
        file: PathBuf,
        output: PathBuf,
    },
}

fn start(args: impl Iterator<Item = std::ffi::OsString>) -> Start {
    let mut args = args.peekable();
    let edit = args.next_if(|a| a == "edit" || a == "--edit").is_some();
    let file = args.next().map(PathBuf::from);
    match (file, args.next()) {
        (Some(file), Some(output)) if !edit && formats::converts_to(Path::new(&output)) => {
            Start::Convert {
                file,
                output: output.into(),
            }
        }
        (Some(file), Some(output)) if !edit => Start::Snapshot {
            file,
            output: output.into(),
            dark: args.next().is_some(),
        },
        (file, _) => Start::Edit(file),
    }
}

/// The window, with the file if there is one. A drawing the editor cannot take
/// is shown in it, view only.
fn open(file: Option<&Path>) -> Result<rosoom_slint::EditorWindow> {
    rosoom_slint::editor(file).with_context(|| match file {
        Some(file) => format!("Unable to open {} / تعذّر فتح الملف", file.display()),
        None => "Unable to open Rosoom / تعذّر فتح رسوم".into(),
    })
}

/// Draw the window with a file in it to a picture, and close it. Dark or light
/// is what the command says, for this picture only.
fn snapshot(file: &Path, output: PathBuf, dark: bool) -> Result<()> {
    let install_dir = maktab_kit::update::default_install_dir("Rosoom").ok();
    validate_snapshot_output(&output, install_dir.as_deref())?;
    settings::for_this_run(Choices {
        theme: Some(if dark { Theme::Dark } else { Theme::Light }),
        ..Choices::default()
    });
    let ui = open(Some(file))?;
    let outcome = Rc::new(RefCell::new(None));
    let delay = std::time::Duration::from_millis(700);
    schedule_snapshot(&ui, output, install_dir, delay, outcome.clone());
    ui.run()?;
    snapshot_outcome(outcome.take())
}

/// Write a diagram in another format, without a window. What Rosoom does not
/// know in the file is not in the new one, and the terminal says so.
fn convert(file: &Path, output: &Path) -> Result<()> {
    let install_dir = maktab_kit::update::default_install_dir("Rosoom").ok();
    validate_snapshot_output(output, install_dir.as_deref())?;
    let left_out = formats::convert(file, output)
        .with_context(|| format!("Unable to convert {} / تعذّر تحويل الملف", file.display()))?;
    if left_out > 0 {
        eprintln!(
            "Some parts that Rosoom does not know are not in the new file. / بعض الأجزاء التي لا يعرفها رسوم ليست في الملف الجديد."
        );
    }
    Ok(())
}

/// The log is next to the folder of the unsaved work.
fn start_log() {
    let kept = maktab_kit::recovery::folder("Rosoom");
    if let Some(folder) = kept.as_deref().and_then(Path::parent) {
        rosoom_slint::log_file::start(&folder.join("logs"));
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--kubernetes-license") {
        println!(
            "Kubernetes resource icons (kubernetes/community)\n{}",
            include_str!("../../../../assets/kubernetes/LICENSE")
        );
        return Ok(());
    }
    start_log();
    rosoom_slint::start_settings();
    // Only a start without arguments brings back what an update closed.
    let (window, failed) = reopen::plain_start(&args, rosoom_slint::update::default_update_config);
    match start(args.into_iter()) {
        Start::Edit(file) => {
            rosoom_slint::keep_unsaved_work_in(maktab_kit::recovery::folder("Rosoom"));
            let ui = match file {
                None => rosoom_slint::update::start_window(window, failed)
                    .context("Unable to open Rosoom / تعذّر فتح رسوم")?,
                file => open(file.as_deref())?,
            };
            ui.set_app_menu(cfg!(target_os = "macos"));
            rosoom_slint::leaving::hear_the_end(&ui);
            // The window outlives the terminal the app was started from. A
            // snapshot is a command of the terminal, and stays with it.
            console::detach();
            let run = ui.run();
            rosoom_slint::keep_last_copy(&ui);
            run?;
            Ok(())
        }
        Start::Snapshot { file, output, dark } => snapshot(&file, output, dark),
        Start::Convert { file, output } => convert(&file, &output),
    }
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
        assert_eq!(
            start(&["a.odg", "b.mmd"]),
            Start::Convert {
                file: "a.odg".into(),
                output: "b.mmd".into()
            }
        );

        i_slint_backend_testing::init_no_event_loop();
        let ui = open(None).unwrap();
        assert!(!ui.get_view_only() && ui.get_doc_name().is_empty());
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/example.drawio");
        let ui = open(Some(&example)).unwrap();
        assert!(!ui.get_view_only());
        assert_eq!(ui.get_doc_name(), "example.drawio");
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

    /// `rosoom FILE OUT.png [dark]` draws the window, for a file that can be
    /// edited and for one that is view only.
    #[test]
    fn a_snapshot_shows_the_window_with_the_file() {
        use i_slint_backend_testing::{TestingBackend, TestingBackendOptions};
        let backend = TestingBackend::new(TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        });
        slint::platform::set_platform(Box::new(backend)).unwrap();
        let base = std::env::temp_dir().join(format!("rosoom-snap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let svg = base.join("shape.svg");
        let drawing = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200"><rect width="300" height="200" fill="#0891b2"/></svg>"##;
        std::fs::write(&svg, drawing).unwrap();
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/example.drawio");
        let mut pictures = vec![];
        for (file, view_only) in [(&example, false), (&svg, true)] {
            let ui = open(Some(file)).unwrap();
            assert_eq!(ui.get_view_only(), view_only);
            let output = base.join(format!("{view_only}.png"));
            let outcome = Rc::new(RefCell::new(None));
            let delay = std::time::Duration::from_millis(700);
            let install = Some(base.join("install"));
            schedule_snapshot(&ui, output.clone(), install, delay, outcome.clone());
            ui.show().unwrap();
            i_slint_backend_testing::mock_elapsed_time(delay);
            snapshot_outcome(outcome.take()).unwrap();
            assert!(!ui.window().is_visible());
            let picture = rosoom_render::sk::Pixmap::load_png(&output).unwrap();
            assert!(picture.width() >= 1024);
            pictures.push(picture);
        }
        let teal = |p: &rosoom_render::sk::Pixmap| {
            let is = |c: &&_| {
                let c: &rosoom_render::sk::PremultipliedColorU8 = c;
                (c.red(), c.green(), c.blue()) == (8, 145, 178)
            };
            p.pixels().iter().filter(is).count()
        };
        assert!(teal(&pictures[1]) > 10_000 && teal(&pictures[0]) == 0);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn snapshot_cancellation_before_publication_returns_error() {
        // 1. Direct outcome contract: no outcome is an error; Some(Ok(())) succeeds.
        let err = snapshot_outcome(None).expect_err("closing before snapshot output must fail");
        assert!(
            err.to_string()
                .contains("snapshot canceled before output was written"),
            "unexpected error: {err}"
        );
        assert!(snapshot_outcome(Some(Err("encode failed".into()))).is_err());
        assert!(snapshot_outcome(Some(Ok(()))).is_ok());

        // 2. The window closed before the 700ms snapshot timer fires.
        i_slint_backend_testing::init_no_event_loop();
        let base =
            std::env::temp_dir().join(format!("rosoom-cli-snap-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let install = base.join("install");
        let outside = base.join("outside");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let output = outside.join("cancelled.png");

        let ui = open(None).unwrap();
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
        let res = snapshot_outcome(outcome_slot.borrow_mut().take());
        let err = res.expect_err("cancelled snapshot must return Err (non-zero exit)");
        assert!(
            err.to_string()
                .contains("snapshot canceled before output was written"),
            "unexpected cancellation error: {err}"
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
