// SPDX-License-Identifier: MPL-2.0
//! The letters of labels: what one change does to many, what the file says,
//! and what stays as it was.
use rosoom_core::{
    Align, Anchor, Box2,
    edit::{
        DiagramSession, Lettering, NodeKind, Place, Port, Repaint, Retype, RouteKind, Terminal,
    },
    write::write_drawio,
};

const RED: [u8; 4] = [200, 10, 20, 255];

fn reopen(s: &DiagramSession) -> DiagramSession {
    DiagramSession::from_drawio(write_drawio(s).unwrap().as_bytes()).unwrap()
}

/// Two shapes and a line between them with two labels.
fn drawing() -> (DiagramSession, Vec<Lettering>) {
    let mut s = DiagramSession::new_blank(1200., 900.).unwrap();
    let nodes = [(NodeKind::Rectangle, 100.), (NodeKind::TextBox, 500.)].map(|(kind, x)| {
        s.add_node(0, kind, Box2::new(x, 100., 160., 80.), "Order طلب 7")
            .unwrap()
    });
    let [a, b] = nodes.map(|id| Terminal::Node(id, Port::Floating));
    let e = s.connect(0, 0, a, b, RouteKind::Straight, "Yes").unwrap();
    let place = Place {
        along: 0.6,
        ..Place::default()
    };
    let more = s.add_label(0, e, place, "نعم").unwrap();
    let mut all: Vec<_> = nodes.map(Lettering::Shape).to_vec();
    all.extend([Lettering::Line(e, None), Lettering::Line(e, more)]);
    (s, all)
}

/// The same labels after opening a file again, where the numbers are new.
fn opened(s: &DiagramSession) -> Vec<Lettering> {
    let page = &s.pages()[0];
    let mut all: Vec<_> = page.nodes.iter().map(|n| Lettering::Shape(n.id)).collect();
    for e in &page.edges {
        all.push(Lettering::Line(e.id, None));
        all.extend(e.labels.iter().map(|l| Lettering::Line(e.id, Some(l.id))));
    }
    all
}

#[test]
fn many_labels_change_in_one_step_and_survive_a_file() {
    let (mut s, all) = drawing();
    let before = s.pages()[0].clone();
    let changes = [
        Retype::Font("Times New Roman".into()),
        Retype::Size(22.),
        Retype::Bold(true),
        Retype::Italic(true),
        Retype::Underline(true),
        Retype::Color(RED),
        Retype::Align(Align::Right),
        Retype::Anchor(Anchor::Top),
    ];
    assert!(s.retype(0, &all, &changes).unwrap());
    assert!(!s.retype(0, &all, &changes).unwrap(), "nothing new");
    let again = reopen(&s);
    assert!(!again.import_simplified());
    for (doc, labels) in [(&s, &all), (&again, &opened(&again))] {
        assert_eq!(labels.len(), 4);
        for whose in labels {
            let t = doc.pages()[0].typeface(*whose).unwrap();
            assert_eq!((t.font.as_str(), t.size), ("Times New Roman", 22.));
            assert_eq!((t.bold, t.italic, t.underline), (true, true, true));
            assert_eq!(t.color, RED);
            let align = matches!(whose, Lettering::Shape(_)).then_some((Align::Right, Anchor::Top));
            assert_eq!(t.align, align);
        }
    }
    let off = [
        Retype::Bold(false),
        Retype::Italic(false),
        Retype::Underline(false),
    ];
    assert!(s.retype(0, &all, &off).unwrap());
    for whose in &all {
        let t = s.pages()[0].typeface(*whose).unwrap();
        assert_eq!((t.bold, t.italic, t.underline), (false, false, false));
    }
    s.undo();
    s.undo();
    assert_eq!(s.pages()[0], before);
}

#[test]
fn a_title_keeps_its_second_line_and_a_bold_label_gets_none() {
    let mut s = DiagramSession::new_blank(1200., 900.).unwrap();
    let id = s
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(0., 0., 200., 90.),
            "A\nB",
        )
        .unwrap();
    assert!(s.pages()[0].nodes[0].headline);
    let texts = |s: &DiagramSession| {
        let page = s.pages()[0].lower().unwrap();
        fn count(items: &[rosoom_core::Item]) -> usize {
            items
                .iter()
                .map(|i| match i {
                    rosoom_core::Item::Text(_) => 1,
                    rosoom_core::Item::Group { items, .. } => count(items),
                    _ => 0,
                })
                .sum()
        }
        count(&page.items)
    };
    assert_eq!(texts(&s), 2);
    s.retype(0, &[Lettering::Shape(id)], &[Retype::Bold(false)])
        .unwrap();
    assert_eq!((texts(&s), texts(&reopen(&s))), (2, 2));

    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="A&#10;B" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry width="200" height="90" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = Lettering::Shape(s.pages()[0].nodes[0].id);
    s.retype(0, &[id], &[Retype::Bold(true)]).unwrap();
    assert_eq!((texts(&s), texts(&reopen(&s))), (1, 1));
    assert!(
        reopen(&s).pages()[0]
            .typeface(opened(&reopen(&s))[0])
            .unwrap()
            .bold
    );
}

const RICH: &str = r##"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="&lt;b&gt;Pay &lt;font color=&quot;#ff0000&quot; style=&quot;font-size: 20px&quot;&gt;now&lt;/font&gt;&lt;/b&gt;" style="rounded=0;html=1;mine=1;" vertex="1" parent="1"><mxGeometry x="10" y="10" width="200" height="90" as="geometry"/></mxCell><mxCell id="b" value="&lt;i&gt;Other&lt;/i&gt;" style="ellipse;html=1;align=left;" vertex="1" parent="1"><mxGeometry x="300" y="10" width="200" height="90" as="geometry"/></mxCell></root></mxGraphModel>"##;

#[test]
fn formatting_inside_a_label_gives_way_to_the_same_kind_only() {
    let mut s = DiagramSession::from_drawio(RICH.as_bytes()).unwrap();
    let a = Lettering::Shape(s.pages()[0].nodes[0].id);
    assert!(s.pages()[0].typeface(a).unwrap().bold, "all of it is bold");
    s.retype(0, &[a], &[Retype::Bold(false)]).unwrap();
    assert!(!s.pages()[0].typeface(a).unwrap().bold);
    let saved = write_drawio(&s).unwrap();
    assert!(!saved.contains("&lt;b&gt;"));
    assert!(saved.contains("#ff0000") && saved.contains("20px"));
    assert!(saved.contains("mine=1") && saved.contains("html=1"));
    let other = |xml: &str| {
        let start = xml.find("<mxCell id=\"b\"").unwrap();
        xml[start..start + xml[start..].find("</mxCell>").unwrap()].to_owned()
    };
    assert_eq!(other(&saved), other(RICH), "the other shape stays");
    s.retype(0, &[a], &[Retype::Size(30.), Retype::Color(RED)])
        .unwrap();
    let saved = write_drawio(&s).unwrap();
    assert!(!saved.contains("#ff0000") && !saved.contains("20px"));
    let t = reopen(&s).pages()[0]
        .typeface(opened(&reopen(&s))[0])
        .unwrap();
    assert_eq!((t.size, t.color), (30., RED));
    assert_eq!(s.pages()[0].nodes[0].label, "Pay now");
}

#[test]
fn wrong_values_change_nothing() {
    let (mut s, all) = drawing();
    let before = s.revision();
    for bad in [
        Retype::Size(0.),
        Retype::Size(f32::NAN),
        Retype::Size(1000.),
        Retype::Font("a;image=x".into()),
        Retype::Font(" ".into()),
        Retype::Font("x".repeat(200)),
    ] {
        assert!(s.retype(0, &all, &[bad]).is_err());
    }
    assert!(
        s.retype(0, &[Lettering::Shape(9999)], &[Retype::Bold(true)])
            .is_err()
    );
    assert!(s.retype(5, &all, &[Retype::Bold(true)]).is_err());
    assert_eq!(s.revision(), before);
}

#[test]
fn web_fonts_follow_only_the_original_family() {
    let xml = r#"<mxGraphModel>
  <root>
    <mxCell id="0"/><mxCell id="1" parent="0"/>
    <mxCell id="box" parent="1" vertex="1" value="Box" style="childLayout=stackLayout;horizontalStack=0;FONT"><mxGeometry width="120" height="60" as="geometry"/></mxCell>
    <mxCell id="row" parent="box" vertex="1" value="Row" style="text;FONT"><mxGeometry y="30" width="120" height="30" as="geometry"/></mxCell>
    <mxCell id="line" parent="1" edge="1" value="Line" style="FONT"><mxGeometry relative="1" as="geometry"><mxPoint x="10" y="100" as="sourcePoint"/><mxPoint x="250" y="100" as="targetPoint"/></mxGeometry></mxCell>
    <mxCell id="more" parent="line" vertex="1" value="More" style="edgeLabel;FONT"><mxGeometry x="0.5" relative="1" as="geometry"/></mxCell>
  </root>
</mxGraphModel>"#.replace("FONT", "fontFamily=Web;fontSource=https://example.org/font.woff;custom=keep;");
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let labels = opened(&s);
    assert_eq!(labels.len(), 4);
    s.retype(0, &labels, &[Retype::Font("Web".into()), Retype::Size(19.)])
        .unwrap();
    let before = write_drawio(&s).unwrap();
    assert_eq!(before.matches("fontSource=").count(), 4);
    for label in &labels {
        s.retype(0, &[*label], &[Retype::Font("Local".into())])
            .unwrap();
        assert_eq!(write_drawio(&s).unwrap().matches("fontSource=").count(), 3);
        assert!(s.undo());
    }
    s.retype(0, &labels, &[Retype::Font("Local".into())])
        .unwrap();
    let after = write_drawio(&s).unwrap();
    assert!(!after.contains("fontSource="));
    assert_eq!(after.matches("custom=keep").count(), 4);
    assert!(after.contains("<mxGraphModel>\n  <root>\n    "));
    let again = reopen(&s);
    assert_eq!(
        again.pages()[0]
            .typefaces(&opened(&again))
            .iter()
            .filter(|t| t.font == "Local")
            .count(),
        4
    );
    assert!(s.undo());
    assert_eq!(write_drawio(&s).unwrap(), before);
    assert!(s.redo());
    assert_eq!(write_drawio(&s).unwrap(), after);
}

/// A connector with two labels, of which some letters look different.
fn formatted(own: &str, more: &str) -> DiagramSession {
    let value = |html: &str| html.replace('<', "&lt;").replace('>', "&gt;");
    let file = format!(
        r##"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" value="{}" style="html=1;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="20" y="20" as="sourcePoint"/><mxPoint x="420" y="20" as="targetPoint"/></mxGeometry></mxCell><mxCell id="l" value="{}" style="edgeLabel;html=1;" vertex="1" connectable="0" parent="e"><mxGeometry x="0.6" relative="1" as="geometry"/></mxCell></root></mxGraphModel>"##,
        value(own),
        value(more)
    );
    DiagramSession::from_drawio(file.as_bytes()).unwrap()
}

#[test]
fn the_formatting_of_a_connectors_labels_can_be_read_and_compared() {
    use std::hash::{DefaultHasher, Hasher};
    let sum = |s: &DiagramSession| {
        let mut all = DefaultHasher::new();
        s.pages()[0].edges[0].hash_label_format(&mut all);
        all.finish()
    };
    let (own, more) = ("Pay now", "نعم 7");
    let plain = formatted(own, more);
    let labels = [
        ("Pay <b>now</b>", more),
        ("<b>Pay</b> now", more),
        ("Pay <i>now</i>", more),
        ("Pay <u>now</u>", more),
        ("Pay <font color='#ff0000'>now</font>", more),
        ("Pay <font color='#0000ff'>now</font>", more),
        ("Pay <font style='font-size: 20px'>now</font>", more),
        ("Pay <font face='Courier New'>now</font>", more),
        (own, "<b>نعم</b> 7"),
        (own, "نعم <b>7</b>"),
        ("Pay now<hr>", more),
    ];
    let mut known = vec![sum(&plain)];
    for (own, more) in labels {
        let s = formatted(own, more);
        let edge = &s.pages()[0].edges[0];
        assert_eq!((edge.label.trim(), edge.labels.len()), ("Pay now", 1));
        let this = sum(&s);
        assert!(!known.contains(&this), "{own} | {more}");
        known.push(this);
        assert_eq!(this, sum(&formatted(own, more)), "{own} | {more}");
        assert_eq!(this, sum(&reopen(&s)), "after a save: {own} | {more}");
    }

    // Which letters they are, for each label.
    let s = formatted("Pay <b>now</b>", "نعم <font color='#ff0000'>7</font>");
    let edge = &s.pages()[0].edges[0];
    let of = |label| edge.label_format(label).unwrap();
    let bold = of(None).runs.iter().find(|r| r.bold).unwrap();
    assert_eq!(&edge.label[bold.range.clone()], "now");
    let one = edge.labels[0].id;
    let red = of(Some(one)).runs.iter();
    let mut red = red.filter(|r| r.color == Some([255, 0, 0, 255]));
    assert_eq!(&edge.labels[0].text[red.next().unwrap().range.clone()], "7");
    assert!(!of(None).inside.rule);
    assert!(edge.label_format(Some(one + 1000)).is_none());
    let ruled = formatted("Pay now<hr>", more);
    let ruled = ruled.pages()[0].edges[0].label_format(None).unwrap().inside;
    assert!(ruled.rule);
}

#[test]
fn many_shapes_are_painted_in_one_step() {
    let mut s = DiagramSession::new_blank(4000., 4000.).unwrap();
    let mut ids = Vec::new();
    for i in 0..512 {
        let (x, y) = ((i % 25) as f32 * 150., (i / 25) as f32 * 90.);
        let place = Box2::new(x, y, 120., 60.);
        ids.push(s.add_node(0, NodeKind::Rectangle, place, "طلب").unwrap());
    }
    let before = s.pages()[0].clone();
    let changes = [
        Repaint::Fill(Some(RED)),
        Repaint::Stroke([1, 2, 3, 255]),
        Repaint::Width(4.),
        Repaint::Ink([255; 4]),
    ];
    assert!(s.repaint(0, &ids, &changes).unwrap());
    assert!(!s.repaint(0, &ids, &changes).unwrap(), "nothing new");
    for doc in [&s, &reopen(&s)] {
        assert_eq!(doc.pages()[0].nodes.len(), 512);
        for n in &doc.pages()[0].nodes {
            assert_eq!((n.fill, n.stroke), (Some(RED), [1, 2, 3, 255]));
            assert_eq!((n.stroke_width, n.text_color), (4., [255; 4]));
        }
    }
    let after = s.pages()[0].clone();
    assert!(s.undo());
    assert!(s.pages()[0] == before, "one step takes all of it back");
    assert!(s.redo());
    assert!(s.pages()[0] == after);
    assert!(s.repaint(0, &ids[..2], &[Repaint::Fill(None)]).unwrap());
    assert_eq!(s.pages()[0].nodes[1].fill, None);
    assert_eq!(s.pages()[0].nodes[2].fill, Some(RED));
}

#[test]
fn a_shape_that_cannot_be_painted_leaves_all_as_they_were() {
    let (mut s, _) = drawing();
    let ids: Vec<u64> = s.pages()[0].nodes.iter().map(|n| n.id).collect();
    let red = [Repaint::Fill(Some(RED))];
    let before = s.pages()[0].clone();
    let revision = s.revision();
    for width in [f32::NAN, -1., 65.] {
        assert!(
            s.repaint(0, &ids, &[red[0], Repaint::Width(width)])
                .is_err()
        );
    }
    assert!(s.repaint(0, &[], &red).is_err());
    assert!(s.repaint(7, &ids, &red).is_err());
    assert!(s.repaint(0, &[ids[0], 987_654], &red).is_err());
    assert_eq!(s.revision(), revision);
    assert!(s.pages()[0] == before);
    let mut layer = s.pages()[0].layers[0].clone();
    layer.locked = true;
    s.change_layer(0, 0, layer).unwrap();
    assert!(s.repaint(0, &ids, &red).is_err());
    assert_eq!(s.pages()[0].nodes[0].fill, before.nodes[0].fill);
}
