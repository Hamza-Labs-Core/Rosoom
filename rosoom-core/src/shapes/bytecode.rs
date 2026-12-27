// SPDX-License-Identifier: MPL-2.0
//! Compact `i8` vector bytecode interpreter shared by specialist shape libraries.
//! Keeping shape definitions as static `i8` tables keeps WASM binary size tiny
//! and avoids heap allocations during rendering.

use crate::{Box2, ConnectionSite, Fill, FillRule, PathBuilder, PresetPathFill, Shape, Stroke};

pub(super) const M: i8 = -101;
pub(super) const L: i8 = -102;
pub(super) const P: i8 = -103;
pub(super) const Z: i8 = -104;
pub(super) const R: i8 = -105;
pub(super) const O: i8 = -106;
pub(super) const A: i8 = -107;
pub(super) const Q: i8 = -108;
pub(super) const F: i8 = -110;
pub(super) const S: i8 = -111;
pub(super) const D: i8 = -112;
pub(super) const B: i8 = -113;
pub(super) const E: i8 = -114;
pub(super) const H: i8 = -115;

pub(super) const DEFAULT_FILL: Fill = Fill::Solid([213, 232, 250, 255]);

pub(super) fn push_oval(pb: &mut PathBuilder, cx: f32, cy: f32, rx: f32, ry: f32) {
    push_arc(pb, (cx, cy), (rx, ry), (0., 1.), true);
    pb.close();
}

/// Elliptical arc in turns clockwise from top (`0.0` = 12 o'clock, `0.25` = 3 o'clock).
fn push_arc(
    pb: &mut PathBuilder,
    (cx, cy): (f32, f32),
    (rx, ry): (f32, f32),
    (from, to): (f32, f32),
    move_first: bool,
) {
    use std::f32::consts::TAU;
    let steps = ((to - from).abs() * 4.).ceil().clamp(1., 8.);
    let step = (to - from) / steps * TAU;
    let k = 4. / 3. * (step / 4.).tan();
    for idx in 0..steps as usize {
        let s = from * TAU + step * idx as f32;
        let t = from * TAU + step * (idx + 1) as f32;
        let (ss, sc) = s.sin_cos();
        let (ts, tc) = t.sin_cos();
        if idx == 0 {
            let (sx, sy) = (cx + rx * ss, cy - ry * sc);
            if move_first {
                pb.move_to(sx, sy);
            } else {
                pb.line_to(sx, sy);
            }
        }
        pb.cubic_to(
            cx + rx * (ss + k * sc),
            cy - ry * (sc - k * ss),
            cx + rx * (ts - k * tc),
            cy - ry * (tc + k * ts),
            cx + rx * ts,
            cy - ry * tc,
        );
    }
}

pub(super) fn push_round_rect(pb: &mut PathBuilder, b: Box2, radius: f32) {
    let r = radius.clamp(0., (b.w * 0.5).min(b.h * 0.5).max(0.));
    let (x, y, u, v) = (b.x, b.y, b.x + b.w, b.y + b.h);
    if r <= 0.01 {
        pb.move_to(x, y);
        pb.line_to(u, y);
        pb.line_to(u, v);
        pb.line_to(x, v);
        pb.close();
        return;
    }
    const K: f32 = 0.552_284_8;
    let c = r * (1. - K);
    pb.move_to(x + r, y);
    pb.line_to(u - r, y);
    pb.cubic_to(u - c, y, u, y + c, u, y + r);
    pb.line_to(u, v - r);
    pb.cubic_to(u, v - c, u - c, v, u - r, v);
    pb.line_to(x + r, v);
    pb.cubic_to(x + c, v, x, v - c, x, v - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + c, x + c, y, x + r, y);
    pb.close();
}

pub(super) fn emit(
    layers: &mut Vec<Shape>,
    pb: &mut PathBuilder,
    role: PresetPathFill,
    rule: FillRule,
    fill: bool,
    stroke: Option<Stroke>,
) {
    let finished = std::mem::replace(pb, PathBuilder::new()).finish();
    if let Some(path) = finished {
        layers.push(Shape {
            role,
            rule,
            path,
            fill: fill.then_some(DEFAULT_FILL),
            stroke,
        });
    }
}

/// Execute compact `i8` geometry opcodes scaled into `b` (`0..=100` -> `b.x..=b.x+b.w`).
pub(super) fn exec(b: Box2, ops: &[i8], layers: &mut Vec<Shape>) {
    let px = |u: i8| b.x + b.w * f32::from(u) * 0.01;
    let py = |v: i8| b.y + b.h * f32::from(v) * 0.01;
    let mut pb = PathBuilder::new();
    let mut i = 0;
    while i < ops.len() {
        match ops[i] {
            M => {
                pb.move_to(px(ops[i + 1]), py(ops[i + 2]));
                i += 3;
            }
            L => {
                pb.line_to(px(ops[i + 1]), py(ops[i + 2]));
                i += 3;
            }
            Q => {
                pb.quad_to(
                    px(ops[i + 1]),
                    py(ops[i + 2]),
                    px(ops[i + 3]),
                    py(ops[i + 4]),
                );
                i += 5;
            }
            P | Z => {
                let closed = ops[i] == Z;
                let n = ops[i + 1] as usize;
                let pairs = ops[i + 2..i + 2 + 2 * n].as_chunks::<2>().0;
                for (k, &[u, v]) in pairs.iter().enumerate() {
                    if k == 0 {
                        pb.move_to(px(u), py(v));
                    } else {
                        pb.line_to(px(u), py(v));
                    }
                }
                if closed {
                    pb.close();
                }
                i += 2 + 2 * n;
            }
            R => {
                let (x, y) = (px(ops[i + 1]), py(ops[i + 2]));
                let (w, h) = (
                    b.w * f32::from(ops[i + 3]) * 0.01,
                    b.h * f32::from(ops[i + 4]) * 0.01,
                );
                pb.move_to(x, y);
                pb.line_to(x + w, y);
                pb.line_to(x + w, y + h);
                pb.line_to(x, y + h);
                pb.close();
                i += 5;
            }
            O => {
                push_oval(
                    &mut pb,
                    px(ops[i + 1]),
                    py(ops[i + 2]),
                    (b.w * f32::from(ops[i + 3]) * 0.01).abs(),
                    (b.h * f32::from(ops[i + 4]) * 0.01).abs(),
                );
                i += 5;
            }
            A => {
                push_arc(
                    &mut pb,
                    (px(ops[i + 1]), py(ops[i + 2])),
                    (
                        (b.w * f32::from(ops[i + 3]) * 0.01).abs(),
                        (b.h * f32::from(ops[i + 4]) * 0.01).abs(),
                    ),
                    (f32::from(ops[i + 5]) / 24., f32::from(ops[i + 6]) / 24.),
                    true,
                );
                i += 7;
            }
            F => {
                emit(
                    layers,
                    &mut pb,
                    PresetPathFill::Normal,
                    FillRule::Winding,
                    true,
                    Some(Stroke::default()),
                );
                i += 1;
            }
            E => {
                emit(
                    layers,
                    &mut pb,
                    PresetPathFill::Normal,
                    FillRule::EvenOdd,
                    true,
                    Some(Stroke::default()),
                );
                i += 1;
            }
            S => {
                emit(
                    layers,
                    &mut pb,
                    PresetPathFill::Normal,
                    FillRule::Winding,
                    false,
                    Some(Stroke::default()),
                );
                i += 1;
            }
            D => {
                emit(
                    layers,
                    &mut pb,
                    PresetPathFill::Darken,
                    FillRule::Winding,
                    false,
                    Some(Stroke::default()),
                );
                i += 1;
            }
            B => {
                emit(
                    layers,
                    &mut pb,
                    PresetPathFill::Lighten,
                    FillRule::Winding,
                    true,
                    None,
                );
                i += 1;
            }
            H => {
                let d = f32::from(ops[i + 1]).max(1.);
                emit(
                    layers,
                    &mut pb,
                    PresetPathFill::Normal,
                    FillRule::Winding,
                    false,
                    Some(Stroke {
                        dash: vec![d, d],
                        ..Stroke::default()
                    }),
                );
                i += 2;
            }
            _ => break,
        }
    }
}

/// Apply solid-ink (`Darken`) or paper-cutout (`Lighten`) styling after actual node stroke/fill is bound.
pub(crate) fn apply_role_ink(s: &mut Shape, dashed_indices: &[usize], index: usize) {
    if let Some(pen) = &mut s.stroke {
        if s.role == PresetPathFill::Darken {
            s.fill = Some(Fill::Solid(pen.color));
        }
        if dashed_indices.contains(&index) {
            let w = pen.width.max(1.);
            pen.dash = vec![3. * w, 2.5 * w];
        }
    } else if s.role == PresetPathFill::Lighten && s.fill.is_none() {
        s.fill = Some(Fill::Solid([255, 255, 255, 255]));
    }
}

pub(super) fn sites_from_ratios(b: Box2, pts: &[(f32, f32)]) -> Vec<ConnectionSite> {
    pts.iter()
        .map(|&(u, v)| {
            let (dx, dy) = (u - 0.5, v - 0.5);
            let degrees = if dx.abs() >= dy.abs() {
                if dx >= 0. { 0. } else { 180. }
            } else if dy >= 0. {
                90.
            } else {
                270.
            };
            ConnectionSite {
                x: b.x + u * b.w,
                y: b.y + v * b.h,
                degrees,
            }
        })
        .collect()
}

pub(super) fn format_points_style(pts: &[(f32, f32)]) -> String {
    let mut out = String::from("points=[");
    for (idx, &(x, y)) in pts.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let fmt = |v: f32| {
            let s = format!("{v:.2}");
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        };
        out.push_str(&format!("[{},{},0]", fmt(x), fmt(y)));
    }
    out.push_str("];");
    out
}
