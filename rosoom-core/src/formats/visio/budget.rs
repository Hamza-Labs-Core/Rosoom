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
fn shadows_never_take_the_room_of_shapes() {
    let shadow = cells(&[("ShdwPattern", "1"), ("ShapeShdwBlur", "0.05")]);
    let put = |id: usize, points: usize| {
        let ends: Vec<_> = (0..points)
            .map(|i| (i as f64 / 1_000.).to_string())
            .collect();
        let values: Vec<_> = ends.iter().map(|x| [x.as_str(), "1"]).collect();
        let mut rows: Vec<(&str, &[&str])> = vec![("MoveTo", &["0", "0"])];
        rows.extend(values.iter().map(|v| ("LineTo", &v[..])));
        rows.push(("LineTo", &["0", "0"]));
        let at = ((id % 90) as f64 / 10., (id % 70) as f64 / 10.);
        let inner = shadow.clone() + &outline(0, &[], &rows);
        shape(&format!("ID='{id}'"), at, (0.1, 0.1), &inner)
    };
    let shades = |page: &Page| {
        let all = page.items.iter();
        all.filter(|i| matches!(i, Item::Shadow(_))).count()
    };
    // More shapes than shadows can be.
    let many: String = (0..2_500).map(|id| put(id, 2)).collect();
    let (d, state, _) = read_file(&page(&many).write());
    // It is said once that some are missing.
    assert_eq!((d.unshown.len(), count(&d, &Part::Shadows)), (1, 1));
    assert_eq!(shades(&d.pages[0]), shade::SHADES);
    assert_eq!(d.pages[0].items.len(), 2_500 + shade::SHADES);
    assert!(state.shade_cost <= shade::SHADE_COST);

    // Few shapes with many points, which are nearly all that a file can have.
    let large: String = (0..45)
        .map(|id| shape(&format!("ID='{id}' Master='1'"), (5., 5.), (2., 1.), ""))
        .collect();
    let (d, state, _) = read_file(&page(&large).master(1, &put(1, 10_000)).write());
    assert_eq!((d.unshown.len(), count(&d, &Part::Shadows)), (1, 1));
    let count = shades(&d.pages[0]);
    assert_eq!(d.pages[0].items.len(), 45 + count);
    assert!((10..45).contains(&count), "{count} shadows");
    assert!(state.shade_cost <= shade::SHADE_COST);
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
            let pin = cells(&[("PinX", &at.0.to_string()), ("PinY", &at.1.to_string())]);
            format!("<Shape ID='{id}' Master='1'>{pin}</Shape>")
        })
        .collect();
    let (d, state, _) = read_file(&page(&shapes).master(1, &heavy).write());
    // The last one that is read can go over it once.
    assert!(state.work <= WORK + 300_000, "{}", state.work);
    assert_eq!(count(&d, &Part::Rest), 1);
    assert_eq!(state.boxes, BOXES);
    assert_eq!(d.pages[0].items.len(), state.shapes + BOXES);
    // A box is as large as the master, whose size the shape does not repeat.
    let Some(Item::Shape(last)) = d.pages[0].items.last() else {
        panic!("no box")
    };
    let bounds = last.path.bounds();
    assert!((bounds.width() - 192.).abs() < 0.1 && (bounds.height() - 96.).abs() < 0.1);
}

#[test]
fn boxes_come_before_their_texts_when_room_is_short() {
    let put = |id: usize, text: &str| {
        let at = ((id % 90) as f64 / 10., (id % 70) as f64 / 10.);
        let inner = outline(0, &[], BOX) + &format!("<Text>{text}</Text>");
        shape(&format!("ID='{id}'"), at, (0.1, 0.1), &inner)
    };
    let long = "a".repeat(4096);
    let mut shapes: String = (0..40).map(|id| put(id, &long)).collect();
    shapes.extend((40..2_400).map(|id| put(id, "twenty letters long.")));
    let (d, state, _) = read_file(&page(&shapes).write());
    assert!(state.cost <= SCENE_LIMIT);
    assert_eq!(state.boxes, BOXES);
    let items = d.pages[0].items.iter();
    let boxes = items.filter(|item| matches!(item, Item::Shape(_))).count();
    assert!(boxes >= BOXES + 30, "{boxes}");
}

#[test]
fn the_style_of_a_text_is_found_without_a_search() {
    let many: String = (0..10_000)
        .map(|at| format!("<Section N='Geometry' IX='{at}'/>"))
        .collect();
    let look = |sections: &str| {
        let shapes: String = (0..100)
            .map(|id| {
                let head = format!("ID='{id}' TextStyle='1'");
                shape(&head, (5., 5.), (2., 1.), "<Text>a</Text>")
            })
            .collect();
        let mut drawing = page(&shapes);
        drawing.styles = format!(
            "<StyleSheet ID='1'>{sections}<Section N='Character' IX='0'><Row IX='0'><Cell N='Size' V='0.25'/></Row></Section></StyleSheet>"
        );
        sheet::LOOKED.set(0);
        let (d, _, _) = read_file(&drawing.write());
        assert!(matches!(&d.pages[0].items[0], Item::Text(t) if t.size == 24.));
        sheet::LOOKED.get()
    };
    let (few, many) = (look(""), look(&many));
    assert_eq!(few, many);
    assert!((100..10_000).contains(&many), "{many}");
}

#[test]
fn masters_that_a_master_names_are_followed_once() {
    let named: String = (2..=1_001)
        .map(|id| format!("<Shape ID='{id}' Master='{id}'/>"))
        .collect();
    let first = shape(
        "ID='1' Type='Group'",
        (1., 1.),
        (2., 2.),
        &format!("<Shapes>{named}</Shapes>"),
    );
    let mut drawing = Drawing::default().master(1, &first);
    for id in 2..=1_001 {
        drawing = drawing.master(id, "");
    }
    let size = cells(&[("PageWidth", "10"), ("PageHeight", "10")]);
    // Keep the hidden group, but do not expand its empty children on every page.
    let hidden = "<Section N='Layer'><Row IX='0'><Cell N='Visible' V='0'/></Row></Section>";
    let one = "<Shape ID='1' Master='1'><Cell N='LayerMember' V='0'/></Shape>";
    for id in 0..10 {
        drawing = drawing.page(&format!("ID='{id}'"), &(size.clone() + hidden), one);
    }
    let (d, state, _) = read_file(&drawing.write());
    assert_eq!((d.pages.len(), d.unshown.len()), (10, 0));
    assert!((1_000..2_000).contains(&state.work), "{}", state.work);
    assert_eq!(state.shapes, 10);
}

#[test]
fn an_empty_master_does_not_hide_data_on_its_reference() {
    let group = "<Shape ID='1' Type='Group'><Shapes><Shape ID='2' Master='2'><Section N='Property'><Row N='Owner'><Cell N='Value' V='Sara'/></Row></Section></Shape></Shapes></Shape>";
    let drawing = page("<Shape ID='3' Master='1'/>")
        .master(1, group)
        .master(2, "");
    let (doc, _, _) = read_file(&drawing.write());
    let records = doc.pages[0].visio.as_ref().unwrap();
    assert_eq!(records.shapes.len(), 2);
    assert_eq!(records.shapes[1].data.value("visioValue1"), Some("Sara"));
}

#[test]
fn a_page_with_too_many_namespaces_is_named() {
    let mut nested = String::from("<PageContents>");
    for level in 0..100 {
        let names = (0..256).map(|i| format!(" xmlns:p{level}_{i}='u'"));
        nested += &format!("<a{}>", names.collect::<String>());
    }
    nested += "<a xmlns:q='q'/>";
    nested += &"</a>".repeat(100);
    nested += "</PageContents>";
    let good = shape("ID='1'", (5., 5.), (2., 1.), &outline(0, &[], BOX));
    let good = format!("<PageContents><Shapes>{good}</Shapes></PageContents>");
    let bytes = vsdx::zip(&[
        ("visio/document.xml", b"<VisioDocument/>"),
        ("visio/pages/page1.xml", good.as_bytes()),
        ("visio/pages/page2.xml", nested.as_bytes()),
    ]);
    let (d, _, _) = read_file(&bytes);
    assert_eq!((d.pages.len(), d.pages[0].items.len()), (2, 1));
    let named: Vec<_> = d.unshown.iter().map(|u| (u.page, &u.part)).collect();
    assert_eq!(named, [(1, &Part::Page)]);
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
    let work = |letters: usize| {
        let text = format!("<Text>{}</Text>", "ب".repeat(letters));
        let shapes = shape("ID='1'", (5., 5.), (2., 1.), &text);
        let (d, state, _) = read_file(&page(&shapes).write());
        let Item::Text(label) = &d.pages[0].items[0] else {
            panic!("no text")
        };
        assert_eq!(label.text.len(), 4096);
        state.work
    };
    // What is kept is measured, which counts three times. To look at all of the
    // long one would be over 31,000 more.
    let (kept, long) = (work(2_048), work(1_000_000));
    assert_eq!(kept, long);
    assert!(long < 3 * 4096 + 1_000, "{long}");
}
