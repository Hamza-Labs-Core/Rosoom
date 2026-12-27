// SPDX-License-Identifier: MPL-2.0
//! "Update now" with several windows open. Every window is a real process of
//! its own, as in the app: this test program, copied into an install folder
//! and drawn without a display. Only the installer is replaced.
use maktab_kit::{
    settings,
    shared::{Choices, Language, Theme},
    update::{
        AuthenticodePolicy, Lang, ReleaseAsset, StagedUpdate, TransferError, UpdateConfig,
        UpdateError, command_without_console,
        peers::{Handoff, Initiator, Progress, Stopped},
        reopen,
    },
};
#[path = "support/updater.rs"]
mod updater;
use rosoom_slint::{
    EditorWindow,
    update::{RELEASE_PUB_HEX, parse_release_public_key, start_window},
};
use slint::{ComponentHandle, LogicalSize};
use std::{
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};
use updater::{UpdateBackend, editor_with_updater};

#[path = "support/view_only.rs"]
mod view_only;

/// What a window process should do: its part, its name, the test folder and
/// the file it opens, one a line.
const PART: &str = "ROSOOM_REOPEN_TEST";
/// Set by the Kit for a window it opens again.
const AGAIN: &str = "MAKTAB_UPDATE_WINDOW";
const OLD: &str = "0.1.24";
const NEW: &str = "0.2.0";

fn config(root: &Path, version: &str) -> UpdateConfig {
    let mut config = UpdateConfig::with_dirs(
        "Rosoom",
        "رسوم",
        version,
        "https://example.org/release.json",
        parse_release_public_key(RELEASE_PUB_HEX).unwrap(),
        root.join("install"),
        root.join("staging"),
    );
    config.authenticode_policy = AuthenticodePolicy::RequireValid;
    config
}

/// Write a whole file at once: another process is waiting for it.
fn publish(path: &Path, text: &str) {
    let part = path.with_extension(format!("part-{}", std::process::id()));
    std::fs::write(&part, text).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while std::fs::rename(&part, path).is_err() {
        assert!(Instant::now() < end, "cannot write {}", path.display());
        std::thread::sleep(Duration::from_millis(5));
    }
}

// ---------------------------------------------------------------------------
// A window
// ---------------------------------------------------------------------------

struct Installer(PathBuf);

impl UpdateBackend for Installer {
    fn check_and_stage(
        &self,
        _: &UpdateConfig,
        _: &AtomicBool,
        _: &AtomicBool,
    ) -> Result<Option<StagedUpdate>, TransferError> {
        Ok(Some(StagedUpdate {
            version: NEW.into(),
            target: "windows-x64".into(),
            path: self.0.join("setup"),
            asset: ReleaseAsset {
                size: 1,
                sha256: "0".repeat(64),
                url: None,
                filename: None,
            },
        }))
    }

    fn install(
        &self,
        initiator: &Initiator,
        staged: &StagedUpdate,
        _: Lang,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(Progress),
        check: &dyn Fn() -> Result<(), UpdateError>,
    ) -> Result<Handoff<()>, Stopped> {
        check()?;
        let replace = || {
            if self.0.join("broken").exists() {
                return Err(UpdateError::Io("disk".into()));
            }
            std::fs::write(self.0.join("replaced"), "").map_err(UpdateError::from)
        };
        initiator.update(&staged.version, cancel, progress, replace, |()| Ok(()))
    }
}

fn state(ui: &EditorWindow) -> String {
    format!(
        "{:?} [{}] file=[{}] page={} zoom={} x={} y={} viewed={} nodes={} dirty={} asked={} frozen={} \
         error=[{}]",
        ui.get_update_phase(),
        ui.get_update_message(),
        ui.get_doc_name(),
        ui.get_page(),
        ui.get_zoom(),
        ui.get_pan_x(),
        ui.get_pan_y(),
        ui.get_view_only(),
        ui.get_nodes(),
        ui.get_dirty(),
        ui.get_asking_update(),
        ui.get_update_installing(),
        ui.get_error(),
    )
}

/// The window process. In a normal test run this does nothing.
#[test]
fn window() {
    let Ok(part) = std::env::var(PART) else {
        return;
    };
    let mut lines = part.split('\n');
    let mut next = || lines.next().unwrap().to_owned();
    let (mut part, mut name, root, mut file) = (next(), next(), PathBuf::from(next()), next());
    if std::env::var_os(AGAIN).is_some() {
        // The Kit opened this one, without arguments, for a waiting diagram.
        if part != "new" {
            part = "old".into();
        }
        name = format!("again-{}", std::process::id());
        // The file is that of the window which opened this one.
        file.clear();
    }
    let version = if part == "new" { NEW } else { OLD };
    let config = config(&root, version);
    i_slint_backend_testing::init_integration_test_with_system_time();
    // As in `main`, before the first window. Nothing here reads or changes the
    // settings of the user.
    let own = Choices {
        language: Some(Language::English),
        theme: Some(Theme::Light),
        ..Choices::default()
    };
    settings::start_in(None, own);

    let ui = if part == "open" {
        let file = (!file.is_empty()).then(|| root.join(&file));
        let backend = Arc::new(Installer(root.clone()));
        editor_with_updater(file.as_deref(), config, backend).unwrap()
    } else {
        // As in `main`: no argument, or a file alone.
        let args: Vec<_> = (!file.is_empty())
            .then(|| root.join(&file))
            .into_iter()
            .collect();
        let (window, failed) = reopen::plain_start(&args, || Ok(config));
        match args.first() {
            Some(file) => rosoom_slint::editor(Some(file)).unwrap(),
            None => start_window(window, failed).unwrap(),
        }
    };
    ui.show().unwrap();
    ui.window().set_size(LogicalSize::new(1360., 840.));

    let path = |kind: &str| root.join(format!("{name}.{kind}"));
    let end = Instant::now() + Duration::from_secs(120);
    let mut last = String::new();
    while ui.window().is_visible() && Instant::now() < end {
        let _ = slint::quit_event_loop();
        slint::run_event_loop().unwrap();
        if let Ok(order) = std::fs::read_to_string(path("do")) {
            let mut words = order.splitn(2, ' ');
            let (verb, rest) = (words.next().unwrap(), words.next().unwrap_or_default());
            match verb {
                "page" => ui.invoke_switch_page(rest.parse().unwrap()),
                "view" => {
                    let v: Vec<f32> = rest.split(' ').map(|v| v.parse().unwrap()).collect();
                    ui.set_zoom(v[0]);
                    ui.invoke_pan_view(v[1], v[2]);
                }
                "draw" => ui.invoke_insert(0),
                "check" => ui.invoke_check_updates(),
                "update" => ui.invoke_install_update(),
                "retry" => ui.invoke_retry_update(),
                "cancel" => ui.invoke_dismiss_update(),
                "keep" => ui.set_confirm_close(false),
                "discard" => ui.invoke_discard(),
                "save" => {
                    ui.set_confirm_close(false);
                    ui.invoke_save_as();
                    let file = root.join(rest);
                    ui.invoke_write_file(file.to_string_lossy().as_ref().into(), false);
                }
                "quit" => ui.hide().unwrap(),
                _ => panic!("unknown order {order}"),
            }
            std::fs::remove_file(path("do")).unwrap();
        }
        let now = state(&ui);
        if now != last {
            publish(&path("state"), &now);
            last = now;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(Instant::now() < end, "left open: {last}");
}

// ---------------------------------------------------------------------------
// The user
// ---------------------------------------------------------------------------

struct App {
    root: PathBuf,
    windows: Vec<(String, Child)>,
}

/// `None` inside a window process, which runs only [`window`].
fn app(name: &str) -> Option<App> {
    if std::env::var_os(PART).is_some() {
        return None;
    }
    let root = std::env::temp_dir().join(format!("rosoom-reopen-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("install")).unwrap();
    std::fs::create_dir_all(root.join("staging")).unwrap();
    let root = root.canonicalize().unwrap();
    #[cfg(windows)]
    let root = PathBuf::from(root.to_str().unwrap().trim_start_matches(r"\\?\"));
    let app = App {
        root,
        windows: vec![],
    };
    std::fs::copy(std::env::current_exe().unwrap(), app.exe()).unwrap();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
    std::fs::copy(docs.join("example.drawio"), app.root.join("a.drawio")).unwrap();
    let pages = view_only::drawing(false, "");
    std::fs::write(app.root.join("viewed.drawio"), pages).unwrap();
    std::fs::copy(
        docs.join("Contract_approval.drawio"),
        app.root.join("c.drawio"),
    )
    .unwrap();
    Some(app)
}

impl App {
    fn exe(&self) -> PathBuf {
        let name = if cfg!(windows) {
            "Rosoom.exe"
        } else {
            "rosoom"
        };
        self.root.join("install").join(name)
    }

    fn start(&mut self, part: &str, name: &str, file: &str) {
        let end = Instant::now() + Duration::from_secs(5);
        let child = loop {
            let mut command = command_without_console(self.exe());
            command
                .args(["--exact", "window", "--test-threads=1"])
                .env(
                    PART,
                    format!("{part}\n{name}\n{}\n{file}", self.root.display()),
                )
                .env_remove(AGAIN)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            match command.spawn() {
                // On Unix another test may still hold the new copy open.
                Err(e)
                    if e.kind() == std::io::ErrorKind::ExecutableFileBusy
                        && Instant::now() < end =>
                {
                    std::thread::sleep(Duration::from_millis(20))
                }
                child => break child.unwrap(),
            }
        };
        self.windows.push((name.into(), child));
        self.until(name, &["Idle"]);
    }

    fn open(&mut self, name: &str, file: &str) {
        self.start("open", name, file);
    }

    fn state(&self, name: &str) -> String {
        std::fs::read_to_string(self.root.join(format!("{name}.state"))).unwrap_or_default()
    }

    /// Wait until the window shows all of this.
    fn until(&self, name: &str, all: &[&str]) {
        self.wait(name, || {
            let state = self.state(name);
            all.iter().all(|part| state.contains(part))
        });
    }

    fn wait(&self, what: &str, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done() {
            if Instant::now() > end {
                let all: Vec<_> = self
                    .windows
                    .iter()
                    .map(|(n, _)| (n, self.state(n)))
                    .collect();
                panic!("timed out: {what}\n{all:#?}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn tell(&self, name: &str, order: &str) {
        let file = self.root.join(format!("{name}.do"));
        publish(&file, order);
        self.wait(order, || !file.exists());
    }

    fn update_from(&self, name: &str) {
        self.tell(name, "check");
        self.until(name, &["Available"]);
        self.tell(name, "update");
    }

    fn all_closed(&mut self) {
        for (name, mut child) in std::mem::take(&mut self.windows) {
            let end = Instant::now() + Duration::from_secs(60);
            let status = loop {
                match child.try_wait().unwrap() {
                    Some(status) => break status,
                    None if Instant::now() > end => {
                        let _ = child.kill();
                        panic!("{name} stayed open: {}", self.state(&name));
                    }
                    None => std::thread::sleep(Duration::from_millis(20)),
                }
            };
            assert!(status.success(), "{name}: {}", self.state(&name));
        }
        assert!(self.root.join("replaced").exists());
    }

    fn all_open(&mut self) {
        for (name, child) in &mut self.windows {
            assert!(child.try_wait().unwrap().is_none(), "{name} closed");
        }
        assert!(!self.root.join("replaced").exists());
    }

    /// The states of the windows the Kit opened again.
    fn again(&self) -> Vec<String> {
        let mut states: Vec<_> = self
            .root
            .read_dir()
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter_map(|n| Some(self.state(n.strip_suffix(".state")?)))
            .collect();
        let known: Vec<_> = self.windows.iter().map(|(n, _)| self.state(n)).collect();
        states.retain(|s| !known.contains(s));
        states
    }

    /// Start the app once, as from its shortcut, and list the diagrams that
    /// come back. A second start must bring back none of them again.
    fn come_back(&mut self, part: &str, count: usize) -> Vec<String> {
        for entry in self.root.read_dir().unwrap().flatten() {
            if entry.path().extension().is_some_and(|e| e == "state") {
                std::fs::remove_file(entry.path()).unwrap();
            }
        }
        self.start(part, "first", "");
        let mut found = Vec::new();
        self.wait("the diagrams", || {
            found = self.again();
            found.push(self.state("first"));
            found.len() == count
        });
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(self.again().len() + 1, count);
        self.start(part, "second", "");
        self.until("second", &["file=[]", "error=[]"]);
        found.sort();
        found
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // Windows the Kit opened are not our children: ask them to end.
        for entry in self.root.read_dir().into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "state") {
                let _ = std::fs::write(path.with_extension("do"), "quit");
            }
        }
        let end = Instant::now() + Duration::from_secs(10);
        for (_, child) in &mut self.windows {
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        while std::fs::remove_dir_all(&self.root).is_err() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn has(states: &[String], all: &[&str]) {
    let found = states
        .iter()
        .filter(|s| all.iter().all(|part| s.contains(part)));
    assert_eq!(found.count(), 1, "{all:?} in {states:#?}");
}

#[test]
fn every_window_agrees_and_comes_back_once_where_it_was() {
    let Some(mut app) = app("all") else { return };
    app.open("a", "a.drawio");
    app.open("viewed", "viewed.drawio");
    app.open("unsaved", "");
    app.open("empty", "");
    app.tell("a", "view 1.5 40 -25");
    app.tell("viewed", "page 2");
    app.tell("viewed", "view 0.75 -12.5 8");
    app.until("viewed", &["page=2 zoom=0.75 x=-12.5 y=8"]);
    app.tell("unsaved", "draw");
    app.until("unsaved", &["dirty=true"]);

    // Nothing closes while one window still asks its user.
    app.update_from("a");
    app.until("unsaved", &["asked=true"]);
    app.until("viewed", &["Closing", "frozen=true"]);
    app.until("empty", &["frozen=true"]);
    app.until(
        "a",
        &[
            "Waiting [Checking the other Rosoom windows…]",
            "frozen=true",
        ],
    );
    app.all_open();

    app.tell("unsaved", "save new.drawio");
    app.all_closed();

    // The diagrams come back once, and the empty window does not.
    let back = app.come_back("new", 3);
    has(
        &back,
        &["file=[a.drawio]", "page=0 zoom=1.5 x=40 y=-25", "error=[]"],
    );
    has(
        &back,
        &[
            "file=[viewed.drawio]",
            "page=2 zoom=0.75 x=-12.5 y=8 viewed=true",
        ],
    );
    has(&back, &["file=[new.drawio]", "nodes=1", "dirty=false"]);
}

#[test]
fn any_cancel_keeps_every_window_and_its_changes() {
    let Some(mut app) = app("cancel") else {
        return;
    };
    app.open("a", "a.drawio");
    app.open("b", "c.drawio");
    app.open("clean", "viewed.drawio");
    app.tell("b", "draw");
    app.until("b", &["dirty=true"]);
    let drawn = app.state("b");

    // In the window that is asked.
    app.update_from("a");
    // A peer that has yet to agree is still editing its diagram.
    app.until("b", &["Idle []", "asked=true", "frozen=false"]);
    app.until("clean", &["Closing", "frozen=true"]);
    app.tell("b", "keep");
    app.until(
        "a",
        &[
            "Blocked [The update was canceled in another Rosoom window. Nothing was closed.]",
            "frozen=false",
        ],
    );
    app.until("clean", &["Idle", "frozen=false"]);
    app.until("b", &["Idle []", "asked=false", "frozen=false"]);
    assert_eq!(app.state("b"), drawn);
    app.all_open();

    // In the window that updates: the question of the other one goes away.
    app.tell("a", "retry");
    app.until("b", &["asked=true"]);
    app.tell("a", "cancel");
    app.until("a", &["The update was canceled.", "frozen=false"]);
    app.until("clean", &["Idle", "frozen=false"]);
    app.until("b", &["Idle []", "asked=false", "frozen=false"]);
    assert_eq!(app.state("b"), drawn);
    app.all_open();

    // Nothing is left behind to open these diagrams a second time.
    app.start("new", "later", "");
    app.until("later", &["file=[]", "error=[]"]);
}

#[test]
fn a_missing_file_is_named_and_the_others_still_come_back() {
    let Some(mut app) = app("gone") else { return };
    app.open("a", "a.drawio");
    app.open("b", "c.drawio");
    app.open("c", "viewed.drawio");
    // Letting the changes go brings back the diagram as it is on disk.
    app.tell("b", "draw");
    app.until("b", &["dirty=true"]);
    app.update_from("a");
    app.until("b", &["asked=true"]);
    app.tell("b", "discard");
    app.all_closed();
    std::fs::remove_file(app.root.join("a.drawio")).unwrap();

    // Opened by hand first, so the next start does not open it again.
    app.start("new", "by-hand", "viewed.drawio");
    app.until("by-hand", &["file=[viewed.drawio]"]);
    app.tell("by-hand", "quit");
    let back = app.come_back("new", 2);
    has(
        &back,
        &["file=[]", "Could not reopen “\u{2068}a.drawio\u{2069}”"],
    );
    has(&back, &["file=[c.drawio]", "dirty=false", "error=[]"]);
}

#[test]
fn a_failed_installation_opens_the_closed_windows_again() {
    let Some(mut app) = app("broken") else { return };
    app.open("a", "a.drawio");
    app.open("b", "viewed.drawio");
    app.tell("b", "page 1");
    app.tell("b", "view 2 5 6");
    app.until("b", &["page=1 zoom=2 x=5 y=6"]);
    std::fs::write(app.root.join("broken"), "").unwrap();
    app.update_from("a");
    app.until("a", &["Failed", "frozen=false", "file=[a.drawio]"]);
    app.wait("the closed window", || {
        app.again().iter().any(|s| {
            s.contains("file=[viewed.drawio]") && s.contains("page=1 zoom=2 x=5 y=6 viewed=true")
        })
    });
    assert!(!app.root.join("replaced").exists());
}
