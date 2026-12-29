// SPDX-License-Identifier: MPL-2.0
//! Copies of unsaved work, for when the window does not get to close: the app or the
//! computer stops, or the session ends. The next start offers them. The Kit keeps the files
//! and makes them beside the window's thread; this says what is in them.
use super::*;
use maktab_kit::recovery::{
    self, About, Failure, Found, Kind, Made, Recovered, Recovery, State as Edits,
};
use rosoom_core::recovery::{self as copy, Loss};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};

/// The copies are draw.io files. The format goes up when an older version of Rosoom could
/// not read them. Every version reads those of all older ones.
const KIND: Kind = Kind {
    extension: "drawio",
    format: 1,
};
/// Between two looks at whether there is something to copy.
const ROUND: Duration = Duration::from_secs(2);
/// The diagram is cloned on the window's thread, so a copy waits for a pause in the work,
/// but not for more than this many rounds.
const ROUNDS_WITHOUT_PAUSE: u32 = 10;
/// For the last copy, when the window ended by itself.
const AT_THE_END: Duration = Duration::from_secs(10);

thread_local! {
    static FOLDER: RefCell<Option<Option<PathBuf>>> = const { RefCell::new(None) };
}

/// Keep copies of unsaved work in this folder, for the windows that open after this. With
/// `None` there is no place for them, and the window says so. A host that never calls this
/// gets no copies.
pub fn keep_unsaved_work_in(folder: Option<PathBuf>) {
    FOLDER.set(Some(folder));
}

/// The window is gone. If it was closed, its work is saved or discarded. If it ended by
/// itself, as when a desktop on Linux takes the display away, the work gets its last copy.
pub fn keep_last_copy(ui: &EditorWindow) {
    if !ui.invoke_keep_now(AT_THE_END.as_millis() as i64) {
        tracing::warn!("the window ended without a copy of the last changes");
    }
}

/// Something to tell once nothing else is said or asked.
enum Notice {
    /// A copy that only a newer version of the app can read.
    Newer,
    NoCopy(Failure),
}

#[derive(Default)]
pub(super) struct Copies {
    folder: Option<PathBuf>,
    recovery: Option<Recovery>,
    found: Found,
    timer: slint::Timer,
    /// The edits at the last look, and how many looks they have been put off.
    seen: Option<(Edits, u32)>,
    /// The window closes for an update, and its changes are saved or may go.
    let_go: bool,
    notices: VecDeque<Notice>,
    warned: bool,
    /// Of the file as it was opened or saved last.
    stamp: Option<String>,
    /// What the file has, and the copy that was restored has not.
    missing: Vec<Loss>,
    /// The window was closed, and its changes are saved or discarded.
    closed: bool,
    /// Something typed could not be used when the window was asked to close.
    refused: bool,
    /// The copy for the end of the session brought something typed into the drawing. The
    /// question that comes next says so.
    brought: bool,
}

impl Copies {
    /// The work that was here is saved or discarded, and the window goes on with another
    /// document. `stamp` is that of its file.
    pub(super) fn other_document(&mut self, stamp: Option<String>) {
        if let Some(recovery) = &mut self.recovery {
            recovery.clear();
        }
        self.seen = None;
        self.missing.clear();
        self.stamp = stamp;
    }

    /// See what is left of `file`, or of every document for a window without one.
    fn look_for(&mut self, file: Option<&Path>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        // What this window held is free again first.
        self.found = Found::default();
        self.found = recovery::found(&folder, KIND);
        self.found.only_of(file);
        let own = file.and_then(Path::file_name);
        let own = own.map(|name| name.to_string_lossy());
        let newer = &self.found.newer;
        if own.map_or(!newer.is_empty(), |own| newer.iter().any(|n| *n == own)) {
            self.notices.push_back(Notice::Newer);
        }
    }
}

pub(super) fn install(
    ui: &EditorWindow,
    state: &Rc<RefCell<Editor>>,
    catalog: &cloud_window::SharedCatalog,
    updates: &Rc<Option<crate::update::UpdateHandle>>,
) {
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_keep_now(move |left| {
        let Some(ui) = weak.upgrade() else {
            return true;
        };
        // This can come in the middle of a command. The last copy has to do then.
        let Ok(mut s) = shared.try_borrow_mut() else {
            return false;
        };
        // An update has asked about the changes already, and so has a window that was closed.
        if s.copies.closed || s.work_may_go(&ui) {
            return true;
        }
        let brought = s.take_brought();
        drop(s);
        let start = Instant::now();
        // What is typed belongs to the work. What cannot be used is missing.
        let can_type = !ui.get_view_only() && !ui.get_update_installing();
        let typed = !can_type || {
            let is_usable = ui.invoke_settle_windows();
            ui.invoke_flush_composition() && is_usable
        };
        let left = Duration::from_millis(left.try_into().unwrap_or_default());
        let left = left.saturating_sub(start.elapsed());
        let mut s = shared.borrow_mut();
        s.tell_refused(!typed);
        if !ui.get_confirm_close() {
            s.copies.brought = brought || ui.get_brought_in();
        }
        let copy_start = Instant::now();
        let kept = s.copy_now(&ui, left);
        let words_left = left.saturating_sub(copy_start.elapsed());
        let words_kept = s.spelling.keep_words(words_left).is_ok();
        kept && typed && words_kept
    });
    let shared = state.clone();
    ui.on_has_unsaved(move || {
        // In the middle of a command nobody can tell.
        shared
            .try_borrow()
            .map_or(true, |s| s.copies.refused || s.has_unsaved_work())
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_tell_offer(move || {
        if let (Some(ui), Ok(s)) = (weak.upgrade(), shared.try_borrow()) {
            s.tell_offer(&ui);
        }
    });
    let shared = state.clone();
    ui.on_let_work_go(move || {
        let mut s = shared.borrow_mut();
        s.copies.let_go = true;
        s.drop_unsaved_copy();
    });
    let weak = ui.as_weak();
    let (shared, catalog, updates) = (state.clone(), catalog.clone(), updates.clone());
    ui.on_answer_offer(move |answer| {
        let Some(ui) = weak.upgrade() else { return };
        if answer_offer(&ui, &shared, answer) {
            let has_sets = catalog.lock().unwrap().has_sets();
            if has_sets {
                ui.invoke_apply_cloud_art();
            }
            let file = shared.borrow().current_file.clone();
            if let (Some(updates), Some(file)) = (updates.as_ref(), file) {
                updates.opened(&file);
            }
        }
        offer(&ui, &shared);
    });
    let Some(folder) = FOLDER.with_borrow(Clone::clone) else {
        return;
    };
    state.borrow_mut().start_copies(folder);
    offer(ui, state);
    let weak = ui.as_weak();
    let shared = Rc::downgrade(state);
    let look = move || {
        if let (Some(ui), Some(state)) = (weak.upgrade(), shared.upgrade()) {
            look_at_copies(&ui, &state);
        }
    };
    let s = state.borrow();
    s.copies
        .timer
        .start(slint::TimerMode::Repeated, ROUND, look);
}

/// One round: copy what is new, and say or offer what waits.
fn look_at_copies(ui: &EditorWindow, state: &Rc<RefCell<Editor>>) {
    // A dialog of the system can run this in the middle of a command.
    let Ok(mut s) = state.try_borrow_mut() else {
        return;
    };
    if s.work_may_go(ui) {
        return;
    }
    if s.has_unsaved_work() {
        s.copy_after_pause(ui);
    } else {
        s.drop_needless_copy();
    }
    drop(s);
    offer(ui, state);
    tell_notice(ui, state);
}

/// The window shows another file now. Offer what is left of that one.
pub(super) fn look_for_file(ui: &EditorWindow, state: &Rc<RefCell<Editor>>) {
    let mut s = state.borrow_mut();
    let file = s.current_file.clone();
    s.copies.look_for(file.as_deref());
    drop(s);
    offer(ui, state);
}

/// Offer the first copy that was found, as soon as nothing else is asked. Not over work: it
/// is restored in this window.
fn offer(ui: &EditorWindow, state: &Rc<RefCell<Editor>>) {
    let found = {
        let s = state.borrow();
        // A picture that is being cropped is work too.
        s.tell_offer(ui) && !s.has_unsaved_work()
    };
    if found && ui.get_nothing_asked() && !ui.get_dirty() {
        ui.invoke_offer_work();
    }
}

fn losses(lost: Option<&[String]>) -> Vec<Loss> {
    let names = lost.unwrap_or_default().iter();
    names.map(|name| Loss::named(name)).collect()
}

/// Whether the window shows restored work after this.
fn answer_offer(
    ui: &EditorWindow,
    state: &Rc<RefCell<Editor>>,
    answer: crate::RecoveredAnswer,
) -> bool {
    if state.borrow().copies.found.offers.is_empty() {
        return false;
    }
    let restored = answer == crate::RecoveredAnswer::Restore && restore(ui, state);
    let mut s = state.borrow_mut();
    if restored {
        // The others wait for the next start.
        s.copies.found.offers.clear();
        return true;
    }
    let found = s.copies.found.offers.remove(0);
    drop(s);
    match answer {
        // The copy stays for the next start.
        crate::RecoveredAnswer::Restore => ui.set_error(unread(ui.get_rtl()).into()),
        crate::RecoveredAnswer::Later => {}
        crate::RecoveredAnswer::Delete => found.discard(),
    }
    false
}

/// Show the work on offer in this window, as unsaved changes of its file.
fn restore(ui: &EditorWindow, state: &Rc<RefCell<Editor>>) -> bool {
    let mut s = state.borrow_mut();
    let Some(found) = s.copies.found.offers.first() else {
        return false;
    };
    let About { path, stamp, more } = found.about.clone();
    let missing = losses(found.lost.as_deref());
    // Those of the drawing that is open until now. Reading a file finds its own.
    rosoom_core::edit::forget_routes();
    let shown = found
        .read()
        .map_err(Into::into)
        .and_then(|bytes| copy::open(&bytes))
        .and_then(|mut session| {
            session.mark_unsaved();
            replace_document(ui, &mut s, session, None, path.as_deref())
        });
    if let Err(error) = shown {
        tracing::warn!(
            error = format!("{error:#}"),
            "a copy of unsaved work could not be shown"
        );
        return false;
    }
    let found = s.copies.found.offers.remove(0);
    s.saving = match &path {
        Some(path) => saving::Saving::restored(path, stamp.as_deref()),
        None => Default::default(),
    };
    s.copies.stamp = stamp;
    s.copies.missing = missing;
    s.tell_losses(ui);
    s.copies.recovery = Some(found.adopt());
    let unshown = s.copies.missing.contains(&Loss::Unshown);
    let own = |file: &Path| saving::replaceable(file) && !(unshown && saving::written_anew(file));
    ui.set_can_replace(path.as_deref().is_some_and(own));
    drop(s);
    ui.invoke_opened();
    crate::update::restore_view(ui, &more);
    true
}

fn tell_notice(ui: &EditorWindow, state: &Rc<RefCell<Editor>>) {
    if !ui.get_error().is_empty() || !ui.get_nothing_asked() {
        return;
    }
    let copies = &mut state.borrow_mut().copies;
    let Some(notice) = copies.notices.pop_front() else {
        return;
    };
    let rtl = ui.get_rtl();
    let text = match notice {
        Notice::Newer => recovery::newer_text(if rtl { "رسوم" } else { "Rosoom" }, rtl),
        Notice::NoCopy(failure) => {
            if let Failure::Document(reason) = &failure {
                tracing::warn!(%reason, "no copy of unsaved work");
            }
            let folder = copies.folder.as_deref();
            no_copy(folder.filter(|_| failure == Failure::Folder), rtl)
        }
    };
    ui.set_error(text.into());
}

impl Editor {
    /// What is on offer, in the language of the window. Whether there is anything.
    fn tell_offer(&self, ui: &EditorWindow) -> bool {
        let Some(found) = self.copies.found.offers.first() else {
            return false;
        };
        let rtl = ui.get_rtl();
        ui.set_offer_name(found.name("").into());
        ui.set_offer_when(when_and_where(found, rtl).into());
        ui.set_offer_note(copy::message(&losses(found.lost.as_deref()), rtl).into());
        true
    }

    fn start_copies(&mut self, folder: Option<PathBuf>) {
        let copies = &mut self.copies;
        copies.recovery = folder
            .as_deref()
            .and_then(|folder| Recovery::start(folder, KIND));
        copies.folder = folder;
        if copies.recovery.is_none() {
            copies.warned = true;
            copies.notices.push_back(Notice::NoCopy(Failure::Folder));
        }
        copies.look_for(self.current_file.as_deref());
    }

    /// A number for what is typed and not in the drawing yet, or 0 if nothing is: a label on
    /// a connector or in a cell, the fields of the panel, and a picture being cropped.
    fn typed_state(&self) -> u64 {
        let (label, crop) = (self.unwritten(), self.crop_state());
        if label.is_none() && crop.is_none() && self.pending.is_empty() {
            return 0;
        }
        let mut hasher = DefaultHasher::new();
        (self.page, label, crop).hash(&mut hasher);
        for edit in &self.pending {
            (edit.origin, edit.field as i32, edit.value.as_str()).hash(&mut hasher);
        }
        hasher.finish().max(1)
    }

    pub(super) fn tell_refused(&mut self, is_refused: bool) {
        self.copies.refused = is_refused;
    }

    pub(super) fn take_brought(&mut self) -> bool {
        std::mem::take(&mut self.copies.brought)
    }

    /// Something would be lost if the window went away now.
    fn has_unsaved_work(&self) -> bool {
        self.session.is_dirty() || self.typed_state() != 0
    }

    fn edits(&self) -> Edits {
        (self.session.revision(), self.typed_state())
    }

    /// The diagram as it would be with what is typed. In the window that stays typed.
    fn session_for_copy(&self) -> DiagramSession {
        let session = self.session.without_history();
        if self.typed_state() == 0 {
            return session;
        }
        // Another editor puts it in, so that this one keeps its cursor and what it has drawn.
        let mut other = Self::new(session, None, None, self.current_file.clone());
        other.page = self.page;
        other.cursor = self.cursor.clone();
        other.pending.clone_from(&self.pending);
        other.rtl = self.rtl;
        if let Err(error) = other.flush() {
            tracing::info!(%error, "something that is typed is not in the copy");
        }
        other.session.without_history()
    }

    fn about_work(&self, ui: &EditorWindow) -> About {
        About {
            path: (self.current_file.as_deref()).and_then(|path| std::path::absolute(path).ok()),
            stamp: self.copies.stamp.clone(),
            more: crate::update::view_of(ui),
        }
    }

    /// Everything a copy needs, for another thread to write it.
    fn copy_maker(&self) -> impl FnOnce() -> std::result::Result<Made, String> + Send + use<> {
        let session = self.session_for_copy();
        let mut lost = self.copies.missing.clone();
        if self.saving.formatting_lost(&session) {
            lost.push(Loss::Formatting);
        }
        move || {
            let copy = copy::write(&session).map_err(|error| format!("{error:#}"))?;
            lost.extend(copy.lost());
            lost.sort_unstable();
            lost.dedup();
            let names = lost.iter().map(|loss| loss.name().to_owned());
            Ok(Made {
                bytes: copy.bytes,
                lost: (!lost.is_empty()).then(|| names.collect()),
            })
        }
    }

    /// Whether the window closes for an update, with nothing to keep. An update that was
    /// called off gives the window back.
    fn work_may_go(&mut self, ui: &EditorWindow) -> bool {
        self.copies.let_go &= ui.get_update_installing();
        self.copies.let_go
    }

    fn copy_after_pause(&mut self, ui: &EditorWindow) {
        let edits = self.edits();
        let Some(mut recovery) = self.copies.recovery.take() else {
            return;
        };
        match recovery.failed() {
            // One that fails after this is told again.
            None => self.copies.warned = false,
            Some(failure) if !self.copies.warned => {
                self.copies.warned = true;
                self.copies.notices.push_back(Notice::NoCopy(failure));
            }
            Some(_) => {}
        }
        if recovery.is_due(edits) {
            let put_off = match self.copies.seen {
                Some((seen, _)) if seen == edits => ROUNDS_WITHOUT_PAUSE,
                Some((_, rounds)) => rounds + 1,
                None => 0,
            };
            if put_off >= ROUNDS_WITHOUT_PAUSE {
                recovery.copy(edits, self.about_work(ui), || self.copy_maker());
                self.copies.seen = None;
            } else {
                self.copies.seen = Some((edits, put_off));
            }
        }
        self.copies.recovery = Some(recovery);
    }

    /// The session ends. Whether nothing is missing in the copy when this returns, after no
    /// longer than `left`.
    fn copy_now(&mut self, ui: &EditorWindow, left: Duration) -> bool {
        if self.work_may_go(ui) || !self.has_unsaved_work() {
            return true;
        }
        let Some(mut recovery) = self.copies.recovery.take() else {
            return false;
        };
        let (edits, about) = (self.edits(), self.about_work(ui));
        let kept = recovery.copy_now(edits, about, left, || self.copy_maker());
        tracing::info!(kept, "the session ends with unsaved work");
        self.copies.recovery = Some(recovery);
        kept
    }

    /// The work is saved, or undone to what is saved.
    pub(super) fn drop_needless_copy(&mut self) {
        if self.has_unsaved_work() {
            return;
        }
        if let Some(recovery) = self.copies.recovery.as_mut().filter(|r| r.is_kept()) {
            recovery.clear();
        }
        self.copies.seen = None;
    }

    /// The work is saved, or not wanted, and the window goes. A copy that is being written
    /// ends first, so that the end of the app does not leave it behind.
    fn drop_unsaved_copy(&mut self) {
        if let Some(recovery) = &mut self.copies.recovery {
            recovery.clear();
            recovery.finish();
        }
    }

    /// The window is closed, and its changes are saved or discarded.
    pub(super) fn close_copies(&mut self) {
        self.copies.closed = true;
        self.copies.timer.stop();
        self.drop_unsaved_copy();
        self.spelling.keep_last();
    }

    /// The work is in its file, which has these bytes now, and nothing of it is missing.
    pub(super) fn is_in_file(&mut self, stamp: String) {
        self.copies.stamp = Some(stamp);
        self.copies.missing.clear();
        // What was brought in is in the file too, and no news any more.
        self.copies.brought = false;
        self.drop_needless_copy();
    }

    /// What the file has and the copy that was restored had not.
    pub(super) fn missing(&self) -> &[Loss] {
        &self.copies.missing
    }
}

/// The age of a copy, and the folder of its file: files in two folders can have the same
/// name.
fn when_and_where(found: &Recovered, arabic: bool) -> String {
    let ago = recovery::ago(found.when, arabic);
    let path = found.about.path.as_deref();
    let folder = path.and_then(Path::parent).map(Path::to_string_lossy);
    // What could turn the text around it is left out.
    let turns = |c: char| {
        let marks = ['\u{61c}', '\u{200e}', '\u{200f}'];
        let ranges = ['\u{202a}'..='\u{202e}', '\u{2066}'..='\u{2069}'];
        c.is_control() || marks.contains(&c) || ranges.iter().any(|range| range.contains(&c))
    };
    let folder: String = folder
        .iter()
        .flat_map(|f| f.chars())
        .filter(|c| !turns(*c))
        .collect();
    if folder.is_empty() {
        return ago;
    }
    let word = if arabic { "المجلد" } else { "Folder" };
    format!("{ago} · {word}: \u{2068}{folder}\u{2069}")
}

fn unread(rtl: bool) -> &'static str {
    if rtl {
        "تعذّرت استعادة العمل. ما زالت النسخة محفوظة، وسيعرضها رسوم من جديد عند تشغيله."
    } else {
        "The work could not be restored. The copy is still there, and Rosoom offers it again at the next start."
    }
}

/// Unsaved work has no copy: this folder cannot be written, or the diagram cannot.
fn no_copy(folder: Option<&Path>, rtl: bool) -> String {
    let because = match (folder, rtl) {
        (Some(folder), false) => format!(
            "because the recovery folder cannot be written to: \u{2066}{}\u{2069}",
            folder.display()
        ),
        (Some(folder), true) => format!(
            "لأن مجلد النسخ الاحتياطية لا يقبل الكتابة: \u{2066}{}\u{2069}",
            folder.display()
        ),
        (None, false) => "because it cannot be written now".into(),
        (None, true) => "لأنه لا يمكن كتابته الآن".into(),
    };
    if rtl {
        format!("لا يمكن الاحتفاظ بنسخة احتياطية من هذا المخطط، {because}. احفظ عملك كثيرًا.")
    } else {
        format!("No recovery copy can be kept of this diagram, {because}. Save your work often.")
    }
}
