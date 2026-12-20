#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Lifting a block by hand (docs/safety.md "Lifting a block by hand"): a plan-blocked row is applied only when the user lifted it, with the plan they
//! saw, and never past the never-lifted list. The sandbox only: plans are made blocked by editing the stored plan and saving it with `ops::save`.
mod common;
use common::Fixture;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::safety::{Anchors, path_blocks, registry_blocks};
use uni_core::{ops, paths, registry};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn scanned(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    ops::scan_leftovers(&f.env, &op.id).unwrap()
}

fn plan(op: &Operation) -> &Plan {
    op.plan.as_ref().unwrap()
}

fn block(code: BlockCode, detail: &str) -> Block {
    Block { code, detail: detail.into(), path: None }
}

/// Edits the stored operation (its plan keeps its creation time, so the user "saw" it).
fn edit(f: &Fixture, op: &Operation, change: impl FnOnce(&mut Operation)) -> Operation {
    let mut o = ops::load(&f.env, &op.id).unwrap();
    change(&mut o);
    ops::save(&f.env, &o).unwrap();
    o
}

/// Makes the row a blocked one, as a scan that saw these blocks would have made it.
fn blocked(c: &mut Candidate, blocks: Vec<Block>) {
    c.blocks = blocks;
    c.tier = Tier::Blocked;
    c.selected = false;
}

fn row_of(op: &mut Operation, pred: impl Fn(&Candidate) -> bool) -> &mut Candidate {
    op.plan.as_mut().unwrap().candidates.iter_mut().find(|c| pred(c)).expect("the row is offered")
}

fn path_row(op: &mut Operation, name: &str) -> String {
    let c = row_of(op, |c| matches!(&c.target, Target::Path { path, .. } if path.file_name().is_some_and(|n| n == name)));
    blocked(c, vec![block(BlockCode::OutsideAllowedZone, "shown")]);
    c.id.clone()
}

fn item<'a>(op: &'a Operation, id: &str) -> &'a ItemRecord {
    op.items.iter().find(|i| i.candidate_id == id).unwrap_or_else(|| panic!("no item {id}"))
}

fn p_of(op: &Operation, id: &str) -> PathBuf {
    match &plan(op).candidates.iter().find(|c| c.id == id).unwrap().target {
        Target::Path { path, .. } => path.clone(),
        t => panic!("not a path: {t:?}"),
    }
}

fn s(v: &str) -> String {
    v.to_string()
}

/// A file outside every zone of the sandbox, as a row the plan saw blocked by exactly the blocks `path_blocks` finds now.
fn unzoned(f: &Fixture, op: &mut Operation, name: &str) -> (String, PathBuf) {
    let dir = f.root.join("unzoned");
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    fs::write(&p, b"unzoned data").unwrap();
    let md = fs::symlink_metadata(&p).unwrap();
    let ident = Ident::File { id: paths::file_id(&p).unwrap(), size: md.len(), mtime: paths::mtime_ms(&md) };
    let install = plan(op).install_dir.clone();
    let shown = path_blocks(&f.env, &p, Group::ProgramFiles, install.as_deref(), &Anchors::default());
    assert!(!shown.is_empty(), "the row is blocked for real");
    let mut c = plan(op).candidates.iter().find(|c| matches!(&c.target, Target::Path { kind: PathKind::File, .. })).unwrap().clone();
    c.id = format!("unzoned:{name}");
    c.target = Target::Path { path: p.clone(), kind: PathKind::File };
    c.ident = ident;
    c.together = None;
    blocked(&mut c, shown);
    let id = c.id.clone();
    op.plan.as_mut().unwrap().candidates.push(c);
    (id, p)
}

#[test]
fn a_blocked_row_stays_blocked_without_unblock_even_when_the_live_check_is_clean() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    let id = path_row(&mut o, "config.ini");
    let o = edit(&f, &op, |x| *x = o);
    let file = p_of(&o, &id);
    let ms = plan(&o).created_ms;
    for run in [ops::apply_seen(&f.env, &o.id, ms, std::slice::from_ref(&id)), ops::apply(&f.env, &o.id, std::slice::from_ref(&id)), ops::apply_lifting(&f.env, &o.id, ms, std::slice::from_ref(&id), &[])] {
        let done = run.unwrap();
        let it = item(&done, &id);
        assert_eq!(it.status, ItemStatus::Blocked, "{it:?}");
        assert!(it.detail.as_deref().unwrap().starts_with("OutsideAllowedZone"), "the plan's own block: {it:?}");
        assert!(it.unblocked_ms.is_none());
        assert!(file.exists(), "nothing was removed");
    }
}

#[test]
fn unblock_removes_and_records_the_plan() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    let file_id = path_row(&mut o, "config.ini");
    // a ProtectedRegistry key, an Unsupported task stand-in and a folder the scan could not read (identity none, read at apply)
    let key = row_of(&mut o, |c| matches!(&c.target, Target::RegKey { key } if key.path.ends_with("Sandbox Notes.exe")));
    blocked(key, vec![block(BlockCode::ProtectedRegistry, "shown")]);
    let (key_id, key_path) = (key.id.clone(), if let Target::RegKey { key } = &key.target { key.clone() } else { unreachable!() });
    let task = row_of(&mut o, |c| matches!(c.target, Target::Task { .. }));
    blocked(task, vec![block(BlockCode::Unsupported, "shown")]);
    let task_id = task.id.clone();
    let dir_id = path_row(&mut o, "resources");
    row_of(&mut o, |c| c.id == dir_id).ident = Ident::None {};
    row_of(&mut o, |c| c.id == dir_id).blocks.push(block(BlockCode::Unverifiable, "shown too"));
    let o = edit(&f, &op, |x| *x = o);
    let (file, dir) = (p_of(&o, &file_id), p_of(&o, &dir_id));
    let ids = vec![file_id.clone(), key_id.clone(), task_id.clone(), dir_id.clone()];
    let ms = plan(&o).created_ms;
    // the unreadable folder is judged live now: its own blocks are none, which is a subset of the shown ones
    let done = ops::apply_lifting(&f.env, &o.id, ms, &ids, &ids).unwrap();
    for id in &ids {
        let it = item(&done, id);
        assert_eq!(it.status, ItemStatus::Removed, "{it:?}");
        assert_eq!(it.unblocked_ms, Some(ms), "the record names the plan that was lifted");
    }
    assert!(!file.exists() && !dir.exists() && !registry::exists(&key_path));
    let dir_item = item(&done, &dir_id);
    assert!(dir_item.quarantine.as_ref().is_some_and(|q| q.exists()), "a lifted row has the same backup");
    assert!(matches!(item(&done, &task_id).reg_backup, Some(Ident::Task { .. })));
    // and comes back the same way
    let back = ops::restore(&f.env, &o.id).unwrap();
    for id in &ids {
        assert_eq!(item(&back, id).restore, Some(RestoreStatus::Restored), "{:?}", item(&back, id));
    }
    assert!(file.exists() && dir.exists() && registry::exists(&key_path));
}

#[test]
fn unblock_needs_the_shown_plan() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    let id = path_row(&mut o, "config.ini");
    let o = edit(&f, &op, |x| *x = o);
    let ms = plan(&o).created_ms;
    let e = ops::apply_lifting(&f.env, &o.id, ms + 1, std::slice::from_ref(&id), std::slice::from_ref(&id)).unwrap_err();
    assert_eq!(e.0, ops::PLAN_CHANGED);
    assert!(p_of(&o, &id).exists());
    assert!(ops::load(&f.env, &o.id).unwrap().items.is_empty(), "nothing was recorded");
}

#[test]
fn a_block_that_was_not_shown_is_not_lifted() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    let (id, p) = unzoned(&f, &mut o, "x.txt");
    // the row was shown with another block than the one it has now
    row_of(&mut o, |c| c.id == id).blocks = vec![block(BlockCode::OutsideAllowedZone, "something that was shown")];
    let o = edit(&f, &op, |x| *x = o);
    let ms = plan(&o).created_ms;
    let done = ops::apply_lifting(&f.env, &o.id, ms, std::slice::from_ref(&id), std::slice::from_ref(&id)).unwrap();
    let it = item(&done, &id);
    assert_eq!((it.status, it.detail.as_deref(), it.unblocked_ms), (ItemStatus::Blocked, Some(ops::LIFT_UNSEEN), None), "{it:?}");
    assert!(p.exists());
    // with the blocks it really has, the same row is lifted and comes back past the same blocks
    let mut o2 = ops::load(&f.env, &o.id).unwrap();
    let shown = path_blocks(&f.env, &p, Group::ProgramFiles, plan(&o2).install_dir.as_deref(), &Anchors::default());
    row_of(&mut o2, |c| c.id == id).blocks = shown;
    let o2 = edit(&f, &o, |x| *x = o2);
    let done = ops::apply_lifting(&f.env, &o2.id, ms, std::slice::from_ref(&id), std::slice::from_ref(&id)).unwrap();
    assert_eq!(item(&done, &id).status, ItemStatus::Removed, "{:?}", item(&done, &id));
    assert!(!p.exists());
    let back = ops::restore(&f.env, &o2.id).unwrap();
    assert_eq!(item(&back, &id).restore, Some(RestoreStatus::Restored), "{:?}", item(&back, &id));
    assert_eq!(fs::read(&p).unwrap(), b"unzoned data");
}

#[test]
fn review_offers_only_permitted_manual_lifts() {
    let f = Fixture::new();
    let mut op = scanned(&f);
    let rows = &mut op.plan.as_mut().unwrap().candidates;
    assert!(rows.len() >= 3);
    blocked(&mut rows[0], vec![block(BlockCode::OutsideAllowedZone, "review")]);
    blocked(&mut rows[1], vec![block(BlockCode::NonCanonicalPath, "alias")]);
    blocked(&mut rows[2], vec![block(BlockCode::SharedWithOtherApp, "other"), block(BlockCode::OtherVolume, "volume")]);
    let ids = [rows[0].id.clone(), rows[1].id.clone(), rows[2].id.clone()];
    let before = op.plan.clone();
    let offer = uni_core::review::liftable(&op);
    assert!(offer.contains(&ids[0]));
    assert!(!offer.contains(&ids[1]) && !offer.contains(&ids[2]));
    assert_eq!(op.plan, before);
    for id in [
        format!("{}example", ops::STARTUP_ID),
        format!("{}example", uni_core::browser::MANAGER_ID),
        format!("{}example", ops::PROV_ID),
        uni_core::msix::app_id("Contoso.App_8wekyb3d8bbwe"),
    ] {
        op.app.id = id;
        assert!(uni_core::review::liftable(&op).is_empty(), "{}", op.app.id);
    }
}

#[test]
fn never_lifted() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    // a non-canonical path and another drive, as the plan saw them
    let nc = path_row(&mut o, "config.ini");
    row_of(&mut o, |c| c.id == nc).blocks = vec![block(BlockCode::NonCanonicalPath, "shown")];
    let ov = path_row(&mut o, "logs");
    row_of(&mut o, |c| c.id == ov).blocks = vec![block(BlockCode::OtherVolume, "shown")];
    // Uniinstaller's own files: a file in the data folder, and a folder that holds it
    let own = f.env.data_dir.join("junk.txt");
    fs::write(&own, b"x").unwrap();
    let above = f.root.clone();
    let mut mk = |id: &str, p: &Path, kind: PathKind| {
        let mut c = plan(&o).candidates.iter().find(|c| matches!(&c.target, Target::Path { kind: PathKind::File, .. })).unwrap().clone();
        c.id = id.into();
        c.target = Target::Path { path: p.to_path_buf(), kind };
        blocked(&mut c, vec![block(BlockCode::OutsideAllowedZone, "shown")]);
        o.plan.as_mut().unwrap().candidates.push(c);
    };
    mk("own-file", &own, PathKind::File);
    mk("own-above", &above, PathKind::Dir);
    mk("own-data", &f.env.data_dir, PathKind::Dir);
    let o = edit(&f, &op, |x| *x = o);
    let ids: Vec<String> = [nc.as_str(), ov.as_str(), "own-file", "own-above", "own-data"].iter().map(|x| s(x)).collect();
    let done = ops::apply_lifting(&f.env, &o.id, plan(&o).created_ms, &ids, &ids).unwrap();
    let detail = |id: &str| item(&done, id).detail.clone().unwrap();
    assert!(detail(&nc).starts_with("NonCanonicalPath"), "{}", detail(&nc));
    assert!(detail(&ov).starts_with("OtherVolume"), "{}", detail(&ov));
    for id in ["own-file", "own-above", "own-data"] {
        assert_eq!(detail(id), ops::OWN_FILES, "{id}");
    }
    for id in &ids {
        assert_eq!((item(&done, id).status, item(&done, id).unblocked_ms), (ItemStatus::Blocked, None), "{id}");
    }
    assert!(own.exists() && f.env.data_dir.exists() && p_of(&o, &nc).exists() && p_of(&o, &ov).exists());
    assert!(ops::load(&f.env, &o.id).is_ok(), "the operation's own record is intact");
}

#[test]
fn a_sandbox_never_lifts_a_target_outside_its_root() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    let outside = f.second_dir().join("outside.txt");
    fs::write(&outside, b"outside").unwrap();
    // a key beside the sandbox's base key that merely starts with the same text, and one far from it: neither is created, both are refused first
    let tag = f.tag.clone();
    let near = RegPath::new(Hive::Hkcu, View::V64, format!(r"Software\uniinstaller-tests\{tag}x\Foo"));
    let far = RegPath::new(Hive::Hkcu, View::V64, r"Software\uniinstaller-lift-test-never-created\Foo");
    let mut mk = |id: &str, t: Target| {
        let mut c = plan(&o).candidates.iter().find(|c| matches!(&c.target, Target::Path { kind: PathKind::File, .. })).unwrap().clone();
        c.id = id.into();
        c.target = t;
        blocked(&mut c, vec![block(BlockCode::OutsideAllowedZone, "shown")]);
        o.plan.as_mut().unwrap().candidates.push(c);
    };
    mk("outside-file", Target::Path { path: outside.clone(), kind: PathKind::File });
    mk("outside-near", Target::RegKey { key: near });
    mk("outside-far", Target::RegKey { key: far });
    let o = edit(&f, &op, |x| *x = o);
    let ids: Vec<String> = ["outside-file", "outside-near", "outside-far"].iter().map(|x| s(x)).collect();
    let done = ops::apply_lifting(&f.env, &o.id, plan(&o).created_ms, &ids, &ids).unwrap();
    for id in &ids {
        let it = item(&done, id);
        assert_eq!((it.status, it.detail.as_deref(), it.unblocked_ms), (ItemStatus::Blocked, Some(ops::OUTSIDE_SANDBOX), None), "{it:?}");
    }
    assert_eq!(fs::read(&outside).unwrap(), b"outside");
}

#[test]
fn an_unreadable_row_fails_without_deleting() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    // a key with more than 5000 values cannot be captured: the scan saw TooLarge and no identity, and so does the apply
    let key = f.env.app_paths_roots[0].child("huge.exe");
    let k = registry::create(&key, KEY_ALL_ACCESS).unwrap();
    for i in 0..5100 {
        registry::set_string(&k, &format!("v{i}"), "x", false).unwrap();
    }
    drop(k);
    let mut c = plan(&o).candidates.iter().find(|c| matches!(c.target, Target::RegKey { .. })).unwrap().clone();
    c.id = "huge".into();
    c.target = Target::RegKey { key: key.clone() };
    c.ident = Ident::None {};
    blocked(&mut c, vec![block(BlockCode::TooLarge, "more than 5000 values and subkeys")]);
    o.plan.as_mut().unwrap().candidates.push(c);
    let o = edit(&f, &op, |x| *x = o);
    let ids = vec![s("huge")];
    let done = ops::apply_lifting(&f.env, &o.id, plan(&o).created_ms, &ids, &ids).unwrap();
    let it = item(&done, "huge");
    assert_eq!((it.status, it.detail.as_deref(), it.unblocked_ms), (ItemStatus::Failed, Some(ops::CANNOT_READ_NOW), None), "{it:?}");
    assert!(registry::exists(&key), "nothing was removed");
    assert!(it.reg_backup.is_none(), "and nothing is claimed to be backed up");
}

#[test]
fn plain_apply_never_lifts() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    let blocked_id = path_row(&mut o, "config.ini");
    let free_id = plan(&o).candidates.iter().find(|c| c.blocks.is_empty() && matches!(&c.target, Target::Path { path, .. } if path.ends_with("logs"))).unwrap().id.clone();
    let o = edit(&f, &op, |x| *x = o);
    let ms = plan(&o).created_ms;
    let file = p_of(&o, &blocked_id);
    // an id in the unblock list that is not among the chosen ones lifts nothing
    let done = ops::apply_lifting(&f.env, &o.id, ms, std::slice::from_ref(&free_id), std::slice::from_ref(&blocked_id)).unwrap();
    assert!(done.items.iter().all(|i| i.candidate_id != blocked_id), "the row was never chosen");
    assert!(file.exists());
    // an unblock id for a row that is not blocked changes nothing about its record
    let done = ops::apply_lifting(&f.env, &o.id, ms, std::slice::from_ref(&free_id), std::slice::from_ref(&free_id)).unwrap();
    assert!(item(&done, &free_id).unblocked_ms.is_none());
    // the unbound apply has no list at all
    let done = ops::apply(&f.env, &o.id, std::slice::from_ref(&blocked_id)).unwrap();
    assert_eq!(item(&done, &blocked_id).status, ItemStatus::Blocked);
    assert!(file.exists());
}

#[test]
fn a_refused_lift_sets_no_unblocked_ms_and_a_retry_does_not_lift() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    let id = path_row(&mut o, "config.ini");
    row_of(&mut o, |c| c.id == id).blocks = vec![block(BlockCode::NonCanonicalPath, "shown")];
    let o = edit(&f, &op, |x| *x = o);
    let ms = plan(&o).created_ms;
    let done = ops::apply_lifting(&f.env, &o.id, ms, std::slice::from_ref(&id), std::slice::from_ref(&id)).unwrap();
    assert_eq!((item(&done, &id).status, item(&done, &id).unblocked_ms), (ItemStatus::Blocked, None));
    let again = ops::apply_seen(&f.env, &o.id, ms, std::slice::from_ref(&id)).unwrap();
    assert_eq!((item(&again, &id).status, item(&again, &id).unblocked_ms), (ItemStatus::Blocked, None), "the refused lift left nothing for a retry to honour");
    assert!(p_of(&o, &id).exists());
}

#[test]
fn a_retry_of_the_same_plan_keeps_the_lift_and_a_rescan_drops_it() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    let id = path_row(&mut o, "logs");
    let o = edit(&f, &op, |x| *x = o);
    let dir = p_of(&o, &id);
    let ms = plan(&o).created_ms;
    let inner = fs::read_dir(&dir).unwrap().flatten().find(|e| e.path().is_file()).unwrap().path();
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(&inner).unwrap(); // no delete sharing
    let first = ops::apply_lifting(&f.env, &o.id, ms, std::slice::from_ref(&id), std::slice::from_ref(&id)).unwrap();
    let it = item(&first, &id);
    assert!(matches!(it.status, ItemStatus::Locked | ItemStatus::AccessDenied), "{it:?}");
    assert_eq!(it.unblocked_ms, Some(ms), "the lift was accepted, then the files were locked");
    drop(held);
    // the retry has no list (the GUI retry, `uni apply --retry`, close-and-retry): the record carries the lift of this very plan
    let again = ops::apply(&f.env, &o.id, std::slice::from_ref(&id)).unwrap();
    assert_eq!((item(&again, &id).status, item(&again, &id).unblocked_ms), (ItemStatus::Removed, Some(ms)), "{:?}", item(&again, &id));
    assert!(!dir.exists());
    // a rescan makes a newer plan: the old lift lapses
    let f2 = Fixture::new();
    let op2 = scanned(&f2);
    let mut o2 = op2.clone();
    let id2 = path_row(&mut o2, "logs");
    let o2 = edit(&f2, &op2, |x| *x = o2);
    let dir2 = p_of(&o2, &id2);
    let ms2 = plan(&o2).created_ms;
    let inner2 = fs::read_dir(&dir2).unwrap().flatten().find(|e| e.path().is_file()).unwrap().path();
    let held2 = fs::OpenOptions::new().read(true).share_mode(1).open(&inner2).unwrap();
    let first = ops::apply_lifting(&f2.env, &o2.id, ms2, std::slice::from_ref(&id2), std::slice::from_ref(&id2)).unwrap();
    assert!(matches!(item(&first, &id2).status, ItemStatus::Locked | ItemStatus::AccessDenied));
    drop(held2);
    std::thread::sleep(Duration::from_millis(20));
    let rescanned = ops::scan_leftovers(&f2.env, &o2.id).unwrap();
    assert!(plan(&rescanned).created_ms > ms2);
    let mut o3 = ops::load(&f2.env, &o2.id).unwrap();
    let id3 = path_row(&mut o3, "logs");
    let o3 = edit(&f2, &rescanned, |x| *x = o3);
    let again = ops::apply(&f2.env, &o3.id, std::slice::from_ref(&id3)).unwrap();
    let it = item(&again, &id3);
    assert_eq!((it.status, it.unblocked_ms), (ItemStatus::Blocked, None), "{it:?}");
    assert!(dir2.exists());
}

#[test]
fn managers_operations_refuse_unblock() {
    use uni_core::sandbox::seed_startup;
    use uni_core::startup;
    let f = Fixture::new();
    seed_startup(&f.env).unwrap();
    let l = startup::list(&f.env, None).unwrap();
    let e = l.entries.into_iter().find(|e| e.kind == StartupKind::Run && e.name == "Sandbox Broken Entry").expect("the broken entry");
    let op = ops::begin_startup(&f.env, &[SeenEntry { id: e.id.clone(), seen: e.seen_delete.clone() }]).unwrap();
    let ids: Vec<String> = plan(&op).candidates.iter().map(|c| c.id.clone()).collect();
    let ms = plan(&op).created_ms;
    let err = ops::apply_lifting(&f.env, &op.id, ms, &ids, &ids).unwrap_err();
    assert_eq!(err.0, ops::UNBLOCK_KIND);
    assert!(ops::load(&f.env, &op.id).unwrap().items.is_empty(), "nothing was applied");
    // the same call with an empty list is the ordinary apply
    let done = ops::apply_lifting(&f.env, &op.id, ms, &ids, &[]).unwrap();
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Removed));
}

#[test]
fn the_unblock_list_is_capped() {
    let f = Fixture::new();
    let op = scanned(&f);
    let ms = plan(&op).created_ms;
    let id = plan(&op).candidates[0].id.clone();
    let many: Vec<String> = (0..=ops::UNBLOCK_MAX).map(|i| format!("id{i}")).collect();
    assert_eq!(ops::apply_lifting(&f.env, &op.id, ms, std::slice::from_ref(&id), &many).unwrap_err().0, ops::UNBLOCK_TOO_MANY);
    let long = vec!["x".repeat(ops::UNBLOCK_ID_MAX + 1)];
    assert_eq!(ops::apply_lifting(&f.env, &op.id, ms, std::slice::from_ref(&id), &long).unwrap_err().0, ops::UNBLOCK_TOO_MANY);
    let exact: Vec<String> = (0..ops::UNBLOCK_MAX).map(|i| format!("id{i}")).collect();
    ops::apply_lifting(&f.env, &op.id, ms, &[], &exact).unwrap();
}

#[test]
fn a_record_lifts_whole_or_not_at_all() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    let blocked_id = path_row(&mut o, "config.ini");
    let free_id = plan(&o).candidates.iter().find(|c| c.blocks.is_empty() && matches!(&c.target, Target::Path { path, .. } if path.ends_with("logs"))).unwrap().id.clone();
    for id in [&blocked_id, &free_id] {
        row_of(&mut o, |c| &c.id == id).together = Some("choco:record".into());
    }
    let o = edit(&f, &op, |x| *x = o);
    let ms = plan(&o).created_ms;
    let both = vec![blocked_id.clone(), free_id.clone()];
    // the blocked member is not lifted: the record is split
    let e = ops::apply_lifting(&f.env, &o.id, ms, &both, &[]).unwrap_err();
    assert_eq!(e.0, uni_core::manager::MANAGER_RECORD_SPLIT);
    // lifted, but only one member chosen: still split
    let e = ops::apply_lifting(&f.env, &o.id, ms, std::slice::from_ref(&blocked_id), std::slice::from_ref(&blocked_id)).unwrap_err();
    assert_eq!(e.0, uni_core::manager::MANAGER_RECORD_SPLIT);
    assert!(p_of(&o, &blocked_id).exists() && p_of(&o, &free_id).exists());
    // every member chosen and the blocked one lifted: the record goes whole
    let done = ops::apply_lifting(&f.env, &o.id, ms, &both, std::slice::from_ref(&blocked_id)).unwrap();
    assert!(both.iter().all(|id| item(&done, id).status == ItemStatus::Removed), "{:#?}", done.items);
}

#[test]
fn restore_brings_back_a_lifted_key() {
    let f = Fixture::new();
    let op = scanned(&f);
    let mut o = op.clone();
    // a key that no shape of the sandbox allows: its blocks are `registry_blocks` now and at restore
    let key = RegPath::new(Hive::Hkcu, View::V64, format!(r"Software\uniinstaller-tests\{}\Other\SandboxLifted", f.tag));
    let k = registry::create(&key, KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "v", "data", false).unwrap();
    drop(k);
    let target = Target::RegKey { key: key.clone() };
    let shown = registry_blocks(&f.env, &target);
    assert!(!shown.is_empty(), "the key is blocked for real");
    let mut c = plan(&o).candidates.iter().find(|c| matches!(c.target, Target::RegKey { .. })).unwrap().clone();
    c.id = "lifted-key".into();
    c.target = target;
    c.ident = Ident::Key { node: registry::capture(&key).unwrap() };
    blocked(&mut c, shown);
    o.plan.as_mut().unwrap().candidates.push(c);
    let o = edit(&f, &op, |x| *x = o);
    let ids = vec![s("lifted-key")];
    let done = ops::apply_lifting(&f.env, &o.id, plan(&o).created_ms, &ids, &ids).unwrap();
    assert_eq!(item(&done, "lifted-key").status, ItemStatus::Removed, "{:?}", item(&done, "lifted-key"));
    assert!(!registry::exists(&key));
    let back = ops::restore(&f.env, &o.id).unwrap();
    assert_eq!(item(&back, "lifted-key").restore, Some(RestoreStatus::Restored), "{:?}", item(&back, "lifted-key"));
    assert!(registry::exists(&key));
}

#[test]
fn a_blocked_lookalike_row_has_an_identity_and_can_be_lifted() {
    use uni_core::sandbox::{orphan_root, roaming};
    let _ = roaming;
    let f = Fixture::new();
    let sq = orphan_root(&f.env, "LocalAppData").join("SandboxNotes");
    fs::create_dir_all(sq.join("cache")).unwrap();
    fs::write(sq.join("a.ini"), b"[a]\n").unwrap();
    fs::write(sq.join("cache").join("c.bin"), b"cache").unwrap();
    // a sibling program blocks the row (docs/lookalike-names.md); the blocked row is still walked
    let k = registry::create(&f.env.uninstall_roots[0].child("SandboxNotesBeta"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", "Sandbox Notes Beta", false).unwrap();
    registry::set_string(&k, "UninstallString", "cmd /c exit", false).unwrap();
    drop(k);
    let op = scanned(&f);
    let c = plan(&op).candidates.iter().find(|c| c.group == Group::Lookalike).unwrap_or_else(|| panic!("{:#?}", plan(&op).candidates.iter().map(|c| (&c.id, c.group, &c.blocks)).collect::<Vec<_>>()));
    assert!(c.tier == Tier::Blocked && !c.selected && !c.blocks.is_empty(), "{c:?}");
    assert!(matches!(c.ident, Ident::Dir { .. }) && c.size > 0, "walked: {c:?}");
    let id = c.id.clone();
    let done = ops::apply_lifting(&f.env, &op.id, plan(&op).created_ms, std::slice::from_ref(&id), std::slice::from_ref(&id)).unwrap();
    assert_eq!(item(&done, &id).status, ItemStatus::Removed, "{:?}", item(&done, &id));
    assert!(!sq.exists());
}
