// SPDX-License-Identifier: MPL-2.0
//! Connectors drawn with real pointer and key events.
use rosoom_core::edit::{DiagramSession, Port};
use rosoom_slint::{Command, EditorWindow, Field, editor};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};

const LEFT: PointerEventButton = PointerEventButton::Left;

struct Hand(EditorWindow);

impl Hand {
    fn new() -> Self {
        i_slint_backend_testing::init_no_event_loop();
        let ui = editor(None).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);
        Self(ui)
    }
    /// Two shapes with room around them: A at 150, 250 and B at 600, 250.
    fn with_two() -> Self {
        let hand = Self::new();
        for (kind, x, label) in [(0, "150", "A"), (0, "600", "B")] {
            hand.0.invoke_insert(kind);
            hand.0.invoke_edit(Field::X, x.into());
            hand.0.invoke_edit(Field::Y, "250".into());
            hand.0.invoke_edit(Field::Label, label.into());
        }
        hand.key(Key::Escape);
        assert!(!hand.0.get_selection().node);
        hand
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
    fn press(&self, x: f32, y: f32) {
        self.hover(x, y);
        let position = self.at(x, y);
        self.0.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: LEFT,
        });
    }
    fn release(&self, x: f32, y: f32) {
        self.hover(x, y);
        let position = self.at(x, y);
        self.0
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position,
                button: LEFT,
            });
    }
    fn click(&self, x: f32, y: f32) {
        self.press(x, y);
        self.release(x, y);
    }
    fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        self.press(from.0, from.1);
        self.hover((from.0 + to.0) / 2., (from.1 + to.1) / 2.);
        self.release(to.0, to.1);
    }
    fn down(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.0
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text });
    }
    fn up(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.0
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
    fn key(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.down(text.clone());
        self.up(text);
    }
    /// What a file saved now holds.
    fn saved(&self) -> DiagramSession {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rosoom-link-{}-{n}.drawio", std::process::id()));
        self.0
            .invoke_write_file(path.to_str().unwrap().into(), true);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        DiagramSession::from_drawio(&bytes).unwrap()
    }
    /// The labels and points at both ends of the only connector.
    fn ends(&self) -> [Option<(String, Port)>; 2] {
        let doc = self.saved();
        let page = &doc.pages()[0];
        assert_eq!(page.edges.len(), 1);
        [page.edges[0].from_node, page.edges[0].to_node].map(|end| {
            end.map(|(id, port)| {
                let node = page.nodes.iter().find(|n| n.id == id).unwrap();
                (node.label.clone(), port)
            })
        })
    }
    fn route(&self) -> Vec<(f32, f32)> {
        self.0.get_route().iter().map(|p| (p.x, p.y)).collect()
    }
}

fn end(label: &str, port: Port) -> Option<(String, Port)> {
    Some((label.into(), port))
}

// The default shape is 140 by 80, so A spans 150..290 and B 600..740, both 250..330.
const A_EAST: (f32, f32) = (290., 290.);
const B_WEST: (f32, f32) = (600., 290.);

#[test]
fn drag_from_a_point_to_a_shape_or_a_point() {
    let h = Hand::with_two();
    h.hover(220., 280.);
    assert!(h.0.get_ports().row_count() >= 4, "the points show on hover");
    h.press(A_EAST.0, A_EAST.1);
    h.hover(650., 300.);
    // The target is marked, and what shows now is what will be drawn.
    assert_eq!(h.0.get_link_target().left, 600.);
    assert_eq!(h.0.get_hot_port(), -1);
    let shown = h.route();
    assert!(shown.len() >= 2);
    h.release(650., 300.);
    assert!(h.0.get_selection().edge);
    assert_eq!(h.route(), shown);
    assert_eq!(h.ends(), [end("A", Port::East), end("B", Port::Floating)]);
    h.0.invoke_command(Command::Undo);
    assert_eq!(h.0.get_edges(), 0);
    assert_eq!(h.0.get_nodes(), 2);

    h.press(A_EAST.0, A_EAST.1);
    h.hover(B_WEST.0 + 3., B_WEST.1 - 3.);
    assert!(h.0.get_hot_port() >= 0);
    h.release(B_WEST.0 + 3., B_WEST.1 - 3.);
    assert_eq!(h.ends(), [end("A", Port::East), end("B", Port::West)]);
    // It stays attached when a shape moves.
    h.drag((650., 310.), (650., 410.));
    assert_eq!(h.ends(), [end("A", Port::East), end("B", Port::West)]);
}

#[test]
fn a_click_on_a_point_still_selects_the_shape() {
    let h = Hand::with_two();
    h.click(A_EAST.0, A_EAST.1);
    assert_eq!(h.0.get_selection().label.as_str(), "A");
    assert_eq!(h.0.get_edges(), 0);
    // Back where it came from, a connector is not wanted either.
    h.click(450., 500.);
    h.drag(A_EAST, (220., 290.));
    assert_eq!(h.0.get_edges(), 0);
}

#[test]
fn both_ends_can_be_moved_detached_and_attached() {
    let h = Hand::with_two();
    h.drag(A_EAST, B_WEST);
    assert_eq!(h.0.get_link_ends().row_count(), 2);
    h.drag(B_WEST, (480., 480.));
    assert_eq!(h.ends(), [end("A", Port::East), None]);
    assert!(!h.0.get_offer_open(), "moving an end offers no shape");
    let free = h.0.get_link_ends().row_data(1).unwrap();
    assert_eq!((free.x, free.y, free.length), (480., 480., 0.));
    h.drag((480., 480.), (670., 250.));
    assert_eq!(h.ends(), [end("A", Port::East), end("B", Port::North)]);
    h.drag(A_EAST, (220., 250.));
    assert_eq!(h.ends(), [end("A", Port::North), end("B", Port::North)]);
    // Each was one step.
    for back in [
        [end("A", Port::East), end("B", Port::North)],
        [end("A", Port::East), None],
        [end("A", Port::East), end("B", Port::West)],
    ] {
        h.0.invoke_command(Command::Undo);
        assert_eq!(h.ends(), back);
    }
}

#[test]
fn an_empty_place_offers_a_shape() {
    let h = Hand::with_two();
    h.drag(A_EAST, (450., 500.));
    assert!(h.0.get_offer_open());
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (2, 1));
    // Diamond is the fourth.
    for _ in 0..3 {
        h.key(Key::RightArrow);
    }
    h.key(Key::Return);
    assert!(!h.0.get_offer_open());
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (3, 1));
    let doc = h.saved();
    let page = &doc.pages()[0];
    let added = page.nodes.last().unwrap();
    assert_eq!(added.kind, rosoom_core::edit::NodeKind::Diamond);
    assert_eq!(page.edges[0].to_node, Some((added.id, Port::Floating)));
    // The connector and the shape are one step.
    h.0.invoke_command(Command::Undo);
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (2, 0));

    // Declined, the connector stays with a free end.
    h.drag(A_EAST, (450., 500.));
    h.key(Key::Escape);
    assert!(!h.0.get_offer_open());
    assert_eq!(h.ends(), [end("A", Port::East), None]);
}

#[test]
fn side_arrows_add_and_connect() {
    let h = Hand::with_two();
    h.click(220., 290.);
    let arrows = h.0.get_side_arrows();
    assert_eq!(arrows.row_count(), 4);
    let down = arrows.row_data(2).unwrap();
    assert!(down.y > 330.);
    h.click(down.x, down.y);
    assert!(h.0.get_offer_open());
    h.key(Key::Return);
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (3, 1));
    assert!(h.0.get_selection().top > 330.);
    h.0.invoke_command(Command::Undo);

    h.click(220., 290.);
    let right = h.0.get_side_arrows().row_data(1).unwrap();
    h.drag((right.x, right.y), (670., 300.));
    assert_eq!(
        h.ends(),
        [end("A", Port::Floating), end("B", Port::Floating)]
    );
}

#[test]
fn escape_stops_only_what_is_under_way() {
    let h = Hand::with_two();
    h.drag(A_EAST, B_WEST);
    let before = h.route();
    h.press(B_WEST.0, B_WEST.1);
    h.hover(480., 480.);
    assert_ne!(h.route(), before);
    h.key(Key::Escape);
    assert_eq!(h.route(), before, "the line is back, and still selected");
    h.release(480., 480.);
    assert_eq!(h.ends(), [end("A", Port::East), end("B", Port::West)]);
    h.key(Key::Escape);
    assert!(!h.0.get_selection().edge);

    // The same for a shape on its way.
    h.press(670., 310.);
    h.hover(700., 410.);
    h.key(Key::Escape);
    h.release(700., 410.);
    assert_eq!(h.0.get_selection().top, 250.);
    assert!(h.0.get_selection().node);
}

#[test]
fn shift_keeps_the_line_level() {
    let h = Hand::with_two();
    h.press(A_EAST.0, A_EAST.1);
    h.down(Key::Shift);
    h.hover(450., 300.);
    h.release(450., 300.);
    h.up(Key::Shift);
    let doc = h.saved();
    let (_, y) = doc.pages()[0].edges[0].to_point.unwrap();
    assert!((y - A_EAST.1).abs() < 0.01, "{y}");
}

#[test]
fn a_thin_line_is_easy_to_hit() {
    let h = Hand::with_two();
    h.drag(A_EAST, B_WEST);
    for zoom in [0.4, 1., 2.] {
        h.0.set_zoom(zoom);
        for (gap, hit) in [(7., true), (12., false)] {
            h.key(Key::Escape);
            h.click(445., 290. + gap / zoom);
            assert_eq!(h.0.get_selection().edge, hit, "{gap}px at {zoom}");
        }
    }
}

#[test]
fn connect_with_the_keyboard_alone() {
    let h = Hand::with_two();
    // An arrow selects the first shape, Tab the next, C starts there.
    h.key(Key::RightArrow);
    assert_eq!(h.0.get_selection().label.as_str(), "A");
    assert!(h.0.get_selection_text().contains('A'));
    h.key("c");
    assert!(h.0.get_connecting());
    h.key(Key::RightArrow);
    assert_eq!(h.0.get_link_target().left, 600.);
    assert!(h.0.get_selection_text().contains('B'));
    let shown = h.route();
    h.key(Key::Return);
    assert_eq!(h.route(), shown);
    assert_eq!(
        h.ends(),
        [end("A", Port::Floating), end("B", Port::Floating)]
    );
    h.0.invoke_command(Command::Undo);

    // From nothing: choose both.
    h.key(Key::Escape);
    h.key("c");
    h.key(Key::Tab);
    h.key(Key::Return);
    h.key(Key::Tab);
    h.key(Key::Return);
    assert_eq!(
        h.ends(),
        [end("A", Port::Floating), end("B", Port::Floating)]
    );
    h.0.invoke_command(Command::Undo);

    // Two selected shapes connect at once.
    h.0.invoke_command(Command::SelectAll);
    h.key("c");
    assert_eq!(
        h.ends(),
        [end("A", Port::Floating), end("B", Port::Floating)]
    );
}

#[test]
fn arrow_keys_move_the_selection() {
    let h = Hand::with_two();
    h.click(220., 290.);
    h.key(Key::RightArrow);
    h.key(Key::DownArrow);
    let s = h.0.get_selection();
    assert_eq!((s.left, s.top), (151., 251.));
    h.down(Key::Shift);
    h.key(Key::LeftArrow);
    h.up(Key::Shift);
    assert_eq!(h.0.get_selection().left, 141.);
    h.key(Key::Tab);
    assert_eq!(h.0.get_selection().label.as_str(), "B");
    h.0.set_grid(true);
    h.key(Key::UpArrow);
    assert_eq!(h.0.get_selection().top, 230.);
}

#[test]
fn reverse_from_the_command_and_undo() {
    let h = Hand::with_two();
    h.drag(A_EAST, B_WEST);
    h.0.invoke_command(Command::Reverse);
    assert_eq!(h.ends(), [end("B", Port::West), end("A", Port::East)]);
    h.0.invoke_command(Command::Undo);
    assert_eq!(h.ends(), [end("A", Port::East), end("B", Port::West)]);
}

#[test]
fn the_connector_tool_works_by_clicks_and_by_dragging() {
    let h = Hand::with_two();
    h.0.invoke_command(Command::Connect);
    h.click(220., 290.);
    assert!(h.0.get_awaiting_target());
    h.click(670., 300.);
    assert_eq!(
        h.ends(),
        [end("A", Port::Floating), end("B", Port::Floating)]
    );
    assert!(!h.0.get_connecting());
    h.0.invoke_command(Command::Undo);

    h.0.invoke_command(Command::Connect);
    h.drag((220., 290.), (670., 300.));
    assert_eq!(
        h.ends(),
        [end("A", Port::Floating), end("B", Port::Floating)]
    );
    h.0.invoke_command(Command::Undo);

    // An arrow of its own, attached to nothing.
    h.0.invoke_command(Command::Connect);
    h.drag((350., 450.), (500., 520.));
    assert_eq!(h.ends(), [None, None]);
}

#[test]
fn one_escape_leaves_the_connector_tool() {
    let h = Hand::with_two();
    h.click(220., 290.);
    for chosen in [false, true] {
        h.0.invoke_command(Command::Connect);
        if chosen {
            h.click(220., 290.);
            assert!(h.0.get_awaiting_target());
        }
        h.key(Key::Escape);
        assert!(!h.0.get_connecting() && !h.0.get_awaiting_target());
    }
    // From the keyboard too, and the shape is still selected.
    h.click(220., 290.);
    h.key("c");
    h.key(Key::Escape);
    assert!(!h.0.get_connecting() && h.0.get_selection().node);
    h.click(670., 290.);
    assert_eq!(h.0.get_edges(), 0);
}

/// A shape added at a side where the page has no room for it.
fn added_at_the_border(x: &str, y: &str, side: usize) {
    let h = Hand::with_two();
    h.click(220., 290.);
    h.0.invoke_edit(Field::X, x.into());
    h.0.invoke_edit(Field::Y, y.into());
    let s = h.0.get_selection();
    h.hover(s.left + s.w / 2., s.top + s.h / 2.);
    let arrow = h.0.get_side_arrows().row_data(side).unwrap();
    h.click(arrow.x, arrow.y);
    assert!(h.0.get_offer_open());
    h.key(Key::Return);
    let n = h.0.get_selection();
    let apart = n.left >= s.left + s.w
        || s.left >= n.left + n.w
        || n.top >= s.top + s.h
        || s.top >= n.top + n.h;
    assert!(apart, "{n:?} is on {s:?}");
    assert!(n.left >= 0. && n.top >= 0.);
}

#[test]
fn a_shape_added_at_the_left_border_is_not_on_the_other() {
    added_at_the_border("0", "250", 3);
}

#[test]
fn a_shape_added_in_the_corner_is_not_on_the_other() {
    added_at_the_border("0", "0", 0);
}
