//! The DISM API (`dismapi.dll`), read only in this slice (docs/windows-components.md, "DISM API"). The only caller is the helper: `real_guard` refuses a debug
//! build and anything but the protected store, so a test or `tauri dev` never initializes DISM.
//!
//! The declarations are taken from Microsoft's `dismapi.h` (copy: github.com/jeffkl/ManagedDism, commit 7f0bdaf95eca97af285bfcc286c841d17e3c84e7, file
//! SHA-256 99e9f98d2542065745f980154adac969ff2770a5dd3d2215f26309dbacf2c75a; the SDK NuGet package does not carry it): `#pragma pack(push, 1)` around the
//! structs, `DismPackageFeatureState` with `DismStateRemoved` equal to `DismStateResolved`, the success codes `ERROR_SUCCESS_REBOOT_REQUIRED` (3010, positive)
//! and `DISMAPI_S_RELOAD_IMAGE_SESSION_REQUIRED` (1).
//
// shortcut: no progress and no stop for a DISM call; a hung call holds the helper; upgrade: a progress file and `DismCancel` through the cancel event.
// shortcut: DISM is initialized and shut down per request (measured ~0.2 s in the guest); upgrade: once per helper life if a measurement shows it matters.
// shortcut: an update's install time is a calendar time without a zone (DISM's SYSTEMTIME is not documented as UTC or local); only its date is shown.
use super::{ComponentKind, ComponentList, Details, Feature, Restart, Source, State, Update, UpdateKind, kb_of, update_kind};
use crate::env::Env;
use crate::{Error, Result};
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows::Win32::Foundation::{FreeLibrary, HMODULE, SYSTEMTIME};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{PCSTR, s, w};

pub const DEBUG_NO_DISM: &str = "debug build: the DISM API is never called";
pub const ONLY_HELPER: &str = "Windows components are read through the DISM API in the helper only";
/// `DISM_ONLINE_IMAGE`.
const ONLINE_IMAGE: &str = "DISM_{53BFAE52-B167-4E2F-A258-0A37B57FF845}";
/// More than this many items from one call is not believed.
const MAX_ITEMS: usize = 100_000;
/// A string from DISM is read up to this many UTF-16 units.
const MAX_UNITS: usize = 4096;
/// The error text kept in a record (`DismGetLastErrorMessage`).
pub const MAX_ERROR_TEXT: usize = 2048;

// ---------- the structs of dismapi.h (`#pragma pack(push, 1)`) ----------

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct RawFeature {
    name: *const u16,
    state: i32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct RawPackage {
    name: *const u16,
    state: i32,
    release: i32,
    install_time: SYSTEMTIME,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct RawCustom {
    name: *const u16,
    value: *const u16,
    path: *const u16,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct RawFeatureInfo {
    name: *const u16,
    state: i32,
    display: *const u16,
    description: *const u16,
    restart: i32,
    custom: *const RawCustom,
    custom_count: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct RawPackageInfo {
    name: *const u16,
    state: i32,
    release: i32,
    install_time: SYSTEMTIME,
    applicable: i32,
    copyright: *const u16,
    company: *const u16,
    creation_time: SYSTEMTIME,
    display: *const u16,
    description: *const u16,
    install_client: *const u16,
    install_package_name: *const u16,
    last_update: SYSTEMTIME,
    product_name: *const u16,
    product_version: *const u16,
    restart: i32,
    fully_offline: i32,
    support: *const u16,
    custom: *const RawCustom,
    custom_count: u32,
    feature: *const RawFeature,
    feature_count: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct RawString {
    value: *const u16,
}

// The sizes and offsets the 64-bit layout of the header gives (pointers 8, enums and BOOL 4, SYSTEMTIME 16, no padding).
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<RawFeature>() == 12);
    assert!(size_of::<RawPackage>() == 32);
    assert!(size_of::<RawCustom>() == 24);
    assert!(size_of::<RawFeatureInfo>() == 44);
    assert!(offset_of!(RawFeatureInfo, restart) == 28 && offset_of!(RawFeatureInfo, custom) == 32 && offset_of!(RawFeatureInfo, custom_count) == 40);
    assert!(size_of::<RawPackageInfo>() == 172);
    assert!(offset_of!(RawPackageInfo, install_time) == 16 && offset_of!(RawPackageInfo, applicable) == 32 && offset_of!(RawPackageInfo, display) == 68);
    assert!(offset_of!(RawPackageInfo, restart) == 132 && offset_of!(RawPackageInfo, support) == 140 && offset_of!(RawPackageInfo, feature_count) == 168);
    assert!(size_of::<RawString>() == 8);
};

// ---------- the values of dismapi.h ----------

/// `DismPackageFeatureState`, in the header's order (`DismStateResolved` = `DismStateRemoved` = 3).
pub fn state_of(v: i32) -> State {
    match v {
        0 => State::NotPresent,
        1 => State::UninstallPending,
        2 => State::Staged,
        3 => State::Removed,
        4 => State::Installed,
        5 => State::InstallPending,
        6 => State::Superseded,
        7 => State::PartiallyInstalled,
        _ => State::Unknown,
    }
}

/// `DismReleaseType`, as the PowerShell module spells it (`SecurityUpdate`), `Unknown` for a value the header does not have.
pub fn release_name(v: i32) -> &'static str {
    const NAMES: [&str; 15] = [
        "CriticalUpdate",
        "Driver",
        "FeaturePack",
        "Hotfix",
        "SecurityUpdate",
        "SoftwareUpdate",
        "Update",
        "UpdateRollup",
        "LanguagePack",
        "Foundation",
        "ServicePack",
        "Product",
        "LocalPack",
        "Other",
        "OnDemandPack",
    ];
    usize::try_from(v).ok().and_then(|i| NAMES.get(i)).copied().unwrap_or("Unknown")
}

/// A release type that is an update the page lists (the foundation, language and feature packs, drivers and products are not updates).
fn is_update_release(v: i32) -> bool {
    matches!(v, 0 | 3 | 4 | 5 | 6 | 7)
}

pub fn restart_of(v: i32) -> Restart {
    match v {
        0 => Restart::No,
        2 => Restart::Required,
        _ => Restart::Possible,
    }
}

/// What a DISM result code means to the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    Ok,
    /// `ERROR_SUCCESS_REBOOT_REQUIRED` (3010 = 0x0BC2, a positive value: `hr < 0` is not the test).
    RestartNeeded,
    /// `DISMAPI_S_RELOAD_IMAGE_SESSION_REQUIRED`: the change worked, the session must be reopened to see it.
    ReloadSession,
}

/// The success table. Every other value is an error, shown with its hex code and DISM's own message (no names are written from memory).
pub fn done(hr: i32) -> std::result::Result<Done, u32> {
    match hr {
        0 => Ok(Done::Ok),
        3010 => Ok(Done::RestartNeeded),
        1 => Ok(Done::ReloadSession),
        e => Err(e as u32),
    }
}

// ---------- the library ----------

type Initialize = unsafe extern "system" fn(i32, *const u16, *const u16) -> i32;
type Shutdown = unsafe extern "system" fn() -> i32;
type OpenSession = unsafe extern "system" fn(*const u16, *const u16, *const u16, *mut u32) -> i32;
type CloseSession = unsafe extern "system" fn(u32) -> i32;
type GetFeatures = unsafe extern "system" fn(u32, *const u16, i32, *mut *mut RawFeature, *mut u32) -> i32;
type GetPackages = unsafe extern "system" fn(u32, *mut *mut RawPackage, *mut u32) -> i32;
type GetPackageInfo = unsafe extern "system" fn(u32, *const u16, i32, *mut *mut RawPackageInfo) -> i32;
type GetFeatureInfo = unsafe extern "system" fn(u32, *const u16, *const u16, i32, *mut *mut RawFeatureInfo) -> i32;
type Delete = unsafe extern "system" fn(*mut c_void) -> i32;
type LastError = unsafe extern "system" fn(*mut *mut RawString) -> i32;

struct Api {
    lib: HMODULE,
    initialize: Initialize,
    shutdown: Shutdown,
    open_session: OpenSession,
    close_session: CloseSession,
    get_features: GetFeatures,
    get_feature_parent: GetFeatures,
    get_packages: GetPackages,
    get_package_info: GetPackageInfo,
    get_feature_info: GetFeatureInfo,
    delete: Delete,
    last_error: LastError,
}

impl Api {
    /// `dismapi.dll` from System32 only, every function by name. `None` when the library or one function is missing.
    fn load() -> Result<Api> {
        // SAFETY: a fixed library name searched in System32 only; each symbol is transmuted to the signature dismapi.h gives it.
        unsafe {
            let lib = LoadLibraryExW(w!("dismapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| Error(format!("dismapi.dll could not be loaded: {e}")))?;
            let get = |name: PCSTR| GetProcAddress(lib, name);
            let all = (|| {
                Some(Api {
                    lib,
                    initialize: std::mem::transmute::<unsafe extern "system" fn() -> isize, Initialize>(get(s!("DismInitialize"))?),
                    shutdown: std::mem::transmute::<unsafe extern "system" fn() -> isize, Shutdown>(get(s!("DismShutdown"))?),
                    open_session: std::mem::transmute::<unsafe extern "system" fn() -> isize, OpenSession>(get(s!("DismOpenSession"))?),
                    close_session: std::mem::transmute::<unsafe extern "system" fn() -> isize, CloseSession>(get(s!("DismCloseSession"))?),
                    get_features: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetFeatures>(get(s!("DismGetFeatures"))?),
                    get_feature_parent: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetFeatures>(get(s!("DismGetFeatureParent"))?),
                    get_packages: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetPackages>(get(s!("DismGetPackages"))?),
                    get_package_info: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetPackageInfo>(get(s!("DismGetPackageInfo"))?),
                    get_feature_info: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetFeatureInfo>(get(s!("DismGetFeatureInfo"))?),
                    delete: std::mem::transmute::<unsafe extern "system" fn() -> isize, Delete>(get(s!("DismDelete"))?),
                    last_error: std::mem::transmute::<unsafe extern "system" fn() -> isize, LastError>(get(s!("DismGetLastErrorMessage"))?),
                })
            })();
            all.ok_or_else(|| {
                let _ = FreeLibrary(lib);
                Error("dismapi.dll lacks a function this program needs".into())
            })
        }
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        // SAFETY: the module loaded in `load`; no function pointer is used after this.
        let _ = unsafe { FreeLibrary(self.lib) };
    }
}

/// A debug build never calls DISM, and DISM is called only where the store is the protected one (the helper). Called first by every entry point.
fn real_guard(env: &Env) -> Result<()> {
    if cfg!(debug_assertions) {
        return Err(Error(DEBUG_NO_DISM.into()));
    }
    if !env.protected {
        return Err(Error(ONLY_HELPER.into()));
    }
    Ok(())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// A NUL-terminated UTF-16 string from DISM, at most `MAX_UNITS` units; null is empty.
///
/// # Safety
/// `p` is null or points to a NUL-terminated UTF-16 string in memory DISM keeps alive.
unsafe fn wstr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    // SAFETY: bounded read of a NUL-terminated string.
    while n < MAX_UNITS && unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    // SAFETY: the `n` units just read.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
}

/// A DISM-owned structure, freed with `DismDelete` when dropped.
struct Owned<'a, T> {
    api: &'a Api,
    p: *mut T,
}

impl<T> Drop for Owned<'_, T> {
    fn drop(&mut self) {
        if !self.p.is_null() {
            // SAFETY: the pointer DISM returned and has not been freed.
            unsafe { (self.api.delete)(self.p.cast()) };
        }
    }
}

/// One initialized DISM with an open online session; closed and shut down on drop. One per process at a time (the process mutex is held for its life).
struct Dism {
    api: Api,
    session: u32,
    _one: MutexGuard<'static, ()>,
}

static ONE: Mutex<()> = Mutex::new(());

impl Dism {
    /// `DismInitialize` with a scratch folder of its own below `scratch_root`, then `DismOpenSession` on the running Windows.
    fn open(scratch_root: &Path) -> Result<Dism> {
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let api = Api::load()?;
        let scratch = fresh_scratch(scratch_root)?;
        let sw = wide(&scratch.to_string_lossy());
        // SAFETY: valid NUL-terminated wide strings that outlive the calls; DismLogErrors = 0.
        unsafe {
            let hr = (api.initialize)(0, std::ptr::null(), sw.as_ptr());
            if done(hr).is_err() {
                return Err(Error(format!("DismInitialize failed: 0x{:08X}", hr as u32)));
            }
            let image = wide(ONLINE_IMAGE);
            let mut session = 0u32;
            let hr = (api.open_session)(image.as_ptr(), std::ptr::null(), std::ptr::null(), &mut session);
            if done(hr).is_err() {
                let msg = last_error(&api);
                (api.shutdown)();
                return Err(Error(format!("DismOpenSession failed: 0x{:08X} {msg}", hr as u32)));
            }
            Ok(Dism { api, session, _one: one })
        }
    }
}

impl Drop for Dism {
    fn drop(&mut self) {
        // SAFETY: the session and the initialization made in `open`.
        unsafe {
            (self.api.close_session)(self.session);
            (self.api.shutdown)();
        }
    }
}

/// DISM's own text for the last error, cut to `MAX_ERROR_TEXT` characters.
fn last_error(api: &Api) -> String {
    let mut p: *mut RawString = std::ptr::null_mut();
    // SAFETY: the out pointer is ours; the string is read and freed.
    unsafe {
        if (api.last_error)(&mut p) != 0 || p.is_null() {
            return String::new();
        }
        let owned = Owned { api, p };
        let text = wstr(std::ptr::read_unaligned(owned.p).value);
        text.chars().take(MAX_ERROR_TEXT).collect()
    }
}

/// A new folder `<root>\<pid>-<ms>`; the folders of processes that are gone are removed first (a crashed helper leaves one).
fn fresh_scratch(root: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(root)?;
    clean_orphans(root);
    let dir = root.join(format!("{}-{}", std::process::id(), crate::now_ms()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn clean_orphans(root: &Path) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.split('-').next().and_then(|p| p.parse::<u32>().ok()) else { continue };
        if pid == std::process::id() || pid_alive(pid) {
            continue;
        }
        // `remove_dir_all` removes a link itself and never follows it; the folder is inside the protected store.
        let _ = std::fs::remove_dir_all(e.path());
    }
}

fn pid_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: the handle is opened and closed here.
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(e) => e.code().0 as u32 != 0x8007_0057, // ERROR_INVALID_PARAMETER: no such process
        }
    }
}

fn scratch_root(env: &Env) -> PathBuf {
    env.data_dir.join("dism-scratch")
}

// ---------- the reads ----------

/// Every element of a DISM array, read whole and unaligned, in steps of the packed type's own size.
///
/// # Safety
/// `p` points to `count` elements DISM allocated.
unsafe fn elements<T: Copy>(p: *const T, count: u32) -> Result<Vec<T>> {
    let n = count as usize;
    if n > MAX_ITEMS || (n > 0 && p.is_null()) {
        return Err(Error("DISM returned an impossible count".into()));
    }
    // SAFETY: the caller's contract; `read_unaligned` because the structs are packed.
    Ok((0..n).map(|i| unsafe { std::ptr::read_unaligned(p.add(i)) }).collect())
}

fn read_features(d: &Dism) -> Result<Vec<(String, State)>> {
    let mut p: *mut RawFeature = std::ptr::null_mut();
    let mut n = 0u32;
    // SAFETY: valid out pointers; no identifier (the running Windows), `DismPackageNone` = 0; the array is freed by `Owned`.
    unsafe {
        let hr = (d.api.get_features)(d.session, std::ptr::null(), 0, &mut p, &mut n);
        let owned = Owned { api: &d.api, p };
        if done(hr).is_err() {
            return Err(Error(format!("DismGetFeatures failed: 0x{:08X} {}", hr as u32, last_error(&d.api))));
        }
        Ok(elements(owned.p, n)?.into_iter().map(|f| (wstr(f.name), state_of(f.state))).collect())
    }
}

fn read_packages(d: &Dism) -> Result<Vec<(String, State, i32, SYSTEMTIME)>> {
    let mut p: *mut RawPackage = std::ptr::null_mut();
    let mut n = 0u32;
    // SAFETY: valid out pointers; the array is freed by `Owned`.
    unsafe {
        let hr = (d.api.get_packages)(d.session, &mut p, &mut n);
        let owned = Owned { api: &d.api, p };
        if done(hr).is_err() {
            return Err(Error(format!("DismGetPackages failed: 0x{:08X} {}", hr as u32, last_error(&d.api))));
        }
        Ok(elements(owned.p, n)?.into_iter().map(|e| (wstr(e.name), state_of(e.state), e.release, e.install_time)).collect())
    }
}

/// A calendar time as Unix milliseconds, read as if it were UTC (see the shortcut at the top); `None` for a zero or impossible date.
fn calendar_ms(t: &SYSTEMTIME) -> Option<u64> {
    let (y, m, d) = (i64::from(t.wYear), i64::from(t.wMonth), i64::from(t.wDay));
    if y < 1970 || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // days from civil (Howard Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + i64::from(t.wHour) * 3600 + i64::from(t.wMinute) * 60 + i64::from(t.wSecond);
    u64::try_from(secs).ok().map(|s| s * 1000 + u64::from(t.wMilliseconds))
}

/// The update rows of a package list: an update release type in an installed or pending state, a name that passes `valid_name`.
fn updates_of(pkgs: Vec<(String, State, i32, SYSTEMTIME)>) -> Vec<Update> {
    let mut v: Vec<Update> = pkgs
        .into_iter()
        .filter(|(name, state, release, _)| {
            super::valid_name(name) && is_update_release(*release) && matches!(state, State::Installed | State::InstallPending | State::UninstallPending)
        })
        .map(|(name, state, release, at)| {
            let kind: UpdateKind = update_kind(&name, release_name(release));
            Update { kb: kb_of(&name), package: name, title: String::new(), kind, state, installed_ms: calendar_ms(&at) }
        })
        .collect();
    v.sort_by(|a, b| b.installed_ms.cmp(&a.installed_ms).then_with(|| a.package.cmp(&b.package)));
    v
}

/// The full list through the DISM API: features and update packages, the captions from WMI and the titles from the update history when those answer.
pub fn list(env: &Env) -> Result<ComponentList> {
    real_guard(env)?;
    let mut errors = vec![];
    // the two reads are independent: a store that cannot list features (a container image) still lists its packages, and the error is shown
    let (features, updates) = {
        let d = Dism::open(&scratch_root(env))?;
        let f = read_features(&d).unwrap_or_else(|e| {
            errors.push(e.0);
            vec![]
        });
        let p = read_packages(&d).unwrap_or_else(|e| {
            errors.push(e.0);
            vec![]
        });
        (f, p)
    };
    if errors.len() == 2 {
        return Err(Error(errors.join("; ")));
    }
    let captions = match super::read::bounded("features (WMI)", super::read::features_wmi) {
        Ok(v) => v,
        Err(e) => {
            errors.push(e);
            vec![]
        }
    };
    let history = match super::read::bounded("update history", super::read::history_wua) {
        Ok(v) => v,
        Err(e) => {
            errors.push(e);
            vec![]
        }
    };
    let mut feats: Vec<Feature> = features
        .into_iter()
        .filter(|(n, _)| super::valid_name(n))
        .map(|(name, state)| {
            let caption = captions.iter().find(|c| c.name.eq_ignore_ascii_case(&name)).map(|c| c.caption.clone()).unwrap_or_default();
            Feature { name, caption, state }
        })
        .collect();
    feats.sort_by_key(|f| f.name.to_ascii_lowercase());
    let mut ups = updates_of(updates);
    for u in &mut ups {
        if let Some(kb) = &u.kb && let Some(h) = history.iter().filter(|h| kb_of(&h.title).as_deref() == Some(kb.as_str())).max_by_key(|h| h.at_ms.unwrap_or(0)) {
            u.title = h.title.clone();
        }
    }
    Ok(ComponentList::new(Source::Dism, feats, ups, errors))
}

/// The KB number in a support link such as `https://support.microsoft.com/help/5132057`.
fn kb_from_support(text: &str) -> Option<String> {
    kb_of(text).or_else(|| {
        let tail = text.split("/help/").nth(1)?;
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        (6..=8).contains(&digits.len()).then(|| format!("KB{digits}"))
    })
}

/// The lazy facts of one feature or package, read in a session of their own.
pub fn details(env: &Env, kind: ComponentKind, name: &str) -> Result<Details> {
    real_guard(env)?;
    let d = Dism::open(&scratch_root(env))?;
    match kind {
        ComponentKind::Feature => {
            let live = read_features(&d)?.into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).ok_or_else(|| Error("no such feature".into()))?;
            let live_id = wide(&live.0);
            let mut info: *mut RawFeatureInfo = std::ptr::null_mut();
            // SAFETY: valid wide string and out pointer; the structure is freed by `Owned`.
            let (display, description, restart) = unsafe {
                let hr = (d.api.get_feature_info)(d.session, live_id.as_ptr(), std::ptr::null(), 0, &mut info);
                let owned = Owned { api: &d.api, p: info };
                if done(hr).is_err() {
                    return Err(Error(format!("DismGetFeatureInfo failed: 0x{:08X} {}", hr as u32, last_error(&d.api))));
                }
                let i = std::ptr::read_unaligned(owned.p);
                (wstr(i.display), wstr(i.description), restart_of(i.restart))
            };
            let mut parents_p: *mut RawFeature = std::ptr::null_mut();
            let mut n = 0u32;
            // SAFETY: as above; a feature with no parent answers with an empty array or an error that is not fatal here.
            let parents = unsafe {
                let hr = (d.api.get_feature_parent)(d.session, live_id.as_ptr(), 0, &mut parents_p, &mut n);
                let owned = Owned { api: &d.api, p: parents_p };
                if done(hr).is_ok() { elements(owned.p, n).map(|v| v.into_iter().map(|f| wstr(f.name)).filter(|n| super::valid_name(n)).collect()).unwrap_or_default() } else { vec![] }
            };
            Ok(Details { kind, name: live.0, state: live.1, release: String::new(), display, description, restart, support: String::new(), kb: None, parents })
        }
        ComponentKind::Update => {
            let live = read_packages(&d)?.into_iter().find(|(n, ..)| n.eq_ignore_ascii_case(name)).ok_or_else(|| Error("no such package".into()))?;
            let live_id = wide(&live.0);
            let mut info: *mut RawPackageInfo = std::ptr::null_mut();
            // SAFETY: valid wide string and out pointer; `DismPackageName` = 1; the structure is freed by `Owned`.
            let (display, description, restart, support) = unsafe {
                let hr = (d.api.get_package_info)(d.session, live_id.as_ptr(), 1, &mut info);
                let owned = Owned { api: &d.api, p: info };
                if done(hr).is_err() {
                    return Err(Error(format!("DismGetPackageInfo failed: 0x{:08X} {}", hr as u32, last_error(&d.api))));
                }
                let i = std::ptr::read_unaligned(owned.p);
                (wstr(i.display), wstr(i.description), restart_of(i.restart), wstr(i.support))
            };
            let kb = kb_of(&live.0).or_else(|| kb_from_support(&support)).or_else(|| kb_of(&display)).or_else(|| kb_of(&description));
            Ok(Details { kind, name: live.0, state: live.1, release: release_name(live.2).to_string(), display, description, restart, support, kb, parents: vec![] })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_follow_the_header() {
        assert_eq!(state_of(0), State::NotPresent);
        assert_eq!(state_of(1), State::UninstallPending);
        assert_eq!(state_of(2), State::Staged);
        assert_eq!(state_of(3), State::Removed);
        assert_eq!(state_of(4), State::Installed);
        assert_eq!(state_of(5), State::InstallPending);
        assert_eq!(state_of(6), State::Superseded);
        assert_eq!(state_of(7), State::PartiallyInstalled);
        assert_eq!(state_of(8), State::Unknown);
        assert_eq!(state_of(-1), State::Unknown);
    }

    #[test]
    fn the_success_table_has_a_positive_reboot_code() {
        assert_eq!(done(0), Ok(Done::Ok));
        assert_eq!(done(0x0BC2), Ok(Done::RestartNeeded));
        assert_eq!(done(3010), Ok(Done::RestartNeeded));
        assert_eq!(done(1), Ok(Done::ReloadSession));
        // the negative form is an error, never expected
        assert_eq!(done(0x80070BC2u32 as i32), Err(0x8007_0BC2));
        assert_eq!(done(0x800f0831u32 as i32), Err(0x800f_0831));
        assert_eq!(done(0xC0040001u32 as i32), Err(0xC004_0001));
    }

    #[test]
    fn release_names_and_update_releases() {
        assert_eq!(release_name(4), "SecurityUpdate");
        assert_eq!(release_name(14), "OnDemandPack");
        assert_eq!(release_name(15), "Unknown");
        assert_eq!(release_name(-1), "Unknown");
        for ok in [0, 3, 4, 5, 6, 7] {
            assert!(is_update_release(ok), "{ok}");
        }
        for no in [1, 2, 8, 9, 10, 11, 12, 13, 14] {
            assert!(!is_update_release(no), "{no}");
        }
    }

    #[test]
    fn packed_structs_are_read_unaligned() {
        // two packed features in a byte buffer at an odd offset: the elements are 12 bytes apart
        let a: Vec<u16> = "A\0".encode_utf16().collect();
        let b: Vec<u16> = "B\0".encode_utf16().collect();
        let mut buf = [0u8; 1 + 24];
        for (i, (p, st)) in [(a.as_ptr(), 4i32), (b.as_ptr(), 2i32)].into_iter().enumerate() {
            let at = 1 + i * 12;
            buf[at..at + 8].copy_from_slice(&(p as usize as u64).to_le_bytes());
            buf[at + 8..at + 12].copy_from_slice(&st.to_le_bytes());
        }
        // SAFETY: the buffer holds two elements from offset 1; the strings outlive the reads.
        let v = unsafe { elements(buf.as_ptr().add(1).cast::<RawFeature>(), 2) }.unwrap();
        let got: Vec<(String, State)> = v.iter().map(|f| (unsafe { wstr(f.name) }, state_of(f.state))).collect();
        assert_eq!(got, [("A".to_string(), State::Installed), ("B".to_string(), State::Staged)]);
        // an impossible count is refused
        assert!(unsafe { elements(buf.as_ptr().cast::<RawFeature>(), 200_000) }.is_err());
        assert!(unsafe { elements(std::ptr::null::<RawFeature>(), 1) }.is_err());
        assert!(unsafe { elements(std::ptr::null::<RawFeature>(), 0) }.unwrap().is_empty());
    }

    #[test]
    fn calendar_time_and_package_rows() {
        let st = |y, mo, d, h| SYSTEMTIME { wYear: y, wMonth: mo, wDayOfWeek: 0, wDay: d, wHour: h, wMinute: 0, wSecond: 0, wMilliseconds: 0 };
        assert_eq!(calendar_ms(&st(1970, 1, 2, 1)), Some(86_400_000 + 3_600_000));
        assert_eq!(calendar_ms(&st(2026, 11, 21, 9)), Some(1_795_251_600_000));
        assert_eq!(calendar_ms(&st(0, 0, 0, 0)), None);
        let rows = vec![
            ("Package_for_RollupFix~31bf3856ad364e35~amd64~~26100.10075.1.25".to_string(), State::Installed, 6, st(2026, 11, 21, 9)),
            ("Microsoft-Windows-Foundation-Package~31bf3856ad364e35~amd64~~10.0.26100.1".to_string(), State::Installed, 9, st(2026, 11, 21, 9)),
            ("Package_for_KB1234567~31bf3856ad364e35~amd64~~1.0".to_string(), State::Superseded, 4, st(2026, 10, 1, 9)),
            ("Package_for_KB7654321~31bf3856ad364e35~amd64~~1.0".to_string(), State::InstallPending, 4, st(2026, 12, 1, 9)),
            ("bad name".to_string(), State::Installed, 6, st(2026, 12, 1, 9)),
        ];
        let u = updates_of(rows);
        assert_eq!(u.len(), 2);
        assert_eq!(u[0].package, "Package_for_KB7654321~31bf3856ad364e35~amd64~~1.0");
        assert_eq!((u[0].kind, u[0].kb.as_deref()), (UpdateKind::Security, Some("KB7654321")));
        assert_eq!(u[1].kind, UpdateKind::Rollup);
    }

    #[test]
    fn support_links_give_the_kb() {
        assert_eq!(kb_from_support("https://support.microsoft.com/help/5132057").as_deref(), Some("KB5132057"));
        assert_eq!(kb_from_support("see KB5121794 for details").as_deref(), Some("KB5121794"));
        assert_eq!(kb_from_support("https://support.microsoft.com/help/12"), None);
        assert_eq!(kb_from_support(""), None);
    }

    #[test]
    fn the_guard_refuses_in_a_debug_build_and_outside_the_helper() {
        let f = tempfile::tempdir().unwrap();
        let env = Env::sandbox(f.path(), "wincomp-guard");
        // debug build: refused first
        assert_eq!(real_guard(&env).unwrap_err().0, DEBUG_NO_DISM);
        assert!(list(&env).is_err());
        assert!(details(&env, ComponentKind::Feature, "TelnetClient").is_err());
        let _ = crate::sandbox::clean(f.path(), "wincomp-guard");
    }
}
