// SPDX-License-Identifier: MPL-2.0
//! Language, theme and white pages are one choice for all Maktab apps, and the
//! first update from a version that kept them to itself hands them over.
use i_slint_backend_testing::init_no_event_loop;
use maktab_kit::{
    settings,
    shared::{Choices, Language, Store, Theme},
};
use rosoom_slint::{
    EditorWindow, HelpWindow, MaktabHelp, MaktabSettings, SettingsWindow, editor,
    update::start_window,
};
use slint::{ComponentHandle, SharedString, platform::Key, platform::WindowEvent};
use std::path::{Path, PathBuf};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rosoom-settings-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/example.drawio")
}

fn keys(ui: &EditorWindow, keys: &[SharedString]) {
    for text in keys.iter().cloned() {
        ui.window().dispatch_event(WindowEvent::KeyPressed { text });
    }
    for text in keys.iter().rev().cloned() {
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
}

const ENGLISH: Choices = Choices {
    language: Some(Language::English),
    theme: None,
    dark_page: None,
    dark_pages: None,
};

#[test]
fn a_choice_in_one_window_applies_in_all_and_is_kept() {
    init_no_event_loop();
    let dir = folder("kept");
    settings::start_in(Some(Store::at(&dir)), ENGLISH);
    settings::change(Choices {
        theme: Some(Theme::Light),
        ..Choices::default()
    });
    let (one, two) = (editor(None).unwrap(), editor(Some(&example())).unwrap());
    let look = |ui: &EditorWindow| (ui.get_dark(), ui.get_rtl(), ui.get_page_white());
    assert_eq!(look(&one), (false, false, false));

    one.invoke_toggle_theme();
    one.invoke_toggle_language();
    one.invoke_toggle_page_color();
    for ui in [&one, &two] {
        assert_eq!(look(ui), (true, true, true));
        assert!(!ui.get_page_dark());
        assert!(!ui.get_dirty(), "only the view changes");
    }
    // A window opened later starts with it.
    assert_eq!(look(&editor(None).unwrap()), (true, true, true));
    let kept = Store::at(&dir).read().unwrap();
    assert_eq!(kept.theme, Some(Theme::Dark));
    assert_eq!(kept.language, Some(Language::Arabic));
    assert_eq!(kept.dark_pages, Some(false));

    // Another Maktab app changes them.
    Store::at(&dir)
        .change(&Choices {
            theme: Some(Theme::Dark),
            dark_pages: Some(true),
            ..ENGLISH
        })
        .unwrap();
    settings::refresh();
    for ui in [&one, &two] {
        assert_eq!(look(ui), (true, false, false));
        assert!(ui.get_page_dark());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_change_of_look_keeps_the_selection_and_undo() {
    init_no_event_loop();
    let ui = editor(None).unwrap();
    ui.show().unwrap();
    ui.invoke_insert(0);
    assert!(ui.get_selection().node && ui.get_can_undo());
    ui.invoke_toggle_theme();
    ui.invoke_toggle_language();
    ui.invoke_toggle_page_color();
    assert!(ui.get_selection().node && ui.get_can_undo());
    assert_eq!(ui.get_nodes(), 1);
}

#[test]
fn keys_open_settings_and_help_and_help_asks_before_the_website() {
    init_no_event_loop();
    let ui = editor(None).unwrap();
    ui.show().unwrap();
    assert!(ui.global::<MaktabSettings>().get_ready());
    assert!(ui.global::<MaktabHelp>().get_ready());

    assert!(settings::window::<SettingsWindow>().is_none());
    keys(&ui, &[Key::Control.into(), ",".into()]);
    let window = settings::window::<SettingsWindow>().expect("Ctrl+, opens Settings");
    assert!(window.window().is_visible());
    // A choice there reaches the diagram's window.
    window.global::<MaktabSettings>().invoke_choose_language(2);
    window.global::<MaktabSettings>().invoke_choose_theme(2);
    assert!(!ui.get_rtl() && ui.get_dark() && ui.get_page_dark());
    window.global::<MaktabSettings>().invoke_choose_page(-1);
    assert!(ui.get_page_white());
    window.hide().unwrap();

    keys(&ui, &[Key::F1.into()]);
    let help = settings::window::<HelpWindow>().expect("F1 opens help");
    assert!(help.window().is_visible());
    let ask = || {
        help.global::<MaktabHelp>().invoke_online();
        ui.get_link_prompt()
    };
    let address = ask();
    assert!(
        address.starts_with("https://rosoom.hamzalabs.dev/"),
        "{address}"
    );
    // A question that is open already is not replaced.
    ui.set_link_prompt("".into());
    ui.set_dialog_open(true);
    assert_eq!(ask(), "");
}

/// What the versions before the shared settings wrote about their window:
/// page, zoom, position, then dark, Arabic and the white page.
const CHOSEN: &str = "0 1.5 0 0 true false true";
/// The same about a window nobody changed.
const UNTOUCHED: &str = "0 1.5 0 0 false true false";
/// From this version on. Nobody need have chosen what was on screen.
const SHARED: &str = "0 1.5 0 0 true false true shared-settings";

/// Start after an update with `chosen` in the shared settings and `view` from
/// the window that closed. Returns what the window shows, and what the
/// settings say then.
fn after_update(
    name: &str,
    chosen: Choices,
    file: PathBuf,
    view: &str,
) -> ((bool, bool, bool), Choices) {
    let (dir, view) = (folder(name), view.to_owned());
    // Settings are kept per thread, so each start of the app has its own.
    let start = {
        let dir = dir.clone();
        move || {
            init_no_event_loop();
            Store::at(&dir).change(&chosen).unwrap();
            settings::start_in(Some(Store::at(&dir)), Choices::default());
            let gone = !file.exists();
            let ui = start_window(Some((file, view)), false).unwrap();
            assert_eq!(ui.get_zoom(), 1.5);
            assert_eq!(!ui.get_error().is_empty(), gone);
            if gone {
                assert_eq!(
                    ui.get_error().starts_with("Could not reopen"),
                    !ui.get_rtl()
                );
            }
            let shown = (ui.get_dark(), ui.get_rtl(), ui.get_page_white());
            (shown, Store::at(&dir).read().unwrap())
        }
    };
    let seen = std::thread::spawn(start).join().unwrap();
    let _ = std::fs::remove_dir_all(dir);
    seen
}

#[test]
fn what_an_older_version_had_chosen_is_handed_over() {
    for (name, file) in [("file", example()), ("gone", "gone.drawio".into())] {
        let (shown, kept) = after_update(name, Choices::default(), file, CHOSEN);
        assert_eq!(shown, (true, false, true));
        assert_eq!(kept.theme, Some(Theme::Dark));
        assert_eq!(kept.language, Some(Language::English));
        assert_eq!(kept.dark_pages, Some(false));
    }
}

#[test]
fn the_defaults_of_an_older_version_and_the_look_of_a_newer_one_are_no_choice() {
    for (name, view) in [("untouched", UNTOUCHED), ("newer", SHARED)] {
        let (_, kept) = after_update(name, Choices::default(), example(), view);
        assert!(kept.is_empty(), "{name}: {kept:?}");
    }
}

#[test]
fn a_shared_choice_wins_over_an_older_version() {
    let light = Choices {
        theme: Some(Theme::Light),
        ..Choices::default()
    };
    let (shown, kept) = after_update("light", light, example(), CHOSEN);
    assert_eq!((shown.0, shown.1), (false, false));
    assert_eq!(kept.theme, Some(Theme::Light));
    assert_eq!(kept.language, Some(Language::English));
}
