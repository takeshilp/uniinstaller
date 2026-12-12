//! Authenticode signatures (docs/signatures.md): the signer of a file, embedded or from a Windows catalog, for "who references this file" and the Startup
//! tab. Display only: a signature is never evidence, a block or a permission, and a valid one never means a file is safe.
//!
//! The verification never runs in this process. A short-lived worker (our own exe with a `--sig-worker` argument) parses the file's bytes: it runs at Low
//! integrity with a filtered token, inside a job, under its mitigations from its first instruction, inherits no handle and gets each file as a read-only
//! duplicate that this side opened under impersonation of the worker's own token (so a handle never grants the worker more than it could open itself).
//! No network and no revocation check: WinTrust runs with `WTD_REVOKE_NONE`, `WTD_REVOCATION_CHECK_NONE` and `WTD_CACHE_ONLY_URL_RETRIEVAL`.
// shortcut: revocation is never checked: a stolen, later revoked certificate shows as valid; upgrade: an online check on an explicit click, after the owner's word.
// shortcut: the worker runs in an AppContainer (a per-user profile `Uniinstaller.SigWorker`) on top of the Low token; if the container cannot start the checker
// uses the Low worker (no AppContainer: it can still use the network and read the user's files), shown as `isolated: false`; upgrade: none, see docs/signatures.md.
// shortcut: all workers of one user share one container (a profile cannot be made per worker), so a compromised worker can open another worker of the same user;
// the pipe (128-bit name, first instance, pid check, fail-closed after the first start) is what keeps checkers apart; upgrade: per-worker SIDs if Windows ever starts derived ones.
// shortcut: a rare CA's root that Windows would download on first sight is `root` ("нет на этом компьютере"): we never let it download; upgrade: none while no network is the rule.
// shortcut: the cache lives for the process, on NTFS and ReFS only, keyed by volume serial, file id, size, last write and change time; a file rewritten with its
// times put back is shown from the cache on the Startup tab (who always checks fresh); upgrade: the file's USN.
// shortcut: one worker per call, files one after another (about 1.4 s for the owner's 127 startup files); upgrade: two workers past 3 s.
// shortcut: limits: 4 GiB per file, 5 s + 1 s per 64 MiB per file, a call deadline up to 5 minutes, 1,000 paths per call, 512 MiB per worker.
// shortcut: "Microsoft" is the Microsoft root policy: WHQL-signed third-party drivers count as Microsoft.
// shortcut: files under `WindowsApps` are `packaged`, not checked (the walk is denied there and the package carries the signature); upgrade: open them under
// Program Files\WindowsApps directly and check the package signature.
// shortcut: app execution aliases and links (Scoop `current`, `All Users`) are `link`; upgrade: resolve the alias or the junction target as who would.
mod proc;
mod verify;

pub use proc::{PROFILE_NAME, remove_container_profile};

use crate::elevation::{self, Impersonating, LOW_RID, OwnedToken};
use crate::model::{SigKind, SigState, SigWhy, Signer};
use crate::paths::{final_path, norm};
use crate::who::{self, MAX_HASH};
use proc::{MIT_BLOCK_NON_MICROSOFT, MIT_EXTENSION_POINT_DISABLE, MIT_NO_LOW_LABEL_IMAGES, MIT_NO_REMOTE_IMAGES, MIT_PREFER_SYSTEM32, MIT_PROHIBIT_DYNAMIC_CODE, MIT_STRICT_HANDLE_CHECKS, Worker};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;

pub const MAX_PATHS: usize = 1000;
pub const MAX_PATH_CHARS: usize = 4096;
/// The longest line either side accepts.
pub(crate) const MAX_LINE: usize = 8192;
const MAX_NAME: usize = 256;
const CACHE_MAX: usize = 4096;
/// What every worker is created under (each measured, docs/signatures.md): signed images only, no dynamic code, no extension points, no remote or Low-label
/// images, System32 first, strict handle checks.
pub const MITIGATIONS: u64 = MIT_BLOCK_NON_MICROSOFT
    | MIT_PROHIBIT_DYNAMIC_CODE
    | MIT_EXTENSION_POINT_DISABLE
    | MIT_NO_REMOTE_IMAGES
    | MIT_NO_LOW_LABEL_IMAGES
    | MIT_PREFER_SYSTEM32
    | MIT_STRICT_HANDLE_CHECKS;

// ---------- the worker command, limits, the wire ----------

/// How to start a worker: the exe, its arguments and environment (`{pipe}` is replaced by the pipe name), the mitigations it is created under.
#[derive(Clone, Debug)]
pub struct WorkerCmd {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub mitigations: u64,
    /// Run the worker in its own AppContainer (docs/signatures.md, roadmap 6b); the default. A checker whose first start fails falls back to the Low worker
    /// (`Checker`, docs/signatures.md). Set from code only: no argument or variable reaches it.
    pub container: bool,
    /// Tests: the container's name instead of a random one (an over-long name cannot be derived, so the start fails).
    #[doc(hidden)]
    pub container_name_override: Option<String>,
    /// Tests, debug builds only: the pipe's DACL does not name the worker's container (the negative control of the pipe).
    #[doc(hidden)]
    pub no_pipe_ace: bool,
}

impl WorkerCmd {
    /// `exe <args...> <pipe>` with the default mitigations: the GUI (`--sig-worker`) and the CLI (`sig-worker`) use it.
    pub fn new(exe: PathBuf, args: &[&str]) -> WorkerCmd {
        let mut args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        args.push("{pipe}".into());
        WorkerCmd { exe, args, env: vec![], mitigations: MITIGATIONS, container: true, container_name_override: None, no_pipe_ace: false }
    }

    /// This very exe as the worker, with `args` before the pipe name.
    pub fn own(args: &[&str]) -> Result<WorkerCmd, crate::Error> {
        Ok(WorkerCmd::new(std::env::current_exe()?, args))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub file_base: Duration,
    pub per_64mib: Duration,
    pub hello: Duration,
    pub call_base: Duration,
    pub call_cap: Duration,
    /// The largest file that is opened (4 GiB).
    pub max_bytes: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { file_base: Duration::from_secs(5), per_64mib: Duration::from_secs(1), hello: Duration::from_secs(5), call_base: Duration::from_secs(30), call_cap: Duration::from_secs(300), max_bytes: MAX_HASH }
    }
}

impl Limits {
    /// The time one file may take: 5 s plus 1 s per 64 MiB (a 4 GiB file: 69 s).
    pub fn file(&self, size: u64) -> Duration {
        self.file_base + self.per_64mib * (size >> 26) as u32
    }
}

/// The time one call may take: the base plus the budget of every file taken on so far, up to the cap, so a hostile file that eats its own budget never eats
/// the time of the files after it.
struct Allowance {
    start: Instant,
    allowed: Duration,
    cap: Duration,
}

impl Allowance {
    fn new(l: &Limits) -> Allowance {
        Allowance { start: Instant::now(), allowed: l.call_base, cap: l.call_cap }
    }
    fn add(&mut self, d: Duration) {
        self.allowed += d;
    }
    fn left(&self) -> Duration {
        self.allowed.min(self.cap).saturating_sub(self.start.elapsed())
    }
}

pub(crate) enum Fail {
    Timeout,
    Dead(String),
}

impl std::fmt::Debug for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::Timeout => f.write_str("timeout"),
            Fail::Dead(s) => f.write_str(s),
        }
    }
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Policies {
    pub signed: bool,
    pub dynamic_code: bool,
    pub extension: bool,
    pub child: bool,
}

/// The first line of a worker: what it really runs as.
#[derive(Serialize, Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct HelloMsg {
    pub hello: u32,
    pub rid: u32,
    pub elevated: bool,
    pub restricted: bool,
    pub policies: Policies,
    /// The token is an AppContainer token, with this many capability SIDs, and the worker could list the user's profile folder (a self-check before any file).
    #[serde(default)]
    pub app_container: bool,
    #[serde(default)]
    pub caps: u32,
    #[serde(default)]
    pub profile: bool,
}

/// What a worker is asked to run as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    Low,
    /// An AppContainer with this many capabilities.
    Container { caps: u32 },
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Request {
    n: u32,
    #[serde(default)]
    h: Option<u64>,
    /// Debug builds only, and only with `UNIINSTALLER_SIG_TEST` set: `hang` or `crash`.
    #[serde(default)]
    test: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wire {
    n: u32,
    state: SigState,
    kind: Option<SigKind>,
    name: String,
    microsoft: bool,
    signed_ms: Option<u64>,
    why: Option<SigWhy>,
    code: u32,
    /// The SHA-1 thumbprints of the signer's chain, leaf first (what the parent looks up in the user's Disallowed store). Empty when no chain was built.
    #[serde(default)]
    chain: Vec<String>,
}

fn required_policies(mitigations: u64) -> Policies {
    Policies {
        signed: mitigations & MIT_BLOCK_NON_MICROSOFT != 0,
        dynamic_code: mitigations & MIT_PROHIBIT_DYNAMIC_CODE != 0,
        extension: mitigations & MIT_EXTENSION_POINT_DISABLE != 0,
        child: true,
    }
}

/// Whether a hello is what the parent asked for: Low, not elevated, not restricted, every requested mitigation on, and in `mode` a container with the asked
/// capabilities that cannot list the user's profile, or no container at all.
fn hello_ok(h: &HelloMsg, mitigations: u64, mode: Mode) -> Result<(), String> {
    let want = required_policies(mitigations);
    let on = |need: bool, got: bool| !need || got;
    if h.hello != 1 || h.rid != LOW_RID || h.elevated || h.restricted {
        return Err(format!("the worker runs as integrity {} elevated {} restricted {}", h.rid, h.elevated, h.restricted));
    }
    match mode {
        Mode::Low if h.app_container => return Err("the worker runs in an AppContainer, which was not asked for".into()),
        Mode::Container { caps } if !h.app_container || h.caps != caps || h.profile => {
            return Err(format!("the worker is not the container that was asked for: appContainer {} capabilities {} (want {caps}) profile readable {}", h.app_container, h.caps, h.profile));
        }
        _ => {}
    }
    let p = h.policies;
    if !(on(want.signed, p.signed) && on(want.dynamic_code, p.dynamic_code) && on(want.extension, p.extension) && on(want.child, p.child)) {
        return Err(format!("a requested mitigation is off: {p:?}"));
    }
    Ok(())
}

fn clean_name(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect()
}

/// What the parent believes of a reply line (docs/signatures.md): anything inconsistent is `None`, the caller answers `unchecked(failed)`. The worker may be
/// compromised, so the line is checked, not trusted.
fn validate(line: &str, n: u32, now_ms: u64) -> Option<(Signer, Vec<String>)> {
    if line.len() > MAX_LINE {
        return None;
    }
    let w: Wire = serde_json::from_str(line).ok()?;
    if w.n != n || w.microsoft && w.state != SigState::Valid {
        return None;
    }
    if w.chain.len() > verify::MAX_CHAIN || !w.chain.iter().all(|t| t.len() == 40 && t.bytes().all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))) {
        return None;
    }
    if w.signed_ms.is_some_and(|t| !(631_152_000_000..=now_ms + 86_400_000).contains(&t)) {
        return None;
    }
    let ok_why = match w.state {
        SigState::Valid | SigState::None => w.why.is_none(),
        SigState::Bad => matches!(w.why, Some(SigWhy::Digest | SigWhy::Malformed)),
        SigState::Untrusted => matches!(w.why, Some(SigWhy::Distrusted | SigWhy::Root | SigWhy::Chain | SigWhy::Expired | SigWhy::Other)),
        SigState::Unchecked => matches!(w.why, Some(SigWhy::NotPe | SigWhy::CatalogUnavailable | SigWhy::Failed)),
        SigState::Unknown => false,
    };
    let name = clean_name(&w.name);
    let ok_shape = match w.state {
        SigState::Valid => !name.is_empty() && w.kind.is_some() && w.code == 0,
        SigState::None => w.kind.is_none() && name.is_empty() && w.signed_ms.is_none(),
        SigState::Unchecked => w.kind.is_none() && name.is_empty() && w.signed_ms.is_none(),
        _ => true,
    };
    (ok_why && ok_shape).then_some((Signer { name, microsoft: w.microsoft, state: w.state, kind: w.kind, signed_ms: w.signed_ms, why: w.why, code: (w.code != 0).then_some(w.code), isolated: None }, w.chain))
}

fn unchecked(why: SigWhy) -> Signer {
    Signer::bare(SigState::Unchecked, Some(why))
}

const USER_DISALLOWED: &str = r"Software\Microsoft\SystemCertificates\Disallowed";

/// The user's own Disallowed store, which an AppContainer worker cannot read, applied by the parent: a chain that holds a certificate the user distrusted is
/// `untrusted/distrusted` (0x800B0111), as WinVerifyTrust says it in a Low worker. It only ever lowers an answer. The lookup is a key name, with no blob parsed.
fn apply_user_disallowed(s: &mut Signer, chain: &[String], distrusted: &dyn Fn(&str) -> bool) {
    if matches!(s.state, SigState::Valid | SigState::Untrusted) && s.why != Some(SigWhy::Distrusted) && chain.iter().any(|t| distrusted(t)) {
        (s.state, s.why, s.microsoft, s.code) = (SigState::Untrusted, Some(SigWhy::Distrusted), false, Some(0x800B_0111));
    }
}

/// Whether `HKCU\...\Disallowed\Certificates\<thumbprint>` exists (the thumbprint is 40 hex characters, validated on the wire).
fn user_distrusts(thumb: &str) -> bool {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(format!(r"{USER_DISALLOWED}\Certificates\{thumb}")).is_ok()
}

/// A user-level Disallowed trust list (CTL): a distrust list the parent does not interpret, so the checker uses the Low worker, which reads it itself.
fn user_disallowed_ctl_present() -> bool {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(format!(r"{USER_DISALLOWED}\CTLs")).is_ok_and(|k| k.enum_keys().next().is_some())
}

/// Where a checker is (docs/signatures.md, the fallback rule): `First` has started no worker; `Container` has had a container worker pass its hello and canary and
/// stays there for life (any later start failure fails closed); `Low` runs the Low worker (asked for, or fallen back to).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Life {
    First,
    Container,
    Low,
}

/// Whether a failed start may be answered by the Low worker: only the very first start of a checker, before any file was given to a worker, and never when the
/// pipe was taken by another process (that is evidence of an attack, not a missing feature).
pub(crate) fn fallback_allowed(life: Life, attack: bool) -> bool {
    life == Life::First && !attack
}

// ---------- the cache and the deny list ----------

/// What identifies one version of a file: the volume serial, the 128-bit file id, size, last write and change time (the change time moves on every write,
/// whatever a program sets the last-write time to).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Ident {
    volume: u64,
    id: [u8; 16],
    size: u64,
    write: i64,
    change: i64,
}

/// The identity of an open file and whether results may be cached by it: NTFS and ReFS only (FAT and exFAT ids are synthetic and reused) and a change time.
fn ident_of(f: &File) -> Option<(Ident, bool)> {
    use windows::Win32::Storage::FileSystem::{FILE_BASIC_INFO, FILE_ID_INFO, FileBasicInfo, FileIdInfo, GetFileInformationByHandleEx, GetVolumeInformationByHandleW};
    let h = HANDLE(f.as_raw_handle());
    let (mut basic, mut id) = (FILE_BASIC_INFO::default(), FILE_ID_INFO::default());
    // SAFETY: the buffers are structures of the stated sizes; the handle lives as long as `f`.
    let (basic_ok, id_ok, fs) = unsafe {
        let b = GetFileInformationByHandleEx(h, FileBasicInfo, &mut basic as *mut _ as *mut _, std::mem::size_of::<FILE_BASIC_INFO>() as u32).is_ok();
        let i = GetFileInformationByHandleEx(h, FileIdInfo, &mut id as *mut _ as *mut _, std::mem::size_of::<FILE_ID_INFO>() as u32).is_ok();
        let mut name = [0u16; 32];
        let got = GetVolumeInformationByHandleW(h, None, None, None, None, Some(&mut name)).is_ok();
        (b, i, got.then(|| String::from_utf16_lossy(&name[..name.iter().position(|&c| c == 0).unwrap_or(0)])))
    };
    if !basic_ok {
        return None;
    }
    let size = f.metadata().ok()?.len();
    let ident = Ident { volume: if id_ok { id.VolumeSerialNumber } else { 0 }, id: if id_ok { id.FileId.Identifier } else { [0; 16] }, size, write: basic.LastWriteTime, change: basic.ChangeTime };
    Some((ident, id_ok && basic.ChangeTime != 0 && fs.is_some_and(|n| n == "NTFS" || n == "ReFS")))
}

/// Results by file identity plus the files that crashed or hung a worker. Process memory only.
#[derive(Default)]
pub struct Cache {
    map: Mutex<HashMap<Ident, Signer>>,
    deny: Mutex<HashMap<Ident, SigWhy>>,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl Cache {
    pub fn global() -> Arc<Cache> {
        static G: LazyLock<Arc<Cache>> = LazyLock::new(|| Arc::new(Cache::default()));
        G.clone()
    }
    /// (hits, misses) since this cache was made.
    pub fn stats(&self) -> (u64, u64) {
        (self.hits.load(Ordering::Relaxed), self.misses.load(Ordering::Relaxed))
    }
    // The mutexes are held for a lookup or an insert only, never while a worker runs.
    fn get(&self, k: &Ident) -> Option<Signer> {
        let r = self.map.lock().unwrap_or_else(PoisonError::into_inner).get(k).cloned();
        (if r.is_some() { &self.hits } else { &self.misses }).fetch_add(1, Ordering::Relaxed);
        r
    }
    fn put(&self, k: Ident, s: &Signer) {
        let mut m = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if m.len() >= CACHE_MAX {
            m.clear();
        }
        m.insert(k, s.clone());
    }
    fn denied(&self, k: &Ident) -> Option<SigWhy> {
        self.deny.lock().unwrap_or_else(PoisonError::into_inner).get(k).copied()
    }
    fn deny(&self, k: Ident, why: SigWhy) {
        self.deny.lock().unwrap_or_else(PoisonError::into_inner).insert(k, why);
    }
}

// ---------- the parent: paths and opening ----------

/// An open file that passed every rule, rewound.
struct Opened {
    file: File,
    ident: Ident,
    cacheable: bool,
    size: u64,
}

fn why_of(e: &std::io::Error) -> SigWhy {
    use crate::model::HashSkip as S;
    match who::skip_of(e).0 {
        S::InUse => SigWhy::InUse,
        S::Denied => SigWhy::Denied,
        S::Antivirus => SigWhy::Antivirus,
        S::Missing | S::Folder => SigWhy::Missing,
        S::Link | S::Changed => SigWhy::Link,
        S::Cloud => SigWhy::Cloud,
        S::NoDisk => SigWhy::NoDisk,
        S::TooBig => SigWhy::TooBig,
        S::Error => SigWhy::Failed,
    }
}

/// A path inside `Program Files\WindowsApps` or `Microsoft\WindowsApps` (packages and app execution aliases): the user may not even list the first, and an
/// exe inside a package may carry no signature of its own, so a `none` would be false.
fn packaged(p: &Path) -> bool {
    let comps: Vec<String> = norm(p).split('\\').map(str::to_lowercase).collect();
    comps.windows(2).any(|w| w[1] == "windowsapps" && (w[0] == "program files" || w[0] == "microsoft"))
}

/// The file at `path` opened as the worker could open it (under impersonation of its token), checked: it is where the walk found it (no link was put in the
/// way), a plain local file below 4 GiB, a PE (`MZ`), rewound.
fn open_for_check(path: &Path, imp: &OwnedToken, max_bytes: u64) -> Result<Opened, Signer> {
    let guard = Impersonating::start(imp).map_err(|_| unchecked(SigWhy::Failed))?;
    // shortcut: a folder swapped for a junction after the walk is followed by Windows when the file is opened (caught after the fact by the final-path
    // check below); only a program already running as this user can win that race.
    let f = OpenOptions::new().read(true).share_mode(1 | 4 /* READ | DELETE */).custom_flags(0x0800_0000 | 0x0010_0000 /* SEQUENTIAL_SCAN | OPEN_NO_RECALL */).open(who::look(&who::verbatim(path)));
    drop(guard);
    let mut f = f.map_err(|e| unchecked(why_of(&e)))?;
    match final_path(&f) {
        Ok(fp) if norm(&fp) == norm(path) => {}
        Ok(_) => return Err(unchecked(SigWhy::Link)),
        Err(e) => return Err(unchecked(why_of(&e))),
    }
    let m = f.metadata().map_err(|e| unchecked(why_of(&e)))?;
    let attrs = m.file_attributes();
    if attrs & 0x10 != 0 {
        return Err(unchecked(SigWhy::Missing));
    }
    if attrs & (0x0004_0000 | 0x0040_0000 | 0x1000) != 0 {
        return Err(unchecked(SigWhy::Cloud));
    }
    if m.len() > max_bytes {
        return Err(unchecked(SigWhy::TooBig));
    }
    let mut mz = [0u8; 2];
    if f.read_exact(&mut mz).is_err() || &mz != b"MZ" {
        return Err(unchecked(SigWhy::NotPe));
    }
    f.seek(SeekFrom::Start(0)).map_err(|e| unchecked(why_of(&e)))?;
    let (ident, cacheable) = ident_of(&f).ok_or_else(|| unchecked(SigWhy::Failed))?;
    Ok(Opened { size: m.len(), file: f, ident, cacheable })
}

/// The walk of a path (docs/who-references.md: never through a link, a cloud placeholder or a network drive) and then `open_for_check`.
fn prepare(path: &Path, imp: &OwnedToken, max_bytes: u64) -> Result<Opened, Signer> {
    use crate::model::WhoNote as N;
    if path.as_os_str().len() > MAX_PATH_CHARS {
        return Err(unchecked(SigWhy::Failed));
    }
    let typed = path.to_string_lossy();
    // registry text: no network, device, NT, relative or wildcard path is ever looked at
    let (clean, _) = who::clean_input(&typed).map_err(|_| unchecked(SigWhy::NoDisk))?;
    if packaged(&clean) {
        return Err(unchecked(SigWhy::Packaged));
    }
    let s = who::resolve(&clean, false, &who::dos_device).map_err(|_| unchecked(SigWhy::NoDisk))?;
    let has = |n: N| s.notes.contains(&n);
    if !s.local || has(N::NoDisk) {
        return Err(unchecked(SigWhy::NoDisk));
    }
    if has(N::IsLink) || has(N::ThroughLink) {
        return Err(unchecked(SigWhy::Link));
    }
    if has(N::Cloud) {
        return Err(unchecked(SigWhy::Cloud));
    }
    if has(N::Denied) {
        return Err(unchecked(SigWhy::Denied));
    }
    if !s.exists || s.folder {
        return Err(unchecked(SigWhy::Missing));
    }
    open_for_check(&s.long, imp, max_bytes)
}

// ---------- the parent: the checker ----------

struct Session {
    worker: Worker,
    canary_ok: bool,
}

struct Tokens {
    primary: OwnedToken,
    imp: OwnedToken,
}

/// Verifies files through one worker at a time, restarting it as needed. One checker serves one call (or one thread); it is not shared.
pub struct Checker {
    cmd: WorkerCmd,
    limits: Limits,
    canary: PathBuf,
    cache: Arc<Cache>,
    tokens: Option<Tokens>,
    session: Option<Session>,
    n: u32,
    pids: Vec<u32>,
    test: Vec<(String, String)>,
    last_error: Option<String>,
    life: Life,
}

fn now_ms() -> u64 {
    crate::now_ms()
}

impl Checker {
    pub fn new(cmd: WorkerCmd) -> Checker {
        Checker::with(cmd, Limits::default(), Cache::global())
    }

    pub fn with(cmd: WorkerCmd, limits: Limits, cache: Arc<Cache>) -> Checker {
        let sys = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let (life, last_error) = if !cmd.container {
            (Life::Low, None)
        } else if user_disallowed_ctl_present() {
            (Life::Low, Some("the user has a Disallowed trust list (CTL) that only the Low worker reads".to_string()))
        } else {
            (Life::First, None)
        };
        Checker { cmd, limits, canary: Path::new(&sys).join(r"System32\cmd.exe"), cache, tokens: None, session: None, n: 0, pids: vec![], test: vec![], last_error, life }
    }

    /// A file that must come back `valid` from the catalog before any "no signature" is believed (tests change it).
    pub fn set_canary(&mut self, p: PathBuf) {
        self.canary = p;
    }

    /// Why the last worker could not be had or was ended (English, for logs and tests).
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Tests: the container name of every later worker start (an over-long name cannot be derived, so the start fails).
    #[doc(hidden)]
    pub fn set_container_name_override(&mut self, name: Option<String>) {
        self.cmd.container_name_override = name;
    }

    /// Process ids of every worker this checker started (tests look at them after the checker is gone).
    pub fn pids(&self) -> &[u32] {
        &self.pids
    }

    /// Tests: a request for a file whose name contains `name` carries the test action `hang` or `crash` (the worker obeys only in a debug build with
    /// `UNIINSTALLER_SIG_TEST` set).
    #[doc(hidden)]
    pub fn test_hook(&mut self, name: &str, action: &str) {
        self.test.push((name.to_lowercase(), action.to_string()));
    }

    /// The worker's tokens, made on first use. False: Windows refused (every answer is then `failed`).
    fn have_tokens(&mut self) -> bool {
        if self.tokens.is_none() {
            let Ok(primary) = elevation::worker_token() else { return false };
            let Ok(imp) = elevation::impersonation_copy(&primary) else { return false };
            self.tokens = Some(Tokens { primary, imp });
        }
        true
    }

    /// The signatures of `paths`, in order: one worker, one file after another. A cache hit costs the open only. `fresh` skips the lookup (the result is
    /// still stored).
    pub fn check(&mut self, paths: &[PathBuf], fresh: bool) -> Vec<Signer> {
        let mut alloc = Allowance::new(&self.limits);
        let mut broken = false;
        paths
            .iter()
            .enumerate()
            .map(|(i, p)| {
                if i >= MAX_PATHS {
                    return unchecked(SigWhy::Failed);
                }
                let Some(t) = self.have_tokens().then_some(()).and(self.tokens.as_ref()) else { return unchecked(SigWhy::Failed) };
                let opened = match prepare(p, &t.imp, self.limits.max_bytes) {
                    Ok(o) => o,
                    Err(s) => return s,
                };
                self.verify(&opened, p, fresh, &mut alloc, &mut broken)
            })
            .collect()
    }

    /// Who references: the file `hashed` was just read for its hash from `walked`. The path is opened again as the worker could open it and the two must be
    /// the same file (a difference is `changed`: the hash and the signature must describe one file). Always fresh.
    pub fn check_after_hash(&mut self, hashed: &File, walked: &Path) -> Signer {
        let Some((want, _)) = ident_of(hashed) else { return unchecked(SigWhy::Failed) };
        let Some(t) = self.have_tokens().then_some(()).and(self.tokens.as_ref()) else { return unchecked(SigWhy::Failed) };
        let opened = match open_for_check(walked, &t.imp, self.limits.max_bytes) {
            Ok(o) => o,
            Err(s) => return s,
        };
        if opened.ident != want {
            return unchecked(SigWhy::Changed);
        }
        let mut alloc = Allowance::new(&self.limits);
        self.verify(&opened, walked, true, &mut alloc, &mut false)
    }

    fn verify(&mut self, o: &Opened, path: &Path, fresh: bool, alloc: &mut Allowance, broken: &mut bool) -> Signer {
        if o.cacheable && !fresh && let Some(hit) = self.cache.get(&o.ident) {
            return hit;
        }
        if let Some(why) = self.cache.denied(&o.ident) {
            return unchecked(why);
        }
        let budget = self.limits.file(o.size);
        alloc.add(budget);
        let wait = budget.min(alloc.left());
        if wait.is_zero() {
            return unchecked(SigWhy::Timeout);
        }
        if *broken {
            return unchecked(SigWhy::Failed);
        }
        if !self.session.as_ref().is_some_and(|s| s.worker.alive()) && !self.start_session(alloc) {
            *broken = true;
            return unchecked(SigWhy::Failed);
        }
        let test = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).and_then(|n| self.test.iter().find(|(k, _)| n.contains(k.as_str())).map(|(_, a)| a.clone()));
        let canary_ok = self.session.as_ref().is_some_and(|s| s.canary_ok);
        let reply = self.ask(&o.file, test, wait);
        let mut s = match reply {
            Ok(s) => s,
            Err(fail) => {
                self.last_error = Some(format!("{fail:?}"));
                // the worker is ended and the file is remembered: it must not eat the budget twice
                self.end_session();
                let why = if matches!(fail, Fail::Timeout) { SigWhy::Timeout } else { SigWhy::Failed };
                self.cache.deny(o.ident, why);
                return unchecked(why);
            }
        };
        s.isolated = Some(self.life == Life::Container);
        if s.state == SigState::None && !canary_ok {
            // a broken catalog service must not turn into "no signature"
            s = unchecked(SigWhy::CatalogUnavailable);
        }
        let cache_it = matches!(s.state, SigState::Valid | SigState::Bad | SigState::Untrusted) || s.state == SigState::None && canary_ok;
        if o.cacheable && cache_it {
            self.cache.put(o.ident, &s);
        }
        s
    }

    /// One request on the running worker. A reply that does not validate is a failure, like a crash.
    fn ask(&mut self, f: &File, test: Option<String>, wait: Duration) -> Result<Signer, Fail> {
        let Some(sess) = self.session.as_mut() else { return Err(Fail::Dead("no worker".into())) };
        self.n += 1;
        let n = self.n;
        let h = sess.worker.give(HANDLE(f.as_raw_handle())).map_err(Fail::Dead)?;
        let req = serde_json::to_string(&Request { n, h: Some(h), test }).map_err(|e| Fail::Dead(e.to_string()))?;
        let line = sess.worker.call(&req, wait)?;
        let (mut s, chain) = validate(&line, n, now_ms()).ok_or_else(|| Fail::Dead("the worker's reply is inconsistent".into()))?;
        apply_user_disallowed(&mut s, &chain, &user_distrusts);
        Ok(s)
    }

    fn end_session(&mut self) {
        if let Some(mut s) = self.session.take() {
            s.worker.kill();
        }
    }

    /// Starts a worker and runs the canary through it. False: no worker could be had. The first start of a checker may fall back from the container to the Low
    /// worker; after a container worker has passed, a failed start never changes the mode (`fallback_allowed`).
    // shortcut: a first start that fails (no container, an ACE the container needs, a canary that is not valid in it) makes this checker use the Low worker, and the
    // answers say `isolated: false`; the cause is in `last_error`; upgrade: none, the page says "Изоляция недоступна".
    fn start_session(&mut self, alloc: &mut Allowance) -> bool {
        self.end_session();
        if alloc.left().is_zero() {
            return false;
        }
        loop {
            let container = self.life != Life::Low;
            match self.try_session(container, alloc) {
                Ok(()) => {
                    if container {
                        self.life = Life::Container;
                    }
                    return true;
                }
                Err(attack) if fallback_allowed(self.life, attack) => self.life = Life::Low,
                Err(_) => return false,
            }
        }
    }

    /// One start in the given mode. `Err(attack)`: it failed, and `attack` says the pipe was taken by another process.
    fn try_session(&mut self, container: bool, alloc: &mut Allowance) -> Result<(), bool> {
        let mut cmd = self.cmd.clone();
        cmd.container = container;
        let hello = self.limits.hello.min(alloc.left());
        let Some(t) = self.have_tokens().then_some(()).and(self.tokens.as_ref()) else { return Err(false) };
        let worker = match Worker::start(&cmd, &t.primary, hello) {
            Ok(w) => w,
            Err(e) => {
                self.last_error = Some(e.msg);
                return Err(e.attack);
            }
        };
        self.pids.push(worker.pid);
        let mode = if container { Mode::Container { caps: 0 } } else { Mode::Low };
        if let Err(e) = hello_ok(&worker.hello, cmd.mitigations, mode) {
            self.last_error = Some(e);
            return Err(false); // the worker drops here and ends
        }
        self.session = Some(Session { worker, canary_ok: false });
        let ok = self.canary_passes();
        if let Some(s) = self.session.as_mut() {
            s.canary_ok = ok;
        }
        if container && self.life == Life::First && !ok {
            self.last_error = Some("the canary (cmd.exe) was not valid, catalog, Microsoft in the container".into());
            self.end_session();
            return Err(false);
        }
        Ok(())
    }

    /// `cmd.exe` (catalog-only on every measured build) must be `valid`, `catalog`, `microsoft`.
    fn canary_passes(&mut self) -> bool {
        let Some(t) = self.have_tokens().then_some(()).and(self.tokens.as_ref()) else { return false };
        let Ok(o) = open_for_check(&self.canary, &t.imp, u64::MAX) else { return false };
        let wait = self.limits.file(o.size);
        matches!(self.ask(&o.file, None, wait), Ok(s) if s.state == SigState::Valid && s.kind == Some(SigKind::Catalog) && s.microsoft)
    }
}

/// The signatures of `paths` through a fresh worker (see `Checker::check`).
pub fn check(cmd: &WorkerCmd, paths: &[PathBuf], fresh: bool) -> Vec<Signer> {
    Checker::new(cmd.clone()).check(paths, fresh)
}

/// Who references: see `Checker::check_after_hash`.
pub fn check_after_hash(cmd: &WorkerCmd, hashed: &File, walked: &Path) -> Signer {
    Checker::new(cmd.clone()).check_after_hash(hashed, walked)
}

/// A bare worker for the lab and the tests (`doc(hidden)`; never used by the product): started like a checker's worker and checked against its mode, then driven
/// by raw probe lines (`worker_main_with`). It holds no file and verifies nothing.
#[doc(hidden)]
pub struct RawSession {
    worker: Worker,
    decoys: Vec<proc::Decoy>,
}

impl RawSession {
    pub fn start(cmd: &WorkerCmd) -> Result<RawSession, String> {
        let token = elevation::worker_token().map_err(|e| e.0)?;
        let worker = Worker::start(cmd, &token, Duration::from_secs(10)).map_err(|e| e.msg)?;
        hello_ok(&worker.hello, cmd.mitigations, if cmd.container { Mode::Container { caps: 0 } } else { Mode::Low })?;
        Ok(RawSession { worker, decoys: vec![] })
    }
    pub fn pid(&self) -> u32 {
        self.worker.pid
    }
    /// The worker's pipe name (`uni-sig-<hex>`), for a probe that tries to open another worker's pipe.
    pub fn pipe_name(&self) -> &str {
        &self.worker.pipe_name
    }
    pub fn container_name(&self) -> Option<&str> {
        self.worker.container.as_ref().map(|c| c.name.as_str())
    }
    pub fn container_sid(&self) -> Option<&str> {
        self.worker.container.as_ref().map(|c| c.text.as_str())
    }
    /// A pipe nobody is connected to, named like a worker's: with an ACE for this worker's container (the positive control) or without (the probe).
    pub fn decoy_pipe(&mut self, ace_for_me: bool) -> Result<String, String> {
        let d = proc::Decoy::new(self.worker.container.as_ref().filter(|_| ace_for_me).map(|c| c.text.as_str()))?;
        let name = d.name.clone();
        self.decoys.push(d);
        Ok(name)
    }
    /// The hello as the worker said it, as JSON.
    pub fn hello(&self) -> serde_json::Value {
        serde_json::to_value(&self.worker.hello).unwrap_or_default()
    }
    /// One probe action and the worker's answer text (`worker_main_with`'s closure).
    pub fn probe(&mut self, action: &str, wait: Duration) -> Result<String, String> {
        let req = serde_json::to_string(&Request { n: 0, h: None, test: Some(format!("probe:{action}")) }).map_err(|e| e.to_string())?;
        let line = self.worker.call(&req, wait).map_err(|f| format!("{f:?}"))?;
        let v: serde_json::Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        v["probe"].as_str().map(str::to_string).ok_or_else(|| format!("no probe answer: {line}"))
    }
}

// ---------- the worker ----------

fn wire(n: u32, s: &Signer, chain: Vec<String>) -> String {
    let w = Wire { n, state: s.state, kind: s.kind, name: s.name.clone(), microsoft: s.microsoft, signed_ms: s.signed_ms, why: s.why, code: s.code.unwrap_or(0), chain };
    serde_json::to_string(&w).unwrap_or_default()
}

/// The worker's whole life: connect to the parent's pipe, say hello, then one reply line per request line until the pipe ends. Exit codes: 0 normal,
/// 3 this process is not Low or is elevated, 4 no pipe, 5 a protocol error.
pub fn worker_main(pipe: &str) -> i32 {
    worker_main_with(pipe, None)
}

/// A lab or test worker's extra actions: a request whose `test` is `probe:<action>` is answered by `probe(<action>)` with one line `{"probe":"<text>"}`.
/// The product's own entries pass `None`.
pub type Probe<'a> = &'a dyn Fn(&str) -> String;

/// `worker_main` with the probe actions of the lab and of the tests (`None` in the product).
pub fn worker_main_with(pipe: &str, probe: Option<Probe>) -> i32 {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode};
    if elevation::integrity().ok() != Some(LOW_RID) || elevation::is_elevated() {
        return 3;
    }
    if pipe.is_empty() || !pipe.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return 4;
    }
    // SAFETY: plain flags.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX) };
    let Ok(file) = OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\{pipe}")) else { return 4 };
    let restricted = {
        use windows::Win32::Security::IsTokenRestricted;
        use windows::Win32::Security::TOKEN_QUERY;
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut t = HANDLE::default();
        // SAFETY: the token handle is opened, used and closed here.
        unsafe {
            let ok = OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_ok();
            let r = ok && IsTokenRestricted(t).is_ok();
            if ok {
                let _ = CloseHandle(t);
            }
            r
        }
    };
    let [signed, dynamic_code, extension, child] = verify::policies();
    let (app_container, caps) = elevation::own_app_container();
    let profile = std::env::var_os("USERPROFILE").is_some_and(|p| std::fs::read_dir(p).is_ok());
    let hello = HelloMsg { hello: 1, rid: LOW_RID, elevated: false, restricted, policies: Policies { signed, dynamic_code, extension, child }, app_container, caps, profile };
    let mut out = &file;
    if writeln!(out, "{}", serde_json::to_string(&hello).unwrap_or_default()).is_err() {
        return 5;
    }
    let test_ok = cfg!(debug_assertions) && std::env::var_os("UNIINSTALLER_SIG_TEST").is_some();
    let mut input = std::io::BufReader::new(&file);
    loop {
        let mut line = String::new();
        match input.by_ref().take(MAX_LINE as u64 + 1).read_line(&mut line) {
            Ok(0) => return 0,
            Ok(_) if line.len() > MAX_LINE => return 5,
            Ok(_) => {}
            Err(_) => return 0,
        }
        let Ok(req) = serde_json::from_str::<Request>(line.trim_end()) else { return 5 };
        if let (Some(f), Some(action)) = (probe, req.test.as_deref().and_then(|t| t.strip_prefix("probe:"))) {
            if writeln!(out, "{}", serde_json::json!({ "probe": f(action) })).is_err() {
                return 0;
            }
            continue;
        }
        if test_ok && let Some(t) = &req.test {
            match t.as_str() {
                "hang" => loop {
                    std::thread::sleep(Duration::from_secs(3600));
                },
                "crash" => std::process::abort(),
                _ => {}
            }
        }
        let (answer, chain) = match req.h {
            Some(h) => {
                let handle = HANDLE(h as usize as *mut std::ffi::c_void);
                let s = verify::verify_handle(handle);
                let chain = verify::take_chain();
                // SAFETY: the duplicate was given to this process for this request only; closed once.
                let _ = unsafe { CloseHandle(handle) };
                (s, chain)
            }
            None => (unchecked(SigWhy::Failed), vec![]),
        };
        if writeln!(out, "{}", wire(req.n, &answer, chain)).is_err() {
            return 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire_of(f: impl FnOnce(&mut Wire)) -> String {
        let mut w = Wire { n: 7, state: SigState::Valid, kind: Some(SigKind::Catalog), name: "Microsoft Windows".into(), microsoft: true, signed_ms: Some(1_700_000_000_000), why: None, code: 0, chain: vec![] };
        f(&mut w);
        serde_json::to_string(&w).unwrap()
    }

    #[test]
    fn the_reply_validator_refuses_what_is_inconsistent() {
        let now = 1_800_000_000_000u64;
        let ok = |l: &str| validate(l, 7, now).map(|x| x.0);
        assert!(ok(&wire_of(|_| {})).is_some());
        assert!(validate(&wire_of(|_| {}), 8, now).is_none(), "another n");
        assert!(ok(&wire_of(|_| {}).replace("}", ",\"extra\":1}")).is_none(), "an unknown field");
        assert!(ok(&format!("{} {}", wire_of(|_| {}), " ".repeat(MAX_LINE))).is_none(), "a long line");
        assert!(ok(&wire_of(|_| {}).replace("\"valid\"", "\"great\"")).is_none(), "an unknown state");
        assert!(ok(&wire_of(|w| w.state = SigState::None)).is_none(), "microsoft without valid, kind and name on none");
        assert!(ok(&wire_of(|w| w.name.clear())).is_none(), "valid without a name");
        assert!(ok(&wire_of(|w| w.kind = None)).is_none(), "valid without a kind");
        let none = |w: &mut Wire| {
            (w.state, w.microsoft, w.signed_ms) = (SigState::None, false, None);
            w.name.clear();
        };
        assert!(ok(&wire_of(|w| {
            none(w);
            w.kind = None;
        }))
        .is_some(), "a clean none");
        assert!(ok(&wire_of(none)).is_none(), "kind on none");
        assert!(ok(&wire_of(|w| (w.state, w.why, w.microsoft) = (SigState::Bad, Some(SigWhy::Root), false))).is_none(), "a why of another state");
        assert!(ok(&wire_of(|w| (w.state, w.why, w.microsoft, w.code) = (SigState::Bad, Some(SigWhy::Digest), false, 0x80096010))).is_some());
        assert!(ok(&wire_of(|w| w.signed_ms = Some(5))).is_none(), "a time before 1990");
        assert!(ok(&wire_of(|w| w.signed_ms = Some(now + 2 * 86_400_000))).is_none(), "a time after tomorrow");
        let s = ok(&wire_of(|w| w.name = format!("A\u{7}B{}", "x".repeat(300)))).unwrap();
        assert!(s.name.len() <= MAX_NAME && !s.name.contains('\u{7}') && s.name.starts_with("AB"), "control characters dropped, 256 characters at most");
    }

    #[test]
    fn timeouts_scale_with_size_and_the_allowance_adds_each_budget() {
        let l = Limits::default();
        assert_eq!(l.file(0), Duration::from_secs(5));
        assert_eq!(l.file(64 << 20), Duration::from_secs(6));
        assert_eq!(l.file(4 << 30), Duration::from_secs(69));
        let mut a = Allowance::new(&l);
        let first = a.left();
        assert!(first <= Duration::from_secs(30) && first > Duration::from_secs(29));
        a.add(Duration::from_secs(5));
        assert!(a.left() > Duration::from_secs(34), "a file's own budget extends the call");
        for _ in 0..100 {
            a.add(Duration::from_secs(69));
        }
        assert!(a.left() <= Duration::from_secs(300), "capped at five minutes");
    }

    #[test]
    fn hello_must_be_low_unelevated_restricted_and_mitigated() {
        let good = HelloMsg { hello: 1, rid: LOW_RID, elevated: false, restricted: false, policies: Policies { signed: true, dynamic_code: true, extension: true, child: true }, ..Default::default() };
        let hello_ok = |h: &HelloMsg, m: u64| super::hello_ok(h, m, Mode::Low);
        assert!(hello_ok(&good, MITIGATIONS).is_ok());
        assert!(hello_ok(&HelloMsg { rid: 8192, ..good.clone() }, MITIGATIONS).is_err());
        assert!(hello_ok(&HelloMsg { elevated: true, ..good.clone() }, MITIGATIONS).is_err());
        assert!(hello_ok(&HelloMsg { restricted: true, ..good.clone() }, MITIGATIONS).is_err(), "a restricted worker is not what was asked for");
        assert!(hello_ok(&HelloMsg { policies: Policies { child: false, ..good.policies }, ..good.clone() }, MITIGATIONS).is_err());
        assert!(hello_ok(&HelloMsg { policies: Policies { signed: false, ..good.policies }, ..good.clone() }, MITIGATIONS).is_err());
        assert!(hello_ok(&HelloMsg { policies: Policies { signed: false, ..good.policies }, ..good.clone() }, MITIGATIONS & !MIT_BLOCK_NON_MICROSOFT).is_ok(), "a policy not asked for need not be on");
        assert!(hello_ok(&HelloMsg { app_container: true, ..good.clone() }, MITIGATIONS).is_err(), "a container that was not asked for");
        let c = HelloMsg { app_container: true, caps: 0, profile: false, ..good };
        let in_container = |h: &HelloMsg| super::hello_ok(h, MITIGATIONS, Mode::Container { caps: 0 });
        assert!(in_container(&c).is_ok());
        assert!(in_container(&HelloMsg { app_container: false, ..c.clone() }).is_err(), "Low is not a container");
        assert!(in_container(&HelloMsg { caps: 1, ..c.clone() }).is_err(), "a capability that was not asked for");
        assert!(in_container(&HelloMsg { profile: true, ..c.clone() }).is_err(), "a container that can list the profile");
        assert!(in_container(&HelloMsg { rid: 8192, ..c.clone() }).is_err(), "a container above Low");
        assert!(super::hello_ok(&c, MITIGATIONS, Mode::Container { caps: 1 }).is_err(), "one capability asked for, none held");
    }

    #[test]
    fn a_pid_mismatch_never_falls_back_and_only_a_first_start_may() {
        assert!(fallback_allowed(Life::First, false), "the first start of a checker may fall back");
        assert!(!fallback_allowed(Life::First, true), "a pipe taken by another process never does");
        assert!(!fallback_allowed(Life::Container, false), "after a container worker passed, a failed start fails closed");
        assert!(!fallback_allowed(Life::Container, true));
        assert!(!fallback_allowed(Life::Low, false), "there is nothing weaker than Low");
    }

    #[test]
    fn user_disallowed_overrides_valid_and_untrusted_but_never_raises() {
        let leaf = "A".repeat(40);
        let inter = "B".repeat(40);
        let root = "C".repeat(40);
        let chain = vec![leaf.clone(), inter.clone(), root];
        let valid = || Signer { name: "Lab".into(), microsoft: true, state: SigState::Valid, kind: Some(SigKind::Embedded), signed_ms: Some(1), why: None, code: None, isolated: None };
        let mut s = valid();
        apply_user_disallowed(&mut s, &chain, &|t| t == leaf);
        assert_eq!((s.state, s.why, s.microsoft, s.code), (SigState::Untrusted, Some(SigWhy::Distrusted), false, Some(0x800B_0111)), "the leaf distrusted by the user");
        assert_eq!(s.name, "Lab", "the name stays for display");
        let mut s = valid();
        apply_user_disallowed(&mut s, &chain, &|t| t == inter);
        assert_eq!(s.why, Some(SigWhy::Distrusted), "an intermediate distrusted by the user");
        let mut s = valid();
        apply_user_disallowed(&mut s, &chain, &|_| false);
        assert_eq!(s.state, SigState::Valid, "nothing distrusted: untouched");
        let mut s = Signer { state: SigState::Untrusted, why: Some(SigWhy::Chain), microsoft: false, ..valid() };
        apply_user_disallowed(&mut s, &chain, &|t| t == leaf);
        assert_eq!(s.why, Some(SigWhy::Distrusted), "an untrusted chain with a distrusted certificate says why");
        for state in [SigState::None, SigState::Bad, SigState::Unchecked] {
            let mut s = Signer { state, why: None, ..valid() };
            apply_user_disallowed(&mut s, &chain, &|_| true);
            assert_eq!(s.state, state, "only valid and untrusted answers are lowered");
        }
    }

    #[test]
    fn the_wire_chain_is_forty_uppercase_hex_characters_and_at_most_ten() {
        let now = 1_800_000_000_000u64;
        let with = |chain: Vec<String>| validate(&wire_of(|w| w.chain = chain), 7, now);
        let t = "0123456789ABCDEF0123456789ABCDEF01234567".to_string();
        assert!(with(vec![t.clone(); 10]).is_some_and(|x| x.1.len() == 10));
        assert!(with(vec![t.clone(); 11]).is_none(), "more than ten");
        assert!(with(vec![t.to_lowercase()]).is_none(), "lowercase");
        assert!(with(vec![t[..39].to_string()]).is_none(), "39 characters");
        assert!(with(vec![format!("{}G", &t[..39])]).is_none(), "not hex");
        assert!(with(vec![]).is_some(), "no chain is fine");
    }

    #[test]
    fn packaged_paths() {
        assert!(packaged(Path::new(r"C:\Program Files\WindowsApps\X_1.0\x.exe")));
        assert!(packaged(Path::new(r"c:\users\a\appdata\local\microsoft\windowsapps\winget.exe")));
        assert!(!packaged(Path::new(r"C:\Program Files\App\WindowsApps.exe")));
        assert!(!packaged(Path::new(r"C:\Tools\WindowsApps\x.exe")));
    }

    #[test]
    fn the_cache_key_refuses_a_zero_change_time_and_counts() {
        let c = Cache::default();
        let k = Ident { volume: 1, id: [2; 16], size: 3, write: 4, change: 5 };
        assert!(c.get(&k).is_none());
        c.put(k, &unchecked(SigWhy::Failed));
        assert!(c.get(&k).is_some());
        assert!(c.get(&Ident { change: 6, ..k }).is_none(), "a change time that moved misses");
        assert_eq!(c.stats(), (1, 2));
        c.deny(k, SigWhy::Timeout);
        assert_eq!(c.denied(&k), Some(SigWhy::Timeout));
        // the Windows folder is on NTFS or ReFS on every supported machine
        let cmd = Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join(r"System32\cmd.exe");
        let (_, cacheable) = ident_of(&std::fs::File::open(cmd).unwrap()).unwrap();
        assert!(cacheable, "NTFS and ReFS volumes are cacheable");
    }
}
