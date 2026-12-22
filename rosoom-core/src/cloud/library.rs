// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};

#[derive(Default)]
pub struct Library {
    pub registry: Registry,
    rasters: HashMap<(&'static str, bool), Raster>,
    images: HashMap<&'static str, Arc<str>>,
}
impl Library {
    pub fn lookup_png(&self, style: &str, dark: bool) -> Option<Raster> {
        let (set, key) = product_key(style)?;
        let style = identify(set, key)?.style;
        self.rasters
            .get(&(style, dark))
            .or_else(|| self.rasters.get(&(style, !dark)))
            .cloned()
    }
    fn add_png(
        &mut self,
        p: &'static Product,
        dark: bool,
        bytes: &[u8],
        budget: &mut usize,
    ) -> Result<()> {
        if let std::collections::hash_map::Entry::Vacant(slot) = self.rasters.entry((p.style, dark))
        {
            let raster = Raster::decode(bytes)?;
            let cost = raster.memory();
            ensure!(cost <= *budget, "PNG memory budget");
            *budget -= cost;
            slot.insert(raster);
        }
        Ok(())
    }
    pub fn lookup(&mut self, style: &str) -> Option<SvgTree> {
        self.lookup_variant(style, false)
    }
    pub fn lookup_variant(&mut self, style: &str, dark: bool) -> Option<SvgTree> {
        let (set, key) = product_key(style)?;
        let id = self.images.get(identify(set, key)?.style)?;
        self.registry.preview(id, dark).ok()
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
        let mut library = Self::default();
        let mut pixels = 32 * 1024 * 1024;
        let mut stencils = Vec::new();
        let mut indexed = HashMap::<&str, Icon>::new();
        for i in 0..count {
            ensure!(progress(i, count), "cancelled");
            let mut entry = zip.by_index(i)?;
            ensure!(
                entry.enclosed_name().is_some() && !entry.is_symlink(),
                "invalid path"
            );
            let filename = entry.name()?;
            let Some((stem, ext)) = filename.rsplit('/').next().and_then(|s| s.rsplit_once('.'))
            else {
                continue;
            };
            let ext = ext.to_ascii_lowercase();
            if matches!(ext.as_str(), "xml" | "mxlibrary" | "drawio") && set == "oci" {
                let limit = remaining.min(2 * 1024 * 1024);
                let mut data = Vec::new();
                (&mut entry).take(limit as u64 + 1).read_to_end(&mut data)?;
                ensure!(data.len() <= limit, "stencil budget");
                remaining -= data.len();
                if data.windows(10).any(|w| w == b"<mxlibrary") {
                    stencils.extend(stencil::extract(set, &data, &mut remaining)?);
                }
                continue;
            }
            if !matches!(ext.as_str(), "svg" | "png") {
                continue;
            }
            if stem.starts_with("._") {
                continue;
            }
            let lower = filename.to_ascii_lowercase();
            let is_dark =
                lower.contains("/dark/") || lower.contains("_dark.") || lower.contains("-dark.");
            let stem = stem.strip_prefix("Arch_").unwrap_or(stem);
            let stem = stem
                .trim_end_matches("_64")
                .trim_end_matches("_48")
                .trim_end_matches("_32")
                .trim_end_matches("_16");
            let Some(p) = identify(set, stem) else {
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
                entry.size() <= 262144 && entry.size() <= remaining as u64,
                "icon budget"
            );
            let mut buf = Vec::new();
            (&mut entry).take(262145).read_to_end(&mut buf)?;
            ensure!(
                buf.len() <= 262144 && buf.len() <= remaining,
                "expanded limit"
            );
            remaining -= buf.len();
            if ext == "png" {
                library.add_png(p, is_dark, &buf, &mut pixels)?;
                continue;
            }
            read_svg(&buf)?;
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
                drawio: vec![
                    p.style
                        .split(';')
                        .next()
                        .unwrap_or_default()
                        .trim_start_matches("shape=")
                        .into(),
                ],
            });
            if is_dark {
                icon.dark = Some(Artwork::Bytes(buf.into()));
            } else {
                icon.light = Artwork::Bytes(buf.into());
            }
            library.images.insert(p.style, id);
        }
        for (p, data) in stencils {
            if data.starts_with(b"\x89PNG") {
                library.add_png(p, false, &data, &mut pixels)?;
            } else if let std::collections::hash_map::Entry::Vacant(slot) = indexed.entry(p.style) {
                read_svg(&data)?;
                let id: Arc<str> = format!(
                    "{}.{}",
                    set,
                    p.aliases.split_whitespace().next().unwrap_or_default()
                )
                .into();
                library.images.insert(p.style, id.clone());
                slot.insert(Icon {
                    set: set.into(),
                    id,
                    en: p.name.into(),
                    ar: p.name.into(),
                    keywords: format!("{} {}", p.ar, p.aliases).into(),
                    style: p.style.into(),
                    drawio: vec![p.style.into()],
                    size: (64, 64),
                    light: Artwork::Bytes(data.into()),
                    dark: None,
                });
            }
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
        ensure!(progress(count, count), "cancelled");
        ensure!(
            !library.images.is_empty() || !library.rasters.is_empty(),
            "No supported SVG or PNG icons in this archive"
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
        let mut png = Vec::new();
        let mut enc = png::Encoder::new(&mut png, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.write_header()
            .unwrap()
            .write_image_data(&[1, 2, 3, 255])
            .unwrap();
        let icons = Library::from_zip("aws", &archive("s3.png", &png), |_, _| true).unwrap();
        assert!(icons.lookup_png("shape=mxgraph.aws4.s3;", false).is_some());
        let zip = archive("icons/Arch_Amazon-S3_64.svg", data);
        let mut library = Library::from_zip("aws", &zip, |_, _| true).unwrap();
        assert!(library.lookup("shape=mxgraph.aws3.s3;").is_some());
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
