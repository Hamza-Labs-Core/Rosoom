// SPDX-License-Identifier: MPL-2.0
//! RosoomViewer in the window of a host, with pages painted by `frame`.
use i_slint_backend_testing::ElementHandle;
use rosoom_core::{Page, parse};
use rosoom_slint::frame;
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, ModelRc, PhysicalSize, VecModel};
use std::{cell::Cell, rc::Rc, time::Duration};

mod host {
    #![allow(clippy::all, dead_code)]
    include!(concat!(env!("OUT_DIR"), "/embed.rs"));
}
use host::{Embed, TooltipState};

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

fn embed() -> Embed {
    i_slint_backend_testing::init_no_event_loop();
    let doc = parse(include_bytes!("../../docs/example.drawio")).unwrap();
    let ui = Embed::new().unwrap();
    let names: Vec<_> = doc.pages.iter().map(|p| p.name.as_str().into()).collect();
    ui.set_pages(ModelRc::new(VecModel::from(names)));
    ui.set_frame(frame(&doc.pages[0]).unwrap());
    ui.window().set_size(PhysicalSize::new(1440, 900));
    ui.show().unwrap();
    wait(1);
    ui
}

fn button(ui: &Embed, label: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        .find(|e| e.size().width > 0.)
        .unwrap_or_else(|| panic!("a button named {label:?}"))
}

#[test]
fn a_page_without_a_size_has_no_frame() {
    assert!(frame(&Page::new("Broken", 0., 0.)).is_err());
}

#[test]
fn zoom_follows_the_pointer_and_pages_are_requested() {
    let ui = embed();
    assert!(ui.get_sheet_height() > 0.);
    assert_eq!(ui.get_zoom(), 1.);
    ui.invoke_scroll(0., 50., 30.);
    assert_eq!(ui.get_zoom(), 1.);
    ui.invoke_scroll(1., 50., 30.);
    assert_eq!(ui.get_pan_x(), -12.5);
    for _ in 0..20 {
        ui.invoke_scroll(1., 0., 0.);
    }
    assert_eq!(ui.get_zoom(), 10.);
    let asked = Rc::new(Cell::new(None));
    let page = asked.clone();
    ui.on_request_page(move |i| page.set(Some(i)));
    button(&ui, "مراجعة المستند").invoke_accessible_default_action();
    assert_eq!(asked.get(), Some(0));
}

#[test]
fn buttons_are_icons_with_tooltips() {
    let ui = embed();
    ui.set_dark(false);
    wait(1);
    for label in ["حول رسوم", "ملاءمة للنافذة", "تصغير العرض"] {
        button(&ui, label);
    }
    let zoom_in = button(&ui, "تكبير العرض");
    let (at, size) = (zoom_in.absolute_position(), zoom_in.size());
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.),
    });
    wait(700);
    let tip = ui.global::<TooltipState>();
    assert!(tip.get_visible());
    assert_eq!(tip.get_text(), "تكبير العرض");
    zoom_in.invoke_accessible_default_action();
    wait(1);
    assert!(ui.get_zoom() > 1., "zoomed in");
    button(&ui, "المظهر الداكن").invoke_accessible_default_action();
    wait(1);
    assert!(ui.get_dark());
    button(&ui, "المظهر الفاتح");
}
