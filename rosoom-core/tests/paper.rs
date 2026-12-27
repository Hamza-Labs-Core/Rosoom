// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Unit},
    photo::Photo,
    write::{write_drawio, write_svg},
};

#[test]
fn paper_round_trip_and_history() -> anyhow::Result<()> {
    let mut doc=DiagramSession::from_drawio(br#"<mxGraphModel custom="stay" gridSize="8" page="0" pageScale="0.75"><root><mxCell id="0"/><mxCell id="1" parent="0"/></root></mxGraphModel>"#)?;
    let before = doc.pages()[0].clone();
    assert_eq!(before.paper.grid, 8.);
    let mut paper = before.paper.clone();
    paper.unit = Unit::Mm;
    paper.margin = 12.;
    paper.vertical = vec![100., 200.];
    paper.horizontal = vec![70.];
    paper.right = true;
    paper.ruler = true;
    paper.grid_color = Some("#ff2211".into());
    paper.set_photo(&Photo::from_rgba(2, 2, vec![255; 16])?, 1100., 850.)?;
    doc.setup_page(0, 1100., 850., Some("#112233".into()), paper.clone(), false)?;
    let xml = write_drawio(&doc)?;
    for attr in [
        "custom=\"stay\"",
        "page=\"1\"",
        "pageScale=\"1\"",
        "pageWidth=\"1100\"",
        "backgroundImage=",
        "gridSize=\"8\"",
        "background=\"#112233\"",
    ] {
        assert!(xml.contains(attr), "{attr}");
    }
    let again = DiagramSession::from_drawio(xml.as_bytes())?;
    assert_eq!(again.pages()[0].paper, paper);
    assert_eq!(again.pages()[0].lower()?.items.len(), 1);
    assert!(write_svg(&again, 0)?.contains("data:image/png;base64,"));
    let mut cleared = again.clone();
    let mut blank = paper.clone();
    blank.clear_photo();
    blank.vertical.clear();
    blank.grid_color = None;
    cleared.setup_page(0, 1100., 850., None, blank.clone(), false)?;
    let saved = write_drawio(&cleared)?;
    assert!(!saved.contains("backgroundImage="));
    assert_eq!(
        DiagramSession::from_drawio(saved.as_bytes())?.pages()[0].paper,
        blank
    );
    assert!(doc.undo());
    assert_eq!(doc.pages()[0], before);
    assert!(doc.redo());
    assert_eq!(doc.pages()[0].paper, paper);
    let id = doc.add_node(0, NodeKind::Ellipse, Box2::new(20., 20., 40., 40.), "")?;
    let fragment = doc.pages()[0].fragment(&[id], [])?;
    assert!(!fragment.paper.has_photo());
    assert!(fragment.paper.vertical.is_empty());
    Ok(())
}

#[test]
fn fit_negative_coordinates_and_reject_bad_values() -> anyhow::Result<()> {
    let mut doc = DiagramSession::new_blank(900., 700.)?;
    doc.add_node(0, NodeKind::Rectangle, Box2::new(-80., 200., 100., 50.), "")?;
    let before = doc.pages()[0].clone();
    let mut p = before.paper.clone();
    for invalid in [0., -1., f32::NAN, f32::INFINITY] {
        p.grid = invalid;
        assert!(
            doc.setup_page(0, 500., 400., None, p.clone(), false)
                .is_err()
        );
        assert_eq!(doc.pages()[0], before);
    }
    p.grid = 20.;
    p.margin = 25.;
    doc.setup_page(0, 500., 400., None, p, true)?;
    let page = &doc.pages()[0];
    let b = page.nodes[0].bounds;
    assert!(b.x >= 25. && b.y >= 25. && page.width < 200. && page.height < 150.);
    assert!(doc.undo());
    assert_eq!(doc.pages()[0], before);
    Ok(())
}

#[test]
fn invalid_settings_are_atomic_and_page_local() -> anyhow::Result<()> {
    let mut doc = DiagramSession::new_blank(800., 600.)?;
    doc.add_page("Second", 500., 300.)?;
    let before = doc.pages().to_vec();
    let revision = doc.revision();
    let mut p = before[1].paper.clone();
    p.margin = 150.;
    assert!(
        doc.setup_page(1, 500., 300., None, p.clone(), false)
            .is_err()
    );
    p.margin = 0.;
    p.horizontal = vec![10.; 129];
    assert!(
        doc.setup_page(1, 500., 300., None, p.clone(), false)
            .is_err()
    );
    p.horizontal.clear();
    assert!(
        doc.setup_page(1, 500., 300., Some("invalid".into()), p.clone(), false)
            .is_err()
    );
    doc.setup_page(1, 500., 300., None, p.clone(), false)?;
    assert_eq!(doc.revision(), revision);
    assert_eq!(doc.pages(), before);
    p.unit = Unit::Point;
    p.grid = 5.;
    doc.setup_page(1, 600., 400., None, p.clone(), false)?;
    let reopened = DiagramSession::from_drawio(write_drawio(&doc)?.as_bytes())?;
    assert_eq!(reopened.pages()[0].paper, before[0].paper);
    assert_eq!(reopened.pages()[1].paper, p);
    Ok(())
}
