// SPDX-License-Identifier: MPL-2.0
//! Language, theme and white pages are one choice for all Maktab apps, and the
//! first update from a version that kept them to itself hands them over.
use i_slint_backend_testing::{
    AccessibleRole, ElementHandle, init_no_event_loop, mock_elapsed_time,
};
use maktab_kit::{
    settings,
    shared::{Choices, DarkPage, Language, Store, Theme},
};
use rosoom_slint::{
    EditorWindow, Gesture, HelpWindow, MaktabHelp, MaktabSettings, SettingsWindow, editor,
    update::start_window,
};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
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

/// The page has the chosen color at once in every window. What is saved and
/// exported does not depend on it.
#[test]
fn the_dark_page_has_the_chosen_color_and_files_keep_theirs() {
    init_no_event_loop();
    let dir = folder("color");
    settings::start_in(Some(Store::at(&dir)), ENGLISH);
    settings::change(Choices {
        theme: Some(Theme::Light),
        ..Choices::default()
    });
    let (one, two) = (
        editor(Some(&example())).unwrap(),
        editor(Some(&example())).unwrap(),
    );
    for ui in [&one, &two] {
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.show().unwrap();
    }
    let pixels = |ui: &EditorWindow| {
        let mut bytes = Vec::new();
        for tile in ui.get_tiles().iter() {
            let art = tile.art.to_rgba8_premultiplied().unwrap();
            bytes.extend_from_slice(art.as_bytes());
        }
        bytes
    };
    let files = || {
        ["a.drawio", "a.png", "a.svg"].map(|name| {
            let file = dir.join(name);
            one.invoke_write_file(file.to_str().unwrap().into(), true);
            assert_eq!(one.get_error(), "", "{name}");
            let bytes = std::fs::read(&file).unwrap();
            std::fs::remove_file(&file).unwrap();
            bytes
        })
    };
    let real = files();
    let mut seen = vec![pixels(&one)];
    // The preview of another arrangement follows while it is open.
    two.invoke_open_design(false);
    let preview = || {
        assert!(two.get_design_open() && two.get_design_message().is_empty());
        let image = two.get_design_preview().to_rgba8_premultiplied().unwrap();
        image.as_bytes().to_vec()
    };
    let mut previews = vec![preview()];
    for (page, paper) in [
        (DarkPage::Graphite, [57, 58, 60]),
        (DarkPage::Slate, [52, 61, 72]),
        (DarkPage::WarmCharcoal, [64, 58, 55]),
    ] {
        // As another Maktab app does it.
        Store::at(&dir)
            .change(&Choices {
                theme: Some(Theme::Dark),
                dark_page: Some(page),
                ..ENGLISH
            })
            .unwrap();
        settings::refresh();
        let shown = pixels(&one);
        assert!(!seen.contains(&shown), "{page:?} looks like another page");
        assert_eq!(pixels(&two), shown, "{page:?}");
        for ui in [&one, &two] {
            let color = ui.get_dark_paper().to_argb_u8();
            assert_eq!([color.red, color.green, color.blue], paper);
            assert!(!ui.get_dirty());
        }
        assert!(files() == real, "{page:?} is in a file");
        seen.push(shown);
        let arranged = preview();
        assert_eq!(&arranged[..3], &paper, "the preview is on {page:?}");
        assert!(!previews.contains(&arranged));
        previews.push(arranged);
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

/// Let what follows a change happen, as it does between two keys.
fn settle() {
    mock_elapsed_time(std::time::Duration::from_millis(1));
}

fn write(ui: &EditorWindow, text: &str) {
    for letter in text.chars() {
        keys(ui, &[letter.into()]);
    }
    settle();
}

fn press(ui: &EditorWindow, label: &str) {
    let button = ElementHandle::find_by_accessible_label(ui, label)
        .find(|e| e.accessible_role() != Some(AccessibleRole::None) && e.size().width > 0.)
        .unwrap_or_else(|| panic!("no {label}"));
    let (at, size) = (button.absolute_position(), button.size());
    let position = LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
    settle();
}

/// A window in English in which "Oder" is being written, with the cursor after
/// the first letter: on a shape in the inspector, or on a connector.
fn writing(connector: bool) -> EditorWindow {
    // Once per thread, so that one test can open several windows.
    thread_local!(static BACKEND: () = init_no_event_loop());
    BACKEND.with(|()| ());
    let file = connector.then(|| {
        let line = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" style="html=1;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="100" y="200" as="sourcePoint"/><mxPoint x="500" y="200" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#;
        let file = folder(&format!("line-{:?}", std::thread::current().id())).join("line.drawio");
        std::fs::write(&file, line).unwrap();
        file
    });
    let ui = editor(file.as_deref()).unwrap();
    if let Some(file) = file {
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }
    settings::change(ENGLISH);
    ui.show().unwrap();
    ui.window().set_size(LogicalSize::new(1360., 840.));
    if connector {
        ui.invoke_pointer(Gesture::Down, 300., 200., false);
        ui.invoke_pointer(Gesture::Up, 300., 200., false);
        assert!(ui.get_selection().edge);
    } else {
        ui.invoke_insert(0);
        press(&ui, "Shape label");
        keys(&ui, &[Key::Control.into(), "a".into()]);
    }
    write(&ui, "Oder");
    assert_eq!(ui.get_typing_open(), connector);
    for _ in 0..3 {
        keys(&ui, &[Key::LeftArrow.into()]);
    }
    settle();
    ui
}

/// The next letter goes on where the label was left.
fn goes_on(ui: &EditorWindow, connector: bool, after: &str) {
    settle();
    write(ui, "r");
    if connector {
        assert!(ui.get_typing_open(), "{after}");
        assert_eq!(ui.get_typing_text(), "Order", "{after}");
        keys(ui, &[Key::Return.into()]);
    }
    assert_eq!(ui.get_selection().label, "Order", "{after}");
}

#[test]
fn a_label_goes_on_after_the_question_about_the_website() {
    for connector in [false, true] {
        for answer in ["Escape", "Cancel", "Open in browser"] {
            let ui = writing(connector);
            let opened = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
            let seen = opened.clone();
            ui.on_open_link(move |url| seen.borrow_mut().push(url));
            keys(&ui, &[Key::F1.into()]);
            let help = settings::window::<HelpWindow>().expect("F1 opens help");
            // The help window has the keyboard now.
            let active = |active| {
                ui.set_window_active(active);
                ui.window()
                    .dispatch_event(WindowEvent::WindowActiveChanged(active));
                settle();
            };
            active(false);
            help.global::<MaktabHelp>().invoke_online();
            active(true);
            let address = ui.get_link_prompt();
            assert!(!address.is_empty(), "the question shows");
            // Its buttons have the keys, not the label behind it.
            write(&ui, "x");
            match answer {
                "Escape" => keys(&ui, &[Key::Escape.into()]),
                button => press(&ui, button),
            }
            assert_eq!(ui.get_link_prompt(), "", "{answer}");
            goes_on(&ui, connector, answer);
            let expected = if answer == "Open in browser" {
                vec![address]
            } else {
                vec![]
            };
            assert_eq!(*opened.borrow(), expected, "{answer}");
            help.hide().unwrap();
        }
    }
}

#[test]
fn a_label_goes_on_after_the_question_about_unsaved_changes() {
    for answer in ["Escape", "Keep editing"] {
        let ui = writing(false);
        keys(&ui, &[Key::Control.into(), "o".into()]);
        assert!(ui.get_confirm_close());
        settle();
        write(&ui, "x");
        // A click that comes sooner is no answer.
        mock_elapsed_time(std::time::Duration::from_millis(600));
        match answer {
            "Escape" => keys(&ui, &[Key::Escape.into()]),
            button => press(&ui, button),
        }
        assert!(!ui.get_confirm_close(), "{answer}");
        goes_on(&ui, false, answer);
    }
}

#[test]
fn a_space_answers_the_question_and_does_not_reach_the_label() {
    let ui = writing(false);
    ui.on_open_link(|_| panic!("Cancel has the keys first"));
    ui.set_link_prompt("https://rosoom.hamzalabs.dev/".into());
    settle();
    keys(&ui, &[" ".into()]);
    assert_eq!(ui.get_link_prompt(), "");
    goes_on(&ui, false, "Space");
}

#[test]
fn a_label_goes_on_after_settings_help_and_a_change_from_another_app() {
    for connector in [false, true] {
        let ui = writing(connector);
        keys(&ui, &[Key::Control.into(), ",".into()]);
        let window = settings::window::<SettingsWindow>().expect("Ctrl+, opens Settings");
        assert!(window.window().is_visible());
        window.hide().unwrap();
        goes_on(&ui, connector, "Settings");

        let ui = writing(connector);
        keys(&ui, &[Key::F1.into()]);
        let help = settings::window::<HelpWindow>().expect("F1 opens help");
        assert!(help.window().is_visible());
        help.hide().unwrap();
        goes_on(&ui, connector, "Help");
    }
    for connector in [false, true] {
        let changed = move || {
            let dir = folder(if connector {
                "other-line"
            } else {
                "other-shape"
            });
            settings::start_in(Some(Store::at(&dir)), ENGLISH);
            let ui = writing(connector);
            let (dark, white) = (ui.get_dark(), ui.get_page_white());
            Store::at(&dir)
                .change(&Choices {
                    language: Some(Language::Arabic),
                    theme: Some(if dark { Theme::Light } else { Theme::Dark }),
                    dark_pages: Some(white),
                    ..Choices::default()
                })
                .unwrap();
            settings::refresh();
            assert!(ui.get_rtl() && ui.get_dark() != dark && ui.get_page_white() != white);
            goes_on(&ui, connector, "another app");
            let _ = std::fs::remove_dir_all(dir);
        };
        std::thread::spawn(changed).join().unwrap();
    }
}

#[test]
fn help_and_settings_open_from_the_title_bar_and_the_command_field() {
    init_no_event_loop();
    let ui = editor(None).unwrap();
    settings::change(ENGLISH);
    ui.show().unwrap();
    ui.window().set_size(LogicalSize::new(1360., 840.));
    let shows = |help: bool| {
        let shown = if help {
            settings::window::<HelpWindow>().map(|w| (w.window().is_visible(), w.hide().unwrap()))
        } else {
            settings::window::<SettingsWindow>()
                .map(|w| (w.window().is_visible(), w.hide().unwrap()))
        };
        shown.is_some_and(|(visible, ())| visible)
    };
    let f1: SharedString = Key::F1.into();
    let comma: [SharedString; 2] = [Key::Control.into(), ",".into()];
    let field = || {
        keys(&ui, &[Key::Escape.into()]);
        ui.invoke_open_palette();
        settle();
    };
    // Back from the drawing is a button above it.
    let button = || {
        ui.invoke_focus_editor();
        keys(&ui, &[Key::Backtab.into()]);
        settle();
        assert!(!ui.get_editor_has_focus(), "a button has the keys");
    };
    for (place, go) in [("field", &field as &dyn Fn()), ("title bar", &button)] {
        go();
        keys(&ui, std::slice::from_ref(&f1));
        assert!(shows(true), "F1 in the {place}");
        go();
        keys(&ui, &comma);
        assert!(shows(false), "Ctrl+, in the {place}");
        for (name, held) in [
            ("Ctrl", Key::Control),
            ("Shift", Key::Shift),
            ("Alt", Key::Alt),
        ] {
            go();
            keys(&ui, &[held.into(), f1.clone()]);
            assert!(!shows(true), "{name}+F1 in the {place}");
        }
    }
}

#[test]
fn a_layer_name_goes_on_after_a_change_from_another_app() {
    init_no_event_loop();
    let ui = editor(None).unwrap();
    settings::change(ENGLISH);
    ui.show().unwrap();
    ui.window().set_size(LogicalSize::new(1360., 840.));
    ui.invoke_focus_editor();
    keys(&ui, &[Key::F2.into()]);
    settle();
    assert_eq!(
        ElementHandle::find_by_accessible_label(&ui, "Layer name").count(),
        1
    );
    write(&ui, "Wlls");
    for _ in 0..3 {
        keys(&ui, &[Key::LeftArrow.into()]);
    }
    let (dark, white) = (ui.get_dark(), ui.get_page_white());
    settings::change(Choices {
        language: Some(Language::Arabic),
        theme: Some(if dark { Theme::Light } else { Theme::Dark }),
        dark_pages: Some(white),
        ..Choices::default()
    });
    assert!(ui.get_rtl() && ui.get_dark() != dark && ui.get_page_white() != white);
    settle();
    write(&ui, "a");
    keys(&ui, &[Key::Return.into()]);
    assert_eq!(ui.get_layers().row_data(0).unwrap().name, "Walls");
}

#[test]
fn settings_open_from_an_arabic_keyboard() {
    init_no_event_loop();
    let ui = editor(None).unwrap();
    ui.show().unwrap();
    // What the key of the comma gives there, and the Arabic comma.
    for letter in ["و", "،"] {
        keys(&ui, &[Key::Control.into(), letter.into()]);
        let window = settings::window::<SettingsWindow>().expect("Settings");
        assert!(window.window().is_visible(), "{letter}");
        window.hide().unwrap();
    }
}

fn read(path: PathBuf) -> String {
    let text = std::fs::read_to_string(&path);
    text.unwrap_or_else(|e| panic!("{path:?}: {e}"))
        .replace("\r\n", "\n")
}

/// The files named under `extra-files` of the release.
fn released() -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let release = read(root.join(".github/workflows/release.yml"));
    release.lines().map(|l| l.trim().to_owned()).collect()
}

#[test]
fn the_tabler_notice_is_shipped() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let notice = read(root.join("packaging/TABLER-LICENSE.txt"));
    assert!(notice.contains("MIT"));
    let kit = Path::new(env!("KIT_FONTS")).join("../icons/tabler-LICENSE.txt");
    assert_eq!(notice.trim(), read(kit).trim(), "the notice of the kit");
    assert!(released().contains(&"packaging/TABLER-LICENSE.txt".to_owned()));
}

#[test]
fn the_licenses_of_the_fonts_are_shipped() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let released = released();
    for file in std::fs::read_dir(root.join("docs/font-licenses")).unwrap() {
        let name = file.unwrap().file_name().into_string().unwrap();
        let path = format!("docs/font-licenses/{name}");
        assert!(released.contains(&path), "{path}");
    }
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
    // The message about a missing file has the shared language too, which
    // `after_update` compares.
    let arabic = Choices {
        language: Some(Language::Arabic),
        ..Choices::default()
    };
    for (name, view) in [("arabic-old", CHOSEN), ("arabic-new", SHARED)] {
        let (shown, _) = after_update(name, arabic, "gone.drawio".into(), view);
        assert!(shown.1, "{name}");
    }
    let (shown, kept) = after_update("light", light, example(), CHOSEN);
    assert_eq!((shown.0, shown.1), (false, false));
    assert_eq!(kept.theme, Some(Theme::Light));
    assert_eq!(kept.language, Some(Language::English));
}
