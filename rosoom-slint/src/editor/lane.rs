// SPDX-License-Identifier: MPL-2.0
//! Pools by hand: which part a click picks, the keys on a lane, and the
//! commands for lanes.
use super::*;
use rosoom_core::edit::{PoolPart, PoolText, new_pool_size};

impl Editor {
    /// The pool or lane that is selected alone.
    pub(super) fn chosen_lane(&self) -> Option<(u64, PoolPart)> {
        match self.cursor.nodes[..] {
            [id] if self.cursor.edge.is_none() => Some((id, self.active().pool_part(id)?)),
            _ => None,
        }
    }

    pub(super) fn empty_inner_pool(&self, id: u64) -> bool {
        self.active()
            .pool_part(id)
            .is_some_and(|p| p.lane.is_some())
            && self.active().lane_target(id).is_some_and(|p| p.pool == id)
    }

    /// Follow Undo and Redo between an emptied pool and its first lanes.
    pub(super) fn restore_lane_selection(&mut self, id: u64, parent: u64, was_empty: bool) {
        if was_empty {
            // Paste selects the last inserted lane in file order.
            if let Some(lane) = self.active().nodes.iter().rev().find(|n| {
                n.group_id == Some(id)
                    && self.active().pool_part(n.id).is_some_and(|p| p.pool == id)
            }) {
                self.cursor.nodes[0] = lane.id;
            }
        } else if self.shape(id).is_none() && self.empty_inner_pool(parent) {
            self.cursor.nodes[0] = parent;
        }
    }

    /// What a press on a pool or a lane selects, and what a click without a
    /// drag goes on to: first the pool, then the lane, and in a pool in a pool
    /// one more step each time.
    pub(super) fn pool_pick(&self, hit: u64, shift: bool) -> Option<(u64, Option<u64>)> {
        let page = self.active();
        let path = page.pool_path(hit);
        let whole = (page.group_root(*path.first()?), None);
        let Some((id, _)) = self.chosen_lane().filter(|_| !shift) else {
            return Some(whole);
        };
        // As far as the way to the selected one goes along.
        let chosen = page.pool_path(id);
        let shared = path.iter().zip(&chosen).take_while(|(a, b)| a == b).count();
        if shared == 0 {
            return Some(whole);
        }
        Some(if shared == chosen.len() {
            (id, path.get(shared).copied())
        } else {
            (path.get(shared).copied().unwrap_or(path[shared - 1]), None)
        })
    }

    /// A key on a pool or a lane. None when the key is not about it.
    pub(super) fn pool_key(&mut self, key: Nav, rtl: bool) -> Result<Option<bool>> {
        let Some((id, part)) = self.chosen_lane() else {
            return Ok(None);
        };
        let page = self.active();
        let in_reading = |pool: u64, down: bool| {
            let mut lanes = page.pool_lanes(pool);
            if rtl && !down {
                lanes.reverse();
            }
            lanes
        };
        let lanes = in_reading(part.pool, part.down);
        // A lane can be a pool with lanes of its own.
        let inner = page.pool_lanes(id).first().copied();
        let inner = inner.and_then(|lane| page.pool_part(lane));
        let next = match (key, part.lane) {
            (Nav::Accept, _) if self.is_shut(id) => None,
            (Nav::Accept, Some(_)) if inner.is_some() => {
                inner.and_then(|p| in_reading(p.pool, p.down).first().copied())
            }
            (Nav::Accept, None) => lanes.first().copied(),
            // Into the lane: the first shape in it.
            (Nav::Accept, Some(lane)) => {
                let open: std::collections::HashSet<_> = page.selectable().into_iter().collect();
                self.in_order(rtl).into_iter().find(|id| {
                    open.contains(id)
                        && page
                            .nodes
                            .iter()
                            .any(|n| n.id == *id && n.group_id == Some(lane))
                })
            }
            (Nav::Next | Nav::Previous, Some(_)) => {
                let beside = |id: u64, part: PoolPart, by: isize| {
                    let lanes = in_reading(part.pool, part.down);
                    let at = lanes.iter().position(|v| *v == id)?;
                    lanes.get(at.checked_add_signed(by)?).copied()
                };
                if key == Nav::Previous {
                    beside(id, part, -1).or(Some(part.pool))
                } else {
                    // After the last lane of a pool in a lane comes the next lane
                    // of the pool around it.
                    let path = page.pool_path(id);
                    let next = path.iter().rev().find_map(|&id| {
                        let part = page.pool_part(id).filter(|p| p.lane.is_some())?;
                        beside(id, part, 1)
                    });
                    if next.is_none() {
                        // On to what comes after the pool.
                        let outer = path.first().copied().unwrap_or(part.pool);
                        self.cursor.nodes = vec![page.group_root(outer)];
                        return Ok(None);
                    }
                    next
                }
            }
            (Nav::Up | Nav::Down | Nav::Left | Nav::Right, Some(lane)) => {
                if part.down == matches!(key, Nav::Up | Nav::Down) {
                    let on = matches!(key, Nav::Down | Nav::Right);
                    self.session.nudge_lane(self.page, lane, on)?;
                }
                return Ok(Some(true));
            }
            _ => None,
        };
        Ok(next.map(|id| {
            self.choose_shape(id);
            true
        }))
    }

    fn choose_shape(&mut self, id: u64) {
        self.cursor = Cursor {
            nodes: vec![id],
            ..Default::default()
        };
    }

    /// Escape goes from the lane to its pool.
    pub(super) fn leave_lane(&mut self) -> bool {
        match self.chosen_lane() {
            Some((_, part)) if part.lane.is_some() => {
                self.cursor.nodes = vec![part.pool];
                true
            }
            _ => false,
        }
    }

    /// Right to left, new lanes side by side come on the left.
    fn grows_on(&self, part: PoolPart) -> bool {
        part.down || !self.rtl
    }

    /// The commands of the panel. False when no pool is selected.
    pub(super) fn lane_command(&mut self, cmd: Command) -> Result<bool> {
        let Some((id, part)) = self.chosen_lane() else {
            return Ok(false);
        };
        let page = self.page;
        let part = if cmd == Command::RowAdd {
            self.active().lane_target(id).context("pool")?
        } else {
            part
        };
        let lanes = self.active().pool_lanes(part.pool);
        match cmd {
            Command::RowAdd => {
                let n = lanes.len() + 1;
                let name = if self.rtl {
                    format!("المسار {n}")
                } else {
                    format!("Lane {n}")
                };
                let on = self.grows_on(part);
                let new = self.session.add_lane(page, id, on, &name)?;
                self.choose_shape(new);
            }
            Command::RowRemove => {
                let lane = part.lane.context("select a lane")?;
                let at = lanes.iter().position(|v| *v == lane).context("lane")?;
                self.session.remove_selection(page, &[lane])?;
                let near = lanes.get(at + 1).or(at.checked_sub(1).map(|i| &lanes[i]));
                self.choose_shape(near.copied().unwrap_or(part.pool));
            }
            _ => {
                let lane = part.lane.context("select a lane")?;
                self.session
                    .nudge_lane(page, lane, cmd == Command::RowDown)?;
            }
        }
        Ok(true)
    }

    /// The lane to go on with when the selected one goes.
    pub(super) fn next_lane(&self) -> Option<u64> {
        let (id, part) = self.chosen_lane()?;
        let lanes = self.active().pool_lanes(part.pool);
        let at = lanes.iter().position(|v| *v == id)?;
        let near = lanes.get(at + 1).or(at.checked_sub(1).map(|i| &lanes[i]));
        Some(near.copied().unwrap_or(part.pool))
    }

    /// Paste lanes in the selected pool, if the copy is made of such lanes.
    pub(super) fn paste_in_pool(&mut self, copied: &DiagramPage) -> Result<bool> {
        let Some((id, _)) = self.chosen_lane() else {
            return Ok(false);
        };
        let made = self.session.paste_in_pool(self.page, id, copied)?;
        if let Some(id) = made {
            self.choose_shape(id);
        }
        Ok(made.is_some())
    }

    /// Alt and a drag copy the lane to where it is let go.
    pub(super) fn drop_lane_copy(&mut self, by: Point) -> Result<bool> {
        let Some((id, _)) = self.chosen_lane().filter(|(_, p)| p.lane.is_some()) else {
            return Ok(false);
        };
        let lane = self.session.copy_lane(self.page, id, Some(by))?;
        self.cursor.nodes = vec![lane];
        Ok(true)
    }

    /// Another lane with the same shapes after it.
    pub(super) fn duplicate_lane(&mut self) -> Result<Option<u64>> {
        match self.chosen_lane() {
            Some((id, part)) if part.lane.is_some() => {
                self.session.copy_lane(self.page, id, None).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// What the panel says about the selected pool or lane.
    pub(super) fn pool_selection(&self, s: &mut Selection) {
        let Some((_, part)) = self.chosen_lane() else {
            return;
        };
        let lanes = self.active().pool_lanes(part.pool);
        s.table = if part.lane.is_some() { 5 } else { 4 };
        s.sideways = !part.down;
        s.can_add_row = !self.is_shut(part.pool);
        if let Some(at) = part.lane.and_then(|l| lanes.iter().position(|v| *v == l)) {
            s.can_remove_row = true;
            s.can_raise_row = at > 0;
            s.can_lower_row = at + 1 < lanes.len();
            // It stays straight in its pool, where that puts it.
            s.placed = true;
            s.can_flip = false;
            s.can_turn = false;
        }
    }

    pub(super) fn describe_lane(&self, rtl: bool) -> Option<String> {
        let (id, part) = self.chosen_lane()?;
        let label = &self.shape(id)?.label;
        let words = label.split_whitespace().collect::<Vec<_>>().join(" ");
        let name = if words.is_empty() {
            String::new()
        } else {
            format!(" «\u{2068}{words}\u{2069}»")
        };
        let mut lanes = self.active().pool_lanes(part.pool);
        let count = lanes.len();
        if part.lane.is_none() {
            return Some(if rtl {
                format!("مجموعة مسارات{name}، عدد المسارات: {count}")
            } else {
                format!("Pool{name}, lanes: {count}")
            });
        }
        if rtl && !part.down {
            lanes.reverse();
        }
        let at = lanes.iter().position(|v| *v == id)? + 1;
        Some(if rtl {
            format!("المسار {at} من {count}{name}")
        } else {
            format!("Lane {at} of {count}{name}")
        })
    }

    /// Put a new pool with three lanes around the middle of this box.
    pub(super) fn place_pool(&mut self, ui: &EditorWindow, b: Box2, down: bool) -> Result<u64> {
        let rtl = ui.get_rtl();
        let lanes = if rtl {
            ["المسار 1", "المسار 2", "المسار 3"]
        } else {
            ["Lane 1", "Lane 2", "Lane 3"]
        };
        let (w, h) = new_pool_size(lanes.len(), down);
        let (x, y) = b.center();
        self.session.insert_pool(
            self.page,
            ui.get_layer() as usize,
            (x - w / 2., y - h / 2.),
            &PoolText {
                title: if rtl { "العملية" } else { "Process" },
                lanes: &lanes,
                down,
                rtl,
            },
        )
    }

    /// While a shape is dragged: the frame or lane that it would become a part of.
    pub(super) fn show_landing(&self, ui: &EditorWindow, by: Point) {
        let page = self.active();
        let place = match self.cursor.nodes[..] {
            [id] => page.landing(id, by),
            _ => None,
        };
        ui.set_landing(place.map_or_else(Default::default, |b| box_view(b, 0.)));
    }
}
