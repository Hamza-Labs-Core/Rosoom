// SPDX-License-Identifier: MPL-2.0
//! The live data link of the diagram: reading a table from its address, putting
//! it on the shapes, and doing that again while the diagram is open. The log gets
//! counts, sizes, times and fixed words only.
use super::*;
use chrono::{DateTime, Local};
use rosoom_core::edit::{
    DataSource, Fetch, LinkFault, LinkReport, Loaded, RemoteTable, SheetLinkConfig, SheetTable,
    SignIn, TableFormat, check_address, load_table,
};
use std::{
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::{Duration, Instant},
};

/// The choices of the window, in minutes.
const EVERY: [u64; 5] = [0, 1, 5, 15, 60];
/// What fits in the preview.
const COLUMNS: usize = 5;
const ROWS: usize = 6;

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

/// A page by its place and name, which tell whether it is still there.
type PageAt = (usize, String);

/// Rows and where they go.
struct Put<'a> {
    page: usize,
    source: &'a DataSource,
    table: &'a SheetTable,
    before: Option<&'a SheetTable>,
    config: &'a SheetLinkConfig,
}

struct Link {
    page: PageAt,
    table: RemoteTable,
    sign_in: Option<SignIn>,
    /// The last good read.
    last: SheetTable,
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
    page: PageAt,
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

/// The link of one open diagram. It goes away with the diagram, and its timers
/// and the sign-in with it.
#[derive(Default)]
pub(super) struct DataLink {
    link: Option<Link>,
    work: Option<Work>,
    told: Told,
    /// The page that the fields of the window are about.
    shown: Option<PageAt>,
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
    fn page_at(&self) -> PageAt {
        (self.page, self.active().name.clone())
    }

    /// Where a page is now. Pages can be moved while a table is read.
    fn find_page(&self, (at, name): &PageAt) -> Option<usize> {
        let pages = self.session.pages();
        if pages.get(*at).is_some_and(|page| page.name == *name) {
            return Some(*at);
        }
        pages.iter().position(|page| page.name == *name)
    }

    /// Whether `page` has the link to `table`. Undo can take it away.
    fn is_linked(&self, page: usize, table: &RemoteTable) -> bool {
        let kept = self.data_link.link.as_ref();
        self.session.has_live_link(page)
            && match self.session.data_source(page) {
                Some(DataSource::Remote(saved)) => saved == *table,
                _ => kept.is_some_and(|link| {
                    link.table == *table && self.find_page(&link.page) == Some(page)
                }),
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
        let page = self.page_at();
        let fields = ui.global::<DataLinks>();
        if self.data_link.shown.as_ref() != Some(&page) {
            let every = fields.get_every();
            forget(ui);
            let config = self.session.sheet_config(self.page);
            if !config.shape_key.is_empty() {
                fields.set_shape_key(config.shape_key.into());
            }
            fields.set_key_column(config.sheet_key.into());
            self.data_link.told = Told::Nothing;
            let live = self.data_link.link.as_ref().filter(|l| l.page == page);
            let table = match self.session.data_source(self.page) {
                Some(DataSource::Remote(table)) => Some(table),
                _ => live.map(|link| link.table.clone()),
            };
            if let Some(table) = table {
                let format = TableFormat::ALL.iter().position(|f| *f == table.format);
                fields.set_format(format.unwrap_or_default() as i32);
                fields.set_address(table.address.into());
                fields.set_records(table.records.into());
                fields.set_columns(table.columns.join(", ").into());
                self.data_link.told = Told::Saved;
            }
            if let Some(link) = live {
                fields.set_every(every);
                let sign_in = link.sign_in.as_ref().map(SignIn::header);
                fields.set_sign_in(sign_in.unwrap_or_default().into());
            }
            self.data_link.shown = Some(page);
        }
        self.tell_link(ui);
    }

    /// Say how the link is, in the language that the window has now.
    pub(super) fn tell_link(&self, ui: &EditorWindow) {
        let fields = ui.global::<DataLinks>();
        let rtl = ui.get_rtl();
        let table = asked(ui).ok().map(|(table, _)| table);
        let linked = match &table {
            Some(table) => self.is_linked(self.page, table),
            None => self.session.has_live_link(self.page),
        };
        fields.set_linked(linked);
        fields.set_state(match self.data_link.told {
            Told::Nothing | Told::Saved | Told::Unlinked => 0,
            Told::Reading => 1,
            Told::Read(_) | Told::File => 2,
            Told::Failed(_) => 3,
        });
        let status = match (self.data_link.told, rtl) {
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
        let problem = match self.data_link.told {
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
        self.data_link.told = Told::Failed(fault);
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

    /// Use what a read brought.
    fn finish_link(&mut self, ui: &EditorWindow, work: Work, answer: Result<Loaded, LinkFault>) {
        let elapsed_ms = work.started.elapsed().as_millis() as u64;
        let repeated = work.then == Then::Again;
        let done = answer.and_then(|loaded| {
            // The page was deleted meanwhile.
            let page = self.find_page(&work.page).ok_or(LinkFault::Diagram)?;
            let linked = self.is_linked(page, &work.table);
            if repeated && !linked {
                return Ok(None);
            }
            let keep = linked || work.then == Then::Link;
            let source = DataSource::Remote(work.table.clone());
            let link = self.data_link.link.take();
            let before = link
                .as_ref()
                .filter(|link| linked && link.table == work.table)
                .map(|link| &link.last);
            let table = &loaded.table;
            let put = Put {
                page,
                source: &source,
                table,
                before,
                config: &work.config,
            };
            let report = self.put_rows(ui, put, keep);
            self.data_link.link = link;
            let report = report?;
            if page == self.page {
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
                self.data_link.again.stop();
                ui.global::<DataLinks>().set_every(0);
                self.data_link.told = Told::Unlinked;
            }
            Ok(Some((keep, last, report))) => {
                self.data_link.told = Told::Read(Local::now());
                if keep {
                    self.data_link.link = Some(Link {
                        page: work.page,
                        table: work.table,
                        sign_in: work.sign_in,
                        last,
                    });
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
                self.data_link.told = Told::Failed(fault);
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
        self.tell_link(ui);
    }

    fn unlink_table(&mut self, ui: &EditorWindow) {
        let mut candidate = self.session.clone();
        match candidate.set_data_source(self.page, None) {
            Ok(changed) => {
                if changed {
                    let last = std::mem::replace(&mut self.session, candidate);
                    if self.sync(ui).is_err() {
                        self.session = last;
                        let _ = self.sync(ui);
                        self.fail_link(ui, LinkFault::Diagram);
                        return;
                    }
                }
                self.drop_link(ui);
                let fields = ui.global::<DataLinks>();
                fields.set_address(Default::default());
                fields.set_sign_in(Default::default());
                clear_results(ui);
                self.data_link.told = Told::Unlinked;
                self.tell_link(ui);
                tracing::info!(changed, "unlinked a live table");
            }
            Err(_) => self.fail_link(ui, LinkFault::Locked),
        }
    }

    /// Stop refreshing, and forget the last table and the sign-in.
    fn drop_link(&mut self, ui: &EditorWindow) {
        self.data_link.link = None;
        self.data_link.work = None;
        self.data_link.again.stop();
        self.data_link.poll.stop();
        ui.global::<DataLinks>().set_every(0);
    }

    /// Use a sheet file in the place of the link.
    fn replace_with_file(&mut self, ui: &EditorWindow, path: &Path) -> Result<(), LinkFault> {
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
        let report = self.put_rows(ui, put, true)?;
        self.drop_link(ui);
        let fields = ui.global::<DataLinks>();
        fields.set_address(Default::default());
        fields.set_sign_in(Default::default());
        self.preview_link(ui, self.page, &table, &config, &report);
        self.data_link.told = Told::File;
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

/// Read the table on a thread of its own, and use it when the page is at rest.
fn start(
    ui: &EditorWindow,
    state: &Shared,
    frozen: &Arc<AtomicBool>,
    table: RemoteTable,
    sign_in: Option<SignIn>,
    then: Then,
) {
    let mut s = state.borrow_mut();
    let (page, config) = match (&s.data_link.link, then) {
        (Some(link), Then::Again) => match s.find_page(&link.page) {
            Some(at) => (link.page.clone(), s.session.sheet_config(at)),
            None => return,
        },
        _ => (s.page_at(), s.link_config(ui)),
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
    if worker.is_err() {
        s.fail_link(ui, LinkFault::Network);
        return;
    }
    s.data_link.work = Some(Work {
        answer,
        page,
        table,
        sign_in,
        config,
        started: Instant::now(),
        then,
    });
    s.data_link.told = Told::Reading;
    s.tell_link(ui);
    let weak = ui.as_weak();
    let (editor, frozen) = (Rc::downgrade(state), frozen.clone());
    let mut ready = None;
    s.data_link.poll.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(50),
        move || {
            let (Some(w), Some(editor)) = (weak.upgrade(), editor.upgrade()) else {
                return;
            };
            let Ok(mut s) = editor.try_borrow_mut() else {
                return;
            };
            if ready.is_none() {
                let Some(work) = &s.data_link.work else {
                    s.data_link.poll.stop();
                    return;
                };
                ready = match work.answer.try_recv() {
                    Ok(answer) => Some(answer),
                    Err(TryRecvError::Empty) => return,
                    // The thread ended without an answer.
                    Err(TryRecvError::Disconnected) => Some(Err(LinkFault::Format)),
                };
            }
            if !s.is_idle(&w) || is_frozen(&frozen, &w) {
                return;
            }
            s.data_link.poll.stop();
            if let (Some(work), Some(answer)) = (s.data_link.work.take(), ready.take()) {
                s.finish_link(&w, work, answer);
            }
        },
    );
}

/// Refresh every few minutes from now on, or stop doing that.
fn repeat(ui: &EditorWindow, state: &Shared, frozen: &Arc<AtomicBool>) {
    let every = usize::try_from(ui.global::<DataLinks>().get_every()).unwrap_or_default();
    let minutes = EVERY.get(every).copied().unwrap_or_default();
    let s = state.borrow();
    if minutes == 0 {
        s.data_link.again.stop();
        return;
    }
    let weak = ui.as_weak();
    let (editor, frozen) = (Rc::downgrade(state), frozen.clone());
    s.data_link.again.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(minutes * 60),
        move || {
            let (Some(w), Some(editor)) = (weak.upgrade(), editor.upgrade()) else {
                return;
            };
            if is_frozen(&frozen, &w) {
                return;
            }
            let next = {
                let Ok(s) = editor.try_borrow() else { return };
                let busy = s.data_link.work.is_some();
                let link = s.data_link.link.as_ref().filter(|_| !busy);
                link.map(|link| (link.table.clone(), link.sign_in.clone()))
            };
            // Without a link there is nothing to repeat yet.
            if let Some((table, sign_in)) = next {
                start(&w, &editor, &frozen, table, sign_in, Then::Again);
            }
        },
    );
}

fn ask(ui: &EditorWindow, state: &Shared, frozen: &Arc<AtomicBool>, then: Then) {
    {
        let mut s = state.borrow_mut();
        if s.data_link.work.is_some() {
            return;
        }
        if s.flush().and_then(|()| s.sync(ui)).is_err() {
            ui.set_error(page_error(ui.get_rtl()).into());
            return;
        }
    }
    match asked(ui) {
        Ok((table, sign_in)) => start(ui, state, frozen, table, sign_in, then),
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
            let picked = sheet_ui::pick_sheet_file(&w, current.as_deref());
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
