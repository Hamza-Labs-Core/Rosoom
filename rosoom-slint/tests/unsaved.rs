// SPDX-License-Identifier: MPL-2.0
//! The question about unsaved changes: closing, opening another file and a
//! template go on only after a save that worked, and nothing is lost otherwise.
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use rosoom_slint::{EditorWindow, editor};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model, PhysicalSize, SharedString};
use std::{cell::Cell, path::Path, rc::Rc, time::Duration};

include!("support/speak.rs");

const PLAN: &str = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Box" parent="1" vertex="1"><mxGeometry x="40" y="40" width="100" height="40" as="geometry"/></mxCell></root></mxGraphModel>"#;

/// Time for what goes on after the save, and for closing.
fn settle() {
    for _ in 0..4 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(5));
    }
}

/// A window with one shape more than its file, or than nothing.
fn changed(file: Option<&Path>) -> EditorWindow {
    thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
    BACKEND.with(|()| ());
    let ui = editor(file).unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    ui.show().unwrap();
    speak(false);
    ui.invoke_insert(0);
    settle();
    assert!(ui.get_dirty());
    ui
}

fn key(ui: &EditorWindow, text: impl Into<SharedString>) {
    let text = text.into();
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    settle();
}

fn shown(ui: &EditorWindow, label: &str) -> bool {
    ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .is_some()
}

fn press(ui: &EditorWindow, label: &str) {
    ElementHandle::find_by_accessible_label(ui, label)
        .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
        .unwrap_or_else(|| panic!("no button {label:?}"))
        .invoke_accessible_default_action();
    settle();
}

fn close(ui: &EditorWindow) {
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    settle();
}

fn write(ui: &EditorWindow, file: &Path) {
    ui.invoke_write_file(file.to_string_lossy().as_ref().into(), false);
    settle();
}

/// Everything is as before the question.
fn untouched(ui: &EditorWindow, nodes: i32) {
    assert!(ui.window().is_visible() && ui.get_dirty());
    assert!(!ui.get_confirm_close() && !ui.get_dialog_open() && !ui.get_templates_open());
    assert_eq!(ui.get_nodes(), nodes);
    assert!(ui.get_editor_has_focus());
}

/// Counts the times the picker for another file opened.
fn picks(ui: &EditorWindow) -> Rc<Cell<usize>> {
    let count = Rc::new(Cell::new(0));
    let seen = count.clone();
    ui.on_pick_file(move || seen.set(seen.get() + 1));
    count
}

#[test]
fn closing_saves_to_the_open_file_and_then_closes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.drawio");
    std::fs::write(&file, PLAN).unwrap();
    let ui = changed(Some(&file));
    close(&ui);
    assert!(shown(
        &ui,
        "Save changes to “\u{2068}plan.drawio\u{2069}” before closing?"
    ));
    // Save has the focus.
    key(&ui, Key::Return);
    assert!(!ui.window().is_visible() && !ui.get_dirty());
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("Box") && saved != PLAN);
}

#[test]
fn a_file_another_program_changed_is_asked_about_before_closing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.drawio");
    std::fs::write(&file, PLAN).unwrap();
    let ui = changed(Some(&file));
    let elsewhere = PLAN.replace("Box", "Changed elsewhere");
    std::fs::write(&file, &elsewhere).unwrap();
    close(&ui);
    press(&ui, "Save");
    assert!(!ui.get_save_warning().is_empty() && ui.window().is_visible());
    key(&ui, Key::Escape);
    assert!(ui.get_save_warning().is_empty());
    untouched(&ui, 2);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), elsewhere);
    // It was given up: a save by hand later does not close the window.
    press(&ui, "Undo");
    assert!(ui.window().is_visible());
    ui.invoke_insert(0);
    close(&ui);
    press(&ui, "Save");
    press(&ui, "Replace anyway");
    assert!(!ui.window().is_visible() && !ui.get_dirty());
    assert!(std::fs::read_to_string(&file).unwrap().contains("Box"));
}

#[test]
fn a_diagram_without_a_file_goes_through_save_as() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("new.drawio");
    let ui = changed(None);
    close(&ui);
    assert!(shown(&ui, "Save your changes before closing?"));
    press(&ui, "Save");
    assert!(ui.get_dialog_open() && !ui.get_confirm_close());
    key(&ui, Key::Escape);
    untouched(&ui, 1);

    // A save that fails keeps the window and its question for the name open.
    close(&ui);
    press(&ui, "Save");
    write(&ui, &dir.path().join("missing").join("new.drawio"));
    assert!(ui.get_dialog_open() && !ui.get_error().is_empty());
    assert!(ui.window().is_visible() && ui.get_dirty());
    press(&ui, "Cancel");
    untouched(&ui, 1);

    // Saved by hand after that, the window stays.
    ui.invoke_save_as();
    write(&ui, &file);
    assert!(ui.window().is_visible() && !ui.get_dirty());

    ui.invoke_insert(0);
    close(&ui);
    press(&ui, "Save");
    assert!(!ui.window().is_visible());
    assert!(file.is_file());
}

#[test]
fn keeping_and_discarding() {
    let ui = changed(None);
    close(&ui);
    press(&ui, "Keep editing");
    untouched(&ui, 1);
    close(&ui);
    key(&ui, Key::Escape);
    untouched(&ui, 1);
    close(&ui);
    press(&ui, "Discard changes");
    assert!(!ui.window().is_visible());
}

#[test]
fn another_file_opens_only_after_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let ui = changed(None);
    let count = picks(&ui);
    ui.invoke_open_document();
    assert!(shown(&ui, "Save your changes before opening another file?"));
    press(&ui, "Save");
    assert!(ui.get_dialog_open() && count.get() == 0);
    press(&ui, "Cancel");
    assert_eq!(count.get(), 0);
    untouched(&ui, 1);

    ui.invoke_open_document();
    press(&ui, "Save");
    write(&ui, &dir.path().join("kept.drawio"));
    assert_eq!(count.get(), 1);
    assert!(!ui.get_dirty() && !ui.get_dialog_open() && ui.window().is_visible());
    assert!(dir.path().join("kept.drawio").is_file());

    // One question, one picker.
    settle();
    assert_eq!(count.get(), 1);
}

#[test]
fn a_template_opens_only_after_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let ui = changed(None);
    let choose = || {
        ui.invoke_open_templates();
        ui.invoke_search_templates("Hybrid network".into(), 0);
        let card = ui.get_template_cards().row_data(0).unwrap();
        ui.invoke_choose_template(card.index, false);
        settle();
        assert!(shown(&ui, "Save your changes before using the template?"));
    };
    for answer in ["Keep editing", "Escape"] {
        choose();
        match answer {
            "Escape" => key(&ui, Key::Escape),
            button => press(&ui, button),
        }
        untouched(&ui, 1);
    }
    choose();
    press(&ui, "Save");
    assert!(ui.get_dialog_open());
    key(&ui, Key::Escape);
    untouched(&ui, 1);

    choose();
    press(&ui, "Save");
    write(&ui, &dir.path().join("kept.drawio"));
    assert!(!ui.get_templates_open() && ui.get_nodes() > 1);
    assert!(dir.path().join("kept.drawio").is_file());
    assert!(ui.get_doc_name().is_empty() && ui.get_dirty());

    let before = ui.get_nodes();
    ui.invoke_insert(0);
    choose();
    press(&ui, "Discard changes");
    assert!(!ui.get_templates_open() && !ui.get_confirm_close());
    assert_eq!(ui.get_nodes(), before);
}

#[test]
fn the_enter_that_chose_the_template_does_not_answer() {
    let ui = changed(None);
    ui.invoke_open_templates();
    settle();
    let text = SharedString::from(Key::Return);
    let window = ui.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    assert!(ui.get_confirm_close());
    for _ in 0..5 {
        window.dispatch_event(WindowEvent::KeyPressRepeated { text: text.clone() });
    }
    window.dispatch_event(WindowEvent::KeyReleased { text });
    settle();
    assert!(ui.get_confirm_close() && !ui.get_dialog_open());
    // No letter is a shortcut, and none reaches the drawing.
    for letter in ["d", "s", "n", "r"] {
        key(&ui, letter);
    }
    key(&ui, Key::Delete);
    assert!(ui.get_confirm_close() && ui.get_nodes() == 1);
}

#[test]
fn closing_comes_before_another_question() {
    let ui = changed(None);
    let count = picks(&ui);
    ui.invoke_open_document();
    assert!(ui.get_confirm_close());
    close(&ui);
    assert!(shown(&ui, "Save your changes before closing?"));
    key(&ui, Key::Tab);
    key(&ui, Key::Tab);
    key(&ui, Key::Return);
    assert!(!ui.window().is_visible());
    assert_eq!(count.get(), 0);
}
