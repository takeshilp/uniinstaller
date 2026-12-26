//! The preview is a read, not a reservation. The real restore repeats all checks under the operation lock.
use super::*;
use ops::recovery::{Next, Step, describe};
use ops::restore_check::{Check, Reason, State, routed};
use uni_core::store::Other;

fn none() -> Other {
    Other { env: None, protected: true }
}

fn check(f: &Fixture, op: &Operation, items: &[SeenItem]) -> Check {
    routed(&f.env, &none(), &op.id, false, items, false).unwrap()
}

fn finding(c: &Check, suffix: &str) -> (State, Reason) {
    let r = c.rows.iter().find(|r| r.id.ends_with(suffix)).unwrap();
    (r.state, r.reason)
}

#[test]
fn checking_a_crash_neither_settles_nor_creates_a_lock_and_never_takes_a_replacement_for_the_original() {
    let f = Fixture::new();
    let mut op = applied(&f);
    let path = notes_dir(&f.env).join("config.ini");
    let payload = item(&op, "config.ini").quarantine.clone().unwrap();
    let items = seen(&op, &["config.ini"]);
    op.items.iter_mut().find(|i| i.candidate_id == items[0].id).unwrap().restore_ms = Some(5);
    ops::save(&f.env, &op).unwrap();
    let r = describe(&op);
    assert!(r.interrupted);
    assert_eq!((r.restoring, r.next), (1, Next::CheckRestore));
    let lock = op_dir(&f, &op).join("lock");
    if lock.exists() {
        fs::remove_file(&lock).unwrap();
    }
    let bytes = manifest_bytes(&f, &op);
    let count = q_files(&f, &op);
    assert_eq!(finding(&check(&f, &op, &items), "config.ini").0, State::Ready);
    assert!(!path.exists());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"new").unwrap();
    assert_eq!(finding(&check(&f, &op, &items), "config.ini"), (State::Conflict, Reason::Occupied));
    assert_eq!(fs::read(&payload).unwrap(), b"[x]\n");
    assert_eq!(q_files(&f, &op), count);
    fs::remove_file(&path).unwrap();
    fs::rename(&payload, &path).unwrap();
    assert_eq!(finding(&check(&f, &op, &items), "config.ini"), (State::Ready, Reason::InPlace));
    fs::rename(&path, path.with_extension("kept")).unwrap();
    assert_eq!(finding(&check(&f, &op, &items), "config.ini"), (State::Unavailable, Reason::Missing));
    fs::write(&path, b"reinstalled").unwrap();
    assert_eq!(finding(&check(&f, &op, &items), "config.ini").0, State::Conflict);
    assert!(!lock.exists());
    assert_eq!(manifest_bytes(&f, &op), bytes);
    let restored = ops::restore_items(&f.env, &op.id, &items).unwrap();
    assert_eq!(item(&restored, "config.ini").restore, Some(RestoreStatus::Conflict));
    assert_eq!(fs::read(&path).unwrap(), b"reinstalled");
    assert_eq!(fs::read(path.with_extension("kept")).unwrap(), b"[x]\n");
}

#[test]
fn required_containers_are_checked_with_the_same_ids_and_a_missing_copy_blocks_the_child() {
    let f = Fixture::new();
    let (op, dir, file) = folder_and_file(&f);
    let items = seen(&op, &["f.txt"]);
    let parent = item(&op, "synth app");
    let c = check(&f, &op, &items);
    assert_eq!(finding(&c, "f.txt"), (State::Ready, Reason::NeedsParent));
    assert_eq!(c.needs, [Link { from: items[0].id.clone(), to: parent.candidate_id.clone() }]);
    assert_eq!(c.rows[1].at_ms, parent.at_ms);
    assert!(!dir.exists() && !file.exists());
    let q = parent.quarantine.as_ref().unwrap();
    fs::rename(q, q.with_extension("hold")).unwrap();
    let c = check(&f, &op, &items);
    assert_eq!(finding(&c, "synth app"), (State::Unavailable, Reason::Missing));
    assert_eq!(finding(&c, "f.txt"), (State::Unavailable, Reason::Dependency));
    assert!(item(&op, "f.txt").quarantine.as_ref().unwrap().exists());
    fs::write(&dir, b"not a directory").unwrap();
    assert_eq!(finding(&check(&f, &op, &items), "f.txt"), (State::Conflict, Reason::ParentFile));
}

#[test]
fn stores_ids_stamps_and_protected_access_are_bound_without_a_write() {
    let f = Fixture::new();
    let op = applied(&f);
    let items = seen(&op, &["config.ini"]);
    let bytes = manifest_bytes(&f, &op);
    let mut stale = items.clone();
    stale[0].at_ms += 1;
    let try_check = |items: &[SeenItem], protected| routed(&f.env, &none(), &op.id, protected, items, false).unwrap_err().0;
    assert_eq!(try_check(&stale, false), ops::RESTORE_CHANGED);
    assert_eq!(try_check(&items, true), ops::RESTORE_CHANGED);
    stale.push(items[0].clone());
    assert_eq!(try_check(&stale, false), ops::RESTORE_CHANGED);
    assert_eq!(try_check(&[], false), ops::RESTORE_NONE);
    assert_eq!(try_check(&[SeenItem { id: "absent".into(), at_ms: 0 }], false), ops::RESTORE_UNKNOWN);
    let mut user = f.env.clone();
    user.data_dir = user.data_dir.join("absent");
    let protected = Other { env: Some(f.env.clone()), protected: true };
    let ask = |available| routed(&user, &protected, &op.id, true, &items, available).unwrap();
    assert_eq!(finding(&ask(false), "config.ini"), (State::Unavailable, Reason::Helper));
    assert_eq!(finding(&ask(true), "config.ini").0, State::Ready);
    assert!(!user.data_dir.exists());
    assert_eq!(manifest_bytes(&f, &op), bytes);
    assert!(routed(&f.env, &protected, &op.id, true, &items, true).is_err());
    ops::purge(&f.env, &op.id).unwrap();
    assert_eq!(try_check(&items, false), ops::PURGED);
}

#[test]
fn an_unreadable_store_and_a_broken_manifest_do_not_hide_readable_history() {
    let f = Fixture::new();
    let op = applied(&f);
    let mut other = f.env.clone();
    other.data_dir = f.env.data_dir.join("other");
    fs::create_dir_all(&other.data_dir).unwrap();
    let blocked = other.data_dir.join("operations");
    fs::write(&blocked, b"file").unwrap();
    let other = Other { env: Some(other), protected: true };
    let list = || ops::combined_history(&f.env, &other).unwrap();
    assert!(matches!(list().first(), Some(HistoryEntry::Unavailable { protected: true, .. })));
    assert!(list().iter().any(|e| matches!(e, HistoryEntry::Ok { op: o } if o.id == op.id && !o.protected)));
    fs::remove_file(&blocked).unwrap();
    let dir = blocked.join("op-2");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("manifest.json"), b"{broken").unwrap();
    assert!(list().iter().any(|e| matches!(e, HistoryEntry::Broken { id, protected: true, .. } if id == "op-2")));
    assert_eq!(fs::read(dir.join("manifest.json")).unwrap(), b"{broken");
}

#[test]
fn report_history_and_journal_agree_on_mixed_outcomes_without_counting_a_missing_file() {
    let f = Fixture::new();
    let mut op = applied(&f);
    op.volume_policy = false; // Mixed D2 records were written by the legacy policy.
    let mut file = item(&op, "config.ini").clone();
    let setting = op.items.iter().find(|i| i.reg_backup.is_some()).unwrap().clone();
    file.restore = Some(RestoreStatus::Restored);
    file.restore_ms = Some(file.at_ms + 9000);
    let mut permanent = item(&op, "resources").clone();
    permanent.quarantine = None;
    permanent.no_copy = Some(NoCopy { id: FileId { volume: 1, index: 10 }, tomb: None });
    let mut missing = item(&op, "saves").clone();
    missing.quarantine = None;
    missing.status = ItemStatus::NotFound;
    let mut locked = item(&op, "sandbox notes.lnk").clone();
    locked.quarantine = None;
    locked.status = ItemStatus::Locked;
    op.items = vec![file, setting, permanent, missing, locked];
    ops::save(&f.env, &op).unwrap();
    let before = manifest_bytes(&f, &op);
    let r = describe(&op);
    assert_eq!((r.quarantined, r.captured, r.permanent, r.missing, r.locked, r.unknown), (1, 1, 1, 1, 1, 0));
    assert_eq!((r.restored, r.remaining, r.partial, r.last, r.next), (1, 1, true, Step::Restore, Next::CheckLocks));
    let printed: serde_json::Value = serde_json::from_slice(&fs::read(ops::export_op(&f.env, op.clone()).unwrap()).unwrap()).unwrap();
    assert_eq!(printed["recovery"], serde_json::to_value(&r).unwrap());
    assert!(printed["items"][1]["regBackup"].is_null());
    assert!(printed["items"][0]["payloadId"].is_null());
    assert!(String::from_utf8_lossy(&before).contains("payloadId"));
    let history = ops::history(&f.env).unwrap();
    assert!(matches!(&history[0], HistoryEntry::Ok { op } if op.recovery.as_ref() == Some(&r)));
    op = ops::recovery::present(op, true);
    ops::save(&f.env, &op).unwrap();
    assert_eq!(manifest_bytes(&f, &op), before);
    assert!(ops::load(&f.env, &op.id).unwrap().recovery.is_none());
    assert_eq!(routed(&f.env, &none(), &op.id, false, &seen(&op, &["resources"]), false).unwrap_err().0, ops::RESTORE_UNKNOWN);
    op.items[2].status = ItemStatus::InProgress;
    op.status = OpStatus::Running;
    let r = describe(&op);
    assert_eq!((r.unknown, r.permanent, r.interrupted, r.next), (1, 0, true, Next::CheckProgram));
}

#[test]
fn settings_and_services_are_only_read_and_a_new_value_is_a_conflict() {
    let f = Fixture::new();
    let key = synth(&f, "ReadOnly");
    let target = Target::RegValue { key: key.clone(), name: "test".into() };
    let op = with_items(&f, applied(&f), vec![rec(target, None, Some(Ident::Value { val: dword("test", 42) }), 0)]);
    let items = seen(&op, &["|test", "service:sandboxnotessvc", "notes update"]);
    let c = check(&f, &op, &items);
    assert_eq!(finding(&c, "|test"), (State::Conflict, Reason::ParentGone));
    assert_eq!(finding(&c, "sandboxnotessvc").0, State::Ready);
    assert_eq!(finding(&c, "notes update").0, State::Ready);
    assert!(uni_core::sysobj::service(&f.env, "SandboxNotesSvc").unwrap().is_none());
    assert!(uni_core::sysobj::task(&f.env, r"\Sandbox Soft\Sandbox Notes Update").unwrap().is_none());
    assert!(!registry::exists(&key));
    set_dword(&key, "test", 88);
    assert_eq!(finding(&check(&f, &op, &items), "|test").0, State::Conflict);
    assert_eq!(registry::read_value(&key, "test").unwrap().data, 88u32.to_le_bytes());
    set_dword(&key, "test", 42);
    assert_eq!(finding(&check(&f, &op, &items), "|test"), (State::Ready, Reason::InPlace));
}

#[test]
fn a_new_payload_or_a_rescan_describing_the_replacement_does_not_prove_a_move() {
    let f = Fixture::new();
    let mut op = applied(&f);
    let path = notes_dir(&f.env).join("config.ini");
    let payload = item(&op, "config.ini").quarantine.clone().unwrap();
    let kept = payload.with_extension("kept");
    let items = seen(&op, &["config.ini"]);
    fs::rename(&payload, &kept).unwrap();
    fs::write(&payload, b"wrong object").unwrap();
    assert_eq!(finding(&check(&f, &op, &items), "config.ini"), (State::Unavailable, Reason::BackupChanged));
    let refused = ops::restore_items(&f.env, &op.id, &items).unwrap();
    assert_eq!(item(&refused, "config.ini").restore, Some(RestoreStatus::Failed));
    assert!(!path.exists());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::rename(&payload, &path).unwrap();
    let plan = op.plan.as_mut().unwrap();
    plan.created_ms = items[0].at_ms + 1;
    let c = plan.candidates.iter_mut().find(|c| c.id == items[0].id).unwrap();
    let Ident::File { id, .. } = &mut c.ident else { panic!() };
    *id = uni_core::paths::file_id(&path).unwrap();
    op.items.iter_mut().find(|i| i.candidate_id == items[0].id).unwrap().restore_ms = Some(6);
    ops::save(&f.env, &op).unwrap();
    // A rescan cannot rebind the saved ID to a new file.
    assert_eq!(finding(&check(&f, &op, &items), "config.ini"), (State::Conflict, Reason::Occupied));
    // An older writer discarded the item proof. The newer plan alone cannot confirm the old move.
    op.items.iter_mut().find(|i| i.candidate_id == items[0].id).unwrap().payload_id = None;
    ops::save(&f.env, &op).unwrap();
    assert_eq!(finding(&check(&f, &op, &items), "config.ini"), (State::Unknown, Reason::Unverified));
    let denied = ops::restore_items(&f.env, &op.id, &items).unwrap();
    assert_eq!(item(&denied, "config.ini").restore, Some(RestoreStatus::Failed));
    assert_eq!(fs::read(&path).unwrap(), b"wrong object");
    assert_eq!(fs::read(&kept).unwrap(), b"[x]\n");
}

#[test]
fn the_preview_finds_conflicts_inside_a_merge_and_never_touches_either_tree() {
    let f = Fixture::new();
    let (op, dir, _) = folder_and_file(&f);
    let payload = item(&op, "synth app").quarantine.as_ref().unwrap();
    let items = seen(&op, &["synth app"]);
    fs::create_dir_all(payload.join("dir")).unwrap();
    fs::create_dir_all(dir.join("dir")).unwrap();
    fs::write(payload.join("dir/saved"), b"original").unwrap();
    assert_eq!(finding(&check(&f, &op, &items), "synth app"), (State::Ready, Reason::Merge));
    fs::write(dir.join("dir/saved"), b"new").unwrap();
    assert_eq!(finding(&check(&f, &op, &items), "synth app"), (State::Conflict, Reason::Occupied));
    assert_eq!(fs::read(payload.join("dir/saved")).unwrap(), b"original");
    assert_eq!(fs::read(dir.join("dir/saved")).unwrap(), b"new");
}

#[test]
fn a_group_is_never_silently_split_or_expanded_by_a_preview() {
    let f = Fixture::new();
    let mut op = applied(&f);
    let items = seen(&op, &["config.ini", "saves"]);
    for c in &mut op.plan.as_mut().unwrap().candidates {
        if items.iter().any(|i| i.id == c.id) {
            c.together = Some("one".into());
        }
    }
    ops::save(&f.env, &op).unwrap();
    let c = check(&f, &op, &items[..1]);
    assert_eq!(c.rows.len(), 2);
    assert_eq!(c.needs, [Link { from: items[0].id.clone(), to: items[1].id.clone() }]);
    let q = item(&op, "saves").quarantine.as_ref().unwrap();
    fs::rename(q, q.with_extension("gone")).unwrap();
    let c = check(&f, &op, &items[..1]);
    assert_eq!(finding(&c, "config.ini"), (State::Unavailable, Reason::Dependency));
    assert_eq!(finding(&c, "saves"), (State::Unavailable, Reason::Missing));
}

#[test]
fn restart_and_native_outcomes_follow_the_operation_not_unrelated_pending_renames() {
    use ops::recovery::NativeOutcome;
    let f = Fixture::new();
    let mut op = applied(&f);
    op.native.as_mut().unwrap().pending_renames.push("unrelated file".into());
    assert!(!describe(&op).restart);
    let plan = op.plan.take();
    op.items.clear();
    op.status = OpStatus::PendingReboot;
    let n = op.native.as_mut().unwrap();
    n.exit_code = Some(3010);
    n.reboot_required = true;
    let r = describe(&op);
    assert_eq!((r.native, r.restart, r.next), (NativeOutcome::Restart, true, Next::CheckRestart));
    // A vendor can ask to restart even when its entry is still present. Both facts must survive.
    let before = op.entry_after.replace(EntryState::Present);
    op.status = OpStatus::Failed;
    let r = describe(&op);
    assert_eq!((r.native, r.restart, r.next), (NativeOutcome::StillInstalled, true, Next::CheckProgram));
    op.entry_after = before;
    op.status = OpStatus::PendingReboot;
    op.plan = plan;
    let r = describe(&op);
    assert_eq!((r.native, r.restart, r.next), (NativeOutcome::Restart, false, Next::Scan));
    op.native.as_mut().unwrap().reboot_required = false;
    op.native.as_mut().unwrap().exit_code = Some(17);
    assert_eq!(describe(&op).native, NativeOutcome::OtherExit);
    op.native.as_mut().unwrap().launch_error = Some("failed".into());
    assert_eq!(describe(&op).native, NativeOutcome::LaunchFailed);
    assert_eq!(describe(&op).next, Next::CheckProgram);
    op.native.as_mut().unwrap().launch_error = Some("no process handle".into());
    assert_eq!(describe(&op).native, NativeOutcome::Unknown);
    assert_eq!(describe(&op).next, Next::CheckProgram);
}

#[test]
fn a_service_and_task_show_their_optional_executable_without_restoring_it() {
    let f = Fixture::new();
    let (base, dir, _) = folder_and_file(&f);
    let exe = dir.join("svc.exe");
    let image =
        RegVal { name: "ImagePath".into(), kind: 1, data: format!("\"{}\"\0", exe.display()).encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let node = RegNode { name: "DemoSvc".into(), values: vec![dword("Type", 16), image], keys: vec![] };
    let svc = rec(Target::Service { name: "DemoSvc".into() }, None, Some(Ident::Service { node, running: None }), 1);
    let task = rec(
        Target::Task { path: r"\Synth\DemoTask".into() },
        None,
        Some(Ident::Task { xml: "<Task/>".into(), actions: vec![format!("\"{}\" /go", exe.display())], enabled: true }),
        2,
    );
    let op = with_items(&f, base, vec![svc, task]);
    let items = seen(&op, &["demosvc", "demotask"]);
    let c = check(&f, &op, &items);
    assert_eq!((c.rows.len(), c.needs.len(), c.uses.len()), (2, 0, 2));
    for i in &items {
        assert!(c.uses.iter().any(|l| l.from == i.id && l.to == item(&op, "synth app").candidate_id));
    }
    assert!(!dir.exists());
    assert!(uni_core::sysobj::service(&f.env, "DemoSvc").unwrap().is_none());
    assert!(uni_core::sysobj::task(&f.env, r"\Synth\DemoTask").unwrap().is_none());
}

#[test]
fn an_absent_registry_parent_is_checked_and_a_stale_choice_is_rejected_after_another_restore() {
    let f = Fixture::new();
    let key = synth(&f, "Parent");
    set_dword(&key, "v", 1);
    let node = registry::capture(&key).unwrap();
    registry::delete_key(&key).unwrap();
    let op = with_items(
        &f,
        applied(&f),
        vec![
            rec(Target::RegKey { key: key.clone() }, None, Some(Ident::Key { node }), 1),
            rec(
                Target::RegRevert { key: key.clone(), name: "v".into(), previous: dword("v", 1) },
                None,
                Some(Ident::Value { val: dword("v", 2) }),
                2,
            ),
        ],
    );
    let items = seen(&op, &["|v", "parent"]);
    let before = manifest_bytes(&f, &op);
    let c = check(&f, &op, &items[..1]);
    assert_eq!(finding(&c, "|v"), (State::Ready, Reason::NeedsParent));
    assert_eq!(c.needs, [Link { from: items[0].id.clone(), to: items[1].id.clone() }]);
    assert_eq!(manifest_bytes(&f, &op), before);
    assert!(!registry::exists(&key));
    ops::restore_items(&f.env, &op.id, &items).unwrap();
    assert_eq!(routed(&f.env, &none(), &op.id, false, &items, false).unwrap_err().0, ops::RESTORE_CHANGED);
    assert_eq!(registry::read_value(&key, "v").unwrap().data, 2u32.to_le_bytes());
}

#[test]
fn ambiguous_ids_and_contradictory_permanent_records_cannot_be_chosen() {
    let f = Fixture::new();
    let mut op = applied(&f);
    op.volume_policy = false; // Reproduce a legacy D2 record with inconsistent fields.
    let items = seen(&op, &["config.ini"]);
    op.items.push(item(&op, "config.ini").clone());
    ops::save(&f.env, &op).unwrap();
    let refusal = || routed(&f.env, &none(), &op.id, false, &items, false).unwrap_err().0;
    assert_eq!(refusal(), ops::RESTORE_CHANGED);
    assert_eq!(err(ops::restore_items(&f.env, &op.id, &items)), ops::RESTORE_CHANGED);
    op.items.pop();
    op.items.iter_mut().find(|i| i.candidate_id == items[0].id).unwrap().no_copy = Some(NoCopy { id: FileId { volume: 1, index: 1 }, tomb: None });
    ops::save(&f.env, &op).unwrap();
    assert_eq!(refusal(), ops::RESTORE_UNKNOWN);
    assert_eq!(err(ops::restore_items(&f.env, &op.id, &items)), ops::RESTORE_UNKNOWN);
    assert!(item(&op, "config.ini").quarantine.as_ref().unwrap().exists());
}
