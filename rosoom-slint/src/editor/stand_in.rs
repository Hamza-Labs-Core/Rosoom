// SPDX-License-Identifier: MPL-2.0
//! A picture of what is dragged, alone. It follows the pointer while the
//! drawing itself cannot: in the pause after a slow frame, and while the page
//! is being painted for another zoom.
use super::*;
use std::time::{Duration, Instant};

/// So many letters are looked at to see whether they lie on something else now.
const LOOKED_AT: usize = 64;

/// The picture, and what its letters are for: the topmost thing with a colour
/// under each of the first shapes with a label. It is made once per drag, and
/// again only when that changes, or the look of the page. Where nothing is dark
/// the letters are the same everywhere.
#[derive(Clone)]
pub(super) struct StandIn {
    look: Option<Dark>,
    /// Its letters are the same wherever it goes.
    fixed: bool,
    /// How far on it was when the ground was last looked at.
    by: Point,
    ground: Vec<Option<u64>>,
    art: Image,
    /// Until then it stays as it is, wherever it goes.
    next: Instant,
    /// How often the ground was looked at, and the picture made.
    #[cfg(test)]
    count: (usize, usize),
}

/// When to look again after work that has begun then: most of the time is left
/// to the window.
fn after(begun: Instant) -> Instant {
    let now = Instant::now();
    now + (now - begun) * 3
}

/// Is there something with a colour at this place in it? One that is turned
/// counts in the upright box around it as it is seen, since that is what the
/// letters of a dark page go by.
fn is_ground(n: &DiagramNode, (x, y): Point) -> bool {
    if n.is_artwork() {
        return n.seen_bounds().contains(x, y);
    }
    if n.rotation_deg.abs() > 0.01 {
        return n.seen_bounds().contains(x, y) && n.fills().any(|(_, c)| c[3] > 0);
    }
    n.fill_at(x, y).is_some_and(|c| c[3] > 0)
}

#[cfg(test)]
impl StandIn {
    /// Do not look for a long time, or as soon as it is asked for.
    pub(super) fn wait(&mut self, long: bool) {
        let now = Instant::now();
        self.next = if long {
            now + Duration::from_secs(600)
        } else {
            now
        };
    }
    pub(super) fn count(&self) -> (usize, usize) {
        self.count
    }
}

impl StandIn {
    /// Of these `nodes` of a page, which have the place `b` there. They are
    /// shown further on `by` so much, over the shapes of `around`. When a copy
    /// is dragged they are among those too. Also gives how long to wait before
    /// the letters can be right here, if they may not be now.
    fn over(
        ui: &EditorWindow,
        (session, page, nodes): (&DiagramSession, usize, &[u64]),
        b: Box2,
        by: Point,
        around: &DiagramPage,
        copy: bool,
        known: Option<Self>,
    ) -> (Self, Option<Duration>) {
        let begun = Instant::now();
        let source = &session.pages()[page];
        let look = dark_look(ui).filter(|_| source.background_color().is_none());
        let mut known = known.filter(|k| k.look == look);
        if let Some(known) = known.take_if(|k| k.fixed || k.by == by) {
            return (known, None);
        }
        if let Some(known) = known.take_if(|k| k.next > begun) {
            let wait = known.next - begun;
            return (known, Some(wait));
        }
        #[cfg(test)]
        let count = known.as_ref().map_or((0, 0), |k| k.count);
        let mut under: Vec<&DiagramNode> = Vec::new();
        let mut ground = Vec::new();
        // Letters without a colour go by what is under them on any page.
        let fixed = look.is_none() && !(source.plain_ink_varies() || around.plain_ink_varies());
        if !fixed {
            let mut moving = source.below(nodes.to_vec());
            moving.extend(nodes);
            let (left, top) = (b.x + by.0, b.y + by.1);
            under.extend(around.nodes.iter().filter(|n| {
                let o = n.seen_bounds();
                o.x <= left + b.w
                    && o.x + o.w >= left
                    && o.y <= top + b.h
                    && o.y + o.h >= top
                    && (copy || !moving.contains(&n.id))
                    && !around.is_hidden(n)
            }));
            let labels = source
                .nodes
                .iter()
                .filter(|n| moving.contains(&n.id) && !n.label.is_empty());
            ground.extend(labels.take(LOOKED_AT).map(|n| {
                let (x, y) = n.bounds.center();
                let place = (x + by.0, y + by.1);
                let mut top = under.iter().rev();
                top.find(|n| is_ground(n, place)).map(|n| n.id)
            }));
        }
        if let Some(mut known) = known.filter(|k| k.ground == ground) {
            known.by = by;
            known.next = after(begun);
            #[cfg(test)]
            {
                known.count.0 += 1;
            }
            return (known, None);
        }
        let under = under.into_iter().cloned().map(|mut n| {
            n.bounds.x -= by.0;
            n.bounds.y -= by.1;
            // What it is in may not be here.
            n.group_id = None;
            n
        });
        let whole = session.shown_page(page);
        let art = drag_image(ui, &whole, nodes, b, under.collect());
        tracing::debug!(
            shapes = nodes.len(),
            under = ground.len(),
            fixed,
            "made the picture of what is dragged"
        );
        let made = Self {
            look,
            fixed,
            by,
            ground,
            art: art.unwrap_or_default(),
            next: after(begun),
            #[cfg(test)]
            count: (count.0 + 1, count.1 + 1),
        };
        (made, None)
    }
}

/// Draw these shapes of a page, which have the place `b` there. Their letters
/// are for lying on the shapes `under` them.
pub(super) fn drag_image(
    ui: &EditorWindow,
    whole: &DiagramPage,
    nodes: &[u64],
    b: Box2,
    under: Vec<DiagramNode>,
) -> Result<Image> {
    let mut part = whole.fragment(nodes, None)?;
    let dark = dark_look(ui).filter(|_| part.background_color().is_none());
    let mut page = if let Some(look) = dark {
        let count = under.len();
        part.nodes.splice(0..0, under);
        let mut part = dark_page(&part, look);
        let own = part.nodes.split_off(count);
        let under = std::mem::replace(&mut part.nodes, own);
        let mut page = part.lower()?;
        part.nodes = under;
        part.edges.clear();
        let around = part.lower().ok();
        dark::readable_on(&mut page, around, look);
        page
    } else {
        if !under.is_empty() {
            wear_looks_on(&mut part, under);
        }
        part.lower()?
    };
    // Only the shapes, not the page of the file.
    page.background = None;
    // As sharp as the screen, up to 4096 pixels and what one drawing may have.
    let (w, h) = (b.w + 8., b.h + 8.);
    let scale = ui
        .get_raster_scale()
        .min(4096. / w.max(h))
        .min((8_000_000. / (w * h)).sqrt());
    let width = (w * scale).ceil() as u32;
    let height = (h * scale).ceil() as u32;
    let frame = rosoom_render::render_surface(
        &page,
        width,
        height,
        rosoom_core::Transform::from_row(
            scale,
            0.,
            0.,
            scale,
            (4. - b.x) * scale,
            (4. - b.y) * scale,
        ),
        &rosoom_render::LocalText,
        &|| false,
        true,
    )?;
    Ok(Image::from_rgba8_premultiplied(
        SharedPixelBuffer::clone_from_slice(frame.pixmap.data(), width, height),
    ))
}

/// Give letters without a colour the look they have over these shapes, which are
/// not in the picture themselves.
fn wear_looks_on(part: &mut DiagramPage, mut under: Vec<DiagramNode>) {
    // A copy lies over the shape it is of, which has the same number.
    for (i, n) in under.iter_mut().enumerate() {
        n.id = u64::MAX - i as u64;
    }
    let mut both = part.clone();
    both.nodes.splice(0..0, under);
    part.wear_plain_looks(&both.plain_looks());
}

impl Editor {
    /// Show the picture of the dragged shapes, which are at `b` now.
    pub(super) fn show_stand_in(&mut self, ui: &EditorWindow, drag: &Drag, b: Box2) {
        if drag.handle != (0., 0.) {
            // The outline shows the new size.
            return;
        }
        let known = self.cursor.stand_in.take();
        let (made, wait) = StandIn::over(
            ui,
            (&self.session, self.page, &self.cursor.nodes),
            drag.bounds,
            (b.x - drag.bounds.x, b.y - drag.bounds.y),
            self.active(),
            self.cursor.duplicate,
            known,
        );
        ui.set_drag_art(made.art.clone());
        self.cursor.stand_in = Some(made);
        self.look_later(ui, wait);
    }

    /// The same for what is dragged from a pane, with its middle at its landing
    /// place. Nothing without one.
    pub(super) fn show_carried(&mut self, ui: &EditorWindow) {
        let Some(mut c) = self.carried.take() else {
            return;
        };
        let mut wait = None;
        if let Some(at) = c.at {
            let (made, later) = StandIn::over(
                ui,
                (&c.session, self.page, &c.cursor.nodes),
                c.seen,
                (at.0 - c.middle.0, at.1 - c.middle.1),
                self.active(),
                false,
                c.stand_in.take(),
            );
            ui.set_drag_art(made.art.clone());
            c.stand_in = Some(made);
            wait = later;
        }
        self.carried = Some(c);
        self.look_later(ui, wait);
    }

    /// Look at the letters once more when they may change again, also when the
    /// pointer rests by then.
    fn look_later(&mut self, ui: &EditorWindow, wait: Option<Duration>) {
        let Some(wait) = wait.filter(|_| !self.live.looks_soon) else {
            return;
        };
        self.live.looks_soon = true;
        let weak = ui.as_weak();
        slint::Timer::single_shot(wait, move || {
            if let Some(ui) = weak.upgrade() {
                ui.invoke_letters_ready();
            }
        });
    }

    /// Give the picture the letters for where it is now. Nothing without one.
    pub(super) fn look_again(&mut self, ui: &EditorWindow) {
        self.live.looks_soon = false;
        if ui.get_drag_art().size().width == 0 {
            return;
        }
        if self.landing_place().is_some() {
            self.show_carried(ui);
        } else if let Some((drag, p)) = self.cursor.drag.zip(self.at) {
            let b = self.guided(ui, drag, p);
            self.show_stand_in(ui, &drag, b);
        }
    }
}

pub(super) fn wire(ui: &EditorWindow, state: &Rc<RefCell<Editor>>) {
    let (weak, state) = (ui.as_weak(), state.clone());
    ui.on_letters_ready(move || {
        if let Some(w) = weak.upgrade()
            && let Ok(mut s) = state.try_borrow_mut()
        {
            s.look_again(&w);
        }
    });
}
