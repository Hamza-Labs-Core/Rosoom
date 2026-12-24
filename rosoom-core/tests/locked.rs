// SPDX-License-Identifier: MPL-2.0
//! Files with locked, hidden and folded shapes: all else can be edited, and
//! these are the same in draw.io after a save.
use rosoom_core::{
    Item,
    edit::{DiagramNode, DiagramSession},
    write::write_drawio,
};

const LOCK: &str =
    "movable=0;resizable=0;rotatable=0;deletable=0;editable=0;locked=1;connectable=0;";

fn shape(id: &str, parent: &str, more: &str, style: &str, b: [i32; 4]) -> String {
    let [x, y, w, h] = b;
    format!(
        r#"<mxCell id="{id}" value="{id}" style="html=0;{style}" vertex="1" parent="{parent}" {more}><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
    )
}

fn line(id: &str, parent: &str, from: &str, to: &str) -> String {
    format!(
        r#"<mxCell id="{id}" style="html=0;" edge="1" parent="{parent}" source="{from}" target="{to}"><mxGeometry relative="1" as="geometry"/></mxCell>"#
    )
}

fn file(cells: &[String]) -> String {
    format!(
        r#"<mxGraphModel pageWidth="900" pageHeight="900"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}</root></mxGraphModel>"#,
        cells.concat()
    )
}

fn open(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap_or_else(|e| panic!("{e:#}\n{xml}"))
}

fn node<'a>(s: &'a DiagramSession, label: &str) -> &'a DiagramNode {
    let mut nodes = s.pages()[0].nodes.iter();
    nodes.find(|n| n.label == label).unwrap()
}

fn id(s: &DiagramSession, label: &str) -> u64 {
    node(s, label).id
}

/// The words that are seen on the page.
fn seen(s: &DiagramSession) -> Vec<String> {
    fn words(items: &[Item], found: &mut Vec<String>) {
        for item in items {
            match item {
                Item::Text(t) if !t.text.trim().is_empty() => found.push(t.text.clone()),
                Item::Group { items, .. } => words(items, found),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    words(&s.pages()[0].lower().unwrap().items, &mut found);
    found.sort();
    found
}

/// The ends of every line that is seen.
fn lines(s: &DiagramSession) -> Vec<[(f32, f32); 2]> {
    let page = s.pages()[0].lower().unwrap();
    let line = |item: &Item| match item {
        Item::Connector { points, .. } => Some([points[0], *points.last().unwrap()]),
        _ => None,
    };
    page.items.iter().filter_map(line).collect()
}

/// The tag of a cell in a saved file.
fn cell<'a>(xml: &'a str, id: &str) -> &'a str {
    let at = xml.find(&format!(r#" id="{id}""#)).unwrap();
    let at = xml[..at].rfind('<').unwrap();
    let rest = &xml[at..];
    let end = rest.find("</mxCell>").unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn a_locked_shape_stays_and_all_else_can_be_changed() {
    for (style, more) in [
        (LOCK, ""),
        ("locked=1;", ""),
        ("movable=0;", ""),
        ("editable=0;", ""),
        ("", r#"locked="1""#),
    ] {
        let mut s = open(&file(&[
            shape("fixed", "1", more, style, [40, 40, 100, 60]),
            shape("free", "1", "", "", [300, 40, 100, 60]),
        ]));
        let (fixed, free) = (id(&s, "fixed"), id(&s, "free"));
        assert_eq!(seen(&s), ["fixed", "free"]);
        assert!(node(&s, "fixed").locked && !node(&s, "free").locked);
        assert_eq!(s.pages()[0].selectable(), [free]);
        assert_eq!(s.hit_test_node(0, 90., 70.), None);
        assert_eq!(s.pages()[0].locked_at(90., 70.), Some(fixed));
        assert_eq!(s.pages()[0].locked_at(350., 70.), None);
        let was = s.pages()[0].clone();
        assert!(s.move_node(0, fixed, 10., 0.).is_err());
        assert!(s.set_node_label(0, fixed, "new", None).is_err());
        assert!(
            s.set_node_style(0, fixed, None, Some([1; 4]), None)
                .is_err()
        );
        assert!(s.set_node_ink(0, fixed, [1; 4]).is_err());
        assert!(s.delete_nodes(0, &[free, fixed]).is_err());
        assert!(s.bring_to_front(0, fixed).is_err());
        assert_eq!(s.pages()[0], was);

        let before = write_drawio(&s).unwrap();
        s.move_node(0, free, 10., 0.).unwrap();
        let saved = write_drawio(&s).unwrap();
        assert_eq!(
            cell(&saved, "fixed"),
            cell(&before, "fixed"),
            "{style}{more}"
        );
        assert!(cell(&saved, "fixed").contains(style) && saved.contains(more));

        // Unlocked, nothing in the file keeps draw.io from changing it.
        s.lock(0, &[fixed], &[], false).unwrap();
        s.move_node(0, fixed, 10., 0.).unwrap();
        let saved = write_drawio(&s).unwrap();
        for key in ["locked", "movable", "editable", "deletable", "connectable"] {
            assert!(!cell(&saved, "fixed").contains(key), "{key}: {saved}");
        }
        assert!(!node(&open(&saved), "fixed").locked);
    }
}

#[test]
fn locking_writes_what_draw_io_writes() {
    let mut s = open(&file(&[
        shape("a", "1", "", "", [40, 40, 100, 60]),
        shape("b", "1", "", "", [300, 40, 100, 60]),
        line("ab", "1", "a", "b"),
    ]));
    let before = write_drawio(&s).unwrap();
    let (a, edge) = (id(&s, "a"), s.pages()[0].edges[0].id);
    s.lock(0, &[a], &[edge], true).unwrap();
    assert!(s.lock(0, &[a], &[edge], true).is_err(), "locked already");
    assert!(s.set_edge_label(0, edge, "new".into(), None).is_err());
    assert!(s.delete_edge(0, edge).is_err());
    let saved = write_drawio(&s).unwrap();
    for part in LOCK.split_terminator(';') {
        assert!(cell(&saved, "a").contains(part), "{part}: {saved}");
        assert!(cell(&saved, "ab").contains(part), "{part}: {saved}");
        assert!(!cell(&saved, "b").contains(part), "{part}: {saved}");
    }
    let again = open(&saved);
    assert!(node(&again, "a").locked && again.pages()[0].edges[0].locked);
    // The line still follows the shape that is free.
    let end = lines(&s)[0][1];
    let b = id(&s, "b");
    s.move_node(0, b, 50., 0.).unwrap();
    assert_eq!(lines(&s)[0][1], (end.0 + 50., end.1));
    assert!(s.undo() && s.undo());
    assert_eq!(write_drawio(&s).unwrap(), before);
}

#[test]
fn what_is_in_a_locked_shape_is_locked_with_it() {
    let mut s = open(&file(&[
        shape(
            "lane",
            "1",
            "",
            &format!("swimlane;{LOCK}"),
            [40, 40, 300, 200],
        ),
        shape("step", "lane", "", "", [20, 60, 100, 60]),
        shape("free", "1", "", "", [500, 40, 60, 40]),
    ]));
    let (lane, free) = (id(&s, "lane"), id(&s, "free"));
    assert!(node(&s, "step").locked);
    assert_eq!(s.pages()[0].locked_at(100., 130.), Some(lane));
    // Nothing gets into it by a drop.
    s.move_node(0, free, -250., 100.).unwrap();
    assert_eq!(node(&s, "free").group_id, None);
    s.lock(0, &[lane], &[], false).unwrap();
    assert!(!node(&s, "step").locked);

    // A locked step in a lane that is free can be picked, to unlock it. It goes
    // with the lane.
    let mut s = open(&file(&[
        shape("lane", "1", "", "swimlane;", [40, 40, 300, 200]),
        shape("step", "lane", "", LOCK, [20, 60, 100, 60]),
    ]));
    let (lane, step) = (id(&s, "lane"), id(&s, "step"));
    assert_eq!(s.hit_test_node(0, 100., 130.), None);
    assert_eq!(s.pages()[0].locked_at(100., 130.), Some(step));
    assert_eq!(s.hit_test_node(0, 250., 200.), Some(lane));
    assert!(s.move_node(0, step, 5., 0.).is_err());
    s.move_node(0, lane, 30., 0.).unwrap();
    assert_eq!(node(&s, "step").bounds.x, 90.);
    s.delete_nodes(0, &[lane]).unwrap();
    assert!(s.pages()[0].nodes.is_empty());

    // In a group, the group is picked.
    let mut s = open(&file(&[
        r#"<mxCell id="group" value="" style="group" vertex="1" connectable="0" parent="1"><mxGeometry x="40" y="40" width="300" height="200" as="geometry"/></mxCell>"#.into(),
        shape("step", "group", "", LOCK, [20, 60, 100, 60]),
    ]));
    let (group, step) = (s.pages()[0].nodes[0].id, id(&s, "step"));
    assert!(s.pages()[0].nodes[0].group);
    assert_eq!(s.hit_test_node(0, 100., 130.), Some(group));
    assert_eq!(s.pages()[0].locked_at(100., 130.), None);
    assert_eq!(s.pages()[0].locked_cells(), [step]);
    s.lock(0, &[step], &[], false).unwrap();
    assert!(s.pages()[0].locked_cells().is_empty());
}

#[test]
fn hidden_shapes_stay_hidden_until_they_are_shown() {
    let mut s = open(&file(&[
        shape(
            "group",
            "1",
            r#"visible="0""#,
            "swimlane;",
            [40, 40, 300, 200],
        ),
        shape("in it", "group", "", "", [20, 60, 100, 60]),
        shape("free", "1", "", "", [500, 40, 60, 40]),
        line("to it", "1", "free", "in it"),
    ]));
    assert_eq!(seen(&s), ["free"]);
    assert!(lines(&s).is_empty());
    assert_eq!(s.hit_test_node(0, 100., 130.), None);
    assert_eq!(s.pages()[0].hidden_cells(), 1);
    let free = id(&s, "free");
    s.move_node(0, free, 10., 0.).unwrap();
    let saved = write_drawio(&s).unwrap();
    assert!(cell(&saved, "group").contains(r#"visible="0""#));
    assert_eq!(saved.matches("visible=").count(), 1);

    s.show_hidden(0).unwrap();
    assert!(s.show_hidden(0).is_err());
    assert_eq!(seen(&s), ["free", "group", "in it"]);
    assert_eq!(lines(&s).len(), 1);
    assert!(!write_drawio(&s).unwrap().contains(r#"visible="0""#));
    s.hide(0, &[free], &[]).unwrap();
    assert_eq!(seen(&s), ["group", "in it"]);
    let saved = write_drawio(&s).unwrap();
    assert!(cell(&saved, "free").contains(r#"visible="0""#));
}

const SIZE: &str = r#"<mxRectangle x="7" y="9" width="300" height="200" as="alternateBounds"/>"#;

fn folded() -> String {
    let lane = shape(
        "lane",
        "1",
        r#"collapsed="1""#,
        "swimlane;",
        [40, 40, 120, 23],
    );
    let lane = lane.replace(
        r#"as="geometry"/>"#,
        &format!(r#"as="geometry">{SIZE}</mxGeometry>"#),
    );
    file(&[
        lane,
        shape("step", "lane", "", "", [20, 60, 100, 60]),
        shape("next", "lane", "", "", [160, 60, 100, 60]),
        shape("free", "1", "", "", [500, 400, 60, 40]),
        line("inside", "1", "step", "next"),
        line("out", "1", "step", "free"),
    ])
}

#[test]
fn a_folded_shape_opens_to_the_size_it_had() {
    let mut s = open(&folded());
    let (lane, free) = (id(&s, "lane"), id(&s, "free"));
    assert_eq!(seen(&s), ["free", "lane"]);
    assert_eq!(s.pages()[0].folding(lane), Some(true));
    // The line to a step in it goes to the folded lane, and the one between two
    // steps is not seen.
    let shown = lines(&s);
    assert_eq!(shown.len(), 1);
    let b = node(&s, "lane").bounds;
    let (x, y) = shown[0][0];
    assert!(x >= b.x - 1. && x <= b.x + b.w + 1. && y >= b.y - 1. && y <= b.y + b.h + 1.);

    s.move_node(0, free, 10., 0.).unwrap();
    let saved = write_drawio(&s).unwrap();
    assert!(cell(&saved, "lane").contains(r#"collapsed="1""#) && saved.contains(SIZE));

    s.fold(0, lane, false).unwrap();
    let b = node(&s, "lane").bounds;
    assert_eq!((b.x, b.y, b.w, b.h), (40., 40., 300., 200.));
    assert_eq!(seen(&s), ["free", "lane", "next", "step"]);
    assert_eq!(lines(&s).len(), 2);
    let saved = write_drawio(&s).unwrap();
    assert!(!saved.contains(r#"collapsed="1""#));
    assert!(
        saved.contains(r#"width="120" height="23" as="alternateBounds""#),
        "{saved}"
    );
    s.fold(0, lane, true).unwrap();
    let b = node(&s, "lane").bounds;
    assert_eq!((b.w, b.h), (120., 23.));
    let step = node(&s, "step").bounds;
    assert_eq!((step.x, step.y), (60., 100.));
    let again = open(&write_drawio(&s).unwrap());
    assert_eq!(seen(&again), ["free", "lane"]);
}

#[test]
fn a_lane_folds_and_the_others_close_up() {
    let pool = "swimlane;startSize=20;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    let lane = "swimlane;startSize=30;horizontal=0;";
    let mut s = open(&file(&[
        shape("pool", "1", "", pool, [40, 40, 600, 320]),
        shape("one", "pool", "", lane, [0, 20, 600, 150]),
        shape("two", "pool", "", lane, [0, 170, 600, 150]),
        shape("step", "one", "", "", [60, 40, 100, 60]),
        shape("last", "two", "", "", [60, 40, 100, 60]),
    ]));
    let before = s.pages()[0].clone();
    let one = id(&s, "one");
    s.fold(0, one, true).unwrap();
    let short = node(&s, "one").bounds.h;
    assert!((40. ..150.).contains(&short), "{short}");
    let two = node(&s, "two").bounds;
    assert_eq!((two.y, two.w, two.h), (60. + short, 600., 150.));
    assert_eq!(node(&s, "pool").bounds.h, 170. + short);
    assert_eq!(node(&s, "last").bounds.y, two.y + 40.);
    assert_eq!(seen(&s), ["last", "one", "pool", "two"]);
    s.fold(0, one, false).unwrap();
    for (n, old) in s.pages()[0].nodes.iter().zip(&before.nodes) {
        assert_eq!(n.bounds, old.bounds, "{}", n.label);
    }
}

#[test]
fn containers_fold_also_when_nothing_is_in_them() {
    for (style, folds) in [
        ("swimlane;", true),
        ("container=1;", true),
        ("", false),
        ("swimlane;collapsible=0;", false),
        ("swimlane;container=0;", false),
        ("swimlane;resizable=0;", false),
    ] {
        let mut s = open(&file(&[shape("box", "1", "", style, [40, 40, 300, 200])]));
        let whole = id(&s, "box");
        let can = s.pages()[0].folding(whole) == Some(false);
        assert_eq!(can, folds, "{style}");
        assert_eq!(s.fold(0, whole, true).is_ok(), folds, "{style}");
        if !folds {
            continue;
        }
        assert_eq!(node(&s, "box").bounds.h, 23., "{style}");
        let mut s = open(&write_drawio(&s).unwrap());
        let whole = id(&s, "box");
        assert_eq!(s.pages()[0].folding(whole), Some(true), "{style}");
        s.fold(0, whole, false).unwrap();
        assert_eq!(node(&s, "box").bounds.h, 200., "{style}");
    }
}

#[test]
fn a_copy_keeps_the_state_of_what_is_in_it() {
    let mut s = open(&file(&[
        shape("lane", "1", "", "swimlane;", [40, 40, 300, 200]),
        shape("step", "lane", "", LOCK, [20, 60, 100, 60]),
        shape("gone", "lane", r#"visible="0""#, "", [160, 60, 100, 60]),
    ]));
    let lane = id(&s, "lane");
    s.duplicate_selection(0, 0, &[lane], None, (400., 0.))
        .unwrap();
    let again = open(&write_drawio(&s).unwrap());
    let nodes = &again.pages()[0].nodes;
    assert_eq!(nodes.len(), 6);
    assert_eq!(nodes.iter().filter(|n| n.locked).count(), 2);
    assert_eq!(seen(&again), ["lane", "lane", "step", "step"]);
}
