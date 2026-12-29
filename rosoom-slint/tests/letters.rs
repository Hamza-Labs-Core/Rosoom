// SPDX-License-Identifier: MPL-2.0
//! Font, size, style, side and colour of labels, from the panel and the keys.
use rosoom_core::edit::DiagramSession;
use rosoom_core::{Align, Anchor, Item};
use rosoom_slint::{Command, EditorWindow, Field, editor};
use slint::{
    ComponentHandle, LogicalSize, Model, SharedString,
    platform::{Key, WindowEvent},
};

fn window() -> EditorWindow {
    i_slint_backend_testing::init_no_event_loop();
    let ui = editor(None).unwrap();
    ui.show().unwrap();
    ui.window().set_size(LogicalSize::new(1360., 840.));
    ui.set_rtl(false);
    ui
}

/// Three shapes: A, B and C.
fn three() -> EditorWindow {
    let ui = window();
    for (kind, x, label) in [(0, "100", "A"), (2, "350", "B"), (6, "600", "عقد 42")] {
        ui.invoke_insert(kind);
        ui.invoke_edit(Field::X, x.into());
        ui.invoke_edit(Field::Y, "200".into());
        ui.invoke_edit(Field::Label, label.into());
    }
    ui
}

fn key(ui: &EditorWindow, text: impl Into<SharedString>) {
    let text = text.into();
    let window = ui.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

fn control(ui: &EditorWindow, text: &str) {
    let control = SharedString::from(Key::Control);
    let window = ui.window();
    window.dispatch_event(WindowEvent::KeyPressed {
        text: control.clone(),
    });
    key(ui, text);
    window.dispatch_event(WindowEvent::KeyReleased { text: control });
}

/// What a file saved now holds.
fn saved(ui: &EditorWindow) -> DiagramSession {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("rosoom-letters-{}-{n}.drawio", std::process::id()));
    ui.invoke_write_file(path.to_str().unwrap().into(), true);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    DiagramSession::from_drawio(&bytes).unwrap()
}

fn texts(doc: &DiagramSession) -> Vec<rosoom_core::TextBox> {
    fn walk(items: &[Item], out: &mut Vec<rosoom_core::TextBox>) {
        for item in items {
            match item {
                Item::Text(text) => out.push(text.clone()),
                Item::Group { items, .. } => walk(items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&doc.pages()[0].lower().unwrap().items, &mut out);
    out
}

#[test]
fn several_shapes_change_in_one_step() {
    let ui = three();
    ui.invoke_command(Command::SelectAll);
    assert!(ui.get_selection().multiple && ui.get_selection().letters);
    ui.invoke_edit(Field::Font, "Cambria".into());
    ui.invoke_edit(Field::TextSize, "22".into());
    ui.invoke_edit(Field::TextAlign, "2".into());
    ui.invoke_edit(Field::TextAnchor, "0".into());
    let red = slint::Color::from_rgb_u8(200, 20, 30);
    ui.invoke_paint(Field::Ink, red);
    // A new shape is bold already.
    assert!(ui.get_selection().bold);
    ui.invoke_command(Command::Bold);
    assert!(!ui.get_selection().bold);
    for command in [Command::Bold, Command::Italic, Command::Underline] {
        ui.invoke_command(command);
    }
    let s = ui.get_selection();
    assert_eq!((s.font.as_str(), s.text_size.as_str()), ("Cambria", "22"));
    assert_eq!((s.text_align, s.text_anchor, s.ink), (2, 0, red));
    assert!(s.bold && s.italic && s.underline && s.aligns);
    let doc = saved(&ui);
    let texts = texts(&doc);
    assert_eq!(texts.len(), 3);
    for t in &texts {
        assert_eq!((t.font.as_str(), t.size), ("Cambria", 22.));
        assert!(t.bold && t.italic && t.underline);
        assert_eq!((t.align, t.anchor), (Align::Right, Anchor::Top));
        assert_eq!(t.color, [200, 20, 30, 255]);
    }
    // One step each.
    ui.invoke_command(Command::Undo);
    ui.invoke_command(Command::SelectAll);
    let s = ui.get_selection();
    assert!(s.bold && s.italic && !s.underline);
}

#[test]
fn what_differs_is_blank_and_bold_turns_all_on_first() {
    let ui = three();
    // The last one is selected.
    ui.invoke_edit(Field::TextSize, "30".into());
    ui.invoke_edit(Field::Font, "Arial".into());
    ui.invoke_command(Command::Italic);
    ui.invoke_edit(Field::TextAlign, "0".into());
    ui.invoke_command(Command::SelectAll);
    let s = ui.get_selection();
    assert!(s.font.is_empty() && s.text_size.is_empty(), "{s:?}");
    assert!(!s.italic);
    assert_eq!(s.text_align, -1);
    ui.invoke_command(Command::Italic);
    assert!(ui.get_selection().italic);
    ui.invoke_command(Command::Italic);
    assert!(!ui.get_selection().italic);
}

#[test]
fn keys_and_refused_values() {
    let ui = three();
    let before = ui.get_selection();
    for (text, on) in [("b", true), ("i", true), ("u", true), ("ه", false)] {
        control(&ui, text);
        let s = ui.get_selection();
        let now = match text {
            "b" => s.bold != before.bold,
            "u" => s.underline,
            _ => s.italic,
        };
        assert_eq!(now, on, "{text}");
    }
    for (field, bad) in [
        (Field::TextSize, "0"),
        (Field::TextSize, "9999"),
        (Field::TextSize, "NaN"),
        (Field::TextSize, "big"),
        (Field::Font, ""),
        (Field::Font, "a;b=c"),
        (Field::TextAlign, "7"),
    ] {
        ui.invoke_edit(field, bad.into());
        assert!(!ui.get_error().is_empty(), "{field:?} {bad}");
        let s = ui.get_selection();
        assert_eq!(s.text_size, before.text_size);
        assert_eq!(
            (s.font, s.text_align),
            (before.font.clone(), before.text_align)
        );
    }
    // Nothing selected: the keys do nothing.
    ui.invoke_command(Command::Cancel);
    assert!(!ui.get_selection().letters);
    control(&ui, "b");
    assert!(ui.get_error().is_empty());
}

#[test]
fn the_list_of_fonts_works_with_the_keys() {
    let ui = three();
    ui.invoke_command(Command::Fonts);
    assert!(ui.get_fonts_open());
    let names: Vec<_> = ui.get_fonts().iter().map(|f| f.name).collect();
    assert!(names.contains(&"Noto Naskh Arabic".into()), "{names:?}");
    assert!(ui.get_fonts().iter().all(|f| f.art.size().width == 400));
    key(&ui, Key::Home);
    key(&ui, Key::DownArrow);
    key(&ui, Key::Return);
    assert!(!ui.get_fonts_open());
    assert_eq!(ui.get_selection().font, "Calibri");
    ui.invoke_command(Command::Fonts);
    assert_eq!(ui.get_font_row(), 1);
    key(&ui, Key::End);
    key(&ui, Key::Escape);
    assert!(!ui.get_fonts_open());
    assert_eq!(ui.get_selection().font, "Calibri");
    // A font that only the file knows is offered too.
    ui.invoke_edit(Field::Font, "Company Sans".into());
    ui.invoke_command(Command::Fonts);
    let last = ui.get_fonts().iter().last().unwrap();
    assert_eq!(last.name, "Company Sans");
}

#[test]
fn labels_of_connectors_have_letters_too() {
    let ui = three();
    ui.invoke_command(Command::Remove);
    ui.invoke_command(Command::SelectAll);
    ui.invoke_command(Command::Link);
    assert!(ui.get_selection().edge);
    ui.invoke_edit(Field::Label, "نعم".into());
    ui.invoke_edit(Field::TextSize, "19".into());
    ui.invoke_command(Command::Bold);
    let s = ui.get_selection();
    // They have a place on the line, not a side.
    assert!(s.letters && s.bold && !s.aligns);
    assert_eq!(s.text_size, "19");
    let doc = saved(&ui);
    let [e] = &doc.pages()[0].edges[..] else {
        panic!("one connector")
    };
    assert_eq!((e.font_size, e.font_style & 1), (Some(19.), 1));
}

/// On a page of the file that is dark: the button has the colour that is seen,
/// and what is new has none of its own in the file.
#[test]
fn the_colour_button_shows_the_colour_on_the_page() {
    i_slint_backend_testing::init_no_event_loop();
    let white = slint::Color::from_rgb_u8(255, 255, 255);
    let black = slint::Color::from_rgb_u8(0, 0, 0);
    for (rtl, word) in [(false, "Order"), (true, "طلب")] {
        let path = std::env::temp_dir().join(format!(
            "rosoom-letters-dark-{}-{rtl}.drawio",
            std::process::id()
        ));
        let text = |color: &str| {
            format!(
                r##"<mxGraphModel background="#1C1F24" pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="{word}" style="text;html=0;{color}" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="40" as="geometry"/></mxCell></root></mxGraphModel>"##
            )
        };
        for (color, seen) in [("", white), ("fontColor=#000000;", black)] {
            std::fs::write(&path, text(color)).unwrap();
            let ui = editor(Some(&path)).unwrap();
            ui.show().unwrap();
            ui.set_rtl(rtl);
            ui.invoke_command(Command::SelectAll);
            assert_eq!(ui.get_selection().ink, seen, "{word} {color}");
            // A shape of its own white, and then without a fill.
            ui.invoke_insert(0);
            ui.invoke_edit(Field::Label, word.into());
            assert_eq!(ui.get_selection().ink, black, "{word}: on white");
            ui.invoke_paint(Field::Fill, slint::Color::from_argb_u8(0, 0, 0, 0));
            assert_eq!(ui.get_error(), "");
            assert_eq!(ui.get_selection().ink, white, "{word}: on the page");
            let file = saved(&ui);
            let new = file.pages()[0].nodes.last().unwrap();
            assert!(new.plain_ink(), "{word}: no colour in the file");
        }
        std::fs::remove_file(&path).unwrap();
    }
}
