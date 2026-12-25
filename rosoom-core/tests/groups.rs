// SPDX-License-Identifier: MPL-2.0
//! Groups of draw.io with a label or a turn of their own. A file with one is
//! open for editing, and why another file is not is said in two languages.
use rosoom_core::{
    Align, Anchor, Box2, Fill, Item, Page, Transform,
    edit::{DiagramNode, DiagramSession, Lettering, Motion, Port, Retype},
    refusal::Refusal,
    write::write_drawio,
};

const GREEN: [u8; 4] = [0, 255, 0, 255];

fn cell(id: &str, parent: &str, value: &str, style: &str, [x, y, w, h]: [i32; 4]) -> String {
    format!(
        r#"<mxCell id="{id}" value="{value}" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
    )
}

const BOX: &str = "html=0;fillColor=#00FF00;myKey=1;";
const TEAM: &str = "group;fontSize=14;align=left;rounded=1;fontColor=#CC0000;myKey=7;";
const TURNED: &str = "group;rotation=90;verticalAlign=middle;";

/// The cells of the first page: a group with a label, a turned one as draw.io
/// writes it, whose shape has a turn of its own, and a shape beside them.
fn cells() -> Vec<String> {
    let line = |id: &str, parent: &str, from: &str, to: &str| {
        format!(
            r#"<mxCell id="{id}" style="html=0;endArrow=none;" edge="1" parent="{parent}" source="{from}" target="{to}"><mxGeometry relative="1" as="geometry"/></mxCell>"#
        )
    };
    vec![
        cell("team", "1", "Team", TEAM, [100, 100, 200, 120]),
        cell("a", "team", "A", BOX, [20, 40, 60, 30]),
        cell("b", "team", "B", BOX, [120, 60, 60, 30]),
        line("ab", "team", "a", "b"),
        // It is seen from 460 to 540 and from 40 to 240.
        cell("turned", "1", "Turned", TURNED, [400, 100, 200, 80]),
        cell(
            "c",
            "turned",
            "C",
            "html=0;fillColor=#00FF00;myKey=1;rotation=90;",
            [70, -20, 60, 30],
        ),
        cell("o", "1", "O", BOX, [660, 120, 60, 40]),
        line("oc", "1", "o", "turned"),
    ]
}

const RICH: &str = r#"<mxCell id="rich" value="&lt;b&gt;Sales&lt;/b&gt; 2026" style="group;html=1;" vertex="1" connectable="0" parent="1"><mxGeometry x="40" y="60" width="160" height="90" as="geometry"/></mxCell>"#;

fn file(cells: &str) -> String {
    format!(
        r#"<mxGraphModel pageWidth="850" pageHeight="500"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
    )
}

fn drawing() -> String {
    let second = RICH.to_owned() + &cell("d", "rich", "D", BOX, [20, 40, 60, 30]);
    format!(
        r#"<mxfile><diagram name="One">{}</diagram><diagram name="Two">{}</diagram></mxfile>"#,
        file(&cells().concat()),
        file(&second)
    )
}

fn open(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap_or_else(|e| panic!("{e:#}: {xml}"))
}

fn saved(s: &DiagramSession) -> String {
    write_drawio(s).unwrap()
}

fn node<'a>(s: &'a DiagramSession, label: &str) -> &'a DiagramNode {
    let mut nodes = s.pages().iter().flat_map(|p| &p.nodes);
    nodes.find(|n| n.label == label).expect(label)
}

/// Text or a green shape: what it says, where its middle and its upper left
/// corner are, turned as they are seen, and how a text looks.
type Seen = (String, [i32; 4], String);

fn look(items: &[Item], turn: Transform, found: &mut Vec<Seen>) {
    let place = |x: f32, y: f32| {
        [
            turn.sx * x + turn.kx * y + turn.tx,
            turn.ky * x + turn.sy * y + turn.ty,
        ]
        .map(|v| (v * 10.).round() as i32)
    };
    let places = |b: Box2, x: f32, y: f32| {
        let (mx, my) = b.center();
        let ([a, b], [c, d]) = (place(mx, my), place(b.x + x, b.y + y));
        [a, b, c, d]
    };
    for item in items {
        match item {
            Item::Text(t) => found.push((
                t.text.clone(),
                places(t.bounds, t.insets[0], t.insets[1]),
                format!("{:?} {:?} {} {:?}", t.align, t.anchor, t.size, t.color),
            )),
            Item::Shape(s) if matches!(s.fill, Some(Fill::Solid(GREEN))) => {
                let r = s.path.bounds();
                let b = Box2::new(r.left(), r.top(), r.width(), r.height());
                found.push((String::new(), places(b, 0., 0.), String::new()));
            }
            Item::Group {
                items, transform, ..
            } => look(items, turn.pre_concat(*transform), found),
            _ => {}
        }
    }
}

fn seen(page: &Page) -> Vec<Seen> {
    let mut found = Vec::new();
    look(&page.items, Transform::identity(), &mut found);
    found.sort();
    found
}

/// All pages in the editor.
fn edited(s: &DiagramSession) -> Vec<Vec<Seen>> {
    let pages = s.pages().iter();
    pages.map(|p| seen(&p.lower().unwrap())).collect()
}

fn viewed(xml: &str) -> Vec<Vec<Seen>> {
    let doc = rosoom_core::parse(xml.as_bytes()).unwrap();
    doc.pages.iter().map(seen).collect()
}

/// What is seen now is still seen in the saved file, in both readers.
fn holds(s: &DiagramSession) -> String {
    let xml = saved(s);
    let now = edited(s);
    assert_eq!(edited(&open(&xml)), now, "{xml}");
    assert_eq!(viewed(&xml), now, "{xml}");
    xml
}

fn bounds(s: &DiagramSession, label: &str) -> [f32; 4] {
    let b = node(s, label).bounds;
    [b.x, b.y, b.w, b.h]
}

#[test]
fn both_groups_are_open_for_editing_on_every_page() {
    let xml = drawing();
    let s = open(&xml);
    assert_eq!(edited(&s), viewed(&xml));
    let first = &edited(&s)[0];
    assert_eq!(first.len(), 10, "six labels and four shapes: {first:?}");
    // The label of a group is at the top of it, and its other keys count too.
    let team = first.iter().find(|t| t.0 == "Team").unwrap();
    assert_eq!(team.1[2..], [1020, 1070]);
    assert!(team.2.starts_with("Left Top 14"), "{team:?}");
    // That of the turned one is turned about the middle of the group. The
    // shape in it stays where the file has it.
    let turned = first.iter().find(|t| t.0 == "Turned").unwrap();
    assert_eq!(turned.1[..2], [5000, 1400]);
    assert!(turned.1[2] > 5000 && turned.1[3] < 1400, "{turned:?}");
    let c = first.iter().find(|t| t.0 == "C").unwrap();
    assert_eq!(c.1[..2], [5000, 950]);
    let groups = |page: usize| s.pages()[page].nodes.iter().filter(|n| n.group).count();
    assert_eq!((groups(0), groups(1)), (2, 1));
    let bold =
        |words: std::ops::Range<usize>| node(&s, "Sales 2026").typeface_at(&words).unwrap().bold;
    assert!(bold(0..5) && !bold(6..10));
}

#[test]
fn a_save_leaves_groups_as_they_are() {
    let xml = drawing();
    let mut s = open(&xml);
    let whole = saved(&s);
    for cell in cells().iter().map(String::as_str).chain([RICH]) {
        assert!(whole.contains(cell), "{cell}\n{whole}");
    }
    // The same after an edit beside them.
    let o = node(&s, "O").id;
    s.move_node(0, o, 0., 100.).unwrap();
    let after = holds(&s);
    for cell in cells().iter().map(String::as_str).chain([RICH]) {
        let moved = cell.contains(r#"id="o""#);
        assert_eq!(after.contains(cell), !moved, "{cell}\n{after}");
    }
    assert!(s.undo());
    assert_eq!(saved(&s), whole);
}

#[test]
fn the_label_of_a_group_is_edited_like_any_other() {
    for (label, style) in [("Team", TEAM), ("Turned", TURNED)] {
        let mut s = open(&drawing());
        let first = saved(&s);
        let id = node(&s, label).id;
        let whose = Lettering::Shape(id);
        assert!(!node(&s, label).is_mute());
        assert!(s.pages()[0].typeface(whose).is_some());
        assert!(s.pages()[0].label_rows(id).is_some());
        s.set_node_label(0, id, "فريق المبيعات", None).unwrap();
        let xml = holds(&s);
        let start = format!(r#"value="فريق المبيعات" style="{style}""#);
        assert!(xml.contains(&start), "{xml}");
        let changes = [Retype::Bold(true), Retype::Align(Align::Right)];
        assert!(s.retype(0, &[whose], &changes).unwrap());
        assert!(
            s.retype(0, &[whose], &[Retype::Anchor(Anchor::Bottom)])
                .unwrap()
        );
        let xml = holds(&s);
        for key in [
            "fontStyle=1;",
            "align=right;",
            "verticalAlign=bottom;",
            "group;",
        ] {
            assert!(xml.contains(key), "{key}: {xml}");
        }
        // Only its first word.
        let first_word = 0.."فريق".len();
        assert!(
            s.retype_words(0, id, first_word, &Retype::Italic(true))
                .unwrap()
        );
        let again = open(&saved(&s));
        let italic = |words: std::ops::Range<usize>| {
            let group = node(&again, "فريق المبيعات");
            group.typeface_at(&words).unwrap().italic
        };
        assert!(italic(0..2) && !italic("فريق ".len().."فريق المبيعات".len()));
        let last = saved(&s);
        while s.undo() {}
        assert_eq!(saved(&s), first);
        while s.redo() {}
        assert_eq!(saved(&s), last);
    }
}

#[test]
fn a_group_takes_its_label_and_its_shapes_along() {
    for (label, inside) in [("Team", "A"), ("Turned", "C")] {
        let mut s = open(&drawing());
        let first = saved(&s);
        let (group, shape) = (bounds(&s, label), bounds(&s, inside));
        s.move_node(0, node(&s, label).id, 30., -10.).unwrap();
        let by = |[x, y, w, h]: [f32; 4]| [x + 30., y - 10., w, h];
        assert_eq!(bounds(&s, label), by(group));
        assert_eq!(bounds(&s, inside), by(shape));
        let xml = holds(&s);
        // What is in it keeps its place in the group.
        let cells = cells();
        let in_it = cells.iter().find(|c| c.contains(&format!("\"{inside}\"")));
        assert!(xml.contains(in_it.unwrap().as_str()), "{xml}");
        assert!(s.undo());
        assert_eq!(saved(&s), first);
    }
}

#[test]
fn shapes_in_a_turned_group_go_where_they_are_put() {
    let mut s = open(&drawing());
    let first = saved(&s);
    let c = node(&s, "C").id;
    s.move_node(0, c, 25., 40.).unwrap();
    assert_eq!(bounds(&s, "C"), [495., 120., 60., 30.]);
    assert!(holds(&s).contains(r#"x="95" y="20" width="60""#));
    s.resize_node(0, c, Box2::new(480., 110., 90., 40.))
        .unwrap();
    assert_eq!(bounds(&s, "C"), [480., 110., 90., 40.]);
    assert_eq!(node(&s, "C").rotation_deg, 90.);
    holds(&s);
    // The group itself has another size, and what is in it stays in place.
    let turned = node(&s, "Turned").id;
    s.resize_node(0, turned, Box2::new(400., 100., 240., 100.))
        .unwrap();
    assert_eq!(bounds(&s, "C"), [480., 110., 90., 40.]);
    assert_eq!(node(&s, "Turned").rotation_deg, 90.);
    let xml = holds(&s);
    assert!(xml.contains(TURNED), "{xml}");
    // A new shape from the outside, with a connector to the one inside.
    let o = node(&s, "O").id;
    s.add_edge(0, (o, Port::West), (c, Port::Center), false, "")
        .unwrap();
    let ends = |s: &DiagramSession| {
        let page = &s.pages()[0];
        let line = page.edges.last().unwrap();
        page.outline(line)
    };
    let again = open(&holds(&s));
    assert_eq!(ends(&again), ends(&s));
    while s.undo() {}
    assert_eq!(saved(&s), first);
}

#[test]
fn a_connector_meets_a_turned_group_where_it_is_seen() {
    let mut s = open(&drawing());
    let end = |s: &DiagramSession| {
        let page = &s.pages()[0];
        let turned = page.nodes.iter().find(|n| n.label == "Turned").unwrap().id;
        let line = page.edges.iter().find(|e| {
            let to = e.to_node.map(|(id, _)| id);
            to == Some(turned)
        });
        *page.outline(line.unwrap()).last().unwrap()
    };
    let (x, y) = end(&s);
    assert!((x - 540.).abs() < 1. && (y - 140.).abs() < 1., "{x} {y}");
    s.move_node(0, node(&s, "Turned").id, -50., 0.).unwrap();
    let (x, _) = end(&s);
    assert!((x - 490.).abs() < 1., "{x}");
    assert_eq!(end(&open(&saved(&s))), end(&s));
}

#[test]
fn groups_are_pasted_with_their_label_and_turn() {
    let source = open(&drawing());
    for label in ["Team", "Turned", "Sales 2026"] {
        let from = usize::from(label == "Sales 2026");
        let id = node(&source, label).id;
        let copied = source.pages()[from].clipboard_xml(&[id], None).unwrap();
        // From draw.io, all of the page is in the clipboard as it is here.
        let own = open(&copied);
        let mut s = DiagramSession::new_blank(850., 500.).unwrap();
        s.paste_page(0, 0, &own.pages()[0], 0., 0.).unwrap();
        let group = node(&s, label);
        assert!(group.group && !group.is_mute());
        assert_eq!(group.rotation_deg, node(&source, label).rotation_deg);
        holds(&s);
        // Everything of it is where it was, seen from the group.
        let below = |s: &DiagramSession, page: usize| {
            let (id, b) = (node(s, label).id, node(s, label).bounds);
            let one = s.pages()[page].fragment(&[id], None).unwrap();
            let all = seen(&one.lower().unwrap());
            let (x, y) = ((b.x * 10.).round() as i32, (b.y * 10.).round() as i32);
            all.into_iter()
                .map(|(t, [a, b, c, d], l)| (t, [a - x, b - y, c - x, d - y], l))
                .collect::<Vec<_>>()
        };
        assert_eq!(below(&s, 0), below(&source, from), "{label}");
        assert!(s.undo());
        assert!(s.pages()[0].nodes.is_empty());
    }
}

#[test]
fn a_mirror_leans_a_turned_group_the_other_way() {
    let xml = file(&cell(
        "g",
        "1",
        "Lean",
        "group;rotation=30;",
        [100, 100, 200, 80],
    ));
    let mut s = open(
        &(xml.replace(
            "</root>",
            &(cell("a", "g", "A", BOX, [0, 0, 40, 20]) + "</root>"),
        )),
    );
    let first = edited(&s);
    let g = [node(&s, "Lean").id];
    assert!(s.stir_nodes(0, &g, Motion::FlipAcross).unwrap());
    assert_eq!(node(&s, "Lean").rotation_deg, 330.);
    assert_eq!(bounds(&s, "A"), [260., 100., 40., 20.]);
    holds(&s);
    assert!(s.stir_nodes(0, &g, Motion::FlipAcross).unwrap());
    assert_eq!(edited(&s), first);
    // By a quarter, its box is upended and the label leans as before.
    assert!(s.stir_nodes(0, &g, Motion::TurnRight).unwrap());
    assert_eq!(bounds(&s, "Lean"), [160., 40., 80., 200.]);
    assert_eq!(node(&s, "Lean").rotation_deg, 30.);
    holds(&s);
    for _ in 0..3 {
        assert!(s.stir_nodes(0, &g, Motion::TurnRight).unwrap());
    }
    assert_eq!(edited(&s), first);
}

#[test]
fn ungrouping_takes_the_label_away_and_undo_brings_it_back() {
    let mut s = open(&drawing());
    let first = saved(&s);
    let team = node(&s, "Team").id;
    s.ungroup_selection(0, &[team]).unwrap();
    assert!(!holds(&s).contains("\"Team\""));
    assert_eq!(bounds(&s, "A"), [120., 140., 60., 30.]);
    assert!(s.undo());
    assert_eq!(saved(&s), first);
}

#[test]
fn a_group_is_no_lane_table_or_shape_whatever_its_style_says() {
    for more in [
        "childLayout=stackLayout;container=1;startSize=30;",
        "childLayout=tableLayout;container=1;",
        "flipH=1;direction=north;rosoomFrame=1;",
        "absoluteArcSize=1;arcSize=9;rounded=1;",
    ] {
        let cells = cell(
            "g",
            "1",
            "Name",
            &format!("group;{more}"),
            [100, 100, 200, 120],
        ) + &cell("a", "g", "A", BOX, [20, 40, 60, 30]);
        let xml = file(&cells);
        let mut s = open(&xml);
        assert_eq!(edited(&s), viewed(&xml), "{more}");
        let g = node(&s, "Name").id;
        assert!(s.pages()[0].pool_part(g).is_none(), "{more}");
        s.move_node(0, node(&s, "A").id, 10., 0.).unwrap();
        assert_eq!(bounds(&s, "A"), [130., 140., 60., 30.], "{more}");
        assert!(holds(&s).contains(&cells[..cells.find("</mxCell>").unwrap()]));
    }
}

#[test]
fn a_group_without_a_label_has_nothing_to_write_in() {
    let turned = cell("g", "1", "", "group;rotation=20;", [100, 100, 200, 80]);
    let xml = file(&(turned.clone() + &cell("a", "g", "A", BOX, [0, 0, 40, 20])));
    let mut s = open(&xml);
    let group = s.pages()[0].nodes.iter().find(|n| n.group).unwrap();
    let id = group.id;
    assert!(group.is_mute() && group.rotation_deg == 20.);
    assert!(s.pages()[0].typeface(Lettering::Shape(id)).is_none());
    assert!(s.pages()[0].label_rows(id).is_none());
    assert_eq!(edited(&s), viewed(&xml));
    s.move_node(0, node(&s, "A").id, 5., 5.).unwrap();
    assert!(holds(&s).contains(&turned));
    // One that it is given stands where draw.io puts it.
    s.set_node_label(0, id, "New", None).unwrap();
    holds(&s);
    // A turn that is no number is no reason to refuse the file.
    open(&xml.replace("rotation=20", "rotation=steep"));
}

#[test]
fn a_group_without_a_size_does_not_keep_the_file_from_being_edited() {
    let bare = r#"<mxCell id="g" value="Bare" style="group;transparentBounds=1;" vertex="1" parent="1"><mxGeometry as="geometry"/></mxCell>"#;
    let mut s = open(&file(
        &(bare.to_owned() + &cell("a", "g", "A", BOX, [30, 40, 60, 20])),
    ));
    s.move_node(0, node(&s, "A").id, 5., 5.).unwrap();
    let xml = saved(&s);
    assert!(xml.contains(bare), "{xml}");
    assert_eq!(bounds(&open(&xml), "A"), [35., 45., 60., 20.]);
}

#[test]
fn a_file_that_is_refused_says_why() {
    let at = r#"<mxGeometry x="0" y="0" width="80" height="40" as="geometry"/>"#;
    let shape = |id: &str, parent: &str, style: &str| cell(id, parent, "", style, [0, 0, 80, 40]);
    let line = |end: &str| {
        format!(
            r#"<mxCell id="line" edge="1" parent="1"{end}><mxGeometry relative="1" as="geometry"><mxPoint as="sourcePoint"/><mxPoint x="90" as="targetPoint"/></mxGeometry></mxCell>"#
        )
    };
    let cases = [
        (
            Refusal::Hidden,
            r#"<mxCell id="x" parent="1" visible="0"/>"#.to_owned(),
        ),
        (
            Refusal::OnConnector,
            line("") + &shape("on", "line", "") + &shape("in", "on", ""),
        ),
        (
            Refusal::Relative,
            format!(
                r#"<mxCell id="x" vertex="1" parent="1">{}</mxCell>"#,
                at.replace("x=\"0\"", "relative=\"1\"")
            ),
        ),
        (
            Refusal::Sizeless,
            r#"<mxCell id="x" style="group;" collapsed="1" vertex="1" parent="1"><mxGeometry as="geometry"/></mxCell>"#.to_owned(),
        ),
        (
            Refusal::Far,
            cell("x", "1", "", "", [200_000, 0, 80, 40]),
        ),
        (Refusal::Nested, shape("a", "b", "") + &shape("b", "a", "")),
        (
            Refusal::LayerName,
            format!(r#"<mxCell id="l" value="{}" parent="0"/>"#, "name ".repeat(40)),
        ),
        (Refusal::SameId, shape("a", "1", "") + &shape("a", "1", "")),
        (Refusal::NoEnd, line(r#" source="gone""#)),
        (
            Refusal::LongStyle,
            shape("a", "1", &format!("myKey={};", "x".repeat(5000))),
        ),
        (Refusal::Unusual, shape("a", "1", "fontSize=600;")),
        (
            Refusal::Broken,
            shape("a", "1", "").replace("x=\"0\"", "x=\"here\""),
        ),
    ];
    let why = |xml: &str| {
        let error = DiagramSession::from_drawio(xml.as_bytes()).err();
        Refusal::of(&error.unwrap_or_else(|| panic!("it opened: {xml}")))
    };
    let mut tried = Vec::new();
    for (reason, cells) in cases {
        assert_eq!(why(&file(&cells)), Some(reason), "{cells}");
        tried.push(reason);
    }
    let page = format!("<diagram>{}</diagram>", file(""));
    let many = format!("<mxfile>{}</mxfile>", page.repeat(65));
    assert_eq!(why(&many), Some(Refusal::Large));
    tried.push(Refusal::Large);
    // Another kind of file is no damaged drawing.
    assert_eq!(why("<svg xmlns='http://www.w3.org/2000/svg'/>"), None);
    assert_eq!(why("a letter"), None);
    for reason in Refusal::ALL {
        assert!(tried.contains(&reason), "{reason:?} was not tried");
        let (english, arabic) = (reason.reason(false), reason.reason(true));
        assert!(english.is_ascii() && english.ends_with('.'), "{english}");
        assert!(arabic.contains(|c: char| ('\u{620}'..'\u{64B}').contains(&c)));
        let same = |r: &&Refusal| r.reason(false) == english || r.reason(true) == arabic;
        assert_eq!(Refusal::ALL.iter().filter(same).count(), 1);
    }
}
