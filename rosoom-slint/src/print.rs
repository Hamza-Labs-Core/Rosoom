// SPDX-License-Identifier: MPL-2.0
//! Printing and "Save as PDF": each page of the drawing on one sheet, or over
//! several that are put together to a poster. Text stays text, and shapes stay
//! shapes in their own colours, whatever the window looks like.
pub use super::fonts::use_fonts;
use super::{EditorWindow, print_window};
use anyhow::Context as _;
use maktab_kit::print::{
    Cancel, Error, Info, Pages, Printout, Result, Setup, Source, compose,
    pdf::{Bookmark, Canvas, Clusters, Glyph, Paint, Stroke},
    session::{Config, Extra, Outcome, Printers, System},
    setup::{Orientation, Paper as Sized, Scale},
};
use rosoom_core::{
    Box2, Color, Item, Page, Path as Shape, Transform,
    edit::{DiagramSession, label_rtl},
    picture::{Background, PictureOptions},
};
use rosoom_render::{Ink, Pen, Surface, draw_page};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Points in one unit of a drawing at 100%: a drawing counts 100 units to an
/// inch of its paper, so A4 is 827 x 1169.
const POINTS: f32 = 0.72;
/// The edge of a chosen paper, 10 mm, which most printers cannot print on.
const EDGE: f32 = 28.35;
/// What neighbours of a poster share when they are glued together, 10 mm.
const OVERLAP: f32 = 28.35;
/// More sheets than this are a mistake, not a poster.
const SHEETS: usize = 2000;

/// What the desktop does for the print window. Tests bring their own, so that
/// nothing reaches a real printer.
#[derive(Clone, Copy)]
pub struct Desktop {
    pub printers: fn() -> Arc<dyn Printers>,
}

impl Default for Desktop {
    fn default() -> Self {
        Self {
            printers: || Arc::new(System),
        }
    }
}

/// A page and the part of it that has something on it.
struct Drawing {
    page: Arc<Page>,
    area: Box2,
}

/// The drawing as it was when the print window opened.
pub struct Paper {
    /// `None` is a page that cannot be drawn. The others still can.
    drawings: Vec<Option<Drawing>>,
    current: usize,
    title: String,
    paper: Sized,
}

impl Paper {
    /// The pages of a drawing in the editor as people see them, of which
    /// `current` is on screen.
    pub fn new(
        session: &DiagramSession,
        current: usize,
        title: impl Into<String>,
    ) -> anyhow::Result<Self> {
        use_fonts()?;
        let options = PictureOptions {
            target: Background::White,
        };
        let drawings = (0..session.pages().len())
            .map(|index| {
                let p = &*session.shown_page(index);
                let page = p.lower_with_frame_ink(Some(options.frame_ink(p))).ok()?;
                Some(Drawing {
                    page: Arc::new(page),
                    area: p.picture_bounds(),
                })
            })
            .collect();
        Self::of(drawings, current, title)
    }

    /// The pages of a drawing that can only be shown.
    pub fn viewed(
        pages: &[Arc<Page>],
        current: usize,
        title: impl Into<String>,
    ) -> anyhow::Result<Self> {
        use_fonts()?;
        let drawings = pages.iter().map(|page| {
            Some(Drawing {
                area: Box2::new(0., 0., page.width, page.height),
                page: page.clone(),
            })
        });
        Self::of(drawings.collect(), current, title)
    }

    fn of(
        mut drawings: Vec<Option<Drawing>>,
        current: usize,
        title: impl Into<String>,
    ) -> anyhow::Result<Self> {
        for drawing in &mut drawings {
            let Some(a) = drawing.as_mut().map(|d| &mut d.area) else {
                continue;
            };
            if [a.x, a.y, a.w, a.h].iter().all(|v| v.is_finite()) {
                (a.w, a.h) = (a.w.max(1.), a.h.max(1.));
            } else {
                *drawing = None;
            }
        }
        let current = current.min(drawings.len().saturating_sub(1));
        let shown = drawings.get(current).context("no page")?.as_ref();
        let paper = shown.and_then(|d| {
            let page = &d.page;
            Sized::matching(page.width * POINTS, page.height * POINTS)
        });
        Ok(Self {
            drawings,
            current,
            title: title.into(),
            paper: paper.unwrap_or(Sized::A4),
        })
    }

    /// What the print window offers.
    pub fn config(&self, arabic: bool) -> Config {
        let mut config = Config::new(arabic, self.title.clone());
        config.setup.paper = self.paper;
        if self.drawings.len() > 1 {
            config.extras.push(Extra {
                id: "what",
                label: ("Print", "المطبوع"),
                choices: vec![("This page", "هذه الصفحة"), ("All pages", "كل الصفحات")],
            });
        }
        config.extras.push(Extra {
            id: "sheets",
            label: ("Fit to", "ملاءمة على"),
            choices: vec![
                ("One sheet", "ورقة واحدة"),
                ("2 sheets across", "ورقتين عرضًا"),
                ("3 sheets across", "3 أوراق عرضًا"),
                ("4 sheets across", "4 أوراق عرضًا"),
            ],
        });
        config.fits = Some("sheets");
        config.extras.push(Extra {
            id: "overlap",
            label: ("Overlap for gluing", "تداخل للصق الأوراق"),
            choices: Vec::new(),
        });
        config
    }

    fn arabic(&self) -> bool {
        fn count(items: &[Item], votes: &mut i32) {
            for item in items {
                match item {
                    Item::Group { items, .. } => count(items, votes),
                    Item::Text(t) if t.text.chars().any(char::is_alphabetic) => {
                        *votes += if label_rtl(None, &t.text) { 1 } else { -1 };
                    }
                    _ => {}
                }
            }
        }
        let mut votes = 0;
        for drawing in self.drawings.iter().flatten() {
            count(&drawing.page.items, &mut votes);
        }
        votes > 0
    }
}

/// One sheet, and what it shows of a drawing.
struct Leaf {
    drawing: usize,
    /// The sheet in points.
    size: (f32, f32),
    /// Points in one unit of the drawing.
    scale: f32,
    /// The part shown, and where its corner lies on the sheet.
    view: Box2,
    at: (f32, f32),
}

/// The sheets of a drawing. Its middle lies in the middle of one sheet; over
/// several it starts at the top left corner, so that the cuts are few.
fn cut(area: Box2, drawing: usize, setup: &Setup) -> Vec<Leaf> {
    let whole = (area.w * POINTS, area.h * POINTS);
    let across = setup.option("sheets") as f32 + 1.;
    let margins = setup.margins.points();
    let sized = setup.paper.size();
    let Some(paper) = sized.or((across > 1.).then_some((595.276, 841.89))) else {
        // The sheet is as large as the drawing.
        let percent = match setup.scale {
            Scale::Percent(p) => f32::from(p.clamp(*Scale::RANGE.start(), *Scale::RANGE.end())),
            _ => 100.,
        };
        let scale = POINTS * percent / 100.;
        let [top, right, bottom, left] = margins.unwrap_or_default();
        let size = (area.w * scale + left + right, area.h * scale + top + bottom);
        return vec![Leaf {
            drawing,
            size,
            scale,
            view: area,
            at: (left, top),
        }];
    };
    let overlap = if setup.option("overlap") == 1 {
        OVERLAP
    } else {
        0.
    };
    let upright = Orientation::Portrait.apply(paper);
    let lying = Orientation::Landscape.apply(paper);
    let layouts = match setup.orientation {
        Orientation::Portrait => vec![upright],
        Orientation::Landscape => vec![lying],
        // Where both are as good, the paper lies as the drawing does.
        Orientation::Document if whole.0 > whole.1 => vec![lying, upright],
        Orientation::Document => vec![upright, lying],
    };
    // The size that was asked for, if one was.
    let asked = match setup.scale {
        Scale::Actual => Some(1.),
        Scale::Percent(p) => {
            Some(f32::from(p.clamp(*Scale::RANGE.start(), *Scale::RANGE.end())) / 100.)
        }
        _ => None,
    };
    struct Grid {
        size: (f32, f32),
        margins: [f32; 4],
        scale: f32,
        step: (f32, f32),
        count: (usize, usize),
    }
    let grids = layouts.into_iter().map(|size| {
        let mut m = margins.unwrap_or([EDGE; 4]);
        // Margins that leave no room are those of another paper.
        if m[1] + m[3] > size.0 * 0.8 || m[0] + m[2] > size.1 * 0.8 {
            m = [EDGE / 2.; 4];
        }
        // A drawing that fills its paper has its margins in itself: cutting it
        // up for ours would make four sheets of one.
        let fills = |s: f32| whole.0 * s <= size.0 + 1. && whole.1 * s <= size.1 + 1.;
        if margins.is_none() && asked.is_some_and(fills) {
            m = [0.; 4];
        }
        let room = (size.0 - m[1] - m[3], size.1 - m[0] - m[2]);
        let step = (
            (room.0 - overlap).max(room.0 / 2.),
            (room.1 - overlap).max(room.1 / 2.),
        );
        let scale = match asked {
            Some(scale) => scale,
            None if across > 1. => (room.0 + step.0 * (across - 1.)) / whole.0,
            // A small drawing stays small; only a poster is made larger.
            None => (room.0 / whole.0).min(room.1 / whole.1).min(1.),
        };
        let sheets = |length: f32, room: f32, step: f32| {
            // A hair over the edge is rounding, not another sheet.
            1 + ((length - room) / step - 0.001).ceil().max(0.) as usize
        };
        Grid {
            size,
            margins: m,
            scale: scale * POINTS,
            step,
            count: (
                sheets(whole.0 * scale, room.0, step.0),
                sheets(whole.1 * scale, room.1, step.1),
            ),
        }
    });
    // The paper lies so that it takes few sheets and, on those, shows more.
    let best = grids.min_by(|a, b| {
        let sheets = |g: &Grid| g.count.0.saturating_mul(g.count.1);
        sheets(a).cmp(&sheets(b)).then(b.scale.total_cmp(&a.scale))
    });
    let Some(g) = best else { return Vec::new() };
    let [top, right, bottom, left] = g.margins;
    let room = (g.size.0 - left - right, g.size.1 - top - bottom);
    if g.count.0.saturating_mul(g.count.1) > SHEETS {
        return Vec::new();
    }
    let middle = |room: f32, length: f32, count: usize| {
        if count == 1 {
            ((room - length * g.scale) / 2.).max(0.)
        } else {
            0.
        }
    };
    let at = (
        left + middle(room.0, area.w, g.count.0),
        top + middle(room.1, area.h, g.count.1),
    );
    let mut leaves = Vec::with_capacity(g.count.0 * g.count.1);
    for row in 0..g.count.1 {
        for col in 0..g.count.0 {
            let (x, y) = (
                col as f32 * g.step.0 / g.scale,
                row as f32 * g.step.1 / g.scale,
            );
            leaves.push(Leaf {
                drawing,
                size: g.size,
                scale: g.scale,
                view: Box2::new(
                    area.x + x,
                    area.y + y,
                    // One sheet shows all, also what is a hair over its edge.
                    if g.count.0 == 1 {
                        area.w
                    } else {
                        (room.0 / g.scale).min(area.w - x)
                    },
                    if g.count.1 == 1 {
                        area.h
                    } else {
                        (room.1 / g.scale).min(area.h - y)
                    },
                ),
                at,
            });
        }
    }
    leaves
}

struct Leaves<'a> {
    paper: &'a Paper,
    leaves: Vec<Leaf>,
    /// Other pages come too, which one that cannot be drawn does not stop.
    several: bool,
    partial: Cell<bool>,
}

impl Pages for Leaves<'_> {
    fn count(&self) -> usize {
        self.leaves.len()
    }

    fn size(&self, page: usize) -> (f32, f32) {
        self.leaves[page].size
    }

    fn draw(&self, page: usize, canvas: &mut Canvas<'_>, cancel: &Cancel) -> Result<()> {
        let leaf = &self.leaves[page];
        let Some(Drawing { page, .. }) = &self.paper.drawings[leaf.drawing] else {
            return Err(Error::Document("a page that cannot be drawn".into()));
        };
        let (s, v) = (leaf.scale, leaf.view);
        canvas.push_transform([s, 0., 0., s, leaf.at.0 - v.x * s, leaf.at.1 - v.y * s]);
        canvas.push_clip_rect(v.x, v.y, v.w, v.h);
        if let Some(color) = page.background.filter(|c| *c != [255; 4]) {
            canvas.fill_rect(v.x, v.y, v.w, v.h, &Paint::Solid(color));
        }
        let drawn = draw_page(page, Some(v), &mut OnCanvas(canvas), &|| {
            cancel.is_cancelled()
        });
        for (b, target) in &page.links {
            let (x, y) = (b.x.max(v.x), b.y.max(v.y));
            let (w, h) = (
                (b.x + b.w).min(v.x + v.w) - x,
                (b.y + b.h).min(v.y + v.h) - y,
            );
            if w > 0. && h > 0. {
                canvas.link(x, y, w, h, target);
            }
        }
        canvas.pop();
        canvas.pop();
        cancel.check()?;
        let partial = match drawn {
            Ok(partial) => partial,
            Err(_) if self.several => true,
            Err(error) => return Err(Error::Document(format!("{error:#}"))),
        };
        self.partial.set(self.partial.get() | partial);
        Ok(())
    }

    fn bookmarks(&self) -> Vec<Bookmark> {
        let mut marks: Vec<Bookmark> = Vec::new();
        let mut last = None;
        for (page, leaf) in self.leaves.iter().enumerate() {
            if last.replace(leaf.drawing) != Some(leaf.drawing) {
                let drawing = self.paper.drawings[leaf.drawing].as_ref();
                marks.push(Bookmark {
                    title: drawing.map_or_else(String::new, |d| d.page.name.clone()),
                    level: 1,
                    page,
                    top: 0.,
                });
            }
        }
        // One page needs no list of pages.
        if marks.len() < 2 { Vec::new() } else { marks }
    }
}

impl Source for Paper {
    fn build(&self, setup: &Setup, cancel: &Cancel) -> Result<Printout> {
        let chosen = if setup.option("what") == 1 {
            0..self.drawings.len()
        } else {
            self.current..self.current + 1
        };
        let several = chosen.len() > 1;
        let (mut leaves, mut missing) = (Vec::new(), 0);
        for index in chosen {
            cancel.check()?;
            let Some(drawing) = &self.drawings[index] else {
                missing += 1;
                continue;
            };
            let sheets = cut(drawing.area, index, setup);
            if sheets.is_empty() || leaves.len() + sheets.len() > SHEETS {
                return Err(Error::TooManyPages);
            }
            leaves.extend(sheets);
        }
        if leaves.is_empty() {
            return Err(Error::Document("no page can be drawn".into()));
        }
        let rtl = self.arabic();
        let info = Info {
            title: self.title.clone(),
            // Latin letters are the letters of many languages.
            language: rtl.then(|| "ar".into()),
            app: "Rosoom".into(),
        };
        let pages = Leaves {
            paper: self,
            leaves,
            several,
            partial: Cell::new(false),
        };
        // The sheets have their size and margins already.
        let whole = Setup {
            pages: setup.pages.clone(),
            ..Setup::default()
        };
        let mut printout = compose(&info, &pages, &whole, cancel)?;
        printout.partial |= pages.partial.get() || missing > 0;
        printout.notes.extend(left_out(missing));
        Ok(printout)
    }
}

/// Says that pages are missing, in English and Arabic.
fn left_out(pages: usize) -> Option<(String, String)> {
    let english = match pages {
        0 => return None,
        1 => "One page is left out.".into(),
        n => format!("{n} pages are left out."),
    };
    let arabic = match (pages, pages % 100) {
        (1, _) => "تُركت صفحة واحدة.".into(),
        (2, _) => "تُركت صفحتان.".into(),
        (n, 3..=10) => format!("تُركت {n} صفحات."),
        (n, _) => format!("تُركت {n} صفحة."),
    };
    Some((english, arabic))
}

/// A page drawn on a sheet of the PDF.
struct OnCanvas<'a, 'b>(&'a mut Canvas<'b>);

fn paint(ink: &Ink) -> Paint {
    match ink {
        Ink::Solid(c) => Paint::Solid(*c),
        Ink::Linear { start, end, stops } => Paint::Linear {
            start: *start,
            end: *end,
            stops: stops.clone(),
        },
        Ink::Radial {
            center,
            radius,
            stops,
        } => Paint::Radial {
            center: *center,
            radius: *radius,
            stops: stops.clone(),
        },
    }
}

impl Surface for OnCanvas<'_, '_> {
    fn push_transform(&mut self, t: Transform) {
        self.0.push_transform([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty]);
    }
    fn push_clip(&mut self, path: &Shape, even_odd: bool) {
        self.0.push_clip(path, even_odd);
    }
    fn push_opacity(&mut self, opacity: f32) {
        self.0.push_opacity(opacity);
    }
    fn pop(&mut self) {
        self.0.pop();
    }
    fn fill(&mut self, path: &Shape, ink: &Ink, even_odd: bool) {
        self.0.fill(path, &paint(ink), even_odd);
    }
    fn stroke(&mut self, path: &Shape, ink: &Ink, pen: &Pen) {
        let stroke = Stroke {
            width: pen.width,
            cap: pen.cap,
            join: pen.join,
            miter: pen.miter,
            dash: pen.dash.clone(),
            dash_offset: pen.dash_offset,
        };
        self.0.stroke(path, &paint(ink), &stroke);
    }
    fn text(
        &mut self,
        text: &str,
        line: &rosoom_render::Line,
        x: f32,
        y: f32,
        look: &dyn Fn(&rosoom_render::Glyph) -> (Color, f32),
    ) {
        let clusters = Clusters::new(line.glyphs.iter().map(|g| g.byte), line.range.end);
        for run in line.glyphs.chunk_by(|a, b| look(a) == look(b)) {
            let glyphs: Vec<Glyph> = run
                .iter()
                .filter_map(|g| {
                    Some(Glyph {
                        face: g.font.try_face()?,
                        id: g.id,
                        size: g.size,
                        x: x + g.x,
                        y: y + g.y,
                        advance: g.advance,
                        start: g.byte,
                    })
                })
                .collect();
            let (color, lean) = look(&run[0]);
            if lean != 0. {
                // Leaned over about the baseline.
                self.0.push_transform([1., 0., -lean, 1., lean * y, 0.]);
            }
            self.0.text(text, &glyphs, &clusters, &Paint::Solid(color));
            if lean != 0. {
                self.0.pop();
            }
        }
    }
    fn pixels(&mut self, rgba: &Arc<[u8]>, size: (u32, u32), b: Box2) {
        self.0.pixels(rgba, size, true, b.x, b.y, b.w, b.h);
    }
}

/// Opens the print window over the drawing.
pub fn open(ui: &EditorWindow, paper: Paper, suggested: PathBuf, desktop: Desktop) {
    let hooks = print_window::Hooks {
        suggest: Box::new(move |_| suggested.clone()),
        closed: Box::new(|ui, outcome| {
            if let Some(told) = told(&outcome, ui.get_rtl()) {
                ui.set_told(told.into());
            }
            ui.invoke_focus_editor();
        }),
        printers: (desktop.printers)(),
    };
    print_window::open(ui, paper.config(ui.get_rtl()), Arc::new(paper), hooks);
}

/// What to tell when the print window closed.
fn told(outcome: &Outcome, arabic: bool) -> Option<String> {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    Some(match (outcome, arabic) {
        (Outcome::None, _) => return None,
        (Outcome::Printed, false) => "Sent to the printer.".into(),
        (Outcome::Printed, true) => "أُرسل المخطط إلى الطابعة.".into(),
        (Outcome::Stopped, false) => {
            "Printing stopped. Some pages may already have been printed.".into()
        }
        (Outcome::Stopped, true) => "توقفت الطباعة. ربما طُبعت بعض الصفحات.".into(),
        (Outcome::Saved(path), false) => format!("Saved as {}", name(path)),
        (Outcome::Saved(path), true) => format!("حُفظ باسم \u{2068}{}\u{2069}", name(path)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use maktab_kit::print::setup::Margins;

    fn setup(sheets: usize) -> Setup {
        let mut setup = Setup {
            paper: Sized::A4,
            ..Setup::default()
        };
        setup.options.insert("sheets", sheets - 1);
        setup
    }

    /// The parts cover the drawing without a gap, and each fits on its sheet.
    fn whole(area: Box2, setup: &Setup) -> Vec<Leaf> {
        let leaves = cut(area, 0, setup);
        assert!(!leaves.is_empty());
        let (mut right, mut bottom) = (area.x, area.y);
        for leaf in &leaves {
            let v = leaf.view;
            assert!(v.w > 0. && v.h > 0.);
            assert!(leaf.at.0 + v.w * leaf.scale <= leaf.size.0 + 0.01);
            assert!(leaf.at.1 + v.h * leaf.scale <= leaf.size.1 + 0.01);
            if v.y == area.y {
                assert!(v.x <= right + 0.01, "a gap");
                right = v.x + v.w;
            }
            if v.x == area.x {
                assert!(v.y <= bottom + 0.01, "a gap");
                bottom = v.y + v.h;
            }
        }
        assert!((right - area.x - area.w).abs() < 0.1);
        assert!((bottom - area.y - area.h).abs() < 0.1);
        leaves
    }

    #[test]
    fn a_drawing_is_cut_into_sheets() {
        let wide = Box2::new(-40., 25., 1600., 700.);
        // One sheet, which lies on its side as the drawing does.
        let one = whole(wide, &setup(1));
        assert_eq!(one.len(), 1);
        assert!(one[0].size.0 > one[0].size.1);
        for sheets in 2..=4 {
            let mut s = setup(sheets);
            for overlap in [0, 1] {
                s.options.insert("overlap", overlap);
                let leaves = whole(wide, &s);
                let across = leaves.iter().filter(|l| l.view.y == wide.y).count();
                assert_eq!(across, sheets);
            }
            s.orientation = Orientation::Portrait;
            assert!(whole(wide, &s).iter().all(|l| l.size.0 < l.size.1));
        }
        // At its own size it takes what it needs.
        let mut actual = setup(1);
        actual.scale = Scale::Actual;
        assert_eq!(whole(Box2::new(0., 0., 300., 200.), &actual).len(), 1);
        assert!(whole(wide, &actual).len() > 1);
        actual.scale = Scale::Percent(400);
        actual.margins = Margins::Wide;
        actual.paper = Sized::A5;
        whole(wide, &actual);
        // A poster nobody wants is refused.
        assert!(cut(Box2::new(0., 0., 1e6, 1e6), 0, &actual).is_empty());
    }

    #[test]
    fn a_sheet_can_be_as_large_as_the_drawing() {
        let area = Box2::new(-10., -10., 400., 200.);
        let mut s = Setup::default();
        let leaf = &whole(area, &s)[0];
        assert_eq!((leaf.size, leaf.at), ((288., 144.), (0., 0.)));
        s.margins = Margins::Narrow;
        assert_eq!(whole(area, &s)[0].size, (360., 216.));
    }

    #[test]
    fn a_drawing_that_fills_its_paper_is_one_sheet() {
        let full = Box2::new(0., 0., 827., 1169.);
        for area in [full, Box2::new(0., 0., 1169., 827.)] {
            for scale in [Scale::Actual, Scale::Percent(100), Scale::Fit] {
                let mut s = setup(1);
                s.scale = scale;
                let leaves = cut(area, 0, &s);
                assert_eq!(leaves.len(), 1, "{scale:?}");
                let leaf = &leaves[0];
                assert_eq!(leaf.size.0 > leaf.size.1, area.w > area.h);
                assert_eq!((leaf.view.w, leaf.view.h), (area.w, area.h));
                assert!(leaf.at.0 + area.w * leaf.scale <= leaf.size.0 + 1.);
                assert!(leaf.at.1 + area.h * leaf.scale <= leaf.size.1 + 1.);
                assert_eq!(scale == Scale::Fit, leaf.scale < POINTS);
            }
        }
        // Margins that were asked for are kept.
        let mut s = setup(1);
        (s.scale, s.margins) = (Scale::Actual, Margins::Normal);
        assert!(whole(full, &s).len() > 1);
    }

    #[test]
    fn a_small_drawing_stays_small() {
        let small = Box2::new(10., 10., 200., 100.);
        let leaf = &whole(small, &setup(1))[0];
        assert_eq!(leaf.scale, POINTS);
        assert!(leaf.size.0 > leaf.size.1, "the paper lies as the drawing");
        let (left, right) = (leaf.at.0, leaf.at.0 + 200. * leaf.scale);
        assert!((left - (leaf.size.0 - right)).abs() < 0.1, "in the middle");
        // A poster is large.
        assert!(whole(small, &setup(2))[0].scale > 4. * POINTS);
        let mut half_more = setup(1);
        half_more.scale = Scale::Percent(150);
        assert!((whole(small, &half_more)[0].scale - 1.5 * POINTS).abs() < 1e-4);
    }

    #[test]
    fn a_page_that_cannot_be_drawn_does_not_stop_the_others() {
        use_fonts().unwrap();
        let drawing = |w, h| {
            Some(Drawing {
                page: Arc::new(Page::new("Page", w, h)),
                area: Box2::new(0., 0., w, h),
            })
        };
        let build = |current, what| {
            let bad = drawing(f32::NAN, 10.);
            let pages = vec![drawing(827., 1169.), None, bad, drawing(850., 1100.)];
            let paper = Paper::of(pages, current, "Plan").unwrap();
            let mut setup = paper.config(false).setup;
            setup.options.insert("what", what);
            let job = paper.build(&setup, &Cancel::default());
            (paper.paper, job)
        };
        let (paper, job) = build(0, 0);
        let job = job.unwrap();
        assert_eq!(
            (paper, job.sheets.len(), job.partial),
            (Sized::A4, 1, false)
        );
        assert!(job.notes.is_empty());
        assert_eq!(build(3, 0).0, Sized::Letter);
        assert!(matches!(build(1, 0).1, Err(Error::Document(_))));
        let all = build(1, 1).1.unwrap();
        assert_eq!((all.sheets.len(), all.partial), (2, true));
        assert_eq!(all.notes[0].0, "2 pages are left out.");
    }
}
