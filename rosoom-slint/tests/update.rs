// SPDX-License-Identifier: MPL-2.0
//! Single-lifecycle UI and controller integration tests for the hardened
//! signed in-app self-updater in `EditorWindow` and `ViewerWindow`.
use i_slint_core::{
    accessibility::AccessibleStringProperty,
    input::{InternalKeyEvent, KeyEventType},
    items::{AccessibleRole, ItemRc},
    window::WindowInner,
};
use maktab_kit::update::{
    AuthenticodePolicy, Lang, ReleaseAsset, StagedUpdate, TransferCause, TransferError,
    UpdateConfig, UpdateError,
};
use rosoom_slint::{
    Command, Field, Gesture, KitText, UpdatePhase, editor_with_updater,
    update::{RELEASE_PUB_HEX, UpdateBackend, parse_release_public_key, path_is_inside_dir},
    viewer_from_session_with_updater, viewer_with_updater,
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

type UiJob = Box<dyn FnOnce() + Send>;

/// Runs every integration test on one dedicated Slint UI thread with
/// `init_integration_test_with_system_time()` initialized once so tests are
/// isolated and thread-safe under `--test-threads=2`.
fn run_on_ui_thread(f: impl FnOnce() + Send + 'static) {
    static UI_TX: OnceLock<mpsc::Sender<UiJob>> = OnceLock::new();
    let tx = UI_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<UiJob>();
        std::thread::Builder::new()
            .name("rosoom-update-test-ui".into())
            .spawn(move || {
                i_slint_backend_testing::init_integration_test_with_system_time();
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
        resume_unwind(payload);
    }
}

fn pump() {
    let _ = slint::quit_event_loop();
    let _ = slint::run_event_loop();
}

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

fn click(window: &slint::Window, label: &str) {
    let at = find(window, label).unwrap_or_else(|| panic!("no control labelled {label:?}"));
    tap(window, at);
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
type HandoffFn =
    Box<dyn FnMut(&UpdateConfig, &StagedUpdate, Lang) -> Result<(), UpdateError> + Send>;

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
        handoff_fn: impl FnMut(&UpdateConfig, &StagedUpdate, Lang) -> Result<(), UpdateError>
        + Send
        + 'static,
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
        handoff_fn: impl FnMut(&UpdateConfig, &StagedUpdate, Lang) -> Result<(), UpdateError>
        + Send
        + 'static,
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
        handoff_fn: impl FnMut(&UpdateConfig, &StagedUpdate, Lang) -> Result<(), UpdateError>
        + Send
        + 'static,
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

    fn handoff(
        &self,
        config: &UpdateConfig,
        staged: &StagedUpdate,
        lang: Lang,
    ) -> Result<(), UpdateError> {
        self.handoff_calls.fetch_add(1, Ordering::SeqCst);
        let mut f = self.handoff_fn.lock().unwrap();
        f(config, staged, lang)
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
            move |_cfg, _staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg, false, backend.clone()).unwrap();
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
            move |_cfg, _staged, _lang| Ok(()),
        );
        let ui = editor_with_updater(None, test_config(&dir), false, backend.clone()).unwrap();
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
fn viewer_about_dialog_keyboard_route_and_close_freeze_during_handoff() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("viewer-about");
        let cfg = test_config(&dir);

        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<Result<(), UpdateError>>();
        let entered_tx = Mutex::new(Some(entered_tx));
        let release_rx = Mutex::new(release_rx);

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );

        let doc = rosoom_core::parse(include_bytes!("../../docs/example.drawio")).unwrap();
        let ui = viewer_with_updater(doc, None, cfg, false, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(960., 640.));
        ui.set_rtl(false);

        // Open About dialog and click Check for updates.
        click(ui.window(), "حول رسوم");
        pump();
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_check_for_updates());
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });
        assert_eq!(backend.check_calls.load(Ordering::SeqCst), 1);

        // Alt+U pumped BEFORE modifier release focuses banner immediately without race.
        let alt: SharedString = Key::Alt.into();
        let u: SharedString = "u".into();
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: alt.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: u.clone() });
        pump();
        assert!(
            ui.get_update_banner_has_focus(),
            "Alt+U must focus viewer UpdateBanner before modifier release"
        );
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: u });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: alt });

        // Escape restores focus to viewer.
        key(ui.window(), Key::Escape);
        assert!(ui.get_viewer_has_focus());
        assert!(!ui.get_update_banner_has_focus());

        // F6 -> Return starts delayed handoff; CloseRequested MUST return KeepWindowShown.
        key(ui.window(), Key::F6);
        assert!(ui.get_update_banner_has_focus());
        key(ui.window(), Key::Return);
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("viewer handoff worker should start");
        assert!(ui.get_update_installing());
        assert_eq!(ui.get_update_phase(), UpdatePhase::Closing);

        ui.window().dispatch_event(WindowEvent::CloseRequested);
        pump();
        assert!(
            ui.window().is_visible(),
            "ViewerWindow CloseRequested must return KeepWindowShown while installing"
        );

        release_tx.send(Ok(())).unwrap();
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);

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
            move |_cfg, _staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );

        let ui = editor_with_updater(Some(&input_path), cfg, false, backend.clone()).unwrap();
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
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("handoff worker should start");
        assert_eq!(ui.get_update_phase(), UpdatePhase::Closing);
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
            move |_cfg, _staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );

        let ui = editor_with_updater(None, cfg, false, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        ui.invoke_install_update();
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(ui.get_update_installing());

        // Fail handoff -> unfreezes cleanly, keeps window visible, shows RelaunchFailed,
        // and automatically restores keyboard focus back to the editor canvas.
        release_tx
            .send(Err(UpdateError::LaunchFailed("spawn failed".into())))
            .unwrap();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::RelaunchFailed
        });
        assert!(!ui.get_update_installing());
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
fn handoff_pre_exit_revalidation_aborts_exit_when_dirty_or_dialog_open() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("pre-exit-revalidation");
        let cfg = test_config(&dir);
        let log_file = cfg.log_file.clone().unwrap();

        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<Result<(), UpdateError>>();
        let entered_tx = Mutex::new(Some(entered_tx));
        let release_rx = Mutex::new(release_rx);

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );

        let ui = editor_with_updater(None, cfg, false, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        ui.invoke_install_update();
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(ui.get_update_installing());

        // Simulate unexpected dirty mutation right before handoff completes.
        ui.set_dirty(true);
        release_tx.send(Ok(())).unwrap();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Blocked
        });
        assert!(
            ui.window().is_visible(),
            "pre-exit revalidation must abort close when diagram became dirty"
        );
        assert!(!ui.get_update_installing());
        assert!(!ui.get_update_busy());

        let log_text = std::fs::read_to_string(&log_file).unwrap_or_default();
        assert!(
            log_text.contains("handoff_aborted_dirty"),
            "log: {log_text}"
        );

        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn dirty_blocked_then_save_then_palette_check_stays_available_without_handoff() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("dirty-save-check");
        let cfg = test_config(&dir);
        let safe_doc = dir.join("saved.drawio");

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg, false, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);

        // 1. Stage available update.
        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });

        // 2. Make an unsaved diagram edit -> Update now blocks cleanly.
        ui.invoke_insert(0);
        assert!(ui.get_dirty());
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_now());
        assert_eq!(ui.get_update_phase(), UpdatePhase::Blocked);
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);

        // 3. Save cleanly to a safe path.
        ui.invoke_write_file(safe_doc.to_string_lossy().as_ref().into(), false);
        assert!(!ui.get_dirty());
        assert!(safe_doc.is_file());

        // 4. Palette "Check for updates" restores Available and NEVER auto-installs/exits!
        click(ui.window(), &t.get_command_field_label());
        type_text(ui.window(), &t.get_check_for_updates());
        key(ui.window(), Key::Return);
        pump();

        assert_eq!(ui.get_update_phase(), UpdatePhase::Available);
        assert_eq!(ui.get_update_version(), "0.2.0");
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(ui.window().is_visible());

        // 5. Explicit "Update now" now proceeds cleanly.
        click(ui.window(), &t.get_update_now());
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn active_ime_composition_in_inspector_flushes_and_blocks_handoff() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("ime-flush-block");
        let cfg = test_config(&dir);
        let input_path = dir.join("clean.drawio");
        std::fs::write(&input_path, sample_drawio_xml()).unwrap();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(Some(&input_path), cfg, false, backend.clone()).unwrap();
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

        // Clicking Update now must flush the IME preedit into the label, mark dirty, and block handoff.
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_now());

        assert_eq!(ui.get_update_phase(), UpdatePhase::Blocked);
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
            move |_cfg, _staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg, false, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));
        ui.set_rtl(false);

        // 1. Queued completion before dismiss: wait for worker return WITHOUT pumping,
        // give worker a brief moment to post upgrade_in_event_loop, then dismiss/cancel!
        ui.invoke_check_updates();
        assert_eq!(ui.get_update_phase(), UpdatePhase::Checking);
        queued_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        std::thread::sleep(Duration::from_millis(40));

        // User clicks the visible Cancel button during active check BEFORE pumping queued completion!
        click(ui.window(), "Cancel update check");
        assert_eq!(ui.get_update_phase(), UpdatePhase::Idle);

        // Now pump until the stale queued completion runs and is deterministically rejected!
        wait_until(Duration::from_secs(5), || {
            std::fs::read_to_string(&log_file)
                .unwrap_or_default()
                .contains("stale_check_completion_ignored")
        });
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
fn install_dir_guard_protects_defaults_saves_exports_and_update_handoff() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("install-dir-guard");
        let cfg = test_config(&dir);
        let install_dir = cfg.install_dir.clone();
        let log_file = cfg.log_file.clone().unwrap();

        // Prepare a diagram living inside the managed installation directory.
        let unsafe_file = install_dir.join("user-diagram.drawio");
        std::fs::write(&unsafe_file, sample_drawio_xml()).unwrap();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| Ok(()),
        );

        // 1. Blank editor defaults are absolute and outside install_dir.
        let blank_ui = editor_with_updater(None, cfg.clone(), false, backend.clone()).unwrap();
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

        // 3. Opening a clean diagram inside install_dir blocks update handoff until saved outside!
        let ui = editor_with_updater(Some(&unsafe_file), cfg, false, backend.clone()).unwrap();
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
        assert_eq!(ui.get_update_phase(), UpdatePhase::Blocked);
        assert!(
            ui.get_update_message()
                .contains("outside the Rosoom installation folder"),
            "unexpected blocked message: {}",
            ui.get_update_message()
        );
        assert!(ui.get_update_message().contains("user-diagram.drawio"));
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(ui.window().is_visible());

        let log_text = std::fs::read_to_string(&log_file).unwrap_or_default();
        assert!(
            log_text.contains("handoff_blocked_install_dir"),
            "log: {log_text}"
        );

        // Saving a copy outside releases the active path. Setup preserves the original.
        let safe_copy = dir.join("relocated.drawio");
        ui.invoke_write_file(safe_copy.to_string_lossy().as_ref().into(), false);
        assert!(safe_copy.is_file());
        assert!(!ui.get_dirty());

        assert!(unsafe_file.exists());
        click(ui.window(), &t.get_update_retry());
        wait_until(Duration::from_secs(5), || !ui.window().is_visible());
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 1);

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
            move |_cfg, _staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg.clone(), false, backend.clone()).unwrap();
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

        let ui_root = editor_with_updater(None, root_cfg, false, backend.clone()).unwrap();
        ui_root.show().unwrap();
        ui_root.window().set_size(LogicalSize::new(1360., 840.));
        ui_root.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui_root.get_update_phase() == UpdatePhase::Available
        });
        ui_root.invoke_install_update();
        assert_eq!(
            ui_root.get_update_phase(),
            UpdatePhase::Blocked,
            "root symlink/junction at install_dir must block update handoff"
        );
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
            move |_cfg, _staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );

        let ui = editor_with_updater(None, cfg, false, backend.clone()).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(1360., 840.));

        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });
        ui.invoke_install_update();
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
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
            move |_cfg, _staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(Some(&input_path), cfg, false, backend.clone()).unwrap();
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
        // Update now flushes preedit AT CARET ("Bo漢x", NOT appended "Box漢") and blocks handoff.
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
        assert_eq!(ui.get_update_phase(), UpdatePhase::Blocked);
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
fn authoritative_session_dirty_blocks_handoff_even_when_ui_dirty_lags() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("session-dirty-guard");
        let cfg = test_config(&dir);

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg, false, backend.clone()).unwrap();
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
        assert_eq!(
            ui.get_update_phase(),
            UpdatePhase::Blocked,
            "authoritative session.is_dirty() must block handoff even if UI dirty flag is false"
        );
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(ui.window().is_visible());

        let _ = ui.hide();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn viewer_handoff_failure_restores_focus_and_viewer_path_guards_install_dir() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("viewer-focus-and-path");
        let cfg = test_config(&dir);
        let install_dir = cfg.install_dir.clone();

        // 1. Viewer handoff failure automatically restores keyboard focus to viewer canvas.
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<Result<(), UpdateError>>();
        let entered_tx = Mutex::new(Some(entered_tx));
        let release_rx = Mutex::new(release_rx);

        let failing_backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );

        let doc = rosoom_core::parse(sample_drawio_xml().as_bytes()).unwrap();
        let ui = viewer_with_updater(doc, None, cfg.clone(), false, failing_backend).unwrap();
        ui.show().unwrap();
        ui.window().set_size(LogicalSize::new(960., 640.));
        ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::Available
        });
        ui.invoke_install_update();
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        pump();
        assert!(ui.get_update_installing());
        assert!(!ui.get_viewer_has_focus());

        release_tx
            .send(Err(UpdateError::LaunchFailed("spawn failed".into())))
            .unwrap();
        wait_until(Duration::from_secs(5), || {
            ui.get_update_phase() == UpdatePhase::RelaunchFailed
        });
        assert!(!ui.get_update_installing());
        assert!(
            ui.get_viewer_has_focus(),
            "ViewerWindow must automatically restore keyboard focus after handoff failure"
        );
        let _ = ui.hide();

        // 2. viewer_from_session_with_updater propagates file path and blocks updates when inside install_dir.
        let unsafe_file = install_dir.join("viewed-in-install.drawio");
        std::fs::write(&unsafe_file, sample_drawio_xml()).unwrap();
        let session =
            rosoom_core::edit::DiagramSession::from_drawio(sample_drawio_xml().as_bytes()).unwrap();
        let ok_backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| Ok(()),
        );
        let viewer_ui = viewer_from_session_with_updater(
            &session,
            Some(unsafe_file.clone()),
            cfg,
            false,
            ok_backend.clone(),
        )
        .unwrap();
        viewer_ui.show().unwrap();
        viewer_ui.window().set_size(LogicalSize::new(960., 640.));
        viewer_ui.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            viewer_ui.get_update_phase() == UpdatePhase::Available
        });
        viewer_ui.invoke_install_update();
        assert_eq!(
            viewer_ui.get_update_phase(),
            UpdatePhase::Blocked,
            "viewer opened from a diagram inside install_dir must block update handoff"
        );
        assert_eq!(ok_backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(viewer_ui.window().is_visible());

        let _ = viewer_ui.hide();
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
            move |_cfg, _staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(None, cfg, false, backend.clone()).unwrap();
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
fn invalid_numeric_ime_input_stays_blocked_across_repeated_update_clicks_without_losing_draft() {
    run_on_ui_thread(|| {
        let dir = unique_test_dir("invalid-numeric-ime");
        let cfg = test_config(&dir);
        let input_path = dir.join("clean.drawio");
        std::fs::write(&input_path, sample_drawio_xml()).unwrap();

        let backend = ScriptedBackend::new(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| Ok(()),
        );

        let ui = editor_with_updater(Some(&input_path), cfg, false, backend.clone()).unwrap();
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

        // Attempt 1: clicking "Update now" MUST fail flush, preserve the invalid draft, and block handoff.
        let t = ui.global::<KitText>();
        click(ui.window(), &t.get_update_now());
        pump();
        assert_eq!(ui.get_update_phase(), UpdatePhase::Blocked);
        assert_eq!(backend.handoff_calls.load(Ordering::SeqCst), 0);
        assert!(ui.get_dirty(), "invalid draft must keep editor dirty");
        assert!(
            !ui.get_error().is_empty(),
            "invalid numeric draft must report validation error"
        );
        assert!(ui.window().is_visible());

        // Attempt 2 (Retry on Blocked banner): MUST STILL stay blocked without consuming the invalid draft!
        click(ui.window(), &t.get_update_retry());
        pump();
        assert_eq!(ui.get_update_phase(), UpdatePhase::Blocked);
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

        // Attempt 3 (restore Available via manual check, then click Update now a second time): STILL blocked!
        ui.invoke_check_updates();
        pump();
        assert_eq!(ui.get_update_phase(), UpdatePhase::Available);
        click(ui.window(), &t.get_update_now());
        pump();
        assert_eq!(ui.get_update_phase(), UpdatePhase::Blocked);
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
fn unix_in_place_handoff_disables_further_checks_and_skips_post_replacement_install_dir_scan() {
    run_on_ui_thread(|| {
        // Case 1: Unix post-replacement LaunchFailed disables further manual checks, retries, and handoffs.
        let dir1 = unique_test_dir("unix-relaunch-failed");
        let cfg1 = test_config(&dir1);
        let backend1 = ScriptedBackend::new_in_place(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| Err(UpdateError::LaunchFailed("exec failed".into())),
        );
        let ui1 = editor_with_updater(None, cfg1, false, backend1.clone()).unwrap();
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
        assert!(!ui1.get_update_installing());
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
            move |_cfg, _staged, _lang| {
                // Simulate newly installed file inside install_dir after replacement.
                std::fs::write(install_dir2.join("notice.txt"), b"updated").unwrap();
                Ok(())
            },
        );
        let ui2 = editor_with_updater(None, cfg2, false, backend2.clone()).unwrap();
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

        // Case 3: Unix Ok(()) when editor became dirty during replacement unfreezes and stays open
        // WITHOUT a retryable staged update, and ignores further checks/installs.
        let dir3 = unique_test_dir("unix-ok-dirty");
        let cfg3 = test_config(&dir3);
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<Result<(), UpdateError>>();
        let entered_tx = Mutex::new(Some(entered_tx));
        let release_rx = Mutex::new(release_rx);
        let backend3 = ScriptedBackend::new_in_place(
            move |_cfg, _asked, _cancelled| Ok(Some(sample_staged("0.2.0"))),
            move |_cfg, _staged, _lang| {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap()
            },
        );
        let ui3 = editor_with_updater(None, cfg3, false, backend3.clone()).unwrap();
        ui3.show().unwrap();
        ui3.window().set_size(LogicalSize::new(1360., 840.));
        ui3.invoke_check_updates();
        wait_until(Duration::from_secs(5), || {
            ui3.get_update_phase() == UpdatePhase::Available
        });
        ui3.invoke_install_update();
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        ui3.set_dirty(true);
        release_tx.send(Ok(())).unwrap();
        wait_until(Duration::from_secs(5), || !ui3.get_update_installing());
        assert!(ui3.window().is_visible());
        assert_eq!(ui3.get_update_phase(), UpdatePhase::Idle);
        ui3.invoke_check_updates();
        ui3.invoke_install_update();
        pump();
        assert_eq!(backend3.check_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend3.handoff_calls.load(Ordering::SeqCst), 1);
        let _ = ui3.hide();
        let _ = std::fs::remove_dir_all(&dir3);
    });
}
