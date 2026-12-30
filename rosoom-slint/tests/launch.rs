// SPDX-License-Identifier: MPL-2.0
//! The app as it is started. On Windows it is a GUI program, with no console
//! window of its own; an error still reaches standard error and ends the
//! app.
use std::{
    ffi::OsStr,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

const EXE: &str = env!("CARGO_BIN_EXE_rosoom");

/// Runs the app with its three streams redirected, as a script does, and
/// waits for it to end. A window or a message box left open fails the test.
fn run<I, S>(args: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut child = Command::new(EXE)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            panic!("the app did not end: it waits on a window or a message box");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

/// The app is a GUI program on Windows: started from the Start menu, it
/// opens no console window. The subsystem is a field of the PE header.
#[cfg(windows)]
#[test]
fn the_app_is_a_gui_program_on_windows() {
    let exe = std::fs::read(EXE).unwrap();
    let word = |at: usize| u16::from_le_bytes([exe[at], exe[at + 1]]);
    // The PE header is where the DOS header says, at 0x3c.
    let pe = u32::from_le_bytes(exe[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&exe[pe..pe + 4], b"PE\0\0");
    // After the signature (4 bytes) and the COFF header (20), the optional
    // header holds the subsystem at 68: 2 is GUI, 3 is the console.
    assert_eq!(word(pe + 4 + 20 + 68), 2, "{EXE} opens a console window");
}

#[test]
fn an_error_reaches_standard_error_and_ends_the_app() {
    // With standard error redirected there is no message box to wait on.
    let missing = std::env::temp_dir().join(format!("rosoom-none-{}.drawio", std::process::id()));
    let _ = std::fs::remove_file(&missing);
    let failed = run([missing.as_os_str()]);
    assert!(!failed.status.success());
    // The error names the file that could not be opened.
    let said = String::from_utf8_lossy(&failed.stderr);
    let name = missing.file_name().unwrap().to_string_lossy();
    assert!(said.contains(&*name), "{said}");
}

#[test]
fn cli_snapshot_rejects_install_dir_and_existing_files() {
    let base = std::env::temp_dir().join(format!("rosoom-cli-launch-snap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let sample = base.join("sample.drawio");
    let outside = base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(&sample, include_bytes!("../../docs/example.drawio")).unwrap();

    #[cfg(windows)]
    let (env_key, env_root, install_dir) = (
        "LOCALAPPDATA",
        base.join("localappdata"),
        base.join("localappdata").join("Programs").join("Rosoom"),
    );
    #[cfg(target_os = "macos")]
    let (env_key, env_root, install_dir) = (
        "HOME",
        base.join("home"),
        base.join("home")
            .join("Library/Application Support/HamzaLabs/Rosoom/app"),
    );
    #[cfg(all(unix, not(target_os = "macos")))]
    let (env_key, env_root, install_dir) = (
        "XDG_DATA_HOME",
        base.join("xdg"),
        base.join("xdg")
            .join("HamzaLabs")
            .join("Rosoom")
            .join("app"),
    );
    std::fs::create_dir_all(&install_dir).unwrap();

    let run_with_env = |args: [&OsStr; 2]| {
        let mut child = Command::new(EXE)
            .args(args)
            .env(env_key, &env_root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let started = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if started.elapsed() > Duration::from_secs(30) {
                let _ = child.kill();
                panic!("CLI snapshot rejection did not exit promptly");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        child.wait_with_output().unwrap()
    };

    // 1. Rejects snapshot output inside the managed installation directory.
    let unsafe_png = install_dir.join("snap.png");
    let out = run_with_env([sample.as_os_str(), unsafe_png.as_os_str()]);
    assert!(
        !out.status.success(),
        "CLI snapshot into install_dir must fail"
    );
    assert!(
        !unsafe_png.exists(),
        "refused snapshot file must not be created inside install_dir"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("installation folder"),
        "unexpected stderr: {stderr}"
    );

    // 2. Refuses to overwrite an existing file outside install_dir.
    let existing_png = outside.join("existing.png");
    std::fs::write(&existing_png, b"do-not-overwrite").unwrap();
    let out = run_with_env([sample.as_os_str(), existing_png.as_os_str()]);
    assert!(
        !out.status.success(),
        "CLI snapshot over existing file must fail"
    );
    assert_eq!(
        std::fs::read(&existing_png).unwrap(),
        b"do-not-overwrite",
        "existing file must stay untouched"
    );

    let _ = std::fs::remove_dir_all(&base);
}

/// `rosoom FILE OUT.odg` writes the diagram in another format, without a
/// window, and the log tells that without the name of any file.
#[test]
fn a_file_is_converted_from_the_terminal() {
    let base = tempfile::tempdir().unwrap();
    let state = base.path().join("state");
    let sample = base.path().join("canary-plan.drawio");
    std::fs::write(&sample, include_bytes!("../../docs/example.drawio")).unwrap();
    let convert = |from: &std::path::Path, to: &std::path::Path| {
        Command::new(EXE)
            .args([from, to])
            .env("LOCALAPPDATA", &state)
            .env("XDG_STATE_HOME", &state)
            .env("HOME", &state)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let mut from = sample.clone();
    for ext in ["odg", "fodg", "mmd", "dot", "drawio"] {
        let to = base.path().join(format!("canary-new.{ext}"));
        let done = convert(&from, &to);
        let said = String::from_utf8_lossy(&done.stderr);
        assert!(done.status.success(), "{ext}: {said}");
        assert!(to.metadata().unwrap().len() > 0);
        from = to;
    }
    // Nothing is replaced.
    let before = std::fs::read(&from).unwrap();
    assert!(!convert(&sample, &from).status.success());
    assert_eq!(std::fs::read(&from).unwrap(), before);

    let app = if cfg!(target_os = "macos") {
        state.join("Library/Application Support/Rosoom")
    } else {
        state.join("Rosoom")
    };
    let log = std::fs::read_to_string(app.join("logs").join("rosoom.log")).unwrap();
    assert!(log.contains("write{format=odg pages="), "{log}");
    assert!(log.contains("converted a diagram to=mermaid"), "{log}");
    assert!(!log.contains("canary"), "{log}");
}

#[test]
fn only_a_single_hub_flag_is_private() {
    // The existing CLI treats these as file names. A second argument
    // still selects conversion, including when the input looks like a flag.
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.odg");
    for name in [
        "--help",
        "new",
        "export",
        "--hub-request",
        "--hub-recent",
        "--hub-select",
    ] {
        let failed = run([OsStr::new(name), out.as_os_str()]);
        assert!(!failed.status.success());
        assert!(
            !failed.stderr.is_empty(),
            "missing CLI diagnostic for {name}"
        );
        assert!(!out.exists());
    }
}

#[test]
fn ci_reuses_workspace_builds_and_only_saves_main_caches() {
    let manifest = include_str!("../../Cargo.toml");
    let (_, overrides) = manifest.split_once("[profile.dev.package.\"*\"]").unwrap();
    assert_eq!(
        overrides.lines().find(|line| !line.trim().is_empty()),
        Some("opt-level = 2")
    );

    let ci = include_str!("../../.github/workflows/ci.yml");
    let caches = ci.matches("uses: Swatinem/rust-cache@").count();
    assert!(caches > 0);
    assert_eq!(
        ci.matches("save-if: ${{ github.ref == 'refs/heads/main' }}")
            .count(),
        caches
    );
    assert!(!ci.contains("SLINT_EMIT_DEBUG_INFO"));
    assert!(!ci.contains("-p rosoom-slint --test"));
    assert!(!ci.contains("-p rosoom-render --test"));
}
