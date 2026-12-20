//! Batch uninstall: several programs' own uninstallers started one after another from one confirmation (docs/batch.md).
//! Each program stays its own `Operation` (journal, history, restore, review); the batch only runs the queue and keeps a small record
//! (`batches\b-<ms>.json`) to show and continue an interrupted queue. Nothing here scans or applies: the user reviews every program's
//! leftovers afterwards, one program at a time.
// shortcut: a quiet queue (docs/quiet.md) runs only the programs that have a command without windows; the others show their own window, in the user's
// order. Upgrade: a per-vendor table of more silent switches (docs/shortcuts.md).
use crate::env::Env;
use crate::model::*;
use crate::ops;
use crate::{Error, Result, now_ms};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

pub const GONE: &str = "the program is no longer in the list";
pub const CHANGED: &str = "the uninstall command changed after the list was confirmed";
pub const LIST_CHANGED: &str = "the list changed; look at it again";
pub const RUNNING: &str = "a batch is already running";
/// The name of the file one running queue holds for the whole store, across processes (the window and `uni` take it the same way).
const QUEUE_LOCK: &str = "queue.lock";
pub const NOTHING: &str = "none of these programs can be uninstalled";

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

/// Describes the programs for the confirmation screen, in the given order without duplicates. Read-only, like `ops::preview`. A package manager's
/// command runs for a manager-only program (`scoop:`, `choco:`) always, and, with `managers`, for a program with its own uninstaller that Chocolatey
/// owns one-to-one when the manager may run in this process; the others never.
pub fn prepare(env: &Env, ids: &[String], managers: bool) -> Vec<BatchEntry> {
    let mut seen: Vec<&String> = Vec::new();
    let mut out = Vec::new();
    // One read of the registry program list for every registry id of this call (the confirmation screen calls it again on every reorder; the list was read once
    // per id: 18 ms each, 2.4 s for 135 ids). Never kept across calls, and `run` reads each program live again before it starts it. A failed read makes
    // every registry id unreadable, as a failed read does for `describe` (fail closed).
    let mut programs: Option<Result<Vec<InstalledApp>>> = None;
    for id in ids {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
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
            Err(_) => BatchEntry { app_id: id.clone(), app: None, launch: None, excluded: Some(GONE.into()), via_manager: false },
            Ok(d) => {
                let excluded = if ops::is_self(&d.app) { Some(ops::SELF.to_string()) } else if d.launch.is_none() { d.launch_error } else { None };
                let launch = d.launch.filter(|_| excluded.is_none());
                let via_manager = launch.as_ref().and_then(|l| l.manager.as_ref()).is_some_and(|m| m.only || (managers && crate::manager::can_run(env, m, crate::manager::RunCtx::of(env)).is_ok()));
                BatchEntry { app_id: id.clone(), app: Some(d.app), launch, excluded, via_manager }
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
    ops::guard(env)?;
    let items: Vec<BatchItem> = entries
        .iter()
        .filter_map(|e| match (&e.app, &e.launch) {
            (Some(app), Some(launch)) => Some(BatchItem { app_id: e.app_id.clone(), name: app.display_name.clone(), launch: launch.clone(), op_id: None, status: None, skipped: None, via_manager: e.via_manager && launch.manager.is_some() }),
            _ => None,
        })
        .collect();
    if items.is_empty() {
        return Err(Error(NOTHING.into()));
    }
    let mut ms = now_ms();
    while !crate::paths::free(&path(env, &format!("b-{ms}")))? {
        ms += 1;
    }
    let b = Batch { id: format!("b-{ms}"), created_ms: ms, items, stopped: None, ended_ms: None, quiet, managers };
    save(env, &b)?;
    Ok(b)
}

pub fn save(env: &Env, b: &Batch) -> Result<()> {
    valid_id(&b.id)?;
    fs::create_dir_all(dir(env))?;
    let target = path(env, &b.id);
    let tmp = target.with_extension("json.tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(serde_json::to_string_pretty(b)?.as_bytes())?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, target)?;
    Ok(())
}

pub fn load(env: &Env, id: &str) -> Result<Batch> {
    valid_id(id)?;
    let b: Batch = serde_json::from_str(&fs::read_to_string(path(env, id))?)?;
    if b.id != id {
        return Err(Error("batch id does not match its file name".into()));
    }
    Ok(b)
}

/// Records that never ended (a crash, a closed window, a restart started by an uninstaller), newest first. Bad files are skipped.
// shortcut: any record without `endedMs` at start counts as interrupted, so a batch running in a second Uniinstaller window looks interrupted
// to the first; one window is assumed, as for `OP_LOCK`.
pub fn interrupted(env: &Env) -> Result<Vec<Batch>> {
    ops::store_guard(env)?;
    // A queue that another process (a window, `uni`) is running right now is not interrupted: while its lock is held there is nothing to continue.
    let lock = dir(env).join(QUEUE_LOCK);
    if crate::paths::look(&lock) == crate::paths::Look::File && ops::hold_lock_file_for(&lock, RUNNING, std::time::Duration::ZERO).is_err() {
        return Ok(vec![]);
    }
    let Some(rd) = crate::paths::read_dir_opt(&dir(env))? else { return Ok(vec![]) };
    let mut all: Vec<Batch> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let stem = p.file_stem()?.to_str()?.to_string();
            (p.extension()? == "json" && valid_id(&stem).is_ok()).then_some(stem)
        })
        .filter_map(|id| load(env, &id).ok())
        .filter(|b| b.ended_ms.is_none())
        .collect();
    all.sort_by_key(|b| std::cmp::Reverse(b.created_ms));
    Ok(all)
}

/// Closes an interrupted record (the user looked at it or dismissed it); an ended one is returned unchanged.
pub fn close(env: &Env, id: &str) -> Result<Batch> {
    ops::store_guard(env)?;
    let mut b = load(env, id)?;
    if b.ended_ms.is_none() {
        b.stopped.get_or_insert(BatchStop::Interrupted {});
        b.ended_ms = Some(now_ms());
        save(env, &b)?;
    }
    Ok(b)
}

/// Why the queue must not go on after this run, if it must not (the next uninstaller would overlap this one, or a restart began).
// shortcut: the queue continues after a failure, a cancel, a launch error (including a declined UAC prompt) and exit 3010; an uninstaller
// that refuses to run while a restart is pending fails its own item. Upgrade: stop on 3010 if users report that.
pub fn stop_after_run(op: &Operation) -> Option<BatchStop> {
    let Some(n) = &op.native else { return Some(BatchStop::Failed { error: "the uninstaller run was not recorded".into() }) };
    if n.timed_out || n.stopped_by_user {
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
// shortcut: the queue lock is per store and the single-program GUI uninstall takes no lock, so two uninstallers can still run at once (two stores, or a window's
// single uninstall next to a `uni` queue); upgrade: a per-user named mutex around the native run if users hit 1618 or conflicts.
pub fn run(
    env: &Env,
    b: &mut Batch,
    stop: &AtomicBool,
    stop_after: &AtomicBool,
    mut begin: impl FnMut(&BatchItem) -> Result<Operation>,
    mut native: impl FnMut(&BatchItem, &Operation) -> Result<Operation>,
    mut progress: impl FnMut(&Batch, Option<usize>),
) -> Result<()> {
    fs::create_dir_all(dir(env))?;
    let _queue = match ops::hold_lock_file_for(&dir(env).join(QUEUE_LOCK), RUNNING, std::time::Duration::ZERO) {
        Ok(f) => f,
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
            Ok(d) if !d.launch.as_ref().is_some_and(|l| l.same_run(&b.items[i].launch, b.quiet, b.items[i].via_manager)) => Some(CHANGED),
            Ok(_) => None,
        };
        if let Some(w) = why {
            b.items[i].skipped = Some(w.into());
            save(env, b)?;
            continue;
        }
        // A quiet item whose program runs is skipped before `begin` (nothing is created); the queue goes on.
        if let (true, Ok(d), Some(_)) = (b.quiet, &live, &b.items[i].launch.quiet) {
            let names = ops::quiet_running(env, &d.app, &b.items[i].launch);
            if !names.is_empty() {
                b.items[i].skipped = Some(ops::running_error(&names).0);
                save(env, b)?;
                continue;
            }
        }
        let op = match begin(&b.items[i]) {
            Ok(op) => op,
            Err(e) => {
                b.items[i].skipped = Some(e.0);
                save(env, b)?;
                continue;
            }
        };
        b.items[i].op_id = Some(op.id.clone());
        if !op.launch.same_run(&b.items[i].launch, b.quiet, b.items[i].via_manager) {
            b.items[i].skipped = Some(CHANGED.into());
            save(env, b)?;
            continue;
        }
        save(env, b)?;
        // shortcut: "do not wait" pressed while the next program is being prepared leaves its operation begun but never run (Running, no native
        // run) in History; nothing was started. Upgrade: a discard for never-run operations.
        if stop.load(SeqCst) {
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
        assert_eq!(run(&|n| n.exit_code = Some(1641)), Some(BatchStop::Restart {}));
        assert_eq!(run(&|n| n.exit_code = Some(3010)), None);
        assert_eq!(run(&|n| n.exit_code = Some(1)), None);
        assert_eq!(run(&|n| n.launch_error = Some("x".into())), None);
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
