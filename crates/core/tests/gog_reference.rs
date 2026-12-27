//! Synthetic desktop controls for docs/launcher-gog-cases.md. No client or game is executable.
mod common;

use common::Fixture;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uni_core::model::{EntryState, NativeRun, Operation, Target};
use uni_core::native::RunOptions;
use uni_core::{ops, registry, sandbox};
use winreg::enums::KEY_ALL_ACCESS;

const GAME: &str = "Amber Orchard";
const ENTRY: &str = "SampleOrchard_is1";

fn library(f: &Fixture) -> PathBuf {
    sandbox::pf(&f.env).join("Example Library")
}

fn prepare(f: &Fixture, command: &str) -> Operation {
    let cmd = f.env.folders.windows_dir.join(r"System32\cmd.exe");
    for (name, entry) in [
        (GAME, ENTRY),
        ("Silver Meadow", "SampleMeadow"),
        ("Example Client", "SampleClient"),
    ] {
        let dir = library(f).join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("control.dat"), name).unwrap();
        let k = registry::create(&f.env.uninstall_roots[0].child(entry), KEY_ALL_ACCESS).unwrap();
        let args = if name == GAME { command } else { "exit 1" };
        registry::set_string(&k, "DisplayName", name, false).unwrap();
        registry::set_string(&k, "InstallLocation", dir.to_str().unwrap(), false).unwrap();
        registry::set_string(
            &k,
            "UninstallString",
            &format!(r#""{}" /d /c {args}"#, cmd.display()),
            false,
        )
        .unwrap();
    }
    let op = ops::begin(&f.env, &format!("HKCU64:{ENTRY}"), false).unwrap();
    assert!(op.launch.launcher.is_none());
    assert_eq!(op.launch.exe, cmd);
    op
}

fn run(f: &Fixture, op: &Operation, with_child: bool) -> NativeRun {
    let key = f.env.uninstall_roots[0].child(ENTRY);
    let polls = Arc::new(Mutex::new(Vec::new()));
    let observations = polls.clone();
    let opts = RunOptions {
        show_window: false,
        poll: Duration::from_millis(40),
        timeout: Duration::from_secs(30),
        on_poll: Some(Box::new(move |live| {
            assert!(registry::exists(&key));
            observations
                .lock()
                .unwrap()
                .push(live.iter().map(|p| p.pid).collect::<Vec<_>>());
        })),
        ..Default::default()
    };
    let run = ops::run_native(&f.env, &op.id, &opts)
        .unwrap()
        .native
        .unwrap();
    assert_eq!(run.launch_error, None);
    assert!(!run.timed_out && !run.stopped_by_user);
    assert_eq!(run.launcher_gone_ms, None);
    let live = polls.lock().unwrap();
    assert!(live.last().unwrap().is_empty());
    if with_child {
        let parent = run.processes[0].pid;
        let child = run
            .processes
            .iter()
            .find(|p| p.image.eq_ignore_ascii_case("ping.exe"))
            .expect("observed child");
        assert!(
            live.iter()
                .any(|ids| ids.contains(&child.pid) && !ids.contains(&parent))
        );
        assert_eq!(child.exit_code, Some(0));
    }
    run
}

fn still_listed(f: &Fixture, op: &Operation) {
    let err = ops::scan_leftovers(&f.env, &op.id).unwrap_err();
    assert_eq!(err.0, "the program is still installed");
    assert_eq!(
        fs::read_to_string(library(f).join(GAME).join("control.dat")).unwrap(),
        GAME
    );
}

fn finish(f: &Fixture, op: &Operation) {
    // Registration loss follows the observed last exit. Keep one harmless leftover to make review nonempty.
    registry::delete_key(&f.env.uninstall_roots[0].child(ENTRY)).unwrap();
    let reviewed = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert_eq!(reviewed.entry_after, Some(EntryState::Gone));
    let game = library(f).join(GAME);
    let rows = &reviewed.plan.unwrap().candidates;
    assert!(
        rows.iter()
            .any(|row| matches!(&row.target, Target::Path { path, .. } if path.starts_with(&game)))
    );
    for (name, entry) in [
        ("Silver Meadow", "SampleMeadow"),
        ("Example Client", "SampleClient"),
    ] {
        let dir = library(f).join(name);
        let key = f.env.uninstall_roots[0].child(entry);
        assert!(registry::exists(&key));
        assert_eq!(fs::read_to_string(dir.join("control.dat")).unwrap(), name);
        for row in rows {
            match &row.target {
                Target::Path { path, .. } => assert!(
                    !path.starts_with(&dir) && !dir.starts_with(path),
                    "{path:?}"
                ),
                Target::RegKey { key: other } => assert_ne!(other, &key),
                _ => {}
            }
        }
    }
}

#[test]
fn desktop_exit_and_later_loss_of_registration() {
    let f = Fixture::new();
    let op = prepare(&f, "exit 0");
    assert_eq!(run(&f, &op, false).exit_code, Some(0));
    still_listed(&f, &op);
    finish(&f, &op);
}

#[test]
fn fast_parent_cannot_finish_the_review_while_its_child_is_live() {
    let f = Fixture::new();
    let ping = f.env.folders.windows_dir.join(r"System32\ping.exe");
    let op = prepare(
        &f,
        &format!(r#"start "" /b "{}" -n 3 127.0.0.1"#, ping.display()),
    );
    assert_eq!(run(&f, &op, true).exit_code, Some(0));
    still_listed(&f, &op);
    finish(&f, &op);
}

#[test]
fn explicit_cancellation_preserves_the_entry() {
    let f = Fixture::new();
    let op = prepare(&f, "exit 1602");
    assert_eq!(run(&f, &op, false).exit_code, Some(1602));
    still_listed(&f, &op);
}

#[test]
fn an_unobserved_handoff_or_unavailable_library_does_not_confirm_removal() {
    for timed_out in [false, true] {
        let f = Fixture::new();
        let op = prepare(&f, "exit 0");
        let run = NativeRun {
            exit_code: Some(0),
            timed_out,
            ..Default::default()
        };
        ops::record_native(&f.env, &op.id, run).unwrap();
        // Model the unreadable location by withholding any later evidence. No drive operations.
        still_listed(&f, &op);
    }
}
