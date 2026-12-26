// SPDX-License-Identifier: MPL-2.0
//! The preview belongs to the cursor. Only Finish and pen release edit the page.
use super::*;
use InkAction::*;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(super) struct Draft {
    mode: InkAction,
    page: usize,
    revision: u64,
    layer: usize,
    id: Option<u64>,
    closed: bool,
    curved: bool,
    points: Vec<Point>,
    index: usize,
    tip: Point,
    held: bool,
    frame: Option<Instant>,
}

impl Draft {
    fn move_to(&mut self, p: Point) {
        self.tip = p;
        if let Some(v) = self.points.get_mut(self.index) {
            *v = p;
        }
    }

    fn key(&mut self, a: InkAction, large: bool) {
        let step = if large { 10. } else { 1. };
        let n = self.points.len();
        let (x, y) = self.tip;
        match a {
            Left => self.move_to((x - step, y)),
            Right => self.move_to((x + step, y)),
            Up => self.move_to((x, y - step)),
            Down => self.move_to((x, y + step)),
            Previous | Next if n > 0 => {
                self.index = (self.index + if a == Previous { n - 1 } else { 1 }) % n;
                self.tip = self.points[self.index];
            }
            Remove if n > 0 => {
                self.points.remove(self.index);
                self.index = self.index.min(self.points.len().saturating_sub(1));
                if let Some(p) = self.points.get(self.index) {
                    self.tip = *p;
                }
            }
            Add if n < 1002 => {
                self.index = (self.index + 1).min(n);
                let p = if n == 0 {
                    self.tip
                } else if self.index < n || self.closed && n > 1 {
                    let q = self.points[self.index % n];
                    ((x + q.0) / 2., (y + q.1) / 2.)
                } else {
                    (x + 20., y)
                };
                self.points.insert(self.index, p);
                self.tip = p;
            }
            _ => {}
        }
    }

    fn show(&self, ui: &EditorWindow) {
        let mut line = self.points.clone();
        if self.closed && line.len() > 2 {
            line.push(line[0]);
        }
        if self.curved && line.len() > 2 {
            line = rosoom_core::edit::outline_curve(&line);
        }
        ui.set_ink_line(connect::page_line(&[&line]));
        let dot = |(x, y): Point, active: bool| PointView {
            x,
            y,
            length: if active { 1. } else { 0. },
            ..Default::default()
        };
        if self.points.is_empty() || self.mode == Pen && self.held {
            ui.set_ink_points(model(std::iter::once(dot(self.tip, true))));
        } else {
            ui.set_ink_points(model(
                self.points
                    .iter()
                    .enumerate()
                    .map(|(i, &p)| dot(p, i == self.index)),
            ));
        }
        let i = (self.index + 1).min(self.points.len());
        let n = self.points.len();
        let (x, y) = self.tip;
        let name = match self.mode {
            Pen => ["Freehand", "رسم حر"],
            Polygon => ["Polygon", "مضلع"],
            Curve => ["Curve", "منحنى"],
            Edit => ["Edit", "تحرير"],
            _ => ["Polyline", "خط متعدد المقاطع"],
        };
        let status = if ui.get_rtl() {
            format!(
                "النقطة {i} من {n}، س {x:.1}، ص {y:.1} · الأسهم للتحريك، مسافة للإضافة، Delete للحذف، Esc للإلغاء"
            )
        } else {
            format!(
                "Point {i} of {n}, x {x:.1}, y {y:.1} · Arrows move · Space adds · Delete removes · Esc cancels"
            )
        };
        ui.set_ink_status(format!("{} · {status}", name[usize::from(ui.get_rtl())]).into());
    }
}

impl Editor {
    pub(super) fn check_ink(&mut self, ui: &EditorWindow) {
        if let Some(d) = &self.cursor.ink
            && self.view.is_none()
            && d.page == self.page
            && d.revision == self.session.revision()
        {
            return;
        }
        self.cursor.ink = None;
        if !ui.get_ink_status().is_empty() {
            ui.set_ink_status(Default::default());
            ui.set_ink_points(Default::default());
            ui.set_ink_line(Default::default());
        }
    }

    pub(super) fn ink_action(&mut self, ui: &EditorWindow, a: InkAction, large: bool) {
        tracing::debug!(?a, "outline command");
        ui.set_error(Default::default());
        if self.try_ink(ui, a, large).is_err() {
            tracing::debug!(?a, "outline command declined");
            let message = match a {
                Join | Pair => [
                    "Choose two open, straight-segment outlines on the same layer.",
                    "اختر مسارين مفتوحين بمقاطع مستقيمة في الطبقة نفسها.",
                ],
                Cut => [
                    "Choose a vertex on a polygon or an interior point on a polyline.",
                    "اختر رأسًا في مضلع أو نقطة داخلية في خط متعدد المقاطع.",
                ],
                Polyline | Polygon | Curve | Pen => [
                    "Choose an unlocked, visible layer.",
                    "اختر طبقة ظاهرة وغير مقفلة.",
                ],
                Finish | ClosePath => [
                    "Check the layer and points. A line needs two points and a polygon needs three.",
                    "تحقق من الطبقة والنقاط. يحتاج الخط إلى نقطتين والمضلع إلى ثلاث.",
                ],
                _ => [
                    "Select an editable outline and choose Edit path points.",
                    "حدّد مسارًا قابلًا للتحرير واختر تحرير نقاط المسار.",
                ],
            };
            ui.set_error(message[usize::from(ui.get_rtl())].into());
        }
    }

    fn try_ink(&mut self, ui: &EditorWindow, a: InkAction, large: bool) -> Result<()> {
        if a == Pair {
            self.flush()?;
            let first = self.cursor.edge.context("select first outline")?;
            let current = self.cursor.more.first().copied().unwrap_or(first);
            let edges = &self.active().edges;
            let start = edges
                .iter()
                .position(|e| e.id == current)
                .context("choose visible line")?;
            let layer = edges
                .iter()
                .find(|e| e.id == first)
                .context("select line")?
                .layer;
            let open: std::collections::HashSet<_> = self.open_edges().into_iter().collect();
            let next = edges[start + 1..]
                .iter()
                .chain(&edges[..=start])
                .find(|e| {
                    e.id != first
                        && open.contains(&e.id)
                        && e.layer == layer
                        && !e.curved
                        && e.from_point != e.to_point
                        && e.from_node.is_none()
                        && e.to_node.is_none()
                        && !e.stroke.start_arrow
                        && !e.stroke.end_arrow
                        && !e.orthogonal
                        && e.group_id.is_none()
                })
                .context("choose two open lines")?;
            let p = self.session.outline_points(self.page, next.id)?[0];
            let second = next.id;
            self.choose([first, second]);
            self.sync(ui)?;
            ui.set_selection_text(
                if ui.get_rtl() {
                    format!("مساران، يبدأ الثاني عند س {}، ص {}", p.0, p.1)
                } else {
                    format!("Two outlines, second starts at x {}, y {}", p.0, p.1)
                }
                .into(),
            );
            return Ok(());
        }
        if matches!(a, Polyline | Polygon | Curve | Pen | Edit) {
            self.flush()?;
            if a != Edit {
                ensure!(
                    self.active()
                        .layers
                        .get(ui.get_layer() as usize)
                        .is_some_and(|l| l.editable()),
                    "layer unavailable"
                );
            }
            let mut points = Vec::new();
            let mut closed = a == Polygon;
            let mut curved = a == Curve;
            let mut id = None;
            if a == Edit {
                ensure!(self.cursor.more.is_empty(), "choose one line");
                let selected = self.cursor.edge.context("select outline")?;
                points = self.session.outline_points(self.page, selected)?;
                closed = points.first() == points.last();
                if closed {
                    points.pop();
                }
                curved = self
                    .active()
                    .edges
                    .iter()
                    .any(|e| e.id == selected && e.curved);
                id = Some(selected);
            }
            let draft = Draft {
                mode: a,
                page: self.page,
                revision: self.session.revision(),
                layer: ui.get_layer() as usize,
                id,
                closed,
                curved,
                index: 0,
                tip: points
                    .first()
                    .copied()
                    .unwrap_or((self.active().width / 2., self.active().height / 2.)),
                points,
                held: false,
                frame: None,
            };
            self.brush = None;
            self.cursor = Cursor {
                ink: Some(Box::new(draft)),
                ..Default::default()
            };
            self.sync(ui)?;
        } else if matches!(a, Finish | Join | Cut | ClosePath) {
            self.flush()?;
            let before = self.session.clone();
            let cursor = self.cursor.clone();
            let id = if a == Join {
                let first = self.cursor.edge.context("choose lines")?;
                ensure!(self.cursor.more.len() == 1, "choose two");
                self.session
                    .join_outlines(self.page, first, self.cursor.more[0])?;
                first
            } else {
                let d = self.cursor.ink.as_ref().context("no draft")?;
                ensure!(
                    d.page == self.page && d.revision == self.session.revision(),
                    "stale draft"
                );
                let mut points = d.points.clone();
                if (d.closed || a == ClosePath) && points.first() != points.last() {
                    ensure!(points.len() >= 3, "need three points");
                    points.push(points[0]);
                }
                if let Some(id) = d.id {
                    self.session.edit_outline(
                        self.page,
                        id,
                        &points,
                        (a == Cut).then_some(d.index),
                    )?;
                    id
                } else {
                    ensure!(a != Cut, "choose outline");
                    self.session
                        .draw_outline(self.page, d.layer, &points, d.curved)?
                }
            };
            self.cursor = Cursor {
                edge: Some(id),
                ..Default::default()
            };
            if let Err(e) = self.sync(ui) {
                self.session = before;
                self.cursor = cursor;
                let _ = self.sync(ui);
                if let Some(d) = &self.cursor.ink {
                    d.show(ui);
                }
                return Err(e);
            }
            return Ok(());
        } else {
            self.cursor.ink.as_mut().context("no draft")?.key(a, large);
        }
        if let Some(d) = &self.cursor.ink {
            d.show(ui);
        }
        Ok(())
    }

    pub(super) fn ink_pointer(&mut self, ui: &EditorWindow, phase: Gesture, p: Point) {
        let Some(d) = self.cursor.ink.as_mut() else {
            return;
        };
        let scale = ui.get_scale().max(0.05);
        match phase {
            Gesture::Down => {
                ui.set_error(Default::default());
                d.held = true;
                if d.mode == Pen {
                    d.points.clear();
                }
                d.frame = None;
                let hit = d
                    .points
                    .iter()
                    .enumerate()
                    .map(|(i, &q)| (i, connect::distance(q, p)))
                    .filter(|(_, dist)| *dist <= 7. / scale)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((i, _)) = hit {
                    d.index = i;
                    d.tip = d.points[i];
                } else if d.points.len() < 1002 {
                    d.index = if d.mode == Edit {
                        (d.index + 1).min(d.points.len())
                    } else {
                        d.points.len()
                    };
                    d.points.insert(d.index, p);
                    d.tip = p;
                }
            }
            Gesture::Drag if d.held => {
                if d.mode == Pen {
                    if connect::distance(d.tip, p) * scale < 2. {
                        return;
                    }
                    if d.points.len() >= 1002 {
                        // Decimate in place, reserving room for the rest of a long stroke.
                        for i in 1..501 {
                            d.points[i] = d.points[2 * i];
                        }
                        d.points.truncate(501);
                    }
                    d.index = d.points.len();
                    d.points.push(p);
                    d.tip = p;
                } else {
                    d.move_to(p);
                }
                if d.frame
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(16))
                {
                    return;
                }
                d.frame = Some(Instant::now());
            }
            Gesture::Up if d.held => {
                d.held = false;
                if d.mode == Pen {
                    if d.tip != p {
                        if d.points.len() == 1002 {
                            d.points.pop();
                        }
                        d.points.push(p);
                    }
                    d.points = connect::with_fewer_points(&d.points, 0.65 / scale);
                    d.index = d.points.len().saturating_sub(1);
                    d.tip = p;
                    if d.points.len() > 1 {
                        self.ink_action(ui, Finish, false);
                        return;
                    }
                } else if d.frame.take().is_some() {
                    d.move_to(p);
                }
            }
            Gesture::Cancel => {
                self.cursor.ink = None;
                self.check_ink(ui);
                return;
            }
            _ => return,
        }
        d.show(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup(rtl: bool) -> (EditorWindow, Editor) {
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let ui = EditorWindow::new().unwrap();
        ui.set_rtl(rtl);
        let mut editor = Editor::new(
            DiagramSession::new_blank(800., 600.).unwrap(),
            None,
            None,
            None,
        );
        editor.sync(&ui).unwrap();
        (ui, editor)
    }

    #[test]
    fn keyboard_moves_and_inserts_points_in_page_coordinates() {
        for rtl in [false, true] {
            let (ui, mut s) = setup(rtl);
            for action in [Polygon, Add, Add, Add, Down, Finish] {
                s.try_ink(&ui, action, true).unwrap();
            }
            let id = s.cursor.edge.unwrap();
            let points = s.session.outline_points(0, id).unwrap();
            // The third point bisects the closing side, then moves down ten.
            let a = (400., 300.);
            let b = (420., 300.);
            let c = (410., 310.);
            assert_eq!(points, [a, b, c, a]);
            for action in [Edit, Next, Add, Right, Previous, Remove] {
                s.try_ink(&ui, action, false).unwrap();
            }
            assert!(
                ui.get_ink_status()
                    .contains(if rtl { "النقطة" } else { "Point" })
            );
            assert_eq!(s.session.outline_points(0, id).unwrap(), points);
            s.try_ink(&ui, Finish, false).unwrap();
            let changed = s.session.outline_points(0, id).unwrap();
            // Insert halfway from B to C, move right one, then delete B.
            assert_eq!(changed, [a, (416., 305.), c, a]);
            assert!(s.session.undo());
            assert_eq!(s.session.outline_points(0, id).unwrap(), points);
            assert!(s.session.redo());
            assert_eq!(s.session.outline_points(0, id).unwrap(), changed);
        }
    }

    #[test]
    fn pair_and_join_work_without_a_pointer() {
        let (ui, mut s) = setup(true);
        for a in [Polyline, Add, Add, Finish, Polyline, Down, Add, Add, Finish] {
            s.try_ink(&ui, a, false).unwrap();
        }
        s.try_ink(&ui, Pair, false).unwrap();
        assert_eq!(s.cursor.more.len(), 1);
        s.try_ink(&ui, Join, false).unwrap();
        assert_eq!(s.active().edges.len(), 1);
        assert!(s.session.undo());
        assert_eq!(s.active().edges.len(), 2);
    }

    #[test]
    fn pen_samples_are_bounded_and_only_release_changes_history() {
        let (ui, mut s) = setup(false);
        let rev = s.session.revision();
        s.try_ink(&ui, Pen, false).unwrap();
        s.ink_pointer(&ui, Gesture::Down, (10., 20.));
        for i in 0..3000 {
            s.ink_pointer(
                &ui,
                Gesture::Drag,
                (50. + (i % 500) as f32, if i % 2 == 0 { 50. } else { 250. }),
            );
        }
        assert_eq!(s.session.revision(), rev);
        assert!(s.cursor.ink.as_ref().unwrap().points.len() <= 1002);
        s.ink_pointer(&ui, Gesture::Up, (400., 100.));
        let points = s.session.outline_points(0, s.cursor.edge.unwrap()).unwrap();
        assert_eq!(points.first(), Some(&(10., 20.)));
        assert_eq!(points.last(), Some(&(400., 100.)));
        assert!(s.session.undo());
        assert!(s.active().edges.is_empty());
    }

    #[test]
    fn dragging_a_control_and_cancelling_leaves_the_curve_intact() {
        let (ui, mut s) = setup(true);
        s.try_ink(&ui, Curve, false).unwrap();
        for p in [(10., 20.), (300., 400.), (500., 100.)] {
            s.ink_pointer(&ui, Gesture::Down, p);
            s.ink_pointer(&ui, Gesture::Up, p);
        }
        s.try_ink(&ui, Finish, false).unwrap();
        let rev = s.session.revision();
        s.try_ink(&ui, Edit, false).unwrap();
        s.ink_pointer(&ui, Gesture::Down, (300., 400.));
        s.ink_pointer(&ui, Gesture::Drag, (200., 300.));
        assert_eq!(s.cursor.ink.as_ref().unwrap().points[1], (200., 300.));
        s.ink_pointer(&ui, Gesture::Cancel, (0., 0.));
        assert_eq!(s.session.revision(), rev);
        assert!(ui.get_ink_status().is_empty());
        assert_eq!(s.active().edges[0].waypoints, [(300., 400.)]);
    }
}
