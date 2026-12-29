// SPDX-License-Identifier: MPL-2.0
//! The one window of the app: drawings it can only show, and Open. Every file
//! goes in as a start with a file or the Open command does it.
use i_slint_backend_testing::ElementHandle;
use rosoom_slint::{Command, EditorWindow, Field, Gesture, PaletteItem, editor, finish_painting};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, PhysicalSize, VecModel};
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

#[path = "support/view_only.rs"]
mod view_only;
use view_only::{LINK, drawing};
#[path = "support/vsdx.rs"]
mod vsdx;

include!("support/speak.rs");

const VIEW_EN: &str = "View only: this diagram has parts Rosoom cannot edit.";
const VIEW_AR: &str = "للعرض فقط: يحتوي هذا المخطط على أجزاء لا يستطيع رسوم تحريرها.";

/// A folder of its own for one test, removed at the end. The tests run at the
/// same time, so two with one name still get two folders.
struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let own = format!("rosoom-one-{name}-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(own);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, content).unwrap();
        path
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
}

fn start(file: Option<&Path>) -> EditorWindow {
    thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
    BACKEND.with(|()| ());
    let ui = editor(file).unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    ui.show().unwrap();
    speak(false);
    wait();
    finish_painting(&ui);
    ui
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/Contract_approval.drawio")
}

fn open(ui: &EditorWindow, path: &Path) {
    ui.invoke_open_file(path.to_str().unwrap().into());
    wait();
}

fn shown(ui: &EditorWindow, label: &str) -> Vec<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, label)
        .filter(|e| e.size().width > 0.)
        .collect()
}

fn press(ui: &EditorWindow, label: &str) {
    let found = shown(ui, label);
    assert!(!found.is_empty(), "nothing is named {label:?}");
    found[0].invoke_accessible_default_action();
    wait();
}

fn keys(ui: &EditorWindow, keys: &[slint::SharedString]) {
    for text in keys {
        let text = text.clone();
        ui.window().dispatch_event(WindowEvent::KeyPressed { text });
    }
    for text in keys.iter().rev() {
        let text = text.clone();
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
    wait();
}

fn ctrl(ui: &EditorWindow, letter: &str) {
    keys(ui, &[Key::Control.into(), letter.into()]);
}

/// Press at a point of the page, move by some pixels, and release.
fn drag(ui: &EditorWindow, (x, y): (f32, f32), (dx, dy): (f32, f32)) {
    let scale = ui.get_scale();
    let (x, y) = (ui.get_sheet_x() + x * scale, ui.get_sheet_y() + y * scale);
    let button = PointerEventButton::Left;
    let at = LogicalPosition::new;
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at(x, y) });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at(x, y),
        button,
    });
    let position = at(x + dx, y + dy);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    wait();
}

/// Counts how often the system's file picker is asked for.
fn picks(ui: &EditorWindow) -> Rc<RefCell<usize>> {
    let count = Rc::new(RefCell::new(0));
    let seen = count.clone();
    ui.on_pick_file(move || *seen.borrow_mut() += 1);
    count
}

fn links(ui: &EditorWindow) -> Rc<RefCell<Vec<String>>> {
    let opened = Rc::new(RefCell::new(vec![]));
    let seen = opened.clone();
    ui.on_open_link(move |url| seen.borrow_mut().push(url.into()));
    opened
}

#[test]
fn a_drawing_the_editor_cannot_take_is_shown_view_only() {
    let dir = Folder::new("show");
    let xml = drawing(false, "");
    assert!(rosoom_core::edit::DiagramSession::from_drawio(xml.as_bytes()).is_err());
    let ui = start(Some(&dir.file("orders.drawio", &xml)));
    assert!(ui.get_view_only());
    assert_eq!(ui.get_doc_name(), "orders.drawio");
    assert_eq!(ui.get_pages().row_count(), 3);
    assert!(ui.get_frame().size().width > 0, "the page is drawn");
    assert_eq!(shown(&ui, VIEW_EN).len(), 1);
    assert_eq!(shown(&ui, "The name of a layer is too long.").len(), 1);
    // The pages, zoom, moving the page and the dark appearance work.
    press(&ui, "Delivery");
    assert_eq!((ui.get_page(), ui.get_doc_width()), (1, 400.));
    let fit = ui.get_scale();
    press(&ui, "Zoom in");
    assert!(ui.get_scale() > fit);
    drag(&ui, (200., 150.), (40., 25.));
    assert_eq!((ui.get_pan_x(), ui.get_pan_y()), (40., 25.));
    ui.invoke_toggle_theme();
    assert!(ui.get_dark());
    press(&ui, "Fit to window");
    assert_eq!((ui.get_scale(), ui.get_pan_x()), (fit, 0.));
    speak(true);
    wait();
    assert_eq!(shown(&ui, VIEW_AR).len(), 1);
    assert_eq!(shown(&ui, "اسم إحدى الطبقات أطول من اللازم.").len(), 1);
    press(&ui, "Notes");
    assert_eq!((ui.get_page(), ui.get_doc_width()), (2, 640.));
}

/// A group is as large as what is in it when the file gives it no size: it is
/// chosen, moved and renamed like any other, and nothing says it is left out.
#[test]
fn a_group_without_a_size_is_open_for_editing() {
    let dir = Folder::new("bare-group");
    let page = |style: &str, size: &str| {
        format!(
            r#"<mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="g" value="Team" style="group;{style}" vertex="1" parent="1"><mxGeometry {size} as="geometry"/></mxCell><mxCell id="in" value="Order" style="html=0;" vertex="1" parent="g"><mxGeometry x="20" y="60" width="100" height="50" as="geometry"/></mxCell></root></mxGraphModel>"#
        )
    };
    for (name, xml, rtl) in [
        ("bare.drawio", page("transparentBounds=1;", ""), false),
        ("bare-ar.drawio", page("transparentBounds=1;", ""), true),
        (
            "sized.drawio",
            page("", r#"width="240" height="140""#),
            false,
        ),
    ] {
        let ui = start(Some(&dir.file(name, &xml)));
        speak(rtl);
        assert!(!ui.get_view_only());
        assert_eq!(ui.get_unshown(), "", "{name}");
        assert_eq!(ui.get_unshown_ar(), "", "{name}");
        ui.invoke_command(Command::SelectAll);
        assert_eq!(ui.get_selection().kind, 7, "{name}: the group");
        assert_eq!(ui.get_selection().label, "Team");
        let word = if rtl { "المبيعات" } else { "Sales" };
        ui.invoke_edit(Field::Label, word.into());
        assert_eq!(ui.get_error(), "");
        let copy = dir.0.join(format!("saved-{name}"));
        ui.invoke_write_file(copy.to_str().unwrap().into(), true);
        let bytes = fs::read(&copy).unwrap();
        let s = rosoom_core::edit::DiagramSession::from_drawio(&bytes).unwrap();
        let group = s.pages()[0].nodes.iter().find(|n| n.group).unwrap();
        assert_eq!(group.label, word, "{name}");
        if name.starts_with("bare") {
            let b = group.bounds;
            assert_eq!([b.x, b.y, b.w, b.h], [20., 60., 100., 50.]);
        }
        speak(false);
    }
}

/// A file with a group that has a label can be edited, and so can the label.
#[test]
fn a_group_with_a_label_is_open_for_editing() {
    let dir = Folder::new("group");
    let page = |id: &str, style: &str| {
        format!(
            r#"<diagram name="{id}"><mxGraphModel pageWidth="640" pageHeight="400"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="{id}" value="Team" style="group;{style}" vertex="1" parent="1"><mxGeometry x="100" y="100" width="240" height="140" as="geometry"/></mxCell><mxCell id="in-{id}" value="Order" style="html=0;" vertex="1" parent="{id}"><mxGeometry x="20" y="60" width="100" height="50" as="geometry"/></mxCell></root></mxGraphModel></diagram>"#
        )
    };
    let xml = format!(
        "<mxfile>{}{}</mxfile>",
        page("one", ""),
        page("two", "rotation=90;")
    );
    let file = dir.file("team.drawio", &xml);
    let ui = start(Some(&file));
    let copies = RefCell::new(0);
    let label = |ui: &EditorWindow, page: usize| {
        *copies.borrow_mut() += 1;
        let copy = dir.0.join(format!("copy-{}.drawio", copies.borrow()));
        ui.invoke_write_file(copy.to_str().unwrap().into(), true);
        let bytes = fs::read(&copy).unwrap();
        let s = rosoom_core::edit::DiagramSession::from_drawio(&bytes).unwrap();
        let nodes = &s.pages()[page].nodes;
        [true, false].map(|group| {
            nodes
                .iter()
                .find(|n| n.group == group)
                .unwrap()
                .label
                .clone()
        })
    };
    for (page, word) in [(0, "Sales"), (1, "المبيعات")] {
        ui.invoke_switch_page(page);
        finish_painting(&ui);
        assert!(!ui.get_view_only() && ui.get_error().is_empty());
        // Two clicks in the group, beside its shape and in the turned one too.
        for _ in 0..2 {
            drag(&ui, (270., 140.), (0., 0.));
        }
        assert!(ui.get_text_open(), "page {page}");
        assert_eq!(ui.get_selection().kind, 7);
        assert_eq!(ui.get_selection().label, "Team");
        for letter in word.chars() {
            keys(&ui, &[letter.to_string().into()]);
        }
        keys(&ui, &[Key::Escape.into()]);
        assert!(!ui.get_text_open());
        assert_eq!(label(&ui, page as usize), [word, "Order"]);
        // Its letters can be changed, but it has no outline or fill.
        assert!(ui.get_selection().letters && !ui.get_selection().bold);
        ui.invoke_command(Command::Bold);
        assert!(ui.get_selection().bold);
        // F2 opens it again, and the panel has the label as well.
        keys(&ui, &[Key::F2.into()]);
        assert!(ui.get_text_open());
        keys(&ui, &[Key::Escape.into()]);
        ui.invoke_edit(Field::Label, "Team 2".into());
        assert_eq!(label(&ui, page as usize), ["Team 2", "Order"]);
        ui.invoke_command(Command::Undo);
        assert_eq!(label(&ui, page as usize), [word, "Order"]);
        // The shape in it keeps the double click.
        for _ in 0..2 {
            drag(&ui, (180., 185.), (0., 0.));
        }
        assert_eq!(ui.get_selection().label, "Order");
        keys(&ui, &[Key::Escape.into()]);
    }
}

#[test]
fn a_plain_svg_opens_view_only() {
    let dir = Folder::new("svg");
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200"><rect x="20" y="20" width="260" height="160" fill="#0891b2"/></svg>"##;
    let ui = start(Some(&dir.file("shape.svg", svg)));
    assert!(ui.get_view_only());
    assert_eq!((ui.get_doc_width(), ui.get_doc_height()), (300., 200.));
    // Another kind of file is not refused for one of its parts.
    assert!(ui.get_refused().is_empty() && ui.get_refused_ar().is_empty());
    // One page needs no list of pages, and no button for one.
    assert!(!ui.get_rail_shown());
    assert!(shown(&ui, "Pages").is_empty());
}

/// Such as a stick that was pulled out.
#[test]
fn a_file_for_a_folder_that_is_gone_says_so() {
    let dir = Folder::new("gone");
    let ui = start(None);
    ui.invoke_insert(1);
    for (rtl, want) in [
        (
            false,
            "The drive or folder is gone. Connect the drive again or choose another folder.",
        ),
        (
            true,
            "القرص أو المجلد لم يعد موجودًا. أعد توصيل القرص أو اختر مجلدًا آخر.",
        ),
    ] {
        speak(rtl);
        for (name, export) in [("plan.drawio", false), ("plan.svg", true)] {
            let target = dir.0.join("stick").join(name);
            ui.invoke_write_file(target.to_str().unwrap().into(), export);
            assert_eq!(ui.get_error(), want, "{name}");
            assert!(ui.get_dirty() && !target.exists());
        }
    }
    speak(false);
    let target = dir.0.join("plan.drawio");
    ui.invoke_write_file(target.to_str().unwrap().into(), false);
    assert_eq!(ui.get_error(), "");
    assert!(!ui.get_dirty() && target.exists());
}

/// A page that takes too much work to draw is shown, and the window says why it
/// cannot be edited.
#[test]
fn a_diagram_that_is_too_large_to_edit_says_so() {
    let dir = Folder::new("large");
    let cell = |i: usize, label: &str| {
        format!(
            r#"<mxCell id="c{i}" value="{label}" style="whiteSpace=wrap;html=0;fontSize=6;" vertex="1" parent="1"><mxGeometry x="20" y="20" width="700" height="700" as="geometry"/></mxCell>"#
        )
    };
    let file = |name: &str, count: usize| {
        let label = "stock ".repeat(660);
        let cells: String = (0..count).map(|i| cell(i, &label)).collect();
        let xml = format!(
            r#"<mxGraphModel pageWidth="800" pageHeight="800"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
        );
        dir.file(name, &xml)
    };
    let ui = start(Some(&file("large.drawio", 60)));
    assert!(ui.get_view_only() && ui.get_too_large());
    let en = "View only: this diagram is too large to edit in Rosoom.";
    let ar = "للعرض فقط: هذا المخطط أكبر من أن يحرّره رسوم.";
    assert!(!shown(&ui, en).is_empty());
    speak(true);
    assert!(!shown(&ui, ar).is_empty());
    speak(false);
    // Another drawing that can only be viewed is not called too large.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200"><rect x="20" y="20" width="260" height="160" fill="#0891b2"/></svg>"##;
    open(&ui, &dir.file("shape.svg", svg));
    assert!(ui.get_view_only() && !ui.get_too_large());
    open(&ui, &file("small.drawio", 2));
    assert!(!ui.get_view_only());
}

#[test]
fn a_small_drawing_can_be_enlarged_and_reduced() {
    let dir = Folder::new("zoom");
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><rect x="2" y="2" width="20" height="20" fill="#0891b2"/></svg>"##;
    let ui = start(Some(&dir.file("icon.svg", svg)));
    let fit = ui.get_scale();
    assert!(fit > 8.);
    for _ in 0..10 {
        press(&ui, "Zoom in");
    }
    assert!((ui.get_scale() / fit - 1.25f32.powi(10)).abs() < 0.01);
    finish_painting(&ui);
    assert!(ui.get_error().is_empty() && ui.get_painted_scale() == ui.get_raster_scale());
    for _ in 0..10 {
        press(&ui, "Zoom in");
    }
    assert!((ui.get_scale() / fit - 10.).abs() < 0.01);
    press(&ui, "Fit to window");
    for _ in 0..10 {
        press(&ui, "Zoom out");
    }
    assert!((ui.get_scale() / fit - 0.8f32.powi(10)).abs() < 0.01);
}

#[test]
fn the_wheel_zooms_towards_the_pointer() {
    let dir = Folder::new("wheel");
    let viewed = dir.file("orders.drawio", drawing(false, ""));
    for file in [viewed, example()] {
        let ui = start(Some(&file));
        let position = LogicalPosition::new(ui.get_sheet_x() + 90., ui.get_sheet_y() + 70.);
        let under = || {
            let scale = ui.get_scale();
            (
                (position.x - ui.get_sheet_x()) / scale,
                (position.y - ui.get_sheet_y()) / scale,
            )
        };
        let (before, fit) = (under(), ui.get_scale());
        for (delta_y, factor) in [(60., 1.25f32), (60., 1.5625), (-60., 1.25), (0., 1.25)] {
            ui.window().dispatch_event(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.,
                delta_y,
            });
            wait();
            assert!((ui.get_scale() / fit - factor).abs() < 0.001);
            let now = under();
            // The page is placed on whole pixels.
            assert!((now.0 - before.0).abs() < 1.5 && (now.1 - before.1).abs() < 1.5);
        }
    }
}

#[test]
fn returning_to_the_page_on_screen_keeps_its_size() {
    let page = |name: &str, (width, height): (u32, u32)| {
        format!(
            r##"<diagram name="{name}"><mxGraphModel pageWidth="{width}" pageHeight="{height}"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="long" value="{}" parent="0"/><mxCell id="2" value="{name}" style="fillColor=#CFFAFE;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="80" as="geometry"/></mxCell></root></mxGraphModel></diagram>"##,
            "long name ".repeat(20)
        )
    };
    let dir = Folder::new("return");
    let pages = [page("A", (400, 300)), page("B", (1600, 900))].concat();
    let ui = start(Some(
        &dir.file("sizes.drawio", format!("<mxfile>{pages}</mxfile>")),
    ));
    assert!(ui.get_view_only());
    assert_eq!((ui.get_doc_width(), ui.get_doc_height()), (400., 300.));
    let shown = ui.get_tiles();
    for _ in 0..2 {
        // No event loop runs here, so the picture of B never arrives.
        ui.invoke_switch_page(1);
        wait();
        assert_eq!((ui.get_page(), ui.get_doc_width()), (1, 1600.));
        assert!(shown == ui.get_tiles());
        ui.invoke_switch_page(0);
        wait();
        assert!(shown == ui.get_tiles());
        assert_eq!(ui.get_painted_scale(), ui.get_raster_scale());
    }
    finish_painting(&ui);
    assert_eq!(ui.get_painted_scale(), ui.get_raster_scale());
    ui.invoke_switch_page(1);
    wait();
    finish_painting(&ui);
    assert!(shown != ui.get_tiles());
    assert_eq!(ui.get_painted_scale(), ui.get_raster_scale());
}

#[test]
fn the_last_document_is_not_shown_under_a_new_name() {
    let dir = Folder::new("replace");
    let ui = start(Some(&example()));
    let files = [
        dir.file("orders.drawio", drawing(false, "")),
        dir.file("more.drawio", drawing(true, "")),
    ];
    for file in files {
        assert!(ui.get_tiles().row_count() > 0);
        open(&ui, &file);
        assert!(ui.get_view_only());
        assert_eq!(ui.get_tiles().row_count(), 0);
        finish_painting(&ui);
        assert!(ui.get_tiles().row_count() > 0);
        assert_eq!(ui.get_painted_scale(), ui.get_raster_scale());
    }
}

#[test]
fn a_visio_drawing_opens_for_editing() {
    use std::io::Write;
    let page = "<PageContents><Shapes><Shape><Cell N='PinX' V='2'/><Cell N='PinY' V='5'/><Cell N='Width' V='2'/><Cell N='Height' V='1'/><Text>Order</Text></Shape></Shapes></PageContents>";
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("visio/pages/page1.xml", options).unwrap();
    zip.write_all(page.as_bytes()).unwrap();
    let dir = Folder::new("visio");
    let ui = start(Some(
        &dir.file("plan.vsdx", zip.finish().unwrap().into_inner()),
    ));
    assert!(!ui.get_view_only() && ui.get_error().is_empty());
    assert!(ui.get_can_replace());
    ui.invoke_insert(0);
    ui.invoke_quick_save(false);
    assert!(ui.get_error().is_empty(), "{}", ui.get_error());
    assert!(!ui.get_dirty(), "{}", ui.get_save_warning());
    let bytes = fs::read(dir.0.join("plan.vsdx")).unwrap();
    let reopened = rosoom_core::parse(&bytes).unwrap();
    assert_eq!(reopened.pages[0].visio.as_ref().unwrap().shapes.len(), 2);
}

#[test]
fn visio_losses_can_be_cancelled_before_replace_or_export() {
    let dir = Folder::new("visio-parts");
    let shape = vsdx::shape(
        "ID='1'",
        (2., 2.),
        (1., 1.),
        "<Cell N='LineWeight' V='0.02' F='Width/50'/><Text>Order</Text>",
    );
    let bytes = vsdx::Drawing::default()
        .page("ID='0' Name='Orders'", "", &shape)
        .write();
    let file = dir.file("orders.vsdx", &bytes);
    let ui = start(Some(&file));
    assert!(!ui.get_view_only());
    ui.invoke_insert(0);
    for (rtl, word) in [(false, "Formulas"), (true, "صيغ")] {
        speak(rtl);
        wait();
        ui.invoke_quick_save(false);
        assert!(ui.get_save_warning().contains(word));
        keys(&ui, &[Key::Tab.into(), Key::Escape.into()]);
        assert!(ui.get_save_warning().is_empty());
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
    let target = dir.0.join("copy.vsdx");
    ui.invoke_write_file(target.to_str().unwrap().into(), true);
    assert!(!ui.get_save_warning().is_empty());
    keys(&ui, &[Key::Escape.into()]);
    assert!(!target.exists());
    ui.invoke_quick_save(false);
    ui.invoke_quick_save(true);
    assert!(ui.get_error().is_empty(), "{}", ui.get_error());
    assert!(!ui.get_dirty());
    let reopened = rosoom_core::parse(&fs::read(file).unwrap()).unwrap();
    assert_eq!(reopened.pages[0].visio.as_ref().unwrap().shapes.len(), 2);
}

#[test]
fn visio_labels_links_and_data_remain_editable_in_a_drawio_copy() {
    let dir = Folder::new("visio-copy");
    let shape = vsdx::shape(
        "ID='1'",
        (3., 3.),
        (2., 1.),
        "<Text>طلب</Text><Hyperlinks><Hyperlink Address='https://example.org/' Description='تلميح'/></Hyperlinks><Cell N='LayerMember' V='0'/><Section N='Property'><Row N='Owner'><Cell N='Value' V='سارة'/></Row></Section>",
    );
    let bytes = vsdx::Drawing::default()
        .page(
            "ID='0' Name='طلبات'",
            "<Section N='Layer'><Row IX='0'><Cell N='Name' V='طلبات'/></Row></Section>",
            &shape,
        )
        .write();
    let file = dir.file("orders.vsdx", &bytes);
    let ui = start(Some(&file));
    assert!(!ui.get_view_only() && ui.get_can_replace());
    let copy = dir.0.join("copy.drawio");
    ui.invoke_write_file(copy.to_str().unwrap().into(), false);
    let xml = fs::read(&copy).unwrap();
    let saved = rosoom_core::edit::DiagramSession::from_drawio(&xml).unwrap();
    assert_eq!(saved.pages()[0].nodes[0].label, "طلب");
    assert_eq!(saved.pages()[0].links()[0].1, "https://example.org/");
    let page = &saved.pages()[0];
    assert!(page.layers.iter().any(|l| l.name == "طلبات"));
    let data = saved.cell_data(0, page.nodes[0].id).unwrap();
    assert!(data.entries.iter().any(|(_, v)| v == "سارة"));
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
fn nothing_can_change_or_save_a_view_only_drawing() {
    let dir = Folder::new("guard");
    let xml = drawing(false, "");
    let file = dir.file("orders.drawio", &xml);
    let ui = start(Some(&file));
    let before = fs::read_dir(&dir.0).unwrap().count();
    // Call everything a button, a key or a command could reach.
    let copy = dir.0.join("copy.drawio");
    for path in [
        &file,
        &copy,
        &dir.0.join("copy.png"),
        &dir.0.join("copy.svg"),
    ] {
        for export in [false, true] {
            ui.invoke_write_file(path.to_str().unwrap().into(), export);
        }
    }
    for command in [
        Command::Undo,
        Command::Redo,
        Command::Select,
        Command::Connect,
        Command::AddPage,
        Command::DeletePage,
        Command::Remove,
        Command::Front,
        Command::Back,
        Command::StartArrow,
        Command::SelectLines,
        Command::Left,
        Command::Copy,
        Command::Cut,
        Command::Paste,
        Command::Duplicate,
        Command::Group,
        Command::Ungroup,
        Command::SelectAll,
        Command::CopyStyle,
        Command::PasteStyle,
        Command::PaintStyle,
        Command::KeepPainting,
        Command::GiveStyle,
        Command::DefaultStyle,
        Command::ResetDefault,
        Command::ClearStyle,
        Command::EditStyle,
        Command::EditData,
        Command::CopyData,
        Command::PasteData,
    ] {
        ui.invoke_command(command);
    }
    assert!(!ui.invoke_apply_style("ellipse;".into()) && !ui.get_style_open());
    assert!(!ui.invoke_apply_data() && !ui.get_data_open());
    assert!(!ui.get_find_open());
    for kind in 0..7 {
        ui.invoke_insert(kind);
    }
    ui.invoke_edit(Field::Label, "Changed".into());
    ui.invoke_stage_edit(Field::Width, "300".into());
    ui.invoke_paint(Field::Fill, slint::Color::from_rgb_u8(1, 2, 3));
    ui.invoke_place_shape("rectangle".into(), true, 50., 50.);
    ui.invoke_place_cloud(0);
    ui.invoke_apply_cloud_art();
    ui.invoke_layer_action(1, 0, "Layer".into());
    assert!(!ui.invoke_page_design(false, 0, false, true));
    ui.invoke_pointer(Gesture::Down, 100., 100., false);
    ui.invoke_pointer(Gesture::Up, 200., 200., false);
    // And what the window itself offers.
    ui.invoke_file_dialog(false);
    ui.invoke_file_dialog(true);
    ui.invoke_open_design(false);
    ui.invoke_show_library(true);
    ui.invoke_toggle_inspector();
    for key in ["r", "o", "d", "t", "c", "g"] {
        keys(&ui, &[key.into()]);
    }
    keys(&ui, &[Key::Delete.into()]);
    ctrl(&ui, "s");
    assert!(!ui.get_dialog_open() && !ui.get_design_open() && !ui.get_cloud_open());
    assert!(!ui.get_dirty() && !ui.get_can_undo() && !ui.get_connecting() && !ui.get_grid());
    assert_eq!((ui.get_nodes(), ui.get_pages().row_count()), (0, 3));
    assert_eq!(fs::read_to_string(&file).unwrap(), xml);
    assert_eq!(
        fs::read_dir(&dir.0).unwrap().count(),
        before,
        "a file was written"
    );
    // Closing asks nothing.
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(!ui.get_confirm_close());
}

#[test]
fn a_view_only_drawing_can_be_searched() {
    let dir = Folder::new("find");
    let ui = start(Some(&dir.file("orders.drawio", drawing(false, ""))));
    let find = |words: &str| -> Vec<(String, String)> {
        ctrl(&ui, "f");
        assert!(ui.get_find_open());
        for letter in words.chars() {
            keys(&ui, &[letter.into()]);
        }
        let plain = |text: &str| text.replace(['\u{2068}', '\u{2069}'], "");
        let rows = ui.get_found();
        let rows = rows.iter().map(|r| (plain(&r.title), plain(&r.page)));
        rows.collect()
    };
    let pages = ["Overview", "Delivery", "Notes"];
    let all = pages.map(|page| ("Shipping".to_owned(), page.to_owned()));
    assert_eq!(find("SHIP"), all);
    assert_eq!(ui.get_found_count(), "Results: 3");
    keys(&ui, &[Key::DownArrow.into()]);
    keys(&ui, &[Key::Return.into()]);
    finish_painting(&ui);
    assert!(!ui.get_find_open());
    assert_eq!((ui.get_page(), ui.get_error().as_str()), (1, ""));
    // The words have a box around them, inside their shape at 40, 40.
    let found = || ui.get_boxes().row_data(0);
    let place = found().unwrap();
    assert!(
        place.left >= 39. && place.left + place.w <= 201.,
        "{place:?}"
    );
    assert!(place.top >= 39. && place.top + place.h <= 121., "{place:?}");
    keys(&ui, &[Key::Escape.into()]);
    assert!(found().is_none());

    // One on the same page comes into view when it is enlarged.
    ui.set_zoom(6.);
    ui.invoke_pan_view(-600., -600.);
    wait();
    // New words take the place of the old ones.
    assert_eq!(find("shipping")[0].1, "Delivery");
    keys(&ui, &[Key::Return.into()]);
    let place = found().unwrap();
    let (x, y) = (place.left + place.w / 2., place.top + place.h / 2.);
    let x = ui.get_sheet_x() + x * ui.get_scale();
    let y = ui.get_sheet_y() + y * ui.get_scale();
    let size = ui.window().size().to_logical(ui.window().scale_factor());
    assert!((0. ..size.width).contains(&x), "{x} of {}", size.width);
    assert!((0. ..size.height).contains(&y), "{y} of {}", size.height);
    assert!(!ui.get_dirty() && !ui.get_selection().node);

    // The button does the same.
    press(&ui, "Find");
    assert!(ui.get_find_open());
    keys(&ui, &[Key::Escape.into()]);
    assert!(!ui.get_find_open());
}

#[test]
fn a_visio_drawing_and_a_picture_can_be_searched() {
    let dir = Folder::new("find-files");
    let visio = dir.file("orders.vsdx", vsdx::sample(false, &vsdx::photo()));
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200"><g transform="translate(100 50)"><text x="10" y="40" font-size="20">Warehouse</text></g></svg>"##;
    let svg = dir.file("stock.svg", svg);
    for (file, words) in [(visio, "order"), (svg, "ware")] {
        let ui = start(Some(&file));
        assert_eq!(ui.get_view_only(), words == "ware");
        ctrl(&ui, "f");
        ui.invoke_find(words.into());
        assert!(ui.get_found().row_count() > 0, "{words}");
        keys(&ui, &[Key::Return.into()]);
        let place = ui.get_boxes().row_data(0).unwrap();
        assert!(place.w > 1. && place.left < ui.get_doc_width(), "{place:?}");
        assert!(place.top < ui.get_doc_height(), "{place:?}");
    }
}

#[test]
fn a_view_only_drawing_has_no_selection_tools() {
    let dir = Folder::new("selection");
    let xml = drawing(false, "");
    let file = dir.file("orders.drawio", &xml);
    let ui = start(Some(&file));
    let asked = Rc::new(RefCell::new(0));
    let seen = asked.clone();
    ui.on_can_paste(move || {
        *seen.borrow_mut() += 1;
        true
    });
    let right_click = || {
        let position = LogicalPosition::new(
            ui.get_sheet_x() + 120. * ui.get_scale(),
            ui.get_sheet_y() + 120. * ui.get_scale(),
        );
        let button = PointerEventButton::Right;
        let window = ui.window();
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        wait();
    };
    let menu = || !shown(&ui, "Paste Ctrl+V").is_empty();

    right_click();
    keys(&ui, &[Key::Shift.into(), Key::F10.into()]);
    assert!(!menu());
    assert_eq!(*asked.borrow(), 0, "the clipboard was read");
    for letter in ["a", "c", "x", "v", "d", "g", "ش", "ؤ", "ء", "ر", "ي", "ل"] {
        ctrl(&ui, letter);
    }
    keys(&ui, &[Key::Control.into(), Key::Shift.into(), "G".into()]);
    // A selection rectangle, and a copy made by dragging with Alt.
    ui.invoke_pointer(Gesture::Down, 10., 10., false);
    ui.invoke_pointer(Gesture::Drag, 400., 300., false);
    assert_eq!(ui.get_marquee().w, 0.);
    ui.invoke_pointer(Gesture::Up, 400., 300., false);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Alt.into(),
    });
    drag(&ui, (120., 120.), (60., 40.));
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Alt.into(),
    });
    assert_eq!(ui.get_drag_box().w, 0.);
    assert_eq!(ui.get_boxes().row_count(), 0);
    assert_eq!(ui.get_nodes(), 0);
    assert!(!ui.get_dirty() && !ui.get_can_undo() && ui.get_error().is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), xml);

    // The same window offers them again for a diagram it can edit.
    open(&ui, &example());
    right_click();
    assert!(menu());
    assert_eq!(*asked.borrow(), 1);
    // Opening another file closes the menu and ends a drag.
    ui.invoke_pointer(Gesture::Down, 10., 10., false);
    ui.invoke_pointer(Gesture::Drag, 400., 300., false);
    assert!(ui.get_marquee().w > 0.);
    open(&ui, &file);
    assert!(!menu());
    assert_eq!(ui.get_marquee().w, 0.);
}

#[test]
fn a_view_only_drawing_has_no_button_or_command_that_does_nothing() {
    let dir = Folder::new("buttons");
    let ui = start(Some(&dir.file("orders.drawio", drawing(false, ""))));
    for gone in [
        "Select",
        "Shape",
        "Connector",
        "Undo",
        "Delete",
        "Grid",
        "Shapes",
        "Shape library",
        "Inspector",
        "Arrange",
        "Diagram theme",
        "Export",
        "New page",
        "Delete page",
    ] {
        assert!(shown(&ui, gone).is_empty(), "{gone:?} is still shown");
    }
    for kept in ["Pages", "Zoom in", "Zoom out", "Open"] {
        assert!(!shown(&ui, kept).is_empty(), "{kept:?} is missing");
    }
    let all: Vec<_> = (0..=202)
        .map(|id| PaletteItem {
            id,
            en: "Entry".into(),
            ..Default::default()
        })
        .collect();
    let offered = ui.invoke_filter_commands(ModelRc::new(VecModel::from(all)), "".into());
    let ids: Vec<_> = offered.iter().map(|c| c.id).collect();
    assert_eq!(
        ids,
        [
            24, 27, 28, 29, 32, 33, 34, 36, 39, 40, 48, 98, 99, 173, 200, 201
        ]
    );

    // Find (98) opens the search, which goes to a result.
    ctrl(&ui, "k");
    for letter in "find text".chars() {
        keys(&ui, &[letter.into()]);
    }
    assert!(!ui.get_find_open());
    keys(&ui, &[Key::Return.into()]);
    assert!(ui.get_find_open());
    for letter in "ship".chars() {
        keys(&ui, &[letter.into()]);
    }
    assert_eq!(ui.get_found().row_count(), 3);
    keys(&ui, &[Key::DownArrow.into()]);
    keys(&ui, &[Key::Return.into()]);
    finish_painting(&ui);
    assert!(!ui.get_find_open());
    assert_eq!((ui.get_page(), ui.get_error().as_str()), (1, ""));
    assert_eq!(ui.get_boxes().row_count(), 1);
}

#[test]
fn a_link_is_opened_only_after_the_answer() {
    let dir = Folder::new("links");
    let ui = start(Some(&dir.file("orders.drawio", drawing(false, LINK))));
    let opened = links(&ui);
    assert_eq!(ui.invoke_link_at(100., 100.), LINK);
    assert_eq!(ui.invoke_link_at(400., 100.), "");
    // Dragging the page from a link does not follow it.
    drag(&ui, (100., 100.), (30., 0.));
    assert_eq!(ui.get_link_prompt(), "");
    drag(&ui, (100., 100.), (2., 0.));
    assert_eq!(ui.get_link_prompt(), LINK, "the whole address is shown");
    keys(&ui, &[Key::Escape.into()]);
    assert_eq!(ui.get_link_prompt(), "");
    drag(&ui, (100., 100.), (0., 0.));
    press(&ui, "Cancel");
    assert!(opened.borrow().is_empty(), "opened without a yes");
    drag(&ui, (100., 100.), (0., 0.));
    press(&ui, "Open in browser");
    assert_eq!(*opened.borrow(), [LINK]);
    assert_eq!(ui.get_link_prompt(), "");
}

#[test]
fn only_web_addresses_are_links() {
    let dir = Folder::new("schemes");
    for bad in [
        "javascript:alert(1)",
        "file:///C:/Windows/notepad.exe",
        "data:text/html,x",
        "https://bank.example@evil.example/",
        "https://evil.example/\u{202e}gpj.exe",
        "https://",
    ] {
        let ui = start(Some(&dir.file("orders.drawio", drawing(false, bad))));
        assert!(ui.get_view_only());
        assert_eq!(ui.invoke_link_at(100., 100.), "", "{bad}");
        drag(&ui, (100., 100.), (0., 0.));
        assert_eq!(ui.get_link_prompt(), "", "{bad}");
    }
}

#[test]
fn open_replaces_the_diagram_like_a_start_with_the_file() {
    let dir = Folder::new("open");
    let ui = start(None);
    ui.invoke_actual_size();
    open(&ui, &example());
    let fresh = start(Some(&example()));
    assert!(!ui.get_view_only() && !ui.get_dirty() && !ui.get_can_undo());
    assert_eq!(ui.get_doc_name(), "Contract_approval.drawio");
    assert_eq!(
        (ui.get_nodes(), ui.get_edges(), ui.get_simplified()),
        (fresh.get_nodes(), fresh.get_edges(), fresh.get_simplified())
    );
    assert_eq!(ui.get_default_save_path(), fresh.get_default_save_path());
    assert_eq!(ui.get_zoom(), 0., "the new page fits the window");
    // To a drawing that is view only, and back to one that can be edited.
    open(&ui, &dir.file("orders.drawio", drawing(false, "")));
    assert!(ui.get_view_only());
    assert_eq!(ui.get_pages().row_count(), 3);
    open(&ui, &example());
    assert!(!ui.get_view_only());
    assert_eq!(ui.get_nodes(), fresh.get_nodes());
    ui.invoke_insert(0);
    assert_eq!(ui.get_nodes(), fresh.get_nodes() + 1);
    // A template leaves view only as well.
    open(&ui, &dir.0.join("orders.drawio"));
    ui.invoke_open_templates();
    ui.invoke_choose_template(0, false);
    wait();
    assert!(!ui.get_view_only());
    ui.invoke_insert(0);
    assert_eq!(ui.get_nodes(), 1);
}

#[test]
fn a_file_that_cannot_be_read_keeps_the_diagram() {
    let dir = Folder::new("bad");
    let ui = start(None);
    ui.invoke_insert(0);
    let bad = dir.file("letter.drawio", "this is not a drawing");
    let missing = dir.0.join("gone.drawio");
    let huge = dir.0.join("huge.drawio");
    let size = rosoom_core::MAX_DOCUMENT_BYTES as u64 + 1;
    fs::File::create(&huge).unwrap().set_len(size).unwrap();
    for (rtl, before, after) in [
        (
            false,
            "Could not open “",
            "”. The current diagram is unchanged.",
        ),
        (true, "تعذّر فتح «", "». بقي المخطط الحالي كما هو."),
    ] {
        speak(rtl);
        for path in [&bad, &missing] {
            open(&ui, path);
            let name = path.file_name().unwrap().to_str().unwrap();
            let said = ui.get_error().replace(['\u{2068}', '\u{2069}'], "");
            assert_eq!(said, format!("{before}{name}{after}"));
        }
        open(&ui, &huge);
        let said = ui.get_error();
        assert!(!said.is_empty() && rosoom_core::FILE_TOO_LARGE.contains(said.as_str()));
        assert!(!said.contains(" / "), "one language: {said}");
        assert_eq!(ui.get_nodes(), 1);
        assert!(ui.get_dirty() && ui.get_can_undo() && ui.get_doc_name().is_empty());
    }
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_nodes(), 0, "the history is kept");
    // A view-only drawing is kept as well.
    open(&ui, &dir.file("orders.drawio", drawing(false, "")));
    ui.invoke_switch_page(1);
    open(&ui, &bad);
    assert!(ui.get_view_only());
    assert_eq!((ui.get_page(), ui.get_pages().row_count()), (1, 3));
}

const FILE_MENU: [&str; 8] = [
    "New from template Ctrl+N",
    "Open Ctrl+O",
    "Save Ctrl+S",
    "Save as Ctrl+Shift+S",
    "Print Ctrl+P",
    "Recent files Ctrl+Shift+O",
    "Tags",
    "Export interactive web page",
];

#[test]
fn open_is_in_the_menu_the_command_field_and_on_ctrl_o() {
    let ui = start(None);
    let count = picks(&ui);
    ctrl(&ui, "o");
    assert_eq!(*count.borrow(), 1);
    press(&ui, "File");
    press(&ui, "Open Ctrl+O");
    assert_eq!(*count.borrow(), 2);
    press(&ui, "File");
    keys(&ui, &["o".into()]);
    assert_eq!(*count.borrow(), 3);
    assert_eq!(ui.get_nodes(), 0, "o alone in the menu adds no shape");
    press(&ui, "File");
    // Wrap through every row in each direction and land on Open, the second item.
    for _ in 0..(2 * FILE_MENU.len() - 1) {
        keys(&ui, &[Key::UpArrow.into()]);
    }
    keys(&ui, &[Key::Return.into()]);
    assert_eq!(*count.borrow(), 4, "the arrow keys choose a line");
    press(&ui, "File");
    for _ in 0..(FILE_MENU.len() + 1) {
        keys(&ui, &[Key::DownArrow.into()]);
    }
    keys(&ui, &[Key::Return.into()]);
    assert_eq!(*count.borrow(), 5, "and pass every line");
    ctrl(&ui, "k");
    for letter in "open file".chars() {
        keys(&ui, &[letter.to_string().into()]);
    }
    keys(&ui, &[Key::Return.into()]);
    assert_eq!(*count.borrow(), 6);
}

#[test]
fn the_file_menu_is_a_list_of_full_width_lines() {
    let dir = Folder::new("menu");
    let ui = start(None);
    let names = FILE_MENU;
    let lines = |ui: &EditorWindow, names: &[&str]| -> Vec<_> {
        let line = |name: &&str| {
            let line = shown(ui, name).remove(0);
            let (at, size) = (line.absolute_position(), line.size());
            (at.x, size.width, at.y, size.height)
        };
        names.iter().map(line).collect()
    };
    let arabic = [
        "جديد من قالب Ctrl+N",
        "فتح Ctrl+O",
        "حفظ Ctrl+S",
        "حفظ باسم Ctrl+Shift+S",
        "طباعة Ctrl+P",
        "الملفات الأخيرة Ctrl+Shift+O",
        "الوسوم",
        "تصدير صفحة ويب تفاعلية",
    ];
    for (rtl, file, names) in [(false, "File", names), (true, "ملف", arabic)] {
        speak(rtl);
        press(&ui, file);
        let found = lines(&ui, &names);
        for pair in found.windows(2) {
            assert_eq!((pair[0].0, pair[0].1), (pair[1].0, pair[1].1));
            assert_eq!(pair[0].2 + pair[0].3, pair[1].2);
        }
        assert!(found[0].1 > 200.);
        keys(&ui, &[Key::Escape.into()]);
    }
    // Nothing can be saved in a view-only drawing.
    speak(false);
    open(&ui, &dir.file("orders.drawio", drawing(false, "")));
    press(&ui, "File");
    assert_eq!(lines(&ui, &[names[0], names[1], names[4]]).len(), 3);
    assert!(
        names[2..4]
            .iter()
            .chain(&names[6..])
            .all(|name| shown(&ui, name).is_empty())
    );
}

#[test]
fn recent_files_are_keyboard_accessible_and_leave_the_originals_alone() {
    let dir = Folder::new("recent");
    maktab_kit::recent::stand_in_temporary(dir.0.join("passing"));
    let bytes = drawing(true, "");
    let first = dir.file("طلب 12 A.drawio", &bytes);
    let other = dir.file("orders.drawio", drawing(false, ""));
    let ui = start(Some(&first));
    open(&ui, &other);
    keys(&ui, &[Key::Control.into(), Key::Shift.into(), "o".into()]);
    assert!(ui.get_recent_open());
    keys(&ui, &[Key::DownArrow.into()]);
    assert!(ui.get_recent_status().contains("طلب 12 A.drawio"));
    keys(&ui, &["p".into()]);
    assert!(ui.get_recent_status().contains("Pinned"));
    assert!(ui.get_recent_rows().row_data(0).unwrap().pinned);
    press(&ui, "Clear unpinned");
    assert_eq!(ui.get_recent_rows().row_count(), 1);
    keys(&ui, &[Key::Return.into()]);
    assert_eq!(ui.get_doc_name(), "طلب 12 A.drawio");
    assert_eq!(fs::read(&first).unwrap(), bytes.as_bytes());
    fs::rename(&first, dir.0.join("moved.drawio")).unwrap();
    ui.invoke_show_recent();
    keys(&ui, &[Key::Return.into()]);
    assert!(ui.get_recent_status().contains("File not found"));
    assert!(!shown(&ui, ui.get_recent_status().as_str()).is_empty());
    keys(&ui, &[Key::Escape.into()]);
    speak(true);
    ui.invoke_show_recent();
    keys(&ui, &[Key::Return.into()]);
    assert!(ui.get_recent_status().contains("تعذر العثور"));
    keys(&ui, &[Key::Delete.into()]);
    assert_eq!(ui.get_recent_rows().row_count(), 0);
    assert_eq!(
        fs::read(dir.0.join("moved.drawio")).unwrap(),
        bytes.as_bytes()
    );
    keys(&ui, &[Key::Escape.into()]);
    assert!(!ui.get_recent_open());
}

#[test]
fn recent_from_palette_respects_unsaved_changes() {
    let dir = Folder::new("recent-palette");
    maktab_kit::recent::stand_in_temporary(dir.0.join("passing"));
    let file = dir.file("a.drawio", fs::read(example()).unwrap());
    let ui = start(Some(&file));
    ui.invoke_insert(0);
    ctrl(&ui, "k");
    for letter in "recent files".chars() {
        keys(&ui, &[letter.to_string().into()]);
    }
    keys(&ui, &[Key::Return.into()]);
    assert!(ui.get_recent_open());
    keys(&ui, &[Key::Return.into()]);
    assert!(ui.get_confirm_close());
    press(&ui, "Keep editing");
    assert!(ui.get_dirty());
    assert_eq!(fs::read(file).unwrap(), fs::read(example()).unwrap());
}

#[test]
fn open_asks_first_about_unsaved_changes() {
    let ui = start(None);
    let count = picks(&ui);
    ui.invoke_insert(0);
    ctrl(&ui, "o");
    assert!(ui.get_confirm_close() && *count.borrow() == 0);
    press(&ui, "Keep editing");
    assert!(!ui.get_confirm_close() && *count.borrow() == 0);
    ctrl(&ui, "o");
    press(&ui, "Discard changes");
    assert!(!ui.get_confirm_close());
    assert_eq!(*count.borrow(), 1);
    assert!(ui.window().is_visible(), "the window stays");
    // The picker was closed without a file: the changes are still there.
    assert_eq!(ui.get_nodes(), 1);
    assert!(ui.get_dirty());
    // The same question about closing still closes.
    ctrl(&ui, "o");
    keys(&ui, &[Key::Escape.into()]);
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    wait();
    press(&ui, "Discard changes");
    assert_eq!(*count.borrow(), 1);
    assert!(!ui.window().is_visible());
}

#[test]
fn a_locked_file_opens_for_reading_and_can_be_edited_after_asking() {
    let dir = Folder::new("locked");
    let cell = r#"<mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="A" vertex="1" parent="1"><mxGeometry x="20" y="20" width="90" height="40" as="geometry"/></mxCell>"#;
    let xml = format!(
        r#"<mxfile locked="1"><diagram name="P"><mxGraphModel><root>{cell}</root></mxGraphModel></diagram></mxfile>"#
    );
    let file = dir.file("plan.drawio", &xml);
    let ui = start(Some(&file));
    let text = "This file is locked for reading.";
    assert!(ui.get_view_only() && ui.get_file_locked());
    assert!(!shown(&ui, text).is_empty());
    ctrl(&ui, "s");
    assert!(ui.get_view_only() && fs::read_to_string(&file).unwrap() == xml);
    // Escape and Cancel, which has the focus, leave it as it is.
    for key in [Key::Escape, Key::Return] {
        press(&ui, "Edit");
        assert!(ui.get_asking() && !shown(&ui, "Edit this locked file?").is_empty());
        keys(&ui, &[key.into()]);
        assert!(!ui.get_asking() && ui.get_view_only());
    }
    // From the keyboard alone.
    ctrl(&ui, "k");
    for letter in "locked".chars() {
        keys(&ui, &[letter.to_string().into()]);
    }
    keys(&ui, &[Key::Return.into()]);
    assert!(ui.get_asking());
    keys(&ui, &[Key::Tab.into()]);
    keys(&ui, &[Key::Return.into()]);
    assert!(!ui.get_asking() && !ui.get_view_only() && !ui.get_file_locked());
    assert_eq!(ui.get_nodes(), 1);
    ui.invoke_insert(0);
    ctrl(&ui, "s");
    assert!(
        !ui.get_dirty(),
        "{}{}",
        ui.get_error(),
        ui.get_save_warning()
    );
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.contains(r#"locked="1""#));
    // The next time it asks again, and other files do not have the command.
    open(&ui, &file);
    assert!(ui.get_view_only() && ui.get_file_locked());
    speak(true);
    wait();
    press(&ui, "تحرير");
    press(&ui, "تحرير الملف");
    assert!(!ui.get_view_only());
    open(&ui, &dir.file("orders.drawio", drawing(false, "")));
    assert!(ui.get_view_only() && !ui.get_file_locked());
    assert!(shown(&ui, "تحرير").is_empty());
}

#[test]
fn a_large_drawing_with_two_lines_in_each_shape_opens_for_editing() {
    use rosoom_core::{Box2, edit::DiagramSession, edit::NodeKind, write::write_drawio};
    let dir = Folder::new("large");
    let mut session = DiagramSession::new_blank(5000., 4000.).unwrap();
    for i in 0..2000 {
        let (x, y) = ((i % 50) as f32 * 98. + 10., (i / 50) as f32 * 98. + 10.);
        let place = Box2::new(x, y, 70., 50.);
        session
            .add_node(0, NodeKind::Rectangle, place, "Order\nPaid today")
            .unwrap();
    }
    let file = dir.file("large.drawio", write_drawio(&session).unwrap());
    let ui = start(Some(&file));
    assert!(!ui.get_view_only());
    assert_eq!(ui.get_nodes(), 2000);
    // All of it is drawn again on the other page.
    ui.invoke_toggle_theme();
    assert!(ui.get_error().is_empty(), "{}", ui.get_error());
    ui.invoke_pointer(Gesture::Down, 45., 35., false);
    ui.invoke_pointer(Gesture::Up, 45., 35., false);
    let selected = ui.get_selection();
    assert!(selected.node && selected.left == 10. && selected.top == 10.);
}

#[test]
fn text_diagram_keyboard_and_accessible_actions() {
    let ui = start(None);
    ctrl(&ui, "k");
    for c in "mermaid".chars() {
        keys(&ui, &[c.to_string().into()]);
    }
    keys(&ui, &[Key::Return.into()]);
    assert!(ui.get_style_open() && ui.get_diagram_mode());
    assert!(!shown(&ui, "Generate").is_empty());
    ui.set_style_text("CREATE TABLE private (".into());
    keys(&ui, &[Key::Control.into(), Key::Return.into()]);
    assert!(ui.get_style_open());
    assert!(!ui.get_style_problem().is_empty());
    assert!(!ui.get_style_problem().contains("private"));
    let source = "graph LR; A --> B";
    ui.set_style_text(source.into());
    keys(&ui, &[Key::Control.into(), Key::Return.into()]);
    finish_painting(&ui);
    assert!(!ui.get_style_open());
    assert_eq!(ui.get_nodes(), 2);
    speak(true);
    ui.invoke_open_source();
    wait();
    assert!(ui.get_replacing_page());
    assert_eq!(ui.get_style_text(), source);
    assert!(!shown(&ui, "إعادة الإنشاء").is_empty());
    keys(&ui, &[Key::Escape.into()]);
    assert!(!ui.get_style_open());
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_pages().row_count(), 1);
}

#[test]
fn insert_table_with_keyboard_and_undo() {
    let ui = start(None);
    ctrl(&ui, "k");
    for c in "csv".chars() {
        keys(&ui, &[c.to_string().into()]);
    }
    keys(&ui, &[Key::Return.into()]);
    assert!(ui.get_style_open() && ui.get_input_mode());
    assert!(!shown(&ui, "Insert").is_empty());
    ui.set_input_table(true);
    ui.set_style_text("id,label,parent\n1,Root,\n2,Child,1".into());
    wait();
    assert!(!shown(&ui, "2 nodes · 1 edge").is_empty());
    keys(&ui, &[Key::Control.into(), Key::Return.into()]);
    finish_painting(&ui);
    assert_eq!(ui.get_pages().row_count(), 2);
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_pages().row_count(), 1);
    ui.invoke_command(Command::Redo);
    assert_eq!(ui.get_pages().row_count(), 2);
    speak(true);
    ui.invoke_open_input();
    wait();
    assert!(!shown(&ui, "إدراج").is_empty());
    keys(&ui, &[Key::Escape.into()]);
    assert!(!ui.get_style_open());
}
