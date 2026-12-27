// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust, memory-bounded, cycle-protected MS-CFB (OLE2 Compound File Binary)
//! container reader for legacy `.vsd` Visio files (`Closes #126`).
use anyhow::{Context, Result, bail, ensure};

pub(crate) const CFB_MAGIC: &[u8; 8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";

const MAXREGSECT: u32 = 0xFFFF_FFFA;
const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
const FREESECT: u32 = 0xFFFF_FFFF;

const MAX_DIRECTORY_ENTRIES: usize = 16_384;

#[derive(Clone, Debug)]
pub(crate) struct CfbEntry {
    pub name: String,
    pub object_type: u8,
    pub start_sector: u32,
    pub size: usize,
}

pub(crate) struct CompoundFile<'a> {
    bytes: &'a [u8],
    major_version: u16,
    sector_size: usize,
    mini_sector_size: usize,
    mini_cutoff: usize,
    total_sectors: usize,
    fat: Vec<u32>,
    minifat: Vec<u32>,
    mini_stream: Vec<u8>,
    entries: Vec<CfbEntry>,
}

/// Fast non-executing check for embedded VBA macro storages/streams inside an
/// OLE2/CFB container (`VBA`, `_VBA_PROJECT_CUR`, `_VBA_PROJECT`, `Macros`).
pub(crate) fn has_vba_macros(bytes: &[u8]) -> bool {
    CompoundFile::open(bytes).is_ok_and(|cfb| cfb.contains_vba())
}

impl<'a> CompoundFile<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self> {
        ensure!(
            bytes.len() <= crate::MAX_DOCUMENT_BYTES,
            crate::FILE_TOO_LARGE
        );
        ensure!(
            bytes.len() >= 512 && bytes.starts_with(CFB_MAGIC),
            "invalid OLE2/CFB header"
        );

        let byte_order = u16::from_le_bytes([bytes[0x1C], bytes[0x1D]]);
        ensure!(byte_order == 0xFFFE, "invalid CFB byte order");

        let major_version = u16::from_le_bytes([bytes[0x1A], bytes[0x1B]]);
        let sector_shift = u16::from_le_bytes([bytes[0x1E], bytes[0x1F]]);
        let mini_shift = u16::from_le_bytes([bytes[0x20], bytes[0x21]]);
        ensure!(
            (major_version == 3 && sector_shift == 9) || (major_version == 4 && sector_shift == 12),
            "unsupported CFB version or sector shift"
        );
        ensure!(mini_shift == 6, "unsupported CFB mini-sector shift");

        let sector_size = 1_usize << sector_shift;
        let mini_sector_size = 1_usize << mini_shift;
        ensure!(bytes.len() >= sector_size, "truncated CFB header sector");
        let total_sectors = (bytes.len() - sector_size) / sector_size;
        ensure!(total_sectors > 0, "CFB contains no data sectors");

        let num_fat_sectors = u32::from_le_bytes(bytes[0x2C..0x30].try_into()?) as usize;
        let first_dir_sector = u32::from_le_bytes(bytes[0x30..0x34].try_into()?);
        let mini_cutoff = u32::from_le_bytes(bytes[0x38..0x3C].try_into()?) as usize;
        ensure!(mini_cutoff == 4096, "invalid CFB mini-stream cutoff");
        let first_minifat_sector = u32::from_le_bytes(bytes[0x3C..0x40].try_into()?);
        let num_minifat_sectors = u32::from_le_bytes(bytes[0x40..0x44].try_into()?) as usize;
        let first_difat_sector = u32::from_le_bytes(bytes[0x44..0x48].try_into()?);
        let num_difat_sectors = u32::from_le_bytes(bytes[0x48..0x4C].try_into()?) as usize;

        ensure!(
            num_fat_sectors > 0 && num_fat_sectors <= total_sectors,
            "invalid CFB FAT sector count"
        );
        ensure!(
            num_difat_sectors <= total_sectors && num_minifat_sectors <= total_sectors,
            "invalid CFB DIFAT/MiniFAT count"
        );

        let sector_slice = |sid: u32| -> Result<&'a [u8]> {
            ensure!(
                sid <= MAXREGSECT && (sid as usize) < total_sectors,
                "CFB sector out of range"
            );
            let start = (sid as usize + 1)
                .checked_mul(sector_size)
                .context("CFB sector overflow")?;
            let end = start
                .checked_add(sector_size)
                .context("CFB sector overflow")?;
            bytes.get(start..end).context("CFB sector truncated")
        };

        // 1. Assemble DIFAT list (109 header entries + optional DIFAT chain).
        let mut fat_sector_ids = Vec::with_capacity(num_fat_sectors);
        for word in bytes[0x4C..0x200].as_chunks::<4>().0 {
            let sid = u32::from_le_bytes(*word);
            if sid != FREESECT && sid != ENDOFCHAIN {
                fat_sector_ids.push(sid);
            }
        }

        let mut difat_sid = first_difat_sector;
        let mut visited_difat = vec![false; total_sectors];
        let mut difat_steps = 0_usize;
        while difat_sid != ENDOFCHAIN && difat_sid != FREESECT {
            ensure!(
                difat_steps < num_difat_sectors && difat_steps < total_sectors,
                "CFB DIFAT chain exceeds declared length"
            );
            let raw = sector_slice(difat_sid)?;
            let idx = difat_sid as usize;
            ensure!(!visited_difat[idx], "CFB DIFAT cycle");
            visited_difat[idx] = true;
            difat_steps += 1;

            let words = raw.as_chunks::<4>().0;
            ensure!(!words.is_empty(), "empty DIFAT sector");
            for word in &words[..words.len() - 1] {
                let sid = u32::from_le_bytes(*word);
                if sid != FREESECT && sid != ENDOFCHAIN {
                    fat_sector_ids.push(sid);
                }
            }
            difat_sid = u32::from_le_bytes(words[words.len() - 1]);
        }
        fat_sector_ids.truncate(num_fat_sectors);
        ensure!(
            fat_sector_ids.len() == num_fat_sectors,
            "CFB DIFAT shorter than num_fat_sectors"
        );

        // 2. Read FAT table.
        let entries_per_sector = sector_size / 4;
        let mut fat = Vec::with_capacity(num_fat_sectors * entries_per_sector);
        for &sid in &fat_sector_ids {
            let raw = sector_slice(sid)?;
            for word in raw.as_chunks::<4>().0 {
                fat.push(u32::from_le_bytes(*word));
            }
        }

        let mut cfb = Self {
            bytes,
            major_version,
            sector_size,
            mini_sector_size,
            mini_cutoff,
            total_sectors,
            fat,
            minifat: Vec::new(),
            mini_stream: Vec::new(),
            entries: Vec::new(),
        };

        // 3. Read Directory stream via FAT (cycle-checked).
        let dir_bytes = cfb.read_fat_chain(first_dir_sector, None, MAX_DIRECTORY_ENTRIES * 128)?;
        ensure!(!dir_bytes.is_empty(), "empty CFB directory");

        for raw_entry in dir_bytes.as_chunks::<128>().0 {
            if cfb.entries.len() >= MAX_DIRECTORY_ENTRIES {
                break;
            }
            let object_type = raw_entry[66];
            if object_type == 0 {
                continue;
            }
            ensure!(
                matches!(object_type, 1 | 2 | 5),
                "invalid CFB directory object type"
            );
            let name_len = u16::from_le_bytes([raw_entry[64], raw_entry[65]]) as usize;
            ensure!(
                name_len <= 64 && name_len.is_multiple_of(2),
                "invalid CFB directory name length"
            );
            let mut units = Vec::with_capacity(name_len / 2);
            for pair in raw_entry[..name_len].as_chunks::<2>().0 {
                let u = u16::from_le_bytes(*pair);
                if u == 0 {
                    break;
                }
                units.push(u);
            }
            let name = String::from_utf16_lossy(&units);
            let start_sector = u32::from_le_bytes(raw_entry[116..120].try_into()?);
            let raw_size = u64::from_le_bytes(raw_entry[120..128].try_into()?);
            let size = if major_version == 3 {
                (raw_size as u32) as usize
            } else {
                usize::try_from(raw_size).context("CFB stream size overflow")?
            };
            ensure!(size <= crate::MAX_DOCUMENT_BYTES, crate::FILE_TOO_LARGE);
            cfb.entries.push(CfbEntry {
                name,
                object_type,
                start_sector,
                size,
            });
        }

        ensure!(
            cfb.entries.first().is_some_and(|e| e.object_type == 5),
            "missing CFB Root Entry"
        );

        // 4. Read MiniFAT and Root Entry's mini-stream container if present.
        if first_minifat_sector != ENDOFCHAIN
            && first_minifat_sector != FREESECT
            && num_minifat_sectors > 0
        {
            let mf_max = num_minifat_sectors
                .checked_mul(sector_size)
                .context("CFB MiniFAT overflow")?;
            let mf_bytes = cfb.read_fat_chain(first_minifat_sector, None, mf_max)?;
            for word in mf_bytes.as_chunks::<4>().0 {
                cfb.minifat.push(u32::from_le_bytes(*word));
            }
        }
        let root = cfb.entries[0].clone();
        if root.size > 0 && root.start_sector != ENDOFCHAIN && root.start_sector != FREESECT {
            cfb.mini_stream = cfb.read_fat_chain(
                root.start_sector,
                Some(root.size),
                crate::MAX_DOCUMENT_BYTES,
            )?;
        }

        Ok(cfb)
    }

    pub fn contains_vba(&self) -> bool {
        self.entries.iter().any(|e| {
            matches!(e.object_type, 1 | 2) && {
                let lower = e.name.to_ascii_lowercase();
                matches!(
                    lower.as_str(),
                    "vba" | "_vba_project" | "_vba_project_cur" | "macros"
                )
            }
        })
    }

    pub fn read_stream(&self, target_name: &str) -> Result<Vec<u8>> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.object_type == 2 && e.name.eq_ignore_ascii_case(target_name))
            .with_context(|| format!("missing CFB stream {target_name}"))?;
        if entry.size == 0 {
            return Ok(Vec::new());
        }
        if entry.size < self.mini_cutoff {
            self.read_mini_chain(entry.start_sector, entry.size)
        } else {
            self.read_fat_chain(
                entry.start_sector,
                Some(entry.size),
                crate::MAX_DOCUMENT_BYTES,
            )
        }
    }

    fn read_fat_chain(
        &self,
        start: u32,
        exact_size: Option<usize>,
        max_bytes: usize,
    ) -> Result<Vec<u8>> {
        if exact_size == Some(0) {
            return Ok(Vec::new());
        }
        let cap = exact_size.unwrap_or(self.sector_size).min(max_bytes);
        let mut out = Vec::with_capacity(cap);
        let mut visited = vec![false; self.total_sectors];
        let mut sid = start;
        let mut steps = 0_usize;

        while sid != ENDOFCHAIN {
            ensure!(
                sid <= MAXREGSECT && (sid as usize) < self.total_sectors,
                "CFB FAT sector out of bounds"
            );
            let idx = sid as usize;
            ensure!(!visited[idx] && steps < self.total_sectors, "CFB FAT cycle");
            visited[idx] = true;
            steps += 1;

            let phys_start = (idx + 1)
                .checked_mul(self.sector_size)
                .context("CFB offset overflow")?;
            let phys_end = phys_start + self.sector_size;
            let sector = self
                .bytes
                .get(phys_start..phys_end)
                .context("CFB sector truncated")?;

            let remaining = match exact_size {
                Some(sz) => sz.saturating_sub(out.len()),
                None => self.sector_size,
            };
            let take = remaining.min(self.sector_size);
            ensure!(
                out.len().checked_add(take).is_some_and(|n| n <= max_bytes),
                "CFB stream exceeds budget"
            );
            out.extend_from_slice(&sector[..take]);
            if exact_size.is_some_and(|sz| out.len() >= sz) {
                return Ok(out);
            }
            sid = *self.fat.get(idx).context("CFB FAT index out of bounds")?;
        }

        if let Some(sz) = exact_size
            && out.len() < sz
        {
            bail!(
                "CFB stream shorter than declared size ({} < {sz}, v{})",
                out.len(),
                self.major_version
            );
        }
        Ok(out)
    }

    fn read_mini_chain(&self, start: u32, size: usize) -> Result<Vec<u8>> {
        let total_mini = self.mini_stream.len() / self.mini_sector_size;
        ensure!(total_mini > 0, "CFB mini-stream is empty");
        let mut out = Vec::with_capacity(size);
        let mut visited = vec![false; total_mini];
        let mut msid = start;
        let mut steps = 0_usize;

        while msid != ENDOFCHAIN && out.len() < size {
            let idx = msid as usize;
            ensure!(idx < total_mini, "CFB mini-sector out of bounds");
            ensure!(!visited[idx] && steps < total_mini, "CFB MiniFAT cycle");
            visited[idx] = true;
            steps += 1;

            let off = idx * self.mini_sector_size;
            let slice = &self.mini_stream[off..off + self.mini_sector_size];
            let take = (size - out.len()).min(self.mini_sector_size);
            out.extend_from_slice(&slice[..take]);
            if out.len() >= size {
                return Ok(out);
            }
            msid = *self
                .minifat
                .get(idx)
                .context("CFB MiniFAT index out of bounds")?;
        }

        ensure!(out.len() == size, "CFB mini-stream truncated");
        Ok(out)
    }
}
