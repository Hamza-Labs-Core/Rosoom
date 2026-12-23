// SPDX-License-Identifier: MPL-2.0
//! The zoom worker of the window with a drawing that is view only.
use rosoom_slint::{EditorWindow, editor};
use slint::{ComponentHandle, Model, Timer, TimerMode};
use std::{cell::Cell, path::Path, rc::Rc, time::Duration};

#[path = "support/view_only.rs"]
mod view_only;

/// Run the event loop until the picture on screen is the wanted one.
fn painted(ui: &EditorWindow) {
    let done = Rc::new(Cell::new(false));
    let (seen, weak, timer) = (done.clone(), ui.as_weak(), Timer::default());
    timer.start(TimerMode::Repeated, Duration::from_millis(20), move || {
        let ui = weak.unwrap();
        if !ui.get_zoom_preview() && ui.get_painted_scale() == ui.get_raster_scale() {
            seen.set(true);
            slint::quit_event_loop().unwrap();
        }
    });
    let limit = Timer::default();
    limit.start(TimerMode::SingleShot, Duration::from_secs(20), || {
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop().unwrap();
    assert!(done.get(), "worker stalled");
}

#[test]
fn a_viewed_page_stays_on_screen_until_the_next_picture_is_ready() {
    i_slint_backend_testing::init_integration_test_with_system_time();
    let file = std::env::temp_dir().join(format!("rosoom-worker-{}.drawio", std::process::id()));
    std::fs::write(&file, view_only::drawing(false, "")).unwrap();
    let ui = editor(Some(&file)).unwrap();
    std::fs::remove_file(&file).unwrap();
    assert!(ui.get_view_only());
    ui.window().set_size(slint::PhysicalSize::new(1024, 700));
    ui.show().unwrap();
    // Opening does not wait for the picture, and the event loop delivers it.
    assert_eq!(ui.get_tiles().row_count(), 0);
    assert!(ui.get_zoom_preview());
    painted(&ui);
    assert!(ui.get_tiles().row_count() > 0);
    // The jump keeps the old pixels, enlarged, until the sharp ones arrive.
    ui.set_zoom(3.);
    ui.invoke_refresh_view();
    let old = ui.get_tiles();
    ui.invoke_pan_view(-400., 0.);
    assert!(ui.get_zoom_preview());
    assert!(old == ui.get_tiles());
    painted(&ui);
    assert!(old != ui.get_tiles());
    assert_eq!(ui.get_painted_scale(), ui.get_raster_scale());

    // Another page fits the window.
    let last = ui.get_tiles();
    ui.invoke_switch_page(1);
    assert_eq!(ui.get_page(), 1);
    assert!(last == ui.get_tiles(), "the last picture stays meanwhile");
    // Pages chosen quickly: only the picture of the last one is shown.
    ui.invoke_switch_page(2);
    ui.invoke_switch_page(1);
    painted(&ui);
    let second = ui.get_tiles();
    assert!(last != second && ui.get_error().is_empty());
    assert_eq!(ui.get_painted_scale(), ui.get_raster_scale());

    // A new size of the window keeps the picture too.
    ui.window().set_size(slint::PhysicalSize::new(1440, 900));
    ui.invoke_refresh_view();
    assert!(ui.get_zoom_preview() && second == ui.get_tiles());
    painted(&ui);
    assert!(second != ui.get_tiles());

    // A picture that is late does not cover a diagram opened meanwhile.
    ui.invoke_switch_page(0);
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/Contract_approval.drawio");
    ui.invoke_open_file(example.to_str().unwrap().into());
    assert!(!ui.get_view_only());
    let diagram = ui.get_tiles();
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_secs(2), move || {
        assert!(weak.unwrap().get_nodes() > 0);
        slint::quit_event_loop().unwrap();
    });
    slint::run_event_loop().unwrap();
    ui.set_zoom_preview(false);
    assert!(diagram == ui.get_tiles());
    ui.hide().unwrap();
}
