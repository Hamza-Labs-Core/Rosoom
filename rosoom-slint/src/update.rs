// SPDX-License-Identifier: MPL-2.0
//! Rosoom document and Slint bindings for the shared self-updater.
use crate::{EditorWindow, UpdatePhase};
use maktab_kit::update::{
    AuthenticodePolicy, InstallMode, Lang, UpdateConfig, UpdateController, UpdateError, UpdateHost,
    UpdatePhase as Phase, UpdateView, decode_hex, peers::Answer, reopen, verifying_key_from_bytes,
};
pub use maktab_kit::update::{InstallDirSafety, path_is_inside_dir, scan_install_dir_safety};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Committed Ed25519 public verification key for `Hamza-Labs-Core/Rosoom` releases.
pub const RELEASE_PUB_HEX: &str = include_str!("../../packaging/release.pub");

/// GitHub repository slug hosting signed `release.json` feeds and installers.
pub const GITHUB_REPO: &str = "Hamza-Labs-Core/Rosoom";

/// Delay before the initial silent background check after startup.
pub const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(5);

fn log_update_event(log_file: Option<&Path>, level: &str, event: &str) {
    match level {
        "ERROR" => tracing::error!(event, "rosoom::update"),
        "WARN" => tracing::warn!(event, "rosoom::update"),
        "DEBUG" => tracing::debug!(event, "rosoom::update"),
        _ => tracing::info!(event, "rosoom::update"),
    }
    let Some(path) = log_file else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    if let Ok(mut file) = opts.open(path) {
        let _ = writeln!(file, "{ts} [{level}] rosoom.{event}");
    }
}

/// Decodes and validates the 64-hex Ed25519 release public key.
pub fn parse_release_public_key(hex: &str) -> Result<[u8; 32], UpdateError> {
    let bytes = decode_hex::<32>(hex.trim())?;
    let _ = verifying_key_from_bytes(&bytes)?;
    Ok(bytes)
}

/// Builds the production [`UpdateConfig`] for Rosoom with the embedded Ed25519
/// public key and strict Windows Authenticode verification.
pub fn default_update_config() -> Result<UpdateConfig, UpdateError> {
    build_update_config(env!("CARGO_PKG_VERSION"), RELEASE_PUB_HEX)
}

/// Builds an [`UpdateConfig`] for Rosoom from an explicit version and hex public key.
pub fn build_update_config(
    current_version: &str,
    release_pub_hex: &str,
) -> Result<UpdateConfig, UpdateError> {
    let verifying_key = parse_release_public_key(release_pub_hex)?;
    let mut config = UpdateConfig::for_github_repo(
        "Rosoom",
        "رسوم",
        current_version,
        GITHUB_REPO,
        verifying_key,
    )?;
    config.authenticode_policy = AuthenticodePolicy::RequireValid;
    Ok(config)
}

/// Resolves `path` against the current working directory if relative.
pub fn resolve_against_cwd(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    }
}

/// Returns whether `exe` resides inside `install_dir`.
pub fn is_installed_executable(exe: &Path, install_dir: &Path) -> bool {
    path_is_inside_dir(exe, install_dir)
}

fn current_exe_is_installed(install_dir: &Path) -> bool {
    std::env::current_exe()
        .ok()
        .is_some_and(|exe| is_installed_executable(&exe, install_dir))
}

/// Returns a safe absolute user documents directory that never lands inside
/// `install_dir` (when provided).
pub fn default_user_documents_dir(install_dir: Option<&Path>) -> PathBuf {
    let safe = |dir: &Path| {
        dir.is_absolute() && !install_dir.is_some_and(|managed| path_is_inside_dir(dir, managed))
    };
    let mut candidates = Vec::new();
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            candidates.push(profile.join("Documents"));
            candidates.push(profile);
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            candidates.push(home.join("Documents"));
            candidates.push(home);
        }
    }
    for dir in candidates {
        if safe(&dir) && (dir.is_dir() || dir.parent().is_some_and(Path::is_dir)) {
            return dir;
        }
    }
    let tmp = std::env::temp_dir();
    if safe(&tmp) {
        return tmp;
    }
    tmp.join("rosoom-documents")
}

/// Returns a safe absolute default path for the Save As / Export dialog so new
/// or blank diagrams never default to a relative path inside the install dir.
pub fn default_document_path(
    exporting: bool,
    current_file: Option<&Path>,
    install_dir: Option<&Path>,
) -> PathBuf {
    let name = if exporting {
        // A copy has the name of the drawing: orders.drawio, orders.svg.
        let own = current_file.and_then(Path::file_stem);
        let own = own.map(|name| name.to_string_lossy().into_owned());
        let own = own.map(|name| match name.strip_suffix(".drawio") {
            Some(name) => name.to_owned(),
            None => name,
        });
        let own = own.filter(|name| !name.is_empty());
        format!("{}.svg", own.as_deref().unwrap_or("diagram"))
    } else if current_file.and_then(Path::extension).is_some_and(|ext| {
        ["odg", "fodg", "vsd"]
            .iter()
            .any(|own| ext.eq_ignore_ascii_case(own))
    }) && let Some(stem) = current_file
        .and_then(Path::file_stem)
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
    {
        format!("{stem}.drawio")
    } else {
        "diagram.drawio".to_owned()
    };
    if let Some(file) = current_file {
        let resolved = resolve_against_cwd(file);
        if let Some(parent) = resolved.parent()
            && parent.is_absolute()
            && !install_dir.is_some_and(|managed| path_is_inside_dir(parent, managed))
        {
            return parent.join(name);
        }
    }
    default_user_documents_dir(install_dir).join(name)
}

/// Bilingual notice when a user attempts to save or export inside the managed
/// installation directory.
pub fn install_dir_save_error(rtl: bool) -> &'static str {
    if rtl {
        "لا يمكن الحفظ داخل مجلد تثبيت «رسوم». اختر مجلدًا آخر."
    } else {
        "Cannot save inside the Rosoom installation folder. Choose another folder."
    }
}

fn relaunch_failed_after_replacement_message(lang: Lang) -> String {
    match lang {
        Lang::Ar => {
            "ثُبّت التحديث، لكن تعذّرت إعادة تشغيل التطبيق تلقائيًا. أغلقه وأعد فتحه.".to_owned()
        }
        Lang::En => {
            "The update was installed, but Rosoom could not restart automatically. Close and reopen Rosoom."
                .to_owned()
        }
    }
}

fn slint_phase(phase: Phase) -> UpdatePhase {
    match phase {
        Phase::Idle => UpdatePhase::Idle,
        Phase::Checking => UpdatePhase::Checking,
        Phase::Downloading => UpdatePhase::Downloading,
        Phase::Latest => UpdatePhase::Latest,
        Phase::Available => UpdatePhase::Available,
        Phase::Paused => UpdatePhase::Paused,
        Phase::Blocked => UpdatePhase::Blocked,
        Phase::Waiting => UpdatePhase::Waiting,
        Phase::Closing => UpdatePhase::Closing,
        Phase::Failed => UpdatePhase::Failed,

        // Only Dismiss is available after an in-place replacement.
        Phase::RelaunchFailed => UpdatePhase::Latest,
    }
}

trait DiagramWindow {
    fn is_dirty(&self) -> bool;
    fn has_open_dialog(&self) -> bool;
    fn has_save_dialog(&self) -> bool;
    /// Where the user is in the diagram, for [`restore_view`].
    fn view(&self) -> String;
    /// The changes are saved or may go: they need no recovery copy.
    fn let_work_go(&self);
    /// What is changed in the window with the data or the style belongs to the diagram. False
    /// when it cannot be used, and that window says why.
    fn settle_windows(&self) -> bool;
    fn show_save_question(&self);
    fn come_forward(&self);
    fn hide_save_question(&self);
    fn flush_before_update(&self) -> bool;
    fn restore_focus(&self);
}
impl DiagramWindow for EditorWindow {
    fn is_dirty(&self) -> bool {
        self.get_dirty()
    }
    fn has_open_dialog(&self) -> bool {
        self.get_dialog_open()
            || self.get_confirm_close()
            || self.get_asking()
            || !self.get_save_warning().is_empty()
    }
    fn has_save_dialog(&self) -> bool {
        self.get_dialog_open()
    }
    fn view(&self) -> String {
        format!(
            "{} {} {} {} {} {} {}{SHARED}",
            self.get_page(),
            self.get_zoom(),
            self.get_pan_x(),
            self.get_pan_y(),
            self.get_dark(),
            self.get_rtl(),
            self.get_page_white()
        )
    }
    fn let_work_go(&self) {
        self.invoke_let_work_go();
    }
    fn settle_windows(&self) -> bool {
        self.invoke_settle_windows()
    }
    fn show_save_question(&self) {
        self.invoke_ask_unsaved(true);
        self.come_forward();
    }
    fn come_forward(&self) {
        // The user is in another window of the app.
        use slint::winit_030::{WinitWindowAccessor, winit::window::UserAttentionType};
        self.window().with_winit_window(|window| {
            window.set_minimized(false);
            window.focus_window();
            window.request_user_attention(Some(UserAttentionType::Informational));
        });
    }
    fn hide_save_question(&self) {
        if self.get_asking_update() {
            self.set_asking_update(false);
            if self.get_confirm_close() {
                self.set_confirm_close(false);
                self.invoke_focus_again();
            }
        }
    }
    fn flush_before_update(&self) -> bool {
        // An idle print window makes room for the question.
        crate::editor::print_window::dismiss(self);
        self.invoke_flush_composition()
    }
    fn restore_focus(&self) {
        // Not out of a field: Save may have sent the user back to a value that
        // it could not take.
        if !self.get_has_inline_focus() {
            self.invoke_focus_editor();
        }
    }
}

/// What the updater needs to know about the document of a window.
pub(crate) struct HostGuards {
    pub(crate) current_file: Box<dyn Fn() -> Option<PathBuf>>,
    pub(crate) has_unsaved_changes: Box<dyn Fn() -> bool>,
    /// A shape is being dragged, or a job is on its way to the printer or a
    /// PDF to its file: the update waits without a question.
    pub(crate) is_busy: Box<dyn Fn() -> bool>,
}

/// An update waits for this window's answer.
struct Asked {
    answer: Answer,
    /// The user has been asked about unsaved changes.
    question: bool,
}

struct Session {
    window: slint::Weak<EditorWindow>,
    guards: HostGuards,
    config: UpdateConfig,
    installing_flag: Arc<AtomicBool>,
    initiating: Cell<bool>,
    pending_close: RefCell<Option<UpdateView>>,
    asked: RefCell<Option<Asked>>,
    asked_timer: slint::Timer,
}

struct Host(Rc<Session>);
impl UpdateHost for Host {
    fn language(&self) -> Lang {
        Lang::from_rtl(self.0.window.upgrade().is_some_and(|ui| ui.get_rtl()))
    }

    fn render(&self, view: UpdateView) {
        let s = &self.0;
        let Some(ui) = s.window.upgrade() else { return };
        // Kit sends Closing before asking a peer to save. Keep its current
        // banner until it agrees, since it can still refuse or keep editing.
        if view.phase == Phase::Closing
            && !s.initiating.get()
            && !s.installing_flag.load(Ordering::SeqCst)
        {
            s.pending_close.replace(Some(view));
            return;
        }
        s.show_banner(&ui, view);
    }

    fn prepare(&self, answer: Answer) {
        let s = &self.0;
        *s.asked.borrow_mut() = Some(Asked {
            answer,
            question: false,
        });
        s.consider();
        if s.asked.borrow().is_some() {
            let weak = Rc::downgrade(s);
            s.asked_timer.start(
                slint::TimerMode::Repeated,
                Duration::from_millis(100),
                move || {
                    if let Some(s) = weak.upgrade() {
                        s.consider();
                    }
                },
            );
        }
    }

    fn release(&self) {
        self.0.refuse_update();
        self.0.freeze(false);
    }

    fn exit(&self) {
        self.0.log("INFO", "handoff_succeeded");
        if let Some(ui) = self.0.window.upgrade() {
            let _ = ui.hide();
        }
        let _ = slint::quit_event_loop();
    }
}

impl Session {
    fn show_banner(&self, ui: &EditorWindow, view: UpdateView) {
        let lang = Lang::from_rtl(ui.get_rtl());
        let stopped = !view.installing && self.initiating.replace(false);
        let mut phase = slint_phase(view.phase);
        let mut message = view.message;
        if view.phase == Phase::RelaunchFailed {
            message = relaunch_failed_after_replacement_message(lang);
        } else if view.phase == Phase::Failed
            && !view.version.is_empty()
            && message == UpdateError::LaunchFailed(String::new()).message(lang)
        {
            // Windows setup could not launch and the original process can retry.
            phase = UpdatePhase::RelaunchFailed;
            message = self
                .config
                .format_status(&maktab_kit::update::StatusState::RelaunchFailed, lang);
        }
        ui.set_update_phase(phase);
        ui.set_update_message(message.into());
        ui.set_update_version(if phase == UpdatePhase::Available {
            view.version.into()
        } else {
            Default::default()
        });
        ui.set_update_busy(view.busy && !matches!(view.phase, Phase::Idle | Phase::RelaunchFailed));
        if stopped {
            self.log("WARN", "handoff_stopped");
            if !ui.has_open_dialog() {
                ui.restore_focus();
            }
        }
    }

    fn log(&self, level: &str, event: &str) {
        log_update_event(self.config.log_file.as_deref(), level, event);
    }
    /// Answer the update as soon as the diagram is saved or the user decided.
    fn consider(&self) {
        let Some(ui) = self.window.upgrade() else {
            return;
        };
        let Some(asked_before) = self.asked.borrow().as_ref().map(|a| a.question) else {
            self.asked_timer.stop();
            return;
        };
        let waiting = asked_before && ui.has_open_dialog();
        if waiting || (self.guards.is_busy)() {
            return;
        }
        if !asked_before && !ui.settle_windows() {
            // It can be put right, and then the update starts anew.
            self.refuse_update();
            ui.come_forward();
            return;
        }
        // Half-typed text joins the diagram first. The name in a save dialog
        // is no part of it. After the answer, what is still unsaved stays so:
        // Save has already said which value it could not take.
        let flushed =
            !(asked_before && ui.is_dirty()) && (ui.flush_before_update() || ui.has_save_dialog());
        if flushed && !ui.is_dirty() && !(self.guards.has_unsaved_changes)() {
            self.agree_to_update();
        } else if asked_before {
            self.refuse_update();
        } else {
            if let Some(asked) = self.asked.borrow_mut().as_mut() {
                asked.question = true;
            }
            ui.show_save_question();
        }
    }

    /// The window may close. Its diagram comes back as it is on disk.
    fn agree_to_update(&self) {
        let Some(ui) = self.window.upgrade() else {
            return;
        };
        if let Some(asked) = self.asked.take() {
            self.asked_timer.stop();
            ui.hide_save_question();
            ui.let_work_go();
            self.freeze(true);
            if let Some(view) = self.pending_close.take() {
                self.show_banner(&ui, view);
            }
            let document = (self.guards.current_file)().map(|file| (file, ui.view()));
            asked.answer.ready(document);
        }
    }

    /// The user cancelled, or the update ended while the question was open.
    fn refuse_update(&self) {
        self.pending_close.take();
        self.asked_timer.stop();
        if let Some(asked) = self.asked.take() {
            asked.answer.refuse();
            if let Some(ui) = self.window.upgrade() {
                ui.hide_save_question();
            }
        }
    }

    fn freeze(&self, frozen: bool) {
        self.installing_flag.store(frozen, Ordering::SeqCst);
        if let Some(ui) = self.window.upgrade() {
            ui.set_update_installing(frozen);
        }
    }
}

/// Commands exercised by the editor's scripted integration tests.
#[doc(hidden)]
pub enum Action {
    Check,
    Install,
    Dismiss,
    Refresh,
    Poll,
}
#[doc(hidden)]
pub type Driver = Box<dyn Fn(Action)>;
type ActiveDriver = Rc<dyn Fn(Action)>;
#[doc(hidden)]
pub type UpdateBackend = Box<dyn FnOnce(UpdateConfig, Rc<dyn UpdateHost>) -> Driver>;

#[derive(Clone)]
pub(crate) struct UpdateHandle(Rc<Binding>);
struct Binding {
    session: Rc<Session>,
    driver: RefCell<Option<ActiveDriver>>,
    timer: slint::Timer,
}

impl UpdateHandle {
    fn phase(&self) -> Option<UpdatePhase> {
        self.0
            .session
            .window
            .upgrade()
            .map(|ui| ui.get_update_phase())
    }

    fn send(&self, action: Action) {
        // A save dialog can re-enter the event loop and close this window.
        let driver = self.0.driver.borrow().clone();
        if let Some(driver) = driver {
            driver(action);
        }
    }
    pub(crate) fn refresh_language(&self) {
        self.send(Action::Refresh);
    }
    pub(crate) fn shutdown(&self) {
        self.0.timer.stop();
        self.0.session.refuse_update();
        self.0.driver.take();
    }
    pub(crate) fn may_close(&self) -> bool {
        let s = &self.0.session;
        s.refuse_update();
        !s.installing_flag.load(Ordering::SeqCst)
            || !s.initiating.get() && !(s.guards.has_unsaved_changes)()
    }
    pub(crate) fn discard_for_update(&self) {
        self.0.session.agree_to_update();
    }
    pub(crate) fn opened(&self, file: &Path) {
        reopen::opened(&self.0.session.config, file);
    }
    fn check(&self) {
        let s = &self.0.session;
        if s.initiating.get() || s.installing_flag.load(Ordering::SeqCst) {
            s.log("INFO", "manual_check_rejected");
            return;
        }
        tracing::info!("manual update check requested");
        self.send(Action::Check);
    }
    fn install(&self) {
        let s = &self.0.session;
        if s.asked.borrow().is_some()
            || s.installing_flag.load(Ordering::SeqCst)
            || !s.window.upgrade().is_some_and(|ui| {
                matches!(
                    ui.get_update_phase(),
                    UpdatePhase::Available | UpdatePhase::Blocked
                )
            })
        {
            return;
        }
        s.initiating.set(true);
        s.log("INFO", "handoff_started");
        self.send(Action::Install);
    }
}

pub(crate) fn attach_editor(
    ui: &EditorWindow,
    installing_flag: Arc<AtomicBool>,
    guards: HostGuards,
    custom: Option<(UpdateConfig, Option<UpdateBackend>)>,
) -> Option<UpdateHandle> {
    let (config, backend) = match custom {
        Some(pair) => pair,
        None => (
            default_update_config()
                .inspect_err(
                    |err| tracing::warn!(%err, "could not initialize in-app updater config"),
                )
                .ok()?,
            None,
        ),
    };
    let session = Rc::new(Session {
        config: config.clone(),
        window: ui.as_weak(),
        guards,
        installing_flag,
        initiating: Cell::new(false),
        pending_close: RefCell::new(None),
        asked: RefCell::new(None),
        asked_timer: slint::Timer::default(),
    });
    let host = Host(session.clone());
    let installed = backend.is_none() && current_exe_is_installed(&config.install_dir);
    let driver: Driver = if let Some(factory) = backend {
        factory(config, Rc::new(host))
    } else {
        let controller = UpdateController::new(
            config,
            installed,
            InstallMode::Platform("rosoom".into()),
            host,
        )
        .inspect_err(|err| tracing::warn!(%err, "could not start in-app updater"))
        .ok()?;
        Box::new(move |action| match action {
            Action::Check => controller.check(),
            Action::Install => controller.install(),
            Action::Dismiss => controller.dismiss(),
            Action::Refresh => controller.refresh(),
            Action::Poll => controller.poll(),
        })
    };
    let handle = UpdateHandle(Rc::new(Binding {
        session,
        driver: RefCell::new(Some(Rc::from(driver))),
        timer: slint::Timer::default(),
    }));
    // The first poll starts the quiet check. Manual checks bypass the startup delay.
    let start = std::time::Instant::now();
    // Leave two ticks of headroom for a peer's five-second notice deadline.
    let tick = Duration::from_millis(150);
    let weak = Rc::downgrade(&handle.0);
    handle
        .0
        .timer
        .start(slint::TimerMode::Repeated, tick, move || {
            if let Some(binding) = weak.upgrade()
                && (!installed
                    || start.elapsed() + 2 * tick >= STARTUP_CHECK_DELAY
                    || binding
                        .session
                        .window
                        .upgrade()
                        .is_some_and(|ui| ui.get_update_phase() != UpdatePhase::Idle))
            {
                UpdateHandle(binding).send(Action::Poll);
            }
        });
    let h = handle.clone();
    ui.on_check_updates(move || h.check());
    let h = handle.clone();
    ui.on_retry_update(move || {
        if h.phase() == Some(UpdatePhase::Blocked) {
            h.install();
        } else {
            h.check();
        }
    });
    let h = handle.clone();
    ui.on_install_update(move || h.install());
    let h = handle.clone();
    ui.on_dismiss_update(move || {
        if h.phase() == Some(UpdatePhase::Closing) {
            h.0.session.log("INFO", "dismiss_rejected");
            return;
        }
        if matches!(
            h.phase(),
            Some(UpdatePhase::Checking | UpdatePhase::Downloading)
        ) {
            h.0.session.log("INFO", "user_cancelled_check");
        }
        h.send(Action::Dismiss);
    });
    Some(handle)
}

/// The window for a start of the app that names no file: the diagram an
/// update closed, where the user was in it, or an empty window. `failed` says
/// that some diagram did not come back.
pub fn start_window(
    window: Option<(PathBuf, String)>,
    failed: bool,
) -> anyhow::Result<EditorWindow> {
    let Some((file, view)) = window else {
        let ui = crate::editor(None)?;
        if failed {
            ui.set_error(not_reopened(None, ui.get_rtl()).into());
        }
        return Ok(ui);
    };
    match crate::editor(Some(&file)) {
        Ok(ui) => {
            restore_view(&ui, &view);
            if failed {
                ui.set_error(not_reopened(None, ui.get_rtl()).into());
            }
            Ok(ui)
        }
        Err(error) => {
            tracing::warn!(%error, "could not reopen a diagram after the update");
            let ui = crate::editor(None)?;
            // A version from before the shared settings still hands over its look.
            restore_view(&ui, &view);
            ui.set_error(not_reopened(Some(&file), ui.get_rtl()).into());
            Ok(ui)
        }
    }
}

fn not_reopened(file: Option<&Path>, rtl: bool) -> String {
    let name = file.and_then(Path::file_name).map(|n| n.to_string_lossy());
    // Isolate the name so its own direction cannot reorder the sentence.
    match (name, rtl) {
        (Some(name), true) => {
            format!("تعذّر فتح «\u{2068}{name}\u{2069}» من جديد بعد التحديث.")
        }
        (Some(name), false) => {
            format!("Could not reopen “\u{2068}{name}\u{2069}” after the update.")
        }
        (None, true) => "تعذّر فتح بعض الرسوم من جديد بعد التحديث.".into(),
        (None, false) => "Some diagrams could not be reopened after the update.".into(),
    }
}

/// In the [`DiagramWindow::view`] of every version with the shared settings.
/// There the theme and language on screen can be those of the system, which
/// nobody chose.
const SHARED: &str = " shared-settings";

/// Where the user is in the diagram, for [`restore_view`].
pub(crate) fn view_of(ui: &EditorWindow) -> String {
    ui.view()
}

/// Bring back what [`DiagramWindow::view`] saved: page, zoom and scroll position.
/// What cannot be used is left as it is. Theme, language and the white page
/// come from the shared settings, as in every start of the app. A version that
/// did not have them yet hands its own over.
pub(crate) fn restore_view(ui: &EditorWindow, view: &str) {
    let mut parts = view.split(' ');
    let mut number = || parts.next()?.parse().ok().filter(|v: &f32| v.is_finite());
    let (Some(page), Some(zoom), Some(x), Some(y)) = (number(), number(), number(), number())
    else {
        return;
    };
    let mut flag = || parts.next()?.parse::<bool>().ok();
    if !view.contains(SHARED)
        && let (Some(dark), Some(arabic)) = (flag(), flag())
    {
        crate::shared::hand_over(dark, arabic, flag().unwrap_or(false));
    }
    if page as i32 != ui.get_page() {
        ui.set_page_keeps_view(page as i32);
        ui.invoke_switch_page(page as i32);
        if ui.get_page() != page as i32 {
            ui.set_page_keeps_view(-1);
        }
    }
    // Zero fits the page to the window.
    ui.set_zoom(if zoom > 0. {
        zoom.clamp(0.0001, 1000.)
    } else {
        0.
    });
    let scroll = |v: f32| v.clamp(-1e6, 1e6);
    ui.invoke_pan_view(scroll(x), scroll(y));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_pub_decodes_to_valid_ed25519_key_and_builds_require_valid_config() {
        assert_eq!(RELEASE_PUB_HEX.trim().len(), 64);
        assert_eq!(
            RELEASE_PUB_HEX.trim(),
            "7c81a3923c8c837da1d1b7c94a1bbed2e2a97fb6e557da7fe0717cd95d35c345"
        );
        let key_bytes = parse_release_public_key(RELEASE_PUB_HEX)
            .expect("packaging/release.pub must decode to a valid 32-byte Ed25519 key");
        let verifying_key = verifying_key_from_bytes(&key_bytes)
            .expect("decoded bytes must form a valid Ed25519 VerifyingKey");
        assert_eq!(verifying_key.as_bytes(), &key_bytes);

        let cfg = build_update_config("0.1.4", RELEASE_PUB_HEX)
            .expect("UpdateConfig::for_github_repo must succeed");
        assert_eq!(cfg.app_name, "Rosoom");
        assert_eq!(cfg.app_name_ar, "رسوم");
        assert_eq!(cfg.verifying_key, key_bytes);
        assert_eq!(cfg.authenticode_policy, AuthenticodePolicy::RequireValid);
        assert_eq!(
            cfg.feed_url,
            "https://github.com/Hamza-Labs-Core/Rosoom/releases/latest/download/release.json"
        );
        assert_eq!(cfg.log_file, Some(cfg.staging_dir.join("update.log")));
    }

    #[test]
    fn path_is_inside_dir_handles_boundaries_traversal_and_safe_defaults() {
        let base = std::env::temp_dir().join(format!("rosoom-path-guard-{}", std::process::id()));
        let install = base.join("Rosoom");
        let sibling = base.join("Rosoom2");
        let _ = fs::create_dir_all(install.join("sub"));
        let _ = fs::create_dir_all(&sibling);

        assert!(path_is_inside_dir(
            &install.join("diagram.drawio"),
            &install
        ));
        assert!(path_is_inside_dir(
            &install.join("sub").join("nested.svg"),
            &install
        ));
        assert!(path_is_inside_dir(
            &sibling.join("..").join("Rosoom").join("tricky.drawio"),
            &install
        ));
        assert!(!path_is_inside_dir(
            &sibling.join("diagram.drawio"),
            &install
        ));

        // A copy is named after the drawing, beside it.
        let docs = base.join("docs");
        for (file, copy) in [
            ("orders.drawio", "orders.svg"),
            ("orders.drawio.svg", "orders.svg"),
            ("v1.2 الطلبات.drawio", "v1.2 الطلبات.svg"),
        ] {
            let copied = default_document_path(true, Some(&docs.join(file)), Some(&install));
            assert_eq!(copied, docs.join(copy));
        }
        let unnamed = default_document_path(true, None, Some(&install));
        assert_eq!(unnamed.file_name().unwrap(), "diagram.svg");

        let default_save = default_document_path(false, None, Some(&install));
        assert!(default_save.is_absolute());
        assert!(!path_is_inside_dir(&default_save, &install));

        let from_install =
            default_document_path(false, Some(&install.join("old.drawio")), Some(&install));
        assert!(from_install.is_absolute());
        assert!(!path_is_inside_dir(&from_install, &install));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn windows_in_app_handoff_args_include_quiet_wait_pid_and_relaunch() {
        use maktab_kit::update::{WindowsHandoffOptions, build_windows_setup_args_for_options};
        let opts =
            WindowsHandoffOptions::for_in_app_update(Lang::En, AuthenticodePolicy::RequireValid);
        let args = build_windows_setup_args_for_options(opts);
        assert!(args.iter().any(|a| a == "--quiet"));
        assert!(args.iter().any(|a| a == "--lang=en"));
        assert!(args.iter().any(|a| a == "--wait-pid"));
        assert!(args.iter().any(|a| a == "--relaunch"));
        assert_eq!(opts.wait_pid, Some(std::process::id()));
        assert!(!opts.wait_for_exit);
    }

    #[test]
    fn setup_preserves_odg_fodg_mxfile_and_xml_files() {
        let base =
            std::env::temp_dir().join(format!("rosoom-v092-extensions-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let install = base.join("install");
        use maktab_kit::update::owned_tree::{DEFAULT_MAX_MANIFEST_BYTES, write_manifest};
        std::fs::create_dir_all(&install).unwrap();
        std::fs::write(install.join("Rosoom.exe"), b"bin").unwrap();
        std::fs::write(install.join("Rosoom.ico"), b"icon").unwrap();
        std::fs::write(install.join("uninstall.exe"), b"uninst").unwrap();
        write_manifest(&install, DEFAULT_MAX_MANIFEST_BYTES).unwrap();

        fs::write(install.join("Rosoom.exe"), b"changed").unwrap();

        assert!(matches!(
            scan_install_dir_safety(&install),
            InstallDirSafety::ContainsUserFiles(files) if files == [install.join("Rosoom.exe")]
        ));
        // Restore the original program bytes before checking each document alone.
        fs::write(install.join("Rosoom.exe"), b"bin").unwrap();
        assert_eq!(scan_install_dir_safety(&install), InstallDirSafety::Clean);

        for ext in ["odg", "fodg", "mxfile", "xml"] {
            let file = install.join(format!("user-diagram.{ext}"));
            fs::write(&file, b"<diagram/>").unwrap();

            match scan_install_dir_safety(&install) {
                InstallDirSafety::ContainsUserFiles(files) => {
                    assert!(
                        files.iter().any(|p| p == &file),
                        "expected {file:?} in ContainsUserFiles, got {files:?}"
                    );
                }
                other => {
                    panic!(
                        "expected ContainsUserFiles for .{ext} file in install_dir, got {other:?}"
                    )
                }
            }

            fs::remove_file(&file).unwrap();
        }

        assert_eq!(scan_install_dir_safety(&install), InstallDirSafety::Clean);
        let _ = fs::remove_dir_all(&base);
    }
}
