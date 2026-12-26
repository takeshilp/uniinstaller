#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! The startup manager, read and switch (roadmap 3c, S1 and S2), on the fixture sandbox: every place is a stand-in under the sandbox registry key or
//! the sandbox folders, so nothing here touches the real Run keys, Task Scheduler or the Service Control Manager.
mod common;
use common::Fixture;
use uni_core::model::*;
use uni_core::sandbox::seed_startup;
use uni_core::startup::{self, Approved};
use uni_core::{registry, sysobj};

fn seeded() -> Fixture {
    let f = Fixture::new();
    seed_startup(&f.env).unwrap();
    f
}

fn all(f: &Fixture) -> StartupList {
    startup::list(&f.env, None).unwrap()
}

fn entry(f: &Fixture, kind: StartupKind, name: &str) -> StartupEntry {
    let l = all(f);
    l.entries.into_iter().find(|e| e.kind == kind && e.name == name).unwrap_or_else(|| panic!("no {kind:?} entry {name}"))
}

fn is_err(r: &uni_core::Result<StartupSet>, code: &str) -> bool {
    r.as_ref().err().is_some_and(|e| e.0.contains(code))
}

#[test]
fn approved_encoding() {
    let on = startup::approved_bytes(true, 1_700_000_000_000);
    assert_eq!(on, [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let off = startup::approved_bytes(false, 1_700_000_000_000);
    assert_eq!(off.len(), 12);
    assert_eq!(off[..4], [3, 0, 0, 0]);
    let ft = u64::from_le_bytes(off[4..].try_into().unwrap());
    assert_eq!(startup::filetime_to_ms(ft), Some(1_700_000_000_000));
    let val = |data: &[u8]| RegVal { name: "x".into(), kind: 3, data: data.to_vec() };
    assert_eq!(startup::decode_approved(None), Approved::Absent);
    assert_eq!(startup::decode_approved(Some(&val(&on))), Approved::Plain { on: true, time_ms: None });
    assert_eq!(startup::decode_approved(Some(&val(&off))), Approved::Plain { on: false, time_ms: Some(1_700_000_000_000) });
    let mut seven = off.clone();
    seven[0] = 7;
    assert!(matches!(startup::decode_approved(Some(&val(&seven))), Approved::Bit2 { on: false, .. }));
    assert!(!startup::decode_approved(Some(&val(&seven))).can_toggle());
    // an 8-byte value, a stray byte 1, an unknown flag and a REG_DWORD are never switched
    assert_eq!(startup::decode_approved(Some(&val(&[2, 0, 0, 0, 0, 0, 0, 0]))), Approved::Unknown);
    let mut stray = off.clone();
    stray[1] = 1;
    assert_eq!(startup::decode_approved(Some(&val(&stray))), Approved::Unknown);
    let mut flag = off.clone();
    flag[0] = 4;
    assert_eq!(startup::decode_approved(Some(&val(&flag))), Approved::Unknown);
    assert_eq!(startup::decode_approved(Some(&RegVal { name: "x".into(), kind: 4, data: off })), Approved::Unknown);
}

#[test]
fn list_reads_every_place() {
    let f = seeded();
    let l = all(&f);
    assert!(l.unread.is_empty(), "{:?}", l.unread);
    let app = entry(&f, StartupKind::Run, "Sandbox Startup App");
    assert_eq!((app.scope, app.state, app.file_state), (Scope::User, OnOff::On, FileState::Present));
    assert!(app.report_only.is_none() && app.blocks.is_empty());
    // a value Task Manager switched off, with the time it did
    let off = entry(&f, StartupKind::Run, "Sandbox System Notepad");
    assert_eq!(off.state, OnOff::Off);
    assert_eq!(off.disabled_ms, Some(1_700_000_000_000));
    assert!(off.system, "a Windows program is hidden by default");
    // the unquoted path with spaces exists; the first-token guess is not judged; a stray 8-byte flag is not switched
    assert_eq!(entry(&f, StartupKind::Run, "Sandbox Spaces").file_state, FileState::Present);
    let guess = entry(&f, StartupKind::Run, "Sandbox First Token");
    assert_eq!(guess.file_state, FileState::Unresolved);
    assert_eq!(guess.state, OnOff::Unknown);
    assert!(!guess.deletable);
    // bit 2 values are shown and not switched
    let sp = entry(&f, StartupKind::Run, "Sandbox Spaces");
    assert_eq!(sp.state, OnOff::Off);
    assert_eq!(sp.report_only.as_deref(), Some("flags"));
    // RunOnce and policy entries are shown only
    assert_eq!(entry(&f, StartupKind::RunOnce, "Sandbox Once").report_only.as_deref(), Some("once"));
    assert_eq!(entry(&f, StartupKind::Policy, "Sandbox Policy").report_only.as_deref(), Some("policy"));
    // machine places
    assert_eq!(entry(&f, StartupKind::Run, "Sandbox Machine App").scope, Scope::Machine);
    assert_eq!(entry(&f, StartupKind::Run, "Sandbox Machine Gone").file_state, FileState::Gone);
    // folder items: the shortcuts, the script; desktop.ini is never listed; a junction is shown only
    for n in ["Sandbox Startup.lnk", "Sandbox Gone Link.lnk", "Sandbox Script.bat"] {
        entry(&f, StartupKind::Folder, n);
    }
    assert!(!l.entries.iter().any(|e| e.name.eq_ignore_ascii_case("desktop.ini")));
    assert_eq!(entry(&f, StartupKind::Folder, "Sandbox Link").report_only.as_deref(), Some("link"));
    assert_eq!(entry(&f, StartupKind::Folder, "Sandbox Script.bat").state, OnOff::Off);
    assert_eq!(entry(&f, StartupKind::Folder, "Sandbox Common.lnk").scope, Scope::Machine);
    // the stand-in values of the approved key that have no entry are not listed
    assert!(!l.entries.iter().any(|e| e.name == "Sandbox Orphan"));
    // packages: the four states of the registered package, never the unregistered family
    let states: Vec<_> = l.entries.iter().filter(|e| e.kind == StartupKind::Package).map(|e| (e.pkg_state.unwrap(), e.state)).collect();
    assert_eq!(states.len(), 4, "{states:?}");
    assert!(l.entries.iter().filter(|e| e.kind == StartupKind::Package).all(|e| e.report_only.as_deref() == Some("package")));
    assert!(!l.entries.iter().any(|e| e.place.contains("Unregistered")));
    // tasks: only those with a logon or boot trigger
    let logon = entry(&f, StartupKind::Task, "Sandbox Notes Logon");
    assert_eq!((logon.trigger, logon.state, logon.last_run_ms), (Some(TaskTrigger::Logon), OnOff::On, Some(1_700_000_000_000)));
    assert_eq!(entry(&f, StartupKind::Task, "Boot Check").trigger, Some(TaskTrigger::Boot));
    assert!(!all(&f).entries.iter().any(|e| e.name == "Daily"));
    assert!(entry(&f, StartupKind::Task, "Sandbox Logon").system);
    // services: automatic ones; drivers and per-user templates never
    let svc = entry(&f, StartupKind::Service, "SandboxStartSvc display");
    assert!(svc.start.unwrap().delayed);
    assert!(!l.entries.iter().any(|e| e.name == "SandboxDriverSvc" || e.name == "SandboxTemplateSvc"));
    assert!(entry(&f, StartupKind::Service, "SandboxAvSvc display").blocks.iter().any(|b| b.code == BlockCode::ProtectedPath));
    assert!(entry(&f, StartupKind::Service, "SandboxProtSvc display").blocks.iter().any(|b| b.code == BlockCode::ProtectedPath));
    // every row carries both bindings
    assert!(l.entries.iter().all(|e| startup::check_seen(&e.seen).is_ok() && startup::check_seen(&e.seen_delete).is_ok()));
}

#[test]
fn file_state_rules() {
    let f = seeded();
    let e = &f.env;
    let (_, s) = startup::file_state(e, "");
    assert_eq!(s, FileState::Unresolved);
    // a junction on the way: the file cannot be judged, so it is never Gone
    assert_eq!(entry(&f, StartupKind::Run, "Sandbox Junction").file_state, FileState::Unavailable);
    assert_eq!(entry(&f, StartupKind::Run, "Sandbox Broken Entry").file_state, FileState::Gone);
    // a UNC path and a missing drive are Unavailable, not Gone
    for cmd in [r#""\\nohost-sandbox\share\x.exe""#, r#""Q:\nothing\x.exe""#] {
        let (_, s) = startup::file_state(e, cmd);
        assert!(matches!(s, FileState::Unavailable | FileState::Unresolved), "{cmd}: {s:?}");
        assert_ne!(s, FileState::Gone, "{cmd}");
    }
    // a bare name resolves to the System folder only
    let (_, s) = startup::file_state(e, "notepad.exe");
    assert_ne!(s, FileState::Gone);
}

#[test]
fn run_value_round_trip_and_approved_key_creation() {
    let f = seeded();
    let app = entry(&f, StartupKind::Run, "Sandbox Startup App");
    let off = startup::set(&f.env, &app.id, &app.seen, false).unwrap();
    assert_eq!(off.change.outcome, Some(ChangeOutcome::Done));
    let e = off.entry.unwrap();
    assert_eq!(e.state, OnOff::Off);
    assert!(e.by_us.is_some() && e.disabled_ms.is_some());
    // a stale binding changes nothing
    let r = startup::set(&f.env, &app.id, &app.seen, true);
    assert!(is_err(&r, startup::STARTUP_CHANGED), "{r:?}");
    let back = startup::set(&f.env, &e.id, &e.seen, true).unwrap();
    assert_eq!(back.entry.unwrap().state, OnOff::On);
    // the value is kept (never deleted): the bytes are the "on" form
    let key = &f.env.startup.keys[0].approved.clone().unwrap();
    let v = registry::read_value(key, &app.name).unwrap();
    assert_eq!(v.data, startup::approved_bytes(true, 0));
    // the journal holds both records, newest first by id
    let j = startup::journal(&f.env);
    assert_eq!(j.len(), 2);
    assert!(j.iter().all(|(c, protected)| !protected && c.outcome == Some(ChangeOutcome::Done)));
}

#[test]
fn machine_run_round_trip_uses_the_machine_approved_key() {
    let f = seeded();
    let m = entry(&f, StartupKind::Run, "Sandbox Machine App");
    assert_eq!(m.scope, Scope::Machine);
    let r = startup::set(&f.env, &m.id, &m.seen, false).unwrap();
    assert_eq!(r.entry.unwrap().state, OnOff::Off);
    let key = f.env.startup.keys[3].approved.clone().unwrap();
    assert!(registry::exists(&key));
    // the 32-bit Run key has its own approved key and does not share the value
    assert!(registry::read_value(&f.env.startup.keys[4].approved.clone().unwrap(), &m.name).is_err());
}

#[test]
fn startup_file_round_trip() {
    let f = seeded();
    let it = entry(&f, StartupKind::Folder, "Sandbox Startup.lnk");
    let off = startup::set(&f.env, &it.id, &it.seen, false).unwrap().entry.unwrap();
    assert_eq!(off.state, OnOff::Off);
    let on = startup::set(&f.env, &off.id, &off.seen, true).unwrap().entry.unwrap();
    assert_eq!(on.state, OnOff::On);
    assert!(f.env.startup.folders[0].dir.join("Sandbox Startup.lnk").exists());
}

#[test]
fn task_round_trip() {
    let f = seeded();
    let t = entry(&f, StartupKind::Task, "Sandbox Notes Logon");
    let off = startup::set(&f.env, &t.id, &t.seen, false).unwrap().entry.unwrap();
    assert_eq!(off.state, OnOff::Off);
    assert!(!sysobj::task(&f.env, &t.place).unwrap().unwrap().0.enabled);
    let on = startup::set(&f.env, &off.id, &off.seen, true).unwrap().entry.unwrap();
    assert_eq!(on.state, OnOff::On);
    // a task of the system account is switched off, and back on only because we switched it off
    let b = entry(&f, StartupKind::Task, "Boot Check");
    let boff = startup::set(&f.env, &b.id, &b.seen, false).unwrap().entry.unwrap();
    assert!(startup::set(&f.env, &boff.id, &boff.seen, true).is_ok());
}

#[test]
fn service_round_trip_keeps_delayed() {
    let f = seeded();
    let s = entry(&f, StartupKind::Service, "SandboxStartSvc display");
    let off = startup::set(&f.env, &s.id, &s.seen, false).unwrap();
    let e = off.entry.unwrap();
    assert_eq!(e.state, OnOff::Off);
    assert_eq!(off.change.before, Setting::Service { start: 2, delayed: true });
    let on = startup::set(&f.env, &e.id, &e.seen, true).unwrap().entry.unwrap();
    assert_eq!(on.state, OnOff::On);
    assert!(on.start.unwrap().delayed);
}

#[test]
fn refusals_change_nothing() {
    let f = seeded();
    let before = all(&f);
    let jb = startup::journal(&f.env).len();
    let target = |k, n: &str| entry(&f, k, n);
    for e in [
        target(StartupKind::RunOnce, "Sandbox Once"),
        target(StartupKind::Policy, "Sandbox Policy"),
        target(StartupKind::Run, "Sandbox Spaces"),
        target(StartupKind::Run, "Sandbox First Token"),
        target(StartupKind::Folder, "Sandbox Link"),
        target(StartupKind::Service, "SandboxProtSvc display"),
        target(StartupKind::Service, "SandboxAvSvc display"),
        target(StartupKind::Task, "Sandbox Logon"),
    ] {
        let r = startup::set(&f.env, &e.id, &e.seen, e.state != OnOff::On);
        assert!(r.is_err(), "{} {r:?}", e.name);
    }
    // malformed ids and bindings
    assert!(startup::set(&f.env, "nonsense", &"0".repeat(64), false).is_err());
    assert!(startup::set(&f.env, "value:x", "short", false).is_err());
    assert!(startup::set(&f.env, &format!("value:{}", "x".repeat(2000)), &"0".repeat(64), false).is_err());
    let r = startup::set(&f.env, "service:nosuchsvc", &"0".repeat(64), false);
    assert!(is_err(&r, startup::STARTUP_CHANGED), "{r:?}");
    assert_eq!(all(&f), before);
    assert_eq!(startup::journal(&f.env).len(), jb);
}

#[test]
fn service_enable_record_rules() {
    let f = seeded();
    let s = entry(&f, StartupKind::Service, "SandboxStartSvc display");
    let off = startup::set(&f.env, &s.id, &s.seen, false).unwrap().entry.unwrap();
    // a switched-off service is listed again from our record, as off
    assert_eq!(entry(&f, StartupKind::Service, "SandboxStartSvc display").state, OnOff::Off);
    // the image path changes behind us: the record no longer describes the service, so it is neither listed nor enabled
    let k = registry::create(&f.env.services.child("SandboxStartSvc"), winreg::enums::KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "ImagePath", "\"C:\\other\\x.exe\"", true).unwrap();
    assert!(!all(&f).entries.iter().any(|e| e.id == off.id), "a service that changed since our record is not listed");
    let r = startup::set(&f.env, &off.id, &off.seen, true);
    assert!(r.is_err(), "{r:?}");
    // a manual service that we never touched has no record at all and is not listed
    let k2 = registry::create(&f.env.services.child("SandboxGoneSvc"), winreg::enums::KEY_ALL_ACCESS).unwrap();
    registry::set_dword(&k2, "Start", 3).unwrap();
    assert!(!all(&f).entries.iter().any(|e| e.name == "SandboxGoneSvc display"), "a manual service with no record is not listed");
}

#[test]
fn journal_ids_never_collide() {
    let f = seeded();
    let mut ids = Vec::new();
    let mut e = entry(&f, StartupKind::Run, "Sandbox Startup App");
    for i in 0..6 {
        let r = startup::set(&f.env, &e.id, &e.seen, i % 2 == 1).unwrap();
        ids.push(r.change.id.clone());
        e = r.entry.unwrap();
    }
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), ids.len(), "{ids:?}");
    assert!(ids.iter().all(|i| startup::valid_change_id(i)));
    assert!(!startup::valid_change_id("sc-1/../x") && !startup::valid_change_id("..") && !startup::valid_change_id("sc-"));
}

#[test]
fn interrupted_change_settles() {
    let f = seeded();
    let e = entry(&f, StartupKind::Run, "Sandbox Startup App");
    // an intent that never reached the write: settled as it never happened
    let dir = startup::journal_dir(&f.env);
    std::fs::create_dir_all(&dir).unwrap();
    let rec = StartupChange {
        schema: startup::CHANGE_SCHEMA,
        id: "sc-1700000000000".into(),
        at_ms: 1_700_000_000_000,
        entry: e.id.clone(),
        kind: e.kind,
        scope: e.scope,
        name: e.name.clone(),
        command: e.command.clone(),
        binding: None,
        on: false,
        before: Setting::Approved { bytes: None },
        after: Setting::Approved { bytes: Some(startup::approved_bytes(false, 1_700_000_000_000)) },
        outcome: None,
        detail: None,
    };
    std::fs::write(dir.join("sc-1700000000000.json"), serde_json::to_string(&rec).unwrap()).unwrap();
    // shown without a write
    let shown = startup::journal(&f.env);
    assert_eq!(shown.len(), 1);
    assert!(shown[0].0.outcome.is_some());
    assert!(startup::read_changes(&dir)[0].outcome.is_none(), "display never rewrites");
    // the next switch settles it first
    startup::set(&f.env, &e.id, &e.seen, false).unwrap();
    let rows = startup::read_changes(&dir);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|c| c.outcome.is_some()));
    assert_eq!(rows.iter().find(|c| c.id == "sc-1700000000000").unwrap().outcome, Some(ChangeOutcome::Failed));
}

#[test]
fn system_entries_hidden_flag_only() {
    let f = seeded();
    let l = all(&f);
    let sys: Vec<_> = l.entries.iter().filter(|e| e.system).map(|e| e.name.as_str()).collect();
    assert!(sys.contains(&"Sandbox System Notepad") && sys.contains(&"SandboxWinSvc display") && sys.contains(&"Sandbox Logon"), "{sys:?}");
    assert!(!sys.contains(&"Sandbox Startup App"));
}

#[test]
fn scope_filter() {
    let f = seeded();
    let user = startup::list(&f.env, Some(Scope::User)).unwrap();
    let machine = startup::list(&f.env, Some(Scope::Machine)).unwrap();
    assert!(user.entries.iter().all(|e| e.scope == Scope::User) && !user.entries.is_empty());
    assert!(machine.entries.iter().all(|e| e.scope == Scope::Machine) && !machine.entries.is_empty());
    assert_eq!(user.entries.len() + machine.entries.len(), all(&f).entries.len());
}

/// The real machine, read only: every place is read and a note names a place that could not be.
#[test]
#[ignore = "reads the real machine"]
fn real_system_startup() {
    let env = uni_core::env::Env::system().unwrap();
    let t = std::time::Instant::now();
    let l = startup::list(&env, None).unwrap();
    println!("{} entries in {:?}, unread: {:?}", l.entries.len(), t.elapsed(), l.unread);
    for e in l.entries.iter().filter(|e| !e.system && e.kind != StartupKind::Service) {
        println!("{:?} {:?} {:<40} {:?} {:?}", e.kind, e.scope, e.name, e.state, e.file_state);
    }
    assert!(!l.entries.is_empty());
}

#[test]
fn debug_guard_refuses_the_real_system() {
    let env = uni_core::env::Env::system().unwrap();
    let dir = startup::journal_dir(&env);
    let existed = dir.exists();
    let r = startup::set(&env, "value:hkcu64:software\\x|y", &"0".repeat(64), false);
    assert!(r.is_err());
    assert_eq!(dir.exists(), existed, "a refused call writes nothing, not even the journal folder");
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Broken entries: the delete operation (S3)
// ---------------------------------------------------------------------------------------------------------------------------------------------

use uni_core::ops;

fn seen_delete(e: &StartupEntry) -> SeenEntry {
    SeenEntry { id: e.id.clone(), seen: e.seen_delete.clone() }
}

fn broken_four(f: &Fixture) -> Vec<StartupEntry> {
    vec![
        entry(f, StartupKind::Run, "Sandbox Broken Entry"),
        entry(f, StartupKind::Folder, "Sandbox Gone Link.lnk"),
        entry(f, StartupKind::Task, "Gone Boot"),
        entry(f, StartupKind::Service, "SandboxGoneSvc display"),
    ]
}

#[test]
fn broken_delete_and_restore() {
    let f = seeded();
    let four = broken_four(&f);
    assert!(four.iter().all(|e| e.deletable), "{:?}", four.iter().map(|e| (&e.name, e.deletable)).collect::<Vec<_>>());
    let op = ops::begin_startup(&f.env, &four.iter().map(seen_delete).collect::<Vec<_>>()).unwrap();
    // recognised as a startup operation, with a synthetic finished run and a plan that preselects nothing
    assert!(ops::is_startup_op(&op) && ops::summary(&op).startup);
    assert_eq!(op.startup.as_ref().unwrap().entries.len(), 4);
    let n = op.native.as_ref().unwrap();
    assert_eq!((n.started_ms, n.ended_ms, n.exit_code), (op.created_ms, op.created_ms, Some(0)));
    let plan = op.plan.as_ref().unwrap();
    assert_eq!(plan.candidates.len(), 4);
    for c in &plan.candidates {
        assert!(c.blocks.is_empty(), "{}: {:?}", c.id, c.blocks);
        assert!(!c.selected && c.tier == Tier::Weak && c.evidence.len() == 1, "{}", c.id);
    }
    let ids: Vec<String> = plan.candidates.iter().map(|c| c.id.clone()).collect();
    let done = ops::apply_seen(&f.env, &op.id, plan.created_ms, &ids).unwrap();
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Removed), "{:?}", done.items.iter().map(|i| (&i.candidate_id, i.status, &i.detail)).collect::<Vec<_>>());
    assert_eq!(done.status, OpStatus::Completed, "{:?}", done.status_detail);
    for e in &four {
        assert!(!all(&f).entries.iter().any(|x| x.id == e.id), "{} is gone", e.name);
    }
    // History shows the startup flag
    assert!(ops::history(&f.env).unwrap().iter().any(|h| matches!(h, HistoryEntry::Ok { op: s } if s.id == op.id && s.startup)));
    // restore brings every entry back as it was
    let seen: Vec<SeenItem> = done.items.iter().map(|i| SeenItem { id: i.candidate_id.clone(), at_ms: i.at_ms }).collect();
    let back = ops::restore_items(&f.env, &op.id, &seen).unwrap();
    assert!(back.items.iter().all(|i| i.restore == Some(RestoreStatus::Restored)), "{:?}", back.items.iter().map(|i| (&i.candidate_id, i.restore, &i.restore_detail)).collect::<Vec<_>>());
    for before in &four {
        let now = all(&f).entries.into_iter().find(|x| x.id == before.id).unwrap_or_else(|| panic!("{} is back", before.name));
        assert_eq!((&now.command, now.state, now.file_state), (&before.command, before.state, before.file_state), "{}", before.name);
    }
}

#[test]
fn broken_delete_refusals() {
    let f = seeded();
    let four = broken_four(&f);
    let begin = |v: Vec<SeenEntry>| ops::begin_startup(&f.env, &v).map(|_| ()).map_err(|e| e.0);
    let ops_before = ops::history(&f.env).unwrap().len();
    // a healthy entry, a stored-password task, a service under an account with a password, a Windows service, a link: never deletable
    for (k, n) in [
        (StartupKind::Run, "Sandbox Startup App"),
        (StartupKind::Task, "Password Logon"),
        (StartupKind::Service, "SandboxAcctSvc display"),
        (StartupKind::Service, "SandboxWinSvc display"),
        (StartupKind::Folder, "Sandbox Link"),
        (StartupKind::Run, "Sandbox Junction"),
        (StartupKind::Run, "Sandbox First Token"),
    ] {
        let e = entry(&f, k, n);
        assert!(!e.deletable, "{n}");
        assert!(begin(vec![seen_delete(&e)]).is_err(), "{n}");
        assert!(begin(vec![seen_delete(&four[0]), seen_delete(&e)]).is_err(), "{n}: one bad id refuses the whole call");
    }
    // a stale binding, the same id twice, nothing, an unknown id
    let mut stale = seen_delete(&four[0]);
    stale.seen = four[0].seen.clone();
    assert!(begin(vec![stale]).unwrap_err().contains(startup::STARTUP_CHANGED));
    assert!(begin(vec![seen_delete(&four[0]), seen_delete(&four[0])]).is_err());
    assert!(begin(vec![]).is_err());
    assert!(begin(vec![SeenEntry { id: "service:nosuchsvc".into(), seen: "0".repeat(64) }]).is_err());
    assert_eq!(ops::history(&f.env).unwrap().len(), ops_before, "a refusal creates no operation");
}

#[test]
fn broken_file_back_before_apply_is_blocked() {
    let f = seeded();
    let e = entry(&f, StartupKind::Run, "Sandbox Broken Entry");
    let op = ops::begin_startup(&f.env, &[seen_delete(&e)]).unwrap();
    let plan = op.plan.as_ref().unwrap();
    // the program is reinstalled between the dialog and the click
    let exe = e.file.clone().unwrap();
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"MZ back").unwrap();
    let done = ops::apply_seen(&f.env, &op.id, plan.created_ms, &[plan.candidates[0].id.clone()]).unwrap();
    assert_eq!(done.items[0].status, ItemStatus::Blocked, "{:?}", done.items[0].detail);
    assert!(done.items[0].detail.as_deref().unwrap().contains("AppStillInstalled"));
    assert!(all(&f).entries.iter().any(|x| x.id == e.id), "the value is still there");
}

#[test]
fn startup_operation_survives_a_dropped_field() {
    let f = seeded();
    let e = entry(&f, StartupKind::Run, "Sandbox Broken Entry");
    let mut op = ops::begin_startup(&f.env, &[seen_delete(&e)]).unwrap();
    op.startup = None;
    ops::save(&f.env, &op).unwrap();
    let op = ops::load(&f.env, &op.id).unwrap();
    assert!(ops::is_startup_op(&op) && ops::summary(&op).startup, "recognised by the app id");
    let err = ops::scan_leftovers(&f.env, &op.id).unwrap_err();
    assert!(err.0.contains(startup::STARTUP_LOST), "{err:?}");
}

/// A fresh Windows has no StartupApproved key (measured in the lab, 2026-12-10): reading says "on" with no block, and the first switch creates the key
/// (and its parents) for every place: the user and machine Run keys, the 32-bit one and both Startup folders.
#[test]
fn missing_approved_keys_read_on_and_are_created_by_the_switch() {
    let f = seeded();
    let keys: Vec<RegPath> = f.env.startup.keys.iter().filter_map(|k| k.approved.clone()).chain(f.env.startup.folders.iter().map(|p| p.approved.clone())).collect();
    for k in &keys {
        let parent = RegPath::new(k.hive, k.view, k.path.rsplit_once('\\').map_or("", |x| x.0));
        let _ = registry::delete_key(&parent); // shared parents may already be gone
        assert!(!registry::exists(k));
    }
    let places = [
        (StartupKind::Run, "Sandbox Startup App", Scope::User),
        (StartupKind::Run, "Sandbox Machine App", Scope::Machine),
        (StartupKind::Run, "Sandbox Run32", Scope::Machine),
        (StartupKind::Folder, "Sandbox Startup.lnk", Scope::User),
        (StartupKind::Folder, "Sandbox Common.lnk", Scope::Machine),
    ];
    for (kind, name, scope) in places {
        let e = entry(&f, kind, name);
        assert_eq!((e.scope, e.state), (scope, OnOff::On), "{name}");
        assert!(e.blocks.is_empty(), "{name}: {:?}", e.blocks);
        let off = startup::set(&f.env, &e.id, &e.seen, false).unwrap_or_else(|x| panic!("{name}: {x:?}")).entry.unwrap();
        assert_eq!(off.state, OnOff::Off, "{name}");
        let on = startup::set(&f.env, &off.id, &off.seen, true).unwrap().entry.unwrap();
        assert_eq!(on.state, OnOff::On, "{name}");
    }
    assert!(keys.iter().filter(|k| registry::exists(k)).count() >= 5, "every place created its key");
}
