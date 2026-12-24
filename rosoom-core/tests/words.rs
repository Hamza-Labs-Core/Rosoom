// SPDX-License-Identifier: MPL-2.0
//! Another look for a part of a label, and lists and links in it.
use rosoom_core::{
    Box2,
    edit::{DiagramSession, NodeKind, Retype},
    write::write_drawio,
};
use std::ops::Range;

const RED: [u8; 4] = [200, 10, 20, 255];

fn open(html: &str, style: &str) -> DiagramSession {
    let value = html
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\n', "&#10;");
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" vertex="1" parent="1" value="{value}" style="html=1;whiteSpace=wrap;{style}"><mxGeometry x="100" y="100" width="240" height="120" as="geometry"/></mxCell></root></mxGraphModel>"#
    );
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

fn label(s: &DiagramSession) -> &str {
    &s.pages()[0].nodes[0].label
}

fn markup(s: &DiagramSession) -> &str {
    s.pages()[0].nodes[0].html_label.as_deref().unwrap_or("")
}

fn find(s: &DiagramSession, words: &str) -> Range<usize> {
    let start = label(s).find(words).expect("no such words");
    start..start + words.len()
}

fn retype(s: &mut DiagramSession, words: &str, change: Retype) -> bool {
    let (id, range) = (s.pages()[0].nodes[0].id, find(s, words));
    s.retype_words(0, id, range, &change).unwrap()
}

/// What these words look like now: bold, italic, underlined, size, color.
fn look(s: &DiagramSession, words: &str) -> (bool, bool, bool, f32, [u8; 4]) {
    let face = s.pages()[0].nodes[0].typeface_at(&find(s, words)).unwrap();
    (
        face.bold,
        face.italic,
        face.underline,
        face.size,
        face.color,
    )
}

#[test]
fn only_the_selected_words_change() {
    let html = "<div>Big news today</div>";
    let mut s = open(html, "");
    let before = write_drawio(&s).unwrap();
    assert!(retype(&mut s, "news", Retype::Bold(true)));
    assert_eq!(markup(&s), "<div>Big <b>news</b> today</div>");
    assert!(look(&s, "news").0 && !look(&s, "Big").0 && !look(&s, "today").0);
    // Part of them, and what is around them stays.
    assert!(retype(&mut s, "ws to", Retype::Color(RED)));
    assert_eq!(look(&s, "ws").4, RED);
    assert_ne!(look(&s, "ne").4, RED);
    assert!(look(&s, "ws").0 && !look(&s, "to").0);
    let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    assert_eq!(markup(&again), markup(&s));
    assert_eq!(label(&again), "Big news today");
    // Each change is one step back, and then the file is what it was.
    assert!(s.undo() && s.undo() && !s.can_undo());
    assert_eq!(write_drawio(&s).unwrap(), before);
    // On and off again leaves nothing behind.
    retype(&mut s, "news", Retype::Bold(true));
    retype(&mut s, "news", Retype::Bold(false));
    assert_eq!(markup(&s), html);
}

#[test]
fn words_lose_what_the_whole_label_has() {
    // From the shape, from a paragraph, and in Arabic.
    for (html, style, words) in [
        ("One two three", "fontStyle=1;", "two"),
        (
            "<div style=\"font-weight: bold;\">One two three</div>",
            "",
            "two",
        ),
        ("<b>طلب رقم 12</b>", "", "رقم"),
    ] {
        let mut s = open(html, style);
        let all = label(&s).to_owned();
        assert!(retype(&mut s, words, Retype::Bold(false)), "{html}");
        assert_eq!(label(&s), all);
        for other in all.split(' ') {
            assert_eq!(look(&s, other).0, other != words, "{other}: {}", markup(&s));
        }
        let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
        assert!(!look(&again, words).0);
    }
}

#[test]
fn a_plain_label_takes_a_look_too() {
    let mut s = DiagramSession::new_blank(900., 600.).unwrap();
    let id = s
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(100., 100., 200., 100.),
            "a < b & c",
        )
        .unwrap();
    assert!(retype(&mut s, "b", Retype::Italic(true)));
    assert_eq!(label(&s), "a < b & c");
    assert!(look(&s, "b").1 && !look(&s, "a").1);
    // The same again is no change, and all words are the whole label.
    assert!(!retype(&mut s, "b", Retype::Italic(true)));
    assert!(retype(&mut s, "a < b & c", Retype::Size(20.)));
    assert_eq!(look(&s, "c").3, 20.);
    // Too much is refused, and nothing changes.
    let now = markup(&s).to_owned();
    assert!(s.retype_words(0, id, 0..1, &Retype::Size(9000.)).is_err());
    assert_eq!(markup(&s), now);
}

#[test]
fn a_link_on_some_words() {
    let mut s = open("See the plan now", "");
    let id = s.pages()[0].nodes[0].id;
    let words = find(&s, "the plan");
    let url = "https://example.org/a?b=1&c=2";
    assert!(s.link_words(0, id, words.clone(), Some(url)).unwrap());
    let node = &s.pages()[0].nodes[0];
    assert_eq!(node.link_at(words.start + 2), Some((words.clone(), url)));
    assert_eq!(node.link_at(0), None);
    let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    let node = &again.pages()[0].nodes[0];
    assert_eq!(node.link_at(words.start + 2), Some((words.clone(), url)));
    // Without a selection it is the link under the caret.
    let at = words.start + 1;
    assert!(s.link_words(0, id, at..at, None).unwrap());
    assert_eq!(s.pages()[0].nodes[0].link_at(at), None);
    for bad in ["javascript:alert(1)", "file:///etc/passwd", "https://a b"] {
        assert!(s.link_words(0, id, words.clone(), Some(bad)).is_err());
    }
}

#[test]
fn rows_become_a_list_and_rows_again() {
    let mut s = open("<b>To do</b><br>One<br>Two", "");
    let id = s.pages()[0].nodes[0].id;
    let rows = find(&s, "One\nTwo");
    assert!(s.list_words(0, id, rows, false).unwrap());
    assert_eq!(label(&s), "To do\n• One\n• Two");
    assert!(look(&s, "To do").0 && !look(&s, "One").0);
    let range = find(&s, "One");
    assert_eq!(s.pages()[0].nodes[0].lists_at(&range), (true, false));
    // Bullets become numbers.
    let rows = find(&s, "One\n• Two");
    s.list_words(0, id, rows, true).unwrap();
    assert_eq!(label(&s), "To do\n1. One\n2. Two");
    let rows = find(&s, "One\n2. Two");
    s.list_words(0, id, rows, true).unwrap();
    assert_eq!(label(&s), "To do\nOne\nTwo");
    assert!(!markup(&s).contains("<li") && !s.lost_label_formatting());
    // A line in the label would go for it, so it is refused.
    let mut s = open("<b>A</b><hr>One", "");
    let id = s.pages()[0].nodes[0].id;
    assert!(s.list_words(0, id, 0..6, false).is_err());
    assert_eq!(markup(&s), "<b>A</b><hr>One");
    assert!(!s.can_undo());
}

#[test]
fn the_indent_of_the_markup_stays_where_it_is() {
    let html = "<ul>\n  <li>\n    One two\n  </li>\n</ul>";
    let mut s = open(html, "");
    assert_eq!(label(&s), "• One two");
    assert!(retype(&mut s, "two", Retype::Bold(true)));
    assert_eq!(markup(&s), html.replace("two", "<b>two</b>"));
    assert_eq!(label(&s), "• One two");
}

#[test]
fn a_line_through_the_words_stays_when_the_one_under_them_changes() {
    let through = r#"<span style="text-decoration: line-through;">One two</span>"#;
    let both = r#"<span style="text-decoration: underline line-through;">One two</span>"#;
    // Some of the words.
    let mut s = open(through, "");
    assert!(retype(&mut s, "two", Retype::Underline(true)));
    let now = markup(&s);
    assert!(now.contains("<u>") && !now.contains("underline"), "{now}");
    let node = &s.pages()[0].nodes[0];
    assert!(!node.typeface_at(&(0..3)).unwrap().underline);
    let spans = now.matches("<span").count();
    assert_eq!(now.matches("line-through").count(), spans, "{now}");
    let mut s = open(both, "");
    assert!(retype(&mut s, "two", Retype::Underline(false)));
    let now = markup(&s).to_owned();
    assert!(now.contains("line-through;\">two</span>"), "{now}");
    assert_eq!(now.matches("underline").count(), 1, "{now}");
    // All of them.
    for (html, on) in [(through, true), (both, false), (both, true)] {
        let mut s = open(html, "");
        let id = s.pages()[0].nodes[0].id;
        s.retype_words(0, id, 0..0, &Retype::Underline(on)).unwrap();
        assert!(markup(&s).contains("line-through"), "{}", markup(&s));
        assert!(!markup(&s).contains("underline"), "{}", markup(&s));
        let face = s.pages()[0].nodes[0].typeface_at(&(0..0)).unwrap();
        assert_eq!(face.underline, on);
    }
    // A paragraph keeps its own.
    let html = r#"<p style="text-decoration: underline line-through;">One two</p>"#;
    let mut s = open(html, "");
    assert!(retype(&mut s, "two", Retype::Underline(false)));
    let now = markup(&s);
    assert!(
        now.starts_with(r#"<p style="text-decoration: line-through;">"#),
        "{now}"
    );
    assert_eq!(now.matches("line-through").count(), 1, "{now}");
}

#[test]
fn a_plain_label_with_bold_words_is_the_same_after_saving() {
    for style in ["", "html=0;"] {
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n" vertex="1" parent="1" value="5 &lt; 7 &amp;amp;&#10;رقم  8" style="{style}whiteSpace=wrap;"><mxGeometry x="100" y="100" width="240" height="120" as="geometry"/></mxCell></root></mxGraphModel>"#
        );
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let text = "5 < 7 &amp;\nرقم  8";
        assert_eq!(label(&s), text);
        assert!(retype(&mut s, "7", Retype::Bold(true)));
        assert_eq!(label(&s), text);
        let saved = write_drawio(&s).unwrap();
        assert!(
            saved.contains("html=1") && !saved.contains("html=0"),
            "{saved}"
        );
        let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        let (a, b) = (&s.pages()[0].nodes[0], &again.pages()[0].nodes[0]);
        assert_eq!((&a.label, &a.html_label), (&b.label, &b.html_label));
        for words in ["5", "7", "رقم"] {
            let range = find(&s, words);
            assert_eq!(a.typeface_at(&range), b.typeface_at(&range), "{words}");
        }
        assert!(look(&again, "7").0 && !look(&again, "5").0);
    }
}

#[test]
fn a_turned_shape_holds_what_is_in_it() {
    let s = open("One", "rotation=90;");
    let n = &s.pages()[0].nodes[0];
    // 240 by 120 around 220, 160, and upright now.
    assert!(n.contains_point(220., 270.) && !n.contains_point(330., 160.));
}
