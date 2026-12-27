// SPDX-License-Identifier: MPL-2.0
use i_slint_backend_testing::ElementHandle;
use rosoom_slint::editor;
use slint::{
    ComponentHandle,
    platform::{Key, WindowEvent},
};

#[test]
fn setup_is_named_and_cancel_does_not_edit() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = editor(None).unwrap();
    ui.show().unwrap();
    ui.set_rtl(false);
    ui.invoke_open_paper();
    assert!(ui.get_paper_open());
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Width")
            .next()
            .is_some()
    );
    ui.invoke_paper_action(3);
    let key = |key: Key| {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    };
    key(Key::Tab);
    key(Key::Escape);
    assert!(!ui.get_paper_open());
    assert!(!ui.get_dirty());
    ui.set_rtl(true);
    ui.invoke_open_paper();
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "العرض")
            .next()
            .is_some()
    );
    ui.invoke_paper_action(3);
    ui.invoke_paper_action(6);
    let mut draft = ui.get_paper_draft();
    draft.right = true;
    draft.ruler = true;
    draft.vertical = "١٠، ٢٠".into();
    draft.margin = "-10".into();
    ui.set_paper_draft(draft.clone());
    assert!(!ui.invoke_paper_action(0));
    assert!(ui.get_paper_error());
    assert!(!ui.get_dirty());
    draft.margin = "10".into();
    ui.set_paper_draft(draft);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    key(Key::Return);
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    assert!(!ui.get_paper_open());
    assert!(ui.get_dirty());
    assert!(ui.get_ruler_visible() && ui.get_ruler_right());
    assert!((ui.get_doc_width() - 420. * 100. / 25.4).abs() < 0.01);
    assert!(ui.get_doc_width() > ui.get_doc_height());
}
