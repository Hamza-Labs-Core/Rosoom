// SPDX-License-Identifier: MPL-2.0
//! Reversible diagram editing session (`DiagramSession`), port-attached connectors,
//! z-order/alignment/grouping operations, and lowering to paintable [`crate::Document`].

use crate::{
    preset, Align, Anchor, Box2, Color, Document, Item, Page, Stroke, TextBox, Transform, INK,
};
use anyhow::{bail, ensure, Result};
use std::collections::VecDeque;

/// Maximum undo/redo snapshots retained per session.
pub const MAX_UNDO_STEPS: usize = 128;
/// Maximum cumulative memory retained across undo + redo history (16 MiB).
pub const MAX_HISTORY_BYTES: usize = 16 * 1024 * 1024;
/// Maximum pages allowed per diagram (matches Rosoom `.drawio` reader cap of 64).
pub const MAX_PAGES: usize = 64;
/// Maximum combined nodes + edges per page (fits Rosoom's 5,000-cell cap with structural cells 0/1).
pub const MAX_CELLS_PER_PAGE: usize = 4_998;
/// Maximum nodes per page.
pub const MAX_NODES_PER_PAGE: usize = MAX_CELLS_PER_PAGE;
/// Maximum edges per page.
pub const MAX_EDGES_PER_PAGE: usize = MAX_CELLS_PER_PAGE;
/// Maximum UTF-8 bytes permitted in a single node or edge label (matches Rosoom reader 4,096-byte cap).
pub const MAX_LABEL_BYTES: usize = 4_096;
/// Maximum aggregate text bytes across all labels and page names in a session (128 KiB, fits reader 600k expanded scene cap).
pub const MAX_SESSION_TEXT_BYTES: usize = 128 * 1024;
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
}

/// Anchor port on a [`DiagramNode`] where connectors attach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    North,
    South,
    East,
    West,
    Center,
}

impl Port {
    pub fn anchor_point(self, b: Box2) -> (f32, f32) {
        match self {
            Self::North => (b.x + b.w * 0.5, b.y),
            Self::South => (b.x + b.w * 0.5, b.y + b.h),
            Self::East => (b.x + b.w, b.y + b.h * 0.5),
            Self::West => (b.x, b.y + b.h * 0.5),
            Self::Center => b.center(),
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
            Self::Center => (0.5, 0.5),
        }
    }

    pub fn is_vertical(self) -> bool {
        matches!(self, Self::North | Self::South)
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
    fn is_horizontal(self) -> bool {
        matches!(self, Self::East | Self::West)
    }

    fn unit(self) -> (f32, f32) {
        match self {
            Self::East => (1.0, 0.0),
            Self::West => (-1.0, 0.0),
            Self::South => (0.0, 1.0),
            Self::North => (0.0, -1.0),
        }
    }

    fn leaves_forward(self, dx: f32, dy: f32) -> bool {
        match self {
            Self::East => dx > 0.0,
            Self::West => dx < 0.0,
            Self::South => dy > 0.0,
            Self::North => dy < 0.0,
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
pub(crate) fn rotated_aabb(b: Box2, rot_deg: f32) -> Box2 {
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
    Box2::new(min_x, min_y, (max_x - min_x).max(1.0), (max_y - min_y).max(1.0))
}

fn pick_clear_y(s: (f32, f32), e: (f32, f32), sb: Option<Box2>, eb: Option<Box2>, stub: f32) -> f32 {
    if let (Some(a), Some(b)) = (sb, eb) {
        if a.y + a.h + 2.0 < b.y {
            return (a.y + a.h + b.y) * 0.5;
        }
        if b.y + b.h + 2.0 < a.y {
            return (b.y + b.h + a.y) * 0.5;
        }
    }
    let mut min_y = s.1.min(e.1);
    let mut max_y = s.1.max(e.1);
    for b in [sb, eb].into_iter().flatten() {
        min_y = min_y.min(b.y);
        max_y = max_y.max(b.y + b.h);
    }
    let top = min_y - stub;
    let bot = max_y + stub;
    let mid = (s.1 + e.1) * 0.5;
    if (mid - top).abs() <= (bot - mid).abs() {
        top
    } else {
        bot
    }
}

fn pick_clear_x(s: (f32, f32), e: (f32, f32), sb: Option<Box2>, eb: Option<Box2>, stub: f32) -> f32 {
    if let (Some(a), Some(b)) = (sb, eb) {
        if a.x + a.w + 2.0 < b.x {
            return (a.x + a.w + b.x) * 0.5;
        }
        if b.x + b.w + 2.0 < a.x {
            return (b.x + b.w + a.x) * 0.5;
        }
    }
    let mut min_x = s.0.min(e.0);
    let mut max_x = s.0.max(e.0);
    for b in [sb, eb].into_iter().flatten() {
        min_x = min_x.min(b.x);
        max_x = max_x.max(b.x + b.w);
    }
    let left = min_x - stub;
    let right = max_x + stub;
    let mid = (s.0 + e.0) * 0.5;
    if (mid - left).abs() <= (right - mid).abs() {
        left
    } else {
        right
    }
}

/// Compute intermediate orthogonal elbow points between `s` and `e`, preserving signed port
/// normal directions and routing outside endpoint bounding boxes without reversals or interior crossings.
pub(crate) fn orthogonal_elbows(
    s: (f32, f32),
    e: (f32, f32),
    start_dir: Option<PortDir>,
    end_dir: Option<PortDir>,
    start_box: Option<Box2>,
    end_box: Option<Box2>,
) -> Vec<(f32, f32)> {
    const STUB: f32 = 24.0;
    let dx = e.0 - s.0;
    let dy = e.1 - s.1;
    let x_inside = |x: f32, b: Option<Box2>| b.is_some_and(|r| x > r.x + 1e-3 && x < r.x + r.w - 1e-3);
    let y_inside = |y: f32, b: Option<Box2>| b.is_some_and(|r| y > r.y + 1e-3 && y < r.y + r.h - 1e-3);
    let raw = match (start_dir, end_dir) {
        (Some(sd), Some(ed)) => {
            if sd.is_horizontal() && !ed.is_horizontal() {
                if sd.leaves_forward(dx, dy)
                    && ed.enters_forward(dx, dy)
                    && !x_inside(e.0, start_box)
                    && !y_inside(s.1, end_box)
                {
                    vec![(e.0, s.1)]
                } else {
                    let (svx, _) = sd.unit();
                    let (_, evy) = ed.unit();
                    let s1 = (s.0 + svx * STUB, s.1);
                    let e1 = (e.0, e.1 + evy * STUB);
                    if !x_inside(s1.0, end_box) && (s1.0 - e1.0).abs() > 1e-3 {
                        vec![s1, (s1.0, e1.1), e1]
                    } else {
                        let mut min_x = s1.0.min(e1.0);
                        let mut max_x = s1.0.max(e1.0);
                        for b in [start_box, end_box].into_iter().flatten() {
                            min_x = min_x.min(b.x);
                            max_x = max_x.max(b.x + b.w);
                        }
                        let cx = if sd == PortDir::East {
                            max_x + STUB
                        } else {
                            min_x - STUB
                        };
                        if !y_inside(s.1, end_box) {
                            vec![(cx, s.1), (cx, e1.1), e1]
                        } else {
                            let cy = pick_clear_y(s1, e1, start_box, end_box, STUB);
                            vec![s1, (s1.0, cy), (cx, cy), (cx, e1.1), e1]
                        }
                    }
                }
            } else if !sd.is_horizontal() && ed.is_horizontal() {
                if sd.leaves_forward(dx, dy)
                    && ed.enters_forward(dx, dy)
                    && !y_inside(e.1, start_box)
                    && !x_inside(s.0, end_box)
                {
                    vec![(s.0, e.1)]
                } else {
                    let (_, svy) = sd.unit();
                    let (evx, _) = ed.unit();
                    let s1 = (s.0, s.1 + svy * STUB);
                    let e1 = (e.0 + evx * STUB, e.1);
                    if !y_inside(s1.1, end_box) && (s1.1 - e1.1).abs() > 1e-3 {
                        vec![s1, (e1.0, s1.1), e1]
                    } else {
                        let mut min_y = s1.1.min(e1.1);
                        let mut max_y = s1.1.max(e1.1);
                        for b in [start_box, end_box].into_iter().flatten() {
                            min_y = min_y.min(b.y);
                            max_y = max_y.max(b.y + b.h);
                        }
                        let cy = if sd == PortDir::South {
                            max_y + STUB
                        } else {
                            min_y - STUB
                        };
                        if !x_inside(s.0, end_box) {
                            vec![(s.0, cy), (e1.0, cy), e1]
                        } else {
                            let cx = pick_clear_x(s1, e1, start_box, end_box, STUB);
                            vec![s1, (cx, s1.1), (cx, cy), (e1.0, cy), e1]
                        }
                    }
                }
            } else if sd.is_horizontal() && ed.is_horizontal() {
                let mid_x = (s.0 + e.0) * 0.5;
                if sd != ed
                    && sd.leaves_forward(dx, dy)
                    && ed.enters_forward(dx, dy)
                    && !x_inside(mid_x, start_box)
                    && !x_inside(mid_x, end_box)
                {
                    vec![(mid_x, s.1), (mid_x, e.1)]
                } else {
                    let (svx, _) = sd.unit();
                    let (evx, _) = ed.unit();
                    let mut s1 = (s.0 + svx * STUB, s.1);
                    let mut e1 = (e.0 + evx * STUB, e.1);
                    if x_inside(s1.0, end_box) {
                        if let Some(eb) = end_box {
                            s1.0 = if sd == PortDir::East {
                                eb.x + eb.w + STUB
                            } else {
                                eb.x - STUB
                            };
                        }
                    }
                    if x_inside(e1.0, start_box) {
                        if let Some(sb) = start_box {
                            e1.0 = if ed == PortDir::East {
                                sb.x + sb.w + STUB
                            } else {
                                sb.x - STUB
                            };
                        }
                    }
                    let clear_y = pick_clear_y(s1, e1, start_box, end_box, STUB);
                    vec![s1, (s1.0, clear_y), (e1.0, clear_y), e1]
                }
            } else {
                let mid_y = (s.1 + e.1) * 0.5;
                if sd != ed
                    && sd.leaves_forward(dx, dy)
                    && ed.enters_forward(dx, dy)
                    && !y_inside(mid_y, start_box)
                    && !y_inside(mid_y, end_box)
                {
                    vec![(s.0, mid_y), (e.0, mid_y)]
                } else {
                    let (_, svy) = sd.unit();
                    let (_, evy) = ed.unit();
                    let mut s1 = (s.0, s.1 + svy * STUB);
                    let mut e1 = (e.0, e.1 + evy * STUB);
                    if y_inside(s1.1, end_box) {
                        if let Some(eb) = end_box {
                            s1.1 = if sd == PortDir::South {
                                eb.y + eb.h + STUB
                            } else {
                                eb.y - STUB
                            };
                        }
                    }
                    if y_inside(e1.1, start_box) {
                        if let Some(sb) = start_box {
                            e1.1 = if ed == PortDir::South {
                                sb.y + sb.h + STUB
                            } else {
                                sb.y - STUB
                            };
                        }
                    }
                    let clear_x = pick_clear_x(s1, e1, start_box, end_box, STUB);
                    vec![s1, (clear_x, s1.1), (clear_x, e1.1), e1]
                }
            }
        }
        (Some(sd), None) => {
            if sd.is_horizontal() {
                if sd.leaves_forward(dx, dy) {
                    let mid_x = (s.0 + e.0) * 0.5;
                    vec![(mid_x, s.1), (mid_x, e.1)]
                } else {
                    let (svx, _) = sd.unit();
                    let s1 = (s.0 + svx * STUB, s.1);
                    let clear_y = pick_clear_y(s1, e, start_box, None, STUB);
                    if y_inside(e.1, start_box) {
                        vec![s1, (s1.0, clear_y), (e.0, clear_y)]
                    } else {
                        vec![s1, (s1.0, e.1)]
                    }
                }
            } else if sd.leaves_forward(dx, dy) {
                let mid_y = (s.1 + e.1) * 0.5;
                vec![(s.0, mid_y), (e.0, mid_y)]
            } else {
                let (_, svy) = sd.unit();
                let s1 = (s.0, s.1 + svy * STUB);
                let clear_x = pick_clear_x(s1, e, start_box, None, STUB);
                if x_inside(e.0, start_box) {
                    vec![s1, (clear_x, s1.1), (clear_x, e.1)]
                } else {
                    vec![s1, (e.0, s1.1)]
                }
            }
        }
        (None, Some(ed)) => {
            if ed.is_horizontal() {
                if ed.enters_forward(dx, dy) {
                    let mid_x = (s.0 + e.0) * 0.5;
                    vec![(mid_x, s.1), (mid_x, e.1)]
                } else {
                    let (evx, _) = ed.unit();
                    let e1 = (e.0 + evx * STUB, e.1);
                    let clear_y = pick_clear_y(s, e1, None, end_box, STUB);
                    if y_inside(s.1, end_box) {
                        vec![(s.0, clear_y), (e1.0, clear_y), e1]
                    } else {
                        vec![(e1.0, s.1), e1]
                    }
                }
            } else if ed.enters_forward(dx, dy) {
                let mid_y = (s.1 + e.1) * 0.5;
                vec![(s.0, mid_y), (e.0, mid_y)]
            } else {
                let (_, evy) = ed.unit();
                let e1 = (e.0, e.1 + evy * STUB);
                let clear_x = pick_clear_x(s, e1, None, end_box, STUB);
                if x_inside(s.0, end_box) {
                    vec![(clear_x, s.1), (clear_x, e1.1), e1]
                } else {
                    vec![(s.0, e1.1), e1]
                }
            }
        }
        (None, None) => {
            if dx.abs() >= dy.abs() {
                let mid_x = (s.0 + e.0) * 0.5;
                vec![(mid_x, s.1), (mid_x, e.1)]
            } else {
                let mid_y = (s.1 + e.1) * 0.5;
                vec![(s.0, mid_y), (e.0, mid_y)]
            }
        }
    };
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(raw.len());
    let mut prev = s;
    for pt in raw {
        if (pt.0 - prev.0).abs() > 1e-3 || (pt.1 - prev.1).abs() > 1e-3 {
            out.push(pt);
            prev = pt;
        }
    }
    while let Some(&last) = out.last() {
        if (last.0 - e.0).abs() <= 1e-3 && (last.1 - e.1).abs() <= 1e-3 {
            out.pop();
        } else {
            break;
        }
    }
    out
}

/// Arc-length midpoint of a polyline (matches `formats::drawio::edge_position(pts, 0.5, 0.0)`).
pub(crate) fn polyline_midpoint(pts: &[(f32, f32)]) -> (f32, f32) {
    if pts.is_empty() {
        return (0.0, 0.0);
    }
    let seg_len = |w: &[(f32, f32)]| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
    let mut left = pts.windows(2).map(seg_len).sum::<f32>() * 0.5;
    for w in pts.windows(2) {
        let len = seg_len(w);
        if len > 0.0 && left <= len {
            let t = left / len;
            return (
                w[0].0 + (w[1].0 - w[0].0) * t,
                w[0].1 + (w[1].1 - w[0].1) * t,
            );
        }
        left -= len;
    }
    pts[pts.len() - 1]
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
    pub id: u64,
    pub kind: NodeKind,
    pub bounds: Box2,
    pub rotation_deg: f32,
    pub label: String,
    pub rtl: Option<bool>,
    pub fill: Option<Color>,
    pub stroke: Color,
    pub stroke_width: f32,
    pub font_size: f32,
    pub text_color: Color,
    pub locked: bool,
    pub group_id: Option<u64>,
}

/// Editable connector edge between two ports or explicit terminal coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct DiagramEdge {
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
    pub rtl: Option<bool>,
    pub stroke: Stroke,
    pub orthogonal: bool,
}

/// Single editable page inside a [`DiagramSession`].
#[derive(Clone, Debug, PartialEq)]
pub struct DiagramPage {
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub nodes: Vec<DiagramNode>,
    pub edges: Vec<DiagramEdge>,
}

#[derive(Clone, Debug)]
struct Snapshot {
    pages: Vec<DiagramPage>,
    next_id: u64,
    revision: u64,
    approx_bytes: usize,
}

/// Interactive diagram editing session with bounded undo/redo, port-attached routing, and
/// lowering to paintable [`crate::Document`].
#[derive(Debug)]
pub struct DiagramSession {
    pages: Vec<DiagramPage>,
    next_id: u64,
    revision: u64,
    next_revision: u64,
    saved_revision: u64,
    undo_stack: VecDeque<Snapshot>,
    redo_stack: VecDeque<Snapshot>,
    history_bytes: usize,
}

impl DiagramSession {
    /// Create a blank single-page diagram (`width × height` in CSS px, e.g. `1200 × 800`).
    pub fn new_blank(width: f32, height: f32) -> Result<Self> {
        validate_size(width, height)?;
        Ok(Self {
            pages: vec![DiagramPage {
                name: "Page 1".to_string(),
                width,
                height,
                nodes: Vec::new(),
                edges: Vec::new(),
            }],
            next_id: 2,
            revision: 0,
            next_revision: 1,
            saved_revision: 0,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            history_bytes: 0,
        })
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
        let Some(prev) = self.undo_stack.pop_back() else {
            return false;
        };
        self.history_bytes = self.history_bytes.saturating_sub(prev.approx_bytes);
        let cur_bytes = approx_pages_bytes(&self.pages);
        if cur_bytes <= MAX_HISTORY_BYTES {
            self.history_bytes = self.history_bytes.saturating_add(cur_bytes);
            self.redo_stack.push_back(Snapshot {
                pages: self.pages.clone(),
                next_id: self.next_id,
                revision: self.revision,
                approx_bytes: cur_bytes,
            });
        } else {
            for ev in self.redo_stack.drain(..) {
                self.history_bytes = self.history_bytes.saturating_sub(ev.approx_bytes);
            }
        }
        self.pages = prev.pages;
        self.next_id = prev.next_id;
        self.revision = prev.revision;
        self.trim_history();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop_back() else {
            return false;
        };
        self.history_bytes = self.history_bytes.saturating_sub(next.approx_bytes);
        let cur_bytes = approx_pages_bytes(&self.pages);
        if cur_bytes <= MAX_HISTORY_BYTES {
            self.history_bytes = self.history_bytes.saturating_add(cur_bytes);
            self.undo_stack.push_back(Snapshot {
                pages: self.pages.clone(),
                next_id: self.next_id,
                revision: self.revision,
                approx_bytes: cur_bytes,
            });
        } else {
            for ev in self.undo_stack.drain(..) {
                self.history_bytes = self.history_bytes.saturating_sub(ev.approx_bytes);
            }
        }
        self.pages = next.pages;
        self.next_id = next.next_id;
        self.revision = next.revision;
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

    fn checkpoint(&mut self) {
        for ev in self.redo_stack.drain(..) {
            self.history_bytes = self.history_bytes.saturating_sub(ev.approx_bytes);
        }
        let cur_bytes = approx_pages_bytes(&self.pages);
        if cur_bytes <= MAX_HISTORY_BYTES {
            self.history_bytes = self.history_bytes.saturating_add(cur_bytes);
            self.undo_stack.push_back(Snapshot {
                pages: self.pages.clone(),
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
            name: clean.to_string(),
            width,
            height,
            nodes: Vec::new(),
            edges: Vec::new(),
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

    /// Add a new shape or text node onto `page_idx`, returning its stable node ID.
    pub fn add_node(
        &mut self,
        page_idx: usize,
        kind: NodeKind,
        bounds: Box2,
        label: impl Into<String>,
    ) -> Result<u64> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        let label = label.into();
        ensure!(label.len() <= MAX_LABEL_BYTES, "node label exceeds size limit");
        ensure!(
            self.pages[page_idx].nodes.len() + self.pages[page_idx].edges.len()
                < MAX_CELLS_PER_PAGE,
            "page cell limit exceeded"
        );
        ensure!(
            session_text_bytes(&self.pages).saturating_add(label.len()) <= MAX_SESSION_TEXT_BYTES,
            "session text budget exceeded"
        );
        validate_box(bounds)?;
        self.checkpoint();
        let id = self.alloc_id();
        let fill = if kind == NodeKind::TextBox {
            None
        } else {
            Some([218, 232, 252, 255])
        };
        let stroke_width = if kind == NodeKind::TextBox { 0.0 } else { 1.5 };
        self.pages[page_idx].nodes.push(DiagramNode {
            id,
            kind,
            bounds,
            rotation_deg: 0.0,
            label,
            rtl: None,
            fill,
            stroke: INK,
            stroke_width,
            font_size: 15.0,
            text_color: INK,
            locked: false,
            group_id: None,
        });
        Ok(id)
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
            .position(|n| n.id == node_id)
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        ensure!(!self.pages[page_idx].nodes[pos].locked, "node is locked");
        let mut next = self.pages[page_idx].nodes[pos].bounds;
        next.x += dx;
        next.y += dy;
        validate_box(next)?;
        self.checkpoint();
        self.pages[page_idx].nodes[pos].bounds = next;
        Ok(())
    }

    /// Resize node `node_id` to `new_bounds`.
    pub fn resize_node(&mut self, page_idx: usize, node_id: u64, new_bounds: Box2) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        validate_box(new_bounds)?;
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| n.id == node_id)
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        ensure!(!self.pages[page_idx].nodes[pos].locked, "node is locked");
        self.checkpoint();
        self.pages[page_idx].nodes[pos].bounds = new_bounds;
        Ok(())
    }

    /// Rotate node `node_id` to `degrees` (normalized to `[0, 360)`).
    pub fn rotate_node(&mut self, page_idx: usize, node_id: u64, degrees: f32) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        ensure!(degrees.is_finite(), "rotation must be finite");
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| n.id == node_id)
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        ensure!(!self.pages[page_idx].nodes[pos].locked, "node is locked");
        self.checkpoint();
        self.pages[page_idx].nodes[pos].rotation_deg = degrees.rem_euclid(360.0);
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
        ensure!(label.len() <= MAX_LABEL_BYTES, "node label exceeds size limit");
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| n.id == node_id)
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        let old_len = self.pages[page_idx].nodes[pos].label.len();
        let next_total = session_text_bytes(&self.pages)
            .saturating_sub(old_len)
            .saturating_add(label.len());
        ensure!(
            next_total <= MAX_SESSION_TEXT_BYTES,
            "session text budget exceeded"
        );
        self.checkpoint();
        self.pages[page_idx].nodes[pos].label = label;
        self.pages[page_idx].nodes[pos].rtl = rtl;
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
            .position(|n| n.id == node_id)
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        if let Some(sw) = stroke_width {
            ensure!(sw.is_finite() && (0.0..=64.0).contains(&sw), "invalid stroke width");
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
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| n.id == node_id)
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        self.checkpoint();
        let removed = self.pages[page_idx].nodes.remove(pos);
        for edge in &mut self.pages[page_idx].edges {
            if let Some((nid, port)) = edge.from_node
                && nid == node_id
            {
                edge.from_node = None;
                edge.from_point = Some(port.anchor_on_node(&removed));
            }
            if let Some((nid, port)) = edge.to_node
                && nid == node_id
            {
                edge.to_node = None;
                edge.to_point = Some(port.anchor_on_node(&removed));
            }
        }
        Ok(())
    }

    /// Move `node_id` to the front (highest z-order) of `page_idx`.
    pub fn bring_to_front(&mut self, page_idx: usize, node_id: u64) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| n.id == node_id)
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        self.checkpoint();
        let node = self.pages[page_idx].nodes.remove(pos);
        self.pages[page_idx].nodes.push(node);
        Ok(())
    }

    /// Move `node_id` to the back (lowest z-order) of `page_idx`.
    pub fn send_to_back(&mut self, page_idx: usize, node_id: u64) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| n.id == node_id)
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        self.checkpoint();
        let node = self.pages[page_idx].nodes.remove(pos);
        self.pages[page_idx].nodes.insert(0, node);
        Ok(())
    }

    /// Align multiple unlocked nodes on `page_idx` along `op`.
    pub fn align_nodes(&mut self, page_idx: usize, node_ids: &[u64], op: AlignOp) -> Result<()> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        let targets: Vec<usize> = self.pages[page_idx]
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| node_ids.contains(&n.id) && !n.locked)
            .map(|(i, _)| i)
            .collect();
        if targets.len() < 2 {
            return Ok(());
        }
        let nodes = &self.pages[page_idx].nodes;
        let min_x = targets.iter().map(|&i| nodes[i].bounds.x).fold(f32::INFINITY, f32::min);
        let max_x = targets
            .iter()
            .map(|&i| nodes[i].bounds.x + nodes[i].bounds.w)
            .fold(f32::NEG_INFINITY, f32::max);
        let min_y = targets.iter().map(|&i| nodes[i].bounds.y).fold(f32::INFINITY, f32::min);
        let max_y = targets
            .iter()
            .map(|&i| nodes[i].bounds.y + nodes[i].bounds.h)
            .fold(f32::NEG_INFINITY, f32::max);

        let mut proposed: Vec<(usize, Box2)> = Vec::with_capacity(targets.len());
        for &i in &targets {
            let mut b = nodes[i].bounds;
            match op {
                AlignOp::Left => b.x = min_x,
                AlignOp::CenterH => b.x = (min_x + max_x) * 0.5 - b.w * 0.5,
                AlignOp::Right => b.x = max_x - b.w,
                AlignOp::Top => b.y = min_y,
                AlignOp::MiddleV => b.y = (min_y + max_y) * 0.5 - b.h * 0.5,
                AlignOp::Bottom => b.y = max_y - b.h,
            }
            validate_box(b)?;
            proposed.push((i, b));
        }

        self.checkpoint();
        let nodes = &mut self.pages[page_idx].nodes;
        for (i, b) in proposed {
            nodes[i].bounds = b;
        }
        Ok(())
    }

    /// Connect two nodes via ports with optional orthogonal elbow routing and label.
    pub fn add_edge(
        &mut self,
        page_idx: usize,
        from: (u64, Port),
        to: (u64, Port),
        orthogonal: bool,
        label: impl Into<String>,
    ) -> Result<u64> {
        ensure!(page_idx < self.pages.len(), "page index out of bounds");
        let label = label.into();
        ensure!(label.len() <= MAX_LABEL_BYTES, "edge label exceeds size limit");
        ensure!(
            self.pages[page_idx].nodes.len() + self.pages[page_idx].edges.len()
                < MAX_CELLS_PER_PAGE,
            "page cell limit exceeded"
        );
        ensure!(
            session_text_bytes(&self.pages).saturating_add(label.len()) <= MAX_SESSION_TEXT_BYTES,
            "session text budget exceeded"
        );
        let has_from = self.pages[page_idx].nodes.iter().any(|n| n.id == from.0);
        let has_to = self.pages[page_idx].nodes.iter().any(|n| n.id == to.0);
        ensure!(has_from && has_to, "connector endpoint node not found");
        self.checkpoint();
        let id = self.alloc_id();
        let mut stroke = Stroke::default();
        stroke.end_arrow = true;
        self.pages[page_idx].edges.push(DiagramEdge {
            id,
            from_node: Some(from),
            to_node: Some(to),
            from_point: None,
            to_point: None,
            waypoints: Vec::new(),
            label,
            rtl: None,
            stroke,
            orthogonal,
        });
        Ok(id)
    }

    /// Resolve the live polyline points of `edge` on `page_idx` (dynamically tracking moved/rotated nodes).
    pub fn resolve_edge_points(&self, page_idx: usize, edge_id: u64) -> Option<Vec<(f32, f32)>> {
        let page = self.pages.get(page_idx)?;
        let edge = page.edges.iter().find(|e| e.id == edge_id)?;
        Some(compute_edge_points(page, edge))
    }

    /// Topmost node hit-test at canvas coordinates `(x, y)` (rotation-aware).
    pub fn hit_test_node(&self, page_idx: usize, x: f32, y: f32) -> Option<u64> {
        let page = self.pages.get(page_idx)?;
        page.nodes
            .iter()
            .rev()
            .find(|n| {
                let (lx, ly) = if n.rotation_deg.abs() > 0.01 {
                    rotate_point((x, y), n.bounds.center(), -n.rotation_deg)
                } else {
                    (x, y)
                };
                n.bounds.contains(lx, ly)
            })
            .map(|n| n.id)
    }

    /// Lower the entire edited diagram into a paintable [`crate::Document`] ready for `rosoom-render`.
    pub fn to_document(&self) -> Result<Document> {
        let mut doc = Document::default();
        for dp in &self.pages {
            let mut page = Page::new(&dp.name, dp.width, dp.height);
            // 1. Render shapes & labels in z-order.
            for node in &dp.nodes {
                let mut group_items = Vec::new();
                if node.kind != NodeKind::TextBox {
                    let mut shapes = preset(node.kind.preset_name(), node.bounds, &[])?;
                    for sh in &mut shapes {
                        match node.fill {
                            Some(c) => sh.recolor(c),
                            None => sh.fill = None,
                        }
                        if sh.stroke.is_some() {
                            sh.stroke = if node.stroke_width > 0.0 {
                                Some(Stroke {
                                    color: node.stroke,
                                    width: node.stroke_width,
                                    ..Stroke::default()
                                })
                            } else {
                                None
                            };
                        }
                        group_items.push(Item::Shape(sh.clone()));
                    }
                }
                if !node.label.is_empty() {
                    group_items.push(Item::Text(TextBox {
                        align: Align::Center,
                        anchor: Anchor::Middle,
                        insets: [6.0; 4],
                        bounds: node.bounds,
                        text: node.label.clone(),
                        size: node.font_size,
                        color: node.text_color,
                        rtl: node.rtl,
                        ..TextBox::default()
                    }));
                }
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
            // 2. Render connectors & edge labels.
            for edge in &dp.edges {
                let pts = compute_edge_points(dp, edge);
                if pts.len() >= 2 {
                    if edge.stroke.width > 0.0 {
                        page.items.push(Item::Connector {
                            points: pts.clone(),
                            stroke: edge.stroke.clone(),
                        });
                    }
                    if !edge.label.is_empty() {
                        let (mx, my) = polyline_midpoint(&pts);
                        page.items.push(Item::Text(TextBox {
                            align: Align::Center,
                            anchor: Anchor::Middle,
                            bounds: Box2::new(mx - 60.0, my - 14.0, 120.0, 28.0),
                            text: edge.label.clone(),
                            size: 12.0,
                            color: edge.stroke.color,
                            rtl: edge.rtl,
                            ..TextBox::default()
                        }));
                    }
                }
            }
            doc.pages.push(page);
        }
        Ok(doc)
    }
}

pub(crate) fn compute_edge_points(page: &DiagramPage, edge: &DiagramEdge) -> Vec<(f32, f32)> {
    let start_info = edge.from_node.and_then(|(nid, port)| {
        page.nodes.iter().find(|n| n.id == nid).map(|n| {
            let (rx, ry) = port.drawio_ratio();
            (
                port.anchor_on_node(n),
                port_exit_dir(rx, ry, n.rotation_deg),
                rotated_aabb(n.bounds, n.rotation_deg),
            )
        })
    });
    let end_info = edge.to_node.and_then(|(nid, port)| {
        page.nodes.iter().find(|n| n.id == nid).map(|n| {
            let (rx, ry) = port.drawio_ratio();
            (
                port.anchor_on_node(n),
                port_exit_dir(rx, ry, n.rotation_deg),
                rotated_aabb(n.bounds, n.rotation_deg),
            )
        })
    });
    let start = start_info.map(|(pt, _, _)| pt).or(edge.from_point);
    let end = end_info.map(|(pt, _, _)| pt).or(edge.to_point);
    let mut pts = Vec::new();
    if let Some(s) = start {
        pts.push(s);
    }
    if edge.orthogonal && edge.waypoints.is_empty() {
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
        pts.extend_from_slice(&edge.waypoints);
    }
    if let Some(e) = end {
        pts.push(e);
    }
    pts
}

fn session_text_bytes(pages: &[DiagramPage]) -> usize {
    pages
        .iter()
        .map(|p| {
            p.name.len()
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

fn approx_pages_bytes(pages: &[DiagramPage]) -> usize {
    pages
        .iter()
        .map(|p| {
            128 + p.name.len()
                + p.nodes
                    .iter()
                    .map(|n| 192 + n.label.len())
                    .fold(0usize, usize::saturating_add)
                + p.edges
                    .iter()
                    .map(|e| 160 + e.label.len() + e.waypoints.len() * 8)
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

fn validate_box(b: Box2) -> Result<()> {
    if ![b.x, b.y, b.w, b.h].iter().all(|v| v.is_finite())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagram_session_nodes_port_connectors_align_zorder_and_undo_redo() {
        let mut s = DiagramSession::new_blank(1200.0, 800.0).unwrap();
        let a = s
            .add_node(0, NodeKind::RoundedRect, Box2::new(100.0, 100.0, 160.0, 80.0), "البداية")
            .unwrap();
        let b = s
            .add_node(0, NodeKind::Diamond, Box2::new(400.0, 120.0, 140.0, 100.0), "قرار")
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
        assert!(s.resize_node(0, a, Box2::new(0.0, 0.0, f32::NAN, 50.0)).is_err());

        // Undo & redo work cleanly.
        assert!(s.undo());
        assert!(s.redo());
    }
}
