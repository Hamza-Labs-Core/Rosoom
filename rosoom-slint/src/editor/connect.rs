// SPDX-License-Identifier: MPL-2.0
//! Drawing connectors by hand: from a shape's points and side arrows, by moving
//! either end, with the connector tool, and from the keyboard.
use super::*;
use rosoom_core::edit::{Cell, DiagramEdge, Held, Next, RouteKind, Terminal, rotated_aabb};
use std::time::Instant;

/// How near the pointer must be, in screen pixels.
const GRAB: f32 = 10.;
pub(super) const LINE: f32 = 8.;
pub(super) const CLICK: f32 = 4.;
/// How far the side arrows stand from the selected shape, in screen pixels.
const ARROW_GAP: f32 = 24.;

/// A connector being drawn, or one whose end is being moved.
#[derive(Clone, Copy)]
pub(super) struct Link {
    /// The end that stays.
    fixed: Terminal,
    edge: Option<u64>,
    /// The start of `edge` is the end that moves.
    start: bool,
    pressed: Point,
    moved: bool,
    /// The side arrow this began on: a click there adds a shape.
    side: Option<Point>,
}

/// Lines of the page as one path for the stage.
pub(super) fn page_line(lines: &[&[Point]]) -> LineView {
    use std::fmt::Write;
    let mut commands = String::new();
    let (mut a, mut b) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    for line in lines.iter().filter(|l| l.len() > 1) {
        for (i, &(x, y)) in line.iter().enumerate() {
            let step = if i == 0 { 'M' } else { 'L' };
            let _ = write!(commands, "{step}{x:.2} {y:.2} ");
            a = (a.0.min(x), a.1.min(y));
            b = (b.0.max(x), b.1.max(y));
        }
    }
    if commands.is_empty() {
        return LineView::default();
    }
    LineView {
        commands: commands.into(),
        r#box: box_view(
            Box2 {
                x: a.0,
                y: a.1,
                w: b.0 - a.0,
                h: b.1 - a.1,
            },
            0.,
        ),
    }
}

/// The same line with fewer points, nowhere further than `off` from it.
pub(super) fn with_fewer_points(line: &[Point], off: f32) -> Vec<Point> {
    let gap = |p: Point, a: Point, b: Point| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let along = (p.0 - a.0) * dx + (p.1 - a.1) * dy;
        let t = (along / (dx * dx + dy * dy).max(1e-6)).clamp(0., 1.);
        distance(p, (a.0 + dx * t, a.1 + dy * t))
    };
    let mut few = Vec::new();
    // In parts, so that a line of very many points takes no longer for each.
    for part in line.chunks(255) {
        let mut kept = vec![false; part.len()];
        let mut spans = vec![(0, part.len() - 1)];
        while let Some((a, b)) = spans.pop() {
            (kept[a], kept[b]) = (true, true);
            let far = (a + 1..b)
                .map(|i| (gap(part[i], part[a], part[b]), i))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((d, i)) = far
                && d > off
            {
                spans.extend([(a, i), (i, b)]);
            }
        }
        few.extend(part.iter().zip(kept).filter(|(_, k)| *k).map(|(p, _)| *p));
    }
    few
}

/// Show connectors while they are being drawn or changed.
pub(super) fn show_route(ui: &EditorWindow, routes: &[&[Point]]) {
    let points = routes.iter().flat_map(|r| r.iter());
    ui.set_route(model(points.map(|&(x, y)| PointView {
        x,
        y,
        ..Default::default()
    })));
    ui.set_route_line(page_line(routes));
    ui.set_route_shaded(false);
}

/// A place where a shape can be added at the end of a connector.
#[derive(Clone, Copy)]
pub(super) struct Offer {
    from: Terminal,
    dir: Point,
    at: Point,
    /// The revision that drew the connector to that place.
    drawn: Option<u64>,
    /// The shape that is there already and can still become another one.
    copy: Option<u64>,
    /// The keyboard chooses from the list.
    choose: bool,
}

/// Everything the stage shows about connectors, set only when it changes.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Marks {
    /// The lines, one after the other.
    route: Vec<Vec<Point>>,
    /// The drawing itself shows the line, so no mark is drawn on it.
    live: bool,
    /// Several lines are only shaded, so their colours and labels show.
    shaded: bool,
    labels: Vec<Box2>,
    /// The text of the label being dragged.
    text: String,
    ends: Vec<(Point, bool)>,
    ports: Vec<Point>,
    hot: Option<usize>,
    arrows: Vec<(Point, f32)>,
    target: Option<(Box2, f32)>,
    bends: Vec<bend::Handle>,
    hot_bend: Option<usize>,
    pointer: i32,
}

const SIDES: [(Point, f32); 4] = [
    ((0., -1.), -90.),
    ((1., 0.), 0.),
    ((0., 1.), 90.),
    ((-1., 0.), 180.),
];

pub(super) fn distance(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The shapes that can be added at the end of a connector.
const OFFERS: [NodeKind; 6] = [
    NodeKind::RoundedRect,
    NodeKind::Rectangle,
    NodeKind::Ellipse,
    NodeKind::Diamond,
    NodeKind::Cylinder,
    NodeKind::TextBox,
];

impl Editor {
    pub(super) fn shape(&self, id: u64) -> Option<&DiagramNode> {
        self.active().nodes.iter().find(|n| n.id == id)
    }

    /// The selected connector, when it is the only one.
    pub(super) fn drawn_edge(&self) -> Option<&DiagramEdge> {
        let id = self.cursor.edge.filter(|_| self.cursor.more.is_empty())?;
        self.active().edges.iter().find(|e| e.id == id)
    }

    /// The shape under the pointer, or the one whose border is within reach.
    fn over(&self, p: Point, reach: f32) -> Option<&DiagramNode> {
        // Lines go to the row of a table, not to one of its cells.
        let held = |id: u64| {
            let part = self.active().table_part(id);
            self.shape(
                part.filter(|t| t.cell.is_some())
                    .and_then(|t| t.row)
                    .unwrap_or(id),
            )
        };
        if let Some(id) = self.session.hit_test_node(self.page, p.0, p.1) {
            return held(id);
        }
        let shapes = self.active().nodes.iter().rev();
        let near = shapes.filter(|n| !n.locked).filter_map(|n| {
            let b = rotated_aabb(n.bounds, n.rotation_deg);
            let inside = (
                p.0.clamp(b.x + b.w * 0.01, b.x + b.w * 0.99),
                p.1.clamp(b.y + b.h * 0.01, b.y + b.h * 0.99),
            );
            let gap = distance(p, inside);
            (gap <= reach + 0.01 * (b.w + b.h)).then_some((gap, n, inside))
        });
        near.filter(|(_, n, (x, y))| self.session.hit_test_node(self.page, *x, *y) == Some(n.id))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .and_then(|(_, n, _)| held(n.id))
    }

    /// The points a connector can be fixed to, as many as fit on the screen.
    fn points(&self, n: &DiagramNode, scale: f32) -> Vec<(Port, Point)> {
        let size = n.bounds.w.min(n.bounds.h) * scale;
        let mut points = n.connection_points();
        if self.is_row(n.id) {
            points.retain(|(port, _)| matches!(port, Port::East | Port::West));
        }
        let has_exact_pins = rosoom_core::shapes::entry(&n.source_style).is_some_and(|e| {
            matches!(
                e.group,
                "Electrical" | "Pipes and P&ID" | "Fluid power" | "SysML"
            )
        });
        if has_exact_pins {
            if size < 10. {
                points.clear();
            }
            return points;
        }
        points.truncate(if size < 24. {
            0
        } else if size < 56. {
            4
        } else {
            points.len()
        });
        points
    }

    fn nearest(points: &[(Port, Point)], p: Point, reach: f32) -> Option<usize> {
        points
            .iter()
            .enumerate()
            .map(|(i, (_, at))| (distance(*at, p), i))
            .filter(|(gap, _)| *gap <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i)| i)
    }

    /// A line from one point of a shape to another goes around the shape.
    fn kind_between(&self, from: Terminal, to: Terminal) -> RouteKind {
        match (from, to) {
            (Terminal::Node(a, _), Terminal::Node(b, _)) if a == b => RouteKind::RightAngled,
            _ => self.kind,
        }
    }

    /// Where a connector let go here would end. On the shape at its other end
    /// that is only another of its points.
    fn terminal_at(
        &self,
        ui: &EditorWindow,
        p: Point,
        other: Option<Terminal>,
    ) -> Option<Terminal> {
        let scale = ui.get_scale().max(0.05);
        let reach = GRAB / scale;
        let Some(n) = self.over(p, reach) else {
            let step = grid_step(ui);
            let snap = |v: f32| {
                if step > 0. {
                    (v / step).round() * step
                } else {
                    v
                }
            };
            return Some(Terminal::Point(snap(p.0), snap(p.1)));
        };
        let points = self.points(n, scale);
        let port = Self::nearest(&points, p, reach)
            .map(|i| points[i].0)
            .or_else(|| {
                if self.is_row(n.id) {
                    None
                } else {
                    n.perimeter_port(p, 3. / scale)
                }
            })
            .unwrap_or(Port::Floating);
        if let Some(Terminal::Node(id, from)) = other
            && id == n.id
        {
            let new = self.cursor.link.is_some_and(|link| link.edge.is_none());
            let loops = new && port != from && port != Port::Floating && from != Port::Floating;
            return loops.then_some(Terminal::Node(id, port));
        }
        Some(Terminal::Node(n.id, port))
    }

    fn place_of(&self, t: Terminal) -> Option<Point> {
        match t {
            Terminal::Point(x, y) => Some((x, y)),
            Terminal::Node(id, port) => {
                let n = self.shape(id)?;
                Some(if port == Port::Floating {
                    n.bounds.center()
                } else {
                    n.connection_at(port)
                })
            }
        }
    }

    /// Visit all snap points, including those hidden at low zoom, and the
    /// automatic attachment. Report page coordinates after rotation or flip.
    pub(super) fn next_attachment(&mut self, ui: &EditorWindow, start: bool) -> Result<()> {
        let rtl = ui.get_rtl();
        let selected = self.drawn_edge().and_then(|edge| {
            let Terminal::Node(id, port) = edge.terminal(start)? else {
                return None;
            };
            Some((edge.id, self.shape(id)?, port))
        });
        let Some((edge, node, port)) = selected else {
            ui.set_route_status(
                (if rtl {
                    "حدد موصلاً واحدًا متصلاً بشكل عند هذا الطرف"
                } else {
                    "Select one connector attached to a shape at this end"
                })
                .into(),
            );
            return Ok(());
        };
        let mut points = node.connection_points();
        if self.is_row(node.id) {
            points.retain(|(p, _)| matches!(p, Port::East | Port::West));
        }
        let next = points
            .iter()
            .position(|(p, _)| *p == port)
            .map_or(0, |i| i + 1);
        let (to, where_to) = if let Some(&(p, (x, y))) = points.get(next) {
            (
                p,
                format!(
                    "\u{2066}{} / {} · x {x:.1}, y {y:.1}\u{2069}",
                    next + 1,
                    points.len()
                ),
            )
        } else {
            (
                Port::Floating,
                (if rtl { "تلقائي" } else { "Automatic" }).to_owned(),
            )
        };
        let name = match (rtl, start) {
            (true, true) => "بداية الموصل",
            (true, false) => "نهاية الموصل",
            (false, true) => "Connector start",
            (false, false) => "Connector end",
        };
        let terminal = Terminal::Node(node.id, to);
        self.session
            .set_terminal(self.page, edge, start, terminal)?;
        self.cursor.held = None;
        ui.set_route_status(format!("{name} · {where_to}").into());
        Ok(())
    }

    /// With Shift, only level, upright and diagonal lines.
    fn aligned(&self, link: &Link, p: Point, shift: bool) -> Point {
        let Some(from) = self.place_of(link.fixed).filter(|_| shift) else {
            return p;
        };
        let (dx, dy) = (p.0 - from.0, p.1 - from.1);
        let turn =
            (dy.atan2(dx) / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
        let (s, c) = turn.sin_cos();
        let along = dx * c + dy * s;
        (from.0 + c * along, from.1 + s * along)
    }

    /// The shapes that are offered. After another change a new shape stays as
    /// it is.
    fn offered(&self) -> Option<&Offer> {
        let now = Some(self.session.revision());
        let offer = self.cursor.offer.as_ref();
        offer.filter(|o| o.copy.is_none() || o.drawn == now)
    }

    /// The side arrows of the selected shape, once the pointer is close to it.
    fn side_arrows(&self, scale: f32) -> Vec<(Point, f32)> {
        let Some((n, p)) = self.node().zip(self.at).filter(|(n, _)| {
            self.cursor.nodes.len() == 1
                && !n.group
                && !self.in_cell()
                && !self.cursor.connecting
                && self.cursor.link.is_none()
                && self.offered().is_none_or(|o| o.copy.is_some())
                && self.cursor.drag.is_none()
        }) else {
            return Vec::new();
        };
        let b = rotated_aabb(n.bounds, n.rotation_deg);
        let reach = (ARROW_GAP + 14.) / scale;
        if !Box2::new(b.x - reach, b.y - reach, b.w + 2. * reach, b.h + 2. * reach)
            .contains(p.0, p.1)
        {
            return Vec::new();
        }
        let (cx, cy) = b.center();
        let gap = ARROW_GAP / scale;
        // A second click must not go back to the shape before.
        let back = self.offered().map(|o| (-o.dir.0, -o.dir.1));
        let row = self.is_row(n.id);
        SIDES
            .into_iter()
            .filter(|(side, _)| Some(*side) != back && (!row || side.0 != 0.))
            .map(|((x, y), angle)| {
                (
                    (cx + x * (b.w / 2. + gap), cy + y * (b.h / 2. + gap)),
                    angle,
                )
            })
            .collect()
    }

    /// Add the next shape on one side of the selected one, or connect the
    /// shape that is there.
    fn grow(&mut self, ui: &EditorWindow, dir: Point, choose: bool) -> Result<()> {
        // Enter is for the shapes that are offered.
        self.brush = None;
        let id = self.node().context("select a shape")?.id;
        let next = self.active().next_to(id, dir, ui.get_rtl());
        let next = next.context("select a shape")?;
        tracing::debug!(
            rtl = ui.get_rtl(),
            choose,
            existing = matches!(next, Next::Shape(_)),
            "quick add"
        );
        let edge_of = |b: Box2| {
            let (x, y) = b.center();
            (x - dir.0 * b.w / 2., y - dir.1 * b.h / 2.)
        };
        if let Next::Choose(b) = next {
            self.cursor = Cursor {
                nodes: vec![id],
                offer: Some(Offer {
                    from: Terminal::Node(id, Port::Floating),
                    dir,
                    at: edge_of(b),
                    drawn: None,
                    copy: None,
                    choose: true,
                }),
                ..Default::default()
            };
            return Ok(());
        }
        let (_, node) = self.session.add_next(self.page, id, next, self.kind)?;
        let offer = match next {
            Next::Shape(_) | Next::Choose(_) => None,
            Next::Copy(b) => Some(Offer {
                from: Terminal::Node(id, Port::Floating),
                dir,
                at: edge_of(b),
                drawn: Some(self.session.revision()),
                copy: Some(node),
                choose,
            }),
        };
        self.cursor = Cursor {
            nodes: vec![node],
            offer,
            ..Default::default()
        };
        Ok(())
    }

    /// Ctrl and an arrow key: the next shape on that side. With Shift a list
    /// of shapes to choose from. False when no single shape is selected.
    pub(super) fn grow_key(&mut self, ui: &EditorWindow, key: Nav, choose: bool) -> Result<bool> {
        let dir = match key {
            Nav::Left => (-1., 0.),
            Nav::Right => (1., 0.),
            Nav::Up => (0., -1.),
            Nav::Down => (0., 1.),
            _ => return Ok(false),
        };
        let one = self.cursor.nodes.len() == 1 && !self.cursor.connecting;
        if !one
            || self.cursor.crop.is_some()
            || self.node().is_none_or(|n| n.group)
            || self.in_cell()
        {
            return Ok(false);
        }
        // Lines leave a row of a table at its sides.
        if dir.1 != 0. && self.node().is_some_and(|n| self.is_row(n.id)) {
            return Ok(false);
        }
        self.grow(ui, dir, choose)?;
        Ok(true)
    }

    pub(super) fn end_places(&self) -> Vec<(Point, bool)> {
        let Some(edge) = self.drawn_edge() else {
            return Vec::new();
        };
        let Some(route) = self.active().route(edge.id) else {
            return Vec::new();
        };
        [
            (route.points.first(), edge.from_node.is_some()),
            (route.points.last(), edge.to_node.is_some()),
        ]
        .into_iter()
        .filter_map(|(at, attached)| Some((*at?, attached)))
        .collect()
    }

    /// Work out where the connectors and their labels are drawn.
    pub(super) fn trace(&mut self) {
        let key = (self.session.revision(), self.page);
        if self.lines.as_ref().is_none_or(|(k, ..)| *k != key) {
            let page = self.active();
            self.lines = Some((key, page.routes(), page.label_spots()));
        }
    }

    pub(super) fn routes(&mut self) -> &[rosoom_core::edit::Route] {
        self.trace();
        self.lines.as_ref().map_or(&[], |(_, routes, _)| routes)
    }

    /// The topmost connector within `reach` of a place, and the distance.
    pub(super) fn line_at(&mut self, p: Point, reach: f32) -> Option<(u64, f32)> {
        self.near_line(p, reach, false)
    }

    /// The same among the locked connectors, or among all others.
    pub(super) fn near_line(&mut self, p: Point, reach: f32, locked: bool) -> Option<(u64, f32)> {
        self.trace();
        let page = &self.session.pages()[self.page];
        let near: std::collections::HashMap<u64, f32> = self
            .lines
            .as_ref()?
            .1
            .iter()
            .filter(|r| {
                // Skip the far ones before measuring every short segment.
                let (mut l, mut t, mut rr, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for (x, y) in &r.points {
                    (l, t, rr, b) = (l.min(*x), t.min(*y), rr.max(*x), b.max(*y));
                }
                p.0 >= l - reach && p.0 <= rr + reach && p.1 >= t - reach && p.1 <= b + reach
            })
            .map(|r| (r.id, r.distance(p)))
            .filter(|(_, gap)| *gap <= reach)
            .collect();
        let floor = page.line_floor(p.0, p.1);
        page.edges
            .iter()
            .rev()
            .filter(|e| {
                e.layer >= floor
                    && page.layers[e.layer].editable()
                    && (page.layers.len() > 1 || e.locked == locked)
            })
            .filter_map(|e| Some((e, *near.get(&e.id)?)))
            .min_by(|a, b| {
                b.0.layer.cmp(&a.0.layer).then_with(|| {
                    if (a.1 - b.1).abs() > 1. {
                        a.1.total_cmp(&b.1)
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
            })
            .filter(|(e, _)| e.locked == locked)
            .map(|(e, gap)| (e.id, gap))
    }

    fn draft(&self, ui: &EditorWindow, link: &Link, to: Terminal) -> Option<DiagramEdge> {
        let page = self.active();
        match link.edge {
            Some(id) => page
                .edges
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.with_terminal(link.start, to)),
            None => {
                let layer = (ui.get_layer() as usize).min(page.layers.len() - 1);
                let kind = self.kind_between(link.fixed, to);
                self.session.draft(self.page, layer, link.fixed, to, kind)
            }
        }
    }

    /// Show the connector being drawn, where it would attach and what can be
    /// grabbed under the pointer.
    pub(super) fn show_marks(&mut self, ui: &EditorWindow) {
        let scale = ui.get_scale().max(0.05);
        let marks = self.marks(ui, scale);
        if self.shown.as_ref() == Some(&marks) {
            return;
        }
        let points = |v: &[Point]| {
            model(v.iter().map(|&(x, y)| PointView {
                x,
                y,
                ..Default::default()
            }))
        };
        let lines: Vec<_> = marks.route.iter().map(Vec::as_slice).collect();
        show_route(ui, &lines);
        if marks.live {
            ui.set_route_line(Default::default());
        }
        ui.set_route_shaded(marks.shaded);
        ui.set_label_boxes(model(marks.labels.iter().map(|b| box_view(*b, 0.))));
        ui.set_held_label(marks.text.as_str().into());
        ui.set_bends(model(marks.bends.iter().map(|&((x, y), look)| PointView {
            x,
            y,
            length: look as f32,
            angle: 0.,
        })));
        ui.set_hot_bend(marks.hot_bend.map_or(-1, |i| i as i32));
        ui.set_link_ends(model(marks.ends.iter().map(|&((x, y), attached)| {
            PointView {
                x,
                y,
                length: f32::from(attached),
                angle: 0.,
            }
        })));
        ui.set_ports(points(&marks.ports));
        ui.set_hot_port(marks.hot.map_or(-1, |i| i as i32));
        ui.set_side_arrows(model(marks.arrows.iter().map(|&((x, y), angle)| {
            PointView {
                x,
                y,
                length: 0.,
                angle,
            }
        })));
        ui.set_link_target(
            marks
                .target
                .map_or_else(BoxView::default, |(b, angle)| box_view(b, angle)),
        );
        ui.set_target_line(marks.target.map_or_else(LineView::default, |(b, angle)| {
            let (sin, cos) = angle.to_radians().sin_cos();
            let (w, h) = (b.w / 2. + 4. / scale, b.h / 2. + 4. / scale);
            let corners = [(-w, -h), (w, -h), (w, h), (-w, h), (-w, -h)].map(|(x, y)| {
                (
                    b.x + b.w / 2. + x * cos - y * sin,
                    b.y + b.h / 2. + x * sin + y * cos,
                )
            });
            page_line(&[&corners])
        }));
        ui.set_pointer_shape(marks.pointer);
        self.shown = Some(marks);
    }

    fn marks(&mut self, ui: &EditorWindow, scale: f32) -> Marks {
        let reach = GRAB / scale;
        let mut marks = Marks::default();
        if let Some(pointer) = self.crop_shape(scale) {
            marks.pointer = pointer;
            return marks;
        }
        let shape = |n: &DiagramNode| {
            let turn = if n.is_official_logo() {
                0.
            } else {
                n.rotation_deg
            };
            (n.bounds, turn)
        };
        if let Some(link) = self.cursor.link {
            marks.live = self.live.keeps_up();
            let to = if let Some(id) = self.cursor.pick {
                Some(Terminal::Node(id, Port::Floating))
            } else if link.moved {
                self.at.and_then(|p| {
                    self.terminal_at(ui, self.aligned(&link, p, self.shift), Some(link.fixed))
                })
            } else {
                None
            };
            if let Some(Terminal::Node(id, port)) = to
                && let Some(n) = self.shape(id)
            {
                let points = self.points(n, scale);
                marks.target = Some(shape(n));
                marks.hot = points.iter().position(|(p, _)| *p == port);
                marks.ports = points.into_iter().map(|(_, at)| at).collect();
            }
            let draft = to.and_then(|to| self.draft(ui, &link, to));
            if let Some(route) = draft.as_ref().and_then(|e| self.active().preview(e)) {
                marks.ends = [
                    (
                        route.points.first(),
                        draft.as_ref().is_some_and(|e| e.from_node.is_some()),
                    ),
                    (
                        route.points.last(),
                        draft.as_ref().is_some_and(|e| e.to_node.is_some()),
                    ),
                ]
                .into_iter()
                .filter_map(|(at, on)| Some((*at?, on)))
                .collect();
                marks.route = vec![route.points];
            } else if let Some(at) = self.place_of(link.fixed) {
                marks.ends = vec![(at, matches!(link.fixed, Terminal::Node(..)))];
                if let Some(p) = self.at.filter(|_| self.cursor.connecting) {
                    self.hover_points(p, reach, scale, &mut marks);
                }
            }
            marks.pointer = 1;
            return marks;
        }
        if let Some(bend) = self.cursor.bend.filter(|bend| bend.moved)
            && let Some(p) = self.at
        {
            marks.live = self.live.keeps_up();
            if let Some((route, held)) = self.bend_preview(ui, &bend, p) {
                marks.route = vec![route.points];
                marks.bends = held.into_iter().collect();
                marks.hot_bend = held.map(|_| 0);
            }
            marks.pointer = Self::bend_pointer(&bend);
            return marks;
        }
        if let Some(held) = self.cursor.held.filter(|held| held.moved)
            && let Some(p) = self.at
        {
            self.trace();
            let route = self.cursor.edge.and_then(|id| self.active().route(id));
            marks.route = route
                .map(|r| self.beside_labels(&r, scale))
                .unwrap_or_default();
            marks.live = self.live.keeps_up();
            if let Some((b, text)) = self.label_preview(&held, p, scale) {
                marks.labels = vec![b];
                // The drawing has the words where they go.
                if !marks.live {
                    marks.text = text.to_owned();
                }
            }
            marks.pointer = 2;
            return marks;
        }
        let mut on_line = None;
        if self.cursor.edge.is_some() || !self.cursor.more.is_empty() {
            self.trace();
        }
        if let Some(edge) = self.drawn_edge().map(|e| e.id) {
            (marks.bends, marks.hot_bend, on_line) = self.handle_marks(scale);
            let route = self.active().route(edge);
            marks.route = route
                .map(|r| self.beside_labels(&r, scale))
                .unwrap_or_default();
            marks.ends = self.end_places();
            if let Some(label) = self.cursor.label {
                let mut spots = self.spots().iter();
                let spot = spots.find(|s| s.edge == edge && s.label == label);
                marks.labels = spot.map(|s| s.bounds).into_iter().collect();
            }
        } else if !self.cursor.more.is_empty() {
            marks.route = self.chosen_lines(scale);
            marks.shaded = true;
        }
        if self.brush.is_some() {
            let hit = self.at.is_some_and(|p| self.brush_hits(p, scale));
            marks.pointer = if hit { 3 } else { 0 };
            return marks;
        }
        if self.cursor.connecting {
            marks.pointer = 1;
            if let Some(n) = self.cursor.pick.and_then(|id| self.shape(id)) {
                marks.target = Some(shape(n));
            } else if let Some(p) = self.at {
                self.hover_points(p, reach, scale, &mut marks);
            }
            return marks;
        }
        let Some(p) = self
            .at
            .filter(|_| self.cursor.drag.is_none() && self.cursor.marquee.is_none())
        else {
            return marks;
        };
        if marks.ends.iter().any(|(at, _)| distance(*at, p) <= reach) {
            marks.pointer = 2;
            return marks;
        }
        let label = if self.handle_at(p, scale).is_some() {
            None
        } else {
            self.label_at(p, scale)
        };
        if label.is_some() && label.map(|(edge, _)| edge) == self.drawn_edge().map(|e| e.id) {
            marks.pointer = 2;
            return marks;
        }
        if let Some(pointer) = on_line {
            marks.pointer = pointer;
            return marks;
        }
        if let Some(handle) = self.resize_direction(p, 6. / scale) {
            marks.pointer = handle;
            marks.arrows = self.side_arrows(scale);
            return marks;
        }
        marks.arrows = self.side_arrows(scale);
        let arrow = marks
            .arrows
            .iter()
            .find(|(at, _)| distance(*at, p) <= reach);
        if let Some((_, angle)) = arrow {
            // What a click does there.
            let dir = SIDES.iter().find(|(_, a)| a == angle).map(|(dir, _)| *dir);
            let next = self
                .node()
                .zip(dir)
                .and_then(|(n, dir)| self.active().next_to(n.id, dir, ui.get_rtl()));
            marks.target = match next {
                Some(Next::Copy(b) | Next::Choose(b)) => Some((b, 0.)),
                Some(Next::Shape(id)) => self.shape(id).map(shape),
                None => None,
            };
            marks.pointer = 1;
            return marks;
        }
        if label.is_some() {
            marks.pointer = 2;
            return marks;
        }
        self.hover_points(p, reach, scale, &mut marks);
        if marks.hot.is_some() {
            marks.pointer = 1;
        } else if self.session.hit_test_node(self.page, p.0, p.1).is_some() {
            marks.pointer = 2;
        } else if self.line_at(p, LINE / scale).is_some() {
            marks.pointer = 3;
        }
        marks
    }

    /// A line without the parts behind its own labels, so that they can be
    /// read while it is selected.
    fn beside_labels(&self, route: &rosoom_core::edit::Route, scale: f32) -> Vec<Vec<Point>> {
        // The box that is drawn around a selected label.
        let pad = 5. / scale;
        let labels: Vec<_> = self
            .spots()
            .iter()
            .filter(|s| s.edge == route.id)
            .map(|s| {
                let b = s.bounds;
                Box2::new(b.x - pad, b.y - pad, b.w + 2. * pad, b.h + 2. * pad)
            })
            .collect();
        if labels.is_empty() {
            return vec![route.points.clone()];
        }
        route.outside(&labels)
    }

    /// The lines of several selected connectors.
    fn chosen_lines(&self, scale: f32) -> Vec<Vec<Point>> {
        let chosen: std::collections::HashSet<_> = self.chosen().into_iter().collect();
        let routes = self.lines.iter().flat_map(|(_, routes, _)| routes);
        let mut lines: Vec<Vec<Point>> = routes
            .filter(|r| chosen.contains(&r.id))
            .flat_map(|r| self.beside_labels(r, scale))
            .collect();
        // The stage draws every piece by itself. A very long selection is
        // shown with fewer, but its curves stay curves.
        for off in [0.25, 0.5, 1.] {
            if lines.iter().map(Vec::len).sum::<usize>() <= 4000 {
                break;
            }
            for line in &mut lines {
                *line = with_fewer_points(line, off / scale);
            }
        }
        lines
    }

    /// The points of the shape under the pointer. The one selected shape has
    /// its size handles there, and arrows beside it instead.
    fn hover_points(&self, p: Point, reach: f32, scale: f32, marks: &mut Marks) {
        let Some(n) = self.over(p, reach).filter(|n| {
            self.cursor.connecting
                || !(self.in_cell() || self.cursor.nodes.len() == 1 && self.cursor.nodes[0] == n.id)
        }) else {
            return;
        };
        let points = self.points(n, scale);
        marks.hot = Self::nearest(&points, p, reach);
        marks.ports = points.into_iter().map(|(_, at)| at).collect();
    }

    /// The pointer for the size handle here: 4 up-down, 5 sideways, 6 and 7 diagonal.
    fn resize_direction(&self, p: Point, tolerance: f32) -> Option<i32> {
        let n = self
            .node()
            .filter(|n| self.cursor.nodes.len() == 1 && !n.group)?;
        let drag = Drag::begin(n, p, tolerance);
        if drag.handle == (0., 0.) {
            return None;
        }
        let (x, y) = rotate(drag.handle, drag.angle);
        let eighth = (y.atan2(x) / std::f32::consts::FRAC_PI_4).round() as i32;
        Some([5, 6, 4, 7][eighth.rem_euclid(4) as usize])
    }

    /// A press that starts or moves a connector. False leaves it to selecting.
    pub(super) fn link_down(&mut self, ui: &EditorWindow, p: Point, shift: bool) -> Result<bool> {
        let scale = ui.get_scale().max(0.05);
        let reach = GRAB / scale;
        let begin = |fixed| Link {
            fixed,
            edge: None,
            start: false,
            pressed: p,
            moved: false,
            side: None,
        };
        let arrows = self.side_arrows(scale);
        self.cursor.offer = None;
        self.cursor.pick = None;
        if self.cursor.connecting {
            if let Some(link) = self.cursor.link {
                // The second click of two.
                self.finish(ui, link, self.aligned(&link, p, shift))?;
            } else if let Some(from) = self.terminal_at(ui, p, None) {
                self.cursor.link = Some(begin(from));
                self.cursor.nodes = match from {
                    Terminal::Node(id, _) => vec![id],
                    Terminal::Point(..) => Vec::new(),
                };
            }
            return Ok(true);
        }
        self.cursor.link = None;
        self.cursor.bend = None;
        self.cursor.held = None;
        if ui.get_duplicate_drag() {
            return Ok(false);
        }
        if let Some(edge) = self.drawn_edge() {
            let ends = self.end_places();
            let hit = ends
                .iter()
                .enumerate()
                .map(|(i, (at, _))| (distance(*at, p), i))
                .filter(|(gap, _)| *gap <= reach)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, i)) = hit
                && let Some(fixed) = edge.terminal(i == 1)
            {
                self.cursor.link = Some(Link {
                    edge: Some(edge.id),
                    start: i == 0,
                    ..begin(fixed)
                });
                return Ok(true);
            }
            let id = edge.id;
            if self.handle_at(p, scale).is_none()
                && let Some(label) = self.label_at(p, scale).filter(|(edge, _)| *edge == id)
                && self.label_down(label, p, shift)
            {
                return Ok(true);
            }
            if self.bend_down(ui, p) {
                return Ok(true);
            }
        }
        if shift {
            // A label stands for its line, when no shapes are selected.
            return Ok(self.cursor.nodes.is_empty()
                && self
                    .label_at(p, scale)
                    .is_some_and(|label| self.label_down(label, p, true)));
        }
        if self.resize_direction(p, 6. / scale).is_some() {
            return Ok(false);
        }
        if let Some(n) = self.node().map(|n| n.id)
            && let Some((_, angle)) = arrows.iter().find(|(at, _)| distance(*at, p) <= reach)
            && let Some((dir, _)) = SIDES.iter().find(|(_, a)| a == angle)
        {
            self.cursor.link = Some(Link {
                side: Some(*dir),
                ..begin(Terminal::Node(n, Port::Floating))
            });
            return Ok(true);
        }
        if let Some(label) = self.label_at(p, scale)
            && self.label_down(label, p, false)
        {
            return Ok(true);
        }
        let mut marks = Marks::default();
        self.hover_points(p, reach, scale, &mut marks);
        if marks.hot.is_some()
            && let Some(from) = self.terminal_at(ui, p, None)
        {
            self.cursor.link = Some(begin(from));
            return Ok(true);
        }
        Ok(false)
    }

    /// Follow the pointer. False when no connector is being drawn.
    pub(super) fn link_drag(&mut self, ui: &EditorWindow, p: Point) -> bool {
        if self.bend_drag(ui, p) || self.label_drag(ui, p) {
            return true;
        }
        let far = CLICK / ui.get_scale().max(0.05);
        let connecting = self.cursor.connecting;
        let Some(link) = &mut self.cursor.link else {
            return false;
        };
        link.moved |= connecting || distance(link.pressed, p) > far;
        if link.moved {
            self.cursor.pick = None;
        }
        self.show_marks(ui);
        true
    }

    /// Let go. False when no connector was being drawn.
    pub(super) fn link_up(&mut self, ui: &EditorWindow, p: Point, shift: bool) -> Result<bool> {
        if self.bend_up(ui, p, shift)? || self.label_up(ui, p, shift)? {
            return Ok(true);
        }
        let Some(link) = self.cursor.link else {
            return Ok(self.cursor.connecting);
        };
        let far = CLICK / ui.get_scale().max(0.05);
        if distance(link.pressed, p) > far {
            self.finish(ui, link, self.aligned(&link, p, shift))?;
        } else if self.cursor.connecting {
            // The first click of two. The connector follows the pointer now.
            // On the empty page only a drag starts one.
            if matches!(link.fixed, Terminal::Point(..)) {
                self.cursor.link = None;
            }
        } else if let Some(dir) = link.side {
            self.cursor.link = None;
            self.grow(ui, dir, false)?;
        } else {
            self.cursor.link = None;
            if link.edge.is_none() {
                // Just a click: it selects the shape, as anywhere else on it.
                self.select_down(ui, p, false)?;
                self.cursor.drag = None;
            }
        }
        Ok(true)
    }

    /// The press became something else, such as a right click.
    pub(super) fn link_cancel(&mut self, ui: &EditorWindow) -> Result<()> {
        self.cursor.bend = None;
        self.cursor.held = None;
        if self.cursor.connecting {
            return Ok(());
        }
        if let Some(link) = self.cursor.link.take()
            && !link.moved
            && link.edge.is_none()
            && link.side.is_none()
        {
            self.select_down(ui, link.pressed, false)?;
        }
        Ok(())
    }

    /// Is a connector being drawn, or its end being moved, and shows it?
    pub(super) fn link_shows(&self) -> bool {
        self.cursor
            .link
            .is_some_and(|link| link.moved || self.cursor.pick.is_some())
    }

    /// End a connector that no letting go of the pointer ends: one drawn with
    /// two clicks, or from the keyboard. False when there is none.
    pub(super) fn settle_link(&mut self, ui: &EditorWindow) -> Result<bool> {
        let Some(link) = self.cursor.link else {
            return Ok(false);
        };
        if let Some(id) = self.cursor.pick {
            self.join(ui, link, Terminal::Node(id, Port::Floating))?;
        } else if self.cursor.connecting {
            let p = self.at.context("the pointer is away")?;
            self.finish(ui, link, self.aligned(&link, p, self.shift))?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn finish(&mut self, ui: &EditorWindow, link: Link, p: Point) -> Result<()> {
        let to = self.terminal_at(ui, p, Some(link.fixed));
        self.cursor.link = None;
        let Some(to) = to else {
            // Back on the shape it came from.
            return Ok(());
        };
        self.join(ui, link, to)
    }

    fn join(&mut self, ui: &EditorWindow, link: Link, to: Terminal) -> Result<()> {
        if let Some(id) = link.edge {
            self.session.set_terminal(self.page, id, link.start, to)?;
            return Ok(());
        }
        if link.fixed == to {
            return Ok(());
        }
        let layer = ui.get_layer() as usize;
        let kind = self.kind_between(link.fixed, to);
        let id = self
            .session
            .connect(self.page, layer, link.fixed, to, kind, "")?;
        let offer = match to {
            Terminal::Point(x, y) => {
                let from = self.place_of(link.fixed).unwrap_or((x, y));
                let (dx, dy) = (x - from.0, y - from.1);
                let dir = if dx.abs() >= dy.abs() {
                    (1f32.copysign(dx), 0.)
                } else {
                    (0., 1f32.copysign(dy))
                };
                Some(Offer {
                    from: link.fixed,
                    dir,
                    at: (x, y),
                    drawn: Some(self.session.revision()),
                    copy: None,
                    choose: true,
                })
            }
            Terminal::Node(..) => None,
        };
        self.cursor = Cursor {
            edge: Some(id),
            offer,
            ..Default::default()
        };
        Ok(())
    }

    /// Add the chosen shape at the end of the connector, or leave it as it is.
    pub(super) fn take_offer(&mut self, ui: &EditorWindow, choice: i32) -> Result<()> {
        let Some(offer) = self.cursor.offer.take() else {
            return Ok(());
        };
        let Some(&kind) = usize::try_from(choice).ok().and_then(|i| OFFERS.get(i)) else {
            return Ok(());
        };
        tracing::debug!(replacement = offer.copy.is_some(), "quick add shape chosen");
        let source = match offer.from {
            Terminal::Node(id, _) => self.shape(id),
            Terminal::Point(..) => None,
        };
        // The next shape is on the layer of the one before, whichever it is.
        let instead = offer.drawn.is_none();
        let layer = source
            .filter(|_| instead || offer.copy.is_some())
            .map_or(ui.get_layer() as usize, |n| n.layer);
        let plain = source.filter(|n| {
            !instead
                && n.frame.is_none()
                && !n.group
                && n.cloud_style.is_none()
                && n.kind != NodeKind::TextBox
        });
        let (w, h) = if kind == NodeKind::TextBox {
            (120., 36.)
        } else {
            plain.map_or((140., 80.), |n| {
                (n.bounds.w.clamp(24., 400.), n.bounds.h.clamp(24., 400.))
            })
        };
        let (dx, dy) = offer.dir;
        let page = self.active();
        let around = source.map(|n| rotated_aabb(n.bounds, n.rotation_deg));
        let clear = |b: &Box2| {
            around.is_none_or(|o| {
                b.x >= o.x + o.w || o.x >= b.x + b.w || b.y >= o.y + o.h || o.y >= b.y + b.h
            })
        };
        let place = |(x, y): Point, (dx, dy): Point| {
            Box2::new(x + (dx - 1.) * w / 2., y + (dy - 1.) * h / 2., w, h)
        };
        let on_page = |b: Box2| {
            Box2::new(
                b.x.min(page.width - w).max(0.),
                b.y.min(page.height - h).max(0.),
                w,
                h,
            )
        };
        let asked = place(offer.at, (dx, dy));
        // At the border of the page there may be no room on that side of the
        // shape it comes from. Then it goes to another side, not on top.
        let others = around.into_iter().flat_map(|o| {
            let (cx, cy) = o.center();
            SIDES.map(|((dx, dy), _)| {
                let at = (cx + dx * (o.w / 2. + 80.), cy + dy * (o.h / 2. + 80.));
                place(at, (dx, dy))
            })
        });
        let b = std::iter::once(asked)
            .chain(others)
            .map(on_page)
            .find(clear)
            .unwrap_or(asked);
        // Nothing looks like a lane, a table or a row but another one.
        let like = source.filter(|_| !instead).map(|n| n.id);
        if offer.drawn == Some(self.session.revision()) {
            // The connector and its shape become one step to undo.
            self.session.undo();
        }
        let (_, node) =
            self.session
                .connect_new(self.page, layer, offer.from, (kind, b), like, self.kind)?;
        self.cursor = Cursor {
            nodes: vec![node],
            ..Default::default()
        };
        Ok(())
    }

    /// The Escape key. False when nothing was under way, so the selection goes.
    pub(super) fn give_up(&mut self) -> bool {
        let c = &mut self.cursor;
        c.pick = None;
        // One press leaves the connector tool, also after the first shape.
        std::mem::take(&mut c.connecting)
            | c.link.take().is_some()
            | c.bend.take().is_some()
            | c.held.take().is_some()
            | c.typing.take().is_some()
            | c.writing.take().is_some()
            | c.grip.take().is_some()
            | c.label.take().is_some()
            | c.offer.take().is_some()
            | c.drag.take().is_some()
            | c.marquee.take().is_some()
    }

    /// Connect the two selected shapes, or start at the selected one.
    pub(super) fn link_selection(&mut self, ui: &EditorWindow) -> Result<()> {
        // It is one tool or the other.
        self.brush = None;
        let nodes = std::mem::take(&mut self.cursor.nodes);
        self.cursor = Cursor {
            connecting: true,
            ..Default::default()
        };
        let link = |id| Link {
            fixed: Terminal::Node(id, Port::Floating),
            edge: None,
            start: false,
            pressed: (0., 0.),
            moved: true,
            side: None,
        };
        match nodes[..] {
            [from, to] => self.join(ui, link(from), Terminal::Node(to, Port::Floating))?,
            [from] => {
                self.cursor.nodes = nodes;
                self.cursor.link = Some(link(from));
            }
            _ => {}
        }
        Ok(())
    }

    /// Shapes in reading order.
    pub(super) fn in_order(&self, rtl: bool) -> Vec<u64> {
        let page = self.active();
        let mut open: std::collections::HashSet<_> = page.selectable().into_iter().collect();
        if self.cursor.connecting {
            // Lines go from row to row.
            let tables: Vec<_> = open.iter().copied().collect();
            open.extend(tables.into_iter().flat_map(|id| page.linkable_rows(id)));
        }
        let mut shapes: Vec<_> = page.nodes.iter().filter(|n| open.contains(&n.id)).collect();
        shapes.sort_by(|a, b| {
            let ((ax, ay), (bx, by)) = (a.bounds.center(), b.bounds.center());
            let side = if rtl {
                bx.total_cmp(&ax)
            } else {
                ax.total_cmp(&bx)
            };
            ay.total_cmp(&by).then(side)
        });
        shapes.into_iter().map(|n| n.id).collect()
    }

    fn neighbour(&self, from: Point, (dx, dy): Point, among: &[u64]) -> Option<u64> {
        among
            .iter()
            .filter_map(|id| {
                let (x, y) = self.shape(*id)?.bounds.center();
                let (x, y) = (x - from.0, y - from.1);
                let along = x * dx + y * dy;
                let across = (x * dy - y * dx).abs();
                (along > 1. && across <= along * 2.).then_some((along + across * 2., *id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id)
    }

    /// A key on the drawing. False when the key has nothing to do there. What an
    /// arrow key does while it is held down is one step to undo.
    pub(super) fn navigate(
        &mut self,
        ui: &EditorWindow,
        key: Nav,
        large: bool,
        repeats: bool,
    ) -> Result<bool> {
        static CLOCK: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
        let way = match key {
            Nav::Left => (-1, 0),
            Nav::Right => (1, 0),
            Nav::Up => (0, -1),
            Nav::Down => (0, 1),
            _ => {
                self.session.let_go();
                return self.navigate_by(ui, key, large);
            }
        };
        let shapes = self.cursor.nodes.iter().map(|id| Cell::Shape(*id));
        let lines = self.chosen().into_iter().map(Cell::Line);
        let held = Held {
            way,
            page: self.page,
            cells: shapes.chain(lines).collect(),
        };
        self.session.press(held, repeats, CLOCK.elapsed());
        let done = self.navigate_by(ui, key, large);
        self.session.pressed();
        done
    }

    fn navigate_by(&mut self, ui: &EditorWindow, key: Nav, large: bool) -> Result<bool> {
        let rtl = ui.get_rtl();
        let dir = match key {
            Nav::Left => Some((-1., 0.)),
            Nav::Right => Some((1., 0.)),
            Nav::Up => Some((0., -1.)),
            Nav::Down => Some((0., 1.)),
            _ => None,
        };
        let cycle = |list: &[u64], now: Option<u64>| -> Option<u64> {
            let len = list.len();
            let now = now.and_then(|id| list.iter().position(|v| *v == id));
            let next = match (now, key == Nav::Previous) {
                (None, false) => 0,
                (None, true) => len.checked_sub(1)?,
                (Some(i), false) => (i + 1) % len,
                (Some(i), true) => (i + len - 1) % len,
            };
            list.get(next).copied()
        };
        if self.cursor.connecting {
            if matches!(key, Nav::Later | Nav::Earlier) {
                return Ok(false);
            }
            let source = match self.cursor.link.map(|l| l.fixed) {
                Some(Terminal::Node(id, _)) => Some(id),
                _ => None,
            };
            let mut open = self.in_order(rtl);
            if key == Nav::Accept {
                let Some(pick) = self.cursor.pick else {
                    return Ok(true);
                };
                let to = Terminal::Node(pick, Port::Floating);
                if let Some(link) = self.cursor.link {
                    self.join(ui, link, to)?;
                } else {
                    self.cursor.link = Some(Link {
                        fixed: to,
                        edge: None,
                        start: false,
                        pressed: (0., 0.),
                        moved: true,
                        side: None,
                    });
                    self.cursor.nodes = vec![pick];
                    self.cursor.pick = None;
                    self.at = None;
                }
                return Ok(true);
            }
            self.at = None;
            let now = self.cursor.pick.or(source);
            if let (Some(dir), Some(from)) = (dir, now.and_then(|id| self.shape(id))) {
                let from = from.bounds.center();
                open.retain(|id| Some(*id) != source);
                self.cursor.pick = self.neighbour(from, dir, &open).or(self.cursor.pick);
            } else {
                let mut next = cycle(&open, now);
                if next == source {
                    next = cycle(&open, next).filter(|id| Some(*id) != source);
                }
                self.cursor.pick = next;
            }
            return Ok(true);
        }
        if let Some(done) = self.table_key(key, rtl)? {
            return Ok(done);
        }
        if let Some(done) = self.pool_key(key, rtl)? {
            return Ok(done);
        }
        let Some((dx, dy)) = dir else {
            if matches!(key, Nav::Later | Nav::Earlier) {
                return Ok(self.walk_grips(key == Nav::Earlier));
            }
            if key == Nav::Accept {
                return Ok(false);
            }
            // Tab walks the drawing once something is selected. Before that,
            // and after Escape, it moves on through the window.
            let now = self.cursor.edge.or(self.cursor.nodes.last().copied());
            let now = now.or(self.cursor.fixed.last().copied());
            if now.is_none() {
                return Ok(false);
            }
            let page = self.active();
            let mut list = self.in_order(rtl);
            let shapes = list.len();
            list.extend(page.open_lines());
            // What is locked comes last. It can only be unlocked.
            let free = list.len();
            list.extend(page.locked_cells());
            let next = cycle(&list, now);
            let at = next.and_then(|id| list.iter().position(|v| *v == id));
            let within = |from: usize, to: usize| {
                next.filter(|_| at.is_some_and(|at| (from..to).contains(&at)))
            };
            self.cursor = Cursor {
                nodes: within(0, shapes).into_iter().collect(),
                edge: within(shapes, free),
                fixed: within(free, list.len()).into_iter().collect(),
                ..Default::default()
            };
            return Ok(true);
        };
        let step = match (grid_step(ui), large) {
            (0., false) => 1.,
            (0., true) => 10.,
            (grid, false) => grid,
            (grid, true) => grid * 5.,
        };
        self.cursor.offer = None;
        if self.nudge_grip(dx * step, dy * step)? || self.nudge_label(dx * step, dy * step)? {
            return Ok(true);
        }
        if self.cursor.edge.is_some() {
            self.session
                .move_edges(self.page, &self.chosen(), dx * step, dy * step)?;
        } else if !self.cursor.fixed.is_empty() {
            // It stays where it is.
        } else if self.cursor.nodes.is_empty() {
            self.cursor.nodes = self.in_order(rtl).first().copied().into_iter().collect();
            if self.cursor.nodes.is_empty() {
                let locked = self.active().locked_cells();
                self.cursor.fixed = locked.first().copied().into_iter().collect();
            }
        } else {
            let (sx, sy) = if let [id] = self.cursor.nodes.as_slice()
                && self.active().rack_unit(*id).is_some()
                && let Some(n) = self.shape(*id)
            {
                (n.bounds.w, n.bounds.h)
            } else {
                (step, step)
            };
            self.session
                .move_selection(self.page, &self.cursor.nodes, dx * sx, dy * sy)?;
        }
        Ok(true)
    }

    /// What the selection is, for a screen reader.
    pub(super) fn describe(&self, rtl: bool) -> String {
        let page_math = self.active().paper.math;
        let name = |id: u64| {
            self.shape(id).map_or_else(String::new, |n| {
                let raw_label = if n.cell_math(page_math) && rosoom_core::math::has_math(&n.label) {
                    rosoom_core::math::spoken_label(&n.label, rtl)
                } else {
                    n.label.clone()
                };
                let label = raw_label.split_whitespace().collect::<Vec<_>>().join(" ");
                let label = match (label.is_empty(), n.description()) {
                    (_, "") => label,
                    (true, description) => description.to_owned(),
                    (false, description) => format!("{label}. \u{2068}{description}\u{2069}"),
                };
                if let Some(role) = rosoom_core::shapes::entry(&n.source_style).filter(|e| {
                    matches!(
                        e.group,
                        "Chen"
                            | "Network"
                            | "ArchiMate"
                            | "SysML"
                            | "Value stream"
                            | "Floor plan"
                            | "Electrical"
                            | "Pipes and P&ID"
                            | "Fluid power"
                    ) || e.key == "cloud"
                        || (e.group == "UML" && e.key != "partialRectangle")
                }) {
                    let kind = if rtl { role.ar } else { role.en };
                    let mut kind = kind.to_owned();
                    if let Some(unit) = self.active().rack_unit(id) {
                        if rtl {
                            kind.push_str(&format!("، الوحدة {unit}"));
                        } else {
                            kind.push_str(&format!(", unit {unit}"));
                        }
                    }
                    if self.active().wall_host(id).is_some() {
                        if rtl {
                            kind.push_str("، على الجدار");
                        } else {
                            kind.push_str(", on wall");
                        }
                    }
                    let effective_label = if label.is_empty() {
                        self.active().dimension_text(id).unwrap_or_default()
                    } else {
                        label
                    };
                    return if effective_label.is_empty() {
                        kind
                    } else {
                        format!("{kind} «\u{2068}{effective_label}\u{2069}»")
                    };
                }
                if !label.is_empty() {
                    return format!("«\u{2068}{label}\u{2069}»");
                }
                if let Some(words) = self.row_words(id) {
                    return format!("«\u{2068}{words}\u{2069}»");
                }
                (if rtl {
                    "شكل بلا تسمية"
                } else {
                    "unlabeled shape"
                })
                .into()
            })
        };
        if let Some(text) = self.describe_crop(rtl) {
            return text;
        }
        let source = self.cursor.link.map(|link| link.fixed);
        if let Some(pick) = self.cursor.pick {
            let to = name(pick);
            return match (source, rtl) {
                (Some(Terminal::Node(id, _)), true) => format!("توصيل {} إلى {to}", name(id)),
                (Some(Terminal::Node(id, _)), false) => format!("Connect {} to {to}", name(id)),
                (_, true) => format!("توصيل من {to}"),
                (_, false) => format!("Connect from {to}"),
            };
        }
        if let Some(part) = self.describe_grip(rtl) {
            return part;
        }
        if !self.cursor.nodes.is_empty() && !self.cursor.more.is_empty() {
            let shapes = self.cursor.nodes.len();
            let lines = self.cursor.more.len();
            return if rtl {
                format!("الأشكال المحددة: {shapes}، الموصلات المحددة: {lines}")
            } else {
                format!("Shapes selected: {shapes}, connectors selected: {lines}")
            };
        }
        if !self.cursor.more.is_empty() {
            let count = self.cursor.more.len() + 1;
            return if rtl {
                format!("الموصلات المحددة: {count}")
            } else {
                format!("{count} connectors selected")
            };
        }
        if let Some((e, label, text)) = self
            .drawn_edge()
            .zip(self.cursor.label)
            .and_then(|(e, label)| Some((e, label, e.label_text(label)?)))
        {
            let has_math = match label {
                None => e.cell_math(page_math),
                Some(lid) => e
                    .labels
                    .iter()
                    .find(|l| l.id == lid)
                    .is_some_and(|l| l.cell_math(e, page_math)),
            };
            let spoken = if has_math && rosoom_core::math::has_math(text) {
                rosoom_core::math::spoken_label(text, rtl)
            } else {
                text.to_owned()
            };
            let text = spoken.split_whitespace().collect::<Vec<_>>().join(" ");
            return if rtl {
                format!("تسمية الموصل «\u{2068}{text}\u{2069}»")
            } else {
                format!("Connector label «\u{2068}{text}\u{2069}»")
            };
        }
        if let Some(edge) = self.drawn_edge() {
            let end = |t: Option<(u64, Port)>| {
                t.map_or_else(
                    || {
                        (if rtl {
                            "نهاية حرة"
                        } else {
                            "a free end"
                        })
                        .to_owned()
                    },
                    |(id, _)| name(id),
                )
            };
            let describe_end = |terminal, start| {
                let mut words = end(terminal);
                if let Some(count) = super::look::cardinality(&edge.stroke, start, rtl) {
                    words.push_str(&format!(" ({count})"));
                }
                words
            };
            let from = describe_end(edge.from_node, true);
            let to = describe_end(edge.to_node, false);
            return if rtl {
                format!("موصل من {from} إلى {to}")
            } else {
                format!("Connector from {from} to {to}")
            };
        }
        if let Some(text) = self.describe_part(rtl).or_else(|| self.describe_lane(rtl)) {
            return text + self.folded_words(rtl);
        }
        if let Some(text) = self.describe_fixed(rtl, name) {
            return text;
        }
        match self.cursor.nodes[..] {
            [] => (if rtl { "الرسم" } else { "Drawing" }).into(),
            [id] => {
                let folded = self.folded_words(rtl);
                if rtl {
                    format!("شكل {}{folded}", name(id))
                } else {
                    format!("Shape {}{folded}", name(id))
                }
            }
            _ => {
                let count = self.cursor.nodes.len();
                if rtl {
                    format!("الأشكال المحددة: {count}")
                } else {
                    format!("{count} shapes selected")
                }
            }
        }
    }

    pub(super) fn show_offer(&self, ui: &EditorWindow) {
        let offer = self.offered();
        if let Some(offer) = offer {
            let copy = offer.copy.and_then(|id| self.shape(id));
            if !offer.choose {
                ui.set_offer_row(-1);
            } else if !ui.get_offer_open() || ui.get_offer_row() < 0 {
                ui.set_offer_row(0);
            }
            // Below the arrow under the new shape, or above the one over it.
            let (x, y, above) = copy.map_or((offer.at.0, offer.at.1, offer.at.1), |n| {
                let b = n.seen_bounds();
                let gap = (ARROW_GAP + 6.) / ui.get_scale().max(0.05);
                (b.center().0, b.y + b.h + gap, b.y - gap)
            });
            ui.set_offer_x(x);
            ui.set_offer_y(y);
            ui.set_offer_flips(copy.is_some());
            ui.set_offer_above(above);
        }
        ui.set_offer_open(offer.is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_with_fewer_points_still_follows_its_curve() {
        let curve: Vec<Point> = (0..=1000)
            .map(|i| {
                let t = i as f32 / 1000. * std::f32::consts::PI;
                (200. * t.cos(), 200. * t.sin())
            })
            .collect();
        for off in [0.25, 1.] {
            let few = with_fewer_points(&curve, off);
            assert!(few.len() < 80 && few.len() > 10, "{}", few.len());
            assert_eq!((few[0], few.last()), (curve[0], curve.last()));
            let line = rosoom_core::edit::Route { id: 1, points: few };
            assert!(curve.iter().all(|p| line.distance(*p) <= off + 0.01));
        }
        // Corners stay corners, and a straight line needs only its ends.
        let square = [(0., 0.), (50., 0.), (100., 0.), (100., 80.)];
        let few = with_fewer_points(&square, 1.);
        assert_eq!(few, [(0., 0.), (100., 0.), (100., 80.)]);
    }

    #[test]
    fn a_held_arrow_key_is_one_step_to_undo() {
        use slint::Model;
        i_slint_backend_testing::init_no_event_loop();
        let ui = editor(None).unwrap();
        ui.invoke_insert(0);
        let left = || ui.get_boxes().iter().map(|b| b.left).next().unwrap();
        let first = left();
        // Pressed once and let go, then held for longer than there are steps.
        assert!(ui.invoke_navigate(Nav::Right, false, false));
        let second = left();
        assert!(second > first);
        for i in 0..200 {
            assert!(ui.invoke_navigate(Nav::Right, false, i > 0));
        }
        assert!(left() > second);
        ui.invoke_command(Command::Undo);
        assert_eq!(left(), second);
        ui.invoke_command(Command::Undo);
        assert_eq!(left(), first);
        assert!(ui.get_can_undo());
        ui.invoke_command(Command::Undo);
        assert_eq!(ui.get_nodes(), 0);
    }
}
