// SPDX-License-Identifier: MPL-2.0
//! Native Hub v1 input. A decoded reference or handle is never a grant.
pub mod parent;

use serde_json::Value;
use std::io::Read;

#[derive(Clone, Copy)]
pub enum Mode {
    Select,
    Request,
    Recent,
}

impl Mode {
    pub fn from_args(args: &[std::ffi::OsString]) -> Option<Self> {
        let [_, flag] = args else { return None };
        match flag.to_str()? {
            "--hub-select" => Some(Self::Select),
            "--hub-request" => Some(Self::Request),
            "--hub-recent" => Some(Self::Recent),
            _ => None,
        }
    }
}

pub enum Action {
    Status,
    Wake(u64),
    OpenRef(String),
    Recent(String),
}

pub struct Request {
    pub id: String,
    pub expires: u64,
    pub handle: String,
    pub action: Action,
}

// Require the same lowercase, hyphenated spelling as the launcher. The
// canonical encoding also gives each replay ID exactly one storage key.
fn uuid(text: &str) -> Option<&str> {
    (text.len() == 36
        && text != "00000000-0000-0000-0000-000000000000"
        && text.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        }))
    .then_some(text)
}

fn reference(text: &str) -> Option<String> {
    let mut parts = text.strip_prefix("maktab://open/")?.split('/');
    if !matches!(parts.next()?, "us" | "eu" | "me-ksa") {
        return None;
    }
    uuid(parts.next()?)?;
    uuid(parts.next()?)?;
    parts.next().is_none().then(|| text.to_owned())
}

impl Request {
    pub fn read(mode: Mode, mut input: impl Read) -> Option<Self> {
        let mut prefix = [0; 4];
        input.read_exact(&mut prefix).ok()?;
        let len = u32::from_be_bytes(prefix) as usize;
        if !(1..=65536).contains(&len) {
            return None;
        }
        let mut body = vec![0; len];
        input.read_exact(&mut body).ok()?;
        if input.read(&mut [0]).ok()? != 0 {
            return None;
        }
        let json: Value = serde_json::from_slice(&body).ok()?;
        let fields = json.as_object()?;
        // Strict flat schema (equivalent to deny_unknown_fields). None of
        // the permitted keys or scalar values contains a comma. Count the
        // separators too, since Value otherwise coalesces duplicate keys.
        if body.iter().filter(|&&b| b == b',').count() + 1 != fields.len()
            || json["v"].as_u64()? != 1
        {
            return None;
        }
        let id = uuid(json["request_id"].as_str()?)?.to_owned();
        let expires = json["expires"].as_u64()?;
        let handle = uuid(json["scope_handle"].as_str()?)?.to_owned();
        let action = match mode {
            Mode::Recent if fields.len() == 5 => {
                Action::Recent(uuid(json["bookmark"].as_str()?)?.to_owned())
            }
            Mode::Request if json["target_app"].as_str()? == "rosoom" => {
                match (json["kind"].as_str()?, fields.len()) {
                    ("Status", 6) => Action::Status,
                    ("Wake", 7) => Action::Wake(json["change_seq"].as_u64()?),
                    ("OpenRef", 7) => Action::OpenRef(reference(json["reference"].as_str()?)?),
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(Self {
            id,
            expires,
            handle,
            action,
        })
    }
}

pub enum Outcome {
    Accepted(Option<u32>),
    Busy,
    Rejected,
}

/// Only a long-lived owning receiver may accept. Recheck the active
/// handle, regional ACL and app type or resolve and revalidate the OS file
/// grant at dispatch. Never interpret a bookmark as a file name.
pub trait Receiver {
    fn dispatch(&mut self, request: &Request) -> Outcome;
}

impl Request {
    pub fn write_reply(
        &self,
        mut output: impl std::io::Write,
        outcome: Outcome,
    ) -> std::io::Result<()> {
        let (result, pending) = match outcome {
            Outcome::Accepted(count) => ("Accepted", count),
            Outcome::Busy => ("Busy", None),
            Outcome::Rejected => ("Rejected", None),
        };
        let pending = pending
            .map(|n| format!(r#","pending_count":{n}"#))
            .unwrap_or_default();
        let id = serde_json::to_string(&self.id)?;
        let body = format!(r#"{{"v":1,"request_id":{id},"result":"{result}"{pending}}}"#);
        output.write_all(&(body.len() as u32).to_be_bytes())?;
        output.write_all(body.as_bytes())?;
        output.flush()
    }
}
