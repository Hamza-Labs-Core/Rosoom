// SPDX-License-Identifier: MPL-2.0
//! Script network and installer results while exercising the actual editor
//! host, peer protocol and save dialogs. Kit has no injectable transport.
use maktab_kit::update::{
    Lang, StagedUpdate, StatusState, TransferError, UpdateConfig, UpdateError, UpdateHost,
    UpdatePhase, UpdateView,
    peers::{self, Handoff, Initiator, Progress, Request, Stopped},
};
use rosoom_slint::{EditorWindow, update::Action};
use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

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

enum Event {
    Checked(
        Arc<AtomicBool>,
        Box<Result<Option<StagedUpdate>, TransferError>>,
    ),
    Progress(Progress),
    Installed(Box<Result<Handoff<()>, Stopped>>),
}

#[derive(Default)]
struct Script {
    status: StatusState,
    staged: Option<StagedUpdate>,
    stopped: Option<Stopped>,
    step: Option<Progress>,
    cancel: Option<Arc<AtomicBool>>,
    replaced: bool,
    preparing: bool,
}
impl Drop for Script {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Release);
        }
    }
}
impl Script {
    fn render(&self, host: &dyn UpdateHost, cfg: &UpdateConfig) {
        let lang = host.language();
        let (phase, message) = if let Some(step) = self.step {
            (
                if step == Progress::Installing {
                    UpdatePhase::Closing
                } else {
                    UpdatePhase::Waiting
                },
                step.message(cfg, lang),
            )
        } else if self.preparing {
            (
                UpdatePhase::Closing,
                cfg.format_status(&StatusState::Closing, lang),
            )
        } else {
            (
                UpdatePhase::from(&self.status),
                self.stopped.as_ref().map_or_else(
                    || cfg.format_status(&self.status, lang),
                    |reason| reason.message(cfg, lang),
                ),
            )
        };
        host.render(UpdateView {
            phase,
            message,
            version: self
                .staged
                .as_ref()
                .map_or_else(String::new, |u| u.version.clone()),
            busy: self.preparing || self.cancel.is_some(),
            installing: self.preparing || self.step.is_some(),
            can_cancel: self.cancel.is_some() && self.step != Some(Progress::Installing),
        });
    }
}

pub fn editor_with_updater(
    input: Option<&Path>,
    config: UpdateConfig,
    backend: Arc<dyn UpdateBackend>,
) -> anyhow::Result<EditorWindow> {
    rosoom_slint::editor_with_updater(
        input,
        config,
        Some(Box::new(move |cfg, host| {
            let state = Rc::new(RefCell::new(Script::default()));
            let peer = host.clone();
            let peer_state = state.clone();
            let peer_config = cfg.clone();
            // Match UpdateController::request. The host freezes edits after saving,
            // while the controller renders Closing for peers and Waiting for the initiator.
            let window = peers::Window::register(&cfg, move |r| match r {
                Request::Prepare(answer) => {
                    peer_state.borrow_mut().preparing = true;
                    peer_state.borrow().render(peer.as_ref(), &peer_config);
                    peer.prepare(answer);
                }
                Request::Release => {
                    peer_state.borrow_mut().preparing = false;
                    peer.release();
                    peer_state.borrow().render(peer.as_ref(), &peer_config);
                }
                Request::Close => peer.exit(),
            });
            let (tx, rx) = mpsc::channel();
            Box::new(move |action| {
                let mut s = state.borrow_mut();
                match action {
                    Action::Check if !s.replaced && s.cancel.is_none() => {
                        s.stopped = None;
                        if let Some(staged) = &s.staged {
                            s.status = StatusState::Available(staged.version.clone());
                        } else {
                            s.status = StatusState::Checking;
                            let cancel = Arc::new(AtomicBool::new(false));
                            s.cancel = Some(cancel.clone());
                            let (tx, cfg, backend) = (tx.clone(), cfg.clone(), backend.clone());
                            std::thread::spawn(move || {
                                let result =
                                    backend.check_and_stage(&cfg, &AtomicBool::new(true), &cancel);
                                let _ = tx.send(Event::Checked(cancel, Box::new(result)));
                            });
                        }
                    }
                    Action::Dismiss => {
                        if let Some(cancel) = s.cancel.take() {
                            cancel.store(true, Ordering::Release);
                        }
                        if s.step.is_some() {
                            return;
                        }
                        s.status = StatusState::Idle;
                        s.stopped = None;
                    }
                    Action::Install if !s.replaced && s.cancel.is_none() => {
                        let Some(staged) = s.staged.clone() else {
                            return;
                        };
                        s.step = Some(Progress::Asking);
                        let cancel = Arc::new(AtomicBool::new(false));
                        s.cancel = Some(cancel.clone());
                        let (tx, cfg, backend) = (tx.clone(), cfg.clone(), backend.clone());
                        let initiator = window.initiator();
                        let lang = host.language();
                        std::thread::spawn(move || {
                            let result = backend.install(
                                &initiator,
                                &staged,
                                lang,
                                &cancel,
                                &mut |step| {
                                    let _ = tx.send(Event::Progress(step));
                                },
                                &|| check_install_dir(&cfg.install_dir),
                            );
                            let _ = tx.send(Event::Installed(Box::new(result)));
                        });
                    }
                    Action::Poll => {
                        drop(s);
                        window.poll();
                        s = state.borrow_mut();
                        let mut changed = false;
                        for event in rx.try_iter() {
                            changed = true;
                            match event {
                                Event::Checked(cancel, result) => {
                                    if cancel.load(Ordering::Acquire) {
                                        continue;
                                    }
                                    s.cancel = None;
                                    match *result {
                                        Ok(Some(update)) => {
                                            s.status =
                                                StatusState::Available(update.version.clone());
                                            s.staged = Some(update);
                                        }
                                        Ok(None) => s.status = StatusState::Latest,
                                        Err(err) => {
                                            s.status = StatusState::Failed(String::new());
                                            s.stopped = Some(Stopped::Failed(err.error));
                                        }
                                    }
                                }
                                Event::Progress(step) => s.step = Some(step),
                                Event::Installed(result) => {
                                    s.cancel = None;
                                    s.step = None;
                                    match *result {
                                        Ok(handoff) => {
                                            handoff.accepted();
                                            host.exit();
                                            return;
                                        }
                                        Err(Stopped::Failed(UpdateError::LaunchFailed(_)))
                                            if backend.handoff_replaces_in_place() =>
                                        {
                                            s.replaced = true;
                                            s.staged = None;
                                            s.status = StatusState::RelaunchFailed;
                                        }
                                        Err(reason) => {
                                            s.status = if matches!(reason, Stopped::Failed(_)) {
                                                StatusState::Failed(String::new())
                                            } else {
                                                StatusState::Blocked
                                            };
                                            s.stopped = Some(reason);
                                        }
                                    }
                                }
                            }
                        }
                        if !changed {
                            return;
                        }
                    }
                    Action::Refresh => {}
                    _ => return,
                }
                s.render(host.as_ref(), &cfg);
            })
        })),
    )
}
