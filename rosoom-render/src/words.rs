// SPDX-License-Identifier: MPL-2.0
//! The words of a page and where they are, to search in a drawing that has only
//! its picture.
use super::*;

/// Every text of the page with its box in page pixels, in the order they are
/// drawn. One in an SVG picture counts too.
pub fn page_words(page: &Page) -> Vec<(Box2, String)> {
    let mut found = Vec::new();
    collect(&page.items, Transform::identity(), 0, &mut found);
    found
}

fn collect(items: &[Item], tr: Transform, depth: u8, found: &mut Vec<(Box2, String)>) {
    if depth > 64 {
        return;
    }
    for item in items {
        match item {
            Item::Group {
                opacity,
                transform,
                items,
                ..
            } if *opacity > 0. => collect(items, tr.pre_concat(*transform), depth + 1, found),
            Item::Text(t) => add(t.bounds, tr, t.text.clone(), found),
            Item::Svg(tree) => svg(tree.root(), tr, depth + 1, found),
            _ => {}
        }
    }
}

fn svg(group: &usvg::Group, tr: Transform, depth: u8, found: &mut Vec<(Box2, String)>) {
    if depth > 64 {
        return;
    }
    for node in group.children() {
        match node {
            usvg::Node::Group(child) => svg(child, tr, depth + 1, found),
            usvg::Node::Text(t) => {
                let text = t.chunks().iter().map(|c| c.text()).collect::<Vec<_>>();
                // It is measured in the picture, with all that turns it there.
                let b = t.abs_bounding_box();
                let b = Box2::new(b.x(), b.y(), b.width(), b.height());
                add(b, tr, text.join(" "), found);
            }
            _ => {}
        }
    }
}

fn add(b: Box2, tr: Transform, text: String, found: &mut Vec<(Box2, String)>) {
    if text.trim().is_empty() {
        return;
    }
    let area = sk::Rect::from_xywh(b.x, b.y, b.w.max(1.), b.h.max(1.));
    if let Some(r) = area.and_then(|r| r.transform(tr)) {
        found.push((Box2::new(r.x(), r.y(), r.width(), r.height()), text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_in_groups_have_their_place_on_the_page() {
        let text = |text: &str| {
            Item::Text(TextBox {
                bounds: Box2::new(10., 20., 30., 40.),
                text: text.into(),
                ..Default::default()
            })
        };
        let group = |opacity, items| Item::Group {
            opacity,
            transform: Transform::from_row(2., 0., 0., 2., 100., 0.),
            clip: None,
            items,
        };
        let mut page = Page::new("One", 400., 300.);
        page.items = vec![
            text("first"),
            text(" "),
            group(1., vec![text("second")]),
            group(0., vec![text("not seen")]),
        ];
        assert_eq!(
            page_words(&page),
            [
                (Box2::new(10., 20., 30., 40.), "first".to_owned()),
                (Box2::new(120., 40., 60., 80.), "second".to_owned()),
            ]
        );
    }
}
