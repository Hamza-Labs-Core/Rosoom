// SPDX-License-Identifier: MPL-2.0
//! New words in a label whose parts look different.
use rosoom_core::edit::DiagramSession;
use rosoom_core::{
    TextBox,
    label::{TooLong, rich},
    write::write_drawio,
};

fn escaped(html: &str) -> String {
    html.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A shape, a connector with its own label, and one more label on it.
fn file(html: &str) -> String {
    let value = escaped(html);
    format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" vertex="1" parent="1" value="{value}" style="html=1;"><mxGeometry x="10" y="10" width="140" height="60" as="geometry"/></mxCell><mxCell id="e" edge="1" parent="1" value="{value}" style="html=1;"><mxGeometry relative="1" as="geometry"><mxPoint x="40" y="120" as="sourcePoint"/><mxPoint x="400" y="120" as="targetPoint"/></mxGeometry></mxCell><mxCell id="l" vertex="1" connectable="0" parent="e" value="{value}" style="edgeLabel;html=1;"><mxGeometry x="-0.6" relative="1" as="geometry"><mxPoint as="offset"/></mxGeometry></mxCell></root></mxGraphModel>"#
    )
}

fn open(html: &str) -> DiagramSession {
    DiagramSession::from_drawio(file(html).as_bytes()).unwrap()
}

fn node(s: &DiagramSession) -> u64 {
    s.pages()[0].nodes[0].id
}

fn markup(s: &DiagramSession) -> &str {
    s.pages()[0].nodes[0].html_label.as_deref().unwrap_or("")
}

/// Every letter with how it looks.
type Look = (char, bool, bool, Option<[u8; 4]>, Option<f32>, bool);

fn looks(html: &str) -> Vec<Look> {
    let mut t = TextBox::default();
    rich(&mut t, html);
    t.text
        .char_indices()
        .map(|(i, c)| {
            let run = t.runs.iter().find(|r| r.range.contains(&i)).unwrap();
            let link = run.link.is_some();
            (c, run.bold, run.italic, run.color, run.size, link)
        })
        .collect()
}

const LINK: &str = r#"<a href="https://example.org/"><b>Old</b></a> tail"#;

#[test]
fn new_words_look_like_those_that_they_replace() {
    for (html, new, expected) in [
        (
            "<b>Risk</b> review",
            "Risk and cost review",
            "<b>Risk</b> and cost review",
        ),
        // Over the end of a bold part.
        (
            "Ship <b>big</b> <i>red</i> box",
            "Ship small blue box",
            "Ship <b>small blue</b><i></i> box",
        ),
        // In two places at once.
        (
            r##"<b>Old</b> plan for <font color="#dd0000">May</font>"##,
            "New plan for June",
            r##"<b>New</b> plan for <font color="#dd0000">June</font>"##,
        ),
        // Row by row, with one more.
        (
            "<b>Title</b><br><i>one</i><br>two",
            "Name\nthree\nfour\nfive",
            "<b>Name</b><br><i>three</i><br>four<br>five",
        ),
        // Arabic and English.
        (
            r#"<b>طلب</b> رقم <span style="color: rgb(0, 102, 204);">Order 12</span>"#,
            "فاتورة رقم Order 15",
            r#"<b>فاتورة</b> رقم <span style="color: rgb(0, 102, 204);">Order 15</span>"#,
        ),
        // All of it, also what the app does not draw.
        (
            r#"<p style="margin:0;text-align:center"><b><u>Old</u></b> name</p>"#,
            "Something else",
            r#"<p style="margin:0;text-align:center"><b><u>Something else</u></b></p>"#,
        ),
        // A link goes with its words, and stays with some of them.
        (LINK, "Replacement", "Replacement"),
        (
            LINK,
            "Older tail & <more>",
            r#"<a href="https://example.org/"><b>Older</b></a> tail &amp; &lt;more&gt;"#,
        ),
        // Two paragraphs become one.
        (
            "<div>Big <b>news</b></div><div><i>today</i></div>",
            "Big news today",
            "Big <b>news </b><i>today</i>",
        ),
        // A row of a list goes with its bullet.
        (
            "<b>To do</b><ul><li>One</li><li><i>Two</i></li><li>Three</li></ul>",
            "To do\n• One\n• Three",
            "<b>To do</b><ul><li>One</li><li>Three</li></ul>",
        ),
    ] {
        let mut s = open(html);
        let id = node(&s);
        s.set_node_label(0, id, new, None).unwrap();
        assert_eq!(markup(&s), expected);
        assert!(!s.lost_label_formatting(), "{new}");
        let saved = write_drawio(&s).unwrap();
        let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        assert_eq!(again.pages()[0].nodes[0].label, new);
        assert_eq!(markup(&again), expected);
        // One step back, and the file is what it was.
        assert!(s.undo());
        assert_eq!(markup(&s), html);
        assert!(!s.can_undo());
        assert!(write_drawio(&s).unwrap().contains(&escaped(html)));
    }
}

#[test]
fn both_labels_of_a_connector_keep_their_formatting() {
    let html = r##"<b>Yes</b>, <font color="#dd0000">but</font>"##;
    let new = r##"<b>No</b>, <font color="#dd0000">never</font>"##;
    let mut s = open(html);
    let edge = &s.pages()[0].edges[0];
    let (id, more) = (edge.id, edge.labels[0].id);
    s.set_label(0, id, None, "No, never".into(), None).unwrap();
    s.set_label(0, id, Some(more), "No, never".into(), None)
        .unwrap();
    assert!(!s.lost_label_formatting());
    let saved = write_drawio(&s).unwrap();
    // The shape has the old words still.
    assert_eq!(saved.matches(&escaped(html)).count(), 1, "{saved}");
    assert_eq!(saved.matches(&escaped(new)).count(), 2, "{saved}");
}

#[test]
fn a_label_that_nobody_changes_stays_letter_for_letter() {
    let odd = "&lt;B class='x'&gt;One&lt;/B&gt;&amp;nbsp;&lt;br /&gt;&lt;!-- note --&gt;&lt;u&gt;tw&amp;#111;&lt;/u&gt;";
    let xml = file("<b>A</b> b").replacen(&escaped("<b>A</b> b"), odd, 1);
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = node(&s);
    assert!(write_drawio(&s).unwrap().contains(odd));
    // The same words again, and another shape that moves.
    let same = s.pages()[0].nodes[0].label.clone();
    s.set_node_label(0, id, same, None).unwrap();
    let edge = s.pages()[0].edges[0].id;
    s.set_label(0, edge, None, "C d".into(), None).unwrap();
    s.move_node(0, id, 5., 5.).unwrap();
    assert!(write_drawio(&s).unwrap().contains(odd));
}

#[test]
fn an_emptied_label_goes_on_with_its_first_look() {
    let html = "<p style=\"text-align:left\"><b>Order</b> <i>12</i></p>";
    let first = r#"<p style="text-align:left"><b>"#;
    // At once, and letter by letter.
    let mut s = open(html);
    let id = node(&s);
    s.set_node_label(0, id, "", None).unwrap();
    s.set_node_label(0, id, "N", None).unwrap();
    s.set_node_label(0, id, "New", None).unwrap();
    assert_eq!(markup(&s), format!("{first}New</b></p>"));
    let mut s = open(html);
    let mut label = "Order 12".to_owned();
    while label.pop().is_some() {
        s.set_node_label(0, id, label.clone(), None).unwrap();
    }
    for c in "طلب".chars() {
        label.push(c);
        s.set_node_label(0, id, label.clone(), None).unwrap();
    }
    assert!(looks(markup(&s)).iter().all(|l| l.1 && !l.2));
    assert!(markup(&s).starts_with(first) && !s.lost_label_formatting());
}

#[test]
fn a_list_or_a_table_that_cannot_stay_is_reported() {
    // A colon after the bold words belongs to them.
    for (html, new, bold_words) in [
        (
            "<b>To do</b><ul><li>One</li><li>Two</li></ul>",
            "To do: One, Two",
            "To do:",
        ),
        (
            "<table><tr><td><b>To do</b></td><td>One</td></tr></table>",
            "To do\nOne",
            "To do",
        ),
        ("<b>To do</b><hr>One", "To do One", "To do"),
    ] {
        let mut s = open(html);
        let id = node(&s);
        s.set_node_label(0, id, new, None).unwrap();
        assert!(s.lost_label_formatting(), "{new}");
        // The words keep how they look all the same.
        let bold: String = looks(markup(&s))
            .iter()
            .filter(|l| l.1)
            .map(|l| l.0)
            .collect();
        assert_eq!(bold.trim_end(), bold_words, "{}", markup(&s));
        assert!(s.undo() && !s.lost_label_formatting());
    }
    // A word in a cell or a row of a list changes nothing else.
    for (html, new) in [
        (
            "<table><tr><td><b>A</b></td><td>12</td></tr></table>",
            "A 15",
        ),
        (
            "<ol><li>One</li><li><b>Two</b></li></ol>",
            "1. One\n2. Three",
        ),
    ] {
        let mut s = open(html);
        let id = node(&s);
        s.set_node_label(0, id, new, None).unwrap();
        let expected = html.replace("12", "15").replace("Two", "Three");
        assert_eq!(markup(&s), expected);
        assert!(!s.lost_label_formatting());
    }
}

#[test]
fn a_label_that_is_not_read_to_its_end_keeps_its_words() {
    let long = format!("<b>Start</b> {}END", "word ".repeat(1000));
    let tagged = format!("<b>Start</b> {}END", "<i></i>".repeat(3000));
    for html in [long, tagged] {
        let mut s = open(&html);
        let id = node(&s);
        assert!(s.pages()[0].nodes[0].label_is_cut());
        let old = s.pages()[0].nodes[0].label.clone();
        let edge = &s.pages()[0].edges[0];
        let (line, more) = (edge.id, edge.labels[0].id);
        let new = old.replacen('t', "", 1);
        for error in [
            s.set_node_label(0, id, new.clone(), None).unwrap_err(),
            s.set_label(0, line, None, new.clone(), None).unwrap_err(),
            s.set_label(0, line, Some(more), new, None).unwrap_err(),
        ] {
            assert!(error.is::<TooLong>(), "{error}");
        }
        assert!(!s.can_undo());
        assert_eq!(s.pages()[0].nodes[0].label, old);
        // Its direction can change.
        s.set_node_label(0, id, old, Some(true)).unwrap();
        let saved = write_drawio(&s).unwrap();
        assert_eq!(saved.matches(&escaped(&html)).count(), 3);
    }
    // One that is just as long as it may be is no problem, tags after it too.
    let full = format!("<div><b>{}</b></div>", "a".repeat(4096));
    let mut s = open(&full);
    let id = node(&s);
    assert!(!s.pages()[0].nodes[0].label_is_cut());
    s.set_node_label(0, id, "a".repeat(4095), None).unwrap();
    assert_eq!(markup(&s), full.replacen('a', "", 1));
}

#[test]
fn a_list_or_comment_that_goes_with_its_words_is_reported() {
    for html in [
        "<b>To do</b><ul><li>One</li><li>Two</li></ul>",
        "<table><tr><td>A</td><td>B</td></tr></table>",
        "<b>To do</b><!-- ask first --> <i>now</i>",
    ] {
        for new in ["", "Something else"] {
            let mut s = open(html);
            let id = node(&s);
            s.set_node_label(0, id, new, None).unwrap();
            assert_eq!(s.pages()[0].nodes[0].label, new);
            let kept = ["<ul>", "<table>", "<!--"]
                .iter()
                .all(|part| markup(&s).contains(part) == html.contains(part));
            assert!(kept || s.lost_label_formatting(), "{html} -> {new:?}");
        }
    }
}

#[test]
fn of_two_equal_rows_the_later_one_goes() {
    let html = "<b>One</b><br><i>Two</i><br>Two";
    let mut s = open(html);
    let id = node(&s);
    s.set_node_label(0, id, "One\nTwo", None).unwrap();
    assert_eq!(looks(markup(&s)), looks("<b>One</b><br><i>Two</i>"));
}

/// Any words can take the place of any others, and those that stay keep how
/// they look.
#[test]
fn any_change_keeps_the_words_and_their_looks() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut pick = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let words = [
        "طلب",
        "Order",
        "12",
        "&",
        "<x>",
        "مراجعة",
        "a",
        "naïve",
        "👩‍💻",
        "قيد",
    ];
    let tags = [
        ("", ""),
        ("<b>", "</b>"),
        ("<i>", "</i>"),
        ("<font color=\"#dd0000\">", "</font>"),
        ("<span style=\"font-size: 18px;\">", "</span>"),
        ("<a href=\"https://example.org/x\">", "</a>"),
        ("<u><b>", "</b></u>"),
    ];
    for round in 0..600 {
        let mut html = String::new();
        for i in 0..1 + pick(6) {
            if i > 0 {
                html.push_str(["<br>", " ", ", ", ""][pick(4)]);
            }
            let (open, close) = tags[pick(tags.len())];
            let word = words[pick(words.len())]
                .replace('&', "&amp;")
                .replace('<', "&lt;");
            html.push_str(&format!("{open}{word}{close}"));
        }
        if pick(3) == 0 {
            html = format!("<div style=\"text-align: left;\">{html}</div>");
        }
        let mut s = open(&html);
        let id = node(&s);
        for _ in 0..4 {
            // Something goes, and something comes.
            let old = s.pages()[0].nodes[0].label.clone();
            let before = looks(markup(&s));
            let chars: Vec<char> = old.chars().collect();
            let from = pick(chars.len() + 1);
            let to = from + pick(chars.len() - from + 1);
            let mut added = String::new();
            for _ in 0..pick(4) {
                added.push_str(words[pick(words.len())]);
                added.push_str(["\n", " ", ""][pick(3)]);
            }
            let new: String = chars[..from]
                .iter()
                .copied()
                .chain(added.chars())
                .chain(chars[to..].iter().copied())
                .collect();
            let new = new.trim_end_matches('\n');
            s.set_node_label(0, id, new, None).unwrap();
            let html_after = markup(&s).to_owned();
            assert!(!s.lost_label_formatting(), "{round}: {html} -> {new:?}");
            let after = looks(&html_after);
            let text: String = after.iter().map(|l| l.0).collect();
            assert_eq!(text, new, "{round}: {html} -> {html_after}");
            let saved = write_drawio(&s).unwrap();
            let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
            assert_eq!(again.pages()[0].nodes[0].label, new, "{round}");
            // The words before the change.
            let mut words = chars[..from].iter();
            let head = words.rposition(|c| !c.is_alphanumeric()).unwrap_or(0);
            for (a, b) in before[..head].iter().zip(&after) {
                assert!(a == b || a.0 == '\n', "{html} {old:?} -> {html_after}");
            }
        }
    }
}
