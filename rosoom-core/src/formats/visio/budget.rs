// SPDX-License-Identifier: MPL-2.0
//! What small files can ask for, and what real ones need. Everything is
//! counted, so nothing here depends on how fast a computer is.
use super::*;

#[path = "../../../tests/support/vsdx.rs"]
mod vsdx;
use vsdx::{BOX, Drawing, cells, outline, shape};

fn read_file(bytes: &[u8]) -> (Document, State, Left) {
    let mut d = Document::default();
    let files = Package::open(bytes).unwrap();
    let (state, left) = read(&mut d, &files).unwrap();
    (d, state, left)
}
fn page(shapes: &str) -> Drawing {
    let size = cells(&[("PageWidth", "10"), ("PageHeight", "10")]);
    Drawing::default().page("ID='0' Name='Plan'", &size, shapes)
}
fn count(d: &Document, wanted: &Part) -> usize {
    d.unshown.iter().filter(|u| u.part == *wanted).count()
}

#[test]
fn drawings_from_visio_are_far_from_every_limit() {
    let files: [&[u8]; 4] = [
        include_bytes!("../../../tests/data/visio/connectors.vsdx"),
        include_bytes!("../../../tests/data/visio/title-and-star.vsdx"),
        include_bytes!("../../../tests/data/visio/router.vsdx"),
        include_bytes!("../../../tests/data/visio/groups.vsdx"),
    ];
    for bytes in files {
        let (_, state, left) = read_file(bytes);
        let used = [
            (state.shapes, SHAPES),
            (state.work, WORK),
            (state.cost, COST),
            (state.points, outline::POINTS),
            (NODES - left.all, NODES),
            (KEPT_NODES - left.kept, KEPT_NODES),
        ];
        let good = used.iter().all(|(used, most)| used * 50 < *most);
        assert!(good && state.boxes == 0, "{used:?}");
    }
}

#[test]
fn many_long_curves_end_at_the_limit() {
    let points: String = (1..60)
        .map(|i| format!(",{},{},{i},1", f64::from(i % 7) / 7., f64::from(i % 5) / 5.))
        .collect();
    let curve = format!("NURBS(60,3,0,0{points})");
    let values = ["1", "1", "59", "1", "0", "1", curve.as_str()];
    let mut rows: Vec<(&str, &[&str])> = vec![("MoveTo", &["0", "0"])];
    rows.extend((0..5_000).map(|_| ("NURBSTo", &values[..])));
    let long = shape("ID='1'", (5., 5.), (2., 1.), &outline(0, &[], &rows));
    let good = shape("ID='2'", (5., 5.), (2., 1.), &outline(0, &[], BOX));
    let (d, state, _) = read_file(&page(&(long + &good)).write());
    assert!(state.points <= outline::POINTS);
    assert!(state.cost <= SCENE_LIMIT);
    assert_eq!(count(&d, &Part::Rest), 1);
    // A box for the curves, and the shape after them.
    assert_eq!(d.pages[0].items.len(), 2);
}

#[test]
fn masters_that_are_too_large_together_are_named() {
    let small = shape("ID='1'", (1., 0.5), (2., 1.), &outline(0, &[], BOX));
    let empty = "<a/>".repeat(1_000_000);
    let mut shapes = String::new();
    let mut drawing = Drawing::default();
    for id in 1..=10 {
        shapes += &shape(&format!("ID='{id}' Master='{id}'"), (5., 5.), (2., 1.), "");
        drawing = drawing.master(id, &format!("{small}{empty}"));
    }
    // One that no shape uses is not even read.
    let size = cells(&[("PageWidth", "10"), ("PageHeight", "10")]);
    let drawing = drawing.master(11, &small).page("ID='0'", &size, &shapes);
    let (d, _, left) = read_file(&drawing.write());
    assert_eq!(count(&d, &Part::Master), 7);
    assert!(left.kept < 1_000_000 && left.all > NODES - KEPT_NODES - 10_000);
    assert_eq!(d.pages[0].items.len(), 10);

    let unused = page(&small).master(1, &empty).write();
    let (d, _, left) = read_file(&unused);
    assert_eq!((d.pages[0].items.len(), d.unshown.len()), (1, 0));
    assert!(left.all > NODES - 1_000);
}

#[test]
fn a_page_with_too_many_nodes_is_named() {
    let empty = "<a/>".repeat(PAGE_NODES);
    let (d, _, _) = read_file(&page(&empty).write());
    assert_eq!(count(&d, &Part::Large { together: false }), 1);

    // One element with many attributes takes the parser very long.
    let crowd: String = (0..1_000).map(|i| format!(" a{i}=''")).collect();
    let (d, _, _) = read_file(&page(&format!("<Shape{crowd}/>")).write());
    assert_eq!(count(&d, &Part::Page), 1);
}

#[test]
fn a_heavy_master_that_is_used_often_ends_at_the_limit() {
    let heavy = shape(
        "ID='1'",
        (1., 0.5),
        (2., 1.),
        &(outline(0, &[], BOX) + &"<b/>".repeat(200_000)),
    );
    let shapes: String = (0..20_000)
        .map(|id| {
            let at = (f64::from(id % 90) / 10., f64::from(id % 70) / 10.);
            shape(&format!("ID='{id}' Master='1'"), at, (0.1, 0.1), "")
        })
        .collect();
    let (d, state, _) = read_file(&page(&shapes).master(1, &heavy).write());
    // The last one that is read can go over it once.
    assert!(state.work <= WORK + 300_000, "{}", state.work);
    assert_eq!(count(&d, &Part::Rest), 1);
    assert_eq!(state.boxes, BOXES);
    assert_eq!(d.pages[0].items.len(), state.shapes + BOXES);
}

#[test]
fn a_background_is_parsed_once() {
    let one = shape("ID='1'", (5., 5.), (2., 1.), &outline(0, &[], BOX));
    let size = cells(&[("PageWidth", "10"), ("PageHeight", "10")]);
    let empty = "<a/>".repeat(100_000);
    let mut drawing = Drawing::default().page("ID='99' Background='1'", &size, &(one + &empty));
    for id in 0..50 {
        drawing = drawing.page(&format!("ID='{id}' BackPage='99'"), &size, "");
    }
    let (d, _, left) = read_file(&drawing.write());
    assert_eq!((d.pages.len(), d.unshown.len()), (50, 0));
    assert!(d.pages.iter().all(|page| page.items.len() == 1));
    assert!(left.all > NODES - 110_000, "{}", left.all);
}

#[test]
fn a_long_text_is_not_read_to_its_end() {
    let text = format!("<Text>{}</Text>", "ب".repeat(1_000_000));
    let shapes = shape("ID='1'", (5., 5.), (2., 1.), &text);
    let (d, state, _) = read_file(&page(&shapes).write());
    let Item::Text(label) = &d.pages[0].items[0] else {
        panic!("no text")
    };
    assert_eq!(label.text.len(), 4096);
    assert!(state.work < 1_000);
}
