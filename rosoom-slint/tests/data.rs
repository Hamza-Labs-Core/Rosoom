// SPDX-License-Identifier: MPL-2.0
//! The window with the names and values of a shape, the page and the file, with
//! the keys, the buttons and in Arabic.
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use i_slint_core::input::{InternalKeyEvent, KeyEventType};
use rosoom_core::edit::{CellData, DiagramSession};
use rosoom_slint::{EditorWindow, editor};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const FILE: &str = r##"<mxfile vars="{&quot;client&quot;:&quot;Acme&quot;,&quot;year&quot;:2027}"><diagram id="p" name="Plan"><mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<object label="%owner%" placeholders="1" owner="Sara" note="two&#10;lines" id="red"><mxCell style="html=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="80" as="geometry"/></mxCell></object>
<mxCell id="a" value="A" style="html=0;" vertex="1" parent="1"><mxGeometry x="300" y="40" width="160" height="80" as="geometry"/></mxCell>
<object label="%filename% %date%" placeholders="1" id="b"><mxCell style="html=0;" vertex="1" parent="1"><mxGeometry x="500" y="200" width="360" height="80" as="geometry"/></mxCell></object>
</root></mxGraphModel></diagram></mxfile>"##;

const RED: (f32, f32) = (120., 80.);
const A: (f32, f32) = (380., 80.);

fn new_path(ending: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("rosoom-data-{}-{n}{ending}", std::process::id()))
}

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

fn pairs(entries: &[(&str, &str)]) -> Vec<(String, String)> {
    let own = |(n, v): &(&str, &str)| ((*n).to_owned(), (*v).to_owned());
    entries.iter().map(own).collect()
}

/// A word as an input method shows it before it is finished.
fn compose(ui: &EditorWindow, word: &str) {
    let event = InternalKeyEvent {
        event_type: KeyEventType::UpdateComposition,
        preedit_text: word.into(),
        ..Default::default()
    };
    ui.window().dispatch_event(WindowEvent::internal(event));
    wait(5);
}

/// Whether the question says that it counts what was not applied yet.
fn says_applied(ui: &EditorWindow) -> bool {
    let words = "This includes what you entered or chose but had not applied yet.";
    ElementHandle::find_by_accessible_label(ui, words).any(|e| e.size().height > 0.)
}

struct Hand(EditorWindow);

impl Hand {
    fn new(rtl: bool) -> Self {
        Self::with_file(rtl, FILE)
    }
    fn with_file(rtl: bool, file: &str) -> Self {
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let path = new_path(".drawio");
        std::fs::write(&path, file).unwrap();
        let ui = editor(Some(&path)).unwrap();
        std::fs::remove_file(path).unwrap();
        ui.set_rtl(rtl);
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 1200.));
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
    fn with(&self, held: &[Key], key: impl Into<SharedString>) {
        let text = key.into();
        for k in held {
            self.send(WindowEvent::KeyPressed { text: (*k).into() });
        }
        self.send(WindowEvent::KeyPressed { text: text.clone() });
        self.send(WindowEvent::KeyReleased { text });
        for k in held.iter().rev() {
            self.send(WindowEvent::KeyReleased { text: (*k).into() });
        }
        // A row that is new, and then the keys that go to it.
        wait(1);
        self.draw();
        wait(1);
    }
    /// Lay the window out, as for a frame on the screen: that makes new rows.
    fn draw(&self) {
        ElementHandle::find_by_accessible_label(&self.0, "Name 1").count();
    }
    fn key(&self, key: impl Into<SharedString>) {
        self.with(&[], key);
    }
    fn write(&self, text: &str) {
        for letter in text.chars() {
            self.key(letter);
        }
    }
    fn open(&self, key: &str) {
        self.with(&[Key::Control], key);
        assert!(self.0.get_data_open() && self.0.get_asking());
    }
    fn apply(&self) {
        self.with(&[Key::Control], Key::Return);
    }
    /// Press a button, the last one with this name: in the window with the
    /// data once that is open.
    fn press(&self, label: &str) {
        let title = if self.0.get_rtl() {
            "تحرير البيانات"
        } else {
            "Edit data"
        };
        let place = |e: &ElementHandle| {
            let (at, size) = (e.absolute_position(), e.size());
            (at.x, at.y, at.x + size.width, at.y + size.height)
        };
        let window = ElementHandle::find_by_accessible_label(&self.0, title)
            .find(|e| e.accessible_role() == Some(AccessibleRole::Groupbox))
            .map(|e| place(&e));
        assert_eq!(window.is_some(), self.0.get_data_open());
        let inside = |e: &ElementHandle| {
            let (left, top, right, bottom) = place(e);
            window.is_none_or(|w| left >= w.0 && top >= w.1 && right <= w.2 && bottom <= w.3)
        };
        let button = ElementHandle::find_by_accessible_label(&self.0, label)
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .filter(|e| e.size().width > 0. && inside(e))
            .last()
            .unwrap_or_else(|| panic!("no button {label}"));
        button.invoke_accessible_default_action();
        wait(1);
        self.draw();
        wait(1);
    }
    fn has_field(&self, label: &str) -> bool {
        ElementHandle::find_by_accessible_label(&self.0, label)
            .any(|e| e.accessible_role() == Some(AccessibleRole::TextInput) && e.size().width > 0.)
    }
    fn rows(&self) -> Vec<(String, String)> {
        let rows = self.0.get_data_rows();
        rows.iter()
            .map(|r| (r.name.into(), r.value.into()))
            .collect()
    }
    fn saved(&self) -> DiagramSession {
        let path = new_path(".drawio");
        let name = path.to_str().unwrap().into();
        self.0.invoke_write_file(name, true);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        DiagramSession::from_drawio(&bytes).unwrap()
    }
    fn data(&self, index: usize) -> CellData {
        let session = self.saved();
        let id = session.pages()[0].nodes[index].id;
        session.cell_data(0, id).unwrap()
    }
    fn picture(&self) -> String {
        let path = new_path(".svg");
        let name = path.to_str().unwrap().into();
        self.0.invoke_write_file(name, true);
        let svg = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        svg
    }
}

#[test]
fn descriptions_use_one_field_per_shape_and_page() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        hand.click(RED);
        hand.open("m");
        let button = if rtl { "الوصف" } else { "Description" };
        hand.press(button);
        assert!(hand.has_field(button));
        hand.write("خادم");
        hand.press(button);
        assert_eq!(
            hand.rows()
                .iter()
                .filter(|(k, _)| k == "description")
                .count(),
            1
        );
        hand.press(if rtl { "الصفحة" } else { "Page" });
        hand.press(button);
        hand.write("Network");
        hand.apply();
        let saved = hand.saved();
        assert_eq!(saved.pages()[0].description(), "Network");
        assert_eq!(saved.pages()[0].nodes[0].description(), "خادم");
        assert!(hand.picture().contains("<desc>خادم</desc>"));
        hand.with(&[Key::Control], "z");
        assert!(hand.saved().pages()[0].description().is_empty());
    }
}

#[test]
fn data_is_changed_added_and_removed_with_the_keys() {
    let hand = Hand::new(false);
    let old = pairs(&[("owner", "Sara"), ("note", "two\nlines")]);
    hand.click(RED);
    hand.open("m");
    assert_eq!((hand.0.get_data_kind(), hand.0.get_data_tab()), (1, 0));
    assert_eq!(hand.rows(), old);
    assert!(hand.0.get_data_fills());
    assert!(hand.has_field("Name 1") && hand.has_field("Value owner"));

    // From the name to its value, on to the next row, and to a new one.
    hand.key(Key::Return);
    hand.with(&[Key::Control], "a");
    hand.write("Ali");
    for _ in 0..3 {
        hand.key(Key::Return);
    }
    hand.write("site");
    hand.key(Key::Return);
    hand.write("R1");
    let new = pairs(&[("owner", "Ali"), ("note", "two\nlines"), ("site", "R1")]);
    assert_eq!(hand.rows(), new);
    assert!(!hand.0.get_dirty(), "nothing changes before it is applied");
    hand.apply();
    assert!(!hand.0.get_data_open());
    assert_eq!(hand.data(0).entries, new);
    assert_eq!(hand.saved().shown_page(0).nodes[0].label, "Ali");

    // One step back. The keys are for the drawing again.
    hand.with(&[Key::Control], "z");
    assert_eq!(hand.data(0).entries, old);
    assert!(!hand.0.get_dirty());

    // Nothing changed is no step.
    hand.open("M");
    hand.apply();
    assert!(!hand.0.get_data_open() && !hand.0.get_can_undo());
    // The same from a tab, which has the keys after a click.
    let file = hand.saved().file_data();
    hand.open("m");
    hand.press("File");
    hand.apply();
    assert!(!hand.0.get_data_open() && !hand.0.get_can_undo());
    assert!(!hand.0.get_dirty());
    assert_eq!(hand.saved().file_data(), file);

    // Escape leaves everything as it was.
    hand.open("m");
    hand.press("Delete entry 2");
    assert_eq!(hand.rows(), old[..1]);
    // The keys go on with the row that is left.
    hand.with(&[Key::Control], "a");
    hand.write("text");
    assert_eq!(hand.rows()[0].0, "text");
    hand.key(Key::Escape);
    assert!(!hand.0.get_data_open() && !hand.0.get_dirty());
    assert_eq!(hand.data(0).entries, old);
}

#[test]
fn data_works_in_arabic_for_the_shape_the_page_and_the_file() {
    let hand = Hand::new(true);
    hand.click(A);
    hand.press("تحرير البيانات");
    assert!(hand.0.get_data_open() && hand.rows().is_empty());
    hand.press("إضافة بيان");
    hand.write("المالك");
    hand.key(Key::Return);
    hand.write("سارة");
    assert!(hand.has_field("الاسم 1") && hand.has_field("القيمة المالك"));
    assert_eq!(hand.0.invoke_data_side("المالك".into()), 1);

    hand.press("الصفحة");
    hand.press("إضافة بيان");
    hand.write("الفرع");
    hand.key(Key::Return);
    hand.write("عمّان");

    hand.press("الملف");
    assert_eq!(hand.rows(), pairs(&[("client", "Acme"), ("year", "2027")]));
    hand.press("حذف البيان 2");
    hand.press("تطبيق");
    assert!(!hand.0.get_data_open(), "{}", hand.0.get_data_problem());

    let data = hand.data(1);
    assert_eq!(data.entries, pairs(&[("المالك", "سارة")]));
    assert!(!data.fills);
    let saved = hand.saved();
    let page = saved.page_data(0).entries;
    assert_eq!(page, pairs(&[("الفرع", "عمّان")]));
    assert_eq!(saved.file_data().unwrap(), pairs(&[("client", "Acme")]));
    // All of it is one step.
    hand.with(&[Key::Control], "z");
    assert!(!hand.0.get_dirty());
    hand.open("ة");
}

#[test]
fn delete_buttons_identify_the_row_even_before_it_has_a_name() {
    let hand = Hand::new(false);
    hand.click(RED);
    hand.open("m");
    hand.press("Add entry");
    hand.press("Delete entry 1");
    assert_eq!(hand.rows(), pairs(&[("note", "two\nlines"), ("", "")]));
    hand.press("Delete entry 2");
    assert_eq!(hand.rows(), pairs(&[("note", "two\nlines")]));
    hand.key(Key::Escape);
    assert!(!hand.0.get_dirty());
}

#[test]
fn a_wrong_name_is_shown_and_nothing_changes() {
    let hand = Hand::new(false);
    hand.click(A);
    hand.open("m");
    hand.press("Add entry");
    hand.write("two words");
    hand.press("Page");
    hand.apply();
    assert!(hand.0.get_data_open());
    let problem = hand.0.get_data_problem();
    assert!(problem.contains("two words"), "{problem}");
    // Back at the wrong name, to write another one.
    assert_eq!(hand.0.get_data_tab(), 0);
    hand.with(&[Key::Control], "a");
    hand.write("words");
    hand.press("Add entry");
    hand.write("words");
    assert_eq!(hand.rows(), pairs(&[("words", ""), ("words", "")]));
    hand.apply();
    let problem = hand.0.get_data_problem();
    assert!(problem.contains("twice"), "{problem}");
    assert!(!hand.0.get_dirty());
    hand.press("Cancel");
    assert!(!hand.0.get_data_open());
    assert_eq!(hand.data(1), CellData::default());

    // Another list takes the place of the field with the keys. Escape still works.
    hand.open("m");
    hand.press("Add entry");
    hand.press("File");
    hand.key(Key::Escape);
    assert!(!hand.0.get_data_open());

    // Values that cannot be read are neither shown nor lost.
    let file = FILE.replace("{&quot;client", "[&quot;client");
    let hand = Hand::with_file(false, &file);
    hand.open("m");
    hand.press("File");
    assert!(hand.0.get_data_unreadable() && hand.rows().is_empty());
    hand.press("Page");
    hand.press("Add entry");
    hand.write("a");
    hand.apply();
    assert!(!hand.0.get_data_open(), "{}", hand.0.get_data_problem());
    assert_eq!(hand.saved().file_data(), None);
}

#[test]
fn a_locked_shape_shows_its_data_and_keeps_it() {
    let file = FILE.replacen(
        "html=0;",
        "html=0;movable=0;resizable=0;rotatable=0;deletable=0;editable=0;connectable=0;locked=1;",
        1,
    );
    let hand = Hand::with_file(false, &file);
    hand.click(RED);
    assert_eq!(hand.0.get_selection().locked, 1);
    hand.open("m");
    assert!(hand.0.get_data_locked());
    let old = pairs(&[("owner", "Sara"), ("note", "two\nlines")]);
    assert_eq!(hand.rows(), old);
    // The keys, the buttons and the switch leave it as it is.
    hand.write("x");
    hand.press("Add entry");
    hand.press("Delete entry 2");
    assert_eq!(hand.rows(), old);
    // The page can still be changed.
    hand.press("Page");
    hand.press("Add entry");
    hand.write("floor");
    hand.apply();
    assert!(!hand.0.get_data_open(), "{}", hand.0.get_data_problem());
    assert_eq!(hand.data(0).entries, old);
    let page = hand.saved().page_data(0).entries;
    assert_eq!(page, pairs(&[("floor", "")]));
}

#[test]
fn the_keys_stay_in_the_window_with_nothing_selected() {
    let hand = Hand::new(false);
    hand.open("m");
    // The page and the file have data, but there is no shape.
    assert_eq!((hand.0.get_data_kind(), hand.0.get_data_tab()), (0, 1));
    // Description, Cancel, Apply, then round to the page and the file.
    for _ in 0..5 {
        hand.key(Key::Tab);
    }
    hand.key(" ");
    assert_eq!(hand.0.get_data_tab(), 2);
    assert_eq!(hand.rows().len(), 2);
    hand.with(&[Key::Shift], Key::Backtab);
    hand.with(&[Key::Shift], Key::Backtab);
    // Now on Apply.
    hand.key(Key::Return);
    assert!(!hand.0.get_data_open() && !hand.0.get_dirty());
}

#[test]
fn labels_show_the_name_of_the_file_and_the_date() {
    let hand = Hand::new(false);
    let svg = hand.picture();
    assert!(
        !svg.contains("%filename%") && !svg.contains("%date%"),
        "{svg}"
    );
    assert!(svg.contains(".drawio"), "{svg}");
    let path = new_path("-renamed.drawio");
    let name = path.to_str().unwrap().into();
    hand.0.invoke_write_file(name, false);
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(
        saved.contains("%filename% %date%"),
        "the file keeps the names"
    );
    let svg = hand.picture();
    assert!(svg.contains("renamed.drawio"), "{svg}");
}

#[test]
fn closing_asks_about_data_that_is_not_applied() {
    let hand = Hand::new(false);
    hand.click(A);
    hand.open("m");
    hand.press("Add entry");
    hand.write("two words");
    // It cannot be used. The window stays, with the reason, and nothing typed is gone.
    hand.send(WindowEvent::CloseRequested);
    assert!(hand.0.window().is_visible() && hand.0.get_data_open());
    assert!(hand.0.get_data_problem().contains("two words"));
    assert!(!hand.0.get_confirm_close() && !hand.0.get_dirty());
    assert_eq!(hand.rows(), pairs(&[("two words", "")]));

    hand.with(&[Key::Control], "a");
    hand.write("words");
    hand.send(WindowEvent::CloseRequested);
    assert!(hand.0.window().is_visible() && hand.0.get_confirm_close());
    assert!(!hand.0.get_data_open() && hand.0.get_dirty());
    assert_eq!(hand.data(1).entries, pairs(&[("words", "")]));
    assert!(says_applied(&hand.0));
    // Asked once more, it still says so.
    hand.send(WindowEvent::CloseRequested);
    assert!(hand.0.get_confirm_close() && says_applied(&hand.0));
}

#[test]
fn closing_asks_about_a_word_that_is_still_composed_in_the_data() {
    let hand = Hand::new(false);
    hand.click(A);
    hand.open("m");
    hand.press("Add entry");
    compose(&hand.0, "\u{540d}");
    assert_eq!(hand.rows(), pairs(&[("", "")]));
    assert!(!hand.0.get_dirty());
    hand.send(WindowEvent::CloseRequested);
    assert!(hand.0.window().is_visible() && hand.0.get_confirm_close());
    assert!(hand.0.get_dirty() && says_applied(&hand.0));
    assert_eq!(hand.data(1).entries, pairs(&[("\u{540d}", "")]));
}

#[test]
fn closing_asks_nothing_about_data_that_is_only_shown() {
    let hand = Hand::new(false);
    hand.click(RED);
    hand.open("m");
    hand.send(WindowEvent::CloseRequested);
    assert!(!hand.0.window().is_visible() && !hand.0.get_dirty());
}

#[test]
fn comments_by_keyboard_in_both_languages() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        let ui = &hand.0;
        hand.click(RED);
        hand.key(Key::F8);
        assert!(ui.get_comments_open() && ui.get_asking() && !ui.get_comment_page());
        assert!(hand.has_field(if rtl { "الاسم" } else { "Name" }));
        assert!(hand.has_field(if rtl { "التعليق" } else { "Comment" }));
        ui.set_comment_author("سارة".into());
        ui.set_comment_body("متى؟".into());
        hand.apply();
        assert_eq!(ui.get_comment_marks().row_count(), 1);
        assert_eq!(ui.get_comment_rows().row_data(0).unwrap().body, "متى؟");
        hand.press(if rtl { "رد" } else { "Reply" });
        ui.set_comment_body("Tomorrow".into());
        hand.apply();
        assert_eq!(ui.get_comment_rows().row_count(), 2);
        hand.press(if rtl { "حل" } else { "Resolve" });
        assert_eq!(ui.get_comment_marks().row_count(), 0);
        ui.set_comment_filter(1);
        ui.invoke_comment_action(0, 0, 0);
        assert_eq!(ui.get_comment_rows().row_count(), 0);
        hand.key(Key::Escape);
        assert!(!ui.get_asking());
        hand.with(&[Key::Control], "z");
        assert_eq!(ui.get_comment_marks().row_count(), 1);
        let session = hand.saved();
        let id = session.pages()[0].nodes[0].id;
        let threads = session.comments(0, Some(id)).unwrap();
        assert_eq!(threads[0].1[1].2, "Tomorrow");
        assert!(!threads[0].0);
        assert!(
            session
                .cell_data(0, id)
                .unwrap()
                .entries
                .contains(&("note".into(), "two\nlines".into()))
        );
    }
}

#[test]
fn link_and_hint_are_editable_and_announced_in_both_languages() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        hand.click(A);
        hand.open("m");
        let link = if rtl {
            "عنوان الرابط"
        } else {
            "Link address"
        };
        let tip = if rtl { "تلميح" } else { "Hint" };
        hand.press(link);
        assert!(hand.has_field(link));
        hand.write("https://example.org/help");
        hand.press(tip);
        assert!(hand.has_field(tip));
        hand.write("خطوات الطلب");
        hand.apply();
        hand.draw();
        let ui = &hand.0;
        assert_eq!(ui.invoke_hint_at(A.0, A.1), "خطوات الطلب");
        assert_eq!(ui.get_focus_hint(), "خطوات الطلب");
        assert_eq!(ui.invoke_data_side(ui.get_focus_hint()), 1);
        assert_eq!(ui.invoke_data_side("123 English".into()), -1);
        assert_eq!(ui.get_focus_link(), "https://example.org/help");
        hand.with(&[Key::Alt], Key::Return);
        assert_eq!(ui.get_link_prompt(), "https://example.org/help");
        hand.key(Key::Escape);
        assert_eq!(ui.get_link_prompt(), "");
        hand.open("m");
        hand.press(if rtl {
            "حذف البيان 2"
        } else {
            "Delete entry 2"
        });
        hand.press(if rtl {
            "حذف البيان 1"
        } else {
            "Delete entry 1"
        });
        hand.apply();
        assert_eq!(ui.invoke_hint_at(A.0, A.1), "");
        assert_eq!(ui.get_focus_link(), "");
    }
}

#[test]
fn tag_field_and_assignment_in_both_languages() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        hand.click(RED);
        hand.0.invoke_show_tags();
        hand.draw();
        assert!(hand.has_field(if rtl { "اسم الوسم" } else { "Tag name" }));
        hand.write("فريق");
        hand.key(Key::Return);
        hand.key(Key::Escape);
        assert!(!hand.0.get_asking());
        assert_eq!(hand.saved().pages()[0].nodes[0].tags(), "فريق");
    }
}
