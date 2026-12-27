// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{edit::DiagramSession, write::write_drawio};

const FILE: &str = r#"<mxfile><diagram id="p" name="Plan"><mxGraphModel pageWidth="800" pageHeight="600"><root>
<mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Details" parent="0"/>
<UserObject id="a" tags="old" label="A" note='keep&#x20;this' link="javascript:alert(1)"><mxCell vertex="1" parent="1"><mxGeometry x="20" y="20" width="100" height="50" as="geometry"/></mxCell></UserObject>
<mxCell id="b" vertex="1" value="B" parent="2"><mxGeometry x="300" y="20" width="100" height="50" as="geometry"/></mxCell>
<object id="c" label="Edge" tooltip="&lt;/script&gt;&lt;script&gt;alert(1)&lt;/script&gt;"><mxCell edge="1" source="a" target="b" parent="2"><mxGeometry relative="1" as="geometry"/></mxCell></object>
</root></mxGraphModel></diagram></mxfile>"#;

#[test]
fn tags_across_layers_and_connectors() {
    let mut s = DiagramSession::from_drawio(FILE.as_bytes()).unwrap();
    let ids: Vec<_> = s.pages()[0].tagged_cells().map(|(id, _)| id).collect();
    assert_eq!(ids.len(), 3);
    s.record_tag_selection(0, vec![], ids.clone());
    assert_eq!(s.pending_tag_selection(false), Some((0, vec![])));
    assert!(s.undo());
    assert_eq!(s.pending_tag_selection(true), Some((0, ids.clone())));
    assert!(s.redo());
    assert!(s.assign_tag(0, &ids, "فريق", true).unwrap());
    assert!(!s.assign_tag(0, &ids, "فريق", true).unwrap());
    assert!(s.assign_tag(0, &ids, "two words", true).is_err());
    assert!(s.undo());
    assert_eq!(s.pages()[0].nodes[0].tags(), "old");
    assert!(s.redo());
    let xml = write_drawio(&s).unwrap();
    assert!(xml.contains("note='keep&#x20;this'"));
    assert!(xml.contains("tags=\"old فريق\""));
    let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert!(
        reopened.pages()[0]
            .tagged_cells()
            .all(|(_, tags)| tags.contains("فريق"))
    );
    s.filter_tag(0, "فريق", true).unwrap();
    assert_eq!(s.pages()[0].visible_nodes().count(), 0);
    assert_eq!(s.pages()[0].visible_edges().count(), 0);
    assert_eq!(write_drawio(&s).unwrap(), xml);
    assert!(s.undo());
    assert_eq!(s.pages()[0].visible_nodes().count(), 2);
    assert!(s.redo());
    s.filter_tag(0, "old", true).unwrap();
    s.filter_tag(0, "فريق", false).unwrap();
    assert_eq!(s.pages()[0].visible_nodes().count(), 1);
    s.assign_tag(0, &ids, "فريق", false).unwrap();
    assert_eq!(s.pages()[0].nodes[0].tags(), "old");
    assert_eq!(s.pages()[0].edges[0].tags(), "");
}

#[test]
fn offline_html_round_trip() {
    let mut s = DiagramSession::from_drawio(FILE.as_bytes()).unwrap();
    s.add_page("صفحة </script>", 640., 480.).unwrap();
    let html = rosoom_render::interactive_html(&s, true).unwrap();
    assert!(html.contains("lang=\"ar\""));
    assert!(html.contains("default-src 'none'"));
    assert_eq!(html.matches("<script>").count(), 1);
    assert_eq!(html.matches("</script>").count(), 1);
    assert_eq!(html.matches("<div hidden data-page=").count(), 2);
    assert!(!html.contains("<script src="));
    let reopened = DiagramSession::from_drawio(html.as_bytes()).unwrap();
    assert_eq!(reopened.pages().len(), 2);
    assert_eq!(reopened.pages()[0].nodes[0].tags(), "old");
    assert_eq!(reopened.pages()[1].name, "صفحة </script>");
    assert!(
        write_drawio(&reopened)
            .unwrap()
            .contains("note='keep&#x20;this'")
    );
    assert_eq!(rosoom_core::parse(html.as_bytes()).unwrap().pages.len(), 2);
}
