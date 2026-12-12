#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Deleting an operation's backup (docs/backups.md): `ops::purge`.
mod common;
use common::Fixture;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::ops;
use uni_core::paths;
use uni_core::sandbox::*;

const NOTES: &str = "HKCU64:SandboxNotes";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn selectable(op: &Operation) -> Vec<String> {
    op.plan.as_ref().unwrap().candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect()
}

/// begin + native uninstaller + leftover scan + apply of everything selectable.
fn applied(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let done = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Removed), "{:#?}", done.items);
    done
}

fn op_dir(f: &Fixture, op: &Operation) -> PathBuf {
    f.env.data_dir.join("operations").join(&op.id)
}

fn q_dir(f: &Fixture, op: &Operation) -> PathBuf {
    op_dir(f, op).join("q")
}

fn manifest_text(f: &Fixture, op: &Operation) -> String {
    fs::read_to_string(op_dir(f, op).join("manifest.json")).unwrap()
}

fn quarantine_of(op: &Operation, suffix: &str) -> PathBuf {
    op.items.iter().find(|i| i.candidate_id.ends_with(suffix)).unwrap_or_else(|| panic!("no item ending with {suffix}")).quarantine.clone().unwrap()
}

fn row(f: &Fixture, op: &Operation) -> OpSummary {
    ops::history(&f.env).unwrap().into_iter().find_map(|h| if let HistoryEntry::Ok { op: s } = h { (s.id == op.id).then_some(s) } else { None }).unwrap()
}

fn err(r: uni_core::Result<Operation>) -> String {
    r.unwrap_err().0
}

fn assert_closed(f: &Fixture, op: &Operation) {
    assert_eq!(err(ops::restore(&f.env, &op.id)), ops::PURGED);
    assert_eq!(err(ops::apply(&f.env, &op.id, &[])), ops::PURGED);
    assert_eq!(err(ops::scan_leftovers(&f.env, &op.id)), ops::PURGED);
    assert_eq!(err(ops::remind_after_reboot(&f.env, &op.id, true)), ops::PURGED);
    assert_eq!(err(ops::remind_after_reboot(&f.env, &op.id, false)), ops::PURGED);
}

fn assert_cleared(o: &Operation) {
    assert!(o.backup_deleted.is_some());
    assert!(!ops::has_backup(o));
    assert!(o.items.iter().all(|i| i.quarantine.is_none() && i.reg_backup.is_none()));
    assert!(o.empty_dirs_removed.is_empty());
}

#[test]
fn purge_deletes_the_backup_and_keeps_the_record() {
    let f = Fixture::new();
    let begun = ops::begin(&f.env, NOTES, false).unwrap();
    assert!(!manifest_text(&f, &begun).contains("backupDeleted"), "normal manifests stay byte-identical");
    let op = ops::run_native(&f.env, &begun.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let done = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    let planned = |id: &str| op.plan.as_ref().unwrap().candidates.iter().find(|c| c.id == id).unwrap().size;
    let mut expected = 0;
    for i in done.items.iter().filter(|i| matches!(i.target, Target::Path { .. })) {
        assert_eq!(i.size, Some(planned(&i.candidate_id)), "{}", i.candidate_id);
        expected += planned(&i.candidate_id);
    }
    assert!(expected > 0);
    let rescanned = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert_eq!(ops::backup_bytes(&rescanned), expected, "the size survives a rescan that replaced the plan");
    let r = row(&f, &op);
    assert!((r.has_backup, r.backup_bytes, r.backup_deleted) == (true, expected, None), "{r:?}");
    let status = rescanned.status;
    let items = rescanned.items.len();
    assert!(q_dir(&f, &op).is_dir());

    let purged = ops::purge(&f.env, &op.id).unwrap();
    assert_cleared(&purged);
    assert_eq!(purged.status, status, "the status is not recomputed from the cleared backup");
    assert!(!q_dir(&f, &op).exists());
    let text = manifest_text(&f, &op);
    assert!(text.contains("backupDeleted") && !text.contains("\"node\"") && !text.contains("\"val\""), "the record stays, the registry data is gone");
    assert!(!notes_dir(&f.env).join("config.ini").exists(), "removed files are not back");
    let r = row(&f, &op);
    assert!(!r.has_backup && r.backup_bytes == 0 && r.backup_deleted.is_some() && r.item_count == items, "{r:?}");
    assert_closed(&f, &op);
    assert_eq!(err(ops::purge(&f.env, &op.id)), ops::PURGE_NOTHING);
}

#[test]
fn purge_never_deletes_outside_the_operation() {
    let f = Fixture::new();
    let op = applied(&f);
    let out = f.second_dir();
    // (a) a tampered manifest: quarantine paths pointing outside
    fs::write(out.join("evil.txt"), "evil").unwrap();
    fs::create_dir_all(out.join("evildir")).unwrap();
    fs::write(out.join("evildir").join("x.txt"), "x").unwrap();
    let mut o = ops::load(&f.env, &op.id).unwrap();
    let paths_idx: Vec<usize> = o.items.iter().enumerate().filter(|(_, i)| i.quarantine.is_some()).map(|(n, _)| n).collect();
    o.items[paths_idx[0]].quarantine = Some(out.join("evil.txt"));
    o.items[paths_idx[1]].quarantine = Some(out.join("evildir"));
    ops::save(&f.env, &o).unwrap();
    let q = q_dir(&f, &op);
    // (b) a junction directly in q
    fs::create_dir_all(out.join("linked")).unwrap();
    fs::write(out.join("linked").join("keep.txt"), "keep").unwrap();
    paths::make_junction(&q.join("zz_link"), &out.join("linked")).unwrap();
    // (c) a junction two levels down inside a payload folder
    let payload = quarantine_of(&op, "resources");
    assert!(payload.is_dir());
    fs::create_dir_all(payload.join("sub").join("sub2")).unwrap();
    fs::create_dir_all(out.join("deep")).unwrap();
    fs::write(out.join("deep").join("keep.txt"), "deep").unwrap();
    paths::make_junction(&payload.join("sub").join("sub2").join("link"), &out.join("deep")).unwrap();
    // (d) hard links to an outside read-only file, one in q and one inside the payload folder
    let ro = out.join("ro.txt");
    fs::write(&ro, "readonly").unwrap();
    let mut perm = fs::metadata(&ro).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&ro, perm).unwrap();
    let attrs = |p: &Path| std::os::windows::fs::MetadataExt::file_attributes(&fs::metadata(p).unwrap());
    let before = attrs(&ro);
    fs::hard_link(&ro, q.join("zz_hard.txt")).unwrap();
    fs::hard_link(&ro, payload.join("hard.txt")).unwrap();
    // (e) a file symbolic link, when this account may create one
    let sym = std::os::windows::fs::symlink_file(out.join("linked").join("keep.txt"), q.join("zz_sym.txt")).is_ok();

    ops::purge(&f.env, &op.id).unwrap();
    assert!(!q.exists());
    assert_eq!(fs::read_to_string(out.join("evil.txt")).unwrap(), "evil");
    assert_eq!(fs::read_to_string(out.join("evildir").join("x.txt")).unwrap(), "x");
    assert_eq!(fs::read_to_string(out.join("linked").join("keep.txt")).unwrap(), "keep");
    assert_eq!(fs::read_to_string(out.join("deep").join("keep.txt")).unwrap(), "deep");
    assert_eq!(fs::read_to_string(&ro).unwrap(), "readonly");
    assert_eq!(attrs(&ro), before, "the attributes of the outside file are unchanged");
    println!("file symbolic link tested: {sym}");
}

#[test]
fn purge_refuses_an_aliased_backup_folder() {
    // (a) q itself is a junction
    let f = Fixture::new();
    let op = applied(&f);
    let q = q_dir(&f, &op);
    let away = f.second_dir().join("qaway");
    fs::rename(&q, &away).unwrap();
    paths::make_junction(&q, &away).unwrap();
    let count = fs::read_dir(&away).unwrap().count();
    assert_eq!(err(ops::purge(&f.env, &op.id)), ops::BACKUP_ALIASED);
    assert_eq!(fs::read_dir(&away).unwrap().count(), count);
    assert!(ops::load(&f.env, &op.id).unwrap().backup_deleted.is_none());
    // (b) the operation folder is a junction
    let g = Fixture::new();
    let op = applied(&g);
    let dir = op_dir(&g, &op);
    let away = g.second_dir().join("opaway");
    fs::rename(&dir, &away).unwrap();
    paths::make_junction(&dir, &away).unwrap();
    let count = fs::read_dir(away.join("q")).unwrap().count();
    assert_eq!(err(ops::purge(&g.env, &op.id)), ops::BACKUP_ALIASED);
    assert_eq!(fs::read_dir(away.join("q")).unwrap().count(), count);
    assert!(ops::load(&g.env, &op.id).unwrap().backup_deleted.is_none());
}

#[test]
fn purge_interrupted_by_a_held_file_then_finished() {
    let f = Fixture::new();
    let op = applied(&f);
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(quarantine_of(&op, "config.ini")).unwrap();
    let e = err(ops::purge(&f.env, &op.id));
    assert!(e.starts_with(ops::PURGE_FAILED), "{e}");
    let mid = ops::load(&f.env, &op.id).unwrap();
    let mark = mid.backup_deleted.expect("the mark is saved before anything is deleted");
    assert!(ops::has_backup(&mid));
    let r = row(&f, &op);
    assert!(r.has_backup && r.backup_deleted.is_some());
    assert_closed(&f, &op);
    drop(held);
    let done = ops::purge(&f.env, &op.id).unwrap();
    assert_cleared(&done);
    assert_eq!(done.backup_deleted, Some(mark), "finishing does not mark again");
    assert!(!q_dir(&f, &op).exists());
}

#[test]
fn crash_after_the_journal_then_finished() {
    let f = Fixture::new();
    let op = applied(&f);
    let mut o = ops::load(&f.env, &op.id).unwrap();
    o.backup_deleted = Some(1);
    ops::save(&f.env, &o).unwrap();
    assert_eq!(err(ops::restore(&f.env, &op.id)), ops::PURGED);
    let done = ops::purge(&f.env, &op.id).unwrap();
    assert_cleared(&done);
    assert_eq!(done.backup_deleted, Some(1));
    assert!(!q_dir(&f, &op).exists());
}

#[test]
fn backup_folder_deleted_by_hand_then_finished() {
    let f = Fixture::new();
    let op = applied(&f);
    let mut o = ops::load(&f.env, &op.id).unwrap();
    o.backup_deleted = Some(1);
    ops::save(&f.env, &o).unwrap();
    fs::remove_dir_all(q_dir(&f, &op)).unwrap();
    assert!(ops::has_backup(&ops::load(&f.env, &op.id).unwrap()), "the fields are still set");
    let done = ops::purge(&f.env, &op.id).unwrap();
    assert_cleared(&done);
}

#[test]
fn purge_closes_an_interrupted_item_first() {
    let f = Fixture::new();
    let op = applied(&f);
    let mut o = ops::load(&f.env, &op.id).unwrap();
    let n = o.items.iter().position(|i| i.candidate_id.ends_with("config.ini")).unwrap();
    o.items[n].status = ItemStatus::InProgress;
    ops::save(&f.env, &o).unwrap();
    let done = ops::purge(&f.env, &op.id).unwrap();
    assert_eq!(done.items[n].status, ItemStatus::Removed);
    assert_eq!(done.items[n].detail.as_deref(), Some("recovered after an interruption"));
    assert!(!q_dir(&f, &op).exists());
}

#[test]
fn purge_clears_the_restart_reminder() {
    let f = Fixture::new();
    let op = applied(&f);
    let mut o = ops::load(&f.env, &op.id).unwrap();
    o.continue_after_reboot = Some(1);
    ops::save(&f.env, &o).unwrap();
    let done = ops::purge(&f.env, &op.id).unwrap();
    assert!(done.continue_after_reboot.is_none());
    assert!(ops::reboot_continuations(&f.env).unwrap().is_empty());
}

// ---- start-up retention (ops::retention) ----

const DAY: u64 = 24 * 60 * 60 * 1000;

fn set_written(f: &Fixture, id: &str, ms: u64) {
    let p = f.env.data_dir.join("operations").join(id).join("manifest.json");
    let file = fs::OpenOptions::new().write(true).open(p).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(ms)).unwrap();
}

/// A copy of `base` under a new id with its own `q` (a copy of the base one), saved with `mutate` applied; its manifest time is `written`.
fn clone_op(f: &Fixture, base: &Operation, n: u32, written: u64, mutate: impl FnOnce(&mut Operation)) -> Operation {
    let mut o = base.clone();
    o.id = format!("op-{n}");
    let q = op_dir(f, &o).join("q");
    let old_q = q_dir(f, base);
    for i in o.items.iter_mut() {
        if let Some(p) = &i.quarantine {
            i.quarantine = Some(q.join(p.strip_prefix(&old_q).unwrap()));
        }
    }
    copy_tree(&old_q, &q);
    mutate(&mut o);
    ops::save(&f.env, &o).unwrap();
    set_written(f, &o.id, written);
    o
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.path().is_dir() { copy_tree(&e.path(), &t) } else { fs::copy(e.path(), t).unwrap(); }
    }
}

fn ids(v: &[OpSummary]) -> Vec<String> {
    let mut x: Vec<String> = v.iter().map(|s| s.id.clone()).collect();
    x.sort();
    x
}

#[test]
fn retention_deletes_only_due_backups() {
    let f = Fixture::new();
    let base = applied(&f);
    let t0 = uni_core::now_ms();
    let now = t0 + ops::RETENTION_MS + 1;
    let base_bytes = ops::backup_bytes(&base);
    assert!(base_bytes > 0);
    // op-1 (the base) is due; the others are made from it
    set_written(&f, &base.id, t0);
    let due2 = clone_op(&f, &base, 2, t0, |o| {
        // a Locked item next to the quarantined ones: never moved into q, still due
        let mut l = o.items[0].clone();
        l.status = ItemStatus::Locked;
        l.quarantine = None;
        o.items.push(l);
    });
    let recent = clone_op(&f, &base, 3, now - DAY, |_| {});
    let reminder = clone_op(&f, &base, 4, t0, |o| o.continue_after_reboot = Some(t0));
    let in_flight = clone_op(&f, &base, 5, t0, |o| o.items[0].status = ItemStatus::InProgress);
    let restored = clone_op(&f, &base, 6, t0, |o| {
        for i in o.items.iter_mut() {
            i.restore = Some(RestoreStatus::Restored);
        }
    });
    let recent_item = clone_op(&f, &base, 7, t0, |o| o.items[0].at_ms = now - DAY);
    // a broken operation next to the due ones: skipped, its q untouched
    let broken = f.env.data_dir.join("operations").join("op-9");
    fs::create_dir_all(broken.join("q")).unwrap();
    fs::write(broken.join("q").join("keep.txt"), "keep").unwrap();
    fs::write(broken.join("manifest.json"), "{ not json").unwrap();
    // a junction in a due q to an outside folder: the outside file survives
    let out = f.second_dir().join("outside");
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("sentinel.txt"), "keep").unwrap();
    paths::make_junction(&q_dir(&f, &due2).join("zz_link"), &out).unwrap();

    let untouched = [&recent, &reminder, &in_flight, &restored, &recent_item];
    let before: Vec<String> = untouched.iter().map(|o| manifest_text(&f, o)).collect();
    let broken_before = fs::read_to_string(broken.join("manifest.json")).unwrap();

    let r = ops::retention(&f.env, None, now).unwrap();
    assert_eq!(ids(&r.purged), vec![base.id.clone(), due2.id.clone()]);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    assert!(r.purged.iter().all(|s| s.backup_bytes > 0 && s.has_backup && s.backup_deleted.is_none()), "rows are taken before the purge: {:?}", r.purged);
    assert_eq!(r.purged.iter().find(|s| s.id == base.id).unwrap().backup_bytes, base_bytes);
    for o in [&base, &due2] {
        let d = ops::load(&f.env, &o.id).unwrap();
        assert_cleared(&d);
        assert!(!q_dir(&f, o).exists());
        assert_eq!(row(&f, o).item_count, d.items.len(), "the record and its History row survive");
    }
    assert_eq!(fs::read_to_string(out.join("sentinel.txt")).unwrap(), "keep");
    for (o, text) in untouched.iter().zip(&before) {
        assert_eq!(&manifest_text(&f, o), text, "{} is byte-identical", o.id);
        assert!(q_dir(&f, o).is_dir(), "{} keeps its q", o.id);
    }
    assert_eq!(fs::read_to_string(broken.join("manifest.json")).unwrap(), broken_before);
    assert_eq!(fs::read_to_string(broken.join("q").join("keep.txt")).unwrap(), "keep");
}

#[test]
fn retention_is_idempotent_and_finishes_a_kill() {
    let f = Fixture::new();
    let base = applied(&f);
    let t0 = uni_core::now_ms();
    let now = t0 + ops::RETENTION_MS + 1;
    set_written(&f, &base.id, t0);
    let killed = clone_op(&f, &base, 2, now, |o| o.backup_deleted = Some(1)); // marked, still listing, age 0
    assert_eq!(ids(&ops::retention(&f.env, None, now).unwrap().purged), vec![base.id.clone(), killed.id.clone()]);
    assert_cleared(&ops::load(&f.env, &killed.id).unwrap());
    assert!(!q_dir(&f, &killed).exists());
    let texts = [manifest_text(&f, &base), manifest_text(&f, &killed)];
    assert_eq!(ops::retention(&f.env, None, now).unwrap(), Retained::default(), "a second sweep finds nothing");
    assert_eq!([manifest_text(&f, &base), manifest_text(&f, &killed)], texts);
}

#[test]
fn retention_retries_a_held_file() {
    let f = Fixture::new();
    let op = applied(&f);
    let t0 = uni_core::now_ms();
    let now = t0 + ops::RETENTION_MS + 1;
    set_written(&f, &op.id, t0);
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(quarantine_of(&op, "config.ini")).unwrap();
    let r = ops::retention(&f.env, None, now).unwrap();
    assert_eq!(ids(&r.failed), vec![op.id.clone()]);
    assert!(r.purged.is_empty());
    let mid = ops::load(&f.env, &op.id).unwrap();
    assert!(mid.backup_deleted.is_some() && ops::has_backup(&mid), "unfinished");
    assert_closed(&f, &op);
    drop(held);
    // the unfinished deletion is finished whatever its age
    let r = ops::retention(&f.env, None, t0).unwrap();
    assert_eq!(ids(&r.purged), vec![op.id.clone()]);
    assert!(r.failed.is_empty());
    assert!(!q_dir(&f, &op).exists());
    assert_cleared(&ops::load(&f.env, &op.id).unwrap());
}

/// History row of a partly restored operation: the status, the backup that is left and the flag that says there is something to delete.
#[test]
fn history_row_of_a_mixed_operation() {
    let f = Fixture::new();
    let op = applied(&f);
    let ini = op.items.iter().find(|i| i.candidate_id.ends_with("config.ini")).unwrap();
    let full = row(&f, &op);
    let r = ops::restore_items(&f.env, &op.id, &[SeenItem { id: ini.candidate_id.clone(), at_ms: ini.at_ms }]).unwrap();
    let mixed = row(&f, &r);
    assert_eq!(mixed.status, OpStatus::PartiallyRestored);
    assert!(mixed.has_backup && mixed.backup_deleted.is_none());
    assert_eq!(mixed.backup_bytes, full.backup_bytes - ini.size.unwrap(), "only what is left counts");
    assert_eq!(mixed.item_count, full.item_count);
}

// ---- the settings file (uni_core::settings) and the sweep's use of it ----

use uni_core::settings::{self, Backups, Read as SettingsRead};

fn settings_path(env: &uni_core::env::Env) -> PathBuf {
    env.data_dir.join("settings.json")
}

/// Writes the own store's settings the way the GUI does: with the `changedMs` it last saw, confirmed.
fn save_settings(env: &uni_core::env::Env, auto: bool, days: u32) -> Backups {
    let seen = if let SettingsRead::Ok(b) = settings::read(env) { b.changed_ms } else { 0 };
    settings::set(env, seen, auto, days, true).unwrap()
}

/// A second store: its own folder, the same sandbox.
fn other_store(f: &Fixture) -> uni_core::env::Env {
    let mut e = f.env.clone();
    e.data_dir = f.second_dir().join("other-store");
    fs::create_dir_all(&e.data_dir).unwrap();
    e
}

#[test]
fn retention_respects_the_period() {
    let f = Fixture::new();
    let base = applied(&f);
    let t0 = uni_core::now_ms();
    set_written(&f, &base.id, t0);
    let recent = clone_op(&f, &base, 2, t0 + 2 * DAY, |_| {}); // 29 days old at day 31
    save_settings(&f.env, true, 365);
    let r = ops::retention(&f.env, None, t0 + 100 * DAY).unwrap();
    assert!(r.purged.is_empty() && r.failed.is_empty(), "365 days keeps a 100 day old backup: {r:?}");
    save_settings(&f.env, true, 30);
    let r = ops::retention(&f.env, None, t0 + 31 * DAY).unwrap();
    assert_eq!(ids(&r.purged), vec![base.id.clone()], "30 days: 31 days old goes, 29 days old stays");
    assert_eq!(r.days, Some(30), "the notice names the period in use");
    assert!(q_dir(&f, &recent).is_dir());
    assert_cleared(&ops::load(&f.env, &base.id).unwrap());
}

#[test]
fn retention_off_deletes_nothing() {
    let f = Fixture::new();
    let base = applied(&f);
    let t0 = uni_core::now_ms();
    let now = t0 + ops::RETENTION_MS + 1;
    set_written(&f, &base.id, t0);
    let before = manifest_text(&f, &base);
    let other = other_store(&f);
    let corrupt = |e: &uni_core::env::Env| fs::write(settings_path(e), "{ not json").unwrap();
    let clear = |e: &uni_core::env::Env| {
        let _ = fs::remove_file(settings_path(e));
    };
    for case in ["own off", "other off", "own corrupt", "other corrupt"] {
        clear(&f.env);
        clear(&other);
        match case {
            "own off" => drop(save_settings(&f.env, false, 90)),
            "other off" => drop(save_settings(&other, false, 90)),
            "own corrupt" => corrupt(&f.env),
            _ => corrupt(&other),
        }
        let r = ops::retention(&f.env, Some(&other), now).unwrap();
        assert_eq!(r, Retained::default(), "{case}: nothing is deleted and no period is named");
        assert_eq!(manifest_text(&f, &base), before, "{case}: the manifest is byte-identical");
        assert!(q_dir(&f, &base).is_dir(), "{case}");
    }
    // the control: with no file in either store the same sweep deletes it (the grid above is not vacuous)
    clear(&f.env);
    clear(&other);
    let r = ops::retention(&f.env, Some(&other), now).unwrap();
    assert_eq!((ids(&r.purged), r.days), (vec![base.id.clone()], Some(90)));
}

#[test]
fn retention_off_still_finishes_an_unfinished_purge() {
    let f = Fixture::new();
    let base = applied(&f);
    let t0 = uni_core::now_ms();
    set_written(&f, &base.id, t0);
    let killed = clone_op(&f, &base, 2, t0, |o| o.backup_deleted = Some(1)); // marked, still listing a backup
    save_settings(&f.env, false, 90);
    let r = ops::retention(&f.env, None, t0 + 1).unwrap();
    assert_eq!(ids(&r.purged), vec![killed.id.clone()], "an unfinished purge is not an age decision");
    assert_eq!(r.days, None, "off: the notice names no period");
    assert_cleared(&ops::load(&f.env, &killed.id).unwrap());
    assert!(q_dir(&f, &base).is_dir() && !manifest_text(&f, &base).contains("backupDeleted"), "the due one stays");
}

/// The settings are read for every operation: "off" saved while the sweep waits for the first operation's lock stops the rest. Catches a
/// settings read once per sweep.
#[test]
fn retention_rereads_per_operation() {
    let f = Fixture::new();
    let base = applied(&f); // its id is the first in the sweep's order
    let t0 = uni_core::now_ms();
    let now = t0 + ops::RETENTION_MS + 1;
    set_written(&f, &base.id, t0);
    let (b, c) = (clone_op(&f, &base, 2, t0, |_| {}), clone_op(&f, &base, 3, t0, |_| {}));
    assert!(base.id < b.id && b.id < c.id, "the sweep goes by id text: {} {} {}", base.id, b.id, c.id);
    // another window holds the first operation: the sweep has read the settings (still default) and waits for its lock
    let held = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(op_dir(&f, &base).join("lock")).unwrap();
    let env = f.env.clone();
    let h = std::thread::spawn(move || ops::retention(&env, None, now));
    std::thread::sleep(Duration::from_millis(400));
    assert!(!h.is_finished());
    save_settings(&f.env, false, 90);
    drop(held);
    let r = h.join().unwrap().unwrap();
    assert_eq!(ids(&r.purged), vec![base.id.clone()], "the first was decided before the change, the rest after it");
    assert!(q_dir(&f, &b).is_dir() && q_dir(&f, &c).is_dir());
}

#[test]
fn settings_set_rules() {
    let f = Fixture::new();
    let file = settings_path(&f.env);
    let text = || fs::read_to_string(&file).unwrap();
    assert_eq!(settings::read(&f.env), SettingsRead::Missing);
    // shorter than the default (the default is what a missing file means): confirmation first, nothing written
    assert_eq!(settings::set(&f.env, 0, true, 30, false).unwrap_err().0, settings::SETTINGS_CONFIRM);
    assert!(!file.exists(), "a refused write creates no file");
    // a period outside 7..=3650 is refused, confirmed or not, and never clamped
    for days in [0, 6, 3651, u32::MAX] {
        assert_eq!(settings::set(&f.env, 0, true, days, true).unwrap_err().0, settings::SETTINGS_DAYS, "{days}");
    }
    assert!(!file.exists());
    let first = settings::set(&f.env, 0, true, 30, true).unwrap();
    assert_eq!((first.auto_delete, first.days), (true, 30));
    assert!(first.changed_ms > 0);
    assert_eq!(settings::read(&f.env), SettingsRead::Ok(first));
    let on_disk = text();
    assert!(on_disk.contains("\"autoDelete\": true") && on_disk.contains("\"changedMs\""), "{on_disk}");
    // a stale view is refused, the file stays as it is
    assert_eq!(settings::set(&f.env, 0, true, 365, true).unwrap_err().0, settings::SETTINGS_CHANGED);
    assert_eq!(text(), on_disk);
    // longer and off need no confirmation, and every write is strictly newer
    let longer = settings::set(&f.env, first.changed_ms, true, 90, false).unwrap();
    assert!(longer.changed_ms > first.changed_ms);
    let off = settings::set(&f.env, longer.changed_ms, false, 90, false).unwrap();
    assert!(off.changed_ms > longer.changed_ms && !off.auto_delete);
    // turning it on again asks, like shortening
    assert_eq!(settings::set(&f.env, off.changed_ms, true, 365, false).unwrap_err().0, settings::SETTINGS_CONFIRM);
    assert_eq!(settings::read(&f.env), SettingsRead::Ok(off));
    // unknown top-level fields survive, and no temporary file is left
    fs::write(&file, r#"{"future":{"x":1},"backups":{"autoDelete":true,"days":90,"changedMs":7}}"#).unwrap();
    settings::set(&f.env, 7, true, 180, true).unwrap();
    assert!(text().contains("\"future\"") && text().contains("\"x\": 1"), "{}", text());
    assert!(!f.env.data_dir.join("settings.json.tmp").exists());
    // an unreadable file is "off": turning anything on asks, writing it again from 0 repairs it
    fs::write(&file, "{ not json").unwrap();
    assert_eq!(settings::set(&f.env, 0, true, 365, false).unwrap_err().0, settings::SETTINGS_CONFIRM);
    let fixed = settings::set(&f.env, 0, false, 90, false).unwrap();
    assert_eq!(settings::read(&f.env), SettingsRead::Ok(fixed));
    // a stored time at the edge of what JavaScript holds exactly does not panic; the file written after it is repaired from 0
    fs::write(&file, r#"{"backups":{"autoDelete":false,"changedMs":9007199254740992}}"#).unwrap();
    let edge = settings::set(&f.env, 1 << 53, false, 90, false).unwrap();
    assert_eq!(edge.changed_ms, (1 << 53) + 1);
    assert_eq!(settings::read(&f.env), SettingsRead::Corrupt(settings::Why::Clock));
    settings::set(&f.env, 0, false, 90, false).unwrap();
    // the store folder is created when it is missing
    let mut fresh = f.env.clone();
    fresh.data_dir = f.second_dir().join("not").join("yet");
    settings::set(&fresh, 0, false, 90, false).unwrap();
    assert!(settings_path(&fresh).is_file());
}

/// Two writers never run at once. Catches a missing lock.
#[test]
fn settings_lock_serialises_writers() {
    let f = Fixture::new();
    fs::create_dir_all(&f.env.data_dir).unwrap();
    let held = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(f.env.data_dir.join("settings.lock")).unwrap();
    let started = std::time::Instant::now();
    assert_eq!(settings::set(&f.env, 0, false, 90, false).unwrap_err().0, settings::SETTINGS_BUSY);
    assert!(started.elapsed() >= Duration::from_millis(1900), "it waits before it gives up");
    assert!(!settings_path(&f.env).exists());
    drop(held);
    settings::set(&f.env, 0, false, 90, false).unwrap();
}

/// A reader that has the file open does not stop a writer's rename. Catches a narrowed share mode in `settings::read`.
#[test]
fn reader_does_not_block_writer() {
    let f = Fixture::new();
    let first = settings::set(&f.env, 0, false, 90, false).unwrap();
    let reader = fs::OpenOptions::new().read(true).custom_flags(0x0020_0000).open(settings_path(&f.env)).unwrap();
    let next = settings::set(&f.env, first.changed_ms, true, 365, true).unwrap();
    assert_eq!(settings::read(&f.env), SettingsRead::Ok(next));
    drop(reader);
}

#[test]
fn history_marks_when_a_backup_starts_to_age() {
    let f = Fixture::new();
    let base = applied(&f);
    let t0 = uni_core::now_ms();
    set_written(&f, &base.id, t0);
    let restored = clone_op(&f, &base, 2, t0, |o| {
        for i in o.items.iter_mut() {
            i.restore = Some(RestoreStatus::Restored);
        }
    });
    let from = row(&f, &base).retention_from_ms.expect("an eligible row has it");
    assert!(from >= t0 && from < t0 + DAY, "{from}");
    assert_eq!(row(&f, &restored).retention_from_ms, None, "nothing left to restore: never aged out");
    ops::purge(&f.env, &base.id).unwrap();
    assert_eq!(row(&f, &base).retention_from_ms, None, "a purged backup does not age");
}
