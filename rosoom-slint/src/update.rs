// SPDX-License-Identifier: MPL-2.0
//! Signed in-app self-update controller for Rosoom, built on `maktab_kit::update`.
//!
//! Connects [`EditorWindow`] to:
//! - Manual "Check for updates" from the command field and the About dialog
//! - Quiet background scheduled checks (~5s after startup, then respecting `maktab_kit::update::Recheck`)
//! - Cooperative cancellation with generation invalidation so stale/cancelled completions never apply
//! - "Update now", which updates every open window and brings its diagram back. The windows agree
//!   through `maktab_kit::update::peers`: each one asks about its unsaved changes, and nothing closes
//!   until all of them have agreed

use crate::{EditorWindow, UpdatePhase};
use maktab_kit::update::{
    AuthenticodePolicy, Gate, Lang, RECHECK_TICK, Recheck, StagedUpdate, StatusState,
    TransferCause, TransferError, UpdateConfig, UpdateError, Updater, awake, clock, decode_hex,
    peers::{self, Answer, Handoff, Initiator, Progress, Request, Stopped},
    random_sample, recover_interrupted_install, reopen, verifying_key_from_bytes,
};
pub use maktab_kit::update::{InstallDirSafety, path_is_inside_dir, scan_install_dir_safety};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex,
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

/// Whether an update check was requested explicitly by the user or triggered
/// quietly by the background scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckKind {
    Manual,
    Background,
}

/// Action to take after a manual check request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManualCheckAction {
    /// Start a new background worker thread for a manual check.
    StartWorker,
    /// An existing quiet background check was promoted to manual; signal its
    /// `asked` flag without spawning a duplicate worker or download.
    PromotedExisting,
    /// A manual check is already in flight; ignore duplicate trigger.
    AlreadyInFlight,
    /// A staged update was previously blocked; restored `Available` without
    /// auto-installing or starting a new worker.
    RestoredAvailable,
    /// An installation handoff is currently in progress; reject check.
    BlockedInstalling,
}

/// Outcome of requesting an install handoff for the currently staged update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandoffDecision {
    /// Ask every window, then install the staged update.
    Proceed(StagedUpdate),
    /// A check or install handoff is already in progress.
    Busy,
    /// No verified staged update is currently available.
    NoStagedUpdate,
}

/// Pure UI projection applied to `UpdateBanner` on `EditorWindow`.
#[derive(Clone, Debug, PartialEq)]
pub struct BannerView {
    pub phase: UpdatePhase,
    pub message: String,
    pub version: String,
    pub busy: bool,
}

impl BannerView {
    fn hidden() -> Self {
        Self {
            phase: UpdatePhase::Idle,
            message: String::new(),
            version: String::new(),
            busy: false,
        }
    }
}

/// Injectable backend for update feed checks, downloads, and installer handoff.
///
/// Production code uses [`ProductionUpdateBackend`] backed by `maktab_kit::update::Updater`;
/// integration tests can inject deterministic, delayed, failing, or cancellable fakes
/// into the single production binding path.
pub trait UpdateBackend: Send + Sync + 'static {
    /// Checks the signed feed and downloads/verifies any newer release into staging,
    /// observing `asked` (manual promotion) and `cancelled` cooperatively.
    fn check_and_stage(
        &self,
        config: &UpdateConfig,
        asked: &AtomicBool,
        cancelled: &AtomicBool,
    ) -> Result<Option<StagedUpdate>, TransferError>;

    /// Asks every window through `initiator`, then installs `staged`. Tests
    /// call [`Initiator::update`] here with an installer of their own.
    fn install(
        &self,
        initiator: &Initiator,
        staged: &StagedUpdate,
        lang: Lang,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(Progress),
        check: &dyn Fn() -> Result<(), UpdateError>,
    ) -> Result<Handoff<()>, Stopped> {
        initiator.install(staged, lang, Path::new("rosoom"), cancel, progress, check)
    }

    /// Returns `true` if [`Self::install`] replaces the installation directory
    /// in place before restarting (macOS / Linux archive swap), or `false`
    /// when an external setup process waits for this process to exit first
    /// (Windows `maktab-setup --wait-pid`).
    fn handoff_replaces_in_place(&self) -> bool {
        false
    }
}

struct ProductionUpdateBackend;

impl UpdateBackend for ProductionUpdateBackend {
    fn check_and_stage(
        &self,
        config: &UpdateConfig,
        asked: &AtomicBool,
        cancelled: &AtomicBool,
    ) -> Result<Option<StagedUpdate>, TransferError> {
        let updater = Updater::new(config.clone());
        updater.check_and_stage_with_cancel(asked, cancelled)
    }

    fn handoff_replaces_in_place(&self) -> bool {
        cfg!(not(windows))
    }
}

fn log_update_event(log_file: Option<&Path>, level: &str, event: &str, detail: &str) {
    match level {
        "ERROR" => tracing::error!(event, detail, "rosoom::update"),
        "WARN" => tracing::warn!(event, detail, "rosoom::update"),
        "DEBUG" => tracing::debug!(event, detail, "rosoom::update"),
        _ => tracing::info!(event, detail, "rosoom::update"),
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
    let clean_detail: String = detail
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(512)
        .collect();
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    if let Ok(mut file) = opts.open(path) {
        let _ = writeln!(file, "{ts} [{level}] rosoom.{event}: {clean_detail}");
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

// Setup carries unowned entries over without following nested links.
fn unsafe_install_root(dir: &std::path::Path) -> bool {
    use maktab_kit::update::owned_tree::{is_symlink_or_reparse, normalize_root_path};
    match std::fs::symlink_metadata(normalize_root_path(dir)) {
        Ok(meta) => !meta.is_dir() || is_symlink_or_reparse(&meta),
        Err(err) => err.kind() != std::io::ErrorKind::NotFound,
    }
}

/// The last look at the install folder before it is replaced. Setup and the
/// archive both keep the user's own files in it, so those block nothing.
fn check_install_dir(install_dir: &Path) -> Result<(), UpdateError> {
    if unsafe_install_root(install_dir) {
        Err(UpdateError::UnsafePath(
            "invalid installation folder".to_owned(),
        ))
    } else {
        Ok(())
    }
}

/// Maps `maktab_kit::update::StatusState` to the Slint `UpdatePhase` enum.
pub fn status_to_phase(status: &StatusState) -> UpdatePhase {
    match status {
        StatusState::Idle => UpdatePhase::Idle,
        StatusState::Checking => UpdatePhase::Checking,
        StatusState::Downloading => UpdatePhase::Downloading,
        StatusState::Latest => UpdatePhase::Latest,
        StatusState::Available(_) => UpdatePhase::Available,
        StatusState::Paused => UpdatePhase::Paused,
        StatusState::Blocked => UpdatePhase::Blocked,
        StatusState::Waiting(_) => UpdatePhase::Waiting,
        StatusState::Closing => UpdatePhase::Closing,
        StatusState::RelaunchFailed => UpdatePhase::RelaunchFailed,
        StatusState::Failed(_) => UpdatePhase::Failed,
    }
}

/// Pure, deterministic state machine for in-app update checks, background
/// scheduling, the update of every window, and bilingual banner formatting.
#[derive(Debug)]
pub struct UpdateModel {
    config: UpdateConfig,
    recheck: Recheck,
    status: StatusState,
    /// What "Update now" waits for in this window.
    step: Option<Progress>,
    /// Why the last "Update now" in this window did not happen.
    stopped: Option<Stopped>,
    /// Another window updates the app and this one agreed to close.
    leaving: bool,
    staged: Option<StagedUpdate>,
    in_flight: Option<CheckKind>,
    downloading: bool,
    installing: bool,
    replaced_in_place: bool,
    dismissed: bool,
    dismissed_version: Option<String>,
    installed: bool,
    startup_check_pending: bool,
    lang: Lang,
    last_error: Option<UpdateError>,
}

impl UpdateModel {
    /// Creates a new [`UpdateModel`] in the idle state.
    pub fn new(config: UpdateConfig, installed: bool, lang: Lang) -> Self {
        Self {
            config,
            recheck: Recheck::new(),
            status: StatusState::Idle,
            step: None,
            stopped: None,
            leaving: false,
            staged: None,
            in_flight: None,
            downloading: false,
            installing: false,
            replaced_in_place: false,
            dismissed: false,
            dismissed_version: None,
            installed,
            startup_check_pending: installed,
            lang,
            last_error: None,
        }
    }

    /// Returns the active [`UpdateConfig`].
    pub fn config(&self) -> &UpdateConfig {
        &self.config
    }

    /// Returns the current [`StatusState`].
    pub fn status(&self) -> &StatusState {
        &self.status
    }

    /// Returns the currently staged verified update, if any.
    pub fn staged(&self) -> Option<&StagedUpdate> {
        self.staged.as_ref()
    }

    /// Returns whether an update check is currently in flight.
    pub fn in_flight(&self) -> Option<CheckKind> {
        self.in_flight
    }

    /// Returns whether an install handoff is currently in progress.
    pub fn is_installing(&self) -> bool {
        self.installing || self.status == StatusState::Closing
    }

    /// Returns whether "Update now" still waits for the windows. Once it
    /// replaces files it cannot be cancelled.
    pub fn can_cancel_install(&self) -> bool {
        self.installing && self.step != Some(Progress::Installing)
    }

    /// Returns whether this process's installation directory was already
    /// replaced in place (macOS / Linux archive swap), disabling further
    /// checks or handoffs from this superseded process.
    pub fn is_replaced_in_place(&self) -> bool {
        self.replaced_in_place
    }

    /// Returns whether the banner is blocked with a staged update ready.
    pub fn is_blocked_with_staged(&self) -> bool {
        self.status == StatusState::Blocked && self.staged.is_some()
    }

    /// Returns the planned timestamp for the next background recheck, if any.
    pub fn next_recheck(&self) -> Option<Duration> {
        self.recheck.next_check()
    }

    /// Updates the display language and re-localizes any active error message.
    /// Returns `true` if the language changed.
    pub fn set_lang(&mut self, lang: Lang) -> bool {
        if self.lang == lang {
            return false;
        }
        self.lang = lang;
        if matches!(self.status, StatusState::Failed(_))
            && let Some(err) = &self.last_error
        {
            self.status = StatusState::Failed(err.message(lang));
        }
        true
    }

    /// Projects the current state into `UpdateBanner` properties.
    pub fn banner_view(&self) -> BannerView {
        if self.leaving {
            return BannerView {
                phase: UpdatePhase::Closing,
                message: self.config.format_status(&StatusState::Closing, self.lang),
                version: String::new(),
                busy: true,
            };
        }
        if self.dismissed || self.status == StatusState::Idle {
            return BannerView::hidden();
        }
        let version = match &self.status {
            StatusState::Available(v) => v.clone(),
            _ => String::new(),
        };
        let busy = self.installing
            || self.in_flight == Some(CheckKind::Manual)
            || matches!(
                self.status,
                StatusState::Checking
                    | StatusState::Downloading
                    | StatusState::Waiting(_)
                    | StatusState::Closing
            );
        let message = match (&self.status, self.step, &self.stopped) {
            (StatusState::Closing, Some(step), _) => step.message(&self.config, self.lang),
            (StatusState::Blocked, _, Some(why)) => why.message(&self.config, self.lang),
            (StatusState::RelaunchFailed, ..) if self.replaced_in_place => {
                relaunch_failed_after_replacement_message(self.lang)
            }
            _ => self.config.format_status(&self.status, self.lang),
        };
        // The superseded process can't retry, so show a dismiss-only notice.
        let phase = if self.replaced_in_place && self.status == StatusState::RelaunchFailed {
            UpdatePhase::Latest
        } else if self.can_cancel_install() {
            UpdatePhase::Waiting
        } else {
            status_to_phase(&self.status)
        };
        BannerView {
            phase,
            message,
            version,
            busy,
        }
    }

    /// Handles an explicit user request to check for updates (e.g. command palette
    /// or About dialog). Never auto-installs a staged update and never starts a
    /// check while installation handoff is in progress.
    pub fn request_manual_check(&mut self, now: Duration) -> ManualCheckAction {
        if self.is_installing() || self.replaced_in_place {
            tracing::debug!(
                replaced_in_place = self.replaced_in_place,
                "ignoring manual update check while installation handoff is in progress or already replaced"
            );
            return ManualCheckAction::BlockedInstalling;
        }
        if self.is_blocked_with_staged()
            && let Some(staged) = &self.staged
        {
            tracing::info!(
                version = %staged.version,
                "restoring Available banner for already-staged update without auto-installing"
            );
            self.dismissed = false;
            self.dismissed_version = None;
            self.stopped = None;
            self.last_error = None;
            self.status = StatusState::Available(staged.version.clone());
            return ManualCheckAction::RestoredAvailable;
        }
        self.dismissed = false;
        self.dismissed_version = None;
        self.stopped = None;
        self.startup_check_pending = false;
        self.recheck.record_manual(now);

        match self.in_flight {
            Some(CheckKind::Manual) => {
                tracing::debug!("ignoring duplicate manual update check while already in flight");
                ManualCheckAction::AlreadyInFlight
            }
            Some(CheckKind::Background) => {
                tracing::info!("promoting in-flight background update check to manual");
                self.in_flight = Some(CheckKind::Manual);
                self.last_error = None;
                self.status = if self.downloading {
                    StatusState::Downloading
                } else {
                    StatusState::Checking
                };
                ManualCheckAction::PromotedExisting
            }
            None => {
                self.in_flight = Some(CheckKind::Manual);
                self.downloading = false;
                self.last_error = None;
                self.status = StatusState::Checking;
                ManualCheckAction::StartWorker
            }
        }
    }

    /// Evaluates whether a quiet background check is due and permitted at `(now, awake)`.
    pub fn request_background_check(&mut self, now: Duration, awake_now: Duration) -> bool {
        if self.is_installing() || self.replaced_in_place {
            return false;
        }
        let is_due = self.recheck.due(now, awake_now)
            || (self.startup_check_pending && self.recheck.next_check().is_none());
        if !is_due {
            return false;
        }
        let gate = Gate {
            installed: self.installed,
            staged: self.staged.is_some(),
            busy: self.in_flight.is_some() || self.is_installing(),
            blocked: matches!(
                self.status,
                StatusState::Blocked
                    | StatusState::Paused
                    | StatusState::RelaunchFailed
                    | StatusState::Failed(_)
            ),
        };
        match self.recheck.allow_background(now, gate) {
            Ok(()) => {
                self.startup_check_pending = false;
                self.in_flight = Some(CheckKind::Background);
                self.downloading = false;
                true
            }
            Err(skip) => {
                tracing::debug!(?skip, "skipping background update check");
                false
            }
        }
    }

    /// Marks the active check as downloading a verified release payload.
    pub fn mark_downloading(&mut self) {
        if self.is_installing() || self.replaced_in_place {
            return;
        }
        self.downloading = true;
        if self.in_flight == Some(CheckKind::Manual) {
            self.status = StatusState::Downloading;
        }
    }

    /// Cancels an active checking/downloading request immediately on user dismiss
    /// and schedules the next normal background recheck after `RECHECK_INTERVAL`.
    pub fn cancel_in_flight(&mut self, now: Duration, sample: u64) {
        if self.is_installing() || self.replaced_in_place {
            return;
        }
        self.in_flight = None;
        self.downloading = false;
        self.startup_check_pending = false;
        self.last_error = None;
        self.stopped = None;
        self.dismissed = false;
        self.status = StatusState::Idle;
        self.recheck.plan(now, TransferCause::Settled, sample);
    }

    /// Completes an in-flight check and schedules the next background recheck.
    pub fn finish_check(
        &mut self,
        now: Duration,
        sample: u64,
        result: Result<Option<StagedUpdate>, TransferError>,
    ) {
        let kind = self.in_flight.take().unwrap_or(CheckKind::Manual);
        self.downloading = false;
        self.startup_check_pending = false;
        if self.is_installing() || self.replaced_in_place {
            tracing::debug!(
                "discarding late check completion while installation is in progress or already replaced"
            );
            return;
        }

        match result {
            Ok(Some(staged)) => {
                self.recheck.plan(now, TransferCause::Settled, sample);
                let version = staged.version.clone();
                let already_dismissed = kind == CheckKind::Background
                    && self.dismissed_version.as_deref() == Some(version.as_str());
                self.staged = Some(staged);
                self.stopped = None;
                self.last_error = None;
                self.status = StatusState::Available(version);
                self.dismissed = already_dismissed;
            }
            Ok(None) => {
                self.recheck.plan(now, TransferCause::Settled, sample);
                self.staged = None;
                self.stopped = None;
                self.last_error = None;
                self.dismissed_version = None;
                match kind {
                    CheckKind::Manual => {
                        self.dismissed = false;
                        self.status = StatusState::Latest;
                    }
                    CheckKind::Background => {
                        self.dismissed = false;
                        self.status = StatusState::Idle;
                    }
                }
            }
            Err(transfer_err) => {
                if transfer_err.error == UpdateError::Cancelled {
                    tracing::info!("update check cancelled cleanly");
                    self.recheck.plan(now, TransferCause::Settled, sample);
                    self.last_error = None;
                    self.stopped = None;
                    self.dismissed = false;
                    self.status = StatusState::Idle;
                    return;
                }
                self.recheck.plan(now, transfer_err.cause, sample);
                if transfer_err.error == UpdateError::BackgroundPaused {
                    self.last_error = None;
                    self.stopped = None;
                    self.dismissed = false;
                    self.status = StatusState::Paused;
                    return;
                }
                match kind {
                    CheckKind::Manual => {
                        self.dismissed = false;
                        self.stopped = None;
                        self.status = StatusState::Failed(transfer_err.error.message(self.lang));
                        self.last_error = Some(transfer_err.error);
                    }
                    CheckKind::Background => {
                        self.last_error = None;
                        self.stopped = None;
                        self.dismissed = false;
                        self.status = StatusState::Idle;
                    }
                }
            }
        }
    }

    /// Begins the update of every window with the staged release. Unsaved
    /// changes are no concern here: each window, this one included, is asked.
    pub fn begin_handoff(&mut self) -> HandoffDecision {
        if self.replaced_in_place {
            return HandoffDecision::NoStagedUpdate;
        }
        if self.in_flight.is_some() || self.is_installing() {
            return HandoffDecision::Busy;
        }
        let Some(staged) = self.staged.clone() else {
            return HandoffDecision::NoStagedUpdate;
        };
        self.installing = true;
        self.dismissed = false;
        self.step = None;
        self.stopped = None;
        self.last_error = None;
        self.status = StatusState::Closing;
        HandoffDecision::Proceed(staged)
    }

    /// Records what the running update waits for.
    pub fn handoff_progress(&mut self, step: Progress) {
        if self.installing {
            self.step = Some(step);
        }
    }

    /// Records why the update did not happen. The staged release is kept, so
    /// the user can try again, unless this process has been replaced.
    pub fn handoff_stopped(&mut self, why: Stopped, replaced_in_place: bool) {
        match why {
            Stopped::Failed(error) => {
                self.handoff_failed_with_replacement(error, replaced_in_place)
            }
            why => {
                self.installing = false;
                self.dismissed = false;
                self.last_error = None;
                self.stopped = Some(why);
                self.status = StatusState::Blocked;
            }
        }
    }

    /// Records a pre-replacement handoff failure without losing user state so
    /// the user can retry.
    pub fn handoff_failed(&mut self, error: UpdateError) {
        self.handoff_failed_with_replacement(error, false);
    }

    /// Records a handoff failure, distinguishing pre-replacement failures
    /// (retryable, staged update preserved) from post-replacement Unix
    /// relaunch failures (`replaced_in_place == true` + `LaunchFailed`, which
    /// clear the staged update and disable further checks/handoffs in this
    /// superseded process).
    pub fn handoff_failed_with_replacement(&mut self, error: UpdateError, replaced_in_place: bool) {
        self.installing = false;
        self.dismissed = false;
        self.stopped = None;
        match error {
            UpdateError::LaunchFailed(_) => {
                self.last_error = None;
                if replaced_in_place {
                    self.in_flight = None;
                    self.downloading = false;
                    self.startup_check_pending = false;
                    self.staged = None;
                    self.replaced_in_place = true;
                    self.dismissed_version = None;
                }
                self.status = StatusState::RelaunchFailed;
            }
            other => {
                self.status = StatusState::Failed(other.message(self.lang));
                self.last_error = Some(other);
            }
        }
    }

    /// Hides the banner cleanly when the user clicks Dismiss / Later.
    pub fn dismiss(&mut self) {
        if self.is_installing()
            || self.in_flight == Some(CheckKind::Manual)
            || matches!(self.status, StatusState::Closing | StatusState::Waiting(_))
        {
            return;
        }
        self.dismissed = true;
        self.stopped = None;
        match &self.status {
            StatusState::Available(v) => {
                self.dismissed_version = Some(v.clone());
            }
            StatusState::Blocked => {
                if let Some(staged) = &self.staged {
                    self.dismissed_version = Some(staged.version.clone());
                }
                self.status = StatusState::Idle;
                self.last_error = None;
            }
            _ => {
                self.status = StatusState::Idle;
                self.last_error = None;
            }
        }
    }
}

trait UpdateHost: ComponentHandle + 'static {
    fn is_rtl(&self) -> bool;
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
    fn set_installing(&self, installing: bool);
    fn restore_focus(&self);
    fn apply_update_banner(&self, view: &BannerView);
    fn on_check_updates_action(&self, f: impl FnMut() + 'static);
    fn on_retry_update_action(&self, f: impl FnMut() + 'static);
    fn on_install_update_action(&self, f: impl FnMut() + 'static);
    fn on_dismiss_update_action(&self, f: impl FnMut() + 'static);
}

impl UpdateHost for EditorWindow {
    fn is_rtl(&self) -> bool {
        self.get_rtl()
    }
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
    fn set_installing(&self, installing: bool) {
        self.set_update_installing(installing);
    }
    fn restore_focus(&self) {
        // Not out of a field: Save may have sent the user back to a value that
        // it could not take.
        if !self.get_has_inline_focus() {
            self.invoke_focus_editor();
        }
    }
    fn apply_update_banner(&self, view: &BannerView) {
        self.set_update_phase(view.phase);
        self.set_update_message(view.message.as_str().into());
        self.set_update_version(view.version.as_str().into());
        self.set_update_busy(view.busy);
    }
    fn on_check_updates_action(&self, f: impl FnMut() + 'static) {
        self.on_check_updates(f);
    }
    fn on_retry_update_action(&self, f: impl FnMut() + 'static) {
        self.on_retry_update(f);
    }
    fn on_install_update_action(&self, f: impl FnMut() + 'static) {
        self.on_install_update(f);
    }
    fn on_dismiss_update_action(&self, f: impl FnMut() + 'static) {
        self.on_dismiss_update(f);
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

struct UpdateState {
    model: UpdateModel,
    check_generation: u64,
    active_asked: Option<Arc<AtomicBool>>,
    active_cancelled: Option<Arc<AtomicBool>>,
    shutdown: Arc<AtomicBool>,
    /// Ends the "Update now" of this window.
    cancel_install: Arc<AtomicBool>,
    /// This window agreed to close: no edits until the update lets it go.
    installing_flag: Arc<AtomicBool>,
    backend: Arc<dyn UpdateBackend>,
}

impl UpdateState {
    fn sync_ui<W: UpdateHost>(&mut self, ui: &W) {
        self.model.set_lang(Lang::from_rtl(ui.is_rtl()));
        ui.apply_update_banner(&self.model.banner_view());
        ui.set_installing(self.installing_flag.load(Ordering::SeqCst));
    }

    fn recover_check_spawn_failure<W: UpdateHost>(&mut self, ui: Option<&W>, err: &std::io::Error) {
        self.active_asked = None;
        self.active_cancelled = None;
        let log_file = self.model.config().log_file.clone();
        log_update_event(
            log_file.as_deref(),
            "ERROR",
            "check_spawn_failed",
            &format!("failed to spawn update check worker thread: {err}"),
        );
        self.model.finish_check(
            clock(),
            random_sample(),
            Err(TransferError {
                error: UpdateError::Io(format!("failed to spawn update check thread: {err}")),
                cause: TransferCause::Settled,
            }),
        );
        if let Some(ui) = ui {
            self.sync_ui(ui);
        }
    }

    fn recover_handoff_spawn_failure<W: UpdateHost>(
        &mut self,
        ui: &W,
        version: &str,
        err: &std::io::Error,
    ) {
        let log_file = self.model.config().log_file.clone();
        log_update_event(
            log_file.as_deref(),
            "ERROR",
            "handoff_spawn_failed",
            &format!("version={version} error={err}"),
        );
        self.model.handoff_failed(UpdateError::LaunchFailed(format!(
            "failed to spawn update handoff thread: {err}"
        )));
        self.sync_ui(ui);
        ui.restore_focus();
    }
}

struct UpdateRuntime<W: UpdateHost> {
    window: slint::Weak<W>,
    state: Arc<Mutex<UpdateState>>,
    guards: HostGuards,
    /// Keeps this window known to updates started in other windows.
    watch: RefCell<Option<peers::Watch>>,
    asked: RefCell<Option<Asked>>,
    asked_timer: slint::Timer,
    startup_timer: RefCell<Option<slint::Timer>>,
    timer: RefCell<Option<slint::Timer>>,
}

impl<W: UpdateHost> UpdateRuntime<W> {
    fn shutdown(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.shutdown.store(true, Ordering::SeqCst);
            state.check_generation = state.check_generation.wrapping_add(1);
            if let Some(cancelled) = state.active_cancelled.take() {
                cancelled.store(true, Ordering::SeqCst);
            }
            state.active_asked = None;
            state.cancel_install.store(true, Ordering::SeqCst);
            log_update_event(
                state.model.config().log_file.as_deref(),
                "INFO",
                "shutdown",
                "cancelling any active update worker on shutdown",
            );
        }
        *self.startup_timer.borrow_mut() = None;
        *self.timer.borrow_mut() = None;
        self.asked_timer.stop();
        self.asked.take();
        self.watch.take();
    }

    /// Register this window for updates of the app, once.
    fn initiator(self: &Rc<Self>) -> Option<Initiator> {
        let mut watch = self.watch.borrow_mut();
        if watch.is_none() {
            let config = self.state.lock().ok()?.model.config().clone();
            let weak = Rc::downgrade(self);
            *watch = Some(peers::watch(&config, move |request| {
                if let Some(rt) = weak.upgrade() {
                    rt.answer_update(request);
                }
            }));
        }
        watch.as_ref().map(peers::Watch::initiator)
    }

    /// An update, started here or in another window, wants to close this one.
    fn answer_update(self: &Rc<Self>, request: Request) {
        match request {
            Request::Prepare(answer) => {
                *self.asked.borrow_mut() = Some(Asked {
                    answer,
                    question: false,
                });
                self.consider();
                if self.asked.borrow().is_some() {
                    let weak = Rc::downgrade(self);
                    let often = Duration::from_millis(100);
                    self.asked_timer
                        .start(slint::TimerMode::Repeated, often, move || {
                            if let Some(rt) = weak.upgrade() {
                                rt.consider();
                            }
                        });
                }
            }
            Request::Release => {
                self.refuse_update();
                self.freeze(false);
            }
            Request::Close => self.leave("closing for an update started in another window"),
        }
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
            let document = (self.guards.current_file)().map(|file| (file, ui.view()));
            asked.answer.ready(document);
        }
    }

    /// The user cancelled, or the update ended while the question was open.
    fn refuse_update(&self) {
        self.asked_timer.stop();
        if let Some(asked) = self.asked.take() {
            asked.answer.refuse();
            if let Some(ui) = self.window.upgrade() {
                ui.hide_save_question();
            }
        }
    }

    fn freeze(&self, frozen: bool) {
        if let Some(ui) = self.window.upgrade()
            && let Ok(mut state) = self.state.lock()
        {
            state.installing_flag.store(frozen, Ordering::SeqCst);
            state.model.leaving = frozen && !state.model.is_installing();
            state.sync_ui(&ui);
        }
    }

    fn is_frozen(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.installing_flag.load(Ordering::SeqCst))
    }

    /// Close the window without asking anything.
    fn leave(&self, why: &str) {
        if let Ok(state) = self.state.lock() {
            let log_file = state.model.config().log_file.clone();
            log_update_event(log_file.as_deref(), "INFO", "handoff_succeeded", why);
            state.shutdown.store(true, Ordering::SeqCst);
        }
        if let Some(ui) = self.window.upgrade() {
            let _ = ui.hide();
        }
        let _ = slint::quit_event_loop();
    }

    fn spawn_check(&self, kind: CheckKind) {
        let (config, generation, asked, check_cancelled, shutdown, backend, weak_win, weak_state) = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            state.check_generation = state.check_generation.wrapping_add(1);
            let generation = state.check_generation;
            let asked = Arc::new(AtomicBool::new(kind == CheckKind::Manual));
            let check_cancelled = Arc::new(AtomicBool::new(false));
            state.active_asked = Some(asked.clone());
            state.active_cancelled = Some(check_cancelled.clone());
            (
                state.model.config().clone(),
                generation,
                asked,
                check_cancelled,
                state.shutdown.clone(),
                state.backend.clone(),
                self.window.clone(),
                Arc::downgrade(&self.state),
            )
        };

        let spawn_result = std::thread::Builder::new()
            .name("rosoom-update-check".into())
            .spawn(move || {
                let _span = tracing::info_span!(
                    "rosoom_update_check",
                    kind = ?kind,
                    generation,
                    version = %config.current_version
                )
                .entered();
                if shutdown.load(Ordering::SeqCst) {
                    tracing::debug!("update check cancelled before start (shutdown)");
                    return;
                }
                let result = if check_cancelled.load(Ordering::SeqCst) {
                    Err(TransferError {
                        error: UpdateError::Cancelled,
                        cause: TransferCause::Stalled,
                    })
                } else {
                    log_update_event(
                        config.log_file.as_deref(),
                        "INFO",
                        "check_started",
                        &format!(
                            "kind={kind:?} generation={generation} current_version={}",
                            config.current_version
                        ),
                    );
                    backend.check_and_stage(&config, &asked, &check_cancelled)
                };

                if shutdown.load(Ordering::SeqCst) {
                    tracing::debug!("update check dropped after window shutdown");
                    return;
                }

                let now = clock();
                let sample = random_sample();
                let _ = weak_win.upgrade_in_event_loop(move |ui| {
                    if let Some(state_arc) = weak_state.upgrade()
                        && let Ok(mut state) = state_arc.lock()
                    {
                        if state.shutdown.load(Ordering::SeqCst)
                            || state.check_generation != generation
                            || check_cancelled.load(Ordering::SeqCst)
                        {
                            log_update_event(
                                state.model.config().log_file.as_deref(),
                                "INFO",
                                "stale_check_completion_ignored",
                                &format!(
                                    "generation={generation} current_generation={} cancelled={}",
                                    state.check_generation,
                                    check_cancelled.load(Ordering::SeqCst)
                                ),
                            );
                            return;
                        }
                        if state
                            .active_asked
                            .as_ref()
                            .is_some_and(|a| Arc::ptr_eq(a, &asked))
                        {
                            state.active_asked = None;
                        }
                        if state
                            .active_cancelled
                            .as_ref()
                            .is_some_and(|c| Arc::ptr_eq(c, &check_cancelled))
                        {
                            state.active_cancelled = None;
                        }
                        let log_file = state.model.config().log_file.clone();
                        match &result {
                            Ok(Some(staged)) => {
                                log_update_event(
                                    log_file.as_deref(),
                                    "INFO",
                                    "check_staged",
                                    &format!("version={}", staged.version),
                                );
                            }
                            Ok(None) => {
                                log_update_event(
                                    log_file.as_deref(),
                                    "INFO",
                                    "check_latest",
                                    "up to date",
                                );
                            }
                            Err(err) if err.error == UpdateError::Cancelled => {
                                log_update_event(
                                    log_file.as_deref(),
                                    "INFO",
                                    "check_cancelled",
                                    "cooperative cancellation",
                                );
                            }
                            Err(err) => {
                                log_update_event(
                                    log_file.as_deref(),
                                    "WARN",
                                    "check_failed",
                                    &format!("error={} cause={:?}", err.error, err.cause),
                                );
                            }
                        }
                        state.model.finish_check(now, sample, result);
                        state.sync_ui(&ui);
                    }
                });
            });
        if let Err(err) = spawn_result
            && let Ok(mut state) = self.state.lock()
        {
            let ui = self.window.upgrade();
            state.recover_check_spawn_failure(ui.as_ref(), &err);
        }
    }

    fn trigger_manual_check(&self) {
        let action = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            let action = state.model.request_manual_check(clock());
            let log_file = state.model.config().log_file.clone();
            match action {
                ManualCheckAction::BlockedInstalling => {
                    log_update_event(
                        log_file.as_deref(),
                        "INFO",
                        "manual_check_rejected",
                        "installation handoff in progress",
                    );
                    return;
                }
                ManualCheckAction::RestoredAvailable => {
                    log_update_event(
                        log_file.as_deref(),
                        "INFO",
                        "manual_check_restored_available",
                        "restored staged update banner without auto-installing",
                    );
                }
                ManualCheckAction::PromotedExisting => {
                    if let Some(asked) = &state.active_asked {
                        asked.store(true, Ordering::SeqCst);
                    }
                }
                ManualCheckAction::StartWorker | ManualCheckAction::AlreadyInFlight => {}
            }
            if let Some(ui) = self.window.upgrade() {
                state.sync_ui(&ui);
            }
            action
        };
        if action == ManualCheckAction::StartWorker {
            self.spawn_check(CheckKind::Manual);
        }
    }

    fn trigger_retry(self: &Rc<Self>) {
        let retry_install = {
            let Ok(state) = self.state.lock() else {
                return;
            };
            if state.model.is_installing() || state.model.is_replaced_in_place() {
                log_update_event(
                    state.model.config().log_file.as_deref(),
                    "INFO",
                    "banner_retry_rejected",
                    if state.model.is_replaced_in_place() {
                        "installation already replaced in place"
                    } else {
                        "installation handoff in progress"
                    },
                );
                return;
            }
            state.model.is_blocked_with_staged()
        };
        if retry_install {
            self.trigger_install();
        } else {
            self.trigger_manual_check();
        }
    }

    fn trigger_background_tick(&self) {
        let start = {
            let Ok(mut state) = self.state.try_lock() else {
                return;
            };
            if state.shutdown.load(Ordering::SeqCst) {
                return;
            }
            state.model.request_background_check(clock(), awake())
        };
        if start {
            self.spawn_check(CheckKind::Background);
        }
    }

    fn trigger_install(self: &Rc<Self>) {
        let Some(ui) = self.window.upgrade() else {
            return;
        };
        // Another window's update is already waiting for this one.
        if self.is_frozen() || self.asked.borrow().is_some() {
            return;
        }
        let Some(initiator) = self.initiator() else {
            return;
        };
        let lang = Lang::from_rtl(ui.is_rtl());
        let (staged, config, cancel, shutdown, backend) = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            state.model.set_lang(lang);
            let HandoffDecision::Proceed(staged) = state.model.begin_handoff() else {
                return;
            };
            state.cancel_install = Arc::new(AtomicBool::new(false));
            log_update_event(
                state.model.config().log_file.as_deref(),
                "INFO",
                "handoff_started",
                &format!("version={}", staged.version),
            );
            state.sync_ui(&ui);
            (
                staged,
                state.model.config().clone(),
                state.cancel_install.clone(),
                state.shutdown.clone(),
                state.backend.clone(),
            )
        };

        let weak_win = self.window.clone();
        let weak_state = Arc::downgrade(&self.state);
        let version = staged.version.clone();
        let spawn_result = std::thread::Builder::new()
            .name("rosoom-update-handoff".into())
            .spawn(move || {
                let _span = tracing::info_span!(
                    "rosoom_update_handoff",
                    version = %staged.version,
                    target = %staged.target
                )
                .entered();
                let mut progress = |step| {
                    let weak_state = weak_state.clone();
                    let _ = weak_win.upgrade_in_event_loop(move |ui| {
                        if let Some(state) = weak_state.upgrade()
                            && let Ok(mut state) = state.lock()
                        {
                            state.model.handoff_progress(step);
                            state.sync_ui(&ui);
                        }
                    });
                };
                let result =
                    backend.install(&initiator, &staged, lang, &cancel, &mut progress, &|| {
                        check_install_dir(&config.install_dir)
                    });
                match result {
                    Ok(handoff) => {
                        // Setup waits for this process and opens the new version.
                        handoff.accepted();
                        log_update_event(
                            config.log_file.as_deref(),
                            "INFO",
                            "handoff_succeeded",
                            &format!("version={} closing window cleanly", staged.version),
                        );
                        shutdown.store(true, Ordering::SeqCst);
                        let _ = weak_win.upgrade_in_event_loop(|ui| {
                            let _ = ui.hide();
                            let _ = slint::quit_event_loop();
                        });
                    }
                    Err(why) => {
                        log_update_event(
                            config.log_file.as_deref(),
                            "WARN",
                            "handoff_stopped",
                            &format!("version={} reason={why:?}", staged.version),
                        );
                        let in_place = backend.handoff_replaces_in_place();
                        let _ = weak_win.upgrade_in_event_loop(move |ui| {
                            if let Some(state) = weak_state.upgrade()
                                && let Ok(mut state) = state.lock()
                            {
                                // Editing starts again when the update lets go
                                // of this window, which is `Request::Release`.
                                state.model.handoff_stopped(why, in_place);
                                state.sync_ui(&ui);
                            }
                            if !ui.has_open_dialog() {
                                ui.restore_focus();
                            }
                        });
                    }
                }
            });
        if let Err(err) = spawn_result
            && let Ok(mut state) = self.state.lock()
        {
            state.recover_handoff_spawn_failure(&ui, &version, &err);
        }
    }

    fn trigger_dismiss(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.model.can_cancel_install() {
            state.cancel_install.store(true, Ordering::SeqCst);
            return;
        }
        if state.model.is_installing() {
            log_update_event(
                state.model.config().log_file.as_deref(),
                "INFO",
                "dismiss_rejected",
                "installation handoff in progress",
            );
            return;
        }
        if state.model.in_flight().is_some() {
            state.check_generation = state.check_generation.wrapping_add(1);
            if let Some(cancelled) = state.active_cancelled.take() {
                cancelled.store(true, Ordering::SeqCst);
            }
            state.active_asked = None;
            state.model.cancel_in_flight(clock(), random_sample());
            log_update_event(
                state.model.config().log_file.as_deref(),
                "INFO",
                "user_cancelled_check",
                &format!(
                    "signalled cooperative cancellation and invalidated generation={}",
                    state.check_generation
                ),
            );
            if let Some(ui) = self.window.upgrade() {
                state.sync_ui(&ui);
            }
            return;
        }
        tracing::info!("dismissing update banner");
        state.model.dismiss();
        if let Some(ui) = self.window.upgrade() {
            state.sync_ui(&ui);
        }
    }
}

impl<W: UpdateHost> Drop for UpdateRuntime<W> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Non-owning handle held by window controllers to keep language in sync and
/// cancel background update checks on window close.
pub(crate) struct UpdateHandle {
    refresh_lang: Box<dyn Fn(bool)>,
    shutdown: Box<dyn Fn()>,
    may_close: Box<dyn Fn() -> bool>,
    discard: Box<dyn Fn()>,
    opened: Box<dyn Fn(&Path)>,
}

impl UpdateHandle {
    pub(crate) fn refresh_language(&self, rtl: bool) {
        (self.refresh_lang)(rtl);
    }

    pub(crate) fn shutdown(&self) {
        (self.shutdown)();
    }

    /// The user closes the window. That also answers an update that waits for
    /// it. Only the window that runs the update has to stay until it is over.
    pub(crate) fn may_close(&self) -> bool {
        (self.may_close)()
    }

    /// The user lets the unsaved changes go for the update.
    pub(crate) fn discard_for_update(&self) {
        (self.discard)();
    }

    /// The user opened this file by hand: an earlier update must not open it
    /// a second time.
    pub(crate) fn opened(&self, file: &Path) {
        (self.opened)(file);
    }
}

fn attach_host_with_backend<W: UpdateHost>(
    ui: &W,
    config: UpdateConfig,
    installed: bool,
    installing_flag: Arc<AtomicBool>,
    guards: HostGuards,
    backend: Arc<dyn UpdateBackend>,
) -> UpdateHandle {
    let lang = Lang::from_rtl(ui.is_rtl());
    let shared = Rc::new(UpdateRuntime {
        window: ui.as_weak(),
        state: Arc::new(Mutex::new(UpdateState {
            model: UpdateModel::new(config, installed, lang),
            check_generation: 0,
            active_asked: None,
            active_cancelled: None,
            shutdown: Arc::new(AtomicBool::new(false)),
            cancel_install: Arc::new(AtomicBool::new(false)),
            installing_flag,
            backend,
        })),
        guards,
        watch: RefCell::new(None),
        asked: RefCell::new(None),
        asked_timer: slint::Timer::default(),
        startup_timer: RefCell::new(None),
        timer: RefCell::new(None),
    });

    if installed {
        // Updates look only for windows started from the install folder.
        let _ = shared.initiator();
        let startup = slint::Timer::default();
        let weak_rt = Rc::downgrade(&shared);
        startup.start(
            slint::TimerMode::SingleShot,
            STARTUP_CHECK_DELAY,
            move || {
                if let Some(rt) = weak_rt.upgrade() {
                    rt.trigger_background_tick();
                }
            },
        );
        *shared.startup_timer.borrow_mut() = Some(startup);

        let timer = slint::Timer::default();
        let weak_rt = Rc::downgrade(&shared);
        timer.start(slint::TimerMode::Repeated, RECHECK_TICK, move || {
            if let Some(rt) = weak_rt.upgrade() {
                rt.trigger_background_tick();
            }
        });
        *shared.timer.borrow_mut() = Some(timer);
    }

    let c = shared.clone();
    ui.on_check_updates_action(move || c.trigger_manual_check());
    let c = shared.clone();
    ui.on_retry_update_action(move || c.trigger_retry());
    let c = shared.clone();
    ui.on_install_update_action(move || c.trigger_install());
    let c = shared.clone();
    ui.on_dismiss_update_action(move || c.trigger_dismiss());

    let weak_lang = Rc::downgrade(&shared);
    let weak_stop = Rc::downgrade(&shared);
    UpdateHandle {
        refresh_lang: Box::new(move |rtl| {
            if let Some(rt) = weak_lang.upgrade()
                && let Ok(mut state) = rt.state.try_lock()
            {
                let next = Lang::from_rtl(rtl);
                if state.model.set_lang(next)
                    && let Some(ui) = rt.window.upgrade()
                {
                    ui.apply_update_banner(&state.model.banner_view());
                }
            }
        }),
        may_close: {
            let weak = Rc::downgrade(&shared);
            Box::new(move || {
                let Some(rt) = weak.upgrade() else {
                    return true;
                };
                rt.refuse_update();
                !rt.is_frozen()
                    || rt.state.lock().is_ok_and(|s| !s.model.is_installing())
                        && !(rt.guards.has_unsaved_changes)()
            })
        },
        discard: {
            let weak = Rc::downgrade(&shared);
            Box::new(move || {
                if let Some(rt) = weak.upgrade() {
                    rt.agree_to_update();
                }
            })
        },
        opened: {
            let weak = Rc::downgrade(&shared);
            Box::new(move |file| {
                if let Some(rt) = weak.upgrade()
                    && let Ok(state) = rt.state.lock()
                {
                    reopen::opened(state.model.config(), file);
                }
            })
        },
        shutdown: Box::new(move || {
            if let Some(rt) = weak_stop.upgrade() {
                rt.shutdown();
            }
        }),
    }
}

fn attach_host<W: UpdateHost>(
    ui: &W,
    installing_flag: Arc<AtomicBool>,
    guards: HostGuards,
) -> Option<UpdateHandle> {
    let config = match default_update_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::warn!(error = %err, "could not initialize in-app updater config");
            return None;
        }
    };
    if let Err(err) = recover_interrupted_install(&config.install_dir, &config.app_name) {
        tracing::warn!(error = %err, "failed to recover interrupted install backup");
    }
    let installed = current_exe_is_installed(&config.install_dir);
    Some(attach_host_with_backend(
        ui,
        config,
        installed,
        installing_flag,
        guards,
        Arc::new(ProductionUpdateBackend),
    ))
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

/// In the [`UpdateHost::view`] of every version with the shared settings.
/// There the theme and language on screen can be those of the system, which
/// nobody chose.
const SHARED: &str = " shared-settings";

/// Where the user is in the diagram, for [`restore_view`].
pub(crate) fn view_of(ui: &EditorWindow) -> String {
    ui.view()
}

/// Bring back what [`UpdateHost::view`] saved: page, zoom and scroll position.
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

pub(crate) fn attach_editor(
    ui: &EditorWindow,
    installing_flag: Arc<AtomicBool>,
    guards: HostGuards,
) -> Option<UpdateHandle> {
    attach_host(ui, installing_flag, guards)
}

pub(crate) fn attach_editor_with_backend(
    ui: &EditorWindow,
    config: UpdateConfig,
    installed: bool,
    installing_flag: Arc<AtomicBool>,
    guards: HostGuards,
    backend: Arc<dyn UpdateBackend>,
) -> UpdateHandle {
    attach_host_with_backend(ui, config, installed, installing_flag, guards, backend)
}

#[cfg(test)]
mod tests {
    use super::*;
    use maktab_kit::update::{RECHECK_FLOOR, ReleaseAsset};

    fn sample_staged(version: &str) -> StagedUpdate {
        StagedUpdate {
            version: version.to_owned(),
            target: "windows-x64".to_owned(),
            path: PathBuf::from("RosoomSetup-test.exe"),
            asset: ReleaseAsset {
                size: 1024,
                sha256: "0".repeat(64),
                url: None,
                filename: None,
            },
        }
    }

    fn test_config() -> UpdateConfig {
        let key = parse_release_public_key(RELEASE_PUB_HEX).unwrap();
        let mut cfg = UpdateConfig::with_dirs(
            "Rosoom",
            "رسوم",
            "0.1.4",
            "https://github.com/Hamza-Labs-Core/Rosoom/releases/latest/download/release.json",
            key,
            PathBuf::from("/tmp/rosoom-install"),
            PathBuf::from("/tmp/rosoom-staging"),
        );
        cfg.authenticode_policy = AuthenticodePolicy::RequireValid;
        cfg
    }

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
    fn manual_up_to_date_shows_bilingual_status_while_auto_stays_silent() {
        let mut auto_model = UpdateModel::new(test_config(), true, Lang::En);
        assert!(
            auto_model.request_background_check(Duration::from_secs(60), Duration::from_secs(60))
        );
        assert_eq!(auto_model.banner_view().phase, UpdatePhase::Idle);
        auto_model.finish_check(Duration::from_secs(61), 0, Ok(None));
        assert_eq!(*auto_model.status(), StatusState::Idle);
        assert_eq!(auto_model.banner_view().phase, UpdatePhase::Idle);

        let mut manual_model = UpdateModel::new(test_config(), false, Lang::En);
        assert_eq!(
            manual_model.request_manual_check(Duration::from_secs(10)),
            ManualCheckAction::StartWorker
        );
        assert_eq!(manual_model.banner_view().phase, UpdatePhase::Checking);
        assert!(manual_model.banner_view().busy);
        manual_model.finish_check(Duration::from_secs(11), 0, Ok(None));
        assert_eq!(*manual_model.status(), StatusState::Latest);
        assert_eq!(
            manual_model.banner_view().message,
            "You have the latest version."
        );

        manual_model.set_lang(Lang::Ar);
        assert_eq!(manual_model.banner_view().message, "لديك أحدث إصدار.");
    }

    #[test]
    fn an_update_shows_its_steps_and_why_it_stopped() {
        let mut model = UpdateModel::new(test_config(), true, Lang::En);
        model.request_manual_check(Duration::from_secs(5));
        let staged = sample_staged("0.2.0");
        model.finish_check(Duration::from_secs(6), 0, Ok(Some(staged.clone())));
        assert_eq!(model.begin_handoff(), HandoffDecision::Proceed(staged));
        assert_eq!(model.begin_handoff(), HandoffDecision::Busy);

        // It can be cancelled until files are replaced.
        assert!(model.can_cancel_install());
        for step in [Progress::Asking, Progress::CloseOthers] {
            model.handoff_progress(step);
            let banner = model.banner_view();
            assert_eq!(banner.phase, UpdatePhase::Waiting);
            assert_eq!(banner.message, step.message(model.config(), Lang::En));
        }
        model.handoff_progress(Progress::Installing);
        assert!(!model.can_cancel_install());
        assert_eq!(model.banner_view().phase, UpdatePhase::Closing);
        assert_eq!(
            model.request_manual_check(Duration::from_secs(11)),
            ManualCheckAction::BlockedInstalling
        );
        let later = Duration::from_secs(11) + RECHECK_FLOOR + Duration::from_secs(10);
        assert!(!model.request_background_check(later, later));

        // The reason follows the language, and the release is kept for a retry.
        model.handoff_stopped(Stopped::NoAnswer, false);
        assert_eq!(model.banner_view().phase, UpdatePhase::Blocked);
        for lang in [Lang::Ar, Lang::En] {
            model.set_lang(lang);
            let expected = Stopped::NoAnswer.message(model.config(), lang);
            assert_eq!(model.banner_view().message, expected);
        }
        assert_eq!(
            model.request_manual_check(Duration::from_secs(12)),
            ManualCheckAction::RestoredAvailable
        );
        assert_eq!(model.banner_view().phase, UpdatePhase::Available);
        assert!(!model.is_installing());
        assert!(matches!(model.begin_handoff(), HandoffDecision::Proceed(_)));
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
    fn cancel_schedules_normal_recheck_interval_without_stalling_background_checks() {
        use maktab_kit::update::{RECHECK_INTERVAL, RECHECK_JITTER};

        let mut model = UpdateModel::new(test_config(), true, Lang::En);
        let t0 = Duration::from_secs(100);
        assert_eq!(
            model.request_manual_check(t0),
            ManualCheckAction::StartWorker
        );
        model.cancel_in_flight(t0 + Duration::from_secs(5), 12345);
        assert_eq!(*model.status(), StatusState::Idle);
        let next = model
            .next_recheck()
            .expect("cancel_in_flight must schedule next background recheck");
        let min_next = t0 + Duration::from_secs(5) + RECHECK_INTERVAL - RECHECK_JITTER;
        let max_next = t0 + Duration::from_secs(5) + RECHECK_INTERVAL + RECHECK_JITTER;
        assert!(
            next >= min_next && next <= max_next,
            "expected next recheck in [{min_next:?}, {max_next:?}], got {next:?}"
        );
        assert!(!model.request_background_check(
            next.saturating_sub(Duration::from_secs(1)),
            next.saturating_sub(Duration::from_secs(1)),
        ));
        assert!(model.request_background_check(next, next));

        // Cooperative cancellation reported through finish_check also schedules normal recheck.
        let t1 = next + Duration::from_secs(10);
        model.finish_check(
            t1,
            67890,
            Err(TransferError {
                error: UpdateError::Cancelled,
                cause: TransferCause::Stalled,
            }),
        );
        assert_eq!(*model.status(), StatusState::Idle);
        let next2 = model
            .next_recheck()
            .expect("Cancelled finish_check must schedule next background recheck");
        let min_next2 = t1 + RECHECK_INTERVAL - RECHECK_JITTER;
        let max_next2 = t1 + RECHECK_INTERVAL + RECHECK_JITTER;
        assert!(
            next2 >= min_next2 && next2 <= max_next2,
            "expected next recheck in [{min_next2:?}, {max_next2:?}], got {next2:?}"
        );
        assert!(model.request_background_check(next2, next2));
    }

    #[test]
    fn thread_spawn_failure_recovers_check_and_unfreezes_handoff() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = EditorWindow::new().unwrap();
        ui.set_rtl(false);
        let mut state = UpdateState {
            model: UpdateModel::new(test_config(), false, Lang::En),
            check_generation: 1,
            active_asked: Some(Arc::new(AtomicBool::new(true))),
            active_cancelled: Some(Arc::new(AtomicBool::new(false))),
            shutdown: Arc::new(AtomicBool::new(false)),
            cancel_install: Arc::new(AtomicBool::new(false)),
            installing_flag: Arc::new(AtomicBool::new(false)),
            backend: Arc::new(ProductionUpdateBackend),
        };

        // 1. Check thread spawn failure transitions cleanly to Failed and clears in-flight state.
        assert_eq!(
            state.model.request_manual_check(Duration::from_secs(10)),
            ManualCheckAction::StartWorker
        );
        let spawn_err = std::io::Error::new(std::io::ErrorKind::WouldBlock, "EAGAIN");
        state.recover_check_spawn_failure(Some(&ui), &spawn_err);
        assert!(state.model.in_flight().is_none());
        assert!(state.active_asked.is_none());
        assert!(state.active_cancelled.is_none());
        assert_eq!(ui.get_update_phase(), UpdatePhase::Failed);
        assert!(!ui.get_update_busy());

        // 2. Handoff thread spawn failure surfaces RelaunchFailed.
        state
            .model
            .finish_check(Duration::from_secs(20), 0, Ok(Some(sample_staged("0.2.0"))));
        assert!(matches!(
            state.model.begin_handoff(),
            HandoffDecision::Proceed(_)
        ));
        state.sync_ui(&ui);
        assert_eq!(ui.get_update_phase(), UpdatePhase::Waiting);

        state.recover_handoff_spawn_failure(&ui, "0.2.0", &spawn_err);
        assert!(!state.model.is_installing());
        assert!(!ui.get_update_installing());
        assert!(!ui.get_update_busy());
        assert_eq!(ui.get_update_phase(), UpdatePhase::RelaunchFailed);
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
        check_install_dir(&install).unwrap();
        fs::write(install.join("Rosoom.exe"), b"changed").unwrap();
        check_install_dir(&install).unwrap();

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

            check_install_dir(&install).unwrap();

            fs::remove_file(&file).unwrap();
        }

        assert_eq!(scan_install_dir_safety(&install), InstallDirSafety::Clean);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn unix_launch_failure_after_replacement_disables_checks_while_windows_can_retry() {
        // 1. Unix post-replacement LaunchFailed clears staged and disables further checks/handoffs.
        let far_future = Duration::from_secs(100_000);
        let mut unix_relaunch_err = UpdateModel::new(test_config(), true, Lang::En);
        assert_eq!(
            unix_relaunch_err.request_manual_check(Duration::from_secs(10)),
            ManualCheckAction::StartWorker
        );
        unix_relaunch_err.finish_check(
            Duration::from_secs(11),
            0,
            Ok(Some(sample_staged("0.2.0"))),
        );
        assert!(matches!(
            unix_relaunch_err.begin_handoff(),
            HandoffDecision::Proceed(_)
        ));
        unix_relaunch_err
            .handoff_failed_with_replacement(UpdateError::LaunchFailed("exec failed".into()), true);
        assert!(unix_relaunch_err.is_replaced_in_place());
        assert!(unix_relaunch_err.staged().is_none());
        assert_eq!(*unix_relaunch_err.status(), StatusState::RelaunchFailed);
        assert!(
            unix_relaunch_err
                .banner_view()
                .message
                .contains("Close and reopen Rosoom")
        );
        assert_eq!(unix_relaunch_err.banner_view().phase, UpdatePhase::Latest);
        unix_relaunch_err.set_lang(Lang::Ar);
        assert!(
            unix_relaunch_err
                .banner_view()
                .message
                .contains("أغلقه وأعد فتحه")
        );
        assert_eq!(
            unix_relaunch_err.request_manual_check(Duration::from_secs(30)),
            ManualCheckAction::BlockedInstalling
        );
        assert!(!unix_relaunch_err.request_background_check(far_future, far_future));
        assert_eq!(
            unix_relaunch_err.begin_handoff(),
            HandoffDecision::NoStagedUpdate
        );

        // 2. Unix pre-replacement error (non-LaunchFailed) preserves staged & allows retry.
        let mut unix_pre_err = UpdateModel::new(test_config(), true, Lang::En);
        assert_eq!(
            unix_pre_err.request_manual_check(Duration::from_secs(10)),
            ManualCheckAction::StartWorker
        );
        unix_pre_err.finish_check(Duration::from_secs(11), 0, Ok(Some(sample_staged("0.2.0"))));
        assert!(matches!(
            unix_pre_err.begin_handoff(),
            HandoffDecision::Proceed(_)
        ));
        unix_pre_err.handoff_failed_with_replacement(UpdateError::UnsafePath("link".into()), true);
        assert!(!unix_pre_err.is_replaced_in_place());
        assert!(unix_pre_err.staged().is_some());
        assert!(matches!(unix_pre_err.status(), StatusState::Failed(_)));

        // 3. Windows pre-replacement LaunchFailed preserves staged & allows retry.
        let mut win_err = UpdateModel::new(test_config(), true, Lang::En);
        assert_eq!(
            win_err.request_manual_check(Duration::from_secs(10)),
            ManualCheckAction::StartWorker
        );
        win_err.finish_check(Duration::from_secs(11), 0, Ok(Some(sample_staged("0.2.0"))));
        assert!(matches!(
            win_err.begin_handoff(),
            HandoffDecision::Proceed(_)
        ));
        win_err.handoff_failed_with_replacement(
            UpdateError::LaunchFailed("spawn failed".into()),
            false,
        );
        assert!(!win_err.is_replaced_in_place());
        assert!(win_err.staged().is_some());
        assert_eq!(*win_err.status(), StatusState::RelaunchFailed);
        assert!(matches!(
            win_err.begin_handoff(),
            HandoffDecision::Proceed(_)
        ));
    }
}
