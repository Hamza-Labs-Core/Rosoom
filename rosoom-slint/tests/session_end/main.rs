// SPDX-License-Identifier: MPL-2.0
//! The computer shuts down while a diagram is open. With unsaved work the window asks and
//! stays, with none it holds nothing up. Real windows on Windows and macOS, with the messages
//! of the system.
mod system;

use rosoom_slint::{
    Command, EditorWindow, PrintState, editor, keep_unsaved_work_in, leaving::hear_the_end,
};
use slint::ComponentHandle;
use std::path::{Path, PathBuf};
use system::{end, has_copy, later, log};

/// The Kit takes only a folder with this name.
fn copies(folder: &Path) -> PathBuf {
    folder.join("recovery")
}

fn child(case: &str, folder: &Path) {
    // No display there. The signal needs none.
    #[cfg(target_os = "linux")]
    i_slint_backend_testing::init_integration_test_with_system_time();
    let copies = copies(folder);
    keep_unsaved_work_in(Some(copies.clone()));
    let ui = editor(None).unwrap();
    ui.set_rtl(false);
    // Something to work on, which is saved.
    ui.invoke_insert(0);
    let file = folder.join("plan.drawio");
    ui.invoke_write_file(file.to_string_lossy().as_ref().into(), false);
    // As the app does it.
    hear_the_end(&ui);
    ui.show().unwrap();
    ui.invoke_focus_editor();

    let (weak, case) = (ui.as_weak(), case.to_owned());
    later(3000, move || {
        let ui = weak.unwrap();
        assert!(!ui.get_dirty() && file.is_file(), "{}", ui.get_error());
        match case.as_str() {
            "changed" => ui.invoke_insert(0),
            // A width that no line can have.
            "refused" => {
                ui.invoke_command(Command::EditStyle);
                assert!(ui.get_style_open(), "{}", ui.get_error());
                let text = format!("{};strokeWidth=wide;", ui.get_style_text());
                ui.set_style_text(text.into());
            }
            // On its way to the printer, for as long as this program runs.
            "job" => {
                ui.global::<PrintState>().set_open(true);
                ui.global::<PrintState>().set_printing(true);
            }
            _ => {}
        }
        assert_eq!(ui.get_dirty(), case == "changed");
        log("ready");
        let weak = ui.as_weak();
        later(2500, move || see(&weak.unwrap(), &copies));
        let reason = if case == "job" {
            "being printed"
        } else {
            "unsaved changes"
        };
        end(ui.window(), reason);
    });
    slint::run_event_loop().unwrap();
    log("left");
}

/// What is on screen some time later, for a program that is still there.
fn see(ui: &EditorWindow, copies: &Path) {
    assert!(ui.window().is_visible());
    if ui.get_confirm_close() {
        assert!(has_copy(copies, "drawio"), "no recovery copy");
        log("asks");
        // Closed by the answer, the last window ends the loop.
        return ui.invoke_discard();
    }
    log(if ui.global::<PrintState>().get_asking() {
        "asks about the print job"
    } else if !ui.get_style_problem().is_empty() {
        "says what is wrong"
    } else {
        "goes on"
    });
    slint::quit_event_loop().unwrap();
}

fn main() {
    if let Some((case, folder)) = system::case() {
        return child(&case, &folder);
    }
    let cases: &[(&str, &[&str])] = if cfg!(windows) {
        &[
            ("clean", &["ready", "may end", "goes on", "left"]),
            ("changed", &["ready", "not yet", "asks", "left"]),
            (
                "refused",
                &["ready", "not yet", "says what is wrong", "left"],
            ),
            (
                "job",
                &["ready", "not yet", "asks about the print job", "left"],
            ),
        ]
    } else if cfg!(target_os = "macos") {
        // Without a question the system ends the program at once.
        &[
            ("clean", &["ready"]),
            ("changed", &["ready", "asks", "left"]),
            ("refused", &["ready", "says what is wrong", "left"]),
            ("job", &["ready", "asks about the print job", "left"]),
        ]
    } else {
        &[("clean", &["ready"]), ("changed", &["ready"])]
    };
    system::check(cases, |case, folder| {
        // On Linux the copy is all there is.
        if cfg!(target_os = "linux") {
            let copies = copies(folder);
            assert_eq!(has_copy(&copies, "drawio"), case == "changed", "{case}");
        }
    });
}
