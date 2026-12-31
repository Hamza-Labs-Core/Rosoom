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
use rosoom_render::{Ink, Pen, Surface, draw_page, word_links};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Points in one unit of a drawing at 100%: a drawing counts 100 units to an
/// inch of its paper, so A4 is 827 x 1169.
const POINTS: f32 = 0.72;
/// The edge of a chosen paper, 10 mm, which most printers cannot print on.
const EDGE: f32 = 28.35;
/// Width of each step in the glue overlap selector, in points.
const FIVE_MM: f32 = 5. * 72. / 25.4;
/// The switch for a PDF that can be edited.
const EDITABLE: &str = "diagram";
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
    description: String,
    id: Option<String>,
    page: Arc<Page>,
    area: Box2,
    /// The links of its shapes and words.
    links: Vec<(Box2, String)>,
}

impl Drawing {
    fn new(page: Arc<Page>, area: Box2, mut links: Vec<(Box2, String)>) -> Self {
        links.extend(word_links(&page));
        Self {
            description: String::new(),
            id: None,
            page,
            area,
            links,
        }
    }
}

/// The drawing as it was when the print window opened.
pub struct Paper {
    /// `None` is a page that cannot be drawn. The others still can.
    drawings: Vec<Option<Drawing>>,
    names: Vec<String>,
    /// What a page that can only be shown leaves out, in English and Arabic.
    unshown: Vec<[String; 2]>,
    current: usize,
    title: String,
    paper: Sized,
    /// The whole diagram as a PDF holds it, for the PDF that can be edited.
    diagram: Option<Vec<u8>>,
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
                let mut drawing = Drawing::new(Arc::new(page), p.picture_bounds(), p.links());
                drawing.description = p.descriptions(drawing.area);
                drawing.id = p.diagram_id().map(str::to_owned);
                Some(drawing)
            })
            .collect();
        let names = session.pages().iter().map(|p| p.name.clone()).collect();
        Self::of(drawings, names, current, title)
    }

    /// The pages of a drawing that can only be shown.
    pub fn viewed(
        pages: &[Arc<Page>],
        current: usize,
        title: impl Into<String>,
    ) -> anyhow::Result<Self> {
        use_fonts()?;
        let drawings = pages.iter().map(|page| {
            let area = Box2::new(0., 0., page.width, page.height);
            Some(Drawing::new(page.clone(), area, page.links.clone()))
        });
        let names = pages.iter().map(|page| page.name.clone()).collect();
        Self::of(drawings.collect(), names, current, title)
    }

    /// With a line for each page about what it leaves out, in English and
    /// Arabic. It is empty for a page that shows everything.
    #[must_use]
    pub fn leaving_out(self, unshown: Vec<[String; 2]>) -> Self {
        Self { unshown, ..self }
    }

    /// Offers to put the whole diagram into the PDF, so that Rosoom and draw.io
    /// can open it and edit it again. It has all pages and hidden layers.
    #[must_use]
    pub fn with_diagram(self, session: &DiagramSession) -> Self {
        let diagram = match rosoom_core::write::drawio_for_pdf(session) {
            Ok(diagram) => Some(diagram),
            Err(_) => {
                // The error can have words of the diagram.
                tracing::warn!("this diagram cannot be put into a PDF");
                None
            }
        };
        Self { diagram, ..self }
    }

    /// All pages and the diagram, for when there is no window. That one says
    /// which pages it leaves out, so here it is an error to leave out any.
    pub fn editable_pdf(&self) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(self.diagram.is_some(), "the diagram cannot be in a PDF");
        let pages = self.drawings.len();
        let mut setup = self.config(false).setup;
        setup.options.insert("what", 1);
        setup.options.insert(EDITABLE, 1);
        let job = self
            .build(&setup, &Cancel::default())
            .map_err(|_| anyhow::anyhow!("the pages could not be laid out"))?;
        let sheets = job.sheets.len();
        // A page can also fail while it is drawn, and then its sheets are gone.
        let wanted = self.drawings.iter().enumerate().map(|(index, drawing)| {
            let drawing = drawing.as_ref()?;
            Some(cut(drawing.area, index, &setup).len())
        });
        if wanted.sum::<Option<usize>>() != Some(sheets) || sheets < pages {
            tracing::warn!(pages, sheets, "an editable PDF would not have all pages");
            anyhow::bail!("a page cannot be drawn, so the PDF would leave it out");
        }
        tracing::info!(
            pages,
            sheets,
            partial = job.partial,
            bytes = job.pdf.len(),
            "wrote an editable PDF"
        );
        Ok(job.pdf)
    }

    fn of(
        mut drawings: Vec<Option<Drawing>>,
        names: Vec<String>,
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
            names,
            unshown: Vec::new(),
            current,
            title: title.into(),
            paper: paper.unwrap_or(Sized::A4),
            diagram: None,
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
            choices: vec![
                ("None", "بلا تداخل"),
                ("5 mm", "٥ مم"),
                ("10 mm", "١٠ مم"),
                ("15 mm", "١٥ مم"),
                ("20 mm", "٢٠ مم"),
            ],
        });
        config.extras.push(Extra {
            id: "labels",
            label: ("Sheet labels", "ترقيم الأوراق"),
            choices: vec![
                ("Off", "بلا ترقيم"),
                ("English", "الإنجليزية"),
                ("Arabic", "العربية"),
            ],
        });
        config.extras.push(Extra {
            id: "marks",
            label: ("Cut marks", "علامات القص"),
            choices: Vec::new(),
        });
        if self.diagram.is_some() {
            config.extras.push(Extra {
                id: EDITABLE,
                label: (
                    "Include the editable diagram",
                    "تضمين المخطط القابل للتعديل",
                ),
                choices: Vec::new(),
            });
        }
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
#[derive(Clone, Copy)]
struct Leaf {
    drawing: usize,
    /// The sheet in points.
    size: (f32, f32),
    /// Points in one unit of the drawing.
    scale: f32,
    /// The part shown, and where its corner lies on the sheet.
    view: Box2,
    at: (f32, f32),
    /// Original row and column, before a page range is applied.
    tile: Option<(usize, usize)>,
}

fn sheet_label(mut row: usize, col: usize, arabic: bool) -> String {
    let alphabet = if arabic {
        "أبتثجحخدذرزسشصضطظعغفقكلمنهوي"
    } else {
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
    };
    let base = alphabet.chars().count();
    let mut label = String::new();
    loop {
        label.insert(0, alphabet.chars().nth(row % base).unwrap());
        if row < base {
            break;
        }
        row = row / base - 1;
    }
    for d in (col + 1).to_string().bytes() {
        label.push(if arabic {
            char::from_u32('٠' as u32 + u32::from(d - b'0')).unwrap()
        } else {
            char::from(d)
        });
    }
    label
}

impl Leaf {
    fn content(&self) -> Box2 {
        Box2::new(
            self.at.0,
            self.at.1,
            self.view.w * self.scale,
            self.view.h * self.scale,
        )
    }

    fn crop_marks(&self) -> [Box2; 8] {
        let b = self.content();
        let (x, y, right, bottom) = (b.x, b.y, b.x + b.w, b.y + b.h);
        // Leave a three-point gap between each hairline and the drawing.
        [
            Box2::new(x - 15., y - 0.25, 12., 0.5),
            Box2::new(x - 15., bottom - 0.25, 12., 0.5),
            Box2::new(right + 3., y - 0.25, 12., 0.5),
            Box2::new(right + 3., bottom - 0.25, 12., 0.5),
            Box2::new(x - 0.25, y - 15., 0.5, 12.),
            Box2::new(right - 0.25, y - 15., 0.5, 12.),
            Box2::new(x - 0.25, bottom + 3., 0.5, 12.),
            Box2::new(right - 0.25, bottom + 3., 0.5, 12.),
        ]
    }

    fn guides(&self, canvas: &mut Canvas<'_>, setup: &Setup, partial: &Cell<bool>) {
        let Some((row, col)) = self.tile else { return };
        let black = [0, 0, 0, 255];
        if setup.option("marks") == 1 {
            for m in self.crop_marks() {
                canvas.fill_rect(m.x, m.y, m.w, m.h, &Paint::Solid(black));
            }
        }
        let language = setup.option("labels");
        if language == 0 {
            return;
        }
        let arabic = language == 2;
        let bounds = Box2::new(EDGE, 0., self.size.0 - 2. * EDGE, EDGE);
        let label = rosoom_core::TextBox {
            bounds,
            text: sheet_label(row, col, arabic),
            size: 10.,
            rtl: Some(arabic),
            no_wrap: true,
            ..Default::default()
        };
        let Ok(lines) = label.shaped_lines() else {
            partial.set(true);
            return;
        };
        let Some(line) = lines.first() else {
            partial.set(true);
            return;
        };
        // Clip even overhanging glyphs to the top margin in paper coordinates.
        canvas.push_clip_rect(bounds.x, bounds.y, bounds.w, bounds.h);
        OnCanvas(canvas, partial).text(
            &label.text,
            line,
            (self.size.0 - line.width) / 2.,
            19.,
            &|_| (black, 0.),
        );
        canvas.pop();
    }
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
            tile: None,
        }];
    };
    let overlap = setup.option("overlap").min(4) as f32 * FIVE_MM;
    let guides = setup.option("labels") != 0 || setup.option("marks") == 1;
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
        let sheets = |length: f32, room: f32, step: f32| {
            // A hair over the edge is rounding, not another sheet.
            1 + ((length - room) / step - 0.001).ceil().max(0.) as usize
        };
        let step = |room: f32| (room - overlap).max(room / 2.);
        // With borderless paper, reserve space only if tiling is already necessary.
        if guides
            && m == [0.; 4]
            && asked.map_or(across > 1., |s| {
                sheets(whole.0 * s, size.0, step(size.0)) > 1
                    || sheets(whole.1 * s, size.1, step(size.1)) > 1
            })
        {
            m = [EDGE; 4];
        }
        let room = (size.0 - m[1] - m[3], size.1 - m[0] - m[2]);
        let step = (step(room.0), step(room.1));
        let scale = match asked {
            Some(scale) => scale,
            None if across > 1. => (room.0 + step.0 * (across - 1.)) / whole.0,
            // A small drawing stays small; only a poster is made larger.
            None => (room.0 / whole.0).min(room.1 / whole.1).min(1.),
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
                tile: (g.count != (1, 1)).then_some((row, col)),
            });
        }
    }
    leaves
}

struct Leaves<'a> {
    paper: &'a Paper,
    setup: &'a Setup,
    leaves: Vec<Leaf>,
    partial: Cell<bool>,
    /// The drawings in which some patterns became one color.
    flat: RefCell<BTreeSet<usize>>,
    /// The drawings that failed while they were drawn, and why the last did.
    failed: RefCell<Vec<usize>>,
    error: RefCell<Option<Error>>,
}

impl Leaves<'_> {
    // Maktab-Kit only exposes URI actions. Add local destinations to its
    // finished PDF once selection and retries have fixed the page order.
    fn add_destinations(&self, bytes: &mut Vec<u8>) -> anyhow::Result<()> {
        use lopdf::{Document, Object, dictionary};
        let mut targets = std::collections::HashMap::new();
        for (index, leaf) in self.leaves.iter().enumerate() {
            if let Some(id) = self.paper.drawings[leaf.drawing]
                .as_ref()
                .and_then(|d| d.id.as_deref())
            {
                targets.entry(id).or_insert(index);
            }
        }
        let mut document = None;
        for (index, leaf) in self.leaves.iter().enumerate() {
            let Some(drawing) = &self.paper.drawings[leaf.drawing] else {
                continue;
            };
            let mut destinations = Vec::new();
            for (b, link) in &drawing.links {
                let Some(id) = link
                    .strip_prefix("data:page/id,")
                    .filter(|id| !id.is_empty())
                else {
                    continue;
                };
                let Some(&target) = targets.get(id) else {
                    continue;
                };
                let v = leaf.view;
                let x = |p: f32| leaf.at.0 + (p - v.x).clamp(0., v.w) * leaf.scale;
                let y = |p: f32| leaf.size.1 - leaf.at.1 - (p - v.y).clamp(0., v.h) * leaf.scale;
                let (l, bottom, r, t) = (x(b.x), y(b.y + b.h), x(b.x + b.w), y(b.y));
                if !(l < r && bottom < t) {
                    continue;
                }
                destinations.push((target, [l, bottom, r, t]));
            }
            if destinations.is_empty() && drawing.description.is_empty() {
                continue;
            }
            if document.is_none() {
                let pdf = Document::load_mem(bytes)?;
                let ids: Vec<_> = pdf.page_iter().collect();
                anyhow::ensure!(ids.len() == self.leaves.len(), "unexpected PDF page count");
                document = Some((pdf, ids));
            }
            let (pdf, ids) = document.as_mut().context("missing PDF")?;
            if !drawing.description.is_empty() {
                let id = ids[index];
                let mut streams = pdf.get_page_contents(id);
                let marker = |bytes| lopdf::Stream::new(dictionary! {}, bytes);
                let start = rosoom_render::figure_start(&drawing.description);
                streams.insert(0, pdf.add_object(marker(start.into_bytes())));
                streams.push(pdf.add_object(marker(b"\nEMC\n".to_vec())));
                let contents = streams.into_iter().map(Object::Reference).collect();
                pdf.get_dictionary_mut(id)?
                    .set("Contents", Object::Array(contents));
            }
            if destinations.is_empty() {
                continue;
            }
            let annotations = destinations
                .into_iter()
                .map(|(target, rect)| {
                    let annotation = pdf.add_object(dictionary! {
                        "Type"=>"Annot", "Subtype"=>"Link",
                        "Rect"=>Object::Array(rect.map(Object::from).to_vec()),
                        "Border"=>vec![0.into(),0.into(),0.into()],
                        "Dest"=>vec![ids[target].into(),Object::Name(b"Fit".to_vec())],
                    });
                    Object::Reference(annotation)
                })
                .collect::<Vec<_>>();
            let page = pdf.get_dictionary_mut(ids[index])?;
            if !page.has(b"Annots") {
                page.set("Annots", Object::Array(annotations));
            } else {
                page.get_mut(b"Annots")?.as_array_mut()?.extend(annotations);
            }
        }
        if let Some((mut pdf, ids)) = document {
            bytes.clear();
            pdf.save_to(bytes)?;
            tracing::debug!(sheets = ids.len(), "wrote PDF descriptions and page links");
        }
        Ok(())
    }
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
        let Some(Drawing { page, links, .. }) = &self.paper.drawings[leaf.drawing] else {
            return Err(Error::Document("a page that cannot be drawn".into()));
        };
        let (s, v) = (leaf.scale, leaf.view);
        canvas.push_transform([s, 0., 0., s, leaf.at.0 - v.x * s, leaf.at.1 - v.y * s]);
        canvas.push_clip_rect(v.x, v.y, v.w, v.h);
        if let Some(color) = page.background.filter(|c| *c != [255; 4]) {
            canvas.fill_rect(v.x, v.y, v.w, v.h, &Paint::Solid(color));
        }
        let drawn = draw_page(page, Some(v), &mut OnCanvas(canvas, &self.partial), &|| {
            cancel.is_cancelled()
        });
        for (b, target) in links {
            let Some(target) = rosoom_render::pdf_uri(target) else {
                continue;
            };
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
        let drawn = match drawn {
            Ok(drawn) => drawn,
            Err(error) => {
                // Nothing of it is printed. The sheets are made again without.
                self.failed.borrow_mut().push(leaf.drawing);
                *self.error.borrow_mut() = Some(Error::Document(format!("{error:#}")));
                return Ok(());
            }
        };
        leaf.guides(canvas, self.setup, &self.partial);
        self.partial.set(self.partial.get() | drawn.partial);
        if drawn.flat {
            self.flat.borrow_mut().insert(leaf.drawing);
        }
        Ok(())
    }

    fn bookmarks(&self) -> Vec<Bookmark> {
        let mut marks: Vec<Bookmark> = Vec::new();
        let mut seen = HashSet::new();
        for (page, leaf) in self.leaves.iter().enumerate() {
            if seen.insert(leaf.drawing) {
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
        let (mut leaves, mut missing) = (Vec::new(), BTreeSet::new());
        for index in chosen {
            cancel.check()?;
            let Some(drawing) = &self.drawings[index] else {
                missing.insert(index);
                continue;
            };
            let sheets = cut(drawing.area, index, setup);
            if sheets.is_empty() || leaves.len() + sheets.len() > SHEETS {
                return Err(Error::TooManyPages);
            }
            if sheets.len() > 1 {
                tracing::debug!(
                    sheets = sheets.len(),
                    labels = setup.option("labels"),
                    marks = setup.option("marks") == 1,
                    overlap_mm = setup.option("overlap").min(4) * 5,
                    "poster layout"
                );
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
        // The numbers of the sheets stay when a page is left out.
        let chosen = setup.selected(leaves.len())?;
        let mut leaves: Vec<Leaf> = chosen.into_iter().map(|at| leaves[at]).collect();
        // The sheets have their size and margins already.
        let whole = Setup::default();
        loop {
            let pages = Leaves {
                paper: self,
                setup,
                leaves: leaves.clone(),
                partial: Cell::new(false),
                flat: RefCell::default(),
                failed: RefCell::default(),
                error: RefCell::default(),
            };
            let mut printout = compose(&info, &pages, &whole, cancel)?;
            if let Some(error) = pages.error.take() {
                let failed = pages.failed.take();
                leaves.retain(|leaf| !failed.contains(&leaf.drawing));
                if leaves.is_empty() {
                    return Err(error);
                }
                tracing::warn!(pages = ?failed, %error, "pages are left out");
                missing.extend(failed);
                continue;
            }
            pages.add_destinations(&mut printout.pdf).map_err(|_| {
                Error::Document("could not write PDF descriptions and links".into())
            })?;
            if let Some(diagram) = &self.diagram
                && setup.option(EDITABLE) == 1
            {
                attach(&mut printout.pdf, diagram)
                    .map_err(|_| Error::Document("could not put the diagram in the PDF".into()))?;
                printout.notes.push((
                    "The PDF also holds the editable diagram, with all pages and hidden layers."
                        .into(),
                    "يتضمن ملف PDF أيضًا المخطط القابل للتعديل بكل صفحاته وطبقاته المخفية.".into(),
                ));
            }
            printout.partial |= pages.partial.get() || !missing.is_empty();
            printout.notes.extend(self.left_out(&missing));
            let shown: BTreeSet<usize> = leaves.iter().map(|leaf| leaf.drawing).collect();
            printout.notes.extend(self.not_shown(&shown));
            printout.notes.extend(self.flattened(&pages.flat.take()));
            return Ok(printout);
        }
    }
}

/// More names or lines would fill the window.
const NAMED: usize = 12;
const LINES: usize = 3;

impl Paper {
    /// Its name in quotes, or its number when it has none.
    fn name(&self, page: usize, arabic: bool) -> String {
        match self.names.get(page).map(|name| name.trim()) {
            Some(name) if !name.is_empty() && arabic => format!("«\u{2068}{name}\u{2069}»"),
            Some(name) if !name.is_empty() => format!("“\u{2068}{name}\u{2069}”"),
            _ => (page + 1).to_string(),
        }
    }

    /// The names of these pages, in English and Arabic.
    fn list(&self, pages: &BTreeSet<usize>) -> (String, String) {
        let list = |comma: &str, arabic| {
            let names = pages.iter().take(NAMED);
            let names: Vec<_> = names.map(|&page| self.name(page, arabic)).collect();
            let more = if pages.len() > NAMED { "…" } else { "" };
            names.join(comma) + more
        };
        (list(", ", false), list("، ", true))
    }

    /// Says that some patterns are not on the paper as they are on the screen.
    fn flattened(&self, pages: &BTreeSet<usize>) -> Option<(String, String)> {
        let (english, arabic) = self.list(pages);
        match pages.len() {
            0 => None,
            _ if self.drawings.len() < 2 => Some((
                "There are too many patterns. Some of them are printed as one color.".into(),
                "النقوش كثيرة جدًا، فيُطبع بعضها بلون واحد.".into(),
            )),
            1 => Some((
                format!(
                    "Page {english} has too many patterns. Some of them are printed as one color."
                ),
                format!("النقوش كثيرة جدًا في الصفحة {arabic}، فيُطبع بعضها بلون واحد."),
            )),
            _ => Some((
                format!(
                    "These pages have too many patterns, and some are printed as one color: {english}."
                ),
                format!("النقوش كثيرة جدًا في هذه الصفحات، فيُطبع بعضها بلون واحد: {arabic}."),
            )),
        }
    }

    /// Says which pages are missing, in English and Arabic.
    fn left_out(&self, missing: &BTreeSet<usize>) -> Option<(String, String)> {
        let (english, arabic) = self.list(missing);
        match missing.len() {
            0 => None,
            1 => Some((
                format!("Page {english} could not be drawn and is left out."),
                format!("تعذّر رسم الصفحة {arabic}، فتُركت."),
            )),
            _ => Some((
                format!("Pages that could not be drawn are left out: {english}."),
                format!("تعذّر رسم هذه الصفحات، فتُركت: {arabic}."),
            )),
        }
    }

    /// What the printed pages leave out, as the status bar says it.
    fn not_shown(&self, pages: &BTreeSet<usize>) -> Vec<(String, String)> {
        let told = |&&page: &&usize| {
            self.unshown
                .get(page)
                .is_some_and(|line| !line[0].is_empty())
        };
        let mut notes: Vec<_> = pages
            .iter()
            .filter(told)
            .take(LINES)
            .map(|&page| {
                let [english, arabic] = &self.unshown[page];
                if self.drawings.len() < 2 {
                    return (format!("{english}."), format!("{arabic}."));
                }
                (
                    format!("Page {}. {english}.", self.name(page, false)),
                    format!("الصفحة {}. {arabic}.", self.name(page, true)),
                )
            })
            .collect();
        if pages.iter().filter(told).count() > LINES {
            notes.push((
                "Other pages leave out parts too.".into(),
                "وفي صفحات أخرى أجزاء لا تظهر أيضًا.".into(),
            ));
        }
        notes
    }
}

/// A page drawn on a sheet of the PDF.
///
/// Letters that no font has are told with the rest that could not be drawn.
struct OnCanvas<'a, 'b>(&'a mut Canvas<'b>, &'a Cell<bool>);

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
        let letter = |g: &rosoom_render::Glyph| {
            let rest = text.get(g.byte..).unwrap_or_default();
            rest.starts_with(char::is_alphanumeric)
        };
        let without =
            |g: &rosoom_render::Glyph| g.font.try_face().is_none() || (g.id == 0 && letter(g));
        if line.glyphs.iter().any(without) {
            self.1.set(true);
        }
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

/// Puts the diagram into a finished PDF as an attached file, the way draw.io
/// does. Both programs look for these words in the file and not for its
/// objects, so the stream comes first, and its dictionary keeps this order.
fn attach(bytes: &mut Vec<u8>, diagram: &[u8]) -> anyhow::Result<()> {
    use lopdf::{Dictionary, Document, Object, Stream, dictionary};
    let mut pdf = Document::load_mem(bytes)?;
    // draw.io reads no other version.
    pdf.version = "1.7".into();
    let kind = b"application/vnd.jgraph.mxfile".to_vec();
    let file = pdf.add_object(Stream::new(
        dictionary! {
            "Type" => "EmbeddedFile",
            "Subtype" => Object::Name(kind),
            "Filter" => "FlateDecode",
        },
        diagram.to_vec(),
    ));
    let name = || Object::string_literal("diagram.drawio");
    let spec = pdf.add_object(dictionary! {
        "Type" => "Filespec",
        "F" => name(),
        "UF" => name(),
        "AFRelationship" => "Source",
        "EF" => dictionary! { "F" => file, "UF" => file },
    });
    // The names of other things in the file stay.
    let mut names = match pdf.catalog()?.get(b"Names") {
        Ok(Object::Reference(id)) => pdf.get_dictionary(*id)?.clone(),
        Ok(Object::Dictionary(names)) => names.clone(),
        _ => Dictionary::new(),
    };
    names.set(
        "EmbeddedFiles",
        dictionary! { "Names" => vec![name(), spec.into()] },
    );
    let names = pdf.add_object(names);
    let catalog = pdf.catalog_mut()?;
    catalog.set("Names", names);
    catalog.set("AF", vec![spec.into()]);
    bytes.clear();
    pdf.save_to(bytes)?;
    anyhow::ensure!(
        bytes.len() <= rosoom_core::MAX_DOCUMENT_BYTES,
        "too large to open again"
    );
    tracing::debug!(
        attached = diagram.len(),
        bytes = bytes.len(),
        "put the diagram in the PDF"
    );
    Ok(())
}

/// A PDF of all pages that Rosoom and draw.io can edit, without a window.
pub fn editable_pdf(session: &DiagramSession, title: impl Into<String>) -> anyhow::Result<Vec<u8>> {
    let paper = Paper::new(session, 0, title)?.with_diagram(session);
    paper.editable_pdf()
}

/// How many pages people see in a PDF.
pub(crate) fn page_count(pdf: &[u8]) -> anyhow::Result<usize> {
    Ok(lopdf::Document::load_mem(pdf)?.page_iter().count())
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

    #[test]
    fn print_and_pdf_use_only_the_requested_layers() {
        use rosoom_core::edit::{Layer, NodeKind};
        let mut s = DiagramSession::new_blank(800., 600.).unwrap();
        s.change_layer(
            0,
            1,
            Layer {
                name: "Notes".into(),
                hidden: false,
                locked: false,
            },
        )
        .unwrap();
        for (layer, x) in [(0, 20.), (1, 510.)] {
            s.insert_node(
                0,
                layer,
                NodeKind::Rectangle,
                Box2::new(x, 50., 90., 50.),
                "",
            )
            .unwrap();
        }
        let paper = Paper::new(&s.output_layers(0, &[false, true]), 0, "Notes").unwrap();
        assert!(paper.drawings[0].as_ref().unwrap().area.x > 400.);
        assert!(s.pages()[0].picture_bounds().x < 100.);
    }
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
    fn poster_guides_stay_outside_every_tile() {
        let mut s = setup(1);
        s.orientation = Orientation::Portrait;
        s.margins = Margins::None;
        s.options.insert("marks", 1);
        s.options.insert("labels", 1);
        let area = Box2::new(-5., 9., 1200., 1200.);
        let single = whole(area, &s);
        assert_eq!(single.len(), 1);
        assert!(single[0].tile.is_none());
        assert!(single[0].at.0 < 0.01);
        s.options.insert("sheets", 1);
        for (index, mm) in [0., 5., 10., 15., 20.].into_iter().enumerate() {
            s.options.insert("overlap", index);
            let pages = whole(area, &s);
            assert_eq!(pages.len(), 4);
            let first = pages[0];
            let dx = first.view.x + first.view.w - pages[1].view.x;
            let dy = first.view.y + first.view.h - pages[2].view.y;
            for delta in [dx, dy] {
                assert!((delta * first.scale - mm * 72. / 25.4).abs() < 0.01);
            }
            for (i, page) in pages.iter().enumerate() {
                assert_eq!(page.tile, Some((i / 2, i % 2)));
                let b = page.content();
                assert!(b.y >= EDGE);
                let marks = page.crop_marks();
                assert_eq!(marks.len(), 8);
                for m in marks {
                    assert!(m.x >= 0. && m.y >= 0.);
                    assert!(m.x + m.w <= page.size.0 && m.y + m.h <= page.size.1);
                    assert!(
                        m.x + m.w <= b.x
                            || m.x >= b.x + b.w
                            || m.y + m.h <= b.y
                            || m.y >= b.y + b.h
                    );
                }
            }
        }
        s.options.insert("sheets", 0);
        s.scale = Scale::Actual;
        assert!(whole(area, &s).iter().all(|p| p.tile.is_some()));
    }

    #[test]
    fn poster_labels_use_row_letters_and_column_digits() {
        assert_eq!(sheet_label(0, 0, false), "A1");
        assert_eq!(sheet_label(1, 1, false), "B2");
        assert_eq!(sheet_label(26, 10, false), "AA11");
        assert_eq!(sheet_label(0, 0, true), "أ١");
        assert_eq!(sheet_label(1, 11, true), "ب١٢");
        assert_eq!(sheet_label(28, 0, true), "أأ١");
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
            let page = Arc::new(Page::new("Page", w, h));
            Some(Drawing::new(page, Box2::new(0., 0., w, h), Vec::new()))
        };
        let build = |current, what| {
            let bad = drawing(f32::NAN, 10.);
            let pages = vec![drawing(827., 1169.), None, bad, drawing(850., 1100.)];
            let names = ["One", "Two", " ", "Four"].map(String::from).to_vec();
            let paper = Paper::of(pages, names, current, "Plan").unwrap();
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
        assert_eq!(
            all.notes[0].0,
            "Pages that could not be drawn are left out: “\u{2068}Two\u{2069}”, 3."
        );
    }

    /// A page of this many groups in each other, of which 64 can be drawn.
    fn nested(name: &str, groups: usize) -> Arc<Page> {
        let mut page = Page::new(name, 827., 1169.);
        let text = Item::Text(rosoom_core::TextBox {
            bounds: Box2::new(100., 100., 400., 80.),
            text: name.into(),
            size: 24.,
            ..Default::default()
        });
        let group = |items| Item::Group {
            opacity: 1.,
            transform: Transform::identity(),
            clip: None,
            items,
        };
        let deep = (0..groups).fold(text.clone(), |item, _| group(vec![item]));
        page.items = vec![text, deep];
        Arc::new(page)
    }

    /// Nothing is printed of a page that fails halfway, and it is named.
    #[test]
    fn a_page_that_fails_halfway_is_left_out() {
        use_fonts().unwrap();
        let pages = [nested("First", 1), nested("Deep", 80), nested("Last", 1)];
        let paper = Paper::viewed(&pages, 1, "Plan").unwrap();
        let mut setup = paper.config(false).setup;
        let alone = paper.build(&setup, &Cancel::default());
        assert!(matches!(alone, Err(Error::Document(_))));
        setup.options.insert("what", 1);
        let job = paper.build(&setup, &Cancel::default()).unwrap();
        assert_eq!((job.sheets.len(), job.partial), (2, true));
        assert_eq!(
            job.notes,
            [(
                "Page “\u{2068}Deep\u{2069}” could not be drawn and is left out.".to_string(),
                "تعذّر رسم الصفحة «\u{2068}Deep\u{2069}»، فتُركت.".to_string()
            )]
        );
        // It is the same file as without that page.
        let sound = [pages[0].clone(), pages[2].clone()];
        let sound = Paper::viewed(&sound, 0, "Plan").unwrap();
        let other = sound.build(&setup, &Cancel::default()).unwrap();
        assert!(job.pdf == other.pdf);
        // The sheets keep their numbers.
        setup.pages = "2-3".into();
        let job = paper.build(&setup, &Cancel::default()).unwrap();
        assert_eq!(job.sheets.len(), 1);
    }

    #[test]
    fn what_a_viewed_page_leaves_out_is_told() {
        use_fonts().unwrap();
        let line = |en: &str, ar: &str| [en.to_string(), ar.to_string()];
        let lines = || {
            let first = line(
                "Not shown: EMF pictures (2)",
                "لا يظهر هنا: صور بصيغة EMF (2)",
            );
            vec![
                first,
                line("", ""),
                line("Not shown: ink", "لا يظهر هنا: حبر"),
            ]
        };
        let pages = [nested("First", 1), nested("Second", 1), nested("Third", 1)];
        let notes = |current, what, sheets: &str| {
            let paper = Paper::viewed(&pages, current, "Plan").unwrap();
            let paper = paper.leaving_out(lines());
            let mut setup = paper.config(false).setup;
            setup.options.insert("what", what);
            setup.pages = sheets.into();
            paper.build(&setup, &Cancel::default()).unwrap().notes
        };
        let first = "Page “\u{2068}First\u{2069}”. Not shown: EMF pictures (2).";
        let third = "Page “\u{2068}Third\u{2069}”. Not shown: ink.";
        let english = |notes: Vec<(String, String)>| -> Vec<String> {
            assert!(notes.iter().all(|n| n.1.contains("لا يظهر هنا")));
            notes.into_iter().map(|n| n.0).collect()
        };
        assert_eq!(english(notes(0, 0, "")), [first]);
        assert!(notes(1, 0, "").is_empty());
        assert_eq!(english(notes(1, 1, "")), [first, third]);
        // Only of what is printed.
        assert_eq!(english(notes(0, 1, "2-3")), [third]);
    }

    #[test]
    fn patterns_that_became_one_color_are_told() {
        use_fonts().unwrap();
        // A0 in bricks, so many times over each other.
        let page = |name: &str, count| {
            let (w, h) = (3311., 4681.);
            let mut page = Page::new(name, w, h);
            let mut shape = rosoom_core::preset("rect", Box2::new(0., 0., w, h), &[])
                .unwrap()
                .remove(0);
            shape.fill = Some(rosoom_core::Fill::Hatch {
                foreground: [200, 0, 0, 255],
                background: [255; 4],
                tile: [0x55, 0xEE, 0x55, 0xBB, 0x55, 0xEE, 0x55, 0xBB],
            });
            page.items = vec![Item::Shape(shape); count];
            Arc::new(page)
        };
        let build = |pages: &[Arc<Page>]| {
            let paper = Paper::viewed(pages, 0, "Plan").unwrap();
            let mut setup = paper.config(false).setup;
            setup.options.insert("what", usize::from(pages.len() > 1));
            paper.build(&setup, &Cancel::default()).unwrap()
        };
        let one = build(&[page("One", 1)]);
        assert!(one.notes.is_empty() && !one.partial);
        // A dashed line is short in the file.
        assert!(one.pdf.len() < 1 << 20, "{} bytes", one.pdf.len());
        let two = build(&[page("Two", 2)]);
        let told = |en: &str, ar: &str| [(en.to_string(), ar.to_string())];
        assert_eq!(
            two.notes,
            told(
                "There are too many patterns. Some of them are printed as one color.",
                "النقوش كثيرة جدًا، فيُطبع بعضها بلون واحد."
            )
        );
        let both = build(&[page("One", 1), page("Two", 2)]);
        assert_eq!(
            both.notes,
            told(
                "Page “\u{2068}Two\u{2069}” has too many patterns. Some of them are printed as one color.",
                "النقوش كثيرة جدًا في الصفحة «\u{2068}Two\u{2069}»، فيُطبع بعضها بلون واحد."
            )
        );
    }

    /// Letters that no font has, and text without a size, are told.
    #[test]
    fn text_that_cannot_be_drawn_is_told() {
        use_fonts().unwrap();
        let partial = |text: &str, size| {
            let mut page = Page::new("Text", 400., 200.);
            page.items.push(Item::Text(rosoom_core::TextBox {
                bounds: Box2::new(20., 20., 300., 80.),
                text: text.into(),
                size,
                ..Default::default()
            }));
            let paper = Paper::viewed(&[Arc::new(page)], 0, "Text").unwrap();
            let setup = paper.config(false).setup;
            paper.build(&setup, &Cancel::default()).unwrap().partial
        };
        assert!(!partial("Words كلمات 123", 16.));
        assert!(!partial("", 0.));
        assert!(partial("Words", 0.));
        // Letters of Garay, which are too new for the fonts here.
        assert!(partial("\u{10d4a}\u{10d4b}", 16.));
    }
}
