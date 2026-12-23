// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};

#[derive(Default)]
pub struct Library {
    pub registry: Registry,
    provider: String,
    /// Products without a faithfully renderable variant in this archive.
    pub unsupported: std::collections::BTreeSet<&'static str>,
    images: HashMap<&'static str, Arc<str>>,
}
impl Library {
    /// Display beside the service in the panel, never in the saved drawing.
    pub fn missing_label(&self, style: &str, ar: bool) -> Option<String> {
        let (set, key) = product_key(style)?;
        if set != self.provider
            || identify(set, key).is_some_and(|p| self.images.contains_key(p.style))
        {
            return None;
        }
        let name = display_name(style)?;
        Some(if ar {
            format!("{name} · غير متوفر في هذه المجموعة")
        } else {
            format!("{name} · not in this set")
        })
    }
    pub fn lookup(&mut self, style: &str) -> Option<SvgTree> {
        self.lookup_variant(style, false)
    }
    pub fn lookup_variant(&mut self, style: &str, dark: bool) -> Option<SvgTree> {
        let (set, key) = product_key(style)?;
        let id = self.images.get(identify(set, key)?.style)?;
        self.registry.preview(id, dark).ok()
    }
    pub(crate) fn artwork(&self, style: &str, dark: bool) -> Option<&Artwork> {
        let (set, key) = product_key(style)?;
        let icon = self
            .registry
            .icons
            .get(self.images.get(identify(set, key)?.style)?)?;
        Some(if dark {
            icon.dark.as_ref().unwrap_or(&icon.light)
        } else {
            &icon.light
        })
    }
    /// Decode known filenames in memory. Never write archive member paths.
    pub fn from_zip(
        set: &str,
        bytes: &[u8],
        mut progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<Self> {
        ensure!(bytes.len() <= 128 * 1024 * 1024, "archive size limit");
        ensure!(
            matches!(set, "aws" | "azure" | "gcp" | "oci" | "cisco" | "microsoft"),
            "unsupported official set"
        );
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
        let count = zip.len();
        ensure!(count <= 20000, "entry limit");
        let mut remaining = 16 * 1024 * 1024usize;
        let mut library = Self {
            provider: set.into(),
            ..Default::default()
        };
        let mut indexed = HashMap::<&str, Icon>::new();
        let mut entries = Vec::with_capacity(count);
        for i in 0..count {
            ensure!(progress(i, count * 2), "cancelled");
            let entry = zip.by_index(i)?;
            let name = entry.name()?;
            ensure!(
                !name.starts_with('/')
                    && !name.contains([':', '\\', '\0'])
                    && !name.split('/').any(|p| matches!(p, "." | ".."))
                    && !entry.is_symlink(),
                "invalid path"
            );
            let filename = name.to_ascii_lowercase();
            let rank = filename
                .strip_suffix(".svg")
                .and_then(|path| path.rsplit('/').next())
                .and_then(|stem| {
                    stem.rsplit(['_', '-']).find_map(|part| match part {
                        "16" | "24" | "32" | "48" | "64" | "96" | "128" | "256" | "512"
                        | "1024" => part.parse::<u16>().ok(),
                        _ => None,
                    })
                })
                .unwrap_or(u16::MAX);
            entries.push((std::cmp::Reverse(rank), filename, name.to_string(), i));
        }
        entries.sort_unstable();
        for (position, (_, filename, _, i)) in entries.into_iter().enumerate() {
            ensure!(progress(count + position, count * 2), "cancelled");
            let mut entry = zip.by_index(i)?;
            let Some(stem) = filename
                .rsplit('/')
                .next()
                .and_then(|s| s.strip_suffix(".svg"))
            else {
                continue;
            };
            if stem.starts_with("._") {
                continue;
            }
            let is_dark = filename
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|s| s == "dark");
            let stem = stem.strip_prefix("arch_").unwrap_or(stem);
            let mut parts = stem
                .split(['_', '-', ' ', '.'])
                .filter(|s| !matches!(*s, "dark" | "light"))
                .collect::<Vec<_>>();
            if matches!(
                parts.last(),
                Some(&("16" | "24" | "32" | "48" | "64" | "96" | "128" | "256" | "512" | "1024"))
            ) {
                parts.pop();
            }
            let Some(p) = identify(set, &parts.join("_")) else {
                continue;
            };
            if indexed.get(p.style).is_some_and(|i| {
                if is_dark {
                    i.dark.is_some()
                } else {
                    matches!(&i.light,Artwork::Bytes(b) if !b.is_empty())
                }
            }) {
                continue;
            }
            ensure!(
                entry.size() <= MAX_ART_BYTES as u64 && entry.size() <= remaining as u64,
                "icon budget"
            );
            let mut buf = Vec::new();
            (&mut entry)
                .take(MAX_ART_BYTES.min(remaining) as u64 + 1)
                .read_to_end(&mut buf)?;
            ensure!(
                buf.len() <= MAX_ART_BYTES && buf.len() <= remaining,
                "expanded limit"
            );
            remaining -= buf.len();
            if read_svg(&buf).is_err() {
                if !indexed.contains_key(p.style) {
                    library.unsupported.insert(p.name);
                }
                continue;
            }
            library.unsupported.remove(p.name);
            let id: Arc<str> = format!(
                "{}.{}",
                set,
                p.aliases.split_whitespace().next().unwrap_or("")
            )
            .into();
            let icon = indexed.entry(p.style).or_insert_with(|| Icon {
                set: set.into(),
                id: id.clone(),
                en: p.name.into(),
                ar: p.name.into(),
                keywords: format!("{} {}", p.aliases, p.ar).into(),
                size: (64, 64),
                light: Artwork::Bytes(Arc::from([])),
                dark: None,
                style: p.style.into(),
                drawio: vec![],
            });
            if is_dark {
                icon.dark = Some(Artwork::Bytes(buf.into()));
            } else {
                icon.light = Artwork::Bytes(buf.into());
            }
            library.images.insert(p.style, id);
        }
        for mut i in indexed.into_values() {
            if matches!(&i.light,Artwork::Bytes(b) if b.is_empty()) {
                i.light = i
                    .dark
                    .take()
                    .ok_or_else(|| anyhow::anyhow!("missing artwork"))?;
            }
            library.registry.add(vec![i])?;
        }
        ensure!(progress(count * 2, count * 2), "cancelled");
        ensure!(
            !library.images.is_empty(),
            "No supported SVG icons in this archive"
        );
        Ok(library)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn archive(name: &str, data: &[u8]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        w.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(data).unwrap();
        w.finish().unwrap().into_inner()
    }
    #[test]
    fn local_archive() {
        let data=br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16"/></svg>"#;
        let zip = archive("icons/Arch_Amazon-S3_64.svg", data);
        let mut library = Library::from_zip("aws", &zip, |_, _| true).unwrap();
        assert!(library.lookup("shape=mxgraph.aws3.s3;").is_some());
        assert_eq!(library.missing_label("shape=mxgraph.aws3.s3;", false), None);
        assert_eq!(
            library
                .missing_label("shape=mxgraph.aws4.rds;", false)
                .as_deref(),
            Some("Amazon RDS · not in this set")
        );
        assert!(
            library
                .missing_label("shape=mxgraph.aws4.future;", true)
                .unwrap()
                .contains("غير متوفر")
        );
        assert!(Library::from_zip("aws", &zip, |_, _| false).is_err());
        for bad in [
            archive("../s3.svg", data),
            archive("s3.svg", &vec![0; 262145]),
            archive("s3.svg", b"<svg><script/></svg>"),
        ] {
            assert!(Library::from_zip("aws", &bad, |_, _| true).is_err())
        }
        assert!(read_svg(br#"<svg onload="x"/>"#).is_err());
    }
}
