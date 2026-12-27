// SPDX-License-Identifier: MPL-2.0
//! Built-in Flowchart and BPMN diagram rule checker (#124).
//! Bilingual EN/AR validation panel with keyboard/click jump-to-cell and
//! per-cell or per-rule ignores persisted cleanly in `.drawio`.
use super::*;
use rosoom_core::edit::{Cell, DiagramRule, RuleFinding};

fn short_line(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = words.chars().take(160).collect();
    format!("\u{2068}{cut}\u{2069}")
}

fn finding_cell_id(cell: Cell) -> u64 {
    match cell {
        Cell::Shape(id) | Cell::Line(id) => id,
    }
}

fn finding_subject(finding: &RuleFinding, rtl: bool) -> String {
    if !finding.subject.trim().is_empty() {
        return short_line(&finding.subject);
    }
    let id = finding_cell_id(finding.cell);
    match (finding.cell, rtl) {
        (Cell::Line(_), true) => format!("موصل {id}"),
        (Cell::Line(_), false) => format!("Connector {id}"),
        (Cell::Shape(_), true) => format!("شكل {id}"),
        (Cell::Shape(_), false) => format!("Shape {id}"),
    }
}

fn finding_row(finding: &RuleFinding, pages: &[DiagramPage], rtl: bool) -> RuleCheckRow {
    let id = finding_cell_id(finding.cell);
    let subject = finding_subject(finding, rtl);
    let rule_title = finding.rule.name(rtl);
    let detail = if rtl {
        finding.message_ar.as_str()
    } else {
        finding.message_en.as_str()
    };
    RuleCheckRow {
        key: format!("{} {id}", finding.page).into(),
        rule_code: finding.rule.code().into(),
        title: format!("{rule_title} · {subject}").into(),
        detail: detail.into(),
        page: if pages.len() > 1 {
            short_line(&pages[finding.page].name).into()
        } else {
            Default::default()
        },
    }
}

fn count_ignored_on_page(session: &DiagramSession, page_idx: usize) -> usize {
    let mut total = session.ignored_rules(page_idx).len();
    if let Some(page) = session.pages().get(page_idx) {
        for id in page
            .nodes
            .iter()
            .map(|n| n.id)
            .chain(page.edges.iter().map(|e| e.id))
        {
            if let Some(data) = session.cell_data(page_idx, id)
                && data
                    .entries
                    .iter()
                    .any(|(k, v)| k == "rosoomIgnore" && !v.trim().is_empty())
            {
                total += 1;
            }
        }
    }
    total
}

fn summary_text(findings: usize, ignored: usize, rtl: bool) -> String {
    let base = match (findings, rtl) {
        (0, true) => "لا توجد مخالفات لقواعد المخطط".into(),
        (0, false) => "No rule issues found".into(),
        (n, true) => format!("المخالفات المكتشفة: {n}"),
        (n, false) => format!("Issues found: {n}"),
    };
    match (ignored, rtl) {
        (0, _) => base,
        (k, true) => format!("{base} · المتجاهل: {k}"),
        (k, false) => format!("{base} · Ignored: {k}"),
    }
}

impl Editor {
    pub(super) fn open_rules(&mut self, ui: &EditorWindow) {
        ui.set_rules_open(true);
        self.refresh_rules(ui, true);
    }

    pub(super) fn refresh_rules(&mut self, ui: &EditorWindow, reset_row: bool) {
        if self.view.is_some() {
            ui.set_rules_open(false);
            return;
        }
        let rtl = ui.get_rtl();
        let scope = ui.get_rules_current_only().then_some(self.page);
        let findings = self.session.check_rules(scope);
        let ignored = count_ignored_on_page(&self.session, self.page);
        let pages = self.session.pages();
        let rows: Vec<RuleCheckRow> = findings
            .iter()
            .map(|f| finding_row(f, pages, rtl))
            .collect();
        let count = rows.len();
        let next_row = if reset_row || count == 0 {
            0
        } else {
            ui.get_rules_row().clamp(0, count as i32 - 1)
        };
        ui.set_rules_ignored_count(ignored as i32);
        ui.set_rules_summary(summary_text(count, ignored, rtl).into());
        ui.set_rules_rows(model(rows.into_iter()));
        ui.set_rules_row(next_row);
        tracing::debug!(
            page = self.page,
            current_only = scope.is_some(),
            findings = count,
            ignored,
            "checked diagram rules"
        );
    }

    pub(super) fn rules_action(&mut self, ui: &EditorWindow, op: i32, arg: i32) -> Result<()> {
        match op {
            // Recheck (e.g. scope toggle or language switch).
            0 => {
                self.refresh_rules(ui, false);
                Ok(())
            }
            // Preview / select offending cell at `arg` without closing dialog.
            1 => {
                let Some(row) = usize::try_from(arg)
                    .ok()
                    .and_then(|i| ui.get_rules_rows().row_data(i))
                else {
                    return Ok(());
                };
                ui.set_rules_row(arg);
                self.go_to(ui, row.key.as_str())
            }
            // Jump to offending cell at `arg` and close dialog.
            2 => {
                let Some(row) = usize::try_from(arg)
                    .ok()
                    .and_then(|i| ui.get_rules_rows().row_data(i))
                else {
                    return Ok(());
                };
                ui.set_rules_row(arg);
                ui.set_rules_open(false);
                self.go_to(ui, row.key.as_str())
            }
            // Ignore specific finding on its cell.
            3 => {
                let Some(row) = usize::try_from(arg)
                    .ok()
                    .and_then(|i| ui.get_rules_rows().row_data(i))
                else {
                    return Ok(());
                };
                let (page_str, id_str) = row.key.split_once(' ').context("finding key")?;
                let page_idx: usize = page_str.parse()?;
                let cell_id: u64 = id_str.parse()?;
                let rule = DiagramRule::from_code(row.rule_code.as_str()).context("rule code")?;
                let is_line = self
                    .session
                    .pages()
                    .get(page_idx)
                    .is_some_and(|p| p.edges.iter().any(|e| e.id == cell_id));
                let cell = if is_line {
                    Cell::Line(cell_id)
                } else {
                    Cell::Shape(cell_id)
                };
                let changed = self.session.ignore_finding(page_idx, cell, rule)?;
                tracing::debug!(
                    page = page_idx,
                    rule = rule.code(),
                    changed,
                    "ignored diagram rule finding on cell"
                );
                self.refresh_rules(ui, false);
                self.sync(ui)
            }
            // Ignore entire rule on the finding's page.
            4 => {
                let Some(row) = usize::try_from(arg)
                    .ok()
                    .and_then(|i| ui.get_rules_rows().row_data(i))
                else {
                    return Ok(());
                };
                let (page_str, _) = row.key.split_once(' ').context("finding key")?;
                let page_idx: usize = page_str.parse()?;
                let rule = DiagramRule::from_code(row.rule_code.as_str()).context("rule code")?;
                let changed = self.session.ignore_rule(page_idx, rule)?;
                tracing::debug!(
                    page = page_idx,
                    rule = rule.code(),
                    changed,
                    "ignored diagram rule on page"
                );
                self.refresh_rules(ui, false);
                self.sync(ui)
            }
            // Restore all ignored rules and per-cell ignores on active page.
            5 => {
                let changed = self.session.clear_ignored_rules(self.page)?;
                tracing::debug!(page = self.page, changed, "restored ignored diagram rules");
                self.refresh_rules(ui, false);
                self.sync(ui)
            }
            _ => Ok(()),
        }
    }
}

pub(super) fn wire(ui: &EditorWindow, state: &Rc<RefCell<Editor>>, installing: &Arc<AtomicBool>) {
    {
        let weak = ui.as_weak();
        let (editor, frozen) = (state.clone(), installing.clone());
        ui.on_open_rules(move || {
            let Some(w) = weak.upgrade() else { return };
            if is_frozen(&frozen, &w) {
                return;
            }
            let mut s = editor.borrow_mut();
            if s.flush().and_then(|()| s.sync(&w)).is_err() {
                w.set_error(page_error(w.get_rtl()).into());
                return;
            }
            s.open_rules(&w);
        });
    }
    {
        let weak = ui.as_weak();
        let (editor, frozen) = (state.clone(), installing.clone());
        ui.on_rules_action(move |op, arg| {
            let Some(w) = weak.upgrade() else { return };
            if is_frozen(&frozen, &w) {
                return;
            }
            let mut s = editor.borrow_mut();
            w.set_error(Default::default());
            if s.flush()
                .and_then(|()| s.rules_action(&w, op, arg))
                .is_err()
            {
                let _ = s.sync(&w);
                w.set_error(
                    if w.get_rtl() {
                        "تعذّر تحديث فحص القواعد."
                    } else {
                        "Could not update rule check."
                    }
                    .into(),
                );
            }
        });
    }
}
