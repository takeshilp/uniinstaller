//! Store and MSIX package operations (docs/store-apps.md, section 8): the removal with "keep data", its rollback and swap, the unsettled
//! state and reconcile, the data item's restore rules and the reinstall. A child module of `ops`: it uses its store, lock and item journal.
//! Nothing here runs against the real system from an agent; every write goes through `msix`, whose stand-in the sandbox uses.
use super::*;
use crate::msix;

pub const PKG_RUNNING: &str = "PKG_RUNNING";
pub const PKG_CHANGED: &str = "PKG_CHANGED";
pub const PKG_KEEP_FAILED: &str = "PKG_KEEP_FAILED";
pub const PKG_DATA_WAITS: &str = "PKG_DATA_WAITS";
pub const PKG_DATA_RETURNED: &str = "PKG_DATA_RETURNED";
pub const PKG_SWAPPED: &str = "PKG_SWAPPED";
pub const PKG_ROLLBACK_CONFLICT: &str = "PKG_ROLLBACK_CONFLICT";
pub const PKG_UNSETTLED: &str = "PKG_UNSETTLED";
pub const NOT_STORED: &str = "Windows no longer stores this package; install the app the way you did before";

/// A removal this process did not see finish is treated as possibly still running for this long after it started, unless `Status` alone proves
/// it is over (lab rule 26g).
// shortcut: a removal not recorded by this process is treated as in flight for 15 minutes after `removal_started` unless lab rule 26g proves
// that `Servicing` alone tells; upgrade: drop the floor if 26g is true.
const FLOOR_MS: u64 = 15 * 60 * 1000;

fn family_of(op: &Operation) -> Result<String> {
    msix::family_of_id(&op.app.id).map(str::to_string).ok_or_else(|| Error("this is not a package operation".into()))
}

fn running_error(names: &[String]) -> Error {
    Error(format!("{PKG_RUNNING}:{}", names.join(", ")))
}

/// `begin` of a package (`ops::begin` routes `msix:` ids here with `lock()` held): the D3 blocks, the hidden confirmation and the running check.
pub(super) fn begin_package(env: &Env, app_id: &str, hidden_ok: bool) -> Result<Operation> {
    let d = describe(env, app_id)?;
    if let Some(code) = d.launch_error {
        return Err(Error(code));
    }
    if d.app.hidden.is_some() && !hidden_ok {
        return Err(Error("a hidden component is uninstalled only after an explicit confirmation".into()));
    }
    let launch = d.launch.ok_or_else(|| Error("no usable package".into()))?;
    let family = msix::family_of_id(&d.app.id).ok_or_else(|| Error("invalid package id".into()))?.to_string();
    let (running, _) = msix::running(env, &family)?;
    if !running.is_empty() {
        return Err(running_error(&running));
    }
    create(env, d.app, launch, None, None)
}

/// Whether record `idx` is the kept data folder of a package operation.
pub(super) fn is_data_item(op: &Operation, idx: usize) -> bool {
    data_item(op) == Some(idx)
}

/// P1 to P3 of `overall_status` (8.2). Pure.
pub(super) fn package_status(op: &Operation) -> Option<(OpStatus, Option<String>)> {
    if !is_package_op(op) {
        return None;
    }
    let Some(n) = &op.native else {
        return op.removal_started.map(|_| (OpStatus::Running, Some("the removal was interrupted; Uniinstaller checks it at the next start".to_string())));
    };
    n.package.as_ref()?;
    if op.entry_after == Some(EntryState::Present) {
        if n.timed_out || n.stopped_by_user {
            return Some((OpStatus::Running, Some("Windows may still be removing the app".into())));
        }
        let back = data_item(op).is_some_and(|i| op.items[i].restore == Some(RestoreStatus::Restored));
        return Some((OpStatus::Failed, Some(if back { PKG_DATA_RETURNED } else { "the app is still installed" }.to_string())));
    }
    n.package.as_ref().is_some_and(|p| p.pending).then_some((OpStatus::PendingReboot, None))
}

/// The index of the kept data folder's record: a path item named like the family, with a backup.
fn data_item(op: &Operation) -> Option<usize> {
    let fam = msix::family_of_id(&op.app.id)?;
    op.items.iter().position(|i| matches!(&i.target, Target::Path { path, .. } if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(fam))) && i.quarantine.is_some())
}

/// A package operation whose kept data is still in the backup while the removal's outcome is not known (docs/store-apps.md, 8.4): purge and
/// retention refuse it, reconcile works it out. Pure.
pub fn is_unsettled(op: &Operation) -> bool {
    is_package_op(op)
        && op.backup_deleted.is_none()
        && op.entry_after != Some(EntryState::Gone)
        && data_item(op).is_some_and(|i| matches!(op.items[i].status, ItemStatus::Removed | ItemStatus::InProgress) && op.items[i].restore.is_none())
}

/// The family's live state for an operation: present while it is registered, gone when it is not. An unreadable state is an error, never "gone".
pub(super) fn live_entry(env: &Env, op: &Operation) -> Result<EntryState> {
    let family = family_of(op)?;
    Ok(if msix::registered(env, &family)?.is_some() { EntryState::Present } else { EntryState::Gone })
}

fn q_root(env: &Env, op: &Operation) -> PathBuf {
    op_dir(env, &op.id).join("q")
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// The removal
// ----------------------------------------------------------------------------------------------------------------------------------------

/// Removes the package of an operation for the current user, keeping its data in the backup first when `keep_data` (D5, D11). One call, one
/// lock, one process. The GUI calls it locally; the helper runs the same function for a protected operation (`Request::RemovePackage`).
pub fn remove_package(env: &Env, op_id: &str, keep_data: bool, opts: &RunOptions) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let op = load_generic(env, op_id)?;
    remove_locked(env, op, keep_data, opts)
}

/// The refusals that change nothing: the version, servicing and running apps.
fn check_live(env: &Env, family: &str, full: &str) -> Result<()> {
    if msix::registered(env, family)?.as_deref() != Some(full) {
        return Err(Error(PKG_CHANGED.into()));
    }
    if msix::servicing(env, family)? || msix::in_flight(family) {
        return Err(Error(msix::PKG_SERVICING.into()));
    }
    let (running, _) = msix::running(env, family)?;
    if !running.is_empty() {
        return Err(running_error(&running));
    }
    Ok(())
}

/// `ops::run_native` and `remove_package`: the whole removal, the operation lock held by the caller.
pub(super) fn remove_locked(env: &Env, mut op: Operation, keep_data: bool, opts: &RunOptions) -> Result<Operation> {
    guard(env)?;
    not_purged(&op)?;
    // a deprovision of any family in this store never overlaps a removal (docs/provisioned.md, shortcut 13: another tool is not covered)
    let _prov = provision::prov_lock(env)?;
    let family = family_of(&op)?;
    if op.native.is_some() || op.removal_started.is_some() || data_item(&op).is_some() {
        return Err(Error("the removal was already run for this operation".into()));
    }
    let full = op.launch.package_full_name.clone().filter(|f| msix::family_of(f).as_deref() == Some(family.as_str())).ok_or_else(|| Error(PKG_CHANGED.into()))?;
    check_live(env, &family, &full)?;
    let kept = if keep_data { keep_step(env, &mut op, &family)? } else { false };
    if kept && let Some(hook) = &opts.after_keep {
        hook();
    }
    // The running check again, after the move: an app started in between must find its data where it left it.
    let again = msix::running(env, &family).map(|(r, _)| r);
    if kept && !matches!(&again, Ok(r) if r.is_empty()) {
        let err = match again {
            Ok(r) => running_error(&r),
            Err(e) => e,
        };
        return Err(undo_keep(env, op, err));
    }
    op.removal_started = Some(now_ms());
    save(env, &op)?;
    let started = now_ms();
    let outcome = match msix::remove(env, &full, opts) {
        Ok(o) => o,
        Err(e) => {
            op.removal_started = None;
            return Err(if kept { undo_keep(env, op, e) } else { save(env, &op).map(|_| e).unwrap_or_else(|e| e) });
        }
    };
    let live = msix::registered(env, &family);
    let entry = if matches!(live, Ok(None)) { EntryState::Gone } else { EntryState::Present };
    op.native = Some(NativeRun {
        started_ms: started,
        ended_ms: now_ms(),
        exit_code: (!outcome.in_flight).then_some(outcome.hresult),
        timed_out: outcome.timed_out,
        stopped_by_user: outcome.stopped,
        launch_error: outcome.error_text.clone(),
        reboot_required: outcome.pending,
        processes: vec![],
        package: Some(PackageRun { activity_id: outcome.activity_id.clone(), kept_data: kept, pending: outcome.pending, interrupted: false }),
        launcher_gone_ms: None,
        quiet: false,
        tool: None,
        pending_renames: vec![],
        restart_finishes: 0,
        uninstaller_missing: false,
    });
    op.entry_after = Some(entry);
    // Still registered and Windows is done: the data goes back at once. Still running in Windows (we stopped waiting) or unknown: it stays in
    // the backup and the operation is unsettled until reconcile can tell.
    if entry == EntryState::Present && !outcome.in_flight && kept {
        let _ = rollback_data_locked(env, &mut op);
    }
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

/// The data folder into the backup, journal first (D5). Ok(false) when there is nothing to keep. Any refusal moves nothing.
fn keep_step(env: &Env, op: &mut Operation, family: &str) -> Result<bool> {
    let fail = |why: String| Error(format!("{PKG_KEEP_FAILED}: {why}"));
    let Some(dir) = msix::data_folder(env, family) else { return Err(fail("the data folder is outside your profile".into())) };
    // "nothing to keep" only when the folder is certainly not there: an unreadable one is kept data nobody has seen, and the removal would take it
    match paths::look_link(&dir) {
        paths::Look::Absent => return Ok(false),
        paths::Look::Unknown => return Err(fail(format!("cannot look at the data folder {}", dir.display()))),
        _ => {}
    }
    let target = Target::Path { path: dir.clone(), kind: PathKind::Dir };
    let (others, _) = others(env, &op.app)?;
    let anchors = anchors_of(env, &others);
    let (app, launch) = (op.app.clone(), op.launch.clone());
    let pkg_root = crate::scan::package_root(&app);
    let ctx = Ctx { env, app: &app, launch: Some(&launch), install_dir: None, ref_dir: pkg_root.as_deref(), anchors: &anchors, data_volume: data_volume(env), msi: None, theirs: Default::default() };
    // The one block that does not apply here: the family is registered right now, that is the point of keeping the data first.
    let e = evaluate(&ctx, Group::Package, &target);
    let blocks: Vec<Block> = e.blocks.iter().filter(|b| b.code != BlockCode::AppStillInstalled).cloned().collect();
    if !blocks.is_empty() {
        return Err(fail(first_block(&blocks)));
    }
    let Some(id) = path_id(&e.ident) else { return Err(fail("the folder's identity could not be verified".into())) };
    let qdir = q_root(env, op);
    fs::create_dir_all(&qdir)?;
    let slot = quarantine_slot(&qdir, &op.items, op.items.len(), &safe_file_name(family))?;
    op.items.push(ItemRecord {
        candidate_id: target_key(&target),
        target,
        status: ItemStatus::InProgress,
        detail: Some("kept before the removal".into()),
        quarantine: Some(slot.clone()),
        size: Some(e.size),
        reg_backup: None,
        restore: None,
        restore_detail: None,
        at_ms: now_ms(),
        restore_ms: None,
        displaced: None,
        no_copy: None,
        unblocked_ms: None,
        task_folder: None,
    });
    save(env, op)?;
    let last = op.items.len() - 1;
    match paths::move_checked(&dir, id, &slot) {
        Ok(true) => {
            op.items[last].status = ItemStatus::Removed;
            Ok(true)
        }
        other => {
            op.items.pop();
            save(env, op)?;
            Err(fail(match other {
                Ok(_) => CHANGED.into(),
                Err(e) => e.to_string(),
            }))
        }
    }
}

/// A refusal after the data moved: put it back, and when it is back exactly as it was drop the record (nothing happened). The error is returned.
fn undo_keep(env: &Env, mut op: Operation, err: Error) -> Error {
    match rollback_data_locked(env, &mut op) {
        Rollback::Back => {
            if let Some(i) = data_item(&op) {
                op.items.remove(i);
            }
        }
        Rollback::Swapped | Rollback::Conflict | Rollback::Waits | Rollback::Nothing => {}
    }
    (op.status, op.status_detail) = overall_status(&op);
    let _ = save(env, &op);
    err
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Rollback, swap and the data item's restore
// ----------------------------------------------------------------------------------------------------------------------------------------

pub(super) enum Rollback {
    Back,
    Swapped,
    Waits,
    Conflict,
    Nothing,
}

/// Why the kept data cannot go back now, if it cannot: the family must be registered, not servicing, not being removed by this process, and none
/// of its processes may run (D5). `Some(PKG_DATA_WAITS)` when it is not registered.
pub(super) fn data_waits(env: &Env, op: &Operation) -> Option<String> {
    let family = family_of(op).ok()?;
    match msix::registered(env, &family) {
        Ok(Some(_)) => {}
        Ok(None) => return Some(PKG_DATA_WAITS.into()),
        Err(e) => return Some(e.0),
    }
    match msix::servicing(env, &family) {
        Ok(false) if !msix::in_flight(&family) => {}
        Ok(_) => return Some(msix::PKG_SERVICING.into()),
        Err(e) => return Some(e.0),
    }
    match msix::running(env, &family) {
        Ok((r, _)) if r.is_empty() => None,
        Ok((r, _)) => Some(running_error(&r).0),
        Err(e) => Some(e.0),
    }
}

/// Puts the kept data back into its family's data folder, by swap when a folder is there now (D5): the fresh folder is named in the record
/// (`displaced`) and saved first, moved into the backup, then the kept folder moves back. Nothing is overwritten and nothing is deleted. The
/// caller has checked `data_waits`. Returns the outcome and whether a swap happened.
fn restore_data_item(env: &Env, op: &mut Operation, idx: usize) -> (RestoreStatus, Option<String>, bool) {
    let item = op.items[idx].clone();
    let (Target::Path { path, .. }, Some(q)) = (&item.target, &item.quarantine) else { return (RestoreStatus::Failed, Some("not a kept data folder".into()), false) };
    let q_root = q_root(env, op);
    match paths::look_link(q) {
        paths::Look::File | paths::Look::Dir => {}
        paths::Look::Unknown => return (RestoreStatus::Failed, Some(super::CANNOT_LOOK_BACKUP.into()), false),
        paths::Look::Absent => {
            return match paths::look_link(path) {
                paths::Look::File | paths::Look::Dir => (RestoreStatus::Restored, Some("was not moved".into()), false),
                paths::Look::Absent => (RestoreStatus::Missing, Some("no payload and nothing at the original location".into()), false),
                paths::Look::Unknown => (RestoreStatus::Failed, Some(super::CANNOT_LOOK_ORIGINAL.into()), false),
            };
        }
    }
    if !is_inside(q, &q_root) || !q.parent().is_some_and(is_canonical) {
        return (RestoreStatus::Failed, Some("blocked: quarantine path is outside this operation".into()), false);
    }
    if let Some(why) = restore_block(env, path, Group::Package, None, None, false) {
        return (RestoreStatus::Failed, Some(why), false);
    }
    let mut swapped = false;
    let mut slot: Option<PathBuf> = None;
    let fresh = paths::look_link(path);
    if fresh != paths::Look::Absent {
        let conflict = |e: String| (RestoreStatus::Conflict, Some(format!("{PKG_ROLLBACK_CONFLICT}: {e}")), false);
        if fresh == paths::Look::Unknown {
            return conflict(super::CANNOT_LOOK_ORIGINAL.into());
        }
        let id = match paths::file_id(path) {
            Ok(i) => i,
            Err(e) => return conflict(e.to_string()),
        };
        let s = match quarantine_slot(&q_root, &op.items, op.items.len() + 1, &format!("{}-fresh", safe_file_name(&path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()))) {
            Ok(s) => s,
            Err(e) => return conflict(e.to_string()),
        };
        op.items[idx].displaced = Some(s.clone());
        if let Err(e) = save(env, op) {
            op.items[idx].displaced = None;
            return conflict(e.to_string());
        }
        let moved = paths::move_checked(path, id, &s);
        if !matches!(moved, Ok(true)) {
            op.items[idx].displaced = None;
            let _ = save(env, op);
            return conflict(match moved {
                Err(e) => e.to_string(),
                _ => CHANGED.into(),
            });
        }
        swapped = true;
        slot = Some(s);
    }
    let (st, detail) = paths::restore_path(q, path);
    if st != RestoreStatus::Restored
        && let Some(s) = slot
    {
        // The kept folder could not come back: put the fresh one where it was, so the app finds what it had.
        if paths::restore_path(&s, path).0 == RestoreStatus::Restored {
            op.items[idx].displaced = None;
        }
        let _ = save(env, op);
        return (st, Some(format!("{PKG_ROLLBACK_CONFLICT}: {}", detail.unwrap_or_default())), false);
    }
    (st, detail, swapped)
}

/// `restore_locked`'s step for the data item: the detail says when a swap happened.
pub(super) fn restore_data(env: &Env, op: &mut Operation, idx: usize) -> (RestoreStatus, Option<String>) {
    let (st, detail, swapped) = restore_data_item(env, op, idx);
    match (st, swapped) {
        (RestoreStatus::Restored, true) => (st, Some(PKG_SWAPPED.into())),
        _ => (st, detail),
    }
}

/// Puts the kept data back after a removal that did not happen (D5, 8.3). Runs only when `data_waits` is clear; the item then ends `Restored`
/// with `PKG_DATA_RETURNED` or `PKG_SWAPPED`, or `Conflict` with the reason, and nothing is deleted.
pub(super) fn rollback_data_locked(env: &Env, op: &mut Operation) -> Rollback {
    let Some(idx) = data_item(op) else { return Rollback::Nothing };
    if !matches!(op.items[idx].status, ItemStatus::Removed | ItemStatus::InProgress) || op.items[idx].restore == Some(RestoreStatus::Restored) {
        return Rollback::Nothing;
    }
    if data_waits(env, op).is_some() {
        return Rollback::Waits;
    }
    op.items[idx].status = ItemStatus::Removed;
    let now = now_ms();
    op.items[idx].restore_ms = Some(now);
    let (st, detail, swapped) = restore_data_item(env, op, idx);
    op.items[idx].restore = Some(st);
    op.items[idx].restore_detail = Some(match (st, swapped) {
        (RestoreStatus::Restored, true) => PKG_SWAPPED.into(),
        (RestoreStatus::Restored, false) => PKG_DATA_RETURNED.into(),
        _ => detail.clone().unwrap_or_else(|| PKG_ROLLBACK_CONFLICT.into()),
    });
    match (st, swapped) {
        (RestoreStatus::Restored, true) => Rollback::Swapped,
        (RestoreStatus::Restored, false) => Rollback::Back,
        _ => Rollback::Conflict,
    }
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Reconcile
// ----------------------------------------------------------------------------------------------------------------------------------------

/// Works out an unsettled operation from the family's live state (8.4). Gone: records the outcome. Registered: rolls the data back when it is
/// safe (not in flight, not servicing, nothing running, and the floor passed for a removal this process did not record). Otherwise it stays
/// unsettled. Nothing is touched for an operation that is not unsettled.
pub fn reconcile_package(env: &Env, op_id: &str) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let op = load_generic(env, op_id)?;
    reconcile_locked(env, op)
}

pub(super) fn reconcile_locked(env: &Env, mut op: Operation) -> Result<Operation> {
    if !is_package_op(&op) || op.backup_deleted.is_some() {
        return Ok(op);
    }
    // A journal line whose move never happened is no kept data.
    recover_in_progress(env, &mut op);
    if let Some(i) = data_item(&op).filter(|&i| op.items[i].status == ItemStatus::InProgress && op.items[i].quarantine.as_deref().is_some_and(|q| paths::look_link(q) == paths::Look::Absent)) {
        op.items.remove(i);
        save(env, &op)?;
    }
    if !is_unsettled(&op) {
        return Ok(op);
    }
    let family = family_of(&op)?;
    let started = op.removal_started;
    match msix::registered(env, &family)? {
        None => {
            let now = now_ms();
            match op.native.as_mut() {
                Some(n) => {
                    if let Some(p) = n.package.as_mut() {
                        p.interrupted = true;
                    }
                }
                None => {
                    op.native = Some(NativeRun { started_ms: started.unwrap_or(op.created_ms), ended_ms: now, exit_code: Some(0), package: Some(PackageRun { kept_data: true, interrupted: true, ..Default::default() }), ..Default::default() });
                }
            }
            op.entry_after = Some(EntryState::Gone);
        }
        Some(_) => {
            if started.is_some_and(|t| now_ms() < t.saturating_add(FLOOR_MS)) {
                return Ok(op); // maybe still running in Windows: stays unsettled
            }
            let rolled = rollback_data_locked(env, &mut op);
            if matches!(rolled, Rollback::Back | Rollback::Swapped | Rollback::Conflict) {
                if op.native.is_none() {
                    let why = if started.is_some() { "the removal did not finish" } else { "the removal did not start" };
                    op.native = Some(NativeRun { started_ms: started.unwrap_or(op.created_ms), ended_ms: now_ms(), launch_error: Some(why.into()), package: Some(PackageRun { kept_data: true, interrupted: true, ..Default::default() }), ..Default::default() });
                }
                op.entry_after = Some(EntryState::Present);
            }
        }
    }
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

/// The start-up sweep (own store): reconciles every unsettled package operation that is not busy. Returns the operations it changed.
pub fn reconcile_all(env: &Env) -> Result<Vec<OpSummary>> {
    guard(env)?;
    let mut out = Vec::new();
    let Some(rd) = paths::read_dir_opt(&ops_dir(env))? else { return Ok(out) };
    let mut ids: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|id| valid_op_id(id).is_ok()).collect();
    ids.sort();
    for id in ids {
        let Ok(_g) = lock_op(env, &id) else { continue };
        let Ok(op) = load(env, &id) else { continue };
        // the in-progress line of a crashed keep counts as unsettled too (`reconcile_locked` drops it)
        if !is_package_op(&op) || !(is_unsettled(&op) || data_item(&op).is_some_and(|i| op.items[i].status == ItemStatus::InProgress)) {
            continue;
        }
        let before = (op.status, op.native.is_some(), op.entry_after);
        if let Ok(after) = reconcile_locked(env, op)
            && (after.status, after.native.is_some(), after.entry_after) != before
        {
            out.push(summary(&after));
        }
    }
    Ok(out)
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Reinstall
// ----------------------------------------------------------------------------------------------------------------------------------------

/// What the reinstall dialog needs, read only: whether the app is installed now, whether Windows still stores it (level 1 of D10), the source it
/// was installed from (plain text, untrusted) and the Store page for a Store app.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReinstallOptions {
    pub registered: bool,
    pub staged: bool,
    pub installer_uri: Option<String>,
    pub store_uri: Option<String>,
}

pub fn reinstall_options(env: &Env, op: &Operation) -> Result<ReinstallOptions> {
    let family = family_of(op)?;
    let pkg = op.app.package.as_ref();
    Ok(ReinstallOptions {
        registered: msix::registered(env, &family)?.is_some(),
        staged: pkg.and_then(|p| p.installed_path.as_deref()).is_some_and(msix::staged),
        installer_uri: pkg.and_then(|p| p.installer_uri.clone()),
        store_uri: pkg.and_then(msix::store_uri),
    })
}

/// Registers the package again while Windows still stores it (D10, level 1) and, with `with_data`, brings the kept data back by swap. Never
/// called "restore": it installs an app. Refused unless the package is staged and not registered.
pub fn reinstall_package(env: &Env, op_id: &str, with_data: bool) -> Result<Operation> {
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let op = load_generic(env, op_id)?;
    not_purged(&op)?;
    let family = family_of(&op)?;
    let full = op.launch.package_full_name.clone().filter(|f| msix::family_of(f).as_deref() == Some(family.as_str())).ok_or_else(|| Error(PKG_CHANGED.into()))?;
    if msix::registered(env, &family)?.is_some() {
        return Err(Error("the app is already installed".into()));
    }
    let staged = op.app.package.as_ref().and_then(|p| p.installed_path.as_deref()).is_some_and(msix::staged);
    if !staged {
        return Err(Error(NOT_STORED.into()));
    }
    msix::register(env, &full)?;
    match data_item(&op).filter(|&i| with_data && op.items[i].restore != Some(RestoreStatus::Restored)) {
        Some(i) => restore_locked(env, op, vec![i], false),
        None => Ok(op),
    }
}
