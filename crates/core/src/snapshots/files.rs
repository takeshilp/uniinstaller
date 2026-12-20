//! Immutable per-store files. The list reads only generated names. Inspect and forget
//! revalidate the contents, including the complete source set. No path is accepted from a client.
use super::*;
use crate::{ops, paths, trace::sha256_hex};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES};

const PREFIX: &str = "inventory-";
const MAX_TIME: u64 = 8_640_000_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: String,
    pub created_ms: u64,
    pub count: usize,
    pub gaps: usize,
}

fn io_error<T>(_: T) -> Error { Error(STORAGE.into()) }

fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

fn describe(snapshot: &Snapshot, bytes: &[u8]) -> Result<Summary> {
    let count: usize = snapshot.sources.values().map(|r| r.rows.len()).sum();
    let gaps = snapshot.sources.values().filter(|r| matches!(r.status, Status::Partial | Status::Unavailable)).count();
    let created_ms = snapshot.created_ms;
    let id = format!("{created_ms}-{count}-{gaps}-{}", sha256_hex(bytes).map_err(io_error)?);
    Ok(Summary { id, created_ms, count, gaps })
}

fn parse(id: &str) -> Option<Summary> {
    if id.len() > 96 { return None; }
    let mut parts = id.split('-');
    let created_ms = parts.next()?.parse::<u64>().ok()?;
    let count = parts.next()?.parse::<usize>().ok()?;
    let gaps = parts.next()?.parse::<usize>().ok()?;
    let hash = parts.next()?;
    if !(1..=MAX_TIME).contains(&created_ms) || count > MAX_ROWS || gaps > SOURCES.len()
        || !digest(hash) || format!("{created_ms}-{count}-{gaps}-{hash}") != id { return None; }
    Some(Summary { id: id.into(), created_ms, count, gaps })
}

fn valid(snapshot: &Snapshot) -> bool {
    snapshot.schema == SCHEMA && (1..=MAX_TIME).contains(&snapshot.created_ms) && snapshot.sources.len() == SOURCES.len()
        && SOURCES.iter().all(|s| snapshot.sources.get(s).is_some_and(|r| {
            (r.rows.is_empty() || matches!(r.status, Status::Complete | Status::Partial))
                && r.rows.iter().all(|e| {
                    let clean = |v: &str, max| !v.is_empty() && crate::manager::sanitize(v, max) == v;
                    clean(&e.label.name, 240) && e.label.version.as_deref().is_none_or(|v| clean(v, 96))
                        && digest(&e.identity) && e.location.as_deref().is_none_or(digest)
                        && e.package.is_some() == (*s == Source::Store) && e.package.as_deref().is_none_or(digest)
                })
        }))
}

fn folder(env: &Env) -> PathBuf { env.data_dir.join("snapshots") }

fn pin(dir: &Path) -> io::Result<File> {
    let f = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES.0).share_mode(3)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0).open(dir)?;
    let attrs = paths::info(&f)?.dwFileAttributes;
    if attrs & (paths::REPARSE_ATTR | 0x10) != 0x10 || paths::norm(&paths::final_path(&f)?) != paths::norm(dir) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(f)
}

fn path(env: &Env, id: &str) -> Result<PathBuf> {
    parse(id).ok_or_else(invalid)?;
    Ok(folder(env).join(format!("{PREFIX}{id}.json")))
}

pub fn list(env: &Env) -> Result<Vec<Summary>> {
    ops::store_guard(env)?;
    let dir = folder(env);
    let _hold = match pin(&dir) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_error(e)),
    };
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        let name = entry.file_name();
        if let Some(summary) = name.to_str().and_then(|n| n.strip_prefix(PREFIX))
            .and_then(|n| n.strip_suffix(".json")).and_then(parse)
            && entry.file_type().map_err(io_error)?.is_file()
        {
            out.push(summary);
        }
    }
    out.sort_by(|a, b| b.created_ms.cmp(&a.created_ms).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

pub(super) fn save(env: &Env, snapshot: &Snapshot) -> Result<Summary> {
    ops::guard(env)?;
    if snapshot.sources.values().map(|r| r.rows.len()).sum::<usize>() > MAX_ROWS { return Err(Error(LIMIT.into())); }
    if !valid(snapshot) { return Err(invalid()); }
    let bytes = serde_json::to_vec(snapshot).map_err(io_error)?;
    if bytes.len() as u64 > MAX_BYTES { return Err(Error(LIMIT.into())); }
    let summary = describe(snapshot, &bytes)?;
    fs::create_dir_all(&env.data_dir).map_err(io_error)?;
    let _base = pin(&env.data_dir).map_err(io_error)?;
    let dir = folder(env);
    match fs::create_dir(&dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(io_error(e)),
        _ => {}
    }
    let _hold = pin(&dir).map_err(io_error)?;
    paths::write_new_report(&path(env, &summary.id)?, &bytes).map_err(io_error)?;
    Ok(summary)
}

fn decode(id: &str, bytes: &[u8]) -> Result<Snapshot> {
    let snap: Snapshot = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if !valid(&snap) || describe(&snap, bytes)?.id != id { return Err(invalid()); }
    Ok(snap)
}

pub(super) fn load(env: &Env, id: &str) -> Result<Snapshot> {
    ops::store_guard(env)?;
    let file = path(env, id)?;
    let _hold = pin(&folder(env)).map_err(|_| Error(CHANGED.into()))?;
    let bytes = paths::read_capped(&file, MAX_BYTES).map_err(|e| match e {
        paths::CapErr::NotFound => Error(CHANGED.into()),
        _ => invalid(),
    })?;
    decode(id, &bytes)
}

/// Forget exactly one previously listed snapshot. Re-read and delete through the same exclusive
/// handle so neither a changed file nor a new occupant of the name is silently removed.
pub fn remove(env: &Env, id: &str) -> Result<()> {
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Storage::FileSystem::DELETE;
    ops::guard(env)?;
    let file = path(env, id)?;
    let _hold = pin(&folder(env)).map_err(|_| Error(CHANGED.into()))?;
    let f = OpenOptions::new().access_mode(GENERIC_READ.0 | DELETE.0).share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(&file).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound { Error(CHANGED.into()) } else { io_error(e) }
        })?;
    let info = paths::info(&f).map_err(io_error)?;
    let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    if size > MAX_BYTES || info.dwFileAttributes & (paths::REPARSE_ATTR | 0x10) != 0 || info.nNumberOfLinks != 1
        || paths::norm(&paths::final_path(&f).map_err(io_error)?) != paths::norm(&file) { return Err(invalid()); }
    let mut bytes = Vec::new();
    (&f).take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(io_error)?;
    if bytes.len() as u64 > MAX_BYTES { return Err(invalid()); }
    decode(id, &bytes)?;
    paths::delete_any(&f).map_err(io_error)
}
