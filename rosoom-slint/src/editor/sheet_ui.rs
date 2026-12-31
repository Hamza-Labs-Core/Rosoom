// SPDX-License-Identifier: MPL-2.0
//! Link local `.csv` and `.xlsx` sheet rows to diagram shapes, evaluate data
//! graphic rules (colours, text templates, RTL/LTR data bars, status icons,
//! on-page legend), and export Shape Data Reports (#118).
//! Never fetches automatically or logs paths, headers, or cell values.
use super::*;
use rosoom_core::edit::{BadgeKind, DataGraphicRule, RuleCondition, RuleGraphic, SheetLinkConfig};
use std::io::Read;

const MAX_SHEET_READ: u64 = 8 * 1024 * 1024 + 1;

fn default_draft() -> SheetRuleRow {
    SheetRuleRow {
        column: Default::default(),
        condition: 0,
        value: Default::default(),
        upper: Default::default(),
        graphic: 0,
        fill: "#DCFCE7".into(),
        stroke: "#15803D".into(),
        template: Default::default(),
        min_val: "0".into(),
        max_val: "100".into(),
        badge: 0,
        label: Default::default(),
        summary: Default::default(),
    }
}

fn color_hex([r, g, b, _]: Color) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn parse_hex_opt(s: &str) -> Result<Option<Color>> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let digits = t.strip_prefix('#').unwrap_or(t);
    ensure!(
        digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid hex colour"
    );
    let [_, r, g, b] = u32::from_str_radix(digits, 16)?.to_be_bytes();
    Ok(Some([r, g, b, 255]))
}

fn summarize_rule(row: &SheetRuleRow, rtl: bool) -> String {
    let cond = match (row.condition, rtl) {
        (0, _) => format!("{} = {}", row.column, row.value),
        (1, _) => format!("{} != {}", row.column, row.value),
        (2, false) => format!("{} contains {}", row.column, row.value),
        (2, true) => format!("{} يحتوي {}", row.column, row.value),
        (3, _) => format!("{} >= {}", row.column, row.value),
        (4, _) => format!("{} < {}", row.column, row.value),
        (5, _) => format!("{} [{}..{}]", row.column, row.value, row.upper),
        (_, true) => format!("{} غير فارغ", row.column),
        (_, false) => format!("{} not empty", row.column),
    };
    let kind = match (row.graphic, rtl) {
        (0, false) => format!("Colour {}", row.fill),
        (0, true) => format!("لون {}", row.fill),
        (1, false) => format!("Text {}", row.template),
        (1, true) => format!("نص {}", row.template),
        (2, false) => format!("Data bar [{}..{}]", row.min_val, row.max_val),
        (2, true) => format!("شريط بيانات [{}..{}]", row.min_val, row.max_val),
        (_, false) => "Status icon".into(),
        (_, true) => "أيقونة حالة".into(),
    };
    if row.label.trim().is_empty() {
        format!("\u{2068}{cond}\u{2069} · \u{2068}{kind}\u{2069}")
    } else {
        format!(
            "\u{2068}{}\u{2069}: \u{2068}{cond}\u{2069} · \u{2068}{kind}\u{2069}",
            row.label.trim()
        )
    }
}

fn rule_to_row(rule: &DataGraphicRule, rtl: bool) -> SheetRuleRow {
    let (condition, value, upper) = match &rule.condition {
        RuleCondition::Equals(v) => (0, v.clone(), String::new()),
        RuleCondition::NotEquals(v) => (1, v.clone(), String::new()),
        RuleCondition::Contains(v) => (2, v.clone(), String::new()),
        RuleCondition::AtLeast(n) => (3, format!("{n}"), String::new()),
        RuleCondition::Below(n) => (4, format!("{n}"), String::new()),
        RuleCondition::Between(lo, hi) => (5, format!("{lo}"), format!("{hi}")),
        RuleCondition::NotEmpty => (6, String::new(), String::new()),
    };
    let (graphic, fill, stroke, template, min_val, max_val, badge) = match &rule.graphic {
        RuleGraphic::Color { fill, stroke, .. } => (
            0,
            fill.map(color_hex).unwrap_or_default(),
            stroke.map(color_hex).unwrap_or_default(),
            String::new(),
            "0".into(),
            "100".into(),
            0,
        ),
        RuleGraphic::Text { template } => (
            1,
            String::new(),
            String::new(),
            template.clone(),
            "0".into(),
            "100".into(),
            0,
        ),
        RuleGraphic::DataBar { min, max, color } => (
            2,
            color_hex(*color),
            String::new(),
            String::new(),
            format!("{min}"),
            format!("{max}"),
            0,
        ),
        RuleGraphic::Icon { badge, color } => (
            3,
            color_hex(*color),
            String::new(),
            String::new(),
            "0".into(),
            "100".into(),
            match badge {
                BadgeKind::Ok => 0,
                BadgeKind::Warning => 1,
                BadgeKind::Error => 2,
                BadgeKind::Info => 3,
            },
        ),
    };
    let mut row = SheetRuleRow {
        column: rule.column.as_str().into(),
        condition,
        value: value.into(),
        upper: upper.into(),
        graphic,
        fill: fill.into(),
        stroke: stroke.into(),
        template: template.into(),
        min_val: min_val.into(),
        max_val: max_val.into(),
        badge,
        label: rule.label.as_str().into(),
        summary: Default::default(),
    };
    row.summary = summarize_rule(&row, rtl).into();
    row
}

fn parse_num(text: &str) -> Result<f64> {
    let normalized: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '\u{0660}'..='\u{0669}' => {
                char::from_u32(u32::from('0') + (u32::from(c) - 0x0660)).unwrap_or(c)
            }
            '\u{06F0}'..='\u{06F9}' => {
                char::from_u32(u32::from('0') + (u32::from(c) - 0x06F0)).unwrap_or(c)
            }
            '\u{066B}' => '.',
            _ => c,
        })
        .collect();
    let v: f64 = normalized.parse()?;
    ensure!(v.is_finite(), "finite number required");
    Ok(v)
}

fn row_to_rule(row: &SheetRuleRow) -> Result<DataGraphicRule> {
    let col = row.column.trim();
    ensure!(!col.is_empty(), "missing rule column");
    let condition = match row.condition {
        0 => RuleCondition::Equals(row.value.trim().to_owned()),
        1 => RuleCondition::NotEquals(row.value.trim().to_owned()),
        2 => {
            ensure!(!row.value.trim().is_empty(), "missing contains value");
            RuleCondition::Contains(row.value.trim().to_owned())
        }
        3 => RuleCondition::AtLeast(parse_num(&row.value)?),
        4 => RuleCondition::Below(parse_num(&row.value)?),
        5 => {
            let lo = parse_num(&row.value)?;
            let hi = parse_num(&row.upper)?;
            ensure!(hi >= lo, "invalid range");
            RuleCondition::Between(lo, hi)
        }
        _ => RuleCondition::NotEmpty,
    };
    let graphic = match row.graphic {
        0 => {
            let fill = parse_hex_opt(&row.fill)?;
            let stroke = parse_hex_opt(&row.stroke)?;
            ensure!(
                fill.is_some() || stroke.is_some(),
                "choose fill or stroke colour"
            );
            RuleGraphic::Color {
                fill,
                stroke,
                text: None,
            }
        }
        1 => {
            let tpl = row.template.trim();
            ensure!(!tpl.is_empty(), "missing text template");
            RuleGraphic::Text {
                template: tpl.to_owned(),
            }
        }
        2 => {
            let min = parse_num(&row.min_val)?;
            let max = parse_num(&row.max_val)?;
            ensure!(max > min, "bar maximum must exceed minimum");
            let color = parse_hex_opt(&row.fill)?.unwrap_or([0x0E, 0xA5, 0xE9, 255]);
            RuleGraphic::DataBar { min, max, color }
        }
        _ => {
            let (badge, fallback) = match row.badge {
                1 => (BadgeKind::Warning, [0xD9, 0x77, 0x06, 255]),
                2 => (BadgeKind::Error, [0xDC, 0x26, 0x26, 255]),
                3 => (BadgeKind::Info, [0x02, 0x84, 0xC7, 255]),
                _ => (BadgeKind::Ok, [0x15, 0x80, 0x3D, 255]),
            };
            let color = parse_hex_opt(&row.fill)?.unwrap_or(fallback);
            RuleGraphic::Icon { badge, color }
        }
    };
    Ok(DataGraphicRule {
        column: col.to_owned(),
        condition,
        graphic,
        label: row.label.trim().to_owned(),
    })
}

fn gather_config(ui: &EditorWindow) -> Result<SheetLinkConfig> {
    let shape_key = ui.get_sheet_shape_key().trim().to_owned();
    let shape_key = if shape_key.is_empty() {
        "label".into()
    } else {
        shape_key
    };
    let sheet_key = ui.get_sheet_column_key().trim().to_owned();
    let mut rules = Vec::new();
    for row in ui.get_sheet_rules().iter() {
        rules.push(row_to_rule(&row)?);
    }
    Ok(SheetLinkConfig {
        shape_key,
        sheet_key,
        show_legend: ui.get_sheet_show_legend(),
        rules,
    })
}

pub(super) fn read_sheet_bytes(path: &Path) -> Result<(Vec<u8>, bool)> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_SHEET_READ)
        .read_to_end(&mut bytes)?;
    let xlsx = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"));
    Ok((bytes, xlsx))
}

/// Which formats can be picked, and what the dialog calls them. The place of a live
/// link can also be taken by the text formats that a web address gives.
fn sheet_filter(ar: bool, for_link: bool) -> (&'static str, &'static [&'static str]) {
    match (ar, for_link) {
        (false, false) => ("Spreadsheet (.xlsx / .csv)", &["xlsx", "csv"]),
        (true, false) => ("جدول بيانات (.xlsx / .csv)", &["xlsx", "csv"]),
        (false, true) => (
            "Table (.xlsx / .csv / .tsv / .json)",
            &["xlsx", "csv", "tsv", "json"],
        ),
        (true, true) => (
            "جدول (.xlsx / .csv / .tsv / .json)",
            &["xlsx", "csv", "tsv", "json"],
        ),
    }
}

pub(super) fn pick_sheet_file(
    w: &EditorWindow,
    current: Option<&Path>,
    for_link: bool,
) -> Option<PathBuf> {
    let (name, endings) = sheet_filter(w.get_rtl(), for_link);
    let mut dialog = rfd::FileDialog::new()
        .set_parent(&w.window().window_handle())
        .add_filter(name, endings);
    if let Some(dir) = current.and_then(Path::parent) {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_file()
}

fn pick_report_file(w: &EditorWindow, current: Option<&Path>, xlsx: bool) -> Option<PathBuf> {
    let ar = w.get_rtl();
    let ext = if xlsx { "xlsx" } else { "csv" };
    let default_name = if ar {
        format!("تقرير-الأشكال.{ext}")
    } else {
        format!("shape-report.{ext}")
    };
    let mut dialog = rfd::FileDialog::new()
        .set_parent(&w.window().window_handle())
        .set_file_name(default_name)
        .add_filter(if xlsx { "Excel (.xlsx)" } else { "CSV (.csv)" }, &[ext]);
    if let Some(dir) = current.and_then(Path::parent) {
        dialog = dialog.set_directory(dir);
    }
    dialog.save_file()
}

impl Editor {
    pub(super) fn diagram_sheet_rtl(&self, ui: &EditorWindow) -> bool {
        ui.get_rtl() || ui.get_diagram_rtl() || self.active().is_rtl_flow()
    }

    pub(super) fn open_sheet(&self, ui: &EditorWindow) {
        let cfg = self.session.sheet_config(self.page);
        let rtl = ui.get_rtl();
        let shape_key = if cfg.shape_key.trim().is_empty() {
            "label"
        } else {
            cfg.shape_key.as_str()
        };
        ui.set_sheet_shape_key(shape_key.into());
        ui.set_sheet_column_key(cfg.sheet_key.as_str().into());
        ui.set_sheet_show_legend(cfg.show_legend);
        ui.set_sheet_can_refresh(self.last_sheet_path.is_some());
        let rows: Vec<SheetRuleRow> = cfg.rules.iter().map(|r| rule_to_row(r, rtl)).collect();
        ui.set_sheet_rules(model(rows.into_iter()));
        ui.set_sheet_draft(default_draft());
        ui.set_sheet_error(Default::default());
        ui.set_sheet_status(Default::default());
        ui.set_sheet_open(true);
        tracing::debug!(
            page = self.page,
            rules = cfg.rules.len(),
            can_refresh = self.last_sheet_path.is_some(),
            "opened sheet data dialog"
        );
    }

    pub(super) fn refresh_sheet_labels(&self, ui: &EditorWindow) {
        if !ui.get_sheet_open() {
            return;
        }
        let rtl = ui.get_rtl();
        let updated: Vec<SheetRuleRow> = ui
            .get_sheet_rules()
            .iter()
            .map(|mut r| {
                r.summary = summarize_rule(&r, rtl).into();
                r
            })
            .collect();
        ui.set_sheet_rules(model(updated.into_iter()));
    }

    fn link_sheet_from_path(&mut self, ui: &EditorWindow, path: &Path) -> Result<()> {
        let cfg = gather_config(ui)?;
        let (bytes, xlsx) = read_sheet_bytes(path)?;
        let rtl = self.diagram_sheet_rtl(ui);
        let mut candidate = self.session.clone();
        let outcome = candidate.link_sheet_data(self.page, &bytes, xlsx, &cfg, rtl)?;
        let prev = std::mem::replace(&mut self.session, candidate);
        if let Err(err) = self.sync(ui) {
            self.session = prev;
            let _ = self.sync(ui);
            return Err(err);
        }
        self.last_sheet_path = Some(path.to_path_buf());
        ui.set_sheet_can_refresh(true);
        ui.set_sheet_error(Default::default());
        let status = if ui.get_rtl() {
            format!(
                "تم ربط {} شكل ({} صف غير مستخدم، {} قاعدة مطبّقة)",
                outcome.matched_shapes, outcome.unmatched_rows, outcome.rules_applied
            )
        } else {
            format!(
                "Linked {} shapes ({} unused rows, {} rules applied)",
                outcome.matched_shapes, outcome.unmatched_rows, outcome.rules_applied
            )
        };
        ui.set_sheet_status(status.clone().into());
        ui.set_route_status(status.into());
        tracing::debug!(
            page = self.page,
            xlsx,
            matched = outcome.matched_shapes,
            unmatched_rows = outcome.unmatched_rows,
            rules_applied = outcome.rules_applied,
            rules = cfg.rules.len(),
            legend = cfg.show_legend,
            "linked sheet data"
        );
        Ok(())
    }

    fn apply_sheet_rules_only(&mut self, ui: &EditorWindow) -> Result<()> {
        let cfg = gather_config(ui)?;
        let rtl = self.diagram_sheet_rtl(ui);
        let mut candidate = self.session.clone();
        let changed = candidate.set_sheet_config(self.page, &cfg, rtl)?;
        let prev = std::mem::replace(&mut self.session, candidate);
        if let Err(err) = self.sync(ui) {
            self.session = prev;
            let _ = self.sync(ui);
            return Err(err);
        }
        ui.set_sheet_error(Default::default());
        let msg = if ui.get_rtl() {
            "طُبّقت قواعد عرض البيانات"
        } else {
            "Applied data graphic rules"
        };
        ui.set_sheet_status(msg.into());
        ui.set_route_status(msg.into());
        tracing::debug!(
            page = self.page,
            rules = cfg.rules.len(),
            legend = cfg.show_legend,
            changed,
            "applied data graphic rules"
        );
        Ok(())
    }

    fn export_report_to_path(&self, ui: &EditorWindow, path: &Path, xlsx: bool) -> Result<()> {
        ensure!(
            !self
                .install_dir
                .as_deref()
                .is_some_and(|dir| crate::update::path_is_inside_dir(path, dir)),
            "managed folder"
        );
        let rtl = ui.get_rtl();
        let bytes = if xlsx {
            self.session
                .export_shape_report_xlsx(Some(self.page), rtl)?
        } else {
            self.session.export_shape_report_csv(Some(self.page), rtl)?
        };
        write::create_atomic(&bytes, path)?;
        ui.set_sheet_error(Default::default());
        let msg = match (rtl, xlsx) {
            (true, true) => "صُدّر تقرير البيانات بصيغة XLSX",
            (true, false) => "صُدّر تقرير البيانات بصيغة CSV",
            (false, true) => "Exported shape data report (.xlsx)",
            (false, false) => "Exported shape data report (.csv)",
        };
        ui.set_sheet_status(msg.into());
        ui.set_route_status(msg.into());
        tracing::debug!(
            page = self.page,
            xlsx,
            bytes = bytes.len(),
            "exported shape data report"
        );
        Ok(())
    }
}

fn sheet_error_text(rtl: bool) -> &'static str {
    if rtl {
        "تحقّق من ملف الجدول وأسماء الأعمدة وقواعد العرض والأقفال."
    } else {
        "Check the sheet file, column names, rule values and shape locks."
    }
}

pub(super) fn wire(ui: &EditorWindow, state: &Rc<RefCell<Editor>>, installing: &Arc<AtomicBool>) {
    {
        let weak = ui.as_weak();
        let (editor, frozen) = (state.clone(), installing.clone());
        ui.on_open_sheet(move || {
            let Some(w) = weak.upgrade() else { return };
            if is_frozen(&frozen, &w) {
                return;
            }
            let mut s = editor.borrow_mut();
            if s.flush().and_then(|()| s.sync(&w)).is_err() {
                w.set_error(page_error(w.get_rtl()).into());
                return;
            }
            s.open_sheet(&w);
        });
    }
    {
        let weak = ui.as_weak();
        let (editor, frozen) = (state.clone(), installing.clone());
        ui.on_sheet_rule_action(move |op, arg| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            if is_frozen(&frozen, &w) {
                return false;
            }
            match op {
                // Add draft rule.
                0 => {
                    let mut draft = w.get_sheet_draft();
                    if row_to_rule(&draft).is_err() {
                        w.set_sheet_error(
                            if w.get_rtl() {
                                "أدخل اسم العمود وقيم القاعدة واللون بصيغة صحيحة."
                            } else {
                                "Enter a valid column name, rule value and colour."
                            }
                            .into(),
                        );
                        return false;
                    }
                    draft.summary = summarize_rule(&draft, w.get_rtl()).into();
                    let mut list: Vec<SheetRuleRow> = w.get_sheet_rules().iter().collect();
                    if list.len() >= 32 {
                        w.set_sheet_error(
                            if w.get_rtl() {
                                "الحد الأقصى هو ٣٢ قاعدة عرض."
                            } else {
                                "At most 32 data graphic rules are supported."
                            }
                            .into(),
                        );
                        return false;
                    }
                    list.push(draft);
                    w.set_sheet_rules(model(list.into_iter()));
                    w.set_sheet_draft(default_draft());
                    w.set_sheet_error(Default::default());
                    true
                }
                // Remove rule at `arg`.
                1 => {
                    let mut list: Vec<SheetRuleRow> = w.get_sheet_rules().iter().collect();
                    if let Ok(idx) = usize::try_from(arg)
                        && idx < list.len()
                    {
                        list.remove(idx);
                        w.set_sheet_rules(model(list.into_iter()));
                        w.set_sheet_error(Default::default());
                        return true;
                    }
                    false
                }
                // Apply rules & config to shapes.
                2 => {
                    let mut s = editor.borrow_mut();
                    let ok = s
                        .flush()
                        .and_then(|()| s.apply_sheet_rules_only(&w))
                        .is_ok();
                    if !ok {
                        w.set_sheet_error(sheet_error_text(w.get_rtl()).into());
                    }
                    ok
                }
                _ => false,
            }
        });
    }
    {
        let weak = ui.as_weak();
        let (editor, frozen) = (state.clone(), installing.clone());
        ui.on_sheet_link_file(move |given| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            if is_frozen(&frozen, &w) || w.get_picking() {
                return false;
            }
            let path = if !given.trim().is_empty() {
                Some(PathBuf::from(given.trim()))
            } else {
                let current = editor
                    .borrow()
                    .last_sheet_path
                    .clone()
                    .or_else(|| editor.borrow().current_file.clone());
                w.set_picking(true);
                let picked = pick_sheet_file(&w, current.as_deref(), false);
                w.set_picking(false);
                if w.get_confirm_close() || is_frozen(&frozen, &w) {
                    return false;
                }
                picked
            };
            let Some(path) = path else {
                return false;
            };
            let mut s = editor.borrow_mut();
            let ok = s
                .flush()
                .and_then(|()| s.link_sheet_from_path(&w, &path))
                .is_ok();
            if !ok {
                w.set_sheet_error(sheet_error_text(w.get_rtl()).into());
            }
            ok
        });
    }
    {
        let weak = ui.as_weak();
        let (editor, frozen) = (state.clone(), installing.clone());
        ui.on_sheet_refresh(move || {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            if is_frozen(&frozen, &w) || w.get_picking() {
                return false;
            }
            let remembered = editor.borrow().last_sheet_path.clone();
            let path = match remembered {
                Some(p) => Some(p),
                None => {
                    let current = editor.borrow().current_file.clone();
                    w.set_picking(true);
                    let picked = pick_sheet_file(&w, current.as_deref(), false);
                    w.set_picking(false);
                    if w.get_confirm_close() || is_frozen(&frozen, &w) {
                        return false;
                    }
                    picked
                }
            };
            let Some(path) = path else {
                return false;
            };
            let mut s = editor.borrow_mut();
            let ok = s
                .flush()
                .and_then(|()| s.link_sheet_from_path(&w, &path))
                .is_ok();
            tracing::debug!(ok, "explicit sheet refresh");
            if !ok {
                let msg = sheet_error_text(w.get_rtl());
                w.set_sheet_error(msg.into());
                if !w.get_sheet_open() {
                    w.set_error(msg.into());
                }
            }
            ok
        });
    }
    {
        let weak = ui.as_weak();
        let (editor, frozen) = (state.clone(), installing.clone());
        ui.on_sheet_export_report(move |given, xlsx| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            if is_frozen(&frozen, &w) || w.get_picking() {
                return false;
            }
            let path = if !given.trim().is_empty() {
                Some(PathBuf::from(given.trim()))
            } else {
                let current = editor.borrow().current_file.clone();
                w.set_picking(true);
                let picked = pick_report_file(&w, current.as_deref(), xlsx);
                w.set_picking(false);
                if w.get_confirm_close() || is_frozen(&frozen, &w) {
                    return false;
                }
                picked
            };
            let Some(path) = path else {
                return false;
            };
            let mut s = editor.borrow_mut();
            let ok = s
                .flush()
                .and_then(|()| s.export_report_to_path(&w, &path, xlsx))
                .is_ok();
            if !ok {
                w.set_sheet_error(
                    if w.get_rtl() {
                        "تعذّر حفظ التقرير. اختر مسار ملف جديدًا."
                    } else {
                        "Could not write the report. Choose a new file path."
                    }
                    .into(),
                );
            }
            ok
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_in_the_place_of_a_link_can_have_each_text_format() {
        for ar in [false, true] {
            let (name, endings) = sheet_filter(ar, true);
            assert_eq!(endings, ["xlsx", "csv", "tsv", "json"]);
            assert!(endings.iter().all(|e| name.contains(&format!(".{e}"))));
            assert_eq!(sheet_filter(ar, false).1, ["xlsx", "csv"]);
        }
        assert_ne!(sheet_filter(false, true).0, sheet_filter(true, true).0);
    }
}
