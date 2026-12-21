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
