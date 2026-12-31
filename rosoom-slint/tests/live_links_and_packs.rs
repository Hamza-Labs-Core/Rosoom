// SPDX-License-Identifier: MPL-2.0
//! The window of live data links (R-P1.3) and stencil packs (R-P2.9) in English
//! and Arabic, with answers from a list in the place of the web.
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use rosoom_core::{
    edit::{DiagramSession, Fetch, LinkFault, Reply},
    packs::{PackEntry, PackManifest, PackPlace},
};
use rosoom_slint::{
    Command, DataLinks, EditorWindow, StencilPacks, editor, fetch_tables_with,
    keep_stencil_packs_in, log_file::FileLog,
};
use slint::{ComponentHandle, LogicalSize, Model};
use std::{
    collections::HashMap,
    fs,
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

include!("support/speak.rs");

#[path = "../../rosoom-core/tests/support/stencil.rs"]
mod support;
use support::many;

const TABLE: &str = "https://data.example/hosts.csv";
const RACKS: &str = "https://data.example/racks.csv";
const SECRET: &str = "canary-token-7f3a";

/// A web server that is only a list, with the addresses that were asked for and
/// whether that was with the sign-in.
#[derive(Default)]
struct Pages {
    answers: Mutex<HashMap<String, Reply>>,
    asked: Mutex<Vec<(String, bool)>>,
    /// While a test holds this, answers do not come.
    gate: Mutex<()>,
}

impl Pages {
    fn put(&self, address: &str, status: u16, body: impl Into<Vec<u8>>) {
        let reply = Reply {
            status,
            body: body.into(),
            ..Reply::default()
        };
        self.answers
            .lock()
            .unwrap()
            .insert(address.to_owned(), reply);
    }

    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    /// How often this address was asked for.
    fn asked_for(&self, address: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|(known, _)| known == address).count()
    }
}

impl Fetch for Pages {
    fn get(
        &self,
        address: &str,
        headers: &[(&str, &str)],
        most: usize,
    ) -> Result<Reply, LinkFault> {
        let signed = headers.iter().any(|(_, value)| value.contains(SECRET));
        self.asked
            .lock()
            .unwrap()
            .push((address.to_owned(), signed));
        drop(self.gate.lock().unwrap());
        let answers = self.answers.lock().unwrap();
        let reply = answers.get(address).ok_or(LinkFault::Status(404))?;
        if reply.body.len() > most {
            return Err(LinkFault::TooLarge);
        }
        Ok(reply.clone())
    }
}

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

/// The language is one for all windows, so only one test has a window.
static ONE: Mutex<()> = Mutex::new(());

struct Desk {
    ui: EditorWindow,
    web: Arc<Pages>,
    folder: tempfile::TempDir,
    _one: MutexGuard<'static, ()>,
}

impl Desk {
    fn new(arabic: bool) -> Self {
        thread_local!(static BACKEND: () = i_slint_backend_testing::init_no_event_loop());
        BACKEND.with(|()| ());
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        speak(arabic);
        let folder = tempfile::tempdir().unwrap();
        let web = Arc::new(Pages::default());
        fetch_tables_with(web.clone());
        keep_stencil_packs_in(Some(folder.path().join("packs")));
        let file = folder.path().join("hosts.drawio");
        fs::write(&file, diagram()).unwrap();
        let ui = editor(Some(&file)).unwrap();
        if ui.get_rtl() != arabic {
            ui.invoke_toggle_language();
        }
        ui.window().set_size(LogicalSize::new(1360., 1000.));
        ui.show().unwrap();
        wait(5);
        Self {
            ui,
            web,
            folder,
            _one: one,
        }
    }

    fn links(&self) -> DataLinks<'_> {
        self.ui.global::<DataLinks>()
    }

    fn packs(&self) -> StencilPacks<'_> {
        self.ui.global::<StencilPacks>()
    }

    /// Wait for a worker thread and for the timer that takes its answer.
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < end, "still waiting: {what}");
            std::thread::sleep(Duration::from_millis(5));
            wait(60);
        }
    }

    fn read(&self) {
        self.until("table", || self.links().get_state() != 1);
    }

    fn press(&self, label: &str) {
        wait(5);
        let button = ElementHandle::find_by_accessible_label(&self.ui, label)
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .unwrap_or_else(|| panic!("no button {label:?}"));
        assert_ne!(button.accessible_enabled(), Some(false), "{label} is off");
        button.invoke_accessible_default_action();
        wait(5);
    }

    fn has(&self, label: &str) -> bool {
        ElementHandle::find_by_accessible_label(&self.ui, label)
            .next()
            .is_some()
    }

    fn save(&self) -> String {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let at = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = self.folder.path().join(format!("saved-{at}.drawio"));
        self.ui
            .invoke_write_file(path.to_str().unwrap().into(), false);
        fs::read_to_string(path).unwrap()
    }

    fn value(&self, name: &str) -> Option<String> {
        self.value_on(0, name)
    }

    /// What the shape web-01 on this page holds.
    fn value_on(&self, page: usize, name: &str) -> Option<String> {
        let s = DiagramSession::from_drawio(self.save().as_bytes()).unwrap();
        let mut nodes = s.pages()[page].nodes.iter();
        let id = nodes.find(|n| n.label == "web-01")?.id;
        let entries = s.cell_data(page, id)?.entries;
        entries
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }

    /// Fill in the form and link the page.
    fn link(&self, button: &str) {
        self.web
            .put(TABLE, 200, "host,cpu\nweb-01,42\ndb-01,7\nnew-1,1\n");
        self.ui.invoke_open_links(0);
        self.links().set_address(TABLE.into());
        self.links().set_sign_in(SECRET.into());
        self.links().set_key_column("host".into());
        self.press(button);
        self.read();
    }
}

fn diagram() -> String {
    pages(&["Hosts"])
}

/// The same two shapes on each page.
fn pages(names: &[&str]) -> String {
    let shape = |id: &str, name: &str, x: u32| {
        format!(
            r#"<mxCell id="{id}" value="{name}" style="rounded=1;html=0;" vertex="1" parent="1"><mxGeometry x="{x}" y="160" width="140" height="60" as="geometry"/></mxCell>"#
        )
    };
    let shapes = shape("a", "web-01", 60) + &shape("b", "db-01", 340);
    let page = |name: &&str| {
        format!(
            r#"<diagram id="{name}" name="{name}"><mxGraphModel pageWidth="900" pageHeight="500"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{shapes}</root></mxGraphModel></diagram>"#
        )
    };
    let pages: String = names.iter().map(page).collect();
    format!("<mxfile>{pages}</mxfile>")
}

/// A diagram whose first page is linked and refreshed every minute.
fn two_pages() -> Desk {
    let desk = Desk::new(false);
    let file = desk.folder.path().join("two.drawio");
    fs::write(&file, pages(&["Hosts", "Racks"])).unwrap();
    desk.ui.invoke_open_file(file.to_str().unwrap().into());
    wait(5);
    assert_eq!(desk.ui.get_pages().row_count(), 2);
    desk.link("Add to canvas");
    desk.links().set_every(1);
    desk.links().invoke_repeat(1);
    desk
}

/// Time goes by, also for a thread that should not have been started.
fn minutes(count: u64) {
    for _ in 0..count {
        wait(60_100);
        std::thread::sleep(Duration::from_millis(20));
        wait(60);
    }
}

#[test]
fn a_table_is_shown_linked_refreshed_and_unlinked() {
    let desk = Desk::new(false);
    desk.ui.invoke_open_links(0);
    assert!(desk.ui.get_links_open());
    assert_eq!(desk.links().get_status(), "Not linked");
    desk.web
        .put(TABLE, 200, "host,cpu\nweb-01,42\ndb-01,7\nnew-1,1\n");
    desk.links().set_address(TABLE.into());
    desk.links().set_sign_in(SECRET.into());
    desk.links().set_key_column("host".into());

    // Refresh alone shows the rows and changes nothing.
    desk.press("Refresh now");
    desk.read();
    assert_eq!(desk.links().get_problem(), "");
    assert_eq!(desk.links().get_titles().row_count(), 2);
    let matched: Vec<bool> = desk.links().get_rows().iter().map(|r| r.matched).collect();
    assert_eq!(matched, [true, true, false]);
    assert_eq!(desk.links().get_unmatched(), 1);
    assert!(!desk.links().get_linked());
    assert_eq!(desk.value("cpu"), None);

    desk.press("Add to canvas");
    desk.read();
    assert!(desk.links().get_linked());
    assert!(desk.links().get_status().starts_with("Synced"));
    assert_eq!(desk.value("cpu").as_deref(), Some("42"));
    let all_signed = desk.web.asked.lock().unwrap().iter().all(|(_, s)| *s);
    assert!(all_signed);

    desk.web
        .put(TABLE, 200, "host,cpu\nweb-01,97\ndb-01,7\nnew-2,1\n");
    desk.press("Refresh now");
    desk.read();
    assert_eq!(desk.links().get_added(), 1);
    assert_eq!(desk.links().get_updated(), 1);
    assert_eq!(desk.value("cpu").as_deref(), Some("97"));

    // A bad answer keeps the last good table.
    desk.web.put(TABLE, 503, "");
    desk.press("Refresh now");
    desk.read();
    assert_eq!(desk.links().get_state(), 3);
    assert!(desk.links().get_problem().contains("503"));
    assert!(desk.links().get_problem().contains("last good table"));
    assert!(desk.links().get_linked());
    assert_eq!(desk.links().get_titles().row_count(), 2);
    assert_eq!(desk.value("cpu").as_deref(), Some("97"));

    // The file has the address but not the sign-in.
    let saved = desk.save();
    assert!(saved.contains("data.example") && !saved.contains(SECRET));

    desk.press("Unlink");
    assert!(!desk.links().get_linked());
    assert_eq!(desk.links().get_sign_in(), "");
    assert_eq!(desk.value("cpu").as_deref(), Some("97"));
    assert!(!desk.save().contains("data.example"));

    // Each refresh was one undo step.
    desk.ui.invoke_command(Command::Undo);
    assert!(desk.save().contains("data.example"));
    desk.ui.invoke_command(Command::Undo);
    assert_eq!(desk.value("cpu").as_deref(), Some("42"));
    desk.ui.invoke_command(Command::Redo);
    assert_eq!(desk.value("cpu").as_deref(), Some("97"));
}

#[test]
fn the_window_speaks_arabic_and_refuses_private_addresses() {
    let desk = Desk::new(true);
    desk.ui.invoke_open_links(0);
    assert_eq!(desk.links().get_status(), "غير مرتبط");
    for label in [
        "ترويسة تسجيل الدخول",
        "عمود المفتاح",
        "خاصية الشكل",
        "مسار السجلات",
        "الأعمدة",
    ] {
        assert!(desk.has(label), "{label}");
    }
    for address in ["http://data.example/a.csv", "https://169.254.169.254/"] {
        desk.links().set_address(address.into());
        desk.press("تحديث الآن");
        assert_eq!(desk.links().get_state(), 3, "{address}");
        assert!(desk.links().get_problem().contains("العنوان") || address.starts_with("http:"));
    }
    assert_eq!(desk.web.asked(), 0);
    desk.link("إضافة إلى اللوحة");
    assert!(desk.links().get_status().starts_with("متزامن"));
    assert_eq!(desk.value("cpu").as_deref(), Some("42"));
    // An address that may hold a key says so, and is not in the file.
    let private = format!("{TABLE}?sig=canary-sig");
    desk.web.put(&private, 200, "host,cpu\nweb-01,43\n");
    desk.links().set_address(private.into());
    desk.press("إضافة إلى اللوحة");
    desk.read();
    assert!(desk.links().get_note().contains("لهذه الجلسة فقط"));
    assert_eq!(desk.value("cpu").as_deref(), Some("43"));
    assert!(!desk.save().contains("canary"));
    desk.press("فك الربط");
    assert_eq!(desk.links().get_status(), "فُكّ الربط");
}

#[test]
fn a_link_is_refreshed_again_and_again_only_while_it_is_there() {
    let desk = Desk::new(false);
    desk.link("Add to canvas");
    let before = desk.web.asked();
    wait(10 * 60_000);
    assert_eq!(desk.web.asked(), before, "it is off until it is turned on");

    desk.links().set_every(1);
    desk.links().invoke_repeat(1);
    desk.web
        .put(TABLE, 200, "host,cpu\nweb-01,55\ndb-01,7\nnew-1,1\n");
    wait(61_000);
    desk.until("repeat", || desk.web.asked() > before);
    desk.read();
    assert_eq!(desk.value("cpu").as_deref(), Some("55"));

    // Another diagram: no more reads, and the sign-in is forgotten.
    let other = desk.folder.path().join("other.drawio");
    fs::write(&other, diagram()).unwrap();
    desk.ui.invoke_open_file(other.to_str().unwrap().into());
    wait(5);
    let before = desk.web.asked();
    wait(5 * 60_000);
    assert_eq!(desk.web.asked(), before);
    desk.ui.invoke_open_links(0);
    assert_eq!(desk.links().get_sign_in(), "");
    assert_eq!(desk.links().get_address(), "");
    assert_eq!(desk.links().get_every(), 0);
}

#[test]
fn a_file_can_take_the_place_of_a_link() {
    let desk = Desk::new(false);
    desk.link("Add to canvas");
    let sheet = desk.folder.path().join("hosts.csv");
    fs::write(&sheet, "host,cpu\nweb-01,11\n").unwrap();
    assert!(desk.links().invoke_replace(sheet.to_str().unwrap().into()));
    assert!(!desk.links().get_linked());
    assert_eq!(desk.links().get_status(), "From a file");
    assert_eq!(desk.value("cpu").as_deref(), Some("11"));
    let saved = desk.save();
    assert!(!saved.contains("data.example") && !saved.contains("hosts.csv"));
}

#[test]
fn each_page_has_its_own_link_sign_in_and_time() {
    let desk = two_pages();
    // The window is open and follows the page.
    desk.ui.invoke_switch_page(1);
    let links = desk.links();
    assert!(!links.get_linked());
    assert_eq!(links.get_status(), "Not linked");
    assert_eq!((&*links.get_address(), &*links.get_sign_in()), ("", ""));
    assert_eq!((links.get_every(), links.get_rows().row_count()), (0, 0));
    desk.web.put(RACKS, 200, "host,cpu,rack\nweb-01,1,R7\n");
    links.set_address(RACKS.into());
    links.set_key_column("host".into());
    desk.press("Add to canvas");
    desk.read();
    links.set_every(2);
    links.invoke_repeat(2);
    assert_eq!(links.get_titles().row_count(), 3);
    assert_eq!(desk.value_on(1, "rack").as_deref(), Some("R7"));
    assert_eq!(desk.value_on(0, "rack"), None);

    // Each page shows its own table again.
    desk.ui.invoke_switch_page(0);
    assert!(links.get_linked() && links.get_status().starts_with("Synced"));
    assert_eq!(links.get_address(), TABLE);
    assert!(links.get_sign_in().contains(SECRET));
    assert_eq!((links.get_every(), links.get_titles().row_count()), (1, 2));
    assert_eq!(links.get_rows().row_count(), 3);
    desk.ui.set_links_open(false);

    // Another name and another page on the screen change nothing.
    desk.ui.set_page_draft("Servers".into());
    desk.ui.invoke_command(Command::RenamePage);
    assert_eq!(desk.ui.get_pages().row_data(0).unwrap(), "Servers");
    desk.ui.invoke_command(Command::PageDown);
    assert_eq!(desk.ui.get_pages().row_data(1).unwrap(), "Servers");
    desk.ui.invoke_switch_page(0);
    assert_eq!(desk.ui.get_pages().row_data(0).unwrap(), "Racks");
    desk.web.put(TABLE, 200, "host,cpu\nweb-01,55\ndb-01,7\n");
    desk.web.put(RACKS, 200, "host,cpu,rack\nweb-01,2,R8\n");
    let racks = desk.web.asked_for(RACKS);
    wait(61_000);
    desk.until("first page", || {
        desk.value_on(1, "cpu").as_deref() == Some("55")
    });
    assert_eq!(desk.web.asked_for(RACKS), racks, "its time has not come");
    assert_eq!(desk.value_on(0, "cpu").as_deref(), Some("1"));
    minutes(5);
    desk.until("second page", || {
        desk.value_on(0, "rack").as_deref() == Some("R8")
    });
    assert_eq!(desk.value_on(0, "cpu").as_deref(), Some("2"));
    assert_eq!(desk.value_on(1, "cpu").as_deref(), Some("55"));
    assert!(desk.web.asked_for(RACKS) < desk.web.asked_for(TABLE));

    // The sign-in of one page went only to the address of that page.
    for (address, signed) in desk.web.asked.lock().unwrap().iter() {
        assert_eq!(*signed, address == TABLE, "{address}");
    }
    desk.ui.invoke_open_links(0);
    assert_eq!((&*links.get_address(), links.get_every()), (RACKS, 2));
    assert_eq!(links.get_sign_in(), "");
    desk.press("Unlink");
    desk.ui.invoke_switch_page(1);
    assert_eq!((&*links.get_address(), links.get_every()), (TABLE, 1));
    assert!(links.get_linked() && links.get_sign_in().contains(SECRET));
    let racks = desk.web.asked_for(RACKS);
    let hosts = desk.web.asked_for(TABLE);
    minutes(6);
    desk.until("only one", || desk.web.asked_for(TABLE) > hosts);
    assert_eq!(desk.web.asked_for(RACKS), racks);
}

#[test]
fn a_view_only_drawing_has_no_links_on_any_page() {
    let desk = two_pages();
    // The editor does not take a layer with a name as long as this.
    let first = r#"<mxCell id="1" parent="0"/>"#;
    let name = "long name ".repeat(30);
    let layers = format!(r#"{first}<mxCell id="long" value="{name}" parent="0"/>"#);
    let viewed = pages(&["Hosts", "Racks"]).replace(first, &layers);
    let file = desk.folder.path().join("viewed.drawio");
    fs::write(&file, viewed).unwrap();
    desk.ui.invoke_open_file(file.to_str().unwrap().into());
    wait(5);
    assert!(desk.ui.get_view_only());
    assert_eq!(desk.ui.get_pages().row_count(), 2);
    let asked = desk.web.asked();

    for page in [1, 0, 1] {
        desk.ui.invoke_switch_page(page);
        wait(5);
        assert_eq!(desk.ui.get_page(), page);
        desk.ui.invoke_refresh_language();
        desk.ui.invoke_toggle_language();
        wait(5);

        let links = desk.links();
        links.set_address(TABLE.into());
        links.set_key_column("host".into());
        links.set_every(1);
        links.invoke_load();
        links.invoke_refresh();
        links.invoke_link();
        links.invoke_repeat(1);
        links.invoke_unlink();
        assert!(!links.invoke_replace("hosts.csv".into()));
        desk.packs().invoke_load();
        assert!(!links.get_linked());
        assert_eq!(
            (links.get_titles().row_count(), desk.ui.get_page()),
            (0, page)
        );
    }
    minutes(3);
    assert_eq!(desk.web.asked(), asked, "nothing is read for it");
    assert!(desk.ui.get_view_only());
    assert_eq!(desk.ui.get_error(), "");
}

#[test]
fn undo_and_a_deleted_page_end_the_refresh_and_forget_the_sign_in() {
    let desk = two_pages();
    let before = desk.web.asked();
    desk.ui.invoke_command(Command::Undo);
    assert_eq!(desk.value("cpu"), None);
    assert!(!desk.links().get_linked());
    assert_eq!(desk.links().get_sign_in(), "");
    assert_eq!(desk.links().get_every(), 0);
    minutes(3);
    assert_eq!(desk.web.asked(), before);
    // The link comes back with redo. The sign-in does not.
    desk.ui.invoke_command(Command::Redo);
    assert_eq!(desk.links().get_address(), TABLE);
    assert_eq!(desk.links().get_status(), "Linked · not refreshed yet");
    assert_eq!(desk.links().get_sign_in(), "");
    minutes(3);
    assert_eq!(desk.web.asked(), before);

    desk.links().set_sign_in(SECRET.into());
    desk.press("Refresh now");
    desk.read();
    desk.links().set_every(1);
    desk.links().invoke_repeat(1);
    let before = desk.web.asked();
    wait(61_000);
    desk.until("repeat", || desk.web.asked() > before);
    desk.read();
    desk.ui.invoke_command(Command::DeletePage);
    assert_eq!(desk.ui.get_pages().row_count(), 1);
    assert_eq!(desk.links().get_address(), "");
    assert_eq!(desk.links().get_sign_in(), "");
    let before = desk.web.asked();
    minutes(3);
    assert_eq!(desk.web.asked(), before);
}

#[test]
fn undo_to_a_link_that_is_not_saved_ends_the_refresh_of_the_next_one() {
    // The second time an answer is on its way when the person goes back.
    for reading in [false, true] {
        let desk = Desk::new(false);
        let links = desk.links();
        let private = format!("{TABLE}?sig=canary");
        desk.web.put(&private, 200, "host,cpu\nweb-01,42\n");
        desk.web.put(RACKS, 200, "host,cpu\nweb-01,7\n");
        desk.ui.invoke_open_links(0);
        links.set_address(private.as_str().into());
        links.set_key_column("host".into());
        desk.press("Add to canvas");
        desk.read();
        assert_eq!(desk.value("cpu").as_deref(), Some("42"));
        links.set_address(RACKS.into());
        links.set_sign_in(SECRET.into());
        desk.press("Add to canvas");
        desk.read();
        links.set_every(1);
        links.invoke_repeat(1);
        assert_eq!(desk.value("cpu").as_deref(), Some("7"));

        let before = desk.web.asked_for(RACKS);
        let gate = desk.web.gate.lock().unwrap();
        if reading {
            wait(61_000);
            desk.until("the next read", || desk.web.asked_for(RACKS) > before);
        }
        desk.ui.invoke_command(Command::Undo);
        drop(gate);
        assert_eq!((&*links.get_address(), &*links.get_sign_in()), ("", ""));
        assert_eq!(links.get_every(), 0);
        assert_eq!(links.get_rows().row_count(), 0);
        assert_eq!(links.get_status(), "Linked · not refreshed yet");
        assert!(links.get_linked());
        let before = desk.web.asked();
        minutes(3);
        assert_eq!(desk.web.asked(), before);
        assert_eq!(desk.value("cpu").as_deref(), Some("42"));
        assert!(!desk.save().contains("racks.csv"));
    }
}

fn pack(file: &str, version: &str, masters: usize, bytes: &[u8]) -> Vec<u8> {
    PackManifest {
        id: "example.racks".into(),
        title_en: "Racks".into(),
        title_ar: "الخزائن".into(),
        version: version.into(),
        publisher: "Example Works".into(),
        updates: Some("https://packs.example/pack.json".into()),
        tags: vec!["network".into()],
        entries: vec![PackEntry {
            place: PackPlace::File(file.into()),
            sha256: rosoom_digest(bytes),
            masters,
            title: String::new(),
            tags: vec![],
        }],
    }
    .write()
}

/// The digest as the store itself makes it for a file without a manifest.
fn rosoom_digest(bytes: &[u8]) -> String {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a.vssx");
    fs::write(&file, bytes).unwrap();
    let package = rosoom_sets::packs::Package::from_files(&[file], &Pages::default()).unwrap();
    package.manifest().entries[0].sha256.clone()
}

fn install(desk: &Desk, kind: i32, given: &str) {
    assert!(desk.packs().invoke_install(kind, given.into()));
    assert!(desk.packs().get_busy());
    desk.until("install", || !desk.packs().get_busy());
}

#[test]
fn a_large_pack_is_installed_searched_placed_and_removed() {
    let desk = Desk::new(false);
    let racks = many(2048, true);
    let folder = desk.folder.path().join("racks");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("racks.vssm"), &racks).unwrap();
    fs::write(
        folder.join("pack.json"),
        pack("racks.vssm", "1.0", 2048, &racks),
    )
    .unwrap();
    desk.ui.invoke_open_links(1);
    assert_eq!(desk.packs().get_packs().row_count(), 0);
    install(&desk, 2, folder.to_str().unwrap());
    assert_eq!(desk.packs().get_problem(), "");
    let row = desk.packs().get_packs().row_data(0).unwrap();
    assert_eq!((&*row.title, row.masters), ("Racks", 2048));
    assert!(row.macros && row.enabled && row.problem.is_empty());
    let badge = "The file has macros. They are never run or copied to a diagram.";
    assert!(desk.has(badge));

    // All of them are found, a page at a time.
    assert_eq!(desk.packs().get_found(), 2048);
    assert_eq!(desk.packs().get_pages(), 256);
    assert_eq!(desk.packs().get_tiles().row_count(), 8);
    desk.press("Next page of shapes");
    assert_eq!(desk.packs().get_page(), 1);
    let started = Instant::now();
    desk.packs().set_query("unit 2048".into());
    desk.packs().invoke_show("unit 2048".into(), 0);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(desk.packs().get_found(), 1);
    assert_eq!(
        desk.packs().get_tiles().row_data(0).unwrap().name,
        "وحدة 2048"
    );
    desk.press("وحدة 2048");
    assert_eq!(desk.ui.get_nodes(), 3);
    let saved = desk.save();
    assert!(!saved.contains("MACRO_PAYLOAD") && !saved.contains("vbaProject"));
    desk.ui.invoke_command(Command::Undo);
    assert_eq!(desk.ui.get_nodes(), 2);

    // Off: nothing is found, but the pack stays.
    desk.ui.invoke_open_links(1);
    desk.packs().set_query("".into());
    desk.packs().invoke_show("".into(), 0);
    desk.packs().invoke_enable("example.racks".into(), false);
    assert_eq!(desk.packs().get_all(), 0);
    assert_eq!(desk.packs().get_packs().row_count(), 1);
    desk.packs().invoke_enable("example.racks".into(), true);
    desk.until("load", || desk.packs().get_all() == 2048);

    desk.press("Remove: Racks");
    assert_eq!(desk.packs().get_packs().row_count(), 1, "it asks first");
    desk.press("Remove pack: Racks");
    assert_eq!(desk.packs().get_packs().row_count(), 0);
    assert_eq!(desk.packs().get_all(), 0);
}

#[test]
fn packs_are_updated_and_damaged_ones_refused_in_arabic() {
    let desk = Desk::new(true);
    let home = "https://packs.example/pack.json";
    let (one, two) = (many(3, false), many(5, false));
    desk.web.put(home, 200, pack("a.vssx", "1.0", 3, &one));
    desk.web.put("https://packs.example/a.vssx", 200, one);
    desk.ui.invoke_open_links(1);
    install(&desk, 0, home);
    let row = desk.packs().get_packs().row_data(0).unwrap();
    assert_eq!((&*row.title, &*row.version), ("الخزائن", "1.0"));
    assert!(desk.packs().get_status().contains("ثُبّتت الحزمة"));

    let update = || {
        desk.packs().invoke_update("example.racks".into());
        desk.until("update", || !desk.packs().get_busy());
    };
    update();
    assert_eq!(desk.packs().get_status(), "هذه الحزمة محدّثة.");
    desk.web.put(home, 200, pack("a.vssx", "1.1", 5, &two));
    update();
    let row = desk.packs().get_packs().row_data(0).unwrap();
    assert_eq!((&*row.version, &*row.newer), ("1.0", "1.1"));
    // The stencil is still the old one, so its digest is wrong.
    update();
    assert!(desk.packs().get_problem().contains("SHA-256"));
    assert_eq!(desk.packs().get_all(), 3);
    desk.web.put("https://packs.example/a.vssx", 200, two);
    update();
    assert_eq!(desk.packs().get_problem(), "");
    assert_eq!(desk.packs().get_all(), 5);
    assert!(desk.has("إزالة: الخزائن"));
}

/// Put packs with two shapes each in the store of the window. Their manifests
/// say that there are `masters`.
fn stock(desk: &Desk, count: usize, masters: usize) {
    let store = rosoom_sets::packs::Store::new(desk.folder.path().join("packs"));
    let folder = desk.folder.path().join("from");
    fs::create_dir(&folder).unwrap();
    let racks = many(2, false);
    fs::write(folder.join("racks.vssx"), &racks).unwrap();
    let manifest = String::from_utf8(pack("racks.vssx", "1.0", masters, &racks)).unwrap();
    for at in 0..count {
        let id = format!("example.racks-{at:02}");
        let file = folder.join("pack.json");
        fs::write(&file, manifest.replace("example.racks", &id)).unwrap();
        let package = rosoom_sets::packs::Package::from_files(&[file], &Pages::default());
        store.install(package.unwrap()).unwrap();
    }
}

#[test]
fn many_packs_are_all_read_a_few_at_a_time() {
    let desk = Desk::new(false);
    stock(&desk, 11, 2);
    desk.ui.invoke_open_links(1);
    assert_eq!(desk.packs().get_packs().row_count(), 11);
    desk.until("load", || desk.packs().get_all() == 22);
    assert!(
        desk.packs()
            .get_packs()
            .iter()
            .all(|p| p.problem.is_empty())
    );
}

#[test]
fn a_pack_that_cannot_fit_waits_until_there_is_room() {
    let desk = Desk::new(false);
    let store = desk.folder.path().join("packs");
    // Four of these are all that may be in memory.
    stock(&desk, 5, 4096);
    // The first one is damaged, so it gives its room to the last one.
    for item in fs::read_dir(store.join("example.racks-00")).unwrap() {
        let path = item.unwrap().path();
        if !path.ends_with("pack.json") {
            fs::write(path, b"damaged").unwrap();
        }
    }
    desk.ui.invoke_open_links(1);
    let refused = || -> Vec<bool> {
        let packs = desk.packs().get_packs();
        packs.iter().map(|pack| !pack.problem.is_empty()).collect()
    };
    assert_eq!(refused(), [false, false, false, false, true]);
    desk.until("load", || desk.packs().get_all() == 8 && refused()[0]);
    assert_eq!(refused(), [true, false, false, false, false]);
    let first = desk.packs().get_packs().row_data(0).unwrap();
    assert!(first.problem.contains("SHA-256"));
}

fn everything_in(folder: &Path) -> String {
    let mut text = String::new();
    for item in fs::read_dir(folder).unwrap() {
        text += &fs::read_to_string(item.unwrap().path()).unwrap();
    }
    text
}

#[test]
fn the_log_tells_what_happened_without_names_or_content() {
    let logs = tempfile::tempdir().unwrap();
    let log = FileLog::new(logs.path(), 1 << 20).unwrap();
    tracing::subscriber::with_default(log, || {
        let desk = Desk::new(false);
        // Until now other tests may have had their windows, without a log. What
        // they reached first is off for this thread too, until it is asked again.
        tracing::callsite::rebuild_interest_cache();
        desk.link("Add to canvas");
        desk.web.put(TABLE, 503, "");
        desk.press("Refresh now");
        desk.read();
        desk.links().set_address("https://10.0.0.7/secret".into());
        desk.press("Refresh now");
        desk.links().set_address(TABLE.into());
        desk.press("Unlink");

        let racks = many(3, true);
        let file = desk.folder.path().join("canary racks.vssm");
        fs::write(&file, &racks).unwrap();
        desk.ui.invoke_open_links(1);
        install(&desk, 1, file.to_str().unwrap());
        install(&desk, 0, "https://packs.example/missing.json");
        let id = desk.packs().get_packs().row_data(0).unwrap().id;
        desk.packs().invoke_remove(id);
    });
    let text = everything_in(logs.path());
    for wanted in [
        "read a live table",
        "format=auto",
        "rows=3",
        "could not read a live table",
        "status=503",
        "reason=private-address",
        "unlinked a live table",
        "installed a stencil pack",
        "masters=3",
        "macros=true",
        "stencil pack operation failed",
        "status=404",
        "removed a stencil pack",
        "elapsed_ms=",
    ] {
        assert!(text.contains(wanted), "{wanted}: {text}");
    }
    for private in [
        "canary", "example", "https", "10.0.0.7", "web-01", "host", "Rack", "vssm", "Bearer",
    ] {
        assert!(!text.contains(private), "{private}: {text}");
    }
}
