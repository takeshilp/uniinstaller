#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! The helper's pipe protocol end to end, in this process: a server thread on a fixture protected store (`<root>\pstore`, no DACL), a fresh pipe
//! name per test. Nothing here elevates or touches the real ProgramData.
mod common;
use common::Fixture;
use std::fs::File;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use uni_core::env::Env;
use uni_core::helper::{self, Client, Reply, Request};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::traced_setup;
use uni_core::{Result, elevation, ops, settings, store, trace};

const NOTES: &str = "HKCU64:SandboxNotes";
const TRACED: &str = "HKCU64:SandboxTraced";
const SUITE: &str = "HKCU64:SandboxSuite";
const ORPHAN: &str = "HKCU64:SandboxOrphan";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

struct Srv {
    pipe: String,
    nonce: String,
    connected: Arc<AtomicBool>,
    thread: JoinHandle<Result<helper::Served>>,
}

/// A helper serving one client on the fixture's protected store.
fn start(f: &Fixture) -> Srv {
    start_with(f, None)
}

/// The same with the user store's environment, as the real helper gets it (its settings file is read by the end-of-session sweep).
fn start_with(f: &Fixture, user: Option<Env>) -> Srv {
    let env = store::open(&f.env).unwrap();
    assert!(env.protected);
    let (pipe, nonce) = (helper::new_pipe_name().unwrap(), helper::random_hex(32).unwrap());
    let connected = Arc::new(AtomicBool::new(false));
    let (p, n, c) = (pipe.clone(), nonce.clone(), connected.clone());
    let own_sid = elevation::user_sid().unwrap();
    let thread = std::thread::spawn(move || helper::serve(env, user.as_ref(), &p, &n, &own_sid, "test-version", Some(&c)));
    Srv { pipe, nonce, connected, thread }
}

fn connect(s: &Srv) -> Client {
    Client::connect(&s.pipe, &s.nonce, std::process::id(), Instant::now() + Duration::from_secs(10), &mut || true).unwrap()
}

/// The raw pipe, for the cases the client type would never produce.
fn raw(s: &Srv) -> File {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        match helper::open_pipe(&s.pipe) {
            Ok(f) => return f,
            Err(e) if e.raw_os_error() == Some(2) && Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => panic!("cannot open the pipe: {e}"),
        }
    }
}

fn put(f: &mut File, req: &Request) {
    helper::write_frame(f, &serde_json::to_vec(req).unwrap()).unwrap();
}

fn put_bytes(f: &mut File, body: &[u8]) {
    helper::write_frame(f, body).unwrap();
}

fn get(f: &mut File) -> Option<Reply> {
    helper::read_frame(f, helper::MAX_REPLY).unwrap().map(|b| serde_json::from_slice(&b).unwrap())
}

fn hello(s: &Srv, f: &mut File) {
    put(f, &Request::Hello { proto: helper::PROTO, nonce: s.nonce.clone() });
    assert!(matches!(get(f), Some(Reply::Hello { .. })));
}

fn error_of(r: Reply) -> String {
    match r {
        Reply::Error { message } => message,
        other => panic!("expected an error, got {other:?}"),
    }
}

fn op_of(r: Reply) -> Operation {
    match r {
        Reply::Op { op } => *op,
        other => panic!("expected an operation, got {other:?}"),
    }
}

fn call(c: &mut Client, r: Request) -> Reply {
    c.call(&r).unwrap()
}

/// Begin through the helper, run the uninstaller here (the unelevated side), report it back.
fn uninstalled(f: &Fixture, c: &mut Client) -> Operation {
    let op = op_of(call(c, Request::Begin { app_id: NOTES.into(), hidden_ok: false }));
    let run = ops::run_launch(&f.env, &op.launch, &opts()).unwrap();
    assert!(run.launch_error.is_none(), "{run:?}");
    op_of(call(c, Request::Native { op_id: op.id.clone(), run }))
}

fn selectable(op: &Operation) -> Vec<String> {
    op.plan.as_ref().unwrap().candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect()
}

/// `launch` refuses a helper of another version than the one the caller passes (the version is the caller's, never this crate's).
#[test]
fn accept_version_refuses_another_version() {
    let f = Fixture::new();
    let s = start(&f);
    let c = connect(&s);
    assert_eq!(c.version, "test-version");
    assert!(matches!(helper::accept_version(c, "other"), Err(helper::HelperState::Failed { error }) if error == "helper of another version"));
    let _ = s.thread.join();
    let s = start(&f);
    assert!(helper::accept_version(connect(&s), "test-version").is_ok());
    let _ = s.thread.join();
}

#[test]
fn flow_through_the_pipe() {
    let f = Fixture::new();
    let s = start(&f);
    let mut c = connect(&s);
    assert_eq!(c.version, "test-version");
    assert!(s.connected.load(Ordering::SeqCst), "connected after a valid Hello");
    let op = uninstalled(&f, &mut c);
    assert_eq!(op.native.as_ref().unwrap().exit_code, Some(0));
    assert_eq!(op.entry_after, Some(EntryState::Gone));
    assert!(f.root.join("pstore").join("operations").join(&op.id).join("manifest.json").is_file(), "the manifest is in the protected store");
    assert!(!f.env.data_dir.join("operations").join(&op.id).exists(), "and not in the user store");
    // the same result cannot be recorded twice
    let again = error_of(call(&mut c, Request::Native { op_id: op.id.clone(), run: NativeRun::default() }));
    assert!(again.contains("already run"), "{again}");

    let scanned = op_of(call(&mut c, Request::Scan { op_id: op.id.clone() }));
    let ids = selectable(&scanned);
    assert!(ids.len() >= 10, "{ids:?}");
    let plan_ms = scanned.plan.as_ref().unwrap().created_ms;
    let applied = op_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms, ids, unblock: vec![] }));
    assert!(!applied.items.is_empty() && applied.items.iter().all(|i| i.status == ItemStatus::Removed), "{:#?}", applied.items);
    assert!(f.root.join("pstore").join("operations").join(&op.id).join("q").is_dir(), "the quarantine is in the protected store");
    let restored = op_of(call(&mut c, Request::Restore { op_id: op.id.clone() }));
    assert_eq!(restored.status, OpStatus::Restored, "{:?}", restored.status_detail);
    drop(c);
    let served = s.thread.join().unwrap().unwrap();
    assert!(served.requests >= 6);
    assert_eq!(served.client.unwrap().pid, std::process::id());
}

/// A restore point asked for through the pipe is noted on the `Begin`s of the listed programs (the fake backend: nothing reaches Windows).
#[test]
fn restore_point_through_the_pipe() {
    let f = Fixture::new();
    let point_of = |r: Reply| match r {
        Reply::Point { point } => point,
        other => panic!("expected a point, got {other:?}"),
    };
    let ask = |c: &mut Client, ids: &[&str]| call(c, Request::RestorePoint { app_ids: ids.iter().map(|s| s.to_string()).collect() });
    let begin = |c: &mut Client, id: &str| op_of(call(c, Request::Begin { app_id: id.into(), hidden_ok: false }));
    let list = f.root.join("restore-points.json");
    let s = start(&f);
    let mut c = connect(&s);
    // refused before anything is made
    assert!(error_of(ask(&mut c, &[])).contains("1 to 1000"));
    let _ = error_of(ask(&mut c, &["HKCU64:NoSuchProgram"])); // an id that does not describe
    assert!(!list.exists());
    // a point for two programs, then the Begin of one of them
    let p = point_of(ask(&mut c, &[NOTES, SUITE]));
    assert_eq!((p.outcome, p.seq), (PointOutcome::Created, Some(1)));
    assert!(p.com_code.is_none(), "the helper's COM security is not set in this process, so there is nothing to report");
    let op = begin(&mut c, NOTES);
    assert_eq!(op.restore_point.as_ref(), Some(&p));
    assert_eq!(ops::load(&store::open(&f.env).unwrap(), &op.id).unwrap().restore_point, Some(p.clone()), "saved in the protected store");
    // the second listed program gets the same point; a program asked for again does not
    assert_eq!(begin(&mut c, SUITE).restore_point.as_ref(), Some(&p));
    assert!(begin(&mut c, NOTES).restore_point.is_none(), "the record is used up");
    // within the rate window the point is given again and nothing new is made
    let again = point_of(ask(&mut c, &[ORPHAN]));
    assert_eq!((again.outcome, again.reused, again.seq), (PointOutcome::Skipped, true, Some(1)));
    assert_eq!(std::fs::read(&list).unwrap().iter().filter(|b| **b == b'{').count(), 1, "one point in the fake's list");
    // a Begin of a program that was not listed drops the record
    assert!(begin(&mut c, NOTES).restore_point.is_none());
    assert!(begin(&mut c, ORPHAN).restore_point.is_none(), "gone with the unlisted Begin");
    drop(c);
    s.thread.join().unwrap().unwrap();
    // a new session starts with no record
    let s = start(&f);
    let mut c = connect(&s);
    assert!(begin(&mut c, NOTES).restore_point.is_none());
    drop(c);
    s.thread.join().unwrap().unwrap();
}

/// A purge through the pipe: the protected store's own backup goes, the record stays, and nothing else of the operation moves again.
#[test]
fn purge_through_the_pipe() {
    let f = Fixture::new();
    let s = start(&f);
    let mut c = connect(&s);
    let op = uninstalled(&f, &mut c);
    let scanned = op_of(call(&mut c, Request::Scan { op_id: op.id.clone() }));
    let plan_ms = scanned.plan.as_ref().unwrap().created_ms;
    op_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms, ids: selectable(&scanned), unblock: vec![] }));
    let q = f.root.join("pstore").join("operations").join(&op.id).join("q");
    assert!(q.is_dir());
    let purged = op_of(call(&mut c, Request::Purge { op_id: op.id.clone() }));
    assert!(purged.backup_deleted.is_some() && !ops::has_backup(&purged));
    assert!(!q.exists(), "the quarantine of the protected store is gone");
    assert_eq!(error_of(call(&mut c, Request::Restore { op_id: op.id.clone() })), ops::PURGED);
    assert_eq!(error_of(call(&mut c, Request::Purge { op_id: op.id.clone() })), ops::PURGE_NOTHING);
    drop(c);
    s.thread.join().unwrap().unwrap();
}

/// The backup settings through the pipe: only the protected store's file is written, a less safe value needs `confirmed`, a bad period is
/// refused, and the session goes on after each refusal.
#[test]
fn backup_settings_through_the_pipe() {
    use uni_core::settings::{self, Backups, Read as SettingsRead};
    let f = Fixture::new();
    let s = start(&f);
    let mut c = connect(&s);
    let file = f.root.join("pstore").join("settings.json");
    let settings_of = |r: Reply| match r {
        Reply::Settings { backups } => backups,
        other => panic!("expected settings, got {other:?}"),
    };
    let ask = |seen_ms: u64, auto_delete: bool, days: u32, confirmed: bool| Request::SetBackupSettings { seen_ms, auto_delete, days, confirmed };
    // shorter than the default without `confirmed`: refused, nothing written
    assert_eq!(error_of(call(&mut c, ask(0, true, 30, false))), settings::SETTINGS_CONFIRM);
    assert!(!file.exists());
    // a period outside 7..=3650 is refused whatever else is sent
    for days in [6, 3651] {
        assert_eq!(error_of(call(&mut c, ask(0, true, days, true))), settings::SETTINGS_DAYS);
    }
    assert!(!file.exists());
    let first: Backups = settings_of(call(&mut c, ask(0, true, 30, true)));
    assert_eq!((first.auto_delete, first.days), (true, 30));
    assert!(file.is_file(), "written into the protected store");
    assert!(!f.env.data_dir.join("settings.json").exists(), "and not into the user store");
    assert_eq!(settings::read(&store::reader(&f.env).unwrap()), SettingsRead::Ok(first), "the unelevated side reads it without the helper");
    // a stale view is refused; a longer period needs no confirmation
    assert_eq!(error_of(call(&mut c, ask(0, true, 365, true))), settings::SETTINGS_CHANGED);
    let longer = settings_of(call(&mut c, ask(first.changed_ms, true, 365, false)));
    assert_eq!(longer.days, 365);
    drop(c);
    s.thread.join().unwrap().unwrap();
}

#[test]
fn helper_never_reads_the_user_store() {
    let f = Fixture::new();
    let own = ops::begin(&f.env, NOTES, false).unwrap(); // an operation of the user store
    let s = start(&f);
    let mut c = connect(&s);
    for req in [
        Request::Restore { op_id: own.id.clone() },
        Request::RestoreItems { op_id: own.id.clone(), items: vec![SeenItem { id: "x".into(), at_ms: 1 }] },
        Request::Purge { op_id: own.id.clone() },
        Request::Scan { op_id: own.id.clone() },
        Request::Remind { op_id: own.id.clone(), on: true },
        Request::Holders { op_id: own.id.clone() },
        Request::Native { op_id: own.id.clone(), run: NativeRun::default() },
        Request::Apply { op_id: own.id.clone(), plan_ms: 1, ids: vec![], unblock: vec![] },
    ] {
        let name = format!("{req:?}");
        let e = error_of(call(&mut c, req));
        assert!(!e.is_empty(), "{name}");
    }
    assert!(error_of(call(&mut c, Request::Restore { op_id: r"..\x".into() })).contains("invalid operation id"));
    assert!(ops::load(&f.env, &own.id).unwrap().items.is_empty(), "the user-store operation is untouched");
    drop(c);
    s.thread.join().unwrap().unwrap();
}

/// The helper uses only journals of its own (protected) store: the journal an unelevated trace writes into the user store never reaches its
/// scan; the same file in the protected store does (in the real store only administrators can put it there).
#[test]
fn helper_uses_only_protected_store_journals() {
    let f = Fixture::new();
    let launch = trace::installer_launch(&f.env, &traced_setup(&f.env)).unwrap();
    let mut session = trace::begin(&f.env, launch).unwrap();
    trace::install(&f.env, &mut session, &opts()).unwrap();
    let j = trace::finish(&f.env, session).unwrap();
    let s = start(&f);
    let mut c = connect(&s);
    let op = op_of(call(&mut c, Request::Begin { app_id: TRACED.into(), hidden_ok: false }));
    let run = ops::run_launch(&f.env, &op.launch, &opts()).unwrap();
    op_of(call(&mut c, Request::Native { op_id: op.id.clone(), run }));
    let used = |op: &Operation| {
        let p = op.plan.as_ref().unwrap();
        (p.trace.clone(), p.candidates.iter().filter(|c| c.group == Group::Revert || c.evidence.iter().any(|e| e.code == EvidenceCode::TraceCreated)).count())
    };
    let first = op_of(call(&mut c, Request::Scan { op_id: op.id.clone() }));
    assert_eq!(used(&first), (None, 0), "a user-store journal never reaches the helper");
    let (name, dir) = (format!("{}.json", j.id), f.root.join("pstore").join("traces"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(f.env.data_dir.join("traces").join(&name), dir.join(&name)).unwrap();
    let second = op_of(call(&mut c, Request::Scan { op_id: op.id.clone() }));
    let (u, n) = used(&second);
    assert!(u.as_ref().is_some_and(|u| u.trusted && u.id == j.id) && n > 0, "{u:?} {n}");
    drop(c);
    s.thread.join().unwrap().unwrap();
}

#[test]
fn stale_plan_and_replay() {
    let f = Fixture::new();
    let s = start(&f);
    let mut c = connect(&s);
    let op = uninstalled(&f, &mut c);
    let first = op_of(call(&mut c, Request::Scan { op_id: op.id.clone() }));
    let second = op_of(call(&mut c, Request::Scan { op_id: op.id.clone() }));
    let (a, b) = (first.plan.as_ref().unwrap().created_ms, second.plan.as_ref().unwrap().created_ms);
    assert!(b > a, "a rescan makes a strictly newer plan");
    let ids = selectable(&second);
    let e = error_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms: a, ids: ids.clone(), unblock: vec![] }));
    assert_eq!(e, ops::PLAN_CHANGED);
    assert!(ops::load(&store::open(&f.env).unwrap(), &op.id).unwrap().items.is_empty(), "a refused apply records nothing");
    let done = op_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms: b, ids: ids.clone(), unblock: vec![] }));
    // replaying the same apply touches no final item
    let stamps: Vec<(String, u64)> = done.items.iter().map(|i| (i.candidate_id.clone(), i.at_ms)).collect();
    std::thread::sleep(Duration::from_millis(5));
    let again = op_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms: b, ids, unblock: vec![] }));
    assert_eq!(again.items.iter().map(|i| (i.candidate_id.clone(), i.at_ms)).collect::<Vec<_>>(), stamps);
    drop(c);
    s.thread.join().unwrap().unwrap();
}

/// A lift travels in the apply request (`unblock`, additive): the helper judges it like the core does, and its caps are refused before anything runs.
#[test]
fn an_apply_lifts_through_the_pipe_and_the_list_is_capped() {
    let f = Fixture::new();
    let s = start(&f);
    let mut c = connect(&s);
    let op = uninstalled(&f, &mut c);
    let scanned = op_of(call(&mut c, Request::Scan { op_id: op.id.clone() }));
    // the plan the helper made is edited in its own store: one file row becomes a blocked one
    let st = store::open(&f.env).unwrap();
    let mut o = ops::load(&st, &op.id).unwrap();
    let row = o.plan.as_mut().unwrap().candidates.iter_mut().find(|c| matches!(&c.target, Target::Path { path, .. } if path.ends_with("config.ini"))).unwrap();
    row.blocks = vec![Block { code: BlockCode::OutsideAllowedZone, detail: "shown".into(), path: None }];
    row.tier = Tier::Blocked;
    row.selected = false;
    let (id, file) = (row.id.clone(), if let Target::Path { path, .. } = &row.target { path.clone() } else { unreachable!() });
    ops::save(&st, &o).unwrap();
    let ms = scanned.plan.as_ref().unwrap().created_ms;
    let ids = vec![id.clone()];
    let e = error_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms: ms, ids: ids.clone(), unblock: vec!["x".repeat(ops::UNBLOCK_ID_MAX + 1)] }));
    assert_eq!(e, ops::UNBLOCK_TOO_MANY);
    let e = error_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms: ms, ids: ids.clone(), unblock: (0..=ops::UNBLOCK_MAX).map(|i| i.to_string()).collect() }));
    assert_eq!(e, ops::UNBLOCK_TOO_MANY);
    assert!(file.exists());
    let plain = op_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms: ms, ids: ids.clone(), unblock: vec![] }));
    let it = plain.items.iter().find(|i| i.candidate_id == id).unwrap();
    assert_eq!((it.status, it.unblocked_ms), (ItemStatus::Blocked, None), "{it:?}");
    assert!(file.exists());
    let lifted = op_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms: ms, ids: ids.clone(), unblock: ids.clone() }));
    let it = lifted.items.iter().find(|i| i.candidate_id == id).unwrap();
    assert_eq!((it.status, it.unblocked_ms), (ItemStatus::Removed, Some(ms)), "{it:?}");
    assert!(!file.exists());
    drop(c);
    s.thread.join().unwrap().unwrap();
}

#[test]
fn hello_first_and_nonce() {
    let f = Fixture::new();
    // a request before Hello: an error, then the end
    let s = start(&f);
    let mut p = raw(&s);
    put(&mut p, &Request::Scan { op_id: "op-1".into() });
    assert!(error_of(get(&mut p).unwrap()).contains("Hello"));
    assert!(get(&mut p).is_none(), "then the pipe is closed");
    assert!(s.thread.join().unwrap().is_err());
    assert!(!s.connected.load(Ordering::SeqCst));
    // a wrong nonce
    let s = start(&f);
    let mut p = raw(&s);
    put(&mut p, &Request::Hello { proto: helper::PROTO, nonce: "0".repeat(64) });
    assert!(error_of(get(&mut p).unwrap()).contains("bad hello"));
    assert!(get(&mut p).is_none());
    assert!(s.thread.join().unwrap().is_err());
    assert!(!s.connected.load(Ordering::SeqCst), "a wrong nonce never connects");
    // another protocol version
    let s = start(&f);
    let mut p = raw(&s);
    put(&mut p, &Request::Hello { proto: helper::PROTO + 1, nonce: s.nonce.clone() });
    assert!(error_of(get(&mut p).unwrap()).contains("bad hello"));
    assert!(s.thread.join().unwrap().is_err());
    // a second Hello after a good one: an error, then the end
    let s = start(&f);
    let mut p = raw(&s);
    hello(&s, &mut p);
    put(&mut p, &Request::Hello { proto: helper::PROTO, nonce: s.nonce.clone() });
    assert!(error_of(get(&mut p).unwrap()).contains("already"));
    assert!(get(&mut p).is_none());
    assert!(s.thread.join().unwrap().is_err());
    assert!(s.connected.load(Ordering::SeqCst), "the first Hello was valid");
}

#[test]
fn hello_required_before_connected() {
    let f = Fixture::new();
    let s = start(&f);
    let mut p = raw(&s); // a client that connects and says nothing
    std::thread::sleep(Duration::from_millis(300));
    assert!(!s.connected.load(Ordering::SeqCst), "a bare connection is not connected");
    put(&mut p, &Request::Scan { op_id: "op-1".into() });
    assert!(matches!(get(&mut p), Some(Reply::Error { .. })));
    assert!(get(&mut p).is_none());
    assert!(s.thread.join().unwrap().is_err());
    assert!(!s.connected.load(Ordering::SeqCst), "still refused, still not connected");
}

#[test]
fn one_client_only() {
    let f = Fixture::new();
    let s = start(&f);
    let c = connect(&s);
    let e = helper::open_pipe(&s.pipe).unwrap_err();
    assert_eq!(e.raw_os_error(), Some(231), "a second client finds the pipe busy: {e}");
    drop(c);
    s.thread.join().unwrap().unwrap();
}

#[test]
fn garbled_and_oversized_frames_close() {
    let f = Fixture::new();
    // garbled JSON: an error, then the end
    let s = start(&f);
    let mut p = raw(&s);
    hello(&s, &mut p);
    put_bytes(&mut p, b"{bad");
    assert!(error_of(get(&mut p).unwrap()).contains("bad request"));
    assert!(get(&mut p).is_none());
    assert!(s.thread.join().unwrap().is_err());
    // an oversized header: the end without a reply
    let s = start(&f);
    let mut p = raw(&s);
    hello(&s, &mut p);
    std::io::Write::write_all(&mut p, &u32::MAX.to_le_bytes()).unwrap();
    assert!(get(&mut p).is_none(), "no reply to an oversized frame");
    assert!(s.thread.join().unwrap().is_err());
}

#[test]
fn server_pid_is_checked() {
    let f = Fixture::new();
    let s = start(&f);
    let e = Client::connect(&s.pipe, &s.nonce, 1, Instant::now() + Duration::from_secs(10), &mut || true).err().unwrap();
    assert!(e.0.contains("not served by"), "{e}");
    assert!(s.thread.join().unwrap().is_err(), "the server saw a client that never said Hello");
    assert!(!s.connected.load(Ordering::SeqCst));
}

#[test]
fn path_bearing_requests_refused() {
    let f = Fixture::new();
    let s = start(&f);
    let mut p = raw(&s);
    hello(&s, &mut p);
    put_bytes(&mut p, br#"{"type":"apply","opId":"op-1","planMs":1,"ids":[],"path":"C:\\Windows"}"#);
    assert!(error_of(get(&mut p).unwrap()).contains("bad request"));
    assert!(get(&mut p).is_none(), "the session ends");
    assert!(s.thread.join().unwrap().is_err());
    // an unknown request type ends it too
    let s = start(&f);
    let mut p = raw(&s);
    hello(&s, &mut p);
    put_bytes(&mut p, br#"{"type":"runCommand","command":"cmd.exe"}"#);
    assert!(error_of(get(&mut p).unwrap()).contains("bad request"));
    assert!(s.thread.join().unwrap().is_err());
}

#[test]
fn close_retry_needs_holders_first() {
    let f = Fixture::new();
    let s = start(&f);
    let mut c = connect(&s);
    let op = uninstalled(&f, &mut c);
    let e = error_of(call(&mut c, Request::CloseRetry { op_id: op.id.clone(), pids: vec![] }));
    assert!(e.contains("look at the programs"), "{e}");
    drop(c);
    s.thread.join().unwrap().unwrap();
}

fn applied_through_the_pipe(f: &Fixture, c: &mut Client) -> Operation {
    let op = uninstalled(f, c);
    let scanned = op_of(call(c, Request::Scan { op_id: op.id.clone() }));
    let plan_ms = scanned.plan.as_ref().unwrap().created_ms;
    op_of(call(c, Request::Apply { op_id: op.id.clone(), plan_ms, ids: selectable(&scanned), unblock: vec![] }))
}

fn seen(op: &Operation, suffix: &str) -> SeenItem {
    let i = op.items.iter().find(|i| i.candidate_id.ends_with(suffix)).unwrap();
    SeenItem { id: i.candidate_id.clone(), at_ms: i.at_ms }
}

/// One item back through the pipe, then the rest with the unbound restore; a stale record and a busy operation are normal errors and the
/// session goes on.
#[test]
fn restore_items_through_the_pipe() {
    let f = Fixture::new();
    let s = start(&f);
    let mut c = connect(&s);
    let op = applied_through_the_pipe(&f, &mut c);
    let ini = seen(&op, "config.ini");
    // a stale record: refused, nothing moves, the session continues
    let stale = SeenItem { at_ms: ini.at_ms + 1, ..ini.clone() };
    assert_eq!(error_of(call(&mut c, Request::RestoreItems { op_id: op.id.clone(), items: vec![stale] })), ops::RESTORE_CHANGED);
    // another window holds the operation: busy, and the session continues
    let lock = f.root.join("pstore").join("operations").join(&op.id).join("lock");
    let held = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(&lock).unwrap()
    };
    assert_eq!(error_of(call(&mut c, Request::RestoreItems { op_id: op.id.clone(), items: vec![ini.clone()] })), ops::OP_BUSY);
    drop(held);
    let mixed = op_of(call(&mut c, Request::RestoreItems { op_id: op.id.clone(), items: vec![ini] }));
    assert_eq!((mixed.status, mixed.status_detail.as_deref()), (OpStatus::PartiallyRestored, Some(ops::SOME_RESTORED)));
    let restored = op_of(call(&mut c, Request::Restore { op_id: op.id.clone() }));
    assert_eq!(restored.status, OpStatus::Restored, "{:?}", restored.status_detail);
    assert_eq!(error_of(call(&mut c, Request::RestoreItems { op_id: op.id.clone(), items: vec![] })), ops::RESTORE_NONE);
    drop(c);
    s.thread.join().unwrap().unwrap();
}

/// A package removal runs inside the helper, rolls its data back there, and the client can never record a package's result itself.
#[test]
fn remove_package_through_the_pipe() {
    use uni_core::sandbox::{STORE_NOTES_FAMILY, STORE_NOTES_FULL};
    let f = Fixture::new();
    uni_core::sandbox::seed_packages(&f.env).unwrap();
    let id = uni_core::msix::app_id(STORE_NOTES_FAMILY);
    let data = uni_core::sandbox::package_data(&f.env, STORE_NOTES_FAMILY).join(r"LocalState\notes.txt");
    let s = start(&f);
    let mut c = connect(&s);
    let op = op_of(call(&mut c, Request::Begin { app_id: id.clone(), hidden_ok: false }));
    assert!(f.root.join("pstore").join("operations").join(&op.id).join("manifest.json").is_file(), "a protected operation");
    // the result of a package is never taken from the client
    let e = error_of(call(&mut c, Request::Native { op_id: op.id.clone(), run: NativeRun { exit_code: Some(0), ..Default::default() } }));
    assert!(e.contains("only by the process that runs it"), "{e}");
    // a failing removal: the data comes back inside the helper
    let k = uni_core::registry::create(&uni_core::sandbox::package_key(&f.env, STORE_NOTES_FULL), winreg::enums::KEY_ALL_ACCESS).unwrap();
    uni_core::registry::set_dword(&k, "FailWith", 0x8007_3CFA).unwrap();
    let failed = op_of(call(&mut c, Request::RemovePackage { op_id: op.id.clone(), keep_data: true }));
    assert_eq!((failed.status, failed.entry_after), (OpStatus::Failed, Some(EntryState::Present)), "{:?}", failed.status_detail);
    assert!(data.is_file(), "the kept data was put back");
    assert!(failed.items.iter().all(|i| i.restore == Some(RestoreStatus::Restored)));
    // a second removal of the same operation is refused; reconcile of a settled operation changes nothing
    assert!(error_of(call(&mut c, Request::RemovePackage { op_id: op.id.clone(), keep_data: true })).contains("already"));
    let same = op_of(call(&mut c, Request::Reconcile { op_id: op.id.clone() }));
    assert_eq!(same.status, OpStatus::Failed);
    // reinstall of an app that is still installed is refused
    assert!(error_of(call(&mut c, Request::Reinstall { op_id: op.id, with_data: true })).contains("already installed"));
    // a package id that is not one
    assert!(error_of(call(&mut c, Request::RemovePackage { op_id: "../x".into(), keep_data: true })).len() > 1);
    drop(c);
    s.thread.join().unwrap().unwrap();
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Packages provisioned for new users through the pipe (docs/provisioned.md)
// ---------------------------------------------------------------------------------------------------------------------------------------------

fn facts_of(r: Reply) -> ProvisionFacts {
    match r {
        Reply::Provision { facts } => *facts,
        other => panic!("expected provision facts, got {other:?}"),
    }
}

/// The facts carry account names (transient), the operation and its manifest never do; the whole flow runs in the protected store.
#[test]
fn provision_through_the_pipe() {
    use uni_core::sandbox::{STORE_NOTES_FAMILY, STORE_NOTES_FULL};
    let f = Fixture::new();
    uni_core::sandbox::seed_provisioned(&f.env).unwrap();
    let id = uni_core::msix::app_id(STORE_NOTES_FAMILY);
    let s = start(&f);
    let mut c = connect(&s);
    let facts = facts_of(call(&mut c, Request::ProvisionInfo { app_id: id.clone() }));
    assert!(facts.rights && facts.provisioned && facts.full_name == STORE_NOTES_FULL && facts.block.is_none());
    assert!(facts.users.as_ref().is_some_and(|u| u.iter().any(|n| n == "Alice")), "the names are in the reply");
    // a bound full name that is not the live one is refused
    let stale = error_of(call(&mut c, Request::Deprovision { app_id: id.clone(), full_name: "Sandbox.StoreNotes_1.3.0.0_x64__sbxtest3d8bbw".into(), hidden_ok: false, loss_ok: false }));
    assert_eq!(stale, "PKG_CHANGED");
    let op = op_of(call(&mut c, Request::Deprovision { app_id: id, full_name: STORE_NOTES_FULL.into(), hidden_ok: false, loss_ok: false }));
    assert_eq!((op.status, op.schema), (OpStatus::Completed, PROVISION_SCHEMA), "{:?}", op.status_detail);
    let manifest = f.root.join("pstore").join("operations").join(&op.id).join("manifest.json");
    assert!(manifest.is_file() && !f.env.data_dir.join("operations").join(&op.id).exists(), "a provision operation lives in the protected store only");
    let text = std::fs::read_to_string(manifest).unwrap();
    assert!(!text.contains("Alice"), "no account name in the record");
    // the generic requests refuse it
    assert!(error_of(call(&mut c, Request::Scan { op_id: op.id.clone() })).contains("PROV_OP"));
    assert!(error_of(call(&mut c, Request::Restore { op_id: op.id.clone() })).contains("PROV_OP"));
    // reconcile is one request for both kinds
    assert_eq!(op_of(call(&mut c, Request::Reconcile { op_id: op.id.clone() })).status, OpStatus::Completed);
    let back = op_of(call(&mut c, Request::Reprovision { op_id: op.id.clone() }));
    assert_eq!(back.status, OpStatus::Restored, "{:?}", back.status_detail);
    assert!(error_of(call(&mut c, Request::Reprovision { op_id: op.id })).contains("cannot be undone"));
    drop(c);
    s.thread.join().unwrap().unwrap();
}

#[test]
fn deprovision_refuses_unknown_fields_and_bad_ids() {
    for body in [
        r#"{"type":"deprovision","appId":"msix:A_x","fullName":"A_1.0.0.0_x64__x","hiddenOk":false,"lossOk":false,"family":"B"}"#,
        r#"{"type":"deprovision","appId":"msix:A_x","fullName":"A_1.0.0.0_x64__x","hiddenOk":false}"#,
        r#"{"type":"reprovision","opId":"op-1","path":"C:\\x"}"#,
        r#"{"type":"provisionInfo","appId":"msix:A_x","users":true}"#,
    ] {
        assert!(helper::parse_request(body.as_bytes()).is_err(), "{body}");
    }
    assert!(helper::parse_request(br#"{"type":"provisionInfo","appId":"msix:A_x"}"#).is_ok());
    let f = Fixture::new();
    uni_core::sandbox::seed_provisioned(&f.env).unwrap();
    let env = store::open(&f.env).unwrap();
    let mut sess = helper::Session::new(std::path::PathBuf::new());
    let mut ask = |r: Request| match helper::dispatch(&env, &mut sess, r) {
        Reply::Error { message } => message,
        other => panic!("{other:?}"),
    };
    let full = uni_core::sandbox::STORE_NOTES_FULL;
    let dep = |app_id: &str, full: &str| Request::Deprovision { app_id: app_id.into(), full_name: full.into(), hidden_ok: true, loss_ok: true };
    assert!(ask(dep("", full)).contains("1 to 512"));
    assert!(ask(dep(&format!("msix:{}", "a".repeat(600)), full)).contains("1 to 512"));
    assert!(ask(dep("HKCU64:SandboxNotes", full)).contains("msix:"), "a registry program id");
    assert!(ask(dep("msix:..\\x", full)).contains("not a package id"));
    assert!(ask(dep("msix:Sandbox.StoreNotes_sbxtest3d8bbw", "..\\..\\x")).contains("invalid"));
    assert!(ask(Request::ProvisionInfo { app_id: "msix:nope".into() }).contains("not a package id"));
    assert!(ask(Request::Reprovision { op_id: "../x".into() }).contains("invalid operation id"));
}

/// An operation that exists only in the user store is not the helper's: it is refused, whatever its kind.
#[test]
fn deprovision_of_user_store_op_is_refused() {
    use uni_core::sandbox::STORE_NOTES_FULL;
    let f = Fixture::new();
    uni_core::sandbox::seed_provisioned(&f.env).unwrap();
    let s = start(&f);
    let mut c = connect(&s);
    // a provision-shaped record in the user store (as an older build or another process might leave)
    let mut op = ops::begin(&f.env, NOTES, false).unwrap();
    op.provision = Some(Provision { family: "Sandbox.StoreNotes_sbxtest3d8bbw".into(), full_name: STORE_NOTES_FULL.into(), ..Default::default() });
    op.app.id = "provision:Sandbox.StoreNotes_sbxtest3d8bbw".into();
    op.schema = PROVISION_SCHEMA;
    ops::save(&f.env, &op).unwrap();
    let e = error_of(call(&mut c, Request::Reprovision { op_id: op.id.clone() }));
    assert!(e.len() > 1 && !e.contains("PROV_OP"), "{e}");
    assert!(!f.root.join("pstore").join("operations").join(&op.id).exists(), "nothing was created in the protected store");
    drop(c);
    s.thread.join().unwrap().unwrap();
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The startup manager through the pipe (docs/startup.md)
// ---------------------------------------------------------------------------------------------------------------------------------------------

fn startup_list(c: &mut Client) -> StartupList {
    match call(c, Request::StartupList {}) {
        Reply::Startup { list } => list,
        other => panic!("expected the startup list, got {other:?}"),
    }
}

fn startup_row(l: &StartupList, kind: StartupKind, name: &str) -> StartupEntry {
    l.entries.iter().find(|e| e.kind == kind && e.name == name).unwrap_or_else(|| panic!("no {kind:?} row {name}")).clone()
}

#[test]
fn startup_set_through_the_pipe() {
    let f = Fixture::new();
    uni_core::sandbox::seed_startup(&f.env).unwrap();
    let s = start(&f);
    let mut c = connect(&s);
    // the list holds machine rows only
    let l = startup_list(&mut c);
    assert!(!l.entries.is_empty() && l.entries.iter().all(|e| e.scope == Scope::Machine || e.kind == StartupKind::Task && e.scope == Scope::User));
    assert!(!l.entries.iter().any(|e| matches!(e.kind, StartupKind::Folder | StartupKind::Package) && e.scope == Scope::User));
    assert!(!l.entries.iter().any(|e| e.name == "Sandbox Startup App"), "a user Run value is not a machine row");
    // a machine Run value goes off and on, and the journal is in the protected store
    let m = startup_row(&l, StartupKind::Run, "Sandbox Machine App");
    let off = match call(&mut c, Request::StartupSet { id: m.id.clone(), seen: m.seen.clone(), on: false }) {
        Reply::StartupSet { set } => *set,
        other => panic!("{other:?}"),
    };
    assert_eq!(off.entry.as_ref().unwrap().state, OnOff::Off);
    assert!(f.root.join("pstore").join("startup").is_dir() && !f.env.data_dir.join("startup").exists(), "journalled in the protected store only");
    let request = off.undo.unwrap();
    assert!(request.protected);
    assert_eq!(uni_core::startup::history(&f.env).rows[0].undo.as_ref(), Some(&request));
    uni_core::startup::check_undo_order(&f.env, &request).unwrap();
    assert!(uni_core::startup::undo(&f.env, &request).is_err(), "never route protected undo to the user store");
    let redo = || Request::StartupUndo { change: request.change.clone(), seen: request.seen.clone() };
    // The GUI checks both histories. The helper must never use a user-writable journal.
    let user_dir = uni_core::startup::journal_dir(&f.env);
    std::fs::create_dir_all(&user_dir).unwrap();
    let bad = user_dir.join("sc-1234.json");
    std::fs::write(&bad, b"{").unwrap();
    assert!(uni_core::startup::history(&f.env).rows[0].undo.is_none());
    assert!(uni_core::startup::check_undo_order(&f.env, &request).is_err());
    assert!(matches!(call(&mut c, redo()), Reply::StartupSet { .. }), "the helper must consult the protected store alone");
    assert_eq!(std::fs::read(&bad).unwrap(), b"{");
    std::fs::remove_file(bad).unwrap();
    assert!(error_of(call(&mut c, redo())).contains(uni_core::startup::STARTUP_CHANGED));
    let restored = startup_row(&startup_list(&mut c), StartupKind::Run, "Sandbox Machine App").clone();
    assert_eq!(restored.state, OnOff::On);
    let off = match call(&mut c, Request::StartupSet { id: restored.id.clone(), seen: restored.seen.clone(), on: false }) {
        Reply::StartupSet { set } => *set,
        other => panic!("{other:?}"),
    };
    let e = off.entry.unwrap();
    assert!(matches!(call(&mut c, Request::StartupSet { id: e.id.clone(), seen: e.seen.clone(), on: true }), Reply::StartupSet { .. }));
    // a user-scope id is refused by scope, and nothing changed
    let user = uni_core::startup::list(&f.env, Some(Scope::User)).unwrap();
    let u = user.entries.iter().find(|e| e.name == "Sandbox Startup App").unwrap();
    let err = error_of(call(&mut c, Request::StartupSet { id: u.id.clone(), seen: u.seen.clone(), on: false }));
    assert!(err.contains(uni_core::startup::STARTUP_SCOPE), "{err}");
    let pkg = user.entries.iter().find(|e| e.kind == StartupKind::Package).unwrap();
    assert!(error_of(call(&mut c, Request::StartupSet { id: pkg.id.clone(), seen: pkg.seen.clone(), on: true })).contains(uni_core::startup::STARTUP_SCOPE));
    assert_eq!(uni_core::startup::list(&f.env, Some(Scope::User)).unwrap(), user);
    // a stale binding, a short binding and an oversized id are normal errors; the session goes on
    assert!(error_of(call(&mut c, Request::StartupSet { id: m.id.clone(), seen: m.seen.clone(), on: false })).contains(uni_core::startup::STARTUP_CHANGED));
    assert!(!error_of(call(&mut c, Request::StartupSet { id: m.id.clone(), seen: "abc".into(), on: false })).is_empty());
    assert!(!error_of(call(&mut c, Request::StartupSet { id: format!("value:{}", "x".repeat(5000)), seen: m.seen.clone(), on: false })).is_empty());
    // a task is switched whatever its scope
    let t = startup_row(&startup_list(&mut c), StartupKind::Task, "Boot Check");
    assert!(matches!(call(&mut c, Request::StartupSet { id: t.id.clone(), seen: t.seen.clone(), on: false }), Reply::StartupSet { .. }));
    drop(c);
    s.thread.join().unwrap().unwrap();
}

#[test]
fn begin_startup_through_the_pipe() {
    let f = Fixture::new();
    uni_core::sandbox::seed_startup(&f.env).unwrap();
    let s = start(&f);
    let mut c = connect(&s);
    let l = startup_list(&mut c);
    let gone = startup_row(&l, StartupKind::Run, "Sandbox Machine Gone");
    assert!(gone.deletable);
    let item = SeenEntry { id: gone.id.clone(), seen: gone.seen_delete.clone() };
    // a request with a field it should not have ends the session; 0 and 201 items are normal errors
    assert!(!error_of(call(&mut c, Request::BeginStartup { items: vec![] })).is_empty());
    let many: Vec<SeenEntry> = (0..201).map(|i| SeenEntry { id: format!("value:x{i}"), seen: "0".repeat(64) }).collect();
    assert!(!error_of(call(&mut c, Request::BeginStartup { items: many })).is_empty());
    let op = op_of(call(&mut c, Request::BeginStartup { items: vec![item] }));
    assert!(ops::is_startup_op(&op));
    assert!(f.root.join("pstore").join("operations").join(&op.id).join("manifest.json").is_file());
    let plan = op.plan.as_ref().unwrap();
    let applied = op_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms: plan.created_ms, ids: vec![plan.candidates[0].id.clone()], unblock: vec![] }));
    assert_eq!(applied.items[0].status, ItemStatus::Removed, "{:?}", applied.items[0].detail);
    let restored = op_of(call(&mut c, Request::Restore { op_id: op.id.clone() }));
    assert_eq!(restored.status, OpStatus::Restored, "{:?}", restored.status_detail);
    assert!(startup_list(&mut c).entries.iter().any(|e| e.id == gone.id));
    drop(c);
    s.thread.join().unwrap().unwrap();
}

#[test]
fn startup_requests_are_strict() {
    let f = Fixture::new();
    let s = start(&f);
    let mut p = raw(&s);
    hello(&s, &mut p);
    put_bytes(&mut p, br#"{"type":"startupSet","id":"value:x","seen":"00","on":true,"path":"C:\\Windows"}"#);
    assert!(error_of(get(&mut p).unwrap()).contains("bad request"));
    assert!(s.thread.join().unwrap().is_err());
    let s = start(&f);
    let mut p = raw(&s);
    hello(&s, &mut p);
    put_bytes(&mut p, br#"{"type":"startupList","scope":"user"}"#);
    assert!(error_of(get(&mut p).unwrap()).contains("bad request"));
    assert!(s.thread.join().unwrap().is_err());
}

#[test]
fn begin_browser_through_the_pipe_takes_machine_places_only() {
    use uni_core::browser::{self, Slot};
    use uni_core::registry;
    use winreg::enums::KEY_ALL_ACCESS;
    let f = Fixture::new();
    uni_core::sandbox::seed_browser(&f.env).unwrap();
    let hkcu_list = f.env.browsers.roots.iter().find(|r| r.logical == r"Software\Policies\Google\Chrome\ExtensionInstallForcelist" && r.slot == Slot::Hkcu).unwrap().key.clone();
    let k = registry::create(&hkcu_list, KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "1", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb;https://u", false).unwrap();
    let machine = f.env.browsers.roots.iter().find(|r| r.logical == r"Software\Google\Chrome\Extensions" && r.slot == Slot::Hklm64).unwrap().key.child("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    registry::create(&machine, KEY_ALL_ACCESS).unwrap();
    let before = registry::capture(&machine).unwrap();
    let l = browser::list_with(&f.env, false);
    let policy = l.entries.iter().find(|e| e.kind == "force").expect("the HKCU policy value");
    assert!(policy.needs_admin, "a policy root always needs administrator rights, in HKCU too");
    let empty = l.entries.iter().find(|e| e.name == uni_core::sandbox::FIXTURE_EMPTY_KEY).unwrap();
    assert!(!empty.needs_admin);
    let s = start(&f);
    let mut c = connect(&s);
    // a user's own key is not the helper's to delete
    let err = error_of(call(&mut c, Request::BeginBrowser { items: vec![SeenEntry { id: empty.id.clone(), seen: empty.seen.clone() }] }));
    assert!(err.contains(browser::BROWSER_SCOPE), "{err}");
    assert!(registry::exists(&f.env.browsers.roots.iter().find(|r| r.logical == r"Software\Google\Chrome\Extensions" && r.slot == Slot::Hkcu).unwrap().key.child(uni_core::sandbox::FIXTURE_EMPTY_KEY)));
    assert!(!error_of(call(&mut c, Request::BeginBrowser { items: vec![] })).is_empty());
    let denied = error_of(call(&mut c, Request::BeginBrowser { items: vec![SeenEntry { id: policy.id.clone(), seen: policy.seen.clone() }] }));
    assert!(denied.contains(browser::BROWSER_REFUSED) && !policy.deletable);
    assert_eq!(registry::read_string(&k, "1", false).as_deref(), Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb;https://u"));
    // Keep the entire privileged-store round trip on an ordinary machine key.
    let ext = l.entries.iter().find(|e| e.place == machine.display()).unwrap();
    let op = op_of(call(&mut c, Request::BeginBrowser { items: vec![SeenEntry { id: ext.id.clone(), seen: ext.seen.clone() }] }));
    assert!(ops::is_browser_op(&op));
    assert!(f.root.join("pstore").join("operations").join(&op.id).join("manifest.json").is_file());
    let plan = op.plan.as_ref().unwrap();
    let applied = op_of(call(&mut c, Request::Apply { op_id: op.id.clone(), plan_ms: plan.created_ms, ids: vec![plan.candidates[0].id.clone()], unblock: vec![] }));
    assert_eq!(applied.items[0].status, ItemStatus::Removed, "{:?}", applied.items[0].detail);
    assert!(!registry::exists(&machine));
    let restored = op_of(call(&mut c, Request::Restore { op_id: op.id.clone() }));
    assert_eq!(restored.status, OpStatus::Restored, "{:?}", restored.status_detail);
    assert_eq!(registry::capture(&machine).unwrap(), before);
    assert_eq!(registry::read_string(&registry::open(&hkcu_list, winreg::enums::KEY_READ).unwrap(), "1", false).as_deref(), Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb;https://u"));
    drop(c);
    s.thread.join().unwrap().unwrap();
}

#[test]
fn a_quiet_run_reported_through_the_pipe_is_recorded_as_quiet() {
    // roadmap 3e: the helper begins (and detects), the unelevated side runs the stored quiet command, the helper records the run
    let f = Fixture::new();
    uni_core::sandbox::seed_quiet(&f.env).unwrap();
    let s = start(&f);
    let mut c = connect(&s);
    let op = op_of(call(&mut c, Request::Begin { app_id: "HKCU64:SandboxQuiet".into(), hidden_ok: false }));
    assert_eq!(op.launch.quiet.as_ref().map(|q| q.args.as_str()), Some("/quiet"), "detected by the helper, stored in the protected manifest");
    ops::quiet_shown(&op, "/quiet").unwrap();
    let run = ops::run_launch_op(&f.env, &op, &RunOptions { quiet: true, ..opts() }).unwrap();
    assert!(run.quiet && run.launch_error.is_none(), "{run:?}");
    let op = op_of(call(&mut c, Request::Native { op_id: op.id.clone(), run }));
    assert!(op.native.as_ref().unwrap().quiet);
    assert_eq!(op.entry_after, Some(EntryState::Gone));
    let json = serde_json::to_string(&Request::Native { op_id: "op-1".into(), run: NativeRun { quiet: true, ..Default::default() } }).unwrap();
    assert!(json.contains("\"quiet\":true"), "{json}");
    assert!(!serde_json::to_string(&NativeRun::default()).unwrap().contains("quiet"), "absent when false");
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Windows components through the pipe (docs/windows-components.md)
// ---------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn components_reads_through_the_pipe_use_the_fake() {
    use uni_core::wincomp::{ComponentKind, Source};
    let f = Fixture::new();
    uni_core::sandbox::seed_components(&f.env).unwrap();
    let s = start(&f);
    let mut c = connect(&s);
    match call(&mut c, Request::ComponentsList {}) {
        Reply::Components { list } => {
            assert_eq!(list.source, Source::Fake);
            assert!(list.features.iter().any(|x| x.name == "TelnetClient") && !list.updates.is_empty());
        }
        other => panic!("{other:?}"),
    }
    // the live spelling comes back whatever case the request used
    match call(&mut c, Request::ComponentDetails { kind: ComponentKind::Feature, name: "printing-foundation-internetprinting-client".into() }) {
        Reply::ComponentDetails { details } => {
            assert_eq!(details.name, "Printing-Foundation-InternetPrinting-Client");
            assert_eq!(details.parents, ["Printing-Foundation-Features"]);
        }
        other => panic!("{other:?}"),
    }
    // a name outside the charset, an empty one and an unknown one are normal errors; the session goes on
    for bad in ["", "a b", "a;b", "..\\x"] {
        assert!(error_of(call(&mut c, Request::ComponentDetails { kind: ComponentKind::Update, name: bad.into() })).contains("not valid"), "{bad:?}");
    }
    assert!(error_of(call(&mut c, Request::ComponentDetails { kind: ComponentKind::Feature, name: "NoSuchFeature".into() })).contains("no such"));
    assert!(matches!(call(&mut c, Request::ComponentsList {}), Reply::Components { .. }));
    drop(c);
    s.thread.join().unwrap().unwrap();
}

// ---------- the end-of-session sweep of the protected store (docs/backups.md "Protected store") ----------

/// 2026-11-02 UTC: after the clock floor under which a record never ages, and long before today.
const OLD_MS: u64 = 1_793_491_200_000 + 86_400_000;

/// An applied operation of the protected store, aged to `OLD_MS`; the protected store's settings say `auto` with the core's floor of 7 days, so it is
/// due long ago. Made without a session: the helper is only started for the end of it.
fn aged(f: &Fixture, auto: bool) -> Operation {
    let penv = store::open(&f.env).unwrap();
    let op = ops::begin(&penv, NOTES, false).unwrap();
    let op = ops::run_native(&penv, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&penv, &op.id).unwrap();
    let mut op = ops::apply(&penv, &op.id, &selectable(&op)).unwrap();
    assert!(ops::has_backup(&op));
    op.created_ms = OLD_MS;
    for i in &mut op.items {
        i.at_ms = OLD_MS;
        i.restore_ms = None;
    }
    ops::save(&penv, &op).unwrap();
    let manifest = f.root.join("pstore").join("operations").join(&op.id).join("manifest.json");
    std::fs::OpenOptions::new().write(true).open(manifest).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_millis(OLD_MS)).unwrap();
    settings::set(&penv, 0, auto, 7, true).unwrap();
    op
}

fn reload(f: &Fixture, op: &Operation) -> Operation {
    ops::load(&store::open(&f.env).unwrap(), &op.id).unwrap()
}

/// A session that only says Hello and leaves.
fn visit(f: &Fixture, user: Option<Env>) {
    let s = start_with(f, user);
    drop(connect(&s));
    s.thread.join().unwrap().unwrap();
}

/// R1-1: a restore made in the session is not preceded by a purge, and the restored operation is no longer due at the end.
#[test]
fn a_restore_in_the_session_is_not_swept_first() {
    let f = Fixture::new();
    let op = aged(&f, true);
    let s = start(&f);
    let mut c = connect(&s);
    let restored = op_of(call(&mut c, Request::Restore { op_id: op.id.clone() }));
    assert_eq!(restored.status, OpStatus::Restored, "{:?}", restored.status_detail);
    drop(c);
    s.thread.join().unwrap().unwrap();
    let after = reload(&f, &op);
    assert!(after.backup_deleted.is_none(), "restored, not purged");
    assert_eq!(after.status, OpStatus::Restored);
}

#[test]
fn an_overdue_backup_goes_when_the_client_leaves() {
    let f = Fixture::new();
    let op = aged(&f, true);
    let q = f.root.join("pstore").join("operations").join(&op.id).join("q");
    assert!(q.is_dir());
    visit(&f, None);
    let after = reload(&f, &op);
    assert!(after.backup_deleted.is_some() && !ops::has_backup(&after), "purged at the end of the session");
    assert!(!q.exists());
    assert_eq!(after.items.len(), op.items.len(), "the record stays");
}

#[test]
fn a_backup_that_is_not_due_stays() {
    let f = Fixture::new();
    let penv = store::open(&f.env).unwrap();
    let op = ops::begin(&penv, NOTES, false).unwrap();
    let op = ops::run_native(&penv, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&penv, &op.id).unwrap();
    let op = ops::apply(&penv, &op.id, &selectable(&op)).unwrap();
    settings::set(&penv, 0, true, 7, true).unwrap();
    visit(&f, None);
    assert!(reload(&f, &op).backup_deleted.is_none(), "a fresh operation is kept");
}

#[test]
fn automatic_deletion_off_keeps_a_backup_and_finishes_an_unfinished_purge() {
    let f = Fixture::new();
    let op = aged(&f, false);
    visit(&f, None);
    assert!(reload(&f, &op).backup_deleted.is_none(), "off keeps an old backup");
    // a purge that was marked but never finished is finished whatever the setting
    let penv = store::open(&f.env).unwrap();
    let mut marked = reload(&f, &op);
    marked.backup_deleted = Some(1);
    ops::save(&penv, &marked).unwrap();
    visit(&f, None);
    let after = reload(&f, &op);
    assert!(after.backup_deleted.is_some() && !ops::has_backup(&after), "finished");
}

/// The user store's settings can only make the sweep safer (the safer of the two files applies).
#[test]
fn the_user_stores_longer_period_keeps_the_backup() {
    let f = Fixture::new();
    let op = aged(&f, true);
    settings::set(&f.env, 0, true, 3650, true).unwrap();
    visit(&f, Some(f.env.clone()));
    assert!(reload(&f, &op).backup_deleted.is_none());
    visit(&f, None);
    assert!(reload(&f, &op).backup_deleted.is_some(), "without that file the protected store's own period decides");
}

/// A session that broke the protocol sweeps nothing.
#[test]
fn a_session_ended_by_a_protocol_error_does_not_sweep() {
    let f = Fixture::new();
    let op = aged(&f, true);
    let s = start(&f);
    let mut p = raw(&s);
    hello(&s, &mut p);
    put_bytes(&mut p, b"{bad");
    assert!(error_of(get(&mut p).unwrap()).contains("bad request"));
    assert!(s.thread.join().unwrap().is_err());
    assert!(reload(&f, &op).backup_deleted.is_none());
}

/// The decision itself: another instance skips the sweep and changes nothing, the next one deletes; a user store never sweeps.
#[test]
fn the_sweep_is_skipped_while_another_instance_runs() {
    let f = Fixture::new();
    let op = aged(&f, true);
    let penv = store::open(&f.env).unwrap();
    assert!(helper::sweep_at_end(&penv, None, &|| true).is_none());
    assert!(reload(&f, &op).backup_deleted.is_none(), "skipped: nothing changed");
    assert!(helper::sweep_at_end(&f.env, None, &|| false).is_none(), "a user store is never swept");
    assert!(reload(&f, &op).backup_deleted.is_none());
    let r = helper::sweep_at_end(&penv, None, &|| false).expect("swept the next time");
    assert_eq!(r.purged.len(), 1);
    assert!(reload(&f, &op).backup_deleted.is_some());
}
