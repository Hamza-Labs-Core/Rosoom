// SPDX-License-Identifier: MPL-2.0
//! Keyboard, screen-reader, bilingual palette, and page-scale UI tests for #119, #120, #125.

use i_slint_backend_testing::ElementHandle;
use rosoom_slint::{Command, editor};
use slint::{
    ComponentHandle, LogicalSize, Model,
    platform::{Key, WindowEvent},
};

fn make_window() -> rosoom_slint::EditorWindow {
    thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
    BACKEND.with(|()| ());
    let ui = editor(None).unwrap();
    ui.show().unwrap();
    ui.window().set_size(LogicalSize::new(1440., 900.));
    ui
}

fn tap_key(ui: &rosoom_slint::EditorWindow, k: Key) {
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: k.into() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: k.into() });
}

#[test]
fn specialist_palette_keyboard_screen_reader_and_arabic_floorplan_scale() {
    let ui = make_window();
    ui.set_rtl(true);

    // Search Arabic specialist libraries and verify previews render non-empty tiles.
    for query in [
        "أرشيميت",
        "نمذجة الأنظمة",
        "كانبان",
        "جدار",
        "مقاومة",
        "صمام",
        "قدرة الموائع",
    ] {
        ui.invoke_search_shapes(query.into());
        assert!(ui.get_shape_tiles().row_count() > 0, "{query}");
        let first = ui.get_shape_tiles().row_data(0).unwrap();
        assert!(first.art.size().width > 0, "{query}");
    }

    // Configure Arabic floor plan scale (50 px/m), meters, and Arabic-Indic digits (٠-٩) via Page Setup.
    ui.invoke_open_paper();
    assert!(ui.get_paper_open());
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "مقياس المسقط (بكسل لكل متر)")
            .next()
            .is_some()
    );
    let mut draft = ui.get_paper_draft();
    draft.plan_scale = "٥٠".into();
    draft.plan_unit = "m".into();
    draft.arabic_digits = true;
    ui.set_paper_draft(draft);
    assert!(ui.invoke_paper_action(0));

    // Insert a floor-plan dimension line by keyboard search & check screen-reader description!
    ui.invoke_search_shapes("خط أبعاد".into());
    let key = ui.get_shape_tiles().row_data(0).unwrap().key;
    assert_eq!(key.as_str(), "mxgraph.floorplan.dimension");
    ui.invoke_place_shape(key, false, 0., 0.);
    assert_eq!(ui.get_error(), "");
    assert_eq!(ui.get_selection().resource_type.as_str(), "خط أبعاد");
    let spoken = ui
        .get_selection_text()
        .replace(['\u{2068}', '\u{2069}'], "");
    assert!(
        spoken.contains("خط أبعاد") && spoken.chars().any(|c| ('٠'..='٩').contains(&c)),
        "expected Arabic dimension announcement with Arabic-Indic digits, got: {spoken}"
    );

    // Open Edit Style (Ctrl+E) on the dimension line and verify choices are populated.
    ui.invoke_command(Command::EditStyle);
    assert!(ui.get_style_open());
    assert!(ui.get_bpmn_labels().row_count() > 1);
    tap_key(&ui, Key::Escape);
}
