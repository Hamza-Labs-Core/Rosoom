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
            crate::edit::Port::Center => 0.0,
        };
        return miter.min(half * 4.0);
    }
    if port == crate::edit::Port::Center {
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
    /// Filled arrowhead paths.
    pub head_fills: Vec<Path>,
    /// Stroked (open/hollow/ER) arrowhead paths.
    pub head_strokes: Vec<Path>,
    /// Stroke width for `head_strokes`.
    pub head_stroke_width: f32,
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

fn point_to_segment_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-6 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    (p.0 - (a.0 + dx * t)).hypot(p.1 - (a.1 + dy * t))
}

fn rect_hits_polyline(r: Box2, pts: &[(f32, f32)]) -> bool {
    if pts.len() < 2 {
        return false;
    }
    let expanded = Box2::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0);
    let center = r.center();
    let rad = (r.w * 0.5).hypot(r.h * 0.5) + 2.0;
    for w in pts.windows(2) {
        if expanded.contains(w[0].0, w[0].1) || expanded.contains(w[1].0, w[1].1) {
            return true;
        }
        if point_to_segment_dist(center, w[0], w[1]) < rad {
            // Subdivide segment coarsely to test box containment accurately.
            for k in 1..=8 {
                let t = k as f32 / 9.0;
                let x = w[0].0 + (w[1].0 - w[0].0) * t;
                let y = w[0].1 + (w[1].1 - w[0].1) * t;
                if expanded.contains(x, y) {
                    return true;
                }
            }
        }
    }
    false
}

/// Place an edge label using the single shared rule for viewer, editor, screen, PNG, SVG, and PDF:
/// - Tight transparent gap (~4 px between text and visible line end on every side) when centered.
/// - If cutting that gap would leave less than 60% of the visible shaft length, move the label
///   beside the line (`gap = None`), picking a side clear of node boxes and other connectors.
pub fn place_edge_label(
    points: &[(f32, f32)],
    stroke: &Stroke,
    text: &str,
    font_size: f32,
    obstacles: &[Box2],
    other_edges: &[Vec<(f32, f32)>],
) -> PlacedLabel {
    let (tw, th) = estimate_label_size(text, font_size);
    if points.len() < 2 {
        let p = points.first().copied().unwrap_or((0.0, 0.0));
        return PlacedLabel {
            center: p,
            gap: None,
            text_size: (tw, th),
        };
    }
    let arc = flatten_connector(points, stroke.curve);
    let total = arc.total_len();
    if total <= 1e-3 {
        return PlacedLabel {
            center: points[0],
            gap: None,
            text_size: (tw, th),
        };
    }

    let s_inset = stroke.start_inset.clamp(0.0, total * 0.25);
    let e_inset = stroke.end_inset.clamp(0.0, total * 0.25);
    let usable = (total - s_inset - e_inset).max(0.5);
    // Measure against the truly VISIBLE shaft (excluding arrowhead lengths, not just the buried tuck).
    let vis_trim_s = if stroke.start_arrow {
        head_dimensions(stroke.start_kind, stroke.start_size, stroke).0
    } else {
        0.0
    };
    let vis_trim_e = if stroke.end_arrow {
        head_dimensions(stroke.end_kind, stroke.end_size, stroke).0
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

    let mid_s = (shaft_s0 + shaft_s1) * 0.5;
    let mid = arc.sample_at(mid_s);

    // 4 px visual clearance between text and visible line end on every side (compensating for round cap half-width).
    let cap_comp = if stroke.sleek || !stroke.dash.is_empty() {
        stroke.width * 0.5
    } else {
        0.0
    };
    let pad = 4.0 + cap_comp;
    let gap_box = Box2::new(
        mid.0 - (tw * 0.5 + pad),
        mid.1 - (th * 0.5 + pad),
        tw + pad * 2.0,
        th + pad * 2.0,
    );

    let intervals = subtract_label_gap(&arc, shaft_s0, shaft_s1, Some(gap_box));
    let visible_len: f32 = intervals.iter().map(|&(a, b)| (b - a).max(0.0)).sum();

    // Imported draw.io files keep draw.io's centered label placement (matching draw.io even on
    // medium links like "HTTPS Request"); Rosoom-authored sleek edges move labels beside the line
    // whenever less than ~60% of the visible shaft would remain.
    let keep_on_line = if stroke.sleek {
        visible_len >= shaft_len * 0.62
    } else {
        visible_len >= shaft_len * 0.25
    };
    if stroke.width > 0.0 && shaft_len > 1.0 && keep_on_line {
        return PlacedLabel {
            center: mid,
            gap: Some(gap_box),
            text_size: (tw, th),
        };
    }

    // Short link (< 60% line would remain visible): place label cleanly beside the line,
    // never overlapping a box or another connector.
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

    let mut best_center = (mid.0 + nx * base_off, mid.1 + ny * base_off);
    let mut best_cost = f32::INFINITY;

    for s_shift in [0.0f32, -0.18, 0.18] {
        let base_pt = arc.sample_at((mid_s + shaft_len * s_shift).clamp(shaft_s0, shaft_s1));
        for side in [1.0f32, -1.0f32] {
            for mult in [1.0f32, 1.45f32] {
                let off = base_off * mult * side;
                let cand = (base_pt.0 + nx * off, base_pt.1 + ny * off);
                let lbox = Box2::new(
                    cand.0 - tw * 0.5 - 2.0,
                    cand.1 - th * 0.5 - 2.0,
                    tw + 4.0,
                    th + 4.0,
                );
                let mut cost = s_shift.abs() * 20.0 + (mult - 1.0) * 40.0;
                // Slight visual preference for placing above (smaller y) on ties.
                if cand.1 > base_pt.1 {
                    cost += 1.0;
                }
                for &obs in obstacles {
                    let area = rect_overlap_area(lbox, obs);
                    if area > 0.0 {
                        cost += 10_000.0 + area * 10.0;
                    }
                }
                for edge_pts in other_edges {
                    if rect_hits_polyline(lbox, edge_pts) {
                        cost += 1_500.0;
                    }
                }
                if rect_hits_polyline(
                    Box2::new(cand.0 - tw * 0.5, cand.1 - th * 0.5, tw, th),
                    &arc.pts,
                ) {
                    cost += 500.0;
                }
                if cost < best_cost {
                    best_cost = cost;
                    best_center = cand;
                }
            }
        }
    }

    PlacedLabel {
        center: best_center,
        gap: None,
        text_size: (tw, th),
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
        Arrow::Oval | Arrow::Box | Arrow::CirclePlus => {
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
        Arrow::HalfCircle => length * 0.50,
        Arrow::ErZeroToOne => length * 1.60,
        Arrow::ErZeroToMany => length * 1.70,
        Arrow::ErMany | Arrow::ErOneToMany => length * 0.95,
        Arrow::ErOne | Arrow::ErMandOne | Arrow::Cross | Arrow::Dash | Arrow::BaseDash => 0.0,
    }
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

    /// Extract the sub-polyline spanning arc length `[s0, s1]`.
    fn slice(&self, s0: f32, s1: f32) -> Vec<(f32, f32)> {
        let total = self.total_len();
        let a = s0.clamp(0.0, total);
        let b = s1.clamp(0.0, total);
        if b <= a + 1e-3 || self.pts.len() < 2 {
            return Vec::new();
        }
        let mut out = vec![self.sample_at(a)];
        for (&pt, &cs) in self.pts.iter().zip(&self.cum).skip(1) {
            if cs > a + 1e-3 && cs < b - 1e-3 {
                out.push(pt);
            }
        }
        out.push(self.sample_at(b));
        out
    }
}

fn flatten_connector(points: &[(f32, f32)], curve: ConnectorCurve) -> ArcCurve {
    match curve {
        ConnectorCurve::SmoothCubic if points.len() == 4 => {
            let (p0, p1, p2, p3) = (points[0], points[1], points[2], points[3]);
            let chord = (p3.0 - p0.0).hypot(p3.1 - p0.1)
                + (p1.0 - p0.0).hypot(p1.1 - p0.1)
                + (p2.0 - p1.0).hypot(p2.1 - p1.1)
                + (p3.0 - p2.0).hypot(p3.1 - p2.1);
            let steps = ((chord * 0.5).ceil() as usize).clamp(32, 256);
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
                    let steps = ((len * 0.5).ceil() as usize).clamp(12, 96);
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
                    let steps = ((d * 1.2).ceil() as usize).clamp(8, 24);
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

fn polyline_to_path(pts: &[(f32, f32)]) -> Option<Path> {
    if pts.len() < 2 {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for &(x, y) in &pts[1..] {
        pb.line_to(x, y);
    }
    pb.finish()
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
fn subtract_label_gap(arc: &ArcCurve, s0: f32, s1: f32, gap_box: Option<Box2>) -> Vec<(f32, f32)> {
    let Some(gb) = gap_box else {
        return vec![(s0, s1)];
    };
    if s1 <= s0 + 1.0 {
        return Vec::new();
    }
    // Sample finely to find the first and last arc-length positions inside `gb`.
    let samples = (((s1 - s0) * 1.0).ceil() as usize).clamp(24, 512);
    let mut first_in: Option<f32> = None;
    let mut last_in: Option<f32> = None;
    for i in 0..=samples {
        let s = s0 + (s1 - s0) * (i as f32 / samples as f32);
        let (x, y) = arc.sample_at(s);
        if gb.contains(x, y) {
            if first_in.is_none() {
                first_in = Some(s);
            }
            last_in = Some(s);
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

/// Emit fitted arc-length dashes along `arc` on `[s0, s1]` with round caps.
/// Guarantees:
/// - Even visual spacing around curves and bends.
/// - Starts with a full dash at `s0`.
/// - Ends cleanly: either with a full dash running cleanly into a filled head, or a clean full gap
///   before an open/hollow head or arrow base — NEVER a colliding half-dash blob!
fn emit_fitted_dashes(
    arc: &ArcCurve,
    s0: f32,
    s1: f32,
    stroke: &Stroke,
    ends_at_arrow: bool,
    head_base_backoff: f32,
    out: &mut Vec<Path>,
) {
    let span = s1 - s0;
    if span <= 0.5 || stroke.dash.is_empty() {
        return;
    }
    let w = stroke.width.max(0.5);
    let raw_d = stroke.dash[0].max(0.5);
    let raw_g = stroke.dash.get(1).copied().unwrap_or(raw_d).max(0.5);
    let is_dotted = raw_d <= w * 1.15 && raw_g >= raw_d * 1.5;

    // With round caps, each dash visually gains `+w` length and each gap loses `-w`.
    let (base_d, base_g) = if is_dotted {
        // Crisp circular dots: tiny stroke segment with round caps.
        (0.15f32, (raw_g + w * 1.1).max(w * 2.1))
    } else if stroke.sleek {
        // Sleek rounded dashes matching the approved design (~2.6w ink, ~2.2w clear gap).
        let vis_d = raw_d.clamp(w * 2.2, w * 4.5);
        let vis_g = raw_g.clamp(w * 2.0, w * 4.5);
        (
            (vis_d - w * 0.7).max(w * 1.1),
            (vis_g + w * 0.7).max(w * 2.4),
        )
    } else {
        // draw.io imported dashed lines: preserve visual dash/gap feel while using round caps.
        let d = (raw_d - w * 0.5).max(0.5);
        let g = (raw_g + w * 0.5).max(w * 1.5);
        (d, g)
    };

    let period = base_d + base_g;
    if span < base_d * 1.25 {
        if let Some(p) = polyline_to_path(&arc.slice(s0, s1)) {
            out.push(p);
        }
        return;
    }

    // Choose between:
    // (A) End with a full dash entering `s1`: N * d + (N - 1) * g = span
    // (B) When ending at an arrowhead, end with a clean gap right before the arrowhead base:
    //     N * (d + g) = span_to_base
    let n_dash_end = (((span + base_g) / period).round() as usize).max(1);
    let scale_dash_end = span / (n_dash_end as f32 * base_d + (n_dash_end - 1) as f32 * base_g);

    let use_gap_end = if ends_at_arrow && head_base_backoff > 0.0 && span > period * 1.4 {
        let span_base = (span - head_base_backoff).max(base_d);
        let n_gap = ((span_base / period).round() as usize).max(1);
        let scale_gap = span_base / (n_gap as f32 * period);
        // Prefer clean gap before arrowhead if it stays close to nominal pattern,
        // or if ending on a dash would squeeze/stretch more.
        (scale_gap - 1.0).abs() <= (scale_dash_end - 1.0).abs() + 0.08
    } else {
        false
    };

    let (n, d, g) = if use_gap_end {
        let span_base = (span - head_base_backoff).max(base_d);
        let n = ((span_base / period).round() as usize).max(1);
        let sc = span_base / (n as f32 * period);
        (n, (base_d * sc).max(0.15), (base_g * sc).max(w * 1.2))
    } else {
        let sc = scale_dash_end;
        (
            n_dash_end,
            (base_d * sc).max(0.15),
            (base_g * sc).max(w * 1.2),
        )
    };

    let mut pos = s0;
    for i in 0..n {
        let seg_end = if !use_gap_end && i + 1 == n {
            s1
        } else {
            (pos + d).min(s1)
        };
        if seg_end >= pos {
            let slice = if seg_end - pos < 0.35 {
                let p = arc.sample_at(pos);
                let q = arc.sample_at((pos + 0.25).min(arc.total_len()));
                vec![p, q]
            } else {
                arc.slice(pos, seg_end)
            };
            if let Some(path) = polyline_to_path(&slice) {
                out.push(path);
            }
        }
        pos += d + g;
        if pos >= s1 {
            break;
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

fn build_head_paths(tip: ArrowTip) -> (Option<Path>, Option<Path>) {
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
            let (cx, cy) = at_l(-0.5, 0.0);
            let mut pb = PathBuilder::new();
            if let Some(c) = PathBuilder::from_circle(cx, cy, l * 0.5) {
                pb.push_path(&c);
            }
            let (a0, a1) = (at_l(-0.95, 0.0), at_l(-0.05, 0.0));
            let (b0, b1) = (at_l(-0.5, -0.45), at_l(-0.5, 0.45));
            pb.move_to(a0.0, a0.1);
            pb.line_to(a1.0, a1.1);
            pb.move_to(b0.0, b0.1);
            pb.line_to(b1.0, b1.1);
            (None, pb.finish())
        }
        Arrow::HalfCircle => {
            let mut pb = PathBuilder::new();
            let (p0, p1) = (at_l(0.0, -0.5), at_l(0.0, 0.5));
            let (c0, c1) = (at_l(-0.65, -0.5), at_l(-0.65, 0.5));
            pb.move_to(p0.0, p0.1);
            pb.cubic_to(c0.0, c0.1, c1.0, c1.1, p1.0, p1.1);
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
            let (cx, cy) = at_l(-1.25, 0.0);
            if let Some(c) = PathBuilder::from_circle(cx, cy, l * 0.35) {
                pb.push_path(&c);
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
            let (cx, cy) = at_l(-1.32, 0.0);
            if let Some(c) = PathBuilder::from_circle(cx, cy, l * 0.35) {
                pb.push_path(&c);
            }
            (None, pb.finish())
        }
    }
}

/// Build the complete vector geometry (shafts / fitted dashes + arrowheads) for any connector.
pub fn build_connector(points: &[(f32, f32)], stroke: &Stroke) -> Result<BuiltConnector> {
    ensure!(points.len() >= 2, "connector endpoints");
    let arc = flatten_connector(points, stroke.curve);
    let total = arc.total_len();
    let is_curved = matches!(
        stroke.curve,
        ConnectorCurve::SmoothCubic | ConnectorCurve::Curved | ConnectorCurve::Rounded { .. }
    );
    if total <= 1e-3 {
        return Ok(BuiltConnector {
            shaft_paths: Vec::new(),
            shaft_cap: stroke.cap,
            shaft_join: stroke.join,
            pre_dashed: false,
            is_curved,
            head_fills: Vec::new(),
            head_strokes: Vec::new(),
            head_stroke_width: stroke.width,
        });
    }

    // Pull start/end tips back to the outside edge of attached shape borders.
    let s_inset = stroke.start_inset.clamp(0.0, total * 0.25);
    let e_inset = stroke.end_inset.clamp(0.0, total * 0.25);
    let s_tip_pos = s_inset;
    let e_tip_pos = (total - e_inset).max(s_tip_pos + 0.5);
    let usable = (e_tip_pos - s_tip_pos).max(0.5);

    let mut head_fills = Vec::new();
    let mut head_strokes = Vec::new();

    let mut trim_s = 0.0f32;
    let mut start_head_backoff = 0.0f32;
    if stroke.start_arrow {
        let (len, wid) = head_dimensions(stroke.start_kind, stroke.start_size, stroke);
        let tip_pt = arc.sample_at(s_tip_pos);
        // Real curve chord direction where the shaft meets the head!
        let ref_pt = arc.sample_at((s_tip_pos + (len * 0.85).min(usable * 0.45)).min(e_tip_pos));
        let d = (tip_pt.0 - ref_pt.0).hypot(tip_pt.1 - ref_pt.1);
        if d > 1e-4 {
            let dir = ((tip_pt.0 - ref_pt.0) / d, (tip_pt.1 - ref_pt.1) / d);
            let tip = ArrowTip {
                tip: tip_pt,
                dir,
                kind: stroke.start_kind,
                filled: stroke.start_fill,
                length: len,
                width: wid,
                sleek: stroke.sleek,
            };
            let (f, s) = build_head_paths(tip);
            head_fills.extend(f);
            head_strokes.extend(s);
            trim_s = shaft_trim(stroke.start_kind, stroke.start_fill, len, stroke.width);
            start_head_backoff = (len - trim_s).max(0.0);
        }
    }

    let mut trim_e = 0.0f32;
    let mut end_head_backoff = 0.0f32;
    if stroke.end_arrow {
        let (len, wid) = head_dimensions(stroke.end_kind, stroke.end_size, stroke);
        let tip_pt = arc.sample_at(e_tip_pos);
        let ref_pt = arc.sample_at((e_tip_pos - (len * 0.85).min(usable * 0.45)).max(s_tip_pos));
        let d = (tip_pt.0 - ref_pt.0).hypot(tip_pt.1 - ref_pt.1);
        if d > 1e-4 {
            let dir = ((tip_pt.0 - ref_pt.0) / d, (tip_pt.1 - ref_pt.1) / d);
            let tip = ArrowTip {
                tip: tip_pt,
                dir,
                kind: stroke.end_kind,
                filled: stroke.end_fill,
                length: len,
                width: wid,
                sleek: stroke.sleek,
            };
            let (f, s) = build_head_paths(tip);
            head_fills.extend(f);
            head_strokes.extend(s);
            trim_e = shaft_trim(stroke.end_kind, stroke.end_fill, len, stroke.width);
            end_head_backoff = (len - trim_e).max(0.0);
        }
    }

    // Never trim away the entire shaft.
    let is_dashed = !stroke.dash.is_empty();
    // For dashed lines without an arrow at an attached shape border, offset by ~0.45*w
    // so the round cap of the first/last dash kisses the outside of the border cleanly.
    let dash_pad_s = if is_dashed && !stroke.start_arrow && s_inset > 0.0 {
        stroke.width * 0.45
    } else {
        0.0
    };
    let dash_pad_e = if is_dashed && !stroke.end_arrow && e_inset > 0.0 {
        stroke.width * 0.45
    } else {
        0.0
    };
    let combined = trim_s + trim_e + dash_pad_s + dash_pad_e;
    let trim_scale = if combined > usable * 0.85 {
        (usable * 0.85) / combined.max(1e-4)
    } else {
        1.0
    };
    let shaft_s0 = s_tip_pos + (trim_s + dash_pad_s) * trim_scale;
    let shaft_s1 = (e_tip_pos - (trim_e + dash_pad_e) * trim_scale).max(shaft_s0);

    let intervals = subtract_label_gap(&arc, shaft_s0, shaft_s1, stroke.label_gap);
    let mut shaft_paths = Vec::new();

    if is_dashed {
        let n_int = intervals.len();
        for (idx, &(a, b)) in intervals.iter().enumerate() {
            let ends_arrow = stroke.end_arrow && idx + 1 == n_int && (b - shaft_s1).abs() < 1.0;
            let backoff = if ends_arrow {
                end_head_backoff
            } else if stroke.start_arrow && idx == 0 && (a - shaft_s0).abs() < 1.0 {
                start_head_backoff
            } else {
                0.0
            };
            emit_fitted_dashes(&arc, a, b, stroke, ends_arrow, backoff, &mut shaft_paths);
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
            if let Some(p) = polyline_to_path(&arc.slice(a, b)) {
                shaft_paths.push(p);
            }
        }
    }

    let shaft_cap = if is_dashed || stroke.sleek {
        LineCap::Round
    } else {
        stroke.cap
    };
    let shaft_join = if is_dashed || stroke.sleek {
        LineJoin::Round
    } else {
        stroke.join
    };

    Ok(BuiltConnector {
        shaft_paths,
        shaft_cap,
        shaft_join,
        pre_dashed: is_dashed,
        is_curved,
        head_fills,
        head_strokes,
        head_stroke_width: stroke.width.clamp(0.75, 64.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(built.shaft_paths.len() >= 4);
        // Every dash must have uniform positive length (no tiny squished stub!).
        let lens: Vec<f32> = built
            .shaft_paths
            .iter()
            .map(|p| p.bounds().width().hypot(p.bounds().height()))
            .collect();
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
