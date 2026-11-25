//! Another user's registry hive, read only (docs/profiles.md). A signed-in user's hive is read where Windows loaded it (HKEY_USERS). A signed-out
//! user's NTUSER.DAT and its two logs are copied into a new folder inside an admin-only working folder and the COPY is opened as an application hive
//! with KEY_READ: never mounted under HKEY_USERS, unloaded when its last handle closes or the process ends, deleted after the read. The user's own
//! files are only opened for reading, without following links, and are never loaded or written. The only module that loads a hive (CLAUDE.md rule 1).
// shortcut: the source is open (read, shared for reading only) while it is copied; a sign-in that starts in those milliseconds may fail to load the
// user's hive and Windows may give a temporary profile; upgrade: an oplock that breaks on another open, or a VSS snapshot.
// shortcut: NTUSER.DAT plus logs above 256 MB is not read; raise it after a measurement of real hives.
// shortcut: a copy left by a crashed or killed process stays in the admin-only `hive-tmp` until a later signed-out read sweeps entries older than 10 minutes.
// shortcut: `.blf` and `.regtrans-ms` are not copied, so a user's pending registry transactions are not seen; upgrade: copy them if a measurement shows it matters.
// shortcut: a hive file in use is Skipped even when the user just signed in; the next scan reads it from HKEY_USERS.
// shortcut: `UserHive::open` gives KEY_READ handles, but a returned winreg key could still open a subkey for writing; only `profiles.rs` uses `UserHive`,
// and it only reads (on a copy such a write would land in the copy, which is deleted); add a read-only handle type if another module needs it.
use crate::env::Env;
use crate::model::RegPath;
use crate::paths::{REPARSE_ATTR, norm};
use crate::{elevation, helper, registry, store};
use std::fs;
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, FILE_NAME_NORMALIZED, GetFileInformationByHandle, GetFinalPathNameByHandleW};
use winreg::RegKey;
use winreg::enums::{KEY_ALL_ACCESS, KEY_READ, REG_PROCESS_APPKEY};

pub const HIVE_FILE: &str = "NTUSER.DAT";
pub const WORK_DIR: &str = "hive-tmp";
/// The hive and its logs together. A typical NTUSER.DAT is 1-20 MB with logs of a few MB; 256 MB bounds the copy time and what an elevated scan maps.
pub const MAX_BYTES: u64 = 256 << 20;
/// A regf base block; anything smaller is not a hive.
const MIN_BYTES: u64 = 4096;
const LOGS: [&str; 2] = [".LOG1", ".LOG2"];
const STALE: Duration = Duration::from_secs(600);
const SHARE_READ: u32 = 1;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// The whole gate (like `ops::elevated_store_ok`): the sandbox, or an elevated process whose `data_dir` is the opened protected store.
pub fn may_copy(sandbox: bool, protected: bool, elevated: bool) -> bool {
    sandbox || (protected && elevated)
}

/// The working folder for copies, created on first use, or None when this process may not copy another user's hive.
/// Real system: `<protected store>\hive-tmp`, `root_sddl()` (no user ACE: the user's unelevated processes cannot read a copy), checked every time,
/// fail closed. Sandbox: `<data_dir>\hive-tmp`, no DACL. Sweeps stale copies first.
pub fn work_dir(env: &Env) -> io::Result<Option<PathBuf>> {
    if !may_copy(env.sandbox, env.protected, elevation::is_elevated()) {
        return Ok(None);
    }
    let d = env.data_dir.join(WORK_DIR);
    if env.sandbox {
        fs::create_dir_all(&d)?;
    } else {
        if fs::symlink_metadata(&d).is_err() {
            // A concurrent scan may have created it first; check_dir below decides.
            let _ = store::create_secured(&d, &store::root_sddl());
        }
        store::check_dir(&d, None).map_err(io::Error::other)?;
    }
    sweep(&d);
    Ok(Some(d))
}

/// Removes entries created more than `STALE` ago: copies left by a process that crashed or was killed (its hive unloaded with it). A copy a live scan
/// still has loaded cannot be removed and is tried again next time.
fn sweep(d: &Path) {
    let Ok(rd) = fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.created()).ok().and_then(|c| c.elapsed().ok()).is_some_and(|age| age > STALE);
        if old {
            let _ = if e.file_type().is_ok_and(|t| t.is_dir()) { fs::remove_dir_all(e.path()) } else { fs::remove_file(e.path()) };
        }
    }
}

/// Read-only access to one user's hive: every key is opened with KEY_READ. Field order matters: `root` closes (the hive unloads) before `_work`
/// deletes the copy.
pub struct UserHive {
    root: RegKey,
    base: RegPath,
    _work: Option<WorkDir>,
}

impl UserHive {
    /// A signed-in user's hive where Windows loaded it (`base` = `env.users.child(sid)`), through `registry::open` and its HKEY_USERS guard.
    pub fn loaded(base: &RegPath) -> io::Result<UserHive> {
        Ok(UserHive { root: registry::open(base, KEY_READ)?, base: base.clone(), _work: None })
    }

    /// A private copy of the hive file `src` and its logs, made in a new folder inside `work` and opened as an application hive with KEY_READ;
    /// keys are named under `base` (their HKEY_USERS path).
    pub fn copy_of(src: &Path, work: &Path, base: &RegPath) -> io::Result<UserHive> {
        let dir = work.join(helper::random_hex(16).map_err(io::Error::other)?);
        fs::create_dir(&dir)?;
        let guard = WorkDir(dir.clone());
        let file = dir.join(HIVE_FILE);
        let mut left = MAX_BYTES;
        copy_checked(src, &file, MIN_BYTES, &mut left)?;
        for log in LOGS {
            match copy_checked(&with_suffix(src, log), &with_suffix(&file, log), 0, &mut left) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                r => r?,
            }
        }
        let root = RegKey::load_app_key_with_flags(&file, KEY_READ, REG_PROCESS_APPKEY)
            .map_err(|e| io::Error::new(e.kind(), format!("the copy cannot be opened as a hive: {e}")))?;
        Ok(UserHive { root, base: base.clone(), _work: Some(guard) })
    }

    /// A key strictly below `base`, read only.
    pub fn open(&self, key: &RegPath) -> io::Result<RegKey> {
        let rel = key.below(&self.base).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the key is outside this hive"))?;
        self.root.open_subkey_with_flags(rel.join("\\"), KEY_READ)
    }
}

/// The folder of one copy; removed after the hive is closed (an application hive may unload a moment after its last handle closes).
struct WorkDir(PathBuf);

impl Drop for WorkDir {
    fn drop(&mut self) {
        for _ in 0..40 {
            if fs::remove_dir_all(&self.0).is_ok() || fs::symlink_metadata(&self.0).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn with_suffix(p: &Path, s: &str) -> PathBuf {
    let mut o = p.as_os_str().to_os_string();
    o.push(s);
    PathBuf::from(o)
}

/// One file of the hive, copied through a handle that was checked: not a link, one name, reached by exactly this path, within the size budget.
fn copy_checked(src: &Path, dst: &Path, min: u64, left: &mut u64) -> io::Result<()> {
    let name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let bad = |m: String| io::Error::new(io::ErrorKind::InvalidData, m);
    let f = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(src)
        .map_err(|e| io::Error::new(e.kind(), format!("{name}: {e}")))?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is valid for the lifetime of `f`.
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut info) }.map_err(|e| io::Error::other(format!("{name}: {e}")))?;
    if info.dwFileAttributes & REPARSE_ATTR != 0 {
        return Err(bad(format!("{name} is a link")));
    }
    if info.nNumberOfLinks != 1 {
        return Err(bad(format!("{name} has more than one name (a hard link)")));
    }
    if norm(&final_path(&f)?) != norm(src) {
        return Err(bad(format!("{name} is reached through a link or another name")));
    }
    let size = ((info.nFileSizeHigh as u64) << 32) | info.nFileSizeLow as u64;
    if size < min {
        return Err(bad(format!("{name} is too small to be a hive")));
    }
    let too_big = || io::Error::new(io::ErrorKind::FileTooLarge, "the hive and its logs are larger than 256 MB");
    if size > *left {
        return Err(too_big());
    }
    let mut out = fs::OpenOptions::new().write(true).create_new(true).open(dst)?;
    let n = io::copy(&mut (&f).take(*left + 1), &mut out)?;
    if n > *left {
        return Err(too_big()); // it grew while it was read
    }
    *left -= n;
    Ok(())
}

/// GetFinalPathNameByHandleW with flags 0 (FILE_NAME_NORMALIZED | VOLUME_NAME_DOS), a 1024-unit buffer.
fn final_path(f: &fs::File) -> io::Result<PathBuf> {
    let mut buf = [0u16; 1024];
    // SAFETY: the handle is valid for the lifetime of `f`; the buffer is passed with its length.
    let n = unsafe { GetFinalPathNameByHandleW(HANDLE(f.as_raw_handle()), &mut buf, FILE_NAME_NORMALIZED) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(io::Error::other("the final path of the file cannot be read"));
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

/// A NEW hive file at `path` (an application hive creates a missing file), filled by `fill`: the tests' and the sandbox's stand-in for a signed-out
/// user's NTUSER.DAT. Callers: `sandbox::seed` and tests only. Refuses when `path` or its `.LOG1`/`.LOG2` exist, so it never opens an existing hive
/// (a real user's above all) with write access. Returns once the hive has unloaded (the file opens the way `copy_of` opens it).
pub fn create_new(path: &Path, fill: impl FnOnce(&RegKey) -> io::Result<()>) -> io::Result<()> {
    if [path.to_path_buf(), with_suffix(path, LOGS[0]), with_suffix(path, LOGS[1])].iter().any(|p| fs::symlink_metadata(p).is_ok()) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "the hive file or its logs exist"));
    }
    {
        let root = RegKey::load_app_key_with_flags(path, KEY_ALL_ACCESS, REG_PROCESS_APPKEY)?;
        fill(&root)?;
    }
    for _ in 0..40 {
        if fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(path).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(io::Error::other("the new hive did not unload"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn may_copy_table() {
        for sandbox in [false, true] {
            for protected in [false, true] {
                for elevated in [false, true] {
                    assert_eq!(may_copy(sandbox, protected, elevated), sandbox || (protected && elevated), "{sandbox} {protected} {elevated}");
                }
            }
        }
        assert!(may_copy(false, true, true) && !may_copy(false, true, false) && !may_copy(false, false, true));
    }
}
