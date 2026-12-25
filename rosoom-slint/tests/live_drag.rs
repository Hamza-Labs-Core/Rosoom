// SPDX-License-Identifier: MPL-2.0
//! A connector looks the same while it is dragged as after letting go, read
//! from the pixels of the window. With ROSOOM_DRAG_OUT the frames are kept.
//! Alone in its file: an open editor registers fonts for the whole process.
use rosoom_core::edit::DiagramSession;
use rosoom_slint::{Command, EditorWindow, Gesture, editor, finish_painting};
use slint::{ComponentHandle, Model, PhysicalSize, Rgba8Pixel, SharedPixelBuffer};
use std::path::{Path, PathBuf};
use std::time::Duration;

type Point = (f32, f32);
type Shot = SharedPixelBuffer<Rgba8Pixel>;
/// The pixels of the page by their row and column.
type Paper = std::collections::HashMap<(i32, i32), Rgba8Pixel>;

/// How the dragged connector looks, and its bends.
const LOOKS: [(&str, &str, &[Point]); 6] = [
    ("curved", "curved=1;", &[(300., 90.), (470., 420.)]),
    (
        "rounded",
        "edgeStyle=orthogonalEdgeStyle;rounded=1;",
        &[(400., 230.), (400., 360.)],
    ),
    (
        "square",
        "edgeStyle=orthogonalEdgeStyle;rounded=0;",
        &[(400., 230.), (400., 360.)],
    ),
    (
        "dashed",
        "curved=1;dashed=1;startArrow=diamond;startFill=1;strokeColor=#C0392B;",
        &[(300., 90.), (470., 420.)],
    ),
    (
        "thick",
        "rounded=1;strokeWidth=6;endArrow=open;strokeColor=#1E7B4F;",
        &[(330., 110.), (430., 400.)],
    ),
    ("straight", "rounded=0;strokeWidth=1;endArrow=oval;", &[]),
];

const KINDS: [&str; 6] = ["end", "start", "bend", "new", "move", "resize"];

/// Two shapes with the connector, one more shape, and a line that it crosses.
fn drawing(style: &str, bends: &[Point], arabic: bool) -> String {
    let [a, b, c] = if arabic {
        ["الطلب", "الدفع", "الشحن"]
    } else {
        ["Order", "Payment", "Shipping"]
    };
    let shape = |id: &str, label: &str, x: f32, y: f32| {
        format!(
            r##"<mxCell id="{id}" value="{label}" style="rounded=1;fillColor=#DBEAFE;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="120" height="60" as="geometry"/></mxCell>"##
        )
    };
    let points: String = bends
        .iter()
        .map(|(x, y)| format!(r#"<mxPoint x="{x}" y="{y}"/>"#))
        .collect();
    format!(
        r##"<mxGraphModel pageWidth="900" pageHeight="640"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}{}<mxCell id="x" style="strokeColor=#7A3EB1;endArrow=none;strokeWidth=2;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="250" y="330" as="sourcePoint"/><mxPoint x="560" y="150" as="targetPoint"/></mxGeometry></mxCell><mxCell id="m" style="{style}jumpStyle=arc;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"><Array as="points">{points}</Array></mxGeometry></mxCell></root></mxGraphModel>"##,
        shape("a", a, 80., 200.),
        shape("b", b, 640., 330.),
        shape("c", c, 700., 60.),
    )
}

struct Stage {
    ui: EditorWindow,
    /// Where the marks of the drag are, which are not part of the drawing.
    marks: std::cell::RefCell<Vec<Point>>,
}

impl Stage {
    fn open(file: &Path, dark: bool, arabic: bool) -> Self {
        let ui = editor(Some(file)).unwrap();
        ui.show().unwrap();
        ui.window().set_size(PhysicalSize::new(1360, 840));
        if ui.get_dark() != dark {
            ui.invoke_toggle_theme();
        }
        ui.set_rtl(arabic);
        ui.set_guides(false);
        ui.set_grid(false);
        assert_eq!(ui.get_page_dark(), dark);
        Self {
            ui,
            marks: Default::default(),
        }
    }
    fn pointer(&self, phase: Gesture, p: Point) {
        self.ui.invoke_pointer(phase, p.0, p.1, false);
    }
    fn click(&self, p: Point) {
        self.pointer(Gesture::Down, p);
        self.pointer(Gesture::Up, p);
    }
    fn mark(&self) {
        let mut marks = self.marks.borrow_mut();
        for of in [
            self.ui.get_link_ends(),
            self.ui.get_bends(),
            self.ui.get_ports(),
        ] {
            marks.extend(of.iter().map(|p| (p.x, p.y)));
        }
        // The frame of a selected shape, a point for each step along it.
        for b in self.ui.get_boxes().iter() {
            for i in 0..=40 {
                let (x, y) = (b.w * i as f32 / 40., b.h * i as f32 / 40.);
                marks.extend([
                    (b.left + x, b.top),
                    (b.left + x, b.top + b.h),
                    (b.left, b.top + y),
                    (b.left + b.w, b.top + y),
                ]);
            }
        }
    }
    fn shot(&self) -> Shot {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(400));
        finish_painting(&self.ui);
        self.ui.window().take_snapshot().expect("snapshot")
    }
    /// The page alone, without a selection.
    fn at_rest(&self) -> Shot {
        self.pointer(Gesture::Leave, (0., 0.));
        for _ in 0..3 {
            self.ui.invoke_command(Command::Cancel);
        }
        assert!(self.ui.get_route().row_count() == 0 && self.ui.get_boxes().row_count() == 0);
        self.shot()
    }
    /// The page itself as the stage shows it now, without any marks on it.
    fn paper(&self) -> Paper {
        let live = self.ui.get_live_tiles();
        let mut parts: Vec<_> = live
            .iter()
            .map(|t| ((t.left, t.top, t.w, t.h), (t.clip_x, t.clip_y), t.art))
            .collect();
        if parts.is_empty() {
            let tiles = self.ui.get_tiles();
            let whole = tiles.iter().map(|t| {
                let size = t.art.size();
                let (w, h) = (size.width as i32, size.height as i32);
                ((t.left, t.top, w, h), (0, 0), t.art)
            });
            parts = whole.collect();
        }
        let mut paper = Paper::new();
        for ((left, top, w, h), (x, y), art) in parts {
            let pixels = art.to_rgba8_premultiplied().expect("pixels");
            for row in 0..h {
                let from = ((y + row) as u32 * pixels.width()) as usize + x as usize;
                let line = &pixels.as_slice()[from..from + w as usize];
                paper.extend((left..).zip(line).map(|(x, p)| ((top + row, x), *p)));
            }
        }
        paper
    }
    /// How many pixels of the page differ, away from the marks.
    fn differences(&self, a: &Shot, b: &Shot) -> usize {
        let (scale, left, top) = (
            self.ui.get_scale(),
            self.ui.get_sheet_x(),
            self.ui.get_sheet_y(),
        );
        let marks = self.marks.borrow();
        let width = a.width() as usize;
        let (w, h) = ((900. * scale) as usize, (640. * scale) as usize);
        let mut count = 0;
        for y in 2..h - 2 {
            for x in 2..w - 2 {
                let i = (top as usize + y) * width + left as usize + x;
                let (p, q) = (a.as_slice()[i], b.as_slice()[i]);
                let far = |a: u8, b: u8| a.abs_diff(b) > 24;
                if (far(p.r, q.r) || far(p.g, q.g) || far(p.b, q.b))
                    && !marks.iter().any(|(mx, my)| {
                        (mx * scale - x as f32).abs() < 12. && (my * scale - y as f32).abs() < 12.
                    })
                {
                    count += 1;
                }
            }
        }
        count
    }
}

fn keep(name: &str, shot: &Shot) {
    let Some(dir) = std::env::var_os("ROSOOM_DRAG_OUT").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let size = rosoom_render::sk::IntSize::from_wh(shot.width(), shot.height()).unwrap();
    rosoom_render::sk::Pixmap::from_vec(shot.as_bytes().to_vec(), size)
        .unwrap()
        .save_png(dir.join(format!("{name}.png")))
        .unwrap();
}

/// Drag in one way and compare. What is wrong with it, if anything.
fn compare(kind: &str, look: &str, stage: &Stage, line: &[Point], name: &str) -> Option<String> {
    let ui = &stage.ui;
    let before = stage.at_rest();
    // A place on the line that is on no shape and no other line.
    let (a, b) = (line[line.len() / 3], line[line.len() / 3 + 1]);
    let middle = ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
    let (from, to) = match kind {
        "new" => {
            stage.pointer(Gesture::Hover, (180., 230.));
            let ports: Vec<_> = ui.get_ports().iter().map(|p| (p.x, p.y)).collect();
            let lowest = ports.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
            (lowest.expect("connection points"), (420., 540.))
        }
        "move" => ((115., 228.), (175., 348.)),
        "resize" => {
            stage.click((115., 228.));
            ((200., 260.), (260., 330.))
        }
        _ => {
            stage.click(middle);
            assert!(ui.get_selection().edge, "{name}: the line is selected");
            stage.mark();
            match kind {
                "end" => {
                    let end = ui.get_link_ends().iter().last().unwrap();
                    ((end.x, end.y), (560., 540.))
                }
                "start" => {
                    let start = ui.get_link_ends().row_data(0).unwrap();
                    ((start.x, start.y), (90., 480.))
                }
                _ => {
                    let bends = ui.get_bends();
                    let bend = bends.row_data(bends.row_count() / 2).unwrap();
                    ((bend.x, bend.y), (bend.x + 45., bend.y + 65.))
                }
            }
        }
    };
    stage.pointer(Gesture::Down, from);
    for i in 1..=5 {
        let t = i as f32 / 5.;
        let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        stage.pointer(Gesture::Drag, at);
        // An earlier frame has to give way to a later one.
        if i == 3 {
            finish_painting(ui);
        }
    }
    let during = stage.shot();
    let live = ui.get_live_tiles().row_count() > 0;
    let paper = stage.paper();
    stage.mark();
    let route: Vec<Point> = ui.get_route().iter().map(|p| (p.x, p.y)).collect();
    stage.pointer(Gesture::Up, to);
    let after = stage.at_rest();
    keep(&format!("{name}-1-during"), &during);
    keep(&format!("{name}-2-after"), &after);
    if stage.differences(&before, &after) < 100 {
        return Some(format!("{name}: the drag changed nothing"));
    }
    if look == "square" && kind != "new" {
        let level = |w: &[Point]| (w[0].0 - w[1].0).abs() < 0.1 || (w[0].1 - w[1].1).abs() < 0.1;
        if route.len() < 2 || !route.windows(2).all(level) {
            return Some(format!("{name}: a square line is not square: {route:?}"));
        }
    }
    let wrong = stage.differences(&during, &after);
    if wrong > 0 {
        return Some(format!("{name}: {wrong} pixels differ during the drag"));
    }
    // The page itself has exactly the same pixels, also where the marks are:
    // the heads of the line are under them.
    let rest = stage.paper();
    let places = paper.iter().filter(|(at, p)| rest.get(at) != Some(p));
    let (count, first) = (places.clone().count(), places.map(|(at, _)| *at).min());
    if !live || paper.len() != rest.len() || count > 0 {
        return Some(format!(
            "{name}: {count} pixels of the page differ, from {first:?} (row, column); shown: {live}"
        ));
    }
    None
}

#[test]
fn a_dragged_connector_looks_as_it_will_after_letting_go() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        },
    )))
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drag.drawio");
    let mut wrong = Vec::new();
    for (look, style, bends) in LOOKS {
        for dark in [false, true] {
            // The dark ones are in Arabic.
            let xml = drawing(style, bends, dark);
            std::fs::write(&file, &xml).unwrap();
            let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            let page = &session.pages()[0];
            let edge = page.edges.iter().find(|e| e.from_node.is_some()).unwrap();
            let line = page.route(edge.id).unwrap().points;
            for kind in KINDS {
                let stage = Stage::open(&file, dark, dark);
                let theme = if dark { "dark" } else { "light" };
                let name = format!("{look}-{kind}-{theme}");
                wrong.extend(compare(kind, look, &stage, &line, &name));
            }
        }
    }
    for arabic in [false, true] {
        let stage = Stage::open(&file, arabic, arabic);
        stage.ui.set_picture_size(2);
        stage.ui.invoke_file_dialog(true);
        stage.ui.set_dialog_path("orders.png".into());
        let name = if arabic { "ar" } else { "en" };
        keep(&format!("export-window-{name}"), &stage.shot());
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
