// SPDX-License-Identifier: MPL-2.0
//! Locked, hidden and folded shapes in the editor, with real pointer and key
//! events.
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use rosoom_core::edit::{DiagramNode, DiagramPage, DiagramSession};
use rosoom_slint::{EditorWindow, Tokens, editor};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::sync::atomic::{AtomicU32, Ordering};

const LEFT: PointerEventButton = PointerEventButton::Left;

/// A locked shape, two free ones with a line, a hidden one, and a container.
const FILE: &str = r#"<mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="fixed" value="Fixed" style="html=0;locked=1;movable=0;editable=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="80" as="geometry"/></mxCell>
<mxCell id="a" value="A" style="html=0;" vertex="1" parent="1"><mxGeometry x="300" y="40" width="160" height="80" as="geometry"/></mxCell>
<mxCell id="b" value="B" style="html=0;" vertex="1" parent="1"><mxGeometry x="600" y="40" width="160" height="80" as="geometry"/></mxCell>
<mxCell id="ab" style="html=0;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="gone" value="Gone" style="html=0;" vertex="1" visible="0" parent="1"><mxGeometry x="600" y="300" width="160" height="80" as="geometry"/></mxCell>
<mxCell id="box" value="Box" style="swimlane;html=0;startSize=30;" vertex="1" parent="1"><mxGeometry x="40" y="300" width="300" height="200" as="geometry"/></mxCell>
<mxCell id="step" value="Step" style="html=0;" vertex="1" parent="box"><mxGeometry x="40" y="70" width="120" height="60" as="geometry"/></mxCell>
</root></mxGraphModel>"#;

const FIXED: (f32, f32) = (120., 80.);
const A: (f32, f32) = (380., 80.);
const LINE: (f32, f32) = (530., 80.);
const TITLE: (f32, f32) = (250., 315.);

fn new_path() -> std::path::PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("rosoom-locked-{}-{n}.drawio", std::process::id()))
}

struct Hand(EditorWindow);

impl Hand {
    fn new(rtl: bool) -> Self {
        Self::with_file(rtl, FILE)
    }
    fn with_file(rtl: bool, file: &str) -> Self {
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let path = new_path();
        std::fs::write(&path, file).unwrap();
        let ui = editor(Some(&path)).unwrap();
        std::fs::remove_file(path).unwrap();
        ui.set_rtl(rtl);
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        assert!(!ui.get_view_only());
        Self(ui)
    }
    fn at(&self, (x, y): (f32, f32)) -> LogicalPosition {
        let ui = &self.0;
        LogicalPosition::new(
            ui.get_sheet_x() + x * ui.get_scale(),
            ui.get_sheet_y() + y * ui.get_scale(),
        )
    }
    fn send(&self, event: WindowEvent) {
        self.0.window().dispatch_event(event);
    }
    fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        // Two slow clicks, not a double one.
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(2));
        let position = self.at(from);
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed {
            position,
            button: LEFT,
        });
        let position = self.at(to);
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerReleased {
            position,
            button: LEFT,
        });
    }
    fn click(&self, p: (f32, f32)) {
        self.drag(p, p);
    }
    fn key(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.send(WindowEvent::KeyPressed { text: text.clone() });
        self.send(WindowEvent::KeyReleased { text });
    }
    fn with(&self, held: &[Key], key: impl Into<SharedString>) {
        for k in held {
            self.send(WindowEvent::KeyPressed { text: (*k).into() });
        }
        self.key(key);
        for k in held.iter().rev() {
            self.send(WindowEvent::KeyReleased { text: (*k).into() });
        }
    }
    fn lock_key(&self) {
        self.with(&[Key::Control, Key::Shift], "L");
    }
    fn page(&self) -> DiagramPage {
        let path = new_path();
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
    fn find(&self, label: &str) -> Option<ElementHandle> {
        ElementHandle::find_by_accessible_label(&self.0, label)
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button) && e.size().width > 0.)
    }
    fn button(&self, label: &str) {
        self.find(label)
            .unwrap_or_else(|| panic!("no button {label}"))
            .invoke_accessible_default_action();
        assert_eq!(self.0.get_error(), "");
    }
}

fn shape<'a>(p: &'a DiagramPage, label: &str) -> &'a DiagramNode {
    p.nodes.iter().find(|n| n.label == label).unwrap()
}

#[test]
fn a_locked_shape_can_be_picked_only_to_unlock_it() {
    let hand = Hand::new(false);
    hand.click(FIXED);
    let s = hand.0.get_selection();
    assert!(!s.node && !s.edge && s.locked == 1);
    assert_eq!(hand.0.get_boxes().row_count(), 1);
    assert_eq!(hand.said(), "Locked shape «Fixed»");
    // Neither the pointer nor the keys change it.
    let before = shape(&hand.page(), "Fixed").bounds;
    hand.key(Key::RightArrow);
    hand.key(Key::Delete);
    assert_eq!(hand.0.get_error(), "");
    assert_eq!(hand.said(), "Locked shape «Fixed»");
    hand.drag(FIXED, (FIXED.0 + 60., FIXED.1 + 60.));
    assert_eq!(shape(&hand.page(), "Fixed").bounds, before);
    assert_eq!(hand.0.get_boxes().row_count(), 0, "drawn across it");

    hand.click(FIXED);
    hand.button("Unlock");
    assert!(hand.0.get_selection().node, "ready to be changed");
    assert_eq!(hand.said(), "Shape «Fixed»");
    hand.drag(FIXED, (FIXED.0, FIXED.1 + 60.));
    let p = hand.page();
    assert!(shape(&p, "Fixed").bounds.y > before.y && !p.has_locked());
}

#[test]
fn shapes_and_lines_are_locked_and_unlocked_with_the_keyboard() {
    let hand = Hand::new(false);
    hand.click(A);
    hand.lock_key();
    assert_eq!(hand.said(), "Locked shape «A»");
    assert!(shape(&hand.page(), "A").locked);
    hand.lock_key();
    assert_eq!(hand.said(), "Shape «A»");
    assert!(!shape(&hand.page(), "A").locked);

    hand.click(LINE);
    assert!(hand.0.get_selection().edge);
    hand.lock_key();
    assert_eq!(hand.said(), "Locked connector");
    assert!(hand.page().edges[0].locked);
    hand.click(A);
    hand.click(LINE);
    assert_eq!(hand.0.get_selection().locked, 2);
    hand.lock_key();
    assert!(hand.0.get_selection().edge && !hand.page().edges[0].locked);

    // Tab gets to what is locked, last of all.
    hand.click(A);
    let mut walked = Vec::new();
    for _ in 0..12 {
        hand.key(Key::Tab);
        walked.push(hand.said());
        if hand.said().starts_with("Locked") {
            break;
        }
    }
    assert_eq!(walked.last().unwrap(), "Locked shape «Fixed»", "{walked:?}");
    hand.lock_key();
    assert!(!hand.page().has_locked());
    assert!(!hand.0.get_has_locked());
}

#[test]
fn everything_locked_is_unlocked_at_once() {
    let hand = Hand::new(false);
    hand.click(A);
    hand.lock_key();
    hand.key(Key::Escape);
    assert_eq!(hand.0.get_boxes().row_count(), 0);
    hand.button("Unlock all");
    assert_eq!(hand.said(), "2 shapes selected");
    assert!(!hand.page().has_locked() && hand.find("Unlock all").is_none());
}

#[test]
fn hidden_shapes_are_shown_again() {
    let hand = Hand::new(false);
    hand.click((680., 340.));
    assert!(!hand.0.get_selection().node, "it is not seen");
    hand.button("Show hidden shapes");
    assert_eq!(hand.said(), "Shape «Gone»");
    assert!(!hand.0.get_has_hidden());
    hand.button("Hide");
    assert!(hand.0.get_has_hidden() && !hand.0.get_selection().node);
    assert!(shape(&hand.page(), "Gone").state.hidden);
}

#[test]
fn a_container_folds_to_its_title_and_opens_again() {
    let hand = Hand::new(false);
    hand.click(TITLE);
    let s = hand.0.get_selection();
    assert!(s.can_fold && !s.folded);
    hand.with(&[Key::Control], Key::Home);
    assert_eq!(hand.said(), "Shape «Box», folded");
    let folded = hand.page();
    assert_eq!(shape(&folded, "Box").bounds.h, 30.);
    // What is in it cannot be picked.
    hand.click((140., 400.));
    assert!(!hand.0.get_selection().node);
    hand.click(TITLE);
    hand.with(&[Key::Control], Key::End);
    assert_eq!(hand.said(), "Shape «Box»");
    assert_eq!(shape(&hand.page(), "Box").bounds.h, 200.);
    hand.button("Fold");
    hand.button("Unfold");
    hand.click(A);
    assert!(!hand.0.get_selection().can_fold && hand.find("Fold").is_none());
}

/// The sign is there also when nothing is selected, and a click on it opens the
/// container.
#[test]
fn a_folded_container_has_a_sign_that_opens_it() {
    for (rtl, label) in [(false, "Unfold Box"), (true, "توسيع Box")] {
        let hand = Hand::new(rtl);
        assert_eq!(hand.0.get_fold_signs().row_count(), 0);
        hand.click(TITLE);
        hand.with(&[Key::Control], Key::Home);
        hand.click(A);
        let signs = hand.0.get_fold_signs();
        assert_eq!(signs.row_count(), 1);
        let sign = signs.row_data(0).unwrap();
        assert!(sign.opens);
        // In the title, which is all that is left of the container.
        let b = shape(&hand.page(), "Box").bounds;
        assert!(sign.left > b.x && sign.left + sign.size < b.x + b.w);
        assert!(sign.top > b.y && sign.top + sign.size < b.y + b.h);
        assert!(hand.find(label).is_some());
        let half = sign.size / 2.;
        hand.click((sign.left + half, sign.top + half));
        assert_eq!(hand.0.get_error(), "");
        assert_eq!(shape(&hand.page(), "Box").bounds.h, 200.);
        assert!(hand.0.get_selection().can_fold && !hand.0.get_selection().folded);
        assert_eq!(hand.0.get_fold_signs().row_count(), 0);
        // And with the screen reader.
        hand.with(&[Key::Control], Key::Home);
        hand.button(label);
        assert_eq!(shape(&hand.page(), "Box").bounds.h, 200.);
    }
}

/// Far out, the sign is too small to hit. It goes, and a click selects the
/// container. As long as it shows, it opens it.
#[test]
fn a_tiny_sign_leaves_the_click_to_the_container() {
    let hand = Hand::new(false);
    hand.click(TITLE);
    hand.with(&[Key::Control], Key::Home);
    hand.click(A);
    let sign = hand.0.get_fold_signs().row_data(0).unwrap();
    let middle = (sign.left + sign.size / 2., sign.top + sign.size / 2.);
    hand.0.set_zoom(0.4);
    hand.click(middle);
    let s = hand.0.get_selection();
    assert!(s.node && s.folded, "{}", hand.said());
    hand.key(Key::Escape);
    hand.0.set_zoom(0.6);
    hand.click(middle);
    let s = hand.0.get_selection();
    assert!(s.can_fold && !s.folded, "{}", hand.said());
}

/// Dark on light or light on dark, whatever is under the sign.
#[test]
fn the_sign_of_a_folded_container_is_easy_to_see() {
    let hand = Hand::new(false);
    for dark in [false, true] {
        let tokens = hand.0.global::<Tokens>();
        tokens.set_dark(dark);
        let light = |c: slint::Color| {
            let part = |v: u8| {
                let v = f32::from(v) / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(c.red()) + 0.7152 * part(c.green()) + 0.0722 * part(c.blue())
        };
        let (a, b) = (light(tokens.get_ink()), light(tokens.get_popover()));
        let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
        assert!(contrast >= 3., "dark {dark}: {contrast}");
    }
}

/// A lane, and over it a locked connector with its label off the line.
const LABEL: &str = r#"<mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="box" value="Box" style="swimlane;html=0;startSize=30;" vertex="1" parent="1"><mxGeometry x="40" y="100" width="760" height="400" as="geometry"/></mxCell>
<mxCell id="a" value="A" style="html=0;" vertex="1" parent="1"><mxGeometry x="100" y="200" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="b" value="B" style="html=0;" vertex="1" parent="1"><mxGeometry x="600" y="200" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="ab" value="Held" style="html=0;locked=1;movable=0;editable=0;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"><mxPoint y="80" as="offset"/></mxGeometry></mxCell>
</root></mxGraphModel>"#;

#[test]
fn the_label_of_a_locked_connector_picks_it_and_cannot_be_written_in() {
    let hand = Hand::with_file(false, LABEL);
    let label = (410., 310.);
    hand.click(label);
    assert_eq!(hand.said(), "Locked connector");
    let before = hand.page();
    // Two clicks at once: a double click.
    hand.key(Key::Escape);
    let position = hand.at(label);
    for _ in 0..2 {
        hand.send(WindowEvent::PointerPressed {
            position,
            button: LEFT,
        });
        hand.send(WindowEvent::PointerReleased {
            position,
            button: LEFT,
        });
    }
    assert!(!hand.0.get_typing_open() && !hand.0.get_text_open());
    assert_eq!(hand.0.get_error(), "");
    hand.drag(label, (label.0 + 60., label.1));
    assert_eq!(hand.page(), before);

    // Beside the label, the lane is meant.
    hand.click((410., 400.));
    assert_eq!(hand.said(), "Shape «Box»");
    hand.key(Key::Escape);
    hand.click(label);
    hand.button("Unlock");
    assert!(hand.0.get_selection().edge);
}

#[test]
fn a_folded_list_takes_no_new_rows() {
    let list = r#"<mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="c" value="Class" style="swimlane;childLayout=stackLayout;horizontal=1;startSize=26;horizontalStack=0;resizeParent=1;resizeParentMax=0;resizeLast=0;collapsible=1;marginBottom=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="52" as="geometry"/></mxCell>
<mxCell id="r" value="Row" style="text;strokeColor=none;fillColor=none;" vertex="1" parent="c"><mxGeometry y="26" width="160" height="26" as="geometry"/></mxCell>
</root></mxGraphModel>"#;
    let hand = Hand::with_file(false, list);
    hand.click((120., 53.));
    assert!(hand.0.get_selection().can_add_row);
    hand.with(&[Key::Control], Key::Home);
    let s = hand.0.get_selection();
    assert!(s.folded && !s.can_add_row);
    let before = hand.page();
    hand.with(&[Key::Control], Key::Return);
    assert_eq!(hand.page(), before);
    assert_eq!(hand.0.get_error(), "");
    // The keyboard does not go into it either.
    hand.key(Key::Return);
    let s = hand.0.get_selection();
    assert!(s.folded || !s.node);
}

#[test]
fn the_words_are_arabic_from_right_to_left() {
    let hand = Hand::new(true);
    hand.click(FIXED);
    assert_eq!(hand.said(), "شكل مقفل «Fixed»");
    hand.button("إلغاء القفل");
    hand.button("قفل");
    hand.key(Key::Escape);
    hand.button("إلغاء قفل الكل");
    hand.button("إخفاء");
    hand.button("إظهار الأشكال المخفية");
    hand.click(TITLE);
    hand.button("طي");
    assert_eq!(hand.said(), "شكل «Box»، مطوي");
    hand.button("توسيع");
}

#[test]
fn screen_reader_names_the_shape_and_isolates_the_page_in_both_languages() {
    let file = format!(r#"<mxfile><diagram name="Plan خطة">{FILE}</diagram></mxfile>"#);
    for rtl in [false, true] {
        let hand = Hand::with_file(rtl, &file);
        hand.click(FIXED);
        let page = if rtl { "الصفحة" } else { "Page" };
        assert_eq!(
            hand.0.get_page_context().as_str(),
            format!("{page} «\u{2068}Plan خطة\u{2069}»")
        );
        assert!(
            hand.0
                .get_selection_text()
                .contains("\u{2068}Fixed\u{2069}")
        );
    }
}

#[test]
fn layer_buttons_and_lock_shortcut_work_in_both_languages() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        hand.click(A);
        hand.lock_key();
        assert_eq!(hand.0.get_selection().locked, 1);
        hand.lock_key();
        hand.button(if rtl {
            "تكرار الطبقة"
        } else {
            "Duplicate layer"
        });
        assert_eq!(hand.0.get_layers().row_count(), 2);
        hand.button(if rtl {
            "إرجاع الطبقة"
        } else {
            "Send layer backward"
        });
        assert_eq!(hand.0.get_layer(), 0);
        hand.button(if rtl {
            "تحديد عناصر الطبقة"
        } else {
            "Select all on layer"
        });
        assert!(hand.0.get_selection().multiple);
    }
}
