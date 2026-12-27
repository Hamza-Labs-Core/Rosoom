// SPDX-License-Identifier: MPL-2.0
//! Shared connector & arrowhead vector geometry engine serving screen, PNG, SVG, and PDF.
//!
//! Guarantees:
//! - Smooth single cubic Bezier S-curves and relaxed vertical-to-horizontal curves.
//! - Slim, slightly rounded arrowheads (`5x` line weight long, `4x` wide, sensible min for thin lines).
//! - Tips land cleanly on the outside edge of shape borders via exact `start_inset`/`end_inset`.
//! - Line ends cleanly inside filled heads (zero stub or notch) and at the base of hollow heads.
//! - Head orientation follows the curve's real chord direction where the shaft meets the head.
//! - Arc-length fitted dashes with round caps, even spacing around bends, no colliding half-dashes.
//! - Transparent label gaps cut directly into the vector shaft (works on dotted dark/light canvases).

use crate::{Arrow, Box2, ConnectorCurve, LineCap, LineJoin, Path, PathBuilder, Stroke};
use anyhow::{Result, ensure};
use std::collections::HashMap;

/// Maximum fitted dash sub-paths emitted for a single connector before falling back
/// to a solid line (prevents unbounded allocations on adversarial/huge dashed edges).
pub const MAX_DASH_SUBPATHS: usize = 4096;

/// Compute smooth cubic Bezier control points `[c1, c2]` between `a` and `b`.
/// - Parallel ports (H->H or V->V): smooth cubic S-curve leaving and arriving square (`0.48` tension),
///   never turning vertical halfway.
/// - Perpendicular ports (V->H or H->V): relaxed modern curve (`0.38` tension) rather than a stiff
///   quarter-circle (`0.55`).
pub fn curve_controls(
    a: (f32, f32),
    b: (f32, f32),
    vertical_start: bool,
    vertical_end: bool,
) -> [(f32, f32); 2] {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let t = if vertical_start == vertical_end {
        0.48
    } else {
        0.38
    };
    let c1 = if vertical_start {
        (a.0, a.1 + dy * t)
    } else {
        (a.0 + dx * t, a.1)
    };
    let c2 = if vertical_end {
        (b.0, b.1 - dy * t)
    } else {
        (b.0 - dx * t, b.1)
    };
    [c1, c2]
}

/// Evaluate cubic Bezier `(a, c1, c2, b)` at `t in [0, 1]`.
pub fn eval_cubic(
    a: (f32, f32),
    c1: (f32, f32),
    c2: (f32, f32),
    b: (f32, f32),
    t: f32,
) -> (f32, f32) {
    let u = 1.0 - t;
    let u2 = u * u;
    let t2 = t * t;
    (
        u2 * u * a.0 + 3.0 * u2 * t * c1.0 + 3.0 * u * t2 * c2.0 + t2 * t * b.0,
        u2 * u * a.1 + 3.0 * u2 * t * c1.1 + 3.0 * u * t2 * c2.1 + t2 * t * b.1,
    )
}

/// Exact distance from a shape's geometric border centerline to its outer painted edge
/// along the outward port direction (including miter protrusion at diamond vertices).
pub fn border_inset(
    kind: crate::edit::NodeKind,
    bounds: Box2,
    stroke_width: f32,
    port: crate::edit::Port,
) -> f32 {
    if stroke_width <= 0.0 || kind == crate::edit::NodeKind::TextBox {
        return 0.0;
    }
    let half = stroke_width * 0.5;
    if kind == crate::edit::NodeKind::Diamond {
        let w = bounds.w.max(1.0);
        let h = bounds.h.max(1.0);
        let hyp = w.hypot(h);
        let miter = match port {
            crate::edit::Port::East | crate::edit::Port::West => half * (hyp / h),
            crate::edit::Port::North | crate::edit::Port::South => half * (hyp / w),
            crate::edit::Port::Center | crate::edit::Port::Floating => 0.0,
            crate::edit::Port::Fraction(..) => half,
        };
        return miter.min(half * 4.0);
    }
    if matches!(
        port,
        crate::edit::Port::Center | crate::edit::Port::Floating
    ) {
        0.0
    } else {
        half
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ArrowTip {
    pub tip: (f32, f32),
    /// Unit vector pointing INTO the tip (direction the arrowhead points).
    pub dir: (f32, f32),
    pub kind: Arrow,
    pub filled: bool,
    pub length: f32,
    pub width: f32,
    pub sleek: bool,
    /// The head is at the start of its line. Half heads keep their side.
    pub start: bool,
}

/// Paintable vector geometry emitted by [`build_connector`] and consumed identically
/// by `rosoom-render` (screen, PNG, PDF) and `rosoom-core::write` (SVG).
#[derive(Clone, Debug)]
pub struct BuiltConnector {
    /// Continuous shaft path(s) (or individually fitted arc-length dash sub-paths when dashed).
    pub shaft_paths: Vec<Path>,
    /// Line cap to stroke `shaft_paths` with (`Round` for fitted dashes/sleek lines).
    pub shaft_cap: LineCap,
    /// Line join to stroke `shaft_paths` with.
    pub shaft_join: LineJoin,
    /// Whether `shaft_paths` already encode fitted dashes (so caller must NOT re-dash!).
    pub pre_dashed: bool,
    /// Whether `shaft_paths` contain curved geometry (used to keep curves smooth & un-snapped).
    pub is_curved: bool,
    /// The rings of draw.io's "zero" ends, at the start and at the end, filled
    /// with their `Stroke::paper` below the rest.
    pub head_blanks: [Option<Path>; 2],
    /// Filled arrowhead paths.
    pub head_fills: Vec<Path>,
    /// Stroked (open/hollow/ER) arrowhead paths.
    pub head_strokes: Vec<Path>,
    /// Stroke width for `head_strokes`.
    pub head_stroke_width: f32,
    /// Line join for `head_strokes`: draw.io's heads have sharp corners.
    pub head_stroke_join: LineJoin,
}

/// Compute arrowhead `(length, full_width)` in CSS px.
/// - Rosoom `sleek` defaults: eases smoothly from `6.0 × 4.5` times line width at `1..=2 px`
///   down to `4.0 × 3.2` at `>= 6 px` (min `10.0 × 7.6` for thin lines) so thick lines don't
///   grow huge heads.
/// - Imported draw.io files (explicit `startSize`/`endSize`, or draw.io default `6` when
///   `sleek = false`): preserves draw.io's real marker size.
pub fn head_dimensions(kind: Arrow, explicit: Option<f32>, stroke: &Stroke) -> (f32, f32) {
    let w = stroke.width.clamp(0.5, 64.0);
    let thin = matches!(
        kind,
        Arrow::BlockThin | Arrow::ClassicThin | Arrow::OpenThin | Arrow::DiamondThin
    );
    if let Some(s) = explicit {
        // draw.io marker visual span matches `size + 2*strokeWidth + 2` (~12px for default 6 on 2px line).
        let len = (s.clamp(1.0, 64.0) + 2.0 * w + 2.0).clamp(4.0, 128.0);
        let ratio = if thin { 0.62 } else { 0.90 };
        return (len, len * ratio);
    }
    if stroke.sleek {
        let t = ((w - 2.0) / 4.0).clamp(0.0, 1.0);
        let len_mul = 6.0 - 2.0 * t;
        let wid_mul = 4.5 - 1.3 * t;
        let len = (w * len_mul).max(10.0);
        let wid = if thin {
            (w * wid_mul * 0.72).max(6.0)
        } else {
            (w * wid_mul).max(7.6)
        };
        return (len, wid);
    }
    // Draw.io default `DEFAULT_MARKERSIZE = 6` when no explicit size and no Rosoom style.
    let len = (6.0 + 2.0 * w + 2.0).clamp(6.0, 96.0);
    let ratio = if thin { 0.62 } else { 0.90 };
    (len, len * ratio)
}

/// A head as draw.io draws it, for a line that is not Rosoom's own: how long
/// and how wide it is, and how far back from the end of the line it starts, so
/// that the corner of its border ends there.
///
/// draw.io strokes the border of a filled head too. For the heads of
/// `drawio_paths` Rosoom does the same. The others it only fills, so such a
/// head is larger by that border and starts at the end of the line.
fn drawio_head(kind: Arrow, filled: bool, size: f32, w: f32) -> Option<(f32, f32, f32)> {
    let size = size.clamp(1., 64.);
    let side = size + w;
    match kind {
        // Around the end of the line itself.
        Arrow::Oval => return Some((size, size, -size / 2.)),
        // Their length is the radius.
        Arrow::Circle | Arrow::CirclePlus => return Some((side, 2. * side, w)),
        Arrow::HalfCircle => return Some((side + 1., 2. * (side + 1.), 0.)),
        Arrow::Async | Arrow::DoubleBlock => return Some((side, side, 1.118 * w)),
        Arrow::OpenAsync => return Some((side, side, 0.)),
        Arrow::Box
        | Arrow::Cross
        | Arrow::Dash
        | Arrow::BaseDash
        | Arrow::ErOne
        | Arrow::ErMandOne
        | Arrow::ErMany
        | Arrow::ErOneToMany
        | Arrow::ErZeroToOne
        | Arrow::ErZeroToMany => return Some((side + 1., side + 1., 0.)),
        _ => {}
    }
    // The length, the width and the distance of a hollow head, and how much its
    // border adds at the back and at both sides together.
    let (long, wide, back, behind, beside) = match kind {
        Arrow::Diamond => {
            let corner = std::f32::consts::FRAC_1_SQRT_2;
            (side, side, corner, corner, 2. * corner)
        }
        Arrow::DiamondThin => (side, side * 0.588, 0.9862, 0.9862, 1.042),
        Arrow::Triangle | Arrow::Block | Arrow::Classic | Arrow::Open => {
            (side, side, 1.118, 0.5, 1.618)
        }
        Arrow::BlockThin | Arrow::ClassicThin | Arrow::OpenThin => {
            (side, side * 2. / 3., 1.118, 0.5, 1.08)
        }
        _ => return None,
    };
    let open = matches!(kind, Arrow::Open | Arrow::OpenThin);
    Some(if filled && !open {
        (long + (back + behind) * w, wide + beside * w, 0.)
    } else {
        (long, wide, back * w)
    })
}

/// `drawio_head` for one end of a line, unless Rosoom draws its own head there.
fn drawio_end(stroke: &Stroke, start: bool) -> Option<(f32, f32, f32)> {
    if stroke.sleek || stroke.line_shape == crate::LineShape::FlexArrow {
        return None;
    }
    let (kind, filled, size) = if start {
        (stroke.start_kind, stroke.start_fill, stroke.start_size)
    } else {
        (stroke.end_kind, stroke.end_fill, stroke.end_size)
    };
    drawio_head(
        kind,
        filled,
        size.unwrap_or(6.),
        stroke.width.clamp(0.5, 64.),
    )
}

/// The length and the width of the head at one end of a line.
pub(crate) fn head_size(stroke: &Stroke, start: bool) -> (f32, f32) {
    let (kind, size) = if start {
        (stroke.start_kind, stroke.start_size)
    } else {
        (stroke.end_kind, stroke.end_size)
    };
    if stroke.line_shape == crate::LineShape::FlexArrow {
        return (
            size.unwrap_or(6.) * 3. + stroke.width,
            stroke.body_width() + 20.,
        );
    }
    match drawio_end(stroke, start) {
        // The path of a diamond is 1.3 times as long as its length.
        Some((long, wide, _)) if matches!(kind, Arrow::Diamond | Arrow::DiamondThin) => {
            (long / 1.3, wide)
        }
        Some((long, wide, _)) => (long, wide),
        None => head_dimensions(kind, size, stroke),
    }
}

/// How far back from its end the line itself stops at a head.
fn line_end(stroke: &Stroke, start: bool, length: f32, line: f32) -> f32 {
    let (kind, filled) = if start {
        (stroke.start_kind, stroke.start_fill)
    } else {
        (stroke.end_kind, stroke.end_fill)
    };
    if stroke.line_shape == crate::LineShape::FlexArrow {
        return length;
    }
    let back = drawio_end(stroke, start).map_or(0., |(.., back)| back);
    if back > 0. && matches!(kind, Arrow::Open | Arrow::OpenThin) {
        return back * 2.;
    }
    if !stroke.sleek {
        match kind {
            Arrow::Oval => return length / 2.,
            Arrow::Circle | Arrow::CirclePlus | Arrow::DoubleBlock => return back + 2. * length,
            Arrow::HalfCircle | Arrow::Box | Arrow::Async => return back + length,
            Arrow::ErZeroToOne | Arrow::ErZeroToMany => {
                return 1.5 * length + zero(length, stroke.width);
            }
            Arrow::OpenAsync
            | Arrow::Cross
            | Arrow::Dash
            | Arrow::BaseDash
            | Arrow::ErOne
            | Arrow::ErMandOne
            | Arrow::ErMany
            | Arrow::ErOneToMany => return 0.,
            _ => {}
        }
    }
    back + shaft_trim(kind, filled, length, line)
}

/// The radius of the ring of draw.io's "zero" ends, for a head of this length.
fn zero(length: f32, w: f32) -> f32 {
    ((length - w - 1.) / 2.).max(length * 0.2)
}

/// The ring of a "zero" end: how far its center is from the tip, in lengths of
/// the head, and its radius.
fn zero_ring(tip: &ArrowTip, w: f32) -> Option<(f32, f32)> {
    match tip.kind {
        Arrow::ErZeroToOne | Arrow::ErZeroToMany if !tip.sleek => Some((-1.5, zero(tip.length, w))),
        Arrow::ErZeroToOne => Some((-1.25, tip.length * 0.35)),
        Arrow::ErZeroToMany => Some((-1.32, tip.length * 0.35)),
        _ => None,
    }
}

/// draw.io fills the ring of a "zero" end with white, unless the file turns
/// the filling of that end off.
fn blank(tip: &ArrowTip, w: f32) -> Option<Path> {
    let (u, r) = zero_ring(tip, w).filter(|_| tip.filled)?;
    let along = u * tip.length;
    PathBuilder::from_circle(
        tip.tip.0 + along * tip.dir.0,
        tip.tip.1 + along * tip.dir.1,
        r,
    )
}

/// A line with a ring that `Stroke::paper` fills.
pub fn has_blank(stroke: &Stroke) -> bool {
    let zero = |kind| matches!(kind, Arrow::ErZeroToOne | Arrow::ErZeroToMany);
    (stroke.start_arrow && stroke.start_fill && zero(stroke.start_kind))
        || (stroke.end_arrow && stroke.end_fill && zero(stroke.end_kind))
}

/// The heads that draw.io strokes at its own size, filled or not, as the area
/// to fill and the line to draw. None for the other heads.
fn drawio_paths(tip: &ArrowTip, w: f32) -> Option<(Option<Path>, Option<Path>)> {
    let (cos, sin) = tip.dir;
    let l = tip.length;
    // Along the line and across it, in lengths of the head.
    let at = |(u, v): (f32, f32)| {
        (
            tip.tip.0 + l * (u * cos - v * sin),
            tip.tip.1 + l * (u * sin + v * cos),
        )
    };
    let mut pb = PathBuilder::new();
    let add = |pb: &mut PathBuilder, points: &[(f32, f32)], close: bool| {
        for (i, &p) in points.iter().enumerate() {
            let (x, y) = at(p);
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if close {
            pb.close();
        }
    };
    let circle = |pb: &mut PathBuilder, u: f32, r: f32| {
        let (x, y) = at((u, 0.));
        if let Some(c) = PathBuilder::from_circle(x, y, r) {
            pb.push_path(&c);
        }
    };
    // Half a head is on the same side at both ends of a level line.
    let half = if tip.start { 0.5 } else { -0.5 };
    let many = [(0., -0.5), (-1., 0.), (0., 0.5)];
    let solid = match tip.kind {
        Arrow::Oval => {
            circle(&mut pb, -0.5, l / 2.);
            true
        }
        Arrow::Circle => {
            circle(&mut pb, -1., l);
            true
        }
        Arrow::CirclePlus => {
            circle(&mut pb, -1., l);
            add(&mut pb, &[(0., 0.), (-2., 0.)], false);
            add(&mut pb, &[(-1., -1.), (-1., 1.)], false);
            true
        }
        Arrow::Async => {
            add(&mut pb, &[(0., 0.), (-1., half), (-1., 0.)], true);
            true
        }
        Arrow::DoubleBlock => {
            for u in [0., -1.] {
                add(&mut pb, &[(u, 0.), (u - 1., 0.5), (u - 1., -0.5)], true);
            }
            true
        }
        Arrow::Box => {
            let corners = [(0., 0.5), (0., -0.5), (-1., -0.5), (-1., 0.5)];
            add(&mut pb, &corners, true);
            true
        }
        Arrow::OpenAsync => {
            add(&mut pb, &[(0., 0.), (-1., half)], false);
            false
        }
        Arrow::Cross => {
            add(&mut pb, &[(-0.5, 0.5), (-1.5, -0.5)], false);
            add(&mut pb, &[(-0.5, -0.5), (-1.5, 0.5)], false);
            false
        }
        Arrow::Dash => {
            add(&mut pb, &[(-0.5, 0.5), (-1.5, -0.5)], false);
            false
        }
        Arrow::BaseDash => {
            add(&mut pb, &[(0., 0.5), (0., -0.5)], false);
            false
        }
        Arrow::ErOne => {
            add(&mut pb, &[(-0.5, 0.5), (-0.5, -0.5)], false);
            false
        }
        Arrow::ErMandOne => {
            add(&mut pb, &[(-0.5, 0.5), (-0.5, -0.5)], false);
            add(&mut pb, &[(-1., 0.5), (-1., -0.5)], false);
            false
        }
        Arrow::ErMany => {
            add(&mut pb, &many, false);
            false
        }
        Arrow::ErOneToMany => {
            add(&mut pb, &[(-1., 0.5), (-1., -0.5)], false);
            add(&mut pb, &many, false);
            false
        }
        Arrow::ErZeroToOne | Arrow::ErZeroToMany => {
            let (u, r) = zero_ring(tip, w)?;
            circle(&mut pb, u, r);
            add(&mut pb, &[(r / l + u, 0.), (0., 0.)], false);
            if tip.kind == Arrow::ErZeroToOne {
                add(&mut pb, &[(-0.5, 0.5), (-0.5, -0.5)], false);
            } else {
                add(&mut pb, &many, false);
            }
            false
        }
        _ => return None,
    };
    let path = pb.finish();
    Some((path.clone().filter(|_| solid && tip.filled), path))
}

/// The end of a line, moved back to where its head starts.
fn head_start(stroke: &Stroke, start: bool, tip: (f32, f32), dir: (f32, f32)) -> (f32, f32) {
    let back = drawio_end(stroke, start).map_or(0., |(.., back)| back);
    (tip.0 - dir.0 * back, tip.1 - dir.1 * back)
}

fn head_join(stroke: &Stroke) -> LineJoin {
    if stroke.sleek {
        LineJoin::Round
    } else {
        LineJoin::Miter
    }
}

/// Equivalent normal draw.io `startSize`/`endSize` value for a Rosoom `sleek` arrowhead so
/// opening Rosoom-authored `.drawio` files in draw.io reproduces the same marker length.
pub fn sleek_drawio_marker_size(stroke: &Stroke, kind: Arrow) -> f32 {
    let w = stroke.width.clamp(0.5, 64.0);
    let mut s = stroke.clone();
    s.sleek = true;
    let (len, _) = head_dimensions(kind, None, &s);
    ((len - 2.0 * w - 2.0).max(4.0) * 10.0).round() / 10.0
}

/// Result of unified edge-label placement shared by viewer, editor, screen, PNG, SVG, and PDF.
#[derive(Clone, Copy, Debug)]
pub struct PlacedLabel {
    /// Center point `(x, y)` where the label `TextBox` should be centered.
    pub center: (f32, f32),
    /// Transparent cutout rectangle on the shaft (`Some` when centered on the line,
    /// `None` when placed beside a short link so `>= 60%` of the line stays visible).
    pub gap: Option<Box2>,
    /// Estimated tight text dimensions `(width, height)` in CSS px.
    pub text_size: (f32, f32),
    /// The label covers nearly the whole line, and is on it all the same.
    pub short: bool,
}

/// Estimate tight visual text width & height for single- or multi-line Arabic/English labels.
pub fn estimate_label_size(text: &str, font_size: f32) -> (f32, f32) {
    let fs = font_size.max(6.0);
    let mut max_w = 0.0f32;
    let mut lines = 0usize;
    for line in text.lines() {
        lines += 1;
        let mut lw = 0.0f32;
        for ch in line.chars() {
            let code = ch as u32;
            let adv = if matches!(code, 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06ED) {
                0.0
            } else if matches!(code, 0x0600..=0x06FF | 0x0750..=0x077F | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
            {
                0.42
            } else if ch == ' ' {
                0.28
            } else if matches!(
                ch,
                'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' | 't' | 'f' | 'j' | 'r'
            ) {
                0.32
            } else if matches!(ch, 'W' | 'M' | 'w' | 'm' | '@' | '%') {
                0.76
            } else if ch.is_ascii_uppercase() {
                0.62
            } else {
                0.53
            };
            lw += adv * fs;
        }
        max_w = max_w.max(lw);
    }
    let lines = lines.max(1) as f32;
    (max_w.max(fs * 0.75), lines * fs * 1.15)
}

fn rect_overlap_area(a: Box2, b: Box2) -> f32 {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    if x1 > x0 && y1 > y0 {
        (x1 - x0) * (y1 - y0)
    } else {
        0.0
    }
}

/// Exact analytical Liang-Barsky clip of line segment `a -> b` against axis-aligned box `r`.
/// Returns `Some((t_enter, t_exit))` with `0.0 <= t_enter <= t_exit <= 1.0` if the segment
/// intersects `r`, or `None` otherwise.
pub(crate) fn segment_clip_aabb(a: (f32, f32), b: (f32, f32), r: Box2) -> Option<(f32, f32)> {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;
    let clip = |p: f32, q: f32, t0: &mut f32, t1: &mut f32| -> bool {
        if p.abs() <= 1e-12 {
            return q >= 0.0;
        }
        let u = q / p;
        if p < 0.0 {
            if u > *t1 {
                return false;
            }
            if u > *t0 {
                *t0 = u;
            }
        } else {
            if u < *t0 {
                return false;
            }
            if u < *t1 {
                *t1 = u;
            }
        }
        true
    };
    if !clip(-dx, a.0 - r.x, &mut t0, &mut t1)
        || !clip(dx, (r.x + r.w) - a.0, &mut t0, &mut t1)
        || !clip(-dy, a.1 - r.y, &mut t0, &mut t1)
        || !clip(dy, (r.y + r.h) - a.1, &mut t0, &mut t1)
    {
        return None;
    }
    Some((t0, t1))
}

fn rect_hits_polyline(r: Box2, pts: &[(f32, f32)]) -> bool {
    if pts.len() < 2 {
        return false;
    }
    let expanded = Box2::new(r.x - 1.5, r.y - 1.5, r.w + 3.0, r.h + 3.0);
    pts.windows(2)
        .any(|w| segment_clip_aabb(w[0], w[1], expanded).is_some())
}

fn polyline_aabb(pts: &[(f32, f32)]) -> Option<Box2> {
    if pts.is_empty() {
        return None;
    }
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for &(x, y) in pts {
        if x.is_finite() && y.is_finite() {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    if min_x <= max_x && min_y <= max_y {
        Some(Box2::new(min_x, min_y, max_x - min_x, max_y - min_y))
    } else {
        None
    }
}

/// Borrowed uniform-grid spatial index over node obstacle boxes and connector polylines.
/// Avoids O(N^2) cloning and linear scans during multi-connector label placement.
pub struct SpatialIndex<'a> {
    obstacles: &'a [Box2],
    edges: &'a [&'a [(f32, f32)]],
    edge_aabbs: Vec<Option<Box2>>,
    obs_cells: HashMap<(i32, i32), Vec<usize>>,
    edge_cells: HashMap<(i32, i32), Vec<usize>>,
    /// Obstacles/edges spanning too many cells fall back to a tiny overflow list.
    obs_overflow: Vec<usize>,
    edge_overflow: Vec<usize>,
}

impl<'a> SpatialIndex<'a> {
    const CELL: f32 = 128.0;
    const MAX_CELLS_PER_ITEM: i64 = 64;

    pub fn new(obstacles: &'a [Box2], edges: &'a [&'a [(f32, f32)]]) -> Self {
        let mut obs_cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let mut obs_overflow = Vec::new();
        for (idx, &b) in obstacles.iter().enumerate() {
            Self::insert_box(b, idx, &mut obs_cells, &mut obs_overflow);
        }

        let mut edge_aabbs = Vec::with_capacity(edges.len());
        let mut edge_cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let mut edge_overflow = Vec::new();
        for (idx, pts) in edges.iter().enumerate() {
            let aabb = polyline_aabb(pts);
            if let Some(b) = aabb {
                Self::insert_box(b, idx, &mut edge_cells, &mut edge_overflow);
            }
            edge_aabbs.push(aabb);
        }

        Self {
            obstacles,
            edges,
            edge_aabbs,
            obs_cells,
            edge_cells,
            obs_overflow,
            edge_overflow,
        }
    }

    fn cell_range(b: Box2) -> (i32, i32, i32, i32) {
        let inv = 1.0 / Self::CELL;
        let x0 = ((b.x - 4.0) * inv).floor().clamp(-100_000.0, 100_000.0) as i32;
        let y0 = ((b.y - 4.0) * inv).floor().clamp(-100_000.0, 100_000.0) as i32;
        let x1 = ((b.x + b.w + 4.0) * inv)
            .floor()
            .clamp(-100_000.0, 100_000.0) as i32;
        let y1 = ((b.y + b.h + 4.0) * inv)
            .floor()
            .clamp(-100_000.0, 100_000.0) as i32;
        (x0, y0, x1, y1)
    }

    fn insert_box(
        b: Box2,
        idx: usize,
        cells: &mut HashMap<(i32, i32), Vec<usize>>,
        overflow: &mut Vec<usize>,
    ) {
        if !b.x.is_finite() || !b.y.is_finite() || !b.w.is_finite() || !b.h.is_finite() {
            return;
        }
        let (x0, y0, x1, y1) = Self::cell_range(b);
        let count = i64::from(x1 - x0 + 1) * i64::from(y1 - y0 + 1);
        if count <= 0 || count > Self::MAX_CELLS_PER_ITEM {
            overflow.push(idx);
            return;
        }
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                cells.entry((cx, cy)).or_default().push(idx);
            }
        }
    }

    /// Test nearby obstacles in front-to-back order. The predicate makes
    /// the exact hit test and can stop at the first opaque shape.
    pub(crate) fn covered(&self, query: Box2, index: usize, hit: impl Fn(usize) -> bool) -> bool {
        let (x0, y0, x1, y1) = Self::cell_range(query);
        let near = |ids: &[usize]| {
            ids.iter()
                .rev()
                .take_while(|&&i| i > index)
                .any(|&i| hit(i))
        };
        near(&self.obs_overflow)
            || (y0..=y1).any(|y| {
                (x0..=x1).any(|x| self.obs_cells.get(&(x, y)).is_some_and(|ids| near(ids)))
            })
    }

    /// Collect candidate obstacle and edge indices whose AABB overlaps `query`.
    fn query(
        &self,
        query: Box2,
        skip_edge: Option<usize>,
        obs_out: &mut Vec<usize>,
        edge_out: &mut Vec<usize>,
    ) {
        obs_out.clear();
        edge_out.clear();
        let (x0, y0, x1, y1) = Self::cell_range(query);
        let count = i64::from(x1 - x0 + 1) * i64::from(y1 - y0 + 1);
        if count > 0 && count <= 128 {
            for cy in y0..=y1 {
                for cx in x0..=x1 {
                    if let Some(list) = self.obs_cells.get(&(cx, cy)) {
                        for &i in list {
                            if rect_overlap_area(query, self.obstacles[i]) > 0.0
                                && !obs_out.contains(&i)
                            {
                                obs_out.push(i);
                            }
                        }
                    }
                    if let Some(list) = self.edge_cells.get(&(cx, cy)) {
                        for &i in list {
                            if Some(i) == skip_edge {
                                continue;
                            }
                            if let Some(eb) = self.edge_aabbs[i]
                                && rect_overlap_area(
                                    query,
                                    Box2::new(eb.x - 4.0, eb.y - 4.0, eb.w + 8.0, eb.h + 8.0),
                                ) > 0.0
                                && !edge_out.contains(&i)
                            {
                                edge_out.push(i);
                            }
                        }
                    }
                }
            }
        }
        for &i in &self.obs_overflow {
            if rect_overlap_area(query, self.obstacles[i]) > 0.0 && !obs_out.contains(&i) {
                obs_out.push(i);
            }
        }
        for &i in &self.edge_overflow {
            if Some(i) == skip_edge {
                continue;
            }
            if let Some(eb) = self.edge_aabbs[i]
                && rect_overlap_area(
                    query,
                    Box2::new(eb.x - 4.0, eb.y - 4.0, eb.w + 8.0, eb.h + 8.0),
                ) > 0.0
                && !edge_out.contains(&i)
            {
                edge_out.push(i);
            }
        }
    }
}

/// Shared endpoint descriptor for a single connector side attached to a node port.
#[derive(Clone, Copy, Debug)]
pub struct PortAttachment {
    pub node_id: u64,
    pub is_diamond: bool,
    pub bounds: Box2,
    pub rotation_deg: f32,
    pub stroke_width: f32,
    pub port: crate::edit::Port,
    pub anchor: (f32, f32),
}

/// Per-edge input for [`resolve_shared_endpoints`], shared identically by both
/// `drawio.rs` (viewer) and `edit.rs` (editor/SVG/PNG/PDF).
#[derive(Clone, Debug)]
pub struct MultiEdgeInput {
    pub from: Option<PortAttachment>,
    pub to: Option<PortAttachment>,
    pub from_point: Option<(f32, f32)>,
    pub to_point: Option<(f32, f32)>,
    pub stroke: Stroke,
    /// Only visible Rosoom-authored (`sleek`) edges participate in multi-port
    /// spreading and diamond-tip trunk merging.
    pub sleek: bool,
}

/// Shared geometry, stroke and index of the representative edge.
pub type SharedTrunk = (Vec<(f32, f32)>, Stroke, usize);

/// Output of [`resolve_shared_endpoints`]: per-edge endpoint overrides `(point, inset, suppress_arrow)`
/// plus any merged solid diamond-tip trunks.
pub struct MultiEdgeResolution {
    pub start_overrides: HashMap<usize, ((f32, f32), f32, bool)>,
    pub end_overrides: HashMap<usize, ((f32, f32), f32, bool)>,
    pub trunks: Vec<SharedTrunk>,
}

fn port_basis(port: crate::edit::Port, rot_deg: f32) -> ((f32, f32), (f32, f32)) {
    let (nx, ny) = match port {
        crate::edit::Port::East => (1.0f32, 0.0f32),
        crate::edit::Port::West => (-1.0, 0.0),
        crate::edit::Port::South => (0.0, 1.0),
        crate::edit::Port::North => (0.0, -1.0),
        crate::edit::Port::Center
        | crate::edit::Port::Floating
        | crate::edit::Port::Fraction(..) => (1.0, 0.0),
    };
    let (s, c) = rot_deg.to_radians().sin_cos();
    let rn = (nx * c - ny * s, nx * s + ny * c);
    let rt = (-rn.1, rn.0);
    (rn, rt)
}

/// Resolve multi-edge port spreading (boxes) and single solid trunk + single arrowhead merging
/// (diamond vertices) identically for BOTH viewer (`drawio.rs`) and editor (`edit.rs`).
/// Invisible connectors (`stroke.width <= 0` or zero alpha) never participate in merges or spreads.
pub fn resolve_shared_endpoints(edges: &[MultiEdgeInput]) -> MultiEdgeResolution {
    let mut leave_groups: HashMap<(u64, crate::edit::Port), Vec<usize>> = HashMap::new();
    let mut arrive_groups: HashMap<(u64, crate::edit::Port), Vec<usize>> = HashMap::new();

    for (ei, edge) in edges.iter().enumerate() {
        // Invisible connectors and imported draw.io edges never enter merge/spread groups.
        if !edge.sleek || edge.stroke.width <= 0.0 || edge.stroke.color[3] == 0 {
            continue;
        }
        if let Some(att) = edge.from
            && !matches!(
                att.port,
                crate::edit::Port::Center
                    | crate::edit::Port::Floating
                    | crate::edit::Port::Fraction(..)
            )
        {
            leave_groups
                .entry((att.node_id, att.port))
                .or_default()
                .push(ei);
        }
        if let Some(att) = edge.to
            && !matches!(
                att.port,
                crate::edit::Port::Center
                    | crate::edit::Port::Floating
                    | crate::edit::Port::Fraction(..)
            )
        {
            arrive_groups
                .entry((att.node_id, att.port))
                .or_default()
                .push(ei);
        }
    }

    let mut start_overrides = HashMap::new();
    let mut end_overrides = HashMap::new();
    let mut trunks = Vec::new();

    for (is_start, groups) in [(true, &leave_groups), (false, &arrive_groups)] {
        for edge_indices in groups.values() {
            if edge_indices.len() < 2 {
                continue;
            }
            let first = &edges[edge_indices[0]];
            let Some(att) = (if is_start { first.from } else { first.to }) else {
                continue;
            };
            let kind = if att.is_diamond {
                crate::edit::NodeKind::Diamond
            } else {
                crate::edit::NodeKind::Rectangle
            };
            let (norm, tang) = port_basis(att.port, att.rotation_deg);
            let inset = border_inset(kind, att.bounds, att.stroke_width, att.port);

            if att.is_diamond {
                // Representative stroke comes from the first visible edge in the group.
                let mut trunk_stroke = first.stroke.clone();
                trunk_stroke.dash.clear();
                trunk_stroke.sleek = true;
                trunk_stroke.curve = ConnectorCurve::Straight;
                trunk_stroke.label_gap = None;
                trunk_stroke.start_inset = 0.0;
                trunk_stroke.end_inset = 0.0;
                trunk_stroke.start_space = 0.0;
                trunk_stroke.end_space = 0.0;

                let tip = (att.anchor.0 + norm.0 * inset, att.anchor.1 + norm.1 * inset);
                let has_arrow = if is_start {
                    edge_indices.iter().any(|&i| edges[i].stroke.start_arrow)
                } else {
                    edge_indices.iter().any(|&i| edges[i].stroke.end_arrow)
                };
                let (head_len, _) = head_dimensions(
                    if is_start {
                        trunk_stroke.start_kind
                    } else {
                        trunk_stroke.end_kind
                    },
                    None,
                    &trunk_stroke,
                );
                let trunk_len = if has_arrow { head_len + 10.0 } else { 12.0 };
                let junction = (tip.0 + norm.0 * trunk_len, tip.1 + norm.1 * trunk_len);

                if is_start {
                    trunk_stroke.start_arrow = has_arrow;
                    trunk_stroke.end_arrow = false;
                    trunks.push((vec![tip, junction], trunk_stroke, edge_indices[0]));
                    for &ei in edge_indices {
                        start_overrides.insert(ei, (junction, 0.0, true));
                    }
                } else {
                    trunk_stroke.start_arrow = false;
                    trunk_stroke.end_arrow = has_arrow;
                    trunks.push((vec![junction, tip], trunk_stroke, edge_indices[0]));
                    for &ei in edge_indices {
                        end_overrides.insert(ei, (junction, 0.0, true));
                    }
                }
            } else {
                let mut ordered: Vec<(usize, f32)> = edge_indices
                    .iter()
                    .map(|&ei| {
                        let e = &edges[ei];
                        let other = if is_start {
                            e.to.map(|a| a.anchor).or(e.to_point).unwrap_or((0.0, 0.0))
                        } else {
                            e.from
                                .map(|a| a.anchor)
                                .or(e.from_point)
                                .unwrap_or((0.0, 0.0))
                        };
                        let vx = other.0 - att.anchor.0;
                        let vy = other.1 - att.anchor.1;
                        let dn = vx * norm.0 + vy * norm.1;
                        let dt = vx * tang.0 + vy * tang.1;
                        (ei, dt.atan2(dn.max(1.0)))
                    })
                    .collect();
                ordered.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

                let side_len = if att.port.is_vertical() {
                    att.bounds.w
                } else {
                    att.bounds.h
                };
                let k = ordered.len();
                let max_span = (side_len * 0.48).max(12.0);
                let step = (max_span / (k - 1) as f32).min(24.0);
                for (rank, &(ei, _)) in ordered.iter().enumerate() {
                    let off = (rank as f32 - (k as f32 - 1.0) * 0.5) * step;
                    let pt = (att.anchor.0 + tang.0 * off, att.anchor.1 + tang.1 * off);
                    if is_start {
                        start_overrides.insert(ei, (pt, inset, false));
                    } else {
                        end_overrides.insert(ei, (pt, inset, false));
                    }
                }
            }
        }
    }

    MultiEdgeResolution {
        start_overrides,
        end_overrides,
        trunks,
    }
}

/// Place an edge label using the single shared rule for viewer, editor, screen, PNG, SVG, and PDF:
/// - Imported draw.io files (`!stroke.sleek`): exact draw.io centered midpoint (`total * 0.5`).
/// - Rosoom-authored (`stroke.sleek`): tight transparent gap (~4 px between text and line end)
///   when >= 62% of the visible shaft remains AND the label is clear of boxes and other connectors;
///   otherwise slides along the line or moves beside the line (trying both sides), picking the
///   closest collision-free spot (or least overlap if every candidate collides).
pub fn place_edge_label(
    points: &[(f32, f32)],
    stroke: &Stroke,
    text: &str,
    font_size: f32,
    obstacles: &[Box2],
    other_edges: &[Vec<(f32, f32)>],
) -> PlacedLabel {
    if !stroke.sleek || (obstacles.is_empty() && other_edges.is_empty()) {
        return place_edge_label_indexed(points, stroke, text, font_size, None, None);
    }
    let edge_refs: Vec<&[(f32, f32)]> = other_edges.iter().map(Vec::as_slice).collect();
    let idx = SpatialIndex::new(obstacles, &edge_refs);
    place_edge_label_indexed(points, stroke, text, font_size, Some(&idx), None)
}

/// Fast borrowed variant of [`place_edge_label`] backed by a reusable [`SpatialIndex`].
pub fn place_edge_label_indexed(
    points: &[(f32, f32)],
    stroke: &Stroke,
    text: &str,
    font_size: f32,
    spatial: Option<&SpatialIndex<'_>>,
    self_edge_idx: Option<usize>,
) -> PlacedLabel {
    let (tw, th) = estimate_label_size(text, font_size);
    if points.len() < 2 {
        let p = points.first().copied().unwrap_or((0.0, 0.0));
        return PlacedLabel {
            center: p,
            gap: None,
            text_size: (tw, th),
            short: false,
        };
    }
    let arc = flatten_connector(points, stroke.curve, 1);
    let total = arc.total_len();
    if total <= 1e-3 {
        return PlacedLabel {
            center: points[0],
            gap: None,
            text_size: (tw, th),
            short: false,
        };
    }

    let s_inset = (stroke.start_inset + stroke.start_space).clamp(0.0, total * 0.25);
    let e_inset = (stroke.end_inset + stroke.end_space).clamp(0.0, total * 0.25);
    let usable = (total - s_inset - e_inset).max(0.5);
    let vis_trim_s = if stroke.start_arrow {
        head_size(stroke, true).0
    } else {
        0.0
    };
    let vis_trim_e = if stroke.end_arrow {
        head_size(stroke, false).0
    } else {
        0.0
    };
    let vis_combined = vis_trim_s + vis_trim_e;
    let vis_scale = if vis_combined > usable * 0.85 {
        (usable * 0.85) / vis_combined.max(1e-4)
    } else {
        1.0
    };
    let shaft_s0 = s_inset + vis_trim_s * vis_scale;
    let shaft_s1 = (total - e_inset - vis_trim_e * vis_scale).max(shaft_s0);
    let shaft_len = (shaft_s1 - shaft_s0).max(0.0);

    let mid_s = if stroke.sleek {
        (shaft_s0 + shaft_s1) * 0.5
    } else {
        total * 0.5
    };
    let mid = arc.sample_at(mid_s);

    // 4 px visual clearance for Rosoom-authored sleek edges; tight ~1 px pill clearance
    // matching draw.io's `labelBackgroundColor` for imported draw.io files.
    let cap_comp = if stroke.sleek {
        stroke.width * 0.5
    } else {
        0.0
    };
    let pad = if stroke.sleek { 4.0 } else { 1.0 } + cap_comp;
    let make_gap = |c: (f32, f32)| {
        Box2::new(
            c.0 - (tw * 0.5 + pad),
            c.1 - (th * 0.5 + pad),
            tw + pad * 2.0,
            th + pad * 2.0,
        )
    };
    let gap_box = make_gap(mid);

    let intervals = subtract_label_gap(&arc, shaft_s0, shaft_s1, Some(gap_box));
    let visible_len: f32 = intervals.iter().map(|&(a, b)| (b - a).max(0.0)).sum();

    // Imported draw.io files keep draw.io's exact centered label placement at total * 0.5.
    if !stroke.sleek {
        return PlacedLabel {
            center: mid,
            gap: (stroke.width > 0.0 && shaft_len > 1.0).then_some(gap_box),
            text_size: (tw, th),
            short: visible_len < shaft_len * 0.20,
        };
    }

    // Gather nearby obstacles & other edges once around a generous search region around this connector.
    let mut cand_obs = Vec::new();
    let mut cand_edges = Vec::new();
    if let Some(sp) = spatial {
        let search_pad = tw.max(th) * 2.0 + 48.0;
        let query = if let Some(ab) = polyline_aabb(&arc.pts) {
            Box2::new(
                ab.x - search_pad,
                ab.y - search_pad,
                ab.w + search_pad * 2.0,
                ab.h + search_pad * 2.0,
            )
        } else {
            Box2::new(
                mid.0 - search_pad,
                mid.1 - search_pad,
                search_pad * 2.0,
                search_pad * 2.0,
            )
        };
        sp.query(query, self_edge_idx, &mut cand_obs, &mut cand_edges);
    }

    let collision_cost = |cand: (f32, f32)| -> f32 {
        let Some(sp) = spatial else {
            return 0.0;
        };
        let lbox = Box2::new(
            cand.0 - tw * 0.5 - 2.0,
            cand.1 - th * 0.5 - 2.0,
            tw + 4.0,
            th + 4.0,
        );
        let mut cost = 0.0f32;
        for &oi in &cand_obs {
            let area = rect_overlap_area(lbox, sp.obstacles[oi]);
            if area > 0.0 {
                cost += 100_000.0 + area * 20.0;
            }
        }
        for &ei in &cand_edges {
            if rect_hits_polyline(lbox, sp.edges[ei]) {
                cost += 50_000.0;
            }
        }
        cost
    };

    let allow_on_line = stroke.width > 0.0 && shaft_len > 1.0 && visible_len >= shaft_len * 0.62;

    // Fast path: centered on line with >= 62% visible shaft and ZERO collision -> keep centered!
    let mid_col = collision_cost(mid);
    if allow_on_line && mid_col == 0.0 {
        return PlacedLabel {
            center: mid,
            gap: Some(gap_box),
            text_size: (tw, th),
            short: false,
        };
    }

    let mut best_center = mid;
    let mut best_gap = allow_on_line.then_some(gap_box);
    let mut best_cost = if allow_on_line {
        mid_col
    } else {
        f32::INFINITY
    };

    // 1. If on-line gap is allowed, try sliding along the shaft to clear crossing lines / boxes.
    if allow_on_line {
        let margin = (tw.max(th) * 0.5 + pad + 4.0).min(shaft_len * 0.42);
        let lo = (shaft_s0 + margin).min(mid_s);
        let hi = (shaft_s1 - margin).max(mid_s);
        for frac in [-0.14f32, 0.14, -0.26, 0.26, -0.36, 0.36] {
            let s = (mid_s + shaft_len * frac).clamp(lo, hi);
            let cand = arc.sample_at(s);
            let gb = make_gap(cand);
            let ints = subtract_label_gap(&arc, shaft_s0, shaft_s1, Some(gb));
            let vis: f32 = ints.iter().map(|&(a, b)| (b - a).max(0.0)).sum();
            if vis < shaft_len * 0.60 {
                continue;
            }
            let dist = (cand.0 - mid.0).hypot(cand.1 - mid.1);
            let cost = collision_cost(cand) + dist * 0.35;
            if cost < best_cost {
                best_cost = cost;
                best_center = cand;
                best_gap = Some(gb);
            }
        }
        // Also try exact pixel-offset slides along the shaft if a crossing is right at mid.
        for px in [-(tw * 0.5 + 10.0), tw * 0.5 + 10.0, -(tw + 14.0), tw + 14.0] {
            let s = (mid_s + px).clamp(lo, hi);
            let cand = arc.sample_at(s);
            let gb = make_gap(cand);
            let ints = subtract_label_gap(&arc, shaft_s0, shaft_s1, Some(gb));
            let vis: f32 = ints.iter().map(|&(a, b)| (b - a).max(0.0)).sum();
            if vis < shaft_len * 0.60 {
                continue;
            }
            let dist = (cand.0 - mid.0).hypot(cand.1 - mid.1);
            let cost = collision_cost(cand) + dist * 0.35;
            if cost < best_cost {
                best_cost = cost;
                best_center = cand;
                best_gap = Some(gb);
            }
        }
    }

    // 2. Try beside-line placements on BOTH sides, multiple offsets, and sliding along tangent.
    let delta = (shaft_len * 0.12).clamp(2.0, 12.0);
    let p_before = arc.sample_at((mid_s - delta).max(0.0));
    let p_after = arc.sample_at((mid_s + delta).min(total));
    let tdx = p_after.0 - p_before.0;
    let tdy = p_after.1 - p_before.1;
    let tlen = tdx.hypot(tdy).max(1e-4);
    let (tx, ty) = (tdx / tlen, tdy / tlen);
    let (nx, ny) = (-ty, tx);

    let proj_half = 0.5 * (tw * nx.abs() + th * ny.abs());
    let base_off = proj_half + stroke.width * 0.5 + 5.0;

    // Candidate tangent bases: points along the shaft PLUS pixel shifts past short links.
    let mut bases: Vec<(f32, f32)> = Vec::with_capacity(11);
    for s_shift in [0.0f32, -0.18, 0.18, -0.35, 0.35] {
        bases.push(arc.sample_at((mid_s + shaft_len * s_shift).clamp(shaft_s0, shaft_s1)));
    }
    for px in [-(tw * 0.5 + 10.0), tw * 0.5 + 10.0, -(tw + 14.0), tw + 14.0] {
        bases.push((mid.0 + tx * px, mid.1 + ty * px));
    }

    let beside_bias = if allow_on_line { 25.0 } else { 0.0 };
    for &base_pt in &bases {
        for side in [1.0f32, -1.0f32] {
            for mult in [1.0f32, 1.45f32, 2.0f32] {
                let off = base_off * mult * side;
                let cand = (base_pt.0 + nx * off, base_pt.1 + ny * off);
                let dist = (cand.0 - mid.0).hypot(cand.1 - mid.1);
                let mut cost =
                    beside_bias + collision_cost(cand) + dist * 0.4 + (mult - 1.0) * 30.0;
                if cand.1 > base_pt.1 {
                    cost += 1.0;
                }
                if rect_hits_polyline(
                    Box2::new(cand.0 - tw * 0.5, cand.1 - th * 0.5, tw, th),
                    &arc.pts,
                ) {
                    cost += 5_000.0;
                }
                if cost < best_cost {
                    best_cost = cost;
                    best_center = cand;
                    best_gap = None;
                }
            }
        }
    }

    PlacedLabel {
        center: best_center,
        gap: best_gap,
        text_size: (tw, th),
        short: false,
    }
}

/// How far back from the tip the shaft ends:
/// - Filled heads: `0.62 * length` so the line ends cleanly *inside* the solid head (zero stub/notch).
/// - Hollow heads: exact base distance so the line stops cleanly at the outer edge (never pokes inside).
/// - Open V-heads: small tuck `0.55 * w` so the round cap nests invisibly in the apex.
pub fn shaft_trim(kind: Arrow, filled: bool, length: f32, width: f32) -> f32 {
    match kind {
        Arrow::Triangle | Arrow::Block | Arrow::BlockThin => {
            if filled {
                length * 0.62
            } else {
                length
            }
        }
        Arrow::Classic | Arrow::ClassicThin | Arrow::Stealth => {
            if filled {
                length * 0.58
            } else {
                length * 0.80
            }
        }
        Arrow::DoubleBlock => {
            if filled {
                length * 1.55
            } else {
                length * 1.90
            }
        }
        Arrow::Diamond | Arrow::DiamondThin => {
            if filled {
                length * 0.75
            } else {
                length * 1.30
            }
        }
        Arrow::Circle | Arrow::CirclePlus => {
            let across = 2. * ring(length, width);
            if filled { across * 0.5 } else { across }
        }
        Arrow::Oval | Arrow::Box => {
            if filled {
                length * 0.50
            } else {
                length
            }
        }
        Arrow::Async => {
            if filled {
                length * 0.65
            } else {
                length
            }
        }
        Arrow::Open | Arrow::OpenThin | Arrow::OpenAsync => (width * 0.60).min(length * 0.30),
        Arrow::HalfCircle => ring(length, width) + 1.,
        Arrow::ErZeroToOne => length * 1.60,
        Arrow::ErZeroToMany => length * 1.70,
        Arrow::ErMany | Arrow::ErOneToMany => length * 0.95,
        Arrow::ErOne | Arrow::ErMandOne | Arrow::Cross | Arrow::Dash | Arrow::BaseDash => 0.0,
    }
}

/// The radius of draw.io's round markers for a head of this length: their size
/// and the width of the line.
fn ring(length: f32, width: f32) -> f32 {
    (length - width - 2.).max(length * 0.5)
}

/// Dense arc-length parameterized polyline representation of any connector curve.
struct ArcCurve {
    pts: Vec<(f32, f32)>,
    cum: Vec<f32>,
    ts: Vec<f32>,
}

impl ArcCurve {
    fn from_points_with_t(raw: Vec<(f32, f32)>, raw_t: Vec<f32>) -> Self {
        let mut pts: Vec<(f32, f32)> = Vec::with_capacity(raw.len());
        let mut cum: Vec<f32> = Vec::with_capacity(raw.len());
        let mut ts: Vec<f32> = Vec::with_capacity(raw.len());
        let mut acc = 0.0f32;
        for (i, p) in raw.into_iter().enumerate() {
            let t = raw_t.get(i).copied().unwrap_or(0.0);
            if let Some(&prev) = pts.last() {
                let d = (p.0 - prev.0).hypot(p.1 - prev.1);
                if d <= 1e-4 {
                    continue;
                }
                acc += d;
            }
            pts.push(p);
            cum.push(acc);
            ts.push(t);
        }
        Self { pts, cum, ts }
    }

    fn from_points(raw: Vec<(f32, f32)>) -> Self {
        let n = raw.len().saturating_sub(1).max(1) as f32;
        let raw_t = (0..raw.len()).map(|i| i as f32 / n).collect();
        Self::from_points_with_t(raw, raw_t)
    }

    fn total_len(&self) -> f32 {
        self.cum.last().copied().unwrap_or(0.0)
    }

    fn t_at(&self, s: f32) -> f32 {
        if self.ts.len() <= 1 || s <= 0.0 {
            return 0.0;
        }
        let total = self.total_len();
        if s >= total {
            return 1.0;
        }
        let idx = self.cum.partition_point(|&v| v < s).saturating_sub(1);
        let s0 = self.cum[idx];
        let s1 = self.cum[idx + 1];
        let frac = ((s - s0) / (s1 - s0).max(1e-6)).clamp(0.0, 1.0);
        self.ts[idx] + (self.ts[idx + 1] - self.ts[idx]) * frac
    }

    fn sample_at(&self, s: f32) -> (f32, f32) {
        if self.pts.is_empty() {
            return (0.0, 0.0);
        }
        if self.pts.len() == 1 || s <= 0.0 {
            return self.pts[0];
        }
        let total = self.total_len();
        if s >= total {
            return *self.pts.last().unwrap();
        }
        let idx = self.cum.partition_point(|&v| v < s).saturating_sub(1);
        let s0 = self.cum[idx];
        let s1 = self.cum[idx + 1];
        let frac = ((s - s0) / (s1 - s0).max(1e-6)).clamp(0.0, 1.0);
        let a = self.pts[idx];
        let b = self.pts[idx + 1];
        (a.0 + (b.0 - a.0) * frac, a.1 + (b.1 - a.1) * frac)
    }

    /// The arc length of the place on the curve that is nearest to `p`.
    fn nearest(&self, p: (f32, f32)) -> f32 {
        let mut best = (f32::INFINITY, 0.);
        for (w, s) in self.pts.windows(2).zip(&self.cum) {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let len = dx.hypot(dy).max(1e-6);
            let t = (((p.0 - w[0].0) * dx + (p.1 - w[0].1) * dy) / len).clamp(0., len);
            let gap = (p.0 - w[0].0 - dx * t / len).hypot(p.1 - w[0].1 - dy * t / len);
            if gap < best.0 {
                best = (gap, s + t);
            }
        }
        best.1
    }

    /// How far the line goes on in about the same direction from the place `at`,
    /// forwards or `back`. No more than `far`.
    fn straight(&self, at: f32, far: f32, back: bool) -> f32 {
        let last = self.pts.len() - 1;
        let mut i = self.cum.partition_point(|&v| v < at).clamp(1, last);
        let way = |i: usize| {
            let (a, b) = (self.pts[i - 1], self.pts[i]);
            let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-6);
            ((b.0 - a.0) / len, (b.1 - a.1) / len)
        };
        let first = way(i);
        loop {
            // The end of this step, and then the next one.
            let gone = if back {
                at - self.cum[i - 1]
            } else {
                self.cum[i] - at
            };
            if gone >= far || (back && i == 1) || (!back && i == last) {
                return far;
            }
            i = if back { i - 1 } else { i + 1 };
            let next = way(i);
            // About 8 degrees.
            if first.0 * next.0 + first.1 * next.1 < 0.99 {
                return gone.max(0.);
            }
        }
    }

    /// Append the sub-polyline spanning arc length `[s0, s1]` directly into `pb` with zero
    /// intermediate heap allocations.
    fn push_slice(&self, s0: f32, s1: f32, pb: &mut PathBuilder) {
        let total = self.total_len();
        let a = s0.clamp(0.0, total);
        let b = s1.clamp(0.0, total);
        if b <= a + 1e-4 || self.pts.len() < 2 {
            return;
        }
        let start = self.sample_at(a);
        pb.move_to(start.0, start.1);
        let idx0 = self.cum.partition_point(|&v| v <= a + 1e-3).max(1);
        for (&pt, &cs) in self.pts[idx0..].iter().zip(&self.cum[idx0..]) {
            if cs >= b - 1e-3 {
                break;
            }
            pb.line_to(pt.0, pt.1);
        }
        let end = self.sample_at(b);
        pb.line_to(end.0, end.1);
    }

    /// Return merged arc-length intervals inside `[s0, s1]` where the curve intersects `clip`.
    fn visible_intervals(&self, s0: f32, s1: f32, clip: Box2) -> Vec<(f32, f32)> {
        if self.pts.len() < 2 || s1 <= s0 + 1e-4 {
            return Vec::new();
        }
        let mut out: Vec<(f32, f32)> = Vec::new();
        for i in 0..self.pts.len() - 1 {
            let cs0 = self.cum[i];
            let cs1 = self.cum[i + 1];
            if cs1 < s0 || cs0 > s1 || cs1 <= cs0 + 1e-6 {
                continue;
            }
            if let Some((t0, t1)) = segment_clip_aabb(self.pts[i], self.pts[i + 1], clip) {
                let seg_len = cs1 - cs0;
                let a = (cs0 + t0 * seg_len).max(s0);
                let b = (cs0 + t1 * seg_len).min(s1);
                if b >= a {
                    if let Some(last) = out.last_mut()
                        && a <= last.1 + 1e-2
                    {
                        last.1 = last.1.max(b);
                    } else {
                        out.push((a, b));
                    }
                }
            }
        }
        out
    }
}

/// The line as it is drawn, with curves and rounded corners as short segments.
pub fn drawn_points(points: &[(f32, f32)], curve: ConnectorCurve) -> Vec<(f32, f32)> {
    flatten_connector(points, curve, 1).pts
}

/// `detail` is how many times the usual number of steps a curve gets.
fn flatten_connector(points: &[(f32, f32)], curve: ConnectorCurve, detail: usize) -> ArcCurve {
    match curve {
        ConnectorCurve::SmoothCubic if points.len() == 4 => {
            let (p0, p1, p2, p3) = (points[0], points[1], points[2], points[3]);
            let chord = (p3.0 - p0.0).hypot(p3.1 - p0.1)
                + (p1.0 - p0.0).hypot(p1.1 - p0.1)
                + (p2.0 - p1.0).hypot(p2.1 - p1.1)
                + (p3.0 - p2.0).hypot(p3.1 - p2.1);
            let steps = ((chord * 0.5).ceil() as usize).clamp(32, 256) * detail;
            let mut pts = Vec::with_capacity(steps + 1);
            let mut ts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                pts.push(eval_cubic(p0, p1, p2, p3, t));
                ts.push(t);
            }
            ArcCurve::from_points_with_t(pts, ts)
        }
        ConnectorCurve::Curved if points.len() >= 3 => {
            let mut pts = vec![points[0]];
            let eval_quad =
                |a: (f32, f32), c: (f32, f32), b: (f32, f32), out: &mut Vec<(f32, f32)>| {
                    let len = (c.0 - a.0).hypot(c.1 - a.1) + (b.0 - c.0).hypot(b.1 - c.1);
                    let steps = ((len * 0.5).ceil() as usize).clamp(12, 96) * detail;
                    for j in 1..=steps {
                        let t = j as f32 / steps as f32;
                        let u = 1.0 - t;
                        out.push((
                            u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0,
                            u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1,
                        ));
                    }
                };
            if points.len() == 3 {
                eval_quad(points[0], points[1], points[2], &mut pts);
            } else {
                let mut cur = points[0];
                for i in 1..points.len() - 2 {
                    let c = points[i];
                    let next = points[i + 1];
                    let mid = ((c.0 + next.0) * 0.5, (c.1 + next.1) * 0.5);
                    eval_quad(cur, c, mid, &mut pts);
                    cur = mid;
                }
                let n = points.len();
                eval_quad(cur, points[n - 2], points[n - 1], &mut pts);
            }
            ArcCurve::from_points(pts)
        }
        ConnectorCurve::Rounded { radius } if points.len() >= 3 && radius > 0.25 => {
            let mut pts = vec![points[0]];
            let n = points.len();
            for i in 1..n - 1 {
                let prev = points[i - 1];
                let curr = points[i];
                let next = points[i + 1];
                let l1 = (curr.0 - prev.0).hypot(curr.1 - prev.1);
                let l2 = (next.0 - curr.0).hypot(next.1 - curr.1);
                let d = radius.min(l1 * 0.45).min(l2 * 0.45);
                if d > 0.25 && l1 > 1e-3 && l2 > 1e-3 {
                    let before = (
                        curr.0 - (curr.0 - prev.0) / l1 * d,
                        curr.1 - (curr.1 - prev.1) / l1 * d,
                    );
                    let after = (
                        curr.0 + (next.0 - curr.0) / l2 * d,
                        curr.1 + (next.1 - curr.1) / l2 * d,
                    );
                    pts.push(before);
                    let steps = ((d * 1.2).ceil() as usize).clamp(8, 24) * detail;
                    for j in 1..=steps {
                        let t = j as f32 / steps as f32;
                        let u = 1.0 - t;
                        pts.push((
                            u * u * before.0 + 2.0 * u * t * curr.0 + t * t * after.0,
                            u * u * before.1 + 2.0 * u * t * curr.1 + t * t * after.1,
                        ));
                    }
                } else {
                    pts.push(curr);
                }
            }
            pts.push(points[n - 1]);
            ArcCurve::from_points(pts)
        }
        _ => ArcCurve::from_points(points.to_vec()),
    }
}

/// Build an exact native cubic Bezier sub-path for `[t0, t1]` via De Casteljau subdivision.
fn cubic_subpath(
    mut p0: (f32, f32),
    mut p1: (f32, f32),
    mut p2: (f32, f32),
    mut p3: (f32, f32),
    t0: f32,
    t1: f32,
) -> Option<Path> {
    let lerp =
        |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    let split_right = |a, b, c, d, t| {
        let ab = lerp(a, b, t);
        let bc = lerp(b, c, t);
        let cd = lerp(c, d, t);
        let abc = lerp(ab, bc, t);
        let bcd = lerp(bc, cd, t);
        let abcd = lerp(abc, bcd, t);
        (abcd, bcd, cd, d)
    };
    let split_left = |a, b, c, d, t| {
        let ab = lerp(a, b, t);
        let bc = lerp(b, c, t);
        let cd = lerp(c, d, t);
        let abc = lerp(ab, bc, t);
        let bcd = lerp(bc, cd, t);
        let abcd = lerp(abc, bcd, t);
        (a, ab, abc, abcd)
    };
    if t0 > 1e-4 {
        (p0, p1, p2, p3) = split_right(p0, p1, p2, p3, t0);
    }
    let rem = ((t1 - t0) / (1.0 - t0).max(1e-4)).clamp(0.01, 1.0);
    if rem < 1.0 - 1e-4 {
        (p0, p1, p2, p3) = split_left(p0, p1, p2, p3, rem);
    }
    let mut pb = PathBuilder::new();
    pb.move_to(p0.0, p0.1);
    pb.cubic_to(p1.0, p1.1, p2.0, p2.1, p3.0, p3.1);
    pb.finish()
}

/// Remove the arc-length interval where `arc` passes through `gap_box`, returning 0..=2 visible
/// `[start_s, end_s]` sub-intervals inside `[s0, s1]`.
/// Uses exact analytical Liang-Barsky segment-vs-AABB clipping along `arc.pts` (works identically
/// on 10 px and 100,000 px lines with zero sampling error).
fn subtract_label_gap(arc: &ArcCurve, s0: f32, s1: f32, gap_box: Option<Box2>) -> Vec<(f32, f32)> {
    let Some(gb) = gap_box else {
        return vec![(s0, s1)];
    };
    if s1 <= s0 + 1.0 || arc.pts.len() < 2 {
        return Vec::new();
    }
    let mut first_in: Option<f32> = None;
    let mut last_in: Option<f32> = None;
    for i in 0..arc.pts.len() - 1 {
        let cs0 = arc.cum[i];
        let cs1 = arc.cum[i + 1];
        if cs1 < s0 || cs0 > s1 || cs1 <= cs0 + 1e-6 {
            continue;
        }
        if let Some((t0, t1)) = segment_clip_aabb(arc.pts[i], arc.pts[i + 1], gb) {
            let seg_len = cs1 - cs0;
            let enter = (cs0 + t0 * seg_len).clamp(s0, s1);
            let exit = (cs0 + t1 * seg_len).clamp(s0, s1);
            first_in = Some(first_in.map_or(enter, |cur| cur.min(enter)));
            last_in = Some(last_in.map_or(exit, |cur| cur.max(exit)));
        }
    }
    let (Some(a), Some(b)) = (first_in, last_in) else {
        return vec![(s0, s1)];
    };
    let mut out = Vec::with_capacity(2);
    if a > s0 + 2.0 {
        out.push((s0, a));
    }
    if b < s1 - 2.0 {
        out.push((b, s1));
    }
    out
}

/// Find where connectors with a jump style cross the ones below them, as
/// draw.io does. The lines come in stacking order.
pub(crate) fn mark_crossings(mut lines: Vec<(&[(f32, f32)], &mut Stroke)>) {
    type Point = (f32, f32);
    // More than any real drawing needs. Beyond it, lines cross without jumps.
    let mut work = 4_000_000usize;
    let drawn: Vec<(Vec<Point>, Box2)> = lines
        .iter()
        .map(|(points, stroke)| {
            let points = match stroke.curve {
                ConnectorCurve::Straight | ConnectorCurve::Rounded { .. } => {
                    let mut runs: Vec<Point> = Vec::with_capacity(points.len());
                    for &p in *points {
                        // A bend on a straight run is not a corner.
                        while let [.., a, b] = runs[..]
                            && off_segment(b, a, p) < 1.
                        {
                            runs.pop();
                        }
                        runs.push(p);
                    }
                    runs
                }
                _ => drawn_points(points, stroke.curve),
            };
            let around = bounds_of(&points);
            (points, around)
        })
        .collect();
    let apart = |a: &Box2, b: &Box2| {
        a.x > b.x + b.w || b.x > a.x + a.w || a.y > b.y + b.h || b.y > a.y + a.h
    };
    for i in 1..lines.len() {
        let stroke = &mut lines[i].1;
        if stroke.jump.is_none() || stroke.width <= 0. {
            continue;
        }
        let (own, around) = &drawn[i];
        let mut found: Vec<Point> = Vec::new();
        for leg in own.windows(2) {
            let (p, q) = (leg[0], leg[1]);
            let near = bounds_of(leg);
            let mut here: Vec<(f32, Point)> = Vec::new();
            for (other, reach) in &drawn[..i] {
                if apart(around, reach) || apart(&near, reach) {
                    continue;
                }
                let Some(left) = work.checked_sub(other.len()) else {
                    return;
                };
                work = left;
                for (k, w) in other.windows(2).enumerate() {
                    let Some(at) = meet(p, q, w[0], w[1]) else {
                        continue;
                    };
                    let far =
                        |a: Point, b: Point| (a.0 - b.0).abs() > 0.5 || (a.1 - b.1).abs() > 0.5;
                    let on = |a: Option<&Point>| a.is_some_and(|a| off_line(*a, p, q) <= 0.5);
                    // Two lines that run on top of each other do not cross.
                    let along = (k > 0 && on(other.get(k - 1)) && on(Some(&w[0])))
                        || (on(other.get(k + 2)) && on(Some(&w[1])));
                    if far(at, p) && far(at, q) && !along && here.iter().all(|(_, b)| far(at, *b)) {
                        here.push(((at.0 - p.0).hypot(at.1 - p.1), at));
                    }
                }
            }
            here.sort_by(|a, b| a.0.total_cmp(&b.0));
            found.extend(here.into_iter().map(|(_, at)| at));
        }
        stroke.crossings = found;
    }
}

fn bounds_of(points: &[(f32, f32)]) -> Box2 {
    let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in points {
        (l, t, r, b) = (l.min(x), t.min(y), r.max(x), b.max(y));
    }
    Box2::new(l, t, r - l, b - t)
}

fn off_line(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    ((p.0 - a.0) * dy - (p.1 - a.1) * dx).abs() / dx.hypot(dy).max(1e-6)
}

fn off_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0., 1.);
    (p.0 - a.0 - dx * t).hypot(p.1 - a.1 - dy * t)
}

/// Where two segments cross. None when they are parallel.
fn meet(a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)) -> Option<(f32, f32)> {
    let (u, v) = ((b.0 - a.0, b.1 - a.1), (d.0 - c.0, d.1 - c.1));
    let det = u.0 * v.1 - u.1 * v.0;
    if det.abs() < 1e-6 {
        return None;
    }
    let (x, y) = (c.0 - a.0, c.1 - a.1);
    let s = (x * v.1 - y * v.0) / det;
    let t = (x * u.1 - y * u.0) / det;
    ((0. ..=1.).contains(&s) && (0. ..=1.).contains(&t)).then_some((a.0 + u.0 * s, a.1 + u.1 * s))
}

/// The part of a line that a jump takes the place of, and how much more of it
/// on both sides goes into the soft turn onto the arc.
#[derive(Clone, Copy)]
struct JumpSpan {
    from: f32,
    to: f32,
    turn: f32,
}

/// Does the line turn softly onto the arc of a jump? draw.io turns with a
/// square corner on every line. Here only a line with square corners does.
fn soft_jump(stroke: &Stroke) -> bool {
    stroke.jump.is_some_and(|j| j.kind == crate::JumpKind::Arc)
        && (stroke.sleek || stroke.curve != ConnectorCurve::Straight)
}

/// The parts of a line that a jump takes the place of, in order.
fn jump_spans(arc: &ArcCurve, stroke: &Stroke, open: &[(f32, f32)]) -> Vec<JumpSpan> {
    let Some(jump) = stroke.jump.filter(|_| !stroke.crossings.is_empty()) else {
        return Vec::new();
    };
    let half = (jump.size - 2.) / 2. + stroke.width;
    let mut places: Vec<f32> = stroke.crossings.iter().map(|p| arc.nearest(*p)).collect();
    places.sort_by(f32::total_cmp);
    let mut spans: Vec<(f32, f32)> = Vec::with_capacity(places.len());
    for s in places {
        let (from, to) = (s - half, s + half);
        if spans.last().is_none_or(|last| last.1 < from)
            && open.iter().any(|(a, b)| from > *a && to < *b)
        {
            spans.push((from, to));
        }
    }
    let turn = |i: usize| {
        let (from, to) = spans[i];
        if !soft_jump(stroke) {
            return 0.;
        }
        // Not beyond the end of the line, and half of what is left between two.
        let Some(&(a, b)) = open.iter().find(|(a, b)| from > *a && to < *b) else {
            return 0.;
        };
        let before = match i.checked_sub(1).map(|i| spans[i].1) {
            Some(last) if last > a => (from - last) / 2.,
            _ => from - a,
        };
        let after = match spans.get(i + 1).map(|next| next.0) {
            Some(next) if next < b => (next - to) / 2.,
            _ => b - to,
        };
        // A piece of the line stays, also between two jumps.
        let room = (half / 2.).min(before.min(after) * 0.9);
        // Not around a corner of the line either: a thick one would be cut off.
        let room = room
            .min(arc.straight(from, room, true))
            .min(arc.straight(to, room, false));
        // So small a turn cannot be seen.
        if room > 0.1 { room } else { 0. }
    };
    (0..spans.len())
        .map(|i| JumpSpan {
            from: spans[i].0,
            to: spans[i].1,
            turn: turn(i),
        })
        .collect()
}

fn cut_spans(open: Vec<(f32, f32)>, spans: &[JumpSpan]) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(open.len() + spans.len());
    for (mut from, to) in open {
        for span in spans {
            let (a, b) = (span.from - span.turn, span.to + span.turn);
            if a > from && b < to {
                out.push((from, a));
                from = b;
            }
        }
        out.push((from, to));
    }
    out
}

/// draw.io's shapes for passing over another line.
fn jump_path(arc: &ArcCurve, span: JumpSpan, stroke: &Stroke) -> Option<Path> {
    let JumpSpan { from, to, turn } = span;
    let kind = stroke.jump?.kind;
    let (p, q) = (arc.sample_at(from), arc.sample_at(to));
    let n = ((q.0 - p.0) / 2., (q.1 - p.1) / 2.);
    let len = n.0.hypot(n.1);
    if len < 0.01 {
        return None;
    }
    let up = n.0.round() < 0. || (n.0.round() == 0. && n.1.round() <= 0.);
    let f = if up { 1. } else { -1. };
    let side = (-n.1 * f, n.0 * f);
    // A short piece of the line itself closes the corner at each end.
    let lead = (n.0 / len * stroke.width / 2., n.1 / len * stroke.width / 2.);
    let mut pb = PathBuilder::new();
    match kind {
        crate::JumpKind::Gap => return None,
        crate::JumpKind::Line => {
            for at in [p, q] {
                pb.move_to(at.0 - side.0, at.1 - side.1);
                pb.line_to(at.0 + side.0, at.1 + side.1);
            }
        }
        crate::JumpKind::Arc if turn > 0. => {
            soft_arc(arc, span, stroke, [p, q], side, &mut pb);
        }
        crate::JumpKind::Sharp | crate::JumpKind::Arc => {
            pb.move_to(p.0 - lead.0, p.1 - lead.1);
            pb.line_to(p.0, p.1);
            if kind == crate::JumpKind::Sharp {
                pb.line_to(p.0 + side.0, p.1 + side.1);
                pb.line_to(q.0 + side.0, q.1 + side.1);
                pb.line_to(q.0, q.1);
            } else {
                let (x, y) = (side.0 * 1.3, side.1 * 1.3);
                pb.cubic_to(p.0 + x, p.1 + y, q.0 + x, q.1 + y, q.0, q.1);
            }
            pb.line_to(q.0 + lead.0, q.1 + lead.1);
        }
    }
    pb.finish()
}

/// draw.io's arc from `p` to `q`, with a round turn from the line onto it and
/// back, so that no corner sticks out of a thick line.
fn soft_arc(
    arc: &ArcCurve,
    JumpSpan { from, to, turn }: JumpSpan,
    stroke: &Stroke,
    [p, q]: [(f32, f32); 2],
    side: (f32, f32),
    pb: &mut PathBuilder,
) {
    let mix = |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    // From one place towards another.
    let toward = |a: (f32, f32), b: (f32, f32), far: f32| {
        let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-4);
        mix(a, b, far / len)
    };
    let (x, y) = (side.0 * 1.3, side.1 * 1.3);
    let whole = [p, (p.0 + x, p.1 + y), (q.0 + x, q.1 + y), q];
    // The arc leaves the line at this speed, so it is so far away then.
    let t = (turn / (3. * x.hypot(y)).max(1e-4)).min(0.3);
    let at = |t: [f32; 3]| {
        let [a, b, c, d] = whole;
        let two = [mix(a, b, t[0]), mix(b, c, t[0]), mix(c, d, t[0])];
        let one = [mix(two[0], two[1], t[1]), mix(two[1], two[2], t[1])];
        mix(one[0], one[1], t[2])
    };
    let u = 1. - t;
    let part = [at([t, t, t]), at([t, t, u]), at([t, u, u]), at([u, u, u])];
    // How far the handles of a quarter of a circle reach.
    let round = turn * 0.55;
    // The pieces of the line end where the turns begin. A little of them is in
    // this path too, so that nothing shows between them.
    let lap = (stroke.width / 2.).min(0.5);
    let (start, end) = (arc.sample_at(from - turn), arc.sample_at(to + turn));
    let (before, after) = (
        arc.sample_at(from - turn - lap),
        arc.sample_at(to + turn + lap),
    );
    pb.move_to(before.0, before.1);
    pb.line_to(start.0, start.1);
    let curve = |pb: &mut PathBuilder, a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
        pb.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
    };
    curve(
        pb,
        toward(start, before, -round),
        toward(part[0], part[1], -round),
        part[0],
    );
    curve(pb, part[1], part[2], part[3]);
    curve(
        pb,
        toward(part[3], part[2], -round),
        toward(end, after, -round),
        end,
    );
    pb.line_to(after.0, after.1);
}

struct DashEmitCfg<'a> {
    ends_at_arrow: bool,
    head_base_backoff: f32,
    clip: Option<Box2>,
    /// Optional sub-intervals of `[s0, s1]` to emit (keeping the global dash rhythm
    /// continuous across a transparent label gap on imported draw.io files).
    visible_sub: Option<&'a [(f32, f32)]>,
}

/// Append fitted arc-length dashes along `arc` on `[s0, s1]` into ONE `PathBuilder`.
/// Guarantees:
/// - Single combined `Path` per connector (batched stroking).
/// - All entries of multi-entry dash patterns (`[d0, g0, d1, g1, ...]`) are honored.
/// - Clips to `clip` (when provided) and caps total dash iterations BEFORE allocating
///   (`MAX_DASH_SUBPATHS`), falling back cleanly to a solid line beyond the cap.
fn emit_fitted_dashes(
    arc: &ArcCurve,
    s0: f32,
    s1: f32,
    stroke: &Stroke,
    cfg: DashEmitCfg<'_>,
    budget: &mut usize,
    pb: &mut PathBuilder,
) {
    let DashEmitCfg {
        ends_at_arrow,
        head_base_backoff,
        clip,
        visible_sub,
    } = cfg;
    let span = s1 - s0;
    if span <= 0.5 || !span.is_finite() || stroke.dash.is_empty() {
        return;
    }
    let w = stroke.width.max(0.5);

    // Compute visible arc-length sub-intervals on [s0, s1], combining optional label-gap
    // sub-intervals and optional viewport clipping.
    let full_range = [(s0, s1)];
    let base_ranges: &[(f32, f32)] = visible_sub.unwrap_or(&full_range);
    let vis_ranges: Vec<(f32, f32)> = if let Some(c) = clip {
        let pad = w * 2.0 + 4.0;
        let expanded = Box2::new(c.x - pad, c.y - pad, c.w + pad * 2.0, c.h + pad * 2.0);
        let mut out = Vec::new();
        for &(ra, rb) in base_ranges {
            out.extend(arc.visible_intervals(ra, rb, expanded));
        }
        if out.is_empty() {
            return;
        }
        out
    } else {
        base_ranges.to_vec()
    };

    let push_solid_clipped = |pb: &mut PathBuilder| {
        for &(va, vb) in &vis_ranges {
            arc.push_slice(va, vb, pb);
        }
    };

    let push_dash_seg = |seg_a: f32, seg_b: f32, pb: &mut PathBuilder| {
        if seg_b < seg_a {
            return;
        }
        if seg_b - seg_a < 0.35 {
            let p = arc.sample_at(seg_a);
            let q = arc.sample_at((seg_a + 0.25).min(arc.total_len()));
            pb.move_to(p.0, p.1);
            pb.line_to(q.0, q.1);
        } else {
            arc.push_slice(seg_a, seg_b, pb);
        }
    };

    // Animated dash phase (`flowAnimation=1` on screen or in GIF): smoothly advance
    // dashes along the connector arc without endpoint refit snapping.
    if stroke.dash_offset != 0.0 {
        let mut pairs: Vec<(f32, f32)> = Vec::new();
        let mut cycle = 0.0f32;
        if stroke.sleek && stroke.dash.len() <= 2 {
            let raw_d = stroke.dash[0].max(0.5);
            let raw_g = stroke.dash.get(1).copied().unwrap_or(raw_d).max(0.5);
            let is_dotted = raw_d <= w * 1.15 && raw_g >= raw_d * 1.5;
            let (d, g) = if is_dotted {
                (0.15f32, (raw_g + w * 1.1).max(w * 2.1))
            } else {
                let vis_d = raw_d.clamp(w * 2.2, w * 4.5);
                let vis_g = raw_g.clamp(w * 2.0, w * 4.5);
                (
                    (vis_d - w * 0.7).max(w * 1.1),
                    (vis_g + w * 0.7).max(w * 2.4),
                )
            };
            pairs.push((d, g));
            cycle = d + g;
        } else {
            let mut raw = Vec::with_capacity(stroke.dash.len() * 2);
            raw.extend_from_slice(&stroke.dash);
            if !raw.len().is_multiple_of(2) {
                raw.extend_from_slice(&stroke.dash);
            }
            for &[d_raw, g_raw] in raw.as_chunks::<2>().0 {
                let (d, g) = if stroke.sleek {
                    (
                        (d_raw.max(0.5) - w * 0.5).max(0.5),
                        (g_raw.max(0.5) + w * 0.5).max(w * 1.2),
                    )
                } else {
                    (d_raw.max(0.5), g_raw.max(0.5))
                };
                pairs.push((d, g));
                cycle += d + g;
            }
        }
        if !cycle.is_finite() || cycle <= 1e-3 {
            push_solid_clipped(pb);
            return;
        }
        let est_dashes = ((span / cycle).ceil() + 3.0) * (pairs.len() as f32);
        if !est_dashes.is_finite() || est_dashes > (*budget as f32) {
            push_solid_clipped(pb);
            *budget = 0;
            return;
        }
        let origin = s0 - stroke.dash_offset.rem_euclid(cycle);
        for &(va, vb) in &vis_ranges {
            let lo = va.max(s0);
            let hi = vb.min(s1);
            if hi <= lo {
                continue;
            }
            let start_cycle = ((lo - origin) / cycle).floor().max(0.0);
            let mut pos = origin + start_cycle * cycle;
            'anim: while pos < hi {
                for &(d, g) in &pairs {
                    if pos >= hi {
                        break 'anim;
                    }
                    let seg_a = pos.max(lo);
                    let seg_b = (pos + d).min(hi);
                    if seg_b > seg_a + 0.05 {
                        if *budget == 0 {
                            arc.push_slice(seg_a, hi, pb);
                            return;
                        }
                        *budget -= 1;
                        push_dash_seg(seg_a, seg_b, pb);
                    }
                    pos += d + g;
                }
            }
        }
        return;
    }

    // Multi-entry custom dash patterns (`len > 2`): honor EVERY entry in the pattern!
    if !stroke.sleek || stroke.dash.len() > 2 {
        let mut raw = Vec::with_capacity(stroke.dash.len() * 2);
        raw.extend_from_slice(&stroke.dash);
        if !raw.len().is_multiple_of(2) {
            raw.extend_from_slice(&stroke.dash);
        }
        let mut pairs: Vec<(f32, f32)> = Vec::with_capacity(raw.len() / 2);
        let mut cycle = 0.0f32;
        for &[d_raw, g_raw] in raw.as_chunks::<2>().0 {
            let (d, g) = if stroke.sleek {
                (
                    (d_raw.max(0.5) - w * 0.5).max(0.5),
                    (g_raw.max(0.5) + w * 0.5).max(w * 1.2),
                )
            } else {
                (d_raw.max(0.5), g_raw.max(0.5))
            };
            pairs.push((d, g));
            cycle += d + g;
        }
        if !cycle.is_finite() || cycle <= 1e-3 {
            push_solid_clipped(pb);
            return;
        }
        let vis_span = span;
        let est_cycles = (vis_span / cycle).ceil() + 2.0;
        let est_dashes = est_cycles * (pairs.len() as f32);
        if !est_dashes.is_finite() || est_dashes > (*budget as f32) {
            push_solid_clipped(pb);
            *budget = 0;
            return;
        }
        for &(va, vb) in &vis_ranges {
            let start_cycle = ((va - s0) / cycle).floor().max(0.0);
            let mut pos = s0 + start_cycle * cycle;
            'outer: while pos < vb {
                for &(d, g) in &pairs {
                    if pos >= vb {
                        break 'outer;
                    }
                    let seg_end = (pos + d).min(s1);
                    if seg_end >= va && pos <= vb {
                        if *budget == 0 {
                            arc.push_slice(pos.max(va), vb, pb);
                            return;
                        }
                        *budget -= 1;
                        push_dash_seg(pos.max(va), seg_end.min(vb), pb);
                    }
                    pos += d + g;
                }
            }
        }
        return;
    }

    // Standard 1- or 2-entry dash/dot pattern: exact fitted rhythm with clean arrowhead landing.
    let raw_d = stroke.dash[0].max(0.5);
    let raw_g = stroke.dash.get(1).copied().unwrap_or(raw_d).max(0.5);
    let is_dotted = raw_d <= w * 1.15 && raw_g >= raw_d * 1.5;
    if !is_dotted && raw_d + raw_g <= w {
        // When dash period is narrower than the stroke's own thickness, caps fuse into a solid line.
        push_solid_clipped(pb);
        return;
    }

    let (base_d, base_g) = if is_dotted {
        (0.15f32, (raw_g + w * 1.1).max(w * 2.1))
    } else {
        let vis_d = raw_d.clamp(w * 2.2, w * 4.5);
        let vis_g = raw_g.clamp(w * 2.0, w * 4.5);
        (
            (vis_d - w * 0.7).max(w * 1.1),
            (vis_g + w * 0.7).max(w * 2.4),
        )
    };

    let period = base_d + base_g;
    if !period.is_finite() || period <= 1e-3 || span < base_d * 1.25 {
        push_solid_clipped(pb);
        return;
    }

    // Budget the whole shaft so zooming never changes the fallback.
    let vis_span = span;
    let est_vis_dashes = (vis_span / period).ceil() + 2.0;
    if !est_vis_dashes.is_finite() || est_vis_dashes > (*budget as f32) {
        push_solid_clipped(pb);
        *budget = 0;
        return;
    }

    let n_dash_end_f = ((span + base_g) / period).round().max(1.0);
    let scale_dash_end = span / (n_dash_end_f * base_d + (n_dash_end_f - 1.0) * base_g);

    let use_gap_end = if ends_at_arrow && head_base_backoff > 0.0 && span > period * 1.4 {
        let span_base = (span - head_base_backoff).max(base_d);
        let n_gap = (span_base / period).round().max(1.0);
        let scale_gap = span_base / (n_gap * period);
        (scale_gap - 1.0).abs() <= (scale_dash_end - 1.0).abs() + 0.08
    } else {
        false
    };

    let (n_total, d, g) = if use_gap_end {
        let span_base = (span - head_base_backoff).max(base_d);
        let n = (span_base / period).round().max(1.0);
        let sc = span_base / (n * period);
        (
            n as u64,
            (base_d * sc).max(0.15),
            (base_g * sc).max(w * 1.2),
        )
    } else {
        let sc = scale_dash_end;
        (
            n_dash_end_f as u64,
            (base_d * sc).max(0.15),
            (base_g * sc).max(w * 1.2),
        )
    };
    let step = d + g;
    if !step.is_finite() || step <= 1e-3 {
        push_solid_clipped(pb);
        return;
    }

    for &(va, vb) in &vis_ranges {
        let k_start = (((va - s0) / step).floor().max(0.0) as u64).min(n_total);
        let k_end = ((((vb - s0) / step).ceil().max(0.0) as u64) + 1).min(n_total);
        let count = k_end.saturating_sub(k_start) as usize;
        if count > *budget {
            arc.push_slice(va, vb, pb);
            *budget = 0;
            return;
        }
        *budget -= count;
        for i in k_start..k_end {
            let pos = s0 + (i as f32) * step;
            if pos >= s1 || pos > vb {
                break;
            }
            let seg_end = if !use_gap_end && i + 1 == n_total {
                s1
            } else {
                (pos + d).min(s1)
            };
            if seg_end >= va {
                push_dash_seg(pos.max(va), seg_end.min(vb), pb);
            }
        }
    }
}

/// Build a polygon path with subtle quadratic corner rounding so arrowheads look
/// crisp and refined without harsh needle spikes.
fn rounded_polygon_path(verts: &[(f32, f32)], radii: &[f32]) -> Option<Path> {
    let n = verts.len();
    if n < 3 {
        return None;
    }
    let mut pb = PathBuilder::new();
    for i in 0..n {
        let prev = verts[(i + n - 1) % n];
        let curr = verts[i];
        let next = verts[(i + 1) % n];
        let r = radii.get(i).copied().unwrap_or(0.0);
        let l1 = (curr.0 - prev.0).hypot(curr.1 - prev.1);
        let l2 = (next.0 - curr.0).hypot(next.1 - curr.1);
        let d = r.min(l1 * 0.28).min(l2 * 0.28);
        if d > 0.05 && l1 > 1e-4 && l2 > 1e-4 {
            let before = (
                curr.0 - (curr.0 - prev.0) / l1 * d,
                curr.1 - (curr.1 - prev.1) / l1 * d,
            );
            let after = (
                curr.0 + (next.0 - curr.0) / l2 * d,
                curr.1 + (next.1 - curr.1) / l2 * d,
            );
            if i == 0 {
                pb.move_to(before.0, before.1);
            } else {
                pb.line_to(before.0, before.1);
            }
            pb.quad_to(curr.0, curr.1, after.0, after.1);
        } else if i == 0 {
            pb.move_to(curr.0, curr.1);
        } else {
            pb.line_to(curr.0, curr.1);
        }
    }
    pb.close();
    pb.finish()
}

fn build_head_paths(tip: ArrowTip, line: f32) -> (Option<Path>, Option<Path>) {
    if !tip.sleek
        && let Some(paths) = drawio_paths(&tip, line)
    {
        return paths;
    }
    let (cos, sin) = tip.dir;
    let l = tip.length;
    let hw = tip.width * 0.5;
    let at = |u_len: f32, v_halfw: f32| {
        let x = u_len * l;
        let y = v_halfw * hw;
        (
            tip.tip.0 + (x * cos - y * sin),
            tip.tip.1 + (x * sin + y * cos),
        )
    };
    let at_l = |u: f32, v: f32| {
        (
            tip.tip.0 + l * (u * cos - v * sin),
            tip.tip.1 + l * (u * sin + v * cos),
        )
    };

    let poly = |pts: &[(f32, f32)], radii: &[f32]| -> (Option<Path>, Option<Path>) {
        let p = if tip.sleek && radii.iter().any(|&r| r > 0.0) {
            rounded_polygon_path(pts, radii)
        } else {
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0].0, pts[0].1);
            for &(x, y) in &pts[1..] {
                pb.line_to(x, y);
            }
            pb.close();
            pb.finish()
        };
        if tip.filled { (p, None) } else { (None, p) }
    };

    let r_tip = l * 0.025;
    let r_back = l * 0.11;

    match tip.kind {
        Arrow::Triangle | Arrow::Block | Arrow::BlockThin => {
            let pts = [at(0.0, 0.0), at(-1.0, 1.0), at(-1.0, -1.0)];
            poly(&pts, &[r_tip, r_back, r_back])
        }
        Arrow::Classic | Arrow::ClassicThin | Arrow::Stealth => {
            let notch = if tip.sleek { -0.82 } else { -0.75 };
            let pts = [at(0.0, 0.0), at(-1.0, 1.0), at(notch, 0.0), at(-1.0, -1.0)];
            poly(&pts, &[r_tip, r_back, r_tip, r_back])
        }
        Arrow::DoubleBlock => {
            let mut pb = PathBuilder::new();
            for off in [0.0f32, -0.95f32] {
                let p0 = at(off, 0.0);
                let p1 = at(off - 0.95, 0.95);
                let p2 = at(off - 0.95, -0.95);
                pb.move_to(p0.0, p0.1);
                pb.line_to(p1.0, p1.1);
                pb.line_to(p2.0, p2.1);
                pb.close();
            }
            let p = pb.finish();
            if tip.filled { (p, None) } else { (None, p) }
        }
        Arrow::Open | Arrow::OpenThin => {
            let mut pb = PathBuilder::new();
            let p1 = at(-1.0, 1.0);
            let p2 = at(-1.0, -1.0);
            pb.move_to(p1.0, p1.1);
            pb.line_to(tip.tip.0, tip.tip.1);
            pb.line_to(p2.0, p2.1);
            (None, pb.finish())
        }
        Arrow::Async => {
            let pts = [at(0.0, 0.0), at(-1.0, -1.0), at(-1.0, 0.0)];
            poly(&pts, &[r_tip, r_back, r_back])
        }
        Arrow::OpenAsync => {
            let mut pb = PathBuilder::new();
            let p1 = at(-1.0, -1.0);
            pb.move_to(p1.0, p1.1);
            pb.line_to(tip.tip.0, tip.tip.1);
            (None, pb.finish())
        }
        Arrow::Diamond | Arrow::DiamondThin => {
            let pts = [
                at(0.0, 0.0),
                at(-0.65, 1.0),
                at(-1.30, 0.0),
                at(-0.65, -1.0),
            ];
            poly(&pts, &[r_tip, r_back, r_tip, r_back])
        }
        Arrow::Circle => {
            let r = ring(l, line);
            let (cx, cy) = at_l(-r / l, 0.0);
            let p = PathBuilder::from_circle(cx, cy, r);
            if tip.filled { (p, None) } else { (None, p) }
        }
        Arrow::Oval => {
            let (cx, cy) = at_l(-0.5, 0.0);
            let p = PathBuilder::from_circle(cx, cy, (hw * 0.95).min(l * 0.5));
            if tip.filled { (p, None) } else { (None, p) }
        }
        Arrow::Box => {
            let pts = [at(0.0, -0.9), at(0.0, 0.9), at(-0.9, 0.9), at(-0.9, -0.9)];
            poly(&pts, &[r_back; 4])
        }
        Arrow::CirclePlus => {
            let r = ring(l, line) / l;
            let (cx, cy) = at_l(-r, 0.0);
            let mut pb = PathBuilder::new();
            if let Some(c) = PathBuilder::from_circle(cx, cy, r * l) {
                pb.push_path(&c);
            }
            let (a0, a1) = (at_l(-1.95 * r, 0.0), at_l(-0.05 * r, 0.0));
            let (b0, b1) = (at_l(-r, -0.95 * r), at_l(-r, 0.95 * r));
            pb.move_to(a0.0, a0.1);
            pb.line_to(a1.0, a1.1);
            pb.move_to(b0.0, b0.1);
            pb.line_to(b1.0, b1.1);
            (None, pb.finish())
        }
        Arrow::HalfCircle => {
            let mut pb = PathBuilder::new();
            let r = if tip.sleek {
                (ring(l, line) + 1.) / l
            } else {
                1.
            };
            let (p0, back, p1) = (at_l(0.0, -r), at_l(-r, 0.0), at_l(0.0, r));
            let (c0, c1) = (at_l(-r, -r), at_l(-r, r));
            pb.move_to(p0.0, p0.1);
            pb.quad_to(c0.0, c0.1, back.0, back.1);
            pb.quad_to(c1.0, c1.1, p1.0, p1.1);
            (None, pb.finish())
        }
        Arrow::Cross => {
            let mut pb = PathBuilder::new();
            let (a0, a1) = (at_l(-0.2, -0.42), at_l(-0.9, 0.42));
            let (b0, b1) = (at_l(-0.2, 0.42), at_l(-0.9, -0.42));
            pb.move_to(a0.0, a0.1);
            pb.line_to(a1.0, a1.1);
            pb.move_to(b0.0, b0.1);
            pb.line_to(b1.0, b1.1);
            (None, pb.finish())
        }
        Arrow::Dash => {
            let mut pb = PathBuilder::new();
            let (a0, a1) = (at_l(-0.72, -0.45), at_l(-0.18, 0.45));
            pb.move_to(a0.0, a0.1);
            pb.line_to(a1.0, a1.1);
            (None, pb.finish())
        }
        Arrow::BaseDash => {
            let mut pb = PathBuilder::new();
            let (a0, a1) = (at_l(-0.25, -0.48), at_l(-0.25, 0.48));
            pb.move_to(a0.0, a0.1);
            pb.line_to(a1.0, a1.1);
            (None, pb.finish())
        }
        Arrow::ErOne => {
            let mut pb = PathBuilder::new();
            let (a0, a1) = (at_l(-0.55, -0.5), at_l(-0.55, 0.5));
            pb.move_to(a0.0, a0.1);
            pb.line_to(a1.0, a1.1);
            (None, pb.finish())
        }
        Arrow::ErMandOne => {
            let mut pb = PathBuilder::new();
            for u in [-0.42f32, -0.82f32] {
                let (a0, a1) = (at_l(u, -0.5), at_l(u, 0.5));
                pb.move_to(a0.0, a0.1);
                pb.line_to(a1.0, a1.1);
            }
            (None, pb.finish())
        }
        Arrow::ErMany => {
            let mut pb = PathBuilder::new();
            let root = at_l(-0.95, 0.0);
            for v in [-0.52f32, 0.0, 0.52] {
                let end = at_l(0.0, v);
                pb.move_to(root.0, root.1);
                pb.line_to(end.0, end.1);
            }
            (None, pb.finish())
        }
        Arrow::ErOneToMany => {
            let mut pb = PathBuilder::new();
            let root = at_l(-0.95, 0.0);
            for v in [-0.52f32, 0.0, 0.52] {
                let end = at_l(0.0, v);
                pb.move_to(root.0, root.1);
                pb.line_to(end.0, end.1);
            }
            let (b0, b1) = (at_l(-0.95, -0.5), at_l(-0.95, 0.5));
            pb.move_to(b0.0, b0.1);
            pb.line_to(b1.0, b1.1);
            (None, pb.finish())
        }
        Arrow::ErZeroToOne => {
            let mut pb = PathBuilder::new();
            let front = at_l(-0.90, 0.0);
            pb.move_to(front.0, front.1);
            pb.line_to(tip.tip.0, tip.tip.1);
            let (b0, b1) = (at_l(-0.45, -0.5), at_l(-0.45, 0.5));
            pb.move_to(b0.0, b0.1);
            pb.line_to(b1.0, b1.1);
            if let Some((u, r)) = zero_ring(&tip, line) {
                let (cx, cy) = at_l(u, 0.0);
                if let Some(c) = PathBuilder::from_circle(cx, cy, r) {
                    pb.push_path(&c);
                }
            }
            (None, pb.finish())
        }
        Arrow::ErZeroToMany => {
            let mut pb = PathBuilder::new();
            let root = at_l(-0.95, 0.0);
            for v in [-0.52f32, 0.0, 0.52] {
                let end = at_l(0.0, v);
                pb.move_to(root.0, root.1);
                pb.line_to(end.0, end.1);
            }
            if let Some((u, r)) = zero_ring(&tip, line) {
                let (cx, cy) = at_l(u, 0.0);
                if let Some(c) = PathBuilder::from_circle(cx, cy, r) {
                    pb.push_path(&c);
                }
            }
            (None, pb.finish())
        }
    }
}

/// Backward reach factor of an arrowhead along the shaft (relative to `length`),
/// used to shrink arrowheads on very short connectors so they never reach behind their source.
fn head_extent_factor(kind: Arrow) -> f32 {
    match kind {
        Arrow::DoubleBlock => 1.95,
        Arrow::ErZeroToOne | Arrow::ErZeroToMany => 1.70,
        Arrow::Diamond | Arrow::DiamondThin => 1.35,
        _ => 1.02,
    }
}

/// How much smaller the heads of Rosoom's own arrows are on a line too short
/// for them, so that one never reaches behind the other end, and two leave a
/// gap between them. draw.io never makes its ends smaller.
fn head_scale(stroke: &Stroke, s: Option<(f32, f32)>, e: Option<(f32, f32)>, room: f32) -> f32 {
    if !stroke.sleek {
        return 1.;
    }
    let reach = |head: Option<(f32, f32)>, kind| {
        head.map_or(0., |(length, _)| match kind {
            Arrow::Circle | Arrow::CirclePlus => 2. * ring(length, stroke.width),
            _ => length * head_extent_factor(kind),
        })
    };
    let need = reach(s, stroke.start_kind) + reach(e, stroke.end_kind);
    let gap = if s.is_some() && e.is_some() {
        (1.5 * stroke.width + 1.).min(room * 0.25)
    } else {
        0.
    };
    let room = room * 0.98 - gap;
    if need > room && need > 1e-4 {
        room / need
    } else {
        1.
    }
}

/// How thick the lines of the heads are. Those of a small head become thinner
/// with it, so that a hollow one stays open. An open head keeps the width of
/// the line that it ends.
fn head_line(stroke: &Stroke, scale: f32) -> f32 {
    let open = |on, kind| on && matches!(kind, Arrow::Open | Arrow::OpenThin | Arrow::OpenAsync);
    if open(stroke.start_arrow, stroke.start_kind) || open(stroke.end_arrow, stroke.end_kind) {
        stroke.width
    } else {
        stroke.width * scale
    }
}

/// How much of a short line its heads may cover. The lines of draw.io end at
/// their heads, also where one is hollow.
fn covered(stroke: &Stroke) -> f32 {
    if stroke.sleek { 0.85 } else { 0.98 }
}

/// Build the complete vector geometry (shafts / batched fitted dashes + arrowheads) for any connector.
pub fn build_connector(points: &[(f32, f32)], stroke: &Stroke) -> Result<BuiltConnector> {
    build_connector_clipped(points, stroke, None)
}

/// Build connector vector geometry, optionally clipping long dashed shafts to `clip` before allocating.
pub fn build_connector_clipped(
    points: &[(f32, f32)],
    stroke: &Stroke,
    clip: Option<Box2>,
) -> Result<BuiltConnector> {
    build_geometry(points, stroke, clip, false, 1)
}

/// How many times the usual number of steps a curve needs, so that none of
/// them can be seen when a page unit takes this many pixels.
pub fn curve_detail(scale: f32) -> usize {
    match scale {
        s if s > 10. => 4,
        s if s > 2.5 => 2,
        _ => 1,
    }
}

/// The same with the steps of [`curve_detail`].
pub fn build_connector_detailed(
    points: &[(f32, f32)],
    stroke: &Stroke,
    clip: Option<Box2>,
    detail: usize,
) -> Result<BuiltConnector> {
    build_geometry(points, stroke, clip, false, detail.clamp(1, 4))
}

/// Offset the drawn shaft, including its shortened ends, label breaks and jumps.
/// At each bend intersect the two offset lines, limiting the miter at a reversal.
fn profile_paths(path: &Path, width: f32, wide: bool, out: &mut Vec<Path>) {
    use usvg::tiny_skia_path::PathSegment;
    let mut points = Vec::<(f32, f32)>::new();
    let emit = |points: &mut Vec<(f32, f32)>, out: &mut Vec<Path>| {
        points.dedup_by(|a, b| (a.0 - b.0).hypot(a.1 - b.1) < 0.0001);
        if points.len() < 2 {
            points.clear();
            return;
        }
        let normal = |a: (f32, f32), b: (f32, f32)| {
            let (x, y) = (b.0 - a.0, b.1 - a.1);
            let len = x.hypot(y);
            (-y / len, x / len)
        };
        let mut offsets = Vec::with_capacity(points.len());
        let mut prev = normal(points[0], points[1]);
        for (i, &p) in points.iter().enumerate() {
            let next = points.get(i + 1).map_or(prev, |&q| normal(p, q));
            let factor = width * 0.5 / (1. + prev.0 * next.0 + prev.1 * next.1).max(0.125);
            offsets.push(((prev.0 + next.0) * factor, (prev.1 + next.1) * factor));
            prev = next;
        }
        let mut pb = PathBuilder::new();
        for side in [1., -1.] {
            for i in 0..points.len() {
                let j = if side > 0. { i } else { points.len() - 1 - i };
                let (x, y) = (
                    points[j].0 + side * offsets[j].0,
                    points[j].1 + side * offsets[j].1,
                );
                if i == 0 && (!wide || side > 0.) {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
        }
        if wide {
            pb.close();
        }
        out.extend(pb.finish());
        points.clear();
    };
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                emit(&mut points, out);
                points.push((p.x, p.y));
            }
            PathSegment::LineTo(p) => points.push((p.x, p.y)),
            PathSegment::QuadTo(c, p) => {
                let Some(&(x, y)) = points.last() else {
                    continue;
                };
                for i in 1..=12 {
                    let t = i as f32 / 12.;
                    let u = 1. - t;
                    points.push((
                        u * u * x + 2. * u * t * c.x + t * t * p.x,
                        u * u * y + 2. * u * t * c.y + t * t * p.y,
                    ));
                }
            }
            PathSegment::CubicTo(a, b, p) => {
                let Some(&(x, y)) = points.last() else {
                    continue;
                };
                for i in 1..=32 {
                    let t = i as f32 / 32.;
                    let u = 1. - t;
                    let coord = |x: f32, a: f32, b: f32, p: f32| {
                        u * u * u * x + 3. * u * u * t * a + 3. * u * t * t * b + t * t * t * p
                    };
                    points.push((coord(x, a.x, b.x, p.x), coord(y, a.y, b.y, p.y)));
                }
            }
            PathSegment::Close => emit(&mut points, out),
        }
    }
    emit(&mut points, out);
}

pub(crate) fn build_geometry(
    points: &[(f32, f32)],
    stroke: &Stroke,
    clip: Option<Box2>,
    native_dash: bool,
    detail: usize,
) -> Result<BuiltConnector> {
    use crate::LineShape;
    // Apply the effect after routing and profiling, before a wide arrow's body
    // moves into the filled paths. Keep arrowheads and label gaps intact.
    let sketch = |paths: &mut [Path]| {
        if stroke.sketch > 0. {
            for path in paths {
                *path = crate::effects::rough(path, stroke.sketch);
            }
        }
    };
    if stroke.line_shape == LineShape::Connector {
        let mut built = centerline(points, stroke, clip, native_dash, detail)?;
        sketch(&mut built.shaft_paths);
        built.is_curved |= stroke.sketch > 0.;
        return Ok(built);
    }
    let wide = stroke.line_shape == LineShape::FlexArrow;
    let mut line = stroke.clone();
    if wide {
        line.start_kind = Arrow::Block;
        line.end_kind = Arrow::Block;
    } else {
        line.start_arrow = false;
        line.end_arrow = false;
    }
    let mut built = centerline(points, &line, clip, false, detail)?;
    let mut paths = Vec::new();
    for path in &built.shaft_paths {
        profile_paths(path, stroke.body_width(), wide, &mut paths);
    }
    sketch(&mut paths);
    built.is_curved |= stroke.sketch > 0.;
    if wide {
        built.head_fills.extend(paths);
        built.shaft_paths.clear();
    } else {
        built.shaft_paths = paths;
    }
    Ok(built)
}

fn centerline(
    points: &[(f32, f32)],
    stroke: &Stroke,
    clip: Option<Box2>,
    native_dash: bool,
    detail: usize,
) -> Result<BuiltConnector> {
    ensure!(points.len() >= 2, "connector endpoints");
    let is_curved = matches!(
        stroke.curve,
        ConnectorCurve::SmoothCubic | ConnectorCurve::Curved | ConnectorCurve::Rounded { .. }
    );
    let is_dashed = !stroke.dash.is_empty();

    // Fast path for the common case: 2-point straight solid connector without label gap.
    // Avoids all ArcCurve Vec allocations on large diagrams (1,000+ connectors).
    let plain = stroke.label_gap.is_none() && stroke.gaps.is_empty() && stroke.crossings.is_empty();
    if points.len() == 2 && !is_curved && !is_dashed && plain {
        let (p0, p1) = (points[0], points[1]);
        let dx = p1.0 - p0.0;
        let dy = p1.1 - p0.1;
        let total = dx.hypot(dy);
        if total <= 1e-3 || !total.is_finite() {
            return Ok(BuiltConnector {
                shaft_paths: Vec::new(),
                shaft_cap: stroke.cap,
                shaft_join: stroke.join,
                pre_dashed: false,
                is_curved: false,
                head_blanks: [None, None],
                head_fills: Vec::new(),
                head_strokes: Vec::new(),
                head_stroke_width: stroke.width,
                head_stroke_join: head_join(stroke),
            });
        }
        let ux = dx / total;
        let uy = dy / total;
        let s_inset = (stroke.start_inset + stroke.start_space).clamp(0.0, total * 0.25);
        let e_inset = (stroke.end_inset + stroke.end_space).clamp(0.0, total * 0.25);
        let s_tip_pos = s_inset;
        let e_tip_pos = (total - e_inset).max(s_tip_pos + 0.5);
        let usable = (e_tip_pos - s_tip_pos).max(0.5);

        let raw_s = stroke.start_arrow.then(|| head_size(stroke, true));
        let raw_e = stroke.end_arrow.then(|| head_size(stroke, false));
        let head_scale = head_scale(stroke, raw_s, raw_e, usable);
        let line = head_line(stroke, head_scale);

        let mut head_blanks = [None, None];

        let mut head_fills = Vec::new();
        let mut head_strokes = Vec::new();
        let mut trim_s = 0.0f32;
        if let Some((len, wid)) = raw_s {
            let (len, wid) = (len * head_scale, wid * head_scale);
            let tip_pt = (p0.0 + ux * s_tip_pos, p0.1 + uy * s_tip_pos);
            let tip = ArrowTip {
                tip: head_start(stroke, true, tip_pt, (-ux, -uy)),
                dir: (-ux, -uy),
                kind: stroke.start_kind,
                filled: stroke.start_fill,
                length: len,
                width: wid,
                sleek: stroke.sleek,
                start: true,
            };
            let (f, s) = build_head_paths(tip, line);
            head_blanks[0] = blank(&tip, line);
            head_fills.extend(f);
            head_strokes.extend(s);
            trim_s = line_end(stroke, true, len, line);
        }
        let mut trim_e = 0.0f32;
        if let Some((len, wid)) = raw_e {
            let (len, wid) = (len * head_scale, wid * head_scale);
            let tip_pt = (p0.0 + ux * e_tip_pos, p0.1 + uy * e_tip_pos);
            let tip = ArrowTip {
                tip: head_start(stroke, false, tip_pt, (ux, uy)),
                dir: (ux, uy),
                kind: stroke.end_kind,
                filled: stroke.end_fill,
                length: len,
                width: wid,
                sleek: stroke.sleek,
                start: false,
            };
            let (f, s) = build_head_paths(tip, line);
            head_blanks[1] = blank(&tip, line);
            head_fills.extend(f);
            head_strokes.extend(s);
            trim_e = line_end(stroke, false, len, line);
        }

        let combined = trim_s + trim_e;
        let trim_scale = if combined > usable * covered(stroke) {
            (usable * covered(stroke)) / combined.max(1e-4)
        } else {
            1.0
        };
        let shaft_s0 = s_tip_pos + trim_s * trim_scale;
        let shaft_s1 = (e_tip_pos - trim_e * trim_scale).max(shaft_s0);
        let mut shaft_paths = Vec::with_capacity(1);
        if shaft_s1 > shaft_s0 + 1e-4 {
            let mut pb = PathBuilder::new();
            pb.move_to(p0.0 + ux * shaft_s0, p0.1 + uy * shaft_s0);
            pb.line_to(p0.0 + ux * shaft_s1, p0.1 + uy * shaft_s1);
            if let Some(p) = pb.finish() {
                shaft_paths.push(p);
            }
        }
        return Ok(BuiltConnector {
            shaft_paths,
            shaft_cap: if stroke.sleek {
                LineCap::Round
            } else {
                stroke.cap
            },
            shaft_join: if stroke.sleek {
                LineJoin::Round
            } else {
                stroke.join
            },
            pre_dashed: false,
            is_curved: false,
            head_blanks,
            head_fills,
            head_strokes,
            head_stroke_width: line.clamp(0.75, 64.0),
            head_stroke_join: head_join(stroke),
        });
    }

    let arc = flatten_connector(points, stroke.curve, detail);
    let total = arc.total_len();
    if total <= 1e-3 || !total.is_finite() {
        return Ok(BuiltConnector {
            shaft_paths: Vec::new(),
            shaft_cap: stroke.cap,
            shaft_join: stroke.join,
            pre_dashed: false,
            is_curved,
            head_blanks: [None, None],
            head_fills: Vec::new(),
            head_strokes: Vec::new(),
            head_stroke_width: stroke.width,
            head_stroke_join: head_join(stroke),
        });
    }

    // Pull start/end tips back to the outside edge of attached shape borders.
    let s_inset = (stroke.start_inset + stroke.start_space).clamp(0.0, total * 0.25);
    let e_inset = (stroke.end_inset + stroke.end_space).clamp(0.0, total * 0.25);
    let s_tip_pos = s_inset;
    let e_tip_pos = (total - e_inset).max(s_tip_pos + 0.5);
    let usable = (e_tip_pos - s_tip_pos).max(0.5);

    // Shrink arrowheads proportionally on very short connectors so a head never
    // reaches behind its own source (or collides with the opposite head).
    let raw_s = stroke.start_arrow.then(|| head_size(stroke, true));
    let raw_e = stroke.end_arrow.then(|| head_size(stroke, false));
    let head_scale = head_scale(stroke, raw_s, raw_e, usable);
    let line = head_line(stroke, head_scale);

    let mut head_blanks = [None, None];

    let mut head_fills = Vec::new();
    let mut head_strokes = Vec::new();

    let mut trim_s = 0.0f32;
    let mut start_head_backoff = 0.0f32;
    if let Some((raw_len, raw_wid)) = raw_s {
        let (len, wid) = (raw_len * head_scale, raw_wid * head_scale);
        let tip_pt = arc.sample_at(s_tip_pos);
        // Real curve chord direction where the shaft meets the head!
        let ref_pt = arc.sample_at((s_tip_pos + (len * 0.85).min(usable * 0.45)).min(e_tip_pos));
        let d = (tip_pt.0 - ref_pt.0).hypot(tip_pt.1 - ref_pt.1);
        if d > 1e-4 {
            let dir = ((tip_pt.0 - ref_pt.0) / d, (tip_pt.1 - ref_pt.1) / d);
            let tip = ArrowTip {
                tip: head_start(stroke, true, tip_pt, dir),
                dir,
                kind: stroke.start_kind,
                filled: stroke.start_fill,
                length: len,
                width: wid,
                sleek: stroke.sleek,
                start: true,
            };
            let (f, s) = build_head_paths(tip, line);
            head_blanks[0] = blank(&tip, line);
            head_fills.extend(f);
            head_strokes.extend(s);
            trim_s = line_end(stroke, true, len, line);
            start_head_backoff = (len - trim_s).max(0.0);
        }
    }

    let mut trim_e = 0.0f32;
    let mut end_head_backoff = 0.0f32;
    if let Some((raw_len, raw_wid)) = raw_e {
        let (len, wid) = (raw_len * head_scale, raw_wid * head_scale);
        let tip_pt = arc.sample_at(e_tip_pos);
        let ref_pt = arc.sample_at((e_tip_pos - (len * 0.85).min(usable * 0.45)).max(s_tip_pos));
        let d = (tip_pt.0 - ref_pt.0).hypot(tip_pt.1 - ref_pt.1);
        if d > 1e-4 {
            let dir = ((tip_pt.0 - ref_pt.0) / d, (tip_pt.1 - ref_pt.1) / d);
            let tip = ArrowTip {
                tip: head_start(stroke, false, tip_pt, dir),
                dir,
                kind: stroke.end_kind,
                filled: stroke.end_fill,
                length: len,
                width: wid,
                sleek: stroke.sleek,
                start: false,
            };
            let (f, s) = build_head_paths(tip, line);
            head_blanks[1] = blank(&tip, line);
            head_fills.extend(f);
            head_strokes.extend(s);
            trim_e = line_end(stroke, false, len, line);
            end_head_backoff = (len - trim_e).max(0.0);
        }
    }

    // Never trim away the entire shaft.
    let dash_pad_s = if is_dashed && stroke.sleek && !stroke.start_arrow && s_inset > 0.0 {
        stroke.width * 0.45
    } else {
        0.0
    };
    let dash_pad_e = if is_dashed && stroke.sleek && !stroke.end_arrow && e_inset > 0.0 {
        stroke.width * 0.45
    } else {
        0.0
    };
    let combined = trim_s + trim_e + dash_pad_s + dash_pad_e;
    let trim_scale = if combined > usable * covered(stroke) {
        (usable * covered(stroke)) / combined.max(1e-4)
    } else {
        1.0
    };
    let shaft_s0 = s_tip_pos + (trim_s + dash_pad_s) * trim_scale;
    let shaft_s1 = (e_tip_pos - (trim_e + dash_pad_e) * trim_scale).max(shaft_s0);

    let mut intervals = subtract_label_gap(&arc, shaft_s0, shaft_s1, stroke.label_gap);
    for gap in &stroke.gaps {
        intervals = intervals
            .iter()
            .flat_map(|&(a, b)| subtract_label_gap(&arc, a, b, Some(*gap)))
            .collect();
    }
    let jumps = jump_spans(&arc, stroke, &intervals);
    let intervals = cut_spans(intervals, &jumps);
    let mut shaft_paths = Vec::with_capacity(intervals.len().max(1));

    // SVG can express an unfitted, uninterrupted pattern directly. Use the
    // same full-length budget as raster output, including the solid fallback.
    let whole = stroke.label_gap.is_none() && stroke.gaps.is_empty() && jumps.is_empty();
    let native = native_dash && is_dashed && !stroke.sleek && whole;
    let mut pre_dashed = is_dashed;
    if native {
        let repeat = if stroke.dash.len().is_multiple_of(2) {
            1
        } else {
            2
        };
        let cycle = stroke.dash.iter().sum::<f32>() * repeat as f32;
        let count = ((shaft_s1 - shaft_s0) / cycle).ceil() + 2.;
        pre_dashed = count * (stroke.dash.len() * repeat / 2) as f32 > MAX_DASH_SUBPATHS as f32;
        let mut pb = PathBuilder::new();
        arc.push_slice(shaft_s0, shaft_s1, &mut pb);
        if let Some(path) = pb.finish() {
            shaft_paths.push(path);
        }
    } else if is_dashed {
        let mut pb = PathBuilder::new();
        if !stroke.sleek && !whole {
            let mut budget = MAX_DASH_SUBPATHS;
            // Keep imported draw.io dash phase continuous across label gaps.
            emit_fitted_dashes(
                &arc,
                shaft_s0,
                shaft_s1,
                stroke,
                DashEmitCfg {
                    ends_at_arrow: stroke.end_arrow,
                    head_base_backoff: end_head_backoff,
                    clip,
                    visible_sub: Some(&intervals),
                },
                &mut budget,
                &mut pb,
            );
        } else {
            let n_int = intervals.len();
            for (idx, &(a, b)) in intervals.iter().enumerate() {
                // Reserve work per interval before clipping so offscreen dashes
                // cannot change the fallback on the other side of a label.
                let mut budget = MAX_DASH_SUBPATHS / n_int;
                let ends_arrow = stroke.end_arrow && idx + 1 == n_int && (b - shaft_s1).abs() < 1.0;
                let backoff = if ends_arrow {
                    end_head_backoff
                } else if stroke.start_arrow && idx == 0 && (a - shaft_s0).abs() < 1.0 {
                    start_head_backoff
                } else {
                    0.0
                };
                emit_fitted_dashes(
                    &arc,
                    a,
                    b,
                    stroke,
                    DashEmitCfg {
                        ends_at_arrow: ends_arrow,
                        head_base_backoff: backoff,
                        clip,
                        visible_sub: None,
                    },
                    &mut budget,
                    &mut pb,
                );
            }
        }
        if let Some(p) = pb.finish() {
            shaft_paths.push(p);
        }
    } else if stroke.curve == ConnectorCurve::SmoothCubic && points.len() == 4 {
        // Emit true native vector cubic Bezier sub-path(s) with exact arc-length parameter mapping.
        for (a, b) in intervals {
            let t0 = arc.t_at(a).clamp(0.0, 0.99);
            let t1 = arc.t_at(b).clamp((t0 + 1e-4).min(1.0), 1.0);
            if let Some(p) = cubic_subpath(points[0], points[1], points[2], points[3], t0, t1) {
                shaft_paths.push(p);
            }
        }
    } else {
        for (a, b) in intervals {
            let mut pb = PathBuilder::new();
            arc.push_slice(a, b, &mut pb);
            if let Some(p) = pb.finish() {
                shaft_paths.push(p);
            }
        }
    }

    shaft_paths.extend(jumps.iter().filter_map(|j| jump_path(&arc, *j, stroke)));

    let shaft_cap = if stroke.sleek {
        LineCap::Round
    } else {
        stroke.cap
    };
    let shaft_join = if stroke.sleek {
        LineJoin::Round
    } else {
        stroke.join
    };

    Ok(BuiltConnector {
        shaft_paths,
        shaft_cap,
        shaft_join,
        pre_dashed,
        is_curved,
        head_blanks,
        head_fills,
        head_strokes,
        head_stroke_width: line.clamp(0.75, 64.0),
        head_stroke_join: head_join(stroke),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use usvg::tiny_skia_path::Point;

    /// The sharpest turn in the jump of such a line, in degrees, and its paths.
    fn jump_turn(stroke: &Stroke, points: &[(f32, f32)], over: (f32, f32)) -> (f32, Vec<Path>) {
        use usvg::tiny_skia_path::PathSegment::*;
        let stroke = Stroke {
            crossings: vec![over],
            ..stroke.clone()
        };
        let built = build_connector(points, &stroke).unwrap();
        let jump = built.shaft_paths.last().unwrap();
        // The direction at both ends of each segment.
        let mut ways: Vec<[(f32, f32); 2]> = Vec::new();
        let mut last = (0., 0.);
        let way = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0, b.1 - a.1);
        for segment in jump.segments() {
            match segment {
                MoveTo(p) => last = (p.x, p.y),
                LineTo(p) => {
                    let w = way(last, (p.x, p.y));
                    ways.push([w, w]);
                    last = (p.x, p.y);
                }
                CubicTo(a, b, c) => {
                    let end = way((b.x, b.y), (c.x, c.y));
                    ways.push([way(last, (a.x, a.y)), end]);
                    last = (c.x, c.y);
                }
                _ => unreachable!(),
            }
        }
        let most = ways
            .windows(2)
            .map(|pair| {
                let (a, b) = (pair[0][1], pair[1][0]);
                let (cross, dot) = (a.0 * b.1 - a.1 * b.0, a.0 * b.0 + a.1 * b.1);
                cross.atan2(dot).abs().to_degrees()
            })
            .fold(0., f32::max);
        (most, built.shaft_paths.clone())
    }

    /// The two ends of each jump on the line, and that the line meets them.
    fn jumps_meet_the_line(
        points: &[(f32, f32)],
        stroke: &Stroke,
        jumps: usize,
    ) -> Vec<[(f32, f32); 2]> {
        let built = build_connector(points, stroke).unwrap();
        let (line, arcs) = built.shaft_paths.split_at(built.shaft_paths.len() - jumps);
        let near = |a: Point, b: Point| (a.x - b.x).hypot(a.y - b.y) < 0.02;
        arcs.iter()
            .map(|arc| {
                let p = arc.points();
                let (from, to) = (p[1], p[p.len() - 2]);
                if stroke.dash.is_empty() {
                    let ends = |p: &Path| (p.points()[0], *p.points().last().unwrap());
                    assert!(line.iter().any(|p| near(ends(p).1, from)), "{from:?}");
                    assert!(line.iter().any(|p| near(ends(p).0, to)), "{to:?}");
                }
                [(from.x, from.y), (to.x, to.y)]
            })
            .collect()
    }

    #[test]
    fn a_soft_jump_keeps_to_its_own_part_of_the_line() {
        let stroke = |width, crossings: &[(f32, f32)]| Stroke {
            width,
            curve: ConnectorCurve::Rounded { radius: 10. },
            jump: Some(crate::Jump {
                kind: crate::JumpKind::Arc,
                size: 6.,
            }),
            crossings: crossings.to_vec(),
            ..Default::default()
        };
        let level = [(0., 0.), (200., 0.)];

        // Beside a corner: the turn ends before the line does turn. With a line
        // of 12 the jump is 28 long.
        let corner = [(0., 0.), (100., 0.), (100., 100.)];
        let [_, to] = jumps_meet_the_line(&corner, &stroke(12., &[(74., 0.)]), 1)[0];
        assert!((88. ..92.).contains(&to.0) && to.1 < 0.2, "{to:?}");
        let [_, to] = jumps_meet_the_line(&corner, &stroke(12., &[(40., 0.)]), 1)[0];
        assert!((to.0 - 61.).abs() < 0.1, "a whole turn: {to:?}");

        // Two close ones: each has less than half of what is between them.
        for gap in [0.05, 1., 4.] {
            let both = [(60., 0.), (60. + 14. + gap, 0.)];
            let ends = jumps_meet_the_line(&level, &stroke(5., &both), 2);
            assert!(ends[0][1].0 < ends[1][0].0, "{gap}: {ends:?}");
        }

        // As close to a head, and to a label, as a jump can be.
        let nearest = |stroke: &Stroke, from: usize, to: usize| {
            let pieces = |x: f32| {
                let stroke = Stroke {
                    crossings: vec![(x, 0.)],
                    ..stroke.clone()
                };
                (build_connector(&level, &stroke).unwrap(), stroke)
            };
            let usual = pieces(-50.).0.shaft_paths.len();
            (from..to)
                .rev()
                .map(|x| pieces(x as f32))
                .find(|(built, _)| built.shaft_paths.len() == usual + 2)
                .expect("a place for a jump")
                .1
        };
        let mut head = stroke(5., &[]);
        head.end_arrow = true;
        head.end_kind = Arrow::Triangle;
        let head = nearest(&head, 100, 200);
        let [_, to] = jumps_meet_the_line(&level, &head, 1)[0];
        assert!(to.0 < 200., "{to:?}");
        let mut label = stroke(5., &[]);
        label.label_gap = Some(Box2::new(89., -8., 30., 16.));
        let label = nearest(&label, 40, 89);
        let [_, to] = jumps_meet_the_line(&level, &label, 1)[0];
        assert!(to.0 < 89., "{to:?}");

        // No dash is under a jump.
        let mut dashed = stroke(5., &[(100., 0.)]);
        dashed.dash = vec![6., 4.];
        let [from, to] = jumps_meet_the_line(&level, &dashed, 1)[0];
        let dashes = build_connector(&level, &dashed).unwrap();
        let points = dashes.shaft_paths[0].points();
        assert!(points.len() > 10);
        let under = |x: f32| x > from.0 + 0.05 && x < to.0 - 0.05;
        assert!(!points.iter().any(|p| under(p.x)), "{from:?} {to:?}");

        // So thin that there is no turn: then nothing is cut off for one.
        let mut thin = stroke(0.15, &[(100., 0.)]);
        thin.jump = Some(crate::Jump {
            kind: crate::JumpKind::Arc,
            size: 2.,
        });
        let [from, to] = jumps_meet_the_line(&level, &thin, 1)[0];
        assert!((to.0 - from.0 - 0.3).abs() < 0.02, "{from:?} {to:?}");
    }

    #[test]
    fn a_line_turns_softly_onto_the_arc_of_a_jump() {
        let level = [(0., 0.), (200., 0.)];
        let steep = [(0., 200.), (60., 0.), (200., 0.)];
        for width in [0.75, 1., 2., 5., 12.] {
            for size in [6., 14.] {
                let stroke = |curve, sleek, kind| Stroke {
                    width,
                    curve,
                    sleek,
                    jump: Some(crate::Jump { kind, size }),
                    ..Default::default()
                };
                let arc = crate::JumpKind::Arc;
                for (curve, sleek) in [
                    (ConnectorCurve::Rounded { radius: 10. }, false),
                    (ConnectorCurve::Curved, false),
                    (ConnectorCurve::Straight, true),
                ] {
                    for (points, over) in [(&level[..], (100., 0.)), (&steep[..], (30., 100.))] {
                        let (turn, paths) = jump_turn(&stroke(curve, sleek, arc), points, over);
                        assert!(turn < 4., "{curve:?} {width} {size}: {turn} degrees");
                        // The line ends where the turn begins, and no corner of
                        // it is left behind.
                        assert_eq!(paths.len(), 3, "{curve:?} {width} {size}");
                        let (line, jump) = (paths[0].points(), paths[2].points());
                        let (a, b) = (line[line.len() - 1], jump[1]);
                        assert!((a.x - b.x).hypot(a.y - b.y) < 0.01, "{a:?} {b:?}");
                    }
                }
                // A connector with square corners keeps them, and so does a
                // jump with square corners.
                for (curve, kind) in [
                    (ConnectorCurve::Straight, arc),
                    (ConnectorCurve::Curved, crate::JumpKind::Sharp),
                ] {
                    let (turn, _) = jump_turn(&stroke(curve, false, kind), &level, (100., 0.));
                    assert!(turn > 60., "{curve:?} {kind:?}: {turn} degrees");
                }
            }
        }
    }

    #[test]
    fn smooth_cubic_s_curve_is_not_vertical_at_midpoint() {
        let a = (538.0, 219.0);
        let b = (664.0, 300.0);
        let [c1, c2] = curve_controls(a, b, false, false);
        let p_mid = eval_cubic(a, c1, c2, b, 0.5);
        let p_after = eval_cubic(a, c1, c2, b, 0.52);
        let dx = (p_after.0 - p_mid.0).abs();
        let dy = (p_after.1 - p_mid.1).abs();
        assert!(
            dx > dy * 0.4,
            "S-curve midpoint too vertical (pipe kink): dx={dx}, dy={dy}"
        );
    }

    #[test]
    fn relaxed_vertical_to_horizontal_curve_is_not_quarter_circle() {
        let a = (124.0, 88.0);
        let b = (332.0, 381.0);
        let [c1, c2] = curve_controls(a, b, true, false);
        let mid = eval_cubic(a, c1, c2, b, 0.5);
        // A quarter circle sits at x = 124 + 0.293*208 = 185.0; relaxed curve stays closer to diagonal (~198).
        assert!(
            mid.0 > 192.0,
            "V->H curve bulges like a quarter circle: mid={mid:?}"
        );
    }

    #[test]
    fn fitted_dashes_start_full_and_never_collide_with_head() {
        use usvg::tiny_skia_path::PathSegment;
        let stroke = Stroke {
            width: 2.0,
            dash: vec![6.0, 6.0],
            end_arrow: true,
            end_kind: Arrow::Block,
            sleek: true,
            ..Default::default()
        };
        let built = build_connector(&[(0.0, 50.0), (143.0, 50.0)], &stroke).unwrap();
        assert!(built.pre_dashed);
        assert_eq!(built.shaft_cap, LineCap::Round);
        assert_eq!(
            built.shaft_paths.len(),
            1,
            "all dashes must be batched into one combined Path"
        );
        let mut lens = Vec::new();
        let mut cur = (0.0f32, 0.0f32);
        let mut sub_len = 0.0f32;
        for seg in built.shaft_paths[0].segments() {
            match seg {
                PathSegment::MoveTo(p) => {
                    if sub_len > 0.0 {
                        lens.push(sub_len);
                    }
                    cur = (p.x, p.y);
                    sub_len = 0.0;
                }
                PathSegment::LineTo(p) => {
                    sub_len += (p.x - cur.0).hypot(p.y - cur.1);
                    cur = (p.x, p.y);
                }
                _ => {}
            }
        }
        if sub_len > 0.0 {
            lens.push(sub_len);
        }
        assert!(lens.len() >= 4, "expected >=4 dashes, got {lens:?}");
        let min_l = lens.iter().copied().fold(f32::INFINITY, f32::min);
        let max_l = lens.iter().copied().fold(0.0f32, f32::max);
        assert!(
            max_l <= min_l * 1.35 + 0.5,
            "uneven dash lengths (possible stub): {lens:?}"
        );
    }

    #[test]
    fn label_gap_cuts_clean_transparent_opening_in_shaft() {
        let stroke = Stroke {
            width: 2.0,
            end_arrow: true,
            sleek: true,
            label_gap: Some(Box2::new(80.0, 38.0, 40.0, 24.0)),
            ..Default::default()
        };
        let built = build_connector(&[(0.0, 50.0), (200.0, 50.0)], &stroke).unwrap();
        assert_eq!(
            built.shaft_paths.len(),
            2,
            "shaft must split into 2 segments around label gap"
        );
        assert!(built.shaft_paths[0].bounds().right() <= 81.0);
        assert!(built.shaft_paths[1].bounds().left() >= 119.0);
    }

    #[test]
    fn diamond_border_inset_accounts_for_sharp_vertex_miter() {
        let inset = border_inset(
            crate::edit::NodeKind::Diamond,
            Box2::new(664.0, 232.0, 164.0, 136.0),
            2.5,
            crate::edit::Port::West,
        );
        // Half-width is 1.25, miter factor hypot(164,136)/136 = 1.566 -> ~1.96px.
        assert!(
            inset > 1.8 && inset < 2.2,
            "unexpected diamond inset {inset}"
        );
    }

    #[test]
    fn sleek_head_dimensions_taper_from_6x45_at_2px_to_4x32_at_6px() {
        let mut s = Stroke {
            sleek: true,
            width: 2.0,
            ..Default::default()
        };
        let (l2, w2) = head_dimensions(Arrow::Block, None, &s);
        assert!((l2 - 12.0).abs() < 0.05 && (w2 - 9.0).abs() < 0.05);
        s.width = 6.0;
        let (l6, w6) = head_dimensions(Arrow::Block, None, &s);
        assert!((l6 - 24.0).abs() < 0.05 && (w6 - 19.2).abs() < 0.05);
    }

    #[test]
    fn a_moved_label_cuts_a_straight_line_too() {
        let stroke = Stroke {
            gaps: vec![Box2::new(80.0, 38.0, 40.0, 24.0)],
            ..Default::default()
        };
        let built = build_connector(&[(0.0, 50.0), (200.0, 50.0)], &stroke).unwrap();
        assert_eq!(built.shaft_paths.len(), 2);
    }

    #[test]
    fn a_label_as_long_as_its_line_is_not_struck_through() {
        let placed = place_edge_label(
            &[(0.0, 50.0), (44.0, 50.0)],
            &Stroke::default(),
            "Copy 2",
            14.0,
            &[],
            &[],
        );
        assert!(placed.short && placed.gap.is_some(), "{placed:?}");
    }

    #[test]
    fn short_link_label_moves_beside_line_when_gap_would_leave_under_60_percent() {
        let stroke = Stroke {
            width: 2.0,
            end_arrow: true,
            sleek: true,
            ..Default::default()
        };
        let obs = [
            Box2::new(0.0, 20.0, 60.0, 60.0),
            Box2::new(112.0, 20.0, 60.0, 60.0),
        ];
        // Short 52px link with label "Yes": gap (~34px) would eat >65% of ~44px shaft -> moves beside line!
        let placed = place_edge_label(
            &[(60.0, 50.0), (112.0, 50.0)],
            &stroke,
            "Yes",
            14.0,
            &obs,
            &[],
        );
        assert!(
            placed.gap.is_none(),
            "short link label must sit beside line, not eat >40% of line: {placed:?}"
        );
        assert!(
            (placed.center.1 - 50.0).abs() > 8.0,
            "label must offset away from line centerline: {placed:?}"
        );
        // Long 220px link with label "Yes": >80% remains visible -> centered with tight ~4px gap!
        let placed_long = place_edge_label(
            &[(60.0, 50.0), (280.0, 50.0)],
            &stroke,
            "Yes",
            14.0,
            &[],
            &[],
        );
        let gb = placed_long.gap.expect("long link must cut tight gap");
        assert!(
            (gb.w - placed_long.text_size.0 - 10.0).abs() < 1.0,
            "gap width should be tight ~4px+cap per side: gb={gb:?}, ts={:?}",
            placed_long.text_size
        );
    }
}
