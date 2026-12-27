// SPDX-License-Identifier: MPL-2.0
//! Locked, hidden and folded shapes by hand: picking what is locked, and the
//! commands that change these states.
use super::*;
use std::collections::{HashMap, HashSet};

impl Editor {
    /// Is this shape folded? Nothing in it can be reached then.
    pub(super) fn is_shut(&self, id: u64) -> bool {
        self.active().folding(id) == Some(true)
    }

    /// The locked line at this place, or the one whose label is there.
    pub(super) fn fixed_line(&mut self, p: Point, reach: f32) -> Option<u64> {
        let label = self.near_label(p, reach, true).map(|(id, _)| id);
        label.or_else(|| self.near_line(p, reach, true).map(|(id, _)| id))
    }

    /// The locked shape or line at this place, to unlock it.
    pub(super) fn fixed_at(&mut self, p: Point, reach: f32) -> Option<u64> {
        let line = self.fixed_line(p, reach);
        let page = self.active();
        line.and_then(|id| page.lock_of(id))
            .or_else(|| page.locked_at(p.0, p.1))
    }

    /// Something locked is selected only while nothing else is, and while it is
    /// locked and seen.
    pub(super) fn check_fixed(&mut self) {
        if self.cursor.fixed.is_empty() {
            return;
        }
        if !self.cursor.nodes.is_empty() || self.cursor.edge.is_some() {
            self.cursor.fixed.clear();
            return;
        }
        let locked: HashSet<_> = self.active().locked_cells().into_iter().collect();
        self.cursor.fixed.retain(|id| locked.contains(id));
    }

    /// The boxes around the locked shapes and lines that are selected.
    pub(super) fn fixed_boxes(&mut self) -> Vec<BoxView> {
        if self.cursor.fixed.is_empty() {
            return Vec::new();
        }
        self.trace();
        let around = |points: &[Point]| {
            let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for (x, y) in points {
                (l, t, r, b) = (l.min(*x), t.min(*y), r.max(*x), b.max(*y));
            }
            Box2::new(l, t, r - l, b - t)
        };
        let shapes: HashMap<_, _> = self.active().nodes.iter().map(|n| (n.id, n)).collect();
        let routes: HashMap<_, _> = self
            .lines
            .iter()
            .flat_map(|(_, routes, _)| routes.iter())
            .filter(|r| !r.points.is_empty())
            .map(|r| (r.id, r))
            .collect();
        let ids = self.cursor.fixed.iter();
        ids.filter_map(|id| match shapes.get(id) {
            Some(n) if n.is_official_logo() => Some(box_view(n.bounds, 0.)),
            Some(n) => Some(box_view(n.bounds, n.rotation_deg)),
            None => {
                let route = routes.get(id)?;
                Some(box_view(around(&route.points), 0.))
            }
        })
        .collect()
    }

    /// What the panel says about the state of what is selected.
    pub(super) fn state_selection(&self, s: &mut Selection) {
        let page = self.active();
        s.locked = match self.cursor.fixed[..] {
            [] => 0,
            [id] if self.shape(id).is_some() => 1,
            [_] => 2,
            _ => 3,
        };
        if let ([id], None) = (&self.cursor.nodes[..], self.cursor.edge) {
            let folding = page.folding(*id);
            s.can_fold = folding.is_some();
            s.folded = folding == Some(true);
        }
    }

    pub(super) fn state_command(&mut self, cmd: Command) -> Result<()> {
        let page = self.page;
        match cmd {
            Command::Lock if !self.cursor.fixed.is_empty() => {
                let ids = std::mem::take(&mut self.cursor.fixed);
                self.session.lock(page, &ids, &ids, false)?;
                self.select_these(ids);
            }
            Command::Lock => {
                let (nodes, lines) = (self.cursor.nodes.clone(), self.chosen());
                self.session.lock(page, &nodes, &lines, true)?;
                self.cursor = Cursor {
                    fixed: nodes.into_iter().chain(lines).collect(),
                    ..Default::default()
                };
            }
            Command::UnlockAll => {
                let ids = self.active().locked_cells();
                self.session.lock(page, &ids, &ids, false)?;
                self.select_these(ids);
            }
            Command::Hide => {
                let lines = self.chosen();
                self.session.hide(page, &self.cursor.nodes, &lines)?;
                self.cursor = Cursor::default();
            }
            Command::ShowHidden => {
                let before: HashSet<_> = self.active().selectable().into_iter().collect();
                self.session.show_hidden(page)?;
                let mut now = self.active().selectable();
                now.retain(|id| !before.contains(id));
                self.select_these(now);
            }
            _ => {
                let [id] = self.cursor.nodes[..] else {
                    bail!("select one shape");
                };
                let folded = self.active().folding(id).context("cannot fold this")?;
                self.session.fold(page, id, !folded)?;
            }
        }
        tracing::debug!(
            ?cmd,
            page,
            selected = self.cursor.nodes.len(),
            "changed diagram cell state"
        );
        Ok(())
    }

    /// Open the folded container with this sign, and select it.
    pub(super) fn open_sign(&mut self, index: i32) -> Result<()> {
        let signs = self.active().fold_signs();
        let sign = signs.get(usize::try_from(index)?).context("no sign")?;
        ensure!(sign.opens, "cannot unfold this");
        self.cursor = Cursor {
            nodes: vec![sign.id],
            ..Default::default()
        };
        self.state_command(Command::Fold)
    }

    /// Select these shapes, or these lines if there are no shapes.
    pub(super) fn select_these(&mut self, ids: Vec<u64>) {
        let open: HashSet<_> = self.active().selectable().into_iter().collect();
        let shapes: Vec<u64> = ids.iter().copied().filter(|id| open.contains(id)).collect();
        if shapes.is_empty() {
            let lines: HashSet<_> = self.active().open_lines().into_iter().collect();
            self.choose(ids.into_iter().filter(|id| lines.contains(id)));
        } else {
            self.cursor = Cursor {
                nodes: shapes,
                ..Default::default()
            };
        }
    }

    /// The locked selection in words. `name` gives the words for a shape.
    pub(super) fn describe_fixed(&self, rtl: bool, name: impl Fn(u64) -> String) -> Option<String> {
        Some(match (&self.cursor.fixed[..], rtl) {
            ([], _) => return None,
            ([id], true) if self.shape(*id).is_some() => format!("شكل مقفل {}", name(*id)),
            ([id], false) if self.shape(*id).is_some() => format!("Locked shape {}", name(*id)),
            ([_], true) => "موصل مقفل".into(),
            ([_], false) => "Locked connector".into(),
            (ids, true) => format!("العناصر المقفلة المحددة: {}", ids.len()),
            (ids, false) => format!("{} locked items selected", ids.len()),
        })
    }

    /// What follows the name of a folded shape.
    pub(super) fn folded_words(&self, rtl: bool) -> &'static str {
        match self.cursor.nodes[..] {
            [id] if self.active().folding(id) == Some(true) => {
                if rtl {
                    "، مطوي"
                } else {
                    ", folded"
                }
            }
            _ => "",
        }
    }
}
