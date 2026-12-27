//! Historical JSON is independent of the current writer. All paths and registry entries are fixtures.
mod common;

use common::Fixture;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use uni_core::env::Env;
use uni_core::model::{HistoryEntry, SeenItem, Target};
use uni_core::ops::restore_check::{Reason, State, routed};
use uni_core::{batch, ops, paths, sandbox, startup, store};

fn sample(key: &str) -> Value {
    let mut fixtures: Value =
        serde_json::from_str(include_str!("fixtures/history_compat.json")).unwrap();
    fixtures.get_mut(key).unwrap().take()
}

fn fixture_store(f: &Fixture, protected: bool) -> Env {
    if protected {
        store::open(&f.env).unwrap()
    } else {
        f.env.clone()
    }
}

fn write(env: &Env, file: &str, data: &Value) -> PathBuf {
    assert!(env.sandbox);
    let path = env.data_dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, serde_json::to_vec_pretty(data).unwrap()).unwrap();
    path
}

fn read_only(f: &Fixture, files: &[&Path], check: impl FnOnce()) {
    let bytes = || {
        files
            .iter()
            .map(|p| fs::read(p).unwrap())
            .collect::<Vec<_>>()
    };
    let tree = common::snapshot(f);
    let originals = bytes();
    check();
    assert_eq!(bytes(), originals);
    assert_eq!(common::snapshot(f), tree);
}

fn bind(item: &mut Value, path: &Path) -> SeenItem {
    item["target"]["path"] = json!(path);
    let target: Target = serde_json::from_value(item["target"].clone()).unwrap();
    let id = ops::target_key(&target);
    item["candidateId"] = json!(id);
    SeenItem {
        id,
        at_ms: item["atMs"].as_u64().unwrap(),
    }
}

#[test]
fn legacy_payload_and_permanent_d2_keep_distinct_restore_contracts() {
    for protected in [false, true] {
        let f = Fixture::new();
        let other = store::other_reader(&f.env);
        let env = fixture_store(&f, protected);
        let dir = sandbox::notes_dir(&env);
        let mut old = sample("operation");
        let target = dir.join("old.txt");
        let seen = bind(&mut old["items"][0], &target);
        let payload = env.data_dir.join("operations/op-150/q/old");
        fs::create_dir_all(payload.parent().unwrap()).unwrap();
        fs::write(&payload, b"data").unwrap();
        old["items"][0]["quarantine"] = json!(payload);
        let first = write(&env, "operations/op-150/manifest.json", &old);
        let mut d2 = sample("operation");
        d2["id"] = json!("op-170");
        d2["createdMs"] = json!(170);
        d2["items"][0] = sample("d2");
        let permanent = bind(&mut d2["items"][0], &dir.join("permanent.txt"));
        let second = write(&env, "operations/op-170/manifest.json", &d2);

        read_only(&f, &[&first, &second, &payload], || {
            let history = ops::combined_history(&f.env, &other).unwrap();
            let [HistoryEntry::Ok { op: gone }, HistoryEntry::Ok { op: kept }] = &history[..]
            else {
                panic!("unexpected history: {history:?}");
            };
            assert_eq!((gone.protected, kept.protected), (protected, protected));
            assert_eq!(gone.recovery.as_ref().unwrap().permanent, 1);
            assert!(!gone.has_backup);
            assert_eq!((kept.backup_bytes, kept.has_backup), (4, true));
            let (op, source) = ops::load_routed(&f.env, &other, "op-150").unwrap();
            assert_eq!(source, protected);
            assert!(!op.volume_policy && op.items[0].payload_id.is_none());
            let preview = |connected| {
                routed(
                    &f.env,
                    &other,
                    &op.id,
                    protected,
                    std::slice::from_ref(&seen),
                    connected,
                )
                .unwrap()
            };
            if protected {
                let row = &preview(false).rows[0];
                assert_eq!(
                    (row.state, row.reason),
                    (State::Unavailable, Reason::Helper)
                );
            }
            assert_eq!(preview(protected).rows[0].state, State::Ready);
            assert_eq!(paths::look_link(&target), paths::Look::Absent);
            let result = routed(&f.env, &other, "op-170", protected, &[permanent], protected);
            assert_eq!(result.unwrap_err().0, ops::RESTORE_UNKNOWN);
        });
    }
}

#[test]
fn secondary_backup_on_an_absent_volume_has_no_local_fallback() {
    // Use an unassigned letter so even the root probe cannot follow an existing user volume.
    let drives = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    assert_ne!(drives, 0);
    let letter = (b'D'..=b'Z')
        .rev()
        .find(|c| drives & (1 << (c - b'A')) == 0)
        .expect("an unused letter");
    let target = PathBuf::from(format!(r"{}:\Compat\offline.bin", char::from(letter)));
    for protected in [false, true] {
        let f = Fixture::new();
        let env = fixture_store(&f, protected);
        let mut op = sample("operation");
        op["schema"] = json!(5);
        op["volumePolicy"] = json!(true);
        op["items"][0] = sample("secondary");
        let item = &mut op["items"][0];
        let seen = bind(item, &target);
        fs::create_dir_all(&env.data_dir).unwrap();
        let store_id = paths::file_id(&env.data_dir).unwrap();
        item["volumeBackup"]["protected"] = json!(protected);
        item["volumeBackup"]["store"] = json!(store_id);
        for key in [
            "/payloadId",
            "/volumeBackup/source/object",
            "/volumeBackup/source/parent",
            "/volumeBackup/vault",
        ] {
            item.pointer_mut(key).unwrap()["volume"] = json!(store_id.volume ^ 1);
        }
        let file = write(&env, "operations/op-150/manifest.json", &op);
        read_only(&f, &[&file], || {
            let other = store::other_reader(&f.env);
            let (loaded, source) = ops::load_routed(&f.env, &other, "op-150").unwrap();
            assert!(loaded.volume_policy && loaded.items[0].volume_backup.is_some());
            assert_eq!(source, protected);
            assert_eq!(ops::summary(&loaded).backup_bytes, 8);
            let check = routed(&f.env, &other, &loaded.id, protected, &[seen], protected).unwrap();
            assert_eq!(
                (check.rows[0].state, check.rows[0].reason),
                (State::Unavailable, Reason::VolumeOffline)
            );
        });
        // A downgrade must never reinterpret the same volume slot as primary quarantine.
        op["schema"] = json!(2);
        let invalid = write(&env, "operations/op-150/manifest.json", &op);
        read_only(&f, &[&invalid], || {
            let other = store::other_reader(&f.env);
            let result = ops::load_routed(&f.env, &other, "op-150");
            assert_eq!(result.unwrap_err().0, uni_core::volume::UNSAFE);
            let check = routed(&f.env, &other, "op-150", protected, &[], true);
            assert_eq!(check.unwrap_err().0, uni_core::volume::UNSAFE);
        });
    }
}

#[test]
fn a_newer_schema_is_visible_but_never_treated_as_an_empty_success() {
    let f = Fixture::new();
    let protected = store::open(&f.env).unwrap();
    let other = store::other_reader(&f.env);
    let mut op = sample("operation");
    op["schema"] = json!(99);
    let user = write(&f.env, "operations/op-150/manifest.json", &op);
    op["id"] = json!("op-151");
    let machine = write(&protected, "operations/op-151/manifest.json", &op);
    read_only(&f, &[&user, &machine], || {
        let rows = ops::combined_history(&f.env, &other).unwrap();
        assert_eq!(rows.len(), 2);
        for (row, expected, store) in [(&rows[0], "op-151", true), (&rows[1], "op-150", false)] {
            let HistoryEntry::Broken {
                id,
                error,
                protected,
                ..
            } = row
            else {
                panic!("{row:?}")
            };
            assert_eq!((id.as_str(), *protected), (expected, store));
            assert!(error.contains("newer version"));
            assert_eq!(ops::load_routed(&f.env, &other, id).unwrap_err().0, *error);
            let result = routed(&f.env, &other, id, store, &[], true);
            assert_eq!(result.unwrap_err().0, *error);
        }
    });
}

#[test]
fn interrupted_queues_with_or_without_a_receipt_do_not_guess_a_result() {
    for protected in [false, true] {
        let f = Fixture::new();
        let env = fixture_store(&f, protected);
        let other = store::other_reader(&f.env);
        let mut queue = sample("batch");
        // Use the current boot so the missing operation is the only uncertainty.
        let now = uni_core::now_ms();
        queue["createdMs"] = json!(now);
        let legacy = write(&env, "batches/b-150.json", &queue);
        queue["id"] = json!("b-210");
        queue["items"][0]["run"] = sample("receipt");
        queue["items"][0]["run"]["endedMs"] = json!(now);
        let receipt = write(&env, "batches/b-210.json", &queue);
        read_only(&f, &[&legacy, &receipt], || {
            for (id, has_run) in [("b-150", false), ("b-210", true)] {
                let b = batch::load(&env, id).unwrap();
                assert_eq!(b.items[0].run.is_some(), has_run);
                let s = batch::summary(&f.env, &other, id).unwrap();
                assert_eq!(s.reason, batch::Reason::Interrupted);
                assert_eq!(s.items[0].state, batch::State::Uncertain);
                assert_eq!(s.items[0].reason, batch::Reason::MissingOperation);
                assert!(!s.can_continue);
                assert_eq!(s.items[1].state, batch::State::NotStarted);
            }
        });
    }
}

#[test]
fn legacy_startup_changes_stay_visible_without_undo() {
    for protected in [false, true] {
        let f = Fixture::new();
        sandbox::seed_startup(&f.env).unwrap();
        let env = fixture_store(&f, protected);
        let entry = startup::list(&f.env, None)
            .unwrap()
            .entries
            .into_iter()
            .find(|e| e.name == "Sandbox Startup App")
            .unwrap();
        let mut record = sample("startup");
        record["entry"] = json!(entry.id);
        let legacy = write(&env, "startup/sc-210.json", &record);
        let inspect = |partial| {
            let history = startup::history(&f.env);
            assert_eq!(history.partial, partial);
            assert_eq!(history.rows.len(), 1);
            let row = &history.rows[0];
            assert_eq!(row.protected, protected);
            let expected = if partial {
                startup::HistoryReason::Incomplete
            } else {
                startup::HistoryReason::Legacy
            };
            assert_eq!(row.states.reason, expected);
            assert!(row.undo.is_none());
        };
        read_only(&f, &[&legacy], || inspect(false));
        record["id"] = json!("sc-211");
        record["atMs"] = json!(211);
        record["schema"] = json!(99);
        let future = write(&env, "startup/sc-211.json", &record);
        read_only(&f, &[&legacy, &future], || inspect(true));
    }
}
