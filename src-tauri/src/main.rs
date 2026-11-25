#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Thin Tauri commands over `uni-core`. All logic lives in the core crate.
use serde::Serialize;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use uni_core::env::Env;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::{elevation, force, icon, inventory, ops, paths, store, trace};

struct StopFlag(Arc<AtomicBool>);

/// The store that is not this process's own, read for the history and for operations that live there. In a user session it is the
/// protected store (read only: its operations need administrator rights), in an elevated one it is the user store (read only: the core refuses
/// to change it). `env` is None when it cannot be located. docs/elevation.md.
#[derive(Clone)]
struct Other {
    env: Option<Env>,
    protected: bool,
}

/// Why the protected store could not be opened in an elevated process (nothing is then changed).
struct StoreError(Option<String>);

/// The own store and the other one. An elevated process on the real system works only on the protected store; if that cannot be opened it
/// keeps the user store, where the core refuses every change, and reports why.
fn stores(base: Env) -> (Env, Other, Option<String>) {
    if !base.sandbox && elevation::is_elevated() {
        return match store::open(&base) {
            Ok(own) => (own, Other { env: Some(base), protected: false }, None),
            Err(e) => (base, Other { env: None, protected: false }, Some(e.0)),
        };
    }
    let other = store::reader(&base).ok();
    (base, Other { env: other, protected: true }, None)
}

#[derive(Debug, PartialEq)]
enum Route {
    Own,
    Other,
    /// The operation lives in the protected store and this process has no administrator rights.
    NeedsAdmin,
}

const NEEDS_ADMIN: &str = "this operation was made with administrator rights; restart Uniinstaller as administrator to change it";

/// Which store holds the operation. An id in both stores is refused (it needs two creates in the same millisecond from two processes).
fn route(own: &Env, other: &Other, op_id: &str) -> Res<Route> {
    s(ops::valid_op_id(op_id))?;
    let in_other = other.env.as_ref().is_some_and(|e| ops::exists(e, op_id));
    match (ops::exists(own, op_id), in_other) {
        (true, true) => Err("this operation id exists in both stores".into()),
        (false, true) if other.protected => Ok(Route::NeedsAdmin),
        (false, true) => Ok(Route::Other),
        _ => Ok(Route::Own),
    }
}

/// The environment a change to `op_id` runs on and whether that store is the protected one. A protected operation without rights is refused here.
fn target(own: &Env, other: &Other, op_id: &str) -> Res<(Env, bool)> {
    match route(own, other, op_id)? {
        Route::Own => Ok((own.clone(), own.protected)),
        Route::Other => Ok((other.env.clone().ok_or("the other store is not available")?, other.protected)),
        Route::NeedsAdmin => Err(NEEDS_ADMIN.into()),
    }
}

/// `protected` is never stored: the GUI sets it from the store the operation was read from.
fn mark(mut op: Operation, protected: bool) -> Operation {
    op.protected = protected;
    op
}

/// Newest first: an operation by its creation time, a broken manifest by the number in its id.
fn history_key(h: &HistoryEntry) -> u64 {
    match h {
        HistoryEntry::Ok { op } => op.created_ms,
        HistoryEntry::Broken { id, .. } => id.get(3..).and_then(|n| n.parse().ok()).unwrap_or(0),
    }
}

fn marked_history(env: &Env, protected: bool) -> uni_core::Result<Vec<HistoryEntry>> {
    Ok(ops::history(env)?.into_iter().map(|h| if let HistoryEntry::Ok { op } = h { HistoryEntry::Ok { op: Box::new(mark(*op, protected)) } } else { h }).collect())
}

/// The install trace in progress: the installer the user picked and, once begun, the session (the "before" snapshot).
#[derive(Default)]
struct TraceState {
    picked: Option<PathBuf>,
    session: Option<trace::Session>,
}

struct TraceSlot(Mutex<TraceState>);

/// The program file or folder the user picked for a forced removal ("remove by path"); the UI never sends a path back.
struct ForceSlot(Mutex<Option<PathBuf>>);

impl ForceSlot {
    fn get(&self) -> MutexGuard<'_, Option<PathBuf>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The last answer of `lock_holders`: the operation id and the holders shown for it. A close needs the PIDs the modal showed to equal it.
struct HolderSlot(Mutex<Option<(String, Vec<ItemHolders>)>>);

impl HolderSlot {
    fn get(&self) -> MutexGuard<'_, Option<(String, Vec<ItemHolders>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The holders a close may act on: the stored list for `op_id`, and only if the PIDs the UI confirmed (the modal's) are exactly its PIDs.
// shortcut: the close needs the PIDs the modal showed to equal the last list stored; a list that changed in between needs another look.
fn confirmed_holders(shown: Option<(String, Vec<ItemHolders>)>, op_id: &str, pids: Vec<u32>) -> Res<Vec<Holder>> {
    let Some((_, items)) = shown.filter(|(id, _)| id == op_id) else { return Err("look at the programs that hold the files again".into()) };
    let mut a: Vec<u32> = items.iter().flat_map(|i| i.holders.iter().map(|h| h.pid)).collect();
    a.sort_unstable();
    a.dedup();
    let mut b = pids;
    b.sort_unstable();
    b.dedup();
    if a != b {
        return Err("the list of programs changed; look at it again".into());
    }
    Ok(items.into_iter().flat_map(|i| i.holders).collect())
}

/// Program icons: the apps of every `list_apps` answer by id (the UI sends only ids), and PNG data URLs by icon file and index
/// (many hidden entries share one); None means no usable icon and the UI keeps the letter tile.
// shortcut: the cache lives for the session, so an updated program shows its old icon until the app restarts; key it by file time if that matters.
#[derive(Default)]
struct Icons {
    apps: HashMap<String, InstalledApp>,
    urls: HashMap<(PathBuf, i32), Option<String>>,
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
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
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
}

type Res<T> = Result<T, String>;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn s<T>(r: uni_core::Result<T>) -> Res<T> {
    r.map_err(|e| e.0)
}

#[tauri::command]
fn app_info(env: State<Env>, other: State<Other>, err: State<StoreError>) -> AppInfo {
    let protected_dir = if env.protected { Some(env.data_dir.clone()) } else { other.env.as_ref().filter(|_| other.protected).map(|e| e.data_dir.clone()) };
    AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        elevated: elevation::is_elevated(),
        sandbox: env.sandbox,
        data_dir: env.data_dir.clone(),
        boot_ms: ops::boot_ms(),
        protected: env.protected,
        protected_dir,
        store_error: err.0.clone(),
    }
}

#[tauri::command]
async fn list_apps(env: State<'_, Env>, icons: State<'_, IconSlot>, include_hidden: bool) -> Res<Vec<InstalledApp>> {
    let env = env.inner().clone();
    let apps = blocking(move || s(inventory::list_apps(&env, include_hidden))).await?;
    // extend, not replace: ids from an earlier hidden list keep working
    icons.get().apps.extend(apps.iter().map(|a| (a.id.clone(), a.clone())));
    Ok(apps)
}

/// The program's icon as a PNG data URL, or None (the UI keeps the letter tile). Read-only: icon resources are read as data.
#[tauri::command]
async fn app_icon(env: State<'_, Env>, icons: State<'_, IconSlot>, id: String) -> Res<Option<String>> {
    let env = env.inner().clone();
    let icons = icons.inner().clone();
    blocking(move || {
        let Some(app) = icons.get().apps.get(&id).cloned() else { return Ok(None) };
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

#[tauri::command]
async fn describe_app(env: State<'_, Env>, id: String) -> Res<AppDetails> {
    let env = env.inner().clone();
    blocking(move || s(ops::describe(&env, &id))).await
}

#[tauri::command]
async fn preview_plan(env: State<'_, Env>, id: String) -> Res<Plan> {
    let env = env.inner().clone();
    blocking(move || s(ops::preview(&env, &id))).await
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

/// The report is written into this process's own store; an operation of the other store is read first (reading needs no rights).
#[tauri::command]
async fn export_report(env: State<'_, Env>, other: State<'_, Other>, op_id: String) -> Res<PathBuf> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || match route(&env, &other, &op_id)? {
        Route::Own => s(ops::export_report(&env, &op_id)),
        Route::Other | Route::NeedsAdmin => {
            let from = other.env.as_ref().ok_or("the other store is not available")?;
            s(ops::export_op(&env, s(ops::load(from, &op_id))?))
        }
    })
    .await
}

/// begin + run_native in one blocking call; progress goes out as `native-progress` events.
#[tauri::command]
async fn uninstall(app: AppHandle, env: State<'_, Env>, stop: State<'_, StopFlag>, id: String, hidden_ok: bool) -> Res<Operation> {
    let env = env.inner().clone();
    let protected = env.protected;
    let flag = stop.0.clone();
    flag.store(false, Ordering::SeqCst);
    blocking(move || {
        let op = s(ops::begin(&env, &id, hidden_ok))?;
        let opts = RunOptions {
            stop: flag,
            on_poll: Some(Box::new(move |p| {
                let _ = app.emit("native-progress", p.to_vec());
            })),
            ..Default::default()
        };
        s(ops::run_native(&env, &op.id, &opts)).map(|o| mark(o, protected))
    })
    .await
}

#[tauri::command]
fn stop_waiting(stop: State<StopFlag>) {
    stop.0.store(true, Ordering::SeqCst);
}

#[tauri::command]
async fn scan_leftovers(env: State<'_, Env>, other: State<'_, Other>, op_id: String) -> Res<Operation> {
    let (env, protected) = target(&env, &other, &op_id)?;
    blocking(move || s(ops::scan_leftovers(&env, &op_id)).map(|o| mark(o, protected))).await
}

/// `plan_ms` is the creation time of the plan the user saw: a plan that was replaced in the meantime is refused.
#[tauri::command]
async fn apply(env: State<'_, Env>, other: State<'_, Other>, op_id: String, ids: Vec<String>, plan_ms: u64) -> Res<Operation> {
    let (env, protected) = target(&env, &other, &op_id)?;
    blocking(move || s(ops::apply_seen(&env, &op_id, plan_ms, &ids)).map(|o| mark(o, protected))).await
}

/// Who holds the files of the locked items (read-only). The answer is kept: a close acts only on what was shown.
#[tauri::command]
async fn lock_holders(env: State<'_, Env>, other: State<'_, Other>, slot: State<'_, HolderSlot>, op_id: String) -> Res<Vec<ItemHolders>> {
    let (env, _) = target(&env, &other, &op_id)?;
    let id = op_id.clone();
    let list = blocking(move || s(ops::lock_holders(&env, &id))).await?;
    *slot.get() = Some((op_id, list.clone()));
    Ok(list)
}

/// Closes the programs the modal listed and retries. The stored list is consumed: after a close the holders are looked up again.
#[tauri::command]
async fn close_and_retry(env: State<'_, Env>, other: State<'_, Other>, slot: State<'_, HolderSlot>, op_id: String, pids: Vec<u32>) -> Res<Closed> {
    let (env, protected) = target(&env, &other, &op_id)?;
    let confirmed = confirmed_holders(slot.get().take(), &op_id, pids)?;
    blocking(move || {
        let mut c = s(ops::close_and_retry(&env, &op_id, &confirmed))?;
        c.op = mark(c.op, protected);
        Ok(c)
    })
    .await
}

#[tauri::command]
async fn remind_after_reboot(env: State<'_, Env>, other: State<'_, Other>, op_id: String, on: bool) -> Res<Operation> {
    let (env, protected) = target(&env, &other, &op_id)?;
    blocking(move || s(ops::remind_after_reboot(&env, &op_id, on)).map(|o| mark(o, protected))).await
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

#[tauri::command]
async fn restore(env: State<'_, Env>, other: State<'_, Other>, op_id: String) -> Res<Operation> {
    let (env, protected) = target(&env, &other, &op_id)?;
    blocking(move || s(ops::restore(&env, &op_id)).map(|o| mark(o, protected))).await
}

/// Both stores, newest first; an operation of the protected store carries `protected`.
#[tauri::command]
async fn history(env: State<'_, Env>, other: State<'_, Other>) -> Res<Vec<HistoryEntry>> {
    let (env, other) = (env.inner().clone(), other.inner().clone());
    blocking(move || {
        let mut all = s(marked_history(&env, env.protected))?;
        if let Some(e) = &other.env {
            all.extend(s(marked_history(e, other.protected))?);
        }
        all.sort_by_key(|h| std::cmp::Reverse(history_key(h)));
        Ok(all)
    })
    .await
}

#[tauri::command]
fn open_in_explorer(path: String) -> Res<()> {
    let p = PathBuf::from(&path);
    // Trust boundary: the string goes into a raw command line.
    if path.contains('"') || path.chars().any(|c| (c as u32) < 0x20) || !paths::is_local_abs(&p) {
        return Err("invalid path".into());
    }
    let mut cmd = std::process::Command::new("explorer.exe");
    if p.exists() {
        cmd.raw_arg(format!("/select,\"{path}\""));
    } else {
        cmd.raw_arg(format!("\"{}\"", p.parent().map(|x| x.display().to_string()).unwrap_or(path.clone())));
    }
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn restart_as_admin(app: AppHandle, env: State<Env>) -> Res<()> {
    if env.sandbox {
        return Err("not available in sandbox mode: the elevated process would lose UNIINSTALLER_SANDBOX".into());
    }
    s(elevation::relaunch_elevated())?;
    app.exit(0);
    Ok(())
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
    let sandbox_dir = env.sandbox.then(|| env.data_dir.parent().map(PathBuf::from)).flatten();
    let picked = blocking(move || {
        let mut d = app.dialog().file().set_title(title);
        if !folder {
            d = d.add_filter(filter, &["exe", "lnk"]);
        }
        if let Some(w) = app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        if let Some(dir) = sandbox_dir {
            d = d.set_directory(dir);
        }
        Ok(if folder { d.blocking_pick_folder() } else { d.blocking_pick_file() }.and_then(|f| f.into_path().ok()))
    })
    .await?;
    if picked.is_some() {
        *slot.get() = picked.clone();
    }
    Ok(picked)
}

/// Read-only identity check of the picked path (`force::check`).
#[tauri::command]
async fn force_check(env: State<'_, Env>, slot: State<'_, ForceSlot>) -> Res<ForceCheck> {
    let env = env.inner().clone();
    let path = slot.get().clone().ok_or("choose a program or a folder first")?;
    blocking(move || s(force::check(&env, &path))).await
}

/// begin_forced, then the uninstaller the user chose (if any); progress goes out as `native-progress` events.
#[tauri::command]
async fn force_run(app: AppHandle, env: State<'_, Env>, stop: State<'_, StopFlag>, slot: State<'_, ForceSlot>, name: String, publisher: Option<String>, uninstaller: Option<PathBuf>) -> Res<Operation> {
    let env = env.inner().clone();
    let protected = env.protected;
    let flag = stop.0.clone();
    flag.store(false, Ordering::SeqCst);
    let path = slot.get().clone().ok_or("choose a program or a folder first")?;
    blocking(move || {
        let op = s(ops::begin_forced(&env, &path, &name, publisher.as_deref(), uninstaller.as_deref()))?;
        if op.launch.exe.as_os_str().is_empty() {
            return Ok(mark(op, protected));
        }
        let opts = RunOptions {
            stop: flag,
            on_poll: Some(Box::new(move |p| {
                let _ = app.emit("native-progress", p.to_vec());
            })),
            ..Default::default()
        };
        s(ops::run_native(&env, &op.id, &opts)).map(|o| mark(o, protected))
    })
    .await
}

/// Takes the "before" snapshot of the picked installer's trace (read-only).
#[tauri::command]
async fn trace_begin(env: State<'_, Env>, slot: State<'_, TraceSlot>) -> Res<TraceBegun> {
    let env = env.inner().clone();
    let path = {
        let st = slot.get();
        if st.session.is_some() {
            return Err("a trace is already in progress".into());
        }
        st.picked.clone().ok_or("choose an installer first")?
    };
    let session = blocking(move || {
        let launch = s(trace::installer_launch(&env, &path))?;
        s(trace::begin(&env, launch))
    })
    .await?;
    let begun = TraceBegun { objects: session.before.objects, ms: session.before.ms };
    slot.get().session = Some(session);
    Ok(begun)
}

/// Runs the installer and waits for its whole process tree; progress goes out as `native-progress` events.
#[tauri::command]
async fn trace_install(app: AppHandle, env: State<'_, Env>, stop: State<'_, StopFlag>, slot: State<'_, TraceSlot>) -> Res<NativeRun> {
    let env = env.inner().clone();
    let flag = stop.0.clone();
    flag.store(false, Ordering::SeqCst);
    let mut session = slot.get().session.take().ok_or("no trace in progress")?;
    let (session, result) = tauri::async_runtime::spawn_blocking(move || {
        let opts = RunOptions {
            stop: flag,
            on_poll: Some(Box::new(move |p| {
                let _ = app.emit("native-progress", p.to_vec());
            })),
            ..Default::default()
        };
        let r = trace::install(&env, &mut session, &opts);
        (session, r)
    })
    .await
    .map_err(|e| e.to_string())?;
    let run = session.native.clone();
    slot.get().session = Some(session);
    s(result)?;
    run.ok_or_else(|| "the installer did not run".to_string())
}

/// Takes the "after" snapshot, saves the journal and returns what it holds. The session is consumed either way.
#[tauri::command]
async fn trace_finish(env: State<'_, Env>, slot: State<'_, TraceSlot>) -> Res<TraceSummary> {
    let env = env.inner().clone();
    let session = slot.get().session.take().ok_or("no trace in progress")?;
    if session.native.is_none() {
        slot.get().session = Some(session);
        return Err("the installer has not run yet".into());
    }
    blocking(move || Ok(trace::summary(&s(trace::finish(&env, session))?))).await
}

#[tauri::command]
fn trace_cancel(slot: State<TraceSlot>) {
    *slot.get() = TraceState::default();
}

/// The UI ignores errors here (offline, no release yet).
#[tauri::command]
async fn update_check(app: AppHandle) -> Res<Option<String>> {
    use tauri_plugin_updater::UpdaterExt;
    let u = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?;
    Ok(u.map(|u| u.version))
}

/// On Windows the plugin launches the NSIS installer and exits the process itself.
// shortcut: the updater has no rollback and its end-to-end check (0.1.0 -> 0.1.1) is manual,
// add a rollback path if a broken release ever ships.
#[tauri::command]
async fn update_install(app: AppHandle, slot: State<'_, TraceSlot>) -> Res<()> {
    use tauri_plugin_updater::UpdaterExt;
    if ops::is_busy() || slot.get().session.is_some() {
        return Err("operation in progress".into());
    }
    if let Some(u) = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())? {
        u.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() {
    let base = match Env::from_process_env() {
        Ok(e) => e,
        Err(e) => {
            // Fail closed: an invalid sandbox variable never falls back to the real system.
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let (env, other, store_error) = stores(base);
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .manage(env)
        .manage(other)
        .manage(StoreError(store_error))
        .manage(StopFlag(Arc::new(AtomicBool::new(false))))
        .manage(TraceSlot(Mutex::new(TraceState::default())))
        .manage(ForceSlot(Mutex::new(None)))
        .manage(HolderSlot(Mutex::new(None)))
        .manage(IconSlot::default())
        .invoke_handler(tauri::generate_handler![
            app_info,
            list_apps,
            app_icon,
            describe_app,
            preview_plan,
            export_plan,
            export_report,
            uninstall,
            stop_waiting,
            scan_leftovers,
            apply,
            lock_holders,
            close_and_retry,
            remind_after_reboot,
            reboot_continuations,
            restore,
            history,
            open_in_explorer,
            restart_as_admin,
            pick_installer,
            force_pick,
            force_check,
            force_run,
            trace_begin,
            trace_install,
            trace_finish,
            trace_cancel,
            update_check,
            update_install
        ])
        .run(tauri::generate_context!())
        .expect("error while running the application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    fn holder(pid: u32) -> Holder {
        Holder { pid, started: 1, name: "x".into(), image: "x.exe".into(), service: None, kind: HolderKind::MainWindow, block: None }
    }

    fn item(pids: &[u32]) -> ItemHolders {
        ItemHolders { candidate_id: "c".into(), files: 1, folders: 0, truncated: false, holders: pids.iter().map(|p| holder(*p)).collect(), reasons: 0, error: None }
    }

    /// The close acts only on the stored list for this operation, and only if the confirmed PIDs are exactly its PIDs.
    #[test]
    fn close_needs_the_pids_that_were_shown() {
        let shown = || Some(("op-1".to_string(), vec![item(&[10, 11]), item(&[11])]));
        assert!(confirmed_holders(None, "op-1", vec![10, 11]).is_err(), "nothing was shown");
        assert!(confirmed_holders(shown(), "op-2", vec![10, 11]).is_err(), "another operation");
        assert!(confirmed_holders(shown(), "op-1", vec![]).is_err(), "nothing confirmed");
        assert!(confirmed_holders(shown(), "op-1", vec![10]).is_err(), "fewer than shown");
        assert!(confirmed_holders(shown(), "op-1", vec![10, 11, 12]).is_err(), "more than shown");
        assert!(confirmed_holders(shown(), "op-1", vec![10, 12]).is_err(), "other pid");
        let ok = confirmed_holders(shown(), "op-1", vec![11, 10, 10]).unwrap();
        assert_eq!(ok.iter().map(|h| h.pid).collect::<Vec<_>>(), vec![10, 11, 11]);
    }

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A sandbox environment on a fresh temp folder (no registry or sandbox seed is needed to route by manifest files).
    fn store_env(tag: &str) -> (Env, PathBuf) {
        let root = std::env::temp_dir().join(format!("uni-route-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&root).unwrap();
        (Env::sandbox(&root, tag), root)
    }

    fn put(e: &Env, id: &str) {
        let d = e.data_dir.join("operations").join(id);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("manifest.json"), "{}").unwrap();
    }

    /// An operation is changed in the store that holds it; an id in both stores or an invalid id is refused.
    #[test]
    fn route_table() {
        let ((own, r1), (o, r2)) = (store_env("route_own"), store_env("route_other"));
        put(&own, "op-1");
        put(&o, "op-2");
        put(&own, "op-3");
        put(&o, "op-3");
        let other = |protected| Other { env: Some(o.clone()), protected };
        for protected in [true, false] {
            let other = other(protected);
            assert_eq!(route(&own, &other, "op-1"), Ok(Route::Own));
            assert_eq!(route(&own, &other, "op-2"), Ok(if protected { Route::NeedsAdmin } else { Route::Other }));
            assert!(route(&own, &other, "op-3").unwrap_err().contains("both stores"));
            assert_eq!(route(&own, &other, "op-9"), Ok(Route::Own), "an unknown id is the own store's to refuse");
            assert!(route(&own, &other, "x").is_err());
            assert!(route(&own, &other, r"..\op-2").is_err());
        }
        let none = Other { env: None, protected: true };
        assert_eq!(route(&own, &none, "op-2"), Ok(Route::Own), "no other store: nothing to route to");
        assert_eq!(target(&own, &other(true), "op-2").unwrap_err(), NEEDS_ADMIN);
        assert!(target(&own, &other(false), "op-2").is_ok_and(|(e, p)| e.data_dir == o.data_dir && !p));
        assert!(target(&own, &other(true), "op-1").is_ok_and(|(e, p)| e.data_dir == own.data_dir && !p));
        let _ = (std::fs::remove_dir_all(r1), std::fs::remove_dir_all(r2));
    }

    /// A broken manifest sorts by the number in its id, a readable one by its creation time.
    #[test]
    fn history_sort_key() {
        let broken = |id: &str| HistoryEntry::Broken { id: id.into(), path: PathBuf::new(), error: String::new() };
        assert_eq!(history_key(&broken("op-1700")), 1700);
        assert_eq!(history_key(&broken("x")), 0);
    }

    /// The core protects the WebView2 profile folder named after the Tauri identifier; keep both equal.
    #[test]
    fn identifier_matches_core() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], uni_core::env::APP_IDENTIFIER);
    }
}
