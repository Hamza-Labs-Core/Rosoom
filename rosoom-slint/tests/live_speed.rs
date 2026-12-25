// SPDX-License-Identifier: MPL-2.0
//! How long a frame takes while something is dragged in a drawing of 2,000
//! shapes and 1,960 connectors. CI prints it in the summary of the run.
use rosoom_slint::{EditorWindow, Gesture, editor, finish_painting};
use slint::{ComponentHandle, Model, PhysicalSize};
use std::fmt::Write;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Simple,
    /// The connectors find their way around the shapes.
    Routed,
    /// All the shapes are in four containers, one in the other, which fill the
    /// page.
    Nested,
}

fn drawing(kind: Kind) -> String {
    let fixed = if kind == Kind::Routed {
        ""
    } else {
        "rosoomRoute=0;"
    };
    let mut xml = String::from(
        r#"<mxGraphModel pageWidth="5000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#,
    );
    // Each of them starts 2 to the right of and below the one around it.
    let (mut parent, mut start) = (String::from("1"), 0);
    if kind == Kind::Nested {
        for i in 0..4 {
            let style = ["swimlane;startSize=4;", "rounded=1;container=1;"][i % 2];
            let (w, h) = (4990 - 4 * i, 3990 - 4 * i);
            let _ = write!(
                xml,
                r##"<mxCell id="c{i}" value="" style="{style}fillColor=#DAE8FC;swimlaneFillColor=#F5F9FF;" vertex="1" parent="{parent}"><mxGeometry x="2" y="2" width="{w}" height="{h}" as="geometry"/></mxCell>"##
            );
            parent = format!("c{i}");
            start += 2;
        }
    }
    for i in 0..2000 {
        let (x, y) = (i % 50 * 98 + 10 - start, i / 50 * 98 + 10 - start);
        let _ = write!(
            xml,
            r#"<mxCell id="s{i}" value="Box" style="rounded=0;" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="70" height="50" as="geometry"/></mxCell>"#
        );
    }
    for i in (0..2000).filter(|i| i % 50 != 49) {
        let _ = write!(
            xml,
            r#"<mxCell id="e{i}" style="edgeStyle=orthogonalEdgeStyle;{fixed}" edge="1" parent="1" source="s{i}" target="s{}"><mxGeometry relative="1" as="geometry"/></mxCell>"#,
            i + 1
        );
    }
    // One that no connector is on, in the room between two rows.
    let (x, y) = (1000 - start, 1046 - start);
    let _ = write!(
        xml,
        r#"<mxCell id="free" value="Box" style="rounded=0;" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="50" height="36" as="geometry"/></mxCell>"#
    );
    // On top of them the one whose end is dragged, across half of the page.
    xml.push_str(r#"<mxCell id="m" style="curved=1;strokeWidth=3;jumpStyle=arc;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="90" y="680" as="sourcePoint"/><mxPoint x="2540" y="1660" as="targetPoint"/><Array as="points"><mxPoint x="1070" y="1562"/></Array></mxGeometry></mxCell>"#);
    xml.push_str("</root></mxGraphModel>");
    xml
}

/// The first frame and the middle one of twenty more, in milliseconds.
fn frames(ui: &EditorWindow, from: (f32, f32), to: (f32, f32)) -> [f64; 2] {
    ui.invoke_pointer(Gesture::Down, from.0, from.1, false);
    let mut times: Vec<f64> = (1..=21)
        .map(|i| {
            // The first step is far enough to be a drag and not a click.
            let t = (i + 2) as f32 / 23.;
            let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            let start = Instant::now();
            ui.invoke_pointer(Gesture::Drag, x, y, false);
            ui.invoke_follow_ready();
            let time = start.elapsed().as_secs_f64() * 1e3;
            assert!(ui.get_live_tiles().row_count() > 0, "drawn as it will be");
            time
        })
        .collect();
    ui.invoke_command(rosoom_slint::Command::Cancel);
    assert_eq!(ui.get_live_tiles().row_count(), 0);
    let first = times.remove(0);
    times.sort_by(f64::total_cmp);
    [first, times[10]]
}

#[test]
#[ignore = "measures time; CI runs it alone"]
fn a_drag_keeps_up_with_the_pointer_in_a_large_drawing() {
    i_slint_backend_testing::init_no_event_loop();
    let dir = tempfile::tempdir().unwrap();
    println!("live | Connectors | Window | Page | Dragged | First frame | Next frames |");
    println!("live |---|---|---|---|---|---|");
    let mut slow = Vec::new();
    // The most that a frame may take, in milliseconds.
    for (kind, lines, most) in [
        (Kind::Simple, "simple", 50.),
        (Kind::Routed, "find their way", 100.),
        (Kind::Nested, "simple, in 4 nested containers", 100.),
    ] {
        let file = dir.path().join("large.drawio");
        std::fs::write(&file, drawing(kind)).unwrap();
        measure(&file, lines, most, &mut slow);
    }
    println!("live |");
    println!("live | Exported in 8K | Time | File |");
    println!("live |---|---|---|");
    for kind in [Kind::Simple, Kind::Nested] {
        let file = dir.path().join("large.drawio");
        std::fs::write(&file, drawing(kind)).unwrap();
        let ui = editor(Some(&file)).unwrap();
        ui.set_picture_size(2);
        let name = format!("{}.png", kind == Kind::Nested);
        let picture = dir.path().join(name);
        let start = Instant::now();
        ui.invoke_write_file(picture.to_str().unwrap().into(), true);
        let time = start.elapsed().as_secs_f64();
        assert_eq!(ui.get_error(), "");
        let size = std::fs::metadata(&picture).unwrap().len() as f64 / 1e6;
        let what = if kind == Kind::Nested {
            "in containers"
        } else {
            "simple"
        };
        println!("live | 2,000 shapes, {what} | {time:.2} s | {size:.1} MB |");
        // The window waits for it.
        if time > 2. {
            slow.push(format!("8K export, {what}: {time:.2} s"));
        }
    }
    assert!(slow.is_empty(), "too slow: {slow:?}");
}

fn measure(file: &std::path::Path, lines: &str, most: f64, slow: &mut Vec<String>) {
    for (w, h) in [(1440, 900), (3840, 2160)] {
        for dark in [false, true] {
            let ui = editor(Some(file)).unwrap();
            ui.window().set_size(PhysicalSize::new(w, h));
            ui.show().unwrap();
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            finish_painting(&ui);
            for what in [
                "end of a long connector",
                "shape with two connectors",
                "shape without connectors",
            ] {
                let (from, to) = if what.starts_with("end") {
                    // The line can be picked where no shape is.
                    let place = (2540., 1660.);
                    ui.invoke_pointer(Gesture::Down, place.0, place.1, false);
                    ui.invoke_pointer(Gesture::Up, place.0, place.1, false);
                    assert!(ui.get_selection().edge, "the long connector is selected");
                    (place, (2840., 1860.))
                } else if what.ends_with("without connectors") {
                    ((1010., 1055.), (1075., 1130.))
                } else {
                    ((1025., 1015.), (1090., 1090.))
                };
                let [first, next] = frames(&ui, from, to);
                let page = if dark { "dark" } else { "light" };
                println!(
                    "live | {lines} | {w} x {h} | {page} | {what} | {first:.1} ms | {next:.1} ms |"
                );
                if next > most {
                    slow.push(format!("{lines} {w} x {h} {page} {what}: {next:.1} ms"));
                }
            }
        }
    }
}
