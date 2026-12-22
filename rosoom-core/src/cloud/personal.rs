// SPDX-License-Identifier: MPL-2.0
//! Local files come from the user's explicit selection, never a drawing path.
use super::*;
use std::io::Read;
use std::path::{Path, PathBuf};

fn valid_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_uppercase();
    let device = matches!(
        stem.as_str(),
        "PRN" | "NUL" | "CON" | "AUX" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|n| {
            matches!(
                n,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    !name.trim().is_empty()
        && name.len() <= 96
        && !name.ends_with(['.', ' '])
        && !name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        && !name.chars().any(char::is_control)
        && !device
}

#[test]
fn portable_names() {
    for bad in [
        "", " ", "hi.", "hi ", "a:b", "a?", "NUL", "con.txt", "aux .png", "LPT1.ext", "com²",
        "a\u{7}",
    ] {
        assert!(!valid_name(bad), "{bad}");
    }
    assert!(valid_name("خادم"));
}

#[derive(Debug)]
pub struct LocalFile {
    pub name: String,
    pub key: String,
    path: PathBuf,
    png: bool,
}
impl LocalFile {
    pub fn index(path: &Path, set: &str) -> Result<Self> {
        ensure!(
            !set.is_empty()
                && set.len() <= 64
                && set.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "invalid set id"
        );
        ensure!(
            std::fs::symlink_metadata(path)?.is_file(),
            "expected a regular file"
        );
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let png = ext.eq_ignore_ascii_case("png");
        ensure!(
            png || ext.eq_ignore_ascii_case("svg"),
            "expected SVG or PNG"
        );
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| anyhow::anyhow!("invalid name"))?;
        ensure!(valid_name(name), "invalid file name");
        let id = percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC);
        Ok(Self {
            name: name.to_string(),
            key: format!("local.{set}.{}_{id}", if png { "png" } else { "svg" }),
            path: path.into(),
            png,
        })
    }
    /// Retain an explicitly selected logo under an application-owned set directory.
    /// No drawing attribute is ever used as a filesystem path.
    pub fn remember(&self, root: &Path) -> Result<()> {
        ensure!(valid_name(&self.name), "invalid file name");
        let mut data = Vec::new();
        super::open_regular(&self.path)?
            .take(2097153)
            .read_to_end(&mut data)?;
        if self.png {
            Raster::decode(&data)?;
        } else {
            read_svg(&data)?;
        }
        std::fs::create_dir_all(root)?;
        let ext = if self.png { "png" } else { "svg" };
        let dest = format!("{}.{ext}", self.name);
        for entry in std::fs::read_dir(root)? {
            ensure!(
                entry?.file_name().to_string_lossy().to_lowercase() != dest.to_lowercase(),
                "duplicate file name"
            );
        }
        crate::write::create_atomic(&data, &root.join(dest))
    }
    pub fn load(&self) -> Result<LocalArt> {
        Ok(self.portable()?.0)
    }
    pub(crate) fn portable(&self) -> Result<(LocalArt, Arc<str>)> {
        use base64::Engine;
        let mut bytes = Vec::new();
        let limit = if self.png { 2097152 } else { MAX_ART_BYTES };
        super::open_regular(&self.path)?
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)?;
        let raw = format!(
            "rosoomProduct={};verticalLabelPosition=bottom;verticalAlign=top;html=0;",
            self.key
        );
        if self.png {
            let raster = Raster::decode(&bytes)?;
            let style = inline_art(&raw, "png", raster.data());
            Ok((LocalArt::Png(raster), style))
        } else {
            let tree = read_svg(&bytes)?;
            let style = inline_art(
                &raw,
                "svg+xml",
                &base64::engine::general_purpose::STANDARD.encode(bytes),
            );
            Ok((LocalArt::Svg(tree), style))
        }
    }
}
#[derive(Clone)]
pub enum LocalArt {
    Svg(SvgTree),
    Png(Raster),
}
pub fn local_set(dir: &Path, set: &str) -> Result<Vec<LocalFile>> {
    ensure!(std::fs::symlink_metadata(dir)?.is_dir(), "expected folder");
    let mut icons = Vec::new();
    for (idx, entry) in std::fs::read_dir(dir)?.enumerate() {
        ensure!(idx < 2048, "folder entry limit");
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file()
            || !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("svg") || s.eq_ignore_ascii_case("png"))
        {
            continue;
        }
        icons.push(LocalFile::index(&path, set)?);
    }
    let mut seen = HashSet::new();
    ensure!(
        icons
            .iter()
            .all(|i| seen.insert(format!("{}:{}", i.png, i.name.to_lowercase()))),
        "duplicate file name"
    );
    icons.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(icons)
}
#[test]
fn personal_set() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "rosoom-logos-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&dir)?;
    let file = dir.join("wave.svg");
    std::fs::write(&file,br#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><path d="M1 1L10 10L2 10Z"/></svg>"#)?;
    let icons = local_set(&dir, "sample")?;
    assert_eq!(icons.len(), 1);
    assert!(!icons[0].key.contains('/'));
    assert!(local_set(&dir, "../bad").is_err());
    let mut session = crate::edit::DiagramSession::new_blank(400., 300.)?;
    session.drop_file(0, &icons[0], 12., 16.)?;
    let xml = crate::write::write_drawio(&session)?;
    let mut reopened = crate::edit::DiagramSession::from_drawio(xml.as_bytes())?;
    assert_eq!(reopened.restore_files(&icons)?, 1);
    assert!(crate::write::write_svg(&reopened, 0)?.contains("<path"));
    let saved = dir.join("saved");
    icons[0].remember(&saved)?;
    let mut duplicate = LocalFile::index(&file, "sample")?;
    duplicate.name = "WAVE".into();
    assert!(duplicate.remember(&saved).is_err());
    duplicate.name = "con.test".into();
    assert!(duplicate.remember(&saved).is_err());
    let png_path = dir.join("square.png");
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()?
        .write_image_data(&[43, 18, 255, 128])?;
    std::fs::write(&png_path, bytes)?;
    session.drop_file(0, &LocalFile::index(&png_path, "sample")?, 90., 16.)?;
    let xml = crate::write::write_drawio(&session)?;
    assert!(!xml.contains("mxgraph.local"));
    let reopened = crate::edit::DiagramSession::from_drawio(xml.as_bytes())?;
    assert!(reopened.pages()[0].nodes[0].art.is_some());
    assert!(reopened.pages()[0].nodes[1].picture.is_some());
    let export = crate::write::write_svg(&reopened, 0)?;
    assert!(export.contains("data:image/png;base64,"));
    let reopened = crate::parse(export.as_bytes())?;
    assert!(reopened.external.is_empty());
    let [Item::Svg(tree)] = reopened.pages[0].items.as_slice() else {
        panic!("missing image")
    };
    assert!(
        tree.to_string(&usvg::WriteOptions::default())
            .contains("data:image/png")
    );
    std::fs::remove_file(png_path)?;
    std::fs::remove_file(&file)?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(saved.join("wave.svg"), &file)?;
        assert!(icons[0].load().is_err());
        assert!(icons[0].remember(&dir).is_err());
        std::fs::remove_file(&file)?;
    }
    assert!(local_set(&saved, "sample")?[0].load().is_ok());
    std::fs::remove_file(saved.join("wave.svg"))?;
    std::fs::remove_dir(saved)?;
    std::fs::remove_dir(dir)?;
    Ok(())
}
