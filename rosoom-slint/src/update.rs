// SPDX-License-Identifier: MPL-2.0
//! Signed in-app self-update controller for Rosoom, built on `maktab_kit::update`.
//!
//! Connects both [`EditorWindow`] and [`ViewerWindow`] to:
//! - Manual "Check for updates" from the editor command palette and viewer About dialog
//! - Quiet background scheduled checks (~5s after startup, then respecting `maktab_kit::update::Recheck`)
//! - Cooperative cancellation with generation invalidation so stale/cancelled completions never apply
//! - Hardened install handoff that flushes active edits/IME, freezes all mutations and close requests,
//!   protects user diagrams inside the managed install directory, and revalidates state before exit

use crate::{EditorWindow, UpdatePhase, ViewerWindow};
use maktab_kit::update::{
    AuthenticodePolicy, Gate, Lang, RECHECK_TICK, Recheck, StagedUpdate, StatusState,
    TransferCause, TransferError, UpdateConfig, UpdateError, Updater, awake, clock, decode_hex,
    random_sample, recover_interrupted_install, verifying_key_from_bytes,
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

/// Why an update handoff was blocked before exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockReason {
    /// Active unsaved changes, pending edit, active IME composition, or open edit dialog.
    Dirty,
    /// Currently open diagram resides inside the managed installation directory.
    InstallDir,
}

/// Outcome of requesting an install handoff for the currently staged update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandoffDecision {
    /// Safe to hand off the staged update to the platform installer.
    Proceed(StagedUpdate),
    /// The active diagram has unsaved edits, active IME, or an open edit dialog.
    BlockedDirty,
    /// The currently open diagram lives inside the managed installation directory.
    BlockedInstallDir,
    /// A check or install handoff is already in progress.
    Busy,
    /// No verified staged update is currently available.
    NoStagedUpdate,
}

/// Pure UI projection applied to `UpdateBanner` on `EditorWindow` / `ViewerWindow`.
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

    /// Executes the platform installer handoff for `staged`.
    fn handoff(
        &self,
        config: &UpdateConfig,
        staged: &StagedUpdate,
        lang: Lang,
    ) -> Result<(), UpdateError>;

    /// Returns `true` if [`Self::handoff`] replaces the installation directory
    /// in place before relaunching (macOS / Linux archive swap), or `false`
    /// when an external setup process waits for this process to exit first
    /// (Windows `maktab-setup --wait-pid`).
    fn handoff_replaces_in_place(&self) -> bool {
        false
    }
}

struct ProductionUpdateBackend {
    #[cfg(windows)]
    active_setup: Mutex<Option<(String, std::process::Child)>>,
}

impl ProductionUpdateBackend {
    fn new() -> Self {
        Self {
            #[cfg(windows)]
            active_setup: Mutex::new(None),
        }
    }
}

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

    fn handoff(
        &self,
        config: &UpdateConfig,
        staged: &StagedUpdate,
        lang: Lang,
    ) -> Result<(), UpdateError> {
        let updater = Updater::new(config.clone());
        #[cfg(windows)]
        {
            self.handoff_windows(&updater, staged, lang)
        }
        #[cfg(not(windows))]
        {
            run_platform_handoff(&updater, staged, lang)
        }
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
        "diagram.svg"
    } else {
        "diagram.drawio"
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

fn install_dir_blocked_message(lang: Lang) -> String {
    match lang {
        Lang::Ar => "انقل ملفاتك أو احفظها خارج مجلد تثبيت «رسوم» قبل التحديث.".to_owned(),
        Lang::En => {
            "Move or save your files outside the Rosoom installation folder before updating."
                .to_owned()
        }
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

fn is_install_dir_user_file_refusal(message: &str) -> bool {
    // Matches both singular ("user or modified file") and plural ("user or modified files")
    // refusal messages from `maktab_kit::update`.
    message.contains("user or modified file")
}

fn inspect_install_dir_safety(install_dir: &Path) -> Result<(), String> {
    match scan_install_dir_safety(install_dir) {
        InstallDirSafety::Clean => Ok(()),
        InstallDirSafety::ContainsUserFiles(files) => {
            let summary = files
                .first()
                .map(|p| format!("{} ({} file(s))", p.display(), files.len()))
                .unwrap_or_else(|| "user files".to_owned());
            Err(format!("install directory contains user files: {summary}"))
        }
        InstallDirSafety::Incomplete(reason) => Err(format!(
            "install directory safety scan incomplete: {reason}"
        )),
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
/// scheduling, dirty-document & install-dir handoff guards, and bilingual
/// banner formatting.
#[derive(Debug)]
pub struct UpdateModel {
    config: UpdateConfig,
    recheck: Recheck,
    status: StatusState,
    blocked_reason: Option<BlockReason>,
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
            blocked_reason: None,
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
        let message = match (&self.status, self.blocked_reason) {
            (StatusState::Blocked, Some(BlockReason::InstallDir)) => {
                install_dir_blocked_message(self.lang)
            }
            (StatusState::RelaunchFailed, _) if self.replaced_in_place => {
                relaunch_failed_after_replacement_message(self.lang)
            }
            _ => self.config.format_status(&self.status, self.lang),
        };
        // The superseded process can't retry, so show a dismiss-only notice.
        let phase = if self.replaced_in_place && self.status == StatusState::RelaunchFailed {
            UpdatePhase::Latest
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
            self.blocked_reason = None;
            self.last_error = None;
            self.status = StatusState::Available(staged.version.clone());
            return ManualCheckAction::RestoredAvailable;
        }
        self.dismissed = false;
        self.dismissed_version = None;
        self.blocked_reason = None;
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
        self.blocked_reason = None;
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
                self.blocked_reason = None;
                self.last_error = None;
                self.status = StatusState::Available(version);
                self.dismissed = already_dismissed;
            }
            Ok(None) => {
                self.recheck.plan(now, TransferCause::Settled, sample);
                self.staged = None;
                self.blocked_reason = None;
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
                    self.blocked_reason = None;
                    self.dismissed = false;
                    self.status = StatusState::Idle;
                    return;
                }
                self.recheck.plan(now, transfer_err.cause, sample);
                if transfer_err.error == UpdateError::BackgroundPaused {
                    self.last_error = None;
                    self.blocked_reason = None;
                    self.dismissed = false;
                    self.status = StatusState::Paused;
                    return;
                }
                match kind {
                    CheckKind::Manual => {
                        self.dismissed = false;
                        self.blocked_reason = None;
                        self.status = StatusState::Failed(transfer_err.error.message(self.lang));
                        self.last_error = Some(transfer_err.error);
                    }
                    CheckKind::Background => {
                        self.last_error = None;
                        self.blocked_reason = None;
                        self.dismissed = false;
                        self.status = StatusState::Idle;
                    }
                }
            }
        }
    }

    /// Attempts to begin install handoff for the staged update, refusing safely
    /// if the active diagram has unsaved edits/IME/open dialogs or resides
    /// inside the managed installation directory.
    pub fn begin_handoff(&mut self, dirty: bool, in_install_dir: bool) -> HandoffDecision {
        if self.replaced_in_place {
            return HandoffDecision::NoStagedUpdate;
        }
        if self.in_flight.is_some() || self.is_installing() {
            return HandoffDecision::Busy;
        }
        let Some(staged) = self.staged.clone() else {
            return HandoffDecision::NoStagedUpdate;
        };
        if in_install_dir {
            self.dismissed = false;
            self.last_error = None;
            self.blocked_reason = Some(BlockReason::InstallDir);
            self.status = StatusState::Blocked;
            return HandoffDecision::BlockedInstallDir;
        }
        if dirty {
            self.dismissed = false;
            self.last_error = None;
            self.blocked_reason = Some(BlockReason::Dirty);
            self.status = StatusState::Blocked;
            return HandoffDecision::BlockedDirty;
        }
        self.installing = true;
        self.dismissed = false;
        self.blocked_reason = None;
        self.last_error = None;
        self.status = StatusState::Closing;
        HandoffDecision::Proceed(staged)
    }

    /// Aborts an in-progress exit if final pre-exit revalidation detects unsaved
    /// changes, active IME composition, open dialogs, or an open file inside
    /// the managed installation directory.
    pub fn handoff_aborted_blocked(&mut self, reason: BlockReason) {
        self.installing = false;
        self.dismissed = false;
        self.last_error = None;
        self.blocked_reason = Some(reason);
        self.status = StatusState::Blocked;
    }

    /// Records that an in-place update replacement succeeded in this process.
    /// Clears any staged update and disables further update checks or handoffs
    /// from this superseded process.
    pub fn handoff_completed(&mut self) {
        self.installing = false;
        self.in_flight = None;
        self.downloading = false;
        self.startup_check_pending = false;
        self.staged = None;
        self.replaced_in_place = true;
        self.dismissed = true;
        self.dismissed_version = None;
        self.blocked_reason = None;
        self.last_error = None;
        self.status = StatusState::Idle;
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
        self.blocked_reason = None;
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
            UpdateError::UnsafePath(ref msg) if is_install_dir_user_file_refusal(msg) => {
                self.last_error = None;
                self.blocked_reason = Some(BlockReason::InstallDir);
                self.status = StatusState::Blocked;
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
        self.blocked_reason = None;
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
    fn restart_window(&self) -> Option<(PathBuf, String)>;
    fn is_dirty(&self) -> bool;
    fn is_composing(&self) -> bool;
    fn has_open_dialog(&self) -> bool;
    fn flush_before_update(&self) -> bool;
    fn set_installing(&self, installing: bool);
    fn restore_focus(&self);
    fn apply_update_banner(&self, view: &BannerView);
    fn on_check_updates_action(&self, f: impl FnMut() + 'static);
    fn on_retry_update_action(&self, f: impl FnMut() + 'static);
    fn on_install_update_action(&self, f: impl FnMut() + 'static);
    fn on_dismiss_update_action(&self, f: impl FnMut() + 'static);
}

impl UpdateHost for ViewerWindow {
    fn restart_window(&self) -> Option<(PathBuf, String)> {
        let path = self.get_restart_path();
        if path.is_empty() {
            return None;
        }
        let view = serde_json::to_string(&(
            self.get_page(),
            self.get_zoom(),
            self.get_pan_x(),
            self.get_pan_y(),
            self.get_dark(),
            None::<String>,
        ))
        .ok()?;
        Some((PathBuf::from(path.as_str()), view))
    }
    fn is_rtl(&self) -> bool {
        self.get_rtl()
    }
    fn is_dirty(&self) -> bool {
        false
    }
    fn is_composing(&self) -> bool {
        false
    }
    fn has_open_dialog(&self) -> bool {
        false
    }
    fn flush_before_update(&self) -> bool {
        true
    }
    fn set_installing(&self, installing: bool) {
        self.set_update_installing(installing);
    }
    fn restore_focus(&self) {
        self.invoke_focus_viewer();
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

impl UpdateHost for EditorWindow {
    fn restart_window(&self) -> Option<(PathBuf, String)> {
        let path = self.get_restart_path();
        if path.is_empty() {
            return None;
        }
        let view = serde_json::to_string(&(
            self.get_page(),
            self.get_zoom(),
            self.get_pan_x(),
            self.get_pan_y(),
            self.get_dark(),
            Some({
                let selection = self.get_restart_selection();
                if selection.len() > 7800 {
                    "[[],null]".into()
                } else {
                    selection.to_string()
                }
            }),
        ))
        .ok()?;
        Some((PathBuf::from(path.as_str()), view))
    }
    fn is_rtl(&self) -> bool {
        self.get_rtl()
    }
    fn is_dirty(&self) -> bool {
        self.get_dirty()
    }
    fn is_composing(&self) -> bool {
        self.get_has_composition()
    }
    fn has_open_dialog(&self) -> bool {
        self.get_dialog_open() || self.get_confirm_close()
    }
    fn flush_before_update(&self) -> bool {
        self.invoke_flush_composition()
    }
    fn set_installing(&self, installing: bool) {
        self.set_update_installing(installing);
    }
    fn restore_focus(&self) {
        self.invoke_focus_editor();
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

pub(crate) struct HostGuards {
    pub(crate) open_file_in_install_dir: Rc<dyn Fn() -> bool>,
    pub(crate) has_pending_edit: Rc<dyn Fn() -> bool>,
    pub(crate) session_is_dirty: Rc<dyn Fn() -> bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreExitOutcome {
    AllowExit,
    Abort(BlockReason, &'static str),
}

fn evaluate_pre_exit_guards(
    guards_snapshot: Option<(bool, bool, bool)>,
    install_dir: &Path,
    ui_dirty: bool,
    ui_composing: bool,
    ui_dialog_open: bool,
) -> (PreExitOutcome, Option<String>) {
    let Some((open_in_install_dir, has_pending, session_dirty)) = guards_snapshot else {
        return (
            PreExitOutcome::Abort(BlockReason::Dirty, "handoff_aborted_missing_guards"),
            Some("missing UI guards at pre-exit revalidation; failing closed".to_owned()),
        );
    };
    let scan_err = inspect_install_dir_safety(install_dir).err();
    if open_in_install_dir || scan_err.is_some() {
        let detail = scan_err.unwrap_or_else(|| {
            "currently open diagram lives inside managed installation directory".to_owned()
        });
        return (
            PreExitOutcome::Abort(BlockReason::InstallDir, "handoff_aborted_install_dir"),
            Some(detail),
        );
    }
    if has_pending || session_dirty || ui_dirty || ui_composing || ui_dialog_open {
        return (
            PreExitOutcome::Abort(BlockReason::Dirty, "handoff_aborted_dirty"),
            Some(
                "pre-exit revalidation detected unsafe state; aborting close and unfreezing"
                    .to_owned(),
            ),
        );
    }
    (PreExitOutcome::AllowExit, None)
}

fn evaluate_post_replacement_guards(
    guards_snapshot: Option<(bool, bool, bool)>,
    ui_dirty: bool,
    ui_composing: bool,
    ui_dialog_open: bool,
) -> (PreExitOutcome, Option<String>) {
    let Some((_open_in_install_dir, has_pending, session_dirty)) = guards_snapshot else {
        return (
            PreExitOutcome::Abort(
                BlockReason::Dirty,
                "handoff_post_replacement_missing_guards",
            ),
            Some(
                "missing UI guards after in-place replacement; keeping window open without retryable update"
                    .to_owned(),
            ),
        );
    };
    if has_pending || session_dirty || ui_dirty || ui_composing || ui_dialog_open {
        return (
            PreExitOutcome::Abort(BlockReason::Dirty, "handoff_post_replacement_dirty"),
            Some(
                "in-place replacement completed while editor has active unsaved state; unfreezing without retryable update"
                    .to_owned(),
            ),
        );
    }
    (PreExitOutcome::AllowExit, None)
}

struct UpdateState {
    model: UpdateModel,
    check_generation: u64,
    active_asked: Option<Arc<AtomicBool>>,
    active_cancelled: Option<Arc<AtomicBool>>,
    shutdown: Arc<AtomicBool>,
    installing_flag: Arc<AtomicBool>,
    backend: Arc<dyn UpdateBackend>,
}

impl UpdateState {
    fn sync_ui<W: UpdateHost>(&mut self, ui: &W) {
        self.model.set_lang(Lang::from_rtl(ui.is_rtl()));
        ui.set_installing(self.model.is_installing());
        ui.apply_update_banner(&self.model.banner_view());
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
        self.installing_flag.store(false, Ordering::SeqCst);
        let log_file = self.model.config().log_file.clone();
        log_update_event(
            log_file.as_deref(),
            "ERROR",
            "handoff_spawn_failed",
            &format!("version={version} error={err}; unfreezing editor"),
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
            log_update_event(
                state.model.config().log_file.as_deref(),
                "INFO",
                "shutdown",
                "cancelling any active update worker on shutdown",
            );
        }
        *self.startup_timer.borrow_mut() = None;
        *self.timer.borrow_mut() = None;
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
        let install_dir = {
            let Ok(state) = self.state.lock() else {
                return;
            };
            if state.model.is_installing()
                || state.model.is_replaced_in_place()
                || state.model.in_flight().is_some()
            {
                return;
            }
            state.model.config().install_dir.clone()
        };
        let flushed = ui.flush_before_update();
        let open_in_install_dir = (self.guards.open_file_in_install_dir)();
        let scan_err = inspect_install_dir_safety(&install_dir).err();
        let in_install_dir = open_in_install_dir || scan_err.is_some();
        let has_pending = (self.guards.has_pending_edit)();
        let session_dirty = (self.guards.session_is_dirty)();
        let dirty = !flushed
            || has_pending
            || session_dirty
            || ui.is_dirty()
            || ui.is_composing()
            || ui.has_open_dialog();
        let lang = Lang::from_rtl(ui.is_rtl());
        let decision = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            state.model.set_lang(lang);
            let decision = state.model.begin_handoff(dirty, in_install_dir);
            let log_file = state.model.config().log_file.clone();
            match &decision {
                HandoffDecision::BlockedInstallDir => {
                    let detail = "document or unsafe content inside managed installation directory";
                    log_update_event(
                        log_file.as_deref(),
                        "WARN",
                        "handoff_blocked_install_dir",
                        detail,
                    );
                }
                HandoffDecision::BlockedDirty => {
                    log_update_event(
                        log_file.as_deref(),
                        "WARN",
                        "handoff_blocked_dirty",
                        "active diagram has unsaved edits, pending input, IME composition, or open edit dialog",
                    );
                }
                HandoffDecision::Proceed(staged) => {
                    state.installing_flag.store(true, Ordering::SeqCst);
                    log_update_event(
                        log_file.as_deref(),
                        "INFO",
                        "handoff_started",
                        &format!("version={} editor_frozen=true", staged.version),
                    );
                }
                HandoffDecision::Busy | HandoffDecision::NoStagedUpdate => {}
            }
            state.sync_ui(&ui);
            decision
        };

        let HandoffDecision::Proceed(staged) = decision else {
            if matches!(
                decision,
                HandoffDecision::BlockedDirty | HandoffDecision::BlockedInstallDir
            ) && !ui.has_open_dialog()
            {
                ui.restore_focus();
            }
            return;
        };

        let (config, shutdown, backend, weak_win, weak_state) = {
            let Ok(state) = self.state.lock() else {
                ui.set_installing(false);
                ui.restore_focus();
                return;
            };
            (
                state.model.config().clone(),
                state.shutdown.clone(),
                state.backend.clone(),
                self.window.clone(),
                Arc::downgrade(&self.state),
            )
        };
        let rt_weak = Rc::downgrade(self);
        // Safe to capture a thread-local check handle via the UI thread: we pass
        // a Send token and look up `HostGuards` on the UI event loop only.
        let ui_rt_key = rt_weak.as_ptr() as usize;
        let window = ui.restart_window();
        let staged_version = staged.version.clone();
        let spawn_result = std::thread::Builder::new()
            .name("rosoom-update-handoff".into())
            .spawn(move || {
                let _span = tracing::info_span!(
                    "rosoom_update_handoff",
                    version = %staged.version,
                    target = %staged.target
                )
                .entered();
                if shutdown.load(Ordering::SeqCst) {
                    return;
                }
                let replaces_in_place = backend.handoff_replaces_in_place();
                let outcome = maktab_kit::update::reopen::handoff(&config,&staged.version,window,||backend.handoff(&config, &staged, lang));
                let outcome = outcome.map(|pending| pending.after_launch(replaces_in_place));
            let _ = weak_win.upgrade_in_event_loop(move |ui| match outcome {
                    Ok(pending) => {
                        let guards_snapshot = with_ui_guards(ui_rt_key, |guards| {
                            (
                                (guards.open_file_in_install_dir)(),
                                (guards.has_pending_edit)(),
                                (guards.session_is_dirty)(),
                            )
                        });
                        if replaces_in_place {
                            let (pre_exit, detail) = evaluate_post_replacement_guards(
                                guards_snapshot,
                                ui.is_dirty(),
                                ui.is_composing(),
                                ui.has_open_dialog(),
                            );
                            if let Some(state_arc) = weak_state.upgrade()
                                && let Ok(mut state) = state_arc.lock()
                            {
                                state.check_generation = state.check_generation.wrapping_add(1);
                                if let Some(cancelled) = state.active_cancelled.take() {
                                    cancelled.store(true, Ordering::SeqCst);
                                }
                                state.active_asked = None;
                                state.model.handoff_completed();
                                let log_file = state.model.config().log_file.clone();
                                if let PreExitOutcome::Abort(_, event) = pre_exit {
                                    state.installing_flag.store(false, Ordering::SeqCst);
                                    log_update_event(
                                        log_file.as_deref(),
                                        "WARN",
                                        event,
                                        detail.as_deref().unwrap_or(
                                            "in-place replacement completed while editor became dirty; unfreezing without retryable update",
                                        ),
                                    );
                                    state.sync_ui(&ui);
                                    drop(state);
                                    if !ui.has_open_dialog() {
                                        ui.restore_focus();
                                    }
                                    return;
                                }
                                log_update_event(
                                    log_file.as_deref(),
                                    "INFO",
                                    "handoff_succeeded",
                                    &format!(
                                        "version={} replaced_in_place=true closing window cleanly",
                                        staged.version
                                    ),
                                );
                                state.shutdown.store(true, Ordering::SeqCst);
                                drop(state);
                                pending.accepted();
                        let _ = ui.hide();
                                let _ = slint::quit_event_loop();
                            } else {
                                ui.set_installing(false);
                                ui.restore_focus();
                            }
                            return;
                        }
                        let (pre_exit, _) = evaluate_pre_exit_guards(
                            guards_snapshot,
                            &config.install_dir,
                            ui.is_dirty(),
                            ui.is_composing(),
                            ui.has_open_dialog(),
                        );
                        if let PreExitOutcome::Abort(reason, event) = pre_exit {
                            if let Some(state_arc) = weak_state.upgrade()
                                && let Ok(mut state) = state_arc.lock()
                            {
                                state.installing_flag.store(false, Ordering::SeqCst);
                                state.model.handoff_aborted_blocked(reason);
                                let log_file = state.model.config().log_file.clone();
                                log_update_event(
                                    log_file.as_deref(),
                                    "WARN",
                                    event,
                                    "pre-exit revalidation failed; aborting close and unfreezing",
                                );
                                state.sync_ui(&ui);
                            } else {
                                ui.set_installing(false);
                            }
                            if !ui.has_open_dialog() {
                                ui.restore_focus();
                            }
                            return;
                        }
                        let Some(state_arc) = weak_state.upgrade() else {
                            ui.set_installing(false);
                            ui.restore_focus();
                            return;
                        };
                        let Ok(state) = state_arc.lock() else {
                            ui.set_installing(false);
                            ui.restore_focus();
                            return;
                        };
                        let log_file = state.model.config().log_file.clone();
                        log_update_event(
                            log_file.as_deref(),
                            "INFO",
                            "handoff_succeeded",
                            &format!("version={} closing window cleanly", staged.version),
                        );
                        state.shutdown.store(true, Ordering::SeqCst);
                        drop(state);
                        pending.accepted();
                        let _ = ui.hide();
                        let _ = slint::quit_event_loop();
                    }
                    Err(err) => {
                        if let Some(state_arc) = weak_state.upgrade()
                            && let Ok(mut state) = state_arc.lock()
                        {
                            state.installing_flag.store(false, Ordering::SeqCst);
                            let post_replacement =
                                replaces_in_place && matches!(err, UpdateError::LaunchFailed(_));
                            if post_replacement {
                                state.check_generation = state.check_generation.wrapping_add(1);
                                if let Some(cancelled) = state.active_cancelled.take() {
                                    cancelled.store(true, Ordering::SeqCst);
                                }
                                state.active_asked = None;
                            }
                            let log_file = state.model.config().log_file.clone();
                            log_update_event(
                                log_file.as_deref(),
                                "WARN",
                                "handoff_failed",
                                &format!(
                                    "version={} replaced_in_place={post_replacement} error={err}; unfreezing editor",
                                    staged.version
                                ),
                            );
                            state
                                .model
                                .handoff_failed_with_replacement(err, replaces_in_place);
                            state.sync_ui(&ui);
                        } else {
                            ui.set_installing(false);
                        }
                        ui.restore_focus();
                    }
                });
            });
        if let Err(err) = spawn_result {
            if let Ok(mut state) = self.state.lock() {
                state.recover_handoff_spawn_failure(&ui, &staged_version, &err);
            } else {
                ui.set_installing(false);
                ui.restore_focus();
            }
        }
    }

    fn trigger_dismiss(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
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
        unregister_ui_guards(self as *const Self as usize);
        self.shutdown();
    }
}

thread_local! {
    static UI_GUARDS: RefCell<std::collections::HashMap<usize, HostGuards>> =
        RefCell::new(std::collections::HashMap::new());
}

fn register_ui_guards(key: usize, guards: HostGuards) {
    UI_GUARDS.with(|map| {
        map.borrow_mut().insert(key, guards);
    });
}

fn unregister_ui_guards(key: usize) {
    UI_GUARDS.with(|map| {
        map.borrow_mut().remove(&key);
    });
}

fn with_ui_guards<R>(key: usize, f: impl FnOnce(&HostGuards) -> R) -> Option<R> {
    UI_GUARDS.with(|map| map.borrow().get(&key).map(f))
}

#[cfg(windows)]
fn check_or_spawn_windows_setup(
    slot: &mut Option<(String, std::process::Child)>,
    version: &str,
    log_file: Option<&Path>,
    spawn: impl FnOnce() -> Result<maktab_kit::update::WindowsHandoffResult, UpdateError>,
) -> Result<(), UpdateError> {
    if let Some((active_version, child)) = slot.as_mut() {
        match child.try_wait() {
            Ok(None) => {
                if active_version == version {
                    log_update_event(
                        log_file,
                        "INFO",
                        "handoff_reusing_waiting_setup",
                        &format!(
                            "version={version} existing --wait-pid installer is still waiting for Rosoom to exit"
                        ),
                    );
                    return Ok(());
                }
                return Err(UpdateError::LaunchFailed(format!(
                    "an installer for version {active_version} is already waiting for Rosoom to exit"
                )));
            }
            Ok(Some(status)) => {
                log_update_event(
                    log_file,
                    "INFO",
                    "previous_setup_exited",
                    &format!("version={active_version} status={status}"),
                );
                *slot = None;
            }
            Err(err) => {
                return Err(UpdateError::LaunchFailed(format!(
                    "failed to inspect active installer process: {err}"
                )));
            }
        }
    }

    let result = spawn()?;
    tracing::info!(
        version = %version,
        ?result,
        "launched Windows maktab-setup in-app installer"
    );
    if let maktab_kit::update::WindowsHandoffResult::Launched(child) = result {
        *slot = Some((version.to_owned(), child));
    }
    Ok(())
}

#[cfg(windows)]
impl ProductionUpdateBackend {
    fn handoff_windows(
        &self,
        updater: &Updater,
        staged: &StagedUpdate,
        lang: Lang,
    ) -> Result<(), UpdateError> {
        let mut slot = self
            .active_setup
            .lock()
            .map_err(|_| UpdateError::LaunchFailed("active setup tracker poisoned".into()))?;
        check_or_spawn_windows_setup(
            &mut slot,
            &staged.version,
            updater.config().log_file.as_deref(),
            || updater.handoff_windows_in_app(staged, lang),
        )
    }
}

#[cfg(not(windows))]
fn run_platform_handoff(
    updater: &Updater,
    staged: &StagedUpdate,
    _lang: Lang,
) -> Result<(), UpdateError> {
    let installed_dir = updater.handoff_unix_archive(staged, Some(Path::new("rosoom")))?;
    let exe = installed_dir.join("rosoom");
    tracing::info!(
        version = %staged.version,
        exe = %exe.display(),
        "installed Unix update archive; launching updated executable"
    );
    std::process::Command::new(&exe)
        .spawn()
        .map_err(|e| UpdateError::LaunchFailed(e.to_string()))?;
    Ok(())
}

/// Non-owning handle held by window controllers to keep language in sync and
/// cancel background update checks on window close.
pub(crate) struct UpdateHandle {
    refresh_lang: Box<dyn Fn(bool)>,
    shutdown: Box<dyn Fn()>,
}

impl UpdateHandle {
    pub(crate) fn refresh_language(&self, rtl: bool) {
        (self.refresh_lang)(rtl);
    }

    pub(crate) fn shutdown(&self) {
        (self.shutdown)();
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
    let guards_for_ui = HostGuards {
        open_file_in_install_dir: guards.open_file_in_install_dir.clone(),
        has_pending_edit: guards.has_pending_edit.clone(),
        session_is_dirty: guards.session_is_dirty.clone(),
    };
    let shared = Rc::new(UpdateRuntime {
        window: ui.as_weak(),
        state: Arc::new(Mutex::new(UpdateState {
            model: UpdateModel::new(config, installed, lang),
            check_generation: 0,
            active_asked: None,
            active_cancelled: None,
            shutdown: Arc::new(AtomicBool::new(false)),
            installing_flag,
            backend,
        })),
        guards,
        startup_timer: RefCell::new(None),
        timer: RefCell::new(None),
    });
    register_ui_guards(Rc::as_ptr(&shared) as usize, guards_for_ui);

    if installed {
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

    let weak = Rc::downgrade(&shared);
    let watcher = shared.state.lock().ok().and_then(|state| {
        maktab_kit::update::reopen::watch(state.model.config(), move || {
            let rt = weak.upgrade()?;
            let ui = rt.window.upgrade()?;
            let state = rt.state.lock().ok()?;
            if state.model.is_installing() {
                return None;
            }
            drop(state);
            ui.restart_window()
        })
    });
    ui.on_check_updates_action(move || {
        let _keep_alive = &watcher;
        c.trigger_manual_check()
    });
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
        Arc::new(ProductionUpdateBackend::new()),
    ))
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

pub(crate) fn attach_viewer(
    ui: &ViewerWindow,
    installing_flag: Arc<AtomicBool>,
    open_file: Option<PathBuf>,
) -> Option<UpdateHandle> {
    let config = match default_update_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::warn!(error = %err, "could not initialize viewer in-app updater config");
            return None;
        }
    };
    if let Err(err) = recover_interrupted_install(&config.install_dir, &config.app_name) {
        tracing::warn!(error = %err, "failed to recover interrupted install backup");
    }
    let installed = current_exe_is_installed(&config.install_dir);
    let install_dir = config.install_dir.clone();
    let guards = HostGuards {
        open_file_in_install_dir: Rc::new(move || {
            open_file
                .as_deref()
                .is_some_and(|p| path_is_inside_dir(p, &install_dir))
        }),
        has_pending_edit: Rc::new(|| false),
        session_is_dirty: Rc::new(|| false),
    };
    Some(attach_host_with_backend(
        ui,
        config,
        installed,
        installing_flag,
        guards,
        Arc::new(ProductionUpdateBackend::new()),
    ))
}

pub(crate) fn attach_viewer_with_backend(
    ui: &ViewerWindow,
    config: UpdateConfig,
    installed: bool,
    installing_flag: Arc<AtomicBool>,
    open_file: Option<PathBuf>,
    backend: Arc<dyn UpdateBackend>,
) -> UpdateHandle {
    let install_dir = config.install_dir.clone();
    let guards = HostGuards {
        open_file_in_install_dir: Rc::new(move || {
            open_file
                .as_deref()
                .is_some_and(|p| path_is_inside_dir(p, &install_dir))
        }),
        has_pending_edit: Rc::new(|| false),
        session_is_dirty: Rc::new(|| false),
    };
    attach_host_with_backend(ui, config, installed, installing_flag, guards, backend)
}

type Place = (i32, f32, f32, f32, bool, Option<String>);
fn decode_view(data: &str) -> Result<Place, serde_json::Error> {
    let (page, z, x, y, dark, selection): Place = serde_json::from_str(data)?;
    let finite = |v: f32, default: f32| if v.is_finite() { v } else { default };
    let pan = |v| finite(v, 0.).clamp(-1_000_000., 1_000_000.);
    Ok((
        page,
        if selection.is_some() && z == 0. {
            0.
        } else {
            finite(z, 1.).clamp(0.01, 10.)
        },
        pan(x),
        pan(y),
        dark,
        selection,
    ))
}
pub fn valid_restart_view(data: &str) -> bool {
    if data.is_empty() {
        return true;
    }
    decode_view(data).is_ok()
}
pub fn editor_request(data: &str) -> bool {
    decode_view(data).is_ok_and(|v| v.5.is_some())
}
pub fn resume_editor(ui: &EditorWindow, data: &str) {
    if let Ok((page, z, x, y, dark, Some(selection))) = decode_view(data) {
        if ui.get_dark() != dark {
            ui.invoke_toggle_theme()
        }
        ui.invoke_switch_page(page);
        ui.invoke_resume_selection(selection.into());
        ui.invoke_restore_view(z, x, y);
    }
}
pub fn resume_viewer(ui: &ViewerWindow, data: &str) {
    use slint::Model;
    if let Ok((page, _, _, _, dark, _)) = decode_view(data)
        && (page as usize) < ui.get_pages().row_count()
    {
        ui.set_dark(dark);
        ui.set_pending_view(data.into());
        ui.invoke_request_page(page);
    }
}
// A completed page render resets the camera to fit. Restore it only once.
pub(crate) fn restore_rendered_page(ui: &ViewerWindow) {
    if let Ok((page, z, x, y, _, _)) = decode_view(ui.get_pending_view().as_str())
        && page == ui.get_page()
    {
        ui.set_pending_view(Default::default());
        ui.invoke_restore_view(z, x, y);
    }
}
#[test]
fn reopen_after_update() {
    use maktab_kit::update::reopen;
    i_slint_backend_testing::init_no_event_loop();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../docs/example.drawio")
        .canonicalize()
        .unwrap();
    let first = crate::editor(Some(&path)).unwrap();
    first.invoke_restore_view(1.5, 32., 12.);
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("diagram-restart-{}", std::process::id()));
    let cfg = UpdateConfig::with_dirs(
        "app",
        "app",
        "2",
        "https://example.org",
        [0; 32],
        dir.join("bin"),
        dir,
    );
    reopen::handoff(&cfg, "2", first.restart_window(), || Ok(()))
        .unwrap()
        .accepted();
    let (file, data) = reopen::startup(&cfg, false).unwrap();
    assert_eq!(file, path);
    let next = crate::editor(Some(&file)).unwrap();
    resume_editor(&next, &data);
    assert_eq!(next.get_zoom(), 1.5);
    assert_eq!(next.get_pan_x(), 32.);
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
    fn available_handoff_blocks_dirty_or_install_dir_and_proceeds_when_safe() {
        let mut model = UpdateModel::new(test_config(), true, Lang::En);
        assert_eq!(
            model.request_manual_check(Duration::from_secs(5)),
            ManualCheckAction::StartWorker
        );
        let staged = sample_staged("0.2.0");
        model.finish_check(Duration::from_secs(6), 0, Ok(Some(staged.clone())));

        assert_eq!(
            model.begin_handoff(false, true),
            HandoffDecision::BlockedInstallDir
        );
        assert_eq!(model.banner_view().phase, UpdatePhase::Blocked);
        assert!(
            model
                .banner_view()
                .message
                .contains("outside the Rosoom installation folder")
        );

        assert_eq!(
            model.begin_handoff(true, false),
            HandoffDecision::BlockedDirty
        );
        assert_eq!(
            model.banner_view().message,
            "Finish saving before updating."
        );

        // Palette check restores Available without auto-installing.
        assert_eq!(
            model.request_manual_check(Duration::from_secs(10)),
            ManualCheckAction::RestoredAvailable
        );
        assert_eq!(model.banner_view().phase, UpdatePhase::Available);
        assert!(!model.is_installing());

        // Safe handoff proceeds cleanly.
        assert_eq!(
            model.begin_handoff(false, false),
            HandoffDecision::Proceed(staged)
        );
        assert!(model.is_installing());
        assert_eq!(
            model.request_manual_check(Duration::from_secs(11)),
            ManualCheckAction::BlockedInstalling
        );
        let later = Duration::from_secs(11) + RECHECK_FLOOR + Duration::from_secs(10);
        assert!(!model.request_background_check(later, later));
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
    fn pre_exit_guards_fail_closed_when_missing_or_session_dirty_or_install_dir_unsafe() {
        let base =
            std::env::temp_dir().join(format!("rosoom-pre-exit-guard-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let install = base.join("install");
        fs::create_dir_all(&install).unwrap();

        // Missing UI guards MUST fail closed (never default to safe!).
        let (outcome, detail) = evaluate_pre_exit_guards(None, &install, false, false, false);
        assert_eq!(
            outcome,
            PreExitOutcome::Abort(BlockReason::Dirty, "handoff_aborted_missing_guards")
        );
        assert!(detail.unwrap_or_default().contains("missing UI guards"));

        // Authoritative session_dirty blocks even if ui_dirty is false.
        let (outcome, _) =
            evaluate_pre_exit_guards(Some((false, false, true)), &install, false, false, false);
        assert_eq!(
            outcome,
            PreExitOutcome::Abort(BlockReason::Dirty, "handoff_aborted_dirty")
        );

        // Clean install dir and all guards clean allows exit.
        let (outcome, _) =
            evaluate_pre_exit_guards(Some((false, false, false)), &install, false, false, false);
        assert_eq!(outcome, PreExitOutcome::AllowExit);

        // PNG export inside install dir blocks exit via scan_install_dir_safety.
        let png = install.join("export.png");
        fs::write(&png, b"fake-png").unwrap();
        let (outcome, detail) =
            evaluate_pre_exit_guards(Some((false, false, false)), &install, false, false, false);
        assert_eq!(
            outcome,
            PreExitOutcome::Abort(BlockReason::InstallDir, "handoff_aborted_install_dir")
        );
        assert!(detail.unwrap_or_default().contains("user files"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn thread_spawn_failure_recovers_check_and_unfreezes_handoff() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = EditorWindow::new().unwrap();
        ui.set_rtl(false);
        let installing_flag = Arc::new(AtomicBool::new(false));
        let mut state = UpdateState {
            model: UpdateModel::new(test_config(), false, Lang::En),
            check_generation: 1,
            active_asked: Some(Arc::new(AtomicBool::new(true))),
            active_cancelled: Some(Arc::new(AtomicBool::new(false))),
            shutdown: Arc::new(AtomicBool::new(false)),
            installing_flag: installing_flag.clone(),
            backend: Arc::new(ProductionUpdateBackend::new()),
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

        // 2. Handoff thread spawn failure synchronously unfreezes editor and surfaces RelaunchFailed.
        state
            .model
            .finish_check(Duration::from_secs(20), 0, Ok(Some(sample_staged("0.2.0"))));
        assert!(matches!(
            state.model.begin_handoff(false, false),
            HandoffDecision::Proceed(_)
        ));
        installing_flag.store(true, Ordering::SeqCst);
        state.sync_ui(&ui);
        assert!(ui.get_update_installing());

        state.recover_handoff_spawn_failure(&ui, "0.2.0", &spawn_err);
        assert!(!installing_flag.load(Ordering::SeqCst));
        assert!(!state.model.is_installing());
        assert!(!ui.get_update_installing());
        assert!(!ui.get_update_busy());
        assert_eq!(ui.get_update_phase(), UpdatePhase::RelaunchFailed);
    }

    #[test]
    fn install_dir_safety_blocks_odg_fodg_mxfile_and_xml_files() {
        let base =
            std::env::temp_dir().join(format!("rosoom-v092-extensions-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let install = base.join("install");
        fs::create_dir_all(&install).unwrap();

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

            let inspect_err = inspect_install_dir_safety(&install)
                .expect_err("inspect_install_dir_safety must block handoff");
            assert!(
                inspect_err.contains(&format!("user-diagram.{ext}")),
                "unexpected inspect error for .{ext}: {inspect_err}"
            );

            let (outcome, _) = evaluate_pre_exit_guards(
                Some((false, false, false)),
                &install,
                false,
                false,
                false,
            );
            assert_eq!(
                outcome,
                PreExitOutcome::Abort(BlockReason::InstallDir, "handoff_aborted_install_dir"),
                "pre-exit guard must block update handoff when .{ext} exists in install_dir"
            );

            fs::remove_file(&file).unwrap();
        }

        assert_eq!(scan_install_dir_safety(&install), InstallDirSafety::Clean);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn unix_completed_and_post_replacement_launch_failed_disable_further_checks_while_windows_preserves_retry()
     {
        // 1. Unix handoff_completed disables all subsequent checks and handoffs.
        let mut unix_done = UpdateModel::new(test_config(), true, Lang::En);
        assert_eq!(
            unix_done.request_manual_check(Duration::from_secs(10)),
            ManualCheckAction::StartWorker
        );
        unix_done.finish_check(Duration::from_secs(11), 0, Ok(Some(sample_staged("0.2.0"))));
        assert!(matches!(
            unix_done.begin_handoff(false, false),
            HandoffDecision::Proceed(_)
        ));
        unix_done.handoff_completed();
        assert!(unix_done.is_replaced_in_place());
        assert!(!unix_done.is_installing());
        assert!(unix_done.staged().is_none());
        assert_eq!(*unix_done.status(), StatusState::Idle);
        assert_eq!(
            unix_done.request_manual_check(Duration::from_secs(20)),
            ManualCheckAction::BlockedInstalling
        );
        let far_future = Duration::from_secs(100_000);
        assert!(!unix_done.request_background_check(far_future, far_future));
        assert_eq!(
            unix_done.begin_handoff(false, false),
            HandoffDecision::NoStagedUpdate
        );
        // Late check completion is discarded.
        unix_done.finish_check(Duration::from_secs(21), 0, Ok(Some(sample_staged("0.3.0"))));
        assert!(unix_done.staged().is_none());

        // 2. Unix post-replacement LaunchFailed clears staged and disables further checks/handoffs.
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
            unix_relaunch_err.begin_handoff(false, false),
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
            unix_relaunch_err.begin_handoff(false, false),
            HandoffDecision::NoStagedUpdate
        );

        // 3. Unix pre-replacement error (non-LaunchFailed) preserves staged & allows retry.
        let mut unix_pre_err = UpdateModel::new(test_config(), true, Lang::En);
        assert_eq!(
            unix_pre_err.request_manual_check(Duration::from_secs(10)),
            ManualCheckAction::StartWorker
        );
        unix_pre_err.finish_check(Duration::from_secs(11), 0, Ok(Some(sample_staged("0.2.0"))));
        assert!(matches!(
            unix_pre_err.begin_handoff(false, false),
            HandoffDecision::Proceed(_)
        ));
        unix_pre_err.handoff_failed_with_replacement(
            UpdateError::UnsafePath("contains user or modified file diagram.odg".into()),
            true,
        );
        assert!(!unix_pre_err.is_replaced_in_place());
        assert!(unix_pre_err.staged().is_some());
        assert_eq!(*unix_pre_err.status(), StatusState::Blocked);
        assert!(
            unix_pre_err
                .banner_view()
                .message
                .contains("outside the Rosoom installation folder")
        );
        assert!(is_install_dir_user_file_refusal(
            "contains 2 user or modified files (including a.mxfile)"
        ));

        // 4. Windows pre-replacement LaunchFailed preserves staged & allows retry.
        let mut win_err = UpdateModel::new(test_config(), true, Lang::En);
        assert_eq!(
            win_err.request_manual_check(Duration::from_secs(10)),
            ManualCheckAction::StartWorker
        );
        win_err.finish_check(Duration::from_secs(11), 0, Ok(Some(sample_staged("0.2.0"))));
        assert!(matches!(
            win_err.begin_handoff(false, false),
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
            win_err.begin_handoff(false, false),
            HandoffDecision::Proceed(_)
        ));
    }

    #[cfg(windows)]
    #[test]
    fn windows_setup_tracker_never_spawns_duplicate_while_wait_pid_child_is_alive() {
        use maktab_kit::update::WindowsHandoffResult;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let spawn_waiting_child = || {
            Command::new("findstr.exe")
                .arg("^$")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .expect("failed to spawn silent waiting child process")
        };

        let mut slot = None;
        let mut spawn_count = 0usize;

        // First handoff spawns installer and stores Child handle.
        check_or_spawn_windows_setup(&mut slot, "0.2.0", None, || {
            spawn_count += 1;
            Ok(WindowsHandoffResult::Launched(spawn_waiting_child()))
        })
        .unwrap();
        assert_eq!(spawn_count, 1);

        // Retry while child is still alive reuses the waiting installer without spawning again.
        check_or_spawn_windows_setup(&mut slot, "0.2.0", None, || {
            spawn_count += 1;
            Ok(WindowsHandoffResult::Launched(spawn_waiting_child()))
        })
        .unwrap();
        assert_eq!(
            spawn_count, 1,
            "still-running --wait-pid installer must never be spawned twice"
        );

        // Different version while original installer is still alive is rejected fail-closed.
        let conflict = check_or_spawn_windows_setup(&mut slot, "0.3.0", None, || {
            spawn_count += 1;
            Ok(WindowsHandoffResult::Launched(spawn_waiting_child()))
        });
        assert!(matches!(conflict, Err(UpdateError::LaunchFailed(_))));
        assert_eq!(spawn_count, 1);

        // Once the previous child exits, a new handoff spawns cleanly.
        if let Some((_, child)) = slot.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        check_or_spawn_windows_setup(&mut slot, "0.2.0", None, || {
            spawn_count += 1;
            Ok(WindowsHandoffResult::Launched(spawn_waiting_child()))
        })
        .unwrap();
        assert_eq!(spawn_count, 2);

        if let Some((_, mut child)) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn restart_camera_and_unknown_ids() {
    i_slint_backend_testing::init_no_event_loop();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/example.drawio");
    let ui = crate::editor(Some(&path)).unwrap();
    ui.invoke_resume_selection("[[18446744073709551615],18446744073709551615]".into());
    assert_eq!(ui.get_restart_selection(), "[[],null]");
    resume_editor(&ui, r#"[0,1.5,1e40,-1e40,false,"[[],null]"]"#);
    assert!(ui.get_pan_x().is_finite() && ui.get_pan_y().is_finite());
}

#[test]
fn review_large_selection() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = EditorWindow::new().unwrap();
    ui.set_restart_path("example.drawio".into());
    ui.set_restart_selection("1234,".repeat(2000).into());
    let (_, view) = ui.restart_window().unwrap();
    assert!(view.len() <= 8192 && editor_request(&view));
}
#[test]
fn review_deleted_cell() {
    let xml=br#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n3" value="B" vertex="1" parent="1"><mxGeometry width="40" height="20" as="geometry"/></mxCell><mxCell id="n4" value="C" vertex="1" parent="1"><mxGeometry width="40" height="20" as="geometry"/></mxCell></root></mxGraphModel>"#;
    let session = rosoom_core::edit::DiagramSession::from_drawio(xml).unwrap();
    assert_eq!(session.pages()[0].nodes[0].id, 3);
}
