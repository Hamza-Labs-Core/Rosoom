// SPDX-License-Identifier: MPL-2.0
//! Import from a user-picked list. Never log paths, cell contents or photos.
use super::*;
use std::io::Read;

fn import(
    session: &mut DiagramSession,
    page: usize,
    path: &Path,
    rtl: bool,
    refresh: bool,
) -> Result<usize> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    let xlsx = path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("xlsx"));
    let folder = path.parent().context("list folder")?.canonicalize()?;
    session.org_chart(page, &bytes, xlsx, rtl, refresh, |file| {
        let photo = folder.join(file);
        ensure!(
            picture::is_picture(&photo)
                && photo.canonicalize()?.parent() == Some(folder.as_path())
                && photo.is_file(),
            "invalid photo"
        );
        picture::read_picture(&photo)
    })
}

impl Editor {
    fn chart_action(
        &mut self,
        ui: &EditorWindow,
        path: Option<&Path>,
        rtl: bool,
        refresh: bool,
    ) -> Result<()> {
        ensure!(
            !self.has_active_edit() && self.view.is_none(),
            "unavailable"
        );
        let page = self.page;
        let mut candidate = self.session.clone();
        let mut next = Cursor::default();
        if let Some(path) = path {
            self.page = import(&mut candidate, page, path, rtl, refresh)?;
        } else {
            let [id] = self.cursor.nodes.as_slice() else {
                bail!("select one person")
            };
            next.nodes = candidate.pages()[page].org_team(*id).context("person")?;
        }
        let old = std::mem::replace(&mut self.session, candidate);
        let cursor = std::mem::replace(&mut self.cursor, next);
        if let Err(err) = self.sync(ui) {
            self.page = page;
            self.session = old;
            self.cursor = cursor;
            self.sync(ui)?;
            return Err(err);
        }
        Ok(())
    }
}

fn pick(w: &EditorWindow, refresh: bool) -> Option<PathBuf> {
    let ar = w.get_rtl();
    let file = rfd::FileDialog::new()
        .set_parent(&w.window().window_handle())
        .add_filter(
            if ar {
                "قائمة الأشخاص"
            } else {
                "People list"
            },
            &["csv", "xlsx"],
        )
        .pick_file()?;
    if refresh {
        let question = if ar {
            "سيحلّ الجدول محل كل صفحات هذا الهيكل بما فيها التعديلات اليدوية. هل تريد المتابعة؟"
        } else {
            "Replace all pages of this chart, including manual edits, with the selected list?"
        };
        let answer = rfd::MessageDialog::new()
            .set_parent(&w.window().window_handle())
            .set_title(if ar {
                "تحديث الهيكل التنظيمي"
            } else {
                "Refresh organization chart"
            })
            .set_description(question)
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show();
        if answer != rfd::MessageDialogResult::Ok {
            return None;
        }
    }
    Some(file)
}

fn problem(ar: bool, team: bool) -> &'static str {
    match (ar, team) {
        (true, true) => "حدّد شخصًا واحدًا في الهيكل أولًا.",
        (false, true) => "Select one person in the chart first.",
        (true, false) => {
            "راجع عمودي الاسم والمدير والصور وحجم القائمة. للتحديث اختر صفحة هيكل غير مقفلة."
        }
        (false, false) => {
            "Check the name and manager columns, photos and list size. To refresh, open an unlocked chart page."
        }
    }
}

pub(super) fn wire(ui: &EditorWindow, state: &Rc<RefCell<Editor>>, installing: &Arc<AtomicBool>) {
    let weak = ui.as_weak();
    let (editor, frozen) = (state.clone(), installing.clone());
    ui.on_org_action(move |action| {
        let Some(w) = weak.upgrade() else {
            return false;
        };
        let available = || {
            !is_frozen(&frozen, &w)
                && w.get_design_open()
                && !w.get_design_theme()
                && !w.get_picking()
        };
        if !available() {
            return false;
        }
        let rtl = w.get_design_index() == 1;
        let refresh = action == 1;
        let team = action == 2;
        let path = if team {
            None
        } else {
            w.set_picking(true);
            let file = pick(&w, refresh);
            w.set_picking(false);
            if file.is_none() || !available() {
                return false;
            }
            file
        };
        let result = editor
            .borrow_mut()
            .chart_action(&w, path.as_deref(), rtl, refresh);
        tracing::debug!(action, success = result.is_ok(), "organization chart");
        if result.is_err() {
            w.set_design_message(problem(w.get_rtl(), team).into());
        }
        result.is_ok()
    });
}
