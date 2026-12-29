// SPDX-License-Identifier: MPL-2.0
//! How connectors look: one change for one connector or for many, and the look
//! that the next connector takes over.
use super::*;
use crate::{Arrow, Jump};

/// One change of the look or the route of connectors.
#[derive(Clone, Debug, PartialEq)]
pub enum Restyle {
    Color(Color),
    /// From 0 to 1. Labels stay as they are.
    Opacity(f32),
    Width(f32),
    /// Lengths of lines and gaps. Empty for a whole line.
    Dash(Vec<f32>),
    /// Values in draw.io units, evaluated separately for each selected line.
    Pattern(Vec<f32>),
    FixedDash(bool),
    LineShape(crate::LineShape),
    LineWidth(f32),
    Spacing {
        start: bool,
        distance: f32,
    },
    HeadFill {
        start: bool,
        filled: bool,
    },
    JumpSize(f32),
    JumpKind(Option<crate::JumpKind>),
    /// The kind of an arrowhead and whether it is filled, or none.
    Head {
        start: bool,
        kind: Option<(Arrow, bool)>,
    },
    /// None for a size that goes with the width of the line.
    HeadSize {
        start: bool,
        size: Option<f32>,
    },
    Route(RouteKind),
    Rounded(bool),
    Jump(Option<Jump>),
    /// Forget the bends drawn by hand.
    Straighten,
}

/// The look a new connector takes over from the one changed last.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    stroke: Stroke,
    rounded: Option<bool>,
}

impl DiagramEdge {
    pub fn look(&self) -> Look {
        Look {
            stroke: self.stroke.clone(),
            rounded: self.rounded,
        }
    }

    pub(super) fn wear(&mut self, look: &Look) {
        let own_label = self.label_color == Some(self.stroke.color);
        self.stroke = look.stroke.clone();
        if own_label {
            self.label_color = Some(opaque(self.stroke.color));
        }
        if !self.curved {
            self.rounded = look.rounded.or(self.rounded);
        }
    }

    pub(super) fn restyle(&mut self, change: &Restyle) -> Result<()> {
        match change {
            Restyle::Color([r, g, b, _]) => {
                let new = [*r, *g, *b, self.stroke.color[3]];
                if !self.label_color_explicit
                    && self.label_color.map(opaque) == Some(opaque(self.stroke.color))
                {
                    self.label_color = Some(opaque(new));
                }
                self.stroke.color = new;
                if self.stroke.width == 0. {
                    // A colour for a hidden line shows the line.
                    self.stroke.width = Stroke::default().width;
                }
            }
            Restyle::Opacity(part) => {
                ensure!((0.0..=1.).contains(part), "invalid opacity");
                if !self.label_color_explicit && self.label_color == Some(self.stroke.color) {
                    self.label_color = Some(opaque(self.stroke.color));
                }
                self.stroke.color[3] = (part * 255.).round() as u8;
            }
            Restyle::Width(width) => {
                ensure!((0.0..=64.).contains(width), "invalid width");
                if !self.stroke.fixed_dash {
                    let factor = (*width).max(1.) / self.stroke.width.max(1.);
                    for length in &mut self.stroke.dash {
                        *length *= factor;
                    }
                }
                self.stroke.width = *width;
            }
            Restyle::Dash(dash) | Restyle::Pattern(dash) => {
                ensure!(
                    dash.len() <= 16 && dash.iter().all(|v| (0.1..=128.).contains(v)),
                    "invalid dash"
                );
                self.stroke.dash = dash.clone();
                if matches!(change, Restyle::Pattern(_)) && !self.stroke.fixed_dash {
                    for v in &mut self.stroke.dash {
                        *v *= self.stroke.width.max(1.);
                    }
                }
            }
            Restyle::FixedDash(fixed) => self.stroke.fixed_dash = *fixed,
            Restyle::LineShape(shape) => self.stroke.line_shape = *shape,
            Restyle::LineWidth(width) => {
                ensure!((1.0..=512.).contains(width), "invalid line width");
                self.stroke.line_width = Some(*width);
            }
            Restyle::Spacing { start, distance } => {
                ensure!((0.0..=1000.).contains(distance), "invalid spacing");
                if *start {
                    self.stroke.start_space = *distance;
                } else {
                    self.stroke.end_space = *distance;
                }
            }
            Restyle::HeadFill { start, filled } => {
                if *start {
                    self.stroke.start_fill = *filled;
                } else {
                    self.stroke.end_fill = *filled;
                }
            }
            Restyle::JumpKind(kind) => {
                self.stroke.jump = kind.map(|kind| Jump {
                    kind,
                    size: self.stroke.jump.map_or(Jump::SIZE, |j| j.size),
                })
            }
            Restyle::JumpSize(size) => {
                ensure!((2.0..=64.).contains(size), "invalid jump size");
                self.stroke.jump = Some(Jump {
                    kind: self.stroke.jump.map_or(crate::JumpKind::Arc, |j| j.kind),
                    size: *size,
                });
            }
            Restyle::Head { start, kind } => {
                let (kind, filled) = kind.map_or((None, true), |(k, f)| (Some(k), f));
                let s = &mut self.stroke;
                if *start {
                    s.start_arrow = kind.is_some();
                    s.start_kind = kind.unwrap_or_default();
                    s.start_fill = filled;
                } else {
                    s.end_arrow = kind.is_some();
                    s.end_kind = kind.unwrap_or_default();
                    s.end_fill = filled;
                }
            }
            Restyle::HeadSize { start, size } => {
                ensure!(
                    size.is_none_or(|v| (1.0..=64.).contains(&v)),
                    "invalid arrowhead size"
                );
                *(if *start {
                    &mut self.stroke.start_size
                } else {
                    &mut self.stroke.end_size
                }) = *size;
            }
            Restyle::Route(kind) => self.set_kind(*kind),
            Restyle::Rounded(rounded) => self.rounded = Some(*rounded),
            Restyle::Jump(jump) => {
                ensure!(
                    jump.is_none_or(|j| (2.0..=64.).contains(&j.size)),
                    "invalid jump size"
                );
                self.stroke.jump = *jump;
            }
            Restyle::Straighten => {
                self.find_own_way();
            }
        }
        Ok(())
    }
}

fn opaque([r, g, b, _]: Color) -> Color {
    [r, g, b, 255]
}

/// One change of the paint of shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Repaint {
    /// None for no fill.
    Fill(Option<Color>),
    Stroke(Color),
    /// Of the border, from 0 to 64.
    Width(f32),
    /// Of the label as a whole. [`DiagramSession::retype`] also changes words
    /// that have a color of their own.
    Ink(Color),
}

impl DiagramNode {
    fn repaint(&mut self, change: Repaint) {
        match change {
            Repaint::Fill(fill) => self.fill = fill,
            Repaint::Stroke(color) => self.stroke = color,
            Repaint::Width(width) => self.stroke_width = width,
            Repaint::Ink(ink) => {
                self.text_color = ink;
                self.plain_ink = false;
            }
        }
    }
}

impl DiagramSession {
    /// Change the paint of shapes, all in one step to undo. False when that
    /// changes nothing. An error changes no shape: one of them is not there or
    /// is locked, or a width is not valid.
    pub fn repaint(&mut self, page: usize, ids: &[u64], changes: &[Repaint]) -> Result<bool> {
        ensure!(!ids.is_empty(), "select a shape");
        for change in changes {
            if let Repaint::Width(width) = change {
                ensure!((0.0..=64.).contains(width), "invalid stroke width");
            }
        }
        let sheet = self.pages.get(page).context("page index out of bounds")?;
        // Look each one up only once, as there may be thousands.
        let nodes = sheet.nodes.iter().enumerate();
        let places: HashMap<_, _> = nodes.map(|(at, n)| (n.id, at)).collect();
        let mut changed = Vec::new();
        for id in ids {
            let at = *places.get(id).context("node not found")?;
            let node = &sheet.nodes[at];
            ensure!(
                !node.locked && sheet.layers[node.layer].editable(),
                "node not found"
            );
            let mut new = node.clone();
            changes.iter().for_each(|change| new.repaint(*change));
            if new != *node {
                changed.push((at, new));
            }
        }
        if changed.is_empty() {
            return Ok(false);
        }
        self.checkpoint();
        for (at, node) in changed {
            self.pages[page].nodes[at] = node;
        }
        Ok(true)
    }

    /// Change the look of connectors, all in one step to undo. False when that
    /// changes nothing.
    pub fn restyle(&mut self, page: usize, ids: &[u64], changes: &[Restyle]) -> Result<bool> {
        ensure!(!ids.is_empty(), "select a connector");
        let mut changed = Vec::new();
        // Only another course needs a look at what is in the way, and one look
        // is enough for all.
        let rerouted = changes
            .iter()
            .any(|c| matches!(c, Restyle::Route(_) | Restyle::Straighten));
        let still = HashMap::new();
        let mut scene = None;
        for id in ids {
            let index = self.edge_index(page, *id)?;
            let mut edge = self.pages[page].edges[index].clone();
            for change in changes {
                edge.restyle(change)?;
            }
            if rerouted {
                let scene = scene.get_or_insert_with(|| Scene::new(&self.pages[page], &still));
                scene.route(&mut edge);
            }
            if edge != self.pages[page].edges[index] {
                changed.push((index, edge));
            }
        }
        if changed.is_empty() {
            return Ok(false);
        }
        self.checkpoint();
        for (index, edge) in changed {
            self.pages[page].edges[index] = edge;
        }
        Ok(true)
    }

    /// New connectors look like this from now on.
    pub fn draw_like(&mut self, look: Option<Look>) {
        self.look = look;
    }

    /// A connector as [`DiagramSession::connect`] would add it.
    pub fn draft(
        &self,
        page: usize,
        layer: usize,
        from: Terminal,
        to: Terminal,
        kind: RouteKind,
    ) -> Option<DiagramEdge> {
        let mut edge = self.pages.get(page)?.draft(layer, from, to, kind);
        self.dress_line(&mut edge);
        Some(edge)
    }

    /// Remove several connectors in one step.
    pub fn delete_edges(&mut self, page: usize, ids: &[u64]) -> Result<()> {
        for id in ids {
            self.edge_index(page, *id)?;
        }
        ensure!(!ids.is_empty(), "select a connector");
        self.checkpoint();
        self.pages[page].edges.retain(|e| !ids.contains(&e.id));
        self.pages[page].refit();
        Ok(())
    }
}
