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

fn pad_rect(r: sk::Rect, before: f32, after: f32) -> Option<sk::Rect> {
    sk::Rect::from_ltrb(
        r.left() - before,
        r.top() - before,
        r.right() + after,
        r.bottom() + after,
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
    // The route margin alone can clip custom heads and curved shafts.
    // Use the same painted paths as the renderer, including hollow markers.
    if let Ok(built) = cached_build_connector(points, s, None, 1) {
        for (paths, pad) in [
            (&built.shaft_paths, s.width * 0.5),
            (&built.head_strokes, built.head_stroke_width * 0.5),
            (&built.head_fills, 0.0),
        ] {
            for path in paths {
                let b = path.compute_tight_bounds().unwrap_or_else(|| path.bounds());
                include(b.left(), b.top(), pad);
                include(b.right(), b.bottom(), pad);
            }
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
                    let pad = st.width * 0.5 + 1.;
                    // draw.io's pictures leave more after a thin border than before
                    // it, so a 1 px border still falls on whole pixels.
                    let after = if marker_margin {
                        pad.max(3.5 - pad)
                    } else {
                        pad
                    };
                    pad_rect(r, pad, after)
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
            Item::Shadow(items) => {
                if let Some(b) = items_bounds(items, tr, depth + 1, text, marker_margin) {
                    out = expand_rect(out, b);
                }
                continue;
            }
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
