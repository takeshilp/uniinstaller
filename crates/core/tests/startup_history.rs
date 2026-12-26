//! Journal, export and conditional switches on the sandbox registry only.
mod common;
use common::Fixture;
use std::fs;
use uni_core::diagnostics::Report;
use uni_core::model::*;
use uni_core::startup::{self, HistoryReason as Reason, HistoryState as State};
use uni_core::{registry, sandbox, sysobj};

fn seeded() -> Fixture {
    let f = Fixture::new();
    sandbox::seed_startup(&f.env).unwrap();
    f
}

fn find(f: &Fixture, name: &str) -> StartupEntry {
    startup::list(&f.env, None)
        .unwrap()
        .entries
        .into_iter()
        .find(|e| e.name == name)
        .unwrap()
}

fn switch(f: &Fixture, name: &str) -> StartupSet {
    let e = find(f, name);
    startup::set(&f.env, &e.id, &e.seen, false).unwrap()
}

const APP: &str = "Sandbox Startup App";
const SERVICE: &str = "SandboxStartSvc display";

#[test]
fn read_once_and_reverse_each_source_as_an_ordinary_switch() {
    let f = seeded();
    assert!(startup::history(&f.env).rows.is_empty());
    for name in [APP, "Sandbox Startup.lnk", "Sandbox Notes Logon", SERVICE] {
        let off = switch(&f, name);
        let view = startup::history(&f.env);
        assert!(!view.partial);
        let row = &view.rows[0];
        let s = &row.states;
        assert_eq!(s.scope, off.change.scope);
        assert_eq!(s.kind, off.change.kind);
        assert!(!row.program.is_empty());
        assert_eq!(s.reason, Reason::Ready, "{row:?}");
        assert_eq!(s.after, s.current);
        assert_eq!(
            (s.before, s.after),
            if name == SERVICE {
                (State::Delayed, State::Manual)
            } else {
                (State::On, State::Off)
            }
        );
        let token = off.undo.unwrap();
        assert_eq!(row.undo.as_ref(), Some(&token));
        let result = startup::undo(&f.env, &token).unwrap();
        assert_eq!(result.entry.unwrap().state, OnOff::On);
        assert_ne!(result.change.id, off.change.id);
        let view = startup::history(&f.env);
        assert_eq!(view.rows[1].states.reason, Reason::Older);
        assert!(view.rows[1].undo.is_none());
        assert_eq!(view.rows[0].states.current, s.before);
        assert!(startup::undo(&f.env, &token).is_err());
    }
    assert_eq!(startup::journal_all(&f.env).len(), 8);
}

#[test]
fn a_missing_program_shows_no_arguments_and_invalid_object_ids_are_rejected() {
    let f = seeded();
    let place = &f.env.startup.keys[0];
    let run = registry::create(&place.key, winreg::enums::KEY_ALL_ACCESS).unwrap();
    let cmd = format!("{} --account private-marker", find(&f, APP).command);
    registry::set_string(&run, APP, &cmd, false).unwrap();
    let before = find(&f, APP).file.unwrap();
    switch(&f, APP);
    registry::delete_value(&place.key, APP).unwrap();
    let view = startup::history(&f.env);
    assert_eq!(
        view.rows[0].program,
        before.file_name().unwrap().to_string_lossy()
    );
    assert!(view.rows[0].undo.is_none());
    for bad in [
        "service:",
        r"service:group\service",
        "task:relative",
        r"task:\..\foo",
        "path:",
    ] {
        assert!(startup::check_id(bad).is_err(), "{bad}");
    }
}

#[test]
fn replaced_command_missing_entry_and_raw_flag_change_are_never_reversed() {
    let f = seeded();
    let off = switch(&f, APP);
    let request = off.undo.unwrap();
    let place = &f.env.startup.keys[0];
    let key = place.approved.as_ref().unwrap();
    let original = registry::read_value(key, APP).unwrap();
    let mut changed = original.clone();
    changed.data[5] ^= 1;
    registry::write_value(key, &changed).unwrap();
    let view = startup::history(&f.env);
    assert_eq!(view.rows[0].states.current, State::Off);
    assert_eq!(view.rows[0].states.reason, Reason::Changed);
    assert!(startup::undo(&f.env, &request).is_err());
    assert_eq!(registry::read_value(key, APP).unwrap(), changed);
    changed.data[0] = 7;
    registry::write_value(key, &changed).unwrap();
    assert_eq!(
        startup::history(&f.env).rows[0].states.reason,
        Reason::Blocked
    );
    assert!(startup::undo(&f.env, &request).is_err());
    registry::write_value(key, &original).unwrap();
    let run = registry::create(&place.key, winreg::enums::KEY_ALL_ACCESS).unwrap();
    registry::set_string(&run, APP, &format!("{} --other", off.change.command), false).unwrap();
    assert!(startup::history(&f.env).rows[0].undo.is_none());
    assert!(startup::undo(&f.env, &request).is_err());
    registry::delete_value(&place.key, APP).unwrap();
    assert_eq!(
        startup::history(&f.env).rows[0].states.reason,
        Reason::Missing
    );
    assert!(startup::undo(&f.env, &request).is_err());
    assert_eq!(registry::read_value(key, APP).unwrap(), original);
    assert_eq!(startup::journal_all(&f.env).len(), 1);
}

#[test]
fn task_trigger_service_account_and_system_path_are_protected() {
    let f = seeded();
    let off = switch(&f, "Sandbox Notes Logon");
    let e = off.entry.unwrap();
    sysobj::sandbox_task_startup(&f.env, &e.place, &["boot"], None, 1).unwrap();
    assert!(startup::history(&f.env).rows[0].undo.is_none());
    assert!(startup::undo(&f.env, &off.undo.unwrap()).is_err());
    let off = switch(&f, SERVICE);
    let k = registry::create(
        &f.env.services.child("SandboxStartSvc"),
        winreg::enums::KEY_ALL_ACCESS,
    )
    .unwrap();
    registry::set_string(&k, "ObjectName", "ChangedServiceAccount", false).unwrap();
    assert!(startup::history(&f.env).rows[0].undo.is_none());
    assert!(startup::undo(&f.env, &off.undo.unwrap()).is_err());
    assert_eq!(registry::read_dword(&k, "Start"), Some(3));
    let system = find(&f, "Sandbox System Notepad");
    let sys = startup::set(&f.env, &system.id, &system.seen, system.state == OnOff::Off).unwrap();
    assert!(sys.undo.is_none());
    let view = startup::history(&f.env);
    assert_eq!(view.rows[0].states.reason, Reason::Blocked);
    assert!(view.rows[0].undo.is_none());
}

#[test]
fn a_redirected_journal_creates_no_lock_or_record_and_switches_nothing() {
    let f = seeded();
    let entry = find(&f, APP);
    let other = uni_core::paths::canonical(f.second_dir()).unwrap();
    let dir = startup::journal_dir(&f.env);
    fs::create_dir_all(&f.env.data_dir).unwrap();
    uni_core::paths::make_junction(&dir, &other).unwrap();
    assert!(startup::history(&f.env).partial);
    let changed = startup::set(&f.env, &entry.id, &entry.seen, false);
    assert_eq!(find(&f, APP).seen, entry.seen);
    assert!(changed.is_err());
    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
}

#[test]
fn corrupt_linked_legacy_interrupted_and_tied_records_fail_closed() {
    let f = seeded();
    let off = switch(&f, APP);
    let request = off.undo.unwrap();
    let dir = startup::journal_dir(&f.env);
    let p = dir.join(format!("{}.json", off.change.id));
    let data = fs::read(&p).unwrap();
    let check = |why| {
        let view = startup::history(&f.env);
        assert_eq!(view.rows[0].states.reason, why);
        assert!(view.rows.iter().all(|r| r.undo.is_none()));
        assert!(startup::undo(&f.env, &request).is_err());
    };
    let other = dir.join("sc-1234.json");
    fs::write(&other, b"{").unwrap();
    check(Reason::Incomplete);
    fs::write(&other, vec![b' '; 65537]).unwrap();
    check(Reason::Incomplete);
    fs::remove_file(other).unwrap();
    let hard = f.root.join("linked.json");
    fs::hard_link(&p, &hard).unwrap();
    assert!(startup::history(&f.env).partial);
    assert!(startup::history(&f.env).rows.is_empty());
    assert!(startup::undo(&f.env, &request).is_err());
    fs::remove_file(hard).unwrap();
    let mut rec = off.change.clone();
    rec.binding = None;
    fs::write(&p, serde_json::to_vec(&rec).unwrap()).unwrap();
    check(Reason::Legacy);
    rec = off.change;
    rec.outcome = None;
    let pending = serde_json::to_vec(&rec).unwrap();
    fs::write(&p, &pending).unwrap();
    check(Reason::Unfinished);
    assert_eq!(fs::read(&p).unwrap(), pending);
    rec.outcome = Some(ChangeOutcome::Failed);
    fs::write(&p, serde_json::to_vec(&rec).unwrap()).unwrap();
    check(Reason::Failed);
    fs::write(&p, &data).unwrap();
    let other = f.root.join("pstore").join("startup");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join(p.file_name().unwrap()), &data).unwrap();
    check(Reason::Older);
    assert_eq!(fs::read(&p).unwrap(), data);
    assert_eq!(find(&f, APP).state, OnOff::Off);
}

#[test]
fn identical_task_state_after_two_newer_switches_does_not_authorise_old_undo() {
    let f = seeded();
    let off = switch(&f, "Sandbox Notes Logon").undo.unwrap();
    let on = startup::undo(&f.env, &off).unwrap().undo.unwrap();
    startup::undo(&f.env, &on).unwrap();
    assert!(startup::undo(&f.env, &off).is_err());
    assert_eq!(find(&f, "Sandbox Notes Logon").state, OnOff::Off);
    let mut wrong = startup::history(&f.env).rows[0].undo.take().unwrap();
    wrong.seen = "0".repeat(64);
    assert!(startup::undo(&f.env, &wrong).is_err());
    assert_eq!(startup::journal_all(&f.env).len(), 3);
}

#[test]
fn private_export_is_an_immutable_aggregate_without_local_identity_or_times() {
    let f = seeded();
    let off = switch(&f, APP);
    let mut h = startup::history(&f.env);
    let report = Report::startup(&h).unwrap();
    h.rows[0].program = "private-user-name".into();
    h.rows[0].name = "private-registry-value".into();
    h.rows[0].at_ms = 42;
    assert_eq!(report.text(), Report::startup(&h).unwrap().text());
    let doc: serde_json::Value = serde_json::from_str(report.text()).unwrap();
    assert_eq!(
        doc,
        serde_json::json!({
            "schema": 1, "partial": false, "total": 1,
            "startup": [{"count": 1, "states": {
                "kind": "run", "scope": "user", "outcome": "done", "before": "on", "after": "off", "current": "off", "reason": "ready"
            }}]
        })
    );
    startup::undo(&f.env, &off.undo.unwrap()).unwrap();
    let name = report.save(&f.root).unwrap();
    assert_eq!(name, f.root.join("uniinstaller-startup.json"));
    assert_eq!(fs::read(&name).unwrap(), report.text().as_bytes());
    assert_ne!(report.save(&f.root).unwrap(), name);
    assert_ne!(
        Report::startup(&startup::history(&f.env)).unwrap().text(),
        report.text()
    );
}
