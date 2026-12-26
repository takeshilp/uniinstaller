#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Removing, keeping the data of, restoring and reinstalling a Store or MSIX package (docs/store-apps.md, sections 8 and 9), on the sandbox's
//! package stand-in. Nothing here reaches a real package manager: `Env.packages` is the stand-in's registry key.
mod common;
use common::Fixture;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;
use uni_core::env::Env;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::paths::file_id;
use uni_core::sandbox::{self, STORE_NOTES_FAMILY, STORE_NOTES_FULL};
use uni_core::{msix, ops, registry};
use winreg::enums::*;

const NOTES_TEXT: &[u8] = b"my notes";

/// A removal in flight is remembered per family name for the whole process, and every fixture has the same family: tests that remove one run
/// one at a time. The turn is kept per thread, so a test may build several fixtures.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

thread_local! {
    static TURN: std::cell::RefCell<(u32, Option<std::sync::MutexGuard<'static, ()>>)> = const { std::cell::RefCell::new((0, None)) };
}

struct Turn;

impl Turn {
    fn take() -> Turn {
        TURN.with(|t| {
            let mut t = t.borrow_mut();
            if t.0 == 0 {
                t.1 = Some(SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
            }
            t.0 += 1;
        });
        Turn
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        TURN.with(|t| {
            let mut t = t.borrow_mut();
            t.0 -= 1;
            if t.0 == 0 {
                t.1 = None;
            }
        });
    }
}

/// A fixture with the package stand-ins, and the right to be the only test that removes a package now.
struct Packages {
    f: Fixture,
    _turn: Turn,
}

impl std::ops::Deref for Packages {
    type Target = Fixture;
    fn deref(&self) -> &Fixture {
        &self.f
    }
}

fn with_packages() -> Packages {
    let turn = Turn::take();
    let f = Fixture::new();
    sandbox::seed_packages(&f.env).unwrap();
    Packages { f, _turn: turn }
}

fn id() -> String {
    msix::app_id(STORE_NOTES_FAMILY)
}

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(20), ..Default::default() }
}

fn data(f: &Fixture) -> PathBuf {
    sandbox::package_data(&f.env, STORE_NOTES_FAMILY)
}

fn key(f: &Fixture) -> winreg::RegKey {
    registry::create(&sandbox::package_key(&f.env, STORE_NOTES_FULL), KEY_ALL_ACCESS).unwrap()
}

fn registered(f: &Fixture) -> bool {
    msix::registered(&f.env, STORE_NOTES_FAMILY).unwrap().is_some()
}

fn data_item(op: &Operation) -> &ItemRecord {
    op.items.iter().find(|i| matches!(&i.target, Target::Path { path, .. } if path.file_name().is_some_and(|n| n == STORE_NOTES_FAMILY))).expect("the kept data item")
}

fn removed(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, &id(), false).unwrap();
    ops::run_native(&f.env, &op.id, &opts()).unwrap()
}

/// What a Store reinstall does: the package is registered again and Windows (or the app) makes a fresh data folder.
fn reinstall_like_store(f: &Fixture) {
    sandbox::put_package(&f.env, STORE_NOTES_FULL, "Sandbox Store Notes", "store", &[], &[("AppIds", &["App"])]).unwrap();
}

fn seen(op: &Operation, i: &ItemRecord) -> Vec<SeenItem> {
    let _ = op;
    vec![SeenItem { id: i.candidate_id.clone(), at_ms: i.at_ms }]
}

#[test]
fn begin_refuses() {
    let f = with_packages();
    let err = |app: &str, hidden: bool| ops::begin(&f.env, app, hidden).unwrap_err().0;
    assert!(err(&msix::app_id(&msix::family_of(sandbox::RUNTIME_FULL).unwrap()), true).contains("PKG_FRAMEWORK"));
    assert!(err(&msix::app_id(&msix::family_of(sandbox::SYSTEM_FULL).unwrap()), true).contains("PKG_SYSTEM"));
    assert!(err(&msix::app_id(&msix::family_of(sandbox::SPARSE_FULL).unwrap()), true).contains("PKG_OWNED:Sandbox Notes"));
    // a hidden kind needs the confirmation once nothing blocks it
    std::fs::remove_dir_all(sandbox::notes_dir(&f.env)).unwrap();
    let sparse = msix::app_id(&msix::family_of(sandbox::SPARSE_FULL).unwrap());
    assert!(err(&sparse, false).contains("explicit confirmation"));
    // running, servicing
    key(&f).set_value("Running", &vec!["notes.exe".to_string()]).unwrap();
    assert!(err(&id(), false).contains("PKG_RUNNING:notes.exe"));
    key(&f).delete_value("Running").unwrap();
    registry::set_dword(&key(&f), "Servicing", 1).unwrap();
    assert!(err(&id(), false).contains("PKG_SERVICING"));
    registry::set_dword(&key(&f), "Servicing", 0).unwrap();
    assert!(ops::begin(&f.env, &id(), false).is_ok());
    assert!(ops::begin(&f.env, "msix:..\\x", false).is_err());
}

#[test]
fn remove_keeps_data_and_scans() {
    let f = with_packages();
    let lnk = f.env.folders.start_menu[0].join("Sandbox Store Notes.lnk");
    uni_core::shortcuts::create_args(&lnk, &f.env.folders.windows_dir.join("explorer.exe"), &format!(r"shell:AppsFolder\{STORE_NOTES_FAMILY}!App")).unwrap();
    let before = file_id(&data(&f)).unwrap();
    let op = removed(&f);
    assert!(!registered(&f), "the package is gone");
    assert_eq!(op.entry_after, Some(EntryState::Gone));
    assert!(op.removal_started.is_some());
    let n = op.native.as_ref().unwrap();
    assert!(n.package.as_ref().unwrap().kept_data && n.exit_code == Some(0) && n.launch_error.is_none());
    assert_eq!(op.status, OpStatus::AwaitingReview, "{:?}", op.status_detail);
    let item = data_item(&op);
    assert_eq!(item.status, ItemStatus::Removed);
    assert!(item.size.unwrap() >= NOTES_TEXT.len() as u64);
    let q = item.quarantine.clone().unwrap();
    assert_eq!(file_id(&q).unwrap(), before, "the very folder moved, nothing was copied");
    assert_eq!(std::fs::read(q.join(r"LocalState\notes.txt")).unwrap(), NOTES_TEXT);
    assert!(!data(&f).exists(), "the data folder is not where the app left it");

    let scanned = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let plan = scanned.plan.as_ref().unwrap();
    let pick = |part: &str| plan.candidates.iter().find(|c| c.id.to_lowercase().contains(&part.to_lowercase()));
    assert!(pick("Sandbox Store Notes").is_some(), "the settings folder is offered");
    assert!(pick(r"sandbox store vendor\sandbox store notes").is_some(), "the vendor key is offered");
    let link = pick("Sandbox Store Notes.lnk").expect("the app shortcut");
    assert_eq!((link.tier, link.selected), (Tier::Review, true));
    assert!(plan.candidates.iter().all(|c| !c.id.to_lowercase().contains("windowsapps")), "nothing inside the package's folders");
    assert!(plan.candidates.iter().all(|c| c.selected == c.blocks.is_empty()), "D1: ticked unless blocked");
    assert!(plan.candidates.iter().all(|c| c.group != Group::Package), "the kept folder is in the backup, not offered again");
    // the kept item is still in the record, unchanged
    assert_eq!(data_item(&scanned).restore, None);
}

#[test]
fn removal_failure_rolls_back() {
    let f = with_packages();
    registry::set_dword(&key(&f), "FailWith", 0x8007_3CFA).unwrap();
    let op = removed(&f);
    assert!(registered(&f), "nothing was removed");
    assert_eq!(std::fs::read(data(&f).join(r"LocalState\notes.txt")).unwrap(), NOTES_TEXT, "the data is back");
    assert_eq!(op.native.as_ref().unwrap().exit_code, Some(0x8007_3CFA));
    assert_eq!(op.entry_after, Some(EntryState::Present));
    let item = data_item(&op);
    assert_eq!((item.restore, item.restore_detail.as_deref()), (Some(RestoreStatus::Restored), Some(ops::PKG_DATA_RETURNED)));
    assert_eq!(op.status, OpStatus::Failed, "a data item that came back never makes this `Restored`: {:?}", op.status_detail);
    assert!(!ops::is_unsettled(&op));
}

#[test]
fn version_change_is_refused() {
    let f = with_packages();
    let op = ops::begin(&f.env, &id(), false).unwrap();
    registry::delete_key(&sandbox::package_key(&f.env, STORE_NOTES_FULL)).unwrap();
    sandbox::put_package(&f.env, "Sandbox.StoreNotes_1.5.0.0_x64__sbxtest3d8bbw", "Sandbox Store Notes", "store", &[], &[("AppIds", &["App"])]).unwrap();
    let e = ops::run_native(&f.env, &op.id, &opts()).unwrap_err().0;
    assert!(e.contains(ops::PKG_CHANGED), "{e}");
    assert!(data(&f).join(r"LocalState\notes.txt").is_file(), "nothing moved");
    assert!(ops::load(&f.env, &op.id).unwrap().items.is_empty());
}

#[test]
fn running_is_refused() {
    let f = with_packages();
    let op = ops::begin(&f.env, &id(), false).unwrap();
    key(&f).set_value("Running", &vec!["notes.exe".to_string()]).unwrap();
    let e = ops::run_native(&f.env, &op.id, &opts()).unwrap_err().0;
    assert!(e.contains(ops::PKG_RUNNING), "{e}");
    assert!(registered(&f) && data(&f).join(r"LocalState\notes.txt").is_file());
    assert!(ops::load(&f.env, &op.id).unwrap().items.is_empty(), "no kept item for a removal that did not start");
    // servicing is refused the same way
    key(&f).delete_value("Running").unwrap();
    registry::set_dword(&key(&f), "Servicing", 1).unwrap();
    let e = ops::run_native(&f.env, &op.id, &opts()).unwrap_err().0;
    assert!(e.contains("PKG_SERVICING"), "{e}");
}

#[test]
fn keep_off_lets_windows_delete_and_a_leftover_is_offered() {
    let f = with_packages();
    let op = ops::begin(&f.env, &id(), false).unwrap();
    let done = ops::run_native(&f.env, &op.id, &RunOptions { keep_data: false, ..opts() }).unwrap();
    assert!(done.items.is_empty() && !done.native.as_ref().unwrap().package.as_ref().unwrap().kept_data);
    assert!(!data(&f).exists(), "Windows deleted the data");
    assert_eq!(done.status, OpStatus::AwaitingReview);

    // a package whose data Windows leaves behind: the leftover is offered, never preselected, not blocked
    let g = with_packages();
    registry::set_dword(&key(&g), "KeepsData", 1).unwrap();
    let op = ops::begin(&g.env, &id(), false).unwrap();
    ops::run_native(&g.env, &op.id, &RunOptions { keep_data: false, ..opts() }).unwrap();
    let plan = ops::scan_leftovers(&g.env, &op.id).unwrap().plan.unwrap();
    let c = plan.candidates.iter().find(|c| c.group == Group::Package).expect("the data folder Windows left is offered");
    assert_eq!((c.score, c.tier, c.selected), (75, Tier::Review, true), "{:?}", c.evidence);
    assert!(c.blocks.is_empty());
}

#[test]
fn keep_failure_removes_nothing() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = with_packages();
    let op = ops::begin(&f.env, &id(), false).unwrap();
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(data(&f).join(r"LocalState\notes.txt")).unwrap();
    let e = ops::run_native(&f.env, &op.id, &opts()).unwrap_err().0;
    assert!(e.contains(ops::PKG_KEEP_FAILED), "{e}");
    drop(held);
    assert!(registered(&f), "the package was not removed");
    assert!(data(&f).join(r"LocalState\notes.txt").is_file(), "the data stayed");
    let after = ops::load(&f.env, &op.id).unwrap();
    assert!(after.items.is_empty() && after.native.is_none() && after.removal_started.is_none());
    // and it can be tried again
    assert!(ops::run_native(&f.env, &op.id, &opts()).is_ok());
}

/// A removal as it stands after a crash: the data folder moved into the backup and journalled, nothing else.
fn crashed_after_move(f: &Fixture, op: &mut Operation, mark: Option<u64>) {
    let qdir = f.env.data_dir.join("operations").join(&op.id).join("q");
    std::fs::create_dir_all(&qdir).unwrap();
    let slot = qdir.join(format!("1_{STORE_NOTES_FAMILY}"));
    let target = Target::Path { path: data(f), kind: PathKind::Dir };
    op.items.push(ItemRecord {
        candidate_id: ops::target_key(&target),
        target,
        status: ItemStatus::Removed,
        detail: None,
        quarantine: Some(slot.clone()),
        size: Some(8),
        reg_backup: None,
        restore: None,
        restore_detail: None,
        at_ms: 5,
        restore_ms: None,
        displaced: None,
        volume_backup: None, no_copy: None,
        unblocked_ms: None,
        payload_id: None,
        task_folder: None,
    });
    std::fs::rename(data(f), &slot).unwrap();
    op.removal_started = mark;
    ops::save(&f.env, op).unwrap();
}

#[test]
fn crash_points() {
    // before the move: a journal line without a payload is no kept data
    let f = with_packages();
    let mut op = ops::begin(&f.env, &id(), false).unwrap();
    let target = Target::Path { path: data(&f), kind: PathKind::Dir };
    op.items.push(ItemRecord {
        candidate_id: ops::target_key(&target),
        target,
        status: ItemStatus::InProgress,
        detail: None,
        quarantine: Some(f.env.data_dir.join("operations").join(&op.id).join("q").join("1_x")),
        size: None,
        reg_backup: None,
        restore: None,
        restore_detail: None,
        at_ms: 5,
        restore_ms: None,
        displaced: None,
        volume_backup: None, no_copy: None,
        unblocked_ms: None,
        payload_id: None,
        task_folder: None,
    });
    ops::save(&f.env, &op).unwrap();
    let r = ops::reconcile_package(&f.env, &op.id).unwrap();
    assert!(r.items.is_empty() && data(&f).is_dir(), "the line is dropped, the data never moved");

    // after the move, before the mark: the family is registered, the data goes back, the operation failed
    let f = with_packages();
    let mut op = ops::begin(&f.env, &id(), false).unwrap();
    crashed_after_move(&f, &mut op, None);
    assert!(ops::is_unsettled(&op));
    let r = ops::reconcile_package(&f.env, &op.id).unwrap();
    assert_eq!(std::fs::read(data(&f).join(r"LocalState\notes.txt")).unwrap(), NOTES_TEXT);
    assert_eq!((r.status, r.entry_after), (OpStatus::Failed, Some(EntryState::Present)), "{:?}", r.status_detail);
    assert_eq!(data_item(&r).restore, Some(RestoreStatus::Restored));
    assert!(!ops::is_unsettled(&r));

    // after the mark, the package gone: recorded, the kept data stays in the backup
    let f = with_packages();
    let mut op = ops::begin(&f.env, &id(), false).unwrap();
    crashed_after_move(&f, &mut op, Some(uni_core::now_ms()));
    assert_eq!(ops::overall_status(&op).0, OpStatus::Running, "P2: interrupted, checked at the next start");
    registry::delete_key(&sandbox::package_key(&f.env, STORE_NOTES_FULL)).unwrap();
    let r = ops::reconcile_package(&f.env, &op.id).unwrap();
    assert_eq!((r.entry_after, r.status), (Some(EntryState::Gone), OpStatus::AwaitingReview), "{:?}", r.status_detail);
    assert!(r.native.as_ref().unwrap().package.as_ref().unwrap().interrupted);
    assert_eq!(data_item(&r).status, ItemStatus::Removed);
    assert!(!ops::is_unsettled(&r));

    // after the mark, still registered: unsettled until the floor passed, then rolled back
    let f = with_packages();
    let mut op = ops::begin(&f.env, &id(), false).unwrap();
    crashed_after_move(&f, &mut op, Some(uni_core::now_ms()));
    let r = ops::reconcile_package(&f.env, &op.id).unwrap();
    assert!(ops::is_unsettled(&r) && !data(&f).exists(), "windows may still be removing it: nothing moves");
    assert_eq!(r.status, OpStatus::Running);
    let mut old = ops::load(&f.env, &op.id).unwrap();
    old.removal_started = Some(uni_core::now_ms() - 16 * 60 * 1000);
    ops::save(&f.env, &old).unwrap();
    let r = ops::reconcile_package(&f.env, &op.id).unwrap();
    assert_eq!((r.status, r.entry_after), (OpStatus::Failed, Some(EntryState::Present)), "{:?}", r.status_detail);
    assert!(data(&f).join(r"LocalState\notes.txt").is_file());
    // the start-up sweep does the same for every unsettled operation of the store
    let f = with_packages();
    let mut op = ops::begin(&f.env, &id(), false).unwrap();
    crashed_after_move(&f, &mut op, None);
    let swept = ops::reconcile_all(&f.env).unwrap();
    assert_eq!(swept.len(), 1);
    assert!(data(&f).is_dir());
    assert!(ops::reconcile_all(&f.env).unwrap().is_empty(), "nothing left to do");
}

#[test]
fn stop_waiting_leaves_it_unsettled() {
    let f = with_packages();
    registry::set_dword(&key(&f), "Slow", 1500).unwrap();
    let op = ops::begin(&f.env, &id(), false).unwrap();
    let o = opts();
    let stop = o.stop.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
    });
    let r = ops::run_native(&f.env, &op.id, &o).unwrap();
    t.join().unwrap();
    assert!(r.native.as_ref().unwrap().stopped_by_user);
    assert_eq!(r.status, OpStatus::Running, "{:?}", r.status_detail);
    assert!(ops::is_unsettled(&r));
    assert!(!data(&f).exists(), "the data stays in the backup while Windows may still remove the app");
    assert_eq!(ops::purge(&f.env, &op.id).unwrap_err().0, ops::PKG_UNSETTLED);
    // the retention sweep skips it, however old
    let far = uni_core::now_ms() + ops::RETENTION_MS * 2;
    let kept = ops::retention(&f.env, None, far).unwrap();
    assert!(kept.purged.is_empty(), "{:?}", kept.purged);
    assert!(ops::load(&f.env, &op.id).unwrap().backup_deleted.is_none());
    // reconcile does nothing while the removal is in flight in this process
    let still = ops::reconcile_package(&f.env, &op.id).unwrap();
    assert!(ops::is_unsettled(&still));
    // once Windows finished: the family is gone and the operation settles
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while msix::in_flight(STORE_NOTES_FAMILY) && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    let settled = ops::reconcile_package(&f.env, &op.id).unwrap();
    assert!(!ops::is_unsettled(&settled), "{:?}", settled.status_detail);
    assert_eq!(settled.entry_after, Some(EntryState::Gone));
    assert!(ops::purge(&f.env, &op.id).is_ok(), "a settled operation can be purged");
}

#[test]
fn restore_by_swap() {
    let f = with_packages();
    let op = removed(&f);
    let item = data_item(&op).clone();
    // not installed: by item the whole call is refused, all skips the data item and leaves it open
    let e = ops::restore_items(&f.env, &op.id, &seen(&op, &item)).unwrap_err().0;
    assert_eq!(e, ops::PKG_DATA_WAITS);
    let all = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(data_item(&all).restore, None, "left open until the app is back");
    assert!(item.quarantine.as_ref().unwrap().is_dir() && !data(&f).exists());

    // installed again with a fresh folder: swapped, nothing is deleted
    reinstall_like_store(&f);
    std::fs::create_dir_all(data(&f).join("LocalState")).unwrap();
    std::fs::write(data(&f).join(r"LocalState\fresh.txt"), b"new").unwrap();
    let r = ops::restore_items(&f.env, &op.id, &seen(&op, &item)).unwrap();
    let it = data_item(&r);
    assert_eq!((it.restore, it.restore_detail.as_deref()), (Some(RestoreStatus::Restored), Some(ops::PKG_SWAPPED)), "{:?}", it.restore_detail);
    assert_eq!(std::fs::read(data(&f).join(r"LocalState\notes.txt")).unwrap(), NOTES_TEXT);
    assert!(!data(&f).join(r"LocalState\fresh.txt").exists());
    let aside = it.displaced.clone().expect("the fresh folder is named in the record");
    assert_eq!(std::fs::read(aside.join(r"LocalState\fresh.txt")).unwrap(), b"new");
    // a purge deletes the displaced folder with the rest of the backup
    let p = ops::purge(&f.env, &op.id).unwrap();
    assert!(!aside.exists() && data_item(&p).displaced.is_none());
}

#[test]
fn restore_refuses_while_the_app_runs_and_recovers_a_half_swap() {
    let f = with_packages();
    let op = removed(&f);
    let item = data_item(&op).clone();
    reinstall_like_store(&f);
    key(&f).set_value("Running", &vec!["notes.exe".to_string()]).unwrap();
    let e = ops::restore_items(&f.env, &op.id, &seen(&op, &item)).unwrap_err().0;
    assert!(e.contains(ops::PKG_RUNNING), "{e}");
    key(&f).delete_value("Running").unwrap();
    // a crash between the two moves of a swap: the fresh folder is in the backup, the kept one has not moved back yet
    std::fs::create_dir_all(data(&f)).unwrap();
    std::fs::write(data(&f).join("fresh.txt"), b"new").unwrap();
    let aside = item.quarantine.as_ref().unwrap().parent().unwrap().join("2_fresh");
    let mut half = ops::load(&f.env, &op.id).unwrap();
    let i = half.items.iter().position(|x| x.candidate_id == item.candidate_id).unwrap();
    half.items[i].displaced = Some(aside.clone());
    ops::save(&f.env, &half).unwrap();
    std::fs::rename(data(&f), &aside).unwrap();
    let r = ops::restore_items(&f.env, &op.id, &seen(&op, &item)).unwrap();
    assert_eq!(data_item(&r).restore, Some(RestoreStatus::Restored));
    assert!(data(&f).join(r"LocalState\notes.txt").is_file() && aside.join("fresh.txt").is_file());
}

#[test]
fn reinstall() {
    let f = with_packages();
    // not staged (the stand-in wipes the install folder): nothing to register
    let op = removed(&f);
    let e = ops::reinstall_package(&f.env, &op.id, true).unwrap_err().0;
    assert_eq!(e, ops::NOT_STORED);
    assert!(!registered(&f));

    // staged: registered again, the data back by swap
    let g = with_packages();
    registry::set_dword(&key(&g), "Staged", 1).unwrap();
    let op = removed(&g);
    assert!(!registered(&g) && data_item(&op).restore.is_none());
    let r = ops::reinstall_package(&g.env, &op.id, true).unwrap();
    assert!(registered(&g), "registered again");
    assert_eq!(std::fs::read(data(&g).join(r"LocalState\notes.txt")).unwrap(), NOTES_TEXT);
    assert_eq!(data_item(&r).restore, Some(RestoreStatus::Restored));
    // refused while installed, and for a purged or foreign operation
    assert!(ops::reinstall_package(&g.env, &op.id, true).unwrap_err().0.contains("already installed"));
    assert!(ops::reinstall_package(&g.env, "no-such-op", true).is_err());

    // without data: the app only
    let h = with_packages();
    registry::set_dword(&key(&h), "Staged", 1).unwrap();
    let op = removed(&h);
    let r = ops::reinstall_package(&h.env, &op.id, false).unwrap();
    assert!(registered(&h) && data_item(&r).restore.is_none() && !data(&h).exists());
}

#[test]
fn downgraded_manifest_still_restores() {
    let f = with_packages();
    let op = removed(&f);
    // an older build wrote no package fields: the id alone says this is a package
    let mut old = ops::load(&f.env, &op.id).unwrap();
    old.app.package = None;
    old.launch.package_full_name = None;
    ops::save(&f.env, &old).unwrap();
    reinstall_like_store(&f);
    let item = data_item(&old).clone();
    let r = ops::restore_items(&f.env, &op.id, &seen(&old, &item)).unwrap();
    assert_eq!(data_item(&r).restore, Some(RestoreStatus::Restored), "{:?}", data_item(&r).restore_detail);
    assert!(data(&f).join(r"LocalState\notes.txt").is_file());
}

#[test]
fn nothing_reaches_the_real_package_manager() {
    let f = with_packages();
    let op = ops::begin(&f.env, &id(), false).unwrap();
    let real = Env { sandbox: false, ..f.env.clone() };
    assert!(ops::remove_package(&real, &op.id, true, &opts()).is_err());
    assert!(ops::reconcile_package(&real, &op.id).is_err());
    assert!(ops::reinstall_package(&real, &op.id, false).is_err());
    assert!(ops::reconcile_all(&real).is_err());
    assert!(msix::remove(&real, STORE_NOTES_FULL, &opts()).is_err());
    assert!(msix::register(&real, STORE_NOTES_FULL).is_err());
    assert!(registered(&f) && data(&f).is_dir(), "nothing happened");
}

#[test]
fn native_runs_of_a_package_are_never_recorded_from_outside() {
    let f = with_packages();
    let op = ops::begin(&f.env, &id(), false).unwrap();
    let e = ops::record_native(&f.env, &op.id, NativeRun { exit_code: Some(0), ..Default::default() }).unwrap_err().0;
    assert!(e.contains("only by the process that runs it"), "{e}");
    assert!(registered(&f));
}

#[test]
fn the_lock_is_taken_once() {
    let f = with_packages();
    registry::set_dword(&key(&f), "Slow", 700).unwrap();
    let op = ops::begin(&f.env, &id(), false).unwrap();
    let (env, op_id) = (f.env.clone(), op.id.clone());
    let t = std::thread::spawn(move || ops::run_native(&env, &op_id, &opts()));
    std::thread::sleep(Duration::from_millis(250));
    assert!(ops::is_busy(), "the removal holds the lock while it waits for Windows");
    let done = t.join().unwrap().unwrap();
    assert!(!ops::is_busy());
    assert_eq!(done.entry_after, Some(EntryState::Gone));
    // the public wrapper takes the lock itself and does not deadlock on the same thread
    let g = with_packages();
    let op = ops::begin(&g.env, &id(), false).unwrap();
    assert_eq!(ops::remove_package(&g.env, &op.id, true, &opts()).unwrap().entry_after, Some(EntryState::Gone));
    // a second run of the same operation is refused, not repeated
    assert!(ops::remove_package(&g.env, &op.id, true, &opts()).unwrap_err().0.contains("already"));
}

/// An app that starts between the move and the removal: nothing is removed and the refusal says why. The data cannot go back under a running app
/// (it may have made a folder of its own), so it waits in the backup, unsettled, until reconcile can put it back.
#[test]
fn running_after_the_move_refuses_and_reconcile_puts_the_data_back() {
    let f = with_packages();
    let op = ops::begin(&f.env, &id(), false).unwrap();
    let env = f.env.clone();
    let o = RunOptions {
        after_keep: Some(Box::new(move || {
            let k = registry::create(&sandbox::package_key(&env, STORE_NOTES_FULL), KEY_ALL_ACCESS).unwrap();
            k.set_value("Running", &vec!["notes.exe".to_string()]).unwrap();
        })),
        ..opts()
    };
    let e = ops::run_native(&f.env, &op.id, &o).unwrap_err().0;
    assert!(e.contains(ops::PKG_RUNNING), "{e}");
    assert!(registered(&f), "nothing was removed");
    let mid = ops::load(&f.env, &op.id).unwrap();
    assert!(mid.native.is_none() && mid.removal_started.is_none());
    assert!(ops::is_unsettled(&mid) && !data(&f).exists(), "the data waits in the backup while the app runs");
    assert!(ops::reconcile_package(&f.env, &op.id).unwrap().items.len() == 1 && !data(&f).exists(), "still running: nothing moves");
    key(&f).delete_value("Running").unwrap();
    let r = ops::reconcile_package(&f.env, &op.id).unwrap();
    assert_eq!(std::fs::read(data(&f).join(r"LocalState\notes.txt")).unwrap(), NOTES_TEXT, "the app closed: the data is back");
    assert_eq!((r.status, r.entry_after), (OpStatus::Failed, Some(EntryState::Present)), "{:?}", r.status_detail);
}

#[test]
fn reinstall_options_and_store_page() {
    let f = with_packages();
    let notes = uni_core::inventory::find_app(&f.env, &id()).unwrap();
    assert_eq!(msix::store_uri(notes.package.as_ref().unwrap()).as_deref(), Some("ms-windows-store://pdp/?PFN=Sandbox.StoreNotes_sbxtest3d8bbw"));
    let mut dev = notes.package.clone().unwrap();
    dev.signature = PackageSignature::Developer;
    assert_eq!(msix::store_uri(&dev), None, "only a Store app has a Store page");
    dev.signature = PackageSignature::Store;
    dev.family_name = "../x".into();
    assert_eq!(msix::store_uri(&dev), None, "a family name that is not one never reaches a URI");
    // installed now: registered, and "stored" is the install folder's manifest
    let op = ops::begin(&f.env, &id(), false).unwrap();
    let o = ops::reinstall_options(&f.env, &op).unwrap();
    assert!(o.registered && o.staged && o.store_uri.is_some());
    // removed without Staged: gone and not stored
    let done = removed(&f);
    let o = ops::reinstall_options(&f.env, &done).unwrap();
    assert!(!o.registered && !o.staged);
    // History marks a package operation (its pill) and no other
    assert!(ops::summary(&done).package);
}

#[test]
fn batch_with_packages() {
    let f = with_packages();
    let runtime = msix::app_id("Sandbox.Runtime_sbxtest3d8bbw");
    let system = msix::app_id("Sandbox.SystemApp_sbxtest3d8bbw");
    let entries = uni_core::batch::prepare(&f.env, &[runtime.clone(), id(), system.clone()], false);
    let excluded: Vec<(&str, Option<&str>)> = entries.iter().map(|e| (e.app_id.as_str(), e.excluded.as_deref())).collect();
    assert_eq!(excluded, [(runtime.as_str(), Some("PKG_FRAMEWORK")), (id().as_str(), None), (system.as_str(), Some("PKG_SYSTEM"))]);
    let entry = entries.iter().find(|e| e.app_id == id()).unwrap();
    use uni_core::batch::preview::{Interaction, Method, Quiet, Rights};
    assert_eq!(entry.preview.method, Method::Store);
    assert_eq!(entry.preview.quiet, Quiet::NotApplicable);
    assert_eq!(entry.preview.interaction, Interaction::System);
    assert_eq!(entry.preview.rights, Rights::CurrentUser);
    assert!(entry.launch.as_ref().and_then(|l| l.package_full_name.as_deref()) == Some(STORE_NOTES_FULL), "the confirmation binds the full name");
    let ids = vec![id()];
    let confirmed = uni_core::batch::confirmed(Some(entries.clone()), &ids).unwrap();
    // a running package is skipped with its code, the queue goes on and ends
    key(&f).set_value("Running", &vec!["notes.exe".to_string()]).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mut b = uni_core::batch::create(&f.env, &confirmed, false, false).unwrap();
    let run = |b: &mut Batch| {
        uni_core::batch::run(&f.env, b, &stop, &stop, |it| ops::begin(&f.env, &it.app_id, false), |_, op| ops::run_native(&f.env, &op.id, &opts()), |_, _| {})
    };
    run(&mut b).unwrap();
    assert!(b.items[0].skipped.as_deref().is_some_and(|s| s.starts_with(ops::PKG_RUNNING)), "{:?}", b.items[0]);
    assert!(registered(&f) && b.stopped.is_none() && b.ended_ms.is_some());
    // idle: removed through remove_package with its data kept, ready for the review
    key(&f).delete_value("Running").unwrap();
    let mut b = uni_core::batch::create(&f.env, &confirmed, false, false).unwrap();
    run(&mut b).unwrap();
    assert_eq!(b.items[0].status, Some(OpStatus::AwaitingReview), "{:?}", b.items[0]);
    assert!(!registered(&f) && b.stopped.is_none());
    let op = ops::load(&f.env, b.items[0].op_id.as_deref().unwrap()).unwrap();
    assert!(data_item(&op).quarantine.is_some(), "the batch keeps the data like a single removal");
}

#[test]
fn force_refuses_package_paths() {
    let f = with_packages();
    let (code, detail) = match uni_core::force::check(&f.env, &sandbox::package_dir(&f.env, STORE_NOTES_FULL)).unwrap() {
        ForceCheck::Refused { code, detail, .. } => (code, detail),
        other => panic!("{other:?}"),
    };
    assert_eq!((code, detail.as_str()), (ForceRefusal::Package, "Sandbox Store Notes"));
    // its data folder is the package's too
    match uni_core::force::check(&f.env, &sandbox::package_data(&f.env, STORE_NOTES_FAMILY)).unwrap() {
        ForceCheck::Refused { code, .. } => assert_eq!(code, ForceRefusal::Package),
        other => panic!("{other:?}"),
    }
    // a framework package's folder is a package's folder as well
    match uni_core::force::check(&f.env, &sandbox::package_dir(&f.env, sandbox::RUNTIME_FULL)).unwrap() {
        ForceCheck::Refused { code, .. } => assert_eq!(code, ForceRefusal::Package),
        other => panic!("{other:?}"),
    }
}

#[test]
fn who_names_the_package() {
    let f = with_packages();
    let r = uni_core::who::find(&f.env, &sandbox::package_data(&f.env, STORE_NOTES_FAMILY).join(r"LocalState\notes.txt").to_string_lossy()).unwrap();
    let hits: Vec<_> = r.found.iter().filter(|h| h.source == WhoSource::Package).collect();
    assert_eq!(hits.len(), 1, "{:#?}", r.found);
    assert_eq!((hits[0].name.as_str(), hits[0].place.as_str(), hits[0].text.as_str()), ("Sandbox Store Notes", STORE_NOTES_FAMILY, STORE_NOTES_FULL));
    // a file outside any package gets no package row, and the package list is not read for it
    let other = f.env.folders.program_files[0].join("nothing.txt");
    let r = uni_core::who::find(&f.env, &other.to_string_lossy()).unwrap();
    assert!(r.found.iter().all(|h| h.source != WhoSource::Package));
}
