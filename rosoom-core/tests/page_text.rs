// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    edit::{DiagramSession, LabelQuery},
    write::write_drawio,
};

fn sample() -> DiagramSession {
    DiagramSession::from_drawio(r#"<mxfile><diagram id="first" name="One"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<object id="a" label="Cat cat" link="data:page/id,second"><mxCell vertex="1" parent="1"><mxGeometry width="100" height="40" as="geometry"/></mxCell></object>
<mxCell id="b" value="قَلَمٌ" vertex="1" parent="1"><mxGeometry x="200" width="100" height="40" as="geometry"/></mxCell>
<mxCell id="c" value="cat" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel></diagram><diagram id="second" name="Two"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="d" value="&lt;b&gt;cat&lt;/b&gt;" style="html=1;" vertex="1" parent="1"><mxGeometry width="100" height="40" as="geometry"/></mxCell>
<mxCell id="e" value="cat" style="locked=1;" vertex="1" parent="1"><mxGeometry x="100" width="100" height="40" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>"#.as_bytes()).unwrap()
}

#[test]
fn pages_keep_targets_and_order() {
    let mut s = sample();
    assert!(s.rename_page(1, "  ").is_err());
    s.rename_page(1, " Destination ").unwrap();
    assert!(s.undo());
    assert_eq!(s.pages()[1].name, "Two");
    assert!(s.redo());
    s.copy_page(0, "Copy").unwrap();
    let p = &s.pages()[1];
    assert_ne!(p.diagram_id(), s.pages()[0].diagram_id());
    assert_ne!(p.nodes[0].id, s.pages()[0].nodes[0].id);
    assert_eq!(p.edges[0].from_node.unwrap().0, p.nodes[0].id);
    assert_eq!(p.edges[0].to_node.unwrap().0, p.nodes[1].id);
    assert!(s.undo());
    assert_eq!(s.pages().len(), 2);
    assert!(s.redo());
    s.move_page(2, 0).unwrap();
    assert!(s.undo());
    assert!(s.redo());
    let xml = write_drawio(&s).unwrap();
    let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(
        s.pages()
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["Destination", "One", "Copy"]
    );
    assert_eq!(s.pages()[0].diagram_id(), Some("second"));
    assert_eq!(s.pages()[1].links()[0].1, "data:page/id,second");
}

#[test]
fn one_step_across_pages() {
    let mut s = sample();
    let mut q = LabelQuery::default();
    assert_eq!(s.label_hits("cat", q).len(), 5);
    q.match_case = true;
    assert_eq!(s.label_hits("cat", q).len(), 4);
    q.page = Some(0);
    q.whole_word = true;
    assert!(s.label_hits("ca", q).is_empty());
    assert_eq!(s.label_hits("قلم", q).len(), 1);
    q.exact_marks = true;
    assert!(s.label_hits("قلم", q).is_empty());
    q = LabelQuery::default();
    let report = s.replace_labels("cat", "dog", q, None).unwrap();
    assert_eq!((report.changed, report.skipped), (4, 1));
    assert!(
        s.pages()[1].nodes[0]
            .html_label
            .as_deref()
            .unwrap()
            .contains("dog")
    );
    assert!(!s.lost_label_formatting());
    assert!(s.undo());
    assert_eq!(s.label_hits("cat", q).len(), 5);
    assert!(s.redo());
    assert_eq!(s.label_hits("dog", q).len(), 4);
    s.replace_labels("dog", "fox", q, Some(1)).unwrap();
    assert_eq!(s.pages()[0].nodes[0].label, "dog fox");
    s.replace_labels("قلم", "حبر", q, None).unwrap();
    assert_eq!(s.pages()[0].nodes[1].label, "حبر");
}

#[test]
fn containers_extra_captions_and_layer_locks() {
    use rosoom_core::edit::{Place, PoolText, TableText};
    let mut s = sample();
    let edge = s.pages()[0].edges[0].id;
    s.add_label(0, edge, Place::default(), "Review").unwrap();
    s.insert_pool(
        0,
        0,
        (0., 180.),
        &PoolText {
            title: "Review",
            lanes: &["Review", "Other"],
            down: true,
            rtl: false,
        },
    )
    .unwrap();
    s.insert_table(
        1,
        0,
        (400., 200.),
        &TableText {
            title: "Team",
            rows: &[["1", "Review", "Text"]],
            rtl: false,
        },
    )
    .unwrap();
    let q = LabelQuery::default();
    assert_eq!(s.label_hits("Review", q).len(), 4);
    let mut layer = s.pages()[0].layers[0].clone();
    layer.locked = true;
    s.change_layer(0, 0, layer).unwrap();
    let r = s.replace_labels("Review", "Done", q, None).unwrap();
    assert_eq!((r.changed, r.skipped), (1, 3));
    assert!(s.undo());
    assert!(s.undo());
    let r = s.replace_labels("Review", "Done", q, None).unwrap();
    assert_eq!(r.changed, 4);
    s.copy_page(0, "Team copy").unwrap();
    let p = &s.pages()[1];
    assert_ne!(p.edges[0].labels[0].id, s.pages()[0].edges[0].labels[0].id);
    assert!(
        p.nodes
            .iter()
            .filter_map(|n| n.group_id)
            .all(|id| p.nodes.iter().any(|n| n.id == id))
    );
}
