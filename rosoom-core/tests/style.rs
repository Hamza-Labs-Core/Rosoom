// SPDX-License-Identifier: MPL-2.0
//! The style of a shape or a connector: pasted on others, kept for new ones,
//! cleared, and written as draw.io's text.
use rosoom_core::{
    Arrow, Box2,
    edit::{
        BadStyle, Cell, CellStyle, DiagramEdge, DiagramNode, DiagramSession, NodeKind, RouteKind,
        Terminal, Unworn,
    },
    write::write_drawio,
};

const FILE: &str = r##"<mxGraphModel pageWidth="900" pageHeight="700"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="red" value="Red" style="rounded=1;arcSize=20;html=0;fillColor=#FFCCCC;strokeColor=#CC0000;strokeWidth=3;dashed=1;shadow=1;fontSize=20;fontColor=#CC0000;fontStyle=1;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="plain" value="شكل" style="html=0;textDirection=rtl;" vertex="1" parent="1"><mxGeometry x="240" y="40" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="round" value="Round" style="ellipse;html=0;" vertex="1" parent="1"><mxGeometry x="440" y="40" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="fixed" value="Fixed" style="html=0;locked=1;movable=0;editable=0;" vertex="1" parent="1"><mxGeometry x="640" y="40" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="words" value="Words" style="text;html=0;strokeColor=none;fillColor=none;" vertex="1" parent="1"><mxGeometry x="40" y="200" width="120" height="30" as="geometry"/></mxCell>
<mxCell id="thick" value="Thick" style="html=0;strokeColor=#0000FF;strokeWidth=4;endArrow=block;endFill=0;flowAnimation=1;sourceMark=keep;" edge="1" parent="1" source="red" target="plain"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="thin" value="Thin" style="edgeStyle=orthogonalEdgeStyle;html=0;targetMark=stay;" edge="1" parent="1" source="plain" target="round"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel>"##;

fn session() -> DiagramSession {
    DiagramSession::from_drawio(FILE.as_bytes()).unwrap()
}

fn shape<'a>(s: &'a DiagramSession, label: &str) -> &'a DiagramNode {
    let mut nodes = s.pages()[0].nodes.iter();
    nodes.find(|n| n.label == label).unwrap()
}

fn line<'a>(s: &'a DiagramSession, label: &str) -> &'a DiagramEdge {
    let mut edges = s.pages()[0].edges.iter();
    edges.find(|e| e.label == label).unwrap()
}

fn cell(s: &DiagramSession, label: &str) -> Cell {
    let page = &s.pages()[0];
    let node = page.nodes.iter().find(|n| n.label == label);
    node.map(|n| Cell::Shape(n.id))
        .unwrap_or_else(|| Cell::Line(line(s, label).id))
}

/// Paste the style of one on others.
fn paste(s: &mut DiagramSession, from: &str, to: &[&str]) -> bool {
    let style = s.pages()[0].style_of(cell(s, from)).unwrap();
    let to: Vec<Cell> = to.iter().map(|label| cell(s, label)).collect();
    let done = s.paste_style(0, &to, &style).unwrap();
    assert_eq!(done.skipped, 0);
    done.changed
}

fn text(s: &DiagramSession, label: &str) -> String {
    s.pages()[0].style_text(cell(s, label)).unwrap()
}

fn set_text(s: &mut DiagramSession, label: &str, style: &str) -> anyhow::Result<bool> {
    let cell = cell(s, label);
    s.set_style_text(0, cell, style)
}

/// The style of a cell in the saved file.
fn saved(s: &DiagramSession, label: &str) -> String {
    let xml = write_drawio(s).unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let mut cells = doc.descendants();
    let cell = cells.find(|n| n.attribute("value") == Some(label)).unwrap();
    cell.attribute("style").unwrap().to_owned()
}

#[test]
fn a_style_is_pasted_on_many_in_one_step() {
    let mut s = session();
    let before = s.pages()[0].clone();
    let style = before.style_of(cell(&s, "Red")).unwrap();
    let to = ["شكل", "Round", "Fixed", "Thin"].map(|label| cell(&s, label));
    let done = s.paste_style(0, &to, &style).unwrap();
    assert_eq!((done.changed, done.skipped), (true, 1));
    assert_eq!(done.why, Unworn::Locked);
    let red = shape(&s, "Red").clone();
    for label in ["شكل", "Round"] {
        let n = shape(&s, label);
        assert_eq!(
            (n.fill, n.stroke, n.stroke_width, n.font_size, n.text_color),
            (
                red.fill,
                red.stroke,
                red.stroke_width,
                red.font_size,
                red.text_color
            ),
            "{label}"
        );
    }
    // What it is, its text and its direction stay, and so does a locked shape.
    assert_eq!(shape(&s, "Round").kind, NodeKind::Ellipse);
    assert_eq!(shape(&s, "شكل").rtl, Some(true));
    let fixed = |nodes: &[DiagramNode]| nodes.iter().find(|n| n.label == "Fixed").cloned();
    assert_eq!(fixed(&s.pages()[0].nodes), fixed(&before.nodes));
    // A connector takes the outline and the letters.
    let thin = line(&s, "Thin");
    assert_eq!((thin.stroke.color, thin.stroke.width), (red.stroke, 3.));
    assert!(!thin.stroke.dash.is_empty());
    // Again changes nothing, and one step takes all of it back.
    assert!(!paste(&mut s, "Red", &["شكل", "Round", "Thin"]));
    assert!(s.undo());
    assert_eq!(s.pages()[0].nodes, before.nodes);
    assert_eq!(s.pages()[0].edges, before.edges);
}

#[test]
fn a_connector_gives_its_look_and_not_its_way() {
    let mut s = session();
    assert!(paste(&mut s, "Thick", &["Thin", "شكل"]));
    let (thick, thin) = (line(&s, "Thick").clone(), line(&s, "Thin"));
    assert_eq!(thin.stroke.color, thick.stroke.color);
    assert_eq!(thin.stroke.width, 4.);
    assert_eq!(
        (thin.stroke.end_kind, thin.stroke.end_fill),
        (Arrow::Triangle, false)
    );
    assert_eq!(thin.route_kind(), RouteKind::RightAngled);
    assert_eq!(thick.route_kind(), RouteKind::Straight);
    let n = shape(&s, "شكل");
    assert_eq!((n.stroke, n.stroke_width), (thick.stroke.color, 4.));
    // The file has what draw.io knows and Rosoom does not show, and nothing of
    // the other connector is lost.
    let thin = saved(&s, "Thin");
    assert!(thin.contains("flowAnimation=1;"), "{thin}");
    assert!(thin.contains("targetMark=stay;"), "{thin}");
    assert!(!thin.contains("sourceMark"), "{thin}");
    assert!(saved(&s, "Thick").contains("sourceMark=keep;"));
}

#[test]
fn a_text_box_takes_only_the_letters() {
    let mut s = session();
    assert!(paste(&mut s, "Red", &["Words"]));
    let words = shape(&s, "Words");
    assert_eq!((words.kind, words.fill), (NodeKind::TextBox, None));
    assert_eq!(words.font_size, 20.);
    assert_eq!(words.text_color, shape(&s, "Red").text_color);
}

#[test]
fn what_was_pasted_is_the_same_when_the_file_opens_again() {
    let mut s = session();
    paste(&mut s, "Red", &["شكل", "Round"]);
    paste(&mut s, "Thick", &["Thin"]);
    let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    // The file keeps the order that it had.
    let parts = |s: &DiagramSession, label: &str| {
        let mut parts: Vec<String> = text(s, label).split(';').map(str::to_owned).collect();
        parts.sort();
        parts
    };
    for label in ["Red", "شكل", "Round", "Words", "Thick", "Thin"] {
        assert_eq!(parts(&again, label), parts(&s, label), "{label}");
    }
}

#[test]
fn new_shapes_and_connectors_get_the_default_style() {
    let mut s = session();
    let add = |s: &mut DiagramSession, kind, label: &str| {
        let bounds = Box2::new(500., 400., 100., 50.);
        s.insert_shape(0, 0, kind, bounds, label).unwrap();
    };
    let connect = |s: &mut DiagramSession, label: &str| {
        let (a, b) = (Terminal::Point(10., 500.), Terminal::Point(90., 600.));
        s.connect(0, 0, a, b, RouteKind::Straight, label).unwrap();
    };
    add(&mut s, NodeKind::Rectangle, "first");
    connect(&mut s, "first line");
    assert!(!s.has_default_style());
    for label in ["Red", "Thick"] {
        let style = s.pages()[0].style_of(cell(&s, label)).unwrap();
        s.set_default_style(style);
    }
    assert!(s.has_default_style());
    add(&mut s, NodeKind::Ellipse, "second");
    add(&mut s, NodeKind::TextBox, "note");
    connect(&mut s, "second line");
    let (red, second) = (shape(&s, "Red"), shape(&s, "second"));
    assert_eq!(second.kind, NodeKind::Ellipse);
    assert_eq!((second.fill, second.stroke), (red.fill, red.stroke));
    assert_eq!(second.font_size, 20.);
    // A text box has a default of its own.
    assert_eq!(shape(&s, "note").font_size, 15.);
    let (thick, second) = (line(&s, "Thick"), line(&s, "second line"));
    assert_eq!(second.stroke.color, thick.stroke.color);
    assert_eq!(second.stroke.width, 4.);
    // The new shape is one step to undo.
    s.undo();
    s.undo();
    s.undo();
    let mut nodes = s.pages()[0].nodes.iter();
    assert!(!nodes.any(|n| n.label == "second"));

    s.clear_default_styles();
    assert!(!s.has_default_style());
    add(&mut s, NodeKind::Rectangle, "third");
    connect(&mut s, "third line");
    assert_eq!(shape(&s, "third").fill, shape(&s, "first").fill);
    assert_eq!(shape(&s, "third").stroke, shape(&s, "first").stroke);
    assert_eq!(line(&s, "third line").stroke, line(&s, "first line").stroke);
}

#[test]
fn clearing_leaves_a_shape_as_a_new_one() {
    let mut s = session();
    let (a, b) = (Box2::new(0., 300., 9., 9.), NodeKind::Rectangle);
    s.insert_shape(0, 0, b, a, "new").unwrap();
    let all = [cell(&s, "Red"), cell(&s, "Thick")];
    assert!(s.clear_style(0, &all).unwrap().changed);
    let (red, new) = (shape(&s, "Red"), shape(&s, "new"));
    assert_eq!((red.fill, red.stroke), (new.fill, new.stroke));
    assert_eq!(red.stroke_width, new.stroke_width);
    assert_eq!((red.font_size, red.text_color), (15., new.text_color));
    let style = saved(&s, "Red");
    assert!(
        !style.contains("shadow=1") && !style.contains("dashed=1"),
        "{style}"
    );
    // Its corners say what shape it is.
    assert!(style.contains("rounded=1"), "{style}");
    assert_eq!(line(&s, "Thick").route_kind(), RouteKind::Straight);
    assert_ne!(line(&s, "Thick").stroke.width, 4.);
    assert!(!s.clear_style(0, &all).unwrap().changed);
    assert!(s.undo());
    assert_eq!(shape(&s, "Red").stroke_width, 3.);
}

#[test]
fn the_text_of_a_style_says_no_more_than_the_file() {
    let mut s = session();
    for label in ["Red", "شكل", "Round", "Words"] {
        let style = text(&s, label);
        assert!(!style.contains("whiteSpace"), "{label}: {style}");
        assert!(!set_text(&mut s, label, &style).unwrap(), "{label}");
    }
    assert!(!s.can_undo());
    // A shape that says it goes on saying it, and so does a new one.
    let wrapped = format!("{}whiteSpace=wrap;", text(&s, "شكل"));
    assert!(set_text(&mut s, "شكل", &wrapped).unwrap());
    assert!(text(&s, "شكل").contains("whiteSpace=wrap;"));
    let style = saved(&s, "شكل");
    assert!(style.contains("whiteSpace=wrap;"), "{style}");
    assert!(s.undo());
    assert!(!text(&s, "شكل").contains("whiteSpace"));
    let b = Box2::new(40., 400., 120., 60.);
    s.insert_shape(0, 0, NodeKind::Rectangle, b, "جديد")
        .unwrap();
    assert!(text(&s, "جديد").contains("whiteSpace=wrap;"));
}

#[test]
fn a_style_is_edited_as_text() {
    let mut s = session();
    let before = text(&s, "Red");
    assert!(
        before.contains("shadow=1;") && before.contains("strokeWidth=3;"),
        "{before}"
    );
    // The same text, also on lines of its own, changes nothing.
    assert!(!set_text(&mut s, "Red", &before.replace(';', ";\n")).unwrap());
    assert!(!s.can_undo());

    let wide = before.replace("strokeWidth=3;", "strokeWidth=5;");
    assert!(set_text(&mut s, "Red", &format!("{wide}madeUp=yes")).unwrap());
    let red = shape(&s, "Red");
    assert_eq!((red.stroke_width, red.font_size), (5., 20.));
    assert_eq!(red.label, "Red");
    let style = saved(&s, "Red");
    assert!(style.contains("madeUp=yes;"), "{style}");
    assert!(style.contains("shadow=1;"), "{style}");
    assert!(s.undo());
    assert_eq!(text(&s, "Red"), before);

    // Another shape, by its bare name.
    let round = format!("ellipse;{}", text(&s, "شكل"));
    assert!(set_text(&mut s, "شكل", &round).unwrap());
    assert_eq!(shape(&s, "شكل").kind, NodeKind::Ellipse);
    assert!(saved(&s, "شكل").starts_with("ellipse;"));
}

#[test]
fn the_text_of_a_connector_can_change_its_way() {
    let mut s = session();
    let before = text(&s, "Thick");
    assert!(before.contains("sourceMark=keep;"), "{before}");
    let angled = format!("{before}edgeStyle=orthogonalEdgeStyle;");
    assert!(set_text(&mut s, "Thick", &angled).unwrap());
    let thick = line(&s, "Thick");
    assert_eq!(thick.route_kind(), RouteKind::RightAngled);
    assert_eq!((thick.stroke.width, thick.label.as_str()), (4., "Thick"));
    assert!(thick.from_node.is_some() && thick.to_node.is_some());
    assert!(saved(&s, "Thick").contains("edgeStyle=orthogonalEdgeStyle"));
}

#[test]
fn a_part_that_means_nothing_is_named_and_nothing_changes() {
    let mut s = session();
    for bad in [
        "fillColor=reddish",
        "strokeWidth=wide",
        "fontSize=0",
        "opacity=200",
        "edgeStyle=wavy",
        "locked=1",
        "group",
        "=5",
    ] {
        let before = s.pages()[0].clone();
        let style = format!("{};{bad};", text(&s, "Red"));
        let error = set_text(&mut s, "Red", &style).unwrap_err();
        let part = error.downcast_ref::<BadStyle>().unwrap_or_else(|| {
            panic!("{bad}: {error}");
        });
        assert_eq!(part.0, bad);
        assert_eq!(s.pages()[0].nodes, before.nodes);
    }
    assert!(!s.can_undo());
    // A locked shape keeps its style.
    assert!(set_text(&mut s, "Fixed", "ellipse;").is_err());
}

#[test]
fn a_group_or_a_picture_has_no_text() {
    let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="g" value="" style="group" vertex="1" connectable="0" parent="1"><mxGeometry x="10" y="10" width="200" height="100" as="geometry"/></mxCell>
<mxCell id="a" value="A" style="html=0;" vertex="1" parent="g"><mxGeometry x="0" y="0" width="80" height="40" as="geometry"/></mxCell>
<mxCell id="b" value="B" style="html=0;fillColor=#00FF00;" vertex="1" parent="1"><mxGeometry x="300" y="0" width="80" height="40" as="geometry"/></mxCell>
</root></mxGraphModel>"#;
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let group = s.pages()[0].nodes.iter().find(|n| n.group).unwrap().id;
    let group = Cell::Shape(group);
    let page = &s.pages()[0];
    assert!(!page.has_style(group) && !page.has_style_text(group));
    assert!(page.style_of(group).is_none() && page.style_text(group).is_none());
    // Pasted on the group, a style is for the shapes in it.
    let style = page.style_of(cell(&s, "B")).unwrap();
    assert!(s.paste_style(0, &[group], &style).unwrap().changed);
    assert_eq!(shape(&s, "A").fill, shape(&s, "B").fill);
    // A locked one in it is not passed over in silence.
    let a = shape(&s, "A").id;
    s.lock(0, &[a], &[], true).unwrap();
    let done = s.clear_style(0, &[group]).unwrap();
    assert_eq!((done.changed, done.skipped), (false, 1));
    assert_eq!(done.why, Unworn::Locked);
    // The place under the pointer is the shape's, not the group's.
    let page = &s.pages()[0];
    assert_eq!(page.shape_at(20., 20.), Some(a));
    assert_eq!(page.shape_at(150., 90.), None);
}

/// A file with one page of these cells.
fn open(cells: &str) -> DiagramSession {
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    );
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

fn boxed(label: &str, x: u32, style: &str) -> String {
    format!(
        r#"<mxCell id="{label}" value="{label}" style="{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="40" width="120" height="60" as="geometry"/></mxCell>"#
    )
}

/// Has it one opacity for all, or one for each part, but not both?
fn said_once(style: &str) -> bool {
    let whole = style.split(';').any(|p| p.starts_with("opacity="));
    let parts = ["fillOpacity=", "strokeOpacity=", "textOpacity="];
    !(whole && parts.iter().any(|p| style.contains(p)))
}

#[test]
fn viewer_composes_paint_but_keeps_label_opacity_separate() {
    use rosoom_core::{Fill, Item, parse};
    let xml = FILE.replace(
        "html=0;",
        "html=0;opacity=50;fillOpacity=50;strokeOpacity=40;textOpacity=70;",
    );
    let doc = parse(xml.as_bytes()).unwrap();
    let items = &doc.pages[0].items;
    assert!(items.iter().any(|item| matches!(item, Item::Shape(s)
        if matches!(&s.fill, Some(Fill::Solid([255, 204, 204, 64]))) && s.stroke.as_ref().is_some_and(|v| v.color[3] == 51))));
    assert!(
        items
            .iter()
            .any(|item| matches!(item, Item::Connector { stroke, .. } if stroke.color[3] == 51))
    );
    for label in ["Red", "Thick"] {
        assert!(
            items
                .iter()
                .any(|item| matches!(item, Item::Text(t) if t.text == label && t.color[3] == 179))
        );
    }
}

#[test]
fn combined_opacity_survives_save_and_reopen() {
    for (style, paint, text) in [
        (
            "opacity=50;fillOpacity=50;strokeOpacity=50;textOpacity=50;",
            64,
            128,
        ),
        ("opacity=0;fillOpacity=100;strokeOpacity=100;", 0, 255),
        (
            "opacity=100;fillOpacity=0;strokeOpacity=0;textOpacity=0;",
            0,
            0,
        ),
        (
            "opacity=150;fillOpacity=50;strokeOpacity=50;textOpacity=-1;",
            128,
            0,
        ),
        ("opacity=50;fillOpacity=120;strokeOpacity=120;", 128, 255),
        ("opacity=50;", 128, 255),
        ("fillOpacity=50;strokeOpacity=50;", 128, 255),
        ("", 255, 255),
    ] {
        let cells = boxed("Box", 0, style)
            + &format!(
                r#"<mxCell id="e" value="Line" style="{style}" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="0" y="200" as="sourcePoint"/><mxPoint x="300" y="200" as="targetPoint"/></mxGeometry></mxCell>"#
            );
        let s = open(&cells);
        let xml = write_drawio(&s).unwrap();
        let reopened = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        for session in [&s, &reopened] {
            let node = shape(session, "Box");
            let edge = line(session, "Line");
            assert_eq!(node.fill.unwrap()[3], paint, "{style}");
            assert_eq!(node.stroke[3], paint, "{style}");
            assert_eq!(edge.stroke.color[3], paint, "{style}");
            assert_eq!(node.text_color[3], text, "{style}");
            assert_eq!(edge.label_color.unwrap()[3], text, "{style}");
        }
    }
}

#[test]
fn changing_fill_preserves_combined_stroke_and_independent_label() {
    let mut s = open(&boxed(
        "Box",
        0,
        "opacity=50;fillOpacity=50;strokeOpacity=40;textOpacity=70;",
    ));
    let id = shape(&s, "Box").id;
    s.set_node_style(0, id, Some(Some([0, 255, 0, 255])), None, None)
        .unwrap();
    let xml = write_drawio(&s).unwrap();
    let again = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let node = shape(&again, "Box");
    assert_eq!(node.fill.unwrap()[3], 255);
    assert_eq!(node.stroke[3], 51);
    assert_eq!(node.text_color[3], 179);
}

#[test]
fn opacity_is_not_said_twice() {
    let cells = boxed("half", 0, "html=0;opacity=50;fillColor=#FF0000;custom=1;")
        + &boxed("bare", 200, "html=0;opacity=50;fillColor=none;")
        + &boxed("plain", 400, "html=0;");
    let start = open(&cells);
    let id = shape(&start, "half").id;

    // Another color: the one opacity still holds.
    let mut s = start.clone();
    s.set_node_style(0, id, Some(Some([0, 255, 0, 128])), None, None)
        .unwrap();
    let style = saved(&s, "half");
    assert!(
        style.contains(";opacity=50;") && said_once(&style),
        "{style}"
    );
    // The other shape is as it was, word for word.
    assert_eq!(saved(&s, "bare"), "html=0;opacity=50;fillColor=none;");

    // Another opacity for one part: each part has its own.
    let mut s = start.clone();
    s.set_node_style(0, id, Some(Some([0, 255, 0, 255])), None, None)
        .unwrap();
    let style = saved(&s, "half");
    assert!(said_once(&style), "{style}");
    for part in [
        "fillOpacity=100;",
        "strokeOpacity=50;",
        "textOpacity=100;",
        "custom=1;",
    ] {
        assert!(style.contains(part), "{part}: {style}");
    }

    // As text, for a shape from the file and for a new one.
    let mut s = start.clone();
    let bounds = Box2::new(0., 300., 90., 50.);
    s.insert_shape(0, 0, NodeKind::Rectangle, bounds, "new")
        .unwrap();
    for label in ["plain", "new"] {
        let half = format!("{}opacity=50;", text(&s, label));
        assert!(set_text(&mut s, label, &half).unwrap());
        assert_eq!(shape(&s, label).fill.unwrap()[3], 128);
        assert!(text(&s, label).contains("opacity=50;"));
        let style = saved(&s, label);
        assert!(said_once(&style), "{style}");
    }
    let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    for label in ["half", "bare", "plain", "new"] {
        let (a, b) = (shape(&again, label), shape(&s, label));
        assert_eq!((a.fill, a.stroke), (b.fill, b.stroke), "{label}");
        assert_eq!(a.text_color, b.text_color, "{label}");
    }
    // Taken out again.
    let whole = text(&s, "half").replace("opacity=50;", "");
    assert!(set_text(&mut s, "half", &whole).unwrap());
    assert!(!saved(&s, "half").contains("pacity="));

    // Pasted, also on and from one with an opacity.
    for (from, to) in [("half", "plain"), ("plain", "half"), ("plain", "bare")] {
        let mut s = start.clone();
        paste(&mut s, from, &[to]);
        let style = saved(&s, to);
        assert!(said_once(&style), "{from} to {to}: {style}");
    }
}

#[test]
fn a_copy_in_another_drawing_has_its_opacity_once() {
    const SVG: &str = "image=data:image/svg+xml,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI4IiBoZWlnaHQ9IjgiPjxyZWN0IHdpZHRoPSI4IiBoZWlnaHQ9IjgiLz48L3N2Zz4=;";
    let cells = boxed("half", 0, "html=0;opacity=50;")
        + &boxed(
            "picture",
            200,
            &format!("shape=image;html=0;opacity=50;{SVG}"),
        );
    let from = open(&cells);
    let mut to = DiagramSession::new_blank(800., 600.).unwrap();
    to.paste_nodes(0, 0, &from.pages()[0].nodes, 0., 0.)
        .unwrap();
    for label in ["half", "picture"] {
        let style = saved(&to, label);
        assert!(said_once(&style), "{style}");
        let expected = if label == "picture" {
            "fillOpacity=50;"
        } else {
            "opacity=50;"
        };
        assert!(style.contains(expected), "{style}");
    }
}

#[test]
fn formatting_inside_a_label_stays_until_it_is_cleared() {
    let rich = "Pay &lt;b&gt;before&lt;/b&gt; &lt;font face=&quot;Arial&quot; color=&quot;#00FF00&quot;&gt;Friday&lt;/font&gt;";
    let cells = format!(
        r#"<mxCell id="rich" value="{rich}" style="html=1;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="line" value="{rich}" style="html=1;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="0" y="200" as="sourcePoint"/><mxPoint x="300" y="200" as="targetPoint"/></mxGeometry></mxCell>"#
    ) + &boxed("red", 300, "html=0;fontColor=#CC0000;fontSize=20;");
    let mut s = open(&cells);
    let (node, edge) = (
        shape(&s, "Pay before Friday"),
        line(&s, "Pay before Friday"),
    );
    let both = [Cell::Shape(node.id), Cell::Line(edge.id)];
    // As the file has them.
    let markup = |s: &DiagramSession| {
        let xml = write_drawio(s).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        ["rich", "line"].map(|id| {
            let mut cells = doc.descendants();
            let cell = cells.find(|n| n.attribute("id") == Some(id)).unwrap();
            cell.attribute("value").unwrap().to_owned()
        })
    };
    let before = markup(&s);
    assert!(before.iter().all(|m| m.contains("<b>before</b>")));
    let style = s.pages()[0].style_of(cell(&s, "red")).unwrap();
    assert!(s.paste_style(0, &both, &style).unwrap().changed);
    let node = shape(&s, "Pay before Friday");
    assert_eq!((node.font_size, node.text_color), (20., [204, 0, 0, 255]));
    assert_eq!(markup(&s), before);
    assert!(s.clear_style(0, &both).unwrap().changed);
    for html in markup(&s) {
        for gone in ["<b>", "Arial", "00FF00"] {
            assert!(!html.contains(gone), "{html}");
        }
    }
}

#[test]
fn a_turn_as_text_takes_the_connectors_along() {
    let cells = boxed("a", 0, "html=0;")
        + &boxed("b", 400, "html=0;")
        + r#"<mxCell id="t" value="t" style="shape=table;startSize=0;container=1;childLayout=tableLayout;html=0;" vertex="1" parent="1"><mxGeometry x="0" y="300" width="200" height="80" as="geometry"/></mxCell>
<mxCell id="r" value="r" style="shape=tableRow;horizontal=0;startSize=0;html=0;" vertex="1" parent="t"><mxGeometry width="200" height="80" as="geometry"/></mxCell>
<mxCell id="c" value="c" style="shape=partialRectangle;html=0;" vertex="1" parent="r"><mxGeometry width="200" height="80" as="geometry"/></mxCell>"#;
    let mut s = open(&cells);
    let ends = ["a", "b"].map(|label| shape(&s, label).id);
    let [from, to] = ends.map(|id| Terminal::Node(id, rosoom_core::edit::Port::South));
    s.connect(0, 0, from, to, RouteKind::RightAngled, "way")
        .unwrap();
    let mut other = s.clone();
    let turned = format!("{}rotation=90;", text(&s, "a"));
    assert!(set_text(&mut s, "a", &turned).unwrap());
    other.rotate_node(0, ends[0], 90.).unwrap();
    assert_eq!(shape(&s, "a").rotation_deg, 90.);
    assert_eq!(line(&s, "way").waypoints, line(&other, "way").waypoints);
    // A table does not turn, and neither do its parts.
    for label in ["t", "r", "c"] {
        let turned = format!("{}rotation=30;", text(&s, label));
        let error = set_text(&mut s, label, &turned).unwrap_err();
        let part = error.downcast_ref::<BadStyle>().expect(label);
        assert_eq!(part.0, "rotation=30");
        assert_eq!(shape(&s, label).rotation_deg, 0.);
    }
}

#[test]
fn a_color_can_be_inherited() {
    let cells = r##"<mxCell id="box" value="box" style="html=0;container=1;strokeColor=#CC0000;fillColor=#FFCCCC;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="400" height="300" as="geometry"/></mxCell>
<mxCell id="in" value="in" style="html=0;strokeColor=#0000FF;" vertex="1" parent="box"><mxGeometry x="40" y="40" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="line" value="line" style="html=0;strokeColor=#0000FF;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="0" y="400" as="sourcePoint"/><mxPoint x="300" y="400" as="targetPoint"/></mxGeometry></mxCell>"##;
    let mut s = open(cells);
    for label in ["in", "line"] {
        let style = text(&s, label).replace("strokeColor=#0000ff", "strokeColor=inherit");
        assert!(set_text(&mut s, label, &style).unwrap(), "{label}");
        let kept = text(&s, label);
        assert!(kept.contains("strokeColor=inherit;"), "{kept}");
        assert!(!set_text(&mut s, label, &kept).unwrap());
        let style = saved(&s, label);
        assert!(style.contains("strokeColor=inherit;"), "{style}");
    }
    let red = [204, 0, 0, 255];
    assert_eq!(shape(&s, "in").stroke, red);
    let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    assert_eq!(shape(&again, "in").stroke, red);
    let color = line(&s, "line").stroke.color;
    assert_eq!(line(&again, "line").stroke.color, color);
    // A color of its own goes before it.
    let id = shape(&s, "in").id;
    s.set_node_style(0, id, None, Some([0, 128, 0, 255]), None)
        .unwrap();
    let style = saved(&s, "in");
    assert!(
        style.contains("strokeColor=#008000;") && !style.contains("inherit"),
        "{style}"
    );
}

#[test]
fn a_style_that_would_be_too_long_is_left_out() {
    let long = format!("html=0;note={};", "x".repeat(3750));
    let cells = boxed("long", 0, &long)
        + &boxed("short", 200, "html=0;")
        + &boxed(
            "from",
            400,
            "html=0;shadow=1;dashed=1;dashPattern=8 8;labelBackgroundColor=#FFFFFF;labelBorderColor=#000000;",
        );
    let mut s = open(&cells);
    let before = shape(&s, "long").clone();
    let style = s.pages()[0].style_of(cell(&s, "from")).unwrap();
    let to = [cell(&s, "long"), cell(&s, "short")];
    let done = s.paste_style(0, &to, &style).unwrap();
    assert_eq!((done.changed, done.skipped), (true, 1));
    assert_eq!(done.why, Unworn::LongStyle);
    assert_eq!(*shape(&s, "long"), before);
    assert!(saved(&s, "short").contains("shadow=1;"));
}

#[test]
fn a_label_that_would_be_too_long_is_named_as_such() {
    // The markup without its bold words is longer than with them.
    let long = "&lt;b&gt;a&lt;/b&gt;".repeat(1900);
    let cells = format!(
        r#"<mxCell id="long" value="{long}" style="html=1;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="120" height="60" as="geometry"/></mxCell>"#
    ) + &boxed("red", 300, "html=0;strokeWidth=4;");
    let mut s = open(&cells);
    let all: Vec<Cell> = s.pages()[0]
        .nodes
        .iter()
        .map(|n| Cell::Shape(n.id))
        .collect();
    let done = s.clear_style(0, &all).unwrap();
    assert_eq!((done.changed, done.skipped), (true, 1));
    assert_eq!(done.why, Unworn::LongLabel);
}

#[test]
fn a_group_has_no_color_to_inherit() {
    let xml = r##"<mxCell id="g" value="" style="group" vertex="1" connectable="0" parent="1"><mxGeometry x="10" y="10" width="200" height="100" as="geometry"/></mxCell>
<mxCell id="in" value="in" style="html=0;fillColor=#00FF00;strokeColor=#0000FF;" vertex="1" parent="g"><mxGeometry width="80" height="40" as="geometry"/></mxCell>"##;
    let from_file = open(xml);
    // One that is grouped here is written in another way.
    let mut made = open(
        &(boxed("in", 0, "html=0;fillColor=#00FF00;strokeColor=#0000FF;")
            + &boxed("other", 200, "html=0;")),
    );
    let ids: Vec<u64> = made.pages()[0].nodes.iter().map(|n| n.id).collect();
    made.group_selection(0, &ids).unwrap();
    for mut s in [from_file, made] {
        let style = text(&s, "in")
            .replace("fillColor=#00ff00", "fillColor=inherit")
            .replace("strokeColor=#0000ff", "strokeColor=inherit");
        assert!(set_text(&mut s, "in", &style).unwrap());
        let now = shape(&s, "in").clone();
        assert_eq!((now.fill, now.stroke), (Some([255; 4]), [0, 0, 0, 255]));
        let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
        let then = shape(&again, "in");
        assert_eq!((then.fill, then.stroke), (now.fill, now.stroke));
        assert!(then.stroke_width > 0.);
    }
}

/// A style as another window gets it.
fn passed_on(style: &CellStyle) -> CellStyle {
    let text = style.to_text().unwrap();
    assert!(text.starts_with("rosoom-style 1\n"), "{text}");
    CellStyle::from_text(&text).unwrap_or_else(|| panic!("not read: {text}"))
}

#[test]
fn a_style_from_another_window_does_the_same() {
    let mut made = session();
    let b = Box2::new(40., 400., 120., 60.);
    for (kind, label) in [
        (NodeKind::Rectangle, "Box"),
        (NodeKind::RoundedRect, "Soft"),
        (NodeKind::Ellipse, "Oval"),
        (NodeKind::TextBox, "Note"),
    ] {
        made.insert_shape(0, 0, kind, b, label).unwrap();
    }
    let all = [
        "Red", "شكل", "Round", "Words", "Box", "Soft", "Oval", "Note", "Thick", "Thin",
    ];
    for from in all {
        let style = made.pages()[0].style_of(cell(&made, from)).unwrap();
        let to: Vec<Cell> = all.iter().map(|label| cell(&made, label)).collect();
        let (mut here, mut there) = (made.clone(), made.clone());
        here.paste_style(0, &to, &style).unwrap();
        there.paste_style(0, &to, &passed_on(&style)).unwrap();
        for label in all {
            assert_eq!(text(&here, label), text(&there, label), "{from} on {label}");
        }
    }
}

#[test]
fn a_style_that_was_passed_on_is_the_same_text_again() {
    let mut s = session();
    let b = Box2::new(40., 400., 120., 60.);
    s.insert_shape(0, 0, NodeKind::Rectangle, b, "Box").unwrap();
    let style = s.pages()[0].style_of(cell(&s, "Box")).unwrap();
    let text = style.to_text().unwrap();
    assert_eq!(passed_on(&style).to_text().unwrap(), text);
}

#[test]
fn a_style_for_another_window_has_nothing_of_the_drawing() {
    let mut s = session();
    let red = cell(&s, "Red");
    let given = s.pages()[0].style_of(red).unwrap().to_text().unwrap();
    assert!(!given.contains("Red"), "{given}");
    assert_eq!(given.lines().count(), 3, "{given}");

    // What somebody wrote in it for another program stays here.
    for (from, own) in [
        (
            boxed("from", 0, "ellipse;whiteSpace=wrap;strokeWidth=4;"),
            "myKey=secret;link=https://example.com/secret;",
        ),
        (
            boxed("from", 0, "secret;strokeWidth=4;"),
            "shape=secret;blue;",
        ),
        (
            r#"<mxCell id="from" value="from" style="strokeWidth=4;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="0" y="200" as="sourcePoint"/><mxPoint x="90" y="200" as="targetPoint"/></mxGeometry></mxCell>"#.into(),
            "myKey=secret;secret;",
        ),
    ] {
        let from = from.replace("strokeWidth=4;", &format!("strokeWidth=4;{own}"));
        let mut s = open(&(from + &boxed("to", 300, "html=0;")));
        let style = s.pages()[0].style_of(cell(&s, "from")).unwrap();
        let given = style.to_text().unwrap();
        assert!(!given.contains("secret") && !given.contains("myKey"), "{given}");
        let to = [cell(&s, "to")];
        s.paste_style(0, &to, &passed_on(&style)).unwrap();
        assert_eq!(shape(&s, "to").stroke_width, 4.);
    }

    // An icon gives its letters alone, also there.
    let icon = r##"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Logo" style="shape=image;html=0;fontSize=22;image=data:image/svg+xml,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI4IiBoZWlnaHQ9IjgiPjxyZWN0IHdpZHRoPSI4IiBoZWlnaHQ9IjgiLz48L3N2Zz4=;" vertex="1" parent="1"><mxGeometry width="80" height="80" as="geometry"/></mxCell></root></mxGraphModel>"##;
    let other = DiagramSession::from_drawio(icon.as_bytes()).unwrap();
    let logo = other.pages()[0].style_of(cell(&other, "Logo")).unwrap();
    let given = logo.to_text().unwrap();
    assert!(!given.contains("image"), "{given}");
    let before = shape(&s, "Red").clone();
    s.paste_style(0, &[red], &passed_on(&logo)).unwrap();
    let after = shape(&s, "Red");
    assert_eq!(after.font_size, 22.);
    assert_eq!(
        (after.fill, after.stroke, after.stroke_width),
        (before.fill, before.stroke, before.stroke_width)
    );
}

#[test]
fn other_text_is_no_style() {
    let s = session();
    let good = s.pages()[0].style_of(cell(&s, "Red")).unwrap();
    let good = good.to_text().unwrap();
    let long = format!("rosoom-style 1\nshape 9 9\n{}\n", "a=b;".repeat(9000));
    for bad in [
        "",
        "fillColor=#FF0000;",
        "rosoom-style 1",
        "rosoom-style 1\nshape 10 10",
        "rosoom-style 1\nshape 10\nrounded=0;\n",
        "rosoom-style 1\nshape NaN 10\nrounded=0;\n",
        "rosoom-style 1\nshape -5 1e30\nrounded=0;\n",
        "rosoom-style 1\nshape 10 10\ngroup;\n",
        "rosoom-style 1\npage 10 10\nrounded=0;\n",
        &good.replace("rosoom-style 1", "rosoom-style 2"),
        &long,
    ] {
        assert!(CellStyle::from_text(bad).is_none(), "{bad:.60}");
    }
}

#[test]
fn visual_properties_round_trip_and_undo_together() {
    let mut s = session();
    for label in ["شكل", "Thin"] {
        let old = text(&s, label);
        let common = "shadow=1;rounded=1;arcSize=12;sketch=1;jiggle=2;curveFitting=0.5;dashed=1;fixDash=1;dashPattern=1 3;";
        let fill = if label == "شكل" {
            "fillColor=#DBEAFE;gradientColor=#93C5FD;gradientDirection=west;glass=1;fillStyle=hachure;hachureGap=4;hachureAngle=-41;"
        } else {
            ""
        };
        assert!(set_text(&mut s, label, &format!("{old};{common}{fill}")).unwrap());
        let reopened = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
        let raw = saved(&reopened, label);
        for part in common
            .split_terminator(';')
            .chain(fill.split_terminator(';'))
        {
            assert!(
                raw.split(';').any(|v| v.eq_ignore_ascii_case(part)),
                "{part} in {raw}"
            );
        }
        let svg = rosoom_core::write::write_svg(&s, 0).unwrap();
        // Only the `flowAnimation=1` connector ("Thick") uses CSS `stroke-dasharray`;
        // static dashed shapes and connectors bake their dashes into `<path>` segments.
        assert_eq!(svg.matches("stroke-dasharray").count(), 1, "{svg}");
        assert_eq!(
            svg.matches(r#"class="rosoom-flow" stroke-dasharray="#)
                .count(),
            1,
            "{svg}"
        );
        rosoom_core::parse(svg.as_bytes()).unwrap();
        assert!(s.undo());
        assert_eq!(text(&s, label), old);
    }
}

#[test]
fn sketch_preserves_arabic_runs_and_label_layout() {
    let xml = FILE
        .replace("Thin", "رسوم متصلة")
        .replace("شكل", "السلام عليكم");
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let labels = |s: &DiagramSession| {
        s.to_document()
            .unwrap()
            .pages
            .remove(0)
            .items
            .into_iter()
            .filter_map(|i| match i {
                rosoom_core::Item::Text(t) => Some(t),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let before = labels(&s);
    assert!(before.iter().any(|t| t.text.contains("السلام عليكم")));
    assert!(before.iter().any(|t| t.text.contains("رسوم متصلة")));
    for label in ["السلام عليكم", "رسوم متصلة"] {
        let old = text(&s, label);
        assert!(
            set_text(
                &mut s,
                label,
                &format!("{old};sketch=1;jiggle=3;fillStyle=hachure;")
            )
            .unwrap()
        );
    }
    assert_eq!(before, labels(&s));
}

#[test]
fn paint_edits_preserve_implicit_and_explicit_spacing() {
    let mut s = session();
    let label = "شكل";
    for spacing in [None, Some("9"), Some("0")] {
        let mut raw = text(&s, label);
        if let Some(value) = spacing {
            raw.push_str(&format!(";spacing={value};"));
        }
        raw.push_str(";glass=1;");
        set_text(&mut s, label, &raw).unwrap();
        let raw = text(&s, label);
        set_text(&mut s, label, &format!("{raw};shadow=1;")).unwrap();
        let source = &shape(&s, label).source_style;
        assert_eq!(
            source.split(';').find_map(|v| v.strip_prefix("spacing=")),
            spacing
        );
    }
}

#[test]
fn change_shape_keeps_identity_formatting_and_both_ends_in_one_step() {
    let xml = FILE
        .replace("shadow=1;", "shadow=1;gradientColor=#ffffff;sketch=1;")
        .replace(
            "sourceMark=keep;",
            "sourceMark=keep;exitX=1;exitY=0.25;exitPerimeter=1;",
        )
        .replace(
            "targetMark=stay;",
            "targetMark=stay;entryX=0;entryY=0.75;entryPerimeter=0;",
        )
        .replace(
            r#"id="plain" value="شكل""#,
            r#"id="plain" value="شكل" tooltip="tip" project="keep" link="https://example.org""#,
        );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let ids = ["Red", "شكل", "Round", "Fixed"].map(|label| shape(&s, label).id);
    let before = s.pages()[0].clone();
    let routes = |s: &DiagramSession| {
        before
            .edges
            .iter()
            .map(|e| s.resolve_edge_points(0, e.id).unwrap())
            .collect::<Vec<_>>()
    };
    let original = routes(&s);
    assert_eq!(s.change_shape(0, &ids, "rhombus").unwrap(), 3);
    let after = s.pages()[0].clone();
    let rerouted = routes(&s);
    assert_ne!(original[0][0], rerouted[0][0]);
    assert_eq!(original[1].last(), rerouted[1].last());
    for (old, new) in before.nodes.iter().zip(&after.nodes) {
        assert_eq!(
            (old.id, old.bounds, old.layer, old.group_id),
            (new.id, new.bounds, new.layer, new.group_id)
        );
        assert_eq!(
            (&old.label, old.fill, old.stroke, old.font_size),
            (&new.label, new.fill, new.stroke, new.font_size)
        );
        if old.locked || !ids.contains(&old.id) {
            assert_eq!(old, new);
        } else {
            assert_eq!(new.kind, NodeKind::Diamond);
        }
    }
    for (old, new) in before.edges.iter().zip(&after.edges) {
        assert_eq!(
            (old.id, old.from_node, old.to_node),
            (new.id, new.from_node, new.to_node)
        );
    }
    let saved = write_drawio(&s).unwrap();
    for part in [
        r#"id="plain""#,
        r#"project="keep""#,
        r#"tooltip="tip""#,
        r#"link="https://example.org""#,
        r#"source="plain""#,
        r#"target="plain""#,
        "shape=rhombus",
        "gradientColor=",
        "sketch=1",
        "shadow=1",
        "exitY=0.25",
        "entryY=0.75",
    ] {
        assert!(saved.contains(part), "{part}: {saved}");
    }
    let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(shape(&again, "شكل").kind, NodeKind::Diamond);
    assert_eq!(
        line(&again, "Thin").from_node.unwrap().0,
        shape(&again, "شكل").id
    );
    assert_eq!(s.change_shape(0, &ids, "rhombus").unwrap(), 0);
    assert!(s.undo());
    assert_eq!(s.pages()[0].nodes, before.nodes);
    assert_eq!(routes(&s), original);
    assert_eq!(s.pages()[0].edges, before.edges);
    assert!(s.redo());
    assert_eq!(s.pages()[0].nodes, after.nodes);
    assert_eq!(routes(&s), rerouted);
    assert_eq!(s.pages()[0].edges, after.edges);
}

#[test]
fn change_shape_replaces_specialized_geometry_without_replacing_rich_text() {
    let xml = FILE.replace(
        "Red\" style=\"rounded=1;arcSize=20;html=0;",
        " &lt;b&gt;Rich&lt;/b&gt;\" style=\"html=1;",
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let first = &s.pages()[0].nodes[0];
    let id = first.id;
    let rich = first.html_label.clone().unwrap();
    assert!(s.change_shape(0, &[id], "table").is_err());
    for (key, marker) in [
        ("bpmnTimer", "rosoomBpmn=bpmnTimer"),
        ("umlUseCase", "rosoomUml=umlUseCase"),
        ("rectangle", "shape=rectangle"),
    ] {
        assert_eq!(s.change_shape(0, &[id, id], key).unwrap(), 1);
        let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
        let n = &again.pages()[0].nodes[0];
        assert_eq!(n.html_label.as_ref(), Some(&rich));
        assert!(n.source_style.contains(marker));
        if key != "bpmnTimer" {
            assert!(!n.source_style.contains("rosoomBpmn"));
        }
    }
}

#[test]
fn change_shape_skips_the_group_but_keeps_its_child_inside() {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    let b = Box2::new(30., 40., 100., 60.);
    let a = s.insert_node(0, 0, NodeKind::Rectangle, b, "A").unwrap();
    let other = s
        .insert_node(
            0,
            0,
            NodeKind::Ellipse,
            Box2::new(230., 40., 100., 60.),
            "B",
        )
        .unwrap();
    let group = s.group_selection(0, &[a, other]).unwrap();
    assert_eq!(s.change_shape(0, &[group, a], "process").unwrap(), 1);
    let again = DiagramSession::from_drawio(write_drawio(&s).unwrap().as_bytes()).unwrap();
    let child = shape(&again, "A");
    assert_eq!(child.bounds, b);
    assert!(child.source_style.contains("shape=process"));
    let parent = child.group_id.unwrap();
    assert_eq!(shape(&again, "B").group_id, Some(parent));
    assert!(
        again.pages()[0]
            .nodes
            .iter()
            .any(|n| n.id == parent && n.group)
    );
}

#[test]
fn replacement_search_matches_both_languages_and_excludes_compound_templates() {
    use rosoom_core::panel::{Row, replacement, search};
    for query in ["decision", "قرار", "Diamond", "معين"] {
        assert!(
            search(query, None, &[], &[])
                .into_iter()
                .any(|row| matches!(row,Row::Shape(e) if replacement(e) && e.key=="rhombus"))
        );
    }
    for entry in rosoom_core::shapes::LIBRARY {
        if matches!(entry.key, "pool" | "table" | "umlClass" | "umlSequence") {
            assert!(!replacement(entry));
        }
    }
}

#[test]
fn change_selected_text_box_replaces_the_outline_and_keeps_rich_text() {
    for (source, target, kind) in [
        ("text", "rhombus", NodeKind::Diamond),
        ("shape=text", "ellipse", NodeKind::Ellipse),
    ] {
        let xml=FILE.replace(r#"value="Words" style="text;html=0;"#, &format!(r#"value="&lt;b&gt;Words&lt;/b&gt;" style="{source};html=1;autosize=1;fontSize=19;align=right;"#));
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let old = shape(&s, "Words").clone();
        assert_eq!(old.kind, NodeKind::TextBox);
        assert!(old.html_label.is_some());
        assert_eq!(s.change_shape(0, &[old.id], target).unwrap(), 1);
        let saved = write_drawio(&s).unwrap();
        let reopened = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        for doc in [&s, &reopened] {
            let n = shape(doc, "Words");
            assert_eq!(n.kind, kind);
            assert_eq!(n.bounds, old.bounds);
            assert_eq!(n.html_label, old.html_label);
            assert_eq!(n.font_size, old.font_size);
            assert!(n.source_style.contains("align=right;"));
            assert!(
                !n.source_style
                    .split(';')
                    .any(|part| matches!(part, "text" | "shape=text" | "autosize=1"))
            );
        }
        assert!(s.undo());
        assert_eq!(shape(&s, "Words"), &old);
    }
}

#[test]
fn paint_factors_survive_colour_changes_save_and_undo() {
    for label in ["Red", "Thick"] {
        let mut s = session();
        let original = text(&s, label);
        let is_shape = label == "Red";
        let extra = if is_shape {
            "fillColor=#078AC3;fillOpacity=37;gradientColor=#901CAB;"
        } else {
            ""
        };
        let patch = format!(
            "{original};{extra}opacity=43;strokeOpacity=61;textOpacity=29;strokeColor=#102030;fontColor=#405060;"
        );
        assert!(set_text(&mut s, label, &patch).unwrap());
        assert!(s.undo());
        assert_eq!(text(&s, label), original);
        assert!(s.redo());
        let before = text(&s, label);
        assert!(set_text(&mut s, label, &format!("{before};strokeColor=#AABBCC;")).unwrap());
        let style = saved(&s, label);
        for key in ["opacity=43", "strokeOpacity=61", "textOpacity=29"] {
            assert_eq!(style.split(';').filter(|v| *v == key).count(), 1, "{style}");
        }
        let xml = write_drawio(&s).unwrap();
        let again = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        for doc in [&s, &again] {
            let prepared = rosoom_core::picture::PictureOptions::default().prepare(&doc.pages()[0]);
            if is_shape {
                let n = prepared.nodes.iter().find(|n| n.label == label).unwrap();
                assert_eq!(n.stroke[3], 67);
                assert_eq!(n.text_color[3], 74);
            } else {
                let e = prepared.edges.iter().find(|e| e.label == label).unwrap();
                assert_eq!(e.stroke.color[3], 67);
                assert_eq!(e.label_color.unwrap()[3], 74);
            }
            let value = doc.pages()[0].paint_opacities(cell(doc, label));
            assert_eq!(value, [43., if is_shape { 37. } else { 100. }, 61., 29.]);
            let (stroke, ink) = if is_shape {
                let n = shape(doc, label);
                assert_eq!(n.fill, Some([7, 138, 195, 41]));
                assert!(text(doc, label).contains("gradientColor=#901CAB"));
                (n.stroke, n.text_color)
            } else {
                let e = line(doc, label);
                (e.stroke.color, e.label_color.unwrap())
            };
            assert_eq!(stroke, [170, 187, 204, 67]);
            assert_eq!(ink, [64, 80, 96, 74]);
        }
    }
}

#[test]
fn locked_cells_and_layers_refuse_paint_without_history() {
    let mut s = session();
    for label in ["Fixed", "Red", "Thick"] {
        if label == "Red" {
            let mut layer = s.pages()[0].layers[0].clone();
            layer.locked = true;
            s.change_layer(0, 0, layer).unwrap();
        }
        let before = text(&s, label);
        for patch in ["strokeColor=#123ABC;", "opacity=0;", "textOpacity=0;"] {
            assert!(set_text(&mut s, label, &format!("{before};{patch}")).is_err());
            assert_eq!(text(&s, label), before);
        }
    }
    assert!(s.undo());
    assert!(!s.pages()[0].layers[0].locked);
    assert!(!s.undo());
}
