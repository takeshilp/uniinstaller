#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Thin Tauri commands over `uni-core`. All logic lives in the core crate.
mod batch_progress;
mod diagnostics;
mod epic_report;
mod finder;
mod mention_slot;
mod picker;
mod read_job;
mod updates;
mod watchdog;

use serde::Serialize;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_window_state::{StateFlags, WindowExt};
use uni_core::env::Env;
use uni_core::model::*;
use uni_core::mentions::ReviewReport;
use uni_core::native::RunOptions;
use uni_core::helper::{self, Client, HelperState, Reply, Request};
use uni_core::ops::{Route, recovery::present as mark};
use uni_core::store::{Other, stores};
use uni_core::{batch, browser, elevation, force, icon, installed_with, inventory, now_ms, open, ops, paths, portable, restore_point, settings, sig, snapshots, startup, trace};

struct StopFlag(Arc<AtomicBool>);

/// Whether the Mica backdrop was applied to the main window (Windows 11 22H2, build 22621 or later, and `DwmSetWindowAttribute` said yes; the UI stays
/// solid when it was not).
struct Backdrop(AtomicBool);

/// The Windows build number; `RtlGetVersion` tells the truth where `GetVersionEx` lies. 0 when it cannot be read.
fn windows_build() -> u32 {
    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: `v` is a valid `OSVERSIONINFOW` with its size set; the call only fills it.
    if unsafe { RtlGetVersion(&mut v) }.is_ok() { v.dwBuildNumber } else { 0 }
}

/// Sets one 32-bit DWM window attribute; `false` when Windows refuses it.
fn dwm_set_u32(hwnd: isize, attr: windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE, value: u32) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    // SAFETY: the handle belongs to the main window of this process and `value` outlives the call (4 bytes, as the attribute expects).
    unsafe { DwmSetWindowAttribute(HWND(hwnd as *mut std::ffi::c_void), attr, (&value as *const u32).cast(), 4) }.is_ok()
}

/// The Mica backdrop (docs/ui.md "Прозрачная"): the system backdrop type "main window" through DWM, only from build 22621. Below it (Windows 10, Windows 11
/// 21H2, whose undocumented attribute Tauri's `set_effects` used) the page keeps its opaque gradient fallback. `set_effects` is not used because Tauri 2.12
/// drops its result on Windows, so it always looked like success.
// shortcut: no backdrop on builds below 22621, the page draws its gradient fallback there; upgrade: none planned for Windows 10.
fn apply_backdrop(hwnd: Option<isize>) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMSBT_MAINWINDOW, DWMWA_SYSTEMBACKDROP_TYPE};
    windows_build() >= 22621 && hwnd.is_some_and(|h| dwm_set_u32(h, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW.0 as u32))
}

/// The theme of the page reaches the frame: the Mica material and the caption follow it (dark only for Тёмная), and the window colour behind the page
/// (what a resize gap shows) is the theme's base, so a light theme never flashes the dark first-frame colour. Window layer only: the web layer stays
/// transparent, which Mica needs.
// shortcut: the window layer has the dark `backgroundColor` of tauri.conf.json until the page applies the stored theme, so a dark first frame is possible before a light theme; upgrade: write the theme into a small file the shell reads before it creates the window, after the owner's check (docs/manual-checks.md).
#[tauri::command]
fn window_theme(app: AppHandle, theme: String) {
    use windows::Win32::Graphics::Dwm::DWMWA_USE_IMMERSIVE_DARK_MODE;
    let Some(wv) = app.get_webview_window("main") else { return };
    let w = wv.as_ref().window();
    if let Ok(h) = w.hwnd() {
        dwm_set_u32(h.0 as isize, DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(theme == "dark"));
    }
    let (r, g, b) = match theme.as_str() {
        "dark" => (0x21, 0x1E, 0x1D),
        "glass" => (0xFF, 0xF3, 0xEA),
        _ => (0xFF, 0xFD, 0xFB),
    };
    let _ = w.set_background_color(Some(tauri::window::Color(r, g, b, 255)));
}

/// Fit the outer origin, client length and minimum in physical pixels. Even undecorated windows have a resize frame.
fn fit_axis(start: i32, available: u32, origin: i32, outer: u32, client: u32, minimum: u32) -> (i32, u32, u32) {
    let room = available.saturating_sub(outer.saturating_sub(client)).max(1);
    let min = minimum.min(room);
    let size = client.clamp(min, room);
    (origin.clamp(start, start.saturating_add_unsigned(room - size)), size, min)
}

// shortcut: clamped once at start, not again when the window moves to another monitor, upgrade: re-clamp on a ScaleFactorChanged or move event.
fn clamp_to_work_area(w: &tauri::WebviewWindow) {
    let Ok(Some(m)) = w.current_monitor() else { return };
    let (Ok(pos), Ok(outer), Ok(inner)) = (w.outer_position(), w.outer_size(), w.inner_size()) else { return };
    let (area, scale) = (m.work_area(), m.scale_factor());
    let min = tauri::LogicalSize::new(900.0, 620.0).to_physical::<u32>(scale);
    let (x, width, min_w) = fit_axis(area.position.x, area.size.width, pos.x, outer.width, inner.width, min.width);
    let (y, height, min_h) = fit_axis(area.position.y, area.size.height, pos.y, outer.height, inner.height, min.height);
    let _ = w.set_min_size(Some(tauri::PhysicalSize::new(min_w, min_h).to_logical::<f64>(scale)));
    if (width, height) != (inner.width, inner.height) {
        let _ = w.set_size(tauri::PhysicalSize::new(width, height));
    }
    if (x, y) != (pos.x, pos.y) {
        let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
    }
}

struct ShownBatch {
    read: read_job::Key,
    entries: Vec<BatchEntry>,
    source: Option<batch::Resume>,
    managers: bool,
    via_helper: bool,
}

/// The batch confirmation (what `batch_prepare` returned; the UI sends back only the ids and generation), the "stop after this program" flag, and whether
/// a queue runs (an update install is refused meanwhile).
#[derive(Default)]
struct BatchSlot {
    shown: Mutex<Option<ShownBatch>>,
    active: Mutex<Option<(read_job::Key, BatchControls)>>,
    running: Arc<AtomicBool>,
}

#[derive(Clone, Default)]
struct BatchControls {
    stop: Arc<AtomicBool>,
    after: Arc<AtomicBool>,
}

impl BatchSlot {
    fn controls(&self, read: read_job::Key) -> BatchControls {
        let flags = BatchControls::default();
        *lock(&self.active) = Some((read, flags.clone()));
        flags
    }

    fn stop(&self, read: read_job::Key, after: bool) -> Res<()> {
        let active = lock(&self.active);
        let (_, flags) = active.as_ref().filter(|(key, _)| *key == read && self.running.load(Ordering::SeqCst))
            .ok_or(batch::LIST_CHANGED)?;
        let flag = if after { &flags.after } else { &flags.stop };
        flag.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn confirm(&self, read: read_job::Key, ids: &[String], managers: bool, via_helper: bool, hidden_ok: bool) -> Res<(Vec<BatchEntry>, Option<batch::Resume>)> {
        let mut shown = lock(&self.shown);
        let current = shown.as_ref().filter(|v| v.read == read && v.managers == managers && v.via_helper == via_helper)
            .ok_or(batch::LIST_CHANGED)?;
        if !hidden_ok && current.entries.iter().any(|e| e.launch.is_some() && e.app.as_ref().is_some_and(|a| a.hidden.is_some())) {
            return Err(batch::LIST_CHANGED.into());
        }
        let current = shown.take().ok_or(batch::LIST_CHANGED)?;
        Ok((s(batch::confirmed(Some(current.entries), ids))?, current.source))
    }
}

/// The Windows restore point asked for before the uninstalls that follow (docs/restore-point.md): the record the local route attaches to the operations
/// it begins (the helper keeps its own), and whether a point is being made, which refuses an update install (on the helper route the operations lock is
/// in the helper's process, so `ops::is_busy` alone would miss it).
#[derive(Clone, Default)]
struct PointSlot {
    pending: Arc<Mutex<Option<restore_point::Pending>>>,
    creating: Arc<AtomicBool>,
}

/// Notes the pending restore point on an operation the local route just began. Display only: a failed note never fails the uninstall.
fn attach_point(env: &Env, slot: &Mutex<Option<restore_point::Pending>>, app_id: &str, op: Operation) -> Operation {
    match restore_point::take(&mut lock(slot), app_id, now_ms()) {
        Some(p) => ops::note_restore_point(env, &op.id, &p).unwrap_or(op),
        None => op,
    }
}

/// Clears `BatchSlot::running` however `batch_run` ends.
struct Running(Arc<AtomicBool>);
impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Why the protected store could not be opened in an elevated process (nothing is then changed).
struct StoreError(Option<String>);

/// Where a change to an operation runs: on a store this process may change (with whether it is the protected one), or through the helper.
// An `Env` is large but lives for one command: boxing it would only add noise.
#[allow(clippy::large_enum_variant)]
enum Dest {
    Local(Env, bool),
    Helper,
}

fn dest(own: &Env, other: &Other, op_id: &str) -> Res<Dest> {
    Ok(match s(ops::route(own, other, op_id))? {
        Route::Own => Dest::Local(own.clone(), own.protected),
        Route::Other => Dest::Local(other.env.clone().ok_or("the other store is not available")?, other.protected),
        Route::Helper => Dest::Helper,
    })
}

// ---------- the helper (docs/helper.md) ----------

/// The connection to the helper. The three parts have their own locks: a call holds only `client`, so the UI can read the state meanwhile.
#[derive(Clone)]
struct HelperSlot {
    client: Arc<Mutex<Option<Client>>>,
    state: Arc<Mutex<HelperState>>,
    /// A native run the helper has not recorded yet (it was lost): the next grant sends it.
    // shortcut: lost when the app closes before a new grant; the operation then stays Running, use forced removal.
    pending: Arc<Mutex<Option<(String, NativeRun)>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl HelperSlot {
    fn new(state: HelperState) -> HelperSlot {
        HelperSlot { client: Arc::default(), state: Arc::new(Mutex::new(state)), pending: Arc::default() }
    }

    fn connected(&self) -> bool {
        lock(&self.client).is_some()
    }

    fn blocks_update(&self) -> bool {
        // A grant can be waiting for its pipe. A connected client can also precede the On event.
        let active = matches!(
            *lock(&self.state),
            HelperState::Starting {} | HelperState::On { .. }
        );
        active || self.connected()
    }

    fn set(&self, app: &AppHandle, state: HelperState) -> HelperState {
        *lock(&self.state) = state.clone();
        let _ = app.emit("helper-state", state.clone());
        state
    }

    /// One request. A refusal of the helper is an error text; a broken connection also drops the client and says so.
    fn call(&self, app: &AppHandle, req: &Request) -> Res<Reply> {
        let mut guard = lock(&self.client);
        let Some(client) = guard.as_mut() else { return Err(helper::NEEDED.into()) };
        match client.call(req) {
            Ok(Reply::Error { message }) => Err(message),
            Ok(r) => Ok(r),
            Err(e) => {
                *guard = None;
                drop(guard);
                self.set(app, HelperState::Lost {});
                Err(format!("{}: {e}", helper::LOST))
            }
        }
    }

    fn op(&self, app: &AppHandle, req: &Request) -> Res<Operation> {
        match self.call(app, req)? {
            Reply::Op { op } => Ok(mark(*op, true)),
            other => Err(format!("unexpected answer of the helper: {other:?}")),
        }
    }

    /// Reports the native run to the helper. If the connection is lost meanwhile the run is kept for the next grant.
    fn report_native(&self, app: &AppHandle, op_id: String, run: NativeRun) -> Res<Operation> {
        let r = self.op(app, &Request::Native { op_id: op_id.clone(), run: run.clone() });
        if r.is_err() && !self.connected() {
            *lock(&self.pending) = Some((op_id, run));
        } else {
            *lock(&self.pending) = None;
        }
        r
    }
}

/// Starts the helper and connects to it (blocking: up to 20 s); `helper::launch` does the work and `start_mode` decides how.
fn start_helper(app: &AppHandle, own: &Env, slot: &HelperSlot) -> HelperState {
    if slot.connected() {
        return lock(&slot.state).clone();
    }
    // The location rule is judged by `helper::launch`, which answers with its own `unavailable` state.
    if let Err(st) = helper::start_mode(cfg!(debug_assertions), own.sandbox, elevation::is_elevated(), None) {
        return slot.set(app, st);
    }
    slot.set(app, HelperState::Starting {});
    let version = env!("CARGO_PKG_VERSION");
    let client = match std::env::current_exe().map_err(|e| HelperState::Failed { error: e.to_string() }).and_then(|exe| helper::launch(&exe, own, version)) {
        Ok(c) => c,
        Err(st) => return slot.set(app, st),
    };
    *lock(&slot.client) = Some(client);
    // A native run that could not be reported before is sent first.
    let pending = lock(&slot.pending).take();
    if let Some((op_id, run)) = pending {
        let _ = slot.report_native(app, op_id, run);
    }
    if !slot.connected() {
        return lock(&slot.state).clone(); // lost again while reporting
    }
    slot.set(app, HelperState::On { version: version.into() })
}

#[tauri::command]
fn helper_state(slot: State<HelperSlot>) -> HelperState {
    lock(&slot.state).clone()
}

/// Asks for administrator rights and connects (blocking, off the UI thread).
#[tauri::command]
async fn helper_start(app: AppHandle, env: State<'_, Env>, slot: State<'_, HelperSlot>) -> Res<HelperState> {
    let (env, slot) = (env.inner().clone(), slot.inner().clone());
    blocking(move || Ok(start_helper(&app, &env, &slot))).await
}

/// Gives the rights back: dropping the connection ends the helper process.
#[tauri::command]
async fn helper_stop(app: AppHandle, env: State<'_, Env>, slot: State<'_, HelperSlot>) -> Res<HelperState> {
    let (env, slot) = (env.inner().clone(), slot.inner().clone());
    blocking(move || {
        *lock(&slot.client) = None;
        Ok(slot.set(&app, initial_helper_state(&env)))
    })
    .await
}

/// Off, or why a grant is not offered; a portable copy in a place others can change is `unavailable` with `why: "location"` (docs/portable.md).
fn initial_helper_state(own: &Env) -> HelperState {
    let location = own_location();
    helper::start_mode(cfg!(debug_assertions), own.sandbox, elevation::is_elevated(), location.as_ref()).err().unwrap_or(HelperState::Off {})
}

/// This exe's location when the rule applies to it (a portable copy), else None.
fn own_location() -> Option<portable::Location> {
    std::env::current_exe().ok().and_then(|e| helper::location_of(&e))
}

/// This exe's `portable-data` folder when a marker sits beside it.
fn own_portable() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|e| portable::detect(&e))
}

/// The install trace in progress: the installer the user picked and, once begun, the session (the "before" snapshot).
#[derive(Default)]
struct TraceState {
    picked: Option<PathBuf>,
    session: Option<trace::Session>,
    cancelled: bool,
}

#[derive(Clone, Default)]
struct TraceSlot {
    state: Arc<Mutex<TraceState>>,
    working: Arc<AtomicBool>,
}

/// The worker owns this reservation even if the command awaiting its reply is dropped.
struct TraceWork(TraceSlot);

impl Drop for TraceWork {
    fn drop(&mut self) {
        self.0.working.store(false, Ordering::Release);
    }
}

/// The program file or folder for a forced removal ("remove by path"); the UI never sends a path back. `picked` is what the user chose (a dialog, the
/// finder, or the operation's install folder through `force_from_op`); `checked` is the path `force::check` last answered `Ok` for. A run acts only on a
/// `picked` that equals `checked` (I3, docs/force.md): every writer of `picked` clears `checked`, so a confirmation cannot fire on a path nobody checked.
#[derive(Default)]
struct ForceState {
    picked: Option<PathBuf>,
    checked: Option<PathBuf>,
}

impl ForceState {
    /// A new pick: the earlier check no longer counts.
    fn pick(&mut self, path: PathBuf) {
        self.picked = Some(path);
        self.checked = None;
    }

    /// The answer of a check of `path`: only an `Ok` binds, and only while `path` is still the pick (another pick may have come in while the check ran).
    fn record_check(&mut self, path: &Path, ok: bool) {
        if self.picked.as_deref() == Some(path) {
            self.checked = ok.then(|| path.to_path_buf());
        }
    }

    /// The path a run may act on: the pick, only when it was checked `Ok`. Starting a run uses the check up: a retry checks again.
    fn take_for_run(&mut self) -> Result<PathBuf, &'static str> {
        match (self.picked.clone(), self.checked.take()) {
            (Some(p), Some(c)) if p == c => Ok(p),
            (None, _) => Err("choose a program or a folder first"),
            _ => Err(FORCE_RECHECK),
        }
    }
}

/// Error code of `force_run` when the pick changed or was never checked; `ui/strings.js` has its text.
const FORCE_RECHECK: &str = "FORCE_RECHECK";

struct ForceSlot(Mutex<ForceState>);

impl ForceSlot {
    fn get(&self) -> MutexGuard<'_, ForceState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One signature check of the Startup tab at a time.
#[derive(Clone, Default)]
struct SigSlot(Arc<Mutex<()>>);

/// The last "who references this file" report (docs/who-references.md), kept only for the export; the UI never sends a report back.
// shortcut: one report is kept, a new search replaces it; compare two exports for a before/after.
struct WhoSlot(Mutex<Option<WhoReport>>);

impl WhoSlot {
    fn get(&self) -> MutexGuard<'_, Option<WhoReport>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The "leftovers with no program" search (docs/orphans.md): one pass at a time, a second caller waits for the running pass and gets its result; the
/// cancel flag is the batch `StopFlag` pattern. The last full report is kept for the export only.
#[derive(Clone, Default)]
struct OrphanSlot(Arc<OrphanInner>);

#[derive(Default)]
struct OrphanInner {
    state: Mutex<OrphanState>,
    done: Condvar,
    cancel: AtomicBool,
}

#[derive(Default)]
struct OrphanState {
    running: bool,
    last: Option<uni_core::orphans::OrphanReport>,
}

/// The registry search of the review (docs/mentions.md): one walk at a time, keyed by (operation, plan time); see `mention_slot`.
#[derive(Clone, Default)]
struct MentionSlot(Arc<mention_slot::Slot<ReviewReport>>);

/// The last answer of `lock_holders`: the operation id and the holders shown for it. A close needs the PIDs the modal showed to equal it.
struct HolderSlot(Mutex<Option<(String, Vec<ItemHolders>)>>);

impl HolderSlot {
    fn get(&self) -> MutexGuard<'_, Option<(String, Vec<ItemHolders>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Program icons: the apps of every `list_apps` answer by id (the UI sends only ids), and PNG data URLs by icon file and index
/// (many hidden entries share one); None means no usable icon and the UI keeps the letter tile.
// shortcut: the cache lives for the session, so an updated program shows its old icon until the app restarts; key it by file time if that matters.
#[derive(Default)]
struct Icons {
    list_generation: u64,
    apps: HashMap<String, InstalledApp>,
    urls: HashMap<(PathBuf, i32), Option<String>>,
}

impl Icons {
    fn start_list(&mut self) -> u64 {
        self.list_generation = self.list_generation.wrapping_add(1);
        self.list_generation
    }

    fn remember_list(&mut self, generation: u64, apps: &[InstalledApp]) {
        // A slow refresh cannot overwrite the paths used for the current package sizes and icons.
        // Extend rather than replacing so earlier hidden ids still work.
        if self.list_generation == generation {
            self.apps.extend(apps.iter().map(|a| (a.id.clone(), a.clone())));
        }
    }
}

#[derive(Clone, Default)]
struct IconSlot(Arc<Mutex<Icons>>);

impl IconSlot {
    fn get(&self) -> MutexGuard<'_, Icons> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl TraceSlot {
    fn get(&self) -> MutexGuard<'_, TraceState> {
        lock(&self.state)
    }

    fn reserve(&self) -> Res<TraceWork> {
        let mut state = self.get();
        if self.working.swap(true, Ordering::AcqRel) {
            return Err("a trace is already in progress".into());
        }
        state.cancelled = false;
        Ok(TraceWork(self.clone()))
    }

    fn blocks_update(&self) -> bool {
        let state = self.get();
        self.working.load(Ordering::Acquire) || state.session.is_some()
    }

    fn cancel(&self) {
        *self.get() = TraceState {
            cancelled: true,
            ..Default::default()
        };
    }

    fn publish(&self, session: trace::Session) -> Res<()> {
        let mut state = self.get();
        if state.cancelled {
            return Err("cancelled".into());
        }
        state.session = Some(session);
        Ok(())
    }
}

impl TraceWork {
    async fn run<T: Send + 'static>(
        self,
        f: impl FnOnce(&TraceSlot) -> Res<T> + Send + 'static,
    ) -> Res<T> {
        blocking(move || {
            let work = self;
            if work.0.get().cancelled {
                return Err("cancelled".into());
            }
            f(&work.0)
        })
        .await
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TraceBegun {
    objects: u64,
    ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    read_page: u64,
    version: String,
    elevated: bool,
    sandbox: bool,
    data_dir: PathBuf,
    /// When this boot started (Unix ms), to compare with `continueAfterReboot`.
    boot_ms: u64,
    /// This process works on the protected store (an elevated process on the real system).
    protected: bool,
    /// Where the protected store is (the sandbox's stand-in in sandbox mode).
    protected_dir: Option<PathBuf>,
    /// Why an elevated process could not open the protected store.
    store_error: Option<String>,
    /// The window has a Mica backdrop; the UI then lets its window colour show through.
    backdrop: bool,
    /// The Explorer menu switch (docs/explorer-menu.md).
    menu: MenuInfo,
    /// This copy is portable (a marker beside the exe): where its own window state lives (docs/portable.md).
    portable: Option<PathBuf>,
    /// For a portable copy: whether a grant of rights may start from this place (a Shared, NoAcl, Network or Unknown place refuses it).
    location: Option<portable::Location>,
}

/// The Explorer menu: whether the verb keys are on, whether this window may change them and, if not, why (`debug` or `otherUser`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MenuInfo {
    state: open::MenuState,
    can: bool,
    why: Option<&'static str>,
}

const MENU_OTHER_USER: &str = "MENU_OTHER_USER";

/// The `portable-data` folder of a portable copy (None for an installed one), decided once at start.
#[derive(Clone)]
struct Portable(Option<PathBuf>);

impl Portable {
    fn active(&self) -> bool {
        // Removing the marker cannot change this window's startup mode. A newly placed marker also blocks writes.
        self.0.is_some() || own_portable().is_some()
    }
}

fn menu_exe() -> Res<PathBuf> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(paths::canonical(&exe).unwrap_or(exe))
}

/// Why this window may not change the menu: a portable copy installs nothing (docs/portable.md); a debug build outside a sandbox never writes the real HKCU; a window with administrator rights from another
/// account would write that account's HKCU, which is not the menu the user sees (decision 4: only when the shell's own account is ours).
fn menu_why(env: &Env, portable: &Portable) -> Option<&'static str> {
    if portable.active() {
        return Some("portable");
    }
    if cfg!(debug_assertions) && !env.sandbox {
        return Some("debug");
    }
    if !env.sandbox && elevation::is_elevated() {
        let own = elevation::user_sid().ok();
        if open::shell_user_sid().is_none() || open::shell_user_sid() != own {
            return Some("otherUser");
        }
    }
    None
}

// Compare without loading the on-disk module. Portable copies cannot register it.
static MENU_IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/UninstallerMenu.dll"));

fn menu_info(env: &Env, portable: &Portable) -> Res<MenuInfo> {
    let why = menu_why(env, portable);
    Ok(MenuInfo {
        state: open::menu_state(env, &menu_exe()?, MENU_IMAGE),
        can: why.is_none(),
        why,
    })
}

fn menu_write_guard(env: &Env, portable: &Portable) -> Res<()> {
    match menu_why(env, portable) {
        Some("otherUser") => Err(MENU_OTHER_USER.into()),
        Some("portable") => Err(open::MENU_PORTABLE.into()),
        _ => Ok(()),
    }
}

/// The switch as it is now (read only).
#[tauri::command]
async fn explorer_menu(env: State<'_, Env>, portable: State<'_, Portable>) -> Res<MenuInfo> {
    let env = env.inner().clone();
    let portable = portable.inner().clone();
    blocking(move || menu_info(&env, &portable)).await
}

/// Turns the menu on or off and answers the state read back. The page redraws only from the answer.
#[tauri::command]
async fn explorer_menu_set(
    env: State<'_, Env>,
    portable: State<'_, Portable>,
    on: bool,
) -> Res<MenuInfo> {
    let env = env.inner().clone();
    let portable = portable.inner().clone();
    blocking(move || {
        menu_write_guard(&env, &portable)?;
        s(open::menu_set(&env, &menu_exe()?, on, MENU_IMAGE))?;
        if !env.sandbox {
            use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
            // No item pointers are required for an association change. Never signal Explorer in fixture mode.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        }
        menu_info(&env, &portable)
    })
    .await
}

type Res<T> = Result<T, String>;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn s<T>(r: uni_core::Result<T>) -> Res<T> {
    r.map_err(|e| e.0)
}

#[tauri::command]
fn app_info(reads: State<read_job::Reads>, env: State<Env>, other: State<Other>, err: State<StoreError>, backdrop: State<Backdrop>, portable: State<Portable>) -> AppInfo {
    lab_log("frontend requested app_info");
    let protected_dir = if env.protected { Some(env.data_dir.clone()) } else { other.env.as_ref().filter(|_| other.protected).map(|e| e.data_dir.clone()) };
    AppInfo {
        read_page: reads.new_page(),
        version: env!("CARGO_PKG_VERSION").into(),
        elevated: elevation::is_elevated(),
        sandbox: env.sandbox,
        data_dir: env.data_dir.clone(),
        boot_ms: ops::boot_ms(),
        protected: env.protected,
        protected_dir,
        store_error: err.0.clone(),
        backdrop: backdrop.0.load(Ordering::Relaxed),
        menu: menu_info(&env, &portable).unwrap_or(MenuInfo {
            state: open::MenuState::Other,
            can: false,
            why: None,
        }),
        portable: portable.0.clone(),
        location: own_location(),
    }
}

#[tauri::command]
async fn list_apps(env: State<'_, Env>, icons: State<'_, IconSlot>, reads: State<'_, read_job::Reads>, read: read_job::Key, include_hidden: bool) -> Res<inventory::AppList> {
    let (ticket, generation) = {
        let mut slot = icons.get();
        (reads.list.begin(read)?, slot.start_list())
    };
    let env = env.inner().clone();
    let list = ticket.run(&reads.inventories, move |stop| s(inventory::list_while_current(&env, include_hidden, stop))).await?;
    icons.get().remember_list(generation, &list.apps);
    Ok(list)
}

// Manual inventories belong to this window's store only. The client can name saved summaries,
// never a destination, an installation identity or a candidate. No request goes through the helper.
#[tauri::command]
async fn snapshot_list(env: State<'_, Env>) -> Res<Vec<snapshots::Summary>> {
    let env = env.inner().clone();
    blocking(move || s(snapshots::list(&env))).await
}

#[tauri::command]
async fn snapshot_create(env: State<'_, Env>, reads: State<'_, read_job::Reads>) -> Res<snapshots::Summary> {
    let env = env.inner().clone();
    let permit = reads.inventories.clone().acquire_owned().await.map_err(|_| snapshots::STORAGE)?;
    blocking(move || {
        let _hold = permit;
        s(snapshots::create(&env))
    }).await
}

#[tauri::command]
async fn snapshot_inspect(env: State<'_, Env>, reads: State<'_, read_job::Reads>, before: String, after: Option<String>) -> Res<snapshots::Comparison> {
    let env = env.inner().clone();
    let permit = reads.histories.clone().acquire_owned().await.map_err(|_| snapshots::STORAGE)?;
    blocking(move || {
        let _hold = permit;
        s(snapshots::inspect(&env, &before, after.as_deref()))
    }).await
}

#[tauri::command]
async fn snapshot_remove(env: State<'_, Env>, id: String) -> Res<()> {
    let env = env.inner().clone();
    blocking(move || s(snapshots::remove(&env, &id))).await
}

/// The program's icon as a PNG data URL, or None (the UI keeps the letter tile). Read-only: icon resources are read as data.
#[tauri::command]
async fn app_icon(env: State<'_, Env>, icons: State<'_, IconSlot>, reads: State<'_, read_job::Reads>, read: read_job::Key, id: String) -> Res<Option<String>> {
    let ticket = reads.list.follow(read)?;
    let env = env.inner().clone();
    let icons = icons.inner().clone();
    blocking(move || {
        ticket.check()?;
        let Some(app) = icons.get().apps.get(&id).cloned() else { return Ok(None) };
        if app.package.is_some() {
            // a package's logo: a PNG inside its folder, read as an image only (`msix::logo_png`)
            return Ok(uni_core::msix::logo_png(&app).map(|b| format!("data:image/png;base64,{}", STANDARD.encode(b))));
        }
        let Some(src) = icon::source(&app, &env) else { return Ok(None) };
        if let Some(url) = icons.get().urls.get(&src) {
            return Ok(url.clone());
        }
        let url = icon::extract(&src.0, src.1).map(|b| format!("data:image/png;base64,{}", STANDARD.encode(b)));
        icons.get().urls.insert(src, url.clone());
        Ok(url)
    })
    .await
}

/// The installed size of the listed packages by id (read only, lazy: the UI asks after the list is shown). Unreadable ones are left out.
#[tauri::command]
async fn package_sizes(icons: State<'_, IconSlot>, reads: State<'_, read_job::Reads>, read: read_job::Key, ids: Vec<String>) -> Res<Vec<(String, u64)>> {
    let icons = icons.inner().clone();
    reads.list.follow(read)?.run(&reads.sizes, move |stop| {
        let apps: Vec<InstalledApp> = {
            let icons = icons.get();
            ids.iter().filter_map(|i| icons.apps.get(i)).filter(|a| a.package.is_some()).cloned().collect()
        };
        s(uni_core::msix::sizes_while_current(&apps, stop))
    })
    .await
}

/// The image names of the running processes of a package (empty when none), for the card's "close it first" strip. Read only.
#[tauri::command]
async fn package_running(env: State<'_, Env>, id: String) -> Res<Vec<String>> {
    let env = env.inner().clone();
    blocking(move || {
        let family = uni_core::msix::family_of_id(&id).ok_or_else(|| "not a package".to_string())?.to_string();
        Ok(s(uni_core::msix::running(&env, &family))?.0)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PackageData {
    path: PathBuf,
    size: Option<u64>,
}

/// The package's data folder (`%LOCALAPPDATA%\Packages\<family>`) and its size, when the folder exists (read only).
#[tauri::command]
async fn package_data(env: State<'_, Env>, id: String) -> Res<Option<PackageData>> {
    let env = env.inner().clone();
    blocking(move || {
        let family = uni_core::msix::family_of_id(&id).ok_or_else(|| "not a package".to_string())?.to_string();
        Ok(uni_core::msix::data_folder(&env, &family).filter(|d| paths::look(d) == paths::Look::Dir).map(|path| PackageData { size: uni_core::msix::folder_size(&path), path }))
    })
    .await
}

#[tauri::command]
async fn describe_app(env: State<'_, Env>, id: String) -> Res<AppDetails> {
    let env = env.inner().clone();
    blocking(move || s(ops::describe(&env, &id))).await
}

/// Programs the same traced installer run created, for a program that is still installed (read-only, docs/installed-with.md).
#[tauri::command]
async fn installed_with(env: State<'_, Env>, id: String) -> Res<InstalledWith> {
    let env = env.inner().clone();
    blocking(move || s(installed_with::for_app(&env, &id))).await
}

/// The same after the program's uninstaller ran, by the sources its operation stored.
#[tauri::command]
async fn installed_with_after(env: State<'_, Env>, op_id: String) -> Res<InstalledWith> {
    let env = env.inner().clone();
    blocking(move || s(installed_with::for_op(&env, &op_id))).await
}

/// A friend's install log as a report (roadmap 3l, docs/shared-logs.md): read only, nothing it names is ever offered for removal.
#[tauri::command]
async fn shared_for_app(env: State<'_, Env>, id: String) -> Res<uni_core::shared::SharedView> {
    let env = env.inner().clone();
    blocking(move || s(uni_core::shared::for_app(&env, &id))).await
}

/// The same for the review of an operation, by the program and plan the operation holds.
#[tauri::command]
async fn shared_for_op(env: State<'_, Env>, op_id: String) -> Res<uni_core::shared::SharedView> {
    let env = env.inner().clone();
    blocking(move || s(uni_core::shared::for_op(&env, &op_id))).await
}

/// Asks for a log file (a Rust dialog: the path never comes from JavaScript) and stores it for the program. None when the dialog was cancelled.
#[tauri::command]
async fn shared_import(app: AppHandle, env: State<'_, Env>, app_id: String, replace: bool, title: String, filter: String) -> Res<Option<uni_core::shared::Imported>> {
    let envc = env.inner().clone();
    let start = env.sandbox.then(|| env.data_dir.parent().map(PathBuf::from)).flatten();
    blocking(move || {
        let mut d = app.dialog().file().set_title(title).add_filter(filter, &["json"]);
        if let Some(w) = app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        if let Some(dir) = start {
            d = d.set_directory(dir);
        }
        let Some(file) = d.blocking_pick_file().and_then(|f| f.into_path().ok()) else { return Ok(None) };
        s(uni_core::shared::import(&envc, &file, &app_id, replace)).map(Some)
    })
    .await
}

#[tauri::command]
async fn shared_remove(env: State<'_, Env>, id: String) -> Res<()> {
    let env = env.inner().clone();
    blocking(move || s(uni_core::shared::remove(&env, &id))).await
}

/// What a traced install would put into a shared file, for the per-row checkboxes.
#[tauri::command]
async fn shared_export_preview(env: State<'_, Env>, trace_id: String) -> Res<uni_core::shared::ExportPreview> {
    let env = env.inner().clone();
    blocking(move || s(uni_core::shared::export_preview(&env, &trace_id))).await
}

/// Asks where to save (a Rust dialog; the native dialog asks before it replaces a file) and writes the ticked rows. None when cancelled.
#[tauri::command]
async fn shared_export_save(app: AppHandle, env: State<'_, Env>, trace_id: String, ids: Vec<String>, title: String, filter: String) -> Res<Option<PathBuf>> {
    let envc = env.inner().clone();
    let start = env.sandbox.then(|| env.data_dir.parent().map(PathBuf::from)).flatten();
    blocking(move || {
        let name = s(uni_core::shared::default_name(&envc, &trace_id))?;
        let mut d = app.dialog().file().set_title(title).add_filter(filter, &["json"]).set_file_name(name);
        if let Some(w) = app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        if let Some(dir) = start {
            d = d.set_directory(dir);
        }
        let Some(file) = d.blocking_save_file().and_then(|f| f.into_path().ok()) else { return Ok(None) };
        // the dialog has asked about replacing an existing file
        s(uni_core::shared::export_write(&envc, &trace_id, &ids, &file, true)).map(|()| Some(file))
    })
    .await
}

#[tauri::command]
async fn preview_plan(env: State<'_, Env>, reads: State<'_, read_job::Reads>, read: read_job::Key, id: String) -> Res<Plan> {
    let env = env.inner().clone();
    reads.preview.begin(read)?.run(&reads.previews, move |stop| s(ops::preview_while_current(&env, &id, stop))).await
}

#[tauri::command]
fn preview_cancel(reads: State<read_job::Reads>, read: read_job::Key) {
    reads.preview.cancel(read);
}

/// Re-runs the dry run and writes it to disk (the UI never sends a plan back, so no large ids lose precision in JS).
#[tauri::command]
async fn export_plan(env: State<'_, Env>, id: String) -> Res<PathBuf> {
    let env = env.inner().clone();
    blocking(move || {
        let plan = s(ops::preview(&env, &id))?;
        s(ops::export_plan(&env, &plan))
    })
    .await
}

/// An operation read from the store that holds it (reading needs no rights), and whether that store is the protected one.
fn read_op(own: &Env, other: &Other, op_id: &str) -> Res<(Operation, bool)> {
    s(ops::load_routed(own, other, op_id))
}

/// The whole operation for the result screen (History sends only summaries).
#[tauri::command]
async fn load_op(env: State<'_, Env>, other: State<'_, Other>, op_id: String) -> Res<Operation> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || read_op(&env, &other, &op_id).map(|(o, p)| mark(o, p))).await
}

/// Deletes the operation's backup after the user confirmed it (docs/backups.md); one made with rights goes through the helper.
#[tauri::command]
async fn purge_backup(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, op_id: String) -> Res<Operation> {
    let helper = helper.inner().clone();
    match dest(&env, &other, &op_id)? {
        Dest::Local(env, protected) => blocking(move || s(ops::purge(&env, &op_id)).map(|o| mark(o, protected))).await,
        Dest::Helper => blocking(move || helper.op(&app, &Request::Purge { op_id })).await,
    }
}

/// The start-up sweep (docs/backups.md "Retention"): deletes backups of operations unchanged for the period in the settings in this process's
/// own store only, and nothing at all while another process of this exe runs (a second window, a helper). The protected store is swept by the
/// helper when its session ends (`helper::sweep_at_end`), or here in an elevated window. The other store's settings file is read too: the safer
/// of the two applies.
#[tauri::command]
async fn retention_run(env: State<'_, Env>, other: State<'_, Other>) -> Res<Retained> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || {
        if uni_core::native::other_instance_running(&[]) {
            return Ok(Retained::default());
        }
        s(ops::retention(&env, other.env.as_ref(), uni_core::now_ms()))
    })
    .await
}

/// One store's backup settings as the popover shows them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreSettings {
    protected: bool,
    /// The file's section; None when the file is missing or unreadable (`corrupt` says which).
    stored: Option<settings::Backups>,
    corrupt: Option<settings::Why>,
    /// What this store's sweep uses: the safer of its file and the other store's.
    effective: settings::Backups,
    /// The `changedMs` to send back with a save (0 when there is no readable file).
    seen_ms: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackupView {
    own: StoreSettings,
    other: Option<StoreSettings>,
}

fn backup_view(own: &Env, other: &Other) -> BackupView {
    use settings::Read;
    let (a, b) = (settings::read(own), other.env.as_ref().map(settings::read));
    let one = |protected: bool, r: &Read, other: Option<&Read>| StoreSettings {
        protected,
        stored: if let Read::Ok(v) = r { Some(*v) } else { None },
        corrupt: if let Read::Corrupt(w) = r { Some(*w) } else { None },
        effective: settings::effective(r, other),
        seen_ms: if let Read::Ok(v) = r { v.changed_ms } else { 0 },
    };
    BackupView { own: one(own.protected, &a, b.as_ref()), other: b.as_ref().map(|r| one(other.protected, r, Some(&a))) }
}

/// Where a write of the other store's backup settings runs. The protected store is written only through the helper (this process has no
/// rights to it); the user store is never written by an elevated window (an elevated write into a user-writable folder is a link-redirect
/// primitive), so the user changes it in a window without rights.
// shortcut: an elevated window never writes the user store's settings; upgrade: a sync at the next normal start.
fn settings_dest(other: &Other) -> Res<Dest> {
    match (&other.env, other.protected) {
        (None, _) => Err("the other store is not available".into()),
        (Some(_), true) => Ok(Dest::Helper),
        (Some(_), false) => Err(ops::ELEVATED_USER_STORE.into()),
    }
}

/// Both stores' backup settings (read only).
#[tauri::command]
async fn backup_settings(env: State<'_, Env>, other: State<'_, Other>) -> Res<BackupView> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || Ok(backup_view(&env, &other))).await
}

/// Saves one store's backup settings (docs/backups.md "Settings file"): this window's own store directly, the other (protected) store through
/// the helper. The UI reloads `backup_settings` after every call, success or error.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn backup_settings_set(
    app: AppHandle,
    env: State<'_, Env>,
    other: State<'_, Other>,
    helper: State<'_, HelperSlot>,
    store: settings::Store,
    seen_ms: u64,
    auto_delete: bool,
    days: u32,
    confirmed: bool,
) -> Res<BackupView> {
    let (env, other, helper) = (env.inner().clone(), other.inner().clone(), helper.inner().clone());
    blocking(move || {
        match store {
            settings::Store::Own => drop(s(settings::set(&env, seen_ms, auto_delete, days, confirmed))?),
            settings::Store::Other => match settings_dest(&other)? {
                Dest::Helper => match helper.call(&app, &Request::SetBackupSettings { seen_ms, auto_delete, days, confirmed })? {
                    Reply::Settings { .. } => {}
                    unexpected => return Err(format!("unexpected answer of the helper: {unexpected:?}")),
                },
                Dest::Local(..) => unreachable!("settings_dest never answers Local"),
            },
        }
        Ok(backup_view(&env, &other))
    })
    .await
}

/// The start-up sweep of unsettled package removals (docs/store-apps.md, 8.4): works out, from Windows' own state, what a crashed or abandoned
/// removal did, and puts kept data back when the app is still installed. Own store only; an operation another process holds is skipped.
// shortcut: the start-up sweep works on this process's own store only; a protected unsettled operation waits until the helper is connected and the card is opened (`package_reconcile`), its data safe in the backup; upgrade: a sweep through the helper when it connects.
#[tauri::command]
async fn packages_reconcile(env: State<'_, Env>) -> Res<Vec<OpSummary>> {
    let env = env.inner().clone();
    // the provision operations of the protected store (an elevated window or the sandbox) are settled by the same sweep
    blocking(move || {
        let mut out = s(ops::reconcile_all(&env))?;
        if env.protected || env.sandbox {
            out.extend(ops::reconcile_provision_all(&env).unwrap_or_default());
        }
        Ok(out)
    })
    .await
}

/// Works out one unsettled package operation now (the "check now" button), in its own store.
#[tauri::command]
async fn package_reconcile(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, op_id: String) -> Res<Operation> {
    let helper = helper.inner().clone();
    match dest(&env, &other, &op_id)? {
        Dest::Local(env, protected) => blocking(move || s(ops::reconcile_package(&env, &op_id)).map(|o| mark(o, protected))).await,
        Dest::Helper => blocking(move || helper.op(&app, &Request::Reconcile { op_id })).await,
    }
}

/// Registers a removed package again while Windows still stores it; the kept data comes back by swap when asked (D10, level 1).
#[tauri::command]
async fn package_reinstall(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, op_id: String, with_data: bool) -> Res<Operation> {
    let helper = helper.inner().clone();
    match dest(&env, &other, &op_id)? {
        Dest::Local(env, protected) => blocking(move || s(ops::reinstall_package(&env, &op_id, with_data)).map(|o| mark(o, protected))).await,
        Dest::Helper => blocking(move || helper.op(&app, &Request::Reinstall { op_id, with_data })).await,
    }
}

/// What the reinstall dialog shows, read only (the live registration is read with this process's own rights).
#[tauri::command]
async fn reinstall_options(env: State<'_, Env>, other: State<'_, Other>, op_id: String) -> Res<ops::ReinstallOptions> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || {
        let op = read_op(&env, &other, &op_id)?.0;
        s(ops::reinstall_options(&env, &op))
    })
    .await
}

/// Where a provision call runs (docs/provisioned.md): in this process when it holds the protected store (an elevated window) or is the sandbox, through the helper when it is
/// connected, nowhere otherwise: a real-system provision operation exists only in the protected store.
#[derive(Debug, PartialEq)]
enum ProvRoute {
    Local,
    Helper,
    Needed,
}

fn prov_route(protected: bool, helper_connected: bool) -> ProvRoute {
    if protected {
        ProvRoute::Local
    } else if helper_connected {
        ProvRoute::Helper
    } else {
        ProvRoute::Needed
    }
}

/// What the "do not install for new users" dialog needs: the registry facts without rights, and with the helper (or an elevated window) who has the package,
/// Windows' own list and the blocks. The names in the answer are never stored.
#[tauri::command]
async fn provision_info(app: AppHandle, env: State<'_, Env>, helper: State<'_, HelperSlot>, app_id: String) -> Res<ProvisionFacts> {
    let (env, helper) = (env.inner().clone(), helper.inner().clone());
    blocking(move || match prov_route(env.protected || env.sandbox, helper.connected()) {
        ProvRoute::Local => s(ops::provision_facts(&env, &app_id, true)),
        ProvRoute::Helper => match helper.call(&app, &Request::ProvisionInfo { app_id })? {
            Reply::Provision { facts } => Ok(*facts),
            other => Err(format!("unexpected answer of the helper: {other:?}")),
        },
        ProvRoute::Needed => s(ops::provision_facts(&env, &app_id, false)),
    })
    .await
}

/// Stops Windows from installing the package for new users, for the operation this call creates in the protected store.
#[tauri::command]
async fn deprovision(app: AppHandle, env: State<'_, Env>, helper: State<'_, HelperSlot>, app_id: String, full_name: String, hidden_ok: bool, loss_ok: bool) -> Res<Operation> {
    let (env, helper) = (env.inner().clone(), helper.inner().clone());
    blocking(move || match prov_route(env.protected || env.sandbox, helper.connected()) {
        ProvRoute::Local => {
            let progress = app.clone();
            let opts = RunOptions {
                timeout: ops::PROV_TIMEOUT,
                on_progress: Some(Box::new(move |p| {
                    let _ = progress.emit("package-progress", p);
                })),
                ..Default::default()
            };
            s(ops::deprovision(&env, &app_id, &full_name, hidden_ok, loss_ok, &opts)).map(|o| mark(o, env.protected))
        }
        ProvRoute::Helper => helper.op(&app, &Request::Deprovision { app_id, full_name, hidden_ok, loss_ok }),
        ProvRoute::Needed => Err(helper::NEEDED.into()),
    })
    .await
}

/// The undo: Windows installs the package for new users again (docs/provisioned.md).
#[tauri::command]
async fn reprovision(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, op_id: String) -> Res<Operation> {
    let helper = helper.inner().clone();
    match dest(&env, &other, &op_id)? {
        Dest::Local(env, protected) => blocking(move || s(ops::reprovision(&env, &op_id, &RunOptions { timeout: ops::PROV_TIMEOUT, ..Default::default() })).map(|o| mark(o, protected))).await,
        Dest::Helper => blocking(move || helper.op(&app, &Request::Reprovision { op_id })).await,
    }
}

/// Works out an unknown outcome of a provision operation now ("check again").
#[tauri::command]
async fn provision_reconcile(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, op_id: String) -> Res<Operation> {
    let helper = helper.inner().clone();
    match dest(&env, &other, &op_id)? {
        Dest::Local(env, protected) => blocking(move || s(ops::reconcile_provision(&env, &op_id)).map(|o| mark(o, protected))).await,
        Dest::Helper => blocking(move || helper.op(&app, &Request::Reconcile { op_id })).await,
    }
}

/// What the result screen and History need to offer the undo, read live without rights.
#[tauri::command]
async fn provision_options(env: State<'_, Env>, other: State<'_, Other>, op_id: String) -> Res<ProvisionOptions> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || {
        let op = read_op(&env, &other, &op_id)?.0;
        s(ops::provision_options(&env, &op))
    })
    .await
}

/// The folder a removed package's mutable location left behind (report only: Uninstaller never touches it), or None.
#[tauri::command]
async fn package_left(env: State<'_, Env>, other: State<'_, Other>, op_id: String) -> Res<Option<PathBuf>> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || Ok(read_op(&env, &other, &op_id)?.0.app.package.and_then(|p| p.mutable_path).filter(|p| paths::look(p) == paths::Look::Dir))).await
}

/// Opens the Store page of a Store-signed package. The URI is built here from the operation's validated family name, never taken from the page.
#[tauri::command]
async fn open_store_page(env: State<'_, Env>, other: State<'_, Other>, op_id: String) -> Res<()> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || {
        let op = read_op(&env, &other, &op_id)?.0;
        let uri = op.app.package.as_ref().and_then(uni_core::msix::store_uri).ok_or("this app has no Store page")?;
        std::process::Command::new("explorer.exe").arg(uri).spawn().map(|_| ()).map_err(|e| e.to_string())
    })
    .await
}

/// The report is written into this process's own store; an operation of the other store is read first (reading needs no rights).
#[tauri::command]
async fn export_report(env: State<'_, Env>, other: State<'_, Other>, op_id: String) -> Res<PathBuf> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || {
        let (mut op, protected) = read_op(&env, &other, &op_id)?;
        op.protected = protected;
        s(ops::export_op(&env, op))
    }).await
}

/// The program list the page built (CSV or HTML), written into this process's own `reports\`.
#[tauri::command]
async fn export_list(env: State<'_, Env>, format: String, text: String) -> Res<PathBuf> {
    let env = env.inner().clone();
    blocking(move || s(ops::export_list(&env, &format, &text))).await
}

/// What the restore point box shows before anything is asked: policy and interval, from the registry only (no rights).
#[tauri::command]
fn restore_point_status() -> restore_point::PointStatus {
    restore_point::status()
}

/// Makes the Windows restore point for the programs about to be uninstalled (the dialog or the batch confirmation, before the first `begin`). The route is
/// the one `uninstall` takes: through the helper when it is connected (it keeps the record for its own `Begin`s), otherwise here (an elevated process on the
/// protected store; the sandbox's fake; without rights the core answers `needsRights`). The wait is bounded (`restore_point::POINT_WAIT`).
#[tauri::command]
async fn restore_point_create(app: AppHandle, env: State<'_, Env>, helper: State<'_, HelperSlot>, points: State<'_, PointSlot>, ids: Vec<String>) -> Res<RestorePoint> {
    if points.creating.swap(true, Ordering::SeqCst) {
        return Err("a restore point is already being made".into());
    }
    let creating = Running(points.creating.clone());
    let (env, helper, pending) = (env.inner().clone(), helper.inner().clone(), points.pending.clone());
    blocking(move || {
        let _creating = creating;
        if helper.connected() {
            return match helper.call(&app, &Request::RestorePoint { app_ids: ids })? {
                Reply::Point { point } => Ok(point),
                other => Err(format!("unexpected answer of the helper: {other:?}")),
            };
        }
        let point = s(restore_point::create(&env, &ids, restore_point::POINT_WAIT))?;
        *lock(&pending) = Some(restore_point::Pending::new(ids, point.clone(), now_ms()));
        Ok(point)
    })
    .await
}

/// begin + run_native in one blocking call; progress goes out as `native-progress` events. `quiet` is the command without windows the dialog showed
/// (None: the program's own windows); after `begin` it must be exactly the one the operation stored, else nothing runs (docs/quiet.md). `via` is the
/// package manager command the dialog showed (docs/package-managers.md): required for a manager-only program, and it makes the run go through the
/// manager for a program with its own uninstaller; it too must be the stored one.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn uninstall(app: AppHandle, env: State<'_, Env>, stop: State<'_, StopFlag>, helper: State<'_, HelperSlot>, points: State<'_, PointSlot>, id: String, hidden_ok: bool, keep_data: Option<bool>, quiet: Option<String>, via: Option<String>) -> Res<Operation> {
    let env = env.inner().clone();
    let protected = env.protected;
    let helper = helper.inner().clone();
    let pending = points.pending.clone();
    let flag = stop.0.clone();
    blocking(move || {
        let _native = s(batch::reserve(&env))?;
        flag.store(false, Ordering::SeqCst);
        let progress = app.clone();
        let opts = RunOptions {
            stop: flag,
            on_poll: Some(Box::new(move |p| {
                let _ = progress.emit("native-progress", p.to_vec());
            })),
            quiet: quiet.is_some(),
            via_manager: via.is_some(),
            keep_data: keep_data.unwrap_or(true),
            // the percent Windows reports while it removes a package (local route only; the helper's answer comes at the end)
            on_progress: Some(Box::new({
                let app = app.clone();
                move |p| {
                    let _ = app.emit("package-progress", p);
                }
            })),
            ..Default::default()
        };
        if helper.connected() {
            // The operation lives in the protected store, so the helper creates it; the uninstaller runs here, unelevated, and its result goes back.
            let op = helper.op(&app, &Request::Begin { app_id: id, hidden_ok })?;
            // A package is removed by the helper itself, in one request that also moves its data aside (docs/store-apps.md, D11).
            if uni_core::ops::is_package_op(&op) {
                return helper.op(&app, &Request::RemovePackage { op_id: op.id, keep_data: opts.keep_data });
            }
            s(shown_checks(&op, &quiet, &via))?;
            let run = s(ops::run_launch_op(&env, &op, &opts))?;
            return helper.report_native(&app, op.id, run);
        }
        let op = attach_point(&env, &pending, &id, s(ops::begin(&env, &id, hidden_ok))?);
        s(shown_checks(&op, &quiet, &via))?;
        s(ops::run_confirmed_native(&env, &op, &opts)).map(|o| mark(o, protected))
    })
    .await
}

/// A leftovers-only operation for a program whose uninstaller file is gone (docs/force.md): nothing is run, the core judges the verdict again and compares it with
/// `shown`, the path the dialog showed. A machine-wide entry goes through the helper when it is connected (the operation then lives in the protected store); a
/// per-user entry is the user store's. The window goes on with `scan` as after any run.
#[tauri::command]
async fn leftovers_only(app: AppHandle, env: State<'_, Env>, helper: State<'_, HelperSlot>, id: String, hidden_ok: bool, shown: String) -> Res<Operation> {
    let env = env.inner().clone();
    let protected = env.protected;
    let helper = helper.inner().clone();
    blocking(move || {
        let shown = PathBuf::from(shown);
        let machine = ops::describe(&env, &id).is_ok_and(|d| d.app.sources.iter().any(|x| x.hive == Hive::Hklm));
        if helper.connected() && machine {
            return helper.op(&app, &Request::BeginLeftovers { app_id: id, hidden_ok, shown });
        }
        s(ops::begin_leftovers(&env, &id, hidden_ok, &shown)).map(|o| mark(o, protected))
    })
    .await
}

/// The programs whose uninstaller file is gone, `(id, path)`, for the list marker (read only, lazy: the UI asks after the list is shown).
#[tauri::command]
async fn dead_entries(env: State<'_, Env>, reads: State<'_, read_job::Reads>, read: read_job::Key) -> Res<Vec<(String, String)>> {
    let env = env.inner().clone();
    reads.list.follow(read)?.run(&reads.markers, move |stop| {
        // This verdict needs all registry programs, including hidden entries. Never substitute visible rows.
        let all = s(inventory::list_programs(&env, true))?;
        if stop.load(Ordering::Relaxed) { return Err("READ_CANCELLED".into()); }
        Ok(ops::uninstallers_gone(&env, &all).into_iter().map(|(id, p)| (id, p.display().to_string())).collect())
    })
    .await
}

/// What the dialog showed must be what the operation stored: the quiet command, and the package manager command (always for a manager-only program,
/// never silently the program's own uninstaller instead).
fn shown_checks(op: &Operation, quiet: &Option<String>, via: &Option<String>) -> uni_core::Result<()> {
    if let Some(shown) = quiet {
        ops::quiet_shown(op, shown)?;
    }
    if via.is_some() || ops::is_manager_launch(&op.launch) {
        uni_core::manager::shown(op, via.as_deref().unwrap_or(""))?;
    }
    Ok(())
}

/// The image names of the programs running from a program's folder, for the dialog's "close it first" line and its re-check (read-only; docs/quiet.md).
#[tauri::command]
async fn quiet_running(env: State<'_, Env>, id: String) -> Res<Vec<String>> {
    let env = env.inner().clone();
    blocking(move || s(ops::quiet_running_for(&env, &id))).await
}

#[tauri::command]
fn stop_waiting(stop: State<StopFlag>) {
    stop.0.store(true, Ordering::SeqCst);
}

/// Describes the ticked programs for the confirmation screen and remembers what was shown (read-only).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn batch_prepare(env: State<'_, Env>, other: State<'_, Other>, slot: State<'_, BatchSlot>, helper: State<'_, HelperSlot>, reads: State<'_, read_job::Reads>, read: read_job::Key, ids: Vec<String>, managers: Option<bool>, resume: Option<String>) -> Res<Vec<BatchEntry>> {
    if slot.running.load(Ordering::SeqCst) {
        return Err(batch::RUNNING.into());
    }
    let flag = reads.batch.begin(read)?;
    let env = env.inner().clone();
    let managers = managers.unwrap_or(false);
    let via_helper = helper.connected();
    let other = other.inner().clone();
    let (source, entries) = flag.clone().run(&reads.inventories, move |_| match resume {
        Some(id) => s(batch::prepare_remaining(&env, &other, &id, &ids, managers)).map(|(r, e)| (Some(r), e)),
        None => Ok((None, batch::prepare(&env, &ids, managers))),
    }).await?;
    let mut shown = lock(&slot.shown);
    flag.check()?;
    if via_helper != helper.connected() {
        return Err(batch::LIST_CHANGED.into());
    }
    *shown = Some(ShownBatch { read, entries: entries.clone(), managers, via_helper, source });
    Ok(entries)
}

/// The confirmed queue: each program's `begin` and uninstaller one after another (`batch::run`); progress goes out as `batch-progress` and
/// the uninstaller's observed states as `batch-wait`. Only the ids and generation come back from the UI, never commands.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn batch_run(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, points: State<'_, PointSlot>, slot: State<'_, BatchSlot>, reads: State<'_, read_job::Reads>, read: read_job::Key, ids: Vec<String>, hidden_ok: bool, keep_data: Option<bool>, quiet: Option<bool>, managers: Option<bool>) -> Res<Batch> {
    if slot.running.swap(true, Ordering::SeqCst) {
        return Err(batch::RUNNING.into());
    }
    let running = Running(slot.running.clone());
    let managers = managers.unwrap_or(false);
    let via_helper = helper.connected();
    reads.batch.follow(read).map_err(|_| batch::LIST_CHANGED)?;
    let (entries, source) = slot.confirm(read, &ids, managers, via_helper, hidden_ok)?;
    let other = other.inner().clone();
    let env = env.inner().clone();
    let protected = env.protected;
    let helper = helper.inner().clone();
    let pending = points.pending.clone();
    let BatchControls { stop: flag, after: stop_after } = slot.controls(read);
    blocking(move || {
        let _running = running;
        use batch_progress::{Phase, Reporter};
        let mut opts = RunOptions {
            stop: flag.clone(),
            // a package of the queue keeps its data unless the confirmation said otherwise
            keep_data: keep_data.unwrap_or(true),
            ..Default::default()
        };
        let quiet = quiet.unwrap_or(false);
        let mut b = s(match source {
            Some(source) => batch::continue_from(&env, &other, source, &entries, quiet, managers),
            None => batch::create(&env, &entries, quiet, managers),
        })?;
        let begin = |it: &BatchItem| {
            Reporter::new(&app, read, it).phase(Phase::Preparing);
            if via_helper {
                helper.op(&app, &Request::Begin { app_id: it.app_id.clone(), hidden_ok }).map_err(uni_core::Error)
            } else {
                ops::begin(&env, &it.app_id, hidden_ok).map(|o| mark(attach_point(&env, &pending, &it.app_id, o), protected))
            }
        };
        let native = |it: &BatchItem, op: &Operation| {
            // a quiet queue runs the quiet command of the items that have one; the others show their own window; a manager item runs the manager's command
            opts.quiet = quiet && !it.via_manager && op.launch.quiet.is_some();
            opts.via_manager = it.via_manager;
            if via_helper && !helper.connected() {
                return Err(uni_core::Error(helper::LOST.into()));
            }
            let reporter = Reporter::new(&app, read, it);
            reporter.watch(&mut opts, op);
            if via_helper && ops::is_package_op(op) {
                // a package is removed by the helper itself, in one request (docs/store-apps.md, D11)
                helper.op(&app, &Request::RemovePackage { op_id: op.id.clone(), keep_data: opts.keep_data }).map_err(uni_core::Error)
            } else if via_helper {
                let run = ops::run_launch_op(&env, op, &opts)?;
                reporter.phase(Phase::Recording);
                helper.report_native(&app, op.id.clone(), run).map_err(uni_core::Error)
            } else {
                ops::run_confirmed_native(&env, op, &opts).map(|o| mark(o, protected))
            }
        };
        let progress = |b: &Batch, current: Option<usize>| batch_progress::advance(&app, read, b, current);
        s(batch::run(&env, &mut b, &flag, &stop_after, begin, native, progress))?;
        Ok(b)
    })
    .await
}

#[tauri::command]
fn batch_stop_after(slot: State<BatchSlot>, read: read_job::Key) -> Res<()> {
    slot.stop(read, true)
}

#[tauri::command]
fn batch_stop_wait(slot: State<BatchSlot>, read: read_job::Key) -> Res<()> {
    slot.stop(read, false)
}

/// winget's data for the program list: the installed version, its id and the upgrade it offers, per program id (docs/package-managers.md). Read-only;
/// refused in an elevated window. The error is a code the UI maps ("WINGET_MISSING", "WINGET_TOO_OLD", "WINGET_FAILED", `MANAGER_NO_ELEVATED_WINGET`,
/// `UPGRADE_BUSY`).
#[tauri::command]
async fn winget_info(env: State<'_, Env>) -> Res<uni_core::manager::winget::WingetInfo> {
    let env = env.inner().clone();
    blocking(move || uni_core::manager::winget::read(&env).map_err(|e| e.code())).await
}

/// Whether the list reads winget at start (`winget.autoRead`, off by default), and the write of it. The user's own store's file.
#[tauri::command]
fn winget_auto(env: State<Env>) -> bool {
    settings::winget_auto(&env)
}

#[tauri::command]
fn winget_auto_set(env: State<Env>, on: bool) -> Res<()> {
    s(settings::set_winget_auto(&env, on))
}

/// One winget upgrade of exactly what the dialog showed (`from` -> `to`); `uni_core::manager::winget::upgrade` re-reads and refuses a change. It runs
/// here, in this unelevated process, never in the helper; nothing is killed.
#[tauri::command]
async fn winget_upgrade(app: AppHandle, env: State<'_, Env>, stop: State<'_, StopFlag>, app_id: String, winget_id: String, from: String, to: String) -> Res<Upgrade> {
    let env = env.inner().clone();
    let flag = stop.0.clone();
    flag.store(false, Ordering::SeqCst);
    blocking(move || {
        let opts = RunOptions {
            stop: flag,
            on_poll: Some(Box::new(move |p| {
                let _ = app.emit("native-progress", p.to_vec());
            })),
            ..Default::default()
        };
        s(uni_core::manager::winget::upgrade(&env, &app_id, &winget_id, &from, &to, &opts))
    })
    .await
}

/// One upgrade record of History (its output and exit code).
#[tauri::command]
async fn upgrade_record(env: State<'_, Env>, id: String) -> Res<Upgrade> {
    let env = env.inner().clone();
    blocking(move || s(uni_core::manager::winget::load_upgrade(&env, &id))).await
}

/// Interrupted and stopped records in the current store. Nothing is resumed automatically.
#[tauri::command]
async fn batch_interrupted(env: State<'_, Env>, slot: State<'_, BatchSlot>) -> Res<Vec<Batch>> {
    if slot.running.load(Ordering::SeqCst) {
        return Ok(vec![]);
    }
    let env = env.inner().clone();
    blocking(move || s(batch::interrupted(&env))).await
}

#[tauri::command]
async fn batch_close(env: State<'_, Env>, id: String) -> Res<Batch> {
    let env = env.inner().clone();
    blocking(move || s(batch::close(&env, &id))).await
}

#[tauri::command]
async fn batch_summary(env: State<'_, Env>, other: State<'_, Other>, id: String) -> Res<batch::Summary> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || s(batch::summary(&env, &other, &id))).await
}

#[tauri::command]
async fn batch_operation(env: State<'_, Env>, other: State<'_, Other>, id: String, op_id: String) -> Res<Operation> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || s(batch::operation(&env, &other, &id, &op_id)).map(|(o, p)| mark(o, p))).await
}

/// Display-only data. Neither the persisted operation nor the helper's protocol contains these fields.
#[derive(Serialize)]
struct ReviewReply {
    #[serde(flatten)]
    op: Operation,
    liftable: Vec<String>,
    changes: Option<uni_core::review::Changes>,
}

#[tauri::command]
async fn scan_leftovers(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, op_id: String, previous_ms: Option<u64>) -> Res<ReviewReply> {
    let dest = dest(&env, &other, &op_id)?;
    let (own, other) = (env.inner().clone(), other.inner().clone());
    let helper = helper.inner().clone();
    blocking(move || {
        // Only an explicit rescan asks to compare. A missing or superseded snapshot cannot describe what the user saw.
        let before = previous_ms.and_then(|ms| read_op(&own, &other, &op_id).ok()?.0.plan.filter(|p| p.created_ms == ms));
        let op = match dest {
            Dest::Local(env, protected) => mark(s(ops::scan_leftovers(&env, &op_id))?, protected),
            Dest::Helper => helper.op(&app, &Request::Scan { op_id })?,
        };
        let liftable = uni_core::review::liftable(&op);
        let changes = before.as_ref().zip(op.plan.as_ref()).and_then(|(a, b)| uni_core::review::compare(a, b));
        Ok(ReviewReply { op, liftable, changes })
    }).await
}

/// `plan_ms` is the creation time of the plan the user saw: a plan that was replaced in the meantime is refused. `unblock` is the blocked rows the user
/// lifted by hand (a subset of `ids`); the core refuses what may never be lifted.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // a Tauri command takes its state and its arguments flat
async fn apply(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, op_id: String, ids: Vec<String>, plan_ms: u64, unblock: Option<Vec<String>>) -> Res<Operation> {
    let helper = helper.inner().clone();
    let unblock = unblock.unwrap_or_default();
    match dest(&env, &other, &op_id)? {
        Dest::Local(env, protected) => blocking(move || s(ops::apply_lifting(&env, &op_id, plan_ms, &ids, &unblock)).map(|o| mark(o, protected))).await,
        Dest::Helper => blocking(move || helper.op(&app, &Request::Apply { op_id, plan_ms, ids, unblock })).await,
    }
}

/// Who holds the files of the locked items (read-only). The answer is kept: a close acts only on what was shown.
#[tauri::command]
async fn lock_holders(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, slot: State<'_, HolderSlot>, op_id: String) -> Res<Vec<ItemHolders>> {
    let helper = helper.inner().clone();
    let (env, id) = match dest(&env, &other, &op_id)? {
        Dest::Local(env, _) => (env, op_id.clone()),
        // The helper looks at the holders itself (it sees elevated ones) and keeps the list it showed: the GUI's slot is not used.
        Dest::Helper => {
            return blocking(move || match helper.call(&app, &Request::Holders { op_id })? {
                Reply::Holders { items } => Ok(items),
                other => Err(format!("unexpected answer of the helper: {other:?}")),
            })
            .await;
        }
    };
    let list = blocking(move || s(ops::lock_holders(&env, &id))).await?;
    *slot.get() = Some((op_id, list.clone()));
    Ok(list)
}

/// Closes the programs the modal listed and retries. The stored list is consumed: after a close the holders are looked up again.
#[tauri::command]
async fn close_and_retry(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, slot: State<'_, HolderSlot>, op_id: String, pids: Vec<u32>) -> Res<Closed> {
    let helper = helper.inner().clone();
    let (env, protected) = match dest(&env, &other, &op_id)? {
        Dest::Local(env, protected) => (env, protected),
        Dest::Helper => {
            return blocking(move || match helper.call(&app, &Request::CloseRetry { op_id, pids })? {
                Reply::Closed { closed } => {
                    let mut c = *closed;
                    c.op = mark(c.op, true);
                    Ok(c)
                }
                other => Err(format!("unexpected answer of the helper: {other:?}")),
            })
            .await;
        }
    };
    let confirmed = s(ops::confirmed_holders(slot.get().take(), &op_id, pids))?;
    blocking(move || {
        let mut c = s(ops::close_and_retry(&env, &op_id, &confirmed))?;
        c.op = mark(c.op, protected);
        Ok(c)
    })
    .await
}

#[tauri::command]
async fn remind_after_reboot(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, op_id: String, on: bool) -> Res<Operation> {
    let helper = helper.inner().clone();
    match dest(&env, &other, &op_id)? {
        Dest::Local(env, protected) => blocking(move || s(ops::remind_after_reboot(&env, &op_id, on)).map(|o| mark(o, protected))).await,
        Dest::Helper => blocking(move || helper.op(&app, &Request::Remind { op_id, on })).await,
    }
}

/// Operations of both stores that were waiting for a restart which has happened since.
#[tauri::command]
async fn reboot_continuations(env: State<'_, Env>, other: State<'_, Other>) -> Res<Vec<Operation>> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || {
        let mut all: Vec<Operation> = s(ops::reboot_continuations(&env))?.into_iter().map(|o| mark(o, env.protected)).collect();
        if let Some(e) = &other.env {
            all.extend(s(ops::reboot_continuations(e))?.into_iter().map(|o| mark(o, other.protected)));
        }
        Ok(all)
    })
    .await
}

/// Restores the items the user chose, each bound to the record it was shown with (the GUI never sends an unbound restore: "restore all" is
/// every restorable item, chosen).
#[tauri::command]
async fn restore(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>, op_id: String, protected: bool, items: Vec<SeenItem>) -> Res<Operation> {
    let helper = helper.inner().clone();
    match dest(&env, &other, &op_id)? {
        Dest::Local(env, actual) if actual == protected => blocking(move || s(ops::restore_items(&env, &op_id, &items)).map(|o| mark(o, protected))).await,
        Dest::Helper if protected => blocking(move || helper.op(&app, &Request::RestoreItems { op_id, items })).await,
        _ => Err(ops::RESTORE_CHANGED.into()),
    }
}

/// What restoring the chosen items drags along (the dialog's list). Read only: it reads the store that holds the operation and whether the
/// folders and keys exist now, needs no rights and never goes through the helper; `restore` checks the same again where it writes.
#[tauri::command]
async fn restore_check(
    env: State<'_, Env>, other: State<'_, Other>, helper: State<'_, HelperSlot>,
    op_id: String, protected: bool, items: Vec<SeenItem>,
) -> Res<ops::restore_check::Check> {
    let (env, other, connected) = (env.inner().clone(), other.inner().clone(), helper.connected());
    blocking(move || s(ops::restore_check::routed(&env, &other, &op_id, protected, &items, connected))).await
}

/// Both stores, newest first; an operation of the protected store carries `protected`.
#[tauri::command]
async fn history(env: State<'_, Env>, other: State<'_, Other>, reads: State<'_, read_job::Reads>, read: read_job::Key) -> Res<Vec<HistoryEntry>> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    reads.history.begin(read)?.run(&reads.histories, move |stop| s(ops::combined_history_while_current(&env, &other, stop))).await
}

/// The raw command line for `explorer.exe`. Trust boundary: the path comes from the registry or the disk and goes into a raw command line
/// (Explorer starts what it is given), so a quote, a control character or a path that is not local is refused. Trailing backslashes are
/// dropped, so one never stands right before the closing quote.
fn explorer_arg(path: &str, exists: bool) -> Res<String> {
    if path.contains('"') || path.chars().any(|c| (c as u32) < 0x20) || !paths::is_local_abs(Path::new(path)) {
        return Err("invalid path".into());
    }
    let trimmed = path.trim_end_matches('\\');
    let path = if trimmed.len() > 2 { trimmed } else { path };
    // Only a drive root still ends with a backslash: it has no space, so it goes unquoted.
    let quote = |s: &str| if s.ends_with('\\') { s.to_string() } else { format!(r#""{s}""#) };
    Ok(if exists { format!("/select,{}", quote(path)) } else { quote(&Path::new(path).parent().map_or(path.to_string(), |x| x.display().to_string())) })
}

#[tauri::command]
fn open_in_explorer(path: String) -> Res<()> {
    let arg = explorer_arg(&path, paths::present(Path::new(&path)))?;
    std::process::Command::new("explorer.exe").raw_arg(arg).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Asks for the installer to trace. Runs on a worker thread (the dialog blocks); the path stays here, so the UI never sends one back.
/// In sandbox mode the dialog offers only `.cmd` and `.bat` files and starts in the sandbox's `installers` folder.
#[tauri::command]
async fn pick_installer(app: AppHandle, env: State<'_, Env>, slot: State<'_, TraceSlot>, title: String, filter: String) -> Res<Option<PathBuf>> {
    let sandbox_dir = env.sandbox.then(|| env.data_dir.parent().map(|r| r.join("installers"))).flatten();
    let exts: &'static [&'static str] = if env.sandbox { &["cmd", "bat"] } else { &["exe", "msi"] };
    let picked = blocking(move || {
        let mut d = app.dialog().file().set_title(title).add_filter(filter, exts);
        if let Some(w) = app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        if let Some(dir) = sandbox_dir {
            d = d.set_directory(dir);
        }
        Ok(d.blocking_pick_file().and_then(|f| f.into_path().ok()))
    })
    .await?;
    let mut st = slot.get();
    if picked.is_some() {
        st.picked = picked; // Cancel keeps the earlier pick
    }
    Ok(st.picked.clone())
}

/// Asks for the program (or its folder) to remove by path. Runs on a worker thread (the dialog blocks). Returns the new pick, or None
/// when the dialog was cancelled (the earlier pick stays in the slot). The file dialog resolves shortcuts itself. In sandbox mode it
/// starts in the sandbox folder, and `force::check` refuses anything outside it anyway.
#[tauri::command]
async fn force_pick(app: AppHandle, env: State<'_, Env>, slot: State<'_, ForceSlot>, folder: bool, title: String, filter: String) -> Res<Option<PathBuf>> {
    let exts: &[&str] = if folder { &[] } else { &["exe", "lnk"] };
    let picked = pick_program(app, &env, title, filter, exts).await?;
    if let Some(p) = &picked {
        slot.get().pick(p.clone());
    }
    Ok(picked)
}

async fn pick_program(app: AppHandle, env: &Env, title: String, filter: String, exts: &'static [&'static str]) -> Res<Option<PathBuf>> {
    let sandbox_dir = env.sandbox.then(|| env.data_dir.parent().map(PathBuf::from)).flatten();
    blocking(move || {
        let mut d = app.dialog().file().set_title(title);
        if !exts.is_empty() {
            d = d.add_filter(filter, exts);
        }
        if let Some(w) = app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        if let Some(dir) = sandbox_dir {
            d = d.set_directory(dir);
        }
        Ok(if exts.is_empty() { d.blocking_pick_folder() } else { d.blocking_pick_file() }.and_then(|f| f.into_path().ok()))
    })
    .await
}

/// Puts the operation's recorded install folder into the slot as the pick (`ops::force_start`) and returns it, or None when the record has no usable
/// folder (the page then shows the dialog). I1: only the path goes into the slot; the name, publisher and uninstaller are never read from the record,
/// they come from `force::check`'s answer and from the user, as after a browse. I2: the helper is never given the operation id: the next
/// `force_check` and `force_run` work on this slot exactly as after a browse, and `begin_forced` (here or in the helper) runs `force::check` again.
#[tauri::command]
async fn force_from_op(env: State<'_, Env>, other: State<'_, Other>, slot: State<'_, ForceSlot>, op_id: String) -> Res<Option<PathBuf>> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    let path = blocking(move || Ok(ops::force_start(&read_op(&env, &other, &op_id)?.0))).await?;
    if let Some(p) = &path {
        slot.get().pick(p.clone());
    }
    Ok(path)
}

/// Read-only identity check of the picked path (`force::check`). An `Ok` answer binds a later run to that path (I3).
#[tauri::command]
async fn force_check(env: State<'_, Env>, slot: State<'_, ForceSlot>) -> Res<ForceCheck> {
    let env = env.inner().clone();
    let path = slot.get().picked.clone().ok_or("choose a program or a folder first")?;
    let p = path.clone();
    let check = blocking(move || s(force::check(&env, &p))).await?;
    slot.get().record_check(&path, matches!(check, ForceCheck::Ok { .. }));
    Ok(check)
}

/// Read-only report of what references a pasted path (`who::find`), kept for the export. Runs in this process, never through the helper.
#[tauri::command]
async fn who_find(env: State<'_, Env>, slot: State<'_, WhoSlot>, path: String) -> Res<WhoReport> {
    let env = env.inner().clone();
    // the signature of the target is read by a worker process started from this exe, never in this one (docs/signatures.md)
    let r = blocking(move || {
        let cmd = s(sig::WorkerCmd::own(&["--sig-worker"]))?;
        s(uni_core::who::find_with(&env, &path, Some(&|f, p| sig::check_after_hash(&cmd, f, p))))
    })
    .await?;
    *slot.get() = Some(r.clone());
    Ok(r)
}

/// The signatures of the files the Startup tab shows (docs/signatures.md), one list at a time: a second call waits for the first. Read only; a worker process
/// parses the files, never this one. Every path goes through the same rules as who's target (a local drive, no link, no network).
#[tauri::command]
async fn startup_sigs(slot: State<'_, SigSlot>, paths: Vec<PathBuf>) -> Res<Vec<(PathBuf, Signer)>> {
    let slot = slot.inner().clone();
    blocking(move || {
        let _one = slot.0.lock().unwrap_or_else(PoisonError::into_inner);
        let cmd = s(sig::WorkerCmd::own(&["--sig-worker"]))?;
        let done = sig::check(&cmd, &paths, false);
        Ok(paths.into_iter().zip(done).collect())
    })
    .await
}

/// Writes the last report (`ops::export_who`).
#[tauri::command]
async fn who_export(env: State<'_, Env>, slot: State<'_, WhoSlot>) -> Res<PathBuf> {
    let env = env.inner().clone();
    let report = slot.get().clone().ok_or("search first")?;
    blocking(move || s(ops::export_who(&env, &report))).await
}

/// Searches for folders no program refers to (`orphans::find`, read only). In this process, never through the helper. Returns what the view shows
/// (`OrphanReport::shown`); a cancelled search is an error the view ignores.
#[tauri::command]
async fn orphans_find(env: State<'_, Env>, slot: State<'_, OrphanSlot>) -> Res<uni_core::orphans::OrphanReport> {
    let env = env.inner().clone();
    let inner = slot.0.clone();
    blocking(move || {
        let mut st = inner.state.lock().unwrap_or_else(PoisonError::into_inner);
        if st.running {
            while st.running {
                st = inner.done.wait(st).unwrap_or_else(PoisonError::into_inner);
            }
            return st.last.as_ref().map(|r| r.shown(uni_core::orphans::SHOW_NONE_GROUP)).ok_or_else(|| "cancelled".to_string());
        }
        st.running = true;
        inner.cancel.store(false, Ordering::SeqCst);
        drop(st);
        let report = uni_core::orphans::find(&env, uni_core::orphans::DEFAULT_DAYS, &inner.cancel);
        let cancelled = report.incomplete.iter().any(|p| p == "cancel");
        let mut st = inner.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.running = false;
        st.last = (!cancelled).then(|| report.clone());
        inner.done.notify_all();
        if cancelled { Err("cancelled".to_string()) } else { Ok(report.shown(uni_core::orphans::SHOW_NONE_GROUP)) }
    })
    .await
}

#[tauri::command]
fn orphans_cancel(slot: State<OrphanSlot>) {
    slot.0.cancel.store(true, Ordering::SeqCst);
}

/// Writes the last report as the view shows it (`ops::export_orphans`).
#[tauri::command]
async fn orphans_export(env: State<'_, Env>, slot: State<'_, OrphanSlot>) -> Res<PathBuf> {
    let env = env.inner().clone();
    let report = slot.0.state.lock().unwrap_or_else(PoisonError::into_inner).last.as_ref().map(|r| r.shown(uni_core::orphans::SHOW_NONE_GROUP)).ok_or("search first")?;
    blocking(move || s(ops::export_orphans(&env, &report))).await
}

/// The page obtains this ticket before invoking the async search, so an early cancel
/// can retire even a request that has not yet reached the blocking worker.
#[tauri::command]
fn mentions_reserve(slot: State<MentionSlot>, op_id: String, plan_ms: u64, fresh: bool) -> u64 {
    slot.0.reserve(&(op_id, plan_ms), fresh)
}

/// Searches the registry for what still names the removed program's folder (`mentions::for_op`, read only). In this process, never through the helper, with
/// this process's own rights. The call is bound to the plan the page shows (`plan_ms`, as `apply` is); a cancelled walk is an error the view ignores.
#[tauri::command]
async fn mentions_find(env: State<'_, Env>, other: State<'_, Other>, slot: State<'_, MentionSlot>, op_id: String, plan_ms: u64, ticket: u64) -> Res<ReviewReport> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    let slot = slot.0.clone();
    blocking(move || {
        let (op, protected) = read_op(&env, &other, &op_id)?;
        if op.plan.as_ref().map(|p| p.created_ms) != Some(plan_ms) {
            return Err(ops::PLAN_CHANGED.to_string());
        }
        let key = (op_id, plan_ms);
        match slot.begin(&key, ticket)? {
            mention_slot::Turn::Cached(r) => s(r.check(&op, protected)).map(|()| r),
            mention_slot::Turn::Run => {
                let r = ReviewReport::find(&env, &op, protected, &slot.cancel);
                let complete = slot.end(&key, (!r.cancelled()).then(|| r.clone()));
                if complete { Ok(r) } else { Err("cancelled".to_string()) }
            }
        }
    })
    .await
}

/// The webview sends only the displayed identifiers and the localized picker title.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn mentions_export(app: AppHandle, env: State<'_, Env>, other: State<'_, Other>, slot: State<'_, MentionSlot>, op_id: String, plan_ms: u64, report_id: u64, title: String) -> Res<Option<PathBuf>> {
    let (env, other, slot) = (env.inner().clone(), other.inner().clone(), slot.0.clone());
    blocking(move || {
        let picked = slot.pick_for(&(op_id, plan_ms), |r| r.report_id == report_id, || {
            let mut d = app.dialog().file().set_title(title);
            if let Some(w) = app.get_webview_window("main") {
                d = d.set_parent(&w);
            }
            if env.sandbox && let Some(root) = env.data_dir.parent() {
                d = d.set_directory(root);
            }
            d.blocking_pick_folder().and_then(|f| f.into_path().ok())
        })?;
        let Some((report, dir)) = picked else { return Ok(None) };
        s(report.save(&env, &other, &dir)).map(Some)
    }).await
}

/// Retires a pending or running request for this exact review.
#[tauri::command]
fn mentions_cancel(slot: State<MentionSlot>, op_id: String, plan_ms: u64, ticket: u64) {
    slot.0.cancel_key(&(op_id, plan_ms), ticket);
}

/// begin_forced, then the uninstaller the user chose (if any); progress goes out as `native-progress` events.
// Tauri injects each piece of state as its own argument.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn force_run(app: AppHandle, env: State<'_, Env>, stop: State<'_, StopFlag>, slot: State<'_, ForceSlot>, helper: State<'_, HelperSlot>, name: String, publisher: Option<String>, uninstaller: Option<PathBuf>) -> Res<Operation> {
    let env = env.inner().clone();
    let protected = env.protected;
    let helper = helper.inner().clone();
    let flag = stop.0.clone();
    let path = slot.get().take_for_run()?;
    blocking(move || {
        let _native = uninstaller.as_ref().map(|_| s(batch::reserve(&env))).transpose()?;
        flag.store(false, Ordering::SeqCst);
        let via_helper = helper.connected();
        // With rights the helper begins the operation (it re-checks the pick), so the record is protected from the start.
        let op = if via_helper {
            helper.op(&app, &Request::BeginForced { picked: path.clone(), name: name.clone(), publisher: publisher.clone(), uninstaller: uninstaller.clone() })?
        } else {
            mark(s(ops::begin_forced(&env, &path, &name, publisher.as_deref(), uninstaller.as_deref()))?, protected)
        };
        if op.launch.exe.as_os_str().is_empty() {
            return Ok(op);
        }
        let progress = app.clone();
        let opts = RunOptions {
            stop: flag,
            on_poll: Some(Box::new(move |p| {
                let _ = progress.emit("native-progress", p.to_vec());
            })),
            ..Default::default()
        };
        if via_helper {
            let run = s(ops::run_launch(&env, &op.launch, &opts))?;
            return helper.report_native(&app, op.id, run);
        }
        s(ops::run_confirmed_native(&env, &op, &opts)).map(|o| mark(o, protected))
    })
    .await
}

/// Takes the "before" snapshot of the picked installer's trace (read-only).
#[tauri::command]
async fn trace_begin(env: State<'_, Env>, slot: State<'_, TraceSlot>) -> Res<TraceBegun> {
    let env = env.inner().clone();
    let work = slot.reserve()?;
    let path = {
        let st = slot.get();
        if st.session.is_some() {
            return Err("a trace is already in progress".into());
        }
        st.picked.clone().ok_or("choose an installer first")?
    };
    work.run(move |slot| {
        let launch = s(trace::installer_launch(&env, &path))?;
        let session = s(trace::begin(&env, launch))?;
        let begun = TraceBegun {
            objects: session.before.objects,
            ms: session.before.ms,
        };
        slot.publish(session)?;
        Ok(begun)
    })
    .await
}

/// Runs the installer and waits for its whole process tree; progress goes out as `native-progress` events.
#[tauri::command]
async fn trace_install(
    app: AppHandle,
    env: State<'_, Env>,
    stop: State<'_, StopFlag>,
    slot: State<'_, TraceSlot>,
) -> Res<NativeRun> {
    let env = env.inner().clone();
    let work = slot.reserve()?;
    let mut session = slot.get().session.take().ok_or("no trace in progress")?;
    let flag = stop.0.clone();
    flag.store(false, Ordering::SeqCst);
    work.run(move |slot| {
        let opts = RunOptions {
            stop: flag,
            on_poll: Some(Box::new(move |p| {
                let _ = app.emit("native-progress", p.to_vec());
            })),
            ..Default::default()
        };
        let result = trace::install(&env, &mut session, &opts);
        let run = session.native.clone();
        slot.publish(session)?;
        s(result)?;
        run.ok_or_else(|| "the installer did not run".to_string())
    })
    .await
}

/// Takes the "after" snapshot, saves the journal and returns what it holds. The session is consumed either way.
#[tauri::command]
async fn trace_finish(env: State<'_, Env>, slot: State<'_, TraceSlot>) -> Res<TraceSummary> {
    let env = env.inner().clone();
    let work = slot.reserve()?;
    let session = {
        let mut state = slot.get();
        if state.session.as_ref().is_some_and(|s| s.native.is_none()) {
            return Err("the installer has not run yet".into());
        }
        state.session.take().ok_or("no trace in progress")?
    };
    work.run(move |_| Ok(trace::summary(&s(trace::finish(&env, session))?)))
        .await
}

#[tauri::command]
fn trace_cancel(slot: State<TraceSlot>) {
    slot.cancel();
}

// ---------- the startup manager (docs/startup.md) ----------

/// The list the Startup page shows: the user's rows are read here, the machine rows here or, when this process has no rights and the helper is on,
/// from the helper (it can read what a user session cannot).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupView {
    entries: Vec<StartupEntry>,
    unread: Vec<String>,
    /// This process has administrator rights.
    elevated: bool,
    /// The machine rows came from the helper.
    via_helper: bool,
}

/// Where one startup change runs.
#[derive(Debug, PartialEq)]
enum StartupRoute {
    /// This process writes (the user's own places, or any place when it is elevated).
    Local,
    Helper,
    /// A machine place without rights and without the helper: the page asks for the rights.
    NeedRights,
}

/// Pure, so that the table is tested for both rights cases. A user-scope entry is written here; a machine-scope one needs rights (this process's or the
/// helper's). `retry`: the page asked for the helper after an "access denied" on a user's task (the helper accepts any task, nothing else of the user's).
fn startup_route(scope: Scope, elevated: bool, helper_on: bool, retry: bool) -> StartupRoute {
    if elevated || (scope == Scope::User && !retry) {
        StartupRoute::Local
    } else if helper_on {
        StartupRoute::Helper
    } else {
        StartupRoute::NeedRights
    }
}

#[tauri::command]
async fn startup_list(app: AppHandle, env: State<'_, Env>, helper: State<'_, HelperSlot>) -> Res<StartupView> {
    let (env, helper) = (env.inner().clone(), helper.inner().clone());
    blocking(move || {
        let elevated = elevation::is_elevated();
        let mut list = s(startup::list(&env, Some(Scope::User)))?;
        let via_helper = !elevated && helper.connected();
        let machine = if via_helper {
            match helper.call(&app, &Request::StartupList {})? {
                Reply::Startup { list } => list,
                other => return Err(format!("unexpected answer of the helper: {other:?}")),
            }
        } else {
            s(startup::list(&env, Some(Scope::Machine)))?
        };
        // a task of the user's own is a user row in both lists: the first reading wins
        for e in machine.entries {
            if !list.entries.iter().any(|x| x.id == e.id) {
                list.entries.push(e);
            }
        }
        list.unread.extend(machine.unread);
        Ok(StartupView { entries: list.entries, unread: list.unread, elevated, via_helper })
    })
    .await
}

/// Switches one entry as the page showed it. The scope comes from the entry read here, never from the page.
#[tauri::command]
async fn startup_set(app: AppHandle, env: State<'_, Env>, helper: State<'_, HelperSlot>, id: String, seen: String, on: bool, retry: bool) -> Res<StartupSet> {
    let (env, helper) = (env.inner().clone(), helper.inner().clone());
    blocking(move || {
        s(startup::check_id(&id))?;
        let e = s(startup::read_entry(&env, &id))?.ok_or_else(|| format!("{}: it no longer exists", startup::STARTUP_CHANGED))?;
        match startup_route(e.scope, elevation::is_elevated(), helper.connected(), retry) {
            StartupRoute::Local => s(startup::set(&env, &id, &seen, on)),
            StartupRoute::Helper => match helper.call(&app, &Request::StartupSet { id, seen, on })? {
                Reply::StartupSet { mut set } => {
                    set.undo.take_if(|u| startup::check_undo_order(&env, u).is_err());
                    Ok(*set)
                }
                other => Err(format!("unexpected answer of the helper: {other:?}")),
            },
            StartupRoute::NeedRights => Err(helper::NEEDED.into()),
        }
    })
    .await
}

#[tauri::command]
async fn startup_undo(app: AppHandle, env: State<'_, Env>, helper: State<'_, HelperSlot>, request: uni_core::model::StartupUndo) -> Res<StartupSet> {
    let (env, helper) = (env.inner().clone(), helper.inner().clone());
    blocking(move || {
        if request.protected == env.protected {
            return s(startup::undo(&env, &request));
        }
        if !request.protected || !helper.connected() {
            return Err(helper::NEEDED.into());
        }
        s(startup::check_undo_order(&env, &request))?;
        match helper.call(&app, &Request::StartupUndo { change: request.change, seen: request.seen })? {
            Reply::StartupSet { set } => Ok(*set),
            other => Err(format!("unexpected answer of the helper: {other:?}")),
        }
    }).await
}

/// Starts the deletion of broken entries: one operation, in the protected store when any entry is a machine one and this process has no rights. The
/// page then applies and restores through the usual commands.
#[tauri::command]
async fn startup_begin(app: AppHandle, env: State<'_, Env>, helper: State<'_, HelperSlot>, items: Vec<SeenEntry>) -> Res<Operation> {
    let (env, helper) = (env.inner().clone(), helper.inner().clone());
    blocking(move || {
        let elevated = elevation::is_elevated();
        let mut route = StartupRoute::Local;
        for it in &items {
            s(startup::check_id(&it.id))?;
            let e = s(startup::read_entry(&env, &it.id))?.ok_or_else(|| format!("{}: it no longer exists", startup::STARTUP_CHANGED))?;
            if startup_route(e.scope, elevated, helper.connected(), false) != StartupRoute::Local {
                route = startup_route(e.scope, elevated, helper.connected(), false);
                break;
            }
        }
        match route {
            StartupRoute::Local => s(ops::begin_startup(&env, &items)).map(|o| mark(o, env.protected)),
            StartupRoute::Helper => helper.op(&app, &Request::BeginStartup { items }),
            StartupRoute::NeedRights => Err(helper::NEEDED.into()),
        }
    })
    .await
}

// ---------- the browser extension manager (docs/browser-extensions.md) ----------

/// The browsers, their profiles' extensions and the registry entries they read. Read in this process (the machine places are readable without rights);
/// an elevated process reads no profile and says so.
#[tauri::command]
async fn browser_list(env: State<'_, Env>) -> Res<uni_core::model::BrowserList> {
    let env = env.inner().clone();
    blocking(move || Ok(browser::list(&env))).await
}

/// Starts the deletion of registry entries as the page showed them. All entries must route the same way (this process, or the helper for the machine
/// places). Read the entire selection once here. The receiving process rechecks it under the operation lock.
#[tauri::command]
async fn browser_begin(app: AppHandle, env: State<'_, Env>, helper: State<'_, HelperSlot>, items: Vec<SeenEntry>) -> Res<Operation> {
    let (env, helper) = (env.inner().clone(), helper.inner().clone());
    blocking(move || {
        let elevated = elevation::is_elevated();
        let mut route: Option<StartupRoute> = None;
        for item in s(browser::deletable_items(&env, &items))? {
            let r = startup_route(item.entry.scope, elevated, helper.connected(), false);
            if route.as_ref().is_some_and(|x| *x != r) {
                return Err(browser::BROWSER_SCOPE.into());
            }
            route = Some(r);
        }
        match route.unwrap_or(StartupRoute::Local) {
            StartupRoute::Local => s(ops::begin_browser(&env, &items)).map(|o| mark(o, env.protected)),
            StartupRoute::Helper => helper.op(&app, &Request::BeginBrowser { items }),
            StartupRoute::NeedRights => Err(helper::NEEDED.into()),
        }
    })
    .await
}

/// Opens an extension's page in its browser and profile (the user presses the browser's own remove button). Never from an elevated window.
#[tauri::command]
async fn browser_open(env: State<'_, Env>, browser: String, profile: String, ext_id: String) -> Res<()> {
    let env = env.inner().clone();
    blocking(move || {
        if elevation::is_elevated() {
            return Err(browser::BROWSER_ELEVATED.into());
        }
        let l = s(browser::page_launch(&env, &browser, &profile, &ext_id))?;
        s(browser::launch(&env, &l))
    })
    .await
}

/// Where these extension ids are installed (the review's usage line). Empty for an elevated process.
#[tauri::command]
async fn browser_usage(env: State<'_, Env>, ids: Vec<String>) -> Res<Vec<uni_core::model::ExtUse>> {
    let env = env.inner().clone();
    blocking(move || Ok(browser::usage(&env, &ids))).await
}

/// A portable copy never updates itself: the installer would put a second, non-portable copy in place (docs/portable.md).
const PORTABLE_NO_UPDATE: &str = "portable";

fn update_guard(portable: bool) -> Res<()> {
    if portable { Err(PORTABLE_NO_UPDATE.into()) } else { Ok(()) }
}

// Use the same native gates for the explanation in an offer and every installation boundary.
fn update_wait_reason(app: &AppHandle) -> Option<&'static str> {
    if app.state::<Portable>().active() {
        return Some(PORTABLE_NO_UPDATE);
    }
    if app.state::<HelperSlot>().blocks_update() {
        return Some("helper");
    }
    if app.state::<PointSlot>().creating.load(Ordering::SeqCst) {
        return Some("restorePoint");
    }
    // Between two programs of a batch `OP_LOCK` is free, so `is_busy()` alone would let an update kill the queue.
    if app.state::<BatchSlot>().running.load(Ordering::SeqCst) {
        return Some("batch");
    }
    if app.state::<TraceSlot>().blocks_update() {
        return Some("trace");
    }
    if ops::is_busy() {
        return Some("operation");
    }
    // A second window, or a `uni.exe` of this install (it may be running a queue), would be killed or left on the old files by the installer.
    if uni_core::native::other_instance_running(&[]) {
        return Some("otherInstance");
    }
    None
}

fn update_ready(app: &AppHandle) -> Res<()> {
    update_wait_reason(app).map_or(Ok(()), |code| Err(code.into()))
}

/// Lab diagnostics only: with `UNIINSTALLER_LAB` set (the Windows Sandbox guest), a line goes to `%TEMP%\uniinstaller-lab.log` so the lab can see why the
/// Explorer menu's pipe was not served. Normal runs never set the variable and write nothing.
fn lab_log(line: &str) {
    if std::env::var_os("UNIINSTALLER_LAB").is_none() {
        return;
    }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("uniinstaller-lab.log")) {
        let _ = writeln!(f, "pid {}: {line}", std::process::id());
    }
}

// WebView2 processes sharing a data folder can disconnect one another across token levels.
// Keep the original root for normal launches and stay inside the same app-owned tree for both.
fn webview_profile(base: PathBuf, elevated: bool) -> PathBuf {
    if elevated { base.join("elevated") } else { base }
}

fn main() {
    // The elevated helper is this same exe: it must not build a window, so it is dispatched before Tauri.
    // `args_os`, not `args`: a path from the Explorer menu may not be valid Unicode and `args` would panic on it.
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    // The signature worker (docs/signatures.md) is this same exe too: it parses a file's bytes at Low integrity and must not build a window or touch any state,
    // so it is the very first thing dispatched. A non-Unicode pipe name fails closed.
    if args.get(1).is_some_and(|a| a == "--sig-worker") {
        std::process::exit(args.get(2).and_then(|a| a.to_str()).map_or(4, uni_core::sig::worker_main));
    }
    // The installer runs a private copy. Check the installed files and ACLs before exposing a DLL to the shell.
    // No registry writes, no window, no loading the installed image and no search in the target directory.
    if args.get(1).is_some_and(|a| a == "--check-menu-install") {
        elevation::system32_dlls_only();
        let ok = args.len() == 3 && open::menu_install_ready(std::path::Path::new(&args[2]), MENU_IMAGE);
        std::process::exit(if ok { 0 } else { 4 });
    }
    // The uninstaller's cleanup (src-tauri/nsis/hooks.nsh, docs/signatures.md): removes the per-user AppContainer profile of the signature worker by its fixed name,
    // and nothing else. No window, no state.
    if args.get(1).is_some_and(|a| a == "--remove-sig-container") {
        std::process::exit(i32::from(uni_core::sig::remove_container_profile().is_err()));
    }
    if args.get(1).is_some_and(|a| a == "--helper") {
        // A non-Unicode helper argument fails closed, like any bad one.
        let Some(rest) = args[2..].iter().map(|a| a.to_str().map(str::to_owned)).collect::<Option<Vec<String>>>() else { std::process::exit(helper::exit::REFUSED) };
        // RedirectionGuard (docs/redirection-guard.md): the elevated helper refuses a junction made without administrator rights from here on, whatever it
        // reads or moves. The first statement that does anything, so `Env::system()` and the store checks run guarded. The helper starts no program of the
        // user's, so nothing needs a junction of theirs (the one child path, Restart Manager's restart, is decided in `ops::close_and_retry`). Not
        // switchable: no environment variable or setting reaches this.
        // shortcut: on a Windows build without the policy the helper runs without it (the handle-based moves still hold) and nothing tells the user;
        // upgrade: report the state in the helper's Hello if a support case needs it.
        // shortcut: the GUI is never guarded, an elevated one included (started "Run as administrator"): every uninstaller and installer it starts would
        // inherit the guard; upgrade: route an elevated window's destructive requests through the helper.
        elevation::system32_dlls_only();
        let _ = elevation::redirection_guard();
        std::process::exit(helper::run_main(&rest, env!("CARGO_PKG_VERSION")));
    }
    // Portable mode (docs/portable.md): decided before anything else of the GUI starts. `start_plan` is the pure part; the refusals end here.
    let plan = start_plan();
    let base = match Env::from_process_env() {
        Ok(e) => e,
        Err(e) => {
            // Fail closed: an invalid sandbox variable never falls back to the real system.
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    // The Explorer menu's `--open-path` (docs/explorer-menu.md): a window of the same user, session, level and program file that is already open takes
    // the path; otherwise this process opens its own window and maps the path itself. Any failure here only means "no hand-off".
    let values = open::open_values(&args);
    let own = open::Peer::own();
    lab_log(&format!("start args={} peer={:?}", args.len(), own));
    let one = match values.as_deref() { Some([one]) => Some(one.clone()), _ => None };
    let (pending, on_path) = finder::opening(values);
    // A portable copy neither serves nor hands off: no Explorer menu points at it (it maps its own `--open-path` value below).
    if let Some(p) = own.ok().filter(|_| plan.open_server) {
        let pipe = open::pipe_name(&base, &p.sid, p.session, p.integrity, cfg!(debug_assertions));
        let route = open::route(pipe, p, one.as_ref().map(|p| p.as_os_str()), on_path);
        lab_log(&format!("Explorer route: {route:?}"));
        if matches!(route, Ok(open::Route::HandedOff)) {
            lab_log("handed off, exiting");
            std::process::exit(0);
        }
    }
    if std::env::var_os("UNIINSTALLER_LAB").is_some() {
        std::panic::set_hook(Box::new(|i| lab_log(&format!("panic: {i}"))));
    }
    let (env, other, store_error) = stores(base);
    let helper_slot = HelperSlot::new(initial_helper_state(&env));
    let elevated = elevation::is_elevated();
    lab_log(&format!("stores done elevated={elevated} store_error={store_error:?}"));
    // Only the GUI needs WebView2. The helper and the hand-off client have already returned.
    let startup = watchdog::start(plan.build_in_setup, lab_log);
    let mut context = tauri::generate_context!();
    if plan.build_in_setup || elevated {
        // Absolute profile paths require a builder in setup. The first configured window is main.
        context.config_mut().app.windows[0].create = false;
    }
    let mut builder = tauri::Builder::default().plugin(tauri_plugin_updater::Builder::new().build()).plugin(tauri_plugin_dialog::init());
    if plan.window_state_plugin {
        // The window keeps its size, place and maximized state between runs (written at close to the app config folder). Decorations stay as the config says.
        // A portable copy does not register it: the plugin creates `%APPDATA%\<identifier>` even for an absolute name.
        // shortcut: the custom maximize button has no Snap Layouts flyout (the system draws it only for the native maximize button), upgrade: when Tauri exposes HTMAXBUTTON hit-testing for undecorated windows.
        // Restore the normal rectangle in setup, before asking Windows to maximize it.
        builder = builder.plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .skip_initial_state("main")
                .build(),
        );
    }
    let data_dir = plan.data_dir.clone();
    // A portable copy keeps the window place in `portable-data\window.json` itself (the window-state plugin is not registered): written when the window closes.
    if let Some(dir) = plan.data_dir.clone() {
        builder = builder.on_window_event(move |window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event
                && window.label() == "main"
            {
                save_place(window, &dir);
            }
        });
    }
    builder
        .manage(updates::relaunch_env(tauri::Env::default()))
        .manage(Portable(plan.data_dir.clone()))
        .manage(env)
        .manage(other)
        .manage(StoreError(store_error))
        .manage(helper_slot)
        .manage(StopFlag(Arc::new(AtomicBool::new(false))))
        .manage(BatchSlot::default())
        .manage(updates::Offers::default())
        .manage(PointSlot::default())
        .manage(TraceSlot::default())
        .manage(ForceSlot(Mutex::new(ForceState::default())))
        .manage(finder::FinderSlot(Mutex::default()))
        .manage(pending)
        .manage(finder::FinderBusy::default())
        .manage(WhoSlot(Mutex::new(None)))
        .manage(SigSlot::default())
        .manage(OrphanSlot::default())
        .manage(MentionSlot::default())
        .manage(diagnostics::Previews::default())
        .manage(HolderSlot(Mutex::new(None)))
        .manage(IconSlot::default())
        .manage(read_job::Reads::default())
        .manage(Backdrop(AtomicBool::new(false)))
        // A file or folder dropped on the window is mapped to its program by the finder (docs/window-pick.md); the paths stay in Rust.
        .on_window_event(finder::on_drop)
        .setup(move |app| {
            // Pin the actual Tauri state used by the updater, including dev starts with Explorer arguments.
            debug_assert_eq!(app.env().args_os.len(), 1);
            // Keep the watchdog armed through any explicit window build.
            lab_log("setup entered");
            let place = data_dir.as_deref().and_then(portable::read_place);
            if let Some(dir) = &data_dir {
                // A saved place is applied while the window is hidden, so it never shows at the default place first.
                let profile = webview_profile(dir.join("webview"), elevated);
                let built = tauri::WebviewWindowBuilder::from_config(app, &app.config().app.windows[0]).map(|b| b.data_directory(profile).visible(place.is_none()).build());
                if let Err(e) = built.map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string())) {
                    lab_log(&format!("portable refused: window {e}"));
                    startup.portable_failed(&e);
                }
            } else if elevated {
                let profile = webview_profile(app.path().app_local_data_dir()?, elevated);
                tauri::WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?.data_directory(profile).build()?;
            }
            startup.ready();
            // The Mica backdrop of Прозрачная; the page makes its window colour transparent only when this reports success (`appInfo.backdrop`).
            if let Some(w) = app.get_webview_window("main") {
                let ok = apply_backdrop(w.hwnd().ok().map(|h| h.0 as isize));
                app.state::<Backdrop>().0.store(ok, Ordering::Relaxed);
                if let Some(p) = &place {
                    apply_place(&w, p);
                } else if data_dir.is_none() {
                    let _ = w.restore_state(StateFlags::POSITION | StateFlags::SIZE);
                }
                // On Windows tao implements set_min_size with a resize, which also clears MAXIMIZED.
                clamp_to_work_area(&w);
                if let Some(p) = place {
                    if p.maximized {
                        let _ = w.maximize();
                    }
                    let _ = w.show();
                } else if data_dir.is_none() {
                    let _ = w.restore_state(StateFlags::MAXIMIZED);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            window_theme,
            list_apps,
            snapshot_list,
            snapshot_create,
            snapshot_inspect,
            snapshot_remove,
            diagnostics::diagnostic_preview,
            diagnostics::diagnostic_save,
            diagnostics::diagnostic_cancel,
            epic_report::epic_report,
            epic_report::epic_report_cancel,
            app_icon,
            package_sizes,
            dead_entries,
            leftovers_only,
            package_running,
            package_data,
            describe_app,
            installed_with,
            installed_with_after,
            shared_for_app,
            shared_for_op,
            shared_import,
            shared_remove,
            shared_export_preview,
            shared_export_save,
            preview_plan,
            preview_cancel,
            export_plan,
            export_report,
            export_list,
            load_op,
            purge_backup,
            retention_run,
            backup_settings,
            backup_settings_set,
            winget_info,
            winget_auto,
            winget_auto_set,
            winget_upgrade,
            upgrade_record,
            packages_reconcile,
            package_reconcile,
            package_reinstall,
            provision_info,
            deprovision,
            reprovision,
            provision_reconcile,
            provision_options,
            reinstall_options,
            open_store_page,
            package_left,
            restore_point_status,
            restore_point_create,
            uninstall,
            stop_waiting,
            quiet_running,
            batch_prepare,
            batch_run,
            batch_stop_after,
            batch_stop_wait,
            batch_interrupted,
            batch_close,
            batch_summary,
            batch_operation,
            scan_leftovers,
            apply,
            lock_holders,
            close_and_retry,
            remind_after_reboot,
            reboot_continuations,
            restore,
            restore_check,
            history,
            startup_list,
            startup_sigs,
            startup_set,
            startup_undo,
            diagnostics::startup_history,
            startup_begin,
            browser_list,
            browser_begin,
            browser_open,
            browser_usage,
            open_in_explorer,
            helper_state,
            helper_start,
            helper_stop,
            pick_installer,
            force_pick,
            force_check,
            force_from_op,
            force_run,
            finder::finder_resolve,
            finder::finder_ready,
            finder::finder_file,
            finder::finder_dropped,
            finder::finder_forget,
            finder::finder_windows,
            finder::finder_window,
            finder::finder_force,
            explorer_menu,
            explorer_menu_set,
            picker::finder_pick,
            who_find,
            who_export,
            orphans_find,
            orphans_cancel,
            orphans_export,
            mentions_reserve,
            mentions_find,
            mentions_export,
            mentions_cancel,
            trace_begin,
            trace_install,
            trace_finish,
            trace_cancel,
            updates::update_check,
            updates::update_cancel,
            updates::update_install
        ])
        .run(context)
        .expect("error while running the application");
}

/// The normal rectangle of a portable copy. A removed monitor must not hide the window.
fn apply_place(w: &tauri::WebviewWindow, p: &portable::WindowPlace) {
    let on_screen = w.available_monitors().unwrap_or_default().iter().any(|m| {
        let (pos, size) = (m.position(), m.size());
        p.x >= pos.x && p.x < pos.x + size.width as i32 && p.y >= pos.y && p.y < pos.y + size.height as i32
    });
    let _ = w.set_size(tauri::PhysicalSize::new(p.w, p.h));
    if on_screen {
        let _ = w.set_position(tauri::PhysicalPosition::new(p.x, p.y));
    } else {
        let _ = w.center();
    }
}

/// Writes the place at close. A maximized window keeps the last normal place and only sets the flag. Best effort: a failure only loses the place.
fn save_place(window: &tauri::Window, dir: &Path) {
    let maximized = window.is_maximized().unwrap_or(false);
    let normal = || -> Option<portable::WindowPlace> {
        let (pos, size) = (window.outer_position().ok()?, window.inner_size().ok()?);
        Some(portable::WindowPlace { x: pos.x, y: pos.y, w: size.width, h: size.height, maximized: false })
    };
    let place = if maximized { portable::read_place(dir).map(|p| portable::WindowPlace { maximized: true, ..p }) } else { normal() };
    if let Some(p) = place.or_else(|| maximized.then(normal).flatten().map(|p| portable::WindowPlace { maximized: true, ..p })) {
        let _ = portable::write_place(dir, &p);
    }
}

/// The portable decision (docs/portable.md section 3): the marker, then the probe (network, writable), then the pure `portable::plan`. A refusal shows a
/// native box and ends the process with `PORTABLE_EXIT`; with `UNIINSTALLER_LAB` set it also leaves a `lab_log` line.
fn start_plan() -> portable::StartPlan {
    let Ok(exe) = std::env::current_exe() else { return portable::plan(None, portable::Probe::Ok) };
    let detected = portable::detect(&exe);
    if detected.is_none() {
        let dir = paths::canonical(&exe).ok().and_then(|e| e.parent().map(Path::to_path_buf));
        if dir.is_some_and(|d| portable::marker_look(&d) == paths::Look::Unknown) {
            lab_log("portable: the marker could not be looked at, starting as an installed copy");
        }
    }
    let probe = detected.as_deref().map_or(portable::Probe::Ok, |d| portable::probe(&exe, d));
    let plan = portable::plan(detected, probe);
    if let Some(why) = plan.refuse {
        let (tag, text) = match why {
            portable::Refuse::Network => ("network", watchdog::PORTABLE_NETWORK.to_string()),
            portable::Refuse::ReadOnly => ("readonly", watchdog::portable_read_only(&plan.data_dir.as_deref().and_then(Path::parent).map(|p| p.display().to_string()).unwrap_or_default())),
        };
        lab_log(&format!("portable refused: {tag}"));
        watchdog::message_box(&text);
        std::process::exit(watchdog::PORTABLE_EXIT);
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    #[test]
    fn inherited_admin_windows_do_not_share_the_normal_webview_profile() {
        for base in [PathBuf::from("LocalAppData").join(uni_core::env::APP_IDENTIFIER), PathBuf::from("portable-data").join("webview")] {
            assert_eq!(webview_profile(base.clone(), false), base);
            assert_eq!(webview_profile(base.clone(), true), base.join("elevated"));
        }
    }

    #[test]
    fn fit_includes_the_undecorated_window_frame() {
        // Work areas and frame offsets measured in Windows Sandbox at 96 DPI.
        for (width, height) in [(1366, 728), (1093, 582), (911, 486), (683, 364)] {
            let (x, w, min_w) = fit_axis(0, width, 0, 1196, 1180, 900);
            let (y, h, min_h) = fit_axis(0, height, 0, 809, 800, 620);
            assert_eq!(w, 1180.min(width - 16));
            assert_eq!(h, 800.min(height - 9));
            assert!(x >= 0 && x as u32 + w + 16 <= width && w >= min_w);
            assert!(y >= 0 && y as u32 + h + 9 <= height && h >= min_h);
        }
    }

    #[test]
    fn fit_moves_only_as_far_as_needed_on_the_restored_monitor() {
        assert_eq!(fit_axis(0, 2032, 70, 1026, 1010, 900), (70, 1010, 900));
        assert_eq!(fit_axis(-1920, 1920, -900, 1196, 1180, 900), (-1196, 1180, 900));
        assert_eq!(fit_axis(40, 1000, -200, 866, 850, 900), (40, 900, 900));
        assert_eq!(fit_axis(0, 728, 140, 1011, 1000, 775), (0, 717, 717));
    }

    #[test]
    fn a_stale_batch_or_another_route_cannot_consume_the_live_approval() {
        let slot = BatchSlot::default();
        let reads = read_job::Reads::default();
        let page = reads.new_page();
        let key = |seq| serde_json::from_value(serde_json::json!({"page": page, "seq": seq})).unwrap();
        let first = reads.batch.begin(key(1)).unwrap();
        let current = reads.batch.begin(key(2)).unwrap();
        assert!(first.check().is_err());
        *lock(&slot.shown) = Some(ShownBatch { read: key(2), entries: vec![], managers: true, via_helper: false, source: None });
        for (seq, managers, via_helper) in [(1, true, false), (2, false, false), (2, true, true)] {
            assert!(slot.confirm(key(seq), &[], managers, via_helper, false).is_err());
        }
        assert!(slot.confirm(key(2), &[], true, false, false).is_ok());
        assert!(slot.confirm(key(2), &[], true, false, false).is_err());
        reads.new_page();
        assert!(current.check().is_err() && reads.batch.follow(key(2)).is_err());
        slot.running.store(true, Ordering::SeqCst);
        let first = slot.controls(key(1));
        slot.stop(key(1), true).unwrap();
        assert!(first.after.load(Ordering::SeqCst) && !first.stop.load(Ordering::SeqCst));
        let second = slot.controls(key(2));
        assert!(slot.stop(key(1), false).is_err());
        assert!(!second.stop.load(Ordering::SeqCst) && !second.after.load(Ordering::SeqCst));
        slot.stop(key(2), false).unwrap();
        assert!(second.stop.load(Ordering::SeqCst) && !first.stop.load(Ordering::SeqCst));
    }

    /// A sandbox environment on a fresh temp folder (no registry or sandbox seed is needed to route by manifest files).
    fn store_env(tag: &str) -> (Env, PathBuf) {
        let root = std::env::temp_dir().join(format!("uni-route-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&root).unwrap();
        (Env::sandbox(&root, tag), root)
    }

    #[test]
    fn old_list_cannot_replace_newer_app_paths_in_the_icon_slot() {
        let app = |id: &str, name: &str| -> InstalledApp {
            serde_json::from_value(serde_json::json!({
                "id": id, "keyName": id, "sources": [], "displayName": name,
                "windowsInstaller": false, "perUser": true, "installLocation": format!(r"C:\{name}")
            })).unwrap()
        };
        let mut icons = Icons::default();
        let hidden = icons.start_list();
        icons.remember_list(hidden, &[app("hidden", "previous")]);
        let old = icons.start_list();
        let new = icons.start_list();
        icons.remember_list(new, &[app("shown", "new")]);
        icons.remember_list(old, &[app("shown", "old")]);
        assert_eq!(icons.apps["shown"].install_location, Some(PathBuf::from(r"C:\new")));
        assert!(icons.apps.contains_key("hidden"));
    }

    /// I3: a run acts only on the path the last check answered `Ok` for.
    #[test]
    fn a_forced_run_needs_the_checked_pick() {
        let (a, b) = (PathBuf::from(r"C:\a\x"), PathBuf::from(r"C:\b\y"));
        let mut st = ForceState::default();
        assert_eq!(st.take_for_run(), Err("choose a program or a folder first"));
        // a pick that was never checked cannot run
        st.pick(a.clone());
        assert_eq!(st.take_for_run(), Err(FORCE_RECHECK));
        // check Ok, then another pick (a dialog, the finder or the operation): the run is refused until the new pick is checked
        st.pick(a.clone());
        st.record_check(&a, true);
        st.pick(b.clone());
        assert_eq!(st.take_for_run(), Err(FORCE_RECHECK));
        // a check that finishes after another pick came in does not bind the new pick to the old answer
        st.pick(a.clone());
        st.pick(b.clone());
        st.record_check(&a, true);
        assert_eq!(st.checked, None);
        assert_eq!(st.take_for_run(), Err(FORCE_RECHECK));
        // a check that is not Ok never binds
        st.pick(a.clone());
        st.record_check(&a, false);
        assert_eq!(st.checked, None);
        assert_eq!(st.take_for_run(), Err(FORCE_RECHECK));
        // checked Ok: allowed for exactly that path, and once (a retry checks again)
        st.pick(a.clone());
        st.record_check(&a, true);
        assert_eq!(st.take_for_run(), Ok(a));
        assert_eq!(st.take_for_run(), Err(FORCE_RECHECK));
    }

    /// A provision call runs in the protected store only: here when this process holds it, through the helper, or nowhere.
    #[test]
    fn provision_route_table() {
        assert_eq!(prov_route(true, false), ProvRoute::Local);
        assert_eq!(prov_route(true, true), ProvRoute::Local);
        assert_eq!(prov_route(false, true), ProvRoute::Helper);
        assert_eq!(prov_route(false, false), ProvRoute::Needed);
    }

    /// The other store's backup settings are written through the helper (protected store, not elevated) or not at all.
    #[test]
    fn startup_route_table() {
        // (scope, elevated, helper on, retry) -> route: both rights cases are stated, CI runners are elevated and this machine is not
        use StartupRoute::*;
        let cases = [
            (Scope::User, false, false, false, Local),
            (Scope::User, false, true, false, Local),
            (Scope::User, false, true, true, Helper),
            (Scope::User, false, false, true, NeedRights),
            (Scope::Machine, false, false, false, NeedRights),
            (Scope::Machine, false, true, false, Helper),
            (Scope::Machine, true, false, false, Local),
            (Scope::User, true, false, true, Local),
            (Scope::Machine, true, true, true, Local),
        ];
        for (scope, elevated, helper_on, retry, want) in cases {
            assert_eq!(startup_route(scope, elevated, helper_on, retry), want, "{scope:?} elevated={elevated} helper={helper_on} retry={retry}");
        }
    }

    #[test]
    fn settings_dest_table() {
        let (o, r) = store_env("sd_other");
        let other = |env: Option<Env>, protected| Other { env, protected };
        assert!(matches!(settings_dest(&other(Some(o.clone()), true)), Ok(Dest::Helper)), "a protected store goes through the helper");
        assert_eq!(settings_dest(&other(Some(o.clone()), false)).err().as_deref(), Some(ops::ELEVATED_USER_STORE), "an elevated window never writes the user store");
        assert!(settings_dest(&other(None, true)).is_err() && settings_dest(&other(None, false)).is_err(), "no other store: nothing to write");
        let _ = std::fs::remove_dir_all(r);
    }

    /// The view merges both files with the monotone rule and carries the `changedMs` to send back.
    #[test]
    fn backup_view_merges_the_stores() {
        let ((own, r1), (o, r2)) = (store_env("bv_own"), store_env("bv_other"));
        let other = Other { env: Some(o.clone()), protected: true };
        let v = backup_view(&own, &other);
        assert!(v.own.stored.is_none() && v.own.corrupt.is_none() && v.own.seen_ms == 0);
        assert_eq!((v.own.effective.auto_delete, v.own.effective.days), (true, 90), "no file anywhere: the default");
        let w = |e: &Env, text: &str| {
            std::fs::create_dir_all(&e.data_dir).unwrap();
            std::fs::write(e.data_dir.join("settings.json"), text).unwrap();
        };
        w(&o, r#"{"backups":{"autoDelete":true,"days":365,"changedMs":9}}"#);
        w(&own, r#"{"backups":{"autoDelete":true,"days":30,"changedMs":4}}"#);
        let v = backup_view(&own, &other);
        assert_eq!((v.own.stored.map(|b| b.days), v.own.seen_ms, v.own.effective.days), (Some(30), 4, 365), "the safer store wins here");
        let ov = v.other.unwrap();
        assert!(ov.protected && ov.seen_ms == 9 && ov.effective.days == 365);
        w(&o, "{ not json");
        let v = backup_view(&own, &other);
        assert!(!v.own.effective.auto_delete, "an unreadable file of the other store stops deletion here too");
        let ov = v.other.unwrap();
        assert!(ov.stored.is_none() && ov.corrupt == Some(settings::Why::Parse) && ov.seen_ms == 0);
        let j = serde_json::to_string(&backup_view(&own, &other)).unwrap();
        assert!(j.contains("\"corrupt\":\"parse\"") && j.contains("\"seenMs\":4"), "{j}");
        let _ = (std::fs::remove_dir_all(r1), std::fs::remove_dir_all(r2));
    }

    /// What reaches Explorer's raw command line: only a local path, with no quote and no control character, never ending in a backslash.
    #[test]
    fn explorer_arg_table() {
        assert_eq!(explorer_arg(r"C:\App\a.exe", true).unwrap(), r#"/select,"C:\App\a.exe""#);
        assert_eq!(explorer_arg(r"C:\App\gone.exe", false).unwrap(), r#""C:\App""#);
        assert_eq!(explorer_arg(r"C:\App\", true).unwrap(), r#"/select,"C:\App""#, "no backslash before the closing quote");
        assert_eq!(explorer_arg(r"C:\App\\", false).unwrap(), r"C:\", "a drive root goes unquoted");
        assert_eq!(explorer_arg(r"C:\", true).unwrap(), r"/select,C:\");
        assert_eq!(explorer_arg(r"C:\Program Files\App", true).unwrap(), r#"/select,"C:\Program Files\App""#);
        let control = |c: u8| format!(r"C:\a{}b", char::from(c));
        let bad = [r#"C:\a" C:\evil.exe ""#.to_string(), control(10), control(1), r"\\srv\share\x".into(), r"x\y".into(), r"\x".into(), String::new(), "C:x".into()];
        for b in &bad {
            assert!(explorer_arg(b, true).is_err() && explorer_arg(b, false).is_err(), "refused: {b:?}");
        }
    }

    /// The portable start replaces `windows[0]` (`create = false`, then builds it): the config must have exactly one window, `main`, first.
    #[test]
    fn config_has_one_main_window_first() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let windows = conf["app"]["windows"].as_array().unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0]["label"], "main");
        assert!(windows[0].get("dataDirectory").is_none(), "the portable build sets the data directory itself");
    }

    #[test]
    fn a_portable_copy_never_updates() {
        assert_eq!(update_guard(true), Err(PORTABLE_NO_UPDATE.to_string()));
        assert_eq!(update_guard(false), Ok(()));
    }

    /// Only the test binary's private directory gets a synthetic marker. No Explorer write is needed.
    #[test]
    fn menu_why_names_a_portable_copy() {
        let (env, root) = store_env("menu_why");
        let installed = Portable(None);
        let started_portable = Portable(Some(root.join(portable::DATA_DIR)));
        let marker = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join(portable::MARKER);
        assert!(paths::absent(&marker));
        let check = |mode: &Portable| {
            (
                update_guard(mode.active()),
                menu_why(&env, mode),
                menu_write_guard(&env, mode),
            )
        };
        let allowed = (Ok(()), None, Ok(()));
        let denied = (
            Err(PORTABLE_NO_UPDATE.to_string()),
            Some("portable"),
            Err(open::MENU_PORTABLE.to_string()),
        );
        assert_eq!(check(&installed), allowed);
        assert_eq!(check(&started_portable), denied);
        // A marker appearing after the first successful guard must stop the next phase.
        std::fs::File::create_new(&marker).unwrap();
        let during_install = check(&installed);
        let both = check(&started_portable);
        std::fs::remove_file(&marker).unwrap();
        assert_eq!(during_install, denied);
        assert_eq!(both, denied);
        assert_eq!(check(&started_portable), denied);
        let _ = std::fs::remove_dir_all(root);
    }

    /// The core protects the WebView2 profile folder named after the Tauri identifier; keep both equal.
    #[test]
    fn identifier_matches_core() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], uni_core::env::APP_IDENTIFIER);
    }

    // Only synthetic DROPFILES, command lines and state. No COM registration or process launch from the handler.
    #[test]
    fn native_menu_selection_and_invocation() {
        let test = concat!(env!("OUT_DIR"), "/menu_test.exe");
        assert!(std::process::Command::new(test).status().expect("native menu test executable").success());
    }

    /// The NSIS hooks write the Explorer menu keys the core reads (docs/explorer-menu.md): the same text, key names, values, command and marker, and the
    /// product key they read the marker from is the one the core writes it to (the template keeps the installed identity independent of the display name).
    #[test]
    fn nsis_hooks_match_the_core() {
        let bytes = include_bytes!("../nsis/hooks.nsh");
        assert_eq!(&bytes[..3], b"\xEF\xBB\xBF", "UTF-8 with a BOM: NSIS reads Cyrillic only so");
        let hooks = std::str::from_utf8(&bytes[3..]).unwrap();
        for need in [
            open::VERB_TEXT,
            open::MARKER,
            "MultiSelectModel\" \"Single\"",
            "--open-path $\\\"%1$\\\"",
            "${MANUPRODUCTKEY}",
            "$UpdateMode <> 1",
            "!if \"${INSTALLMODE}\" != \"currentUser\"",
            "Software\\Classes\\${CLASS}\\shell\\Uniinstaller\\command",
        ] {
            assert!(hooks.contains(need), "hooks.nsh lacks {need}");
        }
        assert_eq!(open::VERB_KEY, "Uniinstaller");
        assert!(hooks.contains(&format!("shell\\{}", open::VERB_KEY)));
        let handler = include_str!("../shell/menu.cpp");
        for name in [open::VERB_TEXT, open::VERB_KEY, open::MENU_DLL, open::MENU_CLSID] {
            assert!(handler.contains(name) && hooks.contains(name), "the menu contract differs for {name}");
        }
        assert_eq!(open::STATIC_PROGID, "lnkfile");
        assert!(hooks.contains(&format!("UNIINSTALLER_MENU_WRITE \"{}\"", open::STATIC_PROGID)));
        assert_eq!(hooks.matches("UNIINSTALLER_MENU_WRITE \"").count(), 1);
        for class in open::PROGIDS {
            assert!(hooks.contains(&format!("UNIINSTALLER_MENU_DELETE \"{class}\"")), "{class} is deleted");
        }
        for class in open::HANDLER_PROGIDS {
            assert!(hooks.contains(&format!("UNIINSTALLER_HANDLER_WRITE \"{class}\"")));
            assert!(hooks.contains(&format!("UNIINSTALLER_HANDLER_DELETE \"{class}\"")));
            assert!(handler.contains(&format!(r"Software\Classes\{class}\shellex\ContextMenuHandlers\{}", open::VERB_KEY)));
        }
        assert_eq!(hooks.matches("UNIINSTALLER_HANDLER_WRITE \"").count(), open::HANDLER_PROGIDS.len());
        assert!(hooks.contains(r"Software\Classes\${CLASS}\shellex\ContextMenuHandlers\Uniinstaller"));
        assert!(hooks.contains(r#""ThreadingModel" "Apartment""#));
        assert!(hooks.contains(r#"DeleteRegKey /ifempty HKCU "${MENU_COM}""#));
        assert_eq!(hooks.matches(r#"!insertmacro UNIINSTALLER_MENU_KEYS "check""#).count(), 2);
        assert!(hooks.contains(r#"!insertmacro UNIINSTALLER_MENU_KEYS "remove""#));
        assert!(hooks.contains(r#"RegOpenKeyExW(p 0x80000001, w "${KEY}", i 0, i 0x10109"#));
        let leaf = hooks.split_once("!macro UNIINSTALLER_MENU_KEY MODE KEY").unwrap().1.split_once("!macroend").unwrap().0;
        assert!(leaf.find("DeleteRegKey HKCU").unwrap() < leaf.find("RegOpenKeyExW").unwrap());
        assert!(leaf.contains("${ElseIf} $0 <> 2") && leaf.contains("${AndIf} $0 <> 3") && leaf.contains("SetErrorLevel 2"));
        assert!(hooks.contains(r#"File "/oname=$PLUGINSDIR\${MENU_MODULE}" "${MENU_SOURCE}""#));
        assert!(MENU_IMAGE.starts_with(b"MZ"));
        let check = hooks.find("--check-menu-install").unwrap();
        assert!(check < hooks.find("UNIINSTALLER_HANDLER_WRITE \"").unwrap());
        assert!(hooks.contains(r#"File "/oname=$PLUGINSDIR\verify-menu.exe" "${MAINBINARYSRCPATH}""#));
        assert!(!hooks.contains("HKLM") && !hooks.contains("SHCTX"), "per user only");
        assert!(!hooks.contains("DeleteRegValue") && !hooks.contains("WriteRegDWORD"), "the marker is never touched by the installer");

        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let nsis = &conf["bundle"]["windows"]["nsis"];
        assert_eq!(nsis["installerHooks"], "nsis/hooks.nsh");
        assert_eq!(nsis["installMode"], "currentUser");
        assert!(nsis.get("publisher").is_none() && conf["bundle"].get("publisher").is_none(), "a publisher would change MANUFACTURER and the marker's key");
        let id = conf["identifier"].as_str().unwrap();
        assert_eq!(id.split('.').nth(1), Some("github"), "MANUFACTURER is the second segment of the identifier");
        assert_eq!(id, "io.github.takeshilp.uniinstaller");
        assert_eq!(conf["productName"], "Uninstaller");
        assert_eq!(conf["app"]["windows"][0]["title"], conf["productName"]);
        assert_eq!(nsis["template"], "nsis/installer.nsi");
        let template = include_str!("../nsis/installer.nsi");
        let removal = template.split_once("Section Uninstall").unwrap().1;
        assert!(removal.find("!insertmacro UNIINSTALLER_MENU_CLEAR").unwrap() < removal.find(r#"Delete "$INSTDIR\${MAINBINARYNAME}.exe""#).unwrap());
        for need in [
            r#"!define INSTALLIDENTITY "Uniinstaller""#,
            r#"!define MANUKEY "Software\${MANUFACTURER}""#,
            r#"!define MANUPRODUCTKEY "${MANUKEY}\${INSTALLIDENTITY}""#,
            r#"!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${INSTALLIDENTITY}""#,
            r#"StrCpy $INSTDIR "$LOCALAPPDATA\${INSTALLIDENTITY}""#,
            r#"WriteRegStr SHCTX "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}""#,
            r#"WriteRegStr SHCTX "${UNINSTKEY}" "MainBinaryName" "${MAINBINARYNAME}.exe""#,
        ] {
            assert!(template.contains(need), "installer.nsi lacks {need}");
        }
        assert!(
            !template.contains("$OldMainBinaryName"),
            "never delete a filename read from the registry"
        );
        // the real places of the core (building an Env only reads folders; nothing is written)
        let real = Env::system().unwrap();
        assert_eq!(real.menu.marker.path, r"Software\github\Uniinstaller");
        assert_eq!(real.menu.classes.path, r"Software\Classes");
    }
}
