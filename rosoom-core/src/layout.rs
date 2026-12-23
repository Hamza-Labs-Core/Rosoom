// SPDX-License-Identifier: MPL-2.0
//! Stable layered placement. The input order breaks ties and cycles.
use crate::{
    Box2, Color,
    edit::{DiagramPage, Port},
};
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    TopDown,
    LeftToRight,
    RightToLeft,
    Tree,
    Organization,
}
impl Layout {
    pub fn for_language(language: &str) -> Self {
        if language
            .split(['-', '_'])
            .next()
            .is_some_and(|v| v.eq_ignore_ascii_case("ar"))
        {
            Self::RightToLeft
        } else {
            Self::LeftToRight
        }
    }
    pub fn ports(self) -> (Port, Port) {
        match self {
            Self::RightToLeft => (Port::West, Port::East),
            Self::LeftToRight => (Port::East, Port::West),
            _ => (Port::South, Port::North),
        }
    }
}
#[derive(Clone, Copy)]
pub enum Theme {
    Cyan,
    Indigo,
    Emerald,
}
pub struct Palette {
    pub fill: Color,
    pub border: Color,
    pub text: Color,
}
impl Theme {
    pub fn palette(self, dark: bool) -> Palette {
        let border = match (self, dark) {
            (Self::Cyan, _) => [6, 182, 212, 255],
            (Self::Indigo, true) => [137, 158, 255, 255],
            (Self::Indigo, false) => [89, 116, 221, 255],
            (Self::Emerald, true) => [53, 211, 162, 255],
            (Self::Emerald, false) => [5, 150, 105, 255],
        };
        Palette {
            border,
            fill: if dark { [29, 33, 40, 255] } else { [255; 4] },
            text: if dark {
                [244, 247, 252, 255]
            } else {
                [16, 28, 49, 255]
            },
        }
    }
}
pub fn initial_bounds(key: &str, x: f32, y: f32) -> Box2 {
    let (w, h) = match key {
        "rhombus" => (124., 108.),
        "umlActor" => (48., 96.),
        "table" | "swimlane" => (320., 192.),
        "star" | "mxgraph.basic.star" | "mxgraph.bpmn.event" | "mxgraph.bpmn.gateway2" => {
            (76., 76.)
        }
        _ => (168., 76.),
    };
    Box2::new(x, y, w, h)
}
pub(crate) fn arrange(
    page: &DiagramPage,
    layout: Layout,
    selection: &[u64],
    flow: &mut HashMap<u64, (usize, usize)>,
) -> Vec<Box2> {
    let horizontal = matches!(layout, Layout::LeftToRight | Layout::RightToLeft);
    let n = page.nodes.len();
    let ids: HashMap<_, _> = page
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id, i))
        .collect();
    // Only top-level vertices occupy layout slots. Route through the owning
    // table even when a connector is attached directly to a field.
    let roots: Vec<_> = (0..n)
        .map(|mut i| {
            while let Some(parent) = page.nodes[i].group_id.and_then(|id| ids.get(&id)) {
                i = *parent;
            }
            i
        })
        .collect();
    // A locked child pins the whole container.
    let selected: std::collections::HashSet<_> = selection.iter().copied().collect();
    let mut pinned = vec![false; n];
    for (i, node) in page.nodes.iter().enumerate() {
        pinned[roots[i]] |= node.locked
            || !page.layers[node.layer].editable()
            || (!selected.is_empty() && !selected.contains(&page.nodes[roots[i]].id));
    }
    let movable = (0..n).filter(|&i| roots[i] == i && !pinned[i]);
    if movable.clone().count() < 2 {
        return page.nodes.iter().map(|node| node.bounds).collect();
    }
    let restore_children = |mut boxes: Vec<Box2>| {
        // Keep the selection in its current part of the diagram.
        if !selected.is_empty() {
            let origin = |b: Box2| (b.x, b.y);
            let minimum = |(x, y): (f32, f32), (a, b): (f32, f32)| (x.min(a), y.min(b));
            let old = movable
                .clone()
                .map(|i| origin(page.nodes[i].bounds))
                .reduce(minimum)
                .unwrap();
            let new = movable
                .clone()
                .map(|i| origin(boxes[i]))
                .reduce(minimum)
                .unwrap();
            for i in movable.clone() {
                boxes[i].x += old.0 - new.0;
                boxes[i].y += old.1 - new.1;
            }
        }
        for (i, &root) in roots.iter().enumerate() {
            if pinned[root] {
                boxes[i] = page.nodes[i].bounds;
            } else if root != i {
                let mut b = page.nodes[i].bounds;
                b.x += boxes[root].x - page.nodes[root].bounds.x;
                b.y += boxes[root].y - page.nodes[root].bounds.y;
                boxes[i] = b;
            }
        }
        boxes
    };
    // Allow enough shaft on labelled vertical links for an inline caption.
    let rank_gap = if !horizontal && page.edges.iter().any(|e| !e.label.trim().is_empty()) {
        112.
    } else {
        72.
    };
    let mut next = vec![vec![]; n];
    let mut degree = vec![0usize; n];
    for edge in &page.edges {
        if let (Some((a, _)), Some((b, _))) = (edge.from_node, edge.to_node)
            && let (Some(&i), Some(&j)) = (ids.get(&a), ids.get(&b))
            && page.layers[edge.layer].editable()
            && !pinned[roots[i]]
            && !pinned[roots[j]]
            && roots[i] != roots[j]
        {
            next[roots[i]].push(roots[j]);
            degree[roots[j]] += 1;
        }
    }
    let mut queue: VecDeque<_> = (0..n)
        .filter(|&i| !pinned[i] && roots[i] == i && degree[i] == 0)
        .collect();
    let mut seen = vec![false; n];
    let mut depth = vec![0usize; n];
    let mut rows: Vec<Vec<usize>> = vec![];
    for seed in std::iter::once(n).chain(0..n) {
        if seed < n && !pinned[seed] && roots[seed] == seed && queue.is_empty() && !seen[seed] {
            queue.push_back(seed)
        }
        while let Some(i) = queue.pop_front() {
            if seen[i] {
                continue;
            }
            seen[i] = true;
            if rows.len() <= depth[i] {
                rows.resize_with(depth[i] + 1, Vec::new)
            }
            rows[depth[i]].push(i);
            for &j in &next[i] {
                if seen[j] {
                    continue;
                }
                degree[j] -= 1;
                depth[j] = depth[j].max(depth[i] + 1);
                if degree[j] == 0 {
                    queue.push_back(j)
                }
            }
        }
    }
    let mut boxes: Vec<_> = page.nodes.iter().map(|node| node.bounds).collect();
    let cross = |b: Box2| if horizontal { b.h } else { b.w };
    let along = |b: Box2| if horizontal { b.w } else { b.h };
    let gap = match layout {
        Layout::Organization => 48.,
        Layout::Tree => 24.,
        _ => 32.,
    };
    // Very wide ranks and deep chains need more than one strip. Keep
    // breadth-first order and wrap on whole cells so siblings never overlap.
    let finish = |mut positions: Vec<Box2>| {
        let mut order = rows.iter().flatten().copied();
        let limit = crate::edit::MAX_COORD - 40.;
        if order.clone().any(|i| {
            let b = positions[i];
            b.x + b.w > limit || b.y + b.h > limit
        }) {
            let (w, h) = order.clone().fold((0f32, 0f32), |(w, h), i| {
                (w.max(positions[i].w), h.max(positions[i].h))
            });
            let count = order.clone().count();
            let cols = ((count as f32 * (h + gap) / (w + gap)).sqrt().ceil() as usize)
                .max(count.div_ceil((((limit - 40. + gap) / (h + gap)) as usize).max(1)))
                .min((((limit - 40. + gap) / (w + gap)) as usize).max(1));
            for (idx, i) in order.by_ref().enumerate() {
                let col = if layout == Layout::RightToLeft {
                    cols - 1 - idx % cols
                } else {
                    idx % cols
                };
                positions[i].x = 40. + col as f32 * (w + gap);
                positions[i].y = 40. + (idx / cols) as f32 * (h + gap);
            }
        }
        restore_children(positions)
    };
    // Keep parallel branches in one rank. Alternate the direction of each
    // band so a turn never has to cross the width of the page.
    let rank_count = rows.len();
    let cell_w = rows
        .iter()
        .flatten()
        .map(|&i| boxes[i].w)
        .fold(0., f32::max)
        + 72.;
    let cell_h = rows
        .iter()
        .flatten()
        .map(|&i| boxes[i].h)
        .fold(0., f32::max)
        + 88.;
    let aspect = (page.width / page.height).clamp(0.8, 2.);
    let cols = if horizontal && rank_count >= 5 {
        ((rank_count as f32 * aspect * cell_h / cell_w)
            .sqrt()
            .round() as usize)
            .clamp(3, rank_count)
    } else {
        rank_count
    };
    for (rank, row) in rows.iter().enumerate() {
        for &i in row {
            flow.insert(page.nodes[i].id, (rank, rank / cols));
        }
    }
    if cols < rank_count {
        let mut y = 48.;
        for (band, chunk) in rows.chunks(cols).enumerate() {
            let reverse = (layout == Layout::RightToLeft) != (band % 2 == 1);
            let heights: Vec<f32> = chunk
                .iter()
                .map(|r| r.iter().map(|&i| boxes[i].h + gap).sum::<f32>() - gap)
                .collect();
            let height = heights.iter().copied().fold(0., f32::max);
            for (j, (rank, h)) in chunk.iter().zip(heights).enumerate() {
                let col = if reverse { cols - 1 - j } else { j };
                let mut top = y + (height - h) / 2.;
                for &i in rank {
                    let b = &mut boxes[i];
                    b.x = 48. + cell_w * col as f32 + (cell_w - 72. - b.w) / 2.;
                    b.y = top;
                    top += b.h + gap;
                }
            }
            y += height + 88.;
        }
        return finish(boxes);
    }
    if matches!(layout, Layout::Tree | Layout::Organization) {
        // Pick one forward parent for each shared child. Back edges stay
        // connected but cannot create recursion or consume a subtree twice.
        let mut attached = vec![false; n];
        for &i in rows.iter().flatten() {
            next[i].retain(|&j| depth[j] > depth[i] && !std::mem::replace(&mut attached[j], true));
        }
        let mut spans: Vec<_> = boxes.iter().map(|b| b.w).collect();
        let mut children = vec![0.; n];
        for &i in rows.iter().rev().flatten() {
            children[i] = next[i].iter().map(|&j| spans[j] + gap).sum::<f32>() - gap;
            spans[i] = spans[i].max(children[i]);
        }
        let mut left = vec![40.; n];
        let mut cursor = 84.;
        let mut y = 40.;
        for row in &rows {
            let mut height = 0f32;
            for &i in row {
                if !attached[i] {
                    left[i] = cursor;
                    cursor += spans[i] + gap;
                }
                let center = left[i] + spans[i] / 2.;
                boxes[i].x = center - boxes[i].w / 2.;
                boxes[i].y = y;
                height = height.max(boxes[i].h);
                let mut x = center - children[i] / 2.;
                for &j in &next[i] {
                    left[j] = x;
                    x += spans[j] + gap;
                }
            }
            y += height + rank_gap;
        }
        return finish(boxes);
    }
    let widths: Vec<f32> = rows
        .iter()
        .map(|row| row.iter().map(|&i| cross(boxes[i]) + gap).sum::<f32>() - gap)
        .collect();
    let widest = widths.iter().copied().fold(0., f32::max);
    let mut distance = 40.;
    for (row, width) in rows.iter().zip(widths) {
        let size = row.iter().map(|&i| along(boxes[i])).fold(0., f32::max);
        let mut cursor = (if horizontal { 40. } else { 84. }) + (widest - width) / 2.;
        for &i in row {
            let b = &mut boxes[i];
            let pos = distance + (size - along(*b)) / 2.;
            (b.x, b.y) = if horizontal {
                (pos, cursor)
            } else {
                (cursor, pos)
            };
            cursor += cross(*b) + gap;
        }
        distance += size + rank_gap;
    }
    if layout == Layout::RightToLeft {
        for b in &mut boxes {
            b.x = distance - 32. - b.x - b.w;
        }
    }
    finish(boxes)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{DiagramSession, NodeKind};
    #[test]
    fn tree_centers_parent_over_children() {
        let mut s = DiagramSession::new_blank(800., 600.).unwrap();
        let mut ids = vec![];
        for _ in 0..5 {
            ids.push(
                s.add_node(0, NodeKind::Rectangle, initial_bounds("", 0., 0.), "")
                    .unwrap(),
            );
        }
        for (a, b) in [(0, 1), (0, 2), (1, 3), (1, 4)] {
            s.add_edge(0, (ids[a], Port::South), (ids[b], Port::North), true, "")
                .unwrap();
        }
        s.auto_layout(0, Layout::Tree).unwrap();
        let nodes = &s.pages()[0].nodes;
        let x = |i: usize| nodes[i].bounds.center().0;
        assert_eq!(x(1), (x(3) + x(4)) / 2.);
        assert!(x(2) > x(4));
    }
    #[test]
    fn review_branches_and_return_clear_other_boxes() {
        for data in [
            include_bytes!("../../docs/Contract_approval.drawio").as_slice(),
            include_bytes!("../../docs/اعتماد_العقود.drawio").as_slice(),
        ] {
            for layout in [
                Layout::LeftToRight,
                Layout::RightToLeft,
                Layout::TopDown,
                Layout::Tree,
                Layout::Organization,
            ] {
                let mut doc = DiagramSession::from_drawio(data).unwrap();
                doc.auto_layout(0, layout).unwrap();
                let page = &doc.pages()[0];
                for edge in &page.edges {
                    let path = crate::edit::compute_edge_points(page, edge);
                    for node in &page.nodes {
                        if [edge.from_node, edge.to_node]
                            .iter()
                            .flatten()
                            .any(|(id, _)| *id == node.id)
                        {
                            continue;
                        }
                        let b = node.bounds;
                        for seg in path.windows(2) {
                            let (x, y) = seg[0];
                            let (dx, dy) = (seg[1].0 - x, seg[1].1 - y);
                            let steps = dx.hypot(dy).ceil().max(1.) as usize;
                            for k in 0..=steps {
                                let t = k as f32 / steps as f32;
                                let (x, y) = (x + dx * t, y + dy * t);
                                let distance = (b.x - x)
                                    .max(x - b.x - b.w)
                                    .max(0.)
                                    .hypot((b.y - y).max(y - b.y - b.h).max(0.));
                                assert!(
                                    distance >= 8. + edge.stroke.width / 2.,
                                    "{layout:?} edge {} near {} at {x},{y}",
                                    edge.id,
                                    node.label
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn long_flows_turn_at_the_end_of_each_band() {
        for count in [5, 9, 25] {
            for layout in [Layout::LeftToRight, Layout::RightToLeft] {
                let mut s = DiagramSession::new_blank(1000., 700.).unwrap();
                let ids: Vec<_> = (0..count)
                    .map(|_| {
                        s.add_node(0, NodeKind::Rectangle, initial_bounds("", 0., 0.), "Step")
                            .unwrap()
                    })
                    .collect();
                for pair in ids.windows(2) {
                    s.insert_edge(
                        0,
                        0,
                        (pair[0], Port::East),
                        (pair[1], Port::West),
                        (false, true),
                        "",
                    )
                    .unwrap();
                }
                s.auto_layout(0, layout).unwrap();
                let page = &s.pages()[0];
                let mut turns = 0;
                for (pair, edge) in page.nodes.windows(2).zip(&page.edges) {
                    let (a, b) = (pair[0].bounds, pair[1].bounds);
                    if a.y != b.y {
                        assert!(b.y > a.y + a.h);
                        assert_eq!(a.x, b.x);
                        assert_eq!(edge.from_node.unwrap().1, Port::South);
                        turns += 1;
                    } else {
                        assert!((a.x - b.x).abs() > a.w);
                        assert_eq!(
                            a.x > b.x,
                            (layout == Layout::RightToLeft) != (turns % 2 == 1)
                        );
                    }
                }
                assert!(turns > 0);
            }
        }
    }
    #[test]
    fn cycle_and_undo() {
        let mut s = DiagramSession::new_blank(800., 600.).unwrap();
        let mut ids = vec![];
        for _ in 0..3 {
            ids.push(
                s.add_node(0, NodeKind::Rectangle, initial_bounds("", 0., 0.), "")
                    .unwrap(),
            );
        }
        for i in 0..3 {
            s.insert_edge(
                0,
                0,
                (ids[i], Port::East),
                (ids[(i + 1) % 3], Port::West),
                (false, true),
                "",
            )
            .unwrap();
        }
        let original = s.pages().to_vec();
        s.auto_layout(0, Layout::for_language("ar-EG")).unwrap();
        let nodes = &s.pages()[0].nodes;
        assert!(nodes[0].bounds.x > nodes[1].bounds.x + nodes[1].bounds.w);
        let edges = &s.pages()[0].edges;
        assert_eq!(edges[0].from_node, Some((ids[0], Port::West)));
        assert_eq!(edges[0].to_node, Some((ids[1], Port::East)));
        assert_eq!(edges[2].from_node, Some((ids[2], Port::North)));
        assert!(s.undo());
        assert_eq!(s.pages(), original);
    }
}
