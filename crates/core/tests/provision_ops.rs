#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Deprovisioning a package for new users, the undo and the settling of an unknown outcome (docs/provisioned.md), on the sandbox's stand-ins. Nothing here
//! reaches a real package manager.
mod common;
use common::Fixture;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uni_core::model::*;
use uni_core::msix::provisioned;
use uni_core::native::RunOptions;
use uni_core::sandbox::{self, PROV_TOOLS_BUNDLE, PROV_TOOLS_FAMILY, STORE_NOTES_FAMILY, STORE_NOTES_FULL};
use uni_core::{msix, ops, registry};
use winreg::enums::*;

/// A call in flight is remembered per family name for the whole process: the tests of one family run one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

struct Prov {
    f: Fixture,
    _turn: std::sync::MutexGuard<'static, ()>,
}

impl std::ops::Deref for Prov {
    type Target = Fixture;
    fn deref(&self) -> &Fixture {
        &self.f
    }
}

fn seeded() -> Prov {
    let turn = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let f = Fixture::new();
    sandbox::seed_provisioned(&f.env).unwrap();
    Prov { f, _turn: turn }
}

fn notes_id() -> String {
    msix::app_id(STORE_NOTES_FAMILY)
}

fn tools_id() -> String {
    msix::app_id(PROV_TOOLS_FAMILY)
}

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(20), timeout: Duration::from_secs(20), ..Default::default() }
}

fn dep(f: &Fixture, id: &str, full: &str) -> uni_core::Result<Operation> {
    ops::deprovision(&f.env, id, full, false, false, &opts())
}

fn live(f: &Fixture, family: &str) -> (bool, bool) {
    provisioned::live(&f.env, family).unwrap()
}

fn set_dword(key: &RegPath, name: &str, v: u32) {
    registry::set_dword(&registry::create(key, KEY_ALL_ACCESS).unwrap(), name, v).unwrap();
}

fn err(r: uni_core::Result<Operation>) -> String {
    r.expect_err("the call should have been refused").0
}

fn ops_made(f: &Fixture) -> usize {
    ops::history(&f.env).unwrap().len()
}

fn notes_data(f: &Fixture) -> std::path::PathBuf {
    sandbox::package_data(&f.env, STORE_NOTES_FAMILY).join(r"LocalState\notes.txt")
}

#[test]
fn deprovision_keeps_the_user_and_the_undo_restores() {
    let f = seeded();
    let op = dep(&f, &notes_id(), STORE_NOTES_FULL).unwrap();
    assert_eq!((op.status, op.status_detail.clone()), (OpStatus::Completed, None), "{:?}", op.status_detail);
    assert_eq!(op.schema, PROVISION_SCHEMA);
    assert_eq!(op.app.id, format!("provision:{STORE_NOTES_FAMILY}"));
    assert!(op.app.package.is_none() && op.items.is_empty() && op.native.is_none());
    let p = op.provision.as_ref().unwrap();
    assert_eq!((p.full_name.as_str(), p.users_installed, p.nobody, p.unknown), (STORE_NOTES_FULL, Some(2), false, false));
    assert_eq!(live(&f, STORE_NOTES_FAMILY), (false, true), "the entry is gone and Deprovisioned names the family");
    // the user's own installation and data are untouched, and Windows still stores the package
    assert!(msix::registered(&f.env, STORE_NOTES_FAMILY).unwrap().is_some() && notes_data(&f).is_file());
    assert_eq!(p.after.as_ref().unwrap().staged, Some(true));
    let o = ops::provision_options(&f.env, &op).unwrap();
    assert_eq!((o.provisioned, o.in_deprovisioned, o.can_return), (false, true, CanReturn::Yes));
    // the operation is stored, listed, and loads back
    assert_eq!(ops::load(&f.env, &op.id).unwrap().status, OpStatus::Completed);
    assert!(matches!(&ops::history(&f.env).unwrap()[0], HistoryEntry::Ok { op: s } if s.provision && !s.package && s.item_count == 0));
    // the undo
    let back = ops::reprovision(&f.env, &op.id, &opts()).unwrap();
    assert_eq!(back.status, OpStatus::Restored, "{:?}", back.status_detail);
    assert_eq!(live(&f, STORE_NOTES_FAMILY), (true, false));
    assert_eq!(back.provision.unwrap().provisioned_full_name.as_deref(), Some(STORE_NOTES_FULL));
}

#[test]
fn a_changed_version_is_refused_and_creates_nothing() {
    let f = seeded();
    let before = ops_made(&f);
    let e = err(dep(&f, &notes_id(), "Sandbox.StoreNotes_1.3.0.0_x64__sbxtest3d8bbw"));
    assert_eq!(e, "PKG_CHANGED");
    assert!(err(dep(&f, &notes_id(), "not a name")).contains("invalid"));
    assert!(err(dep(&f, "HKCU64:SandboxNotes", STORE_NOTES_FULL)).contains("not a package id"));
    assert_eq!(live(&f, STORE_NOTES_FAMILY), (true, false));
    assert_eq!(ops_made(&f), before);
}

#[test]
fn every_block_has_its_code() {
    let f = seeded();
    let table: [(&str, &str, &str); 7] = [
        (&msix::family_of(sandbox::PROV_INBOX_FULL).unwrap(), sandbox::PROV_INBOX_FULL, "PKG_SYSTEM"),
        (&msix::family_of(sandbox::PROV_WINDOWS_FULL).unwrap(), sandbox::PROV_WINDOWS_FULL, "PKG_SYSTEM"),
        (&msix::family_of(sandbox::PROV_STORE_FULL).unwrap(), sandbox::PROV_STORE_FULL, "PROV_ESSENTIAL"),
        (&msix::family_of(sandbox::PROV_LIB_FULL).unwrap(), sandbox::PROV_LIB_FULL, "PROV_NEEDED:Sandbox.NeedsLib"),
        (&msix::family_of(sandbox::PROV_TWIN_A).unwrap(), sandbox::PROV_TWIN_A, "PROV_AMBIGUOUS"),
        (&msix::family_of(sandbox::PROV_TWIN_B).unwrap(), sandbox::PROV_TWIN_B, "PROV_AMBIGUOUS"),
        (&msix::family_of(sandbox::PROV_WARN_FULL).unwrap(), sandbox::PROV_WARN_FULL, ""),
    ];
    let before = ops_made(&f);
    for (family, full, code) in table {
        if code.is_empty() {
            continue; // the warned one is allowed: tested below
        }
        assert_eq!(err(dep(&f, &msix::app_id(family), full)), code, "{full}");
    }
    // a system signature, a framework and a servicing package: the installed package's own kind blocks
    sandbox::put_package(&f.env, sandbox::SYSTEM_FULL, "Sandbox System App", "system", &[], &[("AppIds", &["App"])]).unwrap();
    sandbox::put_provisioned(&f.env, sandbox::SYSTEM_FULL, "Sandbox System App", &[("Users", "Alice")], &[], &[]).unwrap();
    assert_eq!(err(dep(&f, &msix::app_id(&msix::family_of(sandbox::SYSTEM_FULL).unwrap()), sandbox::SYSTEM_FULL)), "PKG_SYSTEM");
    sandbox::put_provisioned(&f.env, sandbox::RUNTIME_FULL, "Sandbox Runtime", &[("Users", "Alice")], &[], &[]).unwrap();
    assert_eq!(err(dep(&f, &msix::app_id(&msix::family_of(sandbox::RUNTIME_FULL).unwrap()), sandbox::RUNTIME_FULL)), "PKG_FRAMEWORK");
    sandbox::put_provisioned(&f.env, sandbox::SPARSE_FULL, "Sandbox Notes Identity", &[("Users", "Alice")], &[], &[]).unwrap();
    assert_eq!(err(dep(&f, &msix::app_id(&msix::family_of(sandbox::SPARSE_FULL).unwrap()), sandbox::SPARSE_FULL)), "PKG_OWNED:Sandbox Notes");
    let key = sandbox::package_key(&f.env, STORE_NOTES_FULL);
    set_dword(&key, "Servicing", 1);
    assert_eq!(err(dep(&f, &notes_id(), STORE_NOTES_FULL)), "PKG_SERVICING");
    set_dword(&key, "Servicing", 0);
    assert_eq!(ops_made(&f), before, "no refusal created an operation");
    // the warned family is deprovisionable, with its warning in the record
    let op = dep(&f, &msix::app_id("Microsoft.ScreenSketch_8wekyb3d8bbwe"), sandbox::PROV_WARN_FULL).unwrap();
    assert_eq!(op.provision.unwrap().warn.as_deref(), Some("PROV_WARN_SNIP"));
}

#[test]
fn the_loss_gate_needs_the_users_word() {
    let f = seeded();
    // nobody has the bundle: refused without the confirmation, nothing created
    let before = ops_made(&f);
    assert_eq!(err(dep(&f, &tools_id(), PROV_TOOLS_BUNDLE)), "PROV_LOSS_UNCONFIRMED");
    assert_eq!(ops_made(&f), before);
    assert_eq!(live(&f, PROV_TOOLS_FAMILY), (true, false));
    // an answer that could not be read counts as nobody
    set_dword(&sandbox::provisioned_key(&f.env, STORE_NOTES_FULL), "UsersUnknown", 1);
    assert_eq!(err(dep(&f, &notes_id(), STORE_NOTES_FULL)), "PROV_LOSS_UNCONFIRMED");
    let op = ops::deprovision(&f.env, &notes_id(), STORE_NOTES_FULL, false, true, &opts()).unwrap();
    let p = op.provision.unwrap();
    assert!(p.unknown && p.loss_ok && op.status == OpStatus::Completed);
    // with the word, the bundle goes too
    let op = ops::deprovision(&f.env, &tools_id(), PROV_TOOLS_BUNDLE, false, true, &opts()).unwrap();
    assert!(op.provision.unwrap().nobody);
    assert_eq!(live(&f, PROV_TOOLS_FAMILY), (false, true));
}

#[test]
fn a_hidden_kind_needs_its_confirmation() {
    let f = seeded();
    let full = "Sandbox.OptPack_1.0.0.0_x64__sbxtest3d8bbw";
    sandbox::put_package(&f.env, full, "Sandbox Optional Pack", "store", &[], &[("Kinds", &["optional"]), ("AppIds", &["App"])]).unwrap();
    sandbox::put_provisioned(&f.env, full, "Sandbox Optional Pack", &[("Users", "Alice")], &[], &[]).unwrap();
    let id = msix::app_id(&msix::family_of(full).unwrap());
    assert!(err(dep(&f, &id, full)).contains("explicit confirmation"));
    let op = ops::deprovision(&f.env, &id, full, true, false, &opts()).unwrap();
    assert_eq!(op.status, OpStatus::Completed);
    assert!(op.provision.unwrap().hidden_ok);
}

#[test]
fn an_unsupported_windows_refuses_before_the_intent() {
    let f = seeded();
    set_dword(&f.env.provisioned, "Unsupported", 1);
    let before = ops_made(&f);
    assert_eq!(err(dep(&f, &notes_id(), STORE_NOTES_FULL)), "PROV_UNSUPPORTED");
    assert_eq!(ops_made(&f), before);
    assert_eq!(live(&f, STORE_NOTES_FAMILY), (true, false));
}

#[test]
fn a_failure_of_windows_is_failed_with_its_text() {
    let f = seeded();
    set_dword(&sandbox::provisioned_key(&f.env, STORE_NOTES_FULL), "FailWith", 0x8007_3CFA);
    let op = dep(&f, &notes_id(), STORE_NOTES_FULL).unwrap();
    assert_eq!(op.status, OpStatus::Failed);
    assert!(op.status_detail.as_deref().unwrap().contains("stand-in"), "{:?}", op.status_detail);
    let d = op.provision.unwrap().deprovision.unwrap();
    assert_eq!(d.hresult, 0x8007_3CFA);
    assert_eq!(live(&f, STORE_NOTES_FAMILY), (true, false), "nothing changed");
}

#[test]
fn a_timeout_is_running_and_reconcile_settles_it() {
    let f = seeded();
    set_dword(&sandbox::provisioned_key(&f.env, STORE_NOTES_FULL), "Slow", 400);
    let short = RunOptions { timeout: Duration::from_millis(100), ..opts() };
    let op = ops::deprovision(&f.env, &notes_id(), STORE_NOTES_FULL, false, false, &short).unwrap();
    assert_eq!(op.status, OpStatus::Running, "{:?}", op.status_detail);
    assert!(op.provision.as_ref().unwrap().deprovision.as_ref().unwrap().timed_out);
    // the call goes on in Windows: not settled while it runs
    assert!(msix::in_flight(STORE_NOTES_FAMILY));
    let busy = ops::reconcile_provision(&f.env, &op.id).unwrap();
    assert_eq!(busy.status, OpStatus::Running);
    // once it ends the entry is gone: it happened, and nobody saw it end
    while msix::in_flight(STORE_NOTES_FAMILY) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let done = ops::reconcile_provision(&f.env, &op.id).unwrap();
    assert_eq!(done.status, OpStatus::Completed);
    let p = done.provision.unwrap();
    assert!(p.interrupted && !p.deprovision.unwrap().timed_out);
}

/// Rewrites `startedMs` of an operation: the tests' injected clock.
fn age(f: &Fixture, op_id: &str, minutes: u64) {
    let mut op = ops::load(&f.env, op_id).unwrap();
    let p = op.provision.as_mut().unwrap();
    p.started_ms -= minutes * 60_000;
    if let Some(r) = p.reprovision_started_ms.as_mut() {
        *r -= minutes * 60_000;
    }
    ops::save(&f.env, &op).unwrap();
}

#[test]
fn a_crash_after_the_intent_reconciles_after_the_floor_and_a_late_call_reopens_it() {
    let f = seeded();
    // the process dies right after the intent is saved
    let hook = RunOptions { after_intent: Some(Box::new(|| panic!("simulated crash"))), ..opts() };
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ops::deprovision(&f.env, &notes_id(), STORE_NOTES_FULL, false, false, &hook)));
    assert!(res.is_err());
    let id = match &ops::history(&f.env).unwrap()[0] {
        HistoryEntry::Ok { op } => op.id.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(ops::load(&f.env, &id).unwrap().status, OpStatus::Running);
    // before the floor: it may still be running in Windows
    assert_eq!(ops::reconcile_provision(&f.env, &id).unwrap().status, OpStatus::Running);
    // 14 minutes in: still inside the 15-minute floor (equal to the timeout)
    age(&f, &id, 14);
    assert_eq!(ops::reconcile_provision(&f.env, &id).unwrap().status, OpStatus::Running);
    // past the floor, still provisioned, nothing in flight: it did not run
    age(&f, &id, 2);
    let op = ops::reconcile_provision(&f.env, &id).unwrap();
    assert_eq!((op.status, op.status_detail.as_deref()), (OpStatus::Failed, Some("PROV_NOT_RUN")));
    // Windows does it later: not final, it becomes completed with the honest note
    provisioned::deprovision(&f.env, STORE_NOTES_FAMILY, &opts()).unwrap();
    let op = ops::reconcile_provision(&f.env, &id).unwrap();
    assert_eq!((op.status, op.status_detail.as_deref()), (OpStatus::Completed, Some("PROV_LATE")));
    let p = op.provision.unwrap();
    assert!(p.late && p.interrupted);
    // and the undo is back
    assert_eq!(ops::reprovision(&f.env, &id, &opts()).unwrap().status, OpStatus::Restored);
}

#[test]
fn a_crash_where_windows_did_it_settles_as_completed_at_once() {
    let f = seeded();
    let hook = RunOptions {
        after_intent: Some(Box::new({
            let env = f.env.clone();
            move || {
                provisioned::deprovision(&env, STORE_NOTES_FAMILY, &RunOptions { poll: Duration::from_millis(20), ..Default::default() }).unwrap();
                panic!("simulated crash");
            }
        })),
        ..opts()
    };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ops::deprovision(&f.env, &notes_id(), STORE_NOTES_FULL, false, false, &hook)));
    let id = match &ops::history(&f.env).unwrap()[0] {
        HistoryEntry::Ok { op } => op.id.clone(),
        other => panic!("{other:?}"),
    };
    let sweep = ops::reconcile_provision_all(&f.env).unwrap();
    assert_eq!(sweep.len(), 1);
    let op = ops::load(&f.env, &id).unwrap();
    assert_eq!(op.status, OpStatus::Completed);
    assert!(op.provision.unwrap().interrupted);
}

#[test]
fn the_undo_follows_the_family_after_an_update() {
    let f = seeded();
    let op = dep(&f, &notes_id(), STORE_NOTES_FULL).unwrap();
    // a Store update replaced the version: another full name, the same family
    let newer = "Sandbox.StoreNotes_1.5.0.0_x64__sbxtest3d8bbw";
    registry::delete_key(&sandbox::package_key(&f.env, STORE_NOTES_FULL)).unwrap();
    sandbox::put_package(&f.env, newer, "Sandbox Store Notes", "store", &[], &[("AppIds", &["App"])]).unwrap();
    let back = ops::reprovision(&f.env, &op.id, &opts()).unwrap();
    assert_eq!(back.status, OpStatus::Restored, "{:?}", back.status_detail);
    assert_eq!(back.provision.unwrap().provisioned_full_name.as_deref(), Some(newer));
    assert!(registry::exists(&sandbox::provisioned_key(&f.env, newer)));
}

#[test]
fn a_failed_undo_keeps_the_deprovision_with_windows_text() {
    let f = seeded();
    set_dword(&sandbox::provisioned_key(&f.env, PROV_TOOLS_BUNDLE), "ProvisionFails", 1);
    let op = ops::deprovision(&f.env, &tools_id(), PROV_TOOLS_BUNDLE, false, true, &opts()).unwrap();
    assert_eq!(op.status, OpStatus::Completed);
    let back = ops::reprovision(&f.env, &op.id, &opts()).unwrap();
    assert_eq!(back.status, OpStatus::Completed, "the deprovision stays");
    let d = back.status_detail.unwrap();
    assert!(d.starts_with("PROV_REPROVISION_FAILED: ") && d.contains("system volume"), "{d}");
    assert_eq!(live(&f, PROV_TOOLS_FAMILY), (false, true));
}

#[test]
fn an_undo_with_no_package_left_is_not_stored_and_changes_nothing() {
    let f = seeded();
    set_dword(&sandbox::provisioned_key(&f.env, PROV_TOOLS_BUNDLE), "RemovesFiles", 1);
    let op = ops::deprovision(&f.env, &tools_id(), PROV_TOOLS_BUNDLE, false, true, &opts()).unwrap();
    assert_eq!(op.status, OpStatus::Completed);
    assert!(!sandbox::package_dir(&f.env, PROV_TOOLS_BUNDLE).exists(), "Windows removed the files at once");
    let o = ops::provision_options(&f.env, &op).unwrap();
    assert_eq!(o.can_return, CanReturn::Unknown, "without rights nothing says No");
    assert_eq!(err(ops::reprovision(&f.env, &op.id, &opts())), ops::NOT_STORED);
    assert_eq!(ops::load(&f.env, &op.id).unwrap().status, OpStatus::Completed, "the record is unchanged");
    assert_eq!(live(&f, PROV_TOOLS_FAMILY), (false, true), "never Restored while the entry is missing");
    // the helper's read says it is gone for good
    assert_eq!(provisioned::holders(&f.env, PROV_TOOLS_FAMILY).unwrap().staged, Some(false));
}

#[test]
fn an_already_provisioned_family_is_never_provisioned_again() {
    let f = seeded();
    let op = dep(&f, &notes_id(), STORE_NOTES_FULL).unwrap();
    // something else provisioned it meanwhile
    provisioned::provision(&f.env, STORE_NOTES_FAMILY, &opts()).unwrap();
    let calls = Arc::new(AtomicU32::new(0));
    let c = calls.clone();
    let counting = RunOptions { after_intent: Some(Box::new(move || {
        c.fetch_add(1, Ordering::SeqCst);
    })), ..opts() };
    let back = ops::reprovision(&f.env, &op.id, &counting).unwrap();
    assert_eq!((back.status, back.status_detail.as_deref()), (OpStatus::Restored, Some("PROV_ALREADY")));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "Windows was not asked: that would be a clean reprovision");
    assert!(back.provision.unwrap().reprovision.unwrap().already);
    // an operation that was undone is not undone twice
    assert!(err(ops::reprovision(&f.env, &op.id, &opts())).contains("cannot be undone"));
}

/// Holds `provision.lock` of the store the way another process would.
fn hold_prov_lock(f: &Fixture) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::create_dir_all(&f.env.data_dir).unwrap();
    std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(f.env.data_dir.join("provision.lock")).unwrap()
}

#[test]
fn removal_and_deprovision_share_the_lock() {
    let f = seeded();
    let begun = ops::begin(&f.env, &notes_id(), false).unwrap();
    let held = hold_prov_lock(&f);
    let started = std::time::Instant::now();
    let e = err(dep(&f, &notes_id(), STORE_NOTES_FULL));
    assert!(e.contains("changing the list of packages for new users"), "{e}");
    assert!(started.elapsed() >= Duration::from_secs(2), "it waited for the lock before it answered");
    let e = ops::run_native(&f.env, &begun.id, &opts()).unwrap_err().0;
    assert!(e.contains("changing the list of packages for new users"), "{e}");
    assert!(msix::registered(&f.env, STORE_NOTES_FAMILY).unwrap().is_some(), "the removal did not run");
    drop(held);
    assert!(dep(&f, &notes_id(), STORE_NOTES_FULL).is_ok());
}

#[test]
fn generic_flows_refuse_provision_ops() {
    let f = seeded();
    let op = dep(&f, &notes_id(), STORE_NOTES_FULL).unwrap();
    let id = op.id.as_str();
    let refused = |name: &str, r: uni_core::Result<()>| assert_eq!(r.expect_err(name).0, "PROV_OP", "{name}");
    refused("run_native", ops::run_native(&f.env, id, &opts()).map(drop));
    refused("record_native", ops::record_native(&f.env, id, NativeRun::default()).map(drop));
    refused("scan_leftovers", ops::scan_leftovers(&f.env, id).map(drop));
    refused("apply", ops::apply(&f.env, id, &[]).map(drop));
    refused("apply_seen", ops::apply_seen(&f.env, id, 0, &[]).map(drop));
    refused("apply_lifting", ops::apply_lifting(&f.env, id, 0, &[], &[]).map(drop));
    refused("lock_holders", ops::lock_holders(&f.env, id).map(drop));
    refused("close_and_retry", ops::close_and_retry(&f.env, id, &[]).map(drop));
    refused("remind_after_reboot", ops::remind_after_reboot(&f.env, id, true).map(drop));
    refused("note_restore_point", ops::note_restore_point(&f.env, id, &RestorePoint::of(PointOutcome::Skipped, 0)).map(drop));
    refused("restore", ops::restore(&f.env, id).map(drop));
    refused("restore_items", ops::restore_items(&f.env, id, &[]).map(drop));
    refused("purge", ops::purge(&f.env, id).map(drop));
    refused("remove_package", ops::remove_package(&f.env, id, true, &opts()).map(drop));
    refused("reconcile_package", ops::reconcile_package(&f.env, id).map(drop));
    refused("reinstall_package", ops::reinstall_package(&f.env, id, true).map(drop));
    // the record was not touched by any of them
    assert_eq!(ops::load(&f.env, id).unwrap().status, OpStatus::Completed);
    // a launch of the operation has nothing to run
    assert!(ops::run_launch_op(&f.env, &op, &opts()).is_err());
    // every public function of `ops` that takes an operation id is on one of the two lists: a new one fails here until it is decided
    let mut found = Vec::new();
    for src in [include_str!("../src/ops.rs"), include_str!("../src/ops/package.rs"), include_str!("../src/ops/provision.rs"), include_str!("../src/ops/broken.rs"), include_str!("../src/ops/browser.rs"), include_str!("../src/ops/manager_run.rs"), include_str!("../src/ops/quiet_run.rs")] {
        for line in src.lines().filter(|l| l.starts_with("pub fn ") && l.contains("(env: &Env, op_id")) {
            found.push(line["pub fn ".len()..].split('(').next().unwrap().to_string());
        }
    }
    found.sort();
    let refused_above = ["run_native", "record_native", "scan_leftovers", "apply", "apply_seen", "apply_lifting", "lock_holders", "close_and_retry", "remind_after_reboot", "note_restore_point", "restore", "restore_items", "purge", "remove_package", "reconcile_package", "reinstall_package"];
    // read only or provision code: `exists` and `load` tell what an operation is, `export_report` writes a report without registry data
    let allowed = ["exists", "load", "export_report", "reprovision", "reconcile_provision"];
    let mut expected: Vec<String> = refused_above.iter().chain(&allowed).map(|s| s.to_string()).collect();
    expected.sort();
    assert_eq!(found, expected, "a public function of `ops` takes an operation id and is neither refused for provision operations nor allowed on purpose");
}

#[test]
fn the_record_holds_no_sid_or_name() {
    let f = seeded();
    let op = dep(&f, &notes_id(), STORE_NOTES_FULL).unwrap();
    let json = serde_json::to_string(&op).unwrap();
    assert!(!json.contains("Alice") && !json.contains("S-1-5"), "{json}");
    // this user's name may be part of a path (the sandbox lives in the profile's temp folder): look at the record without its paths
    let mut bare = op.clone();
    bare.provision.as_mut().unwrap().manifest = None;
    bare.app.install_location = None;
    if let Some(me) = uni_core::elevation::user_name() {
        assert!(!serde_json::to_string(&bare).unwrap().contains(&me), "the account name of this user is in the record");
    }
    // the facts the dialog reads do carry the names, transiently
    let facts = ops::provision_facts(&f.env, &notes_id(), true).unwrap();
    assert!(facts.users.is_some());
    let report = std::fs::read_to_string(ops::export_report(&f.env, &op.id).unwrap()).unwrap();
    assert!(!report.contains("Alice"));
}

#[test]
fn schema_four_is_readable_and_older_builds_refuse_it() {
    let f = seeded();
    let op = dep(&f, &notes_id(), STORE_NOTES_FULL).unwrap();
    // `ops::load` of a build before this one compares with `MANAGER_SCHEMA` (3): 4 is "written by a newer version" there
    assert!(PROVISION_SCHEMA > MANAGER_SCHEMA && op.schema == PROVISION_SCHEMA);
    assert!(ops::load(&f.env, &op.id).is_ok());
    // every other kind keeps its schema
    let begun = ops::begin(&f.env, "HKCU64:SandboxNotes", false).unwrap();
    assert_eq!(begun.schema, SCHEMA);
    // a newer schema is Broken in History, never hidden
    let mut o = ops::load(&f.env, &op.id).unwrap();
    o.schema = PROVISION_SCHEMA + 1;
    ops::save(&f.env, &o).unwrap();
    assert!(ops::load(&f.env, &op.id).unwrap_err().0.contains("newer version"));
    assert!(ops::history(&f.env).unwrap().iter().any(|h| matches!(h, HistoryEntry::Broken { id, .. } if *id == op.id)));
}

#[test]
fn summary_and_status_follow_the_record() {
    let f = seeded();
    let op = dep(&f, &notes_id(), STORE_NOTES_FULL).unwrap();
    let s = ops::summary(&op);
    assert!(s.provision && !s.package && !s.startup && !s.browser && !s.has_backup && s.backup_bytes == 0);
    assert!(ops::is_provision_op(&op) && !ops::is_package_op(&op));
    // retention and the start-up sweep of package operations never see a backup in it
    let r = ops::retention(&f.env, None, u64::MAX / 2).unwrap();
    assert!(r.purged.is_empty() && r.failed.is_empty());
}
