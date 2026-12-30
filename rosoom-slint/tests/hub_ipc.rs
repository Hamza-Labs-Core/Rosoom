// SPDX-License-Identifier: MPL-2.0
//! A separate process per exchange, just like the Hub. The installed app
//! must never accept this harness as an authenticated parent.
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

fn main() {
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

    let receiver = Path::new(APP);
    denied(exchange(receiver, dir, select, &[]));
    assert_eq!(dir.read_dir().unwrap().count(), 0);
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
}
