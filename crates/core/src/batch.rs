//! Batch uninstall: several programs' own uninstallers started one after another from one confirmation (docs/batch.md).
//! Each program stays its own `Operation` (journal, history, restore, review); the batch only runs the queue and keeps a small record
//! (`batches\b-<ms>.json`) to show and continue an interrupted queue. Nothing here scans or applies: the user reviews every program's
//! leftovers afterwards, one program at a time.
// shortcut: a quiet queue (docs/quiet.md) runs only the programs that have a command without windows; the others show their own window, in the user's
// order. Upgrade: a per-vendor table of more silent switches (docs/shortcuts.md).
use crate::env::Env;
use crate::model::*;
use crate::{ops, paths};
use crate::{Error, Result, now_ms};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

pub mod preview;
mod lease;
mod summary;
mod resume;
pub use summary::{Reason, Row, State, Summary, summary};
pub use resume::{Resume, prepare_remaining, continue_from};
pub use lease::reserve;

pub const GONE: &str = "the program is no longer in the list";
pub const CHANGED: &str = "the uninstall command changed after the list was confirmed";
pub const LIST_CHANGED: &str = "the list changed; look at it again";
pub const RUNNING: &str = "a batch is already running";
pub const UNRESOLVED: &str = "check the interrupted queue before continuing";
/// The name of the file one running queue holds for the whole store, across processes (the window and `uni` take it the same way).
const QUEUE_LOCK: &str = "queue.lock";
pub const NOTHING: &str = "none of these programs can be uninstalled";
const MAX_RECORD: u64 = 64 << 20;

/// `^b-[0-9]{1,20}$` without a regex crate.
pub fn valid_id(id: &str) -> Result<()> {
    match id.strip_prefix("b-") {
        Some(n) if (1..=20).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) => Ok(()),
        _ => Err(Error("invalid batch id".into())),
    }
}

fn dir(env: &Env) -> PathBuf {
    env.data_dir.join("batches")
}

// shortcut: records live in the store of the GUI process that ran the batch and are never purged; an elevated GUI and a GUI without rights do
// not see each other's records.
fn path(env: &Env, id: &str) -> PathBuf {
    dir(env).join(format!("{id}.json"))
}

/// A registry key or an uninstall command can be reused by a different version or program.
/// Bind the approval to its identity, scope and warnings as well. The digest is for comparison,
/// never a source of commands or a signature. Leave volatile display metadata out of the binding.
pub fn identity(app: &InstalledApp, via_manager: bool) -> Result<String> {
    let package = app.package.as_ref().map(|p| (&p.full_name, &p.installed_path));
    let manager = app.manager.as_ref().filter(|_| via_manager)
        .map(|m| (m.kind, &m.id, &m.version, m.global, &m.root, &m.meta));
    crate::trace::sha256_hex(&serde_json::to_vec(&(
        &app.id, &app.key_name, &app.display_name, &app.display_version, &app.publisher,
        &app.install_location, &app.install_date, app.windows_installer, &app.product_code,
        app.per_user, app.hidden, app.shared_component, package, manager,
    ))?)
}

fn approved(item: &BatchItem, app: &InstalledApp, launch: &Launch, quiet: bool) -> bool {
    item.identity.is_some() && identity(app, item.via_manager).ok() == item.identity
        && launch.same_run(&item.launch, quiet, item.via_manager)
}

/// Describes the programs for the confirmation screen, in the given order without duplicates. Read-only, like `ops::preview`. A package manager's
/// command runs for a manager-only program (`scoop:`, `choco:`) always, and, with `managers`, for a program with its own uninstaller that Chocolatey
/// owns one-to-one when the manager may run in this process; the others never.
pub fn prepare(env: &Env, ids: &[String], managers: bool) -> Vec<BatchEntry> {
    let ctx = crate::manager::RunCtx::of(env);
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    // One read of the registry program list for every registry id of this call (the confirmation screen calls it again on every reorder; the list was read once
    // per id: 18 ms each, 2.4 s for 135 ids). Never kept across calls, and `run` reads each program live again before it starts it. A failed read makes
    // every registry id unreadable, as a failed read does for `describe` (fail closed).
    let mut programs: Option<Result<Vec<InstalledApp>>> = None;
    for id in ids {
        if !seen.insert(id) {
            continue;
        }
        let described = if crate::inventory::is_registry_id(id) {
            match programs.get_or_insert_with(|| crate::inventory::registry_programs(env)) {
                Ok(all) => ops::describe_with(env, id, Some(all)),
                Err(e) => Err(e.clone()),
            }
        } else {
            ops::describe(env, id)
        };
        out.push(match described {
            // Fail closed: a program that cannot be read is never started.
            Err(_) => BatchEntry { app_id: id.clone(), app: None, launch: None, excluded: Some(GONE.into()), via_manager: false, preview: Default::default() },
            Ok(d) => {
                let manager = d.launch.as_ref().and_then(|l| l.manager.as_ref());
                let only = manager.is_some_and(|m| m.only);
                let selected = only || (manager.is_some() && managers && d.manager_refused.is_none());
                let preview = preview::describe(&d, selected, ctx);
                let excluded = if ops::is_self(&d.app) { Some(ops::SELF.to_string()) }
                    else if d.launch.is_none() { d.launch_error }
                    else if only { d.manager_refused }
                    else { None };
                let launch = d.launch.filter(|_| excluded.is_none());
                let via_manager = selected && launch.is_some();
                BatchEntry { app_id: id.clone(), app: Some(d.app), launch, excluded, via_manager, preview }
            }
        });
    }
    out
}

/// The entries the user confirmed: `shown` is what `prepare` returned to the UI, and `ids` must be exactly its runnable ids in order.
pub fn confirmed(shown: Option<Vec<BatchEntry>>, ids: &[String]) -> Result<Vec<BatchEntry>> {
    match shown {
        Some(entries) if entries.iter().filter(|e| e.launch.is_some()).map(|e| &e.app_id).eq(ids.iter()) => Ok(entries),
        _ => Err(Error(LIST_CHANGED.into())),
    }
}

/// Starts the record for the confirmed entries. The guard comes first: debug builds refuse outside the sandbox, an elevated process
/// refuses the user store.
pub fn create(env: &Env, entries: &[BatchEntry], quiet: bool, managers: bool) -> Result<Batch> {
    create_record(env, entries, quiet, managers, None)
}

fn create_record(env: &Env, entries: &[BatchEntry], quiet: bool, managers: bool, resume_of: Option<String>) -> Result<Batch> {
    ops::guard(env)?;
    let mut ids = std::collections::HashSet::new();
    let mut items = Vec::new();
    for e in entries {
        let (Some(app), Some(launch)) = (&e.app, &e.launch) else { continue };
        if e.excluded.is_some() || e.via_manager && launch.manager.is_none() || !ids.insert(&app.id) {
            return Err(Error(LIST_CHANGED.into()));
        }
        items.push(BatchItem {
            app_id: e.app_id.clone(), name: app.display_name.clone(), identity: Some(identity(app, e.via_manager)?),
            launch: launch.clone(), op_id: None, run: None, status: None, skipped: None, via_manager: e.via_manager,
        });
    }
    if items.is_empty() {
        return Err(Error(NOTHING.into()));
    }
    fs::create_dir_all(dir(env))?;
    let ms = now_ms();
    let mut b = Batch { id: format!("b-{ms}"), created_ms: ms, items, stopped: None, ended_ms: None, quiet, managers,
        resume_of, continued_by: None, dismissed: false };
    loop {
        // Two windows can pick the very same millisecond. Neither may replace the other's record.
        match paths::write_new_report(&path(env, &b.id), &encoded(&b)?) {
            Ok(()) => return Ok(b),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                b.created_ms += 1;
                b.id = format!("b-{}", b.created_ms);
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn encoded(b: &Batch) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec_pretty(b)?;
    if bytes.len() as u64 > MAX_RECORD {
        return Err(Error("batch record is too large".into()));
    }
    Ok(bytes)
}

pub fn save(env: &Env, b: &Batch) -> Result<()> {
    valid_id(&b.id)?;
    fs::create_dir_all(dir(env))?;
    paths::write_record(&path(env, &b.id), &[&encoded(b)?])?;
    Ok(())
}

pub fn load(env: &Env, id: &str) -> Result<Batch> {
    valid_id(id)?;
    if !paths::is_canonical(&dir(env)) {
        return Err(Error("invalid batch folder".into()));
    }
    let bytes = paths::read_capped(&path(env, id), MAX_RECORD).map_err(|_| Error("cannot read the batch record".into()))?;
    let b: Batch = serde_json::from_slice(&bytes)?;
    if b.id != id {
        return Err(Error("batch id does not match its file name".into()));
    }
    Ok(b)
}

/// Open just the requested member, from the store that actually owns the operation.
/// A summary row (or an operation id supplied by a stale window) cannot authorize a different review.
pub fn operation(env: &Env, other: &crate::store::Other, id: &str, op_id: &str) -> Result<(Operation, bool)> {
    let b = load(env, id)?;
    let mut matching = b.items.iter().filter(|i| i.op_id.as_deref() == Some(op_id));
    let it = matching.next().ok_or_else(|| Error(LIST_CHANGED.into()))?;
    if matching.next().is_some() || it.skipped.is_some() || summary::writing(env, id)? || !linked(env, &b) {
        return Err(Error(LIST_CHANGED.into()));
    }
    let (op, protected) = ops::load_routed(env, other, op_id)?;
    if !summary::row(it, &b, Some(&op), ops::boot_ms(), false).can_open {
        return Err(Error(LIST_CHANGED.into()));
    }
    Ok((op, protected))
}

fn record_lock(env: &Env, id: &str) -> Result<fs::File> {
    valid_id(id)?;
    if !paths::is_canonical(&dir(env)) {
        return Err(Error("invalid batch folder".into()));
    }
    ops::hold_lock_file_for(&path(env, id).with_extension("lock"), RUNNING, std::time::Duration::ZERO)
}

fn queue_lock(env: &Env) -> Result<fs::File> {
    if !paths::is_canonical(&dir(env)) {
        return Err(Error("invalid batch folder".into()));
    }
    ops::hold_lock_file_for(&dir(env).join(QUEUE_LOCK), RUNNING, std::time::Duration::ZERO)
}

fn linked(env: &Env, b: &Batch) -> bool {
    b.resume_of.as_deref().is_none_or(|id| id != b.id && load(env, id).is_ok_and(|p| p.continued_by.as_ref() == Some(&b.id)))
}

fn pending(b: &Batch) -> bool {
    !b.dismissed && b.continued_by.is_none() && (b.ended_ms.is_none()
        || (b.items.iter().any(summary::untouched) && match b.stopped {
            Some(BatchStop::Interrupted {}) => b.resume_of.is_some(),
            Some(_) => true,
            None => false,
        }))
}

/// Unfinished or stopped queues with remaining work, newest first. Bad files and uncommitted children are skipped.
pub fn interrupted(env: &Env) -> Result<Vec<Batch>> {
    ops::store_guard(env)?;
    let Some(rd) = crate::paths::read_dir_opt(&dir(env))? else { return Ok(vec![]) };
    if !paths::is_canonical(&dir(env)) {
        return Err(Error("invalid batch folder".into()));
    }
    // Enumerating must neither create a lock nor hold one while reading older records.
    // Both dismissal and continuation acquire the real locks and reload before writing.
    if summary::held(&dir(env).join(QUEUE_LOCK))? {
        return Ok(vec![]);
    }
    let mut all: Vec<Batch> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let stem = p.file_stem()?.to_str()?.to_string();
            (p.extension()? == "json" && valid_id(&stem).is_ok()).then_some(stem)
        })
        .filter_map(|id| load(env, &id).ok())
        .filter(|b| pending(b) && linked(env, b) && matches!(summary::writing(env, &b.id), Ok(false)))
        .collect();
    all.sort_by_key(|b| std::cmp::Reverse(b.created_ms));
    Ok(all)
}

/// Dismiss a single prompt. Preserve the actual outcome of a stopped queue.
pub fn close(env: &Env, id: &str) -> Result<Batch> {
    ops::guard(env)?;
    let _record = record_lock(env, id)?;
    let _queue = queue_lock(env)?;
    let mut b = load(env, id)?;
    if pending(&b) {
        b.stopped.get_or_insert(BatchStop::Interrupted {});
        b.ended_ms.get_or_insert_with(now_ms);
        b.dismissed = true;
        save(env, &b)?;
    }
    Ok(b)
}

impl From<&NativeRun> for BatchRun {
    fn from(n: &NativeRun) -> Self {
        let wait = if crate::native::not_launched(n) { BatchWait::NotLaunched }
            else if n.timed_out { BatchWait::TimedOut }
            else if n.stopped_by_user { BatchWait::Stopped }
            else if crate::native::untracked(n) { BatchWait::Untracked }
            else { BatchWait::Ended };
        Self {
            elapsed_ms: n.ended_ms.saturating_sub(n.started_ms), ended_ms: n.ended_ms, wait,
            reboot_required: n.reboot_required || crate::native::reboot_required(n.exit_code),
            restart_started: n.exit_code == Some(1641), restart_finishes: n.restart_finishes,
        }
    }
}

/// Why the queue must not go on after this run, if it must not (the next uninstaller would overlap this one, or a restart began).
// shortcut: the queue continues after a failure, a cancel, a launch error (including a declined UAC prompt) and exit 3010; an uninstaller
// that refuses to run while a restart is pending fails its own item. Upgrade: stop on 3010 if users report that.
pub fn stop_after_run(op: &Operation) -> Option<BatchStop> {
    let Some(n) = &op.native else { return Some(BatchStop::Failed { error: "the uninstaller run was not recorded".into() }) };
    if crate::native::not_launched(n) {
        Some(BatchStop::User {})
    } else if n.timed_out || n.stopped_by_user || crate::native::untracked(n) {
        Some(BatchStop::StillRunning {})
    } else if n.exit_code == Some(1641) {
        Some(BatchStop::Restart {})
    } else {
        None
    }
}

/// Runs the queue, strictly one uninstaller at a time. `begin` and `native` are the operation's two steps (the GUI routes them locally or
/// through the helper; with `b.quiet`, `native` runs the quiet command of the items that have one); `progress` is called before each item and once at the end. `stop` (the "do not wait" button, shared with the wait)
/// and `stop_after` ("stop after this program") end the queue early. A save error returns at once: the record on disk then has no `endedMs`
/// and the next start shows it as interrupted. `run` holds the store's queue lock (`queue.lock`) for the whole queue, so two queues never run in one store
/// at once, in any two processes: busy is `RUNNING`, and the record is then closed (it never started). Every `ops` call takes its own operation lock.
// shortcut: the native lease covers Uniinstaller clients in this Windows session while they are waiting.
// A departed client cannot hold a lease for an orphaned child. Revisit with job tracking if needed.
pub fn run(
    env: &Env,
    b: &mut Batch,
    stop: &AtomicBool,
    stop_after: &AtomicBool,
    mut begin: impl FnMut(&BatchItem) -> Result<Operation>,
    mut native: impl FnMut(&BatchItem, &Operation) -> Result<Operation>,
    mut progress: impl FnMut(&Batch, Option<usize>),
) -> Result<()> {
    ops::guard(env)?;
    // A second caller for this exact id must never close or overwrite the live writer on a busy queue.
    let _record = record_lock(env, &b.id)?;
    let queue = queue_lock(env);
    let saved = load(env, &b.id)?;
    let fresh = |r: &Batch| r.ended_ms.is_none() && r.stopped.is_none() && !r.dismissed && r.continued_by.is_none()
        && r.items.iter().all(|i| i.op_id.is_none() && i.skipped.is_none() && i.run.is_none() && i.status.is_none() && i.identity.is_some());
    if !fresh(&saved) || !fresh(b) || saved.resume_of != b.resume_of || !linked(env, b)
        || saved.created_ms != b.created_ms || saved.quiet != b.quiet
        || saved.managers != b.managers || saved.items.len() != b.items.len()
        || saved.items.iter().zip(&b.items).any(|(s, i)| s.app_id != i.app_id || s.identity != i.identity || s.via_manager != i.via_manager)
    {
        return Err(Error(LIST_CHANGED.into()));
    }
    let (_queue, _native) = match queue.and_then(|q| Ok((q, reserve(env)?))) {
        Ok(guards) => guards,
        Err(e) => {
            b.stopped = Some(BatchStop::Interrupted {});
            b.ended_ms = Some(now_ms());
            save(env, b)?;
            return Err(e);
        }
    };
    for i in 0..b.items.len() {
        if stop.load(SeqCst) || stop_after.load(SeqCst) {
            b.stopped = Some(BatchStop::User {});
            break;
        }
        progress(b, Some(i));
        // `same_run`: a normal queue ignores the detected kind and quiet command (the elevated helper and the unelevated GUI may detect differently);
        // a quiet queue binds the quiet command too.
        let live = ops::describe(env, &b.items[i].app_id);
        let why = match &live {
            Err(_) => Some(GONE),
            Ok(d) if !d.launch.as_ref().is_some_and(|l| approved(&b.items[i], &d.app, l, b.quiet)
                && l.same_run(&saved.items[i].launch, b.quiet, b.items[i].via_manager)) => Some(CHANGED),
            Ok(_) => None,
        };
        if let Some(w) = why {
            b.items[i].skipped = Some(w.into());
            save(env, b)?;
            continue;
        }
        // A quiet item whose program runs is skipped before `begin` (nothing is created); the queue goes on.
        if let (true, Ok(d), Some(_)) = (b.quiet && !b.items[i].via_manager, &live, &b.items[i].launch.quiet) {
            let names = ops::quiet_running(env, &d.app, &b.items[i].launch);
            if !names.is_empty() {
                b.items[i].skipped = Some(ops::running_error(&names).0);
                save(env, b)?;
                continue;
            }
        }
        let op = match begin(&b.items[i]) {
            Ok(op) => op,
            Err(e) if e.0.starts_with(crate::helper::LOST) || e.0 == crate::helper::NEEDED => {
                b.items[i].skipped = Some(e.0.clone());
                b.stopped = Some(BatchStop::Failed { error: e.0 });
                break;
            }
            Err(e) => {
                b.items[i].skipped = Some(e.0);
                save(env, b)?;
                continue;
            }
        };
        b.items[i].op_id = Some(op.id.clone());
        if !approved(&b.items[i], &op.app, &op.launch, b.quiet) {
            b.items[i].skipped = Some(CHANGED.into());
            save(env, b)?;
            continue;
        }
        save(env, b)?;
        // shortcut: "do not wait" pressed while the next program is being prepared leaves its operation begun but never run (Running, no native
        // run) in History; nothing was started. Upgrade: a discard for never-run operations.
        if stop.load(SeqCst) {
            b.items[i].run = Some(BatchRun { wait: BatchWait::NotLaunched, ended_ms: now_ms(), elapsed_ms: 0,
                reboot_required: false, restart_started: false, restart_finishes: 0 });
            b.stopped = Some(BatchStop::User {});
            break;
        }
        // shortcut: hand-offs outside the process tree (a service, a task, an orphan the 150 ms polling missed) are not waited for, so the next
        // uninstaller may overlap them; a Windows Installer 1618 is that item's failure, not retried (a quiet MSI waits for the installer mutex first, docs/quiet.md);
        // the lab scenario batch-quiet runs four programs, one of them an MSI. Upgrade: a settle wait or a retry, plus a lab scenario with two MSI products back to
        // back, if it shows up.
        let op = match native(&b.items[i], &op) {
            Ok(op) => op,
            // the program started between the look above and the run, or the manager may not run here: this item is skipped, not a failure of the queue
            Err(e) if e.0.starts_with(ops::QUIET_RUNNING) || crate::manager::code_of(&e.0).is_some() => {
                b.items[i].skipped = Some(e.0);
                save(env, b)?;
                continue;
            }
            Err(e) => {
                b.stopped = Some(BatchStop::Failed { error: e.0 });
                break;
            }
        };
        if Some(&op.id) != b.items[i].op_id.as_ref() || op.app.id != b.items[i].app_id {
            b.stopped = Some(BatchStop::Failed { error: LIST_CHANGED.into() });
            break;
        }
        b.items[i].run = op.native.as_ref().map(BatchRun::from);
        b.items[i].status = Some(op.status);
        save(env, b)?;
        if let Some(s) = stop_after_run(&op) {
            b.stopped = Some(s);
            break;
        }
    }
    if !matches!(b.stopped, Some(BatchStop::Restart {})) {
        b.ended_ms = Some(now_ms());
    }
    save(env, b)?;
    progress(b, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op_with(run: Option<NativeRun>) -> Operation {
        Operation {
            schema: SCHEMA, volume_policy: false,
            id: "op-1".into(),
            created_ms: 1,
            app: InstalledApp {
                shared_component: false,
                id: "HKCU64:X".into(), key_name: "X".into(), sources: vec![], display_name: "X".into(), display_version: None, publisher: None,
                install_location: None, display_icon: None, uninstall_string: None, quiet_uninstall_string: None, modify_path: None,
                install_date: None, estimated_size_kb: None, windows_installer: false, product_code: None, per_user: true, hidden: None, package: None, manager: None,
            },
            launch: Launch { raw: String::new(), exe: PathBuf::new(), args: String::new(), argv: vec![], msi_product: None, package_full_name: None, launcher: None, ..Default::default() },
            native: run,
            entry_after: None,
            plan: None,
            items: vec![],
            empty_dirs_removed: vec![],
            verify: None,
            status: OpStatus::Running,
            status_detail: None,
            forced: None,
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

    #[test]
    fn stop_after_run_table() {
        let run = |f: &dyn Fn(&mut NativeRun)| {
            let mut n = NativeRun::default();
            f(&mut n);
            stop_after_run(&op_with(Some(n)))
        };
        assert_eq!(run(&|n| n.timed_out = true), Some(BatchStop::StillRunning {}));
        assert_eq!(run(&|n| n.stopped_by_user = true), Some(BatchStop::StillRunning {}));
        assert_eq!(stop_after_run(&op_with(Some(crate::native::cancelled(true)))), Some(BatchStop::User {}));
        assert_eq!(run(&|n| n.exit_code = Some(1641)), Some(BatchStop::Restart {}));
        assert_eq!(run(&|n| n.exit_code = Some(3010)), None);
        assert_eq!(run(&|n| n.exit_code = Some(1)), None);
        assert_eq!(run(&|n| n.launch_error = Some("x".into())), None);
        for error in ["no process handle", "cannot query the process", "cannot open the process", "cannot start the output reader"] {
            assert_eq!(run(&|n| n.launch_error = Some(error.into())), Some(BatchStop::StillRunning {}));
        }
        assert_eq!(run(&|_| {}), None);
        assert!(matches!(stop_after_run(&op_with(None)), Some(BatchStop::Failed { .. })));
    }

    #[test]
    fn batch_id_validation() {
        assert!(valid_id("b-1").is_ok());
        assert!(valid_id("b-1731800000000").is_ok());
        for bad in [r"..\x", "b-", "b-12a", "b-123456789012345678901", "", "op-1", "b--1", "B-1", r"b-1\..\x"] {
            assert_eq!(valid_id(bad), Err(Error("invalid batch id".into())), "{bad}");
        }
    }

    #[test]
    fn confirmed_table() {
        let entry = |id: &str, runnable: bool| BatchEntry {
            app_id: id.into(),
            preview: Default::default(),
            app: None,
            launch: runnable.then(|| Launch { raw: String::new(), exe: PathBuf::new(), args: String::new(), argv: vec![], msi_product: None, package_full_name: None, launcher: None, ..Default::default() }),
            excluded: (!runnable).then(|| "no uninstall command".to_string()),
            via_manager: false,
        };
        let shown = || Some(vec![entry("a", true), entry("x", false), entry("b", true)]);
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let list_changed = Err(Error(LIST_CHANGED.into()));
        assert_eq!(confirmed(None, &ids(&["a", "b"])).map(|_| ()), list_changed);
        assert_eq!(confirmed(shown(), &ids(&["b", "a"])).map(|_| ()), list_changed);
        assert_eq!(confirmed(shown(), &ids(&["a"])).map(|_| ()), list_changed);
        assert_eq!(confirmed(shown(), &ids(&["a", "b", "c"])).map(|_| ()), list_changed);
        assert_eq!(confirmed(shown(), &ids(&["a", "x", "b"])).map(|_| ()), list_changed);
        assert_eq!(confirmed(shown(), &ids(&["a", "b"])).unwrap().len(), 3);
    }
}
