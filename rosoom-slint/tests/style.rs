// SPDX-License-Identifier: MPL-2.0
//! Styles in the editor: copied and pasted, set for new shapes, cleared, and
//! edited as text, with the keys, the menu, the inspector and the commands.
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use i_slint_core::input::{InternalKeyEvent, KeyEventType};
use rosoom_core::edit::{DiagramNode, DiagramPage, DiagramSession, RouteKind};
use rosoom_slint::{EditorWindow, editor};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const FILE: &str = r##"<mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="red" value="Red" style="html=0;fillColor=#FFCCCC;strokeColor=#CC0000;strokeWidth=3;fontSize=20;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="80" as="geometry"/></mxCell>
<mxCell id="a" value="A" style="html=0;" vertex="1" parent="1"><mxGeometry x="300" y="40" width="160" height="80" as="geometry"/></mxCell>
<mxCell id="b" value="B" style="html=0;" vertex="1" parent="1"><mxGeometry x="600" y="40" width="160" height="80" as="geometry"/></mxCell>
<mxCell id="blue" value="" style="html=0;edgeStyle=orthogonalEdgeStyle;strokeColor=#0000FF;strokeWidth=4;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel>"##;

/// A thick red shape, a group with a locked shape in it, a table and a pool.
const NESTED: &str = r##"<mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="red" value="Red" style="html=0;fillColor=#FFCCCC;strokeColor=#CC0000;strokeWidth=3;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="80" as="geometry"/></mxCell>
<mxCell id="g" value="" style="group" vertex="1" connectable="0" parent="1"><mxGeometry x="300" y="40" width="540" height="80" as="geometry"/></mxCell>
<mxCell id="in" value="In" style="html=0;" vertex="1" parent="g"><mxGeometry width="160" height="80" as="geometry"/></mxCell>
<mxCell id="next" value="Next" style="html=0;" vertex="1" parent="g"><mxGeometry x="200" width="160" height="80" as="geometry"/></mxCell>
<mxCell id="fixed" value="Fixed" style="html=0;locked=1;" vertex="1" parent="g"><mxGeometry x="400" width="140" height="80" as="geometry"/></mxCell>
<mxCell id="t" value="Table" style="shape=table;startSize=30;container=1;collapsible=1;childLayout=tableLayout;fixedRows=1;rowLines=0;fontStyle=1;align=center;resizeLast=1;html=1;whiteSpace=wrap;" vertex="1" parent="1"><mxGeometry x="40" y="200" width="300" height="60" as="geometry"/></mxCell>
<mxCell id="r" value="" style="shape=tableRow;horizontal=0;startSize=0;swimlaneHead=0;swimlaneBody=0;fillColor=none;collapsible=0;dropTarget=0;points=[[0,0.5],[1,0.5]];portConstraint=eastwest;top=0;left=0;right=0;bottom=0;html=1;" vertex="1" parent="t"><mxGeometry y="30" width="300" height="30" as="geometry"/></mxCell>
<mxCell id="c1" value="Key" style="shape=partialRectangle;connectable=0;fillColor=none;top=0;left=0;bottom=0;right=0;overflow=hidden;html=1;whiteSpace=wrap;" vertex="1" parent="r"><mxGeometry width="150" height="30" as="geometry"/></mxCell>
<mxCell id="c2" value="Name" style="shape=partialRectangle;connectable=0;fillColor=none;top=0;left=0;bottom=0;right=0;overflow=hidden;html=1;whiteSpace=wrap;" vertex="1" parent="r"><mxGeometry x="150" width="150" height="30" as="geometry"/></mxCell>
<mxCell id="pool" value="Pool" style="swimlane;startSize=20;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;" vertex="1" parent="1"><mxGeometry x="400" y="200" width="400" height="220" as="geometry"/></mxCell>
<mxCell id="l1" value="First" style="swimlane;startSize=20;horizontal=0;" vertex="1" parent="pool"><mxGeometry y="20" width="400" height="100" as="geometry"/></mxCell>
<mxCell id="l2" value="Second" style="swimlane;startSize=20;horizontal=0;" vertex="1" parent="pool"><mxGeometry y="120" width="400" height="100" as="geometry"/></mxCell>
</root></mxGraphModel>"##;

const IN: (f32, f32) = (380., 80.);
const FIXED: (f32, f32) = (770., 80.);
const KEY: (f32, f32) = (115., 245.);
const FIRST: (f32, f32) = (620., 270.);

const RED: (f32, f32) = (120., 80.);
const A: (f32, f32) = (380., 80.);
const B: (f32, f32) = (680., 80.);
const LINE: (f32, f32) = (530., 80.);

fn new_path() -> std::path::PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("rosoom-style-{}-{n}.drawio", std::process::id()))
}

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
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
        Self::open(rtl, FILE)
    }
    fn open(rtl: bool, file: &str) -> Self {
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let path = new_path();
        std::fs::write(&path, file).unwrap();
        let ui = editor(Some(&path)).unwrap();
        std::fs::remove_file(path).unwrap();
        ui.set_rtl(rtl);
        ui.show().unwrap();
        // Tall enough for all of the inspector.
        ui.window().set_size(LogicalSize::new(1360., 2000.));
        Self(ui)
    }
    fn send(&self, event: WindowEvent) {
        self.0.window().dispatch_event(event);
    }
    fn press(&self, (x, y): (f32, f32), button: PointerEventButton) {
        // Slow clicks, not double ones.
        wait(2000);
        let ui = &self.0;
        let position = LogicalPosition::new(
            ui.get_sheet_x() + x * ui.get_scale(),
            ui.get_sheet_y() + y * ui.get_scale(),
        );
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed { position, button });
        self.send(WindowEvent::PointerReleased { position, button });
        wait(1);
    }
    /// Press a button so many times in a row, as with a mouse.
    fn tap(&self, label: &str, times: usize) {
        wait(2000);
        let e = self.button(label);
        let (at, size) = (e.absolute_position(), e.size());
        let position = LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.);
        let button = PointerEventButton::Left;
        self.send(WindowEvent::PointerMoved { position });
        for _ in 0..times {
            self.send(WindowEvent::PointerPressed { position, button });
            self.send(WindowEvent::PointerReleased { position, button });
        }
        wait(1);
    }
    /// The shape of the pointer there.
    fn pointer(&self, (x, y): (f32, f32)) -> i32 {
        let ui = &self.0;
        let position = LogicalPosition::new(
            ui.get_sheet_x() + x * ui.get_scale(),
            ui.get_sheet_y() + y * ui.get_scale(),
        );
        self.send(WindowEvent::PointerMoved { position });
        wait(1);
        ui.get_pointer_shape()
    }
    /// How many shapes and connectors have the thick line of the red shape.
    fn thick(&self) -> usize {
        let page = self.page();
        let shapes = page.nodes.iter().filter(|n| n.stroke_width == 3.);
        let lines = page.edges.iter().filter(|e| e.stroke.width == 3.);
        shapes.count() + lines.count()
    }
    /// The labels of the shapes with the thick line of the red one.
    fn thick_ones(&self) -> Vec<String> {
        let nodes = self.page().nodes.into_iter();
        let thick = nodes.filter(|n| n.stroke_width == 3.);
        thick.map(|n| n.label).collect()
    }
    fn click(&self, p: (f32, f32)) {
        self.press(p, PointerEventButton::Left);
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
        wait(1);
    }
    fn ctrl(&self, key: &str) {
        self.with(&[Key::Control], key);
        assert_eq!(self.0.get_error(), "");
    }
    fn ctrl_shift(&self, key: &str) {
        self.with(&[Key::Control, Key::Shift], key);
        assert_eq!(self.0.get_error(), "");
    }
    fn page(&self) -> DiagramPage {
        let path = new_path();
        self.0
            .invoke_write_file(path.to_str().unwrap().into(), true);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        DiagramSession::from_drawio(&bytes).unwrap().pages()[0].clone()
    }
    fn shape(&self, label: &str) -> DiagramNode {
        let mut nodes = self.page().nodes.into_iter();
        nodes.find(|n| n.label == label).unwrap()
    }
    fn find(&self, label: &str, role: AccessibleRole) -> Option<ElementHandle> {
        ElementHandle::find_by_accessible_label(&self.0, label)
            .find(|e| e.accessible_role() == Some(role) && e.size().width > 0.)
    }
    fn button(&self, label: &str) -> ElementHandle {
        self.find(label, AccessibleRole::Button)
            .unwrap_or_else(|| panic!("no button {label}"))
    }
    fn field(&self, label: &str) -> Option<ElementHandle> {
        self.find(label, AccessibleRole::TextInput)
    }
}

const BUTTONS: [(&str, &str); 6] = [
    ("Copy style", "نسخ النمط"),
    ("Paste style", "لصق النمط"),
    ("Clear formatting", "مسح التنسيق"),
    ("Set as default style", "جعله النمط الافتراضي"),
    ("Clear default style", "إلغاء النمط الافتراضي"),
    ("Edit style", "تحرير النمط"),
];

#[test]
fn a_style_is_copied_once_and_pasted_again_and_again_with_the_keys() {
    let hand = Hand::new(false);
    hand.click(RED);
    hand.ctrl_shift("C");
    assert_eq!(hand.0.get_nodes(), 3, "nothing is added");
    assert!(!hand.0.get_dirty() && hand.0.get_style_copied());
    for place in [A, B] {
        hand.click(place);
        hand.ctrl_shift("V");
    }
    let red = hand.shape("Red");
    for label in ["A", "B"] {
        let n = hand.shape(label);
        assert_eq!((n.fill, n.stroke), (red.fill, red.stroke), "{label}");
        assert_eq!((n.stroke_width, n.font_size), (3., 20.), "{label}");
    }
    assert_eq!(hand.0.get_nodes(), 3);
    // Each paste is one step.
    hand.ctrl("z");
    assert_ne!(hand.shape("B").fill, red.fill);
    assert_eq!(hand.shape("A").fill, red.fill);
    // Several at once, and with the Arabic letters of the keys.
    hand.click(LINE);
    hand.ctrl_shift("ؤ");
    hand.ctrl("a");
    hand.ctrl_shift("ر");
    for label in ["Red", "A", "B"] {
        assert_eq!(hand.shape(label).stroke_width, 4., "{label}");
    }
    hand.ctrl("z");
    assert_eq!(hand.shape("Red").stroke_width, 3.);
}

#[test]
fn brackets_count_only_on_the_keys_of_the_arabic_letters() {
    let hand = Hand::new(false);
    hand.click(RED);
    hand.ctrl_shift("C");
    hand.click(A);
    // An English keyboard has them beside P.
    for key in ["{", "}"] {
        hand.ctrl_shift(key);
    }
    assert!(!hand.0.get_dirty());
    hand.ctrl_shift("V");
    assert_eq!(
        hand.shape("A").stroke_width,
        3.,
        "the style of Red is still copied"
    );
    // In Arabic, C and V type them with Shift.
    hand.click(LINE);
    hand.0.set_key_place("c".into());
    hand.ctrl_shift("}");
    hand.click(B);
    hand.0.set_key_place("v".into());
    hand.ctrl_shift("{");
    assert_eq!(hand.shape("B").stroke_width, 4.);
}

#[test]
fn new_shapes_get_the_style_that_was_set() {
    let hand = Hand::new(false);
    hand.click(RED);
    hand.ctrl_shift("D");
    assert!(hand.0.get_has_default_style() && !hand.0.get_dirty());
    let red = hand.shape("Red");
    let known: Vec<u64> = hand.page().nodes.iter().map(|n| n.id).collect();
    hand.0.invoke_insert(2);
    let page = hand.page();
    let new = page.nodes.iter().find(|n| !known.contains(&n.id)).unwrap();
    assert_eq!((new.fill, new.stroke_width), (red.fill, 3.));

    // A connector drawn next looks and runs like the one that was set.
    hand.click(LINE);
    hand.ctrl_shift("D");
    hand.click(RED);
    hand.with(&[Key::Control], Key::DownArrow);
    let page = hand.page();
    let mut edges = page.edges.iter();
    let new = edges
        .find(|e| e.from_node.is_some_and(|(id, _)| id == red.id))
        .expect("a new connector");
    assert_eq!(new.stroke.width, 4.);
    assert_eq!(new.route_kind(), RouteKind::RightAngled);

    hand.ctrl_shift("R");
    assert!(!hand.0.get_has_default_style());
    let known: Vec<u64> = page.nodes.iter().map(|n| n.id).collect();
    hand.0.invoke_insert(0);
    let page = hand.page();
    let new = page.nodes.iter().find(|n| !known.contains(&n.id)).unwrap();
    assert_eq!(new.stroke_width, 1.5);
}

#[test]
fn the_inspector_has_a_named_button_for_each_command() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        let name = |i: usize| {
            if rtl { BUTTONS[i].1 } else { BUTTONS[i].0 }
        };
        let enabled = |i: usize| hand.button(name(i)).accessible_enabled() == Some(true);
        hand.click(RED);
        // A style from another drawing can be pasted here as well.
        assert_eq!(enabled(1), hand.0.get_style_copied());
        assert!(!enabled(4), "no default was set");
        for i in [0, 2, 3, 5] {
            assert!(enabled(i), "{}", name(i));
        }
        for i in [0, 3] {
            hand.button(name(i)).invoke_accessible_default_action();
            wait(1);
        }
        assert!(enabled(1) && enabled(4));
        hand.click(A);
        hand.button(name(1)).invoke_accessible_default_action();
        assert_eq!(hand.shape("A").stroke_width, 3.);
        hand.button(name(2)).invoke_accessible_default_action();
        assert_eq!(hand.shape("A").stroke_width, 1.5);
        hand.button(name(4)).invoke_accessible_default_action();
        assert!(!hand.0.get_has_default_style());
        assert_eq!(hand.0.get_error(), "");
    }
}

#[test]
fn the_menu_offers_a_style_only_when_there_is_one() {
    let hand = Hand::new(false);
    let row = |label: &str| {
        ElementHandle::find_by_accessible_label(&hand.0, label)
            .find(|e| e.size().width > 0.)
            .unwrap_or_else(|| panic!("no row {label}"))
    };
    hand.press(RED, PointerEventButton::Right);
    let paste = row("Paste style Ctrl+Shift+V");
    let copied = hand.0.get_style_copied();
    assert_eq!(paste.accessible_enabled(), Some(copied));
    row("Copy style Ctrl+Shift+C").invoke_accessible_default_action();
    wait(1);
    hand.press(B, PointerEventButton::Right);
    row("Paste style Ctrl+Shift+V").invoke_accessible_default_action();
    assert_eq!(hand.shape("B").stroke_width, 3.);
}

#[test]
fn a_style_is_edited_as_text_with_the_keys() {
    let hand = Hand::new(false);
    hand.click(RED);
    hand.ctrl("e");
    assert!(hand.0.get_style_open() && hand.0.get_asking());
    let field = hand.field("Edit style").expect("the text field");
    let text = field.accessible_value().unwrap().to_string();
    assert!(text.contains("strokeWidth=3;"), "{text}");
    // What is typed goes into the text, and no key reaches the drawing.
    hand.with(&[Key::Control], "a");
    hand.with(&[], "x");
    assert_eq!(
        hand.field("Edit style")
            .unwrap()
            .accessible_value()
            .unwrap(),
        "x"
    );
    hand.with(&[], Key::Delete);
    assert_eq!(hand.0.get_nodes(), 3);

    // A wrong part is named, and the text stays open.
    field.set_accessible_value(text.replace("strokeWidth=3", "strokeWidth=wide"));
    hand.with(&[Key::Control], Key::Return);
    assert!(hand.0.get_style_open());
    assert_eq!(
        hand.0.get_style_problem(),
        "Check this part: strokeWidth=wide"
    );
    assert!(!hand.0.get_dirty());

    field.set_accessible_value(text.replace("strokeWidth=3", "strokeWidth=6"));
    hand.with(&[Key::Control], Key::Return);
    assert!(!hand.0.get_style_open());
    assert_eq!(hand.0.get_style_problem(), "");
    assert_eq!(hand.shape("Red").stroke_width, 6.);
    // The keys are for the drawing again.
    hand.ctrl("z");
    assert_eq!(hand.shape("Red").stroke_width, 3.);

    // Escape leaves everything as it was.
    hand.ctrl("ث");
    let field = hand.field("Edit style").unwrap();
    field.set_accessible_value("ellipse;");
    hand.with(&[], Key::Escape);
    assert!(!hand.0.get_style_open());
    assert_eq!(hand.shape("Red").stroke_width, 3.);

    // Two shapes have two styles.
    hand.ctrl("a");
    assert!(!hand.0.get_selection().can_edit_style);
    hand.ctrl("e");
    assert!(!hand.0.get_style_open());
}

#[test]
fn the_text_of_a_style_works_in_arabic_with_the_buttons() {
    let hand = Hand::new(true);
    hand.click(RED);
    hand.button("تحرير النمط")
        .invoke_accessible_default_action();
    wait(1);
    let field = hand.field("تحرير النمط").expect("the text field");
    field.set_accessible_value("fillColor=reddish;");
    hand.button("تطبيق").invoke_accessible_default_action();
    let problem = hand.0.get_style_problem();
    assert!(problem.contains("fillColor=reddish"), "{problem}");
    hand.button("إلغاء").invoke_accessible_default_action();
    assert!(!hand.0.get_style_open() && !hand.0.get_dirty());
}

#[test]
fn the_format_painter_gives_a_style_to_what_is_clicked_next() {
    let on = [
        "Format painter is on: click a shape or connector, or select it and press Enter. Esc stops it.",
        "ناسخ التنسيق: انقر شكلًا أو موصلًا، أو حدده واضغط Enter. ولإيقافه اضغط Esc.",
    ];
    let stays = [
        "Format painter stays on: click each shape or connector, or select it and press Enter. Esc stops it.",
        "ناسخ التنسيق مستمر: انقر كل شكل أو موصل تريده، أو حدده واضغط Enter. ولإيقافه اضغط Esc.",
    ];
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        let at = usize::from(rtl);
        let name = ["Format painter", "ناسخ التنسيق"][at];
        let says = |text: &str| hand.find(text, AccessibleRole::Text).is_some();
        let checked = || hand.button(name).accessible_checked();
        hand.click(RED);
        assert_eq!(checked(), Some(false));

        // One click is for one shape. A click beside all of them is for none.
        hand.tap(name, 1);
        assert_eq!((hand.0.get_painting(), checked()), (1, Some(true)));
        assert!(says(on[at]));
        assert_eq!((hand.pointer(A), hand.pointer((500., 400.))), (3, 0));
        hand.click((500., 400.));
        assert_eq!(hand.0.get_painting(), 1);
        hand.click(A);
        assert_eq!((hand.0.get_painting(), checked()), (0, Some(false)));
        assert!(!says(on[at]));
        assert_eq!(hand.shape("A").fill, hand.shape("Red").fill);
        hand.click(B);
        assert_eq!(hand.thick(), 2, "it is off");

        // After a double click it goes on until Esc.
        hand.click(RED);
        hand.tap(name, 2);
        assert_eq!((hand.0.get_painting(), checked()), (2, Some(true)));
        assert!(says(stays[at]));
        hand.click(B);
        hand.click(LINE);
        assert_eq!((hand.thick(), hand.0.get_painting()), (4, 2));
        hand.with(&[], Key::Escape);
        assert_eq!(hand.0.get_painting(), 0);
        assert!(hand.0.get_selection().edge, "the selection stays");
        // Each one is a step of its own.
        hand.ctrl("z");
        assert_eq!(hand.thick(), 3);
        assert_eq!(hand.0.get_error(), "");
    }
}

#[test]
fn the_format_painter_works_with_the_keys() {
    let hand = Hand::new(false);
    hand.click(RED);
    hand.ctrl_shift("P");
    assert_eq!(hand.0.get_painting(), 1);
    // The shape that the style is from does not use it up.
    hand.with(&[], Key::Return);
    assert_eq!(hand.0.get_painting(), 1);
    hand.with(&[], Key::Tab);
    hand.with(&[], Key::Return);
    assert_eq!((hand.0.get_painting(), hand.thick()), (0, 2));

    // Twice, here with the Arabic letter of the key, and it stays on.
    hand.ctrl_shift("ح");
    hand.ctrl_shift("ح");
    assert_eq!(hand.0.get_painting(), 2);
    for count in [3, 4] {
        hand.with(&[], Key::Tab);
        hand.with(&[], " ");
        assert_eq!((hand.0.get_painting(), hand.thick()), (2, count));
    }
    hand.ctrl_shift("P");
    assert_eq!(hand.0.get_painting(), 0);
    assert_eq!(hand.0.get_nodes(), 3);
}

#[test]
fn the_format_painter_is_for_what_is_under_the_pointer() {
    for (place, label) in [(IN, "In"), (KEY, "Key"), (FIRST, "First")] {
        let hand = Hand::open(false, NESTED);
        hand.click(RED);
        hand.tap("Format painter", 1);
        // Between the shapes of the group there is nothing to give it to.
        assert_eq!((hand.pointer((480., 80.)), hand.pointer(place)), (0, 3));
        hand.click((480., 80.));
        assert_eq!(hand.0.get_painting(), 1);
        hand.click(place);
        assert_eq!(hand.0.get_error(), "");
        assert_eq!(hand.0.get_painting(), 0, "{label}");
        assert_eq!(hand.thick_ones(), ["Red", label]);
        // One step takes it back.
        hand.ctrl("z");
        assert_eq!(hand.thick_ones(), ["Red"]);
    }
}

#[test]
fn a_locked_shape_does_not_use_up_the_format_painter() {
    for rtl in [false, true] {
        let hand = Hand::open(rtl, NESTED);
        let told = [
            "Skipped 1 of the selected items: it is locked.",
            "لم يتغير بعض ما حددته (العدد: 1) لأنه مقفل.",
        ][usize::from(rtl)];
        hand.click(RED);
        hand.ctrl_shift("C");
        hand.tap(["Format painter", "ناسخ التنسيق"][usize::from(rtl)], 1);
        assert_eq!(hand.pointer(FIXED), 0);
        hand.click(FIXED);
        assert_eq!(hand.0.get_error(), told);
        assert_eq!((hand.0.get_painting(), hand.thick_ones().len()), (1, 1));
        hand.click(IN);
        assert_eq!(hand.0.get_error(), "");
        assert_eq!(hand.thick_ones(), ["Red", "In"]);
        // The whole group: it is selected, and the style is pasted.
        hand.click((680., 80.));
        hand.with(&[Key::Control, Key::Shift], "V");
        assert_eq!(hand.0.get_error(), told);
        assert_eq!(hand.thick_ones(), ["Red", "In", "Next"]);
    }
}

#[test]
fn a_connector_is_painted_at_the_border_of_a_locked_shape() {
    let locked = FILE.replace(
        r#"value="A" style="html=0;""#,
        r#"value="A" style="html=0;locked=1;""#,
    );
    let hand = Hand::open(false, &locked);
    let told = "Skipped 1 of the selected items: it is locked.";
    hand.click(RED);
    hand.tap("Format painter", 1);
    hand.click(A);
    assert_eq!(hand.0.get_error(), told);
    // Enter says the same.
    hand.0.set_error(Default::default());
    hand.with(&[], Key::Return);
    assert_eq!(
        (hand.0.get_error().as_str(), hand.0.get_painting()),
        (told, 1)
    );
    // The line leaves the shape at its right side.
    assert_eq!(hand.pointer((455., 80.)), 3);
    hand.click((455., 80.));
    assert_eq!(
        (hand.0.get_error().as_str(), hand.0.get_painting()),
        ("", 0)
    );
    assert_eq!(hand.page().edges[0].stroke.width, 3.);
}

#[test]
fn a_right_click_puts_the_brush_away_and_is_for_what_is_there() {
    let hand = Hand::new(false);
    hand.click(RED);
    hand.tap("Format painter", 2);
    hand.press(B, PointerEventButton::Right);
    assert_eq!(hand.0.get_painting(), 0);
    ElementHandle::find_by_accessible_label(&hand.0, "Delete Delete")
        .find(|e| e.size().width > 0.)
        .expect("the row of the menu")
        .invoke_accessible_default_action();
    wait(1);
    let mut labels: Vec<_> = hand.page().nodes.into_iter().map(|n| n.label).collect();
    labels.sort();
    assert_eq!(labels, ["A", "Red"]);
    assert_eq!(hand.thick(), 1, "the right click painted nothing");
}

#[test]
fn another_tool_puts_the_brush_away() {
    for key in ["c", "ؤ", "v"] {
        let hand = Hand::new(false);
        hand.click(RED);
        hand.tap("Format painter", 2);
        hand.with(&[], key);
        assert_eq!(hand.0.get_painting(), 0, "{key}");
        assert_eq!(hand.0.get_connecting(), key != "v");
    }
    // Enter takes the shape that is offered.
    let hand = Hand::new(false);
    hand.click(RED);
    hand.tap("Format painter", 2);
    hand.with(&[Key::Control, Key::Shift], Key::DownArrow);
    assert!(hand.0.get_offer_open() && hand.0.get_painting() == 0);
    hand.with(&[], Key::Return);
    assert!(!hand.0.get_offer_open());
    assert_eq!(hand.0.get_nodes(), 4);
}

#[test]
fn a_label_is_typed_while_the_brush_stays_on() {
    for key in ["r", "\u{F705}"] {
        let hand = Hand::new(false);
        hand.click(RED);
        hand.tap("Format painter", 2);
        hand.click(LINE);
        hand.with(&[], key);
        assert!(hand.0.get_typing_open(), "no shortcut");
        assert_eq!((hand.0.get_nodes(), hand.0.get_painting()), (3, 2));

        let hand = Hand::open(false, NESTED);
        let nodes = hand.0.get_nodes();
        hand.click(RED);
        hand.tap("Format painter", 2);
        hand.click(KEY);
        hand.with(&[], key);
        assert!(hand.0.get_typing_open(), "a cell too");
        assert_eq!((hand.0.get_nodes(), hand.0.get_painting()), (nodes, 2));
    }
}

#[test]
fn a_third_click_on_the_brush_is_a_slip() {
    let hand = Hand::new(false);
    hand.click(RED);
    hand.tap("Format painter", 3);
    assert_eq!(hand.0.get_painting(), 2);
    // Later it is meant.
    hand.tap("Format painter", 1);
    assert_eq!(hand.0.get_painting(), 0);
}

#[test]
fn enter_says_that_the_style_was_given() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        let text = ["Style applied", "طُبّق النمط"][usize::from(rtl)];
        let said = || hand.find(text, AccessibleRole::Text).is_some();
        hand.click(RED);
        hand.ctrl_shift("P");
        hand.ctrl_shift("P");
        hand.with(&[], Key::Return);
        assert!(!said(), "it has this style already");
        for _ in 0..2 {
            hand.with(&[], Key::Tab);
            assert!(!said());
            hand.with(&[], Key::Return);
            assert!(said());
            // It stays until the user goes on.
            hand.0.invoke_refresh_view();
            hand.pointer(RED);
            wait(3000);
            assert!(said());
        }
    }
}

/// The folder in which the test below and its other process share a style.
const SHARED: &str = "ROSOOM_TEST_SHARED_STYLE";

/// Only does something in the process that the next test starts.
#[test]
fn another_window_copies_a_style() {
    let Some(folder) = std::env::var_os(SHARED) else {
        return;
    };
    rosoom_slint::share_styles(folder.as_ref());
    let hand = Hand::new(false);
    hand.click(RED);
    hand.ctrl_shift("C");
}

#[test]
fn a_style_copied_in_another_process_can_be_pasted() {
    let folder = tempfile::tempdir().unwrap();
    rosoom_slint::share_styles(folder.path());
    let hand = Hand::new(false);
    hand.click(A);
    assert!(!hand.0.get_style_copied());
    let other = |count: usize| {
        let done = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "another_window_copies_a_style"])
            .env(SHARED, folder.path())
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        let files = std::fs::read_dir(folder.path()).unwrap();
        assert_eq!(files.count(), count);
    };
    other(1);
    hand.ctrl_shift("V");
    let (red, a) = (hand.shape("Red"), hand.shape("A"));
    assert_eq!((a.fill, a.stroke), (red.fill, red.stroke));
    assert_eq!((a.stroke_width, a.font_size), (3., 20.));
    // The one that was copied last counts, wherever that was.
    hand.click(LINE);
    hand.ctrl_shift("C");
    hand.click(B);
    hand.ctrl_shift("V");
    assert_eq!(hand.shape("B").stroke_width, 4.);
    other(1);
    hand.ctrl_shift("V");
    assert_eq!(hand.shape("B").stroke_width, 3.);
}

#[test]
fn closing_asks_about_the_text_of_a_style_that_is_not_applied() {
    let style = |from: &str, to: &str| {
        let hand = Hand::new(false);
        hand.click(RED);
        hand.ctrl("e");
        let field = hand.field("Edit style").unwrap();
        let text = field.accessible_value().unwrap().to_string();
        field.set_accessible_value(text.replace(from, to));
        hand.send(WindowEvent::CloseRequested);
        hand
    };
    let hand = style("strokeWidth=3", "strokeWidth=6");
    assert!(hand.0.window().is_visible() && hand.0.get_confirm_close());
    assert!(hand.0.get_dirty() && !hand.0.get_style_open());
    assert_eq!(hand.shape("Red").stroke_width, 6.);

    assert!(says_applied(&hand.0));

    // It cannot be used: the text stays open and says why.
    let hand = style("strokeWidth=3", "strokeWidth=wide");
    assert!(hand.0.window().is_visible() && hand.0.get_style_open());
    assert!(!hand.0.get_style_problem().is_empty() && !hand.0.get_confirm_close());

    // Nothing was changed in it.
    let hand = style("", "");
    assert!(!hand.0.window().is_visible() && !hand.0.get_dirty());
}

#[test]
fn closing_counts_a_word_that_is_still_composed_in_a_style() {
    let hand = Hand::new(false);
    hand.click(RED);
    hand.ctrl("e");
    // In the place of the whole text.
    hand.ctrl("a");
    compose(&hand.0, "html=0;strokeWidth=7;");
    assert!(!hand.0.get_dirty() && !hand.0.get_style_text().contains("=7"));
    hand.send(WindowEvent::CloseRequested);
    assert!(hand.0.window().is_visible() && hand.0.get_confirm_close());
    assert_eq!(hand.0.get_style_problem(), "");
    assert_eq!(hand.shape("Red").stroke_width, 7.);
    assert!(says_applied(&hand.0));
}
