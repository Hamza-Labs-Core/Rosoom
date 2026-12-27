// SPDX-License-Identifier: MPL-2.0
//! Find shapes and connectors by their labels and data, and copy data from one
//! to others, with the keys, the buttons and in Arabic.
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use rosoom_core::edit::DiagramSession;
use rosoom_slint::{Command, EditorWindow, FoundRow, editor};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

#[path = "support/vsdx.rs"]
mod vsdx;

const FILE: &str = r##"<mxfile><diagram id="p" name="Ground floor"><mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<object label="Server" owner="منى" rack="4" id="a"><mxCell style="html=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="80" as="geometry"/></mxCell></object>
<object label="Switch" owner="Sara" id="b"><mxCell style="html=0;" vertex="1" parent="1"><mxGeometry x="300" y="40" width="160" height="80" as="geometry"/></mxCell></object>
<object label="" owner="Sara" id="c"><mxCell style="html=0;" vertex="1" parent="1"><mxGeometry x="720" y="600" width="160" height="80" as="geometry"/></mxCell></object>
<object label="Safe" owner="Omar" id="d"><mxCell style="html=0;locked=1;movable=0;resizable=0;rotatable=0;deletable=0;editable=0;connectable=0;" vertex="1" parent="1"><mxGeometry x="40" y="400" width="160" height="80" as="geometry"/></mxCell></object>
<object label="Cable" speed="1 Gb/s" id="e"><mxCell style="html=0;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell></object>
</root></mxGraphModel></diagram><diagram id="q" name="First floor"><mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<object label="Printer" owner="Sara" id="f"><mxCell style="html=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="80" as="geometry"/></mxCell></object>
</root></mxGraphModel></diagram></mxfile>"##;

const SERVER: (f32, f32) = (120., 80.);

fn new_path() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("rosoom-find-{}-{n}.drawio", std::process::id()))
}

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

fn pairs(entries: &[(&str, &str)]) -> Vec<(String, String)> {
    let own = |(n, v): &(&str, &str)| ((*n).to_owned(), (*v).to_owned());
    entries.iter().map(own).collect()
}

struct Hand(EditorWindow);

impl Hand {
    fn new(rtl: bool) -> Self {
        Self::with_file(rtl, FILE)
    }
    fn with_file(rtl: bool, file: &str) -> Self {
        Self::open(rtl, new_path(), file.as_bytes())
    }
    fn open(rtl: bool, path: PathBuf, file: &[u8]) -> Self {
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        std::fs::write(&path, file).unwrap();
        let ui = editor(Some(&path)).unwrap();
        std::fs::remove_file(path).unwrap();
        ui.set_rtl(rtl);
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 1000.));
        Self(ui)
    }
    fn send(&self, event: WindowEvent) {
        self.0.window().dispatch_event(event);
    }
    fn click(&self, (x, y): (f32, f32)) {
        // Slow clicks, not double ones.
        wait(2000);
        let ui = &self.0;
        let position = LogicalPosition::new(
            ui.get_sheet_x() + x * ui.get_scale(),
            ui.get_sheet_y() + y * ui.get_scale(),
        );
        let button = PointerEventButton::Left;
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed { position, button });
        self.send(WindowEvent::PointerReleased { position, button });
        wait(1);
    }
    fn control(&self, key: &str) {
        let control = || Key::Control.into();
        self.send(WindowEvent::KeyPressed { text: control() });
        self.key(key);
        self.send(WindowEvent::KeyReleased { text: control() });
        wait(1);
    }
    fn key(&self, key: impl Into<SharedString>) {
        let text = key.into();
        self.send(WindowEvent::KeyPressed { text: text.clone() });
        self.send(WindowEvent::KeyReleased { text });
        wait(1);
    }
    /// Open the search and write there.
    fn find(&self, key: &str, words: &str) -> Vec<FoundRow> {
        self.control(key);
        assert!(self.0.get_find_open() && self.0.get_asking());
        for letter in words.chars() {
            self.key(letter);
        }
        assert_eq!(self.0.get_find_query(), words);
        self.0.get_found().iter().collect()
    }
    fn button(&self, label: &str) -> ElementHandle {
        ElementHandle::find_by_accessible_label(&self.0, label)
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .find(|e| e.size().width > 0.)
            .unwrap_or_else(|| panic!("no button {label}"))
    }
    /// The names and values of what is selected, in the window for them.
    fn data(&self) -> Vec<(String, String)> {
        self.control("m");
        assert!(self.0.get_data_open() && self.0.get_data_kind() > 0);
        let rows = self.0.get_data_shape();
        let rows = rows.iter().map(|r| (r.name.into(), r.value.into()));
        let rows = rows.collect();
        self.key(Key::Escape);
        rows
    }
    fn saved(&self) -> DiagramSession {
        let path = new_path();
        let name = path.to_str().unwrap().into();
        self.0.invoke_write_file(name, true);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        DiagramSession::from_drawio(&bytes).unwrap()
    }
}

/// A text without the signs that keep its direction.
fn plain(text: &str) -> String {
    text.replace(['\u{2068}', '\u{2069}'], "")
}

#[test]
fn a_visio_field_can_be_found_and_read_with_the_keyboard() {
    let body = "<Cell N='TxtAngle' V='0.25'/>
        <Section N='Field'><Row IX='0'><Cell N='Value' V='طلب جديد'/></Row></Section>
        <Section N='Paragraph'><Row IX='0'><Cell N='Flags' V='1'/></Row></Section>
        <Text><fld IX='0'/></Text>";
    let shape = vsdx::shape("ID='1'", (4., 4.), (3., 1.), body);
    let bytes = vsdx::Drawing::default().page("ID='0'", "", &shape).write();
    let hand = Hand::open(true, new_path().with_extension("vsdx"), &bytes);
    assert!(!hand.0.get_view_only());
    let found = hand.find("ب", "طلب");
    assert_eq!(found.len(), 1);
    assert_eq!(plain(&found[0].title), "طلب جديد");
    let row = ElementHandle::find_by_accessible_label(&hand.0, found[0].title.as_str())
        .find(|e| e.accessible_role() == Some(AccessibleRole::ListItem))
        .unwrap();
    assert_eq!(row.accessible_item_selected(), Some(true));
    hand.key(Key::Return);
    assert!(!hand.0.get_find_open() && !hand.0.get_view_only());
}

#[test]
fn the_keys_find_data_on_every_page_and_go_there() {
    let hand = Hand::new(false);
    let ui = &hand.0;
    let found = hand.find("f", "OWNER sara");
    let titles: Vec<_> = found.iter().map(|f| plain(&f.title)).collect();
    assert_eq!(titles, ["Switch", "Shape without a label", "Printer"]);
    assert_eq!(plain(&found[0].detail), "owner: Sara");
    assert_eq!(plain(&found[2].page), "First floor");
    assert_eq!(ui.get_found_count(), "Results: 3");

    // Down past the end and back, then to the page of the last one.
    for _ in 0..5 {
        hand.key(Key::DownArrow);
    }
    assert_eq!(ui.get_found_row(), 2);
    hand.key(Key::UpArrow);
    hand.key(Key::DownArrow);
    hand.key(Key::Return);
    assert!(!ui.get_find_open());
    assert_eq!(ui.get_page(), 1);
    assert!(ui.get_selection().node && !ui.get_dirty());
    assert_eq!(hand.data(), pairs(&[("owner", "Sara")]));

    // The words are still there, and the same one is marked. This page is first.
    hand.control("f");
    assert_eq!(ui.get_find_query(), "OWNER sara");
    assert_eq!(ui.get_found_row(), 0);
    assert_eq!(plain(&ui.get_found().row_data(0).unwrap().title), "Printer");
    hand.key(Key::DownArrow);
    hand.key(Key::Return);
    assert_eq!(ui.get_page(), 0);
    assert!(ui.get_selection().node);

    // New words take the place of the old ones, and nothing is found.
    assert!(hand.find("f", "nobody").is_empty());
    assert_eq!(ui.get_found_count(), "No results");
    hand.key(Key::Return);
    assert!(ui.get_find_open(), "there is nowhere to go");
    hand.key(Key::Escape);
    assert!(!ui.get_find_open() && !ui.get_dirty());

    // The keys are for the drawing again.
    hand.control("a");
    assert!(ui.get_selection().multiple);
}

#[test]
fn a_connector_and_a_locked_shape_are_found_too() {
    let hand = Hand::new(false);
    let ui = &hand.0;
    let found = hand.find("F", "gb/s");
    assert_eq!(found.len(), 1);
    assert_eq!(plain(&found[0].title), "Cable");
    hand.key(Key::Return);
    assert!(ui.get_selection().edge);
    assert_eq!(hand.data(), pairs(&[("speed", "1 Gb/s")]));

    // It is picked as with a click, to unlock it.
    hand.find("f", "omar");
    hand.key(Key::Return);
    assert_eq!(ui.get_selection().locked, 1);
    assert_eq!(ui.get_error(), "");
}

#[test]
fn what_is_locked_in_a_group_or_with_its_layer_is_told_apart() {
    let locked =
        "html=0;locked=1;movable=0;resizable=0;rotatable=0;deletable=0;editable=0;connectable=0;";
    let place = r#"width="160" height="80" as="geometry"/></mxCell>"#;
    let file = format!(
        r##"<mxfile><diagram id="p" name="One"><mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="g" value="" style="group" vertex="1" connectable="0" parent="1"><mxGeometry x="40" y="40" width="400" height="80" as="geometry"/></mxCell>
<mxCell id="s" value="Safe" style="{locked}" vertex="1" parent="g"><mxGeometry {place}
<mxCell id="t" value="Free" style="html=0;" vertex="1" parent="g"><mxGeometry x="240" {place}
<mxCell id="2" value="Closed" style="locked=1;" parent="0"/>
<mxCell id="u" value="Vault" style="{locked}" vertex="1" parent="2"><mxGeometry x="40" y="300" {place}
<mxCell id="v" value="Door" style="html=0;" vertex="1" parent="2"><mxGeometry x="300" y="300" {place}
</root></mxGraphModel></diagram></mxfile>"##
    );
    let hand = Hand::with_file(false, &file);
    let ui = &hand.0;
    hand.key(Key::F9);
    let rows: Vec<_> = ui.get_found().iter().collect();
    assert_eq!(rows.len(), 5);
    assert!(plain(&rows[1].detail).contains(&plain(&rows[0].title)));
    assert_eq!(plain(&rows[3].detail), "Closed");
    ui.invoke_find("Closed door".into());
    assert_eq!(ui.get_found().row_count(), 1);
    hand.key(Key::Escape);
    // A click on this one means the group, and so does the search.
    assert_eq!(hand.find("f", "safe").len(), 1);
    hand.key(Key::Return);
    let picked = ui.get_selection();
    assert!(picked.node && picked.locked == 0, "{picked:?}");
    assert_eq!(picked.kind, 7, "the group");
    assert_eq!(ui.get_error(), "");
    // The layer is what keeps these, locked themselves or not.
    for words in ["vault", "door"] {
        assert_eq!(hand.find("f", words).len(), 1);
        hand.key(Key::Return);
        let picked = ui.get_selection();
        assert!(!picked.node && picked.locked == 0, "{words}: {picked:?}");
        assert!(ui.get_error().contains("locked layer"), "{words}");
    }
}

/// Each letter searches everything again and fills the list.
#[test]
fn a_search_in_a_large_drawing_keeps_up_with_typing() {
    let mut file = String::from(
        r#"<mxfile><diagram id="p" name="One"><mxGraphModel pageWidth="4000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#,
    );
    for i in 0..2000 {
        let (x, y) = (i % 50 * 75, i / 50 * 50);
        file.push_str(&format!(
            r#"<object id="v{i}" label="Rack {i}" owner="Sara" serial="SN-{i}"><mxCell style="html=0;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="64" height="36" as="geometry"/></mxCell></object>"#
        ));
    }
    let hand = Hand::with_file(false, &(file + "</root></mxGraphModel></diagram></mxfile>"));
    let ui = &hand.0;
    hand.key(Key::F9);
    assert_eq!(ui.get_found().row_count(), 2000);
    for _ in 0..30 {
        hand.key(Key::PageDown);
    }
    assert_eq!(ui.get_found_row(), 210);
    hand.key(Key::Return);
    assert!(ui.get_selection().node);
    hand.control("f");
    let mut worst = Duration::ZERO;
    for words in ["s", "sa", "sar", "sara", "sara 1", "sara nobody"] {
        let time = |_| {
            let start = std::time::Instant::now();
            ui.invoke_find(words.into());
            ui.window().request_redraw();
            wait(1);
            start.elapsed()
        };
        worst = worst.max((0..3).map(time).min().unwrap());
        if words == "sara" {
            assert_eq!(ui.get_found().row_count(), 200);
            assert_eq!(ui.get_found_count(), "Showing the first 200 results");
        }
    }
    println!("search in 2,000 shapes: {worst:?} for the slowest letter");
    // Far from the usual time, so that a busy computer does not fail it.
    assert!(worst < Duration::from_millis(500), "{worst:?}");
}

#[test]
fn a_place_out_of_sight_comes_into_view() {
    let hand = Hand::new(false);
    let ui = &hand.0;
    ui.set_zoom(4.);
    ui.invoke_pan_view(1500., 1100.);
    wait(1);
    hand.find("f", "shape sara");
    assert!(ui.get_found().row_count() == 0, "its kind is not its label");
    hand.key(Key::Escape);
    hand.find("f", "sara");
    hand.key(Key::DownArrow);
    hand.key(Key::Return);
    wait(1);
    assert_eq!(ui.get_zoom(), 4.);
    let x = ui.get_sheet_x() + 800. * ui.get_scale();
    let y = ui.get_sheet_y() + 640. * ui.get_scale();
    assert!((200. ..1160.).contains(&x), "{x}");
    assert!((100. ..950.).contains(&y), "{y}");
}

#[test]
fn it_works_in_arabic_with_the_mouse_and_other_letters() {
    let hand = Hand::new(true);
    let ui = &hand.0;
    // Another form of the last letter.
    let found = hand.find("ب", "مني");
    assert_eq!(found.len(), 1);
    assert_eq!(plain(&found[0].detail), "owner: منى");
    assert_eq!(ui.get_found_count(), "عدد النتائج: 1");
    let name = |f: &FoundRow| format!("{}. {}. {}", f.title, f.detail, f.page);
    let row = ElementHandle::find_by_accessible_label(ui, &name(&found[0]))
        .find(|e| e.accessible_role() == Some(AccessibleRole::ListItem))
        .unwrap();
    assert_eq!(row.accessible_item_selected(), Some(true));
    let (at, size) = (row.absolute_position(), row.size());
    let position = LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.);
    let button = PointerEventButton::Left;
    hand.send(WindowEvent::PointerMoved { position });
    hand.send(WindowEvent::PointerPressed { position, button });
    hand.send(WindowEvent::PointerReleased { position, button });
    wait(1);
    assert!(!ui.get_find_open() && ui.get_selection().node);
    assert_eq!(hand.data(), pairs(&[("owner", "منى"), ("rack", "4")]));
}

#[test]
fn data_is_copied_to_all_that_is_selected() {
    let hand = Hand::new(false);
    let ui = &hand.0;
    hand.click(SERVER);
    assert_eq!(hand.button("Paste data").accessible_enabled(), Some(false));
    hand.button("Copy data").invoke_accessible_default_action();
    wait(1);
    assert!(ui.get_data_copied() && !ui.get_dirty());

    ui.invoke_command(Command::SelectAll);
    hand.button("Paste data").invoke_accessible_default_action();
    wait(1);
    let saved = hand.saved();
    let page = &saved.pages()[0];
    let data = |id| saved.cell_data(0, id).unwrap().entries;
    let copied = pairs(&[("owner", "منى"), ("rack", "4")]);
    for shape in &page.nodes[..3] {
        assert_eq!(data(shape.id), copied, "{}", shape.label);
    }
    // The locked one keeps its own.
    assert_eq!(data(page.nodes[3].id), pairs(&[("owner", "Omar")]));

    // All of it is one step.
    ui.invoke_command(Command::Undo);
    assert!(!ui.get_dirty());

    // On a connector, beside what it has.
    hand.find("f", "cable");
    hand.key(Key::Return);
    ui.invoke_command(Command::PasteData);
    let all = pairs(&[("speed", "1 Gb/s"), ("owner", "منى"), ("rack", "4")]);
    assert_eq!(hand.data(), all);
}

#[test]
fn outline_reads_across_each_row_and_navigates_without_editing() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        let ui = &hand.0;
        let before = hand.saved();
        hand.key(Key::F9);
        assert!(ui.get_outline_open() && ui.get_find_open());
        let rows: Vec<_> = ui.get_found().iter().collect();
        assert_eq!(rows.len(), 5);
        assert_eq!(plain(&rows[0].title), if rtl { "Switch" } else { "Server" });
        assert_eq!(plain(&rows[4].page), "First floor");
        for ch in "first printer".chars() {
            hand.key(ch);
        }
        assert_eq!(ui.get_found().row_count(), 1);
        hand.key(Key::Return);
        assert_eq!(ui.get_page(), 1);
        assert!(ui.get_selection().node);
        assert!(!ui.get_dirty());
        assert_eq!(before.pages(), hand.saved().pages());
    }
}

#[test]
fn fullscreen_restores_panels_and_respects_modal_escape_and_page_limits() {
    let hand = Hand::new(false);
    let ui = &hand.0;
    let panels = (ui.get_rail_shown(), ui.get_inspector_shown());
    hand.key(Key::F11);
    assert!(ui.get_presenting());
    assert!(!ui.get_rail_shown() && !ui.get_inspector_shown());
    hand.key(Key::PageUp);
    assert_eq!(ui.get_page(), 0);
    hand.key(Key::PageDown);
    hand.key(Key::PageDown);
    assert_eq!(ui.get_page(), 1);
    hand.key(Key::PageUp);
    assert_eq!(ui.get_page(), 0);
    hand.key(Key::F9);
    hand.key(Key::Escape);
    assert!(ui.get_presenting() && !ui.get_find_open());
    hand.key(Key::Escape);
    assert!(!ui.get_presenting());
    assert_eq!((ui.get_rail_shown(), ui.get_inspector_shown()), panels);
    assert!(!ui.get_dirty());
}

#[test]
fn map_click_drag_and_outline_pan_keep_zoom_and_history() {
    let hand = Hand::new(false);
    let ui = &hand.0;
    ui.set_zoom(4.);
    hand.send(WindowEvent::KeyPressed {
        text: Key::Alt.into(),
    });
    hand.key(Key::F7);
    hand.send(WindowEvent::KeyReleased {
        text: Key::Alt.into(),
    });
    assert!(ui.get_map_open());
    let map =
        ElementHandle::find_by_accessible_label(ui, "Overview map, use Alt and arrows to pan")
            .next()
            .unwrap();
    let origin = map.absolute_position();
    let size = map.size();
    let at =
        |u: f32| LogicalPosition::new(origin.x + size.width * u, origin.y + size.height * 0.75);
    let button = PointerEventButton::Left;
    let position = at(0.8);
    hand.send(WindowEvent::PointerMoved { position });
    hand.send(WindowEvent::PointerPressed { position, button });
    let first = ui.get_pan_x();
    assert!(first < 0. && ui.get_pan_y() < 0.);
    let position = at(0.6);
    hand.send(WindowEvent::PointerMoved { position });
    hand.send(WindowEvent::PointerReleased { position, button });
    assert!(ui.get_pan_x() > first);
    let previous = ui.get_pan_x();
    hand.send(WindowEvent::KeyPressed {
        text: Key::Alt.into(),
    });
    hand.key(Key::LeftArrow);
    hand.send(WindowEvent::KeyReleased {
        text: Key::Alt.into(),
    });
    assert!(ui.get_pan_x() > previous);
    hand.send(WindowEvent::KeyPressed {
        text: Key::Alt.into(),
    });
    hand.key(Key::F7);
    hand.send(WindowEvent::KeyReleased {
        text: Key::Alt.into(),
    });
    assert!(!ui.get_map_open());
    hand.key(Key::F9);
    hand.key(Key::Return);
    assert!(ui.get_selection().node && ui.get_pan_x() > 0.);
    assert_eq!(ui.get_zoom(), 4.);
    assert!(!ui.get_dirty() && !ui.get_can_undo());
}

#[test]
fn reader_announces_steps_checks_and_connections_in_both_directions() {
    for rtl in [false, true] {
        let file = FILE
            .replace(r#"label="Server""#, r#"label="Server" description="خادم""#)
            .replacen(
                "html=0;",
                "html=0;fontSize=8;fontColor=#eeeeee;fillColor=#ffffff;",
                1,
            );
        let hand = Hand::with_file(rtl, &file);
        let ui = &hand.0;
        hand.send(WindowEvent::KeyPressed {
            text: Key::Shift.into(),
        });
        hand.key(Key::F9);
        hand.send(WindowEvent::KeyReleased {
            text: Key::Shift.into(),
        });
        let rows: Vec<_> = ui.get_found().iter().collect();
        assert_eq!(rows.len(), 8);
        assert!(rows[0].detail.contains(if rtl {
            "الوصف مفقود"
        } else {
            "Missing description"
        }));
        assert!(
            rows[1]
                .title
                .contains(if rtl { "Switch" } else { "Server" })
        );
        let server = &rows[if rtl { 2 } else { 1 }].detail;
        assert!(server.contains("خادم"));
        assert!(server.contains(if rtl {
            "تباين ضعيف"
        } else {
            "Weak contrast"
        }));
        assert!(server.contains(if rtl { "نص صغير" } else { "Small text" }));
        assert!(rows[5].title.contains("Cable"));
        assert!(rows[5].detail.contains("Server") && rows[5].detail.contains("Switch"));
        for _ in 0..5 {
            hand.key(Key::DownArrow);
        }
        assert_eq!(ui.get_found_row(), 5);
        hand.key(Key::Return);
        assert!(ui.get_selection().edge);
        assert!(!ui.get_dirty());
    }
}

#[test]
fn replace_shortcut_and_accessible_navigation_in_both_scripts() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        let ui = &hand.0;
        let hits = hand.find(if rtl { "ا" } else { "h" }, "er");
        assert!(ui.get_replace_mode());
        assert_eq!(hits.len(), 3);
        hand.button(if rtl { "السابق" } else { "Previous" })
            .invoke_accessible_default_action();
        assert_eq!(ui.get_page(), 1);
        assert_eq!(ui.get_found_row(), 2);
        assert!(ui.get_selection().node);
        hand.key(Key::F3);
        assert_eq!(ui.get_page(), 0);
        ui.set_replacement("X".into());
        hand.button(if rtl {
            "استبدال الكل"
        } else {
            "Replace all"
        })
        .invoke_accessible_default_action();
        assert_eq!(ui.get_found().row_count(), 0);
        hand.key(Key::Escape);
        ui.invoke_command(Command::Undo);
        assert_eq!(hand.find("f", "Printer").len(), 1);
        hand.key(Key::Escape);
    }
}
#[test]
fn page_commands_follow_the_selected_page() {
    let hand = Hand::new(false);
    let ui = &hand.0;
    ui.set_page_draft("Archive".into());
    ui.invoke_command(Command::RenamePage);
    ui.invoke_command(Command::CopyPage);
    assert_eq!(ui.get_page(), 1);
    ui.invoke_command(Command::PageDown);
    assert_eq!(ui.get_page(), 2);
    assert_eq!(ui.get_pages().row_data(2).unwrap(), "Archive (copy)");
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_page(), 1);
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_pages().row_count(), 2);
}
