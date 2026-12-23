// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{edit::DiagramSession, write::write_drawio};

#[test]
fn moving_unrelated_shape_preserves_quoted_connector_bytes() {
    let xml = r#"<mxGraphModel><root>
  <mxCell id="0"/>
  <mxCell id="1" parent="0"/>
  <mxCell id="v" parent="1" vertex="1"><mxGeometry x="20" y="20" width="100" height="50" as="geometry"/></mxCell>
  <mxCell id="e" parent="1" edge="1" value="Label" style="fontFamily=&quot;Times New Roman&quot;;"><mxGeometry relative="1" as="geometry"><mxPoint x="100" y="100" as="sourcePoint"/><mxPoint x="200" y="150" as="targetPoint"/></mxGeometry></mxCell>
</root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(s.pages()[0].edges.len(), 1);
    let id = s.pages()[0].nodes[0].id;
    s.move_node(0, id, 5., 0.).unwrap();
    let out = write_drawio(&s).unwrap();
    let edge = &xml[xml.find(r#"<mxCell id="e""#).unwrap()..xml.find("</root>").unwrap()];
    assert!(out.contains(edge));
    DiagramSession::from_drawio(out.as_bytes()).unwrap();
}

#[test]
fn editing_connector_label_preserves_metadata_and_special_characters() {
    let metadata = r#"link="https://example.org/?x=1&amp;y=2" tooltip="قال &quot;أهلاً&quot;&#10;&lt;&amp;&apos;" "#;
    let xml = format!(
        r#"<mxGraphModel><root>
        <mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="ع&amp;&lt;&quot;&#10;" parent="1" vertex="1" {metadata}style="fontFamily=&quot;خط &amp; &lt;A&gt;&quot;;">
            <mxGeometry width="100" height="50" as="geometry"/>
        </mxCell>
        <mxCell id="e&apos;&amp;&quot;" parent="1" edge="1" {metadata}source="ع&amp;&lt;&quot;&#10;" value="Old" style="fontFamily=&quot;خط &amp; &lt;A&gt;&quot;;">
            <mxGeometry relative="1" as="geometry"><mxPoint x="200" y="150" as="targetPoint"/></mxGeometry>
        </mxCell>
    </root></mxGraphModel>"#
    );
    let mut session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = session.pages()[0].edges[0].id;
    let label = "قال \"أهلاً\" & 'hello'\n< 3";
    session.set_edge_label(0, id, label.into(), None).unwrap();
    let out = write_drawio(&session).unwrap();
    assert_eq!(out.matches(metadata).count(), 2);
    assert!(out.contains(r#"id="e&apos;&amp;&quot;""#));
    assert!(out.contains(r#"source="ع&amp;&lt;&quot;&#10;""#));
    let saved = DiagramSession::from_drawio(out.as_bytes()).unwrap();
    let page = &saved.pages()[0];
    let edge = &page.edges[0];
    assert_eq!(edge.label, label);
    assert_eq!(edge.from_node.map(|(node, _)| node), Some(page.nodes[0].id));
    assert_eq!(edge.font_family, "\"خط & <A>\"");
}
