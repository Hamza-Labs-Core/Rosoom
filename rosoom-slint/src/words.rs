// SPDX-License-Identifier: MPL-2.0
//! Personal dictionary words shared across all Maktab apps (`Maktab/Dictionary/words.txt`).
//!
//! Writers coordinate via `words.lock` so concurrent windows never clobber one another,
//! and words from legacy `Nosos/words.txt` are included read-only.
//! Never log user words in tracing output.
use anyhow::{Context, Result, bail, ensure};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashSet},
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const WORDS: &str = "words.txt";
const LOCK: &str = "words.lock";
const PATIENCE: Duration = Duration::from_millis(200);
const LAST: Duration = Duration::from_secs(2);
const PAUSE: Duration = Duration::from_millis(5);
const DENIALS: u32 = 6;
const MOST: usize = 50_000;
const LONGEST: u64 = 4 * 1024 * 1024;

thread_local! {
    static FOLDER: RefCell<Option<Option<PathBuf>>> = const { RefCell::new(None) };
}

/// Override the shared personal dictionary folder for windows created on this thread (for tests).
pub fn keep_dictionary_in(folder: Option<PathBuf>) {
    FOLDER.set(Some(folder));
}

/// Clear any thread-local dictionary folder override.
pub fn clear_dictionary_override() {
    FOLDER.set(None);
}

/// Why a word could not be persisted immediately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// Another app or process holds the dictionary right now; the word stays queued in memory.
    InUse,
    /// The dictionary reached its capacity bound.
    Full,
    /// Permanent I/O or format error; retrying will not help.
    NotKept,
}

#[derive(Debug, Clone)]
pub struct Dictionary {
    folder: Option<PathBuf>,
    nosos: Option<PathBuf>,
    shared: HashSet<String>,
    others: HashSet<String>,
    waiting: Vec<(String, bool)>,
    told: bool,
    denied: u32,
    patience: Duration,
}

impl Default for Dictionary {
    fn default() -> Self {
        Self {
            folder: None,
            nosos: None,
            shared: HashSet::new(),
            others: HashSet::new(),
            waiting: Vec::new(),
            told: false,
            denied: 0,
            patience: PATIENCE,
        }
    }
}

fn plain(word: &str) -> String {
    nosos_spell::letters(word)
        .chars()
        .filter(|c| !matches!(c, '\u{64b}'..='\u{652}' | '\u{670}' | '\u{640}'))
        .map(|c| if c == '\u{2019}' { '\'' } else { c })
        .collect()
}

fn has(words: &HashSet<String>, word: &str) -> bool {
    words.contains(word) || words.contains(&word.to_lowercase())
}

fn read(path: &Path) -> Result<BTreeSet<String>> {
    let text = match fs::metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(error.into()),
        Ok(file) => {
            ensure!(file.len() <= LONGEST, "the dictionary is too long");
            fs::read_to_string(path)?
        }
    };
    Ok(text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

fn known(lines: &BTreeSet<String>) -> HashSet<String> {
    lines
        .iter()
        .map(|line| plain(line))
        .filter(|word| !word.is_empty())
        .collect()
}

fn behind(path: PathBuf) -> Result<PathBuf> {
    match fs::symlink_metadata(&path) {
        Ok(file) if file.is_symlink() => Ok(fs::canonicalize(&path)?),
        _ => Ok(path),
    }
}

fn code(error: &anyhow::Error) -> Option<i32> {
    let error = error.downcast_ref::<io::Error>()?;
    error.raw_os_error().filter(|_| cfg!(windows))
}

fn in_use(error: &anyhow::Error) -> bool {
    matches!(code(error), Some(32 | 33))
        || error
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == ErrorKind::WouldBlock)
}

fn again<T>(until: Instant, mut attempt: impl FnMut() -> Result<T>) -> Result<T> {
    loop {
        match attempt() {
            Err(error) if in_use(&error) && Instant::now() < until => std::thread::sleep(PAUSE),
            done => return done,
        }
    }
}

fn turn(path: &Path, until: Instant) -> Result<fs::File> {
    let mut options = fs::File::options();
    options.write(true).create(true).truncate(false);
    let file = again(until, || Ok(options.open(path)?))?;
    again(until, || match file.try_lock() {
        Err(fs::TryLockError::WouldBlock) => Err(io::Error::from(ErrorKind::WouldBlock).into()),
        Ok(()) | Err(fs::TryLockError::Error(_)) => Ok(()),
    })?;
    Ok(file)
}

fn move_over(from: &Path, to: &Path, patience: Duration) -> io::Result<()> {
    let start = Instant::now();
    loop {
        let Err(error) = fs::rename(from, to) else {
            return Ok(());
        };
        let held = cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33));
        let left = patience.saturating_sub(start.elapsed());
        if !held || left.is_zero() {
            return Err(error);
        }
        std::thread::sleep(left.min(Duration::from_millis(20)));
    }
}

fn replace_file(bytes: &[u8], target: &Path, patience: Duration) -> Result<()> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = target.file_name().and_then(|s| s.to_str()).unwrap_or(WORDS);
    let pid = std::process::id();
    let existing_perms = fs::metadata(target).ok().map(|m| m.permissions());
    let mut created: Option<(PathBuf, fs::File)> = None;
    for attempt in 0u32..64 {
        let candidate = parent.join(format!(".{stem}.tmp.{pid}.{attempt}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(file) => {
                created = Some((candidate, file));
                break;
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err).context("create temporary dictionary file"),
        }
    }
    let Some((temp, mut file)) = created else {
        bail!("failed to allocate unique temporary dictionary file");
    };
    let write_res = file
        .write_all(bytes)
        .and_then(|()| {
            if let Some(perms) = existing_perms {
                file.set_permissions(perms)?;
            }
            Ok(())
        })
        .and_then(|()| file.sync_all());
    if let Err(err) = write_res {
        drop(file);
        let _ = fs::remove_file(&temp);
        return Err(err).context("write temporary dictionary file");
    }
    drop(file);
    if let Err(err) = move_over(&temp, target, patience) {
        let _ = fs::remove_file(&temp);
        return Err(err).context("commit dictionary file");
    }
    #[cfg(unix)]
    {
        let _ = fs::File::open(parent).and_then(|dir| dir.sync_all());
    }
    Ok(())
}

fn holds(shared: &HashSet<String>, waiting: &[(String, bool)], word: &str) -> bool {
    let about =
        |(other, keep): &&(String, bool)| other == word || !keep && other.to_lowercase() == word;
    match waiting.iter().rev().find(about) {
        Some((_, keep)) => *keep,
        None => shared.contains(word),
    }
}

fn change(lines: &mut BTreeSet<String>, changes: &[(String, bool)]) -> (bool, bool) {
    let before = lines.len();
    for (word, _) in changes.iter().filter(|(_, keep)| !keep) {
        let small = word.to_lowercase();
        lines.retain(|line| {
            let line = plain(line);
            line != *word && line != small
        });
    }
    let (mut new, mut full) = (lines.len() != before, false);
    let mut length: usize = lines.iter().map(|line| line.len() + 1).sum();
    let mut have = known(lines);
    for (word, _) in changes.iter().filter(|(_, keep)| *keep) {
        if have.contains(word) {
            continue;
        }
        let longer = length + word.len() + 1;
        if lines.len() >= MOST || longer as u64 > LONGEST {
            full = true;
            continue;
        }
        length = longer;
        have.insert(word.clone());
        lines.insert(word.clone());
        new = true;
    }
    (new, full)
}

impl Dictionary {
    /// Load the user's shared Maktab dictionary (or thread-local test override).
    pub fn user() -> Self {
        if let Some(folder) = FOLDER.with_borrow(Clone::clone) {
            return Self::at(folder, None);
        }
        let absolute = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let home = || absolute("HOME");
        let named = absolute("MAKTAB_SETTINGS_DIR").map(|folder| folder.join("Dictionary"));
        if cfg!(test) {
            return Self::at(named, None);
        }
        let (own, nosos) = if cfg!(windows) {
            (absolute("APPDATA"), absolute("LOCALAPPDATA"))
        } else if cfg!(target_os = "macos") {
            let support = home().map(|home| home.join("Library/Application Support"));
            (support.clone(), support)
        } else {
            (
                absolute("XDG_CONFIG_HOME").or_else(|| Some(home()?.join(".config"))),
                absolute("XDG_STATE_HOME").or_else(|| Some(home()?.join(".local/state"))),
            )
        };
        Self::at(
            named.or_else(|| Some(own?.join("Maktab").join("Dictionary"))),
            nosos.map(|folder| folder.join("Nosos")),
        )
    }

    pub fn at(folder: Option<PathBuf>, nosos: Option<PathBuf>) -> Self {
        let mut new = Self {
            folder,
            nosos,
            ..Self::default()
        };
        new.look();
        new
    }

    pub fn look(&mut self) -> bool {
        let mut changed = false;
        for (folder, words) in [
            (&self.folder, &mut self.shared),
            (&self.nosos, &mut self.others),
        ] {
            let Some(folder) = folder else { continue };
            if let Ok(lines) = read(&folder.join(WORDS)) {
                let now = known(&lines);
                changed |= now != *words;
                *words = now;
            }
        }
        changed
    }

    pub fn knows(&self, word: &str) -> bool {
        let word = plain(word);
        self.holds(&word) || has(&self.others, &word)
    }

    fn holds(&self, word: &str) -> bool {
        holds(&self.shared, &self.waiting, word)
            || holds(&self.shared, &self.waiting, &word.to_lowercase())
    }

    pub fn can_forget(&self, word: &str) -> bool {
        let word = plain(word);
        self.holds(&word) && !has(&self.others, &word)
    }

    pub fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub fn add(&mut self, word: &str) -> Result<(), Trouble> {
        self.change(word, true)
    }

    pub fn forget(&mut self, word: &str) -> Result<(), Trouble> {
        self.change(word, false)
    }

    fn change(&mut self, word: &str, keep: bool) -> Result<(), Trouble> {
        let word = plain(word);
        if word.trim().is_empty() {
            return Err(Trouble::NotKept);
        }
        let small = word.to_lowercase();
        self.waiting
            .retain(|(other, _)| *other != word && (keep || *other != small));
        self.waiting.push((word, keep));
        match self.keep(self.patience) {
            Err(Trouble::InUse) => Ok(()),
            done => done,
        }
    }

    pub fn keep(&mut self, patience: Duration) -> Result<(), Trouble> {
        if self.waiting.is_empty() {
            return Ok(());
        }
        let done = self.write(Instant::now() + patience);
        if let Err(error) = &done {
            tracing::warn!(
                pending = self.waiting.len(),
                "dictionary write deferred or failed"
            );
            let denied = code(error) == Some(5);
            if !denied {
                self.denied = 0;
            }
            if in_use(error) || denied && self.denied < DENIALS {
                return Err(Trouble::InUse);
            }
        }
        self.waiting.clear();
        self.told = false;
        self.denied = 0;
        match done {
            Ok(false) => Ok(()),
            Ok(true) => Err(Trouble::Full),
            Err(_) => Err(Trouble::NotKept),
        }
    }

    pub fn keep_later(&mut self) -> Option<Trouble> {
        if !self.waits() {
            return None;
        }
        self.denied += 1;
        let trouble = self.keep(Duration::ZERO).err()?;
        let known = trouble == Trouble::InUse && std::mem::replace(&mut self.told, true);
        (!known).then_some(trouble)
    }

    pub fn keep_last(&mut self) {
        let _ = self.keep(LAST);
    }

    fn write(&mut self, until: Instant) -> Result<bool> {
        let Some(folder) = &self.folder else {
            let mut lines = self.shared.iter().cloned().collect();
            let (_, full) = change(&mut lines, &self.waiting);
            self.shared = known(&lines);
            return Ok(full);
        };
        fs::create_dir_all(folder)?;
        let _turn = turn(&folder.join(LOCK), until)?;
        let path = behind(folder.join(WORDS))?;
        let mut lines = again(until, || read(&path))?;
        let (new, full) = change(&mut lines, &self.waiting);
        if new {
            let mut text = String::new();
            for line in &lines {
                text.push_str(line);
                text.push('\n');
            }
            ensure!(text.len() as u64 <= LONGEST, "the dictionary is too long");
            let left = until.saturating_duration_since(Instant::now());
            replace_file(text.as_bytes(), &path, left)?;
        }
        self.shared = known(&lines);
        Ok(full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_added_in_one_app_counts_in_the_others() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("Maktab").join("Dictionary");
        let open = || Dictionary::at(Some(folder.clone()), None);
        let (mut one, mut two) = (open(), open());
        assert!(!one.knows("Rosoom") && !one.look());
        one.add("Rosoom").unwrap();
        two.add("مَكتَب").unwrap();
        assert!(one.look() && !one.look());
        for app in [&one, &two, &open()] {
            assert!(app.knows("Rosoom") && app.knows("مكتب") && app.knows("مكتـب"));
            assert!(app.can_forget("مكتب"));
            assert!(!app.knows("rosoom"));
        }
        assert_eq!(
            fs::read_to_string(folder.join(WORDS)).unwrap(),
            "Rosoom\nمكتب\n"
        );
        one.forget("Rosoom").unwrap();
        assert!(two.look() && !two.knows("Rosoom") && two.knows("مكتب"));
        one.add("backend").unwrap();
        assert!(one.knows("Backend") && one.knows("backend"));
        one.forget("Backend").unwrap();
        assert!(!one.knows("backend"));
    }

    #[test]
    fn the_words_of_nosos_count_and_its_file_stays_as_it_is() {
        let home = tempfile::tempdir().unwrap();
        let nosos = home.path().join("Nosos");
        fs::create_dir_all(&nosos).unwrap();
        let file = nosos.join(WORDS);
        fs::write(&file, "\u{feff}Bareed\r\nنصوص\r\n").unwrap();
        let shared = home.path().join("shared");
        let mut words = Dictionary::at(Some(shared.clone()), Some(nosos.clone()));
        assert!(words.knows("Bareed") && words.knows("نصوص"));
        assert!(!words.can_forget("Bareed"));
        words.add("Jadawel").unwrap();
        words.forget("Bareed").unwrap();
        assert!(words.knows("Bareed") && words.knows("Jadawel"));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "\u{feff}Bareed\r\nنصوص\r\n"
        );
        assert_eq!(fs::read_dir(&nosos).unwrap().count(), 1);
        assert_eq!(fs::read_to_string(shared.join(WORDS)).unwrap(), "Jadawel\n");
    }

    #[test]
    fn a_word_waits_for_another_app() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().to_path_buf();
        let held = turn(&folder.join(LOCK), Instant::now()).unwrap();
        let mut words = Dictionary::at(Some(folder.clone()), None);
        words.add("tide").unwrap();
        assert!(words.waits() && words.knows("Tide") && words.can_forget("tide"));
        assert_eq!(words.keep_later(), Some(Trouble::InUse));
        assert_eq!(words.keep_later(), None);
        fs::write(folder.join(WORDS), "port\nquay\n").unwrap();
        assert!(words.look() && words.knows("tide") && words.knows("port"));
        words.forget("quay").unwrap();
        drop(held);
        words.keep(Duration::from_secs(60)).unwrap();
        assert!(!words.waits() && words.knows("tide") && !words.knows("quay"));
        assert_eq!(
            fs::read_to_string(folder.join(WORDS)).unwrap(),
            "port\ntide\n"
        );
    }

    #[test]
    fn tests_never_see_the_words_of_the_user() {
        clear_dictionary_override();
        let words = Dictionary::user();
        assert!(words.nosos.is_none());
        if std::env::var_os("MAKTAB_SETTINGS_DIR").is_none() {
            assert!(words.folder.is_none());
        }
    }
}
