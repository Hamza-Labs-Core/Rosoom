// SPDX-License-Identifier: MPL-2.0
//! Names and values of shapes, connectors, pages and files: read, changed,
//! undone, copied, saved, and shown in labels.
use rosoom_core::{
    Box2, Now, Shown,
    edit::{BadData, CellData, DataChange, DiagramSession, NodeKind, PoolText, RouteKind},
    write::{write_drawio, write_svg},
};

fn pairs(entries: &[(&str, &str)]) -> Vec<(String, String)> {
    let own = |(n, v): &(&str, &str)| (n.to_string(), v.to_string());
    entries.iter().map(own).collect()
}

fn data(fills: bool, entries: &[(&str, &str)]) -> CellData {
    CellData {
        fills,
        entries: pairs(entries),
    }
}

fn cell(id: u64, data: CellData) -> DataChange {
    DataChange {
        cell: Some((id, data)),
        ..Default::default()
    }
}

fn open(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

/// Two shapes with data and one without, a label on a connector, data on the
/// layer and the page, and parts that Rosoom does not know.
const FILE: &str = r#"<mxfile host="app.diagrams.net" vars="{&quot;year&quot;:2027,&quot;owner&quot;:&quot;File&quot;,&quot;gone&quot;:null}" theme="kept">
  <diagram name="One" id="p1"><mxGraphModel pageWidth="800" pageHeight="600"><root>
    <object id="0" label="" client="Acme"><mxCell/></object>
    <object id="1" label="Layer" zone="A"><mxCell parent="0"/></object>
    <object id="a" label="%serial% %zone% %client% %year%" placeholders="1" serial="SN-1" owner="منى" link="https://example.com" xmlns:x="urn:x" x:kept="yes"><mxCell style="rounded=0;custom=1;" vertex="1" parent="1"><mxGeometry x="40" y="20" width="200" height="50" as="geometry"/></mxCell><!-- kept --></object>
    <mxCell id="b" value="%owner% &amp;amp; Co" style="rounded=0;" vertex="1" parent="1"><mxGeometry x="40" y="120" width="200" height="50" as="geometry"/></mxCell><mxCell id="c" value="C" style="rounded=0;" vertex="1" parent="1"><mxGeometry x="40" y="220" width="200" height="50" as="geometry"/></mxCell>
    <object id="line" label="%speed%" placeholders="1" speed="1 Gb/s"><mxCell style="edgeStyle=none;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell></object>
    <object id="tag" label="%speed% %vlan%" placeholders="1" vlan="7"><mxCell style="edgeLabel;html=0;" vertex="1" connectable="0" parent="line"><mxGeometry x="0.5" relative="1" as="geometry"/></mxCell></object>
  </root></mxGraphModel></diagram>
</mxfile>
"#;

#[test]
fn a_file_shows_what_it_holds() {
    let s = open(FILE);
    let page = &s.pages()[0];
    let [a, b] = [0, 1].map(|i| page.nodes[i].id);
    let line = &page.edges[0];
    // Like the data window of draw.io, with the link.
    let held = data(
        true,
        &[
            ("serial", "SN-1"),
            ("owner", "منى"),
            ("link", "https://example.com"),
        ],
    );
    assert_eq!(s.cell_data(0, a), Some(held));
    assert_eq!(s.cell_data(0, b), Some(CellData::default()));
    assert_eq!(s.cell_data(0, u64::MAX), None);
    assert_eq!(
        s.cell_data(0, line.labels[0].id),
        Some(data(true, &[("vlan", "7")]))
    );
    assert_eq!(s.page_data(0), data(false, &[("client", "Acme")]));
    let file = pairs(&[("year", "2027"), ("owner", "File")]);
    assert_eq!(s.file_data(), Some(file));
    let shown = s.shown_page(0);
    assert_eq!(shown.nodes[0].label, "SN-1 A Acme 2027");
    assert_eq!(shown.nodes[1].label, "%owner% &amp; Co");
    assert_eq!(shown.edges[0].label, "1 Gb/s");
    assert_eq!(shown.edges[0].labels[0].text, "1 Gb/s 7");
    // Opening and saving changes nothing but the name of the program.
    let saved = write_drawio(&s).unwrap();
    let body = |xml: &str| xml[xml.find("<diagram").unwrap()..].to_owned();
    assert!(
        body(&saved).contains(
            FILE.split_once("<root>")
                .unwrap()
                .1
                .split_once("</root>")
                .unwrap()
                .0
        )
    );
}

#[test]
fn user_object_keeps_the_template_and_extensions_across_an_edit() {
    let source = FILE
        .replace("<object ", "<UserObject ")
        .replace("</object>", "</UserObject>")
        .replace("%serial%", "%الرقم%")
        .replace("serial=", "الرقم=");
    let mut session = open(&source);
    let id = session.pages()[0].nodes[0].id;
    let template = "%الرقم% %zone% %client% %year%";
    assert_eq!(session.shown_page(0).nodes[0].label, "SN-1 A Acme 2027");
    let changed = data(true, &[("الرقم", "٤٢"), ("الموقع", "عمّان")]);
    assert!(session.set_data(0, cell(id, changed.clone())).unwrap());
    let saved = write_drawio(&session).unwrap();
    assert!(saved.contains(r#"<UserObject id="a" label="%الرقم% %zone% %client% %year%""#));
    assert!(saved.contains(r#"x:kept="yes""#));
    let reopened = open(&saved);
    assert_eq!(reopened.cell_data(0, id), Some(changed));
    assert_eq!(reopened.pages()[0].nodes[0].label, template);
    assert_eq!(reopened.shown_page(0).nodes[0].label, "٤٢ A Acme 2027");
    assert!(session.undo());
    assert!(!session.is_dirty());
    assert!(session.redo());
    assert_eq!(write_drawio(&session).unwrap(), saved);
}

#[test]
fn data_errors_keep_the_name_for_the_editor_but_omit_it_from_logs() {
    let mut session = open(FILE);
    let id = session.pages()[0].nodes[0].id;
    let invalid = data(false, &[("private name", "private value")]);
    let error = session.set_data(0, cell(id, invalid)).unwrap_err();
    assert!(!format!("{error} {error:?}").contains("private"));
    let bad = error.downcast::<BadData>().unwrap();
    assert!(!format!("{bad:?}").contains("private"));
    assert_eq!(bad, BadData::Name("private name".into()));
    assert!(!session.is_dirty());
}

#[test]
fn a_change_touches_only_its_own_entry() {
    let mut s = open(FILE);
    let a = s.pages()[0].nodes[0].id;
    let new = data(
        true,
        &[
            ("serial", "SN-2 \"<&\nسطر"),
            ("link", "https://example.com"),
            ("رقم_الجهاز", "٤٢"),
        ],
    );
    assert!(s.set_data(0, cell(a, new.clone())).unwrap());
    assert!(!s.set_data(0, cell(a, new.clone())).unwrap());
    let saved = write_drawio(&s).unwrap();
    let start = r#"<object id="a" label="%serial% %zone% %client% %year%" placeholders="1" serial="SN-2 &quot;&lt;&amp;&#10;سطر" "#;
    let end = r#" link="https://example.com" رقم_الجهاز="٤٢" xmlns:x="urn:x" x:kept="yes"><mxCell style="rounded=0;custom=1;" vertex="1" parent="1">"#;
    assert!(saved.contains(start), "{saved}");
    assert!(saved.contains(end), "{saved}");
    assert!(saved.contains("<!-- kept -->") && !saved.contains("منى"));
    // Everything after it is as it was.
    let rest = FILE.split_once("<!-- kept -->").unwrap().1;
    let rest = rest.split_once("</root>").unwrap().0;
    assert!(saved.contains(rest), "{saved}");
    let again = open(&saved);
    assert_eq!(again.cell_data(0, a), Some(new));

    assert!(s.undo());
    assert!(!s.is_dirty());
    assert_eq!(s.shown_page(0).nodes[0].label, "SN-1 A Acme 2027");
    assert!(s.redo() && s.is_dirty());
    assert_eq!(write_drawio(&s).unwrap(), saved);
}

#[test]
fn a_shape_without_data_gets_some() {
    let mut s = open(FILE);
    let page = &s.pages()[0];
    let (b, c) = (page.nodes[1].id, page.nodes[2].id);
    s.set_data(0, cell(b, data(true, &[("rack", "٣")])))
        .unwrap();
    s.set_data(0, cell(c, data(false, &[("rack", "4")])))
        .unwrap();
    s.set_node_label(0, c, "New", None).unwrap();
    assert_eq!(s.shown_page(0).nodes[1].label, "File &amp; Co");
    let saved = write_drawio(&s).unwrap();
    // The label keeps how it was written, and both stand side by side.
    let first = r#"<object label="%owner% &amp;amp; Co" placeholders="1" rack="٣" id="b"><mxCell"#;
    assert!(saved.contains(first), "{saved}");
    assert!(
        saved.contains(r#"</mxCell></object><object label="New" rack="4" id="c"><mxCell"#),
        "{saved}"
    );
    let mut again = open(&saved);
    assert_eq!(again.cell_data(0, b), s.cell_data(0, b));
    assert_eq!(again.cell_data(0, c), s.cell_data(0, c));
    assert_eq!(again.pages()[0].nodes[2].label, "New");
    // The lines still know the shape, and a moved one keeps its data.
    assert_eq!(again.pages()[0].edges[0].to_node.map(|t| t.0), Some(b));
    again.set_data(0, cell(b, CellData::default())).unwrap();
    let cleared = write_drawio(&again).unwrap();
    assert!(!cleared.contains("rack=\"٣\""), "{cleared}");
    assert_eq!(open(&cleared).pages()[0].nodes[1].label, "%owner% &amp; Co");
}

#[test]
fn the_page_and_the_file_have_lists_too() {
    let mut s = open(FILE);
    let change = DataChange {
        cell: None,
        page: Some(data(false, &[("client", "شركة ألفا"), ("phase", "2")])),
        file: Some(pairs(&[("year", "2028"), ("project", "مشروع")])),
    };
    assert!(s.set_data(0, change).unwrap());
    assert_eq!(s.shown_page(0).nodes[0].label, "SN-1 A شركة ألفا 2028");
    let saved = write_drawio(&s).unwrap();
    let vars = r#"{"year":2028,"gone":null,"project":"مشروع"}"#.replace('"', "&quot;");
    assert!(
        saved.contains(&format!(r#"vars="{vars}" theme="kept""#)),
        "{saved}"
    );
    assert!(
        saved
            .contains(r#"<object id="0" label="" client="شركة ألفا" phase="2"><mxCell/></object>"#),
        "{saved}"
    );
    let again = open(&saved);
    assert_eq!(again.page_data(0), s.page_data(0));
    assert_eq!(again.file_data(), s.file_data());
    // Both were one step.
    assert!(s.undo() && !s.can_undo());
    assert_eq!(s.shown_page(0).nodes[0].label, "SN-1 A Acme 2027");
    assert!(
        write_drawio(&s)
            .unwrap()
            .contains(r#"&quot;year&quot;:2027"#)
    );
}

#[test]
fn a_new_drawing_holds_data() {
    let mut s = DiagramSession::new_blank(600., 400.).unwrap();
    let id = s
        .insert_node(
            0,
            0,
            NodeKind::Rectangle,
            Box2::new(40., 40., 160., 60.),
            "%owner% / %page% / %date%",
        )
        .unwrap();
    let shown = |name: &str| Shown {
        file_name: Some(name.into()),
        now: Some(|| Now {
            date: "2027-01-02".into(),
            time: "10:30".into(),
            both: "2027-01-02 10:30".into(),
        }),
    };
    // No label shows the name yet, so nothing needs to be drawn again.
    assert!(!s.show_as(shown("plan.drawio")));
    let change = DataChange {
        cell: Some((id, data(true, &[("owner", "سارة")]))),
        page: Some(data(false, &[("client", "Acme")])),
        file: Some(pairs(&[("project", "X")])),
    };
    s.set_data(0, change).unwrap();
    assert_eq!(s.shown_page(0).nodes[0].label, "سارة / Page 1 / 2027-01-02");
    assert!(write_svg(&s, 0).unwrap().contains("سارة"));
    let label = "%filename% %time% %timestamp% %id% %project% %client%";
    s.set_node_label(0, id, label, None).unwrap();
    // It has no number before it is saved.
    assert_eq!(
        s.shown_page(0).nodes[0].label,
        "plan.drawio 10:30 2027-01-02 10:30 %id% X Acme"
    );
    assert!(!s.show_as(shown("plan.drawio")));
    assert!(s.show_as(shown("new.drawio")));
    assert!(s.shown_page(0).nodes[0].label.starts_with("new.drawio "));
    let saved = write_drawio(&s).unwrap();
    let again = open(&saved);
    let node = &again.pages()[0].nodes[0];
    assert_eq!(node.label, label);
    assert_eq!(again.cell_data(0, node.id), s.cell_data(0, id));
    assert_eq!(again.page_data(0), s.page_data(0));
    assert_eq!(again.file_data(), s.file_data());
    // Nobody said the name and the time here.
    assert!(
        again.shown_page(0).nodes[0]
            .label
            .starts_with("%filename% %time%")
    );
}

#[test]
fn copies_keep_their_data() {
    let mut s = open(FILE);
    let page = &s.pages()[0];
    let ids: Vec<u64> = page.nodes.iter().map(|n| n.id).collect();
    let text = page.clipboard_xml(&ids[..2], []).unwrap();
    // The values of the page stay with it.
    assert!(text.contains("SN-1") && !text.contains("Acme"), "{text}");
    let copied = open(&text);
    let new = s.paste_page(0, 0, &copied.pages()[0], 300., 0.).unwrap();
    assert_eq!(s.cell_data(0, new[0]), s.cell_data(0, ids[0]));
    let saved = write_drawio(&s).unwrap();
    let again = open(&saved);
    let page = &again.pages()[0];
    assert_eq!(page.nodes.len(), 5);
    let twins = page.nodes.iter().filter(|n| {
        let held = again.cell_data(0, n.id).unwrap();
        held.entries.contains(&("serial".into(), "SN-1".into()))
    });
    assert_eq!(twins.count(), 2);
    assert_eq!(page.edges.len(), 2);
    assert_eq!(again.shown_page(0).edges[1].labels[0].text, "1 Gb/s 7");
}

#[test]
fn a_group_and_its_shapes_pass_values_on() {
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
      <object id="g" label="" site="Riyadh"><mxCell style="group;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="300" height="200" as="geometry"/></mxCell></object>
      <object id="bare" label="" floor="3"><mxCell style="group;" vertex="1" parent="g"><mxGeometry x="0" y="0" as="geometry"/></mxCell></object>
      <object id="s" label="%site% %floor% %id%" placeholders="1"><mxCell vertex="1" parent="bare"><mxGeometry x="10" y="10" width="80" height="40" as="geometry"/></mxCell></object>
    </root></mxGraphModel>"#;
    let mut s = open(xml);
    // The group without a size of its own is a group too.
    assert_eq!(s.pages()[0].nodes.len(), 3);
    assert_eq!(s.shown_page(0).nodes[2].label, "Riyadh 3 s");
    let group = s.pages()[0].nodes[0].id;
    s.set_data(0, cell(group, data(false, &[("site", "جدة")])))
        .unwrap();
    assert_eq!(s.shown_page(0).nodes[2].label, "جدة 3 s");
    // Out of the group, its values are out of reach.
    s.ungroup_selection(0, &[group]).unwrap();
    assert_eq!(s.shown_page(0).nodes[1].label, "%site% 3 s");
    let bare = s.pages()[0].nodes[0].id;
    s.ungroup_selection(0, &[bare]).unwrap();
    assert_eq!(s.shown_page(0).nodes[0].label, "%site% %floor% s");
}

#[test]
fn a_list_that_no_file_can_hold_changes_nothing() {
    let mut s = open(FILE);
    let a = s.pages()[0].nodes[0].id;
    let mut why = |entries: &[(&str, &str)]| {
        let error = s.set_data(0, cell(a, data(true, entries))).unwrap_err();
        error.downcast::<BadData>().unwrap()
    };
    assert_eq!(why(&[("two words", "")]), BadData::Name("two words".into()));
    assert_eq!(why(&[("", "x")]), BadData::Name("".into()));
    assert_eq!(why(&[("label", "x")]), BadData::Reserved("label".into()));
    assert_eq!(why(&[("a", ""), ("a", "")]), BadData::Twice("a".into()));
    assert_eq!(why(&[("a", "\u{1}")]), BadData::Value("a".into()));
    assert!(!s.is_dirty() && !s.can_undo());

    // Values that cannot be read are not written over.
    let mut s = open(&FILE.replacen("vars=\"{", "vars=\"[", 1));
    assert_eq!(s.file_data(), None);
    let change = DataChange {
        file: Some(pairs(&[("a", "b")])),
        ..Default::default()
    };
    let error = s.set_data(0, change).unwrap_err();
    assert_eq!(error.downcast::<BadData>().unwrap(), BadData::Unreadable);
    assert!(write_drawio(&s).unwrap().contains("vars=\"[&quot;year"));
}

#[test]
fn data_is_pasted_on_several_cells_as_one_step() {
    let mut s = open(FILE);
    let page = &s.pages()[0];
    let [a, b, c] = [0, 1, 2].map(|i| page.nodes[i].id);
    let (line, tag) = (page.edges[0].id, page.edges[0].labels[0].id);
    let old = [a, b, c, line, tag].map(|id| s.cell_data(0, id).unwrap());
    let copied = pairs(&[("owner", "Sara"), ("rack", "4")]);
    assert!(s.paste_data(0, &[a, b, c, line, tag], &copied).unwrap());

    // Its own names stay, and so does what the label shows.
    let mut first = old[0].clone();
    first.entries[1].1 = "Sara".into();
    first.entries.push(("rack".into(), "4".into()));
    assert_eq!(s.cell_data(0, a), Some(first));
    for id in [b, c] {
        assert_eq!(
            s.cell_data(0, id).unwrap(),
            data(false, &[("owner", "Sara"), ("rack", "4")])
        );
    }
    let speed = [("speed", "1 Gb/s"), ("owner", "Sara"), ("rack", "4")];
    assert_eq!(s.cell_data(0, line), Some(data(true, &speed)));
    let again = open(&write_drawio(&s).unwrap());
    for id in [a, b, c, line, tag] {
        assert_eq!(again.cell_data(0, id), s.cell_data(0, id));
    }

    // The same once more is no step, and one step back takes all of it.
    assert!(!s.paste_data(0, &[a, b, c], &copied).unwrap());
    s.undo();
    assert_eq!(
        [a, b, c, line, tag].map(|id| s.cell_data(0, id).unwrap()),
        old
    );
    assert!(!s.can_undo());

    // When one of them cannot hold it, none changes.
    let bad = pairs(&[("rack", "4"), ("two words", "x")]);
    assert!(s.paste_data(0, &[b, c], &bad).is_err());
    assert_eq!(s.cell_data(0, b).unwrap(), old[1]);
    assert!(!s.can_undo());
}

#[test]
fn cells_are_found_by_their_label_and_their_data() {
    let second = r#"<diagram name="Two" id="p2"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
      <object id="d" label="Router" owner="منى" serial="SN-9"><mxCell vertex="1" parent="1"><mxGeometry x="0" y="0" width="80" height="40" as="geometry"/></mxCell></object>
      <object id="e" label="Router" serial="SN-9"><mxCell vertex="1" visible="0" parent="1"><mxGeometry x="0" y="90" width="80" height="40" as="geometry"/></mxCell></object>
    </root></mxGraphModel></diagram>
</mxfile>"#;
    let s = open(&FILE.replace("</mxfile>", second));
    let fold = |text: &str| text.to_lowercase();
    let find = |query: &str, from: usize| s.find(query, from, 100, &fold);
    let page = &s.pages()[0];
    let (a, line) = (page.nodes[0].id, &page.edges[0]);

    // In the data, with what it is, and on every page from this one on.
    let found = find("OWNER منى", 0);
    let entry = |n: &str, v: &str| Some((n.to_owned(), v.to_owned()));
    assert_eq!(found.len(), 2);
    assert_eq!((found[0].page, found[0].id, found[0].line), (0, a, None));
    // The label as it is shown, not as it is written.
    assert_eq!(found[0].label, "SN-1 A Acme 2027");
    assert_eq!(found[0].entry, entry("owner", "منى"));
    assert_eq!((found[1].page, found[1].label.as_str()), (1, "Router"));
    assert_eq!(find("منى", 1)[0].page, 1);

    // One word in the label and one in the data. The hidden one is left out.
    let found = find("router sn-9", 0);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].entry, entry("serial", "SN-9"));
    // All words in the label.
    assert_eq!(find("acme sn-1", 0)[0].entry, None);

    // The connector, and its label.
    let found = find("gb/s", 0);
    let ids: Vec<_> = found.iter().map(|f| (f.id, f.line)).collect();
    assert_eq!(
        ids,
        [(line.id, Some(line.id)), (line.labels[0].id, Some(line.id))]
    );
    assert_eq!(find("vlan: 7", 0)[0].id, line.labels[0].id);

    for nothing in ["", "  ", "owner nobody"] {
        assert!(find(nothing, 0).is_empty(), "{nothing}");
    }
    assert_eq!(s.find("s", 0, 2, &fold).len(), 2);
}

#[test]
fn a_new_empty_shape_holds_no_data() {
    let mut s = open(FILE);
    let a = s.pages()[0].nodes[0].id;
    let next = s.pages()[0].next_to(a, (1., 0.), false).unwrap();
    let (_, new) = s.add_next(0, a, next, RouteKind::Straight).unwrap();
    assert_ne!(new, a);
    assert_eq!(s.cell_data(0, new), Some(CellData::default()));
    let saved = write_drawio(&s).unwrap();
    assert_eq!(saved.matches("SN-1").count(), 1);
    assert_eq!(saved.matches("https://example.com").count(), 1);

    // Words that stay still show the name of the page.
    let text = FILE
        .replacen("%serial% %zone%", "%serial% %page%", 1)
        .replacen("rounded=0;custom=1;", "text;html=0;", 1);
    let mut s = open(&text);
    let next = s.pages()[0].next_to(a, (1., 0.), false).unwrap();
    let (_, new) = s.add_next(0, a, next, RouteKind::Straight).unwrap();
    assert_eq!(s.cell_data(0, new), Some(data(true, &[])));
    let shown = s.shown_page(0);
    let new = shown.nodes.iter().find(|n| n.id == new).unwrap();
    assert_eq!(new.label, "%serial% One Acme 2027");
}

#[test]
fn a_new_row_and_a_new_lane_hold_no_data() {
    let list = open(
        r#"<mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="t" value="T" style="swimlane;childLayout=stackLayout;horizontal=1;startSize=26;horizontalStack=0;resizeParent=1;resizeParentMax=0;resizeLast=0;collapsible=1;marginBottom=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="52" as="geometry"/></mxCell>
        <object id="r" label="+ name" serial="SN-1" link="https://example.com"><mxCell style="text;strokeColor=none;fillColor=none;align=left;verticalAlign=top;spacingLeft=4;spacingRight=4;overflow=hidden;rotatable=0;points=[[0,0.5],[1,0.5]];portConstraint=eastwest;" vertex="1" parent="t"><mxGeometry y="26" width="160" height="26" as="geometry"/></mxCell></object>
        </root></mxGraphModel>"#,
    );
    let row = list.pages()[0].nodes[1].id;
    let mut pool = DiagramSession::new_blank(1200., 900.).unwrap();
    let text = PoolText {
        title: "Order",
        lanes: &["Sales", "Stock"],
        down: false,
        rtl: false,
    };
    let id = pool.insert_pool(0, 0, (100., 80.), &text).unwrap();
    let first_lane = pool.pages()[0].pool_lanes(id)[0];
    let held = data(
        false,
        &[("serial", "SN-1"), ("link", "https://example.com")],
    );
    pool.set_data(0, cell(first_lane, held)).unwrap();
    for (mut s, first, lane) in [(list, row, false), (pool, first_lane, true)] {
        let new = if lane {
            s.add_lane(0, first, true, "New").unwrap()
        } else {
            s.add_table_row(0, first, true, false).unwrap()
        };
        assert_eq!(s.cell_data(0, new), Some(CellData::default()));
        assert_eq!(s.cell_data(0, first).unwrap().entries.len(), 2);
        assert_eq!(write_drawio(&s).unwrap().matches("SN-1").count(), 1);
        if !lane {
            let copy = s.add_table_row(0, first, true, true).unwrap();
            assert_eq!(s.cell_data(0, copy), s.cell_data(0, first));
        }
    }
}

#[test]
fn quotes_in_a_label_and_renamed_entries_are_saved() {
    let quoted = FILE.replacen(
        r#"id="c" value="C""#,
        r#"id="c" value='say "hi" &amp;amp; it&apos;s'"#,
        1,
    );
    let mut s = open(&quoted);
    let [a, c] = [0, 2].map(|i| s.pages()[0].nodes[i].id);
    let label = s.pages()[0].nodes[2].label.clone();
    s.set_data(0, cell(c, data(false, &[("rack", "4")])))
        .unwrap();
    // A new name keeps the place of the old one, and one can come first.
    let new = [
        ("floor", "2"),
        ("number", "SN-1"),
        ("owner", "منى"),
        ("link", "https://example.com"),
        ("room", "7"),
    ];
    s.set_data(0, cell(a, data(true, &new))).unwrap();
    let again = open(&write_drawio(&s).unwrap());
    assert_eq!(again.pages()[0].nodes[2].label, label);
    assert_eq!(again.cell_data(0, c), Some(data(false, &[("rack", "4")])));
    assert_eq!(again.cell_data(0, a), Some(data(true, &new)));
}

#[test]
fn names_of_the_file_can_have_spaces() {
    let mut s = open(FILE);
    let file = pairs(&[("year", "2027"), ("project name", "ألفا \"1\"")]);
    let change = DataChange {
        file: Some(file.clone()),
        ..Default::default()
    };
    assert!(s.set_data(0, change).unwrap());
    let again = open(&write_drawio(&s).unwrap());
    assert_eq!(again.file_data(), Some(file));
}

#[test]
fn data_that_would_make_the_file_too_large_is_refused() {
    let mut s = open(FILE);
    let c = s.pages()[0].nodes[2].id;
    // Each legal 16 KiB value becomes 80 KiB of &amp; in the saved XML.
    // 205 entries cross 16 MiB without hitting the 1,000-entry limit.
    let long = "&".repeat(16 * 1024);
    let many = |count: usize| CellData {
        fills: false,
        entries: (0..count)
            .map(|i| (format!("n{i}"), long.clone()))
            .collect(),
    };
    let error = s.set_data(0, cell(c, many(205))).unwrap_err();
    assert_eq!(error.downcast::<BadData>().unwrap(), BadData::TooLarge);
    assert_eq!(s.cell_data(0, c), Some(CellData::default()));
    assert!(!s.is_dirty() && !s.can_undo());
    assert!(s.set_data(0, cell(c, many(100))).unwrap());
    write_drawio(&s).unwrap();
}

/// draw.io opens this file in CI, and shows what is only in the data.
#[test]
fn a_file_for_drawio_has_new_data() {
    let mut s = open(FILE);
    let [a, _, c] = [0, 1, 2].map(|i| s.pages()[0].nodes[i].id);
    let new = [("serial", "SN-2048"), ("owner", "منى"), ("room", "R12")];
    let change = DataChange {
        cell: Some((a, data(true, &new))),
        page: Some(data(false, &[("client", "Acme9")])),
        file: Some(pairs(&[("year", "2031"), ("project name", "ألفا")])),
    };
    s.set_data(0, change).unwrap();
    // This one had no data.
    s.set_node_label(0, c, "%rack%", None).unwrap();
    s.set_data(0, cell(c, data(true, &[("rack", "Rack77")])))
        .unwrap();
    let xml = write_drawio(&s).unwrap();
    let shown = open(&xml).shown_page(0).into_owned();
    assert_eq!(shown.nodes[0].label, "SN-2048 A Acme9 2031");
    assert_eq!(shown.nodes[2].label, "Rack77");
    if let Some(path) = std::env::var_os("ROSOOM_DATA_FILE") {
        std::fs::write(path, xml).unwrap();
    }
}

/// Every edit draws the page again, so its values must not be what one waits for.
#[test]
fn two_thousand_labels_with_values_are_quick() {
    let page = |fills: u8| {
        let mut xml = String::from(
            r#"<mxfile vars="{&quot;year&quot;:2027}"><diagram id="p"><mxGraphModel pageWidth="4000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#,
        );
        for i in 0..2000 {
            let (x, y) = (i % 50 * 75, i / 50 * 50);
            xml.push_str(&format!(
                r#"<object id="v{i}" label="%serial% %year%" placeholders="{fills}" serial="SN-{i}"><mxCell style="html=0;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="64" height="36" as="geometry"/></mxCell></object>"#
            ));
        }
        open(&(xml + "</root></mxGraphModel></diagram></mxfile>"))
    };
    let time = |s: &DiagramSession| {
        let once = || {
            let start = std::time::Instant::now();
            std::hint::black_box(s.shown_page(0).lower().unwrap());
            start.elapsed()
        };
        (0..5).map(|_| once()).min().unwrap()
    };
    let (plain, filled) = (page(0), page(1));
    assert_eq!(filled.shown_page(0).nodes[1999].label, "SN-1999 2027");
    let (without, with) = (time(&plain), time(&filled));
    println!("2,000 shapes: {without:?} without values, {with:?} with values");
    // Far from the usual time, so that a busy computer does not fail it.
    let most = without * 4 + std::time::Duration::from_millis(100);
    assert!(with < most, "{with:?}, but {without:?} without values");
}

#[test]
fn a_compressed_page_saves_its_new_values() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::io::Write;
    let start = FILE.find("<mxGraphModel").unwrap();
    let end = FILE.find("</diagram>").unwrap();
    let model: String = FILE[start..end]
        .bytes()
        .map(|b| format!("%{b:02X}"))
        .collect();
    let mut deflate =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    deflate.write_all(model.as_bytes()).unwrap();
    let packed = STANDARD.encode(deflate.finish().unwrap());
    let mut s = open(&format!("{}{packed}{}", &FILE[..start], &FILE[end..]));
    assert!(write_drawio(&s).unwrap().contains(&packed));
    let c = s.pages()[0].nodes[2].id;
    s.set_data(0, cell(c, data(false, &[("rack", "4")])))
        .unwrap();
    let again = open(&write_drawio(&s).unwrap());
    assert_eq!(again.cell_data(0, c), Some(data(false, &[("rack", "4")])));
}

#[test]
fn threads_follow_their_target_through_history_and_drawio() {
    use rosoom_core::edit::comments::Action::*;
    let mut s = open(FILE);
    let id = s.pages()[0].nodes[0].id;
    let old = s.cell_data(0, id).unwrap();
    let msg = |text: &str| {
        (
            "سارة".to_owned(),
            "2026-12-26T08:00:00Z".to_owned(),
            text.to_owned(),
        )
    };
    let shape = Some(id);
    s.comment(0, None, Add(msg("page"))).unwrap();
    s.comment(0, shape, Add(msg("متى؟"))).unwrap();
    s.comment(0, shape, Reply(0, msg("soon"))).unwrap();
    s.comment(0, shape, Edit(0, 1, "<غدًا> & \"yes\"\nline".into()))
        .unwrap();
    assert_eq!(s.pages()[0].nodes[0].open_comments(), 1);
    s.comment(0, shape, Toggle(0)).unwrap();
    assert_eq!(s.pages()[0].nodes[0].open_comments(), 0);
    assert!(s.undo());
    assert_eq!(s.pages()[0].nodes[0].open_comments(), 1);
    assert!(s.redo());
    let xml = write_drawio(&s).unwrap();
    let mut saved = open(&xml);
    let saved_id = saved.pages()[0].nodes[0].id;
    let target = Some(saved_id);
    assert_eq!(
        saved.comments(0, None).unwrap(),
        vec![(false, vec![msg("page")])]
    );
    assert_eq!(
        saved.comments(0, target).unwrap(),
        vec![(true, vec![msg("متى؟"), msg("<غدًا> & \"yes\"\nline")])]
    );
    saved.comment(0, target, Reply(0, msg("new"))).unwrap();
    assert_eq!(saved.pages()[0].nodes[0].open_comments(), 1);
    saved.comment(0, target, Delete(0, 1)).unwrap();
    assert_eq!(saved.comments(0, target).unwrap()[0].1.len(), 2);
    saved.comment(0, target, Delete(0, 0)).unwrap();
    assert_eq!(saved.cell_data(0, saved_id).unwrap(), old);
    assert!(saved.undo());
    assert_eq!(saved.comments(0, target).unwrap()[0].1.len(), 2);
    assert!(saved.redo());
    assert!(saved.comments(0, target).unwrap().is_empty());
}

#[test]
fn comments_preserve_foreign_notes_and_reject_invalid_changes_atomically() {
    use rosoom_core::edit::comments::Action::*;
    let mut s = open(FILE);
    let id = s.pages()[0].nodes[0].id;
    let msg = |body: &str| ("private".into(), "time".into(), body.into());
    let mut d = data(
        false,
        &[
            ("note", "external"),
            ("comment", "kept"),
            ("rosoomCommentsV1", "private invalid"),
        ],
    );
    s.set_data(0, cell(id, d.clone())).unwrap();
    let rev = s.revision();
    let err = s.comment(0, Some(id), Add(msg("secret"))).unwrap_err();
    assert!(!format!("{err:?}").contains("private"));
    assert_eq!(s.revision(), rev);
    assert_eq!(s.cell_data(0, id).unwrap(), d);
    d.entries.pop();
    s.set_data(0, cell(id, d.clone())).unwrap();
    let rev = s.revision();
    for bad in [
        Add(msg(" ")),
        Add(msg(&"x".repeat(17000))),
        Delete(0, 0),
        Edit(3, 0, "other".into()),
        Toggle(0),
        Reply(1, msg("no")),
    ] {
        assert!(s.comment(0, Some(id), bad).is_err());
        assert_eq!(s.revision(), rev);
    }
    s.comment(0, Some(id), Add(msg("ok"))).unwrap();
    s.comment(0, Some(id), Delete(0, 0)).unwrap();
    assert_eq!(s.cell_data(0, id).unwrap(), d);
}
