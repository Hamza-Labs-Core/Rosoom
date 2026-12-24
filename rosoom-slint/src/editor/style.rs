// SPDX-License-Identifier: MPL-2.0
//! The style of shapes and connectors by hand: copied and pasted, cleared, set
//! for new ones, edited as text, and given to what is clicked next.
use super::*;
use rosoom_core::edit::{BadStyle, Cell, CellStyle, RouteKind, Unworn, Worn};
use std::io::Read;

/// The name of the file for the other windows, each of which is a process.
const SHELF: &str = "copied-style.txt";
/// A style is never longer.
const SHELF_BYTES: u64 = 16 * 1024;

/// The copied style. It stays when another drawing opens in the window. The
/// clipboard keeps what is on it.
#[derive(Default)]
struct Copied {
    style: Option<CellStyle>,
    /// Where the other windows find it, and look for theirs. Absent in tests.
    shelf: Option<PathBuf>,
    /// What was there the last time. Other words are from another window.
    seen: Option<String>,
}

thread_local! {static COPIED: RefCell<Copied> = RefCell::default();}

/// Share the copied style with the windows of other processes, in a file in
/// this folder.
pub fn share_styles(folder: &Path) {
    COPIED.with_borrow_mut(|c| c.shelf = Some(folder.join(SHELF)));
}

impl Copied {
    fn on_shelf(&self) -> Option<String> {
        let file = std::fs::File::open(self.shelf.as_ref()?).ok()?;
        let mut text = String::new();
        file.take(SHELF_BYTES).read_to_string(&mut text).ok()?;
        Some(text)
    }

    /// Take over what another window has copied since.
    fn look(&mut self) {
        let Some(text) = self.on_shelf() else {
            return;
        };
        if self.seen.as_ref() != Some(&text) {
            if let Some(style) = CellStyle::from_text(&text) {
                self.style = Some(style);
            }
            self.seen = Some(text);
        }
    }

    fn put(&mut self, style: CellStyle) {
        if let Some(shelf) = &self.shelf {
            self.seen = match style.to_text().and_then(|text| write_whole(shelf, text)) {
                Ok(text) => Some(text),
                Err(error) => {
                    tracing::warn!(%error, "the copied style stays in this window");
                    // What is there is older than this one.
                    self.on_shelf()
                }
            };
        }
        self.style = Some(style);
    }
}

/// Others see the old file or the new one, never a part of it.
fn write_whole(file: &Path, text: String) -> Result<String> {
    std::fs::create_dir_all(file.parent().context("no folder")?)?;
    let new = file.with_extension(format!("{}.new", std::process::id()));
    let done = std::fs::write(&new, &text).and_then(|()| std::fs::rename(&new, file));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done?;
    Ok(text)
}

/// Is there a style to paste, from this window or another one?
pub(super) fn look_for_style() -> bool {
    COPIED.with_borrow_mut(|c| {
        c.look();
        c.style.is_some()
    })
}

/// The format painter while it is on.
pub(super) struct Brush {
    style: CellStyle,
    /// Where the style is from.
    from: (usize, Cell),
    /// It goes on after the first shape, until Esc.
    stays: bool,
}

fn tell_skipped(ui: &EditorWindow, done: Worn) {
    let count = done.skipped;
    if count == 0 {
        return;
    }
    let text = if ui.get_rtl() {
        let why = match done.why {
            Unworn::LongStyle => " لأن نمطه سيصبح أطول من المسموح",
            Unworn::LongLabel => " لأن تسميته أطول من أن يعدّلها رسوم",
            Unworn::Other => "",
        };
        format!("لم يتغير بعض ما حددته (العدد: {count}){why}.")
    } else {
        let why = match (done.why, count) {
            (Unworn::LongStyle, 1) => ": its style would be too long",
            (Unworn::LongStyle, _) => ": their styles would be too long",
            (Unworn::LongLabel, 1) => ": its label is too long to edit in Rosoom",
            (Unworn::LongLabel, _) => ": their labels are too long to edit in Rosoom",
            (Unworn::Other, _) => "",
        };
        format!("Skipped {count} of the selected items{why}.")
    };
    ui.set_error(text.into());
}

impl Editor {
    /// The shape or the connector whose style is copied: the first one selected
    /// that has a style.
    fn style_source(&self) -> Option<Cell> {
        let page = self.active();
        let shapes = self.cursor.nodes.iter().map(|id| Cell::Shape(*id));
        let line = self.cursor.edge.map(Cell::Line);
        shapes.chain(line).find(|cell| page.has_style(*cell))
    }

    fn style_targets(&self) -> Vec<Cell> {
        let shapes = self.cursor.nodes.iter().map(|id| Cell::Shape(*id));
        shapes
            .chain(self.chosen().into_iter().map(Cell::Line))
            .collect()
    }

    pub(super) fn style_selection(&self, ui: &EditorWindow, s: &mut Selection) {
        s.can_copy_style = self.style_source().is_some();
        s.can_edit_style = match self.style_targets()[..] {
            [cell] => self.active().has_style_text(cell),
            _ => false,
        };
        ui.set_style_copied(COPIED.with_borrow(|c| c.style.is_some()));
        ui.set_has_default_style(self.session.has_default_style());
        let brush = self.brush.as_ref();
        ui.set_painting(brush.map_or(0, |b| 1 + i32::from(b.stays)));
    }

    fn take_brush(&mut self, stays: bool) -> Result<()> {
        let cell = self.style_source().context("nothing with a style")?;
        let style = self.active().style_of(cell).context("no style")?;
        // It is one tool or the other.
        self.cursor.connecting = false;
        self.cursor.link = None;
        self.cursor.offer = None;
        self.cursor.pick = None;
        self.brush = Some(Brush {
            style,
            from: (self.page, cell),
            stays,
        });
        Ok(())
    }

    /// Give the selected shapes and connectors the style of the format painter.
    fn brush_selection(&mut self, ui: &EditorWindow) -> Result<()> {
        let cells = self.style_targets();
        let Some(brush) = &self.brush else {
            return Ok(());
        };
        // It has its own style already, so this is not the one that was meant.
        if cells.is_empty() || (self.page, &cells[..]) == (brush.from.0, &[brush.from.1][..]) {
            return Ok(());
        }
        let done = self.session.paste_style(self.page, &cells, &brush.style)?;
        tell_skipped(ui, done);
        if !brush.stays && (done.changed || done.skipped == 0) {
            self.brush = None;
        }
        Ok(())
    }

    /// The pointer while the format painter is on. False when it is not.
    pub(super) fn brush_pointer(
        &mut self,
        ui: &EditorWindow,
        phase: Gesture,
        p: Point,
    ) -> Result<bool> {
        if self.brush.is_none() {
            return Ok(false);
        }
        if phase != Gesture::Down {
            return Ok(true);
        }
        let label = self.label_at(p, ui.get_scale().max(0.05));
        self.cursor = Cursor::default();
        if let Some((edge, _)) = label {
            self.cursor.edge = Some(edge);
        } else {
            self.select_down(ui, p, false)?;
            // Nothing is dragged with it.
            self.cursor.drag = None;
            self.cursor.marquee = None;
            self.cursor.deeper = None;
            self.cursor.duplicate = false;
        }
        self.brush_selection(ui)?;
        Ok(true)
    }

    /// Would a click there give the style to something?
    pub(super) fn brush_hits(&mut self, p: Point, scale: f32) -> bool {
        self.session.hit_test_node(self.page, p.0, p.1).is_some()
            || self.line_at(p, 8. / scale).is_some()
            || self.label_at(p, scale).is_some()
    }

    pub(super) fn style_command(&mut self, ui: &EditorWindow, cmd: Command) -> Result<()> {
        let page = self.page;
        match cmd {
            Command::CopyStyle => {
                let cell = self.style_source().context("nothing with a style")?;
                let style = self.active().style_of(cell).context("no style")?;
                COPIED.with_borrow_mut(|c| c.put(style));
            }
            Command::PasteStyle => {
                look_for_style();
                if let Some(style) = COPIED.with_borrow(|c| c.style.clone()) {
                    let cells = self.style_targets();
                    let done = self.session.paste_style(page, &cells, &style)?;
                    tell_skipped(ui, done);
                }
            }
            Command::PaintStyle => {
                if self.brush.take().is_none() {
                    self.take_brush(false)?;
                }
            }
            Command::KeepPainting => match &mut self.brush {
                Some(brush) => brush.stays = true,
                None => self.take_brush(true)?,
            },
            Command::GiveStyle => self.brush_selection(ui)?,
            Command::ClearStyle => {
                let cells = self.style_targets();
                let done = self.session.clear_style(page, &cells)?;
                tell_skipped(ui, done);
            }
            Command::DefaultStyle => {
                let cell = self.style_source().context("nothing with a style")?;
                let style = self.active().style_of(cell).context("no style")?;
                self.session.set_default_style(style);
                // A new connector also runs like this one.
                if let Cell::Line(id) = cell
                    && let Some(edge) = self.active().edges.iter().find(|e| e.id == id)
                {
                    self.kind = edge.route_kind();
                }
            }
            Command::ResetDefault => {
                self.session.clear_default_styles();
                self.kind = RouteKind::default();
            }
            Command::EditStyle => {
                let cell = self.style_source().context("nothing with a style")?;
                let text = self.active().style_text(cell).context("no text")?;
                ui.set_style_text(text.into());
                ui.set_style_problem(Default::default());
                ui.set_style_open(true);
            }
            _ => bail!("not a command for a style"),
        }
        Ok(())
    }

    /// Use the edited text. The message says what is wrong with it.
    pub(super) fn apply_style(
        &mut self,
        ui: &EditorWindow,
        text: &str,
    ) -> std::result::Result<(), String> {
        let Some(cell) = self.style_source() else {
            return Ok(());
        };
        let before = self.session.clone();
        let done = self.session.set_style_text(self.page, cell, text);
        let Err(error) = done.and_then(|_| self.sync(ui)) else {
            return Ok(());
        };
        self.session = before;
        let _ = self.sync(ui);
        let rtl = ui.get_rtl();
        Err(match error.downcast_ref::<BadStyle>() {
            Some(BadStyle(part)) => {
                // The part is from the left to the right in Arabic too.
                let part: String = part.chars().take(60).collect();
                if rtl {
                    format!("راجع هذا الجزء: \u{2066}{part}\u{2069}")
                } else {
                    format!("Check this part: {part}")
                }
            }
            None if rtl => "تعذّر استخدام هذا النمط. لم يتغيّر شيء.".into(),
            None => "Could not use this style. Nothing was changed.".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styles() -> [CellStyle; 2] {
        let mut s = DiagramSession::new_blank(400., 300.).unwrap();
        let b = Box2::new(10., 10., 80., 40.);
        [NodeKind::Rectangle, NodeKind::TextBox].map(|kind| {
            let id = s.insert_shape(0, 0, kind, b, "Secret").unwrap();
            s.pages()[0].style_of(Cell::Shape(id)).unwrap()
        })
    }

    fn shared(folder: &Path) -> Copied {
        Copied {
            shelf: Some(folder.join("Rosoom").join(SHELF)),
            ..Default::default()
        }
    }

    #[test]
    fn the_style_copied_last_counts_in_every_window() {
        let dir = tempfile::tempdir().unwrap();
        let [first, second] = styles();
        let (mut a, mut b) = (shared(dir.path()), shared(dir.path()));
        a.look();
        assert!(a.style.is_none(), "there is none yet");
        a.put(first.clone());
        b.look();
        let text = |c: &Copied| c.style.as_ref().unwrap().to_text().unwrap();
        assert_eq!(text(&b), first.to_text().unwrap());
        assert!(!text(&b).contains("Secret"));
        b.put(second.clone());
        a.look();
        assert_eq!(text(&a), second.to_text().unwrap());
        // Nothing else is left in the folder.
        let left = std::fs::read_dir(dir.path().join("Rosoom")).unwrap();
        assert_eq!(left.count(), 1);
    }

    #[test]
    fn a_style_that_cannot_be_shared_still_works_here() {
        let dir = tempfile::tempdir().unwrap();
        let [first, _] = styles();
        // A file is where the folder should be.
        std::fs::write(dir.path().join("Rosoom"), "x").unwrap();
        let mut a = shared(dir.path());
        a.put(first.clone());
        a.look();
        assert!(a.style.is_some());
        // Something else in the file does not take the style away.
        let other = tempfile::tempdir().unwrap();
        let mut b = shared(other.path());
        b.put(first);
        std::fs::write(b.shelf.as_ref().unwrap(), "not a style").unwrap();
        b.look();
        assert!(b.style.is_some());
    }
}
