// SPDX-License-Identifier: MPL-2.0
//! One authenticated pipe exchange, without console attachment or UI startup.
use rosoom_core::hub::{Mode, Outcome, Receiver, Request};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};

/// The standalone app has no connected account or OS bookmark grants.
/// Never synthesize a scope from the request or the recent-files list.
pub struct SignedOut;
impl Receiver for SignedOut {
    fn dispatch(&mut self, _: &Request) -> Outcome {
        Outcome::Rejected
    }
}

pub fn run(mode: Mode, state: &Path, receiver: &mut impl Receiver) -> ExitCode {
    let success = exchange(mode, state, receiver).is_some();
    match mode {
        Mode::Select => {
            tracing::info!(name: "hub.select", target: "rosoom::hub", success, "hub.select")
        }
        Mode::Request => {
            tracing::info!(name: "hub.request", target: "rosoom::hub", success, "hub.request")
        }
        Mode::Recent => {
            tracing::info!(name: "hub.recent", target: "rosoom::hub", success, "hub.recent")
        }
    }
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn exchange(mode: Mode, state: &Path, receiver: &mut impl Receiver) -> Option<()> {
    if matches!(mode, Mode::Select) {
        return None;
    }
    let request = Request::read(mode, io::stdin().lock())?;
    reserve(state, &request)?;
    let outcome = receiver.dispatch(&request);
    tracing::info!(name: "ipc.result", target: "rosoom::hub", accepted = matches!(outcome, Outcome::Accepted(_)), "ipc.result");
    request.write_reply(io::stdout().lock(), outcome).ok()
}

const CAPACITY: usize = 4096;
const RECORD: usize = 36 + 8;

// Keep a stable lock separate from the atomically replaced ledger. Child
// crashes release the OS lock. A full live set or unreadable state fails
// closed instead of evicting a still-valid ID.
fn reserve(state: &Path, request: &Request) -> Option<()> {
    let folder = state.join("hub");
    fs::create_dir_all(&folder).ok()?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join("replay.lock"))
        .ok()?;
    lock.try_lock().ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    if request.expires <= now || request.expires - now > 60 {
        return None;
    }
    let path = folder.join("replay.v1");
    let mut previous = Vec::new();
    match File::open(&path) {
        Ok(file) => {
            file.take((CAPACITY * RECORD + 1) as u64)
                .read_to_end(&mut previous)
                .ok()?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    let (records, tail) = previous.as_chunks::<RECORD>();
    if !tail.is_empty() {
        return None;
    }
    let mut next = Vec::new();
    for record in records {
        let (id, expiry) = record.split_at(36);
        if u64::from_be_bytes(expiry.try_into().ok()?) > now {
            if id == request.id.as_bytes() {
                return None;
            }
            next.extend_from_slice(record);
        }
    }
    if next.len() >= CAPACITY * RECORD {
        return None;
    }
    next.extend_from_slice(request.id.as_bytes());
    next.extend_from_slice(&request.expires.to_be_bytes());
    let mut file = tempfile::NamedTempFile::new_in(&folder).ok()?;
    file.write_all(&next).ok()?;
    file.as_file().sync_all().ok()?;
    file.persist(path).ok()?;
    #[cfg(unix)]
    File::open(&folder).ok()?.sync_all().ok()?;
    Some(())
}
