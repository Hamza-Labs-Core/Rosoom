// SPDX-License-Identifier: MPL-2.0
//! Shapes and icons that are dragged onto the drawing from the panes beside it.
//! They land as if they were moved there: with the grid, the guides and the
//! lanes.
use super::cloud_window::{SharedCatalog, Sign};
use super::*;

/// What is dragged. The lists that it comes from can change meanwhile.
enum Item {
    Preset(i32),
    Shape(String),
    Cloud(Sign),
}

/// How far from its place the shape seems to be when the drag begins. No place
/// of the pointer is then the start, where nothing would hold the shape.
const AWAY: f32 = 4096.;

pub(super) struct Carried {
    item: Item,
    /// A copy of the drawing with the shape in its middle, and with the shape
    /// selected. The drawing itself stays as it is until the shape lands.
    pub(super) session: DiagramSession,
    pub(super) cursor: Cursor,
    pub(super) middle: Point,
    /// All that can be seen of the shape there.
    pub(super) seen: Box2,
    /// Its picture over the drawing, once it has been needed.
    pub(super) stand_in: Option<stand_in::StandIn>,
    catalog: SharedCatalog,
    /// Where its middle lands. None while it is not over the drawing.
    pub(super) at: Option<Point>,
}

/// A shape that has just landed, and the drawing then. What is typed next is
/// its label.
pub(super) type Landed = (u64, u64);

impl Editor {
    /// Make what is dragged, without a change to the drawing.
    pub(super) fn lift(
        &mut self,
        ui: &EditorWindow,
        what: &DragItem,
        catalog: &SharedCatalog,
    ) -> Result<()> {
        self.carried = None;
        // As with a press on the drawing, a label on its shape is done.
        self.cursor.writing = None;
        let item = match what.from {
            DragFrom::Preset => Item::Preset(what.index),
            DragFrom::Shape => Item::Shape(what.key.to_string()),
            DragFrom::Cloud => Item::Cloud(catalog.lock().unwrap().sign(what.index)?),
        };
        let page = self.active();
        let middle = (page.width / 2., page.height / 2.);
        // The copy needs no history, which can be long.
        let copy = self.session.without_history();
        let session = std::mem::replace(&mut self.session, copy);
        let cursor = self.cursor.clone();
        // The drag image needs a vertex. Use the library arrow for the
        // temporary copy only. Dropping it creates an editable connector.
        let preview = match &item {
            Item::Shape(key)
                if matches!(key.as_str(), "c4Relation" | "dfdFlow")
                    || self.is_1d_stencil_shape(key) =>
            {
                &Item::Shape("singleArrow".into())
            }
            other => other,
        };
        let made = self.add(ui, preview, middle, catalog).and_then(|()| {
            let seen = self.active().visible_selection_bounds(&self.cursor.nodes);
            let seen = seen.context("nothing to drag")?;
            let page = self.session.shown_page(self.page);
            let nodes = &self.cursor.nodes;
            Ok((
                seen,
                stand_in::drag_image(ui, &page, nodes, seen, Vec::new())?,
            ))
        });
        let session = std::mem::replace(&mut self.session, session);
        let cursor = std::mem::replace(&mut self.cursor, cursor);
        let (seen, art) = made?;
        ui.set_carry_art(art);
        self.carried = Some(Carried {
            item,
            session,
            cursor,
            middle,
            seen,
            stand_in: None,
            catalog: catalog.clone(),
            at: None,
        });
        ui.set_carrying(true);
        Ok(())
    }

    /// Put a new shape with its middle here, and select it.
    fn add(
        &mut self,
        ui: &EditorWindow,
        item: &Item,
        at: Point,
        catalog: &SharedCatalog,
    ) -> Result<()> {
        let layer = ui.get_layer() as usize;
        match item {
            Item::Preset(index) => self.place_at(*index, ui.get_rtl(), layer, Some(at)),
            Item::Shape(key) => self.add_shape(ui, key, Some(at)),
            Item::Cloud(sign) => {
                let mut catalog = catalog.lock().unwrap();
                let id = catalog.add(&mut self.session, self.page, layer, *sign, at)?;
                self.select_new(id);
                Ok(())
            }
        }
    }

    /// Show where the shape lands with the pointer here. Gives its middle.
    pub(super) fn aim(&mut self, ui: &EditorWindow, p: Point) -> Option<Point> {
        let mut c = self.carried.take()?;
        std::mem::swap(&mut self.session, &mut c.session);
        std::mem::swap(&mut self.cursor, &mut c.cursor);
        let drag = Drag {
            origin: (c.middle.0 - AWAY, c.middle.1 - AWAY),
            bounds: Box2::new(c.seen.x - AWAY, c.seen.y - AWAY, c.seen.w, c.seen.h),
            angle: 0.,
            handle: (0., 0.),
            even: false,
        };
        let b = self.guided(ui, drag, p);
        let by = (b.x - c.seen.x, b.y - c.seen.y);
        self.show_landing(ui, by);
        std::mem::swap(&mut self.session, &mut c.session);
        std::mem::swap(&mut self.cursor, &mut c.cursor);
        ui.set_drag_box(box_view(b, 0.));
        let middle = (c.middle.0 + by.0, c.middle.1 + by.1);
        c.at = Some(middle);
        self.carried = Some(c);
        if !self.live.keeps_up() {
            self.show_carried(ui);
        }
        self.follow_soon(ui);
        Some(middle)
    }

    /// Where the middle of what is dragged from a pane lands.
    pub(super) fn landing_place(&self) -> Option<Point> {
        self.carried.as_ref()?.at
    }

    /// Let it land here, on a copy of the drawing.
    pub(super) fn land(&mut self, ui: &EditorWindow, at: Point) -> Result<()> {
        let c = self.carried.take().context("nothing is dragged")?;
        let done = self.add(ui, &c.item, at, &c.catalog);
        self.carried = Some(c);
        done
    }

    /// It is not over the drawing any more.
    fn carry_away(&mut self, ui: &EditorWindow) {
        if let Some(c) = &mut self.carried {
            c.at = None;
        }
        clear_drag(ui);
        self.end_live(ui);
    }

    /// Let the shape land.
    pub(super) fn put_down(
        &mut self,
        ui: &EditorWindow,
        p: Point,
        catalog: &SharedCatalog,
    ) -> Result<()> {
        let at = self.aim(ui, p).context("nothing is dragged")?;
        let c = self.carried.take().context("nothing is dragged")?;
        self.add(ui, &c.item, at, catalog)?;
        self.landed = self
            .cursor
            .nodes
            .first()
            .map(|id| (*id, self.session.revision()));
        match &c.item {
            Item::Preset(_) => {}
            Item::Shape(key) => ui.invoke_remember_shape(key.into()),
            Item::Cloud(sign) => catalog.lock().unwrap().used(*sign),
        }
        Ok(())
    }

    /// The first letter for a shape that has just landed. False when nothing has,
    /// or when something else was done since.
    fn name_new(&mut self, ui: &EditorWindow, first: &str) -> Result<bool> {
        let Some((id, revision)) = self.landed.take() else {
            return Ok(false);
        };
        let special = |c: char| c.is_control() || ('\u{E000}'..='\u{F8FF}').contains(&c);
        if self.cursor.nodes != [id] || self.session.revision() != revision {
            return Ok(false);
        }
        if first.contains(special) {
            // Shift alone is a key too.
            self.landed = Some((id, revision));
            return Ok(false);
        }
        if first.trim().is_empty() {
            return Ok(false);
        }
        self.write_first(ui, first)
    }
}

pub(super) fn wire(ui: &EditorWindow, state: &Rc<RefCell<Editor>>, installing: &Arc<AtomicBool>) {
    let (weak, s) = (ui.as_weak(), state.clone());
    ui.on_carry(move |x, y, over| {
        let Some(w) = weak.upgrade() else { return };
        if over {
            s.borrow_mut().aim(&w, (x, y));
        } else {
            s.borrow_mut().carry_away(&w);
        }
    });
    let (weak, s) = (ui.as_weak(), state.clone());
    ui.on_let_go(move || {
        let Some(w) = weak.upgrade() else { return };
        // Another document may be opening, which leaves nothing of this one.
        if let Ok(mut s) = s.try_borrow_mut() {
            s.carried = None;
            s.end_live(&w);
        }
        w.set_carrying(false);
        w.set_carry_art(Default::default());
        clear_drag(&w);
    });
    let s = state.clone();
    ui.on_key_heard(move |key, held| {
        let modifier = |c: char| ('\u{10}'..='\u{18}').contains(&c);
        let special = |c: char| c.is_control() || ('\u{E000}'..='\u{F8FF}').contains(&c);
        if (held || key.contains(special))
            && !key.contains(modifier)
            && let Ok(mut s) = s.try_borrow_mut()
        {
            s.landed = None;
        }
    });
    let s = state.clone();
    ui.on_forget_landed(move || {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.landed = None;
        }
    });
    let (weak, s, busy) = (ui.as_weak(), state.clone(), installing.clone());
    ui.on_name_new(move |first| {
        let Some(w) = weak.upgrade().filter(|w| !is_frozen(&busy, w)) else {
            return false;
        };
        let s = &mut *s.borrow_mut();
        s.name_new(&w, &first).unwrap_or(false)
    });
}
