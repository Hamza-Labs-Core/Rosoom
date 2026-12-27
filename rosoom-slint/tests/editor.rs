// SPDX-License-Identifier: MPL-2.0
use rosoom_slint::{Command, EditorWindow, Field, Gesture, editor};
use slint::{ComponentHandle, Model};
use std::fs;

include!("support/speak.rs");

fn window() -> EditorWindow {
    // Once per thread, so that one test can open several windows.
    thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
    BACKEND.with(|()| ());
    let ui = editor(None).unwrap();
    ui.show().unwrap();
    ui
}

fn click(ui: &EditorWindow, x: f32, y: f32, shift: bool) {
    ui.invoke_pointer(Gesture::Down, x, y, shift);
    ui.invoke_pointer(Gesture::Up, x, y, shift);
}

#[test]
fn formatting_warning_follows_output_format_in_both_dialogs() {
    let ui = window();
    speak(false);
    for (export, path, warn) in [
        (false, "save.drawio", true),
        (true, "copy.DrAwIo", true),
        (true, "copy.drawio.svg", false),
        (true, "copy.png", false),
    ] {
        ui.set_default_save_path(path.into());
        ui.set_default_export_path(path.into());
        ui.invoke_file_dialog(export);
        ui.set_label_formatting_lost(true);
        assert_eq!(
            ui.get_file_hint().contains("dividing lines"),
            warn,
            "{path}"
        );
        ui.set_label_formatting_lost(false);
        assert!(!ui.get_file_hint().contains("dividing lines"));
    }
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
    assert_eq!(ui.get_heads_open(), 1);
    ui.invoke_choose_head(true, 1);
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
    // Select just B before editing its individual position and label.
    click(&ui, a.left + 30., a.top + 30., true);
    assert_eq!(ui.get_boxes().row_count(), 1);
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
    let first = fs::read(&file).unwrap();
    ui.invoke_stage_edit(Field::Rotation, "30".into());
    ui.invoke_save_as();
    assert!(ui.get_dialog_open());
    ui.invoke_write_file(path(), false);
    assert!(ui.get_dirty() && ui.get_dialog_open());
    assert_eq!(fs::read(&file).unwrap(), first);
    let next = dir.join("revision.drawio");
    ui.invoke_write_file(next.to_str().unwrap().into(), false);
    assert!(!ui.get_dirty() && !ui.get_dialog_open());
    let bytes = fs::read(&next).unwrap();
    let saved = rosoom_core::edit::DiagramSession::from_drawio(&bytes).unwrap();
    assert_eq!(saved.pages()[0].nodes[0].rotation_deg, 30.);
    assert_eq!(saved.pages()[0].nodes[0].label, "طلب & <A>");
    assert_eq!(rosoom_core::parse(&bytes).unwrap().pages.len(), 1);
    let reopened = editor(Some(&next)).unwrap();
    assert_eq!(reopened.get_nodes(), 1);
    reopened.invoke_insert(0);
    reopened.invoke_write_file(next.to_str().unwrap().into(), false);
    assert!(!reopened.get_error().is_empty() && reopened.get_dirty());
    assert_eq!(fs::read(&next).unwrap(), bytes);
    for ext in ["svg", "png", "drawio"] {
        let target = dir.join(format!("copy.{ext}"));
        reopened.invoke_write_file(target.to_str().unwrap().into(), true);
        assert!(reopened.get_dirty());
        assert!(fs::metadata(&target).unwrap().len() > 50);
        fs::remove_file(target).unwrap();
    }
    fs::write(&next, b"external change").unwrap();
    ui.invoke_insert(2);
    ui.invoke_save_as();
    ui.invoke_write_file(next.to_str().unwrap().into(), false);
    assert!(ui.get_dirty() && !ui.get_error().is_empty() && ui.get_dialog_open());
    let recovered = dir.join("recovered.drawio");
    ui.invoke_write_file(recovered.to_str().unwrap().into(), false);
    assert!(!ui.get_dirty() && recovered.exists());
    assert_eq!(fs::read(&next).unwrap(), b"external change");
    ui.invoke_insert(0);
    ui.invoke_quick_save(false);
    assert!(!ui.get_dirty(), "{}", ui.get_error());
    ui.invoke_command(Command::Undo);
    assert!(ui.get_dirty());
    ui.invoke_command(Command::Redo);
    assert!(!ui.get_dirty());
    reopened.invoke_quick_save(false);
    assert!(!reopened.get_save_warning().is_empty());
    assert_eq!(fs::read(&next).unwrap(), b"external change");
    reopened.invoke_quick_save(true);
    assert!(!reopened.get_dirty());
    rosoom_core::edit::DiagramSession::from_drawio(&fs::read(&next).unwrap()).unwrap();
    fs::remove_file(recovered).unwrap();
    fs::remove_file(next).unwrap();
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}

/// Exercise Slint focus and event dispatch as well as the Rust callbacks.
#[test]
fn mind_map_keys_and_inline_labels() {
    use slint::platform::Key;
    for rtl in [false, true] {
        let ui = window();
        ui.set_rtl(rtl);
        ui.window().set_size(slint::LogicalSize::new(1360., 840.));
        let key = |k: Key| keys(&ui, &char::from(k).to_string());
        key(Key::F4);
        assert!(ui.get_mind_mode());
        keys(&ui, if rtl { "ف" } else { "P" });
        assert!(ui.get_text_open());
        key(Key::Tab);
        assert_eq!(ui.get_nodes(), 2);
        keys(&ui, "A");
        key(Key::Return);
        assert_eq!(ui.get_nodes(), 3);
        key(Key::UpArrow);
        key(if rtl { Key::RightArrow } else { Key::LeftArrow });
        keys(&ui, " ");
        assert!(
            ui.get_selection_text()
                .contains(if rtl { "مطوي" } else { "folded" })
        );
        key(Key::F4);
        assert!(!ui.get_mind_mode());
    }
}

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
    ui.invoke_insert(0);
    ui.invoke_stage_edit(Field::X, "135".into());
    chord(&[Key::Control.into(), "s".into()]);
    assert!(ui.get_dialog_open());
    assert_eq!(ui.get_selection().left, 135.);
    chord(&[Key::Escape.into()]);
    assert!(!ui.get_dialog_open());
    chord(&[Key::F12.into()]);
    assert!(ui.get_dialog_open());
    chord(&[Key::Escape.into()]);
    chord(&[Key::Control.into(), Key::Shift.into(), "S".into()]);
    assert!(ui.get_dialog_open());
    chord(&[Key::Escape.into()]);
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(ui.get_confirm_close());
}

#[test]
fn import_sample_and_edit_style() {
    i_slint_backend_testing::init_no_event_loop();
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/example.drawio");
    let ui = editor(Some(&file)).unwrap();
    // The editor now renders the sample's gradient and dashed connector.
    assert!(!ui.get_simplified());
    let dir = tempfile::tempdir().unwrap();
    // A dashed vertex still triggers the import warning.
    let dashed = dir.path().join("dashed.drawio");
    let sample = fs::read_to_string(&file).unwrap();
    fs::write(
        &dashed,
        sample.replacen("rounded=1;", "rounded=1;dashed=1;", 1),
    )
    .unwrap();
    assert!(editor(Some(&dashed)).unwrap().get_simplified());
    let copy = dir.path().join("رسم.drawio");
    fs::copy(&file, &copy).unwrap();
    let imported = editor(Some(&copy)).unwrap();
    speak(false);
    imported.invoke_quick_save(false);
    assert!(imported.get_save_warning().is_empty());
    assert!(imported.get_error().is_empty());
    assert!(
        fs::read_to_string(&copy)
            .unwrap()
            .contains("gradientColor=#B5E7DA")
    );
    assert_eq!(ui.get_pages().row_count(), 2);
    assert_eq!((ui.get_nodes(), ui.get_edges()), (8, 5));
    assert!(!ui.get_dirty() && !ui.get_can_undo());
    click(&ui, 750., 210., false);
    assert_eq!(ui.get_selection().label.as_str(), "استلام الطلب");
    assert!(ui.get_selection().gradient);
    click(&ui, 510., 200., false);
    assert!(!ui.get_selection().gradient);
    assert_eq!(ui.get_selection().label.as_str(), "مراجعة الملف");
    let ink = slint::Color::from_rgb_u8(38, 134, 235);
    ui.invoke_paint(Field::Fill, ink);
    ui.invoke_paint(Field::Stroke, ink);
    ui.invoke_paint(Field::Ink, ink);
    ui.invoke_edit(Field::Weight, "3.5".into());
    let s = ui.get_selection();
    assert_eq!((s.fill, s.stroke, s.ink, s.weight), (ink, ink, ink, 3.5));
    ui.invoke_command(Command::Undo);
    // The file gives no width, so it is draw.io's own.
    assert_eq!(ui.get_selection().weight, 1.);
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
        !svg.contains("marker")
            && svg.contains(r##"fill="#2686eb""##)
            && svg.matches(r##"stroke="#2686eb""##).count() >= 2,
        "expected filled diamond start head + stroked open end head & shaft in #2686eb: {svg}"
    );
    rosoom_core::parse(svg.as_bytes()).unwrap();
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
    press(&ui, "مستدير");
    assert_eq!(ui.get_nodes(), 1);
    let scale = ui.get_scale();
    let node = ui.get_selection();
    let cx = 697. + (node.left + node.w / 2. - 480.) * scale;
    let cy = 444. + (node.top + node.h / 2. - 320.) * scale;
    drag(cx, cy, 50. * scale, 30. * scale);
    assert!((ui.get_selection().left - node.left - 50.).abs() < 0.01);
    assert!((ui.get_selection().top - node.top - 30.).abs() < 0.01);
    press(&ui, "الأشكال");
    assert!(!ui.get_rail_open());
    ui.invoke_toggle_language();
    press(&ui, "Shapes");
    assert!(ui.get_rail_open());
    press(&ui, "Ellipse");
    assert_eq!(ui.get_nodes(), 2);
    press(&ui, "Inspector");
    assert!(!ui.get_inspector_open());
}

#[test]
fn drafts_commit_once_before_selection_history_page_change_and_close() {
    use slint::platform::WindowEvent;
    let ui = window();
    ui.invoke_insert(0);
    let a = ui.get_selection();
    ui.invoke_insert(0);
    let b = ui.get_selection();
    ui.invoke_stage_edit(Field::Width, "92".into());
    click(&ui, a.left + 30., a.top + 20., false);
    assert!(ui.invoke_flush()); // delayed blur
    assert_eq!(ui.get_selection().w, a.w);
    click(&ui, b.left + 30., b.top + 20., false);
    assert_eq!(ui.get_selection().w, 92.);
    ui.invoke_stage_edit(Field::Width, "111".into());
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_selection().w, 92.);
    ui.invoke_command(Command::Redo);
    assert_eq!(ui.get_selection().w, 111.);
    ui.invoke_stage_edit(Field::Height, "82".into());
    ui.invoke_command(Command::AddPage);
    ui.invoke_insert(0);
    assert_eq!(ui.get_selection().h, 80.);
    ui.invoke_stage_edit(Field::Height, "97".into());
    ui.invoke_switch_page(0);
    click(&ui, b.left + 30., b.top + 20., false);
    assert_eq!(ui.get_selection().h, 82.);
    ui.invoke_stage_edit(Field::Rotation, "51".into());
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(ui.get_confirm_close());
    assert_eq!(ui.get_selection().angle, 51.);
}

#[test]
fn pan_tracks_each_non_left_button_and_stops_on_release() {
    use slint::{
        LogicalPosition, LogicalSize,
        platform::{PointerEventButton, WindowEvent},
    };
    let ui = window();
    ui.window().set_size(LogicalSize::new(1360., 840.));
    ui.invoke_insert(0);
    for button in [PointerEventButton::Right, PointerEventButton::Middle] {
        let (x, y) = (ui.get_pan_x(), ui.get_pan_y());
        let position = LogicalPosition::new(610., 420.);
        ui.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        let position = LogicalPosition::new(646., 403.);
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        assert_eq!((ui.get_pan_x(), ui.get_pan_y()), (x + 36., y - 17.));
        ui.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        ui.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(650., 400.),
        });
        assert_eq!((ui.get_pan_x(), ui.get_pan_y()), (x + 36., y - 17.));
        assert!(ui.get_selection().node);
    }
}

#[test]
fn selection_delete_is_one_history_step() {
    let ui = window();
    ui.invoke_insert(0);
    let a = ui.get_selection();
    ui.invoke_insert(2);
    click(&ui, a.left + 20., a.top + 20., true);
    ui.invoke_command(Command::Remove);
    assert_eq!(ui.get_nodes(), 0);
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_nodes(), 2);
}

#[test]
fn text_box_allows_ink_only() {
    let ui = window();
    ui.invoke_insert(6);
    assert!(ui.get_selection().text_box);
    let ink = slint::Color::from_rgb_u8(38, 134, 235);
    for field in [Field::Fill, Field::Stroke] {
        ui.invoke_paint(field, ink);
        assert!(!ui.get_error().is_empty());
    }
    ui.invoke_edit(Field::Weight, "4".into());
    assert_eq!(ui.get_selection().weight, 0.);
    ui.invoke_paint(Field::Ink, ink);
    assert_eq!(ui.get_selection().ink, ink);
    ui.invoke_insert(0);
    assert!(!ui.get_selection().text_box);
}

#[test]
fn snap_uses_absolute_grid_coordinates_and_click_is_stationary() {
    let ui = window();
    ui.invoke_insert(0);
    ui.invoke_edit(Field::X, "13".into());
    ui.invoke_edit(Field::Y, "27".into());
    ui.set_grid(true);
    click(&ui, 43., 57., false);
    assert_eq!(ui.get_selection().left, 13.);
    ui.invoke_pointer(Gesture::Down, 43., 57., false);
    ui.invoke_pointer(Gesture::Drag, 61., 69., false);
    let step = ui.get_grid_spacing();
    let preview = ui.get_boxes().row_data(0).unwrap();
    assert_eq!((preview.left, preview.top), (2. * step, 2. * step));
    ui.invoke_pointer(Gesture::Up, 61., 69., false);
    let n = ui.get_selection();
    assert_eq!((n.left, n.top), (preview.left, preview.top));
    ui.invoke_pointer(Gesture::Down, n.left + n.w, n.top + n.h, false);
    ui.invoke_pointer(Gesture::Up, n.left + n.w + 13., n.top + n.h + 12., false);
    let resized = ui.get_selection();
    assert_eq!(
        (resized.left + resized.w, resized.top + resized.h),
        (200., 140.)
    );
}

fn send(ui: &EditorWindow, event: slint::platform::WindowEvent) {
    ui.window().dispatch_event(event);
}

fn tap(ui: &EditorWindow, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = slint::LogicalPosition::new(x, y);
    send(ui, WindowEvent::PointerMoved { position });
    send(
        ui,
        WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        },
    );
    send(
        ui,
        WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        },
    );
}

fn keys(ui: &EditorWindow, text: &str) {
    use slint::platform::WindowEvent;
    for c in text.chars() {
        let text: slint::SharedString = c.into();
        send(ui, WindowEvent::KeyPressed { text: text.clone() });
        send(ui, WindowEvent::KeyReleased { text });
    }
}

// In the Arabic window the inspector is on the left. Aim halfway through
// its 10 px footer padding, outside the Insert, Arrange and Theme buttons.
const EMPTY_RAIL: (&str, f32, f32) = ("rail", 5., 700.);

/// A place without a control, on the toolbar and in the side rail, does not take
/// the shortcuts away from the drawing.
#[test]
fn clicks_on_an_empty_place_leave_the_keys_to_the_drawing() {
    use slint::platform::{Key, WindowEvent};
    let ui = window();
    ui.window().set_size(slint::LogicalSize::new(1360., 840.));
    let control: slint::SharedString = Key::Control.into();
    for (place, x, y) in [("toolbar", 700., 60.), EMPTY_RAIL, ("caption", 32., 455.)] {
        // The first click and the ones after it can end differently.
        for time in 0..4 {
            ui.invoke_insert(0);
            assert_eq!(ui.get_nodes(), 1);
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(1));
            tap(&ui, x, y);
            assert_eq!(ui.get_nodes(), 1, "{place}, click {time}");
            let text = control.clone();
            send(&ui, WindowEvent::KeyPressed { text });
            keys(&ui, "z");
            let text = control.clone();
            send(&ui, WindowEvent::KeyReleased { text });
            assert_eq!(ui.get_nodes(), 0, "{place}, click {time}");
        }
    }
}

/// The label in the inspector goes on being written after such a click. The "d"
/// is also the shortcut that adds a diamond.
#[test]
fn clicks_on_an_empty_place_leave_the_keys_to_a_label() {
    use i_slint_backend_testing::{AccessibleRole, ElementHandle};
    // A new window is in Arabic. The places below are those of the test above.
    let ui = window();
    ui.window().set_size(slint::LogicalSize::new(1360., 840.));
    ui.invoke_insert(0);
    for (place, x, y) in [("toolbar", 700., 60.), EMPTY_RAIL, ("caption", 32., 455.)] {
        // The caption above the field has the same words.
        let field = ElementHandle::find_by_accessible_label(&ui, "تسمية الشكل")
            .find(|e| e.accessible_role() != Some(AccessibleRole::None))
            .expect("the field");
        let (p, s) = (field.absolute_position(), field.size());
        tap(&ui, p.x + s.width / 2., p.y + s.height / 2.);
        let wait = || {
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(1));
        };
        wait();
        keys(&ui, "ab");
        let label = ui.get_selection().label;
        assert!(label.contains("ab"), "{place}, before the click: {label:?}");
        for _ in 0..2 {
            wait();
            tap(&ui, x, y);
        }
        wait();
        keys(&ui, "cd");
        let label = ui.get_selection().label;
        assert!(label.contains("abcd"), "{place}: {label:?}");
        assert_eq!(ui.get_nodes(), 1, "{place}");
        ui.invoke_edit(Field::Label, "A".into());
    }
    // The drawing still gets the keys when the app gives them to it.
    ui.invoke_focus_editor();
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(1));
    keys(&ui, "d");
    assert_eq!(ui.get_nodes(), 2);
}

/// Moving the page with the mouse leaves the keys with the label that is being
/// written in the inspector.
#[test]
fn a_label_in_the_inspector_keeps_the_keys_while_the_page_is_moved() {
    use i_slint_backend_testing::{AccessibleRole, ElementHandle};
    use slint::{
        LogicalPosition,
        platform::{PointerEventButton, WindowEvent},
    };
    let ui = window();
    ui.window().set_size(slint::LogicalSize::new(1360., 840.));
    ui.invoke_insert(0);
    let wait = || {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(1));
    };
    let field = ElementHandle::find_by_accessible_label(&ui, "تسمية الشكل")
        .find(|e| e.accessible_role() != Some(AccessibleRole::None))
        .expect("the field");
    let (p, s) = (field.absolute_position(), field.size());
    tap(&ui, p.x + s.width / 2., p.y + s.height / 2.);
    let mut written = String::new();
    for (button, letters) in [
        (PointerEventButton::Middle, "cd"),
        (PointerEventButton::Right, "dc"),
    ] {
        wait();
        keys(&ui, "ab");
        written += "ab";
        let label = ui.get_selection().label;
        assert!(label.contains(&written), "before {button:?}: {label:?}");
        let pan = ui.get_pan_x();
        let (from, to) = (
            LogicalPosition::new(610., 420.),
            LogicalPosition::new(646., 403.),
        );
        for event in [
            WindowEvent::PointerMoved { position: from },
            WindowEvent::PointerPressed {
                position: from,
                button,
            },
            WindowEvent::PointerMoved { position: to },
            WindowEvent::PointerReleased {
                position: to,
                button,
            },
        ] {
            ui.window().dispatch_event(event);
        }
        assert_ne!(ui.get_pan_x(), pan, "{button:?}");
        wait();
        keys(&ui, letters);
        written += letters;
        let label = ui.get_selection().label;
        assert!(label.contains(&written), "{button:?}: {label:?}");
        assert_eq!(ui.get_nodes(), 1, "{button:?}");
    }
}

/// The one element with this accessible label.
fn element(ui: &EditorWindow, label: &str) -> i_slint_backend_testing::ElementHandle {
    let found: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(ui, label).collect();
    assert_eq!(found.len(), 1, "one element labelled {label:?}");
    found.into_iter().next().unwrap()
}

fn present(ui: &EditorWindow, label: &str) -> bool {
    i_slint_backend_testing::ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .is_some()
}

/// Press and release the left button in the middle of the labelled control.
fn press(ui: &EditorWindow, label: &str) {
    let e = element(ui, label);
    let (p, s) = (e.absolute_position(), e.size());
    tap(ui, p.x + s.width / 2., p.y + s.height / 2.);
}

/// Open the title-bar command field, type a query and run the first match.
fn run_command(ui: &EditorWindow, query: &str, by_keyboard: bool) {
    use slint::platform::{Key, WindowEvent};
    if by_keyboard {
        send(
            ui,
            WindowEvent::KeyPressed {
                text: Key::Control.into(),
            },
        );
        keys(ui, "k");
        send(
            ui,
            WindowEvent::KeyReleased {
                text: Key::Control.into(),
            },
        );
    } else {
        let field = if ui.get_rtl() {
            "بحث أو أمر سريع (Ctrl+K)"
        } else {
            "Search or run a command (Ctrl+K)"
        };
        press(ui, field);
    }
    keys(ui, query);
    keys(ui, &String::from(char::from(Key::Return)));
}

#[test]
fn title_bar_reaches_existing_commands() {
    use rosoom_slint::PaletteItem;
    let ui = window();
    ui.window().set_size(slint::LogicalSize::new(1360., 840.));
    // Every suite app is listed, and this one is always present.
    let installed = ui.get_installed();
    assert_eq!(installed.row_count(), 7);
    assert_eq!(installed.row_data(5), Some(true));
    // The command field runs existing editor commands, by click or Ctrl+K.
    run_command(&ui, "ellipse", false);
    assert_eq!(ui.get_nodes(), 1);
    run_command(&ui, "undo", true);
    assert_eq!(ui.get_nodes(), 0);
    run_command(&ui, "appearance", false);
    assert!(ui.get_dark());
    run_command(&ui, "english", true);
    assert!(!ui.get_rtl());
    run_command(&ui, "save as", false);
    assert!(ui.get_dialog_open());
    ui.set_dialog_open(false);

    // Click every title-bar control, in both directions. Window actions are
    // recorded, then run through the kit as in the app; launches are only
    // recorded, so no other app or browser starts from a test.
    let actions = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let (log, weak) = (actions.clone(), ui.as_weak());
    ui.on_chrome(move |a| {
        log.borrow_mut().push(a.to_string());
        maktab_kit::window::act(&weak.unwrap(), &a);
    });
    let log = actions.clone();
    ui.on_launch(move |i| log.borrow_mut().push(format!("launch{i}")));
    let take = || std::mem::take(&mut *actions.borrow_mut());
    for rtl in [true, false] {
        speak(rtl);
        let t = |ar: &'static str, en: &'static str| if rtl { ar } else { en };
        // Start from the canvas, like a user returning to the title bar.
        click(&ui, 300., 300., false);
        take();

        // File exposes both the template picker and Save As.
        press(&ui, t("ملف", "File"));
        assert!(present(
            &ui,
            t("جديد من قالب Ctrl+N", "New from template Ctrl+N")
        ));
        assert!(present(&ui, t("حفظ Ctrl+S", "Save Ctrl+S")));
        press(&ui, t("حفظ باسم Ctrl+Shift+S", "Save as Ctrl+Shift+S"));
        assert!(ui.get_dialog_open(), "File → Save as, rtl={rtl}");
        ui.set_dialog_open(false);

        let nodes = ui.get_nodes();
        // The command field opens the palette; Return runs the first match.
        press(
            &ui,
            t(
                "بحث أو أمر سريع (Ctrl+K)",
                "Search or run a command (Ctrl+K)",
            ),
        );
        assert!(
            present(&ui, t("اكتب أمرًا…", "Type a command…")),
            "palette, rtl={rtl}"
        );
        keys(&ui, t("بيضاوي", "ellipse"));
        keys(&ui, &String::from(char::from(slint::platform::Key::Return)));
        assert_eq!(ui.get_nodes(), nodes + 1, "palette command, rtl={rtl}");
        assert!(!present(&ui, t("اكتب أمرًا…", "Type a command…")));

        // Settings and Help stand where the theme and language buttons were.
        for old in ["المظهر", "Appearance", "عربي", "English"] {
            assert!(!present(&ui, old), "{old}, rtl={rtl}");
        }
        press(&ui, t("الإعدادات", "Settings"));
        let settings = maktab_kit::settings::window::<rosoom_slint::SettingsWindow>().unwrap();
        assert!(settings.window().is_visible(), "gear, rtl={rtl}");
        settings.hide().unwrap();
        press(&ui, t("المساعدة", "Help"));
        let help = maktab_kit::settings::window::<rosoom_slint::HelpWindow>().unwrap();
        assert!(help.window().is_visible(), "help, rtl={rtl}");
        help.hide().unwrap();

        // The app button opens the suite switcher; a pick goes to launch.
        let app = t(
            "رسوم · التبديل بين تطبيقات مكتب",
            "Rosoom · Switch Maktab apps",
        );
        press(&ui, app);
        assert!(
            present(
                &ui,
                t("التبديل بين تطبيقات مكتب", "Switch between Maktab apps")
            ),
            "switcher open, rtl={rtl}"
        );
        let nosos = t("نصوص", "Nosos");
        let row = i_slint_backend_testing::ElementRoot::root_element(&ui)
            .query_descendants()
            .match_predicate(move |e| e.accessible_label().is_some_and(|l| l.starts_with(nosos)))
            .find_first()
            .expect("Nosos row in the switcher");
        // The popup hangs 38px below the bar, 236px wide, flush with the
        // start zone; its elements report positions inside the popup.
        let (p, s) = (row.absolute_position(), row.size());
        let left = if rtl { 1360. - 10. - 236. } else { 10. };
        tap(&ui, left + p.x + s.width / 2., 38. + p.y + s.height / 2.);
        assert_eq!(take(), ["launch1"], "switcher pick, rtl={rtl}");

        // Window buttons, mirrored by direction: close at the window edge.
        let close = element(&ui, t("إغلاق", "Close")).absolute_position().x;
        let minimize = element(&ui, t("تصغير", "Minimize")).absolute_position().x;
        assert!(
            if rtl {
                close < minimize
            } else {
                close > minimize
            },
            "rtl={rtl}"
        );
        press(&ui, t("تصغير", "Minimize"));
        assert_eq!(take(), ["minimize"], "rtl={rtl}");
        press(&ui, t("تكبير", "Maximize"));
        assert_eq!(take(), ["maximize"], "rtl={rtl}");
        assert!(ui.window().is_maximized(), "maximize, rtl={rtl}");
        press(&ui, t("استعادة", "Restore"));
        assert_eq!(take(), ["maximize"], "rtl={rtl}");
        assert!(!ui.window().is_maximized(), "restore, rtl={rtl}");
        // Close goes through the close request, so unsaved changes still ask.
        press(&ui, t("إغلاق", "Close"));
        assert_eq!(take(), ["close"], "rtl={rtl}");
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));
        assert!(ui.get_confirm_close(), "unsaved prompt, rtl={rtl}");
        ui.set_confirm_close(false);

        // Empty bar space, between the start zone and the command field,
        // reports plain clicks; the kit pairs two into maximize.
        let field = element(
            &ui,
            t(
                "بحث أو أمر سريع (Ctrl+K)",
                "Search or run a command (Ctrl+K)",
            ),
        );
        let x = if rtl {
            field.absolute_position().x + field.size().width + 14.
        } else {
            field.absolute_position().x - 14.
        };
        tap(&ui, x, 20.);
        tap(&ui, x, 20.);
        assert_eq!(take(), ["click", "click"], "empty bar, rtl={rtl}");
        assert!(ui.window().is_maximized(), "double-click, rtl={rtl}");
        ui.window().set_maximized(false);
    }
    // The command field filters in either language and by shortcut.
    let items = slint::ModelRc::new(slint::VecModel::from(vec![
        PaletteItem {
            id: 0,
            ar: "تراجع".into(),
            en: "Undo".into(),
            keys: "Ctrl+Z".into(),
        },
        PaletteItem {
            id: 1,
            ar: "إضافة صفحة".into(),
            en: "Add page".into(),
            keys: "".into(),
        },
    ]));
    for (query, hits) in [("", 2), ("صفحة", 1), ("ctrl+z", 1), ("zoom", 0)] {
        assert_eq!(
            ui.invoke_filter_commands(items.clone(), query.into())
                .row_count(),
            hits,
            "{query}"
        );
    }
}

/// The optional directory adds external samples without redistributing them.
#[test]
fn save_corpus_round_trip_or_warning() {
    i_slint_backend_testing::init_no_event_loop();
    let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs")];
    if let Some(dir) = std::env::var_os("MAKTAB_SAVE_SAMPLES") {
        dirs.push(dir.into());
    }
    for dir in dirs {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let src = entry.path();
            let name = src.file_name().unwrap().to_str().unwrap();
            if name.ends_with(".drawio.svg") || name.ends_with(".drawio.png") {
                if let Ok(doc) =
                    rosoom_core::edit::DiagramSession::from_drawio(&fs::read(&src).unwrap())
                {
                    let xml = rosoom_core::write::write_drawio(&doc).unwrap();
                    assert_eq!(
                        rosoom_core::edit::DiagramSession::from_drawio(xml.as_bytes())
                            .unwrap()
                            .pages()
                            .len(),
                        doc.pages().len()
                    );
                }
                continue;
            }
            if name.starts_with("out-") || !name.ends_with(".drawio") {
                continue;
            }
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join(name);
            let bytes = std::fs::read(&src).unwrap();
            std::fs::write(&path, &bytes).unwrap();
            let Ok(ui) = editor(Some(&path)) else {
                println!("refused {name}");
                continue;
            };
            speak(false);
            ui.invoke_quick_save(false);
            let warning = ui.get_save_warning();
            if matches!(
                name,
                "risk.drawio" | "compressed.drawio" | "tooltips.drawio"
            ) {
                assert!(warning.is_empty(), "{name}: {warning}");
            }
            let output = std::fs::read(&path).unwrap();
            if warning.is_empty() {
                assert!(ui.get_error().is_empty(), "{name}: {}", ui.get_error());
                let before = rosoom_core::edit::DiagramSession::from_drawio(&bytes).unwrap();
                let after = rosoom_core::edit::DiagramSession::from_drawio(&output).unwrap();
                assert_eq!(before.pages(), after.pages(), "{name}");
                println!("retained {name}");
            } else {
                assert_eq!(output, bytes, "{name}");
                println!("warned {name}: {warning}");
                ui.invoke_quick_save(true);
                assert!(ui.get_error().is_empty(), "{name}: {}", ui.get_error());
                assert!(ui.get_save_warning().is_empty(), "{name}");
                if name == "compressed.drawio" {
                    assert!(std::fs::read_to_string(&path).unwrap().contains("#123456"));
                }
                ui.invoke_quick_save(false);
                assert!(ui.get_save_warning().is_empty(), "{name}");
            }
            // Reopen the writer's output as a new document and make a real edit.
            let second = editor(Some(&path)).unwrap();
            second.invoke_insert(0);
            assert!(second.get_dirty(), "{name}");
            second.invoke_quick_save(false);
            assert!(
                second.get_save_warning().is_empty(),
                "{name}: {}",
                second.get_save_warning()
            );
            assert!(!second.get_dirty(), "{name}");
        }
    }
}

#[test]
fn save_keeps_background_tooltip_and_unknown_styles() {
    i_slint_backend_testing::init_no_event_loop();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("test.drawio");
    let bytes=br##"<mxfile><diagram name="Plan"><mxGraphModel background="#123456"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" parent="1" vertex="1" value="Risk" tooltip="A &amp; B" style="opacity=30;unknownFeature=1;"><mxGeometry x="1" y="1" width="90" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"##;
    let plain = std::str::from_utf8(bytes)
        .unwrap()
        .replace("unknownFeature=1;", "");
    fs::write(&path, &plain).unwrap();
    let simple = editor(Some(&path)).unwrap();
    simple.invoke_quick_save(false);
    assert!(simple.get_save_warning().is_empty() && simple.get_error().is_empty());
    let read = |data: &[u8]| rosoom_core::edit::DiagramSession::from_drawio(data).unwrap();
    assert_eq!(
        read(plain.as_bytes()).pages(),
        read(&fs::read(&path).unwrap()).pages()
    );
    fs::write(&path, bytes).unwrap();
    let ui = editor(Some(&path)).unwrap();
    ui.invoke_insert(0);
    ui.invoke_quick_save(false);
    assert!(ui.get_save_warning().is_empty() && ui.get_error().is_empty());
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("unknownFeature=1;"));
    assert!(saved.contains(r#"tooltip="A &amp; B""#));
    assert_eq!(
        read(saved.as_bytes()).pages()[0].background.as_deref(),
        Some("#123456")
    );
}

#[test]
fn an_unsafe_table_edit_is_refused_in_both_languages_before_save() {
    i_slint_backend_testing::init_no_event_loop();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("cells.drawio");
    let bytes = br#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" parent="1" vertex="1" value="&lt;table&gt;&lt;tr&gt;&lt;td&gt;&lt;b&gt;To do&lt;/b&gt;&lt;/td&gt;&lt;td&gt;One&lt;/td&gt;&lt;/tr&gt;&lt;/table&gt;" style="html=1;"><mxGeometry x="100" y="100" width="140" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#;
    fs::write(&path, bytes).unwrap();
    let ui = editor(Some(&path)).unwrap();
    click(&ui, 140., 130., false);
    assert_eq!(ui.get_selection().label_holds, 1);
    for (rtl, hint) in [(false, "one cell"), (true, "خلية")] {
        speak(rtl);
        ui.invoke_edit(Field::Label, "To do\nOne".into());
        assert!(ui.get_error().contains(hint), "{}", ui.get_error());
        assert_eq!(ui.get_selection().label, "To do One");
        assert!(!ui.get_dirty() && !ui.get_can_undo());
    }
    speak(false);
    ui.invoke_edit(Field::Label, "To do Two".into());
    assert!(ui.get_error().is_empty() && ui.get_can_undo());
    ui.invoke_quick_save(false);
    assert!(ui.get_save_warning().is_empty());
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("&lt;table") && saved.contains("Two"));
}

#[test]
fn only_warn_when_edited_formatting_would_be_lost() {
    i_slint_backend_testing::init_no_event_loop();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("formatted.drawio");
    let bytes = br#"<mxfile custom="data"><diagram name="Plan"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" parent="1" vertex="1" value="&lt;b&gt;Risk&lt;/b&gt;&lt;hr&gt;One" style="html=1;"><mxGeometry x="100" y="100" width="90" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;
    fs::write(&path, bytes).unwrap();
    let ui = editor(Some(&path)).unwrap();
    speak(false);
    ui.invoke_quick_save(false);
    assert!(ui.get_save_warning().is_empty() && ui.get_error().is_empty());
    let baseline = fs::read_to_string(&path).unwrap();
    assert!(baseline.contains(r#"<mxfile host="Rosoom" custom="data">"#));
    assert!(baseline.contains("&lt;b&gt;Risk"));
    click(&ui, 140., 130., false);
    ui.invoke_edit(Field::Label, "Risk\nTwo".into());
    assert!(!ui.get_label_formatting_lost());
    // The line between the two parts goes.
    ui.invoke_edit(Field::Label, "Risk Two".into());
    ui.invoke_quick_save(false);
    assert!(ui.get_save_warning().contains("formatting"));
    assert!(ui.get_dirty());
    speak(true);
    ui.invoke_quick_save(false);
    assert!(ui.get_save_warning().contains("تنسيقه"));
    assert_eq!(fs::read_to_string(&path).unwrap(), baseline);
    ui.invoke_quick_save(true);
    assert!(!ui.get_dirty() && ui.get_can_undo());
    ui.invoke_quick_save(false);
    assert!(ui.get_save_warning().is_empty() && ui.get_error().is_empty());
}

#[test]
fn guides_snap_preview_and_commit_and_can_be_disabled() {
    let ui = window();
    ui.invoke_insert(1);
    ui.invoke_edit(Field::X, "100".into());
    ui.invoke_edit(Field::Y, "110".into());
    ui.invoke_insert(1);
    ui.invoke_edit(Field::X, "300".into());
    ui.invoke_edit(Field::Y, "290".into());
    ui.invoke_pointer(Gesture::Down, 340., 330., false);
    ui.invoke_pointer(Gesture::Drag, 142., 330., false);
    assert!(ui.get_guide_x() >= 0.);
    assert_eq!(ui.get_boxes().row_data(0).unwrap().left, 100.);
    ui.invoke_pointer(Gesture::Up, 142., 330., false);
    assert_eq!(ui.get_selection().left, 100.);
    assert!(ui.get_guide_x() < 0.);
    ui.set_guides(false);
    ui.invoke_pointer(Gesture::Down, 140., 330., false);
    ui.invoke_pointer(Gesture::Up, 142., 330., false);
    assert_eq!(ui.get_selection().left, 102.);
}

#[test]
fn layer_controls_and_two_line_labels() {
    let ui = window();
    ui.invoke_layer_action(1, 0, "Review".into());
    assert_eq!(ui.get_layer(), 1);
    ui.invoke_insert(1);
    ui.invoke_edit(Field::Title, "Request".into());
    ui.invoke_edit(Field::Subtitle, "Purchasing".into());
    ui.invoke_edit(Field::Outline, "#238899".into());
    ui.invoke_edit(Field::Radius, "12".into());
    let original = ui.get_selection();
    assert_eq!(original.label, "Request\nPurchasing");
    assert_eq!(original.outline, "#238899");
    assert_eq!(original.radius, 12.);
    ui.invoke_layer_action(1, 2, "".into());
    ui.invoke_insert(0);
    assert_eq!(ui.get_nodes(), 1);
    click(&ui, original.left + 30., original.top + 30., false);
    assert!(!ui.get_selection().node);
    ui.invoke_layer_action(1, 2, "".into());
    ui.invoke_layer_action(1, 1, "".into());
    click(&ui, original.left + 30., original.top + 30., false);
    assert!(!ui.get_selection().node);
    ui.invoke_command(Command::Undo);
    click(&ui, original.left + 30., original.top + 30., false);
    assert_eq!(ui.get_selection().label, original.label);
}

#[test]
fn zoom_tracks_physical_raster_and_logical_diagram_scale() {
    use slint::{
        PhysicalSize,
        platform::{Key, WindowEvent},
    };
    i_slint_backend_testing::init_no_event_loop();
    let ui = editor(Some(std::path::Path::new(
        "../docs/Contract_approval.drawio",
    )))
    .unwrap();
    ui.show().unwrap();
    for (width, height, percent, raster_width) in [(1440, 900, 95, 962), (1024, 700, 54, 546)] {
        ui.window().set_size(PhysicalSize::new(width, height));
        ui.invoke_fit();
        // This backend has no event loop to deliver the asynchronous fit.
        // Render the final geometry now. zoom_worker tests interactive delivery.
        ui.set_zoom_preview(false);
        ui.invoke_refresh_view();
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(10));
        assert_eq!(ui.get_zoom_percent(), percent);
        assert_eq!(ui.get_frame().size().width, raster_width);
        ui.invoke_step_zoom(0.1);
        assert!((ui.get_zoom_percent() as f32 - percent as f32 * 1.25).abs() < 2.);
        ui.invoke_step_zoom(-0.1);
        assert_eq!(ui.get_zoom_percent(), percent);
        send(
            &ui,
            WindowEvent::KeyPressed {
                text: Key::Control.into(),
            },
        );
        keys(&ui, "0");
        send(
            &ui,
            WindowEvent::KeyReleased {
                text: Key::Control.into(),
            },
        );
        assert_eq!(ui.get_zoom_percent(), 100);
        assert_eq!(ui.get_scale(), 1.);
    }
}

#[test]
fn same_file_keeps_layer_names_visibility_locks_and_membership() {
    use rosoom_core::edit::DiagramSession;
    let ui = window();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layers.drawio");
    ui.invoke_insert(0);
    ui.invoke_layer_action(1, 0, "Review".into());
    ui.invoke_insert(1);
    ui.invoke_layer_action(1, 2, "".into());
    ui.invoke_layer_action(1, 1, "".into());
    ui.invoke_write_file(path.to_str().unwrap().into(), false);
    let read = || DiagramSession::from_drawio(&fs::read(&path).unwrap()).unwrap();
    let before = read();
    assert_eq!(before.pages()[0].layers[1].name, "Review");
    assert!(before.pages()[0].layers[1].hidden && before.pages()[0].layers[1].locked);
    let reopened = editor(Some(&path)).unwrap();
    reopened.invoke_command(Command::AddPage);
    reopened.invoke_quick_save(false);
    assert!(
        reopened.get_save_warning().is_empty(),
        "{}",
        reopened.get_save_warning()
    );
    assert!(!reopened.get_dirty(), "{}", reopened.get_error());
    let after = read();
    assert_eq!(after.pages().len(), 2);
    assert_eq!(before.pages()[0], after.pages()[0]);
}

#[test]
fn zoom_clips_at_native_resolution_across_monitors() {
    use slint::{PhysicalSize, platform::WindowEvent};
    i_slint_backend_testing::init_no_event_loop();
    let path = std::env::temp_dir().join(format!("zoom-test-{}.drawio", std::process::id()));
    fs::write(
        &path,
        r##"<mxGraphModel pageWidth="1010" pageHeight="700"><root>
        <mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="2" parent="1" vertex="1" style="fillColor=#ff0000;strokeColor=none;">
        <mxGeometry x="481" y="330" width="48" height="40" as="geometry"/>
        </mxCell></root></mxGraphModel>"##,
    )
    .unwrap();
    let ui = editor(Some(&path)).unwrap();
    fs::remove_file(path).unwrap();
    ui.show().unwrap();
    click(&ui, 505., 350., false);
    for dpi in [1., 1.25, 1.5, 2.] {
        ui.window()
            .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: dpi });
        for (zoom, pan, width) in [
            (0.1, 0., 1024.),
            (1., 0., 1100.),
            (1.924, 73.25, 1440.),
            (8., -48.5, 1024.),
            (8., 65., 1152.),
        ] {
            let size = PhysicalSize::new((width * dpi) as u32, (720. * dpi) as u32);
            ui.window().set_size(size);
            ui.window().dispatch_event(WindowEvent::Resized {
                size: size.to_logical(dpi),
            });
            ui.set_zoom(zoom);
            ui.set_pan_x(pan);
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(10));
            let scale = dpi * zoom;
            let page = (1010. * scale).round();
            let stage = (width - 406.) * dpi;
            let offset = ((stage - page) / 2. + pan * dpi).round();
            let left = (-offset).max(0.);
            let visible = page.min(stage.round() - offset) - left;
            let tile = ui.get_tiles().row_data(0).unwrap();
            let crop = ui.get_crop();
            assert_eq!(crop.left, left as i32);
            assert_eq!(crop.w, visible as i32);
            assert!(tile.left <= crop.left && tile.top <= crop.top);
            assert!(tile.left + tile.art.size().width as i32 >= crop.left + crop.w);
            assert!(tile.top + tile.art.size().height as i32 >= crop.top + crop.h);
            let selection = ui.get_boxes().row_data(0).unwrap();
            // Measure the rendered shape independently of the overlay. Half
            // coverage locates the edge to the nearest physical pixel.
            let pixels = tile.art.to_rgba8_premultiplied().unwrap();
            let row = pixels
                .as_slice()
                .chunks_exact(pixels.width() as usize)
                .nth(pixels.height() as usize / 2)
                .unwrap();
            let start = row.iter().position(|p| p.a >= 128).unwrap();
            let end = row.iter().rposition(|p| p.a >= 128).unwrap() + 1;
            for (edge, actual) in [(selection.left, start), (selection.left + selection.w, end)] {
                let frame = edge * ui.get_scale() * dpi;
                assert!(
                    (frame - (actual as f32 + tile.left as f32)).abs() <= 0.501,
                    "zoom {zoom} at {dpi}: expected {frame}, got {actual} + {}",
                    tile.left
                );
            }
        }
    }
}

#[test]
fn pan_reuses_tiles_until_the_view_leaves_the_margin() {
    let ui = window();
    ui.window().set_size(slint::PhysicalSize::new(1440, 900));
    ui.set_zoom(8.);
    let pan = |x| {
        ui.set_pan_x(x);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(17));
        ui.get_tiles()
    };
    let initial = pan(0.);
    assert!(initial == pan(64.));
    assert!(initial != pan(400.));
}

#[test]
fn cached_pixels_follow_document_history_page_theme_language_and_scale() {
    let ui = window();
    ui.window().set_size(slint::PhysicalSize::new(1024, 700));
    ui.invoke_refresh_view();
    let mut last = ui.get_tiles();
    let mut replaced = |label| {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(10));
        let current = ui.get_tiles();
        assert!(last != current, "stale pixels after {label}");
        last = current;
    };
    ui.invoke_insert(0);
    replaced("edit");
    ui.invoke_command(Command::Undo);
    replaced("undo");
    ui.invoke_command(Command::Redo);
    replaced("redo");
    ui.invoke_toggle_theme();
    replaced("theme");
    ui.invoke_toggle_language();
    replaced("language");
    ui.invoke_command(Command::AddPage);
    replaced("add page");
    ui.invoke_switch_page(0);
    replaced("switch page");
    ui.set_zoom(2.);
    replaced("scale");
}

#[test]
fn cloud_panel_keeps_the_active_layer_and_rejects_locked_placement() {
    let ui = window();
    ui.invoke_layer_action(1, 0, "Operations".into());
    assert_eq!(ui.get_layer(), 1);
    ui.set_cloud_open(true);
    for query in ["kubernetes pod", "s3"] {
        ui.invoke_search_cloud(query.into());
        assert!(ui.get_cloud_tiles().row_count() > 0);
        ui.invoke_place_cloud(0);
        assert!(ui.get_error().is_empty());
        assert!(ui.get_cloud_open());
        assert_eq!(ui.get_layer(), 1);
    }
    assert_eq!(ui.get_nodes(), 2);
    ui.invoke_layer_action(1, 2, Default::default());
    ui.invoke_place_cloud(0);
    assert!(!ui.get_error().is_empty());
    assert_eq!(ui.get_nodes(), 2);
}

#[test]
fn only_official_logos_ignore_rotation_in_a_mixed_selection() {
    i_slint_backend_testing::init_no_event_loop();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/orders-en.drawio");
    let doc =
        rosoom_core::edit::DiagramSession::from_drawio(&std::fs::read(&path).unwrap()).unwrap();
    let point = |name: &str| {
        doc.pages()[0]
            .nodes
            .iter()
            .find(|n| n.label == name)
            .unwrap()
            .bounds
            .center()
    };
    let (x, y) = point("Pod 01");
    let (a, b) = point("Customers");
    let ui = editor(Some(&path)).unwrap();
    click(&ui, x, y, false);
    assert!(ui.get_selection().official_logo);
    assert_eq!(
        ui.get_selection().resource_type.as_str(),
        "Kubernetes · Pod"
    );
    ui.invoke_edit(Field::Rotation, "30".into());
    assert_eq!(ui.get_selection().angle, 0.);
    click(&ui, a, b, false);
    click(&ui, x, y, true);
    assert!(!ui.get_selection().official_logo);
    ui.invoke_edit(Field::Rotation, "30".into());
    assert_eq!(ui.get_selection().angle, 30.);
    click(&ui, x, y, false);
    assert_eq!(ui.get_selection().angle, 0.);
    click(&ui, a, b, false);
    assert_eq!(ui.get_selection().angle, 30.);
    ui.invoke_command(Command::Undo);
    click(&ui, a, b, false);
    assert_eq!(ui.get_selection().angle, 0.);
}

#[test]
fn arrange_and_theme_commands_preview_cancel_and_undo() {
    use slint::platform::Key;
    let ui = window();
    speak(false);
    let key = |k: Key| keys(&ui, &String::from(char::from(k)));
    run_command(&ui, "arrange", true);
    assert!(ui.get_design_open() && ui.get_design_message().contains("Nothing to arrange"));
    key(Key::Escape);
    assert!(!ui.get_design_open() && !ui.get_dirty());
    ui.invoke_insert(0);
    ui.invoke_insert(1);
    ui.invoke_command(Command::Select);
    let dir = std::env::temp_dir().join(format!("rosoom-design-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let save = |name: &str| {
        let file = dir.join(name);
        ui.invoke_write_file(file.to_str().unwrap().into(), true);
        let data = fs::read(&file).unwrap();
        fs::remove_file(file).unwrap();
        data
    };
    let initial = save("before.drawio");
    ui.invoke_open_design(false);
    keys(&ui, "t");
    assert!(ui.get_design_open());
    assert!(ui.get_design_message().contains("person"));
    key(Key::Escape);
    assert_eq!(initial, save("team-without-person.drawio"));
    for (theme, query) in [(false, "arrange"), (true, "diagram theme")] {
        run_command(&ui, query, true);
        assert!(
            ui.get_design_open() && ui.get_design_message().is_empty(),
            "{}",
            ui.get_design_message()
        );
        assert_eq!(ui.get_design_theme(), theme);
        key(Key::DownArrow);
        assert_eq!(ui.get_design_index(), 1);
        key(Key::Escape);
        assert!(!ui.get_design_open());
        assert_eq!(initial, save(&format!("cancel-{theme}.drawio")));
        ui.invoke_open_design(theme);
        key(Key::Return);
        assert!(!ui.get_design_open(), "{}", ui.get_design_message());
        assert_ne!(initial, save(&format!("after-{theme}.drawio")));
        ui.invoke_command(Command::Undo);
        assert_eq!(initial, save(&format!("undo-{theme}.drawio")));
    }
    run_command(&ui, "auto layout", true);
    assert!(!ui.get_design_open());
    assert!(ui.get_route_status().contains("Layered flow"));
    ui.invoke_command(Command::Undo);
    assert_eq!(initial, save("undo-auto.drawio"));
    for text in ["A", " "] {
        use slint::platform::WindowEvent;
        for key in [Key::Control, Key::Shift] {
            send(&ui, WindowEvent::KeyPressed { text: key.into() });
        }
        keys(&ui, text);
        for key in [Key::Shift, Key::Control] {
            send(&ui, WindowEvent::KeyReleased { text: key.into() });
        }
        assert_ne!(initial, save("shortcut.drawio"));
        ui.invoke_command(Command::Undo);
        assert_eq!(initial, save("shortcut-undo.drawio"));
    }
    ui.invoke_open_design(false);
    key(Key::UpArrow);
    assert_eq!(ui.get_design_index(), 11);
    for direction in [1, 2, 3, 0] {
        keys(&ui, "d");
        assert_eq!(ui.get_layout_direction(), direction);
    }
    key(Key::Escape);
    ui.invoke_open_design(false);
    for index in 5..=10 {
        ui.invoke_preview_design(index, false);
        assert_eq!(ui.get_design_index(), index);
    }
    ui.invoke_preview_design(8, false);
    keys(&ui, "b");
    assert!(!ui.get_layout_balanced());
    keys(&ui, "s");
    assert_eq!(ui.get_layout_spacing(), 64);
    keys(&ui, "d");
    assert_eq!(ui.get_layout_direction(), 1);
    keys(&ui, "c");
    assert!(ui.get_layout_contents());
    ui.invoke_preview_design(5, false);
    key(Key::Return);
    assert!(!ui.get_design_open());
    let circle = save("circle.drawio");
    assert_ne!(circle, initial);
    ui.invoke_command(Command::Undo);
    assert_eq!(save("undo-circle.drawio"), initial);
    ui.invoke_open_design(false);
    keys(&ui, "s");
    key(Key::Escape);
    run_command(&ui, "repeat last layout", true);
    assert_eq!(save("repeat.drawio"), circle);
    ui.invoke_command(Command::Undo);
    speak(true);
    run_command(&ui, "ترتيب الأشكال", true);
    assert!(ui.get_design_open());
    assert_eq!(ui.get_design_index(), 1);
    ui.invoke_preview_design(3, false);
    assert_eq!(ui.get_layout_direction(), 1);
    keys(&ui, "يي");
    assert_eq!(ui.get_layout_direction(), 3);
    key(Key::Return);
    assert!(ui.get_route_status().contains("من الأسفل إلى الأعلى"));
    ui.invoke_command(Command::Undo);
    ui.invoke_open_design(false);
    ui.invoke_preview_design(8, false);
    assert_eq!(ui.get_layout_direction(), 1);
    keys(&ui, "س");
    assert_eq!(ui.get_layout_spacing(), 64);
    key(Key::Escape);
    run_command(&ui, "ألوان المخطط", true);
    assert!(ui.get_design_theme() && ui.get_design_open());
    key(Key::Escape);
    fs::remove_dir(dir).unwrap();
}

#[test]
fn template_picker_preserves_unsaved_changes_until_confirmed() {
    let ui = window();
    speak(false);
    ui.invoke_insert(0);
    run_command(&ui, "new from template", true);
    assert!(ui.get_templates_open());
    assert!(ui.get_template_cards().row_count() >= 6);
    assert_eq!(ui.get_template_cards().row_data(0).unwrap().index, 0);
    ui.invoke_search_templates("شبكة هجينة".into(), 0);
    let cards = ui.get_template_cards();
    assert_eq!(cards.row_count(), 1);
    let hybrid = cards.row_data(0).unwrap();
    assert!(hybrid.art.size().width > 0);
    ui.invoke_choose_template(hybrid.index, false);
    assert!(ui.get_templates_open() && ui.get_can_undo());
    ui.invoke_choose_template(hybrid.index, true);
    assert!(!ui.get_templates_open() && ui.get_dirty() && !ui.get_can_undo());
    assert!(ui.get_doc_name().is_empty());
    assert_eq!(ui.get_route_status(), "Template opened");
    speak(true);
    run_command(&ui, "جديد من قالب", true);
    assert!(ui.get_templates_open());
    ui.invoke_search_templates("pipeline".into(), 1);
    let c = ui.get_template_cards().row_data(0).unwrap();
    assert_eq!(c.title, "مسار البيانات");
    ui.invoke_search_templates("pipeline".into(), 2);
    assert_eq!(ui.get_template_cards().row_count(), 0);
}

#[test]
fn network_keyboard_library() {
    use slint::platform::{Key, WindowEvent};
    let ui = window();
    speak(true);
    ui.window().set_size(slint::LogicalSize::new(1440., 900.));
    press(&ui, "كل الأشكال");
    press(&ui, "البحث في الأشكال");
    keys(&ui, "firewall");
    assert_eq!(
        ui.get_shape_tiles().row_data(0).unwrap().key.as_str(),
        "netFirewall"
    );
    send(
        &ui,
        WindowEvent::KeyPressed {
            text: Key::Return.into(),
        },
    );
    send(
        &ui,
        WindowEvent::KeyReleased {
            text: Key::Return.into(),
        },
    );
    assert_eq!(ui.get_selection().resource_type.as_str(), "جدار حماية");
    assert!(ui.get_selection_text().contains("جدار حماية"));
}

#[test]
fn shape_library_search_insert_drop_and_recent() {
    use slint::{
        LogicalPosition, LogicalSize,
        platform::{Key, PointerEventButton, WindowEvent},
    };
    let ui = window();
    speak(false);
    ui.window().set_size(LogicalSize::new(1440., 900.));
    press(&ui, "All shapes");
    let count = rosoom_core::panel::search("", None, &[], &[]).len();
    assert_eq!(ui.get_shape_tiles().row_count(), count);
    assert!(
        ui.get_shape_tiles()
            .iter()
            .all(|tile| tile.art.size().width > 0)
    );
    assert!(ui.get_shape_groups().row_count() >= 8);
    press(&ui, "Triangle");
    assert_eq!(ui.get_selection().resource_type.as_str(), "Triangle");
    assert_eq!(
        ui.get_shape_tiles().row_data(0).unwrap().key.as_str(),
        "triangle"
    );
    let e = element(&ui, "Ellipse");
    let p = e.absolute_position();
    let button = PointerEventButton::Left;
    let position = LogicalPosition::new(p.x + 25., p.y + 24.);
    send(&ui, WindowEvent::PointerMoved { position });
    send(&ui, WindowEvent::PointerPressed { position, button });
    let position = LogicalPosition::new(674., 454.);
    send(&ui, WindowEvent::PointerMoved { position });
    send(&ui, WindowEvent::PointerReleased { position, button });
    let n = ui.get_selection();
    assert_eq!(ui.get_nodes(), 2);
    assert!((n.left + n.w / 2. - (position.x - ui.get_sheet_x()) / ui.get_scale()).abs() < 1.);
    assert!((n.top + n.h / 2. - (position.y - ui.get_sheet_y()) / ui.get_scale()).abs() < 1.);
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_nodes(), 1);
    speak(true);
    press(&ui, "البحث في الأشكال");
    keys(&ui, "circle");
    assert_eq!(
        ui.get_shape_tiles().row_data(0).unwrap().key.as_str(),
        "ellipse"
    );
    send(
        &ui,
        WindowEvent::KeyPressed {
            text: Key::Return.into(),
        },
    );
    send(
        &ui,
        WindowEvent::KeyReleased {
            text: Key::Return.into(),
        },
    );
    assert_eq!(ui.get_nodes(), 2);
    ui.invoke_search_shapes("قاعده بيانات".into());
    assert_eq!(
        ui.get_shape_tiles().row_data(0).unwrap().key.as_str(),
        "cylinder3"
    );
    ui.invoke_layer_action(0, 2, Default::default());
    ui.invoke_place_shape("triangle".into(), false, 0., 0.);
    assert!(!ui.get_error().is_empty());
    assert_eq!(ui.get_nodes(), 2);
}

#[test]
fn a_new_shape_has_its_own_size_and_name() {
    let ui = window();
    for (key, w, h, en, ar) in [
        ("mxgraph.basic.heart", 100., 100., "Heart", "قلب"),
        ("actor", 60., 80., "Person", "شخص"),
        ("line", 160., 10., "Straight line", "خط مستقيم"),
    ] {
        speak(false);
        ui.invoke_place_shape(key.into(), false, 0., 0.);
        let s = ui.get_selection();
        assert_eq!((s.w, s.h), (w, h), "{key}");
        assert_eq!(s.resource_type.as_str(), en);
        ui.invoke_command(Command::Undo);
        speak(true);
        ui.invoke_place_shape(key.into(), true, 300., 200.);
        let s = ui.get_selection();
        assert_eq!((s.w, s.h), (w, h), "{key}");
        assert_eq!(s.resource_type.as_str(), ar);
        ui.invoke_command(Command::Undo);
    }
    assert_eq!(ui.get_nodes(), 0);
}

#[test]
fn selection_rectangle_multimove_alt_drag_and_groups() {
    let ui = window();
    ui.window().set_size(slint::PhysicalSize::new(1440, 900));
    ui.set_guides(false);
    for (x, y) in [("100", "100"), ("350", "100"), ("620", "350")] {
        ui.invoke_insert(0);
        ui.invoke_edit(Field::X, x.into());
        ui.invoke_edit(Field::Y, y.into());
    }
    let select = |x, y, w, h, shift| {
        ui.invoke_pointer(Gesture::Down, x, y, shift);
        ui.invoke_pointer(Gesture::Drag, x + w, y + h, shift);
        assert!(ui.get_marquee().w > 0.);
        ui.invoke_pointer(Gesture::Up, x + w, y + h, shift);
        assert_eq!(ui.get_marquee().w, 0.);
    };
    select(50., 50., 260., 180., false);
    assert_eq!(ui.get_boxes().row_count(), 1);
    select(320., 50., 240., 180., true);
    assert_eq!(ui.get_boxes().row_count(), 2);
    ui.invoke_pointer(Gesture::Down, 150., 140., false);
    ui.invoke_pointer(Gesture::Drag, 170., 160., false);
    assert_eq!(ui.get_boxes().row_count(), 2);
    ui.invoke_pointer(Gesture::Up, 170., 160., false);
    assert_eq!(ui.get_boxes().row_data(0).unwrap().left, 120.);
    assert_eq!(ui.get_boxes().row_data(1).unwrap().left, 370.);
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_boxes().row_data(0).unwrap().left, 100.);
    ui.invoke_command(Command::Group);
    assert_eq!(ui.get_boxes().row_count(), 1);
    ui.invoke_command(Command::Ungroup);
    assert_eq!(ui.get_boxes().row_count(), 2);
    ui.set_duplicate_drag(true);
    ui.invoke_pointer(Gesture::Down, 150., 140., false);
    ui.invoke_pointer(Gesture::Up, 150., 360., false);
    ui.set_duplicate_drag(false);
    assert_eq!(ui.get_nodes(), 5);
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_nodes(), 3);
    ui.invoke_command(Command::SelectAll);
    assert_eq!(ui.get_boxes().row_count(), 3);
    ui.invoke_command(Command::Duplicate);
    assert_eq!(ui.get_nodes(), 6);
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_nodes(), 3);
}

#[test]
fn right_click_preserves_selection_and_menu_availability() {
    use slint::platform::{PointerEventButton, WindowEvent};
    let ui = window();
    ui.window().set_size(slint::PhysicalSize::new(1440, 900));
    ui.on_can_paste(|| false);
    for x in ["100", "350"] {
        ui.invoke_insert(0);
        ui.invoke_edit(Field::X, x.into());
        ui.invoke_edit(Field::Y, "100".into());
    }
    ui.invoke_edit(Field::Outline, "#312345".into());
    ui.invoke_command(Command::SelectAll);
    assert!(ui.get_selection().multiple);
    assert!(ui.get_selection().outline.is_empty());
    ui.invoke_edit(Field::Outline, "#123456".into());
    assert_eq!(ui.get_selection().outline.as_str(), "#123456");
    ui.invoke_command(Command::Undo);
    assert!(ui.get_selection().outline.is_empty());
    ui.invoke_edit(Field::X, "110".into());
    assert_eq!(ui.get_boxes().row_data(1).unwrap().left, 360.);
    let position = slint::LogicalPosition::new(
        ui.get_sheet_x() + 145. * ui.get_scale(),
        ui.get_sheet_y() + 120. * ui.get_scale(),
    );
    let button = PointerEventButton::Right;
    send(&ui, WindowEvent::PointerMoved { position });
    send(&ui, WindowEvent::PointerPressed { position, button });
    send(&ui, WindowEvent::PointerReleased { position, button });
    assert_eq!(ui.get_boxes().row_count(), 2);
    assert!(!ui.invoke_action_enabled(2));
    assert!(ui.invoke_action_enabled(4));
    assert!(!ui.invoke_action_enabled(5));
    keys(&ui, &String::from(char::from(slint::platform::Key::Escape)));
    ui.invoke_command(Command::Group);
    assert!(!ui.invoke_action_enabled(4));
    assert!(ui.invoke_action_enabled(5));
}

#[test]
fn rotated_guides_use_visible_edges_on_both_sides() {
    let ui = window();
    for (x, y) in [("20", "50"), ("150", "250")] {
        ui.invoke_insert(0);
        for (field, value) in [
            (Field::X, x),
            (Field::Y, y),
            (Field::Width, "80"),
            (Field::Height, "40"),
        ] {
            ui.invoke_edit(field, value.into());
        }
    }
    ui.invoke_edit(Field::Rotation, "90".into());
    ui.invoke_pointer(Gesture::Down, 60., 70., false);
    ui.invoke_pointer(Gesture::Drag, 111., 70., false);
    assert!(ui.get_guide_x() < 0.);
    ui.invoke_pointer(Gesture::Drag, 129., 70., false);
    assert!((ui.get_guide_x() - 170.).abs() < 0.01);
    ui.invoke_pointer(Gesture::Up, 129., 70., false);
    assert!((ui.get_selection().left - 90.).abs() < 0.01);
    ui.invoke_pointer(Gesture::Down, 190., 270., false);
    ui.invoke_pointer(Gesture::Drag, 191., 270., false);
    assert!((ui.get_guide_x() - 170.).abs() < 0.01);
    ui.invoke_pointer(Gesture::Up, 191., 270., false);
    assert!((ui.get_selection().left - 150.).abs() < 0.01);
}

#[test]
fn rotation_is_unavailable_for_mixed_groups() {
    let ui = window();
    ui.invoke_insert(0);
    ui.invoke_insert(1);
    ui.invoke_command(Command::SelectAll);
    ui.invoke_command(Command::Group);
    ui.invoke_insert(2);
    ui.invoke_command(Command::SelectAll);
    assert!(ui.get_selection().has_group);
    assert_eq!(ui.get_boxes().row_count(), 2);
    ui.invoke_edit(Field::Rotation, "30".into());
    assert_eq!(ui.get_selection().angle, 0.);
    assert!(ui.get_boxes().iter().all(|b| b.angle == 0.));
}

#[test]
fn open_template_from_shape_catalog_then_return_to_cloud() {
    let ui = window();
    speak(false);
    ui.window().set_size(slint::LogicalSize::new(1440., 900.));
    press(&ui, "All shapes");
    assert!(ui.get_library_open() && ui.get_cloud_open());
    press(&ui, "File");
    press(&ui, "New from template Ctrl+N");
    assert!(ui.get_templates_open());
    assert!(!ui.get_library_open() && !ui.get_cloud_open());
    ui.invoke_search_templates("Hybrid network".into(), 0);
    let card = ui.get_template_cards().row_data(0).unwrap();
    ui.invoke_choose_template(card.index, false);
    assert!(!ui.get_templates_open());
    assert!(ui.get_dirty() && ui.get_doc_name().is_empty());
    let nodes = ui.get_nodes();
    assert!(nodes > 0);
    press(&ui, "Cloud");
    assert!(ui.get_cloud_open() && !ui.get_library_open());
    ui.invoke_search_cloud("kubernetes pod".into());
    assert!(ui.get_cloud_tiles().row_count() > 0);
    assert_eq!(ui.get_nodes(), nodes);
}

#[test]
fn planning_starters_are_searchable_in_both_languages() {
    let ui = window();
    speak(true);
    ui.invoke_open_templates();
    assert!(ui.get_has_planning());
    let titles = |group| {
        ui.invoke_search_templates(Default::default(), group);
        ui.get_template_cards()
            .iter()
            .map(|c| c.title.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        &titles(0)[1..10],
        &[
            "مخطط انسيابي",
            "الهيكل التنظيمي",
            "خريطة ذهنية",
            "خط زمني",
            "مسارات العمل",
            "قاعدة بيانات",
            "مخطط الفئات",
            "مخطط التسلسل",
            "مسقط أفقي"
        ]
    );
    assert_eq!(titles(2)[0], "تطبيق ويب من ثلاث طبقات");
    ui.invoke_search_templates("timeline".into(), 3);
    let cards = ui.get_template_cards();
    assert_eq!(cards.row_count(), 1);
    let timeline = cards.row_data(0).unwrap();
    assert_eq!(timeline.title, "خط زمني");
    assert!(timeline.art.size().width > 0);
    ui.invoke_search_templates("خط زمني".into(), 3);
    assert_eq!(
        ui.get_template_cards().row_data(0).unwrap().index,
        timeline.index
    );
    ui.invoke_choose_template(timeline.index, false);
    assert!(!ui.get_templates_open() && ui.get_dirty() && !ui.get_can_undo());
    assert_eq!(ui.get_pages().row_count(), 1);
    assert!(ui.get_nodes() > 0);
}

#[test]
fn ctrl_s_saves_in_place_and_the_question_keeps_the_keyboard() {
    use slint::platform::{Key, WindowEvent};
    let key = |ui: &EditorWindow, key: Key| keys(ui, &String::from(char::from(key)));
    let ctrl = |ui: &EditorWindow, letter: &str| {
        let control: slint::SharedString = Key::Control.into();
        send(
            ui,
            WindowEvent::KeyPressed {
                text: control.clone(),
            },
        );
        keys(ui, letter);
        send(ui, WindowEvent::KeyReleased { text: control });
    };
    let ui = window();
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("plan.drawio");
    ui.invoke_insert(0);
    ui.invoke_write_file(first.to_str().unwrap().into(), false);
    // The names diagrams.net gives the same file.
    for name in ["plan.dio", "plan.xml", "plan.drawio"] {
        let path = dir.path().join(name);
        if path != first {
            fs::copy(&first, &path).unwrap();
        }
        let ui = editor(Some(&path)).unwrap();
        speak(false);
        ui.show().unwrap();
        ui.invoke_insert(1);
        // The same key on an Arabic keyboard.
        ctrl(&ui, "س");
        assert!(!ui.get_dirty() && !ui.get_dialog_open(), "{name}");
        assert_eq!(ui.get_save_warning(), "", "{name}");
        assert_eq!(editor(Some(&path)).unwrap().get_nodes(), 2, "{name}");
        fs::write(&path, b"another program").unwrap();
        ui.invoke_insert(2);
        ctrl(&ui, "s");
        assert!(ui.get_save_warning().contains("changed on disk"), "{name}");
        // Neither Delete nor the command field reaches the diagram.
        key(&ui, Key::Delete);
        assert_eq!(ui.get_nodes(), 3);
        // Return is the first answer: a copy, with the file left alone.
        key(&ui, Key::Return);
        assert!(ui.get_dialog_open() && ui.get_save_warning().is_empty());
        key(&ui, Key::Escape);
        assert_eq!(fs::read(&path).unwrap(), b"another program");
        ctrl(&ui, "s");
        key(&ui, Key::Tab);
        key(&ui, Key::Return);
        assert!(!ui.get_dirty(), "{name}: {}", ui.get_save_warning());
        assert_eq!(editor(Some(&path)).unwrap().get_nodes(), 3, "{name}");
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn an_interrupted_save_is_offered_once_and_opens_here() {
    use slint::platform::Key;
    let file = |shapes: i32| {
        let ui = window();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.drawio");
        (0..shapes).for_each(|i| ui.invoke_insert(i));
        ui.invoke_write_file(path.to_str().unwrap().into(), false);
        fs::read(path).unwrap()
    };
    let (now, before) = (file(1), file(2));
    for (tabs, nodes, stays) in [(0, 2, true), (1, 1, false), (2, 1, true)] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plan.drawio");
        maktab_kit::store::simulate_interrupted(&path, &now, &before).unwrap();
        let ui = editor(Some(&path)).unwrap();
        ui.show().unwrap();
        ui.invoke_focus_editor();
        assert!(!ui.get_save_warning().is_empty());
        let other = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|file| *file != path)
            .unwrap();
        for _ in 0..tabs {
            keys(&ui, &String::from(char::from(Key::Tab)));
        }
        keys(&ui, &String::from(char::from(Key::Return)));
        assert!(ui.get_save_warning().is_empty() && ui.get_error().is_empty());
        assert_eq!(ui.get_nodes(), nodes);
        assert_eq!(other.exists(), stays);
        assert_eq!(fs::read(&path).unwrap(), now);
        // Opened again, with the Open command: nothing more is asked.
        ui.invoke_open_file(path.to_str().unwrap().into());
        assert!(ui.get_save_warning().is_empty() && ui.get_nodes() == 1);
        ui.invoke_insert(0);
        ui.invoke_quick_save(false);
        assert!(!ui.get_dirty(), "{}", ui.get_save_warning());
    }
}

#[test]
fn a_plain_page_is_dark_in_the_dark_appearance_and_can_be_flipped_to_white() {
    use slint::platform::{Key, WindowEvent};
    let ui = window();
    ui.invoke_insert(0);
    let dir = std::env::temp_dir().join(format!("rosoom-dark-page-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let export = |name: &str| {
        let file = dir.join(name);
        ui.invoke_write_file(file.to_str().unwrap().into(), true);
        fs::read(&file).unwrap()
    };
    let pixels = || {
        let frame = ui.get_frame().to_rgba8_premultiplied().unwrap();
        frame.as_bytes().to_vec()
    };
    let flip = || {
        let keys: [slint::SharedString; 3] = [Key::Control.into(), Key::Shift.into(), "(".into()];
        for text in keys.clone() {
            ui.window().dispatch_event(WindowEvent::KeyPressed { text });
        }
        for text in keys.into_iter().rev() {
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text });
        }
    };
    if ui.get_dark() {
        ui.invoke_toggle_theme();
    }
    let (light, saved, picture) = (pixels(), export("a.drawio"), export("a.png"));
    flip();
    assert!(
        !ui.get_page_white(),
        "nothing to flip in the light appearance"
    );
    ui.invoke_toggle_theme();
    assert!(ui.get_page_dark());
    assert_ne!(pixels(), light);
    assert_eq!(export("b.drawio"), saved, "the file keeps its real colours");
    assert_eq!(export("b.png"), picture, "so does a picture of it");
    flip();
    assert!(ui.get_dark() && !ui.get_page_dark());
    assert_eq!(pixels(), light);
    flip();
    assert!(ui.get_page_dark());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_page_with_its_own_background_keeps_it() {
    let xml = r##"<mxGraphModel background="#FFF8E1" pageWidth="400" pageHeight="300"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="a" style="rounded=0;html=1;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel>"##;
    let file = std::env::temp_dir().join(format!("rosoom-own-page-{}.drawio", std::process::id()));
    fs::write(&file, xml).unwrap();
    i_slint_backend_testing::init_no_event_loop();
    let ui = editor(Some(&file)).unwrap();
    ui.show().unwrap();
    if ui.get_dark() {
        ui.invoke_toggle_theme();
    }
    // The first frame was drawn before the window had its size, at another
    // scale. Draw both again at the same one.
    ui.invoke_toggle_theme();
    let dark = ui.get_frame().to_rgba8_premultiplied().unwrap();
    assert!(ui.get_dark() && ui.get_page_own_look());
    ui.invoke_toggle_theme();
    let light = ui.get_frame().to_rgba8_premultiplied().unwrap();
    assert!(!ui.get_dark());
    assert_eq!(
        (light.width(), light.height()),
        (dark.width(), dark.height())
    );
    let pairs = || light.as_slice().iter().zip(dark.as_slice()).enumerate();
    let changed = pairs().filter(|(_, (a, b))| a != b).count();
    if let Some((at, (a, b))) = pairs().find(|(_, (a, b))| a != b) {
        let (x, y) = (at as u32 % light.width(), at as u32 / light.width());
        panic!("{changed} pixels differ, first at {x}, {y}: light {a:?}, dark {b:?}");
    }
    let shows = |[r, g, b]: [u8; 3]| dark.as_slice().iter().any(|p| [p.r, p.g, p.b] == [r, g, b]);
    assert!(shows([0xFF, 0xF8, 0xE1]), "the background of the page");
    assert!(shows([255; 3]), "the shape on it");
    fs::remove_file(file).unwrap();
}

#[test]
fn typing_a_label_is_one_step_to_undo() {
    let ui = window();
    ui.invoke_insert(0);
    let old = ui.get_selection().label;
    for text in ["A", "Ab", "Abc"] {
        ui.invoke_edit(Field::Label, text.into());
    }
    ui.invoke_edit(Field::X, "120".into());
    for text in ["Abcd", "Abcde"] {
        ui.invoke_edit(Field::Label, text.into());
    }
    for expected in ["Abc", "Abc", old.as_str()] {
        ui.invoke_command(Command::Undo);
        assert_eq!(ui.get_selection().label, expected);
    }
    for expected in ["Abc", "Abc", "Abcde"] {
        ui.invoke_command(Command::Redo);
        assert_eq!(ui.get_selection().label, expected);
    }
    // Another shape is another step.
    ui.invoke_insert(0);
    ui.invoke_edit(Field::Label, "Other".into());
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_selection().label, old);
}

#[test]
fn a_png_is_exported_as_drawn_or_in_4k_or_8k() {
    let ui = window();
    ui.invoke_insert(0);
    ui.invoke_insert(2);
    let dir = tempfile::tempdir().unwrap();
    let mut sizes = Vec::new();
    for choice in 0..3 {
        ui.set_picture_size(choice);
        let file = dir.path().join(format!("{choice}.png"));
        ui.invoke_write_file(file.to_str().unwrap().into(), true);
        assert_eq!(ui.get_error(), "");
        let picture = rosoom_render::sk::Pixmap::load_png(file).unwrap();
        sizes.push((picture.width(), picture.height()));
    }
    // A size can be chosen for every name, and makes it that of a PNG.
    let labels = [
        [
            "Picture size · PNG as drawn",
            "Picture size · 3840 pixels on the longest side",
            "Picture size · 7680 pixels on the longest side",
        ],
        [
            "حجم الصورة · PNG بحجم الرسم",
            "حجم الصورة · 3840 بكسل للضلع الأطول",
            "حجم الصورة · 7680 بكسل للضلع الأطول",
        ],
    ];
    for (arabic, labels) in [false, true].into_iter().zip(labels) {
        speak(arabic);
        ui.set_picture_size(0);
        ui.invoke_file_dialog(true);
        assert!(ui.get_dialog_path().ends_with("diagram.svg"));
        for (i, label) in labels.into_iter().enumerate() {
            for (path, png) in [
                ("a.svg", "a.png"),
                ("a.drawio", "a.png"),
                ("a", "a.png"),
                ("a.PNG", "a.PNG"),
            ] {
                ui.set_dialog_path(path.into());
                press(&ui, label);
                assert_eq!(ui.get_picture_size(), i as i32, "{label}");
                assert_eq!(ui.get_dialog_path(), png, "{label}");
            }
        }
        // With another ending typed after that, it is that kind of file.
        let svg = dir.path().join(format!("typed-{arabic}.svg"));
        ui.set_dialog_path(svg.to_str().unwrap().into());
        ui.invoke_write_file(ui.get_dialog_path(), true);
        assert_eq!(ui.get_error(), "");
        assert!(fs::read_to_string(&svg).unwrap().contains("<svg"));

        // A file that is there already is never replaced by a chosen size.
        let taken = dir.path().join(format!("taken-{arabic}.png"));
        fs::write(&taken, "mine").unwrap();
        ui.invoke_file_dialog(true);
        ui.set_dialog_path(taken.with_extension("svg").to_str().unwrap().into());
        press(&ui, labels[1]);
        assert_eq!(ui.get_dialog_path(), taken.to_str().unwrap());
        ui.invoke_write_file(ui.get_dialog_path(), true);
        assert!(ui.get_dialog_open() && !ui.get_error().is_empty());
        assert_eq!(fs::read(&taken).unwrap(), b"mine");
        ui.set_error(Default::default());
        ui.set_dialog_open(false);
    }

    // Too large as it is drawn: the message says what to choose.
    let far = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" vertex="1" parent="1"><mxGeometry x="0" y="0" width="80" height="40" as="geometry"/></mxCell><mxCell id="b" vertex="1" parent="1"><mxGeometry x="9000" y="0" width="80" height="40" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let wide = dir.path().join("wide.drawio");
    std::fs::write(&wide, far).unwrap();
    ui.invoke_open_file(wide.to_str().unwrap().into());
    let file = dir.path().join("wide.png");
    for (rtl, words) in [(false, "too large"), (true, "كبيرة جدًا")] {
        speak(rtl);
        ui.set_picture_size(0);
        ui.invoke_write_file(file.to_str().unwrap().into(), true);
        let error = ui.get_error();
        assert!(
            error.contains(words) && error.contains("4K") && error.contains("8K"),
            "{error}"
        );
        assert!(!file.exists());
    }
    ui.set_picture_size(2);
    ui.invoke_write_file(file.to_str().unwrap().into(), true);
    assert!(
        ui.get_error().is_empty() && file.exists(),
        "{}",
        ui.get_error()
    );

    assert!(sizes[0].0.max(sizes[0].1) < 2000, "{sizes:?}");
    assert_eq!(sizes[1].0.max(sizes[1].1), 3840);
    assert_eq!(sizes[2].0.max(sizes[2].1), 7680);
}

#[test]
fn select_a_team_from_the_keyboard_after_reopening() {
    let ui = window();
    speak(false);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chart.drawio");
    let mut s = rosoom_core::edit::DiagramSession::new_blank(800., 600.).unwrap();
    s.org_chart(
        0,
        b"name,manager\nPat,\nKim,Pat\nLee,Kim",
        false,
        false,
        false,
        |_| unreachable!(),
    )
    .unwrap();
    let b = s.pages()[1].nodes[0].bounds;
    fs::write(&path, rosoom_core::write::write_drawio(&s).unwrap()).unwrap();
    ui.invoke_open_file(path.to_str().unwrap().into());
    ui.invoke_switch_page(1);
    click(&ui, b.x + b.w / 2., b.y + b.h / 2., false);
    assert_eq!(ui.get_selection().label.as_str(), "Pat");
    ui.invoke_open_design(false);
    keys(&ui, "t");
    assert!(!ui.get_design_open());
    assert!(ui.get_selection().multiple);
    assert!(!ui.get_dirty());
}

#[test]
fn mockup_search_announces_the_phone_and_enter_inserts_it() {
    use slint::platform::Key;
    let ui = window();
    speak(false);
    ui.window().set_size(slint::LogicalSize::new(1440., 900.));
    press(&ui, "All shapes");
    speak(true);
    press(&ui, "البحث في الأشكال");
    keys(&ui, "phone frame");
    let tile = ui.get_shape_tiles().row_data(0).unwrap();
    assert_eq!(tile.label.as_str(), "إطار هاتف");
    let _tile = element(&ui, "إطار هاتف");
    keys(&ui, &String::from(char::from(Key::Return)));
    assert_eq!(ui.get_selection().resource_type.as_str(), "إطار هاتف");
    assert_eq!(ui.get_selection().label.as_str(), "إطار هاتف");
    ui.invoke_command(Command::Undo);
    assert_eq!(ui.get_nodes(), 0);
}

#[test]
fn layer_actions_announce_in_both_languages_and_keep_output_separate() {
    for rtl in [false, true] {
        let ui = window();
        ui.set_rtl(rtl);
        ui.invoke_insert(1);
        ui.invoke_command(Command::Lock);
        assert_eq!(ui.get_selection().locked, 1);
        ui.invoke_command(Command::Lock);
        assert_eq!(ui.get_selection().locked, 0);
        ui.invoke_layer_action(0, 5, Default::default());
        assert_eq!(ui.get_nodes(), 2);
        assert_eq!(
            ui.get_route_status(),
            if rtl {
                "تم تكرار الطبقة"
            } else {
                "Layer duplicated"
            }
        );
        ui.invoke_layer_action(1, 6, Default::default());
        assert!(ui.get_selection().node);
        ui.invoke_layer_action(0, 7, Default::default());
        ui.invoke_layer_action(1, 1, Default::default());
        ui.invoke_layer_action(1, 10, Default::default());
        let row = ui.get_layers().row_data(1).unwrap();
        assert!(row.hidden && row.included);
        ui.invoke_command(Command::Undo);
        assert!(!ui.get_layers().row_data(1).unwrap().hidden);
        ui.invoke_layer_action(1, 8, Default::default());
        assert_eq!(ui.get_nodes(), 2);
        assert_eq!(ui.get_layers().row_count(), 1);
    }
}

#[test]
fn svg_output_uses_layer_choices_without_changing_visibility() {
    let ui = window();
    ui.invoke_insert(1);
    ui.invoke_edit(Field::Title, "First".into());
    ui.invoke_layer_action(1, 0, "Notes".into());
    ui.invoke_insert(1);
    ui.invoke_edit(Field::Title, "Second".into());
    ui.invoke_layer_action(1, 1, Default::default());
    for i in [0, 1] {
        ui.invoke_layer_action(i, 10, Default::default());
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("subset.svg");
    ui.invoke_write_file(path.to_str().unwrap().into(), true);
    let svg = fs::read_to_string(path).unwrap();
    assert!(svg.contains("Second") && !svg.contains("First"));
    assert!(ui.get_layers().row_data(1).unwrap().hidden);
}

#[test]
fn picture_choices_and_embedded_open() {
    let ui = window();
    speak(false);
    ui.invoke_insert(0);
    ui.invoke_edit(Field::Label, "Alpha".into());
    ui.invoke_insert(2);
    ui.invoke_edit(Field::Label, "Bravo".into());
    let dir = tempfile::tempdir().unwrap();
    let export = |name: &str| {
        let path = dir.path().join(name);
        ui.invoke_write_file(path.to_str().unwrap().into(), true);
        assert_eq!(ui.get_error(), "");
        fs::read(path).unwrap()
    };
    ui.set_picture_scope(1);
    assert!(export("selection.jpeg").starts_with(&[255, 216]));
    assert_eq!(&export("selection.webp")[12..16], b"VP8L");
    let svg = String::from_utf8(export("selection.svg")).unwrap();
    assert!(svg.contains("Bravo") && !svg.contains("Alpha"));
    ui.set_picture_scope(0);
    ui.set_picture_border("8".into());
    ui.set_picture_fill(1);
    let pixel = |name: &str| {
        rosoom_render::sk::Pixmap::decode_png(&export(name))
            .unwrap()
            .pixel(0, 0)
            .unwrap()
    };
    assert_eq!(pixel("transparent.png").alpha(), 0);
    ui.set_picture_fill(2);
    ui.set_picture_background(1);
    assert_eq!(pixel("light.png").red(), 255);
    ui.set_picture_background(2);
    assert!(pixel("dark.png").red() < 150);
    ui.invoke_layer_action(0, 10, "".into());
    assert!(
        !String::from_utf8(export("hidden.svg"))
            .unwrap()
            .contains("Alpha")
    );
    ui.invoke_layer_action(0, 10, "".into());
    ui.invoke_command(Command::AddPage);
    ui.set_picture_scope(2);
    ui.set_embed_diagram(true);
    let path = dir.path().join("pages.png");
    ui.invoke_write_file(path.to_str().unwrap().into(), true);
    assert_eq!(ui.get_error(), "");
    assert!(!path.exists());
    let first = dir.path().join("pages-001.png");
    let second = dir.path().join("pages-002.png");
    assert!(first.exists() && second.exists());
    let before = fs::read(&first).unwrap();
    ui.invoke_write_file(path.to_str().unwrap().into(), true);
    assert_ne!(ui.get_error(), "");
    assert_eq!(fs::read(&first).unwrap(), before);
    let opened = editor(Some(&first)).unwrap();
    assert!(!opened.get_view_only());
    assert_eq!(opened.get_nodes(), 2);
    opened.invoke_insert(0);
    assert_eq!(opened.get_nodes(), 3);
}

#[test]
fn export_keyboard_and_accessible_labels() {
    let ui = window();
    for (rtl, scope, scale, border) in [
        (false, "Selection only", "Scale percent", "Border in pixels"),
        (
            true,
            "التحديد فقط",
            "المقياس بالنسبة المئوية",
            "الهامش بالبكسل",
        ),
    ] {
        speak(rtl);
        ui.invoke_file_dialog(true);
        assert!(present(&ui, scale) && present(&ui, border));
        press(&ui, scope);
        assert_eq!(ui.get_picture_scope(), 1);
        use slint::platform::{Key, WindowEvent};
        send(
            &ui,
            WindowEvent::KeyPressed {
                text: Key::Escape.into(),
            },
        );
        send(
            &ui,
            WindowEvent::KeyReleased {
                text: Key::Escape.into(),
            },
        );
        assert!(!ui.get_dialog_open());
    }
}
