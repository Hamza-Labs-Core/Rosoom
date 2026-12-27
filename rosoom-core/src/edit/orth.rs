// SPDX-License-Identifier: MPL-2.0
//! The way draw.io gives a right-angled line without bends, so a file from it
//! looks the same here. This follows `OrthConnector` and `SegmentConnector` of
//! draw.io's mxEdgeStyle.js, written again for Rosoom, and `LEGS` is a copy of
//! its table `routePatterns`:
//!
//! Copyright (c) 2006-2015, JGraph Holdings Ltd
//! Copyright (c) 2006-2015, draw.io AG
//! Licensed under the Apache License, Version 2.0, see
//! packaging/KUBERNETES-LICENSE.txt.
//!
//! Lines that Rosoom routes itself go another way, see `route.rs`.
use super::Box2;

type Point = (f32, f32);

/// How far draw.io leaves a shape before the first bend.
pub(crate) const JETTY: f32 = 10.;

const WEST: u8 = 1;
const NORTH: u8 = 2;
const SOUTH: u8 = 4;
const EAST: u8 = 8;
const ALL: u8 = 15;

/// One end of a line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tip {
    /// The box around its shape.
    pub body: Option<Box2>,
    /// The place it is fixed to. A free end finds one on its shape.
    pub at: Option<Point>,
    /// The sides of the shape that lines keep away from.
    pub barred: u8,
    pub jetty: f32,
}

/// The sides that the `portConstraint` of a shape takes away.
pub(crate) fn barred(value: Option<&str>) -> u8 {
    let Some(value) = value else { return 0 };
    let sides = [
        ("north", NORTH),
        ("west", WEST),
        ("south", SOUTH),
        ("east", EAST),
    ];
    let open = sides
        .iter()
        .filter(|(name, _)| value.contains(name))
        .fold(0, |open, (_, side)| open | side);
    ALL & !open
}

/// Apply the local direction and mirrors, then the rotation of the box.
/// At exactly 45 degrees mxUtils keeps the side, at 135 it reverses it.
pub(super) fn transform(mask: u8, turns: u8, flip: (bool, bool), angle: f32) -> u8 {
    let quadrant = match angle.rem_euclid(360.) {
        a if (135. ..=225.).contains(&a) => 2,
        a if a > 45. && a < 135. => 1,
        a if a > 225. && a < 315. => 3,
        _ => 0,
    };
    let sides = [WEST, NORTH, EAST, SOUTH];
    let mut out = 0;
    for (i, side) in sides.into_iter().enumerate() {
        if mask & side != 0 {
            let mut j = (i + usize::from(turns)) % 4;
            let mirrored = if level(sides[j]) { flip.0 } else { flip.1 };
            if mirrored {
                j += 2;
            }
            out |= sides[(j + quadrant) % 4];
        }
    }
    out
}

pub(super) fn allows(mask: u8, dir: super::PortDir) -> bool {
    let bit = match dir {
        super::PortDir::West => WEST,
        super::PortDir::East => EAST,
        super::PortDir::North => NORTH,
        super::PortDir::South => SOUTH,
    };
    mask & bit == 0
}

/// What `jettySize` says, for an end with or without an arrowhead.
pub(crate) fn jetty(value: Option<&str>, head: Option<f32>) -> f32 {
    match value {
        Some("auto") => head.map_or(2., |size| ((size + JETTY) / JETTY).ceil().max(2.)) * JETTY,
        Some(v) => v
            .parse()
            .ok()
            .filter(|v: &f32| v.is_finite())
            .map_or(JETTY, |v| v.clamp(-1000., 1000.)),
        None => JETTY,
    }
}

const fn opposite(side: u8) -> u8 {
    match side {
        WEST => EAST,
        EAST => WEST,
        NORTH => SOUTH,
        _ => NORTH,
    }
}

const fn level(side: u8) -> bool {
    side & (EAST | WEST) != 0
}

/// Where a leg goes. The lower bits are its direction: 1 left, 2 up, 4 down
/// and 8 right, as seen when the other shape is above and to the left.
type Leg = u16;
/// As far as this side of a shape, from the left one around to the bottom.
const LIMITS: Leg = 480;
/// As far as the middle of a shape, or half the room between the two.
const CENTER: Leg = 512;
const FROM: Leg = 1024;
const TO: Leg = 2048;

/// The legs for the side a line leaves from, then the side it arrives on. The
/// numbers of `routePatterns` in draw.io.
const LEGS: [[&[Leg]; 4]; 4] = [
    [
        &[513, 2308, 2081, 2562],
        &[513, 1090, 514, 2184, 2114, 2561],
        &[513, 1090, 514, 2564, 2184, 2562],
        &[513, 2308, 2561, 1090, 514, 2568, 2308],
    ],
    [
        &[514, 1057, 513, 2308, 2081, 2562],
        &[514, 2184, 2114, 2561],
        &[514, 2184, 2562, 1057, 513, 2564, 2184],
        &[514, 1057, 513, 2568, 2308, 2561],
    ],
    [
        &[1090, 514, 1057, 513, 2308, 2081, 2562],
        &[2114, 2561],
        &[1090, 2562, 1057, 513, 2564, 2184],
        &[1090, 514, 1057, 513, 2308, 2561, 2568],
    ],
    [
        &[2081, 2562],
        &[1057, 513, 1090, 514, 2184, 2114, 2561],
        &[1057, 513, 1090, 514, 2184, 2562, 2564],
        &[1057, 2561, 1090, 514, 2568, 2308],
    ],
];

/// The place of a side in the order left, top, right, bottom.
fn place(side: u8) -> usize {
    match side {
        WEST => 0,
        NORTH => 1,
        EAST => 2,
        _ => 3,
    }
}

/// Which side of a box a fixed place lies on.
fn side_of((x, y): Point, [bx, by, bw, bh]: [f64; 4]) -> u8 {
    let (x, y) = (f64::from(x) - bx, f64::from(y) - by);
    if y.abs() <= 1. {
        NORTH
    } else if (y - bh).abs() <= 1. {
        SOUTH
    } else if x.abs() <= 1. {
        WEST
    } else if (x - bw).abs() <= 1. {
        EAST
    } else {
        0
    }
}

/// The bends between two ends. Nothing where the line has no such route.
/// `segment` is the simpler rule: first level, then up or down.
pub(crate) fn bends(tips: [Tip; 2], segment: bool) -> Option<Vec<Point>> {
    let [a, b] = tips;
    let middle = |t: Tip| t.at.or(t.body.map(|b| b.center()));
    let (start, stop) = (middle(a)?, middle(b)?);
    let short = |(p, q): (Point, Point)| (q.0 - p.0).hypot(q.1 - p.1) < a.jetty + b.jetty;
    let route = if segment || a.at.zip(b.at).is_some_and(short) {
        let across = match (b.at, b.body) {
            (Some(at), _) => at.1 == start.1,
            (None, Some(r)) => (r.y..=r.y + r.h).contains(&start.1),
            _ => true,
        };
        let corner = (stop.0, start.1);
        let hidden =
            |t: Tip| t.at.is_none() && t.body.is_some_and(|r| r.contains(corner.0, corner.1));
        // A place between the two says how high a level line runs.
        let x = |t: Tip, right: bool| match t.body {
            Some(r) if t.at.is_none() => r.x + if right { r.w } else { 0. },
            _ => t.at.map_or(0., |at| at.0),
        };
        let on = stop.0 > start.0;
        let (from, to) = (x(a, on), x(b, !on));
        if across && (from < to) == on && (a.at.is_none() || b.at.is_none()) {
            return Some(vec![((from + to) / 2., start.1)]);
        }
        // A corner inside the first shape is no corner: the line runs straight
        // up or down, from the place it is fixed to or from the middle.
        if hidden(a) && !across {
            let x = b.at.map_or(start.0, |at| at.0);
            let faces = |t: Tip| {
                let free = t.body.filter(|_| t.at.is_none());
                free.is_none_or(|r| (r.x..=r.x + r.w).contains(&x))
            };
            let y = |t: Tip, bottom: bool| match (t.at, t.body) {
                (Some(at), _) => at.1,
                (None, r) => r.map_or(0., |r| r.y + if bottom { r.h } else { 0. }),
            };
            let down = stop.1 > start.1;
            let (from, to) = (y(a, down), y(b, !down));
            if (from < to) == down && faces(a) && faces(b) {
                return Some(vec![(x, (from + to) / 2.)]);
            }
        }
        if across || hidden(a) || hidden(b) {
            Vec::new()
        } else {
            vec![corner]
        }
    } else {
        local(tips)?
    };
    // Its first and last places can lie on the way to the next.
    let path: Vec<Point> = std::iter::once(start).chain(route).chain([stop]).collect();
    let path = super::route::corners(&path);
    Some(path[1..path.len().max(2) - 1].to_vec())
}

fn local(tips: [Tip; 2]) -> Option<Vec<Point>> {
    let tenth = |v: f32| (f64::from(v) * 10.).round() / 10.;
    let geo = tips.map(|t| match (t.body, t.at) {
        (Some(b), _) => [b.x, b.y, b.w, b.h].map(tenth),
        (None, at) => {
            let (x, y) = at.unwrap_or_default();
            [tenth(x), tenth(y), 1., 1.]
        }
    });
    if geo.iter().any(|g| g[2] <= 0. || g[3] <= 0.) {
        return None;
    }
    let jetty = tips.map(|t| f64::from(t.jetty));
    let limits: [[f64; 4]; 2] = std::array::from_fn(|i| {
        let ([x, y, w, h], j) = (geo[i], jetty[i]);
        [x - j, y - j, x + w + j, y + h + j]
    });
    let center = |g: [f64; 4]| (g[0] + g[2] / 2., g[1] + g[3] / 2.);
    let (from, to) = (center(geo[0]), center(geo[1]));
    // The quarter the second shape is in, from the top left one clockwise.
    let quarter = match (from.0 < to.0, from.1 < to.1) {
        (true, true) => 2,
        (true, false) => 1,
        (false, _) if from.1 <= to.1 => {
            if from.0 == to.0 {
                2
            } else {
                3
            }
        }
        _ => 0,
    };
    // The part of the width and the height where each end is fixed.
    let mut part = tips.map(|t| {
        if t.body.is_some() {
            [0.5, 0.5]
        } else {
            [0., 0.]
        }
    });
    let mut side = [0; 2];
    for i in 0..2 {
        if let (Some(at), Some(_)) = (tips[i].at, tips[i].body) {
            let g = geo[i];
            part[i] = [
                (f64::from(at.0) - g[0]) / g[2],
                (f64::from(at.1) - g[1]) / g[3],
            ];
            side[i] = side_of(at, g);
        }
    }
    let [a, b] = geo;
    let above = a[1] - (b[1] + b[3]);
    let left = a[0] - (b[0] + b[2]);
    let below = b[1] - (a[1] + a[3]);
    let right = b[0] - (a[0] + a[2]);
    let total = jetty[0] + jetty[1];
    let room = [left, above, right, below].map(|v| (v - total).max(0.));

    let open = tips.map(|t| ALL & !t.barred);
    let first = [
        if left >= right { WEST } else { EAST },
        if above >= below { NORTH } else { SOUTH },
    ];
    // For each end, its better sides: level, and up or down.
    let mut wanted = [first, first.map(opposite)];
    for i in 0..2 {
        for s in &mut wanted[i] {
            if side[i] == 0 && *s & open[i] == 0 {
                *s = opposite(*s);
            }
        }
    }
    let [[level_a, up_a], [level_b, up_b]] = wanted;
    let (wide, high) = (left.max(right) > 0., above.max(below) > 0.);
    let order = if wide && high && level_a & open[0] != 0 && up_b & open[1] != 0 {
        [[level_a, up_a], [up_b, level_b]]
    } else if wide && high && up_a & open[0] != 0 && level_b & open[1] != 0 {
        [[up_a, level_a], [level_b, up_b]]
    } else if high || !wide {
        [[up_a, level_a], [up_b, level_b]]
    } else {
        [[level_a, up_a], [level_b, up_b]]
    };
    for i in 0..2 {
        if side[i] == 0 {
            side[i] = match open[i] {
                one @ (WEST | NORTH | EAST | SOUTH) => one,
                open => *order[i].iter().find(|s| **s & open != 0)?,
            };
        }
    }

    let turned = |s: u8| (place(s) + 4 - quarter) % 4;
    let legs = LEGS[turned(side[0])][turned(side[1])];
    let [x, y, w, h] = geo[0];
    let mut path = vec![match side[0] {
        WEST => [x - jetty[0], y + part[0][1] * h],
        EAST => [x + w + jetty[0], y + part[0][1] * h],
        NORTH => [x + part[0][0] * w, y - jetty[0]],
        _ => [x + part[0][0] * w, y + h + jetty[0]],
    }];
    let axis = |s: u8| usize::from(!level(s));
    let mut last = axis(side[0]);
    for leg in legs {
        let toward = (place((leg & 15) as u8) + quarter) % 4;
        let along = toward % 2;
        let sign = if toward < 2 { -1. } else { 1. };
        // The same place goes on until the line turns.
        if along != last {
            path.push(*path.last()?);
        }
        let at = path.last_mut()?;
        let ends = [(FROM, 0), (TO, 1)];
        if let Some((_, i)) = ends.into_iter().find(|(bit, _)| leg & bit != 0) {
            let limit = if leg & CENTER != 0 {
                geo[i][along] + part[i][along] * geo[i][2 + along]
            } else {
                let side = ((leg & LIMITS) >> 5).trailing_zeros() as usize;
                limits[i][(side + quarter) % 4]
            };
            if (limit - at[along]) * sign > 0. {
                at[along] = limit;
            }
        } else if leg & CENTER != 0 {
            at[along] += sign * room[toward] / 2.;
        }
        let n = path.len();
        if n > 1 && path[n - 1][along] == path[n - 2][along] {
            path.pop();
        } else {
            last = along;
        }
    }
    // The last place can lie on the way into the shape.
    let turns = axis(side[0]) != axis(side[1]);
    if turns != (path.len() % 2 == 1) {
        path.pop();
    }
    let round = |v: f64| ((v * 10.).round() / 10.) as f32;
    Some(
        path.into_iter()
            .map(|[x, y]| (round(x), round(y)))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constraint_rotation_uses_drawio_quadrants() {
        for (angle, side) in [
            (-135., SOUTH),
            (-90., WEST),
            (-45., NORTH),
            (45., NORTH),
            (45.1, EAST),
            (135., SOUTH),
            (225., SOUTH),
            (270., WEST),
            (315., NORTH),
        ] {
            assert_eq!(transform(NORTH, 0, (false, false), angle), side);
        }
        assert_eq!(
            transform(EAST | WEST, 0, (false, false), 90.),
            NORTH | SOUTH
        );
    }

    fn tip([x, y, w, h]: [f32; 4], at: Option<Point>, barred: u8, jetty: f32) -> Tip {
        Tip {
            body: Some(Box2::new(x, y, w, h)),
            at,
            barred,
            jetty,
        }
    }

    /// The bends that draw.io itself gives lines between two boxes, with free
    /// and fixed ends, closed sides and other distances.
    #[test]
    fn the_bends_are_those_of_draw_io() {
        #[rustfmt::skip]
        let lines: &[(Tip, Tip, &[Point])] = &[
        (tip([260., 200., 40., 80.], Some((260., 240.)), 9, 10.), tip([230., 90., 40., 100.], Some((250., 90.)), 0, 10.), &[(250., 240.), (250., 190.), (280., 190.), (280., 80.), (250., 80.)]),
        (tip([360., 70., 40., 120.], Some((400., 130.)), 0, 10.), tip([10., 30., 40., 70.], Some((50., 65.)), 0, 10.), &[(410., 130.), (410., 60.), (205., 60.), (205., 65.)]),
        (tip([210., 60., 90., 60.], Some((300., 90.)), 1, 10.), tip([160., 210., 90., 100.], Some((160., 260.)), 0, 10.), &[(310., 90.), (310., 165.), (150., 165.), (150., 260.)]),
        (tip([170., 260., 110., 120.], Some((170., 320.)), 0, 10.), tip([240., 300., 60., 120.], Some((300., 360.)), 7, 10.), &[(160., 320.), (160., 390.), (290., 390.), (290., 290.), (310., 290.), (310., 360.)]),
        (tip([330., 350., 70., 70.], None, 4, 30.), tip([30., 150., 60., 70.], Some((90., 185.)), 0, 20.), &[(205., 385.), (205., 185.)]),
        (tip([270., 50., 120., 90.], None, 0, 0.), tip([390., 120., 90., 110.], Some((435., 120.)), 0, 20.), &[(330., 140.), (390., 140.), (390., 100.), (435., 100.)]),
        (tip([100., 10., 60., 70.], Some((130., 80.)), 0, 10.), tip([120., 120., 110., 40.], Some((175., 160.)), 0, 10.), &[(130., 100.), (110., 100.), (110., 170.), (175., 170.)]),
        (tip([130., 150., 60., 120.], None, 12, 30.), tip([310., 360., 60., 110.], Some((340., 360.)), 0, 30.), &[(100., 210.), (100., 315.), (340., 315.)]),
        (tip([20., 250., 80., 40.], Some((60., 290.)), 0, 10.), tip([250., 70., 60., 60.], None, 0, 10.), &[(60., 300.), (280., 300.)]),
        (tip([310., 110., 50., 80.], Some((335., 110.)), 13, 10.), tip([80., 90., 90., 110.], Some((125., 200.)), 2, 10.), &[(335., 100.), (240., 100.), (240., 210.), (125., 210.)]),
        (tip([240., 330., 50., 90.], Some((265., 330.)), 6, 10.), tip([110., 280., 120., 40.], None, 4, 10.), &[(265., 270.), (170., 270.)]),
        (tip([40., 160., 40., 70.], Some((60., 160.)), 2, 0.), tip([370., 390., 120., 110.], None, 0, 10.), &[(430., 160.)]),
        (tip([60., 210., 120., 100.], Some((180., 260.)), 1, 10.), tip([290., 270., 50., 90.], Some((315., 360.)), 10, 10.), &[(235., 260.), (235., 370.), (315., 370.)]),
        (tip([70., 330., 60., 40.], Some((100., 370.)), 8, 30.), tip([70., 180., 40., 90.], Some((90., 180.)), 12, 20.), &[(100., 400.), (40., 400.), (40., 295.), (130., 295.), (130., 160.), (90., 160.)]),
        (tip([170., 180., 50., 90.], Some((195., 270.)), 7, 10.), tip([230., 40., 120., 90.], None, 0, 10.), &[(195., 280.), (290., 280.)]),
        (tip([170., 130., 80., 90.], Some((210., 220.)), 5, 10.), tip([300., 40., 50., 110.], None, 4, 10.), &[(210., 230.), (275., 230.), (275., 95.)]),
        (tip([350., 370., 100., 110.], None, 0, 10.), tip([320., 20., 60., 100.], Some((380., 70.)), 0, 10.), &[(400., 70.)]),
        (tip([240., 100., 50., 70.], Some((290., 135.)), 0, 10.), tip([90., 160., 50., 80.], Some((115., 160.)), 0, 10.), &[(300., 135.), (300., 180.), (190., 180.), (190., 150.), (115., 150.)]),
        (tip([220., 120., 90., 60.], Some((220., 150.)), 9, 10.), tip([10., 220., 40., 100.], Some((50., 270.)), 0, 10.), &[(135., 150.), (135., 270.)]),
        (tip([70., 240., 60., 70.], Some((130., 275.)), 0, 10.), tip([330., 160., 60., 110.], None, 0, 10.), &[(230., 275.), (230., 215.)]),
        (tip([140., 220., 80., 120.], Some((180., 220.)), 0, 10.), tip([340., 20., 40., 60.], Some((360., 80.)), 8, 10.), &[(180., 150.), (360., 150.)]),
        (tip([380., 40., 100., 40.], Some((380., 60.)), 1, 10.), tip([270., 120., 90., 50.], Some((270., 145.)), 0, 10.), &[(260., 60.), (260., 145.)]),
        (tip([340., 280., 40., 100.], Some((340., 330.)), 6, 10.), tip([390., 270., 110., 70.], Some((445., 340.)), 0, 10.), &[(330., 330.), (330., 270.), (390., 270.), (390., 350.), (445., 350.)]),
        (tip([20., 110., 70., 70.], Some((20., 145.)), 0, 10.), tip([330., 50., 100., 50.], Some((430., 75.)), 0, 10.), &[(10., 145.), (10., 100.), (210., 100.), (210., 110.), (440., 110.), (440., 75.)]),
        (tip([370., 280., 120., 90.], Some((370., 325.)), 0, 10.), tip([60., 160., 50., 110.], Some((60., 215.)), 0, 0.), &[(60., 325.)]),
        (tip([180., 20., 120., 120.], None, 0, 20.), tip([60., 380., 70., 100.], Some((60., 430.)), 10, 20.), &[(240., 260.), (40., 260.), (40., 430.)]),
        (tip([390., 350., 110., 90.], Some((390., 395.)), 8, 10.), tip([60., 50., 40., 50.], None, 0, 10.), &[(80., 395.)]),
        (tip([370., 180., 120., 80.], None, 0, 10.), tip([300., 310., 110., 60.], Some((355., 370.)), 0, 10.), &[(430., 380.), (355., 380.)]),
        ];
        for (from, to, wanted) in lines {
            let found = bends([*from, *to], false).unwrap();
            assert_eq!(found, *wanted, "{from:?} {to:?}");
        }
    }
}
