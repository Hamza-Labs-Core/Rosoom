// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{Item, edit::DiagramSession, layout::Theme};
#[test]
fn inline_theme() {
    let xml = r##"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="v1" value="&lt;font color=&quot;#000000&quot;&gt;DarkInline&lt;/font&gt;" style="rounded=1;html=1;fillColor=#ffffff;fontColor=#000000;" vertex="1" parent="1">
          <mxGeometry x="20" y="20" width="160" height="60" as="geometry"/>
        </mxCell></root></mxGraphModel>"##;
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    s.apply_theme(0, Theme::Cyan, true).unwrap();
    let doc = s.to_document().unwrap();
    let run_col = doc.pages[0].items.iter().find_map(|i| match i {
        Item::Text(t) => t.runs.first().and_then(|r| r.color),
        _ => None,
    });
    assert_eq!(run_col.unwrap(), Theme::Cyan.palette(true).text);
    let saved = rosoom_core::write::write_drawio(&s).unwrap();
    let r = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(
        s.pages()[0].nodes[0].html_label,
        r.pages()[0].nodes[0].html_label
    );
    assert!(s.undo());
    assert!(
        s.pages()[0].nodes[0]
            .html_label
            .as_deref()
            .unwrap()
            .contains("#000000")
    );
}

#[test]
fn selection_layout_and_theme_preserve_other_shapes_and_undo_bytes() -> anyhow::Result<()> {
    use rosoom_core::{Box2, edit::NodeKind, layout::Layout, write::write_drawio};
    let mut s = DiagramSession::new_blank(900., 700.)?;
    s.add_node(0, NodeKind::Rectangle, Box2::new(160., 80., 100., 60.), "A")?;
    s.add_node(
        0,
        NodeKind::Rectangle,
        Box2::new(390., 160., 100., 60.),
        "B",
    )?;
    s.drop_icon(0, 0, &rosoom_core::cloud::RESOURCES[0], 600., 300., false)?;
    let mut s = DiagramSession::from_drawio(write_drawio(&s)?.as_bytes())?;
    let a = s.pages()[0].nodes[0].id;
    let b = s.pages()[0].nodes[1].id;
    let before = write_drawio(&s)?;
    let logo = s.pages()[0].nodes[2].clone();
    assert!(logo.is_official_logo());
    assert!(!s.arrange_nodes(0, Layout::Tree, &[a])?);
    assert!(!s.can_undo());
    assert!(s.arrange_nodes(0, Layout::TopDown, &[a, b])?);
    assert_eq!(s.pages()[0].nodes[2].bounds, logo.bounds);
    assert!(s.undo());
    assert_eq!(write_drawio(&s)?, before);
    s.apply_theme(0, Theme::Emerald, true)?;
    let themed = &s.pages()[0].nodes[2];
    assert_eq!(
        (themed.stroke, themed.fill, themed.text_color),
        (logo.stroke, logo.fill, logo.text_color)
    );
    assert!(s.undo());
    assert_eq!(write_drawio(&s)?, before);
    Ok(())
}
