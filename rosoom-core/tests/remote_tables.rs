// SPDX-License-Identifier: MPL-2.0
//! Live tables (R-P1.3): which addresses are allowed, what an answer may look
//! like, what goes into a file, and that a bad read never changes the diagram.
use rosoom_core::{
    Box2,
    edit::{
        CellData, DataChange, DataGraphicRule, DataSource, DiagramSession, Fetch, LabelQuery,
        LinkFault, NodeKind, RemoteTable, Reply, RuleCondition, RuleGraphic, SheetLinkConfig,
        SheetTable, SignIn, TableDiff, TableFormat, check_address, is_public_ip, load_table,
    },
    write::write_drawio,
};
use std::{cell::RefCell, collections::HashSet};

const SECRET: &str = "canary-token-7f3a";

/// Answers from a list, and what was asked for.
#[derive(Default)]
struct Pages {
    answers: Vec<(&'static str, Reply)>,
    asked: RefCell<Vec<(String, bool)>>,
}

impl Pages {
    fn with(mut self, address: &'static str, reply: Reply) -> Self {
        self.answers.push((address, reply));
        self
    }
}

impl Fetch for Pages {
    fn get(
        &self,
        address: &str,
        headers: &[(&str, &str)],
        most: usize,
    ) -> Result<Reply, LinkFault> {
        let signed = headers.iter().any(|(_, value)| value.contains(SECRET));
        self.asked.borrow_mut().push((address.to_owned(), signed));
        let (_, reply) = self
            .answers
            .iter()
            .find(|(known, _)| *known == address)
            .ok_or(LinkFault::Network)?;
        if reply.body.len() > most {
            return Err(LinkFault::TooLarge);
        }
        Ok(reply.clone())
    }
}

fn ok(kind: &str, body: impl Into<Vec<u8>>) -> Reply {
    Reply {
        status: 200,
        kind: kind.to_owned(),
        location: None,
        body: body.into(),
    }
}

fn moved(to: &str) -> Reply {
    Reply {
        status: 302,
        location: Some(to.to_owned()),
        ..Reply::default()
    }
}

fn link(address: &str, format: TableFormat) -> RemoteTable {
    RemoteTable {
        address: address.to_owned(),
        format,
        ..RemoteTable::default()
    }
}

/// Read one answer as this format.
fn read(format: TableFormat, body: &str) -> Result<SheetTable, LinkFault> {
    DataSource::Remote(RemoteTable {
        format,
        ..RemoteTable::default()
    })
    .read(body.as_bytes())
}

fn column(table: &SheetTable, name: &str) -> Vec<String> {
    let at = table.headers.iter().position(|title| title == name);
    let at = at.unwrap_or_else(|| panic!("no {name} in {:?}", table.headers));
    table.rows.iter().map(|row| row[at].clone()).collect()
}

#[test]
fn only_public_https_addresses_are_allowed() {
    for (typed, clean) in [
        ("https://example.com/a.csv", "https://example.com/a.csv"),
        (
            "  HTTPS://Example.COM:443/A.csv#top ",
            "https://example.com/A.csv",
        ),
        ("https://example.com", "https://example.com/"),
        ("https://example.com?gid=2", "https://example.com/?gid=2"),
        ("https://example.com:8443/x", "https://example.com:8443/x"),
        ("https://8.8.8.8/x", "https://8.8.8.8/x"),
        (
            "https://example.com/جدول?$filter=a eq 'b'",
            "https://example.com/%D8%AC%D8%AF%D9%88%D9%84?$filter=a%20eq%20'b'",
        ),
    ] {
        assert_eq!(check_address(typed).as_deref(), Ok(clean), "{typed}");
    }
    for bad in [
        "",
        "example.com/a.csv",
        "http://example.com/a.csv",
        "file:///etc/passwd",
        "ftp://example.com/a.csv",
        "https://",
        "https:///a.csv",
        "https://user:password@example.com/a.csv",
        "https://example.com\\@127.0.0.1/",
        "https://example.com:0/",
        "https://example.com:99999/",
        "https://exa mple.com/",
        "https://example..com/",
        "https://example.com/a\nHost: other",
        "https://[::1/",
    ] {
        assert_eq!(check_address(bad), Err(LinkFault::Address), "{bad}");
    }
    for private in [
        "https://localhost/a.csv",
        "https://intranet/a.csv",
        "https://printer.local/",
        "https://metadata.google.internal/",
        "https://127.0.0.1/",
        "https://127.1/",
        "https://2130706433/",
        "https://0x7f000001/",
        "https://0177.0.0.1/",
        "https://10.1.2.3/",
        "https://172.16.0.1/",
        "https://192.168.1.1:8443/",
        "https://169.254.169.254/latest/meta-data/",
        "https://100.64.0.1/",
        "https://0.0.0.0/",
        "https://[::1]/",
        "https://[fd00::1]/",
        "https://[fe80::1]/",
        "https://[::ffff:127.0.0.1]/",
    ] {
        assert_eq!(check_address(private), Err(LinkFault::Private), "{private}");
    }
}

#[test]
fn looked_up_addresses_are_checked_the_same_way() {
    for (ip, public) in [
        ("93.184.216.34", true),
        ("2606:2800:220:1:248:1893:25c8:1946", true),
        ("64:ff9b::5db8:d822", true),
        ("64:ff9b::7f00:1", false),
        ("192.168.0.9", false),
        ("169.254.169.254", false),
        ("198.18.0.1", false),
        ("224.0.0.1", false),
        ("255.255.255.255", false),
        ("::", false),
        ("::ffff:10.0.0.1", false),
        ("2001:db8::1", false),
        ("2002:7f00:1::", false),
        ("fc00::1", false),
        ("ff02::1", false),
    ] {
        assert_eq!(is_public_ip(ip.parse().unwrap()), public, "{ip}");
    }
}

#[test]
fn every_payload_gives_the_same_rows() {
    use TableFormat::*;
    let objects = r#"[{"host":"web-01","cpu":42,"ok":true},{"host":"خادم","cpu":7.5,"ok":null}]"#;
    let bodies = [
        (Csv, "host,cpu,ok\nweb-01,42,true\nخادم,7.5,\n".to_owned()),
        (
            Tsv,
            "host\tcpu\tok\nweb-01\t42\ttrue\nخادم\t7.5\t\n".to_owned(),
        ),
        (Json, objects.to_owned()),
        (Json, format!("{{\"rows\":{objects}}}")),
        (Json, format!("{{\"data\":{objects}}}")),
        (
            OData,
            format!("{{\"@odata.context\":\"x\",\"value\":{objects}}}"),
        ),
        (SharePoint, format!("{{\"d\":{{\"results\":{objects}}}}}")),
        (
            Json,
            r#"{"columns":["host","cpu","ok"],"rows":[["web-01",42,true],["خادم",7.5,null]]}"#
                .to_owned(),
        ),
    ];
    for (format, body) in &bodies {
        // The same without being told the format.
        for format in [*format, Auto] {
            let table = read(format, body).unwrap_or_else(|e| panic!("{format:?} {e}: {body}"));
            assert_eq!(column(&table, "host"), ["web-01", "خادم"], "{body}");
            assert_eq!(column(&table, "cpu"), ["42", "7.5"], "{body}");
            assert_eq!(column(&table, "ok"), ["true", ""], "{body}");
        }
    }
    // Excel, as Rosoom writes it.
    let mut s = DiagramSession::new_blank(400., 300.).unwrap();
    s.add_node(
        0,
        NodeKind::Rectangle,
        Box2::new(9., 9., 80., 40.),
        "web-01",
    )
    .unwrap();
    let book = s.export_shape_report_xlsx(None, false).unwrap();
    let source = DataSource::File { format: Auto };
    assert_eq!(column(&source.read(&book).unwrap(), "Label"), ["web-01"]);
}

#[test]
fn nested_records_paths_and_columns_are_found() {
    let body = r#"{"result":{"sets":[{"items":[
        {"id":"7","fields":{"Title":"Router","Owner":{"Email":"a@b.c"},"Tags":["x","y"],"@odata.etag":"1"},"webUrl":"u"},
        {"id":"8","fields":{"Title":"Switch"}}]}]}}"#;
    let table = |records: &str, columns: &[&str], key: &str| {
        let link = RemoteTable {
            address: "https://example.com/list".into(),
            format: TableFormat::SharePoint,
            records: records.into(),
            columns: columns.iter().map(|name| (*name).to_owned()).collect(),
        };
        let pages = Pages::default().with("https://example.com/list", ok("application/json", body));
        load_table(&link, key, None, &pages).map(|loaded| loaded.table)
    };
    let all = table("$.result.sets[0].items", &[], "").unwrap();
    assert_eq!(all.headers[0], "id");
    assert_eq!(column(&all, "Title"), ["Router", "Switch"]);
    assert_eq!(column(&all, "Owner.Email"), ["a@b.c", ""]);
    assert_eq!(column(&all, "Tags"), ["x, y", ""]);
    assert!(!all.headers.iter().any(|name| name.contains("odata")));
    // The key is kept although nobody asked for it.
    let some = table("result.sets[0].items", &["Title"], "id").unwrap();
    assert_eq!(some.headers, ["id", "Title"]);
    let fault = |records: &str, columns: &[&str], key: &str| table(records, columns, key).err();
    assert_eq!(fault("", &[], ""), Some(LinkFault::Records));
    assert_eq!(fault("result.sets[4]", &[], ""), Some(LinkFault::Records));
    let items = "result.sets[0].items";
    assert_eq!(fault(items, &["Price"], ""), Some(LinkFault::Schema));
    assert_eq!(
        fault(items, &["Title"], "Serial"),
        Some(LinkFault::KeyColumn)
    );
}

#[test]
fn bad_answers_have_a_reason() {
    let html = "<!DOCTYPE html><html><body>Sign in</body></html>";
    assert_eq!(read(TableFormat::Csv, html), Err(LinkFault::WebPage));
    assert_eq!(read(TableFormat::Auto, html), Err(LinkFault::WebPage));
    assert_eq!(read(TableFormat::Json, "{oops"), Err(LinkFault::Format));
    assert_eq!(read(TableFormat::Json, "[1,2]"), Err(LinkFault::Records));
    assert_eq!(read(TableFormat::Csv, ""), Err(LinkFault::Format));
    assert_eq!(
        read(TableFormat::Xlsx, "PK nothing"),
        Err(LinkFault::Format)
    );
    let rows = "a\n".repeat(5_000);
    assert_eq!(read(TableFormat::Csv, &rows), Err(LinkFault::TooLarge));
    let wide = vec!["a"; 65].join(",");
    assert_eq!(read(TableFormat::Csv, &wide), Err(LinkFault::TooLarge));
    let objects = format!("[{}]", vec![r#"{"a":1}"#; 5_000].join(","));
    assert_eq!(read(TableFormat::Json, &objects), Err(LinkFault::TooLarge));
    let large = "a\n".to_owned() + &"x".repeat(9 * 1024 * 1024);
    assert_eq!(read(TableFormat::Csv, &large), Err(LinkFault::TooLarge));
}

#[test]
fn redirects_are_checked_and_never_carry_the_sign_in_elsewhere() {
    let sign_in = SignIn::parse(&format!("X-Api-Key: {SECRET}")).unwrap();
    let get = |pages: &Pages| {
        let link = link("https://a.example/t", TableFormat::Csv);
        load_table(&link, "", sign_in.as_ref(), pages).map(|loaded| loaded.table.rows.len())
    };
    let csv = || ok("text/csv", "id\n1\n");
    let same = Pages::default()
        .with("https://a.example/t", moved("/u?x=1"))
        .with("https://a.example/u?x=1", csv());
    assert_eq!(get(&same), Ok(1));
    assert!(same.asked.borrow().iter().all(|(_, signed)| *signed));
    let other = Pages::default()
        .with("https://a.example/t", moved("https://b.example/t"))
        .with("https://b.example/t", csv());
    assert_eq!(get(&other), Ok(1));
    let asked: Vec<bool> = other.asked.borrow().iter().map(|(_, s)| *s).collect();
    assert_eq!(asked, [true, false]);
    for (to, fault) in [
        ("http://a.example/t", LinkFault::Redirect),
        ("file:///etc/passwd", LinkFault::Redirect),
        ("https://169.254.169.254/latest", LinkFault::Private),
        ("https://[::1]/", LinkFault::Private),
        ("//localhost/t", LinkFault::Private),
        ("https://a.example/t", LinkFault::Redirect),
    ] {
        let pages = Pages::default().with("https://a.example/t", moved(to));
        assert_eq!(get(&pages), Err(fault), "{to}");
        assert!(pages.asked.borrow().len() <= 6);
    }
    let refused = Reply {
        status: 503,
        ..Reply::default()
    };
    let pages = Pages::default().with("https://a.example/t", refused);
    assert_eq!(get(&pages), Err(LinkFault::Status(503)));
}

#[test]
fn a_feed_in_several_answers_is_read_to_its_end() {
    let first = r#"{"value":[{"id":1}],"@odata.nextLink":"https://a.example/f?$skip=1"}"#;
    let pages = Pages::default()
        .with("https://a.example/f", ok("application/json", first))
        .with(
            "https://a.example/f?$skip=1",
            ok("application/json", r#"{"value":[{"id":2,"name":"b"}]}"#),
        );
    let feed = link("https://a.example/f", TableFormat::OData);
    let loaded = load_table(&feed, "id", None, &pages).unwrap();
    assert_eq!(loaded.answers, 2);
    assert_eq!(column(&loaded.table, "id"), ["1", "2"]);
    assert_eq!(column(&loaded.table, "name"), ["", "b"]);
    // It may not lead to another server, or go on for ever.
    let away = r#"{"value":[{"id":1}],"@odata.nextLink":"https://b.example/f"}"#;
    let pages = Pages::default().with("https://a.example/f", ok("", away));
    assert_eq!(
        load_table(&feed, "id", None, &pages).err(),
        Some(LinkFault::Redirect)
    );
    let round = r#"{"value":[{"id":1}],"@odata.nextLink":"https://a.example/f"}"#;
    let pages = Pages::default().with("https://a.example/f", ok("", round));
    assert_eq!(
        load_table(&feed, "id", None, &pages).err(),
        Some(LinkFault::TooLarge)
    );
}

#[test]
fn a_sign_in_is_one_harmless_header_and_is_never_printed() {
    assert_eq!(SignIn::parse("  "), Ok(None));
    for good in [
        "Authorization: Bearer canary-token-7f3a",
        "X-Api-Key:canary-token-7f3a",
        "Bearer canary-token-7f3a",
        "canary-token-7f3a",
    ] {
        let sign_in = SignIn::parse(good).unwrap().unwrap();
        assert!(!format!("{sign_in:?}").contains("canary"), "{good}");
    }
    for bad in [
        "Host: other.example",
        "Content-Length: 5",
        "Proxy-Authorization: x",
        "X-Key: a\r\nHost: b",
        "X-Key:",
        "مفتاح",
    ] {
        assert_eq!(SignIn::parse(bad), Err(LinkFault::SignIn), "{bad}");
    }
    let table = link("https://a.example/t?key=canary", TableFormat::Csv);
    assert!(!format!("{:?}", DataSource::Remote(table)).contains("canary"));
}

fn diagram() -> (DiagramSession, SheetLinkConfig) {
    let mut s = DiagramSession::new_blank(900., 500.).unwrap();
    for (i, name) in ["web-01", "db-01"].iter().enumerate() {
        let at = Box2::new(60. + 260. * i as f32, 80., 180., 80.);
        s.add_node(0, NodeKind::Rectangle, at, *name).unwrap();
    }
    let config = SheetLinkConfig {
        shape_key: "label".into(),
        sheet_key: "host".into(),
        show_legend: false,
        rules: vec![DataGraphicRule {
            column: "cpu".into(),
            condition: RuleCondition::AtLeast(80.),
            graphic: RuleGraphic::DataBar {
                min: 0.,
                max: 100.,
                color: [220, 38, 38, 255],
            },
            label: "Hot".into(),
        }],
    };
    (s, config)
}

fn value(s: &DiagramSession, shape: usize, name: &str) -> Option<String> {
    let id = s.pages()[0].nodes[shape].id;
    let entries = s.cell_data(0, id)?.entries;
    entries
        .into_iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

#[test]
fn a_refresh_counts_changes_and_is_one_undo_step() {
    let (mut s, config) = diagram();
    let source = DataSource::Remote(link("https://a.example/t.csv", TableFormat::Csv));
    let first = source
        .read(b"host,cpu\nweb-01,42\ndb-01,90\nold-9,1\n")
        .unwrap();
    let report = s
        .link_table(0, &source, &first, None, &config, false)
        .unwrap();
    let counts = |added, updated, removed| TableDiff {
        added,
        updated,
        removed,
    };
    assert_eq!(report.diff, counts(3, 0, 0));
    assert_eq!(report.outcome.unmatched_rows, 1);
    assert!(report.changed);
    assert_eq!(s.data_source(0), Some(source.clone()));
    assert!(s.has_live_link(0));

    let next = source
        .read(b"cpu,host\n97,web-01\n90,db-01\n5,new-1\n")
        .unwrap();
    let report = s
        .link_table(0, &source, &next, Some(&first), &config, false)
        .unwrap();
    // The other order of the columns is no change.
    assert_eq!(report.diff, counts(1, 1, 1));
    assert_eq!(value(&s, 0, "cpu").as_deref(), Some("97"));

    // Nothing new: no undo step, although the bars are made anew.
    let revision = s.revision();
    let report = s
        .link_table(0, &source, &next, Some(&next), &config, false)
        .unwrap();
    assert_eq!((report.diff, report.changed), (counts(0, 0, 0), false));
    assert_eq!(s.revision(), revision);

    assert!(s.undo());
    assert_eq!(value(&s, 0, "cpu").as_deref(), Some("42"));
    assert!(s.undo());
    assert_eq!(value(&s, 0, "cpu"), None);
    assert!(!s.has_live_link(0));
    assert!(s.redo() && s.redo());
    assert_eq!(value(&s, 0, "cpu").as_deref(), Some("97"));

    // Unlinking keeps the values.
    assert!(s.set_data_source(0, None).unwrap());
    assert!(!s.has_live_link(0));
    assert_eq!(value(&s, 0, "cpu").as_deref(), Some("97"));
    assert!(s.undo() && s.has_live_link(0));
}

#[test]
fn a_bad_table_leaves_the_diagram_as_it_was() {
    let (mut s, config) = diagram();
    let source = DataSource::Remote(link("https://a.example/t.csv", TableFormat::Csv));
    let good = source.read(b"host,cpu\nweb-01,42\ndb-01,90\n").unwrap();
    s.link_table(0, &source, &good, None, &config, false)
        .unwrap();
    let saved = write_drawio(&s).unwrap();
    let revision = s.revision();
    for (body, fault) in [
        ("name,cpu\nweb-01,1\n", LinkFault::KeyColumn),
        ("host,load\nweb-01,1\n", LinkFault::Schema),
    ] {
        let table = source.read(body.as_bytes()).unwrap();
        let answer = s.link_table(0, &source, &table, Some(&good), &config, false);
        assert_eq!(answer, Err(fault));
    }
    assert_eq!(write_drawio(&s).unwrap(), saved);
    assert_eq!(s.revision(), revision);
}

#[test]
fn a_file_has_the_link_but_never_a_key_or_a_sign_in() {
    let (mut s, config) = diagram();
    let plain = RemoteTable {
        records: "data.items".into(),
        columns: vec!["host".into(), "cpu".into()],
        ..link("https://a.example/t?$top=5&gid=3", TableFormat::Json)
    };
    let source = DataSource::Remote(plain);
    let rows = DataSource::File {
        format: TableFormat::Csv,
    }
    .read(b"host,cpu\nweb-01,42\n")
    .unwrap();
    s.link_table(0, &source, &rows, None, &config, false)
        .unwrap();
    let file = write_drawio(&s).unwrap();
    let mut again = DiagramSession::from_drawio(file.as_bytes()).unwrap();
    assert_eq!(again.data_source(0), Some(source));
    assert_eq!(again.sheet_config(0), config);

    // An address with something like a key is only for this session.
    for query in [
        "sig=canary",
        "access_token=canary",
        "$top=5&code=canary",
        "canary",
    ] {
        let secret = link(&format!("https://a.example/t?{query}"), TableFormat::Csv);
        assert!(!secret.can_be_saved(), "{query}");
        let source = DataSource::Remote(secret);
        again
            .link_table(0, &source, &rows, None, &config, false)
            .unwrap();
        assert!(again.has_live_link(0));
        assert_eq!(again.data_source(0), None);
        let file = write_drawio(&again).unwrap();
        assert!(!file.contains("canary") && !file.contains("a.example"));
        let visio = again.write_vsdx(None).unwrap();
        assert!(!visio.windows(6).any(|part| part == b"canary"));
    }
    // A link that someone wrote into a file is checked when it is opened.
    let evil = file.replace("a.example", "127.0.0.1");
    let evil = DiagramSession::from_drawio(evil.as_bytes()).unwrap();
    assert_eq!(evil.data_source(0), None);
}

#[test]
fn the_most_rows_do_not_count_the_titles() {
    let csv = |rows: usize| format!("host,cpu\n\n{}", "a,1\n".repeat(rows));
    let tsv = |rows: usize| csv(rows).replace(',', "\t");
    let json = |rows: usize| format!("[{}]", vec![r#"{"host":"a"}"#; rows].join(","));
    // A report has one row for each shape, below its titles.
    let xlsx = |rows: usize| {
        let shape = |id: usize| {
            format!(
                r#"<mxCell id="n{id}" value="a" vertex="1" parent="1"><mxGeometry width="9" height="9" as="geometry"/></mxCell>"#
            )
        };
        let shapes: String = (0..rows).map(shape).collect();
        let file = format!(
            r#"<mxfile><diagram id="p" name="P"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{shapes}</root></mxGraphModel></diagram></mxfile>"#
        );
        let s = DiagramSession::from_drawio(file.as_bytes()).unwrap();
        s.export_shape_report_xlsx(None, false).unwrap()
    };
    for (rows, fits) in [(4096, true), (4097, false)] {
        for (format, body) in [
            (TableFormat::Csv, csv(rows).into_bytes()),
            (TableFormat::Tsv, tsv(rows).into_bytes()),
            (TableFormat::Json, json(rows).into_bytes()),
            (TableFormat::Xlsx, xlsx(rows)),
        ] {
            let found = DataSource::File { format }.read(&body);
            let wanted = if fits {
                Ok(rows)
            } else {
                Err(LinkFault::TooLarge)
            };
            assert_eq!(found.map(|table| table.rows.len()), wanted, "{format:?}");
        }
    }
}

#[test]
fn a_lost_column_is_noticed_after_the_file_was_opened_again() {
    // The second address is not in the file, but the file says there was a link.
    for address in ["https://a.example/t.csv", "https://a.example/t?sig=canary"] {
        let (mut s, mut config) = diagram();
        let rule = |column: &str| DataGraphicRule {
            column: column.into(),
            condition: RuleCondition::NotEmpty,
            graphic: RuleGraphic::Color {
                fill: Some([1, 2, 3, 255]),
                stroke: None,
                text: None,
            },
            label: String::new(),
        };
        // These are about the shape itself. No table needs to have them.
        config.rules.extend(["label", "التسمية", "tier"].map(rule));
        let id = s.pages()[0].nodes[0].id;
        let own = CellData {
            entries: vec![("tier".into(), "gold".into())],
            ..CellData::default()
        };
        let change = DataChange {
            cell: Some((id, own)),
            ..DataChange::default()
        };
        s.set_data(0, change).unwrap();
        let source = DataSource::Remote(link(address, TableFormat::Csv));
        let good = source.read(b"host,cpu\nweb-01,42\ndb-01,90\n").unwrap();
        s.link_table(0, &source, &good, None, &config, false)
            .unwrap();

        let file = write_drawio(&s).unwrap();
        let mut again = DiagramSession::from_drawio(file.as_bytes()).unwrap();
        let config = again.sheet_config(0);
        let before = write_drawio(&again).unwrap();
        let revision = again.revision();
        let bad = source.read(b"host,load\nweb-01,1\ndb-01,2\n").unwrap();
        let answer = again.link_table(0, &source, &bad, None, &config, false);
        assert_eq!(answer, Err(LinkFault::Schema), "{address}");
        assert_eq!(write_drawio(&again).unwrap(), before);
        assert_eq!(again.revision(), revision);
        assert_eq!(value(&again, 0, "load"), None);

        let next = source.read(b"host,cpu\nweb-01,43\ndb-01,90\n").unwrap();
        again
            .link_table(0, &source, &next, None, &config, false)
            .unwrap();
        assert_eq!(value(&again, 0, "cpu").as_deref(), Some("43"));
        assert_eq!(value(&again, 0, "tier").as_deref(), Some("gold"));
    }
}

#[test]
fn a_column_that_the_link_asks_for_must_be_there() {
    let (mut s, mut config) = diagram();
    config.rules.clear();
    let source = DataSource::Remote(RemoteTable {
        columns: vec!["host".into(), "owner".into()],
        ..link("https://a.example/t.csv", TableFormat::Csv)
    });
    let rows = DataSource::File {
        format: TableFormat::Csv,
    };
    let table = rows.read(b"host,cpu\nweb-01,42\n").unwrap();
    let revision = s.revision();
    let answer = s.link_table(0, &source, &table, None, &config, false);
    assert_eq!(answer, Err(LinkFault::Schema));
    assert_eq!(s.revision(), revision);
    assert!(!s.has_live_link(0));
}

#[test]
fn a_text_rule_does_not_hide_the_label_that_is_the_key() {
    let (mut s, mut config) = diagram();
    let text = |template: &str| DataGraphicRule {
        column: "cpu".into(),
        condition: RuleCondition::NotEmpty,
        graphic: RuleGraphic::Text {
            template: template.into(),
        },
        label: String::new(),
    };
    // The second one writes over the first.
    config.rules = vec![text("%cpu%"), text("CPU %cpu%")];
    let source = DataSource::Remote(link("https://a.example/t.csv", TableFormat::Csv));
    let mut last = None;
    for (turn, cpu) in ["42", "43", "44", "45"].into_iter().enumerate() {
        if turn == 2 {
            let file = write_drawio(&s).unwrap();
            s = DiagramSession::from_drawio(file.as_bytes()).unwrap();
            last = None;
        }
        let body = format!("host,cpu\nweb-01,{cpu}\ndb-01,7\nnew-1,99\n");
        let table = source.read(body.as_bytes()).unwrap();
        let report = s
            .link_table(0, &source, &table, last.as_ref(), &config, false)
            .unwrap();
        assert_eq!(report.outcome.matched_shapes, 2, "refresh {turn}");
        assert_eq!(report.outcome.unmatched_rows, 1, "refresh {turn}");
        assert_eq!(value(&s, 0, "cpu").as_deref(), Some(cpu));
        assert_eq!(s.pages()[0].nodes[0].label, "CPU %cpu%");
        last = Some(table);
    }
    let last = last.unwrap();
    let refresh = |s: &mut DiagramSession| {
        let report = s.link_table(0, &source, &last, Some(&last), &config, false);
        report.unwrap()
    };
    assert!(!refresh(&mut s).changed, "nothing is new");

    // Another label from the person is another key.
    let id = s.pages()[0].nodes[0].id;
    s.set_node_label(0, id, "new-1", None).unwrap();
    refresh(&mut s);
    assert_eq!(value(&s, 0, "cpu").as_deref(), Some("99"));
    assert_eq!(value(&s, 1, "cpu").as_deref(), Some("7"));
    refresh(&mut s);
    assert_eq!(value(&s, 0, "cpu").as_deref(), Some("99"));

    // Undo of the refreshes and of the new label brings the old key back.
    while value(&s, 0, "cpu").as_deref() == Some("99") || s.pages()[0].nodes[0].label == "new-1" {
        assert!(s.undo());
    }
    refresh(&mut s);
    assert_eq!(value(&s, 0, "cpu").as_deref(), Some("45"));

    // Replacing words of the label is an edit as well.
    let replaced = s
        .replace_labels("CPU %cpu%", "new-1", LabelQuery::default(), None)
        .unwrap();
    assert_eq!(replaced.changed, 2);
    refresh(&mut s);
    assert_eq!(value(&s, 0, "cpu").as_deref(), Some("99"));
    assert_eq!(value(&s, 1, "cpu").as_deref(), Some("99"));
}

#[test]
fn of_keys_that_differ_only_in_their_letters_the_first_row_wins() {
    let config = SheetLinkConfig {
        shape_key: "label".into(),
        sheet_key: "host".into(),
        ..SheetLinkConfig::default()
    };
    let source = DataSource::Remote(link("https://a.example/t.csv", TableFormat::Csv));
    let rows = [
        ("WEB-É", "1"),
        ("Web-É", "2"),
        ("web-É", "3"),
        ("wEB-é", "4"),
    ];
    // A map has another order each time, so once is not enough.
    for turn in 0..32 {
        let mut rows = rows;
        let by = turn % rows.len();
        rows.rotate_left(by);
        let body: String = rows
            .iter()
            .map(|(host, cpu)| format!("{host},{cpu}\n"))
            .collect();
        let table = source.read(format!("host,cpu\n{body}").as_bytes()).unwrap();
        let mut s = DiagramSession::new_blank(400., 300.).unwrap();
        for (at, name) in ["web-é", "Web-É"].into_iter().enumerate() {
            let place = Box2::new(20. + 150. * at as f32, 20., 100., 50.);
            s.add_node(0, NodeKind::Rectangle, place, name).unwrap();
        }
        s.link_table(0, &source, &table, None, &config, false)
            .unwrap();
        assert_eq!(value(&s, 0, "cpu").as_deref(), Some(rows[0].1), "{turn}");
        // A row with the same letters is better than the first one.
        assert_eq!(value(&s, 1, "cpu").as_deref(), Some("2"), "{turn}");
        let exact = rows.iter().position(|(_, cpu)| *cpu == "2").unwrap();
        let wanted = HashSet::from([0, exact]);
        assert_eq!(s.matched_rows(0, &table, &config), wanted);
    }
}

#[test]
fn links_whose_addresses_are_not_saved_are_told_apart() {
    let (mut s, config) = diagram();
    let tables = ["sig=canary-a", "sig=canary-b"]
        .map(|query| link(&format!("https://a.example/t?{query}"), TableFormat::Csv));
    let [a, b] = &tables;
    // The same rows, so that nothing on the page tells which link it is.
    let rows = DataSource::File {
        format: TableFormat::Csv,
    };
    let rows = rows.read(b"host,cpu\nweb-01,42\n").unwrap();
    let put = |s: &mut DiagramSession, table: &RemoteTable| {
        let source = DataSource::Remote(table.clone());
        let report = s.link_table(0, &source, &rows, None, &config, false);
        report.unwrap().changed
    };
    assert_eq!(s.live_source_id(0), None);
    assert!(put(&mut s, a));
    let first = s.live_source_id(0);
    assert!(first.is_some() && s.is_linked_to(0, a) && !s.is_linked_to(0, b));
    assert!(!put(&mut s, a), "a refresh with nothing new");
    assert_eq!(s.live_source_id(0), first);

    assert!(put(&mut s, b), "another link is an undo step");
    let second = s.live_source_id(0);
    assert!(second.is_some() && second != first);
    assert!(s.is_linked_to(0, b) && !s.is_linked_to(0, a));
    assert!(s.undo());
    assert_eq!(s.live_source_id(0), first);
    assert!(s.is_linked_to(0, a) && !s.is_linked_to(0, b));
    assert!(s.redo());
    assert_eq!(s.live_source_id(0), second);
    assert!(!format!("{:?}", s.pages()[0]).contains("canary"));

    // A file, and no link at all, have no number.
    assert!(s.set_data_source(0, None).unwrap());
    assert_eq!(s.live_source_id(0), None);
    assert!(!s.is_linked_to(0, b));
    assert!(s.undo() && s.is_linked_to(0, b));

    // After the file was opened again nobody knows which address it was. One
    // that is saved is known, also after a refresh was undone.
    let file = write_drawio(&s).unwrap();
    let mut again = DiagramSession::from_drawio(file.as_bytes()).unwrap();
    assert!(again.has_live_link(0));
    assert!(!again.is_linked_to(0, a) && !again.is_linked_to(0, b));
    let open = link("https://a.example/t.csv", TableFormat::Csv);
    assert!(put(&mut again, &open));
    let file = write_drawio(&again).unwrap();
    let mut again = DiagramSession::from_drawio(file.as_bytes()).unwrap();
    assert!(again.is_linked_to(0, &open));
    let source = DataSource::Remote(open.clone());
    let next = source.read(b"host,cpu\nweb-01,43\n").unwrap();
    again
        .link_table(0, &source, &next, None, &config, false)
        .unwrap();
    assert!(again.undo() && again.is_linked_to(0, &open));
}

#[test]
fn a_page_keeps_its_id_and_a_new_page_gets_its_own() {
    let (mut s, _) = diagram();
    let ids = |s: &DiagramSession| -> Vec<u64> { s.pages().iter().map(|p| p.id()).collect() };
    let first = ids(&s)[0];
    s.add_page("Second", 400., 300.).unwrap();
    let second = ids(&s)[1];
    assert_ne!(first, second);
    s.rename_page(0, "Servers").unwrap();
    s.move_page(0, 1).unwrap();
    assert_eq!(ids(&s), [second, first]);
    assert_eq!(s.pages()[1].name, "Servers");
    let copy = s.copy_page(1, "Copy").unwrap();
    let third = ids(&s)[copy];
    assert_eq!(ids(&s), [second, first, third]);
    assert!(third != first && third != second);

    s.delete_page(1).unwrap();
    assert_eq!(ids(&s), [second, third]);
    assert!(s.undo());
    assert_eq!(ids(&s), [second, first, third]);
    assert!(s.undo() && s.undo());
    assert_eq!(ids(&s), [first, second]);
    assert!(s.redo() && s.redo());
    assert_eq!(ids(&s), [second, first, third]);

    // The number is of this session only: it is not in the file, and does not
    // make two pages different.
    let file = write_drawio(&s).unwrap();
    let one = DiagramSession::from_drawio(file.as_bytes()).unwrap();
    let other = DiagramSession::from_drawio(file.as_bytes()).unwrap();
    assert_ne!(ids(&one), ids(&other));
    assert!(one.pages() == other.pages());
    assert_eq!(write_drawio(&one).unwrap(), write_drawio(&other).unwrap());
}

#[test]
fn a_link_that_is_too_long_to_save_changes_nothing() {
    let (mut s, config) = diagram();
    let good = DataSource::Remote(link("https://a.example/t.csv", TableFormat::Csv));
    let first = good.read(b"host,cpu\nweb-01,42\n").unwrap();
    s.link_table(0, &good, &first, None, &config, false)
        .unwrap();
    let file = write_drawio(&s).unwrap();
    let (revision, id) = (s.revision(), s.live_source_id(0));

    let long = "a".repeat(16 * 1024);
    let address = "https://b.example/t.json";
    let records = RemoteTable {
        records: long.clone(),
        ..link(address, TableFormat::Json)
    };
    let columns = RemoteTable {
        columns: vec!["host".into(), long.clone()],
        ..link(address, TableFormat::Json)
    };
    let next = good.read(b"host,cpu\nweb-01,95\n").unwrap();
    for table in [records, columns] {
        let source = DataSource::Remote(table);
        let answer = s.link_table(0, &source, &next, None, &config, false);
        assert_eq!(answer.err(), Some(LinkFault::TooLarge));
        assert!(s.set_data_source(0, Some(&source)).is_err());
        assert_eq!(s.revision(), revision);
        assert_eq!(s.live_source_id(0), id);
        assert_eq!(s.data_source(0), Some(good.clone()));
        assert_eq!(value(&s, 0, "cpu").as_deref(), Some("42"));
        assert_eq!(write_drawio(&s).unwrap(), file);
    }

    // Of an address that is not saved, the file only says that there was a link.
    let hidden = DataSource::Remote(RemoteTable {
        records: long,
        ..link("https://b.example/t.json?key=canary", TableFormat::Json)
    });
    s.link_table(0, &hidden, &next, None, &config, false)
        .unwrap();
    assert!(s.has_live_link(0));
    assert_eq!(value(&s, 0, "cpu").as_deref(), Some("95"));
}
