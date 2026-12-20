#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Deletion without a copy (D2, docs/no-copy.md): leftovers on another local NTFS volume than the store's data folder are deleted for good. These tests
//! need two volumes (the fixture on the target folder, the data folder in %TEMP%); with one volume they print `SKIPPED: one volume` and pass. The
//! sandbox only: nothing here touches the real system.
mod common;
use common::Fixture;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::paths::{self, Look, file_id};
use uni_core::ops;

const NOTES: &str = "HKCU64:SandboxNotes";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn two() -> Option<Fixture> {
    let f = Fixture::other_volume();
    if f.is_none() {
        eprintln!("SKIPPED: one volume");
    }
    f
}

fn scanned(f: &Fixture) -> Operation {
    // An operation already begun on 0.18 must keep every D2 rule, including across rescans and retries.
    let mut op = ops::begin(&f.env, NOTES, false).unwrap();
    op.volume_policy = false;
    ops::save(&f.env, &op).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    ops::scan_leftovers(&f.env, &op.id).unwrap()
}

fn plan(op: &Operation) -> &Plan {
    op.plan.as_ref().unwrap()
}

fn path_of(c: &Candidate) -> Option<&Path> {
    if let Target::Path { path, .. } = &c.target { Some(path) } else { None }
}

fn paths_of(op: &Operation) -> Vec<&Candidate> {
    plan(op).candidates.iter().filter(|c| path_of(c).is_some() && c.blocks.is_empty()).collect()
}

/// A folder row that holds files (`logs` in the seeded program folder).
fn folder(op: &Operation) -> &Candidate {
    plan(op).candidates.iter().find(|c| matches!(&c.target, Target::Path { path, kind: PathKind::Dir } if path.ends_with("logs"))).expect("the logs folder is offered")
}

fn tombs(dir: &Path) -> usize {
    fs::read_dir(dir).map(|r| r.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("~uni")).count()).unwrap_or(0)
}

#[test]
fn other_volume_candidates_are_deleted_without_a_copy() {
    let Some(f) = two() else { return };
    let op = scanned(&f);
    let rows = paths_of(&op);
    assert!(!rows.is_empty());
    for c in &rows {
        assert!(c.no_copy && c.selected && c.tier != Tier::Blocked, "{c:?}");
        assert!(c.blocks.iter().all(|b| b.code != BlockCode::OtherVolume), "{:?}", c.blocks);
    }
    assert!(plan(&op).candidates.iter().any(|c| c.group == Group::Registry && !c.no_copy), "a registry row has no volume");
    let ids: Vec<String> = plan(&op).candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect();
    let done = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, &ids).unwrap();
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Removed), "{:#?}", done.items);
    let mut seen_path = false;
    for i in &done.items {
        if let Target::Path { path, .. } = &i.target {
            seen_path = true;
            assert!(i.no_copy.is_some() && i.quarantine.is_none(), "{i:?}");
            assert_eq!(i.detail.as_deref(), Some(ops::DELETED_NO_COPY));
            assert_eq!(paths::look_link(path), Look::Absent, "{}", path.display());
            assert_eq!(tombs(path.parent().unwrap()), 0, "no tomb is left");
        }
    }
    assert!(seen_path);
    // the registry rows come back, the deleted folders cannot
    let back = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!((back.status, back.status_detail.as_deref()), (OpStatus::PartiallyRestored, Some(ops::NO_COPY_LEFT)));
    assert!(back.items.iter().filter(|i| i.no_copy.is_some()).all(|i| i.restore.is_none()), "nothing restores a deleted item");
    assert!(back.items.iter().filter(|i| i.reg_backup.is_some()).all(|i| i.restore == Some(RestoreStatus::Restored)));
}

#[test]
fn an_all_no_copy_operation_offers_no_restore() {
    let Some(f) = two() else { return };
    let op = scanned(&f);
    let ids: Vec<String> = paths_of(&op).iter().map(|c| c.id.clone()).collect();
    let done = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, &ids).unwrap();
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Removed && i.no_copy.is_some()));
    assert!(!ops::has_backup(&done) && !ops::restore_done(&done), "nothing is backed up");
    assert_ne!(done.status, OpStatus::Restored);
    match ops::restore(&f.env, &op.id) {
        Err(_) => {}
        Ok(o) => assert!(o.items.iter().all(|i| i.restore.is_none()), "a restore of nothing restores nothing"),
    }
}

#[test]
fn a_no_copy_folder_with_an_open_file_is_locked_and_untouched() {
    let Some(f) = two() else { return };
    let op = scanned(&f);
    let c = folder(&op).clone();
    let dir = path_of(&c).unwrap().to_path_buf();
    let inner = fs::read_dir(&dir).unwrap().flatten().find(|e| e.path().is_file()).expect("a file inside").path();
    let before: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
    use std::os::windows::fs::OpenOptionsExt;
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(&inner).unwrap(); // no delete sharing
    let r = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, std::slice::from_ref(&c.id)).unwrap();
    let it = r.items.iter().find(|i| i.candidate_id == c.id).unwrap();
    assert!(matches!(it.status, ItemStatus::Locked | ItemStatus::AccessDenied), "{it:?}");
    assert!(it.no_copy.is_none() && it.quarantine.is_none(), "nothing was deleted or moved: {it:?}");
    let after: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(before, after, "the folder is untouched");
    assert_eq!(tombs(dir.parent().unwrap()), 0);
    drop(held);
    let again = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, std::slice::from_ref(&c.id)).unwrap();
    assert_eq!(again.items.iter().find(|i| i.candidate_id == c.id).unwrap().status, ItemStatus::Removed, "the retry deletes it");
    assert_eq!(paths::look_link(&dir), Look::Absent);
}

#[test]
fn a_swapped_no_copy_target_is_changed() {
    let Some(f) = two() else { return };
    let op = scanned(&f);
    let c = paths_of(&op).into_iter().find(|c| matches!(&c.target, Target::Path { kind: PathKind::File, .. })).expect("a file row").clone();
    let p = path_of(&c).unwrap().to_path_buf();
    fs::remove_file(&p).unwrap();
    fs::write(&p, b"another file with the same name").unwrap();
    let r = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, std::slice::from_ref(&c.id)).unwrap();
    let it = r.items.iter().find(|i| i.candidate_id == c.id).unwrap();
    assert_eq!(it.status, ItemStatus::Changed, "{it:?}");
    assert_eq!(fs::read(&p).unwrap(), b"another file with the same name", "the other object is untouched");
}

#[test]
fn a_plan_row_without_no_copy_is_not_deleted_for_good() {
    let Some(f) = two() else { return };
    let mut op = scanned(&f);
    let c = paths_of(&op).into_iter().find(|c| matches!(&c.target, Target::Path { kind: PathKind::File, .. })).unwrap().id.clone();
    // a plan made when the row lay on the data volume (or by an older build): the row was never shown as "deleted without a copy"
    op.plan.as_mut().unwrap().candidates.iter_mut().find(|x| x.id == c).unwrap().no_copy = false;
    ops::save(&f.env, &op).unwrap();
    let p = path_of(plan(&op).candidates.iter().find(|x| x.id == c).unwrap()).unwrap().to_path_buf();
    let r = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, std::slice::from_ref(&c)).unwrap();
    let it = r.items.iter().find(|i| i.candidate_id == c).unwrap();
    assert_eq!((it.status, it.detail.as_deref()), (ItemStatus::Changed, Some(ops::NO_COPY_UNSEEN)), "{it:?}");
    assert!(p.exists(), "nothing was deleted");
}

/// An interrupted folder delete: the record says what was started, the folder lies under its tomb name.
fn interrupted(f: &Fixture, op: &mut Operation, c: &Candidate, tomb: &str) -> PathBuf {
    let dir = path_of(c).unwrap().to_path_buf();
    let id = file_id(&dir).unwrap();
    op.items.push(ItemRecord {
        candidate_id: c.id.clone(),
        target: c.target.clone(),
        status: ItemStatus::InProgress,
        detail: None,
        quarantine: None,
        size: None,
        reg_backup: None,
        restore: None,
        restore_detail: None,
        at_ms: 5,
        restore_ms: None,
        displaced: None,
        volume_backup: None, no_copy: Some(NoCopy { id, tomb: Some(tomb.into()) }),
        unblocked_ms: None,
        payload_id: None,
        task_folder: None,
    });
    ops::save(&f.env, op).unwrap();
    dir
}

#[test]
fn an_interrupted_no_copy_delete_is_finished_by_the_retry() {
    let Some(f) = two() else { return };
    let mut op = scanned(&f);
    let c = folder(&op).clone();
    let dir = interrupted(&f, &mut op, &c, "~uni0");
    let tomb = dir.parent().unwrap().join("~uni0");
    fs::rename(&dir, &tomb).unwrap(); // the crash came after the rename
    // a scan or a purge never finishes it
    assert!(ops::scan_leftovers(&f.env, &op.id).is_err(), "an unsettled operation is not rescanned");
    assert!(tomb.exists());
    let r = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, std::slice::from_ref(&c.id)).unwrap();
    let it = r.items.iter().find(|i| i.candidate_id == c.id).unwrap();
    assert_eq!((it.status, it.detail.as_deref()), (ItemStatus::Removed, Some(ops::DELETED_NO_COPY)), "{it:?}");
    assert_eq!(paths::look_link(&tomb), Look::Absent);
    assert_eq!(paths::look_link(&dir), Look::Absent);
}

#[test]
fn a_record_whose_folder_and_tomb_are_both_gone_is_closed_without_touching_anything() {
    let Some(f) = two() else { return };
    let mut op = scanned(&f);
    let c = folder(&op).clone();
    let dir = interrupted(&f, &mut op, &c, "~uni0");
    fs::remove_dir_all(&dir).unwrap(); // the delete had finished; only its outcome was never saved
    let r = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, std::slice::from_ref(&c.id)).unwrap();
    let it = r.items.iter().find(|i| i.candidate_id == c.id).unwrap();
    assert_eq!(it.status, ItemStatus::Removed, "{it:?}");
}

#[test]
fn a_record_with_a_foreign_tomb_deletes_nothing() {
    let Some(f) = two() else { return };
    let mut op = scanned(&f);
    let c = folder(&op).clone();
    let dir = interrupted(&f, &mut op, &c, "~uni0");
    // another folder stands under the recorded tomb name: not the object the record is bound to
    let tomb = dir.parent().unwrap().join("~uni0");
    fs::create_dir(&tomb).unwrap();
    fs::write(tomb.join("theirs.txt"), b"not ours").unwrap();
    let r = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, std::slice::from_ref(&c.id)).unwrap();
    assert_eq!(fs::read(tomb.join("theirs.txt")).unwrap(), b"not ours", "the foreign folder is intact");
    let it = r.items.iter().find(|i| i.candidate_id == c.id).unwrap();
    assert_ne!(it.status, ItemStatus::Removed, "the tomb name is taken, so nothing was deleted: {it:?}");
    assert!(dir.exists(), "the folder itself is untouched");
}

#[test]
fn a_stored_name_that_is_no_tomb_name_is_never_followed_and_purge_never_finishes_a_tomb() {
    let Some(f) = two() else { return };
    let outside = f.second_dir().join("foreign");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("theirs.txt"), b"not ours").unwrap();
    let mut op = scanned(&f);
    let c = folder(&op).clone();
    // the worst record: an absolute path as the "tomb" and the foreign folder's own identity, so only the name check stands in the way
    interrupted(&f, &mut op, &c, &outside.to_string_lossy());
    op.items[0].no_copy.as_mut().unwrap().id = file_id(&outside).unwrap();
    ops::save(&f.env, &op).unwrap();
    let _ = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, std::slice::from_ref(&c.id));
    assert_eq!(fs::read(outside.join("theirs.txt")).unwrap(), b"not ours");
    // purge never finishes a tomb either
    let _ = ops::purge(&f.env, &op.id);
    assert_eq!(fs::read(outside.join("theirs.txt")).unwrap(), b"not ours");
}
