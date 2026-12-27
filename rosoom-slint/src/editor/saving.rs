// SPDX-License-Identifier: MPL-2.0
//! Saving over the open file, and the offer after an interrupted save.
use super::*;
use crate::store::{Document, Recovered, Stop};
use rosoom_core::recovery::Loss;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Saving {
    pub(super) visio_missing: usize,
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
            visio_missing: 0,
            offer: recovered.as_ref().map(|found| found.message(rtl)),
            recovered,
            document,
            plain: HashSet::new(),
        }
    }

    /// Work that a recovery copy brought back, for the file it is from. `stamp`
    /// tells whether that file has changed since.
    pub fn restored(file: &Path, stamp: Option<&str>) -> Self {
        Self {
            document: Document::restored(file, stamp),
            ..Self::default()
        }
    }

    pub fn saved(&mut self, file: PathBuf, bytes: Vec<u8>, session: &DiagramSession) {
        self.visio_missing = 0;
        self.document.saved(file, bytes);
        self.settle(session);
    }

    /// The writer keeps what it does not know, so the file stays the base of
    /// the next save.
    pub(super) fn visio_source(&self) -> Option<&[u8]> {
        self.document.input().filter(|data| data.starts_with(b"PK"))
    }

    fn settle(&mut self, session: &DiagramSession) {
        self.document.keep_source();
        self.plain = session.plain_labels();
    }

    /// The next save writes a label as plain text that the file has with more.
    pub fn formatting_lost(&self, session: &DiagramSession) -> bool {
        !session.plain_labels().is_subset(&self.plain)
    }
}

/// Files that hold the diagram as text or package parts the editor writes itself.
pub(super) fn replaceable(file: &Path) -> bool {
    let ext = output_extension(file);
    matches!(ext.as_str(), "drawio" | "dio" | "xml")
        || rosoom_core::policy::is_visio_extension(&ext)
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
        s.landed = None;
        let rtl = w.get_rtl();
        let error = s.save_current(&w, confirmed);
        let _ = s.sync(&w);
        w.set_error(match error {
            Ok(()) => Default::default(),
            Err(Some(message)) => message,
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
    pub(super) fn visio_report(&self, rtl: bool) -> String {
        let report =
            self.session
                .visio_losses(self.saving.visio_source(), self.saving.visio_missing, rtl);
        tracing::debug!(
            categories = report.lines().count(),
            "checked Visio save losses"
        );
        report
    }
    /// What a new file will not have, for the hint below its name.
    pub(super) fn tell_losses(&self, ui: &EditorWindow) {
        let missing = self.missing();
        let formatting = missing.contains(&Loss::Formatting);
        ui.set_label_formatting_lost(formatting || self.session.lost_label_formatting());
        ui.set_parts_lost(missing.contains(&Loss::Unshown));
        ui.set_shapes_lost(missing.contains(&Loss::Shapes));
    }

    /// What the next save would lose. The writer keeps everything else.
    fn lost(&self, rtl: bool) -> String {
        let missing = self.missing();
        let mut lost = vec![];
        if self.saving.formatting_lost(&self.session) || missing.contains(&Loss::Formatting) {
            lost.push(if rtl {
                "سيفقد النص الذي عدّلته جزءًا من تنسيقه."
            } else {
                "The text you edited will lose part of its formatting."
            });
        }
        if missing.contains(&Loss::Unshown) {
            lost.push(if rtl {
                "سيفقد الملف أجزاءه التي لا يعرضها رسوم."
            } else {
                "The file will lose the parts that Rosoom does not show."
            });
        }
        if missing.contains(&Loss::Shapes) {
            lost.push(if rtl {
                "سيفقد الملف الأشكال التي تنقص العمل المستعاد."
            } else {
                "The file will lose the shapes that are missing in the restored work."
            });
        }
        lost.join("\n")
    }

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
        let visio = rosoom_core::policy::is_visio_extension(&output_extension(&path));
        let packed = self.flush().and_then(|()| {
            if visio {
                self.session.write_vsdx(self.saving.visio_source())
            } else {
                write::write_drawio(&self.session).map(String::into_bytes)
            }
        });
        let Ok(xml) = packed else {
            return Err(None);
        };
        let lost = if visio {
            [self.visio_report(rtl), self.lost(rtl)]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            self.lost(rtl)
        };
        let stamp = maktab_kit::recovery::stamp(&xml);
        let pages = self.session.pages().len();
        let result = (self.saving.document).save(&path, xml, &lost, rtl, confirmed, |data| {
            if visio {
                return rosoom_core::parse(data).is_ok_and(|saved| saved.pages.len() == pages);
            }
            DiagramSession::from_drawio(data).is_ok_and(|saved| saved.pages().len() == pages)
        });
        match result {
            Ok(()) => {
                self.saving.visio_missing = 0;
                self.session.mark_saved();
                self.is_in_file(stamp);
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
