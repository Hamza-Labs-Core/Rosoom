// SPDX-License-Identifier: MPL-2.0
//! Screenshots of the editor and the viewer, drawn by the software renderer
//! without opening a window:
//!
//! `ROSOOM_SHOTS=<folder> cargo test -p rosoom-slint --test screenshots -- --ignored`
//!
//! Arabic and English, dark and light, and a tooltip on a toolbar button.
use i_slint_backend_testing::{ElementHandle, ElementQuery};
use rosoom_slint::{Gesture, editor, viewer};
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};
use std::{path::Path, time::Duration};

fn save(ui: &impl ComponentHandle, path: &Path) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    let shot = ui.window().take_snapshot().expect("snapshot");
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
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        },
    )))
    .unwrap();
    // Tests run in the crate folder; the example drawing is in the repository.
    std::env::set_current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("..")).unwrap();

    let ui = editor(Some(Path::new("docs/example.drawio"))).unwrap();
    ui.window().set_size(PhysicalSize::new(1440, 900));
    ui.show().unwrap();
    ui.invoke_pointer(Gesture::Down, 510., 200., false);
    ui.invoke_pointer(Gesture::Up, 510., 200., false);
    for (name, rtl, dark) in [
        ("ar-dark", true, true),
        ("ar-light", true, false),
        ("en-dark", false, true),
        ("en-light", false, false),
    ] {
        ui.set_rtl(rtl);
        if ui.get_dark() != dark {
            ui.invoke_toggle_theme();
        }
        save(&ui, &dir.join(format!("editor-{name}.png")));
        if dark {
            let shot = ui.window().take_snapshot().unwrap();
            let paper = shot
                .as_bytes()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[..3] == [57, 58, 60])
                .count();
            assert!(paper > 100_000, "expected a Graphite canvas");
        } else {
            let tokens = ui.global::<rosoom_slint::Tokens>();
            let actual = ui.window().take_snapshot().unwrap();
            assert_eq!((actual.width(), actual.height()), (1440, 900));
            tokens.set_document_chrome(false);
            let baseline = ui.window().take_snapshot().unwrap();
            assert!(actual.as_bytes() == baseline.as_bytes());
            tokens.set_document_chrome(true);
        }
    }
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
    if hover(&ui, &["Undo (Ctrl+Z)", "Undo"]) {
        save(&ui, &dir.join("editor-en-light-tooltip.png"));
    }
    ui.window().dispatch_event(WindowEvent::PointerExited);
    ui.set_rtl(true);
    if hover(&ui, &["توصيل (C)", "توصيل"]) {
        save(&ui, &dir.join("editor-ar-light-tooltip.png"));
    }
    ui.window().dispatch_event(WindowEvent::PointerExited);
    ui.hide().unwrap();

    let doc = rosoom_core::parse(include_bytes!("../../docs/example.drawio")).unwrap();
    let ui = viewer(doc).unwrap();
    ui.window().set_size(PhysicalSize::new(1440, 900));
    ui.show().unwrap();
    for (name, dark) in [("ar-dark", true), ("ar-light", false)] {
        ui.set_dark(dark);
        save(&ui, &dir.join(format!("viewer-{name}.png")));
    }
    if hover(&ui, &["تكبير العرض", "+"]) {
        save(&ui, &dir.join("viewer-ar-light-tooltip.png"));
    }
    ui.hide().unwrap();
}
