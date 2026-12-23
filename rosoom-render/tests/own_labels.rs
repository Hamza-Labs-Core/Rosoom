// SPDX-License-Identifier: MPL-2.0
//! No connector that is drawn here runs through a label of its own.
#![cfg(feature = "bundled-fonts")]
use rosoom_core::{
    Box2, Item, Page, Transform,
    edit::{DiagramSession, NodeKind, Place, Port, RouteKind, Terminal},
    write::write_drawio,
};
use rosoom_render::{LocalText, ink_bounds, render_surface, sk::Rect};

/// Two shapes, one below the other's side, and a line between them.
fn joined(kind: RouteKind) -> (DiagramSession, u64) {
    let mut s = DiagramSession::new_blank(900., 600.).unwrap();
    let ends = [(80., 80.), (560., 380.)].map(|(x, y)| {
        let id = s.add_node(0, NodeKind::Rectangle, Box2::new(x, y, 120., 60.), "");
        Terminal::Node(id.unwrap(), Port::Floating)
    });
    let edge = s.connect(0, 0, ends[0], ends[1], kind, "").unwrap();
    (s, edge)
}

fn ink(page: &Page, item: &Item) -> Rect {
    let mut layer = page.clone();
    layer.background = None;
    layer.items = vec![item.clone()];
    ink_bounds(&layer, &LocalText).expect("letters")
}

/// Where a label and the lines of the page are.
fn place(page: &Page, item: &Item) -> String {
    let Item::Text(t) = item else {
        return String::new();
    };
    let mut told = format!(
        "\n  {:?}\n  ink {:?}\n  box {:?}, font {:?} {}, rtl {:?}, no_wrap {}, {} lines",
        t.text,
        ink(page, item),
        t.bounds,
        t.font,
        t.size,
        t.rtl,
        t.no_wrap,
        t.shaped_lines().map_or(0, |l| l.len()),
    );
    for line in &page.items {
        if let Item::Connector { points, stroke } = line {
            told += &format!(
                "\n  line {points:?}, width {}, sleek {}, {:?}\n  gap {:?}, more {:?}",
                stroke.width, stroke.sleek, stroke.curve, stroke.label_gap, stroke.gaps,
            );
        }
    }
    told
}

/// The labels that a line of the page runs through, and all there is to know
/// about the place where it does.
fn struck(page: &Page) -> Vec<String> {
    let mut lines = page.clone();
    lines.background = None;
    lines.items.retain(|i| matches!(i, Item::Connector { .. }));
    let (w, h) = (page.width.ceil() as u32, page.height.ceil() as u32);
    let mask = render_surface(
        &lines,
        w,
        h,
        Transform::identity(),
        &LocalText,
        &|| false,
        true,
    )
    .unwrap();
    let mut found = vec![];
    for item in &page.items {
        if !matches!(item, Item::Text(_)) {
            continue;
        }
        let b = ink(page, item);
        let xs = b.left().floor() as u32..(b.right().ceil() as u32).min(w);
        let ys = b.top().floor() as u32..(b.bottom().ceil() as u32).min(h);
        let hits: Vec<_> = ys
            .flat_map(|y| xs.clone().map(move |x| (x, y)))
            .map(|(x, y)| (x, y, mask.pixmap.pixel(x, y).unwrap().alpha()))
            .filter(|hit| hit.2 > 12)
            .collect();
        if hits.is_empty() {
            continue;
        }
        found.push(format!(
            "{} pixels of a line (x, y, alpha), first {:?}, last {:?}{}",
            hits.len(),
            &hits[..hits.len().min(6)],
            hits.last(),
            place(page, item),
        ));
    }
    found
}

#[test]
fn a_line_never_runs_through_its_own_label() {
    let mut found = vec![];
    for kind in [
        RouteKind::Straight,
        RouteKind::RightAngled,
        RouteKind::Curved,
    ] {
        for text in [
            "Copy 2",
            "نسخة 2",
            "Send it back for review",
            "إعادة الطلب للمراجعة",
            "Send it back\nfor review",
            "Send it back\nfor a review\nby the group",
            "إعادة الطلب\nللمراجعة من\nالمجموعة",
        ] {
            let (mut s, edge) = joined(kind);
            // Its own label where a new one goes, and two more on the line.
            s.add_label(0, edge, Place::default(), text).unwrap();
            let on = |along| Place {
                along,
                ..Place::default()
            };
            for along in [-0.5, 0.5] {
                s.add_label(0, edge, on(along), text).unwrap();
            }
            let mut check = |s: &DiagramSession, moved: bool| {
                let editor = s.pages()[0].lower().unwrap();
                let viewer = rosoom_core::parse(write_drawio(s).unwrap().as_bytes())
                    .unwrap()
                    .pages
                    .remove(0);
                for (name, page) in [("editor", editor), ("viewer", viewer)] {
                    for hit in struck(&page) {
                        found.push(format!("{kind:?} in the {name}, moved {moved}: {hit}"));
                    }
                }
            };
            check(&s, false);
            // Its own label moved along the line.
            s.move_label(0, edge, None, on(0.2)).unwrap();
            check(&s, true);
        }
    }
    // Every case at once, so that one run tells all of them.
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// draw.io can give a further label a width, and breaks it into lines there.
#[test]
fn a_line_does_not_run_through_a_wrapped_label() {
    let mut found = vec![];
    // The middle of each line. The right-angled one goes 460 across and 280
    // down: 370 of its 740 is 370 across.
    for (look, middle) in [
        ("", (330., 240.)),
        ("rosoomAutoCurve=1;curved=1;", (330., 240.)),
        ("edgeStyle=orthogonalEdgeStyle;", (470., 100.)),
    ] {
        for (text, lines) in [
            ("Send it back", 2),
            ("Send it back for review", 3),
            ("إعادة الطلب للمراجعة", 2),
        ] {
            let xml = format!(
                r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" style="{look}endArrow=classic;html=1;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="100" y="100" as="sourcePoint"/><mxPoint x="560" y="380" as="targetPoint"/></mxGeometry></mxCell><mxCell id="l" value="{text}" style="edgeLabel;html=1;align=center;verticalAlign=middle;whiteSpace=wrap;fontSize=14;" vertex="1" connectable="0" parent="e"><mxGeometry relative="1" width="60" height="60" as="geometry"><mxPoint x="-30" y="-30" as="offset"/></mxGeometry></mxCell></root></mxGraphModel>"#
            );
            let viewer = rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0);
            let editor = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            let editor = editor.pages()[0].lower().unwrap();
            for (name, page) in [("editor", editor), ("viewer", viewer)] {
                let label = page
                    .items
                    .iter()
                    .find(|i| matches!(i, Item::Text(t) if t.text == text));
                let Some(item @ Item::Text(t)) = label else {
                    found.push(format!("{look} in the {name}: no {text}"));
                    continue;
                };
                // Its middle is on the line, and it has its own width.
                let (x, y) = t.bounds.center();
                let on_line = (x - middle.0).abs() < 2. && (y - middle.1).abs() < 2.;
                // The line stops no farther away than the box, which is 60 wide.
                let gaps = page.items.iter().filter_map(|i| match i {
                    Item::Connector { stroke, .. } => Some(stroke),
                    _ => None,
                });
                let near = gaps
                    .flat_map(|s| s.label_gap.iter().chain(&s.gaps))
                    .all(|gap| gap.w <= 72.);
                if t.shaped_lines().unwrap().len() < lines || !on_line || !near {
                    let told = place(&page, item);
                    found.push(format!("{look} in the {name}, not as in draw.io: {told}"));
                }
                for hit in struck(&page) {
                    found.push(format!("{look} in the {name}: {hit}"));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_box_of_a_label_holds_all_its_letters() {
    for text in ["Copy 2", "نسخة 2", "WWWW mmmm", "إعادة الطلب للمراجعة"] {
        let (mut s, edge) = joined(RouteKind::Curved);
        s.add_label(0, edge, Place::default(), text).unwrap();
        let page = s.pages()[0].lower().unwrap();
        let item = page
            .items
            .iter()
            .find(|i| matches!(i, Item::Text(t) if t.text == text))
            .unwrap();
        let (b, letters) = (s.pages()[0].label_spots()[0].bounds, ink(&page, item));
        assert!(
            b.x <= letters.left() + 1. && letters.right() - 1. <= b.x + b.w,
            "{text}: {b:?} around {letters:?}"
        );
        assert!(
            b.w - letters.width() < 8.,
            "{text}: {b:?} is too wide for {letters:?}"
        );
    }
}
