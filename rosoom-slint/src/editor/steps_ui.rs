// SPDX-License-Identifier: MPL-2.0
//! Moving-dash connector animation and step-by-step diagram playback (#117).
//! Honors OS reduced-motion preferences and Arabic right-to-left reading order.
use super::*;
use rosoom_core::edit::{Cell, StepGroup};

fn diagram_is_rtl(page: &DiagramPage, ui_rtl: bool) -> bool {
    for node in &page.nodes {
        if let Some(rtl) = node.rtl {
            return rtl;
        }
        if node.label.chars().any(char::is_alphabetic) {
            return label_rtl(None, &node.label);
        }
    }
    ui_rtl
}

fn union_box(area: Option<Box2>, b: Box2) -> Box2 {
    match area {
        None => b,
        Some(a) => {
            let x0 = a.x.min(b.x);
            let y0 = a.y.min(b.y);
            let x1 = (a.x + a.w).max(b.x + b.w);
            let y1 = (a.y + a.h).max(b.y + b.h);
            Box2::new(x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0))
        }
    }
}

fn step_bounds(page: &DiagramPage, group: &StepGroup) -> Option<Box2> {
    let mut area: Option<Box2> = None;
    for id in &group.nodes {
        if let Some(node) = page.nodes.iter().find(|n| n.id == *id) {
            area = Some(union_box(area, node.bounds));
        }
    }
    if area.is_none() {
        for id in &group.edges {
            if let Some(route) = page.route(*id) {
                for &(x, y) in &route.points {
                    area = Some(union_box(area, Box2::new(x - 8.0, y - 8.0, 16.0, 16.0)));
                }
            }
        }
    }
    area
}

fn step_caption(
    page: &DiagramPage,
    group: &StepGroup,
    index: usize,
    total: usize,
    rtl: bool,
) -> String {
    let first_label = group
        .nodes
        .iter()
        .filter_map(|id| page.nodes.iter().find(|n| n.id == *id))
        .map(|n| n.label.trim())
        .find(|s| !s.is_empty())
        .or_else(|| {
            group
                .edges
                .iter()
                .filter_map(|id| page.edges.iter().find(|e| e.id == *id))
                .map(|e| e.label.trim())
                .find(|s| !s.is_empty())
        });
    let num = index + 1;
    let base = if rtl {
        format!("الخطوة {num} من {total}")
    } else {
        format!("Step {num} of {total}")
    };
    match first_label {
        Some(text) => {
            let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let short: String = one_line.chars().take(60).collect();
            format!("{base} · \u{2068}{short}\u{2069}")
        }
        None if !group.label.trim().is_empty() => {
            let short: String = group.label.trim().chars().take(60).collect();
            format!("{base} · \u{2068}{short}\u{2069}")
        }
        None => base,
    }
}

impl Editor {
    pub(super) fn steps_selection(&self, s: &mut Selection) {
        if self.view.is_some() {
            return;
        }
        let edges = self.chosen_edges();
        if !edges.is_empty() {
            s.flow_animated = edges.iter().all(|e| e.flow_animation().is_some());
        }
        let cells: Vec<Cell> = if !self.cursor.nodes.is_empty() {
            self.cursor.nodes.iter().copied().map(Cell::Shape).collect()
        } else {
            self.chosen().into_iter().map(Cell::Line).collect()
        };
        if let [single] = cells.as_slice() {
            s.step_number = self
                .session
                .cell_step(self.page, *single)
                .map_or(0, |n| n.min(9999) as i32);
        } else if cells.len() > 1 {
            let first = self.session.cell_step(self.page, cells[0]);
            if let Some(step) = first
                && cells
                    .iter()
                    .skip(1)
                    .all(|c| self.session.cell_step(self.page, *c) == Some(step))
            {
                s.step_number = step.min(9999) as i32;
            }
        }
    }

    pub(super) fn refresh_steps(&mut self, ui: &EditorWindow, pan_to_step: bool) -> Result<()> {
        if !ui.get_steps_open() || self.view.is_some() {
            ui.set_steps_open(false);
            ui.set_step_count(0);
            ui.set_step_status(Default::default());
            return self.sync(ui);
        }
        let step_rtl = ui.get_step_rtl();
        let shown = self.session.shown_page(self.page);
        let (_, groups) = shown.presentation_steps(step_rtl);
        if groups.is_empty() {
            ui.set_steps_open(false);
            ui.set_step_count(0);
            let msg = if ui.get_rtl() {
                "لا توجد خطوات لعرضها في هذه الصفحة."
            } else {
                "There are no steps to show on this page."
            };
            ui.set_route_status(msg.into());
            tracing::debug!(page = self.page, "step playback skipped: empty page");
            return self.sync(ui);
        }
        let total = groups.len();
        let clamped = (ui.get_step_index().max(0) as usize).min(total - 1);
        let caption = step_caption(&shown, &groups[clamped], clamped, total, ui.get_rtl());
        let focus_box = pan_to_step
            .then(|| step_bounds(&shown, &groups[clamped]))
            .flatten();
        let page_size = (shown.width, shown.height);
        drop(shown);

        ui.set_step_count(total as i32);
        ui.set_step_index(clamped as i32);
        ui.set_step_status(caption.into());
        self.sync(ui)?;

        if let Some(bounds) = focus_box
            && (ui.get_zoom() > 0.0 || ui.get_pan_x() != 0.0 || ui.get_pan_y() != 0.0)
        {
            let raster = ui.get_raster_scale();
            let seen = ui.invoke_page_crop(page_size.0, page_size.1, raster);
            let [left, top, w, h] =
                [seen.left, seen.top, seen.w, seen.h].map(|v| v as f32 / raster.max(0.001));
            let within = bounds.x >= left
                && bounds.y >= top
                && bounds.x + bounds.w <= left + w
                && bounds.y + bounds.h <= top + h;
            if !within {
                let (cx, cy) = bounds.center();
                let scale = ui.get_scale();
                let target_x = (page_size.0 / 2.0 - cx) * scale;
                let target_y = (page_size.1 / 2.0 - cy) * scale;
                if ui.global::<Tokens>().get_reduced_motion() {
                    ui.invoke_pan_view(target_x, target_y);
                } else {
                    let cur_x = ui.get_pan_x();
                    let cur_y = ui.get_pan_y();
                    ui.invoke_pan_view(
                        cur_x + (target_x - cur_x) * 0.85,
                        cur_y + (target_y - cur_y) * 0.85,
                    );
                }
            }
        }
        Ok(())
    }

    pub(super) fn step_action(&mut self, ui: &EditorWindow, op: i32, arg: i32) -> Result<()> {
        match op {
            // Toggle step-by-step playback.
            0 => {
                if ui.get_steps_open() {
                    ui.set_steps_open(false);
                    ui.set_step_status(Default::default());
                    tracing::debug!(page = self.page, "closed step playback");
                    return self.sync(ui);
                }
                self.cursor = Cursor::default();
                let rtl = diagram_is_rtl(self.active(), ui.get_rtl());
                ui.set_step_rtl(rtl);
                ui.set_step_index(0);
                ui.set_steps_open(true);
                self.refresh_steps(ui, true)?;
                tracing::debug!(
                    page = self.page,
                    steps = ui.get_step_count(),
                    rtl,
                    reduced_motion = ui.global::<Tokens>().get_reduced_motion(),
                    "started step playback"
                );
                Ok(())
            }
            // Previous step.
            1 => {
                if !ui.get_steps_open() {
                    return Ok(());
                }
                let next = (ui.get_step_index() - 1).max(0);
                ui.set_step_index(next);
                self.refresh_steps(ui, true)?;
                tracing::debug!(step = next, total = ui.get_step_count(), "step previous");
                Ok(())
            }
            // Next step.
            2 => {
                if !ui.get_steps_open() {
                    return Ok(());
                }
                let last = (ui.get_step_count() - 1).max(0);
                let next = (ui.get_step_index() + 1).min(last);
                ui.set_step_index(next);
                self.refresh_steps(ui, true)?;
                tracing::debug!(step = next, total = ui.get_step_count(), "step next");
                Ok(())
            }
            // First (0) or Last (1) step.
            3 => {
                if !ui.get_steps_open() {
                    return Ok(());
                }
                let target = if arg == 0 {
                    0
                } else {
                    (ui.get_step_count() - 1).max(0)
                };
                ui.set_step_index(target);
                self.refresh_steps(ui, true)?;
                tracing::debug!(step = target, total = ui.get_step_count(), "step boundary");
                Ok(())
            }
            // Close step playback.
            4 => {
                if ui.get_steps_open() {
                    ui.set_steps_open(false);
                    ui.set_step_status(Default::default());
                    tracing::debug!(page = self.page, "exited step playback");
                    self.sync(ui)?;
                }
                Ok(())
            }
            // Toggle flowAnimation=1 on selected connectors.
            5 => {
                let edges = self.chosen();
                if edges.is_empty() {
                    return Ok(());
                }
                let all_on = self
                    .chosen_edges()
                    .iter()
                    .all(|e| e.flow_animation().is_some());
                let enable = !all_on;
                let changed = self.session.set_flow_animation(self.page, &edges, enable)?;
                if !enable && !self.active().has_flow_animation() {
                    self.flow_tick = 0;
                }
                tracing::debug!(
                    edges = edges.len(),
                    changed,
                    enabled = enable,
                    "toggled connector flow animation"
                );
                ui.set_route_status(
                    match (ui.get_rtl(), enable) {
                        (true, true) => "تم تفعيل تحريك تدفق الموصل",
                        (true, false) => "تم إيقاف تحريك تدفق الموصل",
                        (false, true) => "Connector flow animation on",
                        (false, false) => "Connector flow animation off",
                    }
                    .into(),
                );
                self.sync(ui)
            }
            // Set explicit step number (`arg > 0`) or clear step (`arg <= 0`) on selected cells.
            6 => {
                let mut cells: Vec<Cell> =
                    self.cursor.nodes.iter().copied().map(Cell::Shape).collect();
                cells.extend(self.chosen().into_iter().map(Cell::Line));
                if cells.is_empty() {
                    return Ok(());
                }
                let step = (arg > 0).then_some(arg as u32);
                let changed = self.session.set_cells_step(self.page, &cells, step)?;
                tracing::debug!(
                    targets = cells.len(),
                    changed,
                    step = arg,
                    "updated explicit cell step"
                );
                ui.set_route_status(
                    match (ui.get_rtl(), step) {
                        (true, Some(n)) => format!("عُيّنت الخطوة {n}"),
                        (true, None) => "أُزيل رقم الخطوة".into(),
                        (false, Some(n)) => format!("Assigned step {n}"),
                        (false, None) => "Cleared step number".into(),
                    }
                    .into(),
                );
                if ui.get_steps_open() {
                    self.refresh_steps(ui, false)
                } else {
                    self.sync(ui)
                }
            }
            // Assign reading-order steps across selected shapes (when >= 2) or all shapes on page.
            7 => {
                let rtl = if ui.get_steps_open() {
                    ui.get_step_rtl()
                } else {
                    diagram_is_rtl(self.active(), ui.get_rtl())
                };
                let only: Vec<u64> = if self.cursor.nodes.len() >= 2 {
                    self.cursor.nodes.clone()
                } else {
                    Vec::new()
                };
                let count = self.session.assign_reading_steps(self.page, &only, rtl)?;
                tracing::debug!(
                    page = self.page,
                    count,
                    rtl,
                    "numbered steps in reading order"
                );
                ui.set_route_status(
                    if ui.get_rtl() {
                        format!("رُقّمت {count} خطوة حسب اتجاه القراءة")
                    } else {
                        format!("Numbered {count} steps in reading order")
                    }
                    .into(),
                );
                if ui.get_steps_open() {
                    self.refresh_steps(ui, false)
                } else {
                    self.sync(ui)
                }
            }
            // Flip step reading direction (LTR <-> RTL) during playback.
            8 => {
                let next_rtl = !ui.get_step_rtl();
                ui.set_step_rtl(next_rtl);
                ui.set_step_index(0);
                tracing::debug!(rtl = next_rtl, "flipped step playback reading direction");
                self.refresh_steps(ui, true)
            }
            _ => Ok(()),
        }
    }
}

pub(super) fn wire(ui: &EditorWindow, state: &Rc<RefCell<Editor>>, installing: &Arc<AtomicBool>) {
    let weak = ui.as_weak();
    let (editor, frozen) = (state.clone(), installing.clone());
    ui.on_tick_flow(move || {
        let Some(w) = weak.upgrade() else { return };
        if is_frozen(&frozen, &w) || w.global::<Tokens>().get_reduced_motion() {
            return;
        }
        let Ok(mut s) = editor.try_borrow_mut() else {
            return;
        };
        if s.view.is_some() || s.live.is_on() || s.cursor.drag.is_some() {
            return;
        }
        if !s.active().has_flow_animation() {
            s.flow_tick = 0;
            w.set_has_flow_animation(false);
            return;
        }
        s.flow_tick = s.flow_tick.wrapping_add(1);
        let _ = s.sync(&w);
    });

    let weak = ui.as_weak();
    let (editor, frozen) = (state.clone(), installing.clone());
    ui.on_step_action(move |op, arg| {
        let Some(w) = weak.upgrade() else { return };
        if op != 4 && is_frozen(&frozen, &w) {
            tracing::debug!(op, "blocked step_action while frozen or view-only");
            return;
        }
        let mut s = editor.borrow_mut();
        w.set_error(Default::default());
        let done = if op == 4 {
            s.step_action(&w, 4, 0)
        } else {
            s.flush().and_then(|()| s.step_action(&w, op, arg))
        };
        if done.is_err() {
            let _ = s.sync(&w);
            w.set_error(
                if w.get_rtl() {
                    "تعذّر تنفيذ إجراء الخطوات."
                } else {
                    "Could not complete the step action."
                }
                .into(),
            );
        }
    });
}
