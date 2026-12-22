// SPDX-License-Identifier: MPL-2.0
use super::*;
fn expand_rect(acc: Option<sk::Rect>, r: sk::Rect) -> Option<sk::Rect> {
    if !(r.left().is_finite()
        && r.top().is_finite()
        && r.right().is_finite()
        && r.bottom().is_finite())
    {
        return acc;
    }
    Some(match acc {
        Some(a) => a.join(&r).unwrap_or(a),
        None => r,
    })
}

fn pad_rect(r: sk::Rect, pad: f32) -> Option<sk::Rect> {
    sk::Rect::from_ltrb(
        r.left() - pad,
        r.top() - pad,
        r.right() + pad,
        r.bottom() + pad,
    )
}

// Include protruding decorations in addition to the marker margin.
fn connector(points: &[(f32, f32)], s: &Stroke, marker_margin: bool) -> Option<sk::Rect> {
    if points.len() < 2 || s.width <= 0. || s.color[3] == 0 {
        return None;
    }
    let mut left = f32::INFINITY;
    let mut top = left;
    let mut right = -left;
    let mut bottom = right;
    let mut include = |x: f32, y: f32, p: f32| {
        left = left.min(x - p);
        right = right.max(x + p);
        top = top.min(y - p);
        bottom = bottom.max(y + p);
    };
    for &(x, y) in points {
        // mxConnector reserves one marker plus the half stroke around
        // the entire route, including bends and detached endpoints.
        let pad = if marker_margin && (s.start_arrow || s.end_arrow) {
            s.arrow_size.clamp(0.5, 32.) * s.width
        } else {
            1.
        };
        include(x, y, s.width * 0.5 + pad.max(1.));
    }
    let first = points[0];
    let last = *points.last()?;
    for (enabled, kind, (x, y), other) in [
        (
            s.start_arrow,
            s.start_kind,
            first,
            points.iter().find(|&&p| p != first),
        ),
        (
            s.end_arrow,
            s.end_kind,
            last,
            points.iter().rev().find(|&&p| p != last),
        ),
    ] {
        if !enabled {
            continue;
        }
        let Some(&(a, b)) = other else { continue };
        let size = s.arrow_size.clamp(0.5, 32.) * s.width;
        let scale = size / (x - a).hypot(y - b);
        let (dx, dy) = ((x - a) * scale, (y - b) * scale);
        if kind == Arrow::Oval {
            include(x - 0.5 * dx, y - 0.5 * dy, size * 0.5);
            continue;
        }
        let mut at = |u: f32, v: f32| {
            include(
                x + u * dx - v * dy,
                y + u * dy + v * dx,
                if kind == Arrow::Open || !kind.cardinality().is_empty() {
                    s.width / 2.
                } else {
                    0.
                },
            )
        };
        if !kind.cardinality().is_empty() {
            for &(u, v) in kind.cardinality().iter().flatten() {
                at(u, v);
            }
            continue;
        }
        for side in [-1., 1.] {
            at(-0.43f32.cos(), side * 0.43f32.sin());
        }
        if kind == Arrow::Diamond {
            at(-1.8, 0.);
        }
    }
    sk::Rect::from_ltrb(left, top, right, bottom)
}

fn box_rect(b: Box2) -> Option<sk::Rect> {
    sk::Rect::from_xywh(b.x, b.y, b.w.max(0.01), b.h.max(0.01))
}

/// Content extents for a tight export. Measure text with the same engine
/// used to paint it. Paper and empty wrapping rectangles contribute no ink.
pub fn ink_bounds(page: &Page, text: &dyn TextEngine) -> Option<sk::Rect> {
    items_bounds(&page.items, Transform::identity(), 0, text, false)
}

/// draw.io's crop includes a marker margin around the connector route.
/// Keep the tighter visible bounds for ordinary picture export.
pub fn drawio_bounds(page: &Page, text: &dyn TextEngine) -> Option<sk::Rect> {
    items_bounds(&page.items, Transform::identity(), 0, text, true)
}

fn items_bounds(
    items: &[Item],
    tr: Transform,
    depth: u8,
    text: &dyn TextEngine,
    marker_margin: bool,
) -> Option<sk::Rect> {
    if depth > 64 {
        return None;
    }
    let mut out: Option<sk::Rect> = None;
    for item in items {
        let local = match item {
            Item::Shape(s) => {
                let r = s.path.bounds();
                if let Some(st) = s
                    .stroke
                    .as_ref()
                    .filter(|st| st.width > 0. && st.color[3] > 0)
                {
                    pad_rect(r, st.width * 0.5 + 1.0)
                } else {
                    (!matches!(s.fill, None | Some(Fill::Solid([_, _, _, 0])))).then_some(r)
                }
            }
            Item::Connector { points, stroke } => connector(points, stroke, marker_margin),
            Item::Text(t) => {
                if !t.text.trim().is_empty()
                    && let Ok(glyphs) = text.layout(t)
                    && let Some(b) = items_bounds(&glyphs, tr, depth + 1, text, marker_margin)
                {
                    out = expand_rect(out, b);
                }
                continue;
            }
            Item::Placeholder { bounds, .. } => box_rect(*bounds),
            Item::Svg(tree) => Some(tree.root().stroke_bounding_box()),
            Item::Group {
                items,
                transform,
                opacity,
                clip,
            } => {
                if *opacity <= 0. {
                    continue;
                }
                let child = tr.pre_concat(*transform);
                if let Some(mut gb) = items_bounds(items, child, depth + 1, text, marker_margin) {
                    if let Some(path) = clip {
                        let Some(clipped) = path
                            .bounds()
                            .transform(child)
                            .and_then(|b| gb.intersect(&b))
                        else {
                            continue;
                        };
                        gb = clipped;
                    }
                    out = expand_rect(out, gb);
                }
                continue;
            }
        };
        if let Some(r) = local.and_then(|r| r.transform(tr)) {
            out = expand_rect(out, r);
        }
    }
    out
}
