// SPDX-License-Identifier: MPL-2.0
//! The window of stencil packs. Files are read, checked and downloaded on a
//! thread of its own. The log gets counts, sizes, times and fixed words only.
use super::*;
use rosoom_core::{MAX_STENCIL_MASTERS, VisioStencil, edit::LinkFault, packs::PackFault};
use rosoom_sets::packs::{Installed, Package, Store, Update};
use std::{
    collections::{HashMap, VecDeque},
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};

/// The shapes on one page of the window.
const PAGE: usize = 8;
/// The shapes of all packs together that are kept in memory.
const MAX_LOADED: usize = 4 * MAX_STENCIL_MASTERS;
/// How many packs are read from the disk at the same time.
const MAX_LOAD_WORKERS: usize = 4;

type Answer<T> = Result<T, PackFault>;

thread_local! {
    static FOLDER: RefCell<Option<Option<PathBuf>>> = const { RefCell::new(None) };
}

/// Keep stencil packs in this folder, or nowhere, for the windows that this
/// thread opens.
pub fn keep_stencil_packs_in(folder: Option<PathBuf>) {
    FOLDER.with_borrow_mut(|kept| *kept = Some(folder));
}

fn store() -> Option<Store> {
    FOLDER
        .with_borrow(Clone::clone)
        .unwrap_or_else(|| kept().map(|folder| folder.join("packs")))
        .map(Store::new)
}

/// A pack to read.
#[derive(Clone)]
struct Load {
    id: String,
    /// The shapes that its manifest promises.
    masters: usize,
    /// The turn it was asked for in.
    turn: u64,
}

/// What a thread was asked to do, with its answer.
enum Done {
    Loaded(Load, Answer<Vec<VisioStencil>>),
    Installed(Answer<(Installed, Vec<VisioStencil>)>),
    Checked(String, Answer<Option<Update>>),
}

#[derive(Clone, Copy, Default)]
enum Said {
    #[default]
    Nothing,
    Installed(usize),
    UpToDate,
    Newer,
    Removed,
    Failed(PackFault),
}

struct Packs {
    store: Option<Store>,
    shelf: shape_window::SharedShapes,
    list: Vec<Installed>,
    /// The packs that are on the shelf or on their way to it, each with the turn
    /// that put it there. What an older turn brings is not used.
    asked: HashMap<String, u64>,
    turns: u64,
    /// The packs that wait for a thread.
    pending: VecDeque<Load>,
    /// How many packs are being read.
    loading: usize,
    /// The shapes promised by the packs that wait or are being read.
    in_flight_masters: usize,
    problems: HashMap<String, PackFault>,
    /// Those with a problem only because the others take all the room, with the
    /// room that each of them needs.
    crowded: HashMap<String, usize>,
    newer: HashMap<String, String>,
    said: Said,
    page: usize,
    /// How many threads are at work, and how many of them hold up the window.
    working: usize,
    waiting: usize,
    send: Sender<(Instant, Done)>,
    done: Receiver<(Instant, Done)>,
    poll: slint::Timer,
}

fn fault_text(fault: PackFault, rtl: bool) -> String {
    let (en, ar) = match fault {
        PackFault::Manifest => (
            "This is not a stencil pack that Rosoom can use.",
            "هذه ليست حزمة قوالب يمكن لرسوم استخدامها.",
        ),
        PackFault::TooLarge | PackFault::Link(LinkFault::TooLarge) => (
            "The pack is too large. A pack can have 64 files and 4,096 shapes.",
            "الحزمة كبيرة جدًا. يمكن أن تحتوي الحزمة ٦٤ ملفًا و٤٠٩٦ شكلًا.",
        ),
        PackFault::Digest => (
            "A file does not match its SHA-256, so it was not used. Install the pack again.",
            "لا يطابق أحد الملفات بصمة SHA-256، لذلك لم يُستخدم. ثبّت الحزمة من جديد.",
        ),
        PackFault::Missing => ("A stencil file is missing.", "أحد ملفات القوالب غير موجود."),
        PackFault::Stencil => (
            "A stencil file could not be read, or it has no shapes.",
            "تعذّرت قراءة أحد ملفات القوالب، أو أنه بلا أشكال.",
        ),
        PackFault::Older => (
            "A newer version of this pack is installed.",
            "إصدار أحدث من هذه الحزمة مثبّت بالفعل.",
        ),
        PackFault::SameVersion => (
            "The files changed but the version did not. Ask the publisher for a new version.",
            "تغيّرت الملفات ولم يتغيّر رقم الإصدار. اطلب من الناشر إصدارًا جديدًا.",
        ),
        PackFault::Publisher => (
            "This pack is from another publisher than the installed one. Remove that one first.",
            "ناشر هذه الحزمة ليس ناشر الحزمة المثبّتة. أزل تلك أولًا.",
        ),
        PackFault::NoUpdates => (
            "This pack has no address for updates.",
            "ليس لهذه الحزمة عنوان للتحديثات.",
        ),
        PackFault::Link(fault) => return data_links::fault_text(fault, rtl),
        PackFault::Disk => (
            "The pack could not be saved on this computer.",
            "تعذّر حفظ الحزمة على هذا الحاسوب.",
        ),
    };
    if rtl { ar } else { en }.to_owned()
}

type Shared = Rc<RefCell<Packs>>;

impl Packs {
    fn new(store: Option<Store>, shelf: shape_window::SharedShapes) -> Self {
        let (send, done) = channel();
        Self {
            store,
            shelf,
            list: vec![],
            asked: HashMap::new(),
            turns: 0,
            pending: VecDeque::new(),
            loading: 0,
            in_flight_masters: 0,
            problems: HashMap::new(),
            crowded: HashMap::new(),
            newer: HashMap::new(),
            said: Said::Nothing,
            page: 0,
            working: 0,
            waiting: 0,
            send,
            done,
            poll: Default::default(),
        }
    }

    /// Put each pack that is on and not on the shelf yet in the queue. One that
    /// cannot fit in memory with the others is not even read. It gets another
    /// chance each time this is called, as there may be room by then.
    fn queue_loads(&mut self) {
        let mut on_shelf = self.shelf.borrow().masters();
        on_shelf += self.in_flight_masters;
        for pack in self.list.iter().filter(|pack| pack.enabled) {
            let id = &pack.manifest.id;
            let failed = self.problems.contains_key(id) && !self.crowded.contains_key(id);
            if self.asked.contains_key(id) || failed {
                continue;
            }
            let seen = self.crowded.get(id).copied().unwrap_or_default();
            let masters = pack.manifest.masters().max(seen);
            if on_shelf + masters > MAX_LOADED {
                let fault = PackFault::TooLarge;
                self.problems.insert(id.clone(), fault);
                // One that is too large by itself never fits.
                let is_new =
                    masters > MAX_LOADED || self.crowded.insert(id.clone(), masters).is_none();
                if is_new {
                    tracing::warn!(
                        reason = fault.reason(),
                        masters,
                        loaded = on_shelf,
                        "did not load a stencil pack"
                    );
                }
                continue;
            }
            if self.crowded.remove(id).is_some() {
                self.problems.remove(id);
            }
            on_shelf += masters;
            self.in_flight_masters += masters;
            self.turns += 1;
            self.asked.insert(id.clone(), self.turns);
            self.pending.push_back(Load {
                id: id.clone(),
                masters,
                turn: self.turns,
            });
        }
    }

    /// The next pack to read, if a thread is free for it.
    fn next_load(&mut self) -> Option<Load> {
        if self.loading >= MAX_LOAD_WORKERS {
            return None;
        }
        let next = self.pending.pop_front()?;
        self.loading += 1;
        Some(next)
    }

    /// A pack was read, or no thread could be started for it.
    fn end_load(&mut self, masters: usize) {
        self.loading = self.loading.saturating_sub(1);
        self.in_flight_masters = self.in_flight_masters.saturating_sub(masters);
    }

    /// Take a pack out of the queue and off the shelf, and do not use what is
    /// being read of it. That makes room for packs that did not fit.
    fn put_away(&mut self, id: &str) {
        self.unqueue(id);
        self.asked.remove(id);
        self.shelf.borrow_mut().drop_pack(id);
        self.problems
            .retain(|_, fault| *fault != PackFault::TooLarge);
        // The others keep what is known about their size.
        self.crowded.remove(id);
    }

    fn unqueue(&mut self, id: &str) {
        let mut freed = 0;
        self.pending.retain(|load| {
            let keep = load.id != id;
            freed += if keep { 0 } else { load.masters };
            keep
        });
        self.in_flight_masters = self.in_flight_masters.saturating_sub(freed);
    }

    /// Show what is there, in the language that the window has now.
    fn show(&mut self, ui: &EditorWindow) {
        let window = ui.global::<StencilPacks>();
        let rtl = ui.get_rtl();
        let mut shelf = self.shelf.borrow_mut();
        window.set_packs(model(self.list.iter().map(|pack| {
            let id = &pack.manifest.id;
            let problem = self.problems.get(id);
            PackRow {
                id: id.into(),
                title: pack.manifest.title(rtl).into(),
                publisher: match (pack.manifest.is_local(), rtl) {
                    (false, _) => pack.manifest.publisher.as_str().into(),
                    (true, false) => "This computer".into(),
                    (true, true) => "هذا الحاسوب".into(),
                },
                version: pack.manifest.version.as_str().into(),
                masters: pack.manifest.masters() as i32,
                enabled: pack.enabled,
                macros: shelf.pack_has_macros(id),
                updates: pack.manifest.updates.is_some(),
                newer: self.newer.get(id).map(Into::into).unwrap_or_default(),
                problem: problem
                    .map(|f| fault_text(*f, rtl))
                    .unwrap_or_default()
                    .into(),
            }
        })));
        let found = shelf.find(&window.get_query());
        let pages = found.len().div_ceil(PAGE);
        self.page = self.page.min(pages.saturating_sub(1));
        window.set_all(shelf.masters() as i32);
        window.set_found(found.len() as i32);
        window.set_page(self.page as i32);
        window.set_pages(pages as i32);
        let dark = ui.get_dark();
        let tiles: Vec<MasterTile> = found
            .iter()
            .skip(self.page * PAGE)
            .take(PAGE)
            .map(|&(stencil, master)| shelf.tile(stencil, master, dark, rtl))
            .collect();
        window.set_tiles(model(tiles.into_iter()));
        window.set_busy(self.waiting > 0);
        let status = match (self.said, rtl) {
            (Said::Nothing | Said::Failed(_), _) => String::new(),
            (Said::Installed(n), false) => format!("Installed the pack ({n} shapes)."),
            (Said::Installed(n), true) => format!("ثُبّتت الحزمة ({n} شكل)."),
            (Said::UpToDate, false) => "This pack is up to date.".into(),
            (Said::UpToDate, true) => "هذه الحزمة محدّثة.".into(),
            (Said::Newer, false) => "A newer version is available.".into(),
            (Said::Newer, true) => "يتوفر إصدار أحدث.".into(),
            (Said::Removed, false) => "Removed the pack.".into(),
            (Said::Removed, true) => "أُزيلت الحزمة.".into(),
        };
        window.set_status(status.into());
        let problem = match self.said {
            Said::Failed(fault) => fault_text(fault, rtl),
            _ => String::new(),
        };
        window.set_problem(problem.into());
    }

    fn list_again(&mut self) {
        self.list = self.store.as_ref().map(Store::list).unwrap_or_default();
    }

    fn is_on(&self, id: &str) -> bool {
        let pack = self.list.iter().find(|pack| pack.manifest.id == id);
        pack.is_some_and(|pack| pack.enabled)
    }

    fn put_on_shelf(&mut self, id: &str, stencils: Vec<VisioStencil>) -> Answer<()> {
        let Some(pack) = self.list.iter().find(|pack| pack.manifest.id == id) else {
            return Ok(());
        };
        let mut shelf = self.shelf.borrow_mut();
        shelf.drop_pack(id);
        let masters: usize = stencils.iter().map(|s| s.masters.len()).sum();
        if shelf.masters() + self.in_flight_masters + masters > MAX_LOADED {
            // It may have more than its manifest says. Wait until that fits.
            if masters <= MAX_LOADED {
                self.crowded.insert(id.to_owned(), masters);
            }
            return Err(PackFault::TooLarge);
        }
        shelf.load_pack(&pack.manifest, stencils);
        Ok(())
    }

    fn finish(&mut self, started: Instant, done: Done) {
        let elapsed_ms = started.elapsed().as_millis() as u64;
        self.working = self.working.saturating_sub(1);
        let about = |stencils: &[VisioStencil]| {
            let masters: usize = stencils.iter().map(|s| s.masters.len()).sum();
            (masters, stencils.iter().any(|s| s.has_macros))
        };
        let failed = |what: &'static str, fault: PackFault| {
            let status = match fault {
                PackFault::Link(LinkFault::Status(status)) => status,
                _ => 0,
            };
            tracing::warn!(
                reason = fault.reason(),
                source = what,
                status,
                elapsed_ms,
                "stencil pack operation failed"
            );
        };
        match done {
            Done::Loaded(load, answer) => {
                self.end_load(load.masters);
                let id = load.id;
                // It was updated, removed or turned off since then.
                if self.asked.get(&id) != Some(&load.turn) {
                    return;
                }
                // It was turned off or removed meanwhile.
                if !self.is_on(&id) {
                    self.asked.remove(&id);
                    return;
                }
                let loaded = answer.and_then(|stencils| {
                    let (masters, macros) = about(&stencils);
                    let files = stencils.len();
                    self.put_on_shelf(&id, stencils)?;
                    tracing::info!(files, masters, macros, elapsed_ms, "loaded a stencil pack");
                    Ok(())
                });
                if let Err(fault) = loaded {
                    failed("load", fault);
                    self.asked.remove(&id);
                    self.problems.insert(id, fault);
                }
            }
            Done::Installed(answer) => {
                self.waiting = self.waiting.saturating_sub(1);
                match answer {
                    Ok((pack, stencils)) => {
                        let id = pack.manifest.id;
                        let (masters, macros) = about(&stencils);
                        tracing::info!(
                            files = stencils.len(),
                            masters,
                            macros,
                            elapsed_ms,
                            "installed a stencil pack"
                        );
                        self.list_again();
                        self.problems.remove(&id);
                        self.newer.remove(&id);
                        self.said = Said::Installed(masters);
                        self.put_away(&id);
                        if self.is_on(&id) {
                            self.turns += 1;
                            self.asked.insert(id.clone(), self.turns);
                            // Without room for it now, it waits for its turn like
                            // the others.
                            if let Err(fault) = self.put_on_shelf(&id, stencils) {
                                failed("load", fault);
                                self.asked.remove(&id);
                            }
                        }
                    }
                    Err(fault) => {
                        failed("install", fault);
                        self.said = Said::Failed(fault);
                    }
                }
            }
            Done::Checked(id, answer) => {
                self.waiting = self.waiting.saturating_sub(1);
                match answer {
                    Ok(update) => {
                        tracing::info!(
                            newer = update.is_some(),
                            elapsed_ms,
                            "looked for a newer stencil pack"
                        );
                        self.said = match update {
                            Some(update) => {
                                self.newer.insert(id, update.manifest.version);
                                Said::Newer
                            }
                            None => Said::UpToDate,
                        };
                    }
                    Err(fault) => {
                        failed("update", fault);
                        self.said = Said::Failed(fault);
                    }
                }
            }
        }
    }
}

/// Show the packs anew, and the shapes of the library if it is open.
fn show_all(ui: &EditorWindow, packs: &Shared) {
    packs.borrow_mut().show(ui);
    if ui.get_library_open() && !ui.get_books_open() {
        ui.invoke_search_shapes(ui.get_shape_query());
    }
}

/// Do `job` on a thread. The window waits for it if someone asked for it there.
fn work(
    ui: &EditorWindow,
    packs: &Shared,
    asked: bool,
    job: impl FnOnce() -> Done + Send + 'static,
) -> bool {
    let started = Instant::now();
    let mut p = packs.borrow_mut();
    let send = p.send.clone();
    let worker = std::thread::Builder::new()
        .name("stencil-pack".into())
        .spawn(move || {
            let _ = send.send((started, job()));
        });
    if worker.is_err() {
        p.said = Said::Failed(PackFault::Disk);
        return false;
    }
    p.working += 1;
    if asked {
        p.waiting += 1;
        p.said = Said::Nothing;
    }
    let weak = ui.as_weak();
    let shared = Rc::downgrade(packs);
    p.poll.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(50),
        move || {
            let (Some(w), Some(packs)) = (weak.upgrade(), shared.upgrade()) else {
                return;
            };
            let mut some = false;
            {
                let Ok(mut p) = packs.try_borrow_mut() else {
                    return;
                };
                while let Ok((started, done)) = p.done.try_recv() {
                    p.finish(started, done);
                    some = true;
                }
                if p.working == 0 {
                    p.poll.stop();
                }
            }
            if some {
                load(&w, &packs);
                show_all(&w, &packs);
            }
        },
    );
    true
}

/// Read each pack that is on and not on the shelf yet, a few at a time. The rest
/// is read as those are done.
fn load(ui: &EditorWindow, packs: &Shared) {
    let store = {
        let mut p = packs.borrow_mut();
        if p.list.is_empty() {
            p.list_again();
        }
        p.queue_loads();
        p.store.clone()
    };
    let Some(store) = store else { return };
    loop {
        // Not in the loop's head, where the window would stay borrowed.
        let next = packs.borrow_mut().next_load();
        let Some(next) = next else { return };
        let (store, load) = (store.clone(), next.clone());
        let started = work(ui, packs, false, move || {
            let answer = store.load(&load.id);
            Done::Loaded(load, answer)
        });
        if !started {
            let mut p = packs.borrow_mut();
            p.end_load(next.masters);
            p.asked.remove(&next.id);
            p.problems.insert(next.id, PackFault::Disk);
        }
    }
}

fn pick(ui: &EditorWindow, folder: bool) -> Vec<PathBuf> {
    let dialog = rfd::FileDialog::new().set_parent(&ui.window().window_handle());
    ui.set_picking(true);
    let picked = if folder {
        dialog.pick_folder().into_iter().collect()
    } else {
        let name = if ui.get_rtl() {
            "حزمة قوالب أو ملفات Visio"
        } else {
            "Stencil pack or Visio stencils"
        };
        dialog
            .add_filter(name, &["json", "vssx", "vssm"])
            .pick_files()
            .unwrap_or_default()
    };
    ui.set_picking(false);
    picked
}

/// `kind` is 0 for an address, 1 for files, one on each line, and 2 for a folder.
fn install(ui: &EditorWindow, packs: &Shared, kind: i32, given: &str) -> bool {
    let store = {
        let p = packs.borrow();
        if p.waiting > 0 {
            return false;
        }
        p.store.clone()
    };
    let Some(store) = store else {
        packs.borrow_mut().said = Said::Failed(PackFault::Disk);
        show_all(ui, packs);
        return false;
    };
    let given = given.trim();
    let paths: Vec<PathBuf> = match (kind, given) {
        (0, _) => vec![],
        (_, "") => pick(ui, kind == 2),
        _ => given.lines().map(PathBuf::from).collect(),
    };
    if kind != 0 && paths.is_empty() {
        return false;
    }
    let address = given.to_owned();
    let fetch = data_links::fetcher(Duration::from_secs(90));
    let started = work(ui, packs, true, move || {
        let package = match kind {
            0 => Package::from_web(&address, &*fetch),
            2 => Package::from_folder(&paths[0], &*fetch),
            _ => Package::from_files(&paths, &*fetch),
        };
        Done::Installed(package.and_then(|package| store.install(package)))
    });
    show_all(ui, packs);
    started
}

fn update(ui: &EditorWindow, packs: &Shared, id: String) {
    let (store, newer) = {
        let p = packs.borrow();
        if p.waiting > 0 {
            return;
        }
        (p.store.clone(), p.newer.contains_key(&id))
    };
    let Some(store) = store else { return };
    let fetch = data_links::fetcher(Duration::from_secs(90));
    work(ui, packs, true, move || {
        if newer {
            Done::Installed(store.update(&id, &*fetch))
        } else {
            let answer = store.check_update(&id, &*fetch);
            Done::Checked(id, answer)
        }
    });
    show_all(ui, packs);
}

fn enable(ui: &EditorWindow, packs: &Shared, id: &str, on: bool) {
    {
        let mut p = packs.borrow_mut();
        let set = match &p.store {
            Some(store) => store.set_enabled(id, on),
            None => Err(PackFault::Disk),
        };
        p.list_again();
        match set {
            Ok(()) => {
                p.said = Said::Nothing;
                p.problems.remove(id);
                if !on {
                    p.put_away(id);
                }
                tracing::info!(on, "turned a stencil pack on or off");
            }
            Err(fault) => {
                tracing::warn!(
                    reason = fault.reason(),
                    "could not turn a stencil pack on or off"
                );
                p.said = Said::Failed(fault);
            }
        }
    }
    load(ui, packs);
    show_all(ui, packs);
}

fn remove(ui: &EditorWindow, packs: &Shared, id: &str) {
    {
        let mut p = packs.borrow_mut();
        let removed = match &p.store {
            Some(store) => store.remove(id),
            None => Err(PackFault::Disk),
        };
        p.list_again();
        p.said = match removed {
            Ok(()) => {
                p.put_away(id);
                p.problems.remove(id);
                p.newer.remove(id);
                tracing::info!(packs = p.list.len(), "removed a stencil pack");
                Said::Removed
            }
            Err(fault) => {
                tracing::warn!(reason = fault.reason(), "could not remove a stencil pack");
                Said::Failed(fault)
            }
        };
    }
    load(ui, packs);
    show_all(ui, packs);
}

/// The answer shows the packs again, after the language changed.
pub(super) fn wire(
    ui: &EditorWindow,
    state: &Rc<RefCell<Editor>>,
    installing: &Arc<AtomicBool>,
) -> impl Fn(&EditorWindow) + 'static + use<> {
    let shelf = state.borrow().shapes.clone();
    let packs = Rc::new(RefCell::new(Packs::new(store(), shelf)));
    let window = ui.global::<StencilPacks>();
    let hold = || (ui.as_weak(), packs.clone(), installing.clone());

    let (weak, shared, _) = hold();
    window.on_load(move || {
        if let Some(w) = weak.upgrade() {
            load(&w, &shared);
            shared.borrow_mut().show(&w);
        }
    });
    let (weak, shared, _) = hold();
    window.on_show(move |_, page| {
        if let Some(w) = weak.upgrade() {
            let mut p = shared.borrow_mut();
            p.page = usize::try_from(page).unwrap_or_default();
            p.show(&w);
        }
    });
    let (weak, shared, frozen) = hold();
    window.on_install(move |kind, given| {
        weak.upgrade().is_some_and(|w| {
            !is_frozen(&frozen, &w) && !w.get_picking() && install(&w, &shared, kind, &given)
        })
    });
    let (weak, shared, frozen) = hold();
    window.on_enable(move |id, on| {
        if let Some(w) = weak.upgrade()
            && !is_frozen(&frozen, &w)
        {
            enable(&w, &shared, &id, on);
        }
    });
    let (weak, shared, frozen) = hold();
    window.on_update(move |id| {
        if let Some(w) = weak.upgrade()
            && !is_frozen(&frozen, &w)
        {
            update(&w, &shared, id.into());
        }
    });
    let (weak, shared, frozen) = hold();
    window.on_remove(move |id| {
        if let Some(w) = weak.upgrade()
            && !is_frozen(&frozen, &w)
        {
            remove(&w, &shared, &id);
        }
    });
    let weak = ui.as_weak();
    window.on_insert(move |key| {
        if let Some(w) = weak.upgrade() {
            w.invoke_place_shape(key, false, 0., 0.);
        }
    });
    move |ui| packs.borrow_mut().show(ui)
}

#[cfg(test)]
#[path = "../../../rosoom-core/tests/support/stencil.rs"]
mod made;

#[cfg(test)]
mod tests {
    use super::*;
    use rosoom_core::packs::{PackEntry, PackManifest, PackPlace};

    fn listed(count: usize, masters: usize) -> Packs {
        let mut packs = Packs::new(None, Default::default());
        packs.list = (0..count)
            .map(|at| Installed {
                manifest: PackManifest {
                    id: format!("example.p{at:03}"),
                    title_en: "Pack".into(),
                    title_ar: String::new(),
                    version: "1".into(),
                    publisher: "Example".into(),
                    updates: None,
                    tags: vec![],
                    entries: vec![PackEntry {
                        place: PackPlace::File("a.vssx".into()),
                        sha256: "0".repeat(64),
                        masters,
                        title: String::new(),
                        tags: vec![],
                    }],
                },
                enabled: true,
            })
            .collect();
        packs
    }

    #[test]
    fn at_most_four_packs_are_read_at_once_and_all_get_their_turn() {
        let mut packs = listed(50, 10);
        packs.queue_loads();
        // Asking again adds none twice.
        packs.queue_loads();
        assert_eq!((packs.pending.len(), packs.in_flight_masters), (50, 500));
        let mut reading = VecDeque::new();
        let mut seen = std::collections::HashSet::new();
        loop {
            while let Some(load) = packs.next_load() {
                assert!(seen.insert(load.id.clone()), "read twice");
                reading.push_back(load);
            }
            assert!(reading.len() <= MAX_LOAD_WORKERS);
            assert_eq!(packs.loading, reading.len());
            let Some(load) = reading.pop_front() else {
                break;
            };
            // It makes room whether it could be read or not.
            let answer = match seen.len() % 2 {
                0 => Ok(vec![]),
                _ => Err(PackFault::Missing),
            };
            packs.finish(Instant::now(), Done::Loaded(load, answer));
        }
        assert_eq!(seen.len(), 50);
        assert_eq!((packs.loading, packs.in_flight_masters), (0, 0));
    }

    #[test]
    fn packs_that_cannot_fit_are_refused_before_they_are_read() {
        let mut packs = listed(6, MAX_STENCIL_MASTERS);
        packs.queue_loads();
        assert_eq!(packs.in_flight_masters, MAX_LOADED);
        assert_eq!(packs.pending.len(), 4);
        let mut refused: Vec<_> = packs.problems.iter().collect();
        refused.sort_by_key(|(id, _)| *id);
        assert_eq!(
            refused,
            [
                (&"example.p004".to_owned(), &PackFault::TooLarge),
                (&"example.p005".to_owned(), &PackFault::TooLarge)
            ]
        );
        // One that waits is taken away, so another one fits.
        packs.list.remove(3);
        packs.put_away("example.p003");
        packs.queue_loads();
        assert_eq!(packs.in_flight_masters, MAX_LOADED);
        assert!(packs.pending.iter().any(|load| load.id == "example.p004"));
        assert_eq!(packs.problems.len(), 1);
    }

    fn waiting(packs: &Packs) -> Vec<&str> {
        packs.pending.iter().map(|load| &*load.id).collect()
    }

    #[test]
    fn a_pack_that_could_not_be_read_gives_its_room_to_the_next() {
        let mut packs = listed(5, MAX_STENCIL_MASTERS);
        packs.queue_loads();
        let first = packs.next_load().unwrap();
        assert_eq!(first.id, "example.p000");
        packs.queue_loads();
        assert_eq!(packs.problems["example.p004"], PackFault::TooLarge);
        let answer = Err(PackFault::Digest);
        packs.finish(Instant::now(), Done::Loaded(first, answer));
        packs.queue_loads();
        assert_eq!(
            waiting(&packs),
            [
                "example.p001",
                "example.p002",
                "example.p003",
                "example.p004"
            ]
        );
        assert_eq!(packs.in_flight_masters, MAX_LOADED);
        // The damaged one is not tried again and again.
        assert_eq!(packs.problems.len(), 1);
        assert_eq!(packs.problems["example.p000"], PackFault::Digest);
    }

    #[test]
    fn a_pack_that_never_fits_stays_refused() {
        let mut packs = listed(1, MAX_LOADED + 1);
        for _ in 0..3 {
            packs.queue_loads();
            assert!(packs.pending.is_empty());
            assert_eq!(packs.problems["example.p000"], PackFault::TooLarge);
        }
        assert!(packs.crowded.is_empty());
    }

    fn boxes(count: usize) -> Vec<VisioStencil> {
        let bytes = made::many(count, false);
        vec![rosoom_core::read_visio_stencil("a", &bytes).unwrap()]
    }

    #[test]
    fn a_pack_with_more_than_it_said_waits_for_enough_room() {
        let mut packs = listed(5, MAX_STENCIL_MASTERS);
        packs.list[0].manifest.entries[0].masters = 1;
        packs.list[4].manifest.entries[0].masters = MAX_STENCIL_MASTERS - 1;
        packs.queue_loads();
        assert_eq!(packs.in_flight_masters, MAX_LOADED);
        let first = packs.next_load().unwrap();
        let second = packs.next_load().unwrap();
        packs.finish(Instant::now(), Done::Loaded(first, Ok(boxes(3))));
        assert_eq!(packs.shelf.borrow().masters(), 0);

        // There is room for the one that it said, but not for the three it has.
        let others = ["example.p002", "example.p003", "example.p004"];
        for _ in 0..2 {
            packs.queue_loads();
            assert_eq!(waiting(&packs), others);
            assert_eq!(packs.problems["example.p000"], PackFault::TooLarge);
        }

        // Taking away one that is not loaded changes nothing for it.
        packs.put_away("example.p999");
        packs.queue_loads();
        assert_eq!(waiting(&packs), others);

        let answer = Err(PackFault::Missing);
        packs.finish(Instant::now(), Done::Loaded(second, answer));
        packs.queue_loads();
        assert_eq!(waiting(&packs)[3], "example.p000");
        assert!(!packs.problems.contains_key("example.p000"));
        let load = packs.pending.pop_back().unwrap();
        assert_eq!(load.masters, 3);
        packs.loading += 1;
        packs.finish(Instant::now(), Done::Loaded(load, Ok(boxes(3))));
        assert_eq!(packs.shelf.borrow().masters(), 3);
        assert_eq!(packs.in_flight_masters, MAX_LOADED - 4096 - 1);
        assert!(packs.crowded.is_empty());
        packs.queue_loads();
        assert_eq!(waiting(&packs), others);
    }

    #[test]
    fn a_pack_that_the_store_finds_too_large_is_not_tried_again() {
        let mut packs = listed(1, 1);
        packs.queue_loads();
        let load = packs.next_load().unwrap();
        let answer = Err(PackFault::TooLarge);
        packs.finish(Instant::now(), Done::Loaded(load, answer));
        packs.queue_loads();
        assert!(packs.pending.is_empty() && packs.crowded.is_empty());
        assert_eq!(packs.problems["example.p000"], PackFault::TooLarge);
    }

    #[test]
    fn what_was_read_before_an_update_is_not_used_after_it() {
        let folder = tempfile::tempdir().unwrap();
        let from = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let install = |count: usize| {
            let file = from.path().join("racks.vssx");
            std::fs::write(&file, made::many(count, false)).unwrap();
            let fetch = data_links::fetcher(Duration::from_secs(1));
            store.install(Package::from_files(&[file], &*fetch).unwrap())
        };
        let id = install(2).unwrap().0.manifest.id;
        let mut packs = Packs::new(Some(store.clone()), Default::default());
        packs.list_again();
        packs.queue_loads();
        let old = packs.next_load().unwrap();
        assert_eq!((&old.id, packs.in_flight_masters), (&id, 2));

        packs.finish(Instant::now(), Done::Installed(install(5)));
        assert_eq!(packs.shelf.borrow().masters(), 5);
        // Neither the shapes nor a fault of the old files count any more.
        let late = Done::Loaded(old.clone(), Ok(boxes(2)));
        packs.finish(Instant::now(), late);
        assert_eq!(packs.shelf.borrow().masters(), 5);
        assert_eq!((packs.loading, packs.in_flight_masters), (0, 0));
        packs.loading = 1;
        packs.finish(Instant::now(), Done::Loaded(old, Err(PackFault::Missing)));
        assert!(packs.problems.is_empty());
        packs.queue_loads();
        assert!(packs.pending.is_empty(), "it is on the shelf");

        // Off and on again while it is read: only the second read counts.
        packs.put_away(&id);
        packs.queue_loads();
        let old = packs.next_load().unwrap();
        packs.put_away(&id);
        packs.queue_loads();
        let new = packs.next_load().unwrap();
        packs.finish(Instant::now(), Done::Loaded(old, Ok(boxes(2))));
        assert_eq!(packs.shelf.borrow().masters(), 0);
        assert_eq!((packs.loading, packs.in_flight_masters), (1, 5));
        packs.finish(Instant::now(), Done::Loaded(new, Ok(boxes(5))));
        assert_eq!(packs.shelf.borrow().masters(), 5);
        assert_eq!((packs.loading, packs.in_flight_masters), (0, 0));
    }
}
