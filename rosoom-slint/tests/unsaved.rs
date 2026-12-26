// SPDX-License-Identifier: MPL-2.0
//! The question about unsaved changes: closing, opening another file and a
//! template go on only after a save that worked, and nothing is lost otherwise.
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use i_slint_core::input::{InternalKeyEvent, KeyEventType};
use rosoom_slint::{Command, EditorWindow, PrintState, editor};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize, SharedString};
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

/// The middle of a control, for the pointer.
#[track_caller]
fn place(ui: &EditorWindow, label: &str, role: AccessibleRole) -> LogicalPosition {
    let found = ElementHandle::find_by_accessible_label(ui, label)
        .find(|e| e.accessible_role() == Some(role) && e.size().width > 0.)
        .unwrap_or_else(|| panic!("nothing is named {label:?}"));
    let (at, size) = (found.absolute_position(), found.size());
    LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.)
}

fn click(ui: &EditorWindow, position: LogicalPosition) {
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
}

fn write_text(ui: &EditorWindow, text: &str) {
    text.chars().for_each(|letter| key(ui, letter));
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

/// A name that is typed and waits for Enter.
#[test]
fn a_layer_name_that_is_not_confirmed_is_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.drawio");
    for name in ["", "Review"] {
        let ui = changed(None);
        let _ = std::fs::remove_file(&file);
        write(&ui, &file);
        key(&ui, Key::Escape);
        key(&ui, Key::F2);
        assert!(!ui.get_dirty() && shown(&ui, "Layer name"));
        write_text(&ui, name);
        close(&ui);
        assert_eq!(ui.get_confirm_close(), !name.is_empty());
        assert_eq!(ui.window().is_visible(), !name.is_empty());
        if name.is_empty() {
            continue;
        }
        key(&ui, Key::Return);
        assert!(!ui.window().is_visible());
        assert!(std::fs::read_to_string(&file).unwrap().contains(name));
    }
}

#[test]
fn a_layer_name_that_is_too_long_keeps_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let ui = changed(None);
    write(&ui, &dir.path().join("plan.drawio"));
    key(&ui, Key::Escape);
    key(&ui, Key::F2);
    write_text(&ui, &"x".repeat(129));
    let picks = picks(&ui);
    for _ in 0..2 {
        close(&ui);
        assert!(ui.window().is_visible() && !ui.get_confirm_close());
        assert!(!ui.get_error().is_empty() && shown(&ui, "Layer name"));
    }
    // Another file does not take it away either.
    ui.invoke_open_document();
    assert!(picks.get() == 0 && shown(&ui, "Layer name"));
    // One letter less will do.
    key(&ui, Key::Backspace);
    ui.invoke_open_document();
    assert!(picks.get() == 0 && ui.get_confirm_close() && ui.get_dirty());
}

/// A design that is picked and not applied.
#[test]
fn a_design_that_is_not_applied_is_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    for picks in [false, true] {
        let ui = changed(None);
        write(&ui, &dir.path().join(format!("{picks}.drawio")));
        ui.invoke_open_design(true);
        settle();
        assert!(ui.get_design_open());
        if picks {
            ui.invoke_preview_design(ui.get_design_index() + 1, ui.get_design_dark());
        }
        close(&ui);
        assert_eq!(ui.get_confirm_close(), picks);
        assert_eq!(ui.window().is_visible(), picks);
        assert_eq!(ui.get_dirty(), picks);
    }
}

/// Cmd+Q on macOS ends in `ask-to-quit` of the app menu.
#[test]
fn quitting_asks_like_the_close_button() {
    let ui = changed(None);
    ui.invoke_ask_to_quit();
    settle();
    assert!(ui.window().is_visible() && ui.get_confirm_close());
    press(&ui, "Keep editing");
    untouched(&ui, 1);
    ui.invoke_ask_to_quit();
    settle();
    press(&ui, "Discard changes");
    assert!(!ui.window().is_visible());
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

/// Asked to close once more, the window does not take that for an answer.
#[test]
fn closing_again_answers_nothing() {
    let ui = changed(None);
    for _ in 0..3 {
        close(&ui);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1500));
        assert!(ui.get_confirm_close() && ui.get_dirty() && ui.window().is_visible());
        assert!(shown(&ui, "Save your changes before closing?"));
    }
    key(&ui, Key::Escape);
    untouched(&ui, 1);

    // The same for the question about a print job.
    let state = ui.global::<PrintState>();
    let stops = Rc::new(Cell::new(0));
    let seen = stops.clone();
    state.on_stop(move || seen.set(seen.get() + 1));
    state.set_open(true);
    state.set_printing(true);
    for _ in 0..3 {
        close(&ui);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1500));
        assert!(state.get_asking() && state.get_printing() && state.get_open());
        assert!(ui.window().is_visible() && !ui.get_confirm_close());
    }
    assert_eq!(stops.get(), 0);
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

#[test]
fn a_double_click_on_a_template_does_not_answer() {
    let ui = changed(None);
    // The third card of the second row lies behind "Discard changes".
    close(&ui);
    let at = place(&ui, "Discard changes", AccessibleRole::Button);
    key(&ui, Key::Escape);
    untouched(&ui, 1);

    ui.invoke_open_templates();
    settle();
    click(&ui, at);
    assert!(ui.get_confirm_close(), "the first click chose a template");
    click(&ui, at);
    settle();
    assert!(ui.get_confirm_close() && ui.get_dirty());
    assert_eq!(ui.get_nodes(), 1);
    assert!(shown(&ui, "Save your changes before using the template?"));
    // Once the question can be read, the same click is an answer.
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(600));
    assert_eq!(
        place(&ui, "Discard changes", AccessibleRole::Button).x,
        at.x
    );
    click(&ui, at);
    settle();
    assert!(!ui.get_confirm_close() && !ui.get_templates_open());
    assert!(ui.get_nodes() > 1);
}

#[test]
fn a_file_dropped_on_the_question_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("other.drawio");
    std::fs::write(&file, PLAN).unwrap();
    let ui = changed(None);
    let count = picks(&ui);
    close(&ui);
    let files: Vec<SharedString> = vec![file.to_string_lossy().as_ref().into()];
    let files = slint::ModelRc::new(slint::VecModel::from(files));
    ui.invoke_drop_files(files, 300., 300.);
    settle();
    assert!(shown(&ui, "Save your changes before closing?"));
    assert!(ui.get_dropped_file().is_empty() && ui.get_error().is_empty());
    press(&ui, "Keep editing");
    untouched(&ui, 1);
    assert_eq!(count.get(), 0);
}

#[test]
fn the_question_names_the_file_short_and_in_its_own_direction() {
    let dir = tempfile::tempdir().unwrap();
    for (name, said) in [
        (
            "Network of the northern offices, second draft after the review, v12.drawio",
            "Network of the northern off…view, v12.drawio",
        ),
        ("مخطط المكاتب (2027).drawio", "مخطط المكاتب (2027).drawio"),
        // It would turn the rest of the sentence.
        ("plan\u{202e}2027.drawio", "plan2027.drawio"),
    ] {
        let file = dir.path().join(name);
        std::fs::write(&file, PLAN).unwrap();
        let ui = changed(Some(&file));
        close(&ui);
        assert!(shown(
            &ui,
            &format!("Save changes to “\u{2068}{said}\u{2069}” before closing?")
        ));
        speak(true);
        settle();
        assert!(shown(
            &ui,
            &format!("أتريد حفظ التغييرات في «\u{2068}{said}\u{2069}» قبل الإغلاق؟")
        ));
        speak(false);
    }
}

#[test]
fn the_question_changes_its_language_and_keeps_the_keyboard() {
    let ui = changed(None);
    close(&ui);
    key(&ui, Key::Tab);
    speak(true);
    settle();
    assert!(ui.get_confirm_close() && ui.get_rtl());
    for label in [
        "أتريد حفظ التغييرات قبل الإغلاق؟",
        "حفظ",
        "متابعة التحرير",
        "تجاهل التغييرات",
    ] {
        assert!(shown(&ui, label), "{label}");
    }
    assert!(!shown(&ui, "Keep editing"));
    // Still on the button in the middle.
    key(&ui, Key::Return);
    untouched(&ui, 1);
    speak(false);
}

#[test]
fn save_as_has_the_keyboard_after_the_question() {
    let ui = changed(None);
    ui.set_default_save_path("/plans/diagram.drawio".into());
    close(&ui);
    key(&ui, Key::Return);
    assert!(ui.get_dialog_open());
    // The name is selected: what is typed takes its place.
    write_text(&ui, "Offices");
    assert_eq!(ui.get_dialog_path(), "/plans/Offices.drawio");
    assert_eq!(ui.get_nodes(), 1, "no letter reached the drawing");
    // An Enter that is held down saves nothing.
    ui.window().dispatch_event(WindowEvent::KeyPressRepeated {
        text: Key::Return.into(),
    });
    settle();
    assert!(ui.get_dialog_open() && ui.get_error().is_empty());
    key(&ui, Key::Escape);
    untouched(&ui, 1);

    // The whole way by keyboard.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("diagram.drawio");
    ui.set_default_save_path(path.to_string_lossy().as_ref().into());
    close(&ui);
    key(&ui, Key::Return);
    write_text(&ui, "Offices");
    key(&ui, Key::Return);
    assert!(dir.path().join("Offices.drawio").is_file());
    assert!(!ui.window().is_visible());
}

#[test]
fn a_value_that_cannot_be_saved_is_named_and_gets_the_keyboard() {
    let ui = changed(None);
    click(&ui, place(&ui, "W", AccessibleRole::TextInput));
    settle();
    key(&ui, Key::End);
    write_text(&ui, "abc");
    close(&ui);
    assert!(ui.get_confirm_close());
    key(&ui, Key::Return);
    // No second question, no Save as, and the window stays.
    assert!(!ui.get_confirm_close() && !ui.get_dialog_open());
    assert!(ui.window().is_visible() && ui.get_dirty());
    let said = ui.get_error();
    assert!(
        said.starts_with("Not saved.") && said.contains("abc"),
        "{said}"
    );
    // Its text is selected, so a number takes its place at once.
    assert!(ui.get_has_inline_focus());
    write_text(&ui, "150");
    key(&ui, Key::Return);
    assert_eq!(ui.get_selection().w, 150.);
    assert!(ui.get_error().is_empty(), "{}", ui.get_error());
    close(&ui);
    press(&ui, "Save");
    assert!(ui.get_dialog_open());
}

/// The label of the shape in `PLAN` is open for writing.
fn writing_a_label(dir: &Path) -> EditorWindow {
    let file = dir.join("plan.drawio");
    std::fs::write(&file, PLAN).unwrap();
    let ui = editor(Some(&file)).unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    ui.show().unwrap();
    speak(false);
    settle();
    let at = LogicalPosition::new(
        ui.get_sheet_x() + 90. * ui.get_scale(),
        ui.get_sheet_y() + 60. * ui.get_scale(),
    );
    click(&ui, at);
    click(&ui, at);
    settle();
    assert!(ui.get_text_open() && !ui.get_dirty());
    ui
}

fn compose(ui: &EditorWindow, text: &str) {
    let event = InternalKeyEvent {
        event_type: KeyEventType::UpdateComposition,
        preedit_text: text.into(),
        ..Default::default()
    };
    ui.window().dispatch_event(WindowEvent::internal(event));
    settle();
}

fn label(ui: &EditorWindow) -> String {
    ui.get_selection().label.to_string()
}

#[test]
fn a_word_that_is_still_composed_on_a_shape_is_asked_about() {
    let _ = changed(None);
    let dir = tempfile::tempdir().unwrap();
    let ui = writing_a_label(dir.path());
    key(&ui, Key::End);
    compose(&ui, "\u{6f22}");
    assert!(ui.get_has_composition() && !ui.get_dirty());
    close(&ui);
    assert!(ui.window().is_visible() && ui.get_confirm_close());
    assert!(ui.get_dirty() && !ui.get_has_composition());
    assert_eq!(label(&ui), "Box\u{6f22}");
    // Writing goes on after it.
    press(&ui, "Keep editing");
    key(&ui, "x");
    assert_eq!(label(&ui), "Box\u{6f22}x");
    close(&ui);
    press(&ui, "Save");
    assert!(!ui.window().is_visible());
    let saved = std::fs::read_to_string(dir.path().join("plan.drawio")).unwrap();
    assert!(saved.contains("Box\u{6f22}x"), "{saved}");
}

#[test]
fn a_label_that_is_only_open_is_not_asked_about() {
    let _ = changed(None);
    let dir = tempfile::tempdir().unwrap();
    let ui = writing_a_label(dir.path());
    close(&ui);
    assert!(!ui.window().is_visible() && !ui.get_dirty());
}

/// A number in the panel that waits for Enter.
#[test]
fn the_question_says_that_it_counts_a_number_of_the_panel() {
    let dir = tempfile::tempdir().unwrap();
    let ui = changed(None);
    write(&ui, &dir.path().join("plan.drawio"));
    let before = ui.get_selection().w;
    click(&ui, place(&ui, "W", AccessibleRole::TextInput));
    settle();
    key(&ui, Key::End);
    write_text(&ui, "0");
    assert_eq!(ui.get_selection().w, before);
    close(&ui);
    assert!(ui.get_confirm_close() && ui.get_brought_in());
    assert_eq!(ui.get_selection().w, before * 10.);
    // Asked again, it still says so.
    close(&ui);
    assert!(ui.get_confirm_close() && ui.get_brought_in());
    press(&ui, "Keep editing");
    close(&ui);
    assert!(ui.get_confirm_close() && !ui.get_brought_in());
}

/// What the end of the session hears.
mod end {
    use super::*;
    use maktab_kit::session::Unsaved;
    use rosoom_slint::leaving::{is_closing, unsaved};

    const CHANGES: Unsaved = Unsaved::of(true, false);
    const RUNS: Unsaved = Unsaved::of(false, true);
    const BOTH: Unsaved = Unsaved::of(true, true);

    /// Whether something is unsaved, and whether the window is on its way to close. The copy
    /// comes first, as there.
    fn heard(ui: &EditorWindow) -> (Unsaved, bool) {
        ui.invoke_keep_now(3_000);
        settle();
        (unsaved(ui), is_closing(ui))
    }

    fn saved(dir: &Path, name: &str) -> EditorWindow {
        let ui = changed(None);
        write(&ui, &dir.join(name));
        assert!(!ui.get_dirty());
        ui
    }

    #[test]
    fn it_hears_what_is_unsaved() {
        let dir = tempfile::tempdir().unwrap();
        let ui = saved(dir.path(), "a.drawio");
        assert_eq!(heard(&ui), (Unsaved::NOTHING, false));
        // A job on its way to the printer.
        ui.global::<PrintState>().set_open(true);
        ui.global::<PrintState>().set_printing(true);
        assert_eq!(heard(&ui), (RUNS, true));
        ui.global::<PrintState>().set_printing(false);
        ui.global::<PrintState>().set_open(false);
        // The designs are only looked at, and then one is picked. What the copy brought into
        // the drawing is news in the question after it.
        ui.invoke_open_design(true);
        settle();
        assert_eq!(heard(&ui), (Unsaved::NOTHING, false));
        assert!(ui.get_design_open());
        ui.invoke_preview_design(ui.get_design_index() + 1, ui.get_design_dark());
        assert_eq!(heard(&ui), (CHANGES, false));
        close(&ui);
        assert!(ui.get_confirm_close() && ui.get_brought_in());
        assert_eq!(heard(&ui), (CHANGES, true));
        press(&ui, "Keep editing");
        assert_eq!(heard(&ui), (CHANGES, false));
        close(&ui);
        assert!(ui.get_confirm_close() && !ui.get_brought_in());
        press(&ui, "Keep editing");
        // The question is over once the window agreed to an update.
        ui.set_update_installing(true);
        assert_eq!(heard(&ui), (Unsaved::NOTHING, false));
        ui.set_update_installing(false);
    }

    #[test]
    fn it_hears_of_a_value_that_cannot_be_used() {
        let dir = tempfile::tempdir().unwrap();
        let ui = saved(dir.path(), "a.drawio");
        key(&ui, Key::Escape);
        key(&ui, Key::F2);
        write_text(&ui, &"x".repeat(129));
        assert_eq!(heard(&ui), (CHANGES, false));
        assert!(!ui.get_dirty() && shown(&ui, "Layer name"));
        key(&ui, Key::Escape);
        assert!(!shown(&ui, "Layer name"));
        assert_eq!(heard(&ui), (Unsaved::NOTHING, false));
    }

    /// The copy for a shutdown tries a value that cannot be used, and the request to close comes
    /// after it. The value and the reason stay, however often that happens.
    #[test]
    fn a_refused_value_stays_after_the_copy_for_a_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let ui = saved(dir.path(), "layer.drawio");
        key(&ui, Key::Escape);
        key(&ui, Key::F2);
        write_text(&ui, &"x".repeat(129));
        for _ in 0..3 {
            assert_eq!(heard(&ui), (CHANGES, false));
            close(&ui);
            assert!(ui.window().is_visible() && !ui.get_confirm_close());
            assert!(!ui.get_error().is_empty() && shown(&ui, "Layer name"));
        }
        key(&ui, Key::Escape);
        assert_eq!(heard(&ui), (Unsaved::NOTHING, false));

        let ui = saved(dir.path(), "style.drawio");
        ui.invoke_command(Command::EditStyle);
        assert!(ui.get_style_open(), "{}", ui.get_error());
        let text = format!("{};strokeWidth=wide;", ui.get_style_text());
        ui.set_style_text(text.as_str().into());
        for _ in 0..3 {
            assert_eq!(heard(&ui), (CHANGES, false));
            close(&ui);
            assert!(ui.window().is_visible() && !ui.get_confirm_close());
            assert!(ui.get_style_open() && !ui.get_style_problem().is_empty());
            assert_eq!(ui.get_style_text(), text);
        }

        // A field of the panel is named only after the answer Save, so the question comes.
        let ui = saved(dir.path(), "field.drawio");
        click(&ui, place(&ui, "W", AccessibleRole::TextInput));
        settle();
        key(&ui, Key::End);
        write_text(&ui, "abc");
        for _ in 0..3 {
            assert_eq!(heard(&ui), (CHANGES, false));
            close(&ui);
            assert!(ui.window().is_visible() && ui.get_confirm_close());
            press(&ui, "Keep editing");
        }
    }

    /// What the copy for a shutdown brought in was saved. The next question is about something
    /// else.
    #[test]
    fn what_was_brought_in_and_saved_is_no_news() {
        let dir = tempfile::tempdir().unwrap();
        let ui = saved(dir.path(), "a.drawio");
        ui.invoke_open_design(true);
        settle();
        ui.invoke_preview_design(ui.get_design_index() + 1, ui.get_design_dark());
        assert_eq!(heard(&ui), (CHANGES, false));
        write(&ui, &dir.path().join("b.drawio"));
        assert!(!ui.get_dirty(), "{}", ui.get_error());
        ui.invoke_insert(0);
        settle();
        close(&ui);
        assert!(ui.get_confirm_close() && !ui.get_brought_in());
    }

    /// A window of the system that only opens a file has nothing to lose by itself.
    #[test]
    fn a_window_that_opens_a_file_counts_only_with_changes() {
        let dir = tempfile::tempdir().unwrap();
        let ui = saved(dir.path(), "a.drawio");
        ui.set_picking(true);
        assert_eq!(heard(&ui), (Unsaved::NOTHING, false));
        ui.invoke_insert(0);
        settle();
        assert_eq!(heard(&ui), (BOTH, true));
        ui.set_picking(false);
        assert_eq!(heard(&ui), (CHANGES, false));
    }

    /// After the answer Save, a diagram without a file is asked for its name.
    #[test]
    fn it_hears_of_an_open_save_as() {
        let ui = changed(None);
        assert_eq!(heard(&ui), (CHANGES, false));
        close(&ui);
        press(&ui, "Save");
        assert!(ui.get_dialog_open());
        assert_eq!(heard(&ui), (BOTH, true));
        assert!(ui.get_dialog_open());
        // Given up, the window stays, with its changes.
        press(&ui, "Cancel");
        assert!(!ui.get_dialog_open() && ui.window().is_visible());
        assert_eq!(heard(&ui), (CHANGES, false));
    }
}
