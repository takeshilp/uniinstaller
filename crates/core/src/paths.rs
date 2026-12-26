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
use windows::Wdk::Storage::FileSystem::{FileRenameInformation, FileRenameInformationEx, NtSetInformationFile, FILE_RENAME_POSIX_SEMANTICS, FILE_RENAME_REPLACE_IF_EXISTS};
use windows::Win32::Foundation::{HANDLE, RtlNtStatusToDosError};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
    FILE_DISPOSITION_INFO_EX_FLAGS, FILE_NAME_NORMALIZED, FILE_RENAME_INFO, FileDispositionInfo, FileDispositionInfoEx, GETFINALPATHNAMEBYHANDLE_FLAGS,
    GetDriveTypeW, GetFileInformationByHandle, GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, SetFileInformationByHandle, VOLUME_NAME_DOS,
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

/// Expand 8.3 components without accepting a junction's resolved target as the intended folder.
pub(crate) fn long_name(p: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    let w = crate::wide(p);
    let mut buf = vec![0u16; 1024];
    // SAFETY: `w` is NUL-terminated and the buffer is passed with its length.
    let n = unsafe { GetLongPathNameW(windows::core::PCWSTR(w.as_ptr()), Some(&mut buf)) } as usize;
    (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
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

/// What a look at a path found. `Unknown` is "could not look": access denied, an untrusted junction (448, RedirectionGuard), a sharing
/// violation, an unreachable share. `Path::exists` and `is_file` fold it into "no", which is wrong wherever "present" protects something and
/// wherever "present" grants something; every existence check says which way `Unknown` goes (docs/redirection-guard.md, the site table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Absent,
    File,
    Dir,
    Unknown,
}

/// An error that means the name cannot be there: "no such file or path", an invalid name, not a directory, too long. Every other error is
/// "could not look".
pub fn is_absent_error(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(2 | 3 | 123 | 161 | 206 | 267))
}

/// The `Look` of a metadata result.
pub fn look_of(r: &io::Result<fs::Metadata>) -> Look {
    match r {
        // a junction is a symlink to Rust's `is_dir`, but its own attributes say folder
        Ok(m) if m.is_dir() || m.file_attributes() & 0x10 != 0 => Look::Dir,
        Ok(_) => Look::File,
        Err(e) if is_absent_error(e) => Look::Absent,
        Err(_) => Look::Unknown,
    }
}

/// Looks at `p`, following a link at the end (a dangling link is Absent).
pub fn look(p: &Path) -> Look {
    look_of(&fs::metadata(p))
}

/// Looks at `p` itself: a link at the end is not followed (a link, even a dangling one, is a File or a Dir by its own attributes).
pub fn look_link(p: &Path) -> Look {
    look_of(&fs::symlink_metadata(p))
}

/// Absent for certain: the one answer that may stand for "gone" (a dangling reference, a missing file). `Unknown` is not absent.
pub fn absent(p: &Path) -> bool {
    look(p) == Look::Absent
}

/// `present` for the object itself: a link at the end is not followed (a dangling link is present).
pub fn present_link(p: &Path) -> bool {
    look_link(p) != Look::Absent
}

/// Class C (an id loop `while exists { n += 1 }`): true when nothing is at `p`, false when something is, an error when it cannot be looked at (the
/// loop would never end on a path it cannot see).
pub fn free(p: &Path) -> io::Result<bool> {
    match look_link(p) {
        Look::Absent => Ok(true),
        Look::File | Look::Dir => Ok(false),
        Look::Unknown => Err(io::Error::other(format!("cannot look at {}", p.display()))),
    }
}

/// Not Absent: present, or cannot be told. For checks where presence protects.
pub fn present(p: &Path) -> bool {
    look(p) != Look::Absent
}

/// Any reparse tag counts (junction, symlink, cloud placeholder, mount point).
pub fn is_reparse(p: &Path) -> io::Result<bool> {
    Ok(fs::symlink_metadata(p)?.file_attributes() & REPARSE_ATTR != 0)
}

/// What one link read found (`resolve_links`).
#[derive(Debug)]
pub enum Read {
    /// There, and not a mount point.
    NotLink,
    /// The name is not there.
    NotFound,
    /// A mount point (junction) with this substitute name, as stored (`\??\X:\...`).
    Mount(String),
    Err(io::Error),
}

/// `ERROR_UNTRUSTED_MOUNT_POINT`: RedirectionGuard refused a junction made without administrator rights (docs/redirection-guard.md).
pub const UNTRUSTED_MOUNT_POINT: i32 = 448;
/// `ERROR_CANT_RESOLVE_FILENAME`: too many links, or a loop.
const CANT_RESOLVE: i32 = 1921;
/// Substitutions `resolve_links` makes before it gives up (Windows itself allows 63 reparse points in one path).
const MAX_LINKS: u32 = 63;

fn untrusted() -> io::Error {
    io::Error::from_raw_os_error(UNTRUSTED_MOUNT_POINT)
}

/// `X:` and the components of a local absolute path; `.` and `..` components and components ending in `.` or a space are refused (448): Windows would
/// read them differently from the text.
fn drive_and_components(s: &str) -> io::Result<(String, Vec<String>)> {
    let s = strip_verbatim(&s.replace('/', "\\"));
    let b = s.as_bytes();
    if !(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\') {
        return Err(untrusted());
    }
    let comps: Vec<String> = s[3..].split('\\').filter(|c| !c.is_empty()).map(str::to_string).collect();
    if comps.iter().any(|c| c == "." || c == ".." || c.ends_with('.') || c.ends_with(' ')) {
        return Err(untrusted());
    }
    Ok((s[..2].to_string(), comps))
}

/// The one accepted form of a mount point's target: the substitute name `\??\X:\...`. Every other form (UNC, `GLOBALROOT`, `Volume{..}`, `RPC Control`,
/// a relative name) is 448.
fn target_of(sub: &str) -> io::Result<(String, Vec<String>)> {
    let rest = sub.strip_prefix(r"\??\").ok_or_else(untrusted)?;
    drive_and_components(rest)
}

// shortcut: each link is read and the result used later with no handle held, so a link swapped in between is not noticed here; every destructive step
// still acts through checked handles (`move_checked`, `restore_path`) and `is_canonical` refuses a path with a link in it, so this is analysis only; no upgrade needed.
// shortcut: only mount points (junctions) are resolved; a symbolic link is not refused by the guard, so it never gets here, and its behaviour under the guard is not measured.
/// Walks `p` (a local absolute path) from the drive root and replaces every mount point on the way by its target, until none is left. `read` says what
/// each prefix is. Pure: nothing is opened here. A missing component ends the walk (the rest is appended as written, like `canonical`). At most
/// 63 substitutions, else 1921; a target of any other form than `\??\X:\...` and every other reparse tag is 448.
pub fn resolve_links(p: &Path, read: &dyn Fn(&Path) -> Read) -> io::Result<PathBuf> {
    let (mut drive, mut comps) = drive_and_components(&p.to_string_lossy())?;
    let mut substitutions = 0u32;
    'restart: loop {
        let mut cur = PathBuf::from(format!("{drive}\\"));
        for i in 0..comps.len() {
            cur.push(&comps[i]);
            match read(&cur) {
                Read::NotLink => {}
                Read::NotFound => break,
                Read::Mount(t) => {
                    substitutions += 1;
                    if substitutions > MAX_LINKS {
                        return Err(io::Error::from_raw_os_error(CANT_RESOLVE));
                    }
                    let (d, mut c) = target_of(&t)?;
                    c.extend_from_slice(&comps[i + 1..]);
                    (drive, comps) = (d, c);
                    continue 'restart;
                }
                Read::Err(e) => return Err(e),
            }
        }
        let mut out = PathBuf::from(format!("{drive}\\"));
        out.extend(&comps);
        return Ok(out);
    }
}

/// The oracle of `resolve_links`: opens `p` itself (no link is followed; attributes only) and reads its reparse data. Not a reparse point (4390) is
/// `NotLink`, a missing name `NotFound`; any tag but a mount point is 448.
pub fn read_mount_point(p: &Path) -> Read {
    use windows::Win32::System::IO::DeviceIoControl;
    const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
    const MAX: usize = 16 * 1024;
    let f = match fs::OpenOptions::new().access_mode(READ_ATTRIBUTES).share_mode(7).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(p) {
        Ok(f) => f,
        Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => return Read::NotFound,
        Err(e) => return Read::Err(e),
    };
    let mut buf = vec![0u8; MAX];
    let mut n = 0u32;
    // SAFETY: the buffer has MAX bytes and is passed with that size; the handle is valid for the call.
    let r = unsafe { DeviceIoControl(HANDLE(f.as_raw_handle()), FSCTL_GET_REPARSE_POINT, None, 0, Some(buf.as_mut_ptr().cast()), MAX as u32, Some(&mut n), None) };
    if let Err(e) = r {
        return if e.code().0 as u32 & 0xFFFF == 4390 { Read::NotLink } else { Read::Err(io::Error::from_raw_os_error((e.code().0 as u32 & 0xFFFF) as i32)) };
    }
    buf.truncate(n as usize);
    parse_mount_point(&buf).map_or_else(|| Read::Err(untrusted()), Read::Mount)
}

/// The reparse data of a mount point whose substitute name is `\??\<target>` and print name `<target>` (the layout `parse_mount_point` reads).
fn mount_point_data(target: &str) -> Vec<u8> {
    let enc = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let (sub, print) = (enc(&format!(r"\??\{target}")), enc(target));
    let mut b = Vec::new();
    b.extend_from_slice(&TAG_MOUNT_POINT.to_le_bytes());
    b.extend_from_slice(&((8 + sub.len() + 2 + print.len() + 2) as u16).to_le_bytes()); // data length: the four offsets and lengths plus both names and their NULs
    b.extend_from_slice(&[0, 0]);
    for v in [0u16, sub.len() as u16, (sub.len() + 2) as u16, print.len() as u16] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&sub);
    b.extend_from_slice(&[0, 0]);
    b.extend_from_slice(&print);
    b.extend_from_slice(&[0, 0]);
    b
}

/// A junction at `link` (a new folder) to `target`, made by the calling thread's token, in this process (no `cmd`, so a thread that impersonates a
/// standard user makes a junction that RedirectionGuard counts as untrusted). Lab and tests only.
pub fn make_mount_point(link: &Path, target: &Path) -> io::Result<()> {
    use windows::Win32::System::IO::DeviceIoControl;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    fs::create_dir(link)?;
    let made = (|| {
        let f = fs::OpenOptions::new().write(true).share_mode(7).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(link)?;
        let data = mount_point_data(&target.to_string_lossy());
        let mut n = 0u32;
        // SAFETY: the buffer holds a complete mount point reparse record and is passed with its length; the handle is valid for the call.
        unsafe { DeviceIoControl(HANDLE(f.as_raw_handle()), FSCTL_SET_REPARSE_POINT, Some(data.as_ptr().cast()), data.len() as u32, None, 0, Some(&mut n), None) }
            .map_err(|e| io::Error::from_raw_os_error((e.code().0 as u32 & 0xFFFF) as i32))
    })();
    if made.is_err() {
        let _ = fs::remove_dir(link);
    }
    made
}

const TAG_MOUNT_POINT: u32 = 0xA000_0003;

/// The substitute name of a mount point's reparse data; None for any other tag or a buffer that does not hold what it says.
fn parse_mount_point(b: &[u8]) -> Option<String> {
    let u16_at = |o: usize| b.get(o..o + 2).map(|x| u16::from_le_bytes([x[0], x[1]]) as usize);
    if u32::from_le_bytes(b.get(0..4)?.try_into().ok()?) != TAG_MOUNT_POINT {
        return None;
    }
    let (off, len) = (u16_at(8)?, u16_at(10)?);
    let raw = b.get(16 + off..16 + off + len)?;
    if len == 0 || len % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16(&units).ok()
}

/// `canonical` resolves a refused (448) path this many times at most, then gives up (a path that keeps being refused after its links were replaced).
const MAX_RESOLVES: u32 = 8;

#[allow(clippy::disallowed_methods, reason = "the one place that canonicalizes")]
/// `fs::canonicalize` of the deepest existing ancestor, remaining components appended verbatim, `\\?\` stripped. In a process with RedirectionGuard
/// a junction made without administrator rights gives 448; its target is then read by hand (`resolve_links`, mount points only) and the walk goes on
/// with the resolved path: the answer is the same as without the guard.
pub fn canonical(p: &Path) -> io::Result<PathBuf> {
    let mut rest: Vec<OsString> = Vec::new();
    let mut cur = p.to_path_buf();
    let mut resolves = 0u32;
    let base = loop {
        match fs::canonicalize(&cur) {
            Ok(c) => break c,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let name = cur.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no existing ancestor"))?.to_os_string();
                rest.push(name);
                cur = cur.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no existing ancestor"))?.to_path_buf();
            }
            Err(e) if e.raw_os_error() == Some(UNTRUSTED_MOUNT_POINT) && resolves < MAX_RESOLVES => {
                resolves += 1;
                cur = resolve_links(&cur, &read_mount_point)?;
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
    read_bounded(p, max, false)
}

/// For a path derived from untrusted data. A replaced parent must not redirect the read.
pub(crate) fn read_capped_at(p: &Path, max: u64) -> Result<Vec<u8>, CapErr> {
    if !is_local_abs(p) || crate::who::device_like(p)
        || p.components().any(|c| matches!(c, std::path::Component::ParentDir)
            || matches!(c, std::path::Component::Normal(s) if s.to_string_lossy().contains(':'))) {
        return Err(CapErr::Link);
    }
    // Inspect from the drive down before opening any payload. A parent junction can lead outside
    // the profile even if the final file is plain. The open handle below checks the path again.
    for component in p.ancestors().collect::<Vec<_>>().into_iter().rev() {
        match fs::symlink_metadata(component) {
            Ok(md) if md.file_attributes() & (REPARSE_ATTR | 0x1000 | 0x40000 | 0x400000) == 0 => {}
            Ok(_) => return Err(CapErr::Link),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(CapErr::NotFound),
            Err(_) => return Err(CapErr::Io),
        }
    }
    read_bounded(p, max, true)
}

fn read_bounded(p: &Path, max: u64, exact: bool) -> Result<Vec<u8>, CapErr> {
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
    if exact && !final_path(&f).is_ok_and(|found| norm(&found) == norm(p)) {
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

pub(crate) fn id_of(info: &BY_HANDLE_FILE_INFORMATION) -> FileId {
    FileId { volume: info.dwVolumeSerialNumber, index: ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64 }
}

/// Where the handle really is (a `\\?\` path; compare with `norm`).
pub(crate) fn final_path(f: &File) -> io::Result<PathBuf> {
    final_name(f, VOLUME_NAME_DOS)
}

pub(crate) fn final_guid_path(f: &File) -> io::Result<PathBuf> {
    final_name(f, windows::Win32::Storage::FileSystem::VOLUME_NAME_GUID)
}

fn final_name(f: &File, volume: GETFINALPATHNAMEBYHANDLE_FLAGS) -> io::Result<PathBuf> {
    let mut buf = vec![0u16; 1024];
    loop {
        // SAFETY: the buffer is passed with its length; the handle is valid for the lifetime of `f`.
        let n = unsafe { GetFinalPathNameByHandleW(HANDLE(f.as_raw_handle()), &mut buf, GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | volume.0)) } as usize;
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
pub(crate) fn rename_into(f: &File, dir: &File, name: &OsStr) -> io::Result<()> {
    rename_at(f, dir, name, false)
}

fn rename_at(f: &File, dir: &File, name: &OsStr, replace: bool) -> io::Result<()> {
    let name: Vec<u16> = name.encode_wide().collect();
    if name.is_empty() || name.iter().any(|&c| c == u16::from(b'\\') || c == u16::from(b'/')) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let head = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let len = (head + name.len() * 2).max(std::mem::size_of::<FILE_RENAME_INFO>()); // shorter is refused with 24
    let mut buf = vec![0u64; len.div_ceil(8)]; // zeroed, 8-byte aligned for the HANDLE field
    let ri = buf.as_mut_ptr() as *mut FILE_RENAME_INFO;
    // SAFETY: `buf` holds at least `len` bytes and is aligned for FILE_RENAME_INFO; the name is copied within it; both handles are valid.
    let status = unsafe {
        (*ri).Anonymous.ReplaceIfExists = replace;
        (*ri).RootDirectory = HANDLE(dir.as_raw_handle());
        (*ri).FileNameLength = (name.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(), std::ptr::addr_of_mut!((*ri).FileName) as *mut u16, name.len());
        let mut iosb = IO_STATUS_BLOCK::default();
        let status = NtSetInformationFile(HANDLE(f.as_raw_handle()), &mut iosb, ri as *const _, len as u32, FileRenameInformation);
        // A shared reader of a mutable record can still have the old version open. Leave that
        // handle on the old bytes. Never request replacement for a move, restore or new export.
        if replace && status.0 < 0 && RtlNtStatusToDosError(status) == 5 {
            (*ri).Anonymous.Flags = FILE_RENAME_REPLACE_IF_EXISTS | FILE_RENAME_POSIX_SEMANTICS;
            NtSetInformationFile(HANDLE(f.as_raw_handle()), &mut iosb, ri as *const _, len as u32, FileRenameInformationEx)
        } else {
            status
        }
    };
    if status.0 < 0 {
        // SAFETY: converts a status code; no memory is involved.
        return Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32));
    }
    Ok(())
}

/// Publish a newly generated report only after the bytes are on disk. Pin the selected directory
/// and use the same file handle for the location check, write, rename and any cleanup on error.
pub(crate) fn write_new_report(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish(path, &path.with_extension("tmp"), &[bytes], false)
}

/// Only for our own mutable records, never for a quarantine move, restore or a new export.
/// A fresh, exclusively opened sibling avoids truncating a linked temp or sharing a writer's file.
pub(crate) fn write_record(path: &Path, parts: &[&[u8]]) -> io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // An 8.3 TEMP is common on Windows. The handle checks below still reject redirected folders.
    let expanded = path.parent().and_then(Path::to_str).filter(|s| s.contains('~'))
        .and_then(long_name).and_then(|dir| path.file_name().map(|name| Path::new(&dir).join(name)));
    let path = expanded.as_deref().unwrap_or(path);
    let token = NEXT.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".uni-{:x}-{:x}-{token:x}.tmp", std::process::id(), crate::now_ms()));
    publish(path, &tmp, parts, true)
}

/// Keep the actual directory at its expected path while publishing a file or holding a journal lock.
pub(crate) fn pin_dir_at(parent: &Path) -> io::Result<File> {
    let dir = fs::OpenOptions::new().access_mode(READ_ATTRIBUTES | TRAVERSE).share_mode(3)
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(parent)?;
    let attrs = info(&dir)?.dwFileAttributes;
    if attrs & 0x10 == 0 || attrs & REPARSE_ATTR != 0 || norm(&final_path(&dir)?) != norm(parent) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(dir)
}

fn publish(path: &Path, tmp: &Path, parts: &[&[u8]], replace: bool) -> io::Result<()> {
    use std::io::Write;
    use windows::Win32::Foundation::GENERIC_WRITE;

    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else { return Err(io::ErrorKind::InvalidInput.into()) };
    let dir = pin_dir_at(parent)?;
    let mut f = fs::OpenOptions::new().create_new(true).write(true).share_mode(0)
        .access_mode(GENERIC_WRITE.0 | READ_ATTRIBUTES | DELETE).open(tmp)?;
    let mut publish = || {
        if norm(&final_path(&f)?) != norm(tmp) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        for bytes in parts {
            f.write_all(bytes)?;
        }
        f.sync_all()?;
        rename_at(&f, &dir, name, replace)
    };
    let result = publish();
    if result.is_err() {
        delete_on_close(&f);
    }
    result
}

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

/// The result of `delete_checked` and `finish_tomb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    /// Everything is deleted.
    Done,
    /// Another object is at the path (or at the tomb's name): nothing was touched.
    Other,
    /// The folder was renamed to its tomb and the delete failed part-way; the folder is back under its own name, partly deleted.
    Partly,
    /// The delete failed part-way and the folder could not be renamed back: it stays under its tomb name for the next apply to finish.
    Stranded,
}

/// A folder opened as itself, held without delete sharing: while the handle lives nobody else can rename or delete it, and no folder above it can be
/// renamed. DELETE access, so this handle renames and deletes it.
pub(crate) fn open_pinned(p: &Path) -> io::Result<File> {
    fs::OpenOptions::new().access_mode(DELETE | READ_ATTRIBUTES).share_mode(3).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(p)
}

/// Deletes the object of `f` through its handle: POSIX semantics (the name is gone at once), read-only files and folders included. The plain
/// disposition is the fallback for a file system without the extended one.
pub(crate) fn delete_any(f: &File) -> io::Result<()> {
    let h = HANDLE(f.as_raw_handle());
    let ex = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_INFO_EX_FLAGS(FILE_DISPOSITION_FLAG_DELETE.0 | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0 | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0) };
    let plain = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: each buffer has the type its class names and is passed with its size; the handle is valid and was opened with DELETE.
    unsafe {
        SetFileInformationByHandle(h, FileDispositionInfoEx, &ex as *const _ as *const _, std::mem::size_of_val(&ex) as u32)
            .or_else(|_| SetFileInformationByHandle(h, FileDispositionInfo, &plain as *const _ as *const _, std::mem::size_of_val(&plain) as u32))
    }
    .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
}

/// Whether the volume of `f` is a local NTFS volume: the file system is `NTFS` and the drive is not a network drive. Only then the identity and lock
/// facts a delete without a copy relies on hold (docs/no-copy.md); an error is "cannot tell", and the caller treats it as no.
// shortcut: the drive type is read from the drive letter (or the volume GUID) of the final path, so a network drive mapped into a folder of a local
// NTFS volume reads as local if Windows reports its volume that way; upgrade: `FileRemoteProtocolInfo` once a measurement on such a mount shows it.
pub fn local_ntfs(f: &File) -> io::Result<bool> {
    let mut fs_name = [0u16; 32];
    // SAFETY: the buffer is passed with its length; the handle is valid for the lifetime of `f`.
    unsafe { GetVolumeInformationByHandleW(HANDLE(f.as_raw_handle()), None, None, None, None, Some(&mut fs_name[..])) }.map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))?;
    let n = fs_name.iter().position(|&c| c == 0).unwrap_or(fs_name.len());
    if !String::from_utf16_lossy(&fs_name[..n]).eq_ignore_ascii_case("NTFS") {
        return Ok(false);
    }
    let fp = final_path(f)?.to_string_lossy().into_owned();
    let root: Vec<u16> = match fp.strip_prefix(r"\\?\") {
        Some(r) if r.len() >= 3 && r.as_bytes()[1] == b':' && r.as_bytes()[2] == b'\\' => format!("{}\\", &r[..2]),
        Some(r) if r.starts_with("Volume{") => match r.find('\\') {
            Some(i) => format!(r"\\?\{}\", &r[..i]),
            None => return Ok(false),
        },
        _ => return Ok(false), // a UNC path or anything else
    }
    .encode_utf16()
    .chain(Some(0))
    .collect();
    // SAFETY: the root is a NUL-terminated wide string that lives through the call.
    let kind = unsafe { GetDriveTypeW(windows::core::PCWSTR(root.as_ptr())) };
    Ok(matches!(kind, 2 | 3)) // DRIVE_REMOVABLE, DRIVE_FIXED
}

/// `local_ntfs` of the object at `p` (opened as itself, attributes only, so a protected object is no problem). Unreadable counts as no.
pub fn local_ntfs_at(p: &Path) -> bool {
    fs::OpenOptions::new().access_mode(READ_ATTRIBUTES).share_mode(7).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(p).and_then(|f| local_ntfs(&f)).unwrap_or(false)
}

/// Deletes `src` for good, only if it is still the object accepted as `id` (nothing is copied anywhere). Another object at the path: `Gone::Other` and
/// nothing is touched. A file or a link goes through its own handle (a link as the link, never its target). A folder (`tomb` is its short name in the
/// same parent, journalled by the caller first) is held without delete sharing, renamed to the tomb through that handle, emptied child by child and
/// then deleted through the same handle: a folder with an open file inside fails the rename (error 5) with nothing deleted, and a folder swapped into
/// the path later is never reached by path. A failure part-way renames the folder back under its own name when it can (`Partly`), else it stays
/// under the tomb (`Stranded`).
// shortcut: an interrupted folder delete (a crash between the rename and the last child) is finished only by the next apply of that operation, never
// by a scan, a purge or a start-up sweep; upgrade: a sweep of `~uni<n>` tombs if users report stranded ones.
// shortcut: a delete that fails part-way renames the folder back partly deleted; the item says so and is not retried; upgrade: a delete that
// is retried where it stopped, if partly deleted folders show up in practice.
pub fn delete_checked(src: &Path, id: FileId, tomb: Option<&OsStr>) -> io::Result<Gone> {
    let probe = open_object(src)?;
    let i = info(&probe)?;
    if id_of(&i) != id {
        return Ok(Gone::Other);
    }
    if i.dwFileAttributes & 0x10 == 0 || i.dwFileAttributes & REPARSE_ATTR != 0 {
        delete_any(&probe)?;
        return Ok(Gone::Done);
    }
    drop(probe);
    let (Some(parent), Some(tomb), Some(name)) = (src.parent(), tomb, src.file_name()) else { return Err(io::ErrorKind::InvalidInput.into()) };
    let pin = open_pinned(src)?;
    if id_of(&info(&pin)?) != id {
        return Ok(Gone::Other);
    }
    let dir = open_dir(parent)?;
    rename_into(&pin, &dir, tomb)?;
    let at = parent.join(tomb);
    if consume(&pin, &at).is_ok() {
        return Ok(Gone::Done);
    }
    Ok(if rename_into(&pin, &dir, name).is_ok() { Gone::Partly } else { Gone::Stranded })
}

/// The children of the pinned tomb `at` one by one (a folder child with `remove_dir_all`, which does not follow links; anything else through its own
/// handle), then the tomb itself through the pin.
fn consume(pin: &File, at: &Path) -> io::Result<()> {
    if !final_path(pin).is_ok_and(|p| norm(&p) == norm(at)) {
        return Err(io::Error::other("the held folder is not at its tomb name"));
    }
    consume_pinned(pin, at)
}

/// The caller must pin a plain directory, verify its identity and compare the final name through the same handle.
pub(crate) fn consume_pinned(pin: &File, at: &Path) -> io::Result<()> {
    for e in fs::read_dir(at)? {
        let p = e?.path();
        let md = fs::symlink_metadata(&p)?;
        if md.is_dir() && md.file_attributes() & REPARSE_ATTR == 0 {
            fs::remove_dir_all(&p)?;
        } else {
            delete_any(&open_object(&p)?)?;
        }
    }
    delete_any(pin)
}

/// Finishes a delete that `delete_checked` left under its tomb name: only a plain folder at exactly `<dir>/<tomb>` whose identity is `id`, held as above.
/// Anything else is `Gone::Other` and nothing is touched. A failure keeps the folder under the tomb (`Stranded`).
pub fn finish_tomb(dir: &Path, tomb: &OsStr, id: FileId) -> io::Result<Gone> {
    let at = dir.join(tomb);
    let pin = open_pinned(&at)?;
    let i = info(&pin)?;
    if id_of(&i) != id || i.dwFileAttributes & 0x10 == 0 || i.dwFileAttributes & REPARSE_ATTR != 0 || !final_path(&pin).is_ok_and(|p| norm(&p) == norm(&at)) {
        return Ok(Gone::Other);
    }
    Ok(if consume(&pin, &at).is_ok() { Gone::Done } else { Gone::Stranded })
}

// shortcut: one DELETE open per offered path, so an oplock on the file may break for that instant (as `rm.rs` does when it moves the file), upgrade: ask for
// the rights with a query-only access check if a program is seen to react.
/// True when this process cannot delete or move `p` itself: the apply's own open (`open_object`, DELETE access, the object itself, no data access) is
/// refused with error 5. Any other error (a sharing violation, a missing path) is "not denied": the apply reports those as it does today. Nothing is
/// deleted, moved or changed, and the handle is closed at once.
pub fn delete_denied(p: &Path) -> bool {
    matches!(open_object(p), Err(e) if e.raw_os_error() == Some(5))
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
pub fn is_plain_dir_at(d: &Path) -> bool {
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
// Closed for a junction made without rights: the helper runs with RedirectionGuard, which refuses to traverse it (error 448), and nothing is created.
pub fn restore_path(q: &Path, original: &Path) -> (RestoreStatus, Option<String>) {
    // an untrusted link in the way (RedirectionGuard refuses to traverse it) is the redirected-folder answer, not a bare error code
    let fail = |e: io::Error| {
        let detail = if e.raw_os_error() == Some(UNTRUSTED_MOUNT_POINT) { REDIRECTED_DETAIL.to_string() } else { e.to_string() };
        (RestoreStatus::Failed, Some(detail))
    };
    let (Some(parent), Some(name)) = (original.parent(), original.file_name()) else { return fail(io::ErrorKind::InvalidInput.into()) };
    if let Err(e) = fs::create_dir_all(parent) {
        // the parent is itself an untrusted junction: `create_dir_all` cannot see it as a folder and reports "already exists"
        if e.raw_os_error() == Some(183) && is_reparse(parent).unwrap_or(false) {
            return fail(io::Error::from_raw_os_error(UNTRUSTED_MOUNT_POINT));
        }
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

/// The entries of a folder: `None` when it is certainly not there, an error when it cannot be listed (class E: an unreadable list is not an empty one).
pub fn read_dir_opt(p: &Path) -> io::Result<Option<fs::ReadDir>> {
    match fs::read_dir(p) {
        Ok(rd) => Ok(Some(rd)),
        Err(e) if is_absent_error(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// `Some(true)` for a plain folder (not a link), `Some(false)` for anything else that is there or is not, `None` when it cannot be looked at.
pub(crate) fn real_dir_state(p: &Path) -> Option<bool> {
    match fs::symlink_metadata(p) {
        Ok(m) => Some(m.is_dir() && m.file_attributes() & REPARSE_ATTR == 0),
        Err(e) if is_absent_error(&e) => Some(false),
        Err(_) => None,
    }
}

/// A plain folder; one that cannot be looked at is not (a merge or a grant needs a certain yes).
pub(crate) fn is_real_dir(p: &Path) -> bool {
    real_dir_state(p) == Some(true)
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

/// A path that is there but cannot be looked at, even by an administrator: the same "could not look" an untrusted junction gives (error 448).
#[cfg(test)]
pub(crate) fn denied() -> Option<PathBuf> {
    ["WPSettings.dat", "IndexerVolumeGuid", "tracking.log", "SPP"].iter().map(|n| Path::new(r"C:\System Volume Information").join(n)).find(|p| look(p) == Look::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Existence idioms that fold "could not look" into "no": `metadata(..).is_ok()` and its kin. The clippy ban (clippy.toml) covers `Path::exists`
    /// and friends; this scan covers the `fs::` functions. Test modules are not scanned. Allowed: a line with a reason below.
    #[test]
    fn no_metadata_existence_idioms() {
        // (file, text of the line, why it may stay)
        const ALLOWED: &[(&str, &str, &str)] = &[
            ("finder.rs", "File::open(path).and_then(|f| f.take(URL_CAP)", "a read of a file, not an existence check: an unreadable file is the error"),
            ("store.rs", "std::fs::symlink_metadata(d).is_err()", "create-if-absent of the store's own folders: Unknown goes on to create_dir, which fails the same way"),
        ];
        fn files(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    files(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut all = Vec::new();
        files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        assert!(all.len() > 40);
        let marker = ["#[cfg(test)]", "mod tests {"].join("\n");
        let mut bad = Vec::new();
        for f in all {
            let src = fs::read_to_string(&f).unwrap().replace("\r\n", "\n");
            let body = src.split(&marker).next().unwrap();
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            for (n, line) in body.lines().enumerate() {
                let t = line.trim_start();
                if t.starts_with("//") {
                    continue;
                }
                let metadata = line.contains("metadata(");
                let open = line.contains("File::open(") || line.contains(".open(");
                let verdict = line.contains(".is_ok()") || line.contains(".is_err()") || line.contains(".ok().is_some()") || line.contains(".ok().is_none()");
                if (metadata || open) && verdict && !ALLOWED.iter().any(|(file, text, _)| *file == name && line.contains(text)) {
                    bad.push(format!("{name}:{}: {t}", n + 1));
                }
            }
        }
        assert!(bad.is_empty(), "an existence idiom that reads \"could not look\" as \"no\"; use paths::look, or list it in ALLOWED with a reason:\n{}", bad.join("\n"));
    }

    #[test]
    fn look_tells_absent_from_cannot_look() {
        let err = |c: i32| -> io::Result<fs::Metadata> { Err(io::Error::from_raw_os_error(c)) };
        for c in [2, 3, 123, 161, 206, 267] {
            assert_eq!(look_of(&err(c)), Look::Absent, "{c}");
        }
        for c in [5, 32, 21, 53, 448, 1920, 1921] {
            assert_eq!(look_of(&err(c)), Look::Unknown, "{c}");
        }
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("f"), b"x").unwrap();
        assert_eq!((look(t.path()), look(&t.path().join("f")), look(&t.path().join("nope")), look(&t.path().join(r"f\x"))), (Look::Dir, Look::File, Look::Absent, Look::Absent), "a file used as a folder is absent");
        assert!(free(&t.path().join("nope")).unwrap() && !free(t.path()).unwrap());
        assert!(read_dir_opt(&t.path().join("nope")).unwrap().is_none() && read_dir_opt(t.path()).unwrap().is_some());
        assert_eq!((real_dir_state(t.path()), real_dir_state(&t.path().join("f")), real_dir_state(&t.path().join("nope"))), (Some(true), Some(false), Some(false)));
        // a junction is a folder by its own attributes
        let target = t.path().join("target");
        fs::create_dir(&target).unwrap();
        make_junction(&t.path().join("j"), &target).unwrap();
        assert_eq!(look_link(&t.path().join("j")), Look::Dir);
        assert_eq!(real_dir_state(&t.path().join("j")), Some(false));
        let Some(d) = denied() else {
            eprintln!("skipped: no path that is denied to this account was found under System Volume Information");
            return;
        };
        let d = d.as_path();
        assert_eq!((look(d), look_link(d), present(d), present_link(d), absent(d)), (Look::Unknown, Look::Unknown, true, true, false));
        assert!(free(d).is_err());
        assert!(read_dir_opt(d.parent().unwrap()).is_err(), "an unreadable folder is an error, not an empty list");
        assert!(!is_real_dir(d) && real_dir_state(d).is_none());
    }

    /// A fake file system for `resolve_links`: `links` maps a prefix to its substitute name; a prefix in `missing` is not there; others are plain.
    fn walker<'a>(links: &'a [(&'a str, &'a str)], missing: &'a [&'a str]) -> impl Fn(&Path) -> Read + 'a {
        move |p: &Path| {
            let n = norm(p);
            if let Some((_, t)) = links.iter().find(|(l, _)| norm(Path::new(l)) == n) {
                return if *t == "<err>" { Read::Err(io::Error::from_raw_os_error(5)) } else { Read::Mount((*t).to_string()) };
            }
            if missing.iter().any(|m| norm(Path::new(m)) == n) { Read::NotFound } else { Read::NotLink }
        }
    }

    fn resolved(p: &str, links: &[(&str, &str)], missing: &[&str]) -> Result<String, i32> {
        resolve_links(Path::new(p), &walker(links, missing)).map(|r| r.to_string_lossy().into_owned()).map_err(|e| e.raw_os_error().unwrap_or(-1))
    }

    #[test]
    fn resolver_table() {
        // a plain path, a link in the middle, a link at the end, a chain
        assert_eq!(resolved(r"C:\a\b", &[], &[]).unwrap(), r"C:\a\b");
        assert_eq!(resolved(r"C:\u\j\x", &[(r"C:\u\j", r"\??\C:\real\t")], &[]).unwrap(), r"C:\real\t\x");
        assert_eq!(resolved(r"C:\u\j", &[(r"C:\u\j", r"\??\D:\t")], &[]).unwrap(), r"D:\t");
        assert_eq!(resolved(r"C:\u\j\x", &[(r"C:\u\j", r"\??\C:\k"), (r"C:\k", r"\??\C:\real")], &[]).unwrap(), r"C:\real\x");
        // the target is itself under a link elsewhere
        assert_eq!(resolved(r"C:\j\x", &[(r"C:\j", r"\??\C:\a\k"), (r"C:\a\k", r"\??\C:\z")], &[]).unwrap(), r"C:\z\x");
        // a missing component ends the walk; the rest is appended as written
        assert_eq!(resolved(r"C:\u\j\missing\y", &[(r"C:\u\j", r"\??\C:\t")], &[r"C:\t\missing"]).unwrap(), r"C:\t\missing\y");
        assert_eq!(resolved(r"C:\nothing\y", &[], &[r"C:\nothing"]).unwrap(), r"C:\nothing\y");
        // verbatim and slashes
        assert_eq!(resolved(r"\\?\C:\u\j/x", &[(r"C:\u\j", r"\??\C:\t")], &[]).unwrap(), r"C:\t\x");
        // 63 links resolve, the 64th and a loop do not (1921)
        let names: Vec<(String, String)> = (0..64).map(|i| (format!(r"C:\l{i}"), format!(r"\??\C:\l{}", i + 1))).collect();
        let chain = |n: usize| -> Vec<(&str, &str)> { names[..n].iter().map(|(a, b)| (a.as_str(), b.as_str())).collect() };
        assert_eq!(resolved(r"C:\l0", &chain(63), &[]).unwrap(), r"C:\l63");
        assert_eq!(resolved(r"C:\l0", &chain(64), &[]).unwrap_err(), 1921);
        assert_eq!(resolved(r"C:\a", &[(r"C:\a", r"\??\C:\b"), (r"C:\b", r"\??\C:\a")], &[]).unwrap_err(), 1921, "a loop");
        // refused (448) before anything is read: `.`, `..`, a trailing dot or space, a relative or UNC path
        for bad in [r"C:\a\..\b", r"C:\a\.\b", r"C:\a.\b", r"C:\a \b", r"x\y", r"\\srv\sh\x"] {
            assert_eq!(resolved(bad, &[], &[]).unwrap_err(), 448, "{bad}");
        }
        // every target form but `\??\X:\...` is refused
        for t in [r"\??\UNC\srv\sh", r"\??\GLOBALROOT\Device\x", r"\??\Volume{1234}\", r"\RPC Control\x", r"C:\plain", r"\??\C:\a\..\b", r"\??\C:\a.\b", r"\??\", "", r"\??\1:\x"] {
            assert_eq!(resolved(r"C:\j\x", &[(r"C:\j", t)], &[]).unwrap_err(), 448, "{t:?}");
        }
        // a read error stops the walk and is passed on
        assert_eq!(resolved(r"C:\j\x", &[(r"C:\j", "<err>")], &[]).unwrap_err(), 5);
    }

    #[test]
    fn mount_point_data_round_trips() {
        let d = mount_point_data(r"C:\Some Folder\x");
        assert_eq!(parse_mount_point(&d).as_deref(), Some(r"\??\C:\Some Folder\x"));
        assert_eq!(u16::from_le_bytes([d[4], d[5]]) as usize, d.len() - 8);
    }

    #[test]
    fn mount_point_data_is_parsed_strictly() {
        let data = |tag: u32, sub: &str| {
            let units: Vec<u8> = sub.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            let mut b = Vec::new();
            b.extend(tag.to_le_bytes());
            b.extend(((units.len() + 12) as u16).to_le_bytes());
            b.extend([0, 0]);
            b.extend([0, 0]);
            b.extend((units.len() as u16).to_le_bytes());
            b.extend((units.len() as u16 + 2).to_le_bytes());
            b.extend([0, 0]);
            b.extend(&units);
            b
        };
        assert_eq!(parse_mount_point(&data(0xA000_0003, r"\??\C:\t")).as_deref(), Some(r"\??\C:\t"));
        assert_eq!(parse_mount_point(&data(0xA000_000C, r"\??\C:\t")), None, "a symbolic link tag");
        assert_eq!(parse_mount_point(&data(0x8000_0017, r"\??\C:\t")), None, "another tag");
        assert_eq!(parse_mount_point(&data(0xA000_0003, "")), None, "an empty name");
        assert_eq!(parse_mount_point(&[]), None);
        assert_eq!(parse_mount_point(&data(0xA000_0003, r"\??\C:\t")[..20]), None, "a buffer shorter than it says");
    }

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

    /// Denies the current user DELETE on `p` (and FILE_DELETE_CHILD on `parent`, a folder); the ACEs go on drop, even when the test fails.
    struct DenyDelete(Vec<PathBuf>);

    impl DenyDelete {
        fn new(p: &Path, parent: &Path) -> DenyDelete {
            let user = std::env::var("USERNAME").unwrap();
            for (path, right) in [(p, "(DE)"), (parent, "(DC)")] {
                let out = std::process::Command::new("icacls").arg(path).arg("/deny").arg(format!("{user}:{right}")).output().unwrap();
                assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
            }
            DenyDelete(vec![p.to_path_buf(), parent.to_path_buf()])
        }
    }

    impl Drop for DenyDelete {
        fn drop(&mut self) {
            let user = std::env::var("USERNAME").unwrap_or_default();
            for p in &self.0 {
                let _ = std::process::Command::new("icacls").arg(p).arg("/remove:d").arg(&user).output();
            }
        }
    }

    /// The probe says "denied" exactly when the apply's move fails with error 5, on a file and a folder with the deny and on the plain ones.
    #[test]
    fn delete_denied_agrees_with_the_move() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let q = r.join("q");
        fs::create_dir(&q).unwrap();
        let mut guards = Vec::new();
        for (kind, deny) in [("file", true), ("dir", true), ("file", false), ("dir", false)] {
            let parent = r.join(format!("{kind}-{deny}"));
            fs::create_dir(&parent).unwrap();
            let p = parent.join("item");
            if kind == "file" {
                fs::write(&p, b"x").unwrap();
            } else {
                fs::create_dir(&p).unwrap();
            }
            if deny {
                guards.push(DenyDelete::new(&p, &parent));
            }
            let probe = delete_denied(&p);
            let id = file_id(&p).unwrap();
            let moved = move_checked(&p, id, &q.join(format!("{kind}-{deny}")));
            assert_eq!(probe, matches!(&moved, Err(e) if e.raw_os_error() == Some(5)), "{kind} deny {deny}: {moved:?}");
            assert_eq!(probe, deny, "{kind} deny {deny}");
            assert_eq!(fs::symlink_metadata(&p).is_ok(), deny, "a denied item stays, a plain one moved");
        }
        assert!(!delete_denied(&r.join("missing")), "a missing path is not denied");
        drop(guards);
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
    fn report_publication_never_replaces_files_or_follows_a_swapped_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = canonical(tmp.path()).unwrap();
        let dir = root.join("reports");
        fs::create_dir(&dir).unwrap();
        let path = dir.join("test.csv");
        let work = path.with_extension("tmp");
        fs::write(&work, b"existing").unwrap();
        assert_eq!(write_new_report(&path, b"test").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&work).unwrap(), b"existing");
        fs::remove_file(&work).unwrap();
        write_new_report(&path, b"complete").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"complete");
        assert_eq!(write_new_report(&path, b"replacement").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"complete");
        assert_eq!(look_link(&work), Look::Absent);
        let link = root.join("link");
        make_junction(&link, &dir).unwrap();
        assert!(write_new_report(&link.join("elsewhere.csv"), b"no").is_err());
        assert_eq!(entries(&dir), 1);
    }

    #[test]
    fn replacing_a_record_preserves_readers_and_never_redirects_or_overwrites_an_export() {
        use std::io::Read;
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("store");
        fs::create_dir(&dir).unwrap();
        let record = dir.join("settings.json");
        write_record(&record, &[b"old"]).unwrap();
        let mut reader = File::open(&record).unwrap();
        write_record(&record, &[b"n", b"ew"]).unwrap();
        let mut old = String::new();
        reader.read_to_string(&mut old).unwrap();
        assert_eq!(old, "old");
        let canonical = canonical(&record).unwrap();
        assert!(write_new_report(&canonical, b"export").is_err());
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(&record).unwrap();
        assert!(write_record(&record, &[b"locked"]).is_err());
        drop(held);
        let link = t.path().join("alias");
        make_junction(&link, &dir).unwrap();
        assert!(write_record(&link.join("settings.json"), &[b"redirected"]).is_err());
        assert_eq!(fs::read(&record).unwrap(), b"new");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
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
    fn delete_checked_refuses_another_object_and_deletes_a_link_as_a_link() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let (a, decoy) = (r.join("a"), r.join("decoy"));
        fs::create_dir(&a).unwrap();
        fs::create_dir(&decoy).unwrap();
        fs::write(decoy.join("keep"), b"k").unwrap();
        // another object at the path: nothing is touched
        fs::write(a.join("f"), b"x").unwrap();
        let id = file_id(&a.join("f")).unwrap();
        fs::remove_file(a.join("f")).unwrap();
        fs::write(a.join("f"), b"new").unwrap();
        assert_eq!(delete_checked(&a.join("f"), id, None).unwrap(), Gone::Other);
        assert_eq!(fs::read(a.join("f")).unwrap(), b"new");
        // the object that was checked goes, a read-only file too
        let mut perm = fs::metadata(a.join("f")).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(a.join("f"), perm).unwrap();
        assert_eq!(delete_checked(&a.join("f"), file_id(&a.join("f")).unwrap(), None).unwrap(), Gone::Done);
        assert!(fs::symlink_metadata(a.join("f")).is_err());
        // a junction is deleted as the link: its target survives
        let link = r.join("link");
        make_junction(&link, &decoy).unwrap();
        assert_eq!(delete_checked(&link, file_id(&link).unwrap(), None).unwrap(), Gone::Done);
        assert!(fs::symlink_metadata(&link).is_err());
        assert_eq!(fs::read(decoy.join("keep")).unwrap(), b"k", "the target of the link is untouched");
        // a folder needs a tomb name
        assert!(delete_checked(&decoy, file_id(&decoy).unwrap(), None).is_err());
        assert!(decoy.join("keep").exists());
    }

    #[test]
    fn delete_checked_takes_a_whole_tree_with_every_attribute() {
        use std::os::windows::process::CommandExt;
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let tree = r.join("tree");
        fs::create_dir_all(tree.join("sub").join("deep")).unwrap();
        fs::write(tree.join("sub").join("deep").join("ro.txt"), b"ro").unwrap();
        fs::write(tree.join("hidden.txt"), b"h").unwrap();
        // read-only, hidden and system attributes on files and a folder
        let attrib = |p: &Path, flags: &[&str]| {
            let ok = std::process::Command::new("attrib").args(flags).arg(p).creation_flags(0x0800_0000).status().unwrap().success();
            assert!(ok);
            let a = fs::symlink_metadata(p).unwrap().file_attributes();
            assert!(flags.iter().all(|f| a & match *f { "+R" => 1, "+H" => 2, _ => 4 } != 0), "{flags:?} set on {}", p.display());
        };
        attrib(&tree.join("sub").join("deep").join("ro.txt"), &["+R"]);
        attrib(&tree.join("hidden.txt"), &["+S", "+H"]);
        attrib(&tree.join("sub").join("deep"), &["+R"]);
        // a junction inside points at a folder that must survive
        let outside = r.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep"), b"k").unwrap();
        make_junction(&tree.join("j"), &outside).unwrap();
        let id = file_id(&tree).unwrap();
        assert_eq!(delete_checked(&tree, id, Some(OsStr::new("~uni7"))).unwrap(), Gone::Done);
        assert!(fs::symlink_metadata(&tree).is_err() && fs::symlink_metadata(r.join("~uni7")).is_err(), "nothing is left, no tomb either");
        assert_eq!(fs::read(outside.join("keep")).unwrap(), b"k", "a link inside is never followed");
    }

    #[test]
    fn delete_checked_with_an_open_file_inside_fails_the_rename_and_deletes_nothing() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let tree = r.join("tree");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join("a"), b"a").unwrap();
        fs::write(tree.join("held"), b"h").unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(tree.join("held")).unwrap(); // no delete sharing
        let e = delete_checked(&tree, file_id(&tree).unwrap(), Some(OsStr::new("~uni1"))).unwrap_err();
        assert!(matches!(io_status(&e), ItemStatus::AccessDenied | ItemStatus::Locked), "{e}");
        assert!(tree.join("a").exists() && tree.join("held").exists() && fs::symlink_metadata(r.join("~uni1")).is_err(), "nothing was deleted or renamed");
        drop(held);
        assert_eq!(delete_checked(&tree, file_id(&tree).unwrap(), Some(OsStr::new("~uni1"))).unwrap(), Gone::Done);
    }

    #[test]
    fn a_pinned_folder_cannot_be_opened_for_rename_or_delete_by_anyone_else() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let d = r.join("~uni1");
        fs::create_dir(&d).unwrap();
        let pin = open_pinned(&d).unwrap();
        let e = open_object(&d).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(32), "a second DELETE open is a sharing violation while the pin is held: {e}");
        assert!(fs::rename(&d, r.join("moved")).is_err(), "the held folder cannot be renamed");
        drop(pin);
        assert!(open_object(&d).is_ok());
    }

    #[test]
    fn a_tomb_is_finished_only_when_it_is_the_recorded_folder() {
        let t = tempfile::tempdir().unwrap();
        let r = canonical(t.path()).unwrap();
        let tomb = r.join("~uni3");
        fs::create_dir(&tomb).unwrap();
        fs::write(tomb.join("f"), b"f").unwrap();
        let other = FileId { volume: 1, index: 2 };
        assert_eq!(finish_tomb(&r, OsStr::new("~uni3"), other).unwrap(), Gone::Other, "another identity");
        assert!(tomb.join("f").exists());
        // a link under the tomb's name is not a plain folder
        let decoy = r.join("decoy");
        fs::create_dir(&decoy).unwrap();
        fs::write(decoy.join("keep"), b"k").unwrap();
        let link = r.join("~uni4");
        make_junction(&link, &decoy).unwrap();
        assert_eq!(finish_tomb(&r, OsStr::new("~uni4"), file_id(&link).unwrap()).unwrap(), Gone::Other);
        assert!(decoy.join("keep").exists());
        assert_eq!(finish_tomb(&r, OsStr::new("~uni3"), file_id(&tomb).unwrap()).unwrap(), Gone::Done);
        assert!(fs::symlink_metadata(&tomb).is_err());
    }

    #[test]
    fn local_ntfs_is_true_for_a_folder_on_the_system_drive() {
        let t = tempfile::tempdir().unwrap();
        assert!(local_ntfs_at(t.path()), "the temp folder lies on a local NTFS volume");
        assert!(!local_ntfs_at(&t.path().join("missing")), "an unreadable path counts as no");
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
