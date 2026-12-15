// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{Page, parse};
use rosoom_slint::viewer;
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

#[test]
fn worker_keeps_previous_page_on_error_and_fits_on_success() {
    i_slint_backend_testing::init_integration_test_with_system_time();
    let mut d = parse(include_bytes!("../../docs/example.drawio")).unwrap();
    d.pages.push(Page::new("bad", 0., 0.));
    let window = viewer(d).unwrap();
    assert_eq!(window.get_sheet_height(), 0.);
    let phase = std::rc::Rc::new(Cell::new(0));
    let state = phase.clone();
    let weak = window.as_weak();
    let timer = Timer::default();
    let start = Instant::now();
    timer.start(TimerMode::Repeated, Duration::from_millis(20), move || {
        let ui = weak.unwrap();
        if start.elapsed() > Duration::from_secs(15) {
            slint::quit_event_loop().unwrap();
            return;
        }
        match state.get() {
            0 if ui.get_frame().size().width > 0 => {
                ui.invoke_scroll(1., 0., 0.);
                ui.set_status("old error".into());
                ui.invoke_request_detail(0., 0., 900., 485., 500., 400.);
                state.set(4);
            }
            4 if ui.get_detail().size().width > 0 => {
                assert!(ui.get_status().is_empty(), "stale detail status");
                ui.invoke_scroll(1., 0., 0.);
                assert!(ui.get_detail().size().width > 0, "detail cleared on zoom");
                ui.set_status("old detail error".into());
                ui.invoke_fit();
                assert!(ui.get_status().is_empty());
                assert_eq!(ui.get_detail().size().width, 0);
                ui.invoke_scroll(1., 0., 0.);
                ui.invoke_request_page(2);
                state.set(1);
            }
            1 if !ui.get_status().is_empty() => {
                assert_eq!(ui.get_page(), 0);
                assert_eq!(ui.get_zoom(), 1.25);
                ui.invoke_request_page(0);
                ui.invoke_request_page(1);
                state.set(2);
            }
            2 if ui.get_page() == 1 => {
                assert_eq!(ui.get_zoom(), 1.);
                assert!(ui.get_status().is_empty());
                state.set(3);
                slint::quit_event_loop().unwrap();
            }
            _ => (),
        }
    });
    window.run().unwrap();
    assert_eq!(phase.get(), 3, "worker stalled");
}
