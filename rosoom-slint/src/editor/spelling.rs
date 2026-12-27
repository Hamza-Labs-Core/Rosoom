// SPDX-License-Identifier: MPL-2.0
//! Bilingual English + Arabic spellchecking in shape and connector labels (`#113`).
//!
//! Shares `nosos-spell` and the Maktab personal dictionary (`Maktab/Dictionary/words.txt`
//! plus read-only `Nosos/words.txt`) without bloating `rosoom-core` or WASM builds.
//! Never log user label contents or dictionary words.
use super::*;
use crate::{
    Spelling, SpellingState,
    words::{Dictionary, Trouble},
};
use nosos_spell::{Language, Tags, words};
use rosoom_core::edit::{Lettering, SpellPassage, wave_line};
use slint::{ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const AT_ONCE: Duration = Duration::from_millis(25);
const MOST: usize = 5;
const WAVES: usize = 400;
const KEPT: usize = 60_000;
const AGAIN: Duration = Duration::from_secs(10);

const DONE: (&str, &str) = (
    "اكتمل التدقيق الإملائي. لا توجد أخطاء إملائية.",
    "The spelling check is complete. No misspellings found.",
);
const SEARCHING: (&str, &str) = ("يجري التدقيق الإملائي…", "Checking the spelling…");
const NOT_KEPT: (&str, &str) = ("تعذّر حفظ القاموس.", "Could not save the dictionary.");
const IN_USE: (&str, &str) = (
    "قاموسك قيد الاستخدام الآن. سيواصل تطبيق رسوم محاولة حفظ كلمتك.",
    "Your dictionary is in use. Rosoom will keep trying to save your word.",
);
const FULL: (&str, &str) = (
    "قاموسك ممتلئ، فلم تُحفظ الكلمة. أزل كلمة منه، ثم أضفها مرة أخرى.",
    "Your dictionary is full, so the word was not saved. Remove a word from it, then add this one again.",
);

fn say(trouble: Trouble) -> (&'static str, &'static str) {
    match trouble {
        Trouble::InUse => IN_USE,
        Trouble::Full => FULL,
        Trouble::NotKept => NOT_KEPT,
    }
}

#[derive(Clone, Default)]
struct Leave {
    words: Dictionary,
    /// Words ignored everywhere in this diagram ("Ignore all").
    ignored: Dictionary,
    /// Individual occurrences ignored once ("Ignore"): `(page, place, range_start, range_end, normalized_word)`.
    skipped: HashSet<(usize, Lettering, usize, usize, String)>,
}

impl Leave {
    fn has(&self, word: &str) -> bool {
        self.words.knows(word) || self.ignored.knows(word)
    }

    fn is_skipped(&self, page: usize, place: Lettering, range: &Range<usize>, word: &str) -> bool {
        self.skipped
            .contains(&(page, place, range.start, range.end, word.to_lowercase()))
    }
}

#[derive(Clone, Debug)]
struct Mistake {
    page: usize,
    place: Lettering,
    range: Range<usize>,
    raw: String,
    word: String,
    language: Language,
}

struct Card {
    of: Mistake,
    words: Vec<String>,
    waits: Option<u64>,
    own: bool,
    walk: bool,
    area: Box2,
    at: ShowPlace,
}

#[derive(Clone, PartialEq, Eq)]
struct ShowPlace {
    revision: u64,
    page: usize,
    nodes: Vec<u64>,
    edge: Option<u64>,
    label: Option<Option<u64>>,
}

#[derive(Clone, PartialEq, Eq)]
struct WaveKey {
    revision: u64,
    page: usize,
    raw_node: Option<u64>,
    off: bool,
    leave_gen: u64,
    en_loaded: bool,
    ar_loaded: bool,
    caret: Option<(Lettering, usize)>,
}

type EdgeRowsMap = HashMap<(u64, Option<u64>), rosoom_core::edit::LabelRows>;

struct Underway {
    id: u64,
    at: ShowPlace,
    stop: Arc<AtomicBool>,
}

impl Drop for Underway {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

enum Answer {
    Words(Vec<String>),
    Found(Option<Mistake>),
}

#[derive(Default)]
struct Lists {
    requested: Vec<Language>,
    timers: Vec<slint::Timer>,
}

impl Lists {
    fn ready(&mut self, language: Language, ui: &slint::Weak<EditorWindow>) -> bool {
        if language.is_loaded() {
            return true;
        }
        if !self.requested.contains(&language) {
            self.requested.push(language);
            let ui = ui.clone();
            let timer = slint::Timer::default();
            timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_millis(20),
                move || {
                    let ui = ui.clone();
                    let _ = std::thread::Builder::new()
                        .name("rosoom-spell-load".into())
                        .spawn(move || {
                            language.load();
                            let _ = ui.upgrade_in_event_loop(|ui| {
                                let tools = ui.global::<Spelling>();
                                tools.invoke_run("loaded".into(), "".into());
                            });
                        });
                },
            );
            self.timers.push(timer);
        }
        false
    }
}

pub(super) struct Speller {
    off: bool,
    leave: Arc<Leave>,
    leave_gen: u64,
    lists: Lists,
    card: Option<Card>,
    turn: i32,
    answers: Arc<Mutex<Vec<(u64, Answer)>>>,
    asked: u64,
    search: Option<Underway>,
    wave_cache: Option<(WaveKey, String)>,
    clean_labels: ((u64, bool, bool), HashSet<u64>),
    /// True right after typing characters in a label, so the unfinished word at the caret is not underlined yet.
    pub(super) typing: bool,
}

fn off_file() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    if let Some(dir) = std::env::var_os("MAKTAB_SETTINGS_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return Some(dir.join("rosoom-spelling-off.txt"));
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|h| h.join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|h| h.join(".local/state"))
            })
    }?;
    base.is_absolute()
        .then(|| base.join("Rosoom").join("spelling-off.txt"))
}

fn keep_off(off: bool) -> Result<()> {
    let Some(file) = off_file() else {
        return Ok(());
    };
    if off {
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(file, "")?;
    } else if file.exists() {
        std::fs::remove_file(file)?;
    }
    Ok(())
}

impl Default for Speller {
    fn default() -> Self {
        Self {
            off: off_file().is_some_and(|f| f.exists()),
            leave: Arc::new(Leave {
                words: Dictionary::user(),
                ignored: Dictionary::default(),
                skipped: HashSet::new(),
            }),
            leave_gen: 0,
            lists: Lists::default(),
            card: None,
            turn: 0,
            answers: Arc::default(),
            asked: 0,
            search: None,
            wave_cache: None,
            clean_labels: ((0, false, false), HashSet::new()),
            typing: false,
        }
    }
}

impl Speller {
    pub(super) fn invalidate_wave(&mut self) {
        self.wave_cache = None;
    }

    pub(super) fn keep_words(&mut self, patience: Duration) -> std::result::Result<(), Trouble> {
        if !self.leave.words.waits() {
            return Ok(());
        }
        Arc::make_mut(&mut self.leave).words.keep(patience)
    }

    pub(super) fn keep_last(&mut self) {
        if self.leave.words.waits() {
            Arc::make_mut(&mut self.leave).words.keep_last();
        }
    }
}

fn is_right(word: &str, language: Language) -> bool {
    thread_local!(static KNOWN: RefCell<HashMap<(Language, String), bool>> = RefCell::default());
    KNOWN.with_borrow_mut(|known| {
        if known.len() >= KEPT {
            known.clear();
        }
        *known
            .entry((language, word.to_owned()))
            .or_insert_with(|| language.knows(word))
    })
}

fn checked(passage: &SpellPassage) -> impl Iterator<Item = Mistake> + '_ {
    words(&passage.text).filter_map(move |word| {
        if passage
            .skip
            .iter()
            .any(|s| s.start < word.range.end && word.range.start < s.end)
        {
            return None;
        }
        let language = Language::of(word.text, Tags::default())?;
        Some(Mistake {
            page: passage.page,
            place: passage.place,
            range: word.range,
            raw: word.text.to_owned(),
            word: word.text.replace('\u{ad}', ""),
            language,
        })
    })
}

struct Search {
    passages: Vec<SpellPassage>,
    first: usize,
    offset: usize,
    leave: Arc<Leave>,
}

impl Search {
    fn run(&self, mut stop: impl FnMut(Language) -> bool) -> Option<Option<Mistake>> {
        if self.passages.is_empty() {
            return Some(None);
        }
        let count = self.passages.len();
        for step in 0..=count {
            let Some(passage) = self.passages.get((self.first + step) % count) else {
                break;
            };
            let within = match step {
                0 => self.offset..usize::MAX,
                _ if step == count => 0..self.offset,
                _ => 0..usize::MAX,
            };
            for m in checked(passage) {
                if !within.contains(&m.range.start)
                    || self.leave.has(&m.word)
                    || self.leave.is_skipped(m.page, m.place, &m.range, &m.word)
                {
                    continue;
                }
                if stop(m.language) {
                    return None;
                }
                if !is_right(&m.word, m.language) {
                    return Some(Some(m));
                }
            }
        }
        Some(None)
    }
}

type Start = (usize, Option<Lettering>, usize);

impl Editor {
    /// True when mathematical typesetting is active on shape `id` and its label may contain math delimiters.
    pub(super) fn shape_has_math(&self, page: usize, id: u64) -> bool {
        let Some(p) = self.session.pages().get(page) else {
            return false;
        };
        let Some(n) = p.nodes.iter().find(|n| n.id == id) else {
            return false;
        };
        n.cell_math(p.paper.math) && rosoom_core::math::may_contain_math(&n.label)
    }

    fn show_place_snapshot(&self) -> ShowPlace {
        ShowPlace {
            revision: self.session.revision(),
            page: self.page,
            nodes: self.cursor.nodes.clone(),
            edge: self.cursor.edge,
            label: self.cursor.label,
        }
    }

    fn active_typing_caret(&self) -> Option<(Lettering, usize)> {
        if !self.spelling.typing {
            return None;
        }
        let w = self.cursor.writing.as_ref()?;
        w.picked
            .is_empty()
            .then_some((Lettering::Shape(w.id), w.picked.start))
    }

    /// Recompute or reuse cached wavy spellcheck underlines and sync `Spelling` Slint state.
    pub(super) fn sync_spelling(&mut self, ui: &EditorWindow) {
        let tools = ui.global::<Spelling>();
        if self.view.is_some() {
            if !tools.get_wave().is_empty() {
                tools.set_wave(SharedString::default());
            }
            if !tools.get_typing_wave().is_empty() {
                tools.set_typing_wave(SharedString::default());
            }
            let was = tools.get_card();
            if was.shown {
                tools.set_card(SpellingState {
                    shown: false,
                    ..was
                });
            }
            return;
        }

        tools.set_marking(!self.spelling.off);
        let here = self.show_place_snapshot();
        if self.spelling.card.as_ref().is_some_and(|c| c.at != here) {
            self.spelling.card = None;
        }
        if !self.is_spell_searching() {
            self.stop_spell_search(ui);
        }
        tools.set_searching(self.spelling.search.is_some());

        // Sync `SpellCard`
        let turn = self.spelling.turn;
        let was = tools.get_card();
        match &self.spelling.card {
            None => {
                if was.shown {
                    tools.set_card(SpellingState {
                        shown: false,
                        ..was
                    });
                }
            }
            Some(card) => {
                let words: Vec<SharedString> =
                    card.words.iter().map(|w| w.as_str().into()).collect();
                tools.set_card(SpellingState {
                    shown: true,
                    turn,
                    word: card.of.word.as_str().into(),
                    words: ModelRc::new(VecModel::from(words)),
                    own: card.own,
                    waiting: card.waits.is_some(),
                    x: card.area.x,
                    y: card.area.y,
                    w: card.area.w,
                    h: card.area.h,
                });
            }
        }

        // Sync floating connector/cell popup underline (`typing-wave`)
        self.sync_typing_wave(ui);

        // During drag, keep existing canvas wave untouched
        if self.cursor.drag.is_some() {
            return;
        }
        if self.spelling.off {
            if !tools.get_wave().is_empty() {
                tools.set_wave(SharedString::default());
            }
            return;
        }

        let caret = self.active_typing_caret();
        let key = WaveKey {
            revision: self.session.revision(),
            page: self.page,
            raw_node: self.raw_label(self.page),
            off: self.spelling.off,
            leave_gen: self.spelling.leave_gen,
            en_loaded: Language::English.is_loaded(),
            ar_loaded: Language::Arabic.is_loaded(),
            caret,
        };
        if let Some((cached_key, cached_wave)) = &self.spelling.wave_cache
            && *cached_key == key
        {
            if tools.get_wave().as_str() != cached_wave {
                tools.set_wave(cached_wave.as_str().into());
            }
            return;
        }

        let wave = self.compute_page_wave(&ui.as_weak(), caret);
        if tools.get_wave().as_str() != wave {
            tools.set_wave(wave.as_str().into());
        }
        self.spelling.wave_cache = Some((key, wave));
    }

    fn compute_page_wave(
        &mut self,
        weak: &slint::Weak<EditorWindow>,
        caret: Option<(Lettering, usize)>,
    ) -> String {
        use std::hash::{DefaultHasher, Hash, Hasher};

        let clean_epoch = (
            self.spelling.leave_gen,
            Language::English.is_loaded(),
            Language::Arabic.is_loaded(),
        );
        if self.spelling.clean_labels.0 != clean_epoch {
            self.spelling.clean_labels.0 = clean_epoch;
            self.spelling.clean_labels.1.clear();
        }

        let page_idx = self.page;
        let leave = self.spelling.leave.clone();
        let raw_node = self.raw_label(page_idx);
        let session = &self.session;
        let lists = &mut self.spelling.lists;
        let clean_set = &mut self.spelling.clean_labels.1;

        let mut shown: Option<std::borrow::Cow<'_, rosoom_core::edit::DiagramPage>> = None;
        let mut edge_rows: Option<EdgeRowsMap> = None;
        let mut path = String::new();
        let mut count = 0usize;

        let label_hash = |text: &str, has_math: bool, fills: bool| -> u64 {
            let mut h = DefaultHasher::new();
            text.hash(&mut h);
            has_math.hash(&mut h);
            fills.hash(&mut h);
            h.finish()
        };

        session.pages()[page_idx].for_each_spell_label(|place, text, runs, has_math, fills| {
            let on_caret_cell = caret.is_some_and(|(p, _)| p == place);
            let h = if !on_caret_cell && runs.is_empty() {
                let h = label_hash(text, has_math, fills);
                if clean_set.contains(&h) {
                    return false;
                }
                Some(h)
            } else {
                None
            };

            let skip = rosoom_core::edit::collect_skip_ranges(text, runs, has_math, fills);
            let mut rows_opt: Option<rosoom_core::edit::LabelRows> = None;
            let mut all_clean_and_loaded = true;

            for word in words(text) {
                if skip
                    .iter()
                    .any(|s| s.start < word.range.end && word.range.start < s.end)
                {
                    continue;
                }
                let Some(language) = Language::of(word.text, Tags::default()) else {
                    continue;
                };
                if caret == Some((place, word.range.end)) {
                    all_clean_and_loaded = false;
                    continue;
                }
                if !lists.ready(language, weak) {
                    all_clean_and_loaded = false;
                    continue;
                }
                let clean_word = if word.text.contains('\u{ad}') {
                    std::borrow::Cow::Owned(word.text.replace('\u{ad}', ""))
                } else {
                    std::borrow::Cow::Borrowed(word.text)
                };
                if leave.has(&clean_word) {
                    continue;
                }
                if leave.is_skipped(page_idx, place, &word.range, &clean_word) {
                    all_clean_and_loaded = false;
                    continue;
                }
                if is_right(&clean_word, language) {
                    continue;
                }
                all_clean_and_loaded = false;
                let rows = match &mut rows_opt {
                    Some(r) => r,
                    None => {
                        let shown_page = shown
                            .get_or_insert_with(|| session.shown_page_with(page_idx, raw_node));
                        let resolved = match place {
                            Lettering::Shape(id) => shown_page.label_rows(id),
                            Lettering::Line(edge, sub) => edge_rows
                                .get_or_insert_with(|| {
                                    shown_page.all_edge_label_rows().into_iter().collect()
                                })
                                .get(&(edge, sub))
                                .cloned(),
                        };
                        let Some(r) = resolved else {
                            break;
                        };
                        rows_opt.insert(r)
                    }
                };
                rows.wave(word.range, &mut path);
                count += 1;
                if count >= WAVES {
                    return true;
                }
            }
            if all_clean_and_loaded && let Some(h) = h {
                if clean_set.len() >= KEPT {
                    clean_set.clear();
                }
                clean_set.insert(h);
            }
            false
        });
        path
    }

    pub(super) fn sync_typing_wave(&mut self, ui: &EditorWindow) {
        let tools = ui.global::<Spelling>();
        let Some(t) = self.cursor.typing.as_ref() else {
            if !tools.get_typing_wave().is_empty() {
                tools.set_typing_wave(SharedString::default());
            }
            return;
        };
        if self.spelling.off || t.text.trim().is_empty() {
            if !tools.get_typing_wave().is_empty() {
                tools.set_typing_wave(SharedString::default());
            }
            return;
        }
        let page = self.active();
        let has_math = if t.cell {
            page.nodes
                .iter()
                .find(|n| n.id == t.edge)
                .is_some_and(|n| n.cell_math(page.paper.math))
        } else {
            page.edges
                .iter()
                .find(|e| e.id == t.edge)
                .is_some_and(|e| match t.label.flatten() {
                    None => e.cell_math(page.paper.math),
                    Some(lid) => e
                        .labels
                        .iter()
                        .find(|l| l.id == lid)
                        .is_some_and(|l| l.cell_math(e, page.paper.math)),
                })
        };
        let skip = if has_math {
            rosoom_core::math::math_ranges(&t.text)
        } else {
            Vec::new()
        };
        let passage = SpellPassage {
            page: self.page,
            place: if t.cell {
                Lettering::Shape(t.edge)
            } else {
                Lettering::Line(t.edge, t.label.flatten())
            },
            text: t.text.clone(),
            skip,
        };
        let weak = ui.as_weak();
        let leave = self.spelling.leave.clone();
        let end_len = t.text.len();
        let actively_typing_tail = self.spelling.typing && !t.text.ends_with(char::is_whitespace);

        // Lay out lines matching `label-input` (`font-size: 13px`, centered in popup box)
        let probe = rosoom_core::TextBox {
            text: t.text.clone(),
            size: 13.0,
            no_wrap: true,
            align: rosoom_core::Align::Center,
            anchor: rosoom_core::Anchor::Middle,
            bounds: Box2::new(0.0, 0.0, 4096.0, 4096.0),
            ..rosoom_core::TextBox::default()
        };
        let Ok(lines) = probe.shaped_lines() else {
            tools.set_typing_wave(SharedString::default());
            return;
        };
        let max_w = lines.iter().map(|l| l.width).fold(0.0f32, f32::max);
        let box_w = (max_w + 24.0).max(140.0);
        let total_h = (lines.len().max(1) as f32) * 13.0 * 1.3;
        let box_h = (total_h + 12.0).max(32.0);
        let top_start = (box_h - total_h) * 0.5;

        let mut path = String::new();
        for m in checked(&passage) {
            if (actively_typing_tail && m.range.end == end_len)
                || !self.spelling.lists.ready(m.language, &weak)
                || leave.has(&m.word)
                || is_right(&m.word, m.language)
            {
                continue;
            }
            for (li, line) in lines.iter().enumerate() {
                let start = m.range.start.max(line.range.start);
                let end = m.range.end.min(line.range.end);
                if start < end {
                    let line_left = (box_w - line.width) * 0.5;
                    let y = top_start + (li as f32 + 0.88) * 13.0 * 1.3;
                    for seg in line.selection(start..end) {
                        if seg.end > seg.start + 0.5 {
                            wave_line(
                                (line_left + seg.start, y),
                                (line_left + seg.end, y),
                                13.0,
                                &mut path,
                            );
                        }
                    }
                }
            }
        }
        if tools.get_typing_wave().as_str() != path {
            tools.set_typing_wave(path.into());
        }
    }

    fn spell_start(&self) -> Start {
        if let Some(card) = &self.spelling.card {
            return (card.of.page, Some(card.of.place), card.of.range.end);
        }
        if let Some(w) = &self.cursor.writing {
            let at = w.picked.start;
            let offset = self
                .active()
                .nodes
                .iter()
                .find(|n| n.id == w.id)
                .and_then(|n| {
                    words(&n.label)
                        .find(|wd| wd.range.start <= at && at <= wd.range.end)
                        .map(|wd| wd.range.start)
                })
                .unwrap_or(at);
            return (self.page, Some(Lettering::Shape(w.id)), offset);
        }
        if let &[id] = self.cursor.nodes.as_slice() {
            return (self.page, Some(Lettering::Shape(id)), 0);
        }
        if let Some(edge) = self.cursor.edge {
            return (
                self.page,
                Some(Lettering::Line(edge, self.shown_label())),
                0,
            );
        }
        (self.page, None, 0)
    }

    fn ask_spell(
        &mut self,
        ui: &EditorWindow,
        work: impl FnOnce() -> Answer + Send + 'static,
    ) -> Option<u64> {
        self.spelling.asked += 1;
        let id = self.spelling.asked;
        let answers = self.spelling.answers.clone();
        let ui = ui.as_weak();
        let started = std::thread::Builder::new()
            .name("rosoom-spell-work".into())
            .spawn(move || {
                let answer = work();
                answers.lock().unwrap().push((id, answer));
                let _ = ui.upgrade_in_event_loop(|ui| {
                    ui.global::<Spelling>()
                        .invoke_run("found".into(), "".into());
                });
            });
        started.ok().map(|_| id)
    }

    fn walk_spelling(&mut self, ui: &EditorWindow, (page, here, offset): Start) {
        self.spelling.card = None;
        self.spelling.search = None;
        let passages = self.session.all_spell_passages();
        if passages.is_empty() {
            let msg = if ui.get_rtl() { DONE.0 } else { DONE.1 };
            ui.set_route_status(msg.into());
            tracing::debug!("spelling check complete: no editable labels");
            return;
        }
        let exact = here.and_then(|place| {
            passages
                .iter()
                .position(|p| (p.page, p.place) == (page, place))
        });
        let (first, offset) = match exact {
            Some(first) => (first, offset),
            None => {
                let next = passages.iter().position(|p| p.page >= page).unwrap_or(0);
                (next, 0)
            }
        };
        let search = Search {
            passages,
            first,
            offset,
            leave: self.spelling.leave.clone(),
        };
        let until = Instant::now() + AT_ONCE;
        let late = |language: Language| !language.is_loaded() || Instant::now() >= until;
        if let Some(found) = search.run(late) {
            self.found_mistake(ui, found);
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let id = self.ask_spell(ui, move || {
            let found = search.run(|_| stopped.load(Ordering::Relaxed));
            Answer::Found(found.flatten())
        });
        if let Some(id) = id {
            let at = self.show_place_snapshot();
            self.spelling.search = Some(Underway { id, at, stop });
            let msg = if ui.get_rtl() {
                SEARCHING.0
            } else {
                SEARCHING.1
            };
            ui.set_route_status(msg.into());
        }
    }

    fn is_spell_searching(&self) -> bool {
        self.spelling
            .search
            .as_ref()
            .is_some_and(|s| s.at == self.show_place_snapshot())
    }

    fn stop_spell_search(&mut self, ui: &EditorWindow) {
        if self.spelling.search.take().is_some() {
            let status = ui.get_route_status();
            if status == SEARCHING.0 || status == SEARCHING.1 {
                ui.set_route_status(SharedString::default());
            }
        }
    }

    fn found_mistake(&mut self, ui: &EditorWindow, found: Option<Mistake>) {
        match found {
            Some(mistake) => self.open_spell_card(ui, mistake, false, true),
            None => {
                let msg = if ui.get_rtl() { DONE.0 } else { DONE.1 };
                ui.set_route_status(msg.into());
                tracing::info!("spelling check finished across all pages");
            }
        }
    }

    fn mistake_area(&self, page: usize, place: Lettering, range: Range<usize>) -> Box2 {
        let shown = self.session.shown_page(page);
        if let Some(rows) = shown.lettering_rows(place)
            && let Some(area) = rows.word_area(range)
        {
            return area;
        }
        match place {
            Lettering::Shape(id) => shown
                .nodes
                .iter()
                .find(|n| n.id == id)
                .map_or_else(|| Box2::new(40., 40., 80., 24.), |n| n.bounds),
            Lettering::Line(edge, sub) => shown
                .edges
                .iter()
                .find(|e| e.id == edge)
                .and_then(|e| shown.label_spot(edge, sub, e.label_place(sub)?))
                .map_or_else(|| Box2::new(40., 40., 80., 24.), |s| s.bounds),
        }
    }

    fn open_spell_card(&mut self, ui: &EditorWindow, of: Mistake, own: bool, walk: bool) {
        self.spelling.search = None;
        self.spelling.typing = false;
        self.cursor.writing = None;
        self.cursor.typing = None;

        let cursor = match of.place {
            Lettering::Shape(id) => Cursor {
                nodes: vec![id],
                ..Cursor::default()
            },
            Lettering::Line(edge, sub) => Cursor {
                edge: Some(edge),
                label: Some(sub),
                ..Cursor::default()
            },
        };
        let area = self.mistake_area(of.page, of.place, of.range.clone());
        if let Some(p) = self.session.pages().get(of.page) {
            let size = (p.width, p.height);
            let _ = self.show_place(ui, of.page, cursor, size, Some(area));
        }

        let waits = (!own).then(|| {
            let (language, word) = (of.language, of.word.clone());
            self.ask_spell(ui, move || Answer::Words(language.suggest(&word, MOST)))
        });
        self.spelling.turn = self.spelling.turn.wrapping_add(1);
        tracing::debug!(
            page = of.page,
            language = ?of.language,
            own,
            walk,
            "opened spelling card"
        );
        self.spelling.card = Some(Card {
            of,
            words: Vec::new(),
            waits: waits.flatten(),
            own,
            walk,
            area,
            at: self.show_place_snapshot(),
        });
    }

    fn open_spell_at(&mut self, ui: &EditorWindow, passage: &SpellPassage, at: usize) -> bool {
        let leave = self.spelling.leave.clone();
        let Some(word) = checked(passage).find(|w| w.range.start <= at && at <= w.range.end) else {
            return false;
        };
        let own = leave.words.can_forget(&word.word);
        let wrong = || {
            word.language.is_loaded()
                && !leave.has(&word.word)
                && !leave.is_skipped(word.page, word.place, &word.range, &word.word)
                && !is_right(&word.word, word.language)
        };
        if !own && !wrong() {
            return false;
        }
        self.open_spell_card(ui, word, own, false);
        true
    }

    pub(super) fn open_spell_under(&mut self, ui: &EditorWindow, x: f32, y: f32) -> bool {
        let passages = self.session.pages()[self.page].spell_passages(self.page);
        if passages.is_empty() {
            return false;
        }
        let scale = ui.get_scale().max(0.05);
        // Check connector labels under `(x, y)` first if hit
        if let Some((edge, sub)) = self.label_at((x, y), scale) {
            let place = Lettering::Line(edge, sub);
            if let Some(passage) = passages.iter().find(|p| p.place == place)
                && let Some(rows) = self
                    .session
                    .shown_page(self.page)
                    .edge_label_rows(edge, sub)
            {
                let at = rows.hit((x, y));
                if let Some(area) = rows.word_area(at..at.saturating_add(1)) {
                    let pad = 6.0 / scale;
                    if Box2::new(
                        area.x - pad,
                        area.y - pad,
                        area.w + 2.0 * pad,
                        area.h + 2.0 * pad,
                    )
                    .contains(x, y)
                        && self.open_spell_at(ui, passage, at)
                    {
                        return true;
                    }
                }
            }
        }
        // Check topmost node at `(x, y)`
        let Some(hit_id) = self.session.hit_test_node(self.page, x, y) else {
            return false;
        };
        let place = Lettering::Shape(hit_id);
        let Some(passage) = passages.iter().find(|p| p.place == place) else {
            return false;
        };
        let shown = self.session.shown_page(self.page);
        let Some(rows) = shown.label_rows(hit_id) else {
            return false;
        };
        let at = rows.hit((x, y));
        let Some(word) = checked(passage).find(|w| w.range.start <= at && at <= w.range.end) else {
            return false;
        };
        let Some(area) = rows.word_area(word.range) else {
            return false;
        };
        let pad = 6.0 / scale;
        if !Box2::new(
            area.x - pad,
            area.y - pad,
            area.w + 2.0 * pad,
            area.h + 2.0 * pad,
        )
        .contains(x, y)
        {
            return false;
        }
        self.open_spell_at(ui, passage, at)
    }

    fn go_on_spelling(&mut self, ui: &EditorWindow, card: &Card, next_offset: usize) {
        self.spelling.card = None;
        if card.walk {
            self.walk_spelling(ui, (card.of.page, Some(card.of.place), next_offset));
        }
    }

    fn mutate_leave(
        &mut self,
        ui: &EditorWindow,
        change: impl FnOnce(&mut Leave) -> std::result::Result<(), Trouble>,
    ) -> bool {
        let res = change(Arc::make_mut(&mut self.spelling.leave));
        self.spelling.leave_gen = self.spelling.leave_gen.wrapping_add(1);
        self.spelling.invalidate_wave();
        if let Err(trouble) = res {
            let (ar, en) = say(trouble);
            ui.set_error(if ui.get_rtl() { ar } else { en }.into());
            return false;
        }
        true
    }

    fn drain_spell_answers(&mut self, ui: &EditorWindow) {
        let answers = std::mem::take(&mut *self.spelling.answers.lock().unwrap());
        for (id, answer) in answers {
            match answer {
                Answer::Words(words) => {
                    if let Some(card) = self.spelling.card.as_mut().filter(|c| c.waits == Some(id))
                    {
                        card.words = words;
                        card.waits = None;
                    }
                }
                Answer::Found(found) => {
                    let matches_id = self.spelling.search.as_ref().map(|s| s.id) == Some(id);
                    if matches_id && self.is_spell_searching() {
                        self.spelling.search = None;
                        self.found_mistake(ui, found);
                    }
                }
            }
        }
    }

    fn run_spelling_deed(&mut self, ui: &EditorWindow, deed: &str, value: &str) -> Result<()> {
        match deed {
            "next" if self.is_spell_searching() => {
                let msg = if ui.get_rtl() {
                    SEARCHING.0
                } else {
                    SEARCHING.1
                };
                ui.set_route_status(msg.into());
            }
            "next" => {
                let start = self.spell_start();
                self.walk_spelling(ui, start);
            }
            "close" => {
                self.spelling.card = None;
                ui.invoke_focus_editor();
            }
            "mark" => {
                self.spelling.off = !self.spelling.off;
                self.spelling.invalidate_wave();
                let _ = keep_off(self.spelling.off);
                let msg = match (self.spelling.off, ui.get_rtl()) {
                    (false, false) => "Live spelling marks enabled",
                    (false, true) => "تم تفعيل التدقيق الإملائي أثناء الكتابة",
                    (true, false) => "Live spelling marks hidden",
                    (true, true) => "تم إيقاف علامات التدقيق الإملائي أثناء الكتابة",
                };
                ui.set_route_status(msg.into());
                tracing::info!(marking = !self.spelling.off, "toggled live spelling marks");
            }
            "use" => {
                let Some(card) = self.spelling.card.take() else {
                    return Ok(());
                };
                let with = value
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| card.words.get(i))
                    .cloned()
                    .context("no such suggestion")?;
                let changed = self.session.replace_label_range(
                    card.of.page,
                    card.of.place,
                    card.of.range.clone(),
                    &card.of.raw,
                    &with,
                )?;
                if changed {
                    self.spelling.invalidate_wave();
                    tracing::info!(
                        page = card.of.page,
                        language = ?card.of.language,
                        "applied spelling suggestion"
                    );
                }
                let next_offset = card.of.range.start + with.len();
                self.go_on_spelling(ui, &card, next_offset);
                if self.spelling.card.is_none() {
                    ui.invoke_focus_editor();
                }
            }
            "skip" => {
                let Some(card) = self.spelling.card.take() else {
                    return Ok(());
                };
                let m = &card.of;
                let _ = self.mutate_leave(ui, |leave| {
                    leave.skipped.insert((
                        m.page,
                        m.place,
                        m.range.start,
                        m.range.end,
                        m.word.to_lowercase(),
                    ));
                    Ok(())
                });
                tracing::debug!(page = m.page, "ignored spelling occurrence once");
                self.go_on_spelling(ui, &card, card.of.range.end);
                if self.spelling.card.is_none() {
                    ui.invoke_focus_editor();
                }
            }
            "ignore" | "add" | "forget" => {
                let Some(card) = self.spelling.card.take() else {
                    return Ok(());
                };
                let word = card.of.word.clone();
                let ok = self.mutate_leave(ui, |leave| match deed {
                    "ignore" => leave.ignored.add(&word),
                    "add" => leave.words.add(&word),
                    _ => leave.words.forget(&word),
                });
                if ok {
                    tracing::info!(action = deed, "updated spelling word list");
                    self.go_on_spelling(ui, &card, card.of.range.end);
                    if self.spelling.card.is_none() {
                        ui.invoke_focus_editor();
                    }
                } else {
                    self.spelling.card = Some(card);
                }
            }
            _ => bail!("unknown spelling command"),
        }
        Ok(())
    }
}

pub(super) fn install(
    ui: &EditorWindow,
    state: &Rc<RefCell<Editor>>,
    installing: &Arc<AtomicBool>,
) {
    let tools = ui.global::<Spelling>();
    let weak = ui.as_weak();
    let shared = state.clone();
    let busy = installing.clone();
    let later = slint::Timer::default();

    tools.on_run(move |deed, value| {
        let Some(w) = weak.upgrade() else { return };
        if deed == "stop" {
            let mut s = shared.borrow_mut();
            s.stop_spell_search(&w);
            s.sync_spelling(&w);
            return;
        }
        if deed == "closed" {
            shared.borrow_mut().spelling.keep_last();
            return;
        }
        if is_frozen(&busy, &w) {
            return;
        }
        if deed == "loaded" {
            if let Ok(mut s) = shared.try_borrow_mut() {
                s.spelling.invalidate_wave();
                s.sync_spelling(&w);
            }
            return;
        }
        if deed == "found" {
            let mut s = shared.borrow_mut();
            if w.get_dialog_open() || w.get_confirm_close() {
                s.stop_spell_search(&w);
            }
            s.drain_spell_answers(&w);
            let _ = s.sync(&w);
            return;
        }
        if matches!(deed.as_str(), "look" | "later") {
            let mut s = shared.borrow_mut();
            let words = &mut Arc::make_mut(&mut s.spelling.leave).words;
            let waited = words.waits();
            let trouble = if deed == "later" {
                words.keep_later()
            } else {
                words
                    .keep(Duration::ZERO)
                    .err()
                    .filter(|t| *t != Trouble::InUse)
            };
            let waits = words.waits();
            let changed = words.look() || (waited && !waits);
            if changed {
                s.spelling.leave_gen = s.spelling.leave_gen.wrapping_add(1);
                s.spelling.invalidate_wave();
            }
            if !waits {
                later.stop();
            }
            if changed {
                s.sync_spelling(&w);
            }
            if let Some(trouble) = trouble {
                let (ar, en) = say(trouble);
                w.set_error(if w.get_rtl() { ar } else { en }.into());
            }
            return;
        }
        if !w.invoke_flush() {
            return;
        }
        {
            let mut s = shared.borrow_mut();
            w.set_error(SharedString::default());
            if let Err(err) = s.run_spelling_deed(&w, &deed, &value) {
                tracing::debug!(error = %err, "spelling action failed");
                let msg = if err.is::<rosoom_core::label::UnsafeEdit>() {
                    unsafe_label_edit(w.get_rtl())
                } else if err.is::<rosoom_core::label::TooLong>() {
                    too_long(w.get_rtl())
                } else if w.get_rtl() {
                    "تعذّر تعديل التسمية."
                } else {
                    "Could not update label."
                };
                w.set_error(msg.into());
            }
            let _ = s.sync(&w);
        }
        if shared.borrow().spelling.leave.words.waits() && !later.running() {
            let weak_timer = w.as_weak();
            later.start(slint::TimerMode::Repeated, AGAIN, move || {
                if let Some(win) = weak_timer.upgrade() {
                    win.global::<Spelling>()
                        .invoke_run("later".into(), "".into());
                }
            });
        }
    });

    let weak = ui.as_weak();
    let shared = state.clone();
    let busy = installing.clone();
    tools.on_at(move |x, y| {
        let Some(w) = weak.upgrade() else {
            return false;
        };
        if is_frozen(&busy, &w) || !w.invoke_flush() {
            return false;
        }
        let mut s = shared.borrow_mut();
        let opened = s.open_spell_under(&w, x, y);
        if opened {
            let _ = s.sync(&w);
        }
        opened
    });
}
