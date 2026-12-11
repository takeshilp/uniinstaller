//! Path helpers: lexical comparison, canonical form, file identity, safe walk, move and restore.
use crate::model::{DirPrint, FileId, ItemStatus, RestoreStatus};
use crate::safety::{DATA_DIR_NAMES, DOC_EXT};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use windows::Wdk::Storage::FileSystem::{FileRenameInformation, NtSetInformationFile};
use windows::Win32::Foundation::{HANDLE, RtlNtStatusToDosError};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
    FILE_DISPOSITION_INFO_EX_FLAGS, FILE_NAME_NORMALIZED, FILE_RENAME_INFO, FileDispositionInfo, FileDispositionInfoEx, GETFINALPATHNAMEBYHANDLE_FLAGS,
    GetFileInformationByHandle, GetFinalPathNameByHandleW, SetFileInformationByHandle, VOLUME_NAME_DOS,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;

pub const REPARSE_ATTR: u32 = 0x400;

fn strip_verbatim(s: &str) -> String {
    if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{r}")
    } else if let Some(r) = s.strip_prefix(r"\\?\") {
        r.to_string()
    } else {
        s.to_string()
    }
}

/// Normal form for comparison only: separators, verbatim prefix, `.`/`..`, trailing `\`, lowercase.
pub fn norm(p: &Path) -> String {
    let s = strip_verbatim(&p.to_string_lossy().replace('/', "\\"));
    let unc = s.starts_with(r"\\");
    let mut stack: Vec<&str> = Vec::new();
    for part in s.split('\\').filter(|x| !x.is_empty() && *x != ".") {
        if part == ".." {
            if stack.len() > 1 {
                stack.pop();
            }
        } else {
            stack.push(part);
        }
    }
    let mut out = stack.join("\\");
    if unc {
        out = format!(r"\\{out}");
    } else if stack.len() == 1 && out.ends_with(':') {
        out.push('\\');
    }
    out.to_lowercase()
}

fn prefix_of(parent: &Path) -> String {
    let n = norm(parent);
    if n.ends_with('\\') { n } else { format!("{n}\\") }
}

/// Strict: `C:\App` is not inside `C:\Apple`, and a path is not inside itself.
pub fn is_inside(child: &Path, parent: &Path) -> bool {
    norm(child).starts_with(&prefix_of(parent))
}

pub fn same_or_inside(child: &Path, parent: &Path) -> bool {
    norm(child) == norm(parent) || is_inside(child, parent)
}

/// `X:\...` only. UNC and relative paths are false.
pub fn is_local_abs(p: &Path) -> bool {
    let b = norm(p).into_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

pub fn is_drive_root(p: &Path) -> bool {
    is_local_abs(p) && norm(p).len() == 3
}

/// Any reparse tag counts (junction, symlink, cloud placeholder, mount point).
pub fn is_reparse(p: &Path) -> io::Result<bool> {
    Ok(fs::symlink_metadata(p)?.file_attributes() & REPARSE_ATTR != 0)
}

/// `fs::canonicalize` of the deepest existing ancestor, remaining components appended verbatim, `\\?\` stripped.
pub fn canonical(p: &Path) -> io::Result<PathBuf> {
    let mut rest: Vec<OsString> = Vec::new();
    let mut cur = p.to_path_buf();
    let base = loop {
        match fs::canonicalize(&cur) {
            Ok(c) => break c,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let name = cur.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no existing ancestor"))?.to_os_string();
                rest.push(name);
                cur = cur.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no existing ancestor"))?.to_path_buf();
            }
            Err(e) => return Err(e),
        }
    };
    let mut out = PathBuf::from(strip_verbatim(&base.to_string_lossy()));
    for r in rest.iter().rev() {
        out.push(r);
    }
    Ok(out)
}

/// False for `.`/`..` components, components ending with `.` or a space, and any path whose canonical
/// form differs from itself (8.3 names, junctions, symlinks, SUBST).
pub fn is_canonical(p: &Path) -> bool {
    let s = strip_verbatim(&p.to_string_lossy());
    for part in s.split(['\\', '/']).filter(|x| !x.is_empty()) {
        if part == "." || part == ".." || part.ends_with('.') || part.ends_with(' ') {
            return false;
        }
    }
    match canonical(p) {
        Ok(c) => norm(&c) == norm(p),
        Err(_) => false,
    }
}

pub fn file_id(p: &Path) -> io::Result<FileId> {
    let f = fs::OpenOptions::new()
        .access_mode(0x80) // FILE_READ_ATTRIBUTES
        .share_mode(7)
        .custom_flags(0x0200_0000 | 0x0020_0000) // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
        .open(p)?;
    Ok(id_of(&info(&f)?))
}

pub fn mtime_ms(md: &fs::Metadata) -> u64 {
    md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Walk {
    pub files: u64,
    /// Every entry's length, folder index sizes included; part of the fingerprint, so plans made by older builds still compare equal.
    pub bytes: u64,
    /// Every entry but folders: the size shown to the user.
    pub file_bytes: u64,
    pub newest_mtime: u64,
    pub user_data: bool,
    /// First 10 files named like an uninstaller (`unins*.exe`), in the sequential walk's order.
    pub uninstallers: Vec<PathBuf>,
    pub truncated: bool,
}

impl Walk {
    pub fn print(&self) -> DirPrint {
        DirPrint { files: self.files, bytes: self.bytes, newest_mtime: self.newest_mtime }
    }
}

pub fn is_uninstaller_name(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with("unins") && n.ends_with(".exe")
}

/// A tree with up to this many entries is walked on the calling thread only.
const PAR_MIN: u64 = 500;
/// Threads for a larger tree (measured: 8 threads walk Program Files about 4x faster, each still opening every file).
const WALK_THREADS: usize = 8;

// shortcut: a large tree with a read error, more than `limit` entries or two uninstaller names is walked a second time, sequentially, because
// that walk's order decides the first error, the counts at the limit and the uninstaller list; make the threaded walk order-exact if such
// trees turn out common.
/// Iterative walk. A reparse entry is counted but never descended. A tree with more than `PAR_MIN` entries is walked on threads, and the
/// result is always the one the sequential walk (`walk_seq`) gives.
pub fn walk(dir: &Path, limit: u64) -> io::Result<Walk> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(WALK_THREADS);
    if limit <= PAR_MIN || threads < 2 {
        return walk_seq(dir, limit);
    }
    // The sequential walk's first PAR_MIN entries: an error among them is the full walk's first error, and a tree that ends within them is
    // the full walk's result.
    let head = walk_seq(dir, PAR_MIN)?;
    if !head.truncated {
        return Ok(head);
    }
    match walk_par(dir, limit, threads) {
        Some(w) => Ok(w),
        None => walk_seq(dir, limit),
    }
}

/// Depth first: a folder's entries in listing order, its subfolders last listed first. This order decides the first error, a truncated
/// count and `uninstallers`.
fn walk_seq(dir: &Path, limit: u64) -> io::Result<Walk> {
    let mut w = Walk::default();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d)? {
            let entry = entry?;
            let md = fs::symlink_metadata(entry.path())?;
            w.files += 1;
            if w.files > limit {
                w.truncated = true;
                return Ok(w);
            }
            if count_entry(&mut w, &entry, &md) {
                stack.push(entry.path());
            }
        }
    }
    Ok(w)
}

/// One entry's share of a walk after it was counted; true for a folder to descend. A reparse entry adds its size and time only.
fn count_entry(w: &mut Walk, entry: &fs::DirEntry, md: &fs::Metadata) -> bool {
    w.bytes += md.len();
    if !md.is_dir() {
        w.file_bytes += md.len();
    }
    w.newest_mtime = w.newest_mtime.max(mtime_ms(md));
    if md.file_attributes() & REPARSE_ATTR != 0 {
        return false;
    }
    let name = entry.file_name().to_string_lossy().to_lowercase();
    if md.is_dir() {
        if DATA_DIR_NAMES.contains(&name.as_str()) {
            w.user_data = true;
        }
        return true;
    }
    if has_doc_ext(&name) {
        w.user_data = true;
    }
    if is_uninstaller_name(&name) && w.uninstallers.len() < 10 {
        w.uninstallers.push(entry.path());
    }
    false
}

/// `walk_seq`'s result on `threads` threads, one folder level at a time, with the same reads per entry. None when the sequential order
/// decides the result: a read error, more than `limit` entries, or a second uninstaller name.
fn walk_par(dir: &Path, limit: u64, threads: usize) -> Option<Walk> {
    let (seen, names, failed) = (AtomicU64::new(0), AtomicUsize::new(0), AtomicBool::new(false));
    let mut total = Walk::default();
    let mut level = vec![dir.to_path_buf()];
    while !level.is_empty() {
        let next = AtomicUsize::new(0);
        let work = || {
            let (mut w, mut subs) = (Walk::default(), Vec::new());
            while let Some(d) = level.get(next.fetch_add(1, Relaxed)) {
                if failed.load(Relaxed) || par_dir(d, limit, &seen, &names, &mut w, &mut subs).is_err() {
                    failed.store(true, Relaxed);
                    break;
                }
            }
            (w, subs)
        };
        let parts: Vec<(Walk, Vec<PathBuf>)> = std::thread::scope(|s| {
            let others: Vec<_> = (1..threads.min(level.len())).filter_map(|_| std::thread::Builder::new().spawn_scoped(s, work).ok()).collect();
            let mut parts = vec![work()];
            parts.extend(others.into_iter().map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))));
            parts
        });
        if failed.load(Relaxed) {
            return None;
        }
        level = Vec::new();
        for (w, subs) in parts {
            total.files += w.files;
            total.bytes += w.bytes;
            total.file_bytes += w.file_bytes;
            total.newest_mtime = total.newest_mtime.max(w.newest_mtime);
            total.user_data |= w.user_data;
            total.uninstallers.extend(w.uninstallers);
            level.extend(subs);
        }
    }
    Some(total)
}

/// One folder of `walk_par`. Err on a read error, past `limit` entries in all, or at the second uninstaller name.
fn par_dir(d: &Path, limit: u64, seen: &AtomicU64, names: &AtomicUsize, w: &mut Walk, subs: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(d)? {
        let entry = entry?;
        let md = fs::symlink_metadata(entry.path())?;
        w.files += 1;
        if seen.fetch_add(1, Relaxed) >= limit {
            return Err(io::Error::other("more entries than the limit"));
        }
        let had = w.uninstallers.len();
        if count_entry(w, &entry, &md) {
            subs.push(entry.path());
        }
        if w.uninstallers.len() > had && names.fetch_add(1, Relaxed) > 0 {
            return Err(io::Error::other("a second uninstaller name"));
        }
    }
    Ok(())
}

pub fn has_doc_ext(name: &str) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).map(|e| DOC_EXT.contains(&e.to_lowercase().as_str())).unwrap_or(false)
}

/// The restore detail when the destination folder is not itself any more (Russian text in `ui/strings.js`).
pub const REDIRECTED_DETAIL: &str = "blocked: a link or another folder was put in place of the destination folder; nothing was moved";

const DELETE: u32 = 0x0001_0000;
const READ_ATTRIBUTES: u32 = 0x80;
const TRAVERSE: u32 = 0x20;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// The object at `p` itself (a link is opened as the link), for a rename or a delete.
fn open_object(p: &Path) -> io::Result<File> {
    fs::OpenOptions::new().access_mode(DELETE | READ_ATTRIBUTES).share_mode(7).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(p)
}

/// A folder to rename into. A link in its place is followed: the caller's final-path check (restore) sees it.
fn open_dir(p: &Path) -> io::Result<File> {
    fs::OpenOptions::new().access_mode(READ_ATTRIBUTES | TRAVERSE).share_mode(7).custom_flags(BACKUP_SEMANTICS).open(p)
}

pub(crate) fn info(f: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is valid for the lifetime of `f`.
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut info)? };
    Ok(info)
}

/// Why `read_capped` did not return the file's bytes. A fixed code: callers show it, never the OS text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapErr {
    NotFound,
    Io,
    /// A link, a folder or a file with more than one hard link.
    Link,
    TooLarge,
}

/// The bytes of a plain file of at most `max` bytes. Opened as itself (a link is not followed), with the default share mode so a writer's rename over
/// it never fails because a reader has it open; it must be a plain file with one hard link (an elevated reader is never pointed at an admin-only file
/// through a link).
pub fn read_capped(p: &Path, max: u64) -> Result<Vec<u8>, CapErr> {
    use std::io::Read as _;
    let mut f = match fs::OpenOptions::new().read(true).custom_flags(OPEN_REPARSE_POINT).open(p) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(CapErr::NotFound),
        Err(_) => return Err(CapErr::Io),
    };
    let i = info(&f).map_err(|_| CapErr::Io)?;
    if i.dwFileAttributes & (REPARSE_ATTR | 0x10) != 0 || i.nNumberOfLinks != 1 {
        return Err(CapErr::Link);
    }
    if (u64::from(i.nFileSizeHigh) << 32 | u64::from(i.nFileSizeLow)) > max {
        return Err(CapErr::TooLarge);
    }
    let mut bytes = Vec::new();
    (&mut f).take(max + 1).read_to_end(&mut bytes).map_err(|_| CapErr::Io)?;
    if bytes.len() as u64 > max {
        return Err(CapErr::TooLarge);
    }
    Ok(bytes)
}

/// Untrusted text for display: control characters dropped, at most `max` characters (format and bidi characters stay; the GUI makes them visible).
pub fn show_text(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

fn id_of(info: &BY_HANDLE_FILE_INFORMATION) -> FileId {
    FileId { volume: info.dwVolumeSerialNumber, index: ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64 }
}

/// Where the handle really is (a `\\?\` path; compare with `norm`).
pub(crate) fn final_path(f: &File) -> io::Result<PathBuf> {
    let mut buf = vec![0u16; 1024];
    loop {
        // SAFETY: the buffer is passed with its length; the handle is valid for the lifetime of `f`.
        let n = unsafe { GetFinalPathNameByHandleW(HANDLE(f.as_raw_handle()), &mut buf, GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0)) } as usize;
        if n == 0 {
            return Err(io::Error::last_os_error());
        }
        if n < buf.len() {
            return Ok(PathBuf::from(OsString::from_wide(&buf[..n])));
        }
        buf.resize(n + 1, 0);
    }
}

/// Renames the object `f` (opened with DELETE) into the folder `dir` as `name`, relative to that folder's handle: no path is resolved again, so a
/// folder or link swapped into the path after `dir` was opened cannot redirect it. Never replaces (183), never copies across volumes (17).
fn rename_into(f: &File, dir: &File, name: &OsStr) -> io::Result<()> {
    let name: Vec<u16> = name.encode_wide().collect();
    if name.is_empty() || name.iter().any(|&c| c == u16::from(b'\\') || c == u16::from(b'/')) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let head = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let len = (head + name.len() * 2).max(std::mem::size_of::<FILE_RENAME_INFO>()); // shorter is refused with 24
    let mut buf = vec![0u64; len.div_ceil(8)]; // zeroed: Flags (ReplaceIfExists) is 0; 8-byte aligned for the HANDLE field
    let ri = buf.as_mut_ptr() as *mut FILE_RENAME_INFO;
    // SAFETY: `buf` holds at least `len` bytes and is aligned for FILE_RENAME_INFO; the name is copied within it; both handles are valid.
    let status = unsafe {
        (*ri).RootDirectory = HANDLE(dir.as_raw_handle());
        (*ri).FileNameLength = (name.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(), std::ptr::addr_of_mut!((*ri).FileName) as *mut u16, name.len());
        let mut iosb = IO_STATUS_BLOCK::default();
        NtSetInformationFile(HANDLE(f.as_raw_handle()), &mut iosb, ri as *const _, len as u32, FileRenameInformation)
    };
    if status.0 < 0 {
        // SAFETY: converts a status code; no memory is involved.
        return Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32));
    }
    Ok(())
}

// shortcut: path leftovers on another volume than data_dir are Blocked (OtherVolume), add a per-volume quarantine folder if users need it.
/// Moves `src` to `dst` (the quarantine) only if `src` is still the object the revalidation accepted as `id`: Ok(false) when another object is there
/// now, and then nothing was moved. The object is moved by its handle, so a folder swapped into the path cannot redirect the move.
pub fn move_checked(src: &Path, id: FileId, dst: &Path) -> io::Result<bool> {
    let f = open_object(src)?;
    if id_of(&info(&f)?) != id {
        return Ok(false);
    }
    let (Some(dir), Some(name)) = (dst.parent(), dst.file_name()) else { return Err(io::ErrorKind::InvalidInput.into()) };
    rename_into(&f, &open_dir(dir)?, name)?;
    Ok(true)
}

/// Deletes the empty folder `d` through a handle, only when that handle is `d` itself: not a link, not reached through a swapped folder. False when
/// it is not empty (the delete is refused), is something else now, or cannot be deleted.
pub fn remove_empty_dir(d: &Path) -> bool {
    open_plain_dir(d).is_some_and(|f| delete_on_close(&f))
}

/// `d` itself as a plain folder: not a link, and not reached through a link or a swapped folder above it (its handle's final path is `d`).
fn open_plain_dir(d: &Path) -> Option<File> {
    let f = open_object(d).ok()?;
    let plain = info(&f).is_ok_and(|i| i.dwFileAttributes & 0x10 != 0 && i.dwFileAttributes & REPARSE_ATTR == 0);
    (plain && final_path(&f).is_ok_and(|p| norm(&p) == norm(d))).then_some(f)
}

/// A plain folder at exactly this path (see `open_plain_dir`).
pub(crate) fn is_plain_dir_at(d: &Path) -> bool {
    open_plain_dir(d).is_some()
}

/// POSIX delete, as `RemoveDirectoryW` does: the name is gone at once even while another program holds the folder with delete sharing, so its
/// parent can go too. The plain disposition is for a file system without it. Both refuse a non-empty or read-only folder.
fn delete_on_close(f: &File) -> bool {
    let h = HANDLE(f.as_raw_handle());
    let ex = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_INFO_EX_FLAGS(FILE_DISPOSITION_FLAG_DELETE.0 | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0) };
    let plain = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: each buffer has the type its class names and is passed with its size; the handle is valid and was opened with DELETE.
    unsafe {
        SetFileInformationByHandle(h, FileDispositionInfoEx, &ex as *const _ as *const _, std::mem::size_of_val(&ex) as u32)
            .or_else(|_| SetFileInformationByHandle(h, FileDispositionInfo, &plain as *const _ as *const _, std::mem::size_of_val(&plain) as u32))
    }
    .is_ok()
}

/// Moves the quarantined payload `q` back to `original`. Never overwrites. The destination folder must still be itself when the payload moves.
// shortcut: missing parent folders are created by path (`create_dir_all`), so a folder swapped into the path can make a restore create empty folders
// elsewhere (nothing is moved into them: the final-path check refuses); create each level relative to a checked parent handle if that matters.
pub fn restore_path(q: &Path, original: &Path) -> (RestoreStatus, Option<String>) {
    let fail = |e: io::Error| (RestoreStatus::Failed, Some(e.to_string()));
    let (Some(parent), Some(name)) = (original.parent(), original.file_name()) else { return fail(io::ErrorKind::InvalidInput.into()) };
    if let Err(e) = fs::create_dir_all(parent) {
        return fail(e);
    }
    let dir = match open_dir(parent) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    match final_path(&dir) {
        Ok(p) if norm(&p) == norm(parent) => {}
        Ok(_) => return (RestoreStatus::Failed, Some(REDIRECTED_DETAIL.into())),
        Err(e) => return fail(e),
    }
    match open_object(q).and_then(|f| rename_into(&f, &dir, name)) {
        Ok(()) => (RestoreStatus::Restored, None),
        Err(e) if matches!(e.raw_os_error(), Some(80) | Some(183)) => merge_dirs(q, original),
        Err(e) => fail(e),
    }
}

pub(crate) fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).map(|m| m.is_dir() && m.file_attributes() & REPARSE_ATTR == 0).unwrap_or(false)
}

fn merge_dirs(q: &Path, original: &Path) -> (RestoreStatus, Option<String>) {
    if !(is_real_dir(q) && is_real_dir(original)) {
        return (RestoreStatus::Conflict, Some("target exists".into()));
    }
    let Ok(rd) = fs::read_dir(q) else {
        return (RestoreStatus::Failed, Some("cannot read quarantine dir".into()));
    };
    let mut conflict = false;
    for e in rd.flatten() {
        let (st, _) = restore_path(&e.path(), &original.join(e.file_name()));
        conflict |= st != RestoreStatus::Restored;
    }
    if !conflict && fs::remove_dir(q).is_ok() {
        (RestoreStatus::Restored, None)
    } else {
        (RestoreStatus::Conflict, Some("some entries already exist; kept in quarantine".into()))
    }
}

pub fn io_status(e: &io::Error) -> ItemStatus {
    match e.raw_os_error() {
        Some(5) => ItemStatus::AccessDenied,
        Some(32) | Some(33) => ItemStatus::Locked,
        // Service control: cannot stop (invalid control, timeout, cannot accept a control) is Locked; already marked for deletion is
        // gone. 1060 (the SCM does not know a service whose key exists) is not mapped: it stays a failure. File operations never
        // return these codes.
        Some(1052) | Some(1053) | Some(1061) => ItemStatus::Locked,
        Some(2) | Some(3) | Some(1072) => ItemStatus::NotFound,
        _ => ItemStatus::Failed,
    }
}

/// Creates a directory junction with `cmd /C mklink /J` (no admin needed). Used by the sandbox and tests.
pub fn make_junction(link: &Path, target: &Path) -> io::Result<()> {
    let fix = |p: &Path| p.to_string_lossy().replace('/', "\\");
    let out = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(fix(link)).arg(fix(target)).output()?;
    if out.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&out.stderr).to_string())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn norm_and_inside() {
        assert_eq!(norm(Path::new(r"C:\App\")), r"c:\app");
        assert_eq!(norm(Path::new("C:/App/./x/../y")), r"c:\app\y");
        assert_eq!(norm(Path::new(r"\\?\C:\App")), r"c:\app");
        assert_eq!(norm(Path::new(r"\\?\UNC\srv\sh")), r"\\srv\sh");
        assert_eq!(norm(Path::new(r"C:\")), r"c:\");
        assert!(is_inside(Path::new(r"C:\App\x"), Path::new(r"c:\APP\")));
        assert!(!is_inside(Path::new(r"C:\Apple"), Path::new(r"C:\App")));
        assert!(!is_inside(Path::new(r"C:\App"), Path::new(r"C:\App")));
        assert!(same_or_inside(Path::new(r"C:\App"), Path::new(r"C:\App")));
        assert!(is_inside(Path::new(r"C:\x"), Path::new(r"C:\")));
        assert!(is_local_abs(Path::new(r"C:\x")));
        assert!(!is_local_abs(Path::new(r"\\srv\sh\x")));
        assert!(!is_local_abs(Path::new(r"x\y")));
        assert!(is_drive_root(Path::new(r"D:\")));
        assert!(!is_drive_root(Path::new(r"D:\x")));
    }

    #[test]
    fn canonical_detects_alias() {
        let t = tempfile::tempdir().unwrap();
        let root = canonical(t.path()).unwrap();
        let real = root.join("real");
        fs::create_dir_all(real.join("sub")).unwrap();
        assert!(is_canonical(&real));
        assert!(is_canonical(&real.join("missing").join("deeper")));
        let alias = root.join("alias");
        make_junction(&alias, &real).unwrap();
        assert!(!is_canonical(&alias));
        assert!(!is_canonical(&alias.join("sub")));
        assert!(!is_canonical(&root.join("real.")));
        assert!(!is_canonical(&root.join("real ")));
        assert!(!is_canonical(&root.join("a").join("..").join("real")));
    }

    #[test]
    fn file_id_works_for_dirs_and_junctions() {
        let t = tempfile::tempdir().unwrap();
        let root = canonical(t.path()).unwrap();
        let real = root.join("real");
        fs::create_dir_all(&real).unwrap();
        fs::write(root.join("f.txt"), b"x").unwrap();
        let link = root.join("link");
        make_junction(&link, &real).unwrap();
        let d = file_id(&real).unwrap();
        let l = file_id(&link).unwrap();
        let f = file_id(&root.join("f.txt")).unwrap();
        assert_eq!(d.volume, f.volume);
        assert_ne!(d.index, l.index, "junction is opened as itself, not followed");
        assert_ne!(d.index, f.index);
        assert!(is_reparse(&link).unwrap());
        assert!(!is_reparse(&real).unwrap());
    }

    #[test]
    fn move_never_overwrites_and_restore_merges() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        fs::write(r.join("a"), b"1").unwrap();
        fs::write(r.join("b"), b"2").unwrap();
        assert!(move_checked(&r.join("a"), file_id(&r.join("a")).unwrap(), &r.join("b")).is_err());
        assert_eq!(fs::read(r.join("b")).unwrap(), b"2");
        // dir merge: original already has one of the two children
        fs::create_dir_all(r.join("q/d")).unwrap();
        fs::write(r.join("q/d/x"), b"q").unwrap();
        fs::write(r.join("q/d/y"), b"q").unwrap();
        fs::create_dir_all(r.join("o/d")).unwrap();
        fs::write(r.join("o/d/x"), b"orig").unwrap();
        let (st, _) = restore_path(&r.join("q/d"), &r.join("o/d"));
        assert_eq!(st, RestoreStatus::Conflict);
        assert_eq!(fs::read(r.join("o/d/x")).unwrap(), b"orig");
        assert_eq!(fs::read(r.join("o/d/y")).unwrap(), b"q");
        assert!(r.join("q/d/x").exists());
    }

    #[test]
    fn walk_counts_flags_and_skips_links() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        fs::create_dir_all(r.join("app/Saves")).unwrap();
        fs::create_dir_all(r.join("outside")).unwrap();
        fs::write(r.join("outside/keep.txt"), b"keep").unwrap();
        fs::write(r.join("app/a.exe"), b"abc").unwrap();
        fs::write(r.join("app/unins000.exe"), b"").unwrap();
        make_junction(&r.join("app/link"), &r.join("outside")).unwrap();
        let w = walk(&r.join("app"), 1000).unwrap();
        assert!(w.user_data);
        assert_eq!(w.uninstallers.len(), 1);
        assert_eq!(w.files, 4); // a.exe, unins000.exe, Saves, link
        assert_eq!(w.file_bytes, 3); // a.exe only: folders' index sizes are not shown as size
        assert!(!w.truncated);
        assert!(walk(&r.join("app"), 2).unwrap().truncated);
    }

    /// Renames `dir` away to `<dir>.real` and puts a junction to `decoy` (or, without one, a new real folder) in its place.
    fn swap(dir: &Path, decoy: Option<&Path>) -> PathBuf {
        let away = PathBuf::from(format!("{}.real", dir.display()));
        fs::rename(dir, &away).unwrap();
        match decoy {
            Some(d) => make_junction(dir, d).unwrap(),
            None => fs::create_dir(dir).unwrap(),
        }
        away
    }

    fn entries(d: &Path) -> usize {
        fs::read_dir(d).unwrap().count()
    }

    #[test]
    fn rename_into_stays_in_the_opened_folder() {
        for junction in [true, false] {
            let t = tempfile::tempdir().unwrap();
            let r = canonical(t.path()).unwrap();
            let (dst, decoy, f) = (r.join("dst"), r.join("decoy"), r.join("f"));
            fs::create_dir(&dst).unwrap();
            fs::create_dir(&decoy).unwrap();
            fs::write(&f, b"x").unwrap();
            let dir = open_dir(&dst).unwrap();
            let away = swap(&dst, junction.then_some(decoy.as_path()));
            rename_into(&open_object(&f).unwrap(), &dir, OsStr::new("f")).unwrap();
            assert_eq!(fs::read(away.join("f")).unwrap(), b"x", "junction {junction}");
            assert_eq!((entries(&decoy), entries(&dst)), (0, 0), "junction {junction}");
            assert!(!f.exists());
            // a bare name only
            for bad in ["", r"a\b", "a/b"] {
                assert_eq!(rename_into(&open_object(&away.join("f")).unwrap(), &dir, OsStr::new(bad)).unwrap_err().kind(), io::ErrorKind::InvalidInput);
            }
        }
    }

    #[test]
    fn move_checked_moves_only_the_checked_object() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let (a, q, decoy) = (r.join("a"), r.join("q"), r.join("decoy"));
        for d in [&a, &q, &decoy] {
            fs::create_dir(d).unwrap();
        }
        fs::write(a.join("f"), b"checked").unwrap();
        // the object that was checked is moved
        let id = file_id(&a.join("f")).unwrap();
        assert!(move_checked(&a.join("f"), id, &q.join("1_f")).unwrap());
        assert_eq!(fs::read(q.join("1_f")).unwrap(), b"checked");
        assert!(!a.join("f").exists());
        // a junction swapped into the path after the check
        fs::write(a.join("f"), b"checked").unwrap();
        let id = file_id(&a.join("f")).unwrap();
        fs::write(decoy.join("f"), b"other").unwrap();
        let away = swap(&a, Some(&decoy));
        assert!(!move_checked(&a.join("f"), id, &q.join("2_f")).unwrap());
        assert_eq!(fs::read(decoy.join("f")).unwrap(), b"other");
        assert_eq!(fs::read(away.join("f")).unwrap(), b"checked");
        assert_eq!(entries(&q), 1);
        // a real folder swapped into the path
        fs::remove_dir(&a).unwrap();
        fs::rename(&away, &a).unwrap();
        let away = swap(&a, None);
        fs::write(a.join("f"), b"new").unwrap();
        assert!(!move_checked(&a.join("f"), id, &q.join("2_f")).unwrap());
        assert_eq!(fs::read(a.join("f")).unwrap(), b"new");
        assert_eq!(fs::read(away.join("f")).unwrap(), b"checked");
        assert_eq!(entries(&q), 1);
        // a folder item
        let dir = r.join("dir");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("inner"), b"i").unwrap();
        assert!(move_checked(&dir, file_id(&dir).unwrap(), &q.join("3_dir")).unwrap());
        assert_eq!(fs::read(q.join("3_dir").join("inner")).unwrap(), b"i");
        assert!(!dir.exists());
        // a junction item is moved as the link
        let link = r.join("link");
        make_junction(&link, &decoy).unwrap();
        assert!(move_checked(&link, file_id(&link).unwrap(), &q.join("4_link")).unwrap());
        assert!(is_reparse(&q.join("4_link")).unwrap());
        assert!(fs::symlink_metadata(&link).is_err());
        assert_eq!(fs::read(decoy.join("f")).unwrap(), b"other");
    }

    #[test]
    fn remove_empty_dir_only_removes_itself() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let e = r.join("e");
        fs::create_dir(&e).unwrap();
        assert!(remove_empty_dir(&e));
        assert!(fs::symlink_metadata(&e).is_err());
        let full = r.join("full");
        fs::create_dir(&full).unwrap();
        fs::write(full.join("f"), b"x").unwrap();
        assert!(!remove_empty_dir(&full));
        assert_eq!(fs::read(full.join("f")).unwrap(), b"x");
        assert!(!remove_empty_dir(&full.join("f")), "a file is not a folder");
        assert!(full.join("f").exists());
        let (target, j) = (r.join("target"), r.join("j"));
        fs::create_dir(&target).unwrap();
        make_junction(&j, &target).unwrap();
        assert!(!remove_empty_dir(&j));
        assert!(is_reparse(&j).unwrap() && target.is_dir());
        // another program's handle with delete sharing (Explorer, an indexer) does not keep the name, so the parent can go too
        let (outer, inner) = (r.join("outer"), r.join("outer").join("inner"));
        fs::create_dir_all(&inner).unwrap();
        let other = fs::read_dir(&inner).unwrap();
        assert!(remove_empty_dir(&inner));
        assert!(remove_empty_dir(&outer));
        assert!(fs::symlink_metadata(&outer).is_err());
        drop(other);
        let (p, decoy) = (r.join("p"), r.join("decoy"));
        fs::create_dir_all(p.join("e")).unwrap();
        fs::create_dir_all(decoy.join("e")).unwrap();
        let away = swap(&p, Some(&decoy));
        assert!(!remove_empty_dir(&p.join("e")));
        assert!(decoy.join("e").is_dir() && away.join("e").is_dir());
    }

    #[test]
    fn restore_path_refuses_a_redirected_parent() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let (q, p, decoy) = (r.join("q"), r.join("o").join("p"), r.join("decoy"));
        for d in [&q, &p, &decoy] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(q.join("1_f"), b"payload").unwrap();
        swap(&p, Some(&decoy));
        assert_eq!(restore_path(&q.join("1_f"), &p.join("f")), (RestoreStatus::Failed, Some(REDIRECTED_DETAIL.into())));
        assert_eq!(entries(&decoy), 0);
        assert_eq!(fs::read(q.join("1_f")).unwrap(), b"payload");
    }

    /// The statuses `apply` derives from a failed move are the ones `MoveFileExW(src, dst, 0)` gave.
    #[test]
    fn move_checked_errors_are_as_before() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let q = r.join("q");
        fs::create_dir(&q).unwrap();
        let run = |src: &Path, dst: &Path| move_checked(src, file_id(src).unwrap(), dst).unwrap_err();
        // never replaces
        fs::write(r.join("a"), b"1").unwrap();
        fs::write(q.join("a"), b"2").unwrap();
        assert_eq!(run(&r.join("a"), &q.join("a")).raw_os_error(), Some(183));
        assert_eq!(fs::read(q.join("a")).unwrap(), b"2");
        // a file held without delete sharing
        let id = file_id(&r.join("a")).unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(r.join("a")).unwrap();
        let e = move_checked(&r.join("a"), id, &q.join("b")).unwrap_err();
        assert_eq!(io_status(&e), ItemStatus::Locked, "{e}");
        drop(held);
        // a folder with a file open inside, every share flag set
        let dir = r.join("dir");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("f"), b"x").unwrap();
        let inside = fs::OpenOptions::new().read(true).share_mode(7).open(dir.join("f")).unwrap();
        let e = run(&dir, &q.join("dir"));
        assert_eq!(io_status(&e), ItemStatus::AccessDenied, "{e}");
        drop(inside);
        assert!(dir.join("f").exists() && !q.join("dir").exists());
    }

    /// `dirs` folders `dN\eM` with `files` files each (sizes differ), plus `extra` files at relative paths.
    fn tree(root: &Path, dirs: usize, files: usize, extra: &[&str]) {
        for d in 0..dirs {
            let sub = root.join(format!("d{d}")).join(format!("e{}", d % 3));
            fs::create_dir_all(&sub).unwrap();
            for f in 0..files {
                fs::write(sub.join(format!("f{f}.dat")), vec![0u8; f]).unwrap();
            }
        }
        for e in extra {
            let p = root.join(e);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"x").unwrap();
        }
    }

    /// `walk` gives exactly what the sequential walk gives, errors included.
    fn same_as_seq(dir: &Path, limit: u64) -> Result<Walk, String> {
        let seq = walk_seq(dir, limit).map_err(|e| e.to_string());
        assert_eq!(walk(dir, limit).map_err(|e| e.to_string()), seq);
        seq
    }

    #[test]
    fn threaded_walk_equals_sequential() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let root = r.join("app");
        tree(&root, 30, 25, &[r"d3\e0\Saves\s.bin", r"d7\e1\report.docx", r"d9\e0\unins000.exe"]);
        tree(&r.join("outside"), 2, 50, &["unins001.exe", r"Saves\x.bin"]);
        make_junction(&root.join(r"d1\e1\link"), &r.join("outside")).unwrap();
        let seq = same_as_seq(&root, 200_000).unwrap();
        assert!(seq.files > PAR_MIN && !seq.truncated && seq.user_data);
        assert_eq!(seq.uninstallers, vec![root.join(r"d9\e0\unins000.exe")], "the junction is counted, never descended");
        for threads in [2, 4, 8, 8, 8] {
            assert_eq!(walk_par(&root, 200_000, threads), Some(seq.clone()), "{threads} threads");
        }
    }

    #[test]
    fn order_dependent_walks_are_left_to_the_sequential_walk() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        // two uninstaller names: the scan names the first in sequential order
        let two = r.join("two");
        tree(&two, 30, 20, &[r"d2\e2\unins000.exe", r"d20\e2\unins001.exe"]);
        assert_eq!(walk_par(&two, 200_000, 4), None);
        assert_eq!(same_as_seq(&two, 200_000).unwrap().uninstallers.len(), 2);
        // more than ten: the first ten in sequential order
        let many: Vec<String> = (0..12).map(|i| format!(r"d{i}\e{}\unins{i:03}.exe", i % 3)).collect();
        let lots = r.join("lots");
        tree(&lots, 30, 20, &many.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(walk_par(&lots, 200_000, 4), None);
        assert_eq!(same_as_seq(&lots, 200_000).unwrap().uninstallers.len(), 10);
        // over the limit: the counts at the limit in sequential order
        assert_eq!(walk_par(&lots, 600, 4), None);
        let cut = same_as_seq(&lots, 600).unwrap();
        assert!(cut.truncated && cut.files == 601);
        // an unreadable entry: `bad.` exists, but its normalised path does not, so reading it fails as an unreadable entry would
        let verbatim = PathBuf::from(format!(r"\\?\{}", two.join(r"d25\e1\bad.").display()));
        fs::write(&verbatim, b"x").unwrap();
        assert_eq!(walk_par(&two, 200_000, 4), None);
        assert!(same_as_seq(&two, 200_000).is_err(), "the fixture must produce a read error");
        let _ = same_as_seq(&two, 600);
        fs::remove_file(&verbatim).unwrap();
    }

    #[test]
    fn io_status_codes() {
        let st = |c: i32| io_status(&io::Error::from_raw_os_error(c));
        assert_eq!((st(5), st(32), st(33), st(2), st(3)), (ItemStatus::AccessDenied, ItemStatus::Locked, ItemStatus::Locked, ItemStatus::NotFound, ItemStatus::NotFound));
        // Service control: cannot stop (invalid control, timeout, cannot accept a control) is Locked; already marked for deletion is gone.
        assert_eq!((st(1052), st(1053), st(1061)), (ItemStatus::Locked, ItemStatus::Locked, ItemStatus::Locked));
        assert_eq!(st(1072), ItemStatus::NotFound);
        // 1060 (the SCM does not know a service whose key exists) stays a failure.
        assert_eq!(st(1060), ItemStatus::Failed);
        assert_eq!(st(87), ItemStatus::Failed);
    }
}
