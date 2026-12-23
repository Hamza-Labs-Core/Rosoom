// SPDX-License-Identifier: MPL-2.0
//! Saving over the open file, and the offer after an interrupted save.
use super::*;
use crate::store::{Document, Recovered, Stop};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Saving {
    document: Document,
    /// Offered once, until it is answered.
    recovered: Option<Recovered>,
    offer: Option<String>,
    /// Labels that the file already holds as plain text.
    plain: HashSet<u64>,
}

impl Saving {
    pub fn opened(file: &Path, bytes: Vec<u8>, rtl: bool) -> Self {
        let document = Document::from_input(file, bytes);
        let recovered = document.take_recovery(rtl);
        Self {
            offer: recovered.as_ref().map(|found| found.message(rtl)),
            recovered,
            document,
            plain: HashSet::new(),
        }
    }

    pub fn saved(&mut self, file: PathBuf, bytes: Vec<u8>, session: &DiagramSession) {
        self.document.saved(file, bytes);
        self.settle(session);
    }

    /// The writer keeps what it does not know, so the file stays the base of
    /// the next save.
    fn settle(&mut self, session: &DiagramSession) {
        self.document.keep_source();
        self.plain = session.plain_labels();
    }

    fn lost(&self, session: &DiagramSession, rtl: bool) -> Result<String> {
        let mut text = Vec::new();
        let details = match self.document.input() {
            Some(input) => write::dropped_details(input)?,
            None => Vec::new(),
        };
        if !details.is_empty() {
            // The names are written in English in the file: isolate them.
            let names: Vec<_> = (details.iter().take(8))
                .map(|name| format!("\u{2068}{name}\u{2069}"))
                .collect();
            text.push(if rtl {
                format!(
                    "سيؤدي الحفظ إلى حذف بيانات إضافية من الملف: {}.",
                    names.join("، ")
                )
            } else {
                format!(
                    "Saving will remove extra file details: {}.",
                    names.join(", ")
                )
            });
        }
        if !session.plain_labels().is_subset(&self.plain) {
            text.push(
                if rtl {
                    "سيفقد النص الذي عدّلته تنسيقه."
                } else {
                    "The text you edited will lose its formatting."
                }
                .into(),
            );
        }
        Ok(text.join(" "))
    }
}

/// Files that hold the diagram as text the editor writes itself.
pub(super) fn replaceable(file: &Path) -> bool {
    matches!(output_extension(file).as_str(), "drawio" | "dio" | "xml")
}

pub(super) fn install(
    ui: &EditorWindow,
    state: &Rc<RefCell<Editor>>,
    installing: &Arc<AtomicBool>,
) {
    let weak = ui.as_weak();
    let shared = state.clone();
    let installing = installing.clone();
    ui.on_save_current(move |confirmed| {
        let Some(w) = weak.upgrade() else { return };
        if is_frozen(&installing, &w) {
            return;
        }
        let mut s = shared.borrow_mut();
        let rtl = w.get_rtl();
        let error = s.save_current(&w, confirmed);
        let _ = s.sync(&w);
        w.set_error(match error {
            Ok(()) => Default::default(),
            Err(Some(message)) => message.into(),
            Err(None) => crate::store::failure(rtl).into(),
        });
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_answer_recovered(move |open| {
        let Some(w) = weak.upgrade() else { return };
        let Some(found) = shared.borrow_mut().saving.recovered.take() else {
            return;
        };
        if open {
            w.invoke_open_file(found.path().to_string_lossy().as_ref().into());
        } else if !found.discard() {
            w.set_error(
                if w.get_rtl() {
                    "تعذّر حذف النسخة الأخرى. ما زالت بجوار الملف."
                } else {
                    "Could not delete the other version. It is still beside the file."
                }
                .into(),
            );
        }
    });
}

/// Ask about the version an interrupted save left, once the window is ready.
pub(super) fn offer(ui: &EditorWindow, state: &Rc<RefCell<Editor>>) {
    let offer = state.borrow_mut().saving.offer.take();
    if let Some(message) = offer {
        ui.invoke_offer_recovered(message.into());
    }
}

impl Editor {
    /// The error is the message to show, or `None` for the general one.
    fn save_current(
        &mut self,
        ui: &EditorWindow,
        confirmed: bool,
    ) -> std::result::Result<(), Option<slint::SharedString>> {
        let rtl = ui.get_rtl();
        let Some(path) = self.current_file.clone() else {
            return Err(None);
        };
        if (self.install_dir.as_deref())
            .is_some_and(|dir| crate::update::path_is_inside_dir(&path, dir))
        {
            return Err(Some(crate::update::install_dir_save_error(rtl).into()));
        }
        let packed = self.flush().and_then(|()| {
            let xml = write::write_drawio(&self.session)?;
            Ok((xml, self.saving.lost(&self.session, rtl)?))
        });
        let Ok((xml, lost)) = packed else {
            return Err(None);
        };
        let pages = self.session.pages().len();
        let result =
            (self.saving.document).save(&path, xml.into_bytes(), &lost, rtl, confirmed, |data| {
                DiagramSession::from_drawio(data).is_ok_and(|saved| saved.pages().len() == pages)
            });
        match result {
            Ok(()) => {
                self.session.mark_saved();
                self.saving.settle(&self.session);
            }
            Err(Stop::Copy(message)) => {
                ui.set_copy_only(true);
                ui.set_save_warning(message.into());
            }
            Err(Stop::Ask(message)) => ui.set_save_warning(message.into()),
            Err(Stop::Failed) => return Err(None),
        }
        Ok(())
    }
}
