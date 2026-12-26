//! The startup manager (roadmap 3c, docs/startup.md): what Windows starts by itself (Run values, Startup folders, packaged startup tasks, scheduled tasks
//! with a logon or boot trigger, automatic services), switching entries on and off with a journal, and deleting broken ones.
//!
//! Reading is plain and never writes. Every write is a journalled switch (`set`) or an operation (`ops::begin_startup`); the destructive calls branch on
//! `env.sandbox` and the real branches refuse in a debug build (`sysobj::real_guard`), as in `sysobj.rs`.
//
// The known limits of the module (the list is in docs/shortcuts-system.md, "Startup manager"; the ones tied to one line sit at that line):
// shortcut: Explorer-loaded items, Winlogon, AppInit, IFEO, Active Setup, tasks with other triggers, WMI consumers and drivers are not listed; upgrade: the `who` places as report-only rows.
// shortcut: RunOnce, policy Run and reparse-point Startup files are report only; upgrade: when a measured shape shows a safe switch.
// shortcut: package startup tasks are report only until the owner's Task Manager measurement (docs/startup.md, "Gates"); upgrade: toggle `State` 2 and 1 after it.
// shortcut: the last start time is read for tasks only; upgrade: Prefetch through the helper or the Diagnostics-Performance log.
// shortcut: a service goes to manual only (start 2 to 3), and trigger-start services still start on their triggers; upgrade: stop or disable with a confirmation.
// shortcut: a service is enabled again only from our newest `Done` journal record with the same `ImagePath`; services set to manual elsewhere are not listed.
// shortcut: the helper enables a task only for the user's own principal or one it disabled; upgrade: other principals after a measurement.
// shortcut: security products are recognised through Security Center only, so an unlisted agent (VPN, backup) can be switched to manual.
// shortcut: orphan approved values of deleted entries stay (Windows leaves them too, 2 measured); upgrade: delete them with the entry.
// shortcut: journal records are never purged; upgrade: a size cap past 1 MB per store.
// shortcut: without rights the admin-only tasks are not listed, with rights the machine rows come from the helper; upgrade: read them unelevated where the API allows.
// shortcut: HKCU `Wow6432Node` Run and HKCU `Run32` approved are not read (absent on the measured machine); other users' Run keys, Startup folders and package states are not read.
// shortcut: a Task Manager change between our read and our write is caught only by `seen`; upgrade: a share lock does not exist for these values.
// shortcut: toggling never stops a running program or service; upgrade: offer the stop next to the switch.
// shortcut: deleting stored-password tasks and own-account services is refused in the startup flow; upgrade: with the password flow of docs/services.md.
use crate::env::{Env, RunPlace};
use crate::expand::expand_system;
use crate::model::*;
use crate::paths::{is_local_abs, is_inside, norm, same_or_inside};
use crate::references::{How, program_how};
use crate::registry;
use crate::sysobj::{self, Principal};
use crate::{Error, Result, now_ms, ops};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use winreg::enums::*;

mod history;
pub use history::{History, HistoryReason, HistoryState, check_undo_order, history, undo, undo_machine};

/// The state the page showed no longer matches the live one (a Task Manager change, another window, a restart): nothing was changed.
pub const STARTUP_CHANGED: &str = "STARTUP_CHANGED";
/// The helper does not change this entry (a user-scope Run value, the user Startup folder, a package task).
pub const STARTUP_SCOPE: &str = "STARTUP_SCOPE";
/// A startup operation lost its list of entries (an older build re-saved it).
pub const STARTUP_LOST: &str = "STARTUP_LOST";
/// The entry is shown but never changed (`report_only`, or a block); the text after the colon says why.
pub const STARTUP_REFUSED: &str = "STARTUP_REFUSED";
/// A write was answered "access denied": the page offers the administrator rights and retries through the helper.
pub const STARTUP_DENIED: &str = "STARTUP_DENIED";
pub const MAX_ID: usize = 1024;
pub const CHANGE_SCHEMA: u32 = 1;
const JOURNAL_BUSY: &str = "another Uniinstaller window is changing startup entries; try again when it finishes";
const MAX_RECORD: u64 = 64 * 1024;
const MAX_NAME: usize = 260;
const FILETIME_EPOCH_MS: u64 = 11_644_473_600_000;
const ATTR_REPARSE: u32 = 0x400;
/// `RECALL_ON_DATA_ACCESS`, `RECALL_ON_OPEN`, `OFFLINE`: a cloud placeholder or an offline file is never read or called gone.
const ATTR_CLOUD: u32 = 0x40_0000 | 0x4_0000 | 0x1000;
const ATTR_DIR: u32 = 0x10;

// ---------------------------------------------------------------------------------------------------------------------------------------------
// StartupApproved (D5)
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// A StartupApproved value as Windows writes it: a DWORD of flags and a FILETIME (12 bytes, REG_BINARY). Only the shapes measured on the owner's machine
/// are decoded; anything else is `Unknown` and never switched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approved {
    /// No value: the entry runs.
    Absent,
    /// `02` (on) or `03` (off), then a FILETIME (the time of the switch; zero when on).
    Plain { on: bool, time_ms: Option<u64> },
    /// `06` (on) or `07` (off): bit 2 is set. Shown, not switched until the owner's Task Manager measurement says what enabling writes.
    // shortcut: values with bit 2 (06 and 07) are shown but not switched; upgrade after the Task Manager measurement of docs/startup.md.
    Bit2 { on: bool, time_ms: Option<u64> },
    Unknown,
}

/// FILETIME (100 ns since 1601) to Unix ms; `None` for zero or before 1970.
pub fn filetime_to_ms(ft: u64) -> Option<u64> {
    (ft / 10_000).checked_sub(FILETIME_EPOCH_MS).filter(|m| *m > 0)
}

pub fn decode_approved(v: Option<&RegVal>) -> Approved {
    let Some(v) = v else { return Approved::Absent };
    if v.kind != 3 || v.data.len() != 12 || v.data[1..4] != [0, 0, 0] {
        return Approved::Unknown;
    }
    let time_ms = filetime_to_ms(u64::from_le_bytes(v.data[4..12].try_into().expect("8 bytes")));
    match v.data[0] {
        2 => Approved::Plain { on: true, time_ms },
        3 => Approved::Plain { on: false, time_ms },
        6 => Approved::Bit2 { on: true, time_ms },
        7 => Approved::Bit2 { on: false, time_ms },
        _ => Approved::Unknown,
    }
}

impl Approved {
    pub fn can_toggle(self) -> bool {
        matches!(self, Approved::Absent | Approved::Plain { .. })
    }
    pub fn on(self) -> OnOff {
        match self {
            Approved::Absent => OnOff::On,
            Approved::Plain { on, .. } | Approved::Bit2 { on, .. } => if on { OnOff::On } else { OnOff::Off },
            Approved::Unknown => OnOff::Unknown,
        }
    }
    pub fn time_ms(self) -> Option<u64> {
        match self {
            Approved::Plain { on: false, time_ms } | Approved::Bit2 { on: false, time_ms } => time_ms,
            _ => None,
        }
    }
}

/// The two forms Windows writes: off is `03 00 00 00` and the FILETIME of now, on is `02` and eleven zeros.
pub fn approved_bytes(on: bool, now_ms: u64) -> Vec<u8> {
    let mut b = vec![0u8; 12];
    if on {
        b[0] = 2;
    } else {
        b[0] = 3;
        b[4..12].copy_from_slice(&((now_ms + FILETIME_EPOCH_MS) * 10_000).to_le_bytes());
    }
    b
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// File state (D8)
// ---------------------------------------------------------------------------------------------------------------------------------------------

fn attrs(p: &Path) -> io::Result<u32> {
    Ok(fs::symlink_metadata(p)?.file_attributes())
}

/// The drive letter's type: `Some(true)` fixed or RAM disk, `Some(false)` removable, network, optical or missing, `None` when the path has no drive.
pub(crate) fn drive_fixed(p: &Path) -> Option<bool> {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    let s = p.to_string_lossy();
    let b = s.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return None;
    }
    let root = crate::wide(format!("{}:\\", b[0] as char));
    // SAFETY: `root` is NUL-terminated and outlives the call.
    let t = unsafe { GetDriveTypeW(windows::core::PCWSTR(root.as_ptr())) };
    Some(matches!(t, 3 | 6))
}

/// No existing ancestor of `p` is a reparse point, a mount point or a cloud placeholder: only then does "not found" mean the file is gone.
fn ancestors_plain(p: &Path) -> bool {
    p.ancestors().skip(1).all(|a| match attrs(a) {
        Ok(at) => at & (ATTR_REPARSE | ATTR_CLOUD) == 0,
        Err(_) => true,
    })
}

fn has_program_ext(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| crate::references::PROGRAM_EXT.contains(&e.to_ascii_lowercase().as_str()))
}

/// What one command line looks like now: the program it names and whether that file exists. `Gone` only for a path found confidently (D8): not a
/// first-token guess, local absolute with a program extension, on a fixed volume that exists, with no link or cloud placeholder on the way, and answered
/// "not found" (2 or 3) by the file system. A bare name resolves only to the System folder, as `command::split_command` does.
pub fn file_state(env: &Env, cmd: &str) -> (Option<PathBuf>, FileState) {
    let Some((path, how)) = program_how(cmd, &|p: &Path| crate::paths::look(p) == crate::paths::Look::File) else { return (None, FileState::Unresolved) };
    let text = path.to_string_lossy().into_owned();
    if !is_local_abs(&path) {
        if text.starts_with(r"\\") {
            return (Some(path), FileState::Unavailable);
        }
        if !text.contains(['\\', '/']) {
            let name = if path.extension().is_some() { text.clone() } else { format!("{text}.exe") };
            let p = env.folders.system_dir.join(name);
            if crate::paths::look(&p) == crate::paths::Look::File {
                return (Some(p), FileState::Present);
            }
        }
        return (Some(path), FileState::Unresolved);
    }
    let state = match fs::symlink_metadata(&path) {
        Ok(_) => FileState::Present,
        Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => {
            if how == How::FirstToken || !has_program_ext(&path) {
                FileState::Unresolved
            } else if drive_fixed(&path) != Some(true) || !ancestors_plain(&path) {
                FileState::Unavailable
            } else {
                FileState::Gone
            }
        }
        Err(_) => FileState::Unavailable,
    };
    (Some(path), state)
}

/// Several readings of one command (the 32-bit view of HKLM Run reads it natively and as WOW64): present if any is, gone only if all are.
fn combine(states: &[(Option<PathBuf>, FileState)]) -> (Option<PathBuf>, FileState) {
    let file = states.first().and_then(|s| s.0.clone());
    let any = |f: FileState| states.iter().any(|s| s.1 == f);
    let st = if any(FileState::Present) {
        FileState::Present
    } else if !states.is_empty() && states.iter().all(|s| s.1 == FileState::Gone) {
        FileState::Gone
    } else if any(FileState::Unavailable) {
        FileState::Unavailable
    } else {
        FileState::Unresolved
    };
    (file, st)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// System entries (D9) and Security Center
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// A program inside the Windows folder (the env's or the real one) or owned by TrustedInstaller. Display only: it hides a row by default.
pub fn windows_place(env: &Env, bin: &Path) -> bool {
    let canon = crate::safety::canon_if_exists(bin);
    let in_windows = |w: &Path| is_inside(bin, w) || is_inside(&canon, w);
    if in_windows(&env.folders.windows_dir) {
        return true;
    }
    if let Ok(real) = crate::safety::real_folders()
        && in_windows(&real.windows_dir)
    {
        return true;
    }
    // fail closed (like `safety::program_protected`): a program that cannot be looked at, or whose owner cannot be read, counts as the system's
    !crate::paths::absent(bin) && crate::force::owner_sid(bin).is_none_or(|s| s == crate::force::TRUSTED_INSTALLER)
}

/// The product folders Security Center lists (antivirus, firewall, antispyware), or why it could not be read. The sandbox reads a value per folder
/// under `Env.startup.security`.
pub fn security_folders(env: &Env) -> std::result::Result<Vec<PathBuf>, String> {
    match &env.startup.security {
        Some(key) => match registry::open(key, KEY_READ) {
            Ok(k) => Ok(k.enum_values().flatten().filter_map(|(_, v)| registry::raw_text(&v)).map(PathBuf::from).collect()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e.to_string()),
        },
        None => security_real().map_err(|e| e.to_string()),
    }
}

fn security_real() -> io::Result<Vec<PathBuf>> {
    use crate::shortcuts::ComGuard;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::System::Wmi::*;
    use windows::core::{BSTR, PCWSTR};
    let err = |e: windows::core::Error| io::Error::other(e.message());
    let _com = ComGuard::new();
    let mut out = Vec::new();
    // SAFETY: COM calls on interfaces created here, on this thread's apartment; the names are NUL-terminated and outlive the calls.
    unsafe {
        let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        let svc = loc.ConnectServer(&BSTR::from(r"ROOT\SecurityCenter2"), &BSTR::new(), &BSTR::new(), &BSTR::new(), WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &BSTR::new(), None::<&IWbemContext>).map_err(err)?;
        CoSetProxyBlanket(&svc, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).map_err(err)?;
        for class in ["AntiVirusProduct", "FirewallProduct", "AntiSpywareProduct"] {
            let flags = WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
            let en = svc.ExecQuery(&BSTR::from("WQL"), &BSTR::from(format!("SELECT pathToSignedProductExe FROM {class}")), flags, None::<&IWbemContext>).map_err(err)?;
            CoSetProxyBlanket(&en, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).map_err(err)?;
            loop {
                let (mut objs, mut n) = ([None::<IWbemClassObject>], 0u32);
                let hr = en.Next(5000, &mut objs, &mut n);
                if hr.is_err() {
                    return Err(err(windows::core::Error::from(hr)));
                }
                let Some(o) = objs[0].take().filter(|_| n > 0) else { break };
                let mut v = VARIANT::default();
                let name: Vec<u16> = "pathToSignedProductExe".encode_utf16().chain(Some(0)).collect();
                if o.Get(PCWSTR(name.as_ptr()), 0, &mut v, None, None).is_ok()
                    && let Ok(b) = BSTR::try_from(&v)
                {
                    let exe = PathBuf::from(expand_system(b.to_string().trim()));
                    if let Some(dir) = exe.parent().filter(|d| is_local_abs(d)) {
                        out.push(dir.to_path_buf());
                    }
                }
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The items
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// How a switch is made.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Ctl {
    /// A StartupApproved value of this name in this key.
    Approved { key: RegPath, name: String },
    Task { path: String },
    Service { name: String },
    /// A package task: reported only, no switch (S10).
    Package,
    None,
}

/// An entry with what the core needs to change or delete it. The page only ever sees `e`.
#[derive(Debug, Clone)]
pub(crate) struct Item {
    pub e: StartupEntry,
    pub ctl: Ctl,
    pub setting: Setting,
    /// The raw command; for a service the raw `ImagePath` (the enable check compares it).
    pub raw: String,
    /// Source-specific identity beyond the displayed command, never established by the client.
    extra: String,
    pub del: Option<Target>,
    pub logon_type: u32,
    pub account: Option<String>,
    pub principal: Principal,
}

fn blank(id: String, kind: StartupKind, scope: Scope, name: String, place: String, command: String) -> StartupEntry {
    StartupEntry {
        id,
        kind,
        scope,
        name,
        place,
        command,
        file: None,
        file_state: FileState::Unresolved,
        state: OnOff::Unknown,
        pkg_state: None,
        disabled_ms: None,
        last_run_ms: None,
        owner: None,
        signer: None,
        system: false,
        report_only: None,
        trigger: None,
        start: None,
        blocks: vec![],
        deletable: false,
        by_us: None,
        seen: String::new(),
        seen_delete: String::new(),
    }
}

fn digest(parts: &[&[u8]]) -> String {
    let mut b = Vec::new();
    for p in parts {
        b.extend((p.len() as u32).to_le_bytes());
        b.extend_from_slice(p);
    }
    crate::trace::sha256_hex(&b).unwrap_or_default()
}

fn setting_bytes(s: &Setting) -> Vec<u8> {
    match s {
        Setting::Approved { bytes: Some(b) } => [&[1u8][..], b].concat(),
        Setting::Approved { bytes: None } => vec![0],
        Setting::Task { enabled } => vec![2, u8::from(*enabled)],
        Setting::Service { start, delayed } => [&[3u8][..], &start.to_le_bytes(), &[u8::from(*delayed)]].concat(),
        Setting::Package { state } => [&[4u8][..], &state.to_le_bytes()].concat(),
        Setting::Unknown => vec![5],
    }
}

fn binding(it: &Item, setting: &Setting) -> String {
    let e = &it.e;
    // Exclude the last run time and the computed "by us" badge. Neither identifies the entry.
    let who = format!("{:?}", (e.kind, e.scope, &e.trigger, &e.start, it.logon_type, it.principal, &it.account, e.file_state));
    let file = e.file.as_deref().map(norm).unwrap_or_default();
    // The scheduler and SCM accept a case-insensitive key. A point read can return the id's folded spelling.
    let name = entry_name(e.kind, &e.name);
    digest(&[e.id.as_bytes(), name.as_bytes(), who.as_bytes(), file.as_bytes(), it.raw.as_bytes(), it.extra.as_bytes(), &setting_bytes(setting)])
}

fn entry_name(kind: StartupKind, name: &str) -> String {
    if matches!(kind, StartupKind::Task | StartupKind::Service) { name.to_lowercase() } else { name.to_owned() }
}

/// Deletion additionally binds whether the file could be removed.
fn seal(it: &mut Item) {
    it.e.seen = binding(it, &it.setting);
    it.e.seen_delete = digest(&[it.e.seen.as_bytes(), &[u8::from(it.e.deletable)]]);
}

fn is_self(file: &Path) -> bool {
    std::env::current_exe().is_ok_and(|exe| norm(&exe) == norm(file))
}

/// Everything the readers share for one pass.
struct Reader<'a> {
    env: &'a Env,
    scope: Option<Scope>,
    profile: Option<PathBuf>,
    out: Vec<Item>,
    unread: Vec<String>,
    /// Journal records, read once when the first row needs them. Protected helpers use their own store only.
    journal: Option<Vec<(StartupChange, bool)>>,
    security: Option<std::result::Result<Vec<PathBuf>, String>>,
}

impl<'a> Reader<'a> {
    fn new(env: &'a Env, scope: Option<Scope>) -> Reader<'a> {
        Reader { env, scope, profile: sysobj::own_profile(env), out: vec![], unread: vec![], journal: None, security: None }
    }

    fn wants(&self, s: Scope) -> bool {
        self.scope.is_none_or(|w| w == s)
    }

    fn texts(&self, raw: &str, scope: Scope) -> String {
        match scope {
            Scope::User => sysobj::task_text(raw, self.profile.as_deref()),
            Scope::Machine => expand_system(raw),
        }
        .trim()
        .to_string()
    }

    fn journal(&mut self) -> &[(StartupChange, bool)] {
        let env = self.env;
        self.journal.get_or_insert_with(|| snapshot(env, !env.protected).0)
    }

    /// The record that switched `id` off, when it is the newest of that id and finished (display only: `by_us`).
    fn off_by_us(&mut self, id: &str) -> Option<String> {
        let rec = newest(self.journal().iter().map(|(c, _)| c), id)?;
        (rec.outcome == Some(ChangeOutcome::Done) && !rec.on).then(|| rec.id.clone())
    }

    /// The `StartupApproved` flags of one key by lowercase value name. A missing key is empty; an unreadable one is noted.
    fn approved(&mut self, key: &RegPath) -> Option<HashMap<String, RegVal>> {
        let values = match registry::open(key, KEY_READ) {
            Ok(k) => k.enum_values().map(|r| r.map(|(n, v)| (n.to_lowercase(), registry::to_val(n, v)))).collect::<io::Result<_>>(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(HashMap::new()),
            Err(e) => Err(e),
        };
        match values {
            Ok(v) => Some(v),
            Err(e) => {
                self.unread.push(format!("{}: {e}", key.display()));
                None
            }
        }
    }

    fn push_approved(&mut self, mut it: Item, readable: bool) {
        if !readable && matches!(it.ctl, Ctl::Approved { .. }) {
            it.e.state = OnOff::Unknown;
            it.e.report_only = Some("flags".into());
            it.setting = Setting::Unknown;
            it.del = None;
        }
        self.push(it);
    }

    fn push(&mut self, mut it: Item) {
        it.e.by_us = if it.e.state == OnOff::Off { self.off_by_us(&it.e.id) } else { None };
        it.e.system = self.is_system(&it);
        it.e.blocks = self.toggle_blocks(&it);
        it.e.deletable = delete_blocks(self.env, &it).is_empty() && it.e.file_state == FileState::Gone && it.del.is_some();
        seal(&mut it);
        self.out.push(it);
    }

    fn is_system(&self, it: &Item) -> bool {
        match it.e.kind {
            StartupKind::Task => sysobj::is_windows_task(&it.e.place) || it.e.file.as_deref().is_some_and(|f| windows_place(self.env, f)),
            StartupKind::Package => it.e.system,
            _ => it.e.file.as_deref().is_some_and(|f| windows_place(self.env, f)),
        }
    }

    /// The reasons the entry is not switched (shown instead of a switch; recomputed under the lock before every write).
    fn toggle_blocks(&mut self, it: &Item) -> Vec<Block> {
        let mut out = Vec::new();
        let mut add = |code, d: &str| out.push(Block { code, detail: d.to_string(), path: None });
        if it.e.file.as_deref().is_some_and(is_self) && it.e.kind != StartupKind::Folder {
            add(BlockCode::ProtectedPath, "Uniinstaller itself");
        }
        match (&it.ctl, it.e.kind) {
            (Ctl::Task { .. }, _) => {
                if sysobj::is_windows_task(&it.e.place) {
                    add(BlockCode::ProtectedPath, "a Windows task (the \\Microsoft folder)");
                }
            }
            (Ctl::Service { name }, _) => {
                let bin = it.e.file.clone().unwrap_or_default();
                if let Some(why) = crate::safety::program_protected(self.env, &bin) {
                    add(BlockCode::ProtectedPath, &why);
                }
                if service_launch_protected(self.env, name) {
                    add(BlockCode::ProtectedPath, "a protected service (launch-protected)");
                }
                if self.security.is_none() {
                    self.security = Some(security_folders(self.env));
                }
                match self.security.as_ref().expect("set above") {
                    Ok(dirs) => {
                        if dirs.iter().any(|d| same_or_inside(&bin, d)) {
                            add(BlockCode::ProtectedPath, "a security product registered in Windows Security");
                        }
                    }
                    Err(e) => {
                        let m = format!("Windows Security could not be read: {e}");
                        add(BlockCode::Unverifiable, &m);
                    }
                }
            }
            _ => {}
        }
        out
    }

    // ---------- Run, RunOnce, policy ----------

    fn run_items(&mut self) {
        let env = self.env;
        for p in &env.startup.keys {
            if !self.wants(p.scope) {
                continue;
            }
            let k = match registry::open(&p.key, KEY_READ) {
                Ok(k) => k,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    self.unread.push(format!("{}: {e}", p.key.display()));
                    continue;
                }
            };
            let flags = p.approved.as_ref().and_then(|a| self.approved(a));
            for (name, v) in k.enum_values().flatten() {
                if name.is_empty() {
                    continue;
                }
                let Some(raw) = registry::raw_text(&v) else { continue };
                let approved = flags.as_ref().and_then(|map| map.get(&name.to_lowercase()));
                let mut it = self.run_item(p, &name, &raw, approved);
                it.extra = format!("{:?}", v.vtype);
                self.push_approved(it, flags.is_some());
            }
        }
    }

    fn run_item(&self, p: &RunPlace, name: &str, raw: &str, approved: Option<&RegVal>) -> Item {
        let id = ops::target_key(&Target::RegValue { key: p.key.clone(), name: name.to_string() });
        let cmd = self.texts(raw, p.scope);
        let mut e = blank(id, p.kind, p.scope, name.to_string(), p.key.display(), cmd.clone());
        let mut readings = vec![file_state(self.env, &cmd)];
        if p.key.view == View::V32 {
            // a 32-bit process sees %ProgramFiles% and System32 differently (`references::wow32`)
            readings.push(file_state(self.env, &crate::references::wow32(raw, &self.env.folders.windows_dir)));
        }
        (e.file, e.file_state) = combine(&readings);
        let flags = decode_approved(approved);
        let (ctl, setting) = match (&p.approved, p.kind) {
            (Some(key), StartupKind::Run) => {
                e.state = flags.on();
                e.disabled_ms = flags.time_ms();
                if !flags.can_toggle() {
                    e.report_only = Some("flags".into());
                }
                (Ctl::Approved { key: key.clone(), name: name.to_string() }, Setting::Approved { bytes: approved.map(|v| v.data.clone()) })
            }
            _ => {
                e.state = OnOff::On;
                e.report_only = Some(if p.kind == StartupKind::Policy { "policy" } else { "once" }.into());
                (Ctl::None, Setting::Unknown)
            }
        };
        let del = (p.kind == StartupKind::Run || p.kind == StartupKind::RunOnce).then(|| Target::RegValue { key: p.key.clone(), name: name.to_string() });
        Item { e, ctl, setting, raw: raw.to_string(), extra: String::new(), del, logon_type: 0, account: None, principal: Principal::Me }
    }

    // ---------- Startup folders ----------

    fn folder_items(&mut self) {
        let env = self.env;
        for fp in &env.startup.folders {
            if !self.wants(fp.scope) {
                continue;
            }
            let dir = &fp.dir;
            if !is_local_abs(dir) || attrs(dir).is_ok_and(|a| a & (ATTR_REPARSE | ATTR_CLOUD) != 0) {
                self.unread.push(format!("{}: the folder is a link, on a network or in the cloud", dir.display()));
                continue;
            }
            let rd = match fs::read_dir(dir) {
                Ok(r) => r,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    self.unread.push(format!("{}: {e}", dir.display()));
                    continue;
                }
            };
            let flags = self.approved(&fp.approved);
            // shortcut: the first `MAX_STARTUP` entries of a Startup folder, as `who` reads them; upgrade if a folder holds more.
            for de in rd.flatten().take(crate::who::MAX_STARTUP) {
                let path = de.path();
                let md = match fs::symlink_metadata(&path) {
                    Ok(m) => m,
                    Err(e) => {
                        self.unread.push(format!("{}: {e}", path.display()));
                        continue;
                    }
                };
                let name = de.file_name().to_string_lossy().into_owned();
                let at = md.file_attributes();
                // a plain folder is not run; a link (a junction is a folder with a reparse point) is listed, report only
                if (at & ATTR_DIR != 0 && at & ATTR_REPARSE == 0) || name.eq_ignore_ascii_case("desktop.ini") || name.len() > MAX_NAME {
                    continue;
                }
                let approved = flags.as_ref().and_then(|map| map.get(&name.to_lowercase()));
                let mut it = self.folder_item(fp.scope, dir, &path, &name, at, approved, &fp.approved);
                it.extra = format!("{}:{}:{}", md.creation_time(), md.last_write_time(), md.file_size());
                self.push_approved(it, flags.is_some());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn folder_item(&self, scope: Scope, dir: &Path, path: &Path, name: &str, attr: u32, approved: Option<&RegVal>, key: &RegPath) -> Item {
        let id = ops::target_key(&Target::Path { path: path.to_path_buf(), kind: PathKind::File });
        let is_lnk = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        let mut e = blank(id, StartupKind::Folder, scope, name.to_string(), dir.display().to_string(), String::new());
        let link = attr & (ATTR_REPARSE | ATTR_CLOUD) != 0;
        let raw = if is_lnk && !link { crate::shortcuts::link_command(path) } else { None };
        e.command = raw.clone().unwrap_or_else(|| path.display().to_string());
        if is_lnk && !link {
            // a shortcut is gone when its target is; any other file is the entry itself
            (e.file, e.file_state) = match &raw {
                Some(c) => file_state(self.env, c),
                None => (None, FileState::Unresolved),
            };
        } else {
            (e.file, e.file_state) = (Some(path.to_path_buf()), FileState::Present);
        }
        let flags = decode_approved(approved);
        e.state = flags.on();
        e.disabled_ms = flags.time_ms();
        if link {
            e.report_only = Some("link".into());
        } else if !flags.can_toggle() {
            e.report_only = Some("flags".into());
        }
        let del = (is_lnk && !link).then(|| Target::Path { path: path.to_path_buf(), kind: PathKind::File });
        let ctl = Ctl::Approved { key: key.clone(), name: name.to_string() };
        Item { e, ctl, setting: Setting::Approved { bytes: approved.map(|v| v.data.clone()) }, raw: raw.unwrap_or_default(), extra: String::new(), del, logon_type: 0, account: None, principal: Principal::Me }
    }

    // ---------- packaged startup tasks (report only, D5 of the plan: S10 is not built) ----------

    fn package_items(&mut self) {
        let env = self.env;
        if !self.wants(Scope::User) {
            return;
        }
        let root = match registry::open(&env.startup.packages, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(e) => {
                self.unread.push(format!("{}: {e}", env.startup.packages.display()));
                return;
            }
        };
        let apps = match crate::msix::packages(env) {
            Ok(a) => a,
            Err(e) => {
                self.unread.push(format!("packages: {}", e.0));
                return;
            }
        };
        for family in root.enum_keys().flatten() {
            // a key whose package is not registered for this user is a leftover of Windows, not an entry
            let Some(app) = apps.iter().find(|a| a.package.as_ref().is_some_and(|p| p.family_name.eq_ignore_ascii_case(&family))) else { continue };
            let Ok(fk) = root.open_subkey_with_flags(&family, KEY_READ) else { continue };
            for task in fk.enum_keys().flatten() {
                let Ok(tk) = fk.open_subkey_with_flags(&task, KEY_READ) else { continue };
                let state = registry::read_dword(&tk, "State");
                // only a StartupTask key carries a State; the other subkeys are window and storage data
                if state.is_none() {
                    continue;
                }
                let (pkg_state, on) = match state {
                    Some(0) => (PkgState::Disabled, OnOff::Off),
                    Some(1) => (PkgState::DisabledByUser, OnOff::Off),
                    Some(2) => (PkgState::Enabled, OnOff::On),
                    Some(3) => (PkgState::DisabledByPolicy, OnOff::Off),
                    Some(4) => (PkgState::EnabledByPolicy, OnOff::On),
                    _ => (PkgState::Unknown, OnOff::Unknown),
                };
                let pi = app.package.as_ref().expect("matched by package");
                let id = format!("pkgtask:{}|{}", family.to_lowercase(), task.to_lowercase());
                let exe = pi.installed_path.as_deref().and_then(|d| manifest_task(d, &task));
                let mut e = blank(id, StartupKind::Package, Scope::User, app.display_name.clone(), family.clone(), exe.unwrap_or_default());
                e.file_state = FileState::Present;
                e.state = on;
                e.pkg_state = Some(pkg_state);
                e.report_only = Some("package".into());
                e.system = pi.signature == PackageSignature::System;
                e.owner = Some(AppRef { id: app.id.clone(), name: app.display_name.clone() });
                let it = Item { e, ctl: Ctl::Package, setting: Setting::Package { state: state.unwrap_or(u32::MAX) }, raw: task, extra: String::new(), del: None, logon_type: 0, account: None, principal: Principal::Me };
                self.push(it);
            }
        }
    }

    // ---------- scheduled tasks ----------

    fn task_items(&mut self) {
        let tasks = match sysobj::tasks(self.env) {
            Ok(t) => t,
            Err(e) => {
                self.unread.push(format!("scheduled tasks: {e}"));
                return;
            }
        };
        for t in tasks.iter().filter(|t| t.info.logon || t.info.boot) {
            if self.wants(task_scope(t)) {
                let it = self.task_item(t);
                self.push(it);
            }
        }
    }

    fn task_item(&self, t: &sysobj::Task) -> Item {
        let leaf = t.path.rsplit_once('\\').map_or(t.path.as_str(), |x| x.1);
        let scope = task_scope(t);
        let command = t.actions.first().cloned().unwrap_or_default();
        let mut e = blank(ops::target_key(&Target::Task { path: t.path.clone() }), StartupKind::Task, scope, leaf.to_string(), t.path.clone(), command);
        let readings: Vec<_> = t.actions.iter().map(|a| file_state(self.env, a)).collect();
        (e.file, e.file_state) = combine(&readings);
        e.state = if t.enabled { OnOff::On } else { OnOff::Off };
        e.last_run_ms = t.info.last_run_ms;
        e.trigger = Some(match (t.info.logon, t.info.boot) {
            (true, true) => TaskTrigger::Both,
            (false, true) => TaskTrigger::Boot,
            _ => TaskTrigger::Logon,
        });
        let it_raw = t.actions.join("\n");
        Item {
            e,
            ctl: Ctl::Task { path: t.path.clone() },
            setting: Setting::Task { enabled: t.enabled },
            raw: it_raw,
            extra: format!("{:?}", (&t.actions, &t.dirs, t.other, t.info.logon, t.info.boot)),
            del: Some(Target::Task { path: t.path.clone() }),
            logon_type: t.info.logon_type,
            account: None,
            principal: t.info.principal,
        }
    }

    // ---------- services ----------

    /// Automatic services, and manual ones this program switched (a record that says so). `only` reads one service.
    fn service_items(&mut self, only: Option<&str>, any: bool) {
        if !self.wants(Scope::Machine) {
            return;
        }
        let env = self.env;
        let root = match registry::open(&env.services, KEY_READ) {
            Ok(k) => k,
            Err(e) => {
                self.unread.push(format!("services: {e}"));
                return;
            }
        };
        let names: Vec<String> = match only {
            Some(n) => vec![n.to_string()],
            None => {
                let mut v: Vec<String> = root.enum_keys().flatten().collect();
                // manual services that a finished record of ours switched off are listed too
                let offs: Vec<String> = self.journal().iter().filter(|(c, _)| c.kind == StartupKind::Service && !c.on).map(|(c, _)| c.entry.trim_start_matches("service:").to_string()).collect();
                v.extend(offs);
                v.sort_by_key(|n| n.to_lowercase());
                v.dedup_by_key(|n| n.to_lowercase());
                v
            }
        };
        for name in names {
            let Ok(k) = root.open_subkey_with_flags(&name, KEY_READ) else { continue };
            let kind = registry::read_dword(&k, "Type").unwrap_or(0);
            if kind & sysobj::TYPE_DRIVERS != 0 || kind & sysobj::TYPE_USER != 0 || kind & sysobj::TYPE_WIN32 == 0 {
                continue;
            }
            let start = registry::read_dword(&k, "Start").unwrap_or(4);
            let id = ops::target_key(&Target::Service { name: name.clone() });
            if start != 2 && !(start == 3 && (any || self.off_record_ok(&id, &k))) {
                continue;
            }
            if let Some(it) = self.service_item(&name, &k, start) {
                self.push(it);
            }
        }
    }

    /// A manual service is listed (as off) only when the newest record of that id says we switched it and the live service still matches it.
    fn off_record_ok(&mut self, id: &str, k: &winreg::RegKey) -> bool {
        let raw = registry::read_string(k, "ImagePath", false).unwrap_or_default();
        let live = Setting::Service { start: 3, delayed: registry::read_dword(k, "DelayedAutostart") == Some(1) };
        newest(self.journal().iter().map(|(c, _)| c), id).is_some_and(|r| r.outcome == Some(ChangeOutcome::Done) && !r.on && r.command == raw && r.after == live)
    }

    fn service_item(&self, name: &str, k: &winreg::RegKey, start: u32) -> Option<Item> {
        let env = self.env;
        let svc = sysobj::service(env, name).ok().flatten()?;
        let raw = registry::read_string(k, "ImagePath", false).unwrap_or_default();
        let delayed = registry::read_dword(k, "DelayedAutostart") == Some(1);
        let triggered = k.open_subkey_with_flags("TriggerInfo", KEY_READ).is_ok();
        let display = registry::read_string(k, "DisplayName", false).filter(|d| !d.is_empty() && !d.starts_with('@')).unwrap_or_else(|| name.to_string());
        let id = ops::target_key(&Target::Service { name: name.to_string() });
        let mut e = blank(id, StartupKind::Service, Scope::Machine, display, "Services".into(), svc.image.clone());
        // a ServiceDll is the program of a shared-process service; the image is then svchost.exe
        (e.file, e.file_state) = match &svc.dll {
            Some(d) => file_state(env, &format!("\"{}\"", d.trim().trim_matches('"'))),
            None => file_state(env, &svc.image),
        };
        e.state = if start == 2 { OnOff::On } else { OnOff::Off };
        e.start = Some(ServiceStart { delayed, triggered });
        let account = registry::read_string(k, "ObjectName", false);
        Some(Item {
            e,
            ctl: Ctl::Service { name: name.to_string() },
            setting: Setting::Service { start, delayed },
            raw,
            extra: format!("{:?}", (&svc.dll, registry::read_dword(k, "Type"))),
            del: Some(Target::Service { name: name.to_string() }),
            logon_type: 0,
            account,
            principal: Principal::System,
        })
    }
}

fn task_scope(t: &sysobj::Task) -> Scope {
    if t.info.principal == Principal::Me { Scope::User } else { Scope::Machine }
}

fn service_launch_protected(env: &Env, name: &str) -> bool {
    registry::open(&env.services.child(name), KEY_READ).map(|k| registry::read_dword(&k, "LaunchProtected").unwrap_or(0) >= 1).unwrap_or(true)
}

/// The executable the manifest of a package names for startup task `task_id`, best effort: a text scan of `AppxManifest.xml` (at most 2 MB).
fn manifest_task(dir: &Path, task_id: &str) -> Option<String> {
    use std::io::Read;
    let mut text = String::new();
    fs::File::open(dir.join("AppxManifest.xml")).ok()?.take(2 << 20).read_to_string(&mut text).ok()?;
    let attr = |tag: &str, name: &str| -> Option<String> {
        let i = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        tag[i..].split('"').next().map(str::to_string)
    };
    let mut rest = text.as_str();
    while let Some(i) = rest.find("StartupTask") {
        let from = rest[..i].rfind('<').unwrap_or(0);
        let tag = &rest[from..rest[i..].find('>').map_or(rest.len(), |e| i + e)];
        if tag.starts_with('<') && !tag.starts_with("</") && attr(tag, "TaskId").is_some_and(|t| t.eq_ignore_ascii_case(task_id)) {
            return attr(tag, "Executable");
        }
        rest = &rest[i + "StartupTask".len()..];
    }
    None
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Listing
// ---------------------------------------------------------------------------------------------------------------------------------------------

fn kind_rank(k: StartupKind) -> u8 {
    match k {
        StartupKind::Run | StartupKind::RunOnce | StartupKind::Policy => 0,
        StartupKind::Folder => 1,
        StartupKind::Package => 2,
        StartupKind::Task => 3,
        StartupKind::Service => 4,
        StartupKind::Unknown => 5,
    }
}

/// Every startup entry of `scope` (both when `None`), sorted by group and name. Never writes. The signer is always `None` (`sig`, S4).
pub fn list(env: &Env, scope: Option<Scope>) -> Result<StartupList> {
    let mut r = Reader::new(env, scope);
    r.run_items();
    r.folder_items();
    r.package_items();
    r.task_items();
    r.service_items(None, false);
    let owners = owners(env);
    let mut entries: Vec<StartupEntry> = r
        .out
        .into_iter()
        .map(|mut it| {
            if it.e.owner.is_none() {
                it.e.owner = it.e.file.as_deref().and_then(|f| owner_of(&owners, f));
            }
            it.e
        })
        .collect();
    entries.sort_by(|a, b| (kind_rank(a.kind), a.name.to_lowercase(), &a.id).cmp(&(kind_rank(b.kind), b.name.to_lowercase(), &b.id)));
    Ok(StartupList { entries, unread: r.unread })
}

/// The program (or package) whose folder holds each file: the longest folder wins. Folders by containment only (`own_folder`), no MSI component map.
// shortcut: owner by a unique deepest install folder and the package list; no MSI component or Steam mapping; upgrade with the who-references places.
fn owners(env: &Env) -> Vec<(PathBuf, AppRef)> {
    let mut v: Vec<(PathBuf, AppRef)> = crate::inventory::list_programs(env, true)
        .unwrap_or_default()
        .iter()
        .filter_map(|a| {
            let d = crate::scan::own_folder_raw(env, a)?;
            (drive_fixed(&d) == Some(true) && crate::scan::dir_problem(env, &d, &Default::default()).is_none())
                .then(|| (d, AppRef { id: a.id.clone(), name: a.display_name.clone() }))
        })
        .collect();
    for a in crate::msix::packages(env).unwrap_or_default() {
        if let Some(d) = a.package.as_ref().and_then(|p| p.installed_path.clone()) {
            v.push((d, AppRef { id: a.id.clone(), name: a.display_name.clone() }));
        }
    }
    v
}

fn owner_of(owners: &[(PathBuf, AppRef)], file: &Path) -> Option<AppRef> {
    if drive_fixed(file) != Some(true) {
        return None;
    }
    let canon = crate::safety::canon_if_exists(file);
    let mut best = None;
    let mut depth = 0;
    for (d, a) in owners {
        if !d.as_os_str().is_empty() && (is_inside(file, d) || is_inside(&canon, d)) {
            let n = norm(d).len();
            if n > depth {
                best = Some(a);
                depth = n;
            } else if n == depth && best.is_some_and(|b| b.id != a.id) {
                best = None;
            }
        }
    }
    best.cloned()
}

/// One entry by id, read alone (the id's prefix says where to look). `any`: a manual service is returned too (the settle and enable paths).
pub(crate) fn read_one(env: &Env, id: &str, any: bool) -> Result<Option<Item>> {
    check_id(id)?;
    let mut r = Reader::new(env, None);
    if id.starts_with("value:") {
        r.run_items();
    } else if id.starts_with("path:") {
        r.folder_items();
    } else if id.starts_with("pkgtask:") {
        r.package_items();
    } else if let Some(p) = id.strip_prefix("task:") {
        if let Some((t, _)) = sysobj::task(env, p).map_err(|e| Error(e.to_string()))? {
            let it = r.task_item(&t);
            r.push(it);
        }
    } else if let Some(n) = id.strip_prefix("service:") {
        r.service_items(Some(n), any);
    }
    let mut found = r.out.into_iter().filter(|i| i.e.id == id);
    let first = found.next();
    Ok(if found.next().is_none() { first } else { None })
}

/// One entry by id as the page shows it (the routing of a change needs its scope and kind). `None` when it is not there (any more).
pub fn read_entry(env: &Env, id: &str) -> Result<Option<StartupEntry>> {
    Ok(read_one(env, id, true)?.map(|i| i.e))
}

/// A known prefix and 1 to `MAX_ID` characters: the shape every request is checked against before anything is read.
pub fn check_id(id: &str) -> Result<()> {
    const PREFIXES: [&str; 5] = ["value:", "path:", "pkgtask:", "task:", "service:"];
    if id.chars().count() > MAX_ID || !PREFIXES.iter().any(|p| id.starts_with(p) && id.len() > p.len()) || id.chars().any(char::is_control)
        || id.strip_prefix("service:").is_some_and(|n| sysobj::check_name(n).is_err())
        || id.strip_prefix("task:").is_some_and(|p| sysobj::check_path(p).is_err()) {
        return Err(Error("not a startup entry id".into()));
    }
    Ok(())
}

/// A `seen` is exactly 64 lowercase hex characters.
pub fn check_seen(seen: &str) -> Result<()> {
    if seen.len() != 64 || !seen.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(Error("not a startup state binding".into()));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The journal (D3, D6): `<store>\startup\sc-<ms>.json`
// ---------------------------------------------------------------------------------------------------------------------------------------------

static JOURNAL: Mutex<()> = Mutex::new(());

struct JournalLock {
    _f: fs::File,
    _dir: fs::File,
    _m: MutexGuard<'static, ()>,
}

pub fn journal_dir(env: &Env) -> PathBuf {
    env.data_dir.join("startup")
}

pub fn valid_change_id(id: &str) -> bool {
    id.strip_prefix("sc-").is_some_and(|n| (1..=20).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The process mutex, then an exclusive handle on `startup\lock` (a link is not followed): writers in two processes never interleave.
fn lock_journal(env: &Env) -> Result<JournalLock> {
    let m = JOURNAL.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = journal_dir(env);
    let lock = dir.join("lock");
    if !ancestors_plain(&lock) {
        return Err(refused("the journal folder is redirected"));
    }
    fs::create_dir_all(&dir)?;
    let pin = crate::paths::pin_dir_at(&dir)?;
    Ok(JournalLock { _f: ops::hold_lock_file(&lock, JOURNAL_BUSY)?, _dir: pin, _m: m })
}

fn change_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

/// Writes a record that does not exist yet: the first free `sc-<ms>` (`ms += 1` while a `.json` or a `.tmp` holds the id), the temp file made with
/// `create_new`, synced, renamed. The journal lock is held, so the id is free until the rename.
fn save_new(env: &Env, rec: &mut StartupChange) -> Result<()> {
    let dir = journal_dir(env);
    let mut ms = now_ms();
    while !(crate::paths::free(&change_path(&dir, &format!("sc-{ms}")))? && crate::paths::free(&dir.join(format!("sc-{ms}.tmp")))?) {
        ms += 1;
    }
    rec.id = format!("sc-{ms}");
    rec.at_ms = ms;
    crate::paths::write_new_report(&change_path(&dir, &rec.id), &record_bytes(rec)?)?;
    Ok(())
}

/// Rewrites the record of an existing id (the outcome), under the same lock.
fn rewrite(env: &Env, rec: &StartupChange) -> Result<()> {
    let dir = journal_dir(env);
    crate::paths::write_record(&change_path(&dir, &rec.id), &[&record_bytes(rec)?])?;
    Ok(())
}

fn record_bytes(rec: &StartupChange) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec_pretty(rec)?;
    // Reserve room for the outcome before changing anything.
    if bytes.len() as u64 + if rec.outcome.is_none() { 1024 } else { 0 } > MAX_RECORD {
        return Err(refused("the startup record is too large"));
    }
    Ok(bytes)
}

/// The records of one store, oldest first. A name that is not `sc-<digits>.json`, a link, a file over 64 KB, a record of a newer schema or whose id
/// is not its file name is skipped.
pub fn read_changes(dir: &Path) -> Vec<StartupChange> {
    read_store(dir).0
}

/// Keep readable rows for display. A skipped record could be the newest one for any entry.
fn read_store(dir: &Path) -> (Vec<StartupChange>, bool) {
    match fs::symlink_metadata(dir) {
        Ok(m) if m.is_dir() && m.file_attributes() & (ATTR_REPARSE | ATTR_CLOUD) == 0 && ancestors_plain(dir) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (vec![], false),
        _ => return (vec![], true),
    }
    let Ok(rd) = fs::read_dir(dir) else { return (vec![], true) };
    let mut out = Vec::new();
    let mut partial = false;
    for entry in rd {
        let Ok(e) = entry else { partial = true; continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".json").filter(|id| valid_change_id(id)) else { continue };
        match crate::paths::read_capped_at(&e.path(), MAX_RECORD).ok().and_then(|b| serde_json::from_slice::<StartupChange>(&b).ok()) {
            Some(c) if c.schema == CHANGE_SCHEMA && c.id == id && id == format!("sc-{}", c.at_ms) && check_id(&c.entry).is_ok() => out.push(c),
            _ => partial = true,
        }
    }
    out.sort_by_key(|c| (c.at_ms, c.id.trim_start_matches("sc-").parse::<u64>().unwrap_or(0)));
    (out, partial)
}

/// The store of the other kind (the user's from the protected one, the protected one from the user's), read only.
fn other_dir(env: &Env) -> Option<PathBuf> {
    if env.protected {
        Some(if env.sandbox { env.data_dir.parent()?.join("data") } else { PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("uniinstaller-data") })
    } else {
        crate::store::dir(env).ok()
    }
}

/// Records of both stores, `true` for the protected one, oldest first. Read without a lock: an unfinished record is judged by `judge`, never written.
pub fn journal_all(env: &Env) -> Vec<(StartupChange, bool)> {
    snapshot(env, true).0
}

fn snapshot(env: &Env, both: bool) -> (Vec<(StartupChange, bool)>, bool) {
    let (own, a) = read_store(&journal_dir(env));
    if !both {
        return (own.into_iter().map(|c| (c, env.protected)).collect(), a);
    }
    let (other, b) = other_dir(env).map(|d| read_store(&d.join("startup"))).unwrap_or((vec![], true));
    let mut v: Vec<_> = own.into_iter().map(|c| (c, env.protected)).chain(other.into_iter().map(|c| (c, !env.protected))).collect();
    v.sort_by_key(|(c, p)| (c.at_ms, *p));
    (v, a || b)
}

/// The newest record of one entry id (any outcome): an enable looks at this one only, so a later failed or unfinished record cancels an older `Done`.
fn newest<'a>(records: impl Iterator<Item = &'a StartupChange>, id: &str) -> Option<&'a StartupChange> {
    records.filter(|c| c.entry == id).max_by_key(|c| (c.at_ms, c.id.trim_start_matches("sc-").parse::<u64>().unwrap_or(0)))
}

/// What an unfinished record came to, from the live setting: `after` is `Done`, `before` is `Failed`, anything else `Changed`.
fn judge(live: Option<&Setting>, rec: &StartupChange) -> (ChangeOutcome, Option<String>) {
    match live {
        Some(s) if *s == rec.after => (ChangeOutcome::Done, None),
        Some(s) if *s == rec.before => (ChangeOutcome::Failed, Some("interrupted before the change".into())),
        _ => (ChangeOutcome::Changed, Some("the setting is neither the old nor the new one".into())),
    }
}

/// Settles the unfinished records of this process's own store (an interrupted write), under the journal lock, from the live state.
fn settle(env: &Env) -> Result<()> {
    for mut rec in read_changes(&journal_dir(env)).into_iter().filter(|c| c.outcome.is_none()) {
        let live = read_one(env, &rec.entry, true).ok().flatten().map(|i| i.setting);
        (rec.outcome, rec.detail) = {
            let (o, d) = judge(live.as_ref(), &rec);
            (Some(o), d)
        };
        rewrite(env, &rec)?;
    }
    Ok(())
}

/// The journal for display (`uni startup --journal`, the page): both stores, an unfinished record judged from the live state without a write.
pub fn journal(env: &Env) -> Vec<(StartupChange, bool)> {
    journal_all(env)
        .into_iter()
        .map(|(mut c, p)| {
            if c.outcome.is_none() {
                let live = read_one(env, &c.entry, true).ok().flatten().map(|i| i.setting);
                let (o, d) = judge(live.as_ref(), &c);
                (c.outcome, c.detail) = (Some(o), d.or(Some("unfinished".into())));
            }
            (c, p)
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Switching (D4 to D7)
// ---------------------------------------------------------------------------------------------------------------------------------------------

fn refused(why: &str) -> Error {
    Error(format!("{STARTUP_REFUSED}: {why}"))
}

/// The service setting an enable writes: only from our newest record of this entry, when it is a finished switch-off and the live service is exactly
/// what that record left (same raw `ImagePath`, same start type and delayed flag). It writes exactly the record's `before`.
fn enable_service(env: &Env, it: &Item) -> Option<Setting> {
    let rec = newest(read_changes(&journal_dir(env)).iter(), &it.e.id).cloned()?;
    (rec.kind == StartupKind::Service && rec.outcome == Some(ChangeOutcome::Done) && !rec.on && rec.command == it.raw
        && (rec.binding.is_none() || history::matches_entry(&rec, it))
        && rec.after == it.setting && matches!(rec.before, Setting::Service { start: 2, .. })).then_some(rec.before)
}

/// Whether we (this store) switched a task off, for the rule that the helper enables only the user's own tasks or ones it disabled.
fn disabled_by_us(env: &Env, it: &Item) -> bool {
    newest(read_changes(&journal_dir(env)).iter(), &it.e.id).is_some_and(|r| {
        r.outcome == Some(ChangeOutcome::Done) && !r.on && r.kind == StartupKind::Task && history::matches_entry(r, it) && r.after == it.setting
    })
}

/// What a switch would write, or why it is refused. Recomputed under the lock right before the write; nothing is touched here.
fn plan(env: &Env, it: &Item, on: bool, now: u64) -> Result<(Setting, Setting)> {
    if let Some(why) = &it.e.report_only {
        return Err(refused(&format!("shown only: {why}")));
    }
    if let Some(b) = it.e.blocks.first() {
        return Err(refused(&format!("{:?}: {}", b.code, b.detail)));
    }
    let want = if on { OnOff::On } else { OnOff::Off };
    if it.e.state == want {
        return Err(Error(format!("{STARTUP_CHANGED}: already {}", if on { "on" } else { "off" })));
    }
    match (&it.ctl, &it.setting) {
        (Ctl::Approved { .. }, before @ Setting::Approved { .. }) => {
            if it.e.kind == StartupKind::Folder && it.e.file_state == FileState::Unresolved && it.e.file.is_none() && it.e.report_only.is_some() {
                return Err(refused("shown only"));
            }
            Ok((before.clone(), Setting::Approved { bytes: Some(approved_bytes(on, now)) }))
        }
        (Ctl::Task { .. }, before @ Setting::Task { .. }) => {
            if on && it.principal != Principal::Me && !disabled_by_us(env, it) {
                return Err(refused("Unsupported: enable this task in the Task Scheduler"));
            }
            Ok((before.clone(), Setting::Task { enabled: on }))
        }
        (Ctl::Service { .. }, Setting::Service { start, delayed }) => {
            if on {
                match enable_service(env, it) {
                    Some(after) if *start == 3 => Ok((it.setting.clone(), after)),
                    _ => Err(refused("Unsupported: this service was not switched off by Uniinstaller, or it changed since")),
                }
            } else if *start != 2 {
                Err(Error(format!("{STARTUP_CHANGED}: the service is not automatic")))
            } else {
                Ok((it.setting.clone(), Setting::Service { start: 3, delayed: *delayed }))
            }
        }
        _ => Err(refused("shown only")),
    }
}

fn write_setting(env: &Env, it: &Item, after: &Setting) -> io::Result<()> {
    match (&it.ctl, after) {
        (Ctl::Approved { key, name }, Setting::Approved { bytes: Some(b) }) => {
            if !env.sandbox {
                sysobj::real_guard()?;
            }
            // A fresh Windows has no StartupApproved key until Task Manager writes one (measured in the lab, 2026-12-10): a missing key means "on", and the key is
            // created here with its parents. shortcut: undo writes the on bytes and leaves a key we created in place (an empty key is harmless); upgrade: delete it when empty.
            if !registry::exists(key) {
                registry::create(key, KEY_ALL_ACCESS)?;
            }
            registry::write_value(key, &RegVal { name: name.clone(), kind: 3, data: b.clone() })
        }
        (Ctl::Task { path }, Setting::Task { enabled }) => sysobj::set_task_enabled(env, path, *enabled),
        (Ctl::Service { name }, Setting::Service { start, delayed }) => {
            let old = match &it.setting {
                Setting::Service { delayed: d, .. } => Some(*d),
                _ => None,
            };
            // the delayed flag is written only when it differs from the live one (a disable keeps it)
            sysobj::set_service_start(env, name, *start, (old != Some(*delayed)).then_some(*delayed))
        }
        _ => Err(io::Error::other("nothing to write for this entry")),
    }
}

/// Switches one entry on or off as the page showed it (`seen`). Order: the record with `before` and the intended `after` is saved first, then the write,
/// then the outcome from a re-read, so a crash leaves a record that `settle` can judge. The journal lives in `env`'s store.
pub fn set(env: &Env, id: &str, seen: &str, on: bool) -> Result<StartupSet> {
    set_checked(env, id, seen, on, false)
}

fn set_checked(env: &Env, id: &str, seen: &str, on: bool, machine: bool) -> Result<StartupSet> {
    ops::guard(env)?;
    check_id(id)?;
    check_seen(seen)?;
    let _g = lock_journal(env)?;
    settle(env)?;
    let it = read_one(env, id, true)?.ok_or_else(|| Error(format!("{STARTUP_CHANGED}: it no longer exists")))?;
    if machine {
        check_machine(&it)?;
    }
    if it.e.seen != seen {
        return Err(Error(format!("{STARTUP_CHANGED}: it changed")));
    }
    switch_locked(env, it, on)
}

fn switch_locked(env: &Env, it: Item, on: bool) -> Result<StartupSet> {
    let id = &it.e.id;
    let (before, after) = plan(env, &it, on, now_ms())?;
    let mut rec = StartupChange {
        schema: CHANGE_SCHEMA,
        id: String::new(),
        at_ms: 0,
        entry: id.to_string(),
        kind: it.e.kind,
        scope: it.e.scope,
        name: it.e.name.clone(),
        command: it.raw.clone(),
        binding: Some(it.e.seen.clone()),
        on,
        before,
        after: after.clone(),
        outcome: None,
        detail: None,
    };
    save_new(env, &mut rec)?;
    let written = write_setting(env, &it, &after);
    let live = read_one(env, id, true).ok().flatten();
    let (outcome, detail) = match (&written, live.as_ref()) {
        (Err(e), _) => (ChangeOutcome::Failed, Some(e.to_string())),
        (Ok(()), Some(l)) if l.setting == after && history::matches_entry(&rec, l) => (ChangeOutcome::Done, None),
        _ => (ChangeOutcome::Changed, Some("the setting read back differs from what was written".into())),
    };
    (rec.outcome, rec.detail) = (Some(outcome), detail);
    rewrite(env, &rec)?;
    match (written, outcome) {
        (Err(e), _) if e.raw_os_error() == Some(5) => Err(Error(format!("{STARTUP_DENIED}: {e}"))),
        (Err(e), _) => Err(Error(e.to_string())),
        // read again: `by_us` comes from the record that now says Done
        (Ok(()), ChangeOutcome::Done) => {
            let current = read_one(env, id, true).ok().flatten();
            let undo = current.as_ref().and_then(|l| history::offer(env, &rec, l));
            Ok(StartupSet { change: rec, entry: current.or(live).map(|l| l.e), undo })
        }
        _ => Err(Error(format!("{STARTUP_CHANGED}: it changed while it was switched"))),
    }
}

/// The helper's switch: the same as `set`, but an entry of the user's own places (HKCU Run, the user's Startup folder, a package) is refused with
/// `STARTUP_SCOPE`: those are switched by the GUI itself, so the elevated helper never acts on them. Every task is accepted.
pub fn set_machine(env: &Env, id: &str, seen: &str, on: bool) -> Result<StartupSet> {
    set_checked(env, id, seen, on, true)
}

fn check_machine(it: &Item) -> Result<()> {
    if (it.e.scope == Scope::User && it.e.kind != StartupKind::Task) || it.e.kind == StartupKind::Package {
        return Err(Error(format!("{STARTUP_SCOPE}: {} is switched by the app itself", it.e.name)));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Broken entries (D8, the delete flow)
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// Why an entry cannot be deleted in the startup flow, beyond what `scan::evaluate` says: only a Run or RunOnce value, a Startup shortcut, a task or a
/// service; a task with a stored password and a service whose account is not built in cannot be recreated, so they are not offered.
pub(crate) fn delete_blocks(env: &Env, it: &Item) -> Vec<Block> {
    let mut out = Vec::new();
    let mut add = |code, d: &str| out.push(Block { code, detail: d.to_string(), path: None });
    if it.del.is_none() {
        add(BlockCode::Unsupported, "this kind of entry is not deleted");
    }
    if it.e.report_only.as_deref() == Some("link") {
        add(BlockCode::Unsupported, "a link in the Startup folder");
    }
    match it.e.kind {
        StartupKind::Task if matches!(it.logon_type, 1 | 6) => add(BlockCode::Unsupported, "it runs with a stored password: it cannot be recreated without it"),
        StartupKind::Service => {
            let builtin = it.account.as_deref().is_none_or(|a| {
                let u = a.to_uppercase();
                a.eq_ignore_ascii_case("LocalSystem") || u.starts_with("NT AUTHORITY\\") || u.starts_with("NT SERVICE\\")
            });
            if !builtin {
                add(BlockCode::Unsupported, "it runs under an account with a password: it cannot be recreated without it");
            }
        }
        _ => {}
    }
    if it.e.system {
        add(BlockCode::ProtectedPath, "a Windows entry");
    }
    if it.e.file.as_deref().is_some_and(is_self) {
        add(BlockCode::ProtectedPath, "Uniinstaller itself");
    }
    let _ = env;
    out
}

/// Why a startup operation's entry is no longer broken (apply refuses it): its program file exists again or cannot be judged as missing any more.
pub(crate) fn revived(env: &Env, id: &str) -> Result<Option<String>> {
    Ok(read_one(env, id, true)?.filter(|i| i.e.file_state != FileState::Gone).map(|i| if i.e.file_state == FileState::Present { "the program file exists again".to_string() } else { "the program file is no longer confirmed missing".to_string() }))
}

/// The live, deletable entries named by ids, each bound to its `seen_delete`; the whole call is refused when any differs (`ops::begin_startup`).
pub(crate) fn deletable_items(env: &Env, seen: &[SeenEntry]) -> Result<Vec<Item>> {
    let mut out = Vec::new();
    for s in seen {
        check_id(&s.id)?;
        check_seen(&s.seen)?;
        let it = read_one(env, &s.id, true)?.ok_or_else(|| Error(format!("{STARTUP_CHANGED}: it no longer exists")))?;
        if it.e.seen_delete != s.seen {
            return Err(Error(format!("{STARTUP_CHANGED}: it changed")));
        }
        if !it.e.deletable {
            return Err(refused("this entry is not broken or cannot be deleted"));
        }
        out.push(it);
    }
    Ok(out)
}

/// The list rows the delete flow starts from, as the dialog offers them: every deletable entry, `seen_delete` included.
pub fn broken(env: &Env) -> Result<Vec<StartupEntry>> {
    Ok(list(env, None)?.entries.into_iter().filter(|e| e.deletable).collect())
}
