#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
mod common;
use common::Fixture;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::ops;
use uni_core::sandbox::*;
use uni_core::{paths, registry};

const NOTES: &str = "HKCU64:SandboxNotes";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

/// begin + native uninstaller + leftover scan.
fn uninstalled(f: &Fixture, id: &str) -> Operation {
    let op = ops::begin(&f.env, id, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    assert!(op.native.as_ref().unwrap().launch_error.is_none(), "{:?}", op.native);
    ops::scan_leftovers(&f.env, &op.id).unwrap()
}

fn plan(op: &Operation) -> &Plan {
    op.plan.as_ref().unwrap()
}

fn selectable(op: &Operation) -> Vec<String> {
    plan(op).candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect()
}

fn id_ending(op: &Operation, suffix: &str) -> String {
    let s = suffix.to_lowercase();
    plan(op).candidates.iter().find(|c| c.id.ends_with(&s)).unwrap_or_else(|| panic!("no candidate ending with {suffix}")).id.clone()
}

fn item<'a>(op: &'a Operation, suffix: &str) -> &'a ItemRecord {
    let s = suffix.to_lowercase();
    op.items.iter().find(|i| i.candidate_id.ends_with(&s)).unwrap_or_else(|| panic!("no item ending with {suffix}"))
}

#[derive(PartialEq, Debug)]
enum Node {
    File(Vec<u8>),
    Dir,
    Link,
}

fn tree(f: &Fixture) -> (BTreeMap<String, Node>, RegNode) {
    let mut out = BTreeMap::new();
    let mut stack = vec![f.root.clone()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if paths::norm(&p) == paths::norm(&f.env.data_dir) {
                continue;
            }
            let key = paths::norm(&p);
            if paths::is_reparse(&p).unwrap() {
                out.insert(key, Node::Link);
            } else if p.is_dir() {
                out.insert(key, Node::Dir);
                stack.push(p);
            } else {
                out.insert(key, Node::File(fs::read(&p).unwrap()));
            }
        }
    }
    let key = RegPath::new(Hive::Hkcu, View::V64, format!(r"Software\uniinstaller-tests\{}", f.tag));
    (out, registry::capture(&key).unwrap())
}

fn ops_dir(f: &Fixture) -> PathBuf {
    f.env.data_dir.join("operations")
}

fn q_files(f: &Fixture, op: &Operation) -> usize {
    fs::read_dir(ops_dir(f).join(&op.id).join("q")).map(|r| r.count()).unwrap_or(0)
}

#[test]
fn uninstall_scan_apply_restore_roundtrip() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let native = op.native.as_ref().unwrap();
    assert_eq!(native.exit_code, Some(0));
    assert_eq!(op.entry_after, Some(EntryState::Gone));
    assert_eq!(op.status, OpStatus::AwaitingReview);
    assert!(!notes_dir(&f.env).join("Sandbox Notes.exe").exists(), "the native uninstaller removed the program file");

    let before = tree(&f);
    let ids = selectable(&op);
    assert!(ids.len() >= 10, "{ids:?}");
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(applied.items.iter().all(|i| i.status == ItemStatus::Removed), "{:#?}", applied.items);
    assert_eq!(applied.status, OpStatus::Completed, "{:?}", applied.status_detail);
    assert!(!notes_dir(&f.env).exists(), "the emptied install folder is removed");
    assert!(!start_menu(&f.env).join("Sandbox Soft").exists(), "the emptied Start Menu folder is removed");
    assert!(!applied.empty_dirs_removed.is_empty());
    assert!(outside_dir(&f.env).join("keep.txt").exists(), "the junction target is untouched");
    assert_eq!(fs::read(outside_dir(&f.env).join("keep.txt")).unwrap(), b"keep me");
    let v = applied.verify.as_ref().unwrap();
    assert!(!v.app_still_listed && v.reappeared.is_empty());

    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.status, OpStatus::Restored, "{:#?}", restored.items.iter().map(|i| (&i.candidate_id, i.restore, &i.restore_detail)).collect::<Vec<_>>());
    let after = tree(&f);
    assert_eq!(before.0, after.0, "files byte-identical, folders recreated, the junction is still a link");
    assert_eq!(before.1, after.1, "registry capture equal");
    assert_eq!(fs::read(outside_dir(&f.env).join("keep.txt")).unwrap(), b"keep me");
}

#[test]
fn revalidation_skips_changed_file() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let ini = notes_dir(&f.env).join("config.ini");
    fs::remove_file(&ini).unwrap();
    fs::write(&ini, b"a completely different file").unwrap();
    let applied = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    assert_eq!(item(&applied, "config.ini").status, ItemStatus::Changed);
    assert_eq!(fs::read(&ini).unwrap(), b"a completely different file", "untouched");
    assert_eq!(applied.status, OpStatus::PartiallyCompleted);
    assert_eq!(item(&applied, "resources").status, ItemStatus::Removed);
    assert_eq!(serde_json::to_value(ops::load(&f.env, &op.id).unwrap()).unwrap(), serde_json::to_value(&applied).unwrap(), "every record, refused ones included, reaches the disk");
}

#[test]
fn revalidation_skips_dir_swapped_for_junction() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let res = notes_dir(&f.env).join("resources");
    fs::remove_dir_all(&res).unwrap();
    fs::write(f.second_dir().join("precious.txt"), b"precious").unwrap();
    paths::make_junction(&res, f.second_dir()).unwrap();
    let applied = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    let it = item(&applied, "resources");
    assert!(matches!(it.status, ItemStatus::Changed | ItemStatus::Blocked), "{:?}", it.status);
    assert!(paths::is_reparse(&res).unwrap(), "the junction is untouched");
    assert_eq!(fs::read(f.second_dir().join("precious.txt")).unwrap(), b"precious");
}

#[test]
fn locked_file_reported_and_others_proceed() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let ini = notes_dir(&f.env).join("config.ini");
    let ids = selectable(&op);
    let held = fs::OpenOptions::new().read(true).share_mode(0).open(&ini).unwrap();
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    let it = item(&applied, "config.ini");
    assert!(matches!(it.status, ItemStatus::Locked | ItemStatus::AccessDenied), "{:?}", it.status);
    assert!(it.quarantine.is_none());
    assert!(ini.exists());
    assert_eq!(item(&applied, "resources").status, ItemStatus::Removed);
    assert_eq!(applied.status, OpStatus::PartiallyCompleted);
    // release the lock and retry the failed item only
    drop(held);
    let retried = ops::apply(&f.env, &op.id, &[id_ending(&op, "config.ini")]).unwrap();
    assert_eq!(item(&retried, "config.ini").status, ItemStatus::Removed);
    assert_eq!(retried.items.iter().filter(|i| i.candidate_id.ends_with("config.ini")).count(), 1, "the retry replaced the failed record");
    assert_eq!(retried.status, OpStatus::Completed, "{:?}", retried.status_detail);
}

#[test]
fn apply_twice_is_idempotent() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let ids = selectable(&op);
    let a = ops::apply(&f.env, &op.id, &ids).unwrap();
    let q = q_files(&f, &a);
    let b = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert_eq!(a.items, b.items);
    assert_eq!(q_files(&f, &b), q);
}

#[test]
fn rescan_keeps_ids_stable() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let all = selectable(&op);
    let subset: Vec<String> = all.iter().filter(|i| i.contains("logs") || i.contains("config.ini")).cloned().collect();
    assert_eq!(subset.len(), 2);
    ops::apply(&f.env, &op.id, &subset).unwrap();
    let again = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let new_ids: Vec<String> = plan(&again).candidates.iter().map(|c| c.id.clone()).collect();
    for id in &all {
        assert_eq!(new_ids.contains(id), !subset.contains(id), "{id}");
    }
    // ids are derived from targets
    for c in &plan(&again).candidates {
        assert_eq!(c.id, ops::target_key(&c.target));
    }
}

#[test]
fn restore_conflict_keeps_quarantine_copy() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let applied = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    let ini = notes_dir(&f.env).join("config.ini");
    fs::create_dir_all(ini.parent().unwrap()).unwrap();
    fs::write(&ini, b"new file made after the uninstall").unwrap();
    let restored = ops::restore(&f.env, &op.id).unwrap();
    let it = item(&restored, "config.ini");
    assert_eq!(it.restore, Some(RestoreStatus::Conflict));
    assert_eq!(fs::read(&ini).unwrap(), b"new file made after the uninstall", "never overwritten");
    assert!(it.quarantine.as_ref().unwrap().exists(), "the quarantined copy stays");
    assert_eq!(restored.status, OpStatus::PartiallyRestored);
    assert_eq!(item(&applied, "resources").status, ItemStatus::Removed);
    assert!(notes_dir(&f.env).join("resources").exists(), "the other items came back");
}

#[test]
fn restore_refuses_a_swapped_destination() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let applied = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    assert!(applied.items.iter().all(|i| i.status == ItemStatus::Removed), "{:#?}", applied.items);
    let nd = notes_dir(&f.env);
    assert!(!nd.exists(), "the emptied install folder is removed");
    let empty = f.second_dir().join("empty");
    fs::create_dir(&empty).unwrap();
    paths::make_junction(&nd, &empty).unwrap();
    let restored = ops::restore(&f.env, &op.id).unwrap();
    let mut inside = 0;
    for i in &restored.items {
        match &i.target {
            Target::Path { path, .. } if paths::is_inside(path, &nd) => {
                inside += 1;
                assert_eq!(i.restore, Some(RestoreStatus::Failed), "{i:?}");
                assert!(i.restore_detail.as_ref().unwrap().starts_with("blocked:"), "{i:?}");
                assert!(i.quarantine.as_ref().unwrap().exists(), "the payload stays in quarantine");
            }
            _ => assert_eq!(i.restore, Some(RestoreStatus::Restored), "{i:?}"),
        }
    }
    assert!(inside > 0);
    assert_eq!(fs::read_dir(&empty).unwrap().count(), 0, "nothing was moved through the junction");
}

#[test]
fn interrupted_apply_is_restorable() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let before = tree(&f);
    let applied = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    let mut o = ops::load(&f.env, &applied.id).unwrap();
    // (a) interrupted after the move: InProgress with the payload in quarantine
    let a = o.items.iter().position(|i| i.candidate_id.ends_with("config.ini")).unwrap();
    o.items[a].status = ItemStatus::InProgress;
    // (b) interrupted before the move: InProgress, the payload is not in quarantine and the original is in place
    let b = o.items.iter().position(|i| i.candidate_id.ends_with("resources")).unwrap();
    o.items[b].status = ItemStatus::InProgress;
    let (Target::Path { path, .. }, Some(q)) = (&o.items[b].target, &o.items[b].quarantine) else { panic!() };
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::rename(q, path).unwrap();
    ops::save(&f.env, &o).unwrap();
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.status, OpStatus::Restored, "{:#?}", restored.items.iter().map(|i| (&i.candidate_id, i.restore, &i.restore_detail)).collect::<Vec<_>>());
    assert_eq!(item(&restored, "resources").restore_detail.as_deref(), Some("was not moved"));
    assert_eq!(before.0, tree(&f).0);
}

/// A plain success rides on the next save: an apply that dies after the registry, service and task actions leaves their records
/// `InProgress` (the journal was saved first) and the next apply closes them without acting twice.
#[test]
fn apply_that_dies_midway_is_finished_by_the_next_one() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let before = tree(&f);
    let q = ops_dir(&f).join(&op.id).join("q");
    fs::write(&q, b"in the way").unwrap(); // the first path item cannot create its quarantine folder: apply returns an error
    assert!(ops::apply(&f.env, &op.id, &selectable(&op)).is_err());
    let mid = ops::load(&f.env, &op.id).unwrap();
    let journalled: Vec<_> = mid.items.iter().filter(|i| i.reg_backup.is_some()).collect();
    assert!(!journalled.is_empty(), "the registry, service and task items were journalled and acted on");
    assert!(journalled.iter().all(|i| matches!(i.status, ItemStatus::InProgress | ItemStatus::Removed)), "{journalled:#?}");
    fs::remove_file(&q).unwrap();
    let done = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Removed), "{:#?}", done.items);
    assert_eq!(done.status, OpStatus::Completed, "{:?}", done.status_detail);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.status, OpStatus::Restored);
    let after = tree(&f);
    assert_eq!((before.0, before.1), (after.0, after.1));
}

#[test]
fn restore_item_with_payload_regardless_of_status() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    let mut o = ops::load(&f.env, &op.id).unwrap();
    let i = o.items.iter().position(|i| i.candidate_id.ends_with("config.ini")).unwrap();
    o.items[i].status = ItemStatus::Locked;
    ops::save(&f.env, &o).unwrap();
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(item(&restored, "config.ini").restore, Some(RestoreStatus::Restored));
    assert!(notes_dir(&f.env).join("config.ini").exists());
}

#[test]
fn restore_validates_quarantine_and_target() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    let mut o = ops::load(&f.env, &op.id).unwrap();
    // (a) quarantine rewritten to a folder outside this operation
    let evil = f.second_dir().join("evil_payload");
    fs::write(&evil, b"evil").unwrap();
    let a = o.items.iter().position(|i| i.candidate_id.ends_with("config.ini")).unwrap();
    o.items[a].quarantine = Some(evil.clone());
    // (b) target rewritten into the sandbox Documents folder
    let b = o.items.iter().position(|i| i.candidate_id.ends_with("logs")).unwrap();
    let docs_target = documents(&f.env).join("x");
    let payload_b = o.items[b].quarantine.clone().unwrap();
    o.items[b].target = Target::Path { path: docs_target.clone(), kind: PathKind::Dir };
    ops::save(&f.env, &o).unwrap();
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.items[a].restore, Some(RestoreStatus::Failed));
    assert_eq!(restored.items[b].restore, Some(RestoreStatus::Failed));
    assert!(restored.items[a].restore_detail.as_ref().unwrap().starts_with("blocked"));
    assert!(restored.items[b].restore_detail.as_ref().unwrap().starts_with("blocked"));
    assert_eq!(fs::read(&evil).unwrap(), b"evil", "the outside payload was not moved");
    assert!(!notes_dir(&f.env).join("config.ini").exists());
    assert!(!docs_target.exists(), "nothing was written to Documents");
    assert!(payload_b.exists(), "the payload stays in quarantine");
}

#[test]
fn still_installed_blocks_scan() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, "HKCU64:SandboxSharedTool", false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    assert_eq!(op.entry_after, Some(EntryState::Present));
    assert_eq!(op.status, OpStatus::Failed);
    assert_eq!(op.status_detail.as_deref(), Some("program still installed"));
    let err = ops::scan_leftovers(&f.env, &op.id).unwrap_err();
    assert!(err.0.contains("still installed"), "{err}");
}

#[test]
fn orphan_entry_offered_after_batch_uninstaller() {
    let f = Fixture::new();
    let op = uninstalled(&f, "HKCU64:SandboxOrphan");
    assert_eq!(op.entry_after, Some(EntryState::Orphaned));
    let key = plan(&op).candidates.iter().find(|c| c.group == Group::Registry && c.id.contains("sandboxorphan")).expect("own key offered");
    assert_eq!((key.score, key.tier, key.selected), (140, Tier::Safe, true), "{:?}", key.evidence);
    let applied = ops::apply(&f.env, &op.id, std::slice::from_ref(&key.id)).unwrap();
    assert_eq!(item(&applied, "sandboxorphan").status, ItemStatus::Removed);
    assert!(!registry::exists(&f.env.uninstall_roots[0].child("SandboxOrphan")));
    assert_eq!(applied.status, OpStatus::Completed, "{:?}", applied.status_detail);
    // and it can be put back
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.status, OpStatus::Restored);
    assert!(registry::exists(&f.env.uninstall_roots[0].child("SandboxOrphan")));
}

#[test]
fn tampered_plan_outside_zone_is_blocked() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let key = RegPath::new(Hive::Hkcu, View::V64, format!(r"Software\uniinstaller-tests\{}\Outside\X", f.tag));
    registry::create(&key, winreg::enums::KEY_ALL_ACCESS).unwrap();
    let file = f.second_dir().join("outside.txt");
    fs::write(&file, b"outside").unwrap();
    let mut o = ops::load(&f.env, &op.id).unwrap();
    let p = o.plan.as_mut().unwrap();
    let k = p.candidates.iter().position(|c| c.group == Group::Registry).unwrap();
    let fi = p.candidates.iter().position(|c| c.group == Group::ProgramFiles).unwrap();
    p.candidates[k].target = Target::RegKey { key: key.clone() };
    p.candidates[k].id = ops::target_key(&p.candidates[k].target);
    p.candidates[fi].target = Target::Path { path: file.clone(), kind: PathKind::File };
    p.candidates[fi].id = ops::target_key(&p.candidates[fi].target);
    let ids = [p.candidates[k].id.clone(), p.candidates[fi].id.clone()];
    ops::save(&f.env, &o).unwrap();
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert_eq!(applied.items.len(), 2);
    assert!(applied.items.iter().all(|i| i.status == ItemStatus::Blocked), "{:#?}", applied.items);
    assert!(registry::exists(&key));
    assert_eq!(fs::read(&file).unwrap(), b"outside");
}

#[test]
fn tampered_plan_into_other_profile_is_blocked() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let bob = f.root.join(r"users\bob\AppData\Roaming\Sandbox Soft\Sandbox Notes");
    fs::create_dir_all(&bob).unwrap();
    fs::write(bob.join("settings.json"), b"bob").unwrap();
    let mut o = ops::load(&f.env, &op.id).unwrap();
    let p = o.plan.as_mut().unwrap();
    let fi = p.candidates.iter().position(|c| c.group == Group::ProgramFiles).unwrap();
    p.candidates[fi].target = Target::Path { path: bob.clone(), kind: PathKind::Dir };
    p.candidates[fi].id = ops::target_key(&p.candidates[fi].target);
    let id = p.candidates[fi].id.clone();
    ops::save(&f.env, &o).unwrap();
    // the folder is another user's profile only for an env built after it exists (protected trees are read at the start)
    let env = uni_core::env::Env::sandbox(&f.root, &f.tag);
    let applied = ops::apply(&env, &op.id, std::slice::from_ref(&id)).unwrap();
    let rec = item(&applied, &id);
    assert_eq!(rec.status, ItemStatus::Blocked, "{rec:?}");
    assert!(rec.detail.as_deref().unwrap().starts_with("ProtectedPath"), "{rec:?}");
    assert_eq!(fs::read(bob.join("settings.json")).unwrap(), b"bob");
}

#[test]
fn concurrent_apply_keeps_all_records() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let ids = selectable(&op);
    std::thread::scope(|s| {
        let h: Vec<_> = (0..2).map(|_| s.spawn(|| ops::apply(&f.env, &op.id, &ids).unwrap())).collect();
        for t in h {
            t.join().unwrap();
        }
    });
    let o = ops::load(&f.env, &op.id).unwrap();
    assert_eq!(o.items.len(), ids.len());
    for id in &ids {
        let recs: Vec<_> = o.items.iter().filter(|i| &i.candidate_id == id).collect();
        assert_eq!(recs.len(), 1, "{id}");
        assert_eq!(recs[0].status, ItemStatus::Removed);
        if matches!(recs[0].target, Target::Path { .. }) {
            assert!(recs[0].quarantine.as_ref().unwrap().exists());
        }
    }
}

#[test]
fn broken_manifest_listed_in_history() {
    let f = Fixture::new();
    let bad = ops_dir(&f).join("op-5");
    fs::create_dir_all(&bad).unwrap();
    fs::write(bad.join("manifest.json"), b"{ not json").unwrap();
    let h = ops::history(&f.env).unwrap();
    assert!(h.iter().any(|e| matches!(e, HistoryEntry::Broken { id, .. } if id == "op-5")), "{h:?}");
}

#[test]
fn export_report_writes_sanitized_file() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    let path = ops::export_report(&f.env, &op.id).unwrap();
    assert!(paths::is_inside(&path, &f.env.data_dir));
    assert_eq!(path.file_name().unwrap().to_string_lossy(), format!("{}.json", op.id));
    let text = fs::read_to_string(&path).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(v["items"].as_array().unwrap().iter().all(|i| i["regBackup"].is_null()));
    assert!(!text.contains("\"node\""), "registry payloads are stripped");
    assert!(ops::export_report(&f.env, r"..\x").is_err());
}

#[test]
fn export_list_writes_into_reports() {
    let f = Fixture::new();
    let csv = ops::export_list(&f.env, "csv", "a;b\r\n").unwrap();
    assert!(paths::is_inside(&csv, &f.env.data_dir.join("reports")));
    assert_eq!(fs::read(&csv).unwrap(), b"\xEF\xBB\xBFa;b\r\n", "a CSV starts with the UTF-8 BOM");
    let html = ops::export_list(&f.env, "html", "<p>x</p>").unwrap();
    assert_eq!(fs::read_to_string(&html).unwrap(), "<p>x</p>");
    assert!(html.to_string_lossy().ends_with(".html"));
    for bad in ["json", r"..\x", r"csv\..", ""] {
        assert!(ops::export_list(&f.env, bad, "x").is_err(), "{bad}");
    }
}

/// An apply is bound to the plan the user saw: a rescan makes a newer plan, the old `plan_ms` is refused and changes nothing.
#[test]
fn apply_seen_binds_the_plan() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let first = plan(&op).created_ms;
    let rescanned = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let second = plan(&rescanned).created_ms;
    assert!(second > first, "a rescan always makes a strictly newer plan: {first} then {second}");
    let ids = selectable(&rescanned);
    let before = tree(&f);

    let e = ops::apply_seen(&f.env, &op.id, first, &ids).unwrap_err();
    assert_eq!(e.0, ops::PLAN_CHANGED);
    assert!(ops::load(&f.env, &op.id).unwrap().items.is_empty(), "a refused apply records nothing");
    assert_eq!(tree(&f), before, "and touches nothing");
    assert_eq!(ops::apply_seen(&f.env, &op.id, second + 1, &ids).unwrap_err().0, ops::PLAN_CHANGED, "a plan that was never shown");

    let applied = ops::apply_seen(&f.env, &op.id, second, &ids).unwrap();
    assert!(!applied.items.is_empty() && applied.items.iter().all(|i| i.status == ItemStatus::Removed), "{:#?}", applied.items);
    // Replaying the same apply touches no final item.
    let stamps: Vec<(String, u64)> = applied.items.iter().map(|i| (i.candidate_id.clone(), i.at_ms)).collect();
    std::thread::sleep(Duration::from_millis(5));
    let again = ops::apply_seen(&f.env, &op.id, second, &ids).unwrap();
    assert_eq!(again.items.iter().map(|i| (i.candidate_id.clone(), i.at_ms)).collect::<Vec<_>>(), stamps);
    assert!(again.items.iter().all(|i| i.status == ItemStatus::Removed));
}

/// A report of an operation loaded from another store (the protected one) is written into the reader's own `reports\`.
#[test]
fn export_op_from_another_store() {
    let own = Fixture::new();
    let other = Fixture::new();
    let op = uninstalled(&other, NOTES);
    ops::apply(&other.env, &op.id, &selectable(&op)).unwrap();
    let loaded = ops::load(&other.env, &op.id).unwrap();
    assert!(!ops::exists(&own.env, &op.id) && ops::exists(&other.env, &op.id));
    let path = ops::export_op(&own.env, loaded).unwrap();
    assert!(paths::is_inside(&path, &own.env.data_dir.join("reports")), "{}", path.display());
    assert_eq!(path.file_name().unwrap().to_string_lossy(), format!("{}.json", op.id));
    assert!(!other.env.data_dir.join("reports").exists(), "nothing is written into the store it was read from");
    let text = fs::read_to_string(&path).unwrap();
    assert!(!text.contains("\"node\""), "registry payloads are stripped");
    assert!(!ops::exists(&own.env, r"..\x") && !ops::exists(&own.env, "op-1"));
}

/// A native run reported from elsewhere (`run_launch` here, `record_native` for the manifest) leaves the operation exactly as `run_native` does.
#[test]
fn record_native_matches_run_native() {
    let (a, b) = (Fixture::new(), Fixture::new());
    let via_native = {
        let op = ops::begin(&a.env, NOTES, false).unwrap();
        ops::run_native(&a.env, &op.id, &opts()).unwrap()
    };
    let op = ops::begin(&b.env, NOTES, false).unwrap();
    let run = ops::run_launch(&b.env, &op.launch, &opts()).unwrap();
    assert!(run.launch_error.is_none(), "{run:?}");
    let recorded = ops::record_native(&b.env, &op.id, run).unwrap();
    assert_eq!(recorded.status, via_native.status);
    assert_eq!(recorded.status_detail, via_native.status_detail);
    assert_eq!(recorded.entry_after, via_native.entry_after);
    assert_eq!(recorded.entry_after, Some(EntryState::Gone), "the entry state is looked at live");
    assert_eq!(recorded.continue_after_reboot, via_native.continue_after_reboot);
    assert_eq!(recorded.native.as_ref().unwrap().exit_code, via_native.native.as_ref().unwrap().exit_code);
    assert_eq!(ops::load(&b.env, &op.id).unwrap().status, recorded.status, "and it is saved");
    // once only
    let again = ops::record_native(&b.env, &op.id, NativeRun::default()).unwrap_err();
    assert!(again.0.contains("already run"), "{again}");
    // no uninstaller chosen: nothing to run, nothing to record
    let empty = Launch { raw: String::new(), exe: PathBuf::new(), args: String::new(), argv: vec![], msi_product: None, package_full_name: None, launcher: None, ..Default::default() };
    assert!(ops::run_launch(&b.env, &empty, &opts()).unwrap_err().0.contains("no uninstaller"));
    let mut blank = ops::begin(&b.env, "HKCU64:SandboxSuite", false).unwrap();
    blank.launch = empty;
    ops::save(&b.env, &blank).unwrap();
    assert!(ops::record_native(&b.env, &blank.id, NativeRun::default()).unwrap_err().0.contains("no uninstaller"));
    assert!(ops::record_native(&b.env, r"..\x", NativeRun::default()).is_err());
}

#[test]
fn history_lists_newest_first() {
    let f = Fixture::new();
    let a = ops::begin(&f.env, NOTES, false).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    let b = ops::begin(&f.env, "HKCU64:SandboxSuite", false).unwrap();
    let h = ops::history(&f.env).unwrap();
    let ids: Vec<&str> = h.iter().filter_map(|e| if let HistoryEntry::Ok { op } = e { Some(op.id.as_str()) } else { None }).collect();
    assert_eq!(ids, [b.id.as_str(), a.id.as_str()]);
}

/// A History row carries exactly what the full operation says about the fields it shows.
#[test]
fn history_summary_matches_the_operation() {
    let f = Fixture::new();
    let begun = ops::begin(&f.env, "HKCU64:SandboxSuite", false).unwrap();
    let mut o = ops::load(&f.env, &begun.id).unwrap();
    o.continue_after_reboot = Some(1);
    ops::save(&f.env, &o).unwrap();
    let applied = uninstalled(&f, NOTES);
    ops::apply(&f.env, &applied.id, &selectable(&applied)).unwrap();
    let forced = ops::begin_forced(&f.env, &uni_core::sandbox::portable_dir(&f.env).join("portable.exe"), "Sandbox Portable", None, None).unwrap();
    let rows: Vec<OpSummary> = ops::history(&f.env).unwrap().into_iter().filter_map(|e| if let HistoryEntry::Ok { op } = e { Some(op) } else { None }).collect();
    assert_eq!(rows.len(), 3);
    for s in &rows {
        let o = ops::load(&f.env, &s.id).unwrap();
        assert_eq!(s.created_ms, o.created_ms);
        assert_eq!(s.app_name, o.app.display_name);
        assert_eq!(s.status, o.status);
        assert_eq!(s.item_count, o.items.len());
        assert_eq!(s.forced, o.forced.is_some());
        assert_eq!(s.continue_after_reboot, o.continue_after_reboot);
        assert!(!s.protected);
        assert_eq!(s.backup_bytes, ops::backup_bytes(&o));
        assert_eq!(s.has_backup, ops::has_backup(&o));
        assert_eq!(s.backup_deleted, o.backup_deleted);
    }
    let by = |id: &str| rows.iter().find(|s| s.id == id).unwrap();
    assert_eq!(by(&begun.id).continue_after_reboot, Some(1));
    assert!(by(&forced.id).forced);
    assert!(by(&applied.id).item_count > 0);
    assert!(by(&applied.id).backup_bytes > 0, "the applied operation holds a backup");
}

/// The restart banner loads only the marked operations, in full, and a broken manifest does not fail it.
#[test]
fn reboot_continuations_load_only_marked_operations() {
    let f = Fixture::new();
    let a = ops::begin(&f.env, NOTES, false).unwrap();
    let _b = ops::begin(&f.env, "HKCU64:SandboxSuite", false).unwrap();
    let mut o = ops::load(&f.env, &a.id).unwrap();
    o.continue_after_reboot = Some(1);
    ops::save(&f.env, &o).unwrap();
    let broken = ops_dir(&f).join("op-5");
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join("manifest.json"), "{ not json").unwrap();
    let got = ops::reboot_continuations(&f.env).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, a.id);
    assert_eq!(got[0].launch, a.launch, "the whole operation, not a summary");
}

#[cfg(debug_assertions)]
#[test]
fn debug_guard_refuses_system_env() {
    // Env::system() is only constructed, never used for anything but the refused calls: the guard fires first.
    let env = uni_core::env::Env::system().unwrap();
    let e = ops::begin(&env, "nonexistent", false).unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
    let e = ops::apply(&env, "op-1", &[]).unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
    let e = ops::restore(&env, "op-1").unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
    let e = ops::restore_items(&env, "op-1", &[]).unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
    let e = ops::purge(&env, "op-1").unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
    // now = 0 on purpose: even a broken guard would find nothing old on the real system
    let e = ops::retention(&env, None, 0).unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
    // the settings write is guarded too: no agent or `tauri dev` can shorten the owner's real retention
    let e = uni_core::settings::set(&env, 0, false, 365, true).unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
    let e = ops::run_native(&env, "op-1", &opts()).unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
    let e = ops::close_and_retry(&env, "op-1", &[]).unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
    let e = ops::begin_forced(&env, std::path::Path::new(r"C:\x"), "X", None, None).unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
    let e = uni_core::batch::create(&env, &[], false, false).unwrap_err();
    assert!(e.0.contains("sandbox"), "{e}");
}


fn set(key: &RegPath, name: &str, value: &str) {
    registry::set_string(&registry::create(key, winreg::enums::KEY_ALL_ACCESS).unwrap(), name, value, false).unwrap();
}

/// A block that only appears after the scan (another app is installed in between) is enforced at apply.
#[test]
fn apply_recomputes_shared_blocks() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let key_id = plan(&op).candidates.iter().find(|c| c.id.starts_with("key:") && c.id.ends_with(r"sandbox soft\sandbox notes")).expect("settings key offered").id.clone();
    let lnk = desktop(&f.env).join("Sandbox Notes.lnk");
    let lnk_id = id_ending(&op, r"desktop\sandbox notes.lnk");
    let sw = f.env.software_roots[0].child("Sandbox Soft").child("Sandbox Notes");
    // Two programs appear after the scan: one uses the link's target as its icon, one derives the offered Software key.
    let helper = f.env.uninstall_roots[0].child("SandboxHelper");
    set(&helper, "DisplayName", "Sandbox Helper");
    set(&helper, "DisplayIcon", &notes_dir(&f.env).join("Sandbox Notes.exe").to_string_lossy());
    let second = f.env.uninstall_roots[0].child("SandboxNotes2");
    set(&second, "DisplayName", "Sandbox Notes 2");
    set(&second, "Publisher", "Sandbox Soft");
    let applied = ops::apply(&f.env, &op.id, &[key_id.clone(), lnk_id.clone()]).unwrap();
    for id in [&key_id, &lnk_id] {
        let it = applied.items.iter().find(|i| &i.candidate_id == id).unwrap();
        assert_eq!(it.status, ItemStatus::Blocked, "{id}: {:?}", it.detail);
        assert!(it.detail.as_deref().unwrap_or("").starts_with("SharedWithOtherApp"), "{id}: {:?}", it.detail);
    }
    assert!(registry::exists(&sw));
    assert!(lnk.exists());
}

/// A hidden program that appears after the scan blocks the link at apply, like a visible one.
#[test]
fn apply_sees_hidden_apps() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let lnk = desktop(&f.env).join("Sandbox Notes.lnk");
    let lnk_id = id_ending(&op, r"desktop\sandbox notes.lnk");
    let helper = f.env.uninstall_roots[0].child("SandboxHelper");
    set(&helper, "DisplayName", "Sandbox Helper");
    set(&helper, "DisplayIcon", &notes_dir(&f.env).join("Sandbox Notes.exe").to_string_lossy());
    set_dword(&helper, "SystemComponent", 1);
    let applied = ops::apply(&f.env, &op.id, std::slice::from_ref(&lnk_id)).unwrap();
    let it = applied.items.iter().find(|i| i.candidate_id == lnk_id).unwrap();
    assert_eq!(it.status, ItemStatus::Blocked, "{:?}", it.detail);
    assert!(it.detail.as_deref().unwrap_or("").starts_with("SharedWithOtherApp"), "{:?}", it.detail);
    assert!(lnk.exists());
}

/// Another program's Uninstall entry is never offered, even when a plan names it and the identity matches.
#[test]
fn other_apps_uninstall_entry_is_shared() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let key = f.env.uninstall_roots[0].child("SandboxBroken");
    assert!(registry::exists(&key));
    let mut o = ops::load(&f.env, &op.id).unwrap();
    let p = o.plan.as_mut().unwrap();
    let k = p.candidates.iter().position(|c| c.group == Group::Registry).unwrap();
    p.candidates[k].target = Target::RegKey { key: key.clone() };
    p.candidates[k].id = ops::target_key(&p.candidates[k].target);
    p.candidates[k].ident = Ident::Key { node: registry::capture(&key).unwrap() };
    let id = p.candidates[k].id.clone();
    ops::save(&f.env, &o).unwrap();
    let applied = ops::apply(&f.env, &op.id, &[id]).unwrap();
    let it = &applied.items[0];
    assert_eq!(it.status, ItemStatus::Blocked, "{:?}", it.detail);
    assert!(it.detail.as_deref().unwrap_or("").starts_with("SharedWithOtherApp"), "{:?}", it.detail);
    assert!(registry::exists(&key));
}

fn sz(name: &str, text: &str) -> RegVal {
    RegVal { name: name.into(), kind: 1, data: text.encode_utf16().chain(std::iter::once(0)).flat_map(|c| c.to_le_bytes()).collect() }
}

/// Adds a revert candidate to the stored plan, as a trace would offer it; returns its id.
fn add_revert(f: &Fixture, op: &Operation, key: &RegPath, name: &str, previous: RegVal) -> String {
    let live = registry::read_value(key, name).unwrap();
    let target = Target::RegRevert { key: key.clone(), name: name.into(), previous };
    let id = ops::target_key(&target);
    let mut o = ops::load(&f.env, &op.id).unwrap();
    let c = Candidate { id: id.clone(), group: Group::Revert, target, size: 0, evidence: vec![], blocks: vec![], score: 50, tier: Tier::Review, selected: false, ident: Ident::Value { val: live }, together: None, needs_rights: false, no_copy: false, volume: None };
    o.plan.as_mut().unwrap().candidates.push(c);
    ops::save(&f.env, &o).unwrap();
    id
}

fn record<'a>(op: &'a Operation, id: &str) -> &'a ItemRecord {
    op.items.iter().find(|i| i.candidate_id == id).unwrap_or_else(|| panic!("no item {id}"))
}

#[test]
fn revert_item_apply_and_undo() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let run = f.env.run_roots[0].clone();
    let original = registry::read_value(&run, "SandboxNotes").unwrap();
    let id = add_revert(&f, &op, &run, "SandboxNotes", sz("SandboxNotes", "old"));
    // A shape the product never reverts: another app's Uninstall entry.
    let un = f.env.uninstall_roots[0].child("SandboxSuite");
    let suite_name = registry::read_value(&un, "DisplayName").unwrap();
    let blocked = add_revert(&f, &op, &un, "DisplayName", sz("DisplayName", "x"));

    let applied = ops::apply(&f.env, &op.id, &[blocked.clone(), id.clone()]).unwrap();
    assert_eq!(record(&applied, &id).status, ItemStatus::Reverted, "{:?}", record(&applied, &id).detail);
    assert_eq!(record(&applied, &blocked).status, ItemStatus::Blocked);
    assert!(record(&applied, &blocked).detail.as_deref().unwrap_or("").starts_with("ProtectedRegistry"), "{:?}", record(&applied, &blocked).detail);
    assert_eq!(registry::read_value(&run, "SandboxNotes").unwrap(), sz("SandboxNotes", "old"));
    assert_eq!(registry::read_value(&un, "DisplayName").unwrap(), suite_name, "the blocked value is untouched");
    assert_eq!(applied.status, OpStatus::PartiallyCompleted, "{:?}", applied.status_detail);
    assert_eq!(record(&applied, &id).reg_backup, Some(Ident::Value { val: original.clone() }), "the current value is backed up first");

    // Exports never carry the previous value.
    let report = fs::read_to_string(ops::export_report(&f.env, &op.id).unwrap()).unwrap();
    let v: serde_json::Value = serde_json::from_str(&report).unwrap();
    let items = v["items"].as_array().unwrap().iter().map(|i| &i["target"]);
    let cands = v["plan"]["candidates"].as_array().unwrap().iter().map(|c| &c["target"]);
    let reverts: Vec<&serde_json::Value> = items.chain(cands).filter(|t| t["type"] == "regRevert").collect();
    assert_eq!(reverts.len(), 4, "two items and two candidates");
    assert!(reverts.iter().all(|t| t["previous"]["data"].as_array().unwrap().is_empty()), "{reverts:?}");
    let plan_json = fs::read_to_string(ops::export_plan(&f.env, applied.plan.as_ref().unwrap()).unwrap()).unwrap();
    let pv: serde_json::Value = serde_json::from_str(&plan_json).unwrap();
    let pc: Vec<_> = pv["candidates"].as_array().unwrap().iter().filter(|c| c["target"]["type"] == "regRevert").collect();
    assert_eq!(pc.len(), 2);
    assert!(pc.iter().all(|c| c["target"]["previous"]["data"].as_array().unwrap().is_empty()));

    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(record(&restored, &id).restore, Some(RestoreStatus::Restored), "{:?}", record(&restored, &id).restore_detail);
    assert_eq!(registry::read_value(&run, "SandboxNotes").unwrap(), original, "exactly the original value");
    assert_eq!(restored.status, OpStatus::Restored);
}

#[test]
fn revert_of_a_vanished_value_is_changed_not_written() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let run = f.env.run_roots[0].clone();
    let id = add_revert(&f, &op, &run, "SandboxNotes", sz("SandboxNotes", "old"));
    registry::delete_value(&run, "SandboxNotes").unwrap();
    let applied = ops::apply(&f.env, &op.id, std::slice::from_ref(&id)).unwrap();
    let it = record(&applied, &id);
    assert_eq!(it.status, ItemStatus::Changed);
    assert!(it.detail.as_deref().unwrap().contains("no longer exists"), "{:?}", it.detail);
    assert!(registry::read_value(&run, "SandboxNotes").is_err(), "the previous value was not written into a missing value");
    assert_eq!(applied.status, OpStatus::Failed);
}

/// A reverted value, then `disturb`, then restore: the restore must refuse and keep what it finds.
fn reverted_then(disturb: impl Fn(&RegPath)) -> (Fixture, Operation, String) {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let run = f.env.run_roots[0].clone();
    let id = add_revert(&f, &op, &run, "SandboxNotes", sz("SandboxNotes", "old"));
    let applied = ops::apply(&f.env, &op.id, std::slice::from_ref(&id)).unwrap();
    assert_eq!(record(&applied, &id).status, ItemStatus::Reverted);
    disturb(&run);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    (f, restored, id)
}

#[test]
fn revert_undo_conflicts() {
    let (f, restored, id) = reverted_then(|run| set(run, "SandboxNotes", "later"));
    assert_eq!(record(&restored, &id).restore, Some(RestoreStatus::Conflict));
    assert_eq!(registry::read_value(&f.env.run_roots[0], "SandboxNotes").unwrap(), sz("SandboxNotes", "later"), "a later change is kept");
    assert_eq!(restored.status, OpStatus::PartiallyRestored);

    let (f, restored, id) = reverted_then(|run| registry::delete_value(run, "SandboxNotes").unwrap());
    assert_eq!(record(&restored, &id).restore, Some(RestoreStatus::Conflict));
    assert!(record(&restored, &id).restore_detail.as_deref().unwrap().contains("not recreated"));
    assert!(registry::read_value(&f.env.run_roots[0], "SandboxNotes").is_err(), "a deleted value is not recreated");
    assert_eq!(restored.status, OpStatus::PartiallyRestored);

    let (f, restored, id) = reverted_then(|run| registry::delete_key(run).unwrap());
    assert_eq!(record(&restored, &id).restore, Some(RestoreStatus::Conflict));
    assert!(!registry::exists(&f.env.run_roots[0]), "a deleted key is not recreated");
    assert_eq!(restored.status, OpStatus::PartiallyRestored);
}

/// A manifest written by 0.1.1 (schema 1, no `trace` anywhere), kept as a template: the old format keeps loading and restoring.
#[test]
fn stage1_manifest_loads_and_restores() {
    let f = Fixture::new();
    let esc = |s: &str| s.replace('\\', "\\\\");
    let root = f.root.to_string_lossy().to_string();
    let text = include_str!("fixtures/manifest-0.1.1.json").replace("{ROOT_LC}", &esc(&root.to_lowercase())).replace("{ROOT}", &esc(&root)).replace("{TAG}", &f.tag);
    let dir = ops_dir(&f).join("op-1");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("manifest.json"), &text).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["schema"], 1);
    assert!(!text.contains("\"trace\""), "no trace field in the old format");
    let items = v["items"].as_array().unwrap();
    let cfg = items.iter().find(|i| i["candidateId"].as_str().unwrap().ends_with("config.ini")).unwrap();
    let run_item = items.iter().find(|i| i["candidateId"].as_str().unwrap().contains("run|sandboxnotes")).unwrap();
    // The state after that apply: config.ini in quarantine, the Run value gone.
    let q = PathBuf::from(cfg["quarantine"].as_str().unwrap());
    fs::create_dir_all(q.parent().unwrap()).unwrap();
    fs::rename(notes_dir(&f.env).join("config.ini"), &q).unwrap();
    let run = f.env.run_roots[0].clone();
    registry::delete_value(&run, "SandboxNotes").unwrap();

    let op = ops::load(&f.env, "op-1").unwrap();
    assert_eq!(op.schema, 1);
    assert!(op.plan.as_ref().unwrap().trace.is_none());
    assert!(op.app.hidden.is_none(), "the old format has no hidden mark");
    assert!(op.forced.is_none(), "the old format has no forced mark");
    assert!(op.continue_after_reboot.is_none(), "the old format has no restart marker");
    assert!(op.restore_point.is_none(), "the old format has no restore point");
    assert!(op.backup_deleted.is_none() && op.items.iter().all(|i| i.size.is_none()), "the old format has no backup mark and no sizes");
    assert!(matches!(&ops::history(&f.env).unwrap()[0], HistoryEntry::Ok { op } if op.id == "op-1"));
    // per item: the Run value alone first, then the rest (an old record has no `restoreMs`, `size` or `backupDeleted`)
    let run_rec = op.items.iter().find(|i| i.candidate_id.contains("run|sandboxnotes")).unwrap();
    let one = ops::restore_items(&f.env, "op-1", &[SeenItem { id: run_rec.candidate_id.clone(), at_ms: run_rec.at_ms }]).unwrap();
    assert_eq!((one.status, one.status_detail.as_deref()), (OpStatus::PartiallyRestored, Some(ops::SOME_RESTORED)));
    assert!(!notes_dir(&f.env).join("config.ini").exists());
    let restored = ops::restore(&f.env, "op-1").unwrap();
    assert_eq!(restored.status, OpStatus::Restored, "{:#?}", restored.items.iter().map(|i| (&i.candidate_id, i.restore, &i.restore_detail)).collect::<Vec<_>>());
    assert_eq!(fs::read(notes_dir(&f.env).join("config.ini")).unwrap(), b"[x]\n");
    let bytes: Vec<u8> = run_item["regBackup"]["val"]["data"].as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect();
    assert_eq!(registry::read_value(&run, "SandboxNotes").unwrap().data, bytes, "the Run value is exactly the backed-up one");
    // an old record can have its backup deleted too, and is then closed
    let purged = ops::purge(&f.env, "op-1").unwrap();
    assert!(!ops::has_backup(&purged));
    assert_eq!(ops::restore(&f.env, "op-1").unwrap_err().0, ops::PURGED);
}

#[test]
fn newer_manifest_schema_is_refused() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let mut o = ops::load(&f.env, &op.id).unwrap();
    assert_eq!(o.schema, SCHEMA, "a registry program keeps the old schema");
    // Schema 3 belongs to manager-only manifests and 4 to provision operations (docs/provisioned.md): both are readable; 5 is from a newer version.
    o.schema = uni_core::model::MANAGER_SCHEMA;
    ops::save(&f.env, &o).unwrap();
    ops::load(&f.env, &op.id).unwrap();
    o.schema = uni_core::model::PROVISION_SCHEMA;
    ops::save(&f.env, &o).unwrap();
    ops::load(&f.env, &op.id).unwrap();
    o.schema = uni_core::model::VOLUME_SCHEMA;
    ops::save(&f.env, &o).unwrap();
    ops::load(&f.env, &op.id).unwrap();
    o.schema = uni_core::model::VOLUME_SCHEMA + 1;
    ops::save(&f.env, &o).unwrap();
    let e = ops::load(&f.env, &op.id).unwrap_err();
    assert!(e.0.contains("newer version"), "{e}");
    assert!(matches!(&ops::history(&f.env).unwrap()[0], HistoryEntry::Broken { .. }), "listed as Broken, not hidden");
}

fn set_dword(key: &RegPath, name: &str, value: u32) {
    registry::set_dword(&registry::create(key, winreg::enums::KEY_ALL_ACCESS).unwrap(), name, value).unwrap();
}

/// What a plan says about each candidate, with the fixture's own root and tag masked, so two fixtures can be compared.
fn shape(f: &Fixture, op: &Operation) -> Vec<(String, Tier, i32, bool, Vec<String>)> {
    let root = paths::norm(&f.root);
    let mut v: Vec<_> = plan(op)
        .candidates
        .iter()
        .map(|c| {
            let mut b: Vec<String> = c.blocks.iter().map(|b| format!("{:?}", b.code)).collect();
            b.sort();
            (c.id.replace(&root, "<root>").replace(&f.tag, "<tag>"), c.tier, c.score, c.selected, b)
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// A hidden entry is uninstalled only with the explicit confirmation, and then it is the normal flow.
#[test]
fn hidden_program_roundtrip() {
    let f = Fixture::new();
    for root in &f.env.uninstall_roots[..2] {
        set_dword(&root.child("SandboxNotes"), "SystemComponent", 1);
    }
    let e = ops::begin(&f.env, NOTES, false).unwrap_err();
    assert!(e.0.contains("hidden"), "{e}");
    assert!(ops::history(&f.env).unwrap().is_empty(), "a refused begin leaves no record");

    let op = ops::begin(&f.env, NOTES, true).unwrap();
    assert_eq!(op.app.hidden, Some(HiddenReason::SystemComponent));
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert_eq!(op.entry_after, Some(EntryState::Gone));
    let ids = selectable(&op);
    assert!(ids.len() >= 10, "{ids:?}");

    let before = tree(&f);
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert_eq!(applied.status, OpStatus::Completed, "{:?}", applied.status_detail);
    assert!(!applied.verify.as_ref().unwrap().app_still_listed);
    assert_eq!(ops::load(&f.env, &op.id).unwrap().app.hidden, Some(HiddenReason::SystemComponent));
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.status, OpStatus::Restored);
    assert!(tree(&f) == before, "restore brings back exactly what was removed");

    let g = Fixture::new();
    let visible = uninstalled(&g, NOTES);
    assert_eq!(shape(&f, &op), shape(&g, &visible), "a hidden program gets the same plan as a visible one");
}

/// A program Settings gives no remove button (`NoRemove`) is a hidden kind: `begin` needs the confirmation, and the kind survives the manifest round trip.
#[test]
fn no_remove_program_is_a_hidden_kind() {
    let f = Fixture::new();
    for root in &f.env.uninstall_roots[..2] {
        set_dword(&root.child("SandboxNotes"), "NoRemove", 1);
    }
    let e = ops::begin(&f.env, NOTES, false).unwrap_err();
    assert!(e.0.contains("hidden"), "{e}");
    let op = ops::begin(&f.env, NOTES, true).unwrap();
    assert_eq!(op.app.hidden, Some(HiddenReason::NoRemove));
    let back = ops::load(&f.env, &op.id).unwrap();
    assert_eq!(back.app.hidden, Some(HiddenReason::NoRemove));
    assert!(String::from_utf8(fs::read(ops_dir(&f).join(&op.id).join("manifest.json")).unwrap()).unwrap().contains("noRemove"), "stored as noRemove");
}

/// A search is the continuation of a native run that asked for a restart: it clears the marker.
#[test]
fn scan_clears_the_restart_marker() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let mut o = ops::load(&f.env, &op.id).unwrap();
    o.continue_after_reboot = Some(1);
    ops::save(&f.env, &o).unwrap();
    let scanned = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert_eq!(scanned.continue_after_reboot, None);
    assert_eq!(ops::load(&f.env, &op.id).unwrap().continue_after_reboot, None);
}

/// An item that ended `Changed` (the program rewrote its file) is found again by a rescan, applied, and restored.
#[test]
fn rescan_after_changed_item_then_apply_and_restore() {
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let ini = notes_dir(&f.env).join("config.ini");
    fs::remove_file(&ini).unwrap();
    fs::write(&ini, b"a completely different file").unwrap();
    let applied = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    assert_eq!(item(&applied, "config.ini").status, ItemStatus::Changed);
    let id = item(&applied, "config.ini").candidate_id.clone();
    let rescanned = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert!(plan(&rescanned).candidates.iter().any(|c| c.id == id), "the rescan offers config.ini again with the same id");
    let done = ops::apply(&f.env, &op.id, &[id]).unwrap();
    assert_eq!(item(&done, "config.ini").status, ItemStatus::Removed);
    assert!(!ini.exists());
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.status, OpStatus::Restored);
    assert_eq!(fs::read(&ini).unwrap(), b"a completely different file");
}

// ---------- honest restore (docs/architecture.md): compare before writing ----------

/// Applies everything selectable, then returns the stored operation.
fn applied(f: &Fixture) -> Operation {
    let op = uninstalled(f, NOTES);
    ops::apply(&f.env, &op.id, &selectable(&op)).unwrap()
}

fn first_item(op: &Operation, f: impl Fn(&Target) -> bool) -> &ItemRecord {
    op.items.iter().find(|i| f(&i.target) && i.reg_backup.is_some()).expect("an item of that kind with a backup")
}

/// Sets an item's apply status and reopens it for restore (a restored item is skipped by restore, so each step of a test starts open).
fn set_status(f: &Fixture, op: &Operation, id: &str, status: ItemStatus) {
    let mut o = ops::load(&f.env, &op.id).unwrap();
    let i = o.items.iter_mut().find(|i| i.candidate_id == id).unwrap();
    (i.status, i.restore, i.restore_detail, i.restore_ms) = (status, None, None, None);
    ops::save(&f.env, &o).unwrap();
}

/// Sets the DACL of a test key to `D:P(...)` SDDL text (the owner keeps WRITE_DAC through its allow ACE).
fn set_dacl(key: &RegPath, sddl: &str) {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
    use windows::Win32::System::Registry::{HKEY, RegSetKeySecurity};
    let k = registry::open(key, 0x0004_0000 /* WRITE_DAC */).unwrap();
    let w: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
    let mut psd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `w` is NUL-terminated; the descriptor is freed after the call; the handle stays open because `k` lives to the end.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(windows::core::PCWSTR(w.as_ptr()), SDDL_REVISION_1, &mut psd, None).unwrap();
        let r = RegSetKeySecurity(HKEY(k.raw_handle() as *mut _), DACL_SECURITY_INFORMATION, psd);
        let _ = LocalFree(Some(HLOCAL(psd.0)));
        assert_eq!(r.0, 0, "RegSetKeySecurity");
    }
}

/// Denies the current user creating subkeys, setting values and deleting on `key` while it exists; lifts it again on drop.
struct DenyWrite<'a>(&'a RegPath, String);

impl<'a> DenyWrite<'a> {
    fn new(key: &'a RegPath) -> Self {
        let sid = uni_core::elevation::user_sid().unwrap();
        set_dacl(key, &format!("D:P(D;;0x10006;;;{sid})(A;;KA;;;{sid})"));
        DenyWrite(key, sid)
    }
}

impl Drop for DenyWrite<'_> {
    fn drop(&mut self) {
        set_dacl(self.0, &format!("D:P(A;;KA;;;{})", self.1));
    }
}

#[test]
fn restore_of_an_item_that_was_never_removed_is_not_a_failure() {
    let f = Fixture::new();
    let op = applied(&f);
    let it = first_item(&op, |t| matches!(t, Target::RegKey { .. })).clone();
    let (Target::RegKey { key }, Some(Ident::Key { node })) = (it.target.clone(), it.reg_backup.clone()) else { unreachable!() };
    // the key is back, as it was, and the item says apply could not delete it
    registry::restore_node(&key, &node).unwrap();
    set_status(&f, &op, &it.candidate_id, ItemStatus::AccessDenied);
    let deny = DenyWrite::new(&key);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    drop(deny);
    let r = item_of(&restored, &it.candidate_id);
    assert_eq!((r.restore, r.restore_detail.as_deref()), (Some(RestoreStatus::Restored), Some(ops::NOT_REMOVED)), "{r:?}");
    assert_eq!(registry::capture(&key).unwrap(), node, "nothing was written");
    assert_eq!(restored.status, OpStatus::Restored, "{:?} {:?}", restored.status_detail, restored.items.iter().map(|i| (&i.candidate_id, i.restore)).collect::<Vec<_>>());
}

fn item_of<'a>(op: &'a Operation, id: &str) -> &'a ItemRecord {
    op.items.iter().find(|i| i.candidate_id == id).unwrap_or_else(|| panic!("no item {id}"))
}

#[test]
fn restore_merges_a_partial_key() {
    for status in [ItemStatus::Failed, ItemStatus::AccessDenied] {
        let f = Fixture::new();
        let op = applied(&f);
        let it = first_item(&op, |t| matches!(t, Target::RegKey { .. })).clone();
        let (Target::RegKey { key }, Some(Ident::Key { node })) = (it.target.clone(), it.reg_backup.clone()) else { unreachable!() };
        registry::create(&key, winreg::enums::KEY_ALL_ACCESS).unwrap(); // back, empty: a partial `RegDeleteTree`
        set_status(&f, &op, &it.candidate_id, status);
        let restored = ops::restore(&f.env, &op.id).unwrap();
        let r = item_of(&restored, &it.candidate_id);
        assert_eq!((r.restore, r.restore_detail.as_deref()), (Some(RestoreStatus::Restored), None), "{status:?}: {r:?}");
        assert_eq!(registry::capture(&key).unwrap(), node);
    }
}

#[test]
fn restore_of_a_run_value() {
    let f = Fixture::new();
    let op = applied(&f);
    let it = first_item(&op, |t| matches!(t, Target::RegValue { .. })).clone();
    let (Target::RegValue { key, .. }, Some(Ident::Value { val })) = (it.target.clone(), it.reg_backup.clone()) else { unreachable!() };
    assert_eq!(registry::restore_value(&key, &val).unwrap(), registry::ValueRestore::Written);
    // put back by someone, the item removed: equal, no detail
    let restored = ops::restore(&f.env, &op.id).unwrap();
    let r = item_of(&restored, &it.candidate_id);
    assert_eq!((r.restore, r.restore_detail.as_deref()), (Some(RestoreStatus::Restored), None), "{r:?}");
    // the same value, but apply says it could not delete it: restored with the honest detail
    set_status(&f, &op, &it.candidate_id, ItemStatus::AccessDenied);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    let r = item_of(&restored, &it.candidate_id);
    assert_eq!((r.restore, r.restore_detail.as_deref()), (Some(RestoreStatus::Restored), Some(ops::NOT_REMOVED)), "{r:?}");
    // the Run key is gone: a conflict, and the key is not created
    registry::delete_key(&key).unwrap();
    set_status(&f, &op, &it.candidate_id, ItemStatus::AccessDenied);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    let r = item_of(&restored, &it.candidate_id);
    assert_eq!((r.restore, r.restore_detail.as_deref()), (Some(RestoreStatus::Conflict), Some("the key no longer exists; not recreated")), "{r:?}");
    assert!(!registry::exists(&key), "restore never creates the Run key");
    // a different value is kept
    registry::set_string(&registry::create(&key, winreg::enums::KEY_ALL_ACCESS).unwrap(), &val.name, "other", false).unwrap();
    set_status(&f, &op, &it.candidate_id, ItemStatus::AccessDenied);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    let r = item_of(&restored, &it.candidate_id);
    assert_eq!((r.restore, r.restore_detail.as_deref()), (Some(RestoreStatus::Conflict), Some("the value exists with different data")), "{r:?}");
}

// ---- the per-operation lock (ops::lock_op) ----

/// What another process holds while it works on an operation: the lock file, opened without sharing.
fn hold_lock(f: &Fixture, op: &Operation) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(ops_dir(f).join(&op.id).join("lock")).unwrap()
}

fn manifest_bytes(f: &Fixture, op: &Operation) -> Vec<u8> {
    fs::read(ops_dir(f).join(&op.id).join("manifest.json")).unwrap()
}

fn applied_all(f: &Fixture) -> Operation {
    let op = uninstalled(f, NOTES);
    ops::apply(&f.env, &op.id, &selectable(&op)).unwrap()
}

#[test]
fn op_lock_blocks_another_holder() {
    let f = Fixture::new();
    let op = applied_all(&f);
    let (bytes, q) = (manifest_bytes(&f, &op), q_files(&f, &op));
    let held = hold_lock(&f, &op);
    let t = std::time::Instant::now();
    let busy = |r: uni_core::Result<Operation>| assert_eq!(r.unwrap_err().0, ops::OP_BUSY);
    busy(ops::restore(&f.env, &op.id));
    assert!(t.elapsed() >= Duration::from_secs(2), "it waits before it refuses");
    busy(ops::apply(&f.env, &op.id, &[]));
    busy(ops::apply_seen(&f.env, &op.id, 1, &[]));
    busy(ops::scan_leftovers(&f.env, &op.id));
    busy(ops::purge(&f.env, &op.id));
    busy(ops::remind_after_reboot(&f.env, &op.id, true));
    assert_eq!(manifest_bytes(&f, &op), bytes, "nothing was saved");
    assert_eq!(q_files(&f, &op), q, "nothing was moved");
    drop(held);
    assert_eq!(ops::restore(&f.env, &op.id).unwrap().status, OpStatus::Restored, "free again");
}

#[test]
fn op_lock_is_taken_before_the_load() {
    // Another process saves a record while it holds the lock; a window that waits then works on that copy, not on the one it would have read first.
    let f = Fixture::new();
    let op = applied_all(&f);
    let held = hold_lock(&f, &op);
    let env = f.env.clone();
    let id = op.id.clone();
    let h = std::thread::spawn(move || ops::restore(&env, &id));
    std::thread::sleep(Duration::from_millis(400));
    assert!(!h.is_finished(), "the second window waits for the holder");
    let mut other = ops::load(&f.env, &op.id).unwrap();
    other.items[0].detail = Some("written by the holder".into());
    ops::save(&f.env, &other).unwrap();
    drop(held);
    let done = h.join().unwrap().unwrap();
    assert_eq!(done.items[0].detail.as_deref(), Some("written by the holder"), "the record saved meanwhile is not lost");
    assert_eq!(ops::load(&f.env, &op.id).unwrap().items[0].detail.as_deref(), Some("written by the holder"));
}

#[test]
fn op_lock_does_not_follow_a_link() {
    let f = Fixture::new();
    let op = applied_all(&f);
    let outside = f.second_dir().join("outside.txt");
    fs::write(&outside, b"keep me").unwrap();
    let lock = ops_dir(&f).join(&op.id).join("lock");
    fs::remove_file(&lock).unwrap();
    if std::os::windows::fs::symlink_file(&outside, &lock).is_err() {
        eprintln!("skipped: no privilege to create a file symlink");
        return;
    }
    let before = fs::metadata(&outside).unwrap().modified().unwrap();
    ops::remind_after_reboot(&f.env, &op.id, false).unwrap();
    assert_eq!(fs::read(&outside).unwrap(), b"keep me");
    assert_eq!(fs::metadata(&outside).unwrap().modified().unwrap(), before, "the link's target was not opened for writing");
}

#[test]
fn retention_skips_a_busy_operation() {
    let f = Fixture::new();
    let op = applied_all(&f);
    let now = uni_core::now_ms() + ops::RETENTION_MS + 24 * 60 * 60 * 1000;
    let held = hold_lock(&f, &op);
    let r = ops::retention(&f.env, None, now).unwrap();
    assert!(r.purged.is_empty() && r.failed.is_empty(), "{r:?}");
    assert!(!ops::load(&f.env, &op.id).unwrap().backup_deleted.is_some(), "untouched");
    drop(held);
    assert_eq!(ops::retention(&f.env, None, now).unwrap().purged.len(), 1, "the next sweep deletes it");
}

#[test]
fn apply_at_ms_is_monotonic() {
    // A record that is replaced never goes back to an `at_ms` a restore could have been bound to, even with the clock set back.
    let f = Fixture::new();
    let op = uninstalled(&f, NOTES);
    let ini = notes_dir(&f.env).join("config.ini");
    fs::remove_file(&ini).unwrap();
    fs::write(&ini, b"a completely different file").unwrap();
    let first = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    assert_eq!(item(&first, "config.ini").status, ItemStatus::Changed);
    let mut o = ops::load(&f.env, &op.id).unwrap();
    let ahead = uni_core::now_ms() + 3_600_000;
    for i in o.items.iter_mut().filter(|i| i.candidate_id.ends_with("config.ini")) {
        i.at_ms = ahead; // the clock was an hour ahead when this was saved
    }
    ops::save(&f.env, &o).unwrap();
    let second = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    let rec = item(&second, "config.ini");
    assert!(rec.at_ms > ahead, "{} must exceed {ahead}", rec.at_ms);
}

/// The variants added for firewall rules and usage traces serialize with fixed names and read back (docs/data-model.md).
#[test]
fn new_variants_round_trip() {
    let t = Target::FirewallRule { id: "{ID-1}".into() };
    assert_eq!(serde_json::to_string(&t).unwrap(), r#"{"type":"firewallRule","id":"{ID-1}"}"#);
    assert_eq!(serde_json::from_str::<Target>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
    let i = Ident::Rule { text: "v2.31|Action=Allow|".into() };
    assert_eq!(serde_json::to_string(&i).unwrap(), r#"{"type":"rule","text":"v2.31|Action=Allow|"}"#);
    assert_eq!(serde_json::from_str::<Ident>(&serde_json::to_string(&i).unwrap()).unwrap(), i);
    assert_eq!(serde_json::to_string(&Group::Firewall).unwrap(), "\"firewall\"");
    assert_eq!(serde_json::to_string(&Group::Browser).unwrap(), "\"browser\"");
    assert_eq!(serde_json::to_string(&Group::Policies).unwrap(), "\"policies\"");
    assert_eq!(serde_json::to_string(&Group::Traces).unwrap(), "\"traces\"");
    assert_eq!(ops::target_key(&t), "firewall:{id-1}");
}

// ---------- files Windows deletes at the next restart (docs/locked.md, `pending.rs`) ----------

/// A REG_MULTI_SZ of (source, destination) pairs, written the way Windows writes it (every item NUL-terminated, then one more NUL).
fn put_pending(env: &uni_core::env::Env, name: &str, items: &[&str]) {
    use winreg::{RegValue, enums::*};
    let mut u: Vec<u16> = Vec::new();
    for i in items {
        u.extend(i.encode_utf16());
        u.push(0);
    }
    u.push(0);
    let bytes: Vec<u8> = u.iter().flat_map(|x| x.to_le_bytes()).collect();
    let key = registry::create(&env.pending_renames, KEY_ALL_ACCESS).unwrap();
    key.set_raw_value(name, &RegValue { bytes: std::borrow::Cow::Owned(bytes), vtype: REG_MULTI_SZ }).unwrap();
}

/// The uninstaller schedules deletions during its run (the value is written while its process lives); an entry that was there before is not its.
#[test]
fn a_restart_scheduled_during_the_run_is_noted() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let dir = op.app.install_location.clone().expect("the sandbox program has an install folder");
    let d = dir.display().to_string();
    let (old, inside, outside, dest) = (format!(r"\??\{d}\old.dll"), format!(r"\??\{d}\leftover.dll"), r"\??\C:\Elsewhere\driver.sys".to_string(), format!(r"\??\{d}\keep.tmp"));
    put_pending(&f.env, "PendingFileRenameOperations", &[&old, ""]);
    // the second value exists too, and a destination inside the folder is never a source
    let (env, written) = (f.env.clone(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let (inside2, outside2, old2, dest2) = (inside.clone(), outside.clone(), old.clone(), dest.clone());
    let o = RunOptions {
        on_poll: Some(Box::new(move |_| {
            if !written.swap(true, std::sync::atomic::Ordering::SeqCst) {
                put_pending(&env, "PendingFileRenameOperations", &[&old2, "", &inside2, "", &outside2, ""]);
                put_pending(&env, "PendingFileRenameOperations2", &[r"\??\C:\Other\x.tmp", &dest2]);
            }
        })),
        ..opts()
    };
    let mut launch = op.launch.clone();
    launch.exe = std::env::var_os("ComSpec").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\cmd.exe"));
    launch.args = "/c ping -n 4 127.0.0.1 >nul".into();
    let run = ops::run_launch(&f.env, &launch, &o).unwrap();
    assert!(run.launch_error.is_none(), "{run:?}");
    assert_eq!(run.pending_renames, vec![inside.trim_start_matches(r"\??\").to_string(), r"C:\Elsewhere\driver.sys".to_string(), r"C:\Other\x.tmp".to_string()], "new sources only, destinations never");
    let rec = ops::record_native(&f.env, &op.id, NativeRun { restart_finishes: 99, ..run }).unwrap();
    let n = rec.native.unwrap();
    assert_eq!(n.restart_finishes, 1, "only the file in the program's folder counts, and a client's number is never kept");
    // the stand-in command removes nothing, so the program is still installed; what matters is that no pending entry makes the status wait for a restart
    assert_ne!(rec.status, OpStatus::PendingReboot, "the scan is not gated by the entries (only an exit code of 3010 waits)");
}

/// A run with no scheduled deletion leaves the manifest as it was; a client's list is bounded.
#[test]
fn the_pending_fields_stay_out_of_a_plain_manifest_and_a_clients_list_is_bounded() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let text = fs::read_to_string(ops_dir(&f).join(&op.id).join("manifest.json")).unwrap();
    assert!(!text.contains("pendingRenames") && !text.contains("restartFinishes"), "byte-identical for an ordinary run");
    let g = Fixture::new();
    let op = ops::begin(&g.env, NOTES, false).unwrap();
    let dir = op.app.install_location.clone().unwrap();
    let mut list: Vec<String> = (0..150).map(|i| format!(r"{}\f{i}.dll", dir.display())).collect();
    list.insert(0, format!(r"C:\{}", "a".repeat(40_000)));
    let run = NativeRun { exit_code: Some(0), pending_renames: list, ..Default::default() };
    let rec = ops::record_native(&g.env, &op.id, run).unwrap().native.unwrap();
    assert_eq!(rec.pending_renames.len(), 100);
    assert!(rec.pending_renames.iter().all(|p| p.len() < 300), "the over-long path is dropped");
    assert_eq!(rec.restart_finishes, 100);
}
