// SPDX-License-Identifier: MPL-2.0
//! Stencil packs: a small JSON manifest that names one or more Visio stencils
//! with the SHA-256 of each. This module reads, checks and writes manifests and
//! searches what they brought. Files, downloads and digests are the caller's.
use crate::{
    MAX_DOCUMENT_BYTES, MAX_STENCIL_MASTERS, VisioStencil,
    edit::{LinkFault, check_address},
};
use serde_json::{Map, Value, json};
use std::{cmp::Ordering, collections::HashSet, fmt};

const SCHEMA: &str = "rosoom-stencil-pack/1";
/// The largest manifest that is read.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
/// The most stencils in one pack, and the most bytes in all of them.
pub const MAX_PACK_FILES: usize = 64;
pub const MAX_PACK_BYTES: usize = 2 * MAX_DOCUMENT_BYTES;
/// Packs made from files without a manifest have ids that start with this.
const LOCAL: &str = "local.";

/// Why a pack cannot be used. It names no pack, file or address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackFault {
    /// Not a manifest, or one with a value that is not allowed.
    Manifest,
    TooLarge,
    /// A file is not the one that the manifest describes.
    Digest,
    /// A file that the manifest names is not there.
    Missing,
    /// A file is not a stencil that Rosoom can read.
    Stencil,
    /// The pack is older than the installed one.
    Older,
    /// The files changed but the version did not.
    SameVersion,
    /// The update is from another publisher.
    Publisher,
    /// The pack has no address to look for updates at.
    NoUpdates,
    Link(LinkFault),
    Disk,
}

impl PackFault {
    /// A fixed word for the log.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Manifest => "manifest",
            Self::TooLarge => "too-large",
            Self::Digest => "digest",
            Self::Missing => "missing-file",
            Self::Stencil => "stencil",
            Self::Older => "older",
            Self::SameVersion => "same-version",
            Self::Publisher => "publisher",
            Self::NoUpdates => "no-updates",
            Self::Link(fault) => fault.reason(),
            Self::Disk => "disk",
        }
    }
}

impl From<LinkFault> for PackFault {
    fn from(fault: LinkFault) -> Self {
        Self::Link(fault)
    }
}

impl fmt::Display for PackFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for PackFault {}

type Answer<T> = Result<T, PackFault>;

/// Where a stencil of a pack is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackPlace {
    /// A path next to the manifest, with `/` between folders.
    File(String),
    Web(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackEntry {
    pub place: PackPlace,
    /// 64 lower-case hexadecimal digits.
    pub sha256: String,
    pub masters: usize,
    /// Empty uses the file name.
    pub title: String,
    pub tags: Vec<String>,
}

impl PackEntry {
    /// The name to show for this stencil.
    pub fn name(&self) -> &str {
        if !self.title.is_empty() {
            return &self.title;
        }
        let (PackPlace::File(place) | PackPlace::Web(place)) = &self.place;
        let file = place.split('?').next().unwrap_or_default();
        let file = file.rsplit('/').next().unwrap_or_default();
        file.rsplit_once('.').map_or(file, |(name, _)| name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackManifest {
    pub id: String,
    pub title_en: String,
    pub title_ar: String,
    /// One to four numbers with dots between them.
    pub version: String,
    pub publisher: String,
    /// The address of this manifest's newest version.
    pub updates: Option<String>,
    pub tags: Vec<String>,
    pub entries: Vec<PackEntry>,
}

fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
        && !id.starts_with(['.', '-'])
        && !id.ends_with(['.', '-'])
        && !id.contains("..")
        && !is_device(id)
}

/// Windows gives these names to devices, with any ending.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end().to_ascii_lowercase();
    matches!(&*stem, "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.as_bytes()[3].is_ascii_digit())
}

fn numbers(version: &str) -> Option<[u32; 4]> {
    let mut out = [0; 4];
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() > out.len() {
        return None;
    }
    for (out, part) in out.iter_mut().zip(parts) {
        let digits = (1..=9).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
        *out = digits.then(|| part.parse().ok()).flatten()?;
    }
    Some(out)
}

fn is_stencil_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".vssx") || name.ends_with(".vssm")
}

/// A path that stays next to the manifest on every system.
fn is_inside(path: &str) -> bool {
    path.len() <= 255
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with(['.', ' '])
                && !part
                    .chars()
                    .any(|c| c.is_control() || "\\:*?\"<>|".contains(c))
                && !is_device(part)
        })
}

fn is_line(text: &str, most: usize) -> bool {
    text.chars().count() <= most && !text.chars().any(char::is_control)
}

fn line(value: Option<&Value>, most: usize) -> Answer<String> {
    match value {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(text)) if is_line(text, most) => Ok(text.trim().to_owned()),
        Some(_) => Err(PackFault::Manifest),
    }
}

fn tags(value: Option<&Value>) -> Answer<Vec<String>> {
    let Some(value) = value else {
        return Ok(vec![]);
    };
    let list = value.as_array().ok_or(PackFault::Manifest)?;
    let tags = list
        .iter()
        .map(|tag| line(Some(tag), 64))
        .collect::<Answer<Vec<_>>>()?;
    if tags.len() > 32 || tags.iter().any(String::is_empty) {
        return Err(PackFault::Manifest);
    }
    Ok(tags)
}

impl PackManifest {
    pub fn read(bytes: &[u8]) -> Answer<Self> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(PackFault::TooLarge);
        }
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let value: Value = serde_json::from_slice(bytes).map_err(|_| PackFault::Manifest)?;
        if value.get("schema").and_then(Value::as_str) != Some(SCHEMA) {
            return Err(PackFault::Manifest);
        }
        let title = value.get("title");
        let entries = value.get("entries").and_then(Value::as_array);
        let pack = Self {
            id: line(value.get("id"), 64)?,
            title_en: line(title.and_then(|title| title.get("en")), 128)?,
            title_ar: line(title.and_then(|title| title.get("ar")), 128)?,
            version: line(value.get("version"), 40)?,
            publisher: line(value.get("publisher"), 128)?,
            updates: value
                .get("updates")
                .map(|address| {
                    let address = address.as_str().ok_or(PackFault::Manifest)?;
                    check_address(address).map_err(|_| PackFault::Manifest)
                })
                .transpose()?,
            tags: tags(value.get("tags"))?,
            entries: entries
                .ok_or(PackFault::Manifest)?
                .iter()
                .take(MAX_PACK_FILES + 1)
                .map(read_entry)
                .collect::<Answer<_>>()?,
        };
        pack.check()?;
        Ok(pack)
    }

    /// Whether every value is one that [`PackManifest::read`] accepts.
    pub fn check(&self) -> Answer<()> {
        let titled = !self.title_en.is_empty() || !self.title_ar.is_empty();
        let named = !self.publisher.is_empty() || self.is_local();
        let mut places = HashSet::new();
        let mut digests = HashSet::new();
        let good = |entry: &PackEntry| {
            let place = match &entry.place {
                PackPlace::File(path) => is_inside(path) && is_stencil_name(path),
                PackPlace::Web(address) => {
                    check_address(address).is_ok_and(|checked| checked == *address)
                        && is_stencil_name(address.split('?').next().unwrap_or_default())
                }
            };
            let digest = entry.sha256.len() == 64
                && entry
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            place && digest && entry.masters > 0
        };
        let fine = is_id(&self.id)
            && titled
            && named
            && numbers(&self.version).is_some()
            && !self.entries.is_empty()
            && self.entries.iter().all(good)
            && self.entries.iter().all(|entry| {
                let (PackPlace::File(place) | PackPlace::Web(place)) = &entry.place;
                places.insert(place.to_lowercase()) && digests.insert(&entry.sha256)
            });
        if !fine {
            return Err(PackFault::Manifest);
        }
        let masters = self
            .entries
            .iter()
            .fold(0usize, |sum, entry| sum.saturating_add(entry.masters));
        if self.entries.len() > MAX_PACK_FILES || masters > MAX_STENCIL_MASTERS {
            return Err(PackFault::TooLarge);
        }
        Ok(())
    }

    /// The same manifest always gives the same bytes.
    pub fn write(&self) -> Vec<u8> {
        let entries: Vec<Value> = self
            .entries
            .iter()
            .map(|entry| {
                let mut out = Map::new();
                let (name, place) = match &entry.place {
                    PackPlace::File(path) => ("file", path),
                    PackPlace::Web(address) => ("url", address),
                };
                out.insert(name.into(), json!(place));
                out.insert("sha256".into(), json!(entry.sha256));
                out.insert("masters".into(), json!(entry.masters));
                if !entry.title.is_empty() {
                    out.insert("title".into(), json!(entry.title));
                }
                out.insert("tags".into(), json!(entry.tags));
                Value::Object(out)
            })
            .collect();
        let mut out = json!({
            "schema": SCHEMA,
            "id": self.id,
            "title": { "en": self.title_en, "ar": self.title_ar },
            "version": self.version,
            "publisher": self.publisher,
            "tags": self.tags,
            "entries": entries,
        });
        if let Some(address) = &self.updates {
            out["updates"] = json!(address);
        }
        let mut text = format!("{out:#}");
        text.push('\n');
        text.into_bytes()
    }

    /// The id for files that came without a manifest.
    pub fn local_id(digest: &str) -> String {
        let digest: String = digest.chars().take(16).collect();
        format!("{LOCAL}{digest}")
    }

    /// Whether Rosoom made this manifest for files on this computer.
    pub fn is_local(&self) -> bool {
        self.id.starts_with(LOCAL)
    }

    pub fn title(&self, rtl: bool) -> &str {
        let (first, other) = if rtl {
            (&self.title_ar, &self.title_en)
        } else {
            (&self.title_en, &self.title_ar)
        };
        if first.is_empty() { other } else { first }
    }

    pub fn masters(&self) -> usize {
        self.entries.iter().map(|entry| entry.masters).sum()
    }

    fn digests(&self) -> HashSet<&str> {
        self.entries.iter().map(|entry| &*entry.sha256).collect()
    }

    /// The version after this one, for packs that Rosoom numbers.
    pub fn next_version(&self) -> String {
        let first = numbers(&self.version).map_or(0, |numbers| numbers[0]);
        first.saturating_add(1).to_string()
    }

    /// Whether this pack can take the place of `installed`, and whether it brings
    /// anything new.
    pub fn replaces(&self, installed: &Self) -> Answer<bool> {
        if self.publisher != installed.publisher {
            return Err(PackFault::Publisher);
        }
        match numbers(&self.version).cmp(&numbers(&installed.version)) {
            Ordering::Less => Err(PackFault::Older),
            Ordering::Greater => Ok(true),
            Ordering::Equal if self.digests() == installed.digests() => Ok(false),
            Ordering::Equal => Err(PackFault::SameVersion),
        }
    }
}

fn read_entry(value: &Value) -> Answer<PackEntry> {
    let place = match (value.get("file"), value.get("url")) {
        (Some(file), None) => PackPlace::File(line(Some(file), 255)?),
        (None, Some(address)) => {
            let address = address.as_str().ok_or(PackFault::Manifest)?;
            PackPlace::Web(check_address(address).map_err(|_| PackFault::Manifest)?)
        }
        _ => return Err(PackFault::Manifest),
    };
    Ok(PackEntry {
        place,
        sha256: line(value.get("sha256"), 64)?.to_ascii_lowercase(),
        masters: value
            .get("masters")
            .and_then(Value::as_u64)
            .and_then(|count| usize::try_from(count).ok())
            .ok_or(PackFault::Manifest)?,
        title: line(value.get("title"), 128)?,
        tags: tags(value.get("tags"))?,
    })
}

/// Words of many stencils, made ready once so that each search is quick.
#[derive(Clone, Debug, Default)]
pub struct MasterIndex(Vec<(usize, usize, String)>);

impl MasterIndex {
    /// Add a stencil under a number of the caller's. `words` are found for all of
    /// its masters, such as the titles and tags of its pack.
    pub fn add(&mut self, stencil: usize, words: &[&str], from: &VisioStencil) {
        let group = words
            .iter()
            .chain(&[&*from.name])
            .map(|text| crate::panel::normalize(text))
            .collect::<Vec<_>>()
            .join("\n");
        self.0
            .extend(from.masters.iter().enumerate().map(|(at, m)| {
                let mut text = group.clone();
                for part in [&m.name, &m.universal, &m.prompt] {
                    text.push('\n');
                    text.push_str(&crate::panel::normalize(part));
                }
                (stencil, at, text)
            }));
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Each stencil and master that has all the words of `query`, in order.
    pub fn search(&self, query: &str) -> Vec<(usize, usize)> {
        let query = crate::panel::normalize(query);
        let words: Vec<&str> = query.split_whitespace().collect();
        self.0
            .iter()
            .filter(|(_, _, text)| words.iter().all(|word| text.contains(*word)))
            .map(|(stencil, master, _)| (*stencil, *master))
            .collect()
    }
}
