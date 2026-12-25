// SPDX-License-Identifier: MPL-2.0
//! How long everyday actions take in a drawing of 2,000 shapes. CI runs this
//! for a change and for the version before it on the same computer; see
//! tools/speed/compare.py.
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind},
    write,
};
use rosoom_slint::{EditorWindow, Gesture, editor};
use slint::{ComponentHandle, Model};
use std::time::Instant;

fn best(times: usize, mut run: impl FnMut() -> f64) -> f64 {
    (0..times).map(|_| run()).fold(f64::MAX, f64::min)
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e3
}

/// Move six shapes of the row at this height, and take it back.
fn moves(ui: &EditorWindow, top: f32) -> f64 {
    assert!(!ui.get_view_only(), "the file opened as view only");
    // Another shape each time, far from the last one: a selected shape is
    // so small here that its resize handles cover it. It goes half a
    // column on, or the guides would pull it back into its place.
    let mut column = 0;
    let moved = best(6, || {
        column += 7;
        let left = column as f32 * 98. + 10.;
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
    for _ in 0..6 {
        ui.invoke_command(rosoom_slint::Command::Undo);
    }
    ui.invoke_command(rosoom_slint::Command::Select);
    moved
}

/// A pool of ten lanes with 200 shapes in each. The first row is at 18. The
/// `lines` find their own way: from each shape to the next in its row, and from
/// the last row of a lane over the border to the next lane.
fn with_lanes(lines: bool) -> String {
    let mut xml = String::from(
        r#"<mxGraphModel pageWidth="5000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#,
    );
    let mut cell = |id: String, parent: &str, style: &str, [x, y, w, h]: [usize; 4]| {
        xml.push_str(&format!(
            r#"<mxCell id="{id}" value="Box" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        ));
    };
    let pool = "swimlane;startSize=8;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    cell("p".into(), "1", pool, [0, 0, 4920, 3928]);
    for lane in 0..10 {
        let name = format!("l{lane}");
        let place = [0, 8 + lane * 392, 4920, 392];
        cell(
            name.clone(),
            "p",
            "swimlane;startSize=8;horizontal=0;",
            place,
        );
        for i in 0..200 {
            let place = [i % 50 * 98 + 10, i / 50 * 98 + 10, 70, 50];
            cell(format!("s{lane}-{i}"), &name, "rounded=0;", place);
        }
    }
    let mut line = |from: (usize, usize), to: (usize, usize)| {
        xml.push_str(&format!(
            r#"<mxCell id="e{0}-{1}-{2}" style="edgeStyle=orthogonalEdgeStyle;rosoomRoute=0;" edge="1" parent="1" source="s{0}-{1}" target="s{2}-{3}"><mxGeometry relative="1" as="geometry"/></mxCell>"#,
            from.0, from.1, to.0, to.1
        ));
    };
    for lane in 0..if lines { 10 } else { 0 } {
        // None from the end of a row to the start of the next: it would run
        // through every shape of the row, and a press there means the line.
        for i in (0..199).filter(|i| i % 50 != 49) {
            line((lane, i), (lane, i + 1));
        }
        for i in 150..if lane < 9 { 200 } else { 0 } {
            line((lane, i), (lane + 1, i - 150));
        }
    }
    xml.push_str("</root></mxGraphModel>");
    xml
}

/// 2,000 shapes with the same label.
fn with_labels(label: &str) -> String {
    let mut session = DiagramSession::new_blank(5000., 4000.).unwrap();
    for i in 0..2000 {
        let (x, y) = ((i % 50) as f32 * 98. + 10., (i / 50) as f32 * 98. + 10.);
        session
            .add_node(0, NodeKind::Rectangle, Box2::new(x, y, 70., 50.), label)
            .unwrap();
    }
    write::write_drawio(&session).unwrap()
}

/// 2,000 shapes, a line from each to the next in its row, some long lines, and
/// below them 200 large areas that can be seen through.
fn with_areas() -> String {
    let mut xml = String::from(
        r#"<mxGraphModel pageWidth="5000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#,
    );
    let mut cell = |id: String, style: &str, [x, y, w, h]: [usize; 4]| {
        xml.push_str(&format!(
            r#"<mxCell id="{id}" value="Box" style="{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        ));
    };
    for i in 0..200 {
        let color = ["#DBEAFE", "#FFF2CC", "#FFFFFF", "#1A237E"][i % 4];
        let style = format!("rounded=0;strokeColor=none;fillColor={color};fillOpacity=20;");
        let place = [i % 20 * 205, i / 20 * 330, 1000, 900];
        cell(format!("a{i}"), &style, place);
    }
    for i in 0..2000 {
        let place = [i % 50 * 98 + 10, i / 50 * 98 + 10, 70, 50];
        cell(format!("s{i}"), "rounded=0;", place);
    }
    for i in (0..1999).filter(|i| i % 50 != 49) {
        xml.push_str(&format!(
            r##"<mxCell id="e{i}" style="edgeStyle=orthogonalEdgeStyle;rosoomRoute=0;strokeColor=#1A237E;" edge="1" parent="1" source="s{i}" target="s{}"><mxGeometry relative="1" as="geometry"/></mxCell>"##,
            i + 1
        ));
    }
    // From one side to the other between the rows, not near the shapes that move.
    for i in (0..39).filter(|i| !(8..=12).contains(i)) {
        let y = i * 98 + 84;
        xml.push_str(&format!(
            r##"<mxCell id="l{i}" style="strokeColor=#000000;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="30" y="{y}" as="sourcePoint"/><mxPoint x="4900" y="{y}" as="targetPoint"/></mxGeometry></mxCell>"##
        ));
    }
    xml.push_str("</root></mxGraphModel>");
    xml
}

/// 2,000 shapes with a hatch, close together.
fn with_hatches() -> String {
    let px = |v: usize| v * 9525;
    let shapes: String = (0..2000)
        .map(|i| {
            let (x, y) = (px(i % 50 * 28 + 10), px(i / 50 * 22 + 10));
            format!(
                "<sp><spPr><xfrm><off x='{x}' y='{y}'/><ext cx='{}' cy='{}'/></xfrm><prstGeom prst='rect'/><pattFill/><ln><noFill/></ln></spPr></sp>",
                px(24),
                px(18)
            )
        })
        .collect();
    format!("<wsDr>{shapes}</wsDr>")
}

/// 1,000 labels, and below them 1,000 light shapes.
fn with_labels_and_shapes() -> String {
    let mut xml = String::from(
        r#"<mxGraphModel pageWidth="5000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#,
    );
    for i in 0..2000 {
        let (x, y) = (i % 50 * 98 + 10, i / 50 * 98 + 10);
        let style = if i < 1000 {
            "text;html=1;"
        } else {
            "rounded=0;fillColor=#DAE8FC;"
        };
        xml.push_str(&format!(
            r#"<mxCell id="s{i}" value="Box" style="{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="70" height="50" as="geometry"/></mxCell>"#
        ));
    }
    xml.push_str("</root></mxGraphModel>");
    xml
}

/// Everything selected and dragged on a 4K screen, or the upper half over the
/// lower one: the first frame, the best of the next ones, and the best and the
/// worst of what follows the pointer between two frames. The worst one makes
/// the picture at the pointer, if a frame is slow enough to need it.
fn move_all(file: &std::path::Path, dark: bool, half: bool) -> [f64; 4] {
    let ui = editor(Some(file)).unwrap();
    ui.window().set_size(slint::PhysicalSize::new(3840, 2160));
    ui.show().unwrap();
    if ui.get_dark() != dark {
        ui.invoke_toggle_theme();
    }
    ui.invoke_refresh_view();
    if half {
        ui.invoke_pointer(Gesture::Down, 3., 3., false);
        ui.invoke_pointer(Gesture::Drag, 4990., 1958., false);
        ui.invoke_pointer(Gesture::Up, 4990., 1958., false);
        assert_eq!(ui.get_boxes().row_count(), 1000);
    } else {
        ui.invoke_command(rosoom_slint::Command::SelectAll);
    }
    ui.invoke_pointer(Gesture::Down, 1025., 1015., false);
    let down = if half { 1960. } else { 0. };
    let step = |i: usize| {
        let by = 20. * i as f32;
        let start = Instant::now();
        ui.invoke_pointer(Gesture::Drag, 1025. + by, 1015. + down + by, false);
        let follows = ms(start);
        ui.invoke_follow_ready();
        [ms(start), follows]
    };
    let [first, _] = step(1);
    let next: Vec<_> = (2..=5).map(step).collect();
    let least = |k: usize| next.iter().map(|t| t[k]).fold(f64::MAX, f64::min);
    ui.invoke_command(rosoom_slint::Command::Cancel);
    let worst = next.iter().map(|t| t[1]).fold(0., f64::max);
    [first, least(0), least(1), worst]
}

#[test]
#[ignore = "measures time; run by tools/speed/compare.py"]
fn everyday_actions_in_a_large_drawing() {
    i_slint_backend_testing::init_no_event_loop();
    let dir = std::env::temp_dir().join(format!("rosoom-speed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("large.drawio");
    std::fs::write(&file, with_labels("Box")).unwrap();

    let open = best(5, || {
        let start = Instant::now();
        let ui = editor(Some(&file)).unwrap();
        let time = ms(start);
        drop(ui);
        time
    });
    // Only reported. The version before this could not show the drawing itself.
    let half = dir.join("half.drawio");
    std::fs::write(&half, with_labels_and_shapes()).unwrap();
    for (file, dark, name) in [
        (&file, false, "all-4k-light"),
        (&file, true, "all-4k-dark"),
        (&half, true, "labels-over-shapes-4k-dark"),
    ] {
        let [first, next, follows, worst] = move_all(file, dark, name.starts_with("labels"));
        println!("speed report-{name}-first {first:.3}");
        println!("speed report-{name}-next {next:.3}");
        println!("speed report-{name}-pointer {follows:.3}");
        println!("speed report-{name}-pointer-worst {worst:.3}");
    }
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
        println!("speed move-{name} {:.3}", moves(&ui, 990.));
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
    drop(ui);
    // The boxes of a title and of the line under it reach out of the shape, so
    // on a dark page it takes longer to find what they lie on. The words are
    // short, because 0.1.74 and earlier open 2,000 longer ones as view only.
    let titles = with_labels("Ab\nCd");
    for (name, content) in [("areas", with_areas()), ("titles", titles)] {
        std::fs::write(&file, content).unwrap();
        let ui = editor(Some(&file)).unwrap();
        ui.window().set_size(slint::PhysicalSize::new(1440, 900));
        ui.show().unwrap();
        let was_dark = ui.get_dark();
        let frame = best(5, || {
            if ui.get_dark() {
                ui.invoke_toggle_theme();
            }
            let start = Instant::now();
            ui.invoke_toggle_theme();
            ms(start)
        });
        assert!(ui.get_dark());
        println!("speed frame-{name} {frame:.3}");
        println!("speed move-{name} {:.3}", moves(&ui, 990.));
        // The next files are timed on the page that they had before.
        if !was_dark {
            ui.invoke_toggle_theme();
        }
        drop(ui);
    }
    for (name, lines) in [("lanes", false), ("lane-lines", true)] {
        std::fs::write(&file, with_lanes(lines)).unwrap();
        let ui = editor(Some(&file)).unwrap();
        ui.window().set_size(slint::PhysicalSize::new(1440, 900));
        ui.show().unwrap();
        println!("speed move-{name} {:.3}", moves(&ui, 998.));
    }
    // A drawing that is only shown is drawn away from the window, so this is
    // the drawing alone.
    let hatches = rosoom_core::parse(with_hatches().as_bytes()).unwrap();
    let frame = best(10, || {
        let there = rosoom_core::Transform::identity();
        let start = Instant::now();
        let text = &rosoom_render::LocalText;
        rosoom_render::viewport(&hatches.pages[0], 1440, 900, there, text).unwrap();
        ms(start)
    });
    println!("speed frame-hatches {frame:.3}");
    std::fs::remove_dir_all(&dir).unwrap();
}
