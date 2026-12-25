// SPDX-License-Identifier: MPL-2.0
//! Whole-pixel sharpness for axis-aligned straight lines and shape borders at 1x, 1.25x, 1.5x, 2x.
//!
//! Straight strokes land on whole device pixel boundaries (zero grey anti-aliasing fuzz along
//! straight edges), while rounded corners, diagonal segments, ellipses, diamonds, and curved
//! connectors remain smoothly anti-aliased.

use crate::sk;
use rosoom_core::{LineCap, Path, PathBuilder, Transform};

/// Return `(sx, sy)` if `tr` is a pure positive axis-aligned scale + translation (no rotation/skew).
pub(crate) fn axis_aligned_scale(tr: Transform) -> Option<(f32, f32)> {
    if tr.kx.abs() < 1e-4 && tr.ky.abs() < 1e-4 && tr.sx > 0.01 && tr.sy > 0.01 {
        Some((tr.sx, tr.sy))
    } else {
        None
    }
}

/// Snap a stroke width in device pixels to a clean positive integer so both edges of any
/// axis-aligned stroke land on exact pixel boundaries.
/// Keeps `1.5px` neutral borders visibly quieter than `2.5px` accented borders across all
/// standard display scales (`1x`: 2 vs 3, `1.25x`: 2 vs 3, `1.5x`: 2 vs 4, `2x`: 3 vs 5)
/// without thinning `1.5px` borders down to `1px` at `1x`.
pub(crate) fn snap_device_width(user_width: f32, scale: f32) -> f32 {
    (user_width * scale).round().max(1.0)
}

/// Snap a centerline coordinate `v` in device pixels so a stroke of integer width `dev_w`
/// covers an exact integer span `[v - dev_w/2, v + dev_w/2]` with zero sub-pixel fringe.
#[inline]
pub(crate) fn snap_center(v: f32, dev_w: f32) -> f32 {
    if !(dev_w.max(1.0) as u32).is_multiple_of(2) {
        v.floor() + 0.5
    } else {
        whole(v)
    }
}

/// The nearest whole pixel. Halfway it is always the next one, also left of the
/// canvas, so that a line has the same place in every part of a picture.
fn whole(v: f32) -> f32 {
    (v + 0.5).floor()
}

/// Check if `path` is an axis-aligned rectangle or rounded rectangle (has straight horizontal and
/// vertical outer sides on its bounding box and zero diagonal line segments).
fn is_axis_aligned_rect_or_round_rect(path: &Path) -> bool {
    use rosoom_core::usvg::tiny_skia_path::PathSegment;
    let b = path.bounds();
    if b.width() < 2.0 || b.height() < 2.0 {
        return false;
    }
    let eps = 0.05;
    let mut top = false;
    let mut bottom = false;
    let mut left = false;
    let mut right = false;
    let mut start = sk::Point::default();
    let mut prev = start;
    let mut closed = false;

    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                start = p;
                prev = p;
            }
            PathSegment::LineTo(p) => {
                let dx = (p.x - prev.x).abs();
                let dy = (p.y - prev.y).abs();
                if dx > eps && dy > eps {
                    return false;
                }
                if dy <= eps && dx > 0.5 {
                    if (p.y - b.top()).abs() <= eps {
                        top = true;
                    } else if (p.y - b.bottom()).abs() <= eps {
                        bottom = true;
                    }
                } else if dx <= eps && dy > 0.5 {
                    if (p.x - b.left()).abs() <= eps {
                        left = true;
                    } else if (p.x - b.right()).abs() <= eps {
                        right = true;
                    }
                }
                prev = p;
            }
            PathSegment::QuadTo(_, p) => {
                prev = p;
            }
            PathSegment::CubicTo(_, _, p) => {
                prev = p;
            }
            PathSegment::Close => {
                let dx = (start.x - prev.x).abs();
                let dy = (start.y - prev.y).abs();
                if dx > eps && dy > eps {
                    return false;
                }
                if dy <= eps && dx > 0.5 {
                    if (start.y - b.top()).abs() <= eps {
                        top = true;
                    } else if (start.y - b.bottom()).abs() <= eps {
                        bottom = true;
                    }
                } else if dx <= eps && dy > 0.5 {
                    if (start.x - b.left()).abs() <= eps {
                        left = true;
                    } else if (start.x - b.right()).abs() <= eps {
                        right = true;
                    }
                }
                closed = true;
                prev = start;
            }
        }
    }
    closed && top && bottom && left && right
}

/// If `path` is an axis-aligned rectangle or rounded rectangle under an axis-aligned transform `tr`,
/// return a device-space affine transform that snaps all 4 straight sides onto exact whole-pixel
/// stroke boundaries for `dev_w`, while smoothly remapping any rounded corners.
pub(crate) fn snap_rect_transform(
    path: &Path,
    stroke_width: f32,
    tr: Transform,
) -> Option<(Transform, f32)> {
    let (sx, sy) = axis_aligned_scale(tr)?;
    if stroke_width <= 0.0 || stroke_width > 24.0 || !is_axis_aligned_rect_or_round_rect(path) {
        return None;
    }
    let b = path.bounds();
    let dev_w = snap_device_width(stroke_width, sx.min(sy));
    let l0 = b.left() * tr.sx + tr.tx;
    let r0 = b.right() * tr.sx + tr.tx;
    let t0 = b.top() * tr.sy + tr.ty;
    let b0 = b.bottom() * tr.sy + tr.ty;

    let sl = snap_center(l0, dev_w);
    let mut sr = snap_center(r0, dev_w);
    if sr <= sl + 1.0 {
        sr = sl + 1.0;
    }
    let st = snap_center(t0, dev_w);
    let mut sb = snap_center(b0, dev_w);
    if sb <= st + 1.0 {
        sb = st + 1.0;
    }

    let new_sx = (sr - sl) / b.width();
    let new_sy = (sb - st) / b.height();
    let new_tx = sl - b.left() * new_sx;
    let new_ty = st - b.top() * new_sy;
    let snapped_tr = Transform::from_row(new_sx, 0.0, 0.0, new_sy, new_tx, new_ty);
    snapped_tr.is_valid().then_some((snapped_tr, dev_w))
}

/// Snap a purely orthogonal (axis-aligned horizontal/vertical) polyline or multi-subpath dashed
/// path into device space so straight connector segments have razor-sharp whole-pixel edges at
/// 1x, 1.25x, 1.5x, and 2x.
/// Returns `None` with zero heap allocations if the path contains any diagonal or curved segment
/// (preserving smooth anti-aliasing).
pub(crate) fn snap_orthogonal_line_in_device(
    path: &Path,
    stroke_width: f32,
    cap: LineCap,
    tr: Transform,
) -> Option<(Path, f32)> {
    use rosoom_core::usvg::tiny_skia_path::PathSegment;
    let (sx, sy) = axis_aligned_scale(tr)?;
    if stroke_width <= 0.0 || stroke_width > 24.0 {
        return None;
    }

    // Zero-allocation pre-check: reject immediately if ANY segment is curved, closed, or diagonal.
    let mut prev: Option<sk::Point> = None;
    let mut seg_count = 0usize;
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                prev = Some(p);
            }
            PathSegment::LineTo(p) => {
                let a = prev?;
                let dx = ((p.x - a.x) * sx).abs();
                let dy = ((p.y - a.y) * sy).abs();
                if dx > 0.05 && dy > 0.05 {
                    return None;
                }
                prev = Some(p);
                seg_count += 1;
            }
            PathSegment::QuadTo(_, _) | PathSegment::CubicTo(_, _, _) | PathSegment::Close => {
                return None;
            }
        }
    }
    if seg_count == 0 {
        return None;
    }

    let dev_w = snap_device_width(stroke_width, sx.min(sy));
    let mut pb = PathBuilder::new();
    let mut sub: Vec<sk::Point> = Vec::with_capacity(8);

    let flush_sub = |sub: &mut Vec<sk::Point>, pb: &mut PathBuilder| {
        if sub.len() < 2 {
            sub.clear();
            return;
        }
        tr.map_points(sub);
        let mut first_horiz = None;
        let mut last_horiz = false;
        // Snapping moves the start of the next segment, so its direction is
        // read from where the bend was.
        let mut from = sub[0];
        for i in 0..sub.len() - 1 {
            let horiz = (sub[i + 1].y - from.y).abs() <= 0.05;
            from = sub[i + 1];
            if first_horiz.is_none() {
                first_horiz = Some(horiz);
            }
            last_horiz = horiz;
            if horiz {
                let y = snap_center(sub[i].y, dev_w);
                sub[i].y = y;
                sub[i + 1].y = y;
            } else {
                let x = snap_center(sub[i].x, dev_w);
                sub[i].x = x;
                sub[i + 1].x = x;
            }
        }
        if cap == LineCap::Butt {
            if first_horiz.unwrap_or(true) {
                sub[0].x = whole(sub[0].x);
            } else {
                sub[0].y = whole(sub[0].y);
            }
            let last = sub.len() - 1;
            if last_horiz {
                sub[last].x = whole(sub[last].x);
            } else {
                sub[last].y = whole(sub[last].y);
            }
        }
        pb.move_to(sub[0].x, sub[0].y);
        for p in &sub[1..] {
            pb.line_to(p.x, p.y);
        }
        sub.clear();
    };

    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                flush_sub(&mut sub, &mut pb);
                sub.push(p);
            }
            PathSegment::LineTo(p) => sub.push(p),
            _ => {}
        }
    }
    flush_sub(&mut sub, &mut pb);
    pb.finish().map(|p| (p, dev_w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bend_in_a_straight_line_keeps_the_whole_line() {
        for (points, tr) in [
            ([(240., 200.), (210., 200.), (185., 200.)], 1.),
            ([(50., 10.), (50., 40.), (50., 90.)], 1.25),
        ] {
            let mut pb = PathBuilder::new();
            pb.move_to(points[0].0, points[0].1);
            for (x, y) in &points[1..] {
                pb.line_to(*x, *y);
            }
            let path = pb.finish().unwrap();
            let tr = Transform::from_scale(tr, tr);
            let (snapped, _) =
                snap_orthogonal_line_in_device(&path, 1.5, LineCap::Butt, tr).unwrap();
            let (was, now) = (path.bounds().transform(tr).unwrap(), snapped.bounds());
            assert!((was.width() - now.width()).abs() <= 1.);
            assert!((was.height() - now.height()).abs() <= 1.);
        }
    }
}
