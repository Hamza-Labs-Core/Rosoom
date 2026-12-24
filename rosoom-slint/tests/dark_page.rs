// SPDX-License-Identifier: MPL-2.0
//! The dark page as it is drawn, read from the pixels.
//! Alone in its file: an open editor registers fonts for the whole process.
use maktab_kit::{
    settings,
    shared::{Choices, DarkPage, Language, Theme},
};
use rosoom_slint::{editor, finish_painting};
use slint::{ComponentHandle, PhysicalSize};
use std::time::Duration;

/// Two shapes far apart, with nothing between them.
const DRAWING: &str = r#"<mxfile><diagram id="p" name="p"><mxGraphModel BACKGROUND page="1" pageWidth="800" pageHeight="800"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" style="html=1;" vertex="1" parent="1"><mxGeometry width="40" height="40" as="geometry"/></mxCell><mxCell id="b" style="html=1;" vertex="1" parent="1"><mxGeometry x="600" y="600" width="40" height="40" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;

/// The dots and the grid are seen on the dark page. A background of the
/// drawing itself is shown instead of the dark page.
#[test]
fn dots_and_grid_are_drawn_on_the_dark_page() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        },
    )))
    .unwrap();
    let look = |page| Choices {
        language: Some(Language::English),
        theme: Some(Theme::Dark),
        dark_page: Some(page),
        dark_pages: Some(true),
    };
    settings::start_in(None, look(DarkPage::Graphite));
    let open = |background: &str| {
        let file = std::env::temp_dir().join(format!("rosoom-dots-{}.drawio", std::process::id()));
        std::fs::write(&file, DRAWING.replace("BACKGROUND", background)).unwrap();
        let ui = editor(Some(&file)).unwrap();
        std::fs::remove_file(&file).unwrap();
        ui.show().unwrap();
        ui.window().set_size(PhysicalSize::new(1360, 840));
        ui
    };
    // How many of the pixels between the shapes have the color, and how many
    // have another.
    let count = |ui: &rosoom_slint::EditorWindow, paper: [u8; 3]| {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        finish_painting(ui);
        let shot = ui.window().take_snapshot().expect("snapshot");
        let place = |at: f32, by: f32| (at + by * ui.get_scale()).round() as usize;
        let (mut same, mut other) = (0, 0);
        for y in place(ui.get_sheet_y(), 100.)..place(ui.get_sheet_y(), 500.) {
            for x in place(ui.get_sheet_x(), 100.)..place(ui.get_sheet_x(), 500.) {
                let p = shot.as_slice()[y * shot.width() as usize + x];
                if [p.r, p.g, p.b] == paper {
                    same += 1;
                } else {
                    other += 1;
                }
            }
        }
        (same, other)
    };

    let plain = open("");
    for (page, paper) in [
        (DarkPage::Graphite, [57, 58, 60]),
        (DarkPage::Slate, [52, 61, 72]),
        (DarkPage::WarmCharcoal, [64, 58, 55]),
    ] {
        settings::change(look(page));
        let (same, dots) = count(&plain, paper);
        assert!(dots > 0, "no dots on {page:?}");
        assert!(same > dots * 20, "{page:?}: {same} and {dots}");
        plain.set_grid(true);
        let (_, lines) = count(&plain, paper);
        assert!(lines > dots * 3, "no grid on {page:?}: {lines} and {dots}");
        plain.set_grid(false);
    }

    let own = open(r##"background="#FFF8E1""##);
    let (same, other) = count(&own, [255, 248, 225]);
    assert!(same > 0 && other == 0, "{same} and {other}");
}
