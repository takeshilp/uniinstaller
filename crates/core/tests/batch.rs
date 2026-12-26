#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
mod common;
use common::Fixture;
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::*;
use uni_core::{Error, batch, ops, registry};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";
const SUITE: &str = "HKCU64:SandboxSuite";
const SHARED: &str = "HKCU64:SandboxSharedTool";
const ORPHAN: &str = "HKCU64:SandboxOrphan";

fn opts(timeout_ms: u64) -> RunOptions {
    RunOptions { timeout: Duration::from_millis(timeout_ms), show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn cmd(f: &Fixture) -> String {
    format!("\"{}\"", f.env.folders.system_dir.join("cmd.exe").display())
}

/// Registers `HKCU64:<key>` with a name and an uninstall command line; returns its app id.
fn program(f: &Fixture, key: &str, name: &str, cmdline: &str) -> String {
    let k = registry::create(&f.env.uninstall_roots[0].child(key), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", name, false).unwrap();
    registry::set_string(&k, "UninstallString", cmdline, false).unwrap();
    format!("HKCU64:{key}")
}

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// prepare + create, with the real begin and run_native.
fn batch_of(f: &Fixture, list: &[&str]) -> Batch {
    let entries = batch::prepare(&f.env, &ids(list), false);
    batch::create(&f.env, &entries, false, false).unwrap()
}

fn run_plain(f: &Fixture, b: &mut Batch, hidden_ok: bool, timeout_ms: u64) {
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    let o = opts(timeout_ms);
    batch::run(&f.env, b, &stop, &after, |it| ops::begin(&f.env, &it.app_id, hidden_ok), |_, op| ops::run_native(&f.env, &op.id, &o), |_, _| {}).unwrap();
}

fn notes_exe(f: &Fixture) -> std::path::PathBuf {
    notes_dir(&f.env).join("Sandbox Notes.exe")
}

fn untouched(b: &Batch, i: usize) {
    let it = &b.items[i];
    assert!(it.op_id.is_none() && it.status.is_none() && it.skipped.is_none(), "{it:?}");
}

#[test]
fn saving_a_queue_and_its_manifest_never_writes_through_old_temp_names() {
    let f = Fixture::new();
    let b = batch_of(&f, &[NOTES]);
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let outside = f.env.data_dir.join("unrelated.txt");
    fs::write(&outside, b"keep").unwrap();
    let queue_tmp = f.env.data_dir.join("batches").join(format!("{}.json.tmp", b.id));
    let operation_tmp = f.env.data_dir.join("operations").join(&op.id).join("manifest.json.tmp");
    fs::hard_link(&outside, &queue_tmp).unwrap();
    fs::hard_link(&outside, &operation_tmp).unwrap();
    batch::save(&f.env, &b).unwrap();
    ops::save(&f.env, &op).unwrap();
    for p in [&outside, &queue_tmp, &operation_tmp] {
        assert!(fs::read(p).is_ok_and(|bytes| bytes == b"keep"), "changed {}", p.display());
    }
    assert_eq!(batch::load(&f.env, &b.id).unwrap(), b);
    assert_eq!(ops::load(&f.env, &op.id).unwrap().app.id, NOTES);
}

/// `prepare` reads the registry program list once for all its ids; every entry is what the per-id `ops::describe` makes of the same id: registry programs
/// (with and without a command), a missing id, a package id, a Scoop id and a duplicate.
#[test]
fn prepare_with_snapshot_equals_describe() {
    let f = Fixture::new();
    let a = program(&f, "SnapA", "Snap A", &cmd(&f));
    let b = program(&f, "SnapB", "Snap B", &cmd(&f));
    let k = registry::create(&f.env.uninstall_roots[0].child("SnapNoCommand"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", "Snap No Command", false).unwrap();
    let list = ids(&[&a, NOTES, "HKCU64:NotListed", &a, "HKCU64:SnapNoCommand", "msix:Nobody_8wekyb3d8bbwe", "scoop:nothing", &b, SUITE]);
    let got = batch::prepare(&f.env, &list, false);
    let mut want_ids: Vec<&String> = Vec::new();
    for id in &list {
        if !want_ids.contains(&id) {
            want_ids.push(id);
        }
    }
    assert_eq!(got.iter().map(|e| &e.app_id).collect::<Vec<_>>(), want_ids, "the given order, no duplicates");
    for e in &got {
        match ops::describe(&f.env, &e.app_id) {
            Err(_) => assert!(e.app.is_none() && e.excluded.as_deref() == Some(batch::GONE), "{}", e.app_id),
            Ok(d) => {
                assert_eq!(serde_json::to_value(&e.app).unwrap(), serde_json::to_value(&d.app).unwrap(), "{}", e.app_id);
                assert_eq!(serde_json::to_value(&e.launch).unwrap(), serde_json::to_value(&d.launch).unwrap(), "{}", e.app_id);
                assert_eq!(e.excluded, d.launch_error.filter(|_| d.launch.is_none()), "{}", e.app_id);
            }
        }
    }
    let by = |id: &str| got.iter().find(|e| e.app_id == id).unwrap();
    assert!(by(&a).launch.is_some() && by(&b).launch.is_some() && by(NOTES).launch.is_some());
    assert!(by("HKCU64:NotListed").app.is_none() && by("HKCU64:SnapNoCommand").excluded.is_some() && by("HKCU64:SnapNoCommand").app.is_some());
    assert!(by("msix:Nobody_8wekyb3d8bbwe").app.is_none() && by("scoop:nothing").app.is_none());
}

#[test]
fn prepare_lists_commands_and_exclusions() {
    let f = Fixture::new();
    let me = program(&f, "SandboxSelf", "Sandbox Self", &format!("{} /c exit 0", cmd(&f)));
    let exe_dir = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    registry::set_string(&registry::create(&f.env.uninstall_roots[0].child("SandboxSelf"), KEY_ALL_ACCESS).unwrap(), "InstallLocation", &exe_dir.to_string_lossy(), false).unwrap();
    let list = ids(&[NOTES, "HKCU64:SandboxSystemComponent", &me, NOTES, "HKCU64:NoSuchProgram"]);
    let e = batch::prepare(&f.env, &list, false);
    assert_eq!(e.iter().map(|x| x.app_id.as_str()).collect::<Vec<_>>(), [NOTES, "HKCU64:SandboxSystemComponent", me.as_str(), "HKCU64:NoSuchProgram"], "order kept, duplicate dropped");
    assert_eq!(e[0].launch, ops::describe(&f.env, NOTES).unwrap().launch);
    assert!(e[0].launch.is_some() && e[0].excluded.is_none() && e[0].app.is_some());
    assert_eq!(e[1].excluded.as_deref(), Some("no uninstall command"));
    assert!(e[1].launch.is_none());
    assert_eq!(e[2].excluded.as_deref(), Some(ops::SELF));
    assert!(e[2].launch.is_none() && e[2].app.is_some());
    assert_eq!(e[3].excluded.as_deref(), Some(batch::GONE));
    assert!(e[3].app.is_none() && e[3].launch.is_none());
    // the refactored check in `begin` still refuses it
    assert_eq!(ops::begin(&f.env, &me, false).unwrap_err(), Error(ops::SELF.into()));
    // nothing runnable: no record is written
    assert_eq!(batch::create(&f.env, &e[1..], false, false).unwrap_err(), Error(batch::NOTHING.into()));
    assert!(batch::interrupted(&f.env).unwrap().is_empty());
    assert!(!f.env.data_dir.join("batches").exists());
}

#[test]
fn queue_runs_in_order_past_failures() {
    let f = Fixture::new();
    let junk = f.second_dir().join("broken.exe");
    fs::write(&junk, b"not an executable").unwrap();
    let broken = program(&f, "QBroken", "Q Broken", &format!("\"{}\"", junk.display()));
    let cancel = program(&f, "QCancel", "Q Cancel", &format!("{} /c exit 1602", cmd(&f)));
    let reboot = program(&f, "QReboot", "Q Reboot", &format!("{} /c exit 3010", cmd(&f)));
    let mut b = batch_of(&f, &[&broken, &cancel, &reboot, ORPHAN, NOTES]);
    run_plain(&f, &mut b, false, 60_000);
    let st: Vec<_> = b.items.iter().map(|i| i.status).collect();
    use OpStatus::*;
    assert_eq!(st, [Some(Failed), Some(Failed), Some(Failed), Some(AwaitingReview), Some(AwaitingReview)], "{b:#?}");
    assert!(b.stopped.is_none() && b.ended_ms.is_some() && b.items.iter().all(|i| i.skipped.is_none()));
    assert!(ops::load(&f.env, b.items[0].op_id.as_deref().unwrap()).unwrap().native.unwrap().launch_error.is_some());
    // one at a time: each run starts after the previous one ended
    let runs: Vec<NativeRun> = b.items.iter().map(|i| ops::load(&f.env, i.op_id.as_deref().unwrap()).unwrap().native.unwrap()).collect();
    for w in runs.windows(2) {
        assert!(w[1].started_ms >= w[0].ended_ms, "{w:?}");
    }
    assert_eq!(batch::load(&f.env, &b.id).unwrap(), b);
    let history = ops::history(&f.env).unwrap();
    for i in &b.items {
        assert!(history.iter().any(|h| matches!(h, HistoryEntry::Ok { op } if Some(&op.id) == i.op_id.as_ref())), "{i:?}");
    }
}

#[test]
fn still_running_stops_the_queue() {
    let f = Fixture::new();
    let slow = program(&f, "QSlow", "Q Slow", &format!("{} /c ping -n 6 127.0.0.1", cmd(&f)));
    let mut b = batch_of(&f, &[&slow, NOTES]);
    run_plain(&f, &mut b, false, 300);
    assert!(ops::load(&f.env, b.items[0].op_id.as_deref().unwrap()).unwrap().native.unwrap().timed_out);
    assert_eq!(b.stopped, Some(BatchStop::StillRunning {}));
    assert!(b.ended_ms.is_some());
    untouched(&b, 1);
    assert!(notes_exe(&f).exists() && registry::exists(&f.env.uninstall_roots[0].child("SandboxNotes")));
    assert_eq!(ops::history(&f.env).unwrap().len(), 1);
}

#[test]
fn stop_after_and_restart() {
    // (a) "stop after this program" set during the first run
    let f = Fixture::new();
    let mut b = batch_of(&f, &[NOTES, SUITE]);
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    let o = opts(60_000);
    batch::run(
        &f.env,
        &mut b,
        &stop,
        &after,
        |it| ops::begin(&f.env, &it.app_id, false),
        |_, op| {
            let r = ops::run_native(&f.env, &op.id, &o);
            after.store(true, SeqCst);
            r
        },
        |_, _| {},
    )
    .unwrap();
    assert_eq!(b.stopped, Some(BatchStop::User {}));
    assert!(b.items[0].status.is_some() && b.ended_ms.is_some());
    untouched(&b, 1);
    assert!(registry::exists(&f.env.uninstall_roots[0].child("SandboxSuite")));

    // (b) an uninstaller that started a restart: the queue stops, the record stays open for the next start
    let f = Fixture::new();
    let restart = program(&f, "QRestart", "Q Restart", &format!("{} /c exit 1641", cmd(&f)));
    let mut b = batch_of(&f, &[&restart, NOTES]);
    run_plain(&f, &mut b, false, 60_000);
    assert_eq!(b.stopped, Some(BatchStop::Restart {}));
    assert!(b.ended_ms.is_none());
    untouched(&b, 1);
    assert!(notes_exe(&f).exists());
    assert_eq!(batch::interrupted(&f.env).unwrap(), [b]);

    // (c) "do not wait" pressed while the next program is being prepared: begun, never run
    let f = Fixture::new();
    let mut b = batch_of(&f, &[NOTES, SUITE]);
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    let natives = AtomicUsize::new(0);
    batch::run(
        &f.env,
        &mut b,
        &stop,
        &after,
        |it| {
            let r = ops::begin(&f.env, &it.app_id, false);
            stop.store(true, SeqCst);
            r
        },
        |_, op| {
            natives.fetch_add(1, SeqCst);
            ops::run_native(&f.env, &op.id, &opts(60_000))
        },
        |_, _| {},
    )
    .unwrap();
    assert_eq!(b.stopped, Some(BatchStop::User {}));
    assert_eq!(natives.load(SeqCst), 0);
    let op_id = b.items[0].op_id.clone().expect("begun");
    assert!(b.items[0].status.is_none() && b.items[0].skipped.is_none());
    assert!(ops::load(&f.env, &op_id).unwrap().native.is_none());
    untouched(&b, 1);
    assert!(notes_exe(&f).exists());
}

#[test]
fn unchanged_command_does_not_authorize_a_replacement_or_a_new_hidden_entry() {
    let f = Fixture::new();
    let a = program(&f, "Replace", "Approved", &cmd(&f));
    let h = program(&f, "HiddenLater", "Visible", &cmd(&f));
    let mut b = batch_of(&f, &[&a, &h, NOTES]);
    program(&f, "Replace", "Replacement", &cmd(&f));
    let key = registry::create(&f.env.uninstall_roots[0].child("HiddenLater"), KEY_ALL_ACCESS).unwrap();
    registry::set_dword(&key, "SystemComponent", 1).unwrap();
    let mut started = vec![];
    let mut begun = vec![];
    batch::run(
        &f.env, &mut b, &AtomicBool::new(false), &AtomicBool::new(false),
        |it| {
            begun.push(it.app_id.clone());
            let mut op = ops::begin(&f.env, &it.app_id, true)?;
            // A replacement may also arrive between the live read and the helper's begin.
            if it.app_id == NOTES { op.app.display_version = Some("replaced".into()); }
            Ok(op)
        },
        |it, op| {
            started.push(it.app_id.clone());
            let mut result = op.clone();
            result.native = Some(NativeRun::default());
            Ok(result)
        },
        |_, _| {},
    ).unwrap();
    assert!(started.is_empty(), "{started:?}");
    assert_eq!(begun, [NOTES]);
    assert!(b.items.iter().all(|i| i.skipped.as_deref() == Some(batch::CHANGED)));
}

#[test]
fn inspecting_an_interrupted_queue_does_not_take_a_write_lock_or_race_its_writer() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    let b = batch_of(&f, &[NOTES]);
    let dir = f.env.data_dir.join("batches");
    let lock = dir.join("queue.lock");
    assert!(!lock.exists());
    assert_eq!(batch::interrupted(&f.env).unwrap(), std::slice::from_ref(&b));
    assert!(!lock.exists(), "opening the list must not create a lock");
    // The writer holds just its record before it takes the store lock, and on a busy refusal.
    let held = fs::OpenOptions::new().write(true).create_new(true).share_mode(0)
        .open(dir.join(format!("{}.lock", b.id))).unwrap();
    assert!(batch::interrupted(&f.env).unwrap().is_empty());
    assert_eq!(batch::close(&f.env, &b.id).unwrap_err(), Error(batch::RUNNING.into()));
    assert_eq!(batch::load(&f.env, &b.id).unwrap(), b);
    drop(held);
    assert!(batch::close(&f.env, &b.id).unwrap().dismissed);
}

#[test]
fn only_the_operation_seen_at_begin_may_start_from_the_record() {
    let f = Fixture::new();
    let id = program(&f, "QBind", "Fixture", &format!("{} /c exit 0", cmd(&f)));
    let approved = ops::begin(&f.env, &id, false).unwrap();
    for change in 0..3 {
        let mut stored = approved.clone();
        match change {
            0 => stored.launch.args = "/c exit 1".into(),
            1 => stored.app.display_version = Some("new".into()),
            _ => stored.created_ms += 1,
        }
        ops::save(&f.env, &stored).unwrap();
        let result = ops::run_confirmed_native(&f.env, &approved, &opts(5000));
        assert_eq!(result.unwrap_err(), Error(batch::LIST_CHANGED.into()), "changed record {change} must not start");
        assert!(ops::load(&f.env, &approved.id).unwrap().native.is_none());
    }
    ops::save(&f.env, &approved).unwrap();
    let done = ops::run_confirmed_native(&f.env, &approved, &opts(5000)).unwrap();
    assert_eq!(done.native.unwrap().exit_code, Some(0));
    assert!(ops::run_confirmed_native(&f.env, &approved, &opts(5000)).is_err());
}

#[test]
fn a_live_queue_cannot_be_dismissed_or_replayed_by_a_second_window() {
    let f = Fixture::new();
    let mut b = batch_of(&f, &[NOTES]);
    let mut stale = b.clone();
    let stop = AtomicBool::new(false);
    let mut close_result = None;
    batch::run(
        &f.env, &mut b, &stop, &stop, |it| ops::begin(&f.env, &it.app_id, false),
        |_, _| Err(Error("helper connection lost".into())),
        |b, current| {
            if current.is_some() {
                close_result = Some(batch::close(&f.env, &b.id).map(|_| ()));
            }
        },
    ).unwrap();
    let mut launched = false;
    let result = batch::run(
        &f.env, &mut stale, &stop, &stop,
        |_| { launched = true; Err(Error("replayed".into())) },
        |_, _| panic!("no native call"), |_, _| {},
    );
    assert_eq!(close_result, Some(Err(Error(batch::RUNNING.into()))));
    assert!(result.is_err() && !launched);
    assert_eq!(batch::load(&f.env, &b.id).unwrap(), b);
}

#[test]
fn changed_or_gone_is_skipped() {
    let f = Fixture::new();
    let mut b = batch_of(&f, &[NOTES, SUITE, ORPHAN]);
    // after the confirmation: Suite's command is rewritten, Orphan's entry is gone
    let suite = f.env.uninstall_roots[0].child("SandboxSuite");
    registry::set_string(&registry::create(&suite, KEY_ALL_ACCESS).unwrap(), "UninstallString", &format!("{} /c exit 0", cmd(&f)), false).unwrap();
    registry::delete_key(&f.env.uninstall_roots[0].child("SandboxOrphan")).unwrap();
    run_plain(&f, &mut b, false, 60_000);
    assert!(b.items[0].status.is_some());
    assert_eq!(b.items[1].skipped.as_deref(), Some(batch::CHANGED));
    assert!(b.items[1].op_id.is_none());
    assert!(registry::exists(&suite) && suite_dir(&f.env).join("suite.exe").exists());
    assert_eq!(b.items[2].skipped.as_deref(), Some(batch::GONE));
    assert!(b.items[2].op_id.is_none());
    assert!(b.stopped.is_none() && b.ended_ms.is_some());

    // the command changes between `describe` and `begin`: the operation exists but nothing is run
    let f = Fixture::new();
    let mut b = batch_of(&f, &[NOTES]);
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    let natives = AtomicUsize::new(0);
    batch::run(
        &f.env,
        &mut b,
        &stop,
        &after,
        |it| {
            let mut op = ops::begin(&f.env, &it.app_id, false)?;
            op.launch.args.push_str(" /extra");
            Ok(op)
        },
        |_, op| {
            natives.fetch_add(1, SeqCst);
            Ok(op.clone())
        },
        |_, _| {},
    )
    .unwrap();
    assert!(b.items[0].op_id.is_some());
    assert_eq!(b.items[0].skipped.as_deref(), Some(batch::CHANGED));
    assert_eq!(natives.load(SeqCst), 0);
    assert!(notes_exe(&f).exists());
}

#[test]
fn another_native_client_cannot_overlap_a_queue_even_in_a_different_store() {
    let f = Fixture::new();
    let mut other = f.env.clone();
    other.data_dir = other.data_dir.join("second-store");
    let lease = batch::reserve(&f.env).unwrap();
    let list = batch::prepare(&other, &ids(&[NOTES]), false);
    let mut b = batch::create(&other, &list, false, false).unwrap();
    std::thread::scope(|s| {
        s.spawn(|| {
            let flag = AtomicBool::new(false);
            assert_eq!(batch::run(&other, &mut b, &flag, &flag, |_| panic!("no begin"),
                |_, _| panic!("no native call"), |_, _| {}), Err(Error(batch::RUNNING.into())));
        }).join().unwrap();
    });
    drop(lease);
    assert!(b.ended_ms.is_some());
    untouched(&b, 0);
    let _ready = batch::reserve(&other).unwrap();
}

#[test]
fn losing_the_helper_during_begin_stops_before_the_next_program() {
    let f = Fixture::new();
    let mut b = batch_of(&f, &[NOTES, SUITE]);
    let flag = AtomicBool::new(false);
    let mut began = vec![];
    batch::run(&f.env, &mut b, &flag, &flag, |it| {
        began.push(it.app_id.clone());
        Err(Error(format!("{}: fixture", uni_core::helper::LOST)))
    }, |_, _| panic!("should not launch"), |_, _| {}).unwrap();
    assert_eq!(began, [NOTES]);
    assert!(matches!(b.stopped, Some(BatchStop::Failed { .. })));
    untouched(&b, 1);
}

#[test]
fn begin_and_native_errors() {
    // a hidden program without the confirmation is skipped with the core's own text; the queue goes on
    let f = Fixture::new();
    for root in &f.env.uninstall_roots[..2] {
        registry::set_dword(&registry::create(&root.child("SandboxNotes"), KEY_ALL_ACCESS).unwrap(), "SystemComponent", 1).unwrap();
    }
    let mut b = batch_of(&f, &[NOTES, SUITE]);
    run_plain(&f, &mut b, false, 60_000);
    assert!(b.items[0].skipped.as_deref().unwrap().contains("hidden"), "{:?}", b.items[0]);
    assert!(b.items[0].op_id.is_none());
    assert_eq!(b.items[1].status, Some(OpStatus::AwaitingReview));
    assert!(notes_exe(&f).exists());
    assert_eq!(ops::history(&f.env).unwrap().len(), 1, "a refused begin leaves no record");

    // a native step that fails (the helper connection was lost) stops the queue
    let f = Fixture::new();
    let mut b = batch_of(&f, &[NOTES, SUITE]);
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    batch::run(&f.env, &mut b, &stop, &after, |it| ops::begin(&f.env, &it.app_id, false), |_, _| Err(Error("helper connection lost: test".into())), |_, _| {}).unwrap();
    assert_eq!(b.stopped, Some(BatchStop::Failed { error: "helper connection lost: test".into() }));
    assert!(b.items[0].op_id.is_some() && b.items[0].status.is_none());
    untouched(&b, 1);
    assert!(b.ended_ms.is_some());
}

#[test]
fn crash_points_leave_an_interrupted_record() {
    let f = Fixture::new();
    let mut b = batch_of(&f, &[NOTES, SUITE, ORPHAN]);
    let id = b.id.clone();
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    let o = opts(60_000);
    let mut snap: Option<Batch> = None;
    batch::run(
        &f.env,
        &mut b,
        &stop,
        &after,
        |it| ops::begin(&f.env, &it.app_id, false),
        |_, op| ops::run_native(&f.env, &op.id, &o),
        |_, at| {
            let Some(i) = at else { return };
            // what a kill at this point would leave on disk
            let disk = batch::load(&f.env, &id).unwrap();
            assert!(disk.ended_ms.is_none());
            for (n, it) in disk.items.iter().enumerate() {
                if n < i {
                    assert!(it.op_id.is_some() || it.skipped.is_some(), "{n}: {it:?}");
                } else {
                    assert!(it.op_id.is_none() && it.skipped.is_none() && it.status.is_none(), "{n}: {it:?}");
                }
            }
            if i == 1 {
                snap = Some(disk);
            }
        },
    )
    .unwrap();
    assert!(batch::interrupted(&f.env).unwrap().is_empty());
    let snap = snap.expect("progress was called for item 1");

    // the state a kill before item 1 left: the next start offers it
    batch::save(&f.env, &snap).unwrap();
    // a file whose content names another id is not a record
    let mut wrong = snap.clone();
    wrong.id = "b-1".into();
    fs::write(f.env.data_dir.join("batches").join("b-2.json"), serde_json::to_string_pretty(&wrong).unwrap()).unwrap();
    assert!(batch::load(&f.env, "b-2").is_err());
    assert_eq!(batch::interrupted(&f.env).unwrap(), std::slice::from_ref(&snap));

    let closed = batch::close(&f.env, &snap.id).unwrap();
    assert_eq!(closed.stopped, Some(BatchStop::Interrupted {}));
    assert!(closed.ended_ms.is_some());
    assert!(batch::interrupted(&f.env).unwrap().is_empty());
    assert_eq!(batch::close(&f.env, "..\\x").unwrap_err(), Error("invalid batch id".into()));
}

fn folder_candidate<'a>(op: &'a Operation, tail: &str) -> &'a Candidate {
    op.plan.as_ref().unwrap().candidates.iter().find(|c| c.id.ends_with(tail)).unwrap_or_else(|| panic!("no candidate ending with {tail}"))
}

/// Two selected programs that share a folder: the existing shared-with-other-app rule follows the live program list.
#[test]
fn shared_files_follow_the_live_list() {
    const TOOL: &str = r"sandbox soft\shared tool";
    // A: Shared Tool stays installed (its uninstaller leaves the key), so its folder stays Blocked in Suite's review
    let f = Fixture::new();
    let mut b = batch_of(&f, &[SUITE, SHARED]);
    run_plain(&f, &mut b, false, 60_000);
    assert_eq!(b.items[1].status, Some(OpStatus::Failed), "Shared Tool is still installed");
    let op = ops::scan_leftovers(&f.env, b.items[0].op_id.as_deref().unwrap()).unwrap();
    let c = folder_candidate(&op, TOOL);
    assert!(c.tier == Tier::Blocked && !c.selected && c.blocks.iter().any(|x| x.code == BlockCode::SharedWithOtherApp), "{:?}", c.blocks);

    // B: Shared Tool's uninstaller removes its own entry, so its folder is no longer another program's and is offered, ticked (D1: no block)
    let f = Fixture::new();
    let key = format!(r"HKCU\{}\SandboxSharedTool", f.env.uninstall_roots[0].path);
    registry::set_string(&registry::create(&f.env.uninstall_roots[0].child("SandboxSharedTool"), KEY_ALL_ACCESS).unwrap(), "UninstallString", &format!("{} /c reg delete \"{key}\" /f", cmd(&f)), false).unwrap();
    let mut b = batch_of(&f, &[SUITE, SHARED]);
    run_plain(&f, &mut b, false, 60_000);
    assert_eq!(b.items[1].status, Some(OpStatus::AwaitingReview));
    let op = ops::scan_leftovers(&f.env, b.items[0].op_id.as_deref().unwrap()).unwrap();
    let c = folder_candidate(&op, TOOL);
    assert!(c.blocks.iter().all(|x| x.code != BlockCode::SharedWithOtherApp), "{:?}", c.blocks);
    assert!(c.selected && c.tier != Tier::Blocked, "{c:?}");
}

// ---- quiet queues (roadmap 3e, docs/quiet.md) ----

const QUIET_APP: &str = "HKCU64:SandboxQuiet";

#[test]
fn preview_describes_the_evidence_without_creating_a_queue() {
    use batch::preview::{Interaction, Method, Preview, Quiet, Restart, Rights};
    let f = Fixture::new();
    seed_quiet(&f.env).unwrap();
    let plain = program(&f, "QPlain", "Q Plain Runtime", &cmd(&f));
    let entries = batch::prepare(&f.env, &ids(&[&plain, QUIET_APP, "HKCU64:missing", &plain]), false);
    assert_eq!(entries.len(), 3);
    let first = &entries[0].preview;
    assert_eq!(first.method, Method::Uninstaller);
    assert_eq!(first.quiet, Quiet::NotOffered);
    assert_eq!(first.rights, Rights::Unknown);
    assert_eq!(first.restart, Restart::Unknown);
    assert_eq!(first.shared_hint, Some(true));
    assert_eq!(first.interaction, Interaction::Installer);
    assert_eq!(entries[1].preview.quiet, Quiet::Available);
    assert_eq!(entries[1].preview.restart, Restart::Possible);
    assert_eq!(entries[2].preview, Preview::default());
    assert!(!f.env.data_dir.join("batches").exists());
    assert!(!quiet_dir(&f.env).join("ran.marker").exists());
}

/// prepare + create for a quiet queue (the box ticked) on a fixture that also has Sandbox Quiet.
fn quiet_batch(f: &Fixture, list: &[&str], quiet: bool) -> Batch {
    let entries = batch::prepare(&f.env, &ids(list), false);
    batch::create(&f.env, &entries, quiet, false).unwrap()
}

/// The GUI's `native` step: the quiet command for the items that have one in a quiet queue.
fn run_queue(f: &Fixture, b: &mut Batch) {
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut o = opts(60_000);
    let quiet = b.quiet;
    batch::run(
        &f.env,
        b,
        &stop,
        &after,
        |it| ops::begin(&f.env, &it.app_id, false),
        |_, op| {
            o.quiet = quiet && op.launch.quiet.is_some();
            ops::run_native(&f.env, &op.id, &o)
        },
        |_, _| {},
    )
    .unwrap();
}

fn native_of(f: &Fixture, b: &Batch, i: usize) -> NativeRun {
    ops::load(&f.env, b.items[i].op_id.as_deref().unwrap()).unwrap().native.unwrap()
}

#[test]
fn quiet_queue_mixes_quiet_and_window_items() {
    let f = Fixture::new();
    seed_quiet(&f.env).unwrap();
    let plain = program(&f, "QPlain", "Q Plain", &format!("{} /c exit 0", cmd(&f)));
    let mut b = quiet_batch(&f, &[&plain, QUIET_APP, NOTES], true);
    assert!(b.quiet && b.items[1].launch.quiet.is_some() && b.items[0].launch.quiet.is_none());
    run_queue(&f, &mut b);
    assert!(b.stopped.is_none() && b.ended_ms.is_some() && b.items.iter().all(|i| i.skipped.is_none()), "{b:#?}");
    assert_eq!(fs::read_to_string(quiet_dir(&f.env).join("ran.marker")).unwrap().trim(), "quiet");
    let runs: Vec<NativeRun> = (0..3).map(|i| native_of(&f, &b, i)).collect();
    assert_eq!(runs.iter().map(|r| r.quiet).collect::<Vec<_>>(), [false, true, false], "only the item with a quiet command runs quietly");
    for w in runs.windows(2) {
        assert!(w[1].started_ms >= w[0].ended_ms, "one at a time and in the user's order: {w:?}");
    }
    assert!(batch::load(&f.env, &b.id).unwrap().quiet, "the record keeps what the queue was confirmed with");
    // a normal queue of the same program shows its own window command
    let f = Fixture::new();
    seed_quiet(&f.env).unwrap();
    let mut b = quiet_batch(&f, &[QUIET_APP], false);
    run_queue(&f, &mut b);
    assert_eq!(fs::read_to_string(quiet_dir(&f.env).join("ran.marker")).unwrap().trim(), "window");
    assert!(!native_of(&f, &b, 0).quiet && !b.quiet);
}

#[test]
fn quiet_command_changed_is_skipped() {
    let f = Fixture::new();
    seed_quiet(&f.env).unwrap();
    let mut b = quiet_batch(&f, &[QUIET_APP, NOTES], true);
    // the confirmed quiet command no longer matches the live one
    b.items[0].launch.quiet.as_mut().unwrap().args = "/something-else".into();
    run_queue(&f, &mut b);
    assert_eq!(b.items[0].skipped.as_deref(), Some(batch::CHANGED));
    assert!(b.items[0].op_id.is_none() && !quiet_dir(&f.env).join("ran.marker").exists());
    assert!(b.items[1].status.is_some(), "the queue goes on");
    // a confirmed entry that had no quiet command while the live one has: also changed
    let f = Fixture::new();
    seed_quiet(&f.env).unwrap();
    let mut b = quiet_batch(&f, &[QUIET_APP], true);
    b.items[0].launch.quiet = None;
    run_queue(&f, &mut b);
    assert_eq!(b.items[0].skipped.as_deref(), Some(batch::CHANGED));
}

#[test]
fn normal_queue_ignores_quiet_differences() {
    // the elevated helper and the unelevated GUI may detect differently: a normal queue must not skip for it
    let f = Fixture::new();
    seed_quiet(&f.env).unwrap();
    let mut b = quiet_batch(&f, &[QUIET_APP], false);
    b.items[0].launch.quiet = None;
    b.items[0].launch.kind = Some(InstallerKind::Nsis);
    run_queue(&f, &mut b);
    assert!(b.items[0].skipped.is_none() && b.items[0].status.is_some(), "{:?}", b.items[0]);
    assert_eq!(fs::read_to_string(quiet_dir(&f.env).join("ran.marker")).unwrap().trim(), "window");
}

#[test]
fn running_program_is_skipped_in_quiet_queue() {
    let f = Fixture::new();
    seed_quiet(&f.env).unwrap();
    let runner = quiet_dir(&f.env).join("Runner.exe");
    fs::copy(f.env.folders.system_dir.join("ping.exe"), &runner).unwrap();
    let null = std::process::Stdio::null;
    let mut child = std::process::Command::new(&runner).args(["-n", "30", "127.0.0.1"]).stdin(null()).stdout(null()).stderr(null()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let mut b = quiet_batch(&f, &[QUIET_APP, NOTES], true);
    run_queue(&f, &mut b);
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(b.items[0].skipped.as_deref(), Some("QUIET_RUNNING:Runner.exe"), "{b:#?}");
    assert!(b.items[0].op_id.is_none(), "skipped before begin: nothing is created");
    assert!(!quiet_dir(&f.env).join("ran.marker").exists());
    assert!(b.items[1].status.is_some() && b.stopped.is_none(), "the queue goes on");
    // a normal queue does not look at running programs
    let f = Fixture::new();
    seed_quiet(&f.env).unwrap();
    let runner = quiet_dir(&f.env).join("Runner.exe");
    fs::copy(f.env.folders.system_dir.join("ping.exe"), &runner).unwrap();
    let mut child = std::process::Command::new(&runner).args(["-n", "30", "127.0.0.1"]).stdin(null()).stdout(null()).stderr(null()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let mut b = quiet_batch(&f, &[QUIET_APP], false);
    run_queue(&f, &mut b);
    let _ = child.kill();
    let _ = child.wait();
    assert!(b.items[0].skipped.is_none() && b.items[0].status.is_some());
}

#[test]
fn quiet_running_from_the_native_step_is_a_skip_not_a_failure() {
    // the program started between the look and the run (or the helper route's own check answered)
    let f = Fixture::new();
    let mut b = batch_of(&f, &[NOTES, SUITE]);
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    let first = AtomicBool::new(true);
    let o = opts(60_000);
    batch::run(
        &f.env,
        &mut b,
        &stop,
        &after,
        |it| ops::begin(&f.env, &it.app_id, false),
        |_, op| if first.swap(false, SeqCst) { Err(Error("QUIET_RUNNING:notes.exe".into())) } else { ops::run_native(&f.env, &op.id, &o) },
        |_, _| {},
    )
    .unwrap();
    assert_eq!(b.items[0].skipped.as_deref(), Some("QUIET_RUNNING:notes.exe"));
    assert!(b.stopped.is_none() && b.items[1].status.is_some() && b.ended_ms.is_some());
}

/// One queue per store across processes (`queue.lock`): a held lock refuses a second `run` (its record is closed, nothing starts) and hides an unfinished
/// record from `interrupted`; released, both work as before.
#[test]
fn queue_lock_refuses_a_second_run_and_hides_unfinished_records() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    let mut refused = batch_of(&f, &[NOTES]);
    let waiting = batch_of(&f, &[SUITE]);
    let lock = f.env.data_dir.join("batches").join("queue.lock");
    // another process holds it: no other handle at all, as `ops::hold_lock_file` opens it
    let held = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(&lock).unwrap();
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    let err = batch::run(&f.env, &mut refused, &stop, &after, |_| panic!("nothing begins"), |_, _| panic!("nothing runs"), |_, _| {}).unwrap_err();
    assert_eq!(err, Error(batch::RUNNING.into()));
    assert!(refused.ended_ms.is_some() && matches!(refused.stopped, Some(BatchStop::Interrupted {})), "its record is closed: it never started");
    untouched(&refused, 0);
    assert!(batch::interrupted(&f.env).unwrap().is_empty(), "while another process runs a queue, nothing is interrupted");
    drop(held);
    let ids: Vec<String> = batch::interrupted(&f.env).unwrap().into_iter().map(|b| b.id).collect();
    assert_eq!(ids, [waiting.id.as_str()], "released: the unfinished record is offered again, the closed one is not");
    let mut again = batch_of(&f, &[NOTES]);
    run_plain(&f, &mut again, false, 20_000);
    assert!(again.ended_ms.is_some() && again.items[0].status.is_some(), "released: a queue runs");
}
