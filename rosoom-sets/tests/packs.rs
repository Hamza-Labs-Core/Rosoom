// SPDX-License-Identifier: MPL-2.0
//! Installing, checking, updating and removing stencil packs (R-P2.9), and the
//! guard on what the app may connect to.
use rosoom_core::{
    edit::{Fetch, LinkFault, Reply},
    packs::{PackEntry, PackFault, PackManifest, PackPlace},
};
use rosoom_sets::{
    net::Web,
    packs::{Package, Store},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

#[path = "../../rosoom-core/tests/support/stencil.rs"]
mod support;
use support::{MACROS, many, stencil};

const HOME: &str = "https://packs.example/racks/pack.json";

/// A folder that goes away after the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let at = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("rosoom-packs-{}-{at}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn put(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A web server that is only a list.
#[derive(Default)]
struct Pages(HashMap<String, Vec<u8>>);

impl Pages {
    fn with(mut self, address: &str, body: Vec<u8>) -> Self {
        self.0.insert(address.to_owned(), body);
        self
    }
}

impl Fetch for Pages {
    fn get(&self, address: &str, _: &[(&str, &str)], most: usize) -> Result<Reply, LinkFault> {
        let body = self.0.get(address).ok_or(LinkFault::Status(404))?;
        if body.len() > most {
            return Err(LinkFault::TooLarge);
        }
        Ok(Reply {
            status: 200,
            body: body.clone(),
            ..Reply::default()
        })
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn entry(place: PackPlace, masters: usize, bytes: &[u8]) -> PackEntry {
    PackEntry {
        place,
        sha256: digest(bytes),
        masters,
        title: String::new(),
        tags: vec![],
    }
}

fn pack(version: &str, entries: Vec<PackEntry>) -> PackManifest {
    PackManifest {
        id: "example.racks".into(),
        title_en: "Racks".into(),
        title_ar: "الخزائن".into(),
        version: version.into(),
        publisher: "Example Works".into(),
        updates: Some(HOME.into()),
        tags: vec!["network".into()],
        entries,
    }
}

fn file(name: &str) -> PackPlace {
    PackPlace::File(name.into())
}

/// Everything in a folder and below it.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let mut found = vec![];
    for item in fs::read_dir(folder).into_iter().flatten().flatten() {
        match item.path() {
            path if path.is_dir() => found.extend(files_in(&path)),
            path => found.push(path),
        }
    }
    found.sort();
    found
}

#[test]
fn a_pack_of_files_and_downloads_is_installed_turned_off_and_removed() {
    let (from, home) = (Folder::new(), Folder::new());
    let (racks, power) = (many(1200, false), many(30, true));
    let web = "https://packs.example/power.vssm";
    let entries = vec![
        entry(file("stencils/racks.vssx"), 1200, &racks),
        entry(PackPlace::Web(web.into()), 30, &power),
    ];
    from.put("stencils/racks.vssx", &racks);
    let manifest = from.put("pack.json", &pack("1.0", entries).write());
    let pages = Pages::default().with(web, power.clone());
    let store = Store::new(home.0.join("packs"));
    assert!(store.list().is_empty());

    let package = Package::from_files(&[manifest], &pages).unwrap();
    assert_eq!(package.manifest().masters(), 1230);
    assert!(store.list().is_empty(), "nothing is installed yet");
    let (installed, stencils) = store.install(package).unwrap();
    assert!(installed.enabled);
    assert_eq!(stencils.len(), 2);
    assert_eq!(stencils[0].masters.len(), 1200);
    assert!(!stencils[0].has_macros && stencils[1].has_macros);

    // Another start of the app reads the same without the web.
    let store = Store::new(home.0.join("packs"));
    assert_eq!(store.list(), std::slice::from_ref(&installed));
    assert_eq!(store.load("example.racks").unwrap(), stencils);
    store.set_enabled("example.racks", false).unwrap();
    assert!(!store.list()[0].enabled);
    store.set_enabled("example.racks", true).unwrap();
    assert!(store.list()[0].enabled);
    store.remove("example.racks").unwrap();
    assert!(store.list().is_empty());
    assert!(files_in(&home.0).is_empty());
    assert_eq!(
        store.remove("example.racks").err(),
        Some(PackFault::Missing)
    );
    for id in ["", "..", "../packs", "a/b", "C:"] {
        assert_eq!(store.remove(id).err(), Some(PackFault::Manifest), "{id}");
    }
}

#[test]
fn a_file_with_another_digest_is_never_installed_or_used() {
    let (from, home) = (Folder::new(), Folder::new());
    let store = Store::new(&home.0);
    let good = many(3, false);
    let manifest = pack("1", vec![entry(file("racks.vssx"), 3, &good)]);
    let path = from.put("pack.json", &manifest.write());
    let open = || Package::from_files(std::slice::from_ref(&path), &Pages::default());
    assert_eq!(open().err(), Some(PackFault::Missing));
    from.put("racks.vssx", &many(4, false));
    assert_eq!(open().err(), Some(PackFault::Digest));
    assert!(files_in(&home.0).is_empty());

    from.put("racks.vssx", &good);
    store.install(open().unwrap()).unwrap();
    // Someone changes the file after it was installed.
    let kept = home.0.join("example.racks").join(digest(&good));
    fs::write(&kept, many(4, true)).unwrap();
    assert_eq!(store.load("example.racks").err(), Some(PackFault::Digest));
    fs::remove_file(&kept).unwrap();
    assert_eq!(store.load("example.racks").err(), Some(PackFault::Missing));
    // Installing the same version again repairs it.
    store.install(open().unwrap()).unwrap();
    assert_eq!(store.load("example.racks").unwrap()[0].masters.len(), 3);

    // A file with the right digest must still be a stencil.
    let text = b"not a stencil";
    let manifest = pack("2", vec![entry(file("racks.vssx"), 3, text)]);
    from.put("pack.json", &manifest.write());
    from.put("racks.vssx", text);
    assert_eq!(open().err(), Some(PackFault::Stencil));
}

#[test]
fn folders_and_many_files_become_one_pack() {
    let (from, home) = (Folder::new(), Folder::new());
    let store = Store::new(&home.0);
    let flow = stencil(&[("Gate", "بوابة")], false);
    let paths = [
        from.put("شبكات/racks.vssx", &many(1500, false)),
        from.put("شبكات/flow.VSSM", &flow),
        from.put("شبكات/copy.vssx", &flow),
        from.put("شبكات/readme.txt", b"hello"),
    ];
    let none = Pages::default();
    let folder = from.0.join("شبكات");
    let package = Package::from_folder(&folder, &none).unwrap();
    let manifest = package.manifest().clone();
    assert!(manifest.is_local());
    assert_eq!(manifest.title(true), "شبكات");
    // The copy is the same file as another one.
    assert_eq!(manifest.entries.len(), 2);
    assert_eq!(manifest.masters(), 1501);
    store.install(package).unwrap();

    // The folder again, with something new in it, replaces the pack.
    from.put("شبكات/more.vssx", &many(5, false));
    let package = Package::from_folder(&folder, &none).unwrap();
    let (installed, _) = store.install(package).unwrap();
    assert_eq!(installed.manifest.version, "2");
    assert_eq!(store.list(), [installed]);

    let package = Package::from_files(&paths[..2], &none).unwrap();
    assert_eq!(package.manifest().title(false), "racks");
    store.install(package).unwrap();
    assert_eq!(store.list().len(), 2);
    assert_eq!(
        Package::from_files(&paths, &none).err(),
        Some(PackFault::Manifest)
    );
    let empty = Folder::new();
    assert_eq!(
        Package::from_folder(&empty.0, &none).err(),
        Some(PackFault::Missing)
    );
}

#[test]
fn updates_are_checked_and_a_failed_one_keeps_the_old_pack() {
    let home = Folder::new();
    let store = Store::new(&home.0);
    let (one, two) = (many(3, false), many(9, false));
    let first = pack("1.9", vec![entry(file("racks.vssx"), 3, &one)]);
    let next = pack("1.10", vec![entry(file("racks.vssx"), 9, &two)]);
    let stencil = "https://packs.example/racks/racks.vssx";
    let old = Pages::default()
        .with(HOME, first.write())
        .with(stencil, one);
    store
        .install(Package::from_web(HOME, &old).unwrap())
        .unwrap();
    store.set_enabled("example.racks", false).unwrap();
    assert_eq!(store.check_update("example.racks", &old), Ok(None));

    let new = Pages::default()
        .with(HOME, next.write())
        .with(stencil, two.clone());
    let update = store.check_update("example.racks", &new).unwrap().unwrap();
    assert_eq!(
        (&*update.manifest.version, &*update.address),
        ("1.10", HOME)
    );
    assert_eq!(store.list()[0].manifest, first, "only looked");

    // The new file did not arrive as the manifest says.
    let broken = Pages::default()
        .with(HOME, next.write())
        .with(stencil, b"broken".to_vec());
    let failed = store.update("example.racks", &broken).err();
    assert_eq!(failed, Some(PackFault::Digest));
    let offline = store.update("example.racks", &Pages::default()).err();
    assert_eq!(offline, Some(PackFault::Link(LinkFault::Status(404))));
    assert_eq!(store.load("example.racks").unwrap()[0].masters.len(), 3);

    let (installed, stencils) = store.update("example.racks", &new).unwrap();
    assert_eq!(installed.manifest, next);
    assert!(!installed.enabled, "a pack that is off stays off");
    assert_eq!(stencils[0].masters.len(), 9);
    // One manifest, one stencil and the mark that it is off.
    assert_eq!(files_in(&home.0).len(), 3);

    let back = store.check_update("example.racks", &old).err();
    assert_eq!(back, Some(PackFault::Older));
    let mut stranger = pack("9", vec![entry(file("racks.vssx"), 9, &two)]);
    stranger.publisher = "Someone else".into();
    let taken = Pages::default().with(HOME, stranger.write());
    let taken = store.check_update("example.racks", &taken).err();
    assert_eq!(taken, Some(PackFault::Publisher));
}

#[test]
fn a_crash_in_the_middle_of_an_update_loses_nothing() {
    let (from, home) = (Folder::new(), Folder::new());
    let store = Store::new(&home.0);
    let path = from.put("racks.vssx", &many(2, false));
    let package = Package::from_files(&[path], &Pages::default()).unwrap();
    let (installed, _) = store.install(package).unwrap();
    let id = &installed.manifest.id;
    let (folder, aside) = (home.0.join(id), home.0.join(format!(".{id}.old")));
    fs::rename(&folder, &aside).unwrap();
    assert_eq!(store.list(), std::slice::from_ref(&installed));

    // The new pack got there, but it cannot be read.
    fs::rename(&folder, &aside).unwrap();
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("pack.json"), b"{").unwrap();
    assert_eq!(store.list(), std::slice::from_ref(&installed));
    assert_eq!(store.load(id).unwrap()[0].masters.len(), 2);

    // The update was done and only the old pack was left over.
    fs::create_dir(&aside).unwrap();
    fs::write(aside.join("pack.json"), b"{").unwrap();
    assert_eq!(store.list(), [installed]);
    assert!(!aside.exists());
}

#[test]
fn macros_stay_in_the_pack_and_out_of_every_diagram() {
    let from = Folder::new();
    let path = from.put("racks.vssm", &many(2, true));
    let package = Package::from_files(&[path], &Pages::default()).unwrap();
    let home = Folder::new();
    let (_, stencils) = Store::new(&home.0).install(package).unwrap();
    assert!(stencils[0].has_macros);
    let page = &stencils[0].masters[1].page;
    let diagram = rosoom_render::edit_visio(std::iter::once(page)).unwrap();
    assert_eq!(diagram.pages()[0].nodes.len(), 1);
    let visio = diagram.write_vsdx(None).unwrap();
    assert!(!rosoom_core::visio_has_macros(&visio));
    let drawio = rosoom_core::write::write_drawio(&diagram).unwrap();
    let marker = std::str::from_utf8(&MACROS[4..12]).unwrap();
    assert!(!drawio.contains(marker) && !drawio.contains("vbaProject"));
}

#[test]
fn the_app_does_not_connect_to_private_places() {
    let web = Web::new(Duration::from_secs(5));
    let get = |address: &str| web.get(address, &[], 1024).err();
    // The names were not checked before this, as when a public name leads here.
    for address in [
        "https://127.0.0.1:9/",
        "https://localhost:9/",
        "https://[::1]:9/",
    ] {
        assert_eq!(get(address), Some(LinkFault::Private), "{address}");
    }
    assert_eq!(get("http://127.0.0.1:9/"), Some(LinkFault::Address));
}

#[test]
fn an_update_that_could_not_be_read_again_keeps_the_old_pack() {
    const LIMIT: usize = 256 * 1024;
    let home = Folder::new();
    let store = Store::new(&home.0);
    let old = many(3, false);
    let first = pack("1.0", vec![entry(file("racks.vssx"), 3, &old)]);
    let web = Pages::default()
        .with(HOME, first.write())
        .with("https://packs.example/racks/racks.vssx", old);
    let (installed, stencils) = store
        .install(Package::from_web(HOME, &web).unwrap())
        .unwrap();
    let files = files_in(&home.0);

    // As it comes, the manifest is just small enough. Rosoom writes it with one
    // value on each line.
    let long = "a".repeat(3_600);
    let mut web = Pages::default();
    let mut entries = vec![];
    for at in 0..64 {
        let address = format!("https://packs.example/{long}/{at}.vssx");
        let bytes = stencil(&[(&*format!("Box {at}"), "صندوق")], false);
        let mut entry = entry(PackPlace::Web(address.clone()), 1, &bytes);
        entry.tags = ('a'..='z').chain('0'..='5').map(String::from).collect();
        entries.push(entry);
        web = web.with(&address, bytes);
    }
    let wide = String::from_utf8(pack("2.0", entries).write()).unwrap();
    let compact: String = wide.lines().map(str::trim).collect();
    assert!(compact.len() <= LIMIT, "{}", compact.len());
    assert!(wide.len() > LIMIT, "{}", wide.len());
    let web = web.with(HOME, compact.into_bytes());
    assert!(store.check_update("example.racks", &web).unwrap().is_some());

    let failed = store.update("example.racks", &web).err();
    assert_eq!(failed, Some(PackFault::TooLarge));
    assert_eq!(store.list(), [installed]);
    assert_eq!(store.load("example.racks").unwrap(), stencils);
    assert_eq!(files_in(&home.0), files, "nothing is left over");
}

#[test]
fn a_file_with_more_stencils_than_its_manifest_says_is_refused() {
    let home = Folder::new();
    let store = Store::new(&home.0);
    let (racks, power) = (many(2, false), many(3, false));
    let install = |counts: [usize; 2]| {
        let entries = vec![
            entry(file("racks.vssx"), counts[0], &racks),
            entry(file("power.vssx"), counts[1], &power),
        ];
        let web = Pages::default()
            .with(HOME, pack("1.0", entries).write())
            .with("https://packs.example/racks/racks.vssx", racks.clone())
            .with("https://packs.example/racks/power.vssx", power.clone());
        store.install(Package::from_web(HOME, &web)?)
    };
    // Each file counts by itself, also when the sum is right.
    for counts in [[1, 3], [2, 1], [1, 4]] {
        let refused = install(counts).err();
        assert_eq!(refused, Some(PackFault::Manifest), "{counts:?}");
        assert!(store.list().is_empty());
        assert!(files_in(&home.0).is_empty());
    }
    let (installed, stencils) = install([2, 3]).unwrap();
    assert_eq!(store.load("example.racks").unwrap(), stencils);

    // The manifest was changed after the pack was installed.
    let mut changed = installed.manifest;
    changed.entries[1].masters = 1;
    let path = home.0.join("example.racks").join("pack.json");
    assert!(path.exists());
    fs::write(&path, changed.write()).unwrap();
    let refused = store.load("example.racks").err();
    assert_eq!(refused, Some(PackFault::Manifest));
}
