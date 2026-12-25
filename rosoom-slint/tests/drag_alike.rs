// SPDX-License-Identifier: MPL-2.0
//! The page is the same, pixel for pixel, while something is dragged and after
//! letting go: shapes without connectors in containers, groups and tables,
//! copies, labels, and new shapes from the panes. On a dark page the letters
//! have a colour for what they lie on, and that changes on the way.
//! Alone in its file: an open editor registers fonts for the whole process.
use rosoom_core::edit::DiagramSession;
use rosoom_slint::{Command, DragFrom, DragItem, EditorWindow, Gesture, editor, finish_painting};
use slint::{ComponentHandle, Model, PhysicalSize};
use std::path::Path;
use std::time::Duration;

include!("support/paper.rs");

type Point = (f32, f32);

struct Case {
    name: &'static str,
    /// Clicked first, the true ones with Shift.
    clicks: &'static [(Point, bool)],
    from: Point,
    to: Point,
}

const fn case(
    name: &'static str,
    clicks: &'static [(Point, bool)],
    from: Point,
    to: Point,
) -> Case {
    Case {
        name,
        clicks,
        from,
        to,
    }
}

const CASES: [Case; 12] = [
    case("inside a container", &[], (245., 115.), (255., 195.)),
    case("out of a container", &[], (245., 115.), (90., 265.)),
    case("into a container", &[], (55., 45.), (260., 215.)),
    case("out of a nested one", &[], (400., 165.), (260., 215.)),
    case("a container", &[], (240., 55.), (280., 75.)),
    case("a group", &[], (606., 98.), (666., 478.)),
    case("a table", &[], (150., 345.), (210., 420.)),
    case(
        "a row",
        &[((80., 375.), false), ((80., 375.), false)],
        (80., 375.),
        (80., 460.),
    ),
    case("from under a text", &[], (600., 450.), (780., 560.)),
    case(
        "two shapes",
        &[((460., 385.), false), ((55., 45.), true)],
        (460., 385.),
        (500., 540.),
    ),
    case(
        "a new size",
        &[((245., 115.), false)],
        (330., 140.),
        (350., 230.),
    ),
    case("a copy", &[], (245., 115.), (90., 265.)),
];

/// None of the letters have a colour of their own.
fn drawing(arabic: bool, line: bool) -> String {
    let word = |en, ar| if arabic { ar } else { en };
    let cell = |id: &str, label: &str, style: &str, parent: &str, [x, y, w, h]: [i32; 4]| {
        format!(
            r#"<mxCell id="{id}" value="{label}" style="{style}html=1;" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        )
    };
    let text = "text;align=center;verticalAlign=middle;";
    let mut cells = [
        cell("p", word("Loose", "حر"), text, "1", [30, 30, 110, 40]),
        // A container, one in it, and texts in both.
        cell(
            "c",
            word("Team", "الفريق"),
            "swimlane;startSize=30;fillColor=#DAE8FC;swimlaneFillColor=#F5F9FF;",
            "1",
            [200, 40, 320, 240],
        ),
        cell("t", word("Inside", "داخل"), text, "c", [20, 60, 110, 40]),
        cell(
            "n",
            "",
            "rounded=1;container=1;fillColor=#FFF2CC;",
            "c",
            [160, 60, 140, 150],
        ),
        cell("u", word("Deeper", "أعمق"), text, "n", [15, 50, 110, 40]),
        // A group with something light behind a text and an empty frame.
        cell("g", "", "group;", "1", [560, 40, 260, 120]),
        cell("r", "", "fillColor=#D5E8D4;", "g", [0, 0, 260, 120]),
        cell("v", word("Member", "عضو"), text, "g", [20, 40, 100, 40]),
        cell(
            "w",
            word("Frame", "إطار"),
            "fillColor=none;",
            "g",
            [140, 30, 100, 60],
        ),
        cell(
            "b",
            word("Costs", "التكاليف"),
            "shape=table;startSize=30;container=1;collapsible=0;childLayout=tableLayout;fillColor=#FFE6CC;",
            "1",
            [40, 330, 300, 150],
        ),
    ]
    .concat();
    let rows = [
        ["Rent", "الإيجار", "900"],
        ["Power", "الكهرباء", "120"],
        ["Paper", "الورق", "35"],
    ];
    for (i, [en, ar, sum]) in rows.into_iter().enumerate() {
        let row = format!("b{i}");
        let y = 30 + 40 * i as i32;
        cells += &cell(
            &row,
            "",
            "shape=tableRow;horizontal=0;startSize=0;swimlaneHead=0;swimlaneBody=0;collapsible=0;dropTarget=0;fillColor=none;",
            "b",
            [0, y, 300, 40],
        );
        let part = "shape=partialRectangle;connectable=0;fillColor=none;overflow=hidden;";
        for (k, label) in [word(en, ar), sum].into_iter().enumerate() {
            let place = [150 * k as i32, 0, 150, 40];
            cells += &cell(&format!("{row}{k}"), label, part, &row, place);
        }
    }
    // Something light that is no container, with a text over it.
    cells += &cell("l", "", "fillColor=#F8CECC;", "1", [400, 330, 220, 140]);
    cells += &cell("o", word("Above", "فوق"), text, "1", [430, 370, 120, 40]);
    if line {
        cells += &format!(
            r#"<mxCell id="e" value="{}" style="endArrow=none;html=1;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="400" y="600" as="sourcePoint"/><mxPoint x="860" y="600" as="targetPoint"/></mxGeometry></mxCell>"#,
            word("Way", "طريق")
        );
    }
    format!(
        r#"<mxGraphModel pageWidth="900" pageHeight="640"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    )
}

fn open(file: &Path, dark: bool) -> EditorWindow {
    let ui = editor(Some(file)).unwrap();
    ui.show().unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    if ui.get_dark() != dark {
        ui.invoke_toggle_theme();
    }
    // The dark ones are in Arabic.
    ui.set_rtl(dark);
    ui.set_guides(false);
    ui.set_grid(false);
    assert_eq!(ui.get_page_dark(), dark);
    settle(&ui);
    ui.window().take_snapshot().expect("snapshot");
    settle(&ui);
    ui
}

fn settle(ui: &EditorWindow) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(400));
    finish_painting(ui);
}

fn way(from: Point, to: Point) -> impl Iterator<Item = (i32, Point)> {
    (1..=5).map(move |i| {
        let t = i as f32 / 5.;
        let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        // Exactly there in the end, where the pointer lets go.
        (i, if i == 5 { to } else { at })
    })
}

/// What is wrong, if anything: `during` is the page at the end of the drag, and
/// `let_go` ends it.
fn compare(ui: &EditorWindow, name: &str, before: &Paper, let_go: impl FnOnce()) -> Option<String> {
    settle(ui);
    let live = ui.get_live_tiles().row_count() > 0;
    let over = ui.get_drag_art().size().width > 0 || !ui.get_held_label().is_empty();
    let during = paper(ui);
    let_go();
    settle(ui);
    assert_eq!(ui.get_error(), "", "{name}");
    assert_eq!(ui.get_live_tiles().row_count(), 0, "{name}: it is over");
    let after = paper(ui);
    let apart = |a: &Paper, b: &Paper| {
        let places = a.iter().filter(|(at, p)| b.get(at) != Some(p));
        let places: Vec<_> = places.map(|(at, _)| *at).collect();
        (places.len(), places.into_iter().min())
    };
    if apart(before, &after).0 < 50 {
        return Some(format!("{name}: the drag changed nothing"));
    }
    if !live || over {
        return Some(format!(
            "{name}: shown by the drawing: {live}, something else over it: {over}"
        ));
    }
    let (count, first) = apart(&during, &after);
    (count > 0 || during.len() != after.len())
        .then(|| format!("{name}: {count} pixels of the page differ, from {first:?} (row, column)"))
}

/// The page gets another zoom while a text is dragged out of its container.
fn zoomed(ui: &EditorWindow, theme: &str) -> Option<String> {
    let (from, to) = ((245., 115.), (90., 265.));
    ui.invoke_pointer(Gesture::Down, from.0, from.1, false);
    for (_, (x, y)) in way(from, to) {
        ui.invoke_pointer(Gesture::Drag, x, y, false);
    }
    finish_painting(ui);
    assert!(ui.get_live_tiles().row_count() > 0);
    ui.invoke_step_zoom(0.25);
    ui.invoke_refresh_view();
    assert!(ui.get_zoom_preview(), "painted away from the window");
    finish_painting(ui);
    assert!(
        ui.get_drag_art().size().width > 0,
        "its picture is at the pointer meanwhile"
    );
    let end = std::time::Instant::now() + Duration::from_secs(60);
    while ui.get_zoom_preview() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(2));
        ui.invoke_zoom_ready();
    }
    assert!(!ui.get_zoom_preview());
    // At once, and not only with the next frame.
    assert!(ui.get_live_tiles().row_count() > 0, "no jump back");
    assert_eq!(ui.get_drag_art().size().width, 0);
    let before = {
        let tiles = ui.get_live_tiles();
        ui.set_live_tiles(Default::default());
        let rest = paper(ui);
        ui.set_live_tiles(tiles);
        rest
    };
    compare(ui, &format!("zoomed, {theme}"), &before, || {
        ui.invoke_pointer(Gesture::Up, to.0, to.1, false);
    })
}

/// The zoom goes back before the page is painted for the other one.
fn zoomed_back(ui: &EditorWindow) {
    ui.invoke_pointer(Gesture::Down, 245., 115., false);
    ui.invoke_pointer(Gesture::Drag, 90., 265., false);
    finish_painting(ui);
    assert!(ui.get_live_tiles().row_count() > 0);
    let zoom = ui.get_zoom();
    ui.invoke_step_zoom(1.);
    ui.invoke_refresh_view();
    finish_painting(ui);
    assert!(ui.get_zoom_preview() && ui.get_live_tiles().row_count() == 0);
    assert!(ui.get_drag_art().size().width > 0);
    ui.set_zoom(zoom);
    ui.invoke_refresh_view();
    assert!(!ui.get_zoom_preview(), "the page is still there");
    assert!(ui.get_live_tiles().row_count() > 0, "at once");
    assert_eq!(ui.get_drag_art().size().width, 0);
}

/// The page is moved about while the end of a connector is held.
fn moved_about(ui: &EditorWindow) {
    ui.invoke_pointer(Gesture::Down, 780., 600., false);
    ui.invoke_pointer(Gesture::Up, 780., 600., false);
    assert!(ui.get_selection().edge);
    ui.invoke_pointer(Gesture::Down, 860., 600., false);
    ui.invoke_pointer(Gesture::Drag, 720., 540., false);
    finish_painting(ui);
    let shown = || ui.get_live_tiles().iter().collect::<Vec<_>>();
    let frame = shown();
    assert!(!frame.is_empty());
    for i in 1..=5 {
        ui.invoke_pan_view(4. * i as f32, 3. * i as f32);
        assert!(!ui.get_zoom_preview(), "the page still covers the view");
        assert!(shown() == frame, "no new frame");
    }
    // A new one has other pictures, also when they look the same.
    finish_painting(ui);
    assert!(shown() != frame);
}

/// An undo while a shape gets a new size leaves no guide.
fn undone_size(ui: &EditorWindow) {
    ui.set_guides(true);
    ui.invoke_pointer(Gesture::Down, 55., 45., false);
    ui.invoke_pointer(Gesture::Up, 55., 45., false);
    ui.invoke_pointer(Gesture::Down, 140., 70., false);
    // As far as the left side of the container.
    ui.invoke_pointer(Gesture::Drag, 199., 90., false);
    assert!(ui.get_guide_x() > -900_000., "a guide");
    assert_eq!(ui.get_drag_box().w, 0.);
    ui.invoke_command(Command::Undo);
    let is_over = || {
        ui.get_guide_x() < -900_000.
            && ui.get_guide_y() < -900_000.
            && ui.get_measures().row_count() == 0
    };
    assert!(is_over());
    ui.invoke_pointer(Gesture::Drag, 199., 95., false);
    ui.invoke_pointer(Gesture::Up, 199., 95., false);
    assert!(is_over());
}

/// An undo ends the drag and takes back what was done before it.
fn undone(ui: &EditorWindow) {
    let first = paper(ui);
    ui.invoke_pointer(Gesture::Down, 55., 45., false);
    ui.invoke_pointer(Gesture::Up, 75., 200., false);
    settle(ui);
    assert!(paper(ui) != first && ui.get_can_undo());
    ui.invoke_pointer(Gesture::Down, 245., 115., false);
    ui.invoke_pointer(Gesture::Drag, 255., 195., false);
    settle(ui);
    assert!(ui.get_live_tiles().row_count() > 0);
    ui.invoke_command(Command::Undo);
    let is_over = || {
        ui.get_live_tiles().row_count() == 0
            && ui.get_drag_box().w == 0.
            && ui.get_drag_art().size().width == 0
    };
    assert!(is_over());
    assert!(paper(ui) == first, "as it was in the beginning");
    // The button is still down. The rest of it changes nothing.
    ui.invoke_pointer(Gesture::Drag, 90., 265., false);
    settle(ui);
    assert!(is_over());
    ui.invoke_pointer(Gesture::Up, 90., 265., false);
    settle(ui);
    assert!(is_over() && !ui.get_can_undo());
    assert!(paper(ui) == first);
}

#[test]
fn the_page_is_the_same_during_a_drag_and_after_it() {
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
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        std::fs::write(&file, drawing(dark, false)).unwrap();
        for Case {
            name,
            clicks,
            from,
            to,
        } in CASES
        {
            let ui = open(&file, dark);
            let name = format!("{name}, {theme}");
            for ((x, y), shift) in clicks {
                ui.invoke_pointer(Gesture::Down, *x, *y, *shift);
                ui.invoke_pointer(Gesture::Up, *x, *y, *shift);
            }
            settle(&ui);
            let before = paper(&ui);
            ui.set_duplicate_drag(name.starts_with("a copy"));
            ui.invoke_pointer(Gesture::Down, from.0, from.1, false);
            for (i, (x, y)) in way(from, to) {
                ui.invoke_pointer(Gesture::Drag, x, y, false);
                // An earlier frame has to give way to a later one.
                if i == 3 {
                    finish_painting(&ui);
                }
            }
            wrong.extend(compare(&ui, &name, &before, || {
                ui.invoke_pointer(Gesture::Up, to.0, to.1, false);
                ui.set_duplicate_drag(false);
            }));
        }

        // A new text from the pane beside the drawing. It goes into the light
        // container, and out of the drawing again on the way.
        let ui = open(&file, dark);
        let before = paper(&ui);
        ui.invoke_lift(DragItem {
            from: DragFrom::Preset,
            key: Default::default(),
            index: 6,
        });
        assert!(ui.get_carrying());
        ui.invoke_carry(120., 250., true);
        finish_painting(&ui);
        assert!(ui.get_live_tiles().row_count() > 0);
        ui.invoke_carry(-500., 250., false);
        finish_painting(&ui);
        assert_eq!(ui.get_live_tiles().row_count(), 0);
        assert!(paper(&ui) == before, "nothing of it is left");
        ui.invoke_carry(280., 220., true);
        wrong.extend(compare(
            &ui,
            &format!("a new text, {theme}"),
            &before,
            || {
                ui.invoke_put_down(280., 220.);
                ui.invoke_let_go();
            },
        ));

        // The same, given up.
        let ui = open(&file, dark);
        ui.invoke_lift(DragItem {
            from: DragFrom::Preset,
            key: Default::default(),
            index: 6,
        });
        ui.invoke_carry(280., 220., true);
        settle(&ui);
        assert!(ui.get_live_tiles().row_count() > 0);
        ui.invoke_let_go();
        assert_eq!(ui.get_live_tiles().row_count(), 0);
        assert!(ui.get_drag_box().w == 0. && ui.get_drag_art().size().width == 0);
        settle(&ui);
        assert!(paper(&ui) == before && !ui.get_dirty(), "nothing is left");

        wrong.extend(zoomed(&open(&file, dark), theme));
        undone(&open(&file, dark));
        zoomed_back(&open(&file, dark));
        undone_size(&open(&file, dark));

        // The label of a connector, from the page onto something light.
        let xml = drawing(dark, true);
        std::fs::write(&file, &xml).unwrap();
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let from = session.pages()[0].label_spots()[0].bounds.center();
        let to = (520., 440.);
        moved_about(&open(&file, dark));
        let ui = open(&file, dark);
        let before = paper(&ui);
        ui.invoke_pointer(Gesture::Down, from.0, from.1, false);
        for (_, (x, y)) in way(from, to) {
            ui.invoke_pointer(Gesture::Drag, x, y, false);
        }
        assert!(!ui.get_held_label().is_empty(), "the label is held");
        wrong.extend(compare(&ui, &format!("a label, {theme}"), &before, || {
            ui.invoke_pointer(Gesture::Up, to.0, to.1, false);
        }));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
