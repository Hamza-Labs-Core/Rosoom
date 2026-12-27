// SPDX-License-Identifier: MPL-2.0
//! Page setup is a draft until Apply or Fit. Never log paths or image data.
use super::*;
use rosoom_core::edit::{MAX_COORD, Paper, PlanUnit, Unit};
use slint::SharedString;

pub(super) fn show(ui: &EditorWindow, p: &Paper) {
    ui.set_grid_spacing(p.grid);
    let ink = p
        .grid_color
        .as_deref()
        .and_then(|s| u32::from_str_radix(s.strip_prefix('#')?, 16).ok());
    ui.set_grid_ink(slint::Color::from_argb_encoded(
        ink.map_or(0, |rgb| 0x66000000 | rgb),
    ));
    ui.set_sheet_margin(p.margin);
    ui.set_vertical_lines(model(p.vertical.iter().copied()));
    ui.set_horizontal_lines(model(p.horizontal.iter().copied()));
    ui.set_ruler_visible(p.ruler);
    ui.set_ruler_right(p.right);
    ui.set_page_math(p.math);
    ui.set_ruler_scale(p.unit.scale());
    ui.set_ruler_unit(p.unit.symbol().into());
}

fn display(value: f32, unit: Unit) -> SharedString {
    let s = format!("{:.6}", value / unit.scale());
    s.trim_end_matches('0').trim_end_matches('.').into()
}
fn numbers(s: &str, unit: Unit) -> Result<Vec<f32>> {
    let s: String = s
        .chars()
        .map(|c| match c {
            '٠'..='٩' => (b'0' + (c as u32 - '٠' as u32) as u8) as char,
            '٫' => '.',
            '،' => ',',
            _ => c,
        })
        .collect();
    let mut values = vec![];
    for word in s.split([',', ' ', '\n', '\t']).filter(|w| !w.is_empty()) {
        let v = word.parse::<f32>()? * unit.scale();
        ensure!(
            v.is_finite() && v >= 0. && values.len() < 128,
            "invalid measurement"
        );
        values.push(v);
    }
    Ok(values)
}
fn single(s: &str, unit: Unit, old: f32) -> Result<f32> {
    if display(old, unit).as_str() == s {
        return Ok(old);
    }
    let nums = numbers(s, unit)?;
    ensure!(nums.len() == 1, "one measurement required");
    Ok(nums[0])
}
fn list(v: &[f32], unit: Unit) -> SharedString {
    v.iter()
        .map(|&n| display(n, unit).to_string())
        .collect::<Vec<_>>()
        .join(", ")
        .into()
}
fn optional(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}
fn parse_plan_scale(s: &str, old: f32) -> Result<f32> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(old);
    }
    let ascii: String = trimmed
        .chars()
        .map(|c| match c {
            '٠'..='٩' => (b'0' + (c as u32 - '٠' as u32) as u8) as char,
            '٫' => '.',
            _ => c,
        })
        .collect();
    let v = if let Some(("1", denom)) = ascii.split_once(':') {
        let ratio = denom.trim().parse::<f32>()?;
        ensure!(ratio.is_finite() && ratio > 0., "invalid plan scale ratio");
        5000. / ratio
    } else {
        ascii.parse::<f32>()?
    };
    ensure!((0.01..=MAX_COORD).contains(&v), "invalid plan scale");
    Ok(v)
}

impl Editor {
    pub(super) fn paper_action(&mut self, ui: &EditorWindow, action: i32) -> Result<()> {
        ensure!(!self.has_active_edit(), "unfinished edit");
        let page = self.active();
        let mut p = page.paper.clone();
        let mut d = ui.get_paper_draft();
        if action == 1 {
            let u = p.unit;
            ui.set_paper_draft(PaperDraft {
                w: display(page.width, u),
                h: display(page.height, u),
                margin: display(p.margin, u),
                spacing: display(p.grid, u),
                vertical: list(&p.vertical, u),
                horizontal: list(&p.horizontal, u),
                grid_color: p.grid_color.as_deref().unwrap_or_default().into(),
                background: page.background.as_deref().unwrap_or_default().into(),
                unit: u.symbol().into(),
                plan_scale: format!("{:.4}", p.plan_scale)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .into(),
                plan_unit: p.plan_unit.symbol().into(),
                arabic_digits: p.arabic_digits,
                ruler: p.ruler,
                right: p.right,
                math: p.math,
                existing: p.has_photo(),
                ..Default::default()
            });
            return Ok(());
        }
        let unit = match d.unit.as_str() {
            "cm" => Unit::Cm,
            "in" => Unit::Inch,
            "pt" => Unit::Point,
            _ => Unit::Mm,
        };
        match action {
            2..=4 => {
                let (w, h) = match action {
                    2 => (210. * Unit::Mm.scale(), 297. * Unit::Mm.scale()),
                    3 => (297. * Unit::Mm.scale(), 420. * Unit::Mm.scale()),
                    _ => (850., 1100.),
                };
                d.w = display(w, unit);
                d.h = display(h, unit);
            }
            5 => {
                let next = match unit {
                    Unit::Mm => Unit::Cm,
                    Unit::Cm => Unit::Inch,
                    Unit::Inch => Unit::Point,
                    Unit::Point => Unit::Mm,
                };
                for field in [
                    &mut d.w,
                    &mut d.h,
                    &mut d.spacing,
                    &mut d.margin,
                    &mut d.vertical,
                    &mut d.horizontal,
                ] {
                    *field = list(&numbers(field, unit)?, next);
                }
                d.unit = next.symbol().into();
            }
            6 => std::mem::swap(&mut d.w, &mut d.h),
            8 => {
                let next = match PlanUnit::from_symbol(&d.plan_unit) {
                    PlanUnit::Meter => PlanUnit::Cm,
                    PlanUnit::Cm => PlanUnit::Foot,
                    PlanUnit::Foot => PlanUnit::Inch,
                    PlanUnit::Inch => PlanUnit::Meter,
                };
                d.plan_unit = next.symbol().into();
                tracing::debug!(plan_unit = next.symbol(), "cycled floor plan unit");
            }
            0 | 7 => {
                let w = single(&d.w, unit, page.width)?;
                let h = single(&d.h, unit, page.height)?;
                p.unit = unit;
                p.plan_scale = parse_plan_scale(&d.plan_scale, p.plan_scale)?;
                p.plan_unit = PlanUnit::from_symbol(&d.plan_unit);
                p.arabic_digits = d.arabic_digits;
                p.ruler = d.ruler;
                p.right = d.right;
                p.math = d.math;
                p.grid = single(&d.spacing, unit, p.grid)?;
                p.margin = single(&d.margin, unit, p.margin)?;
                p.grid_color = optional(&d.grid_color);
                if d.vertical != list(&p.vertical, unit) {
                    p.vertical = numbers(&d.vertical, unit)?;
                }
                if d.horizontal != list(&p.horizontal, unit) {
                    p.horizontal = numbers(&d.horizontal, unit)?;
                }
                if !d.existing {
                    p.clear_photo();
                }
                let mut candidate = self.session.clone();
                let bg = optional(&d.background);
                if !d.path.trim().is_empty() {
                    let photo = picture::read_picture(Path::new(d.path.trim()))?;
                    let (w, h) = if action == 7 {
                        let mut trial = self.session.clone();
                        trial.setup_page(self.page, w, h, bg.clone(), p.clone(), true)?;
                        let fitted = &trial.pages()[self.page];
                        (fitted.width, fitted.height)
                    } else {
                        (w, h)
                    };
                    p.set_photo(&photo, w, h)?;
                }
                candidate.setup_page(self.page, w, h, bg, p, action == 7)?;
                let old = std::mem::replace(&mut self.session, candidate);
                self.spelling.invalidate_wave();
                if let Err(err) = self.sync(ui) {
                    self.session = old;
                    let _ = self.sync(ui);
                    return Err(err);
                }
                tracing::debug!(
                    fit = action == 7,
                    math = d.math,
                    plan_unit = self.active().paper.plan_unit.symbol(),
                    arabic_digits = self.active().paper.arabic_digits,
                    "page setup applied"
                );
                return Ok(());
            }
            _ => bail!("unknown page action"),
        }
        ui.set_paper_draft(d);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arabic_guides_and_limits() {
        assert_eq!(numbers("١٫٥، ٢", Unit::Inch).unwrap(), [150., 200.]);
        for s in ["NaN", "inf", "-1", "x"] {
            assert!(numbers(s, Unit::Mm).is_err());
        }
        assert!(numbers(&"1 ".repeat(129), Unit::Mm).is_err());
    }
}
