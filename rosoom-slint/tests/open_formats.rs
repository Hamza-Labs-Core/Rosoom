// SPDX-License-Identifier: MPL-2.0
//! Open formats in the window and on the command line: OpenDocument, Mermaid,
//! Graphviz and SVG are opened, saved in their own file, and exported.
use i_slint_backend_testing::ElementHandle;
use maktab_kit::settings;
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Port},
    import::import_diagram,
    write::{write_dot, write_fodg, write_mermaid, write_odg, write_otg},
};
use rosoom_slint::{
    Command, EditorWindow, Field, MaktabSettings, SettingsWindow, editor, finish_painting, formats,
};
use slint::{ComponentHandle, PhysicalSize};
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
    time::Duration,
};

include!("support/speak.rs");

fn wait() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
}

fn backend() {
    thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
    BACKEND.with(|()| ());
}

fn start(file: Option<&Path>, arabic: bool) -> EditorWindow {
    backend();
    let ui = editor(file).unwrap();
    speak(arabic);
    ui.window().set_size(PhysicalSize::new(1360, 840));
    ui.show().unwrap();
    wait();
    finish_painting(&ui);
    ui
}

fn text(path: &Path) -> slint::SharedString {
    path.to_str().unwrap().into()
}

fn one_shape(label: &str) -> DiagramSession {
    let mut session = DiagramSession::new_blank(600., 400.).unwrap();
    let b = Box2::new(60., 60., 180., 80.);
    session.add_node(0, NodeKind::Rectangle, b, label).unwrap();
    session
}

fn two_shapes() -> DiagramSession {
    let mut session = one_shape("بداية");
    let a = session.pages()[0].nodes[0].id;
    let b = Box2::new(60., 260., 180., 80.);
    let b = session.add_node(0, NodeKind::Diamond, b, "ok?").unwrap();
    session
        .add_edge(0, (a, Port::South), (b, Port::North), true, "ثم")
        .unwrap();
    session
}

/// What a file of any open format holds.
fn read(path: &Path) -> DiagramSession {
    let bytes = fs::read(path).unwrap();
    let ext = path.extension().unwrap().to_str().unwrap();
    match ext {
        "odg" | "fodg" | "otg" => DiagramSession::from_odg(&bytes).unwrap().0,
        "mmd" | "mermaid" | "dot" | "gv" => {
            import_diagram(&bytes, path.to_str())
                .unwrap()
                .unwrap()
                .session
        }
        _ => DiagramSession::from_drawio(&bytes).unwrap(),
    }
}

fn relabel(ui: &EditorWindow, label: &str) {
    ui.invoke_command(Command::SelectAll);
    ui.invoke_stage_edit(Field::Label, label.into());
    assert!(ui.invoke_flush());
}

#[test]
fn every_open_format_is_saved_opened_and_saved_again_in_its_own_file() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.drawio");
    let xml = rosoom_core::write::write_drawio(&one_shape("أولى")).unwrap();
    fs::write(&source, xml).unwrap();
    for ext in [
        "odg", "fodg", "svg", "mmd", "mermaid", "dot", "gv", "drawio",
    ] {
        let path = dir.path().join(format!("plan.{ext}"));
        let ui = start(Some(&source), false);
        ui.invoke_write_file(text(&path), false);
        assert_eq!(ui.get_error(), "", "{ext}");
        assert!(!ui.get_dialog_open() && !ui.get_dirty(), "{ext}");
        assert!(ui.get_can_replace(), "{ext}");
        assert_eq!(ui.get_doc_name(), format!("plan.{ext}"));
        assert_eq!(read(&path).pages()[0].nodes[0].label, "أولى", "{ext}");

        // Ctrl+S goes into the same file, without a question: its name was
        // chosen for this format.
        relabel(&ui, "ثانية");
        ui.invoke_quick_save(false);
        assert_eq!((ui.get_error(), ui.get_save_warning()), Default::default());
        assert!(!ui.get_dialog_open() && !ui.get_dirty(), "{ext}");
        assert_eq!(read(&path).pages()[0].nodes[0].label, "ثانية", "{ext}");

        // The same after opening it.
        let ui = start(Some(&path), false);
        assert!(!ui.get_view_only() && ui.get_can_replace(), "{ext}");
        assert_eq!(ui.get_nodes(), 1);
        relabel(&ui, "ثالثة");
        ui.invoke_quick_save(false);
        assert!(!ui.get_dialog_open(), "{ext}");
        let asks = matches!(ext, "mmd" | "mermaid" | "dot" | "gv");
        assert_eq!(!ui.get_save_warning().is_empty(), asks, "{ext}");
        if asks {
            // Text does not hold everything. That is asked once.
            assert_eq!(read(&path).pages()[0].nodes[0].label, "ثانية", "{ext}");
            ui.invoke_quick_save(true);
            assert_eq!(ui.get_save_warning(), "");
        }
        assert_eq!(read(&path).pages()[0].nodes[0].label, "ثالثة", "{ext}");
        relabel(&ui, "رابعة");
        ui.invoke_quick_save(false);
        assert_eq!(ui.get_save_warning(), "", "{ext}");
        assert_eq!(read(&path).pages()[0].nodes[0].label, "رابعة", "{ext}");
    }
}

#[test]
fn every_open_format_can_be_exported_without_changing_the_open_file() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.drawio");
    let xml = rosoom_core::write::write_drawio(&two_shapes()).unwrap();
    fs::write(&source, &xml).unwrap();
    let ui = start(Some(&source), false);
    for ext in [
        "odg", "otg", "fodg", "mmd", "mermaid", "dot", "gv", "drawio",
    ] {
        let path = dir.path().join(format!("copy.{ext}"));
        ui.invoke_write_file(text(&path), true);
        assert_eq!(ui.get_error(), "", "{ext}");
        assert_eq!(ui.get_doc_name(), "source.drawio");
        let copy = read(&path);
        let page = &copy.pages()[0];
        assert_eq!((page.nodes.len(), page.edges.len()), (2, 1), "{ext}");
        assert_eq!(page.edges[0].label, "ثم");
        // An existing file is not replaced.
        let before = fs::read(&path).unwrap();
        ui.invoke_write_file(text(&path), true);
        assert!(!ui.get_error().is_empty(), "{ext}");
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    assert_eq!(fs::read_to_string(&source).unwrap(), xml);
}

fn foreign_odg() -> Vec<u8> {
    let content = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0">
<office:body><office:drawing><draw:page draw:name="صفحة"><draw:rect draw:id="a" svg:x="1in" svg:y="1in" svg:width="2in" svg:height="1in"><text:p>قديم</text:p></draw:rect></draw:page></office:drawing></office:body></office:document-content>"#;
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in [
        ("mimetype", "application/vnd.oasis.opendocument.graphics"),
        ("content.xml", content),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn a_drawing_of_another_program_is_replaced_only_after_a_question() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other.odg");
    for arabic in [false, true] {
        fs::write(&path, foreign_odg()).unwrap();
        let ui = start(Some(&path), arabic);
        assert!(ui.get_can_replace() && !ui.get_view_only());
        relabel(&ui, "جديد");
        ui.invoke_quick_save(false);
        let warning = ui.get_save_warning();
        let word = if arabic {
            "البرامج الأخرى"
        } else {
            "other programs"
        };
        assert!(warning.contains(word), "{warning}");
        assert_eq!(fs::read(&path).unwrap(), foreign_odg());
        ui.invoke_quick_save(true);
        assert_eq!(read(&path).pages()[0].nodes[0].label, "جديد");
        assert!(DiagramSession::is_own_odg(&fs::read(&path).unwrap()));
    }
}

#[test]
fn a_template_opens_as_a_new_diagram() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("form.otg");
    let bytes = write_otg(&two_shapes()).unwrap();
    fs::write(&path, &bytes).unwrap();
    let ui = start(Some(&path), false);
    assert_eq!((ui.get_nodes(), ui.get_edges()), (2, 1));
    assert!(!ui.get_can_replace() && ui.get_doc_name().is_empty());
    ui.invoke_quick_save(false);
    assert!(ui.get_dialog_open());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn text_that_is_not_shown_in_full_is_never_saved_over() {
    let dir = tempfile::tempdir().unwrap();
    let odd = dir.path().join("odd.mmd");
    fs::write(&odd, "flowchart TD\n a --> b\n what is this ???\n").unwrap();
    let ui = start(Some(&odd), false);
    assert_eq!(ui.get_nodes(), 2);
    assert!(!ui.get_can_replace());
    assert!(ui.get_unshown().contains("unknown line"));
    assert!(ui.get_unshown_ar().contains("سطر غير معروف"));
    ui.invoke_quick_save(false);
    assert!(ui.get_dialog_open());

    let sequence = dir.path().join("talk.mmd");
    fs::write(&sequence, "sequenceDiagram\n A->>B: سؤال\n B-->>A: جواب\n").unwrap();
    let ui = start(Some(&sequence), false);
    assert!(!ui.get_view_only() && !ui.get_can_replace());
    assert_eq!(ui.get_edges(), 2);

    for (name, bad) in [("bad.dot", "digraph {"), ("bad.mmd", "pie\n \"a\" : 1")] {
        let path = dir.path().join(name);
        fs::write(&path, bad).unwrap();
        backend();
        assert!(editor(Some(&path)).is_err(), "{name}");
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
    }
}

#[test]
fn the_dialogs_say_what_a_format_keeps_in_both_languages() {
    for arabic in [false, true] {
        let ui = start(None, arabic);
        ui.invoke_save_as();
        assert!(ui.get_dialog_open());
        let hint = |path: &str| {
            ui.set_dialog_path(path.into());
            ui.get_file_hint().to_string()
        };
        let usual = hint("a.drawio");
        let words = if arabic {
            ["أماكن الأشكال", "الأشكال", "جديد", "الصفحة الحالية"]
        } else {
            [
                "places of the shapes",
                "shapes",
                "new diagram",
                "current page",
            ]
        };
        for (path, word) in ["a.mmd", "a.dot", "a.otg", "a.svg"].iter().zip(words) {
            let said = hint(path);
            assert!(said.contains(word), "{path}: {said}");
            assert_ne!(said, usual);
        }
        assert_eq!(hint("a.odg"), usual);
        // Every format can be chosen, and the name follows.
        for ext in ["drawio", "odg", "fodg", "vsdx", "svg", "mmd", "dot"] {
            let button = ElementHandle::find_by_accessible_label(&ui, ext).next();
            let button = button.unwrap_or_else(|| panic!("no {ext}"));
            button.invoke_accessible_default_action();
            assert!(ui.get_dialog_path().ends_with(&format!(".{ext}")), "{ext}");
        }
    }
}

#[test]
fn new_diagrams_take_the_format_chosen_in_settings() {
    let dir = tempfile::tempdir().unwrap();
    backend();
    formats::keep_choice_in(Some(dir.path().to_owned()));
    let ui = start(None, false);
    assert!(ui.get_default_save_path().ends_with("diagram.drawio"));
    ui.global::<MaktabSettings>().invoke_open();
    let window = settings::window::<SettingsWindow>().unwrap();
    assert_eq!(window.get_default_format(), 0);
    for (arabic, label) in [
        (false, "Save new diagrams as"),
        (true, "صيغة المخططات الجديدة"),
    ] {
        speak(arabic);
        wait();
        let found = ElementHandle::find_by_accessible_label(&window, label).count();
        assert!(found > 0, "{label}");
    }
    window.invoke_choose_default_format(1);
    assert_eq!(window.get_default_format(), 1);
    assert!(ui.get_default_save_path().ends_with("diagram.odg"));
    // The next start knows it.
    formats::keep_choice_in(Some(dir.path().to_owned()));
    let next = start(None, false);
    assert!(next.get_default_save_path().ends_with("diagram.odg"));
    // A file that cannot be saved in its own format takes it too, and one that
    // is there already is never the suggestion.
    let odd = dir.path().join("odd.mmd");
    fs::write(&odd, "flowchart TD\n a --> b\n what is this ???\n").unwrap();
    assert!(
        start(Some(&odd), false)
            .get_default_save_path()
            .ends_with("odd.odg")
    );
    let own = dir.path().join("own.odg");
    fs::write(&own, write_odg(&one_shape("a")).unwrap()).unwrap();
    let suggested = start(Some(&own), false).get_default_save_path();
    assert!(suggested.ends_with("diagram.odg"), "{suggested}");
    window.invoke_choose_default_format(0);
    assert!(ui.get_default_save_path().ends_with("diagram.drawio"));
    formats::keep_choice_in(None);
}

#[test]
fn a_file_is_converted_on_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let sources = [
        ("a.odg", write_odg(&two_shapes()).unwrap()),
        ("a.fodg", write_fodg(&two_shapes()).unwrap().into_bytes()),
        ("a.mmd", write_mermaid(&two_shapes()).unwrap().into_bytes()),
        ("a.dot", write_dot(&two_shapes()).unwrap().into_bytes()),
    ];
    for (name, bytes) in sources {
        let from = dir.path().join(name);
        fs::write(&from, &bytes).unwrap();
        for ext in [
            "drawio", "odg", "otg", "fodg", "svg", "mmd", "mermaid", "dot", "gv", "pdf",
        ] {
            let to = dir.path().join(format!("{name}.{ext}"));
            assert!(formats::converts_to(&to), "{ext}");
            formats::convert(&from, &to).unwrap();
            let copy = read(&to);
            let page = &copy.pages()[0];
            assert_eq!((page.nodes.len(), page.edges.len()), (2, 1), "{name} {ext}");
            // Nothing is written over.
            let before = fs::read(&to).unwrap();
            assert!(formats::convert(&from, &to).is_err());
            assert_eq!(fs::read(&to).unwrap(), before);
        }
        assert_eq!(fs::read(&from).unwrap(), bytes);
    }
    assert!(!formats::converts_to(Path::new("a.png")));
    assert!(!formats::converts_to(Path::new("a")));
}
