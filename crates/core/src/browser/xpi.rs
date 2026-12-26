//! Firefox profile metadata only. An XPI is never extracted or used as an operation target.
use crate::model::{XpiReport, XpiState};
use crate::paths::{self, CapErr};
use serde::Deserialize;
use std::io::{Cursor, Read};
use std::path::Path;
use zip::{CompressionMethod, ZipArchive};

// shortcut: read only the conventional profile extensions/<id>.xpi, capped per browser. Revisit
// these bounds only with measured profiles. Never discover archives from policy text or addon paths.
const MAX_FILE: u64 = 8 * 1024 * 1024;
const MAX_MANIFEST: u64 = 128 * 1024;
const MAX_DIRECTORY: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 2048;
const MAX_TOTAL: u64 = 32 * 1024 * 1024;
const MAX_ATTEMPTS: usize = 128;

#[derive(Default)]
pub(super) struct Budget {
    attempts: usize,
    bytes: u64,
}

fn unavailable(state: XpiState) -> XpiReport {
    XpiReport {
        state,
        name: None,
        version: None,
    }
}

fn safe_id(id: &str) -> bool {
    super::valid_firefox_id(id) && !id.starts_with('.') && !crate::who::device_like(Path::new(id))
}

impl Budget {
    pub(super) fn read(
        &mut self,
        profile: &Path,
        id: &str,
        version: Option<&str>,
    ) -> Option<XpiReport> {
        if !safe_id(id) {
            return Some(unavailable(XpiState::Unsafe));
        }
        if self.attempts >= MAX_ATTEMPTS || self.bytes >= MAX_TOTAL {
            return Some(unavailable(XpiState::Limit));
        }
        self.attempts += 1;
        let dir = profile.join("extensions");
        let remaining = MAX_TOTAL - self.bytes;
        let bytes =
            match paths::read_capped_at(&dir.join(format!("{id}.xpi")), MAX_FILE.min(remaining)) {
                Ok(bytes) => bytes,
                Err(CapErr::NotFound) => return None,
                Err(CapErr::Link) => return Some(unavailable(XpiState::Unsafe)),
                Err(CapErr::Io) => return Some(unavailable(XpiState::Unreadable)),
                Err(CapErr::TooLarge) => {
                    return Some(unavailable(if remaining < MAX_FILE {
                        XpiState::Limit
                    } else {
                        XpiState::TooLarge
                    }));
                }
            };
        self.bytes += bytes.len() as u64;
        Some(inspect(&bytes, id, version).unwrap_or_else(unavailable))
    }
}

#[derive(Deserialize)]
struct Manifest {
    manifest_version: u32,
    name: String,
    version: String,
    browser_specific_settings: Option<Settings>,
    applications: Option<Settings>,
}

#[derive(Deserialize)]
struct Settings {
    gecko: Option<Gecko>,
}
#[derive(Deserialize)]
struct Gecko {
    id: Option<String>,
}

fn gecko_id(settings: Option<Settings>) -> Option<String> {
    settings?.gecko?.id
}

/// Bound the directory before giving it to the ZIP reader. Only single-disk, non-ZIP64
/// archives with no prefix and an exact end record are supported. No member is ever extracted.
fn directory_count(bytes: &[u8]) -> Result<usize, XpiState> {
    if bytes.len() as u64 > MAX_FILE {
        return Err(XpiState::TooLarge);
    }
    let Some(end) = bytes.len().checked_sub(22) else {
        return Err(XpiState::Invalid);
    };
    let start = end.saturating_sub(u16::MAX as usize);
    let Some(pos) = bytes[start..end + 4]
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .map(|i| i + start)
    else {
        return Err(XpiState::Invalid);
    };
    let e = &bytes[pos..];
    let word = |i: usize| u16::from_le_bytes([e[i], e[i + 1]]) as usize;
    let wide = |i: usize| u32::from_le_bytes([e[i], e[i + 1], e[i + 2], e[i + 3]]) as usize;
    let count = word(10);
    if count > MAX_ENTRIES || wide(12) > MAX_DIRECTORY {
        return Err(XpiState::TooLarge);
    }
    if word(4) != 0
        || word(6) != 0
        || count == 0
        || word(8) != count
        || word(20) != end - pos
        || wide(16).checked_add(wide(12)) != Some(pos)
        || !bytes.starts_with(b"PK\x03\x04")
    {
        return Err(XpiState::Invalid);
    }
    Ok(count)
}

fn inspect(bytes: &[u8], id: &str, version: Option<&str>) -> Result<XpiReport, XpiState> {
    let count = directory_count(bytes)?;
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| XpiState::Invalid)?;
    if zip.len() != count
        || zip.offset() != 0
        || zip.has_overlapping_files().map_err(|_| XpiState::Invalid)?
    {
        return Err(XpiState::Invalid);
    }
    let mut manifests = 0;
    for path in zip.file_names_raw() {
        if path.is_empty()
            || path.starts_with(b"/")
            || path.iter().any(|b| matches!(b, b'\\' | b':' | 0))
            || path.split(|&b| b == b'/').any(|p| p == b".." || p == b".")
        {
            return Err(XpiState::Unsafe);
        }
        if path.eq_ignore_ascii_case(b"manifest.json") {
            manifests += 1;
        }
    }
    if manifests != 1 {
        return Err(XpiState::Invalid);
    }
    let mut entry = zip
        .by_name("manifest.json")
        .map_err(|_| XpiState::Invalid)?;
    if entry.encrypted()
        || !entry.is_file()
        || entry.is_symlink()
        || entry.name_raw() != b"manifest.json"
        || !matches!(
            entry.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        )
    {
        return Err(XpiState::Unsafe);
    }
    if entry.size() > MAX_MANIFEST || entry.compressed_size() > MAX_MANIFEST * 2 {
        return Err(XpiState::TooLarge);
    }
    let mut data = Vec::new();
    (&mut entry)
        .take(MAX_MANIFEST + 1)
        .read_to_end(&mut data)
        .map_err(|_| XpiState::Invalid)?;
    if data.len() as u64 > MAX_MANIFEST
        || data.len() as u64 != entry.size()
        || crc32fast::hash(&data) != entry.crc32()
    {
        return Err(XpiState::Invalid);
    }
    let m: Manifest = serde_json::from_slice(&data).map_err(|_| XpiState::Invalid)?;
    if !matches!(m.manifest_version, 2 | 3)
        || m.name.trim().is_empty()
        || m.version.trim().is_empty()
    {
        return Err(XpiState::Invalid);
    }
    let ids = [
        gecko_id(m.browser_specific_settings),
        gecko_id(m.applications),
    ];
    if ids.iter().flatten().any(|v| v != id) || version.is_some_and(|v| v != m.version) {
        return Err(XpiState::Mismatch);
    }
    let state = if ids.iter().all(Option::is_none) {
        XpiState::Unverified
    } else {
        XpiState::Matched
    };
    Ok(XpiReport {
        state,
        name: Some(paths::show_text(&m.name, 160)),
        version: Some(paths::show_text(&m.version, 48)),
    })
}
