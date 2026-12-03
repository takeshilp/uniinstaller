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
