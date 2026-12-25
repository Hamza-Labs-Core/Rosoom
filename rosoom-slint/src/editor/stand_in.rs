// SPDX-License-Identifier: MPL-2.0
//! A picture of what is dragged, alone. It follows the pointer while the
//! drawing itself cannot: in the pause after a slow frame, and while the page
//! is being painted for another zoom.
use super::*;

/// So many letters are looked at to see whether they lie on something else now.
const LOOKED_AT: usize = 64;

/// The picture, and what its letters are for: the topmost thing with a colour
/// under each of the first shapes with a label. It is made once per drag, and
/// again only when that changes. Off the dark page it never does.
#[derive(Clone)]
pub(super) struct StandIn {
    ground: Vec<Option<u64>>,
    art: Image,
}

impl StandIn {
    /// Of these `nodes` of a page, which have the place `b` there. They are
    /// shown further on `by` so much, over the shapes of `around`. When a copy
    /// is dragged they are among those too.
    fn over(
        ui: &EditorWindow,
        (session, page, nodes): (&DiagramSession, usize, &[u64]),
        b: Box2,
        by: Point,
        around: &DiagramPage,
        copy: bool,
        known: Option<Self>,
    ) -> Self {
        let source = &session.pages()[page];
        let mut under: Vec<&DiagramNode> = Vec::new();
        let mut ground = Vec::new();
        if dark_look(ui).is_some() && source.background_color().is_none() {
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
                let (x, y) = (x + by.0, y + by.1);
                let seen = |n: &DiagramNode| {
                    n.is_artwork() && n.bounds.contains(x, y)
                        || n.fill_at(x, y).is_some_and(|c| c[3] > 0)
                };
                under.iter().rev().find(|n| seen(n)).map(|n| n.id)
            }));
        }
        if let Some(known) = known.filter(|k| k.ground == ground) {
            return known;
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
        Self {
            ground,
            art: art.unwrap_or_default(),
        }
    }
}

/// Draw these shapes of a page, which have the place `b` there. On the dark page
/// their letters are for lying on the shapes `under` them.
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

impl Editor {
    /// Show the picture of the dragged shapes, which are at `b` now.
    pub(super) fn show_stand_in(&mut self, ui: &EditorWindow, drag: &Drag, b: Box2) {
        if drag.handle != (0., 0.) {
            // The outline shows the new size.
            return;
        }
        let known = self.cursor.stand_in.take();
        let made = StandIn::over(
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
    }

    /// The same for what is dragged from a pane, with its middle at its landing
    /// place. Nothing without one.
    pub(super) fn show_carried(&mut self, ui: &EditorWindow) {
        let Some(mut c) = self.carried.take() else {
            return;
        };
        if let Some(at) = c.at {
            let made = StandIn::over(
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
        }
        self.carried = Some(c);
    }
}
