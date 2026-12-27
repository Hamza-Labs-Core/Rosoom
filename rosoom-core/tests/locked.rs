// SPDX-License-Identifier: MPL-2.0
//! Files with locked, hidden and folded shapes: all else can be edited, and
//! these are the same in draw.io after a save.
use rosoom_core::{
    Box2, Item,
    edit::{
        DiagramNode, DiagramPage, DiagramSession, Layer, NodeKind, PoolText, Port, RouteKind,
        Terminal,
    },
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

/// Every shape by its words, with its place.
fn places(s: &DiagramSession) -> Vec<(String, Box2)> {
    let nodes = s.pages()[0].nodes.iter();
    let mut found: Vec<_> = nodes.map(|n| (n.label.clone(), n.bounds)).collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// A class with three rows, as draw.io makes it.
fn class() -> String {
    let list = "swimlane;fontStyle=0;childLayout=stackLayout;horizontal=1;startSize=26;horizontalStack=0;resizeParent=1;resizeParentMax=0;resizeLast=0;collapsible=1;marginBottom=0;";
    let cell = |id: &str, parent: &str, style: &str, [x, y, w, h]: [i32; 4]| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        )
    };
    let row = "text;strokeColor=none;fillColor=none;align=left;verticalAlign=top;spacingLeft=4;spacingRight=4;overflow=hidden;rotatable=0;points=[[0,0.5],[1,0.5]];portConstraint=eastwest;";
    file(&[
        cell("class", "1", list, [40, 40, 160, 104]),
        cell("r1", "class", row, [0, 26, 160, 26]),
        cell("r2", "class", row, [0, 52, 160, 26]),
        cell("r3", "class", row, [0, 78, 160, 26]),
        shape("free", "1", "", "", [500, 40, 100, 60]),
        line("out", "1", "r2", "free"),
    ])
}

#[test]
fn a_folded_list_keeps_its_rows_when_it_is_resized() {
    let mut s = open(&class());
    let (list, row) = (id(&s, "class"), id(&s, "r2"));
    let before = places(&s);
    let copy = s.pages()[0].fragment(&[row], None).unwrap();
    s.fold(0, list, true).unwrap();
    assert_eq!(node(&s, "class").bounds, Box2::new(40., 40., 160., 26.));

    s.resize_node(0, list, Box2::new(40., 40., 200., 26.))
        .unwrap();
    assert_eq!(node(&s, "class").bounds, Box2::new(40., 40., 200., 26.));
    assert_eq!(node(&s, "r1").bounds, before[2].1);
    assert!(s.add_table_row(0, list, true, false).is_err());
    assert!(s.add_table_row(0, row, true, true).is_err());
    assert_eq!(s.pages()[0].nodes.len(), 5);

    // A copied row goes beside it, where it is seen.
    let new = s.paste_in_table(0, list, &copy).unwrap().unwrap();
    let pasted = s.pages()[0].nodes.iter().find(|n| n.id == new).unwrap();
    assert!(pasted.group_id.is_none() && pasted.bounds.x > 240.);
    assert_eq!(node(&s, "class").bounds.h, 26.);
    assert!(s.undo());

    s.fold(0, list, false).unwrap();
    assert_eq!(places(&s), before);
    s.add_table_row(0, list, true, false).unwrap();
    assert_eq!(node(&s, "class").bounds.h, 130.);
}

/// A pool with two lanes, one below the other, and these cells.
fn pool(cells: &[String]) -> DiagramSession {
    let pool = "swimlane;startSize=20;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    let lane = "swimlane;startSize=30;horizontal=0;";
    let mut all = vec![
        shape("pool", "1", "", pool, [40, 40, 600, 320]),
        shape("one", "pool", "", lane, [0, 20, 600, 150]),
        shape("two", "pool", "", lane, [0, 170, 600, 150]),
    ];
    all.extend_from_slice(cells);
    open(&file(&all))
}

/// The same connector, locked.
fn locked_line(id: &str, parent: &str, from: &str, to: &str) -> String {
    let style = format!(r#"value="{id}" style="html=0;{LOCK}""#);
    line(id, parent, from, to).replace(r#"style="html=0;""#, &style)
}

#[test]
fn a_locked_connector_stays_when_its_shapes_are_deleted() {
    let cells = [
        shape("a", "1", "", "", [40, 40, 100, 60]),
        shape("b", "1", "", "", [300, 40, 100, 60]),
        locked_line("ab", "1", "a", "b"),
        line("free", "1", "a", "b"),
    ];
    for cut in [false, true] {
        let mut s = open(&file(&cells));
        let drawn = lines(&s)[0];
        let ids = [id(&s, "a"), id(&s, "b")];
        if cut {
            s.cut_selection(0, &ids, None, |_| Ok(())).unwrap();
        } else {
            s.remove_selection(0, &ids).unwrap();
        }
        let s = open(&write_drawio(&s).unwrap());
        let page = &s.pages()[0];
        assert!(page.nodes.is_empty());
        assert_eq!(page.edges.len(), 1, "cut: {cut}");
        let e = &page.edges[0];
        assert!(e.locked && e.from_node.is_none() && e.to_node.is_none());
        assert_eq!(e.label, "ab");
        let now = lines(&s)[0];
        for (p, q) in now.iter().zip(&drawn) {
            assert!((p.0 - q.0).abs() < 0.1 && (p.1 - q.1).abs() < 0.1);
        }
    }

    // The same when a lane goes, or a row.
    let mut s = pool(&[
        shape("step", "one", "", "", [60, 40, 100, 60]),
        shape("last", "two", "", "", [60, 40, 100, 60]),
        locked_line("held", "1", "step", "last"),
        line("free", "1", "step", "last"),
    ]);
    let one = id(&s, "one");
    s.remove_selection(0, &[one]).unwrap();
    let edges = &s.pages()[0].edges;
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].label, "held");
    assert!(edges[0].from_node.is_none() && edges[0].to_node.is_some());

    let locked = locked_line("out", "1", "r2", "free");
    let mut s = open(&class().replace(&line("out", "1", "r2", "free"), &locked));
    let row = id(&s, "r2");
    s.remove_selection(0, &[row]).unwrap();
    let edges = &s.pages()[0].edges;
    assert_eq!(edges.len(), 1);
    assert!(edges[0].from_node.is_none() && edges[0].to_node.is_some());
    assert_eq!(node(&s, "class").bounds.h, 78.);
}

#[test]
fn folding_a_lane_and_back_leaves_every_shape_in_its_place() {
    // Right in the pool, on lane one.
    let mut s = pool(&[
        shape("loose", "pool", "", "", [160, 60, 80, 40]),
        shape("next", "pool", "", "", [160, 220, 80, 40]),
        line("between", "pool", "loose", "next"),
    ]);
    let before = places(&s);
    let one = id(&s, "one");
    s.fold(0, one, true).unwrap();
    assert_eq!(seen(&s), ["next", "one", "pool", "two"]);
    assert_eq!(node(&s, "loose").group_id, Some(one));
    s.fold(0, one, false).unwrap();
    assert_eq!(places(&s), before);
    let again = open(&write_drawio(&s).unwrap());
    assert_eq!(places(&again), before);

    // In a pool in a pool, on a lane of the inner one.
    let stack = "swimlane;startSize=20;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    let lane = "swimlane;startSize=30;horizontal=0;";
    let mut s = open(&file(&[
        shape("outer", "1", "", stack, [40, 40, 600, 470]),
        shape("inner", "outer", "", stack, [0, 20, 600, 300]),
        shape("a", "inner", "", lane, [0, 20, 600, 140]),
        shape("b", "inner", "", lane, [0, 160, 600, 140]),
        shape("low", "outer", "", lane, [0, 320, 600, 150]),
        shape("loose", "outer", "", "", [160, 220, 80, 40]),
    ]));
    let before = places(&s);
    let a = id(&s, "a");
    s.fold(0, a, true).unwrap();
    let (b, loose) = (node(&s, "b").bounds, node(&s, "loose").bounds);
    assert!(b.contains(loose.x, loose.y), "{b:?} {loose:?}");
    s.fold(0, a, false).unwrap();
    assert_eq!(places(&s), before);
}

#[test]
fn new_lanes_and_rows_are_open_and_free() {
    let lane = format!("swimlane;startSize=30;horizontal=0;{LOCK}");
    let mut s = pool(&[]);
    let (whole, one) = (id(&s, "pool"), id(&s, "one"));
    s.fold(0, one, true).unwrap();
    s.add_lane(0, one, true, "new").unwrap();
    let new = node(&s, "new");
    assert_eq!(new.bounds.h, 150.);
    assert_eq!(new.state, Default::default());
    assert_eq!(s.pages()[0].pool_lanes(whole).len(), 3);
    let (p, two) = (node(&s, "pool").bounds, node(&s, "two").bounds);
    assert_eq!(two.y + two.h, p.y + p.h);

    let stack = "swimlane;startSize=20;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    let mut s = open(&file(&[
        shape("pool", "1", "", stack, [40, 40, 600, 170]),
        shape("one", "pool", "", &lane, [0, 20, 600, 150]),
    ]));
    let whole = id(&s, "pool");
    s.add_lane(0, whole, true, "new").unwrap();
    let saved = write_drawio(&s).unwrap();
    assert!(node(&s, "one").locked && !node(&s, "new").locked);
    assert!(!node(&open(&saved), "new").locked);

    let locked = class().replace("text;", &format!("text;{LOCK}"));
    let mut s = open(&locked);
    assert!(node(&s, "r3").locked);
    let list = id(&s, "class");
    let new = s.add_table_row(0, list, true, false).unwrap();
    let row = s.pages()[0].nodes.iter().find(|n| n.id == new).unwrap();
    assert!(!row.locked && row.state == Default::default());
}

#[test]
fn a_size_to_fold_to_does_not_make_a_container() {
    // draw.io writes one in many cells of its tables.
    let plain = shape("cell", "1", "", "", [40, 40, 100, 60]);
    let sized = plain.replace(
        r#"as="geometry"/>"#,
        &format!(r#"as="geometry">{SIZE}</mxGeometry>"#),
    );
    let mut s = open(&file(&[sized]));
    let cell = id(&s, "cell");
    assert_eq!(s.pages()[0].folding(cell), None);
    s.move_node(0, cell, 10., 0.).unwrap();
    let saved = write_drawio(&s).unwrap();
    assert!(saved.contains(r#"width="300" height="200" as="alternateBounds""#));
}

#[test]
fn a_hidden_lane_takes_up_no_room() {
    let lane = "swimlane;startSize=30;horizontal=0;";
    let stack = "swimlane;startSize=20;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
    // As draw.io saves it: the last lane has closed up.
    let mut s = open(&file(&[
        shape("pool", "1", "", stack, [40, 40, 600, 220]),
        shape("one", "pool", "", lane, [0, 20, 600, 100]),
        shape("two", "pool", r#"visible="0""#, lane, [0, 120, 600, 100]),
        shape("three", "pool", "", lane, [0, 120, 600, 100]),
        shape("step", "three", "", "", [60, 20, 100, 60]),
    ]));
    let whole = id(&s, "pool");
    let lanes = [id(&s, "one"), id(&s, "three")];
    assert_eq!(s.pages()[0].pool_lanes(whole), lanes);
    let ends = |s: &DiagramSession| {
        let (p, last) = (node(s, "pool").bounds, node(s, "three").bounds);
        assert_eq!(last.y + last.h, p.y + p.h);
    };
    s.resize_node(0, whole, Box2::new(40., 40., 640., 270.))
        .unwrap();
    assert_eq!(node(&s, "three").bounds, Box2::new(40., 160., 640., 150.));
    ends(&s);

    // Shown again, it is between the others, and as wide.
    s.show_hidden(0).unwrap();
    assert_eq!(node(&s, "two").bounds, Box2::new(40., 160., 640., 100.));
    assert_eq!(node(&s, "three").bounds.y, 260.);
    assert_eq!(node(&s, "step").bounds.y, 280.);
    ends(&s);
    let again = open(&write_drawio(&s).unwrap());
    assert_eq!(places(&again), places(&s));
}

#[test]
fn hiding_a_lane_and_showing_it_leaves_every_shape_in_its_place() {
    for names in [&["one"][..], &["two"], &["one", "two"]] {
        let mut s = pool(&[
            shape("step", "one", "", "", [60, 40, 100, 60]),
            shape("loose", "pool", "", "", [260, 60, 80, 40]),
            shape("last", "two", "", "", [60, 40, 100, 60]),
        ]);
        let before = places(&s);
        let lanes: Vec<u64> = names.iter().map(|n| id(&s, n)).collect();
        s.hide(0, &lanes, &[]).unwrap();
        let shown = seen(&s);
        assert!(names.iter().all(|n| !shown.iter().any(|t| t == n)));
        assert_eq!(shown.iter().any(|t| t == "loose"), names == ["two"]);
        assert_eq!(node(&s, "pool").bounds.h, 170.);
        s.show_hidden(0).unwrap();
        assert_eq!(places(&s), before, "{names:?}");
        assert!(s.undo() && s.undo());
        assert_eq!(places(&s), before);
    }
}

#[test]
fn a_hidden_lane_in_a_folded_pool_waits_until_it_is_open() {
    let mut s = pool(&[]);
    let before = places(&s);
    let (whole, two) = (id(&s, "pool"), id(&s, "two"));
    s.hide(0, &[two], &[]).unwrap();
    s.fold(0, whole, true).unwrap();
    assert_eq!(s.pages()[0].hidden_cells(), 0);
    assert!(s.show_hidden(0).is_err());
    s.fold(0, whole, false).unwrap();
    s.show_hidden(0).unwrap();
    assert_eq!(places(&s), before);
}

#[test]
fn what_is_hidden_on_a_locked_layer_stays_so() {
    let xml = file(&[shape("gone", "1", r#"visible="0""#, "", [40, 40, 100, 60])]);
    let xml = xml.replace(
        r#"<mxCell id="1" parent="0"/>"#,
        r#"<mxCell id="1" parent="0" style="locked=1;"/>"#,
    );
    let mut s = open(&xml);
    assert_eq!(s.pages()[0].hidden_cells(), 0);
    assert!(s.show_hidden(0).is_err());
}

#[test]
fn lanes_pasted_in_a_folded_pool_come_beside_it() {
    let mut s = pool(&[shape("step", "one", "", "", [60, 40, 100, 60])]);
    let (whole, one) = (id(&s, "pool"), id(&s, "one"));
    let copy = s.pages()[0].fragment(&[one], None).unwrap();
    s.fold(0, whole, true).unwrap();
    let title = node(&s, "pool").bounds;
    let new = s.paste_in_pool(0, whole, &copy).unwrap().unwrap();
    let lane = s.pages()[0].nodes.iter().find(|n| n.id == new).unwrap();
    assert!(lane.group_id.is_none() && lane.bounds.x > title.x + title.w);
    assert!(seen(&s).iter().any(|t| t == "step"));
    assert_eq!(node(&s, "pool").bounds, title);
    assert_eq!(s.pages()[0].pool_lanes(whole).len(), 2);
}

/// Rosoom's own route goes straight down to the folded lane, not around by the
/// place of the hidden step or to the middle of the lane, and is the old one again once the lane is open.
#[test]
fn a_line_to_a_folded_lane_gets_a_route_of_its_own() {
    for rtl in [false, true] {
        let mut s = DiagramSession::new_blank(800., 480.).unwrap();
        let text = PoolText {
            title: "New order",
            lanes: &["Sales", "Stock", "Shipping"],
            down: true,
            rtl,
        };
        s.insert_pool(0, 0, (80., 40.), &text).unwrap();
        let mut steps = Vec::new();
        for (i, step) in ["Take", "Pack", "Deliver"].into_iter().enumerate() {
            let i = i as f32;
            let x = if rtl {
                500. - 180. * i
            } else {
                160. + 180. * i
            };
            let place = Box2::new(x, 107. + 120. * i, 140., 50.);
            steps.push(s.add_node(0, NodeKind::RoundedRect, place, step).unwrap());
        }
        // One more in the last lane.
        let place = Box2::new(if rtl { 500. } else { 160. }, 347., 140., 50.);
        steps.push(
            s.add_node(0, NodeKind::RoundedRect, place, "Check")
                .unwrap(),
        );
        for w in steps.windows(2) {
            let from = Terminal::Node(w[0], Port::South);
            let to = Terminal::Node(w[1], Port::North);
            s.connect(0, 0, from, to, RouteKind::RightAngled, "")
                .unwrap();
        }
        let lanes = s.pages()[0].pool_lanes(id(&s, "New order"));
        for step in &steps {
            s.move_node(0, *step, 0., 0.).unwrap();
        }
        let path = |s: &DiagramSession, i: usize| {
            let page = &s.pages()[0];
            page.route(page.edges[i].id).unwrap().points
        };
        let written = |s: &DiagramSession| {
            let xml = write_drawio(s).unwrap();
            let lines = xml.split("<mxCell ").filter(|c| c.contains(" edge="));
            lines.map(str::to_owned).collect::<Vec<_>>()
        };
        let before = [path(&s, 0), path(&s, 1), path(&s, 2)];
        let saved = written(&s);
        assert_eq!(saved.len(), 3);
        let last = s.pages()[0].edges[1].id;
        assert!(!s.pages()[0].grips(last).is_empty());
        s.fold(0, lanes[2], true).unwrap();
        assert_eq!(path(&s, 0), before[0]);
        // The arrow keys do not move what is not seen.
        assert!(!s.move_edge(0, last, 10., 0.).unwrap());
        assert_eq!(written(&s), saved, "the bends wait in the file");
        for s in [&s, &open(&write_drawio(&s).unwrap())] {
            let (pack, lane) = (node(s, "Pack").bounds, node(s, "Shipping").bounds);
            let path = path(s, 1);
            let (from, to) = (path[0], path[path.len() - 1]);
            assert!((from.0 - pack.center().0).abs() < 1., "{path:?}");
            assert!((to.1 - lane.y).abs() < 1., "{path:?}");
            // Never off to the side, and never back up.
            assert!(path.iter().all(|p| (p.0 - from.0).abs() < 0.05), "{path:?}");
            assert!(path.windows(2).all(|w| w[1].1 >= w[0].1 - 0.1), "{path:?}");
            let line = s.pages()[0].edges[1].id;
            assert!(s.pages()[0].grips(line).is_empty());
            // The line between two steps of the lane is not seen.
            assert!(s.pages()[0].route(s.pages()[0].edges[2].id).is_none());
        }
        s.fold(0, lanes[2], false).unwrap();
        assert_eq!([path(&s, 0), path(&s, 1), path(&s, 2)], before);
    }
}

/// A line to a folded shape is drawn as if the page was new, also after changes
/// near it and far from it.
#[test]
fn a_kept_route_is_the_one_a_new_page_would_get() {
    let mut cells = Vec::new();
    for (i, y) in [(0, 60), (1, 400)] {
        let lane = format!("lane{i}");
        let more = r#"collapsed="1""#;
        cells.push(shape(
            &lane,
            "1",
            more,
            "swimlane;startSize=30;",
            [420, y, 300, 30],
        ));
        for j in 0..3 {
            let inside = format!("in{i}{j}");
            cells.push(shape(&inside, &lane, "", "", [10 + j * 90, 40, 80, 40]));
        }
    }
    for i in 0..9 {
        let at = [40 + i % 3 * 110, 40 + i / 3 * 200, 70, 50];
        cells.push(shape(&format!("s{i}"), "1", "", "", at));
    }
    for i in 0..9 {
        cells.push(format!(
            r#"<mxCell id="l{i}" style="edgeStyle=orthogonalEdgeStyle;html=0;rosoomRoute=0;" edge="1" parent="1" source="s{i}" target="in{}{}"><mxGeometry relative="1" as="geometry"/></mxCell>"#,
            i % 2,
            i % 3
        ));
    }
    let mut s = open(&file(&cells));
    let lines = |page: &DiagramPage| -> Vec<Vec<(f32, f32)>> {
        page.routes().into_iter().map(|r| r.points).collect()
    };
    let check = |s: &DiagramSession, when: &str| {
        let page = &s.pages()[0];
        // Routes are kept by thread, so another one has none yet.
        let new = std::thread::scope(|scope| scope.spawn(|| lines(page)).join().unwrap());
        assert_eq!(new.len(), 9);
        assert_eq!(lines(page), new, "{when}");
    };
    check(&s, "opened");
    for (step, name) in ["s4", "s8", "s0", "lane0", "s5", "s2", "lane1", "s7"]
        .into_iter()
        .cycle()
        .take(40)
        .enumerate()
    {
        let at = id(&s, name);
        let by = [(9., 0.), (0., 14.), (-6., 5.), (0., -11.), (13., 4.)][step % 5];
        s.move_node(0, at, by.0, by.1).unwrap();
        check(&s, &format!("{step}: {name} moved"));
        if step % 4 == 1 {
            assert!(s.undo());
            check(&s, &format!("{step}: {name} back"));
        }
        if step % 7 == 3 {
            let b = node(&s, "s5").bounds;
            let wider = Box2::new(b.x, b.y, b.w + 12., b.h);
            s.resize_node(0, id(&s, "s5"), wider).unwrap();
            check(&s, &format!("{step}: s5 wider"));
        }
    }
    let lane = id(&s, "lane0");
    for fold in [false, true] {
        s.fold(0, lane, fold).unwrap();
        check(&s, &format!("folded {fold}"));
    }
    s.set_node_label(0, lane, "A much longer name", None)
        .unwrap();
    check(&s, "another name");

    // A shape comes between the lane and a step beside it, on its own layer.
    let layer = |hidden: bool| Layer {
        name: "2".into(),
        hidden,
        locked: false,
    };
    s.change_layer(0, 1, layer(false)).unwrap();
    let without = lines(&s.pages()[0]);
    let wall = open(&file(&[shape("wall", "1", "", "", [370, 50, 30, 60])]));
    let wall = s.paste_nodes(0, 1, &wall.pages()[0].nodes, 0., 0.).unwrap()[0];
    check(&s, "pasted");
    let around = lines(&s.pages()[0]);
    assert_ne!(around, without, "the wall is in the way");
    s.hide(0, &[wall], &[]).unwrap();
    check(&s, "hidden");
    assert_eq!(lines(&s.pages()[0]), without);
    s.show_hidden(0).unwrap();
    check(&s, "shown");
    assert_eq!(lines(&s.pages()[0]), around);
    s.change_layer(0, 1, layer(true)).unwrap();
    check(&s, "layer hidden");
    assert_eq!(lines(&s.pages()[0]), without);
    s.change_layer(0, 1, layer(false)).unwrap();
    check(&s, "layer shown");
    for degrees in [90., 45., 0.] {
        s.rotate_node(0, wall, degrees).unwrap();
        check(&s, &format!("turned to {degrees}"));
    }
    assert_eq!(lines(&s.pages()[0]), around);
    s.delete_node(0, wall).unwrap();
    check(&s, "deleted");
    assert_eq!(lines(&s.pages()[0]), without);
    assert!(s.undo());
    check(&s, "not deleted");
    assert_eq!(lines(&s.pages()[0]), around);
}

const UP: &str = "اسم أطول من الحارة";

/// While it is dragged, a line to a folded shape is where it will be.
#[test]
fn a_preview_of_a_line_to_a_folded_shape_is_the_line() {
    for more in ["", "sourcePerimeterSpacing=8;targetPerimeterSpacing=12;"] {
        let line = format!(
            r#"<mxCell id="line" style="edgeStyle=orthogonalEdgeStyle;html=0;rosoomRoute=0;endArrow=block;{more}" edge="1" parent="1" source="step" target="inside"><mxGeometry relative="1" as="geometry"/></mxCell>"#
        );
        let s = open(&file(&[
            shape(
                "lane",
                "1",
                r#"collapsed="1""#,
                "swimlane;startSize=30;",
                [500, 315, 300, 30],
            ),
            shape("inside", "lane", "", "", [40, 40, 80, 40]),
            shape("step", "1", "", "", [40, 100, 100, 60]),
            line,
        ]));
        let page = &s.pages()[0];
        let shown = page.route(page.edges[0].id).unwrap().points;
        assert_eq!(page.preview(&page.edges[0]).unwrap().points, shown);
    }
}

/// Every folded container that is seen has a sign, clear of its name.
#[test]
fn a_folded_container_has_a_sign() {
    let more = r#"collapsed="1""#;
    let s = open(&file(&[
        shape(
            "top",
            "1",
            more,
            "swimlane;startSize=30;",
            [40, 40, 300, 30],
        ),
        // Below, a shape lies over the title of this one, and an empty one over
        // the first.
        shape("under", "1", more, "swimlane;", [400, 300, 100, 23]),
        shape("note", "1", "", "", [390, 290, 130, 40]),
        shape("ring", "1", "", "fillColor=none;", [30, 30, 320, 50]),
        // The name fills the short side, so the sign goes beside the title.
        shape("a long name", "1", more, LANE, [40, 100, 600, 60]),
        shape(
            "a name too long",
            "1",
            more,
            "swimlane;",
            [140, 200, 40, 23],
        ),
        shape(
            "fixed",
            "1",
            more,
            &format!("swimlane;{LOCK}"),
            [40, 300, 300, 30],
        ),
        // The same for a name that runs up. It ends at the top, or from right
        // to left below.
        shape("a much longer name", "1", more, LANE, [700, 100, 30, 60]),
        shape(UP, "1", more, LANE, [800, 100, 30, 60]),
        shape("open", "1", "", "swimlane;", [40, 400, 300, 200]),
        // Turned, this one is not over the sign, though the box around it is.
        shape(
            "tilt",
            "1",
            more,
            "swimlane;startSize=30;",
            [300, 500, 300, 30],
        ),
        shape("bar", "1", "", "rotation=45;", [150, 615, 400, 10]),
        shape("in it", "top", more, "swimlane;", [20, 40, 100, 23]),
    ]));
    let page = &s.pages()[0];
    let signs = page.fold_signs();
    let of = |label: &str| signs.iter().find(|sign| sign.id == id(&s, label));
    assert_eq!(signs.len(), 7);
    assert!(of("open").is_none() && of("in it").is_none() && of("under").is_none());
    let top = of("top").unwrap();
    // Before the name, which is in the middle.
    assert!(top.opens && top.at.x > 40. && top.at.x + top.at.w < 190.);
    assert!(top.at.y > 40. && top.at.y + top.at.h < 70.);
    assert!((top.room.1 - 8.).abs() < 0.01);
    let long = of("a long name").unwrap().at;
    assert!(long.x > 70. && long.x < 80., "{long:?}");
    assert!(long.y > 100. && long.y + long.h < 160., "{long:?}");
    let inside = of("a name too long").unwrap().at;
    assert!(inside.x > 140. && inside.x + inside.w < 180., "{inside:?}");
    for (label, y) in [("a much longer name", 102.), (UP, 144.)] {
        let at = of(label).unwrap().at;
        assert!((at.y - y).abs() < 0.01, "{label}: {at:?}");
    }
    let (tilt, bar) = (of("tilt").unwrap().at, node(&s, "bar"));
    let around = rosoom_core::edit::rotated_aabb(bar.bounds, bar.rotation_deg);
    assert!(around.contains(tilt.center().0, tilt.center().1));
    assert!(!of("fixed").unwrap().opens);
    // It is no part of the drawing.
    assert_eq!(
        seen(&s),
        [
            "a long name",
            "a much longer name",
            "a name too long",
            "bar",
            "fixed",
            "note",
            "open",
            "ring",
            "tilt",
            "top",
            "under",
            UP
        ]
    );
}

/// The corners of the only line that is seen.
fn corners(s: &DiagramSession) -> Vec<(f32, f32)> {
    let page = s.pages()[0].lower().unwrap();
    let mut found = page.items.iter().filter_map(|item| match item {
        Item::Connector { points, .. } => Some(points.clone()),
        _ => None,
    });
    let points = found.next().expect("a line");
    assert!(found.next().is_none());
    points
}

/// The line meets the folded shape at a right angle, with room for its head and
/// the corner before that, and has no tiny steps. Straight across, it stays so.
#[test]
fn a_line_meets_a_folded_shape_straight_on_every_side() {
    const TOP: &str = "swimlane;startSize=30;";
    // A pool mirrored, one with lanes side by side, and plain containers with
    // the title on top and beside.
    let containers = [
        (TOP, "", [300, 300, 300, 30]),
        (LANE, "", [300, 300, 30, 300]),
        ("swimlane;startSize=30;flipH=1;", "", [300, 300, 300, 30]),
        (
            "swimlane;startSize=30;horizontal=0;flipV=1;",
            "",
            [300, 300, 30, 300],
        ),
        (LANE, STACK, [300, 300, 300, 60]),
        (
            "swimlane;startSize=30;",
            "swimlane;startSize=20;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=1;",
            [300, 300, 60, 300],
        ),
    ];
    let sides = ["", "X=0.5;Y=0;", "X=1;Y=0.5;", "X=0.5;Y=1;", "X=0;Y=0.5;"];
    let heads = [
        // How a line looks, and how much its head and a corner take.
        ("endArrow=block;", 0., 18.),
        ("endArrow=block;strokeWidth=3;endSize=10;", 0., 27.),
        ("startArrow=block;endArrow=none;", 18., 10.),
        ("startArrow=block;endArrow=block;", 18., 18.),
    ];
    let mut wrong = Vec::new();
    for (style, pool, b) in containers {
        for (place, facing) in [("above", 3), ("right", 4), ("below", 1), ("left", 2)] {
            // Over the middle, over another part of the side, beside it, and level
            // with a corner.
            for part in [0.5, 0.25, 0.8, -0.4, 0.] {
                for (side, port) in sides.iter().enumerate() {
                    for (n, (look, first, last)) in heads.into_iter().enumerate() {
                        for turned in [false, true] {
                            // All looks from one side, and one from all of them.
                            if n > 0 && side != 0 && side != facing {
                                continue;
                            }
                            let name = format!(
                                "{style} {pool} {place} {part} {port} {look} turned {turned}"
                            );
                            let s = folded_with(style, pool, b, (place, part), port, look, turned);
                            let straight = part > 0. && (side == 0 || side == facing);
                            wrong.extend(check_line(&s, straight, (first, last), turned, &name));
                        }
                    }
                }
            }
        }
    }
    // All of them at once: a fix for one can break another.
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// A folded container, a step beside it, and a line between the step and what
/// is in the container. `turned` lines go to the step.
fn folded_with(
    style: &str,
    pool: &str,
    [x, y, w, h]: [i32; 4],
    (place, part): (&str, f32),
    port: &str,
    look: &str,
    turned: bool,
) -> DiagramSession {
    let (wide, high) = (100, 60);
    let gap = 60;
    let across = x + (w as f32 * part) as i32 - wide / 2;
    let along = y + (h as f32 * part) as i32 - high / 2;
    let (left, top) = match place {
        "above" => (across, y - gap - high),
        "below" => (across, y + h + gap),
        "left" => (x - gap - wide, along),
        _ => (x + w + gap, along),
    };
    let mut cells = Vec::new();
    let more = r#"collapsed="1""#;
    if pool.is_empty() {
        cells.push(shape("lane", "1", more, style, [x, y, w, h]));
    } else {
        // The lane fills the pool below or beside its title.
        // Without a name, which a line would go around.
        let pool = shape("pool", "1", "", pool, [x, y - 20, w, h + 20]);
        cells.push(pool.replace(r#"value="pool""#, r#"value="""#));
        cells.push(shape("lane", "pool", more, style, [0, 20, w, h]));
    }
    cells.push(shape("inside", "lane", "", "", [40, 40, 80, 40]));
    cells.push(shape("step", "1", "", "", [left, top, wide, high]));
    let (from, to) = if turned {
        ("inside", "step")
    } else {
        ("step", "inside")
    };
    let end = if turned { "entry" } else { "exit" };
    let port = port
        .replace('X', &format!("{end}X"))
        .replace('Y', &format!("{end}Y"));
    cells.push(format!(
        r#"<mxCell id="line" style="edgeStyle=orthogonalEdgeStyle;html=0;rosoomRoute=0;{port}{look}" edge="1" parent="1" source="{from}" target="{to}"><mxGeometry relative="1" as="geometry"/></mxCell>"#
    ));
    open(&file(&cells))
}

fn check_line(
    s: &DiagramSession,
    straight: bool,
    (first, last): (f32, f32),
    turned: bool,
    name: &str,
) -> Vec<String> {
    let b = node(s, "lane").bounds;
    let points = corners(s);
    let mut wrong = Vec::new();
    let mut check = |right: bool, what: &str| {
        if !right {
            wrong.push(format!("{what}: {name}: {points:?} {b:?}"));
        }
    };
    let legs: Vec<f32> = points
        .windows(2)
        .map(|w| {
            let (dx, dy) = ((w[1].0 - w[0].0).abs(), (w[1].1 - w[0].1).abs());
            check(dx < 0.05 || dy < 0.05, "a slanted leg");
            dx + dy
        })
        .collect();
    check(legs.iter().all(|l| *l >= 7.9), "a tiny step");
    check(
        legs[0] >= first && legs[legs.len() - 1] >= last,
        "no room for a head",
    );
    // From the last corner before the container to where the line meets it.
    let n = points.len();
    let (from, to) = if turned {
        (points[1], points[0])
    } else {
        (points[n - 2], points[n - 1])
    };
    let near = |a: f32, b: f32| (a - b).abs() < 0.05;
    let level = near(from.1, to.1);
    let meets = if level {
        (b.y..=b.y + b.h).contains(&to.1)
            && (near(to.0, b.x) && from.0 < b.x || near(to.0, b.x + b.w) && from.0 > b.x + b.w)
    } else {
        (b.x..=b.x + b.w).contains(&to.0)
            && (near(to.1, b.y) && from.1 < b.y || near(to.1, b.y + b.h) && from.1 > b.y + b.h)
    };
    check(meets, "not at a right angle to a side");
    if straight {
        let (a, b) = (points[0], points[n - 1]);
        check(near(a.0, b.0) || near(a.1, b.1), "a corner");
        let step = node(s, "step").bounds.center();
        let middle = near(a.0, step.0) || near(a.1, step.1);
        check(middle, "not from the middle of the step");
    }
    wrong
}

/// With a shape close to where the line leaves, it goes around that all the same.
#[test]
fn a_line_to_a_folded_shape_goes_around_what_is_close() {
    let s = open(&file(&[
        shape("lane", "1", r#"collapsed="1""#, "swimlane;startSize=30;", [500, 315, 300, 30]),
        shape("inside", "lane", "", "", [40, 40, 80, 40]),
        shape("step", "1", "", "", [40, 300, 100, 60]),
        shape("near", "1", "", "", [152, 270, 60, 120]),
        r#"<mxCell id="line" style="edgeStyle=orthogonalEdgeStyle;html=0;rosoomRoute=0;endArrow=block;exitX=1;exitY=0.5;" edge="1" parent="1" source="step" target="inside"><mxGeometry relative="1" as="geometry"/></mxCell>"#.into(),
    ]));
    let wrong = check_line(&s, false, (0., 18.), false, "close");
    assert!(wrong.is_empty(), "{wrong:?}");
    let points = corners(&s);
    let b = node(&s, "near").bounds;
    let through = points.windows(2).any(|w| {
        w[0].0.min(w[1].0) < b.x + b.w
            && w[0].0.max(w[1].0) > b.x
            && w[0].1.min(w[1].1) < b.y + b.h
            && w[0].1.max(w[1].1) > b.y
    });
    assert!(!through, "{points:?}");
}

/// Bends that somebody made stay, as in draw.io, also with an old mark of
/// Rosoom's. The file keeps every line as it was.
#[test]
fn only_a_route_of_its_own_changes_for_a_folded_lane() {
    for (mark, own) in [
        ("", false),
        ("rosoomRoute=150,205,300,205;", false),
        ("rosoomRoute=150,205.3,500.5,205.3;", true),
    ] {
        let line = format!(
            r#"<mxCell id="bent" style="edgeStyle=orthogonalEdgeStyle;html=0;exitX=0.5;exitY=1;entryX=0.5;entryY=0;{mark}" edge="1" parent="1" source="step" target="last"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="150" y="205.25"/><mxPoint x="500.5" y="205.25"/></Array></mxGeometry></mxCell>"#
        );
        // The last lane, and one with another below it that closes up.
        for third in [false, true] {
            let mut cells = vec![
                shape("pool", "1", "", STACK, [40, 40, 600, 320]),
                shape("one", "pool", "", LANE, [0, 20, 600, 150]),
                shape("two", "pool", "", LANE, [0, 170, 600, 150]),
                shape("step", "one", "", "", [60, 40, 100, 60]),
                shape("last", "two", "", "", [410, 40, 100, 60]),
            ];
            if third {
                cells[0] = shape("pool", "1", "", STACK, [40, 40, 600, 470]);
                cells.push(shape("three", "pool", "", LANE, [0, 320, 600, 150]));
            }
            cells.push(line.clone());
            let mut s = open(&file(&cells));
            let two = id(&s, "two");
            s.fold(0, two, true).unwrap();
            let page = &s.pages()[0];
            let points = page.route(page.edges[0].id).unwrap().points;
            let right = points.iter().fold(0f32, |x, p| x.max(p.0));
            // The step stands at 150 over the lane.
            assert_eq!(right < 150.1, own, "{mark} {points:?}");
            assert!(own || right > 490., "{mark} {points:?}");
            let saved = write_drawio(&s).unwrap();
            assert!(saved.contains(&line), "{mark}\n{saved}");
            if own {
                let step = id(&s, "step");
                s.move_node(0, step, 40., 0.).unwrap();
                let saved = write_drawio(&s).unwrap();
                assert!(!saved.contains(r#"<Array as="points">"#), "{saved}");
                assert!(saved.contains("rosoomRoute=0;"));
                let mut again = open(&saved);
                let lane = id(&again, "two");
                let edge = &again.pages()[0].edges[0];
                assert!(edge.finds_its_way());
                assert_eq!(
                    again.pages()[0].route(edge.id).unwrap().points,
                    s.pages()[0].route(s.pages()[0].edges[0].id).unwrap().points
                );
                again.fold(0, lane, false).unwrap();
                let page = &again.pages()[0];
                let path = page.outline(&page.edges[0]);
                assert!(!page.edges[0].waypoints.is_empty());
                assert_eq!(path[0].0, node(&again, "step").bounds.center().0);
                assert_eq!(
                    path.last().unwrap().0,
                    node(&again, "last").bounds.center().0
                );
                assert!(
                    path.windows(2)
                        .all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1)
                );
            }
        }
    }
}

#[test]
fn a_line_to_a_hidden_shape_stays_clear_of_what_moves() {
    for how in ["hidden", "frame", "layer"] {
        let layer = if how == "layer" { "2" } else { "1" };
        let xml = file(&[
            shape("A", "1", "", "", [0, 100, 100, 60]),
            shape("B", layer, "", "", [400, 100, 100, 60]),
            shape("C", "1", "", "", [200, 300, 100, 60]),
        ]);
        let first = r#"<mxCell id="1" parent="0"/>"#;
        let second = r#"<mxCell id="2" parent="0"/>"#;
        let xml = xml.replace(first, &format!("{first}{second}"));
        let mut s = open(&xml);
        let [a, b, c] = ["A", "B", "C"].map(|n| id(&s, n));
        let from = Terminal::Node(a, Port::East);
        let to = Terminal::Node(b, Port::West);
        s.connect(0, 0, from, to, RouteKind::RightAngled, "")
            .unwrap();
        let frame = (how == "frame").then(|| {
            let around = Box2::new(380., 60., 160., 140.);
            s.add_frame(0, around, "Cloud").unwrap()
        });
        let show = |s: &mut DiagramSession, shown: bool| match how {
            "hidden" if shown => s.show_hidden(0).unwrap(),
            "hidden" => s.hide(0, &[b], &[]).unwrap(),
            "frame" => s.fold_frame(0, frame.unwrap(), !shown).unwrap(),
            _ => {
                let mut layer = s.pages()[0].layers[1].clone();
                layer.hidden = !shown;
                s.change_layer(0, 1, layer).unwrap();
            }
        };
        show(&mut s, false);
        assert!(!seen(&s).iter().any(|n| n == "B"), "{how}");
        s.move_node(0, c, 0., -200.).unwrap();
        show(&mut s, true);
        let page = &s.pages()[0];
        let points = page.route(page.edges[0].id).unwrap().points;
        let wall = node(&s, "C").bounds;
        assert_eq!(wall, Box2::new(200., 100., 100., 60.));
        for w in points.windows(2) {
            for step in 0..=100 {
                let t = step as f32 / 100.;
                let x = w[0].0 + (w[1].0 - w[0].0) * t;
                let y = w[0].1 + (w[1].1 - w[0].1) * t;
                assert!(!wall.contains(x, y), "{how}: {points:?}");
            }
        }
    }
}

/// The sample of the pictures for the website: a new pool with a step in each
/// lane, the first locked, a hidden note, and the last lane folded.
#[test]
fn the_lanes_of_a_new_pool_fold() {
    for rtl in [false, true] {
        let mut s = DiagramSession::new_blank(800., 480.).unwrap();
        let text = PoolText {
            title: "New order",
            lanes: &["Sales", "Stock", "Shipping"],
            down: true,
            rtl,
        };
        s.insert_pool(0, 0, (80., 40.), &text).unwrap();
        for (i, step) in ["Take", "Pack", "Deliver"].into_iter().enumerate() {
            let i = i as f32;
            let place = Box2::new(160. + 180. * i, 107. + 120. * i, 140., 50.);
            s.add_node(0, NodeKind::RoundedRect, place, step).unwrap();
        }
        let mut s = open(&write_drawio(&s).unwrap());
        let lanes = s.pages()[0].pool_lanes(id(&s, "New order"));
        for (step, lane) in ["Take", "Pack", "Deliver"].into_iter().zip(&lanes) {
            let step = id(&s, step);
            s.move_node(0, step, 0., 0.).unwrap();
            let step = s.pages()[0].nodes.iter().find(|n| n.id == step).unwrap();
            assert_eq!(step.group_id, Some(*lane));
        }
        let take = id(&s, "Take");
        s.lock(0, &[take], &[], true).unwrap();
        let before = places(&s);
        s.fold(0, lanes[2], true).unwrap();
        // There is room for the name along the short side.
        let short = node(&s, "Shipping").bounds.h;
        assert!((70. ..=90.).contains(&short), "{short}");
        let place = Box2::new(560., 420., 120., 40.);
        let note = s.add_node(0, NodeKind::Rectangle, place, "").unwrap();
        s.hide(0, &[note], &[]).unwrap();
        let mut s = open(&write_drawio(&s).unwrap());
        assert_eq!(
            seen(&s),
            ["New order", "Pack", "Sales", "Shipping", "Stock", "Take"]
        );
        // The pool itself folds, too, and all comes back as it was.
        let (whole, last) = (id(&s, "New order"), id(&s, "Shipping"));
        s.fold(0, whole, true).unwrap();
        assert_eq!(seen(&s), ["New order"]);
        s.fold(0, whole, false).unwrap();
        s.fold(0, last, false).unwrap();
        let mut now = places(&s);
        now.retain(|(label, _)| !label.is_empty());
        assert_eq!(now, before);
    }
}

const STACK: &str = "swimlane;startSize=20;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontalStack=0;";
const LANE: &str = "swimlane;startSize=30;horizontal=0;";

#[test]
fn a_pool_in_a_pool_comes_back_as_it_was() {
    let outer = STACK.replace("horizontalStack=0;", "");
    let two = [
        shape("outer", "1", "", &outer, [40, 40, 600, 340]),
        shape("x", "outer", "", STACK, [0, 20, 300, 320]),
        shape("a", "x", "", LANE, [0, 20, 300, 100]),
        shape("b", "x", "", LANE, [0, 120, 300, 200]),
        shape("y", "outer", "", STACK, [300, 20, 300, 320]),
        shape("c", "y", "", LANE, [0, 20, 300, 200]),
        shape("d", "y", "", LANE, [0, 220, 300, 100]),
        shape("low", "d", "", "", [60, 50, 80, 50]),
    ];
    // Also when there is nothing beside it.
    let one = two[..4].to_vec();
    for cells in [two.to_vec(), one] {
        for name in ["a", "b"] {
            for fold in [false, true] {
                let mut s = open(&file(&cells));
                let before = places(&s);
                let lane = id(&s, name);
                if fold {
                    s.fold(0, lane, true).unwrap();
                } else {
                    s.hide(0, &[lane], &[]).unwrap();
                }
                assert!(node(&s, "x").bounds.h < 320.);
                assert_eq!(node(&s, "outer").bounds, before_of(&before, "outer"));
                for n in ["y", "c", "d", "low"].iter().filter(|_| cells.len() > 4) {
                    assert_eq!(node(&s, n).bounds, before_of(&before, n), "{n}");
                }
                // It is the same after a save.
                let mut s = open(&write_drawio(&s).unwrap());
                if fold {
                    let lane = id(&s, name);
                    s.fold(0, lane, false).unwrap();
                } else {
                    s.show_hidden(0).unwrap();
                }
                assert_eq!(places(&s), before, "{name}, fold: {fold}");
            }
        }
    }
}

fn before_of(places: &[(String, Box2)], label: &str) -> Box2 {
    places.iter().find(|p| p.0 == label).unwrap().1
}

#[test]
fn the_only_lane_keeps_its_size_when_it_is_shown_again() {
    // At the start of the pool, and with room before it.
    for y in [20, 60] {
        let mut s = open(&file(&[
            shape("pool", "1", "", STACK, [40, 40, 600, 220]),
            shape("one", "pool", "", LANE, [0, y, 600, 150]),
        ]));
        let before = places(&s);
        let one = id(&s, "one");
        s.hide(0, &[one], &[]).unwrap();
        s.show_hidden(0).unwrap();
        assert_eq!(places(&s), before, "{y}");
    }
}

#[test]
fn a_locked_pool_does_not_make_room_for_a_hidden_lane() {
    let locked = format!("{STACK}{LOCK}");
    let mut s = open(&file(&[
        shape("pool", "1", "", &locked, [40, 40, 600, 170]),
        shape("one", "pool", "", LANE, [0, 20, 600, 150]),
        shape("two", "pool", r#"visible="0""#, LANE, [0, 170, 600, 150]),
        shape("gone", "1", r#"visible="0""#, "", [700, 40, 100, 60]),
    ]));
    let (whole, before) = (id(&s, "pool"), places(&s));
    assert_eq!(s.pages()[0].hidden_cells(), 1);
    s.show_hidden(0).unwrap();
    assert_eq!(places(&s), before);
    assert_eq!(seen(&s), ["gone", "one", "pool"]);
    s.lock(0, &[whole], &[], false).unwrap();
    s.show_hidden(0).unwrap();
    assert_eq!(node(&s, "pool").bounds.h, 320.);
}

#[test]
fn an_emptied_pool_is_still_a_pool_that_folds() {
    let mut s = DiagramSession::new_blank(800., 480.).unwrap();
    let text = PoolText {
        title: "Order",
        lanes: &["Sales"],
        down: true,
        rtl: false,
    };
    let whole = s.insert_pool(0, 0, (80., 40.), &text).unwrap();
    let lanes = s.pages()[0].pool_lanes(whole);
    s.remove_selection(0, &lanes).unwrap();
    let mut s = open(&write_drawio(&s).unwrap());
    let whole = id(&s, "Order");
    assert!(s.pages()[0].pool_part(whole).is_some());
    s.add_lane(0, whole, true, "new").unwrap();
    let new = id(&s, "new");
    assert_eq!(s.pages()[0].folding(new), Some(false));
    assert_eq!(s.pages()[0].folding(whole), Some(false));

    // As draw.io leaves a new pool without its lane.
    let style = "swimlane;startSize=32;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontal=1;horizontalStack=0;container=1;";
    let s = open(&file(&[shape("Order", "1", "", style, [40, 40, 640, 152])]));
    let part = s.pages()[0].pool_part(id(&s, "Order"));
    assert!(part.is_some_and(|p| p.lane.is_none() && p.down));
    assert!(s.pages()[0].table_part(id(&s, "Order")).is_none());
}

#[test]
fn mixed_states_and_connector_decorations_survive_an_unrelated_edit() {
    let extra = [
        shape(
            "fixed",
            "1",
            r#"locked="true" custom="retain""#,
            "unknown=opaque;",
            [40, 400, 100, 60],
        ),
        shape("gone", "1", r#"visible="false""#, "", [40, 500, 100, 60]),
        shape("badge-child", "badge", r#"locked="1""#, "", [2, 2, 10, 10]),
        shape("badge", "out", r#"visible="0""#, "group;", [0, 0, 20, 20]),
    ]
    .concat();
    let xml = folded()
        .replace("</root>", &format!("{extra}</root>"))
        .replace("collapsed=\"1\"", "collapsed=\"true\"");
    let mut s = open(&xml);
    let free = id(&s, "free");
    s.set_node_label(0, free, "Changed", None).unwrap();
    let saved = write_drawio(&s).unwrap();
    for key in [
        "fixed",
        "gone",
        "badge",
        "badge-child",
        "lane",
        "step",
        "out",
    ] {
        assert_eq!(cell(&saved, key), cell(&xml, key), "{key}");
    }
    let mut reopened = open(&saved);
    assert_eq!(seen(&reopened), ["Changed", "fixed", "lane"]);
    let lane = id(&reopened, "lane");
    let fixed = id(&reopened, "fixed");
    assert!(node(&reopened, "fixed").locked);
    let before = reopened.pages()[0].clone();
    reopened.lock(0, &[fixed], &[], false).unwrap();
    reopened.show_hidden(0).unwrap();
    reopened.fold(0, lane, false).unwrap();
    let after = reopened.pages()[0].clone();
    for _ in 0..3 {
        assert!(reopened.undo());
    }
    assert_eq!(reopened.pages()[0], before);
    for _ in 0..3 {
        assert!(reopened.redo());
    }
    assert_eq!(reopened.pages()[0], after);
    let again = open(&write_drawio(&reopened).unwrap());
    assert!(!node(&again, "fixed").locked);
    assert_eq!(
        seen(&again),
        ["Changed", "fixed", "gone", "lane", "next", "step"]
    );
}

#[test]
fn twenty_thousand_shapes_can_be_edited_saved_and_reopened() {
    let cells: Vec<_> = (0..20_000)
        .map(|i| {
            let state = match i {
                0 => r#"locked="1""#,
                1 => r#"visible="0""#,
                2..=101 => r#"collapsed="1""#,
                _ => "",
            };
            shape(
                &format!("Item {i}"),
                "1",
                state,
                "",
                [i % 200 * 100, i / 200 * 60, 80, 40],
            )
        })
        .collect();
    let xml = file(&cells).replacen("=\"900\"", "=\"21000\"", 2);
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(s.pages()[0].fold_signs().len(), 100);
    let last = id(&s, "Item 19999");
    let ids = s.pages()[0].selectable();
    assert_eq!(ids.len(), 19_998);
    s.lock(0, &ids, &[], true).unwrap();
    assert_eq!(s.pages()[0].locked_cells().len(), 19_999);
    assert!(s.undo());
    assert!(s.redo());
    assert!(s.undo());
    s.move_node(0, last, 5., 0.).unwrap();
    s.set_node_label(0, last, "Edited", None).unwrap();
    let saved = write_drawio(&s).unwrap();
    let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
    assert_eq!(again.pages()[0].nodes.len(), 20_000);
    assert_eq!(node(&again, "Edited").bounds.x, 19_905.);
    assert!(node(&again, "Item 0").locked);
    assert_eq!(again.pages()[0].hidden_cells(), 1);
}

#[test]
fn structural_cells_still_count_towards_the_page_bound() {
    let cells = "<mxCell/>".repeat(rosoom_core::edit::MAX_CELLS_PER_PAGE + 1);
    let xml = file(&[cells]);
    assert!(DiagramSession::from_drawio(xml.as_bytes()).is_err());
    assert!(rosoom_core::parse(xml.as_bytes()).is_err());
}

#[test]
fn layers_stack_copy_move_and_delete_atomically() {
    let mut s = open(&file(&[
        r#"<mxCell id="top" value="Front" parent="0"/>"#.into(),
        shape("front", "top", "", "", [10, 10, 80, 60]),
        shape("back", "1", "", "", [10, 10, 80, 60]),
        shape("other", "1", "", "", [210, 10, 80, 60]),
        line("wire", "1", "back", "other"),
    ]));
    let front = id(&s, "front");
    let back = id(&s, "back");
    assert_eq!(s.hit_test_node(0, 30., 30.), Some(front));
    s.reorder_layer(0, 0, 1).unwrap();
    assert_eq!(s.hit_test_node(0, 30., 30.), Some(back));
    let xml = write_drawio(&s).unwrap();
    let reopened = open(&xml);
    assert_eq!(reopened.pages()[0].layers[0].name, "Front");
    assert_eq!(node(&reopened, "back").layer, 1);
    let svg = rosoom_core::write::write_svg(&s, 0).unwrap();
    assert!(svg.find(">front<").unwrap() < svg.find(">back<").unwrap());
    let before = s.pages()[0].clone();
    s.duplicate_layer(0, 1).unwrap();
    let p = &s.pages()[0];
    let (nodes, lines) = p.layer_selection(2);
    assert_eq!((nodes.len(), lines.len()), (2, 1));
    let e = &p.edges[1];
    assert!(nodes.contains(&e.from_node.unwrap().0) && nodes.contains(&e.to_node.unwrap().0));
    assert!(!nodes.contains(&back));
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
    assert!(s.redo());
    s.delete_layer(0, 2, None).unwrap();
    assert_eq!(s.pages()[0], before);
    assert!(s.undo() && s.redo());
    s.move_to_layer(0, 1, &[front], &[]).unwrap();
    assert_eq!(node(&s, "front").layer, 1);
    assert!(s.undo());
    s.delete_layer(0, 1, Some(0)).unwrap();
    assert_eq!(s.pages()[0].layer_selection(0).0.len(), 3);
    assert_eq!(s.pages()[0].edges[0].layer, 0);
    assert!(s.delete_layer(0, 0, None).is_err());
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
}

#[test]
fn output_can_swap_hidden_and_visible_layers_without_editing() {
    let s = open(&file(&[
        r#"<mxCell id="two" parent="0" visible="0" style="locked=1;"/>"#.into(),
        shape("public", "1", "", "", [10, 10, 80, 60]),
        shape("private", "two", "", "locked=1;", [10, 10, 80, 60]),
    ]));
    let xml = write_drawio(&s).unwrap();
    let output = s.output_layers(0, &[false, true]);
    assert_eq!(seen(&output), ["private"]);
    assert_eq!(seen(&s), ["public"]);
    assert_eq!(write_drawio(&s).unwrap(), xml);
    let saved = open(&xml);
    assert!(saved.pages()[0].layers[1].locked && saved.pages()[0].layers[1].hidden);
    assert!(node(&saved, "private").locked);
}

#[test]
fn stack_reflow_skips_fixed_cells_and_hidden_strips() {
    for fixed in ["movable=0;", "locked=1;"] {
        let mut s = open(&file(&[
            shape("pool", "1", "", STACK, [40, 40, 300, 340]),
            shape("first", "pool", "", LANE, [0, 20, 300, 100]),
            shape("strip", "pool", r#"visible="0""#, "", [0, 120, 300, 20]),
            shape("second", "pool", "", LANE, [0, 140, 300, 100]),
            shape(
                "fixed",
                "pool",
                "",
                &format!("{LANE}{fixed}"),
                [0, 240, 300, 100],
            ),
            shape("note", "pool", "", fixed, [60, 160, 40, 20]),
        ]));
        let before = places(&s);
        s.resize_node(0, id(&s, "first"), Box2::new(40., 60., 300., 150.))
            .unwrap();
        assert_eq!(node(&s, "second").bounds.y, 210.);
        for name in ["fixed", "note", "strip"] {
            assert_eq!(node(&s, name).bounds, before_of(&before, name));
        }
    }
}

#[test]
fn folding_keeps_the_turned_corner() {
    let mut s = open(&file(&[shape(
        "box",
        "1",
        "",
        "swimlane;rotation=90;startSize=30;",
        [300, 300, 300, 150],
    )]));
    let id = id(&s, "box");
    for fold in [true, false] {
        s.fold(0, id, fold).unwrap();
        let b = node(&s, "box").bounds;
        assert!((b.x + (b.w + b.h) / 2. - 525.).abs() < 0.001);
        assert!((b.y + (b.h - b.w) / 2. - 225.).abs() < 0.001);
    }
}

#[test]
fn opening_a_drawio_branch_follows_sibling_edges() {
    let mut s = open(&file(&[
        shape("root", "1", r#"collapsed="1""#, "", [30, 40, 80, 30]),
        shape("child", "1", r#"visible="0""#, "", [180, 40, 80, 30]),
        shape("leaf", "1", r#"visible="0""#, "", [320, 40, 80, 30]),
        shape("other", "1", r#"visible="0""#, "", [320, 140, 80, 30]),
        line("a", "1", "root", "child"),
        line("b", "1", "child", "leaf").replace("edge=", r#"visible="0" edge="#),
    ]));
    let before = places(&s);
    s.fold(0, id(&s, "root"), false).unwrap();
    assert_eq!(seen(&s), ["child", "leaf", "root"]);
    assert_eq!(places(&s), before);
    assert!(s.pages()[0].edges.iter().all(|e| !e.state.hidden));
}
