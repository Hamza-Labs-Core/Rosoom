// SPDX-License-Identifier: MPL-2.0
//! Groups without a size of their own (`transparentBounds=1` in draw.io). Each
//! is as large as what is in it. Its place in the file is only the origin that
//! what is in it is measured from, and need not be a corner of its box.
use super::{DiagramNode, DiagramPage, MAX_COORD, Movement};
use crate::Box2;
use std::{cmp::Reverse, collections::HashMap, hash::Hash, iter::successors};

/// Less than this is only another way to round the same place.
const NEAR: f32 = 0.01;

/// Where such a group is measured from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fit {
    /// The origin on the page, when the corner of the box was at `at`. Moving
    /// the box takes it along, and moving it back gives exactly the old one.
    origin: (f32, f32),
    at: (f32, f32),
    /// The space around what is in it: above, right, below and left.
    room: [f32; 4],
}

impl Fit {
    pub(crate) fn new(origin: (f32, f32), room: [f32; 4]) -> Self {
        Self {
            origin,
            at: origin,
            room,
        }
    }

    pub(crate) fn origin(&self) -> (f32, f32) {
        self.origin
    }

    /// `groupPadding` of a style: one to four numbers, in the order of CSS.
    pub(crate) fn room(said: Option<&str>) -> [f32; 4] {
        let numbers: Vec<f32> = said
            .unwrap_or_default()
            .split_whitespace()
            .map(|v| v.parse::<f32>().unwrap_or(0.))
            .map(|v| if v.is_finite() { v } else { 0. })
            .map(|v| v.clamp(0., MAX_COORD))
            .collect();
        match numbers[..] {
            [] => [0.; 4],
            [all] => [all; 4],
            [n, e] => [n, e, n, e],
            [n, e, s] => [n, e, s, e],
            [n, e, s, w, ..] => [n, e, s, w],
        }
    }

    /// What this style of the group has yet to say about its box.
    pub(crate) fn unsaid(&self, said: &str) -> String {
        let mut style = String::new();
        if super::style_value(said, "transparentBounds") != Some("1") {
            style.push_str("transparentBounds=1;");
        }
        if self.room != [0.; 4] && super::style_value(said, "groupPadding").is_none() {
            let [n, e, s, w] = self.room;
            style.push_str(&format!("groupPadding={n} {e} {s} {w};"));
        }
        style
    }

    fn around(&self, inside: Option<Box2>, (x, y): (f32, f32)) -> Box2 {
        let Some(b) = inside else {
            return Box2::new(x, y, 1., 1.);
        };
        let [n, e, s, w] = self.room;
        Box2::new(
            b.x - w,
            b.y - n,
            (b.w + w + e).clamp(1., MAX_COORD),
            (b.h + n + s).clamp(1., MAX_COORD),
        )
    }

    /// The part of its box for what is in it, if there is one.
    fn within(&self, b: Box2) -> Option<Box2> {
        let [n, e, s, w] = self.room;
        let inner = Box2::new(b.x + w, b.y + n, b.w - w - e, b.h - n - s);
        (inner.w >= 1. && inner.h >= 1.).then_some(inner)
    }
}

fn union(a: Box2, b: Box2) -> Box2 {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (right, bottom) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Box2::new(x, y, right - x, bottom - y)
}

/// The boxes of these groups, each with what it is in. `parts` are the places
/// of all else, each with the group that it is in.
pub(crate) fn boxes<K: Copy + Eq + Hash>(
    groups: &[(K, Option<K>, Fit)],
    parts: impl IntoIterator<Item = (K, Box2)>,
) -> HashMap<K, Box2> {
    let mut inside: HashMap<K, Option<Box2>> = groups.iter().map(|g| (g.0, None)).collect();
    let add = |inside: &mut HashMap<K, Option<Box2>>, holder: K, b: Box2| {
        if let Some(all) = inside.get_mut(&holder) {
            *all = Some(all.map_or(b, |all| union(all, b)));
        }
    };
    for (holder, b) in parts {
        add(&mut inside, holder, b);
    }
    let up: HashMap<K, K> = groups
        .iter()
        .filter_map(|(id, holder, _)| Some((*id, (*holder)?)))
        .filter(|(id, holder)| id != holder && inside.contains_key(holder))
        .collect();
    // The innermost first.
    let mut order: Vec<_> = groups.iter().collect();
    order
        .sort_by_key(|(id, ..)| Reverse(successors(up.get(id), |id| up.get(*id)).take(64).count()));
    let mut found = HashMap::with_capacity(groups.len());
    for (id, _, fit) in order {
        let own = inside.get(id).copied().flatten();
        let b = fit.around(own, fit.origin);
        found.insert(*id, b);
        // An empty one takes no room.
        if own.is_some()
            && let Some(holder) = up.get(id)
        {
            add(&mut inside, *holder, b);
        }
    }
    found
}

impl DiagramNode {
    /// What the places of the shapes in it are measured from in the file. For
    /// a group without a size, only the corner counts.
    pub(crate) fn base(&self) -> Box2 {
        let Some(fit) = &self.fit else {
            return self.bounds;
        };
        let (x, y) = (self.bounds.x - fit.at.0, self.bounds.y - fit.at.1);
        Box2::new(fit.origin.0 + x, fit.origin.1 + y, 1., 1.)
    }

    /// Put its box here, and keep its origin.
    pub(crate) fn fit_to(&mut self, b: Box2) {
        let base = self.base();
        if let Some(fit) = &mut self.fit {
            fit.origin = (base.x, base.y);
            fit.at = (b.x, b.y);
        }
        self.bounds = b;
    }

    /// Its box, as it is with the origin that it has now.
    pub(crate) fn settle_at(&mut self, b: Box2) {
        if let Some(fit) = &mut self.fit {
            fit.at = (b.x, b.y);
        }
        self.bounds = b;
    }

    /// Put its box and its origin here.
    pub(super) fn rebase(&mut self, b: Box2, origin: (f32, f32)) {
        if let Some(fit) = &mut self.fit {
            fit.origin = origin;
            fit.at = (b.x, b.y);
        }
        self.bounds = b;
    }
}

impl DiagramPage {
    /// The groups without a size that are not as large as what is in them, and
    /// where they should be.
    pub(super) fn misfits(&self) -> Vec<(usize, Box2)> {
        // Every edit asks for this, and most pages have no such group.
        let groups: Vec<_> = self
            .nodes
            .iter()
            .filter_map(|n| {
                let (fit, base) = (n.fit.as_deref()?, n.base());
                Some((n.id, n.group_id, Fit::new((base.x, base.y), fit.room)))
            })
            .collect();
        if groups.is_empty() {
            return Vec::new();
        }
        let shapes = self.nodes.iter().filter(|n| n.fit.is_none());
        let shapes = shapes.filter_map(|n| Some((n.group_id?, n.bounds)));
        let lines = self.edges.iter().filter_map(|e| Some((e.group_id?, e)));
        let points = lines.flat_map(|(holder, e)| {
            let free = [
                e.from_point.filter(|_| e.from_node.is_none()),
                e.to_point.filter(|_| e.to_node.is_none()),
            ];
            points(e.waypoints.iter().copied(), free).map(move |b| (holder, b))
        });
        let boxes = boxes(&groups, shapes.chain(points));
        let near = |a: Box2, b: Box2| {
            [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)]
                .iter()
                .all(|(a, b)| (a - b).abs() < NEAR)
        };
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.fit.is_some())
            .filter_map(|(i, n)| Some((i, *boxes.get(&n.id)?)))
            .filter(|(i, b)| !near(self.nodes[*i].bounds, *b))
            .collect()
    }

    /// Whether something of this move is, or was, in a group without a size, at
    /// any depth. Only such a move can leave a misfit.
    pub(super) fn is_in_fitted(&self, movement: &Movement) -> bool {
        if movement.nodes.len() > 64 || movement.edges.iter().any(|(_, e)| e.group_id.is_some()) {
            return self.nodes.iter().any(|n| n.fit.is_some());
        }
        let mut last = None;
        movement.nodes.iter().any(|(at, _, old, _)| {
            let holders = [*old, self.nodes[*at].group_id];
            holders
                .into_iter()
                .flatten()
                .any(|holder| last.replace(holder) != Some(holder) && self.has_fitted(holder, *at))
        })
    }

    /// Whether this holder is a group without a size, or in one. What it holds
    /// is at `at`.
    fn has_fitted(&self, mut holder: u64, mut at: usize) -> bool {
        for _ in 0..64 {
            // It comes before what it holds, and is mostly close by.
            let before = self.nodes[..at].iter().rposition(|n| n.id == holder);
            let any = || self.nodes.iter().position(|n| n.id == holder);
            let Some(found) = before.or_else(any) else {
                return false;
            };
            if self.nodes[found].fit.is_some() {
                return true;
            }
            let Some(next) = self.nodes[found].group_id else {
                return false;
            };
            (holder, at) = (next, found);
        }
        true
    }

    /// Make every group without a size as large as what is in it. Gives those
    /// that changed.
    pub(crate) fn fit_groups(&mut self) -> Vec<u64> {
        let changes = self.misfits();
        changes
            .into_iter()
            .map(|(i, b)| {
                self.nodes[i].fit_to(b);
                self.nodes[i].id
            })
            .collect()
    }

    /// The same, and the automatic connectors at those groups follow.
    pub(super) fn refit(&mut self) {
        self.settle(&[]);
    }

    /// Give a group without a size another box: what is in it grows with it.
    pub(super) fn stretch(&mut self, id: u64, next: Box2) -> anyhow::Result<()> {
        let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) else {
            return Ok(());
        };
        let Some(fit) = n.fit.as_deref().copied() else {
            return Ok(());
        };
        // It is at its new corner already.
        let base = n.base();
        let (old, new) = fit
            .within(n.bounds)
            .zip(fit.within(next))
            .unwrap_or((n.bounds, next));
        let origin = (
            new.x + (base.x - old.x) * new.w / old.w,
            new.y + (base.y - old.y) * new.h / old.h,
        );
        n.rebase(next, origin);
        n.local_position = None;
        self.scale_contents(id, old, new)
    }
}

/// The bends and free ends of a connector in the file, as places without a size.
pub(crate) fn points(
    bends: impl Iterator<Item = (f32, f32)>,
    free: [Option<(f32, f32)>; 2],
) -> impl Iterator<Item = Box2> {
    bends
        .chain(free.into_iter().flatten())
        .map(|(x, y)| Box2::new(x, y, 0., 0.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_space_in_a_group_is_read_like_css() {
        for (said, room) in [
            (None, [0.; 4]),
            (Some("7"), [7.; 4]),
            (Some("1 2"), [1., 2., 1., 2.]),
            (Some("1 2 3"), [1., 2., 3., 2.]),
            (Some("1 2 3 4"), [1., 2., 3., 4.]),
            (Some("-1 NaN x 5"), [0., 0., 0., 5.]),
        ] {
            assert_eq!(Fit::room(said), room, "{said:?}");
        }
    }

    #[test]
    fn groups_in_each_other_and_in_a_ring_have_a_box() {
        let fit = Fit::new((5., 5.), [0.; 4]);
        // The outer one comes first, and an empty one takes no room.
        let groups = [
            (1, None, fit),
            (2, Some(1), fit),
            (3, Some(2), fit),
            (4, Some(1), fit),
        ];
        let found = boxes(
            &groups,
            [
                (3, Box2::new(50., 60., 10., 20.)),
                (9, Box2::new(0., 0., 1., 1.)),
            ],
        );
        for id in 1..=3 {
            assert_eq!(found[&id], Box2::new(50., 60., 10., 20.), "{id}");
        }
        assert_eq!(found[&4], Box2::new(5., 5., 1., 1.));
        let ring = [(1, Some(2), fit), (2, Some(1), fit), (3, Some(3), fit)];
        assert_eq!(boxes(&ring, []).len(), 3);
    }

    #[test]
    fn a_box_that_moves_and_comes_back_has_the_same_origin() {
        let mut page = super::super::DiagramSession::new_blank(800., 600.).unwrap();
        let id = page
            .add_node(
                0,
                super::super::NodeKind::Rectangle,
                Box2::new(0.1, 0.7, 9., 9.),
                "",
            )
            .unwrap();
        let mut n = page.pages()[0]
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .clone();
        n.fit = Some(Box::new(Fit::new((33.3, 7.7), [0.; 4])));
        n.settle_at(n.bounds);
        n.fit_to(Box2::new(41.13, 9.9, 20., 20.));
        let base = n.base();
        assert_eq!((base.x, base.y), (33.3, 7.7));
        let old = n.bounds;
        n.bounds.x += 1000.3;
        assert!((n.base().x - 1033.6).abs() < 0.01);
        n.bounds = old;
        assert_eq!(n.base(), base);
    }
}
