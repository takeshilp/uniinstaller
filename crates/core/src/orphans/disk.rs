//! Every disk access of the orphans report (docs/orphans.md, "The walk"): listings, one-name probes, the light walk, the shortcut lister, owners.
//! All of it goes through `look()` so a test can list what was looked at and scan this file for calls that do not (`every_disk_call_goes_through_look`).
//! Read only. A link is never followed, a cloud placeholder (Offline, RecallOnOpen, RecallOnDataAccess) is never opened, and a name that comes from a
//! registry text is probed component by component (never `..`, device names, UNC or wildcards).
use crate::wide;
use std::ffi::c_void;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows::Win32::Storage::FileSystem::{FIND_FIRST_EX_FLAGS, FindClose, FindExInfoStandard, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, GetDriveTypeW, GetShortPathNameW, WIN32_FIND_DATAW};
use windows::core::PCWSTR;

pub(crate) const ATTR_DIR: u32 = 0x10;
pub(crate) const ATTR_REPARSE: u32 = 0x400;
/// Offline (0x1000), RecallOnOpen (0x40000), RecallOnDataAccess (0x400000): a cloud placeholder that opening would download.
pub(crate) const PLACEHOLDER: u32 = 0x1000 | 0x0004_0000 | 0x0040_0000;
const NAME_SURROGATE: u32 = 0x2000_0000;
const FIND_LARGE_FETCH: u32 = 2;
const DRIVE_FIXED: u32 = 3;
/// Entries a walk looks at in one folder tree.
pub(crate) const WALK_CAP: usize = 200_000;

#[cfg(test)]
thread_local! { static LOOKS: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) }; }

/// Every path this module hands to the file system goes through here.
fn look(p: &Path) -> &Path {
    #[cfg(test)]
    LOOKS.with(|l| l.borrow_mut().push(p.to_path_buf()));
    p
}

/// The literal `\\?\` form: no device names, no trailing-dot stripping, long paths.
fn verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if s.starts_with(r"\\?\") { p.to_path_buf() } else { PathBuf::from(format!(r"\\?\{s}")) }
}

fn name_of(chars: &[u16]) -> Option<String> {
    String::from_utf16(&chars[..chars.iter().position(|&c| c == 0).unwrap_or(chars.len())]).ok()
}

fn ft_ms(f: windows::Win32::Foundation::FILETIME) -> u64 {
    let t = (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    (t / 10_000).saturating_sub(11_644_473_600_000)
}

fn os_err(e: &windows::core::Error) -> io::Error {
    let c = e.code().0 as u32;
    if c >> 16 == 0x8007 { io::Error::from_raw_os_error((c & 0xFFFF) as i32) } else { io::Error::other(e.message()) }
}

/// One directory entry. A name that is not valid Unicode has `name` empty and `bad_name` set.
#[derive(Clone, Debug, Default)]
pub(crate) struct Entry {
    pub name: String,
    pub bad_name: bool,
    /// The 8.3 name when the entry has one.
    pub short: String,
    pub attrs: u32,
    pub size: u64,
    pub created_ms: u64,
    pub modified_ms: u64,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.attrs & ATTR_DIR != 0
    }

    /// A link: a reparse point, whatever its tag (a OneDrive folder is one too, and is not followed either).
    pub fn is_link(&self) -> bool {
        self.attrs & ATTR_REPARSE != 0
    }

    pub fn newest_ms(&self) -> u64 {
        self.created_ms.max(self.modified_ms)
    }
}

fn entry_of(d: &WIN32_FIND_DATAW) -> Option<Entry> {
    let name = name_of(&d.cFileName);
    let bad_name = name.is_none();
    let raw = &d.cFileName[..d.cFileName.iter().position(|&c| c == 0).unwrap_or(d.cFileName.len())];
    if raw == [b'.' as u16] || raw == [b'.' as u16, b'.' as u16] {
        return None;
    }
    Some(Entry {
        name: name.unwrap_or_default(),
        bad_name,
        short: name_of(&d.cAlternateFileName).unwrap_or_default(),
        attrs: d.dwFileAttributes,
        size: (u64::from(d.nFileSizeHigh) << 32) | u64::from(d.nFileSizeLow),
        created_ms: ft_ms(d.ftCreationTime),
        modified_ms: ft_ms(d.ftLastWriteTime),
    })
}

/// The entries of `dir` one by one until `f` says stop. Never follows a link: it lists the folder named, nothing more.
pub(crate) fn scan_dir(dir: &Path, f: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
    let pattern = verbatim(&dir.join("*"));
    let mut d = WIN32_FIND_DATAW::default();
    // SAFETY: the pattern is NUL-terminated and `d` is a WIN32_FIND_DATAW; the handle is closed below.
    let h = unsafe { FindFirstFileExW(PCWSTR(wide(look(&pattern)).as_ptr()), FindExInfoStandard, &mut d as *mut _ as *mut c_void, FindExSearchNameMatch, None, FIND_FIRST_EX_FLAGS(FIND_LARGE_FETCH)) }
        .map_err(|e| os_err(&e))?;
    loop {
        if let Some(e) = entry_of(&d)
            && !f(e)
        {
            break;
        }
        // SAFETY: `h` is a live find handle and `d` a WIN32_FIND_DATAW.
        if unsafe { FindNextFileW(h, &mut d) }.is_err() {
            break;
        }
    }
    // SAFETY: `h` came from FindFirstFileExW.
    let _ = unsafe { FindClose(h) };
    Ok(())
}

pub(crate) fn list_dir(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    scan_dir(dir, &mut |e| {
        out.push(e);
        true
    })?;
    Ok(out)
}

/// What one name is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Entry { attrs: u32, tag: u32 },
    /// ERROR_FILE_NOT_FOUND or ERROR_PATH_NOT_FOUND.
    Missing,
    /// Anything else (access denied, a sharing violation, an invalid name, a network error).
    Other,
}

/// One name looked up as itself, in the literal form. The caller has refused wildcards and device names.
pub(crate) fn find_one(p: &Path) -> Found {
    let mut d = WIN32_FIND_DATAW::default();
    let v = verbatim(p);
    // SAFETY: the name is NUL-terminated and `d` is a WIN32_FIND_DATAW; the handle is closed at once.
    let r = unsafe { FindFirstFileExW(PCWSTR(wide(look(&v)).as_ptr()), FindExInfoStandard, &mut d as *mut _ as *mut c_void, FindExSearchNameMatch, None, FIND_FIRST_EX_FLAGS(0)) };
    match r {
        Ok(h) => {
            // SAFETY: `h` came from FindFirstFileExW.
            let _ = unsafe { FindClose(h) };
            Found::Entry { attrs: d.dwFileAttributes, tag: d.dwReserved0 }
        }
        Err(e) => match os_err(&e).raw_os_error() {
            Some(2 | 3) => Found::Missing,
            _ => Found::Other,
        },
    }
}

/// Whether `p` is a directory (a link to one counts).
pub(crate) fn is_dir(p: &Path) -> bool {
    matches!(find_one(p), Found::Entry { attrs, .. } if attrs & ATTR_DIR != 0)
}

/// Whether a reference token is still there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Probe {
    Exists,
    /// Dead: only a clean "not found" (ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND) on a path with no link on the way.
    NotFound,
    /// Denied, malformed, a link or a placeholder on the way, a network path...: counts as live (the row is hidden).
    Unknown,
}

/// `p` (an absolute `X:\` path from registry text) looked up component by component with `stat`. No `..`, no device names, no wildcards or other
/// characters Win32 would read as a pattern, no UNC; a link component (name surrogate) or a placeholder before the last one is `Unknown`.
pub(crate) fn probe_with(p: &str, stat: &dyn Fn(&Path) -> Found) -> Probe {
    let p = p.trim();
    let b = p.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return Probe::Unknown;
    }
    let comps: Vec<&str> = p[3..].split('\\').filter(|c| !c.is_empty()).collect();
    if comps.is_empty() || comps.iter().any(|c| matches!(*c, "." | "..") || c.contains(['*', '?', '<', '>', '|', '"', ':', '/']) || c.chars().any(char::is_control)) {
        return Probe::Unknown;
    }
    if crate::who::device_like(Path::new(p)) {
        return Probe::Unknown;
    }
    let mut cur = PathBuf::from(&p[..3]);
    for (i, c) in comps.iter().enumerate() {
        cur.push(c);
        match stat(&cur) {
            Found::Missing => return Probe::NotFound,
            Found::Other => return Probe::Unknown,
            Found::Entry { attrs, tag } => {
                if i + 1 == comps.len() {
                    break;
                }
                if attrs & ATTR_DIR == 0 {
                    // a file in the middle of the path: nothing can be below it
                    return Probe::NotFound;
                }
                if (attrs & ATTR_REPARSE != 0 && tag & NAME_SURROGATE != 0) || attrs & PLACEHOLDER != 0 {
                    return Probe::Unknown;
                }
            }
        }
    }
    Probe::Exists
}

pub(crate) fn probe(p: &str) -> Probe {
    probe_with(p, &find_one)
}

/// Whether the drive of `p` is a present fixed disk (not network, removable, optical or missing).
pub(crate) fn fixed_drive(p: &str) -> bool {
    let b = p.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() {
        return false;
    }
    let root = format!("{}:\\", b[0] as char);
    // SAFETY: the root is NUL-terminated.
    unsafe { GetDriveTypeW(PCWSTR(wide(look(Path::new(&root))).as_ptr())) == DRIVE_FIXED }
}

/// The 8.3 form of an existing path, when it differs.
pub(crate) fn short_path(p: &Path) -> Option<PathBuf> {
    let mut buf = vec![0u16; 1024];
    // SAFETY: the path is NUL-terminated and the buffer is passed with its length.
    let n = unsafe { GetShortPathNameW(PCWSTR(wide(look(p)).as_ptr()), Some(&mut buf)) } as usize;
    (n > 0 && n < buf.len()).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n]))).filter(|s| s.as_os_str().to_string_lossy().to_lowercase() != p.as_os_str().to_string_lossy().to_lowercase())
}

/// The owner SID of a folder (`force::owner_sid`); None when it cannot be read.
pub(crate) fn owner(p: &Path) -> Option<String> {
    crate::force::owner_sid(look(p))
}

// ---------- the light walk ----------

/// What a walk learned about a tree that holds nothing fresh.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tree {
    pub files: u64,
    pub bytes: u64,
    /// `.exe` and `.dll` files.
    pub exes: u32,
    pub newest_ms: u64,
    /// `unins*.exe` and `uninstall*.exe` directly in the folder (at most 3).
    pub uninstallers: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CutWhy {
    Cap,
    Deadline,
    Cancel,
    Placeholder,
    Error,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Walk {
    /// An entry (or the folder itself) was written within the window: the folder is recent.
    Fresh,
    /// The walk could not look at everything: fail closed, the folder counts as recent.
    Cut(CutWhy),
    Done(Tree),
}

pub(crate) struct Limits<'a> {
    pub now_ms: u64,
    pub days: u32,
    pub cap: usize,
    pub deadline: Instant,
    pub cancel: &'a AtomicBool,
}

impl Limits<'_> {
    /// Written after `now - days`, and not more than a day in the future (a wrong clock must not hide a folder forever).
    pub fn fresh(&self, ms: u64) -> bool {
        ms > self.now_ms.saturating_sub(u64::from(self.days) * 86_400_000) && ms <= self.now_ms + 86_400_000
    }
}

/// The tree of `dir` without links and placeholders; `own_ms` is the folder's own newest time. Returns at the first fresh entry. Checks the cancel flag
/// and the deadline every 1,000 entries.
pub(crate) fn walk_light(dir: &Path, own_ms: u64, lim: &Limits) -> Walk {
    if lim.fresh(own_ms) {
        return Walk::Fresh;
    }
    let mut tree = Tree { newest_ms: if own_ms <= lim.now_ms + 86_400_000 { own_ms } else { 0 }, ..Tree::default() };
    let (mut stack, mut seen, mut cut) = (vec![dir.to_path_buf()], 0usize, None);
    while let Some(d) = stack.pop() {
        let top = d == dir;
        let (mut pending, mut fresh) = (Vec::new(), false);
        let r = scan_dir(&d, &mut |e| {
            seen += 1;
            if seen > lim.cap {
                cut = Some(CutWhy::Cap);
                return false;
            }
            if seen.is_multiple_of(1_000) {
                if lim.cancel.load(Ordering::Relaxed) {
                    cut = Some(CutWhy::Cancel);
                    return false;
                }
                if Instant::now() >= lim.deadline {
                    cut = Some(CutWhy::Deadline);
                    return false;
                }
            }
            let w = e.newest_ms();
            if lim.fresh(w) {
                fresh = true;
                return false;
            }
            if w <= lim.now_ms + 86_400_000 {
                tree.newest_ms = tree.newest_ms.max(w);
            }
            if e.attrs & PLACEHOLDER != 0 {
                cut.get_or_insert(CutWhy::Placeholder);
                return true;
            }
            if e.is_link() {
                return true;
            }
            if e.is_dir() {
                pending.push(d.join(&e.name));
            } else {
                tree.files += 1;
                tree.bytes += e.size;
                let low = e.name.to_lowercase();
                if low.ends_with(".exe") || low.ends_with(".dll") {
                    tree.exes += 1;
                }
                if top && tree.uninstallers.len() < 3 && low.ends_with(".exe") && (low.starts_with("unins") || low.starts_with("uninstall")) {
                    tree.uninstallers.push(e.name.clone());
                }
            }
            true
        });
        if fresh {
            return Walk::Fresh;
        }
        if r.is_err() {
            cut.get_or_insert(CutWhy::Error);
        }
        if matches!(cut, Some(CutWhy::Cap | CutWhy::Deadline | CutWhy::Cancel)) {
            break;
        }
        stack.extend(pending);
    }
    match cut {
        Some(c) => Walk::Cut(c),
        None => Walk::Done(tree),
    }
}

// ---------- shortcuts ----------

/// What the shortcut folders hold: the command, working folder and icon texts of every link, the lines of `.url` files, and what was not read.
#[derive(Default)]
pub(crate) struct Links {
    /// (the link or file, one of its texts)
    pub texts: Vec<(String, String)>,
    /// Links, `.url` files and folders that are cloud placeholders: never opened.
    pub placeholders: u32,
    /// Folders that could not be listed (a missing one is not an error).
    pub dir_errors: u32,
    /// `.lnk` files that could not be loaded.
    pub unreadable: u32,
}

const URL_CAP: u64 = 65_536;

/// Every `.lnk` and `.url` below the folders (each with its own depth), never through a link and never opening a placeholder. The links are read
/// with `shortcuts::link_texts` (never `Resolve()`).
pub(crate) fn links(dirs: &[(PathBuf, usize)]) -> Links {
    let mut out = Links::default();
    let _com = crate::shortcuts::ComGuard::new();
    let mut seen: Vec<String> = Vec::new();
    for (root, depth) in dirs {
        let n = crate::paths::norm(root);
        if seen.contains(&n) {
            continue;
        }
        seen.push(n);
        let mut stack = vec![(root.clone(), 1usize)];
        while let Some((d, level)) = stack.pop() {
            let mut files = Vec::new();
            let r = scan_dir(&d, &mut |e| {
                if e.attrs & (PLACEHOLDER | ATTR_REPARSE) != 0 {
                    out.placeholders += u32::from(e.attrs & PLACEHOLDER != 0);
                    return true;
                }
                if e.is_dir() {
                    if level < *depth && !e.bad_name {
                        stack.push((d.join(&e.name), level + 1));
                    }
                } else if !e.bad_name {
                    files.push(e);
                }
                true
            });
            match r {
                Ok(()) => {}
                Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => {}
                Err(_) => out.dir_errors += 1,
            }
            for f in files {
                let low = f.name.to_lowercase();
                let path = d.join(&f.name);
                let shown = path.to_string_lossy().into_owned();
                if low.ends_with(".lnk") {
                    match crate::shortcuts::link_texts(look(&path)) {
                        Some(t) => out.texts.extend(t.into_iter().filter(|x| !x.trim().is_empty()).map(|x| (shown.clone(), x))),
                        None => out.unreadable += 1,
                    }
                } else if low.ends_with(".url") && f.size <= URL_CAP {
                    for line in read_url(&path) {
                        out.texts.push((shown.clone(), line));
                    }
                }
            }
        }
    }
    out
}

/// The `URL=` and `IconFile=` values of an internet shortcut (the first 64 KiB, never a link or a placeholder).
fn read_url(p: &Path) -> Vec<String> {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    let Ok(f) = std::fs::OpenOptions::new().read(true).custom_flags(0x0020_0000 | 0x0010_0000 /* OPEN_REPARSE_POINT | OPEN_NO_RECALL */).open(look(p)) else { return vec![] };
    let mut buf = Vec::new();
    if f.take(URL_CAP).read_to_end(&mut buf).is_err() {
        return vec![];
    }
    String::from_utf8_lossy(&buf)
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.eq_ignore_ascii_case("URL") || k.eq_ignore_ascii_case("IconFile")).then(|| v.trim().trim_start_matches("file:///").to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::{canonical, make_junction};
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    fn looks() -> Vec<PathBuf> {
        LOOKS.with(|l| l.borrow().clone())
    }

    /// A fake file system: `(path, attrs, tag)` entries; a missing name is NotFound, `denied` ones are Other.
    fn fake<'a>(files: &'a [(&'a str, u32, u32)], denied: &'a [&'a str]) -> impl Fn(&Path) -> Found + 'a {
        move |p: &Path| {
            let n = crate::paths::norm(p);
            if denied.iter().any(|d| n == d.to_lowercase()) {
                return Found::Other;
            }
            files.iter().find(|(f, _, _)| n == f.to_lowercase()).map_or(Found::Missing, |(_, a, t)| Found::Entry { attrs: *a, tag: *t })
        }
    }

    #[test]
    fn probe_table() {
        let fs = [
            (r"c:\a", ATTR_DIR, 0),
            (r"c:\a\b", ATTR_DIR, 0),
            (r"c:\a\b\x.exe", 0x20, 0),
            (r"c:\a\file.txt", 0x20, 0),
            (r"c:\j", ATTR_DIR | ATTR_REPARSE, NAME_SURROGATE),
            (r"c:\j\inner", ATTR_DIR, 0),
            (r"c:\cloud", ATTR_DIR | 0x0040_0000, 0),
            (r"c:\ms", ATTR_DIR | ATTR_REPARSE, 0x9000_001A),
            (r"c:\ms\x", 0x20, 0),
            (r"c:\den", ATTR_DIR, 0),
        ];
        let st = fake(&fs, &[r"c:\den\locked"]);
        let p = |s: &str| probe_with(s, &st);
        assert_eq!(p(r"C:\a\b\x.exe"), Probe::Exists);
        assert_eq!(p(r"C:\a\b"), Probe::Exists);
        assert_eq!(p(r"C:\a\b\gone.exe"), Probe::NotFound, "only a clean not found is dead");
        assert_eq!(p(r"C:\a\file.txt\below"), Probe::NotFound, "nothing is below a file");
        assert_eq!(p(r"C:\nope\x"), Probe::NotFound);
        assert_eq!(p(r"C:\den\locked\x"), Probe::Unknown, "access denied");
        assert_eq!(p(r"C:\j\inner"), Probe::Unknown, "never across a link");
        assert_eq!(p(r"C:\j"), Probe::Exists, "a link itself is there");
        assert_eq!(p(r"C:\cloud\x"), Probe::Unknown, "never across a placeholder");
        assert_eq!(p(r"C:\ms\x"), Probe::Exists, "a reparse folder that is not a link is walked (as who does)");
        for bad in [r"C:\a\..\b", r"\\srv\share\x", r"C:\a\*", r"C:\a\b?", "C:\\a\\nul", r"C:\a\com1.exe", r"C:\a\b.", "a.exe", r"C:\", "", r"C:\a\x:y", "C:\\a\\b\u{7}"] {
            assert_eq!(p(bad), Probe::Unknown, "{bad:?}");
        }
    }

    #[test]
    fn list_scan_and_probe_on_disk() {
        let t = tempfile::tempdir().unwrap();
        let root = canonical(t.path()).unwrap();
        std::fs::create_dir_all(root.join(r"a\b")).unwrap();
        std::fs::write(root.join(r"a\b\f.exe"), b"x").unwrap();
        LOOKS.with(|l| l.borrow_mut().clear());
        let mut names: Vec<_> = list_dir(&root.join("a")).unwrap().into_iter().map(|e| { let d = e.is_dir(); (e.name, d) }).collect();
        names.sort();
        assert_eq!(names, vec![("b".to_string(), true)]);
        assert_eq!(probe(&root.join(r"a\b\f.exe").to_string_lossy()), Probe::Exists);
        assert_eq!(probe(&root.join(r"a\b\gone.exe").to_string_lossy()), Probe::NotFound);
        // a probe looks at each component on the way (the parents of the temp folder too), nothing beside the way
        assert!(
            looks().iter().all(|p| {
                let p = PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\"));
                crate::paths::same_or_inside(&p, &root) || crate::paths::same_or_inside(&root, &p)
            }),
            "{:?}",
            looks()
        );
        assert!(list_dir(&root.join("missing")).is_err());
        assert!(fixed_drive(&root.to_string_lossy()));
        assert!(!fixed_drive(r"\\srv\share"));
    }

    fn lim(cancel: &AtomicBool, now_ms: u64) -> Limits<'_> {
        Limits { now_ms, days: 30, cap: WALK_CAP, deadline: Instant::now() + Duration::from_secs(60), cancel }
    }

    fn make(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn walk_light_table() {
        let t = tempfile::tempdir().unwrap();
        let root = canonical(t.path()).unwrap();
        let now = crate::now_ms();
        let cancel = AtomicBool::new(false);
        // the entries are new: with the real window the walk stops at the first one, with a window that starts after them it reads them all
        let later = now + 600_000;
        make(&root.join(r"d\unins000.exe"), b"abc");
        make(&root.join(r"d\sub\a.dll"), b"abcd");
        make(&root.join(r"d\sub\b.txt"), b"x");
        let fresh = walk_light(&root.join("d"), 0, &lim(&cancel, now));
        assert_eq!(fresh, Walk::Fresh, "a file written just now");
        let zero = Limits { days: 0, ..lim(&cancel, later) };
        match walk_light(&root.join("d"), 0, &zero) {
            Walk::Done(tr) => {
                assert_eq!((tr.files, tr.bytes, tr.exes), (3, 8, 2));
                assert_eq!(tr.uninstallers, vec!["unins000.exe".to_string()]);
            }
            other => panic!("{other:?}"),
        }
        // the folder's own time counts
        assert_eq!(walk_light(&root.join("d"), now, &lim(&cancel, now)), Walk::Fresh);
        // a junction is not descended: what is below it is not counted
        make(&root.join(r"real\inner\f.bin"), b"zz");
        std::fs::create_dir_all(root.join("j")).unwrap();
        make_junction(&root.join(r"j\link"), &root.join("real")).unwrap();
        LOOKS.with(|l| l.borrow_mut().clear());
        match walk_light(&root.join("j"), 0, &zero) {
            Walk::Done(tr) => assert_eq!(tr.files, 0),
            other => panic!("{other:?}"),
        }
        let below = format!("{}\\", crate::paths::norm(&root.join("real")));
        assert!(looks().iter().all(|p| !crate::paths::norm(Path::new(p.to_string_lossy().trim_start_matches(r"\\?\"))).starts_with(&below)), "{:?}", looks());
        // the cancel flag and the cap
        make(&root.join(r"many\1.bin"), b"1");
        for n in 0..5 {
            make(&root.join(format!(r"many\f{n}.bin")), b"1");
        }
        let stop = AtomicBool::new(true);
        // checked every 1,000 entries: a small tree is walked to the end even when cancelled; a cap below its size cuts it
        assert!(matches!(walk_light(&root.join("many"), 0, &Limits { cap: 3, ..Limits { days: 0, ..lim(&stop, later) } }), Walk::Cut(CutWhy::Cap)));
        // an unreadable folder is a cut too
        assert!(matches!(walk_light(&root.join("missing"), 0, &zero), Walk::Cut(CutWhy::Error)));
    }

    #[test]
    fn fresh_window() {
        let c = AtomicBool::new(false);
        let l = lim(&c, 100 * 86_400_000);
        assert!(l.fresh(100 * 86_400_000) && l.fresh(71 * 86_400_000) && !l.fresh(70 * 86_400_000));
        assert!(l.fresh(101 * 86_400_000 - 1) && !l.fresh(102 * 86_400_000), "a time more than a day ahead is a wrong clock, not fresh");
    }

    /// Every disk call of this file goes through `look`, so the tests above can see it.
    #[test]
    fn every_disk_call_goes_through_look() {
        let src = include_str!("disk.rs").replace("\r\n", "\n");
        let marker = ["#[cfg(test)]", "mod tests {"].join("\n");
        let body = src.split(&marker).next().unwrap();
        let calls = ["fs::", ".open(", "symlink_metadata(", ".exists(", ".is_file(", ".is_dir(", "canonical", "read_dir", "FindFirstFileExW", "GetDriveTypeW", "GetShortPathNameW", "owner_sid", "link_texts"];
        for line in body.lines() {
            let t = line.trim_start();
            if t.starts_with("use ") || t.starts_with("//") || t.starts_with("///") {
                continue;
            }
            if calls.iter().any(|c| line.contains(c)) && !line.contains("e.is_dir()") {
                assert!(line.contains("look("), "a disk call without look(): {line}");
            }
        }
    }
}
