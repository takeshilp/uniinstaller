//! Only seeded, disposable fixtures. The two-volume cases use the Cargo target volume and the temp volume.
mod common;
use common::Fixture;
use std::fs;
use std::path::Path;
use uni_core::model::*;
use uni_core::{paths, volume};

fn two() -> Option<Fixture> {
    let f = Fixture::private_volume();
    let v = (paths::file_id(&f.root).unwrap().volume != paths::file_id(&f.env.data_dir).unwrap().volume).then_some(f);
    if v.is_none() { eprintln!("SKIPPED: the build and temp directories are on one volume"); }
    v
}

fn target(p: &Path) -> Target {
    Target::Path { path: p.to_owned(), kind: PathKind::File }
}

#[test]
fn capability_is_read_only_and_refuses_aliases() {
    let f = Fixture::private_volume();
    let at = f.root.join("check.dat");
    fs::write(&at, b"probe").unwrap();
    let before = common::snapshot(&f);
    let id = paths::file_id(&at).unwrap();
    let first = volume::probe(&f.env, &target(&at), id).unwrap();
    assert_eq!(volume::probe(&f.env, &target(&at), id).unwrap(), first);
    assert_eq!(before, common::snapshot(&f));
    assert!(volume::probe(&f.env, &target(&at), FileId { index: id.index + 1, ..id }).is_err());
    let other = f.second_dir().join("outside.dat");
    fs::write(&other, b"untouched").unwrap();
    assert!(volume::probe(&f.env, &target(&other), paths::file_id(&other).unwrap()).is_err());
    fs::hard_link(&at, f.root.join("link.dat")).unwrap();
    assert!(volume::probe(&f.env, &target(&at), id).is_err());
}

use uni_core::{ops, store::Other};
use ops::restore_check::{Reason, State};
use std::path::PathBuf;

fn scan(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, "HKCU64:SandboxNotes", false).unwrap();
    assert!(op.volume_policy);
    let opts = uni_core::native::RunOptions { show_window: false, poll: std::time::Duration::from_millis(50), ..Default::default() };
    ops::run_native(&f.env, &op.id, &opts).unwrap();
    ops::scan_leftovers(&f.env, &op.id).unwrap()
}

fn row(op: &Operation) -> &Candidate {
    op.plan.as_ref().unwrap().candidates.iter().find(|c| matches!(&c.target,
        Target::Path { path, kind: PathKind::Dir } if path.ends_with("logs"))).unwrap()
}

fn dest(op: &Operation) -> PathBuf {
    let Target::Path { path, .. } = &row(op).target else { unreachable!() };
    path.clone()
}

fn apply(f: &Fixture, op: &Operation) -> uni_core::Result<Operation> {
    ops::apply_seen(&f.env, &op.id, op.plan.as_ref().unwrap().created_ms, &[row(op).id.clone()])
}

fn vault(f: &Fixture) -> PathBuf {
    let roots: Vec<_> = fs::read_dir(&f.root).unwrap().map(|x| x.unwrap().path()).filter(|p| volume::reserved(p)).collect();
    assert_eq!(roots.len(), 1);
    roots[0].clone()
}

fn payload(f: &Fixture) -> PathBuf {
    let paths = fs::read_dir(vault(f)).unwrap().map(|x| x.unwrap().path()).collect::<Vec<_>>();
    assert_eq!(paths.len(), 1);
    paths[0].clone()
}

fn check(f: &Fixture, op: &Operation) -> (State, Reason) {
    let item = &op.items[0];
    let choice = SeenItem { id: item.candidate_id.clone(), at_ms: item.at_ms };
    let other = Other { env: None, protected: !f.env.protected };
    let result = ops::restore_check::routed(&f.env, &other, &op.id, f.env.protected, &[choice], false).unwrap();
    let r = &result.rows[0];
    (r.state, r.reason)
}

#[test]
fn secondary_move_retains_identity_and_restores_without_an_empty_tree() {
    let Some(f) = two() else { return };
    let op = scan(&f);
    assert_eq!(op.schema, VOLUME_SCHEMA);
    let c = row(&op);
    assert!(c.volume.is_some() && !c.no_copy && c.blocks.is_empty(), "{c:?}");
    let target = dest(&op);
    let id = paths::file_id(&target).unwrap();
    let before = paths::walk(&target, 2000).unwrap();
    let moved = apply(&f, &op).unwrap();
    let item = &moved.items[0];
    assert_eq!(item.status, ItemStatus::Removed, "{:?}", item.detail);
    assert!(item.volume_backup.is_some() && item.no_copy.is_none() && item.quarantine.is_none());
    assert!(paths::absent(&target) && paths::present(target.parent().unwrap()));
    assert_eq!(paths::file_id(&payload(&f)).unwrap(), id);
    assert!(ops::has_backup(&moved));
    assert_eq!(check(&f, &moved), (State::Ready, Reason::Clear));
    let back = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(back.items[0].restore, Some(RestoreStatus::Restored), "{:?}", back.items[0].restore_detail);
    assert_eq!(paths::file_id(&target).unwrap(), id);
    assert_eq!(paths::walk(&target, 2000).unwrap().files, before.files);
    assert_eq!(fs::read_dir(vault(&f)).unwrap().count(), 0);
    ops::purge(&f.env, &op.id).unwrap();
    assert_eq!(paths::file_id(&target).unwrap(), id);
}

#[test]
fn explicit_purge_retires_only_the_verified_item() {
    let Some(f) = two() else { return };
    let moved = apply(&f, &scan(&f)).unwrap();
    let backup = payload(&f);
    let unrelated = vault(&f).join("unrelated");
    let outside = f.second_dir().join("unrelated.txt");
    fs::write(&outside, b"outside").unwrap();
    paths::make_junction(&backup.join("junction"), f.second_dir()).unwrap();
    fs::write(&unrelated, b"keep").unwrap();
    let purged = ops::purge(&f.env, &moved.id).unwrap();
    assert!(purged.backup_deleted.is_some() && !ops::has_backup(&purged));
    assert!(paths::absent(&backup));
    assert_eq!(fs::read(&unrelated).unwrap(), b"keep");
    assert_eq!(fs::read(&outside).unwrap(), b"outside");
    assert!(ops::restore(&f.env, &moved.id).is_err());
}

fn manifest(f: &Fixture, op: &Operation) -> PathBuf {
    f.env.data_dir.join("operations").join(&op.id).join("manifest.json")
}

fn unchanged_after_refusal(f: &Fixture, op: &Operation, reason: Reason) {
    let path = manifest(f, op);
    let before = fs::read(&path).unwrap();
    assert_eq!(check(f, op), (State::Unavailable, reason));
    assert!(ops::restore(&f.env, &op.id).is_err());
    assert!(ops::purge(&f.env, &op.id).is_err());
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn rejects_another_drive_identity_and_never_uses_a_stored_guid_as_a_path() {
    let Some(f) = two() else { return };
    let moved = apply(&f, &scan(&f)).unwrap();
    let file = payload(&f);
    let original = paths::file_id(&file).unwrap();
    for (field, value) in [("guid", serde_json::json!(f.second_dir())), ("serial", serde_json::json!(0))] {
        let mut j = serde_json::to_value(&moved).unwrap();
        j["items"][0]["volumeBackup"]["source"]["volume"][field] = value;
        fs::write(manifest(&f, &moved), serde_json::to_vec(&j).unwrap()).unwrap();
        unchanged_after_refusal(&f, &moved, Reason::VolumeChanged);
        assert!(fs::read_dir(f.second_dir()).unwrap().next().is_none());
        assert_eq!(paths::file_id(&file).unwrap(), original);
    }
    ops::save(&f.env, &moved).unwrap();
    assert_eq!(check(&f, &moved), (State::Ready, Reason::Clear));
}

#[test]
fn wrong_acl_junction_and_replaced_vault_are_never_opened_for_writes() {
    let Some(f) = two() else { return };
    let moved = apply(&f, &scan(&f)).unwrap();
    let root = vault(&f);
    let saved = f.root.join("held");
    let id = paths::file_id(&payload(&f)).unwrap();
    fs::rename(&root, &saved).unwrap();
    fs::create_dir(&root).unwrap(); // inherited ACL
    unchanged_after_refusal(&f, &moved, Reason::VolumeUnsafe);
    fs::remove_dir(&root).unwrap();
    let keep = f.second_dir().join("keep.txt");
    fs::write(&keep, b"outside").unwrap();
    paths::make_junction(&root, f.second_dir()).unwrap();
    unchanged_after_refusal(&f, &moved, Reason::VolumeUnsafe);
    assert_eq!(fs::read(&keep).unwrap(), b"outside");
    fs::remove_dir(&root).unwrap(); // only the link, no recursion
    let sid = uni_core::elevation::user_sid().unwrap();
    uni_core::store::create_secured(&root, &format!("O:{sid}D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{sid})")).unwrap();
    assert!(ops::restore(&f.env, &moved.id).is_err() && ops::purge(&f.env, &moved.id).is_err());
    fs::remove_dir(&root).unwrap();
    fs::rename(&saved, &root).unwrap();
    assert_eq!(paths::file_id(&payload(&f)).unwrap(), id);
    assert_eq!(check(&f, &moved), (State::Ready, Reason::Clear));
}

#[test]
fn replaced_slot_is_not_a_backup_and_automatic_retirement_leaves_it_alone() {
    let Some(f) = two() else { return };
    let moved = apply(&f, &scan(&f)).unwrap();
    let slot = payload(&f);
    let held = f.root.join("held");
    fs::rename(&slot, &held).unwrap();
    unchanged_after_refusal(&f, &moved, Reason::Missing);
    fs::create_dir(&slot).unwrap();
    fs::write(slot.join("keep"), b"new").unwrap();
    unchanged_after_refusal(&f, &moved, Reason::BackupChanged);
    let sweep = ops::retention(&f.env, None, moved.created_ms + 366 * ops::DAY_MS).unwrap();
    assert_eq!((sweep.purged.len(), sweep.failed.len()), (0, 1));
    assert_eq!(fs::read(slot.join("keep")).unwrap(), b"new");
    assert!(ops::has_backup(&ops::load(&f.env, &moved.id).unwrap()));
    assert_eq!(paths::file_id(&held).unwrap(), moved.items[0].payload_id.unwrap());
}

#[test]
fn restore_rejects_replaced_parent_and_does_not_merge_an_occupied_folder() {
    let Some(f) = two() else { return };
    let moved = apply(&f, &scan(&f)).unwrap();
    let path = dest(&moved);
    let parent = path.parent().unwrap();
    let old = parent.with_extension("old");
    fs::rename(parent, &old).unwrap();
    assert_eq!(check(&f, &moved), (State::Unavailable, Reason::VolumeParent));
    assert!(ops::restore(&f.env, &moved.id).unwrap().items[0].restore != Some(RestoreStatus::Restored));
    assert!(paths::absent(parent));
    fs::create_dir(parent).unwrap();
    assert_eq!(check(&f, &moved), (State::Unavailable, Reason::VolumeParent));
    assert!(ops::restore(&f.env, &moved.id).unwrap().items[0].restore != Some(RestoreStatus::Restored));
    assert!(paths::absent(&path));
    fs::remove_dir(parent).unwrap();
    fs::rename(&old, parent).unwrap();
    fs::create_dir(&path).unwrap();
    fs::write(path.join("new"), b"do not merge").unwrap();
    assert_eq!(check(&f, &moved), (State::Conflict, Reason::Occupied));
    assert_eq!(ops::restore(&f.env, &moved.id).unwrap().items[0].restore, Some(RestoreStatus::Conflict));
    assert_eq!(fs::read(path.join("new")).unwrap(), b"do not merge");
    assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
    assert_eq!(paths::file_id(&payload(&f)).unwrap(), moved.items[0].payload_id.unwrap());
}

#[test]
fn no_write_before_intent_and_no_implicit_delete_when_the_vault_is_unsafe() {
    use std::os::windows::fs::OpenOptionsExt;
    let Some(f) = two() else { return };
    let plan = scan(&f);
    let at = dest(&plan);
    let id = paths::file_id(&at).unwrap();
    let file = manifest(&f, &plan);
    let before = fs::read(&file).unwrap();
    // Let apply read the plan but deny replacement of the journal itself. This exercises the
    // failed intent write independently of which private temporary name the writer picks.
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(&file).unwrap();
    assert!(apply(&f, &plan).is_err());
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(paths::file_id(&at).unwrap(), id);
    drop(held);
    let dir = vault(&f);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::rename(&dir, f.root.join("unused")).unwrap();
    fs::create_dir(&dir).unwrap();
    assert_eq!(apply(&f, &plan).unwrap_err().0, volume::UNSAFE);
    assert_eq!(paths::file_id(&at).unwrap(), id);
    assert_eq!(fs::read(&file).unwrap(), before);
    let rescanned = ops::scan_leftovers(&f.env, &plan.id).unwrap();
    let c = row(&rescanned);
    assert!(!c.no_copy && c.volume.is_none() && !c.selected && !uni_core::safety::can_lift(c));
    assert!(c.blocks.iter().any(|b| b.code == BlockCode::OtherVolume && b.detail == volume::UNSAFE));
    let refused = apply(&f, &rescanned).unwrap();
    assert!(refused.items.iter().all(|i| i.status != ItemStatus::Removed && i.no_copy.is_none()));
    assert_eq!(paths::file_id(&at).unwrap(), id);
}

#[test]
fn interrupted_before_and_after_a_move_reconciles_only_the_verified_identity() {
    let Some(f) = two() else { return };
    let mut op = apply(&f, &scan(&f)).unwrap();
    let path = dest(&op);
    let id = op.items[0].payload_id.unwrap();
    // Interrupt after the intent, before rename. Reconstruct the two durable sides with a real same-volume rename.
    fs::rename(payload(&f), &path).unwrap();
    op.items[0].status = ItemStatus::InProgress;
    ops::save(&f.env, &op).unwrap();
    assert_eq!(check(&f, &op), (State::Ready, Reason::InPlace));
    let mut moved = apply(&f, &op).unwrap();
    assert_eq!(moved.items.len(), 1);
    assert_eq!(moved.items[0].status, ItemStatus::Removed);
    assert_eq!(paths::file_id(&payload(&f)).unwrap(), id);
    // Interrupt immediately after rename, followed by another install at the old name.
    moved.items[0].status = ItemStatus::InProgress;
    ops::save(&f.env, &moved).unwrap();
    fs::create_dir(&path).unwrap();
    let replace_id = paths::file_id(&path).unwrap();
    let settled = apply(&f, &moved).unwrap();
    assert_eq!(settled.items[0].status, ItemStatus::Removed);
    assert_eq!(paths::file_id(&path).unwrap(), replace_id);
    assert_eq!(check(&f, &settled), (State::Conflict, Reason::Occupied));
    assert_eq!(paths::file_id(&payload(&f)).unwrap(), id);
    fs::remove_dir(&path).unwrap();
    // Interrupt on either side of the restore rename.
    let mut pending = settled.clone();
    pending.items[0].restore_ms = Some(1);
    ops::save(&f.env, &pending).unwrap();
    assert_eq!(check(&f, &pending), (State::Ready, Reason::Clear));
    let mut back = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(back.items[0].restore, Some(RestoreStatus::Restored));
    back.items[0].restore = None;
    ops::save(&f.env, &back).unwrap();
    assert_eq!(check(&f, &back), (State::Ready, Reason::InPlace));
    let confirmed = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(confirmed.items[0].restore_detail.as_deref(), Some(ops::RESTORE_RECOVERED));
    assert_eq!(paths::file_id(&path).unwrap(), id);
    assert_eq!(ops::backup_bytes(&confirmed), 0);
}

#[test]
fn a_purge_can_resume_before_or_after_the_slot_disappears() {
    for completed in 0..=2 {
        let Some(f) = two() else { return };
        let mut op = apply(&f, &scan(&f)).unwrap();
        let slot = payload(&f);
        let id = paths::file_id(&slot).unwrap();
        op.backup_deleted = Some(op.created_ms + 1);
        let mut j = serde_json::to_value(&op).unwrap();
        j["items"][0]["volumeBackup"]["purging"] = (completed > 0).into();
        fs::write(manifest(&f, &op), serde_json::to_vec(&j).unwrap()).unwrap();
        if completed == 2 {
            fs::rename(&slot, f.root.join("held")).unwrap();
            fs::create_dir(&slot).unwrap();
            assert!(ops::purge(&f.env, &op.id).is_err());
            fs::remove_dir(&slot).unwrap();
        }
        assert!(ops::restore(&f.env, &op.id).is_err());
        let purged = ops::purge(&f.env, &op.id).unwrap();
        assert_eq!(op.backup_deleted, purged.backup_deleted);
        assert!(paths::absent(&slot) && !ops::has_backup(&purged));
        if completed == 2 { assert_eq!(paths::file_id(&f.root.join("held")).unwrap(), id); }
    }
}

#[test]
fn malformed_and_duplicate_claims_cannot_reach_a_slot_or_be_read_as_d2() {
    let Some(f) = two() else { return };
    let op = apply(&f, &scan(&f)).unwrap();
    let file = manifest(&f, &op);
    let original = fs::read(&file).unwrap();
    let id = paths::file_id(&payload(&f)).unwrap();
    let body = serde_json::to_value(&op).unwrap();
    assert!(op.schema > PROVISION_SCHEMA); // 0.18's highest readable schema
    let mut duplicate = op.clone();
    duplicate.items.push(duplicate.items[0].clone());
    ops::save(&f.env, &duplicate).unwrap();
    assert!(ops::load(&f.env, &op.id).is_err());
    for (pointer, replace) in [
        ("/schema", serde_json::json!(PROVISION_SCHEMA)),
        ("/volumePolicy", false.into()),
        ("/items/0/candidateId", "path:elsewhere".into()),
        ("/items/0/volumeBackup/slot", r"..\other".into()),
        ("/items/0/volumeBackup/purging", true.into()),
        ("/items/0/payloadId/index", 0.into()),
        ("/items/0/quarantine", serde_json::json!(f.second_dir())),
    ] {
        let mut j = body.clone();
        let (parent, name) = pointer.rsplit_once('/').unwrap();
        j.pointer_mut(parent).unwrap()[name] = replace;
        fs::write(&file, serde_json::to_vec(&j).unwrap()).unwrap();
        assert!(ops::load(&f.env, &op.id).is_err(), "{pointer}");
        assert!(ops::purge(&f.env, &op.id).is_err());
        assert_eq!(paths::file_id(&payload(&f)).unwrap(), id);
    }
    fs::write(&file, original).unwrap();
    let v = vault(&f);
    assert!(matches!(uni_core::force::check(&f.env, &v).unwrap(), ForceCheck::Refused { code: ForceRefusal::BadPath, .. }));
    let report = fs::read_to_string(ops::export_report(&f.env, &op.id).unwrap()).unwrap();
    assert!(!report.contains("volumeBackup") && !report.contains("Volume{") && !report.contains("payloadId"));
    assert_eq!(ops::recovery::describe(&op).quarantined, 1);
    assert_eq!(ops::recovery::describe(&op).permanent, 0);
    assert_eq!(ops::backup_bytes(&op), row(&op).size);
}

#[test]
fn mixed_backup_preflights_every_volume_and_allows_explicit_recovery_of_only_the_available_item() {
    let Some(f) = two() else { return };
    let op = scan(&f);
    let plan = op.plan.as_ref().unwrap();
    let setting = plan.candidates.iter().find(|c| matches!(c.target, Target::RegKey { .. })
        && c.blocks.is_empty() && c.together.is_none()).expect("seeded settings key");
    let Target::RegKey { key } = &setting.target else { unreachable!() };
    let ids = [setting.id.clone(), row(&op).id.clone()];
    let origin = dest(&op);
    let initial = paths::file_id(&origin).unwrap();
    let apply_both = || ops::apply_seen(&f.env, &op.id, plan.created_ms, &ids);
    let sid = uni_core::elevation::user_sid().unwrap();
    let root = f.root.join(format!("Uniinstaller-Quarantine-U-{sid}"));
    fs::create_dir(&root).unwrap(); // untrusted at the time of the request
    assert_eq!(apply_both().unwrap_err().0, volume::UNSAFE);
    assert!(ops::load(&f.env, &op.id).unwrap().items.is_empty() && uni_core::registry::exists(key));
    assert_eq!(paths::file_id(&origin).unwrap(), initial);
    fs::remove_dir(&root).unwrap();
    let moved = apply_both().unwrap();
    assert_eq!(moved.items.len(), 2);
    let choices: Vec<_> = moved.items.iter().map(|i| SeenItem { id: i.candidate_id.clone(), at_ms: i.at_ms }).collect();
    let reg = choices.iter().find(|i| i.id == setting.id).unwrap();
    let file = choices.iter().find(|i| i.id == row(&op).id).unwrap();
    assert!(paths::absent(&origin) && !uni_core::registry::exists(key));
    let bytes = fs::read(manifest(&f, &moved)).unwrap();
    let held = f.root.join("held");
    fs::rename(&root, &held).unwrap();
    assert!(ops::restore_items(&f.env, &op.id, &choices).is_err());
    assert!(ops::purge(&f.env, &op.id).is_err());
    assert_eq!(fs::read(manifest(&f, &moved)).unwrap(), bytes);
    assert!(!uni_core::registry::exists(key));
    let counterpart = Other { env: None, protected: true };
    let check = ops::restore_check::routed(&f.env, &counterpart, &op.id, false, &choices, false).unwrap();
    assert!(check.rows.iter().any(|r| r.id == reg.id && r.state == State::Ready));
    assert!(check.rows.iter().any(|r| r.id == file.id && r.state == State::Unavailable));
    let partial = ops::restore_items(&f.env, &op.id, std::slice::from_ref(reg)).unwrap();
    assert!(uni_core::registry::exists(key) && paths::absent(&origin));
    assert_eq!(ops::recovery::describe(&partial).remaining, 1);
    fs::rename(&held, &root).unwrap();
    let final_op = ops::restore_items(&f.env, &op.id, std::slice::from_ref(file)).unwrap();
    assert!(final_op.items.iter().all(|i| i.restore == Some(RestoreStatus::Restored)));
    assert_eq!(paths::file_id(&origin).unwrap(), initial);
}

#[test]
fn a_restore_of_the_verified_original_closes_a_pending_apply_even_if_the_source_still_matches() {
    let Some(f) = two() else { return };
    let mut op = apply(&f, &scan(&f)).unwrap();
    let path = dest(&op);
    let id = op.items[0].payload_id.unwrap();
    fs::rename(payload(&f), &path).unwrap();
    op.items[0].status = ItemStatus::InProgress;
    ops::save(&f.env, &op).unwrap();
    let returned = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(returned.items[0].restore, Some(RestoreStatus::Restored));
    let retry = apply(&f, &op).unwrap();
    assert_eq!(retry.items[0].restore, Some(RestoreStatus::Restored));
    assert_eq!(paths::file_id(&path).unwrap(), id);
    assert_eq!(fs::read_dir(vault(&f)).unwrap().count(), 0);
}

#[test]
fn a_rescan_without_the_original_keeps_the_slot_and_its_recovery_evidence() {
    let Some(f) = two() else { return };
    let original = scan(&f);
    let path = dest(&original);
    let moved = apply(&f, &original).unwrap();
    let size = ops::backup_bytes(&moved);
    let latest = ops::scan_leftovers(&f.env, &moved.id).unwrap();
    assert_eq!(latest.schema, VOLUME_SCHEMA);
    assert!(latest.plan.as_ref().unwrap().candidates.iter().all(|c| c.id != row(&original).id));
    assert_eq!(size, ops::backup_bytes(&latest));
    assert_eq!(check(&f, &latest), (State::Ready, Reason::Clear));
    let restored = ops::restore(&f.env, &latest.id).unwrap();
    assert_eq!(restored.items[0].restore, Some(RestoreStatus::Restored));
    assert_eq!(Some(paths::file_id(&path).unwrap()), moved.items[0].payload_id);
}

#[test]
fn a_locked_slot_stays_recoverable_without_asking_for_another_drive() {
    use std::os::windows::fs::OpenOptionsExt;
    let Some(f) = two() else { return };
    let op = scan(&f);
    let plan = op.plan.as_ref().unwrap();
    let c = plan.candidates.iter().find(|c| matches!(&c.target,
        Target::Path { path, kind: PathKind::File } if path.ends_with("config.ini"))).unwrap();
    let Target::Path { path, .. } = &c.target else { unreachable!() };
    let before = fs::read(path).unwrap();
    let moved = ops::apply_seen(&f.env, &op.id, plan.created_ms, std::slice::from_ref(&c.id)).unwrap();
    let slot = payload(&f);
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(&slot).unwrap();
    let saved = fs::read(manifest(&f, &moved)).unwrap();
    assert_eq!(ops::purge(&f.env, &op.id).unwrap_err().0, volume::INACCESSIBLE);
    assert_eq!(fs::read(manifest(&f, &moved)).unwrap(), saved);
    let refusal = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(refusal.items[0].restore, Some(RestoreStatus::Failed));
    assert_eq!(refusal.items[0].restore_detail.as_deref(), Some(volume::INACCESSIBLE));
    assert!(paths::absent(path) && ops::has_backup(&refusal));
    drop(held);
    assert_eq!(fs::read(&slot).unwrap(), before);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.items[0].restore, Some(RestoreStatus::Restored));
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn a_vanished_source_does_not_settle_as_already_gone() {
    let Some(f) = two() else { return };
    let op = scan(&f);
    let target = dest(&op);
    let aside = target.with_file_name("relocated");
    let before = fs::read(manifest(&f, &op)).unwrap();
    fs::rename(&target, &aside).unwrap();
    assert_eq!(apply(&f, &op).unwrap_err().0, volume::DIFFERENT);
    assert_eq!(fs::read(manifest(&f, &op)).unwrap(), before);
    assert_eq!(fs::read(aside.join("today.log")).unwrap(), b"log");
    fs::rename(&aside, &target).unwrap();
    assert!(ops::has_backup(&apply(&f, &op).unwrap()));
}
