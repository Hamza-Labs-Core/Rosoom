// SPDX-License-Identifier: MPL-2.0
//! A separate process per exchange, just like the Hub. The installed app
//! must never accept this harness as an authenticated parent.
#[path = "../src/bin/rosoom/hub.rs"]
mod hub;
use std::{
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const APP: &str = env!("CARGO_BIN_EXE_rosoom");
const ID: &str = "11111111-1111-1111-1111-111111111111";
const SCOPE: &str = "22222222-2222-2222-2222-222222222222";
const BOOK: &str = "33333333-3333-3333-3333-333333333333";
const NIL: &str = "00000000-0000-0000-0000-000000000000";

fn frame(body: &[u8]) -> Vec<u8> {
    let mut bytes = (body.len() as u32).to_be_bytes().to_vec();
    bytes.extend(body);
    bytes
}

fn exchange(exe: &Path, dir: &Path, mode: &str, data: &[u8]) -> Output {
    let mut child = Command::new(exe)
        .arg(mode)
        .current_dir(dir)
        .env("PIPE_TEST_LOG", dir.join("canary-logs"))
        .env("HOME", dir)
        .env("LOCALAPPDATA", dir)
        .env("XDG_STATE_HOME", dir)
        .env("ROSOOM_HUB_TEST", "canary-token")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let bytes = data.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = input.write_all(&bytes);
    });
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("child did not exit");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    writer.join().unwrap();
    let output = child.wait_with_output().unwrap();
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    for secret in ["canary", ID, SCOPE, BOOK, &*dir.to_string_lossy()] {
        assert!(!diagnostics.contains(secret));
    }
    output
}

fn denied(output: Output) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

fn check_ledger(dir: &Path, receiver: &Path, request: &str, now: u64) {
    let ledger = dir.join("hub/replay.v1");
    let call = || exchange(receiver, dir, "--hub-request", &frame(request.as_bytes()));
    std::fs::write(&ledger, b"truncated").unwrap();
    denied(call());
    let mut full = Vec::new();
    for index in 1..=4096 {
        full.extend_from_slice(format!("44444444-4444-4444-4444-{index:012x}").as_bytes());
        full.extend_from_slice(&(now + 60).to_be_bytes());
    }
    std::fs::write(&ledger, &full).unwrap();
    denied(call());
    assert_eq!(std::fs::read(&ledger).unwrap(), full);
    full[36..44].copy_from_slice(&now.to_be_bytes());
    std::fs::write(&ledger, &full).unwrap();
    assert!(call().status.success());
    assert_eq!(std::fs::metadata(&ledger).unwrap().len(), 4096 * 44);
    denied(call());
}

fn main() {
    // Only this test executable can substitute an authenticated parent.
    if let Some(mode) = rosoom_core::hub::Mode::from_args(&std::env::args_os().collect::<Vec<_>>())
    {
        let dir = std::env::current_dir().unwrap();
        if let Some(log) = std::env::var_os("PIPE_TEST_LOG") {
            rosoom_slint::log_file::start(Path::new(&log));
        }
        std::process::exit(
            if hub::run(mode, &dir, &mut hub::SignedOut) == std::process::ExitCode::SUCCESS {
                0
            } else {
                1
            },
        );
    }
    for arg in ["--help", "new", "export", "file.drawio", "--hub-select=1"] {
        assert!(rosoom_core::hub::Mode::from_args(&["rosoom".into(), arg.into()]).is_none());
    }
    let state = tempfile::tempdir().unwrap();
    let dir = state.path();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let request = format!(
        r#"{{"v":1,"request_id":"{ID}","expires":{},"scope_handle":"{SCOPE}","target_app":"rosoom","kind":"Status"}}"#,
        now + 45
    );
    let recent = format!(
        r#"{{"v":1,"request_id":"{BOOK}","expires":{},"scope_handle":"{SCOPE}","bookmark":"{BOOK}"}}"#,
        now + 45
    );
    let select = "--hub-select";
    let send = "--hub-request";
    let open = "--hub-recent";
    let status = frame(request.as_bytes());
    let bookmark = frame(recent.as_bytes());

    for (flag, input) in [
        (select, &[][..]),
        (send, status.as_slice()),
        (open, bookmark.as_slice()),
    ] {
        denied(exchange(Path::new(APP), dir, flag, input));
    }
    assert_eq!(dir.read_dir().unwrap().count(), 0);

    let exe = std::env::current_exe().unwrap();
    let receiver = exe.as_path();
    denied(exchange(receiver, dir, select, &[]));
    assert!(!dir.join("hub").exists());
    let expires = (now + 45).to_string();
    for invalid in [
        request.replace("rosoom", "nosos"),
        request.replace(ID, NIL),
        request.replace(SCOPE, NIL),
        request.replace(&expires, "1"),
        request.replace(&expires, &(now + 600).to_string()),
        request.replace("Status", "Wake"),
        request.replace("Status", "OpenRef"),
        request.replace("\"v\":1", r#""v":1,"v":1"#),
        request.replace("\"v\":1", r#""v":1,"canary-title":"canary-account/secret""#),
        request.replace(
            "\"kind\":\"Status\"",
            &format!(r#""kind":"OpenRef","reference":"maktab://open/ae/{ID}/{BOOK}""#),
        ),
    ] {
        denied(exchange(receiver, dir, send, &frame(invalid.as_bytes())));
    }
    for invalid in [
        vec![0, 0, 1],
        frame(&[0xff]),
        65537u32.to_be_bytes().to_vec(),
        status[..status.len() - 1].to_vec(),
        [status.clone(), vec![0]].concat(),
        bookmark.clone(),
    ] {
        denied(exchange(receiver, dir, send, &invalid));
    }
    denied(exchange(
        receiver,
        dir,
        open,
        &frame(recent.replace(BOOK, NIL).as_bytes()),
    ));
    denied(exchange(receiver, dir, open, &status));

    for (flag, bytes, id) in [(send, status, ID), (open, bookmark, BOOK)] {
        let first = exchange(receiver, dir, flag, &bytes);
        assert!(first.status.success());
        let reply = format!(r#"{{"v":1,"request_id":"{id}","result":"Rejected"}}"#);
        assert_eq!(first.stdout, frame(reply.as_bytes()));
        denied(exchange(receiver, dir, flag, &bytes));
    }
    denied(exchange(
        receiver,
        dir,
        open,
        &frame(recent.replacen(BOOK, ID, 1).as_bytes()),
    ));

    for (suffix, kind) in [
        ("4", r#""kind":"Wake","change_seq":8"#.to_owned()),
        (
            "5",
            format!(r#""kind":"OpenRef","reference":"maktab://open/eu/{ID}/{BOOK}""#),
        ),
    ] {
        let message = request
            .replace(ID, &ID.replacen('1', suffix, 1))
            .replace(r#""kind":"Status""#, &kind);
        let bytes = frame(message.as_bytes());
        assert!(exchange(receiver, dir, send, &bytes).status.success());
        denied(exchange(receiver, dir, send, &bytes));
    }
    check_ledger(dir, receiver, &request, now);
    let logs = std::fs::read_to_string(dir.join("canary-logs/rosoom.log")).unwrap();
    for event in ["hub.select", "hub.request", "hub.recent", "ipc.result"] {
        assert!(logs.contains(event));
    }
    for secret in ["canary", ID, BOOK, SCOPE, &*dir.to_string_lossy()] {
        assert!(!logs.contains(secret));
    }
}
