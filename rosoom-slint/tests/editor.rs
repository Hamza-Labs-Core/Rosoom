// SPDX-License-Identifier: MPL-2.0
use rosoom_slint::{Command, EditorWindow, Field, Gesture, editor};
use slint::{ComponentHandle, Model};
use std::fs;

fn window() -> EditorWindow {
    i_slint_backend_testing::init_no_event_loop();
    let ui = editor(None).unwrap();
    ui.show().unwrap();
    ui
}

fn click(ui: &EditorWindow, x: f32, y: f32, shift: bool) {
    ui.invoke_pointer(Gesture::Down, x, y, shift);
    ui.invoke_pointer(Gesture::Up, x, y, shift);
}

#[test]
fn edit_and_history() {
    let ui = window();
    assert!(!ui.get_dirty());
    ui.invoke_insert(0);
    assert!(ui.get_dirty() && ui.get_can_undo());
    assert!(ui.get_frame().size().width > 0);
    let a = ui.get_selection();
    let (x, y) = (a.left + 40., a.top + 32.);
    ui.invoke_pointer(Gesture::Down, x, y, false);
    ui.invoke_pointer(Gesture::Drag, x + 10., y + 5., false);
    ui.invoke_pointer(Gesture::Up, x + 40., y + 20., false);
    let b = ui.get_selection();
    assert_eq!((b.left, b.top), (a.left + 40., a.top + 20.));
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_selection().left, a.left);
    assert!(ui.get_can_redo());
    ui.invoke_command(Command::Redo);
    let (x, y) = (b.left + b.w, b.top + b.h);
    ui.invoke_pointer(Gesture::Down, x, y, false);
    ui.invoke_pointer(Gesture::Up, x + 25., y + 45., false);
    assert_eq!(ui.get_selection().w, b.w + 25.);
    assert_eq!(ui.get_selection().h, b.h + 45.);
    ui.invoke_edit(Field::Label, "بداية".into());
    ui.invoke_edit(Field::Direction, "rtl".into());
    ui.invoke_edit(Field::Rotation, "-45".into());
    assert_eq!(ui.get_selection().angle, 315.);
    assert_eq!(ui.get_selection().label.as_str(), "بداية");
    assert!(ui.get_selection().rtl);
    ui.invoke_edit(Field::Width, "NaN".into());
    assert!(!ui.get_error().is_empty());
    assert_eq!(ui.get_selection().w, b.w + 25.);
    ui.invoke_command(Command::Remove);
    assert_eq!(ui.get_nodes(), 0);
}

#[test]
fn connector_and_alignment() {
    let ui = window();
    ui.invoke_insert(0);
    let a = ui.get_selection();
    ui.invoke_insert(2);
    ui.invoke_edit(Field::Y, "260".into());
    let b = ui.get_selection();
    ui.invoke_command(Command::Connect);
    click(&ui, a.left + a.w, a.top + a.h / 2., false);
    click(&ui, b.left, b.top + b.h / 2., false);
    assert_eq!(ui.get_edges(), 1);
    assert!(ui.get_selection().edge);
    assert!(ui.get_route().row_count() >= 3);
    ui.invoke_command(Command::StartArrow);
    assert!(ui.get_selection().start_arrow);
    ui.invoke_command(Command::Remove);
    assert_eq!(ui.get_edges(), 0);
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_edges(), 1);
    click(&ui, a.left + 30., a.top + 30., false);
    click(&ui, b.left + 30., b.top + 30., true);
    assert_eq!(ui.get_boxes().row_count(), 2);
    ui.invoke_command(Command::Top);
    assert_eq!(ui.get_selection().top, a.top);
    ui.invoke_edit(Field::X, a.left.to_string().into());
    ui.invoke_edit(Field::Label, "B".into());
    ui.invoke_command(Command::Back);
    click(&ui, a.left + 30., a.top + 30., false);
    assert_ne!(ui.get_selection().label.as_str(), "B");
    ui.invoke_command(Command::Back);
    click(&ui, a.left + 30., a.top + 30., false);
    assert_eq!(ui.get_selection().label.as_str(), "B");
}

#[test]
fn chrome_pages_and_presets() {
    let ui = window();
    assert!(ui.get_rtl() && !ui.get_dark());
    ui.invoke_toggle_language();
    ui.invoke_toggle_theme();
    ui.invoke_toggle_rail();
    ui.invoke_toggle_inspector();
    assert!(!ui.get_rtl() && ui.get_dark());
    assert!(!ui.get_rail_open() && !ui.get_inspector_open());
    for i in 0..7 {
        ui.invoke_insert(i);
    }
    assert_eq!(ui.get_nodes(), 7);
    ui.invoke_command(Command::AddPage);
    assert_eq!(ui.get_page(), 1);
    assert_eq!(ui.get_nodes(), 0);
    ui.invoke_switch_page(0);
    assert_eq!(ui.get_nodes(), 7);
    ui.invoke_command(Command::DeletePage);
    assert_eq!(ui.get_pages().row_count(), 1);
    assert_eq!(ui.get_nodes(), 0);
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_nodes(), 7);
}

#[test]
fn save_reopen_and_protect_input() {
    let ui = window();
    let dir = std::env::temp_dir().join(format!("rosoom-ui-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("roundtrip.drawio");
    let path = || file.to_str().unwrap().into();
    ui.invoke_insert(1);
    ui.invoke_edit(Field::Label, "طلب & <A>".into());
    ui.invoke_write_file(path(), false);
    assert!(!ui.get_dirty());
    ui.invoke_edit(Field::Rotation, "30".into());
    ui.invoke_write_file(path(), false);
    assert!(!ui.get_dirty());
    let bytes = fs::read(&file).unwrap();
    let saved = rosoom_core::edit::DiagramSession::from_drawio(&bytes).unwrap();
    assert_eq!(saved.pages()[0].nodes[0].rotation_deg, 30.);
    assert_eq!(saved.pages()[0].nodes[0].label, "طلب & <A>");
    assert_eq!(rosoom_core::parse(&bytes).unwrap().pages.len(), 1);
    let reopened = editor(Some(&file)).unwrap();
    assert_eq!(reopened.get_nodes(), 1);
    reopened.invoke_insert(0);
    reopened.invoke_write_file(path(), false);
    assert!(!reopened.get_error().is_empty() && reopened.get_dirty());
    assert_eq!(fs::read(&file).unwrap(), bytes);
    for ext in ["svg", "png", "drawio"] {
        let target = dir.join(format!("copy.{ext}"));
        reopened.invoke_write_file(target.to_str().unwrap().into(), true);
        assert!(reopened.get_dirty());
        assert!(fs::metadata(&target).unwrap().len() > 50);
        fs::remove_file(target).unwrap();
    }
    fs::write(&file, b"external change").unwrap();
    ui.invoke_insert(2);
    ui.invoke_write_file(path(), false);
    assert!(ui.get_dirty() && !ui.get_error().is_empty());
    assert_eq!(fs::read(&file).unwrap(), b"external change");
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}

/// Exercise Slint focus and event dispatch as well as the Rust callbacks.
#[test]
fn keyboard_shortcuts_and_tools() {
    use slint::platform::{Key, WindowEvent};
    let ui = window();
    let chord = |keys: &[slint::SharedString]| {
        for text in keys {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        }
        for text in keys.iter().rev() {
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text: text.clone() });
        }
    };
    chord(&["r".into()]);
    assert_eq!(ui.get_nodes(), 1);
    chord(&[Key::Control.into(), "z".into()]);
    assert_eq!(ui.get_nodes(), 0);
    chord(&[Key::Control.into(), Key::Shift.into(), "Z".into()]);
    assert_eq!(ui.get_nodes(), 1);
    chord(&[Key::Control.into(), "z".into()]);
    chord(&[Key::Control.into(), "y".into()]);
    assert_eq!(ui.get_nodes(), 1);
    chord(&[Key::Control.into(), "s".into()]);
    assert!(ui.get_dialog_open());
    chord(&[Key::Escape.into()]);
    assert!(!ui.get_dialog_open());
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(ui.get_confirm_close());
}

#[test]
fn import_sample_and_edit_style() {
    i_slint_backend_testing::init_no_event_loop();
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/example.drawio");
    let ui = editor(Some(&file)).unwrap();
    assert_eq!(ui.get_pages().row_count(), 2);
    assert_eq!((ui.get_nodes(), ui.get_edges()), (8, 5));
    assert!(!ui.get_dirty() && !ui.get_can_undo());
    click(&ui, 510., 200., false);
    assert_eq!(ui.get_selection().label.as_str(), "مراجعة الملف");
    let ink = slint::Color::from_rgb_u8(38, 134, 235);
    ui.invoke_paint(Field::Fill, ink);
    ui.invoke_paint(Field::Stroke, ink);
    ui.invoke_paint(Field::Ink, ink);
    ui.invoke_edit(Field::Weight, "3.5".into());
    let s = ui.get_selection();
    assert_eq!((s.fill, s.stroke, s.ink, s.weight), (ink, ink, ink, 3.5));
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_selection().weight, 1.5);
}

#[test]
fn connector_style_survives_drawio_and_svg() {
    use rosoom_core::{
        Arrow, Box2,
        edit::{DiagramSession, NodeKind, Port},
        write,
    };
    let mut session = DiagramSession::new_blank(640., 480.).unwrap();
    let a = session
        .add_node(0, NodeKind::Rectangle, Box2::new(20., 20., 80., 50.), "A")
        .unwrap();
    let b = session
        .add_node(0, NodeKind::Ellipse, Box2::new(220., 140., 80., 50.), "B")
        .unwrap();
    let e = session
        .add_edge(0, (a, Port::East), (b, Port::West), true, "نعم")
        .unwrap();
    session
        .set_edge_style(0, e, [38, 134, 235, 255], 3., (false, true))
        .unwrap();
    session
        .set_arrowhead(0, e, true, Some(Arrow::Diamond))
        .unwrap();
    session
        .set_arrowhead(0, e, false, Some(Arrow::Open))
        .unwrap();
    let xml = write::write_drawio(&session).unwrap();
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let edge = &reopened.pages()[0].edges[0];
    assert_eq!(edge.stroke, session.pages()[0].edges[0].stroke);
    assert_eq!(edge.from_node, Some((a, Port::East)));
    assert_eq!(edge.to_node, Some((b, Port::West)));
    assert_eq!(
        session.resolve_edge_points(0, e),
        reopened.resolve_edge_points(0, edge.id)
    );
    let svg = write::write_svg(&reopened, 0).unwrap();
    assert!(
        svg.contains("marker-start=") && svg.contains("marker-end=") && svg.contains("#2686eb")
    );
    session.delete_node(0, a).unwrap();
    let detached = write::write_drawio(&session).unwrap();
    let restored = DiagramSession::from_drawio(detached.as_bytes()).unwrap();
    assert_eq!(restored.pages()[0].edges[0].from_point, Some((100., 45.)));
}

#[test]
fn window_pointer_mapping_tracks_the_mirrored_rails() {
    use slint::{
        LogicalPosition, LogicalSize,
        platform::{PointerEventButton, WindowEvent},
    };
    let ui = window();
    ui.window().set_size(LogicalSize::new(1360., 840.));
    let button = PointerEventButton::Left;
    let drag = |x: f32, y: f32, dx: f32, dy: f32| {
        let position = LogicalPosition::new(x, y);
        ui.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        let position = LogicalPosition::new(x + dx, y + dy);
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        ui.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    drag(1200., 172., 0., 0.);
    assert_eq!(ui.get_nodes(), 1);
    let scale = ui.get_scale();
    let node = ui.get_selection();
    let cx = 666. + (node.left + node.w / 2. - 480.) * scale;
    let cy = 449. + (node.top + node.h / 2. - 320.) * scale;
    drag(cx, cy, 50. * scale, 30. * scale);
    assert!((ui.get_selection().left - node.left - 50.).abs() < 0.01);
    assert!((ui.get_selection().top - node.top - 30.).abs() < 0.01);
    drag(1336., 79., 0., 0.);
    assert!(!ui.get_rail_open());
    ui.invoke_toggle_language();
    drag(24., 79., 0., 0.);
    assert!(ui.get_rail_open());
    drag(130., 216., 0., 0.);
    assert_eq!(ui.get_nodes(), 2);
    drag(24., 163., 0., 0.);
    assert!(!ui.get_inspector_open());
}
