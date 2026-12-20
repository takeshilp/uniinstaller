//! Secondary-volume quarantine. The manifest contains identities and a slot token, never a path to follow.
//! Only a directory on the original fixed NTFS volume can receive an object. All writes are called by
//! guarded, locked operations. A failed check is a stop, never permission to delete the source.
use crate::env::Env;
use crate::model::{FileId, ItemRecord, PathKind, Target};
use crate::{Error, Result, elevation, ops, paths, store};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FILE_ID_INFO, FileIdInfo, GetDriveTypeW, GetFileInformationByHandleEx, GetVolumeInformationByHandleW};
use windows::core::PCWSTR;

pub const OFFLINE: &str = "VOLUME_UNAVAILABLE";
pub const INACCESSIBLE: &str = "VOLUME_INACCESSIBLE";
pub const DIFFERENT: &str = "VOLUME_CHANGED";
pub const UNSUPPORTED: &str = "VOLUME_NOT_FIXED_NTFS";
pub const UNSAFE: &str = "VOLUME_STORE_UNSAFE";
pub const MODIFIED: &str = "VOLUME_BACKUP_CHANGED";
pub const PARENT: &str = "VOLUME_PARENT_CHANGED";
pub const OCCUPIED: &str = "VOLUME_OCCUPIED";
pub const MISSING: &str = "VOLUME_BACKUP_MISSING";
pub const NO_SPACE: &str = "VOLUME_NO_SPACE";
const PREFIX: &str = "Uniinstaller-Quarantine-";
const READ_CONTROL: u32 = 0x20000;
const ATTRIBUTES: u32 = 0x80;
const ADD_DIRECTORY: u32 = 4;
const ADD_FILE: u32 = 2;
const DIRECTORY: u32 = 0x10;
const OPEN_AS_LINK: u32 = 0x00200000;
const BACKUP_SEMANTICS: u32 = 0x02000000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Volume {
    guid: String,
    serial: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    volume: Volume,
    object: FileId,
    parent: FileId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    source: Source,
    store: FileId,
    protected: bool,
    vault: FileId,
    slot: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) purging: bool,
}

fn err(why: &str) -> Error {
    Error(why.into())
}

fn invalid<T>(_: T) -> Error {
    err(UNSAFE)
}

// A sharing violation is actionable on a connected disk. Do not send the user looking for a missing drive.
fn open_error(e: io::Error) -> Error {
    match e.raw_os_error() {
        Some(5 | 32 | 33) => err(INACCESSIBLE),
        Some(39 | 112) => err(NO_SPACE),
        _ => err(OFFLINE),
    }
}

/// Never offer another store's backups as leftovers, even through a forced or manually unblocked plan.
pub fn reserved(path: &Path) -> bool {
    path.iter().any(|part| part.to_str().and_then(|s| s.get(..PREFIX.len())).is_some_and(|p| p.eq_ignore_ascii_case(PREFIX)))
}

fn open(path: &Path, access: u32, pin: bool) -> io::Result<File> {
    OpenOptions::new().access_mode(ATTRIBUTES | access).share_mode(if pin { 3 } else { 7 })
        .custom_flags(BACKUP_SEMANTICS | OPEN_AS_LINK).open(path)
}

// shortcut: accept plain folders and single-link files only. Revisit when every alias can be checked and restored.
fn object(f: &File, folder: bool) -> Result<FileId> {
    let i = paths::info(f).map_err(invalid)?;
    if (i.dwFileAttributes & DIRECTORY != 0) != folder || i.dwFileAttributes & paths::REPARSE_ATTR != 0 || !folder && i.nNumberOfLinks != 1 {
        return Err(err(UNSAFE));
    }
    Ok(paths::id_of(&i))
}

// Refuse aliases, alternate streams, NT namespace paths and relative components. Never derive a file name
// for rename from a path before this check. The handle's final GUID-relative name must agree too.
fn split(p: &Path) -> Result<(&str, &str)> {
    let s = p.to_str().ok_or_else(|| err(UNSAFE))?;
    let s = s.strip_prefix(r"\\?\").unwrap_or(s);
    if s.len() <= 3 || !s.as_bytes()[0].is_ascii_alphabetic() || s.get(1..3) != Some(":\\")
        || s[3..].contains([':', '/', '\0']) || s[3..].split('\\').any(|p| p.is_empty() || p.ends_with(['.', ' '])) || reserved(p)
    {
        return Err(err(UNSAFE));
    }
    Ok(s.split_at(3))
}

fn volume(f: &File) -> Result<Volume> {
    let path = paths::final_guid_path(f).map_err(|_| err(UNSUPPORTED))?;
    let text = path.to_str().ok_or_else(|| err(UNSUPPORTED))?;
    let id = text.strip_prefix(r"\\?\Volume{").and_then(|s| s.split_once("}\\")).map(|x| x.0).ok_or_else(|| err(UNSUPPORTED))?;
    if id.len() != 36 || !id.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() }) {
        return Err(err(UNSUPPORTED));
    }
    let guid = format!(r"\\?\Volume{{{id}}}\");
    let wide: Vec<u16> = std::ffi::OsStr::new(&guid).encode_wide().chain(Some(0)).collect();
    let mut fs = [0u16; 32];
    let mut info = FILE_ID_INFO::default();
    let handle = HANDLE(f.as_raw_handle());
    // SAFETY: this live handle and the NUL-terminated GUID belong to this call. The output buffers have
    // the exact lengths supplied to the APIs. A GUID mount is required even if DOS reports a fixed drive.
    unsafe {
        if GetDriveTypeW(PCWSTR(wide.as_ptr())) != 3 { return Err(err(UNSUPPORTED)); }
        GetVolumeInformationByHandleW(handle, None, None, None, None, Some(&mut fs)).map_err(|_| err(UNSUPPORTED))?;
        GetFileInformationByHandleEx(handle, FileIdInfo, (&mut info as *mut FILE_ID_INFO).cast(), size_of::<FILE_ID_INFO>() as u32)
            .map_err(|_| err(UNSUPPORTED))?;
    }
    if !fs.starts_with(&[78, 84, 70, 83, 0]) { return Err(err(UNSUPPORTED)); }
    Ok(Volume { guid, serial: info.VolumeSerialNumber })
}

fn same_name(f: &File, expected: &Path) -> bool {
    paths::final_guid_path(f).is_ok_and(|s| paths::norm(&s) == paths::norm(expected))
}

struct Origin {
    volume: Volume,
    path: PathBuf,
    base: PathBuf,
}

impl Origin {
    // shortcut: the original drive letter must still resolve to the original volume. Allow rebinding only with a reviewed mapping.
    // All subsequent opens start at the name resolved from the live root, never the serialized GUID.
    fn resolve(env: &Env, target: &Path, expected: Option<&Volume>) -> Result<Self> {
        let (drive, tail) = split(target)?;
        let root = open(Path::new(drive), 0, false).map_err(open_error)?;
        let key = volume(&root)?;
        if expected.is_some_and(|v| v != &key) { return Err(err(DIFFERENT)); }
        let mount = Path::new(&key.guid);
        if !same_name(&root, mount) { return Err(err(UNSAFE)); }
        let base = if env.sandbox {
            let (scope, _) = env.sandbox_scope.as_ref().ok_or_else(|| err(UNSAFE))?;
            let (letter, relative) = split(scope)?;
            if !letter.eq_ignore_ascii_case(drive) || !paths::is_inside(target, scope) { return Err(err(UNSAFE)); }
            mount.join(relative)
        } else {
            mount.to_path_buf()
        };
        Ok(Self { path: mount.join(tail), base, volume: key })
    }

    fn parent(&self, expected: Option<FileId>) -> Result<(File, FileId)> {
        let p = self.path.parent().ok_or_else(|| err(PARENT))?;
        let f = open(p, 0, true).map_err(|_| err(PARENT))?;
        let id = object(&f, true).map_err(|_| err(PARENT))?;
        if expected.is_some_and(|v| v != id) || !same_name(&f, p) { return Err(err(PARENT)); }
        Ok((f, id))
    }
}

// System and Administrators plus just the owner. Protected operations instead use the protected
// store's existing BA-owned descriptor (the user can read but cannot create or replace slots).
fn user_acl(r: &store::SdReport, sid: &str) -> bool {
    let mut have = r.aces.clone();
    have.sort();
    let mut expected = [store::SY, store::BA, sid].map(|s| store::Ace { kind: 0, flags: 3, mask: 0x001f01ff, sid: s.into() });
    expected.sort();
    r.owner == sid && r.protected && have == expected
}

fn check_base(r: &store::SdReport, sandbox: bool, sid: &str) -> Result<()> {
    // The test user's seeded folder stands in for the drive root. Its user is trusted only inside that seed.
    if !sandbox { return store::check_parent(r).map_err(invalid); }
    if r.owner != sid && r.owner != store::BA && r.owner != store::SY { return Err(err(UNSAFE)); }
    if r.aces.iter().any(|a| a.kind > 1 || (a.kind == 0 && a.flags & 8 == 0 && a.mask & store::PARENT_DANGER != 0
        && ![sid, store::SY, store::BA, store::TI].contains(&a.sid.as_str()))) {
        return Err(err(UNSAFE));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access { Probe, Create, Read, Write }

struct Vault {
    _base: File,
    dir: File,
    path: PathBuf,
    id: FileId,
}

impl Vault {
    fn open(env: &Env, origin: &Origin, protected: bool, mode: Access) -> Result<Option<Self>> {
        let sid = elevation::user_sid().map_err(invalid)?;
        let base = open(&origin.base, READ_CONTROL, true).map_err(invalid)?;
        object(&base, true)?;
        if !same_name(&base, &origin.base) || volume(&base)? != origin.volume { return Err(err(UNSAFE)); }
        check_base(&store::sd_report_handle(&base).map_err(invalid)?, env.sandbox, &sid)?;
        let folder = origin.base.join(format!("{PREFIX}{}-{sid}", if protected { "P" } else { "U" }));
        let system_acl = protected && !env.sandbox;
        let access = READ_CONTROL | if mode == Access::Read { 0 } else { ADD_DIRECTORY | ADD_FILE };
        let dir = match open(&folder, access, true) {
            Ok(f) => f,
            Err(e) if paths::is_absent_error(&e) && mode == Access::Probe => {
                // Check create access without creating any directory during scan, preview or review.
                open(&origin.base, ADD_DIRECTORY, true).map_err(invalid)?;
                return Ok(None);
            }
            Err(e) if paths::is_absent_error(&e) && mode == Access::Create => {
                let sddl = if system_acl { store::user_sddl(&sid) }
                    else { format!("O:{sid}D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{sid})") };
                store::create_secured(&folder, &sddl).map_err(invalid)?;
                open(&folder, access, true).map_err(invalid)?
            }
            Err(_) => return Err(err(UNSAFE)),
        };
        let id = object(&dir, true)?;
        if !same_name(&dir, &folder) || volume(&dir)? != origin.volume { return Err(err(UNSAFE)); }
        let report = store::sd_report_handle(&dir).map_err(invalid)?;
        if system_acl {
            store::check_store_dir(&report, Some(&sid)).map_err(invalid)?;
        } else if !user_acl(&report, &sid) { return Err(err(UNSAFE)); }
        Ok(Some(Self { _base: base, dir, path: folder, id }))
    }
}

fn file_target(target: &Target) -> Result<(&Path, bool)> {
    match target {
        Target::Path { path, kind: PathKind::Dir } => Ok((path, true)),
        Target::Path { path, kind: PathKind::File } => Ok((path, false)),
        _ => Err(err(UNSAFE)),
    }
}

fn inspect_source(env: &Env, target: &Target, expected: FileId) -> Result<(Origin, Source)> {
    let (path, folder) = file_target(target)?;
    let origin = Origin::resolve(env, path, None)?;
    let (_pin, parent) = origin.parent(None)?;
    let f = open(&origin.path, 0, false)
        .map_err(|e| if paths::is_absent_error(&e) { err(DIFFERENT) } else { open_error(e) })?;
    let object = object(&f, folder)?;
    if object != expected || !same_name(&f, &origin.path) || volume(&f)? != origin.volume {
        return Err(err(DIFFERENT));
    }
    let source = Source { volume: origin.volume.clone(), object, parent };
    Ok((origin, source))
}

/// No creation, including when a valid volume has never held a backup.
pub fn probe(env: &Env, target: &Target, expected: FileId) -> Result<Source> {
    let (origin, source) = inspect_source(env, target, expected)?;
    Vault::open(env, &origin, env.protected, Access::Probe)?;
    Ok(source)
}

fn storage(env: &Env) -> Result<FileId> {
    let f = open(&env.data_dir, 0, false).map_err(invalid)?;
    object(&f, true)
}

fn slot_name(op_id: &str, slot: &str, store: FileId, object: FileId) -> Result<String> {
    ops::valid_op_id(op_id)?;
    if slot.len() != 32 || !slot.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(err(UNSAFE)); }
    Ok(format!("{op_id}-{:08x}-{:016x}-{:016x}-{slot}", store.volume, store.index, object.index))
}

// shortcut: retain empty secured vaults after a failed intent or the last move. Remove only with cross-store coordination.
// A source cannot move until its slot and both identities have been saved and flushed by the caller.
pub(crate) fn prepare(env: &Env, op_id: &str, target: &Target, expected: &Source) -> Result<Backup> {
    ops::guard(env)?;
    let (origin, source) = inspect_source(env, target, expected.object)?;
    if &source != expected { return Err(err(DIFFERENT)); }
    let store = storage(env)?;
    if store.volume == source.object.volume { return Err(err(DIFFERENT)); }
    let vault = Vault::open(env, &origin, env.protected, Access::Create)?.ok_or_else(|| err(UNSAFE))?;
    let slot = crate::helper::random_hex(16)?;
    if !paths::free(&vault.path.join(slot_name(op_id, &slot, store, source.object)?)).map_err(invalid)? { return Err(err(MODIFIED)); }
    Ok(Backup { source, store, protected: env.protected, vault: vault.id, slot, purging: false })
}

struct Location<'a> {
    origin: Origin,
    vault: Vault,
    path: PathBuf,
    backup: &'a Backup,
    folder: bool,
}

impl<'a> Location<'a> {
    fn check(env: &Env, op_id: &str, item: &'a ItemRecord, protected: bool, write: bool) -> Result<Self> {
        let b = item.volume_backup.as_ref().ok_or_else(|| err(UNSAFE))?;
        let (target, folder) = file_target(&item.target)?;
        if write { ops::guard(env)?; }
        if b.protected != protected || write && protected != env.protected || storage(env)? != b.store
            || b.source.object.volume == b.store.volume || item.payload_id != Some(b.source.object)
            || item.quarantine.is_some() || item.no_copy.is_some() || item.reg_backup.is_some() || item.displaced.is_some()
        {
            return Err(err(UNSAFE));
        }
        let origin = Origin::resolve(env, target, Some(&b.source.volume))?;
        let access = if write { Access::Write } else { Access::Read };
        let vault = Vault::open(env, &origin, protected, access)?.ok_or_else(|| err(UNSAFE))?;
        if vault.id != b.vault { return Err(err(MODIFIED)); }
        let path = vault.path.join(slot_name(op_id, &b.slot, b.store, b.source.object)?);
        Ok(Self { origin, vault, path, backup: b, folder })
    }

    fn verify(&self, file: &File, path: &Path) -> Result<()> {
        if object(file, self.folder).map_err(|_| err(MODIFIED))? != self.backup.source.object
            || !same_name(file, path) || volume(file)? != self.origin.volume
        {
            return Err(err(MODIFIED));
        }
        Ok(())
    }

    fn payload(&self, write: bool) -> Result<Option<File>> {
        let file = if write { paths::open_pinned(&self.path) } else { open(&self.path, 0, false) };
        match file {
            Ok(f) => { self.verify(&f, &self.path)?; Ok(Some(f)) }
            Err(e) if paths::is_absent_error(&e) => Ok(None),
            Err(e) => Err(open_error(e)),
        }
    }

    fn original(&self) -> Result<bool> {
        let _parent = self.origin.parent(Some(self.backup.source.parent))?;
        match open(&self.origin.path, 0, false) {
            Ok(f) => { self.verify(&f, &self.origin.path).map_err(|_| err(OCCUPIED))?; Ok(true) }
            Err(e) if paths::is_absent_error(&e) => Ok(false),
            Err(e) => Err(open_error(e)),
        }
    }
}

/// The intent is already durable. Reopen everything, including the vault. Only handles are used for the rename.
pub(crate) fn place(env: &Env, op_id: &str, item: &ItemRecord) -> io::Result<()> {
    let v = Location::check(env, op_id, item, env.protected, true).map_err(io::Error::other)?;
    let _parent = v.origin.parent(Some(v.backup.source.parent)).map_err(io::Error::other)?;
    let f = paths::open_pinned(&v.origin.path)?;
    v.verify(&f, &v.origin.path).map_err(io::Error::other)?;
    paths::rename_into(&f, &v.vault.dir, v.path.file_name().unwrap())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Position { Stored, Original }

/// Only settle a rename from positive evidence on one side. An absent disk is never an absent payload.
pub(crate) fn position(env: &Env, op_id: &str, item: &ItemRecord, protected: bool) -> Result<Position> {
    let v = Location::check(env, op_id, item, protected, false)?;
    if v.payload(false)?.is_some() { return Ok(Position::Stored); }
    if v.original()? { return Ok(Position::Original); }
    Err(err(MISSING))
}

pub(crate) fn check_restore(env: &Env, op_id: &str, item: &ItemRecord, protected: bool) -> Result<Position> {
    let v = Location::check(env, op_id, item, protected, false)?;
    match (v.payload(false)?.is_some(), v.original()?) {
        (true, false) => Ok(Position::Stored),
        (false, true) => Ok(Position::Original),
        (true, true) => Err(err(OCCUPIED)),
        (false, false) => Err(err(MISSING)),
    }
}

// shortcut: only the same original parent and a free name are supported on secondary volumes.
// Add remapping or directory merges only with equivalent handle and crash checks.
pub(crate) fn restore(env: &Env, op_id: &str, item: &ItemRecord) -> Result<()> {
    let v = Location::check(env, op_id, item, env.protected, true)?;
    let (parent, _) = v.origin.parent(Some(v.backup.source.parent))?;
    let Some(f) = v.payload(true)? else {
        return if v.original()? { Ok(()) } else { Err(err(MISSING)) };
    };
    if !paths::free(&v.origin.path).map_err(invalid)? { return Err(err(OCCUPIED)); }
    paths::rename_into(&f, &parent, v.origin.path.file_name().ok_or_else(|| err(UNSAFE))?)
        .map_err(|e| if matches!(e.raw_os_error(), Some(80 | 183)) { err(OCCUPIED) } else { e.into() })
}

/// A purge intent permits a missing slot only after we have reverified the volume, vault and owner.
/// An unverified item prevents recording the initial purge decision for the entire operation.
pub(crate) fn purge(env: &Env, op_id: &str, item: &ItemRecord, execute: bool) -> Result<()> {
    let v = Location::check(env, op_id, item, env.protected, true)?;
    let Some(f) = v.payload(true)? else {
        if v.backup.purging || item.restore == Some(crate::model::RestoreStatus::Restored) || v.original()? {
            return Ok(());
        }
        return Err(err(MISSING));
    };
    if item.restore == Some(crate::model::RestoreStatus::Restored) { return Err(err(MODIFIED)); }
    if execute {
        if !v.backup.purging { return Err(err(UNSAFE)); }
        if v.folder { paths::consume_pinned(&f, &v.path)?; } else { paths::delete_any(&f)?; }
    }
    Ok(())
}

/// Reject mixed semantics and duplicate claims before a manifest is used, including by the retention sweep.
pub(crate) fn validate(op: &crate::model::Operation) -> Result<()> {
    use crate::model::{ItemStatus, VOLUME_SCHEMA};
    let has_routes = op.schema == VOLUME_SCHEMA && op.volume_policy;
    if op.schema == VOLUME_SCHEMA && !has_routes { return Err(err(UNSAFE)); }
    if let Some(plan) = &op.plan {
        if plan.schema > VOLUME_SCHEMA || plan.schema == VOLUME_SCHEMA && !has_routes { return Err(err(UNSAFE)); }
        for c in &plan.candidates {
            if op.volume_policy && c.no_copy { return Err(err(UNSAFE)); }
            if let Some(v) = &c.volume
                && (!has_routes || plan.schema != VOLUME_SCHEMA || c.id != ops::target_key(&c.target)
                    || ops::path_id(&c.ident) != Some(v.object) || file_target(&c.target).is_err())
            {
                return Err(err(UNSAFE));
            }
        }
    }
    let mut ids = std::collections::HashSet::new();
    let mut slots = std::collections::HashSet::new();
    let mut objects = std::collections::HashSet::new();
    for i in &op.items {
        if op.volume_policy && i.no_copy.is_some() { return Err(err(UNSAFE)); }
        let Some(b) = &i.volume_backup else { continue };
        let (path, _) = file_target(&i.target)?;
        split(path)?;
        if !has_routes || i.candidate_id != ops::target_key(&i.target) || !ids.insert(&i.candidate_id)
            || i.quarantine.is_some() || i.reg_backup.is_some() || i.displaced.is_some()
            || b.purging && op.backup_deleted.is_none() || i.payload_id != Some(b.source.object)
            || !matches!(i.status, ItemStatus::InProgress | ItemStatus::Removed)
            || !slots.insert(&b.slot) || !objects.insert((&b.source.volume.guid, b.source.object.index))
            || b.source.object.volume != b.vault.volume || b.source.parent.volume != b.vault.volume
            || b.store.volume == b.vault.volume
        {
            return Err(err(UNSAFE));
        }
        slot_name(&op.id, &b.slot, b.store, b.source.object)?;
    }
    Ok(())
}

pub(crate) fn preflight(env: &Env, target: &Target, expected: &Source) -> Result<()> {
    let source = probe(env, target, expected.object)?;
    if &source != expected || storage(env)?.volume == expected.object.volume { return Err(err(DIFFERENT)); }
    Ok(())
}
