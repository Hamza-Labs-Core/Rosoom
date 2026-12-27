// SPDX-License-Identifier: MPL-2.0
//! The labels of a connector by hand: picking, dragging along and off the line,
//! and writing them right on the drawing.
use super::connect::{CLICK, LINE, distance};
use super::*;
use rosoom_core::edit::{LabelSpot, Place};

/// How near a label settles on the line and on its middle, in screen pixels.
const SETTLE: f32 = 8.;

/// A label held by the pointer.
#[derive(Clone, Copy)]
pub(super) struct Held {
    edge: u64,
    label: Option<u64>,
    /// From the pointer to the place of the label.
    grab: Point,
    pressed: Point,
    pub(super) moved: bool,
    /// Shift was down: a click only adds the line to the selection.
    shift: bool,
}

/// A label being written on the drawing.
#[derive(Clone)]
pub(super) struct Typing {
    /// The connector, or the cell of a table.
    pub(super) edge: u64,
    pub(super) cell: bool,
    /// The label that is there already, or the place for a new one.
    pub(super) label: Option<Option<u64>>,
    place: Place,
    pub(super) at: Point,
    pub(super) text: String,
    /// The caret stands after the text. Otherwise all of it is selected.
    after: bool,
    shown: bool,
}

/// What a key does in a label with a list.
pub(super) fn list_key(
    text: slint::SharedString,
    anchor: i32,
    cursor: i32,
    key: slint::SharedString,
) -> ListEdit {
    use rosoom_core::label::{ListKey, list_key};
    use slint::platform::Key;
    let is = |k: Key| key == slint::SharedString::from(k);
    let key = if is(Key::Return) {
        ListKey::Enter
    } else if is(Key::Backspace) {
        ListKey::Backspace
    } else if is(Key::Delete) {
        ListKey::Delete
    } else {
        return ListEdit::default();
    };
    let selected = anchor.min(cursor).max(0) as usize..anchor.max(cursor).max(0) as usize;
    list_key(&text, selected, key).map_or_else(ListEdit::default, |(text, caret)| ListEdit {
        done: true,
        text: text.into(),
        caret: caret as i32,
    })
}

/// Where a word is deleted to in a row of a list: not beyond the mark before the
/// words of the row, and not beyond its end. None at these two, and on a Mac
/// where Slint stays between them.
pub(super) fn list_word(text: &str, at: usize, on: bool) -> Option<usize> {
    let (before, after) = (text.get(..at)?, text.get(at..)?);
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let end = at + after.find('\n').unwrap_or(after.len());
    let words = start + rosoom_core::label::mark(&text[start..end]).unwrap_or(0);
    let rest = if on { at..end } else { words.min(at)..at };
    if rest.is_empty() {
        return None;
    }
    let limit = if on { rest.end } else { rest.start };
    match maktab_kit::caret::word_beside(text, at, on) {
        Some(to) if on => Some(to.min(limit)),
        Some(to) => Some(to.max(limit)),
        None => (!text[rest].contains(char::is_alphanumeric)).then_some(limit),
    }
}

/// What writing a label anew can take away, for the note under it: 1 for a
/// table, 2 for a line, 4 for a picture, and their sum.
pub(super) fn holds(inside: rosoom_core::label::Inside) -> i32 {
    i32::from(inside.table) + 2 * i32::from(inside.rule) + 4 * i32::from(inside.picture)
}

impl Typing {
    pub(super) fn in_cell(n: &DiagramNode, first: Option<String>) -> Self {
        Self {
            edge: n.id,
            cell: true,
            label: None,
            place: Place::default(),
            at: n.bounds.center(),
            after: first.is_some(),
            text: first.unwrap_or_else(|| n.label.clone()),
            shown: false,
        }
    }
}

impl Editor {
    /// The selected label, as the label functions count them: none is the
    /// connector's own.
    pub(super) fn shown_label(&self) -> Option<u64> {
        self.cursor.label.flatten()
    }

    /// The drawn labels, if they are worked out for this page as it is.
    pub(super) fn spots(&self) -> &[LabelSpot] {
        let key = (self.session.revision(), self.page);
        match &self.lines {
            Some((k, _, spots)) if *k == key => spots,
            _ => &[],
        }
    }

    /// The label under the pointer. On top of a shape at the end of its own
    /// line, the shape is meant, unless that line is the selected one.
    pub(super) fn label_at(&mut self, p: Point, scale: f32) -> Option<(u64, Option<u64>)> {
        self.near_label(p, 2. / scale, false)
    }

    /// The same among the labels of the locked connectors, or of all others.
    pub(super) fn near_label(
        &mut self,
        p: Point,
        reach: f32,
        locked: bool,
    ) -> Option<(u64, Option<u64>)> {
        self.trace();
        let chosen = self.drawn_edge().map(|e| e.id).filter(|_| !locked);
        let page = self.active();
        let shape = self.session.hit_test_node(self.page, p.0, p.1);
        let floor = page.line_floor(p.0, p.1);
        let free = |spot: &&LabelSpot| {
            (floor == 0 && Some(spot.edge) == chosen)
                || page.edges.iter().any(|e| {
                    e.id == spot.edge
                        && e.layer >= floor
                        && e.locked == locked
                        && page.layers[e.layer].editable()
                        && (shape.is_none()
                            || ![e.from_node, e.to_node]
                                .iter()
                                .any(|t| t.is_some_and(|(id, _)| Some(id) == shape)))
                })
        };
        let under: Vec<_> = self
            .spots()
            .iter()
            .rev()
            .filter(|s| {
                let b = s.bounds;
                Box2::new(b.x - reach, b.y - reach, b.w + 2. * reach, b.h + 2. * reach)
                    .contains(p.0, p.1)
            })
            .filter(free)
            .collect();
        if page.layers.len() > 1 {
            // Label spots already follow the layer order of the resolved routes.
            return under.first().map(|s| (s.edge, s.label));
        }
        under
            .iter()
            .find(|s| Some(s.edge) == chosen)
            .or(under.first())
            .map(|s| (s.edge, s.label))
    }

    /// The point that a label is kept by. A label in the middle of the line
    /// may stand beside it, where there was room, and its letters may begin or
    /// end at its point.
    fn label_home(&self, edge: u64, label: Option<u64>) -> Option<Point> {
        let e = self.active().edges.iter().find(|e| e.id == edge)?;
        let place = e.label_place(label)?;
        if label.is_none() && place.is_middle() {
            let spots = self.active().label_spots();
            let drawn = spots.iter().find(|s| s.edge == edge && s.label.is_none());
            if let Some(spot) = drawn {
                let (x, y) = spot.bounds.center();
                let usual = self.active().label_spot(edge, None, place)?.bounds.center();
                let from = self.active().label_point(edge, place)?;
                return Some((x - usual.0 + from.0, y - usual.1 + from.1));
            }
        }
        self.active().label_point(edge, place)
    }

    /// A press on a label.
    pub(super) fn label_down(
        &mut self,
        (edge, label): (u64, Option<u64>),
        p: Point,
        shift: bool,
    ) -> bool {
        let Some(home) = self.label_home(edge, label) else {
            return false;
        };
        if !shift {
            self.choose([edge]);
            self.cursor.label = Some(label);
        }
        self.cursor.held = Some(Held {
            edge,
            label,
            grab: (home.0 - p.0, home.1 - p.1),
            pressed: p,
            moved: false,
            shift,
        });
        true
    }

    pub(super) fn label_drag(&mut self, ui: &EditorWindow, p: Point) -> bool {
        let far = CLICK / ui.get_scale().max(0.05);
        let Some(held) = &mut self.cursor.held else {
            return false;
        };
        held.moved |= distance(held.pressed, p) > far;
        if let Held {
            edge,
            label,
            moved: true,
            shift: true,
            ..
        } = *held
        {
            // It was no click after all.
            held.shift = false;
            let held = self.cursor.held;
            self.choose([edge]);
            self.cursor.label = Some(label);
            self.cursor.held = held;
        }
        self.show_marks(ui);
        true
    }

    /// Where the held label goes. With Shift it stays on the line.
    fn label_place(&self, held: &Held, p: Point, scale: f32, level: bool) -> Option<Place> {
        let to = (p.0 + held.grab.0, p.1 + held.grab.1);
        let place = self.active().place_at(held.edge, to, SETTLE / scale)?;
        Some(if level {
            Place {
                along: place.along,
                ..Place::default()
            }
        } else {
            place
        })
    }

    /// The box and the text of the label as it is dragged.
    pub(super) fn label_preview(&self, held: &Held, p: Point, scale: f32) -> Option<(Box2, &str)> {
        let place = self.label_place(held, p, scale, self.shift)?;
        let page = self.active();
        let edge = page.edges.iter().find(|e| e.id == held.edge)?;
        let spot = page.label_spot(held.edge, held.label, place)?;
        Some((spot.bounds, edge.label_text(held.label)?))
    }

    pub(super) fn label_up(&mut self, ui: &EditorWindow, p: Point, level: bool) -> Result<bool> {
        let Some(held) = self.cursor.held.take() else {
            return Ok(false);
        };
        let scale = ui.get_scale().max(0.05);
        if !held.moved && distance(held.pressed, p) <= CLICK / scale {
            if held.shift && self.cursor.nodes.is_empty() {
                self.toggle_line(held.edge);
            }
            return Ok(true);
        }
        if let Some(place) = self.label_place(&held, p, scale, level) {
            self.session
                .move_label(self.page, held.edge, held.label, place)?;
        }
        Ok(true)
    }

    /// Move the selected label with an arrow key. False without one.
    pub(super) fn nudge_label(&mut self, dx: f32, dy: f32) -> Result<bool> {
        let Some((edge, label)) = self.cursor.edge.zip(self.cursor.label) else {
            return Ok(false);
        };
        let home = self.label_home(edge, label).context("missing label")?;
        let to = (home.0 + dx, home.1 + dy);
        let place = self.active().place_at(edge, to, 0.);
        self.session
            .move_label(self.page, edge, label, place.context("missing line")?)?;
        Ok(true)
    }

    /// The Delete key with a label selected. False without one.
    pub(super) fn drop_label(&mut self) -> Result<bool> {
        let Some((edge, label)) = self.cursor.edge.zip(self.cursor.label.take()) else {
            return Ok(false);
        };
        self.session.remove_label(self.page, edge, label)?;
        Ok(true)
    }

    /// Forget a selected label that is no longer there.
    pub(super) fn check_label(&mut self) {
        let there = self.cursor.label.is_some_and(|label| {
            self.drawn_edge()
                .and_then(|e| e.label_text(label))
                .is_some_and(|text| !text.trim().is_empty())
        });
        if !there {
            self.cursor.label = None;
        }
    }

    /// A double click: change the label there, or write a new one on the line.
    /// False when there is neither.
    pub(super) fn label_double(&mut self, ui: &EditorWindow, p: Point) -> bool {
        let scale = ui.get_scale().max(0.05);
        if let Some((edge, label)) = self.label_at(p, scale) {
            return self.write_label(edge, Some(label), Place::default(), None);
        }
        // The first of the two clicks has selected the line.
        let on_line = self
            .drawn_edge()
            .map(|e| e.id)
            .filter(|id| {
                self.active()
                    .route(*id)
                    .is_some_and(|r| r.distance(p) <= LINE / scale)
            })
            .and_then(|id| Some((id, self.active().place_at(id, p, SETTLE / scale)?)));
        on_line.is_some_and(|(id, place)| {
            // Always on the line, however the click missed it.
            let place = Place {
                along: place.along,
                ..Place::default()
            };
            self.write_label(id, None, place, None)
        })
    }

    /// Keys on a selected connector: change its label, or write one. The first
    /// letter replaces what is there.
    pub(super) fn start_typing(&mut self, first: &str) -> bool {
        let special = |c: char| c.is_control() || ('\u{E000}'..='\u{F8FF}').contains(&c);
        if self.cursor.connecting
            || self.cursor.link.is_some()
            || self.cursor.bend.is_some()
            || self.cursor.held.is_some()
            || self.cursor.offer.is_some()
            || first.contains(special)
            || (!first.is_empty() && first.trim().is_empty())
        {
            return false;
        }
        let Some(edge) = self.drawn_edge() else {
            let letter = (!first.is_empty()).then(|| first.to_owned());
            return self.type_in_cell(letter) || (first.is_empty() && self.write_on_selected());
        };
        let id = edge.id;
        let own = !edge.label.trim().is_empty();
        let label = self.cursor.label.or(own.then_some(None));
        let first = (!first.is_empty()).then(|| first.to_owned());
        self.write_label(id, label, Place::default(), first)
    }

    fn write_label(
        &mut self,
        edge: u64,
        label: Option<Option<u64>>,
        place: Place,
        first: Option<String>,
    ) -> bool {
        let page = self.active();
        let Some(e) = page.edges.iter().find(|e| e.id == edge) else {
            return false;
        };
        if label.is_some_and(|l| e.label_is_cut(l)) {
            self.choose([edge]);
            self.cursor.label = label;
            self.cursor.refused = true;
            return true;
        }
        let at = match label {
            Some(label) => self.label_home(edge, label),
            None => page.label_point(edge, place),
        };
        let Some(at) = at else { return false };
        let text = label.and_then(|l| e.label_text(l)).unwrap_or_default();
        let typing = Typing {
            edge,
            cell: false,
            label,
            place,
            at,
            after: first.is_some(),
            text: first.unwrap_or_else(|| text.to_owned()),
            shown: false,
        };
        self.choose([edge]);
        self.cursor.label = label;
        self.cursor.typing = Some(typing);
        true
    }

    /// The label being written, if it is not in the drawing as it is: its line or cell, which
    /// label of it, and the text.
    pub(super) fn unwritten(&self) -> Option<(u64, Option<Option<u64>>, &str)> {
        let t = self.cursor.typing.as_ref()?;
        let page = self.active();
        let there = match t.label {
            _ if t.cell => {
                let cell = page.nodes.iter().find(|n| n.id == t.edge);
                cell.is_none_or(|n| n.label == t.text)
            }
            None => t.text.trim().is_empty(),
            Some(label) => {
                let edge = page.edges.iter().find(|e| e.id == t.edge);
                edge.is_none_or(|e| e.label_text(label) == Some(t.text.as_str()))
            }
        };
        (!there).then_some((t.edge, t.label, t.text.as_str()))
    }

    /// Put the written label on the line. One that was emptied goes.
    pub(super) fn finish_typing(&mut self) -> Result<()> {
        let Some(t) = self.cursor.typing.take() else {
            return Ok(());
        };
        let page = self.page;
        if t.cell {
            let cell = self.active().nodes.iter().find(|n| n.id == t.edge);
            return match cell.filter(|n| n.label != t.text).map(|n| n.rtl) {
                Some(rtl) => self.session.set_node_label(page, t.edge, t.text, rtl),
                None => Ok(()),
            };
        }
        let Some(edge) = self.active().edges.iter().find(|e| e.id == t.edge) else {
            return Ok(());
        };
        let blank = t.text.trim().is_empty();
        match t.label {
            Some(label) if blank && !edge.label_inside(label).table => {
                self.cursor.label = None;
                self.session.remove_label(page, t.edge, label)
            }
            Some(label) if edge.label_text(label) == Some(&t.text) => Ok(()),
            Some(label) => {
                let rtl = edge.label_rtl(label);
                self.session.set_label(page, t.edge, label, t.text, rtl)
            }
            None if blank => Ok(()),
            None => {
                let label = self.session.add_label(page, t.edge, t.place, &t.text)?;
                if self.cursor.edge == Some(t.edge) {
                    self.cursor.label = Some(label);
                }
                Ok(())
            }
        }
    }

    pub(super) fn show_typing(&mut self, ui: &EditorWindow) {
        let listed = self.cursor.typing.as_ref().is_some_and(|t| {
            let page = self.active();
            if t.cell {
                let cell = page.nodes.iter().find(|n| n.id == t.edge);
                return cell.is_some_and(|n| n.label_inside().list);
            }
            let line = page.edges.iter().find(|e| e.id == t.edge);
            line.zip(t.label)
                .is_some_and(|(e, l)| e.label_inside(l).list)
        });
        ui.set_typing_list(listed);
        let Some(t) = &mut self.cursor.typing else {
            ui.set_typing_open(false);
            return;
        };
        if !t.shown {
            t.shown = true;
            ui.set_typing_x(t.at.0);
            ui.set_typing_y(t.at.1);
            ui.set_typing_cell(t.cell);
            ui.set_typing_text(t.text.as_str().into());
            let end = t.text.len() as i32;
            ui.set_typing_from(if t.after { end } else { 0 });
            ui.set_typing_to(end);
            ui.set_typing_open(true);
        }
    }
}
