// SPDX-License-Identifier: MPL-2.0
//! The style of shapes and connectors by hand: copied and pasted, cleared, set
//! for new ones, and edited as text.
use super::*;
use rosoom_core::edit::{BadStyle, Cell, CellStyle, RouteKind, Worn};

// It stays when another drawing opens in the window. The clipboard keeps what
// is on it.
thread_local! {static COPIED: RefCell<Option<CellStyle>> = const {RefCell::new(None)};}

fn tell_skipped(ui: &EditorWindow, done: Worn) {
    let count = done.skipped;
    if count == 0 {
        return;
    }
    ui.set_error(
        if ui.get_rtl() {
            format!("لم يتغير بعض ما حددته (العدد: {count}) لأن نمطه سيصبح أطول من المسموح.")
        } else if count == 1 {
            "Skipped 1 of the selected items: its style would be too long.".into()
        } else {
            format!("Skipped {count} of the selected items: their styles would be too long.")
        }
        .into(),
    );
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
        ui.set_style_copied(COPIED.with_borrow(Option::is_some));
        ui.set_has_default_style(self.session.has_default_style());
    }

    pub(super) fn style_command(&mut self, ui: &EditorWindow, cmd: Command) -> Result<()> {
        let page = self.page;
        match cmd {
            Command::CopyStyle => {
                let cell = self.style_source().context("nothing with a style")?;
                COPIED.set(self.active().style_of(cell));
            }
            Command::PasteStyle => {
                if let Some(style) = COPIED.with_borrow(Clone::clone) {
                    let cells = self.style_targets();
                    let done = self.session.paste_style(page, &cells, &style)?;
                    tell_skipped(ui, done);
                }
            }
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
