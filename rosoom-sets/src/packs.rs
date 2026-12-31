// SPDX-License-Identifier: MPL-2.0
//! Stencil packs on disk. A file is used only when its SHA-256 is the one in the
//! manifest: before it is installed, and again each time it is read.
use rosoom_core::{
    MAX_DOCUMENT_BYTES, MAX_STENCIL_MASTERS, VisioStencil,
    edit::{Fetch, fetch_file, join_address},
    packs::{
        MAX_MANIFEST_BYTES, MAX_PACK_BYTES, MAX_PACK_FILES, PackEntry, PackFault, PackManifest,
        PackPlace,
    },
    read_visio_stencil,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MANIFEST: &str = "pack.json";
const OFF: &str = "off";

type Answer<T> = Result<T, PackFault>;

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn disk(_: std::io::Error) -> PackFault {
    PackFault::Disk
}

fn read_file(path: &Path, most: usize) -> Answer<Vec<u8>> {
    let about = fs::symlink_metadata(path).map_err(|_| PackFault::Missing)?;
    if !about.is_file() {
        return Err(PackFault::Missing);
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|_| PackFault::Missing)?
        .take(most as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(disk)?;
    if bytes.len() > most {
        return Err(PackFault::TooLarge);
    }
    Ok(bytes)
}

/// A pack whose files were all read and checked, but not installed.
#[derive(Debug)]
pub struct Package {
    manifest: PackManifest,
    files: Vec<Vec<u8>>,
    stencils: Vec<VisioStencil>,
}

fn stencils(manifest: &PackManifest, files: &[Vec<u8>]) -> Answer<Vec<VisioStencil>> {
    let mut masters = 0;
    let mut out = Vec::new();
    for (entry, bytes) in manifest.entries.iter().zip(files) {
        if digest(bytes) != entry.sha256 {
            return Err(PackFault::Digest);
        }
        // Macros are noticed here. They are never run, and only the drawings of
        // the masters are kept from here on.
        let stencil = read_visio_stencil(entry.name(), bytes).map_err(|_| PackFault::Stencil)?;
        if stencil.masters.is_empty() {
            return Err(PackFault::Stencil);
        }
        masters += stencil.masters.len();
        if masters > MAX_STENCIL_MASTERS {
            return Err(PackFault::TooLarge);
        }
        // The count in the manifest decides whether there is room for the pack.
        if stencil.masters.len() > entry.masters {
            return Err(PackFault::Manifest);
        }
        out.push(stencil);
    }
    Ok(out)
}

impl Package {
    fn new(
        manifest: PackManifest,
        mut read: impl FnMut(&PackEntry, usize) -> Answer<Vec<u8>>,
    ) -> Answer<Self> {
        // This id is for packs that Rosoom makes itself.
        if manifest.is_local() {
            return Err(PackFault::Manifest);
        }
        let mut left = MAX_PACK_BYTES;
        let mut files = Vec::new();
        for entry in &manifest.entries {
            let bytes = read(entry, left.min(MAX_DOCUMENT_BYTES))?;
            if digest(&bytes) != entry.sha256 {
                return Err(PackFault::Digest);
            }
            left = left.saturating_sub(bytes.len());
            files.push(bytes);
        }
        Ok(Self {
            stencils: stencils(&manifest, &files)?,
            manifest,
            files,
        })
    }

    pub fn manifest(&self) -> &PackManifest {
        &self.manifest
    }

    /// A pack from its manifest file, with the stencils next to it.
    pub fn from_manifest(path: &Path, fetch: &dyn Fetch) -> Answer<Self> {
        let manifest = PackManifest::read(&read_file(path, MAX_MANIFEST_BYTES)?)?;
        let folder = path.parent().unwrap_or(Path::new("."));
        let folder = folder.canonicalize().map_err(disk)?;
        Self::new(manifest, |entry, most| match &entry.place {
            PackPlace::File(name) => {
                let path = folder.join(name);
                let real = path.canonicalize().map_err(|_| PackFault::Missing)?;
                // A link in the folder must not lead out of it.
                if !real.starts_with(&folder) {
                    return Err(PackFault::Missing);
                }
                read_file(&real, most)
            }
            PackPlace::Web(address) => Ok(fetch_file(address, most, fetch)?.1),
        })
    }

    /// A pack from the address of its manifest.
    pub fn from_web(address: &str, fetch: &dyn Fetch) -> Answer<Self> {
        let (at, bytes) = fetch_file(address, MAX_MANIFEST_BYTES, fetch)?;
        Self::new(PackManifest::read(&bytes)?, |entry, most| {
            let address = match &entry.place {
                PackPlace::File(name) => join_address(&at, &escape(name))?,
                PackPlace::Web(address) => address.clone(),
            };
            Ok(fetch_file(&address, most, fetch)?.1)
        })
    }

    /// The pack in a folder, or one made of all the stencils in it.
    pub fn from_folder(folder: &Path, fetch: &dyn Fetch) -> Answer<Self> {
        let manifest = folder.join(MANIFEST);
        if manifest.is_file() {
            return Self::from_manifest(&manifest, fetch);
        }
        let mut files = Vec::new();
        for item in fs::read_dir(folder).map_err(|_| PackFault::Missing)? {
            let path = item.map_err(disk)?.path();
            if is_stencil(&path) && path.is_file() {
                files.push(path);
            }
            if files.len() > MAX_PACK_FILES {
                return Err(PackFault::TooLarge);
            }
        }
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        Self::local(&name, files)
    }

    /// The pack that was picked: a manifest, or one or more stencils.
    pub fn from_files(files: &[PathBuf], fetch: &dyn Fetch) -> Answer<Self> {
        match files {
            [one] if !is_stencil(one) => Self::from_manifest(one, fetch),
            [first, ..] if files.iter().all(|path| is_stencil(path)) => {
                let name = first.file_stem().unwrap_or_default().to_string_lossy();
                Self::local(&name, files.to_vec())
            }
            _ => Err(PackFault::Manifest),
        }
    }

    /// Make a manifest for stencils that came without one. The same name gives
    /// the same id, so that adding them again replaces the pack.
    fn local(name: &str, mut paths: Vec<PathBuf>) -> Answer<Self> {
        if paths.is_empty() {
            return Err(PackFault::Missing);
        }
        if paths.len() > MAX_PACK_FILES {
            return Err(PackFault::TooLarge);
        }
        paths.sort();
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect::<String>()
            .trim()
            .to_owned();
        let name = if name.is_empty() { "Stencils" } else { &name };
        let mut left = MAX_PACK_BYTES;
        let mut entries: Vec<PackEntry> = Vec::new();
        let (mut files, mut found) = (Vec::new(), Vec::new());
        for path in &paths {
            let bytes = read_file(path, left.min(MAX_DOCUMENT_BYTES))?;
            let sha256 = digest(&bytes);
            // The same stencil twice is only wanted once.
            if entries.iter().any(|entry| entry.sha256 == sha256) {
                continue;
            }
            left = left.saturating_sub(bytes.len());
            let title = path.file_stem().unwrap_or_default().to_string_lossy();
            let title: String = title
                .chars()
                .filter(|c| !c.is_control())
                .take(100)
                .collect();
            let stencil = read_visio_stencil(&title, &bytes).map_err(|_| PackFault::Stencil)?;
            if stencil.masters.is_empty() {
                return Err(PackFault::Stencil);
            }
            entries.push(PackEntry {
                place: PackPlace::File(format!("stencil-{}.vssx", entries.len() + 1)),
                sha256,
                masters: stencil.masters.len(),
                title: title.trim().to_owned(),
                tags: vec![],
            });
            files.push(bytes);
            found.push(stencil);
        }
        let manifest = PackManifest {
            id: PackManifest::local_id(&digest(name.as_bytes())),
            title_en: name.to_owned(),
            title_ar: String::new(),
            version: "1".into(),
            publisher: String::new(),
            updates: None,
            tags: vec![],
            entries,
        };
        manifest.check()?;
        Ok(Self {
            manifest,
            files,
            stencils: found,
        })
    }
}

fn is_stencil(path: &Path) -> bool {
    path.extension().is_some_and(|ending| {
        ending.eq_ignore_ascii_case("vssx") || ending.eq_ignore_ascii_case("vssm")
    })
}

/// A file name as part of an address. The rest is escaped with the address.
fn escape(name: &str) -> String {
    name.replace('%', "%25").replace('#', "%23")
}

/// A pack that is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub manifest: PackManifest,
    pub enabled: bool,
}

/// A newer version of an installed pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub manifest: PackManifest,
    pub address: String,
}

/// The folder with all installed packs.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder of one pack. The id is checked, so it stays under the root.
    fn folder(&self, id: &str) -> Answer<PathBuf> {
        let good = !id.is_empty()
            && !id.starts_with('.')
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'));
        good.then(|| self.root.join(id)).ok_or(PackFault::Manifest)
    }

    /// Where a pack waits while a new version takes its place.
    fn aside(&self, id: &str) -> PathBuf {
        self.root.join(format!(".{id}.old"))
    }

    /// Bring back packs that a crash left aside in the middle of an update, and
    /// take away what an update that worked left there.
    fn recover(&self) {
        for item in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let name = item.file_name();
            let id = name
                .to_str()
                .and_then(|name| name.strip_prefix('.')?.strip_suffix(".old"));
            let Some((id, folder)) = id.and_then(|id| Some((id, self.folder(id).ok()?))) else {
                continue;
            };
            let aside = item.path();
            if self.installed(id).is_ok() {
                let _ = fs::remove_dir_all(aside);
            } else if !folder.exists()
                || (manifest_in(&aside, id).is_ok() && fs::remove_dir_all(&folder).is_ok())
            {
                let _ = fs::rename(aside, folder);
            }
        }
    }

    fn installed(&self, id: &str) -> Answer<Installed> {
        let folder = self.folder(id)?;
        Ok(Installed {
            manifest: manifest_in(&folder, id)?,
            enabled: !folder.join(OFF).exists(),
        })
    }

    /// Every pack, ordered by id. Folders that hold no pack are left out.
    pub fn list(&self) -> Vec<Installed> {
        self.recover();
        let mut packs: Vec<Installed> = fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|item| self.installed(item.file_name().to_str()?).ok())
            .collect();
        packs.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        packs
    }

    /// Install a checked pack or put it in the place of an older one. When this
    /// fails, the pack that was there stays.
    pub fn install(&self, mut package: Package) -> Answer<(Installed, Vec<VisioStencil>)> {
        self.recover();
        let id = package.manifest.id.clone();
        let folder = self.folder(&id)?;
        let before = self.installed(&id).ok();
        if let Some(before) = &before {
            if package.manifest.is_local() {
                package.manifest.version = before.manifest.version.clone();
                if package.manifest.replaces(&before.manifest) == Err(PackFault::SameVersion) {
                    package.manifest.version = before.manifest.next_version();
                }
            }
            // The same version is written again, which repairs damaged files.
            package.manifest.replaces(&before.manifest)?;
        }
        // It is written with more space than it may have come with. Find out now
        // whether it can be read again, and not when the old pack is gone.
        let manifest = package.manifest.write();
        PackManifest::read(&manifest)?;
        fs::create_dir_all(&self.root).map_err(disk)?;
        let staged = tempfolder(&self.root, &id)?;
        let written = (|| -> std::io::Result<()> {
            for (entry, bytes) in package.manifest.entries.iter().zip(&package.files) {
                fs::write(staged.join(&entry.sha256), bytes)?;
            }
            if before.as_ref().is_some_and(|before| !before.enabled) {
                fs::write(staged.join(OFF), [])?;
            }
            fs::write(staged.join(MANIFEST), &manifest)
        })();
        let installed = written
            .map_err(disk)
            .and_then(|()| manifest_in(&staged, &id))
            .and_then(|_| self.swap(&id, &staged, &folder));
        if installed.is_err() {
            let _ = fs::remove_dir_all(&staged);
        }
        Ok((installed?, package.stencils))
    }

    /// Put a finished pack in its place. The one that was there is only deleted
    /// after the new one was read from that place, and comes back if it was not.
    fn swap(&self, id: &str, staged: &Path, folder: &Path) -> Answer<Installed> {
        let aside = self.aside(id);
        let had = folder.exists();
        if had {
            if aside.exists() {
                fs::remove_dir_all(&aside).map_err(disk)?;
            }
            fs::rename(folder, &aside).map_err(disk)?;
        }
        // Without a pack aside, what is in the folder is all there is.
        let bring_back = || match had && aside.exists() {
            true => fs::rename(&aside, folder).map_err(disk),
            false => Ok(()),
        };
        if let Err(error) = fs::rename(staged, folder) {
            bring_back()?;
            return Err(disk(error));
        }
        let installed = self.installed(id);
        if installed.is_ok() {
            if had {
                let _ = fs::remove_dir_all(&aside);
            }
        } else if !had || aside.exists() {
            fs::remove_dir_all(folder).map_err(disk)?;
            bring_back()?;
        }
        installed
    }

    /// Read the stencils of a pack, after checking each file again.
    pub fn load(&self, id: &str) -> Answer<Vec<VisioStencil>> {
        let folder = self.folder(id)?;
        let manifest = self.installed(id)?.manifest;
        let mut left = MAX_PACK_BYTES;
        let mut files = Vec::new();
        for entry in &manifest.entries {
            let path = folder.join(&entry.sha256);
            let bytes = read_file(&path, left.min(MAX_DOCUMENT_BYTES))?;
            left = left.saturating_sub(bytes.len());
            files.push(bytes);
        }
        stencils(&manifest, &files)
    }

    pub fn set_enabled(&self, id: &str, on: bool) -> Answer<()> {
        self.installed(id)?;
        let mark = self.folder(id)?.join(OFF);
        match (on, mark.exists()) {
            (true, true) => fs::remove_file(mark).map_err(disk),
            (false, false) => fs::write(mark, []).map_err(disk),
            _ => Ok(()),
        }
    }

    pub fn remove(&self, id: &str) -> Answer<()> {
        let folder = self.folder(id)?;
        if !folder.join(MANIFEST).is_file() {
            return Err(PackFault::Missing);
        }
        fs::remove_dir_all(folder).map_err(disk)
    }

    /// Ask the pack's own address whether there is a newer version. Nothing is
    /// installed.
    pub fn check_update(&self, id: &str, fetch: &dyn Fetch) -> Answer<Option<Update>> {
        let installed = self.installed(id)?.manifest;
        let address = installed.updates.clone().ok_or(PackFault::NoUpdates)?;
        let (_, bytes) = fetch_file(&address, MAX_MANIFEST_BYTES, fetch)?;
        let manifest = PackManifest::read(&bytes)?;
        if manifest.id != id {
            return Err(PackFault::Manifest);
        }
        Ok(manifest
            .replaces(&installed)?
            .then_some(Update { manifest, address }))
    }

    /// Get and install the newest version of a pack.
    pub fn update(&self, id: &str, fetch: &dyn Fetch) -> Answer<(Installed, Vec<VisioStencil>)> {
        let address = self.installed(id)?.manifest.updates;
        let package = Package::from_web(&address.ok_or(PackFault::NoUpdates)?, fetch)?;
        if package.manifest.id != id {
            return Err(PackFault::Manifest);
        }
        self.install(package)
    }
}

/// The manifest of the pack `id` in this folder.
fn manifest_in(folder: &Path, id: &str) -> Answer<PackManifest> {
    let manifest = PackManifest::read(&read_file(&folder.join(MANIFEST), MAX_MANIFEST_BYTES)?)?;
    if manifest.id != id {
        return Err(PackFault::Manifest);
    }
    Ok(manifest)
}

/// A new empty folder that no other copy of Rosoom uses.
fn tempfolder(root: &Path, id: &str) -> Answer<PathBuf> {
    for at in 0..100 {
        let path = root.join(format!(".{id}.{}-{at}.new", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(disk(error)),
        }
    }
    Err(PackFault::Disk)
}
