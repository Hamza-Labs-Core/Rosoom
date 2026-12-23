// SPDX-License-Identifier: MPL-2.0
//! Layout checks for authored diagrams only. Measure the same outlines and
//! painted connector pixels as the renderer, including dashes and arrowheads.
use rosoom_core::{Box2, Item, Transform, edit::DiagramSession};
use rosoom_render::{LocalText, ink_bounds, render_surface, sk::Rect};

fn near(a: Rect, b: Rect) -> bool {
    let dx = (a.left() - b.right()).max(b.left() - a.right()).max(0.);
    let dy = (a.top() - b.bottom()).max(b.top() - a.bottom()).max(0.);
    dx.hypot(dy) < 8.
}

fn borders(b: Box2, width: f32) -> [Rect; 4] {
    let (x, y, w, h) = (b.x, b.y, b.w, b.h);
    let d = width.max(0.1);
    [
        Rect::from_xywh(x - d / 2., y, d, h).unwrap(),
        Rect::from_xywh(x + w - d / 2., y, d, h).unwrap(),
        Rect::from_xywh(x, y - d / 2., w, d).unwrap(),
        Rect::from_xywh(x, y + h - d / 2., w, d).unwrap(),
    ]
}

pub fn label_issues(doc: &DiagramSession) -> Vec<String> {
    let mut issues = vec![];
    for model in doc.pages() {
        let page = model.lower().unwrap();
        let mut layer = page.clone();
        layer.background = None;
        layer.items.clear();
        let mut labels = vec![];
        let mut obstacles = vec![];
        for node in &model.nodes {
            if node.frame.is_some() {
                for side in borders(node.bounds, node.stroke_width) {
                    obstacles.push((node.label.clone(), side));
                }
            }
        }
        for (i, item) in page.items.iter().enumerate() {
            layer.items.clear();
            layer.items.push(item.clone());
            if matches!(item, Item::Group { .. } | Item::Svg(_)) {
                if let Some(b) = ink_bounds(&layer, &LocalText) {
                    obstacles.push(("icon".to_string(), b));
                }
                continue;
            }
            let Item::Text(t) = item else { continue };
            if t.text.trim().is_empty() {
                continue;
            }
            let name = format!("{} / {}", model.name, t.text);
            let Some(b) = ink_bounds(&layer, &LocalText) else {
                issues.push(format!("{name}: no visible text"));
                continue;
            };
            if t.text.len() > 4096
                || t.shaped_lines().unwrap().iter().any(|line| line.truncated)
                || b.left() < 0.
                || b.top() < 0.
                || b.right() > page.width
                || b.bottom() > page.height
            {
                issues.push(format!("{name}: clipped or missing words {b:?}"));
            }
            for (_, other, other_bounds) in &labels {
                if near(b, *other_bounds) {
                    issues.push(format!("{name} too close to {other}"));
                }
            }
            labels.push((i, name, b));
        }
        for (_, name, b) in &labels {
            for (object, rect) in &obstacles {
                if near(*b, *rect) {
                    issues.push(format!("{name} {b:?} too close to {object} {rect:?}"));
                }
            }
        }
        for (i, item) in page.items.iter().enumerate() {
            let Item::Connector { stroke, .. } = item else {
                continue;
            };
            layer.items.clear();
            layer.items.push(item.clone());
            let mask = render_surface(
                &layer,
                page.width.ceil() as u32,
                page.height.ceil() as u32,
                Transform::identity(),
                &LocalText,
                &|| false,
                true,
            )
            .unwrap();
            assert!(!mask.partial);
            for (j, name, b) in &labels {
                let gap = if i + 1 == *j && stroke.label_gap.is_some() {
                    3.5
                } else {
                    8.
                };
                let xs = (b.left() - gap).floor() as u32
                    ..((b.right() + gap).ceil() as u32).min(mask.pixmap.width());
                let mut ys = (b.top() - gap).floor() as u32
                    ..((b.bottom() + gap).ceil() as u32).min(mask.pixmap.height());
                if ys.any(|y| {
                    xs.clone().any(|x| {
                        let dx = (b.left() - x as f32 - 0.5)
                            .max(x as f32 + 0.5 - b.right())
                            .max(0.);
                        let dy = (b.top() - y as f32 - 0.5)
                            .max(y as f32 + 0.5 - b.bottom())
                            .max(0.);
                        dx.hypot(dy) < gap && mask.pixmap.pixel(x, y).unwrap().alpha() > 12
                    })
                }) {
                    issues.push(format!("{name} {b:?} too close to connector {i}"));
                }
            }
        }
    }
    issues
}
