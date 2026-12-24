// SPDX-License-Identifier: MPL-2.0
//! Names and values of shapes, connectors, pages and files: read, changed,
//! undone, copied, saved, and shown in labels.
use rosoom_core::{
    Box2, Now, Shown,
    edit::{BadData, CellData, DataChange, DiagramSession, NodeKind},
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
    let end = r#" link="https://example.com" xmlns:x="urn:x" x:kept="yes" رقم_الجهاز="٤٢"><mxCell style="rounded=0;custom=1;" vertex="1" parent="1">"#;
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
    s.show_as(Shown {
        file_name: Some("plan.drawio".into()),
        now: Some(|| Now {
            date: "2027-01-02".into(),
            time: "10:30".into(),
            both: "2027-01-02 10:30".into(),
        }),
    });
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
    assert_eq!(s.shown_page(0).nodes[1].label, "Riyadh 3 s");
    let group = s.pages()[0].nodes[0].id;
    s.set_data(0, cell(group, data(false, &[("site", "جدة")])))
        .unwrap();
    assert_eq!(s.shown_page(0).nodes[1].label, "جدة 3 s");
    // Out of the group, its values are out of reach.
    s.ungroup_selection(0, &[group]).unwrap();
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
