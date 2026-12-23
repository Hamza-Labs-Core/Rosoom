// SPDX-License-Identifier: MPL-2.0
//! What is drawn over the page while a connector is held, read from the pixels.
//! Alone in its file: an open editor registers fonts for the whole process.
use rosoom_slint::{Command, Field, Gesture, editor, finish_painting};
use slint::{ComponentHandle, Model, PhysicalSize, Rgba8Pixel, SharedPixelBuffer};
use std::time::Duration;

fn init_renderer() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        },
    )))
    .unwrap();
}

/// The line under the pointer is drawn where the connector will be, also its
/// upright and slanted parts, at any zoom.
#[test]
fn live_connector_is_drawn_along_its_route() {
    init_renderer();
    let ui = editor(None).unwrap();
    ui.show().unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    for x in ["150", "600"] {
        ui.invoke_insert(0);
        ui.invoke_edit(Field::X, x.into());
        ui.invoke_edit(Field::Y, "250".into());
    }
    ui.invoke_command(Command::Cancel);
    let shot = || {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        finish_painting(&ui);
        ui.window().take_snapshot().expect("snapshot")
    };
    for zoom in 0..2 {
        ui.invoke_pointer(Gesture::Leave, 0., 0., false);
        let before = shot();
        ui.invoke_pointer(Gesture::Hover, 170., 270., false);
        let from = ui.get_ports().iter().max_by(|a, b| a.y.total_cmp(&b.y));
        let from = from.expect("connection points");
        ui.invoke_pointer(Gesture::Down, from.x, from.y, false);
        ui.invoke_pointer(Gesture::Drag, from.x + 170., from.y + 90., false);
        let route: Vec<_> = ui.get_route().iter().map(|p| (p.x, p.y)).collect();
        let after = shot();
        assert!(route.len() > 1);
        let scale = ui.get_scale();
        let color = |shot: &SharedPixelBuffer<Rgba8Pixel>, x: i32, y: i32| {
            let p = shot.as_slice()[y as usize * shot.width() as usize + x as usize];
            [p.r, p.g, p.b].map(i32::from)
        };
        let mut seen = 0;
        for pair in route.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            for step in 0..10 {
                let t = step as f32 / 10.;
                let (x, y) = (ax + (bx - ax) * t, ay + (by - ay) * t);
                // The marks at both ends are drawn over the line.
                let far = |(u, v): (f32, f32)| (x - u).hypot(y - v) * scale > 14.;
                if !far(route[0]) || !far(*route.last().unwrap()) {
                    continue;
                }
                let x = (ui.get_sheet_x() + x * scale).round() as i32;
                let y = (ui.get_sheet_y() + y * scale).round() as i32;
                let drawn = (-1..=1).any(|i| {
                    (-1..=1).any(|j| {
                        let (was, now) =
                            (color(&before, x + i, y + j), color(&after, x + i, y + j));
                        was.iter().zip(now).map(|(a, b)| (a - b).abs()).sum::<i32>() > 120
                    })
                });
                assert!(drawn, "nothing drawn at {x}, {y} of {route:?}, zoom {zoom}");
                seen += 1;
            }
        }
        assert!(seen > 10);
        ui.invoke_command(Command::Cancel);
        ui.set_zoom(0.6);
    }
}
