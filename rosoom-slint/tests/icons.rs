// SPDX-License-Identifier: MPL-2.0
//! Every action button is an icon whose accessible name is its tooltip: the
//! action, then the shortcut if it has one. The tooltip shows after the
//! hover delay and hides when the pointer leaves. Pointer events go through
//! the window event API, never the system cursor.
use i_slint_backend_testing::{ElementHandle, ElementRoot};
use rosoom_slint::{EditorWindow, TooltipState, editor};
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};
use std::time::Duration;

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

fn editor_window() -> EditorWindow {
    i_slint_backend_testing::init_no_event_loop();
    let ui = editor(None).unwrap();
    ui.window().set_size(PhysicalSize::new(1440, 900));
    ui.show().unwrap();
    ui
}

/// The laid-out elements with this accessible name.
fn shown(ui: &impl ElementRoot, label: &str) -> Vec<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, label)
        .filter(|e| e.size().width > 0.)
        .collect()
}

fn assert_named(ui: &impl ElementRoot, labels: &[&str]) {
    for label in labels {
        assert!(!shown(ui, label).is_empty(), "a button named {label:?}");
    }
}

fn tip<C: ComponentHandle>(ui: &C) -> (bool, String)
where
    for<'a> TooltipState<'a>: slint::Global<'a, C>,
{
    let state = ui.global::<TooltipState>();
    (state.get_visible(), state.get_text().to_string())
}

fn point_at(ui: &impl ComponentHandle, element: &ElementHandle) {
    let (at, size) = (element.absolute_position(), element.size());
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.),
    });
}

#[test]
fn editor_buttons_are_named_in_both_languages() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = editor(Some(std::path::Path::new(
        "../docs/Contract_approval.drawio",
    )))
    .unwrap();
    ui.window().set_size(PhysicalSize::new(1440, 900));
    ui.show().unwrap();
    ui.set_rtl(false);
    wait(1);
    for x in [194., 505.] {
        let extend = x > 194.;
        ui.invoke_pointer(rosoom_slint::Gesture::Down, x, 100., extend);
        ui.invoke_pointer(rosoom_slint::Gesture::Up, x, 100., extend);
        wait(1);
        assert_eq!(shown(&ui, "Align left").len(), usize::from(extend));
        for label in ["Label left to right", "Label right to left"] {
            assert_eq!(shown(&ui, label).len(), usize::from(!extend));
        }
    }
    assert!(shown(&ui, "Editing tools").is_empty());
    assert_named(
        &ui,
        &[
            "Shapes",
            "Inspector",
            "Export",
            "Undo",
            "Redo",
            "Select",
            "Curved connector",
            "Shape",
            "Decision",
            "Smart guides",
            "Delete",
            "Bring to front",
            "Send to back",
            "Align left",
            "Align center",
            "Align right",
            "Align top",
            "Align middle",
            "Align bottom",
            "Shape library",
            "Pages",
            "Zoom out",
            "Zoom in",
            "Fit to window",
        ],
    );
    assert_eq!(shown(&ui, "Grid").len(), 1, "the editing tools");
    ui.window().set_size(PhysicalSize::new(1024, 700));
    wait(1);
    let overflow = shown(&ui, "Editing tools").remove(0);
    assert!(overflow.size().width >= 28.);
    overflow.invoke_accessible_default_action();
    wait(1);
    assert_named(&ui, &["Align left", "Align bottom"]);
    ui.set_rtl(true);
    wait(1);
    assert_named(
        &ui,
        &[
            "الأشكال",
            "الخصائص",
            "تصدير",
            "تراجع",
            "إعادة",
            "تحديد",
            "موصل منحنٍ",
            "شكل",
            "قرار",
            "محاذاة ذكية",
            "إحضار للأمام",
            "محاذاة إلى اليسار",
            "تصغير العرض",
            "تكبير العرض",
            "ملاءمة للنافذة",
        ],
    );
}

#[test]
fn editor_tooltip_follows_the_pointer_and_clicks_still_act() {
    let ui = editor_window();
    ui.set_rtl(false);
    wait(1);
    let connect = shown(&ui, "Curved connector").remove(0);
    point_at(&ui, &connect);
    wait(100);
    assert!(!tip(&ui).0, "not before the delay");
    wait(700);
    assert_eq!(tip(&ui), (true, "Curved connector".into()));
    ui.window().dispatch_event(WindowEvent::PointerExited);
    wait(1);
    assert!(!tip(&ui).0, "hidden when the pointer leaves");

    assert!(!ui.get_connecting());
    connect.invoke_accessible_default_action();
    wait(1);
    assert!(ui.get_connecting(), "the connector tool is on");
    assert_named(&ui, &["Connecting"]);

    // The status-bar zoom value keeps its text, with a tooltip.
    let fit = shown(&ui, "Fit to window").remove(0);
    point_at(&ui, &fit);
    wait(700);
    assert_eq!(tip(&ui), (true, "Fit to window".into()));
}

#[test]
fn toolbar_buttons_show_no_words_and_only_their_name_as_a_tooltip() {
    let ui = editor_window();
    for (rtl, names) in [
        (
            false,
            [
                "File",
                "Select",
                "Shape",
                "Decision",
                "Curved connector",
                "Undo",
                "Smart guides",
                "Export",
            ],
        ),
        (
            true,
            [
                "ملف",
                "تحديد",
                "شكل",
                "قرار",
                "موصل منحنٍ",
                "تراجع",
                "محاذاة ذكية",
                "تصدير",
            ],
        ),
    ] {
        ui.set_rtl(rtl);
        wait(1);
        for name in names {
            // The first of that name: the title bar and toolbar come first.
            let button = shown(&ui, name)
                .into_iter()
                .min_by(|a, b| a.absolute_position().y.total_cmp(&b.absolute_position().y))
                .unwrap();
            assert!(button.size().width <= 32., "{name} is only an icon");
            point_at(&ui, &button);
            wait(700);
            assert_eq!(tip(&ui), (true, name.into()));
            ui.window().dispatch_event(WindowEvent::PointerExited);
            wait(1);
        }
    }
}

#[test]
fn editor_dialog_buttons() {
    let ui = editor_window();
    ui.set_rtl(false);
    ui.set_dialog_open(true);
    wait(1);
    let cancel = shown(&ui, "Cancel (Esc)");
    assert_eq!(cancel.len(), 1);
    cancel[0].invoke_accessible_default_action();
    wait(1);
    assert!(!ui.get_dialog_open(), "cancel closes the dialog");
    ui.set_confirm_close(true);
    wait(1);
    assert_eq!(shown(&ui, "Discard changes").len(), 1);
}
