// SPDX-License-Identifier: MPL-2.0
use rosoom_slint::editor;
use slint::ComponentHandle;
#[test]
fn interactive_zoom_keeps_previous_pixels_until_latest_scale_is_ready() {
    use std::time::Duration;
    i_slint_backend_testing::init_integration_test_with_system_time();
    let ui = editor(None).unwrap();
    ui.window().set_size(slint::PhysicalSize::new(1024, 700));
    ui.show().unwrap();
    ui.invoke_refresh_view();
    // A large jump must not synchronously replace the visible pixels.
    ui.set_zoom(3.);
    ui.invoke_refresh_view();
    let first = ui.get_tiles();
    ui.invoke_pan_view(-400., 0.);
    assert!(ui.get_zoom_preview());
    assert!(first == ui.get_tiles());
    // The pending jump must never replace an edit, even after undo.
    ui.invoke_insert(0);
    assert_eq!(ui.get_nodes(), 1);
    assert!(first != ui.get_tiles());
    ui.invoke_command(rosoom_slint::Command::Undo);
    assert_eq!(ui.get_nodes(), 0);
    let tiles = ui.get_tiles();
    ui.invoke_step_zoom(0.1);
    ui.invoke_refresh_view();
    assert!(ui.get_zoom_preview());
    assert!(tiles == ui.get_tiles());
    ui.invoke_step_zoom(0.1);
    ui.invoke_refresh_view();
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(20),
        move || {
            if !weak.unwrap().get_zoom_preview() {
                slint::quit_event_loop().unwrap();
            }
        },
    );
    slint::Timer::single_shot(Duration::from_secs(20), || {
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop().unwrap();
    assert!(!ui.get_zoom_preview());
    assert_eq!(ui.get_nodes(), 0);
    assert_eq!(ui.get_painted_scale(), ui.get_raster_scale());
    assert!(tiles != ui.get_tiles());
    ui.hide().unwrap();
}
