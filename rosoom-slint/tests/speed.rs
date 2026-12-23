// SPDX-License-Identifier: MPL-2.0
//! How long everyday actions take in a drawing of 2,000 shapes. CI runs this
//! for a change and for the version before it on the same computer; see
//! tools/speed/compare.py.
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind},
    write,
};
use rosoom_slint::{Gesture, editor};
use slint::ComponentHandle;
use std::time::Instant;

fn best(times: usize, mut run: impl FnMut() -> f64) -> f64 {
    (0..times).map(|_| run()).fold(f64::MAX, f64::min)
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e3
}

#[test]
#[ignore = "measures time; run by tools/speed/compare.py"]
fn everyday_actions_in_a_large_drawing() {
    i_slint_backend_testing::init_no_event_loop();
    let dir = std::env::temp_dir().join(format!("rosoom-speed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("large.drawio");
    let mut session = DiagramSession::new_blank(5000., 4000.).unwrap();
    for i in 0..2000 {
        let (x, y) = ((i % 50) as f32 * 98. + 10., (i / 50) as f32 * 98. + 10.);
        session
            .add_node(0, NodeKind::Rectangle, Box2::new(x, y, 70., 50.), "Box")
            .unwrap();
    }
    std::fs::write(&file, write::write_drawio(&session).unwrap()).unwrap();

    let open = best(5, || {
        let start = Instant::now();
        let ui = editor(Some(&file)).unwrap();
        let time = ms(start);
        drop(ui);
        time
    });
    let ui = editor(Some(&file)).unwrap();
    ui.window().set_size(slint::PhysicalSize::new(1440, 900));
    ui.show().unwrap();
    println!("speed open {open:.3}");
    for dark in [false, true] {
        let name = if dark { "dark" } else { "light" };
        // Each switch draws the whole page again. Time the one to `dark`.
        let frame = best(5, || {
            if ui.get_dark() == dark {
                ui.invoke_toggle_theme();
            }
            let start = Instant::now();
            ui.invoke_toggle_theme();
            ms(start)
        });
        assert_eq!(ui.get_dark(), dark);
        println!("speed frame-{name} {frame:.3}");
        // Another shape each time, far from the last one: a selected shape is
        // so small here that its resize handles cover it. It goes half a
        // column on, or the guides would pull it back into its place.
        let mut column = 0;
        let moved = best(6, || {
            column += 7;
            let (left, top) = (column as f32 * 98. + 10., 990.);
            let (x, y) = (left + 35., top + 25.);
            ui.invoke_pointer(Gesture::Down, x, y, false);
            let before = ui.get_selection();
            assert!(
                before.node && (before.left - left).abs() < 1. && (before.top - top).abs() < 1.,
                "pressed the shape at {left}, {top}, not {before:?}"
            );
            let start = Instant::now();
            for i in 1..=20 {
                ui.invoke_pointer(Gesture::Drag, x + i as f32 * 2.45, y, false);
            }
            ui.invoke_pointer(Gesture::Up, x + 49., y + 49., false);
            let time = ms(start);
            let after = ui.get_selection();
            assert!(
                (after.left - left).abs() > 5. && after.w == before.w && after.h == before.h,
                "moved from {before:?} to {after:?}"
            );
            time
        });
        println!("speed move-{name} {moved:.3}");
        for _ in 0..6 {
            ui.invoke_command(rosoom_slint::Command::Undo);
        }
        ui.invoke_command(rosoom_slint::Command::Select);
    }
    let mut count = 0;
    let save = best(5, || {
        count += 1;
        let path = dir.join(format!("{count}.drawio"));
        let start = Instant::now();
        ui.invoke_write_file(path.to_str().unwrap().into(), false);
        let time = ms(start);
        assert!(path.exists(), "{}", ui.get_error());
        time
    });
    println!("speed save {save:.3}");
    std::fs::remove_dir_all(&dir).unwrap();
}
