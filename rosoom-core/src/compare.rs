// SPDX-License-Identifier: MPL-2.0
//! Non-destructive multi-page diagram version comparison (Story #122).
//!
//! Compares the active [`DiagramSession`] against a baseline [`DiagramSession`]
//! loaded from another `.drawio` or `.vsdx` file on disk without mutating either
//! session or file. Detects Added, Removed, Moved/Resized, and Text/Style-Changed
//! shapes, connectors, and pages, producing canvas overlay geometry and BiDi-safe
//! English/Arabic summaries for keyboard and screen-reader navigation.

use crate::{
    Box2,
    edit::{DiagramEdge, DiagramNode, DiagramPage, DiagramSession, Port},
    import::sanitize_inline,
};
use std::collections::{HashMap, HashSet};

const GEOM_EPS: f32 = 0.5;
const ANGLE_EPS: f32 = 0.5;

/// High-level change category surfaced in the canvas overlay and change list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Removed,
    MovedResized,
    Modified,
}

impl ChangeKind {
    pub fn code(self) -> i32 {
        match self {
            Self::Added => 0,
            Self::Removed => 1,
            Self::MovedResized => 2,
            Self::Modified => 3,
        }
    }

    pub fn badge_en(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Removed => "Removed",
            Self::MovedResized => "Moved / resized",
            Self::Modified => "Text / style",
        }
    }

    pub fn badge_ar(self) -> &'static str {
        match self {
            Self::Added => "مضاف",
            Self::Removed => "محذوف",
            Self::MovedResized => "نقل / حجم",
            Self::Modified => "نص / نمط",
        }
    }
}

/// Element class affected by a [`DiagramChange`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangedTarget {
    Shape,
    Connector,
    Page,
}

/// Single navigable difference between the active diagram and a baseline diagram.
#[derive(Clone, Debug, PartialEq)]
pub struct DiagramChange {
    pub kind: ChangeKind,
    pub target: ChangedTarget,
    /// Page index in the active (`current`) session to jump to when selected.
    pub page_index: usize,
    pub page_name: String,
    /// Active node ID when `target == Shape` and the shape exists in `current`.
    pub node_id: Option<u64>,
    /// Active edge ID when `target == Connector` and the connector exists in `current`.
    pub edge_id: Option<u64>,
    /// Highlight bounding box on `page_index` (ghost bounds in baseline coordinates when `Removed`).
    pub bounds: Box2,
    /// Previous bounding box when a shape moved or resized (`MovedResized` / `Modified`).
    pub old_bounds: Option<Box2>,
    /// Resolved polyline points when `target == Connector` (for connector overlay / bounding focus).
    pub points: Vec<(f32, f32)>,
    pub title_en: String,
    pub title_ar: String,
    pub summary_en: String,
    pub summary_ar: String,
}

impl DiagramChange {
    pub fn summary(&self, rtl: bool) -> &str {
        if rtl {
            &self.summary_ar
        } else {
            &self.summary_en
        }
    }

    /// Full screen-reader announcement including 1-based item index, page name, and exact change details.
    pub fn announcement(&self, index: usize, total: usize, rtl: bool) -> String {
        let pos = index + 1;
        let page = bidi(&self.page_name);
        if rtl {
            format!("{pos} من {total}، صفحة {page}: {}", self.summary_ar)
        } else {
            format!("{pos} of {total}, page {page}: {}", self.summary_en)
        }
    }
}

/// Complete comparison report across all pages of two diagram versions.
#[derive(Clone, Debug)]
pub struct ComparisonReport {
    pub other_name: String,
    pub changes: Vec<DiagramChange>,
    pub added: usize,
    pub removed: usize,
    pub moved_resized: usize,
    pub modified: usize,
}

impl ComparisonReport {
    pub fn is_identical(&self) -> bool {
        self.changes.is_empty()
    }

    /// Concise bilingual header summarizing total counts against `other_name`.
    pub fn header(&self, rtl: bool) -> String {
        let other = bidi(&self.other_name);
        if self.changes.is_empty() {
            return if rtl {
                format!("لا توجد فروق مقارنةً بـ «{other}»")
            } else {
                format!("No differences compared with “{other}”")
            };
        }
        let total = self.changes.len();
        if rtl {
            format!(
                "{total} فرق مقارنةً بـ «{other}» (+{}، −{}، ⇄{}، ✎{})",
                self.added, self.removed, self.moved_resized, self.modified
            )
        } else {
            format!(
                "{total} differences vs “{other}” (+{}, −{}, ⇄{}, ✎{})",
                self.added, self.removed, self.moved_resized, self.modified
            )
        }
    }
}

/// Compare `current` (the active session) against `baseline` (the version on disk)
/// without mutating either session.
pub fn compare_sessions(
    current: &DiagramSession,
    baseline: &DiagramSession,
    other_name: &str,
) -> ComparisonReport {
    let cur_pages = current.pages();
    let base_pages = baseline.pages();
    let (matched_pages, unmatched_cur_pages, unmatched_base_pages) =
        match_pages(cur_pages, base_pages);

    let mut changes = Vec::new();

    for (c_pidx, b_pidx) in matched_pages {
        compare_page_pair(current, c_pidx, baseline, b_pidx, &mut changes);
    }

    // Newly added pages in `current`: report page addition and each item on that page
    // so keyboard/click can jump directly to every new shape and connector.
    for c_pidx in unmatched_cur_pages {
        let cp = &cur_pages[c_pidx];
        let pname = bidi(&cp.name);
        changes.push(DiagramChange {
            kind: ChangeKind::Added,
            target: ChangedTarget::Page,
            page_index: c_pidx,
            page_name: cp.name.clone(),
            node_id: None,
            edge_id: None,
            bounds: Box2::new(0.0, 0.0, cp.width, cp.height),
            old_bounds: None,
            points: Vec::new(),
            title_en: format!("Page “{pname}”"),
            title_ar: format!("صفحة «{pname}»"),
            summary_en: format!(
                "Added page “{pname}” ({} shapes, {} connectors)",
                cp.nodes.len(),
                cp.edges.len()
            ),
            summary_ar: format!(
                "أُضيفت الصفحة «{pname}» ({} شكل، {} موصل)",
                cp.nodes.len(),
                cp.edges.len()
            ),
        });
        for node in &cp.nodes {
            if node.is_mute() {
                continue;
            }
            changes.push(added_node_change(c_pidx, &cp.name, node));
        }
        for edge in &cp.edges {
            let pts = current
                .resolve_edge_points(c_pidx, edge.id)
                .unwrap_or_default();
            changes.push(added_edge_change(c_pidx, &cp.name, cp, edge, pts));
        }
    }

    // Removed pages that only existed in `baseline`: anchor to nearest valid active page index.
    let fallback_page = cur_pages.len().saturating_sub(1);
    let fallback_name = cur_pages
        .get(fallback_page)
        .map(|p| p.name.clone())
        .unwrap_or_default();
    for b_pidx in unmatched_base_pages {
        let bp = &base_pages[b_pidx];
        let pname = bidi(&bp.name);
        changes.push(DiagramChange {
            kind: ChangeKind::Removed,
            target: ChangedTarget::Page,
            page_index: fallback_page,
            page_name: fallback_name.clone(),
            node_id: None,
            edge_id: None,
            bounds: Box2::new(0.0, 0.0, 0.0, 0.0),
            old_bounds: None,
            points: Vec::new(),
            title_en: format!("Page “{pname}”"),
            title_ar: format!("صفحة «{pname}»"),
            summary_en: format!(
                "Removed page “{pname}” ({} shapes, {} connectors)",
                bp.nodes.len(),
                bp.edges.len()
            ),
            summary_ar: format!(
                "حُذفت الصفحة «{pname}» ({} شكل، {} موصل)",
                bp.nodes.len(),
                bp.edges.len()
            ),
        });
    }

    let mut added = 0usize;
    let mut removed = 0usize;
    let mut moved_resized = 0usize;
    let mut modified = 0usize;
    for c in &changes {
        match c.kind {
            ChangeKind::Added => added += 1,
            ChangeKind::Removed => removed += 1,
            ChangeKind::MovedResized => moved_resized += 1,
            ChangeKind::Modified => modified += 1,
        }
    }

    ComparisonReport {
        other_name: sanitize_inline(other_name, 128),
        changes,
        added,
        removed,
        moved_resized,
        modified,
    }
}

fn match_pages(
    cur: &[DiagramPage],
    base: &[DiagramPage],
) -> (Vec<(usize, usize)>, Vec<usize>, Vec<usize>) {
    let mut cur_used = vec![false; cur.len()];
    let mut base_used = vec![false; base.len()];
    let mut pairs = Vec::new();

    // Pass 1: Match by preserved diagram_id when unique and non-empty.
    for (ci, cp) in cur.iter().enumerate() {
        let Some(cid) = cp.origin.diagram_id().filter(|s| !s.is_empty()) else {
            continue;
        };
        if let Some((bi, _)) = base
            .iter()
            .enumerate()
            .find(|(bi, bp)| !base_used[*bi] && bp.origin.diagram_id() == Some(cid))
        {
            cur_used[ci] = true;
            base_used[bi] = true;
            pairs.push((ci, bi));
        }
    }

    // Pass 2: Match by exact case-insensitive trimmed page name.
    for (ci, cp) in cur.iter().enumerate() {
        if cur_used[ci] {
            continue;
        }
        let cname = cp.name.trim();
        if cname.is_empty() {
            continue;
        }
        if let Some((bi, _)) = base
            .iter()
            .enumerate()
            .find(|(bi, bp)| !base_used[*bi] && bp.name.trim().eq_ignore_ascii_case(cname))
        {
            cur_used[ci] = true;
            base_used[bi] = true;
            pairs.push((ci, bi));
        }
    }

    // Pass 3: Single-page diagrams always compare page 0 against page 0 even if renamed.
    if cur.len() == 1 && base.len() == 1 && !cur_used[0] && !base_used[0] {
        cur_used[0] = true;
        base_used[0] = true;
        pairs.push((0, 0));
    } else if cur.len() == base.len() {
        // Equal page counts: pair remaining same-index pages when they share at least one cell ID or label.
        for i in 0..cur.len() {
            if !cur_used[i] && !base_used[i] && pages_look_related(&cur[i], &base[i]) {
                cur_used[i] = true;
                base_used[i] = true;
                pairs.push((i, i));
            }
        }
    }

    pairs.sort_by_key(|&(ci, _)| ci);
    let unmatched_cur = (0..cur.len()).filter(|&i| !cur_used[i]).collect();
    let unmatched_base = (0..base.len()).filter(|&i| !base_used[i]).collect();
    (pairs, unmatched_cur, unmatched_base)
}

fn pages_look_related(a: &DiagramPage, b: &DiagramPage) -> bool {
    let (a_nids, _) = a.origin.source_ids();
    let (b_nids, _) = b.origin.source_ids();
    if !a_nids.is_empty() && !b_nids.is_empty() {
        let b_set: HashSet<&str> = b_nids.values().map(String::as_str).collect();
        if a_nids.values().any(|id| b_set.contains(id.as_str())) {
            return true;
        }
    }
    let b_labels: HashSet<&str> = b
        .nodes
        .iter()
        .map(|n| n.label.trim())
        .filter(|s| !s.is_empty())
        .collect();
    a.nodes
        .iter()
        .map(|n| n.label.trim())
        .filter(|s| !s.is_empty())
        .any(|l| b_labels.contains(l))
}

fn compare_page_pair(
    current: &DiagramSession,
    c_pidx: usize,
    baseline: &DiagramSession,
    b_pidx: usize,
    changes: &mut Vec<DiagramChange>,
) {
    let cp = &current.pages()[c_pidx];
    let bp = &baseline.pages()[b_pidx];
    let (cur_node_src, cur_edge_src) = cp.origin.source_ids();
    let (base_node_src, base_edge_src) = bp.origin.source_ids();

    // Filter out invisible grouping wrappers without labels so only user-visible shapes are diffed.
    let c_nodes: Vec<&DiagramNode> = cp.nodes.iter().filter(|n| !n.is_mute()).collect();
    let b_nodes: Vec<&DiagramNode> = bp.nodes.iter().filter(|n| !n.is_mute()).collect();

    let mut c_used = vec![false; c_nodes.len()];
    let mut b_used = vec![false; b_nodes.len()];
    let mut node_pairs: Vec<(usize, usize)> = Vec::new();

    // Node Pass 1: Exact preserved source cell ID.
    if !cur_node_src.is_empty() && !base_node_src.is_empty() {
        let mut base_by_src: HashMap<&str, usize> = HashMap::new();
        for (bi, bn) in b_nodes.iter().enumerate() {
            if let Some(sid) = base_node_src.get(&bn.id) {
                base_by_src.entry(sid.as_str()).or_insert(bi);
            }
        }
        for (ci, cn) in c_nodes.iter().enumerate() {
            if let Some(sid) = cur_node_src.get(&cn.id)
                && let Some(&bi) = base_by_src.get(sid.as_str())
                && !b_used[bi]
            {
                c_used[ci] = true;
                b_used[bi] = true;
                node_pairs.push((ci, bi));
            }
        }
    }

    // Node Pass 2: Same non-empty label + same NodeKind (nearest center).
    for (ci, cn) in c_nodes.iter().enumerate() {
        if c_used[ci] {
            continue;
        }
        let lbl = cn.label.trim();
        if lbl.is_empty() {
            continue;
        }
        let cc = cn.bounds.center();
        let best = b_nodes
            .iter()
            .enumerate()
            .filter(|(bi, bn)| !b_used[*bi] && bn.kind == cn.kind && bn.label.trim() == lbl)
            .min_by(|(_, a), (_, b)| {
                let da = dist(cc, a.bounds.center());
                let db = dist(cc, b.bounds.center());
                da.total_cmp(&db)
            });
        if let Some((bi, _)) = best {
            c_used[ci] = true;
            b_used[bi] = true;
            node_pairs.push((ci, bi));
        }
    }

    // Node Pass 3: Identical bounds (within 2 px) — catches pure relabel / restyle without source IDs.
    for (ci, cn) in c_nodes.iter().enumerate() {
        if c_used[ci] {
            continue;
        }
        if let Some((bi, _)) = b_nodes.iter().enumerate().find(|(bi, bn)| {
            !b_used[*bi]
                && (cn.bounds.x - bn.bounds.x).abs() <= 2.0
                && (cn.bounds.y - bn.bounds.y).abs() <= 2.0
                && (cn.bounds.w - bn.bounds.w).abs() <= 2.0
                && (cn.bounds.h - bn.bounds.h).abs() <= 2.0
        }) {
            c_used[ci] = true;
            b_used[bi] = true;
            node_pairs.push((ci, bi));
        }
    }

    // Node Pass 4: Unique non-empty label across remaining unmatched shapes on the page.
    for (ci, cn) in c_nodes.iter().enumerate() {
        if c_used[ci] {
            continue;
        }
        let lbl = cn.label.trim();
        if lbl.is_empty() {
            continue;
        }
        let cur_matches = c_nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| !c_used[*i] && n.label.trim() == lbl)
            .count();
        if cur_matches != 1 {
            continue;
        }
        let mut base_iter = b_nodes
            .iter()
            .enumerate()
            .filter(|(bi, bn)| !b_used[*bi] && bn.label.trim() == lbl);
        if let Some((bi, _)) = base_iter.next()
            && base_iter.next().is_none()
        {
            c_used[ci] = true;
            b_used[bi] = true;
            node_pairs.push((ci, bi));
        }
    }

    node_pairs.sort_by_key(|&(ci, _)| ci);

    let mut cur_to_base_node: HashMap<u64, u64> = HashMap::new();
    for &(ci, bi) in &node_pairs {
        cur_to_base_node.insert(c_nodes[ci].id, b_nodes[bi].id);
        if let Some(change) = diff_node_pair(c_pidx, &cp.name, c_nodes[ci], b_nodes[bi]) {
            changes.push(change);
        }
    }
    for (ci, cn) in c_nodes.iter().enumerate() {
        if !c_used[ci] {
            changes.push(added_node_change(c_pidx, &cp.name, cn));
        }
    }
    for (bi, bn) in b_nodes.iter().enumerate() {
        if !b_used[bi] {
            changes.push(removed_node_change(c_pidx, &cp.name, bn));
        }
    }

    // Connector matching across `cp.edges` and `bp.edges`.
    let mut ce_used = vec![false; cp.edges.len()];
    let mut be_used = vec![false; bp.edges.len()];
    let mut edge_pairs: Vec<(usize, usize)> = Vec::new();

    // Edge Pass 1: Preserved source XML cell ID.
    if !cur_edge_src.is_empty() && !base_edge_src.is_empty() {
        let mut base_by_src: HashMap<&str, usize> = HashMap::new();
        for (bi, be) in bp.edges.iter().enumerate() {
            if let Some(sid) = base_edge_src.get(&be.id) {
                base_by_src.entry(sid.as_str()).or_insert(bi);
            }
        }
        for (ci, ce) in cp.edges.iter().enumerate() {
            if let Some(sid) = cur_edge_src.get(&ce.id)
                && let Some(&bi) = base_by_src.get(sid.as_str())
                && !be_used[bi]
            {
                ce_used[ci] = true;
                be_used[bi] = true;
                edge_pairs.push((ci, bi));
            }
        }
    }

    let mapped_ends = |e: &DiagramEdge| -> (Option<u64>, Option<u64>) {
        (
            e.from_node
                .and_then(|(id, _)| cur_to_base_node.get(&id).copied()),
            e.to_node
                .and_then(|(id, _)| cur_to_base_node.get(&id).copied()),
        )
    };

    // Edge Pass 2: Same mapped endpoints + same label.
    for (ci, ce) in cp.edges.iter().enumerate() {
        if ce_used[ci] {
            continue;
        }
        let (mf, mt) = mapped_ends(ce);
        if mf.is_none() && mt.is_none() {
            continue;
        }
        if let Some((bi, _)) = bp.edges.iter().enumerate().find(|(bi, be)| {
            !be_used[*bi]
                && be.from_node.map(|(id, _)| id) == mf
                && be.to_node.map(|(id, _)| id) == mt
                && be.label.trim() == ce.label.trim()
        }) {
            ce_used[ci] = true;
            be_used[bi] = true;
            edge_pairs.push((ci, bi));
        }
    }

    // Edge Pass 3: Same mapped endpoints (any label) or detachedconnector with same non-empty label.
    for (ci, ce) in cp.edges.iter().enumerate() {
        if ce_used[ci] {
            continue;
        }
        let (mf, mt) = mapped_ends(ce);
        if (mf.is_some() || mt.is_some())
            && let Some((bi, _)) = bp.edges.iter().enumerate().find(|(bi, be)| {
                !be_used[*bi]
                    && be.from_node.map(|(id, _)| id) == mf
                    && be.to_node.map(|(id, _)| id) == mt
            })
        {
            ce_used[ci] = true;
            be_used[bi] = true;
            edge_pairs.push((ci, bi));
            continue;
        }
        let lbl = ce.label.trim();
        if !lbl.is_empty()
            && ce.from_node.is_none()
            && ce.to_node.is_none()
            && let Some((bi, _)) = bp.edges.iter().enumerate().find(|(bi, be)| {
                !be_used[*bi]
                    && be.from_node.is_none()
                    && be.to_node.is_none()
                    && be.label.trim() == lbl
            })
        {
            ce_used[ci] = true;
            be_used[bi] = true;
            edge_pairs.push((ci, bi));
        }
    }

    edge_pairs.sort_by_key(|&(ci, _)| ci);
    for (ci, bi) in edge_pairs {
        let ce = &cp.edges[ci];
        let be = &bp.edges[bi];
        let c_pts = current
            .resolve_edge_points(c_pidx, ce.id)
            .unwrap_or_default();
        if let Some(change) = diff_edge_pair(c_pidx, &cp.name, cp, ce, be, &cur_to_base_node, c_pts)
        {
            changes.push(change);
        }
    }
    for (ci, ce) in cp.edges.iter().enumerate() {
        if !ce_used[ci] {
            let pts = current
                .resolve_edge_points(c_pidx, ce.id)
                .unwrap_or_default();
            changes.push(added_edge_change(c_pidx, &cp.name, cp, ce, pts));
        }
    }
    for (bi, be) in bp.edges.iter().enumerate() {
        if !be_used[bi] {
            let pts = baseline
                .resolve_edge_points(b_pidx, be.id)
                .unwrap_or_default();
            changes.push(removed_edge_change(c_pidx, &cp.name, bp, be, pts));
        }
    }
}

fn diff_node_pair(
    page_index: usize,
    page_name: &str,
    cur: &DiagramNode,
    base: &DiagramNode,
) -> Option<DiagramChange> {
    let dx = cur.bounds.x - base.bounds.x;
    let dy = cur.bounds.y - base.bounds.y;
    let dw = cur.bounds.w - base.bounds.w;
    let dh = cur.bounds.h - base.bounds.h;
    let moved = dx.abs() > GEOM_EPS || dy.abs() > GEOM_EPS;
    let resized = dw.abs() > GEOM_EPS || dh.abs() > GEOM_EPS;
    let rotated = angle_delta(cur.rotation_deg, base.rotation_deg) > ANGLE_EPS;

    let text_changed = cur.label.trim() != base.label.trim();
    let kind_changed = cur.kind != base.kind || shape_style_key(cur) != shape_style_key(base);
    let color_changed = cur.fill != base.fill
        || cur.stroke != base.stroke
        || (cur.stroke_width - base.stroke_width).abs() > 0.1
        || (!cur.plain_ink() && !base.plain_ink() && cur.text_color != base.text_color);
    let font_changed = (cur.font_size - base.font_size).abs() > 0.25;

    let geom_changed = moved || resized || rotated;
    let content_changed = text_changed || kind_changed || color_changed || font_changed;
    if !geom_changed && !content_changed {
        return None;
    }

    let kind = if content_changed {
        ChangeKind::Modified
    } else {
        ChangeKind::MovedResized
    };

    let (name_en, name_ar) = node_display_name(cur);
    let mut parts_en = Vec::new();
    let mut parts_ar = Vec::new();

    if text_changed {
        let old_t = short_text(&base.label);
        let new_t = short_text(&cur.label);
        parts_en.push(format!("text “{old_t}” → “{new_t}”"));
        parts_ar.push(format!("النص «{old_t}» ← «{new_t}»"));
    }
    if kind_changed {
        parts_en.push("shape changed".to_string());
        parts_ar.push("تغيّر نوع الشكل".to_string());
    }
    if color_changed || font_changed {
        parts_en.push("style changed".to_string());
        parts_ar.push("تغيّر النمط".to_string());
    }
    if moved {
        parts_en.push(format!("moved ({:+.0}, {:+.0})", dx, dy));
        parts_ar.push(format!("نُقل ({:+.0}، {:+.0})", dx, dy));
    }
    if resized {
        parts_en.push(format!(
            "resized {:.0}×{:.0} → {:.0}×{:.0}",
            base.bounds.w, base.bounds.h, cur.bounds.w, cur.bounds.h
        ));
        parts_ar.push(format!(
            "الحجم {:.0}×{:.0} ← {:.0}×{:.0}",
            base.bounds.w, base.bounds.h, cur.bounds.w, cur.bounds.h
        ));
    }
    if rotated {
        parts_en.push(format!("rotated to {:.0}°", cur.rotation_deg));
        parts_ar.push(format!("استدار إلى {:.0}°", cur.rotation_deg));
    }

    let detail_en = parts_en.join(", ");
    let detail_ar = parts_ar.join("، ");
    Some(DiagramChange {
        kind,
        target: ChangedTarget::Shape,
        page_index,
        page_name: page_name.to_string(),
        node_id: Some(cur.id),
        edge_id: None,
        bounds: cur.seen_bounds(),
        old_bounds: (moved || resized || rotated).then(|| base.seen_bounds()),
        points: Vec::new(),
        title_en: name_en.clone(),
        title_ar: name_ar.clone(),
        summary_en: format!("{name_en}: {detail_en}"),
        summary_ar: format!("{name_ar}: {detail_ar}"),
    })
}

#[allow(clippy::too_many_arguments)]
fn diff_edge_pair(
    page_index: usize,
    page_name: &str,
    cur_page: &DiagramPage,
    cur: &DiagramEdge,
    base: &DiagramEdge,
    cur_to_base_node: &HashMap<u64, u64>,
    points: Vec<(f32, f32)>,
) -> Option<DiagramChange> {
    let text_changed = cur.label.trim() != base.label.trim();
    let style_changed = cur.stroke.color != base.stroke.color
        || (cur.stroke.width - base.stroke.width).abs() > 0.1
        || cur.stroke.dash != base.stroke.dash
        || cur.stroke.start_arrow != base.stroke.start_arrow
        || cur.stroke.end_arrow != base.stroke.end_arrow
        || (cur.stroke.start_arrow && cur.stroke.start_kind != base.stroke.start_kind)
        || (cur.stroke.end_arrow && cur.stroke.end_kind != base.stroke.end_kind)
        || cur.orthogonal != base.orthogonal
        || cur.curved != base.curved;

    let end_changed = !terminal_matches(
        cur.from_node,
        cur.from_point,
        base.from_node,
        base.from_point,
        cur_to_base_node,
    ) || !terminal_matches(
        cur.to_node,
        cur.to_point,
        base.to_node,
        base.to_point,
        cur_to_base_node,
    );
    let bends_changed =
        (!cur.auto_route || !base.auto_route) && waypoints_differ(&cur.waypoints, &base.waypoints);
    let route_moved = end_changed || bends_changed;

    if !text_changed && !style_changed && !route_moved {
        return None;
    }

    let kind = if text_changed || style_changed {
        ChangeKind::Modified
    } else {
        ChangeKind::MovedResized
    };

    let (name_en, name_ar) = edge_display_name(cur_page, cur);
    let mut parts_en = Vec::new();
    let mut parts_ar = Vec::new();
    if text_changed {
        let old_t = short_text(&base.label);
        let new_t = short_text(&cur.label);
        parts_en.push(format!("label “{old_t}” → “{new_t}”"));
        parts_ar.push(format!("التسمية «{old_t}» ← «{new_t}»"));
    }
    if style_changed {
        parts_en.push("line style changed".to_string());
        parts_ar.push("تغيّر نمط الخط".to_string());
    }
    if route_moved {
        parts_en.push("endpoints or route moved".to_string());
        parts_ar.push("تغيّر مسار الموصل أو طرفاه".to_string());
    }

    let bounds = polyline_bounds(&points);
    Some(DiagramChange {
        kind,
        target: ChangedTarget::Connector,
        page_index,
        page_name: page_name.to_string(),
        node_id: None,
        edge_id: Some(cur.id),
        bounds,
        old_bounds: None,
        points,
        title_en: name_en.clone(),
        title_ar: name_ar.clone(),
        summary_en: format!("{name_en}: {}", parts_en.join(", ")),
        summary_ar: format!("{name_ar}: {}", parts_ar.join("، ")),
    })
}

fn added_node_change(page_index: usize, page_name: &str, node: &DiagramNode) -> DiagramChange {
    let (name_en, name_ar) = node_display_name(node);
    DiagramChange {
        kind: ChangeKind::Added,
        target: ChangedTarget::Shape,
        page_index,
        page_name: page_name.to_string(),
        node_id: Some(node.id),
        edge_id: None,
        bounds: node.seen_bounds(),
        old_bounds: None,
        points: Vec::new(),
        title_en: name_en.clone(),
        title_ar: name_ar.clone(),
        summary_en: format!("Added {name_en}"),
        summary_ar: format!("أُضيف {name_ar}"),
    }
}

fn removed_node_change(page_index: usize, page_name: &str, node: &DiagramNode) -> DiagramChange {
    let (name_en, name_ar) = node_display_name(node);
    DiagramChange {
        kind: ChangeKind::Removed,
        target: ChangedTarget::Shape,
        page_index,
        page_name: page_name.to_string(),
        node_id: None,
        edge_id: None,
        bounds: node.seen_bounds(),
        old_bounds: None,
        points: Vec::new(),
        title_en: name_en.clone(),
        title_ar: name_ar.clone(),
        summary_en: format!("Removed {name_en}"),
        summary_ar: format!("حُذف {name_ar}"),
    }
}

fn added_edge_change(
    page_index: usize,
    page_name: &str,
    page: &DiagramPage,
    edge: &DiagramEdge,
    points: Vec<(f32, f32)>,
) -> DiagramChange {
    let (name_en, name_ar) = edge_display_name(page, edge);
    let bounds = polyline_bounds(&points);
    DiagramChange {
        kind: ChangeKind::Added,
        target: ChangedTarget::Connector,
        page_index,
        page_name: page_name.to_string(),
        node_id: None,
        edge_id: Some(edge.id),
        bounds,
        old_bounds: None,
        points,
        title_en: name_en.clone(),
        title_ar: name_ar.clone(),
        summary_en: format!("Added {name_en}"),
        summary_ar: format!("أُضيف {name_ar}"),
    }
}

fn removed_edge_change(
    page_index: usize,
    page_name: &str,
    base_page: &DiagramPage,
    edge: &DiagramEdge,
    points: Vec<(f32, f32)>,
) -> DiagramChange {
    let (name_en, name_ar) = edge_display_name(base_page, edge);
    let bounds = polyline_bounds(&points);
    DiagramChange {
        kind: ChangeKind::Removed,
        target: ChangedTarget::Connector,
        page_index,
        page_name: page_name.to_string(),
        node_id: None,
        edge_id: None,
        bounds,
        old_bounds: None,
        points,
        title_en: name_en.clone(),
        title_ar: name_ar.clone(),
        summary_en: format!("Removed {name_en}"),
        summary_ar: format!("حُذف {name_ar}"),
    }
}

fn terminal_matches(
    cur_node: Option<(u64, Port)>,
    cur_pt: Option<(f32, f32)>,
    base_node: Option<(u64, Port)>,
    base_pt: Option<(f32, f32)>,
    cur_to_base: &HashMap<u64, u64>,
) -> bool {
    match (cur_node, base_node) {
        (Some((cid, cp)), Some((bid, bp))) => {
            cur_to_base.get(&cid) == Some(&bid) && ports_close(cp, bp)
        }
        (None, None) => match (cur_pt, base_pt) {
            (Some(a), Some(b)) => (a.0 - b.0).abs() <= GEOM_EPS && (a.1 - b.1).abs() <= GEOM_EPS,
            (None, None) => true,
            _ => false,
        },
        _ => false,
    }
}

fn ports_close(a: Port, b: Port) -> bool {
    if a == b {
        return true;
    }
    let (ax, ay) = a.drawio_ratio();
    let (bx, by) = b.drawio_ratio();
    (ax - bx).abs() <= 0.02 && (ay - by).abs() <= 0.02
}

fn waypoints_differ(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
    if a.len() != b.len() {
        return true;
    }
    a.iter()
        .zip(b.iter())
        .any(|(p, q)| (p.0 - q.0).abs() > GEOM_EPS || (p.1 - q.1).abs() > GEOM_EPS)
}

fn shape_style_key(n: &DiagramNode) -> &str {
    if let Some(cs) = n.cloud_style.as_deref() {
        crate::shapes::key(cs)
    } else if !n.source_style.is_empty() {
        crate::shapes::key(&n.source_style)
    } else {
        n.kind.preset_name()
    }
}

fn node_display_name(node: &DiagramNode) -> (String, String) {
    let kind_en = if node.frame.is_some() {
        "frame"
    } else {
        "shape"
    };
    let kind_ar = if node.frame.is_some() {
        "إطار"
    } else {
        "شكل"
    };
    let lbl = short_text(&node.label);
    if lbl.is_empty() {
        (format!("unnamed {kind_en}"), format!("{kind_ar} بلا تسمية"))
    } else {
        (format!("{kind_en} “{lbl}”"), format!("{kind_ar} «{lbl}»"))
    }
}

fn edge_display_name(page: &DiagramPage, edge: &DiagramEdge) -> (String, String) {
    let lbl = short_text(&edge.label);
    if !lbl.is_empty() {
        return (format!("connector “{lbl}”"), format!("موصل «{lbl}»"));
    }
    let end_name = |t: Option<(u64, Port)>| -> Option<String> {
        let (id, _) = t?;
        let n = page.nodes.iter().find(|n| n.id == id)?;
        let s = short_text(&n.label);
        (!s.is_empty()).then_some(s)
    };
    match (end_name(edge.from_node), end_name(edge.to_node)) {
        (Some(a), Some(b)) => (format!("connector {a} → {b}"), format!("موصل {a} ← {b}")),
        _ => ("connector".to_string(), "موصل".to_string()),
    }
}

fn short_text(raw: &str) -> String {
    let first_line = raw.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let clean = sanitize_inline(first_line, 48);
    if clean.is_empty() {
        String::new()
    } else {
        bidi(&clean)
    }
}

fn bidi(s: &str) -> String {
    format!("\u{2068}{s}\u{2069}")
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn angle_delta(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

pub(crate) fn polyline_bounds(pts: &[(f32, f32)]) -> Box2 {
    if pts.is_empty() {
        return Box2::new(0.0, 0.0, 12.0, 12.0);
    }
    let mut x0 = f32::INFINITY;
    let mut y0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut y1 = f32::NEG_INFINITY;
    for &(x, y) in pts {
        if x.is_finite() && y.is_finite() {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    if !x0.is_finite() {
        return Box2::new(0.0, 0.0, 12.0, 12.0);
    }
    let pad = 6.0;
    Box2::new(
        x0 - pad,
        y0 - pad,
        (x1 - x0 + pad * 2.0).max(12.0),
        (y1 - y0 + pad * 2.0).max(12.0),
    )
}
