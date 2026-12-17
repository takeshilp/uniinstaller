//! Mentions in the registry (docs/mentions.md, roadmap 13b): after a program is removed, a read-only walk of HKCU, the user's classes and HKLM\SOFTWARE
//! for value data, value names and key names that name the program's folder. What the scan's own sections offer or judge is dropped (counted); the rest
//! is reported, grouped. The report never grants a write. In a sandbox, review also checks a closed set of records against live data.
mod export;
mod places;
pub(crate) mod review;
pub use export::{ReviewReport, checked_csv};
pub use places::environment::list_entries;

use crate::env::{Env, RootKind};
use crate::model::*;
use crate::references::{clean, squash, wow32};
use crate::registry::nt_name;
use crate::who::{Needle, names};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::GetLongPathNameW;
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, PWSTR};

// shortcut: the real machine remains report only. Enabling review there requires the measuring protocol in docs/mentions.md and the owner's decision.
// shortcut: roots are HKCU, the user's classes, HKLM\SOFTWARE and two single SYSTEM keys (the machine environment and AppCertDlls); not the rest of HKLM\SYSTEM
// (services, firewall rules and event sources have their own sections), not other users' hives, not HKU\.DEFAULT; registry links are never followed;
// upgrade: add a root to `Env.mention_roots` when a measured case needs it.
// shortcut: not walked: `Classes\Interface` (both views), SideBySide, Component Based Servicing and AppModel\StateRepository (no program paths, 200k keys);
// in `Installer\UserData` only the `Components` values count; upgrade: shrink the list if a program's own record is found there.
// shortcut: caps: 20,000 raw hits or 16 MiB of raw strings per worker, 20 s, 1,500,000 keys, depth 64, 64 KiB of data per value (the name is still matched), 3,000 rows per worker and in all, 20 unreadable keys
// listed, names cut by `references::clean`, key paths at 1,000 characters; upgrade: raise them if a real machine hits one.
// shortcut: matching is lexical (`who::names`): URL-encoding, escapes, relative paths, ASCII or compressed binary data and a folder followed by a space are
// missed; 8.3 spellings only as recorded at `begin` (up to 16 forms); upgrade: parse the value per host if a real case needs it.
// shortcut: `%VAR%` expands with our own environment (32-bit keys through `references::wow32`); another user's variables are not known.
// shortcut: the `windows` place list and the `other` vendor-name rule were seeded from one machine; upgrade: extend them from the measuring protocol.
// shortcut: the path forms come from `begin`: an operation made by an older build gets them only while the folder still exists, a volume without 8.3 names has only the
// long form, and a short form that now names another folder is dropped and reported; upgrade: none (the 8.3 name cannot be guessed after the folder is gone).
// shortcut: Store and MSIX packages and programs without a confirmed folder get no search (`NoWalk`); upgrade: a package's folder under WindowsApps if a case shows up.
// shortcut: candidates and places are resolved to physical keys by `NtQueryKey` names before the walk; a key already gone falls back to the logical comparison with the
// HKCU views folded; upgrade: none.
// shortcut: the walk runs in the GUI process with its own token even when the scan ran in the helper (about 108 HKLM keys are unreadable without rights, listed as
// denied); when that token is another administrator's the user's roots are skipped and the report says so; upgrade: route the walk through the helper.
// shortcut: every review walks again; only the last report per operation and plan is kept for the session (the Tauri slot); upgrade: store reports with the operation.

/// Registry value data over this size is not read (its name is still matched).
const MAX_DATA: usize = 64 * 1024;
const TEXT_MAX: usize = 300;
const KEY_PATH_MAX: usize = 1000;
const MAX_FORMS: usize = 16;
const MAX_DENIED_LISTED: usize = 20;
/// Wall-clock and key budget and the other caps; tests lower them.
#[derive(Clone)]
pub struct Limits {
    pub deadline: Duration,
    pub max_keys: u64,
    pub max_depth: u32,
    pub rows_per_worker: usize,
    pub rows_total: usize,
    pub threads: usize,
    /// Test hook: called once after the work list is built and before the workers start.
    pub before_walk: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
}

impl Default for Limits {
    fn default() -> Limits {
        // 8: the walk of one review took a median 1472 ms on 4 threads and 1230 ms on 8 (12 and 16 threads: 1205 and 1226 ms; a few huge subtrees at depth 2 set the pace)
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
        Limits { deadline: Duration::from_secs(20), max_keys: 1_500_000, max_depth: 64, rows_per_worker: 3000, rows_total: 3000, threads, before_walk: None }
    }
}

// ---------- the report ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MentionGroup {
    /// The program's own records the targeted sections do not reach.
    Program,
    /// Another Windows Installer product registered a component in the folder.
    Installer,
    /// Windows' own records about the program (usage, privacy, tray, cloud store).
    Windows,
    /// Under another program's vendor key.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MentionWhere {
    Data,
    ValueName,
    KeyName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cut {
    Deadline,
    Keys,
    Cancel,
}

/// Why no walk was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoWalk {
    /// The operation has no plan yet.
    NoPlan,
    /// A Store or MSIX package.
    Package,
    /// No confirmed folder (and no forced file).
    NoFolder,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mention {
    /// Logical key (view, path as the rest of the crate writes it).
    pub key: RegPath,
    /// None: the key name matched.
    pub value: Option<String>,
    #[serde(rename = "where")]
    pub at: MentionWhere,
    pub group: MentionGroup,
    /// The other program (group `other`) or product (group `installer`) the record belongs to.
    pub owner: Option<String>,
    /// A list value (`;`-separated or REG_MULTI_SZ) with other items outside the folder.
    pub list: bool,
    pub binary: bool,
    pub text: String,
    /// Read-only prediction for this record. No candidate or authority to write is created.
    #[serde(default)]
    pub offered: String,
    #[serde(default)]
    pub ticked: bool,
}

/// What was matched but not shown, by the reason (docs/mentions.md).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub offered: u32,
    pub references: u32,
    pub targeted: u32,
    pub installer: u32,
    pub nested: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mentions {
    pub op_id: String,
    pub plan_ms: u64,
    /// Why nothing was walked.
    pub why: Option<NoWalk>,
    pub folder: Option<String>,
    /// The spellings searched (long first).
    pub spellings: Vec<String>,
    /// Recorded 8.3 spellings that now name another folder.
    pub forms_dropped: Vec<String>,
    pub forms_cut: bool,
    pub found: Vec<Mention>,
    pub skipped: Skipped,
    /// Subtrees named in the skip list that the walk met.
    pub not_walked: Vec<RegPath>,
    /// The user's registry was skipped: this window runs as another administrator.
    pub user_skipped: bool,
    pub denied: u32,
    pub denied_keys: Vec<RegPath>,
    pub vanished: u32,
    pub too_long: u32,
    pub too_deep: u32,
    pub dropped: u32,
    pub links: u32,
    pub keys: u64,
    pub values: u64,
    pub ms: u64,
    pub cut: Option<Cut>,
    pub error: Option<String>,
}

impl Mentions {
    /// The walk covered everything it set out to (nothing cut, nothing unreadable or dropped).
    pub fn complete(&self) -> bool {
        self.cut.is_none() && self.denied == 0 && self.dropped == 0 && self.error.is_none() && self.why.is_none()
    }
}

// ---------- pure helpers ----------

/// The names under `Classes\WOW6432Node` that are the 32-bit view of the same-named key (redirected by Windows); every other child there is a literal key.
const REDIRECTED: [&str; 5] = ["CLSID", "DirectShow", "Interface", "Media Type", "MediaFoundation"];

fn redirected(name: &str) -> bool {
    REDIRECTED.iter().any(|r| r.eq_ignore_ascii_case(name))
}

/// A physical path below a root as (view, path below the root) the rest of the crate uses: `registry.rs` keeps `Wow6432Node` out of paths.
/// HKCU and the machine keys are never mapped (HKCU\Software is shared between the views, a literal `Software\Wow6432Node` stays literal).
pub fn logical(kind: RootKind, rel: &str) -> (View, String) {
    let c: Vec<&str> = rel.split('\\').collect();
    let eq = |i: usize, s: &str| c.get(i).is_some_and(|x| x.eq_ignore_ascii_case(s));
    match kind {
        RootKind::MachineSoftware if eq(0, "WOW6432Node") && c.len() > 1 => (View::V32, c[1..].join("\\")),
        RootKind::MachineSoftware if eq(0, "Classes") && eq(1, "WOW6432Node") && c.len() > 2 && redirected(c[2]) => {
            (View::V32, format!("Classes\\{}", c[2..].join("\\")))
        }
        RootKind::UserClasses if eq(0, "WOW6432Node") && c.len() > 1 && redirected(c[1]) => (View::V32, c[1..].join("\\")),
        _ => (View::V64, rel.to_string()),
    }
}

/// Subtrees that hold no program paths (physical, below the root, both spellings of the 32-bit twin).
fn skip_patterns(kind: RootKind) -> Vec<&'static str> {
    match kind {
        RootKind::MachineSoftware => vec![
            r"Classes\Interface",
            r"Classes\WOW6432Node\Interface",
            r"Microsoft\Windows\CurrentVersion\SideBySide",
            r"Microsoft\Windows\CurrentVersion\Component Based Servicing",
            r"Microsoft\Windows\CurrentVersion\AppModel\StateRepository",
            r"WOW6432Node\Microsoft\Windows\CurrentVersion\SideBySide",
            r"WOW6432Node\Microsoft\Windows\CurrentVersion\Component Based Servicing",
            r"WOW6432Node\Microsoft\Windows\CurrentVersion\AppModel\StateRepository",
        ],
        RootKind::UserClasses => vec!["Interface", r"WOW6432Node\Interface"],
        _ => vec![],
    }
}

fn under_ci(rel: &str, pat: &str) -> bool {
    rel.len() >= pat.len() && rel.as_bytes()[..pat.len()].eq_ignore_ascii_case(pat.as_bytes()) && (rel.len() == pat.len() || rel.as_bytes()[pat.len()] == b'\\')
}

/// Windows' own records about a program: matched anywhere in the logical key path (so the sandbox can seed them).
const WINDOWS_PLACES: [&str; 25] = [
    r"\explorer\featureusage\",
    r"\control panel\notifyiconsettings\",
    r"\capabilityaccessmanager\consentstore\",
    r"\directx\usergpupreferences",
    r"\system\gameconfigstore\",
    r"\search\jumplistdata",
    r"\windows error reporting\",
    r"\cloudstore\",
    r"\ufh\",
    r"\applistbackup\",
    r"\explorer\typedpaths",
    r"\explorer\runmru",
    r"\explorer\recentdocs",
    r"\explorer\comdlg32\",
    r"\shell\bags",
    r"\shell\bagmru",
    r"\explorer\startpage",
    r"\explorer\taskband",
    r"\ngenservice\",
    r"\appmodel\",
    r"\notifications\settings\",
    r"\start\tileproperties\",
    r"\classes\appusermodelid\",
    r"\explorer\userassist\",
    r"\muicache",
];

fn in_windows_place(logical_path: &str) -> bool {
    let p = format!("\\{}\\", logical_path.to_lowercase());
    WINDOWS_PLACES.iter().any(|w| p.contains(w))
}

fn has_seq(comps: &[String], seq: &[&str]) -> bool {
    comps.windows(seq.len()).any(|w| w.iter().zip(seq).all(|(a, b)| a == b))
}

/// The default value of `<Classes>\<x>\shell\<verb>\command`, and of `CLSID\<x>\InprocServer32` and `LocalServer32`: read and judged by the handler and
/// reference sections.
fn is_server_default(path: &str, value: Option<&str>) -> bool {
    if value != Some("") {
        return false;
    }
    let c: Vec<String> = path.split('\\').map(str::to_lowercase).collect();
    let n = c.len();
    n >= 3 && ((c[n - 1] == "command" && c[n - 3] == "shell") || ((c[n - 1] == "inprocserver32" || c[n - 1] == "localserver32") && c[n - 3] == "clsid"))
}

/// Windows Installer's own records (the Folders list, SharedDLLs counts, `Classes\Installer`, `HKCU\Software\Microsoft\Installer`).
fn is_installer_record(path: &str) -> bool {
    let c: Vec<String> = path.split('\\').map(str::to_lowercase).collect();
    has_seq(&c, &["classes", "installer"]) || has_seq(&c, &["software", "microsoft", "installer"]) || has_seq(&c, &["microsoft", "windows", "currentversion", "installer", "folders"])
}

/// Whether the user's own registry is the one the user sees: not when the window runs elevated as another account (its HKCU is that account's).
pub fn user_roots_allowed(elevated: bool, own_sid: Option<&str>, shell_sid: Option<&str>) -> bool {
    !elevated || own_sid.is_some_and(|o| shell_sid == Some(o))
}

/// A key name with `#` read as `\` (CapabilityAccessManager writes a path as a key name) and `/` as `\`.
fn key_name_text(name: &str) -> String {
    name.replace('#', "\\")
}

/// Untrusted text for display: control characters dropped, newlines of a multi-string shown as `; `, at most `TEXT_MAX` characters.
fn show_text(s: &str) -> String {
    s.replace('\n', "; ").chars().filter(|c| !c.is_control()).take(TEXT_MAX).collect()
}

/// A key path with every component cleaned (`references::clean`) and the whole path cut at `KEY_PATH_MAX` characters.
fn clean_path(p: &str) -> String {
    let s = p.split('\\').map(clean).collect::<Vec<_>>().join("\\");
    if s.chars().count() > KEY_PATH_MAX { format!("{}...", s.chars().take(KEY_PATH_MAX).collect::<String>()) } else { s }
}

/// The text a value holds, if it is a kind that can name a path: `(text, binary)`. Strings are expanded; a multi-string is its items joined by newlines;
/// a binary value counts only when it holds the UTF-16 bytes of `:\`, and is read as UTF-16 at both alignments.
fn decode_value(vtype: u32, bytes: &[u8], v32: &dyn Fn() -> bool, windows_dir: &Path) -> Option<(String, bool)> {
    let utf16 = |b: &[u8]| -> Vec<u16> { b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect() };
    match vtype {
        1 | 2 => {
            let u = utf16(bytes);
            let end = u.iter().position(|&c| c == 0).unwrap_or(u.len());
            let s = String::from_utf16_lossy(&u[..end]);
            Some((if s.contains('%') { if v32() { wow32(&s, windows_dir) } else { crate::registry::expand_env(&s) } } else { s }, false))
        }
        7 => {
            let u = utf16(bytes);
            let items: Vec<String> = u.split(|&c| c == 0).filter(|i| !i.is_empty()).map(String::from_utf16_lossy).collect();
            Some((items.join("\n"), false))
        }
        // the text may start at an odd offset (a length or flag byte before it): both alignments are read
        0 | 3 if bytes.windows(4).any(|w| w == [b':', 0, b'\\', 0]) => Some((format!("{}\n{}", String::from_utf16_lossy(&utf16(bytes)), String::from_utf16_lossy(&utf16(&bytes[1..]))), true)),
        _ => None,
    }
}

// ---------- raw registry ----------

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by this module and is closed once.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

// SAFETY: a registry handle may be used from any thread.
unsafe impl Send for Key {}
unsafe impl Sync for Key {}

#[derive(Clone, Copy, Default)]
struct Info {
    subkeys: u32,
    max_sub: u32,
    values: u32,
    max_name: u32,
    max_data: u32,
}

const NOT_FOUND: u32 = 2;
const KEY_DELETED: u32 = 1018;

/// Opens `name` (a relative path) below `parent` without following a link in its last component.
fn open_nolink(parent: HKEY, name: &str) -> std::result::Result<Key, u32> {
    let w = crate::wide(name);
    let mut h = HKEY::default();
    // SAFETY: `w` is NUL-terminated and `h` receives the handle.
    let r = unsafe { RegOpenKeyExW(parent, PCWSTR(w.as_ptr()), Some(REG_OPTION_OPEN_LINK.0), KEY_READ, &mut h) };
    if r == ERROR_SUCCESS { Ok(Key(h)) } else { Err(r.0) }
}

/// The same, following a link.
fn open_follow(parent: HKEY, name: &str) -> std::result::Result<Key, u32> {
    let w = crate::wide(name);
    let mut h = HKEY::default();
    // SAFETY: as above.
    let r = unsafe { RegOpenKeyExW(parent, PCWSTR(w.as_ptr()), None, KEY_READ, &mut h) };
    if r == ERROR_SUCCESS { Ok(Key(h)) } else { Err(r.0) }
}

fn info_of(h: HKEY) -> std::result::Result<Info, u32> {
    let mut i = Info::default();
    // SAFETY: every out pointer is a field of `i`.
    let r = unsafe { RegQueryInfoKeyW(h, None, None, None, Some(&mut i.subkeys), Some(&mut i.max_sub), None, Some(&mut i.values), Some(&mut i.max_name), Some(&mut i.max_data), None, None) };
    if r == ERROR_SUCCESS { Ok(i) } else { Err(r.0) }
}

/// A key that holds only `SymbolicLinkValue` of type REG_LINK and resolves elsewhere is a registry link; one that merely holds such a value is an ordinary key.
fn is_link(parent: HKEY, name: &str, k: &Key, info: &Info) -> bool {
    if info.values != 1 || info.subkeys != 0 || info.max_name != 17 {
        return false;
    }
    let n = crate::wide("SymbolicLinkValue");
    let mut t = REG_VALUE_TYPE(0);
    // SAFETY: only the type is asked for.
    let r = unsafe { RegQueryValueExW(k.0, PCWSTR(n.as_ptr()), None, Some(&mut t), None, None) };
    if r != ERROR_SUCCESS || t != REG_LINK {
        return false;
    }
    match open_follow(parent, name) {
        Err(_) => true,
        Ok(target) => nt_name(target.0) != nt_name(k.0),
    }
}

/// The names of the subkeys, as far as they can be listed.
fn child_names(h: HKEY, info: &Info, cancel: &AtomicBool) -> Vec<String> {
    let mut out = Vec::with_capacity(info.subkeys as usize);
    let mut buf = vec![0u16; info.max_sub as usize + 2];
    for i in 0..info.subkeys {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut n = buf.len() as u32;
        // SAFETY: the buffer is passed with its length in characters.
        let r = unsafe { RegEnumKeyExW(h, i, Some(PWSTR(buf.as_mut_ptr())), &mut n, None, None, None, None) };
        if r == ERROR_NO_MORE_ITEMS {
            break;
        }
        if r == ERROR_SUCCESS {
            out.push(String::from_utf16_lossy(&buf[..n as usize]));
        }
    }
    out
}

/// Calls `f(name, type, data)` for every value; `data` is None for one over `MAX_DATA` (its name and type are still known). Returns the count of
/// those, or the error code that stopped the listing.
fn each_value(h: HKEY, info: &Info, cancel: &AtomicBool, mut f: impl FnMut(&str, u32, Option<&[u8]>)) -> (u32, Option<u32>) {
    let mut too_long = 0;
    let mut name = vec![0u16; info.max_name as usize + 2];
    let mut data = vec![0u8; (info.max_data as usize).clamp(2, MAX_DATA)];
    for i in 0..info.values {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let (mut n, mut cb, mut t) = (name.len() as u32, data.len() as u32, 0u32);
        // SAFETY: the buffers are passed with their lengths.
        let r = unsafe { RegEnumValueW(h, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, Some(&mut t), Some(data.as_mut_ptr()), Some(&mut cb)) };
        if r == ERROR_SUCCESS {
            f(&String::from_utf16_lossy(&name[..n as usize]), t, Some(&data[..cb as usize]));
        } else if r == ERROR_MORE_DATA {
            // the value is larger than the buffer: list it again with no data, so its name and type are known
            let mut n = name.len() as u32;
            // SAFETY: as above, without a data buffer.
            let r2 = unsafe { RegEnumValueW(h, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, Some(&mut t), None, None) };
            if r2 == ERROR_SUCCESS {
                too_long += 1;
                f(&String::from_utf16_lossy(&name[..n as usize]), t, None);
            }
        } else if r == ERROR_NO_MORE_ITEMS {
            break;
        } else {
            return (too_long, Some(r.0));
        }
    }
    (too_long, None)
}

// ---------- the search context ----------

/// What a search looks for and what it drops (built once, read by every worker).
pub struct Ctx {
    needles: Vec<Needle>,
    /// The needles as typed (lower case, one backslash), to find the match inside binary text for display.
    origs: Vec<String>,
    folder: bool,
    windows_dir: PathBuf,
    /// Physical names (lower case) of the keys the plan offers whole, and of the (key, value) pairs it offers.
    offered_keys: Vec<String>,
    offered_values: HashSet<(String, String)>,
    reference_values: HashSet<(String, String)>,
    targeted_exact: Vec<String>,
    targeted_tree: Vec<String>,
    installer_exact: Vec<String>,
    installer_data: Option<String>,
    own_product: Option<String>,
    nested: Vec<Needle>,
    own_names: HashSet<String>,
    other_names: HashMap<String, String>,
    other_products: HashMap<String, String>,
}

/// The physical name of a key as the walk sees it. A key that is gone falls back to the logical comparison, HKCU's views folded together.
fn phys_of(p: &RegPath, user_prefix: &str) -> String {
    if let Ok(k) = crate::registry::open(p, KEY_READ.0)
        && let Some(n) = nt_name(HKEY(k.raw_handle() as *mut _))
    {
        return n;
    }
    let path = p.path.to_lowercase();
    match (p.hive, p.view) {
        (Hive::Hkcu, _) => format!("{user_prefix}\\{path}").trim_end_matches('\\').to_string(),
        (Hive::Hklm, View::V32) if path.starts_with("software\\") => format!("\\registry\\machine\\software\\wow6432node\\{}", &path[9..]),
        (Hive::Hklm, _) => format!("\\registry\\machine\\{path}").trim_end_matches('\\').to_string(),
        (Hive::Hku, _) => format!("\\registry\\user\\{path}").trim_end_matches('\\').to_string(),
    }
}

fn current_user_prefix() -> String {
    // Use the real root handle also used by the write guard. Never guess a different user's hive.
    crate::registry::user_root_name().unwrap_or_else(|| "hkcu".into())
}

fn is_under(phys: &str, key: &str) -> bool {
    phys == key || (phys.len() > key.len() && phys.starts_with(key) && phys.as_bytes()[key.len()] == b'\\')
}

/// Everything `Ctx` needs from one operation.
pub struct Subject<'a> {
    pub path: &'a Path,
    pub is_folder: bool,
    /// The spellings to search, long first.
    pub forms: &'a [String],
    pub plan: Option<&'a Plan>,
    pub app: Option<&'a InstalledApp>,
    pub forced: Option<&'a Forced>,
    pub msi: Option<&'a MsiManifest>,
}

impl Ctx {
    pub fn new(env: &Env, s: &Subject) -> Ctx {
        Self::with_anchors(env, s).0
    }

    fn for_walk(env: &Env, forms: &[String], folder: bool) -> Ctx {
        let needle = |t: &str| Needle { text: squash(t), bare: false };
        let mut seen = HashSet::new();
        let needles: Vec<Needle> = forms.iter().map(|f| needle(f)).filter(|n| seen.insert(n.text.clone())).collect();
        let origs = forms.iter().map(|f| f.to_lowercase()).collect();
        Ctx {
            needles,
            origs,
            folder,
            windows_dir: env.folders.windows_dir.clone(),
            offered_keys: vec![],
            offered_values: HashSet::new(),
            reference_values: HashSet::new(),
            targeted_exact: vec![],
            targeted_tree: vec![],
            installer_exact: vec![],
            installer_data: None,
            own_product: None,
            nested: vec![],
            own_names: HashSet::new(),
            other_names: HashMap::new(),
            other_products: HashMap::new(),
        }
    }

    fn set_names(&mut self, app: &InstalledApp, forced: Option<&Forced>) {
        self.own_names.extend(crate::scan::vendor_names(app));
        if let Some(f) = forced {
            self.own_names.extend(f.search_names.iter().map(|n| n.to_lowercase()));
        }
    }

    fn with_anchors(env: &Env, s: &Subject) -> (Ctx, Option<crate::safety::Anchors>) {
        let mut inventory = None;
        let needle = |t: &str| Needle { text: squash(t), bare: false };
        let user_prefix = current_user_prefix();
        let ph = |p: &RegPath| phys_of(p, &user_prefix);
        let mut c = Self::for_walk(env, s.forms, s.is_folder);
        c.own_product = s.msi.map(|m| m.product.to_uppercase());
        if let Some(plan) = s.plan {
            let fw = ph(&env.firewall_rules);
            for cand in &plan.candidates {
                match &cand.target {
                    Target::RegKey { key } => c.offered_keys.push(ph(key)),
                    Target::RegValue { key, name } | Target::RegRevert { key, name, .. } => {
                        c.offered_values.insert((ph(key), name.to_lowercase()));
                    }
                    Target::FirewallRule { id } => {
                        c.offered_values.insert((fw.clone(), id.to_lowercase()));
                    }
                    _ => {}
                }
            }
            for r in plan.references.iter().flat_map(|r| &r.found) {
                c.reference_values.insert((ph(&r.key), r.value.to_lowercase()));
            }
        }
        // the places a targeted section reads and judges (docs/mentions.md, "What is dropped")
        c.targeted_tree = env.uninstall_roots.iter().chain(&env.app_paths_roots).chain([&env.user_assist, &env.feature_usage]).map(&ph).collect();
        c.targeted_exact = env.run_roots.iter().chain(&env.autoruns).chain(&env.app_compat).chain([&env.mui_cache]).map(&ph).collect();
        c.installer_exact = std::iter::once(&env.orphans.installer_folders).chain(&env.shared_dlls).map(&ph).collect();
        c.installer_data = Some(ph(&env.installer_data));
        // the other programs: nested folders, vendor names, product codes
        if let (Some(app), true) = (s.app, s.is_folder) {
            c.set_names(app, s.forced);
            if let Ok((others, unread)) = crate::ops::others(env, app) {
                let anchors = crate::scan::anchors_of(env, &others);
                c.nested = anchors.dirs.iter().chain(&anchors.derived_dirs).filter(|o| crate::paths::is_inside(o, s.path)).map(|o| needle(&o.to_string_lossy())).collect();
                for (n, owner) in &anchors.vendors {
                    if !c.own_names.contains(n) {
                        c.other_names.insert(n.clone(), owner.clone());
                    }
                }
                if unread == (None, None) {
                    inventory = Some(anchors);
                }
                for o in &others {
                    if let Some(p) = &o.product_code {
                        c.other_products.insert(p.to_uppercase(), clean(&o.display_name));
                    }
                }
            }
        }
        (c, inventory)
    }

    fn matches(&self, text: &str) -> bool {
        names(&squash(text), &self.needles, self.folder)
    }
}

/// A hit before it is judged.
struct Hit {
    /// Physical name of the key, lower case.
    phys: String,
    key: RegPath,
    /// The simulated HKLM view has no Windows redirection. The report still uses the
    /// logical key, but the live checks need the exact HKCU address visited by the walk.
    fixture_key: Option<RegPath>,
    value: Option<String>,
    at: MentionWhere,
    text: String,
    list: bool,
    binary: bool,
    /// The vendor key the record lies under (`Software\<vendor>`).
    vendor: Option<String>,
}

enum Verdict {
    Drop(fn(&mut Skipped)),
    Show(MentionGroup, Option<String>),
}

impl Ctx {
    fn judge(&self, h: &Hit) -> Verdict {
        let val = h.value.as_deref().map(str::to_lowercase);
        let v = val.clone().unwrap_or_default();
        if self.offered_keys.iter().any(|k| is_under(&h.phys, k)) || (val.is_some() && self.offered_values.contains(&(h.phys.clone(), v.clone()))) {
            return Verdict::Drop(|s| s.offered += 1);
        }
        if val.is_some() && self.reference_values.contains(&(h.phys.clone(), v.clone())) {
            return Verdict::Drop(|s| s.references += 1);
        }
        let path = &h.key.path;
        let is_data = h.at == MentionWhere::Data;
        let user_data = self.installer_data.as_deref().filter(|d| is_under(&h.phys, d));
        if let Some(d) = user_data {
            // `UserData\<SID>\Components\<component>`: the value name is a packed product code, the data a path of its component
            let rel: Vec<&str> = h.phys[d.len()..].split('\\').filter(|x| !x.is_empty()).collect();
            if rel.len() == 3 && rel[1] == "components" && is_data && h.value.is_some() {
                let code = crate::msi::unsquish(h.value.as_deref().unwrap_or_default());
                return match code {
                    Some(c) if self.own_product.as_deref() == Some(c.as_str()) => Verdict::Drop(|s| s.targeted += 1),
                    Some(c) => Verdict::Show(MentionGroup::Installer, Some(self.other_products.get(&c).cloned().unwrap_or(c))),
                    None => Verdict::Drop(|s| s.installer += 1),
                };
            }
            return Verdict::Drop(|s| s.installer += 1);
        }
        if self.targeted_tree.iter().any(|k| is_under(&h.phys, k)) || (val.is_some() && self.targeted_exact.contains(&h.phys)) || (is_data && is_server_default(path, h.value.as_deref())) {
            return Verdict::Drop(|s| s.targeted += 1);
        }
        if self.installer_exact.contains(&h.phys) || is_installer_record(path) {
            return Verdict::Drop(|s| s.installer += 1);
        }
        if !self.nested.is_empty() && names(&squash(&h.text), &self.nested, true) {
            return Verdict::Drop(|s| s.nested += 1);
        }
        if in_windows_place(path) {
            return Verdict::Show(MentionGroup::Windows, None);
        }
        if let Some(owner) = h.vendor.as_deref().and_then(|x| self.other_names.get(&x.to_lowercase())) {
            return Verdict::Show(MentionGroup::Other, Some(owner.clone()));
        }
        Verdict::Show(MentionGroup::Program, None)
    }
}

// ---------- the walk ----------

struct RootCtx {
    kind: RootKind,
    key: RegPath,
    phys: String,
    skip: Vec<String>,
    patterns: Vec<&'static str>,
}

struct Item {
    root: usize,
    rel: String,
}

#[derive(Default)]
struct Acc {
    /// A root itself could not be opened or identified, independent of unreadable individual subkeys.
    root_failed: bool,
    hits: Vec<Hit>,
    batches: Vec<usize>,
    raw_bytes: usize,
    denied: u32,
    denied_keys: Vec<RegPath>,
    vanished: u32,
    too_long: u32,
    too_deep: u32,
    dropped: u32,
    links: u32,
    keys: u64,
    values: u64,
    not_walked: Vec<RegPath>,
}

impl Acc {
    fn merge(&mut self, o: Acc) {
        self.root_failed |= o.root_failed;
        self.batches.push(o.hits.len());
        self.hits.extend(o.hits);
        self.denied += o.denied;
        self.denied_keys.extend(o.denied_keys);
        self.vanished += o.vanished;
        self.too_long += o.too_long;
        self.too_deep += o.too_deep;
        self.dropped += o.dropped;
        self.links += o.links;
        self.keys += o.keys;
        self.values += o.values;
        self.not_walked.extend(o.not_walked);
    }
}

struct Walk<'a> {
    ctx: &'a Ctx,
    limits: &'a Limits,
    cancel: &'a AtomicBool,
    start: Instant,
    keys: AtomicU64,
    cut: AtomicU8,
}

const CUT_DEADLINE: u8 = 1;
const CUT_KEYS: u8 = 2;

impl Walk<'_> {
    fn stopped(&self) -> bool {
        self.cut.load(Ordering::Relaxed) != 0 || self.cancel.load(Ordering::Relaxed)
    }

    fn set_cut(&self, c: u8) {
        let _ = self.cut.compare_exchange(0, c, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// Counted once per key; sample the clock every 256 keys. Even a short walk must observe cancellation.
    fn tick(&self, acc: &mut Acc) -> bool {
        acc.keys += 1;
        let n = self.keys.fetch_add(1, Ordering::Relaxed) + 1;
        if n > self.limits.max_keys {
            self.set_cut(CUT_KEYS);
        } else if n.is_multiple_of(256) && self.start.elapsed() > self.limits.deadline {
            self.set_cut(CUT_DEADLINE);
        }
        !self.stopped()
    }

    fn logical_key(&self, root: &RootCtx, rel: &str) -> (View, RegPath) {
        let (view, lrel) = logical(root.kind, rel);
        let path = match (root.key.path.is_empty(), lrel.is_empty()) {
            (true, _) => lrel,
            (false, true) => root.key.path.clone(),
            (false, false) => format!("{}\\{lrel}", root.key.path),
        };
        (view, RegPath::new(root.key.hive, view, path))
    }

    fn failed(&self, acc: &mut Acc, root: &RootCtx, rel: &str, code: u32) {
        if code == NOT_FOUND || code == KEY_DELETED {
            acc.vanished += 1;
        } else {
            acc.denied += 1;
            if acc.denied_keys.len() < MAX_DENIED_LISTED {
                let mut key = self.logical_key(root, rel).1;
                key.path = clean_path(&key.path);
                acc.denied_keys.push(key);
            }
        }
    }

    fn skipped_here(&self, root: &RootCtx, rel: &str) -> Option<&'static str> {
        if !root.skip.is_empty() {
            let full = if root.key.path.is_empty() { rel.to_lowercase() } else { format!("{}\\{}", root.key.path, rel).to_lowercase() };
            if root.skip.iter().any(|s| is_under(&full, s)) {
                return Some("");
            }
        }
        root.patterns.iter().find(|p| under_ci(rel, p)).copied()
    }

    fn push(&self, acc: &mut Acc, hit: Hit) {
        // Bound memory independently of the visible row cap. A raw value can occupy 64 KiB.
        let bytes = hit.text.len() + hit.phys.len() + hit.key.path.len() + hit.value.as_ref().map_or(0, String::len)
            + hit.fixture_key.as_ref().map_or(0, |k| k.path.len());
        if acc.hits.len() >= 20_000 || acc.raw_bytes + bytes > 16 * 1024 * 1024 {
            acc.dropped += 1;
            return;
        }
        acc.raw_bytes += bytes;
        acc.hits.push(hit);
    }

    /// The values of one open key, and its name when `name` is given.
    fn read_key(&self, acc: &mut Acc, root: &RootCtx, h: HKEY, rel: &str, name: Option<&str>, info: &Info) {
        let hit_for = |value: Option<&str>, at: MentionWhere, text: String, list: bool, binary: bool| Hit {
            phys: format!("{}\\{}", root.phys, rel.to_lowercase()).trim_end_matches('\\').to_string(),
            key: self.logical_key(root, rel).1,
            fixture_key: (root.kind == RootKind::MachineSoftware && root.key.hive == Hive::Hkcu && !rel.is_empty()).then(|| root.key.child(rel)),
            value: value.map(str::to_string),
            at,
            text,
            list,
            binary,
            vendor: {
                let lrel = logical(root.kind, rel).1;
                let mut c = lrel.split('\\');
                match root.kind {
                    RootKind::User if c.next().is_some_and(|x| x.eq_ignore_ascii_case("software")) => c.next().map(str::to_string),
                    RootKind::MachineSoftware => c.next().map(str::to_string),
                    _ => None,
                }
            },
        };
        if let Some(n) = name
            && n.contains(':')
            && self.ctx.matches(&key_name_text(n))
        {
            self.push(acc, hit_for(None, MentionWhere::KeyName, n.to_string(), false, false));
        }
        if info.values == 0 {
            return;
        }
        let mut count = 0;
        let v32 = || matches!(root.kind, RootKind::MachineSoftware | RootKind::UserClasses) && logical(root.kind, rel).0 == View::V32;
        let (too_long, err) = each_value(h, info, self.cancel, |vname, vtype, data| {
            count += 1;
            let name_hit = vname.contains(':') && self.ctx.matches(vname);
            let decoded = data.and_then(|d| decode_value(vtype, d, &v32, &self.ctx.windows_dir));
            if let Some((text, binary)) = decoded.filter(|(t, _)| t.contains(':') && self.ctx.matches(t)) {
                let items: Vec<&str> = text.split(['\n', ';']).map(str::trim).filter(|i| !i.is_empty()).collect();
                let list = items.len() > 1 && items.iter().any(|i| !self.ctx.matches(i));
                let shown = if binary { self.binary_snippet(&text) } else { text };
                self.push(acc, hit_for(Some(vname), MentionWhere::Data, shown, list, binary));
            } else if name_hit {
                self.push(acc, hit_for(Some(vname), MentionWhere::ValueName, vname.to_string(), false, false));
            }
        });
        acc.too_long += too_long;
        acc.values += count;
        if let Some(code) = err {
            self.failed(acc, root, rel, code);
        }
    }

    /// The part of a binary value's text from the first spelling of the folder on.
    fn binary_snippet(&self, text: &str) -> String {
        let low = text.to_lowercase();
        let at = self.ctx.origs.iter().filter_map(|o| low.find(o.as_str())).min().unwrap_or(0);
        text[at.min(text.len())..].chars().filter(|c| !c.is_control()).take(TEXT_MAX).collect()
    }

    /// One key below `parent`, opened without following links: counted, checked for a link, read, and its children walked.
    fn enter(&self, acc: &mut Acc, root: &RootCtx, parent: HKEY, rel: &str, leaf: &str, depth: u32) {
        let k = match open_nolink(parent, leaf) {
            Ok(k) => k,
            Err(c) => return self.failed(acc, root, rel, c),
        };
        if !self.tick(acc) {
            return;
        }
        let info = match info_of(k.0) {
            Ok(i) => i,
            Err(c) => return self.failed(acc, root, rel, c),
        };
        if is_link(parent, leaf, &k, &info) {
            acc.links += 1;
            return;
        }
        self.read_key(acc, root, k.0, rel, Some(leaf), &info);
        if info.subkeys == 0 {
            return;
        }
        if depth >= self.limits.max_depth {
            acc.too_deep += 1;
            return;
        }
        for name in child_names(k.0, &info, self.cancel) {
            if self.stopped() {
                return;
            }
            let crel = format!("{rel}\\{name}");
            if let Some(p) = self.skipped_here(root, &crel) {
                if !p.is_empty() {
                    acc.not_walked.push(self.logical_key(root, &crel).1);
                }
                continue;
            }
            self.enter(acc, root, k.0, &crel, &name, depth + 1);
        }
    }
}

/// The result of one walk before the report is assembled.
struct Walked {
    acc: Acc,
    cut: Option<Cut>,
}

fn walk(env: &Env, ctx: &Ctx, limits: &Limits, cancel: &AtomicBool, user_roots: bool) -> Walked {
    let w = Walk { ctx, limits, cancel, start: Instant::now(), keys: AtomicU64::new(0), cut: AtomicU8::new(0) };
    let mut acc = Acc::default();
    let mut opened: Vec<(RootCtx, Key)> = vec![];
    // the coordinator: each root's own values, the depth-1 keys and their values, and the work list of depth-2 keys
    let mut items: Vec<Item> = vec![];
    for r in &env.mention_roots {
        if w.stopped() {
            break;
        }
        if !user_roots && matches!(r.kind, RootKind::User | RootKind::UserClasses) {
            continue;
        }
        let k = match crate::registry::open(&r.key, KEY_READ.0) {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                acc.root_failed = true;
                acc.denied += 1;
                acc.denied_keys.push(r.key.clone());
                continue;
            }
        };
        // a handle of our own (the winreg key closes at the end of this turn)
        let Ok(own) = open_follow(HKEY(k.raw_handle() as *mut _), "") else {
            acc.root_failed = true;
            continue;
        };
        let h = own.0;
        let Some(phys) = nt_name(h) else {
            acc.root_failed = true;
            acc.denied += 1;
            continue;
        };
        let rc = RootCtx { kind: r.kind, key: r.key.clone(), phys, skip: r.skip.clone(), patterns: skip_patterns(r.kind) };
        let Ok(info) = info_of(h) else {
            acc.root_failed = true;
            continue;
        };
        if !w.tick(&mut acc) {
            break;
        }
        w.read_key(&mut acc, &rc, h, "", None, &info);
        if r.recurse {
            for n1 in child_names(h, &info, cancel) {
                if w.stopped() {
                    break;
                }
                if let Some(p) = w.skipped_here(&rc, &n1) {
                    if !p.is_empty() {
                        acc.not_walked.push(w.logical_key(&rc, &n1).1);
                    }
                    continue;
                }
                let k1 = match open_nolink(h, &n1) {
                    Ok(k) => k,
                    Err(c) => {
                        w.failed(&mut acc, &rc, &n1, c);
                        continue;
                    }
                };
                if !w.tick(&mut acc) {
                    break;
                }
                let Ok(i1) = info_of(k1.0) else { continue };
                if is_link(h, &n1, &k1, &i1) {
                    acc.links += 1;
                    continue;
                }
                w.read_key(&mut acc, &rc, k1.0, &n1, Some(&n1), &i1);
                for n2 in child_names(k1.0, &i1, cancel) {
                    if w.stopped() {
                        break;
                    }
                    let rel = format!("{n1}\\{n2}");
                    if let Some(p) = w.skipped_here(&rc, &rel) {
                        if !p.is_empty() {
                            acc.not_walked.push(w.logical_key(&rc, &rel).1);
                        }
                        continue;
                    }
                    items.push(Item { root: opened.len(), rel });
                }
            }
        }
        opened.push((rc, own));
    }
    if let Some(h) = &limits.before_walk {
        h();
    }
    let next = AtomicUsize::new(0);
    acc.batches.push(acc.hits.len());
    let merged = Mutex::new(acc);
    let n = limits.threads.max(1).min(items.len().max(1));
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                let mut a = Acc::default();
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= items.len() || w.stopped() {
                        break;
                    }
                    let it = &items[i];
                    let (rc, h) = &opened[it.root];
                    let (parent_rel, leaf) = it.rel.rsplit_once('\\').unwrap_or(("", &it.rel));
                    // open the depth-1 parent first so the leaf is opened relative to it (the last component is the one `OPEN_LINK` applies to)
                    match open_nolink(h.0, parent_rel) {
                        Ok(p) => w.enter(&mut a, rc, p.0, &it.rel, leaf, 2),
                        Err(c) => w.failed(&mut a, rc, parent_rel, c),
                    }
                }
                merged.lock().unwrap_or_else(std::sync::PoisonError::into_inner).merge(a);
            });
        }
    });
    let cut = match w.cut.load(Ordering::SeqCst) {
        _ if cancel.load(Ordering::SeqCst) => Some(Cut::Cancel),
        CUT_DEADLINE => Some(Cut::Deadline),
        CUT_KEYS => Some(Cut::Keys),
        _ => None,
    };
    Walked { acc: merged.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner), cut }
}

fn rank(g: MentionGroup) -> u8 {
    g as u8
}

/// Runs one search and assembles the report: sorted by group, key, value; the denied keys, the rows and the not-walked list capped.
fn run(env: &Env, ctx: &Ctx, measure: Option<&places::Rules>, limits: &Limits, cancel: &AtomicBool, user_roots: bool, mut m: Mentions) -> Mentions {
    let t = Instant::now();
    let Walked { acc, cut } = walk(env, ctx, limits, cancel, user_roots);
    let mut rows = Vec::new();
    let mut hits = acc.hits.into_iter();
    'batches: for count in acc.batches {
        let start = rows.len();
        for h in hits.by_ref().take(count) {
            if cancel.load(Ordering::Relaxed) {
                break 'batches;
            }
            match ctx.judge(&h) {
                Verdict::Drop(f) => f(&mut m.skipped),
                Verdict::Show(group, owner) if rows.len() - start < limits.rows_per_worker => rows.push((h, group, owner)),
                Verdict::Show(..) => m.dropped += 1,
            }
        }
    }
    rows.sort_by_cached_key(|(r, group, _)| (rank(*group), r.key.path.to_lowercase(), r.key.view as u8, r.value.clone().unwrap_or_default().to_lowercase()));
    if rows.len() > limits.rows_total {
        m.dropped += (rows.len() - limits.rows_total) as u32;
        rows.truncate(limits.rows_total);
    }
    for (h, group, owner) in rows {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let (offered, ticked) = if let Some(rules) = measure {
            rules.predict(&h)
        } else {
            ("no: no verified context".into(), false)
        };
        // Use the original names for every lookup. Display labels can be truncated or stripped of controls.
        let mut key = h.key;
        key.path = clean_path(&key.path);
        m.found.push(Mention { key, value: h.value.map(|v| clean(&v)), at: h.at, group, owner, list: h.list, binary: h.binary, text: show_text(&h.text), offered, ticked });
    }
    m.denied = acc.denied;
    m.denied_keys = acc.denied_keys;
    m.denied_keys.truncate(MAX_DENIED_LISTED);
    m.vanished = acc.vanished;
    m.too_long = acc.too_long;
    m.too_deep = acc.too_deep;
    m.dropped += acc.dropped;
    m.links = acc.links;
    m.keys = acc.keys;
    m.values = acc.values;
    m.not_walked = acc.not_walked;
    m.not_walked.sort_by_key(|p| p.display().to_lowercase());
    m.not_walked.dedup();
    // A request can also arrive after the workers finish, while the report is being classified.
    m.cut = if cancel.load(Ordering::SeqCst) { Some(Cut::Cancel) } else { cut };
    m.ms = t.elapsed().as_millis() as u64;
    m
}

// ---------- spellings of the folder ----------

fn long_name(p: &str) -> Option<String> {
    let w = crate::wide(p);
    let mut buf = vec![0u16; 1024];
    // SAFETY: `w` is NUL-terminated and the buffer is passed with its length.
    let n = unsafe { GetLongPathNameW(PCWSTR(w.as_ptr()), Some(&mut buf)) } as usize;
    (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
}

/// The long spelling of an existing path and every mix of its long and 8.3 component names (at most `MAX_FORMS`; past four components with a distinct
/// short name only all-long and all-short). None when no component has a distinct short name.
pub(crate) fn forms_of(path: &Path) -> Option<PathForms> {
    let long = crate::safety::canon_if_exists(path);
    let short = crate::orphans::disk::short_path(&long)?;
    let (l, s) = (long.to_string_lossy().into_owned(), short.to_string_lossy().into_owned());
    let (lc, sc): (Vec<&str>, Vec<&str>) = (l.split('\\').collect(), s.split('\\').collect());
    if lc.len() != sc.len() {
        return None;
    }
    let distinct: Vec<usize> = (1..lc.len()).filter(|&i| !lc[i].eq_ignore_ascii_case(sc[i])).collect();
    if distinct.is_empty() {
        return None;
    }
    let (cut, mut forms) = (distinct.len() > 4, vec![l.clone()]);
    if cut {
        forms.push(s.clone());
    } else {
        for mask in 1..(1u32 << distinct.len()) {
            let mut c = lc.clone();
            for (b, &i) in distinct.iter().enumerate() {
                if mask >> b & 1 == 1 {
                    c[i] = sc[i];
                }
            }
            forms.push(c.join("\\"));
        }
    }
    forms.truncate(MAX_FORMS);
    Some(PathForms { of: path.to_string_lossy().into_owned(), forms, cut })
}

/// The 8.3 spelling of an existing path, when it differs (tests).
#[doc(hidden)]
pub fn short_of(p: &Path) -> Option<String> {
    crate::orphans::disk::short_path(p).map(|s| s.to_string_lossy().into_owned())
}

/// The spellings to search for `path`: the recorded ones when they were recorded for this very path, else computed now when the folder still exists.
/// A recorded 8.3 spelling that now resolves to another folder is dropped and returned in the second list.
fn spellings(path: &Path, recorded: Option<&PathForms>) -> (Vec<String>, Vec<String>, bool) {
    let long = path.to_string_lossy().into_owned();
    let live;
    let rec = match recorded.filter(|r| crate::paths::norm(Path::new(&r.of)) == crate::paths::norm(path)) {
        Some(r) => Some(r),
        None => {
            live = forms_of(path);
            live.as_ref()
        }
    };
    let (mut forms, mut dropped) = (vec![long.clone()], vec![]);
    for f in rec.map(|r| r.forms.as_slice()).unwrap_or_default() {
        if crate::paths::norm(Path::new(f)) == crate::paths::norm(Path::new(&long)) || forms.contains(f) {
            continue;
        }
        // a spelling that resolves now must resolve to this folder; one that does not resolve (the folder is gone) is kept
        if long_name(f).is_some_and(|r| crate::paths::norm(Path::new(&r)) != crate::paths::norm(path)) {
            dropped.push(f.clone());
        } else {
            forms.push(f.clone());
        }
    }
    (forms, dropped, rec.is_some_and(|r| r.cut))
}

// ---------- entry points ----------

struct Input<'a> {
    op_id: &'a str,
    launch: Option<&'a Launch>,
    app: &'a InstalledApp,
    plan: Option<&'a Plan>,
    forced: Option<&'a Forced>,
    msi: Option<&'a MsiManifest>,
    forms: Option<&'a PathForms>,
    package: bool,
}

pub(crate) fn read_user_roots(env: &Env) -> bool {
    env.sandbox || user_roots_allowed(crate::elevation::is_elevated(), crate::elevation::user_sid().ok().as_deref(), crate::open::shell_user_sid().as_deref())
}

fn search(env: &Env, i: Input, limits: &Limits, cancel: &AtomicBool) -> Mentions {
    let mut m = Mentions { op_id: i.op_id.to_string(), plan_ms: i.plan.map_or(0, |p| p.created_ms), ..Default::default() };
    if i.package {
        m.why = Some(NoWalk::Package);
        return m;
    }
    let Some(plan) = i.plan else {
        m.why = Some(NoWalk::NoPlan);
        return m;
    };
    let confirmed = matches!(plan.install_dir_status, DirStatus::Confirmed {}).then_some(plan.install_dir.as_deref()).flatten();
    let (path, is_folder) = match i.forced {
        Some(f) => match f.folder.as_deref() {
            Some(d) => (d, true),
            None => (f.picked.as_path(), false),
        },
        None => match confirmed {
            Some(d) => (d, true),
            None => {
                m.why = Some(NoWalk::NoFolder);
                return m;
            }
        },
    };
    let (forms, dropped, cut) = spellings(path, i.forms);
    m.folder = Some(path.to_string_lossy().into_owned());
    m.spellings = forms.clone();
    m.forms_dropped = dropped;
    m.forms_cut = cut;
    let user_roots = read_user_roots(env);
    m.user_skipped = !user_roots;
    let (ctx, anchors) = Ctx::with_anchors(env, &Subject { path, is_folder, forms: &forms, plan: Some(plan), app: Some(i.app), forced: i.forced, msi: i.msi });
    let rules = anchors.as_ref().filter(|_| user_roots).map(|a| places::Rules::new(env, &i, path, a, &ctx));
    run(env, &ctx, rules.as_ref(), limits, cancel, user_roots, m)
}

/// The mentions for an operation's current plan (a package, or an operation with no confirmed folder, gets `why`).
pub fn for_op(env: &Env, op: &Operation, cancel: &AtomicBool) -> Mentions {
    for_op_with(env, op, &Limits::default(), cancel)
}

pub fn for_op_with(env: &Env, op: &Operation, limits: &Limits, cancel: &AtomicBool) -> Mentions {
    let package = crate::ops::is_package_op(op);
    let i = Input { op_id: &op.id, launch: Some(&op.launch), app: &op.app, plan: op.plan.as_ref(), forced: op.forced.as_ref(), msi: op.msi.as_ref(), forms: op.path_forms.as_ref(), package };
    search(env, i, limits, cancel)
}

/// The same for the preview plan of an installed program (the CLI): the program is still installed, so its live registrations are all there.
pub fn for_app(env: &Env, app_id: &str, cancel: &AtomicBool) -> Result<Mentions> {
    let d = crate::ops::describe(env, app_id)?;
    let plan = crate::ops::preview(env, app_id)?;
    let i = Input { op_id: "", launch: d.launch.as_ref(), app: &d.app, plan: Some(&plan), forced: None, msi: None, forms: None, package: d.app.package.is_some() };
    Ok(search(env, i, &Limits::default(), cancel))
}

/// A search of a folder with no plan and no dedupe (the walker's own tests).
pub fn search_folder(env: &Env, path: &Path, is_folder: bool, limits: &Limits, cancel: &AtomicBool) -> Mentions {
    let (forms, ..) = spellings(path, None);
    let ctx = Ctx::new(env, &Subject { path, is_folder, forms: &forms, plan: None, app: None, forced: None, msi: None });
    let m = Mentions { folder: Some(path.to_string_lossy().into_owned()), spellings: forms, ..Default::default() };
    run(env, &ctx, None, limits, cancel, true, m)
}

// ---------- CSV ----------

/// One row per mention plus `meta` rows for the counts, so the owner can label the rows (docs/mentions.md, "Measuring protocol").
pub fn csv(m: &Mentions) -> String {
    use crate::orphans::csv_cell;
    let mut out = String::from("kind,group,where,view,key,value,owner,list,binary,text,offered,ticked\n");
    for r in &m.found {
        let g = format!("{:?}", r.group).to_lowercase();
        let at = match r.at {
            MentionWhere::Data => "data",
            MentionWhere::ValueName => "valueName",
            MentionWhere::KeyName => "keyName",
        };
        let hive = if r.key.hive == Hive::Hklm { "HKLM" } else { "HKCU" };
        out.push_str(&format!(
            "mention,{g},{at},{},{},{},{},{},{},{},{},{}\n",
            if r.key.view == View::V32 { 32 } else { 64 },
            csv_cell(&format!("{hive}\\{}", r.key.path)),
            csv_cell(r.value.as_deref().unwrap_or("")),
            csv_cell(r.owner.as_deref().unwrap_or("")),
            r.list,
            r.binary,
            csv_cell(&r.text),
            csv_cell(&r.offered),
            r.ticked
        ));
    }
    let s = &m.skipped;
    let meta = [
        ("offered", s.offered as u64),
        ("references", s.references as u64),
        ("targeted", s.targeted as u64),
        ("installerRecords", s.installer as u64),
        ("nested", s.nested as u64),
        ("denied", m.denied as u64),
        ("vanished", m.vanished as u64),
        ("tooLong", m.too_long as u64),
        ("tooDeep", m.too_deep as u64),
        ("dropped", m.dropped as u64),
        ("links", m.links as u64),
        ("keys", m.keys),
        ("values", m.values),
        ("ms", m.ms),
        ("rows", m.found.len() as u64),
        ("planMs", m.plan_ms),
        ("userSkipped", m.user_skipped as u64),
        ("cut", m.cut.is_some() as u64),
        ("deadline", (m.cut == Some(Cut::Deadline)) as u64),
        ("notRun", m.why.is_some() as u64),
        ("error", m.error.is_some() as u64),
        ("formsCut", m.forms_cut as u64),
        ("formsDropped", m.forms_dropped.len() as u64),
    ];
    for (k, v) in meta {
        out.push_str(&format!("meta,,,,{},{v},,,,,,\n", csv_cell(k)));
    }
    out.push_str(&format!("meta,,,,\"opId\",{},,,,,,\n", csv_cell(&m.op_id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_user_root_is_walked() {
        let mut env = Env::system().unwrap();
        env.mention_roots.retain(|r| r.kind == RootKind::User);
        assert_eq!(env.mention_roots.len(), 1);
        env.mention_roots[0].recurse = false;
        let report = search_folder(&env, Path::new(r"C:\UniMentionsTest"), true, &Limits::default(), &AtomicBool::new(false));
        assert_eq!((report.keys, report.denied), (1, 0));
        let key = RegPath::new(Hive::Hkcu, View::V64, "Software");
        let physical = phys_of(&key, "unknown");
        assert_eq!(format!(r"{}\software", current_user_prefix()), physical);
    }

    #[test]
    fn logical_mapping_table() {
        use RootKind::*;
        let v = |k, rel: &str| {
            let (v, p) = logical(k, rel);
            (if v == View::V32 { 32 } else { 64 }, p)
        };
        assert_eq!(v(MachineSoftware, r"WOW6432Node\Vendor\App"), (32, r"Vendor\App".into()));
        assert_eq!(v(MachineSoftware, r"wow6432node"), (64, "wow6432node".into()), "the container itself is a literal key");
        assert_eq!(v(MachineSoftware, r"Vendor\App"), (64, r"Vendor\App".into()));
        for r in ["CLSID", "DirectShow", "Interface", "Media Type", "MediaFoundation", "clsid"] {
            assert_eq!(v(MachineSoftware, &format!(r"Classes\WOW6432Node\{r}\{{x}}")), (32, format!(r"Classes\{r}\{{x}}")), "{r}");
        }
        assert_eq!(v(MachineSoftware, r"Classes\WOW6432Node\VRFAUTO.AppVerifierManager"), (64, r"Classes\WOW6432Node\VRFAUTO.AppVerifierManager".into()), "a literal child stays literal");
        assert_eq!(v(MachineSoftware, r"Classes\WOW6432Node\AppID\x"), (64, r"Classes\WOW6432Node\AppID\x".into()), "AppID is shared, not redirected");
        assert_eq!(v(User, r"Software\Wow6432Node\X"), (64, r"Software\Wow6432Node\X".into()), "HKCU is never mapped");
        assert_eq!(v(UserClasses, r"WOW6432Node\CLSID\{x}"), (32, r"CLSID\{x}".into()));
        assert_eq!(v(UserClasses, r"WOW6432Node\Other.X"), (64, r"WOW6432Node\Other.X".into()));
        assert_eq!(v(Machine, r"WOW6432Node\X"), (64, r"WOW6432Node\X".into()));
    }

    #[test]
    fn decode_values() {
        let w = Path::new(r"C:\Windows");
        let u = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let mut sz = u(r"C:\x\a.exe");
        sz.extend([0, 0]);
        assert_eq!(decode_value(1, &sz, &|| false, w), Some((r"C:\x\a.exe".into(), false)));
        let mut multi = u(r"C:\a");
        multi.extend([0, 0]);
        multi.extend(u(r"D:\b"));
        multi.extend([0, 0, 0, 0]);
        assert_eq!(decode_value(7, &multi, &|| false, w), Some((r"C:\a".to_string() + "\nD:\\b", false)));
        let (t, bin) = decode_value(2, &u(r"%SystemRoot%\x"), &|| false, w).unwrap();
        assert!(!bin && t.to_lowercase().ends_with(r"\x") && !t.contains('%'), "{t}");
        let (t32, _) = decode_value(1, &u(r"%ProgramFiles%\x"), &|| true, w).unwrap();
        assert!(t32.to_lowercase().contains("(x86)") || !t32.contains('%'), "a 32-bit key expands to the x86 folder where there is one: {t32}");
        let mut b = vec![1, 2, 3];
        b.extend(u(r"C:\x\a"));
        assert_eq!(decode_value(3, &b, &|| false, w).map(|x| x.1), Some(true));
        assert!(decode_value(3, &[1, 2, 3, 4], &|| false, w).is_none(), "no :\\ in the bytes");
        assert!(decode_value(3, &u(r"C:\x")[..5], &|| false, w).is_none(), "an odd or short slice does not hold the pattern");
        assert!(decode_value(4, &[1, 0, 0, 0], &|| false, w).is_none(), "a DWORD names nothing");
    }

    #[test]
    fn key_name_hash_form() {
        let needles = vec![Needle { text: squash(r"C:\Program Files\Foo"), bare: false }];
        assert!(names(&squash(&key_name_text(r"C:#Program Files#Foo#foo.exe")), &needles, true));
        assert!(!names(&squash(&key_name_text(r"C:#Program Files#Foobar#foo.exe")), &needles, true));
    }

    #[test]
    fn skip_list_prefixes() {
        let p = skip_patterns(RootKind::MachineSoftware);
        assert!(p.iter().any(|p| under_ci(r"classes\interface\{1}", p)));
        assert!(p.iter().any(|p| under_ci(r"WOW6432Node\Microsoft\Windows\CurrentVersion\SideBySide\Winners", p)));
        assert!(!p.iter().any(|p| under_ci(r"Classes\InterfaceX", p)), "a longer name is not under the prefix");
        assert!(!p.iter().any(|p| under_ci(r"Microsoft\Windows\CurrentVersion\Installer\UserData", p)), "UserData is walked");
        assert!(skip_patterns(RootKind::User).is_empty());
    }

    #[test]
    fn user_roots_rule() {
        assert!(user_roots_allowed(false, Some("S-1"), None));
        assert!(user_roots_allowed(true, Some("S-1"), Some("S-1")));
        assert!(!user_roots_allowed(true, Some("S-1"), Some("S-2")));
        assert!(!user_roots_allowed(true, Some("S-1"), None));
        assert!(!user_roots_allowed(true, None, Some("S-1")));
    }

    #[test]
    fn places_and_shapes() {
        assert!(in_windows_place(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage\AppLaunch"));
        assert!(in_windows_place(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged\C:#x"));
        assert!(!in_windows_place(r"Software\Vendor\App"));
        assert!(is_server_default(r"Classes\x.file\shell\open\command", Some("")));
        assert!(!is_server_default(r"Classes\x.file\shell\open\command", Some("Other")));
        assert!(is_server_default(r"Classes\CLSID\{G}\InprocServer32", Some("")));
        assert!(!is_server_default(r"Classes\CLSID\{G}\InprocServer32", None));
        assert!(is_installer_record(r"Software\Classes\Installer\Products\X"));
        assert!(is_installer_record(r"Software\Microsoft\Installer\Assemblies"));
        assert!(!is_installer_record(r"Software\Vendor\Installer"));
    }

    #[test]
    fn names_are_bounded() {
        let long = "a".repeat(10_000);
        assert!(clean(&long).chars().count() <= 200);
        let deep = vec!["k".repeat(100); 60].join("\\");
        assert!(clean_path(&deep).chars().count() <= KEY_PATH_MAX + 3);
        assert_eq!(show_text(&"x".repeat(1000)).chars().count(), TEXT_MAX);
        assert_eq!(show_text("a\nb\u{202e}\u{7}c"), "a; b\u{202e}c");
    }

    #[test]
    fn csv_columns_and_formula_guard() {
        let m = Mentions {
            op_id: "op-42".into(),
            plan_ms: 100,
            cut: Some(Cut::Deadline),
            user_skipped: true,
            found: vec![Mention { key: RegPath::new(Hive::Hkcu, View::V64, r"Software\Vendor"), value: Some("=cmd".into()), at: MentionWhere::Data, group: MentionGroup::Program, owner: None, list: false, binary: false, text: "+x".into(), offered: "yes".into(), ticked: true }],
            ..Default::default()
        };
        let c = csv(&m);
        let mut lines = c.lines();
        assert_eq!(lines.next().unwrap(), "kind,group,where,view,key,value,owner,list,binary,text,offered,ticked");
        let row = lines.next().unwrap();
        assert!(row.starts_with("mention,program,data,64,"), "{row}");
        assert!(row.ends_with(",\"yes\",true"), "{row}");
        assert!(lines.all(|l| l.split(',').count() == 12));
        assert!(row.contains("\"'=cmd\"") && row.contains("\"'+x\""), "the formula guard prefixes both cells: {row}");
        assert!(c.contains("meta,,,,\"keys\",0"));
        for field in [r#""opId","op-42""#, r#""planMs",100"#, r#""rows",1"#, r#""cut",1"#, r#""deadline",1"#, r#""userSkipped",1"#, r#""notRun",0"#] {
            assert!(c.contains(&format!("meta,,,,{field},,,,,,\n")), "{field}");
        }
    }
}
