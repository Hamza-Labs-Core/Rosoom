// SPDX-License-Identifier: MPL-2.0
//! Enterprise stencils (R-P2.9): thousands of masters in one stencil, manifests
//! of stencil packs, search over all packs, and macros that go nowhere.
use rosoom_core::{
    MAX_STENCIL_MASTERS, Part,
    libraries::Books,
    packs::{MasterIndex, PackEntry, PackFault, PackManifest, PackPlace},
    read_visio_stencil,
};

#[path = "support/stencil.rs"]
mod support;
use support::{many, stencil};

#[test]
fn two_thousand_masters_open_and_are_found() {
    let read = read_visio_stencil("Racks", &many(2048, false)).unwrap();
    assert_eq!(read.masters.len(), 2048);
    assert!(read.unshown.is_empty(), "{:?}", read.unshown);
    assert_eq!(read.masters[2047].universal, "Rack unit 2048");
    assert!(read.masters.iter().all(|m| !m.page.items.is_empty()));

    let mut index = MasterIndex::default();
    index.add(3, &["Power and racks", "الطاقة", "infrastructure"], &read);
    index.add(
        4,
        &[],
        &read_visio_stencil("Flow", &stencil(&[("Gate", "بوابة")], false)).unwrap(),
    );
    assert_eq!(index.len(), 2049);
    assert_eq!(index.search("unit 2048"), [(3, 2047)]);
    assert_eq!(index.search("وحده 0007"), [(3, 6)]);
    assert_eq!(index.search("الطاقه 0007"), [(3, 6)]);
    assert_eq!(index.search("infrastructure").len(), 2048);
    assert_eq!(index.search("بوابه"), [(4, 0)]);
    assert_eq!(index.search("").len(), 2049);
    assert!(index.search("nothing like this").is_empty());
}

#[test]
fn a_stencil_over_the_limit_says_that_the_rest_is_missing() {
    let read = read_visio_stencil("Racks", &many(MAX_STENCIL_MASTERS + 1, false)).unwrap();
    assert_eq!(MAX_STENCIL_MASTERS, 4096);
    assert_eq!(read.masters.len(), MAX_STENCIL_MASTERS);
    assert!(
        read.unshown
            .iter()
            .any(|missing| missing.part == Part::Rest)
    );
}

#[test]
fn a_personal_library_holds_a_whole_stencil() {
    let item = r#"{"xml":"<mxGraphModel><root/></mxGraphModel>","w":1,"h":1}"#;
    let library = |count: usize| {
        let items = vec![item; count].join(",").replace('<', "&lt;");
        format!("<mxlibrary>[{items}]</mxlibrary>")
    };
    let mut books = Books::default();
    books.import("Racks", library(4096).as_bytes()).unwrap();
    assert_eq!(books.matches(1, "").len(), 4096);
    assert!(books.import("More", library(4097).as_bytes()).is_err());
}

fn pack() -> PackManifest {
    PackManifest {
        id: "example.racks".into(),
        title_en: "Racks and power".into(),
        title_ar: "الخزائن والطاقة".into(),
        version: "2.10".into(),
        publisher: "Example Works".into(),
        updates: Some("https://packs.example/racks/pack.json".into()),
        tags: vec!["network".into(), "طاقة".into()],
        entries: vec![
            PackEntry {
                place: PackPlace::File("stencils/racks.vssx".into()),
                sha256: "a1".repeat(32),
                masters: 1200,
                title: String::new(),
                tags: vec![],
            },
            PackEntry {
                place: PackPlace::Web("https://packs.example/power.vssm".into()),
                sha256: "b2".repeat(32),
                masters: 90,
                title: "Power".into(),
                tags: vec!["ups".into()],
            },
        ],
    }
}

#[test]
fn a_manifest_is_the_same_each_time_it_is_written() {
    let pack = pack();
    pack.check().unwrap();
    let bytes = pack.write();
    assert_eq!(PackManifest::read(&bytes).unwrap(), pack);
    assert_eq!(PackManifest::read(&bytes).unwrap().write(), bytes);
    assert_eq!(pack.masters(), 1290);
    assert_eq!(pack.entries[0].name(), "racks");
    assert_eq!(pack.entries[1].name(), "Power");
    assert_eq!(
        (pack.title(true), pack.title(false)),
        ("الخزائن والطاقة", "Racks and power")
    );
}

#[test]
fn a_manifest_with_an_unsafe_or_missing_value_is_refused() {
    let good = String::from_utf8(pack().write()).unwrap();
    let refuse = |from: &str, to: &str, fault: PackFault| {
        assert!(good.contains(from), "{from}");
        let text = good.replacen(from, to, 1);
        assert_eq!(PackManifest::read(text.as_bytes()), Err(fault), "{to}");
    };
    let digest = "a1".repeat(32);
    for (from, to) in [
        ("rosoom-stencil-pack/1", "rosoom-stencil-pack/9"),
        ("example.racks", "../racks"),
        ("example.racks", "Example Racks"),
        ("example.racks", "con"),
        ("example.racks", ""),
        ("2.10", "two"),
        ("2.10", "1.2.3.4.5"),
        ("Example Works", ""),
        ("stencils/racks.vssx", "../racks.vssx"),
        ("stencils/racks.vssx", "/racks.vssx"),
        ("stencils/racks.vssx", "C:/racks.vssx"),
        ("stencils/racks.vssx", "a/./racks.vssx"),
        ("stencils/racks.vssx", "racks.exe"),
        (
            "https://packs.example/power.vssm",
            "http://packs.example/power.vssm",
        ),
        (
            "https://packs.example/power.vssm",
            "https://127.0.0.1/power.vssm",
        ),
        ("https://packs.example/racks/pack.json", "file:///pack.json"),
        (&*digest, ""),
        (&*digest, "a1a1"),
        ("\"masters\": 90", "\"masters\": 0"),
        ("\"masters\": 90", "\"masters\": \"90\""),
    ] {
        refuse(from, to, PackFault::Manifest);
    }
    refuse("\"masters\": 90", "\"masters\": 3000", PackFault::TooLarge);
    refuse(&"b2".repeat(32), &digest, PackFault::Manifest);
    assert_eq!(PackManifest::read(b"[]"), Err(PackFault::Manifest));
    let large = vec![b' '; 300 * 1024];
    assert_eq!(PackManifest::read(&large), Err(PackFault::TooLarge));
}

#[test]
fn only_a_newer_version_from_the_same_publisher_replaces_a_pack() {
    let old = pack();
    let with = |change: &dyn Fn(&mut PackManifest)| {
        let mut new = pack();
        change(&mut new);
        new.replaces(&old)
    };
    assert_eq!(with(&|_| ()), Ok(false));
    assert_eq!(with(&|p| p.version = "2.11".into()), Ok(true));
    assert_eq!(with(&|p| p.version = "10".into()), Ok(true));
    assert_eq!(with(&|p| p.version = "2.9.9".into()), Err(PackFault::Older));
    let other = |p: &mut PackManifest| p.entries[0].sha256 = "c3".repeat(32);
    assert_eq!(with(&other), Err(PackFault::SameVersion));
    let stranger = |p: &mut PackManifest| {
        p.version = "3".into();
        p.publisher = "Someone else".into();
    };
    assert_eq!(with(&stranger), Err(PackFault::Publisher));
}

#[test]
fn macros_are_noticed_and_only_the_drawing_is_read() {
    let read = read_visio_stencil("Racks", &many(3, true)).unwrap();
    assert!(read.has_macros);
    assert!(!format!("{:?}", read.masters).contains("MACRO_PAYLOAD"));
}
