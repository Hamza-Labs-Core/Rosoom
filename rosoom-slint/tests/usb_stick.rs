// SPDX-License-Identifier: MPL-2.0
//! New diagrams, exports and Ctrl+S on a USB stick, through the window.
use rosoom_slint::editor;
use slint::ComponentHandle;
use std::fs;
use std::path::{Path, PathBuf};

/// CI runs this again with STICK_DIR on real exFAT and FAT32 drives.
fn folder() -> PathBuf {
    let stick = std::env::var_os("STICK_DIR").map(PathBuf::from);
    let place = stick
        .clone()
        .unwrap_or_else(|| env!("CARGO_TARGET_TMPDIR").into());
    let folder = place.join(format!("usb-stick-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    if stick.is_some() {
        let one = folder.join("one");
        fs::write(&one, "one").unwrap();
        let link = fs::hard_link(&one, folder.join("two"));
        assert!(link.is_err(), "a drive with hard links proves nothing");
        fs::remove_file(one).unwrap();
    }
    folder
}

/// What is in the folder, without the files where macOS keeps its marks.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.starts_with("._"))
        .collect();
    names.sort();
    names
}

#[test]
fn a_diagram_is_saved_and_exported() {
    i_slint_backend_testing::init_no_event_loop();
    let folder = folder();
    let ui = editor(None).unwrap();
    ui.show().unwrap();
    ui.invoke_insert(1);
    let file = folder.join("diagram.drawio");
    let path = |file: &Path| file.to_str().unwrap().into();
    ui.invoke_write_file(path(&file), false);
    assert!(!ui.get_dirty(), "{}", ui.get_error());
    for name in ["copy.svg", "copy.png", "copy.drawio"] {
        let copy = folder.join(name);
        ui.invoke_write_file(path(&copy), true);
        assert_eq!(ui.get_error(), "", "{name}");
        assert!(fs::metadata(copy).unwrap().len() > 50);
    }
    let all = ["copy.drawio", "copy.png", "copy.svg", "diagram.drawio"];
    assert_eq!(names(&folder), all);
    if cfg!(target_os = "macos") && std::env::var_os("STICK_DIR").is_some() {
        // Saving over a file there needs the Maktab Kit after 0.9.35. Remove
        // this with it.
        fs::remove_dir_all(folder).unwrap();
        return;
    }
    // Ctrl+S goes on in the new file.
    let first = fs::read(&file).unwrap();
    ui.invoke_insert(0);
    ui.invoke_quick_save(false);
    assert!(
        !ui.get_dirty(),
        "{}{}",
        ui.get_error(),
        ui.get_save_warning()
    );
    assert_ne!(fs::read(&file).unwrap(), first);
    assert_eq!(names(&folder), all);
    fs::remove_dir_all(folder).unwrap();
}
