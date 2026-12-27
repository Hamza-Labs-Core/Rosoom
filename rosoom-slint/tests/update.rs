// SPDX-License-Identifier: MPL-2.0
//! Single-lifecycle UI and controller integration tests for the hardened
//! signed in-app self-updater in `EditorWindow`.
use i_slint_core::{
    accessibility::AccessibleStringProperty,
    input::{InternalKeyEvent, KeyEventType},
    items::{AccessibleRole, ItemRc},
    window::WindowInner,
};
use maktab_kit::update::{
    AuthenticodePolicy, Lang, ReleaseAsset, StagedUpdate, TransferCause, TransferError,
    UpdateConfig, UpdateError,
    peers::{Handoff, Initiator, Progress, Stopped},
    reopen,
};
#[path = "support/updater.rs"]
mod updater;
use rosoom_slint::{
    Command, EditorWindow, Field, Gesture, KitText, UpdatePhase,
    update::{RELEASE_PUB_HEX, parse_release_public_key, path_is_inside_dir},
};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{
    ops::ControlFlow,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use updater::{UpdateBackend, editor_with_updater};

#[path = "support/view_only.rs"]
mod view_only;

type UiJob = Box<dyn FnOnce() + Send>;

/// Runs every integration test on one dedicated Slint UI thread with
/// `init_integration_test_with_system_time()` initialized once so tests are
/// isolated and thread-safe under `--test-threads=2`.
fn run_on_ui_thread(f: impl FnOnce() + Send + 'static) {
    static UI_TX: OnceLock<mpsc::Sender<UiJob>> = OnceLock::new();
    /// All output of the shared thread is filed under the first test, so the
    /// test that failed prints the message itself.
    static PANIC: Mutex<String> = Mutex::new(String::new());
    let tx = UI_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<UiJob>();
        std::thread::Builder::new()
            .name("rosoom-update-test-ui".into())
            .spawn(move || {
                i_slint_backend_testing::init_integration_test_with_system_time();
                let print = std::panic::take_hook();
                std::panic::set_hook(Box::new(move |info| {
                    if std::thread::current().name() == Some("rosoom-update-test-ui") {
                        *PANIC.lock().unwrap() = info.to_string();
                    }
                    print(info);
                }));
                while let Ok(job) = rx.recv() {
                    job();
                }
            })
            .expect("failed to spawn Slint test UI thread");
        tx
    });
    let (done_tx, done_rx) = mpsc::channel();
    tx.send(Box::new(move || {
        let res = catch_unwind(AssertUnwindSafe(f));
        let _ = done_tx.send(res);
    }))
    .expect("Slint test UI thread exited unexpectedly");
    if let Err(payload) = done_rx.recv().expect("Slint test UI thread panicked") {
        eprintln!("{}", PANIC.lock().unwrap());
        resume_unwind(payload);
    }
}

/// Handle everything that is waiting. A window that closed for an update has
/// asked the shared loop to quit, so one run may stop before that.
fn pump() {
    let handled = Arc::new(AtomicBool::new(false));
    let last = handled.clone();
    slint::invoke_from_event_loop(move || {
        last.store(true, Ordering::SeqCst);
        slint::quit_event_loop().unwrap();
    })
    .unwrap();
    while !handled.load(Ordering::SeqCst) {
        slint::run_event_loop().unwrap();
    }
}

#[track_caller]
fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) {
    let started = Instant::now();
    while !pred() {
        assert!(
            started.elapsed() < timeout,
            "timed out after {timeout:?} waiting for UI/update state"
        );
        pump();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Wait for the installer to run, while the window goes on answering.
#[track_caller]
fn wait_for(entered: &mpsc::Receiver<()>) {
    wait_until(Duration::from_secs(10), || entered.try_recv().is_ok());
    pump();
}

/// What the next plain start of `version` brings back. The process of `closed`
/// has exited by then, which here is dropping it: a window that is still
/// registered keeps its diagram.
fn brought_back(
    closed: EditorWindow,
    config: &UpdateConfig,
    version: &str,
) -> Option<(PathBuf, String)> {
    drop(closed);
    let mut config = config.clone();
    config.current_version = version.into();
    reopen::startup(&config, false)
}

fn find(window: &slint::Window, label: &str) -> Option<(f32, f32)> {
    let inner = WindowInner::from_pub(window);
    let visit = |root: ItemRc| {
        root.visit_descendants(|item| {
            let named = item.accessible_role() != AccessibleRole::None
                && item
                    .accessible_string_property(AccessibleStringProperty::Label)
                    .is_some_and(|s| s == label);
            if named && item.is_visible() {
                let at = item.geometry().center();
                let middle = item.map_to_native_window(at);
                ControlFlow::Break((middle.x, middle.y))
            } else {
                ControlFlow::Continue(())
            }
        })
    };
    visit(ItemRc::new_root(inner.component())).or_else(|| {
        let popups: Vec<_> = inner
            .active_popups()
            .iter()
            .map(|popup| popup.component.clone())
            .collect();
        popups
            .into_iter()
            .find_map(|popup| visit(ItemRc::new_root(popup)))
    })
}

fn tap(window: &slint::Window, (x, y): (f32, f32)) {
    let position = LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
}

#[track_caller]
fn click(window: &slint::Window, label: &str) {
    let Some(at) = find(window, label) else {
        panic!("no control labelled {label:?}");
    };
    tap(window, at);
}

/// Click a button of the question about unsaved changes. It takes no click in
/// the first half second. Nothing is drawn here, so it only appears, and that
/// time only begins, when something looks for it.
#[track_caller]
fn answer(window: &slint::Window, label: &str) {
    pump();
    assert!(find(window, label).is_some(), "no answer {label:?}");
    let shown = Instant::now();
    wait_until(Duration::from_secs(5), || {
        shown.elapsed() > Duration::from_millis(600)
    });
    click(window, label);
}

fn key(window: &slint::Window, text: impl Into<SharedString>) {
    let text = text.into();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

fn type_text(window: &slint::Window, text: &str) {
    for c in text.chars() {
        key(window, c);
    }
}

fn send_ime(window: &slint::Window, preedit: &str, commit: &str) {
    let mut event = InternalKeyEvent {
        event_type: if commit.is_empty() {
            KeyEventType::UpdateComposition
        } else {
            KeyEventType::CommitComposition
        },
        preedit_text: preedit.into(),
        ..Default::default()
    };
    event.key_event.text = commit.into();
    window.dispatch_event(WindowEvent::internal(event));
}

fn unique_test_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rosoom-update-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn test_config(base_dir: &Path) -> UpdateConfig {
    let key = parse_release_public_key(RELEASE_PUB_HEX).unwrap();
    let install_dir = base_dir.join("install");
    let staging_dir = base_dir.join("staging");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::create_dir_all(&staging_dir).unwrap();
    let mut cfg = UpdateConfig::with_dirs(
        "Rosoom",
        "رسوم",
        "0.1.4",
        "https://github.com/Hamza-Labs-Core/Rosoom/releases/latest/download/release.json",
        key,
        install_dir,
        staging_dir,
    );
    cfg.authenticode_policy = AuthenticodePolicy::RequireValid;
    cfg
}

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

fn sample_drawio_xml() -> &'static str {
    r#"<mxfile><diagram name="P1"><mxGraphModel dx="800" dy="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n2" value="Box" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="100" y="100" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#
}

type CheckFn = Box<
    dyn FnMut(
            &UpdateConfig,
            &AtomicBool,
            &AtomicBool,
        ) -> Result<Option<StagedUpdate>, TransferError>
        + Send,
>;
type HandoffFn = Box<dyn FnMut(&StagedUpdate, Lang) -> Result<(), UpdateError> + Send>;

struct ScriptedBackend {
    check_calls: AtomicUsize,
    handoff_calls: AtomicUsize,
    replaces_in_place: bool,
    check_fn: Mutex<CheckFn>,
    handoff_fn: Mutex<HandoffFn>,
}

impl ScriptedBackend {
    fn new(
        check_fn: impl FnMut(
            &UpdateConfig,
            &AtomicBool,
            &AtomicBool,
        ) -> Result<Option<StagedUpdate>, TransferError>
        + Send
        + 'static,
        handoff_fn: impl FnMut(&StagedUpdate, Lang) -> Result<(), UpdateError> + Send + 'static,
    ) -> Arc<Self> {
        Self::with_mode(false, check_fn, handoff_fn)
    }

    fn new_in_place(
        check_fn: impl FnMut(
            &UpdateConfig,
            &AtomicBool,
            &AtomicBool,
        ) -> Result<Option<StagedUpdate>, TransferError>
        + Send
        + 'static,
        handoff_fn: impl FnMut(&StagedUpdate, Lang) -> Result<(), UpdateError> + Send + 'static,
    ) -> Arc<Self> {
        Self::with_mode(true, check_fn, handoff_fn)
    }

    fn with_mode(
        replaces_in_place: bool,
        check_fn: impl FnMut(
            &UpdateConfig,
            &AtomicBool,
            &AtomicBool,
        ) -> Result<Option<StagedUpdate>, TransferError>
        + Send
        + 'static,
        handoff_fn: impl FnMut(&StagedUpdate, Lang) -> Result<(), UpdateError> + Send + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            check_calls: AtomicUsize::new(0),
            handoff_calls: AtomicUsize::new(0),
            replaces_in_place,
            check_fn: Mutex::new(Box::new(check_fn)),
            handoff_fn: Mutex::new(Box::new(handoff_fn)),
        })
    }
}

impl UpdateBackend for ScriptedBackend {
    fn check_and_stage(
        &self,
        config: &UpdateConfig,
        asked: &AtomicBool,
        cancelled: &AtomicBool,
    ) -> Result<Option<StagedUpdate>, TransferError> {
        self.check_calls.fetch_add(1, Ordering::SeqCst);
        let mut f = self.check_fn.lock().unwrap();
        f(config, asked, cancelled)
    }

    /// The windows are asked for real. Only the installer is scripted.
    fn install(
        &self,
        initiator: &Initiator,
        staged: &StagedUpdate,
        lang: Lang,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(Progress),
        check: &dyn Fn() -> Result<(), UpdateError>,
    ) -> Result<Handoff<()>, Stopped> {
        check()?;
        let run = || {
            self.handoff_calls.fetch_add(1, Ordering::SeqCst);
            (self.handoff_fn.lock().unwrap())(staged, lang)
        };
        let in_place = self.replaces_in_place;
        initiator.update(
            &staged.version,
            cancel,
            progress,
            || if in_place { Ok(()) } else { run() },
            |()| if in_place { run() } else { Ok(()) },
        )
    }

    fn handoff_replaces_in_place(&self) -> bool {
        self.replaces_in_place
    }
}

#[test]
fn editor_palette_and_banner_work_bilingually_through_single_lifecycle() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("editor-palette");
        let cfg = test_config(&dir);
        let attempt = Arc::new(AtomicUsize::new(0));
        let attempt_c = attempt.clone();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| {
                match attempt_c.fetch_add(1, Ordering::SeqCst) {
                    0 => Ok(None), // Latest
                    1 => Err(TransferError {
                        error: UpdateError::Network("offline".into()),
                        cause: TransferCause::Offline,
                    }),
                    _ => Ok(Some(sample_staged("0.2.0"))),
                }
            },
            move |_staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        assert_eq!(ui.get_update_phase(), UpdatePhase::Idle);

        // 1. Trigger from English command palette -> Latest, then toggle RTL -> Arabic text.
        ui.set_rtl(false);
        pump();
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_command_field_label());
        type_text(ui.window(), &t.get_check_for_updates());
        key(ui.window(), Key::Return);
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Latest
        });
        assert_eq!(ui.get_update_message(), "You have the latest version.");
        ui.invoke_toggle_language();
        assert_eq!(ui.get_update_message(), "لديك أحدث إصدار.");

        // 2. Trigger from Arabic command palette -> Failed -> click Try again -> Available.
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_command_field_label());
        type_text(ui.window(), &t.get_check_for_updates());
        key(ui.window(), Key::Return);
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Failed
        });
        assert!(
            ui.get_update_message()
                .contains("تعذّر الوصول إلى خادم التحديثات.")
        );

        ui.set_rtl(false);
        pump();
        assert!(
            ui.get_update_message()
                .contains("Could not reach the update server.")
        );
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_retry());
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });
        assert_eq!(ui.get_update_version(), "0.2.0");
        assert_eq!(ui.get_update_message(), "Rosoom 0.2.0 is available.");

        // Dismiss hides banner cleanly.
        click(ui.window(), &t.get_update_dismiss());
        assert_eq!(ui.get_update_phase(), UpdatePhase::Idle);

        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn editor_about_opens_from_the_command_field_and_checks_for_updates() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("editor-about");
        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(None),
            move |_staged, _lang| Ok(()),
        );
        let ui = editor_with_updater(None, test_config(&dir), backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        for (calls, rtl) in [(1, false), (2, true)] {
            ui.set_rtl(rtl);
            pump();
            let t = ui.global::<KitText>();
            click(ui.window(), &t.get_command_field_label());
            type_text(
                ui.window(),
                if rtl {
                    "حول رسوم"
                } else {
                    "About Rosoom"
                },
            );
            key(ui.window(), Key::Return);
            pump();
            // The version is shown, and copying it leaves the dialog open. The
            // test answers for the clipboard, which belongs to the computer.
            let (version, copy, copied, failed) = if rtl {
                ("الإصدار ", "نسخ رقم الإصدار", "تم النسخ", "تعذّر النسخ")
            } else {
                ("Version ", "Copy version", "Copied", "Could not copy")
            };
            let version = format!("{version}{}", env!("CARGO_PKG_VERSION"));
            assert!(find(ui.window(), &version).is_some(), "{version}");
            // The licence has room to be read, above the buttons.
            let licence = find(ui.window(), "Kubernetes · Apache 2.0").unwrap();
            let check = find(ui.window(), &t.get_check_for_updates()).unwrap();
            assert!(check.1 - licence.1 > 70., "{licence:?} {check:?}");
            for (works, answer) in [(true, copied), (false, failed)] {
                ui.on_copy_version(move || works);
                assert!(find(ui.window(), answer).is_none(), "{answer}");
                click(ui.window(), copy);
                pump();
                assert!(find(ui.window(), answer).is_some(), "{answer}");
            }
            // The dialog's own button starts the check and closes the dialog.
            click(ui.window(), &t.get_check_for_updates());
            wait_until(Duration::from_secs(5), || {
                ui.get_update_phase() == UpdatePhase::Latest
            });
            assert_eq!(backend.check_calls.load(Ordering::SeqCst), calls);
            ui.invoke_dismiss_update();
            pump();
        }
        assert!(!ui.get_kubernetes_license().is_empty());
        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn delayed_handoff_freezes_edits_ime_close_and_rejects_checks() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("delayed-handoff");
        let cfg = test_config(&dir);
        let log_file = cfg.log_file.clone().unwrap();
        let input_path = dir.join("clean.drawio");
        std::fs::write(&input_path, sample_drawio_xml()).unwrap();

        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<Result<(), UpdateError>>();
        let entered_tx = Mutex::new(Some(entered_tx));
        let release_rx = Mutex::new(release_rx);

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );

        let ui = editor_with_updater(Some(&input_path), cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);

        // Select the one node so inspector fields are enabled before freeze.
        ui.invoke_pointer(Gesture::Down, 150., 130., false);
        ui.invoke_pointer(Gesture::Up, 150., 130., false);
        assert!(ui.get_selection().node);
        assert_eq!(ui.get_nodes(), 1);
        assert!(!ui.get_dirty());

        // 1. Trigger manual check from palette and wait for Available.
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_command_field_label());
        type_text(ui.window(), &t.get_check_for_updates());
        key(ui.window(), Key::Return);
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });
        assert_eq!(backend.check_calls.load(Ordering::SeqCst), 1);

        // 2. Click "Update now" -> enters Closing and freezes editor & close.
        click(ui.window(), &t.get_update_now());
        wait_for(&entered_rx);
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Closing
        });
        assert!(ui.get_update_busy());
        assert!(ui.get_update_installing());
        assert!(!ui.get_editor_has_focus());

        // 3. Real CloseRequested, title-bar close, and discard MUST NOT close window.
        ui.window().dispatch_event(WindowEvent::CloseRequested);
        click(ui.window(), "Close");
        ui.invoke_discard();
        pump();
        assert!(
            ui.window().is_visible(),
            "CloseRequested during delayed handoff must return KeepWindowShown"
        );
        assert!(!ui.get_confirm_close());

        // 4. Attempt every mutation path, keyboard shortcut, IME, and overlapping check/dismiss.
        ui.invoke_focus_editor();
        assert!(!ui.get_editor_has_focus());
        key(ui.window(), "r");
        key(ui.window(), Key::Delete);
        send_ime(ui.window(), "漢", "");
        send_ime(ui.window(), "", "漢字");
        ui.invoke_insert(0);
        ui.invoke_edit(Field::Label, "MUTATED".into());
        ui.invoke_stage_edit(Field::Width, "250".into());
        ui.invoke_paint(Field::Fill, slint::Color::from_rgb_u8(255, 0, 0));
        ui.invoke_command(Command::AddPage);
        ui.invoke_command(Command::Remove);
        ui.invoke_pointer(Gesture::Down, 150., 130., false);
        ui.invoke_pointer(Gesture::Up, 220., 220., false);
        ui.invoke_write_file(
            dir.join("blocked.drawio").to_string_lossy().as_ref().into(),
            false,
        );

        ui.invoke_check_updates();
        ui.invoke_retry_update();
        ui.invoke_dismiss_update();
        pump();

        assert_eq!(ui.get_nodes(), 1);
        assert_eq!(ui.get_selection().label.as_str(), "Box");
        assert!(!ui.get_dirty());
        assert!(!ui.get_has_composition());
        assert!(!dir.join("blocked.drawio").exists());
        assert_eq!(backend.check_calls.load(Ordering::SeqCst), 1);
        assert_eq!(ui.get_update_phase(), UpdatePhase::Closing);

        // 5. Release handoff with Ok(()) -> window hides cleanly.
        release_tx.send(Ok(())).unwrap();
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);

        let log_text = std::fs::read_to_string(&log_file).unwrap_or_default();
        assert!(log_text.contains("handoff_started"), "log: {log_text}");
        assert!(
            log_text.contains("manual_check_rejected"),
            "log: {log_text}"
        );
        assert!(log_text.contains("dismiss_rejected"), "log: {log_text}");
        assert!(log_text.contains("handoff_succeeded"), "log: {log_text}");

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn handoff_failure_unfreezes_editor_and_restores_editing() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("handoff-failure");
        let cfg = test_config(&dir);

        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<Result<(), UpdateError>>();
        let entered_tx = Mutex::new(Some(entered_tx));
        let release_rx = Mutex::new(release_rx);

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );

        let ui = editor_with_updater(None, cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        ui.invoke_install_update();
        wait_for(&entered_rx);
        assert!(ui.get_update_installing());

        // Fail handoff -> unfreezes cleanly, keeps window visible, shows RelaunchFailed,
        // and automatically restores keyboard focus back to the editor canvas.
        release_tx
            .send(Err(UpdateError::LaunchFailed("spawn failed".into())))
            .unwrap();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::RelaunchFailed
        });
        wait_until(Duration::from_secs(5), || !ui.get_update_installing());
        pump();
        assert!(!ui.get_update_busy());
        assert!(ui.window().is_visible());
        assert!(
            ui.get_editor_has_focus(),
            "keyboard focus must automatically return to the editor canvas after handoff failure"
        );

        // Editing works again immediately, and CloseRequested asks about unsaved edits.
        ui.invoke_insert(0);
        assert_eq!(ui.get_nodes(), 1);
        assert!(ui.get_dirty());

        ui.window().dispatch_event(WindowEvent::CloseRequested);
        assert!(ui.get_confirm_close());

        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn unsaved_changes_are_asked_about_and_saving_goes_on_with_the_update() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("dirty-save-check");
        let cfg = test_config(&dir);
        let saved_cfg = cfg.clone();
        let safe_doc = dir.join("saved.drawio");

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);

        // 1. Stage available update.
        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        // 2. With unsaved changes, Update now asks. Cancelling keeps everything.
        ui.invoke_insert(0);
        assert!(ui.get_dirty());
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_now());
        wait_until(Duration::from_secs(5), || ui.get_confirm_close());
        assert!(ui.get_asking_update());
        pump();
        answer(ui.window(), "Cancel update");
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Blocked
        });
        assert_eq!(ui.get_update_message(), "The update was canceled.");
        assert!(ui.get_dirty() && !ui.get_confirm_close() && !ui.get_asking_update());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);

        // 3. Palette "Check for updates" restores Available and NEVER auto-installs/exits!
        click(ui.window(), &t.get_command_field_label());
        type_text(ui.window(), &t.get_check_for_updates());
        key(ui.window(), Key::Return);
        pump();
        assert_eq!(ui.get_update_phase(), UpdatePhase::Available);
        assert_eq!(ui.get_update_version(), "0.2.0");

        // 4. Closing the save dialog, or the window, cancels too.
        click(ui.window(), &t.get_update_now());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        pump();
        answer(ui.window(), "Save");
        assert!(ui.get_dialog_open());
        ui.set_dialog_open(false);
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Blocked
        });
        click(ui.window(), &t.get_update_retry());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        ui.window().dispatch_event(WindowEvent::CloseRequested);
        assert!(ui.get_confirm_close() && !ui.get_asking_update());
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Blocked
        });
        assert!(ui.get_confirm_close() && ui.window().is_visible());
        ui.set_confirm_close(false);
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(ui.get_dirty());

        // 5. Saving goes on with the update, and the saved diagram comes back.
        click(ui.window(), &t.get_update_retry());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        pump();
        answer(ui.window(), "Save");
        ui.invoke_write_file(safe_doc.to_string_lossy().as_ref().into(), false);
        assert!(!ui.get_dirty() && safe_doc.is_file());
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);
        assert_eq!(brought_back(ui, &saved_cfg, "0.2.0").unwrap().0, safe_doc);

        let _ = std::fs::remove_dir_all(&dir);
    });
}

/// "Save" in the question of an update writes to the open file, and the update
/// waits while the user decides about a file that another program changed.
#[test]
fn saving_for_an_update_replaces_the_open_file_and_asks_first_if_it_changed() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("save-open-file");
        let cfg = test_config(&dir);
        let saved_cfg = cfg.clone();
        let file = dir.join("plan.drawio");
        std::fs::write(&file, sample_drawio_xml()).unwrap();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );
        let ui = editor_with_updater(Some(&file), cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);
        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });
        ui.invoke_insert(0);
        assert!(ui.get_dirty());
        let elsewhere = sample_drawio_xml().replace("Box", "Changed elsewhere");
        std::fs::write(&file, &elsewhere).unwrap();

        // Leaving the question about the changed file cancels the update.
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_now());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        pump();
        answer(ui.window(), "Save");
        assert!(!ui.get_save_warning().is_empty() && !ui.get_dialog_open());
        for _ in 0..50 {
            pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ui.get_asking_update(), "the update waits for the answer");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), elsewhere);
        pump();
        key(ui.window(), Key::Escape);
        assert!(ui.get_save_warning().is_empty());
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Blocked
        });
        assert!(ui.get_dirty() && !ui.get_asking_update());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), elsewhere);
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);

        // Replacing it saves to the same file, and the update goes on.
        click(ui.window(), &t.get_update_retry());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        pump();
        answer(ui.window(), "Save");
        pump();
        click(ui.window(), "Replace anyway");
        assert!(!ui.get_dirty() && ui.get_save_warning().is_empty());
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.contains("Box") && saved != sample_drawio_xml());
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);
        assert_eq!(brought_back(ui, &saved_cfg, "0.2.0").unwrap().0, file);

        let _ = std::fs::remove_dir_all(&dir);
    });
}

/// "Save as" never writes over a file, so it says so for the open one too. An
/// update after that still asks.
#[test]
fn an_update_asks_after_save_as_onto_the_open_file() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("save-as-same-file");
        let file = dir.join("plan.drawio");
        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );
        let ui = editor_with_updater(None, test_config(&dir), backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);
        ui.invoke_insert(0);
        ui.invoke_save_as();
        ui.invoke_write_file(file.to_string_lossy().as_ref().into(), false);
        assert!(!ui.get_dirty() && !ui.get_dialog_open());
        let saved = std::fs::read(&file).unwrap();

        ui.invoke_insert(0);
        ui.invoke_save_as();
        ui.invoke_write_file(file.to_string_lossy().as_ref().into(), false);
        assert!(ui.get_dialog_open() && !ui.get_error().is_empty());
        assert!(ui.get_dirty() && std::fs::read(&file).unwrap() == saved);
        ui.set_dialog_open(false);
        ui.invoke_insert(0);

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_now());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        assert!(ui.get_confirm_close());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        answer(ui.window(), "Save");
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());
        assert!(!ui.get_dirty() && std::fs::read(&file).unwrap() != saved);
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn active_ime_composition_in_inspector_flushes_and_is_asked_about() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("ime-flush-block");
        let cfg = test_config(&dir);
        let input_path = dir.join("clean.drawio");
        std::fs::write(&input_path, sample_drawio_xml()).unwrap();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(Some(&input_path), cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);

        // Select the existing node (still clean) and stage an update.
        ui.invoke_pointer(Gesture::Down, 150., 130., false);
        ui.invoke_pointer(Gesture::Up, 150., 130., false);
        assert!(ui.get_selection().node);
        assert!(!ui.get_dirty());

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        // Focus Shape label Entry and start an uncommitted IME composition.
        click(ui.window(), "Shape label");
        assert!(
            ui.get_has_inline_focus(),
            "clicking Shape label input must focus the inspector Entry"
        );
        send_ime(ui.window(), "漢", "");
        assert!(
            ui.get_has_composition(),
            "inspector Shape label entry must report active IME composition"
        );
        assert!(!ui.get_dirty());

        // Clicking Update now must flush the IME preedit into the label, mark dirty, and ask.
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_now());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(
            ui.get_selection().label.as_str().contains('漢'),
            "IME preedit text must be preserved in node label: {:?}",
            ui.get_selection().label
        );
        assert!(ui.get_dirty());
        assert!(ui.window().is_visible());

        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn queued_completion_before_dismiss_is_rejected_and_cooperative_cancel_works() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("queued-cancel");
        let cfg = test_config(&dir);
        let log_file = cfg.log_file.clone().unwrap();

        let (queued_tx, queued_rx) = mpsc::channel::<()>();
        let queued_tx = Mutex::new(Some(queued_tx));
        let entered_coop = Arc::new(AtomicUsize::new(0));
        let cancelled_observed = Arc::new(AtomicUsize::new(0));
        let call_num = Arc::new(AtomicUsize::new(0));
        let entered_c = entered_coop.clone();
        let cancelled_c = cancelled_observed.clone();
        let call_c = call_num.clone();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, cancelled| match call_c.fetch_add(1, Ordering::SeqCst) {
                0 => {
                    // Return immediately so the worker queues its completion onto the event loop
                    // before the UI thread pumps it.
                    if let Some(tx) = queued_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    Ok(Some(sample_staged("0.9.9")))
                }
                _ => {
                    entered_c.fetch_add(1, Ordering::SeqCst);
                    let started = Instant::now();
                    while !cancelled.load(Ordering::SeqCst) {
                        assert!(
                            started.elapsed() < Duration::from_secs(5),
                            "expected cooperative cancellation flag to be set"
                        );
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    cancelled_c.fetch_add(1, Ordering::SeqCst);
                    Err(TransferError {
                        error: UpdateError::Cancelled,
                        cause: TransferCause::Stalled,
                    })
                }
            },
            move |_staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);

        // 1. Queued completion before dismiss: wait for worker return WITHOUT pumping,
        // give the worker time to enqueue its result, then dismiss/cancel!
        ui.invoke_check_updates();
        assert_eq!(ui.get_update_phase(), UpdatePhase::Checking);
        queued_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        std::thread::sleep(Duration::from_millis(40));

        // User clicks the visible Cancel button during active check BEFORE pumping queued completion!
        click(ui.window(), "Cancel update check");
        assert_eq!(ui.get_update_phase(), UpdatePhase::Idle);

        // Dismiss must invalidate the queued completion before the next poll.
        wait_until(Duration::from_secs(5), || {
            std::fs::read_to_string(&log_file)
                .unwrap_or_default()
                .contains("user_cancelled_check")
        });
        std::thread::sleep(Duration::from_millis(170));
        pump();
        assert_eq!(
            ui.get_update_phase(),
            UpdatePhase::Idle,
            "stale completion queued before dismiss must never overwrite Idle"
        );
        assert!(ui.get_update_version().is_empty());

        // 2. Cooperative cancellation via F6 -> Escape during active check.
        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            entered_coop.load(Ordering::SeqCst) == 1
                && ui.get_update_phase() == UpdatePhase::Checking
        });
        key(ui.window(), Key::F6);
        assert!(ui.get_update_banner_has_focus());
        key(ui.window(), Key::Escape);
        assert!(ui.get_editor_has_focus());
        wait_until(Duration::from_secs(5), || {
            cancelled_observed.load(Ordering::SeqCst) == 1
                && ui.get_update_phase() == UpdatePhase::Idle
        });
        assert!(!ui.get_update_busy());
        assert!(ui.get_update_message().is_empty());

        // 3. Closing window cancels an active in-flight check cooperatively.
        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            entered_coop.load(Ordering::SeqCst) == 2
                && ui.get_update_phase() == UpdatePhase::Checking
        });
        ui.window().dispatch_event(WindowEvent::CloseRequested);
        wait_until(Duration::from_secs(5), || {
            cancelled_observed.load(Ordering::SeqCst) == 2
        });

        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn install_dir_guard_protects_defaults_saves_and_exports_but_blocks_no_update() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("install-dir-guard");
        let cfg = test_config(&dir);
        let install_dir = cfg.install_dir.clone();

        // Prepare a diagram living inside the managed installation directory.
        let unsafe_file = install_dir.join("user-diagram.drawio");
        std::fs::write(&unsafe_file, sample_drawio_xml()).unwrap();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );

        // 1. Blank editor defaults are absolute and outside install_dir.
        let blank_ui = editor_with_updater(None, cfg.clone(), backend.clone()).unwrap();
        let default_save = PathBuf::from(blank_ui.get_default_save_path().as_str());
        let default_export = PathBuf::from(blank_ui.get_default_export_path().as_str());
        assert!(
            default_save.is_absolute() && !path_is_inside_dir(&default_save, &install_dir),
            "default save path must be absolute and outside install_dir: {default_save:?}"
        );
        assert!(
            default_export.is_absolute() && !path_is_inside_dir(&default_export, &install_dir),
            "default export path must be absolute and outside install_dir: {default_export:?}"
        );

        // 2. Reject save & export paths inside install_dir (direct, nested, and `..` traversal).
        blank_ui.set_rtl(false);
        blank_ui.invoke_insert(0);
        let blocked_targets = [
            (install_dir.join("new.drawio"), false),
            (install_dir.join("sub").join("nested.svg"), true),
            (
                dir.join("safe")
                    .join("..")
                    .join("install")
                    .join("escape.png"),
                true,
            ),
        ];
        for (target, export) in blocked_targets {
            blank_ui.invoke_write_file(target.to_string_lossy().as_ref().into(), export);
            assert!(
                !blank_ui.get_error().is_empty(),
                "writing to {target:?} inside install_dir must set error"
            );
            assert!(blank_ui.get_dirty());
            assert!(
                !target.exists(),
                "refused install_dir target {target:?} must not be created"
            );
        }
        let _ = blank_ui.hide();
        drop(blank_ui); // Unregister the first window before the next editor starts.

        // 3. Setup keeps the user's files, so a diagram in there updates and comes back.
        let ui = editor_with_updater(Some(&unsafe_file), cfg.clone(), backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);
        assert!(!ui.get_dirty());

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_now());
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);
        assert!(unsafe_file.exists());
        assert_eq!(brought_back(ui, &cfg, "0.2.0").unwrap().0, unsafe_file);

        let _ = std::fs::remove_dir_all(&dir);
    });
}

fn create_dir_link_or_junction(link: &Path, target: &Path) {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).unwrap();
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(target, link).is_ok() {
            return;
        }
        let status = maktab_kit::update::command_without_console("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link.to_string_lossy(),
                &target.to_string_lossy(),
            ])
            .status()
            .expect("mklink /J should execute on Windows");
        assert!(status.success(), "mklink /J failed creating {link:?}");
    }
}

fn remove_dir_link_or_junction(link: &Path) {
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(link);
    }
    #[cfg(windows)]
    {
        let _ = std::fs::remove_dir(link);
    }
}

#[test]
fn setup_handles_exports_and_nested_links_but_not_linked_roots() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("install-dir-png-symlink");
        let cfg = test_config(&dir);
        let install_dir = cfg.install_dir.clone();
        let exported_png = install_dir.join("diagram-export.png");
        std::fs::write(&exported_png, b"png-data").unwrap();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg.clone(), backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });
        let outside_target = dir.join("outside-target");
        std::fs::create_dir_all(&outside_target).unwrap();
        let nested_sub = install_dir.join("sub");
        std::fs::create_dir_all(&nested_sub).unwrap();
        let nested_link = nested_sub.join("linked");
        create_dir_link_or_junction(&nested_link, &outside_target);

        ui.invoke_install_update();
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);
        assert!(exported_png.exists());
        remove_dir_link_or_junction(&nested_link);
        let _ = std::fs::remove_dir(&nested_sub);
        let _ = ui.hide();

        // 3. Root symlink / junction at install_dir itself blocks handoff fail-closed.
        let root_link_dir = dir.join("install-root-link");
        create_dir_link_or_junction(&root_link_dir, &outside_target);
        let mut root_cfg = cfg;
        root_cfg.install_dir = root_link_dir.clone();

        let ui_root = editor_with_updater(None, root_cfg, backend.clone()).unwrap();
        ui_root.show().unwrap();
        ui_root.window().set_size(LogicalSize::new(1360., 840.));
        ui_root.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui_root.get_update_phase() == UpdatePhase::Available
        });
        ui_root.invoke_install_update();
        wait_until(Duration::from_secs(5), || {
            ui_root.get_update_phase() == UpdatePhase::Failed
        });
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);

        let _ = ui_root.hide();
        remove_dir_link_or_junction(&root_link_dir);
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn late_export_allows_handoff() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("pre-exit-install-dir");
        let cfg = test_config(&dir);
        let install_dir = cfg.install_dir.clone();
        use maktab_kit::update::owned_tree::{DEFAULT_MAX_MANIFEST_BYTES, write_manifest};
        std::fs::create_dir_all(&install_dir).unwrap();
        std::fs::write(install_dir.join("Rosoom.exe"), b"bin").unwrap();
        std::fs::write(install_dir.join("Rosoom.ico"), b"icon").unwrap();
        std::fs::write(install_dir.join("uninstall.exe"), b"uninst").unwrap();
        write_manifest(&install_dir, DEFAULT_MAX_MANIFEST_BYTES).unwrap();

        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<Result<(), UpdateError>>();
        let entered_tx = Mutex::new(Some(entered_tx));
        let release_rx = Mutex::new(release_rx);

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );

        let ui = editor_with_updater(None, cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });
        ui.invoke_install_update();
        wait_for(&entered_rx);
        assert!(ui.get_update_installing());

        std::fs::write(install_dir.join("late-export.png"), b"png").unwrap();
        release_tx.send(Ok(())).unwrap();
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());

        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn ime_composition_and_inspector_focus_block_banner_shortcuts_and_flush_at_caret() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("ime-caret-and-shortcuts");
        let cfg = test_config(&dir);
        let input_path = dir.join("clean.drawio");
        std::fs::write(&input_path, sample_drawio_xml()).unwrap();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(Some(&input_path), cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);

        // Select the existing "Box" node and stage an update.
        ui.invoke_pointer(Gesture::Down, 150., 130., false);
        ui.invoke_pointer(Gesture::Up, 150., 130., false);
        assert_eq!(ui.get_selection().label.as_str(), "Box");
        assert!(!ui.get_dirty());

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        // 1. Focus Shape label Entry; F6 and Alt+U MUST NOT steal focus while inspector input is focused.
        click(ui.window(), "Shape label");
        assert!(ui.get_has_inline_focus());

        key(ui.window(), Key::F6);
        assert!(
            !ui.get_update_banner_has_focus(),
            "F6 must not transfer focus to UpdateBanner while inspector field is focused"
        );
        assert!(ui.get_has_inline_focus());

        let alt: SharedString = Key::Alt.into();
        let u: SharedString = "u".into();
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: alt.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: u.clone() });
        pump();
        assert!(
            !ui.get_update_banner_has_focus(),
            "Alt+U must not transfer focus to UpdateBanner while inspector field is focused"
        );
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: u.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: alt.clone() });

        // Reset label back to clean "Box" before testing IME composition & caret insertion
        // (Slint's TextInput may process the rejected Alt+U keystroke as text in headless tests).
        ui.invoke_edit(Field::Label, "Box".into());
        ui.set_dirty(false);
        click(ui.window(), "Shape label");
        assert!(ui.get_has_inline_focus());

        // 2. Move caret to middle of "Box" (between "Bo" and "x") and start IME composition.
        for _ in 0..4 {
            key(ui.window(), Key::RightArrow);
        }
        key(ui.window(), Key::LeftArrow);
        send_ime(ui.window(), "漢", "");
        assert!(ui.get_has_composition());

        // F6 MUST NOT interrupt or destroy active IME composition.
        key(ui.window(), Key::F6);
        assert!(!ui.get_update_banner_has_focus());
        assert!(ui.get_has_composition());

        // Alt+U MUST NOT steal focus to UpdateBanner while composing either.
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: alt.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: u.clone() });
        pump();
        assert!(!ui.get_update_banner_has_focus());
        assert!(ui.get_has_composition());
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: u });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: alt });

        // Reset to clean "Box", place caret between "Bo" and "x", compose "漢", and verify
        // Update now flushes preedit AT CARET ("Bo漢x", NOT appended "Box漢") and asks.
        send_ime(ui.window(), "", "");
        ui.invoke_edit(Field::Label, "Box".into());
        click(ui.window(), "Shape label");
        for _ in 0..4 {
            key(ui.window(), Key::RightArrow);
        }
        key(ui.window(), Key::LeftArrow);
        send_ime(ui.window(), "漢", "");
        assert!(ui.get_has_composition());

        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_now());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            ui.get_selection().label.as_str(),
            "Bo漢x",
            "IME preedit flush must insert at current caret position instead of appending"
        );
        assert!(ui.get_dirty());

        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn authoritative_session_dirty_is_asked_about_even_when_ui_dirty_lags() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("session-dirty-guard");
        let cfg = test_config(&dir);

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        // Mutate session so authoritative session.is_dirty() is true, then desync UI dirty flag.
        ui.invoke_insert(0);
        assert!(ui.get_dirty());
        ui.set_dirty(false);
        assert!(!ui.get_dirty());

        ui.invoke_install_update();
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(ui.window().is_visible());

        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn a_view_only_file_gets_focus_back_and_returns_after_the_update() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("view-only");
        let cfg = test_config(&dir);

        // 1. A failed handoff gives the keyboard back to the drawing.
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<Result<(), UpdateError>>();
        let entered_tx = Mutex::new(Some(entered_tx));
        let release_rx = Mutex::new(release_rx);

        let failing_backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );

        let file = dir.join("orders.drawio");
        std::fs::write(&file, view_only::drawing(false, "")).unwrap();
        let ui = editor_with_updater(Some(&file), cfg.clone(), failing_backend).unwrap();
        assert!(ui.get_view_only());
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(960., 640.));
        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });
        ui.invoke_install_update();
        wait_for(&entered_rx);
        pump();
        assert!(ui.get_update_installing());
        assert!(!ui.get_editor_has_focus());

        release_tx
            .send(Err(UpdateError::LaunchFailed("spawn failed".into())))
            .unwrap();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::RelaunchFailed
        });
        wait_until(Duration::from_secs(5), || !ui.get_update_installing());
        pump();
        assert!(
            ui.get_editor_has_focus(),
            "a failed handoff must give the keyboard back to a view-only drawing"
        );
        let _ = ui.hide();

        // 2. The drawing is recorded with the page the user was on.
        let ok_backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );
        let viewed = editor_with_updater(Some(&file), cfg.clone(), ok_backend.clone()).unwrap();
        viewed.show().unwrap();
        viewed.window().set_size(LogicalSize::new(960., 640.));
        viewed.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            viewed.get_update_phase() == UpdatePhase::Available
        });
        viewed.invoke_switch_page(1);
        viewed.invoke_install_update();
        wait_until(Duration::from_secs(5), || !viewed.window().is_visible());
        assert_eq!(ok_backend.handoff_calls.load(Ordering::SeqCst), 1);
        let (path, view) = brought_back(viewed, &cfg, "0.2.0").unwrap();
        assert_eq!(path, file);
        assert!(view.starts_with("1 "), "{view}");

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn keyboard_shortcuts_focus_banner_before_modifier_release_without_breaking_tab() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("keyboard-banner");
        let cfg = test_config(&dir);

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);
        ui.invoke_focus_editor();

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        // 1. Tab inside editor does NOT hijack focus to UpdateBanner.
        assert!(ui.get_editor_has_focus());
        key(ui.window(), Key::Tab);
        assert!(!ui.get_update_banner_has_focus());
        ui.invoke_focus_editor();

        // 2. Alt+U pumped BEFORE modifier release focuses banner synchronously (no Tab timer race!).
        let alt: SharedString = Key::Alt.into();
        let u: SharedString = "u".into();
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: alt.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: u.clone() });
        pump();
        assert!(
            ui.get_update_banner_has_focus(),
            "Alt+U must focus UpdateBanner immediately even while Alt is still held"
        );
        assert!(!ui.get_editor_has_focus());
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: u });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: alt });

        // Escape restores focus to editor.
        key(ui.window(), Key::Escape);
        assert!(ui.get_editor_has_focus());
        assert!(!ui.get_update_banner_has_focus());

        // 3. F6 pumped BEFORE key release focuses banner, Tab reaches button, Escape restores editor.
        let f6: SharedString = Key::F6.into();
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: f6.clone() });
        pump();
        assert!(ui.get_update_banner_has_focus());
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: f6 });
        key(ui.window(), Key::Tab);
        key(ui.window(), Key::Escape);
        assert!(ui.get_editor_has_focus());
        assert!(!ui.get_update_banner_has_focus());

        // 4. F6 -> Return activates primary banner action directly and runs real handoff.
        key(ui.window(), Key::F6);
        assert!(ui.get_update_banner_has_focus());
        key(ui.window(), Key::Return);
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn invalid_numeric_ime_input_stays_unsaved_across_repeated_update_clicks() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("invalid-numeric-ime");
        let cfg = test_config(&dir);
        let input_path = dir.join("clean.drawio");
        std::fs::write(&input_path, sample_drawio_xml()).unwrap();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(Some(&input_path), cfg, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);

        // Select the existing node (width=120, clean) and stage an update.
        ui.invoke_pointer(Gesture::Down, 150., 130., false);
        ui.invoke_pointer(Gesture::Up, 150., 130., false);
        assert!(ui.get_selection().node);
        assert_eq!(ui.get_selection().w, 120.);
        assert!(!ui.get_dirty());

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        // Focus the numeric "W" inspector field and enter invalid numeric IME preedit "abc".
        click(ui.window(), "W");
        assert!(ui.get_has_inline_focus());
        send_ime(ui.window(), "abc", "");
        assert!(ui.get_has_composition());

        // Attempt 1: clicking "Update now" MUST fail flush, preserve the invalid draft, and ask.
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_now());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        pump();
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(ui.get_dirty(), "invalid draft must keep editor dirty");
        assert!(
            !ui.get_error().is_empty(),
            "invalid numeric draft must report validation error"
        );
        assert!(ui.window().is_visible());

        // An invalid value cannot be saved: Save cancels the update and says why.
        answer(ui.window(), "Save");
        assert!(!ui.get_dialog_open());
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Blocked
        });
        let said = ui.get_error();
        assert!(
            said.starts_with("Not saved.") && said.contains("abc"),
            "{said}"
        );
        assert!(ui.get_has_inline_focus(), "back in the field");
        for _ in 0..20 {
            pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(ui.get_error(), said, "it stays");
        assert!(ui.get_has_inline_focus(), "and so does the keyboard");

        // Attempt 2 (Retry): asks again without consuming the invalid draft!
        click(ui.window(), &t.get_update_retry());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        pump();
        ui.set_confirm_close(false);
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Blocked
        });
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(
            ui.get_dirty(),
            "repeated flush must keep invalid draft dirty"
        );
        assert!(
            !ui.invoke_flush(),
            "invalid numeric draft must remain uncommitted across repeated flushes"
        );
        assert!(ui.window().is_visible());

        // Editing another field must not drop the invalid width draft.
        ui.invoke_stage_edit(Field::Height, "90".into());
        assert!(!ui.invoke_flush(), "invalid width draft must stay pending");
        assert_eq!(ui.get_selection().h, 90., "valid height must commit");
        assert_eq!(ui.get_selection().w, 120.);
        assert!(!ui.invoke_flush());

        // Attempt 3 (restore Available via manual check, then click Update now a second time): STILL asks!
        ui.invoke_check_updates();
        pump();
        assert_eq!(ui.get_update_phase(), UpdatePhase::Available);
        click(ui.window(), &t.get_update_now());
        wait_until(Duration::from_secs(5), || ui.get_asking_update());
        pump();
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(ui.get_dirty());
        assert_eq!(
            ui.get_selection().w,
            120.,
            "invalid numeric draft must not corrupt committed node width"
        );

        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn unix_in_place_handoff_disables_further_checks_when_the_restart_fails() {
    run_on_ui_thread(|| {
        // Case 1: Unix post-replacement LaunchFailed disables further manual checks, retries, and handoffs.
        let dir1 = unique_test_dir("unix-relaunch-failed");
        let cfg1 = test_config(&dir1);
        let backend1 = ScriptedBackend::new_in_place(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| Err(UpdateError::LaunchFailed("exec failed".into())),
        );
        let ui1 = editor_with_updater(None, cfg1, backend1.clone()).unwrap();
        ui1.show().unwrap();
        ui1.window().set_size(LogicalSize::new(1360., 840.));
        ui1.set_rtl(false);

        ui1.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui1.get_update_phase() == UpdatePhase::Available
        });
        ui1.invoke_install_update();
        wait_until(Duration::from_secs(5), || {
            ui1.get_update_phase() == UpdatePhase::Latest
        });
        wait_until(Duration::from_secs(5), || !ui1.get_update_installing());
        pump();
        assert!(ui1.get_editor_has_focus());
        assert!(ui1.get_update_message().contains("Close and reopen Rosoom"));

        // Subsequent manual check, retry, and install attempts MUST all be ignored.
        ui1.invoke_retry_update();
        ui1.invoke_check_updates();
        ui1.invoke_install_update();
        pump();
        assert_eq!(backend1.check_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend1.handoff_calls.load(Ordering::SeqCst), 1);
        ui1.invoke_dismiss_update();
        assert_eq!(ui1.get_update_phase(), UpdatePhase::Idle);
        let _ = ui1.hide();
        let _ = std::fs::remove_dir_all(&dir1);

        // Case 2: Unix Ok(()) skips post-replacement install_dir revalidation and exits cleanly
        // even if the new archive placed files in install_dir during handoff.
        let dir2 = unique_test_dir("unix-ok-skip-install-dir");
        let cfg2 = test_config(&dir2);
        let install_dir2 = cfg2.install_dir.clone();
        let backend2 = ScriptedBackend::new_in_place(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_staged, _lang| {
                // Simulate newly installed file inside install_dir after replacement.
                std::fs::write(install_dir2.join("notice.txt"), b"updated").unwrap();
                Ok(())
            },
        );
        let ui2 = editor_with_updater(None, cfg2, backend2.clone()).unwrap();
        ui2.show().unwrap();
        ui2.window().set_size(LogicalSize::new(1360., 840.));
        ui2.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui2.get_update_phase() == UpdatePhase::Available
        });
        ui2.invoke_install_update();
        wait_until(Duration::from_secs(5), || !ui2.window().is_visible());
        assert_eq!(backend2.handoff_calls.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&dir2);
    });
}

#[test]
fn shared_controller_rejects_an_unsigned_feed_and_refreshes_the_banner() {
    run_on_ui_thread(|| {
        use std::io::{BufRead, BufReader, Write};
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = test_config(dir.path());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        cfg.feed_url = format!("http://{}/release.json", listener.local_addr().unwrap());
        cfg.set_allow_insecure_loopback_for_tests(true);
        let log = cfg.log_file.clone().unwrap();
        let ui = rosoom_slint::editor_with_updater(None, cfg, None).unwrap();
        ui.show().unwrap();
        ui.set_rtl(false);
        ui.invoke_check_updates();
        assert_eq!(ui.get_update_phase(), UpdatePhase::Checking);
        assert!(ui.get_update_busy());
        listener.set_nonblocking(true).unwrap();
        let mut accepted = None;
        wait_until(Duration::from_secs(5), || {
            accepted = listener.accept().ok();
            accepted.is_some()
        });
        let (mut stream, _) = accepted.unwrap();
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = BufReader::new(&stream).lines();
        assert!(
            request
                .next()
                .unwrap()
                .unwrap()
                .starts_with("GET /release.json")
        );
        for header in request {
            if header.unwrap().is_empty() {
                break;
            }
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
            .unwrap();
        drop(stream);
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Failed
        });
        let english = ui.get_update_message();
        assert!(!english.is_empty());
        assert!(!ui.get_update_busy());
        assert!(ui.get_update_version().is_empty());
        ui.set_rtl(true);
        ui.invoke_refresh_language();
        assert_ne!(english, ui.get_update_message());
        assert!(
            std::fs::read_to_string(log)
                .unwrap()
                .contains("check: started")
        );
        ui.invoke_dismiss_update();
        assert_eq!(ui.get_update_phase(), UpdatePhase::Idle);
        ui.hide().unwrap();
    });
}
