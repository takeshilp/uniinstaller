#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Rescan of a finished operation (docs/restore.md "Rescan"): items and backups stay, the plan is replaced, new ids can be applied.
mod common;
use common::Fixture;
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::{ops, registry};
use uni_core::sandbox::*;

const NOTES: &str = "HKCU64:SandboxNotes";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn applied(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let ids: Vec<String> = op.plan.as_ref().unwrap().candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect();
    ops::apply(&f.env, &op.id, &ids).unwrap()
}

#[test]
fn rescan_after_apply_keeps_items_and_restores() {
    let f = Fixture::new();
    let done = applied(&f);
    assert!(!done.items.is_empty());
    let again = ops::scan_leftovers(&f.env, &done.id).unwrap();
    assert_eq!(again.items, done.items, "a rescan touches no item record");
    assert_eq!(again.plan.as_ref().unwrap().candidates.iter().filter(|c| done.items.iter().any(|i| i.candidate_id == c.id)).count(), 0, "what was removed is not offered again");
    let restored = ops::restore(&f.env, &done.id).unwrap();
    assert_eq!(restored.status, OpStatus::Restored, "{:?}", restored.status_detail);
    // a restored operation can be searched again too
    let third = ops::scan_leftovers(&f.env, &done.id).unwrap();
    assert_eq!(third.items.len(), done.items.len());
}

#[test]
fn rescan_offers_what_appeared_later() {
    let f = Fixture::new();
    let done = applied(&f);
    // a startup entry written after the apply (a target that was removed and came back keeps its id and stays final: docs/restore.md shortcut 3)
    let exe = notes_dir(&f.env).join("Sandbox Notes.exe");
    let run = registry::create(&f.env.run_roots[0], winreg::enums::KEY_ALL_ACCESS).unwrap();
    registry::set_string(&run, "SandboxNotesLate", &format!("\"{}\" --late", exe.display()), false).unwrap();
    let again = ops::scan_leftovers(&f.env, &done.id).unwrap();
    let late = again.plan.as_ref().unwrap().candidates.iter().find(|c| c.id.ends_with("sandboxnoteslate")).expect("the new value is offered");
    assert!(late.blocks.is_empty(), "{:?}", late.blocks);
    let after = ops::apply(&f.env, &done.id, std::slice::from_ref(&late.id)).unwrap();
    assert_eq!(after.items.len(), done.items.len() + 1, "the new item is appended");
    assert_eq!(after.items[..done.items.len()], done.items[..], "earlier records are unchanged");
    assert!(registry::read_value(&f.env.run_roots[0], "SandboxNotesLate").is_err());
}

#[test]
fn rescan_refused_while_unsettled() {
    let f = Fixture::new();
    let mut op = applied(&f);
    op.items[0].status = ItemStatus::InProgress;
    ops::save(&f.env, &op).unwrap();
    assert_eq!(ops::scan_leftovers(&f.env, &op.id).unwrap_err().0, ops::RESCAN_UNSETTLED);
    // a restore that started and never finished
    op.items[0].status = ItemStatus::Removed;
    op.items[0].restore_ms = Some(op.items[0].at_ms + 1);
    op.items[0].restore = None;
    assert!(op.items[0].quarantine.is_some() || op.items[0].reg_backup.is_some(), "the first item has a backup");
    ops::save(&f.env, &op).unwrap();
    assert_eq!(ops::scan_leftovers(&f.env, &op.id).unwrap_err().0, ops::RESCAN_UNSETTLED);
}
