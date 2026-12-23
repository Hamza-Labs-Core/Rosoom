// SPDX-License-Identifier: MPL-2.0
//! Smart guides: edges and centres on one line, equal gaps in a row or a
//! column, and equal sizes. They pull a shape while it is moved or resized.
use super::{Drag, Editor, EditorWindow, Measure, Point, box_view, grid_step, model};
use rosoom_core::Box2;

/// How far a guide pulls, in pixels of the screen.
const PULL: f32 = 5.;

/// Start, length, and the same across: a box along one direction.
#[derive(Clone, Copy)]
struct Bar {
    at: f32,
    len: f32,
    side: f32,
    wide: f32,
}

impl Bar {
    fn of(b: Box2, down: bool) -> Self {
        let [at, len, side, wide] = if down {
            [b.y, b.h, b.x, b.w]
        } else {
            [b.x, b.w, b.y, b.h]
        };
        Self {
            at,
            len,
            side,
            wide,
        }
    }
    fn end(self) -> f32 {
        self.at + self.len
    }
    fn beside(self, o: Self) -> bool {
        self.side < o.side + o.wide && o.side < self.side + self.wide
    }
}

/// The neighbours in the row of a shape: two before it and two after it.
struct Row {
    before: Option<Bar>,
    further_before: Option<Bar>,
    after: Option<Bar>,
    further_after: Option<Bar>,
}

impl Row {
    /// `row` has the shapes that are beside `b`.
    fn of(b: Bar, row: &[Bar]) -> Self {
        let middle = b.at + b.len / 2.;
        let bars = || row.iter().copied();
        let last = |limit: f32| {
            bars()
                .filter(|o| o.end() <= limit)
                .max_by(|a, b| a.end().total_cmp(&b.end()))
        };
        let first = |limit: f32| {
            bars()
                .filter(|o| o.at >= limit)
                .min_by(|a, b| a.at.total_cmp(&b.at))
        };
        let (before, after) = (last(middle), first(middle));
        Self {
            further_before: before.and_then(|o| last(o.at)),
            further_after: after.and_then(|o| first(o.end())),
            before,
            after,
        }
    }

    /// The places where the gaps would be equal.
    fn places(&self, len: f32) -> [Option<f32>; 3] {
        let even = |a: Option<Bar>, b: Option<Bar>| Some((a?, b?)).filter(|(a, b)| b.at > a.end());
        [
            even(self.before, self.after)
                .filter(|(a, b)| b.at - a.end() > len)
                .map(|(a, b)| (a.end() + b.at - len) / 2.),
            even(self.further_before, self.before).map(|(a, b)| b.end() + b.at - a.end()),
            even(self.after, self.further_after).map(|(a, b)| a.at - (b.at - a.end()) - len),
        ]
    }

    /// The gaps that are equal while the shape is at `b`.
    fn gaps(&self, b: Bar, down: bool) -> Vec<Measure> {
        let mut pairs = Vec::new();
        for (place, held) in self.places(b.len).into_iter().zip([
            [self.before.map(|a| (a, b)), self.after.map(|c| (b, c))],
            [
                self.further_before.zip(self.before),
                self.before.map(|a| (a, b)),
            ],
            [
                self.after.map(|c| (b, c)),
                self.after.zip(self.further_after),
            ],
        ]) {
            if place.is_some_and(|p| (p - b.at).abs() < 0.01) {
                pairs.extend(held.into_iter().flatten());
            }
        }
        let mut out: Vec<Measure> = Vec::new();
        for (a, c) in pairs {
            // Where both can be seen, or else beside the first.
            let (from, to) = (a.side.max(c.side), (a.side + a.wide).min(c.side + c.wide));
            let side = if from < to {
                (from + to) / 2.
            } else {
                a.side + a.wide / 2.
            };
            let gap = measure(a.end(), side, c.at - a.end(), down);
            if !out.contains(&gap) {
                out.push(gap);
            }
        }
        out
    }
}

fn measure(at: f32, side: f32, length: f32, down: bool) -> Measure {
    let (left, top) = if down { (side, at) } else { (at, side) };
    Measure {
        left,
        top,
        length,
        down,
    }
}

/// Where a drag ends with the guides, and what they show there.
#[derive(Default)]
pub(super) struct Found {
    pub b: Box2,
    lines: [Option<(f32, Box2)>; 2],
    measures: Vec<Measure>,
}

fn stops(b: Bar) -> [f32; 3] {
    [b.at, b.at + b.len / 2., b.end()]
}

pub(super) fn moved(mut b: Box2, others: &[Box2], pull: f32) -> Found {
    let mut lines = [None; 2];
    let mut rows = Vec::with_capacity(2);
    let mut by = [0.; 2];
    for down in [false, true] {
        let i = usize::from(down);
        let own = Bar::of(b, down);
        let mut best = pull;
        let mut row = Vec::new();
        for o in others {
            let bar = Bar::of(*o, down);
            if bar.beside(own) {
                row.push(bar);
            }
            // Too far away for any of its lines.
            if bar.at > own.end() + pull || bar.end() < own.at - pull {
                continue;
            }
            for to in stops(bar) {
                for from in stops(own) {
                    if (to - from).abs() < best {
                        best = (to - from).abs();
                        by[i] = to - from;
                        lines[i] = Some((to, *o));
                    }
                }
            }
        }
        let row = Row::of(own, &row);
        for place in row.places(own.len).into_iter().flatten() {
            if (place - own.at).abs() < best {
                best = (place - own.at).abs();
                by[i] = place - own.at;
                lines[i] = None;
            }
        }
        rows.push(row);
    }
    b.x += by[0];
    b.y += by[1];
    let measures = [false, true]
        .into_iter()
        .flat_map(|down| rows[usize::from(down)].gaps(Bar::of(b, down), down))
        .collect();
    Found { b, lines, measures }
}

pub(super) fn resized(d: &Drag, mut b: Box2, others: &[Box2], pull: f32) -> Found {
    let hands = [d.handle.0, d.handle.1];
    // What each side wants: how far, a line to show, or a shape of that size.
    type Want = (f32, Option<(f32, Box2)>, Option<Box2>);
    let mut want: [Option<Want>; 2] = [None; 2];
    for down in [false, true] {
        let i = usize::from(down);
        if hands[i] == 0. {
            continue;
        }
        let own = Bar::of(b, down);
        let edge = if hands[i] > 0. { own.end() } else { own.at };
        let mut best = pull;
        for o in others {
            let bar = Bar::of(*o, down);
            for to in stops(bar) {
                if (to - edge).abs() < best {
                    best = (to - edge).abs();
                    want[i] = Some(((to - edge) * hands[i], Some((to, *o)), None));
                }
            }
            if (bar.len - own.len).abs() < best {
                best = (bar.len - own.len).abs();
                want[i] = Some((bar.len - own.len, None, Some(*o)));
            }
        }
    }
    let size = |i: usize| if i == 0 { b.w } else { b.h };
    let mut new = [0, 1].map(|i| (size(i) + want[i].map_or(0., |w| w.0)).max(8.));
    if d.even {
        // Only the nearer guide can be met without changing the proportions.
        let by = [0, 1].map(|i| want[i].map_or(f32::INFINITY, |w| w.0.abs()));
        let lead = usize::from(by[1] < by[0]);
        if want[lead].is_none() || b.w <= 0. || b.h <= 0. {
            return Found {
                b,
                ..Default::default()
            };
        }
        want[1 - lead] = None;
        let scale = new[lead] / size(lead);
        new = [b.w * scale, b.h * scale];
    }
    let place = |at: f32, old: f32, new: f32, hand: f32| {
        if hand > 0. {
            at
        } else if hand < 0. {
            at + old - new
        } else {
            at + (old - new) / 2.
        }
    };
    b = Box2::new(
        place(b.x, b.w, new[0], hands[0]),
        place(b.y, b.h, new[1], hands[1]),
        new[0],
        new[1],
    );
    let mut found = Found {
        b,
        ..Default::default()
    };
    for down in [false, true] {
        let i = usize::from(down);
        let Some((_, line, same)) = want[i] else {
            continue;
        };
        found.lines[i] = line;
        if let Some(o) = same {
            for bar in [Bar::of(b, down), Bar::of(o, down)] {
                let side = bar.side + bar.wide / 2.;
                found.measures.push(measure(bar.at, side, bar.len, down));
            }
        }
    }
    found
}

impl Editor {
    /// The other shapes that can be seen, as they are seen.
    fn bystanders(&self) -> Vec<Box2> {
        let page = self.active();
        let mut own: std::collections::HashSet<u64> = self.cursor.nodes.iter().copied().collect();
        // What a moving shape holds moves with it.
        loop {
            let inside: Vec<u64> = page
                .nodes
                .iter()
                .filter(|n| n.group_id.is_some_and(|g| own.contains(&g)) && !own.contains(&n.id))
                .map(|n| n.id)
                .collect();
            if inside.is_empty() {
                break;
            }
            own.extend(inside);
        }
        page.nodes
            .iter()
            .filter(|n| !own.contains(&n.id) && !page.layers[n.layer].hidden)
            .map(|n| n.seen_bounds())
            .collect()
    }

    /// Where the dragged shape goes, with the guides that hold it there shown.
    pub(super) fn guided(&self, ui: &EditorWindow, d: Drag, p: Point) -> Box2 {
        let b = d.preview(p, grid_step(ui));
        if !ui.get_guides() || d.origin == p {
            return b;
        }
        let moving = d.handle == (0., 0.);
        // The sides of a turned shape are on no level or upright line.
        if !moving && d.angle.abs() > 0.01 {
            return b;
        }
        let pull = PULL / ui.get_scale().max(0.05);
        let others = self.cursor.others.get_or_init(|| self.bystanders());
        let found = if moving {
            moved(b, others, pull)
        } else {
            resized(&d, b, others, pull)
        };
        let b = found.b;
        let reach = |line: Option<(f32, Box2)>| line.map_or(b, |(_, o)| o);
        let (v, h) = (reach(found.lines[0]), reach(found.lines[1]));
        let (left, top) = (b.x.min(h.x), b.y.min(v.y));
        ui.set_guide_span(box_view(
            Box2::new(
                left,
                top,
                (b.x + b.w).max(h.x + h.w) - left,
                (b.y + b.h).max(v.y + v.h) - top,
            ),
            0.,
        ));
        ui.set_guide_x(found.lines[0].map_or(super::NO_GUIDE, |l| l.0));
        ui.set_guide_y(found.lines[1].map_or(super::NO_GUIDE, |l| l.0));
        ui.set_measures(model(found.measures.into_iter()));
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Box2 {
        Box2::new(x, y, 100., 50.)
    }

    #[test]
    fn a_shape_stops_where_the_gaps_are_equal() {
        // In the middle of two, after two, and before two.
        let two = [at(0., 0.), at(400., 7.)];
        let found = moved(at(203., 16.), &two, 5.);
        assert_eq!(found.b, at(200., 16.));
        assert_eq!(found.lines[0], None);
        let lengths: Vec<f32> = found.measures.iter().map(|m| m.length).collect();
        assert_eq!(lengths, [100., 100.]);
        let near = [at(0., 0.), at(130., 7.)];
        assert_eq!(moved(at(257., 16.), &near, 5.).b.x, 260.);
        assert_eq!(moved(at(-127., 16.), &near, 5.).b.x, -130.);
        // Down as well, and not from another row.
        let column = [
            Box2::new(0., 0., 100., 50.),
            Box2::new(13., 80., 100., 50.),
            Box2::new(900., 171., 7., 3.),
        ];
        let found = moved(Box2::new(29., 163., 100., 50.), &column, 5.);
        assert_eq!(found.b.y, 160.);
        assert!(found.measures.iter().all(|m| m.down && m.length == 30.));
        assert_eq!(moved(at(500., 300.), &two, 5.).measures, []);
    }

    #[test]
    fn a_line_shows_when_it_is_nearer_than_an_even_gap() {
        let two = [at(0., 0.), at(402., 7.)];
        let found = moved(at(201., 1.), &two, 5.);
        assert_eq!(found.b, at(201., 0.));
        assert_eq!(found.lines[1].unwrap().0, 0.);
    }

    #[test]
    fn a_side_stops_at_a_line_or_at_the_size_of_another_shape() {
        let others = [Box2::new(0., 300., 160., 90.)];
        let b = Box2::new(200., 0., 100., 50.);
        let hand = |handle, even| Drag {
            origin: (0., 0.),
            bounds: b,
            angle: 0.,
            handle,
            even,
        };
        let right = resized(
            &hand((1., 0.), false),
            Box2::new(200., 0., 157., 50.),
            &others,
            5.,
        );
        assert_eq!(right.b, Box2::new(200., 0., 160., 50.));
        assert_eq!(right.measures.len(), 2);
        // The left side meets the right side of the other; the far side stays.
        let left = resized(
            &hand((-1., 0.), false),
            Box2::new(158., 0., 142., 50.),
            &others,
            5.,
        );
        assert_eq!(left.b, Box2::new(160., 0., 140., 50.));
        assert!(left.measures.is_empty() && left.lines[0].is_some());
        // With locked proportions one side leads.
        let even = resized(
            &hand((1., 1.), true),
            Box2::new(200., 0., 156., 78.),
            &others,
            5.,
        );
        assert!((even.b.w - 160.).abs() < 0.01 && (even.b.h - 80.).abs() < 0.01);
    }

    #[test]
    fn nothing_near_changes_nothing() {
        let b = at(10., 10.);
        let found = moved(b, &[], 5.);
        assert_eq!(found.b, b);
        assert!(found.measures.is_empty() && found.lines == [None; 2]);
    }
}
