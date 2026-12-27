// SPDX-License-Identifier: MPL-2.0
//! Moving-dash connectors (`flowAnimation=1`) and step-by-step presentation (#117).
use super::*;
use crate::formats::drawio;
use std::collections::BTreeMap;

/// Default dash pattern used by draw.io when `flowAnimation=1` is set on a
/// connector without an explicit `dashed=1` pattern.
pub const FLOW_DEFAULT_DASH: [f32; 2] = [8.0, 8.0];

/// Parsed draw.io `flowAnimation` configuration on a connector.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlowAnimation {
    /// Time in milliseconds for dashes to advance by one full pattern cycle.
    pub duration_ms: f32,
    /// Move dashes from target toward source (`flowAnimationDirection=reverse`).
    pub reverse: bool,
}

/// How presentation steps on a page were determined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepSource {
    /// Explicit `step` attribute or `stepN` tag on `<object>` / `<UserObject>`.
    Explicit,
    /// Multiple visible drawing layers on the page.
    Layers,
    /// Automatic spatial reading order (right-to-left in Arabic/RTL, left-to-right in LTR).
    ReadingOrder,
}

/// One reveal step during step-by-step presentation playback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepGroup {
    /// 1-based step number (or explicit step number from the file).
    pub number: u32,
    /// Visible shape IDs revealed at this step, in reading order.
    pub nodes: Vec<u64>,
    /// Visible connector IDs revealed at this step.
    pub edges: Vec<u64>,
    /// Short summary label for screen readers and the playback bar.
    pub label: String,
}

/// Compute the repeating dash cycle length of `stroke`, matching `arrow::emit_fitted_dashes`.
pub(crate) fn dash_cycle(stroke: &Stroke) -> f32 {
    if stroke.dash.is_empty() {
        return 16.0;
    }
    let w = stroke.width.max(0.5);
    if stroke.sleek && stroke.dash.len() <= 2 {
        let raw_d = stroke.dash[0].max(0.5);
        let raw_g = stroke.dash.get(1).copied().unwrap_or(raw_d).max(0.5);
        let is_dotted = raw_d <= w * 1.15 && raw_g >= raw_d * 1.5;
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
        return (base_d + base_g).max(1.0);
    }
    let mut raw = Vec::with_capacity(stroke.dash.len() * 2);
    raw.extend_from_slice(&stroke.dash);
    if !raw.len().is_multiple_of(2) {
        raw.extend_from_slice(&stroke.dash);
    }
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
        cycle += d + g;
    }
    cycle.max(1.0)
}

fn parse_step_digits(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 16 {
        return None;
    }
    let mut ascii = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        let d = match ch {
            '0'..='9' => ch,
            '\u{0660}'..='\u{0669}' => char::from_u32(u32::from('0') + (ch as u32 - 0x0660))?,
            '\u{06F0}'..='\u{06F9}' => char::from_u32(u32::from('0') + (ch as u32 - 0x06F0))?,
            _ => return None,
        };
        ascii.push(d);
    }
    let n: u32 = ascii.parse().ok()?;
    (1..=9999).contains(&n).then_some(n)
}

fn step_from_tag_token(token: &str) -> Option<u32> {
    let t = token.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    for prefix in ["step-", "step_", "step"] {
        if let Some(rest) = lower.strip_prefix(prefix)
            && let Some(n) = parse_step_digits(rest)
        {
            return Some(n);
        }
    }
    for prefix in ["خطوة-", "خطوة_", "خطوة"] {
        if let Some(rest) = t.strip_prefix(prefix)
            && let Some(n) = parse_step_digits(rest)
        {
            return Some(n);
        }
    }
    parse_step_digits(t)
}

pub(crate) fn step_from_data(data: Option<&CellData>) -> Option<u32> {
    let d = data?;
    if let Some(raw) = d.value("step")
        && let Some(n) = parse_step_digits(raw)
    {
        return Some(n);
    }
    if let Some(tags) = d.value("tags") {
        for token in tags.split(|c: char| c == ',' || c.is_whitespace()) {
            if let Some(n) = step_from_tag_token(token) {
                return Some(n);
            }
        }
    }
    None
}

fn is_step_tag_token(token: &str) -> bool {
    let t = token.trim();
    let lower = t.to_ascii_lowercase();
    (["step-", "step_", "step"]
        .iter()
        .any(|p| lower.strip_prefix(p).and_then(parse_step_digits).is_some()))
        || (["خطوة-", "خطوة_", "خطوة"]
            .iter()
            .any(|p| t.strip_prefix(p).and_then(parse_step_digits).is_some()))
}

fn update_step_entries(entries: &mut Vec<(String, String)>, step: Option<u32>) {
    match step {
        Some(n) => {
            let val = n.to_string();
            if let Some((_, existing)) = entries.iter_mut().find(|(k, _)| k == "step") {
                *existing = val;
            } else {
                entries.push(("step".to_owned(), val));
            }
            let tag = format!("step{n}");
            if let Some((idx, (_, existing))) = entries
                .iter_mut()
                .enumerate()
                .find(|(_, (k, _))| k == "tags")
            {
                let mut kept: Vec<&str> = existing
                    .split_whitespace()
                    .filter(|tok| !is_step_tag_token(tok))
                    .collect();
                kept.push(&tag);
                *existing = kept.join(" ");
                let _ = idx;
            } else {
                entries.push(("tags".to_owned(), tag));
            }
        }
        None => {
            entries.retain(|(k, _)| k != "step");
            if let Some(pos) = entries.iter().position(|(k, _)| k == "tags") {
                let kept: Vec<&str> = entries[pos]
                    .1
                    .split_whitespace()
                    .filter(|tok| !is_step_tag_token(tok))
                    .collect();
                if kept.is_empty() {
                    entries.remove(pos);
                } else {
                    entries[pos].1 = kept.join(" ");
                }
            }
        }
    }
}

pub(crate) fn is_graphic_ornament(node: &DiagramNode) -> bool {
    node.data
        .as_deref()
        .and_then(|d| d.value("rosoomGraphic"))
        .is_some_and(|v| matches!(v, "bar" | "bar-track" | "icon"))
}

pub(crate) fn is_legend_node(node: &DiagramNode) -> bool {
    node.data.as_deref().and_then(|d| d.value("rosoomGraphic")) == Some("legend")
}

/// Sort visible shapes into natural top-to-bottom row bands, and within each
/// row band from right-to-left when `rtl` is true or left-to-right otherwise.
pub(crate) fn sort_nodes_reading_order(nodes: &mut [&DiagramNode], rtl: bool) {
    nodes.sort_by(|a, b| a.bounds.y.total_cmp(&b.bounds.y).then(a.id.cmp(&b.id)));
    let mut start = 0;
    while start < nodes.len() {
        let first = nodes[start].bounds;
        let mut band_cy = first.center().1;
        let mut band_tol = (first.h * 0.5).max(12.0);
        let mut end = start + 1;
        while end < nodes.len() {
            let nb = nodes[end].bounds;
            let tol = band_tol.min((nb.h * 0.5).max(12.0));
            if (nb.center().1 - band_cy).abs() <= tol {
                band_cy =
                    (band_cy * (end - start) as f32 + nb.center().1) / (end - start + 1) as f32;
                band_tol = band_tol.max((nb.h * 0.5).max(12.0));
                end += 1;
            } else {
                break;
            }
        }
        nodes[start..end].sort_by(|a, b| {
            let cmp = a.bounds.x.total_cmp(&b.bounds.x);
            (if rtl { cmp.reverse() } else { cmp })
                .then(a.bounds.y.total_cmp(&b.bounds.y))
                .then(a.id.cmp(&b.id))
        });
        start = end;
    }
}

impl DiagramEdge {
    /// Return draw.io `flowAnimation` settings when `flowAnimation=1` is active on this connector.
    pub fn flow_animation(&self) -> Option<FlowAnimation> {
        let extra = self.extra.as_deref()?;
        if drawio::said(extra, "flowAnimation") != Some("1") {
            return None;
        }
        let duration_ms = drawio::said(extra, "flowAnimationDuration")
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| {
                if v < 20.0 {
                    (v * 1000.0).clamp(100.0, 10_000.0)
                } else {
                    v.clamp(100.0, 10_000.0)
                }
            })
            .unwrap_or(500.0);
        let reverse = matches!(
            drawio::said(extra, "flowAnimationDirection"),
            Some("reverse" | "alternate-reverse")
        );
        Some(FlowAnimation {
            duration_ms,
            reverse,
        })
    }
}

impl DiagramPage {
    /// True when at least one visible connector on this page uses `flowAnimation=1`.
    pub fn has_flow_animation(&self) -> bool {
        if !self.edges.iter().any(|e| e.flow_animation().is_some()) {
            return false;
        }
        let hidden = self.hidden();
        self.edges.iter().any(|e| {
            !self.layers[e.layer].hidden && !e.hidden(&hidden) && e.flow_animation().is_some()
        })
    }

    /// Loop period in milliseconds for on-screen or GIF dash animation.
    pub fn flow_period_ms(&self) -> f32 {
        self.edges
            .iter()
            .find_map(|e| e.flow_animation().map(|a| a.duration_ms))
            .unwrap_or(500.0)
    }

    /// Detached view of this page with connector `dash_offset` shifted to `time_ms`.
    pub fn with_flow_phase(&self, time_ms: f32) -> Cow<'_, DiagramPage> {
        if !self.edges.iter().any(|e| e.flow_animation().is_some()) {
            return Cow::Borrowed(self);
        }
        let mut copy = self.clone();
        for edge in &mut copy.edges {
            let Some(anim) = edge.flow_animation() else {
                continue;
            };
            if edge.stroke.dash.is_empty() {
                edge.stroke.dash = FLOW_DEFAULT_DASH.to_vec();
                edge.stroke.fixed_dash = true;
            }
            let cycle = dash_cycle(&edge.stroke);
            let phase = (time_ms / anim.duration_ms).rem_euclid(1.0);
            edge.stroke.dash_offset = if phase == 0.0 {
                0.0
            } else if anim.reverse {
                phase * cycle
            } else {
                -phase * cycle
            };
        }
        Cow::Owned(copy)
    }

    /// Infer whether the diagram's natural reading flow is right-to-left.
    pub fn is_rtl_flow(&self) -> bool {
        if self.paper.right {
            return true;
        }
        let mut rtl = 0usize;
        let mut ltr = 0usize;
        for node in self.visible_nodes() {
            if node.label.chars().any(char::is_alphabetic) {
                if label_rtl(node.rtl, &node.label) {
                    rtl += 1;
                } else {
                    ltr += 1;
                }
            }
        }
        rtl > ltr
    }

    /// Compute ordered presentation steps for this page without mutating it.
    pub fn presentation_steps(&self, rtl: bool) -> (StepSource, Vec<StepGroup>) {
        let hidden = self.hidden();
        let mut visible_nodes: Vec<&DiagramNode> = self
            .nodes
            .iter()
            .filter(|n| !hidden.contains(&n.id) && !is_graphic_ornament(n))
            .collect();
        sort_nodes_reading_order(&mut visible_nodes, rtl);

        let visible_edges: Vec<&DiagramEdge> = self
            .edges
            .iter()
            .filter(|e| !self.layers[e.layer].hidden && !e.hidden(&hidden))
            .collect();

        // 1. Explicit cell steps (`step` or `tags="stepN"`).
        let mut explicit_nodes: BTreeMap<u32, Vec<&DiagramNode>> = BTreeMap::new();
        let mut node_step_num: HashMap<u64, u32> = HashMap::new();
        for &node in &visible_nodes {
            if let Some(n) = step_from_data(node.data.as_deref()) {
                explicit_nodes.entry(n).or_default().push(node);
                node_step_num.insert(node.id, n);
            }
        }
        let mut explicit_edges: BTreeMap<u32, Vec<u64>> = BTreeMap::new();
        for &edge in &visible_edges {
            if let Some(n) = step_from_data(edge.data.as_deref()) {
                explicit_edges.entry(n).or_default().push(edge.id);
            }
        }
        if !explicit_nodes.is_empty() || !explicit_edges.is_empty() {
            for &edge in &visible_edges {
                if step_from_data(edge.data.as_deref()).is_some() {
                    continue;
                }
                let s_from = edge
                    .from_node
                    .and_then(|(id, _)| node_step_num.get(&id).copied());
                let s_to = edge
                    .to_node
                    .and_then(|(id, _)| node_step_num.get(&id).copied());
                if let Some(step) = match (s_from, s_to) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (Some(a), None) | (None, Some(a)) => Some(a),
                    (None, None) => None,
                } {
                    explicit_edges.entry(step).or_default().push(edge.id);
                }
            }
            let all_nums: std::collections::BTreeSet<u32> = explicit_nodes
                .keys()
                .chain(explicit_edges.keys())
                .copied()
                .collect();
            let groups = all_nums
                .into_iter()
                .map(|number| {
                    let nodes_in = explicit_nodes.remove(&number).unwrap_or_default();
                    let label = nodes_in
                        .iter()
                        .find_map(|n| {
                            let t = n.label.trim();
                            (!t.is_empty()).then(|| first_line(t))
                        })
                        .unwrap_or_else(|| {
                            if rtl {
                                format!("خطوة {number}")
                            } else {
                                format!("Step {number}")
                            }
                        });
                    StepGroup {
                        number,
                        nodes: nodes_in.into_iter().map(|n| n.id).collect(),
                        edges: explicit_edges.remove(&number).unwrap_or_default(),
                        label,
                    }
                })
                .collect();
            return (StepSource::Explicit, groups);
        }

        // 2. Layer-based steps when multiple visible non-empty layers exist.
        let active_layers: Vec<usize> = (0..self.layers.len())
            .filter(|&l| {
                !self.layers[l].hidden
                    && (visible_nodes.iter().any(|n| n.layer == l)
                        || visible_edges.iter().any(|e| e.layer == l))
            })
            .collect();
        if active_layers.len() > 1 {
            let groups = active_layers
                .into_iter()
                .enumerate()
                .map(|(i, l)| {
                    let number = (i + 1) as u32;
                    let nodes: Vec<u64> = visible_nodes
                        .iter()
                        .filter(|n| n.layer == l)
                        .map(|n| n.id)
                        .collect();
                    let edges: Vec<u64> = visible_edges
                        .iter()
                        .filter(|e| e.layer == l)
                        .map(|e| e.id)
                        .collect();
                    let name = self.layers[l].name.trim();
                    let label = if !name.is_empty() {
                        name.to_owned()
                    } else if rtl {
                        format!("طبقة {}", l + 1)
                    } else {
                        format!("Layer {}", l + 1)
                    };
                    StepGroup {
                        number,
                        nodes,
                        edges,
                        label,
                    }
                })
                .collect();
            return (StepSource::Layers, groups);
        }

        // 3. Automatic spatial reading-order steps (leaf shapes, respecting RTL/LTR).
        let container_ids: HashSet<u64> = visible_nodes.iter().filter_map(|n| n.group_id).collect();
        let leaves: Vec<&DiagramNode> = visible_nodes
            .iter()
            .copied()
            .filter(|n| {
                !is_legend_node(n) && (!n.layout_container() || !container_ids.contains(&n.id))
            })
            .collect();
        if leaves.is_empty() {
            return (StepSource::ReadingOrder, Vec::new());
        }
        let mut step_index_of: HashMap<u64, usize> = HashMap::with_capacity(leaves.len());
        let mut groups: Vec<StepGroup> = leaves
            .iter()
            .enumerate()
            .map(|(idx, n)| {
                step_index_of.insert(n.id, idx);
                let number = (idx + 1) as u32;
                let t = n.label.trim();
                let label = if !t.is_empty() {
                    first_line(t)
                } else if rtl {
                    format!("خطوة {number}")
                } else {
                    format!("Step {number}")
                };
                StepGroup {
                    number,
                    nodes: vec![n.id],
                    edges: Vec::new(),
                    label,
                }
            })
            .collect();
        // Propagate step index to ancestor containers as the earliest step of their children.
        for &node in &visible_nodes {
            if !step_index_of.contains_key(&node.id) {
                let min_child = visible_nodes
                    .iter()
                    .filter(|c| c.group_id == Some(node.id))
                    .filter_map(|c| step_index_of.get(&c.id).copied())
                    .min();
                if let Some(idx) = min_child {
                    step_index_of.insert(node.id, idx);
                }
            }
        }
        for &edge in &visible_edges {
            let s_from = edge
                .from_node
                .and_then(|(id, _)| step_index_of.get(&id).copied());
            let s_to = edge
                .to_node
                .and_then(|(id, _)| step_index_of.get(&id).copied());
            let idx = match (s_from, s_to) {
                (Some(a), Some(b)) => a.max(b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => 0,
            };
            if let Some(group) = groups.get_mut(idx) {
                group.edges.push(edge.id);
            }
        }
        (StepSource::ReadingOrder, groups)
    }

    /// Return a detached page showing only steps `0..=step_index`.
    pub fn at_step(&self, step_index: usize, rtl: bool) -> DiagramPage {
        let (_, steps) = self.presentation_steps(rtl);
        let mut copy = self.clone();
        if steps.is_empty() || step_index + 1 >= steps.len() {
            return copy;
        }
        let mut future_nodes: HashSet<u64> = steps[step_index + 1..]
            .iter()
            .flat_map(|g| g.nodes.iter().copied())
            .collect();
        // Hide ornaments whose parent shape is still in a future step.
        for node in &self.nodes {
            if is_graphic_ornament(node) && node.group_id.is_some_and(|p| future_nodes.contains(&p))
            {
                future_nodes.insert(node.id);
            }
        }
        let future_edges: HashSet<u64> = steps[step_index + 1..]
            .iter()
            .flat_map(|g| g.edges.iter().copied())
            .collect();
        copy.nodes.retain(|n| !future_nodes.contains(&n.id));
        copy.edges.retain(|e| {
            !future_edges.contains(&e.id)
                && e.from_node
                    .is_none_or(|(id, _)| !future_nodes.contains(&id))
                && e.to_node.is_none_or(|(id, _)| !future_nodes.contains(&id))
        });
        copy
    }
}

fn first_line(text: &str) -> String {
    text.lines()
        .next()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(80)
        .collect()
}

impl DiagramSession {
    /// Read the explicit step number (`step` attribute or `stepN` tag) of a shape or connector.
    pub fn cell_step(&self, page: usize, cell: Cell) -> Option<u32> {
        let p = self.pages.get(page)?;
        let data = match cell {
            Cell::Shape(id) => p.nodes.iter().find(|n| n.id == id)?.data.as_deref(),
            Cell::Line(id) => p.edges.iter().find(|e| e.id == id)?.data.as_deref(),
        };
        step_from_data(data)
    }

    /// Assign or clear an explicit step number (`step="N"` and `tags="... stepN"`) on one or more
    /// shapes/connectors as a single undoable step.
    pub fn set_cells_step(
        &mut self,
        page: usize,
        cells: &[Cell],
        step: Option<u32>,
    ) -> Result<bool> {
        ensure!(!self.locked(), "locked diagram");
        if let Some(n) = step {
            ensure!((1..=9999).contains(&n), "invalid step number");
        }
        let p = self.pages.get(page).context("page")?;
        let mut ids = Vec::with_capacity(cells.len());
        for &cell in cells {
            let id = match cell {
                Cell::Shape(id) => {
                    let n = p
                        .nodes
                        .iter()
                        .find(|n| n.id == id)
                        .context("no such shape")?;
                    if n.locked || !p.layers[n.layer].editable() {
                        continue;
                    }
                    id
                }
                Cell::Line(id) => {
                    let e = p
                        .edges
                        .iter()
                        .find(|e| e.id == id)
                        .context("no such connector")?;
                    if e.locked || !p.layers[e.layer].editable() {
                        continue;
                    }
                    id
                }
            };
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            return Ok(false);
        }
        let mut trial = self.clone();
        let mut any_changed = false;
        for id in ids {
            let mut d = trial.cell_data(page, id).unwrap_or_default();
            let before = d.clone();
            update_step_entries(&mut d.entries, step);
            if d != before {
                if any_changed {
                    trial.set_data(
                        page,
                        DataChange {
                            cell: Some((id, d)),
                            ..Default::default()
                        },
                    )?;
                    trial.join_undo();
                } else {
                    trial.set_data(
                        page,
                        DataChange {
                            cell: Some((id, d)),
                            ..Default::default()
                        },
                    )?;
                    any_changed = true;
                }
            }
        }
        if any_changed {
            *self = trial;
        }
        Ok(any_changed)
    }

    /// Number shapes `1..=N` in diagram reading order (respecting RTL for Arabic diagrams).
    /// When `only` is empty, numbers all visible editable leaf shapes on `page`.
    pub fn assign_reading_steps(&mut self, page: usize, only: &[u64], rtl: bool) -> Result<usize> {
        ensure!(!self.locked(), "locked diagram");
        let p = self.pages.get(page).context("page")?;
        let hidden = p.hidden();
        let filter_set: HashSet<u64> = only.iter().copied().collect();
        let container_ids: HashSet<u64> = p.nodes.iter().filter_map(|n| n.group_id).collect();
        let mut targets: Vec<&DiagramNode> = p
            .nodes
            .iter()
            .filter(|n| {
                !hidden.contains(&n.id)
                    && !n.locked
                    && p.layers[n.layer].editable()
                    && !is_graphic_ornament(n)
                    && !is_legend_node(n)
                    && (if filter_set.is_empty() {
                        !n.layout_container() || !container_ids.contains(&n.id)
                    } else {
                        filter_set.contains(&n.id)
                    })
            })
            .collect();
        sort_nodes_reading_order(&mut targets, rtl);
        let ordered_ids: Vec<u64> = targets.into_iter().map(|n| n.id).collect();
        if ordered_ids.is_empty() {
            return Ok(0);
        }
        let mut trial = self.clone();
        let mut changes = 0usize;
        for (i, id) in ordered_ids.iter().copied().enumerate() {
            let num = (i + 1) as u32;
            if trial.set_cells_step(page, &[Cell::Shape(id)], Some(num))? {
                if changes > 0 {
                    trial.join_undo();
                }
                changes += 1;
            }
        }
        if changes > 0 {
            *self = trial;
        }
        Ok(ordered_ids.len())
    }

    /// Enable or disable draw.io `flowAnimation=1` on one or more connectors as one undo step.
    pub fn set_flow_animation(
        &mut self,
        page: usize,
        edges: &[u64],
        enabled: bool,
    ) -> Result<bool> {
        ensure!(!self.locked(), "locked diagram");
        let p = self.pages.get(page).context("page")?;
        let targets: HashSet<u64> = edges.iter().copied().collect();
        if targets.is_empty() {
            return Ok(false);
        }
        let will_change = p.edges.iter().any(|e| {
            targets.contains(&e.id)
                && !e.locked
                && p.layers[e.layer].editable()
                && (e.flow_animation().is_some() != enabled)
        });
        if !will_change {
            return Ok(false);
        }
        let mut trial = self.without_history();
        for edge in &mut trial.pages[page].edges {
            if !targets.contains(&edge.id)
                || edge.locked
                || !trial.pages[page].layers[edge.layer].editable()
            {
                continue;
            }
            let mut extra = edge.extra.as_deref().unwrap_or_default().to_owned();
            set_style(&mut extra, "flowAnimation", enabled.then_some("1"));
            edge.extra = (!extra.trim_matches(';').is_empty()).then(|| extra.into());
        }
        crate::write::write_drawio(&trial)?;
        self.checkpoint();
        self.pages[page] = trial.pages.remove(page);
        Ok(true)
    }
}
