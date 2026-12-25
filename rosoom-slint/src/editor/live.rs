// SPDX-License-Identifier: MPL-2.0
//! The drawing as it will be after letting go, shown while something is
//! dragged. The edit is made on a copy by the code that makes it on release,
//! and drawn by the code that draws the page at rest. Only what changes is
//! drawn again.
use super::*;
use rosoom_render::{LocalText, Parts, changed_places};
use std::time::{Duration, Instant};

/// The page is drawn again in squares of this many pixels.
const CELL: i32 = 256;
/// The widest strip of squares that is drawn at once.
const STRIP: i32 = 8192;
/// A slow drawing is not drawn all the time, but at least this often.
const PATIENCE: Duration = Duration::from_millis(250);

/// The stage while something is dragged.
struct Stage {
    /// The squares of the page at rest. They share its pictures.
    rest: Vec<LiveTile>,
    shown: Rc<VecModel<LiveTile>>,
    /// The squares that now differ from the page at rest.
    changed: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Live {
    stage: Option<Stage>,
    /// A frame has been asked for.
    soon: bool,
    /// Leave the window some time before the next frame.
    next: Option<Instant>,
}

impl Live {
    pub(super) fn is_on(&self) -> bool {
        self.stage.is_some()
    }
}

impl Stage {
    fn new(tiles: &ModelRc<RasterTile>) -> Self {
        let mut rest = Vec::new();
        for tile in tiles.iter() {
            let size = tile.art.size();
            let (w, h) = (size.width as i32, size.height as i32);
            for y in (0..h).step_by(CELL as usize) {
                for x in (0..w).step_by(CELL as usize) {
                    rest.push(LiveTile {
                        left: tile.left + x,
                        top: tile.top + y,
                        w: CELL.min(w - x),
                        h: CELL.min(h - y),
                        clip_x: x,
                        clip_y: y,
                        art: tile.art.clone(),
                    });
                }
            }
        }
        Self {
            shown: Rc::new(VecModel::from(rest.clone())),
            rest,
            changed: Vec::new(),
        }
    }

    /// The squares that meet these places of the page.
    fn under(&self, places: &[Box2], scale: f32) -> Vec<usize> {
        // A pixel more, for lines that are moved to whole pixels.
        let places: Vec<_> = places
            .iter()
            .map(|b| {
                let low = |v: f32| (v * scale - 2.).floor() as i32;
                let high = |v: f32| (v * scale + 2.).ceil() as i32;
                [low(b.x), low(b.y), high(b.x + b.w), high(b.y + b.h)]
            })
            .collect();
        let meets = |t: &LiveTile| {
            places.iter().any(|[l, top, r, b]| {
                t.left < *r && t.left + t.w > *l && t.top < *b && t.top + t.h > *top
            })
        };
        let cells = self.rest.iter().enumerate();
        cells.filter(|(_, t)| meets(t)).map(|(i, _)| i).collect()
    }

    /// Show the page with these places changed.
    fn show(&mut self, page: &rosoom_core::Page, places: &[Box2], scale: f32) -> Result<()> {
        let changed = self.under(places, scale);
        let parts = Parts::of(page);
        let mut drawn = Vec::with_capacity(changed.len());
        let mut left = &changed[..];
        while let [first, ..] = *left {
            let start = &self.rest[first];
            // Squares beside each other are drawn in one go.
            let mut width = 0;
            let count = left
                .iter()
                .take_while(|i| {
                    let t = &self.rest[**i];
                    let fits = t.top == start.top
                        && t.h == start.h
                        && t.left == start.left + width
                        && width + t.w <= STRIP;
                    width += if fits { t.w } else { 0 };
                    fits
                })
                .count();
            let (strip, after) = left.split_at(count);
            left = after;
            let place = (start.left, start.top, width as u32, start.h as u32);
            let pixels = parts.draw(place, scale, &LocalText)?;
            let stride = 4 * width as usize;
            for i in strip {
                let t = &self.rest[*i];
                let mut art = SharedPixelBuffer::<slint::Rgba8Pixel>::new(t.w as u32, t.h as u32);
                let (from, row) = (4 * (t.left - start.left) as usize, 4 * t.w as usize);
                let lines = pixels.data().chunks_exact(stride);
                for (to, line) in art.make_mut_bytes().chunks_exact_mut(row).zip(lines) {
                    to.copy_from_slice(&line[from..from + row]);
                }
                drawn.push(LiveTile {
                    clip_x: 0,
                    clip_y: 0,
                    art: Image::from_rgba8_premultiplied(art),
                    ..t.clone()
                });
            }
        }
        for i in self.changed.iter().filter(|i| !changed.contains(i)) {
            self.shown.set_row_data(*i, self.rest[*i].clone());
        }
        for (i, tile) in changed.iter().zip(drawn) {
            self.shown.set_row_data(*i, tile);
        }
        self.changed = changed;
        Ok(())
    }
}

/// A page as the stage shows it.
pub(super) fn lowered(
    session: &DiagramSession,
    page: usize,
    key: &PaintKey,
    lower: impl FnOnce(&DiagramPage) -> Result<rosoom_core::Page>,
) -> Result<rosoom_core::Page> {
    let shown = session.shown_page_with(page, key.4);
    let Some(look) = key.2 else {
        return lower(&shown);
    };
    let mut page = lower(&dark_page(&shown, look))?;
    dark::readable(&mut page, look);
    Ok(page)
}

impl Editor {
    /// Is something dragged that takes connectors with it?
    fn drags_lines(&self) -> bool {
        let c = &self.cursor;
        if self.view.is_some() || c.held.is_some() {
            return false;
        }
        self.link_shows()
            || c.bend.is_some_and(|bend| bend.moved)
            || self.drags_shapes() && self.active().has_followers(&c.nodes)
    }

    fn drags_shapes(&self) -> bool {
        let moved = |d: Drag| self.at.is_some_and(|p| p != d.origin);
        !self.cursor.duplicate && self.cursor.drag.is_some_and(moved)
    }

    /// Ask for a new frame. Many pointer events may ask for the same one, and
    /// the last of them always gets it.
    pub(super) fn follow_soon(&mut self, ui: &EditorWindow) {
        if self.live.soon || !self.drags_lines() {
            return;
        }
        self.live.soon = true;
        let now = Instant::now();
        let wait = self.live.next.map(|at| at.saturating_duration_since(now));
        let weak = ui.as_weak();
        slint::Timer::single_shot(wait.unwrap_or_default(), move || {
            if let Some(ui) = weak.upgrade() {
                ui.invoke_follow_ready();
            }
        });
    }

    /// Show the page at rest again. True when it was not shown.
    pub(super) fn end_live(&mut self, ui: &EditorWindow) -> bool {
        let was_on = self.live.stage.take().is_some();
        if was_on {
            ui.set_live_tiles(Default::default());
        }
        was_on
    }

    /// Show the drawing as it will be when the pointer lets go here.
    pub(super) fn follow_now(&mut self, ui: &EditorWindow) {
        self.live.soon = false;
        if !self.drags_lines() {
            self.end_live(ui);
            return;
        }
        let begun = Instant::now();
        let was_on = self.live.is_on();
        let shown = self.live_frame(ui);
        let shapes = self.drags_shapes();
        match shown {
            Ok(routes) if shapes => {
                // The shapes are in the drawing now.
                ui.set_drag_art(Default::default());
                Self::show_routes(ui, &routes);
                ui.set_route_line(Default::default());
                self.shown = None;
            }
            Ok(_) => {}
            Err(error) => {
                tracing::debug!(%error, "the drag is shown by marks only");
                self.end_live(ui);
                if let Some(d) = self.cursor.drag.filter(|_| shapes)
                    && let Some(p) = self.at
                {
                    if was_on && d.handle == (0., 0.) {
                        ui.set_drag_art(self.drag_image(ui, d.bounds).unwrap_or_default());
                    }
                    // The place where the pointer rests is never left out.
                    self.next_follow = None;
                    let b = self.guided(ui, d, p);
                    self.follow(ui, &d, b);
                }
            }
        }
        if !shapes {
            self.show_marks(ui);
        }
        self.live.next = Some(Instant::now() + begun.elapsed().min(PATIENCE));
    }

    /// Draw what changes, and return the connectors that do.
    fn live_frame(&mut self, ui: &EditorWindow) -> Result<Vec<rosoom_core::edit::Route>> {
        let rest = self.rendered.clone().context("nothing drawn yet")?;
        ensure!(
            !ui.get_zoom_preview()
                && rest.scale == ui.get_raster_scale()
                && rest.key == self.paint_key(ui, self.page),
            "the page itself is being drawn"
        );
        let after = self.tried(ui)?;
        let page = lowered(&after, self.page, &rest.key, DiagramPage::lower)?;
        let places = changed_places(&rest.page, &page).context("the page changes as a whole")?;
        let mut stage = match self.live.stage.take() {
            Some(stage) => stage,
            None => Stage::new(&ui.get_tiles()),
        };
        let shown = stage.show(&page, &places, rest.scale);
        if ui.get_live_tiles().row_count() == 0 {
            ui.set_live_tiles(ModelRc::from(stage.shown.clone()));
        }
        self.live.stage = Some(stage);
        shown?;
        Ok(if self.drags_shapes() {
            self.active().changed_routes(&after.pages()[self.page])
        } else {
            Vec::new()
        })
    }

    /// The document after letting go here. Nothing is changed by it.
    fn tried(&mut self, ui: &EditorWindow) -> Result<DiagramSession> {
        let copy = self.session.trial_copy(self.page);
        let session = std::mem::replace(&mut self.session, copy);
        let cursor = self.cursor.clone();
        // They are of a revision that the copy may come to as well.
        let lines = self.lines.take();
        let done = self.let_go(ui);
        self.lines = lines;
        self.cursor = cursor;
        let after = std::mem::replace(&mut self.session, session);
        done.map(|()| after)
    }

    fn let_go(&mut self, ui: &EditorWindow) -> Result<()> {
        if self.settle_link(ui)? {
            return Ok(());
        }
        let p = self.at.context("the pointer is away")?;
        self.pointer(ui, Gesture::Up, p, self.shift)
    }
}
