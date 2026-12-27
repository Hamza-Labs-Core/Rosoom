// SPDX-License-Identifier: MPL-2.0
//! Even rows, equal sizes, flips, quarter turns, and which shape is in front.
//! Every command is one undo, and leaves locked and hidden shapes alone.
use super::*;

/// What is made equal between the first and the last shape of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spread {
    GapsAcross,
    GapsDown,
    CentresAcross,
    CentresDown,
}

/// Left, right, up and down are always the page's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// Left and right change places.
    FlipAcross,
    /// Top and bottom change places.
    FlipDown,
    TurnLeft,
    TurnRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Front,
    Forward,
    Backward,
    Back,
}

impl Motion {
    fn is_turn(self) -> bool {
        matches!(self, Self::TurnLeft | Self::TurnRight)
    }

    fn along(self, (x, y): (f32, f32)) -> (f32, f32) {
        match self {
            Self::FlipAcross => (-x, y),
            Self::FlipDown => (x, -y),
            Self::TurnLeft => (y, -x),
            Self::TurnRight => (-y, x),
        }
    }

    fn about(self, p: (f32, f32), c: (f32, f32)) -> (f32, f32) {
        let (x, y) = self.along((p.0 - c.0, p.1 - c.1));
        (c.0 + x, c.1 + y)
    }

    /// A fixed point of a shape whose own outline stays as it is.
    fn port(self, port: Port) -> Port {
        if matches!(port, Port::Center | Port::Floating) {
            return port;
        }
        let (x, y) = port.drawio_ratio();
        let (x, y) = match self {
            Self::FlipAcross => (1. - x, y),
            Self::FlipDown => (x, 1. - y),
            Self::TurnLeft => (y, 1. - x),
            Self::TurnRight => (1. - y, x),
        };
        Port::at(x, y)
    }
}

/// The same box with its sides changed over, around the same middle.
fn upended(b: Box2) -> Box2 {
    let (x, y) = b.center();
    Box2::new(x - b.h / 2., y - b.w / 2., b.h, b.w)
}

/// A shape that stands on its side: what is seen as its width is its height.
fn on_side(n: &DiagramNode) -> bool {
    !n.is_official_logo() && (45. ..135.).contains(&n.rotation_deg.rem_euclid(180.))
}

impl DiagramNode {
    /// Can the outline itself be mirrored? Logos and signs never are.
    fn flips(&self) -> bool {
        self.cloud_style.is_none()
            && self.kind != NodeKind::TextBox
            && crate::shapes::key(&self.source_style) != "text"
    }

    /// Move the outline itself. False when it stays as it is.
    fn stir(&mut self, motion: Motion) -> bool {
        if motion.is_turn() {
            if self.is_official_logo() {
                return false;
            }
            let by = if motion == Motion::TurnRight {
                90.
            } else {
                -90.
            };
            self.rotation_deg = (self.rotation_deg + by).rem_euclid(360.);
            return true;
        }
        if !self.flips() {
            return false;
        }
        let key = if motion == Motion::FlipAcross {
            "flipH"
        } else {
            "flipV"
        };
        // draw.io writes the second key too: fixed points go with the shape.
        let keys = |style: &str| {
            let on = style_value(style, key) != Some("1");
            [(key, on.then_some("1")), ("legacyAnchorPoints", Some("0"))]
        };
        if let Some(mut pic) = self.picture.as_deref().cloned() {
            for (key, value) in keys(&pic.style) {
                pic = pic.with_style(key, value);
            }
            self.picture = Some(std::sync::Arc::new(pic));
        } else {
            let mut style = if self.source_style.is_empty() {
                self.kind.drawio_style().to_owned()
            } else {
                self.source_style.to_string()
            };
            for (key, value) in keys(&style) {
                set_style(&mut style, key, value);
            }
            self.put_style(style);
        }
        self.lean();
        true
    }

    /// A turned shape leans the other way in a mirror.
    fn lean(&mut self) {
        self.rotation_deg = (-self.rotation_deg).rem_euclid(360.);
    }
}

impl DiagramPage {
    /// The shapes of a selection that may be changed, in its order. A shape
    /// inside another selected one goes with that one.
    fn loose(&self, ids: &[u64]) -> Vec<usize> {
        let hidden = self.hidden();
        let index: HashMap<_, _> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        let chosen: HashSet<_> = ids.iter().copied().collect();
        let mut seen = HashSet::new();
        ids.iter()
            .filter(|id| seen.insert(**id))
            .filter_map(|id| index.get(id).copied())
            .filter(|&i| {
                let n = &self.nodes[i];
                if n.locked || hidden.contains(&n.id) || !self.layers[n.layer].editable() {
                    return false;
                }
                let mut parent = n.group_id;
                for _ in 0..64 {
                    let Some(id) = parent else { break };
                    if chosen.contains(&id) {
                        return false;
                    }
                    parent = index.get(&id).and_then(|&i| self.nodes[i].group_id);
                }
                true
            })
            .collect()
    }

    /// How many of these shapes a command would work on: placing them,
    /// giving them one size, flipping and turning.
    pub fn arrangeable(&self, ids: &[u64]) -> [usize; 4] {
        let loose = self.loose(ids);
        let holders: HashSet<_> = self.nodes.iter().filter_map(|n| n.group_id).collect();
        let holds = |n: &DiagramNode| holders.contains(&n.id);
        let count =
            |f: &dyn Fn(&DiagramNode) -> bool| loose.iter().filter(|&&i| f(&self.nodes[i])).count();
        [
            loose.len(),
            count(&|n| !n.group),
            count(&|n| (n.frame.is_none() && !n.group && n.flips()) || holds(n)),
            count(&|n| !n.is_official_logo() || holds(n)),
        ]
    }

    /// Turn or mirror these shapes in place, with everything inside them.
    fn stirred(&self, ids: &[u64], motion: Motion) -> Result<Option<Self>> {
        let mut page = self.clone();
        let mut touched = Vec::new();
        for root in self.loose(ids) {
            let id = self.nodes[root].id;
            let inside = self.below(vec![id]);
            if inside.is_empty() && !self.nodes[root].group && self.nodes[root].frame.is_none() {
                if self.restyle(&mut page.nodes[root], |n| Ok(n.stir(motion)))? {
                    touched.push(id);
                }
                continue;
            }
            // The holder stays upright and what it holds goes around.
            let middle = self.nodes[root].bounds.center();
            // Shapes whose own points did not go with them.
            let mut still = HashSet::from([id]);
            if motion.is_turn() {
                let node = &mut page.nodes[root];
                node.bounds = upended(node.bounds);
                node.source_style = node.source_style.to_string().into();
                node.local_position = None;
                validate_box(node.bounds)?;
            } else if page.nodes[root].group {
                page.nodes[root].lean();
            }
            for n in page.nodes.iter_mut().filter(|n| inside.contains(&n.id)) {
                let (x, y) = motion.about(n.bounds.center(), middle);
                n.bounds.x = x - n.bounds.w / 2.;
                n.bounds.y = y - n.bounds.h / 2.;
                n.local_position = None;
                let holder = n.group || n.frame.is_some();
                if holder && motion.is_turn() {
                    n.bounds = upended(n.bounds);
                    n.source_style = n.source_style.to_string().into();
                } else if n.group {
                    n.lean();
                }
                if holder || !self.restyle(n, |n| Ok(n.stir(motion)))? {
                    still.insert(n.id);
                }
                validate_box(n.bounds)?;
            }
            // A holder or an upright sign has no flip in its style. Move
            // its custom points in the same coordinates as its terminals.
            for node in page.nodes.iter_mut().filter(|n| still.contains(&n.id)) {
                if let Some(ports) =
                    style_value(&node.source_style, "points").and_then(super::connect::custom_ports)
                {
                    let points: Vec<_> = ports
                        .into_iter()
                        .map(|p| motion.port(p).drawio_ratio())
                        .collect();
                    let mut style = node.source_style.to_string();
                    set_style(&mut style, "points", Some(&serde_json::to_string(&points)?));
                    ensure!(style.len() <= 4096, "style limit");
                    node.put_style(style);
                }
            }
            for e in &mut page.edges {
                for (id, port) in [&mut e.from_node, &mut e.to_node].into_iter().flatten() {
                    if still.contains(id) {
                        *port = motion.port(*port);
                    }
                }
                let within = |t: Option<(u64, Port)>| {
                    t.is_none_or(|(id, _)| id == self.nodes[root].id || inside.contains(&id))
                };
                let own = e.group_id.is_some_and(|g| g == id || inside.contains(&g));
                let joined = e.from_node.is_some() && e.to_node.is_some();
                if !within(e.from_node) || !within(e.to_node) || !(own || joined) {
                    continue;
                }
                let points = e
                    .waypoints
                    .iter_mut()
                    .chain(&mut e.from_point)
                    .chain(&mut e.to_point);
                for p in points {
                    *p = motion.about(*p, middle);
                }
                for place in
                    std::iter::once(&mut e.place).chain(e.labels.iter_mut().map(|l| &mut l.place))
                {
                    place.offset = motion.along(place.offset);
                    if !motion.is_turn() {
                        place.away = -place.away;
                    }
                }
                if motion.is_turn() {
                    e.elbow_vertical = e.elbow_vertical.map(|v| !v);
                }
                e.local_from = None;
                e.local_to = None;
                e.local_waypoints = None;
            }
            touched.push(id);
            touched.extend(inside);
        }
        if touched.is_empty() {
            return Ok(None);
        }
        // Offsets are page-space vectors, even when the attachment itself
        // is carried by flipH / legacyAnchorPoints on the shape.
        let moved: HashSet<_> = touched.iter().copied().collect();
        for edge in &mut page.edges {
            for (end, fix) in [
                (edge.from_node, &mut edge.from_fixing),
                (edge.to_node, &mut edge.to_fixing),
            ] {
                if (fix.dx != 0. || fix.dy != 0.) && end.is_some_and(|(id, _)| moved.contains(&id))
                {
                    (fix.dx, fix.dy) = motion.along((fix.dx, fix.dy));
                }
            }
        }
        page.settle(&touched);
        Ok(Some(page))
    }

    /// The new z-order as the ids of all shapes, or None when nothing moves.
    fn ordered(&self, ids: &[u64], order: Order) -> Result<Option<Vec<u64>>> {
        // Parents before what they hold, as in a saved file.
        let sorted = self.parent_first()?;
        let chosen: HashSet<u64> = self
            .loose(ids)
            .into_iter()
            .map(|i| self.nodes[i].id)
            .collect();
        let down = matches!(order, Order::Back | Order::Backward);
        let mut result: Vec<u64> = sorted.iter().map(|n| n.id).collect();
        let mut done = HashSet::new();
        let mut changed = false;
        for parent in sorted.iter().filter(|n| chosen.contains(&n.id)) {
            let level = (parent.group_id, parent.layer);
            if !done.insert(level) {
                continue;
            }
            let mut row: Vec<&DiagramNode> = sorted
                .iter()
                .filter(|n| (n.group_id, n.layer) == level)
                .copied()
                .collect();
            let old: Vec<u64> = row.iter().map(|n| n.id).collect();
            if down {
                row.reverse();
            }
            if matches!(order, Order::Front | Order::Back) {
                row.sort_by_key(|n| chosen.contains(&n.id));
            } else {
                for i in (0..row.len()).rev() {
                    if !chosen.contains(&row[i].id) {
                        continue;
                    }
                    // Over the next shape that it touches, so that the step
                    // can be seen, or over the next one if there is none.
                    let b = row[i].seen_bounds();
                    let meets = |n: &DiagramNode| {
                        let o = n.seen_bounds();
                        b.x < o.x + o.w && o.x < b.x + b.w && b.y < o.y + o.h && o.y < b.y + b.h
                    };
                    let end = (i + 1..row.len())
                        .find(|&j| chosen.contains(&row[j].id))
                        .unwrap_or(row.len());
                    let next = (i + 1..end).find(|&j| meets(row[j]));
                    if let Some(j) = next.or((i + 1 < end).then_some(i + 1)) {
                        row[i..=j].rotate_left(1);
                    }
                }
            }
            if down {
                row.reverse();
            }
            let new: Vec<u64> = row.iter().map(|n| n.id).collect();
            if new == old {
                continue;
            }
            changed = true;
            // Each shape takes what it holds along, and the other shapes of
            // the page keep their places.
            let roots: HashMap<u64, u64> = new
                .iter()
                .flat_map(|&id| {
                    let mut all = self.below(vec![id]);
                    all.insert(id);
                    all.into_iter().map(move |n| (n, id))
                })
                .collect();
            let mut blocks: HashMap<u64, Vec<u64>> = HashMap::new();
            for id in &result {
                if let Some(root) = roots.get(id) {
                    blocks.entry(*root).or_default().push(*id);
                }
            }
            let mut moved = new
                .iter()
                .flat_map(|id| blocks.remove(id).unwrap_or_default());
            for id in &mut result {
                if roots.contains_key(id)
                    && let Some(next) = moved.next()
                {
                    *id = next;
                }
            }
        }
        Ok(changed.then_some(result))
    }
}

impl DiagramSession {
    fn sheet(&self, page: usize) -> Result<&DiagramPage> {
        self.pages.get(page).context("page index out of bounds")
    }

    /// Space the shapes of a row or a column evenly. The two at its ends stay.
    /// False when nothing moves.
    pub fn spread_nodes(&mut self, page_idx: usize, ids: &[u64], how: Spread) -> Result<bool> {
        let page = self.sheet(page_idx)?;
        let across = matches!(how, Spread::GapsAcross | Spread::CentresAcross);
        let centres = matches!(how, Spread::CentresAcross | Spread::CentresDown);
        let mut row: Vec<(usize, f64, f64)> = page
            .loose(ids)
            .into_iter()
            .map(|i| {
                let b = page.nodes[i].seen_bounds();
                let (at, size) = if across { (b.x, b.w) } else { (b.y, b.h) };
                (i, f64::from(at), f64::from(size))
            })
            .collect();
        if row.len() < 3 {
            return Ok(false);
        }
        let key = |r: &(usize, f64, f64)| if centres { r.1 + r.2 / 2. } else { r.1 };
        row.sort_by(|a, b| key(a).total_cmp(&key(b)));
        let steps = (row.len() - 1) as f64;
        let (first, last) = (row[0], row[row.len() - 1]);
        let step = if centres {
            (key(&last) - key(&first)) / steps
        } else {
            let sizes: f64 = row.iter().map(|r| r.2).sum();
            (last.1 + last.2 - first.1 - sizes) / steps
        };
        let mut proposed = Vec::new();
        let mut at = first.1 + first.2 + step;
        for (k, &(i, old, size)) in row.iter().enumerate().take(row.len() - 1).skip(1) {
            let new = if centres {
                key(&first) + step * k as f64 - size / 2.
            } else {
                at
            };
            at += size + step;
            if (new - old).abs() < 0.001 {
                continue;
            }
            let mut b = page.nodes[i].bounds;
            if across {
                b.x += (new - old) as f32;
            } else {
                b.y += (new - old) as f32;
            }
            validate_box(b)?;
            proposed.push((i, b));
        }
        if proposed.is_empty() {
            return Ok(false);
        }
        let mut next = page.translated(&proposed)?;
        let moved: Vec<_> = proposed.iter().map(|(i, _)| next.nodes[*i].id).collect();
        next.raise(&moved);
        self.checkpoint();
        self.pages[page_idx] = next;
        Ok(true)
    }

    /// Give shapes the width, the height or both of the first one, as they are
    /// seen. The top left corner stays, and so do locked proportions.
    pub fn match_size(
        &mut self,
        page_idx: usize,
        ids: &[u64],
        (width, height): (bool, bool),
    ) -> Result<bool> {
        let page = self.sheet(page_idx)?;
        let mut targets = page.loose(ids);
        targets.retain(|&i| !page.nodes[i].group);
        let Some((&first, rest)) = targets.split_first() else {
            return Ok(false);
        };
        let sides = |n: &DiagramNode| {
            if on_side(n) {
                (n.bounds.h, n.bounds.w)
            } else {
                (n.bounds.w, n.bounds.h)
            }
        };
        let want = sides(&page.nodes[first]);
        let mut proposed = Vec::new();
        for &i in rest {
            let n = &page.nodes[i];
            let old = sides(n);
            let mut new = (
                if width { want.0 } else { old.0 },
                if height { want.1 } else { old.1 },
            );
            if n.keeps_ratio() || n.is_official_logo() {
                let scale = match (width, height) {
                    (true, false) => new.0 / old.0,
                    (false, true) => new.1 / old.1,
                    _ => (new.0 / old.0).min(new.1 / old.1),
                };
                new = (old.0 * scale, old.1 * scale);
            }
            if (new.0 - old.0).abs() < 0.001 && (new.1 - old.1).abs() < 0.001 {
                continue;
            }
            let mut b = n.bounds;
            (b.w, b.h) = if on_side(n) { (new.1, new.0) } else { new };
            let (was, mut now) = (n.seen_bounds(), n.clone());
            now.bounds = b;
            let is = now.seen_bounds();
            if n.rotation_deg != 0. {
                b.x += was.x - is.x;
                b.y += was.y - is.y;
            }
            validate_box(b)?;
            proposed.push((i, b));
        }
        if proposed.is_empty() {
            return Ok(false);
        }
        let mut next = page.translated(&proposed)?;
        let mut changed = Vec::new();
        for (i, b) in proposed {
            let node = &mut next.nodes[i];
            // The outline is made for one size.
            node.source_style = node.source_style.to_string().into();
            node.bounds = b;
            changed.push(node.id);
        }
        next.settle(&changed);
        next.raise(&changed);
        self.checkpoint();
        self.pages[page_idx] = next;
        Ok(true)
    }

    /// Flip shapes, or turn them by 90 degrees, each around its own middle.
    /// A group and a container take along what they hold.
    pub fn stir_nodes(&mut self, page_idx: usize, ids: &[u64], motion: Motion) -> Result<bool> {
        let Some(next) = self.sheet(page_idx)?.stirred(ids, motion)? else {
            return Ok(false);
        };
        self.checkpoint();
        self.pages[page_idx] = next;
        Ok(true)
    }

    /// Bring shapes to the front or the back, or one step nearer to it.
    pub fn order_nodes(&mut self, page_idx: usize, ids: &[u64], order: Order) -> Result<bool> {
        // The order of rows and cells in the file is their place in the table.
        if self.sheet(page_idx)?.has_part(ids) {
            return Ok(false);
        }
        let Some(new) = self.sheet(page_idx)?.ordered(ids, order)? else {
            return Ok(false);
        };
        let place: HashMap<u64, usize> = new.into_iter().enumerate().map(|(i, n)| (n, i)).collect();
        self.checkpoint();
        self.pages[page_idx].nodes.sort_by_key(|n| place[&n.id]);
        Ok(true)
    }
}
