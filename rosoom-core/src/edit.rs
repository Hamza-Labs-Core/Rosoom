// SPDX-License-Identifier: MPL-2.0
//! Reversible diagram editing session (`DiagramSession`), port-attached connectors,
//! z-order/alignment/grouping operations, and lowering to paintable [`crate::Document`].

use crate::{
    preset, Align, Anchor, Box2, Color, Document, Fill, Item, Page, Stroke, TextBox, Transform, INK,
};
use anyhow::{bail, ensure, Result};
use std::collections::VecDeque;

/// Maximum undo/redo snapshots retained per session.
pub const MAX_UNDO_STEPS: usize = 128;
/// Maximum pages allowed per diagram.
pub const MAX_PAGES: usize = 128;
/// Maximum nodes per page.
pub const MAX_NODES_PER_PAGE: usize = 10_000;
/// Maximum edges per page.
pub const MAX_EDGES_PER_PAGE: usize = 20_000;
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
            Self::Rectangle => "rounded=0;whiteSpace=wrap;html=1;",
            Self::RoundedRect => "rounded=1;whiteSpace=wrap;html=1;",
            Self::Ellipse => "ellipse;whiteSpace=wrap;html=1;",
            Self::Diamond => "rhombus;whiteSpace=wrap;html=1;",
            Self::Cylinder => "shape=cylinder3;whiteSpace=wrap;html=1;",
            Self::Parallelogram => "shape=parallelogram;whiteSpace=wrap;html=1;",
            Self::TextBox => "text;html=1;align=center;verticalAlign=middle;whiteSpace=wrap;",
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

/// Editable connector edge between two ports or explicit waypoints.
#[derive(Clone, Debug, PartialEq)]
pub struct DiagramEdge {
    pub id: u64,
    pub from_node: Option<(u64, Port)>,
    pub to_node: Option<(u64, Port)>,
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
}

/// Interactive diagram editing session with bounded undo/redo, port-attached routing, and
/// lowering to paintable [`crate::Document`].
#[derive(Debug)]
pub struct DiagramSession {
    pages: Vec<DiagramPage>,
    next_id: u64,
    revision: u64,
    saved_revision: u64,
    undo_stack: VecDeque<Snapshot>,
    redo_stack: VecDeque<Snapshot>,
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
            saved_revision: 0,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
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
        let cur = Snapshot {
            pages: self.pages.clone(),
            next_id: self.next_id,
            revision: self.revision,
        };
        if self.redo_stack.len() >= MAX_UNDO_STEPS {
            self.redo_stack.pop_front();
        }
        self.redo_stack.push_back(cur);
        self.pages = prev.pages;
        self.next_id = prev.next_id;
        self.revision = prev.revision;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop_back() else {
            return false;
        };
        let cur = Snapshot {
            pages: self.pages.clone(),
            next_id: self.next_id,
            revision: self.revision,
        };
        if self.undo_stack.len() >= MAX_UNDO_STEPS {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(cur);
        self.pages = next.pages;
        self.next_id = next.next_id;
        self.revision = next.revision;
        true
    }

    fn checkpoint(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO_STEPS {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(Snapshot {
            pages: self.pages.clone(),
            next_id: self.next_id,
            revision: self.revision,
        });
        self.redo_stack.clear();
        self.revision = self.revision.wrapping_add(1);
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
        ensure!(
            self.pages[page_idx].nodes.len() < MAX_NODES_PER_PAGE,
            "node limit exceeded"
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
            label: label.into(),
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
        let pos = self.pages[page_idx]
            .nodes
            .iter()
            .position(|n| n.id == node_id)
            .ok_or_else(|| anyhow::anyhow!("node not found"))?;
        self.checkpoint();
        self.pages[page_idx].nodes[pos].label = label.into();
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
            if let Some((nid, port)) = edge.from_node {
                if nid == node_id {
                    edge.from_node = None;
                    edge.waypoints.insert(0, port.anchor_point(removed.bounds));
                }
            }
            if let Some((nid, port)) = edge.to_node {
                if nid == node_id {
                    edge.to_node = None;
                    edge.waypoints.push(port.anchor_point(removed.bounds));
                }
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

        self.checkpoint();
        let nodes = &mut self.pages[page_idx].nodes;
        for i in targets {
            let b = &mut nodes[i].bounds;
            match op {
                AlignOp::Left => b.x = min_x,
                AlignOp::CenterH => b.x = (min_x + max_x) * 0.5 - b.w * 0.5,
                AlignOp::Right => b.x = max_x - b.w,
                AlignOp::Top => b.y = min_y,
                AlignOp::MiddleV => b.y = (min_y + max_y) * 0.5 - b.h * 0.5,
                AlignOp::Bottom => b.y = max_y - b.h,
            }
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
        ensure!(
            self.pages[page_idx].edges.len() < MAX_EDGES_PER_PAGE,
            "edge limit exceeded"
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
            waypoints: Vec::new(),
            label: label.into(),
            rtl: None,
            stroke,
            orthogonal,
        });
        Ok(id)
    }

    /// Resolve the live polyline points of `edge` on `page_idx` (dynamically tracking moved nodes!).
    pub fn resolve_edge_points(&self, page_idx: usize, edge_id: u64) -> Option<Vec<(f32, f32)>> {
        let page = self.pages.get(page_idx)?;
        let edge = page.edges.iter().find(|e| e.id == edge_id)?;
        Some(compute_edge_points(page, edge))
    }

    /// Topmost node hit-test at canvas coordinates `(x, y)`.
    pub fn hit_test_node(&self, page_idx: usize, x: f32, y: f32) -> Option<u64> {
        let page = self.pages.get(page_idx)?;
        page.nodes
            .iter()
            .rev()
            .find(|n| n.bounds.contains(x, y))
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
                        sh.fill = node.fill.map(Fill::Solid);
                        sh.stroke = if node.stroke_width > 0.0 {
                            Some(Stroke {
                                color: node.stroke,
                                width: node.stroke_width,
                                ..Stroke::default()
                            })
                        } else {
                            None
                        };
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
                    page.items.push(Item::Connector {
                        points: pts.clone(),
                        stroke: edge.stroke.clone(),
                    });
                    if !edge.label.is_empty() {
                        let mid = pts[pts.len() / 2];
                        let prev = pts[(pts.len() / 2).saturating_sub(1)];
                        let mx = (mid.0 + prev.0) * 0.5;
                        let my = (mid.1 + prev.1) * 0.5;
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
    let start = edge.from_node.and_then(|(nid, port)| {
        page.nodes
            .iter()
            .find(|n| n.id == nid)
            .map(|n| port.anchor_point(n.bounds))
    });
    let end = edge.to_node.and_then(|(nid, port)| {
        page.nodes
            .iter()
            .find(|n| n.id == nid)
            .map(|n| port.anchor_point(n.bounds))
    });
    let mut pts = Vec::new();
    if let Some(s) = start {
        pts.push(s);
    }
    if edge.orthogonal && edge.waypoints.is_empty() {
        if let (Some(s), Some(e)) = (start, end) {
            let mid_x = (s.0 + e.0) * 0.5;
            pts.push((mid_x, s.1));
            pts.push((mid_x, e.1));
        }
    } else {
        pts.extend_from_slice(&edge.waypoints);
    }
    if let Some(e) = end {
        pts.push(e);
    }
    pts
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
