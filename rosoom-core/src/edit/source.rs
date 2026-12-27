// SPDX-License-Identifier: MPL-2.0
//! Offline text imports. Preview parses data only. Layout runs on explicit generation.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

#[cfg(not(target_arch = "wasm32"))]
mod insert;
mod sql;
mod uml;

const SOURCE: &str = "rosoomSourceV1";
const LIMIT: usize = 12 * 1024;

#[derive(Default)]
struct Graph {
    nodes: Vec<(String, NodeKind, String)>,
    links: Vec<(usize, usize, String, UmlLine)>,
    sequence: bool,
    vertical: bool,
    reverse: bool,
    rtl: bool,
    branches: HashSet<usize>,
}

impl Graph {
    fn node(&mut self, key: &str, kind: NodeKind, label: &str) -> Result<usize> {
        ensure!(!key.is_empty() && !label.is_empty(), "missing name");
        if let Some(i) = self.nodes.iter().position(|n| n.0 == key) {
            if label != key || kind != NodeKind::Rectangle {
                self.nodes[i] = (key.into(), kind, label.into());
            }
            return Ok(i);
        }
        ensure!(self.nodes.len() < 128, "too many shapes");
        self.nodes.push((key.into(), kind, label.into()));
        Ok(self.nodes.len() - 1)
    }
    fn link(&mut self, a: usize, b: usize, label: &str) -> Result<()> {
        ensure!(self.links.len() < 256, "too many links");
        self.links
            .push((a, b, label.trim().into(), UmlLine::Directed));
        Ok(())
    }

    fn draw(self, s: &mut DiagramSession, page: usize, rtl: bool) -> Result<()> {
        self.draw_timed(s, page, rtl, &[], 0)
    }

    fn draw_timed(
        self,
        s: &mut DiagramSession,
        page: usize,
        rtl: bool,
        times: &[usize],
        notes: usize,
    ) -> Result<()> {
        ensure!(!self.nodes.is_empty(), "empty diagram");
        let columns = if self.sequence {
            self.nodes.len()
        } else if self.vertical {
            1
        } else {
            self.nodes.len().min(4)
        };
        let rows = self.nodes.len().div_ceil(columns);
        let height = |label: &str| {
            (label
                .lines()
                .map(|l| l.chars().count().max(1).div_ceil(24))
                .sum::<usize>() as f32
                * 22.
                + 36.)
                .max(68.)
        };
        let step = self.nodes.iter().map(|n| height(&n.2)).fold(0., f32::max) + 80.;
        let width = columns as f32 * 330. + if self.branches.is_empty() { 0. } else { 330. };
        let h = if self.sequence {
            step + 80. + (self.links.len() + notes) as f32 * 76.
        } else {
            rows as f32 * step
        };
        validate_size(width, h)?;
        let mut ids = Vec::new();
        for (i, (_, kind, label)) in self.nodes.into_iter().enumerate() {
            ensure!(label.len() <= MAX_LABEL_BYTES, "long label");
            let x = (i % columns) as f32 * 330.
                + 40.
                + if self.branches.contains(&i) { 330. } else { 0. };
            let x = if rtl { width - x - 250. } else { x };
            let row = if self.reverse {
                rows - 1 - i / columns
            } else {
                i / columns
            };
            let b = Box2::new(
                x,
                32. + row as f32 * step,
                250.,
                if self.sequence {
                    step - 80.
                } else {
                    height(&label)
                },
            );
            validate_box(b)?;
            let id = s.alloc_id();
            ids.push(id);
            s.pages[page]
                .nodes
                .push(DiagramNode::fresh(id, kind, b, label, 0));
        }
        if self.sequence {
            // Thin attached targets put each message at its own time on the lifeline.
            for (i, id) in ids.iter_mut().enumerate() {
                let b = s.pages[page].nodes[i].bounds;
                *id = s.alloc_id();
                let line = Box2::new(b.x + 124., b.y + b.h, 2., h - b.y - b.h - 20.);
                validate_box(line)?;
                s.pages[page].nodes.push(DiagramNode::fresh(
                    *id,
                    NodeKind::Rectangle,
                    line,
                    String::new(),
                    0,
                ));
            }
        }
        let count = self.links.len();
        for (i, (a, b, label, style)) in self.links.into_iter().enumerate() {
            ensure!(label.len() <= MAX_LABEL_BYTES, "long link");
            let port = if self.sequence {
                Port::Fraction(
                    0.5f32.to_bits(),
                    (times.get(i).copied().unwrap_or(i + 1) as f32 / (count + notes + 1) as f32)
                        .to_bits(),
                )
            } else {
                Port::Floating
            };
            let mut edge = s.pages[page].draft(
                0,
                Terminal::Node(ids[a], port),
                Terminal::Node(ids[b], port),
                RouteKind::Straight,
            );
            edge.id = s.alloc_id();
            edge.label = label;
            for change in style.style() {
                edge.restyle(&change)?;
            }
            if a == b {
                let bounds = s.pages[page]
                    .nodes
                    .iter()
                    .find(|n| n.id == ids[a])
                    .context("loop")?
                    .bounds;
                let (x, y) = port.anchor_point(bounds);
                let side = if rtl { -1. } else { 1. };
                let bend = x + side * (bounds.w / 2. + 32.);
                edge.waypoints = vec![(bend, y - 18.), (bend, y + 18.)];
            }
            s.pages[page].edges.push(edge);
        }
        s.pages[page].width = width;
        s.pages[page].height = h;
        Ok(())
    }
}

impl DiagramSession {
    pub fn diagram_source(&self, page: usize) -> Option<String> {
        let value = self.pages.get(page)?.data.as_ref()?.value(SOURCE)?;
        if value.len() > LIMIT * 4 / 3 {
            return None;
        }
        String::from_utf8(STANDARD.decode(value).ok()?).ok()
    }

    /// A new page unless explicitly replacing a page with saved source.
    pub fn generate_diagram(&mut self, page: usize, text: &str, rtl: bool) -> Result<usize> {
        ensure!(
            text.len() <= LIMIT
                && !self.locked()
                && text.chars().all(|c| matches!(c, '\t' | '\r' | '\n')
                    || (c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}'))),
            "unavailable source"
        );
        let old = self.pages.get(page).context("missing page")?;
        let replace = self.diagram_source(page).is_some();
        let mut graph = Graph::default();
        let head = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with(['%', '\'']))
            .unwrap_or_default();
        let sql = ![
            "@startuml",
            "graph",
            "flowchart",
            "sequenceDiagram",
            "classDiagram",
        ]
        .iter()
        .any(|&prefix| head.starts_with(prefix));
        let name = if sql {
            sql::parse(&mut graph, text)?;
            "SQL"
        } else {
            uml::parse(&mut graph, text)?
        };
        let mut trial = self.without_history();
        let index = if replace {
            ensure!(
                !old.has_locked()
                    && old.layers.iter().all(Layer::editable)
                    && old.hidden_cells() == 0,
                "protected page"
            );
            trial.pages[page].nodes.clear();
            trial.pages[page].edges.clear();
            page
        } else {
            trial.add_page(name, 800., 600.)?
        };
        let rtl = rtl || graph.rtl || graph.nodes.iter().any(|n| label_rtl(None, &n.2));
        graph.draw(&mut trial, index, rtl)?;
        let mut data = trial.page_data(index);
        data.entries.retain(|(k, _)| k != SOURCE);
        data.entries.push((SOURCE.into(), STANDARD.encode(text)));
        trial.set_data(
            index,
            DataChange {
                page: Some(data),
                ..Default::default()
            },
        )?;
        ensure!(
            session_text_bytes(&trial.pages) <= MAX_SESSION_TEXT_BYTES,
            "text budget"
        );
        self.checkpoint();
        self.pages = trial.pages;
        self.next_id = trial.next_id;
        Ok(index)
    }
}
