// SPDX-License-Identifier: MPL-2.0
//! A directed tree of ordinary draw.io vertices. Vertical position records
//! sibling order, including after save. No private file metadata is required.
use super::*;

#[derive(Clone, Copy, Debug)]
pub enum Mind {
    Child,
    Sibling,
    Parent,
    First,
    Previous,
    Next,
    MoveUp,
    MoveDown,
    FoldBranch,
    Colour,
}

struct Tree {
    root: usize,
    at: usize,
    children: Vec<Vec<usize>>,
    parent: Vec<Option<(usize, usize)>>, // parent and incoming edge
    order: Vec<(usize, usize)>,
}

impl Tree {
    fn read(p: &DiagramPage, id: u64) -> Result<Self> {
        let ids: HashMap<_, _> = p.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let at = *ids.get(&id).context("missing idea")?;
        let mut children = vec![vec![]; ids.len()];
        let mut parent = vec![None; ids.len()];
        let mut invalid: HashSet<usize> = p
            .nodes
            .iter()
            .filter_map(|n| n.group_id.and_then(|id| ids.get(&id).copied()))
            .collect();
        for (i, e) in p.edges.iter().enumerate() {
            let a = e.from_node.and_then(|(x, _)| ids.get(&x).copied());
            let b = e.to_node.and_then(|(x, _)| ids.get(&x).copied());
            if let (Some(a), Some(b)) = (a, b) {
                children[a].push(b);
                if parent[b].replace((a, i)).is_some()
                    || e.locked
                    || !p.layers[e.layer].editable()
                    || e.group_id.is_some()
                {
                    invalid.insert(b);
                }
            } else {
                invalid.extend(a);
                invalid.extend(b);
            }
        }
        let mut root = at;
        for _ in 0..ids.len() {
            let Some((up, _)) = parent[root] else { break };
            root = up;
        }
        ensure!(parent[root].is_none(), "cycle");
        let mut stack = vec![(root, 0)];
        let mut order = vec![];
        while let Some((i, depth)) = stack.pop() {
            let n = &p.nodes[i];
            ensure!(
                depth <= 128
                    && !invalid.contains(&i)
                    && !n.locked
                    && p.layers[n.layer].editable()
                    && !n.group
                    && n.group_id.is_none()
                    && n.frame.is_none(),
                "not an editable tree"
            );
            let hidden = parent[i]
                .is_some_and(|(a, _)| p.nodes[a].state.hidden || p.nodes[a].state.folded());
            ensure!(
                hidden == n.state.hidden
                    && parent[i].is_none_or(|(_, e)| p.edges[e].state.hidden == hidden),
                "independently hidden cell"
            );
            order.push((i, depth));
            children[i].sort_by(|&a, &b| p.nodes[a].bounds.y.total_cmp(&p.nodes[b].bounds.y));
            stack.extend(children[i].iter().rev().map(|&c| (c, depth + 1)));
        }
        ensure!(!p.nodes[at].state.hidden, "hidden idea");
        Ok(Self {
            root,
            at,
            children,
            parent,
            order,
        })
    }

    fn layout(&self, p: &mut DiagramPage, rtl: bool) -> Result<()> {
        let mut spans = vec![0f32; p.nodes.len()];
        let mut widths = [0f32; 129];
        let mut top = vec![0f32; p.nodes.len()];
        let mut origin = (f32::MAX, f32::MAX);
        for &(i, d) in self.order.iter().rev() {
            let n = &p.nodes[i];
            origin.0 = origin.0.min(n.bounds.x);
            origin.1 = origin.1.min(n.bounds.y);
            widths[d] = widths[d].max(n.bounds.w + 68.);
            spans[i] = (n.bounds.h + 28.).max(if n.state.folded() {
                0.
            } else {
                self.children[i].iter().map(|&c| spans[c]).sum()
            });
        }
        let total = widths.iter().sum::<f32>() - 68.;
        let mut x = 0.;
        for w in &mut widths {
            let step = *w;
            *w = x;
            x += step;
        }
        top[self.root] = origin.1;
        let (out, input) = ports(rtl);
        for &(i, d) in &self.order {
            let hidden = self.parent[i]
                .is_some_and(|(a, _)| p.nodes[a].state.hidden || p.nodes[a].state.folded());
            if let Some((a, e)) = self.parent[i] {
                let edge = &mut p.edges[e];
                edge.state.hidden = hidden;
                edge.waypoints.clear();
                edge.local_waypoints = None;
                edge.from_fixing = Default::default();
                edge.to_fixing = Default::default();
                edge.auto_route = false;
                edge.from_node = Some((p.nodes[a].id, out));
                edge.to_node = Some((p.nodes[i].id, input));
            }
            let n = &mut p.nodes[i];
            n.state.hidden = hidden;
            let b = &mut n.bounds;
            b.x = origin.0
                + if rtl {
                    total - widths[d] - b.w
                } else {
                    widths[d]
                };
            b.y = top[i] + (spans[i] - 28. - b.h) / 2.;
            validate_box(*b)?;
            p.width = p.width.max(b.x + b.w + 40.);
            if !hidden {
                p.height = p.height.max(b.y + b.h + 40.);
            }
            let mut y = top[i];
            for &c in &self.children[i] {
                top[c] = y;
                y += spans[c];
            }
        }
        validate_size(p.width, p.height)?;
        Ok(())
    }
}

fn ports(rtl: bool) -> (Port, Port) {
    crate::layout::Layout::for_language(if rtl { "ar" } else { "en" }).ports()
}

impl DiagramSession {
    /// Export the entire connected tree in reading order, including hidden descendants.
    pub fn map_text(&self, page: usize, id: u64) -> Result<String> {
        let p = self.pages.get(page).context("missing page")?;
        let t = Tree::read(p, id)?;
        Ok(t.order
            .iter()
            .map(|&(i, d)| {
                format!(
                    "{}{}",
                    "\t".repeat(d),
                    p.nodes[i].label.replace(['\r', '\n'], " ")
                )
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }

    /// One-based level, immediate child count and collapsed state for assistive technology.
    pub fn idea_info(&self, page: usize, id: u64) -> Result<(usize, usize, bool)> {
        let p = self.pages.get(page).context("missing page")?;
        let t = Tree::read(p, id)?;
        let depth = t
            .order
            .iter()
            .find(|&&(i, _)| i == t.at)
            .context("missing idea")?
            .1;
        Ok((
            depth + 1,
            t.children[t.at].len(),
            p.nodes[t.at].state.folded(),
        ))
    }

    /// Insert one indented outline as a single undo step, below the page contents.
    pub fn import_map(&mut self, page: usize, layer: usize, text: &str, rtl: bool) -> Result<u64> {
        ensure!(text.len() <= MAX_SESSION_TEXT_BYTES, "outline too large");
        let mut rows = vec![];
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let label = line.trim();
            let prefix = &line[..line.len() - line.trim_start().len()];
            let spaces = prefix.bytes().filter(|&c| c == b' ').count();
            ensure!(
                spaces.is_multiple_of(2) && prefix.bytes().all(|c| c == b' ' || c == b'\t'),
                "invalid indentation"
            );
            let depth = prefix.len() - spaces / 2;
            ensure!(
                depth <= 128
                    && label.len() <= MAX_LABEL_BYTES
                    && rows.len() < MAX_CELLS_PER_PAGE / 2,
                "outline too large"
            );
            rows.push((depth, label));
        }
        ensure!(!rows.is_empty(), "empty outline");
        self.check_insert(page, layer, 2 * rows.len() - 1, text.len())?;
        let mut p = self.pages[page].clone();
        let mut next = self.next_id;
        let root = next;
        let mut path = vec![];
        let y = p
            .nodes
            .iter()
            .map(|n| n.bounds.y + n.bounds.h + 48.)
            .fold(48., f32::max);
        for (i, (depth, label)) in rows.into_iter().enumerate() {
            ensure!(
                depth <= path.len() && (depth == 0) == (i == 0),
                "expected one root and no skipped levels"
            );
            path.truncate(depth);
            let id = append(
                &mut p,
                &mut next,
                layer,
                path.last().copied(),
                label,
                rtl,
                Box2::new(48., y + i as f32, 180., 64.),
            );
            path.push(id);
        }
        Tree::read(&p, root)?.layout(&mut p, rtl)?;
        self.commit_map(page, p, next)?;
        Ok(root)
    }

    fn commit_map(&mut self, page: usize, p: DiagramPage, next: u64) -> Result<()> {
        ensure!(
            approx_pages_bytes(&self.pages) <= MAX_HISTORY_BYTES,
            "map exceeds undo budget"
        );
        self.checkpoint();
        self.pages[page] = p;
        self.pages[page].refit();
        self.next_id = next;
        Ok(())
    }

    /// Return the selected idea after navigation or an atomic branch edit.
    pub fn mind(&mut self, page: usize, id: u64, action: Mind, rtl: bool) -> Result<u64> {
        use Mind::*;
        let original = self.pages.get(page).context("missing page")?;
        let mut t = Tree::read(original, id)?;
        let i = t.at;
        let parent = t.parent[i].map(|v| v.0);
        let adjacent = |up: bool| -> Result<(usize, usize, usize)> {
            let a = parent.context("root has no siblings")?;
            let pos = t.children[a]
                .iter()
                .position(|&c| c == i)
                .context("missing idea")?;
            let other = pos
                .checked_add_signed(if up { -1 } else { 1 })
                .context("first idea")?;
            ensure!(other < t.children[a].len(), "last idea");
            Ok((a, pos, other))
        };
        match action {
            Parent => return Ok(original.nodes[parent.context("root")?].id),
            First => {
                ensure!(!original.nodes[i].state.folded(), "folded");
                return Ok(original.nodes[*t.children[i].first().context("leaf")?].id);
            }
            Previous | Next => {
                let (a, _, k) = adjacent(matches!(action, Previous))?;
                return Ok(original.nodes[t.children[a][k]].id);
            }
            _ => {}
        }
        let mut p = original.clone();
        let mut next = self.next_id;
        let mut selected = id;
        match action {
            Parent | First | Previous | Next => unreachable!(),
            MoveUp | MoveDown => {
                let (a, j, k) = adjacent(matches!(action, MoveUp))?;
                t.children[a].swap(j, k);
            }
            FoldBranch => {
                ensure!(!t.children[i].is_empty(), "leaf");
                let state = &mut p.nodes[i].state;
                state.fold = (!state.folded()).then_some(Fold {
                    folded: true,
                    other: None,
                });
            }
            Colour => {
                let colours = [
                    [0, 139, 166, 255],
                    [135, 86, 197, 255],
                    [202, 94, 34, 255],
                    [5, 150, 105, 255],
                ];
                let color = colours
                    .iter()
                    .position(|c| *c == p.nodes[i].stroke)
                    .map_or(colours[0], |k| colours[(k + 1) % colours.len()]);
                let mut stack = vec![i];
                while let Some(j) = stack.pop() {
                    p.nodes[j].stroke = color;
                    p.nodes[j].stroke_width = 2.;
                    if let Some((_, e)) = t.parent[j] {
                        p.edges[e].stroke.color = color;
                    }
                    stack.extend(t.children[j].iter().copied());
                }
                self.commit_map(page, p, next)?;
                return Ok(id);
            }
            Child | Sibling => {
                let sibling = matches!(action, Sibling);
                let a = if sibling { parent.context("root")? } else { i };
                let layer = p.nodes[a].layer;
                let label = if rtl { "فكرة" } else { "Idea" };
                self.check_insert(page, layer, 2, label.len())?;
                if p.nodes[a].state.folded() {
                    p.nodes[a].state.fold = None;
                    t.layout(&mut p, rtl)?;
                }
                let b = p.nodes[i].bounds;
                let from = p.nodes[a].id;
                let y = if sibling { b.y + 1. } else { MAX_COORD };
                selected = append(
                    &mut p,
                    &mut next,
                    layer,
                    Some(from),
                    label,
                    rtl,
                    Box2::new(b.x, y, 180., 64.),
                );
                t = Tree::read(&p, selected)?;
            }
        }
        t.layout(&mut p, rtl)?;
        self.commit_map(page, p, next)?;
        Ok(selected)
    }
}

fn append(
    p: &mut DiagramPage,
    next: &mut u64,
    layer: usize,
    parent: Option<u64>,
    label: &str,
    rtl: bool,
    b: Box2,
) -> u64 {
    let id = *next;
    *next += 1;
    let mut node = DiagramNode::fresh(id, NodeKind::Rectangle, b, label.into(), layer);
    node.radius = Some(12.);
    node.rtl = Some(rtl);
    p.ink_new(&mut node);
    p.nodes.push(node);
    if let Some(a) = parent {
        let (out, input) = ports(rtl);
        let mut e = p.draft(
            layer,
            Terminal::Node(a, out),
            Terminal::Node(id, input),
            RouteKind::Straight,
        );
        e.id = *next;
        *next += 1;
        e.auto_route = false;
        e.stroke.end_arrow = false;
        p.edges.push(e);
    }
    id
}
