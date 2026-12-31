// SPDX-License-Identifier: MPL-2.0
//! New words in a label whose parts look different.
use rosoom_core::edit::{DiagramSession, Retype};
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
fn unsafe_table_edits_leave_history_and_all_three_labels_intact() {
    let html = "<table><tr><td><b>To do</b></td><td>One</td></tr></table>";
    let mut s = open(html);
    let id = node(&s);
    let edge = &s.pages()[0].edges[0];
    let (line, more) = (edge.id, edge.labels[0].id);
    s.set_node_label(0, id, "To do Two", None).unwrap();
    assert!(s.undo());
    let before = s.revision();
    let new = "To do\nOne";
    for error in [
        s.set_node_label(0, id, new, Some(true)).unwrap_err(),
        s.set_label(0, line, None, new.into(), Some(true))
            .unwrap_err(),
        s.set_label(0, line, Some(more), new.into(), Some(true))
            .unwrap_err(),
    ] {
        assert!(error.is::<rosoom_core::label::UnsafeEdit>());
        assert!(!error.to_string().contains("To do"));
    }
    assert_eq!(s.revision(), before);
    assert!(!s.can_undo() && !s.lost_label_formatting());
    assert_eq!(write_drawio(&s).unwrap().matches(&escaped(html)).count(), 3);
    assert!(s.redo());
    assert_eq!(markup(&s), html.replace("One", "Two"));
}

#[test]
fn escaping_pasted_text_cannot_force_a_plain_text_fallback() {
    let mut s = open(LINK);
    let id = node(&s);
    // Fits the visible text budget, but &amp; would exceed the markup budget.
    let error = s.set_node_label(0, id, "&".repeat(3500), None).unwrap_err();
    assert!(error.is::<rosoom_core::label::UnsafeEdit>());
    assert_eq!(markup(&s), LINK);
    assert!(!s.can_undo() && !s.lost_label_formatting());
}

#[test]
fn mixed_direction_link_in_a_table_survives_history_and_drawio() {
    let html = r##"<table dir="rtl"><tr><td><b>المشروع</b></td><td><span dir="ltr"><a href="https://example.org/Old"><font face="Arial" color="#cc1122" style="font-size: 17px"><i><u>Old</u></i></font></a></span><br>التالي</td></tr></table>"##;
    let mut s = open(html);
    let id = node(&s);
    let new = s.pages()[0].nodes[0].label.replace("Old", "New");
    let expected = html.replace(">Old<", ">New<");
    s.set_node_label(0, id, new.clone(), Some(true)).unwrap();
    assert_eq!(markup(&s), expected);
    assert!(s.undo());
    assert_eq!(markup(&s), html);
    assert!(s.redo());
    let saved = write_drawio(&s).unwrap();
    let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(markup(&reopened), expected);
    let n = &reopened.pages()[0].nodes[0];
    assert_eq!(n.label, new);
    assert_eq!(n.rtl, Some(true));
    assert_eq!(
        n.link_at(new.find("New").unwrap()).unwrap().1,
        "https://example.org/Old"
    );
}

#[test]
fn joining_across_a_rule_is_reported() {
    {
        let (html, new, bold_words) = ("<b>To do</b><hr>One", "To do One", "To do");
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
fn a_table_or_comment_that_goes_with_its_words_is_reported() {
    for html in [
        "<table><tr><td>A</td><td>B</td></tr></table>",
        "<b>To do</b><!-- ask first --> <i>now</i>",
    ] {
        for new in ["", "Something else"] {
            let mut s = open(html);
            let id = node(&s);
            if let Err(error) = s.set_node_label(0, id, new, None) {
                assert!(html.contains("<table>") && error.is::<rosoom_core::label::UnsafeEdit>());
                assert_eq!(markup(&s), html);
                assert!(!s.can_undo());
                continue;
            }
            assert_eq!(s.pages()[0].nodes[0].label, new);
            if html.contains("<table>") {
                assert!(markup(&s).contains("<table>"));
            }
            let kept = ["<table>", "<!--"]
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

/// One edit after the other: the text that is written, the text that is there
/// then, and the markup.
fn steps(html: &str, edits: &[(&str, &str, &str)]) {
    let mut s = open(html);
    let id = node(&s);
    for (new, reads, expected) in edits {
        s.set_node_label(0, id, *new, None).unwrap();
        assert_eq!(markup(&s), *expected, "{new:?}");
        assert_eq!(s.pages()[0].nodes[0].label, *reads, "{new:?}");
        assert!(!s.lost_label_formatting(), "{new:?}");
        let saved = write_drawio(&s).unwrap();
        let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        assert_eq!(markup(&again), *expected);
        let shown = &again.pages()[0].nodes[0].label;
        assert_eq!(shown.trim_end_matches('\n'), reads.trim_end_matches('\n'));
    }
}

#[test]
fn a_list_stays_a_list_when_its_rows_change() {
    // A new row, at its end and in the middle.
    steps(
        "<b>To do</b><ul><li>One</li><li><i>Two</i></li></ul>",
        &[
            (
                "To do\n• One\n• Two\n• ",
                "To do\n• One\n• Two\n• ",
                "<b>To do</b><ul><li>One</li><li><i>Two</i></li><li></li></ul>",
            ),
            (
                "To do\n• One\n• Two\n• Three",
                "To do\n• One\n• Two\n• Three",
                "<b>To do</b><ul><li>One</li><li><i>Two</i></li><li>Three</li></ul>",
            ),
        ],
    );
    // The numbers follow.
    steps(
        "<ol><li>One</li><li>Two</li><li><b>Three</b></li></ol>",
        &[
            (
                "1. One\n3. Three",
                "1. One\n2. Three",
                "<ol><li>One</li><li><b>Three</b></li></ol>",
            ),
            (
                "1. One\n2. \n2. Three",
                "1. One\n2. \n3. Three",
                "<ol><li>One</li><li></li><li><b>Three</b></li></ol>",
            ),
            (
                "1. One\n7. \n3. Three",
                "1. One\n2. \n3. Three",
                "<ol><li>One</li><li></li><li><b>Three</b></li></ol>",
            ),
        ],
    );
    // Rows become one, and one leaves the list.
    steps(
        "<ul><li>One</li><li>Two</li><li>Three</li></ul>",
        &[
            (
                "• One, Two\n• Three",
                "• One, Two\n• Three",
                "<ul><li>One, Two</li><li>Three</li></ul>",
            ),
            (
                "• One, Two\nThree",
                "• One, Two\nThree",
                "<ul><li>One, Two</li></ul>Three",
            ),
            ("One, Two\nThree", "One, Two\nThree", "One, Two<br>Three"),
        ],
    );
    // What is left of a mark goes with it.
    steps(
        "<ul><li>One</li><li>Two</li></ul>",
        &[("• One\n•Two", "• One\nTwo", "<ul><li>One</li></ul>Two")],
    );
    // The list ends, and the text goes on after it.
    steps(
        "<ul><li>One</li><li></li></ul>",
        &[
            ("• One\n", "• One\n", "<ul><li>One</li></ul><br>"),
            ("• One\nطلب", "• One\nطلب", "<ul><li>One</li></ul>طلب<br>"),
        ],
    );
    // The bullets are a part of the text: without them it is no list.
    steps(
        "<b>To do</b><ul><li>One</li><li>Two</li></ul>",
        &[(
            "To do: One, Two",
            "To do: One, Two",
            "<b>To do:</b> One, Two",
        )],
    );
}

#[test]
fn a_list_in_a_list_stays_there() {
    let html = "<ul><li>A<ul><li>B</li></ul></li><li>C</li></ul>";
    steps(
        html,
        &[(
            "• A\n• B\n• More\n• C",
            "• A\n• B\n• More\n• C",
            "<ul><li>A<ul><li>B</li><li>More</li></ul></li><li>C</li></ul>",
        )],
    );
    // Other words in a row do not move it.
    steps(
        html,
        &[(
            "• A\n• B\n• New",
            "• A\n• B\n• New",
            "<ul><li>A<ul><li>B</li></ul></li><li>New</li></ul>",
        )],
    );
}

#[test]
fn a_row_that_only_looks_like_one_of_a_list_stays_as_it_is() {
    let html = "1. one<br>• two<ul><li>Three</li></ul>";
    steps(
        html,
        &[(
            "1. one\n• two\n• Three\n• Four",
            "1. one\n• two\n• Three\n• Four",
            "1. one<br>• two<ul><li>Three</li><li>Four</li></ul>",
        )],
    );
}

#[test]
fn a_table_keeps_its_cells() {
    let html = "<table><tr><td>A</td><td>1</td></tr><tr><td>B</td><td>2</td></tr></table>";
    // An emptied cell stays, and a row goes as a whole.
    steps(
        html,
        &[
            (
                "A\nB 2",
                "A \nB 2",
                "<table><tr><td>A</td><td></td></tr><tr><td>B</td><td>2</td></tr></table>",
            ),
            ("B 2", "B 2", "<table><tr><td>B</td><td>2</td></tr></table>"),
        ],
    );
}

#[test]
fn the_keys_of_a_list() {
    use rosoom_core::label::{ListKey::*, list_key};
    let is = |text: &str, caret| Some((text.to_owned(), caret));
    let bullet = "• ".len();
    assert_eq!(
        list_key("• One", bullet + 3..bullet + 3, Enter),
        is("• One\n• ", 2 * bullet + 4)
    );
    assert_eq!(list_key("9. One", 4..5, Enter), is("9. O\n10. e", 9));
    assert_eq!(
        list_key("1. A\n2. ", 8..8, Enter),
        is("1. A\n", 5),
        "an empty row ends the list"
    );
    assert_eq!(list_key("1. A\n2. B", 8..8, Backspace), is("1. A\nB", 5));
    assert_eq!(list_key("1. A\n2. B", 4..4, Delete), is("1. AB", 4));
    for (text, at, key) in [
        ("One", 3, Enter),
        ("1. A", 1, Enter),
        ("1. A", 4, Backspace),
        ("1. A\nB", 4, Delete),
        ("", 0, Delete),
        ("ب", 1, Enter),
    ] {
        assert_eq!(list_key(text, at..at, key), None, "{text:?} {key:?}");
    }
}

/// What a list stands beside, or in, stays when its rows change.
#[test]
fn the_keys_of_a_list_keep_the_rest_of_the_label() {
    let one = "<b>T</b><hr><ul><li>One</li></ul>";
    let two = "<b>T</b><hr><ul><li>One</li><li>Two</li></ul>";
    let picture = r#"<img src="data:image/png;base64,AA==">"#;
    let edits = |rest: &str| {
        let with = |html: &str| html.replace("<hr>", rest);
        // A new row, at the end and between two others, and one split in two.
        steps(
            &with(one),
            &[
                (
                    "T\n• One\n• ",
                    "T\n• One\n• ",
                    &with("<b>T</b><hr><ul><li>One</li><li></li></ul>"),
                ),
                ("T\n• One\n• Two", "T\n• One\n• Two", &with(two)),
            ],
        );
        steps(
            &with(one),
            &[("T\n• One\n• Two", "T\n• One\n• Two", &with(two))],
        );
        steps(
            &with(two),
            &[(
                "T\n• One\n• T\n• wo",
                "T\n• One\n• T\n• wo",
                &with("<b>T</b><hr><ul><li>One</li><li>T</li><li>wo</li></ul>"),
            )],
        );
        // One leaves the list.
        steps(
            &with(two),
            &[(
                "T\nOne\n• Two",
                "T\nOne\n• Two",
                &with("<b>T</b><hr><div>One</div><ul><li>Two</li></ul>"),
            )],
        );
        // Two become one.
        steps(
            &with(two),
            &[(
                "T\n• OneTwo",
                "T\n• OneTwo",
                &with("<b>T</b><hr><ul><li>OneTwo</li></ul>"),
            )],
        );
    };
    for rest in ["<hr>", &format!("{picture}<br>"), "<!-- ask --><br>"] {
        edits(rest);
    }
    let cells = "<table><tr><td>A</td><td><ul><li>One</li></ul></td></tr></table>";
    let more = cells.replace("One", "One</li><li>Two");
    steps(
        cells,
        &[
            ("A \n• One\n• Two", "A \n• One\n• Two", &more),
            (
                "A \n• OneTwo",
                "A \n• OneTwo",
                &cells.replace("One", "OneTwo"),
            ),
        ],
    );
    // An empty row ends the list, and the text goes on.
    let mut s = open("<ul><li>One</li><li></li></ul><hr>End");
    let id = node(&s);
    for new in ["• One\n\nEnd", "• One\nMore\nEnd"] {
        s.set_node_label(0, id, new, None).unwrap();
        assert_eq!(s.pages()[0].nodes[0].label, new, "{}", markup(&s));
        assert!(markup(&s).contains("<hr>") && !s.lost_label_formatting());
    }
}

#[test]
fn white_space_between_the_rows_of_a_list_is_no_text() {
    for gap in ["\n", "  ", "\n    "] {
        let html = format!("<ol>{gap}<li>One</li>{gap}<li>Two</li>{gap}</ol>");
        let mut s = open(&html);
        let id = node(&s);
        assert_eq!(s.pages()[0].nodes[0].label, "1. One\n2. Two");
        s.set_node_label(0, id, "1. One\n2. Two\n3. Three", None)
            .unwrap();
        assert_eq!(s.pages()[0].nodes[0].label, "1. One\n2. Two\n3. Three");
        assert_eq!(markup(&s).matches("<ol>").count(), 1, "{}", markup(&s));
        assert_eq!(markup(&s).matches("<li>").count(), 3, "{}", markup(&s));
        assert!(!s.lost_label_formatting());
        let table = format!("<table>{gap}<tr>{gap}<td>A</td>{gap}<td>B</td>{gap}</tr></table>");
        assert_eq!(open(&table).pages()[0].nodes[0].label, "A B");
    }
}

#[test]
fn the_indent_of_the_markup_is_no_text() {
    let nested = "<ol><li>One <ul><li>x</li></ul> </li><li>Two</li></ol>";
    let indented = "<ol>&#10;  <li>&#10;    One&#10;  </li>&#10;  <li>Two</li>&#10;</ol>";
    let paragraph = "<ol><li>&#10;<p>One</p>&#10;</li><li>Two</li></ol>";
    for (html, first) in [
        (nested, "1. One \n• x"),
        (indented, "1. One"),
        (paragraph, "1. One"),
    ] {
        // As a file has it, with its line breaks as `&#10;`.
        let xml = file("@@").replace("@@", &escaped(html).replace("&amp;#10;", "&#10;"));
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let id = node(&s);
        let old = s.pages()[0].nodes[0].label.clone();
        assert_eq!(old, format!("{first}\n2. Two"));
        let kept = markup(&s).to_owned();
        assert_eq!(kept, html.replace("&#10;", "\n"));
        s.move_node(0, id, 5., 5.).unwrap();
        let saved = write_drawio(&s).unwrap();
        let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        assert_eq!(markup(&again), kept);
        let new = format!("{old}\n3. Three");
        s.set_node_label(0, id, new.clone(), None).unwrap();
        assert_eq!(s.pages()[0].nodes[0].label, new, "{}", markup(&s));
        assert_eq!(markup(&s).matches("<ol>").count(), 1, "{}", markup(&s));
        assert!(!s.lost_label_formatting(), "{}", markup(&s));
    }
    // Spaces that are typed stay, also beside the indent.
    let cell = "<table><tr><td>&#10;  A&#10;</td><td>B</td></tr></table>";
    let xml = file("@@").replace("@@", &escaped(cell).replace("&amp;#10;", "&#10;"));
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = node(&s);
    for new in ["A  B", " A  B", " A c B"] {
        s.set_node_label(0, id, new, None).unwrap();
        assert_eq!(s.pages()[0].nodes[0].label, new, "{}", markup(&s));
        assert!(markup(&s).contains("<table>") && !s.lost_label_formatting());
    }
}

#[test]
fn several_changes_at_once_keep_the_rest_of_the_label() {
    let one = "<b>T</b><hr><ul><li>One</li></ul>";
    let two = "<b>Title</b><hr><ul><li>One</li><li>Two</li></ul>";
    let new = "Title\n• One\n• Two";
    steps(one, &[(new, new, two)]);
    // Also on a connector, where all of it is written at once.
    let mut s = open(one);
    let edge = s.pages()[0].edges[0].id;
    s.set_label(0, edge, None, new.into(), None).unwrap();
    let saved = write_drawio(&s).unwrap();
    assert_eq!(saved.matches(&escaped(two)).count(), 1, "{saved}");
    assert!(!s.lost_label_formatting());
    // In a table: other words in one cell, and one more row in another.
    let cells = "<table><tr><td>A</td><td><ul><li>One</li></ul></td></tr></table>";
    let more = "<table><tr><td>Name</td><td><ul><li>One</li><li>Two</li></ul></td></tr></table>";
    let new = "Name \n• One\n• Two";
    steps(cells, &[(new, new, more)]);
}

#[test]
fn a_list_counts_from_its_own_number() {
    // A new row does not get the number that another one has set.
    steps(
        r#"<ol><li value="5">One</li></ol>"#,
        &[(
            "5. One\n6. Two",
            "5. One\n6. Two",
            r#"<ol><li value="5">One</li><li>Two</li></ol>"#,
        )],
    );
    // The list after a row that left it is a new one.
    steps(
        r#"<ol start="5"><li>A</li><li>B</li><li>C</li></ol>"#,
        &[(
            "5. A\nB\n7. C",
            "5. A\nB\n1. C",
            r#"<ol start="5"><li>A</li></ol>B<ol><li>C</li></ol>"#,
        )],
    );
    // A paragraph in a row stands beside its mark.
    steps(
        "<ul><li><p>One</p></li></ul>",
        &[(
            "• One\n• Two",
            "• One\n• Two",
            "<ul><li><p>One</p></li><li><p>Two</p></li></ul>",
        )],
    );
}

/// Spaces that were in another paragraph than the words do not cost the label
/// its markup.
#[test]
fn spaces_from_another_paragraph_keep_the_markup() {
    for (html, new) in [
        ("<div>x</div><ol><li>1</li></ol><div>•  </div>", "   "),
        ("<div>x</div><div>•• </div>", " • "),
        ("xnew<div>•  12. قيد</div>", "   12. قيد"),
        ("<div>x<br>1new1<br></div>• <div></div>", "x\n1  "),
        ("<br>• <div>•12. قيد  </div>", "\n . قيد  "),
        ("x<div>•  <b>One</b> two</div>", "   One two"),
    ] {
        let mut s = open(html);
        let id = node(&s);
        s.set_node_label(0, id, new, None).unwrap();
        assert_eq!(s.pages()[0].nodes[0].label, new, "{html}");
        let mut t = TextBox::default();
        rich(&mut t, markup(&s));
        assert_eq!(t.text, new, "{html} -> {}", markup(&s));
        assert!(!s.lost_label_formatting(), "{html} -> {}", markup(&s));
        let bold = |html: &str| html.contains("<b>One</b>");
        assert_eq!(bold(markup(&s)), bold(html), "{}", markup(&s));
    }
}

/// Spaces and empty rows beside a list that is alone in a row of another one.
#[test]
fn a_row_with_only_a_list_can_be_changed() {
    let middle = "<p style=\"text-align:left\">Top</p><ul><li>A</li><li><ul><li>B</li></ul></li><li>C</li></ul>";
    let first = "<ul><li><ul><li>B</li></ul></li><li>C</li></ul>";
    let last = "<ul><li>A</li><li><ul><li>B</li></ul></li></ul>";
    let line = "<b>T</b><hr><ul><li><ul><li>B</li></ul></li></ul>";
    let gap = "<b>T</b><hr><ul><li>  <ul><li>B</li></ul></li></ul>";
    let indented = "<b>T</b><hr><ul>\n  <li>\n    One\n  </li>\n  <li>\n    Two\n  </li>\n</ul>";
    for (html, new, rows) in [
        (middle, "Top\n\n•  \n• B\n• C", 3),
        (middle, "Top\n• A\n•  \n• B\n• C", 4),
        (middle, "Top\n• A\n• new\n• B\n• C", 4),
        (middle, "Top\n• A\n\n• B\n• C", 3),
        (first, "•  \n• B\n• C", 3),
        (first, "\n• B\n• C", 2),
        (first, "x\n• \n• B\n• C", 3),
        (last, "• A\n•  \n• B", 3),
        (last, "• A\n•   \n• B", 3),
        (last, "•  \n• \n• B", 3),
        ("<ul><li></li><li>A</li></ul>", "•  \n• A", 2),
        ("<ul><li>One <ul><li>B</li></ul></li></ul>", "•  \n• B", 2),
        ("<ul><li><p>One</p></li></ul>", "• \nOne", 1),
        (line, "T\n•  \n• B", 2),
        (line, "T\n• new\n• B", 2),
        (gap, "T\n• new\n• B", 2),
        (indented, "T\n• OneTwo", 1),
        (indented, "T\nOne\n• Two", 1),
        (indented, "T\n• One\n• \n• Two", 3),
    ] {
        let xml = file(html).replace('\n', "&#10;");
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let id = node(&s);
        s.set_node_label(0, id, new, None).unwrap();
        let now = markup(&s);
        assert_eq!(s.pages()[0].nodes[0].label, new, "{html} -> {now}");
        let mut t = TextBox::default();
        rich(&mut t, now);
        assert_eq!(t.text, new, "{html} -> {now}");
        assert_eq!(now.matches("<li>").count(), rows, "{html} -> {now}");
        assert_eq!(now.contains("<hr>"), html.contains("<hr>"), "{now}");
        assert_eq!(now.contains("text-align"), html.contains("text-align"));
        assert!(!s.lost_label_formatting(), "{html} -> {now}");
    }
}

/// Whatever is written over a list, nothing of it goes without a word.
#[test]
fn any_change_of_a_list_keeps_its_words() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut pick = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let labels = [
        "<b>Title</b><ul><li>One</li><li><i>Two</i></li><li>Three</li></ul>after",
        "<ol><li>طلب</li><li><b>Order</b> 12</li></ol>",
        "<p style=\"text-align:left\">Top</p><ul><li>A<ul><li>B</li></ul></li><li>C</li></ul>",
        "<div>x</div><ol><li>1</li></ol><div>• y</div>",
    ];
    let added = ["", "\n", "\n• ", "\n3. ", "new", " ", "• ", "12. قيد"];
    let words = |s: &str| -> String { s.chars().filter(|c| c.is_alphabetic()).collect() };
    let mut wrong = Vec::new();
    for round in 0..800 {
        let html = labels[round % labels.len()];
        let mut s = open(html);
        let id = node(&s);
        for _ in 0..5 {
            let old: Vec<char> = s.pages()[0].nodes[0].label.chars().collect();
            let from = pick(old.len() + 1);
            let to = from + pick((old.len() - from).min(8) + 1);
            let new: String = old[..from]
                .iter()
                .copied()
                .chain(added[pick(added.len())].chars())
                .chain(old[to..].iter().copied())
                .collect();
            let before = markup(&s).to_owned();
            s.set_node_label(0, id, new.clone(), None).unwrap();
            let label = s.pages()[0].nodes[0].label.clone();
            let mut check = |fine: bool, what: &str| {
                if !fine {
                    wrong.push(format!("{what}: {before} -> {new:?}: {}", markup(&s)));
                }
            };
            check(words(&label) == words(&new), "words");
            // The file has the text that is shown.
            let mut t = TextBox::default();
            rich(&mut t, markup(&s));
            check(t.text == label.trim_end_matches('\n'), "file");
            // Without a list, a paragraph that is joined with text outside it
            // goes, and that is said.
            let quiet = !s.lost_label_formatting() || !before.contains("<li");
            check(quiet, "lost");
        }
    }
    let first = &wrong[..wrong.len().min(20)];
    assert!(first.is_empty(), "{}: {first:#?}", wrong.len());
}

#[test]
fn ordered_markers_follow_html_counters() {
    for (attrs, expected) in [
        ("start='-2'", "-2. X\n-1. Y\n0. Z"),
        ("reversed start='0'", "0. X\n-1. Y\n-2. Z"),
        ("reversed", "3. X\n2. Y\n1. Z"),
        ("type='a' start='26'", "z. X\naa. Y\nab. Z"),
        ("type='A'", "A. X\nB. Y\nC. Z"),
        ("type='i' start='4'", "iv. X\nv. Y\nvi. Z"),
        ("type='I' reversed start='10'", "X. X\nIX. Y\nVIII. Z"),
    ] {
        let s = open(&format!("<ol {attrs}><li>X</li><li>Y</li><li>Z</li></ol>"));
        assert_eq!(s.pages()[0].nodes[0].label, expected);
    }
}

#[test]
fn deleting_across_list_rows_keeps_rich_siblings() {
    for rest in [
        "<hr>",
        r#"<img src="x"><br>"#,
        "<table><tr><td>T</td></tr></table>",
    ] {
        let mut s = open(&format!(
            "{rest}<ul><li>One</li><li>Two</li><li>Three</li><li>Four</li></ul>"
        ));
        let n = &s.pages()[0].nodes[0];
        let mut new = n.label.clone();
        new.replace_range(new.find("ne").unwrap()..new.find("ur").unwrap(), "");
        s.set_node_label(0, n.id, new, None).unwrap();
        assert_eq!(markup(&s), format!("{rest}<ul><li>Our</li></ul>"));
        assert!(!s.lost_label_formatting());
    }
}

#[test]
fn replacing_a_marker_with_words_keeps_the_typed_prefix() {
    for (html, new) in [
        ("<ol><li>Order</li></ol>", "new. Order"),
        ("<div>x</div><ol><li>1</li></ol>", "xnew. 1"),
        ("<ol type='a'><li>One</li></ol>", "note. One"),
        ("<ol type='I'><li value='4'>Four</li></ol>", "IX. Four"),
        ("<ol><li>One</li><li>Two</li></ol>", "1. One\nnew. Two"),
    ] {
        let mut s = open(html);
        s.set_node_label(0, node(&s), new, None).unwrap();
        assert_eq!(s.pages()[0].nodes[0].label, new, "{}", markup(&s));
        let saved = write_drawio(&s).unwrap();
        let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        assert_eq!(again.pages()[0].nodes[0].label, new);
    }
}

#[test]
fn edits_keep_generated_letter_and_roman_markers() {
    steps(
        "<ol type='a' start='26'><li>X</li><li>Y</li></ol>",
        &[(
            "z. X\naa. Yes",
            "z. X\naa. Yes",
            "<ol type='a' start='26'><li>X</li><li>Yes</li></ol>",
        )],
    );
    steps(
        "<ol type='I' reversed><li value='9'>X</li><li>Y</li></ol>",
        &[(
            "IX. X\nVIII. Yes",
            "IX. X\nVIII. Yes",
            "<ol type='I' reversed><li value='9'>X</li><li>Yes</li></ol>",
        )],
    );
}

/// The words, and those of them that are underlined.
fn underlined(html: &str) -> (String, String) {
    let mut t = TextBox::default();
    rich(&mut t, html);
    let lines = t.runs.iter().filter(|r| r.underline);
    let under = lines.map(|r| &t.text[r.range.clone()]).collect();
    (t.text, under)
}

#[test]
fn every_way_to_write_a_look_is_read() {
    let first = |html: &str| looks(html)[0];
    for html in [
        r#"<span style="font-weight: bolder;">a</span>"#,
        r#"<span style="font-weight: 650;">a</span>"#,
        "<h1>a</h1>",
        "<h6>a</h6>",
    ] {
        assert!(first(html).1, "{html}");
    }
    assert!(!first(r#"<span style="font-weight: 500;">a</span>"#).1);
    assert!(!first(r#"<h2><span style="font-weight: normal;">a</span></h2>"#).1);
    assert!(first(r#"<span style="font-style: oblique 10deg;">a</span>"#).2);
    for html in [
        "x <ins>line</ins>",
        r#"x <span style="text-decoration-line: underline;">line</span>"#,
        r#"x <span style="text-decoration: underline dotted red;">line</span>"#,
    ] {
        assert_eq!(underlined(html), ("x line".into(), "line".into()), "{html}");
    }
}

#[test]
fn a_heading_is_a_line_of_its_own() {
    for (html, words) in [
        ("<h1>Title</h1>words", "Title\nwords"),
        ("words<h3>Title</h3>", "words\nTitle"),
        ("<h2>One</h2><h2>Two</h2>", "One\nTwo"),
        ("<h1>Title</h1>\n<p>words</p>", "Title\nwords"),
    ] {
        assert_eq!(underlined(html).0, words, "{html}");
    }
}

#[test]
fn a_look_can_be_taken_back_however_it_was_written() {
    for (html, change) in [
        ("<h1>Title</h1>", Retype::Bold(false)),
        ("<ins>Title</ins>", Retype::Underline(false)),
        (
            r#"<span style="text-decoration-line: underline;">Title</span>"#,
            Retype::Underline(false),
        ),
    ] {
        let mut s = open(html);
        let id = node(&s);
        let whole = 0.."Title".len();
        assert!(
            s.retype_words(0, id, whole, &change).unwrap(),
            "nothing changed in {html}"
        );
        let left = markup(&s);
        assert!(looks(left).iter().all(|look| !look.1), "{html}: {left}");
        assert_eq!(underlined(left).1, "", "{html}: {left}");
        assert_eq!(s.pages()[0].nodes[0].label, "Title");
    }
}

#[test]
fn an_edit_and_a_save_keep_the_look_of_the_other_words() {
    let html = concat!(
        r##"<b>Risk</b> <i>review</i><br><font color="#cc0000"><u>late</u></font>"##,
        r##"<div><ins>since</ins> <span style="color: rgb(0, 128, 0);">May</span></div>"##,
    );
    let mut s = open(html);
    let id = node(&s);
    let old = s.pages()[0].nodes[0].label.clone();
    s.set_node_label(0, id, old.replace("May", "June"), None)
        .unwrap();
    let changed = html.replace("May", "June");
    assert_eq!(markup(&s), changed);
    let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    assert_eq!(markup(&again), changed);
    assert_eq!(looks(markup(&again)), looks(&changed));
}
