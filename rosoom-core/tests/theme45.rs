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
