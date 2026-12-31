// SPDX-License-Identifier: MPL-2.0
//! Groups of draw.io with a label or a turn of their own. A file with one is
//! open for editing, and why another file is not is said in two languages.
use std::collections::BTreeSet;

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
fn a_copy_of_a_group_beside_it_has_ids_of_its_own() {
    // The least there is: a group with a label and nothing in it. Then one
    // that is turned, with a shape in it.
    let bare = cell("g", "1", "Team", "group;", [40, 40, 120, 60]);
    let turned = cell("g", "1", "Team", TURNED, [40, 40, 120, 60])
        + &cell("a", "g", "A", BOX, [20, 20, 40, 20]);
    for (cells, parts) in [(bare, 1), (turned, 2)] {
        let mut s = open(&file(&cells));
        let first = saved(&s);
        let id = node(&s, "Team").id;
        let copied = s.pages()[0].clipboard_xml(&[id], None).unwrap();
        s.duplicate_selection(0, 0, &[id], None, (200., 0.))
            .unwrap();
        s.paste_page(0, 0, &open(&copied).pages()[0], 400., 0.)
            .unwrap();
        // Saved twice, as the second save starts from other IDs.
        let mut s = open(&holds(&s));
        let id = node(&s, "Team").id;
        s.duplicate_selection(0, 0, &[id], None, (0., 200.))
            .unwrap();
        let again = open(&holds(&s));
        assert_eq!(again.pages()[0].nodes.len(), 4 * parts);
        let teams = again.pages()[0].nodes.iter().filter(|n| n.label == "Team");
        assert_eq!(teams.filter(|n| n.group).count(), 4);
        let last = saved(&again);
        for cell in cells.split_inclusive("</mxCell>") {
            assert!(
                first.contains(cell) && last.contains(cell),
                "{cell}\n{last}"
            );
        }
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
fn a_group_that_is_seen_without_its_shapes_stays_when_it_is_ungrouped() {
    // One with a label, and one without.
    for (label, paint) in [
        ("Team", "fillColor=#DAE8FC;"),
        ("", "strokeColor=#6C8EBF;"),
        ("", "group;fillColor=#DAE8FC;"),
    ] {
        let group = cell(
            "g",
            "1",
            label,
            &format!("group;{paint}"),
            [100, 100, 200, 120],
        );
        let o = cell("o", "1", "O", BOX, [400, 120, 60, 40]);
        let line = r#"<mxCell id="l" style="html=0;" edge="1" parent="1" source="o" target="g"><mxGeometry relative="1" as="geometry"/></mxCell>"#;
        let all = group.clone() + &cell("a", "g", "A", BOX, [20, 40, 60, 30]) + &o + line;
        let mut s = open(&file(&all));
        let first = saved(&s);
        let id = s.pages()[0].nodes.iter().find(|n| n.group).unwrap().id;
        let a = node(&s, "A").id;
        assert_eq!(s.ungroup_selection(0, &[id]).unwrap(), [a, id]);
        assert_eq!(node(&s, "A").group_id, None);
        assert_eq!(bounds(&s, "A"), [120., 140., 60., 30.]);
        let xml = holds(&s);
        assert!(xml.contains(&group) && xml.contains(line), "{xml}");
        // There is nothing more to take out of it.
        assert!(s.ungroup_selection(0, &[id]).is_err());
        assert!(s.undo());
        assert_eq!(saved(&s), first);
    }
}

#[test]
fn a_group_with_nothing_to_see_is_removed_when_it_is_ungrouped() {
    for style in [
        "group;gradientColor=#7EA6E0;",
        "group;fillColor=none;strokeColor=#000000;strokeWidth=0;strokeOpacity=0;",
        "group;fillColor=#DAE8FC;opacity=0;",
    ] {
        let cells = cell("g", "1", "Team", style, [100, 100, 200, 120])
            + &cell("a", "g", "A", BOX, [20, 40, 60, 30]);
        let mut s = open(&file(&cells));
        let (id, a) = (node(&s, "Team").id, node(&s, "A").id);
        assert_eq!(s.ungroup_selection(0, &[id]).unwrap(), [a], "{style}");
        assert!(!holds(&s).contains(r#"id="g""#), "{style}");
    }
}

#[test]
fn a_named_group_in_another_is_edited_and_deleted() {
    let cells = [
        cell("out", "1", "Outer", TEAM, [100, 100, 400, 250]),
        cell("in", "out", "Inner", TURNED, [60, 60, 200, 100]),
        cell("a", "in", "A", BOX, [20, 40, 60, 30]),
        cell("o", "1", "O", BOX, [560, 120, 60, 40]),
    ];
    let mut s = open(&file(&cells.concat()));
    let first = saved(&s);
    assert_eq!(edited(&s), viewed(&first));
    let (outer, inner) = (node(&s, "Outer").id, node(&s, "Inner").id);
    assert_eq!(node(&s, "Inner").group_id, Some(outer));
    assert_eq!(bounds(&s, "A"), [180., 200., 60., 30.]);
    s.set_node_label(0, inner, "الداخلية", None).unwrap();
    s.move_node(0, outer, 10., 20.).unwrap();
    assert_eq!(bounds(&s, "A"), [190., 220., 60., 30.]);
    assert_eq!(bounds(&s, "الداخلية"), [170., 180., 200., 100.]);
    let xml = holds(&s);
    assert!(xml.contains(cells[2].as_str()), "{xml}");
    // The inner one goes with what is in it, then the outer one.
    let left = |s: &DiagramSession| {
        let nodes = s.pages()[0].nodes.iter();
        nodes.map(|n| n.label.clone()).collect::<Vec<_>>()
    };
    s.remove_selection(0, &[inner]).unwrap();
    assert_eq!(left(&s), ["Outer", "O"]);
    let xml = holds(&s);
    assert!(!xml.contains(r#"id="in""#) && !xml.contains(r#"id="a""#));
    s.remove_selection(0, &[outer]).unwrap();
    assert_eq!(left(&s), ["O"]);
    assert!(!holds(&s).contains(r#"id="out""#));
    while s.undo() {}
    assert_eq!(saved(&s), first);
}

/// A group without a size, with this label.
fn bare(id: &str, parent: &str, label: &str) -> String {
    format!(
        r#"<mxCell id="{id}" value="{label}" style="group;transparentBounds=1;" vertex="1" parent="{parent}"><mxGeometry as="geometry"/></mxCell>"#
    )
}

fn joined(id: &str, from: &str, to: &str) -> String {
    format!(
        r#"<mxCell id="{id}" value="{id}" style="html=0;endArrow=none;" edge="1" parent="1" source="{from}" target="{to}"><mxGeometry relative="1" as="geometry"/></mxCell>"#
    )
}

/// The ends of a connector on the page.
fn ends(s: &DiagramSession, label: &str) -> [(f32, f32); 2] {
    let page = &s.pages()[0];
    let edge = page.edges.iter().find(|e| e.label == label).expect(label);
    let line = page.outline(edge);
    [line[0], line[line.len() - 1]]
}

/// Its box is that of what is in it, and its place in the file is an origin.
#[test]
fn a_group_without_a_size_is_as_large_as_what_is_in_it() {
    for (name, inner) in [("Team", "Inner"), ("الفريق", "الداخلية")] {
        let at = |id: &str, parent: &str, label: &str, style: &str, [x, y]: [i32; 2]| {
            format!(
                r#"<mxCell id="{id}" value="{label}" style="group;transparentBounds=1;{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" as="geometry"/></mxCell>"#
            )
        };
        let cells = [
            at("g", "1", name, "fontSize=14;", [100, 50]),
            cell("a", "g", "A", BOX, [20, 40, 60, 30]),
            at("in", "g", inner, "groupPadding=10 20;", [-40, 100]),
            cell("b", "in", "B", BOX, [10, 20, 60, 30]),
            cell("o", "1", "O", BOX, [400, 100, 60, 40]),
            joined("l", "o", "g"),
        ];
        let xml = file(&cells.concat());
        let mut s = open(&xml);
        assert_eq!(edited(&s), viewed(&xml));
        let first = saved(&s);
        // B is at 70, 170 and has 20 at its sides, and 10 above and below.
        assert_eq!(bounds(&s, inner), [50., 160., 100., 50.]);
        assert_eq!(bounds(&s, name), [50., 90., 130., 120.]);
        assert_eq!(node(&s, "B").group_id, Some(node(&s, inner).id));
        assert_eq!(ends(&s, "l")[1].0, 180., "at its border");

        let id = |s: &DiagramSession, label: &str| node(s, label).id;
        // What is in it moves: it grows, and only that shape is written.
        s.move_node(0, id(&s, "A"), 100., -30.).unwrap();
        assert_eq!(bounds(&s, name), [50., 60., 230., 150.]);
        assert_eq!(ends(&s, "l")[1].0, 280.);
        let after = holds(&s);
        for cell in cells.iter().filter(|c| !c.contains(r#"id="a""#)) {
            assert!(after.contains(cell.as_str()), "{cell}\n{after}");
        }
        assert!(s.undo());
        assert_eq!(saved(&s), first);
        assert_eq!(bounds(&s, name), [50., 90., 130., 120.]);

        // The whole group moves: only its origin is written.
        for _ in 0..3 {
            s.move_node(0, id(&s, name), 10., 20.).unwrap();
        }
        assert_eq!(bounds(&s, name), [80., 150., 130., 120.]);
        let after = holds(&s);
        assert!(after.contains(r#"<mxGeometry x="130" y="110" as="geometry"/>"#));
        for cell in &cells[1..] {
            assert!(after.contains(cell.as_str()), "{cell}\n{after}");
        }
        while s.undo() {}
        assert_eq!(saved(&s), first);

        // A larger box: what is in it grows.
        let next = Box2::new(20., 40., 260., 240.);
        s.resize_node(0, id(&s, name), next).unwrap();
        assert_eq!(bounds(&s, "A"), [160., 40., 120., 60.]);
        let b = bounds(&s, name);
        assert!(
            (b[0] - 20.).abs() < 25. && (b[2] - 260.).abs() < 50.,
            "{b:?}"
        );
        let xml = holds(&s);
        same(&s, &open(&xml), "resized");
        assert!(s.undo());
        assert_eq!(saved(&s), first);

        // Turned and flipped with what is in it.
        for motion in [Motion::FlipAcross, Motion::TurnRight] {
            assert!(s.stir_nodes(0, &[id(&s, name)], motion).unwrap());
            same(&s, &open(&holds(&s)), "stirred");
        }
        while s.undo() {}
        assert_eq!(saved(&s), first);

        // Without A it is as large as the other one in it, and with nothing in
        // it, it is where it was.
        s.remove_selection(0, &[id(&s, "A")]).unwrap();
        assert_eq!(bounds(&s, name), [50., 160., 100., 50.]);
        same(&s, &open(&holds(&s)), "less");
        s.remove_selection(0, &[id(&s, inner)]).unwrap();
        assert_eq!(bounds(&s, name), [100., 50., 1., 1.]);
        same(&s, &open(&holds(&s)), "empty");
        while s.undo() {}
        assert_eq!(saved(&s), first);

        // Its label goes along in a copy.
        let copied = s.pages()[0].clipboard_xml(&[id(&s, name)], None).unwrap();
        let mut blank = DiagramSession::new_blank(850., 500.).unwrap();
        blank
            .paste_page(0, 0, &open(&copied).pages()[0], 5., 5.)
            .unwrap();
        assert_eq!(bounds(&blank, name), [55., 95., 130., 120.]);
        assert_eq!(bounds(&blank, inner), [55., 165., 100., 50.]);
        let xml = holds(&blank);
        assert_eq!(xml.matches("transparentBounds=1").count(), 2, "{xml}");
        assert_eq!(xml.matches("groupPadding").count(), 1, "{xml}");
        // One in it that is moved makes the copy grow as well.
        let b = id(&blank, "B");
        blank.move_node(0, b, 200., 0.).unwrap();
        assert_eq!(bounds(&blank, inner), [255., 165., 100., 50.]);
        assert_eq!(bounds(&blank, name), [125., 95., 230., 120.]);
        same(&blank, &open(&holds(&blank)), "copied");

        // Taken apart, what was in it stays where it was.
        let line = s.pages()[0].edges[0].id;
        s.delete_edge(0, line).unwrap();
        s.ungroup_selection(0, &[id(&s, name)]).unwrap();
        assert_eq!(bounds(&s, "A"), [120., 90., 60., 30.]);
        assert_eq!(bounds(&s, inner), [50., 160., 100., 50.]);
        same(&s, &open(&holds(&s)), "taken apart");
    }
}

/// The bends and the free ends of a line in it count too.
#[test]
fn a_line_makes_a_group_without_a_size_larger() {
    let line = r#"<mxCell id="l" value="l" style="html=0;endArrow=none;edgeStyle=none;" edge="1" parent="g" source="a"><mxGeometry relative="1" as="geometry"><mxPoint x="5" y="5" as="sourcePoint"/><mxPoint x="200" y="60" as="targetPoint"/><Array as="points"><mxPoint x="150" y="120"/></Array></mxGeometry></mxCell>"#;
    let xml = file(&(bare("g", "1", "Team") + &cell("a", "g", "A", BOX, [30, 40, 60, 20]) + line));
    let mut s = open(&xml);
    let first = saved(&s);
    // The place of the end that is at A does not count.
    assert_eq!(bounds(&s, "Team"), [30., 40., 170., 80.]);
    assert_eq!(edited(&s), viewed(&xml));
    let edge = s.pages()[0].edges[0].id;
    assert!(s.move_edge(0, edge, 0., 50.).unwrap());
    assert_eq!(bounds(&s, "Team"), [30., 40., 170., 130.]);
    same(&s, &open(&saved(&s)), "moved");
    s.delete_edge(0, edge).unwrap();
    assert_eq!(bounds(&s, "Team"), [30., 40., 60., 20.]);
    while s.undo() {}
    assert_eq!(saved(&s), first);
    assert_eq!(bounds(&s, "Team"), [30., 40., 170., 80.]);
}

/// One that is hidden or locked is no reason to keep the file from being
/// edited, and neither is one that something else is around.
#[test]
fn groups_without_a_size_are_open_for_editing() {
    let a = cell("a", "g", "A", BOX, [30, 40, 60, 20]);
    let o = cell("o", "1", "O", BOX, [300, 40, 60, 20]);
    let outer = cell("out", "1", "Outer", BOX, [10, 20, 200, 100]);
    let locked = bare("g", "1", "Team").replace("group;", "group;locked=1;");
    let hidden = bare("g", "1", "Team").replace("vertex", r#"visible="0" vertex"#);
    // Without the key, but with no size either.
    let plain = bare("g", "1", "Team").replace("transparentBounds=1;", "");
    // A size that draw.io does not look at.
    let sized = cell(
        "g",
        "1",
        "Team",
        "group;transparentBounds=1;",
        [0, 0, 500, 500],
    );
    for (group, corner) in [
        (bare("g", "1", "Team"), [30., 40.]),
        (outer + &bare("g", "out", "Team"), [40., 60.]),
        (locked, [30., 40.]),
        (hidden, [30., 40.]),
        (plain, [30., 40.]),
        (sized, [30., 40.]),
    ] {
        let xml = file(&[&*group, &a, &o, &joined("l", "o", "g")].concat());
        let mut s = open(&xml);
        let [x, y] = corner;
        assert_eq!(bounds(&s, "Team"), [x, y, 60., 20.], "{group}");
        assert_eq!(edited(&s), viewed(&xml), "{group}");
        let o = node(&s, "O").id;
        s.move_node(0, o, 10., 10.).unwrap();
        assert!(saved(&s).contains(&group), "{group}");
    }
}

/// A shape or a group: its label, that of its group, whether it is one, and
/// where it is.
type Part = (String, String, bool, [f32; 5]);

/// All shapes and groups, and what every connector joins.
fn parts(s: &DiagramSession) -> (Vec<Part>, Vec<[String; 3]>) {
    let page = &s.pages()[0];
    let name = |id: Option<u64>| {
        let n = id.map(|id| {
            page.nodes
                .iter()
                .find(|n| n.id == id)
                .expect("a lost shape")
        });
        n.map_or("nothing".to_owned(), |n| n.label.clone())
    };
    let nodes = page.nodes.iter().map(|n| {
        let b = n.bounds;
        let place = [b.x, b.y, b.w, b.h, n.rotation_deg];
        (n.label.clone(), name(n.group_id), n.group, place)
    });
    let mut lines: Vec<_> = page
        .edges
        .iter()
        .map(|e| {
            let ends = [e.from_node, e.to_node].map(|end| name(end.map(|(id, _)| id)));
            let [from, to] = ends;
            [e.label.clone(), from, to]
        })
        .collect();
    lines.sort();
    (nodes.collect(), lines)
}

/// Nothing is missing, new or somewhere else.
fn same(a: &DiagramSession, b: &DiagramSession, when: &str) {
    let ((a, lines), (mut b, others)) = (parts(a), parts(b));
    assert_eq!(lines, others, "{when}");
    for part in &a {
        let found = b.iter().position(|other| {
            let near = |(x, y): (&f32, &f32)| {
                let away = (x - y).abs();
                // A whole turn is no turn.
                away < 0.1 || (away - 360.).abs() < 0.1
            };
            (&part.0, &part.1, part.2) == (&other.0, &other.1, other.2)
                && part.3.iter().zip(&other.3).all(near)
        });
        let found = found.unwrap_or_else(|| panic!("{when}: {part:?} is not in {b:?}"));
        b.remove(found);
    }
    assert!(b.is_empty(), "{when}: new {b:?}");
}

#[test]
fn no_edit_of_groups_loses_anything_in_the_file() {
    let shape =
        |id: &str, parent: &str, [x, y]: [i32; 2]| cell(id, parent, id, BOX, [x, y, 60, 30]);
    let xml = file(
        &[
            // Groups with a size in each other, and some without one.
            cell("Outer", "1", "Outer", TEAM, [40, 40, 400, 300]),
            cell("Inner", "Outer", "Inner", TURNED, [20, 20, 200, 100]),
            shape("A", "Inner", [10, 10]),
            shape("B", "Inner", [100, 40]),
            bare("h", "Outer", ""),
            shape("C", "h", [240, 40]),
            bare("k", "h", ""),
            shape("D", "k", [240, 140]),
            // One with a label of its own.
            bare("g", "1", "Bare"),
            shape("E", "g", [500, 60]),
            shape("F", "g", [500, 160]),
            shape("O", "1", [640, 100]),
            joined("one", "A", "D"),
            joined("two", "O", "Inner"),
            joined("three", "O", "E"),
        ]
        .concat(),
    );
    let labels = |s: &DiagramSession| {
        let mut labels: Vec<_> = s.pages()[0].nodes.iter().map(|n| n.label.clone()).collect();
        labels.sort();
        labels
    };
    let mut worked = BTreeSet::new();
    for start in 1..=12_u32 {
        let mut dice = start.wrapping_mul(0x9e37_79b9) | 1;
        let mut roll = |sides: usize| {
            dice ^= dice << 13;
            dice ^= dice >> 17;
            dice ^= dice << 5;
            dice as usize % sides
        };
        let mut s = open(&xml);
        for step in 0..30 {
            let ids: Vec<u64> = s.pages()[0].nodes.iter().map(|n| n.id).collect();
            let mut chosen = vec![ids[roll(ids.len())]];
            let other = ids[roll(ids.len())];
            if roll(2) == 0 && other != chosen[0] {
                chosen.push(other);
            }
            let before = s.clone();
            let what = roll(9);
            // One that is not possible, such as grouping what is in two
            // groups, is refused and changes nothing.
            let (kind, done) = match what {
                0 | 1 => ("group", s.group_selection(0, &chosen).map(|_| true)),
                2 | 3 => ("ungroup", s.ungroup_selection(0, &chosen).map(|_| true)),
                4 if ids.len() > 8 => ("delete", s.remove_selection(0, &chosen).map(|()| true)),
                4 | 5 if ids.len() < 30 => {
                    let copies = s.duplicate_selection(0, 0, &chosen, None, (15., 10.));
                    ("copy", copies.map(|_| true))
                }
                6 => {
                    let moved = s.move_selection(0, &chosen, 20., -10.);
                    ("move", moved.map(|()| true))
                }
                7 => ("flip", s.stir_nodes(0, &chosen, Motion::FlipAcross)),
                _ => ("turn", s.stir_nodes(0, &chosen, Motion::TurnRight)),
            };
            if matches!(done, Ok(true)) {
                worked.insert(kind);
            }
            let when = format!("run {start}, step {step}, action {what} {kind} {done:?}");
            let (was, now) = (labels(&before), labels(&s));
            let changed = parts(&before) != parts(&s);
            if done.is_err() {
                same(&before, &s, &when);
            } else if what >= 6 {
                assert_eq!(was, now, "{when}");
                assert_eq!(parts(&before).1, parts(&s).1, "{when}");
            } else if what == 2 || what == 3 {
                // Only groups go. Every shape is where it was.
                let shapes = |s: &DiagramSession| {
                    let nodes = s.pages()[0].nodes.iter().filter(|n| !n.group);
                    nodes.map(|n| (n.id, n.bounds)).collect::<Vec<_>>()
                };
                assert_eq!(shapes(&before), shapes(&s), "{when}");
                assert_eq!(parts(&before).1, parts(&s).1, "{when}");
            }
            let xml = saved(&s);
            let again = open(&xml);
            same(&s, &again, &when);
            match roll(4) {
                0 if done.is_ok() && s.undo() => {
                    // A turn that changes nothing is no step of its own.
                    if changed {
                        same(&before, &s, &format!("{when}, undone"));
                        worked.insert("undo");
                    }
                    let xml = saved(&s);
                    same(&s, &open(&xml), &format!("{when}, undone"));
                }
                1 => s = again,
                _ => {}
            }
        }
    }
    // The runs are the same each time, so none of them is ever only refused.
    for kind in [
        "group", "ungroup", "delete", "copy", "move", "flip", "turn", "undo",
    ] {
        assert!(worked.contains(kind), "{kind} never worked: {worked:?}");
    }
}

#[test]
fn a_page_with_too_much_in_it_is_not_called_damaged() {
    let deep = "<a>".repeat(80) + &"</a>".repeat(80);
    for inside in [deep, "<b/>".repeat(144_001)] {
        let page = format!("<mxGraphModel><root>{inside}</root></mxGraphModel>");
        let page = page.replace('<', "&lt;").replace('>', "&gt;");
        let xml = format!("<mxfile><diagram>{page}</diagram></mxfile>");
        let error = DiagramSession::from_drawio(xml.as_bytes()).err().unwrap();
        assert_eq!(Refusal::of(&error), Some(Refusal::Large), "{error:#}");
    }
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
    let shapes =
        cell("a", "g", "A", BOX, [30, 40, 60, 20]) + &cell("b", "g", "B", BOX, [130, 40, 60, 20]);
    let mut s = open(&file(&(bare.to_owned() + &shapes)));
    // The group stays as it is in the file, and all else is there again.
    let check = |s: &DiagramSession, when: &str, labels: &[&str]| {
        let xml = saved(s);
        assert!(xml.contains(bare), "{when}: {xml}");
        let again = open(&xml);
        same(s, &again, when);
        let mut found: Vec<_> = again.pages()[0].nodes.iter().map(|n| &n.label).collect();
        found.sort();
        assert_eq!(found, labels, "{when}");
        again
    };
    let ids = [node(&s, "A").id, node(&s, "B").id];
    let mut steps = vec![s.clone()];
    s.move_node(0, ids[0], 5., 5.).unwrap();
    let again = check(&s, "moved", &["A", "B", "Bare"]);
    assert_eq!(bounds(&again, "A"), [35., 45., 60., 20.]);

    // Shapes of the group are copied without it.
    steps.push(s.clone());
    let copied = s.pages()[0].clipboard_xml(&ids, None).unwrap();
    s.paste_page(0, 0, &open(&copied).pages()[0], 0., 100.)
        .unwrap();
    check(&s, "pasted", &["A", "A", "B", "B", "Bare"]);
    steps.push(s.clone());
    s.duplicate_selection(0, 0, &ids, None, (0., 200.)).unwrap();
    check(&s, "duplicated", &["A", "A", "A", "B", "B", "B", "Bare"]);
    steps.push(s.clone());
    s.remove_selection(0, &ids).unwrap();
    check(&s, "deleted", &["A", "A", "B", "B", "Bare"]);

    let labels: [&[&str]; 4] = [
        &["A", "B", "Bare"],
        &["A", "B", "Bare"],
        &["A", "A", "B", "B", "Bare"],
        &["A", "A", "A", "B", "B", "B", "Bare"],
    ];
    for (before, labels) in steps.iter().zip(labels).rev() {
        assert!(s.undo());
        same(before, &s, "undone");
        check(&s, "undone", labels);
    }
    assert!(saved(&s).contains(&shapes));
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
        (Refusal::Far, cell("x", "1", "", "", [0, 0, 200_000, 40])),
        (Refusal::Unusual, shape("a", "1", "fontSize=200000;")),
        (Refusal::Nested, shape("a", "b", "") + &shape("b", "a", "")),
        (
            Refusal::LayerName,
            format!(r#"<mxCell id="l" value="{}" parent="0"/>"#, "name ".repeat(40)),
        ),
        (Refusal::SameId, shape("a", "1", "") + &shape("a", "1", "")),
        (Refusal::NoEnd, line(r#" source="gone""#)),
        (
            Refusal::OnConnector,
            line("") + &shape("badge", "line", "") + &shape("inner", "badge", "")
                + &line(r#" source="inner""#).replace("line", "second"),
        ),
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
    assert_eq!(why("%PDF-1.7\n%%EOF"), Some(Refusal::NoDiagram));
    tried.push(Refusal::NoDiagram);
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
