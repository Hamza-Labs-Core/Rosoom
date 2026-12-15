// SPDX-License-Identifier: MPL-2.0
use rosoom_core::*;
use rosoom_slint::*;
use slint::{ComponentHandle, Model};
#[test]
fn interactions() {
    i_slint_backend_testing::init_no_event_loop();
    let mut doc = parse(include_bytes!("../../docs/example.drawio")).unwrap();
    doc.pages.push(Page::new("Broken", 0., 0.));
    let ui = viewer(doc).unwrap();
    assert_eq!(
        ui.get_pages().row_data(0).unwrap().as_str(),
        "مراجعة المستند"
    );
    assert_eq!(ui.get_zoom(), 1.);
    ui.invoke_scroll(0., 50., 30.);
    assert_eq!(ui.get_zoom(), 1.);
    ui.invoke_scroll(1., 50., 30.);
    assert_eq!(ui.get_pan_x(), -12.5);
    for _ in 0..20 {
        ui.invoke_scroll(1., 0., 0.);
    }
    assert_eq!(ui.get_zoom(), 10.);
    ui.invoke_request_page(2);
    assert_eq!(ui.get_zoom(), 10.);
    let _ = ui.as_weak();
}
