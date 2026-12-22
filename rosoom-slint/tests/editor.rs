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
    assert!(ui.get_simplified());
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("رسم.drawio");
    fs::copy(&file, &copy).unwrap();
    let imported = editor(Some(&copy)).unwrap();
    imported.set_rtl(false);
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
    assert!(svg.contains("<polygon ") && svg.contains("<polyline ") && svg.contains("#2686eb"));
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
        ui.set_rtl(rtl);
        let t = |ar: &'static str, en: &'static str| if rtl { ar } else { en };
        // Start from the canvas, like a user returning to the title bar.
        click(&ui, 300., 300., false);
        take();

        // Quick save opens Save As.
        press(&ui, t("حفظ (Ctrl+S)", "Save (Ctrl+S)"));
        assert!(ui.get_dialog_open(), "quick save, rtl={rtl}");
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

        // Theme and language pills.
        let dark = ui.get_dark();
        press(
            &ui,
            t(
                "تبديل المظهر الداكن والفاتح",
                "Switch dark and light appearance",
            ),
        );
        assert_eq!(ui.get_dark(), !dark, "theme pill, rtl={rtl}");
        press(&ui, t("Switch to English", "التبديل إلى العربية"));
        assert_eq!(ui.get_rtl(), !rtl, "language pill, rtl={rtl}");
        ui.set_rtl(rtl);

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
                let bytes = fs::read(&src).unwrap();
                assert!(rosoom_core::edit::DiagramSession::from_drawio(&bytes).is_err());
                println!("refused {name}");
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
            ui.set_rtl(false);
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
fn only_warn_when_file_details_or_edited_formatting_would_be_lost() {
    i_slint_backend_testing::init_no_event_loop();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("formatted.drawio");
    let bytes = br#"<mxfile custom="data"><diagram name="Plan"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" parent="1" vertex="1" value="&lt;b&gt;Risk&lt;/b&gt;" style="html=1;"><mxGeometry x="100" y="100" width="90" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;
    fs::write(&path, bytes).unwrap();
    let ui = editor(Some(&path)).unwrap();
    ui.set_rtl(false);
    ui.invoke_quick_save(false);
    assert!(ui.get_save_warning().contains("file details"));
    assert!(!ui.get_save_warning().contains("formatting"));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    ui.invoke_quick_save(true);
    ui.invoke_quick_save(false);
    assert!(ui.get_save_warning().is_empty() && ui.get_error().is_empty());
    let baseline = fs::read_to_string(&path).unwrap();
    assert!(baseline.contains("&lt;b&gt;Risk"));
    click(&ui, 140., 130., false);
    ui.invoke_edit(Field::Label, "Changed".into());
    ui.invoke_quick_save(false);
    assert!(ui.get_save_warning().contains("formatting"));
    assert!(ui.get_dirty());
    ui.set_rtl(true);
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
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(10));
        assert_eq!(ui.get_zoom_percent(), percent);
        assert_eq!(ui.get_frame().size().width, raster_width);
        ui.invoke_step_zoom(0.1);
        assert_eq!(ui.get_zoom_percent(), percent + 10);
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
