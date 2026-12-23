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

/// The labels that a line of the page runs through.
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
        let Item::Text(t) = item else { continue };
        let b = ink(page, item);
        let mut ys = b.top().floor() as u32..(b.bottom().ceil() as u32).min(h);
        if ys.any(|y| {
            (b.left().floor() as u32..(b.right().ceil() as u32).min(w))
                .any(|x| mask.pixmap.pixel(x, y).unwrap().alpha() > 12)
        }) {
            found.push(t.text.clone());
        }
    }
    found
}

#[test]
fn a_line_never_runs_through_its_own_label() {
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
            let check = |s: &DiagramSession| {
                let editor = s.pages()[0].lower().unwrap();
                let viewer = rosoom_core::parse(write_drawio(s).unwrap().as_bytes())
                    .unwrap()
                    .pages
                    .remove(0);
                for (name, page) in [("editor", editor), ("viewer", viewer)] {
                    assert_eq!(struck(&page), [""; 0], "{kind:?} {text} in the {name}");
                }
            };
            check(&s);
            // Its own label moved along the line.
            s.move_label(0, edge, None, on(0.2)).unwrap();
            check(&s);
        }
    }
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
