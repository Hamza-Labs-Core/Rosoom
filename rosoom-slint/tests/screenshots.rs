// SPDX-License-Identifier: MPL-2.0
//! Screenshots of the window, drawn by the software renderer
//! without opening a window:
//!
//! `ROSOOM_SHOTS=<folder> cargo test -p rosoom-slint --test screenshots -- --ignored`
//!
//! Arabic and English, dark and light, and a tooltip on a toolbar button.
use i_slint_backend_testing::{ElementHandle, ElementQuery};
use rosoom_slint::{EditorWindow, Field, Gesture, editor, finish_painting};
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};
use std::{path::Path, time::Duration};

include!("support/speak.rs");

fn save(ui: &EditorWindow, path: &Path) {
    save_checked(ui, path, || {});
}

fn save_checked(ui: &EditorWindow, path: &Path, check: impl FnOnce()) {
    capture(ui, path);
    let name = path.file_stem().unwrap().to_str().unwrap();
    if name.starts_with("editor-") {
        let window = ui.window();
        let size = window.size();
        let double = PhysicalSize::new(size.width * 2, size.height * 2);
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2. });
        window.set_size(double);
        // The testing backend reports physical dimensions as logical on resize.
        // Restore the same layout while keeping the doubled backing buffer.
        window.dispatch_event(WindowEvent::Resized {
            size: double.to_logical(2.),
        });
        capture(ui, &path.with_file_name(format!("{name}@2x.png")));
        check();
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1. });
        window.set_size(size);
    }
}

fn capture(ui: &EditorWindow, path: &Path) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    finish_painting(ui);
    let shot = ui.window().take_snapshot().expect("snapshot");
    assert_eq!(
        PhysicalSize::new(shot.width(), shot.height()),
        ui.window().size()
    );
    let rgba: Vec<u8> = shot
        .as_slice()
        .iter()
        .flat_map(|p| [p.r, p.g, p.b, 255])
        .collect();
    let size = rosoom_render::sk::IntSize::from_wh(shot.width(), shot.height()).unwrap();
    rosoom_render::sk::Pixmap::from_vec(rgba, size)
        .unwrap()
        .save_png(path)
        .expect("write screenshot");
    println!("{}", path.display());
}

/// Rest the pointer on the first visible control with one of these accessible
/// labels, for longer than the tooltip delay. False when there is none.
fn hover(ui: &impl ComponentHandle, labels: &[&str]) -> bool {
    let wanted: Vec<String> = labels.iter().map(|l| l.to_string()).collect();
    let Some(element): Option<ElementHandle> = ElementQuery::from_root(ui)
        .match_predicate(move |e| {
            e.accessible_label()
                .is_some_and(|l| wanted.iter().any(|x| *x == l.as_str()))
                && e.size().width > 0.
        })
        .find_first()
    else {
        return false;
    };
    let (at, size) = (element.absolute_position(), element.size());
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.),
    });
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(700));
    true
}

#[test]
#[ignore = "writes PNG files; set ROSOOM_SHOTS"]
fn screenshots() {
    let Some(dir) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    // Tests run in the crate folder; the example drawing is in the repository.
    std::env::set_current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("..")).unwrap();

    for (locale, rtl, path) in [
        ("ar", true, "docs/اعتماد_العقود.drawio"),
        ("en", false, "docs/Contract_approval.drawio"),
    ] {
        let mut ui = editor(Some(Path::new(path))).unwrap();
        ui.window().set_size(PhysicalSize::new(1440, 900));
        ui.show().unwrap();
        speak(rtl);
        let start = if rtl { 816. } else { 194. };
        ui.invoke_pointer(Gesture::Down, start, 100., false);
        ui.invoke_pointer(Gesture::Up, start, 100., false);
        assert!(ui.get_selection().node);
        for (theme, dark) in [("dark", true), ("light", false)] {
            if !dark {
                ui.hide().unwrap();
                let light = Path::new("docs/light").join(Path::new(path).file_name().unwrap());
                ui = editor(Some(&light)).unwrap();
                ui.window().set_size(PhysicalSize::new(1440, 900));
                ui.show().unwrap();
                speak(rtl);
            }
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            for (detail, zoom) in [("", 0.), ("-detail", 1.924)] {
                let detail_view = zoom > 1.;
                let (x, y) = if detail_view {
                    (505., 267.)
                } else {
                    (start, 100.)
                };
                ui.invoke_pointer(Gesture::Down, x, y, false);
                ui.invoke_pointer(Gesture::Up, x, y, false);
                assert!(ui.get_selection().node);
                assert_eq!(ui.get_selection().rtl, rtl);
                ui.set_zoom(zoom);
                ui.set_pan_x(if !detail_view {
                    0.
                } else if rtl {
                    -277.
                } else {
                    277.
                });
                save_checked(
                    &ui,
                    &dir.join(format!("editor-{locale}{detail}-{theme}.png")),
                    || {
                        if detail_view && !dark && !rtl {
                            check_detail_pixels(&ui);
                        }
                    },
                );
            }
            ui.invoke_fit();
            ui.set_pan_x(0.);
            ui.window().set_size(PhysicalSize::new(1024, 700));
            ui.invoke_pointer(Gesture::Down, start, 100., false);
            ui.invoke_pointer(Gesture::Up, start, 100., false);
            save(
                &ui,
                &dir.join(format!("editor-{locale}-compact-{theme}.png")),
            );
            ui.window().set_size(PhysicalSize::new(1440, 900));
            let shot = ui.window().take_snapshot().unwrap();
            assert_eq!((shot.width(), shot.height()), (1440, 900));
        }
        ui.invoke_fit();
        ui.set_pan_x(0.);
        // Use the actual editor export callbacks on the same open document.
        for extension in ["drawio", "svg", "png"] {
            let mut outputs = Vec::new();
            for dark in [true, false] {
                if ui.get_dark() != dark {
                    ui.invoke_toggle_theme();
                }
                let path = dir.join(format!("proof-{}-{dark}.{extension}", std::process::id()));
                ui.invoke_write_file(path.to_string_lossy().as_ref().into(), true);
                outputs.push(std::fs::read(&path).unwrap());
                std::fs::remove_file(path).unwrap();
            }
            assert!(
                outputs[0] == outputs[1],
                "{extension} changed with the theme"
            );
        }
        if hover(&ui, &["Undo"]) {
            save(&ui, &dir.join("editor-en-light-tooltip.png"));
        }
        ui.window().dispatch_event(WindowEvent::PointerExited);
        speak(true);
        if hover(&ui, &["موصل"]) {
            save(&ui, &dir.join("editor-ar-light-tooltip.png"));
        }
        ui.window().dispatch_event(WindowEvent::PointerExited);
        ui.hide().unwrap();
    }
}

#[path = "support/view_only.rs"]
mod view_only;

/// A drawing that is view only, the question about its links, and opening
/// another file.
fn view_only_and_open(locale: &str, rtl: bool, file: &str, name: &str) {
    let Some(dir) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
    let viewed = dir.join(name);
    std::fs::write(&viewed, view_only::drawing(rtl, view_only::LINK)).unwrap();
    for (theme, dark) in [("dark", true), ("light", false)] {
        let shot = |ui: &rosoom_slint::EditorWindow, state: &str| {
            save(
                ui,
                &dir.join(format!("editor-{state}-{locale}-{theme}.png")),
            );
        };
        let window = |path: &Path| {
            let ui = editor(Some(path)).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            ui
        };
        let ui = window(&viewed);
        assert!(ui.get_view_only());
        shot(&ui, "view-only");
        ui.window().set_size(PhysicalSize::new(1024, 700));
        shot(&ui, "view-only-compact");
        ui.window().set_size(PhysicalSize::new(1440, 900));
        ui.set_link_prompt(ui.invoke_link_at(100., 100.));
        shot(&ui, "link");
        ui.hide().unwrap();

        let source = std::fs::read_to_string(docs.join(file)).unwrap();
        let locked = dir.join(format!("locked-{name}"));
        std::fs::write(
            &locked,
            source.replacen("<mxfile", "<mxfile locked=\"1\"", 1),
        )
        .unwrap();
        let ui = window(&locked);
        assert!(ui.get_file_locked());
        shot(&ui, "locked");
        ui.invoke_ask_to_edit();
        shot(&ui, "locked-question");
        ui.hide().unwrap();
        std::fs::remove_file(locked).unwrap();

        let edited = if dark {
            docs.clone()
        } else {
            docs.join("light")
        };
        let ui = window(&edited.join(file));
        ElementHandle::find_by_accessible_label(&ui, if rtl { "ملف" } else { "File" })
            .next()
            .unwrap()
            .invoke_accessible_default_action();
        shot(&ui, "open-menu");
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: slint::platform::Key::Escape.into(),
        });
        ui.invoke_insert(1);
        ui.invoke_open_document();
        shot(&ui, "open-question");
        ui.set_confirm_close(false);
        ui.invoke_ask_unsaved(false);
        shot(&ui, "close-question");
        ui.set_confirm_close(false);
        ui.invoke_open_templates();
        ui.invoke_choose_template(1, false);
        shot(&ui, "template-question");
        let text = slint::SharedString::from(slint::platform::Key::Escape);
        let shown = ui.window();
        shown.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        shown.dispatch_event(WindowEvent::KeyReleased { text });
        assert!(!ui.get_confirm_close() && !ui.get_templates_open());
        let bad = dir.join(format!("letter-{locale}.drawio"));
        std::fs::write(&bad, "not a drawing").unwrap();
        ui.invoke_open_file(bad.to_str().unwrap().into());
        std::fs::remove_file(bad).unwrap();
        shot(&ui, "open-failed");
        // The two questions of a save.
        ui.set_error("".into());
        ui.set_save_warning(
            if rtl {
                "سيفقد النص الذي عدّلته جزءًا من تنسيقه."
            } else {
                "The text you edited will lose part of its formatting."
            }
            .into(),
        );
        ui.invoke_focus_editor();
        shot(&ui, "save-replace");
        ui.set_save_warning("".into());
        ui.hide().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(file);
        let now = std::fs::read(edited.join(file)).unwrap();
        maktab_kit::store::simulate_interrupted(&path, &now, b"before").unwrap();
        let ui = window(&path);
        // The window opens in Arabic. Ask again in the language of the picture.
        let document = maktab_kit::store::Document::from_input(&path, now.clone());
        std::fs::remove_dir_all(folder.path()).unwrap();
        std::fs::create_dir(folder.path()).unwrap();
        maktab_kit::store::simulate_interrupted(&path, &now, b"before").unwrap();
        let found = document.take_recovery(rtl).unwrap();
        ui.invoke_offer_recovered(found.message(rtl).into());
        shot(&ui, "save-recovered");
        ui.hide().unwrap();
    }
    std::fs::remove_file(viewed).unwrap();
}

#[test]
#[ignore = "writes PNG files; set ROSOOM_SHOTS"]
fn view_only_and_open_in_arabic() {
    view_only_and_open("ar", true, "اعتماد_العقود.drawio", "الطلبات.drawio");
}

#[test]
#[ignore = "writes PNG files; set ROSOOM_SHOTS"]
fn view_only_and_open_in_english() {
    view_only_and_open("en", false, "Contract_approval.drawio", "Orders.drawio");
}

#[path = "support/vsdx.rs"]
mod vsdx;

/// How light the middle of a picture is, from 0 to 255: without the outer 22%
/// on each side, as the website measures it.
fn middle_light(path: &Path) -> f64 {
    let picture = rosoom_render::sk::Pixmap::load_png(path).unwrap();
    let part = |size: u32, by: f64| (f64::from(size) * by) as u32;
    let (w, h) = (picture.width(), picture.height());
    let (mut sum, mut count) = (0., 0.);
    for y in part(h, 0.22)..part(h, 0.78) {
        for x in part(w, 0.22)..part(w, 0.78) {
            let c = picture.pixel(x, y).unwrap();
            let [r, g, b] = [c.red(), c.green(), c.blue()].map(f64::from);
            sum += 0.299 * r + 0.587 * g + 0.114 * b;
            count += 1.;
        }
    }
    sum / count
}

#[test]
#[ignore = "writes PNG files; set ROSOOM_SHOTS"]
fn visio_drawings() {
    let Some(dir) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    let photo = vsdx::photo();
    for (locale, rtl, name, picture, bytes) in [
        ("ar", true, "الطلبات.vsdx", "", vsdx::sample(true, &photo)),
        ("en", false, "Orders.vsdx", "", vsdx::sample(false, &photo)),
        (
            "ar",
            true,
            "شبكة المكتب.vsdx",
            "network-",
            vsdx::network(true),
        ),
        (
            "en",
            false,
            "Office network.vsdx",
            "network-",
            vsdx::network(false),
        ),
    ] {
        let file = dir.join(name);
        std::fs::write(&file, bytes).unwrap();
        let ui = editor(Some(&file)).unwrap();
        ui.window().set_size(PhysicalSize::new(1440, 900));
        ui.show().unwrap();
        speak(rtl);
        assert!(!ui.get_view_only(), "{}", ui.get_error());
        for (theme, dark) in [("dark", true), ("light", false)] {
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let picture = format!("editor-visio-{picture}{locale}-{theme}");
            save(&ui, &dir.join(format!("{picture}.png")));
            if picture.contains("network") {
                // What the website asks of its pictures.
                let light = middle_light(&dir.join(format!("{picture}@2x.png")));
                println!("{picture}: {light:.1}");
                let fits = if dark { light < 100. } else { light > 190. };
                assert!(fits, "{picture}: {light:.1}");
            }
        }
        ui.hide().unwrap();
        std::fs::remove_file(file).unwrap();
    }
    // Drawings that Visio itself saved, to compare with Visio.
    let files: [(&str, &[u8]); 8] = [
        (
            "connectors",
            include_bytes!("../../rosoom-core/tests/data/visio/connectors.vsdx"),
        ),
        (
            "groups",
            include_bytes!("../../rosoom-core/tests/data/visio/groups.vsdx"),
        ),
        (
            "houses",
            include_bytes!("../../rosoom-core/tests/data/visio/houses.vsdx"),
        ),
        (
            "labeled-lines",
            include_bytes!("../../rosoom-core/tests/data/visio/labeled-lines.vsdx"),
        ),
        (
            "nested-groups",
            include_bytes!("../../rosoom-core/tests/data/visio/nested-groups.vsdx"),
        ),
        (
            "router",
            include_bytes!("../../rosoom-core/tests/data/visio/router.vsdx"),
        ),
        (
            "title-and-star",
            include_bytes!("../../rosoom-core/tests/data/visio/title-and-star.vsdx"),
        ),
        (
            "turned",
            include_bytes!("../../rosoom-core/tests/data/visio/turned.vsdx"),
        ),
    ];
    for (name, bytes) in files {
        let file = dir.join(format!("{name}.vsdx"));
        std::fs::write(&file, bytes).unwrap();
        let ui = editor(Some(&file)).unwrap();
        ui.window().set_size(PhysicalSize::new(1440, 900));
        ui.show().unwrap();
        for (locale, rtl, theme, dark) in
            [("en", false, "light", false), ("ar", true, "dark", true)]
        {
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            save(
                &ui,
                &dir.join(format!("editor-visio-{name}-{locale}-{theme}.png")),
            );
        }
        ui.hide().unwrap();
        std::fs::remove_file(file).unwrap();
    }
}

// Compare the actual composited title and subtitle with a native-resolution
// direct render. Exclude the selection overlay and rounded corners.
fn check_detail_pixels(ui: &rosoom_slint::EditorWindow) {
    use rosoom_core::{Transform, edit::DiagramSession};
    let session =
        DiagramSession::from_drawio(include_bytes!("../../docs/light/Contract_approval.drawio"))
            .unwrap();
    let page = session.pages()[0].lower().unwrap();
    let scale = 1.924 * 2.;
    let (left, top) = (
        (412_f32 * scale).round() as i32,
        (234_f32 * scale).round() as i32,
    );
    let (w, h) = (710, 250);
    let direct = rosoom_render::render_surface(
        &page,
        w,
        h,
        Transform::from_row(scale, 0., 0., scale, -(left as f32), -(top as f32)),
        &rosoom_render::LocalText,
        &|| false,
        true,
    )
    .unwrap();
    let shot = ui.window().take_snapshot().unwrap();
    let x = ((ui.get_sheet_x() * 2.).round() as i32 + left) as usize;
    let y = ((ui.get_sheet_y() * 2.).round() as i32 + top) as usize;
    let mut mismatches = 0;
    let mut ink = 0;
    for (i, pixel) in direct.pixmap.pixels().iter().enumerate() {
        let index = (y + i / w as usize) * shot.width() as usize + x + i % w as usize;
        let actual = shot.as_slice()[index];
        ink += usize::from(pixel.red() < 180);
        mismatches += usize::from(
            actual.r.abs_diff(pixel.red()) > 3
                || actual.g.abs_diff(pixel.green()) > 3
                || actual.b.abs_diff(pixel.blue()) > 3,
        );
    }
    assert!(
        ink > 1000 && mismatches < ink / 100,
        "{mismatches} pixels differ for {ink} ink pixels"
    );
}

#[path = "../../rosoom-core/tests/support/labels.rs"]
mod labels;

fn init_renderer() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        },
    )))
    .unwrap();
}

#[test]
#[ignore = "writes the offline cloud panel previews"]
fn cloud_panel() {
    use rosoom_core::edit::DiagramSession;
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    let work = dir.join(format!("cloud-{}", std::process::id()));
    std::fs::create_dir(&work).unwrap();
    init_renderer();
    for (locale, rtl, file, source) in [
        (
            "ar",
            true,
            "الطلبات.drawio",
            include_str!("../../docs/orders-ar.drawio"),
        ),
        (
            "en",
            false,
            "Orders.drawio",
            include_str!("../../docs/orders-en.drawio"),
        ),
    ] {
        let drawing = source
            .replace("value=\"بوابة الدخول\"", "value=\"Ingress\"")
            .replace("value=\"خدمة الطلبات\"", "value=\"Service\"")
            .replace("value=\"النشر\"", "value=\"Deployment\"");
        let doc = DiagramSession::from_drawio(drawing.as_bytes()).unwrap();
        let (x, y) = doc.pages()[0]
            .nodes
            .iter()
            .find(|n| n.label == "Pod 01")
            .unwrap()
            .bounds
            .center();
        let path = work.join(file);
        std::fs::write(&path, drawing).unwrap();
        let ui = editor(Some(&path)).unwrap();
        ui.window().set_size(PhysicalSize::new(1440, 900));
        ui.show().unwrap();
        speak(rtl);
        ui.invoke_pointer(Gesture::Down, x, y, false);
        ui.invoke_pointer(Gesture::Up, x, y, false);
        assert_eq!(ui.get_selection().label.as_str(), "Pod 01");
        ui.set_cloud_open(true);
        // The editor registers its Alexandria faces at startup. Verify the actual
        // capture document here as well as the unmodified files in render tests.
        let issues = labels::label_issues(&doc);
        assert!(issues.is_empty(), "{}", issues.join("\n"));
        // Keep both outer borders visible in the 900 px canvas.
        ui.set_zoom(0.75);
        for (theme, dark) in [("dark", true), ("light", false)] {
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            for (view, filter, query, provider) in [
                ("bundled", 0, "", -1),
                ("search", 1, "kubernetes", -1),
                ("aws", 2, "", -1),
                ("terms", 2, "", 0),
            ] {
                ui.set_provider(provider);
                ui.set_cloud_filter(filter);
                ui.set_cloud_query(Default::default());
                ui.invoke_search_cloud(Default::default());
                if !query.is_empty() {
                    for c in query.chars() {
                        ui.window()
                            .dispatch_event(WindowEvent::KeyPressed { text: c.into() });
                        ui.window()
                            .dispatch_event(WindowEvent::KeyReleased { text: c.into() });
                    }
                    assert_eq!(ui.get_cloud_query().as_str(), query);
                }
                save(
                    &ui,
                    &dir.join(format!("editor-{locale}-cloud-{view}-{theme}.png")),
                );
            }
        }
        ui.hide().unwrap();
        std::fs::remove_file(path).unwrap();
    }
    std::fs::remove_dir(work).unwrap();
}

#[test]
#[ignore = "writes bilingual layout and theme previews"]
fn design45() {
    let dir = std::path::PathBuf::from(std::env::var_os("ROSOOM_SHOTS").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    init_renderer();
    for (locale, rtl, name) in [
        ("ar", true, "اعتماد_العقود.drawio"),
        ("en", false, "Contract_approval.drawio"),
    ] {
        for (mode, dark) in [("dark", true), ("light", false)] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(if dark { "../docs" } else { "../docs/light" })
                .join(name);
            let ui = editor(Some(&path)).unwrap();
            ui.window().set_size(PhysicalSize::new(1110, 609));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            for (theme, tools) in [
                (false, &["ltr", "rtl", "top", "tree", "org"][..]),
                (true, &["cyan", "indigo", "emerald"][..]),
            ] {
                ui.invoke_open_design(theme);
                for (i, tool) in tools.iter().enumerate() {
                    ui.invoke_preview_design(i as i32, dark);
                    assert!(
                        ui.get_design_message().is_empty(),
                        "{}",
                        ui.get_design_message()
                    );
                    capture(&ui, &dir.join(format!("{locale}-{mode}-{tool}.png")));
                }
                ui.invoke_close_design();
            }
            capture(&ui, &dir.join(format!("{locale}-{mode}-editor.png")));
            ui.hide().unwrap();
        }
    }
}

#[test]
fn design_layout_labels_clear_ink() {
    use rosoom_core::{edit::DiagramSession, layout::Layout::*};
    let mut errors = vec![];
    for bytes in [
        include_bytes!("../../docs/Contract_approval.drawio").as_slice(),
        include_bytes!("../../docs/اعتماد_العقود.drawio").as_slice(),
    ] {
        for layout in [LeftToRight, RightToLeft, TopDown, Tree, Organization] {
            let mut doc = DiagramSession::from_drawio(bytes).unwrap();
            doc.auto_layout(0, layout).unwrap();
            if matches!(layout, LeftToRight | RightToLeft) {
                use rosoom_core::Item;
                let mut layer = doc.pages()[0].lower().unwrap();
                layer.background = None;
                let items = std::mem::take(&mut layer.items);
                for pair in items.windows(2) {
                    if let [Item::Connector { stroke, .. }, Item::Text(t)] = pair
                        && t.text == "نعم"
                    {
                        layer.items = vec![pair[1].clone()];
                        let ink =
                            rosoom_render::ink_bounds(&layer, &rosoom_render::LocalText).unwrap();
                        let gap = stroke.label_gap.unwrap();
                        assert!(
                            ink.left() - gap.x >= 4. && gap.x + gap.w - ink.right() >= 4.,
                            "{ink:?} {gap:?}"
                        );
                    }
                }
            }
            for issue in labels::label_issues(&doc) {
                errors.push(format!("{layout:?} {issue}"));
            }
        }
    }
    assert!(errors.is_empty(), "{errors:#?}");
}

/// Every shape of these groups in rows, as it is inserted, with its name.
fn sheet(groups: &[&str], rtl: bool) -> rosoom_core::edit::DiagramSession {
    use rosoom_core::{Box2, panel};
    let entries: Vec<_> = rosoom_core::shapes::LIBRARY
        .iter()
        .filter(|e| groups.contains(&e.group) && !matches!(e.key, "tableRow" | "flexArrow"))
        .collect();
    let columns = 8;
    let (cell_w, cell_h) = (170., 190.);
    let rows = entries.len().div_ceil(columns);
    let mut doc =
        rosoom_core::edit::DiagramSession::new_blank(columns as f32 * cell_w, rows as f32 * cell_h)
            .unwrap();
    for (i, e) in entries.into_iter().enumerate() {
        let (w, h) = panel::size(e.key).unwrap_or((130., 80.));
        // Room in the cell for a label that stands at the side.
        let side = match e.key {
            "curlyBracket" => 50.,
            "mxgraph.flowchart.annotation_2" => -45.,
            _ => 0.,
        };
        let x = (i % columns) as f32 * cell_w + (cell_w - w) / 2. + side;
        let y = (i / columns) as f32 * cell_h + (cell_h - 50. - h) / 2.;
        let row = panel::Row::Shape(e);
        let label = if rtl { e.ar } else { e.en };
        doc.insert_panel_node(0, 0, &row, Box2::new(x, y, w, h), label)
            .unwrap();
    }
    doc
}

#[test]
fn labels_beside_shapes_are_whole_and_clear_of_them() {
    use rosoom_core::Item;
    for rtl in [false, true] {
        let doc = sheet(
            &["General", "Arrows", "Basic", "Flowchart", "Callouts"],
            rtl,
        );
        let page = doc.pages()[0].lower().unwrap();
        let mut seen = 0;
        for node in &doc.pages()[0].nodes {
            let texts = page.items.iter().filter_map(|i| match i {
                Item::Text(t) if t.text == node.label => Some(t),
                _ => None,
            });
            // Several shapes can have the same name: take the nearest label.
            let (x, y) = node.bounds.center();
            let far = |t: &&rosoom_core::TextBox| {
                let c = t.bounds.center();
                (c.0 - x).hypot(c.1 - y)
            };
            let Some(t) = texts.min_by(|a, b| far(a).total_cmp(&far(b))) else {
                continue;
            };
            let below = t.bounds.y >= node.bounds.y + node.bounds.h;
            let left = t.bounds.x + t.bounds.w <= node.bounds.x;
            if !below && !left {
                continue;
            }
            seen += 1;
            let lines = t.shaped_lines().unwrap();
            for line in &lines {
                assert!(!line.truncated, "{}", t.text);
                assert!(line.width <= t.bounds.w + 0.5, "{} is cut", t.text);
                let end = t.text[line.range.end..].chars().next();
                let whole = end.is_none_or(char::is_whitespace)
                    || t.text[..line.range.end].ends_with(char::is_whitespace);
                assert!(whole, "{} breaks inside a word", t.text);
            }
        }
        assert!(seen > 40, "{seen} labels beside their shapes");
    }
}

#[test]
#[ignore = "writes every shape of the library"]
fn all_shapes() {
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (name, groups) in [
        ("general", &["General", "Arrows"][..]),
        ("basic", &["Basic"]),
        ("flowchart", &["Flowchart", "Callouts"]),
    ] {
        for (locale, rtl) in [("en", false), ("ar", true)] {
            let file = std::env::temp_dir().join(format!("rosoom-all-{name}-{locale}.drawio"));
            let doc = sheet(groups, rtl);
            std::fs::write(&file, rosoom_core::write::write_drawio(&doc).unwrap()).unwrap();
            for (theme, dark) in [("dark", true), ("light", false)] {
                let ui = editor(Some(&file)).unwrap();
                ui.window().set_size(PhysicalSize::new(1440, 900));
                ui.show().unwrap();
                speak(rtl);
                if ui.get_dark() != dark {
                    ui.invoke_toggle_theme();
                }
                save(
                    &ui,
                    &dir.join(format!("editor-{locale}-all-{name}-{theme}.png")),
                );
                ui.hide().unwrap();
            }
            std::fs::remove_file(&file).unwrap();
        }
    }
}

/// A small sequence diagram as draw.io writes it.
fn sequence(ar: bool) -> String {
    let word = |en: &'static str, name: &'static str| if ar { name } else { en };
    let life = "shape=umlLifeline;perimeter=lifelinePerimeter;whiteSpace=wrap;html=1;container=1;collapsible=0;recursiveResize=0;outlineConnect=0;fillColor=#DAE8FC;strokeColor=#6C8EBF;";
    let bar =
        "html=1;points=[];perimeter=orthogonalPerimeter;fillColor=#FFFFFF;strokeColor=#6C8EBF;";
    let call = "html=1;verticalAlign=bottom;endArrow=block;edgeStyle=sequenceEdgeStyle;curved=0;rounded=0;";
    let answer = "html=1;verticalAlign=bottom;endArrow=open;dashed=1;endSize=8;edgeStyle=elbowEdgeStyle;elbow=vertical;";
    let mut cells = String::new();
    let mut shape = |id: &str, parent: &str, style: &str, name: &str, b: [i32; 4]| {
        let [x, y, w, h] = b;
        cells += &format!(
            r#"<mxCell id="{id}" value="{name}" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        );
    };
    shape(
        "a",
        "1",
        life,
        word("Customer", "العميل"),
        [60, 40, 120, 440],
    );
    shape("b", "1", life, word("Shop", "المتجر"), [320, 40, 120, 440]);
    shape("c", "1", life, word("Bank", "البنك"), [580, 40, 120, 440]);
    // The name stands above the figure. Below it, where draw.io 20 put it, the
    // line runs through the name, in draw.io as well.
    let actor = "shape=umlLifeline;participant=umlActor;perimeter=lifelinePerimeter;whiteSpace=wrap;html=1;container=1;collapsible=0;recursiveResize=0;verticalAlign=bottom;spacingBottom=42;outlineConnect=0;fillColor=#DAE8FC;strokeColor=#6C8EBF;";
    shape(
        "d",
        "1",
        actor,
        word("Web customer", "عميل الموقع"),
        [730, 40, 20, 440],
    );
    shape("p", "a", bar, "", [55, 70, 10, 330]);
    shape("q", "b", bar, "", [55, 90, 10, 290]);
    shape("r", "c", bar, "", [55, 200, 10, 90]);
    shape("s", "b", bar, "", [60, 145, 10, 35]);
    for (id, style, ends, name, y) in [
        (
            "1",
            call,
            ("p", "q"),
            word("Place order", "إرسال الطلب"),
            Some(150),
        ),
        (
            "2",
            call,
            ("q", "s"),
            word("Check stock", "فحص المخزون"),
            None,
        ),
        ("3", call, ("q", "r"), word("Pay", "الدفع"), Some(260)),
        ("4", answer, ("r", "q"), word("Paid", "تم الدفع"), Some(310)),
        (
            "5",
            answer,
            ("q", "p"),
            word("Confirmation", "تأكيد"),
            Some(390),
        ),
    ] {
        let at = match y {
            Some(y) => format!(r#"<mxPoint x="250" y="{y}"/>"#),
            None => r#"<mxPoint x="420" y="175"/><mxPoint x="420" y="195"/>"#.into(),
        };
        // The text of a loop stands beside it.
        let side = if y.is_none() {
            "align=left;verticalAlign=middle;"
        } else {
            ""
        };
        cells += &format!(
            r#"<mxCell id="m{id}" value="{name}" style="{style}{side}" edge="1" parent="1" source="{}" target="{}"><mxGeometry relative="1" as="geometry"><Array as="points">{at}</Array></mxGeometry></mxCell>"#,
            ends.0, ends.1
        );
    }
    format!(
        r#"<mxfile><diagram id="p" name="1"><mxGraphModel pageWidth="800" pageHeight="520"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel></diagram></mxfile>"#
    )
}

/// A small class diagram as draw.io writes it.
fn classes(ar: bool) -> String {
    let word = |en: &'static str, name: &'static str| if ar { name } else { en };
    let (side, margin) = word("left;margin-left", "right;margin-right")
        .split_once(';')
        .unwrap();
    let mut cells = String::new();
    let mut class = |id: &str, name: String, parts: [&str; 2], fill: &str, at: [i32; 3]| {
        let part = |text: &str| format!("<hr /><p style='margin: 0px; {margin}: 4px;'>{text}</p>");
        let label = format!(
            "<p style='margin: 0px; margin-top: 4px; text-align: center;'>{name}</p>{}{}",
            part(parts[0]),
            part(parts[1])
        )
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
        let [x, y, h] = at;
        cells += &format!(
            r#"<mxCell id="{id}" value="{label}" style="verticalAlign=top;align={side};overflow=fill;fontSize=14;html=1;whiteSpace=wrap;{fill}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="200" height="{h}" as="geometry"/></mxCell>"#
        );
    };
    let blue = "fillColor=#DAE8FC;strokeColor=#6C8EBF;";
    let bold = |name: &str| format!("<b>{name}</b>");
    class(
        "customer",
        bold(word("Customer", "العميل")),
        [
            word(
                "+ name: Text<br/>+ email: Text",
                "+ الاسم: نص<br/>+ البريد: نص",
            ),
            word("+ register()", "+ تسجيل()"),
        ],
        blue,
        [60, 60, 124],
    );
    class(
        "order",
        bold(word("Order", "الطلب")),
        [
            word(
                "+ number: Int<br/>+ total: Money",
                "+ الرقم: عدد<br/>+ الإجمالي: مبلغ",
            ),
            word("+ pay()<br/>+ cancel()", "+ دفع()<br/>+ إلغاء()"),
        ],
        blue,
        [380, 60, 140],
    );
    class(
        "line",
        bold(word("Order line", "بند الطلب")),
        [
            word("+ amount: Int", "+ الكمية: عدد"),
            word("+ price()", "+ السعر()"),
        ],
        "",
        [380, 320, 104],
    );
    class(
        "payment",
        format!(
            "<i>&lt;&lt;{}&gt;&gt;</i><br/><b>{}</b>",
            word("Interface", "واجهة"),
            word("Payment", "الدفع")
        ),
        [
            word("+ amount: Money", "+ المبلغ: مال"),
            word("+ confirm()", "+ تأكيد()"),
        ],
        "fillColor=#FFF2CC;strokeColor=#D6B656;",
        [700, 60, 124],
    );
    class(
        "card",
        bold(word("Card payment", "الدفع بالبطاقة")),
        [
            word("- number: Text", "- الرقم: نص"),
            word("+ confirm()", "+ تأكيد()"),
        ],
        "",
        [700, 320, 104],
    );
    for (id, style, from, to) in [
        ("1", "endArrow=open;endSize=12;", "customer", "order"),
        (
            "2",
            "endArrow=none;startArrow=diamondThin;startFill=1;startSize=14;",
            "order",
            "line",
        ),
        (
            "3",
            "endArrow=none;startArrow=diamondThin;startFill=0;startSize=14;",
            "order",
            "payment",
        ),
        (
            "4",
            "endArrow=block;endFill=0;endSize=16;dashed=1;",
            "card",
            "payment",
        ),
    ] {
        cells += &format!(
            r#"<mxCell id="e{id}" style="html=1;{style}" edge="1" parent="1" source="{from}" target="{to}"><mxGeometry relative="1" as="geometry"/></mxCell>"#
        );
    }
    format!(
        r#"<mxfile><diagram id="p" name="1"><mxGraphModel pageWidth="960" pageHeight="480"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel></diagram></mxfile>"#
    )
}

#[test]
#[ignore = "writes class diagrams"]
fn class_diagram() {
    write_diagrams("classes", classes);
}

#[test]
#[ignore = "writes sequence diagrams"]
fn sequence_diagram() {
    write_diagrams("sequence", sequence);
}

/// Two entity tables as draw.io writes them, with a line from row to row.
fn entities(ar: bool) -> String {
    let word = |en: &'static str, name: &'static str| if ar { name } else { en };
    let mut cells = String::new();
    let mut table = |id: &str, title: &str, fill: &str, at: [i32; 2], rows: &[[&str; 3]]| {
        let [x, y] = at;
        cells += &format!(
            r#"<mxCell id="{id}" value="{title}" style="shape=table;startSize=30;container=1;collapsible=1;childLayout=tableLayout;fixedRows=1;rowLines=0;fontStyle=1;align=center;resizeLast=1;html=1;whiteSpace=wrap;{fill}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="260" height="{}" as="geometry"/></mxCell>"#,
            30 + 30 * rows.len()
        );
        for (r, row) in rows.iter().enumerate() {
            let line = i32::from(r == 0);
            cells += &format!(
                r#"<mxCell id="{id}-{r}" value="" style="shape=tableRow;horizontal=0;startSize=0;swimlaneHead=0;swimlaneBody=0;fillColor=none;collapsible=0;dropTarget=0;points=[[0,0.5],[1,0.5]];portConstraint=eastwest;top=0;left=0;right=0;bottom={line};html=1;" vertex="1" parent="{id}"><mxGeometry y="{}" width="260" height="30" as="geometry"/></mxCell>"#,
                30 + 30 * r
            );
            // Right to left, the key is on the right.
            let mut widths = [44, 120, 96];
            let mut row = *row;
            if ar {
                widths.reverse();
                row.reverse();
            }
            let mut left = 0;
            for (c, (text, width)) in row.iter().zip(widths).enumerate() {
                let side = if ar {
                    "right;spacingRight=6"
                } else {
                    "left;spacingLeft=6"
                };
                let bold = if line == 1 { "fontStyle=5;" } else { "" };
                cells += &format!(
                    r#"<mxCell id="{id}-{r}-{c}" value="{text}" style="shape=partialRectangle;connectable=0;fillColor=none;top=0;left=0;bottom=0;right=0;align={side};overflow=hidden;whiteSpace=wrap;html=1;{bold}" vertex="1" parent="{id}-{r}"><mxGeometry x="{left}" width="{width}" height="30" as="geometry"/></mxCell>"#
                );
                left += width;
            }
        }
    };
    let (key, link) = ("PK", "FK");
    let (int, text) = (word("integer", "عدد"), word("text", "نص"));
    let number = word("id", "المعرّف");
    table(
        "customer",
        word("Customer", "العميل"),
        "fillColor=#DAE8FC;strokeColor=#6C8EBF;",
        [60, 60],
        &[
            [key, number, int],
            ["", word("name", "الاسم"), text],
            ["", word("email", "البريد"), text],
        ],
    );
    table(
        "order",
        word("Order", "الطلب"),
        "fillColor=#DAE8FC;strokeColor=#6C8EBF;",
        [460, 60],
        &[
            [key, number, int],
            [link, word("customer_id", "معرّف العميل"), int],
            ["", word("placed_at", "وقت الطلب"), word("date", "تاريخ")],
            ["", word("total", "الإجمالي"), word("money", "مبلغ")],
        ],
    );
    table(
        "line",
        word("Order line", "بند الطلب"),
        "",
        [460, 280],
        &[
            [key, number, int],
            [link, word("order_id", "معرّف الطلب"), int],
            ["", word("amount", "الكمية"), int],
        ],
    );
    for (id, from, to, sides) in [
        ("1", "customer-0", "order-1", ("1", "0")),
        ("2", "order-0", "line-1", ("1", "1")),
    ] {
        let (exit, entry) = sides;
        cells += &format!(
            r#"<mxCell id="e{id}" style="edgeStyle=entityRelationEdgeStyle;fontSize=12;html=1;endArrow=ERzeroToMany;startArrow=ERmandOne;endFill=0;exitX={exit};exitY=0.5;exitDx=0;exitDy=0;entryX={entry};entryY=0.5;entryDx=0;entryDy=0;" edge="1" parent="1" source="{from}" target="{to}"><mxGeometry relative="1" as="geometry"/></mxCell>"#
        );
    }
    format!(
        r#"<mxfile><diagram id="p" name="1"><mxGraphModel pageWidth="800" pageHeight="460"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel></diagram></mxfile>"#
    )
}

/// The orders of a shop: four tables that fill the page. In Arabic all is mirrored.
fn shop_tables(ar: bool) -> String {
    const WIDE: i32 = 230;
    const PAGE: [i32; 2] = [628, 462];
    let word = |en: &'static str, name: &'static str| if ar { name } else { en };
    let mirror = |x: i32, width: i32, within: i32| if ar { within - x - width } else { x };
    let align = if ar {
        "right;spacingRight=6"
    } else {
        "left;spacingLeft=6"
    };
    let (int, text) = (word("integer", "عدد"), word("text", "نص"));
    let (date, money) = (word("date", "تاريخ"), word("money", "مبلغ"));
    let number = word("id", "المعرّف");
    let mut cells = String::new();
    for (id, title, [x, y], rows) in [
        (
            "customer",
            word("Customer", "العميل"),
            [22, 22],
            [
                ["PK", number, int],
                ["", word("name", "الاسم"), text],
                ["", word("email", "البريد"), text],
                ["", word("city", "المدينة"), text],
                ["", word("joined_at", "تاريخ التسجيل"), date],
            ],
        ),
        (
            "order",
            word("Order", "الطلب"),
            [348, 22],
            [
                ["PK", number, int],
                ["FK", word("customer_id", "معرّف العميل"), int],
                ["", word("placed_at", "وقت الطلب"), date],
                ["", word("paid_at", "وقت الدفع"), date],
                ["", word("total", "الإجمالي"), money],
            ],
        ),
        (
            "product",
            word("Product", "المنتج"),
            [22, 260],
            [
                ["PK", number, int],
                ["", word("name", "الاسم"), text],
                ["", word("color", "اللون"), text],
                ["", word("price", "السعر"), money],
                ["", word("in_stock", "المتوفر"), int],
            ],
        ),
        (
            "line",
            word("Order line", "بند الطلب"),
            [348, 260],
            [
                ["PK", number, int],
                ["FK", word("order_id", "معرّف الطلب"), int],
                ["FK", word("product_id", "معرّف المنتج"), int],
                ["", word("amount", "الكمية"), int],
                ["", word("price", "السعر"), money],
            ],
        ),
    ] {
        let x = mirror(x, WIDE, PAGE[0]);
        cells += &format!(
            r#"<mxCell id="{id}" value="{title}" style="shape=table;startSize=30;container=1;collapsible=1;childLayout=tableLayout;fixedRows=1;rowLines=0;fontStyle=1;align=center;resizeLast=1;html=1;whiteSpace=wrap;fillColor=#DAE8FC;strokeColor=#6C8EBF;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{WIDE}" height="{}" as="geometry"/></mxCell>"#,
            30 + 30 * rows.len()
        );
        for (r, row) in rows.iter().enumerate() {
            let line = i32::from(r == 0);
            cells += &format!(
                r#"<mxCell id="{id}-{r}" value="" style="shape=tableRow;horizontal=0;startSize=0;swimlaneHead=0;swimlaneBody=0;fillColor=none;collapsible=0;dropTarget=0;points=[[0,0.5],[1,0.5]];portConstraint=eastwest;top=0;left=0;right=0;bottom={line};html=1;" vertex="1" parent="{id}"><mxGeometry y="{}" width="{WIDE}" height="30" as="geometry"/></mxCell>"#,
                30 + 30 * r
            );
            let mut parts: Vec<_> = row.iter().zip([40, 112, 78]).collect();
            if ar {
                parts.reverse();
            }
            let bold = if r == 0 { "fontStyle=5;" } else { "" };
            let mut left = 0;
            for (c, (text, width)) in parts.into_iter().enumerate() {
                cells += &format!(
                    r#"<mxCell id="{id}-{r}-{c}" value="{text}" style="shape=partialRectangle;connectable=0;fillColor=none;top=0;left=0;bottom=0;right=0;align={align};overflow=hidden;whiteSpace=wrap;html=1;{bold}" vertex="1" parent="{id}-{r}"><mxGeometry x="{left}" width="{width}" height="30" as="geometry"/></mxCell>"#
                );
                left += width;
            }
        }
    }
    for (id, from, to, [exit, entry]) in [
        ("1", "customer-0", "order-1", [1, 0]),
        ("2", "order-0", "line-1", [1, 1]),
        ("3", "product-0", "line-2", [1, 0]),
    ] {
        let (exit, entry) = (mirror(exit, 0, 1), mirror(entry, 0, 1));
        // Between two left sides, the entity relation route turns into the tables.
        let route = if ar && exit == entry {
            "orthogonalEdgeStyle;rounded=1"
        } else {
            "entityRelationEdgeStyle"
        };
        cells += &format!(
            r#"<mxCell id="e{id}" style="edgeStyle={route};fontSize=12;html=1;endArrow=ERzeroToMany;startArrow=ERmandOne;endFill=0;strokeColor=#6C8EBF;exitX={exit};exitY=0.5;exitDx=0;exitDy=0;entryX={entry};entryY=0.5;entryDx=0;entryDy=0;" edge="1" parent="1" source="{from}" target="{to}"><mxGeometry relative="1" as="geometry"/></mxCell>"#
        );
    }
    let [width, height] = PAGE;
    format!(
        r#"<mxfile><diagram id="p" name="1"><mxGraphModel pageWidth="{width}" pageHeight="{height}"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel></diagram></mxfile>"#
    )
}

/// The picture of database tables for the website.
#[test]
#[ignore = "writes the tables of a shop"]
fn shop_table_pictures() {
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    let folder = std::env::temp_dir().join(format!("rosoom-shop-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for (locale, rtl, name) in [
        ("en", false, "Shop_orders.drawio"),
        ("ar", true, "طلبات_المتجر.drawio"),
    ] {
        let file = folder.join(name);
        std::fs::write(&file, shop_tables(rtl)).unwrap();
        for (theme, dark) in [("dark", true), ("light", false)] {
            let ui = editor(Some(&file)).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            save(&ui, &dir.join(format!("editor-{locale}-shop-{theme}.png")));
            ui.hide().unwrap();
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A process across three departments, with a step in each.
fn process(ar: bool) -> String {
    use rosoom_core::{
        Box2,
        edit::{DiagramSession, NodeKind, PoolText, Port, RouteKind, Terminal},
        write::write_drawio,
    };
    let (title, lanes, steps) = if ar {
        (
            "طلب جديد",
            ["المبيعات", "المخزن", "الشحن"],
            ["استلام الطلب", "تجهيز البضاعة", "التسليم"],
        )
    } else {
        (
            "New order",
            ["Sales", "Stock", "Shipping"],
            ["Take the order", "Pack the goods", "Deliver"],
        )
    };
    let mut s = DiagramSession::new_blank(800., 480.).unwrap();
    let text = PoolText {
        title,
        lanes: &lanes,
        down: true,
        rtl: ar,
    };
    s.insert_pool(0, 0, (80., 40.), &text).unwrap();
    let mut last = None;
    for (i, step) in steps.into_iter().enumerate() {
        let i = i as f32;
        let x = if ar { 500. - 180. * i } else { 160. + 180. * i };
        let place = Box2::new(x, 107. + 120. * i, 140., 50.);
        let id = s.add_node(0, NodeKind::RoundedRect, place, step).unwrap();
        if let Some(from) = last {
            // As a person draws it: Rosoom's own route, off the lane borders.
            let ends = [(from, Port::South), (id, Port::North)];
            let [a, b] = ends.map(|(shape, port)| Terminal::Node(shape, port));
            s.connect(0, 0, a, b, RouteKind::RightAngled, "").unwrap();
        }
        last = Some(id);
    }
    write_drawio(&s).unwrap()
}

#[test]
#[ignore = "writes pools with lanes"]
fn pools() {
    write_diagrams("pools", process);
}

/// The process with its first step locked, a hidden note, and its last lane
/// folded.
fn states(ar: bool) -> String {
    use rosoom_core::{
        Box2,
        edit::{DiagramSession, NodeKind},
        write::write_drawio,
    };
    let mut s = DiagramSession::from_drawio(process(ar).as_bytes()).unwrap();
    let page = &s.pages()[0];
    let steps = page
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::RoundedRect);
    let steps: Vec<u64> = steps.map(|n| n.id).collect();
    let lanes = page.pool_lanes(page.nodes[0].id);
    for (step, lane) in steps.iter().zip(&lanes) {
        // Dropped where it is, a step becomes a part of its lane.
        s.move_node(0, *step, 0., 0.).unwrap();
        let mut nodes = s.pages()[0].nodes.iter();
        let step = nodes.find(|n| n.id == *step).unwrap();
        assert_eq!(step.group_id, Some(*lane));
    }
    s.lock(0, &steps[..1], &[], true).unwrap();
    s.fold(0, lanes[2], true).unwrap();
    let place = Box2::new(560., 420., 120., 40.);
    let note = s.add_node(0, NodeKind::Rectangle, place, "").unwrap();
    s.hide(0, &[note], &[]).unwrap();
    write_drawio(&s).unwrap()
}

#[test]
#[ignore = "writes locked, hidden and folded shapes"]
fn locked_shapes() {
    write_diagrams("states", states);
    // The fonts are there now. Folded, no label gets too close to a line or runs
    // out of its shape.
    for ar in [false, true] {
        let doc =
            |xml: String| rosoom_core::edit::DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let issues = [process(ar), states(ar)].map(|xml| labels::label_issues(&doc(xml)));
        assert!(issues.iter().all(Vec::is_empty), "{issues:#?}");
    }
}

/// Filled and empty rings of "zero" ends, on the page and on a colored shape,
/// and lines too short for both of their ends.
fn line_ends(_: bool) -> String {
    let mut cells = String::from(
        r##"<mxCell id="back" style="fillColor=#DAE8FC;strokeColor=none;" vertex="1" parent="1"><mxGeometry x="60" y="200" width="560" height="100" as="geometry"/></mxCell>"##,
    );
    let mut line = |id: usize, style: &str, x: i32, y: i32, length: i32| {
        cells += &format!(
            r#"<mxCell id="e{id}" style="html=1;strokeWidth=2;endSize=14;startSize=14;{style}" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="{x}" y="{y}" as="sourcePoint"/><mxPoint x="{}" y="{y}" as="targetPoint"/></mxGeometry></mxCell>"#,
            x + length
        );
    };
    for (i, y) in [60, 100, 230, 270].into_iter().enumerate() {
        let fill = ["", "startFill=0;endFill=0;"][i % 2];
        let style = format!("startArrow=ERzeroToOne;endArrow=ERzeroToMany;{fill}");
        line(i, &style, 100, y, 460);
    }
    for (i, kind) in [
        "circle",
        "cross",
        "doubleBlock",
        "ERzeroToMany",
        "oval",
        "circlePlus",
    ]
    .into_iter()
    .enumerate()
    {
        let style = format!("startArrow={kind};endArrow={kind};startFill=0;endFill=0;");
        line(10 + i, &style, 80 + 90 * i as i32, 360, 40);
        line(20 + i, &style, 80 + 90 * i as i32, 420, 20);
    }
    // The same ends on short lines that Rosoom drew.
    for (i, kind) in ["classic", "doubleBlock", "ERzeroToMany", "circle"]
        .into_iter()
        .enumerate()
    {
        for (j, length) in [20, 40].into_iter().enumerate() {
            let (x, y) = (80 + 90 * i as i32, 470 + 40 * j as i32);
            cells += &format!(
                r#"<mxCell id="r{i}{j}" style="html=1;strokeWidth=2;rosoomAutoCurve=1;startArrow={kind};endArrow={kind};startFill=0;endFill=0;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="{x}" y="{y}" as="sourcePoint"/><mxPoint x="{}" y="{y}" as="targetPoint"/></mxGeometry></mxCell>"#,
                x + length
            );
        }
    }
    format!(
        r#"<mxfile><diagram id="p" name="1"><mxGraphModel pageWidth="680" pageHeight="560"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel></diagram></mxfile>"#
    )
}

#[test]
#[ignore = "writes entity tables"]
fn entity_tables() {
    write_diagrams("tables", entities);
}

#[test]
#[ignore = "writes line ends"]
fn line_end_diagram() {
    write_diagrams("ends", line_ends);
}

fn write_diagrams(name: &str, diagram: fn(bool) -> String) {
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (locale, rtl) in [("en", false), ("ar", true)] {
        let file = std::env::temp_dir().join(format!("rosoom-{name}-{locale}.drawio"));
        std::fs::write(&file, diagram(rtl)).unwrap();
        for (theme, dark) in [("dark", true), ("light", false)] {
            let ui = editor(Some(&file)).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            save(
                &ui,
                &dir.join(format!("editor-{locale}-{name}-{theme}.png")),
            );
            if name == "classes" {
                // The class with the most rows: all are in the label field.
                ui.invoke_pointer(Gesture::Down, 480., 180., false);
                ui.invoke_pointer(Gesture::Up, 480., 180., false);
                assert_eq!(ui.get_selection().label.lines().count(), 5);
                save(
                    &ui,
                    &dir.join(format!("editor-{locale}-{name}-rows-{theme}.png")),
                );
            }
            if name == "pools" {
                let shot = |part: &str| {
                    let file = format!("editor-{locale}-{name}-{part}-{theme}.png");
                    save(&ui, &dir.join(file));
                };
                // A step on its way to another lane, then the middle lane.
                let x = if rtl { 570. } else { 230. };
                ui.invoke_pointer(Gesture::Down, x, 132., false);
                ui.invoke_pointer(Gesture::Drag, x, 240., false);
                assert!(ui.get_landing().w > 0.);
                shot("drag");
                ui.invoke_pointer(Gesture::Cancel, x, 240., false);
                for _ in 0..2 {
                    ui.invoke_pointer(Gesture::Down, 400., 205., false);
                    ui.invoke_pointer(Gesture::Up, 400., 205., false);
                }
                assert_eq!(ui.get_selection().table, 5);
                shot("lane");
            }
            if name == "states" {
                // The locked step, ready to be unlocked.
                let x = if rtl { 570. } else { 230. };
                ui.invoke_pointer(Gesture::Down, x, 132., false);
                ui.invoke_pointer(Gesture::Up, x, 132., false);
                assert_eq!(ui.get_selection().locked, 1);
                save(
                    &ui,
                    &dir.join(format!("editor-{locale}-{name}-locked-{theme}.png")),
                );
            }
            if name == "tables" {
                use rosoom_slint::Command;
                // A new row of the order, and a cell being written in it.
                let shot = |part: &str| {
                    let file = format!("editor-{locale}-{name}-{part}-{theme}.png");
                    save(&ui, &dir.join(file));
                };
                let click = || {
                    ui.invoke_pointer(Gesture::Down, 550., 165., false);
                    ui.invoke_pointer(Gesture::Up, 550., 165., false);
                };
                click();
                click();
                assert_eq!(ui.get_selection().table, 2);
                shot("row");
                click();
                ui.invoke_command(Command::RowAdd);
                assert_eq!(ui.get_selection().table, 3);
                shot("cell");
            }
            ui.hide().unwrap();
        }
        std::fs::remove_file(&file).unwrap();
    }
}

#[test]
#[ignore = "writes previews of a shape that is dragged in"]
fn drag_in_progress() {
    use slint::platform::PointerEventButton;
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (locale, rtl, theme) in [("en", false, "light"), ("ar", true, "dark")] {
        let ui = editor(None).unwrap();
        ui.window().set_size(PhysicalSize::new(1440, 900));
        ui.show().unwrap();
        speak(rtl);
        if ui.get_dark() != (theme == "dark") {
            ui.invoke_toggle_theme();
        }
        let page = ui.invoke_view_centre();
        ui.invoke_place_shape("pool".into(), true, page.x, page.y);
        let pool = ui.get_selection();
        let send = |event| ui.window().dispatch_event(event);
        let middle = |label: &str| {
            // The toolbar has smaller buttons with these names.
            let (at, size) = ElementHandle::find_by_accessible_label(&ui, label)
                .map(|e| (e.absolute_position(), e.size()))
                .find(|(_, size)| size.height > 40.)
                .unwrap_or_else(|| panic!("no {label}"));
            LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.)
        };
        let hold = |label: &str, to: LogicalPosition| {
            let position = middle(label);
            send(WindowEvent::PointerMoved { position });
            let button = PointerEventButton::Left;
            send(WindowEvent::PointerPressed { position, button });
            for position in [LogicalPosition::new(position.x, position.y + 12.), to] {
                send(WindowEvent::PointerMoved { position });
            }
            assert!(ui.get_carrying());
        };
        let drop_nothing = |position: LogicalPosition| {
            let text: slint::SharedString = slint::platform::Key::Escape.into();
            send(WindowEvent::KeyPressed { text: text.clone() });
            send(WindowEvent::KeyReleased { text });
            let button = PointerEventButton::Left;
            send(WindowEvent::PointerReleased { position, button });
            assert!(!ui.get_carrying());
        };
        // Over the middle lane, which will take it.
        let scale = ui.get_scale();
        let there = LogicalPosition::new(
            ui.get_sheet_x() + (pool.left + pool.w * 0.4) * scale,
            ui.get_sheet_y() + (pool.top + pool.h * 0.55) * scale,
        );
        hold(if rtl { "قرار" } else { "Decision" }, there);
        assert!(ui.get_drag_box().w > 0. && ui.get_landing().w > 0.);
        save(
            &ui,
            &dir.join(format!("editor-{locale}-drag-shape-{theme}.png")),
        );
        drop_nothing(there);
        // Still over the pane.
        ui.invoke_show_library(true);
        ui.set_shape_query(if rtl { "نجمة" } else { "star" }.into());
        ui.invoke_search_shapes(ui.get_shape_query());
        let name = ui.get_shape_tiles().row_data(0).unwrap().label;
        let from = middle(&name);
        let pane = LogicalPosition::new(from.x, from.y + 130.);
        hold(&name, pane);
        assert_eq!(ui.get_drag_box().w, 0.);
        save(
            &ui,
            &dir.join(format!("editor-{locale}-drag-pane-{theme}.png")),
        );
        drop_nothing(pane);
        ui.hide().unwrap();
    }
}

#[test]
#[ignore = "writes bilingual shape library previews"]
fn shape_library() {
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (locale, rtl, name) in [
        ("en", false, "Contract_approval.drawio"),
        ("ar", true, "اعتماد_العقود.drawio"),
    ] {
        for (theme, dark) in [("dark", true), ("light", false)] {
            let mut file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
            if !dark {
                file.push("light");
            }
            let ui = editor(Some(&file.join(name))).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let x = if rtl { 816. } else { 194. };
            ui.invoke_pointer(Gesture::Down, x, 100., false);
            ui.invoke_pointer(Gesture::Up, x, 100., false);
            save(
                &ui,
                &dir.join(format!("editor-{locale}-shapes-compact-{theme}.png")),
            );
            ui.invoke_show_library(true);
            save(
                &ui,
                &dir.join(format!("editor-{locale}-shapes-{theme}.png")),
            );
            let q = if rtl { "مخطط" } else { "flowchart" };
            for c in q.chars() {
                ui.window()
                    .dispatch_event(WindowEvent::KeyPressed { text: c.into() });
                ui.window()
                    .dispatch_event(WindowEvent::KeyReleased { text: c.into() });
            }
            assert_eq!(ui.get_shape_query().as_str(), q);
            assert!(ui.get_shape_tiles().row_count() >= 8);
            save(
                &ui,
                &dir.join(format!("editor-{locale}-shapes-search-{theme}.png")),
            );
            let miss = if rtl {
                "خريطة القمر"
            } else {
                "Moon map"
            };
            ui.set_shape_query(miss.into());
            ui.invoke_search_shapes(miss.into());
            assert_eq!(ui.get_shape_tiles().row_count(), 0);
            save(
                &ui,
                &dir.join(format!("editor-{locale}-shapes-empty-{theme}.png")),
            );
            ui.hide().unwrap();
        }
    }
}

#[test]
#[ignore = "writes offline selection and clipboard previews"]
fn selection_tools() {
    use slint::platform::PointerEventButton;
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (locale, rtl, name) in [
        ("en", false, "Contract_approval.drawio"),
        ("ar", true, "اعتماد_العقود.drawio"),
    ] {
        for (theme, dark) in [("dark", true), ("light", false)] {
            let mut file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
            if !dark {
                file.push("light");
            }
            let ui = editor(Some(&file.join(name))).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let reflect = |x: f32| if rtl { 1010. - x } else { x };
            ui.invoke_pointer(Gesture::Down, reflect(60.), 36., false);
            ui.invoke_pointer(Gesture::Drag, reflect(642.), 166., false);
            save(
                &ui,
                &dir.join(format!("editor-{locale}-marquee-{theme}.png")),
            );
            ui.invoke_pointer(Gesture::Up, reflect(642.), 166., false);
            assert_eq!(ui.get_boxes().row_count(), 2);
            ui.on_can_paste(|| false);
            save(
                &ui,
                &dir.join(format!("editor-{locale}-multiple-{theme}.png")),
            );
            ui.invoke_pointer(Gesture::Down, reflect(194.), 100., false);
            ui.invoke_pointer(Gesture::Drag, reflect(194.), 191., false);
            assert!(ui.get_guide_y() >= 0.);
            // The drawing itself shows the shapes, and no picture is over it.
            finish_painting(&ui);
            assert!(ui.get_live_tiles().row_count() > 0);
            assert_eq!(ui.get_drag_art().size().width, 0);
            assert!(ui.get_selection().top > 140.);
            save(
                &ui,
                &dir.join(format!("editor-{locale}-guides-{theme}.png")),
            );
            ui.invoke_pointer(Gesture::Cancel, 0., 0., false);
            let position = LogicalPosition::new(
                ui.get_sheet_x() + reflect(258.) * ui.get_scale(),
                ui.get_sheet_y() + 121. * ui.get_scale(),
            );
            let button = PointerEventButton::Right;
            ui.window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            ui.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
            assert_eq!(ui.get_boxes().row_count(), 2);
            save(
                &ui,
                &dir.join(format!("editor-{locale}-clipboard-{theme}.png")),
            );
            ui.hide().unwrap();
        }
    }
}

#[test]
#[ignore = "writes style previews; set ROSOOM_SHOTS"]
fn style_states() {
    use rosoom_slint::Command;
    use slint::platform::PointerEventButton;
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (locale, rtl, name) in [
        ("en", false, "Contract_approval.drawio"),
        ("ar", true, "اعتماد_العقود.drawio"),
    ] {
        for (theme, dark) in [("dark", true), ("light", false)] {
            let mut file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
            if !dark {
                file.push("light");
            }
            let ui = editor(Some(&file.join(name))).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let shot = |state: &str| {
                save(
                    &ui,
                    &dir.join(format!("editor-{locale}-style-{state}-{theme}.png")),
                );
            };
            let send = |event| ui.window().dispatch_event(event);
            let find = |en: &str, ar: &str| {
                ElementHandle::find_by_accessible_label(&ui, if rtl { ar } else { en })
                    .find(|e| e.size().width > 0.)
                    .unwrap_or_else(|| panic!("no {en}"))
            };
            let shape = (if rtl { 816. } else { 194. }, 100.);
            ui.invoke_pointer(Gesture::Down, shape.0, shape.1, false);
            ui.invoke_pointer(Gesture::Up, shape.0, shape.1, false);
            assert!(ui.get_selection().can_edit_style);
            ui.invoke_command(Command::CopyStyle);
            ui.invoke_command(Command::DefaultStyle);
            assert!(ui.get_style_copied() && ui.get_has_default_style());

            // The last row of the inspector, with all six buttons.
            let position = LogicalPosition::new(if rtl { 100. } else { 1340. }, 600.);
            send(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.,
                delta_y: -4000.,
            });
            i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(1));
            send(WindowEvent::PointerExited);
            let last = find("Edit style", "تحرير النمط");
            assert!(last.absolute_position().y + last.size().height < 868.);
            shot("row");
            ui.invoke_command(Command::KeepPainting);
            assert_eq!(ui.get_painting(), 2);
            // The pointer has a brush. It is over the shape in the middle.
            let position = LogicalPosition::new(740., 258.);
            send(WindowEvent::PointerMoved { position });
            shot("painter");
            send(WindowEvent::PointerExited);
            ui.invoke_command(Command::Cancel);
            assert!(ui.get_painting() == 0 && ui.get_selection().can_edit_style);

            let position = LogicalPosition::new(
                ui.get_sheet_x() + shape.0 * ui.get_scale(),
                ui.get_sheet_y() + shape.1 * ui.get_scale(),
            );
            let button = PointerEventButton::Right;
            send(WindowEvent::PointerMoved { position });
            send(WindowEvent::PointerPressed { position, button });
            send(WindowEvent::PointerReleased { position, button });
            shot("menu");
            find("Copy style Ctrl+Shift+C", "نسخ النمط Ctrl+Shift+C")
                .invoke_accessible_default_action();

            ui.invoke_command(Command::EditStyle);
            assert!(ui.get_style_open() && ui.get_style_text().contains('='));
            shot("edit");
            let text = ui.get_style_text();
            let text = format!("{};strokeWidth=wide;", text.trim_end_matches(';'));
            ui.set_style_text(text.into());
            find("Apply", "تطبيق").invoke_accessible_default_action();
            assert!(ui.get_style_open() && ui.get_style_problem().contains("strokeWidth=wide"));
            shot("problem");
            find("Cancel", "إلغاء").invoke_accessible_default_action();

            ui.invoke_command(Command::EditData);
            let data = if rtl {
                [
                    ("المالك", "سارة"),
                    ("رقم_الجهاز", "SN-2048"),
                    ("الملاحظات", "يُراجع كل ثلاثة أشهر\nمع فريق الصيانة"),
                ]
            } else {
                [
                    ("owner", "Sara"),
                    ("serial", "SN-2048"),
                    ("notes", "Checked every three months\nwith the service team"),
                ]
            };
            let rows = data.map(|(name, value)| rosoom_slint::DataRow {
                name: name.into(),
                value: value.into(),
            });
            ui.set_data_shape(slint::ModelRc::new(slint::VecModel::from(rows.to_vec())));
            ui.set_data_fills(true);
            shot("data");
            find("Apply", "تطبيق").invoke_accessible_default_action();
            assert!(!ui.get_data_open());

            ui.invoke_command(Command::CopyData);
            ui.invoke_command(Command::Find);
            let words = if rtl {
                "المالك ساره"
            } else {
                "owner sara"
            };
            ui.set_find_query(words.into());
            ui.invoke_find(words.into());
            assert_eq!(ui.get_found().row_count(), 1);
            shot("find");
            let words = if rtl { "ال" } else { "a" };
            ui.set_find_open(false);
            ui.set_find_query(words.into());
            ui.invoke_command(Command::Find);
            assert!(ui.get_found().row_count() > 3);
            shot("find-many");
            ui.hide().unwrap();
        }
    }
}

#[test]
#[ignore = "writes bilingual starter gallery previews at 2x"]
fn gallery_window() {
    use slint::Model;
    let dir = std::path::PathBuf::from(std::env::var_os("ROSOOM_SHOTS").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    init_renderer();
    for (locale, rtl) in [("en", false), ("ar", true)] {
        for (mode, dark) in [("dark", true), ("light", false)] {
            let ui = editor(None).unwrap();
            ui.show().unwrap();
            let window = ui.window();
            let size = PhysicalSize::new(2220, 1218);
            window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2. });
            window.set_size(size);
            window.dispatch_event(WindowEvent::Resized {
                size: size.to_logical(2.),
            });
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            ui.invoke_open_templates();
            capture(&ui, &dir.join(format!("{locale}-{mode}-picker.png")));
            for t in rosoom_core::templates::BUILTINS {
                let title = if rtl { t.arabic } else { t.english };
                let card = ui
                    .get_template_cards()
                    .iter()
                    .find(|c| c.title == title)
                    .unwrap();
                assert!(card.art.size().width > 0);
                ui.invoke_choose_template(card.index, true);
                assert!(!ui.get_templates_open() && ui.get_dirty());
                assert_eq!(
                    ui.get_nodes() as usize,
                    t.instantiate(rtl, dark).unwrap().pages()[0].nodes.len()
                );
                capture(&ui, &dir.join(format!("{locale}-{mode}-{}.png", t.id)));
                ui.invoke_open_templates();
            }
            ui.hide().unwrap();
        }
    }
}

/// The Text section of the panel: one shape, the list of fonts, a changed
/// label and several shapes.
#[test]
#[ignore = "writes label previews; set ROSOOM_SHOTS"]
fn letter_states() {
    use rosoom_slint::Command;
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (locale, rtl, name) in [
        ("en", false, "Contract_approval.drawio"),
        ("ar", true, "اعتماد_العقود.drawio"),
    ] {
        for (theme, dark) in [("dark", true), ("light", false)] {
            let mut file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
            if !dark {
                file.push("light");
            }
            let ui = editor(Some(&file.join(name))).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let shot = |state: &str| {
                save(
                    &ui,
                    &dir.join(format!("editor-{locale}-text-{state}-{theme}.png")),
                );
            };
            let x = if rtl { 1010. - 194. } else { 194. };
            ui.invoke_pointer(Gesture::Down, x, 100., false);
            ui.invoke_pointer(Gesture::Up, x, 100., false);
            assert!(ui.get_selection().letters);
            shot("shape");
            ui.invoke_command(Command::Fonts);
            assert!(ui.get_fonts_open());
            shot("fonts");
            ui.set_fonts_open(false);
            ui.invoke_edit(Field::Font, "Times New Roman".into());
            ui.invoke_edit(Field::TextSize, "20".into());
            ui.invoke_edit(Field::TextAlign, if rtl { "2" } else { "0" }.into());
            ui.invoke_command(Command::Italic);
            ui.invoke_command(Command::Underline);
            shot("changed");
            ui.invoke_command(Command::SelectAll);
            shot("several");
            ui.hide().unwrap();
        }
    }
}

/// A photo to insert: hills under an evening sky.
fn view_photo(path: &Path) {
    use rosoom_render::sk;
    let (w, h) = (1200u32, 800u32);
    let mut pix = sk::Pixmap::new(w, h).unwrap();
    for (i, dot) in pix.pixels_mut().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
        // Each range of hills is nearer and darker than the last.
        let mut color = {
            let t = y / h as f32;
            [40. + 190. * t, 84. + 110. * t, 140. + 40. * t]
        };
        let sun = ((x - 820.).powi(2) + (y - 300.).powi(2)).sqrt();
        if sun < 62. {
            color = [255., 226., 170.];
        }
        for (n, (base, tall, wide)) in [(430., 70., 210.), (530., 60., 150.), (650., 50., 260.)]
            .into_iter()
            .enumerate()
        {
            let phase = n as f32 * 1.9;
            let ridge = base
                - tall * (x / wide + phase).sin()
                - tall * 0.4 * (x / (wide * 0.37) + phase * 2.).sin();
            if y > ridge {
                color = [[88., 112., 146.], [52., 78., 112.], [26., 46., 72.]][n];
            }
        }
        let [r, g, b] = color.map(|c| c as u8);
        *dot = sk::PremultipliedColorU8::from_rgba(r, g, b, 255).unwrap();
    }
    pix.save_png(path).unwrap();
}

/// Every state of a picture, at 2x.
#[test]
#[ignore = "writes picture previews; set ROSOOM_SHOTS"]
fn picture_states() {
    use rosoom_slint::Command;
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    let temp = tempfile::tempdir().unwrap();
    let photo = temp.path().join("view.png");
    view_photo(&photo);
    for (locale, rtl, caption) in [("en", false, "Site north"), ("ar", true, "الموقع الشمالي")]
    {
        for (theme, dark) in [("dark", true), ("light", false)] {
            let ui = editor(None).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let shot = |state: &str| {
                save(
                    &ui,
                    &dir.join(format!("editor-{locale}-picture-{state}-{theme}.png")),
                );
            };
            let files = slint::VecModel::from(vec![photo.to_str().unwrap().into()]);
            ui.invoke_drop_files(slint::ModelRc::new(files), -1., -1.);
            let start = std::time::Instant::now();
            while ui.get_importing() {
                assert!(start.elapsed().as_secs() < 30);
                std::thread::sleep(std::time::Duration::from_millis(2));
                i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
                slint::platform::update_timers_and_animations();
            }
            assert!(ui.get_error().is_empty() && ui.get_selection().picture);
            ui.invoke_edit(Field::Label, caption.into());
            shot("inserted");
            ui.invoke_command(Command::Crop);
            let b = ui.get_crop_part();
            let (right, bottom) = (b.left + b.w, b.top + b.h);
            ui.invoke_pointer(Gesture::Down, b.left, b.top, false);
            ui.invoke_pointer(Gesture::Up, b.left + 130., b.top + 40., false);
            ui.invoke_pointer(Gesture::Down, right, bottom, false);
            ui.invoke_pointer(Gesture::Up, right - 60., bottom - 70., false);
            shot("cropping");
            ui.invoke_command(Command::Crop);
            assert!(ui.get_selection().cropped);
            shot("cropped");
            ui.invoke_edit(Field::Rotation, "20".into());
            ui.invoke_command(Command::Crop);
            shot("turned-cropping");
            ui.hide().unwrap();
        }
    }
}

/// Even gaps, equal sizes, flips and turned selections, at 2x.
#[test]
#[ignore = "writes arranging previews; set ROSOOM_SHOTS"]
fn arrange_states() {
    use rosoom_slint::Command;
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (locale, rtl, names) in [
        ("en", false, ["Orders", "Payments", "Delivery", "Archive"]),
        ("ar", true, ["الطلبات", "المدفوعات", "التوصيل", "الأرشيف"]),
    ] {
        for (theme, dark) in [("dark", true), ("light", false)] {
            let ui = editor(None).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let shot = |state: &str| {
                save(
                    &ui,
                    &dir.join(format!("editor-{locale}-arrange-{state}-{theme}.png")),
                );
            };
            for (name, [x, y, w, h]) in names.iter().zip([
                [80, 100, 130, 70],
                [310, 100, 130, 70],
                [600, 240, 130, 70],
                [120, 320, 170, 90],
            ]) {
                ui.invoke_insert(0);
                for (field, value) in [
                    (Field::Width, w),
                    (Field::Height, h),
                    (Field::X, x),
                    (Field::Y, y),
                ] {
                    ui.invoke_edit(field, value.to_string().into());
                }
                ui.invoke_edit(Field::Label, (*name).into());
            }
            let click = |x: f32, y: f32, more: bool| {
                ui.invoke_pointer(Gesture::Down, x, y, more);
                ui.invoke_pointer(Gesture::Up, x, y, more);
            };
            // Beside two others: the gaps are equal, and the tops are level.
            click(665., 275., false);
            ui.invoke_pointer(Gesture::Down, 665., 275., false);
            ui.invoke_pointer(Gesture::Drag, 608., 137., false);
            assert_eq!(ui.get_measures().row_count(), 2);
            shot("equal-gaps");
            ui.invoke_pointer(Gesture::Up, 608., 137., false);
            // Pulled to the size of another shape.
            click(165., 365., false);
            ui.invoke_pointer(Gesture::Down, 290., 410., false);
            ui.invoke_pointer(Gesture::Drag, 253., 410., false);
            shot("equal-size");
            ui.invoke_pointer(Gesture::Up, 253., 410., false);
            click(145., 135., false);
            click(375., 135., true);
            click(605., 135., true);
            assert!(ui.get_selection().can_spread && ui.get_selection().can_match);
            shot("several");
            click(375., 135., false);
            ui.invoke_edit(Field::Rotation, "30".into());
            shot("turned");
            ui.invoke_command(Command::Cancel);
            // A triangle that points right, and its mirror image below it.
            for (y, flipped) in [(460, false), (570, true)] {
                ui.invoke_place_shape("triangle".into(), false, 0., 0.);
                ui.invoke_edit(Field::X, "340".into());
                ui.invoke_edit(Field::Y, y.to_string().into());
                if flipped {
                    ui.invoke_command(Command::FlipAcross);
                }
            }
            assert!(ui.get_error().is_empty(), "{}", ui.get_error());
            shot("flipped");
            ui.hide().unwrap();
        }
    }
}

/// Every state of drawing and attaching a connector, at 2x.
#[test]
#[ignore = "writes connector previews; set ROSOOM_SHOTS"]
fn connector_states() {
    use rosoom_slint::Command;
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (locale, rtl, name) in [
        ("en", false, "Contract_approval.drawio"),
        ("ar", true, "اعتماد_العقود.drawio"),
    ] {
        for (theme, dark) in [("dark", true), ("light", false)] {
            let mut file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
            if !dark {
                file.push("light");
            }
            let ui = editor(Some(&file.join(name))).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let x = |x: f32| if rtl { 1010. - x } else { x };
            let shot = |state: &str| {
                save(
                    &ui,
                    &dir.join(format!("editor-{locale}-connect-{state}-{theme}.png")),
                );
            };
            let point = |i: usize| {
                let p = ui.get_ports().row_data(i).unwrap();
                (p.x, p.y)
            };
            // The points of the shape under the pointer: up, right, down, left.
            ui.invoke_pointer(Gesture::Hover, x(194.), 100., false);
            assert!(ui.get_ports().row_count() >= 4);
            shot("points");
            let from = point(2);
            ui.invoke_pointer(Gesture::Down, from.0, from.1, false);
            ui.invoke_pointer(Gesture::Drag, x(560.), 110., false);
            assert!(ui.get_link_target().w > 0.);
            shot("floating");
            let to = point(2);
            ui.invoke_pointer(Gesture::Drag, to.0, to.1, false);
            assert!(ui.get_hot_port() >= 0);
            shot("fixed");
            ui.invoke_pointer(Gesture::Up, to.0, to.1, false);
            assert!(ui.get_selection().edge);
            shot("ends");
            ui.invoke_command(Command::Undo);
            ui.invoke_pointer(Gesture::Hover, x(194.), 100., false);
            let from = point(2);
            ui.invoke_pointer(Gesture::Down, from.0, from.1, false);
            ui.invoke_pointer(Gesture::Up, x(420.), 330., false);
            assert!(ui.get_offer_open());
            shot("offer");
            ui.invoke_command(Command::Undo);
            ui.invoke_pointer(Gesture::Down, x(194.), 100., false);
            ui.invoke_pointer(Gesture::Up, x(194.), 100., false);
            assert_eq!(ui.get_side_arrows().row_count(), 4);
            shot("arrows");
            ui.invoke_command(Command::Link);
            assert!(ui.invoke_navigate(rosoom_slint::Nav::Next, false, false));
            shot("keyboard");
            // Bending: a straight, a right-angled and a curved connector.
            ui.invoke_command(Command::Cancel);
            ui.invoke_command(Command::Select);
            ui.invoke_pointer(Gesture::Hover, x(194.), 100., false);
            let from = point(2);
            ui.invoke_pointer(Gesture::Down, from.0, from.1, false);
            ui.invoke_pointer(Gesture::Drag, x(560.), 110., false);
            let to = point(2);
            ui.invoke_pointer(Gesture::Up, to.0, to.1, false);
            for (state, kind, look) in [
                ("angled", Command::RouteAngled, 2.),
                ("curved", Command::RouteCurved, 0.),
                ("straight", Command::RouteStraight, 0.),
            ] {
                ui.invoke_command(kind);
                ui.invoke_pointer(Gesture::Leave, 0., 0., false);
                shot(&format!("route-{state}"));
                let handle = ui
                    .get_bends()
                    .iter()
                    .filter(|b| b.length == look)
                    .max_by(|a, b| a.y.total_cmp(&b.y));
                let Some(handle) = handle else {
                    panic!("no handle on the {state} connector");
                };
                ui.invoke_pointer(Gesture::Down, handle.x, handle.y, false);
                ui.invoke_pointer(Gesture::Drag, handle.x + 30., handle.y + 50., false);
                shot(&format!("bend-{state}"));
                ui.invoke_pointer(Gesture::Up, handle.x + 30., handle.y + 50., false);
                shot(&format!("bent-{state}"));
                ui.invoke_command(Command::RouteReset);
            }
            // Labels and looks: typing, dragging, arrowheads, several lines.
            ui.invoke_command(Command::RouteCurved);
            let key = |text: slint::SharedString| {
                let window = ui.window();
                window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                window.dispatch_event(WindowEvent::KeyReleased { text });
            };
            for letter in (if rtl { "نسخة 2" } else { "Copy 2" }).chars() {
                key(letter.into());
            }
            assert!(ui.get_typing_open());
            shot("label-typing");
            key(slint::platform::Key::Return.into());
            shot("label");
            let held = ui.get_label_boxes().row_data(0).unwrap();
            let (hx, hy) = (held.left + held.w / 2., held.top + held.h / 2.);
            ui.invoke_pointer(Gesture::Down, hx, hy, false);
            // Between the curve and the connector above it.
            let up = hy - 40.;
            ui.invoke_pointer(Gesture::Drag, hx, up, false);
            assert!(!ui.get_held_label().is_empty());
            shot("label-held");
            ui.invoke_pointer(Gesture::Up, hx, up, false);
            shot("label-moved");
            ui.invoke_command(Command::EndArrow);
            assert_eq!(ui.get_heads_open(), 2);
            shot("heads");
            ui.invoke_choose_head(false, 11);
            shot("head");
            ui.invoke_command(Command::SelectLines);
            assert!(ui.get_selection().lines > 2);
            shot("several");
            ui.hide().unwrap();
        }
    }
}

/// What "Update now" shows with several windows open: the question about
/// unsaved changes, what it waits for, and why it stopped.
#[test]
#[ignore = "writes PNG files; set ROSOOM_SHOTS"]
fn update_windows() {
    use maktab_kit::update::{
        Lang,
        peers::{Progress, Stopped},
    };
    let dir = std::path::PathBuf::from(std::env::var_os("ROSOOM_SHOTS").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    init_renderer();
    let config = rosoom_slint::update::default_update_config().unwrap();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
    for (locale, rtl, lang, file) in [
        ("en", false, Lang::En, "Contract_approval.drawio"),
        ("ar", true, Lang::Ar, "اعتماد_العقود.drawio"),
    ] {
        for (mode, dark) in [("dark", true), ("light", false)] {
            let folder = if dark {
                docs.clone()
            } else {
                docs.join("light")
            };
            let ui = editor(Some(&folder.join(file))).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let shot = |name: &str| dir.join(format!("update-{name}-{locale}-{mode}.png"));
            let banner = |phase, message: String| {
                ui.set_update_phase(phase);
                ui.set_update_message(message.into());
            };
            use rosoom_slint::UpdatePhase;
            banner(
                UpdatePhase::Waiting,
                Progress::CloseOthers.message(&config, lang),
            );
            capture(&ui, &shot("waiting"));
            banner(
                UpdatePhase::Blocked,
                Stopped::Refused.message(&config, lang),
            );
            capture(&ui, &shot("stopped"));
            banner(UpdatePhase::Idle, String::new());
            ui.set_asking_update(true);
            ui.set_confirm_close(true);
            capture(&ui, &shot("question"));
            ui.hide().unwrap();
        }
    }
}

/// Connector labels and a text without a colour in the file, on a page that is
/// dark or light itself.
#[test]
#[ignore = "writes PNG files; set ROSOOM_SHOTS"]
fn labels_without_a_colour() {
    let dir = std::path::PathBuf::from(std::env::var_os("ROSOOM_SHOTS").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    init_renderer();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
    for (locale, rtl, file, words) in [
        (
            "en",
            false,
            "Contract_approval.drawio",
            "Text without a colour",
        ),
        ("ar", true, "اعتماد_العقود.drawio", "نص بلا لون"),
    ] {
        for (theme, dark, from, paper) in [
            ("dark", true, docs.clone(), "#1C1F24"),
            ("light", false, docs.join("light"), "#FFFFFF"),
        ] {
            let text = std::fs::read_to_string(from.join(file)).unwrap();
            let mut plain = String::new();
            for line in text.lines() {
                match line.split_once("fontColor=") {
                    Some((start, rest)) if line.contains("edge=\"1\"") => {
                        plain.push_str(start);
                        plain.push_str(rest.split_once(';').unwrap().1);
                    }
                    _ => plain.push_str(line),
                }
                plain.push('\n');
            }
            let free = format!(
                r#"<mxCell id="free" value="{words}" style="text;html=0;align=center;fontSize=16;" vertex="1" parent="1"><mxGeometry x="340" y="640" width="330" height="30" as="geometry"/></mxCell></root>"#
            );
            let plain = plain
                .replacen(
                    "<mxGraphModel ",
                    &format!("<mxGraphModel background=\"{paper}\" "),
                    1,
                )
                .replacen("</root>", &free, 1);
            let path = std::env::temp_dir().join(format!("rosoom-plain-{locale}-{theme}.drawio"));
            std::fs::write(&path, plain).unwrap();
            let ui = editor(Some(&path)).unwrap();
            std::fs::remove_file(&path).unwrap();
            ui.show().unwrap();
            let window = ui.window();
            let size = PhysicalSize::new(2880, 1800);
            window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2. });
            window.set_size(size);
            window.dispatch_event(WindowEvent::Resized {
                size: size.to_logical(2.),
            });
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let name = format!("editor-{locale}-plain-labels-{theme}@2x.png");
            capture(&ui, &dir.join(name));
            ui.hide().unwrap();
        }
    }
}

/// A drawing made for white paper in the dark appearance, on the dark page and
/// flipped to white.
#[test]
#[ignore = "writes PNG files; set ROSOOM_SHOTS"]
fn dark_page() {
    let dir = std::path::PathBuf::from(std::env::var_os("ROSOOM_SHOTS").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    init_renderer();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/light");
    for (locale, rtl, file) in [
        ("en", false, "Contract_approval.drawio"),
        ("ar", true, "اعتماد_العقود.drawio"),
    ] {
        let ui = editor(Some(&docs.join(file))).unwrap();
        ui.show().unwrap();
        let window = ui.window();
        let size = PhysicalSize::new(2880, 1800);
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2. });
        window.set_size(size);
        window.dispatch_event(WindowEvent::Resized {
            size: size.to_logical(2.),
        });
        speak(rtl);
        if !ui.get_dark() {
            ui.invoke_toggle_theme();
        }
        capture(&ui, &dir.join(format!("dark-page-{locale}@2x.png")));
        ui.invoke_toggle_page_color();
        capture(&ui, &dir.join(format!("dark-page-{locale}-white@2x.png")));
        ui.invoke_toggle_page_color();
        ui.hide().unwrap();
    }
}

/// A cloud, a class and a sequence diagram, a floor plan and tables in dark
/// colors on each dark page.
#[test]
#[ignore = "writes PNG files; set ROSOOM_SHOTS"]
fn dark_page_colors() {
    use maktab_kit::{settings, shared};
    let dir = std::path::PathBuf::from(std::env::var_os("ROSOOM_SHOTS").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    init_renderer();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
    let cloud = std::fs::read_to_string(docs.join("orders-en.drawio")).unwrap();
    // Dividers, an accent and a dark floor without a line, once they are not on
    // the background of the page.
    let gallery = |name: &str| {
        let all = std::fs::read_to_string(docs.join("gallery").join(name)).unwrap();
        let all = all.replace(r##"background="#191D23""##, "");
        let dark = all.match_indices("<diagram ").nth(2).unwrap().0;
        let end = dark + all[dark..].find("</diagram>").unwrap();
        format!("<mxfile>{}</diagram></mxfile>", &all[dark..end])
    };
    for (name, rtl, text) in [
        ("cloud", false, cloud),
        ("classes", false, classes(false)),
        ("sequence", true, sequence(true)),
        ("shapes", false, gallery("floor-plan.drawio")),
        ("uml", false, gallery("uml.drawio")),
        ("database", false, gallery("database.drawio")),
        ("swimlanes", false, gallery("swimlanes.drawio")),
    ] {
        let file = std::env::temp_dir().join(format!("rosoom-color-{name}.drawio"));
        std::fs::write(&file, text).unwrap();
        let ui = editor(Some(&file)).unwrap();
        std::fs::remove_file(&file).unwrap();
        ui.show().unwrap();
        let window = ui.window();
        let size = PhysicalSize::new(2880, 1800);
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2. });
        window.set_size(size);
        window.dispatch_event(WindowEvent::Resized {
            size: size.to_logical(2.),
        });
        speak(rtl);
        for (color, page) in [
            ("graphite", shared::DarkPage::Graphite),
            ("slate", shared::DarkPage::Slate),
            ("warm-charcoal", shared::DarkPage::WarmCharcoal),
        ] {
            settings::change(shared::Choices {
                theme: Some(shared::Theme::Dark),
                dark_page: Some(page),
                dark_pages: Some(true),
                ..Default::default()
            });
            assert!(ui.get_page_dark() && !ui.get_page_own_look(), "{name}");
            capture(&ui, &dir.join(format!("dark-page-{color}-{name}@2x.png")));
        }
        ui.hide().unwrap();
    }
}

/// About Rosoom, with the version and its copy button.
#[test]
#[ignore = "writes PNG files; set ROSOOM_SHOTS"]
fn about_window() {
    let dir = std::path::PathBuf::from(std::env::var_os("ROSOOM_SHOTS").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    init_renderer();
    for (locale, rtl) in [("en", false), ("ar", true)] {
        for (mode, dark) in [("dark", true), ("light", false)] {
            let ui = editor(None).unwrap();
            ui.show().unwrap();
            let window = ui.window();
            let size = PhysicalSize::new(2880, 1800);
            window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2. });
            window.set_size(size);
            window.dispatch_event(WindowEvent::Resized {
                size: size.to_logical(2.),
            });
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            ui.invoke_open_about();
            capture(&ui, &dir.join(format!("about-{locale}-{mode}@2x.png")));
            ui.hide().unwrap();
        }
    }
}

/// Settings, help and the question before help opens the website.
#[test]
#[ignore = "writes PNG files; set ROSOOM_SHOTS"]
fn settings_and_help() {
    use maktab_kit::settings;
    use rosoom_slint::{HelpWindow, MaktabHelp, MaktabSettings, SettingsWindow};
    fn large(window: &slint::Window, width: u32, height: u32) {
        let size = PhysicalSize::new(width * 2, height * 2);
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2. });
        window.set_size(size);
        window.dispatch_event(WindowEvent::Resized {
            size: size.to_logical(2.),
        });
    }
    fn draw(window: &slint::Window, path: &Path) {
        // Layout that depends on the size settles over a few frames.
        for _ in 0..3 {
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
            window.take_snapshot().unwrap();
        }
        let shot = window.take_snapshot().unwrap();
        let size = rosoom_render::sk::IntSize::from_wh(shot.width(), shot.height()).unwrap();
        rosoom_render::sk::Pixmap::from_vec(shot.as_bytes().to_vec(), size)
            .unwrap()
            .save_png(path)
            .unwrap();
    }
    let dir = std::path::PathBuf::from(std::env::var_os("ROSOOM_SHOTS").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    init_renderer();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
    let ui = editor(Some(&docs.join("example.drawio"))).unwrap();
    ui.show().unwrap();
    large(ui.window(), 1440, 900);
    for (locale, rtl) in [("en", false), ("ar", true)] {
        speak(rtl);
        for (mode, dark) in [("dark", true), ("light", false)] {
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let file = |what: &str| dir.join(format!("{what}-{locale}-{mode}@2x.png"));
            ui.global::<MaktabSettings>().invoke_open();
            let window = settings::window::<SettingsWindow>().unwrap();
            // As tall as its sections, as on a real screen.
            draw(window.window(), &file("settings"));
            let height = window.global::<MaktabSettings>().get_needed();
            large(window.window(), 560, height.ceil() as u32);
            draw(window.window(), &file("settings"));
            window.hide().unwrap();
            ui.global::<MaktabHelp>()
                .invoke_open("settings-and-themes".into());
            let window = settings::window::<HelpWindow>().unwrap();
            large(window.window(), 940, 640);
            draw(window.window(), &file("help"));
            window.global::<MaktabHelp>().invoke_online();
            window.hide().unwrap();
            assert!(!ui.get_link_prompt().is_empty(), "the question shows");
            capture(&ui, &file("help-online"));
            ui.set_link_prompt("".into());
        }
    }
    ui.hide().unwrap();
}

/// A label with parts that look different, before and after its words change.
#[test]
#[ignore = "writes label previews; set ROSOOM_SHOTS"]
fn formatted_label() {
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (locale, rtl, label, new) in [
        (
            "en",
            false,
            r##"<b><font style="font-size: 20px;">Supplier review</font></b><br><font color="#0b6e6e">Due <i>Monday</i></font><ul><li><b>Check</b> the contract</li><li>Call finance</li></ul>"##,
            "Contract approval\nDue Thursday at 10\n• Read the new contract\n• Call the legal team",
        ),
        (
            "ar",
            true,
            r##"<b><font style="font-size: 20px;">مراجعة المورّد</font></b><br><font color="#0b6e6e">الموعد <i>الاثنين</i></font><ul><li><b>راجع</b> العقد</li><li>اتصل بالمالية</li></ul>"##,
            "اعتماد العقد\nالموعد الخميس، قاعة 10\n• اقرأ العقد الجديد\n• اتصل بالفريق القانوني",
        ),
    ] {
        let value = label
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;");
        let side = if rtl {
            "align=right;textDirection=rtl;"
        } else {
            "align=left;"
        };
        let xml = format!(
            r##"<mxGraphModel pageWidth="1000" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" vertex="1" parent="1" value="{value}" style="rounded=1;arcSize=6;whiteSpace=wrap;html=1;fontSize=15;spacing=16;fillColor=#d9f0ee;strokeColor=#0b6e6e;fontColor=#17323a;{side}"><mxGeometry x="330" y="220" width="340" height="200" as="geometry"/></mxCell></root></mxGraphModel>"##
        );
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("label.drawio");
        std::fs::write(&path, xml).unwrap();
        for (theme, dark) in [("dark", true), ("light", false)] {
            let ui = editor(Some(&path)).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let shot = |state: &str| {
                save(
                    &ui,
                    &dir.join(format!("editor-label-{locale}-{state}-{theme}.png")),
                );
            };
            ui.invoke_pointer(Gesture::Down, 500., 230., false);
            ui.invoke_pointer(Gesture::Up, 500., 230., false);
            shot("before");
            ui.invoke_edit(Field::Label, new.into());
            assert!(ui.get_error().is_empty() && !ui.get_label_formatting_lost());
            shot("after");
            // A row more, and two that became one.
            let rows: Vec<&str> = new.split('\n').collect();
            let more = if rtl {
                "أرسل النسخة"
            } else {
                "Send the copy"
            };
            let last = rows[3].trim_start_matches("• ");
            let comma = if rtl { "،" } else { "," };
            let list = format!(
                "{}\n{}\n{}{comma} {last}\n• {more}",
                rows[0], rows[1], rows[2]
            );
            ui.invoke_edit(Field::Label, list.into());
            assert!(ui.get_error().is_empty() && !ui.get_label_formatting_lost());
            shot("list");
            ui.hide().unwrap();
        }
    }
}

/// Words of a label that are selected on the shape, and the address of a link.
#[test]
#[ignore = "writes label previews; set ROSOOM_SHOTS"]
fn label_written_on_its_shape() {
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("words.drawio");
    for (locale, rtl, rows) in [
        (
            "en",
            false,
            ["Order review", "Check stock", "Send invoice 12"],
        ),
        (
            "ar",
            true,
            ["مراجعة الطلب", "فحص المخزون", "إرسال فاتورة PDF"],
        ),
    ] {
        let [title, first, second] = rows;
        let value = format!("<b>{title}</b><ul><li>{first}</li><li>{second}</li></ul>");
        let value = value.replace('<', "&lt;");
        let direction = if rtl { "textDirection=rtl;" } else { "" };
        std::fs::write(&path, format!(
            r##"<mxGraphModel pageWidth="1000" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" vertex="1" parent="1" value="{value}" style="rounded=1;arcSize=6;whiteSpace=wrap;html=1;fontSize=20;fillColor=#d9f0ee;strokeColor=#0b6e6e;fontColor=#17323a;{direction}"><mxGeometry x="340" y="240" width="320" height="160" as="geometry"/></mxCell></root></mxGraphModel>"##
        )).unwrap();
        for (theme, dark) in [("dark", true), ("light", false)] {
            let ui = editor(Some(&path)).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            for phase in [
                Gesture::Down,
                Gesture::Up,
                Gesture::Down,
                Gesture::Double,
                Gesture::Up,
            ] {
                ui.invoke_pointer(phase, 500., 320., false);
            }
            assert!(ui.get_text_open());
            // The caret at the end of the title, and then the last row.
            ui.set_text_from(title.len() as i32);
            ui.set_text_to(title.len() as i32);
            ui.set_text_again(ui.get_text_again() + 1);
            save(
                &ui,
                &dir.join(format!("editor-words-{locale}-caret-{theme}.png")),
            );
            let label = ui.get_selection().label;
            ui.set_text_from((label.len() - second.len()) as i32);
            ui.set_text_to(label.len() as i32);
            ui.set_text_again(ui.get_text_again() + 1);
            save(
                &ui,
                &dir.join(format!("editor-words-{locale}-selected-{theme}.png")),
            );
            ui.set_address_open(true);
            save(
                &ui,
                &dir.join(format!("editor-words-{locale}-link-{theme}.png")),
            );
            ui.hide().unwrap();
        }
    }
}

/// A label with a table says before the edit what an edit can take away.
#[test]
#[ignore = "writes label previews; set ROSOOM_SHOTS"]
fn label_with_a_table() {
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("table.drawio");
    for (locale, rtl, cells) in [
        ("en", false, ["Owner", "Finance", "Due", "Monday"]),
        ("ar", true, ["المسؤول", "المالية", "الموعد", "الاثنين"]),
    ] {
        let [a, b, c, d] = cells;
        let value = format!(
            "<table><tr><td><b>{a}</b></td><td>{b}</td></tr><tr><td><b>{c}</b></td><td>{d}</td></tr></table>"
        )
        .replace('<', "&lt;");
        std::fs::write(&path, format!(
            r##"<mxGraphModel pageWidth="1000" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" vertex="1" parent="1" value="{value}" style="rounded=1;arcSize=6;whiteSpace=wrap;html=1;fontSize=15;fillColor=#d9f0ee;strokeColor=#0b6e6e;fontColor=#17323a;"><mxGeometry x="380" y="260" width="240" height="120" as="geometry"/></mxCell></root></mxGraphModel>"##
        )).unwrap();
        for (theme, dark) in [("dark", true), ("light", false)] {
            let ui = editor(Some(&path)).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            ui.invoke_pointer(Gesture::Down, 500., 320., false);
            ui.invoke_pointer(Gesture::Up, 500., 320., false);
            assert_eq!(ui.get_selection().label_holds, 1);
            save(
                &ui,
                &dir.join(format!("editor-label-{locale}-table-{theme}.png")),
            );
            ui.hide().unwrap();
        }
    }
}

/// The next shape from a side arrow: before the click, after it, and a flow
/// that was drawn this way.
#[test]
#[ignore = "writes connector previews; set ROSOOM_SHOTS"]
fn next_shape() {
    use rosoom_slint::Nav;
    let Some(root) = std::env::var_os("ROSOOM_SHOTS") else {
        return;
    };
    let dir = Path::new(&root);
    std::fs::create_dir_all(dir).unwrap();
    init_renderer();
    for (locale, rtl, names) in [
        (
            "en",
            false,
            [
                "Request received",
                "Complete?",
                "Approve",
                "Ask for details",
            ],
        ),
        (
            "ar",
            true,
            ["استلام الطلب", "مكتمل؟", "اعتماد", "طلب التفاصيل"],
        ),
    ] {
        let x = |left: f32| if rtl { 1000. - 160. - left } else { left };
        let forward = if rtl { Nav::Left } else { Nav::Right };
        for (theme, dark) in [("dark", true), ("light", false)] {
            let ui = editor(None).unwrap();
            ui.window().set_size(PhysicalSize::new(1440, 900));
            ui.show().unwrap();
            speak(rtl);
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            let shot = |state: &str| {
                save(
                    &ui,
                    &dir.join(format!("editor-next-{locale}-{state}-{theme}.png")),
                );
            };
            ui.invoke_insert(0);
            for (field, value) in [
                (Field::Width, 160.),
                (Field::Height, 80.),
                (Field::X, x(80.)),
                (Field::Y, 200.),
            ] {
                ui.invoke_edit(field, value.to_string().into());
            }
            ui.invoke_paint(Field::Fill, slint::Color::from_rgb_u8(217, 240, 238));
            ui.invoke_edit(Field::Label, names[0].into());
            let hover = |x: f32, y: f32| ui.invoke_pointer(Gesture::Hover, x, y, false);
            hover(x(80.) + 80., 240.);
            let side = if rtl { 180. } else { 0. };
            let arrow = ui.get_side_arrows().iter().find(|a| a.angle == side);
            let arrow = arrow.unwrap();
            hover(arrow.x, arrow.y);
            shot("arrow");
            ui.invoke_pointer(Gesture::Down, arrow.x, arrow.y, false);
            ui.invoke_pointer(Gesture::Up, arrow.x, arrow.y, false);
            assert!(ui.get_offer_open());
            shot("added");
            ui.invoke_choose_offer(3);
            ui.invoke_edit(Field::Label, names[1].into());
            assert!(ui.invoke_grow(forward, false));
            ui.invoke_edit(Field::Label, names[2].into());
            let b = ui.get_selection();
            ui.invoke_command(rosoom_slint::Command::Cancel);
            // Back to the question, and one more beside the first answer.
            let question = (x(320.) + 80., 240.);
            ui.invoke_pointer(Gesture::Down, question.0, question.1, false);
            ui.invoke_pointer(Gesture::Up, question.0, question.1, false);
            assert!(ui.invoke_grow(forward, false));
            assert!(ui.get_selection().top > b.top);
            ui.invoke_edit(Field::Label, names[3].into());
            assert!(ui.get_error().is_empty(), "{}", ui.get_error());
            shot("flow");
            ui.hide().unwrap();
        }
    }
}
