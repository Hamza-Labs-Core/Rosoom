// SPDX-License-Identifier: MPL-2.0
//! The zoom worker of the window with a drawing that is view only.
use rosoom_slint::editor;
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::Cell, rc::Rc, time::Duration};

#[path = "support/view_only.rs"]
mod view_only;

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
    ui.invoke_refresh_view();
    // The jump keeps the old pixels, enlarged, until the sharp ones arrive.
    ui.set_zoom(3.);
    ui.invoke_refresh_view();
    let old = ui.get_tiles();
    ui.invoke_pan_view(-400., 0.);
    assert!(ui.get_zoom_preview());
    assert!(old == ui.get_tiles());
    let done = Rc::new(Cell::new(false));
    let (seen, weak, timer) = (done.clone(), ui.as_weak(), Timer::default());
    timer.start(TimerMode::Repeated, Duration::from_millis(20), move || {
        if !weak.unwrap().get_zoom_preview() {
            seen.set(true);
            slint::quit_event_loop().unwrap();
        }
    });
    Timer::single_shot(Duration::from_secs(20), || {
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop().unwrap();
    assert!(done.get(), "worker stalled");
    assert!(old != ui.get_tiles());
    assert_eq!(ui.get_painted_scale(), ui.get_raster_scale());

    // Another page fits the window.
    ui.invoke_switch_page(1);
    assert_eq!(ui.get_page(), 1);
    assert!(old != ui.get_tiles() && ui.get_error().is_empty());
    ui.hide().unwrap();
}
