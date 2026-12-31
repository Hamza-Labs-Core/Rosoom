// SPDX-License-Identifier: MPL-2.0
//! The live data links of the diagram, one for each page: reading a table from its
//! address, putting it on the shapes, and doing that again while the diagram is
//! open. The log gets counts, sizes, times and fixed words only.
use super::*;
use chrono::{DateTime, Local};
use i_slint_core::{SlintContext, animations::Instant as Tick};
use rosoom_core::edit::{
    DataSource, Fetch, LinkFault, LinkReport, Loaded, RemoteTable, SheetLinkConfig, SheetTable,
    SignIn, TableFormat, check_address, load_table,
};
use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::{Duration, Instant},
};

/// The choices of the window, in minutes.
const EVERY: [u64; 5] = [0, 1, 5, 15, 60];
/// What fits in the preview.
const COLUMNS: usize = 5;
const ROWS: usize = 6;
/// How many pages may be read at the same time without anyone asking.
const MAX_REPEATS: usize = 4;

type SharedFetch = Arc<dyn Fetch + Send + Sync>;

thread_local! {
    static FETCH: RefCell<Option<SharedFetch>> = const { RefCell::new(None) };
}

/// Read tables and stencil packs with `fetch` instead of the network, for the
/// windows that this thread opens.
pub fn fetch_tables_with(fetch: Arc<dyn Fetch + Send + Sync>) {
    FETCH.with_borrow_mut(|kept| *kept = Some(fetch));
}

/// What reads from the web. `limit` is how long one answer may take.
pub(super) fn fetcher(limit: Duration) -> SharedFetch {
    FETCH
        .with_borrow(Clone::clone)
        .unwrap_or_else(|| Arc::new(rosoom_sets::net::Web::new(limit)))
}

/// Now, on the clock that the timers of the window go by.
fn now() -> Tick {
    SlintContext::current().map_or_else(Tick::default, |here| Tick::now(&here))
}

/// Rows and where they go.
struct Put<'a> {
    page: usize,
    source: &'a DataSource,
    table: &'a SheetTable,
    before: Option<&'a SheetTable>,
    config: &'a SheetLinkConfig,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Then {
    /// Show the table, and put it on the shapes if the page has this link.
    Show,
    /// Link the page to the table.
    Link,
    /// Nobody asked: it is time again.
    Again,
}

struct Work {
    answer: Receiver<Result<Loaded, LinkFault>>,
    /// What came, until the page is at rest.
    ready: Option<Result<Loaded, LinkFault>>,
    table: RemoteTable,
    sign_in: Option<SignIn>,
    config: SheetLinkConfig,
    started: Instant,
    then: Then,
}

/// What the window says about the link.
#[derive(Clone, Copy, Default)]
enum Told {
    #[default]
    Nothing,
    /// The file has a link that was not read since it was opened.
    Saved,
    Reading,
    Read(DateTime<Local>),
    Failed(LinkFault),
    File,
    Unlinked,
}

/// The link of one page. The sign-in is only ever here and in the window.
#[derive(Default)]
struct PageLink {
    /// The table that the page is linked to since it was read here.
    table: Option<RemoteTable>,
    /// Which link of the page that is, as undo can bring back another one.
    source: Option<u64>,
    sign_in: Option<SignIn>,
    /// The last good read, what it did, and with which keys and rules.
    last: Option<(SheetTable, LinkReport, SheetLinkConfig)>,
    /// How often to read again. 0 is never.
    every_secs: u64,
    next_due: Option<Tick>,
    told: Told,
    work: Option<Work>,
}

impl PageLink {
    /// The time of the next read, from now, if there is something to repeat.
    fn plan(&mut self) {
        self.next_due = (self.every_secs > 0 && self.table.is_some())
            .then(|| now() + Duration::from_secs(self.every_secs));
    }

    fn is_due(&self, now: Tick) -> bool {
        self.work.is_none() && self.next_due.is_some_and(|due| due <= now)
    }
}

/// The links of one open diagram. They go away with the diagram, and the timers
/// and sign-ins with them.
#[derive(Default)]
pub(super) struct DataLink {
    /// By [`DiagramPage::id`], which stays when a page is renamed or moved.
    pages: HashMap<u64, PageLink>,
    /// The page that the fields of the window are about.
    shown: Option<u64>,
    poll: slint::Timer,
    again: slint::Timer,
}

pub(super) fn fault_text(fault: LinkFault, rtl: bool) -> String {
    let (en, ar) = match fault {
        LinkFault::Address => (
            "Enter an address that starts with https://, without a name or password in it.",
            "أدخل عنوانًا يبدأ بـ https:// ولا يحتوي اسمًا أو كلمة مرور.",
        ),
        LinkFault::Private => (
            "This address is on this computer or a private network. Use a public address.",
            "هذا العنوان على هذا الحاسوب أو على شبكة خاصة. استخدم عنوانًا عامًا.",
        ),
        LinkFault::SignIn => (
            "Write the sign-in header as Name: value, or as a token.",
            "اكتب ترويسة الدخول بالشكل Name: value أو كرمز دخول.",
        ),
        LinkFault::Network => (
            "Could not reach the server. Check the address and the connection.",
            "تعذّر الوصول إلى الخادم. تحقّق من العنوان والاتصال.",
        ),
        LinkFault::Timeout => (
            "The server took too long to answer.",
            "استغرق الخادم وقتًا طويلًا للرد.",
        ),
        LinkFault::Redirect => (
            "The address leads to a place that is not allowed.",
            "يقود العنوان إلى مكان غير مسموح به.",
        ),
        LinkFault::Status(401 | 403) => (
            "The server did not accept the sign-in. Check the sign-in header.",
            "لم يقبل الخادم تسجيل الدخول. تحقّق من ترويسة الدخول.",
        ),
        LinkFault::Status(status) => {
            return if rtl {
                format!("ردّ الخادم بالرمز {status}.")
            } else {
                format!("The server answered with {status}.")
            };
        }
        LinkFault::TooLarge => (
            "The table is too large. It can have 4,096 rows and 64 columns. Name the columns that you need.",
            "الجدول كبير جدًا. يمكن أن يحتوي ٤٠٩٦ صفًا و٦٤ عمودًا. اذكر الأعمدة التي تحتاجها.",
        ),
        LinkFault::WebPage => (
            "The address gave a web page, not a table. It may need a sign-in header.",
            "أعاد العنوان صفحة ويب وليس جدولًا. قد يحتاج إلى ترويسة دخول.",
        ),
        LinkFault::Format => (
            "The answer is not a table in this format.",
            "الرد ليس جدولًا بهذا التنسيق.",
        ),
        LinkFault::Records => (
            "No rows were found. Check the record path.",
            "لم نعثر على صفوف. تحقّق من مسار السجلات.",
        ),
        LinkFault::KeyColumn => (
            "The table has no such key column.",
            "لا يحتوي الجدول عمود المفتاح هذا.",
        ),
        LinkFault::Schema => (
            "A column that this diagram uses is missing from the table.",
            "ينقص الجدول عمود يستخدمه هذا المخطط.",
        ),
        LinkFault::Locked => (
            "This diagram is locked. Unlock it first.",
            "هذا المخطط مقفل. افتح قفله أولًا.",
        ),
        LinkFault::Diagram => (
            "The rows do not fit in this diagram.",
            "لا تتسع الصفوف في هذا المخطط.",
        ),
    };
    if rtl { ar } else { en }.to_owned()
}

/// What the fields of the window ask for.
fn asked(ui: &EditorWindow) -> Result<(RemoteTable, Option<SignIn>), LinkFault> {
    let fields = ui.global::<DataLinks>();
    let format = usize::try_from(fields.get_format()).unwrap_or_default();
    let columns = fields.get_columns();
    let table = RemoteTable {
        address: check_address(&fields.get_address())?,
        format: TableFormat::ALL.get(format).copied().unwrap_or_default(),
        records: fields.get_records().trim().to_owned(),
        columns: columns
            .split([',', '،', ';', '\n'])
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .collect(),
    };
    Ok((table, SignIn::parse(&fields.get_sign_in())?))
}

/// Forget the fields of the window, with the sign-in, for another diagram.
pub(super) fn forget(ui: &EditorWindow) {
    let fields = ui.global::<DataLinks>();
    for clear in [
        DataLinks::set_address,
        DataLinks::set_sign_in,
        DataLinks::set_key_column,
        DataLinks::set_records,
        DataLinks::set_columns,
    ] {
        clear(&fields, Default::default());
    }
    fields.set_shape_key("label".into());
    fields.set_format(0);
    fields.set_every(0);
    fields.set_linked(false);
    clear_results(ui);
}

fn clear_results(ui: &EditorWindow) {
    let fields = ui.global::<DataLinks>();
    fields.set_added(0);
    fields.set_updated(0);
    fields.set_unmatched(0);
    fields.set_titles(Default::default());
    fields.set_rows(Default::default());
}

impl Editor {
    /// The page on the screen. A drawing that is only viewed has none that can be
    /// linked: its pages are not those of the session.
    fn page_id(&self) -> Option<u64> {
        if self.view.is_some() {
            return None;
        }
        self.session.pages().get(self.page).map(DiagramPage::id)
    }

    /// Where a page is now. Pages can be moved while a table is read.
    fn find_page(&self, id: u64) -> Option<usize> {
        if self.view.is_some() {
            return None;
        }
        self.session.pages().iter().position(|page| page.id() == id)
    }

    fn page_link(&mut self, id: u64) -> &mut PageLink {
        self.data_link.pages.entry(id).or_default()
    }

    /// Whether undo or another source took the link away from the page `at` this
    /// place that `link` was made for.
    fn is_lost(&self, at: usize, link: &PageLink) -> bool {
        let Some(table) = &link.table else {
            return false;
        };
        let now = self.session.live_source_id(at);
        let another = now.zip(link.source).is_some_and(|(now, then)| now != then);
        another || !self.session.is_linked_to(at, table)
    }

    /// Forget the links of pages that are gone, and those that undo or another
    /// source took away, with their sign-ins and times. The window follows the
    /// page that is shown.
    pub(super) fn reconcile_links(&mut self, ui: &EditorWindow) {
        if self.data_link.pages.is_empty() {
            return;
        }
        let Some(current) = self.page_id() else {
            return;
        };
        let mut stale = false;
        let ids: Vec<u64> = self.data_link.pages.keys().copied().collect();
        for id in ids {
            let Some(at) = self.find_page(id) else {
                self.data_link.pages.remove(&id);
                continue;
            };
            let live = self.session.has_live_link(at);
            let link = &self.data_link.pages[&id];
            let lost = self.is_lost(at, link);
            // What is read for the lost link is of no use any more.
            let work = link.work.as_ref();
            let reading = work.is_some_and(|w| !lost || link.table.as_ref() != Some(&w.table));
            let told = match (link.told, live) {
                _ if reading => link.told,
                (_, true) if lost => Told::Saved,
                (_, false) if lost => Told::Unlinked,
                (Told::Nothing | Told::File | Told::Unlinked, true) if link.table.is_none() => {
                    Told::Saved
                }
                (Told::Saved, false) => Told::Nothing,
                _ => continue,
            };
            if reading && !lost {
                continue;
            }
            let link = self.page_link(id);
            let work = link.work.take().filter(|_| reading);
            *link = PageLink {
                told,
                work,
                ..PageLink::default()
            };
            stale |= self.data_link.shown == Some(id);
        }
        let shown = self.data_link.shown;
        if ui.get_links_open() {
            if stale || shown.is_some_and(|id| id != current) {
                self.data_link.shown = None;
                self.load_link(ui);
            }
        } else if stale {
            self.data_link.shown = None;
            forget(ui);
        }
    }

    /// How rows go to shapes: as the page says, with the keys of the window.
    fn link_config(&self, ui: &EditorWindow) -> SheetLinkConfig {
        let fields = ui.global::<DataLinks>();
        let mut config = self.session.sheet_config(self.page);
        config.sheet_key = fields.get_key_column().trim().to_owned();
        config.shape_key = match fields.get_shape_key().trim() {
            "" => "label".to_owned(),
            key => key.to_owned(),
        };
        config
    }

    /// Fill the window with the link of this page.
    fn load_link(&mut self, ui: &EditorWindow) {
        let Some(id) = self.page_id() else { return };
        if self.data_link.shown != Some(id) {
            forget(ui);
            let live = self.session.has_live_link(self.page);
            let saved = match self.session.data_source(self.page) {
                Some(DataSource::Remote(table)) => Some(table),
                _ => None,
            };
            let kept = self.session.sheet_config(self.page);
            let link = self.page_link(id);
            if link.table.is_none() && link.work.is_none() {
                link.told = if live { Told::Saved } else { Told::Nothing };
            }
            // What is being read now says more than what was read before.
            let (table, sign_in, config) = match &link.work {
                Some(work) => (Some(&work.table), &work.sign_in, &work.config),
                None => (link.table.as_ref().or(saved.as_ref()), &link.sign_in, &kept),
            };
            let fields = ui.global::<DataLinks>();
            if !config.shape_key.is_empty() {
                fields.set_shape_key(config.shape_key.as_str().into());
            }
            fields.set_key_column(config.sheet_key.as_str().into());
            if let Some(table) = table {
                let format = TableFormat::ALL.iter().position(|f| *f == table.format);
                fields.set_format(format.unwrap_or_default() as i32);
                fields.set_address(table.address.as_str().into());
                fields.set_records(table.records.as_str().into());
                fields.set_columns(table.columns.join(", ").into());
            }
            let sign_in = sign_in.as_ref().map(SignIn::header);
            fields.set_sign_in(sign_in.unwrap_or_default().into());
            let every = EVERY.iter().position(|m| m * 60 == link.every_secs);
            fields.set_every(every.unwrap_or_default() as i32);
            self.data_link.shown = Some(id);
            let link = self.data_link.pages.get(&id);
            if let Some((table, report, config)) = link.and_then(|link| link.last.as_ref()) {
                self.preview_link(ui, self.page, table, config, report);
            }
        }
        self.tell_link(ui);
    }

    /// Say how the link is, in the language that the window has now.
    pub(super) fn tell_link(&self, ui: &EditorWindow) {
        let Some(id) = self.page_id() else { return };
        if self.data_link.shown != Some(id) {
            return;
        }
        let told = self.data_link.pages.get(&id).map(|link| link.told);
        let told = told.unwrap_or_default();
        let fields = ui.global::<DataLinks>();
        let rtl = ui.get_rtl();
        let table = asked(ui).ok().map(|(table, _)| table);
        let linked = match &table {
            Some(table) => self.session.is_linked_to(self.page, table),
            None => self.session.has_live_link(self.page),
        };
        fields.set_linked(linked);
        fields.set_state(match told {
            Told::Nothing | Told::Saved | Told::Unlinked => 0,
            Told::Reading => 1,
            Told::Read(_) | Told::File => 2,
            Told::Failed(_) => 3,
        });
        let status = match (told, rtl) {
            (Told::Nothing, false) => "Not linked".into(),
            (Told::Nothing, true) => "غير مرتبط".into(),
            (Told::Saved, false) => "Linked · not refreshed yet".into(),
            (Told::Saved, true) => "مرتبط · لم يُحدّث بعد".into(),
            (Told::Reading, false) => "Reading the table…".into(),
            (Told::Reading, true) => "جارٍ قراءة الجدول…".into(),
            (Told::Read(at), false) => format!("Synced · {}", at.format("%H:%M")),
            (Told::Read(at), true) => format!("متزامن · {}", at.format("%H:%M")),
            (Told::Failed(_), false) => "Refresh failed".into(),
            (Told::Failed(_), true) => "فشل التحديث".into(),
            (Told::File, false) => "From a file".into(),
            (Told::File, true) => "من ملف".into(),
            (Told::Unlinked, false) => "Unlinked".into(),
            (Told::Unlinked, true) => "فُكّ الربط".into(),
        };
        fields.set_status(status.into());
        let problem = match told {
            Told::Failed(fault) => {
                let text = fault_text(fault, rtl);
                match (linked, rtl) {
                    (false, _) => text,
                    (true, false) => format!("{text} The last good table stays on the diagram."),
                    (true, true) => format!("{text} يبقى آخر جدول سليم على المخطط."),
                }
            }
            _ => String::new(),
        };
        fields.set_problem(problem.into());
        let private = table.is_some_and(|table| !table.can_be_saved());
        fields.set_note(
            match (private, rtl) {
                (false, _) => "",
                (true, false) => {
                    "This address may contain a key, so it is kept for this session only and is not saved in the diagram."
                }
                (true, true) => {
                    "قد يحتوي هذا العنوان مفتاحًا، لذلك يُحفظ لهذه الجلسة فقط ولا يُكتب في المخطط."
                }
            }
            .into(),
        );
    }

    fn fail_link(&mut self, ui: &EditorWindow, fault: LinkFault) {
        let Some(id) = self.page_id() else { return };
        self.page_link(id).told = Told::Failed(fault);
        self.tell_link(ui);
    }

    /// Put `table` on the shapes, or only find out what that would do. The page
    /// is as it was when this fails.
    fn put_rows(
        &mut self,
        ui: &EditorWindow,
        put: Put<'_>,
        keep: bool,
    ) -> Result<LinkReport, LinkFault> {
        let rtl = self.diagram_sheet_rtl(ui);
        let mut candidate = self.session.clone();
        let report =
            candidate.link_table(put.page, put.source, put.table, put.before, put.config, rtl)?;
        if keep && report.changed {
            let last = std::mem::replace(&mut self.session, candidate);
            if self.sync(ui).is_err() {
                self.session = last;
                let _ = self.sync(ui);
                return Err(LinkFault::Diagram);
            }
        }
        Ok(report)
    }

    fn preview_link(
        &self,
        ui: &EditorWindow,
        page: usize,
        table: &SheetTable,
        config: &SheetLinkConfig,
        report: &LinkReport,
    ) {
        let fields = ui.global::<DataLinks>();
        let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        fields.set_added(count(report.diff.added));
        fields.set_updated(count(report.diff.updated));
        fields.set_unmatched(count(report.outcome.unmatched_rows));
        let matched = self.session.matched_rows(page, table, config);
        let key = table.key_column(config).unwrap_or_default();
        let order: Vec<usize> = std::iter::once(key)
            .chain((0..table.headers.len()).filter(|at| *at != key))
            .take(COLUMNS)
            .collect();
        let short = |text: &String| -> slint::SharedString {
            let line = text.lines().next().unwrap_or_default();
            line.chars().take(80).collect::<String>().into()
        };
        fields.set_titles(model(order.iter().map(|at| short(&table.headers[*at]))));
        let rows = table.rows.iter().take(ROWS).enumerate();
        fields.set_rows(model(rows.map(|(at, row)| LinkRow {
            cells: model(order.iter().map(|at| short(&row[*at]))),
            matched: matched.contains(&at),
        })));
    }

    /// Nothing is being drawn, moved or written, so the page may change.
    fn is_idle(&self, ui: &EditorWindow) -> bool {
        self.cursor.drag.is_none()
            && self.cursor.typing.is_none()
            && self.pending.is_empty()
            && self.carried.is_none()
            && !ui.get_confirm_close()
    }

    /// Use what a read for the page `id` brought.
    fn finish_link(
        &mut self,
        ui: &EditorWindow,
        id: u64,
        work: Work,
        answer: Result<Loaded, LinkFault>,
    ) {
        let Some(page) = self.find_page(id) else {
            self.data_link.pages.remove(&id);
            return;
        };
        let elapsed_ms = work.started.elapsed().as_millis() as u64;
        let repeated = work.then == Then::Again;
        let linked = self.session.is_linked_to(page, &work.table);
        // It is not looked at while its page changes.
        let mut link = self.data_link.pages.remove(&id).unwrap_or_default();
        let done = answer.and_then(|loaded| {
            if repeated && !linked {
                return Ok(None);
            }
            let keep = linked || work.then == Then::Link;
            let source = DataSource::Remote(work.table.clone());
            let last = link.last.as_ref();
            let before = last.filter(|_| linked && link.table.as_ref() == Some(&work.table));
            let table = &loaded.table;
            let put = Put {
                page,
                source: &source,
                table,
                before: before.map(|(table, ..)| table),
                config: &work.config,
            };
            let report = self.put_rows(ui, put, keep)?;
            if page == self.page && self.data_link.shown == Some(id) {
                self.preview_link(ui, page, table, &work.config, &report);
            }
            tracing::info!(
                format = work.table.format.code(),
                rows = table.rows.len(),
                columns = table.headers.len(),
                bytes = loaded.bytes,
                answers = loaded.answers,
                added = report.diff.added,
                updated = report.diff.updated,
                removed = report.diff.removed,
                unmatched = report.outcome.unmatched_rows,
                matched_shapes = report.outcome.matched_shapes,
                changed = keep && report.changed,
                linked = keep,
                repeated,
                elapsed_ms,
                "read a live table"
            );
            Ok(Some((keep, loaded.table, report)))
        });
        match done {
            Ok(None) => {
                link = PageLink {
                    told: Told::Unlinked,
                    ..PageLink::default()
                };
                if self.data_link.shown == Some(id) {
                    ui.global::<DataLinks>().set_every(0);
                }
            }
            Ok(Some((keep, last, report))) => {
                link.told = Told::Read(Local::now());
                if keep {
                    link.table = Some(work.table);
                    link.source = self.session.live_source_id(page);
                    link.sign_in = work.sign_in;
                    link.last = Some((last, report, work.config));
                    if link.next_due.is_none() {
                        link.plan();
                    }
                    if !repeated || report.changed {
                        ui.set_route_status(link_status(&report, ui.get_rtl()).into());
                    }
                }
            }
            Err(fault) => {
                let status = match fault {
                    LinkFault::Status(status) => status,
                    _ => 0,
                };
                tracing::warn!(
                    format = work.table.format.code(),
                    reason = fault.reason(),
                    status,
                    repeated,
                    elapsed_ms,
                    "could not read a live table"
                );
                link.told = Told::Failed(fault);
                if repeated {
                    ui.set_route_status(
                        if ui.get_rtl() {
                            "تعذّر تحديث البيانات المباشرة. يبقى آخر جدول سليم على المخطط."
                        } else {
                            "Could not refresh the live data. The last good table stays on the diagram."
                        }
                        .into(),
                    );
                }
            }
        }
        self.data_link.pages.insert(id, link);
        self.tell_link(ui);
    }

    fn unlink_table(&mut self, ui: &EditorWindow) {
        let Some(id) = self.page_id() else { return };
        let mut candidate = self.session.clone();
        match candidate.set_data_source(self.page, None) {
            Ok(changed) => {
                let link = self.data_link.pages.remove(&id);
                if changed {
                    let last = std::mem::replace(&mut self.session, candidate);
                    if self.sync(ui).is_err() {
                        self.session = last;
                        let _ = self.sync(ui);
                        self.data_link.pages.extend(link.map(|link| (id, link)));
                        self.fail_link(ui, LinkFault::Diagram);
                        return;
                    }
                }
                self.drop_link(ui, Told::Unlinked);
                clear_results(ui);
                self.tell_link(ui);
                tracing::info!(changed, "unlinked a live table");
            }
            Err(_) => self.fail_link(ui, LinkFault::Locked),
        }
    }

    /// Stop refreshing this page, and forget its last table and its sign-in.
    fn drop_link(&mut self, ui: &EditorWindow, told: Told) {
        let Some(id) = self.page_id() else { return };
        *self.page_link(id) = PageLink {
            told,
            ..PageLink::default()
        };
        self.data_link.shown = Some(id);
        let fields = ui.global::<DataLinks>();
        fields.set_every(0);
        fields.set_address(Default::default());
        fields.set_sign_in(Default::default());
    }

    /// Use a sheet file in the place of the link.
    fn replace_with_file(&mut self, ui: &EditorWindow, path: &Path) -> Result<(), LinkFault> {
        let id = self.page_id().ok_or(LinkFault::Diagram)?;
        let started = Instant::now();
        let bytes = sheet_ui::read_sheet_bytes(path)
            .map_err(|_| LinkFault::Format)?
            .0;
        let format = match output_extension(path).as_str() {
            "xlsx" => TableFormat::Xlsx,
            "tsv" => TableFormat::Tsv,
            "json" => TableFormat::Json,
            _ => TableFormat::Csv,
        };
        let source = DataSource::File { format };
        let table = source.read(&bytes)?;
        let config = self.link_config(ui);
        let put = Put {
            page: self.page,
            source: &source,
            table: &table,
            before: None,
            config: &config,
        };
        let link = self.data_link.pages.remove(&id);
        let report = match self.put_rows(ui, put, true) {
            Ok(report) => report,
            Err(fault) => {
                self.data_link.pages.extend(link.map(|link| (id, link)));
                return Err(fault);
            }
        };
        self.drop_link(ui, Told::File);
        self.preview_link(ui, self.page, &table, &config, &report);
        ui.set_route_status(link_status(&report, ui.get_rtl()).into());
        tracing::info!(
            format = format.code(),
            rows = table.rows.len(),
            columns = table.headers.len(),
            bytes = bytes.len(),
            unmatched = report.outcome.unmatched_rows,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "replaced a live table with a file"
        );
        Ok(())
    }
}

fn link_status(report: &LinkReport, rtl: bool) -> String {
    let (diff, outcome) = (report.diff, report.outcome);
    if rtl {
        format!(
            "بيانات مباشرة: {} مضافة، {} محدّثة، {} غير متطابقة",
            diff.added, diff.updated, outcome.unmatched_rows
        )
    } else {
        format!(
            "Live data: {} added, {} updated, {} unmatched",
            diff.added, diff.updated, outcome.unmatched_rows
        )
    }
}

type Shared = Rc<RefCell<Editor>>;

/// Read the table of the page `id` on a thread of its own, and use it when the
/// page is at rest.
fn start(
    ui: &EditorWindow,
    state: &Shared,
    frozen: &Arc<AtomicBool>,
    id: u64,
    table: RemoteTable,
    sign_in: Option<SignIn>,
    then: Then,
) {
    let mut s = state.borrow_mut();
    let config = match (then, s.find_page(id)) {
        (_, None) => return,
        (Then::Again, Some(at)) => s.session.sheet_config(at),
        _ => s.link_config(ui),
    };
    let (send, answer) = channel();
    let fetch = fetcher(Duration::from_secs(30));
    let asked = (table.clone(), sign_in.clone(), config.sheet_key.clone());
    let worker = std::thread::Builder::new()
        .name("live-table".into())
        .spawn(move || {
            let (table, sign_in, key) = asked;
            let _ = send.send(load_table(&table, &key, sign_in.as_ref(), &*fetch));
        });
    let link = s.page_link(id);
    if worker.is_err() {
        link.told = Told::Failed(LinkFault::Network);
        s.tell_link(ui);
        return;
    }
    link.work = Some(Work {
        answer,
        ready: None,
        table,
        sign_in,
        config,
        started: Instant::now(),
        then,
    });
    link.told = Told::Reading;
    s.tell_link(ui);
    let weak = ui.as_weak();
    let (editor, frozen) = (Rc::downgrade(state), frozen.clone());
    s.data_link.poll.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(50),
        move || {
            if let (Some(w), Some(editor)) = (weak.upgrade(), editor.upgrade())
                && take_answers(&w, &editor, &frozen)
            {
                schedule(&w, &editor, &frozen);
            }
        },
    );
}

/// Use the answers that came. Whether there were some.
fn take_answers(ui: &EditorWindow, state: &Shared, frozen: &Arc<AtomicBool>) -> bool {
    let Ok(mut s) = state.try_borrow_mut() else {
        return false;
    };
    let mut ready = vec![];
    for (id, link) in &mut s.data_link.pages {
        let Some(work) = &mut link.work else { continue };
        if work.ready.is_none() {
            work.ready = match work.answer.try_recv() {
                Ok(answer) => Some(answer),
                Err(TryRecvError::Empty) => None,
                // The thread ended without an answer.
                Err(TryRecvError::Disconnected) => Some(Err(LinkFault::Format)),
            };
        }
        if work.ready.is_some() {
            ready.push(*id);
        }
    }
    if !ready.is_empty() && (!s.is_idle(ui) || is_frozen(frozen, ui)) {
        return false;
    }
    let some = !ready.is_empty();
    for id in ready {
        let link = s.data_link.pages.get_mut(&id);
        if let Some(mut work) = link.and_then(|link| link.work.take())
            && let Some(answer) = work.ready.take()
        {
            s.finish_link(ui, id, work, answer);
        }
    }
    if s.data_link.pages.values().all(|link| link.work.is_none()) {
        s.data_link.poll.stop();
    }
    some
}

/// Refresh this page every few minutes from now on, or stop doing that.
fn repeat(ui: &EditorWindow, state: &Shared, frozen: &Arc<AtomicBool>) {
    let every = usize::try_from(ui.global::<DataLinks>().get_every()).unwrap_or_default();
    {
        let mut s = state.borrow_mut();
        let Some(id) = s.page_id() else { return };
        let link = s.page_link(id);
        link.every_secs = EVERY.get(every).copied().unwrap_or_default() * 60;
        link.plan();
    }
    schedule(ui, state, frozen);
}

/// Wake up when the next page is due. Pages that cannot be read just then, as
/// while something is drawn, are tried again a second later.
fn schedule(ui: &EditorWindow, state: &Shared, frozen: &Arc<AtomicBool>) {
    let Ok(s) = state.try_borrow() else { return };
    let links = s.data_link.pages.values();
    let Some(due) = links.filter_map(|link| link.next_due).min() else {
        s.data_link.again.stop();
        return;
    };
    let weak = ui.as_weak();
    let (editor, frozen) = (Rc::downgrade(state), frozen.clone());
    s.data_link.again.start(
        slint::TimerMode::Repeated,
        (due - now()).max(Duration::from_secs(1)),
        move || {
            if let (Some(w), Some(editor)) = (weak.upgrade(), editor.upgrade()) {
                read_due(&w, &editor, &frozen);
                schedule(&w, &editor, &frozen);
            }
        },
    );
}

/// Read the pages whose time has come.
fn read_due(ui: &EditorWindow, state: &Shared, frozen: &Arc<AtomicBool>) {
    if is_frozen(frozen, ui) {
        return;
    }
    let mut due = vec![];
    {
        let Ok(mut s) = state.try_borrow_mut() else {
            return;
        };
        s.reconcile_links(ui);
        let now = now();
        let links = &mut s.data_link.pages;
        let busy = links.values().filter(|link| link.work.is_some()).count();
        let ready = links.iter_mut().filter(|(_, link)| link.is_due(now));
        for (id, link) in ready.take(MAX_REPEATS.saturating_sub(busy)) {
            link.plan();
            if let Some(table) = link.table.clone() {
                due.push((*id, table, link.sign_in.clone()));
            }
        }
    }
    for (id, table, sign_in) in due {
        start(ui, state, frozen, id, table, sign_in, Then::Again);
    }
}

fn ask(ui: &EditorWindow, state: &Shared, frozen: &Arc<AtomicBool>, then: Then) {
    let id = {
        let mut s = state.borrow_mut();
        let Some(id) = s.page_id() else { return };
        if s.page_link(id).work.is_some() {
            return;
        }
        if s.flush().and_then(|()| s.sync(ui)).is_err() {
            ui.set_error(page_error(ui.get_rtl()).into());
            return;
        }
        id
    };
    match asked(ui) {
        Ok((table, sign_in)) => start(ui, state, frozen, id, table, sign_in, then),
        Err(fault) => {
            tracing::warn!(reason = fault.reason(), "refused a live table");
            state.borrow_mut().fail_link(ui, fault);
        }
    }
}

pub(super) fn wire(ui: &EditorWindow, state: &Shared, installing: &Arc<AtomicBool>) {
    forget(ui);
    let fields = ui.global::<DataLinks>();
    let on = |act: fn(&EditorWindow, &Shared, &Arc<AtomicBool>)| {
        let weak = ui.as_weak();
        let (state, frozen) = (state.clone(), installing.clone());
        move || {
            if let Some(w) = weak.upgrade()
                && !is_frozen(&frozen, &w)
            {
                act(&w, &state, &frozen);
            }
        }
    };
    fields.on_load(on(|ui, state, _| state.borrow_mut().load_link(ui)));
    fields.on_refresh(on(|ui, state, frozen| ask(ui, state, frozen, Then::Show)));
    fields.on_link(on(|ui, state, frozen| ask(ui, state, frozen, Then::Link)));
    fields.on_unlink(on(|ui, state, _| state.borrow_mut().unlink_table(ui)));
    let again = on(repeat);
    fields.on_repeat(move |_| again());
    let weak = ui.as_weak();
    let (state, frozen) = (state.clone(), installing.clone());
    fields.on_replace(move |given| {
        let Some(w) = weak.upgrade() else {
            return false;
        };
        if is_frozen(&frozen, &w) || w.get_picking() {
            return false;
        }
        let path = if given.trim().is_empty() {
            let current = state.borrow().current_file.clone();
            w.set_picking(true);
            let picked = sheet_ui::pick_sheet_file(&w, current.as_deref(), true);
            w.set_picking(false);
            picked
        } else {
            Some(PathBuf::from(given.trim()))
        };
        let Some(path) = path else { return false };
        if w.get_confirm_close() || is_frozen(&frozen, &w) {
            return false;
        }
        let mut s = state.borrow_mut();
        let done = match s.flush() {
            Ok(()) => s.replace_with_file(&w, &path),
            Err(_) => Err(LinkFault::Diagram),
        };
        match done {
            Ok(()) => s.tell_link(&w),
            Err(fault) => {
                tracing::warn!(reason = fault.reason(), "could not replace a live table");
                s.fail_link(&w, fault);
            }
        }
        done.is_ok()
    });
}
