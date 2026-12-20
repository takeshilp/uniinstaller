#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Per-item restore (`ops::restore_items`, `ops::restore_links`) on the fixture sandbox. Synthetic records are added to a real applied
//! operation and saved with `ops::save`; nothing here touches the real system.
mod common;
#[path = "restore/recovery.rs"]
mod recovery;
use common::Fixture;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::*;
use uni_core::{ops, registry};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

/// begin + native uninstaller + scan + apply of everything selectable.
fn applied(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let ids: Vec<String> = op.plan.as_ref().unwrap().candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect();
    let done = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Removed), "{:#?}", done.items);
    done
}

fn item<'a>(op: &'a Operation, suffix: &str) -> &'a ItemRecord {
    let s = suffix.to_lowercase();
    op.items.iter().find(|i| i.candidate_id.ends_with(&s)).unwrap_or_else(|| panic!("no item ending with {suffix}"))
}

fn seen(op: &Operation, suffixes: &[&str]) -> Vec<SeenItem> {
    suffixes.iter().map(|s| SeenItem { id: item(op, s).candidate_id.clone(), at_ms: item(op, s).at_ms }).collect()
}

fn seen_ids(op: &Operation, ids: &[&String]) -> Vec<SeenItem> {
    ids.iter().map(|id| SeenItem { id: (*id).clone(), at_ms: op.items.iter().find(|i| &i.candidate_id == *id).unwrap().at_ms }).collect()
}

fn op_dir(f: &Fixture, op: &Operation) -> PathBuf {
    f.env.data_dir.join("operations").join(&op.id)
}

fn manifest_bytes(f: &Fixture, op: &Operation) -> Vec<u8> {
    fs::read(op_dir(f, op).join("manifest.json")).unwrap()
}

fn q_files(f: &Fixture, op: &Operation) -> usize {
    fs::read_dir(op_dir(f, op).join("q")).map(|r| r.count()).unwrap_or(0)
}

fn err(r: uni_core::Result<Operation>) -> String {
    r.unwrap_err().0
}

/// A record as an apply would have left it.
fn rec(target: Target, quarantine: Option<PathBuf>, backup: Option<Ident>, at: u64) -> ItemRecord {
    ItemRecord {
        candidate_id: ops::target_key(&target),
        target,
        status: ItemStatus::Removed,
        detail: None,
        quarantine,
        size: Some(1),
        reg_backup: backup,
        restore: None,
        restore_detail: None,
        at_ms: at,
        restore_ms: None,
        displaced: None,
        volume_backup: None, no_copy: None,
        unblocked_ms: None,
        payload_id: None,
        task_folder: None,
    }
}

fn dword(name: &str, v: u32) -> RegVal {
    RegVal { name: name.into(), kind: 4, data: v.to_le_bytes().to_vec() }
}

fn set_dword(k: &RegPath, name: &str, v: u32) {
    registry::set_dword(&registry::create(k, KEY_ALL_ACCESS).unwrap(), name, v).unwrap();
}

/// `<software root>\Synth Co\<name>`: two levels below Software, a shape the product may restore.
fn synth(f: &Fixture, name: &str) -> RegPath {
    f.env.software_roots[0].child("Synth Co").child(name)
}

fn path_item(path: &Path, kind: PathKind, q: PathBuf, at: u64) -> ItemRecord {
    rec(Target::Path { path: path.to_path_buf(), kind }, Some(q), None, at)
}

/// Saves the operation with extra records appended; returns it as saved.
fn with_items(f: &Fixture, mut op: Operation, extra: Vec<ItemRecord>) -> Operation {
    let base = op.items.iter().map(|i| i.at_ms).max().unwrap_or(0);
    for (n, mut r) in extra.into_iter().enumerate() {
        r.at_ms = base + 1 + n as u64;
        op.items.push(r);
    }
    ops::save(&f.env, &op).unwrap();
    op
}

#[test]
fn restore_one_file_leaves_the_rest() {
    let f = Fixture::new();
    let op = applied(&f);
    let (a, b, c) = (item(&op, "config.ini"), item(&op, "resources"), item(&op, "saves"));
    let before = ops::backup_bytes(&op);
    let q_b = b.quarantine.clone().unwrap();
    let r = ops::restore_items(&f.env, &op.id, &seen(&op, &["config.ini"])).unwrap();
    assert_eq!(r.status, OpStatus::PartiallyRestored);
    assert_eq!(r.status_detail.as_deref(), Some(ops::SOME_RESTORED));
    let ini = item(&r, "config.ini");
    assert_eq!((ini.restore, ini.restore_detail.as_deref()), (Some(RestoreStatus::Restored), None));
    assert!(ini.restore_ms.is_some() && ini.at_ms == a.at_ms, "restore_ms is set, at_ms is not touched");
    assert_eq!(fs::read(notes_dir(&f.env).join("config.ini")).unwrap(), b"[x]\n");
    assert!(q_b.exists() && c.quarantine.as_ref().unwrap().exists(), "the others stay in quarantine");
    assert!(item(&r, "resources").restore.is_none() && item(&r, "saves").restore.is_none());
    assert_eq!(ops::backup_bytes(&r), before - a.size.unwrap(), "the restored payload no longer counts");
    assert_eq!(ops::load(&f.env, &op.id).unwrap().status_detail.as_deref(), Some(ops::SOME_RESTORED), "on disk too");
    let (t, d) = (ini.restore_ms, ini.restore_detail.clone());
    // then everything else
    let all = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(all.status, OpStatus::Restored, "{:#?}", all.items.iter().map(|i| (&i.candidate_id, i.restore, &i.restore_detail)).collect::<Vec<_>>());
    assert_eq!(item(&all, "config.ini").restore_ms, t, "a restored item is skipped by restore-all");
    assert_eq!(item(&all, "config.ini").restore_detail, d);
    assert!(all.items.iter().all(|i| i.restore == Some(RestoreStatus::Restored)));
}

#[test]
fn restore_items_refusals_change_nothing() {
    let f = Fixture::new();
    let op = applied(&f);
    let mut locked = rec(Target::Path { path: f.second_dir().join("held.txt"), kind: PathKind::File }, None, None, 0);
    locked.status = ItemStatus::Locked;
    let op = with_items(&f, op, vec![locked]);
    let (bytes, q) = (manifest_bytes(&f, &op), q_files(&f, &op));
    let good = seen(&op, &["config.ini"]);
    let held = seen(&op, &["held.txt"]);
    let mut stale = good.clone();
    stale[0].at_ms += 1;
    let check = |items: &[SeenItem], text: &str| {
        let e = err(ops::restore_items(&f.env, &op.id, items));
        assert!(e.starts_with(text), "{e}");
        assert_eq!(manifest_bytes(&f, &op), bytes, "{text}: nothing saved");
        assert_eq!(q_files(&f, &op), q, "{text}: nothing moved");
    };
    check(&[], ops::RESTORE_NONE);
    check(&[SeenItem { id: "path:c:\\nope".into(), at_ms: 1 }], ops::RESTORE_UNKNOWN);
    check(&held, ops::RESTORE_UNKNOWN);
    check(&stale, ops::RESTORE_CHANGED);
    let mut mixed = good.clone();
    mixed.extend(stale);
    check(&mixed, ops::RESTORE_CHANGED);
    assert!(!notes_dir(&f.env).join("config.ini").exists());
    // a duplicate id is one item
    let mut twice = good.clone();
    twice.extend(good);
    ops::restore_items(&f.env, &op.id, &twice).unwrap();
}

#[test]
fn restore_items_replay_is_a_no_op() {
    let f = Fixture::new();
    let op = applied(&f);
    let s = seen(&op, &["config.ini"]);
    ops::restore_items(&f.env, &op.id, &s).unwrap();
    let bytes = manifest_bytes(&f, &op);
    let again = ops::restore_items(&f.env, &op.id, &s).unwrap();
    assert_eq!(again.status, OpStatus::PartiallyRestored);
    assert_eq!(manifest_bytes(&f, &op), bytes, "an item that is already restored is skipped without a save");
}

/// Everything `restore_links` is asked about, with synthetic records (it only reads).
#[test]
fn restore_links_table() {
    let f = Fixture::new();
    let base = applied(&f);
    let (k, sub) = (synth(&f, "K"), synth(&f, "K").child("Sub"));
    let empty = |name: &str| Ident::Key { node: RegNode { name: name.into(), values: vec![], keys: vec![] } };
    let key_item = |p: &RegPath| rec(Target::RegKey { key: p.clone() }, None, Some(empty("k")), 1);
    let value_item = |p: &RegPath| rec(Target::RegValue { key: p.clone(), name: "v".into() }, None, Some(Ident::Value { val: dword("v", 1) }), 1);
    let links = |items: Vec<ItemRecord>, chosen: &[&str]| -> (Vec<String>, Vec<String>) {
        let mut op = base.clone();
        op.items = items;
        let ids: Vec<String> = chosen.iter().map(|s| op.items.iter().find(|i| i.candidate_id.ends_with(&s.to_lowercase())).unwrap().candidate_id.clone()).collect();
        let l = ops::restore_links(&f.env, &op, &ids);
        let short = |v: Vec<Link>| {
            let mut x: Vec<String> = v.into_iter().map(|l| format!("{} -> {}", l.from.rsplit(['\\', '|', ':']).next().unwrap(), l.to.rsplit(['\\', '|', ':']).next().unwrap())).collect();
            x.sort();
            x
        };
        (short(l.needs), short(l.uses))
    };
    let none: Vec<String> = vec![];
    let v = |s: &str| vec![s.to_string()];

    // a value in an absent open key needs it; the same key present now: no link
    assert_eq!(links(vec![key_item(&k), value_item(&k)], &["|v"]).0, v("v -> k"));
    set_dword(&k, "x", 1);
    assert_eq!(links(vec![key_item(&k), value_item(&k)], &["|v"]).0, none, "a present key is never pulled");
    registry::delete_key(&k).unwrap();
    // a Restored key, or a key that is not an item: nothing to pull
    let mut done = key_item(&k);
    done.restore = Some(RestoreStatus::Restored);
    assert_eq!(links(vec![done, value_item(&k)], &["|v"]).0, none);
    assert_eq!(links(vec![value_item(&k)], &["|v"]).0, none);
    // a key whose restore ended in a Conflict and which is absent: still needed
    let mut conflict = key_item(&k);
    conflict.restore = Some(RestoreStatus::Conflict);
    assert_eq!(links(vec![conflict, value_item(&k)], &["|v"]).0, v("v -> k"));
    // a subkey of an absent key; a value in an absent subkey of an absent key needs both; of a present key only the subkey
    let mut sub_item = key_item(&sub);
    sub_item.candidate_id = ops::target_key(&sub_item.target);
    assert_eq!(links(vec![key_item(&k), sub_item.clone()], &["sub"]).0, v("sub -> k"));
    let (needs, _) = links(vec![key_item(&k), sub_item.clone(), value_item(&sub)], &["|v"]);
    assert_eq!(needs, vec!["sub -> k".to_string(), "v -> k".to_string(), "v -> sub".to_string()]);
    set_dword(&k, "x", 1);
    assert_eq!(links(vec![key_item(&k), sub_item.clone(), value_item(&sub)], &["|v"]).0, v("v -> sub"));
    registry::delete_key(&k).unwrap();
    // already chosen: not returned
    assert_eq!(links(vec![key_item(&k), value_item(&k)], &["|v", "k"]).0, none);
    // another view or hive is another key
    let mut other_view = k.clone();
    other_view.view = View::V32;
    assert_eq!(links(vec![key_item(&k), value_item(&other_view)], &["|v"]).0, none);
    let mut other_hive = k.clone();
    other_hive.hive = Hive::Hklm;
    assert_eq!(links(vec![key_item(&k), value_item(&other_hive)], &["|v"]).0, none, "HKCU and HKLM shells are unrelated");
    // paths: a file in an absent open folder, in a present one, `a\b` against `a\bc`
    let dir = f.second_dir().join("a").join("b");
    let file = dir.join("x.txt");
    let q = PathBuf::from(r"C:\q\1");
    let d_item = path_item(&dir, PathKind::Dir, q.clone(), 1);
    let f_item = path_item(&file, PathKind::File, q.clone(), 1);
    assert_eq!(links(vec![d_item.clone(), f_item.clone()], &["x.txt"]).0, v("x.txt -> b"));
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(links(vec![d_item.clone(), f_item.clone()], &["x.txt"]).0, none, "a present folder is never pulled");
    fs::remove_dir_all(f.second_dir().join("a")).unwrap();
    let near = path_item(&f.second_dir().join("a").join("bc").join("x.txt"), PathKind::File, q.clone(), 1);
    assert_eq!(links(vec![d_item.clone(), near], &["x.txt"]).0, none, "a\\b does not hold a\\bc");
    // a service and a task whose program sits in a folder that stays removed
    let exe = dir.join("svc.exe");
    let node = RegNode {
        name: "Svc".into(),
        values: vec![dword("Type", 16), RegVal { name: "ImagePath".into(), kind: 1, data: format!("\"{}\"\0", exe.display()).encode_utf16().flat_map(u16::to_le_bytes).collect() }],
        keys: vec![],
    };
    let svc = rec(Target::Service { name: "Svc".into() }, None, Some(Ident::Service { node, running: None }), 1);
    let task = rec(Target::Task { path: r"\Synth\T".into() }, None, Some(Ident::Task { xml: String::new(), actions: vec![format!("\"{}\" /go", exe.display())], enabled: true }), 1);
    let (needs, uses) = links(vec![d_item.clone(), svc.clone(), task.clone()], &["svc"]);
    assert_eq!((needs, uses), (none.clone(), v("svc -> b")), "the service's exe is in the open folder");
    let (_, uses) = links(vec![d_item.clone(), svc, task], &["t"]);
    assert_eq!(uses, v("t -> b"), "the task's action too");
    let (_, uses) = links(vec![d_item.clone(), rec(Target::Service { name: "Svc".into() }, None, None, 1)], &["svc"]);
    assert_eq!(uses, none, "no backup, no hint");
    let (_, uses) = links(vec![d_item, f_item], &["x.txt"]);
    assert_eq!(uses, none, "a file is not a service");
}

#[test]
fn value_needs_its_absent_key() {
    let f = Fixture::new();
    let k = synth(&f, "Prod");
    set_dword(&k, "keep", 9);
    set_dword(&k, "v", 1);
    let node = registry::capture(&k).unwrap();
    registry::delete_key(&k).unwrap();
    let op = with_items(
        &f,
        applied(&f),
        vec![
            rec(Target::RegKey { key: k.clone() }, None, Some(Ident::Key { node }), 0),
            // a revert: `v` was 2 and apply set it to 1
            rec(Target::RegRevert { key: k.clone(), name: "v".into(), previous: dword("v", 1) }, None, Some(Ident::Value { val: dword("v", 2) }), 0),
        ],
    );
    let (kid, rid) = (item(&op, "prod").candidate_id.clone(), item(&op, "|v").candidate_id.clone());
    let bytes = manifest_bytes(&f, &op);
    let e = err(ops::restore_items(&f.env, &op.id, &seen_ids(&op, &[&rid])));
    assert_eq!(e, format!("{}{kid}", ops::RESTORE_NEEDS));
    assert!(!registry::exists(&k), "nothing was written");
    assert_eq!(manifest_bytes(&f, &op), bytes);
    let r = ops::restore_items(&f.env, &op.id, &seen_ids(&op, &[&rid, &kid])).unwrap();
    assert_eq!(item(&r, "prod").restore, Some(RestoreStatus::Restored));
    assert_eq!(item(&r, "|v").restore, Some(RestoreStatus::Restored), "{:?}", item(&r, "|v").restore_detail);
    assert_eq!(registry::read_value(&k, "v").unwrap().data, 2u32.to_le_bytes(), "the revert was undone after the key came back");
    assert_eq!(registry::read_value(&k, "keep").unwrap().data, 9u32.to_le_bytes());
}

#[test]
fn value_into_a_present_key_does_not_pull_it() {
    let f = Fixture::new();
    let k = synth(&f, "Prod");
    set_dword(&k, "keep", 9);
    set_dword(&k, "v", 1);
    let node = registry::capture(&k).unwrap();
    registry::delete_key(&k).unwrap();
    let op = with_items(
        &f,
        applied(&f),
        vec![
            rec(Target::RegKey { key: k.clone() }, None, Some(Ident::Key { node }), 0),
            rec(Target::RegRevert { key: k.clone(), name: "v".into(), previous: dword("v", 1) }, None, Some(Ident::Value { val: dword("v", 2) }), 0),
        ],
    );
    // a reinstall made the key again, with only the value the revert had written
    set_dword(&k, "v", 1);
    let rid = item(&op, "|v").candidate_id.clone();
    let r = ops::restore_items(&f.env, &op.id, &seen_ids(&op, &[&rid])).unwrap();
    assert_eq!(item(&r, "|v").restore, Some(RestoreStatus::Restored));
    assert_eq!(registry::read_value(&k, "v").unwrap().data, 2u32.to_le_bytes());
    assert!(registry::read_value(&k, "keep").is_err(), "the old backup of the key is not merged into the new key");
    assert!(item(&r, "prod").restore.is_none(), "the key item is still open");
}

#[test]
fn key_restore_settles_values_inside() {
    let f = Fixture::new();
    let (k, sub) = (synth(&f, "Prod"), synth(&f, "Prod").child("Sub"));
    set_dword(&k, "v", 1);
    set_dword(&sub, "s", 2);
    let node = registry::capture(&k).unwrap();
    let sub_node = node.keys[0].clone();
    registry::delete_key(&k).unwrap();
    // the value and the subkey were removed before the key in the same apply: the key's backup (a scan time capture) still holds them
    let op = with_items(
        &f,
        applied(&f),
        vec![
            rec(Target::RegValue { key: k.clone(), name: "v".into() }, None, Some(Ident::Value { val: dword("v", 1) }), 0),
            rec(Target::RegKey { key: sub.clone() }, None, Some(Ident::Key { node: sub_node }), 0),
            rec(Target::RegKey { key: k.clone() }, None, Some(Ident::Key { node }), 0),
        ],
    );
    let kid = op.items.iter().find(|i| matches!(&i.target, Target::RegKey { key } if key.same(&k))).unwrap().candidate_id.clone();
    let r = ops::restore_items(&f.env, &op.id, &seen_ids(&op, &[&kid])).unwrap();
    let by = |pred: &dyn Fn(&Target) -> bool| r.items.iter().find(|i| pred(&i.target)).unwrap();
    for i in [by(&|t| matches!(t, Target::RegValue { key, .. } if key.same(&k))), by(&|t| matches!(t, Target::RegKey { key } if key.same(&sub)))] {
        assert_eq!((i.restore, i.restore_detail.as_deref()), (Some(RestoreStatus::Restored), Some(ops::RESTORED_WITH_KEY)), "{}", i.candidate_id);
        assert!(i.restore_ms.is_some());
    }
    assert_eq!(by(&|t| matches!(t, Target::RegKey { key } if key.same(&k))).restore_detail, None);
    // a value that is not as it was backed up is not settled
    let f2 = Fixture::new();
    let k2 = synth(&f2, "Prod");
    set_dword(&k2, "v", 1);
    let node = registry::capture(&k2).unwrap();
    registry::delete_key(&k2).unwrap();
    let op = with_items(
        &f2,
        applied(&f2),
        vec![rec(Target::RegValue { key: k2.clone(), name: "v".into() }, None, Some(Ident::Value { val: dword("v", 5) }), 0), rec(Target::RegKey { key: k2.clone() }, None, Some(Ident::Key { node }), 0)],
    );
    let kid = op.items.iter().find(|i| matches!(&i.target, Target::RegKey { key } if key.same(&k2))).unwrap().candidate_id.clone();
    let r = ops::restore_items(&f2.env, &op.id, &seen_ids(&op, &[&kid])).unwrap();
    assert!(r.items.iter().find(|i| matches!(&i.target, Target::RegValue { key, .. } if key.same(&k2))).unwrap().restore.is_none());
}

fn attrs(p: &Path) -> u32 {
    fs::metadata(p).unwrap().file_attributes()
}

/// A folder item D (hidden, with an alternate stream) and a file item F that lay inside it, removed by two applies: F first, then D.
fn folder_and_file(f: &Fixture) -> (Operation, PathBuf, PathBuf) {
    let base = applied(f);
    let d = user_programs(&f.env).join("Synth App");
    let file = d.join("f.txt");
    let q = op_dir(f, &base).join("q");
    fs::create_dir_all(&q).unwrap();
    let (qd, qf) = (q.join("100_Synth App"), q.join("101_f.txt"));
    fs::create_dir_all(&qd).unwrap();
    fs::write(&qf, b"file").unwrap();
    assert!(std::process::Command::new("attrib").arg("+h").arg(&qd).status().unwrap().success());
    fs::write(format!("{}:note", qd.display()), b"stream").unwrap();
    let op = with_items(f, base, vec![path_item(&file, PathKind::File, qf, 0), path_item(&d, PathKind::Dir, qd, 0)]);
    (op, d, file)
}

#[test]
fn file_needs_its_absent_folder() {
    let f = Fixture::new();
    let (op, d, file) = folder_and_file(&f);
    let (fid, did) = (item(&op, "f.txt").candidate_id.clone(), item(&op, "synth app").candidate_id.clone());
    let (bytes, q) = (manifest_bytes(&f, &op), q_files(&f, &op));
    let e = err(ops::restore_items(&f.env, &op.id, &seen_ids(&op, &[&fid])));
    assert_eq!(e, format!("{}{did}", ops::RESTORE_NEEDS));
    assert_eq!((manifest_bytes(&f, &op), q_files(&f, &op)), (bytes, q), "refused: nothing changed");
    assert!(!d.exists());
    // with both: the folder comes back first, whole, with what only it carries
    let r = ops::restore_items(&f.env, &op.id, &seen_ids(&op, &[&fid, &did])).unwrap();
    assert_eq!((item(&r, "f.txt").restore, item(&r, "synth app").restore), (Some(RestoreStatus::Restored), Some(RestoreStatus::Restored)), "{:?}", r.items.iter().map(|i| &i.restore_detail).collect::<Vec<_>>());
    assert_eq!(fs::read(&file).unwrap(), b"file");
    assert_ne!(attrs(&d) & 2, 0, "the folder's own hidden attribute survived");
    assert_eq!(fs::read(format!("{}:note", d.display())).unwrap(), b"stream", "and its alternate stream");
    // the folder was recreated by hand (a reinstall): the file goes into it, and the folder item stays open
    let g = Fixture::new();
    let (op, d, file) = folder_and_file(&g);
    fs::create_dir_all(&d).unwrap();
    let fid = item(&op, "f.txt").candidate_id.clone();
    let r = ops::restore_items(&g.env, &op.id, &seen_ids(&op, &[&fid])).unwrap();
    assert_eq!(item(&r, "f.txt").restore, Some(RestoreStatus::Restored));
    assert_eq!(fs::read(&file).unwrap(), b"file");
    assert!(item(&r, "synth app").restore.is_none(), "the present folder was not pulled in");
    assert_eq!(attrs(&d) & 2, 0, "the old folder was not merged into the new one");
}

#[test]
fn interrupted_restore_settles() {
    let f = Fixture::new();
    let op = applied(&f);
    let ini = item(&op, "config.ini");
    let path = notes_dir(&f.env).join("config.ini");
    // the payload went back before the crash; the outcome was never saved (the intent was)
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::rename(ini.quarantine.as_ref().unwrap(), &path).unwrap();
    let mut o = ops::load(&f.env, &op.id).unwrap();
    o.items.iter_mut().find(|i| i.candidate_id.ends_with("config.ini")).unwrap().restore_ms = Some(5);
    ops::save(&f.env, &o).unwrap();
    // retention does not delete a half done restore, however old
    let far = uni_core::now_ms() + ops::RETENTION_MS * 2;
    assert!(ops::retention(&f.env, None, far).unwrap().purged.is_empty());
    let r = ops::restore_items(&f.env, &op.id, &seen(&o, &["config.ini"])).unwrap();
    let i = item(&r, "config.ini");
    assert_eq!((i.restore, i.restore_detail.as_deref()), (Some(RestoreStatus::Restored), Some(ops::RESTORE_RECOVERED)));
    assert_eq!(fs::read(&path).unwrap(), b"[x]\n");

    // purge settles it as well
    let g = Fixture::new();
    let op = applied(&g);
    let path = notes_dir(&g.env).join("config.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::rename(item(&op, "config.ini").quarantine.as_ref().unwrap(), &path).unwrap();
    let mut o = ops::load(&g.env, &op.id).unwrap();
    o.items.iter_mut().find(|i| i.candidate_id.ends_with("config.ini")).unwrap().restore_ms = Some(5);
    ops::save(&g.env, &o).unwrap();
    let p = ops::purge(&g.env, &op.id).unwrap();
    assert_eq!(item(&p, "config.ini").restore, Some(RestoreStatus::Restored));
    assert_eq!(item(&p, "config.ini").restore_detail.as_deref(), Some(ops::RESTORE_RECOVERED));

    // another object at the path (a reinstall): not settled from the disk; restored again it is compared, never overwritten
    let h = Fixture::new();
    let op = applied(&h);
    let path = notes_dir(&h.env).join("config.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"a new file").unwrap();
    let mut o = ops::load(&h.env, &op.id).unwrap();
    o.items.iter_mut().find(|i| i.candidate_id.ends_with("config.ini")).unwrap().restore_ms = Some(5);
    ops::save(&h.env, &o).unwrap();
    let r = ops::restore_items(&h.env, &op.id, &seen(&o, &["config.ini"])).unwrap();
    assert_ne!(item(&r, "config.ini").restore, Some(RestoreStatus::Restored), "{:?}", item(&r, "config.ini").restore_detail);
    assert_eq!(fs::read(&path).unwrap(), b"a new file", "the new file is untouched");
    assert!(item(&r, "config.ini").quarantine.as_ref().unwrap().exists(), "the payload is still in quarantine");
}

#[test]
fn all_chosen_are_marked_before_acting_and_outcomes_are_journalled() {
    let f = Fixture::new();
    let op = applied(&f);
    // the second item's destination is taken by another file: its restore ends in a Conflict
    let lnk = item(&op, "desktop\\sandbox notes.lnk");
    let Target::Path { path: lnk_path, .. } = &lnk.target else { panic!() };
    fs::create_dir_all(lnk_path.parent().unwrap()).unwrap();
    fs::write(lnk_path, b"another file").unwrap();
    let r = ops::restore_items(&f.env, &op.id, &seen(&op, &["config.ini", "desktop\\sandbox notes.lnk"])).unwrap();
    let (a, b) = (item(&r, "config.ini"), item(&r, "desktop\\sandbox notes.lnk"));
    assert_eq!(a.restore, Some(RestoreStatus::Restored));
    assert_ne!(b.restore, Some(RestoreStatus::Restored), "{:?}", b.restore_detail);
    assert!(a.restore_ms.is_some() && a.restore_ms == b.restore_ms, "one intent save marked both");
    assert_eq!(fs::read(lnk_path).unwrap(), b"another file");
    let disk = ops::load(&f.env, &op.id).unwrap();
    assert_eq!((item(&disk, "config.ini").restore, item(&disk, "desktop\\sandbox notes.lnk").restore), (a.restore, b.restore), "both outcomes are on disk");
    // the failed one can be chosen again; a chosen item is marked afresh
    let again = ops::restore_items(&f.env, &op.id, &seen(&disk, &["desktop\\sandbox notes.lnk"])).unwrap();
    assert!(item(&again, "desktop\\sandbox notes.lnk").restore_ms >= b.restore_ms);
}

#[test]
fn purge_after_partial_restore() {
    let f = Fixture::new();
    let op = applied(&f);
    ops::restore_items(&f.env, &op.id, &seen(&op, &["config.ini"])).unwrap();
    let p = ops::purge(&f.env, &op.id).unwrap();
    assert!(fs::read(notes_dir(&f.env).join("config.ini")).is_ok(), "the restored file stays");
    assert!(!op_dir(&f, &op).join("q").exists(), "the rest of the backup is gone");
    assert_eq!(err(ops::restore(&f.env, &op.id)), ops::PURGED);
    assert_eq!(err(ops::restore_items(&f.env, &op.id, &seen(&op, &["resources"]))), ops::PURGED);
    assert_eq!(p.status, OpStatus::PartiallyRestored);
    assert_eq!(p.status_detail.as_deref(), Some(ops::SOME_RESTORED));
    assert_eq!(item(&p, "config.ini").restore, Some(RestoreStatus::Restored), "the row keeps its outcome");
}

#[test]
fn restore_service_and_task_one_by_one() {
    let f = Fixture::new();
    let op = applied(&f);
    let svc = item(&op, "service:sandboxnotessvc").candidate_id.clone();
    let task = item(&op, r"task:\sandbox soft\sandbox notes update").candidate_id.clone();
    let r = ops::restore_items(&f.env, &op.id, &seen_ids(&op, &[&svc])).unwrap();
    assert_eq!(item(&r, "service:sandboxnotessvc").restore, Some(RestoreStatus::Restored), "{:?}", item(&r, "service:sandboxnotessvc").restore_detail);
    assert!(item(&r, "notes update").restore.is_none());
    assert_eq!(r.status_detail.as_deref(), Some(ops::SOME_RESTORED));
    assert!(uni_core::sysobj::service(&f.env, "SandboxNotesSvc").unwrap().is_some());
    assert!(uni_core::sysobj::task(&f.env, r"\Sandbox Soft\Sandbox Notes Update").unwrap().is_none(), "the task is still removed");
    let r = ops::restore_items(&f.env, &op.id, &seen_ids(&r, &[&task])).unwrap();
    assert_eq!(item(&r, "notes update").restore, Some(RestoreStatus::Restored));
}

#[test]
fn never_restored_manifest_stays_byte_identical() {
    let f = Fixture::new();
    let op = applied(&f);
    let bytes = manifest_bytes(&f, &op);
    assert!(!String::from_utf8_lossy(&bytes).contains("restoreMs"));
    ops::save(&f.env, &ops::load(&f.env, &op.id).unwrap()).unwrap();
    assert_eq!(manifest_bytes(&f, &op), bytes);
}

#[test]
fn restore_rank_and_status_order_do_not_depend_on_the_request() {
    // Chosen in the opposite order: a folder still comes back before the file inside it.
    let f = Fixture::new();
    let (op, d, file) = folder_and_file(&f);
    let (fid, did) = (item(&op, "f.txt").candidate_id.clone(), item(&op, "synth app").candidate_id.clone());
    let r = ops::restore_items(&f.env, &op.id, &seen_ids(&op, &[&did, &fid])).unwrap();
    assert!(r.items.iter().filter(|i| i.candidate_id == fid || i.candidate_id == did).all(|i| i.restore == Some(RestoreStatus::Restored)));
    assert!(d.is_dir() && file.is_file());
}

#[test]
#[allow(clippy::permissions_set_readonly_false)] // Windows only: clearing the read-only attribute is what is meant
fn restore_refuses_when_the_journal_cannot_be_written() {
    // Journal first: the intent is saved before anything is touched, so a manifest that cannot be written stops the restore with the payload
    // still in quarantine.
    let f = Fixture::new();
    let op = applied(&f);
    let manifest = op_dir(&f, &op).join("manifest.json");
    let mut perm = fs::metadata(&manifest).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&manifest, perm.clone()).unwrap();
    let r = ops::restore_items(&f.env, &op.id, &seen(&op, &["config.ini"]));
    perm.set_readonly(false);
    fs::set_permissions(&manifest, perm).unwrap();
    assert!(r.is_err(), "the intent save failed");
    assert!(item(&op, "config.ini").quarantine.as_ref().unwrap().exists(), "the payload was not moved");
    assert!(!notes_dir(&f.env).join("config.ini").exists());
}

/// Cost of a restore of 300 items (release build): `cargo test --release -p uni-core --test restore -- --ignored --nocapture`; the number is in
/// docs/architecture.md.
#[test]
#[ignore = "a measurement, not a check"]
fn restore_cost_of_300_items() {
    let f = Fixture::new();
    let base = applied(&f);
    let dir = user_programs(&f.env).join("Many");
    let q = op_dir(&f, &base).join("q");
    fs::create_dir_all(&q).unwrap();
    let extra: Vec<ItemRecord> = (0..300)
        .map(|n| {
            let qp = q.join(format!("{}_f{n}.txt", 1000 + n));
            fs::write(&qp, b"x").unwrap();
            path_item(&dir.join(format!("f{n}.txt")), PathKind::File, qp, 0)
        })
        .collect();
    let op = with_items(&f, base, extra);
    let all: Vec<SeenItem> = op.items.iter().filter(|i| i.candidate_id.contains("many")).map(|i| SeenItem { id: i.candidate_id.clone(), at_ms: i.at_ms }).collect();
    let before = manifest_bytes(&f, &op);
    let other = uni_core::store::other_reader(&f.env);
    let t = std::time::Instant::now();
    let preview = ops::restore_check::routed(&f.env, &other, &op.id, false, &all, false).unwrap();
    eprintln!("restore_check of {} items: {:?}", all.len(), t.elapsed());
    assert_eq!(preview.rows.len(), all.len());
    assert!(preview.rows.iter().all(|r| r.state == ops::restore_check::State::Ready));
    assert_eq!(manifest_bytes(&f, &op), before);
    assert!(!dir.exists());
    let t = std::time::Instant::now();
    let r = ops::restore_items(&f.env, &op.id, &all).unwrap();
    eprintln!("restore_items of {} items: {:?} (manifest {} bytes)", all.len(), t.elapsed(), manifest_bytes(&f, &op).len());
    assert!(r.items.iter().filter(|i| i.candidate_id.contains("many")).all(|i| i.restore == Some(RestoreStatus::Restored)));
}
