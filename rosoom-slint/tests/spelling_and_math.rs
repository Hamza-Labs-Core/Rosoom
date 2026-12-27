// SPDX-License-Identifier: MPL-2.0
//! End-to-end Slint integration tests for `#113` (bilingual spelling in labels)
//! and `#121` (mathematical typesetting in labels).

use i_slint_backend_testing::{AccessibleRole, ElementHandle, mock_elapsed_time};
use maktab_kit::print::{Cancel, Setup, Source};
use nosos_spell::Language;
use rosoom_core::edit::DiagramSession;
use rosoom_slint::{
    Command, EditorWindow, Spelling, SpellingState, clear_dictionary_override, editor,
    keep_dictionary_in, print::Paper,
};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

fn init_testing_backend() {
    thread_local! {
        static INIT: std::cell::OnceCell<()> = const { std::cell::OnceCell::new() };
    }
    INIT.with(|cell| {
        cell.get_or_init(|| {
            i_slint_backend_testing::init_no_event_loop();
        });
    });
    Language::English.load();
    Language::Arabic.load();
}

fn temp_drawio_path(tag: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("rosoom-{tag}-{}-{n}.drawio", std::process::id()))
}

fn open_with_xml(rtl: bool, xml: &str, dict_dir: Option<PathBuf>) -> (EditorWindow, PathBuf) {
    init_testing_backend();
    keep_dictionary_in(dict_dir);
    let path = temp_drawio_path("spell-math");
    std::fs::write(&path, xml.as_bytes()).unwrap();
    let ui = editor(Some(&path)).unwrap();
    clear_dictionary_override();
    ui.set_rtl(rtl);
    ui.show().unwrap();
    ui.window().set_size(LogicalSize::new(1360., 900.));
    mock_elapsed_time(Duration::from_millis(5));
    (ui, path)
}

fn send_key(ui: &EditorWindow, key: impl Into<SharedString>) {
    let text = key.into();
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    settle_spelling(ui);
}

fn send_chars(ui: &EditorWindow, s: &str) {
    for ch in s.chars() {
        let text: SharedString = ch.to_string().into();
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
    mock_elapsed_time(Duration::from_millis(5));
}

fn settle_spelling(ui: &EditorWindow) {
    mock_elapsed_time(Duration::from_millis(2));
    let deadline = Instant::now() + Duration::from_secs(15);
    let tools = ui.global::<Spelling>();
    while tools.get_card().waiting || tools.get_searching() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for spellworker"
        );
        std::thread::sleep(Duration::from_millis(5));
        tools.invoke_run("found".into(), "".into());
    }
    mock_elapsed_time(Duration::from_millis(2));
}

fn click_page(ui: &EditorWindow, (x, y): (f32, f32), button: PointerEventButton) {
    mock_elapsed_time(Duration::from_millis(1200));
    let position = LogicalPosition::new(
        ui.get_sheet_x() + x * ui.get_scale(),
        ui.get_sheet_y() + y * ui.get_scale(),
    );
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    settle_spelling(ui);
}

fn card(ui: &EditorWindow) -> SpellingState {
    ui.global::<Spelling>().get_card()
}

#[test]
fn live_wavy_underlines_appear_while_typing_mixed_english_and_arabic_and_skip_math() {
    let xml = r#"<mxfile><diagram id="p1" name="Page 1"><mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n1" value="" style="rounded=1;whiteSpace=wrap;html=0;" vertex="1" parent="1"><mxGeometry x="80" y="80" width="240" height="100" as="geometry"/></mxCell><mxCell id="n2" value="OK" style="rounded=1;whiteSpace=wrap;html=0;" vertex="1" parent="1"><mxGeometry x="440" y="80" width="160" height="100" as="geometry"/></mxCell><mxCell id="e1" value="" style="endArrow=classic;html=0;" edge="1" parent="1" source="n1" target="n2"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;
    let dict = tempfile::tempdir().unwrap();
    let (ui, path) = open_with_xml(false, xml, Some(dict.path().to_path_buf()));
    let tools = ui.global::<Spelling>();
    assert!(tools.get_wave().is_empty());

    // Select shape `n1` and press F2 to enter inline `ShapeText` editing.
    click_page(&ui, (160., 120.), PointerEventButton::Left);
    send_key(&ui, Key::F2);
    assert!(ui.get_text_open());

    // Type a valid English + Arabic prefix and start typing a misspelled word "harbuor" (no trailing space yet).
    send_chars(&ui, "Hello مرحبا harbuor");
    assert!(
        tools.get_wave().is_empty(),
        "unfinished word right at the active typing caret must not get a premature wavy underline"
    );

    // As soon as space is typed, "harbuor" is underlined with a quadratic Bezier wave!
    send_chars(&ui, " ");
    let first_wave = tools.get_wave().to_string();
    assert!(
        first_wave.starts_with('M') && first_wave.contains('Q'),
        "expected wavy underline path, got: {first_wave:?}"
    );

    // Typing a misspelled Arabic word "السفيننة " in the same mixed label adds a second wave!
    send_chars(&ui, "السفيننة ");
    let mixed_wave = tools.get_wave().to_string();
    assert!(
        mixed_wave.len() > first_wave.len(),
        "mixed EN + AR label must underline both English and Arabic misspellings"
    );

    // Finish inline shape editing and verify connector live typing (`typing-open`) wave too!
    send_key(&ui, Key::Escape);
    assert!(!ui.get_text_open());
    click_page(&ui, (360., 130.), PointerEventButton::Left);
    assert!(ui.get_selection().edge);
    assert!(ui.invoke_start_typing("".into()));
    assert!(ui.get_typing_open());
    ui.set_typing_text("Flow harbuor".into());
    ui.invoke_typed("Flow harbuor".into());
    assert!(
        tools.get_typing_wave().is_empty(),
        "unfinished word at end of connector typing popup is not underlined yet"
    );
    ui.set_typing_text("Flow harbuor ".into());
    ui.invoke_typed("Flow harbuor ".into());
    assert!(
        tools.get_typing_wave().contains('Q'),
        "completed misspelled word in connector typing popup shows live wavy underline"
    );
    ui.invoke_stop_typing();

    let _ = std::fs::remove_file(path);
}

#[test]
fn f7_walks_all_pages_supports_keyboard_accessibility_dictionary_and_plain_drawio_round_trip() {
    let xml = r#"<mxfile><diagram id="p1" name="Architecture"><mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n1" value="The harbuor and الميناا" style="rounded=0;whiteSpace=wrap;html=0;" vertex="1" parent="1"><mxGeometry x="60" y="60" width="220" height="80" as="geometry"/></mxCell><mxCell id="n2" value="rosoomword" style="rounded=0;whiteSpace=wrap;html=0;" vertex="1" parent="1"><mxGeometry x="380" y="60" width="180" height="80" as="geometry"/></mxCell><mxCell id="e1" value="rosoomskip rosoomignore" style="endArrow=classic;html=0;" edge="1" parent="1" source="n1" target="n2"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel></diagram><diagram id="p2" name="Details"><mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="p2n1" value="rosoomignore and السفيننة" style="rounded=0;whiteSpace=wrap;html=0;" vertex="1" parent="1"><mxGeometry x="80" y="80" width="220" height="80" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;

    let dict = tempfile::tempdir().unwrap();
    let dict_dir = dict.path().join("Maktab").join("Dictionary");
    let (ui, path) = open_with_xml(false, xml, Some(dict_dir.clone()));

    // 1. Press F7: opens `SpellCard` on "harbuor" on Page 1 with AccessibleRole::List + ListItem.
    send_key(&ui, Key::F7);
    let c1 = card(&ui);
    assert!(c1.shown);
    assert_eq!(c1.word, "harbuor");
    assert!(
        c1.words.iter().any(|w| w == "harbour" || w == "harbor"),
        "expected English suggestions for harbuor"
    );

    // Verify screen-reader accessibility tree on `SpellCard`: List + ListItem with selection tracking!
    let list_el = ElementHandle::find_by_accessible_label(&ui, "Check the spelling of “harbuor”")
        .find(|el| el.accessible_role() == Some(AccessibleRole::List))
        .expect("accessible SpellCard list");
    assert!(list_el.size().width > 200.);
    let first_suggestion = c1.words.row_data(0).unwrap();
    let first_item = ElementHandle::find_by_accessible_label(&ui, &first_suggestion)
        .find(|el| el.accessible_role() == Some(AccessibleRole::ListItem))
        .expect("accessible suggestion list-item");
    assert_eq!(first_item.accessible_item_selected(), Some(true));

    // Press Enter on `SpellCard` to replace "harbuor" with the top suggestion, automatically advancing to "الميناا"!
    send_key(&ui, Key::Return);
    let c2 = card(&ui);
    assert!(c2.shown);
    assert_eq!(c2.word, "الميناا");
    assert!(
        c2.words.iter().any(|w| w == "الميناء"),
        "expected Arabic suggestion الميناء"
    );
    // Replace "الميناا" via keyboard!
    let target_idx = c2.words.iter().position(|w| w == "الميناء").unwrap();
    for _ in 0..target_idx {
        send_key(&ui, Key::DownArrow);
    }
    send_key(&ui, Key::Return);

    // Advances to `n2` ("rosoomword") -> choose "Add to my dictionary" via keyboard!
    let c3 = card(&ui);
    assert!(c3.shown && c3.word == "rosoomword");
    let add_item = ElementHandle::find_by_accessible_label(&ui, "Add to my dictionary")
        .find(|el| el.accessible_role() == Some(AccessibleRole::ListItem))
        .expect("Add to my dictionary item");
    add_item.invoke_accessible_default_action();
    settle_spelling(&ui);
    assert!(
        std::fs::read_to_string(dict_dir.join("words.txt"))
            .unwrap()
            .contains("rosoomword"),
        "word persisted in shared Maktab/Dictionary/words.txt"
    );

    // Advances to connector `e1` ("rosoomskip") -> choose "Ignore" (once)!
    let c4 = card(&ui);
    assert!(c4.shown && c4.word == "rosoomskip");
    let ignore_once = ElementHandle::find_by_accessible_label(&ui, "Ignore")
        .find(|el| el.accessible_role() == Some(AccessibleRole::ListItem))
        .expect("Ignore item");
    ignore_once.invoke_accessible_default_action();
    settle_spelling(&ui);

    // Advances to "rosoomignore" on `e1` -> choose "Ignore all" (skips "rosoomignore" on Page 2 as well!).
    let c5 = card(&ui);
    assert!(c5.shown && c5.word == "rosoomignore");
    let ignore_all = ElementHandle::find_by_accessible_label(&ui, "Ignore all")
        .find(|el| el.accessible_role() == Some(AccessibleRole::ListItem))
        .expect("Ignore all item");
    ignore_all.invoke_accessible_default_action();
    settle_spelling(&ui);

    // Automatically steps to Page 2 (`ui.get_page() == 1`), skipping "rosoomignore" and landing on "السفيننة"!
    assert_eq!(ui.get_page(), 1);
    let c6 = card(&ui);
    assert!(c6.shown && c6.word == "السفيننة");
    // Switch UI to Arabic RTL and verify Arabic `SpellCard` labels & Escape dismissal!
    ui.set_rtl(true);
    mock_elapsed_time(Duration::from_millis(5));
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "تجاهل الكل")
            .any(|el| el.accessible_role() == Some(AccessibleRole::ListItem))
    );
    send_key(&ui, Key::Escape);
    assert!(!card(&ui).shown);
    ui.set_rtl(false);

    // Alt+F7 toggles Overview map without colliding with F7 spellcheck!
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Alt.into(),
    });
    send_key(&ui, Key::F7);
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Alt.into(),
    });
    assert!(ui.get_map_open());

    // Save `.drawio` and verify replaced labels are written as ordinary plain text (no HTML or extra attributes).
    let out_path = temp_drawio_path("saved-plain");
    ui.invoke_write_file(out_path.to_string_lossy().as_ref().into(), false);
    let saved_xml = std::fs::read_to_string(&out_path).unwrap();
    assert!(
        saved_xml.contains(&format!("The {first_suggestion} and الميناء")),
        "{saved_xml}"
    );
    assert!(saved_xml.contains("html=0;"), "{saved_xml}");

    // Opening a second window sharing `dict_dir` recognizes "rosoomword" immediately,
    // and right-clicking "rosoomword" offers "Remove from my dictionary"!
    let (ui2, path2) = open_with_xml(false, &saved_xml, Some(dict_dir.clone()));
    click_page(&ui2, (450., 100.), PointerEventButton::Right);
    let own_card = card(&ui2);
    assert!(own_card.shown && own_card.own && own_card.word == "rosoomword");
    let forget = ElementHandle::find_by_accessible_label(&ui2, "Remove from my dictionary")
        .find(|el| el.accessible_role() == Some(AccessibleRole::ListItem))
        .expect("Remove from my dictionary");
    forget.invoke_accessible_default_action();
    settle_spelling(&ui2);
    assert!(
        !std::fs::read_to_string(dict_dir.join("words.txt"))
            .unwrap()
            .contains("rosoomword")
    );

    for f in [path, out_path, path2] {
        let _ = std::fs::remove_file(f);
    }
}

#[test]
fn mathematical_typesetting_toggle_bilingual_speech_and_vector_pdf_printout_succeed() {
    let xml = r#"<mxfile><diagram id="p1" name="Physics"><mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n1" value="$$\frac{a}{b}$$" style="rounded=0;whiteSpace=wrap;html=0;" vertex="1" parent="1"><mxGeometry x="80" y="80" width="200" height="100" as="geometry"/></mxCell><mxCell id="n2" value="القيمة `sqrt(x)` موجبة" style="rounded=0;whiteSpace=wrap;html=0;" vertex="1" parent="1"><mxGeometry x="380" y="80" width="240" height="100" as="geometry"/></mxCell><mxCell id="e1" value="\(\alpha + \beta\)" style="endArrow=classic;html=0;" edge="1" parent="1" source="n1" target="n2"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;

    let dict = tempfile::tempdir().unwrap();
    let (ui, path) = open_with_xml(false, xml, Some(dict.path().to_path_buf()));
    assert!(!ui.get_page_math());

    // Toggle Mathematical Typesetting on via Command::ToggleMath!
    ui.invoke_command(Command::ToggleMath);
    assert!(ui.get_page_math());
    assert_eq!(ui.get_route_status(), "Mathematical typesetting enabled");

    // Spellcheck (`Spelling.wave`) must skip LaTeX & AsciiMath commands (`\frac`, `sqrt`, `\alpha`, `\beta`)!
    assert!(
        ui.global::<Spelling>().get_wave().is_empty(),
        "math formulas must not be marked as spelling mistakes when math=1"
    );

    // Select `n1` and verify English & Arabic screen-reader `selection_text` announce natural spoken math!
    click_page(&ui, (160., 120.), PointerEventButton::Left);
    let en_said = ui.get_selection_text().to_string();
    assert!(
        en_said.contains("fraction") && en_said.contains("over"),
        "expected spoken English math in selection_text, got: {en_said}"
    );
    ui.set_rtl(true);
    ui.invoke_refresh_language();
    let ar_said = ui.get_selection_text().to_string();
    assert!(
        ar_said.contains("كسر") && ar_said.contains("على"),
        "expected spoken Arabic math in selection_text, got: {ar_said}"
    );
    ui.set_rtl(false);

    // Save `.drawio` and verify `math="1"` on `<mxGraphModel>` + exact unchanged source strings + vector PDF printout!
    let out_path = temp_drawio_path("math-saved");
    ui.invoke_write_file(out_path.to_string_lossy().as_ref().into(), false);
    let saved = std::fs::read_to_string(&out_path).unwrap();
    assert!(saved.contains(r#"math="1""#), "{saved}");
    assert!(saved.contains(r"$$\frac{a}{b}$$"), "{saved}");
    assert!(saved.contains("`sqrt(x)`"), "{saved}");
    assert!(saved.contains(r"\(\alpha + \beta\)"), "{saved}");

    let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    let paper = Paper::new(&reopened, 0, "Physics").expect("vector print Paper");
    let printout = paper
        .build(&Setup::default(), &Cancel::default())
        .expect("vector PDF build");
    assert!(
        !printout.partial,
        "vector PDF printout with mathematical formulas must not be partial"
    );
    assert!(printout.pdf.starts_with(b"%PDF-"));

    for f in [path, out_path] {
        let _ = std::fs::remove_file(f);
    }
}

#[allow(dead_code)]
fn _assert_path_clean(p: &Path) {
    assert!(!p.as_os_str().is_empty());
}
