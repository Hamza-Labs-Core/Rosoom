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

    fn restyle(&mut self, change: &Restyle) -> Result<()> {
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
                self.stroke.width = *width;
            }
            Restyle::Dash(dash) => {
                ensure!(
                    dash.len() <= 16 && dash.iter().all(|v| (0.1..=128.).contains(v)),
                    "invalid dash"
                );
                self.stroke.dash = dash.clone();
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
            Restyle::Jump(jump) => self.stroke.jump = *jump,
            Restyle::Straighten => {
                self.waypoints.clear();
                self.local_waypoints = None;
                self.auto_route = self.right_angled();
            }
        }
        Ok(())
    }
}

fn opaque([r, g, b, _]: Color) -> Color {
    [r, g, b, 255]
}

impl DiagramSession {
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
        if let Some(look) = &self.look {
            edge.wear(look);
        }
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
        Ok(())
    }
}
