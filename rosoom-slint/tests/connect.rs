// SPDX-License-Identifier: MPL-2.0
//! Connectors drawn with real pointer and key events.
use rosoom_core::{
    Box2,
    edit::{DiagramSession, Port},
};
use rosoom_slint::{Command, EditorWindow, Field, editor, finish_painting};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};

const LEFT: PointerEventButton = PointerEventButton::Left;

struct Hand(EditorWindow);

impl Hand {
    fn new() -> Self {
        Self::opened(None)
    }
    fn opened(file: Option<&std::path::Path>) -> Self {
        // Once per thread, so that one test can open several windows.
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let ui = editor(file).unwrap();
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
fn a_connector_is_drawn_on_after_a_change_from_another_app() {
    use maktab_kit::{settings, shared};
    let h = Hand::with_two();
    h.press(A_EAST.0, A_EAST.1);
    h.hover(450., 400.);
    let (dark, white) = (h.0.get_dark(), h.0.get_page_white());
    settings::change(shared::Choices {
        language: Some(shared::Language::English),
        theme: Some(if dark {
            shared::Theme::Light
        } else {
            shared::Theme::Dark
        }),
        dark_pages: Some(white),
        ..Default::default()
    });
    assert!(h.0.get_dark() != dark && h.0.get_page_white() != white);
    h.hover(650., 300.);
    assert_eq!(h.0.get_link_target().left, 600.);
    h.release(650., 300.);
    assert_eq!(h.ends(), [end("A", Port::East), end("B", Port::Floating)]);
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
    // A click is enough. The list beside it can still change the shape.
    let a = h.0.get_selection();
    h.click(down.x, down.y);
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (3, 1));
    let new = h.0.get_selection();
    assert!(new.node && new.top >= a.top + a.h + 60.);
    assert_eq!((new.left, new.w, new.h), (a.left, a.w, a.h));
    assert_eq!(new.label, "");
    assert!(h.0.get_offer_open() && h.0.get_offer_row() < 0);
    h.0.invoke_choose_offer(3);
    assert!(!h.0.get_offer_open());
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (3, 1));
    let added = h.saved().pages()[0].nodes.last().unwrap().clone();
    assert_eq!(added.kind, rosoom_core::edit::NodeKind::Diamond);
    assert_eq!((added.bounds.x, added.bounds.y), (new.left, new.top));
    h.0.invoke_command(Command::Undo);
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (2, 0));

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

impl Hand {
    /// A connector from A to B with this command's kind, still selected.
    fn joined(kind: Command) -> Self {
        let h = Self::with_two();
        h.drag(A_EAST, B_WEST);
        h.0.invoke_command(kind);
        assert!(h.0.get_selection().edge);
        h
    }
    fn bends(&self) -> Vec<(f32, f32)> {
        self.saved().pages()[0].edges[0].waypoints.clone()
    }
    /// The handles on the line: a leg, a bend, a level or an upright part.
    fn handles(&self, kind: f32) -> Vec<(f32, f32)> {
        let all = self.0.get_bends();
        all.iter()
            .filter(|b| b.length == kind)
            .map(|b| (b.x, b.y))
            .collect()
    }
}

#[test]
fn drag_a_line_to_bend_it_and_double_click_the_bend_away() {
    let h = Hand::joined(Command::RouteStraight);
    h.0.set_grid(true);
    let middle = h.handles(0.)[0];
    h.press(middle.0, middle.1);
    h.hover(440., 380.);
    h.hover(440., 400.);
    let shown = h.route();
    // The corner is drawn rounded, so the line passes close to the pointer.
    let near = shown
        .iter()
        .any(|p| (p.0 - 440.).abs() < 1. && (p.1 - 400.).abs() < 4.);
    assert!(near, "{shown:?}");
    h.release(440., 400.);
    assert_eq!(h.route(), shown, "the line shown is the line drawn");
    assert_eq!(h.bends(), [(440., 400.)]);
    h.0.invoke_command(Command::Undo);
    assert!(h.bends().is_empty(), "one step");
    h.0.invoke_command(Command::Redo);

    // It moves again, and a click alone does not move it.
    h.click(440., 400.);
    h.drag((440., 400.), (400., 460.));
    assert_eq!(h.bends(), [(400., 460.)], "a quick drag is no double click");
    h.click(402., 459.);
    assert_eq!(h.bends(), [(400., 460.)]);
    h.click(402., 459.);
    assert!(h.bends().is_empty(), "a double click takes it out");
    assert_eq!(h.0.get_edges(), 1);
}

#[test]
fn delete_takes_the_selected_bend_before_the_line() {
    let h = Hand::joined(Command::RouteStraight);
    h.drag(h.handles(0.)[0], (450., 400.));
    let bend = h.handles(1.)[0];
    h.click(bend.0, bend.1);
    assert!(h.0.get_selection_text().contains("Bend 1"));
    h.key(Key::Delete);
    assert!(h.bends().is_empty());
    assert!(h.0.get_selection().edge, "the line is still selected");
    h.key(Key::Delete);
    assert_eq!(h.0.get_edges(), 0);
}

#[test]
fn escape_and_a_right_click_leave_the_line_alone() {
    let h = Hand::joined(Command::RouteStraight);
    let before = h.route();
    let middle = h.handles(0.)[0];
    h.press(middle.0, middle.1);
    h.hover(450., 400.);
    assert_ne!(h.route(), before);
    h.key(Key::Escape);
    assert_eq!(h.route(), before);
    h.release(450., 400.);
    assert!(h.bends().is_empty());
    assert!(h.0.get_selection().edge);
}

#[test]
fn a_press_on_an_unselected_line_can_bend_it() {
    let h = Hand::joined(Command::RouteStraight);
    h.key(Key::Escape);
    assert!(!h.0.get_selection().edge);
    h.drag((445., 293.), (445., 400.));
    assert!(h.0.get_selection().edge);
    assert_eq!(h.bends().len(), 1);
}

#[test]
fn slide_a_part_of_a_right_angled_line() {
    let h = Hand::with_two();
    // B goes lower, so that the line needs an upright part.
    h.drag((670., 310.), (670., 510.));
    h.drag(A_EAST, (600., 490.));
    h.0.invoke_command(Command::RouteAngled);
    assert!(h.bends().len() <= 2);
    let (x, y) = h.handles(3.)[0];
    h.hover(x, y);
    assert_eq!(h.0.get_pointer_shape(), 5, "it moves sideways");
    h.press(x, y);
    h.hover(x + 40., y + 30.);
    h.hover(x + 60., y + 30.);
    let shown = h.route();
    h.release(x + 60., y + 30.);
    assert_eq!(h.route(), shown);
    let bends = h.bends();
    assert_eq!(bends.len(), 2, "{bends:?}");
    assert_eq!(bends[0].0, bends[1].0);
    assert!((bends[0].0 - x - 60.).abs() <= 10., "{bends:?} from {x}");
    assert!(h.0.get_selection().bent);
    h.0.invoke_command(Command::RouteReset);
    assert!(!h.0.get_selection().bent);
}

#[test]
fn bend_with_the_keyboard_alone() {
    let h = Hand::joined(Command::RouteStraight);
    h.key(Key::PageDown);
    assert!(h.0.get_selection_text().contains("part 1"));
    h.key(Key::DownArrow);
    h.key(Key::DownArrow);
    assert_eq!(h.bends().len(), 1);
    assert!(h.0.get_selection_text().contains("Bend 1"));
    let before = h.bends()[0];
    h.key(Key::RightArrow);
    let after = h.bends()[0];
    assert!(after.0 > before.0 && after.1 == before.1);
    h.key(Key::Delete);
    assert!(h.bends().is_empty());
    assert_eq!(h.0.get_edges(), 1);
    h.key(Key::PageUp);
    h.key(Key::Escape);
    assert!(h.0.get_selection().edge, "Escape leaves the part first");
    h.key(Key::Escape);
    assert!(!h.0.get_selection().edge);
}

#[test]
fn a_free_line_moves_as_a_whole() {
    let h = Hand::new();
    h.0.set_grid(true);
    h.0.invoke_command(Command::Connect);
    h.drag((200., 200.), (400., 300.));
    h.key(Key::Escape);
    h.0.invoke_command(Command::RouteStraight);
    // Away from the handle in the middle.
    h.drag((240., 220.), (300., 320.));
    let doc = h.saved();
    let edge = &doc.pages()[0].edges[0];
    assert!(edge.waypoints.is_empty());
    assert_eq!(edge.from_point, Some((260., 300.)));
    assert_eq!(edge.to_point, Some((460., 400.)));
}

#[test]
fn lines_follow_a_shape_while_it_is_dragged() {
    let h = Hand::joined(Command::RouteAngled);
    h.click(670., 310.);
    assert!(h.route().is_empty());
    h.press(670., 310.);
    h.hover(670., 400.);
    h.hover(670., 510.);
    let shown = h.route();
    assert!(shown.len() >= 2, "the line shows on the way");
    // The next frame draws the page itself with that line, and no mark on it.
    finish_painting(&h.0);
    assert!(h.0.get_live_tiles().row_count() > 0);
    assert_eq!(h.route(), shown);
    assert_eq!(h.0.get_route_line().commands, "");
    assert_eq!(h.0.get_drag_art().size().width, 0);
    h.release(670., 510.);
    assert!(h.route().is_empty());
    h.click(445., 290.);
    if !h.0.get_selection().edge {
        let doc = h.saved();
        let page = &doc.pages()[0];
        let drawn = page.route(page.edges[0].id).unwrap().points;
        let middle = drawn[drawn.len() / 2];
        h.click(middle.0, middle.1);
    }
    assert_eq!(h.route(), shown, "and is the line drawn");
}

#[test]
fn a_drag_that_is_given_up_leaves_the_drawing_as_it_was() {
    let h = Hand::joined(Command::RouteCurved);
    let before = h.saved();
    let tiles = h.0.get_tiles();
    let undo = h.0.get_can_undo();
    let end = h.0.get_link_ends().iter().last().unwrap();
    h.press(end.x, end.y);
    h.hover(500., 450.);
    h.hover(520., 480.);
    assert_eq!(h.0.get_live_tiles().row_count(), 0);
    assert_ne!(
        h.0.get_route_line().commands,
        "",
        "a mark until it is drawn"
    );
    finish_painting(&h.0);
    assert!(h.0.get_live_tiles().row_count() > 0);
    assert_eq!(h.0.get_route_line().commands, "");
    assert!(h.route().len() > 2);
    // The page at rest is still there and nothing has been changed yet.
    assert_eq!(h.saved().pages()[0].edges, before.pages()[0].edges);
    assert_eq!(h.0.get_can_undo(), undo);
    h.key(Key::Escape);
    assert_eq!(h.0.get_live_tiles().row_count(), 0);
    assert_eq!(h.0.get_tiles(), tiles);
    h.release(520., 480.);
    assert_eq!(h.saved().pages()[0].edges, before.pages()[0].edges);
}

#[test]
fn a_connector_drawn_with_two_clicks_shows_as_it_will_be() {
    let h = Hand::with_two();
    h.0.invoke_command(Command::Connect);
    h.click(A_EAST.0, A_EAST.1);
    h.hover(450., 420.);
    finish_painting(&h.0);
    let shown = h.route();
    assert!(shown.len() >= 2);
    assert!(h.0.get_live_tiles().row_count() > 0);
    assert_eq!(h.0.get_route_line().commands, "");
    assert_eq!(h.0.get_edges(), 0, "not before the second click");
    h.click(450., 420.);
    assert_eq!(h.0.get_live_tiles().row_count(), 0);
    assert_eq!(h.0.get_edges(), 1);
}

#[test]
fn the_route_buttons_change_the_line_and_the_next_one() {
    let h = Hand::joined(Command::RouteStraight);
    assert_eq!(h.0.get_selection().route, 0);
    h.0.invoke_command(Command::RouteAngled);
    assert_eq!(h.0.get_selection().route, 1);
    let rounded = h.0.get_selection().rounded;
    h.0.invoke_command(Command::RouteRounded);
    assert_eq!(h.0.get_selection().rounded, !rounded);
    h.0.invoke_command(Command::RouteJumps);
    assert!(h.0.get_selection().jumps);
    h.0.invoke_command(Command::RouteJumps);
    assert!(!h.0.get_selection().jumps);
    h.key(Key::Delete);
    h.drag(A_EAST, B_WEST);
    assert_eq!(h.0.get_selection().route, 1, "the kind chosen last");
}

#[test]
fn a_shape_connects_to_another_point_of_itself() {
    let h = Hand::with_two();
    h.drag(A_EAST, (220., 330.));
    assert_eq!(h.ends(), [end("A", Port::East), end("A", Port::South)]);
    assert_eq!(h.0.get_selection().route, 1);
}

impl Hand {
    fn keys(&self, text: &str) {
        for c in text.chars() {
            self.key(c.to_string());
        }
    }
    fn double(&self, x: f32, y: f32) {
        self.click(x, y);
        self.click(x, y);
    }
    /// The text and the place of every label of the only connector, its own first.
    fn labels(&self) -> Vec<(String, f32, (f32, f32))> {
        let doc = self.saved();
        let edge = &doc.pages()[0].edges[0];
        let page = &doc.pages()[0];
        std::iter::once(None)
            .chain(edge.labels.iter().map(|l| Some(l.id)))
            .filter_map(|l| {
                let text = edge.label_text(l)?.to_owned();
                let place = edge.label_place(l)?;
                let at = page.label_point(edge.id, place)?;
                (!text.is_empty()).then_some((text, place.along, at))
            })
            .collect()
    }
    fn stroke(&self) -> rosoom_core::Stroke {
        self.saved().pages()[0].edges[0].stroke.clone()
    }
    /// A second and a third line under the two shapes, with free ends.
    fn with_lines() -> Self {
        let h = Self::joined(Command::RouteStraight);
        for y in [420., 520.] {
            h.0.invoke_command(Command::Connect);
            h.drag((200., y), (500., y));
            h.key(Key::Escape);
            h.key(Key::Escape);
        }
        assert_eq!(h.0.get_edges(), 3);
        h
    }
}

#[test]
fn shift_and_enter_add_a_row_to_a_class() {
    let label = "&lt;p style=&quot;margin:0px;text-align:center;&quot;&gt;&lt;b&gt;Order&lt;/b&gt;&lt;/p&gt;&lt;hr&gt;&lt;p style=&quot;margin:0px;&quot;&gt;+ id&lt;/p&gt;&lt;hr&gt;&lt;p style=&quot;margin:0px;&quot;&gt;+ pay()&lt;/p&gt;";
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="c" value="{label}" style="html=1;overflow=fill;align=left;verticalAlign=top;" vertex="1" parent="1"><mxGeometry x="150" y="150" width="200" height="140" as="geometry"/></mxCell></root></mxGraphModel>"#
    );
    let path = std::env::temp_dir().join(format!("rosoom-rows-{}.drawio", std::process::id()));
    std::fs::write(&path, xml).unwrap();
    let h = Hand::opened(Some(&path));
    std::fs::remove_file(&path).unwrap();
    h.click(300., 250.);
    assert_eq!(h.0.get_selection().label, "Order\n+ id\n+ pay()");
    // The caption above the field has the same name.
    let field = |label: &str| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&h.0, label)
            .find(|e| e.accessible_role() != Some(i_slint_backend_testing::AccessibleRole::None))
            .map(|e| (e.absolute_position(), e.size()))
            .unwrap_or_else(|| panic!("no {label}"))
    };
    let (place, size) = field("Shape label");
    // Three rows of 12 pixel letters, and nothing over them.
    assert!(size.height > 36., "all rows are in view: {size:?}");
    let next = field("Label left to right").0;
    assert!(
        next.y > place.y + size.height,
        "{next:?} {place:?} {size:?}"
    );
    let position = LogicalPosition::new(place.x + 10., place.y + size.height - 6.);
    h.0.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    h.0.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: LEFT,
    });
    h.0.window().dispatch_event(WindowEvent::PointerReleased {
        position,
        button: LEFT,
    });
    for _ in 0..30 {
        h.key(Key::RightArrow);
    }
    // Enter alone adds nothing.
    h.key(Key::Return);
    assert_eq!(h.0.get_selection().label, "Order\n+ id\n+ pay()");
    h.down(Key::Shift);
    h.key(Key::Return);
    h.up(Key::Shift);
    h.keys("+ go");
    assert_eq!(h.0.get_selection().label, "Order\n+ id\n+ pay()\n+ go");
    // Away with "+ pay()" and its line break, one letter at a time.
    for _ in 0..4 {
        h.key(Key::LeftArrow);
    }
    for _ in 0..8 {
        h.key(Key::Backspace);
    }
    let doc = h.saved();
    let node = &doc.pages()[0].nodes[0];
    assert_eq!(node.label, "Order\n+ id\n+ go");
    let html = node.html_label.as_deref().unwrap();
    assert_eq!(html.matches("<hr>").count(), 2, "{html}");
    assert!(html.contains("<b>Order</b>"), "{html}");
}

#[test]
fn the_keys_write_the_rows_of_a_list_in_a_label() {
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" value="&lt;b&gt;To do&lt;/b&gt;&lt;ol&gt;&lt;li&gt;One&lt;/li&gt;&lt;li&gt;Two&lt;/li&gt;&lt;/ol&gt;" style="html=1;" vertex="1" parent="1"><mxGeometry x="200" y="200" width="200" height="120" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let path = std::env::temp_dir().join(format!("rosoom-list-{}.drawio", std::process::id()));
    std::fs::write(&path, xml).unwrap();
    let h = Hand::opened(Some(&path));
    std::fs::remove_file(&path).unwrap();
    h.click(300., 260.);
    let label = || h.0.get_selection().label.to_string();
    assert_eq!(label(), "To do\n1. One\n2. Two");
    let field =
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&h.0, "Shape label")
            .find(|e| e.accessible_role() != Some(i_slint_backend_testing::AccessibleRole::None))
            .expect("no field");
    let (place, size) = (field.absolute_position(), field.size());
    // At the end of the last row.
    let position = LogicalPosition::new(place.x + 12., place.y + size.height - 6.);
    let window = h.0.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: LEFT,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: LEFT,
    });
    let line = || {
        h.down(Key::Shift);
        h.key(Key::Return);
        h.up(Key::Shift);
    };
    for _ in 0..30 {
        h.key(Key::RightArrow);
    }
    line();
    h.keys("Three");
    assert_eq!(label(), "To do\n1. One\n2. Two\n3. Three");
    // A row between two others, and the last one gets the next number.
    for _ in 0.."\n3. Three".len() {
        h.key(Key::LeftArrow);
    }
    line();
    h.keys("More");
    assert_eq!(label(), "To do\n1. One\n2. Two\n3. More\n4. Three");
    // Away with its words, and then with its number.
    for _ in 0..4 {
        h.key(Key::Backspace);
    }
    h.key(Key::Backspace);
    assert_eq!(label(), "To do\n1. One\n2. Two\n\n1. Three");
    h.key(Key::Backspace);
    h.key(Key::Delete);
    assert_eq!(label(), "To do\n1. One\n2. TwoThree");
    assert!(!h.0.get_label_formatting_lost());
    let doc = h.saved();
    assert_eq!(
        doc.pages()[0].nodes[0].html_label.as_deref(),
        Some("<b>To do</b><ol><li>One</li><li>TwoThree</li></ol>")
    );
}

/// The panel shows two decimals at most, and a field that was only visited does
/// not round what is in the file.
#[test]
fn a_long_number_is_shown_short_and_kept_whole() {
    let cell = |id: &str, y: u32, arc: &str| {
        format!(
            r#"<mxCell id="{id}" value="" style="rounded=1;{arc}strokeWidth=1.23456;" vertex="1" parent="1"><mxGeometry x="200" y="{y}" width="340.4568" height="200" as="geometry"/></mxCell>"#
        )
    };
    let own = cell("a", 40, "absoluteArcSize=1;arcSize=66.666664;");
    let part = cell("b", 340, "arcSize=6;");
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{own}{part}</root></mxGraphModel>"#
    );
    let path = std::env::temp_dir().join(format!("rosoom-short-{}.drawio", std::process::id()));
    std::fs::write(&path, xml).unwrap();
    let h = Hand::opened(Some(&path));
    std::fs::remove_file(&path).unwrap();
    let kept = |h: &Hand| {
        let doc = h.saved();
        let n = &doc.pages()[0].nodes[0];
        (n.radius, n.bounds.w, n.stroke_width)
    };
    let before = kept(&h);
    assert_eq!(before, (Some(33.333332), 340.4568, 1.23456));
    let field = |label: &str| {
        let mut all = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&h.0, label);
        all.next().unwrap()
    };
    h.click(370., 140.);
    for (label, shown) in [("Corner radius", "33.33"), ("W", "340.46")] {
        let e = field(label);
        assert_eq!(e.accessible_value().as_deref(), Some(shown), "{label}");
        let (p, s) = (e.absolute_position(), e.size());
        let position = LogicalPosition::new(p.x + s.width / 2., p.y + s.height / 2.);
        let button = LEFT;
        for event in [
            WindowEvent::PointerMoved { position },
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            h.0.window().dispatch_event(event);
        }
        h.key(Key::Return);
    }
    assert_eq!(kept(&h), before);
    // A part of the shorter side, as draw.io writes it: what is drawn.
    h.click(370., 440.);
    let radius = field("Corner radius").accessible_value();
    assert_eq!(radius.as_deref(), Some("12"));
}

/// An address that is typed and waits for Enter.
#[test]
fn a_link_address_that_is_not_confirmed_is_asked_about() {
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" value="Old" style="html=1;" vertex="1" parent="1"><mxGeometry x="200" y="200" width="200" height="120" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plan.drawio");
    std::fs::write(&path, xml).unwrap();
    for typed in ["", "example.org/plan", "no address"] {
        let h = Hand::opened(Some(&path));
        h.double(300., 260.);
        h.down(Key::Control);
        h.key("k");
        h.up(Key::Control);
        assert!(h.0.get_address_open() && !h.0.get_dirty());
        h.keys(typed);
        h.0.window().dispatch_event(WindowEvent::CloseRequested);
        let is_used = typed.contains('/');
        assert_eq!(h.0.window().is_visible(), !typed.is_empty());
        assert_eq!(h.0.get_confirm_close(), is_used);
        assert_eq!(h.0.get_dirty(), is_used);
        if is_used {
            let label = h.saved().pages()[0].nodes[0].html_label.clone();
            assert!(label.unwrap().contains("href=\"https://example.org/plan\""));
        } else if !typed.is_empty() {
            assert!(h.0.get_address_open() && h.0.get_error().contains("web address"));
        }
    }
}

#[test]
fn a_label_is_written_and_formatted_on_its_shape() {
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" value="Old" style="html=1;" vertex="1" parent="1"><mxGeometry x="200" y="200" width="200" height="120" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let path = std::env::temp_dir().join(format!("rosoom-words-{}.drawio", std::process::id()));
    std::fs::write(&path, xml).unwrap();
    let h = Hand::opened(Some(&path));
    std::fs::remove_file(&path).unwrap();
    let label = || h.0.get_selection().label.to_string();
    let markup = || {
        let doc = h.saved();
        doc.pages()[0].nodes[0]
            .html_label
            .as_deref()
            .map(str::to_owned)
    };
    let with = |held: Key, key: &str| {
        let held = SharedString::from(held);
        h.down(held.clone());
        h.key(key);
        h.up(held);
    };
    let back = |n: usize| {
        for _ in 0..n {
            with(Key::Shift, &SharedString::from(Key::LeftArrow));
        }
    };
    // A double click selects all of it, and Enter begins a new row.
    h.double(300., 260.);
    assert!(h.0.get_text_open());
    h.keys("Big news");
    h.key(Key::Return);
    h.keys("today");
    assert_eq!(label(), "Big news\ntoday");
    // Only the selected words become bold, and then the keys go on there.
    back(5);
    with(Key::Control, "b");
    assert!(h.0.get_selection().bold);
    assert_eq!(markup().as_deref(), Some("Big news<br><b>today</b>"));
    h.key(Key::End);
    assert!(h.0.get_text_open());
    // Bullets for this row, and Enter gives the next one.
    h.0.invoke_command(Command::Bullets);
    assert_eq!(label(), "Big news\n• today");
    assert!(h.0.get_selection().bullets);
    h.key(Key::End);
    h.key(Key::Return);
    h.keys("later");
    assert_eq!(label(), "Big news\n• today\n• later");
    // An address for the last word.
    back(5);
    with(Key::Control, "k");
    assert!(h.0.get_address_open());
    h.keys("example.org/plan");
    h.key(Key::Return);
    assert!(!h.0.get_address_open() && h.0.get_text_open());
    assert!(h.0.get_selection().linked);
    let link = "href=\"https://example.org/plan\"";
    assert!(markup().unwrap().contains(link), "{:?}", markup());
    // The word is still selected for the next change.
    with(Key::Control, "b");
    assert!(h.0.get_selection().bold && h.0.get_selection().linked);
    // Escape ends it and keeps the words, and the keys are shortcuts again.
    h.key(Key::Escape);
    assert!(!h.0.get_text_open());
    assert_eq!(label(), "Big news\n• today\n• later");
    // F2 goes back in, and a click beside the shape ends it.
    h.key(Key::F2);
    assert!(h.0.get_text_open());
    h.keys("طلب 7");
    assert_eq!(label(), "طلب 7");
    h.click(700., 600.);
    assert!(!h.0.get_text_open());
    assert_eq!(h.saved().pages()[0].nodes[0].label, "طلب 7");
    // One step back for what was typed.
    h.0.invoke_command(Command::Undo);
    assert_eq!(
        h.saved().pages()[0].nodes[0].label,
        "Big news\n• today\n• later"
    );
}

#[test]
fn the_wheel_moves_a_long_label_in_its_field() {
    let label = (1..=20)
        .map(|n| format!("Row {n}"))
        .collect::<Vec<_>>()
        .join("&#10;");
    let cell = |id: &str, x: i32| {
        format!(
            r#"<mxCell id="{id}" value="{label}" style="" vertex="1" parent="1"><mxGeometry x="{x}" y="150" width="120" height="320" as="geometry"/></mxCell>"#
        )
    };
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}</root></mxGraphModel>"#,
        cell("a", 150),
        cell("b", 400)
    );
    let path = std::env::temp_dir().join(format!("rosoom-wheel-{}.drawio", std::process::id()));
    std::fs::write(&path, xml).unwrap();
    let h = Hand::opened(Some(&path));
    std::fs::remove_file(&path).unwrap();
    let wait = || i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));
    let top = || {
        wait();
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&h.0, "Shape label")
            .find(|e| e.accessible_role() != Some(i_slint_backend_testing::AccessibleRole::None))
            .expect("no field")
            .absolute_position()
    };
    h.click(200., 300.);
    let first = top();
    let wheel = |delta_y| {
        h.0.window().dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(first.x + 20., first.y + 40.),
            delta_x: 0.,
            delta_y,
        });
        top().y - first.y
    };
    assert!((wheel(-60.) + 60.).abs() < 0.5);
    assert!((wheel(20.) + 40.).abs() < 0.5);
    // Back at the first row, and not beyond it.
    assert!(wheel(500.).abs() < 0.5);
    // To the last row and no further. Then the panel has its turn.
    let end = wheel(-5000.);
    assert!(end < -100., "{end}");
    // Another shape with the same words begins at its first row.
    h.click(450., 300.);
    assert_eq!(h.0.get_selection().label.lines().count(), 20);
    assert!((top().y - first.y).abs() < 0.5);
    assert!(!h.0.get_dirty());
}

#[test]
fn a_label_is_typed_dragged_and_nudged() {
    let h = Hand::joined(Command::RouteStraight);
    h.keys("Yes");
    assert!(h.0.get_typing_open());
    h.key(Key::Return);
    assert!(!h.0.get_typing_open());
    assert_eq!(h.0.get_selection().label, "Yes");
    assert!(h.0.get_selection_text().contains("Yes"));
    let drawn = h.0.get_label_boxes().row_data(0).unwrap();
    let grab = (drawn.left + drawn.w / 2., drawn.top + drawn.h / 2.);
    // Along the line, and off it.
    h.press(grab.0, grab.1);
    h.hover(360., 270.);
    h.hover(360., 250.);
    assert_eq!(h.0.get_held_label(), "Yes");
    let shown = h.0.get_label_boxes().row_data(0).unwrap();
    h.release(360., 250.);
    let after = h.0.get_label_boxes().row_data(0).unwrap();
    assert!((shown.left - after.left).abs() < 1. && (shown.top - after.top).abs() < 1.);
    let [(_, along, at)] = &h.labels()[..] else {
        panic!("one label")
    };
    assert!(*along < -0.3, "{along}");
    assert!(
        (at.0 - 360.).abs() <= 1. && (at.1 - 250.).abs() <= 1.,
        "{at:?}"
    );
    // One step each, and the keys move it on.
    h.key(Key::UpArrow);
    assert_eq!(h.labels()[0].2.1, at.1 - 1.);
    h.0.invoke_command(Command::Undo);
    h.0.invoke_command(Command::Undo);
    assert_eq!(h.labels()[0].1, 0.);
    h.0.invoke_command(Command::Undo);
    assert!(h.labels().is_empty());
    assert_eq!(h.0.get_edges(), 1);
}

/// The mark of the selected lines does not go through the box of a label.
fn clear_of(h: &Hand, b: Box2, case: &str) {
    let line = h.0.get_route_line();
    let words: Vec<&str> = line.commands.split_whitespace().collect();
    let mut last = (0f32, 0f32);
    for step in words.chunks(2) {
        let (kind, x) = step[0].split_at(1);
        let to: (f32, f32) = (x.parse().unwrap(), step[1].parse().unwrap());
        for i in 0..=50 {
            let t = i as f32 / 50.;
            let (x, y) = (last.0 + (to.0 - last.0) * t, last.1 + (to.1 - last.1) * t);
            assert!(
                kind == "M"
                    || !(x > b.x - 3. && x < b.x + b.w + 3. && y > b.y - 3. && y < b.y + b.h + 3.),
                "{case}: {x}, {y} is in {b:?}"
            );
        }
        last = to;
    }
    assert!(
        words.len() >= 8,
        "{case}: both sides of the line are marked"
    );
}

#[test]
fn a_selected_line_is_not_marked_through_its_label() {
    for kind in [
        Command::RouteStraight,
        Command::RouteAngled,
        Command::RouteCurved,
    ] {
        for text in ["Copy 2", "نسخة 2"] {
            let h = Hand::joined(kind);
            h.keys(text);
            h.key(Key::Return);
            let b = h.0.get_label_boxes().row_data(0).unwrap();
            let b = Box2::new(b.left, b.top, b.w, b.h);
            clear_of(&h, b, &format!("one {kind:?} {text}"));
            h.0.invoke_command(Command::Connect);
            h.drag((200., 420.), (500., 420.));
            h.key(Key::Escape);
            h.key(Key::Escape);
            h.0.invoke_command(Command::SelectLines);
            assert_eq!(h.0.get_selection().lines, 2);
            assert!(h.0.get_route_shaded());
            clear_of(&h, b, &format!("several {kind:?} {text}"));
        }
    }
}

#[test]
fn each_label_has_its_own_step_to_undo() {
    let h = Hand::with_two();
    let label = |x: f32, y: f32| {
        h.click(x, y);
        h.0.get_selection().label
    };
    h.click(220., 290.);
    h.0.invoke_edit(Field::Label, "On".into());
    h.0.invoke_edit(Field::Label, "One".into());
    h.click(670., 290.);
    h.0.invoke_edit(Field::Label, "Two".into());
    h.0.invoke_command(Command::Undo);
    assert_eq!((&*label(670., 290.), &*label(220., 290.)), ("B", "One"));
    h.0.invoke_command(Command::Undo);
    assert_eq!((&*label(670., 290.), &*label(220., 290.)), ("B", "A"));

    // A shape, then two labels of one connector.
    let h = Hand::joined(Command::RouteStraight);
    h.double(340., 290.);
    h.keys("1");
    h.key(Key::Return);
    h.double(560., 290.);
    h.keys("2");
    h.key(Key::Return);
    let labels = h.labels();
    h.click(220., 290.);
    h.0.invoke_edit(Field::Label, "One".into());
    for (label, new) in labels.iter().zip(["first", "second"]) {
        h.click(label.2.0, label.2.1);
        assert_eq!(h.0.get_selection().label, label.0);
        h.0.invoke_edit(Field::Label, new.into());
    }
    let words = || h.labels().into_iter().map(|l| l.0.to_string());
    for expected in [["first", "2"], ["1", "2"]] {
        h.0.invoke_command(Command::Undo);
        assert_eq!(words().collect::<Vec<_>>(), expected);
        assert!(h.saved().pages()[0].nodes.iter().any(|n| n.label == "One"));
    }
    h.0.invoke_command(Command::Undo);
    assert!(h.saved().pages()[0].nodes.iter().any(|n| n.label == "A"));
}

#[test]
fn a_label_that_is_too_long_to_be_read_is_not_changed() {
    let value = format!("&lt;b&gt;Start&lt;/b&gt; {}END", "word ".repeat(1000));
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" value="{value}" style="html=1;" vertex="1" parent="1"><mxGeometry x="150" y="150" width="200" height="140" as="geometry"/></mxCell><mxCell id="e" value="{value}" style="html=1;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="150" y="500" as="sourcePoint"/><mxPoint x="600" y="500" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#
    );
    let path = std::env::temp_dir().join(format!("rosoom-long-{}.drawio", std::process::id()));
    std::fs::write(&path, xml).unwrap();
    let h = Hand::opened(Some(&path));
    std::fs::remove_file(&path).unwrap();
    let refused = |what: &str| {
        assert!(h.0.get_selection().long_label, "{what}");
        assert!(
            h.0.get_error().contains("too long"),
            "{what}: {}",
            h.0.get_error()
        );
        assert!(!h.0.get_dirty() && !h.0.get_typing_open(), "{what}");
    };
    h.click(250., 220.);
    assert!(h.0.get_selection().node && h.0.get_error().is_empty());
    h.0.invoke_edit(Field::Label, "Start".into());
    refused("a shape");
    h.click(375., 500.);
    assert!(h.0.get_selection().edge && h.0.get_error().is_empty());
    h.0.invoke_edit(Field::Label, "Start".into());
    refused("a connector");
    h.key("x");
    refused("a key on a connector");
}

#[test]
fn double_clicks_edit_a_label_or_add_another() {
    let h = Hand::joined(Command::RouteStraight);
    h.double(340., 290.);
    assert!(
        h.0.get_typing_open(),
        "a new label where the line was clicked"
    );
    h.keys("1");
    h.key(Key::Return);
    h.double(560., 290.);
    h.keys("*");
    // A click elsewhere keeps what was written.
    h.click(450., 600.);
    let labels = h.labels();
    assert_eq!(labels.len(), 2);
    assert_eq!((&*labels[0].0, &*labels[1].0), ("1", "*"));
    assert!(labels[0].1 < 0. && labels[1].1 > 0.);
    // On a label it edits that one. Escape leaves it as it was.
    let (x, y) = labels[1].2;
    h.double(x, y);
    assert_eq!(h.0.get_typing_text(), "*");
    h.keys("n");
    h.key(Key::Escape);
    assert!(!h.0.get_typing_open());
    assert_eq!(h.labels(), labels);
    assert!(h.0.get_selection().edge);
    // Delete takes the label first, then the line.
    h.click(x, y);
    assert_eq!(h.0.get_selection().label, "*");
    h.key(Key::Delete);
    assert_eq!(h.labels().len(), 1);
    h.key(Key::Delete);
    assert_eq!(h.0.get_edges(), 0);
}

#[test]
fn labels_keep_their_place_when_the_line_changes() {
    let h = Hand::joined(Command::RouteStraight);
    h.double(340., 290.);
    h.keys("near A");
    h.key(Key::Return);
    let along = h.labels()[0].1;
    h.0.invoke_command(Command::RouteAngled);
    h.key(Key::Escape);
    h.drag((670., 260.), (670., 460.));
    let (_, now, at) = h.labels()[0].clone();
    assert_eq!(now, along);
    assert!(at.0 < 445., "still near A: {at:?}");
}

#[test]
fn shift_keeps_a_label_on_the_line_and_escape_lets_go() {
    let h = Hand::joined(Command::RouteStraight);
    h.double(340., 290.);
    h.keys("x");
    h.key(Key::Return);
    let before = h.labels();
    // It may stand beside the line, so take it where it is drawn.
    let drawn = h.0.get_label_boxes().row_data(0).unwrap();
    let (x, y) = (drawn.left + drawn.w / 2., drawn.top + drawn.h / 2.);
    h.press(x, y);
    h.hover(x + 60., y + 40.);
    assert_eq!(h.0.get_held_label(), "x");
    h.key(Key::Escape);
    h.release(x + 60., y + 40.);
    assert_eq!(h.labels(), before);
    h.down(Key::Shift);
    h.drag((x, y), (x + 100., y + 40.));
    h.up(Key::Shift);
    let at = h.labels()[0].2;
    assert!(
        (at.0 - x - 100.).abs() < 1.5 && (at.1 - 290.).abs() < 0.5,
        "{at:?}"
    );
}

#[test]
fn an_arabic_label_reads_from_the_right() {
    let h = Hand::joined(Command::RouteStraight);
    h.keys("نعم 2");
    h.key(Key::Return);
    assert_eq!(h.labels()[0].0, "نعم 2");
    assert!(h.0.get_selection().rtl);
}

#[test]
fn letters_are_shortcuts_again_without_a_connector() {
    let h = Hand::with_two();
    h.key("r");
    assert_eq!(h.0.get_nodes(), 3);
    assert!(!h.0.get_typing_open());
}

#[test]
fn several_connectors_change_their_look_in_one_step() {
    let h = Hand::with_lines();
    h.0.invoke_command(Command::SelectLines);
    assert_eq!(h.0.get_selection().lines, 3);
    assert!(h.0.get_selection_text().contains('3'));
    h.0.invoke_edit(Field::Weight, "4".into());
    h.0.invoke_edit(Field::Opacity, "50".into());
    h.0.invoke_edit(Field::Dash, "2".into());
    h.0.invoke_paint(Field::Stroke, slint::Color::from_rgb_u8(200, 10, 20));
    h.0.invoke_command(Command::EndArrow);
    assert_eq!(h.0.get_heads_open(), 2);
    assert_eq!(h.0.get_heads().row_count(), 35);
    h.key(Key::Home);
    h.key(Key::RightArrow);
    h.key(Key::RightArrow);
    h.key(Key::Return);
    assert_eq!(h.0.get_heads_open(), 0);
    let doc = h.saved();
    for e in &doc.pages()[0].edges {
        assert_eq!(e.stroke.width, 4.);
        assert_eq!(e.stroke.color, [200, 10, 20, 128]);
        assert_eq!(e.stroke.dash, [4., 8.]);
        assert_eq!(e.stroke.end_kind, rosoom_core::Arrow::ClassicThin);
    }
    h.0.invoke_command(Command::Undo);
    let doc = h.saved();
    let kinds = doc.pages()[0].edges.iter().map(|e| e.stroke.end_kind);
    assert!(
        kinds
            .into_iter()
            .all(|k| k != rosoom_core::Arrow::ClassicThin)
    );
    // One of them gets another width: the panel leaves it blank.
    h.key(Key::Escape);
    h.click(300., 420.);
    h.0.invoke_edit(Field::Weight, "1".into());
    h.0.invoke_command(Command::SelectLines);
    assert!(h.0.get_selection().mixed_weight);
    h.key(Key::Delete);
    assert_eq!(h.0.get_edges(), 0);
    h.0.invoke_command(Command::Undo);
    assert_eq!(h.0.get_edges(), 3);
}

#[test]
fn shift_clicks_and_a_box_select_connectors() {
    let h = Hand::with_lines();
    h.click(300., 420.);
    assert_eq!(h.0.get_selection().lines, 1);
    h.down(Key::Shift);
    h.click(300., 520.);
    assert_eq!(h.0.get_selection().lines, 2);
    h.click(300., 520.);
    h.up(Key::Shift);
    assert_eq!(h.0.get_selection().lines, 1);
    h.key(Key::Escape);
    h.drag((180., 400.), (560., 560.));
    assert_eq!(h.0.get_selection().lines, 2);
    assert_eq!(h.0.get_boxes().row_count(), 0);
}

#[test]
fn the_next_connector_looks_like_the_last_one() {
    let h = Hand::joined(Command::RouteStraight);
    h.0.invoke_edit(Field::Weight, "3".into());
    h.0.invoke_edit(Field::Dash, "1".into());
    h.0.invoke_command(Command::StartArrow);
    h.0.invoke_choose_head(true, 11);
    h.key(Key::Escape);
    h.key(Key::Delete);
    assert_eq!(h.0.get_edges(), 0);
    h.key(Key::Escape);
    h.drag(A_EAST, B_WEST);
    let stroke = h.stroke();
    assert_eq!(stroke.width, 3.);
    assert_eq!(stroke.dash, [9., 9.]);
    assert!(stroke.start_arrow);
    assert_eq!(stroke.start_kind, rosoom_core::Arrow::Diamond);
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

#[test]
fn a_flow_grows_by_clicks_and_by_keys() {
    let h = Hand::with_two();
    h.click(220., 290.);
    // Three clicks downwards, each from the new shape. The arrow that would
    // lead back is not there. The last shape is at the end of the page, and the
    // list must not cover its arrow.
    for n in 1..=3 {
        let s = h.0.get_selection();
        h.hover(s.left + s.w / 2., s.top + s.h / 2.);
        let arrows: Vec<_> = h.0.get_side_arrows().iter().collect();
        assert_eq!(arrows.len(), if n == 1 { 4 } else { 3 });
        let down = arrows.iter().find(|a| a.angle == 90.).unwrap();
        h.hover(down.x, down.y);
        let ahead = h.0.get_link_target();
        h.click(down.x, down.y);
        let new = h.0.get_selection();
        assert_eq!((ahead.left, ahead.top), (new.left, new.top));
        assert_eq!((h.0.get_nodes(), h.0.get_edges()), (2 + n, n));
    }
    for n in (0..3).rev() {
        h.0.invoke_command(Command::Undo);
        assert_eq!((h.0.get_nodes(), h.0.get_edges()), (2 + n, n));
    }

    // The same with Ctrl and an arrow key.
    h.click(220., 290.);
    let a = h.0.get_selection();
    h.down(Key::Control);
    h.key(Key::DownArrow);
    h.up(Key::Control);
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (3, 1));
    assert!(h.0.get_selection().top > a.top + a.h);
    // An arrow key alone moves the new shape.
    let new = h.0.get_selection();
    h.key(Key::DownArrow);
    assert!(h.0.get_selection().top > new.top && !h.0.get_offer_open());
    h.0.invoke_command(Command::Undo);
    h.0.invoke_command(Command::Undo);

    // With Shift the list takes the keys. A second click on the same shape in a
    // row would be a double click, which writes its label.
    h.click(640., 290.);
    h.click(220., 290.);
    h.down(Key::Control);
    h.down(Key::Shift);
    h.key(Key::DownArrow);
    h.up(Key::Shift);
    h.up(Key::Control);
    assert!(h.0.get_offer_open());
    h.key(Key::RightArrow);
    h.key(Key::RightArrow);
    h.key(Key::Return);
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (3, 1));
    let added = h.saved().pages()[0].nodes.last().unwrap().clone();
    assert_eq!(added.kind, rosoom_core::edit::NodeKind::Ellipse);
    h.0.invoke_command(Command::Undo);
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (2, 0));
}

#[test]
fn a_lane_offers_shapes_and_the_arrows_have_names() {
    use i_slint_backend_testing::ElementHandle;
    // The lane is on the second layer.
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Two" parent="0"/><mxCell id="s" value="Lane" style="swimlane;startSize=30;" vertex="1" parent="2"><mxGeometry x="150" y="150" width="300" height="140" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let path = std::env::temp_dir().join(format!("rosoom-lane-{}.drawio", std::process::id()));
    std::fs::write(&path, xml).unwrap();
    let h = Hand::opened(Some(&path));
    std::fs::remove_file(&path).unwrap();
    h.0.set_layer(0);
    h.click(300., 165.);
    let lane = h.0.get_selection();
    assert_eq!(lane.label, "Lane");
    h.down(Key::Control);
    h.key(Key::DownArrow);
    h.up(Key::Control);
    assert!(h.0.get_offer_open());
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (1, 0));
    h.key(Key::Return);
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (2, 1));
    let new = h.0.get_selection();
    assert!(new.top >= lane.top + lane.h && new.w < lane.w);
    let page = h.saved().pages()[0].clone();
    assert!(page.nodes.iter().all(|n| n.layer == 1));
    assert_eq!(page.edges[0].layer, 1);
    h.0.invoke_command(Command::Undo);
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (1, 0));

    for (rtl, name) in [
        (false, "Add the next shape below"),
        (true, "إضافة الشكل التالي في الأسفل"),
    ] {
        let h = Hand::with_two();
        h.0.set_rtl(rtl);
        h.click(220., 290.);
        let s = h.0.get_selection();
        assert!(s.node);
        h.hover(s.left + s.w / 2., s.top + s.h / 2.);
        let arrow = ElementHandle::find_by_accessible_label(&h.0, name).next();
        arrow.expect(name).invoke_accessible_default_action();
        assert_eq!((h.0.get_nodes(), h.0.get_edges()), (3, 1), "{name}");
        assert!(h.0.get_selection().top > s.top + s.h);
    }
}

#[test]
fn a_step_to_a_shape_that_is_there_connects_it() {
    let h = Hand::with_two();
    h.click(670., 290.);
    h.0.invoke_edit(Field::X, "390".into());
    h.click(220., 290.);
    h.down(Key::Control);
    h.key(Key::RightArrow);
    h.up(Key::Control);
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (2, 1));
    assert_eq!(h.0.get_selection().label, "B");
    assert_eq!(
        h.ends(),
        [end("A", Port::Floating), end("B", Port::Floating)]
    );
}

#[test]
fn side_arrows_leave_the_handles_free() {
    let h = Hand::with_two();
    h.click(220., 290.);
    for (w, angle) in [("140", "0"), ("24", "0"), ("140", "30"), ("60", "45")] {
        h.0.invoke_edit(Field::Width, w.into());
        h.0.invoke_edit(Field::Rotation, angle.into());
        let s = h.0.get_selection();
        let (cx, cy) = (s.left + s.w / 2., s.top + s.h / 2.);
        h.hover(cx, cy);
        let (sin, cos) = s.angle.to_radians().sin_cos();
        let scale = h.0.get_scale();
        let arrows = h.0.get_side_arrows();
        assert_eq!(arrows.row_count(), 4);
        for arrow in arrows.iter() {
            for (x, y) in [
                (-1., -1.),
                (0., -1.),
                (1., -1.),
                (1., 0.),
                (1., 1.),
                (0., 1.),
                (-1., 1.),
                (-1., 0.),
            ] {
                let (x, y) = (x * s.w / 2., y * s.h / 2.);
                let at = (cx + x * cos - y * sin, cy + x * sin + y * cos);
                let gap = (arrow.x - at.0).hypot(arrow.y - at.1) * scale;
                // Half an arrow and half a handle.
                assert!(gap >= 9. + 6., "{w} {angle}: {gap}");
            }
        }
    }
}

/// One shape at 200, 200 with this label, in a window with room for all of the
/// inspector.
fn labeled(value: &str, style: &str) -> Hand {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" value="{value}" style="{style}" vertex="1" parent="1"><mxGeometry x="200" y="200" width="200" height="120" as="geometry"/></mxCell></root></mxGraphModel>"#
    );
    let name = format!("rosoom-labeled-{}-{n}.drawio", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, xml).unwrap();
    let h = Hand::opened(Some(&path));
    std::fs::remove_file(&path).unwrap();
    h.0.window().set_size(LogicalSize::new(1360., 1400.));
    h
}

/// A click in a field of the inspector.
fn click_field(h: &Hand, label: &str) {
    let mut all = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&h.0, label);
    // The caret in the drawing has the same name, and no width. So has the
    // caption above the field, which has no role.
    let none = Some(i_slint_backend_testing::AccessibleRole::None);
    let field = all.find(|e| e.accessible_role() != none && e.size().width > 10.);
    let field = field.expect(label);
    let (p, s) = (field.absolute_position(), field.size());
    let position = LogicalPosition::new(p.x + s.width / 2., p.y + s.height / 2.);
    let button = LEFT;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        h.0.window().dispatch_event(event);
    }
}

fn hold(h: &Hand, held: Key, key: impl Into<SharedString>) {
    let held = SharedString::from(held);
    h.down(held.clone());
    h.key(key);
    h.up(held);
}

#[test]
fn the_inspector_takes_the_label_over_from_the_shape() {
    for (value, style, field, after) in [
        ("Old", "html=1;", "Shape label", "Oldxy"),
        (
            "Old&#10;more",
            "html=0;fontStyle=1;rosoomTitle=1;",
            "Subtitle",
            "Old\nmorexy",
        ),
        (
            "Old&#10;more",
            "html=0;fontStyle=1;rosoomTitle=1;",
            "Shape label",
            "Oldxy\nmore",
        ),
    ] {
        let h = labeled(value, style);
        h.double(300., 260.);
        assert!(h.0.get_text_open());
        click_field(&h, field);
        // On a Mac, End moves no caret in a field, but Cmd+Right does. Slint
        // calls that key Control.
        if cfg!(target_os = "macos") {
            hold(&h, Key::Control, Key::RightArrow);
        } else {
            h.key(Key::End);
        }
        h.keys("xy");
        assert_eq!(h.0.get_selection().label, after, "{field}");
        assert!(!h.0.get_text_open());
        h.0.invoke_command(Command::Undo);
        let label = value.replace("&#10;", "\n");
        assert_eq!(h.0.get_selection().label, label, "one step to undo");
    }
}

#[test]
fn a_click_beside_the_fields_leaves_the_keys_with_the_label() {
    let h = labeled("Old", "html=1;");
    h.double(300., 260.);
    let none = Some(i_slint_backend_testing::AccessibleRole::None);
    let caption =
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&h.0, "Shape label")
            .find(|e| e.accessible_role() == none)
            .expect("no caption");
    let (p, s) = (caption.absolute_position(), caption.size());
    let position = LogicalPosition::new(p.x + s.width / 2., p.y + s.height / 2.);
    let button = LEFT;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        h.0.window().dispatch_event(event);
    }
    h.key(Key::End);
    h.keys("xy");
    assert_eq!(h.0.get_selection().label, "Oldxy");
    assert!(h.0.get_text_open());
    // This would remove the shape if the keys were for the drawing.
    h.key(Key::Backspace);
    assert!(h.0.get_selection().node);
    assert_eq!(h.0.get_selection().label, "Oldx");
}

#[test]
fn a_text_size_is_for_the_words_it_was_typed_for() {
    let state = |h: &Hand| {
        let doc = h.saved();
        let n = &doc.pages()[0].nodes[0];
        let html = n.html_label.as_deref().unwrap_or_default().to_owned();
        (n.font_size, n.font_family.clone(), n.text_color, html)
    };
    let start = || {
        let h = labeled("Big news", "html=1;");
        h.double(300., 260.);
        h.key(Key::End);
        for _ in 0..4 {
            hold(&h, Key::Shift, Key::LeftArrow);
        }
        h
    };
    let sized = |h: &Hand| {
        click_field(h, "Text size");
        hold(h, Key::Control, "a");
        h.keys("40");
    };
    // A click on the empty page, and one in the words.
    for (x, y) in [(700., 600.), (300., 260.)] {
        let h = start();
        let before = state(&h);
        sized(&h);
        h.click(x, y);
        let after = state(&h);
        assert_eq!(after.0, before.0);
        assert!(
            after.3.starts_with("Big ") && after.3.contains("40px"),
            "{after:?}"
        );
    }
    // Escape leaves it as it was, and the keys go on with the words.
    let h = start();
    let before = state(&h);
    sized(&h);
    h.key(Key::Escape);
    assert_eq!(state(&h), before);
    assert!(h.0.get_text_open());
    h.keys("day");
    assert_eq!(h.0.get_selection().label, "Big day");
    h.click(700., 600.);
    assert_eq!(state(&h).0, before.0);
    // A font and a color count at once.
    let h = start();
    h.0.invoke_edit(Field::Font, "Courier New".into());
    h.0.invoke_paint(Field::Ink, slint::Color::from_rgb_u8(200, 10, 20));
    let after = state(&h);
    assert_eq!((&after.1, after.2), (&before.1, before.2));
    assert!(
        after.3.contains("Courier New") && after.3.contains("#c80a14"),
        "{after:?}"
    );
}

#[test]
fn the_keys_stay_with_the_label_while_the_page_is_moved() {
    let h = labeled("Old", "html=1;");
    h.double(300., 260.);
    let button = PointerEventButton::Middle;
    let (from, to) = (h.at(600., 500.), h.at(640., 530.));
    for event in [
        WindowEvent::PointerMoved { position: from },
        WindowEvent::PointerPressed {
            position: from,
            button,
        },
        WindowEvent::PointerMoved { position: to },
        WindowEvent::PointerReleased {
            position: to,
            button,
        },
    ] {
        h.0.window().dispatch_event(event);
    }
    assert!(h.0.get_pan_x() != 0.);
    h.keys("New");
    assert_eq!(h.0.get_selection().label, "New");
}

#[test]
fn the_arrows_go_to_their_side_in_an_arabic_label() {
    let h = labeled("Old", "html=1;textDirection=rtl;");
    h.double(300., 260.);
    h.keys("بحر");
    h.key(Key::Home);
    h.keys("م");
    // Over one letter, to the left.
    h.key(Key::LeftArrow);
    h.keys("و");
    assert_eq!(h.0.get_selection().label, "مبوحر");
    h.key(Key::RightArrow);
    h.key(Key::RightArrow);
    h.keys("ا");
    assert_eq!(h.0.get_selection().label, "مابوحر");
}

/// The key that goes by words: Ctrl, or Option on a Mac.
const BY_WORD: Key = if cfg!(target_os = "macos") {
    Key::Alt
} else {
    Key::Control
};

/// A shape with this label. The caret is so many letters before its end, on the
/// shape or in the inspector.
fn writing(html: &str, inspector: bool, back: usize) -> Hand {
    let h = labeled(&in_a_file(html), "html=1;");
    if inspector {
        h.click(300., 260.);
        click_field(&h, "Shape label");
        for _ in 0..30 {
            h.key(Key::RightArrow);
        }
    } else {
        h.double(300., 260.);
        h.key(Key::End);
    }
    for _ in 0..back {
        h.key(Key::LeftArrow);
    }
    h
}

fn in_a_file(html: &str) -> String {
    let html = html.replace('&', "&amp;").replace('<', "&lt;");
    html.replace('>', "&gt;")
}

fn markup(h: &Hand) -> Option<String> {
    let html = h.saved().pages()[0].nodes[0].html_label.clone();
    html.as_deref().map(str::to_owned)
}

/// The mark of a row goes as a whole, as without Ctrl.
#[test]
fn by_words_the_mark_of_a_row_is_deleted_whole() {
    for (tag, one, two) in [("ol", "1. ", "2. "), ("ul", "• ", "• ")] {
        for inspector in [false, true] {
            let what = format!("{tag}, inspector: {inspector}");
            let undone = |h: &Hand, html: &str| {
                h.0.invoke_command(Command::Undo);
                assert_eq!(markup(h).as_deref(), Some(html), "{what}");
            };

            let html = format!("<{tag}><li>One</li><li>Two</li></{tag}>");
            // Before "Two".
            let h = writing(&html, inspector, 3);
            assert_eq!(h.0.get_selection().label, format!("{one}One\n{two}Two"));
            hold(&h, BY_WORD, Key::Backspace);
            assert_eq!(
                h.0.get_selection().label,
                format!("{one}One\nTwo"),
                "{what}"
            );
            undone(&h, &html);

            // After "One".
            let back = "Two\n".len() + two.chars().count();
            let h = writing(&html, inspector, back);
            hold(&h, BY_WORD, Key::Delete);
            let joined = format!("<{tag}><li>OneTwo</li></{tag}>");
            assert_eq!(markup(&h), Some(joined), "{what}");
            undone(&h, &html);

            // A row without words.
            let html = format!("<{tag}><li>One</li><li></li></{tag}>");
            let h = writing(&html, inspector, 0);
            assert_eq!(h.0.get_selection().label, format!("{one}One\n{two}"));
            hold(&h, BY_WORD, Key::Backspace);
            let label = h.0.get_selection().label;
            assert_eq!(label.trim_end(), format!("{one}One"), "{what}");
            undone(&h, &html);
        }
    }
}

#[test]
fn by_words_a_deletion_stays_in_its_row_of_a_list() {
    for inspector in [false, true] {
        // One more space after the mark.
        let html = "<ol><li>One</li><li>&nbsp;Two</li></ol>";
        let h = writing(html, inspector, 3);
        hold(&h, BY_WORD, Key::Backspace);
        let label = h.0.get_selection().label;
        assert_eq!(label, "1. One\n2. Two", "inspector: {inspector}");
        h.0.invoke_command(Command::Undo);
        assert_eq!(markup(&h).as_deref(), Some(html));

        // Before the "?", with no word up to the end of the row.
        let html = "<ol><li>Really?</li><li>Two</li></ol>";
        let h = writing(html, inspector, "?\n2. Two".len());
        hold(&h, BY_WORD, Key::Delete);
        let label = h.0.get_selection().label;
        assert_eq!(label, "1. Really\n2. Two", "inspector: {inspector}");
        h.0.invoke_command(Command::Undo);
        assert_eq!(markup(&h).as_deref(), Some(html));
    }
}

#[test]
fn by_words_the_mark_goes_whole_in_the_label_of_a_connector() {
    let value = in_a_file("<ol><li>One</li><li>Two</li></ol>");
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" value="{value}" style="html=1;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="150" y="400" as="sourcePoint"/><mxPoint x="600" y="400" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#
    );
    let path = std::env::temp_dir().join(format!("rosoom-by-words-{}.drawio", std::process::id()));
    std::fs::write(&path, xml).unwrap();
    let h = Hand::opened(Some(&path));
    // The label as the file has it.
    let markup = || {
        h.0.invoke_write_file(path.to_str().unwrap().into(), true);
        let xml = std::fs::read_to_string(&path).unwrap();
        let cell = xml.split("<mxCell ").find(|c| c.contains("edge=\"1\""));
        let value = cell.unwrap().split("value=\"").nth(1).unwrap();
        value.split('"').next().unwrap().to_owned()
    };
    let before = markup();
    assert_eq!(before.matches("li").count(), 4, "{before}");
    h.click(200., 400.);
    assert!(h.0.get_selection().edge);
    h.key(Key::F2);
    assert!(h.0.get_typing_open());
    assert_eq!(h.0.get_typing_text(), "1. One\n2. Two");
    h.key(Key::End);
    for _ in 0..3 {
        h.key(Key::LeftArrow);
    }
    hold(&h, BY_WORD, Key::Backspace);
    h.key(Key::Return);
    assert!(!h.0.get_typing_open());
    assert_eq!(h.labels()[0].0, "1. One\nTwo");
    h.0.invoke_command(Command::Undo);
    assert_eq!(markup(), before);
    std::fs::remove_file(&path).unwrap();
}

/// The rules are the kit's, and tested there.
#[test]
fn by_words_the_arrows_follow_an_arabic_label() {
    let mac = cfg!(target_os = "macos");
    let held = if mac { Key::Alt } else { Key::Control };
    let h = labeled("Old", "html=1;textDirection=rtl;");
    h.double(300., 260.);
    h.keys("بحر بر");
    h.key(Key::Home);
    hold(&h, held, Key::LeftArrow);
    h.keys("م");
    // On a Mac at the end of the word, else at the start of the next one.
    let label = if mac {
        "بحرم بر"
    } else {
        "بحر مبر"
    };
    assert_eq!(h.0.get_selection().label, label);
    if !mac {
        h.key(Key::End);
        hold(&h, held, Key::Backspace);
        assert_eq!(h.0.get_selection().label, "بحر ");
        // The number of a row in a list is one word with its dot.
        let list = "&lt;ol&gt;&lt;li&gt;One&lt;/li&gt;&lt;/ol&gt;";
        let h = labeled(list, "html=1;");
        h.double(300., 260.);
        h.key(Key::Home);
        hold(&h, held, Key::RightArrow);
        h.keys("x");
        assert_eq!(h.0.get_selection().label, "1. xOne");
    }
    // The end of a row is a step of its own.
    let h = labeled("ab", "html=0;");
    h.double(300., 260.);
    h.keys("one two");
    h.key(Key::Return);
    h.keys("six");
    h.key(Key::UpArrow);
    h.key(Key::Home);
    for _ in 0..3 {
        hold(&h, held, Key::RightArrow);
    }
    h.keys("!");
    assert_eq!(h.0.get_selection().label, "one two\n!six");
}

#[test]
fn escape_drops_only_what_its_own_field_waits_with() {
    let h = labeled("Old", "html=1;");
    h.click(300., 260.);
    click_field(&h, "X");
    hold(&h, Key::Control, "a");
    h.keys("abc");
    // It is no number, so it goes on waiting.
    click_field(&h, "Text size");
    assert!(!h.0.invoke_flush());
    h.key(Key::Escape);
    assert!(!h.0.invoke_flush(), "the other field still waits");
    click_field(&h, "X");
    h.key(Key::Escape);
    assert!(h.0.invoke_flush());
    assert!(h.0.get_selection().node && h.0.get_selection().left == 200.);
}

#[test]
fn a_waiting_text_size_counts_before_the_next_letter_on_the_shape() {
    let h = labeled("Big news", "html=1;");
    h.double(300., 260.);
    h.key(Key::End);
    for _ in 0..4 {
        hold(&h, Key::Shift, Key::LeftArrow);
    }
    click_field(&h, "Text size");
    hold(&h, Key::Control, "a");
    h.keys("40");
    h.click(300., 260.);
    h.keys("!");
    let doc = h.saved();
    let n = &doc.pages()[0].nodes[0];
    assert_eq!(n.label.replace('!', ""), "Big news");
    assert_eq!(n.label.len(), 9);
    assert_ne!(n.font_size, 40.);
    // Only the word that was selected.
    let html = n.html_label.as_deref().unwrap();
    assert!(html.starts_with('B') && html.contains("40px"), "{html}");
}

#[test]
fn one_arrow_goes_over_english_and_arabic_rows() {
    let h = labeled("ab", "html=0;");
    h.double(300., 260.);
    h.keys("ab");
    h.key(Key::Return);
    h.keys("بح");
    h.key(Key::Return);
    h.keys("cd");
    for _ in 0..3 {
        h.key(Key::UpArrow);
        h.key(Key::Home);
    }
    for _ in 0..8 {
        h.key(Key::RightArrow);
    }
    h.keys("!");
    assert_eq!(h.0.get_selection().label, "ab\nبح\ncd!");
}

/// Shown while a target is picked with the keyboard, A to B.
fn picking() -> Hand {
    let h = Hand::with_two();
    h.key(Key::RightArrow);
    h.key("c");
    h.key(Key::RightArrow);
    finish_painting(&h.0);
    assert!(h.0.get_connecting() && h.0.get_live_tiles().row_count() > 0);
    h
}

#[test]
fn another_document_never_stays_under_the_picture_of_the_last_one() {
    let clean = |h: &Hand| {
        // Also when a frame that was asked for before comes only now.
        for _ in 0..2 {
            assert_eq!(h.0.get_live_tiles().row_count(), 0);
            assert!(h.0.get_tiles().row_count() > 0, "the page is shown");
            finish_painting(&h.0);
        }
        assert!(h.route().is_empty());
    };
    let h = picking();
    h.0.invoke_open_templates();
    let card = h.0.get_template_cards().row_data(0).unwrap();
    h.0.invoke_choose_template(card.index, true);
    assert!(!h.0.get_templates_open() && !h.0.get_can_undo());
    clean(&h);

    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("plain.svg");
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg' width='90' height='60'><rect width='20' height='20'/></svg>").unwrap();
    let h = picking();
    h.0.invoke_open_file(svg.to_str().unwrap().into());
    assert_eq!(h.0.get_live_tiles().row_count(), 0);
    finish_painting(&h.0);
    assert!(h.0.get_view_only(), "{}", h.0.get_error());
    clean(&h);
}

#[test]
fn a_shape_dragged_back_to_its_start_is_shown_there() {
    let h = Hand::joined(Command::RouteAngled);
    let before = h.saved().pages()[0].clone();
    h.press(670., 310.);
    for _ in 0..2 {
        h.hover(670., 400.);
        h.hover(670., 510.);
        finish_painting(&h.0);
        assert!(h.0.get_live_tiles().row_count() > 0);
        // Back to the very point, and the pointer rests there.
        h.hover(670., 310.);
        finish_painting(&h.0);
        assert_eq!(h.0.get_live_tiles().row_count(), 0);
        assert!(h.route().is_empty() && h.0.get_route_line().commands.is_empty());
    }
    h.release(670., 310.);
    let after = h.saved().pages()[0].clone();
    assert_eq!(after.nodes[1].bounds, before.nodes[1].bounds);
    let line = |p: &rosoom_core::edit::DiagramPage| p.route(p.edges[0].id).unwrap().points;
    assert_eq!(line(&after), line(&before));
}

#[test]
fn ctrl_n_without_shift_still_opens_templates() {
    let h = Hand::with_two();
    h.click(220., 290.);
    h.down(Key::Control);
    h.key("n");
    h.up(Key::Control);
    assert!(h.0.get_templates_open());
    assert_eq!((h.0.get_nodes(), h.0.get_edges()), (2, 0));
}

#[test]
fn next_follows_reading_order_and_connected_includes_the_line() {
    // Backends can report either the base key or the shifted character.
    for (rtl, next, kind, connected) in [
        (false, "n", "k", "j"),
        (false, "N", "K", "J"),
        (true, "ى", "ن", "ت"),
        (true, "آ", "،", "ـ"),
    ] {
        let h = Hand::with_two();
        h.0.set_rtl(rtl);
        h.click(if rtl { 670. } else { 220. }, 290.);
        let x = h.0.get_selection().left;
        h.down(Key::Control);
        h.down(Key::Shift);
        h.key(next);
        h.up(Key::Shift);
        h.up(Key::Control);
        assert!(
            !h.0.get_templates_open(),
            "Ctrl+Shift+{next} opened templates"
        );
        assert_eq!(
            (h.0.get_nodes(), h.0.get_edges()),
            (3, 1),
            "Ctrl+Shift+{next}"
        );
        assert_eq!(h.0.get_selection().left < x, rtl);
        h.down(Key::Control);
        h.down(Key::Shift);
        h.key(kind);
        h.up(Key::Shift);
        h.up(Key::Control);
        assert_eq!(
            h.0.get_selection_text().as_str(),
            if rtl {
                "الأشكال المحددة: 3"
            } else {
                "3 shapes selected"
            }
        );
        h.0.invoke_command(Command::SelectLines);
        assert!(h.0.get_selection().edge);
        h.down(Key::Control);
        h.down(Key::Shift);
        h.key(connected);
        h.up(Key::Shift);
        h.up(Key::Control);
        assert_eq!(
            h.0.get_selection_text().as_str(),
            if rtl {
                "الأشكال المحددة: 2، الموصلات المحددة: 1"
            } else {
                "Shapes selected: 2, connectors selected: 1"
            }
        );
        h.0.invoke_command(Command::Remove);
        assert_eq!((h.0.get_nodes(), h.0.get_edges()), (1, 0));
        h.0.invoke_command(Command::Undo);
        assert_eq!((h.0.get_nodes(), h.0.get_edges()), (3, 1));
    }
}

#[test]
fn selection_menu_exposes_named_actions_in_both_languages() {
    use i_slint_backend_testing::ElementHandle;
    for rtl in [false, true] {
        let h = Hand::with_two();
        h.0.set_rtl(rtl);
        h.click(220., 290.);
        h.down(Key::Shift);
        h.key(Key::F10);
        h.up(Key::Shift);
        let row = |en: &str, ar: &str| {
            ElementHandle::find_by_accessible_label(&h.0, if rtl { ar } else { en })
                .find(|e| e.size().width > 0.)
                .unwrap_or_else(|| panic!("missing menu item {en}"))
        };
        assert_eq!(
            row(
                "Select all connectors Ctrl+Shift+E",
                "تحديد كل الموصلات Ctrl+Shift+E"
            )
            .accessible_enabled(),
            Some(false)
        );
        assert_eq!(
            row("Select connected Ctrl+Shift+J", "تحديد المتصل Ctrl+Shift+J").accessible_enabled(),
            Some(true)
        );
        assert_eq!(
            row(
                "Select same kind Ctrl+Shift+K",
                "تحديد النوع نفسه Ctrl+Shift+K"
            )
            .accessible_enabled(),
            Some(true)
        );
        row("Select all shapes Ctrl+A", "تحديد كل الأشكال Ctrl+A")
            .invoke_accessible_default_action();
        assert!(h.0.get_selection().multiple);
    }
}

#[test]
fn quick_styles_keep_connector_controls_in_both_languages() {
    use i_slint_backend_testing::ElementHandle;
    for rtl in [false, true] {
        let h = Hand::joined(Command::RouteAngled);
        h.0.window().set_size(LogicalSize::new(1360., 2600.));
        h.0.set_rtl(rtl);
        let control = |en: &str, ar: &str| {
            ElementHandle::find_by_accessible_label(&h.0, if rtl { ar } else { en })
                .find(|e| {
                    e.size().width > 0.
                        && e.accessible_role()
                            != Some(i_slint_backend_testing::AccessibleRole::None)
                })
                .unwrap_or_else(|| panic!("missing {en}"))
        };
        control("Line type", "نوع الخط");
        control("Line pattern", "نمط الخط");
        control("Pencil", "قلم").invoke_accessible_default_action();
        assert!(h.0.get_selection().drawn);
        assert!(
            h.0.get_visual_notice()
                .contains(if rtl { "قلم" } else { "Pencil" })
        );
        h.0.invoke_command(Command::Undo);
        assert!(!h.0.get_selection().drawn);
        control("Dotted", "منقّط").invoke_accessible_default_action();
        assert_eq!(h.0.get_selection().dash, 2);
    }
}

#[test]
fn enter_applies_one_gallery_preset_in_one_undo_step() {
    let h = Hand::with_two();
    h.click(220., 290.);
    h.down(Key::Control);
    h.key("k");
    h.up(Key::Control);
    h.keys("Quick styles");
    h.key(Key::Return);
    h.key(Key::Return);
    let selected = h.0.get_selection();
    assert!(selected.gradient && selected.shaded && selected.glossy);
    h.0.invoke_command(Command::Undo);
    let selected = h.0.get_selection();
    assert!(!selected.gradient && !selected.shaded && !selected.glossy);
}

#[test]
fn connector_controls_have_translated_names_and_edit_the_selected_line() {
    use i_slint_backend_testing::ElementHandle;
    let h = Hand::joined(Command::RouteStraight);
    // Resize after the drag so the lower inspector fields are inside the
    // Flickable viewport when the testing backend walks the accessible tree.
    h.0.window().set_size(LogicalSize::new(1360., 2400.));
    assert!(h.0.get_inspector_shown());
    for rtl in [false, true] {
        h.0.set_rtl(rtl);
        for (en, ar) in [
            ("Line type", "نوع الخط"),
            ("Line jump", "قفزة الخط"),
            ("Start gap", "مسافة البداية"),
            ("End gap", "مسافة النهاية"),
            ("Jump size", "حجم القفزة"),
            ("Body width", "عرض الخط"),
            ("Dash pattern", "نمط الشرط"),
        ] {
            let name = if rtl { ar } else { en };
            assert!(
                ElementHandle::find_by_accessible_label(&h.0, name).any(|e| e.size().width > 0.
                    && e.accessible_role() != Some(i_slint_backend_testing::AccessibleRole::None)),
                "missing connector control {name} (rtl={rtl})"
            );
        }
    }
    for (field, value) in [
        (Field::LineShape, "1"),
        (Field::LineWidth, "12"),
        (Field::JumpKind, "3"),
        (Field::JumpSize, "9"),
        (Field::StartSpace, "4"),
        (Field::EndSpace, "7"),
        (Field::EndFill, "0"),
        (Field::FixedDash, "1"),
        (Field::Pattern, "1 4 6 4"),
    ] {
        h.0.invoke_edit(field, value.into());
    }
    let s = h.stroke();
    assert_eq!(s.line_shape, rosoom_core::LineShape::Link);
    assert_eq!(s.line_width, Some(12.));
    assert_eq!(
        s.jump,
        Some(rosoom_core::Jump {
            kind: rosoom_core::JumpKind::Sharp,
            size: 9.
        })
    );
    assert_eq!((s.start_space, s.end_space), (4., 7.));
    assert!(s.fixed_dash && !s.end_fill);
    assert_eq!(s.dash, [1., 4., 6., 4.]);
}

#[test]
fn keyboard_attachment_and_reroute_report_the_result_in_both_languages() {
    let h = Hand::with_two();
    h.drag(A_EAST, (650., 300.));
    h.0.set_rtl(false);
    h.0.invoke_command(Command::NextEnd);
    assert!(h.0.get_route_status().contains("Connector end"));
    assert_ne!(h.ends()[1], end("B", Port::Floating));
    h.0.invoke_command(Command::Undo);
    assert_eq!(h.ends()[1], end("B", Port::Floating));
    h.0.set_rtl(true);
    h.0.invoke_command(Command::Reroute);
    assert!(h.0.get_route_status().contains("الموصلات"));
}

#[test]
fn custom_colour_and_opacity_in_both_languages() {
    use i_slint_backend_testing::ElementHandle;
    use rosoom_slint::ColourTools;
    for rtl in [false, true] {
        let h = Hand::new();
        h.0.window().set_size(LogicalSize::new(1360., 2600.));
        h.0.set_rtl(rtl);
        h.0.invoke_insert(0);
        let tools = h.0.global::<ColourTools>();
        let sample = tools.invoke_parse("17, 34, 51".into());
        assert!(sample.valid);
        assert_eq!(sample.hex.as_str(), "#112233");
        assert!(!tools.invoke_parse("#11223300".into()).valid);
        let button = if rtl {
            "اللون والعتامة"
        } else {
            "Colour and opacity"
        };
        ElementHandle::find_by_accessible_label(&h.0, button)
            .next()
            .unwrap()
            .invoke_accessible_default_action();
        let apply = if rtl {
            "تطبيق اللون"
        } else {
            "Apply colour"
        };
        assert!(
            ElementHandle::find_by_accessible_label(&h.0, apply)
                .next()
                .is_some()
        );
        let original = h.0.get_selection().fill;
        h.0.invoke_visual_style("fillColor=#112233;".into(), sample.hex.clone());
        assert!(h.0.get_visual_notice().contains("#112233"));
        assert_eq!(h.0.get_selection().fill, sample.paint);
        assert_eq!(tools.get_recent().row_data(0), Some(sample.hex));
        h.0.invoke_command(Command::Undo);
        assert_eq!(h.0.get_selection().fill, original);
        h.0.invoke_command(Command::Redo);
        h.0.invoke_visual_style("fillOpacity=0;".into(), "0%".into());
        assert_eq!(h.0.get_selection().fill.alpha(), 0);
        h.0.invoke_command(Command::Undo);
        assert_eq!(h.0.get_selection().fill, sample.paint);
        h.0.invoke_command(Command::Lock);
        assert_eq!(h.0.get_selection().locked, 1);
        h.0.invoke_visual_style("fillColor=#ABCDEF;opacity=0;".into(), "blocked".into());
        assert!(!h.0.get_visual_notice().contains("blocked"));
        assert_eq!(h.saved().pages()[0].nodes[0].fill, Some([17, 34, 51, 255]));
    }
}

#[test]
fn connector_line_and_label_alpha_are_independent() {
    let h = Hand::joined(Command::RouteAngled);
    h.0.invoke_visual_style(
        "strokeColor=#831743;opacity=50;strokeOpacity=40;textOpacity=70;fontColor=#102030;".into(),
        "50%".into(),
    );
    assert!(h.0.get_visual_notice().contains("50%"));
    assert_eq!(h.0.get_selection().stroke.alpha(), 51);
    h.0.invoke_command(Command::Undo);
    assert_eq!(h.0.get_selection().stroke.alpha(), 255);
    h.0.invoke_command(Command::Redo);
    let again = h.saved();
    let edge = &again.pages()[0].edges[0];
    assert_eq!(edge.stroke.color, [131, 23, 67, 51]);
    assert_eq!(edge.label_color, Some([16, 32, 48, 179]));
}
