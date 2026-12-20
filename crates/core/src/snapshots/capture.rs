//! Fresh independent reads for explicit snapshots. Never reuse the filtered window list,
//! which may be stale, merge registrations or omit a source whose read failed.
use super::*;
use crate::{manager, model::{Hive, RegPath, RootFrom, View}, msix, paths, registry, trace::sha256_hex};
use std::io;
use std::path::Path;
use winreg::{RegKey, RegValue, enums::{KEY_READ, REG_DWORD}};

fn fingerprint(text: &str) -> Result<String> {
    sha256_hex(text.to_lowercase().as_bytes()).map_err(|_| Error(STORAGE.into()))
}

pub(super) fn entry(key: &str, name: &str, version: Option<&str>, location: Option<&Path>, package: Option<&str>) -> Result<Entry> {
    let name = manager::sanitize(name, 240);
    if name.is_empty() || key.is_empty() { return Err(invalid()); }
    let version = version.map(|v| manager::sanitize(v, 96)).filter(|v| !v.is_empty());
    let location = location.filter(|p| paths::is_local_abs(p)).map(|p| fingerprint(&paths::norm(p))).transpose()?;
    Ok(Entry {
        label: Label { name, version }, identity: fingerprint(key)?, location,
        package: package.map(fingerprint).transpose()?,
    })
}

// A missing optional value differs from a key or value Windows could not read. Only read the
// fields used for visibility and matching. Do not fetch command lines, icons or installer data.
fn field<'a>(key: &'a RegKey, name: &str) -> io::Result<Option<RegValue<'a>>> {
    match key.get_raw_value(name) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn registration(root: &RegKey, key: &str) -> Result<Option<Entry>> {
    let k = root.open_subkey_with_flags(key, KEY_READ)?;
    let text = |name| -> io::Result<Option<String>> {
        field(&k, name)?.map(|v| {
            let value = registry::raw_text(&v).ok_or(io::ErrorKind::InvalidData)?;
            if v.bytes.len() % 2 != 0 || value.contains(['\0', '\u{fffd}']) { return Err(io::ErrorKind::InvalidData.into()); }
            Ok(value)
        }).transpose()
    };
    let flag = |name| -> io::Result<u32> {
        let Some(v) = field(&k, name)? else { return Ok(0) };
        if v.vtype != REG_DWORD { return Err(io::ErrorKind::InvalidData.into()); }
        Ok(u32::from_le_bytes(v.bytes.as_ref().try_into().map_err(|_| io::ErrorKind::InvalidData)?))
    };
    let Some(name) = text("DisplayName")?.filter(|s| !s.trim().is_empty()) else { return Ok(None) };
    if text("ParentKeyName")?.is_some() || flag("SystemComponent")? == 1 || flag("NoRemove")? != 0
        || text("ReleaseType")?.is_some_and(|s| matches!(s.trim().to_lowercase().as_str(), "update" | "hotfix" | "security update"))
    {
        return Ok(None);
    }
    let folder = text("InstallLocation")?;
    let folder = folder.as_ref().map(|s| Path::new(s.trim().trim_matches('"')));
    entry(key, &name, text("DisplayVersion")?.as_deref(), folder, None).map(Some)
}

fn registrations(roots: &[RegPath], source: Source) -> Records {
    let mut read = Records::new(Status::NotDetected);
    let mut seen = std::collections::BTreeSet::new();
    for root in roots {
        let scope = match (root.hive, root.view) {
            (Hive::Hkcu, _) => Source::User,
            (Hive::Hklm, View::V64) => Source::Machine64,
            (Hive::Hklm, View::V32) => Source::Machine32,
            (Hive::Hku, _) => continue,
        };
        if scope != source || !seen.insert(root.path.to_lowercase()) { continue; }
        let rk = match registry::open(root, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return Records::new(Status::Unavailable),
        };
        if read.status == Status::NotDetected { read.status = Status::Complete; }
        for (i, key) in rk.enum_keys().enumerate() {
            if i >= MAX_ROWS { read.status = Status::Partial; break; }
            let Ok(key) = key else { read.status = Status::Partial; break };
            match registration(&rk, &key) {
                Ok(Some(row)) => read.rows.push(row),
                Ok(None) => {}
                Err(_) => read.status = Status::Partial,
            }
        }
    }
    read
}

pub(super) fn packages(result: Result<msix::PackageRead>) -> Records {
    let Ok(result) = result else { return Records::new(Status::Unavailable) };
    // A provider returning nothing at all (even before filtering frameworks and system packages)
    // is indistinguishable from an outage. A complete inventory with only hidden packages is valid.
    if result.apps.is_empty() && result.dropped == 0 { return Records::new(Status::Unavailable); }
    let mut read = Records::new(if result.dropped == 0 { Status::Complete } else { Status::Partial });
    for app in result.apps.into_iter().filter(|a| a.hidden.is_none()) {
        let Some(p) = app.package else { read.status = Status::Partial; continue };
        // WindowsApps uses the full package name (including the version) as the final directory.
        // A routine version change inside that root is not a relocation.
        let location = p.installed_path.as_deref().and_then(|path| {
            if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(&p.full_name)) { path.parent() } else { Some(path) }
        });
        match entry(&p.family_name, &app.display_name, Some(&p.version), location, Some(&p.full_name)) {
            Ok(row) => read.rows.push(row),
            Err(_) => read.status = Status::Partial,
        }
    }
    read
}

// Only the manager's package directories, without mapping them onto registry entries or
// running a package manager. In particular, do not consult the ordinary Chocolatey list cache.
fn managed(root: Option<&manager::Root>, choco: bool) -> Records {
    let Some(root) = root else { return Records::new(Status::NotDetected) };
    if !manager::root_ok(&root.path) { return Records::new(Status::Unavailable); }
    if choco && root.from == RootFrom::Default {
        match paths::look_link(&root.path.join("choco.exe")) {
            paths::Look::File => {}
            paths::Look::Unknown => return Records::new(Status::Unavailable),
            _ => return Records::new(Status::NotDetected),
        }
    }
    let dir = root.path.join(if choco { "lib" } else { "apps" });
    if !manager::root_ok(&dir) { return Records::new(Status::Unavailable); }
    let Ok(entries) = std::fs::read_dir(&dir) else { return Records::new(Status::Unavailable) };
    let mut read = Records::new(Status::Complete);
    // shortcut: match the manager directory budgets and bound metadata reads. Raise with a large-tree fixture.
    let max_dirs = if choco { 5_000 } else { 2_000 };
    let mut remaining = 64 * 1024 * 1024usize;
    for (i, e) in entries.enumerate() {
        if i >= max_dirs { read.status = Status::Partial; break; }
        let Ok(e) = e else { read.status = Status::Partial; break };
        let Ok(id) = e.file_name().into_string() else { read.status = Status::Partial; continue };
        let valid = if choco { manager::valid_choco_id(&id) } else { manager::valid_scoop_name(&id) };
        if !valid { continue; }
        let path = e.path();
        if !paths::is_real_dir(&path) {
            if !matches!(paths::look_link(&path), paths::Look::File) { read.status = Status::Partial; }
            continue;
        }
        // shortcut: use only the active Scoop manifest. Without current, leave the version unknown
        // until there is an authoritative fallback instead of guessing from a directory timestamp.
        let file = if choco { Some(path.join(format!("{id}.nuspec"))) }
            else { manager::scoop::current_dir(&path).map(|p| p.join("manifest.json")) };
        let mut version = None;
        if let Some(file) = file {
            match paths::read_capped(&file, 1024 * 1024) {
                Ok(bytes) => {
                    let Some(rest) = remaining.checked_sub(bytes.len()) else { read.status = Status::Partial; break };
                    remaining = rest;
                    version = if choco { manager::choco::nuspec_of(&bytes, &id).0 } else {
                        serde_json::from_slice::<serde_json::Value>(&bytes).ok()
                            .and_then(|v| v.get("version")?.as_str().map(String::from))
                    };
                }
                Err(paths::CapErr::NotFound) => {}
                Err(_) => read.status = Status::Partial,
            }
        }
        match entry(&id, &id, version.as_deref(), Some(&path), None) {
            Ok(row) => read.rows.push(row),
            Err(_) => read.status = Status::Partial,
        }
    }
    read
}

pub(super) fn read(env: &Env) -> Snapshot {
    let created_ms = crate::now_ms();
    // Use normal manager precedence, retaining unreadable roots long enough to distinguish
    // them from absences. managed() requires a plain canonical root before looking inside.
    let roots = manager::roots_with(&env.managers, &manager::read_config,
        &|p| paths::look_link(p) != paths::Look::Absent, &|_| true);
    let mut sources = BTreeMap::new();
    for source in SOURCES {
        let mut records = match source {
            Source::User | Source::Machine64 | Source::Machine32 => registrations(&env.uninstall_roots, source),
            Source::Store => packages(msix::snapshot_read(env)),
            Source::ScoopUser if roots.scoop_ambiguous => Records::new(Status::Unavailable),
            Source::ScoopUser => managed(roots.scoop.as_ref(), false),
            Source::ScoopGlobal => managed(roots.scoop_global.as_ref(), false),
            Source::Chocolatey => managed(roots.choco.as_ref(), true),
        };
        records.rows.sort();
        sources.insert(source, records);
    }
    Snapshot { schema: SCHEMA, created_ms, sources }
}
