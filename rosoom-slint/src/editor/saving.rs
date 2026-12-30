// SPDX-License-Identifier: MPL-2.0
//! Saving over the open file, and the offer after an interrupted save.
use super::formats::{self, Format};
use super::*;
use crate::store::{Document, Recovered, Stop};
use rosoom_core::recovery::Loss;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Saving {
    pub(super) visio_missing: usize,
    /// The file is of another diagram program. Save as begins with its name.
    pub(super) imported: bool,
    /// Always pair the import snapshot with the same package. Document
    /// separately tracks the latest saved bytes for conflict detection.
    pub(super) visio: Option<Vec<u8>>,
    /// The file is from this version of the diagram, or the user agreed to
    /// what its format leaves out. Until then the first save asks.
    accepted: bool,
    document: Document,
    /// Offered once, until it is answered.
    recovered: Option<Recovered>,
    offer: Option<String>,
    /// Labels that the file already holds as plain text.
    plain: HashSet<u64>,
}

impl Saving {
    pub fn opened(file: &Path, bytes: Vec<u8>, rtl: bool) -> Self {
        let accepted = open_document(file) && DiagramSession::is_own_odg(&bytes);
        let visio = (is_visio(file) && bytes.starts_with(b"PK")).then(|| bytes.clone());
        let document = Document::from_input(file, bytes);
        let recovered = document.take_recovery(rtl);
        Self {
            visio_missing: 0,
            imported: false,
            visio,
            accepted,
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
        self.imported = false;
        // The dialog said what the chosen format keeps.
        self.accepted = true;
        self.document.saved(file, bytes);
        self.settle(session);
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
    matches!(ext.as_str(), "dio" | "xml" | "vsdx" | "vsdm") || Format::of(&ext).is_some()
}

/// Nothing of the old file goes into the new one, so a file with parts that are
/// not shown is never replaced.
pub(super) fn written_anew(file: &Path) -> bool {
    let format = Format::of(&output_extension(file));
    format.is_some_and(|format| format.is_open_document() || format.is_text())
}

fn is_visio(file: &Path) -> bool {
    rosoom_core::policy::is_visio_extension(&output_extension(file))
}

fn open_document(file: &Path) -> bool {
    Format::of(&output_extension(file)).is_some_and(Format::is_open_document)
}

/// What a file loses when Rosoom writes it for the first time.
fn first_loss(format: Format, rtl: bool) -> &'static str {
    match (format, rtl) {
        (Format::Odg | Format::Otg | Format::Fodg, false) => {
            "The file will lose the parts that only other programs know."
        }
        (Format::Odg | Format::Otg | Format::Fodg, true) => {
            "سيفقد الملف أجزاءه التي لا تعرفها إلا البرامج الأخرى."
        }
        (Format::Mermaid, false) => {
            "Rosoom will write the text anew, without its comments. It keeps the shapes, their labels, colors and connections, but not the places of the shapes or every detail of their look."
        }
        (Format::Mermaid, true) => {
            "سيكتب رسوم النص من جديد بلا تعليقاته. يحتفظ النص بالأشكال وتسمياتها وألوانها ووصلاتها، لا بأماكن الأشكال ولا بكل تفاصيل مظهرها."
        }
        (Format::Dot, false) => {
            "Rosoom will write the text anew, without its comments. It keeps the shapes, their places, labels, colors and connections, but not every detail of their look."
        }
        (Format::Dot, true) => {
            "سيكتب رسوم النص من جديد بلا تعليقاته. يحتفظ النص بالأشكال وأماكنها وتسمياتها وألوانها ووصلاتها، لا بكل تفاصيل مظهرها."
        }
        (Format::Drawio | Format::Svg, _) => "",
    }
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
    // INFO reaches the rotating file subscriber. Never include a path, label,
    // cell value or error payload from a document here.
    pub(super) fn trace_visio_connectors(&self, format: &'static str) {
        let mut connectors = 0usize;
        let mut attached = 0usize;
        let mut floating = 0usize;
        let mut waypoints = 0usize;
        let mut curves = 0usize;
        for edge in self.session.pages().iter().flat_map(|page| &page.edges) {
            connectors += 1;
            waypoints += edge.waypoints.len();
            curves += usize::from(edge.curved);
            for (_, port) in [edge.from_node, edge.to_node].into_iter().flatten() {
                attached += 1;
                floating += usize::from(port == Port::Floating);
            }
        }
        tracing::info!(
            format,
            connectors,
            attached,
            floating,
            waypoints,
            curves,
            "Visio connector geometry"
        );
    }

    pub(super) fn pack_visio(&self) -> Result<Vec<u8>> {
        self.trace_visio_connectors("vsdx");
        let source = self.saving.visio.as_deref();
        let pages = self.session.pages();
        let shapes: usize = pages.iter().map(|p| p.nodes.len() + p.edges.len()).sum();
        let result = self.session.write_vsdx(source);
        match &result {
            Ok(bytes) => {
                tracing::info!(
                    format = "vsdx",
                    overlay = source.is_some(),
                    pages = pages.len(),
                    shapes,
                    bytes = bytes.len(),
                    "wrote Visio package"
                )
            }
            Err(_) => tracing::warn!(
                format = "vsdx",
                overlay = source.is_some(),
                pages = pages.len(),
                shapes,
                "could not write Visio package"
            ),
        }
        result
    }

    pub(super) fn visio_report(&self, rtl: bool) -> String {
        let report =
            self.session
                .visio_losses(self.saving.visio.as_deref(), self.saving.visio_missing, rtl);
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
        ui.set_parts_lost(missing.contains(&Loss::Unshown) || self.has_import_unshown());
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
        let visio = is_visio(&path);
        // The endings `.dio` and `.xml` are of draw.io too.
        let format = Format::of(&output_extension(&path)).unwrap_or(Format::Drawio);
        let packed = self.flush().and_then(|()| {
            if visio {
                self.pack_visio()
            } else {
                formats::write(&self.session, format, self.page)
            }
        });
        let Ok(xml) = packed else {
            return Err(None);
        };
        let first = if visio {
            self.visio_report(rtl)
        } else if self.saving.accepted {
            String::new()
        } else {
            first_loss(format, rtl).to_owned()
        };
        let lost = [first, self.lost(rtl)]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let stamp = maktab_kit::recovery::stamp(&xml);
        let pages = self.session.pages().len();
        let result = (self.saving.document).save(&path, xml, &lost, rtl, confirmed, |data| {
            if visio {
                return rosoom_core::parse(data).is_ok_and(|saved| saved.pages.len() == pages);
            }
            formats::reads_back(data, format, pages)
        });
        match result {
            Ok(()) => {
                self.saving.visio_missing = 0;
                self.saving.accepted = true;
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
