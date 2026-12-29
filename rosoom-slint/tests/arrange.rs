// SPDX-License-Identifier: MPL-2.0
//! Guides for even gaps and equal sizes, and the commands that arrange shapes,
//! with real pointer and keys.
use i_slint_backend_testing::ElementHandle;
use rosoom_core::Box2;
use rosoom_core::edit::{DiagramNode, DiagramSession};
use rosoom_slint::{Command, EditorWindow, Field, editor};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};

struct Hand(EditorWindow);

impl Hand {
    /// Shapes with these names and boxes; `kind` as in the insert commands.
    fn new(shapes: &[(&str, i32, [i32; 4])]) -> Self {
        // Once per thread, so that one test can open several windows.
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let ui = editor(None).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);
        for (name, kind, [x, y, w, h]) in shapes {
            ui.invoke_insert(*kind);
            for (field, value) in [
                (Field::Width, w),
                (Field::Height, h),
                (Field::X, x),
                (Field::Y, y),
            ] {
                ui.invoke_edit(field, value.to_string().into());
            }
            ui.invoke_edit(Field::Label, (*name).into());
        }
        assert!(ui.get_error().is_empty(), "{}", ui.get_error());
        let hand = Self(ui);
        // An empty place, which also brings the keys to the drawing.
        hand.button(930., 610., true);
        hand.button(930., 610., false);
        assert!(!hand.0.get_selection().node);
        hand
    }
    /// A and B lie on each other, C is far from both.
    fn three() -> Self {
        Self::new(&[
            ("A", 0, [100, 100, 100, 50]),
            ("B", 0, [150, 120, 140, 70]),
            ("C", 0, [500, 300, 80, 90]),
        ])
    }
    fn at(&self, x: f32, y: f32) -> LogicalPosition {
        let ui = &self.0;
        LogicalPosition::new(
            ui.get_sheet_x() + x * ui.get_scale(),
            ui.get_sheet_y() + y * ui.get_scale(),
        )
    }
    fn hover(&self, x: f32, y: f32) {
        let position = self.at(x, y);
        self.0
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position });
    }
    fn button(&self, x: f32, y: f32, down: bool) {
        self.hover(x, y);
        let position = self.at(x, y);
        let button = PointerEventButton::Left;
        self.0.window().dispatch_event(if down {
            WindowEvent::PointerPressed { position, button }
        } else {
            WindowEvent::PointerReleased { position, button }
        });
    }
    /// Hold the button at the first place and go to the second.
    fn pull(&self, from: (f32, f32), to: (f32, f32)) {
        self.button(from.0, from.1, true);
        self.hover((from.0 + to.0) / 2., (from.1 + to.1) / 2.);
        self.hover(to.0, to.1);
    }
    fn chord(&self, keys: &[SharedString]) {
        let window = self.0.window();
        for text in keys {
            window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        }
        for text in keys.iter().rev() {
            window.dispatch_event(WindowEvent::KeyReleased { text: text.clone() });
        }
    }
    /// What a file saved now holds.
    fn text(&self) -> String {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rosoom-arrange-{}-{n}.drawio", std::process::id()));
        self.0
            .invoke_write_file(path.to_str().unwrap().into(), true);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        text
    }
    fn node(&self, name: &str) -> DiagramNode {
        let doc = DiagramSession::from_drawio(self.text().as_bytes()).unwrap();
        let mut nodes = doc.pages()[0].nodes.iter();
        nodes.find(|n| n.label == name).unwrap().clone()
    }
    fn is_at(&self, name: &str, want: [f32; 4]) {
        let b = self.node(name).bounds;
        for (got, want) in [b.x, b.y, b.w, b.h].into_iter().zip(want) {
            assert!((got - want).abs() < 0.6, "{name} {b:?} is not at {want:?}");
        }
    }
    fn measures(&self) -> Vec<(f32, bool)> {
        let all = self.0.get_measures();
        all.iter().map(|m| (m.length.round(), m.down)).collect()
    }
    /// The button with this name in the panel.
    fn press(&self, label: &str) {
        let e = self.find(label);
        let (p, s) = (e.absolute_position(), e.size());
        let position = LogicalPosition::new(p.x + s.width / 2., p.y + s.height / 2.);
        let (window, button) = (self.0.window(), PointerEventButton::Left);
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    }
    fn find(&self, label: &str) -> ElementHandle {
        ElementHandle::find_by_accessible_label(&self.0, label)
            .find(|e| e.size().width > 0.)
            .unwrap_or_else(|| panic!("no button named {label}"))
    }
}

fn plain(key: &str) -> Vec<SharedString> {
    vec![Key::Alt.into(), key.into()]
}
fn shifted(key: &str) -> Vec<SharedString> {
    vec![Key::Alt.into(), Key::Shift.into(), key.into()]
}
fn flip_keys(key: &str) -> Vec<SharedString> {
    vec![Key::Control.into(), Key::Shift.into(), key.into()]
}
fn control(key: &str) -> Vec<SharedString> {
    vec![Key::Control.into(), key.into()]
}

#[test]
fn a_moved_shape_stops_at_an_even_gap() {
    let h = Hand::new(&[
        ("A", 0, [100, 100, 100, 50]),
        ("B", 0, [300, 100, 100, 50]),
        ("C", 0, [620, 100, 100, 50]),
    ]);
    // Three pixels past the place, and lower than the others.
    h.pull((670., 125.), (553., 162.));
    assert_eq!(h.measures(), [(100., false), (100., false)]);
    h.button(553., 162., false);
    assert!(h.measures().is_empty(), "the guide goes with the drag");
    h.is_at("C", [500., 137., 100., 50.]);
    // One step.
    h.0.invoke_command(Command::Undo);
    h.is_at("C", [620., 100., 100., 50.]);
    // Without guides it stays where it was dropped.
    h.0.set_guides(false);
    h.pull((670., 130.), (553., 167.));
    assert!(h.measures().is_empty());
    h.button(553., 167., false);
    h.is_at("C", [503., 137., 100., 50.]);
}

#[test]
fn the_edge_of_the_page_has_a_guide_too() {
    let h = Hand::new(&[("A", 0, [0, 100, 100, 50]), ("B", 0, [300, 300, 60, 50])]);
    h.pull((330., 325.), (33., 325.));
    assert_eq!(h.0.get_guide_x(), 0.);
    h.button(33., 325., false);
    h.is_at("B", [0., 300., 60., 50.]);
    assert!(h.0.get_guide_x() < -900_000.);
}

#[test]
fn a_side_stops_at_the_size_of_another_shape() {
    let h = Hand::new(&[("A", 0, [100, 100, 100, 50]), ("D", 0, [130, 300, 160, 90])]);
    h.button(210., 345., true);
    h.button(210., 345., false);
    h.pull((290., 390.), (233., 390.));
    assert_eq!(h.measures(), [(100., false), (100., false)]);
    // Escape leaves it as it was.
    h.chord(&[Key::Escape.into()]);
    assert!(h.measures().is_empty());
    h.button(233., 390., false);
    h.is_at("D", [130., 300., 160., 90.]);
}

#[test]
fn every_key_is_one_step_in_both_scripts() {
    type Keys = fn(&str) -> Vec<SharedString>;
    let all: [(Keys, &[&str]); 11] = [
        (plain, &["7"]),
        (plain, &["8"]),
        (plain, &["9"]),
        (plain, &["0"]),
        (shifted, &["H", "أ"]),
        (shifted, &["V", "{"]),
        (shifted, &["S", "ٍ"]),
        (flip_keys, &["H", "أ"]),
        (control, &["j", "ت"]),
        (control, &["l", "م"]),
        (control, &["r", "ق"]),
    ];
    let h = Hand::three();
    let before = h.text();
    for (keys, letters) in all {
        let mut after = Vec::new();
        for letter in letters {
            // On an Arabic keyboard, V types a bracket with Shift.
            let place = if *letter == "{" { "v" } else { "" };
            h.0.set_key_place(place.into());
            h.0.invoke_command(Command::SelectAll);
            h.chord(&keys(letter));
            assert!(h.0.get_error().is_empty(), "{}", h.0.get_error());
            after.push(h.text());
            assert_ne!(before, after[after.len() - 1], "{letter} does nothing");
            h.0.invoke_command(Command::Undo);
            assert_eq!(before, h.text(), "{letter} is not one step");
        }
        assert!(after.iter().all(|a| *a == after[0]), "{letters:?} differ");
    }
}

/// An English keyboard has the brackets beside P.
#[test]
fn a_bracket_key_does_not_arrange_shapes() {
    let h = Hand::three();
    let before = h.text();
    for all in [false, true] {
        if all {
            h.0.invoke_command(Command::SelectAll);
        } else {
            h.button(110., 110., true);
            h.button(110., 110., false);
        }
        for letter in ["[", "{"] {
            h.0.set_key_place("".into());
            h.chord(&shifted(letter));
            assert_eq!(before, h.text(), "{letter}");
        }
    }
}

#[test]
fn forward_and_backward_with_the_keys() {
    let order = |h: &Hand| {
        let doc = DiagramSession::from_drawio(h.text().as_bytes()).unwrap();
        let names = doc.pages()[0].nodes.iter().map(|n| n.label.clone());
        names.collect::<String>()
    };
    let h = Hand::three();
    // A lies under B; C touches neither.
    h.button(110., 110., true);
    h.button(110., 110., false);
    for (letter, want) in [("F", "BAC"), ("B", "ABC"), ("[", "BAC"), ("لآ", "ABC")] {
        // On an Arabic keyboard, F types a bracket with Shift.
        let place = if letter == "[" { "f" } else { "" };
        h.0.set_key_place(place.into());
        h.chord(&shifted(letter));
        assert_eq!(order(&h), want, "{letter}");
    }
    h.chord(&plain("f"));
    assert_eq!(order(&h), "BCA");
    h.chord(&plain("b"));
    assert_eq!(order(&h), "ABC");
}

#[test]
fn commands_that_cannot_work_change_nothing() {
    let h = Hand::new(&[("A", 0, [100, 100, 100, 50]), ("T", 6, [300, 300, 100, 40])]);
    let before = h.text();
    // Nothing selected, then two shapes, which is too few to space out.
    for keys in [plain("7"), plain("9"), shifted("F"), flip_keys("H")] {
        h.chord(&keys);
        assert_eq!(before, h.text());
    }
    h.0.invoke_command(Command::SelectAll);
    let s = h.0.get_selection();
    assert!(s.multiple && s.can_match && !s.can_spread);
    for keys in [plain("7"), plain("8"), shifted("H"), shifted("V")] {
        h.chord(&keys);
        assert_eq!(before, h.text());
    }
    assert_eq!(h.find("Same width").accessible_enabled(), Some(true));
    let spread = h.find("Distribute horizontally");
    assert_eq!(spread.accessible_enabled(), Some(false));
    // Letters are never mirrored.
    h.button(350., 320., true);
    h.button(350., 320., false);
    let s = h.0.get_selection();
    assert!(s.node && !s.multiple && !s.can_flip && s.can_turn);
    let flip = h.find("Flip horizontally");
    assert_eq!(flip.accessible_enabled(), Some(false));
    h.chord(&flip_keys("H"));
    assert_eq!(before, h.text());
    assert!(h.0.get_error().is_empty());
}

#[test]
fn left_is_left_in_arabic_too() {
    for (rtl, left, right) in [
        (false, "Turn left", "Turn right"),
        (true, "تدوير إلى اليسار", "تدوير إلى اليمين"),
    ] {
        let h = Hand::new(&[("A", 0, [400, 200, 100, 50])]);
        h.0.set_rtl(rtl);
        h.0.invoke_command(Command::SelectAll);
        h.press(left);
        assert_eq!(h.node("A").rotation_deg, 270., "{left}");
        h.press(right);
        h.press(right);
        assert_eq!(h.node("A").rotation_deg, 90., "{right}");
        // The panel shows it, and the shape keeps its middle.
        assert_eq!(h.0.get_selection().angle, 90.);
        h.is_at("A", [400., 200., 100., 50.]);
        let seen = h.node("A").seen_bounds();
        assert_eq!(seen, Box2::new(425., 175., 50., 100.));
    }
}

#[test]
fn the_command_field_runs_them() {
    let h = Hand::three();
    for (rtl, query) in [(false, "Same width"), (true, "العرض نفسه")] {
        h.0.set_rtl(rtl);
        h.0.invoke_command(Command::SelectAll);
        h.chord(&control("k"));
        for c in query.chars() {
            h.chord(&[c.into()]);
        }
        h.chord(&[Key::Return.into()]);
        h.is_at("B", [150., 120., 100., 70.]);
        h.is_at("C", [500., 300., 100., 90.]);
        h.0.invoke_command(Command::Undo);
        h.is_at("B", [150., 120., 140., 70.]);
    }
}

#[test]
fn arrow_controls_have_names_and_commit_one_edit() {
    let hand = Hand::new(&[]);
    let ui = &hand.0;
    ui.invoke_place_shape("singleArrow".into(), false, 0., 0.);
    hand.find("Head length");
    hand.find("Shaft width");
    let b = ui.get_selection();
    let start = (b.left + b.w * 0.8, b.top + b.h * 0.12);
    let end = (b.left + b.w * 0.6, start.1);
    hand.pull(start, end);
    hand.button(end.0, end.1, false);
    let head = ui.get_adjustments().row_data(0).unwrap();
    assert!((head.current - 0.4).abs() < 0.01);
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_adjustments().row_data(0).unwrap().current, 0.2);
    hand.chord(&control("k"));
    for c in "Adjust shape handles".chars() {
        hand.chord(&[c.into()]);
    }
    hand.chord(&[Key::Return.into()]);
    hand.chord(&[Key::RightArrow.into()]);
    assert!((ui.get_adjustments().row_data(0).unwrap().current - 0.21).abs() < 0.001);
    ui.invoke_adjust_shape("arrowSize".into(), 0.42);
    assert!(hand.text().contains("arrowSize=0.42;"));
    ui.invoke_command(Command::Undo);
    assert!(!hand.text().contains("arrowSize=0.42;"));
    ui.invoke_command(Command::Redo);
    ui.set_rtl(true);
    hand.find("طول الرأس");
    ui.invoke_command(Command::FlipAcross);
    let xml = hand.text();
    assert!(xml.contains("flipH=1;") && xml.contains("arrowSize=0.42;"));
}
