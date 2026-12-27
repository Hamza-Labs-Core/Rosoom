// SPDX-License-Identifier: MPL-2.0
//! Pools with lanes in the editor, with real pointer and key events.
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use rosoom_core::edit::{DiagramNode, DiagramPage, DiagramSession};
use rosoom_slint::{Command, EditorWindow, editor};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};

const LEFT: PointerEventButton = PointerEventButton::Left;

struct Hand(EditorWindow);

impl Hand {
    /// A window with one new pool.
    fn new(shape: &str, rtl: bool) -> Self {
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let ui = editor(None).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(rtl);
        ui.invoke_place_shape(shape.into(), false, 0., 0.);
        assert_eq!(ui.get_error(), "");
        assert_eq!(ui.get_selection().table, 4);
        Self(ui)
    }
    /// A window with this file.
    fn open(xml: &str) -> Self {
        let hand = Self::new("pool", false);
        let path =
            std::env::temp_dir().join(format!("rosoom-nested-{}.drawio", std::process::id()));
        std::fs::write(&path, xml).unwrap();
        let ui = editor(Some(&path)).unwrap();
        std::fs::remove_file(path).unwrap();
        drop(hand);
        ui.set_rtl(false);
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        Self(ui)
    }
    fn at(&self, (x, y): (f32, f32)) -> LogicalPosition {
        let ui = &self.0;
        LogicalPosition::new(
            ui.get_sheet_x() + x * ui.get_scale(),
            ui.get_sheet_y() + y * ui.get_scale(),
        )
    }
    fn hover(&self, p: (f32, f32)) {
        let position = self.at(p);
        self.0
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position });
    }
    fn press(&self, p: (f32, f32)) {
        self.hover(p);
        let (position, button) = (self.at(p), LEFT);
        self.0
            .window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
    }
    fn release(&self, p: (f32, f32)) {
        self.hover(p);
        let (position, button) = (self.at(p), LEFT);
        self.0
            .window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    }
    fn click(&self, p: (f32, f32)) {
        // Two slow clicks, not a double one.
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(2));
        self.press(p);
        self.release(p);
    }
    fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(2));
        self.press(from);
        self.hover(((from.0 + to.0) / 2., (from.1 + to.1) / 2.));
        self.release(to);
    }
    fn key(&self, text: impl Into<SharedString>) {
        let text = text.into();
        let window = self.0.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }
    fn with_control(&self, key: Key) {
        let window = self.0.window();
        let text: SharedString = Key::Control.into();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.key(key);
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }
    fn page(&self) -> DiagramPage {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rosoom-table-{}-{n}.drawio", std::process::id()));
        self.0
            .invoke_write_file(path.to_str().unwrap().into(), true);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        DiagramSession::from_drawio(&bytes).unwrap().pages()[0].clone()
    }
    fn said(&self) -> String {
        self.0
            .get_selection_text()
            .replace(['\u{2068}', '\u{2069}'], "")
    }
    fn button(&self, label: &str) {
        let button = ElementHandle::find_by_accessible_label(&self.0, label)
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .unwrap_or_else(|| panic!("no button {label}"));
        button.invoke_accessible_default_action();
    }
}

fn node(p: &DiagramPage, id: u64) -> &DiagramNode {
    p.nodes.iter().find(|n| n.id == id).unwrap()
}

fn lanes(p: &DiagramPage) -> Vec<u64> {
    p.pool_lanes(p.nodes[0].id)
}

fn names(p: &DiagramPage) -> Vec<String> {
    let names = lanes(p).into_iter().map(|id| node(p, id).label.clone());
    names.collect()
}

fn middle(p: &DiagramPage, lane: usize) -> (f32, f32) {
    node(p, lanes(p)[lane]).bounds.center()
}

#[test]
fn a_dragged_lane_takes_another_place_and_a_dragged_pool_takes_all_along() {
    let hand = Hand::new("pool", false);
    let p = hand.page();
    let (first, last) = (middle(&p, 0), middle(&p, 2));
    hand.key(Key::Escape);
    hand.click(first);
    assert_eq!(hand.0.get_selection().table, 4);
    hand.click(first);
    assert_eq!(hand.0.get_selection().table, 5);
    assert_eq!(hand.said(), "Lane 1 of 3 «Lane 1»");
    hand.drag(first, last);
    assert_eq!(names(&hand.page()), ["Lane 2", "Lane 3", "Lane 1"]);
    hand.key(Key::Escape);
    assert_eq!(hand.0.get_selection().table, 4);
    let before = hand.page().nodes[1].bounds;
    hand.drag(first, (first.0 + 40., first.1 + 40.));
    let after = hand.page().nodes[1].bounds;
    assert!(after.x > before.x && after.y > before.y);
}

#[test]
fn the_buttons_of_the_panel_change_the_lanes() {
    let hand = Hand::new("poolVertical", false);
    let p = hand.page();
    let b = p.nodes[0].bounds;
    // All of a new pool is on the page.
    assert!(b.x >= 0. && b.y >= 0. && b.x + b.w <= p.width && b.y + b.h <= p.height);
    hand.click(middle(&p, 0));
    assert_eq!(hand.0.get_selection().table, 5);
    hand.button("Move lane right");
    assert_eq!(names(&hand.page()), ["Lane 2", "Lane 1", "Lane 3"]);
    hand.button("Move lane left");
    hand.button("Add lane");
    assert_eq!(
        names(&hand.page()),
        ["Lane 1", "Lane 4", "Lane 2", "Lane 3"]
    );
    hand.button("Remove lane");
    assert_eq!(names(&hand.page()), ["Lane 1", "Lane 2", "Lane 3"]);
    assert_eq!(hand.0.get_selection().table, 5);
}

#[test]
fn the_last_lane_can_go_and_another_one_come() {
    for rtl in [false, true] {
        let hand = Hand::new("pool", rtl);
        hand.key(Key::Return);
        let (remove, add) = if rtl {
            ("حذف المسار", "إضافة مسار")
        } else {
            ("Remove lane", "Add lane")
        };
        for left in [2, 1, 0] {
            hand.button(remove);
            assert_eq!(hand.0.get_error(), "");
            assert_eq!(names(&hand.page()).len(), left);
        }
        // The pool is selected now.
        assert_eq!(hand.0.get_selection().table, 4);
        hand.button(add);
        assert_eq!(hand.0.get_error(), "");
        let name = if rtl { "المسار 1" } else { "Lane 1" };
        assert_eq!(names(&hand.page()), [name]);
        assert_eq!(hand.0.get_selection().table, 5);
    }
}

#[test]
fn a_shape_is_dropped_into_a_lane() {
    let hand = Hand::new("pool", false);
    let p = hand.page();
    let (from, to) = (middle(&p, 0), middle(&p, 2));
    hand.0
        .invoke_place_shape("rectangle".into(), true, from.0, from.1);
    assert_eq!(hand.0.get_error(), "");
    hand.key(Key::Escape);
    hand.press(from);
    hand.hover(((from.0 + to.0) / 2., (from.1 + to.1) / 2.));
    hand.hover(to);
    // The lane that takes it is marked.
    let mark = hand.0.get_landing();
    let lane = node(&hand.page(), lanes(&hand.page())[2]).bounds;
    assert_eq!((mark.top, mark.h), (lane.y, lane.h));
    hand.release(to);
    assert_eq!(hand.0.get_landing().w, 0.);
    let p = hand.page();
    let shape = p.nodes.iter().find(|n| n.label.is_empty()).unwrap();
    assert_eq!(shape.group_id, Some(lanes(&p)[2]));
}

#[test]
fn a_pool_works_with_the_keys_alone() {
    let hand = Hand::new("pool", false);
    hand.key(Key::Return);
    assert_eq!(hand.said(), "Lane 1 of 3 «Lane 1»");
    hand.key(Key::DownArrow);
    assert_eq!(names(&hand.page()), ["Lane 2", "Lane 1", "Lane 3"]);
    hand.key(Key::Tab);
    assert_eq!(hand.said(), "Lane 3 of 3 «Lane 3»");
    hand.with_control(Key::Return);
    assert_eq!(names(&hand.page()).len(), 4);
    assert_eq!(hand.said(), "Lane 4 of 4 «Lane 4»");
    hand.key(Key::Delete);
    assert_eq!(names(&hand.page()).len(), 3);
    hand.0.invoke_command(Command::Undo);
    hand.0.invoke_command(Command::Undo);
    assert_eq!(names(&hand.page()), ["Lane 2", "Lane 1", "Lane 3"]);
}

#[test]
fn right_to_left_the_first_lane_is_on_the_right() {
    let hand = Hand::new("poolVertical", true);
    assert_eq!(names(&hand.page()), ["المسار 3", "المسار 2", "المسار 1"]);
    hand.key(Key::Return);
    assert!(hand.said().starts_with("المسار 1 من 3"), "{}", hand.said());
    hand.key(Key::Tab);
    assert!(hand.said().starts_with("المسار 2 من 3"), "{}", hand.said());
}

#[test]
fn the_lanes_of_a_pool_in_a_pool_are_selected_and_changed() {
    let cell = |id: &str, parent: &str, style: &str, [x, y, w, h]: [i32; 4]| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="swimlane;startSize=20;{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        )
    };
    let stack = "childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    let hand = Hand::open(&format!(
        r#"<mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}{}{}{}</root></mxGraphModel>"#,
        cell("outer", "1", stack, [40, 40, 400, 340]),
        cell("inner", "outer", stack, [0, 20, 400, 220]),
        cell("a", "inner", "horizontal=0;", [0, 20, 400, 100]),
        cell("b", "inner", "horizontal=0;", [0, 120, 400, 100]),
        cell("c", "outer", "horizontal=0;", [0, 240, 400, 100]),
    ));
    let (a, b, c) = ((240., 130.), (240., 230.), (240., 330.));
    // One step in with each click.
    for said in [
        "Pool «outer», lanes: 2",
        "Lane 1 of 2 «inner»",
        "Lane 2 of 2 «b»",
        "Lane 2 of 2 «b»",
    ] {
        hand.click(b);
        assert_eq!(hand.said(), said);
    }
    // From there straight to a lane beside it or around it.
    hand.click(a);
    assert_eq!(hand.said(), "Lane 1 of 2 «a»");
    hand.click(c);
    assert_eq!(hand.said(), "Lane 2 of 2 «c»");
    hand.click(a);
    assert_eq!(hand.said(), "Lane 1 of 2 «inner»");
    // The keys go in, along and out.
    hand.key(Key::Return);
    assert_eq!(hand.said(), "Lane 1 of 2 «a»");
    hand.key(Key::Tab);
    assert_eq!(hand.said(), "Lane 2 of 2 «b»");
    hand.key(Key::Tab);
    assert_eq!(hand.said(), "Lane 2 of 2 «c»");
    hand.key(Key::Escape);
    hand.key(Key::Return);
    hand.key(Key::Return);
    hand.button("Add lane");
    assert_eq!(hand.said(), "Lane 2 of 3 «Lane 3»");
    let p = hand.page();
    let inner = p.nodes.iter().find(|n| n.label == "inner").unwrap();
    let names: Vec<_> = p.pool_lanes(inner.id);
    let names: Vec<_> = names.iter().map(|id| &node(&p, *id).label).collect();
    assert_eq!(names, ["a", "Lane 3", "b"]);
    assert_eq!(inner.bounds.h, 320.);
    hand.key(Key::Escape);
    assert_eq!(hand.said(), "Lane 1 of 2 «inner»");

    hand.key(Key::Return);
    for _ in 0..3 {
        hand.button("Remove lane");
    }
    assert_eq!(hand.said(), "Lane 1 of 2 «inner»");
    hand.button("Add lane");
    assert_eq!(hand.said(), "Lane 1 of 1 «Lane 1»");
    assert_eq!(names(&hand.page()), ["inner", "c"]);
    hand.0.invoke_command(Command::Undo);
    assert_eq!(hand.said(), "Lane 1 of 2 «inner»");
    hand.0.invoke_command(Command::Redo);
    assert_eq!(hand.said(), "Lane 1 of 1 «Lane 1»");
    hand.0.invoke_command(Command::Undo);
    hand.key(Key::Escape);
    hand.button("Add lane");
    assert_eq!(names(&hand.page()), ["inner", "c", "Lane 3"]);
}
