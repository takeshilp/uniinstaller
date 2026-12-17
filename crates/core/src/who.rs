//! Who references this file (docs/who-references.md): what in the system points at one file or folder the user names. Report only:
//! nothing is written, run or loaded. Its own disk access is the walk of the target's path (never through a link), the target's bytes for the hash,
//! and the Startup folders; paths taken from the places read are never looked at. Windows' own code does more inside some calls: the Restart
//! Manager reads each holder's version resource, the shell reads `.lnk` files (`shortcuts::link_command`), WMI and the Task Scheduler run in their
//! services.
// shortcut: report only: no remove, kill or quarantine; each would need its own blocks, backup, restore and lab scenario (docs/who-references.md).
// The target's signature is read by `sig` (a worker process, never in this one) and only when the caller passes `find_with` a closure (docs/signatures.md).
use crate::env::Env;
use crate::model::*;
use crate::native::ft;
use crate::paths::{is_local_abs, norm, same_or_inside};
use crate::references::{self, squash};
use crate::registry::{self, expand_env, raw_text, read_dword, read_string};
use crate::shortcuts::ComGuard;
use crate::{Result, elevation, now_ms, rm, shortcuts, sysobj};
use std::collections::{BTreeMap, HashSet};
use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use crate::wide;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Storage::FileSystem::{FIND_FIRST_EX_FLAGS, FindClose, FindExInfoStandard, FindExSearchNameMatch, FindFirstFileExW, QueryDosDeviceW, WIN32_FIND_DATAW};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::*;
use windows::core::{BSTR, PCWSTR, PWSTR};
use winreg::RegKey;
use winreg::enums::KEY_READ;

// shortcut: caps: hits per source, unchecked entries, one text (64 KiB), displayed text, the hash (4 GiB, streamed), entries per Startup folder, input
// length, WMI consumers per namespace; more is counted, never silently dropped. Raise them if a real machine needs more.
pub const MAX_PER_SOURCE: usize = 300;
pub const MAX_UNCHECKED: usize = 50;
pub const MAX_TEXT: usize = 65_536;
pub const SHOW_TEXT: usize = 1_000;
pub const MAX_HASH: u64 = 4 << 30;
pub const MAX_STARTUP: usize = 1_000;
pub const MAX_INPUT: usize = 4_096;
pub const MAX_CONSUMERS: usize = 1_000;
const SCRIPT_EXT: &[&str] = &["bat", "cmd", "vbs", "js", "wsf", "ps1", "hta", "url"];
const WINLOGON_VALUES: &[&str] = &["Shell", "Userinit", "Taskman", "AppSetup", "GinaDLL", "VmApplet"];
const IFEO_VALUES: &[&str] = &["Debugger", "VerifierDlls", "MonitorProcess"];
const WMI_NAMESPACES: &[&str] = &[r"ROOT\subscription", r"ROOT\default", r"ROOT\cimv2"];
const WMI_PROPS: &[&str] = &["CommandLineTemplate", "ExecutablePath", "ScriptFileName", "ScriptText"];
const NAME_SURROGATE: u32 = 0x2000_0000;
const RECALL: u32 = 0x0004_0000 | 0x0040_0000 | 0x1000; // RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS | OFFLINE
const ATTR_DIR: u32 = 0x10;
const ATTR_REPARSE: u32 = 0x400;

#[cfg(test)]
thread_local! { static LOOKS: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) }; }

/// Every path this module hands to the file system goes through here, so a test can list them (`only_the_target_and_startup_are_looked_at`) and
/// scan this file for calls that do not (`every_disk_call_goes_through_look`).
pub(crate) fn look(p: &Path) -> &Path {
    #[cfg(test)]
    LOOKS.with(|l| l.borrow_mut().push(p.to_path_buf()));
    p
}

/// The literal `\\?\` form used for every disk call here: no device names, no trailing-dot stripping, long paths.
pub(crate) fn verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if s.starts_with(r"\\?\") { p.to_path_buf() } else { PathBuf::from(format!(r"\\?\{s}")) }
}

/// Untrusted text for display: control characters dropped, at most `SHOW_TEXT` characters (format and bidi characters stay; the GUI makes them visible).
fn show(s: &str) -> String {
    crate::paths::show_text(s, SHOW_TEXT)
}

/// `s` cut to at most `max` bytes at a character boundary.
fn cut(s: &str, max: usize) -> &str {
    let mut n = max.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

// ---------- input ----------

fn trim_input(s: &str) -> &str {
    let s = s.trim();
    let s = match (s.chars().next(), s.chars().next_back()) {
        (Some(a @ ('"' | '\'')), Some(b)) if a == b && s.len() >= 2 => &s[1..s.len() - 1],
        _ => s,
    };
    s.trim()
}

/// The cleaned input as a local absolute path, or why it is refused (the exact `Error` texts the UI maps). The flag says the input ended with `\`.
/// Case, trailing dots or spaces inside names and device-like names (`aux.exe`) are kept: every disk call here uses the literal `\\?\` form.
pub fn clean_input(input: &str) -> std::result::Result<(PathBuf, bool), &'static str> {
    const NOT_LOCAL: &str = "who: not a local absolute path";
    const BAD_CHARS: &str = "who: invalid characters in the path";
    let s = trim_input(input);
    if s.is_empty() {
        return Err("who: empty path");
    }
    if s.chars().count() > MAX_INPUT {
        return Err("who: path too long");
    }
    if s.chars().any(char::is_control) {
        return Err(BAD_CHARS);
    }
    let s = s.replace('/', "\\");
    let prefixed = s.strip_prefix(r"\\?\").or_else(|| s.strip_prefix(r"\??\")).map(str::to_string);
    let s = match prefixed {
        Some(r) if r.to_ascii_uppercase().starts_with("UNC\\") || r.to_ascii_uppercase().starts_with("GLOBALROOT") => return Err(NOT_LOCAL),
        Some(r) => r,
        None => s,
    };
    let b = s.as_bytes();
    if !(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\') {
        return Err(NOT_LOCAL);
    }
    if s.contains(['*', '?', '<', '>', '|', '"']) || s[2..].contains(':') {
        return Err(BAD_CHARS);
    }
    let comps: Vec<&str> = s[3..].split('\\').filter(|c| !c.is_empty()).collect();
    if comps.iter().any(|c| *c == "." || *c == "..") {
        return Err("who: dots in the path");
    }
    if comps.is_empty() {
        return Err("who: a drive root");
    }
    Ok((PathBuf::from(format!("{}\\{}", &s[..2], comps.join("\\"))), s.ends_with('\\')))
}

// ---------- drives ----------

#[derive(Debug, PartialEq)]
enum DriveKind {
    Local,
    /// `X:\...`: the drive is a SUBST of this path.
    Subst(String),
    Remote,
    Other,
}

/// From the `QueryDosDeviceW("X:")` target; no I/O. None = no such drive.
fn drive_kind(dev: Option<&str>) -> DriveKind {
    let Some(dev) = dev else { return DriveKind::Other };
    let l = dev.to_ascii_lowercase();
    if l.starts_with(r"\device\harddisk") || l.starts_with(r"\device\cdrom") {
        return DriveKind::Local;
    }
    if l.starts_with(r"\??\unc\") {
        return DriveKind::Remote;
    }
    let b = dev.as_bytes();
    if l.starts_with(r"\??\") && b.len() >= 6 && b[4].is_ascii_alphabetic() && b[5] == b':' {
        return DriveKind::Subst(dev[4..].to_string());
    }
    if ["lanmanredirector", r"\mup", "webdav", "rdpdr"].iter().any(|t| l.contains(t)) || l.contains(';') {
        return DriveKind::Remote;
    }
    DriveKind::Other
}

/// The target of drive `X:` from the object manager (no I/O).
pub(crate) fn dos_device(letter: char) -> Option<String> {
    let name: Vec<u16> = format!("{letter}:").encode_utf16().chain(Some(0)).collect();
    let mut buf = vec![0u16; 1024];
    // SAFETY: `name` is NUL-terminated; the buffer is passed with its length.
    let n = unsafe { QueryDosDeviceW(PCWSTR(name.as_ptr()), Some(&mut buf)) } as usize;
    (n > 0).then(|| String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(n)]))
}

/// Whether the drive of `path` (followed through SUBST hops) is a network drive. A drive that cannot be classified is not reported as remote.
pub(crate) fn on_network_drive(path: &Path) -> bool {
    drive_resolve(&path.to_string_lossy(), &dos_device).is_err()
}

/// A path on its final drive, whether that drive is a local disk, and the SUBST hops `(drive, where it points)` taken to get there.
type OnDrive = (String, bool, Vec<(String, String)>);

/// Follows SUBST drives as text: (the path on the final drive, whether that drive is a local disk, the hops `(drive, where it points)`).
/// A network drive is refused; at most 4 hops, then the drive counts as unknown.
fn drive_resolve(path: &str, dev_of: &dyn Fn(char) -> Option<String>) -> std::result::Result<OnDrive, &'static str> {
    let (mut cur, mut hops) = (path.to_string(), Vec::new());
    loop {
        let letter = cur.chars().next().unwrap_or('?');
        match drive_kind(dev_of(letter).as_deref()) {
            DriveKind::Local => return Ok((cur, true, hops)),
            DriveKind::Remote => return Err("who: network drive"),
            DriveKind::Other => return Ok((cur, false, hops)),
            DriveKind::Subst(_) if hops.len() >= 4 => return Ok((cur, false, hops)),
            DriveKind::Subst(to) => {
                let to = to.trim_end_matches('\\').to_string();
                let next = format!("{to}{}", &cur[2..]);
                hops.push((cur[..2].to_string(), to));
                cur = next;
            }
        }
    }
}

// ---------- matching ----------

#[derive(Clone, Debug)]
pub struct Needle {
    /// `references::squash` form.
    pub text: String,
    /// A bare file name (a file in a Windows folder): matched on its own, never inside a longer path.
    pub bare: bool,
}

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '~') || !c.is_ascii()
}

/// Whether `hay` (already squashed) names the target through any needle. Lexical, with boundaries: a deny list (a following letter, digit, `.`, `-`, `_`,
/// `~` or non-ASCII character means another name), because a missed reference is worse than a rare false match.
// shortcut: matching is lexical, not command-line parsing: mixed 8.3 spellings, hard links, copies, URL-encoding, escapes (`^`, backtick) and paths built
// at run time are missed, and Base64 is decoded one level; a folder target followed by a space and more text is missed (`C:\Program Files` vs
// `C:\Program`). Upgrade by parsing command lines per host (cmd, powershell, rundll32) if a real case needs it.
pub fn names(hay: &str, needles: &[Needle], folder: bool) -> bool {
    needles.iter().any(|n| {
        hay.match_indices(n.text.as_str()).any(|(i, m)| {
            let before = hay[..i].chars().next_back();
            let after = hay[i + m.len()..].chars().next();
            let before_ok = before.is_none_or(|c| if n.bare { !ident(c) && c != '\\' } else { !c.is_ascii_alphanumeric() });
            let after_ok = after.is_none_or(|c| if folder { c == '\\' || !(ident(c) || c.is_whitespace()) } else { !ident(c) && c != '\\' });
            before_ok && after_ok
        })
    })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard alphabet, `=` padding only at the end, length a multiple of 4 and at most `MAX_TEXT`; anything else is None.
pub fn decode_b64(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() > MAX_TEXT || !b.len().is_multiple_of(4) {
        return None;
    }
    let pad = b.iter().rev().take_while(|&&c| c == b'=').count();
    if pad > 2 {
        return None;
    }
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0u32);
    for &c in &b[..b.len() - pad] {
        acc = (acc << 6) | B64.iter().position(|&x| x == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// For the sandbox seed and tests.
pub fn encode_b64(b: &[u8]) -> String {
    let mut out = String::new();
    for ch in b.chunks(3) {
        let n = ch.iter().enumerate().fold(0u32, |a, (i, &x)| a | (x as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= ch.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The program text of a task action plus, for a relative program, the same text joined to the action's working folder.
fn task_texts(action: &str, dir: &str) -> Vec<String> {
    let mut v = vec![action.to_string()];
    let dir = dir.trim().trim_matches('"').trim_end_matches('\\');
    let a = action.trim_start();
    let body = a.strip_prefix('"').unwrap_or(a);
    let b = body.as_bytes();
    let absolute = body.starts_with('\\') || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'));
    // shortcut: a working folder is joined only to a program that does not start with a drive or `\`; a bare name found through PATH is searched in
    // the working folder only (a task's own search order is not modelled).
    if !dir.is_empty() && !body.is_empty() && !absolute {
        v.push(format!("{dir}\\{body}"));
    }
    v
}

pub(crate) fn device_like(p: &Path) -> bool {
    p.components().any(|c| {
        let n = c.as_os_str().to_string_lossy();
        let stem = n.split('.').next().unwrap_or("").to_ascii_uppercase();
        n.ends_with('.')
            || n.ends_with(' ')
            || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && matches!(stem.as_bytes()[3], b'1'..=b'9'))
    })
}

// ---------- walk ----------

/// What the walk learned about the last component (from the directory entry, or from a handle opened on the name itself).
#[derive(Clone, Copy, Debug, Default)]
struct Info {
    attrs: u32,
    size: u64,
    created: u64,
    modified: u64,
}

pub(crate) struct Walked {
    pub(crate) long: PathBuf,
    short: PathBuf,
    pub(crate) exists: bool,
    folder: bool,
    /// No reparse point, recall attribute or error on the way.
    pub(crate) clean: bool,
    last: Option<Info>,
    pub(crate) notes: Vec<WhoNote>,
}

fn name_of(chars: &[u16]) -> String {
    String::from_utf16_lossy(&chars[..chars.iter().position(|&c| c == 0).unwrap_or(chars.len())])
}

/// One directory entry by name; the error is the Win32 code.
fn find_one(p: &Path) -> std::result::Result<WIN32_FIND_DATAW, i32> {
    let mut d = WIN32_FIND_DATAW::default();
    // SAFETY: the name is NUL-terminated and `d` is a WIN32_FIND_DATAW; the handle is closed at once.
    let r = unsafe { FindFirstFileExW(PCWSTR(wide(look(p)).as_ptr()), FindExInfoStandard, &mut d as *mut _ as *mut c_void, FindExSearchNameMatch, None, FIND_FIRST_EX_FLAGS(0)) };
    match r {
        Ok(h) => {
            // SAFETY: `h` came from FindFirstFileExW.
            let _ = unsafe { FindClose(h) };
            Ok(d)
        }
        Err(e) => {
            let c = e.code().0 as u32;
            Err(if c >> 16 == 0x8007 { (c & 0xFFFF) as i32 } else { -1 })
        }
    }
}

/// The last component opened as itself (a parent the user may not list, such as `C:\Windows\Temp`); never follows a link.
fn open_itself(p: &Path) -> Option<Info> {
    let f = OpenOptions::new().access_mode(0x80 /* READ_ATTRIBUTES */).share_mode(7).custom_flags(0x0200_0000 | 0x0020_0000 /* BACKUP_SEMANTICS | OPEN_REPARSE_POINT */).open(look(&verbatim(p))).ok()?;
    let m = f.metadata().ok()?;
    Some(Info { attrs: m.file_attributes(), size: m.len(), created: m.creation_time(), modified: m.last_write_time() })
}

/// Component by component with `FindFirstFileExW` (long and 8.3 names, attributes, reparse tag). Never goes through a link: a name-surrogate reparse point
/// (junction, mount point, symbolic link) or a recall attribute (a cloud placeholder that would fetch) on the way stops it and the rest stays as typed.
// shortcut: the walk stops at every junction, mount point and symbolic link and searches the rest as typed; reading the link's target (a `\??\X:\`
// substitute name on a local drive) would let it go on. Non-surrogate reparse folders without a recall attribute (a populated OneDrive folder) are walked
// through: the recall attributes are what signals a fetch (from the documentation, not verified on a real OneDrive).
pub(crate) fn walk(p: &Path) -> Walked {
    let s = p.to_string_lossy().into_owned();
    let (root, rest) = s.split_at(3.min(s.len()));
    let comps: Vec<&str> = rest.split('\\').filter(|c| !c.is_empty()).collect();
    let mut w = Walked { long: PathBuf::from(root), short: PathBuf::from(root), exists: false, folder: false, clean: true, last: None, notes: vec![] };
    let typed_rest = |w: &mut Walked, from: usize| {
        for c in &comps[from..] {
            w.long.push(c);
            w.short.push(c);
        }
    };
    for (i, c) in comps.iter().enumerate() {
        let last = i + 1 == comps.len();
        match find_one(&verbatim(&w.long.join(c))) {
            Ok(d) => {
                let long = name_of(&d.cFileName);
                let alt = name_of(&d.cAlternateFileName);
                w.short.push(if alt.is_empty() { &long } else { &alt });
                w.long.push(&long);
                let attrs = d.dwFileAttributes;
                let link = attrs & ATTR_REPARSE != 0 && d.dwReserved0 & NAME_SURROGATE != 0;
                if !last {
                    if link || attrs & RECALL != 0 {
                        w.notes.push(if link { WhoNote::ThroughLink } else { WhoNote::Cloud });
                        w.clean = false;
                        typed_rest(&mut w, i + 1);
                        return w;
                    }
                } else {
                    if link {
                        w.notes.push(WhoNote::IsLink);
                    }
                    if attrs & RECALL != 0 {
                        w.notes.push(WhoNote::Cloud);
                    }
                    w.clean = w.notes.is_empty();
                    w.folder = attrs & ATTR_DIR != 0;
                    w.last = Some(Info { attrs, size: (u64::from(d.nFileSizeHigh) << 32) | u64::from(d.nFileSizeLow), created: ft(d.ftCreationTime), modified: ft(d.ftLastWriteTime) });
                }
            }
            Err(code) => {
                if matches!(code, 2 | 3 | 267) {
                    w.notes.push(WhoNote::NotOnDisk);
                } else if code == 5 && last {
                    // every earlier component was a plain folder, or the loop would have stopped
                    w.long.push(c);
                    w.short.push(c);
                    match open_itself(&w.long) {
                        Some(info) => {
                            if info.attrs & ATTR_REPARSE != 0 {
                                w.notes.push(WhoNote::IsLink);
                            }
                            if info.attrs & RECALL != 0 {
                                w.notes.push(WhoNote::Cloud);
                            }
                            w.clean = w.notes.is_empty();
                            w.folder = info.attrs & ATTR_DIR != 0;
                            w.last = Some(info);
                            w.exists = true;
                        }
                        None => {
                            w.notes.push(WhoNote::Denied);
                            w.clean = false;
                        }
                    }
                    return w;
                } else {
                    w.notes.push(if code == 5 { WhoNote::Denied } else { WhoNote::NoDisk });
                    w.clean = false;
                }
                typed_rest(&mut w, i);
                return w;
            }
        }
    }
    w.exists = true;
    w
}

/// What `find` knows about the target before any place is read.
pub(crate) struct Subject {
    pub(crate) long: PathBuf,
    pub(crate) short: PathBuf,
    /// The long path as typed on a SUBST drive, when it differs.
    pub(crate) typed: Option<PathBuf>,
    pub(crate) folder: bool,
    pub(crate) exists: bool,
    /// A local disk, an existing file, no link or cloud placeholder on the way: its bytes may be hashed and the Restart Manager asked.
    pub(crate) readable: bool,
    pub(crate) local: bool,
    pub(crate) notes: Vec<WhoNote>,
    info: Option<Info>,
}

/// The path as typed (already cleaned) -> where it really is. Drive: a network drive is refused, a SUBST drive is followed as text, anything but a
/// local disk is not touched at all.
pub(crate) fn resolve(typed: &Path, ended: bool, dev_of: &dyn Fn(char) -> Option<String>) -> Result<Subject> {
    let (cur, local, hops) = drive_resolve(&typed.to_string_lossy(), dev_of)?;
    let mut notes = if hops.is_empty() { vec![] } else { vec![WhoNote::Subst] };
    let w = if local {
        walk(Path::new(&cur))
    } else {
        notes.push(WhoNote::NoDisk);
        Walked { long: PathBuf::from(&cur), short: PathBuf::from(&cur), exists: false, folder: false, clean: false, last: None, notes: vec![] }
    };
    notes.extend(w.notes.iter().copied());
    // shortcut: a path that is not on disk is a file unless it ends with `\`; there is no way to know what it was, so a missing folder needs the backslash.
    let folder = if w.exists { w.folder } else { ended };
    let readable = local && w.exists && w.clean && !folder && !notes.iter().any(|n| matches!(n, WhoNote::IsLink | WhoNote::Cloud));
    // the typed spelling: undo the hops, last first
    let typed = (!hops.is_empty())
        .then(|| {
            let mut s = w.long.to_string_lossy().into_owned();
            for (drive, to) in hops.iter().rev() {
                let n = norm(Path::new(to));
                if norm(Path::new(&s)) == n || norm(Path::new(&s)).starts_with(&format!("{n}\\")) {
                    s = format!("{drive}{}", s.get(to.len()..)?);
                } else {
                    return None;
                }
            }
            Some(PathBuf::from(s))
        })
        .flatten()
        .filter(|t| norm(t) != norm(&w.long));
    Ok(Subject { long: w.long, short: w.short, typed, folder, exists: w.exists, readable, local, notes, info: w.last })
}

fn filetime_ms(ft: u64) -> Option<u64> {
    (ft / 10_000).checked_sub(11_644_473_600_000)
}

// ---------- hash ----------

pub(crate) fn skip_of(e: &io::Error) -> (HashSkip, Option<String>) {
    match e.raw_os_error() {
        Some(32 | 33) => (HashSkip::InUse, None),
        Some(5) => (HashSkip::Denied, None),
        Some(225 | 226) => (HashSkip::Antivirus, None),
        Some(2 | 3) => (HashSkip::Missing, None),
        _ => (HashSkip::Error, Some(e.to_string())),
    }
}

struct HashGuard(BCRYPT_HASH_HANDLE);
impl Drop for HashGuard {
    fn drop(&mut self) {
        // SAFETY: the handle came from BCryptCreateHash and is destroyed once.
        unsafe {
            let _ = BCryptDestroyHash(self.0);
        }
    }
}

/// SHA-256 of the file's bytes, streamed (nothing is parsed). No `OPEN_REPARSE_POINT` here (WOF and dedup files would read as their raw stream):
/// the final path of the handle must still be the path asked for, or a link was put in the way after the walk (`Changed`).
// shortcut: a folder swapped for a junction after the walk is followed by Windows when the file is opened (the hash then ends `Changed` by the final-path
// check, after the fact); only a program already running as this user can win that race.
#[cfg(test)]
fn hash(p: &Path, cap: u64) -> std::result::Result<String, (HashSkip, Option<String>)> {
    hash_with(p, cap, None).map(|r| r.0)
}

/// What `find_with` calls right after the hash, with the hashed handle and the walked path, before the handle closes: the signature check
/// (`sig::check_after_hash`).
pub type AfterHash<'a> = &'a dyn Fn(&File, &Path) -> Signer;

/// `hash`, and the answer of `after` on the file just hashed.
fn hash_with(p: &Path, cap: u64, after: Option<AfterHash>) -> std::result::Result<(String, Option<Signer>), (HashSkip, Option<String>)> {
    let mut f = OpenOptions::new().read(true).share_mode(1 | 4 /* READ | DELETE */).custom_flags(0x0800_0000 | 0x0010_0000 /* SEQUENTIAL_SCAN | OPEN_NO_RECALL */).open(look(&verbatim(p))).map_err(|e| skip_of(&e))?;
    match crate::paths::final_path(&f) {
        Ok(fp) if norm(&fp) == norm(p) => {}
        Ok(_) => return Err((HashSkip::Changed, None)),
        Err(e) => return Err(skip_of(&e)),
    }
    let m = f.metadata().map_err(|e| skip_of(&e))?;
    if m.file_attributes() & ATTR_DIR != 0 {
        return Err((HashSkip::Changed, None));
    }
    if m.file_attributes() & RECALL != 0 {
        return Err((HashSkip::Cloud, None));
    }
    if m.len() > cap {
        return Err((HashSkip::TooBig, None));
    }
    let bad = |what: &str, st: windows::Win32::Foundation::NTSTATUS| (HashSkip::Error, Some(format!("{what} failed (status {:#x})", st.0)));
    let mut h = BCRYPT_HASH_HANDLE::default();
    // SAFETY: the out handle is ours; no hash object buffer or secret is passed.
    let st = unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, None, None, 0) };
    if st.is_err() {
        return Err(bad("BCryptCreateHash", st));
    }
    let guard = HashGuard(h);
    let (mut buf, mut total) = (vec![0u8; 1 << 20], 0u64);
    loop {
        let n = f.read(&mut buf).map_err(|e| skip_of(&e))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > cap {
            return Err((HashSkip::TooBig, None));
        }
        // SAFETY: the handle is live and the slice is valid for the call.
        let st = unsafe { BCryptHashData(guard.0, &buf[..n], 0) };
        if st.is_err() {
            return Err(bad("BCryptHashData", st));
        }
    }
    let mut out = [0u8; 32];
    // SAFETY: the output slice holds the 32 bytes of SHA-256.
    let st = unsafe { BCryptFinishHash(guard.0, &mut out, 0) };
    if st.is_err() {
        return Err(bad("BCryptFinishHash", st));
    }
    Ok((out.iter().map(|x| format!("{x:02x}")).collect(), after.map(|a| a(&f, p))))
}

// ---------- the collector ----------

struct Who {
    needles: Vec<Needle>,
    folder: bool,
    found: Vec<WhoHit>,
    unchecked: Vec<WhoUnchecked>,
    /// Unchecked entries over `MAX_UNCHECKED` (stage 5's unreadable keys over its own cap included).
    dropped_unchecked: usize,
    /// Stage 5 records over its caps.
    dropped_stage5: usize,
    /// `feed` (the orphans report, docs/orphans.md): every text a place holds is collected as (source, place, text) instead of matched against the
    /// needles. `None` for `find`, which is unchanged.
    collect: Option<Vec<(WhoSource, String, String)>>,
    /// Places that failed whole while collecting (the orphans report is then incomplete): `tasks`, `wmi`.
    failed: Vec<&'static str>,
}

impl Who {
    fn push(&mut self, source: WhoSource, place: &str, name: &str, text: &str, decoded: bool) -> &mut WhoHit {
        self.found.push(WhoHit { source, place: show(place), name: show(name), text: show(text), decoded, ..WhoHit::default() });
        self.found.last_mut().expect("just pushed")
    }

    /// One hit when `text` names the target: the text itself (`expand_env` when it holds '%'), else each Base64 token of the raw text (maximal runs of
    /// `[A-Za-z0-9+/=]`, at least 12 chars) decoded, tried as UTF-16LE (even length) and as UTF-8 (lossy), one level. Text over `MAX_TEXT` bytes is not
    /// searched: one `TooLong` entry. Returns the pushed hit so the caller can set its flags.
    fn check(&mut self, source: WhoSource, place: &str, name: &str, text: &str) -> Option<&mut WhoHit> {
        if let Some(c) = &mut self.collect {
            c.push((source, place.to_string(), text.to_string()));
            return None;
        }
        if text.len() > MAX_TEXT {
            self.note(source, place, WhyUnchecked::TooLong, 0);
            return None;
        }
        // shortcut: `%VAR%` expands with our environment, so another user's per-user paths are not matched; read each user's environment in the stage that adds other users.
        let expand = |s: &str| if s.contains('%') { expand_env(s) } else { s.to_string() };
        let plain = expand(text);
        if names(&squash(&plain), &self.needles, self.folder) {
            return Some(self.push(source, place, name, &plain, false));
        }
        let tokens = text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))).filter(|t| t.len() >= 12);
        for tok in tokens {
            let Some(bytes) = decode_b64(tok) else { continue };
            let utf16 = (bytes.len() % 2 == 0).then(|| String::from_utf16_lossy(&bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()));
            for dec in utf16.into_iter().chain(Some(String::from_utf8_lossy(&bytes).into_owned())) {
                let dec = expand(&dec);
                if names(&squash(&dec), &self.needles, self.folder) {
                    return Some(self.push(source, place, name, &dec, true));
                }
            }
        }
        None
    }

    fn add_unchecked(&mut self, u: WhoUnchecked) {
        if self.unchecked.len() < MAX_UNCHECKED {
            self.unchecked.push(u);
        } else {
            self.dropped_unchecked += 1;
        }
    }

    /// A place that could not be read: `Denied` for access denied, else `Error` with Windows' text.
    fn unread(&mut self, source: WhoSource, place: &str, e: &io::Error) {
        let why = if e.kind() == io::ErrorKind::PermissionDenied { WhyUnchecked::Denied } else { WhyUnchecked::Error };
        self.add_unchecked(WhoUnchecked { source, place: show(place), why, detail: show(&e.to_string()), count: 0 });
    }

    fn note(&mut self, source: WhoSource, place: &str, why: WhyUnchecked, count: u32) {
        self.add_unchecked(WhoUnchecked { source, place: show(place), why, detail: String::new(), count });
    }

    /// A missing key is empty; any other error lists the key as not checked.
    fn reg_open(&mut self, source: WhoSource, key: &RegPath) -> Option<RegKey> {
        match registry::open(key, KEY_READ) {
            Ok(k) => Some(k),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => {
                self.unread(source, &key.display(), &e);
                None
            }
        }
    }

    /// `rel` below an open key; the WOW64 view is the parent's.
    fn reg_sub(&mut self, source: WhoSource, parent: &RegKey, at: &RegPath, rel: &str) -> Option<RegKey> {
        match parent.open_subkey_with_flags(rel, KEY_READ) {
            Ok(k) => Some(k),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => {
                self.unread(source, &at.child(rel).display(), &e);
                None
            }
        }
    }

    /// `check` of one named value of an open key; `place` becomes `<key> -> <value>`.
    fn value(&mut self, source: WhoSource, key: &RegKey, at: &RegPath, value: &str, name: &str, text: Option<String>) -> Option<&mut WhoHit> {
        let text = text.or_else(|| read_string(key, value, true))?;
        let label = if value.is_empty() { "(default)" } else { value };
        self.check(source, &format!("{} \u{2192} {label}", at.display()), name, &text)
    }
}

fn subkeys(k: &RegKey) -> Vec<String> {
    k.enum_keys().flatten().collect()
}

// ---------- the places ----------

pub(crate) fn image_of(pid: u32, buf: &mut Vec<u16>) -> Option<String> {
    // SAFETY: the handle is opened with query rights only and closed here; the buffer is passed with its length.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut n = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

impl Who {
    // shortcut: processes: the Restart Manager only for an existing plain file with an ordinary name (it fails for files every process loads, such as
    // `kernel32.dll`, error 6); otherwise image paths, of which 161 of 373 are unreadable without rights; no module enumeration.
    fn processes(&mut self, s: &Subject, spellings: &[PathBuf]) {
        if s.readable && !device_like(&s.long) {
            match rm::holders(&[look(&s.long).to_path_buf()]) {
                Ok((hs, reasons)) => {
                    for h in hs {
                        let text = match &h.service {
                            Some(sv) => format!("{} ({sv})", h.image),
                            None => h.image.clone(),
                        };
                        self.push(WhoSource::Process, &format!("PID {}", h.pid), &h.name, &text, false);
                    }
                    if reasons & 1 != 0 {
                        self.note(WhoSource::Process, "Restart Manager", WhyUnchecked::Denied, 0);
                    }
                    return;
                }
                Err(e) => self.unread(WhoSource::Process, "Restart Manager", &e),
            }
        }
        let (mut buf, mut denied) = (vec![0u16; 32_768], 0u32);
        for (pid, _, exe) in crate::native::processes() {
            if pid == 0 || pid == 4 {
                continue;
            }
            let Some(image) = image_of(pid, &mut buf) else {
                denied += 1;
                continue;
            };
            let img = Path::new(&image);
            let hit = spellings.iter().any(|sp| if s.folder { same_or_inside(img, sp) } else { norm(img) == norm(sp) });
            if hit {
                self.push(WhoSource::Process, &format!("PID {pid}"), &exe, &image, false);
            }
        }
        if denied > 0 {
            self.note(WhoSource::Process, "", WhyUnchecked::Denied, denied);
        }
    }

    fn run(&mut self, env: &Env) {
        for key in &env.autoruns {
            let Some(k) = self.reg_open(WhoSource::Run, key) else { continue };
            for (name, v) in k.enum_values().flatten() {
                if let Some(text) = raw_text(&v) {
                    self.check(WhoSource::Run, &key.display(), &name, &text);
                }
            }
        }
    }

    fn startup(&mut self, env: &Env, s: &Subject) {
        const REFUSED: &str = "the folder is a link, on a network or in the cloud";
        let refuse = |me: &mut Who, dir: &Path| me.unread(WhoSource::Startup, &dir.display().to_string(), &io::Error::other(REFUSED));
        for dir in &env.folders.startup {
            if !is_local_abs(dir) || !matches!(drive_resolve(&dir.to_string_lossy(), &dos_device), Ok((_, true, _))) {
                refuse(self, dir);
                continue;
            }
            let w = walk(dir);
            if !w.exists && w.clean {
                continue;
            }
            if !w.clean || !w.folder {
                refuse(self, dir);
                continue;
            }
            if same_or_inside(&s.long, dir) {
                let name = s.long.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let place = dir.display().to_string();
                self.push(WhoSource::Startup, &place, &name, &s.long.to_string_lossy(), false).inside = true;
            }
            let Ok(rd) = fs::read_dir(look(dir)) else { continue };
            // shortcut: Startup scripts: the first 64 KiB of `SCRIPT_EXT` files, the first `MAX_STARTUP` entries; `.vbe` / `.jse` are not decoded.
            for e in rd.flatten().take(MAX_STARTUP) {
                let path = e.path();
                let Ok(md) = fs::symlink_metadata(look(&path)) else { continue };
                if md.file_attributes() & (ATTR_DIR | ATTR_REPARSE | RECALL) != 0 {
                    continue;
                }
                let ext = path.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                let text = if ext == "lnk" {
                    shortcuts::link_command(look(&path))
                } else if SCRIPT_EXT.contains(&ext.as_str()) {
                    read_script(&path)
                } else {
                    None
                };
                if let Some(text) = text {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.check(WhoSource::Startup, &path.display().to_string(), &name, &text);
                }
            }
        }
    }

    fn services(&mut self, env: &Env) {
        let Some(root) = self.reg_open(WhoSource::Service, &env.services) else { return };
        for name in subkeys(&root) {
            let at = env.services.child(&name);
            let Some(k) = self.reg_sub(WhoSource::Service, &root, &env.services, &name) else { continue };
            let disabled = read_dword(&k, "Start") == Some(4);
            let image = read_string(&k, "ImagePath", false).map(|i| sysobj::image_text(&i, &env.folders.windows_dir));
            let items = [("ImagePath", image), ("FailureCommand", read_string(&k, "FailureCommand", true))];
            for (value, text) in items {
                if let Some(h) = self.value(WhoSource::Service, &k, &at, value, &name, text) {
                    h.disabled = disabled;
                }
            }
            if let Some(p) = self.reg_sub(WhoSource::Service, &k, &at, "Parameters") {
                let dll = read_string(&p, "ServiceDll", false).map(|i| sysobj::image_text(&i, &env.folders.windows_dir));
                if let Some(h) = self.value(WhoSource::Service, &p, &at.child("Parameters"), "ServiceDll", &name, dll) {
                    h.disabled = disabled;
                }
            }
        }
    }

    fn tasks(&mut self, env: &Env) {
        match sysobj::tasks_counted(env) {
            Ok((tasks, skipped)) => {
                for t in tasks {
                    for (i, action) in t.actions.iter().enumerate() {
                        let dir = t.dirs.get(i).map(String::as_str).unwrap_or("");
                        for text in task_texts(action, dir) {
                            if let Some(h) = self.check(WhoSource::Task, &t.path, "", &text) {
                                h.disabled = !t.enabled;
                                break;
                            }
                        }
                    }
                }
                if skipped > 0 {
                    self.note(WhoSource::Task, "", WhyUnchecked::Error, skipped);
                }
            }
            Err(e) => {
                self.failed.push("tasks");
                self.unread(WhoSource::Task, "Task Scheduler", &e);
            }
        }
        // shortcut: tasks: only those the user may read; how many are hidden from a standard user cannot be counted without rights.
        if !elevation::is_elevated() {
            self.note(WhoSource::Task, "", WhyUnchecked::Rights, 0);
        }
    }

    fn wmi(&mut self, env: &Env) {
        for (ns, r) in consumers(env) {
            match r {
                Err(e) => {
                    self.failed.push("wmi");
                    self.unread(WhoSource::Wmi, &ns, &e);
                }
                Ok(list) => {
                    for c in list {
                        let name = format!("{}.Name=\"{}\"", c.class, c.name);
                        for (_, text) in c.texts.iter().filter(|(_, t)| !t.is_empty()) {
                            self.check(WhoSource::Wmi, &ns, &name, text);
                        }
                    }
                }
            }
        }
    }

    fn ifeo(&mut self, env: &Env, file_name: Option<&str>) {
        for key in &env.ifeo {
            let Some(root) = self.reg_open(WhoSource::Ifeo, key) else { continue };
            for exe in subkeys(&root) {
                let Some(k) = self.reg_sub(WhoSource::Ifeo, &root, key, &exe) else { continue };
                let at = key.child(&exe);
                let by_name = file_name.is_some_and(|f| f.eq_ignore_ascii_case(&exe));
                for value in IFEO_VALUES {
                    let text = read_string(&k, value, true);
                    let hit = self.value(WhoSource::Ifeo, &k, &at, value, &exe, text.clone()).is_some();
                    if let (false, true, Some(t)) = (hit, by_name, text.filter(|t| !t.is_empty())) {
                        let place = format!("{} \u{2192} {value}", at.display());
                        self.push(WhoSource::Ifeo, &place, &exe, &t, false).by_name = true;
                    }
                }
                for filter in subkeys(&k) {
                    let Some(fk) = self.reg_sub(WhoSource::Ifeo, &k, &at, &filter) else { continue };
                    for value in ["FilterFullPath", "Debugger"] {
                        self.value(WhoSource::Ifeo, &fk, &at.child(&filter), value, &exe, None);
                    }
                }
            }
        }
    }

    fn winlogon(&mut self, env: &Env) {
        for key in &env.winlogon {
            let Some(k) = self.reg_open(WhoSource::Winlogon, key) else { continue };
            for v in WINLOGON_VALUES {
                self.value(WhoSource::Winlogon, &k, key, v, v, None);
            }
            if let Some(n) = self.reg_sub(WhoSource::Winlogon, &k, key, "Notify") {
                let at = key.child("Notify");
                for child in subkeys(&n) {
                    if let Some(ck) = self.reg_sub(WhoSource::Winlogon, &n, &at, &child) {
                        self.value(WhoSource::Winlogon, &ck, &at.child(&child), "DLLName", "DLLName", None);
                    }
                }
            }
        }
    }

    fn appinit(&mut self, env: &Env) {
        for key in &env.appinit {
            let Some(k) = self.reg_open(WhoSource::AppInit, key) else { continue };
            let off = read_dword(&k, "LoadAppInit_DLLs") != Some(1);
            if let Some(h) = self.value(WhoSource::AppInit, &k, key, "AppInit_DLLs", "AppInit_DLLs", None) {
                h.disabled = off;
            }
        }
    }

    fn app_paths(&mut self, env: &Env) {
        for key in &env.app_paths_roots {
            let Some(root) = self.reg_open(WhoSource::AppPaths, key) else { continue };
            for name in subkeys(&root) {
                let Some(k) = self.reg_sub(WhoSource::AppPaths, &root, key, &name) else { continue };
                let at = key.child(&name);
                for value in ["", "Path"] {
                    self.value(WhoSource::AppPaths, &k, &at, value, &name, None);
                }
            }
        }
    }

    // shortcut: AppCompat: the value names of `Layers` and of `Compatibility Assistant\Store` (a record that a program ran); the other AppCompatFlags keys are not read.
    /// The package that owns the target, when it lies under WindowsApps or in a package's data folder (docs/store-apps.md). The package list is read
    /// only then: it costs about 180 ms.
    fn package(&mut self, env: &Env, s: &Subject) {
        let under_packages = env.folders.packages_data.as_deref().is_some_and(|d| same_or_inside(&s.long, d))
            || s.long.components().any(|c| c.as_os_str().eq_ignore_ascii_case("WindowsApps"));
        if !s.local || !under_packages {
            return;
        }
        match crate::msix::owner_of(env, &s.long) {
            Ok(Some(a)) => {
                let (family, full) = a.package.as_ref().map(|p| (p.family_name.clone(), p.full_name.clone())).unwrap_or_default();
                self.push(WhoSource::Package, &family, &a.display_name, &full, false);
            }
            Ok(None) => {}
            Err(e) => self.unread(WhoSource::Package, "Windows packages", &io::Error::other(e.0)),
        }
    }

    fn app_compat(&mut self, env: &Env) {
        for key in &env.app_compat {
            let Some(k) = self.reg_open(WhoSource::AppCompat, key) else { continue };
            for (name, v) in k.enum_values().flatten() {
                if names(&squash(&name), &self.needles, self.folder) {
                    let text = raw_text(&v).unwrap_or_default();
                    self.push(WhoSource::AppCompat, &key.display(), &name, &text, false);
                }
            }
        }
    }

    /// Stage 5's places (firewall, handlers, COM, event sources) for each spelling, never touching the disk.
    // shortcut: stage 5 places get the long spellings only and never the disk, so a folder target's records do not say whether their file is gone, and a
    // file in a Windows folder is searched by its full path only (`FullPathOnly`).
    fn stage5(&mut self, env: &Env, s: &Subject, bare: bool) {
        let mut targets = vec![s.long.clone()];
        targets.extend(s.typed.clone());
        for t in targets {
            let r = references::find_no_disk(env, &t, s.folder);
            for x in r.found {
                let source = match x.kind {
                    RefKind::Firewall => WhoSource::Firewall,
                    RefKind::Handler => WhoSource::Handler,
                    RefKind::Com => WhoSource::Com,
                    RefKind::EventSource => WhoSource::EventSource,
                    RefKind::Run => WhoSource::Run,
                    RefKind::Other => continue,
                };
                let place = if x.value.is_empty() { x.key.display() } else { format!("{} \u{2192} {}", x.key.display(), x.value) };
                self.push(source, &place, &x.label, &x.path.to_string_lossy(), false);
            }
            for u in r.unchecked {
                let source = match u.kind {
                    RefKind::Firewall => WhoSource::Firewall,
                    RefKind::Handler => WhoSource::Handler,
                    RefKind::Com => WhoSource::Com,
                    RefKind::EventSource => WhoSource::EventSource,
                    RefKind::Run => WhoSource::Run,
                    RefKind::Other => continue,
                };
                let why = if u.denied { WhyUnchecked::Denied } else { WhyUnchecked::Error };
                self.add_unchecked(WhoUnchecked { source, place: show(&u.key.display()), why, detail: show(&u.detail), count: 0 });
            }
            self.dropped_stage5 += r.dropped as usize;
            self.dropped_unchecked += r.dropped_keys as usize;
        }
        if bare {
            for src in [WhoSource::Firewall, WhoSource::Handler, WhoSource::Com, WhoSource::EventSource] {
                self.note(src, "", WhyUnchecked::FullPathOnly, 0);
            }
        }
    }
}

/// The first `MAX_TEXT` bytes of a script, never following a link (UTF-16LE when it starts with FF FE, else UTF-8 lossy).
fn read_script(p: &Path) -> Option<String> {
    let f = OpenOptions::new().read(true).custom_flags(0x0020_0000 | 0x0010_0000 /* OPEN_REPARSE_POINT | OPEN_NO_RECALL */).open(look(p)).ok()?;
    let mut buf = Vec::new();
    f.take(MAX_TEXT as u64).read_to_end(&mut buf).ok()?;
    let text = match buf.strip_prefix(&[0xFF, 0xFE]) {
        Some(u) => String::from_utf16_lossy(&u.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()),
        None => String::from_utf8_lossy(&buf).into_owned(),
    };
    Some(cut(&text, MAX_TEXT).to_string())
}

// ---------- WMI ----------

struct Consumer {
    class: String,
    name: String,
    /// `(property, text)` of `WMI_PROPS`.
    texts: Vec<(String, String)>,
}

/// The event consumers of each namespace: the sandbox's stand-in keys, or the real WMI.
fn consumers(env: &Env) -> Vec<(String, io::Result<Vec<Consumer>>)> {
    let Some(root) = &env.wmi else { return WMI_NAMESPACES.iter().map(|ns| (ns.to_string(), real_consumers(ns))).collect() };
    let k = match registry::open(root, KEY_READ) {
        Ok(k) => k,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return vec![],
        Err(e) => return vec![(root.display(), Err(e))],
    };
    let mut by_ns: BTreeMap<String, Vec<Consumer>> = BTreeMap::new();
    for n in subkeys(&k) {
        let Ok(c) = k.open_subkey_with_flags(&n, KEY_READ) else { continue };
        let get = |v: &str| read_string(&c, v, false).unwrap_or_default();
        let texts = WMI_PROPS.iter().map(|p| (p.to_string(), get(p))).collect();
        by_ns.entry(get("Namespace")).or_default().push(Consumer { class: get("Class"), name: get("Name"), texts });
    }
    by_ns.into_iter().map(|(ns, v)| (ns, Ok(v))).collect()
}

pub(crate) fn wmi_err(e: windows::core::Error) -> io::Error {
    io::Error::other(e.message())
}

/// `Get` of a string property; missing or null is empty.
pub(crate) fn wmi_text(o: &IWbemClassObject, prop: &str) -> String {
    let name: Vec<u16> = prop.encode_utf16().chain(Some(0)).collect();
    let mut v = VARIANT::default();
    // SAFETY: the name is NUL-terminated; `v` is cleared when dropped.
    unsafe {
        if o.Get(PCWSTR(name.as_ptr()), 0, &mut v, None, None).is_err() {
            return String::new();
        }
        BSTR::try_from(&v).map(|b| b.to_string()).unwrap_or_default()
    }
}

/// Local WMI only (the namespace has no server part), read only: `SELECT * FROM __EventConsumer`, each answer waited for at most 5 s.
// shortcut: no CoInitializeSecurity (the process default applies); a namespace that does not answer in 5 s is listed as not checked, and the Active
// Script consumers' scripts are searched as text only.
fn real_consumers(ns: &str) -> io::Result<Vec<Consumer>> {
    let _com = ComGuard::new();
    // SAFETY: COM calls on interfaces created here, on this thread's apartment; the blanket is set on the services proxy and on the enumerator.
    unsafe {
        let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(wmi_err)?;
        let svc = loc.ConnectServer(&BSTR::from(ns), &BSTR::new(), &BSTR::new(), &BSTR::new(), WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &BSTR::new(), None::<&IWbemContext>).map_err(wmi_err)?;
        let blanket = |p: &IWbemServices| CoSetProxyBlanket(p, 10 /* RPC_C_AUTHN_WINNT */, 0 /* RPC_C_AUTHZ_NONE */, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE);
        blanket(&svc).map_err(wmi_err)?;
        let flags = WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
        let en = svc.ExecQuery(&BSTR::from("WQL"), &BSTR::from("SELECT * FROM __EventConsumer"), flags, None::<&IWbemContext>).map_err(wmi_err)?;
        CoSetProxyBlanket(&en, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).map_err(wmi_err)?;
        let mut out = Vec::new();
        while out.len() < MAX_CONSUMERS {
            let (mut objs, mut n) = ([None::<IWbemClassObject>], 0u32);
            let hr = en.Next(5000, &mut objs, &mut n);
            if hr.0 == WBEM_S_TIMEDOUT.0 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "WMI did not answer in 5 s"));
            }
            if hr.is_err() {
                return Err(wmi_err(windows::core::Error::from(hr)));
            }
            let Some(o) = objs[0].take().filter(|_| n > 0) else { break };
            let texts = WMI_PROPS.iter().map(|p| (p.to_string(), wmi_text(&o, p))).collect();
            out.push(Consumer { class: wmi_text(&o, "__CLASS"), name: wmi_text(&o, "Name"), texts });
        }
        Ok(out)
    }
}

// ---------- find ----------

/// What references the file or folder `input` names (a pasted path), in the places `env` names. Report only.
// shortcut: places not read: other users (HKU, their Startup folders), Active Setup `StubPath`, `Command Processor\AutoRun`, Session Manager `BootExecute`,
// LSA and print providers, `RunOnceEx`, `StartupApproved` (the disabled flags), BAM, MuiCache, UserAssist and task COM-handler actions; each is a few lines
// to add (docs/who-references.md, next steps).
pub fn find(env: &Env, input: &str) -> Result<WhoReport> {
    find_with(env, input, None)
}

/// `find`, and the signature of the target (docs/signatures.md): `after` is called right after the hash with the hashed handle and the walked path, only
/// when the target was hashed.
pub fn find_with(env: &Env, input: &str, after: Option<AfterHash>) -> Result<WhoReport> {
    let (typed, ended) = clean_input(input)?;
    let s = resolve(&typed, ended, &dos_device)?;
    let mut needles = vec![Needle { text: squash(&s.long.to_string_lossy()), bare: false }];
    let mut spellings: Vec<String> = vec![];
    let mut images = vec![s.long.clone()];
    let mut extra = |p: &Path, me: &mut Vec<Needle>| {
        if !needles_has(me, p) {
            me.push(Needle { text: squash(&p.to_string_lossy()), bare: false });
            spellings.push(p.display().to_string());
            images.push(p.to_path_buf());
        }
    };
    if let Some(t) = &s.typed {
        extra(t, &mut needles);
    }
    if s.local && norm(&s.short) != norm(&s.long) {
        extra(&s.short, &mut needles);
    }
    // a file lying directly in a Windows folder is also named by its bare file name (`shell32.dll` in a server value)
    let f = &env.folders;
    let file_name = if s.folder { None } else { s.long.file_name().map(|n| n.to_string_lossy().into_owned()) };
    let bare = file_name.is_some()
        && s.long.parent().is_some_and(|p| [f.system_dir.clone(), f.windows_dir.join("SysWOW64"), f.windows_dir.clone()].iter().any(|w| norm(p) == norm(w)));
    if bare && let Some(n) = &file_name {
        needles.push(Needle { text: n.to_lowercase(), bare: true });
        spellings.push(n.clone());
    }
    let mut who = Who { needles, folder: s.folder, found: vec![], unchecked: vec![], dropped_unchecked: 0, dropped_stage5: 0, collect: None, failed: vec![] };
    who.processes(&s, &images);
    who.run(env);
    who.startup(env, &s);
    who.services(env);
    who.tasks(env);
    who.wmi(env);
    who.ifeo(env, file_name.as_deref());
    who.winlogon(env);
    who.appinit(env);
    who.app_paths(env);
    who.stage5(env, &s, bare);
    who.app_compat(env);
    who.package(env, &s);
    // the hash is read last: reading may make the antivirus scan and quarantine the file, and the report is complete by then
    let mut facts = FileFacts { exists: s.exists, ..FileFacts::default() };
    if let Some(i) = s.info {
        facts.size = (!s.folder).then_some(i.size);
        facts.created_ms = filetime_ms(i.created);
        facts.modified_ms = filetime_ms(i.modified);
        facts.hidden = i.attrs & 0x2 != 0;
        facts.system = i.attrs & 0x4 != 0;
    }
    if s.readable {
        match hash_with(&s.long, MAX_HASH, after) {
            Ok((h, sig)) => (facts.sha256, facts.signature) = (Some(h), sig),
            Err((why, detail)) => (facts.hash_skipped, facts.hash_detail) = (Some(why), detail),
        }
    } else {
        let has = |n: WhoNote| s.notes.contains(&n);
        facts.hash_skipped = Some(if s.folder {
            HashSkip::Folder
        } else if !s.local || has(WhoNote::NoDisk) {
            HashSkip::NoDisk
        } else if has(WhoNote::IsLink) || has(WhoNote::ThroughLink) {
            HashSkip::Link
        } else if has(WhoNote::Cloud) {
            HashSkip::Cloud
        } else if has(WhoNote::Denied) {
            HashSkip::Denied
        } else {
            HashSkip::Missing
        });
    }
    let (found, dropped) = tidy(who.found);
    let mut unchecked = who.unchecked;
    unchecked.sort_by_cached_key(|u| (u.source, u.place.to_lowercase(), u.why as u8, u.detail.clone()));
    unchecked.dedup();
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Ok(WhoReport {
        input: trim_input(input).to_string(),
        target: s.long,
        folder: s.folder,
        spellings,
        notes: s.notes,
        facts,
        found,
        unchecked,
        dropped: count(dropped + who.dropped_stage5),
        dropped_unchecked: count(who.dropped_unchecked),
        elevated: elevation::is_elevated(),
        created_ms: now_ms(),
    })
}

/// What the places `who` reads hold, for the orphans report (docs/orphans.md): every text of Run, services, tasks, WMI, IFEO, Winlogon, AppInit and App
/// Paths as (source, place, text), unmatched. Never touches the disk: no processes, no Startup folders (`orphans::links` lists those), no packages, no
/// stage 5 places (`references::collect_all`), no hash. `unchecked` are the places that could not be read, `failed` those that failed whole.
pub(crate) struct Fed {
    pub texts: Vec<(WhoSource, String, String)>,
    pub unchecked: Vec<WhoUnchecked>,
    pub failed: Vec<&'static str>,
}

pub(crate) fn feed(env: &Env) -> Fed {
    let mut w = Who { needles: vec![], folder: true, found: vec![], unchecked: vec![], dropped_unchecked: 0, dropped_stage5: 0, collect: Some(vec![]), failed: vec![] };
    w.run(env);
    w.services(env);
    w.tasks(env);
    w.wmi(env);
    w.ifeo(env, None);
    w.winlogon(env);
    w.appinit(env);
    w.app_paths(env);
    Fed { texts: w.collect.take().unwrap_or_default(), unchecked: w.unchecked, failed: w.failed }
}

fn needles_has(needles: &[Needle], p: &Path) -> bool {
    let t = squash(&p.to_string_lossy());
    needles.iter().any(|n| n.text == t)
}

/// Sorted by (source, place, name); the same entry seen through both registry views once (IFEO keys have the same names in both); at most
/// `MAX_PER_SOURCE` per source, the rest counted.
fn tidy(mut found: Vec<WhoHit>) -> (Vec<WhoHit>, usize) {
    found.sort_by_cached_key(|h| (h.source, h.place.to_lowercase(), h.name.to_lowercase()));
    let mut seen = HashSet::new();
    found.retain(|h| seen.insert((h.source, h.place.replace(" (64)", "").replace(" (32)", "").to_lowercase(), h.name.to_lowercase(), h.text.clone())));
    let (mut per, mut dropped): (BTreeMap<WhoSource, usize>, usize) = (BTreeMap::new(), 0);
    found.retain(|h| {
        let n = per.entry(h.source).or_default();
        *n += 1;
        dropped += usize::from(*n > MAX_PER_SOURCE);
        *n <= MAX_PER_SOURCE
    });
    (found, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::{canonical, make_junction};

    fn looks() -> Vec<PathBuf> {
        LOOKS.with(|l| l.borrow().clone())
    }

    fn needles(paths: &[&str]) -> Vec<Needle> {
        paths.iter().map(|p| Needle { text: squash(p), bare: false }).collect()
    }

    fn matches(target: &str, folder: bool, hay: &str) -> bool {
        names(&squash(hay), &needles(&[target]), folder)
    }

    fn who(target: &str) -> Who {
        Who { needles: needles(&[target]), folder: false, found: vec![], unchecked: vec![], dropped_unchecked: 0, dropped_stage5: 0, collect: None, failed: vec![] }
    }

    #[test]
    fn clean_input_table() {
        let ok = |s: &str| clean_input(s).unwrap_or_else(|e| panic!("{s:?}: {e}"));
        let p = |s: &str| (PathBuf::from(s), false);
        assert_eq!(ok(r#""C:\x y\a.exe""#), p(r"C:\x y\a.exe"));
        assert_eq!(ok(r"'C:\x\a.exe'"), p(r"C:\x\a.exe"));
        assert_eq!(ok("  \"C:\\x\\a.exe\"  "), p(r"C:\x\a.exe"));
        assert_eq!(ok("C:/x/a.exe"), p(r"C:\x\a.exe"));
        assert_eq!(ok(r"\\?\C:\x\a.exe"), p(r"C:\x\a.exe"));
        assert_eq!(ok(r"\??\C:\x\a.exe"), p(r"C:\x\a.exe"));
        assert_eq!(ok(r"c:\X\A.EXE"), p(r"c:\X\A.EXE"), "case is kept");
        assert_eq!(ok(r"C:\x\"), (PathBuf::from(r"C:\x"), true));
        assert_eq!(ok(r"C:\\x\\y"), p(r"C:\x\y"), "doubled separators collapse");
        assert_eq!(ok(r"C:\x\nul.txt"), p(r"C:\x\nul.txt"));
        assert_eq!(ok(r"C:\x\aux.exe"), p(r"C:\x\aux.exe"));
        assert_eq!(ok(r"C:\x\a."), p(r"C:\x\a."), "a trailing dot is kept as typed");
        let (local, chars) = ("who: not a local absolute path", "who: invalid characters in the path");
        let long = "C:\\".to_string() + &"a".repeat(5_000);
        let cases: Vec<(&str, &str)> = vec![
            ("", "who: empty path"),
            ("  ", "who: empty path"),
            ("\"\"", "who: empty path"),
            (r"\\srv\share\a.exe", local),
            (r"\\?\UNC\srv\share\a", local),
            (r"\\.\PhysicalDrive0", local),
            (r"\\?\GLOBALROOT\Device\X", local),
            (r"\Device\HarddiskVolume3\a.exe", local),
            ("C:a.exe", local),
            ("a.exe", local),
            ("file:///C:/a.exe", local),
            (r"C:\", "who: a drive root"),
            (r"C:\a\..\b", "who: dots in the path"),
            (r"C:\a\.\b", "who: dots in the path"),
            (r"C:\a*b", chars),
            (r"C:\a?b", chars),
            (r"C:\a|b", chars),
            (r"C:\a<b", chars),
            (r"C:\a.exe:stream", chars),
            ("C:\\a\u{7}b", chars),
            (&long, "who: path too long"),
        ];
        for (input, why) in cases {
            assert_eq!(clean_input(input).unwrap_err(), why, "{:?}", input.chars().take(40).collect::<String>());
        }
    }

    #[test]
    fn drive_kind_table() {
        use DriveKind::*;
        for d in [r"\Device\HarddiskVolume3", r"\Device\Harddisk1\DR1", r"\Device\CdRom0"] {
            assert_eq!(drive_kind(Some(d)), Local, "{d}");
        }
        assert_eq!(drive_kind(Some(r"\??\UNC\srv\share")), Remote);
        assert_eq!(drive_kind(Some(r"\Device\LanmanRedirector\;Z:0000000000012345\srv\share")), Remote);
        assert_eq!(drive_kind(Some(r"\Device\Mup\srv\share")), Remote);
        assert_eq!(drive_kind(Some(r"\Device\WebDavRedirector\x")), Remote);
        assert_eq!(drive_kind(Some(r"\Device\RdpDr\;X:1\y")), Remote);
        assert_eq!(drive_kind(Some(r"\??\C:\work\tree")), Subst(r"C:\work\tree".into()));
        assert_eq!(drive_kind(Some(r"\Device\Something")), Other);
        assert_eq!(drive_kind(None), Other);
        // chains: S: -> T:\a, T: -> C:\b, C: is a local disk
        let dev = |c: char| match c {
            'S' => Some(r"\??\T:\a".to_string()),
            'T' => Some(r"\??\C:\b".to_string()),
            'C' => Some(r"\Device\HarddiskVolume3".to_string()),
            'N' => Some(r"\Device\LanmanRedirector\;N:1\srv\share".to_string()),
            _ => None,
        };
        assert_eq!(drive_resolve(r"S:\x\f.exe", &dev).unwrap(), (r"C:\b\a\x\f.exe".to_string(), true, vec![("S:".to_string(), r"T:\a".to_string()), ("T:".to_string(), r"C:\b".to_string())]));
        assert_eq!(drive_resolve(r"C:\x", &dev).unwrap(), (r"C:\x".to_string(), true, vec![]));
        assert_eq!(drive_resolve(r"N:\x", &dev).unwrap_err(), "who: network drive");
        assert_eq!(drive_resolve(r"Q:\x", &dev).unwrap(), (r"Q:\x".to_string(), false, vec![]), "no such drive: no disk access");
        // a chain longer than 4 hops ends as an unknown drive
        let loops = |c: char| Some(format!(r"\??\{}:\n", ((c as u8 - b'A' + 1) % 26 + b'A') as char));
        let (_, local, hops) = drive_resolve(r"A:\x", &loops).unwrap();
        assert!(!local && hops.len() == 4, "{hops:?}");
    }

    #[test]
    fn names_table() {
        let f = r"c:\x\a.exe";
        for yes in [
            r#""C:\x\a.exe" /s"#,
            r"C:\x\a.exe /s",
            "C:/x/a.exe",
            r"C:\\x\\a.exe",
            r"rundll32 C:\x\a.exe,Run",
            r#"cmd /c "C:\x\a.exe & y""#,
            r"powershell -File C:\x\a.exe",
            r#"-Command "& 'C:\x\a.exe'""#,
            r"\??\C:\x\a.exe",
            "file:///C:/x/a.exe",
            r"C:\x\a.exe:Zone.Identifier",
            r"x=C:\x\a.exe;y",
            r"[C:\x\a.exe]",
            r"{C:\x\a.exe}",
            r"C:\x\a.exe^",
            r"C:\x\a.exe+1",
            r"C:\x\a.exe!",
            r"C:\x\a.exe#",
        ] {
            assert!(matches(f, false, yes), "should match: {yes}");
        }
        for no in [r"C:\x\a.exe.bak", r"C:\x\a.exe2", r"C:\x\a.exe-old", r"C:\x\a.exe_", r"C:\x\a.exe~1", "C:\\x\\a.exe\u{e9}", r"D:\x\a.exe", r"abC:\x\a.exe", r"C:\x\a.exe\b"] {
            assert!(!matches(f, false, no), "should not match: {no}");
        }
        let d = r"c:\program";
        for yes in [r"C:\Program\a.exe", r#""C:\Program""#, r"C:\Program;"] {
            assert!(matches(d, true, yes), "folder should match: {yes}");
        }
        for no in [r"C:\Program Files\a.exe", r"C:\Programs"] {
            assert!(!matches(d, true, no), "folder should not match: {no}");
        }
        let bare = [Needle { text: "explorer.exe".into(), bare: true }];
        for yes in ["explorer.exe", "\"explorer.exe\"", "a,explorer.exe", "(explorer.exe)"] {
            assert!(names(&squash(yes), &bare, false), "bare should match: {yes}");
        }
        for no in [r"C:\other\explorer.exe", "myexplorer.exe", "my-explorer.exe", "explorer.exe.bak"] {
            assert!(!names(&squash(no), &bare, false), "bare should not match: {no}");
        }
    }

    #[test]
    fn b64_table() {
        for n in 0..=10usize {
            let b: Vec<u8> = (0..n as u8).map(|i| i.wrapping_mul(37).wrapping_add(11)).collect();
            assert_eq!(decode_b64(&encode_b64(&b)), Some(b), "length {n}");
        }
        let utf16: Vec<u8> = decode_b64("SABlAGwAbABvAA==").unwrap();
        assert_eq!(String::from_utf16_lossy(&utf16.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()), "Hello");
        for bad in ["A$AA", "AAA", "A===", "AA=A", "=AAA"] {
            assert_eq!(decode_b64(bad), None, "{bad}");
        }
        assert_eq!(decode_b64(&"A".repeat(MAX_TEXT + 4)), None);
        assert!(decode_b64(&"A".repeat(MAX_TEXT)).is_some());
    }

    fn utf16_b64(s: &str) -> String {
        encode_b64(&s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>())
    }

    #[test]
    fn check_finds_encoded_commands() {
        let mut w = who(r"c:\x\agent.exe");
        let cmd = utf16_b64(r"& 'C:\x\agent.exe'");
        for form in ["-enc", "-EncodedCommand", "-e", "/enc", "-ec"] {
            let before = w.found.len();
            let hit = w.check(WhoSource::Task, r"\T", "", &format!("powershell.exe -NoProfile {form} {cmd}")).expect(form);
            assert!(hit.decoded && hit.text == r"& 'C:\x\agent.exe'", "{form}: {hit:?}");
            assert_eq!(w.found.len(), before + 1);
        }
        let utf8 = encode_b64(br"cmd /c C:\x\agent.exe /q");
        assert!(w.check(WhoSource::Task, r"\T", "", &format!("tool -d {utf8}")).is_some_and(|h| h.decoded));
        assert!(w.check(WhoSource::Task, r"\T", "", &format!("powershell -enc {}", utf16_b64("Get-Date; Write-Host hello"))).is_none());
        let n = w.found.len();
        assert!(w.check(WhoSource::Run, "k", "v", &"x".repeat(1 << 20)).is_none());
        assert_eq!((w.found.len(), w.unchecked.len(), w.unchecked[0].why), (n, 1, WhyUnchecked::TooLong));
        // an environment variable is expanded before matching
        let mut e = who(&squash(&expand_env(r"%SystemRoot%\x\agent.exe")));
        assert!(e.check(WhoSource::Run, "k", "v", r"%SystemRoot%\x\agent.exe /s").is_some());
        let h = w.check(WhoSource::Run, "k", "v", "C:\\x\\agent.exe\u{7} /s\u{1b}").unwrap();
        assert!(!h.text.chars().any(char::is_control), "{:?}", h.text);
    }

    fn make(path: &Path, bytes: &[u8]) {
        let v = verbatim(path);
        fs::create_dir_all(v.parent().unwrap()).unwrap();
        fs::write(&v, bytes).unwrap();
    }

    #[test]
    fn walk_long_short_links_and_denied() {
        let t = tempfile::tempdir().unwrap();
        let root = canonical(t.path()).unwrap();
        let file = root.join(r"Long Folder Name\file.exe");
        make(&file, b"abc");
        LOOKS.with(|l| l.borrow_mut().clear());
        let w = walk(&file);
        assert!(w.exists && w.clean && !w.folder && w.notes.is_empty(), "{:?}", w.notes);
        assert_eq!(norm(&w.long), norm(&file));
        assert_eq!(w.last.unwrap().size, 3);
        if norm(&w.short) == norm(&w.long) {
            println!("no 8.3 names on this volume: the 8.3 asserts are skipped");
        } else {
            let w2 = walk(&w.short);
            assert!(w2.exists && w2.clean);
            assert_eq!(w2.long, w.long, "the 8.3 spelling walks to the same long path");
        }
        // a junction on the way stops the walk; nothing below it is looked at
        let (real, junc) = (root.join("real"), root.join("junc"));
        make(&real.join(r"inner\f.exe"), b"x");
        make_junction(&junc, &real).unwrap();
        LOOKS.with(|l| l.borrow_mut().clear());
        let w = walk(&junc.join(r"inner\f.exe"));
        assert_eq!(w.notes, vec![WhoNote::ThroughLink]);
        assert!(!w.clean && !w.exists);
        assert_eq!(norm(&w.long), norm(&junc.join(r"inner\f.exe")), "the rest stays as typed");
        let below = format!("{}\\", norm(&junc));
        assert!(looks().iter().all(|p| !norm(p).starts_with(&below)), "{:?}", looks());
        let w = walk(&junc);
        assert_eq!(w.notes, vec![WhoNote::IsLink], "the junction itself");
        assert!(!w.clean && w.exists);
        // a missing file; a trailing backslash makes it a folder
        let gone = root.join(r"real\gone.dll");
        let s = resolve(&gone, false, &dos_device).unwrap();
        assert!(s.notes.contains(&WhoNote::NotOnDisk) && !s.exists && !s.folder && !s.readable);
        assert!(resolve(&gone, true, &dos_device).unwrap().folder);
        // names that Win32 would rewrite or refuse are found through the literal form and hashed
        for name in ["a.", "nul.txt"] {
            let p = root.join(name);
            make(&p, b"abc");
            let w = walk(&p);
            assert!(w.exists && w.clean, "{name}: {:?}", w.notes);
            assert_eq!(hash(&w.long, MAX_HASH).as_deref(), Ok("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"), "{name}");
            let _ = fs::remove_file(verbatim(&p));
        }
    }

    #[test]
    fn hash_known_values() {
        let t = tempfile::tempdir().unwrap();
        let root = canonical(t.path()).unwrap();
        let (a, e) = (root.join("abc.bin"), root.join("empty.bin"));
        fs::write(&a, b"abc").unwrap();
        fs::write(&e, b"").unwrap();
        assert_eq!(hash(&a, MAX_HASH).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hash(&e, MAX_HASH).unwrap(), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hash(&a, 2).unwrap_err().0, HashSkip::TooBig);
        assert_eq!(hash(&root.join("none.bin"), MAX_HASH).unwrap_err().0, HashSkip::Missing);
    }

    struct Seeded {
        root: PathBuf,
        tag: String,
        env: Env,
        _dir: tempfile::TempDir,
    }
    impl Drop for Seeded {
        fn drop(&mut self) {
            let _ = crate::sandbox::clean(&self.root, &self.tag);
        }
    }

    fn seeded(tag: &str) -> Seeded {
        let dir = tempfile::tempdir().unwrap();
        let tag = format!("who_{}_{tag}", std::process::id());
        let env = crate::sandbox::seed(dir.path(), &tag).unwrap();
        crate::sandbox::seed_who(&env).unwrap();
        Seeded { root: env.data_dir.parent().unwrap().to_path_buf(), tag, env, _dir: dir }
    }

    #[test]
    fn only_the_target_and_startup_are_looked_at() {
        let s = seeded("looks");
        let env = &s.env;
        let startup: Vec<PathBuf> = env.folders.startup.clone();
        let sd = crate::sandbox::suspect_dir(env);
        for target in [sd.join("agent.exe"), sd.join("gone.dll"), sd.clone()] {
            LOOKS.with(|l| l.borrow_mut().clear());
            find(env, &target.to_string_lossy()).unwrap();
            let seen = looks();
            let allowed = |p: &Path| {
                same_or_inside(&target, p) || startup.iter().any(|d| same_or_inside(d, p) || p.parent().is_some_and(|q| norm(q) == norm(d)))
            };
            let bad: Vec<_> = seen.iter().filter(|p| !allowed(p)).collect();
            assert!(bad.is_empty(), "looked at outside the target and the Startup folders: {bad:?}");
            if target.ends_with("agent.exe") {
                assert!(seen.iter().any(|p| norm(p) == norm(&target)), "the target itself was looked at");
            }
        }
    }

    /// Every disk call of this file goes through `look`, so the test above can see it.
    #[test]
    fn every_disk_call_goes_through_look() {
        let src = include_str!("who.rs").replace("\r\n", "\n");
        let marker = ["#[cfg(test)]", "mod tests {"].join("\n");
        let body = src.split(&marker).next().unwrap();
        let calls = ["fs::", ".open(", "symlink_metadata(", ".exists(", ".is_file(", ".is_dir(", "canonical", "read_dir", "FindFirstFileExW", "rm::holders", "link_command"];
        for line in body.lines() {
            let t = line.trim_start();
            if t.starts_with("use ") || t.starts_with("//") {
                continue;
            }
            if calls.iter().any(|c| line.contains(c)) {
                assert!(line.contains("look("), "a disk call without look(): {line}");
            }
        }
    }

    #[test]
    fn task_text_joins_relative_programs() {
        assert_eq!(task_texts(r"agent.exe /x", r"C:\x"), vec![r"agent.exe /x".to_string(), r"C:\x\agent.exe /x".to_string()]);
        assert_eq!(task_texts(r"agent.exe", r"C:\x\"), vec!["agent.exe".to_string(), r"C:\x\agent.exe".to_string()]);
        assert_eq!(task_texts(r#""agent.exe" /x"#, r"C:\x"), vec![r#""agent.exe" /x"#.to_string(), "C:\\x\\agent.exe\" /x".to_string()]);
        assert_eq!(task_texts(r"C:\y\a.exe -q", r"C:\x").len(), 1);
        assert_eq!(task_texts(r#""C:\y\a.exe" -q"#, r"C:\x").len(), 1);
        assert_eq!(task_texts(r"\\srv\s\a.exe", r"C:\x").len(), 1);
        assert_eq!(task_texts(r"agent.exe", "").len(), 1);
        assert_eq!(task_texts(r"agent.exe", r#""C:\x""#)[1], r"C:\x\agent.exe");
    }

    #[test]
    fn feed_touches_no_disk_and_sees_every_place() {
        let s = seeded("feed");
        LOOKS.with(|l| l.borrow_mut().clear());
        let fed = feed(&s.env);
        assert!(looks().is_empty(), "feed looked at the disk: {:?}", looks());
        for src in [WhoSource::Run, WhoSource::Service, WhoSource::Task, WhoSource::Wmi, WhoSource::Ifeo, WhoSource::Winlogon, WhoSource::AppInit, WhoSource::AppPaths] {
            assert!(fed.texts.iter().any(|(s, _, t)| *s == src && ["agent.exe", "gone.dll", "-enc"].iter().any(|n| t.contains(n))), "{src:?}");
        }
        assert!(fed.texts.iter().all(|(s, _, _)| !matches!(s, WhoSource::Startup | WhoSource::Process | WhoSource::Package)), "no disk places");
        assert!(fed.failed.is_empty(), "{:?}", fed.failed);
    }

    #[test]
    fn device_like_names() {
        for yes in [r"C:\x\nul.txt", r"C:\x\AUX", r"C:\x\com1.exe", r"C:\x\a.", r"C:\x\b ", r"C:\lpt9"] {
            assert!(device_like(Path::new(yes)), "{yes}");
        }
        for no in [r"C:\x\a.exe", r"C:\x\com0", r"C:\x\com10", r"C:\x\console.txt"] {
            assert!(!device_like(Path::new(no)), "{no}");
        }
    }
}
