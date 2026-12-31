// SPDX-License-Identifier: MPL-2.0
//! Reversible diagram editing session (`DiagramSession`), port-attached connectors,
//! z-order/alignment/grouping operations, and lowering to paintable [`crate::Document`].

use crate::refusal::Refusal;
use crate::{
    Align, Anchor, Box2, Color, ConnectorCurve, Document, INK, Item, Page, Stroke, TextBox,
    Transform,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, VecDeque},
};

/// Resolve automatic direction from the first alphabetic character.
pub fn label_rtl(direction: Option<bool>, text: &str) -> bool {
    direction.unwrap_or_else(|| {
        text.chars()
            .find(|c| c.is_alphabetic())
            .is_some_and(|c| matches!(c as u32, 0x0590..=0x08ff|0xfb1d..=0xfdff|0xfe70..=0xfeff))
    })
}

/// Maximum undo/redo snapshots retained per session.
pub const MAX_UNDO_STEPS: usize = 128;
/// Maximum cumulative memory retained across undo + redo history (64 MiB).
pub const MAX_HISTORY_BYTES: usize = 64 * 1024 * 1024;
/// Maximum pages allowed per diagram (matches Rosoom `.drawio` reader cap of 64).
pub const MAX_PAGES: usize = 64;
/// Combined shapes, connectors and extra layers. Leave room to add to a 20,000-shape page.
pub const MAX_CELLS_PER_PAGE: usize = 24_000;
/// Maximum nodes per page.
pub const MAX_NODES_PER_PAGE: usize = MAX_CELLS_PER_PAGE;
/// Maximum edges per page.
pub const MAX_EDGES_PER_PAGE: usize = MAX_CELLS_PER_PAGE;
/// Maximum UTF-8 bytes permitted in a single node or edge label (matches Rosoom reader 4,096-byte cap).
pub const MAX_LABEL_BYTES: usize = 4_096;
/// Maximum aggregate text bytes across all labels and page names in a session.
pub const MAX_SESSION_TEXT_BYTES: usize = 1024 * 1024;
/// Maximum canvas coordinate extent (CSS px).
pub const MAX_COORD: f32 = 50_000.0;

/// Built-in diagram node geometry kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Rectangle,
    RoundedRect,
    Ellipse,
    Diamond,
    Cylinder,
    Parallelogram,
    TextBox,
}

impl NodeKind {
    pub fn preset_name(self) -> &'static str {
        match self {
            Self::Rectangle | Self::TextBox => "rect",
            Self::RoundedRect => "roundRect",
            Self::Ellipse => "ellipse",
            Self::Diamond => "diamond",
            Self::Cylinder => "can",
            Self::Parallelogram => "parallelogram",
        }
    }

    pub fn drawio_style(self) -> &'static str {
        match self {
            Self::Rectangle => "rounded=0;whiteSpace=wrap;html=0;",
            Self::RoundedRect => "rounded=1;whiteSpace=wrap;html=0;",
            Self::Ellipse => "ellipse;whiteSpace=wrap;html=0;",
            Self::Diamond => "rhombus;whiteSpace=wrap;html=0;",
            Self::Cylinder => "shape=cylinder3;whiteSpace=wrap;html=0;",
            Self::Parallelogram => "shape=parallelogram;whiteSpace=wrap;html=0;",
            Self::TextBox => "text;html=0;align=center;verticalAlign=middle;whiteSpace=wrap;",
        }
    }

    /// The same for a shape that a file has without a style: nothing there says
    /// that its lines are broken.
    pub(crate) fn filed_style(self) -> &'static str {
        match self {
            Self::Rectangle => "rounded=0;html=0;",
            Self::RoundedRect => "rounded=1;html=0;",
            Self::Ellipse => "ellipse;html=0;",
            Self::Diamond => "rhombus;html=0;",
            Self::Cylinder => "shape=cylinder3;html=0;",
            Self::Parallelogram => "shape=parallelogram;html=0;",
            Self::TextBox => "text;html=0;align=center;verticalAlign=middle;",
        }
    }
}

/// Anchor port on a [`DiagramNode`] where connectors attach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Port {
    North,
    South,
    East,
    West,
    Center,
    /// Anywhere on the border, wherever the connector meets it.
    Floating,
    /// Exact f32 bits for arbitrary normalized draw.io anchors.
    Fraction(u32, u32),
}

impl Port {
    pub fn anchor_point(self, b: Box2) -> (f32, f32) {
        match self {
            Self::North => (b.x + b.w * 0.5, b.y),
            Self::South => (b.x + b.w * 0.5, b.y + b.h),
            Self::East => (b.x + b.w, b.y + b.h * 0.5),
            Self::West => (b.x, b.y + b.h * 0.5),
            Self::Center | Self::Floating => b.center(),
            Self::Fraction(x, y) => (b.x + f32::from_bits(x) * b.w, b.y + f32::from_bits(y) * b.h),
        }
    }

    /// Anchor point taking the node's rotation around its center into account.
    pub fn anchor_on_node(self, node: &DiagramNode) -> (f32, f32) {
        let pt = self.anchor_point(node.bounds);
        if node.rotation_deg.abs() > 0.01 {
            rotate_point(pt, node.bounds.center(), node.rotation_deg)
        } else {
            pt
        }
    }

    /// Normalized `(x, y)` constraint coordinates in `[0, 1]` for `.drawio` `exitX`/`exitY`/`entryX`/`entryY`.
    pub fn drawio_ratio(self) -> (f32, f32) {
        match self {
            Self::North => (0.5, 0.0),
            Self::South => (0.5, 1.0),
            Self::East => (1.0, 0.5),
            Self::West => (0.0, 0.5),
            Self::Center | Self::Floating => (0.5, 0.5),
            Self::Fraction(x, y) => (f32::from_bits(x), f32::from_bits(y)),
        }
    }

    /// The port at a place in the box, given in parts of it.
    pub(crate) fn at(x: f32, y: f32) -> Self {
        match (x, y) {
            (0.5, 0.) => Self::North,
            (0.5, 1.) => Self::South,
            (0., 0.5) => Self::West,
            (1., 0.5) => Self::East,
            (0.5, 0.5) => Self::Center,
            _ => Self::Fraction(x.to_bits(), y.to_bits()),
        }
    }

    pub fn is_vertical(self) -> bool {
        match self {
            Self::North | Self::South => true,
            Self::Fraction(..) => {
                let (x, y) = self.drawio_ratio();
                (y == 0. || y == 1.) && x > 0. && x < 1.
            }
            _ => false,
        }
    }
}

pub(crate) fn rotate_point(pt: (f32, f32), center: (f32, f32), deg: f32) -> (f32, f32) {
    let rad = deg.to_radians();
    let (s, c) = rad.sin_cos();
    let dx = pt.0 - center.0;
    let dy = pt.1 - center.1;
    (center.0 + dx * c - dy * s, center.1 + dx * s + dy * c)
}

/// Cardinal outward normal direction for an attached port after node rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PortDir {
    East,
    West,
    South,
    North,
}

impl PortDir {
    fn leaves_forward(self, dx: f32, dy: f32) -> bool {
        match self {
            Self::East => dx > 1e-2 && dy.abs() <= 1e-2,
            Self::West => dx < -1e-2 && dy.abs() <= 1e-2,
            Self::South => dy > 1e-2 && dx.abs() <= 1e-2,
            Self::North => dy < -1e-2 && dx.abs() <= 1e-2,
        }
    }

    fn enters_forward(self, dx: f32, dy: f32) -> bool {
        // Entering port `self` from outside means approaching opposite its outward normal.
        self.leaves_forward(-dx, -dy)
    }
}

/// Determine the signed cardinal outward normal for a normalized port `(rx, ry)` in `[0, 1]^2`
/// on a node rotated by `rot_deg`, or `None` for centered/unconstrained ports.
pub(crate) fn port_exit_dir(rx: f32, ry: f32, rot_deg: f32) -> Option<PortDir> {
    let dx = rx - 0.5;
    let dy = ry - 0.5;
    if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
        return None;
    }
    let rad = rot_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let nx = dx * c - dy * s;
    let ny = dx * s + dy * c;
    if nx.abs() >= ny.abs() {
        Some(if nx >= 0.0 {
            PortDir::East
        } else {
            PortDir::West
        })
    } else {
        Some(if ny >= 0.0 {
            PortDir::South
        } else {
            PortDir::North
        })
    }
}

/// Axis-aligned bounding box enclosing `b` after rotating by `rot_deg` around its center.
pub fn rotated_aabb(b: Box2, rot_deg: f32) -> Box2 {
    if rot_deg.abs() <= 0.01 {
        return b;
    }
    let c = b.center();
    let corners = [
        rotate_point((b.x, b.y), c, rot_deg),
        rotate_point((b.x + b.w, b.y), c, rot_deg),
        rotate_point((b.x + b.w, b.y + b.h), c, rot_deg),
        rotate_point((b.x, b.y + b.h), c, rot_deg),
    ];
    let min_x = corners.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
    let max_x = corners
        .iter()
        .map(|p| p.0)
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = corners.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
    let max_y = corners
        .iter()
        .map(|p| p.1)
        .fold(f32::NEG_INFINITY, f32::max);
    Box2::new(
        min_x,
        min_y,
        (max_x - min_x).max(1.0),
        (max_y - min_y).max(1.0),
    )
}

fn segment_clears_box(a: (f32, f32), b: (f32, f32), r: Box2) -> bool {
    const EPS: f32 = 0.25;
    let min_x = a.0.min(b.0);
    let max_x = a.0.max(b.0);
    let min_y = a.1.min(b.1);
    let max_y = a.1.max(b.1);
    if (a.1 - b.1).abs() <= 1e-2 {
        let y_in = a.1 > r.y + EPS && a.1 < r.y + r.h - EPS;
        let x_overlap = max_x > r.x + EPS && min_x < r.x + r.w - EPS;
        !(y_in && x_overlap)
    } else if (a.0 - b.0).abs() <= 1e-2 {
        let x_in = a.0 > r.x + EPS && a.0 < r.x + r.w - EPS;
        let y_overlap = max_y > r.y + EPS && min_y < r.y + r.h - EPS;
        !(x_in && y_overlap)
    } else {
        true
    }
}

fn simplify_orthogonal(s: (f32, f32), e: (f32, f32), mids: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    let mut full = Vec::with_capacity(mids.len() + 2);
    full.push(s);
    for pt in mids.into_iter().chain([e]) {
        if let Some(&last) = full.last()
            && ((pt.0 - last.0).abs() > 1e-3 || (pt.1 - last.1).abs() > 1e-3)
        {
            full.push(pt);
        }
    }
    // Collapse consecutive collinear points (keeping only true corners).
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(full.len());
    for pt in full {
        while out.len() >= 2 {
            let a = out[out.len() - 2];
            let b = out[out.len() - 1];
            let v1 = (b.0 - a.0, b.1 - a.1);
            let v2 = (pt.0 - b.0, pt.1 - b.1);
            let cross = (v1.0 * v2.1 - v1.1 * v2.0).abs();
            let dot = v1.0 * v2.0 + v1.1 * v2.1;
            if cross <= 1e-2 && dot >= 0.0 {
                out.pop();
            } else {
                break;
            }
        }
        out.push(pt);
    }
    if out.len() <= 2 {
        Vec::new()
    } else {
        out[1..out.len() - 1].to_vec()
    }
}

fn has_reversal(pts: &[(f32, f32)]) -> bool {
    for w in pts.windows(3) {
        let v1 = (w[1].0 - w[0].0, w[1].1 - w[0].1);
        let v2 = (w[2].0 - w[1].0, w[2].1 - w[1].1);
        let dot = v1.0 * v2.0 + v1.1 * v2.1;
        let cross = (v1.0 * v2.1 - v1.1 * v2.0).abs();
        if cross <= 1e-2 && dot < -1e-2 {
            return true;
        }
    }
    false
}

fn route_is_clean(
    s: (f32, f32),
    e: (f32, f32),
    mids: &[(f32, f32)],
    start_dir: Option<PortDir>,
    end_dir: Option<PortDir>,
    start_box: Option<Box2>,
    end_box: Option<Box2>,
) -> bool {
    let mut pts = Vec::with_capacity(mids.len() + 2);
    pts.push(s);
    pts.extend_from_slice(mids);
    pts.push(e);
    if pts.len() < 2 || has_reversal(&pts) {
        return false;
    }
    if let Some(sd) = start_dir {
        let (dx, dy) = (pts[1].0 - pts[0].0, pts[1].1 - pts[0].1);
        if !sd.leaves_forward(dx, dy) {
            return false;
        }
    }
    if let Some(ed) = end_dir {
        let n = pts.len();
        let (dx, dy) = (pts[n - 1].0 - pts[n - 2].0, pts[n - 1].1 - pts[n - 2].1);
        if !ed.enters_forward(dx, dy) {
            return false;
        }
    }
    for (idx, seg) in pts.windows(2).enumerate() {
        let seg_dx = (seg[1].0 - seg[0].0).abs();
        let seg_dy = (seg[1].1 - seg[0].1).abs();
        if seg_dx > 1e-2 && seg_dy > 1e-2 {
            return false;
        }
        let is_first = idx == 0;
        let is_last = idx + 2 == pts.len();
        if (!is_first && start_box.is_some_and(|b| !segment_clears_box(seg[0], seg[1], b)))
            || (!is_last && end_box.is_some_and(|b| !segment_clears_box(seg[0], seg[1], b)))
        {
            return false;
        }
    }
    true
}

fn outward_stub_point(
    pt: (f32, f32),
    dir: PortDir,
    own_box: Option<Box2>,
    other_box: Option<Box2>,
    stub: f32,
) -> (f32, f32) {
    const EPS: f32 = 0.25;
    match dir {
        PortDir::East => {
            let edge = own_box.map_or(pt.0, |b| (b.x + b.w).max(pt.0));
            let mut x = edge + stub;
            if let Some(ob) = other_box
                && pt.1 > ob.y + EPS
                && pt.1 < ob.y + ob.h - EPS
                && ob.x > edge
            {
                let mid = (edge + ob.x) * 0.5;
                if x > mid {
                    x = mid;
                }
            }
            (x, pt.1)
        }
        PortDir::West => {
            let edge = own_box.map_or(pt.0, |b| b.x.min(pt.0));
            let mut x = edge - stub;
            if let Some(ob) = other_box {
                let ob_r = ob.x + ob.w;
                if pt.1 > ob.y + EPS && pt.1 < ob.y + ob.h - EPS && ob_r < edge {
                    let mid = (edge + ob_r) * 0.5;
                    if x < mid {
                        x = mid;
                    }
                }
            }
            (x, pt.1)
        }
        PortDir::South => {
            let edge = own_box.map_or(pt.1, |b| (b.y + b.h).max(pt.1));
            let mut y = edge + stub;
            if let Some(ob) = other_box
                && pt.0 > ob.x + EPS
                && pt.0 < ob.x + ob.w - EPS
                && ob.y > edge
            {
                let mid = (edge + ob.y) * 0.5;
                if y > mid {
                    y = mid;
                }
            }
            (pt.0, y)
        }
        PortDir::North => {
            let edge = own_box.map_or(pt.1, |b| b.y.min(pt.1));
            let mut y = edge - stub;
            if let Some(ob) = other_box {
                let ob_b = ob.y + ob.h;
                if pt.0 > ob.x + EPS && pt.0 < ob.x + ob.w - EPS && ob_b < edge {
                    let mid = (edge + ob_b) * 0.5;
                    if y < mid {
                        y = mid;
                    }
                }
            }
            (pt.0, y)
        }
    }
}

fn dir_index(d: PortDir) -> usize {
    match d {
        PortDir::East => 0,
        PortDir::West => 1,
        PortDir::South => 2,
        PortDir::North => 3,
    }
}

fn dir_from_index(idx: usize) -> PortDir {
    match idx {
        0 => PortDir::East,
        1 => PortDir::West,
        2 => PortDir::South,
        _ => PortDir::North,
    }
}

fn opposite_dir(d: PortDir) -> PortDir {
    match d {
        PortDir::East => PortDir::West,
        PortDir::West => PortDir::East,
        PortDir::South => PortDir::North,
        PortDir::North => PortDir::South,
    }
}

/// Compute intermediate orthogonal elbow points between `s` and `e`, preserving signed port
/// normal directions and routing strictly outside endpoint AABBs with zero reversals or crossings.
pub(crate) fn orthogonal_elbows(
    s: (f32, f32),
    e: (f32, f32),
    start_dir: Option<PortDir>,
    end_dir: Option<PortDir>,
    start_box: Option<Box2>,
    end_box: Option<Box2>,
) -> Vec<(f32, f32)> {
    const STUB: f32 = 24.0;
    const BEND_PENALTY: f32 = 12.0;
    const ALL_DIRS: [PortDir; 4] = [PortDir::East, PortDir::West, PortDir::South, PortDir::North];

    // 1. Fast path: try clean direct 1-elbow (L) and 2-elbow (Z) candidates first.
    let mid_x = (s.0 + e.0) * 0.5;
    let mid_y = (s.1 + e.1) * 0.5;
    for i in 0..4 {
        let cand = match i {
            0 => vec![(e.0, s.1)],
            1 => vec![(s.0, e.1)],
            2 => vec![(mid_x, s.1), (mid_x, e.1)],
            _ => vec![(s.0, mid_y), (e.0, mid_y)],
        };
        let simp = simplify_orthogonal(s, e, cand);
        if route_is_clean(s, e, &simp, start_dir, end_dir, start_box, end_box) {
            return simp;
        }
    }

    // 2. Build terminal escape/approach candidates (including all 4 cardinal escapes for Center ports).
    let start_entries: Vec<((f32, f32), Option<PortDir>, f32)> = match start_dir {
        Some(d) => {
            let s1 = outward_stub_point(s, d, start_box, end_box, STUB);
            let len = (s1.0 - s.0).abs() + (s1.1 - s.1).abs();
            vec![(s1, Some(d), len)]
        }
        None if start_box.is_some() => ALL_DIRS
            .into_iter()
            .filter_map(|d| {
                let s1 = outward_stub_point(s, d, start_box, end_box, STUB);
                if end_box.is_none_or(|eb| segment_clears_box(s, s1, eb)) {
                    let len = (s1.0 - s.0).abs() + (s1.1 - s.1).abs();
                    Some((s1, Some(d), len))
                } else {
                    None
                }
            })
            .collect(),
        None => vec![(s, None, 0.0)],
    };
    let end_entries: Vec<((f32, f32), Option<PortDir>, f32)> = match end_dir {
        Some(d) => {
            let e1 = outward_stub_point(e, d, end_box, start_box, STUB);
            let len = (e1.0 - e.0).abs() + (e1.1 - e.1).abs();
            vec![(e1, Some(d), len)]
        }
        None if end_box.is_some() => ALL_DIRS
            .into_iter()
            .filter_map(|d| {
                let e1 = outward_stub_point(e, d, end_box, start_box, STUB);
                if start_box.is_none_or(|sb| segment_clears_box(e1, e, sb)) {
                    let len = (e1.0 - e.0).abs() + (e1.1 - e.1).abs();
                    Some((e1, Some(d), len))
                } else {
                    None
                }
            })
            .collect(),
        None => vec![(e, None, 0.0)],
    };

    // 3. Exact deterministic visibility-grid Dijkstra (preserve exact terminal coordinates!).
    let mut xs = vec![s.0, e.0, mid_x];
    let mut ys = vec![s.1, e.1, mid_y];
    for &(pt, _, _) in start_entries.iter().chain(end_entries.iter()) {
        xs.push(pt.0);
        ys.push(pt.1);
    }
    for b in [start_box, end_box].into_iter().flatten() {
        xs.push(b.x - STUB);
        xs.push(b.x + b.w + STUB);
        ys.push(b.y - STUB);
        ys.push(b.y + b.h + STUB);
    }
    if let (Some(a), Some(b)) = (start_box, end_box) {
        if a.x + a.w < b.x {
            xs.push((a.x + a.w + b.x) * 0.5);
        } else if b.x + b.w < a.x {
            xs.push((b.x + b.w + a.x) * 0.5);
        }
        if a.y + a.h < b.y {
            ys.push((a.y + a.h + b.y) * 0.5);
        } else if b.y + b.h < a.y {
            ys.push((b.y + b.h + a.y) * 0.5);
        }
    }
    let dedup_sorted = |mut v: Vec<f32>| -> Vec<f32> {
        v.sort_by(|a, b| a.total_cmp(b));
        let mut out: Vec<f32> = Vec::with_capacity(v.len());
        for x in v {
            if out.last().is_none_or(|&prev| (x - prev).abs() > 1e-6) {
                out.push(x);
            }
        }
        out
    };
    let xs = dedup_sorted(xs);
    let ys = dedup_sorted(ys);
    let nx = xs.len();
    let ny = ys.len();
    let find_idx = |arr: &[f32], target: f32| -> usize {
        arr.iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (*a - target).abs().total_cmp(&(*b - target).abs()))
            .map(|(i, _)| i)
            .unwrap_or(0)
    };

    let goal_nodes: Vec<(usize, usize, Option<PortDir>, f32)> = end_entries
        .iter()
        .map(|&(pt, d, len)| (find_idx(&xs, pt.0), find_idx(&ys, pt.1), d, len))
        .collect();

    // State index: ((iy * nx + ix) * 5 + d_state), where d_state 0..4 = PortDir, 4 = none.
    let total_states = nx * ny * 5;
    let state_id = |ix: usize, iy: usize, d: usize| (iy * nx + ix) * 5 + d;
    let mut dist = vec![f32::INFINITY; total_states];
    let mut parent = vec![usize::MAX; total_states];
    let mut visited = vec![false; total_states];

    for &(pt, d_opt, stub_len) in &start_entries {
        let sx = find_idx(&xs, pt.0);
        let sy = find_idx(&ys, pt.1);
        let init_d = d_opt.map(dir_index).unwrap_or(4);
        let st = state_id(sx, sy, init_d);
        if stub_len < dist[st] {
            dist[st] = stub_len;
        }
    }

    let mut best_goal: Option<(f32, usize)> = None;

    for _ in 0..total_states {
        let mut u = usize::MAX;
        let mut best_d = f32::INFINITY;
        for i in 0..total_states {
            if !visited[i] && dist[i] < best_d {
                best_d = dist[i];
                u = i;
            }
        }
        if u == usize::MAX {
            break;
        }
        visited[u] = true;
        let node = u / 5;
        let last_d = u % 5;
        let ix = node % nx;
        let iy = node / nx;

        for &(gx, gy, gdir, gstub_len) in &goal_nodes {
            if ix == gx && iy == gy {
                let entry_move = gdir.map(opposite_dir);
                let arrival_ok = match (last_d, entry_move) {
                    (0..=3, Some(emd)) => dir_from_index(last_d) != opposite_dir(emd),
                    _ => true,
                };
                if arrival_ok {
                    let extra_bend = match (last_d, entry_move) {
                        (0..=3, Some(emd)) if last_d != dir_index(emd) => BEND_PENALTY,
                        _ => 0.0,
                    };
                    let total_cost = best_d + gstub_len + extra_bend;
                    if best_goal.is_none_or(|(c, _)| total_cost < c) {
                        best_goal = Some((total_cost, u));
                    }
                }
            }
        }

        let cur_pt = (xs[ix], ys[iy]);
        let neighbors = [
            (ix + 1 < nx, ix.wrapping_add(1), iy, PortDir::East),
            (ix > 0, ix.wrapping_sub(1), iy, PortDir::West),
            (iy + 1 < ny, ix, iy.wrapping_add(1), PortDir::South),
            (iy > 0, ix, iy.wrapping_sub(1), PortDir::North),
        ];
        for (ok, nix, niy, ndir) in neighbors {
            if !ok {
                continue;
            }
            let nd = dir_index(ndir);
            if last_d < 4 && nd == dir_index(opposite_dir(dir_from_index(last_d))) {
                continue;
            }
            let next_pt = (xs[nix], ys[niy]);
            if let Some(sb) = start_box
                && !segment_clears_box(cur_pt, next_pt, sb)
            {
                continue;
            }
            if let Some(eb) = end_box
                && !segment_clears_box(cur_pt, next_pt, eb)
            {
                continue;
            }
            let step_len = (next_pt.0 - cur_pt.0).abs() + (next_pt.1 - cur_pt.1).abs();
            let bend = if last_d < 4 && last_d != nd {
                BEND_PENALTY
            } else {
                0.0
            };
            let cand_cost = best_d + step_len + bend;
            let v = state_id(nix, niy, nd);
            if cand_cost < dist[v] {
                dist[v] = cand_cost;
                parent[v] = u;
            }
        }
    }

    if let Some((_, goal_state)) = best_goal {
        let mut grid_pts = Vec::new();
        let mut cur = goal_state;
        while cur != usize::MAX {
            let node = cur / 5;
            grid_pts.push((xs[node % nx], ys[node / nx]));
            cur = parent[cur];
        }
        grid_pts.reverse();
        return simplify_orthogonal(s, e, grid_pts);
    }

    // Fallback (only if both boxes completely overlap so no obstacle-free path exists).
    let s1 = start_entries.first().map(|&(p, _, _)| p).unwrap_or(s);
    let e1 = end_entries.first().map(|&(p, _, _)| p).unwrap_or(e);
    let clear_y = [start_box, end_box]
        .into_iter()
        .flatten()
        .map(|b| b.y)
        .fold(s.1.min(e.1), f32::min)
        - STUB;
    simplify_orthogonal(s, e, vec![s1, (s1.0, clear_y), (e1.0, clear_y), e1])
}

/// Alignment axis for [`DiagramSession::align_nodes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignOp {
    Left,
    CenterH,
    Right,
    Top,
    MiddleV,
    Bottom,
}

/// Editable vector shape / text node on a diagram page.
#[derive(Clone, Debug, PartialEq)]
pub struct DiagramNode {
    /// Retain the parent-local geometry across inherited translations. Subtracting
    /// two large f32 world coordinates again can change an untouched XML cell.
    pub(crate) local_position: Option<(f32, f32)>,
    pub id: u64,
    pub kind: NodeKind,
    pub source_style: crate::shapes::ShapeStyle,
    pub html_label: Option<std::sync::Arc<str>>,
    /// An edited value must override the original HTML, even when cleared.
    pub(crate) html_edited: bool,
    /// One pointer wide, as every step of a move looks at every shape.
    pub(crate) runs: std::sync::Arc<Vec<crate::label::Run>>,
    pub(crate) lost_formatting: bool,
    pub bounds: Box2,
    /// It is a group as large as what is in it.
    pub(crate) fit: Option<Box<fit::Fit>>,
    pub rotation_deg: f32,
    pub label: String,
    pub rtl: Option<bool>,
    pub fill: Option<Color>,
    pub stroke: Color,
    pub stroke_width: f32,
    pub font_size: f32,
    pub font_family: String,
    pub text_color: Color,
    /// The file names no colour for its letters.
    pub(crate) plain_ink: bool,
    /// Its letters have a line around them in a picture of the page. No file
    /// says it.
    pub(crate) halo: bool,
    /// It is locked, or in something that is.
    pub locked: bool,
    pub state: CellState,
    pub group: bool,
    /// Immediate parent vertex. Bounds remain in page coordinates while editing.
    pub group_id: Option<u64>,
    pub art: Option<crate::SvgTree>,
    pub(crate) picture: Option<std::sync::Arc<crate::embedded::Picture>>,
    pub cloud_style: Option<CloudStyle>,
    pub frame: Option<bool>,
    pub layer: usize,
    pub radius: Option<f32>,
    pub headline: bool,
    /// The color of the lines below the title, for the dark page on screen.
    /// No file says it.
    pub subtitle_color: Option<Color>,
    /// Its names and values, if it has any.
    pub(crate) data: Option<std::sync::Arc<CellData>>,
}

/// The draw.io style of a logo or sign. One pointer wide, as few shapes have
/// one and every step of a move looks at every shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudStyle(std::sync::Arc<std::sync::Arc<str>>);
impl From<std::sync::Arc<str>> for CloudStyle {
    fn from(style: std::sync::Arc<str>) -> Self {
        Self(std::sync::Arc::new(style))
    }
}
impl From<String> for CloudStyle {
    fn from(style: String) -> Self {
        std::sync::Arc::<str>::from(style).into()
    }
}
impl From<&str> for CloudStyle {
    fn from(style: &str) -> Self {
        std::sync::Arc::<str>::from(style).into()
    }
}
impl std::ops::Deref for CloudStyle {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl DiagramNode {
    pub fn layout_container(&self) -> bool {
        self.group
            || self.takes_shapes()
            || self.source_style.lanes() != lane::Lanes::None
            || style_value(&self.source_style, "container") == Some("1")
    }
}

/// Editable connector edge between two ports or explicit terminal coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct DiagramEdge {
    pub(crate) html_label: Option<std::sync::Arc<str>>,
    pub(crate) runs: std::sync::Arc<Vec<crate::label::Run>>,
    pub(crate) lost_formatting: bool,
    /// Preserve local values when a frame carries the entire route. Repeated
    /// subtraction of translated world coordinates loses fractional bits.
    pub(crate) local_from: Option<(f32, f32)>,
    pub(crate) local_to: Option<(f32, f32)>,
    pub(crate) local_waypoints: Option<std::sync::Arc<[(f32, f32)]>>,
    pub(crate) from_fixing: Fixing,
    pub(crate) to_fixing: Fixing,
    /// The bends are Rosoom's own: it finds them again when a shape moves.
    pub(crate) auto_route: bool,
    pub group_id: Option<u64>,
    pub id: u64,
    pub from_node: Option<(u64, Port)>,
    pub to_node: Option<(u64, Port)>,
    /// Detached source coordinates (preserved when `from_node` is deleted or detached).
    pub from_point: Option<(f32, f32)>,
    /// Detached target coordinates (preserved when `to_node` is deleted or detached).
    pub to_point: Option<(f32, f32)>,
    /// Intermediate control waypoints between start and end terminals.
    pub waypoints: Vec<(f32, f32)>,
    pub label: String,
    /// Where the connector's own label is on it.
    pub place: Place,
    /// The draw.io style that says how its own label hangs from that place.
    /// Empty for one with its middle there.
    pub(crate) hang: String,
    /// More labels, each with a place of its own.
    pub labels: Vec<EdgeLabel>,
    /// Labels are measured along the curve (`curveGeometry` in the file).
    pub(crate) along_curve: bool,
    pub rtl: Option<bool>,
    pub stroke: Stroke,
    pub orthogonal: bool,
    /// Orientation of an unpinned draw.io elbow connector.
    pub elbow_vertical: Option<bool>,
    /// A message of a sequence diagram (`sequenceEdgeStyle` in the file).
    pub(crate) sequence: bool,
    /// A line between tables (`entityRelationEdgeStyle` in the file).
    pub(crate) entity: bool,
    /// A right-angled line that goes level first (`segmentEdgeStyle` in the file).
    pub(crate) segment: bool,
    /// How far draw.io keeps its bends from the shape at each end.
    pub(crate) jetty: [f32; 2],
    pub layer: usize,
    pub curved: bool,
    /// Explicit draw.io `rounded` key (`None` = omitted -> rounded bends matching draw.io default,
    /// `Some(false)` = explicit `rounded=0` square bends, `Some(true)` = explicit `rounded=1`).
    pub rounded: Option<bool>,
    /// Label ink (`None` = Rosoom's own `INK`, not the line color). A line in a file
    /// that names no ink gets draw.io's black.
    pub label_color: Option<Color>,
    /// True when `label_color` came explicitly from `fontColor=` in a loaded file (so recoloring
    /// the stroke alone does not overwrite the file's explicit label ink).
    pub label_color_explicit: bool,
    /// The file names no colour for its label.
    pub(crate) plain_ink: bool,
    /// The line around the letters of its own label in a picture of the page.
    pub(crate) halo: Option<Color>,
    /// Explicit label font size from `fontSize=` (`None` = 14 px for sleek edges, 12 px otherwise).
    /// A line from draw.io that names no size gets draw.io's 11 px.
    pub font_size: Option<f32>,
    pub font_family: String,
    /// draw.io fontStyle bitmask (bold, italic, underline).
    pub font_style: u8,
    /// True for Rosoom-authored sleek connectors (`rosoomAutoCurve=1` / new curved edges);
    /// false for imported draw.io files so they keep draw.io's native head sizing and typography.
    pub sleek: bool,
    /// What its style in the file says and Rosoom does not use, for draw.io.
    pub(crate) extra: Option<std::sync::Arc<str>>,
    /// It is locked, or in something that is.
    pub locked: bool,
    pub state: CellState,
    pub(crate) data: Option<std::sync::Arc<CellData>>,
}

/// A named drawing layer inside a [`DiagramSession`].
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    pub hidden: bool,
    pub locked: bool,
}

impl Layer {
    pub fn editable(&self) -> bool {
        !self.hidden && !self.locked
    }
}

/// Tells the pages of one session apart, whatever their names and order. It is
/// not part of what a page holds, so any two of them are equal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageId(u64);

impl PageId {
    /// One that no other page has had since the program started.
    pub(crate) fn fresh() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

impl PartialEq for PageId {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiagramPage {
    pub(crate) id: PageId,
    pub(crate) live: LiveSource,
    pub(crate) hidden_tags: std::collections::BTreeSet<String>,
    pub(crate) origin: crate::preserve::Origin,
    pub background: Option<String>,
    pub paper: Paper,
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub nodes: Vec<DiagramNode>,
    pub edges: Vec<DiagramEdge>,
    pub layers: Vec<Layer>,
    /// Source Layer row number and Print flag, aligned with editor layers.
    /// Synthesized defaults and layers added after import have no source row.
    pub(crate) visio_layers: Vec<Option<(u32, bool)>>,
    pub(crate) data: Option<std::sync::Arc<CellData>>,
}

#[derive(Clone, Debug)]
enum Change {
    Pages(Vec<DiagramPage>),
    Move(usize, Movement),
    // Structural edits have their own full snapshots. By the time this
    // change is replayed both indices refer to the original node again.
    Node(usize, usize, Box<DiagramNode>),
    Data(Box<data::DataSwap>),
    TagFilter(usize, String),
    TagSelection(usize, Vec<u64>, Vec<u64>),
}

/// Positions are sufficient for moved nodes. Retain only edges whose
/// detached points or waypoints actually changed.
#[derive(Clone, Debug, Default)]
struct Movement {
    nodes: Vec<MovedNode>,
    edges: Vec<(usize, DiagramEdge)>,
}

type MovedNode = (usize, Box2, Option<u64>, Option<(f32, f32)>);

impl Movement {
    fn swap(&mut self, page: &mut DiagramPage) -> usize {
        for (i, b, parent, local) in &mut self.nodes {
            let n = &mut page.nodes[*i];
            std::mem::swap(b, &mut n.bounds);
            std::mem::swap(parent, &mut n.group_id);
            std::mem::swap(local, &mut n.local_position);
        }
        for (i, e) in &mut self.edges {
            std::mem::swap(e, &mut page.edges[*i]);
        }
        self.size()
    }

    fn size(&self) -> usize {
        let mut size = std::mem::size_of::<Self>() + std::mem::size_of_val(self.nodes.as_slice());
        for (_, e) in &self.edges {
            size += std::mem::size_of::<DiagramEdge>()
                + e.text_len()
                + e.waypoints.len() * 8
                + e.stroke.dash.len() * 4;
        }
        size
    }
}

#[derive(Clone, Debug)]
struct Snapshot {
    change: Change,
    next_id: u64,
    revision: u64,
    approx_bytes: usize,
}

/// Interactive diagram editing session with bounded undo/redo, port-attached routing, and
/// lowering to paintable [`crate::Document`].
#[derive(Clone, Debug)]
pub struct DiagramSession {
    /// Immutable import values, shared by clones and independent of undo and save revisions.
    pub(crate) visio_base: Option<std::sync::Arc<[DiagramPage]>>,
    pages: Vec<DiagramPage>,
    pub(crate) around: crate::preserve::Around,
    /// The values of the file once they were changed.
    pub(crate) vars: Option<std::sync::Arc<crate::placeholders::Vars>>,
    shown: crate::placeholders::Shown,
    next_id: u64,
    revision: u64,
    next_revision: u64,
    saved_revision: u64,
    import_simplified: bool,
    undo_stack: VecDeque<Snapshot>,
    redo_stack: VecDeque<Snapshot>,
    history_bytes: usize,
    hold: hold::Hold,
    /// What new connectors look like. None for Rosoom's own look.
    look: Option<Look>,
    /// What new shapes and connectors look like, if someone has set it.
    defaults: style::Defaults,
}

impl DiagramSession {
    /// Create a blank single-page diagram (`width × height` in CSS px, e.g. `1200 × 800`).
    pub fn new_blank(width: f32, height: f32) -> Result<Self> {
        validate_size(width, height)?;
        Ok(Self {
            pages: vec![DiagramPage {
                id: PageId::fresh(),
                live: Default::default(),
                hidden_tags: Default::default(),
                origin: Default::default(),
                visio_layers: Vec::new(),
                background: None,
                paper: Default::default(),
                name: "Page 1".to_string(),
                width,
                height,
                layers: vec![Layer {
                    name: String::new(),
                    hidden: false,
                    locked: false,
                }],
                nodes: Vec::new(),
                edges: Vec::new(),
                data: None,
            }],
            visio_base: None,
            around: Default::default(),
            vars: None,
            shown: Default::default(),
            next_id: 2,
            revision: 0,
            next_revision: 1,
            saved_revision: 0,
            import_simplified: false,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            history_bytes: 0,
            hold: Default::default(),
            look: None,
            defaults: Default::default(),
        })
    }

    /// A session of one page, for trying an edit out.
    fn of_page(page: DiagramPage) -> Self {
        Self {
            pages: vec![page],
            visio_base: None,
            around: Default::default(),
            vars: None,
            shown: Default::default(),
            next_id: u64::MAX / 2,
            revision: 0,
            next_revision: 1,
            saved_revision: 0,
            import_simplified: false,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            history_bytes: 0,
            hold: Default::default(),
            look: None,
            defaults: Default::default(),
        }
    }

    /// Import the supported diagrams.net subset without creating undo checkpoints.
    pub fn from_drawio(bytes: &[u8]) -> Result<Self> {
        let xml = crate::formats::drawio::embedded(bytes)?;
        Self::from_drawio_in(
            xml.as_deref().map_or(bytes, str::as_bytes),
            &crate::formats::USUAL,
        )
    }

    pub(crate) fn from_drawio_in(bytes: &[u8], room: &crate::formats::Room) -> Result<Self> {
        let (pages, simplified) = crate::formats::drawio::editable(bytes, room)?;
        ensure!(!pages.is_empty(), "invalid page count");
        ensure!(pages.len() <= MAX_PAGES, Refusal::Large);
        ensure!(session_text_bytes(&pages) <= room.text, Refusal::Large);
        let mut session = Self::new_blank(1., 1.)?;
        for page in &pages {
            ensure!(validate_size(page.width, page.height).is_ok(), Refusal::Far);
            ensure!(
                page.name.len() <= 128
                    && page.nodes.len() + page.edges.len() + page.layers.len() < room.cells,
                Refusal::Large
            );
            for node in &page.nodes {
                ensure!(validate_box(node.bounds).is_ok(), Refusal::Far);
                ensure!(
                    node.label.len() <= MAX_LABEL_BYTES
                        && (1.0..=512.).contains(&node.font_size)
                        && (0.0..=64.).contains(&node.stroke_width),
                    Refusal::Unusual
                );
            }
            for edge in &page.edges {
                ensure!(
                    edge.label.len() <= MAX_LABEL_BYTES && (0.0..=64.).contains(&edge.stroke.width),
                    Refusal::Unusual
                );
            }
            let captions: usize = page.edges.iter().map(|e| e.labels.len()).sum();
            session.next_id += (page.nodes.len() + page.edges.len() + captions) as u64;
        }
        session.import_simplified = simplified;
        session.around = crate::formats::drawio::around(bytes, room)?;
        session.pages = pages;
        Ok(session)
    }

    /// Construct a clean, history-free session from offline-imported diagram pages.
    pub(crate) fn from_imported_pages(pages: Vec<DiagramPage>, next_id: u64) -> Result<Self> {
        ensure!(!pages.is_empty(), "invalid page count");
        ensure!(pages.len() <= MAX_PAGES, Refusal::Large);
        ensure!(
            session_text_bytes(&pages) <= MAX_SESSION_TEXT_BYTES,
            Refusal::Large
        );
        let mut session = Self::new_blank(1., 1.)?;
        for page in &pages {
            ensure!(validate_size(page.width, page.height).is_ok(), Refusal::Far);
            ensure!(
                page.name.len() <= 128
                    && page.nodes.len() + page.edges.len() + page.layers.len()
                        <= MAX_CELLS_PER_PAGE,
                Refusal::Large
            );
            page.parent_first()?;
            for node in &page.nodes {
                ensure!(validate_box(node.bounds).is_ok(), Refusal::Far);
                ensure!(
                    node.label.len() <= MAX_LABEL_BYTES
                        && (1.0..=512.).contains(&node.font_size)
                        && (0.0..=64.).contains(&node.stroke_width),
                    Refusal::Unusual
                );
            }
            for edge in &page.edges {
                ensure!(
                    edge.label.len() <= MAX_LABEL_BYTES && (0.0..=64.).contains(&edge.stroke.width),
                    Refusal::Unusual
                );
            }
        }
        session.next_id = next_id.max(2);
        session.pages = pages;
        Ok(session)
    }

    /// Drop any layout undo steps taken while preparing a freshly imported session.
    pub(crate) fn reset_imported_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.history_bytes = 0;
        self.revision = 0;
        self.next_revision = 1;
        self.saved_revision = 0;
    }

    /// True while an edit that required plain text is present.
    pub fn lost_label_formatting(&self) -> bool {
        self.pages.iter().any(|p| {
            p.nodes.iter().any(|n| n.lost_formatting)
                || p.edges
                    .iter()
                    .any(|e| e.lost_formatting || e.labels.iter().any(|l| l.lost_formatting))
        })
    }
    /// The shapes and lines whose label lost its formatting to an edit.
    pub fn plain_labels(&self) -> std::collections::HashSet<u64> {
        let pages = self.pages.iter();
        pages
            .flat_map(|p| {
                let nodes = p.nodes.iter().filter(|n| n.lost_formatting).map(|n| n.id);
                let edges = p.edges.iter().filter(|e| e.lost_formatting).map(|e| e.id);
                let more = p.edges.iter().flat_map(|e| &e.labels);
                let more = more.filter(|l| l.lost_formatting).map(|l| l.id);
                nodes.chain(edges).chain(more)
            })
            .collect()
    }
    pub fn import_simplified(&self) -> bool {
        self.import_simplified
    }

    pub fn pages(&self) -> &[DiagramPage] {
        &self.pages
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    /// The same document with nothing to undo, for a copy on another thread.
    pub fn without_history(&self) -> Self {
        Self {
            visio_base: self.visio_base.clone(),
            pages: self.pages.clone(),
            around: self.around.clone(),
            vars: self.vars.clone(),
            shown: self.shown.clone(),
            next_id: self.next_id,
            revision: self.revision,
            next_revision: self.next_revision,
            saved_revision: self.saved_revision,
            import_simplified: self.import_simplified,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            history_bytes: 0,
            hold: Default::default(),
            look: self.look.clone(),
            defaults: self.defaults.clone(),
        }
    }

    /// A copy for trying an edit on one page. Of the other pages it has only
    /// the names and sizes, so that it is quick to make in a large document.
    pub fn trial_copy(&self, page: usize) -> Self {
        let pages = self.pages.iter().enumerate().map(|(i, p)| {
            if i == page {
                return p.clone();
            }
            DiagramPage {
                id: p.id,
                live: Default::default(),
                hidden_tags: Default::default(),
                origin: Default::default(),
                visio_layers: Vec::new(),
                background: None,
                paper: Default::default(),
                name: p.name.clone(),
                width: p.width,
                height: p.height,
                nodes: Vec::new(),
                edges: Vec::new(),
                layers: p.layers.clone(),
                data: None,
            }
        });
        Self {
            visio_base: None,
            pages: pages.collect(),
            around: self.around.clone(),
            vars: self.vars.clone(),
            shown: self.shown.clone(),
            next_id: self.next_id,
            revision: self.revision,
            next_revision: self.next_revision,
            saved_revision: self.saved_revision,
            import_simplified: self.import_simplified,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            history_bytes: 0,
            hold: Default::default(),
            look: self.look.clone(),
            defaults: self.defaults.clone(),
        }
    }

    /// A new document made from a template has no saved revision.
    pub fn mark_unsaved(&mut self) {
        self.saved_revision = u64::MAX;
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.revision;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        self.replay(false)
    }

    pub fn redo(&mut self) -> bool {
        self.replay(true)
    }

    /// Take back the last two edits together, as one.
    pub fn join_undo(&mut self) {
        if self.undo_stack.len() > 1
            && let Some(last) = self.undo_stack.pop_back()
        {
            self.history_bytes = self.history_bytes.saturating_sub(last.approx_bytes);
        }
    }

    fn replay(&mut self, redo: bool) -> bool {
        self.let_go();
        let from = if redo {
            &mut self.redo_stack
        } else {
            &mut self.undo_stack
        };
        let Some(mut snapshot) = from.pop_back() else {
            return false;
        };
        self.history_bytes = self.history_bytes.saturating_sub(snapshot.approx_bytes);
        std::mem::swap(&mut self.revision, &mut snapshot.revision);
        std::mem::swap(&mut self.next_id, &mut snapshot.next_id);
        snapshot.approx_bytes = match &mut snapshot.change {
            Change::Move(page, delta) => delta.swap(&mut self.pages[*page]),
            Change::Pages(pages) => {
                std::mem::swap(pages, &mut self.pages);
                approx_pages_bytes(pages)
            }
            Change::Node(page, index, node) => {
                std::mem::swap(node.as_mut(), &mut self.pages[*page].nodes[*index]);
                node.history_size()
            }
            Change::Data(data) => data.swap(&mut self.pages, &mut self.vars),
            Change::TagFilter(page, tag) => {
                let hidden = &mut self.pages[*page].hidden_tags;
                if !hidden.remove(tag.as_str()) {
                    hidden.insert(tag.clone());
                }
                tag.len() + 64
            }
            Change::TagSelection(_, before, after) => 64 + 8 * (before.len() + after.len()),
        };
        let to = if redo {
            &mut self.undo_stack
        } else {
            &mut self.redo_stack
        };
        if snapshot.approx_bytes <= MAX_HISTORY_BYTES {
            self.history_bytes += snapshot.approx_bytes;
            to.push_back(snapshot);
        } else {
            for old in to.drain(..) {
                self.history_bytes = self.history_bytes.saturating_sub(old.approx_bytes);
            }
        }
        self.trim_history();
        true
    }

    fn alloc_revision(&mut self) -> u64 {
        let rev = self.next_revision;
        self.next_revision = self.next_revision.saturating_add(1);
        rev
    }

    fn trim_history(&mut self) {
        while self.undo_stack.len() > MAX_UNDO_STEPS {
            if let Some(ev) = self.undo_stack.pop_front() {
                self.history_bytes = self.history_bytes.saturating_sub(ev.approx_bytes);
            }
        }
        while self.redo_stack.len() > MAX_UNDO_STEPS {
            if let Some(ev) = self.redo_stack.pop_front() {
                self.history_bytes = self.history_bytes.saturating_sub(ev.approx_bytes);
            }
        }
        while self.history_bytes > MAX_HISTORY_BYTES {
            if let Some(ev) = self.redo_stack.pop_front() {
                self.history_bytes = self.history_bytes.saturating_sub(ev.approx_bytes);
            } else if let Some(ev) = self.undo_stack.pop_front() {
                self.history_bytes = self.history_bytes.saturating_sub(ev.approx_bytes);
            } else {
                break;
            }
        }
    }

    fn checkpoint_node(&mut self, page: usize, index: usize) {
        let n = &self.pages[page].nodes[index];
        self.record(
            n.history_size(),
            Some(Change::Node(page, index, Box::new(n.clone()))),
        );
    }
    fn checkpoint(&mut self) {
        self.record(approx_pages_bytes(&self.pages), None);
    }
    fn record(&mut self, cur_bytes: usize, change: Option<Change>) {
        for ev in self.redo_stack.drain(..) {
            self.history_bytes = self.history_bytes.saturating_sub(ev.approx_bytes);
        }
        if self.joins_step(change.as_ref()) {
            self.join_step(change);
            self.revision = self.alloc_revision();
            return;
        }
        self.step_recorded(cur_bytes <= MAX_HISTORY_BYTES);
        if cur_bytes <= MAX_HISTORY_BYTES {
            self.history_bytes = self.history_bytes.saturating_add(cur_bytes);
            self.undo_stack.push_back(Snapshot {
                change: change.unwrap_or_else(|| Change::Pages(self.pages.clone())),
                next_id: self.next_id,
                revision: self.revision,
                approx_bytes: cur_bytes,
            });
            self.trim_history();
        } else {
            // Current state exceeds history budget: clear stale undo history so undo never jumps
            // across skipped edits without a matching redo snapshot.
            self.undo_stack.clear();
            self.history_bytes = 0;
        }
        self.revision = self.alloc_revision();
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    pub fn add_page(&mut self, name: &str, width: f32, height: f32) -> Result<usize> {
        ensure!(self.pages.len() < MAX_PAGES, "page limit exceeded");
        validate_size(width, height)?;
        let clean = name.trim();
        ensure!(!clean.is_empty() && clean.len() <= 128, "invalid page name");
        ensure!(
            session_text_bytes(&self.pages).saturating_add(clean.len()) <= MAX_SESSION_TEXT_BYTES,
            "session text budget exceeded"
        );
        self.checkpoint();
        let idx = self.pages.len();
        self.pages.push(DiagramPage {
            id: PageId::fresh(),
            live: Default::default(),
            hidden_tags: Default::default(),
            origin: Default::default(),
            visio_layers: Vec::new(),
            background: None,
            paper: Default::default(),
            name: clean.to_string(),
            width,
            height,
            layers: vec![Layer {
                name: String::new(),
                hidden: false,
                locked: false,
            }],
            nodes: Vec::new(),
            edges: Vec::new(),
            data: None,
        });
        Ok(idx)
    }

    pub fn delete_page(&mut self, page_idx: usize) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        ensure!(self.pages.len() > 1, "cannot delete the only page");
        self.checkpoint();
        self.pages.remove(page_idx);
        Ok(())
    }

    /// Update a layer or append one at the end of the layer list.
    pub fn change_layer(&mut self, page: usize, index: usize, layer: Layer) -> Result<()> {
        let p = self.pages.get(page).context("page")?;
        ensure!(
            index <= p.layers.len()
                && layer.name.len() <= 128
                && session_text_bytes(&self.pages)
                    - p.layers.get(index).map_or(0, |l| l.name.len())
                    + layer.name.len()
                    <= MAX_SESSION_TEXT_BYTES,
            "layer limit"
        );
        let add = index == p.layers.len();
        ensure!(
            !add || p.layers.len() + p.cells() <= MAX_CELLS_PER_PAGE,
            "cell limit"
        );
        self.checkpoint();
        let layers = &mut self.pages[page].layers;
        if add {
            layers.push(layer)
        } else {
            layers[index] = layer
        }
        Ok(())
    }

    pub fn set_radius(&mut self, page: usize, id: u64, radius: f32) -> Result<()> {
        let idx = self
            .pages
            .get(page)
            .context("page")?
            .nodes
            .iter()
            .position(|n| {
                n.id == id
                    && !n.locked
                    && self.pages[page].layers[n.layer].editable()
                    && n.kind == NodeKind::RoundedRect
            })
            .context("node")?;
        ensure!((0. ..=MAX_COORD).contains(&radius), "radius");
        self.checkpoint();
        let node = &mut self.pages[page].nodes[idx];
        node.source_style = node.source_style.to_string().into();
        node.radius = Some(radius);
        Ok(())
    }
    pub fn toggle_dash(&mut self, page: usize, id: u64) -> Result<()> {
        let idx = self.edge_index(page, id)?;
        self.checkpoint();
        let dash = &mut self.pages[page].edges[idx].stroke.dash;
        *dash = if dash.is_empty() {
            vec![6., 4.]
        } else {
            vec![]
        };
        Ok(())
    }
    pub fn set_curve(&mut self, page: usize, id: u64, curved: bool) -> Result<()> {
        let idx = self.edge_index(page, id)?;
        self.checkpoint();
        let e = &mut self.pages[page].edges[idx];
        if e.auto_route {
            e.waypoints.clear();
            e.local_waypoints = None;
            e.auto_route = false;
        }
        e.curved = curved;
        e.sequence &= !curved;
        e.entity &= !curved;
        // An imported elbow retains its orientation while the curve is active.
        e.orthogonal = !curved && e.elbow_vertical.is_none() && !e.sequence && !e.entity;
        if !curved && e.elbow_vertical.is_some() {
            e.sleek = false;
        }
        if curved {
            e.sleek = true;
            if e.label_color.is_none() {
                e.label_color = Some(e.stroke.color);
            }
        }
        Ok(())
    }
    /// Add a catalog shape or an installed icon as a single undo step.
    pub fn add_panel_node(
        &mut self,
        page: usize,
        row: &crate::panel::Row<'_>,
        bounds: Box2,
        label: impl Into<String>,
    ) -> Result<u64> {
        let layer = self
            .pages
            .get(page)
            .and_then(|p| p.layers.iter().position(Layer::editable))
            .ok_or_else(|| anyhow::anyhow!("layer unavailable"))?;
        self.insert_panel_node(page, layer, row, bounds, label)
    }
    /// Insert a localized control as one undoable, editable cell.
    pub fn insert_mockup(
        &mut self,
        page: usize,
        layer: usize,
        key: &str,
        bounds: Box2,
        rtl: bool,
    ) -> Result<u64> {
        let entry = crate::shapes::LIBRARY
            .iter()
            .find(|e| e.group == "Mockups" && e.key == key)
            .ok_or_else(|| anyhow::anyhow!("unknown mockup"))?;
        let id = self.insert_panel_node(
            page,
            layer,
            &crate::panel::Row::Shape(entry),
            bounds,
            if rtl { entry.ar } else { entry.en },
        )?;
        let node = self.pages[page].nodes.last_mut().unwrap();
        if rtl {
            node.source_style = format!("{}flipH=1;", node.source_style).into();
        }
        node.rtl = Some(rtl);
        Ok(id)
    }
    /// Insert on the layer selected by the window.
    pub fn insert_panel_node(
        &mut self,
        page: usize,
        layer: usize,
        row: &crate::panel::Row<'_>,
        bounds: Box2,
        label: impl Into<String>,
    ) -> Result<u64> {
        if let crate::panel::Row::Cloud(icon) = row {
            ensure!(
                icon.style.len() <= crate::cloud::MAX_STYLE_BYTES,
                "icon style limit"
            );
            let art = icon.light.load()?;
            let id = self.insert_node(page, layer, NodeKind::Rectangle, bounds, label)?;
            let node = self.pages[page].nodes.last_mut().unwrap();
            node.art = Some(art);
            node.headline = false;
            let style = crate::cloud::portable_style(&icon.style, Some(&icon.light));
            node.cloud_style = Some(style.into());
            return Ok(id);
        }
        let style = row
            .style()
            .ok_or_else(|| anyhow::anyhow!("install the set first"))?;
        let mut style = crate::shapes::retain(&style)?;
        let label = label.into();
        let k = crate::shapes::key(&style);
        let is_wall_or_open = label.is_empty()
            && (crate::shapes::floorplan::is_wall_key(k)
                || crate::shapes::floorplan::is_opening_key(k));
        let (mut bounds, snapped_rot) = if is_wall_or_open {
            let p_ref = self.pages.get(page).context("missing page")?;
            let walls: Vec<_> = p_ref
                .nodes
                .iter()
                .filter(|n| {
                    n.layer == layer && n.source_style.is_wall() && n.rotation_deg.abs() < 0.1
                })
                .map(|n| (n.id, n.bounds, n.source_style.as_ref()))
                .collect();
            let (nb, nr, _) = crate::shapes::floorplan::snap_on_walls(&style, bounds, 0., &walls);
            (nb, nr)
        } else {
            (bounds, 0.)
        };
        bounds = self
            .pages
            .get(page)
            .context("missing page")?
            .rack_drop(&style, layer, None, bounds)?;
        if crate::shapes::floorplan::is_dimension_key(k) && !label.is_empty() {
            set_style(&mut style, "rosoomDimAuto", None);
        }
        let id = self.insert_node(page, layer, NodeKind::Rectangle, bounds, label)?;
        let node = self.pages[page].nodes.last_mut().unwrap();
        if snapped_rot.abs() > 0.01 {
            node.rotation_deg = snapped_rot;
        }
        if matches!(
            style_value(&style, "rosoomUml"),
            Some("umlInitial" | "umlJunction" | "umlFork" | "umlJoin" | "endState")
        ) {
            node.fill = Some(node.stroke);
        }
        if let Some(arch_fill) = crate::shapes::enterprise::default_fill(&style) {
            node.fill = Some(arch_fill);
        }
        let k = crate::shapes::key(&style);
        if let Some(fp_fill) = crate::shapes::floorplan::default_fill(k) {
            node.fill = Some(fp_fill);
        } else if crate::shapes::floorplan::is_dimension_key(k) {
            node.fill = None;
        }
        if k.starts_with("mxgraph.signs.") {
            node.fill = Some(node.stroke);
            node.stroke[3] = 0;
        }
        node.source_style = style.into();
        self.dress_last(page);
        Ok(id)
    }
    pub fn apply_theme(
        &mut self,
        page: usize,
        theme: crate::layout::Theme,
        dark: bool,
    ) -> Result<()> {
        ensure!(page < self.pages.len(), "missing page");
        ensure!(
            approx_pages_bytes(&self.pages) <= MAX_HISTORY_BYTES,
            "theme exceeds undo budget"
        );
        let palette = theme.palette(dark);
        let paintable = |n: &DiagramNode| !n.locked && n.picture.is_none() && !n.is_official_logo();
        // Replacing named or short CSS colors can grow the original markup.
        // Validate all edits before recording the single theme undo step.
        let original = &self.pages[page];
        let background = if dark { "#101820" } else { "#ffffff" };
        let paper = if dark { [16, 24, 32, 255] } else { [255; 4] };
        let bytes = session_text_bytes(&self.pages)
            - original.background.as_ref().map_or(0, String::len)
            + background.len();
        ensure!(
            bytes <= MAX_SESSION_TEXT_BYTES,
            "session text budget exceeded"
        );
        let mut edits = Vec::new();
        let mut recolor = |i, edge, label: &str, surface| -> Result<()> {
            if let Some(html) = crate::label::recolor(label, |c| {
                if c[3] > 0 && crate::picture::contrast(c, surface) < 3. {
                    palette.text
                } else {
                    c
                }
            }) {
                ensure!(html.len() <= 16384, "html label limit");
                edits.push((i, edge, html));
            }
            Ok(())
        };
        for (i, node) in original.nodes.iter().enumerate() {
            if paintable(node)
                && original.layers[node.layer].editable()
                && let Some(label) = node.html_label.as_deref()
            {
                recolor(
                    i,
                    false,
                    label,
                    if node.fill.is_some() {
                        palette.fill
                    } else {
                        paper
                    },
                )?;
            }
        }
        for (i, edge) in original.edges.iter().enumerate() {
            if original.layers[edge.layer].editable()
                && !edge.locked
                && let Some(label) = edge.html_label.as_deref()
            {
                recolor(i, true, label, paper)?;
            }
        }
        self.checkpoint();
        let p = &mut self.pages[page];
        for (i, edge, html) in edits {
            let mut parsed = TextBox::default();
            crate::label::rich(&mut parsed, &html);
            if edge {
                p.edges[i].runs = parsed.runs.into();
                p.edges[i].html_label = Some(html);
            } else {
                p.nodes[i].runs = parsed.runs.into();
                p.nodes[i].html_edited = true;
                p.nodes[i].html_label = Some(html);
            }
        }
        p.background = Some(background.into());
        for n in p
            .nodes
            .iter_mut()
            .filter(|n| paintable(n) && p.layers[n.layer].editable())
        {
            n.recolor_body(|_| palette.fill);
            if n.fill.is_some() {
                n.fill = Some(palette.fill);
            }
            n.stroke = palette.border;
            n.text_color = palette.text;
            n.plain_ink = false;
        }
        for edge in &mut p.edges {
            if p.layers[edge.layer].editable() && !edge.locked {
                edge.stroke.color = palette.border;
                edge.label_color = Some(palette.text);
                edge.label_color_explicit = true;
                edge.plain_ink = false;
            }
        }
        Ok(())
    }
    /// Relayout connected nodes atomically. Explicit waypoints are user data
    /// and are left untouched, as are detached connector terminals.
    pub fn auto_layout(&mut self, page: usize, layout: crate::layout::Layout) -> Result<()> {
        self.arrange_nodes(page, layout, &[]).map(|_| ())
    }
    /// Arrange selected top-level shapes, or the page for an empty selection.
    /// A no-op consumes no history and leaves the document clean.
    pub fn arrange_nodes(
        &mut self,
        page: usize,
        layout: crate::layout::Layout,
        selection: &[u64],
    ) -> Result<bool> {
        if layout == crate::layout::Layout::Connectors {
            return self.layout_with_options(page, layout, selection, None, Default::default());
        }
        self.commit_layout(page, layout, selection, Default::default(), None)
    }

    /// Resolve scope anew on every application, including Repeat.
    pub fn layout_with_options(
        &mut self,
        page: usize,
        layout: crate::layout::Layout,
        selection: &[u64],
        edge: Option<u64>,
        options: crate::layout::LayoutOptions,
    ) -> Result<bool> {
        let p = self.pages.get(page).context("missing page")?;
        let inside = if let [id] = selection {
            p.nodes
                .iter()
                .find(|n| n.id == *id && n.layout_container())
                .map(|n| n.id)
        } else {
            None
        };
        let selection = if selection.len() == 1 && inside.is_none() {
            &[][..]
        } else {
            selection
        };
        if layout == crate::layout::Layout::Connectors {
            let mut scope = p.below(selection.to_vec());
            scope.extend(selection.iter().copied());
            let still = HashMap::new();
            let scene = Scene::new(p, &still);
            let hidden = p.hidden();
            let mut edges = p.edges.clone();
            for e in &mut edges {
                if e.hidden(&hidden) || e.locked || !p.layers[e.layer].editable() {
                    continue;
                }
                if let Some(id) = edge {
                    if e.id != id {
                        continue;
                    }
                } else if !selection.is_empty()
                    && !e.group_id.is_some_and(|id| scope.contains(&id))
                    && ![e.from_node, e.to_node]
                        .iter()
                        .all(|end| end.is_some_and(|(id, _)| scope.contains(&id)))
                {
                    continue;
                }
                e.find_own_way();
                scene.route(e);
            }
            if edges == p.edges {
                return Ok(false);
            }
            ensure!(
                approx_pages_bytes(&self.pages) <= MAX_HISTORY_BYTES,
                "layout exceeds undo budget"
            );
            self.checkpoint();
            self.pages[page].edges = edges;
            return Ok(true);
        }
        if edge.is_some() {
            return Ok(false);
        }
        self.commit_layout(page, layout, selection, options, inside)
    }

    /// Place the shapes of a page that came without places: containers around
    /// what is in them, and the connections one way.
    pub(crate) fn flow_layout(
        &mut self,
        page: usize,
        direction: crate::layout::Direction,
    ) -> Result<()> {
        const ROOM: f32 = 24.;
        let grow = |p: &mut DiagramPage| -> Result<()> {
            let order: Vec<u64> = p.parent_first()?.iter().rev().map(|n| n.id).collect();
            let at: HashMap<u64, usize> =
                p.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
            for id in order {
                let node = &p.nodes[at[&id]];
                let Some(&parent) = node.group_id.as_ref().and_then(|id| at.get(id)) else {
                    continue;
                };
                let b = node.bounds;
                let frame = &mut p.nodes[parent].bounds;
                frame.w = frame.w.max(b.x + b.w + ROOM - frame.x);
                frame.h = frame.h.max(b.y + b.h + ROOM - frame.y);
            }
            Ok(())
        };
        grow(&mut self.pages[page])?;
        let options = crate::layout::LayoutOptions {
            direction,
            spacing: 64.,
            arrange_contents: true,
            ..Default::default()
        };
        self.layout_with_options(page, crate::layout::Layout::Layered, &[], None, options)?;
        let p = &mut self.pages[page];
        grow(p)?;
        let far = |at: fn(Box2) -> f32, least: f32| {
            let ends = p.nodes.iter().map(|n| at(n.bounds) + 48.);
            ends.fold(least, f32::max)
        };
        let (width, height) = (far(|b| b.x + b.w, 400.), far(|b| b.y + b.h, 300.));
        validate_size(width, height)?;
        (p.width, p.height) = (width, height);
        // The lines go to the borders as they are now.
        let ids: Vec<u64> = p.nodes.iter().map(|n| n.id).collect();
        p.settle(&ids);
        Ok(())
    }

    fn commit_layout(
        &mut self,
        page: usize,
        layout: crate::layout::Layout,
        selection: &[u64],
        options: crate::layout::LayoutOptions,
        inside: Option<u64>,
    ) -> Result<bool> {
        use crate::layout::{Direction, Layout};
        ensure!(
            options.spacing.is_finite() && options.spacing >= 0.,
            "invalid layout spacing"
        );
        let p = self.pages.get(page).context("missing page")?;
        let mut updated = p.clone();
        let mut flow = HashMap::new();
        if inside.is_some() || options.arrange_contents {
            let mut scope = p.below(selection.to_vec());
            scope.extend(selection.iter().copied());
            let mut children = HashMap::<u64, Vec<u64>>::new();
            for node in &p.nodes {
                if let Some(id) = node.group_id {
                    children.entry(id).or_default().push(node.id);
                }
            }
            let indices: HashMap<_, _> =
                p.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
            // A pool's lane stack is structural. Arrange each lane's
            // contents independently instead of scattering the lanes.
            let pool = inside.filter(|id| {
                matches!(
                    p.nodes[indices[id]].source_style.lanes(),
                    lane::Lanes::Stack { .. }
                )
            });
            for parent in p.parent_first()?.into_iter().rev() {
                let requested = options.arrange_contents
                    || Some(parent.id) == inside
                    || pool.is_some_and(|id| parent.group_id == Some(id));
                if !requested
                    || !parent.layout_container()
                    || matches!(parent.source_style.lanes(), lane::Lanes::Stack { .. })
                    || (!selection.is_empty() && !scope.contains(&parent.id))
                {
                    continue;
                }
                let Some(ids) = children.get(&parent.id) else {
                    continue;
                };
                if let [id] = ids[..] {
                    // Alone it stays, but it may have grown.
                    let i = indices[&id];
                    if updated.nodes[i].bounds == p.nodes[i].bounds {
                        continue;
                    }
                } else {
                    let positions =
                        crate::layout::arrange(&updated, layout, ids, options, &mut flow);
                    flow.clear();
                    for (node, b) in updated.nodes.iter_mut().zip(positions) {
                        node.bounds = b;
                    }
                }
                // Grow to contain the new rows without moving the frame origin.
                let index = indices[&parent.id];
                let mut bounds = updated.nodes[index].bounds;
                if !parent.locked && p.layers[parent.layer].editable() {
                    for id in ids {
                        let b = updated.nodes[indices[id]].bounds;
                        bounds.w = bounds.w.max(b.x + b.w - bounds.x);
                        bounds.h = bounds.h.max(b.y + b.h - bounds.y);
                    }
                    updated.nodes[index].bounds = bounds;
                }
            }
        }
        let boxes = if inside.is_some() {
            updated.nodes.iter().map(|n| n.bounds).collect()
        } else {
            crate::layout::arrange(&updated, layout, selection, options, &mut flow)
        };
        let (mut width, mut height) = (p.width, p.height);
        for (&b, node) in boxes.iter().zip(&p.nodes) {
            if b == node.bounds || node.locked || !p.layers[node.layer].editable() {
                continue;
            }
            validate_box(b)?;
            width = width.max(b.x + b.w + 40.);
            height = height.max(b.y + b.h + 40.);
        }
        validate_size(width, height)?;
        let positions: HashMap<_, _> = p.nodes.iter().map(|n| (n.id, n.base())).collect();
        // A group without a size grows with what is in it.
        let frames = p.nodes.iter().filter(|n| n.fit.is_none());
        let frames: HashMap<_, _> = frames.map(|n| (n.id, n.bounds)).collect();
        let mut moves = HashMap::new();
        for ((node, old), b) in updated.nodes.iter_mut().zip(&p.nodes).zip(boxes) {
            node.bounds = b;
            if b != old.bounds {
                moves.insert(node.id, (b.x - old.bounds.x, b.y - old.bounds.y));
            }
        }
        if moves.is_empty() {
            return Ok(false);
        }
        ensure!(
            approx_pages_bytes(&self.pages) <= MAX_HISTORY_BYTES,
            "layout exceeds undo budget"
        );
        // A partial selection can span several lanes. Reject the whole edit
        // if it would push a child out of a stationary, unselected frame.
        if !selection.is_empty() && inside.is_none() {
            for node in &updated.nodes {
                if let Some(parent) = node.group_id
                    && moves.contains_key(&node.id)
                    && !moves.contains_key(&parent)
                    && let Some(frame) = frames.get(&parent)
                {
                    let b = node.bounds;
                    if !frame.contains(b.x, b.y) || !frame.contains(b.x + b.w, b.y + b.h) {
                        return Ok(false);
                    }
                }
            }
        }
        // Unlike dragging, automatic placement must never adopt a new parent.
        for (node, old) in updated.nodes.iter_mut().zip(&p.nodes) {
            if let Some(id) = node.group_id {
                let delta = |id| moves.get(&id).copied().unwrap_or_default();
                if delta(id) != delta(node.id) {
                    node.local_position = None;
                } else if moves.contains_key(&id) {
                    node.local_position = Some(old.relative_to(positions[&id]));
                }
            }
        }
        for edge in &mut updated.edges {
            DiagramPage::translate_edge(edge, &moves, &positions)?;
        }
        updated.settle(&moves.into_keys().collect::<Vec<_>>());
        // Point automatic curves along the new flow. Leave imported anchors,
        // manual bends and connectors to shapes outside the move untouched.
        let bounds: HashMap<_, _> = updated
            .nodes
            .iter()
            .filter(|n| flow.contains_key(&n.id))
            .map(|n| (n.id, n.bounds))
            .collect();
        let left = bounds.values().map(|b| b.x).fold(f32::INFINITY, f32::min) - 32.;
        let top = bounds.values().map(|b| b.y).fold(f32::INFINITY, f32::min) - 32.;
        let right = bounds
            .values()
            .map(|b| b.x + b.w)
            .fold(f32::NEG_INFINITY, f32::max)
            + 32.;
        let mut band_top = HashMap::new();
        let mut rank_top = HashMap::new();
        for (&id, b) in &bounds {
            let t = rank_top.entry(flow[&id].0).or_insert(b.y);
            *t = t.min(b.y);
            let y = band_top.entry(flow[&id].1).or_insert(b.y);
            *y = y.min(b.y);
        }
        for edge in &mut updated.edges {
            if !edge.sleek
                || !edge.curved
                || !edge.waypoints.is_empty()
                || !updated.layers[edge.layer].editable()
                || edge.locked
            {
                continue;
            }
            let (Some((a, from)), Some((b, to))) = (&mut edge.from_node, &mut edge.to_node) else {
                continue;
            };
            let (Some(&(r, u)), Some(&(s, v))) = (flow.get(a), flow.get(b)) else {
                continue;
            };
            if a == b {
                continue;
            }
            let start = bounds[a].center();
            let end = bounds[b].center();
            let ports = match (layout, options.direction) {
                (Layout::Tree | Layout::Organization | Layout::Layered, Direction::LeftToRight) => {
                    Layout::LeftToRight.ports()
                }
                (Layout::Tree | Layout::Organization | Layout::Layered, Direction::RightToLeft) => {
                    Layout::RightToLeft.ports()
                }
                (Layout::Tree | Layout::Organization | Layout::Layered, Direction::Up) => {
                    (Port::North, Port::South)
                }
                _ => layout.ports(),
            };
            (*from, *to) = if s <= r {
                // A return leaves through a free gutter, outside the ranks.
                if matches!(ports.0, Port::South | Port::North) {
                    edge.waypoints = vec![
                        (left, start.1),
                        (left, start.1 - 24.),
                        (left, end.1 + 24.),
                        (left, end.1),
                    ];
                    (Port::West, Port::West)
                } else if u == v + 1 {
                    let y = band_top[&u] - 44.;
                    edge.waypoints = vec![(start.0, y), (end.0, y)];
                    (Port::North, Port::South)
                } else {
                    let y = if u == 0 { top } else { band_top[&u] - 32. };
                    edge.waypoints = vec![(start.0, y), (left, y), (left, end.1)];
                    (Port::North, Port::West)
                }
            } else if u != v && bounds[b].y > rank_top[&s] {
                // Reach lower siblings around the outside of the turn,
                // keeping the arrow out of the first sibling's label.
                let west = (ports.0 == Port::West) != (u % 2 == 1);
                let (x, side) = if west {
                    (left, Port::West)
                } else {
                    (right, Port::East)
                };
                edge.waypoints = vec![(x, start.1), (x, end.1)];
                (side, side)
            } else if u != v {
                (Port::South, Port::North)
            } else if u % 2 == 1 {
                (ports.1, ports.0)
            } else {
                ports
            };
        }
        updated.width = width;
        updated.height = height;
        self.checkpoint();
        self.pages[page] = updated;
        Ok(true)
    }
    /// Add a new shape or text node onto `page_idx`, returning its stable node ID.
    pub fn add_node(
        &mut self,
        page: usize,
        kind: NodeKind,
        bounds: Box2,
        label: impl Into<String>,
    ) -> Result<u64> {
        self.insert_node(page, 0, kind, bounds, label)
    }
    pub fn insert_node(
        &mut self,
        page_idx: usize,
        layer: usize,
        kind: NodeKind,
        bounds: Box2,
        label: impl Into<String>,
    ) -> Result<u64> {
        let label = label.into();
        ensure!(
            label.len() <= MAX_LABEL_BYTES,
            "node label exceeds size limit"
        );
        self.check_insert(page_idx, layer, 1, label.len())?;
        validate_box(bounds)?;
        self.checkpoint();
        let id = self.alloc_id();
        let mut node = DiagramNode::fresh(id, kind, bounds, label, layer);
        node.group_id = self.pages[page_idx].container(bounds, layer);
        self.pages[page_idx].ink_new(&mut node);
        self.pages[page_idx].nodes.push(node);
        Ok(id)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn drop_file(
        &mut self,
        page: usize,
        file: &crate::cloud::LocalFile,
        x: f32,
        y: f32,
    ) -> Result<u64> {
        self.drop_file_on_layer(page, 0, file, x, y)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn drop_file_on_layer(
        &mut self,
        page: usize,
        layer: usize,
        file: &crate::cloud::LocalFile,
        x: f32,
        y: f32,
    ) -> Result<u64> {
        let (image, style) = file.portable()?;
        let id = self.insert_node(
            page,
            layer,
            NodeKind::Rectangle,
            Box2::new(x, y, 64., 64.),
            &file.name,
        )?;
        let n = self.pages[page].nodes.last_mut().unwrap();
        n.cloud_style = Some(style.into());
        n.set_local(image);
        Ok(id)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn restore_files(&mut self, files: &[crate::cloud::LocalFile]) -> Result<usize> {
        ensure!(files.len() <= 2048, "folder limit");
        let selected: HashMap<_, _> = files.iter().map(|f| (&*f.key, f)).collect();
        let mut loaded = HashMap::new();
        for n in self.pages.iter().flat_map(|page| &page.nodes) {
            if let Some(key) = n.file_key()
                && let Some(file) = selected.get(key)
                && !loaded.contains_key(key)
            {
                ensure!(loaded.len() < 16, "local artwork budget");
                loaded.insert(file.key.clone(), file.portable()?);
            }
        }
        for n in self.pages.iter_mut().flat_map(|page| &mut page.nodes) {
            if let Some((image, style)) = n.file_key().and_then(|key| loaded.get(key)) {
                n.cloud_style = Some(style.clone().into());
                n.set_local(image.clone());
            }
        }
        Ok(loaded.len())
    }
    pub fn drop_product(
        &mut self,
        page: usize,
        layer: usize,
        p: &crate::cloud::Product,
        x: f32,
        y: f32,
        _ar: bool,
    ) -> Result<u64> {
        let id = self.insert_node(
            page,
            layer,
            NodeKind::RoundedRect,
            Box2::new(x, y, 80., 64.),
            p.name,
        )?;
        let n = self.pages[page].nodes.last_mut().unwrap();
        n.cloud_style = Some(p.style.into());
        n.headline = false;
        n.font_family = "Alexandria".into();
        n.rtl = Some(false);
        Ok(id)
    }
    pub fn apply_icons(&mut self, set: &mut crate::cloud::Library, dark: bool) {
        for n in self.pages.iter_mut().flat_map(|p| p.nodes.iter_mut()) {
            if let Some(raw) = n.cloud_style.as_deref() {
                if crate::cloud::has_product_picture(raw) {
                    continue;
                }
                if let Some(art) = set.lookup_variant(raw, dark) {
                    n.rotation_deg = 0.;
                    let style = crate::cloud::portable_style(raw, set.artwork(raw, dark));
                    n.cloud_style = Some(style.into());
                    n.art = Some(art);
                    n.picture = None;
                } else if let Some(png) = set.lookup_png(raw, dark) {
                    n.rotation_deg = 0.;
                    n.art = None;
                    let style = crate::cloud::inline_art(raw, "png", png.data());
                    n.cloud_style = Some(style.into());
                    n.picture = Some(png.0);
                }
            }
        }
    }
    fn check_insert(&self, page: usize, layer: usize, count: usize, labels: usize) -> Result<()> {
        let dest = self.pages.get(page).context("page index out of bounds")?;
        ensure!(
            dest.layers.get(layer).is_some_and(Layer::editable),
            "layer unavailable"
        );
        ensure!(
            dest.cells() + dest.layers.len() - 1 + count <= MAX_CELLS_PER_PAGE,
            "page cell limit exceeded"
        );
        ensure!(
            session_text_bytes(&self.pages).saturating_add(labels) <= MAX_SESSION_TEXT_BYTES,
            "session text budget exceeded"
        );
        Ok(())
    }

    /// Paste a selection from one source page as a single undoable edit.
    ///
    /// Pass cloned nodes, even from another session, in the desired stacking
    /// order. Offsets use page coordinates. Returns the fresh destination IDs
    /// in input order so a caller can reconnect edges. Internal parent links
    /// are remapped. Roots use the frame at the destination, if any.
    /// Invalid coordinates, IDs or limits reject the entire selection.
    pub fn paste_nodes(
        &mut self,
        page: usize,
        layer: usize,
        nodes: &[DiagramNode],
        dx: f32,
        dy: f32,
    ) -> Result<Vec<u64>> {
        self.paste_cells(page, layer, nodes, &[], (dx, dy), &[])
    }

    fn paste_cells(
        &mut self,
        page: usize,
        layer: usize,
        nodes: &[DiagramNode],
        edges: &[DiagramEdge],
        (dx, dy): (f32, f32),
        layers: &[Layer],
    ) -> Result<Vec<u64>> {
        ensure!(
            (!nodes.is_empty() || !edges.is_empty())
                && nodes.len() + edges.len() <= MAX_CELLS_PER_PAGE,
            "invalid selection size"
        );
        let labels = nodes
            .iter()
            .map(|n| n.label.len())
            .fold(0usize, usize::saturating_add);
        let labels = edges
            .iter()
            .fold(labels, |sum, e| sum.saturating_add(e.label.len()));
        ensure!(
            caption_bytes(self.pages.iter().flat_map(|p| &p.edges).chain(edges))
                <= MAX_SESSION_TEXT_BYTES,
            "text limit"
        );
        self.check_insert(page, layer, nodes.len() + edges.len(), labels)?;
        let markup = self
            .pages
            .iter()
            .flat_map(|p| &p.nodes)
            .chain(nodes)
            .filter_map(|n| n.html_label.as_deref())
            .chain(
                self.pages
                    .iter()
                    .flat_map(|p| &p.edges)
                    .chain(edges)
                    .flat_map(|e| {
                        let more = e.labels.iter().filter_map(|l| l.html.as_deref());
                        e.html_label.as_deref().into_iter().chain(more)
                    }),
            )
            .map(str::len)
            .fold(0usize, usize::saturating_add);
        ensure!(
            markup <= crate::formats::XML_LIMIT,
            "markup exceeds XML limit"
        );
        let bytes = self
            .pages
            .iter()
            .flat_map(|p| &p.nodes)
            .chain(nodes)
            .filter_map(|n| n.picture.as_ref())
            .map(|p| p.style.len())
            .fold(0usize, usize::saturating_add);
        ensure!(bytes <= crate::MAX_DOCUMENT_BYTES, crate::FILE_TOO_LARGE);
        let mut ids = HashMap::new();
        let mut next = self.next_id;
        for n in nodes {
            ensure!(ids.insert(n.id, next).is_none(), "duplicate source id");
            next = next.checked_add(1).context("id overflow")?;
            ensure!(
                n.label.len() <= MAX_LABEL_BYTES
                    && (1.0..=512.).contains(&n.font_size)
                    && (0.0..=64.).contains(&n.stroke_width)
                    && n.rotation_deg.is_finite()
                    && n.radius.is_none_or(|v| (0.0..=MAX_COORD).contains(&v)),
                "invalid node"
            );
        }
        let mut dest = self.pages[page].clone();
        let mut layer_map = HashMap::new();
        let used: std::collections::BTreeSet<_> = nodes
            .iter()
            .map(|n| n.layer)
            .chain(edges.iter().map(|e| e.layer))
            .collect();
        if used.len() > 1 && !layers.is_empty() {
            for i in used {
                let source = layers.get(i).context("missing source layer")?;
                let target = if let Some(index) = dest
                    .layers
                    .iter()
                    .position(|l| l.name == source.name && l.editable())
                {
                    index
                } else {
                    dest.layers.push(Layer {
                        name: source.name.clone(),
                        hidden: false,
                        locked: false,
                    });
                    dest.layers.len() - 1
                };
                layer_map.insert(i, target);
            }
        }
        let added = &dest.layers[self.pages[page].layers.len()..];
        self.check_insert(
            page,
            layer,
            nodes.len() + edges.len() + added.len(),
            labels + added.iter().map(|l| l.name.len()).sum::<usize>(),
        )?;
        let mut pasted = Vec::with_capacity(nodes.len());
        for source in nodes {
            let mut n = source.clone();
            n.id = ids[&source.id];
            n.local_position = None;
            n.bounds.x += dx;
            n.bounds.y += dy;
            validate_box(n.bounds)?;
            n.layer = *layer_map.get(&source.layer).unwrap_or(&layer);
            n.group_id = source
                .group_id
                .and_then(|id| ids.get(&id).copied())
                .or_else(|| self.pages[page].container(n.bounds, n.layer));
            pasted.push(n.id);
            dest.nodes.push(n);
        }
        for source in edges {
            let mut e = source.clone();
            e.id = next;
            next = next.checked_add(1).context("id overflow")?;
            for l in &mut e.labels {
                l.id = next;
                next = next.checked_add(1).context("id overflow")?;
            }
            e.layer = *layer_map.get(&source.layer).unwrap_or(&layer);
            e.group_id = e.group_id.and_then(|i| ids.get(&i).copied());
            e.local_from = None;
            e.local_to = None;
            e.local_waypoints = None;
            for (id, _) in [&mut e.from_node, &mut e.to_node].into_iter().flatten() {
                *id = *ids.get(id).context("missing copied terminal")?;
            }
            for (x, y) in e
                .waypoints
                .iter_mut()
                .chain(e.from_point.iter_mut())
                .chain(e.to_point.iter_mut())
            {
                *x += dx;
                *y += dy;
                ensure!(
                    x.abs() <= MAX_COORD && y.abs() <= MAX_COORD,
                    "invalid paste position"
                );
            }
            dest.edges.push(e);
        }
        dest.parent_first()?;
        dest.refit();
        self.checkpoint();
        self.next_id = next;
        self.pages[page] = dest;
        Ok(pasted)
    }

    pub fn drop_icon(
        &mut self,
        page: usize,
        layer: usize,
        icon: &crate::cloud::Icon,
        x: f32,
        y: f32,
        ar: bool,
    ) -> Result<u64> {
        ensure!(
            icon.style.len() <= crate::cloud::MAX_STYLE_BYTES,
            "unregistered icon"
        );
        let art = icon.light.load()?;
        let b = Box2::new(x, y, icon.size.0 as f32, icon.size.1 as f32);
        let id = self.insert_node(
            page,
            layer,
            NodeKind::Rectangle,
            b,
            if ar { &*icon.ar } else { &*icon.en },
        )?;
        let node = self.pages[page].nodes.last_mut().unwrap();
        node.headline = false;
        let style = crate::cloud::portable_style(&icon.style, Some(&icon.light));
        node.cloud_style = Some(style.into());
        node.art = Some(art);
        node.rtl = Some(ar && icon.ar != icon.en);
        Ok(id)
    }
    pub fn drop_symbol(
        &mut self,
        page: usize,
        name: &str,
        x: f32,
        y: f32,
        dark: bool,
    ) -> Result<u64> {
        let tree = crate::cloud::symbol(name, dark)?;
        let id = self.add_node(page, NodeKind::Rectangle, Box2::new(x, y, 56., 56.), name)?;
        let n = self.pages[page].nodes.last_mut().unwrap();
        n.headline = false;
        n.art = dark.then_some(tree);
        n.stroke = crate::cloud::SIGN_INK;
        n.cloud_style = Some(
            format!(
                "shape=mxgraph.rosoom.{};verticalLabelPosition=bottom;verticalAlign=top;html=0;",
                name.replace(' ', "_")
            )
            .into(),
        );
        Ok(id)
    }
    pub fn add_frame(&mut self, page: usize, b: Box2, label: &str) -> Result<u64> {
        self.insert_frame(page, 0, b, label)
    }
    pub fn insert_frame(&mut self, page: usize, layer: usize, b: Box2, label: &str) -> Result<u64> {
        let id = self.insert_node(page, layer, NodeKind::RoundedRect, b, label)?;
        let node = self.pages[page].nodes.last_mut().unwrap();
        node.frame = Some(false);
        node.radius = Some(8.);
        node.fill = Some([113, 158, 200, 20]);
        node.stroke = [115, 149, 186, 255];
        let parent = node.group_id;
        for child in &mut self.pages[page].nodes {
            let c = child.bounds;
            if child.id != id
                && child.layer == layer
                && child.group_id == parent
                && (b.w > c.w || b.h > c.h)
                && b.contains(c.x, c.y)
                && b.contains(c.x + c.w, c.y + c.h)
            {
                child.group_id = Some(id);
                child.local_position = None;
            }
        }
        Ok(id)
    }
    pub fn fold_frame(&mut self, page: usize, id: u64, fold: bool) -> Result<()> {
        let pos = self
            .pages
            .get(page)
            .and_then(|p| {
                p.nodes
                    .iter()
                    .position(|n| n.id == id && n.frame.is_some() && !n.locked)
            })
            .ok_or_else(|| anyhow::anyhow!("unknown or locked frame"))?;
        self.checkpoint();
        self.pages[page].nodes[pos].frame = Some(fold);
        Ok(())
    }
    /// Translate node `node_id` by `(dx, dy)` (port-attached edges automatically follow).
    pub fn move_node(&mut self, page_idx: usize, node_id: u64, dx: f32, dy: f32) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        ensure!(
            dx.is_finite() && dy.is_finite() && dx.abs() <= MAX_COORD && dy.abs() <= MAX_COORD,
            "invalid translation delta"
        );
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| n.id == node_id && self.pages[page_idx].layers[n.layer].editable())
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        ensure!(!self.pages[page_idx].nodes[pos].locked, "node is locked");
        let mut next = self.pages[page_idx].nodes[pos].bounds;
        next.x += dx;
        next.y += dy;
        validate_box(next)?;
        let page = &self.pages[page_idx];
        let node = &page.nodes[pos];
        let mut next = page.rack_drop(&node.source_style, node.layer, Some(node_id), next)?;
        if node.source_style.is_wall() || node.source_style.is_opening() {
            let walls: Vec<_> = page
                .nodes
                .iter()
                .filter(|n| {
                    n.id != node_id
                        && n.layer == node.layer
                        && n.source_style.is_wall()
                        && n.rotation_deg.abs() < 0.1
                })
                .map(|n| (n.id, n.bounds, n.source_style.as_ref()))
                .collect();
            let (snapped, nr, _) = crate::shapes::floorplan::snap_on_walls(
                &node.source_style,
                next,
                node.rotation_deg,
                &walls,
            );
            if (nr - node.rotation_deg).abs() < 0.1 {
                next = snapped;
            }
        }
        validate_box(next)?;
        let mut movement = self.pages[page_idx].movement(pos, next)?;
        let bytes = movement.swap(&mut self.pages[page_idx]);
        self.moved(page_idx, movement, bytes);
        Ok(())
    }

    /// Remember a move. A shape that lands in a lane or frame that is painted
    /// after it goes above that, or it could no longer be seen. The groups
    /// around it that have no size of their own fit it again.
    fn moved(&mut self, page: usize, mut movement: Movement, bytes: usize) {
        let nodes = &self.pages[page].nodes;
        let joined: Vec<_> = movement
            .nodes
            .iter()
            .map(|(i, _, parent, _)| (&nodes[*i], *parent))
            .filter(|(n, parent)| n.group_id.is_some() && n.group_id != *parent)
            .map(|(n, _)| n.id)
            .collect();
        let raised = self.pages[page].raised(&joined);
        let now = &self.pages[page];
        if raised.is_none() && (!now.is_in_fitted(&movement) || now.misfits().is_empty()) {
            self.record(bytes, Some(Change::Move(page, movement)));
            return;
        }
        movement.swap(&mut self.pages[page]);
        self.checkpoint();
        movement.swap(&mut self.pages[page]);
        if let Some(order) = raised {
            self.pages[page].nodes = order;
        }
        self.pages[page].refit();
    }

    /// Resize node `node_id` to `new_bounds`.
    pub fn resize_node(&mut self, page_idx: usize, node_id: u64, new_bounds: Box2) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        validate_box(new_bounds)?;
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| n.id == node_id && self.pages[page_idx].layers[n.layer].editable())
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        ensure!(!self.pages[page_idx].nodes[pos].locked, "node is locked");
        if self.resize_table(page_idx, node_id, new_bounds)?
            || self.resize_pool(page_idx, node_id, new_bounds)?
        {
            return Ok(());
        }
        let page = &self.pages[page_idx];
        let old = page.nodes[pos].bounds;
        if page.nodes[pos].fit.is_some() {
            let there = Box2::new(new_bounds.x, new_bounds.y, old.w, old.h);
            let mut updated = page.translated(&[(pos, there)])?;
            if (old.w, old.h) != (new_bounds.w, new_bounds.h) {
                updated.stretch(node_id, new_bounds)?;
            }
            updated.raise(&[node_id]);
            self.checkpoint();
            self.pages[page_idx] = updated;
            return Ok(());
        }
        let mut updated = page.translated(&[(pos, new_bounds)])?;
        if page.nodes[pos].frame == Some(false) && (old.w, old.h) != (new_bounds.w, new_bounds.h) {
            updated.scale_contents(node_id, old, new_bounds)?;
        }
        self.checkpoint();
        self.pages[page_idx] = updated;
        let node = &mut self.pages[page_idx].nodes[pos];
        if (new_bounds.w, new_bounds.h) != (node.bounds.w, node.bounds.h) {
            // Detach the resized node from other instances of its old size.
            node.source_style = node.source_style.to_string().into();
        }
        node.bounds = new_bounds;
        self.pages[page_idx].settle(&[node_id]);
        self.pages[page_idx].raise(&[node_id]);
        Ok(())
    }

    /// Rotate node `node_id` to `degrees` (normalized to `[0, 360)`).
    pub fn rotate_node(&mut self, page_idx: usize, node_id: u64, degrees: f32) -> Result<()> {
        self.rotate_nodes(page_idx, &[node_id], degrees)
    }

    /// Set a common angle in a single edit. Official artwork stays upright.
    pub fn rotate_nodes(&mut self, page_idx: usize, ids: &[u64], degrees: f32) -> Result<()> {
        let page = self
            .pages
            .get(page_idx)
            .context("page index out of bounds")?;
        ensure!(degrees.is_finite(), "rotation must be finite");
        let mut wanted: HashSet<_> = ids.iter().copied().collect();
        let mut positions = Vec::new();
        for (i, n) in page.nodes.iter().enumerate() {
            if wanted.remove(&n.id) {
                ensure!(
                    page.layers[n.layer].editable() && !n.locked,
                    "node is locked"
                );
                // A table would turn without its rows.
                if !n.group && !n.is_official_logo() && !page.in_table(n) {
                    positions.push(i);
                }
            }
        }
        ensure!(wanted.is_empty(), "node not found");
        if !positions.is_empty() {
            self.checkpoint();
            for i in positions {
                self.pages[page_idx].nodes[i].rotation_deg = degrees.rem_euclid(360.);
            }
            self.pages[page_idx].settle(ids);
        }
        Ok(())
    }

    /// Update label text and optional RTL direction on `node_id`.
    pub fn set_node_label(
        &mut self,
        page_idx: usize,
        node_id: u64,
        label: impl Into<String>,
        rtl: Option<bool>,
    ) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        let label = label.into();
        ensure!(
            label.len() <= MAX_LABEL_BYTES,
            "node label exceeds size limit"
        );
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| {
                n.id == node_id && !n.locked && self.pages[page_idx].layers[n.layer].editable()
            })
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        let old = &self.pages[page_idx].nodes[pos];
        let old_len = old.label.len();
        let next_total = session_text_bytes(&self.pages)
            .saturating_sub(old_len)
            .saturating_add(label.len());
        ensure!(
            next_total <= MAX_SESSION_TEXT_BYTES,
            "session text budget exceeded"
        );
        let has_text = !label.is_empty();
        let edit = prepare_label(old.html_label.as_deref(), &old.label, label)?;
        self.checkpoint_node(page_idx, pos);
        let node = &mut self.pages[page_idx].nodes[pos];
        if node.is_mute() && has_text {
            // Where draw.io puts the label of a group.
            node.source_style = "group;".to_owned().into();
        }
        if node.source_style.is_dimension() {
            let mut st = node.source_style.to_string();
            set_style(&mut st, "rosoomDimAuto", (!has_text).then_some("1"));
            node.source_style = st.into();
        }
        if !matches!(edit, LabelEdit::Same) {
            node.html_edited = true;
            sheet::forget_label_key(node);
        }
        update_label(
            &mut node.label,
            &mut node.html_label,
            &mut node.runs,
            &mut node.lost_formatting,
            edit,
        );
        node.rtl = rtl;
        Ok(())
    }

    pub fn move_shape_handle(
        &mut self,
        page: usize,
        id: u64,
        name: &str,
        point: (f32, f32),
    ) -> Result<()> {
        let node = self
            .pages
            .get(page)
            .and_then(|p| p.nodes.iter().find(|n| n.id == id))
            .ok_or_else(|| anyhow::anyhow!("missing node"))?;
        let b = node.bounds;
        let (x, y) = rotate_point(point, b.center(), -node.rotation_deg);
        ensure!(x.is_finite() && y.is_finite(), "invalid pointer");
        let style = &node.source_style;
        let flag = |s: &str| style.split(';').any(|v| v == s);
        let short = b.w.min(b.h);
        let handle = crate::shapes::adjustments(style, b).find(|a| a.name == name);
        if let Some(handle) = handle {
            return self.set_shape_handle(page, id, name, handle.at((x, y)));
        }
        let value = match name {
            "startSize" if flag("horizontal=0") => {
                if flag("flipH=1") {
                    b.x + b.w - x
                } else {
                    x - b.x
                }
            }
            .clamp(0., b.w),
            "startSize" if flag("flipV=1") => (b.y + b.h - y).clamp(0., b.h),
            "startSize" => (y - b.y).clamp(0., b.h),
            "arcSize" => {
                let radius = (x - b.x).clamp(0., short / 2.);
                if node.radius.is_some() || flag("absoluteArcSize=1") {
                    radius * 2.
                } else {
                    100. * radius / short
                }
            }
            "width" | "base" => (x - b.x).clamp(0., b.w),
            "height" => (y - b.y).clamp(0., b.h),
            "position" | "position2" => ((x - b.x) / b.w).clamp(0., 1.),
            "size" if style.contains("cylinder") => (y - b.y).clamp(0., b.h / 2.),
            "size" if style.contains("callout") => (b.y + b.h - y).clamp(0., b.h),
            "size" if style.contains("document") => ((b.y + b.h - y) / b.h).clamp(0., 1.),
            "size" if style.contains("note") => (b.x + b.w - x).clamp(0., short),
            "size" if flag("fixedSize=1") => (x - b.x).clamp(0., b.w / 2.),
            "size" => ((x - b.x) / b.w).clamp(0., 0.5),
            _ => bail!("unknown adjustment"),
        };
        self.set_shape_handle(page, id, name, value)
    }
    pub fn set_shape_handle(&mut self, page: usize, id: u64, name: &str, value: f32) -> Result<()> {
        let nodes = &self
            .pages
            .get(page)
            .ok_or_else(|| anyhow::anyhow!("missing page"))?
            .nodes;
        let pos = nodes
            .iter()
            .position(|n| n.id == id && !n.locked && self.pages[page].layers[n.layer].editable())
            .ok_or_else(|| anyhow::anyhow!("missing or locked node"))?;
        let n = &nodes[pos];
        let style = if n.source_style.is_empty() {
            self.pages[page].unsaid_style(n)
        } else {
            &n.source_style
        };
        ensure!(
            crate::shapes::handles(style).contains(&name) && (0.0..=MAX_COORD).contains(&value),
            "invalid handle"
        );
        let b = n.bounds;
        let flag = |part| style.split(';').any(|p| p == part);
        let limit = match (name, crate::shapes::key(style)) {
            ("arcSize", _) if n.radius.is_none() && !flag("absoluteArcSize=1") => 50.,
            ("arcSize", _) | ("size", "note") => b.w.min(b.h),
            ("startSize", _) if flag("horizontal=0") => b.w,
            ("width" | "base", _) => b.w,
            ("startSize" | "height", _) | ("size", "callout") => b.h,
            ("size", "cylinder3") => b.h / 2.,
            ("size", "document") | ("position" | "position2", _) => 1.,
            ("size", _) if flag("fixedSize=1") => b.w / 2.,
            _ => 0.5,
        };
        let limit = crate::shapes::adjustments(style, b)
            .find(|a| a.name == name)
            .map_or(limit, |a| a.maximum);
        let value = value.min(limit);
        let mut next = style
            .split(';')
            .filter(|s| !s.is_empty() && s.split_once('=').is_none_or(|(k, _)| k != name))
            .collect::<Vec<_>>()
            .join(";");
        next.push_str(&format!(";{name}={value};"));
        ensure!(next.len() <= 4096, "style limit");
        self.checkpoint();
        let sheet = &self.pages[page];
        let mut node = sheet.nodes[pos].clone();
        if name == "arcSize" && node.radius.is_some() {
            node.source_style = node.source_style.to_string().into();
            node.radius = Some(value * 0.5);
        } else {
            sheet.restyle(&mut node, |n| {
                n.put_style(next);
                Ok(())
            })?;
        }
        self.pages[page].nodes[pos] = node;
        Ok(())
    }

    /// Update visual style (`fill`, `stroke`, `stroke_width`, `font_size`) on `node_id`.
    pub fn set_node_style(
        &mut self,
        page_idx: usize,
        node_id: u64,
        fill: Option<Option<Color>>,
        stroke: Option<Color>,
        stroke_width: Option<f32>,
    ) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| {
                n.id == node_id && !n.locked && self.pages[page_idx].layers[n.layer].editable()
            })
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        if let Some(sw) = stroke_width {
            ensure!(
                sw.is_finite() && (0.0..=64.0).contains(&sw),
                "invalid stroke width"
            );
        }
        self.checkpoint();
        let node = &mut self.pages[page_idx].nodes[pos];
        if let Some(f) = fill {
            node.fill = f;
        }
        if let Some(sc) = stroke {
            node.stroke = sc;
        }
        if let Some(sw) = stroke_width {
            node.stroke_width = sw;
        }
        Ok(())
    }

    /// Delete node `node_id` and detach any connected edges (preserving their last anchor coords).
    pub fn delete_node(&mut self, page_idx: usize, node_id: u64) -> Result<()> {
        self.delete_nodes(page_idx, &[node_id])
    }

    /// Validate the entire selection before creating a single undo checkpoint.
    pub fn delete_nodes(&mut self, page_idx: usize, node_ids: &[u64]) -> Result<()> {
        let page = self
            .pages
            .get(page_idx)
            .context("page index out of bounds")?;
        if page.nodes.iter().any(|n| {
            n.group_id.is_some()
                && n.source_style.holds() == table::Holds::List
                && node_ids.contains(&n.id)
                && page.list_parent(n.id).is_some()
        }) {
            return self.remove_selection(page_idx, node_ids);
        }
        self.delete_nodes_raw(page_idx, node_ids)
    }

    fn delete_nodes_raw(&mut self, page_idx: usize, node_ids: &[u64]) -> Result<()> {
        if node_ids.is_empty() {
            return Ok(());
        }
        let mut ids: HashSet<_> = node_ids.iter().copied().collect();
        let page = &self.pages[page_idx];
        let containers = page
            .nodes
            .iter()
            .filter(|n| ids.contains(&n.id) && n.frame.is_none())
            .map(|n| n.id)
            .collect();
        // What is locked goes only with what it is in.
        let locked = page.nodes.iter().any(|n| n.locked && ids.contains(&n.id));
        ensure!(!locked, "locked node");
        ids.extend(page.below(containers));
        let present = page
            .nodes
            .iter()
            .filter(|n| ids.contains(&n.id) && page.layers[n.layer].editable())
            .count();
        ensure!(present == ids.len(), "missing or locked node");
        self.checkpoint();
        let page = &mut self.pages[page_idx];
        Self::remove_page_nodes(page, &ids);
        page.refit();
        Ok(())
    }

    fn remove_page_nodes(page: &mut DiagramPage, ids: &HashSet<u64>) {
        // A line can be in a lane that none of its shapes is in anymore.
        let elsewhere: HashSet<_> = page
            .edges
            .iter()
            .filter(|e| e.group_id.is_some_and(|id| ids.contains(&id)))
            .filter(|e| e.joins_only(|id| !ids.contains(&id)))
            .map(|e| e.id)
            .collect();
        for edge in &mut page.edges {
            if ![edge.from_node, edge.to_node]
                .iter()
                .any(|t| t.is_some_and(|(id, _)| ids.contains(&id)))
            {
                continue;
            }
            let met = ends(edge, |id| page.nodes.iter().find(|n| n.id == id));
            for (end, (terminal, point, fixing)) in met.into_iter().zip([
                (
                    &mut edge.from_node,
                    &mut edge.from_point,
                    &mut edge.from_fixing,
                ),
                (&mut edge.to_node, &mut edge.to_point, &mut edge.to_fixing),
            ]) {
                if let Some(end) = end.filter(|e| ids.contains(&e.id)) {
                    *point = Some(end.at);
                    *terminal = None;
                    *fixing = Fixing::default();
                }
            }
        }
        let removed: HashMap<_, _> = page
            .nodes
            .iter()
            .filter(|n| ids.contains(&n.id))
            .map(|n| (n.id, n.group_id))
            .collect();
        let frames: HashSet<_> = page
            .nodes
            .iter()
            .filter(|n| n.frame.is_some())
            .map(|n| n.id)
            .collect();
        page.edges.retain_mut(|e| {
            while let Some(id) = e.group_id.filter(|id| ids.contains(id)) {
                if !frames.contains(&id) && !elsewhere.contains(&e.id) {
                    return false;
                }
                e.group_id = removed[&id];
                e.local_from = None;
                e.local_to = None;
                e.local_waypoints = None;
            }
            true
        });
        page.nodes.retain(|n| !ids.contains(&n.id));
        for n in &mut page.nodes {
            for _ in 0..=removed.len() {
                let Some(parent) = n.group_id.and_then(|id| removed.get(&id)) else {
                    break;
                };
                n.group_id = *parent;
                n.local_position = None;
            }
        }
    }

    /// Move `node_id` to the front (highest z-order) of `page_idx`.
    pub fn bring_to_front(&mut self, page_idx: usize, node_id: u64) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        self.reorder_subtree(page_idx, node_id, true)
    }

    /// Move a vertex and its children behind their siblings.
    pub fn send_to_back(&mut self, page_idx: usize, node_id: u64) -> Result<()> {
        self.reorder_subtree(page_idx, node_id, false)
    }

    fn reorder_subtree(&mut self, page_idx: usize, node_id: u64, front: bool) -> Result<()> {
        let page = self
            .pages
            .get(page_idx)
            .ok_or_else(|| anyhow::anyhow!("missing page"))?;
        let node = page
            .nodes
            .iter()
            .find(|n| n.id == node_id && !n.locked && page.layers[n.layer].editable())
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        let parent = node.group_id;
        let mut ids = page.below(vec![node_id]);
        ids.insert(node_id);
        // Reparenting can leave a child earlier than its new container. Use
        // the same parent-first ordering as save before partitioning siblings.
        let order: HashMap<_, _> = page
            .parent_first()?
            .into_iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        self.checkpoint();
        let nodes = &mut self.pages[page_idx].nodes;
        nodes.sort_by_key(|n| order[&n.id]);
        // Stable ordering keeps the background below its fields.
        let start = parent
            .and_then(|id| nodes.iter().position(|n| n.id == id))
            .map_or(0, |p| p + 1);
        nodes[start..].sort_by_key(|n| ids.contains(&n.id) == front);
        Ok(())
    }

    /// Align multiple unlocked nodes on `page_idx` along `op`.
    pub fn align_nodes(&mut self, page_idx: usize, node_ids: &[u64], op: AlignOp) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        let hidden = self.pages[page_idx].hidden();
        let targets: Vec<usize> = self.pages[page_idx]
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                node_ids.contains(&n.id)
                    && !hidden.contains(&n.id)
                    && !n.locked
                    && self.pages[page_idx].layers[n.layer].editable()
            })
            .map(|(i, _)| i)
            .collect();
        if targets.len() < 2 {
            return Ok(());
        }
        let nodes = &self.pages[page_idx].nodes;
        // A turned shape is lined up as it is seen.
        let seen = |i: usize| nodes[i].seen_bounds();
        let min_x = targets
            .iter()
            .map(|&i| seen(i).x)
            .fold(f32::INFINITY, f32::min);
        let max_x = targets
            .iter()
            .map(|&i| seen(i).x + seen(i).w)
            .fold(f32::NEG_INFINITY, f32::max);
        let min_y = targets
            .iter()
            .map(|&i| seen(i).y)
            .fold(f32::INFINITY, f32::min);
        let max_y = targets
            .iter()
            .map(|&i| seen(i).y + seen(i).h)
            .fold(f32::NEG_INFINITY, f32::max);

        let mut proposed: Vec<(usize, Box2)> = Vec::with_capacity(targets.len());
        for &i in &targets {
            let mut b = seen(i);
            match op {
                AlignOp::Left => b.x = min_x,
                AlignOp::CenterH => b.x = (min_x + max_x) * 0.5 - b.w * 0.5,
                AlignOp::Right => b.x = max_x - b.w,
                AlignOp::Top => b.y = min_y,
                AlignOp::MiddleV => b.y = (min_y + max_y) * 0.5 - b.h * 0.5,
                AlignOp::Bottom => b.y = max_y - b.h,
            }
            if nodes[i].rotation_deg.abs() > 0.01 {
                let (old, mut own) = (seen(i), nodes[i].bounds);
                own.x += b.x - old.x;
                own.y += b.y - old.y;
                b = own;
            }
            validate_box(b)?;
            proposed.push((i, b));
        }

        let mut page = self.pages[page_idx].translated(&proposed)?;
        let moved: Vec<_> = proposed.iter().map(|(i, _)| page.nodes[*i].id).collect();
        page.raise(&moved);
        self.checkpoint();
        self.pages[page_idx] = page;
        Ok(())
    }

    /// Connect two nodes via ports with optional orthogonal elbow routing and label.
    pub fn add_edge(
        &mut self,
        page: usize,
        from: (u64, Port),
        to: (u64, Port),
        orthogonal: bool,
        label: impl Into<String>,
    ) -> Result<u64> {
        self.insert_edge(page, 0, from, to, (orthogonal, false), label)
    }
    pub fn insert_edge(
        &mut self,
        page_idx: usize,
        layer: usize,
        from: (u64, Port),
        to: (u64, Port),
        (orthogonal, curved): (bool, bool),
        label: impl Into<String>,
    ) -> Result<u64> {
        let kind = match (curved, orthogonal) {
            (true, _) => RouteKind::Curved,
            (_, true) => RouteKind::RightAngled,
            _ => RouteKind::Straight,
        };
        let id = self.connect(
            page_idx,
            layer,
            Terminal::Node(from.0, from.1),
            Terminal::Node(to.0, to.1),
            kind,
            label,
        )?;
        if let Some(edge) = self.pages[page_idx].edges.last_mut() {
            // Drawings made by a program keep draw.io's own routes.
            edge.auto_route = false;
            edge.waypoints.clear();
            edge.rounded = None;
        }
        Ok(id)
    }

    pub fn set_node_ink(&mut self, page: usize, id: u64, ink: Color) -> Result<()> {
        let index = self
            .pages
            .get(page)
            .and_then(|p| {
                p.nodes
                    .iter()
                    .position(|n| n.id == id && !n.locked && p.layers[n.layer].editable())
            })
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        self.checkpoint();
        let node = &mut self.pages[page].nodes[index];
        node.text_color = ink;
        node.plain_ink = false;
        Ok(())
    }

    fn edge_index(&self, page: usize, id: u64) -> Result<usize> {
        self.pages
            .get(page)
            .and_then(|p| {
                p.edges
                    .iter()
                    .position(|e| e.id == id && !e.locked && p.layers[e.layer].editable())
            })
            .ok_or_else(|| anyhow::anyhow!("edge not found"))
    }

    pub fn delete_edge(&mut self, page: usize, id: u64) -> Result<()> {
        let index = self.edge_index(page, id)?;
        self.checkpoint();
        self.pages[page].edges.remove(index);
        self.pages[page].refit();
        Ok(())
    }

    pub fn set_edge_label(
        &mut self,
        page: usize,
        id: u64,
        label: String,
        rtl: Option<bool>,
    ) -> Result<()> {
        let index = self.edge_index(page, id)?;
        ensure!(
            label.len() <= MAX_LABEL_BYTES
                && session_text_bytes(&self.pages) - self.pages[page].edges[index].label.len()
                    + label.len()
                    <= MAX_SESSION_TEXT_BYTES,
            "text limit"
        );
        let old = &self.pages[page].edges[index];
        let edit = prepare_label(old.html_label.as_deref(), &old.label, label)?;
        self.checkpoint();
        let edge = &mut self.pages[page].edges[index];
        update_label(
            &mut edge.label,
            &mut edge.html_label,
            &mut edge.runs,
            &mut edge.lost_formatting,
            edit,
        );
        edge.rtl = rtl;
        Ok(())
    }

    pub fn set_edge_style(
        &mut self,
        page: usize,
        id: u64,
        color: Color,
        width: f32,
        arrows: (bool, bool),
    ) -> Result<()> {
        let index = self.edge_index(page, id)?;
        ensure!((0.0..=64.).contains(&width), "invalid width");
        self.checkpoint();
        let edge = &mut self.pages[page].edges[index];
        if !edge.label_color_explicit && edge.label_color == Some(edge.stroke.color) {
            edge.label_color = Some(color);
        }
        edge.stroke.color = color;
        edge.restyle(&Restyle::Width(width))?;
        (edge.stroke.start_arrow, edge.stroke.end_arrow) = arrows;
        Ok(())
    }

    pub fn set_arrowhead(
        &mut self,
        page: usize,
        id: u64,
        start: bool,
        kind: Option<crate::Arrow>,
    ) -> Result<()> {
        let index = self.edge_index(page, id)?;
        self.checkpoint();
        let stroke = &mut self.pages[page].edges[index].stroke;
        if start {
            stroke.start_arrow = kind.is_some();
            stroke.start_kind = kind.unwrap_or_default();
        } else {
            stroke.end_arrow = kind.is_some();
            stroke.end_kind = kind.unwrap_or_default();
        }
        Ok(())
    }

    /// Resolve the live polyline points of `edge` on `page_idx` (dynamically tracking moved/rotated nodes).
    pub fn resolve_edge_points(&self, page_idx: usize, edge_id: u64) -> Option<Vec<(f32, f32)>> {
        let page = self.pages.get(page_idx)?;
        let edge = page.edges.iter().find(|e| e.id == edge_id)?;
        Some(compute_edge_points(page, edge))
    }

    /// Topmost node hit-test at canvas coordinates `(x, y)` (rotation-aware).
    /// None for a locked shape: see [`DiagramPage::locked_at`].
    pub fn hit_test_node(&self, page_idx: usize, x: f32, y: f32) -> Option<u64> {
        let page = self.pages.get(page_idx)?;
        let mut hit = page.seen_at(x, y)?;
        // A locked shape in a group or a table that is not locked goes with it.
        while hit.locked {
            hit = page.nodes.iter().find(|n| Some(n.id) == hit.group_id)?;
            if !hit.locked && !page.is_whole(hit) {
                return None;
            }
        }
        Some(hit.id)
    }

    /// Lower the entire edited diagram into a paintable [`crate::Document`] ready for `rosoom-render`.
    pub fn to_document(&self) -> Result<Document> {
        let mut doc = Document::default();
        for i in 0..self.pages.len() {
            doc.pages.push(self.shown_page(i).lower()?);
        }
        Ok(doc)
    }

    /// The file asks to be opened for reading.
    pub fn locked(&self) -> bool {
        self.around.locked()
    }
}

impl DiagramPage {
    /// The same for as long as this page is in the session: after a new name, a
    /// new place, undo and redo. A copy of the page has another one. It is not
    /// written into files.
    pub fn id(&self) -> u64 {
        self.id.0
    }

    /// Shapes, connectors and their further labels.
    pub(crate) fn cells(&self) -> usize {
        let labels: usize = self.edges.iter().map(|e| e.labels.len()).sum();
        self.nodes.len() + self.edges.len() + labels
    }

    fn rack_drop(&self, style: &str, layer: usize, id: Option<u64>, b: Box2) -> Result<Box2> {
        use crate::network::{builtin, rack};
        let k = crate::shapes::key(style);
        if rack(k) || !(builtin(k) || k == "mxgraph.networks.server") {
            return Ok(b);
        }
        let Some(parent) = self.container(b, layer) else {
            return Ok(b);
        };
        let Some(frame) = self.nodes.iter().find(|n| {
            n.id == parent && rack(crate::shapes::key(&n.source_style)) && n.rotation_deg == 0.
        }) else {
            return Ok(b);
        };
        let f = frame.bounds;
        let h = f.h / 8.;
        let x = if crate::shapes::key(&frame.source_style) == "netRackAr" {
            f.x
        } else {
            f.x + 0.12 * f.w
        };
        let mut slots: [Option<Box2>; 8] =
            std::array::from_fn(|i| Some(Box2::new(x, f.y + i as f32 * h, f.w * 0.88, h)));
        for n in self
            .nodes
            .iter()
            .filter(|n| n.group_id == Some(parent) && Some(n.id) != id)
        {
            for slot in &mut slots {
                if slot.is_some_and(|s| {
                    n.bounds.y < s.y + h - h * 0.001 && n.bounds.y + n.bounds.h > s.y + h * 0.001
                }) {
                    *slot = None;
                }
            }
        }
        let distance = |s: Box2| (s.center().1 - b.center().1).abs();
        slots
            .into_iter()
            .flatten()
            .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
            .context("rack is full")
    }

    fn container(&self, b: Box2, layer: usize) -> Option<u64> {
        self.container_except(b, layer, &HashSet::new())
    }
    fn container_except(&self, b: Box2, layer: usize, excluded: &HashSet<u64>) -> Option<u64> {
        self.container_among(&self.containers(), b, layer, excluded)
    }
    /// Where the shapes are that others can be dropped in. Work this out once for
    /// a move, however many shapes it moves.
    fn containers(&self) -> Vec<usize> {
        let nodes = self.nodes.iter().enumerate();
        let mut found: Vec<usize> = nodes
            .filter(|(_, n)| n.takes_shapes())
            .map(|(i, _)| i)
            .collect();
        // Looking at every shape pays only for many of them.
        if found.len() > 4 {
            let hidden = self.hidden();
            found.retain(|&i| !hidden.contains(&self.nodes[i].id));
        } else {
            found.retain(|&i| !self.is_hidden(&self.nodes[i]));
        }
        found
    }
    fn container_among(
        &self,
        containers: &[usize],
        b: Box2,
        layer: usize,
        excluded: &HashSet<u64>,
    ) -> Option<u64> {
        containers
            .iter()
            .map(|&i| &self.nodes[i])
            .filter(|n| n.layer == layer && n.takes(b) && !excluded.contains(&n.id))
            .min_by(|a, b| (a.bounds.w * a.bounds.h).total_cmp(&(b.bounds.w * b.bounds.h)))
            .map(|n| n.id)
    }
    // translated() has already moved the frame origin and its descendants.
    // Apply the scale once, including nested frames and internal manual bends.
    fn scale_contents(&mut self, id: u64, old: Box2, next: Box2) -> Result<()> {
        let children = self.below(vec![id]);
        let (sx, sy) = (next.w / old.w, next.h / old.h);
        let scale = |(x, y): (f32, f32)| (next.x + (x - next.x) * sx, next.y + (y - next.y) * sy);
        // Scale the offsets written to mxGeometry, not absolute positions.
        // Subtracting a fractional parent from an already rounded world
        // coordinate can lose a bit when the reader adds the parent back.
        let bases: HashMap<_, _> = self.nodes.iter().map(|n| (n.id, n.base())).collect();
        let offsets: HashMap<_, _> = self
            .nodes
            .iter()
            .map(|n| {
                let base = bases[&n.id];
                let mut offset = n
                    .group_id
                    .map_or((base.x, base.y), |parent| n.relative_to(bases[&parent]));
                if children.contains(&n.id) {
                    offset.0 *= sx;
                    offset.1 *= sy;
                }
                (n.id, (n.group_id, offset))
            })
            .collect();
        for n in &mut self.nodes {
            if !children.contains(&n.id) {
                continue;
            }
            ensure!(
                !n.locked && self.layers[n.layer].editable(),
                "locked frame contents"
            );
            // Match draw.io import order, from immediate parent outwards.
            let (mut parent, local) = offsets[&n.id];
            let (mut dx, mut dy) = (0., 0.);
            for _ in 0..64 {
                let Some(key) = parent else { break };
                let (ancestor, (x, y)) = offsets[&key];
                dx += x;
                dy += y;
                parent = ancestor;
            }
            ensure!(parent.is_none(), "invalid frame depth or cycle");
            n.local_position = Some(local);
            let place = (local.0 + dx, local.1 + dy);
            let corner = if n.fit.is_some() {
                scale((n.bounds.x, n.bounds.y))
            } else {
                place
            };
            let b = Box2::new(corner.0, corner.1, n.bounds.w * sx, n.bounds.h * sy);
            validate_box(b)?;
            n.rebase(b, place);
        }
        let inside = |key: &u64| *key == id || children.contains(key);
        for edge in &mut self.edges {
            let held = edge.group_id.as_ref().is_some_and(inside);
            if !(held
                || edge.from_node.is_some_and(|(k, _)| inside(&k))
                    && edge.to_node.is_some_and(|(k, _)| inside(&k)))
            {
                continue;
            }
            for point in edge
                .waypoints
                .iter_mut()
                .chain(edge.from_point.iter_mut())
                .chain(edge.to_point.iter_mut())
            {
                *point = scale(*point);
                ensure!(
                    point.0.abs() <= MAX_COORD && point.1.abs() <= MAX_COORD,
                    "frame edge outside canvas limits"
                );
            }
            edge.local_waypoints = None;
            edge.local_from = None;
            edge.local_to = None;
        }
        self.settle(&children.into_iter().collect::<Vec<_>>());
        Ok(())
    }
    fn translate_edge(
        e: &mut DiagramEdge,
        moves: &HashMap<u64, (f32, f32)>,
        positions: &HashMap<u64, Box2>,
    ) -> Result<()> {
        let parent_delta = e
            .group_id
            .and_then(|id| moves.get(&id))
            .copied()
            .unwrap_or_default();
        let parent = e
            .group_id
            .and_then(|id| positions.get(&id))
            .filter(|_| parent_delta != (0., 0.));
        if let Some(b) = parent {
            let relative = |(x, y): (f32, f32)| (x - b.x, y - b.y);
            e.local_from = e.local_from.or_else(|| e.from_point.map(relative));
            e.local_to = e.local_to.or_else(|| e.to_point.map(relative));
        }
        for point in [&mut e.from_point, &mut e.to_point].into_iter().flatten() {
            point.0 += parent_delta.0;
            point.1 += parent_delta.1;
            ensure!(
                point.0.abs() <= MAX_COORD && point.1.abs() <= MAX_COORD,
                "detached endpoint outside canvas limits"
            );
        }
        let delta = |end: Option<(u64, Port)>| {
            if end.is_none() {
                return parent_delta;
            }
            end.and_then(|(id, _)| moves.get(&id))
                .copied()
                .unwrap_or_default()
        };
        let a = delta(e.from_node);
        let b = delta(e.to_node);
        if a != parent_delta || b != parent_delta {
            e.local_waypoints = None;
        } else if let Some(bounds) = parent
            && !e.waypoints.is_empty()
        {
            e.local_waypoints.get_or_insert_with(|| {
                e.waypoints
                    .iter()
                    .map(|&(x, y)| (x - bounds.x, y - bounds.y))
                    .collect()
            });
        }
        // With one end held, the bends stay where they were put.
        if a == b && a != (0., 0.) {
            for (x, y) in &mut e.waypoints {
                *x += a.0;
                *y += a.1;
                ensure!(
                    x.abs() <= MAX_COORD && y.abs() <= MAX_COORD,
                    "waypoint outside canvas limits"
                );
            }
        }
        Ok(())
    }

    fn movement(&self, index: usize, next: Box2) -> Result<Movement> {
        let root = &self.nodes[index];
        let mut delta = Movement::default();
        // A top-level shape with no children, frames or connectors cannot
        // affect a route or a container. Avoid rebuilding hierarchy maps.
        if root.group_id.is_none()
            && self.edges.is_empty()
            && !self.layers[root.layer].hidden
            && !self
                .nodes
                .iter()
                .any(|n| n.takes_shapes() || n.group_id == Some(root.id))
        {
            delta.nodes.push((index, next, None, None));
            return Ok(delta);
        }
        if self.is_hidden(root) {
            return Ok(delta);
        }
        let children = self.below(vec![root.id]);
        let parent = if root
            .group_id
            .is_some_and(|id| self.nodes.iter().any(|p| p.id == id && !p.takes_shapes()))
        {
            root.group_id
        } else {
            self.container_among(&self.containers(), next, root.layer, &children)
        };
        let local = root.local_after_move(next, parent);
        delta.nodes.push((index, next, parent, local));
        let shift = (next.x - root.bounds.x, next.y - root.bounds.y);
        let mut moves = HashMap::from([(root.id, shift)]);
        let mut positions = HashMap::from([(root.id, root.base())]);
        if !children.is_empty() {
            positions.extend(
                self.nodes
                    .iter()
                    .filter(|n| children.contains(&n.id))
                    .map(|n| (n.id, n.base())),
            );
            for (i, n) in self
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| children.contains(&n.id))
            {
                let mut b = n.bounds;
                b.x += shift.0;
                b.y += shift.1;
                validate_box(b)?;
                moves.insert(n.id, shift);
                let local = n.group_id.map(|id| n.relative_to(positions[&id]));
                delta.nodes.push((i, b, n.group_id, local));
            }
        }
        self.moved_edges(&mut delta, &moves, &positions)?;
        Ok(delta)
    }

    fn moved_edges(
        &self,
        delta: &mut Movement,
        moves: &HashMap<u64, (f32, f32)>,
        positions: &HashMap<u64, Box2>,
    ) -> Result<()> {
        let places: HashMap<u64, Box2> = if self.edges.iter().any(|e| e.auto_route) {
            let moved = delta.nodes.iter().map(|(i, b, ..)| (self.nodes[*i].id, *b));
            moved.collect()
        } else {
            HashMap::new()
        };
        let scene = (!places.is_empty()).then(|| Scene::new(self, &places));
        let holders = delta
            .nodes
            .iter()
            .any(|(i, _, parent, _)| self.nodes[*i].group_id != *parent)
            .then(|| {
                let mut holders = self.holders();
                for (i, _, parent, _) in &delta.nodes {
                    let n = &self.nodes[*i];
                    holders.insert(n.id, (*parent, n.layer));
                }
                holders
            });
        for (i, e) in self.edges.iter().enumerate() {
            let scene = scene.as_ref().filter(|_| e.auto_route);
            let joined = [e.group_id, e.from_node.map(|t| t.0), e.to_node.map(|t| t.0)]
                .into_iter()
                .flatten()
                .any(|id| moves.contains_key(&id));
            if !joined
                && !scene
                    .is_some_and(|s| !e.locked && self.layers[e.layer].editable() && s.disturbed(e))
            {
                continue;
            }
            let mut updated = e.clone();
            Self::translate_edge(&mut updated, moves, positions)?;
            if let Some(scene) = scene.filter(|s| !s.carried(&updated)) {
                let bends = scene.bends(&updated);
                if bends != updated.waypoints {
                    updated.waypoints = bends;
                    updated.local_waypoints = None;
                }
            }
            if let Some(holders) = &holders {
                updated.follow(moves, holders);
            }
            if updated != *e {
                delta.edges.push((i, updated));
            }
        }
        Ok(())
    }

    /// The shapes in another order, if one of these is painted before the lane or
    /// frame that it is in.
    fn raised(&self, ids: &[u64]) -> Option<Vec<DiagramNode>> {
        let mut order: Option<Vec<DiagramNode>> = None;
        for id in ids {
            let nodes = order.as_ref().unwrap_or(&self.nodes);
            let at = nodes.iter().position(|n| n.id == *id)?;
            let Some(holder) = nodes[at].group_id else {
                continue;
            };
            if !nodes[at..].iter().any(|n| n.id == holder && !n.group) {
                continue;
            }
            let mut own = self.below(vec![*id]);
            own.insert(*id);
            let (up, mut rest): (Vec<_>, Vec<_>) =
                nodes.iter().cloned().partition(|n| own.contains(&n.id));
            let mut inside = self.below(vec![holder]);
            inside.insert(holder);
            let last = rest.iter().rposition(|n| inside.contains(&n.id))?;
            rest.splice(last + 1..last + 1, up);
            order = Some(rest);
        }
        order
    }

    fn raise(&mut self, ids: &[u64]) {
        if let Some(order) = self.raised(ids) {
            self.nodes = order;
        }
    }

    /// Apply one coherent edit so selected frames and their descendants travel once.
    fn translated(&self, proposed: &[(usize, Box2)]) -> Result<Self> {
        let mut page = self.clone();
        let hidden = self.hidden();
        let mut shifts = HashMap::new();
        let parents: HashMap<_, _> = self.nodes.iter().map(|n| (n.id, n.group_id)).collect();
        for &(i, b) in proposed {
            let n = &self.nodes[i];
            if hidden.contains(&n.id) {
                continue;
            }
            shifts.insert(n.id, (b.x - n.bounds.x, b.y - n.bounds.y));
        }
        let mut moves = HashMap::new();
        for n in &mut page.nodes {
            let mut cursor = Some(n.id);
            let mut delta = None;
            for _ in 0..=64 {
                let Some(id) = cursor else { break };
                if let Some(&d) = shifts.get(&id) {
                    delta = Some(d);
                }
                cursor = parents.get(&id).copied().flatten();
            }
            if let Some((dx, dy)) = delta {
                n.bounds.x += dx;
                n.bounds.y += dy;
                validate_box(n.bounds)?;
                moves.insert(n.id, (dx, dy));
            }
        }
        let containers = self.containers();
        for &(i, _) in proposed {
            let n = &page.nodes[i];
            if hidden.contains(&n.id) {
                continue;
            }
            // Resizing can place an ancestor entirely inside one of its descendants.
            if n.group_id
                .is_some_and(|id| page.nodes.iter().any(|p| p.id == id && !p.takes_shapes()))
            {
                continue;
            }
            let descendants = page.below(vec![n.id]);
            page.nodes[i].group_id =
                page.container_among(&containers, n.bounds, n.layer, &descendants);
        }
        let positions: HashMap<_, _> = self.nodes.iter().map(|n| (n.id, n.base())).collect();
        for (n, old) in page.nodes.iter_mut().zip(&self.nodes) {
            n.local_position = match n.group_id {
                Some(id) if old.group_id == Some(id) && moves.contains_key(&id) => {
                    Some(old.relative_to(positions[&id]))
                }
                _ => old.local_after_move(n.bounds, n.group_id),
            };
        }
        for e in &mut page.edges {
            Self::translate_edge(e, &moves, &positions)?;
        }
        if page
            .nodes
            .iter()
            .zip(&self.nodes)
            .any(|(n, old)| n.group_id != old.group_id)
        {
            let holders = page.holders();
            for e in &mut page.edges {
                e.follow(&moves, &holders);
            }
        }
        let moved: Vec<u64> = moves.into_keys().collect();
        page.settle(&moved);
        Ok(page)
    }
    pub(crate) fn parent_first(&self) -> Result<Vec<&DiagramNode>> {
        // Keep the existing z-order unless a child precedes its parent.
        let indexed: HashMap<_, _> = self.nodes.iter().map(|n| (n.id, n)).collect();
        let mut seen = HashSet::new();
        let mut result = Vec::with_capacity(self.nodes.len());
        let mut pending = Vec::new();
        for node in &self.nodes {
            let mut current = node;
            while !seen.contains(&current.id) {
                ensure!(pending.len() < 62, "invalid frame depth or cycle");
                pending.push(current);
                let Some(id) = current.group_id else { break };
                current = *indexed
                    .get(&id)
                    .ok_or_else(|| anyhow::anyhow!("missing parent"))?;
            }
            for n in pending.drain(..).rev() {
                seen.insert(n.id);
                result.push(n);
            }
        }
        Ok(result)
    }
    /// All shapes in these ones, at any depth.
    pub fn below(&self, mut roots: Vec<u64>) -> HashSet<u64> {
        if roots.is_empty() {
            return HashSet::new();
        }
        let mut children = HashMap::<u64, Vec<u64>>::new();
        for n in &self.nodes {
            if let Some(id) = n.group_id {
                children.entry(id).or_default().push(n.id);
            }
        }
        let mut result = HashSet::new();
        while let Some(id) = roots.pop() {
            if let Some(list) = children.remove(&id) {
                for child in list {
                    if result.insert(child) {
                        roots.push(child);
                    }
                }
            }
        }
        result
    }

    pub fn background_color(&self) -> Option<Color> {
        self.background.as_deref().and_then(crate::formats::color)
    }
    /// Lower just this page, independent of the rest of the session.
    pub fn lower(&self) -> Result<Page> {
        self.lower_with_frame_ink(None)
    }
    pub fn lower_with_frame_ink(&self, ink: Option<Color>) -> Result<Page> {
        let mut page = self.lower_unsettled(ink, None)?;
        crate::plain_ink::settle(&mut page);
        Ok(page)
    }
    /// The colours on the screen of the letters that have none in the file.
    /// Those that are black, as on a light page, are left out, but not where
    /// the page is dark itself.
    pub fn plain_inks(&self) -> HashMap<Lettering, Color> {
        let looks = self.plain_looks().into_iter();
        looks.map(|(whose, look)| (whose, look.color)).collect()
    }
    /// The same with the line around the letters where one color is not enough.
    pub fn plain_looks(&self) -> HashMap<Lettering, PlainInk> {
        if !self.plain_ink_varies() {
            return HashMap::new();
        }
        let paper = crate::plain_ink::paper(self.background_color());
        let dark = crate::plain_ink::is_dark(paper);
        let [mut looks] = self.plain_looks_on([paper]);
        looks.retain(|_, look| dark || !look.is_usual());
        looks
    }
    /// Whether letters in this color can hardly be read on the open page. New
    /// ones then get no color of their own, and are seen in one that can.
    pub(crate) fn loses(&self, ink: Color) -> bool {
        let paper = crate::plain_ink::paper(self.background_color());
        crate::picture::contrast(ink, paper) < crate::plain_ink::TEXT_RATIO
    }
    /// The letters of a new shape, before it is on the page.
    pub(crate) fn ink_new(&self, node: &mut DiagramNode) {
        if self.loses(node.text_color) {
            node.text_color = crate::plain_ink::BLACK;
            node.plain_ink = true;
        }
    }
    /// Whether letters without a color look different from place to place. If
    /// not, all of them are black.
    pub fn plain_ink_varies(&self) -> bool {
        let dark = crate::plain_ink::is_dark(crate::plain_ink::paper(self.background_color()));
        self.has_plain_ink() && (dark || self.may_be_dark())
    }
    /// Whether any letters have no color of their own.
    pub(crate) fn has_plain_ink(&self) -> bool {
        let line = |e: &DiagramEdge| e.plain_ink() || e.labels.iter().any(|l| l.plain_ink());
        self.nodes.iter().any(|n| n.plain_ink()) || self.edges.iter().any(line)
    }
    /// Whether anything on the page may be too dark for black letters. This is
    /// asked for each frame, and most pages have only light shapes.
    fn may_be_dark(&self) -> bool {
        let dark = |c: Color| c[3] > 0 && crate::plain_ink::is_dark(c);
        self.nodes.iter().any(|n| {
            let style = &n.source_style;
            let filled = if style.titled() {
                n.fills().any(|(_, c)| dark(c))
            } else {
                n.fill.is_some_and(dark)
            };
            // Most styles have no effects, so their text is not looked at.
            filled || n.is_artwork() || style.has_effects() && style.contains("gradientColor=")
        })
    }
    /// How the letters without a color look on each of these papers.
    pub(crate) fn plain_looks_on<const N: usize>(
        &self,
        papers: [Color; N],
    ) -> [HashMap<Lettering, PlainInk>; N] {
        let mut owners = Vec::new();
        let mut page = self.lower_unsettled(None, Some(&mut owners)).ok();
        let mut left = N;
        papers.map(|paper| {
            left -= 1;
            let mut looks = HashMap::new();
            // The last of them needs no copy.
            let copy = if left == 0 { page.take() } else { page.clone() };
            let Some(mut copy) = copy else {
                return looks;
            };
            for (item, look) in crate::plain_ink::settle_on(&mut copy, paper) {
                let owner = owners.partition_point(|(start, _)| *start <= item);
                if let Some((_, whose)) = owner.checked_sub(1).and_then(|i| owners.get(i)) {
                    looks.entry(*whose).or_insert(look);
                }
            }
            looks
        })
    }
    /// The same page, with letters without a color still to be given one.
    /// `owners` takes whose items begin where in the page.
    pub(crate) fn lower_unsettled(
        &self,
        ink: Option<Color>,
        mut owners: Option<&mut Vec<(usize, Lettering)>>,
    ) -> Result<Page> {
        let dp = self;
        let mut page = Page::new(&dp.name, dp.width, dp.height);
        // 1. Render shapes & labels in z-order.
        page.background = dp.background_color();
        dp.paper.paint(&mut page.items);
        let hidden = dp.hidden();
        let mut table_lines = dp.table_lines(&hidden);
        let has_schematic = dp.has_schematic_nodes();
        for (nodes, lines) in dp.paint_layers() {
            let mut layer_walls: Vec<(Box2, &str, Color, f32)> = Vec::new();
            for node in nodes.filter(|n| !hidden.contains(&n.id)) {
                if node.source_style.is_wall() && node.rotation_deg.abs() < 0.1 {
                    layer_walls.push((
                        node.bounds,
                        &node.source_style,
                        node.fill.unwrap_or(crate::shapes::floorplan::WALL_FILL),
                        node.stroke_width,
                    ));
                }
                if let Some(owners) = &mut owners {
                    owners.push((page.items.len(), Lettering::Shape(node.id)));
                }
                let mut group_items = Vec::new();
                let style = if node.source_style.is_empty() {
                    node.kind.drawio_style()
                } else {
                    &node.source_style
                };
                let mut label_bounds = node.caption_bounds();
                let icon = node
                    .cloud_style
                    .as_deref()
                    .and_then(crate::cloud::from_style);
                if let Some(name) = node
                    .cloud_style
                    .as_deref()
                    .and_then(crate::cloud::style_sign)
                {
                    group_items.push(crate::cloud::place(
                        if ink.is_none()
                            && node.stroke == crate::cloud::SIGN_INK
                            && node.art.is_some()
                        {
                            crate::cloud::symbol(name, true)?
                        } else {
                            crate::cloud::colored_symbol(name, node.stroke)?
                        },
                        node.bounds,
                    ));
                } else if let Some(tree) = node.art.clone() {
                    group_items.push(crate::cloud::place(tree, node.bounds));
                } else if let Some(icon) = icon {
                    group_items.push(crate::cloud::place(icon.light.load()?, node.bounds));
                } else if node.picture.is_none()
                    && let Some(raw) = node.cloud_style.as_deref()
                {
                    group_items.push(crate::cloud::placeholder(
                        raw,
                        node.bounds,
                        ink.unwrap_or_else(|| {
                            crate::picture::PictureOptions::default().frame_ink(dp)
                        }),
                    )?);
                } else if node.kind != NodeKind::TextBox
                    && node.picture.as_ref().is_none_or(|p| p.label)
                {
                    let g = node.outline()?;
                    if node.frame.is_none() && node.picture.is_none() && !node.group {
                        label_bounds = g.text_rect;
                    }
                    if node.source_style.has_effects() {
                        group_items.extend(
                            g.layers
                                .into_iter()
                                .flat_map(|s| crate::effects::items(s, &node.source_style)),
                        );
                    } else {
                        group_items.extend(g.layers.into_iter().map(Item::Shape));
                    }
                }
                if let Some(pic) = &node.picture {
                    pic.place(&mut group_items, node.bounds);
                }
                let rtl = label_rtl(node.rtl, &node.label);
                if node.frame.is_some() && node.bounds.w >= 54. && node.bounds.h >= 36. {
                    let b = node.bounds;
                    let key = node.frame_symbol();
                    let icon = match ink {
                        Some(c) => crate::cloud::colored_symbol(key, c)?,
                        None => crate::cloud::symbol(key, node.text_color[0] > 150)?,
                    };
                    group_items.push(crate::cloud::place(
                        icon,
                        Box2::new(
                            if rtl { b.x + b.w - 31. } else { b.x + 11. },
                            b.y + 9.,
                            20.,
                            20.,
                        ),
                    ));
                }
                let computed_dim = if node.label.is_empty() && node.source_style.is_dimension() {
                    crate::shapes::floorplan::dimension_label_for(
                        &node.source_style,
                        node.bounds,
                        dp.paper.plan_scale,
                        dp.paper.plan_unit,
                        dp.paper.arabic_digits,
                    )
                } else {
                    None
                };
                let label = if let Some(dim) = computed_dim.as_deref() {
                    dim
                } else if node.label.is_empty()
                    && node.cloud_style.is_none()
                    && node.picture.is_none()
                {
                    crate::shapes::unknown(style).unwrap_or("")
                } else {
                    &node.label
                };
                if !label.trim().is_empty() {
                    let (text, angle, subtitle) =
                        node.caption_text_with_math(label_bounds, label, dp.paper.math);
                    if let Some(sub) = subtitle {
                        group_items.push(Item::Text(sub));
                    }
                    let (x, y) = text.bounds.center();
                    let items = match node.sections(&text) {
                        Some(sections) => sections.into_items(),
                        None => vec![Item::Text(text)],
                    };
                    if angle == 0. {
                        group_items.extend(items);
                    } else {
                        group_items.push(Item::Group {
                            opacity: 1.,
                            transform: Transform::from_rotate_at(angle, x, y),
                            clip: None,
                            items,
                        });
                    }
                }
                if let Some(text) = node.service_text() {
                    group_items.push(Item::Text(text));
                }
                if !group_items.is_empty() {
                    if node.rotation_deg.abs() > 0.01 {
                        let (cx, cy) = node.bounds.center();
                        let tf = Transform::from_rotate_at(node.rotation_deg, cx, cy);
                        page.items.push(Item::Group {
                            opacity: 1.0,
                            transform: tf,
                            clip: None,
                            items: group_items,
                        });
                    } else {
                        page.items.extend(group_items);
                    }
                }
                let lines = table_lines.remove(&node.id).into_iter().flatten();
                page.items.extend(lines.map(Item::Shape));
            }
            if layer_walls.len() >= 2 {
                page.items.extend(
                    crate::shapes::floorplan::wall_seam_patches(&layer_walls)
                        .into_iter()
                        .map(Item::Shape),
                );
            }
            let junction_dots = if has_schematic {
                dp.junction_shapes_for(&lines)
            } else {
                Vec::new()
            };
            // 2. Render connectors & edge labels using the shared high-craft connector resolver
            //    (same geometry serves screen, PNG, SVG, and PDF).
            for conn in lines {
                if conn.stroke.width > 0.0 && conn.points.len() >= 2 {
                    if conn.stroke.shadow {
                        crate::effects::connector_shadow(
                            &mut page.items,
                            &conn.points,
                            &conn.stroke,
                        );
                    }
                    page.items.push(Item::Connector {
                        points: conn.points,
                        stroke: conn.stroke,
                    });
                }
                for caption in conn.labels {
                    if let (Some(owners), Some(edge)) = (&mut owners, conn.edge) {
                        owners.push((page.items.len(), Lettering::Line(edge, caption.label)));
                    }
                    let (x, y) = caption.text.bounds.center();
                    let item = Item::Text(caption.text);
                    page.items.push(if caption.angle == 0. {
                        item
                    } else {
                        Item::Group {
                            opacity: 1.,
                            transform: Transform::from_rotate_at(caption.angle, x, y),
                            clip: None,
                            items: vec![item],
                        }
                    });
                }
            }
            page.items
                .extend(junction_dots.into_iter().map(Item::Shape));
        }
        Ok(page)
    }

    /// Return the ID of the floorplan wall that door/window `id` sits on, if any.
    pub fn wall_host(&self, id: u64) -> Option<u64> {
        let node = self.nodes.iter().find(|n| n.id == id)?;
        if !node.source_style.is_opening() {
            return None;
        }
        let walls: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| {
                n.layer == node.layer && n.source_style.is_wall() && n.rotation_deg.abs() < 0.1
            })
            .map(|n| (n.id, n.bounds, n.source_style.as_ref()))
            .collect();
        crate::shapes::floorplan::find_wall_host(
            &node.source_style,
            node.bounds,
            node.rotation_deg,
            &walls,
        )
    }

    /// Return the displayed physical size label for a floor-plan dimension shape.
    pub fn dimension_text(&self, id: u64) -> Option<String> {
        let node = self.nodes.iter().find(|n| n.id == id)?;
        if !node.source_style.is_dimension() {
            return None;
        }
        if !node.label.is_empty() {
            return Some(node.label.clone());
        }
        crate::shapes::floorplan::dimension_label_for(
            &node.source_style,
            node.bounds,
            self.paper.plan_scale,
            self.paper.plan_unit,
            self.paper.arabic_digits,
        )
    }

    pub(crate) fn has_schematic_nodes(&self) -> bool {
        self.nodes.iter().any(|n| n.source_style.is_schematic())
    }

    pub(crate) fn junction_dots_for(
        &self,
        lines: &[ResolvedConnector],
    ) -> Vec<(f32, f32, f32, Color)> {
        if lines.len() < 2 {
            return Vec::new();
        }
        let edge_map: HashMap<u64, &DiagramEdge, ById> =
            self.edges.iter().map(|e| (e.id, e)).collect();
        let inputs: Vec<_> = lines
            .iter()
            .filter(|c| c.points.len() >= 2 && c.stroke.width > 0.)
            .map(|c| {
                let (free, oval) = if let Some(e) = c.edge.and_then(|id| edge_map.get(&id)) {
                    (
                        [e.from_node.is_none(), e.to_node.is_none()],
                        [
                            c.stroke.start_arrow
                                && c.stroke.start_kind == crate::Arrow::Oval
                                && c.stroke.start_fill,
                            c.stroke.end_arrow
                                && c.stroke.end_kind == crate::Arrow::Oval
                                && c.stroke.end_fill,
                        ],
                    )
                } else {
                    ([false, false], [false, false])
                };
                crate::shapes::engineering::WireSegment {
                    pts: c.points.as_slice(),
                    free,
                    oval,
                    color: c.stroke.color,
                    width: c.stroke.width,
                }
            })
            .collect();
        crate::shapes::engineering::detect_junctions(&inputs)
    }

    pub(crate) fn junction_shapes_for(&self, lines: &[ResolvedConnector]) -> Vec<crate::Shape> {
        let dots = self.junction_dots_for(lines);
        crate::shapes::engineering::junction_shapes(&dots)
    }

    /// Return the `(x, y)` coordinates of all schematic wire/pipe solder junction dots on this page.
    pub fn schematic_junctions(&self) -> Vec<(f32, f32)> {
        if !self.has_schematic_nodes() {
            return Vec::new();
        }
        let resolved = resolve_connectors(self, None, false);
        self.junction_dots_for(&resolved)
            .into_iter()
            .map(|(x, y, ..)| (x, y))
            .collect()
    }
}

/// One label of a connector as it is drawn: its own one, or one with a number.
pub(crate) struct Caption {
    pub label: Option<u64>,
    pub text: TextBox,
    pub angle: f32,
}

/// Resolved connector geometry and its labels, shared by screen/PNG/PDF (`lower`),
/// SVG export (`write_svg`), and transparent picture bounds (`picture_bounds`).
pub(crate) struct ResolvedConnector {
    pub layer: usize,
    /// None for the shared stem where several connectors meet a shape.
    pub edge: Option<u64>,
    pub points: Vec<(f32, f32)>,
    pub stroke: Stroke,
    pub labels: Vec<Caption>,
}

pub(crate) fn resolve_page_connectors(dp: &DiagramPage) -> Vec<ResolvedConnector> {
    resolve_connectors(dp, None, true)
}

/// Ids are Rosoom's own numbers, so a quick hash is enough for them.
pub(crate) type ById = std::hash::BuildHasherDefault<IdHasher>;
#[derive(Default)]
pub(crate) struct IdHasher(u64);
impl std::hash::Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

/// The shapes at both ends, and where the connector meets them.
type Attached<'a> = [Option<(&'a DiagramNode, End)>; 2];

/// Resolve the connectors in `only`, or all of them, with or without labels.
fn resolve_connectors(
    dp: &DiagramPage,
    only: Option<&HashSet<u64>>,
    with_labels: bool,
) -> Vec<ResolvedConnector> {
    resolve_as_seen(dp, only, with_labels, None)
}

/// `resolve_connectors`, where one line of the page already goes to a folded
/// shape. `own` is that line with the ends that it has in the file.
fn resolve_as_seen(
    dp: &DiagramPage,
    only: Option<&HashSet<u64>>,
    with_labels: bool,
    own: Option<&DiagramEdge>,
) -> Vec<ResolvedConnector> {
    let own_of = |i: usize| {
        let edge = &dp.edges[i];
        own.filter(|own| own.id == edge.id).unwrap_or(edge)
    };
    let nodes = |e: &DiagramEdge| [e.from_node, e.to_node].map(|t| t.map(|(id, _)| id));
    let hidden = dp.hidden();
    let folded = dp.folded_lines(&hidden, only);
    let mut visible: Vec<(usize, &DiagramEdge)> = dp
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| only.is_none_or(|ids| ids.contains(&e.id)))
        .filter(|(_, e)| !e.hidden(&hidden) && !dp.layers[e.layer].hidden)
        .map(|(i, e)| (i, folded.get(&e.id).unwrap_or(e)))
        .collect();
    if dp.layers.len() > 1 {
        visible.sort_by_key(|(_, e)| e.layer);
    }
    if visible.is_empty() {
        return Vec::new();
    }

    // Look each shape up once per end, and read its border once.
    let places: HashMap<u64, usize, ById> = dp
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id, i))
        .collect();
    let mut sites: Vec<Option<Site>> = Vec::new();
    sites.resize_with(dp.nodes.len(), || None);
    let met: Vec<(Attached<'_>, Vec<(f32, f32)>)> = visible
        .iter()
        .map(|(_, edge)| {
            let at = [edge.from_node, edge.to_node]
                .map(|t| t.and_then(|(id, _)| places.get(&id).copied()));
            for i in at.into_iter().flatten() {
                sites[i].get_or_insert_with(|| Site::of(&dp.nodes[i]));
            }
            let met = met_on(edge, at.map(|i| i.and_then(|i| sites[i].as_ref())));
            let ends = std::array::from_fn(|k| Some((&dp.nodes[at[k]?], met.ends[k]?)));
            (ends, met.bends)
        })
        .collect();
    let attach = |end: Option<(&DiagramNode, End)>| -> Option<crate::arrow::PortAttachment> {
        let (node, end) = end?;
        Some(crate::arrow::PortAttachment {
            node_id: end.id,
            is_diamond: node.kind == NodeKind::Diamond,
            bounds: node.bounds,
            rotation_deg: node.rotation_deg,
            stroke_width: node.stroke_width,
            port: end.port,
            anchor: end.at,
        })
    };

    let effective_stroke = |edge: &DiagramEdge| {
        let mut stroke = edge.stroke.clone();
        if stroke.dash.is_empty() && edge.flow_animation().is_some() {
            stroke.dash = steps::FLOW_DEFAULT_DASH.to_vec();
            stroke.fixed_dash = true;
        }
        stroke
    };

    let multi_inputs: Vec<crate::arrow::MultiEdgeInput> = visible
        .iter()
        .zip(&met)
        .map(|(&(i, edge), (met, _))| crate::arrow::MultiEdgeInput {
            from: attach(met[0]),
            to: attach(met[1]),
            from_point: edge.from_point,
            to_point: edge.to_point,
            stroke: effective_stroke(edge),
            // A line to a folded shape has its own place on the side already.
            sleek: edge.sleek && !(edge.auto_route && nodes(edge) != nodes(own_of(i))),
        })
        .collect();
    let resolved = crate::arrow::resolve_shared_endpoints(&multi_inputs);
    let walls = Walls::past(dp, visible.iter().map(|(_, edge)| *edge));

    let mut staged = Vec::with_capacity(visible.len());
    for ((vis_idx, &(own, edge)), (met, mut bends)) in visible.iter().enumerate().zip(met) {
        let mut stroke = effective_stroke(edge);
        if let Some(visual) = edge.extra.as_deref() {
            stroke.sketch = crate::effects::sketch(visual);
            stroke.shadow = crate::formats::drawio::said(visual, "shadow") == Some("1");
        }
        stroke.sleek = edge.sleek;

        let [start_node, end_node] = met.map(|end| end.map(|(n, e)| (n, e.port, e.at)));

        let (start_pt, s_inset, suppress_s_arrow) =
            if let Some(&ov) = resolved.start_overrides.get(&vis_idx) {
                ov
            } else if let Some((n, p, at)) = start_node {
                (
                    at,
                    crate::arrow::border_inset(n.kind, n.bounds, n.stroke_width, p),
                    false,
                )
            } else {
                (edge.from_point.unwrap_or((0.0, 0.0)), 0.0, false)
            };

        let (end_pt, e_inset, suppress_e_arrow) =
            if let Some(&ov) = resolved.end_overrides.get(&vis_idx) {
                ov
            } else if let Some((n, p, at)) = end_node {
                (
                    at,
                    crate::arrow::border_inset(n.kind, n.bounds, n.stroke_width, p),
                    false,
                )
            } else {
                (edge.to_point.unwrap_or((0.0, 0.0)), 0.0, false)
            };

        let has_start = start_node.is_some() || edge.from_point.is_some();
        let has_end = end_node.is_some() || edge.to_point.is_some();
        if !has_start || !has_end {
            continue;
        }

        if edge.orthogonal && !bends.is_empty() {
            // Connectors that share a side are spread along it: the first
            // and last corners go with their ends.
            let last = bends.len() - 1;
            for (node, at, i) in [(start_node, start_pt, 0), (end_node, end_pt, last)] {
                if let Some((.., was)) = node
                    && was != at
                {
                    if bends[i].1 == was.1 {
                        bends[i].1 = at.1;
                    } else if bends[i].0 == was.0 {
                        bends[i].0 = at.0;
                    }
                }
            }
        }

        stroke.start_inset = s_inset;
        stroke.end_inset = e_inset;
        // draw.io leaves room only where a line finds its own place. One to a
        // folded shape is drawn with other ends than it has.
        let own = own_of(own);
        for (end, space) in [
            (own.from_node, &mut stroke.start_space),
            (own.to_node, &mut stroke.end_space),
        ] {
            if !matches!(end, Some((_, Port::Floating))) {
                *space = 0.;
            }
        }
        if suppress_s_arrow {
            stroke.start_arrow = false;
            stroke.start_space = 0.;
        }
        if suppress_e_arrow {
            stroke.end_arrow = false;
            stroke.end_space = 0.;
        }

        let elbow = if edge.entity || edge.elbow_vertical.is_some() {
            let sites = [start_node, end_node]
                .map(|end| end.and_then(|(n, ..)| sites[*places.get(&n.id)?].as_ref()));
            edge.elbow_path(sites, [start_pt, end_pt])
        } else {
            None
        };
        let mut points = if let Some(line) = elbow {
            line
        } else if edge.curved {
            if let Some(points) = crate::formats::visio::spline_points(edge, start_pt, end_pt) {
                points
            } else {
                let ways = [start_node, end_node]
                    .map(|end| end.map_or(Way::default(), |(n, p, _)| way(p, n.rotation_deg)));
                let ends = [start_pt, end_pt];
                if let Some(detour) = walls
                    .as_ref()
                    .and_then(|walls| walls.around(edge, ends, ways, &bends))
                {
                    bends = detour.points;
                }
                if bends.is_empty() {
                    let [c1, c2] = curve_controls(start_pt, end_pt, ways);
                    stroke.curve = ConnectorCurve::SmoothCubic;
                    vec![start_pt, c1, c2, end_pt]
                } else {
                    stroke.curve = ConnectorCurve::Curved;
                    let mut pts = Vec::with_capacity(bends.len() + 2);
                    pts.push(start_pt);
                    pts.extend(bends);
                    pts.push(end_pt);
                    pts
                }
            }
        } else if edge.orthogonal && bends.is_empty() {
            let start_dir = start_node.and_then(|(n, p, _)| {
                let (rx, ry) = p.drawio_ratio();
                port_exit_dir(rx, ry, n.rotation_deg)
            });
            let end_dir = end_node.and_then(|(n, p, _)| {
                let (rx, ry) = p.drawio_ratio();
                port_exit_dir(rx, ry, n.rotation_deg)
            });
            let start_box = start_node.map(|(n, ..)| rotated_aabb(n.bounds, n.rotation_deg));
            let end_box = end_node.map(|(n, ..)| rotated_aabb(n.bounds, n.rotation_deg));
            let mut pts = vec![start_pt];
            pts.extend(orthogonal_elbows(
                start_pt, end_pt, start_dir, end_dir, start_box, end_box,
            ));
            pts.push(end_pt);
            pts
        } else {
            let mut pts = Vec::with_capacity(bends.len() + 2);
            pts.push(start_pt);
            pts.extend(bends);
            pts.push(end_pt);
            pts
        };
        if !edge.curved {
            drop_repeats(&mut points);
        }
        if !edge.curved && points.len() >= 3 && edge.rounded.unwrap_or(true) {
            stroke.curve = ConnectorCurve::Rounded {
                radius: edge
                    .extra
                    .as_deref()
                    .and_then(|visual| crate::formats::drawio::said(visual, "arcSize"))
                    .and_then(|v| v.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(route::CORNER)
                    .clamp(1., 64.),
            };
        }
        staged.push((edge, points, stroke));
    }

    let need_spatial = with_labels
        && staged.iter().any(|(edge, _, _)| {
            edge.sleek && edge.place.is_middle() && !edge.label.trim().is_empty()
        });

    let node_boxes: Vec<Box2> = if need_spatial {
        dp.nodes
            .iter()
            .filter(|n| !hidden.contains(&n.id) && !dp.layers[n.layer].hidden)
            .map(|n| rotated_aabb(n.bounds, n.rotation_deg))
            .collect()
    } else {
        Vec::new()
    };

    let edge_slices: Vec<&[(f32, f32)]> = if need_spatial {
        staged
            .iter()
            .map(|(_, pts, _)| pts.as_slice())
            .chain(resolved.trunks.iter().map(|(pts, ..)| pts.as_slice()))
            .collect()
    } else {
        Vec::new()
    };
    let spatial = need_spatial.then(|| crate::arrow::SpatialIndex::new(&node_boxes, &edge_slices));

    let mut labels: Vec<Vec<Caption>> = Vec::with_capacity(staged.len());
    let mut label_gaps: Vec<(Option<Box2>, Vec<Box2>)> = Vec::with_capacity(staged.len());
    for (idx, &(edge, ref points, ref stroke)) in staged.iter().enumerate() {
        let mut captions = Vec::new();
        let (mut own_gap, mut gaps) = (None, Vec::new());
        // Room for a label that has a place of its own.
        let pad = if edge.sleek {
            4.0 + stroke.width * 0.5
        } else {
            1.0
        };
        let line = if with_labels
            && (!edge.labels.is_empty() || !edge.place.is_middle() && !edge.label.trim().is_empty())
        {
            label_line(edge, points, stroke)
        } else {
            Vec::new()
        };
        if with_labels && !edge.label.trim().is_empty() {
            let font_size = edge.label_size();
            let placed = if edge.place.is_middle() {
                crate::arrow::place_edge_label_indexed(
                    points,
                    stroke,
                    &edge.label,
                    font_size,
                    spatial.as_ref(),
                    Some(idx),
                )
            } else {
                crate::arrow::PlacedLabel {
                    center: edge.place.on(&line),
                    gap: None,
                    text_size: crate::arrow::estimate_label_size(&edge.label, font_size),
                    short: false,
                }
            };
            let hung = edge.own_box_with_math(placed.center, dp.paper.math);
            // The line is cut where the letters are.
            let b = letters(&hung, edge.sleek);
            let room = Box2::new(b.x - pad, b.y - pad, b.w + 2. * pad, b.h + 2. * pad);
            if !edge.place.is_middle() && !edge.uncut() {
                gaps.push(room);
            }
            let whole = placed.short && edge.uncut();
            let mut gap = placed.gap.filter(|_| !whole).map(|_| room);
            if edge.sleek
                && let Some(g) = gap.as_mut()
            {
                g.y -= 3.;
                g.h += 6.;
            }
            own_gap = gap;
            let text_color = edge.label_color.unwrap_or(if stroke.width == 0.0 {
                edge.stroke.color
            } else {
                INK
            });
            let text = TextBox {
                color: text_color,
                plain_ink: edge.plain_ink(),
                halo: edge.halo,
                ..hung
            };
            captions.push(Caption {
                label: None,
                text,
                angle: 0.,
            });
        }
        if with_labels {
            for l in edge.labels.iter().filter(|l| !l.text.trim().is_empty()) {
                let (text, angle) = l.text_box_with_math(edge, l.place.on(&line), dp.paper.math);
                if l.covers_line() {
                    let b = rotated_aabb(letters(&text, edge.sleek), angle);
                    gaps.push(Box2::new(
                        b.x - pad,
                        b.y - pad,
                        b.w + 2. * pad,
                        b.h + 2. * pad,
                    ));
                }
                captions.push(Caption {
                    label: Some(l.id),
                    text,
                    angle,
                });
            }
        }
        label_gaps.push((own_gap, gaps));
        labels.push(captions);
    }
    drop(spatial);
    drop(edge_slices);

    let mut out = Vec::with_capacity(staged.len() + resolved.trunks.len());
    for (((edge, points, mut stroke), (gap, gaps)), labels) in
        staged.into_iter().zip(label_gaps).zip(labels)
    {
        stroke.label_gap = gap;
        stroke.gaps = gaps;
        out.push(ResolvedConnector {
            layer: edge.layer,
            edge: Some(edge.id),
            points,
            stroke,
            labels,
        });
    }
    for (points, stroke, source) in resolved.trunks {
        out.push(ResolvedConnector {
            layer: visible[source].1.layer,
            edge: None,
            points,
            stroke,
            labels: Vec::new(),
        });
    }
    if out.iter().any(|c| c.stroke.jump.is_some()) {
        let lines = out.iter_mut().map(|c| (&c.points[..], &mut c.stroke));
        crate::arrow::mark_crossings(lines.collect());
    }
    out
}

pub(crate) fn drawio_elbow(
    a: Box2,
    b: Box2,
    vertical: bool,
    waypoints: &[(f32, f32)],
) -> Vec<(f32, f32)> {
    // An elbow waypoint locates the shared segment, not a diagonal
    // vertex. Clip the two perpendicular legs to the shape borders.
    let mut points = Vec::with_capacity(4);
    let (x, y) = waypoints.first().copied().unwrap_or((
        (a.x.max(b.x) + (a.x + a.w).min(b.x + b.w)) * 0.5,
        (a.y.max(b.y) + (a.y + a.h).min(b.y + b.h)) * 0.5,
    ));
    // When the shared segment crosses a box, meet its side on
    // that segment. A ray from the centre would tilt the connector.
    let leg = |r: Box2, other: Box2| {
        let (cx, cy) = r.center();
        let (ox, oy) = other.center();
        if vertical && (r.y..=r.y + r.h).contains(&y) {
            ((if ox > cx { r.x + r.w } else { r.x }, y), None)
        } else if !vertical && (r.x..=r.x + r.w).contains(&x) {
            ((x, if oy > cy { r.y + r.h } else { r.y }), None)
        } else if vertical {
            let px = if !waypoints.is_empty() && (r.x..=r.x + r.w).contains(&x) {
                x
            } else {
                cx
            };
            ((px, if y > cy { r.y + r.h } else { r.y }), Some((px, y)))
        } else {
            let py = if !waypoints.is_empty() && (r.y..=r.y + r.h).contains(&y) {
                y
            } else {
                cy
            };
            ((if x > cx { r.x + r.w } else { r.x }, py), Some((x, py)))
        }
    };
    let (start, first) = leg(a, b);
    let (end, last) = leg(b, a);
    points.push(start);
    points.extend(first);
    points.extend(last);
    points.push(end);
    points.dedup();
    points
}

pub(crate) fn compute_edge_points(page: &DiagramPage, edge: &DiagramEdge) -> Vec<(f32, f32)> {
    let walls = Walls::past(page, std::iter::once(edge));
    edge_points_past(page, edge, walls.as_ref())
}

/// `compute_edge_points` for many connectors, with the walls of all of them.
pub(crate) fn edge_points_past(
    page: &DiagramPage,
    edge: &DiagramEdge,
    walls: Option<&Walls>,
) -> Vec<(f32, f32)> {
    edge_points_with(edge, |id| page.nodes.iter().find(|n| n.id == id), walls)
}

/// Batch exporters can reuse a node index for the entire page.
pub(crate) fn edge_points_with<'a>(
    edge: &DiagramEdge,
    find: impl Fn(u64) -> Option<&'a DiagramNode>,
    walls: Option<&Walls>,
) -> Vec<(f32, f32)> {
    let sites =
        [edge.from_node, edge.to_node].map(|t| t.and_then(|(id, _)| find(id)).map(Site::of));
    let Met { ends: met, bends } = met_on(edge, sites.each_ref().map(Option::as_ref));
    let [start_info, end_info] = met.map(|end| {
        let end = end?;
        let n = find(end.id)?;
        let (rx, ry) = end.port.drawio_ratio();
        Some((
            end.at,
            port_exit_dir(rx, ry, n.rotation_deg),
            rotated_aabb(n.bounds, n.rotation_deg),
        ))
    });
    let ways = [0, 1].map(|i| {
        (
            [start_info, end_info][i].and_then(|(_, d, _)| d),
            met[i].is_some_and(|e| e.port.is_vertical()),
        )
    });
    let start = start_info.map(|(pt, _, _)| pt).or(edge.from_point);
    let end = end_info.map(|(pt, _, _)| pt).or(edge.to_point);
    if let (Some(a), Some(b)) = (start, end)
        && let Some(line) = edge.elbow_path(sites.each_ref().map(Option::as_ref), [a, b])
    {
        return line;
    }
    let mut pts = Vec::new();
    if let Some(s) = start {
        pts.push(s);
    }
    if edge.curved
        && let (Some(a), Some(b)) = (start, end)
    {
        return crate::formats::visio::spline_points(edge, a, b).unwrap_or_else(|| {
            let detour = walls.and_then(|walls| walls.around(edge, [a, b], ways, &bends));
            curve(a, b, detour.as_ref().map_or(&bends, |d| &d.points), ways)
        });
    }
    if edge.orthogonal && bends.is_empty() {
        if let (Some(s), Some(e)) = (start, end) {
            let start_dir = start_info.and_then(|(_, d, _)| d);
            let end_dir = end_info.and_then(|(_, d, _)| d);
            let start_box = start_info.map(|(_, _, b)| b);
            let end_box = end_info.map(|(_, _, b)| b);
            pts.extend(orthogonal_elbows(
                s, e, start_dir, end_dir, start_box, end_box,
            ));
        }
    } else {
        pts.extend(bends);
    }
    if let Some(e) = end {
        pts.push(e);
    }
    if pts.len() >= 2 {
        let last = pts.len() - 1;
        for (idx, near, terminal) in [(0, 1, edge.from_node), (last, last - 1, edge.to_node)] {
            if let Some((id, _)) = terminal
                && find(id).is_some_and(|n| n.cloud_style.is_some())
            {
                let (dx, dy) = (pts[near].0 - pts[idx].0, pts[near].1 - pts[idx].1);
                let len = dx.hypot(dy);
                if len > 16. {
                    pts[idx].0 += 6. * dx / len;
                    pts[idx].1 += 6. * dy / len;
                }
            }
        }
    }
    pts
}

/// The way a connector leaves one end, and whether it does so upright.
pub(crate) type Way = (Option<PortDir>, bool);

pub(crate) fn way(port: Port, turn: f32) -> Way {
    let (x, y) = port.drawio_ratio();
    (port_exit_dir(x, y, turn), port.is_vertical())
}

/// The two points that shape an automatic curve.
pub(crate) fn curve_controls(a: (f32, f32), b: (f32, f32), ways: [Way; 2]) -> [(f32, f32); 2] {
    let [(from, upright_start), (to, upright_end)] = ways;
    if let Some(d) = from.filter(|_| from == to) {
        // Both sides face the same way: bow out past the farther one instead
        // of running flat along the shapes.
        let (upright, sign) = match d {
            PortDir::East => (false, 1.),
            PortDir::West => (false, -1.),
            PortDir::South => (true, 1.),
            PortDir::North => (true, -1.),
        };
        let (along, across) = if upright {
            ([a.1, b.1], (a.0 - b.0).abs())
        } else {
            ([a.0, b.0], (a.1 - b.1).abs())
        };
        let far = (along[0] * sign).max(along[1] * sign) + (across * 0.25).clamp(24., 80.);
        return if upright {
            [(a.0, far * sign), (b.0, far * sign)]
        } else {
            [(far * sign, a.1), (far * sign, b.1)]
        };
    }
    crate::arrow::curve_controls(a, b, upright_start, upright_end)
}

/// Did Rosoom write these bends for a curve that it shapes itself? The two
/// points are there for diagrams.net. A file with a mark is from a version that
/// writes only the form of today. Without one the earlier forms count too,
/// which are also places where people put a bend.
pub(crate) fn own_curve(
    mark: Option<&str>,
    bends: &[(f32, f32)],
    a: (f32, f32),
    b: (f32, f32),
    ways: [Way; 2],
) -> bool {
    let [p, q] = *bends else {
        return false;
    };
    let near = |[c1, c2]: [(f32, f32); 2]| {
        let close =
            |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).abs() <= 0.6 && (p.1 - q.1).abs() <= 0.6;
        close(p, c1) && close(q, c2)
    };
    if let Some(mark) = mark {
        return is_route(mark, bends) || near(curve_controls(a, b, ways));
    }
    let [vs, ve] = ways.map(|w| w.1);
    let (dx, dy) = ((b.0 - a.0) * 0.5, (b.1 - a.1) * 0.5);
    // The forms it had in earlier versions come after the one it has now.
    near(curve_controls(a, b, ways))
        || near(crate::arrow::curve_controls(a, b, vs, ve))
        || near([
            if vs { (a.0, a.1 + dy) } else { (a.0 + dx, a.1) },
            if ve { (b.0, b.1 - dy) } else { (b.0 - dx, b.1) },
        ])
}

// Bound tessellation independently of page dimensions and waypoint count.
// Auto-curves (no explicit waypoints) use a single smooth cubic Bezier curve;
// explicit waypoints preserve draw.io's quadratic B-spline.
pub(crate) fn curve(
    a: (f32, f32),
    b: (f32, f32),
    via: &[(f32, f32)],
    ways: [Way; 2],
) -> Vec<(f32, f32)> {
    if via.is_empty() {
        let [c1, c2] = curve_controls(a, b, ways);
        let steps = 48usize;
        let mut out = Vec::with_capacity(steps + 1);
        for j in 0..=steps {
            out.push(crate::arrow::eval_cubic(
                a,
                c1,
                c2,
                b,
                j as f32 / steps as f32,
            ));
        }
        return out;
    }
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
    let mut out = vec![a];
    let mut start = a;
    // The bows of a detour are short, and there are only a few of them.
    let least = if via.len() <= 32 { 8 } else { 1 };
    let steps = (48 / via.len()).max(least);
    for (i, &c) in via.iter().enumerate() {
        let end = via.get(i + 1).map_or(b, |&next| mid(c, next));
        for j in 1..=steps {
            let t = j as f32 / steps as f32;
            let u = 1. - t;
            out.push((
                u * u * start.0 + 2. * u * t * c.0 + t * t * end.0,
                u * u * start.1 + 2. * u * t * c.1 + t * t * end.1,
            ));
        }
        start = end;
    }
    out
}

/// A label that was not read to its end keeps its words.
fn ensure_whole(html: Option<&str>, changes: bool) -> Result<()> {
    if changes && html.is_some_and(crate::label::is_cut) {
        return Err(crate::label::TooLong.into());
    }
    Ok(())
}

// Resolve markup before taking an undo checkpoint. A failed rewrite must
// leave both the retained source and any redo steps untouched.
enum LabelEdit {
    Same,
    Plain(String),
    Rich(crate::label::Changed, bool),
}

fn prepare_label(html: Option<&str>, old: &str, new: String) -> Result<LabelEdit> {
    if old == new {
        return Ok(LabelEdit::Same);
    }
    let Some(raw) = html else {
        return Ok(LabelEdit::Plain(new));
    };
    ensure_whole(Some(raw), true)?;
    let (changed, dropped) =
        crate::label::replace_text(raw, old, &new).ok_or(crate::label::UnsafeEdit)?;
    if dropped && crate::label::inside(raw).table {
        return Err(crate::label::UnsafeEdit.into());
    }
    Ok(LabelEdit::Rich(changed, dropped))
}

fn update_label(
    plain: &mut String,
    html: &mut Option<std::sync::Arc<str>>,
    runs: &mut std::sync::Arc<Vec<crate::label::Run>>,
    lost: &mut bool,
    edit: LabelEdit,
) {
    match edit {
        LabelEdit::Same => (),
        LabelEdit::Plain(new) => *plain = new,
        LabelEdit::Rich(changed, dropped) => {
            *lost |= dropped;
            *html = Some(changed.html);
            *runs = changed.runs.into();
            *plain = changed.text;
        }
    }
}

// The editing budget counts visible text. Retained source markup is bounded
// separately by the XML limit and shared with undo.
fn session_text_bytes(pages: &[DiagramPage]) -> usize {
    pages
        .iter()
        .map(|p| {
            p.name.len()
                + p.background.as_ref().map_or(0, String::len)
                + p.layers.iter().map(|l| l.name.len()).sum::<usize>()
                + p.nodes
                    .iter()
                    .map(|n| n.label.len())
                    .fold(0usize, usize::saturating_add)
                + p.edges
                    .iter()
                    .map(|e| e.label.len())
                    .fold(0usize, usize::saturating_add)
        })
        .fold(0usize, usize::saturating_add)
}

/// The same for the further labels of connectors.
pub(crate) fn caption_bytes<'a>(edges: impl IntoIterator<Item = &'a DiagramEdge>) -> usize {
    edges
        .into_iter()
        .flat_map(|e| &e.labels)
        .fold(0usize, |sum, l| sum.saturating_add(l.text.len()))
}

fn approx_pages_bytes(pages: &[DiagramPage]) -> usize {
    pages
        .iter()
        .map(|p| {
            128 + p.layers.len() * 64
                + (p.paper.vertical.len() + p.paper.horizontal.len()) * 4
                + p.paper.source.as_deref().map_or(0, str::len)
                + p.name.len()
                + p.background.as_ref().map_or(0, String::len)
                + p.hidden_tags.iter().map(|t| t.len() + 48).sum::<usize>()
                + p.layers.iter().map(|l| l.name.len()).sum::<usize>()
                + p.nodes
                    .iter()
                    .map(DiagramNode::history_size)
                    .fold(0usize, usize::saturating_add)
                + p.edges
                    .iter()
                    .map(|e| {
                        160 + e.font_family.len()
                            + e.text_len()
                            + e.labels.len() * 160
                            + e.waypoints.len() * 8
                            + e.data.as_deref().map_or(0, CellData::bytes)
                    })
                    .fold(0usize, usize::saturating_add)
        })
        .fold(256usize, usize::saturating_add)
}

fn validate_size(w: f32, h: f32) -> Result<()> {
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 || w > MAX_COORD || h > MAX_COORD {
        bail!("invalid canvas dimensions");
    }
    Ok(())
}

pub(crate) fn validate_box(b: Box2) -> Result<()> {
    if ![b.x, b.y, b.w, b.h].iter().all(|v| v.is_finite())
        || !(0.00001..=100000.).contains(&(f64::from(b.w) / f64::from(b.h)))
        || b.w <= 0.0
        || b.h <= 0.0
        || b.x.abs() > MAX_COORD
        || b.y.abs() > MAX_COORD
        || b.w > MAX_COORD
        || b.h > MAX_COORD
    {
        bail!("invalid node geometry bounds");
    }
    Ok(())
}

impl DiagramNode {
    /// A new shape as Rosoom makes it, without a style someone has set.
    pub(crate) fn fresh(
        id: u64,
        kind: NodeKind,
        bounds: Box2,
        label: String,
        layer: usize,
    ) -> Self {
        let text = kind == NodeKind::TextBox;
        Self {
            local_position: None,
            id,
            kind,
            source_style: Default::default(),
            html_edited: false,
            html_label: None,
            runs: crate::label::kept(vec![]),
            lost_formatting: false,
            bounds,
            fit: None,
            rotation_deg: 0.0,
            label,
            rtl: None,
            fill: (!text).then_some([255; 4]),
            stroke: [6, 182, 212, 255],
            stroke_width: if text { 0.0 } else { 1.5 },
            font_size: 15.0,
            font_family: "Alexandria".into(),
            text_color: INK,
            plain_ink: false,
            halo: false,
            locked: false,
            state: CellState::default(),
            group: false,
            group_id: None,
            cloud_style: None,
            art: None,
            picture: None,
            frame: None,
            layer,
            radius: (kind == NodeKind::RoundedRect).then_some(10.),
            headline: true,
            subtitle_color: None,
            data: None,
        }
    }

    /// The file names no colour for its letters, and they have been given none
    /// since. They are draw.io's black, or white where the page is dark, so
    /// `text_color` does not tell how they look. `set_node_ink` gives them one,
    /// black too.
    pub fn plain_ink(&self) -> bool {
        self.plain_ink && self.text_color[..3] == crate::plain_ink::BLACK[..3]
    }

    /// Is it a group without a label? Such a one has nothing to write in or
    /// to give a look.
    pub fn is_mute(&self) -> bool {
        self.group && self.source_style.is_empty()
    }

    /// Is the label too long for its words to be changed?
    pub fn label_is_cut(&self) -> bool {
        self.html_label.as_deref().is_some_and(crate::label::is_cut)
    }

    /// What the label has besides words.
    pub fn label_inside(&self) -> crate::label::Inside {
        let html = self.html_label.as_deref();
        html.map(crate::label::inside).unwrap_or_default()
    }

    /// How round the corners of a rounded rectangle are drawn.
    pub fn corner_radius(&self) -> f32 {
        self.corner_radius_in(self.bounds)
    }

    /// The same, were the shape in this box.
    pub(crate) fn corner_radius_in(&self, b: Box2) -> f32 {
        if let Some(radius) = self.radius {
            return radius;
        }
        // The style has a part of the shorter side, in percent.
        let mut parts = self.source_style.split(';').rev();
        let percent = parts
            .find_map(|part| part.strip_prefix("arcSize="))
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite());
        let short = b.w.min(b.h).max(0.);
        (short * percent.unwrap_or(15.) / 100.).clamp(0., short / 2.)
    }

    /// The box around the shape as it is turned.
    pub fn seen_bounds(&self) -> Box2 {
        let turn = if self.is_official_logo() {
            0.
        } else {
            self.rotation_deg
        };
        rotated_aabb(self.bounds, turn)
    }
    /// A logo, a sign or a picture. Its colors belong to it.
    pub fn is_artwork(&self) -> bool {
        self.cloud_style.is_some() || self.art.is_some() || self.picture.is_some()
    }
    pub(crate) fn service_text(&self) -> Option<TextBox> {
        let name = self.service_name()?;
        let bounds = self.service_bounds();
        Some(TextBox {
            bounds,
            text: name,
            font: self.font_family.clone(),
            color: self.text_color,
            plain_ink: self.plain_ink(),
            halo: self.halo.then(|| crate::plain_ink::around(self.text_color)),
            size: self.font_size,
            rtl: Some(false),
            ..Default::default()
        })
    }
    /// The parts of its label `text`, if there are lines between them.
    pub(crate) fn sections(&self, text: &TextBox) -> Option<crate::sections::Sections> {
        let html = self
            .html_label
            .as_deref()
            .filter(|_| self.frame.is_none())?;
        crate::formats::drawio::sections(text, html, &self.source_style)
    }
    /// Effective mathematical typesetting state for this shape (`math=1` / `math=0`
    /// in the cell style overrides `page_math`).
    #[inline]
    pub fn cell_math(&self, page_math: bool) -> bool {
        let raw = self.cloud_style.as_deref().unwrap_or(&self.source_style);
        if memchr::memmem::find(raw.as_bytes(), b"math=").is_none() {
            return page_math;
        }
        match crate::formats::drawio::said(raw, "math") {
            Some("1" | "true") => true,
            Some("0" | "false") => false,
            _ => page_math,
        }
    }

    pub(crate) fn caption_text(
        &self,
        label_bounds: Box2,
        label: &str,
    ) -> (TextBox, f32, Option<TextBox>) {
        self.caption_text_with_math(label_bounds, label, false)
    }

    pub(crate) fn caption_text_with_math(
        &self,
        label_bounds: Box2,
        label: &str,
        page_math: bool,
    ) -> (TextBox, f32, Option<TextBox>) {
        let math = crate::math::may_contain_math(label) && self.cell_math(page_math);
        let mut subtitle = None;
        let mut bounds = label_bounds;
        if self.fit.is_some() {
            // With nothing in it, it is lower than its own letters.
            bounds.h = bounds.h.max(self.font_size);
        }
        let mut title = label;
        if self.headline
            && self.html_label.is_none()
            && let Some((first, rest)) = title.split_once('\n')
        {
            title = first;
            bounds.y -= self.font_size * 0.62;
            let mut sub = label_bounds;
            sub.y += self.font_size * 0.75;
            // Arabic marks above the subtitle need extra leading.
            if label_rtl(self.rtl, rest) || label_rtl(None, rest) {
                sub.y += 2.;
            }
            subtitle = Some(TextBox {
                align: Align::Center,
                anchor: Anchor::Middle,
                bounds: sub,
                text: rest.into(),
                font: if self.font_family.is_empty() {
                    "Alexandria".into()
                } else {
                    self.font_family.clone()
                },
                size: (self.font_size * 0.72).max(1.),
                color: match (self.subtitle_color, self.fill, self.text_color) {
                    (Some(color), ..) => color,
                    (_, Some([255, 255, 255, 255]), INK) => [70, 90, 111, 255],
                    (_, Some([28, 31, 36, 255]), [236, 241, 249, 255]) => [160, 173, 190, 255],
                    _ => self.text_color,
                },
                plain_ink: self.plain_ink() && self.subtitle_color.is_none(),
                halo: self.halo.then(|| crate::plain_ink::around(self.text_color)),
                rtl: self.rtl,
                eastern_digits: false,
                math,
                ..Default::default()
            });
        }
        let rtl = label_rtl(self.rtl, &self.label);
        let style = if self.source_style.is_empty() {
            self.kind.drawio_style()
        } else {
            &self.source_style
        };
        let placed;
        let style = match &self.picture {
            Some(pic) if self.cloud_style.is_none() && !pic.words.is_empty() => {
                placed = format!("{}{style}", pic.words);
                placed.as_str()
            }
            _ => style,
        };
        let mut text = TextBox {
            align: if self.frame.is_some() {
                if rtl { Align::Right } else { Align::Left }
            } else {
                Align::Center
            },
            anchor: Anchor::Middle,
            insets: if self.frame.is_some() {
                [38., 4., 38., 4.]
            } else {
                [4.; 4]
            },
            bounds,
            bold: self.font_bits() & 1 != 0,
            font: if self.headline && self.font_family.is_empty() {
                "Alexandria".into()
            } else {
                self.font_family.clone()
            },
            eastern_digits: false,
            text: title.into(),
            runs: self.runs.to_vec(),
            size: self.font_size,
            color: self.text_color,
            plain_ink: self.plain_ink(),
            halo: self.halo.then(|| crate::plain_ink::around(self.text_color)),
            rtl: self.rtl,
            math,
            ..TextBox::default()
        };
        let angle = crate::formats::drawio::edit_style(&mut text, style);
        if self.cloud_style.is_some() {
            let bits = self.font_bits();
            text.italic = bits & 2 != 0;
            text.underline = bits & 4 != 0;
        }
        if let Some(sub) = &mut subtitle {
            // The second line follows the title to a side of the shape.
            sub.align = text.align;
            sub.insets = [text.insets[0], 0., text.insets[2], 0.];
            match text.anchor {
                Anchor::Top => {
                    text.bounds.y = label_bounds.y;
                    sub.bounds.y = label_bounds.y + text.insets[1] + text.size * 1.3;
                    sub.anchor = Anchor::Top;
                }
                Anchor::Bottom => {
                    text.bounds.y = label_bounds.y - sub.size * 1.4;
                    sub.bounds.y = label_bounds.y - text.insets[3];
                    sub.anchor = Anchor::Bottom;
                }
                Anchor::Middle => {}
            }
        }
        if self.frame.is_some() {
            text.align = if rtl { Align::Right } else { Align::Left };
            text.ellipsize = true;
            text.insets = if rtl {
                [12., 4., 41., 4.]
            } else {
                [41., 4., 12., 4.]
            };
            text.anchor = Anchor::Middle;
        }
        (text, angle, subtitle)
    }

    /// Its place in the file, in the shape or group with this [`Self::base`].
    pub(crate) fn relative_to(&self, parent: Box2) -> (f32, f32) {
        let own = self.base();
        self.local_position
            .unwrap_or((own.x - parent.x, own.y - parent.y))
    }

    fn local_after_move(&self, next: Box2, parent: Option<u64>) -> Option<(f32, f32)> {
        let (x, y) = self.local_position?;
        (parent == self.group_id)
            .then_some((x + (next.x - self.bounds.x), y + (next.y - self.bounds.y)))
    }

    fn history_size(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.label.len()
            + self.font_family.len()
            + self.source_style.len()
            + self.html_label.as_deref().map_or(0, str::len)
            + self.cloud_style.as_deref().map_or(0, str::len)
            + self.data.as_deref().map_or(0, CellData::bytes)
    }

    pub(crate) fn frame_symbol(&self) -> &'static str {
        let title = self.label.to_lowercase();
        if title.starts_with("private subnet ") || title.starts_with("شبكة فرعية خاصة")
        {
            "Switch"
        } else if title.starts_with("zone ")
            || title.starts_with("availability zone")
            || title.starts_with("منطقة التوافر")
        {
            "Location"
        } else if title.contains("region") || title.contains("منطقة") || title.contains("الإقليمي")
        {
            "Region"
        } else if title.contains("cluster") || title.contains("عنقود") {
            "Cluster"
        } else if title.contains("subnet")
            || title.contains("فرعية")
            || title.contains("الشبكات العامة")
            || title.contains("الشبكات الخاصة")
            || title.contains("شبكة التطبيقات")
        {
            "Switch"
        } else {
            "Network"
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn file_key(&self) -> Option<&str> {
        self.cloud_style
            .as_deref()?
            .split(';')
            .find_map(|s| s.strip_prefix("rosoomProduct="))
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn set_local(&mut self, image: crate::cloud::LocalArt) {
        self.art = None;
        self.picture = None;
        match image {
            crate::cloud::LocalArt::Svg(tree) => self.art = Some(tree),
            crate::cloud::LocalArt::Png(png) => self.picture = Some(png.0),
        }
    }
    /// Provider artwork stays upright even when a mixed selection rotates.
    pub fn is_official_logo(&self) -> bool {
        let Some(raw) = self.cloud_style.as_deref() else {
            return false;
        };
        crate::cloud::from_style(raw).is_some()
            || crate::cloud::embedded_logo(raw)
            || (!raw.contains("rosoomProduct=")
                && (self.art.is_some() || self.picture.is_some())
                && crate::cloud::product_key(raw).is_some_and(|(set, _)| set != "local"))
    }

    /// Applying a library changes the preview of an imported stencil only.
    /// Keep its source rotation in the canonical snapshot used for editing.
    pub(crate) fn saved_rotation(&self) -> f32 {
        if let Some(raw) = self.cloud_style.as_deref()
            && !raw.contains("rosoomProduct=")
            && self.is_official_logo()
        {
            return raw
                .split(';')
                .rev()
                .find_map(|s| s.strip_prefix("rotation="))
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(0.);
        }
        self.rotation_deg
    }
    pub(crate) fn logo(&self) -> Result<Option<crate::SvgTree>> {
        if let Some(name) = self
            .cloud_style
            .as_deref()
            .and_then(crate::cloud::style_sign)
        {
            return Ok(Some(crate::cloud::colored_symbol(name, self.stroke)?));
        }
        if let Some(tree) = &self.art {
            return Ok(Some(tree.clone()));
        }
        self.cloud_style
            .as_deref()
            .and_then(crate::cloud::from_style)
            .map(|icon| icon.light.load())
            .transpose()
    }
    pub(crate) fn service_name(&self) -> Option<String> {
        if self.art.is_some() || self.picture.is_some() {
            return None;
        }
        crate::cloud::service_name(self.cloud_style.as_deref()?, &self.label)
    }
    pub(crate) fn service_bounds(&self) -> Box2 {
        let mut b =
            crate::cloud::caption(self.bounds, self.cloud_style.as_deref().unwrap_or_default());
        if b.y >= self.bounds.y && !self.label.trim().is_empty() {
            b.y += crate::cloud::service_gap(
                self.cloud_style.as_deref().unwrap_or_default(),
                self.font_size,
            );
        }
        b
    }
    pub(crate) fn caption_bounds(&self) -> Box2 {
        if self.cloud_style.is_none()
            && let Some(pic) = &self.picture
        {
            return pic.caption(self.bounds);
        }
        if let Some(raw) = self.cloud_style.as_deref() {
            let mut b = crate::cloud::caption(self.bounds, raw);
            if b.y < self.bounds.y && self.service_name().is_some() && !self.label.trim().is_empty()
            {
                b.y -= crate::cloud::service_gap(raw, self.font_size);
            }
            b
        } else if self.frame.is_some() {
            Box2 {
                h: 36.,
                ..self.bounds
            }
        } else {
            self.bounds
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every step of a move looks at every shape. At 256 bytes they share a
    /// quarter of the cache, and moving things in a group took a third longer.
    #[test]
    fn a_shape_stays_small() {
        let size = std::mem::size_of::<DiagramNode>();
        assert!(
            size <= 248,
            "{size} bytes: put rare things behind a pointer"
        );
    }

    #[test]
    fn diagram_session_nodes_port_connectors_align_zorder_and_undo_redo() {
        let mut s = DiagramSession::new_blank(1200.0, 800.0).unwrap();
        let a = s
            .add_node(
                0,
                NodeKind::RoundedRect,
                Box2::new(100.0, 100.0, 160.0, 80.0),
                "البداية",
            )
            .unwrap();
        let b = s
            .add_node(
                0,
                NodeKind::Diamond,
                Box2::new(400.0, 120.0, 140.0, 100.0),
                "قرار",
            )
            .unwrap();
        let e = s
            .add_edge(0, (a, Port::East), (b, Port::West), true, "نعم")
            .unwrap();

        let pts_before = s.resolve_edge_points(0, e).unwrap();
        assert_eq!(pts_before.first(), Some(&(260.0, 140.0)));
        assert_eq!(pts_before.last(), Some(&(400.0, 170.0)));

        // Moving node B automatically updates the attached connector endpoint!
        s.move_node(0, b, 50.0, 30.0).unwrap();
        let pts_after = s.resolve_edge_points(0, e).unwrap();
        assert_eq!(pts_after.last(), Some(&(450.0, 200.0)));

        // Align tops brings B to y=100.
        s.align_nodes(0, &[a, b], AlignOp::Top).unwrap();
        assert_eq!(s.pages()[0].nodes[1].bounds.y, 100.0);

        // Hit-test respects z-order (bringing A to front wins on overlap).
        assert_eq!(s.hit_test_node(0, 120.0, 120.0), Some(a));
        s.bring_to_front(0, a).unwrap();
        assert_eq!(s.pages()[0].nodes.last().unwrap().id, a);

        // Lowering to paintable Document succeeds and includes shapes, connector, and labels.
        let doc = s.to_document().unwrap();
        assert_eq!(doc.pages.len(), 1);
        assert!(doc.pages[0].items.len() >= 4);

        // Rejects NaN / Inf geometry cleanly.
        assert!(
            s.resize_node(0, a, Box2::new(0.0, 0.0, f32::NAN, 50.0))
                .is_err()
        );

        // Undo & redo work cleanly.
        assert!(s.undo());
        assert!(s.redo());
    }
}

mod architecture;
mod arrange;
mod caption;
pub mod comments;
mod connect;
mod data;
mod detour;
mod find;
pub(crate) mod fit;
mod hold;
pub(crate) mod lane;
pub(crate) mod links;
mod look;
mod mind;
mod next;
mod org;
mod orth;
mod outline;
mod pages;
mod paper;
pub use paper::{Paper, PlanUnit, Unit};
mod layers;
mod photo;
mod remote;
mod route;
mod rules;
mod selection;
mod sheet;
mod source;
mod state;
mod steps;
mod style;
pub(crate) mod table;
mod uml;
pub use uml::UmlLine;
mod typeface;
mod words;
mod writing;
pub use crate::plain_ink::PlainInk;
pub use arrange::{Motion, Order, Spread};
pub use caption::{EdgeLabel, LabelFormat, LabelSpot, Place};
pub(crate) use caption::{label_line, letters};
pub(crate) use caption::{set_style, style_value};
pub(crate) use connect::{
    Border, Fixing, Pose, Site, drop_repeats, elbow_line, ends, entity_line, keep_level,
    message_bends, ways,
};
use connect::{End, Met, met_on};
pub use connect::{Route, Terminal};
pub use data::{BadData, CellData, DataChange};
pub(crate) use detour::{DETOUR_MARK, DETOUR_PINS, Walls, pins_of};
pub use find::{Found, LabelHit, LabelQuery, ReplaceReport, SpellPassage, collect_skip_ranges};
pub use hold::Held;
pub use lane::{PoolPart, PoolText, new_pool_size};
pub use look::{Look, Repaint, Restyle};
pub use mind::Mind;
pub use next::Next;
pub(crate) use orth::{JETTY, Tip, bends as drawio_bends, jetty};
pub use outline::outline_curve;
pub(crate) use remote::LiveSource;
pub use remote::{
    DataSource, Fetch, LinkFault, LinkReport, Loaded, RemoteTable, Reply, SignIn, TableDiff,
    TableFormat, check_address, fetch_file, is_public_ip, join_address, load_table,
};
use route::Scene;
pub(crate) use route::{CURVE_MARK, is_route, right_angled, route_mark};
pub use route::{Grip, RouteKind, forget_routes};
pub use rules::{DiagramRule, RuleFinding};
pub use sheet::{
    BadgeKind, DataGraphicRule, RuleCondition, RuleGraphic, SheetLinkConfig, SheetLinkOutcome,
    SheetTable, normalize_property_name, parse_sheet_table,
};
pub(crate) use state::unlocked;
pub use state::{CellState, Fold, FoldSign};
pub use steps::{FLOW_DEFAULT_DASH, FlowAnimation, StepGroup, StepSource};
pub use style::{BadStyle, Cell, CellStyle, Unworn, Worn};
pub(crate) use style::{SHARES, matching_opacity, split_opacity};
pub use table::{TableEdit, TablePart, TableText, new_table_size};
pub use typeface::{Lettering, Retype, Typeface};
pub use writing::{LabelRows, Spot, wave_line};
