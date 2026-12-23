// SPDX-License-Identifier: MPL-2.0
//! Shaping a connector by hand: its bends, the legs of a right-angled line, its
//! kind, and the lines that follow a shape while it is dragged.
use super::connect::{CLICK, LINE, distance};
use super::*;
use rosoom_core::edit::{DiagramEdge, Grip, Route, RouteKind};
use rosoom_core::{Jump, JumpKind};
use std::time::{Duration, Instant};

/// How near a bend settles on the line of its neighbours, in screen pixels.
const SNAP: f32 = 6.;
/// Handles closer than this on the screen would cover each other.
const APART: f32 = 14.;
/// A drawing whose lines take longer to follow than this updates them less often.
const QUICK: Duration = Duration::from_millis(30);

/// A connector held by the pointer.
#[derive(Clone, Copy)]
pub(super) struct Bending {
    edge: u64,
    /// The held part. None moves the whole of an unattached line.
    grip: Option<Grip>,
    pressed: Point,
    pub(super) moved: bool,
}

/// How a handle looks: its place, and a leg, a bend, or a part that moves up
/// and down or sideways.
pub(super) type Handle = (Point, i32);

fn look(grip: Grip) -> i32 {
    match grip {
        Grip::Leg(_) => 0,
        Grip::Bend(_) => 1,
        Grip::Segment(_, false) => 2,
        Grip::Segment(_, true) => 3,
    }
}

/// The pointer over a handle: up-down, sideways or any way.
fn pointer(grip: Option<Grip>) -> i32 {
    match grip {
        Some(Grip::Segment(_, false)) => 4,
        Some(Grip::Segment(_, true)) => 5,
        _ => 2,
    }
}

/// Parts in the order they have along the line.
fn along(grip: Grip) -> usize {
    match grip {
        Grip::Leg(i) => 2 * i,
        Grip::Bend(i) => 2 * i + 1,
        Grip::Segment(i, _) => i,
    }
}

impl Editor {
    /// The handles of the selected connector that fit on the screen.
    fn handles(&self, scale: f32) -> Vec<(Grip, Point)> {
        let Some(id) = self.cursor.edge else {
            return Vec::new();
        };
        let mut taken: Vec<Point> = self.end_places().into_iter().map(|(at, _)| at).collect();
        self.active()
            .grips(id)
            .into_iter()
            .filter(|(grip, at)| {
                // A bend always shows. The rest give way to it and to the ends.
                let free = matches!(grip, Grip::Bend(_))
                    || self.cursor.grip == Some(*grip)
                    || taken.iter().all(|p| distance(*p, *at) * scale >= APART);
                if free {
                    taken.push(*at);
                }
                free
            })
            .collect()
    }

    /// The part of the selected connector under the pointer. `Some(None)` is
    /// the whole of a line without attached ends.
    fn part_at(&self, p: Point, scale: f32) -> Option<Option<Grip>> {
        let edge = self.drawn_edge()?;
        let handles = self.handles(scale);
        let near = handles
            .iter()
            .map(|(grip, at)| (distance(*at, p), *grip))
            .filter(|(gap, _)| *gap <= LINE / scale)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, grip)) = near {
            return Some(Some(grip));
        }
        // On top of a shape, only the line itself is meant.
        let reach = if self.session.hit_test_node(self.page, p.0, p.1).is_some() {
            3.
        } else {
            LINE
        } / scale;
        if self.active().route(edge.id)?.distance(p) > reach {
            return None;
        }
        if edge.from_node.is_none() && edge.to_node.is_none() {
            return Some(None);
        }
        self.active().grip_at(edge.id, p, reach).map(Some)
    }

    /// A press on the selected connector. False when it was somewhere else.
    pub(super) fn bend_down(&mut self, ui: &EditorWindow, p: Point) -> bool {
        self.cursor.grip = None;
        let Some((edge, grip)) = self
            .cursor
            .edge
            .zip(self.part_at(p, ui.get_scale().max(0.05)))
        else {
            return false;
        };
        self.cursor.bend = Some(Bending {
            edge,
            grip,
            pressed: p,
            moved: false,
        });
        true
    }

    pub(super) fn bend_drag(&mut self, ui: &EditorWindow, p: Point) -> bool {
        let far = CLICK / ui.get_scale().max(0.05);
        let Some(bend) = &mut self.cursor.bend else {
            return false;
        };
        bend.moved |= distance(bend.pressed, p) > far;
        self.show_marks(ui);
        true
    }

    /// Where the pointer puts a bend, and how near other bends pull it.
    fn bend_place(ui: &EditorWindow, p: Point) -> (Point, f32) {
        let step = grid_step(ui);
        let near = SNAP / ui.get_scale().max(0.05);
        if step <= 0. {
            return (p, near);
        }
        let snap = |v: f32| (v / step).round() * step;
        // A neighbour off the grid is at most half a step from it.
        ((snap(p.0), snap(p.1)), near.max(step / 2. + 0.01))
    }

    fn slide(ui: &EditorWindow, bend: &Bending, p: Point, level: bool) -> Point {
        let step = grid_step(ui);
        let snap = |v: f32| {
            if step > 0. {
                (v / step).round() * step
            } else {
                v
            }
        };
        let (dx, dy) = (snap(p.0 - bend.pressed.0), snap(p.1 - bend.pressed.1));
        match (level, dx.abs() >= dy.abs()) {
            (false, _) => (dx, dy),
            (true, true) => (dx, 0.),
            (true, false) => (0., dy),
        }
    }

    /// The line as it is dragged, and the bend under the pointer.
    pub(super) fn bend_preview(
        &self,
        ui: &EditorWindow,
        bend: &Bending,
        p: Point,
    ) -> Option<(Route, Option<Handle>)> {
        let Some(grip) = bend.grip else {
            let (dx, dy) = Self::slide(ui, bend, p, self.shift);
            let routes = self.active().route(bend.edge).map(|mut route| {
                for (x, y) in &mut route.points {
                    *x += dx;
                    *y += dy;
                }
                route
            });
            return routes.map(|route| (route, None));
        };
        let (to, near) = Self::bend_place(ui, p);
        let edge: DiagramEdge = self.active().bent(bend.edge, grip, to, near, self.shift)?;
        let held = match grip {
            Grip::Leg(i) | Grip::Bend(i) => edge
                .waypoints
                .get(i)
                .filter(|at| distance(**at, to) <= near * 2. || self.shift)
                .map(|at| (*at, look(Grip::Bend(i)))),
            Grip::Segment(..) => None,
        };
        Some((self.active().preview(&edge)?, held))
    }

    pub(super) fn bend_pointer(bend: &Bending) -> i32 {
        pointer(bend.grip)
    }

    /// Let go of the line. A click on a bend selects the bend.
    pub(super) fn bend_up(&mut self, ui: &EditorWindow, p: Point, level: bool) -> Result<bool> {
        let Some(bend) = self.cursor.bend.take() else {
            return Ok(false);
        };
        let scale = ui.get_scale().max(0.05);
        if !bend.moved && distance(bend.pressed, p) <= CLICK / scale {
            self.cursor.grip = bend.grip.filter(|grip| {
                matches!(grip, Grip::Bend(_))
                    && self
                        .handles(scale)
                        .iter()
                        .any(|(g, at)| g == grip && distance(*at, p) <= LINE / scale)
            });
            return Ok(true);
        }
        match bend.grip {
            Some(grip) => {
                let (to, near) = Self::bend_place(ui, p);
                self.session
                    .bend(self.page, bend.edge, grip, to, near, level)?;
            }
            None => {
                let (dx, dy) = Self::slide(ui, &bend, p, level);
                if (dx, dy) != (0., 0.) {
                    self.session.move_edge(self.page, bend.edge, dx, dy)?;
                }
            }
        }
        Ok(true)
    }

    /// A double click on a bend takes it out.
    pub(super) fn bend_double(&mut self, ui: &EditorWindow, p: Point) -> Result<()> {
        let scale = ui.get_scale().max(0.05);
        self.cursor.bend = None;
        if let Some(id) = self.cursor.edge
            && let Some(Some(grip @ Grip::Bend(_))) = self.part_at(p, scale)
        {
            self.session.remove_bend(self.page, id, grip)?;
            self.cursor.grip = None;
        }
        Ok(())
    }

    /// The Delete key with a part of a connector selected. False without one.
    pub(super) fn drop_grip(&mut self) -> Result<bool> {
        let Some((id, grip)) = self.cursor.edge.zip(self.cursor.grip) else {
            return Ok(false);
        };
        self.session.remove_bend(self.page, id, grip)?;
        self.cursor.grip = None;
        Ok(true)
    }

    /// Forget a selected part that is no longer there.
    pub(super) fn check_grip(&mut self) {
        if let Some(grip) = self.cursor.grip
            && !self.cursor.edge.is_some_and(|id| {
                self.active()
                    .grips(id)
                    .iter()
                    .any(|(other, _)| *other == grip)
            })
        {
            self.cursor.grip = None;
        }
    }

    /// Walk the parts of the selected connector from the keyboard.
    pub(super) fn walk_grips(&mut self, back: bool) -> bool {
        let Some(id) = self.cursor.edge else {
            return false;
        };
        let mut grips: Vec<Grip> = self
            .active()
            .grips(id)
            .into_iter()
            .map(|(g, _)| g)
            .collect();
        grips.sort_by_key(|g| along(*g));
        let len = grips.len();
        if len == 0 {
            return true;
        }
        let now = grips.iter().position(|g| Some(*g) == self.cursor.grip);
        let next = match (now, back) {
            (None, false) => 0,
            (None, true) => len - 1,
            (Some(i), false) => (i + 1) % len,
            (Some(i), true) => (i + len - 1) % len,
        };
        self.cursor.grip = Some(grips[next]);
        true
    }

    /// Move the selected part with an arrow key. False without one.
    pub(super) fn nudge_grip(&mut self, dx: f32, dy: f32) -> Result<bool> {
        let Some((id, grip)) = self.cursor.edge.zip(self.cursor.grip) else {
            return Ok(false);
        };
        let grips = self.active().grips(id);
        let Some((x, y)) = grips.iter().find(|(g, _)| *g == grip).map(|(_, at)| *at) else {
            return Ok(false);
        };
        let to = (x + dx, y + dy);
        if !self.session.bend(self.page, id, grip, to, 0., false)? {
            return Ok(true);
        }
        // The same part again, wherever it is now in the line.
        let now = self.active().grips(id);
        let nearest = |wanted: &dyn Fn(Grip) -> bool| {
            now.iter()
                .filter(|(g, _)| wanted(*g))
                .min_by(|a, b| distance(a.1, to).total_cmp(&distance(b.1, to)))
                .map(|(g, _)| *g)
        };
        self.cursor.grip = match grip {
            Grip::Leg(_) | Grip::Bend(_) => nearest(&|g| matches!(g, Grip::Bend(_))),
            Grip::Segment(_, upright) => {
                nearest(&|g| matches!(g, Grip::Segment(_, other) if other == upright))
            }
        };
        Ok(true)
    }

    /// The handles to draw, and which one is under the pointer or selected.
    pub(super) fn handle_marks(&self, scale: f32) -> (Vec<Handle>, Option<usize>, Option<i32>) {
        let handles = self.handles(scale);
        let under = self
            .at
            .filter(|_| self.cursor.drag.is_none() && self.cursor.marquee.is_none())
            .and_then(|p| Some((p, self.part_at(p, scale)?)));
        let hot = under.and_then(|(p, grip)| {
            handles
                .iter()
                .position(|(g, at)| Some(*g) == grip && distance(*at, p) <= LINE / scale)
        });
        let kept = handles
            .iter()
            .position(|(g, _)| Some(*g) == self.cursor.grip);
        (
            handles.iter().map(|(g, at)| (*at, look(*g))).collect(),
            hot.or(kept),
            under.map(|(_, grip)| pointer(grip)),
        )
    }

    /// What the selected part is, for a screen reader.
    pub(super) fn describe_grip(&self, rtl: bool) -> Option<String> {
        Some(match (self.cursor.grip?, rtl) {
            (Grip::Bend(i), true) => format!("الانحناءة {}", i + 1),
            (Grip::Bend(i), false) => format!("Bend {}", i + 1),
            (Grip::Leg(i), true) => format!("وسط الجزء {}", i + 1),
            (Grip::Leg(i), false) => format!("Middle of part {}", i + 1),
            (Grip::Segment(i, true), true) => format!("الجزء العمودي {}", i + 1),
            (Grip::Segment(i, true), false) => format!("Upright part {}", i + 1),
            (Grip::Segment(i, false), true) => format!("الجزء الأفقي {}", i + 1),
            (Grip::Segment(i, false), false) => format!("Level part {}", i + 1),
        })
    }

    /// The commands of the route buttons.
    pub(super) fn route_command(&mut self, cmd: Command) -> Result<()> {
        let page = self.page;
        let id = self.cursor.edge.context("select a connector")?;
        let edge = self.drawn_edge().context("select a connector")?;
        let (rounded, jump) = (edge.rounded.unwrap_or(true), edge.stroke.jump);
        self.cursor.grip = None;
        match cmd {
            Command::RouteRounded => self.session.set_rounded(page, id, !rounded)?,
            Command::RouteJumps => {
                let arc = Jump {
                    kind: JumpKind::Arc,
                    size: Jump::SIZE,
                };
                self.session
                    .set_jump(page, id, jump.is_none().then_some(arc))?
            }
            Command::RouteReset => self.session.reset_route(page, id)?,
            _ => {
                let kind = match cmd {
                    Command::RouteStraight => RouteKind::Straight,
                    Command::RouteAngled => RouteKind::RightAngled,
                    _ => RouteKind::Curved,
                };
                // The next connector is of the kind chosen last.
                self.kind = kind;
                self.session.set_route_kind(page, id, kind)?
            }
        };
        Ok(())
    }

    /// Show where the connectors go while a shape is dragged to `b`.
    pub(super) fn follow(&mut self, ui: &EditorWindow, drag: &Drag, b: Box2) {
        if self.cursor.duplicate || !self.active().has_followers(&self.cursor.nodes) {
            return;
        }
        let begun = Instant::now();
        if self.next_follow.is_some_and(|at| begun < at) {
            return;
        }
        let nodes = &self.cursor.nodes;
        let routes = self.active_trial(|s| {
            if drag.handle == (0., 0.) {
                s.move_selection(0, nodes, b.x - drag.bounds.x, b.y - drag.bounds.y)
            } else {
                s.resize_node(0, *nodes.last().context("select a shape")?, b)
            }
        });
        Self::show_routes(ui, &routes);
        // The marks on the stage are no longer the ones last shown.
        self.shown = None;
        let took = begun.elapsed();
        self.next_follow = (took > QUICK).then(|| Instant::now() + took * 3);
    }

    fn active_trial(&self, edit: impl FnOnce(&mut DiagramSession) -> Result<()>) -> Vec<Route> {
        self.session.trial(self.page, edit)
    }

    fn show_routes(ui: &EditorWindow, routes: &[Route]) {
        let points = routes.iter().flat_map(|r| line(&r.points));
        ui.set_route(model(points));
    }
}

/// A line as the stage draws it. The last point has no length, so that nothing
/// joins it to the next line.
pub(super) fn line(points: &[Point]) -> impl Iterator<Item = PointView> + '_ {
    points.iter().enumerate().map(|(i, &(x, y))| {
        let &(u, v) = points.get(i + 1).unwrap_or(&(x, y));
        PointView {
            x,
            y,
            length: (u - x).hypot(v - y),
            angle: (v - y).atan2(u - x).to_degrees(),
        }
    })
}
