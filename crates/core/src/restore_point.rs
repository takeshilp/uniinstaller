//! A Windows restore point before an uninstall (roadmap 3h, docs/restore-point.md). Opt-in: the GUI asks for it, the elevated side makes it.
//! The only function that makes one is `real`; a debug build never reaches it (`real_guard`), and the sandbox gets a fake that writes a file under
//! the sandbox root. The record on the operation (`Operation.restore_point`) is display only: nothing ever rolls back or deletes a point.
// shortcut: END_SYSTEM_CHANGE is sent right after BEGIN, before the uninstaller runs, not after the change as the Windows docs describe; the point is
// taken at BEGIN, so it holds the state before the uninstall, and no open point survives a crash, a lost helper or a long uninstaller. Upgrade: END
// after the change if the owner's check shows a point that misses something.
// shortcut: the rate limit (10 minutes) and the in-flight flag are per process; a new helper session or a restart can make another point.
// shortcut: the wait is bounded (`POINT_WAIT`) but Windows' creation cannot be cancelled: a timed-out point may still appear and its thread
// finishes in the background; nothing is killed.
// shortcut: the elevated GUI does not call `CoInitializeSecurity` (Tauri and WebView2 own COM there); only the helper does (`keep_com_security`).
// Upgrade: route the elevated GUI through a helper child if the owner's check shows the callback failing there.
// shortcut: the "protection is off" hint reads `RPSessionInterval`, which is global and not per volume; it only warns. Upgrade: a per-volume read
// once it is measured elevated.
// shortcut: the skip is told by the highest sequence number before and after; when the read before fails, by description and time; when both reads
// fail only the number is shown.
use crate::env::Env;
use crate::model::{Hive, PointOutcome, RegPath, RestorePoint, View};
use crate::who::{wmi_err, wmi_text};
use crate::{Error, Result, elevation, now_ms, ops, registry};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::{FreeLibrary, HLOCAL, HMODULE, LocalFree};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{
    ACL, GetSecurityDescriptorDacl, GetSecurityDescriptorGroup, GetSecurityDescriptorOwner, InitializeSecurityDescriptor, PSECURITY_DESCRIPTOR, PSID, SECURITY_DESCRIPTOR,
    SetSecurityDescriptorDacl, SetSecurityDescriptorGroup, SetSecurityDescriptorOwner,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoInitializeSecurity, CoSetProxyBlanket, CoUninitialize, EOAC_DISABLE_AAA, EOAC_NONE, EOLE_AUTHENTICATION_CAPABILITIES, EOAC_NO_CUSTOM_MARSHAL,
    RPC_C_AUTHN_LEVEL_CALL, RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IDENTIFY, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Restore::{
    APPLICATION_UNINSTALL, BEGIN_SYSTEM_CHANGE, END_SYSTEM_CHANGE, RESTOREPOINTINFO_EVENT_TYPE, RESTOREPOINTINFOW, STATEMGRSTATUS,
};
use windows::Win32::System::Wmi::*;
use windows::core::{BOOL, BSTR, PCWSTR, s, w};

/// How long a caller waits for Windows to make the point.
pub const POINT_WAIT: Duration = Duration::from_secs(10 * 60);
/// A point of this process younger than this is given again instead of making another one.
pub const RATE_WINDOW_MS: u64 = 10 * 60 * 1000;
/// A pending point is forgotten when no `Begin` took from it for this long (a sliding window: a queue's next `begin` follows a whole uninstaller).
pub const PENDING_WINDOW_MS: u64 = 30 * 60 * 1000;
/// `szDescription` holds 256 UTF-16 units including the NUL.
const MAX_UNITS: usize = 255;
/// The fallback for a failed "before" read: our description and a creation time at most this much before our own start.
const SLACK_MS: u64 = 120_000;

pub const NO_TARGET: &str = "restore point: there is no program to make a restore point for";
pub const ONLY_PACKAGES: &str = "restore point: Windows removes Store packages itself, and a restore point does not bring them back";
pub const DEBUG_NO_POINT: &str = "debug build: restore points are never made";

// ---------- the description ----------

/// `Uniinstaller: <name>` (`+<n-1>` for a queue): control characters removed, at most 255 UTF-16 units, never cut inside a surrogate pair.
pub fn description(name: &str, count: usize) -> String {
    let prefix = "Uniinstaller: ";
    let suffix = if count > 1 { format!(" +{}", count - 1) } else { String::new() };
    let budget = MAX_UNITS.saturating_sub(prefix.len() + suffix.len());
    let mut name: String = name.chars().filter(|c| !c.is_control()).collect();
    let mut used = 0;
    let keep = name.chars().take_while(|c| { used += c.len_utf16(); used <= budget }).map(char::len_utf8).sum::<usize>();
    name.truncate(keep);
    format!("{prefix}{name}{suffix}")
}

/// The description as the NUL-terminated field of `RESTOREPOINTINFOW`; longer text is cut (an index loop, never a slice copy of unequal length).
fn units(desc: &str) -> [u16; 256] {
    let mut out = [0u16; 256];
    for (i, u) in desc.encode_utf16().take(MAX_UNITS).enumerate() {
        out[i] = u;
    }
    out
}

// ---------- reading what Windows says ----------

/// `STATEMGRSTATUS.nStatus` of a failed BEGIN: 1058 (the service is disabled) is protection off; anything else is a failure with its number.
pub fn outcome_of(status: u32) -> (PointOutcome, Option<u32>) {
    if status == 1058 { (PointOutcome::Off, None) } else { (PointOutcome::Failed, Some(status)) }
}

/// One row of `SELECT ... FROM SystemRestore`.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub seq: u64,
    pub desc: String,
    pub at_ms: Option<u64>,
}

/// Told apart, after a good BEGIN, whether Windows made a point or answered "success" for the earlier one (its once-a-day rule).
/// The primary rule needs the highest sequence number before the call: a larger one is new. Without it, the point is read by number: ours when it has our
/// description and was made not before we asked (within `SLACK_MS`). If it cannot be read either, it is called new, with no time.
pub fn classify(seq: u64, max_before: Option<u64>, listed: Option<&Listed>, our_desc: &str, t0_ms: u64) -> (PointOutcome, Option<u64>) {
    let at = listed.and_then(|l| l.at_ms);
    match (max_before, listed) {
        (Some(m), _) => (if seq > m { PointOutcome::Created } else { PointOutcome::Skipped }, at),
        (None, Some(l)) => (if l.desc == our_desc && l.at_ms.is_none_or(|t| t + SLACK_MS >= t0_ms) { PointOutcome::Created } else { PointOutcome::Skipped }, at),
        (None, None) => (PointOutcome::Created, None),
    }
}

/// A CIM datetime `yyyymmddHHMMSS.mmmmmm+UUU` (UUU: minutes east of UTC) as Unix milliseconds. None for anything else.
pub fn cim_time_ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() != 25 || b[14] != b'.' || !matches!(b[21], b'+' | b'-') || !b.iter().enumerate().all(|(i, c)| i == 14 || i == 21 || c.is_ascii_digit()) {
        return None;
    }
    let n = |a: usize, z: usize| s[a..z].parse::<i64>().ok();
    let (y, mo, d, h, mi, sec, micro, off) = (n(0, 4)?, n(4, 6)?, n(6, 8)?, n(8, 10)?, n(10, 12)?, n(12, 14)?, n(15, 21)?, n(22, 25)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let local = days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec;
    let utc = local - if b[21] == b'+' { off } else { -off } * 60;
    u64::try_from(utc * 1000 + micro / 1000).ok()
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

// ---------- the pending record (docs/restore-point.md, D7) ----------

/// A point that was made for these programs and not yet attached to every operation begun for them. Display only.
#[derive(Debug, Clone)]
pub struct Pending {
    app_ids: Vec<String>,
    point: RestorePoint,
    last_ms: u64,
}

impl Pending {
    pub fn new(app_ids: Vec<String>, point: RestorePoint, now: u64) -> Pending {
        Pending { app_ids, point, last_ms: now }
    }
}

/// The point for a program that is being begun, once. The record is dropped when it is older than `PENDING_WINDOW_MS` since its last use, when the
/// id is not one of its programs, and when its last program was taken.
pub fn take(slot: &mut Option<Pending>, app_id: &str, now: u64) -> Option<RestorePoint> {
    let p = slot.as_mut()?;
    let pos = p.app_ids.iter().position(|i| i == app_id);
    let Some(pos) = pos.filter(|_| now.saturating_sub(p.last_ms) <= PENDING_WINDOW_MS) else {
        *slot = None;
        return None;
    };
    p.app_ids.remove(pos);
    p.last_ms = now;
    let point = p.point.clone();
    if p.app_ids.is_empty() {
        *slot = None;
    }
    Some(point)
}

// ---------- the pre-check (read only, no rights) ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointStatus {
    /// Group policy `DisableSR` is 1: Windows will refuse.
    pub policy_off: bool,
    /// `RPSessionInterval` is 0: protection looks off (a hint only, the value is not per volume).
    pub off_hint: bool,
    /// Windows' minimum between two points in minutes (`SystemRestorePointCreationFrequency`; 1440 when the value is absent).
    pub frequency_min: u32,
}

const SR_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore";
const SR_POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows NT\SystemRestore";

/// Reads the registry only (the values are world-readable); never asks for rights.
pub fn status() -> PointStatus {
    let dword = |path: &str, name: &str| {
        let key = registry::open(&RegPath::new(Hive::Hklm, View::V64, path), winreg::enums::KEY_READ).ok()?;
        registry::read_dword(&key, name)
    };
    PointStatus {
        policy_off: dword(SR_POLICY, "DisableSR") == Some(1),
        off_hint: dword(SR_KEY, "RPSessionInterval") == Some(0),
        frequency_min: dword(SR_KEY, "SystemRestorePointCreationFrequency").unwrap_or(1440),
    }
}

// ---------- making the point ----------

#[derive(Default)]
struct Slot {
    /// The last point of this process that Windows made (or is making), for the rate limit.
    last: Option<RestorePoint>,
    in_flight: bool,
}

/// Per store, so that tests with their own sandbox never see each other; on the real system there is one store per process.
static SLOTS: LazyLock<Mutex<HashMap<PathBuf, Slot>>> = LazyLock::new(Mutex::default);

fn slots() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Slot>> {
    SLOTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes the restore point for the programs about to be uninstalled. Refuses (an `Err`, nothing made) an empty list, an id that does not
/// describe, Uniinstaller itself and a list of Store packages only. The wait is bounded by `wait`: a point that is not ready then is `TimedOut`, its
/// thread finishes on its own, and a second request meanwhile is `TimedOut` too instead of a second snapshot. A point younger than `RATE_WINDOW_MS`
/// is given again (`reused`). Holds the operations lock while it waits, so `ops::is_busy` covers it.
pub fn create(env: &Env, app_ids: &[String], wait: Duration) -> Result<RestorePoint> {
    if !env.sandbox {
        real_guard()?;
    }
    ops::store_guard(env)?;
    let first = app_ids.first().ok_or_else(|| Error(NO_TARGET.into()))?;
    let (mut name, mut programs) = (String::new(), 0usize);
    for id in app_ids {
        let d = ops::describe(env, id)?;
        if ops::is_self(&d.app) {
            return Err(Error(ops::SELF.into()));
        }
        programs += usize::from(d.app.package.is_none());
        if id == first {
            name = d.app.display_name.clone();
        }
    }
    if programs == 0 {
        return Err(Error(ONLY_PACKAGES.into()));
    }
    let desc = description(&name, app_ids.len());
    let _lock = ops::lock();
    let (asked, key) = (now_ms(), env.data_dir.clone());
    {
        let mut m = slots();
        let slot = m.entry(key.clone()).or_default();
        if slot.in_flight {
            return Ok(RestorePoint::of(PointOutcome::TimedOut, asked));
        }
        if let Some(l) = slot.last.as_ref().filter(|l| asked.saturating_sub(l.asked_ms) < RATE_WINDOW_MS) {
            return Ok(RestorePoint { outcome: PointOutcome::Skipped, reused: true, asked_ms: asked, ..l.clone() });
        }
        slot.in_flight = true;
    }
    let (tx, rx) = channel();
    let (sandbox_env, sandbox) = (env.clone(), env.sandbox);
    std::thread::spawn(move || {
        let r = if sandbox { fake(&sandbox_env, &desc, asked, wait) } else { real(&desc, asked) };
        {
            let mut m = slots();
            let slot = m.entry(key).or_default();
            slot.in_flight = false;
            if let Ok(p) = &r
                && p.outcome == PointOutcome::Created
            {
                slot.last = Some(p.clone());
            }
        }
        let _ = tx.send(r);
    });
    let mut point = match rx.recv_timeout(wait) {
        Ok(r) => r?,
        Err(RecvTimeoutError::Timeout) => RestorePoint::of(PointOutcome::TimedOut, asked),
        Err(RecvTimeoutError::Disconnected) => return Err(Error("the restore point thread ended without an answer".into())),
    };
    point.com_code = com_security();
    Ok(point)
}

/// A debug build never makes a real restore point, whatever the caller does (tests and `tauri dev` run in debug). Called first in `create` and again
/// inside `real`.
fn real_guard() -> Result<()> {
    if cfg!(debug_assertions) {
        return Err(Error(DEBUG_NO_POINT.into()));
    }
    Ok(())
}

// ---------- the sandbox fake ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FakePoint {
    seq: u64,
    at_ms: u64,
    description: String,
}

/// Reads `<sandbox root>\restore-point-mode`: `created` (the default), `skipped`, `off`, `unavailable`, `needsRights`, `failed:<code>`, `hang`
/// (sleeps longer than `wait`). Points made are listed in `<sandbox root>\restore-points.json`. Never touches Windows.
fn fake(env: &Env, desc: &str, asked: u64, wait: Duration) -> Result<RestorePoint> {
    let root = env.data_dir.parent().ok_or_else(|| Error("no sandbox root".into()))?;
    let (mode_file, list_file) = (root.join("restore-point-mode"), root.join("restore-points.json"));
    let mode = std::fs::read_to_string(&mode_file).unwrap_or_default();
    let mode = mode.trim();
    let mut list: Vec<FakePoint> = std::fs::read(&list_file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut p = RestorePoint::of(PointOutcome::Created, asked);
    match mode {
        "" | "created" => {
            let seq = list.last().map_or(1, |l| l.seq + 1);
            list.push(FakePoint { seq, at_ms: asked, description: desc.to_string() });
            std::fs::write(&list_file, serde_json::to_vec_pretty(&list)?)?;
            (p.seq, p.at_ms) = (Some(seq), Some(asked));
        }
        "skipped" => {
            p.outcome = PointOutcome::Skipped;
            if let Some(l) = list.last() {
                (p.seq, p.at_ms) = (Some(l.seq), Some(l.at_ms));
            }
        }
        "off" => p.outcome = PointOutcome::Off,
        "unavailable" => p.outcome = PointOutcome::Unavailable,
        "needsRights" => p.outcome = PointOutcome::NeedsRights,
        "hang" => {
            std::thread::sleep(wait + Duration::from_millis(500));
            // An optional fixture lock keeps the worker in flight through the caller's second request, even on a busy machine.
            if let Ok(hold) = std::fs::File::open(root.join("restore-point-hold")) {
                hold.lock_shared()?;
            }
            return Err(Error("the fake hung".into()));
        }
        m => match m.strip_prefix("failed:").and_then(|c| c.parse::<u32>().ok()) {
            Some(code) => (p.outcome, p.code) = (PointOutcome::Failed, Some(code)),
            None => return Err(Error(format!("unknown restore-point-mode {m:?}"))),
        },
    }
    Ok(p)
}

// ---------- the real system ----------

type SrSet = unsafe extern "system" fn(*const RESTOREPOINTINFOW, *mut STATEMGRSTATUS) -> BOOL;

/// `srclient.dll`, loaded from System32 by hand: the crate's own `SRSetRestorePointW` links `sfc.dll` at load time, which this exe never does.
struct Sr {
    lib: HMODULE,
    set: SrSet,
}

impl Sr {
    fn load() -> Option<Sr> {
        // SAFETY: a fixed library name searched in System32 only; the symbol has the documented signature (`SrSet`).
        unsafe {
            let lib = LoadLibraryExW(w!("srclient.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            match GetProcAddress(lib, s!("SRSetRestorePointW")) {
                Some(f) => Some(Sr { lib, set: std::mem::transmute::<unsafe extern "system" fn() -> isize, SrSet>(f) }),
                None => {
                    let _ = FreeLibrary(lib);
                    None
                }
            }
        }
    }

    /// One call; the status Windows wrote and whether the call succeeded.
    fn call(&self, event: RESTOREPOINTINFO_EVENT_TYPE, seq: i64, desc: &str) -> (bool, u32, i64) {
        let info = RESTOREPOINTINFOW { dwEventType: event, dwRestorePtType: APPLICATION_UNINSTALL, llSequenceNumber: seq, szDescription: units(desc) };
        let mut st = STATEMGRSTATUS::default();
        // SAFETY: both structs are alive and have the layout the API wants (the crate declares them packed).
        let ok = unsafe { (self.set)(&info, &mut st) }.as_bool();
        let (status, number) = (st.nStatus.0, st.llSequenceNumber);
        (ok, status, number)
    }
}

impl Drop for Sr {
    fn drop(&mut self) {
        // SAFETY: the module loaded in `load`; the function pointer is not used after this.
        let _ = unsafe { FreeLibrary(self.lib) };
    }
}

/// A multithreaded apartment for this thread (the keeper thread of the helper makes the process's one; this joins it).
struct Mta(bool);

impl Mta {
    fn new() -> Mta {
        // SAFETY: plain COM initialisation for the current thread.
        Mta(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Mta {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: paired with the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    }
}

/// Read only WMI of `ROOT\default`: the list of restore points (it needs administrator rights).
struct Wmi {
    svc: IWbemServices,
}

impl Wmi {
    fn connect() -> std::io::Result<Wmi> {
        // SAFETY: COM calls on interfaces created here, on this thread's apartment; the names outlive the calls.
        unsafe {
            let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(wmi_err)?;
            let svc = loc.ConnectServer(&BSTR::from(r"ROOT\default"), &BSTR::new(), &BSTR::new(), &BSTR::new(), WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &BSTR::new(), None::<&IWbemContext>).map_err(wmi_err)?;
            CoSetProxyBlanket(&svc, 10 /* RPC_C_AUTHN_WINNT */, 0 /* RPC_C_AUTHZ_NONE */, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).map_err(wmi_err)?;
            Ok(Wmi { svc })
        }
    }

    /// All points (their numbers only), or the one with this number (number, description and creation time).
    fn list(&self, seq: Option<u64>) -> std::io::Result<Vec<Listed>> {
        let q = match seq {
            Some(n) => format!("SELECT SequenceNumber, Description, CreationTime FROM SystemRestore WHERE SequenceNumber = {n}"),
            None => "SELECT SequenceNumber FROM SystemRestore".to_string(),
        };
        // SAFETY: COM calls on the interface made in `connect`; every object is used inside the loop.
        unsafe {
            let flags = WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
            let en = self.svc.ExecQuery(&BSTR::from("WQL"), &BSTR::from(q), flags, None::<&IWbemContext>).map_err(wmi_err)?;
            CoSetProxyBlanket(&en, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).map_err(wmi_err)?;
            let mut out = Vec::new();
            while out.len() < 5000 {
                let (mut objs, mut n) = ([None::<IWbemClassObject>], 0u32);
                let hr = en.Next(5000, &mut objs, &mut n);
                if hr.0 == WBEM_S_TIMEDOUT.0 {
                    return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "WMI did not answer in 5 s"));
                }
                if hr.is_err() {
                    return Err(wmi_err(windows::core::Error::from(hr)));
                }
                let Some(o) = objs[0].take().filter(|_| n > 0) else { break };
                let Ok(seq) = wmi_text(&o, "SequenceNumber").trim().parse() else { continue };
                out.push(Listed { seq, desc: wmi_text(&o, "Description"), at_ms: cim_time_ms(wmi_text(&o, "CreationTime").trim()) });
            }
            Ok(out)
        }
    }
}

/// Makes the point through `SRSetRestorePointW` (docs/restore-point.md, D1 to D4). Runs on its own thread, in a multithreaded apartment. Never
/// reached from a debug build, and never from a test.
fn real(desc: &str, asked: u64) -> Result<RestorePoint> {
    real_guard()?;
    let mut p = RestorePoint::of(PointOutcome::Failed, asked);
    if !elevation::is_elevated() {
        p.outcome = PointOutcome::NeedsRights;
        return Ok(p);
    }
    let _mta = Mta::new();
    let Some(sr) = Sr::load() else {
        p.outcome = PointOutcome::Unavailable;
        return Ok(p);
    };
    let wmi = Wmi::connect().ok();
    // `Some(0)` for an empty list, `None` when the list cannot be read.
    let before = wmi.as_ref().and_then(|w| w.list(None).ok()).map(|v| v.iter().map(|l| l.seq).max().unwrap_or(0));
    let t0 = now_ms();
    let (ok, status, number) = sr.call(BEGIN_SYSTEM_CHANGE, 0, desc);
    if !ok {
        (p.outcome, p.code) = outcome_of(status);
        return Ok(p);
    }
    // The point is taken at BEGIN; END at once, so nothing stays open (see the shortcut at the top).
    let (end_ok, end_status, _) = sr.call(END_SYSTEM_CHANGE, number, desc);
    p.end_code = (!end_ok).then_some(end_status);
    let seq = u64::try_from(number).unwrap_or(0);
    let listed = wmi.as_ref().and_then(|w| w.list(Some(seq)).ok()).and_then(|v| v.into_iter().find(|l| l.seq == seq));
    (p.outcome, p.at_ms) = classify(seq, before, listed.as_ref(), desc, t0);
    p.seq = Some(seq);
    Ok(p)
}

// ---------- COM security of the helper (docs/restore-point.md, D5a) ----------

/// Who may call back into a process that asks System Restore for a point: LocalService, NetworkService, principal self, SYSTEM and
/// Administrators (Microsoft's sample "Using System Restore"); owner and group Administrators.
const COM_SDDL: &str = "O:BAG:BAD:(A;;0x1;;;LS)(A;;0x1;;;NS)(A;;0x1;;;PS)(A;;0x1;;;SY)(A;;0x1;;;BA)";

/// An absolute security descriptor (`CoInitializeSecurity` does not take the self-relative one the SDDL conversion makes). It points into the
/// converted self-relative buffer, which this owns and frees.
pub struct AbsoluteSd {
    sd: Box<SECURITY_DESCRIPTOR>,
    rel: PSECURITY_DESCRIPTOR,
}

impl AbsoluteSd {
    pub fn psd(&self) -> PSECURITY_DESCRIPTOR {
        PSECURITY_DESCRIPTOR(&*self.sd as *const SECURITY_DESCRIPTOR as *mut c_void)
    }
}

impl Drop for AbsoluteSd {
    fn drop(&mut self) {
        // SAFETY: the buffer `ConvertStringSecurityDescriptorToSecurityDescriptorW` allocated; nothing uses it after the drop.
        unsafe { LocalFree(Some(HLOCAL(self.rel.0))) };
    }
}

pub fn com_sd() -> windows::core::Result<AbsoluteSd> {
    let sddl = crate::wide(COM_SDDL);
    let mut rel = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the string is NUL-terminated and outlives the call; `rel` is freed by `AbsoluteSd::drop` on every path from here.
    unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut rel, None)? };
    let out = AbsoluteSd { sd: Box::new(SECURITY_DESCRIPTOR::default()), rel };
    let (mut owner, mut group, mut dacl) = (PSID::default(), PSID::default(), std::ptr::null_mut::<ACL>());
    let (mut present, mut defaulted) = (BOOL(0), BOOL(0));
    // SAFETY: `rel` is a valid self-relative descriptor and `out.sd` a zeroed one of the right size; the pointers set below stay valid as long as `out`.
    unsafe {
        GetSecurityDescriptorOwner(rel, &mut owner, &mut defaulted)?;
        GetSecurityDescriptorGroup(rel, &mut group, &mut defaulted)?;
        GetSecurityDescriptorDacl(rel, &mut present, &mut dacl, &mut defaulted)?;
        InitializeSecurityDescriptor(out.psd(), 1 /* SECURITY_DESCRIPTOR_REVISION */)?;
        SetSecurityDescriptorOwner(out.psd(), Some(owner), false)?;
        SetSecurityDescriptorGroup(out.psd(), Some(group), false)?;
        SetSecurityDescriptorDacl(out.psd(), true, Some(dacl), false)?;
    }
    Ok(out)
}

/// The result of the helper's `CoInitializeSecurity` (an HRESULT; 0 is good).
static COM_SECURITY: OnceLock<i32> = OnceLock::new();

/// The HRESULT when it failed, so that a broken setup shows in the result of a point instead of only in the owner's check.
pub fn com_security() -> Option<i32> {
    COM_SECURITY.get().copied().filter(|&h| h < 0)
}

/// Sets the process-wide COM security a restore point needs, from the thread `com-keeper` that then parks for the life of the process, so its
/// multithreaded apartment stays. Called first by the helper's `run_main`, in both modes; a failure is not fatal and is kept for `com_security`.
/// The main thread and its own apartment are not touched. Once per process.
pub fn keep_com_security() {
    COM_SECURITY.get_or_init(|| {
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new().name("com-keeper".into()).spawn(move || {
            // SAFETY: plain COM calls on this thread; the descriptor outlives `CoInitializeSecurity` because the thread never ends.
            let (hr, _sd) = unsafe {
                let init = CoInitializeEx(None, COINIT_MULTITHREADED);
                match com_sd().and_then(|sd| {
                    CoInitializeSecurity(Some(sd.psd()), -1, None, None, RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IDENTIFY, None, EOLE_AUTHENTICATION_CAPABILITIES(EOAC_DISABLE_AAA.0 | EOAC_NO_CUSTOM_MARSHAL.0), None).map(|()| sd)
                }) {
                    Ok(sd) => (if init.is_ok() { 0 } else { init.0 }, Some(sd)),
                    Err(e) => (e.code().0, None),
                }
            };
            let _ = tx.send(hr);
            loop {
                std::thread::park();
            }
        });
        if spawned.is_err() { -1 } else { rx.recv().unwrap_or(-1) }
    });
}


#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
    use windows::Win32::Security::{DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION, GetSecurityDescriptorControl, OWNER_SECURITY_INFORMATION};

    fn point() -> RestorePoint {
        let mut p = RestorePoint::of(PointOutcome::Created, 5);
        p.seq = Some(7);
        p
    }

    #[test]
    fn outcome_of_table() {
        assert_eq!(outcome_of(1058), (PointOutcome::Off, None));
        for code in [112, 1460, 10, 1, 5, 0xC000_0001] {
            assert_eq!(outcome_of(code), (PointOutcome::Failed, Some(code)));
        }
    }

    fn listed(desc: &str, at_ms: Option<u64>) -> Listed {
        Listed { seq: 9, desc: desc.into(), at_ms }
    }

    #[test]
    fn classify_by_sequence_before() {
        // the primary rule: a larger number than any before is new; the description and the clock never matter
        let (other, ours) = (listed("Other", Some(1)), listed("Uniinstaller: X", Some(10_000_000)));
        for l in [None, Some(&other), Some(&ours)] {
            assert_eq!(classify(10, Some(9), l, "Uniinstaller: X", 10_000_000).0, PointOutcome::Created);
            assert_eq!(classify(9, Some(9), l, "Uniinstaller: X", 10_000_000).0, PointOutcome::Skipped, "the same number as before");
            assert_eq!(classify(3, Some(9), l, "Uniinstaller: X", 10_000_000).0, PointOutcome::Skipped, "an older number");
        }
        assert_eq!(classify(1, Some(0), None, "d", 0).0, PointOutcome::Created, "an empty list before");
        assert_eq!(classify(9, Some(9), Some(&other), "d", 0).1, Some(1), "the time of the point Windows lists");
    }

    #[test]
    fn classify_fallback() {
        let t0 = 1_000_000;
        let ours = |at| listed("Uniinstaller: X", at);
        assert_eq!(classify(9, None, Some(&ours(Some(t0 + 5))), "Uniinstaller: X", t0).0, PointOutcome::Created, "our description and a new time");
        assert_eq!(classify(9, None, Some(&ours(Some(t0 - SLACK_MS))), "Uniinstaller: X", t0).0, PointOutcome::Created, "the slack is inclusive");
        assert_eq!(classify(9, None, Some(&ours(Some(t0 - SLACK_MS - 1))), "Uniinstaller: X", t0).0, PointOutcome::Skipped, "ours but older than t0 minus the slack");
        assert_eq!(classify(9, None, Some(&listed("Other", Some(t0 + 5))), "Uniinstaller: X", t0).0, PointOutcome::Skipped, "another description");
        assert_eq!(classify(9, None, None, "Uniinstaller: X", t0), (PointOutcome::Created, None), "not listed: new, with no time");
        assert_eq!(classify(9, None, Some(&ours(None)), "Uniinstaller: X", t0), (PointOutcome::Created, None), "our description, no readable time");
    }

    #[test]
    fn cim_times() {
        assert_eq!(cim_time_ms("20261209123456.123456+180"), Some(1_796_808_896_123));
        assert_eq!(cim_time_ms("20261209123456.123456-300"), Some(1_796_837_696_123));
        assert_eq!(cim_time_ms("19700101000000.000000+000"), Some(0));
        assert_eq!(cim_time_ms("20240229235959.000000+000"), Some(1_709_251_199_000), "a leap day");
        for bad in ["", "garbage", "20261209123456.123456", "20261309123456.123456+000", "20261209253456.123456+000", "2026120912345x.123456+000", "20261209123456,123456+000", "19691231000000.000000+000"] {
            assert_eq!(cim_time_ms(bad), None, "{bad}");
        }
    }

    #[test]
    fn descriptions() {
        assert_eq!(description("7-Zip", 1), "Uniinstaller: 7-Zip");
        assert_eq!(description("7-Zip", 4), "Uniinstaller: 7-Zip +3");
        assert_eq!(description("A\u{0}B\nC\u{7f}", 1), "Uniinstaller: ABC", "control characters are removed");
        // 300 astral characters: at most 255 UTF-16 units, no lone high surrogate, the batch suffix kept
        for count in [1, 12] {
            let d = description(&"\u{1F600}".repeat(300), count);
            let u: Vec<u16> = d.encode_utf16().collect();
            assert!(u.len() <= MAX_UNITS, "{} units", u.len());
            assert_eq!(String::from_utf16(&u).unwrap(), d, "valid UTF-16, so no lone surrogate");
            assert_eq!(d.ends_with(" +11"), count == 12);
            let field = units(&d);
            assert_eq!(field[u.len()], 0, "NUL terminated");
            assert_eq!(&field[..u.len()], &u[..]);
        }
        // a name already at the limit is cut by whole characters
        assert!(description(&"x".repeat(1000), 1).encode_utf16().count() <= MAX_UNITS);
        // `units` never overruns, whatever it is given
        let field = units(&"y".repeat(1000));
        assert_eq!((field[254], field[255]), (u16::from(b'y'), 0));
    }

    #[test]
    fn pending_is_taken_once_per_id() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut slot = Some(Pending::new(ids(&["a", "b"]), point(), 1000));
        assert_eq!(take(&mut slot, "a", 2000), Some(point()));
        assert_eq!(take(&mut slot, "a", 2000), None, "the same id twice: the record is dropped");
        assert!(slot.is_none());
        let mut slot = Some(Pending::new(ids(&["a", "b"]), point(), 1000));
        assert_eq!(take(&mut slot, "b", 2000), Some(point()));
        assert_eq!(take(&mut slot, "a", 2000), Some(point()), "each listed id matches, in any order");
        assert!(slot.is_none(), "gone with the last program");
        // an id that is not listed gets nothing and drops the record
        let mut slot = Some(Pending::new(ids(&["a", "b"]), point(), 1000));
        assert_eq!(take(&mut slot, "z", 2000), None);
        assert!(slot.is_none());
        assert_eq!(take(&mut None, "a", 1), None);
        // the window slides: each use moves it, a gap above it drops the record
        let mut slot = Some(Pending::new(ids(&["a", "b", "c"]), point(), 0));
        assert_eq!(take(&mut slot, "a", PENDING_WINDOW_MS), Some(point()), "exactly at the limit");
        assert_eq!(take(&mut slot, "b", 2 * PENDING_WINDOW_MS), Some(point()), "the window moved with the last use");
        assert_eq!(take(&mut slot, "c", 3 * PENDING_WINDOW_MS + 1), None, "a gap above the window");
        assert!(slot.is_none());
    }

    #[test]
    fn com_descriptor_is_the_samples_and_absolute() {
        let sd = com_sd().unwrap();
        let (mut control, mut rev) = (0u16, 0u32);
        // SAFETY: `sd.psd()` is a valid descriptor owned by `sd`; the outputs are plain integers.
        unsafe { GetSecurityDescriptorControl(sd.psd(), &mut control, &mut rev) }.unwrap();
        assert_eq!(control & 0x8000, 0, "SE_SELF_RELATIVE must be clear: CoInitializeSecurity does not take a self-relative descriptor");
        let mut text = windows::core::PWSTR::null();
        // SAFETY: as above; the string is freed after it is copied.
        let back = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(sd.psd(), SDDL_REVISION_1, OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &mut text, None).unwrap();
            let s = text.to_string().unwrap();
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
            s
        };
        // Windows spells the mask 0x1 (COM_RIGHTS_EXECUTE) as CC; it is the sample's descriptor
        assert_eq!(back, COM_SDDL.replace("0x1", "CC"));
    }

    /// A debug build never reaches the real API: `real` and `create` on the real system refuse before they load, ask or call anything.
    #[cfg(debug_assertions)]
    #[test]
    fn debug_build_never_makes_a_real_point() {
        assert_eq!(real("x", 0).unwrap_err().0, DEBUG_NO_POINT);
        let env = Env::system().unwrap();
        assert_eq!(create(&env, &["HKCU64:Nothing".into()], Duration::from_millis(10)).unwrap_err().0, DEBUG_NO_POINT);
        assert_eq!(create(&env, &[], Duration::from_millis(10)).unwrap_err().0, DEBUG_NO_POINT, "the guard comes before any other check");
    }

    #[test]
    fn status_reads_only() {
        // a read of the real registry: it must not fail or write, whatever this machine says
        let _ = status();
    }
}
