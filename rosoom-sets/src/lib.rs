// SPDX-License-Identifier: MPL-2.0
//! Desktop-only actions. A viewer neither calls these functions nor resolves a URL.
use anyhow::{Context, Result, ensure};
use rosoom_core::cloud::Library;
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path, time::Duration};

pub struct Source {
    pub maker: &'static str,
    pub id: &'static str,
    pub terms: &'static str,
    pub sentence: &'static str,
    pub version: &'static str,
    // None means the maker requires a visit to its own page.
    pub archive: Option<&'static str>,
}
impl Source {
    pub fn attribution(&self, ar: bool) -> String {
        let (en, arabic) = match self.id {
            "aws" => ("Amazon", "Amazon"),
            "azure" | "microsoft" => ("Microsoft", "مايكروسوفت"),
            "gcp" => ("Google", "جوجل"),
            "oci" => ("Oracle", "أوراكل"),
            "cisco" => ("Cisco", "سيسكو"),
            _ => (self.maker, self.maker),
        };
        if ar {
            format!("من شروط {arabic}")
        } else {
            format!("From {en}’s terms")
        }
    }
}
pub static SOURCES: &[Source] = &[
    Source {
        id: "aws",
        maker: "Amazon Web Services",
        terms: "https://aws.amazon.com/architecture/icons/",
        sentence: "We allow customers and partners to use these toolkits and assets to create architecture diagrams.",
        version: "2026-07-31",
        archive: Some(
            "https://d1.awsstatic.com/onedam/marketing-channels/website/public/shared/architecture-icon-release/Icon-package_07312026.5846e92413caa21490223536cc97f1269e44fa92.zip",
        ),
    },
    Source {
        id: "azure",
        maker: "Microsoft Azure",
        terms: "https://learn.microsoft.com/en-us/azure/architecture/icons/",
        sentence: "Microsoft permits the use of these icons in architectural diagrams, training materials, or documentation.",
        version: "2026-12-22",
        archive: None,
    },
    Source {
        id: "gcp",
        maker: "Google Cloud",
        terms: "https://cloud.google.com/icons",
        sentence: "Here you can find the Google Cloud product icons you need for your diagrams, technical documentation, and more.",
        version: "2025",
        archive: Some("https://services.google.com/fh/files/misc/core-products-icons.zip"),
    },
    Source {
        id: "microsoft",
        maker: "Microsoft 365",
        terms: "https://learn.microsoft.com/en-us/previous-versions/microsoft-365/solutions/architecture-icons-templates",
        sentence: "Microsoft permits the use of these icons in architectural diagrams, training materials, or documentation.",
        version: "archived",
        archive: None,
    },
    Source {
        id: "oci",
        maker: "Oracle Cloud Infrastructure",
        terms: "https://docs.oracle.com/en-us/iaas/Content/General/Reference/graphicsfordiagrams.htm",
        sentence: "Use these assets to draw custom architecture diagrams for your OCI implementation.",
        version: "2026-12-22",
        archive: Some(
            "https://docs.oracle.com/iaas/Content/Resources/Assets/OCI-Style-Guide-for-Drawio.zip",
        ),
    },
    Source {
        id: "cisco",
        maker: "Cisco",
        terms: "https://www.cisco.com/c/en/us/about/brand-center/network-topology-icons.html",
        sentence: "You may use them freely, but you may not alter them.",
        version: "2026-12-22",
        archive: None,
    },
];
pub const LIMIT: usize = 128_000_000;
pub enum Action<'a> {
    AgreeAndDownload,
    UseDownloadedFile(&'a Path),
}
pub enum Progress {
    Reading(usize),
    Inspecting(usize, usize),
}
pub struct Candidate {
    pub library: Library,
    fingerprint: String,
    bytes: Vec<u8>,
    source: &'static Source,
}
fn read(mut reader: impl Read, mut progress: impl FnMut(Progress) -> bool) -> Result<Vec<u8>> {
    let mut buf = [0; 32768];
    let mut bytes = Vec::new();
    loop {
        ensure!(progress(Progress::Reading(bytes.len())), "cancelled");
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ensure!(bytes.len() + n <= LIMIT, "archive too large");
        bytes.extend_from_slice(&buf[..n]);
    }
    Ok(bytes)
}
pub fn prepare(
    id: &str,
    action: Action<'_>,
    mut progress: impl FnMut(Progress) -> bool,
) -> Result<Candidate> {
    let source = SOURCES
        .iter()
        .find(|s| s.id == id)
        .context("unknown source")?;
    let bytes = match action {
        Action::UseDownloadedFile(path) => {
            ensure!(
                std::fs::symlink_metadata(path)?.is_file(),
                "expected a file"
            );
            read(std::fs::File::open(path)?, &mut progress)?
        }
        Action::AgreeAndDownload => {
            let url = source
                .archive
                .context("Review the maker’s terms and choose a downloaded ZIP")?;
            let config = ureq::Agent::config_builder()
                .https_only(true)
                .user_agent(ureq::config::AutoHeaderValue::None)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(90)))
                .build();
            ensure!(progress(Progress::Reading(0)), "cancelled");
            let mut response = ureq::Agent::new_with_config(config)
                .get(url)
                .call()
                .context("Could not reach the maker. Choose a downloaded ZIP to work offline.")?;
            ensure!(response.status() == 200, "unexpected response from maker");
            read(response.body_mut().as_reader(), &mut progress)?
        }
    };
    let fingerprint = format!(
        "{} {} {} {:x}",
        source.archive.unwrap_or(source.terms),
        source.version,
        bytes.len(),
        Sha256::digest(&bytes)
    );
    let library = Library::from_zip(id, &bytes, |n, count| {
        progress(Progress::Inspecting(n, count))
    })?;
    Ok(Candidate {
        library,
        fingerprint,
        bytes,
        source,
    })
}
impl Candidate {
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Local trust on first use. A replacement must be reviewed explicitly.
    pub fn remember(&self, dir: &Path) -> Result<()> {
        self.install(dir, None)
    }

    /// Replace only the generation whose fingerprint the user reviewed.
    pub fn replace(&self, dir: &Path, previous: &str) -> Result<()> {
        self.install(dir, Some(previous))
    }

    fn install(&self, dir: &Path, previous: Option<&str>) -> Result<()> {
        use std::fs;
        fs::create_dir_all(dir)?;
        let id = self.source.id;
        let staging = Staging::begin(dir, id)?;
        let pin = dir.join(format!("{id}.pin"));
        let archive = dir.join(format!("{id}.zip"));
        let old_pin = pin.try_exists()?.then(|| read_pin(&pin)).transpose()?;
        let installed = archive.try_exists()?;
        if installed {
            let saved = prepare(id, Action::UseDownloadedFile(&archive), |_| true)?;
            ensure!(
                old_pin.as_deref() == Some(saved.fingerprint()),
                "stored set mismatch"
            );
            if saved.fingerprint == self.fingerprint {
                return Ok(());
            }
            ensure!(
                previous == Some(saved.fingerprint()),
                "Official set changed. Review the new fingerprint before replacing the stored set."
            );
        } else {
            ensure!(previous.is_none(), "set no longer installed");
        }
        let new_zip = staging.0.join("new.zip");
        let new_pin = staging.0.join("new.pin");
        rosoom_core::write::create_atomic(&self.bytes, &new_zip)?;
        rosoom_core::write::create_atomic(self.fingerprint.as_bytes(), &new_pin)?;
        ensure!(
            read_pin(&new_pin)? == self.fingerprint
                && prepare(id, Action::UseDownloadedFile(&new_zip), |_| true)?.fingerprint
                    == self.fingerprint,
            "staged set mismatch"
        );
        let backup_zip = staging.0.join("old.zip");
        let backup_pin = staging.0.join("old.pin");
        if installed {
            fs::rename(&archive, &backup_zip)?;
        }
        let mut published = false;
        let result = (|| -> std::io::Result<()> {
            if old_pin.is_some() {
                fs::rename(&pin, &backup_pin)?;
            }
            fs::rename(&new_zip, &archive)?;
            published = true;
            fs::rename(&new_pin, &pin)
        })();
        if let Err(error) = result {
            if published {
                fs::rename(&archive, &new_zip)?;
            }
            if backup_pin.try_exists()? {
                fs::rename(&backup_pin, &pin)?;
            }
            if installed {
                fs::rename(&backup_zip, &archive)?;
            }
            return Err(error.into());
        }
        for old in [backup_pin, backup_zip] {
            let _ = fs::remove_file(old);
        }
        Ok(())
    }
}

// Serialize writers. Readers verify the archive against its pin. Only discard staged files, never backups
// that could still be needed if the filesystem itself failed during rollback.
struct Staging(std::path::PathBuf);
impl Staging {
    fn begin(dir: &Path, id: &str) -> Result<Self> {
        let path = dir.join(format!(".{id}.install"));
        std::fs::create_dir(&path).context("set is busy or needs recovery")?;
        Ok(Self(path))
    }
}
impl Drop for Staging {
    fn drop(&mut self) {
        for file in ["new.zip", "new.pin"] {
            let _ = std::fs::remove_file(self.0.join(file));
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}
fn read_pin(path: &Path) -> Result<String> {
    ensure!(
        std::fs::symlink_metadata(path)?.is_file(),
        "invalid fingerprint"
    );
    let mut pin = String::new();
    std::fs::File::open(path)?
        .take(4097)
        .read_to_string(&mut pin)?;
    ensure!(pin.len() <= 4096, "invalid fingerprint");
    Ok(pin)
}
pub fn reopen(id: &str, dir: &Path) -> Result<Library> {
    let source = SOURCES
        .iter()
        .find(|s| s.id == id)
        .context("unknown source")?;
    let archive = dir.join(format!("{}.zip", source.id));
    let candidate = prepare(id, Action::UseDownloadedFile(&archive), |_| true)?;
    ensure!(
        candidate.fingerprint == read_pin(&dir.join(format!("{}.pin", source.id)))?,
        "stored set changed"
    );
    Ok(candidate.library)
}
#[test]
fn each_download_has_terms() {
    for source in SOURCES {
        assert!(source.terms.starts_with("https://"), "{}", source.id);
        assert!(!source.sentence.trim().is_empty(), "{}", source.id);
    }
}

#[test]
fn gated_source_and_cancel() {
    assert!(prepare("azure", Action::AgreeAndDownload, |_| true).is_err());
    assert!(read(&b"abc"[..], |_| false).is_err());
}

/// The window shows this before dispatching an explicit action. A missing size
/// means the publisher has not supplied one. Do not probe a remote server.
pub struct SetPage {
    pub source: &'static Source,
    pub saved_bytes: Option<u64>,
}
impl SetPage {
    pub fn open(id: &str, dir: &Path) -> Result<Self> {
        let source = SOURCES
            .iter()
            .find(|s| s.id == id)
            .context("unknown source")?;
        let saved_bytes = match std::fs::symlink_metadata(dir.join(format!("{id}.zip"))) {
            Ok(m) => {
                ensure!(m.is_file(), "invalid set archive");
                Some(m.len())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            source,
            saved_bytes,
        })
    }
    pub fn size_label(&self, ar: bool) -> String {
        match self.saved_bytes {
            Some(bytes) if ar => format!("{:.1} ميغابايت على القرص", bytes as f64 / 1_048_576.),
            Some(bytes) => format!("{bytes} bytes on disk"),
            None if ar => "بحد أقصى 128 ميغابايت".into(),
            None => "Up to 128 MB".into(),
        }
    }
    pub fn remove(&self, dir: &Path) -> Result<()> {
        let id = self.source.id;
        ensure!(SOURCES.iter().any(|s| s.id == id), "unknown source");
        if !dir.try_exists()? {
            return Ok(());
        }
        let _guard = Staging::begin(dir, id)?;
        for ext in ["zip", "pin"] {
            match std::fs::remove_file(dir.join(format!("{id}.{ext}"))) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                r => r?,
            }
        }
        Ok(())
    }
}
pub mod net;
pub mod packs;
#[cfg(test)]
mod preview;
