//! Operations: describe, preview, uninstall flow, apply, restore, history.
//! Every destructive step is journalled in `manifest.json` before it happens, so an interrupted run can be restored.
use crate::command::parse_uninstall;
use crate::env::Env;
use crate::inventory::{entry_state, find_app, list_apps, list_programs};
use crate::model::*;
use crate::native::{RunOptions, alive, run_uninstaller};
use crate::paths::{self, io_status, is_canonical, is_inside, norm, restore_path};
use crate::registry;
use crate::rm;
use crate::safety::{Anchors, ext_base, handler_base, path_blocks, program_protected, real_folders, registry_blocks, service_blocks, task_blocks, type_base, zone_root_of};
use crate::scan::{Ctx, anchors_of, data_volume, evaluate};
use crate::settings;
use crate::sysobj;
use crate::trace;
use crate::{Error, Result, now_ms};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

mod history;
use crate::volume;
use history::history_while_current;
mod broken;
pub use broken::*;
mod browser;
pub use browser::begin_browser;
pub(crate) use browser::{begin_browser_machine, judge};
mod package;
pub use package::*;
mod provision;
pub use provision::*;
mod quiet_run;
pub use quiet_run::*;
mod manager_run;
pub use manager_run::*;
mod leftovers;
pub use leftovers::*;
pub mod recovery;
pub mod restore_check;

// shortcut: `OP_LOCK` is per process and `lock_op`'s file lock is per operation: a window that holds an operation's lock longer than
// `OP_BUSY_WAIT` (an uninstaller run, a Restart Manager shutdown) makes another window answer `OP_BUSY` instead of waiting; what stays
// unserialised across processes is the start-up sweep's own rule (`other_instance_running`) and batch records (one writer each); upgrade:
// a wait with a cancel button if users hit it.
static OP_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn lock() -> MutexGuard<'static, ()> {
    OP_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

pub const OP_BUSY: &str = "another Uniinstaller window is working on this operation; try again when it finishes";
/// How long `lock_op` waits for another process that holds the operation before it answers `OP_BUSY`.
const OP_BUSY_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// `OP_LOCK` plus an exclusive handle on `operations\<op>\lock`. Fields drop in order: the file first, so a waiting thread of this process
/// finds it free the moment it gets the mutex.
pub(crate) struct OpGuard {
    _f: Option<fs::File>,
    _m: MutexGuard<'static, ()>,
}

/// The per-operation lock: `OP_LOCK` first (inside one process), then the lock file (between processes, windows and helpers on one store). It is
/// taken before `load`, so the copy a caller loads is the latest one. The handle is released when the guard drops or the process dies, so a
/// lock is never stale. An operation folder that does not exist takes no file (the caller's `load` fails as it always did). Nothing is ever
/// written to the file; it is opened as itself, never through a link.
pub(crate) fn lock_op(env: &Env, op_id: &str) -> Result<OpGuard> {
    let m = lock();
    let dir = op_dir(env, op_id);
    // a folder that cannot be looked at is not "no folder": the lock file is then taken (or refused) as usual
    if paths::absent(&dir) {
        return Ok(OpGuard { _f: None, _m: m });
    }
    Ok(OpGuard { _f: Some(hold_lock_file(&dir.join("lock"), OP_BUSY)?), _m: m })
}

/// An exclusive handle on a lock file (created when missing), retried for `OP_BUSY_WAIT`; `busy` is the error when another handle keeps it.
/// Also used by `settings::set` for `settings.lock`.
pub(crate) fn hold_lock_file(path: &Path, busy: &str) -> Result<fs::File> {
    hold_lock_file_for(path, busy, OP_BUSY_WAIT)
}

/// `hold_lock_file` that gives up after `wait` (zero: one try).
pub(crate) fn hold_lock_file_for(path: &Path, busy: &str, wait: std::time::Duration) -> Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let started = std::time::Instant::now();
    loop {
        // share_mode(0): no other handle at all; FILE_FLAG_OPEN_REPARSE_POINT: a planted link is opened as itself.
        match fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).custom_flags(0x0020_0000).open(path) {
            Ok(f) => return Ok(f),
            Err(e) if matches!(e.raw_os_error(), Some(32 | 33)) => {
                if started.elapsed() >= wait {
                    return Err(Error(busy.into()));
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// True while a mutating operation is running (used to refuse an update install).
pub fn is_busy() -> bool {
    matches!(OP_LOCK.try_lock(), Err(TryLockError::WouldBlock))
}

pub const ELEVATED_USER_STORE: &str = "with administrator rights, Uniinstaller changes the system only through its protected store";
/// May a process with this environment and token change the system? An elevated process works only on the protected store.
pub(crate) fn elevated_store_ok(sandbox: bool, protected: bool, elevated: bool) -> bool {
    sandbox || protected || !elevated
}

/// An elevated process works only on the protected store; user-store operations are read-only there (docs/elevation.md).
pub(crate) fn store_guard(env: &Env) -> Result<()> {
    if elevated_store_ok(env.sandbox, env.protected, crate::elevation::is_elevated()) { Ok(()) } else { Err(Error(ELEVATED_USER_STORE.into())) }
}

// shortcut: destructive operations refuse any non-sandbox Env in debug builds, so `tauri dev` and `cargo run` never
// uninstall real programs; this is intended, keep it.
pub(crate) fn guard(env: &Env) -> Result<()> {
    if cfg!(debug_assertions) && !env.sandbox {
        return Err(Error("debug build: destructive operations run only in sandbox mode".into()));
    }
    store_guard(env)
}

/// `^op-[0-9]{1,20}$` without a regex crate.
pub fn valid_op_id(id: &str) -> Result<()> {
    match id.strip_prefix("op-") {
        Some(n) if (1..=20).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) => Ok(()),
        _ => Err(Error("invalid operation id".into())),
    }
}

fn ops_dir(env: &Env) -> PathBuf {
    env.data_dir.join("operations")
}
fn op_dir(env: &Env, id: &str) -> PathBuf {
    ops_dir(env).join(id)
}
fn manifest_path(env: &Env, id: &str) -> PathBuf {
    op_dir(env, id).join("manifest.json")
}

/// Whether `env`'s store holds a manifest for this id (the GUI routes an operation to the store it lives in).
pub fn exists(env: &Env, op_id: &str) -> bool {
    valid_op_id(op_id).is_ok() && paths::look(&manifest_path(env, op_id)) == paths::Look::File
}

#[derive(Debug, PartialEq)]
pub enum Route {
    Own,
    Other,
    /// The operation lives in the protected store and this process has no administrator rights: only the helper may change it.
    Helper,
}

/// Which store holds the operation. An id in both stores is refused (it needs two creates in the same millisecond from two processes).
pub fn route(own: &Env, other: &crate::store::Other, op_id: &str) -> Result<Route> {
    valid_op_id(op_id)?;
    let in_other = other.env.as_ref().is_some_and(|e| exists(e, op_id));
    match (exists(own, op_id), in_other) {
        (true, true) => Err(Error("this operation id exists in both stores".into())),
        (false, true) if other.protected => Ok(Route::Helper),
        (false, true) => Ok(Route::Other),
        _ => Ok(Route::Own),
    }
}

/// Read an operation from either store. Even a route that needs a helper for changes
/// is read locally. The store, never a field read from the manifest, tells us its origin.
pub fn load_routed(own: &Env, other: &crate::store::Other, op_id: &str) -> Result<(Operation, bool)> {
    let (env, protected) = match route(own, other, op_id)? {
        Route::Own => (own, own.protected),
        Route::Other | Route::Helper => (other.env.as_ref().ok_or_else(|| Error("the other store is not available".into()))?, other.protected),
    };
    Ok((load(env, op_id)?, protected))
}

// shortcut: manifests store registry backups in clear text; encrypt with DPAPI if settings keys with tokens become common.
// shortcut: operations made without administrator rights live in the user-writable store, and an elevated process treats them as read-only, so
// the admin-only items of an operation made by 0.3.x's elevated GUI (its backups sit in that store) can be restored only by copying from its
// `q` folder by hand; remove this note after 1.0.
// shortcut: operations made without rights cannot be continued with rights (no adoption); "remove by path" is the one-click route (`force_start` prefills
// the install folder, docs/force.md). Upgrade: an adopt step that rescans.
// shortcut: install traces: an elevated process uses only journals in the protected store, journals made without rights are not used;
// upgrade by tracing through the helper (docs/elevation.md).
// shortcut: a quarantined payload keeps its original ACL, so a payload that was user-writable can be edited inside the store; if its
// destination has since become admin-only, an elevated restore or merge places the edited content there; upgrade: reset the payload ACL on
// quarantine, or restore by copy plus inherit.
pub fn save(env: &Env, op: &Operation) -> Result<()> {
    valid_op_id(&op.id)?;
    // Display projections must never survive a round trip through a journal.
    let mut stored;
    let op = if op.recovery.is_some() || op.protected || op.backup_bytes != 0 {
        stored = op.clone();
        stored.protected = false;
        stored.backup_bytes = 0;
        stored.recovery = None;
        &stored
    } else { op };
    let journal_error = |e: std::io::Error| {
        if op.schema == VOLUME_SCHEMA && matches!(e.raw_os_error(), Some(39 | 112)) {
            Error(volume::NO_SPACE.into())
        } else { Error::from(e) }
    };
    let dir = op_dir(env, &op.id);
    fs::create_dir_all(&dir).map_err(journal_error)?;
    paths::write_record(&manifest_path(env, &op.id), &[&serde_json::to_vec_pretty(op)?]).map_err(journal_error)?;
    Ok(())
}

pub fn load(env: &Env, op_id: &str) -> Result<Operation> {
    valid_op_id(op_id)?;
    let text = fs::read_to_string(manifest_path(env, op_id))?;
    parse_manifest(op_id, &text)
}

fn parse_manifest(op_id: &str, text: &str) -> Result<Operation> {
    let op: Operation = serde_json::from_str(text)?;
    if op.id != op_id {
        return Err(Error("manifest id does not match its folder".into()));
    }
    if op.schema > VOLUME_SCHEMA {
        return Err(Error("written by a newer version of Uniinstaller".into()));
    }
    crate::volume::validate(&op)?;
    Ok(op)
}

/// `load` for every flow that is not a provision flow: a provision operation (docs/provisioned.md) has no uninstaller, no plan, no backup and no items, so
/// no generic step may act on it. One check for all of them, so a new generic entry point cannot forget it (`generic_flows_refuse_provision_ops` lists them).
pub(crate) fn load_generic(env: &Env, op_id: &str) -> Result<Operation> {
    let op = load(env, op_id)?;
    if is_provision_op(&op) { Err(Error(PROV_OP.into())) } else { Ok(op) }
}

/// The code why the launch's manager command may not run in this process, if it has one and it may not.
fn refused(env: &Env, launch: Option<&Launch>) -> Option<String> {
    let run = launch?.manager.as_ref()?;
    crate::manager::can_run(env, run, crate::manager::RunCtx::of(env)).err().map(|e| e.0)
}

pub fn describe(env: &Env, app_id: &str) -> Result<AppDetails> {
    describe_with(env, app_id, None)
}

/// `describe` for a request that describes many programs: `programs` is the one read of `inventory::registry_programs` they share, taken instead of reading
/// the list again for each registry id (15 ms of its 18 ms are that read); any other id is found as `describe` finds it. The snapshot lives for one request.
pub(crate) fn describe_with(env: &Env, app_id: &str, programs: Option<&[InstalledApp]>) -> Result<AppDetails> {
    let app = match programs.filter(|_| crate::inventory::is_registry_id(app_id)) {
        Some(all) => all.iter().find(|a| a.id == app_id).cloned().ok_or_else(|| Error(format!("program not found: {app_id}")))?,
        None => find_app(env, app_id)?,
    };
    // A family only provisioned has no package of the current user: nothing to remove, only to stop installing for new users (docs/provisioned.md).
    if app.hidden == Some(HiddenReason::ProvisionedOnly) {
        return Ok(AppDetails { app, launch: None, launch_error: Some(provision::PROV_ONLY.into()), trace: None, manager_refused: None, pkg_non_removable: false, uninstaller_gone: None });
    }
    if let Some(p) = &app.package {
        // A package has no uninstall command: the "launch" only binds the version the user saw (`package_full_name`); a blocked kind is a
        // `launch_error` code (docs/store-apps.md, D3).
        let blocked = crate::msix::block_code(env, &app)?;
        let launch = blocked.is_none().then(|| Launch {
            raw: String::new(),
            exe: PathBuf::new(),
            args: String::new(),
            argv: vec![],
            msi_product: None,
            package_full_name: Some(p.full_name.clone()),
            ..Default::default()
        });
        let pkg_non_removable = crate::msix::likely_non_removable(p);
        return Ok(AppDetails { app, launch, launch_error: blocked, trace: None, manager_refused: None, pkg_non_removable, uninstaller_gone: None });
    }
    // A Scoop or Chocolatey program without an Uninstall entry: the manager's command is its launch (docs/package-managers.md).
    if crate::manager::is_manager_id(&app.id) {
        let (launch, launch_error) = match crate::manager::launch_of(env, &app) {
            Ok(l) => (Some(l), None),
            Err(e) => (None, Some(e)),
        };
        let manager_refused = refused(env, launch.as_ref());
        return Ok(AppDetails { app, launch, launch_error, trace: None, manager_refused, pkg_non_removable: false, uninstaller_gone: None });
    }
    let (launch, launch_error) = match app.uninstall_string.as_deref() {
        None => (None, Some("no uninstall command".to_string())),
        Some(raw) => match parse_uninstall(raw, &env.folders.system_dir, app.product_code.as_deref()) {
            // A launcher game (Steam): what the launcher's own files say about it, or a code that makes `begin` refuse (docs/launchers.md).
            Ok(mut l) => match crate::launcher::detect(&l, app.install_location.as_deref()) {
                Ok(g) => {
                    l.launcher = g;
                    // The installer type and the command without windows, by evidence (docs/quiet.md); a launcher game gets none.
                    (l.kind, l.quiet) = crate::quiet::detect(env, &app, &l);
                    // the manager's own command as an alternative the user may choose (a Chocolatey program with a one-to-one mapping)
                    l.manager = crate::manager::alt_run(env, &app);
                    (Some(l), None)
                }
                Err(code) => (None, Some(code)),
            },
            // a winget portable package's entry names `winget` itself: the command is rebuilt from the key name (docs/package-managers.md, 2G)
            Err(e) => match crate::manager::winget::portable_launch(env, &app) {
                Some(l) => (Some(l), None),
                None => (None, Some(e)),
            },
        },
    };
    let trace = trace::find_for(env, &app, false).map(|x| x.1);
    let manager_refused = refused(env, launch.as_ref());
    // the file the command names is gone: the card offers the leftovers of the program instead of an uninstall (`leftovers::uninstallers_gone`)
    let uninstaller_gone = if launch_error.as_deref() == Some(crate::command::EXE_NOT_FOUND) { leftovers::gone_of(env, &app, programs) } else { None };
    Ok(AppDetails { app, launch, launch_error, trace, manager_refused, pkg_non_removable: false, uninstaller_gone })
}

/// Every other listed program, hidden ones included (an entry Apps & Features hides is still installed software that may own what we
/// would remove): the app itself (same id or an intersecting source) is removed.
///
/// Store and MSIX packages are other apps too (docs/store-apps.md, D4), except frameworks (they own no folder a program could touch) and a sparse
/// package whose external folder is the target's own install or derived folder (a program's Windows 11 menu identity must not block that program's
/// own settings). A package read that fails does not stop the scan: the registry list is returned with the error, which the plan records
/// (`Plan.packages_unread`) and which preselects nothing.
pub(crate) fn others(env: &Env, app: &InstalledApp) -> Result<(Vec<InstalledApp>, Unread)> {
    // shortcut: every scan reads the packages again. Only app entries, logos and installation dates
    // are omitted for ownership. Keep the read live and remeasure before omitting any more fields.
    let mut v: Vec<InstalledApp> = list_programs(env, true)?.into_iter().filter(|a| a.id != app.id && !a.sources.iter().any(|s| app.sources.iter().any(|x| x.same(s)))).collect();
    let own = crate::scan::own_folder(env, app);
    let unread = match crate::msix::for_ownership(env) {
        Ok(pk) => {
            v.extend(pk.into_iter().filter(|p| {
                let pi = p.package.as_ref();
                p.id != app.id
                    && p.hidden != Some(HiddenReason::Framework)
                    && !pi.and_then(|x| x.external_path.as_deref()).is_some_and(|e| own.as_deref().is_some_and(|o| paths::same_or_inside(e, o)))
            }));
            None
        }
        Err(e) => Some(e.0),
    };
    // Scoop and Chocolatey programs own folders too (docs/package-managers.md): read in every process, whatever its rights (B4)
    v.extend(crate::manager::scoop::read(env).into_iter().filter(|a| a.id != app.id));
    let mut choco = Vec::new();
    let managers_unread = crate::manager::choco::attach(env, &mut choco, true);
    v.extend(choco.into_iter().filter(|a| a.id != app.id));
    Ok((v, (unread, managers_unread)))
}

/// Why the Store and MSIX packages, and Chocolatey, could not be read: a plan made then says so.
type Unread = (Option<String>, Option<String>);

/// A plan made while the packages or Chocolatey could not be read says so and preselects nothing (D4).
fn note_unread(plan: &mut Plan, unread: Unread) {
    if unread.0.is_some() || unread.1.is_some() {
        plan.candidates.iter_mut().for_each(|c| c.selected = false);
    }
    plan.packages_unread = unread.0;
    plan.managers_unread = unread.1;
}

/// Whether an operation (or app id) is a Store or MSIX package removal. Derived from the id alone, so an operation re-saved by an older build
/// (which drops `app.package` and `launch.packageFullName`) is still recognised.
pub fn is_package_op(op: &Operation) -> bool {
    crate::msix::family_of_id(&op.app.id).is_some()
}

/// Whether an operation deletes broken startup entries (docs/startup.md). Derived from the app id too, so an operation re-saved by an older build
/// (which drops `startup`) is still recognised.
pub fn is_startup_op(op: &Operation) -> bool {
    op.startup.is_some() || op.app.id.starts_with(STARTUP_ID)
}

/// The id prefix of the synthetic app of a startup-entries operation.
pub const STARTUP_ID: &str = "startup:";

/// Whether an operation deletes browser registry entries picked in the manager (docs/browser-extensions.md). Derived from the app id too, so an
/// operation re-saved by an older build (which drops `browser`) is still recognised.
pub fn is_browser_op(op: &Operation) -> bool {
    op.browser.is_some() || op.app.id.starts_with(crate::browser::MANAGER_ID)
}

/// Whether an operation is a provision operation: Windows stops installing a package for new users (docs/provisioned.md). Derived from the app id too, so an
/// operation re-saved by an older build is still recognised (such a build refuses the schema-4 manifest in the first place).
pub fn is_provision_op(op: &Operation) -> bool {
    op.provision.is_some() || op.app.id.starts_with(provision::PROV_ID)
}

/// Only ordinary and forced removals accept manual overrides. The same gate drives the review and apply.
pub(crate) fn allows_lifts(op: &Operation) -> bool {
    !(is_startup_op(op) || is_browser_op(op) || is_package_op(op) || is_provision_op(op))
}

pub(crate) fn plan_blocked(c: &Candidate) -> bool {
    !c.blocks.is_empty() || c.tier == Tier::Blocked
}

/// Dry run, read-only.
pub fn preview(env: &Env, app_id: &str) -> Result<Plan> {
    preview_while_current(env, app_id, &AtomicBool::new(false))
}

/// Only used for a dry run. The review and all writes always finish their journal protocol.
// shortcut: a running Windows call or scan drains before its slot is reused. Split the scan if measured cancellation stalls.
pub fn preview_while_current(env: &Env, app_id: &str, stop: &AtomicBool) -> Result<Plan> {
    crate::read_checkpoint(stop)?;
    let d = describe(env, app_id)?;
    crate::read_checkpoint(stop)?;
    // the reads that do not depend on the other programs start now and run while `others` reads the package list (docs/research-results.md, section 12)
    let pre = crate::scan::prefetch(env, &d.app, d.launch.as_ref(), None, None);
    let reads = || {
        let others = others(env, &d.app)?;
        crate::read_checkpoint(stop)?;
        let trace = trace::find_for(env, &d.app, false);
        crate::read_checkpoint(stop)?;
        Ok((others, trace))
    };
    let ((others, unread), tr) = match reads() {
        Ok(reads) => reads,
        Err(e) => {
            pre.finish_preview();
            return Err(e);
        }
    };
    let mut plan = crate::scan::scan_pre(env, &d.app, d.launch.as_ref(), &others, true, tr.as_ref().filter(|(_, u)| u.trusted).map(|(j, _)| j), None, None, None, &[], &[], &[], pre, false, true)?;
    crate::read_checkpoint(stop)?;
    plan.trace = tr.map(|(_, u)| u);
    note_unread(&mut plan, unread);
    Ok(plan)
}

/// Stable id of a target; the same across rescans.
pub fn target_key(t: &Target) -> String {
    let rp = |k: &RegPath| {
        let h = match k.hive {
            Hive::Hklm => "hklm",
            Hive::Hkcu => "hkcu",
            Hive::Hku => "hku",
        };
        let v = if k.view == View::V64 { "64" } else { "32" };
        format!("{h}{v}:{}", k.path.to_lowercase())
    };
    match t {
        Target::Path { path, .. } => format!("path:{}", norm(path)),
        Target::RegKey { key } => format!("key:{}", rp(key)),
        Target::RegValue { key, name } => format!("value:{}|{}", rp(key), name.to_lowercase()),
        Target::RegRevert { key, name, .. } => format!("revert:{}|{}", rp(key), name.to_lowercase()),
        Target::Service { name } => format!("service:{}", name.to_lowercase()),
        Target::Task { path } => format!("task:{}", path.to_lowercase()),
        Target::FirewallRule { id } => format!("firewall:{}", id.to_lowercase()),
    }
}

pub fn safe_file_name(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).take(80).collect()
}

fn strip_payloads(i: &Ident) -> Ident {
    match i {
        Ident::Key { .. } | Ident::Value { .. } | Ident::Service { .. } | Ident::Task { .. } | Ident::Rule { .. } => Ident::None {},
        other => other.clone(),
    }
}

/// Exports never carry registry data: a revert's previous value is cleared like the identity payloads.
fn strip_target(t: &mut Target) {
    if let Target::RegRevert { previous, .. } = t {
        previous.data.clear();
    }
}

/// Registry data out of a plan: identity payloads and a revert's previous value (exports and a deleted backup).
fn strip_plan(p: &mut Plan) {
    for c in &mut p.candidates {
        c.ident = strip_payloads(&c.ident);
        c.volume = None;
        strip_target(&mut c.target);
    }
}

fn write_json(path: &Path, value: &impl serde::Serialize) -> Result<()> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d)?;
    }
    fs::write(path, serde_json::to_string_pretty(value)?)?;
    Ok(())
}

/// `data_dir\plans\<app>-<ms>.json`, registry payloads stripped.
pub fn export_plan(env: &Env, plan: &Plan) -> Result<PathBuf> {
    let mut p = plan.clone();
    strip_plan(&mut p);
    let path = env.data_dir.join("plans").join(format!("{}-{}.json", safe_file_name(&plan.app_id), now_ms()));
    write_json(&path, &p).map_err(|e| Error(format!("cannot write the plan: {e}")))?;
    Ok(path)
}

/// `data_dir\reports\<op>.json`, registry backups and payloads stripped.
pub fn export_report(env: &Env, op_id: &str) -> Result<PathBuf> {
    let mut op = load(env, op_id)?;
    op.protected = env.protected;
    export_op(env, op)
}

/// `export_report` for an operation loaded from another store (the protected one): the report goes into `env`'s own `reports\`.
pub fn export_op(env: &Env, op: Operation) -> Result<PathBuf> {
    let op_id = op.id.clone();
    valid_op_id(&op_id)?;
    let protected = op.protected;
    let mut op = recovery::present(op, protected);
    for i in &mut op.items {
        i.payload_id = None;
        i.volume_backup = None;
        i.reg_backup = None;
        strip_target(&mut i.target);
    }
    if let Some(p) = &mut op.plan {
        strip_plan(p);
    }
    let path = env.data_dir.join("reports").join(format!("{}.json", safe_file_name(&op_id)));
    write_json(&path, &op).map_err(|e| Error(format!("cannot write the report: {e}")))?;
    Ok(path)
}

/// `data_dir\reports\programs-<ms>.<ext>`: the program list as the window shows it (roadmap row 3m). The page builds the text, so its column
/// names stay in `ui/strings.js`; a CSV gets a UTF-8 BOM, which Excel needs to read it as UTF-8.
pub fn export_list(env: &Env, ext: &str, text: &str) -> Result<PathBuf> {
    let bom = match ext {
        "csv" => "\u{feff}",
        "html" => "",
        _ => return Err(Error(format!("unknown export format: {ext}"))),
    };
    let path = env.data_dir.join("reports").join(format!("programs-{}.{ext}", now_ms()));
    fs::create_dir_all(env.data_dir.join("reports"))
        .and_then(|()| fs::write(&path, format!("{bom}{text}")))
        .map_err(|e| Error(format!("cannot write the list: {e}")))?;
    Ok(path)
}

/// `data_dir\reports\who-<createdMs>.json`: the "who references this file" report (docs/who-references.md), written on the user's request only.
pub fn export_who(env: &Env, r: &WhoReport) -> Result<PathBuf> {
    let path = env.data_dir.join("reports").join(format!("who-{}.json", r.created_ms));
    write_json(&path, r).map_err(|e| Error(format!("cannot write the report: {e}")))?;
    Ok(path)
}

/// `data_dir\reports\orphans-<createdMs>.json`: the "leftovers with no program" report as the view shows it (docs/orphans.md), written on the user's request only.
pub fn export_orphans(env: &Env, r: &crate::orphans::OrphanReport) -> Result<PathBuf> {
    let path = env.data_dir.join("reports").join(format!("orphans-{}.json", r.created_ms));
    write_json(&path, r).map_err(|e| Error(format!("cannot write the report: {e}")))?;
    Ok(path)
}

/// Creates the operation record. The captured `app` is the pre-uninstall anchor snapshot. A hidden entry needs `hidden_ok`, the caller's
/// proof that the user confirmed it.
pub fn begin(env: &Env, app_id: &str, hidden_ok: bool) -> Result<Operation> {
    guard(env)?;
    let _g = lock();
    if app_id.starts_with(crate::msix::ID_PREFIX) {
        return package::begin_package(env, app_id, hidden_ok);
    }
    let d = describe(env, app_id)?;
    // shortcut: every hidden entry gets the same single confirmation; there is no publisher, bundle or dependent check. A visible entry whose name has
    // a `looks_shared` name gets only a hedged warning (`InstalledApp.shared_component`), never a block. Known false positives: SDKs (".NET SDK",
    // "Windows SDK AddOn"), standalone words ("Minecraft: Java Edition", "Driver Booster", application "Frameworks"); known misses: vendor services and
    // .NET Framework rows without the words, packages and manager rows (Chocolatey `vcredist140`, Scoop `openjdk`); upgrade: MSI UpgradeCode families, if
    // users report misses.
    if d.app.hidden.is_some() && !hidden_ok {
        return Err(Error("a hidden component is uninstalled only after an explicit confirmation".into()));
    }
    let launch = d.launch.ok_or_else(|| Error(d.launch_error.unwrap_or_else(|| "no usable uninstall command".into())))?;
    if is_self(&d.app) {
        return Err(Error(SELF.into()));
    }
    captures(env, &d.app, &launch).create(env, d.app, launch, None)
}

/// What `begin` records about a program before its uninstaller runs (all reads, nothing written).
struct Captures {
    msi: Option<MsiManifest>,
    links: Vec<String>,
    aumids: Vec<LinkAumid>,
    path_forms: Option<PathForms>,
    ext_ids: Option<Vec<ExtId>>,
    inno: Option<InnoManifest>,
}

impl Captures {
    /// Persist the complete pre-uninstall evidence with the initial operation. A reader must
    /// never observe only the MSI part of a capture between two saves.
    fn create(self, env: &Env, app: InstalledApp, launch: Launch, native: Option<NativeRun>) -> Result<Operation> {
        create_with(env, app, launch, None, self.msi, |op| {
            op.native = native;
            op.links = self.links;
            op.ext_ids = self.ext_ids.unwrap_or_default();
            op.aumids = self.aumids;
            op.path_forms = self.path_forms;
            op.inno = self.inno;
        })
    }
}

fn captures(env: &Env, app: &InstalledApp, launch: &Launch) -> Captures {
    // What Windows Installer registered, read before the uninstaller can remove it (docs/msi.md).
    // shortcut: only products msiexec removes (`launch.msi_product`) are captured; Burn bundles and setup.exe wrappers that remove MSI
    // packages are not; capture their packages if the lab or users show such leftovers.
    // shortcut: a failed read leaves the operation without a manifest, exactly as before stage 3 (no evidence and no Windows Installer rule).
    let msi = launch.msi_product.as_deref().and_then(|p| crate::msi::capture(env, p).ok());
    // The shortcuts into the program's folder, read before the uninstaller removes them: a usage value (UserAssist) may name one afterwards, and the application IDs
    // they carry tie the Start tile, notification and FeatureUsage traces (docs/usage-traces.md). The folder is the one `scan::own_folder_raw` knows (the
    // InstallLocation, else the uninstaller's and icon's folder), as for `ext_ids`.
    // shortcut: only the Start Menu and desktop shortcuts into a confirmed folder, at most 50, no COM failure ever stops `begin`; upgrade: more link places when measured.
    let own = crate::scan::own_folder_raw(env, app).filter(|raw| crate::scan::dir_problem(env, raw, &Default::default()).is_none());
    let (links, aumids) = own.as_deref().map(|dir| crate::usage::capture_links(env, dir)).unwrap_or_default();
    // The spellings of the folder (its 8.3 names), recorded while it exists for the registry search (docs/mentions.md): `own` has passed `dir_problem`, so it is the
    // canonical long path, and a folder that is a drive root or a Program Files root never gets here.
    let path_forms = own.as_deref().and_then(crate::mentions::forms_of);
    // The extension ids the program's own host manifests and extension keys name, read before the uninstaller removes them (docs/browser-extensions.md).
    // shortcut: only the folder `scan::own_folder` knows is read, and an elevated process or the protected store reads machine-wide keys only (HKCU keys
    // are user-writable and could tie a foreign extension); a failed read means no ids, exactly as before 3d.
    let ext_ids = crate::scan::own_folder_raw(env, app).filter(|raw| crate::scan::dir_problem(env, raw, &Default::default()).is_none()).map(|raw| crate::browser::capture_ids(env, &crate::paths::canonical(&raw).unwrap_or(raw), env.protected || crate::elevation::is_elevated()));
    // What an Inno Setup uninstaller's own log lists outside the program's folder, read before the uninstaller deletes the log (docs/inno.md).
    // shortcut: a failed read or a failed check leaves the operation without a manifest, exactly as before roadmap 7 (no evidence); upgrade: show the reason on the card.
    let inno = crate::inno::capture(env, app, launch).ok().filter(|m| !m.paths.is_empty());
    Captures { msi, links, aumids, path_forms, ext_ids, inno }
}

/// Read only, for measurements and the review dump (`tests/real_system.rs`): the plan a review of an installed program would show, made as
/// `scan_leftovers` makes it (the captures of `begin` as the operation would hold them, then `others` and the scan) without creating an operation or
/// taking a lock. Fails for a program without a usable uninstall command.
pub fn review_probe(env: &Env, app_id: &str) -> Result<Plan> {
    let d = describe(env, app_id)?;
    let launch = d.launch.ok_or_else(|| Error(d.launch_error.unwrap_or_else(|| "no usable uninstall command".into())))?;
    let c = captures(env, &d.app, &launch);
    let pre = crate::scan::prefetch(env, &d.app, Some(&launch), None, c.msi.as_ref());
    let (others, unread) = others(env, &d.app)?;
    let tr = trace::find_for(env, &d.app, false);
    let ext_ids = c.ext_ids.unwrap_or_default();
    let mut plan = crate::scan::scan_pre(env, &d.app, Some(&launch), &others, false, tr.as_ref().filter(|(_, u)| u.trusted).map(|(j, _)| j), None, c.msi.as_ref(), c.inno.as_ref(), &c.links, &ext_ids, &c.aumids, pre, false, true)?;
    plan.trace = tr.map(|(_, u)| u);
    note_unread(&mut plan, unread);
    Ok(plan)
}

/// Where a program stands after its removal: a Scoop or Chocolatey program (no Uninstall entry) from the manager's own folders only, every other program
/// by its registry entry (`inventory::entry_state`). A manager-only operation whose launch lost its manager run (never written by this build) counts as present.
fn live_entry_of(env: &Env, app: &InstalledApp, launch: &Launch, exit_code: Option<u32>) -> EntryState {
    if crate::manager::is_manager_id(&app.id) {
        return launch.manager.as_ref().map_or(EntryState::Present, crate::manager::entry_state);
    }
    entry_state(app, launch, exit_code, &env.folders.windows_dir)
}

/// Whether an operation (or app id) is a Scoop or Chocolatey program without an Uninstall entry. Derived from the id alone, so an operation re-saved by an
/// older build is still recognised (such a build refuses the schema-3 manifest in the first place).
pub fn is_manager_op(op: &Operation) -> bool {
    crate::manager::is_manager_id(&op.app.id)
}

pub const SELF: &str = "refusing to uninstall Uniinstaller itself";
/// The program's folder holds the running exe (Uniinstaller itself): never uninstalled, not even in a batch.
pub(crate) fn is_self(app: &InstalledApp) -> bool {
    app.install_location.as_deref().is_some_and(|dir| std::env::current_exe().is_ok_and(|exe| paths::same_or_inside(&exe, dir)))
}

/// Writes the operation record; the id is the first free `op-<ms>`.
fn create(env: &Env, app: InstalledApp, launch: Launch, forced: Option<Forced>, msi: Option<MsiManifest>) -> Result<Operation> {
    create_with(env, app, launch, forced, msi, |_| {})
}

/// `create`, with `set` applied to the new record before its first save (a provision operation carries its intent from the start).
fn create_with(env: &Env, app: InstalledApp, launch: Launch, forced: Option<Forced>, msi: Option<MsiManifest>, set: impl FnOnce(&mut Operation)) -> Result<Operation> {
    let mut ms = now_ms();
    while !paths::free(&op_dir(env, &format!("op-{ms}")))? {
        ms += 1;
    }
    let mut op = Operation {
        volume_policy: !app.id.starts_with(provision::PROV_ID),
        schema: if app.id.starts_with(provision::PROV_ID) { PROVISION_SCHEMA } else if crate::manager::is_manager_id(&app.id) { MANAGER_SCHEMA } else { SCHEMA },
        id: format!("op-{ms}"),
        created_ms: ms,
        app,
        launch,
        native: None,
        entry_after: None,
        plan: None,
        items: vec![],
        empty_dirs_removed: vec![],
        verify: None,
        status: OpStatus::Running,
        status_detail: None,
        forced,
        continue_after_reboot: None,
        removal_started: None,
        msi,
        inno: None,
        protected: false,
        backup_deleted: None,
        backup_bytes: 0,
        recovery: None,
        links: vec![],
        restore_point: None,
        startup: None,
        browser: None,
        ext_ids: vec![],
        aumids: vec![],
        path_forms: None,
        provision: None,
    };
    set(&mut op);
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

/// The folder a forced removal may start from for this operation: its recorded install folder, only while it is a local absolute path and a plain
/// folder now (not a link, not reached through one). Nothing else is taken from the record (I1, docs/force.md): the caller puts only this path into
/// the slot, and `force::check` judges it from scratch (here, at the check, and again in `begin_forced`); the manifest is user-writable, so it is a hint.
// shortcut: only the recorded install folder is offered, never a guess from the uninstaller's or the shortcuts' folders; upgrade: more sources, each through `force::check`.
pub fn force_start(op: &Operation) -> Option<PathBuf> {
    let p = op.app.install_location.as_ref()?;
    (paths::is_local_abs(p) && paths::is_plain_dir_at(p)).then(|| p.clone())
}

/// Starts a forced removal ("remove by path"): re-checks the pick (`force::check` must still say Ok), takes the name and publisher the
/// user confirmed, and, if the user chose one of the uninstallers found in the folder, records it as the operation's launch;
/// otherwise the launch is the empty placeholder and the operation goes straight to the leftover search.
pub fn begin_forced(env: &Env, picked: &Path, name: &str, publisher: Option<&str>, uninstaller: Option<&Path>) -> Result<Operation> {
    guard(env)?;
    let _g = lock();
    let ForceCheck::Ok { found } = crate::force::check(env, picked)? else {
        return Err(Error("this path cannot be removed by force; check it again".into()));
    };
    let found = *found;
    let text = |s: &str, what: &str| -> Result<String> {
        let s = s.trim();
        if s.chars().count() > 200 || s.chars().any(char::is_control) {
            return Err(Error(format!("the {what} is too long or has control characters")));
        }
        Ok(s.to_string())
    };
    let name = text(name, "name")?;
    if name.is_empty() {
        return Err(Error("the program needs a name".into()));
    }
    let publisher = text(publisher.unwrap_or(""), "publisher")?;
    let publisher = (!publisher.is_empty()).then_some(publisher);
    let launch = match uninstaller {
        Some(u) => {
            let exe = found.uninstallers.iter().find(|x| norm(x) == norm(u)).ok_or_else(|| Error("not an uninstaller found in this folder".into()))?;
            Launch { raw: format!("\"{}\"", exe.display()), exe: exe.clone(), args: String::new(), argv: vec![], msi_product: None, package_full_name: None, launcher: None, ..Default::default() }
        }
        None => Launch { raw: String::new(), exe: PathBuf::new(), args: String::new(), argv: vec![], msi_product: None, package_full_name: None, launcher: None, ..Default::default() },
    };
    let mut forced = found.forced;
    forced.search_names = crate::force::search_names(&name, &forced.picked, forced.folder.as_deref(), found.product.as_deref());
    let app = crate::force::app_for(&forced, &name, publisher.as_deref(), found.file_version.as_deref());
    let ext_ids = forced.folder.as_deref().map(|dir| crate::browser::capture_ids(env, dir, env.protected || crate::elevation::is_elevated())).unwrap_or_default();
    // the spellings of the picked folder, or of the picked file when the target is a file (`force::check` has passed)
    let path_forms = crate::mentions::forms_of(forced.folder.as_deref().unwrap_or(&forced.picked));
    let mut op = create(env, app, launch, Some(forced), None)?;
    if !ext_ids.is_empty() || path_forms.is_some() {
        op.ext_ids = ext_ids;
        op.path_forms = path_forms;
        save(env, &op)?;
    }
    Ok(op)
}

/// A forced operation in a sandbox must still point inside the sandbox folder (a manifest copied in cannot aim at real folders).
fn forced_in_scope(env: &Env, op: &Operation) -> Result<()> {
    match &op.forced {
        Some(f) if !crate::force::in_sandbox(env, f.folder.as_deref().unwrap_or(&f.picked)) => Err(Error("this forced operation points outside the sandbox folder".into())),
        _ => Ok(()),
    }
}

/// A forced operation without an uninstaller to run (`launch` is the empty placeholder): it goes straight to the leftover search.
fn skips_native(op: &Operation) -> bool {
    (op.forced.is_some() && op.launch.exe.as_os_str().is_empty()) || is_startup_op(op) || is_browser_op(op) || is_provision_op(op)
}

/// The uninstaller is run once, and only if one was chosen.
fn native_runnable(op: &Operation) -> Result<()> {
    if op.native.is_some() {
        return Err(Error("the uninstaller was already run for this operation".into()));
    }
    if op.launch.exe.as_os_str().is_empty() {
        return Err(Error("no uninstaller was chosen for this operation".into()));
    }
    Ok(())
}

pub fn run_native(env: &Env, op_id: &str, opts: &RunOptions) -> Result<Operation> {
    run_native_inner(env, op_id, opts, None)
}

/// The UI and CLI keep the approved operation in memory. Recheck that exact launch under
/// the same operation lock as dispatch, including quiet, manager and forced choices.
pub fn run_confirmed_native(env: &Env, approved: &Operation, opts: &RunOptions) -> Result<Operation> {
    run_native_inner(env, &approved.id, opts, Some(approved))
}

fn run_native_inner(env: &Env, op_id: &str, opts: &RunOptions, approved: Option<&Operation>) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let op = load_generic(env, op_id)?;
    if approved.is_some_and(|a| a.created_ms != op.created_ms || a.app != op.app || a.launch != op.launch || a.forced != op.forced) {
        return Err(Error(crate::batch::LIST_CHANGED.into()));
    }
    // A package is removed through Windows' package manager, not by running a command (docs/store-apps.md, D11).
    if is_package_op(&op) {
        return package::remove_locked(env, op, opts.keep_data, opts);
    }
    native_runnable(&op)?;
    // A package manager's command, a quiet run and the program's own uninstaller are refused before anything starts (the operation then stays begun and
    // never run), see `manager_run` and `quiet_run`; the manager's command wins over `quiet`.
    let run = watching_pending(env, || {
        if is_manager_launch(&op.launch) || opts.via_manager {
            manager_run::run_manager(env, Some(&op.app), &op.launch, opts)
        } else if opts.quiet {
            quiet_run::run_quiet(env, &op.app, &op.launch, opts)
        } else {
            Ok(run_uninstaller(&op.launch, opts))
        }
    })?;
    record_locked(env, op, run)
}

/// Runs `f` (a native run) and notes on its result the restart-time file operations that appeared while it ran (`pending.rs`). A failed read on either side
/// notes none.
fn watching_pending(env: &Env, f: impl FnOnce() -> Result<NativeRun>) -> Result<NativeRun> {
    let before = crate::pending::sources(env);
    let mut run = f()?;
    run.pending_renames = crate::pending::new_since(before.as_deref(), crate::pending::sources(env).as_deref());
    Ok(run)
}

/// How many of the run's restart-time file operations lie in the program's own folder (the InstallLocation, else the uninstaller's and icon's folder, once it
/// passes the same gate as `captures`): the restart finishes that many objects of the removal.
// shortcut: a pending entry is matched by its long path inside the program's folder only (an 8.3 spelling, or a file outside the folder such as a driver in
// System32, is not counted, and an entry another program added inside the folder during the run is not told apart); the scan is not gated and there is no
// reminder after the restart; upgrade: match the MSI manifest's paths, and reuse `continue_after_reboot`, if a measured uninstall shows a need.
fn restart_finishes(env: &Env, app: &InstalledApp, run: &NativeRun) -> usize {
    if run.pending_renames.is_empty() {
        return 0;
    }
    let Some(dir) = crate::scan::own_folder_raw(env, app).filter(|raw| crate::scan::dir_problem(env, raw, &Default::default()).is_none()) else { return 0 };
    run.pending_renames.iter().filter(|p| paths::same_or_inside(Path::new(p), &dir)).count()
}

/// Stores the result of the uninstaller run: the live entry state, the run, the status and the restart marker. `OP_LOCK` is held.
fn record_locked(env: &Env, mut op: Operation, mut run: NativeRun) -> Result<Operation> {
    run.restart_finishes = restart_finishes(env, &op.app, &run);
    op.entry_after = Some(live_entry_of(env, &op.app, &op.launch, run.exit_code));
    op.native = Some(run);
    (op.status, op.status_detail) = overall_status(&op);
    mark_native_reboot(&mut op);
    save(env, &op)?;
    Ok(op)
}

/// Records a native run that happened elsewhere (the unelevated GUI ran the uninstaller; the helper owns the manifest). The run itself is
/// the caller's word; the entry state is looked at live, like `run_native`.
pub fn record_native(env: &Env, op_id: &str, run: NativeRun) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let op = load_generic(env, op_id)?;
    // The record of a package removal is never a client's word: the removal runs and is recorded in one place (D11).
    if is_package_op(&op) {
        return Err(Error("a package removal is recorded only by the process that runs it".into()));
    }
    native_runnable(&op)?;
    // a tool's output is the client's word: kept within the size a run keeps itself
    let mut run = run;
    run.uninstaller_missing = false; // only `begin_leftovers` says an uninstaller was missing; a client's word is not taken
    run.pending_renames = crate::pending::bound(std::mem::take(&mut run.pending_renames));
    if let Some(t) = run.tool.as_mut() {
        t.output = t.output.chars().take(crate::native::TOOL_OUTPUT_MAX).collect();
    }
    record_locked(env, op, run)
}

/// Runs a recorded launch without an operation (the GUI runs the uninstaller of an operation that lives in the protected store, then reports
/// the result with `record_native`). Holding `OP_LOCK` makes `is_busy()` true meanwhile.
pub fn run_launch(env: &Env, launch: &Launch, opts: &RunOptions) -> Result<NativeRun> {
    guard(env)?;
    if launch.exe.as_os_str().is_empty() {
        return Err(Error("no uninstaller was chosen for this operation".into()));
    }
    let _g = lock();
    watching_pending(env, || {
        if is_manager_launch(launch) || opts.via_manager {
            manager_run::run_manager(env, None, launch, opts)
        } else {
            Ok(run_uninstaller(launch, opts))
        }
    })
}

/// `run_launch` for the operation's own launch: with `opts.quiet` it runs the stored quiet command after the checks of `quiet_run` (the helper route: the
/// GUI runs it unelevated and reports the result with `record_native`).
pub fn run_launch_op(env: &Env, op: &Operation, opts: &RunOptions) -> Result<NativeRun> {
    if !opts.quiet && !opts.via_manager && !is_manager_launch(&op.launch) {
        return run_launch(env, &op.launch, opts);
    }
    guard(env)?;
    if op.launch.exe.as_os_str().is_empty() {
        return Err(Error("no uninstaller was chosen for this operation".into()));
    }
    let _g = lock();
    watching_pending(env, || {
        if is_manager_launch(&op.launch) || opts.via_manager {
            manager_run::run_manager(env, Some(&op.app), &op.launch, opts)
        } else {
            quiet_run::run_quiet(env, &op.app, &op.launch, opts)
        }
    })
}

/// The holders a close may act on: the stored list for `op_id`, and only if the PIDs the UI confirmed (the modal's) are exactly its PIDs.
// shortcut: the close needs the PIDs the modal showed to equal the last list stored; a list that changed in between needs another look.
pub fn confirmed_holders(shown: Option<(String, Vec<ItemHolders>)>, op_id: &str, pids: Vec<u32>) -> Result<Vec<Holder>> {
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

/// Start time of this boot as Unix ms, from uptime.
// shortcut: restarts are detected from uptime, so a shutdown with Fast Startup is not a restart; upgrade to `PrefetchParameters\BootId`
// once it is measured to change on hybrid boots.
pub fn boot_ms() -> u64 {
    // SAFETY: no arguments, no state.
    now_ms().saturating_sub(unsafe { windows::Win32::System::SystemInformation::GetTickCount64() })
}

/// A native run that ended `PendingReboot` starts waiting for a restart: the banner offers to continue after one.
// shortcut: operations from older builds have no marker and never show the banner; open them from History.
fn mark_native_reboot(op: &mut Operation) {
    if op.status == OpStatus::PendingReboot && op.items.is_empty() {
        op.continue_after_reboot = op.native.as_ref().map(|n| n.ended_ms);
    }
}

/// Whether a restart happened since the operation started waiting for one.
pub fn continues_after_reboot(op: &Operation, boot: u64) -> bool {
    op.continue_after_reboot.is_some_and(|t| boot > t)
}

/// Operations that were waiting for a restart which has happened since (the banner on the next start).
pub fn reboot_continuations(env: &Env) -> Result<Vec<Operation>> {
    let boot = boot_ms();
    Ok(history(env)?
        .into_iter()
        .filter_map(|h| match h {
            HistoryEntry::Ok { op } if op.continue_after_reboot.is_some() => load(env, &op.id).ok(),
            _ => None,
        })
        .filter(|op| continues_after_reboot(op, boot))
        .collect())
}

pub const RESCAN_UNSETTLED: &str = "an earlier step of this operation did not finish; finish or restore it before searching again";

/// Finds leftovers with live preconditions; stores the plan. Also valid for a finished operation (`done`, `partial`, `restored`): the
/// items and backups stay, the plan is replaced.
pub fn scan_leftovers(env: &Env, op_id: &str) -> Result<Operation> {
    store_guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let mut op = load_generic(env, op_id)?;
    not_purged(&op)?;
    forced_in_scope(env, &op)?;
    // An unsettled package removal is worked out first (the data may have to go back before anything is searched).
    if is_package_op(&op) {
        op = package::reconcile_locked(env, op)?;
    }
    // A rescan of a finished operation keeps its items; an item whose apply or restore was cut short is settled first (apply and restore recover it).
    if op.items.iter().any(|i| i.status == ItemStatus::InProgress || restore_interrupted(i)) {
        return Err(Error(RESCAN_UNSETTLED.into()));
    }
    if is_startup_op(&op) {
        return broken::rescan(env, op);
    }
    if is_browser_op(&op) {
        return browser::rescan(env, op);
    }
    // A launcher game whose window was closed during the wait has no run on record: if the game has left the launcher's library since, record the
    // removal now and go on (docs/launchers.md). A game still listed keeps the "has not run yet" refusal below.
    if op.native.is_none() && !skips_native(&op) && !is_package_op(&op) && crate::launcher::game_state(&op.launch) == Some(crate::launcher::GameState::Gone) {
        let now = now_ms();
        op.native = Some(NativeRun { started_ms: op.created_ms, ended_ms: now, launcher_gone_ms: Some(now), ..Default::default() });
    }
    let native = op.native.clone();
    match &native {
        Some(n) => {
            if let Some(e) = &n.launch_error {
                return Err(Error(format!("the uninstaller did not start: {e}")));
            }
            if n.reboot_required && boot_ms() <= n.ended_ms {
                return Err(Error("a reboot is required before leftovers can be searched".into()));
            }
        }
        None if skips_native(&op) => {}
        None => return Err(Error("the uninstaller has not run yet".into())),
    }
    let live = if is_package_op(&op) { package::live_entry(env, &op)? } else { live_entry_of(env, &op.app, &op.launch, native.as_ref().and_then(|n| n.exit_code)) };
    if live == EntryState::Present {
        return Err(Error("the program is still installed".into()));
    }
    op.entry_after = Some(live);
    // Started only now: the uninstaller has finished and the entry is gone, so nothing was read before the program left.
    let mut pre = crate::scan::review_prefetch(env, &op);
    let (others, unread) = others(env, &op.app)?;
    if let Some(review) = &mut pre.mentions {
        review.inventory_unread = unread != (None, None);
    }
    // The program's own uninstaller has run: a hidden component it left installed makes the journal untrusted.
    let tr = trace::find_for(env, &op.app, true);
    // No uninstaller ran (`begin_leftovers`): a program folder that is still there is never confirmed, and the install journal is used only when the program's
    // files are gone (its facts stay on the plan for display either way).
    let leftovers_only = native.as_ref().is_some_and(|n| n.uninstaller_missing);
    let journal = tr.as_ref().filter(|(_, u)| u.trusted).map(|(j, _)| j).filter(|_| !(leftovers_only && crate::scan::leftovers_folder_present(env, &op.app, &op.launch)));
    let mut plan = crate::scan::scan_pre(env, &op.app, Some(&op.launch), &others, false, journal, op.forced.as_ref(), op.msi.as_ref(), op.inno.as_ref(), &op.links, &op.ext_ids, &op.aumids, pre, leftovers_only, op.volume_policy)?;
    plan.trace = tr.map(|(_, u)| u);
    note_unread(&mut plan, unread);
    plan.still_running = native.iter().flat_map(|n| &n.processes).filter(|p| alive(p)).map(|p| p.image.clone()).collect();
    // An apply is bound to the plan it was shown (`apply_seen`): a rescan always makes a newer plan, even inside the same millisecond.
    if let Some(old) = &op.plan {
        plan.created_ms = plan.created_ms.max(old.created_ms + 1);
    }
    if plan.schema == VOLUME_SCHEMA { op.schema = VOLUME_SCHEMA; }
    op.plan = Some(plan);
    // The rescan happened: the hint that one may find more must not outlive it.
    if let Some(v) = &mut op.verify {
        v.rescan_may_find = 0;
    }
    // The search is the continuation of a native run that asked for a restart; a locked-retry operation that is rescanned keeps its marker.
    if op.items.is_empty() {
        op.continue_after_reboot = None;
    }
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

// shortcut: a restored item is final for its operation (its apply status stays `Removed`, which `is_final` skips), so removing it again needs a
// new operation; upgrade: let apply take a record whose `restore == Restored` and journal a new backup.
/// A restore found the backup or the original location unreadable (access denied, a link it may not follow): nothing was moved.
pub(crate) const CANNOT_LOOK_BACKUP: &str = "cannot look at the backup";
pub(crate) const CANNOT_LOOK_ORIGINAL: &str = "cannot look at the original location";

fn is_final(i: &ItemRecord) -> bool {
    // Even an unconfirmed rename is closed to apply once the user started returning its payload.
    matches!(i.status, ItemStatus::Removed | ItemStatus::NotFound | ItemStatus::Reverted)
        || i.volume_backup.is_some() && (i.restore_ms.is_some() || i.restore.is_some())
}

/// A service or task that cannot be read counts as existing (fail closed): nothing is then reported as "already gone".
fn target_exists(env: &Env, t: &Target) -> bool {
    match t {
        Target::Path { path, .. } => paths::present_link(path),
        Target::RegKey { key } => registry::exists(key),
        Target::RegValue { key, name } | Target::RegRevert { key, name, .. } => registry::read_value(key, name).is_ok(),
        Target::Service { name } => sysobj::service(env, name).map(|s| s.is_some()).unwrap_or(true),
        Target::Task { path } => sysobj::task(env, path).map(|t| t.is_some()).unwrap_or(true),
        // a store that cannot be read counts as holding the rule (fail closed)
        Target::FirewallRule { id } => crate::registry::open(&env.firewall_rules, winreg::enums::KEY_READ).map_or(true, |k| !matches!(k.get_raw_value(id), Err(e) if e.kind() == std::io::ErrorKind::NotFound)),
    }
}

/// Services and tasks first (a running service holds its files and a task could start the program during the apply), then reverts
/// (a revert and a delete of the same value cannot both apply), then values, then keys shallow first, then paths deep first.
fn target_rank(t: &Target) -> (u8, usize) {
    match t {
        Target::Service { .. } | Target::Task { .. } | Target::FirewallRule { .. } => (0, 0),
        Target::RegRevert { .. } => (1, 0),
        Target::RegValue { .. } => (1, 1),
        Target::RegKey { key } => (2, key.path.matches('\\').count()),
        Target::Path { path, .. } => (3, usize::MAX - norm(path).matches('\\').count()),
    }
}

/// Identity for revalidation: a service's running state is display-only (a stop that timed out, a demand start or a crash between the
/// stop and DeleteService change it); its whole registry key is what must be unchanged.
fn same_ident(a: &Ident, b: &Ident) -> bool {
    match (a, b) {
        (Ident::Service { node: x, .. }, Ident::Service { node: y, .. }) => x == y,
        _ => a == b,
    }
}

/// Finishes the folders an interrupted delete without a copy left under their tomb name, for the items of this apply only (the one place a tomb is ever
/// deleted: a scan, a purge and the package flow only look). A tomb is touched only when its stored name has the fixed shape, lies in the parent of the
/// item's own path, and is a plain folder whose identity is the one the record was bound to; anything else is left alone and the item is `Changed`.
fn finish_tombs(op: &mut Operation, chosen: &[&Candidate], moved: &mut Vec<PathBuf>) {
    for i in op.items.iter_mut().filter(|i| i.status == ItemStatus::InProgress && chosen.iter().any(|c| c.id == i.candidate_id)) {
        let (Target::Path { path, .. }, Some(NoCopy { id, tomb: Some(t) })) = (&i.target, &i.no_copy) else { continue };
        let Some(dir) = path.parent().filter(|_| tomb_name_ok(t)) else { continue };
        if paths::look_link(&dir.join(t)) == paths::Look::Absent {
            continue; // `recover_in_progress` closed it, or the delete never began
        }
        match paths::finish_tomb(dir, std::ffi::OsStr::new(t), *id) {
            Ok(paths::Gone::Done) => {
                i.status = ItemStatus::Removed;
                i.detail = Some(DELETED_NO_COPY.into());
                moved.push(path.clone());
            }
            Ok(paths::Gone::Other) => {
                i.status = ItemStatus::Changed;
                i.detail = Some(CHANGED.into());
            }
            // still stuck (a file inside is held): it stays in progress for the next try
            Ok(_) | Err(_) => {}
        }
        i.at_ms = now_ms().max(i.at_ms + 1);
    }
}

/// An interrupted apply leaves `InProgress` records: if the action completed, close the record.
fn recover_in_progress(env: &Env, op: &mut Operation) {
    for i in op.items.iter_mut().filter(|i| i.status == ItemStatus::InProgress) {
        let done = match &i.target {
            // a delete without a copy is closed only when the original is certainly gone and so is its tomb (this never deletes a tomb: `finish_tombs`
            // does, inside an apply of the operation)
            Target::Path { .. } if i.volume_backup.is_some() => {
                matches!(volume::position(env, &op.id, i, env.protected), Ok(volume::Position::Stored))
            }
            Target::Path { path, .. } if i.no_copy.is_some() => {
                let tomb_gone = match i.no_copy.as_ref().and_then(|n| n.tomb.as_deref()) {
                    Some(t) => tomb_name_ok(t) && path.parent().is_some_and(|d| paths::look_link(&d.join(t)) == paths::Look::Absent),
                    None => true,
                };
                tomb_gone && paths::look_link(path) == paths::Look::Absent
            }
            // done only when the payload is seen there: a payload that cannot be looked at leaves the record in progress
            Target::Path { .. } => i.quarantine.as_deref().is_some_and(|q| matches!(paths::look_link(q), paths::Look::File | paths::Look::Dir)),
            Target::RegRevert { key, name, previous } => registry::read_value(key, name).is_ok_and(|v| registry::same_data(&v, previous)),
            t => !target_exists(env, t),
        };
        if done {
            i.status = if matches!(i.target, Target::RegRevert { .. }) { ItemStatus::Reverted } else { ItemStatus::Removed };
            i.detail = Some("recovered after an interruption".into());
        }
    }
}

fn first_block(blocks: &[Block]) -> String {
    blocks.first().map(|b| format!("{:?}: {}", b.code, b.detail)).unwrap_or_default()
}

pub fn apply(env: &Env, op_id: &str, candidate_ids: &[String]) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    apply_locked(env, op_id, candidate_ids, None, &[])
}

pub const PLAN_CHANGED: &str = "the plan changed since it was shown; look at it again";

const CHANGED: &str = "changed since the scan; left untouched";

/// Details of the no-copy path (`Candidate.no_copy`); the window shows them as Russian text (`ui/strings.js`).
pub const DELETED_NO_COPY: &str = "DELETED_NO_COPY";
pub const PARTLY_DELETED: &str = "PARTLY_DELETED";
pub const NO_COPY_UNSEEN: &str = "NO_COPY_UNSEEN";
pub const NO_COPY_LEFT: &str = "NO_COPY_LEFT";
pub const DATA_VOLUME_UNKNOWN: &str = "DATA_VOLUME_UNKNOWN";

/// Where a path row goes at the apply (`no_copy_branch`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Branch {
    /// Moved into the operation's quarantine, as always.
    Quarantine,
    Secondary,
    /// Deleted for good: another local NTFS volume, and the legacy plan row said so.
    NoCopy,
    /// The row's volume changed since the scan: the user has not seen a no-copy row; scan again.
    Unseen,
    /// Refused with this detail.
    Refused(&'static str),
}

/// The apply's choice between the quarantine and a delete without a copy, from facts only: the volume of the object now, the data folder's volume, what
/// the plan row said, and whether the object's volume is a local NTFS one. A delete without a copy needs all three of: another volume, local NTFS, and a
/// plan row that was shown as no-copy.
pub(crate) fn no_copy_branch(live_volume: u32, data_volume: &std::result::Result<u32, String>, plan_no_copy: bool, local_ntfs: bool) -> Branch {
    match data_volume {
        Err(_) => Branch::Refused(DATA_VOLUME_UNKNOWN),
        Ok(v) if *v == live_volume => Branch::Quarantine,
        Ok(_) if !local_ntfs => Branch::Refused(crate::scan::NOT_LOCAL_NTFS),
        Ok(_) if plan_no_copy => Branch::NoCopy,
        Ok(_) => Branch::Unseen,
    }
}

/// The tomb name of a folder deleted without a copy: `~uni` and the item's index. Read back only through `tomb_name_ok`.
fn tomb_name(item: usize) -> String {
    format!("~uni{item}")
}

/// A stored tomb name is `~uni` and 1 to 6 digits: never a path, never a name the record could use to reach another folder.
pub(crate) fn tomb_name_ok(t: &str) -> bool {
    t.strip_prefix("~uni").is_some_and(|d| (1..=6).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()))
}

/// The object a path candidate was identified as.
pub(crate) fn path_id(i: &Ident) -> Option<FileId> {
    match i {
        Ident::File { id, .. } | Ident::Dir { id, .. } | Ident::Link { id } => Some(*id),
        _ => None,
    }
}

/// `apply` bound to the plan the user saw: refused unless the stored plan is the one created at `plan_ms` (a rescan always makes a newer one). It lifts nothing.
pub fn apply_seen(env: &Env, op_id: &str, plan_ms: u64, candidate_ids: &[String]) -> Result<Operation> {
    apply_lifting(env, op_id, plan_ms, candidate_ids, &[])
}

/// `apply_seen` with the blocked rows the user lifted by hand.
///
/// `unblock` is the blocked rows the user ticked by hand, each of them also in `candidate_ids` (an id that is not is ignored). Only this call takes an
/// explicit list, and only for an ordinary or forced removal (`UNBLOCK_KIND` otherwise); at most `UNBLOCK_MAX` ids of at most `UNBLOCK_ID_MAX` characters
/// (`UNBLOCK_TOO_MANY`). What a lift may and may not do is `apply_locked` and docs/safety.md "Lifting a block by hand".
pub fn apply_lifting(env: &Env, op_id: &str, plan_ms: u64, candidate_ids: &[String], unblock: &[String]) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    if unblock.len() > UNBLOCK_MAX || unblock.iter().any(|u| u.len() > UNBLOCK_ID_MAX) {
        return Err(Error(UNBLOCK_TOO_MANY.into()));
    }
    let _g = lock_op(env, op_id)?;
    apply_locked(env, op_id, candidate_ids, Some(plan_ms), unblock)
}

/// The first free `q\<n>_<name>` from `n` on: not on disk and not named by any record (a stuck record keeps its slot, so a payload found
/// there by `recover_in_progress` is always that record's).
/// A slot that cannot be looked at is an error (class C): the loop would never end on paths it cannot see.
fn quarantine_slot(qdir: &Path, items: &[ItemRecord], mut n: usize, name: &str) -> Result<PathBuf> {
    loop {
        let dst = qdir.join(format!("{n}_{name}"));
        if paths::free(&dst)? && !items.iter().any(|i| i.quarantine.as_deref() == Some(dst.as_path())) {
            return Ok(dst);
        }
        n += 1;
    }
}

pub const UNBLOCK_MAX: usize = 1000;
pub const UNBLOCK_ID_MAX: usize = 2048;
/// Details of a lifted row (docs/safety.md "Lifting a block by hand"); the window shows them as Russian text (`ui/strings.js`).
pub const UNBLOCK_TOO_MANY: &str = "UNBLOCK_TOO_MANY";
pub const UNBLOCK_KIND: &str = "UNBLOCK_KIND";
/// A live block the user was never shown (it is not in the plan row), or a refusal the plan row did not have.
pub const LIFT_UNSEEN: &str = "LIFT_UNSEEN";
pub const OWN_FILES: &str = "OWN_FILES";
pub const OUTSIDE_SANDBOX: &str = "OUTSIDE_SANDBOX";
/// The object cannot be read now, so there is nothing to compare and nothing to back up: nothing was removed.
pub const CANNOT_READ_NOW: &str = "CANNOT_READ_NOW";

/// Uniinstaller's own files: the data folder, the protected store (and its folder), the folder of the running program. Removing any of them destroys
/// every backup, so a lift never reaches them, a path inside one of them or a path above one of them.
pub fn own_tree(env: &Env) -> Vec<PathBuf> {
    let mut v = vec![env.data_dir.clone()];
    if let Ok(d) = crate::store::dir(env) {
        // the parent of a sandbox store is the whole sandbox, which is no folder of ours; on the real system it is `ProgramData\uniinstaller`
        if !env.sandbox && let Some(p) = d.parent() {
            v.push(p.to_path_buf());
        }
        v.push(d);
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        v.push(d);
    }
    v
}

/// A sandbox run touches only its own folder and registry base key (`Env::sandbox_scope`); everything else is the real system. Always false outside a sandbox.
fn outside_sandbox(env: &Env, t: &Target) -> bool {
    let Some((root, base)) = env.sandbox_scope.as_ref().filter(|_| env.sandbox) else { return false };
    let key_in = |k: &RegPath| k.hive == base.hive && (k.path.eq_ignore_ascii_case(&base.path) || k.path.to_lowercase().starts_with(&format!("{}\\", base.path.to_lowercase())));
    match t {
        Target::Path { path, .. } => !paths::same_or_inside(path, root),
        Target::RegKey { key } | Target::RegValue { key, .. } | Target::RegRevert { key, .. } => !key_in(key),
        // a sandbox's services, tasks and rules are stand-in keys, never the real ones (`sysobj`, `firewall`)
        Target::Service { .. } | Target::Task { .. } | Target::FirewallRule { .. } => false,
    }
}

/// Path identity, volume safety and browser policy blocks survive an explicit lift.
fn never_lifted(blocks: &[Block]) -> Option<&Block> {
    blocks.iter().find(|b| crate::safety::never_lifted_code(b.code))
}

/// Why a lifted row is refused before anything is read live: a plan block that is never lifted, Uniinstaller's own files, a target outside a sandbox.
fn lift_refusal(env: &Env, c: &Candidate) -> Option<String> {
    if let Some(b) = never_lifted(&c.blocks) {
        return Some(first_block(std::slice::from_ref(b)));
    }
    if let Target::Path { path, .. } = &c.target
        && own_tree(env).iter().any(|o| paths::same_or_inside(path, o) || paths::same_or_inside(o, path))
    {
        return Some(OWN_FILES.into());
    }
    outside_sandbox(env, &c.target).then(|| OUTSIDE_SANDBOX.into())
}

/// Block sets are compared as sets of (code, detail, path): what the user was shown against what is there now.
fn same_blocks_or_fewer(live: &[Block], shown: &[Block]) -> bool {
    live.iter().all(|l| shown.iter().any(|s| s.code == l.code && s.detail == l.detail && s.path == l.path))
}

/// `apply` for a caller that already holds `OP_LOCK`. `unblock` is honoured only with `seen` (the plan the user saw).
fn apply_locked(env: &Env, op_id: &str, candidate_ids: &[String], seen: Option<u64>, unblock: &[String]) -> Result<Operation> {
    let mut op = load_generic(env, op_id)?;
    not_purged(&op)?;
    forced_in_scope(env, &op)?;
    let plan = op.plan.clone().ok_or_else(|| Error("no plan: search for leftovers first".into()))?;
    if seen.is_some_and(|ms| plan.created_ms != ms) {
        return Err(Error(PLAN_CHANGED.into()));
    }
    // Only an ordinary or forced removal may lift a block: the managers' operations have their own dialogs and rules.
    if !unblock.is_empty() && !allows_lifts(&op) {
        return Err(Error(UNBLOCK_KIND.into()));
    }
    let explicit: Vec<&str> = if seen.is_some() { unblock.iter().filter(|u| candidate_ids.contains(u)).map(String::as_str).collect() } else { vec![] };
    // Blocks only add: a candidate blocked by a package anchor at scan time cannot have been chosen, and an unread package list is not an error here.
    let (others, unread) = others(env, &op.app)?;
    let mut anchors = anchors_of(env, &others);
    anchors.links = op.links.clone();
    anchors.ext_ids = op.ext_ids.clone();
    anchors.aumids = op.aumids.clone();
    // Read once per call; `evaluate` checks every item against it right before acting.
    let live = op.msi.as_ref().map(|m| crate::msi::Live::read(env, m)).transpose()?;
    let confirmed: Option<PathBuf> = if matches!(plan.install_dir_status, DirStatus::Confirmed {}) { plan.install_dir.clone() } else { None };
    let (app, launch) = (op.app.clone(), op.launch.clone());
    let pkg_root = crate::scan::package_root(&app);
    recover_in_progress(env, &mut op);
    let startup_op = is_startup_op(&op);
    let browser_entries = is_browser_op(&op).then(|| browser::permissions(env));

    let mut chosen: Vec<&Candidate> = Vec::new();
    for id in candidate_ids {
        if let Some(c) = plan.candidates.iter().find(|c| &c.id == id)
            && !chosen.iter().any(|x| x.id == c.id)
        {
            chosen.push(c);
        }
    }
    let mention_ids: std::collections::HashSet<_> = plan.mention_ids.iter().flatten().collect();
    // A manually lifted key can contain an independently reviewed value. Capture the whole key
    // first so the child settles as already gone and the key's identity is still the one reviewed.
    chosen.sort_by_key(|c| {
        if mention_ids.contains(&c.id) && matches!(c.target, Target::RegValue { .. }) {
            (2, usize::MAX)
        } else {
            target_rank(&c.target)
        }
    });
    // A blocked row is lifted by this call's explicit list, or by an earlier accepted lift of this very plan that the record keeps (a retry, a
    // close-and-retry); a rescan makes a newer plan and lapses it.
    let lifted_ids: Vec<&str> = plan
        .candidates
        .iter()
        .filter(|c| plan_blocked(c) && (explicit.contains(&c.id.as_str()) || op.items.iter().any(|i| i.candidate_id == c.id && i.unblocked_ms == Some(plan.created_ms))))
        .map(|c| c.id.as_str())
        .collect();
    let lifted = |c: &Candidate| lifted_ids.contains(&c.id.as_str());
    // The Chocolatey record of a package is one choice: a part of it is never applied alone, and a record with a blocked member is lifted whole or not at all.
    if chosen.iter().filter_map(|c| c.together.as_deref()).any(|k| {
        let members: Vec<&Candidate> = plan.candidates.iter().filter(|m| m.together.as_deref() == Some(k)).collect();
        members.iter().any(|m| !chosen.iter().any(|x| x.id == m.id)) || members.iter().any(|m| plan_blocked(m) && !lifted(m))
    }) {
        return Err(Error(crate::manager::MANAGER_RECORD_SPLIT.into()));
    }

    // A disconnected or replaced volume stops the selection before the first write. A pending
    // slot may only be replaced if we can still prove that its move never happened.
    for c in &chosen {
        if let Some(i) = op.items.iter().find(|i| i.candidate_id == c.id) {
            if is_final(i) { continue; }
            if i.volume_backup.is_some() && (i.target != c.target || volume::position(env, op_id, i, env.protected)? != volume::Position::Original) {
                return Err(Error(volume::MODIFIED.into()));
            }
        }
        if let Some(source) = &c.volume && (!plan_blocked(c) || lifted(c)) {
            volume::preflight(env, &c.target, source)?;
        }
    }

    let qdir = op_dir(env, op_id).join("q");
    let mut moved: Vec<PathBuf> = Vec::new();
    finish_tombs(&mut op, &chosen, &mut moved);
    for c in chosen {
        if let Some(i) = op.items.iter_mut().find(|i| i.candidate_id == c.id) {
            if is_final(i) {
                continue;
            }
            // An interrupted registry write may already have run. If a third value has since
            // replaced it, a retry must not replace its only backup with a fresh refusal.
            if env.sandbox && mention_ids.contains(&c.id)
                && matches!(i.status, ItemStatus::InProgress | ItemStatus::Changed)
                && let Some(backup) = &i.reg_backup
                && (i.status == ItemStatus::Changed || i.target != c.target || !crate::mentions::review::unchanged(&i.target, backup))
            {
                if i.status == ItemStatus::InProgress {
                    i.status = ItemStatus::Changed;
                    i.detail = Some(CHANGED.into());
                    i.at_ms = now_ms().max(i.at_ms + 1);
                }
                continue;
            }
        }
        // A replaced record never keeps (or goes back to) an `at_ms` a restore could be bound to, even with the clock set back.
        let old_at = op.items.iter().find(|i| i.candidate_id == c.id).map(|i| i.at_ms);
        let mut rec = ItemRecord {
            candidate_id: c.id.clone(),
            target: c.target.clone(),
            status: ItemStatus::InProgress,
            detail: None,
            quarantine: None,
            size: None,
            reg_backup: None,
            restore: None,
            restore_detail: None,
            at_ms: old_at.map_or_else(now_ms, |o| now_ms().max(o + 1)),
            restore_ms: None,
            displaced: None,
            volume_backup: None, no_copy: None,
            unblocked_ms: None,
            payload_id: None,
            task_folder: None,
        };
        // Revalidate right before acting; fail closed.
        let refuse = |rec: &mut ItemRecord, status: ItemStatus, detail: String| {
            rec.status = status;
            rec.detail = Some(detail);
        };
        let mut route = Branch::Quarantine;
        // What the plan row was judged on; a lifted row the scan could not read (`Ident::None`) takes the live one (O1).
        let mut ident = c.ident.clone();
        let is_lift = lifted(c);
        if plan_blocked(c) && !is_lift {
            // a row blocked at scan time is applied only when lifted, whatever the live check says
            refuse(&mut rec, ItemStatus::Blocked, if c.blocks.is_empty() { "Blocked: the plan row is blocked".into() } else { first_block(&c.blocks) });
        } else if let Some(why) = if is_lift { lift_refusal(env, c) } else { None } {
            refuse(&mut rec, ItemStatus::Blocked, why);
        } else if c.ident == (Ident::None {}) && !is_lift {
            refuse(&mut rec, ItemStatus::Blocked, "identity could not be verified".into());
        } else if matches!(c.target, Target::RegRevert { .. }) && !target_exists(env, &c.target) {
            // A vanished value is a change, not "already gone": the previous value is never written into a missing value.
            refuse(&mut rec, ItemStatus::Changed, "the value no longer exists; the previous value was not written".into());
        } else if !target_exists(env, &c.target) {
            if c.volume.is_some() {
                refuse(&mut rec, ItemStatus::Changed, volume::DIFFERENT.into());
            } else {
                refuse(&mut rec, ItemStatus::NotFound, "already gone".into());
            }
        } else if let Some(why) = if startup_op { crate::startup::revived(env, &c.id)? } else { None } {
            refuse(&mut rec, ItemStatus::Blocked, format!("{:?}: {why}", BlockCode::AppStillInstalled));
        } else if browser_entries.as_ref().is_some_and(|map| !map.get(&c.id).is_some_and(Vec::is_empty)) {
            refuse(&mut rec, ItemStatus::Blocked, "the browser entry is now protected, ambiguous or unavailable".into());
        } else {
            // a startup entry is judged against the folder its missing program lay in (one reference folder per candidate)
            let own_ref = if startup_op { broken::ref_dir(env, &c.id) } else { None };
            let sctx = Ctx { env, app: &app, launch: Some(&launch), install_dir: confirmed.as_deref(), ref_dir: own_ref.as_deref().or(pkg_root.as_deref()), anchors: &anchors, data_volume: data_volume(env), msi: live.as_ref(), theirs: Default::default() };
            let checked = if mention_ids.contains(&c.id) {
                crate::mentions::review::recheck(&sctx, &op, c, unread != (None, None))
            } else {
                Ok(evaluate(&sctx, c.group, &c.target))
            };
            match checked {
                Err(why) => refuse(&mut rec, ItemStatus::Blocked, format!("Unverifiable: {why}")),
                Ok(e) => {
                    // a candidate a traced install created is tied by that trace (docs/browser-extensions.md)
                    let blocks = crate::browser::untie(e.blocks, &c.evidence);
                    if is_lift && let Some(b) = never_lifted(&blocks) {
                        refuse(&mut rec, ItemStatus::Blocked, first_block(std::slice::from_ref(b)));
                    } else if is_lift && !same_blocks_or_fewer(&blocks, &c.blocks) {
                        refuse(&mut rec, ItemStatus::Blocked, LIFT_UNSEEN.into());
                    } else if !is_lift && !blocks.is_empty() {
                        refuse(&mut rec, ItemStatus::Blocked, first_block(&blocks));
                    } else if is_lift && c.ident == (Ident::None {}) && e.ident == (Ident::None {}) {
                        refuse(&mut rec, ItemStatus::Failed, CANNOT_READ_NOW.into());
                    } else if c.ident != (Ident::None {}) && !same_ident(&e.ident, &c.ident) {
                        refuse(&mut rec, ItemStatus::Changed, CHANGED.into());
                    } else {
                        if c.ident == (Ident::None {}) {
                            ident = e.ident.clone();
                        }
                        if let (Target::Path { path, .. }, Some(id)) = (&c.target, path_id(&ident)) {
                            let differs = matches!(&sctx.data_volume, Ok(v) if *v != id.volume);
                            route = if c.volume.is_some() {
                                if differs && op.volume_policy { Branch::Secondary } else { Branch::Refused(volume::DIFFERENT) }
                            } else {
                                no_copy_branch(id.volume, &sctx.data_volume, !op.volume_policy && c.no_copy, differs && paths::local_ntfs_at(path))
                            };
                            match &route {
                                Branch::Unseen => refuse(&mut rec, ItemStatus::Changed, NO_COPY_UNSEEN.into()),
                                Branch::Refused(why) => refuse(&mut rec, ItemStatus::Blocked, (*why).into()),
                                // a sandbox run deletes without a copy only inside its own root (the same scope as a lift)
                                Branch::NoCopy | Branch::Secondary if outside_sandbox(env, &c.target) => refuse(&mut rec, ItemStatus::Blocked, OUTSIDE_SANDBOX.into()),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        // The disk can disappear between two items. A negative existence or safety check is not
        // proof of an absent source. Keep a pending slot and stop before replacing its record.
        if rec.status != ItemStatus::InProgress && (!plan_blocked(c) || is_lift) && let Some(source) = &c.volume {
            volume::preflight(env, &c.target, source)?;
        }
        // The lift is on the record only once every check passed (and only for this plan), so a refused one leaves nothing for a retry to honour.
        if is_lift && rec.status == ItemStatus::InProgress {
            rec.unblocked_ms = Some(plan.created_ms);
        }
        let slot = op.items.iter().position(|i| i.candidate_id == c.id);
        let idx = match slot {
            Some(i) => i,
            None => {
                op.items.push(rec.clone());
                op.items.len() - 1
            }
        };
        if rec.status != ItemStatus::InProgress {
            op.items[idx] = rec;
            continue;
        }
        // Journal first: the record (with the quarantine path or registry backup) is saved before anything is touched. A failed, changed or
        // deferred outcome is saved at once; a plain success and the records of refused items ride on the next save, and
        // `recover_in_progress` closes a success whose outcome was not saved yet.
        // shortcut: every save rewrites the whole manifest, plan and Windows Installer list included (about 4.5 ms and 1.2 MB per save with
        // 300 candidates and 3,500 component paths, measured 2026-12-03); keep the static plan in its own file if large applies get slow.
        match &c.target {
            // a path with no copy has no quarantine slot: the record names the identity it is bound to and, for a folder, its tomb
            Target::Path { kind, .. } if route == Branch::NoCopy => {
                let id = path_id(&ident).expect("the route needs an identity");
                rec.no_copy = Some(NoCopy { id, tomb: (*kind == PathKind::Dir).then(|| tomb_name(idx)) });
            }
            Target::Path { .. } if route == Branch::Secondary => {
                let source = c.volume.as_ref().ok_or_else(|| Error(volume::UNSAFE.into()))?;
                rec.volume_backup = Some(volume::prepare(env, op_id, &c.target, source)?);
                rec.payload_id = path_id(&ident);
                rec.size = Some(c.size);
            }
            Target::Path { path, .. } => {
                fs::create_dir_all(&qdir)?;
                let name = path.file_name().map(|n| safe_file_name(&n.to_string_lossy())).unwrap_or_default();
                rec.quarantine = Some(quarantine_slot(&qdir, &op.items, op.items.len(), &name)?);
                rec.payload_id = path_id(&ident);
                rec.size = Some(c.size);
            }
            Target::RegKey { .. } | Target::RegValue { .. } | Target::RegRevert { .. } | Target::Service { .. } | Target::Task { .. } | Target::FirewallRule { .. } => rec.reg_backup = Some(ident.clone()),
        }
        op.items[idx] = rec.clone();
        if route == Branch::Secondary { volume::validate(&op)?; }
        save(env, &op)?;
        if mention_ids.contains(&c.id) && !crate::mentions::review::unchanged(&c.target, &ident) {
            rec.reg_backup = None;
            rec.unblocked_ms = None;
            refuse(&mut rec, ItemStatus::Changed, CHANGED.into());
            op.items[idx] = rec;
            save(env, &op)?;
            continue;
        }
        let mut deferred = false;
        let mut changed = false;
        let mut gone = paths::Gone::Done;
        let result: std::io::Result<()> = match &c.target {
            Target::Path { .. } if route == Branch::Secondary => volume::place(env, op_id, &rec),
            Target::Path { path, .. } if route == Branch::NoCopy => {
                let n = rec.no_copy.as_ref().expect("set above");
                paths::delete_checked(path, n.id, n.tomb.as_deref().map(std::ffi::OsStr::new)).map(|g| gone = g)
            }
            Target::Path { path, .. } => match path_id(&ident) {
                // The revalidation accepted this object: the move refuses any other one put at the path since.
                Some(id) => paths::move_checked(path, id, rec.quarantine.as_ref().expect("set above")).map(|same| changed = !same),
                None => {
                    changed = true;
                    Ok(())
                }
            },
            Target::Service { name } => sysobj::remove_service(env, name).map(|d| deferred = d),
            Target::Task { path } => sysobj::delete_task(env, path).map(|f| rec.task_folder = f),
            // The judged text must still be the stored one; the store is snapshotted around the delete (`firewall::remove`).
            Target::FirewallRule { id } => match &ident {
                Ident::Rule { text } => crate::firewall::remove(env, id, text).map(|same| changed = !same),
                _ => Err(std::io::Error::other("no rule text was judged")),
            },
            // shortcut: a key is compared, then deleted by name: a value or subkey added in between goes without a backup; delete through the
            // compared handle if one shows up.
            Target::RegKey { key } => registry::delete_key(key),
            Target::RegValue { key, name } => registry::delete_value(key, name),
            Target::RegRevert { key, previous, .. } if mention_ids.contains(&c.id) => match &ident {
                Ident::Value { val } => registry::edit_value(key, val, previous).map(|same| changed = !same),
                _ => Err(std::io::Error::other("no Environment value was judged")),
            },
            Target::RegRevert { key, name, previous } => registry::write_value(key, &RegVal { name: name.clone(), ..previous.clone() }),
        };
        match result {
            Ok(()) if changed || gone == paths::Gone::Other => {
                rec.status = ItemStatus::Changed;
                rec.detail = Some(CHANGED.into());
                if mention_ids.contains(&c.id) {
                    rec.reg_backup = None;
                    rec.unblocked_ms = None;
                }
                rec.payload_id = None;
                rec.quarantine = None; // nothing was moved
                rec.no_copy = None; // nothing was deleted
            }
            // the folder is back under its own name, partly deleted: said so, and never retried (a scan shows what is left)
            Ok(()) if gone == paths::Gone::Partly => {
                rec.status = ItemStatus::Failed;
                rec.detail = Some(PARTLY_DELETED.into());
                rec.no_copy = rec.no_copy.take().map(|n| NoCopy { tomb: None, ..n });
            }
            // the folder could not be renamed back: it stays under its tomb and the next apply of this operation finishes it
            Ok(()) if gone == paths::Gone::Stranded => {
                rec.status = ItemStatus::InProgress;
                rec.detail = Some(PARTLY_DELETED.into());
            }
            Ok(()) => {
                rec.status = if matches!(c.target, Target::RegRevert { .. }) { ItemStatus::Reverted } else { ItemStatus::Removed };
                // Keep the original secondary parent for an identity-bound restore. Never prune by a drive
                // letter which could have been reassigned after the verified move.
                if route != Branch::Secondary && let Target::Path { path, .. } = &c.target {
                    moved.push(path.clone());
                }
                if deferred {
                    rec.detail = Some(sysobj::DEFERRED.into());
                }
                if rec.no_copy.is_some() {
                    rec.detail = Some(DELETED_NO_COPY.into());
                }
            }
            Err(e) if route == Branch::Secondary => {
                // Keep an ambiguous move durable even if the device disappears before the error is reported.
                // No retry may drop this slot until the same original is positively identified.
                rec.detail = Some(e.to_string());
                match volume::position(env, op_id, &rec, env.protected) {
                    Ok(volume::Position::Original) => {
                        rec.status = io_status(&e);
                        rec.volume_backup = None;
                        rec.payload_id = None;
                    }
                    Ok(volume::Position::Stored) => rec.status = ItemStatus::Removed,
                    Err(why) => rec.detail = Some(why.0),
                }
            }
            Err(e) => {
                rec.status = io_status(&e);
                rec.detail = Some(e.to_string());
                if matches!(c.target, Target::Path { .. }) {
                    rec.payload_id = None;
                    rec.quarantine = None; // nothing was moved
                    rec.no_copy = None; // nothing was deleted: the rename or the open failed first
                }
            }
        }
        let settled = matches!(rec.status, ItemStatus::Removed | ItemStatus::Reverted) && !deferred;
        rec.at_ms = now_ms().max(rec.at_ms + 1);
        op.items[idx] = rec;
        // A plain success rides on the next save (`recover_in_progress` closes it after a crash); any other outcome cannot be reconstructed.
        if !settled || route == Branch::Secondary {
            save(env, &op)?;
            if route == Branch::Secondary && !settled { break; }
        }
    }
    save(env, &op)?; // every outcome on disk before the slower verify

    // Remove folders that became empty, bottom-up, never above a zone root or a protected root.
    for p in &moved {
        let mut cur = p.parent().map(Path::to_path_buf);
        while let Some(d) = cur {
            if zone_root_of(env, confirmed.as_deref(), &d).is_none() || is_protected_root(env, &d) || !is_canonical(&d) {
                break;
            }
            if !paths::remove_empty_dir(&d) {
                break;
            }
            if !op.empty_dirs_removed.contains(&d) {
                op.empty_dirs_removed.push(d.clone());
            }
            cur = d.parent().map(Path::to_path_buf);
        }
    }

    // The restart reminder is done once nothing waits any more.
    if !op.items.iter().any(|i| matches!(i.status, ItemStatus::Locked | ItemStatus::AccessDenied)) {
        op.continue_after_reboot = None;
    }

    // Verify.
    // A package is judged by the live registration; an unreadable state fails the apply instead of recording "removed".
    let app_still_listed = if is_package_op(&op) {
        package::live_entry(env, &op)? == EntryState::Present
    } else {
        let listed = list_apps(env, true)?;
        listed.iter().any(|a| a.id == op.app.id || a.sources.iter().any(|s| op.app.sources.iter().any(|x| x.same(s))))
    };
    let reappeared = op.items.iter().filter(|i| i.status == ItemStatus::Removed && target_exists(env, &i.target)).map(|i| i.candidate_id.clone()).collect();
    let rescan_may_find = rescan_may_find(env, op.plan.as_ref(), &op.items);
    op.verify = Some(Verify { app_still_listed, reappeared, rescan_may_find });
    if let Some(n) = &op.native {
        op.entry_after = Some(if is_package_op(&op) { package::live_entry(env, &op)? } else { live_entry_of(env, &op.app, &op.launch, n.exit_code) });
    }
    assoc_changed(env, &op);
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

/// How many places a rescan may now find that the plan showed blocked or dangling-to-be: blocked "still there" rows (usage traces, firewall rules,
/// handler commands) whose file this operation removed or that is gone now, and handler references whose file is freed. Counted from the paths
/// themselves (`Block.path`, `Reference.path`), never from text. An upper bound: the rescan judges whole protocol keys and every command of a shell
/// again, so the UI shows no number. `items` holds every apply of the operation, so a retry that moves nothing keeps the count.
fn rescan_may_find(env: &Env, plan: Option<&Plan>, items: &[ItemRecord]) -> u32 {
    let Some(plan) = plan else { return 0 };
    let gone: Vec<&Path> = items.iter().filter(|i| i.status == ItemStatus::Removed).filter_map(|i| if let Target::Path { path, .. } = &i.target { Some(path.as_path()) } else { None }).collect();
    let freed = |p: &Path| gone.iter().any(|g| paths::same_or_inside(p, g)) || paths::look_link(p) == paths::Look::Absent;
    let mut counted: Vec<String> = vec![];
    for c in &plan.candidates {
        let removed = items.iter().any(|i| i.candidate_id == c.id && i.status == ItemStatus::Removed);
        let all_freed = !c.blocks.is_empty() && c.blocks.iter().all(|b| b.code == BlockCode::AppStillInstalled && b.path.as_deref().is_some_and(freed));
        if !removed && all_freed {
            counted.push(target_key(&c.target));
        }
    }
    let n = counted.len() as u32;
    // shortcut: a handler record is counted once per shell; a candidate that covers the shell or its protocol or ProgID key is not counted twice, but one that
    // a rescan would judge differently (a shell with a command that stays) is still counted; upgrade: judge it as K2 does if users see a wrong hint.
    let mut shells: Vec<String> = vec![];
    for x in plan.references.iter().flat_map(|r| &r.found).filter(|x| x.kind == RefKind::Handler && !x.missing && freed(&x.path)) {
        let Some(shell) = crate::safety::handler_shell(env, &x.key) else { continue };
        let base = RegPath::new(shell.hive, shell.view, shell.path.rsplit_once('\\').map_or("", |(p, _)| p));
        let (ks, kb) = (target_key(&Target::RegKey { key: shell }), target_key(&Target::RegKey { key: base }));
        if !counted.contains(&ks) && !counted.contains(&kb) && !shells.contains(&ks) {
            shells.push(ks);
        }
    }
    n + shells.len() as u32
}

/// A key of the file-association shapes: a handler shell, a protocol or ProgID key, an extension key (docs/handlers.md, docs/protocols.md).
fn is_assoc_key(env: &Env, key: &RegPath) -> bool {
    handler_base(env, key).is_some() || type_base(env, key).is_some() || ext_base(env, key).is_some()
}

/// Tells Explorer that file associations changed, once per apply or restore of an operation that holds a handler shell. Never in the sandbox:
/// the notification reaches the real desktop.
// shortcut: Explorer is told once per call; that it needs this to drop a cached menu is not verified; the sandbox never calls it (it reaches the
// real desktop).
fn assoc_changed(env: &Env, op: &Operation) {
    if !env.sandbox && op.items.iter().any(|i| match &i.target {
        Target::RegKey { key } => is_assoc_key(env, key),
        Target::RegValue { key, name } => name.is_empty() && ext_base(env, key).is_some(),
        _ => false,
    }) {
        // SAFETY: both item pointers are None, as the SHCNE_ASSOCCHANGED event with SHCNF_IDLIST requires.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

/// The path items that are still `Locked` or `AccessDenied`.
fn locked_paths(op: &Operation) -> impl Iterator<Item = (&ItemRecord, &Path, PathKind)> {
    op.items.iter().filter(|i| matches!(i.status, ItemStatus::Locked | ItemStatus::AccessDenied)).filter_map(|i| match &i.target {
        Target::Path { path, kind } => Some((i, path.as_path(), *kind)),
        _ => None,
    })
}

/// Who holds each locked path item right now: probe for the blocking files, ask the Restart Manager about those, and mark what cannot be closed.
// shortcut: one Restart Manager query per item (about 0.5 s per held file, about 240 ms per registered file under Program Files);
// batch the queries if operations with many locked items appear.
fn holders_of(op: &Operation) -> Vec<ItemHolders> {
    let uninstaller: &[ProcInfo] = op.native.as_ref().map(|n| n.processes.as_slice()).unwrap_or(&[]);
    locked_paths(op)
        .map(|(i, path, kind)| {
            let b = rm::blockers(path, kind, rm::MAX_PROBE);
            let mut out = ItemHolders { candidate_id: i.candidate_id.clone(), files: 0, folders: b.folders, truncated: b.truncated, holders: vec![], reasons: 0, error: None };
            if b.files.is_empty() {
                return out;
            }
            out.files = b.files.len();
            out.truncated |= b.files.len() > rm::MAX_FILES;
            match rm::holders(&b.files) {
                Ok((mut hs, reasons)) => {
                    for h in &mut hs {
                        // an unreadable token counts as elevated: refused (`rm::block`)
                        let elevated = crate::elevation::process_info(h.pid).map(|(_, e, _)| e).unwrap_or(true);
                        h.block = rm::block(h, std::process::id(), uninstaller, elevated);
                    }
                    (out.holders, out.reasons) = (hs, reasons);
                }
                Err(e) => out.error = Some(e.to_string()),
            }
            out
        })
        .collect()
}

/// Read-only: which programs hold the files of the locked items. Not guarded, like `preview`.
pub fn lock_holders(env: &Env, op_id: &str) -> Result<Vec<ItemHolders>> {
    store_guard(env)?;
    valid_op_id(op_id)?;
    let op = load_generic(env, op_id)?;
    forced_in_scope(env, &op)?;
    Ok(holders_of(&op))
}

/// Whether the Restart Manager may restart the programs it closed: only from a process that is neither guarded nor elevated. A program restarted by the
/// manager is started with the caller's token and policies, so one started from the helper (always elevated and guarded) would run with its rights and
/// inherit RedirectionGuard (measured in the lab: `nsis-user`, docs/redirection-guard.md; there the restart itself failed with error 352, so the
/// inheritance was not observed and the safe answer stays).
// shortcut: programs closed for a retry are not reopened in the helper (the restart would inherit its guard and its rights) and `Closed.restart_error`
// stays empty; upgrade: let the GUI reopen them unelevated from the list the close returned.
pub fn restart_allowed(guarded: bool, elevated: bool) -> bool {
    !guarded && !elevated
}

/// Closes the programs the user confirmed (only those: a fresh look at the holders must be a subset of `confirmed`, and nothing blocked, nothing
/// that needs a restart) with a graceful Restart Manager shutdown, retries the locked items through the journalled `apply`, then lets the
/// Restart Manager restart what it can. `OP_LOCK` is held throughout, so an update install is refused meanwhile.
// shortcut: `RmShutdown` waits as long as the Restart Manager does, there is no cancel button; add `RmCancelCurrentTask` behind a stop button.
// shortcut: `RmRestart` restarts only programs registered for restart, and closing is not journalled: a crash between the shutdown and the
// restart leaves the programs closed (they closed gracefully).
pub fn close_and_retry(env: &Env, op_id: &str, confirmed: &[Holder]) -> Result<Closed> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let op = load_generic(env, op_id)?;
    not_purged(&op)?;
    forced_in_scope(env, &op)?;
    if restore_done(&op) {
        return Err(Error("this operation was restored".into()));
    }
    let live = holders_of(&op);
    if live.is_empty() {
        return Err(Error("this operation has no locked files".into()));
    }
    let close = rm::to_close(&live, confirmed).map_err(Error)?;
    let ids: Vec<String> = live.iter().map(|i| i.candidate_id.clone()).collect();
    let (closing, shutdown_error) = if close.is_empty() {
        (None, None)
    } else {
        let (c, e) = rm::close(&close)?;
        (Some(c), e)
    };
    // Who is still running is read before the retry and the restart: a restarted program is a new process anyway.
    let (still_running, closed): (Vec<Holder>, Vec<Holder>) =
        close.into_iter().partition(|h| alive(&ProcInfo { pid: h.pid, image: String::new(), created: h.started, exit_code: None }));
    let applied = apply_locked(env, op_id, &ids, None, &[]);
    let restart_error = closing.as_ref().filter(|_| restart_allowed(crate::elevation::redirection_flags(None).is_some_and(|f| f & 1 != 0), crate::elevation::is_elevated())).and_then(|c| c.restart().err()).map(|e| e.to_string());
    drop(closing);
    Ok(Closed { op: applied?, closed, still_running, shutdown_error, restart_error })
}

/// "Retry after a restart": sets or clears the marker that the banner on the next start offers to continue from. Manifest only.
// shortcut: no boot-time moves (`MoveFileEx` DELAY_UNTIL_REBOOT, which needs admin and skips every check) and no RunOnce key (an autostart
// entry): the user starts Uniinstaller after the restart and the banner offers to continue.
pub fn remind_after_reboot(env: &Env, op_id: &str, on: bool) -> Result<Operation> {
    store_guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let mut op = load_generic(env, op_id)?;
    not_purged(&op)?;
    if on {
        if restore_done(&op) {
            return Err(Error("this operation was restored".into()));
        }
        if !op.items.iter().any(|i| matches!(i.status, ItemStatus::Locked | ItemStatus::AccessDenied)) {
            return Err(Error("nothing in this operation waits for a restart".into()));
        }
    }
    op.continue_after_reboot = on.then(now_ms);
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

/// Records the restore point the user asked for before this operation began (docs/restore-point.md). Display only; set once, never overwritten.
pub fn note_restore_point(env: &Env, op_id: &str, point: &RestorePoint) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let mut op = load_generic(env, op_id)?;
    if op.restore_point.is_none() {
        op.restore_point = Some(point.clone());
        save(env, &op)?;
    }
    Ok(op)
}

fn is_protected_root(env: &Env, d: &Path) -> bool {
    let hit = |f: &crate::env::Folders| f.protected_roots.iter().any(|r| norm(r) == norm(d));
    hit(&env.folders) || real_folders().as_ref().map(hit).unwrap_or(true)
}

/// Blocks that matter when putting something back: protected, outside the zones, aliased, unverifiable. A `lifted` item (the user removed it
/// past exactly these blocks, `ItemRecord.unblocked_ms`) comes back despite the first two; an aliased or unverifiable path never does.
fn restore_block(env: &Env, path: &Path, group: Group, install_dir: Option<&Path>, op: Option<&Operation>, lifted: bool) -> Option<String> {
    use BlockCode::*;
    let blocks = path_blocks(env, path, group, install_dir, &Anchors::default());
    // A launcher game's place outside every zone (docs/launchers.md): what an apply took comes back, by the same exact-path exemption.
    let place = op.is_some_and(|o| crate::launcher::is_place_shape(&o.launch, crate::inventory::icon_path(&o.app).as_deref(), path) || crate::manager::places::is_place_shape(&o.app, path));
    let hit: Vec<Block> = blocks.into_iter().filter(|b| matches!(b.code, ProtectedPath | OutsideAllowedZone | NonCanonicalPath | Unverifiable) && !(place && b.code == OutsideAllowedZone) && !(lifted && matches!(b.code, ProtectedPath | OutsideAllowedZone))).collect();
    (!hit.is_empty()).then(|| format!("blocked: {}", first_block(&hit)))
}

/// The detail of a partly restored operation (some items restored one by one, the others still removed).
pub const SOME_RESTORED: &str = "some items were restored; the others are still removed";
pub const PURGE_NOTHING: &str = "this operation has no backup to delete";
pub const PURGED: &str = "the backup of this operation was deleted";
pub const BACKUP_ALIASED: &str = "the backup folder is not where it should be; nothing was deleted";
pub const PURGE_DENIED: &str = "access to part of the backup is denied; delete the operation's q folder by hand, then finish the deletion";
/// Prefix of the error when the backup folder could not be deleted completely for another reason (the OS error follows).
pub const PURGE_FAILED: &str = "cannot delete the backup: ";

/// Whether the record still lists a quarantine payload or a registry, service or task backup.
pub fn has_backup(op: &Operation) -> bool {
    op.items.iter().any(|i| i.has_backup())
}

/// What the payloads still listed take: their scan sizes (no disk access), for items moved into quarantine and not restored.
// shortcut: a record written before `ItemRecord.size` falls back to the current plan's size (0 after a rescan replaced the plan), and a
// payload changed in quarantine or partly merged back by a restore is counted whole; walk `q` if exact numbers matter.
// shortcut: the fresh data folder a package swap moved into the backup (`displaced`) is not counted; walk `q` if exact numbers matter.
pub fn backup_bytes(op: &Operation) -> u64 {
    let planned = |id: &str| op.plan.as_ref().and_then(|p| p.candidates.iter().find(|c| c.id == id)).map_or(0, |c| c.size);
    op.items.iter().filter(|i| i.has_payload() && i.restore != Some(RestoreStatus::Restored)).map(|i| i.size.unwrap_or_else(|| planned(&i.candidate_id))).sum()
}

/// A purged operation (backup deleted, or being deleted) takes no further step.
fn not_purged(op: &Operation) -> Result<()> {
    if op.backup_deleted.is_some() { Err(Error(PURGED.into())) } else { Ok(()) }
}

/// Deletes the operation's backup (docs/backups.md) and keeps its record, marked `backup_deleted`. Only this operation's own `q` folder is
/// deleted, found by the id: a quarantine path in the manifest (user-writable in the user store) is never used. Journal first: the mark is
/// saved before anything is deleted, so an interrupted purge shows as unfinished and running it again finishes it.
// shortcut: `q` is checked through its handle, then removed by path with std's `remove_dir_all` (no link below it is followed, measured with
// rustc 1.100.0); a folder swapped above `q` in between is not caught (only same-user code can do that in the user store, only
// administrators in the protected store); upgrade: delete relative to the checked handle.
// shortcut: only quarantine payloads and backups are deleted (by hand or after 90 days); manifests, plans, reports, batch records and trace
// journals are never purged; add a size policy if disks fill up.
// shortcut: the record keeps the Windows Installer list and the plan's paths (evidence, not backup); drop them if records get large.
// shortcut: a Broken operation cannot be purged (its manifest cannot be read); its folder is deleted by hand.
pub fn purge(env: &Env, op_id: &str) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let op = load_generic(env, op_id)?;
    purge_loaded(env, op_id, op)
}

/// The body of `purge` after the load. The caller holds `lock()` (a std `Mutex` is not reentrant: never call `lock()` here) and has run
/// `guard` and `valid_op_id`.
fn purge_loaded(env: &Env, op_id: &str, mut op: Operation) -> Result<Operation> {
    // The kept data of a removal whose outcome is not known is the only copy: never deleted, never aged out.
    if package::is_unsettled(&op) {
        return Err(Error(package::PKG_UNSETTLED.into()));
    }
    let q = op_dir(env, op_id).join("q");
    let on_disk = paths::present_link(&q); // cannot look: counts as there, and `is_plain_dir_at` below then refuses
    if !has_backup(&op) && !on_disk {
        return Err(Error(PURGE_NOTHING.into()));
    }
    if on_disk && !paths::is_plain_dir_at(&q) {
        return Err(Error(BACKUP_ALIASED.into()));
    }
    // Validate every independent volume before making a purge irreversible. A missing/replaced
    // drive leaves the operation restorable and the other backups untouched.
    for i in op.items.iter().filter(|i| i.volume_backup.is_some()) {
        volume::purge(env, op_id, i, false)?;
    }
    if op.backup_deleted.is_none() {
        recover_in_progress(env, &mut op);
        recover_interrupted(env, &mut op);
        op.backup_deleted = Some(now_ms());
        op.continue_after_reboot = None;
        (op.status, op.status_detail) = overall_status(&op);
        save(env, &op)?;
    }
    for idx in 0..op.items.len() {
        let Some(b) = op.items[idx].volume_backup.as_mut() else { continue };
        if !b.purging {
            b.purging = true;
            save(env, &op)?;
        }
        volume::purge(env, op_id, &op.items[idx], true)?;
        // Until the final save keep every intent. Retrying after a crash rechecks the same vault,
        // never assumes a missing disk or a new occupant means success.
    }
    if on_disk {
        fs::remove_dir_all(&q).map_err(|e| Error(if e.raw_os_error() == Some(5) { PURGE_DENIED.into() } else { format!("{PURGE_FAILED}{e}") }))?;
    }
    for i in &mut op.items {
        i.quarantine = None;
        i.volume_backup = None;
        i.payload_id = None;
        i.displaced = None;
        i.reg_backup = None;
        strip_target(&mut i.target);
    }
    if let Some(p) = &mut op.plan {
        strip_plan(p);
    }
    op.empty_dirs_removed.clear();
    save(env, &op)?; // no status recompute: Restored and PartiallyRestored depend on the fields just cleared
    Ok(op)
}

pub const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// The default period after which backups of unchanged operations are deleted at start-up (`retention`, docs/backups.md); the period in use
/// comes from `settings::effective`.
pub const RETENTION_MS: u64 = 90 * DAY_MS;
/// 2026-11-01 UTC. The first commit of this program is later, so a record dated before this was written with a wrong clock (a reset
/// clock gives 2000 or 1970) and must never look very old.
const CLOCK_FLOOR_MS: u64 = 1_793_491_200_000;

/// When an operation's backup starts to age: the last time anything about it changed (the manifest's write time, its creation, an item's step
/// or restore). `None` when the sweep never ages it out: nothing left to restore, a step or restore in flight, a restart reminder, a clock that
/// was wrong when it was saved, an unsettled package removal, or a backup that is already deleted. Pure: no clock, no disk.
pub(crate) fn retention_from(op: &Operation, written_ms: u64) -> Option<u64> {
    if op.backup_deleted.is_some() {
        return None;
    }
    let restorable = op.items.iter().any(|i| i.has_backup() && i.restore != Some(RestoreStatus::Restored));
    let in_flight = op.status == OpStatus::Running
        || op.continue_after_reboot.is_some()
        || op.items.iter().any(|i| i.status == ItemStatus::InProgress || restore_interrupted(i));
    if !restorable || in_flight || op.created_ms < CLOCK_FLOOR_MS || package::is_unsettled(op) {
        return None;
    }
    Some(op.items.iter().flat_map(|i| [i.at_ms, i.restore_ms.unwrap_or(0)]).fold(written_ms.max(op.created_ms), u64::max))
}

/// Whether the sweep deletes this operation's backup now, with the period `period_ms`. `written_ms` is the manifest's last write time. Pure: no
/// clock, no disk.
// shortcut: age comes from the system clock: a clock that was behind when the record was saved, or is ahead now, deletes early by that
// difference, and a clock ahead by the whole period deletes every backup at once, more likely with a short period (the menu's shortest is 30
// days for that reason; 7 is only the core's floor for a hand edit); records dated before 2026-11-01 and any future time never count; upgrade:
// a grace period with a notice, or a second time source.
pub(crate) fn retention_due(op: &Operation, written_ms: u64, now: u64, period_ms: u64) -> bool {
    if op.backup_deleted.is_some() {
        // an unfinished deletion (marked, still listing a backup) is finished whatever its age; a finished one is never touched again
        return has_backup(op);
    }
    retention_from(op, written_ms).and_then(|last| last.checked_add(period_ms)).is_some_and(|due| now > due)
}

/// The manifest's last write time in ms; `None` when it cannot be read (the sweep then deletes nothing: fail closed).
fn manifest_written_ms(env: &Env, id: &str) -> Option<u64> {
    modified_ms(&fs::metadata(manifest_path(env, id)).ok()?)
}

fn modified_ms(metadata: &fs::Metadata) -> Option<u64> {
    let t = metadata.modified().ok()?;
    t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
}

/// Deletes the backups of operations that did not change for the period in the settings (docs/backups.md), one operation at a time under
/// `lock()`, with the body of `purge`. `other` is the other store of this window (read for its settings file only). `now` is injected. The GUI
/// calls this once per start, and only while no other process of the exe runs; the helper calls it when a session ends (`helper::sweep_at_end`).
/// The settings are read for every operation, before its lock is taken, so a switch to "off" saved while the sweep runs stops the next
/// operation, and a slow settings file never holds the operation lock. With automatic deletion off only an unfinished purge is still finished:
/// it is not an age decision, and the record can neither be restored nor cleaned any other way.
// shortcut: a settings change saved between the read and the purge of one operation applies from the next operation; upgrade: read under the
// operation's lock if that window ever matters.
pub fn retention(env: &Env, other: Option<&Env>, now: u64) -> Result<Retained> {
    guard(env)?;
    let mut out = Retained::default();
    let Some(rd) = paths::read_dir_opt(&ops_dir(env))? else { return Ok(out) };
    let mut ids: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|id| valid_op_id(id).is_ok()).collect();
    ids.sort();
    for id in ids {
        let eff = settings::effective(&settings::read(env), other.map(settings::read).as_ref());
        // Busy (another window works on it) or unreadable: skip it now; the next sweep decides.
        let Ok(_g) = lock_op(env, &id) else { continue };
        let Ok(op) = load(env, &id) else { continue }; // Broken: History lists it
        let Some(written) = manifest_written_ms(env, &id) else { continue }; // fail closed: no readable write time, no deletion
        let due = if eff.auto_delete { retention_due(&op, written, now, u64::from(eff.days) * DAY_MS) } else { op.backup_deleted.is_some() && has_backup(&op) };
        if !due {
            continue;
        }
        // `days` stays None while nothing was deleted, so an empty sweep equals `Retained::default()`
        if eff.auto_delete && out.days.is_none() {
            out.days = Some(eff.days);
        }
        let row = summary(&op); // before the purge: `backup_bytes` is what is freed
        match purge_loaded(env, &id, op) {
            Ok(_) => out.purged.push(row),
            Err(_) => out.failed.push(row),
        }
    }
    Ok(out)
}

pub const RESTORE_NONE: &str = "nothing was chosen to restore";
pub const RESTORE_UNKNOWN: &str = "an item to restore is not in this operation or has no backup";
pub const RESTORE_CHANGED: &str = "the operation changed since it was shown; look at it again";
/// Prefix; the missing candidate ids follow, comma separated.
pub const RESTORE_NEEDS: &str = "restore the folder or key that holds it too: ";
pub const RESTORE_RECOVERED: &str = "restored before an interruption";
pub const RESTORED_WITH_KEY: &str = "came back with its key";

/// Whether the record lists a quarantine payload or a registry, service or task backup.
fn backed_up(i: &ItemRecord) -> bool {
    i.no_copy.is_none() && i.has_backup()
}

/// Restore order: paths shallow first (a folder before the files inside it), then keys shallow first, then values and reverts, then services
/// and tasks last (after their files and keys). The apply order reversed for one apply; across applies the parent comes back whole first.
fn restore_rank(t: &Target) -> (u8, usize) {
    match t {
        Target::Path { path, .. } => (0, norm(path).matches('\\').count()),
        Target::RegKey { key } => (1, key.path.matches('\\').count()),
        Target::RegValue { .. } => (2, 0),
        Target::RegRevert { .. } => (2, 1),
        Target::Service { .. } => (3, 0),
        Target::Task { .. } => (3, 1),
        Target::FirewallRule { .. } => (3, 2),
    }
}

/// Whether `k` lies inside `outer` (the same hive and view, whole segments, any case); `strict` excludes `k == outer`.
fn key_within(k: &RegPath, outer: &RegPath, strict: bool) -> bool {
    if k.hive != outer.hive || k.view != outer.view {
        return false;
    }
    let (a, b) = (k.path.to_lowercase(), outer.path.to_lowercase());
    let (a, b) = (a.trim_matches('\\'), b.trim_matches('\\'));
    (a == b && !strict) || a.strip_prefix(b).is_some_and(|r| r.starts_with('\\'))
}

/// Restores every item that lists a backup and is not `Restored`, unbound (the lab, tests and `Request::Restore`; the GUI goes through
/// `restore_items`).
// shortcut: the unbound restore-all stays for the lab and `Request::Restore`; upgrade: drop `Request::Restore` once the lab uses `RestoreItems`.
pub fn restore(env: &Env, op_id: &str) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let op = load_generic(env, op_id)?;
    not_purged(&op)?;
    let sel = (0..op.items.len()).filter(|&i| backed_up(&op.items[i]) && op.items[i].restore != Some(RestoreStatus::Restored)).collect();
    restore_locked(env, op, sel, true)
}

fn restore_together(op: &Operation, idx: usize) -> Option<String> {
    op.plan.as_ref().and_then(|p| p.candidates.iter().find(|c| c.id == op.items[idx].candidate_id)).and_then(|c| c.together.clone())
}

// Both the read-only preview and the locked write bind the choice to the same records.
fn restore_selection(op: &Operation, items: &[SeenItem]) -> Result<Vec<usize>> {
    if items.is_empty() {
        return Err(Error(RESTORE_NONE.into()));
    }
    use std::collections::{HashMap, HashSet};
    let mut index = HashMap::with_capacity(op.items.len());
    for (idx, record) in op.items.iter().enumerate() {
        if index.insert(record.candidate_id.as_str(), idx).is_some() {
            return Err(Error(RESTORE_CHANGED.into()));
        }
    }
    let mut picked = HashSet::new();
    let mut sel = Vec::new();
    for s in items {
        let Some(&idx) = index.get(s.id.as_str()).filter(|&&i| backed_up(&op.items[i])) else {
            return Err(Error(RESTORE_UNKNOWN.into()));
        };
        if op.items[idx].at_ms != s.at_ms {
            return Err(Error(RESTORE_CHANGED.into()));
        }
        if picked.insert(idx) {
            sel.push(idx);
        }
    }
    // A Chocolatey record comes back whole. Do not lose the request order or silently choose between duplicate IDs.
    let groups: HashSet<_> = sel.iter().filter_map(|&i| restore_together(op, i)).collect();
    if !groups.is_empty() {
        for (i, item) in op.items.iter().enumerate() {
            if backed_up(item) && !picked.contains(&i) && restore_together(op, i).is_some_and(|g| groups.contains(&g)) {
                sel.push(i);
            }
        }
    }
    sel.retain(|&i| op.items[i].restore != Some(RestoreStatus::Restored));
    Ok(sel)
}

/// Restores the chosen items, as they were shown: each is sent with the record's `at_ms`, and the whole call is refused when any record changed
/// since, when an id is unknown or has no backup, or when a chosen item needs a container that is absent now and not chosen (`restore_links`).
/// An item that is already `Restored` is skipped, so a replayed request does nothing. Nothing is saved by a refusal.
pub fn restore_items(env: &Env, op_id: &str, items: &[SeenItem]) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let op = load_generic(env, op_id)?;
    not_purged(&op)?;
    let sel = restore_selection(&op, items)?;
    if sel.is_empty() {
        return Ok(op);
    }
    // The data of a package comes back only into an installed app that is not running: the whole call is refused, nothing is touched.
    if sel.iter().any(|&i| package::is_data_item(&op, i))
        && let Some(why) = package::data_waits(env, &op)
    {
        return Err(Error(why));
    }
    let ids: Vec<String> = sel.iter().map(|&i| op.items[i].candidate_id.clone()).collect();
    let needs = restore_links(env, &op, &ids).needs;
    if !needs.is_empty() {
        let mut missing: Vec<&str> = needs.iter().map(|l| l.to.as_str()).collect();
        missing.sort_unstable();
        missing.dedup();
        return Err(Error(format!("{RESTORE_NEEDS}{}", missing.join(", "))));
    }
    restore_locked(env, op, sel, false)
}

/// The group of a path item: from its candidate, else guessed from the extension (a record whose plan was replaced); a package operation's data
/// folder is the `Package` group with or without a candidate.
fn restore_group(env: &Env, op: &Operation, id: &str, path: &Path) -> Group {
    if let Some(f) = crate::msix::family_of_id(&op.app.id)
        && crate::msix::data_folder(env, f).is_some_and(|d| norm(&d) == norm(path))
    {
        return Group::Package;
    }
    op.plan.as_ref().and_then(|p| p.candidates.iter().find(|c| c.id == id)).map(|c| c.group).unwrap_or_else(|| {
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) { Group::Shortcuts } else { Group::ProgramFiles }
    })
}

/// Puts one item back: the checks and the write of its kind, shared by every restore. None: the record lists no backup of its kind.
// A later rescan can describe a new file under the old name. Only the plan that preceded this item can attest its ID.
fn recorded_id(op: &Operation, item: &ItemRecord) -> Option<FileId> {
    let plan = op.plan.as_ref().filter(|p| p.created_ms <= item.at_ms)?;
    let candidate = plan.candidates.iter().find(|c| c.id == item.candidate_id && c.target == item.target)?;
    path_id(&candidate.ident)
}

fn original_matches(op: &Operation, item: &ItemRecord, path: &Path) -> Option<bool> {
    let expected = item.payload_id.or_else(|| recorded_id(op, item))?;
    paths::file_id(path).ok().map(|now| now == expected)
}

const PAYLOAD_CHANGED: &str = "the quarantined object has changed";

// An old plan is not a receipt for the object stored in quarantine (including a migrated backup).
// shortcut: older writers omit payload_id. Check the kind on old records, require an item ID once those writers retire.
fn payload_problem(item: &ItemRecord, q: &Path) -> Option<&'static str> {
    let Target::Path { kind, .. } = item.target else { return Some(PAYLOAD_CHANGED) };
    match crate::scan::path_kind(q) {
        Some(actual) if actual != kind => return Some(PAYLOAD_CHANGED),
        None => return Some(CANNOT_LOOK_BACKUP),
        _ => {}
    }
    if let Some(expected) = item.payload_id {
        match paths::file_id(q) {
            Err(_) => return Some(CANNOT_LOOK_BACKUP),
            Ok(now) if now != expected => return Some(PAYLOAD_CHANGED),
            _ => {}
        }
    }
    None
}

fn absent_payload(op: &Operation, item: &ItemRecord, path: &Path) -> (RestoreStatus, Option<String>) {
    match paths::look_link(path) {
        paths::Look::File | paths::Look::Dir => match original_matches(op, item, path) {
            Some(true) => (RestoreStatus::Restored, Some("was not moved".into())),
            Some(false) => (RestoreStatus::Conflict, Some("target exists".into())),
            None => (RestoreStatus::Failed, Some(CANNOT_LOOK_ORIGINAL.into())),
        },
        paths::Look::Absent => (RestoreStatus::Missing, Some("no payload and nothing at the original location".into())),
        paths::Look::Unknown => (RestoreStatus::Failed, Some(CANNOT_LOOK_ORIGINAL.into())),
    }
}

fn restore_one(env: &Env, op: &Operation, idx: usize, q_root: &Path, install_dir: Option<&Path>) -> Option<(RestoreStatus, Option<String>)> {
    let item = op.items[idx].clone();
    match &item.target {
        Target::Path { path, .. } if item.volume_backup.is_some() => {
            let group = restore_group(env, op, &item.candidate_id, path);
            if let Some(why) = restore_block(env, path, group, install_dir, Some(op), item.unblocked_ms.is_some()) {
                return Some((RestoreStatus::Failed, Some(why)));
            }
            Some(match volume::restore(env, &op.id, &item) {
                Ok(()) => (RestoreStatus::Restored, None),
                Err(e) if e.0 == volume::OCCUPIED => (RestoreStatus::Conflict, Some(e.0)),
                Err(e) if e.0 == volume::MISSING => (RestoreStatus::Missing, Some(e.0)),
                Err(e) => (RestoreStatus::Failed, Some(e.0)),
            })
        }
        Target::Path { path, .. } => match &item.quarantine {
            None => None,
            Some(q) => {
                let group = restore_group(env, op, &item.candidate_id, path);
                let ql = paths::look_link(q);
                if matches!(ql, paths::Look::File | paths::Look::Dir) {
                    if !is_inside(q, q_root) || !q.parent().is_some_and(is_canonical) {
                        Some((RestoreStatus::Failed, Some("blocked: quarantine path is outside this operation".into())))
                    } else if let Some(why) = payload_problem(&item, q) {
                        Some((RestoreStatus::Failed, Some(why.into())))
                    } else if let Some(why) = restore_block(env, path, group, install_dir, Some(op), item.unblocked_ms.is_some()) {
                        Some((RestoreStatus::Failed, Some(why)))
                    } else {
                        Some(restore_path(q, path))
                    }
                } else if ql == paths::Look::Unknown {
                    Some((RestoreStatus::Failed, Some(CANNOT_LOOK_BACKUP.into())))
                } else {
                    // the payload is certainly not there: "was not moved" needs the original certainly there, "missing" needs both certainly gone
                    Some(absent_payload(op, &item, path))
                }
            }
        },
        Target::Service { .. } | Target::Task { .. } => item.reg_backup.as_ref().map(|b| restore_system(env, &item.target, b, item.task_folder.as_ref())),
        Target::FirewallRule { .. } => item.reg_backup.as_ref().map(|b| crate::firewall::restore(env, op, &item.target, b, item.status)),
        t => match &item.reg_backup {
            None => None,
            Some(backup) => {
                // A manual exception in an older backup must not grant write access to installation policies.
                if crate::browser::touches_policy(env, t) {
                    return Some((RestoreStatus::Failed, Some(format!("blocked: {}", first_block(&registry_blocks(env, t))))));
                }
                if let Some(result) = crate::mentions::review::restore_list_with(env, t, backup, registry::edit_value) {
                    return Some(result);
                }
                // a lifted key or value (`ItemRecord.unblocked_ms`) was removed past exactly these blocks; the backup is the user's own capture
                if item.unblocked_ms.is_none() && !registry_blocks(env, t).is_empty() && !crate::mentions::review::restorable(env, t, backup) {
                    Some((RestoreStatus::Failed, Some(format!("blocked: {}", first_block(&registry_blocks(env, t))))))
                } else if let Target::RegKey { key } = t
                    && is_assoc_key(env, key)
                {
                    Some(restore_handler(&item, key, backup))
                } else {
                    Some(restore_registry(t, backup, item.status))
                }
            }
        },
    }
}

/// An interrupted restore of a path item whose payload is gone and whose original path holds the very object the plan recorded (the same
/// `FileId`) was finished before the crash: settle it. Read only. No plan candidate (a rescan replaced the plan), another object (a
/// reinstall put a new file there) or anything else: it stays interrupted and is restored again, which compares first.
// shortcut: only path items are settled from the disk (FileId against the plan's candidate); an interrupted registry, service or task item
// settles when it is restored again (it compares first); upgrade: compare captures here.
fn recover_interrupted(env: &Env, op: &mut Operation) {
    let settled: Vec<usize> = (0..op.items.len())
        .filter(|&n| {
            let i = &op.items[n];
            if i.volume_backup.is_some() {
                return restore_interrupted(i) && matches!(volume::position(env, &op.id, i, env.protected), Ok(volume::Position::Original));
            }
            let (Target::Path { path, .. }, Some(q)) = (&i.target, &i.quarantine) else { return false };
            restore_interrupted(i)
                && paths::look_link(q) == paths::Look::Absent
                && original_matches(op, i, path) == Some(true)
        })
        .collect();
    for n in settled {
        op.items[n].restore = Some(RestoreStatus::Restored);
        op.items[n].restore_detail = Some(RESTORE_RECOVERED.into());
    }
}

/// After a key came back, the open items inside it that are exactly as their backup says were restored with it (the key's backup is the scan
/// time capture, so it can hold a value that was deleted before it). Compared only, nothing is written.
fn settle_in_key(op: &mut Operation, key: &RegPath, chosen: &[usize], now: u64) {
    for j in 0..op.items.len() {
        let it = &op.items[j];
        if chosen.contains(&j) || it.restore == Some(RestoreStatus::Restored) {
            continue;
        }
        let same = match (&it.target, &it.reg_backup) {
            (Target::RegValue { key: k, name }, Some(Ident::Value { val })) if key_within(k, key, false) => registry::read_value(k, name).is_ok_and(|cur| registry::same_data(&cur, val)),
            (Target::RegKey { key: k }, Some(Ident::Key { node })) if key_within(k, key, true) => registry::exists(k) && registry::capture(k).is_ok_and(|now| &now == node),
            _ => false,
        };
        if same {
            let it = &mut op.items[j];
            it.restore = Some(RestoreStatus::Restored);
            it.restore_detail = Some(RESTORED_WITH_KEY.into());
            it.restore_ms = Some(now);
        }
    }
}

/// The body of both restores. The caller holds the operation lock and has run `guard`, `not_purged` and the verification. `sel` holds record
/// indices; `all` recreates every emptied folder (restore-all), otherwise only those that hold a chosen path item.
/// Journal first: all chosen items are marked (`restore_ms`, no outcome) in one save before anything is touched; an outcome that is not
/// `Restored` is saved at once, and `Restored` outcomes ride on the next save (an interrupted one is settled by `recover_interrupted`).
// shortcut: every save rewrites the whole manifest (see `apply_locked`); restore-all costs one intent save, one per outcome that is not
// Restored and one at the end; keep the static plan in its own file if large restores get slow.
fn restore_locked(env: &Env, mut op: Operation, sel: Vec<usize>, all: bool) -> Result<Operation> {
    let install_dir: Option<PathBuf> = op.plan.as_ref().filter(|p| matches!(p.install_dir_status, DirStatus::Confirmed {})).and_then(|p| p.install_dir.clone());
    let q_root = op_dir(env, &op.id).join("q");
    // Never start restoring the rest of a selection on evidence from an unavailable drive.
    for idx in &sel {
        let item = &mut op.items[*idx];
        if item.volume_backup.is_some() && volume::position(env, &op.id, item, env.protected)? == volume::Position::Stored
            && item.status == ItemStatus::InProgress
        {
            item.status = ItemStatus::Removed;
            item.detail = Some("recovered after an interruption".into());
        }
    }
    let interrupted: Vec<usize> = (0..op.items.len()).filter(|&i| restore_interrupted(&op.items[i])).collect();
    recover_interrupted(env, &mut op);
    let mut sel: Vec<usize> = sel.into_iter().filter(|&i| op.items[i].restore != Some(RestoreStatus::Restored)).collect();
    // The data item of a package that is not installed (or runs) is skipped, not marked: it stays open until the app is back (D5).
    if sel.iter().any(|&i| package::is_data_item(&op, i)) && package::data_waits(env, &op).is_some() {
        sel.retain(|&i| !package::is_data_item(&op, i));
    }
    sel.sort_by_key(|&i| (restore_rank(&op.items[i].target), std::cmp::Reverse(i)));
    let now = now_ms();
    if !sel.is_empty() {
        for &i in &sel {
            let it = &mut op.items[i];
            it.restore = None;
            it.restore_detail = None;
            it.restore_ms = Some(now);
        }
        save(env, &op)?;
    }

    // Recreate the emptied folders that held a chosen item, shallowest first.
    let mut dirs: Vec<PathBuf> = op
        .empty_dirs_removed
        .iter()
        .filter(|d| all || sel.iter().any(|&i| matches!(&op.items[i].target, Target::Path { path, .. } if is_inside(path, d))))
        .cloned()
        .collect();
    dirs.sort_by_key(|d| norm(d).matches('\\').count());
    for d in &dirs {
        if restore_block(env, d, Group::ProgramFiles, install_dir.as_deref(), None, false).is_none() {
            let _ = fs::create_dir_all(d);
        }
    }

    for &idx in &sel {
        let one = if package::is_data_item(&op, idx) { Some(package::restore_data(env, &mut op, idx)) } else { restore_one(env, &op, idx, &q_root, install_dir.as_deref()) };
        let Some((st, mut detail)) = one else { continue };
        if st == RestoreStatus::Restored && interrupted.contains(&idx) && matches!(detail.as_deref(), None | Some("was not moved")) {
            detail = Some(RESTORE_RECOVERED.into());
        }
        op.items[idx].restore = Some(st);
        op.items[idx].restore_detail = detail;
        if st != RestoreStatus::Restored || op.items[idx].volume_backup.is_some() {
            save(env, &op)?;
            if op.items[idx].volume_backup.is_some() && matches!(st, RestoreStatus::Failed | RestoreStatus::Missing) {
                break;
            }
        } else if let Target::RegKey { key } = op.items[idx].target.clone() {
            settle_in_key(&mut op, &key, &sel, now);
        }
    }
    if restore_done(&op) {
        op.continue_after_reboot = None;
    }
    assoc_changed(env, &op);
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

/// What restoring `ids` drags along, read only (the live system is read: whether a folder or key exists now). `needs` are enforced by
/// `restore_items`; `uses` are a hint for the dialog. An item that is not open (no backup, or already `Restored`) is neither chosen nor a
/// container.
///
/// A chosen item needs an open item of the same operation that contains it and whose object is absent now: a folder for a path, a key for a
/// key or a value, transitively. Present containers are never pulled: nothing of an old backup is merged into a reinstalled key or folder. A
/// value is never written into a missing key, a file or subkey would recreate a hollow parent, and a folder restored after the file inside
/// it is merged and loses its own ACL, attributes, times and streams.
// shortcut: needs cover only containment (folder, key); a present container is never pulled, so a file restored into a folder that a
// reinstall made, or a value into a reinstalled key, goes into what is there now; uses cover only service/task program files, a restored
// shortcut whose target is still in quarantine is not flagged (its target is not stored); upgrade: store a shortcut's target at scan time
// and add a `uses` link.
pub fn restore_links(env: &Env, op: &Operation, ids: &[String]) -> RestoreLinks {
    links_for(env, op, ids, false)
}

// The preview needs edges between chosen records too: a parent that cannot come back blocks its children.
fn links_for(env: &Env, op: &Operation, ids: &[String], include_chosen: bool) -> RestoreLinks {
    let open = |i: &ItemRecord| backed_up(i) && i.restore != Some(RestoreStatus::Restored);
    let by_id = |id: &str| op.items.iter().find(|i| i.candidate_id == id && open(i));
    let mut chosen: Vec<&ItemRecord> = Vec::new();
    for id in ids {
        if let Some(i) = by_id(id)
            && !chosen.iter().any(|c| c.candidate_id == i.candidate_id)
        {
            chosen.push(i);
        }
    }
    let chosen_ids: std::collections::HashSet<_> = chosen.iter().map(|c| c.candidate_id.as_str()).collect();
    let is_chosen = |i: &ItemRecord| chosen_ids.contains(i.candidate_id.as_str());
    // The containers that are gone now.
    let absent: Vec<&ItemRecord> = op
        .items
        .iter()
        .filter(|i| open(i))
        .filter(|i| match &i.target {
            Target::Path { path, kind: PathKind::Dir } => paths::look_link(path) == paths::Look::Absent,
            Target::RegKey { key } => !registry::exists(key),
            _ => false,
        })
        .collect();
    let holds = |y: &ItemRecord, x: &ItemRecord| -> bool {
        match (&y.target, &x.target) {
            (Target::Path { path: yp, .. }, Target::Path { path: xp, .. }) => is_inside(xp, yp),
            (Target::RegKey { key: yk }, Target::RegValue { key, .. } | Target::RegRevert { key, .. }) => key_within(key, yk, false),
            (Target::RegKey { key: yk }, Target::RegKey { key }) => key_within(key, yk, true),
            _ => false,
        }
    };
    let mut out = RestoreLinks::default();
    let mut needed: Vec<&ItemRecord> = Vec::new();
    let mut work: Vec<&ItemRecord> = chosen.clone();
    while let Some(x) = work.pop() {
        for y in absent.iter().filter(|y| y.candidate_id != x.candidate_id && holds(y, x)) {
            if include_chosen || !is_chosen(y) {
                out.needs.push(Link { from: x.candidate_id.clone(), to: y.candidate_id.clone() });
            }
            if is_chosen(y) {
                continue;
            }
            if !needed.iter().any(|n| n.candidate_id == y.candidate_id) {
                needed.push(y);
                work.push(y);
            }
        }
    }
    // Services and tasks whose program file is inside a path item that stays removed.
    let open_paths: Vec<(&ItemRecord, &Path)> = op.items.iter().filter(|i| open(i)).filter_map(|i| if let Target::Path { path, .. } = &i.target { Some((i, path.as_path())) } else { None }).collect();
    let exists = |p: &Path| if open_paths.iter().any(|(_, q)| paths::same_or_inside(p, q)) { paths::Look::File } else { paths::look(p) };
    let sys = &env.folders.system_dir;
    for x in &chosen {
        let bins: Vec<PathBuf> = match (&x.target, &x.reg_backup) {
            (Target::Service { name }, Some(Ident::Service { node, .. })) => vec![sysobj::service_binary_in(&sysobj::svc_of_node(name, node, &env.folders.windows_dir), sys, &exists)],
            (Target::Task { .. }, Some(Ident::Task { actions, .. })) => actions.iter().filter_map(|a| crate::command::split_command(a, sys, &exists).ok().map(|s| s.0)).collect(),
            _ => vec![],
        };
        for (p, path) in &open_paths {
            if is_chosen(p) || needed.iter().any(|n| n.candidate_id == p.candidate_id) || !bins.iter().any(|b| paths::same_or_inside(b, path)) {
                continue;
            }
            let l = Link { from: x.candidate_id.clone(), to: p.candidate_id.clone() };
            if !out.uses.contains(&l) {
                out.uses.push(l);
            }
        }
    }
    out
}

/// Recreates a removed service or task from its backup. A backup is recreated only if it would have been offered: the same name, a
/// Win32 service, a program that is not Windows', a task outside `\Microsoft`. A manifest is user-writable (see `save`), so these
/// checks run again here and nothing is created when one fails.
// shortcut: a service restored while its program file is still in quarantine skips the TrustedInstaller owner check (`program_protected` checks
// only an existing file); not reachable from user-writable data (an elevated restore reads only the protected store, and a user-store
// operation cannot create a service without rights); upgrade: keep the owner SID in the backup and check it at restore.
fn system_restore_block(env: &Env, t: &Target, backup: &Ident) -> Option<String> {
    let blocked = |bs: Vec<Block>| Some(format!("blocked: {}", first_block(&bs)));
    match (t, backup) {
        (Target::Service { name }, Ident::Service { node, .. }) => {
            if !node.name.eq_ignore_ascii_case(name) {
                return Some("blocked: the backup is of another service".into());
            }
            let s = sysobj::svc_of_node(name, node, &env.folders.windows_dir);
            let bs = service_blocks(&s, &[], program_protected(env, &sysobj::service_binary(&s, &env.folders.system_dir)));
            if !bs.is_empty() {
                return blocked(bs);
            }
            None
        }
        (Target::Task { path }, Ident::Task { actions, enabled, .. }) => {
            let bs = task_blocks(&sysobj::Task { path: path.clone(), actions: actions.clone(), dirs: vec![], other: 0, enabled: *enabled, info: Default::default() });
            if !bs.is_empty() {
                return blocked(bs);
            }
            None
        }
        _ => Some("backup does not match the target".into()),
    }
}

fn restore_system(env: &Env, t: &Target, backup: &Ident, folder: Option<&TaskFolder>) -> (RestoreStatus, Option<String>) {
    if let Some(reason) = system_restore_block(env, t, backup) {
        return (RestoreStatus::Failed, Some(reason));
    }
    match (t, backup) {
        (Target::Service { name }, Ident::Service { node, .. }) => sysobj::recreate_service(env, name, node),
        (Target::Task { path }, Ident::Task { xml, actions, enabled }) => sysobj::recreate_task(env, path, xml, actions, *enabled, folder),
        _ => (RestoreStatus::Failed, Some("backup does not match the target".into())),
    }
}

const HANDLER_GONE: &str = "the file type was removed; not recreated";
const HANDLER_EXISTS: &str = "the file type has other commands now; left untouched";

/// Restore of a handler shell (docs/handlers.md). The file type's own key is never recreated (restore creates nothing apply did not delete).
/// A shell that exists next to an item that was `Removed` is compared and never written to; any other item (a delete that failed or was cut
/// halfway, `RegDeleteTree` is not atomic) is merged by `restore_registry`, which puts the missing verbs back and never overwrites.
// shortcut: an existing shell of a removed item is left untouched even when it only lacks some backed-up commands (a reinstall made it again).
fn restore_handler(item: &ItemRecord, key: &RegPath, backup: &Ident) -> (RestoreStatus, Option<String>) {
    let parent = RegPath::new(key.hive, key.view, key.path.rsplit_once('\\').map_or("", |(p, _)| p));
    if !registry::exists(&parent) {
        return (RestoreStatus::Conflict, Some(HANDLER_GONE.into()));
    }
    if let (ItemStatus::Removed, Ident::Key { node }) = (item.status, backup)
        && registry::exists(key)
    {
        return match registry::capture(key) {
            Ok(now) if &now == node => (RestoreStatus::Restored, None),
            Ok(_) => (RestoreStatus::Conflict, Some(HANDLER_EXISTS.into())),
            Err(e) => (RestoreStatus::Failed, Some(e.to_string())),
        };
    }
    restore_registry(&Target::RegKey { key: key.clone() }, backup, item.status)
}

/// Shown when a restore found the item as it was backed up although apply did not remove it (a delete that ended `AccessDenied`, `Failed`...).
pub const NOT_REMOVED: &str = "was not removed";

/// Restore of a registry key or value, comparing before writing (docs/architecture.md): an item that is already as it was backed up is `Restored`
/// with no write, and with the detail `NOT_REMOVED` when `status` says apply did not remove it. A key that exists with other or partial contents
/// is merged (never overwritten) and compared again; a value is written only into an existing key, and only when it is absent.
// shortcut: a key whose parent is gone is recreated with its parents (`registry::restore_node`); only handler shells and Run values refuse to
// recreate what apply did not delete; extend the refusal to every key if a user report shows a parent coming back.
fn restore_registry(t: &Target, backup: &Ident, status: ItemStatus) -> (RestoreStatus, Option<String>) {
    let fail = |e: std::io::Error| (RestoreStatus::Failed, Some(e.to_string()));
    let unchanged = || (RestoreStatus::Restored, (status != ItemStatus::Removed).then(|| NOT_REMOVED.to_string()));
    match (t, backup) {
        (Target::RegKey { key }, Ident::Key { node }) => {
            if registry::exists(key) && registry::capture(key).is_ok_and(|now| &now == node) {
                return unchanged();
            }
            match registry::restore_node(key, node) {
                Err(e) => fail(e),
                Ok(()) => match registry::capture(key) {
                    Ok(now) if &now == node => (RestoreStatus::Restored, None),
                    Ok(_) => (RestoreStatus::Conflict, Some("the key has other contents now; existing values were kept".into())),
                    Err(e) => fail(e),
                },
            }
        }
        (Target::RegValue { key, .. }, Ident::Value { val }) => match registry::restore_value(key, val) {
            Ok(registry::ValueRestore::Written) => (RestoreStatus::Restored, None),
            Ok(registry::ValueRestore::Equal) => unchanged(),
            Ok(registry::ValueRestore::Differs) => (RestoreStatus::Conflict, Some("the value exists with different data".into())),
            Ok(registry::ValueRestore::KeyGone) => (RestoreStatus::Conflict, Some("the key no longer exists; not recreated".into())),
            Err(e) => fail(e),
        },
        (Target::RegRevert { key, name, previous }, Ident::Value { val }) => match registry::read_value(key, name) {
            Ok(cur) if registry::same_data(&cur, val) => (RestoreStatus::Restored, None),
            Ok(cur) if registry::same_data(&cur, previous) => match registry::write_value(key, val) {
                Ok(()) => (RestoreStatus::Restored, None),
                Err(e) => fail(e),
            },
            Ok(_) => (RestoreStatus::Conflict, Some("the value was changed after the previous value was restored; kept".into())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (RestoreStatus::Conflict, Some("the value or its key no longer exists; not recreated".into())),
            Err(e) => fail(e),
        },
        _ => (RestoreStatus::Failed, Some("backup does not match the target".into())),
    }
}

/// Every item that lists a backup has a restore outcome (whatever it is): nothing is left to restore, retry or remind about. Pure.
pub fn restore_done(op: &Operation) -> bool {
    let mut backed = op.items.iter().filter(|i| i.has_backup()).peekable();
    backed.peek().is_some() && backed.all(|i| i.restore.is_some())
}

/// A restore of this item started and its outcome was never saved (a crash): marked before it was touched, no outcome, a backup listed.
pub(crate) fn restore_interrupted(i: &ItemRecord) -> bool {
    i.restore_ms.is_some() && i.restore.is_none() && i.has_backup()
}

/// Pure status rules, evaluated in order.
pub fn overall_status(op: &Operation) -> (OpStatus, Option<String>) {
    if let Some(s) = provision::status(op) {
        return s;
    }
    // P1 to P3 (docs/store-apps.md, 8.2): before `restore_done`, so a data item that was put back never turns a failed removal into `Restored`.
    if let Some(s) = package::package_status(op) {
        return s;
    }
    if restore_done(op) {
        let mut restorable = op.items.iter().filter(|i| i.has_backup());
        return if restorable.all(|i| i.restore == Some(RestoreStatus::Restored)) {
            // what was deleted without a copy cannot come back: everything else did, and the operation says so
            if op.items.iter().any(|i| i.no_copy.is_some() && i.status == ItemStatus::Removed) {
                (OpStatus::PartiallyRestored, Some(NO_COPY_LEFT.into()))
            } else {
                (OpStatus::Restored, None)
            }
        } else {
            (OpStatus::PartiallyRestored, Some("some items could not be restored".into()))
        };
    }
    // A forced operation may have no native run at all (nothing was chosen to run): then only the items decide.
    let n = match &op.native {
        Some(n) => Some(n),
        None if skips_native(op) => None,
        None => return (OpStatus::Running, None),
    };
    if let Some(n) = n {
        if let Some(e) = &n.launch_error {
            return (OpStatus::Failed, Some(format!("launch: {e}")));
        }
        let present = op.entry_after == Some(EntryState::Present);
        if (n.timed_out || n.stopped_by_user) && present {
            return (OpStatus::Running, Some("uninstaller may still be running".into()));
        }
        if present {
            return (OpStatus::Failed, Some("program still installed".into()));
        }
        if n.reboot_required && op.items.is_empty() {
            return (OpStatus::PendingReboot, None);
        }
        // P4: the removal is done, the leftovers were not looked at yet; the kept data item alone does not make the operation complete.
        if is_package_op(op) && op.verify.is_none() {
            return (OpStatus::AwaitingReview, None);
        }
    }
    if op.continue_after_reboot.is_some() && op.items.iter().any(|i| matches!(i.status, ItemStatus::Locked | ItemStatus::AccessDenied)) {
        return (OpStatus::PendingReboot, Some("waits for a restart to retry the locked items".into()));
    }
    // Some items were restored one by one and the others are still removed.
    if op.items.iter().any(|i| i.restore.is_some()) {
        return (OpStatus::PartiallyRestored, Some(SOME_RESTORED.into()));
    }
    if op.items.is_empty() {
        return (OpStatus::AwaitingReview, None);
    }
    use ItemStatus::*;
    // InProgress is included on purpose: a record that never finished is a problem, not a success.
    if op.items.iter().any(|i| matches!(i.status, Changed | Blocked | AccessDenied | Locked | Failed | InProgress)) {
        return if op.items.iter().any(|i| matches!(i.status, Removed | Reverted)) {
            (OpStatus::PartiallyCompleted, Some("some items were not removed".into()))
        } else {
            (OpStatus::Failed, Some("nothing could be removed".into()))
        };
    }
    // A launcher run has no exit code to judge (the hand-off's code means nothing); it counts as seen to the end when the game was seen going.
    // A leftovers-only operation (no uninstaller ran): no exit code and an orphaned entry are what it starts from; the warnings are the entry that stayed
    // (`verify.app_still_listed`) and a program folder that is still on disk, which the operation never removes.
    let missing = n.is_some_and(|n| n.uninstaller_missing);
    let bad_exit = !missing && n.is_some_and(|n| n.launcher_gone_ms.is_none() && !matches!(n.exit_code, Some(0) | Some(3010) | Some(1641)));
    let unfinished = n.is_some_and(|n| n.timed_out || n.stopped_by_user);
    let folder_left = missing && op.plan.as_ref().is_some_and(|p| matches!(&p.install_dir_status, DirStatus::Rejected { reason } if reason == LEFTOVERS_FOLDER_PRESENT));
    if folder_left && !op.verify.as_ref().is_some_and(|v| v.app_still_listed || !v.reappeared.is_empty()) {
        return (OpStatus::CompletedWithWarnings, Some(LEFTOVERS_FOLDER_PRESENT.into()));
    }
    if op.verify.as_ref().is_some_and(|v| v.app_still_listed || !v.reappeared.is_empty()) || (op.entry_after == Some(EntryState::Orphaned) && !missing) || bad_exit || unfinished {
        return (OpStatus::CompletedWithWarnings, Some("verification found something to look at".into()));
    }
    (OpStatus::Completed, None)
}

/// Newest first. Unreadable manifests are listed as `Broken`, never skipped.
/// The History row of an operation.
pub fn summary(op: &Operation) -> OpSummary {
    OpSummary {
        id: op.id.clone(),
        created_ms: op.created_ms,
        app_name: op.app.display_name.clone(),
        status: op.status,
        item_count: op.items.len(),
        recovery: Some(recovery::describe(op)),
        forced: op.forced.is_some(),
        continue_after_reboot: op.continue_after_reboot,
        protected: op.protected,
        backup_bytes: backup_bytes(op),
        has_backup: has_backup(op),
        backup_deleted: op.backup_deleted,
        package: is_package_op(op),
        startup: is_startup_op(op),
        browser: is_browser_op(op),
        provision: is_provision_op(op),
        manager: op.native.as_ref().and_then(|n| n.tool.as_ref()).and_then(|t| t.kind),
        uninstaller_missing: op.native.as_ref().is_some_and(|n| n.uninstaller_missing),
        retention_from_ms: None,
    }
}

// shortcut: History reads every manifest in full (5.4 ms for a 3 MB one, well under 0.1 ms for a typical one, measured 2026-12-03) so that an
// unreadable one is listed as Broken; a light parse is 3x faster but would list some unreadable manifests as normal rows.
pub fn history(env: &Env) -> Result<Vec<HistoryEntry>> {
    history_while_current(env, &AtomicBool::new(false))
}

/// Newest first: an operation by its creation time, a broken manifest by the number in its id.
fn history_key(h: &HistoryEntry) -> u64 {
    match h {
        HistoryEntry::Ok { op } => op.created_ms,
        HistoryEntry::Broken { id, .. } => id.get(3..).and_then(|n| n.parse().ok()).unwrap_or(0),
        HistoryEntry::Upgrade { up } => up.started_ms,
        HistoryEntry::Unavailable { .. } => u64::MAX,
    }
}

fn marked_history(env: &Env, protected: bool, stop: &AtomicBool) -> Result<Vec<HistoryEntry>> {
    Ok(history_while_current(env, stop)?
        .into_iter()
        .map(|mut h| {
            match &mut h {
                HistoryEntry::Ok { op } => op.protected = protected,
                HistoryEntry::Broken { protected: p, .. } | HistoryEntry::Unavailable { protected: p, .. } => *p = protected,
                _ => {}
            }
            h
        })
        .collect())
}

/// The same read-only history for the window and the plain CLI, including broken records.
pub fn combined_history(own: &Env, other: &crate::store::Other) -> Result<Vec<HistoryEntry>> {
    combined_history_while_current(own, other, &AtomicBool::new(false))
}

pub fn combined_history_while_current(own: &Env, other: &crate::store::Other, stop: &AtomicBool) -> Result<Vec<HistoryEntry>> {
    // A read failure in one store must not hide the other store or appear to be an empty history.
    let read = |env: &Env, protected| marked_history(env, protected, stop)
        .unwrap_or_else(|e| vec![HistoryEntry::Unavailable { protected, error: e.0 }]);
    let mut all = read(own, own.protected);
    crate::read_checkpoint(stop)?;
    if let Some(e) = &other.env {
        all.extend(read(e, other.protected));
    } else {
        all.push(HistoryEntry::Unavailable { protected: !own.protected, error: "the other store is not available".into() });
    }
    all.sort_by_key(|h| std::cmp::Reverse(history_key(h)));
    crate::read_checkpoint(stop)?;
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A broken manifest sorts by the number in its id, a readable one by its creation time.
    #[test]
    fn history_sort_key() {
        let broken = |id: &str| HistoryEntry::Broken { id: id.into(), path: PathBuf::new(), error: String::new(), protected: false };
        assert_eq!(history_key(&broken("op-1700")), 1700);
        assert_eq!(history_key(&broken("x")), 0);
    }

    fn route_store(tag: &str, n: u32) -> (Env, PathBuf) {
        let root = std::env::temp_dir().join(format!("uni-route-{}-{n}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        (Env::sandbox(&root, tag), root)
    }

    fn hint_cand(id: &str, blocks: Vec<Block>, target: Target) -> Candidate {
        Candidate {
            id: id.into(), group: Group::Traces, target, size: 0, evidence: vec![], blocks, score: 0, tier: Tier::Blocked, selected: false, ident: Ident::None {}, together: None, needs_rights: false, no_copy: false, volume: None,
        }
    }

    fn still_there(path: Option<&Path>) -> Block {
        Block { code: BlockCode::AppStillInstalled, detail: "still there".into(), path: path.map(Path::to_path_buf) }
    }

    fn hint_plan(candidates: Vec<Candidate>, found: Vec<Reference>) -> Plan {
        Plan {
            schema: 1, created_ms: 1, app_id: "x".into(), dry_run: false, install_dir: None, install_dir_status: DirStatus::NotSet {}, corroborated: false, still_running: vec![],
            candidates, trace: None, other_users: vec![], references: Some(References { found, ..Default::default() }), packages_unread: None, saves: vec![], managers_unread: None,
            lookalikes: vec![],
            mention_ids: None, mentions_cut: None,
        }
    }

    fn removed_dir(p: &Path) -> ItemRecord {
        ItemRecord { target: Target::Path { path: p.to_path_buf(), kind: PathKind::Dir }, candidate_id: "dir".into(), ..item(ItemStatus::Removed) }
    }

    fn value_target(n: &str) -> Target {
        Target::RegValue { key: RegPath::new(Hive::Hkcu, View::V64, r"Software\Test"), name: n.into() }
    }

    fn handler_ref(env: &Env, class: &str, path: &Path, missing: bool) -> Reference {
        let c = &env.classes[0];
        Reference { kind: RefKind::Handler, key: RegPath::new(c.hive, c.view, format!(r"{}\{class}\shell\open\command", c.path)), value: String::new(), label: String::new(), path: path.to_path_buf(), missing }
    }

    #[test]
    fn rescan_may_find_counts_freed_rows_only() {
        let (env, root) = route_store("hint", 3);
        let (inst, data, gone_dir) = (root.join("inst"), root.join("data"), root.join("nowhere"));
        fs::create_dir_all(&inst).unwrap();
        let exe = inst.join("app.exe");
        fs::write(&exe, b"x").unwrap();
        let removed_inst = [removed_dir(&inst)];
        let c = |id: &str, blocks: Vec<Block>| hint_cand(id, blocks, value_target(id));
        let plan = hint_plan(
            vec![
                c("inside", vec![still_there(Some(&exe))]),                                     // counted: its file lies in the removed folder
                c("absent", vec![still_there(Some(&gone_dir.join("x.exe")))]),                   // counted: its file is absent on disk
                c("nopath", vec![still_there(None)]),                                            // Steam, MSI: never counted
                c("mixed", vec![still_there(Some(&exe)), Block { code: BlockCode::SharedWithOtherApp, detail: "x".into(), path: None }]),
            ],
            vec![],
        );
        assert_eq!(rescan_may_find(&env, Some(&plan), &removed_inst), 2);
        assert_eq!(rescan_may_find(&env, None, &removed_inst), 0);
        // Only the data folder went: the file in the install folder is still there, so the "inside" row stays blocked (the "absent" one stays counted).
        assert_eq!(rescan_may_find(&env, Some(&plan), &[removed_dir(&data)]), 1);
        // A candidate that was itself removed is not counted again.
        let mut done = removed_dir(&inst);
        done.candidate_id = "absent".into();
        assert_eq!(rescan_may_find(&env, Some(&plan), &[removed_dir(&inst), done]), 1);
        // A retry apply that moves nothing keeps the count: items hold every apply, the second only adds a record.
        let retry = ItemRecord { candidate_id: "other".into(), ..item(ItemStatus::NotFound) };
        assert_eq!(rescan_may_find(&env, Some(&plan), &[removed_dir(&inst), retry]), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rescan_may_find_counts_handler_records_once_per_shell() {
        let (env, root) = route_store("hint2", 4);
        let inst = root.join("inst");
        fs::create_dir_all(&inst).unwrap();
        let exe = inst.join("app.exe");
        fs::write(&exe, b"x").unwrap();
        let removed = [removed_dir(&inst)];
        let refs = vec![
            handler_ref(&env, "App.file", &exe, false),
            handler_ref(&env, "App.file", &exe, false), // the same shell again
            handler_ref(&env, "Dangling.file", &exe, true), // missing: K2 seeds it already
            handler_ref(&env, "Other.file", &root.join("kept.exe"), false),
        ];
        // The kept file is present and outside the removed folder, so it is not freed.
        fs::write(root.join("kept.exe"), b"x").unwrap();
        let plan = hint_plan(vec![], refs.clone());
        assert_eq!(rescan_may_find(&env, Some(&plan), &removed), 1);
        // The shell is also a blocked candidate: it is counted once (as the candidate).
        let c = &env.classes[0];
        let shell = RegPath::new(c.hive, c.view, format!(r"{}\App.file\shell", c.path));
        let cand = hint_cand("shell", vec![still_there(Some(&exe))], Target::RegKey { key: shell });
        assert_eq!(rescan_may_find(&env, Some(&hint_plan(vec![cand], refs)), &removed), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn verify_hint_is_additive_in_json() {
        let v = Verify { app_still_listed: false, reappeared: vec![], rescan_may_find: 0 };
        assert!(!serde_json::to_string(&v).unwrap().contains("rescanMayFind"));
        assert_eq!(serde_json::from_str::<Verify>(r#"{"appStillListed":false,"reappeared":[]}"#).unwrap().rescan_may_find, 0);
        assert!(serde_json::to_string(&Verify { rescan_may_find: 2, ..v }).unwrap().contains(r#""rescanMayFind":2"#));
        let b = Block { code: BlockCode::AppStillInstalled, detail: "x".into(), path: None };
        assert!(!serde_json::to_string(&b).unwrap().contains("path"));
        assert_eq!(serde_json::from_str::<Block>(r#"{"code":"appStillInstalled","detail":"x"}"#).unwrap(), b);
    }

    fn put_manifest(e: &Env, id: &str) {
        let d = e.data_dir.join("operations").join(id);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("manifest.json"), "{}").unwrap();
    }

    /// An operation is changed in the store that holds it; an id in both stores or an invalid id is refused.
    #[test]
    fn route_table() {
        use crate::store::Other;
        let ((own, r1), (o, r2)) = (route_store("route_own", 1), route_store("route_other", 2));
        put_manifest(&own, "op-1");
        put_manifest(&o, "op-2");
        put_manifest(&own, "op-3");
        put_manifest(&o, "op-3");
        for protected in [true, false] {
            let other = Other { env: Some(o.clone()), protected };
            assert_eq!(route(&own, &other, "op-1"), Ok(Route::Own));
            assert_eq!(route(&own, &other, "op-2"), Ok(if protected { Route::Helper } else { Route::Other }));
            assert!(route(&own, &other, "op-3").unwrap_err().0.contains("both stores"));
            assert_eq!(route(&own, &other, "op-9"), Ok(Route::Own), "an unknown id is the own store's to refuse");
            assert!(route(&own, &other, "x").is_err());
            assert!(route(&own, &other, r"..\op-2").is_err());
        }
        let none = Other { env: None, protected: true };
        assert_eq!(route(&own, &none, "op-2"), Ok(Route::Own), "no other store: nothing to route to");
        let _ = (fs::remove_dir_all(r1), fs::remove_dir_all(r2));
    }

    #[test]
    fn restart_only_from_an_unguarded_unelevated_process() {
        assert!(restart_allowed(false, false));
        assert!(!restart_allowed(true, false) && !restart_allowed(false, true) && !restart_allowed(true, true));
    }

    fn app() -> InstalledApp {
        InstalledApp {
            shared_component: false,
            id: "HKCU64:X".into(), key_name: "X".into(), sources: vec![], display_name: "X".into(), display_version: None, publisher: None,
            install_location: None, display_icon: None, uninstall_string: None, quiet_uninstall_string: None, modify_path: None,
            install_date: None, estimated_size_kb: None, windows_installer: false, product_code: None, per_user: true, hidden: None, package: None, manager: None,
        }
    }

    fn item(status: ItemStatus) -> ItemRecord {
        ItemRecord {
            candidate_id: "c".into(),
            target: Target::Path { path: PathBuf::from(r"C:\x"), kind: PathKind::File },
            status,
            detail: None,
            quarantine: None,
            size: None,
            reg_backup: None,
            restore: None,
            restore_detail: None,
            at_ms: 0,
            restore_ms: None,
            displaced: None,
            volume_backup: None, no_copy: None,
            unblocked_ms: None,
            payload_id: None,
            task_folder: None,
        }
    }

    fn op(native: Option<NativeRun>, entry: Option<EntryState>, items: Vec<ItemRecord>) -> Operation {
        Operation {
            schema: 1, volume_policy: false, id: "op-1".into(), created_ms: 1, app: app(),
            launch: Launch { raw: String::new(), exe: PathBuf::new(), args: String::new(), argv: vec![], msi_product: None, package_full_name: None, launcher: None, ..Default::default() },
            native, entry_after: entry, plan: None, items, empty_dirs_removed: vec![], verify: None, status: OpStatus::Running, status_detail: None, forced: None,
            continue_after_reboot: None,
            msi: None,
            inno: None,
            protected: false,
            backup_deleted: None,
            backup_bytes: 0,
            recovery: None,
            removal_started: None,
            links: vec![],
            restore_point: None,
            startup: None,
            browser: None,
            ext_ids: vec![],
            aumids: vec![],
            path_forms: None,
            provision: None,
        }
    }

    fn run() -> NativeRun {
        NativeRun { exit_code: Some(0), ..Default::default() }
    }

    /// A forced operation with no uninstaller (`launch.exe` is empty, as `op()` builds it).
    fn forced(native: Option<NativeRun>, items: Vec<ItemRecord>) -> Operation {
        let mut o = op(native, None, items);
        o.forced = Some(Forced { picked: PathBuf::from(r"C:\x"), folder: None, search_names: vec![] });
        o
    }

    fn st(o: &Operation) -> OpStatus {
        overall_status(o).0
    }

    /// A package operation (id `msix:<family>`) with its kept data item (`restore` as given) and the recorded run.
    fn pkg_op(entry: Option<EntryState>, run: Option<NativeRun>, kept: Option<RestoreStatus>) -> Operation {
        let fam = "Sandbox.StoreNotes_sbxtest3d8bbw";
        let mut item = item(ItemStatus::Removed);
        item.target = Target::Path { path: PathBuf::from(format!(r"C:\Users\x\AppData\Local\Packages\{fam}")), kind: PathKind::Dir };
        item.quarantine = Some(PathBuf::from(r"C:\q\1_pkg"));
        item.restore = kept;
        let mut o = op(run, entry, vec![item]);
        o.app.id = format!("msix:{fam}");
        o
    }

    fn pkg_run(f: impl Fn(&mut NativeRun)) -> NativeRun {
        let mut n = NativeRun { exit_code: Some(0), package: Some(PackageRun { kept_data: true, ..Default::default() }), ..Default::default() };
        f(&mut n);
        n
    }

    #[test]
    fn package_status_rows() {
        use EntryState::*;
        // P1: still registered after the run. The data item that came back never turns this into `Restored`.
        let back = pkg_op(Some(Present), Some(pkg_run(|n| n.exit_code = Some(0x8007_3CFA))), Some(RestoreStatus::Restored));
        assert_eq!(overall_status(&back), (OpStatus::Failed, Some(package::PKG_DATA_RETURNED.to_string())));
        let still = pkg_op(Some(Present), Some(pkg_run(|_| {})), None);
        assert_eq!(st(&still), OpStatus::Failed);
        for stop in [|n: &mut NativeRun| n.timed_out = true, |n: &mut NativeRun| n.stopped_by_user = true] {
            assert_eq!(st(&pkg_op(Some(Present), Some(pkg_run(stop)), None)), OpStatus::Running, "Windows may still be removing it");
        }
        // P2: the mark is saved, no run is recorded
        let mut crashed = pkg_op(None, None, None);
        crashed.removal_started = Some(5);
        assert_eq!(st(&crashed), OpStatus::Running);
        // P3 and P4: the app is gone
        let pending = pkg_op(Some(Gone), Some(pkg_run(|n| n.package.as_mut().unwrap().pending = true)), None);
        assert_eq!(st(&pending), OpStatus::PendingReboot);
        let gone = pkg_op(Some(Gone), Some(pkg_run(|_| {})), None);
        assert_eq!(st(&gone), OpStatus::AwaitingReview, "the kept data item alone does not complete the operation");
        // the rows of a Win32 program are untouched
        assert_eq!(st(&op(Some(run()), Some(Gone), vec![])), OpStatus::AwaitingReview);
    }

    #[test]
    fn unsettled_is_the_kept_data_with_an_open_outcome() {
        use EntryState::*;
        let kept = |entry, run: Option<NativeRun>, restore| package::is_unsettled(&pkg_op(entry, run, restore));
        assert!(kept(None, None, None), "removed item, nothing recorded");
        assert!(kept(Some(Present), Some(pkg_run(|n| n.timed_out = true)), None), "still registered, stopped");
        assert!(!kept(Some(Gone), Some(pkg_run(|_| {})), None), "the app is gone: the data is simply kept");
        assert!(!kept(Some(Present), Some(pkg_run(|_| {})), Some(RestoreStatus::Restored)), "rolled back");
        let mut purged = pkg_op(None, None, None);
        purged.backup_deleted = Some(9);
        assert!(!package::is_unsettled(&purged));
        // a Win32 program is never unsettled, and a package without a kept item has nothing to protect
        assert!(!package::is_unsettled(&op(None, None, vec![item(ItemStatus::Removed)])));
        let mut bare = pkg_op(None, None, None);
        bare.items.clear();
        assert!(!package::is_unsettled(&bare));
        // purge and retention refuse it
        let mut due = pkg_op(None, None, None);
        due.created_ms = CLOCK_FLOOR_MS + DAY;
        due.status = OpStatus::AwaitingReview; // not `Running`: only the unsettled rule may refuse
        let t = CLOCK_FLOOR_MS + DAY;
        assert!(!retention_due(&due, t, t + RETENTION_MS + 1, RETENTION_MS), "an unsettled removal is never aged out");
        due.entry_after = Some(Gone);
        assert!(retention_due(&due, t, t + RETENTION_MS + 1, RETENTION_MS), "settled, it is an ordinary backup");
    }

    #[test]
    fn overall_status_table() {
        use EntryState::*;
        use ItemStatus::*;
        // no native run yet
        assert_eq!(st(&op(None, None, vec![])), OpStatus::Running);
        // launch failure, with and without items: Failed, never Restored
        let launch_fail = NativeRun { launch_error: Some("x".into()), ..run() };
        assert_eq!(st(&op(Some(launch_fail), None, vec![])), OpStatus::Failed);
        // stopped or timed out while the entry is still present: Running
        let stopped = NativeRun { stopped_by_user: true, ..run() };
        assert_eq!(st(&op(Some(stopped.clone()), Some(Present), vec![])), OpStatus::Running);
        assert_eq!(st(&op(Some(NativeRun { timed_out: true, ..run() }), Some(Present), vec![])), OpStatus::Running);
        // stopped but the entry is gone: leftovers can be searched
        assert_eq!(st(&op(Some(stopped), Some(Gone), vec![])), OpStatus::AwaitingReview);
        // still installed
        assert_eq!(st(&op(Some(run()), Some(Present), vec![])), OpStatus::Failed);
        // reboot required, no items yet
        let reboot = NativeRun { exit_code: Some(3010), reboot_required: true, ..run() };
        assert_eq!(st(&op(Some(reboot.clone()), Some(Gone), vec![])), OpStatus::PendingReboot);
        // reboot is ignored once items exist
        assert_eq!(st(&op(Some(reboot), Some(Gone), vec![item(Removed)])), OpStatus::Completed);
        assert_eq!(st(&op(Some(run()), Some(Gone), vec![])), OpStatus::AwaitingReview);
        // item problems
        assert_eq!(st(&op(Some(run()), Some(Gone), vec![item(Removed), item(Locked)])), OpStatus::PartiallyCompleted);
        assert_eq!(st(&op(Some(run()), Some(Gone), vec![item(Blocked), item(Changed)])), OpStatus::Failed);
        assert_eq!(st(&op(Some(run()), Some(Gone), vec![item(NotFound), item(AccessDenied)])), OpStatus::Failed);
        // warnings
        let mut o = op(Some(run()), Some(Gone), vec![item(Removed)]);
        o.verify = Some(Verify { app_still_listed: true, reappeared: vec![], rescan_may_find: 0 });
        assert_eq!(st(&o), OpStatus::CompletedWithWarnings);
        o.verify = Some(Verify { app_still_listed: false, reappeared: vec!["c".into()], rescan_may_find: 0 });
        assert_eq!(st(&o), OpStatus::CompletedWithWarnings);
        assert_eq!(st(&op(Some(run()), Some(Orphaned), vec![item(Removed)])), OpStatus::CompletedWithWarnings);
        assert_eq!(st(&op(Some(NativeRun { exit_code: Some(1), ..run() }), Some(Gone), vec![item(Removed)])), OpStatus::CompletedWithWarnings);
        assert_eq!(st(&op(Some(NativeRun { timed_out: true, ..run() }), Some(Gone), vec![item(Removed)])), OpStatus::CompletedWithWarnings);
        // clean
        let mut o = op(Some(run()), Some(Gone), vec![item(Removed), item(NotFound)]);
        o.verify = Some(Verify { app_still_listed: false, reappeared: vec![], rescan_may_find: 0 });
        assert_eq!(st(&o), OpStatus::Completed);
        // leftovers only (no uninstaller ran): no exit code and an orphaned entry do not warn by themselves; the entry that stayed and a folder that is still there do
        let missing = NativeRun { exit_code: None, uninstaller_missing: true, ..run() };
        assert_eq!(st(&op(Some(missing.clone()), Some(Orphaned), vec![])), OpStatus::AwaitingReview);
        let mut o = op(Some(missing.clone()), Some(Orphaned), vec![item(Removed)]);
        assert_eq!(st(&o), OpStatus::Completed);
        o.entry_after = Some(Gone);
        assert_eq!(st(&o), OpStatus::Completed);
        o.verify = Some(Verify { app_still_listed: true, reappeared: vec![], rescan_may_find: 0 });
        assert_eq!(overall_status(&o), (OpStatus::CompletedWithWarnings, Some("verification found something to look at".to_string())));
        o.verify = Some(Verify { app_still_listed: false, reappeared: vec![], rescan_may_find: 0 });
        let plan: Plan = serde_json::from_str(&format!(
            r#"{{"schema":1,"createdMs":1,"appId":"x","dryRun":false,"installDir":null,"installDirStatus":{{"type":"rejected","reason":"{LEFTOVERS_FOLDER_PRESENT}"}},"corroborated":false,"stillRunning":[],"candidates":[]}}"#
        ))
        .unwrap();
        o.plan = Some(plan);
        assert_eq!(overall_status(&o), (OpStatus::CompletedWithWarnings, Some(LEFTOVERS_FOLDER_PRESENT.to_string())));
        // the same plan on an operation that did run an uninstaller says nothing of the kind
        let mut o2 = op(Some(run()), Some(Gone), vec![item(Removed)]);
        o2.plan = o.plan.clone();
        assert_eq!(st(&o2), OpStatus::Completed);
        // restore: requires at least one restorable item, all with a restore result
        let mut a = item(Removed);
        a.quarantine = Some(PathBuf::from(r"C:\q\1_a"));
        a.restore = Some(RestoreStatus::Restored);
        let mut b = a.clone();
        assert_eq!(st(&op(Some(run()), Some(Gone), vec![a.clone(), item(Removed)])), OpStatus::Restored);
        b.restore = Some(RestoreStatus::Conflict);
        assert_eq!(st(&op(Some(run()), Some(Gone), vec![a.clone(), b.clone()])), OpStatus::PartiallyRestored);
        b.restore = None;
        assert_ne!(st(&op(Some(run()), Some(Gone), vec![a, b])), OpStatus::Restored);
        // no restorable items and a launch failure stays Failed
        assert_eq!(st(&op(Some(NativeRun { launch_error: Some("x".into()), ..run() }), None, vec![item(Failed)])), OpStatus::Failed);
        // forced, nothing to run: the items decide
        assert_eq!(st(&forced(None, vec![])), OpStatus::AwaitingReview);
        let mut o = forced(None, vec![item(Removed)]);
        o.verify = Some(Verify { app_still_listed: false, reappeared: vec![], rescan_may_find: 0 });
        assert_eq!(st(&o), OpStatus::Completed);
        assert_eq!(st(&forced(None, vec![item(Removed), item(Locked)])), OpStatus::PartiallyCompleted);
        assert_eq!(st(&forced(None, vec![item(Blocked)])), OpStatus::Failed);
        // forced with a chosen uninstaller (exe set) and no native run yet: Running; a launch error: Failed
        let mut o = forced(None, vec![]);
        o.launch.exe = PathBuf::from(r"C:\x\unins000.exe");
        assert_eq!(st(&o), OpStatus::Running);
        o.native = Some(NativeRun { launch_error: Some("x".into()), ..run() });
        assert_eq!(st(&o), OpStatus::Failed);
        // not forced and no native run: still Running even with an empty launch
        assert_eq!(st(&op(None, None, vec![item(Removed)])), OpStatus::Running);
    }

    #[test]
    fn restart_marker_status_rows() {
        use EntryState::*;
        use ItemStatus::*;
        let marked = |items: Vec<ItemRecord>| {
            let mut o = op(Some(run()), Some(Gone), items);
            o.continue_after_reboot = Some(5);
            o
        };
        assert_eq!(st(&marked(vec![item(Removed), item(Locked)])), OpStatus::PendingReboot);
        assert_eq!(st(&marked(vec![item(Removed), item(AccessDenied)])), OpStatus::PendingReboot);
        assert_ne!(st(&marked(vec![item(Removed)])), OpStatus::PendingReboot);
        assert_eq!(st(&marked(vec![item(Removed), item(Blocked)])), OpStatus::PartiallyCompleted, "only a locked item waits for a restart");
        // restored items win over the marker
        let mut a = item(Removed);
        a.quarantine = Some(PathBuf::from(r"C:\q\1_a"));
        a.restore = Some(RestoreStatus::Restored);
        let o = marked(vec![a]);
        assert_eq!(st(&o), OpStatus::Restored);
    }

    /// An item with a quarantined payload and the given restore outcome.
    fn backed(restore: Option<RestoreStatus>) -> ItemRecord {
        let mut i = item(ItemStatus::Removed);
        i.quarantine = Some(PathBuf::from(r"C:\q\1_a"));
        i.restore = restore;
        i
    }

    fn kept(i: &ItemRecord) -> ItemRecord {
        ItemRecord { no_copy: Some(NoCopy { id: FileId { volume: 9, index: 1 }, tomb: None }), ..i.clone() }
    }

    #[test]
    fn no_copy_branch_table() {
        let ok = |v: u32| Ok::<u32, String>(v);
        // the volumes are equal: the quarantine, whatever else is true
        assert_eq!(no_copy_branch(1, &ok(1), false, false), Branch::Quarantine);
        assert_eq!(no_copy_branch(1, &ok(1), true, true), Branch::Quarantine);
        // another local NTFS volume and a plan row that said so: no copy
        assert_eq!(no_copy_branch(2, &ok(1), true, true), Branch::NoCopy);
        // another volume, local NTFS, but the user was never shown "no copy": look again
        assert_eq!(no_copy_branch(2, &ok(1), false, true), Branch::Unseen);
        // another volume that is not a local NTFS volume: refused, whatever the plan said
        assert_eq!(no_copy_branch(2, &ok(1), true, false), Branch::Refused(crate::scan::NOT_LOCAL_NTFS));
        assert_eq!(no_copy_branch(2, &ok(1), false, false), Branch::Refused(crate::scan::NOT_LOCAL_NTFS));
        // the data volume cannot be read: quarantine and no-copy cannot be told apart
        assert_eq!(no_copy_branch(2, &Err("x".into()), true, true), Branch::Refused(DATA_VOLUME_UNKNOWN));
        assert_eq!(no_copy_branch(1, &Err("x".into()), false, false), Branch::Refused(DATA_VOLUME_UNKNOWN));
    }

    #[test]
    fn a_tomb_name_has_one_shape() {
        for ok in ["~uni0", "~uni12", "~uni999999"] {
            assert!(tomb_name_ok(ok), "{ok}");
        }
        for bad in ["", "~uni", "~uni1234567", "~uniX", "~uni1\\x", "..\\~uni1", "~uni1.", "uni1", "~UNI1", "~uni-1", "~uni 1", "C:\\~uni1"] {
            assert!(!tomb_name_ok(bad), "{bad}");
        }
        assert!(tomb_name_ok(&tomb_name(7)));
    }

    #[test]
    fn no_copy_items_leave_the_status_and_the_retention_alone() {
        use EntryState::*;
        // all deleted without a copy: nothing to restore, and the sweep never ages the operation (no backup to delete)
        let mut o = op(Some(run()), Some(Gone), vec![kept(&item(ItemStatus::Removed))]);
        o.created_ms = CLOCK_FLOOR_MS;
        (o.status, o.status_detail) = overall_status(&o);
        assert_eq!(o.status, OpStatus::Completed);
        assert!(!restore_done(&o) && !has_backup(&o));
        assert!(retention_from(&o, CLOCK_FLOOR_MS + DAY).is_none(), "due is false when only no-copy items are left");
        // one item with a backup that was restored and one deleted without a copy: partly restored, never Restored
        let mut back = item(ItemStatus::Removed);
        back.quarantine = Some(PathBuf::from(r"C:\q\1_a"));
        back.restore = Some(RestoreStatus::Restored);
        let o = op(Some(run()), Some(Gone), vec![back.clone(), kept(&item(ItemStatus::Removed))]);
        assert_eq!(overall_status(&o), (OpStatus::PartiallyRestored, Some(NO_COPY_LEFT.into())));
        // the same without the no-copy item is Restored
        assert_eq!(overall_status(&op(Some(run()), Some(Gone), vec![back])), (OpStatus::Restored, None));
    }

    #[test]
    fn recover_in_progress_closes_a_no_copy_item_only_when_it_is_certainly_gone() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "nc1");
        let dir = t.path().join("f");
        let mut rec = item(ItemStatus::InProgress);
        rec.target = Target::Path { path: dir.clone(), kind: PathKind::Dir };
        let with = |tomb: Option<&str>| ItemRecord { no_copy: Some(NoCopy { id: FileId { volume: 1, index: 1 }, tomb: tomb.map(Into::into) }), ..rec.clone() };
        let run = |i: ItemRecord| {
            let mut o = op(None, None, vec![i]);
            recover_in_progress(&env, &mut o);
            o.items[0].status
        };
        // nothing at the path and nothing under the tomb name: the delete had finished
        assert_eq!(run(with(Some("~uni0"))), ItemStatus::Removed);
        assert_eq!(run(with(None)), ItemStatus::Removed);
        // the folder is still there: not done
        fs::create_dir(&dir).unwrap();
        assert_eq!(run(with(Some("~uni0"))), ItemStatus::InProgress);
        fs::remove_dir(&dir).unwrap();
        // the tomb is still there: not done (and recovery deletes nothing)
        let tomb = t.path().join("~uni0");
        fs::create_dir(&tomb).unwrap();
        assert_eq!(run(with(Some("~uni0"))), ItemStatus::InProgress);
        assert!(tomb.exists());
        // a stored name that is no tomb name never counts as an absent tomb
        assert_eq!(run(with(Some("..\\f"))), ItemStatus::InProgress);
    }

    #[test]
    fn overall_status_restore_table() {
        use EntryState::*;
        use RestoreStatus::*;
        let o = |items: Vec<ItemRecord>| op(Some(run()), Some(Gone), items);
        let mixed = (OpStatus::PartiallyRestored, Some(SOME_RESTORED.to_string()));
        assert_eq!(overall_status(&o(vec![backed(None), backed(None)])).0, OpStatus::Completed, "none restored: the apply rules");
        assert_eq!(overall_status(&o(vec![backed(Some(Restored)), backed(None)])), mixed);
        assert_eq!(overall_status(&o(vec![backed(Some(Restored)), backed(Some(Restored))])), (OpStatus::Restored, None));
        assert_eq!(overall_status(&o(vec![backed(Some(Restored)), backed(Some(Conflict))])), (OpStatus::PartiallyRestored, Some("some items could not be restored".into())));
        // a Conflict alone is also "some restored" until every item has an outcome
        assert_eq!(overall_status(&o(vec![backed(Some(Conflict)), backed(None)])), mixed);
        // a restart request for a locked item wins over the mixed state
        let mut locked = item(ItemStatus::Locked);
        locked.target = Target::Path { path: PathBuf::from(r"C:\y"), kind: PathKind::File };
        let mut m = o(vec![backed(Some(Restored)), backed(None), locked.clone()]);
        assert_eq!(overall_status(&m), mixed);
        m.continue_after_reboot = Some(5);
        assert_eq!(overall_status(&m).0, OpStatus::PendingReboot);
        // restore all, then one more item is removed and backed up: mixed again
        assert_eq!(overall_status(&o(vec![backed(Some(Restored)), backed(Some(Restored)), backed(None)])), mixed);
    }

    #[test]
    fn restore_done_table() {
        use RestoreStatus::*;
        let o = |items: Vec<ItemRecord>| op(None, None, items);
        assert!(!restore_done(&o(vec![])), "no items");
        assert!(!restore_done(&o(vec![item(ItemStatus::Removed)])), "no backups");
        assert!(restore_done(&o(vec![backed(Some(Restored)), item(ItemStatus::Locked)])), "items without a backup do not count");
        assert!(restore_done(&o(vec![backed(Some(Conflict)), backed(Some(Missing))])));
        assert!(!restore_done(&o(vec![backed(Some(Restored)), backed(None)])), "one open item");
        let mut interrupted = backed(None);
        interrupted.restore_ms = Some(9);
        assert!(restore_interrupted(&interrupted));
        assert!(!restore_done(&o(vec![backed(Some(Restored)), interrupted.clone()])), "an interrupted restore is not done");
        interrupted.restore = Some(Restored);
        assert!(!restore_interrupted(&interrupted));
        let mut gone = backed(None);
        gone.restore_ms = Some(9);
        gone.quarantine = None;
        assert!(!restore_interrupted(&gone), "a purged item is not interrupted");
    }

    #[test]
    fn restore_rank_order() {
        let key = |p: &str| Target::RegKey { key: RegPath::new(Hive::Hkcu, View::V64, p) };
        let ordered = vec![
            Target::Path { path: PathBuf::from(r"C:\a\b"), kind: PathKind::Dir },
            Target::Path { path: PathBuf::from(r"C:\a\b\f.txt"), kind: PathKind::File },
            key(r"Software\V"),
            key(r"Software\V\Sub"),
            Target::RegValue { key: RegPath::new(Hive::Hkcu, View::V64, "Run"), name: "v".into() },
            Target::RegRevert { key: RegPath::new(Hive::Hkcu, View::V64, "Run"), name: "r".into(), previous: RegVal { name: "r".into(), kind: 1, data: vec![] } },
            Target::Service { name: "s".into() },
            Target::Task { path: r"\t".into() },
        ];
        // every order of the same list sorts back to this one (a fixed set of rotations and the reverse is enough to see a key that ties wrongly)
        for shift in 0..ordered.len() {
            let mut v: Vec<Target> = ordered.iter().cycle().skip(shift).take(ordered.len()).cloned().collect();
            v.sort_by_key(restore_rank);
            assert_eq!(v, ordered, "rotated by {shift}");
        }
        let mut v: Vec<Target> = ordered.iter().rev().cloned().collect();
        v.sort_by_key(restore_rank);
        assert_eq!(v, ordered);
    }

    /// The rule that keeps an elevated process on the protected store: only a non-elevated process may use the user store.
    #[test]
    fn store_rule_table() {
        // (sandbox, protected, elevated) -> allowed
        for (s, p, e, ok) in [
            (false, false, false, true),
            (false, false, true, false),
            (false, true, false, true),
            (false, true, true, true),
            (true, false, false, true),
            (true, false, true, true),
            (true, true, false, true),
            (true, true, true, true),
        ] {
            assert_eq!(elevated_store_ok(s, p, e), ok, "sandbox {s}, protected {p}, elevated {e}");
        }
    }

    fn holder(pid: u32) -> Holder {
        Holder { pid, started: 1, name: "x".into(), image: "x.exe".into(), service: None, kind: HolderKind::MainWindow, block: None }
    }

    fn holders_item(pids: &[u32]) -> ItemHolders {
        ItemHolders { candidate_id: "c".into(), files: 1, folders: 0, truncated: false, holders: pids.iter().map(|p| holder(*p)).collect(), reasons: 0, error: None }
    }

    /// The close acts only on the stored list for this operation, and only if the confirmed PIDs are exactly its PIDs.
    #[test]
    fn close_needs_the_pids_that_were_shown() {
        let shown = || Some(("op-1".to_string(), vec![holders_item(&[10, 11]), holders_item(&[11])]));
        assert!(confirmed_holders(None, "op-1", vec![10, 11]).is_err(), "nothing was shown");
        assert!(confirmed_holders(shown(), "op-2", vec![10, 11]).is_err(), "another operation");
        assert!(confirmed_holders(shown(), "op-1", vec![]).is_err(), "nothing confirmed");
        assert!(confirmed_holders(shown(), "op-1", vec![10]).is_err(), "fewer than shown");
        assert!(confirmed_holders(shown(), "op-1", vec![10, 11, 12]).is_err(), "more than shown");
        assert!(confirmed_holders(shown(), "op-1", vec![10, 12]).is_err(), "other pid");
        let ok = confirmed_holders(shown(), "op-1", vec![11, 10, 10]).unwrap();
        assert_eq!(ok.iter().map(|h| h.pid).collect::<Vec<_>>(), vec![10, 11, 11]);
    }

    #[test]
    fn continues_after_reboot_table() {
        let mut o = op(None, None, vec![]);
        assert!(!continues_after_reboot(&o, 1_000_000));
        o.continue_after_reboot = Some(100);
        assert!(continues_after_reboot(&o, 101));
        assert!(!continues_after_reboot(&o, 100));
        assert!(!continues_after_reboot(&o, 50));
    }

    #[test]
    fn mark_native_reboot_table() {
        use EntryState::*;
        let reboot = NativeRun { exit_code: Some(3010), reboot_required: true, ended_ms: 7, ..run() };
        let marked = |mut o: Operation| {
            (o.status, o.status_detail) = overall_status(&o);
            mark_native_reboot(&mut o);
            o.continue_after_reboot
        };
        assert_eq!(marked(op(Some(reboot.clone()), Some(Gone), vec![])), Some(7));
        assert_eq!(marked(op(Some(reboot), Some(Present), vec![])), None, "the entry is still there: the run failed");
        assert_eq!(marked(op(Some(run()), Some(Gone), vec![])), None);
    }

    #[test]
    fn target_key_is_stable() {
        let k = RegPath::new(Hive::Hkcu, View::V32, r"Software\Foo\Bar");
        let k2 = RegPath::new(Hive::Hkcu, View::V32, r"SOFTWARE\foo\BAR");
        assert_eq!(target_key(&Target::RegKey { key: k.clone() }), target_key(&Target::RegKey { key: k2.clone() }));
        assert_eq!(target_key(&Target::RegKey { key: k.clone() }), r"key:hkcu32:software\foo\bar");
        let hku = RegPath::new(Hive::Hku, View::V64, r"S-1-5-21-1-2-3-1000\Software\Foo");
        assert_eq!(target_key(&Target::RegKey { key: hku }), r"key:hku64:s-1-5-21-1-2-3-1000\software\foo");
        assert_eq!(target_key(&Target::RegValue { key: k, name: "Run".into() }), r"value:hkcu32:software\foo\bar|run");
        let p = |s: &str| Target::Path { path: PathBuf::from(s), kind: PathKind::File };
        assert_eq!(target_key(&p(r"C:\A\B\")), target_key(&p("c:/a/b")));
        assert_eq!(target_key(&p(r"C:\A\B")), r"path:c:\a\b");
        // Services and tasks: any case is the same id.
        let svc = |n: &str| Target::Service { name: n.into() };
        assert_eq!(target_key(&svc("LabSvcTool")), "service:labsvctool");
        assert_eq!(target_key(&svc("LabSvcTool")), target_key(&svc("LABSVCTOOL")));
        let task = |n: &str| Target::Task { path: n.into() };
        assert_eq!(target_key(&task(r"\Lab Vendor\Update")), r"task:\lab vendor\update");
        assert_eq!(target_key(&task(r"\Lab Vendor\Update")), target_key(&task(r"\LAB vendor\UPDATE")));
    }

    #[test]
    fn same_ident_ignores_running() {
        let node = |v: &str| RegNode { name: "S".into(), values: vec![RegVal { name: "ImagePath".into(), kind: 1, data: v.as_bytes().to_vec() }], keys: vec![] };
        let svc = |n: &str, running| Ident::Service { node: node(n), running };
        assert!(same_ident(&svc("a", None), &svc("a", Some(true))), "only the running state differs");
        assert!(same_ident(&svc("a", Some(false)), &svc("a", Some(true))));
        assert!(!same_ident(&svc("a", None), &svc("b", None)), "a different key");
        let task = |x: &str| Ident::Task { xml: x.into(), actions: vec![], enabled: true };
        assert!(same_ident(&task("a"), &task("a")));
        assert!(!same_ident(&task("a"), &task("b")));
        assert!(!same_ident(&task("a"), &Ident::None {}));
    }

    #[test]
    fn export_names_are_sanitized() {
        assert_eq!(safe_file_name("HKLM64:{AB}*?"), "HKLM64__AB___");
        assert_eq!(safe_file_name(&"x".repeat(200)).len(), 80);
        assert_eq!(safe_file_name(r"..\evil/name"), ".._evil_name");
    }

    #[test]
    fn quarantine_slot_skips_named_paths() {
        let t = tempfile::tempdir().unwrap();
        let q = t.path();
        let named = |p: PathBuf| ItemRecord { quarantine: Some(p), ..item(ItemStatus::InProgress) };
        let items = vec![named(q.join("2_a")), item(ItemStatus::Removed)];
        assert_eq!(quarantine_slot(q, &[], 2, "a").unwrap(), q.join("2_a"), "nothing on disk, no record");
        assert_eq!(quarantine_slot(q, &items, 2, "a").unwrap(), q.join("3_a"), "a record names 2_a although it is not on disk");
        fs::write(q.join("3_a"), b"x").unwrap();
        assert_eq!(quarantine_slot(q, &items, 2, "a").unwrap(), q.join("4_a"), "3_a is on disk");
    }

    /// Class A and D: a path that cannot be looked at counts as present, and an interrupted record is not settled on it.
    #[test]
    fn cannot_look_is_present() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::sandbox(dir.path(), "cl1");
        let Some(denied) = paths::denied() else {
            eprintln!("skipped: no denied path");
            return;
        };
        let denied = denied.as_path();
        assert!(target_exists(&env, &Target::Path { path: denied.to_path_buf(), kind: PathKind::File }));
        assert!(!target_exists(&env, &Target::Path { path: dir.path().join("nope"), kind: PathKind::File }));
        // an interrupted record whose payload cannot be looked at is not "done"
        let mut o = op(None, None, vec![ItemRecord { quarantine: Some(denied.to_path_buf()), ..item(ItemStatus::InProgress) }]);
        recover_in_progress(&env, &mut o);
        assert_eq!(o.items[0].status, ItemStatus::InProgress);
        // a manifest that cannot be looked at is not "no operation folder"
        assert!(!exists(&env, "op-1"));
    }

    #[test]
    fn purge_waits_for_the_operation_lock() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "purge_wait");
        let g = lock();
        let h = std::thread::spawn(move || purge(&env, "op-1"));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!h.is_finished(), "a purge never runs while an apply or a restore holds the lock");
        drop(g);
        assert!(h.join().unwrap().is_err(), "no manifest: it read nothing before it had the lock");
    }

    const DAY: u64 = 24 * 60 * 60 * 1000;

    /// A finished operation with one quarantined payload, dated well after the clock floor.
    fn due_op() -> Operation {
        let mut q = item(ItemStatus::Removed);
        q.quarantine = Some(PathBuf::from(r"C:\q\1_a"));
        let mut o = op(Some(run()), Some(EntryState::Gone), vec![q]);
        o.created_ms = CLOCK_FLOOR_MS;
        o.status = OpStatus::Completed;
        o
    }

    #[test]
    fn retention_due_table() {
        let t = CLOCK_FLOOR_MS + DAY; // the manifest's write time
        let now = t + RETENTION_MS + 1;
        let due = |o: &Operation, written: u64, now: u64| retention_due(o, written, now, RETENTION_MS);
        let o = due_op();
        assert!(due(&o, t, now), "90 days and 1 ms");
        assert!(!due(&o, t, t + RETENTION_MS), "exactly 90 days is not older than 90 days");
        // the period is the argument, not the default
        let with = |p: u64, age: u64| retention_due(&o, t, t + age, p * DAY);
        assert!(with(30, 30 * DAY + 1) && !with(30, 30 * DAY), "30 days: due after, not at, the period");
        assert!(!with(30, 29 * DAY));
        assert!(!with(365, 100 * DAY) && with(365, 365 * DAY + 1), "365 days keeps a 100 day old backup");
        assert!(with(7, 7 * DAY + 1), "the floor");
        assert!(!retention_due(&o, t, u64::MAX, u64::MAX), "an overflowing period is never due");
        assert!(!due(&o, now + DAY, now), "written in the future");
        assert!(!due(&o, u64::MAX, now), "no overflow");
        let mut x = due_op();
        x.items[0].at_ms = now + DAY;
        assert!(!due(&x, t, now), "an item time in the future");
        x.items[0].at_ms = now - DAY;
        assert!(!due(&x, t, now), "an item changed a day ago");
        let mut x = due_op();
        x.created_ms = 946_684_800_000; // 2000-01-01: a reset clock
        assert!(!due(&x, t, now), "dated before the clock floor");
        let mut x = due_op();
        x.status = OpStatus::Running;
        assert!(!due(&x, t, now));
        let mut x = due_op();
        x.continue_after_reboot = Some(t);
        assert!(!due(&x, t, now));
        let mut x = due_op();
        x.items.push(item(ItemStatus::InProgress));
        assert!(!due(&x, t, now));
        // problem items next to a quarantined one never made it into `q`: still due
        for st in [ItemStatus::Locked, ItemStatus::AccessDenied, ItemStatus::Failed, ItemStatus::Changed, ItemStatus::Blocked] {
            let mut x = due_op();
            x.items.push(item(st));
            assert!(due(&x, t, now), "{st:?}");
        }
        // restored
        let mut x = due_op();
        x.items[0].restore = Some(RestoreStatus::Restored);
        assert!(!due(&x, t, now), "all restored: nothing left");
        x.items.push({
            let mut c = item(ItemStatus::Removed);
            c.quarantine = Some(PathBuf::from(r"C:\q\2_b"));
            c.restore = Some(RestoreStatus::Conflict);
            c
        });
        assert!(due(&x, t, now), "PartiallyRestored: the conflicting payload is left");
        let mut x = due_op();
        x.items[0].quarantine = None;
        assert!(!due(&x, t, now), "nothing to restore");
        // a registry backup alone counts
        x.items[0].reg_backup = Some(Ident::None {});
        assert!(due(&x, t, now));
        // an interrupted restore is never due; a restore time counts as a change of the item
        let mut x = due_op();
        x.items[0].restore_ms = Some(now - DAY);
        assert!(!due(&x, t, now), "interrupted: a restore may be half done");
        x.items[0].restore = Some(RestoreStatus::Conflict);
        assert!(!due(&x, t, now), "restored a day ago: the age counts from it");
        x.items[0].restore_ms = Some(t);
        assert!(due(&x, t, now), "restored long ago and a conflict is left");
        // purged and unfinished
        let mut x = due_op();
        x.backup_deleted = Some(1);
        assert!(due(&x, now, now), "unfinished: finished whatever its age");
        x.items[0].quarantine = None;
        assert!(!due(&x, t, now), "finished: never touched again");
    }

    #[test]
    fn retention_from_is_none_for_each_ineligible_state() {
        let t = CLOCK_FLOOR_MS + DAY;
        assert_eq!(retention_from(&due_op(), t), Some(t), "an eligible operation ages from the write time");
        let mut x = due_op();
        x.items[0].at_ms = t + DAY;
        assert_eq!(retention_from(&x, t), Some(t + DAY), "or from its latest item change");
        let none = |f: &dyn Fn(&mut Operation)| {
            let mut x = due_op();
            f(&mut x);
            retention_from(&x, t).is_none()
        };
        assert!(none(&|x| x.backup_deleted = Some(1)), "purged or being purged");
        assert!(none(&|x| x.items[0].quarantine = None), "nothing to restore");
        assert!(none(&|x| x.items[0].restore = Some(RestoreStatus::Restored)), "all restored");
        assert!(none(&|x| x.status = OpStatus::Running), "in flight");
        assert!(none(&|x| x.continue_after_reboot = Some(t)), "a restart reminder");
        assert!(none(&|x| x.items.push(item(ItemStatus::InProgress))), "a step in flight");
        assert!(none(&|x| x.created_ms = 946_684_800_000), "a reset clock");
    }

    #[test]
    fn retention_decides_under_the_lock() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "retention_lock");
        let mut o = due_op();
        o.id = "op-1".into();
        let q = op_dir(&env, "op-1").join("q");
        o.items[0].quarantine = Some(q.join("1_a"));
        save(&env, &o).unwrap();
        fs::create_dir_all(&q).unwrap();
        fs::write(q.join("1_a"), b"x").unwrap();
        let manifest = manifest_path(&env, "op-1");
        let set_time = |ms: u64| {
            let f = fs::OpenOptions::new().write(true).open(&manifest).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms)).unwrap();
        };
        let t0 = CLOCK_FLOOR_MS + DAY;
        set_time(t0);
        let now = t0 + RETENTION_MS + 1;
        let g = lock();
        let h = std::thread::spawn(move || retention(&env, None, now));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!h.is_finished(), "the sweep never decides while an apply or a restore holds the lock");
        set_time(now - DAY); // a restore that finished just now rewrote the manifest
        drop(g);
        assert_eq!(h.join().unwrap().unwrap(), Retained::default(), "decided on the record as it is under the lock");
        assert!(q.join("1_a").exists());
    }

    #[test]
    fn op_id_validation() {
        assert!(valid_op_id("op-1").is_ok());
        assert!(valid_op_id("op-1731800000000").is_ok());
        for bad in [r"..\x", "op-", "op-12a", "op-123456789012345678901", "", "x-1", "op--1", "OP-1", r"op-1\..\x"] {
            assert_eq!(valid_op_id(bad), Err(Error("invalid operation id".into())), "{bad}");
        }
    }
}
