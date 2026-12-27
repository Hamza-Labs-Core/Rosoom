// SPDX-License-Identifier: MPL-2.0
//! Shapes and icons that are dragged onto the drawing from the panes beside it,
//! with real pointer and key events.
use i_slint_backend_testing::ElementHandle;
use rosoom_core::edit::{DiagramPage, DiagramSession};
use rosoom_slint::{Command, EditorWindow, editor};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;

include!("support/speak.rs");

const LEFT: PointerEventButton = PointerEventButton::Left;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    Preset,
    Shelf,
    Cloud,
}
const ALL: [Source; 3] = [Source::Preset, Source::Shelf, Source::Cloud];

struct Hand(EditorWindow);

impl Hand {
    fn new(arabic: bool) -> Self {
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let ui = editor(None).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        speak(arabic);
        assert_eq!(ui.get_rtl(), arabic);
        Self(ui)
    }
    /// Some time goes by, and the window sees what has changed.
    fn wait(&self) {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(2));
    }
    fn send(&self, event: WindowEvent) {
        self.0.window().dispatch_event(event);
    }
    fn hover(&self, (x, y): (f32, f32)) {
        let position = LogicalPosition::new(x, y);
        self.send(WindowEvent::PointerMoved { position });
    }
    fn press(&self, (x, y): (f32, f32)) {
        self.wait();
        self.hover((x, y));
        let position = LogicalPosition::new(x, y);
        let button = LEFT;
        self.send(WindowEvent::PointerPressed { position, button });
    }
    fn release(&self, (x, y): (f32, f32)) {
        let position = LogicalPosition::new(x, y);
        let button = LEFT;
        self.send(WindowEvent::PointerReleased { position, button });
        self.wait();
    }
    fn wheel(&self, (x, y): (f32, f32), delta_y: f32) {
        self.hover((x, y));
        self.send(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(x, y),
            delta_x: 0.,
            delta_y,
        });
        self.wait();
    }
    fn key(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.send(WindowEvent::KeyPressed { text: text.clone() });
        self.send(WindowEvent::KeyReleased { text });
        self.wait();
    }
    /// The middle of what has this name and can be seen in the pane.
    fn find(&self, label: &str) -> Option<(f32, f32)> {
        ElementHandle::find_by_accessible_label(&self.0, label)
            .map(|e| (e.absolute_position(), e.size()))
            .filter(|(_, size)| size.width > 40. && size.height > 40.)
            .map(|(at, size)| (at.x + size.width / 2., at.y + size.height / 2.))
            .find(|(_, y)| (260. ..700.).contains(y))
    }
    /// A filtered shelf can have just one row, above the band used by
    /// the scrolling tests. Locate its button by name anywhere in the pane.
    fn search_tile(&self, name: &str, key: &str) -> (f32, f32) {
        let ui = &self.0;
        self.open(Source::Shelf);
        ui.set_shape_query(name.into());
        ui.invoke_search_shapes(ui.get_shape_query());
        self.wait();
        let first = ui.get_shape_tiles().row_data(0).expect("no search result");
        assert_eq!(first.key.as_str(), key);
        assert_eq!(first.label.as_str(), name);
        let button = ElementHandle::find_by_accessible_label(ui, name)
            .find(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button))
            .unwrap_or_else(|| panic!("missing shelf button for {name}"));
        let (at, size) = (button.absolute_position(), button.size());
        (at.x + size.width / 2., at.y + size.height / 2.)
    }
    /// Open the pane, and give the place of something in it.
    fn open(&self, from: Source) -> (f32, f32) {
        let ui = &self.0;
        let place = match from {
            Source::Preset => {
                assert!(!ui.get_cloud_open());
                let label = if ui.get_rtl() {
                    "بيضاوي"
                } else {
                    "Ellipse"
                };
                // The toolbar has smaller buttons.
                ElementHandle::find_by_accessible_label(ui, label)
                    .map(|e| (e.absolute_position(), e.size()))
                    .find(|(_, size)| size.height > 40.)
                    .map(|(at, size)| (at.x + size.width / 2., at.y + size.height / 2.))
            }
            Source::Shelf => {
                ui.invoke_show_library(true);
                self.wait();
                ui.get_shape_tiles()
                    .iter()
                    .find_map(|t| self.find(&t.label))
            }
            Source::Cloud => {
                ui.invoke_show_library(false);
                self.wait();
                ui.get_cloud_tiles().iter().find_map(|t| self.find(&t.hint))
            }
        };
        place.unwrap_or_else(|| panic!("nothing to drag: {from:?}"))
    }
    /// A place of the page in the window.
    fn at(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let ui = &self.0;
        (
            ui.get_sheet_x() + x * ui.get_scale(),
            ui.get_sheet_y() + y * ui.get_scale(),
        )
    }
    /// Take it, and move it to this place of the page, without letting go.
    fn carry(&self, from: (f32, f32), to: (f32, f32)) -> (f32, f32) {
        let to = self.at(to);
        self.press(from);
        self.hover((from.0, from.1 + 9.));
        self.hover(((from.0 + to.0) / 2., (from.1 + to.1) / 2.));
        self.hover(to);
        to
    }
    /// Nothing of a drag is on the screen.
    fn is_clear(&self) -> bool {
        let ui = &self.0;
        !ui.get_carrying()
            && ui.get_drag_box().w == 0.
            && ui.get_drag_art().size().width == 0
            && ui.get_live_tiles().row_count() == 0
            && ui.get_landing().w == 0.
            && ui.get_guide_x() < -900_000.
            && ui.get_guide_y() < -900_000.
            && ui.get_measures().row_count() == 0
    }
    fn page(&self) -> DiagramPage {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rosoom-carry-{}-{n}.drawio", std::process::id()));
        self.0
            .invoke_write_file(path.to_str().unwrap().into(), true);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        DiagramSession::from_drawio(&bytes).unwrap().pages()[0].clone()
    }
}

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 1. && (a.1 - b.1).abs() < 1.
}

#[test]
fn each_source_lands_under_the_pointer_and_one_undo_takes_it_away() {
    for arabic in [false, true] {
        for from in ALL {
            for zoomed in [false, true] {
                let hand = Hand::new(arabic);
                let ui = &hand.0;
                let what = format!("{from:?}, Arabic {arabic}, zoomed {zoomed}");
                let source = hand.open(from);
                if zoomed {
                    ui.set_zoom(2.);
                    ui.invoke_pan_view(70., -40.);
                    hand.wait();
                }
                let view = ui.invoke_view_centre();
                let to = (view.x + 25., view.y - 35.);
                assert!(!ui.get_dirty() && hand.is_clear(), "{what}");
                hand.press(source);
                hand.hover((source.0 + 2., source.1 + 3.));
                assert!(!ui.get_carrying(), "a shake, {what}");
                // Straight down counts too.
                hand.hover((source.0 + 2., source.1 + 9.));
                assert!(ui.get_carrying(), "{what}");
                assert!(ui.get_carry_art().size().width > 0, "{what}");
                assert_eq!(ui.get_drag_box().w, 0., "{what}");
                let there = hand.at(to);
                hand.hover(there);
                let b = ui.get_drag_box();
                assert!(near((b.left + b.w / 2., b.top + b.h / 2.), to), "{what}");
                assert!(ui.get_drag_art().size().width > 0, "{what}");
                assert_eq!(ui.get_nodes(), 0, "{what}");
                hand.release(there);
                assert_eq!(ui.get_error(), "", "{what}");
                assert_eq!(ui.get_nodes(), 1, "{what}");
                assert!(hand.is_clear() && ui.get_dirty(), "{what}");
                let s = ui.get_selection();
                assert!(s.node, "{what}");
                assert!(near((s.left + s.w / 2., s.top + s.h / 2.), to), "{what}");
                assert!(near((s.left, s.top), (b.left, b.top)), "{what}");
                assert!(near((s.w, s.h), (b.w, b.h)), "{what}");
                ui.invoke_command(Command::Undo);
                assert_eq!(ui.get_nodes(), 0, "{what}");
                assert!(!ui.get_can_undo(), "{what}");
            }
        }
    }
}

#[test]
fn a_scrolled_pane_stays_where_it_is_and_the_wheel_still_scrolls_it() {
    for arabic in [false, true] {
        for from in ALL {
            let hand = Hand::new(arabic);
            let ui = &hand.0;
            if from == Source::Preset {
                // Too low for all of its layers.
                ui.window().set_size(LogicalSize::new(1360., 440.));
            }
            let first = hand.open(from);
            let preset = if arabic { "بيضاوي" } else { "Ellipse" };
            let labels: Vec<SharedString> = match from {
                Source::Preset => vec![preset.into()],
                Source::Shelf => ui.get_shape_tiles().iter().map(|t| t.label).collect(),
                Source::Cloud => ui.get_cloud_tiles().iter().map(|t| t.hint).collect(),
            };
            let name = labels
                .iter()
                .find(|l| from == Source::Preset || hand.find(l) == Some(first))
                .unwrap();
            let places = || -> Vec<(f32, f32)> {
                ElementHandle::find_by_accessible_label(ui, name)
                    .map(|e| (e.absolute_position().x, e.absolute_position().y))
                    .collect()
            };
            let before = places();
            hand.wheel(first, -30.);
            let after = places();
            assert_ne!(before, after, "the wheel, {from:?}, Arabic {arabic}");
            let source = (first.0, first.1 + after[0].1 - before[0].1);
            let view = ui.invoke_view_centre();
            let to = hand.carry(source, (view.x, view.y));
            assert!(ui.get_drag_box().w > 0., "{from:?}, Arabic {arabic}");
            assert_eq!(places(), after, "the drag, {from:?}, Arabic {arabic}");
            hand.release(to);
            let s = ui.get_selection();
            assert_eq!(ui.get_nodes(), 1);
            assert!(near(
                (s.left + s.w / 2., s.top + s.h / 2.),
                (view.x, view.y)
            ));
        }
    }
}

#[test]
fn escape_or_a_release_beside_the_drawing_adds_nothing() {
    for arabic in [false, true] {
        for from in ALL {
            let hand = Hand::new(arabic);
            let ui = &hand.0;
            let source = hand.open(from);
            let (open, view) = (ui.get_cloud_open(), ui.invoke_view_centre());
            let to = hand.carry(source, (view.x, view.y));
            assert!(ui.get_carrying());
            hand.key(Key::Escape);
            assert!(hand.is_clear(), "{from:?}");
            // The same when the drawing already shows it.
            hand.release(to);
            hand.carry(source, (view.x, view.y));
            hand.wait();
            // The pane beside it may have changed the zoom.
            let end = std::time::Instant::now() + Duration::from_secs(60);
            while ui.get_zoom_preview() && std::time::Instant::now() < end {
                std::thread::sleep(Duration::from_millis(2));
                ui.invoke_zoom_ready();
            }
            assert!(ui.get_live_tiles().row_count() > 0, "{from:?}");
            hand.key(Key::Escape);
            assert!(hand.is_clear(), "{from:?}");
            // It ends the drag and nothing else, and the rest of it is ignored.
            assert_eq!(ui.get_cloud_open(), open);
            hand.hover((to.0 + 20., to.1));
            assert!(hand.is_clear(), "{from:?}");
            hand.release((to.0 + 20., to.1));
            assert!(hand.is_clear(), "{from:?}");
            assert_eq!(ui.get_nodes(), 0);
            // Beside it are the pane itself, the inspector and the title bar.
            let far = if arabic { 40. } else { 1320. };
            for outside in [(source.0, source.1 + 30.), (far, 400.), (680., 8.)] {
                let to = hand.carry(source, (view.x, view.y));
                assert!(ui.get_drag_box().w > 0.);
                hand.hover(outside);
                assert_eq!(ui.get_drag_box().w, 0., "{from:?} {outside:?}");
                assert!(ui.get_carrying());
                hand.hover(to);
                assert!(ui.get_drag_box().w > 0.);
                hand.hover(outside);
                hand.release(outside);
                assert!(hand.is_clear(), "{from:?} {outside:?}");
                assert_eq!(ui.get_nodes(), 0, "{from:?} {outside:?}");
            }
            assert!(!ui.get_dirty());
        }
    }
}

#[test]
fn a_click_still_adds_one_shape() {
    for arabic in [false, true] {
        for from in ALL {
            let hand = Hand::new(arabic);
            let source = hand.open(from);
            hand.press(source);
            hand.hover((source.0 + 3., source.1 - 3.));
            hand.release((source.0 + 3., source.1 - 3.));
            assert_eq!(hand.0.get_nodes(), 1, "{from:?}");
            assert_eq!(hand.0.get_error(), "");
            assert!(hand.0.get_selection().node && hand.is_clear());
        }
    }
}

#[test]
fn a_lane_takes_what_is_dropped_on_it() {
    for arabic in [false, true] {
        for from in ALL {
            let hand = Hand::new(arabic);
            let ui = &hand.0;
            ui.invoke_place_shape("pool".into(), false, 0., 0.);
            let p = hand.page();
            let lane = p.pool_lanes(p.nodes[0].id)[2];
            let b = p.nodes.iter().find(|n| n.id == lane).unwrap().bounds;
            let count = ui.get_nodes();
            let source = hand.open(from);
            let to = hand.carry(source, b.center());
            let mark = ui.get_landing();
            assert_eq!((mark.top, mark.h), (b.y, b.h), "{from:?}");
            hand.release(to);
            assert!(hand.is_clear());
            assert_eq!(ui.get_nodes(), count + 1);
            let p = hand.page();
            let lane = p.pool_lanes(p.nodes[0].id)[2];
            assert_eq!(p.nodes.last().unwrap().group_id, Some(lane), "{from:?}");
            ui.invoke_command(Command::Undo);
            assert_eq!(ui.get_nodes(), count);
        }
    }
}

#[test]
fn guides_and_the_grid_hold_a_dragged_shape() {
    let hand = Hand::new(false);
    let ui = &hand.0;
    let view = ui.invoke_view_centre();
    ui.invoke_place_shape("rectangle".into(), true, view.x - 200., view.y);
    let other = ui.get_selection();
    let level = other.top + other.h / 2.;
    let source = hand.open(Source::Preset);
    let to = hand.carry(source, (view.x + 130., level + 2.));
    assert!(ui.get_guide_y() > -900_000.);
    hand.release(to);
    let s = ui.get_selection();
    assert!((s.top + s.h / 2. - level).abs() < 0.1, "{}", s.top);
    ui.invoke_command(Command::Undo);
    // The grid works without the guides.
    ui.set_guides(false);
    ui.set_grid(true);
    let step = ui.get_grid_spacing();
    let to = hand.carry(source, (view.x + 133., view.y + 47.));
    hand.release(to);
    let s = ui.get_selection();
    for v in [s.left / step, s.top / step] {
        assert!((v - v.round()).abs() < 0.01, "{v}");
    }
}

#[test]
fn what_is_typed_next_is_the_label() {
    for from in ALL {
        let hand = Hand::new(false);
        let ui = &hand.0;
        // The search field has the keys in two of the panes.
        let source = hand.open(from);
        let view = ui.invoke_view_centre();
        let to = hand.carry(source, (view.x, view.y));
        hand.release(to);
        assert_eq!(ui.get_nodes(), 1);
        for letter in ["v", "a", "t"] {
            hand.key(letter);
        }
        assert_eq!(ui.get_nodes(), 1, "no shortcut, {from:?}");
        assert_eq!(ui.get_selection().label, "vat", "{from:?}");
        assert_eq!(ui.get_shape_query(), "");
        assert_eq!(ui.get_cloud_query(), "");
    }
    // Not after something else: the letter is a shortcut again.
    let hand = Hand::new(false);
    let source = hand.open(Source::Preset);
    let view = hand.0.invoke_view_centre();
    let to = hand.carry(source, (view.x, view.y));
    hand.release(to);
    hand.press(to);
    hand.release(to);
    hand.key("r");
    assert_eq!(hand.0.get_nodes(), 2);
}

#[test]
fn a_locked_or_hidden_layer_takes_nothing() {
    for action in [1, 2] {
        for from in ALL {
            let hand = Hand::new(false);
            let ui = &hand.0;
            ui.invoke_layer_action(0, action, Default::default());
            let source = hand.open(from);
            let view = ui.invoke_view_centre();
            let to = hand.carry(source, (view.x, view.y));
            assert!(hand.is_clear(), "{from:?}");
            assert_ne!(ui.get_error(), "", "{from:?}");
            hand.release(to);
            assert_eq!(ui.get_nodes(), 0, "{from:?}");
            assert!(hand.is_clear());
        }
    }
}

#[test]
fn a_drag_ends_when_its_ground_goes_away() {
    type Change = fn(&EditorWindow);
    let changes: [(&str, Change); 6] = [
        ("the pane", |ui| ui.set_rail_open(false)),
        ("the library", |ui| {
            ui.set_cloud_open(!ui.get_cloud_open());
        }),
        ("the page", |ui| ui.invoke_switch_page(0)),
        ("a dialog", |ui| ui.set_dialog_open(true)),
        ("an update", |ui| ui.set_update_installing(true)),
        ("view only", |ui| ui.set_view_only(true)),
    ];
    for (name, change) in changes {
        for from in ALL {
            let hand = Hand::new(false);
            let ui = &hand.0;
            ui.invoke_command(Command::AddPage);
            hand.wait();
            assert_eq!(ui.get_page(), 1);
            let source = hand.open(from);
            let view = ui.invoke_view_centre();
            let to = hand.carry(source, (view.x, view.y));
            assert!(ui.get_carrying() && ui.get_drag_box().w > 0.);
            change(ui);
            hand.wait();
            assert!(hand.is_clear(), "{name}, {from:?}");
            hand.hover((to.0 + 9., to.1));
            hand.release((to.0 + 9., to.1));
            assert!(hand.is_clear(), "{name}, {from:?}");
            assert_eq!(ui.get_nodes(), 0, "{name}, {from:?}");
        }
    }
}

#[test]
fn nothing_is_dragged_while_an_update_is_installed() {
    for from in ALL {
        let hand = Hand::new(false);
        let source = hand.open(from);
        let view = hand.0.invoke_view_centre();
        hand.0.set_update_installing(true);
        let to = hand.carry(source, (view.x, view.y));
        assert!(hand.is_clear(), "{from:?}");
        hand.release(to);
        assert_eq!(hand.0.get_nodes(), 0, "{from:?}");
    }
}

#[test]
fn the_link_tool_is_no_shape_to_drag() {
    let hand = Hand::new(false);
    let ui = &hand.0;
    let link = ElementHandle::find_by_accessible_label(ui, "Link")
        .map(|e| (e.absolute_position(), e.size()))
        .find(|(at, size)| at.x < 186. && size.width > 40.)
        .expect("the Link tool");
    let source = (link.0.x + link.1.width / 2., link.0.y + link.1.height / 2.);
    let view = ui.invoke_view_centre();
    let to = hand.carry(source, (view.x, view.y));
    assert!(hand.is_clear());
    hand.release(to);
    assert_eq!(ui.get_nodes(), 0);
}

#[test]
fn another_button_ends_the_drag_and_the_next_click_works() {
    for from in ALL {
        let hand = Hand::new(false);
        let ui = &hand.0;
        let source = hand.open(from);
        let view = ui.invoke_view_centre();
        // Over the drawing, and back over the pane, where a release could be a click.
        for back in [false, true] {
            let mut to = hand.carry(source, (view.x, view.y));
            if back {
                to = source;
                hand.hover(to);
            }
            assert!(ui.get_carrying());
            let button = PointerEventButton::Right;
            let position = LogicalPosition::new(to.0, to.1);
            hand.send(WindowEvent::PointerPressed { position, button });
            assert!(hand.is_clear(), "{from:?}");
            hand.send(WindowEvent::PointerReleased { position, button });
            hand.release(to);
            assert!(hand.is_clear(), "{from:?}");
            assert_eq!(ui.get_nodes(), 0, "{from:?}, back {back}");
        }
        hand.press(source);
        hand.release(source);
        assert_eq!(ui.get_nodes(), 1, "a click, {from:?}");
        // A click can put the tile in another place, among the recent ones.
        let source = hand.open(from);
        let to = hand.carry(source, (view.x, view.y));
        assert!(ui.get_carrying(), "{from:?}");
        hand.release(to);
        assert_eq!(ui.get_nodes(), 2, "a drag, {from:?}");
    }
}

#[test]
fn a_letter_is_a_shortcut_again_after_something_else() {
    type Act = fn(&Hand);
    let acts: [(&str, Act); 4] = [
        ("Ctrl+S", |hand| {
            let held: SharedString = Key::Control.into();
            hand.send(WindowEvent::KeyPressed { text: held.clone() });
            hand.key("s");
            hand.send(WindowEvent::KeyReleased { text: held });
            assert!(!hand.0.get_dirty() && !hand.0.get_dialog_open());
        }),
        ("the wheel", |hand| {
            let view = hand.0.invoke_view_centre();
            let before = hand.0.get_scale();
            hand.wheel(hand.at((view.x, view.y)), 60.);
            assert_ne!(hand.0.get_scale(), before);
        }),
        ("the grid", |hand| hand.0.set_grid(true)),
        ("a command", |hand| hand.0.invoke_command(Command::Copy)),
    ];
    for (n, (name, act)) in acts.into_iter().enumerate() {
        let hand = Hand::new(false);
        let ui = &hand.0;
        let path =
            std::env::temp_dir().join(format!("rosoom-landed-{}-{n}.drawio", std::process::id()));
        ui.invoke_write_file(path.to_str().unwrap().into(), false);
        let source = hand.open(Source::Preset);
        let view = ui.invoke_view_centre();
        let to = hand.carry(source, (view.x, view.y));
        hand.release(to);
        assert_eq!(ui.get_nodes(), 1, "{name}");
        act(&hand);
        hand.key("r");
        std::fs::remove_file(path).unwrap();
        assert_eq!(ui.get_nodes(), 2, "{name}");
        assert_eq!(ui.get_selection().label, "", "{name}");
    }
}

#[test]
fn a_table_and_a_pool_are_dragged_into_a_lane_whole() {
    for arabic in [false, true] {
        for key in ["table", "poolVertical"] {
            let hand = Hand::new(arabic);
            let ui = &hand.0;
            ui.invoke_place_shape("pool".into(), false, 0., 0.);
            let p = hand.page();
            let lane = p.pool_lanes(p.nodes[0].id)[2];
            let b = p.nodes.iter().find(|n| n.id == lane).unwrap().bounds;
            let count = ui.get_nodes();
            hand.open(Source::Shelf);
            let query = if key == "table" { "table" } else { "lanes" };
            ui.set_shape_query(query.into());
            ui.invoke_search_shapes(query.into());
            hand.wait();
            let tile = ui.get_shape_tiles().iter().find(|t| t.key == key);
            let label = tile.unwrap_or_else(|| panic!("no {key}")).label;
            let source = ElementHandle::find_by_accessible_label(ui, &label)
                .map(|e| (e.absolute_position(), e.size()))
                .find(|(_, size)| size.height > 40.)
                .map(|(at, size)| (at.x + size.width / 2., at.y + size.height / 2.))
                .unwrap();
            let to = hand.carry(source, b.center());
            let mark = ui.get_landing();
            assert_eq!((mark.top, mark.h), (b.y, b.h), "{key}");
            hand.release(to);
            assert_eq!(ui.get_error(), "", "{key}");
            assert!(hand.is_clear(), "{key}");
            let p = hand.page();
            let lane = p.pool_lanes(p.nodes[0].id)[2];
            let inside = p.nodes.iter().filter(|n| n.group_id == Some(lane));
            assert_eq!(inside.count(), 1, "{key}");
            assert!(ui.get_nodes() > count + 1, "{key}");
            ui.invoke_command(Command::Undo);
            assert_eq!(ui.get_nodes(), count, "{key}");
        }
    }
}

#[test]
fn a_drag_ends_the_writing_of_a_label_and_keeps_its_words() {
    for from in ALL {
        let hand = Hand::new(false);
        let ui = &hand.0;
        let view = ui.invoke_view_centre();
        ui.invoke_place_shape("rectangle".into(), true, view.x - 180., view.y - 120.);
        let source = hand.open(from);
        // On its shape, where the search field does not have the keys.
        let there = hand.at((view.x - 180., view.y - 120.));
        hand.press(there);
        hand.release(there);
        hand.key(Key::F2);
        assert!(ui.get_text_open(), "{from:?}");
        for letter in ["a", "b"] {
            hand.key(letter);
        }
        assert_eq!(ui.get_selection().label, "ab");
        let to = hand.carry(source, (view.x + 60., view.y + 90.));
        assert!(ui.get_carrying() && ui.get_drag_box().w > 0., "{from:?}");
        assert!(!ui.get_text_open(), "{from:?}");
        hand.release(to);
        assert_eq!(ui.get_nodes(), 2, "{from:?}");
        assert!(hand.page().nodes.iter().any(|n| n.label == "ab"));
        ui.invoke_command(Command::Undo);
        assert_eq!(ui.get_nodes(), 1, "{from:?}");
        assert_eq!(hand.page().nodes[0].label, "ab");
    }
}

#[test]
fn a_new_list_under_the_pressed_tile_ends_the_drag() {
    for from in [Source::Shelf, Source::Cloud] {
        for moved in [false, true] {
            let hand = Hand::new(false);
            let ui = &hand.0;
            let source = hand.open(from);
            let view = ui.invoke_view_centre();
            let to = hand.at((view.x, view.y));
            hand.press(source);
            if moved {
                hand.hover(to);
                assert!(ui.get_carrying());
            }
            if from == Source::Shelf {
                ui.invoke_search_shapes("star".into());
            } else {
                ui.invoke_search_cloud("s3".into());
            }
            hand.wait();
            // The new tiles are there from here on.
            hand.find("");
            hand.hover((to.0 + 5., to.1));
            hand.release((to.0 + 5., to.1));
            assert!(hand.is_clear(), "{from:?}, moved {moved}");
            assert_eq!(ui.get_nodes(), 0, "{from:?}, moved {moved}");
            // And the next drag works.
            let source = hand.open(from);
            let to = hand.carry(source, (view.x, view.y));
            hand.release(to);
            assert_eq!(ui.get_nodes(), 1, "{from:?}, moved {moved}");
        }
    }
}

#[test]
fn architecture_search_announces_and_inserts_from_the_keyboard() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        let ui = &hand.0;
        let name = if rtl { "نظام C4" } else { "C4 system" };
        hand.search_tile(name, "c4System");
        let search = if rtl {
            "البحث في الأشكال"
        } else {
            "Search shapes"
        };
        let field = ElementHandle::find_by_accessible_label(ui, search)
            .find(|e| e.size().width > 0.)
            .expect("missing shape search field");
        let (at, size) = (field.absolute_position(), field.size());
        let center = (at.x + size.width / 2., at.y + size.height / 2.);
        hand.press(center);
        hand.release(center);
        hand.key(Key::DownArrow);
        assert_eq!(field.accessible_description().as_deref(), Some(name));
        hand.key(Key::Return);
        hand.wait();
        assert_eq!(ui.get_error(), "");
        let page = hand.page();
        assert_eq!(page.nodes.len(), 1);
        assert_eq!(page.nodes[0].rtl, Some(rtl));
        assert!(
            page.nodes[0]
                .source_style
                .contains("rosoomArchitecture=c4System")
        );
    }
}

#[test]
fn dragging_a_relation_leaves_only_a_connector() {
    let hand = Hand::new(false);
    let ui = &hand.0;
    let source = hand.search_tile("C4 relation", "c4Relation");
    let view = ui.invoke_view_centre();
    let to = hand.carry(source, (view.x, view.y));
    hand.release(to);
    assert_eq!(ui.get_error(), "");
    let page = hand.page();
    assert!(page.nodes.is_empty());
    assert_eq!(page.edges.len(), 1);
    assert!(page.edges[0].stroke.end_arrow);
}

#[test]
fn change_shape_searches_both_languages_and_announces_without_inserting() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        let ui = &hand.0;
        ui.invoke_place_shape("rectangle".into(), false, 0., 0.);
        hand.wait();
        ui.invoke_change_picker();
        hand.wait();
        hand.key(Key::Escape);
        hand.wait();
        assert!(!ui.get_cloud_open());
        ui.invoke_change_picker();
        hand.wait();
        let search = if rtl {
            "البحث عن شكل بديل"
        } else {
            "Search replacement shapes"
        };
        let field = ElementHandle::find_by_accessible_label(ui, search)
            .find(|e| e.size().width > 0.)
            .unwrap();
        let query = if rtl { "Diamond" } else { "معين" };
        ui.set_shape_query(query.into());
        ui.invoke_search_shapes(query.into());
        hand.wait();
        hand.key(Key::DownArrow);
        let name = if rtl { "معين" } else { "Diamond" };
        assert_eq!(field.accessible_description().as_deref(), Some(name));
        // key advances the mock clock by two seconds. Read the live message
        // before its four-second timer clears it.
        hand.key(Key::Return);
        assert_eq!(ui.get_error(), "");
        assert!(!ui.get_cloud_open());
        assert_eq!(
            ui.get_route_status(),
            if rtl {
                "تم تغيير الشكل"
            } else {
                "Shape changed"
            }
        );
        assert!(
            ElementHandle::find_by_accessible_label(ui, ui.get_route_status().as_str())
                .next()
                .is_some()
        );
        i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(5));
        assert_eq!(ui.get_route_status(), "");
        let page = hand.page();
        assert_eq!(page.nodes.len(), 1);
        assert_eq!(page.nodes[0].kind, rosoom_core::edit::NodeKind::Diamond);
        ui.invoke_command(Command::Undo);
        assert_eq!(
            hand.page().nodes[0].kind,
            rosoom_core::edit::NodeKind::Rectangle
        );
    }
}
