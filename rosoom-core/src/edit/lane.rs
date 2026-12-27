// SPDX-License-Identifier: MPL-2.0
//! Pools and their lanes. The pool keeps its lanes side by side without a gap:
//! adding, removing, moving or resizing one places the others, and the shapes
//! in a lane go with it.
//!
//! A shape can also lie right in the pool, not in a lane. draw.io stacks every
//! one of them like a lane, at the full width of the pool. Those that it has laid
//! out so keep their place among the lanes here. One that only lies on a lane is
//! not stretched: it goes along with that lane.
use super::*;

/// How a swimlane places what is in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Lanes {
    /// Not a swimlane.
    #[default]
    None,
    /// Shapes lie in it where they are put.
    Open,
    /// It places what is in it, one below the other or side by side.
    Stack { down: bool },
}

impl Lanes {
    pub(crate) fn of(raw: &str, shape: &str) -> Self {
        if shape != "swimlane" {
            return Self::None;
        }
        match style_value(raw, "childLayout") {
            Some("stackLayout") => Self::Stack {
                down: style_value(raw, "horizontalStack") == Some("0"),
            },
            Some(_) => Self::None,
            None if style_value(raw, "container") == Some("0") => Self::None,
            None => Self::Open,
        }
    }
}

/// Where a shape is in a pool. No lane for the pool itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolPart {
    pub pool: u64,
    pub lane: Option<u64>,
    /// The lanes lie one below the other, not side by side.
    pub down: bool,
}

/// The words of a new pool.
pub struct PoolText<'a> {
    pub title: &'a str,
    pub lanes: &'a [&'a str],
    /// Lanes one below the other, not side by side.
    pub down: bool,
    /// The first lane, or the title of every lane, is on the right.
    pub rtl: bool,
}

/// The least size of a lane, its title included.
const LEAST: f32 = 40.;
const TITLE: f32 = 32.;
const POOL_FILL: &str = "#D7EEF4";
const LANE_FILL: &str = "#EEF3F8";

/// The size of a new pool with this many lanes.
pub fn new_pool_size(lanes: usize, down: bool) -> (f32, f32) {
    let n = lanes as f32;
    if down {
        (640., TITLE + 120. * n)
    } else {
        (200. * n, 420.)
    }
}

/// Where a box begins along the stack, and how long it is there.
fn along(b: Box2, down: bool) -> (f32, f32) {
    if down { (b.y, b.h) } else { (b.x, b.w) }
}

fn put(b: Box2, down: bool, (at, len): (f32, f32)) -> Box2 {
    if down {
        Box2 { y: at, h: len, ..b }
    } else {
        Box2 { x: at, w: len, ..b }
    }
}

/// What draw.io gives its lists of rows, and no pool.
pub(super) fn is_list_style(raw: &str) -> bool {
    let has = |key| style_value(raw, key).is_some();
    has("marginBottom") || has("resizeLast")
}

impl DiagramNode {
    /// Shapes that are dropped on it become part of it.
    pub(crate) fn takes_shapes(&self) -> bool {
        self.frame.is_some() || (!self.group && self.source_style.takes_shapes())
    }
    /// A shape of this size would lie in it at this place.
    pub(crate) fn takes(&self, b: Box2) -> bool {
        let f = self.bounds;
        if self.locked || self.state.folded() {
            return false;
        }
        if f.w <= b.w && f.h <= b.h {
            return false;
        }
        if let Some(head) = self.source_style.lifeline_head() {
            // Only narrow bars on the stem, never another participant or its head.
            let (x, y) = b.center();
            return self.takes_shapes()
                && b.w <= f.w * 0.4
                && b.h > b.w
                && y >= f.y + head
                && y <= f.y + f.h
                && (x - f.center().0).abs() <= b.w;
        }
        match self.frame {
            Some(folded) => !folded && f.contains(b.x, b.y) && f.contains(b.x + b.w, b.y + b.h),
            None => {
                let (x, y) = b.center();
                self.takes_shapes() && f.contains(x, y)
            }
        }
    }
}

impl DiagramPage {
    fn boxed(&self, id: u64) -> Option<&DiagramNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The pool a shape is, or is a lane of.
    pub fn pool_part(&self, id: u64) -> Option<PoolPart> {
        let n = self.boxed(id)?;
        let is_lane = |n: &DiagramNode| n.source_style.lanes() != Lanes::None;
        if !is_lane(n) {
            return None;
        }
        if let Some(pool) = n.group_id.and_then(|id| self.boxed(id))
            && let Lanes::Stack { down } = pool.source_style.lanes()
        {
            return Some(PoolPart {
                pool: pool.id,
                lane: Some(id),
                down,
            });
        }
        let Lanes::Stack { down } = n.source_style.lanes() else {
            return None;
        };
        let mut inside = self.nodes.iter().filter(|c| c.group_id == Some(id));
        (inside.any(is_lane) || self.is_empty_pool(n)).then_some(PoolPart {
            pool: id,
            lane: None,
            down,
        })
    }

    /// Where Add lane and Paste insert. An emptied pool still acts as a lane
    /// of its parent for layout, navigation and removal.
    pub fn lane_target(&self, id: u64) -> Option<PoolPart> {
        let part = self.pool_part(id)?;
        if part.lane.is_some()
            && let Some(n) = self.boxed(id)
            && let Lanes::Stack { down } = n.source_style.lanes()
            && self.is_empty_pool(n)
        {
            return Some(PoolPart {
                pool: id,
                lane: None,
                down,
            });
        }
        Some(part)
    }

    /// A pool that has lost its last lane. A list of rows has the same layout, so
    /// this needs something that only pools have.
    pub(super) fn is_empty_pool(&self, n: &DiagramNode) -> bool {
        let Lanes::Stack { down } = n.source_style.lanes() else {
            return false;
        };
        let style = |key| style_value(&n.source_style, key);
        if is_list_style(&n.source_style) {
            return false;
        }
        let mut inside = self.nodes.iter().filter(|c| c.group_id == Some(n.id));
        let lane = |c: &DiagramNode| c.source_style.lanes() != Lanes::None;
        if !down {
            return !inside.any(lane);
        }
        // No list that draw.io makes is a container without the marks of a list.
        if style("container") == Some("1") {
            // Rows fill the width.
            let width = self.pool_room(n.id).map_or(n.bounds.w, |b| b.w);
            return !inside.any(|c| lane(c) || c.bounds.w >= width - 1.);
        }
        // With the title at the side it is no list, unless it has rows.
        style("horizontal") == Some("0") && inside.next().is_none()
    }

    /// A pool that lost its last lane must not be taken for a list of rows, now
    /// or in the saved file.
    fn mark_empty_pool(&mut self, id: u64) {
        let Some(at) = self.nodes.iter().position(|n| n.id == id) else {
            return;
        };
        let n = &self.nodes[at];
        // A hidden lane is one, too.
        let empty = self.every_lane(id).is_empty();
        if empty && !is_list_style(&n.source_style) && !self.is_empty_pool(n) {
            let mut style = self.nodes[at].source_style.to_string();
            set_style(&mut style, "container", Some("1"));
            self.nodes[at].source_style = style.into();
        }
    }

    /// The pool without its title.
    fn pool_room(&self, pool: u64) -> Option<Box2> {
        let n = self.boxed(pool)?;
        let style = |key| style_value(&n.source_style, key);
        let title = style("startSize").and_then(|v| v.parse().ok());
        let title = title.filter(|v: &f32| v.is_finite()).unwrap_or(23.);
        let mut b = n.bounds;
        if style("horizontal") == Some("0") {
            let title = title.clamp(0., b.w);
            b.w -= title;
            if style("flipH") != Some("1") {
                b.x += title;
            }
        } else {
            let title = title.clamp(0., b.h);
            b.h -= title;
            if style("flipV") != Some("1") {
                b.y += title;
            }
        }
        Some(b)
    }

    /// The lanes, and the shapes right in the pool that have a place among them.
    fn stack_of(&self, pool: u64) -> Vec<u64> {
        let mut found = self.pool_lanes(pool);
        let loose = |n: &&DiagramNode| {
            n.group_id == Some(pool)
                && n.source_style.lanes() == Lanes::None
                && !n.group
                && !n.state.hidden
                && !n.locked
        };
        let mut loose = self.nodes.iter().filter(loose).peekable();
        let Some(Lanes::Stack { down }) = self.boxed(pool).map(|n| n.source_style.lanes()) else {
            return found;
        };
        if found.is_empty() || loose.peek().is_none() {
            return found;
        }
        let lanes: Vec<_> = found.iter().filter_map(|id| self.boxed(*id)).collect();
        let (side, width) = along(lanes[0].bounds, !down);
        // Text in the title or below the pool is not among the lanes.
        let room = self.pool_room(pool).map(|b| along(b, down));
        let between = |n: &&DiagramNode| {
            let (at, len) = along(n.bounds, down);
            let (x, w) = along(n.bounds, !down);
            n.rotation_deg == 0.
                && (x - side).abs() <= 1.
                && (w - width).abs() <= 1.
                && room.is_some_and(|(from, long)| at >= from - 1. && at + len <= from + long + 1.)
                && lanes.iter().all(|lane| {
                    let (start, long) = along(lane.bounds, down);
                    at + len <= start + 1. || at >= start + long - 1.
                })
        };
        let strips: Vec<_> = loose.filter(between).map(|n| n.id).collect();
        if !strips.is_empty() {
            found.extend(strips);
            let at = |id: &u64| self.boxed(*id).map_or(0., |n| along(n.bounds, down).0);
            found.sort_by(|a, b| at(a).total_cmp(&at(b)));
        }
        found
    }

    /// The other shapes right in the pool, each with the lane that it lies on.
    fn riders(&self, pool: u64, stack: &[u64]) -> Vec<(usize, u64)> {
        let loose = |n: &DiagramNode| {
            n.group_id == Some(pool)
                && !n.locked
                && !n.state.hidden
                && n.source_style.lanes() == Lanes::None
                && !stack.contains(&n.id)
        };
        let nodes = self.nodes.iter().enumerate();
        nodes
            .filter(|(_, n)| loose(n))
            .filter_map(|(i, n)| {
                let (x, y) = n.bounds.center();
                let on = |id: &&u64| self.boxed(**id).is_some_and(|l| l.bounds.contains(x, y));
                // A new lane starts out at the place of another one.
                Some((i, *stack.iter().filter(on).min()?))
            })
            .collect()
    }

    /// Where the lanes of a pool have to reach, so that no shape right in it that
    /// stays where it is ends up outside. One that is outside already stays so.
    fn loose_end(&self, part: PoolPart, stack: &[u64], going: &[(usize, u64)]) -> f32 {
        let end = |b: Box2| {
            let (at, len) = along(b, part.down);
            at + len
        };
        let Some(room) = self.pool_room(part.pool) else {
            return f32::MIN;
        };
        let nodes = self.nodes.iter().enumerate();
        nodes
            .filter(|(i, n)| {
                n.group_id == Some(part.pool)
                    && n.source_style.lanes() == Lanes::None
                    && !stack.contains(&n.id)
                    && !going.iter().any(|(j, _)| i == j)
                    && end(n.bounds) - along(n.bounds, part.down).1 / 2. <= end(room)
            })
            .map(|(_, n)| end(n.seen_bounds()).min(end(room)))
            .fold(f32::MIN, f32::max)
    }

    /// A lane or pool and the pools around it, from the outermost one on.
    pub fn pool_path(&self, id: u64) -> Vec<u64> {
        let mut path = Vec::new();
        let mut next = self.pool_part(id).map(|_| id);
        while let Some(id) = next.filter(|_| path.len() < 64) {
            path.push(id);
            next = self
                .pool_part(id)
                .filter(|p| p.lane.is_some())
                .map(|p| p.pool);
        }
        path.reverse();
        path
    }

    /// The lanes of a pool that take up room in it, from the left or from the top.
    /// Hidden ones do not, as in draw.io.
    pub fn pool_lanes(&self, pool: u64) -> Vec<u64> {
        let down = match self.boxed(pool).map(|n| n.source_style.lanes()) {
            Some(Lanes::Stack { down }) => down,
            _ => return Vec::new(),
        };
        let mut found: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| n.group_id == Some(pool) && n.source_style.lanes() != Lanes::None)
            .filter(|n| !n.state.hidden)
            .map(|n| (along(n.bounds, down).0, n.id))
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|l| l.1).collect()
    }

    /// Every lane of a pool, also the hidden ones, as they go in the file.
    fn every_lane(&self, pool: u64) -> Vec<u64> {
        let style = self.boxed(pool).map(|n| n.source_style.lanes());
        if !matches!(style, Some(Lanes::Stack { .. })) {
            return Vec::new();
        }
        self.nodes
            .iter()
            .filter(|n| n.group_id == Some(pool) && n.source_style.lanes() != Lanes::None)
            .map(|n| n.id)
            .collect()
    }

    /// These lanes of a pool as they go in the file. A hidden one stays behind the
    /// lane that it comes after there.
    fn file_order(&self, pool: u64, lanes: &[(u64, f32)]) -> Vec<u64> {
        let mut order: Vec<u64> = lanes.iter().map(|l| l.0).collect();
        let mut before = None;
        for id in self.every_lane(pool) {
            if !order.contains(&id) {
                let at = order.iter().position(|l| Some(*l) == before);
                order.insert(at.map_or(0, |i| i + 1), id);
            }
            before = Some(id);
        }
        order
    }

    /// The lanes of every pool on this page.
    pub(crate) fn all_lanes(&self) -> HashSet<u64> {
        let pools: HashSet<_> = self
            .nodes
            .iter()
            .filter(|n| matches!(n.source_style.lanes(), Lanes::Stack { .. }))
            .map(|n| n.id)
            .collect();
        if pools.is_empty() {
            return pools;
        }
        self.nodes
            .iter()
            .filter(|n| {
                n.source_style.lanes() != Lanes::None
                    && n.group_id.is_some_and(|id| pools.contains(&id))
            })
            .map(|n| n.id)
            .collect()
    }

    /// The frame or lane that this shape would become a part of, moved this far.
    pub fn landing(&self, id: u64, (dx, dy): (f32, f32)) -> Option<Box2> {
        let n = self.boxed(id)?;
        let held = n.group_id.and_then(|id| self.boxed(id));
        if held.is_some_and(|h| !h.takes_shapes()) {
            return None;
        }
        let mut b = n.bounds;
        b.x += dx;
        b.y += dy;
        // This is asked with every step of the pointer.
        let mut own = HashSet::from([id]);
        if self.nodes.iter().any(|n| n.group_id == Some(id)) {
            own.extend(self.below(vec![id]));
        }
        let into = self.container_except(b, n.layer, &own)?;
        Some(self.boxed(into)?.bounds)
    }

    /// Where the first lane begins, and all that is stacked with its length.
    fn lane_sizes(&self, part: PoolPart) -> Result<(f32, Vec<(u64, f32)>)> {
        self.sizes_of(&self.stack_of(part.pool), part)
    }

    /// The same for a stack that is known already.
    fn sizes_of(&self, stack: &[u64], part: PoolPart) -> Result<(f32, Vec<(u64, f32)>)> {
        let mut start = None;
        let mut sizes = Vec::new();
        for &id in stack {
            let (at, len) = along(self.boxed(id).context("lane")?.bounds, part.down);
            start.get_or_insert(at);
            sizes.push((id, len));
        }
        Ok((start.context("no lanes")?, sizes))
    }

    /// How small this lane can get. The lanes of a pool in it need their place,
    /// and the next lane must not cover a shape in it.
    fn least(&self, id: u64, down: bool) -> f32 {
        let Some(n) = self.boxed(id) else {
            return LEAST;
        };
        let (start, now) = along(n.bounds, down);
        let inner = self.pool_lanes(id);
        let every = self.every_lane(id);
        let on = n.group_id.map(|pool| self.riders(pool, &[id]));
        let on = on.unwrap_or_default().into_iter();
        let shapes = self
            .nodes
            .iter()
            .filter(|n| n.group_id == Some(id) && !every.contains(&n.id))
            .chain(on.map(|(i, _)| &self.nodes[i]))
            .map(|n| along(n.seen_bounds(), down))
            .map(|(at, len)| at + len - start)
            .fold(0., f32::max)
            .min(now);
        let spare = |id: u64| {
            let len = self.boxed(id).map_or(0., |n| along(n.bounds, down).1);
            (len - self.least(id, down)).max(0.)
        };
        let lanes = inner.iter().copied().map(spare);
        let least = match n.source_style.lanes() {
            Lanes::Stack { down: own } if lanes.len() > 0 => {
                now - if own == down {
                    lanes.sum()
                } else {
                    lanes.fold(now, f32::min)
                }
            }
            _ => LEAST.min(now),
        };
        least.max(shapes)
    }

    fn lane_gap(&self, pool: u64) -> f32 {
        self.boxed(pool)
            .and_then(|n| style_value(&n.source_style, "stackSpacing")?.parse().ok())
            .filter(|v: &f32| (0. ..=1000.).contains(v))
            .unwrap_or(0.)
    }

    /// The lanes of this pool in this order and with these lengths, and the pool
    /// that much longer and wider. The pools around it make room. What is stacked
    /// in them, and on which lane a shape lies, is seen on this page: once the
    /// inner pool has its new size, it covers a part of the next lane.
    fn laid(
        &self,
        part: PoolPart,
        start: f32,
        lanes: &[(u64, f32)],
        longer: f32,
        wider: f32,
    ) -> Result<Self> {
        let stack: Vec<u64> = lanes.iter().map(|l| l.0).collect();
        let on = self.riders(part.pool, &stack);
        self.laid_with(part, start, lanes, &on, (longer, wider), false)
    }

    /// The same, when it is known already which shapes lie `on` the lanes. To
    /// `keep` the lanes beside a pool that gets narrower leaves room next to it,
    /// so that all is as before when it gets its size back.
    fn laid_with(
        &self,
        mut part: PoolPart,
        start: f32,
        lanes: &[(u64, f32)],
        on: &[(usize, u64)],
        (longer, wider): (f32, f32),
        keep: bool,
    ) -> Result<Self> {
        let mut page = self.placed(part, start, lanes, on, (longer, wider), None)?;
        for _ in 0..64 {
            let inner = part.pool;
            let Some(outer) = page.pool_part(inner).filter(|p| p.lane.is_some()) else {
                break;
            };
            let was = self.boxed(inner).context("pool")?.bounds;
            let now = page.boxed(inner).context("pool")?.bounds;
            let more = |down| along(now, down).1 - along(was, down).1;
            if (now.w, now.h) == (was.w, was.h) {
                break;
            }
            let stack = self.stack_of(outer.pool);
            let on = self.riders(outer.pool, &stack);
            let (start, lanes) = page.sizes_of(&stack, outer)?;
            // How wide the lanes around it are. It can be narrower itself.
            let width = |id: u64| {
                let b = self.boxed(id).map(|n| n.bounds);
                b.map_or(0., |b| along(b, !outer.down).1)
            };
            let room = self.pool_room(outer.pool).context("pool")?;
            let full = stack.iter().map(|id| width(*id));
            let full = full.fold(along(room, !outer.down).1, f32::max);
            let wider = if more(!outer.down) > 0. {
                (along(now, !outer.down).1 - full).max(0.)
            } else if keep || width(inner) < full - 0.5 {
                0.
            } else {
                more(!outer.down)
            };
            let more = (more(outer.down), wider);
            page = page.placed(outer, start, &lanes, &on, more, Some(inner))?;
            part = outer;
        }
        Ok(page)
    }

    /// The same for one pool and the pools in its lanes. The size of `done` is
    /// right already. The shapes `on` its lanes go along with them.
    fn placed(
        &self,
        part: PoolPart,
        start: f32,
        lanes: &[(u64, f32)],
        on: &[(usize, u64)],
        (longer, wider): (f32, f32),
        done: Option<u64>,
    ) -> Result<Self> {
        let places: HashMap<_, _> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        let gap = self.lane_gap(part.pool);
        let mut at = start;
        let mut moved = Vec::new();
        let mut shifts = HashMap::new();
        for (id, len) in lanes {
            let i = *places.get(id).context("lane")?;
            if self.nodes[i].locked {
                continue;
            }
            let b = self.nodes[i].bounds;
            let (old, size) = along(b, part.down);
            if (old - at).abs() > 0.001 {
                moved.push((i, put(b, part.down, (at, size))));
                shifts.insert(*id, at - old);
            }
            at += len + gap;
        }
        for (i, lane) in on {
            if let Some(by) = shifts.get(lane) {
                let b = self.nodes[*i].bounds;
                let (old, size) = along(b, part.down);
                moved.push((*i, put(b, part.down, (old + by, size))));
            }
        }
        let mut page = if moved.is_empty() {
            self.clone()
        } else {
            self.translated(&moved)?
        };
        let mut touched = Vec::new();
        let mut size = |id: u64, len: f32| -> Result<()> {
            if done == Some(id) {
                return Ok(());
            }
            let n = &mut page.nodes[*places.get(&id).context("lane")?];
            if n.locked {
                return Ok(());
            }
            let mut b = put(n.bounds, part.down, (along(n.bounds, part.down).0, len));
            let across = if part.down { &mut b.w } else { &mut b.h };
            *across = (*across + wider).max(across.min(1.));
            if b != n.bounds {
                validate_box(b)?;
                n.sized(b);
                touched.push(id);
            }
            Ok(())
        };
        for &(id, len) in lanes {
            size(id, len)?;
        }
        let pool = self.boxed(part.pool).context("pool")?.bounds;
        size(part.pool, along(pool, part.down).1 + longer)?;
        if !touched.is_empty() {
            page.settle(&touched);
        }
        // A lane that is a pool itself hands its new size on to its own lanes.
        for id in touched.into_iter().filter(|id| *id != part.pool) {
            page = self.handed_on(page, id)?;
        }
        Ok(page)
    }

    /// `page` is this page with another size for one lane. When that is a pool
    /// itself, its own lanes get the new size, too.
    fn handed_on(&self, page: Self, id: u64) -> Result<Self> {
        let folded = page.boxed(id).is_some_and(|n| n.state.folded());
        if folded || page.pool_lanes(id).is_empty() {
            return Ok(page);
        }
        let Lanes::Stack { down } = page.boxed(id).context("lane")?.source_style.lanes() else {
            return Ok(page);
        };
        let inner = PoolPart {
            pool: id,
            lane: None,
            down,
        };
        let was = self.boxed(id).context("lane")?.bounds;
        let now = page.boxed(id).context("lane")?.bounds;
        let more = |down| along(now, down).1 - along(was, down).1;
        let stack = self.stack_of(id);
        let on = self.riders(id, &stack);
        let (start, mut sizes) = page.sizes_of(&stack, inner)?;
        // The last one grows. When it can't get smaller, the one before it does.
        let mut left = more(down);
        for (lane, len) in sizes.iter_mut().rev() {
            let size = (*len + left).max(page.least(*lane, down));
            left -= size - *len;
            *len = size;
        }
        page.placed(inner, start, &sizes, &on, (0., more(!down)), Some(id))
    }

    /// The shapes that only lie on this lane, or on a lane around its pool, become
    /// parts of it, as if they were dropped there. When the lanes close up they
    /// would lie on another one.
    pub(super) fn adopt(&mut self, lane: u64) {
        let containers = self.containers();
        let mut joined = HashMap::new();
        for id in self.pool_path(lane) {
            let Some(part) = self.pool_part(id).filter(|p| p.lane.is_some()) else {
                continue;
            };
            let inside = self.below(vec![id]);
            for (i, on) in self.riders(part.pool, &self.stack_of(part.pool)) {
                if on != id {
                    continue;
                }
                let n = &self.nodes[i];
                let mut own = self.below(vec![n.id]);
                own.insert(n.id);
                let into = self.container_among(&containers, n.bounds, n.layer, &own);
                joined.insert(n.id, into.filter(|c| inside.contains(c)).unwrap_or(id));
            }
        }
        if joined.is_empty() {
            return;
        }
        for n in &mut self.nodes {
            if let Some(into) = joined.get(&n.id) {
                n.group_id = Some(*into);
                n.local_position = None;
            }
        }
        let holders = self.holders();
        let still: HashMap<_, _> = joined.keys().map(|id| (*id, (0., 0.))).collect();
        for e in &mut self.edges {
            e.follow(&still, &holders);
        }
        let joined = self.nodes.iter().filter(|n| joined.contains_key(&n.id));
        let joined: Vec<u64> = joined.map(|n| n.id).collect();
        self.raise(&joined);
    }

    /// This page with these lanes hidden, and what lies on them. The lanes that
    /// are left close up, as in draw.io.
    pub(super) fn lanes_hidden(&self, ids: &[u64]) -> Result<Self> {
        let mut page = self.clone();
        for &id in ids {
            let part = page.pool_part(id).filter(|p| p.lane.is_some());
            let part = part.context("not a lane")?;
            page.adopt(id);
            let (start, mut lanes) = page.lane_sizes(part)?;
            let at = lanes.iter().position(|l| l.0 == id).context("lane")?;
            let shorter = lanes.remove(at).1 + page.lane_gap(part.pool);
            let n = page.nodes.iter_mut().find(|n| n.id == id);
            n.context("lane")?.state.hidden = true;
            // Without lanes the pool keeps its size.
            if !page.pool_lanes(part.pool).is_empty() {
                let stack: Vec<u64> = lanes.iter().map(|l| l.0).collect();
                let on = page.riders(part.pool, &stack);
                page = page.laid_with(part, start, &lanes, &on, (-shorter, 0.), true)?;
            }
        }
        Ok(page)
    }

    /// This page with these hidden lanes in their pools again.
    pub(super) fn lanes_shown(&self, ids: &[u64]) -> Result<Self> {
        let pool = |id: &u64| self.boxed(*id).and_then(|n| n.group_id);
        let mut pools: Vec<u64> = ids.iter().filter_map(pool).collect();
        pools.sort_unstable();
        pools.dedup();
        // A pool in a lane has its place once that lane has one.
        pools.sort_by_key(|id| self.pool_path(*id).len());
        let mut page = self.clone();
        for pool in pools {
            page = page.pool_shown(pool, ids)?;
        }
        Ok(page)
    }

    fn pool_shown(&self, pool: u64, ids: &[u64]) -> Result<Self> {
        let Some(Lanes::Stack { down }) = self.boxed(pool).map(|n| n.source_style.lanes()) else {
            bail!("not a pool");
        };
        let part = PoolPart {
            pool,
            lane: None,
            down,
        };
        let room = self.pool_room(pool).context("pool")?;
        let gap = self.lane_gap(pool);
        let there = self.pool_lanes(pool);
        let (mut start, mut lanes, side) = match there.first() {
            Some(first) => {
                let (start, lanes) = self.lane_sizes(part)?;
                (start, lanes, self.boxed(*first).context("lane")?.bounds)
            }
            None => (along(room, down).0, Vec::new(), room),
        };
        let stack: Vec<u64> = lanes.iter().map(|l| l.0).collect();
        let on = self.riders(pool, &stack);

        let every = self.every_lane(pool);
        let new: Vec<u64> = every
            .iter()
            .copied()
            .filter(|id| ids.contains(id))
            .collect();
        let mut page = self.clone();
        for n in page.nodes.iter_mut().filter(|n| new.contains(&n.id)) {
            n.state.hidden = false;
        }
        let mut longer = 0.;
        for id in new {
            let i = page.nodes.iter().position(|n| n.id == id).context("lane")?;
            // The pool can have another width since it was hidden.
            let old = page.nodes[i].bounds;
            let b = put(old, !down, along(side, !down));
            if b != old {
                let mut wider = page.clone();
                wider.nodes[i].sized(b);
                page = page.handed_on(wider, id)?;
            }
            let before = every.iter().take_while(|l| **l != id);
            let before = before.filter_map(|l| lanes.iter().position(|(id, _)| id == l));
            let at = before.last().map_or(0, |i| i + 1);
            let len = along(b, down).1;
            lanes.insert(at, (id, len));
            longer += len + gap;
        }
        if there.is_empty() {
            // The pool has kept its size, with any room there was beside the lanes.
            let (from, len) = along(room, down);
            let long = longer - gap;
            let first = lanes.first().and_then(|l| self.boxed(l.0));
            let at = first.map_or(from, |n| along(n.bounds, down).0);
            if at >= from && at + long <= from + len {
                start = at;
            }
            longer = (long - len).max(0.);
        }
        page.laid_with(part, start, &lanes, &on, (longer, 0.), true)
    }

    /// This page with these loose lanes at this place in the pool.
    fn with_lanes(&self, part: PoolPart, place: usize, new: &[u64]) -> Result<Self> {
        let before = place.checked_sub(1);
        let there = self.pool_lanes(part.pool);
        let next_to = there.get(before.unwrap_or(0)).copied();
        let (start, mut lanes, side, mut longer) = if let Some(id) = next_to {
            let (start, lanes) = self.lane_sizes(part)?;
            (start, lanes, self.boxed(id).context("lane")?.bounds, 0.)
        } else {
            // An empty pool gets as long as its new lanes.
            let room = self.pool_room(part.pool).context("pool")?;
            let (start, len) = along(room, part.down);
            (start, Vec::new(), room, -len - self.lane_gap(part.pool))
        };
        let place = lanes
            .iter()
            .position(|l| Some(l.0) == next_to)
            .map_or(0, |i| i + usize::from(before.is_some()));
        let mut inside = self.below(new.to_vec());
        inside.extend(new);
        let mut page = self.clone();
        let (mut added, rest): (Vec<_>, Vec<_>) =
            page.nodes.into_iter().partition(|n| inside.contains(&n.id));
        page.nodes = rest;
        for n in &mut added {
            n.local_position = None;
        }
        for (i, id) in new.iter().enumerate() {
            let n = added.iter_mut().find(|n| n.id == *id).context("lane")?;
            let len = along(n.bounds, part.down).1;
            n.group_id = Some(part.pool);
            // It is as wide as the lanes that are there.
            n.sized(put(n.bounds, !part.down, along(side, !part.down)));
            lanes.insert(place + i, (*id, len));
            longer += len + self.lane_gap(part.pool);
        }
        if next_to.is_none() {
            // The last one reaches over the shapes that are there.
            let end = self.loose_end(part, new, &[]);
            let now = start
                + lanes.iter().map(|l| l.1).sum::<f32>()
                + self.lane_gap(part.pool) * lanes.len().saturating_sub(1) as f32;
            if let Some(last) = lanes.last_mut().filter(|_| end > now) {
                last.1 += end - now;
                longer += end - now;
            }
        }
        let own = next_to.map(|id| page.below(vec![id])).unwrap_or_default();
        let beside = next_to.unwrap_or(part.pool);
        let mine = |n: &DiagramNode| n.id == beside || own.contains(&n.id);
        let at = if before.is_some() || next_to.is_none() {
            page.nodes.iter().rposition(mine).map(|i| i + 1)
        } else {
            page.nodes.iter().position(mine)
        };
        let at = at.context("lane")?;
        page.nodes.splice(at..at, added);
        let mut page = page.laid(part, start, &lanes, longer, 0.)?;
        // The shapes in a lane can stand after all lanes in the file, and draw.io
        // goes by the order there.
        page.sort_rows(&page.file_order(part.pool, &lanes));
        Ok(page)
    }

    /// A pool or a lane with another size, and all that goes with it.
    fn pool_resized(&self, id: u64, next: Box2) -> Result<Option<Self>> {
        let Some(part) = self.pool_part(id) else {
            return Ok(None);
        };
        // A folded pool keeps the sizes its lanes have when it is open.
        if self.pool_lanes(part.pool).is_empty()
            || (part.lane.is_none() && self.boxed(id).is_some_and(|n| n.state.folded()))
        {
            return Ok(None);
        }
        let at = self.nodes.iter().position(|n| n.id == id).context("pool")?;
        let old = self.nodes[at].bounds;
        let mut page = Cow::Borrowed(self);
        // A lane stays where its pool has it.
        if part.lane.is_none() && (next.x, next.y) != (old.x, old.y) {
            let there = Box2 {
                x: next.x,
                y: next.y,
                ..old
            };
            page = Cow::Owned(self.translated(&[(at, there)])?);
        }
        let (start, mut lanes) = page.lane_sizes(part)?;
        let grown = along(next, part.down).1 - along(old, part.down).1;
        let changed = part.lane.or(lanes.last().map(|l| l.0));
        let mut longer = 0.;
        for (lane, len) in &mut lanes {
            if Some(*lane) == changed {
                let size = (*len + grown).max(page.least(*lane, part.down));
                longer = size - *len;
                *len = size;
            }
        }
        let width = |b: Box2| along(b, !part.down).1;
        let mut wider = width(next) - width(old);
        for (lane, _) in &lanes {
            let now = width(page.boxed(*lane).context("lane")?.bounds);
            wider = wider.max(page.least(*lane, !part.down) - now);
        }
        page.laid(part, start, &lanes, longer, wider).map(Some)
    }

    /// A lane that is folded or opened to this size. The lanes after it close up
    /// or make room.
    pub(super) fn lane_folded(&self, id: u64, b: Box2) -> Result<Option<Self>> {
        let Some(part) = self.pool_part(id).filter(|p| p.lane.is_some()) else {
            return Ok(None);
        };
        let (start, mut lanes) = self.lane_sizes(part)?;
        let own = lanes.iter_mut().find(|l| l.0 == id).context("lane")?;
        let longer = along(b, part.down).1 - own.1;
        own.1 += longer;
        let stack: Vec<u64> = lanes.iter().map(|l| l.0).collect();
        let on = self.riders(part.pool, &stack);
        self.laid_with(part, start, &lanes, &on, (longer, 0.), true)
            .map(Some)
    }

    /// Which place a lane takes when it is let go this much farther. It passes
    /// a lane once it covers half of it.
    fn lane_place(&self, part: PoolPart, lane: u64, by: f32) -> Result<usize> {
        let (at, len) = along(self.boxed(lane).context("lane")?.bounds, part.down);
        let edge = if by > 0. { at + len } else { at } + by;
        let others = self.pool_lanes(part.pool).into_iter();
        Ok(others
            .filter(|id| *id != lane)
            .filter_map(|id| Some(along(self.boxed(id)?.bounds, part.down)))
            .filter(|(at, len)| at + len / 2. < edge)
            .count())
    }
}

impl DiagramSession {
    fn pool_of(&self, page: usize, id: u64) -> Result<(&DiagramPage, PoolPart)> {
        let p = self.pages.get(page).context("page")?;
        let part = p.pool_part(id).context("not in a pool")?;
        Self::check_pool(p, part.pool)?;
        Ok((p, part))
    }

    fn check_pool(p: &DiagramPage, pool: u64) -> Result<()> {
        let n = p.boxed(pool).context("pool")?;
        ensure!(!n.locked && p.layers[n.layer].editable(), "node is locked");
        ensure!(!n.state.folded(), "a folded pool");
        Ok(())
    }

    /// Put a pool with lanes on the page.
    pub fn insert_pool(
        &mut self,
        page: usize,
        layer: usize,
        (x, y): (f32, f32),
        text: &PoolText,
    ) -> Result<u64> {
        ensure!(!text.lanes.is_empty(), "no lanes");
        let (width, height) = new_pool_size(text.lanes.len(), text.down);
        let mut xml =
            String::from("<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/>");
        let mut cell = |id: &str, parent: &str, value: &str, style: &str, b: Box2| {
            xml.push_str(&format!("<mxCell id=\"{id}\" parent=\"{parent}\" value=\""));
            crate::write::escape_xml_attr(value, &mut xml);
            xml.push_str(&format!(
                "\" style=\"swimlane;startSize={TITLE};{style}container=1;whiteSpace=wrap;strokeColor=#7C8CA0;fontColor=#233952;fontSize=14;fontFamily=Alexandria;\" vertex=\"1\"><mxGeometry x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" as=\"geometry\"/></mxCell>",
                b.x, b.y, b.w, b.h
            ));
        };
        let stack = if text.down { "horizontalStack=0;" } else { "" };
        cell(
            "p",
            "1",
            text.title,
            &format!(
                "childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontal=1;{stack}fontStyle=1;fillColor={POOL_FILL};swimlaneFillColor=#FFFFFF;"
            ),
            Box2::new(0., 0., width, height),
        );
        // Side by side, a file has its lanes from left to right.
        let mut lanes = text.lanes.to_vec();
        if text.rtl && !text.down {
            lanes.reverse();
        }
        for (i, name) in lanes.iter().enumerate() {
            let i = i as f32;
            let (place, turn) = if text.down {
                let flip = if text.rtl { "flipH=1;" } else { "" };
                (
                    Box2::new(0., TITLE + 120. * i, width, 120.),
                    format!("horizontal=0;{flip}"),
                )
            } else {
                let place = Box2::new(200. * i, TITLE, 200., height - TITLE);
                (place, "horizontal=1;".into())
            };
            let style = format!("{turn}fillColor={LANE_FILL};swimlaneFillColor=#FFFFFF;");
            cell(&format!("l{i}"), "p", name, &style, place);
        }
        xml.push_str("</root></mxGraphModel>");
        let made = Self::from_drawio(xml.as_bytes())?;
        let ids = self.paste_page(page, layer, &made.pages[0], x, y)?;
        ids.first().copied().context("empty pool")
    }

    /// Add an empty lane after this one, or before it. For the pool itself it
    /// comes at that end. Returns the new lane.
    pub fn add_lane(&mut self, page: usize, id: u64, after: bool, name: &str) -> Result<u64> {
        let p = self.pages.get(page).context("page")?;
        let part = p.lane_target(id).context("not in a pool")?;
        Self::check_pool(p, part.pool)?;
        let there = p.pool_lanes(part.pool);
        let end = if after { there.last() } else { there.first() };
        let Some(like) = part.lane.or(end.copied()) else {
            return self.add_first_lane(page, part, name);
        };
        let (start, mut lanes) = p.lane_sizes(part)?;
        let place = lanes.iter().position(|l| l.0 == like).context("lane")?;
        let old = p.boxed(like).context("lane")?;
        self.check_insert(page, old.layer, 1, name.len())?;
        let mut lane = old.clone();
        lane.id = self.next_id;
        lane.wipe();
        lane.label = name.into();
        lane.html_edited = true;
        // Next to a pool in a pool comes a plain lane.
        if lane.source_style.lanes() != Lanes::Open {
            let mut style = lane.source_style.to_string();
            set_style(&mut style, "childLayout", None);
            set_style(&mut style, "horizontalStack", None);
            lane.source_style = style.into();
        }
        lane.local_position = None;
        let new = lane.id;
        // A folded neighbor is as long as when it is open.
        let len = match old.state.fold {
            Some(f) if f.folded => {
                let (w, h) = f.other.unwrap_or_else(|| p.opened_size(like));
                if part.down { h } else { w }
            }
            _ => lanes[place].1,
        };
        let mut grown = p.clone();
        let inside = p.below(vec![like]);
        let mine = |n: &DiagramNode| n.id == like || inside.contains(&n.id);
        let at = if after {
            p.nodes.iter().rposition(mine).map(|i| i + 1)
        } else {
            p.nodes.iter().position(mine)
        };
        let at = at.context("lane")?;
        grown.nodes.insert(at, lane);
        lanes.insert(place + usize::from(after), (new, len));
        let longer = len + p.lane_gap(part.pool);
        let mut grown = grown.laid(part, start, &lanes, longer, 0.)?;
        // As in a file that is opened: lane by lane, with what is in them.
        grown.sort_rows(&grown.file_order(part.pool, &lanes));
        self.checkpoint();
        self.next_id = new.checked_add(1).context("id overflow")?;
        self.pages[page] = grown;
        Ok(new)
    }

    /// A lane for a pool that has none to take after: it looks like the pool.
    fn add_first_lane(&mut self, page: usize, part: PoolPart, name: &str) -> Result<u64> {
        let p = &self.pages[page];
        let pool = p.boxed(part.pool).context("pool")?;
        let room = p.pool_room(part.pool).context("pool")?;
        self.check_insert(page, pool.layer, 1, name.len())?;
        let mut style = pool.source_style.to_string();
        for key in [
            "childLayout",
            "horizontalStack",
            "resizeParent",
            "resizeParentMax",
            "stackSpacing",
            "fontStyle",
            "flipH",
            "flipV",
            "collapsible",
        ] {
            set_style(&mut style, key, None);
        }
        if style_value(&style, "fillColor") == Some(POOL_FILL) {
            set_style(&mut style, "fillColor", Some(LANE_FILL));
        }
        let title = if part.down { "0" } else { "1" };
        set_style(&mut style, "horizontal", Some(title));
        // The title is on the side where its text begins.
        if part.down && label_rtl(None, name) {
            set_style(&mut style, "flipH", Some("1"));
        }
        let mut attrs = [String::new(), String::new()];
        for (text, out) in [name, &style].into_iter().zip(&mut attrs) {
            crate::write::escape_xml_attr(text, out);
        }
        let [value, style] = attrs;
        let (w, h) = (room.w.max(LEAST), room.h.max(LEAST));
        let xml = format!(
            "<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"l\" parent=\"1\" value=\"{value}\" style=\"{style}\" vertex=\"1\"><mxGeometry width=\"{w}\" height=\"{h}\" as=\"geometry\"/></mxCell></root></mxGraphModel>"
        );
        let made = Self::from_drawio(xml.as_bytes())?;
        self.put_lanes(page, part, &made.pages[0], Some(0), true)?
            .context("no lane")
    }

    /// Give a lane another place among the lanes. False when it is there already.
    pub fn move_lane(&mut self, page: usize, id: u64, place: usize) -> Result<bool> {
        let (p, part) = self.pool_of(page, id)?;
        let lane = part.lane.context("not a lane")?;
        let (start, mut lanes) = p.lane_sizes(part)?;
        let mut others = p.pool_lanes(part.pool);
        let from = others.iter().position(|l| *l == lane).context("lane")?;
        let place = place.min(others.len() - 1);
        if from == place {
            return Ok(false);
        }
        others.remove(from);
        let at = lanes.iter().position(|l| l.0 == lane).context("lane")?;
        let taken = lanes.remove(at);
        // Right beside the lane that it passes.
        let passed = others[if place > from { place - 1 } else { place }];
        let at = lanes.iter().position(|l| l.0 == passed).context("lane")?;
        lanes.insert(at + usize::from(place > from), taken);
        let mut next = p.laid(part, start, &lanes, 0., 0.)?;
        // draw.io places them in the order they have in the file.
        next.sort_rows(&next.file_order(part.pool, &lanes));
        self.checkpoint();
        self.pages[page] = next;
        Ok(true)
    }

    /// One place on or back. False at the end.
    pub fn nudge_lane(&mut self, page: usize, id: u64, on: bool) -> Result<bool> {
        let (p, part) = self.pool_of(page, id)?;
        let lane = part.lane.context("not a lane")?;
        let lanes = p.pool_lanes(part.pool);
        let from = lanes.iter().position(|l| *l == lane).context("lane")?;
        match if on {
            Some(from + 1)
        } else {
            from.checked_sub(1)
        } {
            Some(place) => self.move_lane(page, lane, place),
            None => Ok(false),
        }
    }

    /// Lanes stay in their pool: one that is dragged takes the place it is let
    /// go at. None when no lane is in the selection without its pool.
    pub(super) fn drag_lanes(
        &mut self,
        page: usize,
        ids: &[u64],
        (dx, dy): (f32, f32),
    ) -> Result<Option<Vec<u64>>> {
        let p = self.pages.get(page).context("page")?;
        let all = p.all_lanes();
        let (lanes, kept): (Vec<u64>, Vec<u64>) =
            ids.iter().copied().partition(|id| all.contains(id));
        if lanes.is_empty() {
            return Ok(None);
        }
        if let ([lane], true) = (&lanes[..], kept.is_empty()) {
            let part = p.pool_part(*lane).context("lane")?;
            let place = p.lane_place(part, *lane, if part.down { dy } else { dx })?;
            self.move_lane(page, *lane, place)?;
        }
        Ok(Some(kept))
    }

    pub(super) fn resize_pool(&mut self, page: usize, id: u64, b: Box2) -> Result<bool> {
        let old = &self.pages[page];
        let Some(next) = old.pool_resized(id, b)? else {
            return Ok(false);
        };
        // A lane has no place of its own.
        let same = |(a, b): (&DiagramNode, &DiagramNode)| a.bounds == b.bounds;
        if next.nodes.iter().zip(&old.nodes).all(same) {
            return Ok(true);
        }
        self.checkpoint();
        self.pages[page] = next;
        Ok(true)
    }

    /// Paste copied lanes with the shapes in them after the selected lane, or at
    /// the end of the selected pool. None when the copy is not made of lanes like
    /// these: then it is a shape like any other. Returns the last new lane.
    pub fn paste_in_pool(
        &mut self,
        page: usize,
        id: u64,
        source: &DiagramPage,
    ) -> Result<Option<u64>> {
        let Some(part) = self.pages.get(page).and_then(|p| p.lane_target(id)) else {
            return Ok(None);
        };
        let place = part.lane.and_then(|lane| {
            let lanes = self.pages[page].pool_lanes(part.pool);
            lanes.iter().position(|l| *l == lane).map(|i| i + 1)
        });
        self.put_lanes(page, part, source, place, false)
    }

    /// Copy a lane with the shapes in it to where it is let go, this much
    /// farther, or to the place after it. Returns the copy.
    pub fn copy_lane(&mut self, page: usize, id: u64, by: Option<(f32, f32)>) -> Result<u64> {
        let (p, part) = self.pool_of(page, id)?;
        let lane = part.lane.context("not a lane")?;
        let lanes = p.pool_lanes(part.pool);
        let own = lanes.iter().position(|l| *l == lane).context("lane")?;
        let place = match by {
            Some((dx, dy)) => {
                let by = if part.down { dy } else { dx };
                // Unlike a lane that moves, the first one keeps its place.
                let place = p.lane_place(part, lane, by)?;
                place + usize::from(place > own || place == own && by > 0.)
            }
            None => own + 1,
        };
        let source = p.fragment(&[lane], None)?;
        self.put_lanes(page, part, &source, Some(place), true)?
            .context("not a lane")
    }

    fn put_lanes(
        &mut self,
        page: usize,
        part: PoolPart,
        source: &DiagramPage,
        place: Option<usize>,
        own: bool,
    ) -> Result<Option<u64>> {
        let p = &self.pages[page];
        let lanes = p.pool_lanes(part.pool);
        let place = place.unwrap_or(lanes.len());
        let next_to = place.saturating_sub(1).min(lanes.len().saturating_sub(1));
        let like = lanes.get(next_to).and_then(|id| p.boxed(*id));
        let across = |n: &DiagramNode| style_value(&n.source_style, "horizontal") == Some("0");
        let mut roots = source.nodes.iter().filter(|n| n.group_id.is_none());
        let Some(first) = roots.clone().next() else {
            return Ok(None);
        };
        let turned = like.map_or(part.down, across);
        let fits = |n: &DiagramNode| n.source_style.lanes() == Lanes::Open && across(n) == turned;
        if !own && !roots.all(fits) {
            return Ok(None);
        }
        if !own && p.boxed(part.pool).is_some_and(|n| n.state.folded()) {
            return self.paste_beside(page, part.pool, source);
        }
        Self::check_pool(p, part.pool)?;

        let (layer, to) = match like {
            Some(lane) => (lane.layer, lane.bounds),
            None => {
                let pool = p.boxed(part.pool).context("pool")?;
                (pool.layer, p.pool_room(part.pool).context("pool")?)
            }
        };
        let from = first.bounds;
        let made = self.paste_page(page, layer, source, to.x - from.x, to.y - from.y)?;
        match self.pages[page].with_lanes(part, place, &made) {
            Ok(next) => self.pages[page] = next,
            Err(e) => {
                self.undo();
                return Err(e);
            }
        }
        Ok(made.last().copied())
    }

    /// The pools that lose lanes with this selection, to be closed up after it.
    /// The lines of a lane go with it: a loose end would point into the next one.
    pub(super) fn open_pools(&self, page: usize, ids: &[u64]) -> Result<Vec<Closing>> {
        let p = self.pages.get(page).context("page")?;
        let all = p.all_lanes();
        let mut parts: HashMap<u64, PoolPart> = HashMap::new();
        for lane in p.nodes.iter().filter(|n| all.contains(&n.id)) {
            if parts.contains_key(&lane.id) {
                continue;
            }
            let part = p.pool_part(lane.id).context("lane")?;
            parts.extend(p.stack_of(part.pool).into_iter().map(|id| (id, part)));
        }
        let mut plans: Vec<Closing> = Vec::new();
        for id in ids {
            let Some(&part) = parts.get(id) else {
                continue;
            };
            if ids.contains(&part.pool)
                || plans.iter().any(|c| c.part.pool == part.pool)
                || p.list_parent(*id) == Some(part.pool)
            {
                continue;
            }
            let (start, lanes) = p.lane_sizes(part)?;
            let start = start - along(p.boxed(part.pool).context("pool")?.bounds, part.down).0;
            let gap = p.lane_gap(part.pool);
            let gone = lanes.iter().filter(|l| ids.contains(&l.0));
            let shorter: f32 = gone.map(|l| l.1 + gap).sum();
            let gone = p.pool_lanes(part.pool).into_iter();
            let mut ends: HashSet<_> = gone.filter(|id| ids.contains(id)).collect();
            ends.extend(p.below(ends.iter().copied().collect()));
            let mut lines = Vec::new();
            for e in &p.edges {
                let on = |t: Option<(u64, Port)>| t.is_some_and(|(id, _)| ends.contains(&id));
                if !e.locked && (on(e.from_node) || on(e.to_node)) {
                    ensure!(p.layers[e.layer].editable(), "a line is locked");
                    lines.push(e.id);
                }
            }
            plans.push(Closing {
                lines,
                part,
                start,
                shorter,
            });
        }
        Ok(plans)
    }

    /// The lanes that are left take the place of those that are gone.
    pub(super) fn close_pools(&mut self, page: usize, plans: Vec<Closing>) -> Result<()> {
        for c in plans {
            self.pages[page].edges.retain(|e| !c.lines.contains(&e.id));
            // A pool around this one can have moved or removed it.
            let p = &self.pages[page];
            let Some(pool) = p.boxed(c.part.pool) else {
                continue;
            };
            // Without lanes it keeps its size, as in draw.io.
            if p.pool_lanes(c.part.pool).is_empty() {
                self.pages[page].mark_empty_pool(c.part.pool);
                continue;
            }
            let start = along(pool.bounds, c.part.down).0 + c.start;
            let next = p.lane_sizes(c.part).and_then(|(_, mut lanes)| {
                let stack: Vec<u64> = lanes.iter().map(|l| l.0).collect();
                let end = p.loose_end(c.part, &stack, &p.riders(c.part.pool, &stack));
                let now = start
                    + lanes.iter().map(|l| l.1).sum::<f32>()
                    + p.lane_gap(c.part.pool) * lanes.len().saturating_sub(1) as f32;
                let more = (end - now).max(0.);
                // The last lane reaches over a shape that lay on a lane behind it.
                if let Some(last) = lanes.last_mut() {
                    last.1 += more;
                }
                p.laid(c.part, start, &lanes, more - c.shorter, 0.)
            });
            match next {
                Ok(next) => self.pages[page] = next,
                Err(e) => {
                    self.undo();
                    return Err(e);
                }
            }
        }
        Ok(())
    }
}

/// A pool that is losing lanes.
pub(super) struct Closing {
    part: PoolPart,
    /// Where its first lane begins in it.
    start: f32,
    shorter: f32,
    /// The lines that go with them.
    lines: Vec<u64>,
}
