// SPDX-License-Identifier: MPL-2.0
//! Entity tables in the editor, with real pointer and key events.
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use rosoom_core::edit::{DiagramPage, DiagramSession};
use rosoom_slint::{Command, EditorWindow, editor};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};

const LEFT: PointerEventButton = PointerEventButton::Left;

struct Hand(EditorWindow);

impl Hand {
    /// A window with one new table.
    fn new(rtl: bool) -> Self {
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let ui = editor(None).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(rtl);
        ui.invoke_place_shape("table".into(), false, 0., 0.);
        assert_eq!(ui.get_error(), "");
        assert_eq!(ui.get_selection().table, 1);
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
    fn write(&self, text: &str) {
        for c in text.chars() {
            self.key(c);
        }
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
    /// The words of every row, from left to right.
    fn rows(&self) -> Vec<String> {
        let p = self.page();
        let label = |id| p.nodes.iter().find(|n| n.id == id).unwrap().label.clone();
        let words = |row| {
            let cells = p.table_cells(row).into_iter();
            cells.map(label).collect::<Vec<_>>().join("|")
        };
        p.table_rows(table(&p)).into_iter().map(words).collect()
    }
    /// The middle of a cell.
    fn cell(&self, row: usize, column: usize) -> (f32, f32) {
        let p = self.page();
        let id = p.table_cells(p.table_rows(table(&p))[row])[column];
        p.nodes.iter().find(|n| n.id == id).unwrap().bounds.center()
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

fn table(p: &DiagramPage) -> u64 {
    p.nodes
        .iter()
        .find(|n| p.table_part(n.id).is_some_and(|part| part.row.is_none()))
        .unwrap()
        .id
}

#[test]
fn chen_shapes_have_localized_inspector_and_spoken_names_and_one_undo_step() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        let before = hand.page().nodes.len();
        for (key, en, ar) in [
            ("mxgraph.er.entity", "Entity", "كيان"),
            ("mxgraph.er.weak_entity", "Weak entity", "كيان ضعيف"),
            ("mxgraph.er.attribute", "Attribute", "صفة"),
            ("mxgraph.er.relationship", "Relationship", "علاقة"),
        ] {
            let name = if rtl { ar } else { en };
            hand.0.invoke_place_shape(key.into(), false, 0., 0.);
            assert_eq!(hand.0.get_error(), "");
            assert_eq!(hand.0.get_selection().resource_type, name);
            assert!(hand.said().contains(name), "{}", hand.said());
            hand.0.invoke_command(Command::Undo);
            assert_eq!(hand.page().nodes.len(), before);
            hand.0.invoke_command(Command::Redo);
            let page = hand.page();
            assert_eq!(page.nodes.len(), before + 1);
            let node = page.nodes.last().unwrap();
            assert_eq!(
                rosoom_core::shapes::entry(&node.source_style).unwrap().key,
                key
            );
            hand.0.invoke_command(Command::Undo);
        }
    }
}

#[test]
fn uml_roles_and_class_rows_are_spoken_in_both_languages() {
    for rtl in [false, true] {
        let hand = Hand::new(rtl);
        for (key, en, ar) in [
            ("module", "Component", "مكوّن"),
            ("umlUseCase", "Use case", "حالة استخدام"),
            ("umlClass", "Class", "فئة"),
        ] {
            hand.0.invoke_place_shape(key.into(), false, 0., 0.);
            let name = if rtl { ar } else { en };
            assert_eq!(hand.0.get_error(), "");
            assert_eq!(hand.0.get_selection().resource_type, name);
            assert!(hand.said().contains(name), "{}", hand.said());
        }
        assert!(hand.0.get_selection().can_sort_members);
        hand.key(Key::Return);
        assert_eq!(hand.0.get_selection().table, 2);
        hand.with_control(Key::Return);
        assert!(hand.said().contains('3'), "{}", hand.said());
        hand.0.invoke_command(Command::Undo);
        assert_eq!(hand.0.get_error(), "");
    }
}

#[test]
fn clicks_go_from_the_table_to_the_row_to_the_cell() {
    let hand = Hand::new(false);
    hand.key(Key::Escape);
    assert_eq!(hand.0.get_selection().table, 0);
    let at = hand.cell(1, 1);
    for (kind, said) in [
        (1, "Table «Table», rows: 3"),
        (2, "Row 2 of 3 «name text»"),
        (3, "Row 2, column 2 «name»"),
    ] {
        hand.click(at);
        assert_eq!(hand.0.get_selection().table, kind);
        // A row is connected at its ends, and a cell not at all.
        assert_eq!(
            hand.0.get_side_arrows().row_count(),
            [4, 2, 0][kind as usize - 1]
        );
        assert_eq!(hand.said(), said);
    }
    // From cell to cell, and back out with Escape.
    hand.click(hand.cell(2, 2));
    assert_eq!(hand.said(), "Row 3, column 3 «date»");
    hand.key(Key::Escape);
    assert_eq!(hand.said(), "Row 3 of 3 «created_at date»");
    hand.click(hand.cell(0, 0));
    assert_eq!(hand.said(), "Row 1 of 3 «PK id integer»");
    hand.key(Key::Escape);
    assert_eq!(hand.0.get_selection().table, 1);
    hand.key(Key::Escape);
    assert!(!hand.0.get_selection().node);
}

#[test]
fn a_double_click_writes_in_the_cell_and_tab_goes_on() {
    let hand = Hand::new(false);
    let at = hand.cell(1, 1);
    hand.click(at);
    hand.press(at);
    hand.release(at);
    assert!(hand.0.get_typing_open());
    assert_eq!(hand.0.get_typing_text(), "name");
    // All of it is selected, so the first letter replaces it.
    hand.write("email");
    hand.key(Key::Tab);
    assert!(!hand.0.get_typing_open());
    assert_eq!(hand.said(), "Row 2, column 3 «text»");
    hand.write("varchar");
    assert!(hand.0.get_typing_open());
    hand.key(Key::Return);
    assert_eq!(hand.rows()[1], "|email|varchar");
    // Escape leaves the cell as it was.
    hand.write("x");
    hand.key(Key::Escape);
    assert_eq!(hand.rows()[1], "|email|varchar");
    hand.0.invoke_command(Command::Undo);
    hand.0.invoke_command(Command::Undo);
    assert_eq!(hand.rows()[1], "|name|text");
}

#[test]
fn a_dragged_row_moves_and_a_dragged_table_takes_all_along() {
    let hand = Hand::new(false);
    let (first, third) = (hand.cell(0, 1), hand.cell(2, 1));
    hand.click(first);
    assert_eq!(hand.0.get_selection().table, 2);
    hand.drag(first, (third.0, third.1 + 4.));
    assert_eq!(
        hand.rows(),
        ["|name|text", "|created_at|date", "PK|id|integer"]
    );
    assert_eq!(hand.said(), "Row 3 of 3 «PK id integer»");
    hand.0.invoke_command(Command::Undo);
    assert_eq!(hand.rows()[0], "PK|id|integer");
    // With the table selected, the same drag moves the table.
    hand.key(Key::Escape);
    assert_eq!(hand.0.get_selection().table, 1);
    let before = hand.0.get_boxes().row_data(0).unwrap();
    hand.drag(first, (first.0 + 80., first.1 + 60.));
    let after = hand.0.get_boxes().row_data(0).unwrap();
    assert!((after.left - before.left - 80.).abs() < 10., "{after:?}");
    assert_eq!(hand.rows()[0], "PK|id|integer");
    let moved = hand.cell(0, 1);
    assert!((moved.0 - first.0 - (after.left - before.left)).abs() < 0.1);
}

#[test]
fn a_row_dragged_with_alt_leaves_a_copy_behind() {
    let hand = Hand::new(false);
    let (first, third) = (hand.cell(0, 1), hand.cell(2, 1));
    hand.click(first);
    let alt: SharedString = Key::Alt.into();
    let window = hand.0.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: alt.clone() });
    hand.drag(first, (third.0, third.1 + 4.));
    window.dispatch_event(WindowEvent::KeyReleased { text: alt });
    assert_eq!(hand.0.get_error(), "");
    let rows = hand.rows();
    assert_eq!(rows.len(), 4, "{rows:?}");
    assert_eq!((&*rows[0], &*rows[3]), ("PK|id|integer", "PK|id|integer"));
    assert_eq!(hand.said(), "Row 4 of 4 «PK id integer»");
    hand.0.invoke_command(Command::Undo);
    assert_eq!(hand.rows().len(), 3);
}

#[test]
fn a_cleared_cell_is_written_in_at_once() {
    let hand = Hand::new(false);
    let at = hand.cell(1, 1);
    hand.click(at);
    hand.click(at);
    assert_eq!(hand.said(), "Row 2, column 2 «name»");
    hand.key(Key::Delete);
    assert_eq!(hand.said(), "Row 2, column 2, empty");
    hand.write("phone");
    hand.key(Key::Return);
    assert_eq!(hand.rows()[1], "|phone|text");
}

#[test]
fn a_table_keeps_its_rows_in_place() {
    use rosoom_slint::Field;
    let hand = Hand::new(false);
    let s = hand.0.get_selection();
    assert!(s.has_table && !s.placed);
    let before = hand.page();
    // All of a new table is on the page.
    let b = before.nodes[0].bounds;
    assert!(b.x >= 0. && b.y >= 0., "{b:?}");
    hand.0.invoke_edit(Field::Rotation, "30".into());
    let at = hand.cell(1, 1);
    for kind in [2, 3] {
        hand.click(at);
        let s = hand.0.get_selection();
        assert!(s.table == kind && s.has_table && s.placed);
        hand.0.invoke_edit(Field::X, "7".into());
        hand.0.invoke_edit(Field::Y, "7".into());
        hand.0.invoke_edit(Field::Rotation, "30".into());
        for command in [
            Command::Front,
            Command::Back,
            Command::Forward,
            Command::Backward,
        ] {
            hand.0.invoke_command(command);
        }
        assert_eq!(hand.0.get_error(), "");
    }
    let bounds = |p: &DiagramPage| p.nodes.iter().map(|n| n.bounds).collect::<Vec<_>>();
    assert_eq!(bounds(&hand.page()), bounds(&before));
    assert!(hand.page().nodes.iter().all(|n| n.rotation_deg == 0.));
    // Nothing of this is in the history: one undo takes the table away.
    hand.0.invoke_command(Command::Undo);
    assert_eq!(hand.0.get_nodes(), 0);
}

#[test]
fn the_buttons_of_the_panel_change_the_rows() {
    let hand = Hand::new(false);
    let at = hand.cell(1, 1);
    hand.click(at);
    hand.click(at);
    hand.button("Add row");
    assert_eq!(hand.rows().len(), 4);
    assert_eq!(hand.said(), "Row 3, column 2, empty");
    hand.write("phone");
    hand.key(Key::Return);
    hand.button("Move row up");
    assert_eq!(hand.rows()[1], "|phone|");
    hand.button("Move row down");
    assert_eq!(hand.rows()[2], "|phone|");
    hand.button("Remove row");
    assert_eq!(
        hand.rows(),
        ["PK|id|integer", "|name|text", "|created_at|date"]
    );
    assert_eq!(hand.0.get_selection().table, 3);
    // Only what can be done is offered.
    hand.button("Remove row");
    hand.button("Remove row");
    let s = hand.0.get_selection();
    assert!(!s.can_remove_row && !s.can_raise_row && !s.can_lower_row && s.can_add_row);
    assert_eq!(hand.rows().len(), 1);
}

#[test]
fn a_table_works_with_the_keys_alone() {
    let hand = Hand::new(false);
    hand.key(Key::Escape);
    // An arrow key begins with the first shape.
    hand.key(Key::RightArrow);
    assert_eq!(hand.said(), "Table «Table», rows: 3");
    hand.key(Key::Return);
    assert_eq!(hand.said(), "Row 1 of 3 «PK id integer»");
    hand.key(Key::DownArrow);
    assert_eq!(hand.rows()[1], "PK|id|integer");
    hand.key(Key::UpArrow);
    hand.key(Key::Tab);
    assert_eq!(hand.said(), "Row 2 of 3 «name text»");
    hand.key(Key::Return);
    assert_eq!(hand.said(), "Row 2, column 1, empty");
    hand.key(Key::RightArrow);
    hand.key(Key::DownArrow);
    assert_eq!(hand.said(), "Row 3, column 2 «created_at»");
    hand.key(Key::LeftArrow);
    hand.write("FK");
    hand.key(Key::Return);
    assert_eq!(hand.rows()[2], "FK|created_at|date");
    // Enter opens the cell with its words.
    hand.key(Key::Return);
    assert!(hand.0.get_typing_open());
    assert_eq!(hand.0.get_typing_text(), "FK");
    hand.key(Key::Return);
    hand.with_control(Key::Return);
    assert_eq!(hand.said(), "Row 4, column 1, empty");
    assert_eq!(hand.rows().len(), 4);
    hand.key(Key::Escape);
    hand.key(Key::Delete);
    assert_eq!(hand.rows().len(), 3);
}

/// The rules are the kit's, and tested there.
#[test]
fn the_arrows_and_home_follow_arabic_text_in_a_cell() {
    let hand = Hand::new(false);
    hand.key(Key::Escape);
    hand.key(Key::RightArrow);
    hand.key(Key::Return);
    hand.key(Key::Tab);
    hand.key(Key::Return);
    assert_eq!(hand.said(), "Row 2, column 1, empty");
    hand.write("بحر");
    assert_eq!(hand.0.get_typing_text(), "بحر");
    hand.key(Key::Home);
    hand.write("م");
    // Over one letter, to the left.
    hand.key(Key::LeftArrow);
    hand.write("و");
    assert_eq!(hand.0.get_typing_text(), "مبوحر");
    hand.key(Key::End);
    hand.write("ة");
    hand.key(Key::Return);
    assert_eq!(hand.rows()[1], "مبوحرة|name|text");
}

#[test]
fn a_line_is_drawn_from_row_to_row() {
    let hand = Hand::new(false);
    hand.0.invoke_place_shape("table".into(), true, 200., 480.);
    hand.key(Key::Escape);
    let p = hand.page();
    let tables: Vec<_> = p.selectable();
    assert_eq!(tables.len(), 2);
    let middle = |table: u64, row: usize| {
        let id = p.table_cells(p.table_rows(table)[row])[1];
        p.nodes.iter().find(|n| n.id == id).unwrap().bounds.center()
    };
    hand.key("c");
    hand.drag(middle(tables[0], 2), middle(tables[1], 0));
    let p = hand.page();
    let edge = &p.edges[0];
    for (end, row) in [(edge.from_node, 2), (edge.to_node, 0)] {
        let id = end.unwrap().0;
        let part = p.table_part(id).unwrap();
        assert_eq!((part.row, part.cell), (Some(id), None));
        assert_eq!(p.table_rows(part.table)[row], id);
    }
    // The screen reader names a row by its words.
    assert!(hand.said().contains("«created_at date»"), "{}", hand.said());
    assert!(hand.said().contains("«PK id integer»"), "{}", hand.said());
    for (command, name) in [
        (Command::StartArrow, "Zero or more"),
        (Command::EndArrow, "Exactly one"),
    ] {
        hand.0.invoke_command(command);
        let index = hand
            .0
            .get_heads()
            .iter()
            .position(|tile| tile.name == name)
            .unwrap();
        hand.0
            .invoke_choose_head(command == Command::StartArrow, index as i32);
    }
    assert!(hand.said().contains("«created_at date» (Zero or more)"));
    assert!(hand.said().contains("«PK id integer» (Exactly one)"));
    hand.0.invoke_command(Command::Undo);
    assert!(!hand.said().contains("Exactly one"));
    hand.0.invoke_command(Command::Redo);
    assert!(hand.said().contains("Exactly one"));
}

#[test]
fn a_right_to_left_table_starts_with_the_key_on_the_right() {
    let hand = Hand::new(true);
    assert_eq!(hand.rows()[0], "integer|id|PK");
    assert_eq!(hand.said(), "جدول «جدول»، عدد الصفوف: 3");
    hand.key(Key::Return);
    hand.key(Key::Return);
    assert_eq!(hand.said(), "الصف 1، العمود 1 «PK»");
    hand.key(Key::Tab);
    assert_eq!(hand.said(), "الصف 1، العمود 2 «id»");
    hand.key(Key::RightArrow);
    assert_eq!(hand.said(), "الصف 1، العمود 1 «PK»");
    hand.button("إضافة صف");
    assert_eq!(hand.rows().len(), 4);
    for label in ["حذف الصف", "نقل الصف إلى الأعلى", "نقل الصف إلى الأسفل"]
    {
        assert!(
            ElementHandle::find_by_accessible_label(&hand.0, label)
                .next()
                .is_some()
        );
    }
}

#[test]
fn the_arrow_of_a_row_offers_a_shape_and_copies_nothing() {
    let hand = Hand::new(false);
    let nodes = hand.0.get_nodes();
    // The table: only a list, and nothing is added.
    hand.with_control(Key::RightArrow);
    assert!(hand.0.get_offer_open());
    assert_eq!((hand.0.get_nodes(), hand.0.get_edges()), (nodes, 0));
    hand.key(Key::Escape);
    assert!(!hand.0.get_offer_open());

    let at = hand.cell(1, 1);
    hand.click(at);
    hand.hover(at);
    let arrows: Vec<_> = hand.0.get_side_arrows().iter().collect();
    assert_eq!(arrows.len(), 2);
    // A row stays where it is with Ctrl and an arrow key up or down.
    let before = hand.rows();
    hand.with_control(Key::DownArrow);
    assert_eq!(hand.rows(), before);
    assert!(!hand.0.get_offer_open());

    hand.hover(at);
    let right = arrows.iter().find(|a| a.angle == 0.).unwrap();
    hand.click((right.x, right.y));
    assert!(hand.0.get_offer_open());
    assert_eq!((hand.0.get_nodes(), hand.0.get_edges()), (nodes, 0));
    hand.key(Key::Return);
    assert_eq!((hand.0.get_nodes(), hand.0.get_edges()), (nodes + 1, 1));
    let page = hand.page();
    let row = page.table_rows(table(&page))[1];
    let from = page.edges[0].from_node.unwrap().0;
    assert_eq!(from, row, "the line starts at the row");
    hand.0.invoke_command(Command::Undo);
    assert_eq!((hand.0.get_nodes(), hand.0.get_edges()), (nodes, 0));
}

fn grouped_navigation(keys: bool, list: bool, rtl: bool) {
    thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
    BACKEND.with(|()| ());
    let (style, rows) = if list {
        (
            "childLayout=stackLayout;horizontalStack=0;",
            r#"
        <mxCell id="r" value="اسم" vertex="1" parent="t"><mxGeometry y="30" width="200" height="40" as="geometry"/></mxCell>"#,
        )
    } else {
        (
            "shape=table;childLayout=tableLayout;",
            r#"
        <mxCell id="r" style="shape=tableRow;" vertex="1" parent="t"><mxGeometry y="30" width="200" height="40" as="geometry"/></mxCell>
        <mxCell id="a" value="A" vertex="1" parent="r"><mxGeometry width="100" height="40" as="geometry"/></mxCell>
        <mxCell id="b" value="اسم" vertex="1" parent="r"><mxGeometry x="100" width="100" height="40" as="geometry"/></mxCell>"#,
        )
    };
    let xml = format!(
        r#"<mxGraphModel pageWidth="800" pageHeight="600"><root>
        <mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="g" style="group;" vertex="1" parent="1"><mxGeometry x="100" y="100" width="300" height="170" as="geometry"/></mxCell>
        <mxCell id="h" style="group;" vertex="1" parent="g"><mxGeometry width="250" height="120" as="geometry"/></mxCell>
        <mxCell id="t" value="T" style="{style}startSize=30;" vertex="1" parent="h"><mxGeometry width="200" height="70" as="geometry"/></mxCell>
        {rows}</root></mxGraphModel>"#
    );
    let path = std::env::temp_dir().join(format!(
        "rosoom-group-{}-{keys}-{list}-{rtl}.drawio",
        std::process::id()
    ));
    std::fs::write(&path, xml).unwrap();
    let hand = Hand(editor(Some(&path)).unwrap());
    std::fs::remove_file(path).unwrap();
    hand.0.set_rtl(rtl);
    hand.0.show().unwrap();
    hand.0.window().set_size(LogicalSize::new(1360., 840.));
    let at = (if rtl { 250. } else { 150. }, 150.);
    let group = if rtl {
        "شكل شكل بلا تسمية"
    } else {
        "Shape unlabeled shape"
    };
    let mut steps = vec![
        (0, group),
        (0, group),
        (
            1,
            if rtl {
                "جدول «T»، عدد الصفوف: 1"
            } else {
                "Table «T», rows: 1"
            },
        ),
    ];
    if list {
        steps.push((
            2,
            if rtl {
                "الصف 1 من 1 «اسم»"
            } else {
                "Row 1 of 1 «اسم»"
            },
        ));
    } else if rtl {
        steps.extend([(2, "الصف 1 من 1 «A اسم»"), (3, "الصف 1، العمود 1 «اسم»")]);
    } else {
        steps.extend([(2, "Row 1 of 1 «A اسم»"), (3, "Row 1, column 1 «A»")]);
    }
    let check = |(kind, said)| {
        let selection = hand.0.get_selection();
        assert_eq!(selection.has_group, kind == 0);
        assert_eq!(selection.table, kind);
        assert_eq!(hand.said(), said);
    };
    for (i, &step) in steps.iter().enumerate() {
        if keys {
            hand.key(if i == 0 { Key::RightArrow } else { Key::Return });
        } else {
            hand.click(at);
        }
        check(step);
    }
    hand.key(Key::Return);
    assert!(hand.0.get_typing_open());
    assert_eq!(
        hand.0.get_typing_text(),
        if list || rtl { "اسم" } else { "A" }
    );
    for &step in steps.iter().rev() {
        hand.key(Key::Escape);
        assert!(!hand.0.get_typing_open());
        check(step);
    }
    hand.key(Key::Escape);
    assert!(!hand.0.get_selection().node);
}

#[test]
fn clicks_enter_grouped_tables_and_lists_one_level_at_a_time() {
    for rtl in [false, true] {
        for list in [false, true] {
            grouped_navigation(false, list, rtl);
        }
    }
}

#[test]
fn enter_and_escape_walk_grouped_tables_and_lists() {
    for rtl in [false, true] {
        for list in [false, true] {
            grouped_navigation(true, list, rtl);
        }
    }
}

#[test]
fn cell_buttons_and_keyboard_keep_the_spoken_selection() {
    let hand = Hand::new(false);
    hand.key(Key::Return);
    hand.key(Key::Return);
    let alt: SharedString = Key::Alt.into();
    hand.0
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text: alt.clone() });
    hand.key("1");
    hand.0
        .window()
        .dispatch_event(WindowEvent::KeyReleased { text: alt });
    assert_eq!(hand.rows()[0], "PK||id|integer");
    assert_eq!(hand.said(), "Row 1, column 2, empty");
    hand.button("Remove column");
    hand.button("Merge with next");
    assert!(hand.said().contains("merged cell"));
    hand.button("Split cell");
    hand.button("Header row");
    assert!(hand.said().contains("header row"));
    hand.key(Key::Tab);
    assert!(hand.said().contains("column 3"));
}
