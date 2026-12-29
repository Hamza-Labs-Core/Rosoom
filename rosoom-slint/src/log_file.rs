// SPDX-License-Identifier: MPL-2.0
//! What the app did, in a file of its own that never grows far.
//!
//! The file is for finding out what went wrong, so it has what was done, how
//! much and whether it worked. It never has the words of the user: a text in an
//! event can be the name of a file or quote a diagram, so only the names of
//! formats and the like are written, and `…` in place of any other text.
use std::{
    cell::RefCell,
    collections::HashMap,
    fmt::{Debug, Write as _},
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};
use tracing::{
    Event, Level, Metadata, Subscriber,
    field::{Field, Visit},
    level_filters::LevelFilter,
    span::{Attributes, Id, Record},
    subscriber::Interest,
};

/// The size at which the file gives way to a new one.
pub const LARGEST: u64 = 1024 * 1024;
/// How many files from before are kept.
const KEPT: usize = 2;
const NAME: &str = "rosoom.log";

/// The fields whose text is a word of Rosoom itself.
const OWN_WORDS: [&str; 5] = ["format", "from", "to", "reason", "source"];

thread_local! {
    /// The spans this thread is in, the outer ones first.
    static INSIDE: RefCell<Vec<u64>> = const { RefCell::new(vec![]) };
}

struct Span {
    name: &'static str,
    fields: String,
    owners: usize,
}

/// Writes the events of Rosoom to a file. Every event opens the file anew, so
/// that windows, each a process of its own, can share it.
pub struct FileLog {
    folder: PathBuf,
    largest: u64,
    next: AtomicU64,
    spans: Mutex<HashMap<u64, Span>>,
    writing: Mutex<()>,
}

/// Write the log in `folder` until the app ends. Without a place for it the
/// app works as well.
pub fn start(folder: &Path) {
    if let Ok(log) = FileLog::new(folder, LARGEST) {
        let _ = tracing::subscriber::set_global_default(log);
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FileLog {
    pub fn new(folder: &Path, largest: u64) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let log = Self {
            folder: folder.to_owned(),
            largest,
            next: AtomicU64::new(1),
            spans: Mutex::default(),
            writing: Mutex::default(),
        };
        log.open()?;
        Ok(log)
    }

    fn open(&self) -> io::Result<File> {
        let file = self.folder.join(NAME);
        OpenOptions::new().create(true).append(true).open(file)
    }

    fn older(&self, age: usize) -> PathBuf {
        self.folder.join(format!("rosoom.{age}.log"))
    }

    fn write(&self, line: &str) -> io::Result<()> {
        let _one = locked(&self.writing);
        let mut file = self.open()?;
        let size = file.metadata()?.len();
        if size > 0 && size + line.len() as u64 > self.largest {
            drop(file);
            for age in (1..KEPT).rev() {
                let _ = fs::rename(self.older(age), self.older(age + 1));
            }
            // Another window may have done it just now. Then this one is short.
            fs::rename(self.folder.join(NAME), self.older(1))?;
            file = self.open()?;
        }
        file.write_all(line.as_bytes())
    }
}

/// A time as in `2026-12-29T08:30:00Z`.
fn stamp(at: SystemTime) -> String {
    let at = chrono::DateTime::<chrono::Utc>::from(at);
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// The fields of an event or a span, as ` name=value` each.
#[derive(Default)]
struct Fields {
    message: String,
    text: String,
    /// Say that a text was left out.
    says_hidden: bool,
}

impl Fields {
    fn add(&mut self, field: &Field, value: impl std::fmt::Display) {
        let _ = write!(self.text, " {}={value}", field.name());
    }

    fn hide(&mut self, field: &Field) {
        if self.says_hidden {
            self.add(field, "…");
        }
    }
}

impl Visit for Fields {
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.add(field, value);
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.add(field, value);
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.add(field, value);
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.add(field, value);
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        if OWN_WORDS.contains(&field.name()) {
            self.add(field, value.escape_debug());
        } else {
            self.hide(field);
        }
    }
    fn record_error(&mut self, field: &Field, _: &(dyn std::error::Error + 'static)) {
        self.hide(field);
    }
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        // The sentence of an event is always one of the code.
        if field.name() == "message" {
            self.message = format!("{value:?}").replace(['\n', '\r'], " ");
        } else {
            self.hide(field);
        }
    }
}

impl Subscriber for FileLog {
    fn register_callsite(&self, metadata: &'static Metadata<'static>) -> Interest {
        if self.enabled(metadata) {
            Interest::always()
        } else {
            Interest::never()
        }
    }

    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= Level::INFO && metadata.target().starts_with("rosoom")
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::INFO)
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut fields = Fields::default();
        span.record(&mut fields);
        let span = Span {
            name: span.metadata().name(),
            fields: fields.text,
            owners: 1,
        };
        locked(&self.spans).insert(id, span);
        Id::from_u64(id)
    }

    fn record(&self, id: &Id, values: &Record<'_>) {
        let mut fields = Fields::default();
        values.record(&mut fields);
        if let Some(span) = locked(&self.spans).get_mut(&id.into_u64()) {
            span.fields.push_str(&fields.text);
        }
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Fields {
            says_hidden: true,
            ..Fields::default()
        };
        event.record(&mut fields);
        let data = event.metadata();
        let mut line = format!(
            "{} {} {}",
            stamp(SystemTime::now()),
            data.level(),
            data.target()
        );
        INSIDE.with_borrow(|inside| {
            let spans = locked(&self.spans);
            for span in inside.iter().filter_map(|id| spans.get(id)) {
                let _ = write!(line, " {}{{{}}}", span.name, span.fields.trim_start());
            }
        });
        let _ = writeln!(line, ": {}{}", fields.message, fields.text);
        // Nobody can be told that the log cannot be written.
        let _ = self.write(&line);
    }

    fn enter(&self, id: &Id) {
        INSIDE.with_borrow_mut(|inside| inside.push(id.into_u64()));
    }

    fn exit(&self, id: &Id) {
        INSIDE.with_borrow_mut(|inside| {
            if let Some(at) = inside.iter().rposition(|open| *open == id.into_u64()) {
                inside.remove(at);
            }
        });
    }

    fn clone_span(&self, id: &Id) -> Id {
        if let Some(span) = locked(&self.spans).get_mut(&id.into_u64()) {
            span.owners += 1;
        }
        id.clone()
    }

    fn try_close(&self, id: Id) -> bool {
        let mut spans = locked(&self.spans);
        let Some(span) = spans.get_mut(&id.into_u64()) else {
            return false;
        };
        span.owners -= 1;
        let closed = span.owners == 0;
        if closed {
            spans.remove(&id.into_u64());
        }
        closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(folder: &Path) -> String {
        let mut names: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        names.sort();
        let read = |p: &PathBuf| std::fs::read_to_string(p).unwrap();
        names.iter().map(read).collect()
    }

    #[test]
    fn the_log_has_the_event_and_none_of_the_words_of_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let canary = "canary-7f3a";
        let log = FileLog::new(dir.path(), LARGEST).unwrap();
        tracing::subscriber::with_default(log, || {
            let span = tracing::info_span!("save", format = "odg", file = canary, pages = 2);
            span.in_scope(|| {
                tracing::info!(bytes = 512, ok = true, path = %canary, "wrote a diagram");
                tracing::warn!(error = format!("{canary} is locked"), "could not save");
                tracing::debug!(label = canary, "not in the log");
            });
            tracing::info!(target: "another_library", "not in the log");
        });
        let text = all(dir.path());
        assert!(!text.contains(canary), "{text}");
        assert!(!text.contains("not in the log"));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].contains(" INFO "));
        assert!(lines[0].contains("save{format=odg pages=2}"), "{text}");
        assert!(lines[0].contains("wrote a diagram bytes=512 ok=true"));
        assert!(lines[1].contains(" WARN ") && lines[1].contains("could not save"));
        // What was left out is said, but not what it was.
        assert!(lines[1].contains("error=…"));
    }

    #[test]
    fn the_log_starts_anew_when_it_is_full() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            let log = FileLog::new(dir.path(), 2_000).unwrap();
            tracing::subscriber::with_default(log, || {
                for i in 0..200 {
                    tracing::info!(i, "a line");
                }
            });
        }
        let sizes: Vec<u64> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .collect();
        assert_eq!(sizes.len(), KEPT + 1, "{sizes:?}");
        assert!(sizes.iter().all(|s| *s <= 2_000), "{sizes:?}");
        let newest = std::fs::read_to_string(dir.path().join(NAME)).unwrap();
        assert!(newest.trim_end().ends_with("i=199"), "{newest}");
    }

    #[test]
    fn a_time_is_written_in_utc() {
        let at = |s| stamp(std::time::UNIX_EPOCH + std::time::Duration::from_secs(s));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_826_154), "2000-02-29T12:09:14Z");
        assert_eq!(at(1_798_502_399), "2026-12-28T23:59:59Z");
    }
}
