// SPDX-License-Identifier: MPL-2.0
//! Pictures from files, cropping and even resizing, with real pointer and keys.
use rosoom_core::{Box2, edit::DiagramSession};
use rosoom_slint::{Command, EditorWindow, Field, editor};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, ModelRc, SharedString, VecModel,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
};

struct Hand {
    ui: EditorWindow,
    dir: tempfile::TempDir,
}

impl Hand {
    fn new() -> Self {
        // A test can open more windows than one.
        thread_local!(static READY: Cell<bool> = const { Cell::new(false) });
        if !READY.replace(true) {
            i_slint_backend_testing::init_no_event_loop();
        }
        let ui = editor(None).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);
        Self {
            ui,
            dir: tempfile::tempdir().unwrap(),
        }
    }
    /// With one picture of 300 by 200 at 100, 100, selected.
    fn with_picture() -> Self {
        let hand = Self::new();
        let file = hand.png("site.png", 300, 200);
        hand.drop(&[&file], 250., 200.);
        assert!(hand.ui.get_error().is_empty(), "{}", hand.ui.get_error());
        hand.is_at(Box2::new(100., 100., 300., 200.));
        hand
    }
    fn png(&self, name: &str, w: u32, h: u32) -> PathBuf {
        let mut pix = rosoom_render::sk::Pixmap::new(w, h).unwrap();
        pix.fill(rosoom_render::sk::Color::from_rgba8(60, 120, 180, 255));
        let path = self.dir.path().join(name);
        pix.save_png(&path).unwrap();
        path
    }
    fn at(&self, x: f32, y: f32) -> LogicalPosition {
        let ui = &self.ui;
        LogicalPosition::new(
            ui.get_sheet_x() + x * ui.get_scale(),
            ui.get_sheet_y() + y * ui.get_scale(),
        )
    }
    /// Drop files at a place on the page.
    fn drop(&self, files: &[&Path], x: f32, y: f32) {
        let at = self.at(x, y);
        let files: Vec<SharedString> = files.iter().map(|f| f.to_str().unwrap().into()).collect();
        self.ui
            .invoke_drop_files(ModelRc::new(VecModel::from(files)), at.x, at.y);
        self.finish_import();
    }
    fn finish_import(&self) {
        let ui = &self.ui;
        let start = std::time::Instant::now();
        while ui.get_importing() {
            assert!(start.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(2));
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
            slint::platform::update_timers_and_animations();
        }
    }
    fn hover(&self, x: f32, y: f32) {
        let position = self.at(x, y);
        self.ui
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position });
    }
    fn button(&self, x: f32, y: f32, down: bool) {
        self.hover(x, y);
        let position = self.at(x, y);
        let button = PointerEventButton::Left;
        self.ui.window().dispatch_event(if down {
            WindowEvent::PointerPressed { position, button }
        } else {
            WindowEvent::PointerReleased { position, button }
        });
    }
    fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        self.button(from.0, from.1, true);
        self.hover((from.0 + to.0) / 2., (from.1 + to.1) / 2.);
        self.hover(to.0, to.1);
        self.button(to.0, to.1, false);
    }
    fn down(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.ui
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text });
    }
    fn up(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.ui
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
    fn key(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.down(text.clone());
        self.up(text);
    }
    fn is_at(&self, want: Box2) {
        let s = self.ui.get_selection();
        for (got, want) in [
            (s.left, want.x),
            (s.top, want.y),
            (s.w, want.w),
            (s.h, want.h),
        ] {
            assert!((got - want).abs() < 0.6, "{s:?} is not at {want:?}");
        }
    }
    fn part(&self) -> Box2 {
        let b = self.ui.get_crop_part();
        Box2::new(b.left, b.top, b.w, b.h)
    }
    /// What a file saved now holds.
    fn saved(&self) -> DiagramSession {
        let path = self.dir.path().join("saved.drawio");
        let _ = std::fs::remove_file(&path);
        self.ui
            .invoke_write_file(path.to_str().unwrap().into(), true);
        DiagramSession::from_drawio(&std::fs::read(&path).unwrap()).unwrap()
    }
}

#[test]
fn dropped_pictures_come_in_where_they_were_dropped() {
    let h = Hand::with_picture();
    let s = h.ui.get_selection();
    assert!(s.picture && s.keeps_ratio && !s.cropped && s.node, "{s:?}");
    assert_eq!(s.resource_type, "Picture");
    // Two at once are one step.
    let (a, b) = (h.png("a.png", 40, 40), h.png("b.PNG", 40, 40));
    h.drop(&[&a, &b], 600., 400.);
    assert_eq!(h.ui.get_nodes(), 3);
    assert_eq!(h.ui.get_boxes().row_count(), 2);
    h.ui.invoke_command(Command::Undo);
    assert_eq!(h.ui.get_nodes(), 1);
    let doc = h.saved();
    let page = &doc.pages()[0];
    assert!(page.crop_boxes(page.nodes[0].id).is_some());
}

#[test]
fn a_drop_beside_the_page_lands_in_the_middle() {
    let h = Hand::new();
    let file = h.png("a.png", 40, 40);
    let files = ModelRc::new(VecModel::from(vec![file.to_str().unwrap().into()]));
    h.ui.invoke_drop_files(files, -1., -1.);
    h.finish_import();
    let at = h.ui.invoke_view_centre();
    h.is_at(Box2::new(at.x - 20., at.y - 20., 40., 40.));
}

#[test]
fn a_file_that_is_no_picture_is_refused_by_name() {
    let h = Hand::new();
    let good = h.png("good.png", 40, 40);
    let bad = h.dir.path().join("bad.jpg");
    std::fs::write(&bad, "text").unwrap();
    h.drop(&[&bad, &good], 300., 300.);
    // The other one still comes in.
    assert_eq!(h.ui.get_nodes(), 1);
    assert!(h.ui.get_error().contains("bad.jpg"));
    let other = h.dir.path().join("notes.zip");
    std::fs::write(&other, "text").unwrap();
    h.drop(&[&other], 300., 300.);
    assert!(h.ui.get_error().contains("notes.zip"));
    assert_eq!(h.ui.get_nodes(), 1);
}

#[test]
fn a_dropped_diagram_opens_and_asks_about_changes_first() {
    let h = Hand::new();
    let file = h.dir.path().join("other.drawio");
    std::fs::write(
        &file,
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Other" parent="1" vertex="1"><mxGeometry x="40" y="40" width="100" height="40" as="geometry"/></mxCell></root></mxGraphModel>"#,
    )
    .unwrap();
    h.ui.invoke_insert(0);
    h.ui.invoke_insert(0);
    h.drop(&[&file], 300., 300.);
    assert!(h.ui.get_confirm_close());
    assert_eq!(h.ui.get_nodes(), 2);
    // Nothing falls behind the question.
    h.drop(&[&h.png("a.png", 9, 9)], 300., 300.);
    assert_eq!(h.ui.get_nodes(), 2);
    h.ui.invoke_discard();
    assert_eq!(h.ui.get_nodes(), 1);
    assert!(!h.ui.get_dirty() && !h.ui.get_confirm_close());
    assert!(h.ui.get_dropped_file().is_empty());
}

#[test]
fn pictures_grow_evenly_and_shift_or_the_lock_frees_them() {
    let h = Hand::with_picture();
    h.drag((400., 300.), (490., 310.));
    let s = h.ui.get_selection();
    assert!(s.w > 380. && (s.w / s.h - 1.5).abs() < 0.01, "{s:?}");
    h.ui.invoke_command(Command::Undo);
    // A side takes the other two along.
    h.drag((400., 200.), (460., 200.));
    let s = h.ui.get_selection();
    assert!((s.w / s.h - 1.5).abs() < 0.01 && s.h > 220., "{s:?}");
    h.ui.invoke_command(Command::Undo);
    // The panel too.
    h.ui.invoke_edit(Field::Width, "150".into());
    h.is_at(Box2::new(100., 100., 150., 100.));
    h.ui.invoke_command(Command::Undo);
    // Shift frees it once.
    h.down(Key::Shift);
    h.drag((400., 200.), (460., 200.));
    h.up(Key::Shift);
    let s = h.ui.get_selection();
    assert!(s.w > 340. && (s.h - 200.).abs() < 0.6, "{s:?}");
    h.ui.invoke_command(Command::Undo);
    // The lock frees it until it is locked again.
    h.ui.invoke_command(Command::KeepRatio);
    assert!(!h.ui.get_selection().keeps_ratio);
    h.ui.invoke_edit(Field::Width, "150".into());
    h.is_at(Box2::new(100., 100., 150., 200.));
}

#[test]
fn any_shape_can_be_locked() {
    let h = Hand::new();
    h.ui.invoke_insert(0);
    h.ui.invoke_insert(2);
    assert!(!h.ui.get_selection().keeps_ratio);
    h.ui.invoke_command(Command::SelectAll);
    h.ui.invoke_command(Command::KeepRatio);
    assert!(h.ui.get_selection().keeps_ratio);
    assert!(h.saved().pages()[0].nodes.iter().all(|n| n.keeps_ratio()));
    h.ui.invoke_command(Command::Undo);
    h.ui.invoke_command(Command::SelectAll);
    assert!(!h.ui.get_selection().keeps_ratio);
}

#[test]
fn crop_with_the_pointer() {
    let h = Hand::with_picture();
    h.ui.invoke_command(Command::Crop);
    assert!(h.ui.get_cropping());
    h.drag((400., 300.), (300., 250.));
    let part = h.part();
    assert!(
        (part.w - 200.).abs() < 1. && (part.h - 150.).abs() < 1.,
        "{part:?}"
    );
    // The part moves, but not out of the picture.
    h.drag((200., 150.), (900., 160.));
    let part = h.part();
    assert!(
        (part.x - 200.).abs() < 1. && (part.y - 110.).abs() < 1.,
        "{part:?}"
    );
    h.is_at(part);
    // Nothing is in the drawing yet.
    assert!(!h.ui.get_selection().cropped);
    h.key(Key::Return);
    assert!(!h.ui.get_cropping());
    assert!(h.ui.get_selection().cropped);
    h.is_at(part);
    let doc = h.saved();
    let page = &doc.pages()[0];
    let (whole, shown) = page.crop_boxes(page.nodes[0].id).unwrap();
    assert!((whole.x - 100.).abs() < 0.6 && (whole.w - 300.).abs() < 0.6);
    assert!((shown.x - part.x).abs() < 0.6 && (shown.w - part.w).abs() < 0.6);
    // One step, and all of it can come back.
    h.ui.invoke_command(Command::ResetCrop);
    h.is_at(Box2::new(100., 100., 300., 200.));
    h.ui.invoke_command(Command::Undo);
    h.is_at(part);
    h.ui.invoke_command(Command::Undo);
    h.is_at(Box2::new(100., 100., 300., 200.));
}

#[test]
fn crop_puts_the_brush_away() {
    let h = Hand::with_picture();
    h.ui.invoke_command(Command::KeepPainting);
    assert_eq!(h.ui.get_painting(), 2);
    h.ui.invoke_command(Command::Crop);
    assert!(h.ui.get_cropping());
    assert_eq!(h.ui.get_painting(), 0);
}

#[test]
fn escape_leaves_the_picture_and_a_click_beside_it_applies() {
    let h = Hand::with_picture();
    h.ui.invoke_command(Command::Crop);
    h.drag((100., 200.), (200., 200.));
    h.key(Key::Escape);
    assert!(!h.ui.get_cropping());
    h.is_at(Box2::new(100., 100., 300., 200.));
    h.ui.invoke_command(Command::Crop);
    h.drag((100., 200.), (200., 200.));
    h.button(600., 500., true);
    h.button(600., 500., false);
    assert!(!h.ui.get_cropping() && !h.ui.get_selection().node);
    let doc = h.saved();
    assert!((doc.pages()[0].nodes[0].bounds.w - 200.).abs() < 1.);
}

#[test]
fn crop_with_the_keys() {
    let h = Hand::with_picture();
    h.ui.invoke_focus_editor();
    h.ui.invoke_command(Command::Crop);
    h.down(Key::Shift);
    for _ in 0..10 {
        h.key(Key::LeftArrow);
    }
    h.key(Key::UpArrow);
    h.up(Key::Shift);
    h.key(Key::RightArrow);
    h.is_at(Box2::new(103., 100., 270., 197.));
    let told = h.ui.get_selection_text();
    assert!(told.contains("90%") && told.contains("Escape"), "{told}");
    h.key(Key::Return);
    h.is_at(Box2::new(103., 100., 270., 197.));
    // The keys work on the drawing again.
    h.key(Key::Escape);
    assert!(!h.ui.get_selection().node);
}

#[test]
fn the_crop_button_applies_and_saving_does_too() {
    let h = Hand::with_picture();
    h.ui.invoke_command(Command::Crop);
    h.drag((400., 200.), (300., 200.));
    h.ui.invoke_command(Command::Crop);
    assert!(!h.ui.get_cropping() && h.ui.get_selection().cropped);
    h.ui.invoke_command(Command::Crop);
    h.drag((200., 300.), (200., 200.));
    let doc = h.saved();
    assert!(!h.ui.get_cropping());
    let b = doc.pages()[0].nodes[0].bounds;
    assert!((b.w - 200.).abs() < 1. && (b.h - 100.).abs() < 1., "{b:?}");
}

#[test]
fn only_a_picture_can_be_cropped() {
    let h = Hand::new();
    h.ui.invoke_insert(0);
    assert!(!h.ui.get_selection().picture);
    h.ui.invoke_command(Command::Crop);
    assert!(!h.ui.get_cropping());
    assert_eq!(h.ui.get_nodes(), 1);
}

#[test]
fn the_keys_go_to_the_picture_after_the_crop_button() {
    let h = Hand::with_picture();
    // As with the pointer: the button is pressed, and has the keys then.
    let button = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&h.ui, "Crop")
        .next()
        .expect("the button of the inspector");
    button.invoke_accessible_default_action();
    assert!(h.ui.get_cropping());
    h.down(Key::Shift);
    h.key(Key::LeftArrow);
    h.up(Key::Shift);
    h.is_at(Box2::new(100., 100., 297., 200.));
    h.key(Key::Escape);
    assert!(!h.ui.get_cropping());
    h.is_at(Box2::new(100., 100., 300., 200.));
}

fn svg(h: &Hand, name: &str, inside: &str) -> PathBuf {
    let path = h.dir.path().join(name);
    let text =
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20">{inside}</svg>"#);
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn svg_files_of_other_programs_come_in() {
    let h = Hand::new();
    let styled = svg(
        &h,
        "styled.svg",
        r#"<style>.a{fill:red}</style><rect class="a" width="30" height="20"/>"#,
    );
    let masked = svg(
        &h,
        "masked.svg",
        r##"<clipPath id="c"><circle cx="15" cy="10" r="8"/></clipPath><rect clip-path="url(#c)" width="30" height="20" fill="blue"/>"##,
    );
    h.drop(&[&styled, &masked], 300., 300.);
    assert_eq!(h.ui.get_error(), "");
    assert_eq!(h.ui.get_nodes(), 2);
    let doc = h.saved();
    for node in &doc.pages()[0].nodes {
        assert_eq!((node.bounds.w, node.bounds.h), (30., 20.));
    }
}

#[test]
fn an_svg_that_cannot_be_read_says_what_to_do() {
    let h = Hand::new();
    let file = svg(
        &h,
        "web.svg",
        r#"<image href="https://example.com/a.png" width="30" height="20"/>"#,
    );
    h.drop(&[&file], 300., 300.);
    assert_eq!(h.ui.get_nodes(), 0);
    let told = h.ui.get_error();
    assert!(told.contains("web.svg") && told.contains("PNG"), "{told}");
    h.ui.set_rtl(true);
    h.drop(&[&file], 300., 300.);
    assert!(h.ui.get_error().contains("PNG"));
}

/// A picture in a drawing that is saved, while it is being cropped.
fn cropping_a_saved_picture(changes: bool) -> Hand {
    let h = Hand::with_picture();
    let file = h.dir.path().join("plan.drawio");
    h.ui.invoke_write_file(file.to_str().unwrap().into(), false);
    assert!(!h.ui.get_dirty(), "{}", h.ui.get_error());
    h.ui.invoke_command(Command::Crop);
    assert!(h.ui.get_cropping());
    if changes {
        h.drag((400., 300.), (300., 250.));
    }
    assert!(!h.ui.get_dirty() && !h.ui.get_selection().cropped);
    h
}

#[test]
fn closing_asks_about_a_crop_that_is_not_finished() {
    let h = cropping_a_saved_picture(true);
    h.ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(h.ui.window().is_visible() && h.ui.get_confirm_close());
    assert!(h.ui.get_dirty() && h.ui.get_selection().cropped);

    // Nothing is cropped yet: nothing to ask about.
    let h = cropping_a_saved_picture(false);
    h.ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(!h.ui.window().is_visible() && !h.ui.get_confirm_close());
}

#[test]
fn opening_another_file_asks_about_a_crop_that_is_not_finished() {
    for changes in [true, false] {
        let h = cropping_a_saved_picture(changes);
        let picks = std::rc::Rc::new(Cell::new(0));
        let seen = picks.clone();
        h.ui.on_pick_file(move || seen.set(seen.get() + 1));
        h.ui.invoke_open_document();
        assert_eq!(h.ui.get_confirm_close(), changes);
        assert_eq!(picks.get(), i32::from(!changes));
    }
}

#[test]
fn escape_discards_the_entire_pending_drop() {
    let h = Hand::new();
    let file = h.png("cancel.png", 300, 200);
    let files = vec![SharedString::from(file.to_str().unwrap()); 3];
    h.ui.invoke_drop_files(ModelRc::new(VecModel::from(files)), 100., 100.);
    assert!(h.ui.get_importing());
    h.key(Key::Escape);
    assert!(!h.ui.get_importing());
    h.drop(&[&file], 100., 100.);
    assert_eq!(h.ui.get_nodes(), 1);
    h.ui.invoke_command(Command::Undo);
    assert_eq!(h.ui.get_nodes(), 0);
}
