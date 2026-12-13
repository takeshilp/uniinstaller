#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! RedirectionGuard (docs/redirection-guard.md). EVERY test of this binary runs in a process that turned the guard on (children inherit it), so
//! nothing else belongs here; the guard is part of the fixture constructor (`fixture`). Skipped, with a note, on a build without the policy.
mod common;
use common::Fixture;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use uni_core::elevation::{self, Guard};
use uni_core::paths::{self, Look};
use std::process::Command;
use std::time::{Duration, Instant};
use uni_core::helper::{self, Reply, Request};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::{ops, store};

const UNTRUSTED: &str = "448";

static GUARD: OnceLock<Guard> = OnceLock::new();

/// A fixture in a guarded process, or None (with a note) when the policy is not available.
fn fixture() -> Option<Fixture> {
    match GUARD.get_or_init(elevation::redirection_guard) {
        Guard::On => Some(Fixture::new()),
        g => {
            eprintln!("skipped: RedirectionGuard is {g:?} on this build");
            None
        }
    }
}

/// A fixture for the tests whose junction must be untrusted: a junction made by an elevated process (an elevated CI runner) is made with rights, so the
/// guard rightly lets it through and these tests have nothing to show; skipped with a note there (the lab's guard-junction runs them unelevated).
fn untrusted_fixture() -> Option<Fixture> {
    if elevation::is_elevated() {
        eprintln!("skipped: this process is elevated, so a junction it makes is trusted");
        return None;
    }
    fixture()
}

/// `<dir>\target` (with `x`, `sub\y`) and `<dir>\j`, a junction made by this unelevated process to it: untrusted.
struct Link {
    link: PathBuf,
    #[allow(dead_code)]
    target: PathBuf,
}

fn link_in(dir: &Path) -> Link {
    let dir = paths::canonical(dir).unwrap();
    let (target, link) = (dir.join("target"), dir.join("j"));
    fs::create_dir_all(target.join("sub")).unwrap();
    fs::write(target.join("x"), b"x").unwrap();
    fs::write(target.join(r"sub\y"), b"y").unwrap();
    paths::make_junction(&link, &target).unwrap();
    Link { link, target }
}

fn code<T>(r: io::Result<T>) -> String {
    match r {
        Ok(_) => "ok".into(),
        Err(e) => e.raw_os_error().map_or_else(|| format!("{:?}", e.kind()), |c| c.to_string()),
    }
}

#[test]
fn the_guard_is_on_and_stays_on() {
    let Some(_f) = fixture() else { return };
    assert_eq!(elevation::redirection_flags(None), Some(1));
    assert_eq!(elevation::redirection_guard(), Guard::On, "a second call is harmless");
    assert_eq!(elevation::redirection_flags(None), Some(1));
    // turning it off is refused
    let off = 0u32;
    // SAFETY: a u32 policy buffer of the stated size, for this process.
    let r = unsafe {
        windows::Win32::System::Threading::SetProcessMitigationPolicy(windows::Win32::System::Threading::ProcessRedirectionTrustPolicy, &off as *const u32 as *const _, 4)
    };
    assert!(r.is_err(), "the policy cannot be turned off");
    assert_eq!(elevation::redirection_flags(None), Some(1));
}

/// The calls the crate uses, a junction made without rights as an intermediate component (`j\x`) and as the final one (`j`).
/// Section 2.3 of the plan and the site table rely on the 448 rows; the printed table goes into docs/redirection-guard.md.
#[test]
fn measured_table_of_the_crates_calls() {
    let Some(f) = fixture() else { return };
    let l = link_in(f.second_dir());
    let (j, jx) = (l.link.clone(), l.link.join("x"));
    let jsub = l.link.join(r"sub\y");
    let missing = l.link.join("a").join("b");
    let parent_listing = fs::read_dir(l.link.parent().unwrap()).unwrap().flatten().find(|e| e.file_name() == "j").unwrap();
    let rows: Vec<(&str, String, String)> = vec![
        ("fs::metadata", code(fs::metadata(&j)), code(fs::metadata(&jx))),
        ("fs::symlink_metadata", code(fs::symlink_metadata(&j)), code(fs::symlink_metadata(&jx))),
        ("fs::read_dir", code(fs::read_dir(&j)), code(fs::read_dir(l.link.join("sub")))),
        ("fs::canonicalize", code(fs::canonicalize(&j)), code(fs::canonicalize(&jx))),
        ("File::open", code(fs::File::open(&j)), code(fs::File::open(&jx))),
        ("fs::create_dir_all(j\\a\\b)", code(fs::create_dir_all(&missing)), code(fs::create_dir_all(l.link.join(r"sub\a")))),
        ("paths::file_id", code(paths::file_id(&j)), code(paths::file_id(&jx))),
        ("paths::is_reparse", code(paths::is_reparse(&j)), code(paths::is_reparse(&jx))),
        ("paths::canonical (resolves it)", code(paths::canonical(&j)), code(paths::canonical(&jsub))),
        ("DirEntry::metadata of the parent's listing", code(parent_listing.metadata()), "-".into()),
        ("Path::exists", format!("{}", j.exists()), format!("{}", jx.exists())),
        ("force::owner_sid", format!("{:?}", uni_core::force::owner_sid(&j).is_some()), format!("{:?}", uni_core::force::owner_sid(&jx).is_some())),
    ];
    println!("{:<44} {:>12} {:>12}", "call", "j (final)", "j\\x (inside)");
    for (name, a, b) in &rows {
        println!("{name:<44} {a:>12} {b:>12}");
    }
}

#[test]
fn the_rows_the_design_relies_on() {
    let Some(f) = untrusted_fixture() else { return };
    let l = link_in(f.second_dir());
    let (j, jx) = (l.link.clone(), l.link.join("x"));
    // inside the junction every call fails with 448; the junction itself can still be looked at and identified
    for (name, r) in [
        ("metadata", code(fs::metadata(&jx))),
        ("symlink_metadata", code(fs::symlink_metadata(&jx))),
        ("read_dir", code(fs::read_dir(&j))),
        ("canonicalize", code(fs::canonicalize(&jx))),
        ("open", code(fs::File::open(&jx))),
        ("create_dir_all", code(fs::create_dir_all(l.link.join(r"a\b")))),
        ("file_id", code(paths::file_id(&jx))),
    ] {
        assert_eq!(r, UNTRUSTED, "{name}");
    }
    assert_eq!(code(fs::symlink_metadata(&j)), "ok");
    assert_eq!(code(paths::file_id(&j)), "ok");
    assert!(paths::is_reparse(&j).unwrap());
    assert!(!l.target.join("a").exists(), "create_dir_all created nothing behind the junction");
    // the new look: Unknown, never Absent, and `exists` folds it into "no"
    assert_eq!(paths::look(&jx), Look::Unknown);
    assert_eq!(paths::look(&l.link.join("nope")), Look::Unknown, "even a name that is not there: the traversal is refused first");
    assert_eq!(paths::look_link(&j), Look::Dir);
    assert!(paths::present(&jx));
    assert!(!jx.exists());
    assert_eq!(paths::look(&l.target.join("x")), Look::File);
    assert_eq!(paths::look(&l.target.join("missing")), Look::Absent);
    // the parent's listing works, and so does deleting the junction
    assert!(fs::read_dir(l.link.parent().unwrap()).unwrap().flatten().any(|e| e.file_name() == "j"));
    fs::remove_dir(&j).unwrap();
    assert_eq!(paths::look_link(&j), Look::Absent);
}

/// Children inherit the policy: a `cmd` reading through the junction fails too.
#[test]
fn children_inherit_the_guard() {
    let Some(f) = untrusted_fixture() else { return };
    let l = link_in(f.second_dir());
    let out = Command::new("cmd").arg("/C").arg("type").arg(l.link.join("x")).output().unwrap();
    assert!(!out.status.success(), "a child of a guarded process traversed the junction: {out:?}");
    let ok = Command::new("cmd").arg("/C").arg("type").arg(l.target.join("x")).output().unwrap();
    assert!(ok.status.success(), "the same file through its real path is readable");
}

/// The 448 events of the process in `Microsoft-Windows-Security-Mitigations/KernelMode` (Id 32 blocked, 31 audit): distinct `OperationPath`s.
/// None when the channel is not readable.
fn mitigation_events(id: u32, pid: u32) -> Option<Vec<String>> {
    let script = format!(
        "$ErrorActionPreference='Stop'; try {{ $ev = Get-WinEvent -FilterHashtable @{{LogName='Microsoft-Windows-Security-Mitigations/KernelMode';Id={id}}} -MaxEvents 400 }} catch {{ if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound*') {{ exit 0 }} else {{ Write-Output 'CHANNEL-ERROR'; exit 0 }} }}; foreach ($e in $ev) {{ $x=[xml]$e.ToXml(); $d=@{{}}; foreach ($n in $x.Event.EventData.Data) {{ $d[$n.Name]=$n.'#text' }}; if ([int64]$d['ProcessId'] -eq {pid}) {{ $d['OperationPath'] }} }}"
    );
    let out = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if text.contains("CHANNEL-ERROR") {
        return None;
    }
    let mut v: Vec<String> = text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    v.sort();
    v.dedup();
    Some(v)
}

/// Event 32 appears for a blocked traversal, with the junction's path (no drive letter) as the operation path: the guard fired and is observable.
/// The traversal is made by a child (`cmd /C type`, which inherits the policy) so that the event has a fresh process id: the system limits the events
/// one process may log, and the other tests of this binary use up this process's share.
#[test]
fn a_blocked_traversal_logs_event_32() {
    let Some(f) = untrusted_fixture() else { return };
    let l = link_in(f.second_dir());
    let mut child = Command::new("cmd").arg("/C").arg("type").arg(l.link.join("x")).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let pid = child.id();
    assert!(!child.wait().unwrap().success());
    let want = l.link.to_string_lossy().split_once(':').unwrap().1.to_lowercase();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let Some(paths) = mitigation_events(32, pid) else {
            eprintln!("skipped: the KernelMode channel is not readable here");
            return;
        };
        println!("event 32 paths of pid {pid}: {paths:?}");
        if paths.iter().any(|p| p.to_lowercase().contains(&want)) {
            return;
        }
        assert!(std::time::Instant::now() < until, "no event 32 for {want} within 20 s: {paths:?}");
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// S3: `canonical` resolves a junction the guard refuses, the answer is the one an unguarded process gets, and `is_canonical` still refuses the path.
#[test]
fn canonical_resolves_an_untrusted_junction() {
    let Some(f) = untrusted_fixture() else { return };
    let l = link_in(f.second_dir());
    let want = paths::canonical(&l.target).unwrap();
    assert_eq!(paths::canonical(&l.link.join("x")).unwrap(), want.join("x"));
    assert_eq!(paths::canonical(&l.link).unwrap(), want);
    assert_eq!(paths::canonical(&l.link.join(r"sub\y")).unwrap(), want.join(r"sub\y"));
    assert_eq!(paths::canonical(&l.link.join(r"missing\y")).unwrap(), want.join(r"missing\y"), "a missing tail is appended as written");
    assert!(!paths::is_canonical(&l.link.join("x")) && !paths::is_canonical(&l.link));
    assert!(paths::is_canonical(&want.join("x")));
    // a junction to a junction, and a link out of a target
    let outer = f.second_dir().join("outer");
    paths::make_junction(&outer, &l.link).unwrap();
    assert_eq!(paths::canonical(&outer.join("x")).unwrap(), want.join("x"), "a chain of two untrusted junctions");
    // a relative or dotted spelling is refused, never guessed
    assert_eq!(paths::canonical(&l.link.join(r"sub\..\x")).unwrap_err().raw_os_error(), Some(448));
    let _ = fs::remove_dir(&outer);
}

/// A junction to a folder under a mount the resolver does not accept (UNC, a device) is refused with 448, not followed.
#[test]
fn canonical_refuses_other_targets() {
    let Some(f) = untrusted_fixture() else { return };
    let dir = paths::canonical(f.second_dir()).unwrap();
    let unc = dir.join("unc");
    // `mklink /J` accepts only a local folder, so the refused forms are covered by the pure table in paths.rs; here a junction to a missing folder
    let gone = dir.join("gone-target");
    fs::create_dir(&gone).unwrap();
    paths::make_junction(&unc, &gone).unwrap();
    fs::remove_dir(&gone).unwrap();
    assert_eq!(paths::look(&unc.join("x")), Look::Unknown, "a dangling untrusted junction still cannot be looked through");
    // resolving ends at the target, which is gone: the tail is appended
    assert_eq!(paths::canonical(&unc.join("x")).unwrap(), paths::canonical(&dir).unwrap().join(r"gone-target\x"));
    let _ = fs::remove_dir(&unc);
}

/// S4b, elevation shortcut 10 for junctions made without rights: a restore whose missing parent chain starts behind an untrusted junction is `Failed`
/// with the redirected-folder detail, and no empty folder is created behind the link.
#[test]
fn restore_behind_an_untrusted_junction_fails_and_creates_nothing() {
    let Some(f) = untrusted_fixture() else { return };
    let l = link_in(f.second_dir());
    let q = f.second_dir().join("q-payload");
    fs::write(&q, b"payload").unwrap();
    let original = l.link.join(r"missing1\missing2\file.txt");
    let (st, detail) = paths::restore_path(&q, &original);
    assert_eq!(st, uni_core::model::RestoreStatus::Failed);
    assert_eq!(detail.as_deref(), Some(paths::REDIRECTED_DETAIL));
    assert!(!l.target.join("missing1").exists(), "nothing was created behind the junction");
    assert!(q.exists(), "the payload stays in quarantine");
    // the junction itself as the parent: the folder behind it is the same refusal
    let (st, detail) = paths::restore_path(&q, &l.link.join("file.txt"));
    assert_eq!((st, detail.as_deref()), (uni_core::model::RestoreStatus::Failed, Some(paths::REDIRECTED_DETAIL)));
    assert!(!l.target.join("file.txt").exists());
}

/// `move_checked` of a path behind an untrusted junction moves nothing and says why (an error, not "changed"): the open of the object is refused.
#[test]
fn move_checked_behind_an_untrusted_junction_moves_nothing() {
    let Some(f) = untrusted_fixture() else { return };
    let l = link_in(f.second_dir());
    let id = paths::file_id(&l.target.join("x")).unwrap();
    let dst = f.second_dir().join("moved");
    let r = paths::move_checked(&l.link.join("x"), id, &dst);
    assert_eq!(code(r), UNTRUSTED);
    assert!(l.target.join("x").exists() && !dst.exists());
    // the junction itself moves as itself (open without following), not what it points to
    let jid = paths::file_id(&l.link).unwrap();
    assert!(paths::move_checked(&l.link, jid, &dst).unwrap());
    assert!(l.target.join("x").exists(), "the target of the moved junction is untouched");
}

/// S4b: a whole helper session (Begin, Native, Scan, Apply, Restore) served by a guarded process: the stage-1 and stage-2 flow works unchanged when the guard is on
/// (the real helper is guarded from its first statement). The sandbox stand-in uninstaller is a child of this process and inherits the guard, which the
/// helper itself never has (it runs no uninstaller).
#[test]
fn a_guarded_helper_session_applies_and_restores() {
    let Some(f) = fixture() else { return };
    let env = store::open(&f.env).unwrap();
    assert!(env.protected);
    let (pipe, nonce) = (helper::new_pipe_name().unwrap(), helper::random_hex(32).unwrap());
    let (p, n) = (pipe.clone(), nonce.clone());
    let own_sid = elevation::user_sid().unwrap();
    let thread = std::thread::spawn(move || helper::serve(env, None, &p, &n, &own_sid, "test-version", None));
    let mut c = helper::Client::connect(&pipe, &nonce, std::process::id(), Instant::now() + Duration::from_secs(10), &mut || true).unwrap();
    let mut op_of = |r: Request| match c.call(&r).unwrap() {
        Reply::Op { op } => *op,
        other => panic!("expected an operation, got {other:?}"),
    };
    let op = op_of(Request::Begin { app_id: "HKCU64:SandboxNotes".into(), hidden_ok: false });
    let opts = RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() };
    let run = ops::run_launch(&f.env, &op.launch, &opts).unwrap();
    assert!(run.launch_error.is_none(), "{run:?}");
    let op = op_of(Request::Native { op_id: op.id.clone(), run });
    let scanned = op_of(Request::Scan { op_id: op.id.clone() });
    let ids: Vec<String> = scanned.plan.as_ref().unwrap().candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect();
    assert!(ids.len() >= 10, "{ids:?}");
    let plan_ms = scanned.plan.as_ref().unwrap().created_ms;
    let applied = op_of(Request::Apply { op_id: op.id.clone(), plan_ms, ids, unblock: vec![] });
    assert!(!applied.items.is_empty() && applied.items.iter().all(|i| i.status == ItemStatus::Removed), "{:#?}", applied.items);
    let restored = op_of(Request::Restore { op_id: op.id.clone() });
    assert_eq!(restored.status, OpStatus::Restored, "{:?}", restored.status_detail);
    drop(c);
    thread.join().unwrap().unwrap();
}

/// `make_mount_point` (the lab's plant) makes a real junction, in process, that the guard refuses like one made by `mklink`.
#[test]
fn an_in_process_junction_is_untrusted_too() {
    let Some(f) = untrusted_fixture() else { return };
    let (target, link) = (paths::canonical(f.second_dir()).unwrap().join("t"), paths::canonical(f.second_dir()).unwrap().join("l"));
    fs::create_dir(&target).unwrap();
    fs::write(target.join("x"), b"x").unwrap();
    paths::make_mount_point(&link, &target).unwrap();
    assert_eq!(code(fs::metadata(link.join("x"))), UNTRUSTED);
    assert_eq!(paths::canonical(&link.join("x")).unwrap(), target.join("x"));
    assert!(paths::make_mount_point(&link, &target).is_err(), "an existing folder is not overwritten");
}
