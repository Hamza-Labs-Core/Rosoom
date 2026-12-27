// SPDX-License-Identifier: MPL-2.0
//! Story #120: Floor plans (`mxgraph.floorplan.*`) — walls with clean corner and
//! T-junction joining, doors and windows with swing arcs that align onto walls,
//! office/room furniture, and physical dimension/size lines (`m`, `cm`, `ft`, `in`)
//! with configurable page scale and optional Arabic-Indic digits (`٠-٩`).

use super::bytecode::{A, B, D, E, F, O, P, R, S, Z, apply_role_ink, emit, exec, push_round_rect};
use crate::{
    Box2, Color, Fill, FillRule, PathBuilder, PresetGeometry, PresetPathFill, Shape, Stroke, edit,
};
use anyhow::Result;

pub const WALL_FILL: Color = [83, 101, 124, 255];

/// Physical measurement unit for floor-plan dimension lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PlanUnit {
    #[default]
    Meter,
    Cm,
    Foot,
    Inch,
}

impl PlanUnit {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Meter => "m",
            Self::Cm => "cm",
            Self::Foot => "ft",
            Self::Inch => "in",
        }
    }

    pub fn arabic_symbol(self) -> &'static str {
        match self {
            Self::Meter => "م",
            Self::Cm => "سم",
            Self::Foot => "قدم",
            Self::Inch => "بوصة",
        }
    }

    pub fn from_symbol(s: &str) -> Self {
        match s.trim() {
            "cm" | "سم" => Self::Cm,
            "ft" | "قدم" => Self::Foot,
            "in" | "بوصة" => Self::Inch,
            _ => Self::Meter,
        }
    }

    pub fn from_meters(self, meters: f32) -> f32 {
        match self {
            Self::Meter => meters,
            Self::Cm => meters * 100.,
            Self::Foot => meters / 0.3048,
            Self::Inch => meters / 0.0254,
        }
    }
}

pub(crate) fn is_known(k: &str) -> bool {
    k.starts_with("mxgraph.floorplan.")
}

pub(crate) fn is_wall_key(k: &str) -> bool {
    matches!(
        k,
        "mxgraph.floorplan.wall"
            | "mxgraph.floorplan.wallCorner"
            | "mxgraph.floorplan.wallU"
            | "mxgraph.floorplan.room"
    )
}

pub(crate) fn is_opening_key(k: &str) -> bool {
    matches!(
        k,
        "mxgraph.floorplan.doorLeft"
            | "mxgraph.floorplan.doorRight"
            | "mxgraph.floorplan.doorDouble"
            | "mxgraph.floorplan.doorSliding"
            | "mxgraph.floorplan.doorAccordion"
            | "mxgraph.floorplan.doorBypass"
            | "mxgraph.floorplan.window"
            | "mxgraph.floorplan.windowBay"
            | "mxgraph.floorplan.windowGarden"
    )
}

pub(crate) fn is_dimension_key(k: &str) -> bool {
    matches!(
        k,
        "mxgraph.floorplan.dimension" | "mxgraph.floorplan.dimensionBottom"
    )
}

pub(crate) fn default_fill(k: &str) -> Option<Color> {
    if is_wall_key(k) {
        Some(WALL_FILL)
    } else if is_dimension_key(k) {
        None
    } else {
        None
    }
}

pub(crate) fn size(key: &str) -> Option<(f32, f32)> {
    Some(match key {
        "mxgraph.floorplan.wall" => (148., 10.),
        "mxgraph.floorplan.wallCorner" => (110., 110.),
        "mxgraph.floorplan.wallU" => (140., 110.),
        "mxgraph.floorplan.room" => (152., 116.),
        "mxgraph.floorplan.doorLeft" | "mxgraph.floorplan.doorRight" => (76., 76.),
        "mxgraph.floorplan.doorDouble" => (120., 68.),
        "mxgraph.floorplan.doorSliding" => (96., 14.),
        "mxgraph.floorplan.window" => (84., 10.),
        "mxgraph.floorplan.windowBay" => (100., 28.),
        "mxgraph.floorplan.desk" => (120., 60.),
        "mxgraph.floorplan.workstation" => (124., 104.),
        "mxgraph.floorplan.chair" => (40., 40.),
        "mxgraph.floorplan.office_chair" => (46., 44.),
        "mxgraph.floorplan.table" => (84., 84.),
        "mxgraph.floorplan.table_conference" => (156., 80.),
        "mxgraph.floorplan.couch" => (136., 58.),
        "mxgraph.floorplan.bookcase" => (110., 36.),
        "mxgraph.floorplan.stairs" => (120., 68.),
        "mxgraph.floorplan.spiral_stairs" => (88., 88.),
        "mxgraph.floorplan.elevator" => (80., 80.),
        "mxgraph.floorplan.plant" => (44., 44.),
        "mxgraph.floorplan.dimension" | "mxgraph.floorplan.dimensionBottom" => (148., 32.),
        _ => return None,
    })
}

fn wall_thickness(raw: &str, b: Box2) -> f32 {
    crate::formats::drawio::said(raw, "wallThickness")
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v > 0.)
        .unwrap_or(10.)
        .clamp(2., (b.w.min(b.h) * 0.45).max(2.))
}

/// Decompose a wall shape into axis-aligned wall bar rectangles in page coordinates.
pub(crate) fn wall_bars(raw: &str, b: Box2) -> Vec<Box2> {
    let k = super::key(raw);
    let t = wall_thickness(raw, b);
    match k {
        "mxgraph.floorplan.wall" => vec![b],
        "mxgraph.floorplan.wallCorner" => {
            vec![Box2::new(b.x, b.y, b.w, t), Box2::new(b.x, b.y, t, b.h)]
        }
        "mxgraph.floorplan.wallU" => vec![
            Box2::new(b.x, b.y, t, b.h),
            Box2::new(b.x, b.y, b.w, t),
            Box2::new(b.x + b.w - t, b.y, t, b.h),
        ],
        "mxgraph.floorplan.room" => vec![
            Box2::new(b.x, b.y, b.w, t),
            Box2::new(b.x, b.y + b.h - t, b.w, t),
            Box2::new(b.x, b.y, t, b.h),
            Box2::new(b.x + b.w - t, b.y, t, b.h),
        ],
        _ => Vec::new(),
    }
}

/// Compute seamless interior fill patches that heal internal stroke seams where two walls
/// meet at corners, T-junctions, cross-junctions, or butt joints on the same layer.
pub(crate) fn wall_seam_patches(walls: &[(Box2, &str, Color, f32)]) -> Vec<Shape> {
    if walls.len() < 2 {
        return Vec::new();
    }
    let mut bars: Vec<(usize, Box2, Color, f32)> = Vec::with_capacity(walls.len() * 2);
    for (idx, &(b, raw, fill, sw)) in walls.iter().enumerate() {
        for bar in wall_bars(raw, b) {
            bars.push((idx, bar, fill, sw));
        }
    }
    let mut patches = Vec::new();
    for i in 0..bars.len() {
        for j in (i + 1)..bars.len() {
            if bars[i].0 == bars[j].0 {
                continue;
            }
            let (_, a, fill, sw_a) = bars[i];
            let (_, c, _, sw_b) = bars[j];
            let pad = (sw_a.max(sw_b) * 0.6).clamp(0.6, 2.5);
            let x0 = a.x.max(c.x);
            let y0 = a.y.max(c.y);
            let x1 = (a.x + a.w).min(c.x + c.w);
            let y1 = (a.y + a.h).min(c.y + c.h);
            // Touching within `pad` along one axis and overlapping along the other axis.
            if x1 + pad < x0 || y1 + pad < y0 {
                continue;
            }
            let mut rx0 = x0.min(x1) - pad;
            let mut ry0 = y0.min(y1) - pad;
            let mut rx1 = x0.max(x1) + pad;
            let mut ry1 = y0.max(y1) + pad;
            // Clamp to the union interior so outer wall borders stay crisp!
            let inset = (sw_a.max(sw_b) * 0.55).max(0.5);
            let in_union = |px: f32, py: f32| {
                (px > a.x + inset
                    && px < a.x + a.w - inset
                    && py > a.y + inset
                    && py < a.y + a.h - inset)
                    || (px > c.x + inset
                        && px < c.x + c.w - inset
                        && py > c.y + inset
                        && py < c.y + c.h - inset)
            };
            let mid_x = (rx0 + rx1) * 0.5;
            let mid_y = (ry0 + ry1) * 0.5;
            if !in_union(rx0, mid_y) {
                rx0 = a.x.min(c.x) + inset;
            }
            if !in_union(rx1, mid_y) {
                rx1 = (a.x + a.w).max(c.x + c.w) - inset;
            }
            if !in_union(mid_x, ry0) {
                ry0 = a.y.min(c.y) + inset;
            }
            if !in_union(mid_x, ry1) {
                ry1 = (a.y + a.h).max(c.y + c.h) - inset;
            }
            if rx1 - rx0 > 0.5 && ry1 - ry0 > 0.5 {
                let mut pb = PathBuilder::new();
                pb.move_to(rx0, ry0);
                pb.line_to(rx1, ry0);
                pb.line_to(rx1, ry1);
                pb.line_to(rx0, ry1);
                pb.close();
                if let Some(path) = pb.finish() {
                    patches.push(Shape {
                        role: PresetPathFill::Normal,
                        rule: FillRule::Winding,
                        path,
                        fill: Some(Fill::Solid(fill)),
                        stroke: None,
                    });
                }
            }
        }
    }
    patches
}

/// Snap a newly placed or moved wall endpoint into a flush corner / T-junction,
/// or align a door/window onto a nearby horizontal or vertical wall.
pub(crate) fn snap_on_walls(
    style: &str,
    mut bounds: Box2,
    mut rot: f32,
    existing_walls: &[(u64, Box2, &str)],
) -> (Box2, f32, Option<u64>) {
    let k = super::key(style);
    if existing_walls.is_empty() {
        return (bounds, rot, None);
    }
    const REACH: f32 = 16.;
    if k == "mxgraph.floorplan.wall" && rot.abs() < 0.1 {
        let vertical = bounds.h > bounds.w;
        for &(wid, wb, wraw) in existing_walls {
            for bar in wall_bars(wraw, wb) {
                let bar_horiz = bar.w >= bar.h;
                if vertical && bar_horiz {
                    let cx = bounds.x + bounds.w * 0.5;
                    if cx >= bar.x - REACH && cx <= bar.x + bar.w + REACH {
                        if (bounds.y - (bar.y + bar.h)).abs() <= REACH
                            || (bounds.y - bar.y).abs() <= REACH
                        {
                            let bottom = bounds.y + bounds.h;
                            bounds.y = bar.y;
                            bounds.h = (bottom - bounds.y).max(bounds.w);
                            return (bounds, rot, Some(wid));
                        }
                        if ((bounds.y + bounds.h) - bar.y).abs() <= REACH
                            || ((bounds.y + bounds.h) - (bar.y + bar.h)).abs() <= REACH
                        {
                            bounds.h = ((bar.y + bar.h) - bounds.y).max(bounds.w);
                            return (bounds, rot, Some(wid));
                        }
                    }
                } else if !vertical && !bar_horiz {
                    let cy = bounds.y + bounds.h * 0.5;
                    if cy >= bar.y - REACH && cy <= bar.y + bar.h + REACH {
                        if (bounds.x - (bar.x + bar.w)).abs() <= REACH
                            || (bounds.x - bar.x).abs() <= REACH
                        {
                            let right = bounds.x + bounds.w;
                            bounds.x = bar.x;
                            bounds.w = (right - bounds.x).max(bounds.h);
                            return (bounds, rot, Some(wid));
                        }
                        if ((bounds.x + bounds.w) - bar.x).abs() <= REACH
                            || ((bounds.x + bounds.w) - (bar.x + bar.w)).abs() <= REACH
                        {
                            bounds.w = ((bar.x + bar.w) - bounds.x).max(bounds.h);
                            return (bounds, rot, Some(wid));
                        }
                    }
                }
            }
        }
        return (bounds, rot, None);
    }

    if is_opening_key(k) {
        let is_door =
            k.starts_with("mxgraph.floorplan.door") && k != "mxgraph.floorplan.doorSliding";
        let center = bounds.center();
        for &(wid, wb, wraw) in existing_walls {
            for bar in wall_bars(wraw, wb) {
                let bar_horiz = bar.w >= bar.h;
                if bar_horiz {
                    let wall_cy = bar.y + bar.h * 0.5;
                    let sill_y = if is_door {
                        bounds.y + bounds.h - bar.h * 0.5
                    } else {
                        center.1
                    };
                    let near_y = (sill_y - wall_cy).abs() <= REACH
                        || (bounds.y - wall_cy).abs() <= REACH
                        || (center.1 - wall_cy).abs() <= REACH;
                    if near_y && center.0 >= bar.x - 4. && center.0 <= bar.x + bar.w + 4. {
                        if (rot.abs() - 90.).abs() < 1. {
                            rot = 0.;
                        }
                        if is_door {
                            bounds.y = wall_cy + bar.h * 0.5 - bounds.h;
                        } else {
                            bounds.y = wall_cy - bounds.h * 0.5;
                        }
                        return (bounds, rot, Some(wid));
                    }
                } else {
                    let wall_cx = bar.x + bar.w * 0.5;
                    let near_x = (center.0 - wall_cx).abs() <= REACH + bounds.w * 0.5;
                    if near_x && center.1 >= bar.y - 4. && center.1 <= bar.y + bar.h + 4. {
                        if rot.abs() < 1. {
                            rot = 90.;
                        }
                        if is_door {
                            // When rotated +90 deg around center, local bottom (y = +h/2) maps to x = cx - h/2.
                            bounds.x = wall_cx - bar.w * 0.5 + bounds.h * 0.5 - bounds.w * 0.5;
                        } else {
                            bounds.x = wall_cx - bounds.w * 0.5;
                        }
                        return (bounds, rot, Some(wid));
                    }
                }
            }
        }
    }
    (bounds, rot, None)
}

/// Check if an already-placed door or window currently sits on any wall on the same layer.
pub(crate) fn find_wall_host(
    style: &str,
    bounds: Box2,
    rot: f32,
    existing_walls: &[(u64, Box2, &str)],
) -> Option<u64> {
    if !is_opening_key(super::key(style)) {
        return None;
    }
    let aabb = edit::rotated_aabb(bounds, rot);
    for &(wid, wb, wraw) in existing_walls {
        for bar in wall_bars(wraw, wb) {
            let x_overlap = aabb.x <= bar.x + bar.w + 2. && aabb.x + aabb.w + 2. >= bar.x;
            let y_overlap = aabb.y <= bar.y + bar.h + 2. && aabb.y + aabb.h + 2. >= bar.y;
            if x_overlap && y_overlap {
                return Some(wid);
            }
        }
    }
    None
}

/// Format a physical dimension string from a dimension shape's measured pixel span.
pub fn format_dimension_value(
    span_px: f32,
    plan_scale: f32,
    unit: PlanUnit,
    arabic_digits: bool,
) -> String {
    let scale = if plan_scale.is_finite() && plan_scale > 0. {
        plan_scale
    } else {
        100.
    };
    let meters = (span_px.max(0.)) / scale;
    let raw_val = unit.from_meters(meters);
    let rounded = (raw_val * 100.).round() / 100.;
    let formatted = format!("{rounded:.2}");
    let number = formatted.trim_end_matches('0').trim_end_matches('.');
    if arabic_digits {
        let mut out = String::with_capacity(number.len() * 2 + 8);
        for ch in number.chars() {
            match ch {
                '0'..='9' => {
                    out.push(char::from_u32('٠' as u32 + (ch as u32 - '0' as u32)).unwrap())
                }
                '.' => out.push('٫'),
                _ => out.push(ch),
            }
        }
        out.push(' ');
        out.push_str(unit.arabic_symbol());
        out
    } else {
        format!("{number} {}", unit.symbol())
    }
}

pub(crate) fn dimension_label_for(
    raw: &str,
    bounds: Box2,
    default_scale: f32,
    default_unit: PlanUnit,
    default_arabic: bool,
) -> Option<String> {
    let k = super::key(raw);
    if !is_dimension_key(k) {
        return None;
    }
    let get = |name: &str| crate::formats::drawio::said(raw, name);
    let vertical = matches!(get("direction"), Some("south" | "north"));
    let span = if vertical { bounds.h } else { bounds.w };
    let scale = get("dimScale")
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v > 0.)
        .unwrap_or(default_scale);
    let unit = get("dimUnit").map_or(default_unit, PlanUnit::from_symbol);
    let arabic = match get("arabicDigits") {
        Some("1") => true,
        Some("0") => false,
        _ => default_arabic,
    };
    Some(format_dimension_value(span, scale, unit, arabic))
}

pub(crate) fn draw(raw: &str, k: &str, b: Box2, g: &mut PresetGeometry) -> Result<bool> {
    let Some(suffix) = k.strip_prefix("mxgraph.floorplan.") else {
        return Ok(false);
    };
    g.layers.clear();
    let t = wall_thickness(raw, b);
    match suffix {
        "wall" => {
            exec(b, &[R, 0, 0, 100, 100, F], &mut g.layers);
        }
        "wallCorner" => {
            let mut pb = PathBuilder::new();
            let (x, y, w, h) = (b.x, b.y, b.w, b.h);
            pb.move_to(x, y);
            pb.line_to(x + w, y);
            pb.line_to(x + w, y + t);
            pb.line_to(x + t, y + t);
            pb.line_to(x + t, y + h);
            pb.line_to(x, y + h);
            pb.close();
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
        }
        "wallU" => {
            let mut pb = PathBuilder::new();
            let (x, y, w, h) = (b.x, b.y, b.w, b.h);
            pb.move_to(x, y);
            pb.line_to(x + w, y);
            pb.line_to(x + w, y + h);
            pb.line_to(x + w - t, y + h);
            pb.line_to(x + w - t, y + t);
            pb.line_to(x + t, y + t);
            pb.line_to(x + t, y + h);
            pb.line_to(x, y + h);
            pb.close();
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
        }
        "room" => {
            let mut pb = PathBuilder::new();
            let (x, y, w, h) = (b.x, b.y, b.w, b.h);
            pb.move_to(x, y);
            pb.line_to(x + w, y);
            pb.line_to(x + w, y + h);
            pb.line_to(x, y + h);
            pb.close();
            if w > 2. * t && h > 2. * t {
                pb.move_to(x + t, y + t);
                pb.line_to(x + w - t, y + t);
                pb.line_to(x + w - t, y + h - t);
                pb.line_to(x + t, y + h - t);
                pb.close();
            }
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::EvenOdd,
                true,
                Some(Stroke::default()),
            );
            g.text_rect = Box2::new(
                x + t + 4.,
                y + t + 4.,
                (w - 2. * t - 8.).max(4.),
                (h - 2. * t - 8.).max(4.),
            );
        }
        "doorLeft" => {
            exec(
                b,
                &[
                    R, 0, 86, 100, 14, B, R, 0, 0, 8, 94, F, A, 4, 94, 94, 94, 0, 6, S,
                ],
                &mut g.layers,
            );
        }
        "doorRight" => {
            exec(
                b,
                &[
                    R, 0, 86, 100, 14, B, R, 92, 0, 8, 94, F, A, 96, 94, 94, 94, 18, 24, S,
                ],
                &mut g.layers,
            );
        }
        "doorDouble" => {
            exec(
                b,
                &[
                    R, 0, 86, 100, 14, B, R, 0, 10, 6, 84, F, R, 94, 10, 6, 84, F, A, 4, 94, 46,
                    84, 0, 6, A, 96, 94, 46, 84, 18, 24, S,
                ],
                &mut g.layers,
            );
        }
        "doorSliding" | "doorAccordion" | "doorBypass" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 100, B, R, 0, 12, 56, 34, F, R, 44, 54, 56, 34, F, P, 2, 16, 72,
                    36, 72, P, 3, 28, 60, 38, 72, 28, 84, S,
                ],
                &mut g.layers,
            );
        }
        "window" | "windowGarden" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 100, B, R, 0, 0, 100, 100, S, R, 0, 0, 8, 100, F, R, 92, 0, 8,
                    100, F, P, 2, 8, 36, 92, 36, P, 2, 8, 64, 92, 64, S,
                ],
                &mut g.layers,
            );
        }
        "windowBay" => {
            exec(
                b,
                &[
                    Z, 6, 0, 100, 18, 0, 82, 0, 100, 100, 88, 100, 76, 26, L, 24, 26, L, 12, 100,
                    F, P, 4, 8, 92, 22, 14, 78, 14, 92, 92, S,
                ],
                &mut g.layers,
            );
        }
        "desk" => {
            let mut pb = PathBuilder::new();
            push_round_rect(&mut pb, b, 4.);
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            exec(
                b,
                &[P, 2, 4, 14, 96, 14, R, 68, 20, 26, 70, S],
                &mut g.layers,
            );
            g.text_rect = Box2::new(
                b.x + 6.,
                b.y + 10.,
                (b.w * 0.6).max(4.),
                (b.h - 16.).max(4.),
            );
        }
        "workstation" => {
            exec(
                b,
                &[
                    Z, 6, 0, 0, 100, 0, 100, 44, 44, 44, 44, 100, 0, 100, F, R, 12, 10, 34, 14, S,
                ],
                &mut g.layers,
            );
            g.text_rect = Box2::new(
                b.x + 6.,
                b.y + 18.,
                (b.w * 0.36).max(4.),
                (b.h * 0.24).max(4.),
            );
        }
        "chair" => {
            exec(
                b,
                &[R, 12, 22, 76, 72, F, R, 8, 4, 84, 18, F],
                &mut g.layers,
            );
        }
        "office_chair" => {
            let mut pb = PathBuilder::new();
            push_round_rect(
                &mut pb,
                Box2::new(b.x + b.w * 0.16, b.y + b.h * 0.2, b.w * 0.68, b.h * 0.72),
                b.w.min(b.h) * 0.22,
            );
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            exec(
                b,
                &[
                    R, 18, 4, 64, 16, F, R, 2, 30, 12, 46, F, R, 86, 30, 12, 46, F,
                ],
                &mut g.layers,
            );
        }
        "table" => {
            exec(
                b,
                &[O, 50, 50, 48, 48, F, O, 50, 50, 40, 40, S],
                &mut g.layers,
            );
        }
        "table_conference" => {
            let mut pb = PathBuilder::new();
            push_round_rect(&mut pb, b, b.h * 0.38);
            emit(
                &mut g.layers,
                &mut pb,
                PresetPathFill::Normal,
                FillRule::Winding,
                true,
                Some(Stroke::default()),
            );
            exec(b, &[R, 34, 40, 32, 20, S], &mut g.layers);
        }
        "couch" | "sofa" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 24, F, R, 0, 24, 14, 76, F, R, 86, 24, 14, 76, F, R, 14, 24, 36,
                    72, F, R, 50, 24, 36, 72, F,
                ],
                &mut g.layers,
            );
        }
        "bookcase" | "cabinet" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 100, F, P, 2, 50, 0, 50, 100, P, 2, 6, 16, 94, 16, P, 2, 42, 86,
                    46, 86, P, 2, 54, 86, 58, 86, S,
                ],
                &mut g.layers,
            );
        }
        "stairs" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 100, F, P, 2, 14, 0, 14, 100, P, 2, 28, 0, 28, 100, P, 2, 42, 0,
                    42, 100, P, 2, 56, 0, 56, 100, P, 2, 70, 0, 70, 100, P, 2, 84, 0, 84, 100, P,
                    2, 10, 50, 92, 50, P, 3, 78, 32, 92, 50, 78, 68, S, O, 10, 50, 4, 6, D,
                ],
                &mut g.layers,
            );
        }
        "spiral_stairs" => {
            exec(
                b,
                &[
                    O, 50, 50, 48, 48, F, P, 2, 50, 2, 50, 98, P, 2, 2, 50, 98, 50, P, 2, 16, 16,
                    84, 84, P, 2, 84, 16, 16, 84, A, 50, 50, 32, 32, 2, 14, S, O, 50, 50, 12, 12,
                    F,
                ],
                &mut g.layers,
            );
        }
        "elevator" => {
            exec(
                b,
                &[
                    R, 0, 0, 100, 100, F, R, 10, 10, 80, 80, P, 2, 10, 10, 90, 90, P, 2, 90, 10,
                    10, 90, S, R, 30, 92, 40, 8, B,
                ],
                &mut g.layers,
            );
        }
        "plant" => {
            exec(
                b,
                &[
                    O, 50, 22, 15, 20, O, 50, 78, 15, 20, O, 22, 50, 20, 15, O, 78, 50, 20, 15, F,
                    O, 50, 50, 16, 16, F,
                ],
                &mut g.layers,
            );
        }
        "dimension" | "dimensionBottom" => {
            let bottom = suffix == "dimensionBottom";
            let y = if bottom { 78 } else { 22 };
            exec(
                b,
                &[
                    P,
                    2,
                    0,
                    0,
                    0,
                    100,
                    P,
                    2,
                    100,
                    0,
                    100,
                    100,
                    P,
                    2,
                    0,
                    y,
                    100,
                    y,
                    S,
                    Z,
                    3,
                    0,
                    y,
                    8,
                    y - 14,
                    8,
                    y + 14,
                    Z,
                    3,
                    100,
                    y,
                    92,
                    y - 14,
                    92,
                    y + 14,
                    D,
                ],
                &mut g.layers,
            );
            g.text_rect = if bottom {
                Box2::new(b.x + 4., b.y, (b.w - 8.).max(4.), (b.h * 0.68).max(4.))
            } else {
                Box2::new(
                    b.x + 4.,
                    b.y + b.h * 0.32,
                    (b.w - 8.).max(4.),
                    (b.h * 0.68).max(4.),
                )
            };
        }
        _ => {
            exec(
                b,
                &[R, 0, 0, 100, 100, F, R, 8, 8, 84, 84, E],
                &mut g.layers,
            );
        }
    }
    Ok(true)
}

pub(crate) fn ink(k: &str, i: usize, s: &mut Shape) {
    if is_known(k) {
        apply_role_ink(s, &[], i);
    }
}

pub(crate) fn node_choices(raw: &str, rtl: bool) -> Vec<(String, String)> {
    let k = super::key(raw);
    if !is_dimension_key(k) {
        return Vec::new();
    }
    let name = |en: &str, ar: &str| if rtl { ar.to_owned() } else { en.to_owned() };
    let get = |key: &str| crate::formats::drawio::said(raw, key).unwrap_or("");
    let mut rows = vec![(
        name(
            "Dimension · Keep current style",
            "الأبعاد · إبقاء النمط الحالي",
        ),
        raw.to_owned(),
    )];
    for (unit, en, ar) in [
        ("m", "Unit · Meters (m)", "الوحدة · متر (م)"),
        ("cm", "Unit · Centimeters (cm)", "الوحدة · سنتيمتر (سم)"),
        ("ft", "Unit · Feet (ft)", "الوحدة · قدم"),
        ("in", "Unit · Inches (in)", "الوحدة · بوصة"),
    ] {
        let mut s = format!("{};", raw.trim_end_matches(';'));
        edit::set_style(&mut s, "dimUnit", Some(unit));
        rows.push((name(en, ar), s));
    }
    for (scale, en, ar) in [
        (
            "200",
            "Scale · 200 px = 1 m (1:20)",
            "المقياس · ٢٠٠ بكسل = ١ م",
        ),
        (
            "100",
            "Scale · 100 px = 1 m (1:50)",
            "المقياس · ١٠٠ بكسل = ١ م",
        ),
        (
            "50",
            "Scale · 50 px = 1 m (1:100)",
            "المقياس · ٥٠ بكسل = ١ م",
        ),
    ] {
        let mut s = format!("{};", raw.trim_end_matches(';'));
        edit::set_style(&mut s, "dimScale", Some(scale));
        rows.push((name(en, ar), s));
    }
    let mut toggle_ar = format!("{};", raw.trim_end_matches(';'));
    edit::set_style(
        &mut toggle_ar,
        "arabicDigits",
        Some(if get("arabicDigits") == "1" { "0" } else { "1" }),
    );
    rows.push((
        name(
            "Toggle Arabic-Indic digits (٠–٩)",
            "تبديل الأرقام العربية (٠–٩)",
        ),
        toggle_ar,
    ));
    rows
}
