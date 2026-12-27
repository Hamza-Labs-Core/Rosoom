// SPDX-License-Identifier: MPL-2.0
//! Unsaved work is there again after the app or the computer stopped, once, and only until
//! it is saved or discarded.
use rosoom_core::edit::DiagramSession;
use rosoom_slint::{
    Command, EditorWindow, Field, PrintState, RecoveredAnswer, editor, keep_last_copy,
    keep_unsaved_work_in,
};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, SharedString};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

include!("support/speak.rs");

const PLAN: &str = r#"<mxfile host="app"><diagram id="a" name="One"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Box" parent="1" vertex="1"><mxGeometry x="40" y="40" width="100" height="40" as="geometry"/></mxCell></root></mxGraphModel></diagram><diagram id="b" name="Two"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="3" value="Other" parent="1" vertex="1"><mxGeometry x="40" y="40" width="100" height="40" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;
const NOTE: &str = include_str!("fixtures/unsaved-format-1.txt");

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

/// A window that keeps its copies in `folder`.
fn window(folder: &Path, file: Option<&Path>) -> EditorWindow {
    thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
    BACKEND.with(|()| ());
    keep_unsaved_work_in(Some(folder.to_owned()));
    let ui = editor(file).unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    ui.show().unwrap();
    speak(false);
    wait(1);
    ui
}

/// One shape more.
fn change(ui: &EditorWindow) {
    ui.invoke_insert(0);
    wait(1);
    assert!(ui.get_dirty(), "{}", ui.get_error());
}

fn press(ui: &EditorWindow, key: Key) {
    let text = SharedString::from(key);
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    wait(1);
}

/// The shapes on the pages of a file.
fn shapes(file: &Path) -> Vec<usize> {
    let bytes = std::fs::read(file).unwrap();
    let session = DiagramSession::from_drawio(&bytes).unwrap();
    session.pages().iter().map(|p| p.nodes.len()).collect()
}

/// A folder for copies. The Kit takes only one with this name.
struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("recovery")).unwrap();
        Self(dir)
    }
    fn path(&self) -> PathBuf {
        self.0.path().join("recovery")
    }
}

/// The copies in a folder.
fn copies(folder: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.map(|file| file.path());
    files
        .filter(|path| path.extension().is_some_and(|e| e == "drawio"))
        .collect()
}

/// Let the window look at its work until it has a copy. Another thread writes it.
fn until_copied(folder: &Path) {
    let end = Instant::now() + Duration::from_secs(60);
    while copies(folder).is_empty() {
        assert!(Instant::now() < end, "no copy was written");
        wait(2_000);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What is on the disk when the app is gone all of a sudden: its files, held by nobody.
fn after_crash(folder: &Path) -> Folder {
    let left = Folder::new();
    for file in std::fs::read_dir(folder).unwrap().flatten() {
        if file.path().extension().is_some_and(|e| e != "lock") {
            std::fs::copy(file.path(), left.path().join(file.file_name())).unwrap();
        }
    }
    left
}

fn plan(dir: &tempfile::TempDir, name: &str) -> PathBuf {
    let file = dir.path().join(name);
    std::fs::write(&file, PLAN).unwrap();
    file
}

/// A file, a window on its second page with a change, and the folder after a crash.
fn crashed() -> (tempfile::TempDir, PathBuf, Folder) {
    let dir = tempfile::tempdir().unwrap();
    let file = plan(&dir, "plan.drawio");
    let folder = Folder::new();
    let ui = window(&folder.path(), Some(&file));
    ui.invoke_switch_page(1);
    change(&ui);
    assert!(ui.invoke_keep_now(60_000));
    assert_eq!(copies(&folder.path()).len(), 1);
    let left = after_crash(&folder.path());
    ui.invoke_discard();
    (dir, file, left)
}

/// Put a copy with this note there, as another version left it.
fn leave(folder: &Path, note: &str) -> PathBuf {
    std::fs::write(folder.join("1a-1-0.txt"), note).unwrap();
    let copy = folder.join("1a-1-0.drawio");
    std::fs::write(&copy, PLAN).unwrap();
    copy
}

/// A copy that can be read, and a newer one that cannot. The newer one is offered first.
fn leave_two(folder: &Path) {
    let good = leave(folder, NOTE);
    std::fs::write(folder.join("1a-1-1.txt"), NOTE).unwrap();
    std::fs::write(folder.join("1a-1-1.drawio"), b"not a document").unwrap();
    let good = std::fs::File::options().write(true).open(good).unwrap();
    let earlier = std::time::SystemTime::now() - Duration::from_secs(3600);
    good.set_modified(earlier).unwrap();
}

#[test]
fn a_copy_is_made_after_a_pause_and_goes_with_a_save_or_a_discard() {
    let dir = tempfile::tempdir().unwrap();
    let file = plan(&dir, "plan.drawio");
    let folder = Folder::new();
    let ui = window(&folder.path(), Some(&file));
    wait(20_000);
    assert!(copies(&folder.path()).is_empty(), "nothing has changed");

    change(&ui);
    until_copied(&folder.path());
    ui.invoke_quick_save(false);
    assert_eq!(
        (ui.get_save_warning().as_str(), ui.get_dirty()),
        ("", false)
    );
    assert!(copies(&folder.path()).is_empty(), "it is saved");

    change(&ui);
    assert!(ui.invoke_keep_now(60_000));
    assert_eq!(copies(&folder.path()).len(), 1);
    ui.invoke_command(Command::Undo);
    assert!(!ui.get_dirty() && copies(&folder.path()).is_empty());

    change(&ui);
    assert!(ui.invoke_keep_now(60_000));
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(ui.window().is_visible(), "it asks first");
    assert_eq!(copies(&folder.path()).len(), 1);
    ui.invoke_discard();
    assert!(!ui.window().is_visible() && copies(&folder.path()).is_empty());
}

/// The print window rests on the work, and the computer may shut down behind it.
#[test]
fn the_end_of_the_session_does_not_wait_for_the_print_window() {
    let folder = Folder::new();
    let ui = window(&folder.path(), None);
    change(&ui);
    ui.global::<PrintState>().set_open(true);
    wait(1);
    assert!(ui.invoke_keep_now(60_000));
    assert_eq!(copies(&folder.path()).len(), 1);
    assert!(ui.global::<PrintState>().get_open());
    ui.invoke_discard();
    assert!(copies(&folder.path()).is_empty());
}

#[test]
fn restored_work_is_unsaved_work_of_its_file() {
    let (_dir, file, left) = crashed();
    let ui = window(&left.path(), None);
    assert!(ui.get_work_offered());
    assert_eq!(ui.get_offer_name(), "plan.drawio");
    assert_eq!(ui.get_offer_note(), "");
    press(&ui, Key::Return);
    assert!(!ui.get_work_offered());
    assert!(ui.get_dirty() && ui.get_can_replace());
    assert_eq!(ui.get_doc_name(), "plan.drawio");
    assert_eq!(ui.get_page(), 1);
    assert_eq!(std::fs::read(&file).unwrap(), PLAN.as_bytes());
    assert_eq!(copies(&left.path()).len(), 1, "until it is saved");

    ui.invoke_quick_save(false);
    assert_eq!(
        (ui.get_save_warning().as_str(), ui.get_dirty()),
        ("", false)
    );
    assert_eq!(shapes(&file), [1, 2]);
    assert!(copies(&left.path()).is_empty());
    let again = window(&left.path(), Some(&file));
    assert!(!again.get_work_offered());
}

/// The work is all there is then, and a save says so before it writes anything.
#[test]
fn work_comes_back_when_its_file_is_gone() {
    for moved in [true, false] {
        let (dir, file, left) = crashed();
        let other = dir.path().join("moved.drawio");
        if moved {
            std::fs::rename(&file, &other).unwrap();
        } else {
            std::fs::remove_file(&file).unwrap();
        }
        let ui = window(&left.path(), None);
        assert_eq!(ui.get_offer_name(), "plan.drawio");
        press(&ui, Key::Return);
        assert_eq!(ui.get_page(), 1);
        ui.invoke_quick_save(false);
        let told = ui.get_save_warning();
        assert!(told.contains("moved or deleted"), "{told}");
        assert!(ui.get_dirty() && !file.exists());
        assert_eq!(copies(&left.path()).len(), 1);
        assert!(!moved || std::fs::read(&other).unwrap() == PLAN.as_bytes());

        let new = dir.path().join("new.drawio");
        ui.invoke_write_file(new.to_string_lossy().as_ref().into(), false);
        assert!(!ui.get_dirty(), "{}", ui.get_error());
        assert_eq!(shapes(&new), [1, 2]);
        assert!(copies(&left.path()).is_empty());
    }
}

/// Two files can have the same name.
#[test]
fn the_offer_names_the_folder_of_the_file() {
    let (dir, _file, left) = crashed();
    let ui = window(&left.path(), None);
    let place = dir.path().to_string_lossy().into_owned();
    let told = ui.get_offer_when();
    assert!(told.contains("Folder: ") && told.contains(&place), "{told}");
    speak(true);
    wait(1);
    let told = ui.get_offer_when();
    assert!(told.contains("المجلد: ") && told.contains(&place), "{told}");
    speak(false);
}

/// The only copy in a folder.
fn read_copy(folder: &Path) -> DiagramSession {
    let all = copies(folder);
    assert_eq!(all.len(), 1);
    DiagramSession::from_drawio(&std::fs::read(&all[0]).unwrap()).unwrap()
}

/// A crash comes without a warning, so the regular copy has to have it.
#[test]
fn a_number_that_is_still_typed_is_in_the_regular_copy() {
    let folder = Folder::new();
    let ui = window(&folder.path(), None);
    ui.invoke_insert(0);
    let before = ui.get_selection().left;
    assert_ne!(before, 135.);
    ui.invoke_stage_edit(Field::X, "135".into());
    until_copied(&folder.path());
    assert_eq!(ui.get_selection().left, before, "it is still typed");
    let kept = read_copy(&folder.path());
    assert_eq!(kept.pages()[0].nodes[0].bounds.x, 135.);

    // This is no number. The rest is kept, and the window has to say it.
    ui.invoke_stage_edit(Field::X, "13x".into());
    assert!(!ui.invoke_keep_now(60_000));
    assert_eq!(read_copy(&folder.path()).pages()[0].nodes.len(), 1);
    ui.invoke_discard();
    assert!(copies(&folder.path()).is_empty());
}

/// Nothing else is unsaved while the label of a connector is written on the drawing.
#[test]
fn a_label_that_is_still_typed_is_in_the_regular_copy() {
    const LINE: &str = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" value="Box" vertex="1" parent="1"><mxGeometry x="150" y="150" width="200" height="140" as="geometry"/></mxCell><mxCell id="e" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="150" y="500" as="sourcePoint"/><mxPoint x="600" y="500" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("line.drawio");
    std::fs::write(&file, LINE).unwrap();
    let folder = Folder::new();
    let ui = window(&folder.path(), Some(&file));
    let position = LogicalPosition::new(
        ui.get_sheet_x() + 375. * ui.get_scale(),
        ui.get_sheet_y() + 500. * ui.get_scale(),
    );
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
    assert!(ui.get_selection().edge);
    let type_text = |text: &str| {
        for letter in text.chars() {
            let text = SharedString::from(letter);
            let window = ui.window();
            window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            window.dispatch_event(WindowEvent::KeyReleased { text });
        }
    };
    type_text("Yes");
    assert!(ui.get_typing_open());
    until_copied(&folder.path());
    assert!(ui.get_typing_open(), "the window goes on as before");
    assert_eq!(read_copy(&folder.path()).pages()[0].edges[0].label, "Yes");

    // Without the label there is nothing to keep.
    press(&ui, Key::Escape);
    assert!(!ui.get_typing_open() && !ui.get_dirty());
    wait(2_000);
    assert!(copies(&folder.path()).is_empty());

    // The end of the session puts it on the line, as closing the window does.
    type_text("No");
    assert!(ui.invoke_keep_now(60_000));
    assert_eq!(read_copy(&folder.path()).pages()[0].edges[0].label, "No");
    ui.invoke_discard();
}

/// A place on the page, in the window.
fn on_page(ui: &EditorWindow, (x, y): (f32, f32)) -> LogicalPosition {
    let scale = ui.get_scale();
    LogicalPosition::new(ui.get_sheet_x() + x * scale, ui.get_sheet_y() + y * scale)
}

fn point(ui: &EditorWindow, at: (f32, f32), down: Option<bool>) {
    let (position, button) = (on_page(ui, at), PointerEventButton::Left);
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    match down {
        Some(true) => window.dispatch_event(WindowEvent::PointerPressed { position, button }),
        Some(false) => window.dispatch_event(WindowEvent::PointerReleased { position, button }),
        None => {}
    }
}

/// Save what the window has now, so that nothing but the next thing is unsaved.
fn save_as(ui: &EditorWindow, dir: &tempfile::TempDir, folder: &Path) -> DiagramSession {
    let file = dir.path().join("saved.drawio");
    ui.invoke_write_file(file.to_string_lossy().as_ref().into(), false);
    assert!(!ui.get_dirty(), "{}", ui.get_error());
    assert!(copies(folder).is_empty());
    DiagramSession::from_drawio(&std::fs::read(&file).unwrap()).unwrap()
}

#[test]
fn a_cell_that_is_still_typed_is_in_the_regular_copy() {
    let dir = tempfile::tempdir().unwrap();
    let folder = Folder::new();
    let ui = window(&folder.path(), None);
    ui.invoke_place_shape("table".into(), false, 0., 0.);
    let saved = save_as(&ui, &dir, &folder.path());
    let page = &saved.pages()[0];
    let is_table = |id| page.table_part(id).is_some_and(|part| part.row.is_none());
    let table = page.nodes.iter().find(|n| is_table(n.id)).unwrap().id;
    let cell = page.table_cells(page.table_rows(table)[1])[1];
    let cell = page.nodes.iter().find(|n| n.id == cell).unwrap();
    assert_eq!(cell.label, "name");
    let at = cell.bounds.center();
    // Not a double click with what came before.
    wait(2_000);
    for _ in 0..2 {
        point(&ui, at, Some(true));
        point(&ui, at, Some(false));
    }
    assert!(ui.get_typing_open());
    for letter in "email".chars() {
        let text = SharedString::from(letter);
        let window = ui.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }
    until_copied(&folder.path());
    assert!(ui.get_typing_open() && !ui.get_dirty(), "it is still typed");
    let kept = read_copy(&folder.path());
    let has = |label: &str| kept.pages()[0].nodes.iter().any(|n| n.label == label);
    assert!(has("email") && !has("name"));
    ui.invoke_discard();
}

#[test]
fn a_picture_that_is_being_cropped_is_so_in_the_regular_copy() {
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("site.png");
    let mut pixels = rosoom_render::sk::Pixmap::new(300, 200).unwrap();
    pixels.fill(rosoom_render::sk::Color::from_rgba8(60, 120, 180, 255));
    pixels.save_png(&picture).unwrap();
    let folder = Folder::new();
    let ui = window(&folder.path(), None);
    let at = on_page(&ui, (250., 200.));
    let files = vec![SharedString::from(picture.to_str().unwrap())];
    ui.invoke_drop_files(
        slint::ModelRc::new(slint::VecModel::from(files)),
        at.x,
        at.y,
    );
    let start = std::time::Instant::now();
    while ui.get_importing() {
        assert!(start.elapsed().as_secs() < 30);
        std::thread::sleep(std::time::Duration::from_millis(2));
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
        slint::platform::update_timers_and_animations();
    }
    let saved = save_as(&ui, &dir, &folder.path());
    let whole = saved.pages()[0].nodes[0].bounds;
    assert!(ui.get_selection().picture, "{}", ui.get_error());

    ui.invoke_command(Command::Crop);
    assert!(ui.get_cropping());
    let corner = (whole.x + whole.w, whole.y + whole.h);
    let to = (corner.0 - 100., corner.1 - 50.);
    wait(2_000);
    point(&ui, corner, Some(true));
    point(&ui, ((corner.0 + to.0) / 2., (corner.1 + to.1) / 2.), None);
    point(&ui, to, Some(false));
    until_copied(&folder.path());
    assert!(ui.get_cropping() && !ui.get_dirty(), "it goes on");
    let kept = read_copy(&folder.path()).pages()[0].nodes[0].bounds;
    let is_near = |a: f32, b: f32| (a - b).abs() < 1.;
    assert!(is_near(kept.w, whole.w - 100.), "{kept:?} {whole:?}");
    assert!(is_near(kept.h, whole.h - 50.), "{kept:?} {whole:?}");
    ui.invoke_discard();
}

#[test]
fn a_file_that_changed_since_is_not_replaced_without_a_question() {
    let (_dir, file, left) = crashed();
    std::fs::write(&file, b"another version").unwrap();
    let ui = window(&left.path(), None);
    press(&ui, Key::Return);
    ui.invoke_quick_save(false);
    let question = ui.get_save_warning();
    assert!(question.contains("changed on disk"), "{question}");
    assert_eq!(std::fs::read(&file).unwrap(), b"another version");
    assert!(ui.get_dirty() && copies(&left.path()).len() == 1);
}

#[test]
fn later_keeps_the_copy_and_delete_removes_it() {
    let (dir, file, left) = crashed();
    let other = plan(&dir, "other.drawio");
    let ui = window(&left.path(), Some(&other));
    assert!(!ui.get_work_offered(), "it belongs to another file");
    drop(ui);
    let ui = window(&left.path(), Some(&file));
    assert!(ui.get_work_offered() && ui.get_asking());
    press(&ui, Key::Escape);
    assert!(!ui.get_work_offered() && !ui.get_dirty());
    assert_eq!(copies(&left.path()).len(), 1);
    wait(10_000);
    assert!(!ui.get_work_offered(), "it asks once");
    drop(ui);

    let ui = window(&left.path(), None);
    assert!(ui.get_work_offered());
    for key in [Key::Tab, Key::Tab, Key::Return] {
        press(&ui, key);
    }
    assert!(!ui.get_work_offered() && !ui.get_dirty());
    assert!(copies(&left.path()).is_empty());
}

/// A window shows one file after the other. What was left of the next one is offered, and
/// a copy never outlives the work that it is of.
#[test]
fn opening_another_file_looks_for_its_copy() {
    let (dir, file, left) = crashed();
    let other = plan(&dir, "other.drawio");
    let ui = window(&left.path(), Some(&other));
    change(&ui);
    assert!(ui.invoke_keep_now(60_000));
    assert_eq!(copies(&left.path()).len(), 2);
    ui.invoke_open_file(file.to_string_lossy().as_ref().into());
    wait(1);
    assert_eq!(ui.get_doc_name(), "plan.drawio");
    assert_eq!(copies(&left.path()).len(), 1);
    assert!(ui.get_work_offered());
    press(&ui, Key::Return);
    assert!(ui.get_dirty() && ui.get_page() == 1);
    assert_eq!(shapes(&copies(&left.path())[0]), [1, 2]);
}

#[test]
fn after_a_copy_that_cannot_be_read_the_next_one_is_offered() {
    let folder = Folder::new();
    leave_two(&folder.path());
    let ui = window(&folder.path(), None);
    let first = ui.get_offer_when();
    press(&ui, Key::Return);
    let text = ui.get_error();
    assert!(text.contains("could not be restored"), "{text}");
    assert!(ui.get_work_offered() && !ui.get_dirty());
    assert_ne!(ui.get_offer_when(), first);
    press(&ui, Key::Return);
    assert!(!ui.get_work_offered() && ui.get_dirty());
    assert_eq!(copies(&folder.path()).len(), 2, "both are still there");
}

#[test]
fn after_later_the_next_copy_is_offered() {
    let folder = Folder::new();
    leave_two(&folder.path());
    let ui = window(&folder.path(), None);
    let first = ui.get_offer_when();
    press(&ui, Key::Escape);
    assert!(ui.get_work_offered() && !ui.get_dirty());
    assert_ne!(ui.get_offer_when(), first);
    press(&ui, Key::Escape);
    assert!(!ui.get_work_offered());
    wait(10_000);
    assert!(!ui.get_work_offered(), "it asks once for each");
    assert_eq!(copies(&folder.path()).len(), 2);
}

#[test]
fn only_one_window_offers_a_copy() {
    let (_dir, _file, left) = crashed();
    let first = window(&left.path(), None);
    let second = window(&left.path(), None);
    assert!(first.get_work_offered() && !second.get_work_offered());
}

/// The first format. Every later version has to read it.
#[test]
fn copies_of_the_first_format_are_read() {
    let folder = Folder::new();
    leave(&folder.path(), NOTE);
    let ui = window(&folder.path(), None);
    assert!(ui.get_work_offered() && ui.get_offer_name().is_empty());
    let note = ui.get_offer_note();
    assert!(
        note.contains("formatting") && note.contains("does not show"),
        "{note}"
    );
    // The language changes while it is on offer.
    speak(true);
    wait(1);
    let arabic = ui.get_offer_note();
    assert!(arabic.contains("رسوم"), "{arabic}");
    speak(false);
    wait(1);
    assert_eq!(ui.get_offer_note(), note);

    press(&ui, Key::Return);
    assert!(ui.get_dirty() && !ui.get_can_replace());
    assert_eq!((ui.get_page(), ui.get_zoom()), (1, 1.5));
    ui.invoke_save_as();
    let hint = ui.get_file_hint();
    assert!(
        hint.contains("does not show") && hint.contains("formatting"),
        "{hint}"
    );
    ui.set_dialog_open(false);
    ui.invoke_answer_offer(RecoveredAnswer::Restore);
    assert_eq!(ui.get_page(), 1, "there is no other one");
}

#[test]
fn missing_shapes_are_named_in_the_offer_and_in_every_save() {
    let dir = tempfile::tempdir().unwrap();
    let folder = Folder::new();
    leave(
        &folder.path(),
        &NOTE.replace("lost formatting unshown", "lost shapes"),
    );
    let ui = window(&folder.path(), None);
    let note = ui.get_offer_note();
    assert!(note.contains("Some shapes are missing"), "{note}");
    press(&ui, Key::Return);
    ui.invoke_save_as();
    let hint = ui.get_file_hint();
    assert!(hint.contains("lacks some shapes"), "{hint}");
    let file = dir.path().join("new.drawio");
    ui.invoke_write_file(file.to_string_lossy().as_ref().into(), false);
    assert_eq!(ui.get_error(), "");
    assert!(!ui.get_file_hint().contains("lacks some shapes"));
}

#[test]
fn a_copy_from_a_newer_version_stays_as_it_is() {
    let folder = Folder::new();
    let note = NOTE.replace("format 1", "format 99");
    let copy = leave(&folder.path(), &note);
    let ui = window(&folder.path(), None);
    assert!(!ui.get_work_offered());
    wait(2_000);
    let text = ui.get_error();
    assert!(text.contains("newer version of Rosoom"), "{text}");
    ui.invoke_discard();
    assert_eq!(std::fs::read(&copy).unwrap(), PLAN.as_bytes());
    let kept = std::fs::read_to_string(copy.with_extension("txt")).unwrap();
    assert_eq!(kept, note);
}

#[test]
fn a_folder_that_cannot_be_written_is_told_once() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    std::fs::write(&file, "").unwrap();
    let ui = window(&file.join("recovery"), None);
    wait(2_000);
    let text = ui.get_error();
    assert!(text.starts_with("No recovery copy can be kept"), "{text}");
    ui.set_error("".into());
    change(&ui);
    assert!(
        !ui.invoke_keep_now(1_000),
        "nothing is kept, and it says so"
    );
    wait(20_000);
    assert_eq!(ui.get_error(), "");
}

#[test]
fn work_without_a_place_for_a_copy_is_not_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    std::fs::write(&file, "").unwrap();
    let ui = window(&file.join("recovery"), None);
    change(&ui);
    assert!(!ui.invoke_keep_now(60_000));
}

#[test]
fn copies_that_fail_again_are_told_again() {
    let folder = Folder::new();
    let ui = window(&folder.path(), None);
    let mut files = std::fs::read_dir(folder.path()).unwrap().flatten();
    // Something is where the note of the copy goes.
    let taken = files.next().unwrap().path().with_extension("txt");
    for _ in 0..2 {
        std::fs::create_dir(&taken).unwrap();
        change(&ui);
        for _ in 0..2 {
            assert!(!ui.invoke_keep_now(60_000));
            wait(2_000);
        }
        let told = ui.get_error();
        assert!(told.starts_with("No recovery copy can be kept"), "{told}");
        ui.set_error("".into());
        wait(2_000);
        assert_eq!(ui.get_error(), "", "once is enough");
        std::fs::remove_dir(&taken).unwrap();
        assert!(ui.invoke_keep_now(60_000));
        wait(2_000);
        std::fs::remove_file(&taken).unwrap();
    }
    ui.invoke_discard();
}

/// A desktop can take the display away, and nobody is asked.
#[test]
fn a_window_that_ends_by_itself_leaves_a_last_copy() {
    let folder = Folder::new();
    let ui = window(&folder.path(), None);
    change(&ui);
    keep_last_copy(&ui);
    assert_eq!(copies(&folder.path()).len(), 1);
    ui.invoke_discard();
    keep_last_copy(&ui);
    assert!(copies(&folder.path()).is_empty(), "it was discarded");
}
