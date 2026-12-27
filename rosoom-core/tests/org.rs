// SPDX-License-Identifier: MPL-2.0
use rosoom_core::{
    edit::{DiagramSession, NodeKind},
    photo::Photo,
    write::write_drawio,
};

#[test]
fn chart_round_trip_team_move_and_refresh() {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    let csv = "name,title,manager,photo,assistant,shape,page,hide\nسارة,مديرة,,s.png,,,HQ,\nAli,\"Sales, West\",سارة,,yes,ellipse,HQ,\nBob,,Ali,,,,West,yes\nHidden,,Bob,,,,West,";
    let i = s
        .org_chart(0, csv.as_bytes(), false, true, false, |file| {
            assert_eq!(file, "s.png");
            Photo::from_rgba(2, 2, vec![255; 16])
        })
        .unwrap();
    assert_eq!(i, 1);
    assert_eq!(s.pages().len(), 3);
    assert_eq!(s.pages()[2].nodes.len(), 1);
    let xml = write_drawio(&s).unwrap();
    assert!(xml.contains("data:image/png"));
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let page = &s.pages()[i];
    let boss = page
        .nodes
        .iter()
        .find(|n| n.label.contains("سارة"))
        .unwrap();
    let aide = page
        .nodes
        .iter()
        .find(|n| n.label.contains("Sales, West"))
        .unwrap();
    assert_eq!(aide.kind, NodeKind::Ellipse);
    assert!(aide.description().contains("سارة"));
    assert!(boss.bounds.x > aide.bounds.x);
    assert_eq!(page.edges.len(), 1);
    assert!(
        s.cell_data(i, aide.id)
            .unwrap()
            .entries
            .contains(&("manager".into(), "سارة".into()))
    );
    let team = page.org_team(boss.id).unwrap();
    assert_eq!(team.len(), 2);
    let positions: Vec<_> = page.nodes.iter().map(|n| n.bounds.x).collect();
    s.move_selection(i, &team, 12., 0.).unwrap();
    for (node, x) in s.pages()[i].nodes.iter().zip(positions) {
        assert_eq!(node.bounds.x, x + 12.);
    }
    s.org_chart(
        2,
        b"name,manager\nNew,",
        false,
        false,
        true,
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(s.pages().len(), 2);
    assert_eq!(s.pages()[1].nodes[0].label, "New");
    assert!(s.undo());
    assert_eq!(s.pages().len(), 3);
    assert!(s.redo());
    assert_eq!(s.pages().len(), 2);
}

#[test]
fn rejects_bad_lists_atomically() {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    for list in [
        "name,manager\na,b\nb,a",
        "name,manager\na,missing",
        "name,manager\na,\na,",
        "name,manager,photo\na,,../private.png",
        "name,manager\n,",
        "name,manager\na,a",
        "name,name\na,b",
    ] {
        assert!(
            s.org_chart(0, list.as_bytes(), false, false, false, |_| panic!())
                .is_err()
        );
        assert_eq!(s.pages().len(), 1);
        assert!(!s.undo());
    }
}

#[test]
fn two_hundred_people_in_arabic() {
    let mut list = String::from("\u{feff}الاسم,المدير\nرئيس,\n");
    for i in 1..200 {
        list.push_str(&format!("عضو {i},رئيس\n"));
    }
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    s.org_chart(0, list.as_bytes(), false, true, false, |_| unreachable!())
        .unwrap();
    let p = &s.pages()[1];
    assert_eq!(p.edges.len(), 199);
    assert_eq!(p.org_team(p.nodes[0].id).unwrap().len(), 200);
    assert!(p.nodes.iter().all(|n| n.bounds.y + n.bounds.h <= p.height));
    assert!(s.undo());
    assert_eq!(s.pages().len(), 1);
}

#[test]
fn sparse_workbook_with_reordered_columns_and_manager_after_report() {
    use std::io::{Cursor, Write};
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, xml) in [
        (
            "_rels/.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Staff" sheetId="1" r:id="r1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
 <row r="1"><c r="A1" t="inlineStr"><is><t>Manager</t></is></c><c r="C1" t="inlineStr"><is><t>Name</t></is></c></row>
 <row r="2"><c r="A2" t="inlineStr"><is><t>Pat</t></is></c><c r="C2" t="inlineStr"><is><t>Kim</t></is></c></row>
 <row r="4"><c r="C4" t="inlineStr"><is><t>Pat</t></is></c></row>
 </sheetData></worksheet>"#,
        ),
    ] {
        zip.start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    let i = s
        .org_chart(0, &bytes, true, false, false, |_| unreachable!())
        .unwrap();
    let page = &s.pages()[i];
    assert_eq!(page.edges.len(), 1);
    assert_eq!(page.nodes[0].label, "Pat");
    assert!(page.nodes[0].bounds.x < page.nodes[1].bounds.x);
}

#[test]
fn refresh_is_scoped_and_photo_errors_leave_every_page_intact() {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    for name in ["Original", "Other"] {
        let list = format!("name,manager\n{name},");
        s.org_chart(0, list.as_bytes(), false, false, false, |_| unreachable!())
            .unwrap();
    }
    let before = write_drawio(&s).unwrap();
    assert!(
        s.org_chart(
            1,
            b"name,manager,photo\nA,,\nB,A,b.png",
            false,
            false,
            true,
            |_| anyhow::bail!("missing")
        )
        .is_err()
    );
    assert_eq!(write_drawio(&s).unwrap(), before);
    s.org_chart(
        1,
        b"name,manager\nReplacement,",
        false,
        false,
        true,
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(s.pages()[1].nodes[0].label, "Replacement");
    assert_eq!(s.pages()[2].nodes[0].label, "Other");
}
