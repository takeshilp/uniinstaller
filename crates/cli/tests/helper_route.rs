#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! The `--elevate` route in process: the helper serves on a thread over a fixture protected store (`<root>\pstore`, no DACL), and the command flow is given
//! that connection. Nothing here elevates or touches the real ProgramData; the real spawn is the ignored test of `spawn.rs`.
mod common;
use common::*;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use uni_cli::exit::*;
use uni_cli::flow::{self, Ctx, Opts};
use uni_core::helper::{self, Client};
use uni_core::model::*;
use uni_core::{elevation, store};

struct Served {
    thread: std::thread::JoinHandle<uni_core::Result<helper::Served>>,
}

/// A helper on the fixture's protected store and a connection to it.
fn helper_for(f: &Fx) -> (Client, Served) {
    let env = store::open(&f.env).unwrap();
    let (pipe, nonce) = (helper::new_pipe_name().unwrap(), helper::random_hex(32).unwrap());
    let (p, n) = (pipe.clone(), nonce.clone());
    let own_sid = elevation::user_sid().unwrap();
    let connected = Arc::new(AtomicBool::new(false));
    let thread = std::thread::spawn(move || helper::serve(env, &p, &n, &own_sid, env!("CARGO_PKG_VERSION"), Some(&connected)));
    let c = Client::connect(&pipe, &nonce, std::process::id(), Instant::now() + Duration::from_secs(10), &mut || true).unwrap();
    (c, Served { thread })
}

fn code(r: R<i32>) -> i32 {
    r.unwrap_or_else(|f| f.code)
}

fn pstore_ops(f: &Fx) -> Vec<String> {
    std::fs::read_dir(f.env.data_dir.parent().unwrap().join("pstore").join("operations")).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default()
}

#[test]
fn the_whole_flow_through_the_helper() {
    let f = Fx::new();
    let (client, served) = helper_for(&f);
    let mut c: Ctx = f.ctx(false, &[]);
    c.client = Some(client);
    let list = f.tok("list.json");
    assert_eq!(code(flow::prepare(&mut c, &Opts { out: Some(list.clone()), ..opts(&[NOTES]) })), 0);
    // begin through the helper, the uninstaller here, its result back
    let r = code(flow::uninstall(&mut c, &Opts { seen: Some(list), ..opts(&[NOTES]) }));
    assert_eq!(r, DONE);
    let ops_here = pstore_ops(&f);
    assert_eq!(ops_here.len(), 1, "the operation is in the protected store");
    assert!(std::fs::read_dir(f.env.data_dir.join("operations")).map(|r| r.count()).unwrap_or(0) == 0, "and not in the user store");
    let op = ops_here[0].clone();
    assert!(c.read_op(&op).unwrap().protected);
    let plan = f.tok("plan.json");
    assert_eq!(code(flow::review(&mut c, &Opts { out: Some(plan.clone()), ..opts(&[&op]) })), 0);
    // a rescan: the first token is stale
    let first = f.tok("first.json");
    std::fs::copy(&plan, &first).unwrap();
    assert_eq!(code(flow::review(&mut c, &opts(&[&op]))), 0);
    assert_eq!(code(flow::apply(&mut c, &Opts { seen: Some(first), ..opts(&[&op]) })), REFUSED);
    assert_eq!(code(flow::review(&mut c, &Opts { out: Some(plan.clone()), ..opts(&[&op]) })), 0);
    let r = code(flow::apply(&mut c, &Opts { seen: Some(plan), ..opts(&[&op]) }));
    assert!(r == DONE || r == ATTENTION, "{r}");
    assert!(c.read_op(&op).unwrap().items.iter().any(|i| i.status == ItemStatus::Removed));
    let hist = f.tok("op.json");
    assert_eq!(code(flow::history(&mut c, &Opts { out: Some(hist.clone()), ..opts(&[&op]) })), 0);
    assert_eq!(code(flow::restore(&mut c, &Opts { seen: Some(hist), ..opts(&[&op]) })), 0);
    assert_eq!(c.read_op(&op).unwrap().status, OpStatus::Restored);
    drop(c);
    let _ = served.thread.join();
}

#[test]
fn a_protected_operation_without_rights_says_so() {
    let f = Fx::new();
    let (client, served) = helper_for(&f);
    let mut c = f.ctx(false, &[]);
    c.client = Some(client);
    let list = f.tok("list.json");
    assert_eq!(code(flow::prepare(&mut c, &Opts { out: Some(list.clone()), ..opts(&[NOTES]) })), 0);
    assert_eq!(code(flow::uninstall(&mut c, &Opts { seen: Some(list), ..opts(&[NOTES]) })), DONE);
    let op = pstore_ops(&f).remove(0);
    drop(c);
    let _ = served.thread.join();
    // a later `uni` without --elevate: it can read the operation but not change it
    let mut plain = f.ctx(false, &[]);
    assert_eq!(code(flow::review(&mut plain, &opts(&[&op]))), RIGHTS);
    assert_eq!(code(flow::holders(&mut plain, &opts(&[&op]))), RIGHTS);
    assert_eq!(code(flow::history(&mut plain, &opts(&[&op]))), DONE, "reading needs no rights");
    // --elevate that cannot start (a launcher that says declined)
    plain.launch = Some(Box::new(|| Err(helper::HelperState::Refused {})));
    assert_eq!(code(flow::review(&mut plain, &opts(&[&op]))), RIGHTS);
}

#[test]
fn a_helper_of_another_version_is_refused() {
    let f = Fx::new();
    let (client, served) = helper_for(&f);
    assert!(matches!(helper::accept_version(client, "9.9.9"), Err(helper::HelperState::Failed { error }) if error == "helper of another version"));
    let _ = served.thread.join();
}

#[test]
fn the_restore_point_goes_through_the_helper_too() {
    let f = Fx::new();
    let (client, served) = helper_for(&f);
    let mut c = f.ctx(false, &[]);
    c.client = Some(client);
    let list = f.tok("list.json");
    assert_eq!(code(flow::prepare(&mut c, &Opts { out: Some(list.clone()), ..opts(&[NOTES]) })), 0);
    assert_eq!(code(flow::uninstall(&mut c, &Opts { seen: Some(list), restore_point: true, ..opts(&[NOTES]) })), DONE);
    let op = pstore_ops(&f).remove(0);
    assert_eq!(c.read_op(&op).unwrap().restore_point.map(|p| p.outcome), Some(PointOutcome::Created));
    drop(c);
    let _ = served.thread.join();
}
