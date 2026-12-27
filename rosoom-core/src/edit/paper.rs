// SPDX-License-Identifier: MPL-2.0
//! Sheet measurements use draw.io's 100 drawing units per inch.
use super::*;
use crate::embedded::{Budget, Picture};
pub use crate::shapes::floorplan::PlanUnit;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Unit {
    #[default]
    Mm,
    Cm,
    Inch,
    Point,
}
impl Unit {
    pub fn scale(self) -> f32 {
        match self {
            Self::Mm => 100. / 25.4,
            Self::Cm => 100. / 2.54,
            Self::Inch => 100.,
            Self::Point => 100. / 72.,
        }
    }
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Mm => "mm",
            Self::Cm => "cm",
            Self::Inch => "in",
            Self::Point => "pt",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paper {
    pub unit: Unit,
    pub plan_unit: PlanUnit,
    pub plan_scale: f32,
    pub arabic_digits: bool,
    pub grid: f32,
    pub grid_color: Option<String>,
    pub margin: f32,
    pub ruler: bool,
    pub right: bool,
    pub math: bool,
    pub vertical: Vec<f32>,
    pub horizontal: Vec<f32>,
    pub(crate) image: Option<Arc<Picture>>,
    pub(crate) area: Box2,
    pub(crate) source: Option<Arc<str>>,
}
impl Default for Paper {
    fn default() -> Self {
        Self {
            unit: Unit::Mm,
            plan_unit: PlanUnit::Meter,
            plan_scale: 100.,
            arabic_digits: false,
            grid: 20.,
            grid_color: None,
            margin: 0.,
            ruler: false,
            right: false,
            math: false,
            vertical: vec![],
            horizontal: vec![],
            image: None,
            source: None,
            area: Box2::new(0., 0., 1., 1.),
        }
    }
}
fn valid_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}
fn guides(v: &[f32]) -> bool {
    v.len() <= 128 && v.iter().all(|x| (0. ..=MAX_COORD).contains(x))
}
impl Paper {
    pub fn has_photo(&self) -> bool {
        self.source.is_some()
    }
    pub fn clear_photo(&mut self) {
        self.source = None;
        self.image = None;
        self.area = Self::default().area;
    }
    pub fn set_photo(&mut self, photo: &crate::photo::Photo, w: f32, h: f32) -> Result<()> {
        validate_size(w, h)?;
        let source = serde_json::json!({"src":photo.uri(),"width":w,"height":h}).to_string();
        let mut candidate = self.clone();
        candidate.load_photo(&source, &mut Budget::default());
        ensure!(candidate.image.is_some(), "invalid picture");
        *self = candidate;
        Ok(())
    }
    fn load_photo(&mut self, source: &str, images: &mut Budget) {
        self.clear_photo();
        self.source = Some(source.into());
        let Ok(v) = serde_json::from_str::<serde_json::Value>(source) else {
            return;
        };
        let Some(uri) = v["src"].as_str().filter(|s| s.starts_with("data:image/")) else {
            return;
        };
        let num = |key: &str| v[key].as_f64().unwrap_or_default() as f32;
        let area = Box2::new(num("x"), num("y"), num("width"), num("height"));
        if validate_box(area).is_err() {
            return;
        }
        self.area = area;
        self.image = images
            .read(&format!("shape=image;imageAspect=0;image={uri};"))
            .filter(|p| p.is_shown());
    }
    pub(crate) fn paint(&self, items: &mut Vec<Item>) {
        if let Some(pic) = &self.image {
            pic.fill(items, self.area);
        }
    }
    pub(crate) fn read(m: roxmltree::Node<'_, '_>, images: &mut Budget) -> Self {
        let attr = |name: &str| m.attribute(name).unwrap_or("");
        let number = |name: &str| attr(name).parse::<f32>().ok();
        let mut p = Self {
            unit: match attr("rosoomUnit") {
                "cm" => Unit::Cm,
                "in" => Unit::Inch,
                "pt" => Unit::Point,
                _ => Unit::Mm,
            },
            plan_unit: PlanUnit::from_symbol(attr("rosoomPlanUnit")),
            plan_scale: number("rosoomPlanScale")
                .filter(|n| (0.01..=MAX_COORD).contains(n))
                .unwrap_or(100.),
            arabic_digits: attr("rosoomArabicDigits") == "1",
            ..Default::default()
        };
        p.grid = number("gridSize")
            .filter(|n| (0.01..=MAX_COORD).contains(n))
            .unwrap_or(p.grid);
        p.margin = number("rosoomMargin")
            .filter(|n| (0. ..=MAX_COORD).contains(n))
            .unwrap_or(0.);
        p.grid_color = attr("gridColor")
            .split_whitespace()
            .next()
            .filter(|s| valid_color(s))
            .map(str::to_owned);
        p.ruler = attr("rosoomRuler") == "1";
        p.right = attr("rosoomRight") == "1";
        p.math = matches!(attr("math"), "1" | "true");
        let list = |name: &str| {
            attr(name)
                .split_whitespace()
                .take(129)
                .map(str::parse)
                .collect::<Result<Vec<f32>, _>>()
                .ok()
                .filter(|v| guides(v))
                .unwrap_or_default()
        };
        p.vertical = list("rosoomVertical");
        p.horizontal = list("rosoomHorizontal");
        if let Some(s) = m.attribute("backgroundImage") {
            p.load_photo(s, images);
        }
        p
    }
}

impl DiagramSession {
    /// Whether mathematical typesetting (`math="1"` on `<mxGraphModel>`) is enabled on `index`.
    pub fn page_math(&self, index: usize) -> bool {
        self.pages.get(index).is_some_and(|p| p.paper.math)
    }

    /// Enable or disable mathematical typesetting (`math="1"` on `<mxGraphModel>`) for `index`.
    pub fn set_page_math(&mut self, index: usize, math: bool) -> Result<bool> {
        let page = self.pages.get(index).context("missing page")?;
        if page.paper.math == math {
            return Ok(false);
        }
        ensure!(
            approx_pages_bytes(&self.pages) <= MAX_HISTORY_BYTES,
            "undo budget"
        );
        self.checkpoint();
        self.pages[index].paper.math = math;
        Ok(true)
    }

    /// Change one sheet atomically. Rebase all coordinates together when fitting,
    /// including hidden layers, disconnected ends and hand-routed bends.
    pub fn setup_page(
        &mut self,
        index: usize,
        mut width: f32,
        mut height: f32,
        background: Option<String>,
        paper: Paper,
        fit: bool,
    ) -> Result<()> {
        let old = self.pages.get(index).context("missing page")?;
        ensure!(
            background == old.background || background.as_deref().is_none_or(valid_color),
            "invalid page color"
        );
        if background != old.background {
            let bytes = session_text_bytes(&self.pages)
                - old.background.as_ref().map_or(0, String::len)
                + background.as_ref().map_or(0, String::len);
            ensure!(
                bytes <= MAX_SESSION_TEXT_BYTES,
                "session text budget exceeded"
            );
        }
        ensure!(
            paper.grid_color.as_deref().is_none_or(valid_color)
                && (0.01..=MAX_COORD).contains(&paper.grid)
                && (0.01..=MAX_COORD).contains(&paper.plan_scale)
                && guides(&paper.vertical)
                && guides(&paper.horizontal),
            "invalid grid or guides"
        );
        let mut next = old.clone();
        let m = paper.margin;
        if fit && let Some(b) = old.drawing_bounds(m) {
            width = b.w;
            height = b.h;
            let (dx, dy) = (-b.x, -b.y);
            for n in &mut next.nodes {
                n.bounds.x += dx;
                n.bounds.y += dy;
                validate_box(n.bounds)?;
            }
            for e in &mut next.edges {
                for (x, y) in e
                    .from_point
                    .iter_mut()
                    .chain(e.to_point.iter_mut())
                    .chain(e.waypoints.iter_mut())
                {
                    *x += dx;
                    *y += dy;
                    ensure!(
                        x.abs() <= MAX_COORD && y.abs() <= MAX_COORD,
                        "invalid endpoint"
                    );
                }
            }
        }
        validate_size(width, height)?;
        ensure!(m >= 0. && 2. * m < width.min(height), "invalid margin");
        next.width = width;
        next.height = height;
        next.background = background;
        next.paper = paper;
        if &next == old {
            return Ok(());
        }
        ensure!(
            approx_pages_bytes(&self.pages) <= MAX_HISTORY_BYTES,
            "undo budget"
        );
        self.checkpoint();
        self.pages[index] = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inches() {
        for (unit, n) in [
            (Unit::Mm, 25.4),
            (Unit::Cm, 2.54),
            (Unit::Inch, 1.),
            (Unit::Point, 72.),
        ] {
            assert!((unit.scale() * n - 100.).abs() < 0.001);
        }
    }
}
