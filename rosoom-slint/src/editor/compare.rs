// SPDX-License-Identifier: MPL-2.0
//! Non-destructive diagram comparison controller (Story #122).
//!
//! Loads another `.drawio` / `.vsdx` (or imported) diagram version from disk
//! read-only without mutating either file or the active editing session,
//! populates the bilingual EN/AR navigable change list and canvas diff overlay,
//! and jumps to each changed item across pages with screen-reader announcements.

use super::*;
use rosoom_core::compare::{ComparisonReport, DiagramChange, compare_sessions};

const COMPARE_TYPES: &[&str] = &[
    "drawio",
    "dio",
    "xml",
    "vsdx",
    "vsdm",
    "vsd",
    "vstx",
    "vstm",
    "odg",
    "excalidraw",
    "graphml",
    "gliffy",
    "gon",
    "lucid",
    "rtb",
    "json",
];

pub(super) const IMPORT_PICKER_TYPES: &[&str] = &[
    "excalidraw",
    "graphml",
    "gliffy",
    "gon",
    "lucid",
    "rtb",
    "json",
    "svg",
];

#[derive(Default)]
pub(super) struct CompareState {
    report: Option<ComparisonReport>,
}

impl CompareState {
    pub fn clear(&mut self) {
        self.report = None;
    }

    pub fn is_active(&self) -> bool {
        self.report.is_some()
    }
}

fn load_baseline_session(path: &Path) -> Result<DiagramSession> {
    let bytes = read_file(path)?;
    if output_extension(path) == "odg"
        && let Ok((session, _)) = DiagramSession::from_odg(&bytes)
    {
        return Ok(session);
    }
    if let Ok(session) = DiagramSession::from_drawio(&bytes) {
        return Ok(session);
    }
    if let Ok(Some(imported)) =
        rosoom_core::import::import_diagram(&bytes, path.file_name().and_then(|s| s.to_str()))
    {
        return Ok(imported.session);
    }
    let doc = rosoom_core::parse_as(&bytes, &data::shown(Some(path)))?;
    ensure!(!doc.pages.is_empty(), "empty baseline diagram");
    if doc.pages.iter().all(|p| p.visio.is_some()) {
        return rosoom_render::edit_visio(doc.pages.iter());
    }
    bail!("unsupported comparison format")
}

pub(super) fn install(
    ui: &EditorWindow,
    state: &Rc<RefCell<Editor>>,
    installing: &Arc<AtomicBool>,
) {
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        ui.on_pick_compare_file(move || {
            let Some(w) = weak.upgrade() else { return };
            if is_update_installing(&installing, &w) || w.get_view_only() {
                return;
            }
            let folder = state.borrow().current_file.clone();
            let mut dialog = rfd::FileDialog::new()
                .set_parent(&w.window().window_handle())
                .add_filter(
                    if w.get_rtl() {
                        "إصدار مخطط للمقارنة"
                    } else {
                        "Diagram version to compare"
                    },
                    COMPARE_TYPES,
                );
            if let Some(dir) = folder.as_deref().and_then(Path::parent) {
                dialog = dialog.set_directory(dir);
            }
            w.set_picking(true);
            let picked = dialog.pick_file();
            w.set_picking(false);
            if let Some(path) = picked
                && !w.get_confirm_close()
            {
                w.invoke_compare_file(path.to_string_lossy().as_ref().into());
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        ui.on_compare_file(move |raw_path| {
            let Some(w) = weak.upgrade() else { return };
            if is_update_installing(&installing, &w) || w.get_view_only() {
                return;
            }
            let span = tracing::info_span!("diagram_compare");
            let _enter = span.enter();
            let path = Path::new(raw_path.as_str());
            let baseline = match load_baseline_session(path) {
                Ok(s) => s,
                Err(error) => {
                    tracing::warn!(
                        error = format!("{error:#}"),
                        "could not read comparison diagram"
                    );
                    w.set_error(compare_open_error(&error, path, w.get_rtl()).into());
                    return;
                }
            };

            let mut editor = state.borrow_mut();
            let _ = editor.flush();
            let other_name = file_name(path);
            let report = compare_sessions(&editor.session, &baseline, other_name);
            tracing::info!(
                changes = report.changes.len(),
                added = report.added,
                removed = report.removed,
                moved_resized = report.moved_resized,
                modified = report.modified,
                "completed non-destructive diagram comparison"
            );

            w.set_error(Default::default());
            editor.compare.report = Some(report);
            w.set_compare_open(true);
            w.set_compare_row(0);
            editor.populate_compare_ui(&w);
            if editor
                .compare
                .report
                .as_ref()
                .is_some_and(|r| !r.changes.is_empty())
            {
                editor.jump_to_compare_row(&w, 0);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = state.clone();
        let installing = installing.clone();
        ui.on_choose_compare(move |row| {
            let Some(w) = weak.upgrade() else { return };
            if is_update_installing(&installing, &w) || w.get_view_only() || row < 0 {
                return;
            }
            let mut editor = state.borrow_mut();
            editor.jump_to_compare_row(&w, row as usize);
        });
    }

    {
        let weak = ui.as_weak();
        let state = state.clone();
        ui.on_close_compare(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut editor = state.borrow_mut();
            editor.compare.clear();
            w.set_compare_open(false);
            w.set_compare_rows(Default::default());
            w.set_compare_boxes(Default::default());
            w.set_compare_header(Default::default());
            w.set_compare_announcement(Default::default());
            tracing::debug!("closed diagram comparison overlay");
        });
    }
}

fn compare_open_error(said: &anyhow::Error, path: &Path, rtl: bool) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let why = Refusal::of(said).map_or(String::new(), |r| format!(" {}", r.reason(rtl)));
    if rtl {
        format!("تعذّرت مقارنة «\u{2068}{name}\u{2069}».{why} لم يتغيّر أي من الملفين.")
    } else {
        format!("Could not compare “\u{2068}{name}\u{2069}”.{why} Neither file was changed.")
    }
}

impl Editor {
    pub(super) fn populate_compare_ui(&self, ui: &EditorWindow) {
        let Some(report) = self.compare.report.as_ref() else {
            return;
        };
        let rtl = ui.get_rtl();
        let multi_page = self.session.pages().len() > 1
            || report
                .changes
                .iter()
                .any(|c| c.target == rosoom_core::compare::ChangedTarget::Page);
        let total = report.changes.len();
        let rows = report
            .changes
            .iter()
            .enumerate()
            .map(|(idx, c)| build_compare_row(c, idx, total, multi_page, rtl));
        let header = report.header(rtl);
        ui.set_compare_header(header.clone().into());
        ui.set_compare_rows(model(rows));
        if total == 0 {
            ui.set_compare_announcement(header.into());
        } else {
            let active = (ui.get_compare_row().max(0) as usize).min(total - 1);
            ui.set_compare_row(active as i32);
            ui.set_compare_announcement(
                report.changes[active]
                    .announcement(active, total, rtl)
                    .into(),
            );
        }
        self.sync_compare_overlay(ui);
    }

    pub(super) fn sync_compare_overlay(&self, ui: &EditorWindow) {
        if !ui.get_compare_open() || !self.compare.is_active() {
            return;
        }
        let Some(report) = self.compare.report.as_ref() else {
            return;
        };
        let active_idx = ui.get_compare_row();
        let boxes = report
            .changes
            .iter()
            .enumerate()
            .filter(|(_, c)| c.page_index == self.page && c.bounds.w > 0.0 && c.bounds.h > 0.0)
            .map(|(idx, c)| {
                let (has_old, old_left, old_top, old_w, old_h) = match c.old_bounds {
                    Some(ob) if ob.w > 0.0 && ob.h > 0.0 => (true, ob.x, ob.y, ob.w, ob.h),
                    _ => (false, 0.0, 0.0, 0.0, 0.0),
                };
                DiffBoxView {
                    kind: c.kind.code(),
                    active: idx as i32 == active_idx,
                    left: c.bounds.x,
                    top: c.bounds.y,
                    w: c.bounds.w,
                    h: c.bounds.h,
                    has_old,
                    old_left,
                    old_top,
                    old_w,
                    old_h,
                }
            });
        ui.set_compare_boxes(model(boxes));
    }

    pub(super) fn jump_to_compare_row(&mut self, ui: &EditorWindow, row: usize) {
        let Some(change) = self
            .compare
            .report
            .as_ref()
            .and_then(|r| r.changes.get(row))
            .cloned()
        else {
            return;
        };
        let total = self.compare.report.as_ref().map_or(0, |r| r.changes.len());
        let rtl = ui.get_rtl();
        ui.set_compare_row(row as i32);
        let announcement = change.announcement(row, total, rtl);
        ui.set_compare_announcement(announcement.into());

        let target_page = change
            .page_index
            .min(self.session.pages().len().saturating_sub(1));
        let page_size = self
            .session
            .pages()
            .get(target_page)
            .map(|p| (p.width, p.height))
            .unwrap_or((960.0, 640.0));

        let mut next_cursor = Cursor::default();
        if let Some(nid) = change.node_id
            && self.session.pages()[target_page]
                .nodes
                .iter()
                .any(|n| n.id == nid)
        {
            next_cursor.nodes.push(nid);
        } else if let Some(eid) = change.edge_id
            && self.session.pages()[target_page]
                .edges
                .iter()
                .any(|e| e.id == eid)
        {
            next_cursor.edge = Some(eid);
        }

        let focus_box = (change.bounds.w > 0.0 && change.bounds.h > 0.0).then_some(change.bounds);
        let _ = self.show_place(ui, target_page, next_cursor, page_size, focus_box);
        if let Some(b) = focus_box {
            let (cx, cy) = b.center();
            let scale = ui.get_scale();
            ui.invoke_pan_view(
                (page_size.0 * 0.5 - cx) * scale,
                (page_size.1 * 0.5 - cy) * scale,
            );
        }
        self.sync_compare_overlay(ui);
        tracing::debug!(
            row,
            page = target_page,
            kind = ?change.kind,
            "jumped to compared diagram change"
        );
    }
}

fn build_compare_row(
    c: &DiagramChange,
    idx: usize,
    total: usize,
    multi_page: bool,
    rtl: bool,
) -> CompareRow {
    let badge = if rtl {
        c.kind.badge_ar()
    } else {
        c.kind.badge_en()
    };
    let title = if rtl { &c.title_ar } else { &c.title_en };
    let detail = c.summary(rtl);
    let page = if multi_page && !c.page_name.trim().is_empty() {
        format!("\u{2068}{}\u{2069}", c.page_name.trim())
    } else {
        String::new()
    };
    CompareRow {
        kind: c.kind.code(),
        badge: badge.into(),
        title: title.as_str().into(),
        detail: detail.into(),
        page: page.into(),
        announcement: c.announcement(idx, total, rtl).into(),
    }
}
