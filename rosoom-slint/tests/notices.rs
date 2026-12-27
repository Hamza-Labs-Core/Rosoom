// SPDX-License-Identifier: MPL-2.0
//! The licenses of the fonts inside the app come with every download.
use std::path::Path;

/// The names of the font files in a package that can end up in the app.
fn fonts(folder: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy().into_owned();
        let kind = path.extension().unwrap_or_default().to_ascii_lowercase();
        if path.is_dir() {
            // What these hold is not in the app.
            let skipped = ["tests", "examples", "benches", "target"];
            if !skipped.contains(&name.as_str()) && !name.starts_with('.') {
                fonts(&path, found);
            }
        } else if ["ttf", "otf", "ttc", "woff", "woff2"]
            .iter()
            .any(|k| kind == *k)
        {
            found.push(name);
        }
    }
}

/// Every font file in the packages that the app is made of, on any system, has
/// its license in the repository and in what the release puts beside the app.
#[test]
fn every_bundled_font_comes_with_its_license() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let run = std::process::Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--locked"])
        .current_dir(&root)
        .output()
        .unwrap();
    let wrong = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{wrong}");
    let metadata = String::from_utf8(run.stdout).unwrap();
    let mut found = vec![];
    for part in metadata.split("\"manifest_path\":\"").skip(1) {
        let manifest = part.split('"').next().unwrap().replace("\\\\", "/");
        fonts(Path::new(&manifest).parent().unwrap(), &mut found);
    }
    found.sort();
    found.dedup();
    assert!(found.len() > 20, "{found:?}");

    let licenses: Vec<String> = std::fs::read_dir(root.join("docs/font-licenses"))
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    for font in found {
        // Slint has it only in web pages.
        if font == "Inter-VariableFont.ttf" {
            continue;
        }
        let listed = licenses
            .iter()
            .any(|file| font.starts_with(file.trim_end_matches("-OFL.txt")));
        assert!(listed, "{font} needs a license in docs/font-licenses");
    }

    let release = std::fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    let release = release.replace("\r\n", "\n");
    let files = release.split_once("extra-files: |\n").unwrap().1;
    let files: Vec<&str> = files
        .lines()
        .take_while(|line| !line.contains(':'))
        .map(str::trim)
        .collect();
    for license in licenses {
        let path = format!("docs/font-licenses/{license}");
        assert!(files.contains(&&*path), "{path} is not in extra-files");
    }

    let dict_notices = std::fs::read_to_string(root.join("packaging/DICTIONARY-LICENSES.txt"))
        .expect("packaging/DICTIONARY-LICENSES.txt must exist");
    assert_eq!(
        dict_notices.replace("\r\n", "\n"),
        nosos_spell::NOTICES.replace("\r\n", "\n"),
        "packaging/DICTIONARY-LICENSES.txt must match nosos_spell::NOTICES"
    );
    assert!(
        files.contains(&"packaging/DICTIONARY-LICENSES.txt"),
        "packaging/DICTIONARY-LICENSES.txt is not in release.yml extra-files"
    );
}
