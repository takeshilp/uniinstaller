#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Package managers (roadmap 3i, docs/package-managers.md): the sandbox stand-ins for Scoop, Chocolatey and winget, the rows they make, the commands
//! that run and the state judged from the manager's own folders. Nothing here starts a real manager.
mod common;
use common::Fixture;
use std::fs;
use std::path::PathBuf;
use uni_core::env::Env;
use uni_core::manager::{self, MANAGER_CHANGED, MANAGER_GLOBAL, MANAGER_NOT_SHOWN, MANAGER_NO_CURRENT};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::paths::make_junction;
use uni_core::{inventory, ops, sandbox};

const MAPPED: &str = "HKCU64:SandboxChoco";

/// The busy check of an upgrade and of a winget read is process-wide (`ops::is_busy`): the tests of this file run one at a time.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Seeded {
    f: Fixture,
    _g: std::sync::MutexGuard<'static, ()>,
}

impl std::ops::Deref for Seeded {
    type Target = Fixture;
    fn deref(&self) -> &Fixture {
        &self.f
    }
}

fn seeded() -> Seeded {
    let g = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let f = Fixture::new();
    sandbox::seed_managers(&f.env).unwrap();
    manager::choco::forget_cache();
    Seeded { f, _g: g }
}

fn opts(via: bool) -> RunOptions {
    RunOptions { show_window: false, poll: std::time::Duration::from_millis(50), via_manager: via, ..Default::default() }
}

fn m(f: &Fixture) -> PathBuf {
    sandbox::managers_dir(&f.env)
}

fn row(env: &Env, id: &str) -> Option<InstalledApp> {
    inventory::list_apps(env, true).unwrap().into_iter().find(|a| a.id == id)
}

#[test]
fn the_stand_ins_make_the_rows() {
    let f = seeded();
    let git = row(&f.env, "scoop:sandbox-git").expect("scoop row");
    let mi = git.manager.as_ref().unwrap();
    assert_eq!((mi.kind, mi.route, mi.version.as_deref(), mi.bucket.as_deref()), (ManagerKind::Scoop, true, Some("2.40.0"), Some("main")));
    assert_eq!(row(&f.env, "scoop:sandbox-nocurrent").unwrap().manager.unwrap().no_route.as_deref(), Some(MANAGER_NO_CURRENT));
    assert_eq!(row(&f.env, "scoop-global:sandbox-global").unwrap().manager.unwrap().no_route.as_deref(), Some(MANAGER_GLOBAL));
    assert!(row(&f.env, "scoop:scoop").is_none(), "scoop itself is not a row");
    let port = row(&f.env, "choco:sandbox-portable").expect("portable package row");
    assert!(port.manager.as_ref().unwrap().route && port.hidden.is_none());
    // a package whose Uninstall key exists in the list is that program, with the manager as a second route; its meta package folds into it
    assert!(row(&f.env, "choco:sandbox-choco").is_none());
    let mapped = row(&f.env, MAPPED).expect("registry row");
    let mi = mapped.manager.unwrap();
    assert_eq!((mi.kind, mi.route, mi.meta.as_deref()), (ManagerKind::Chocolatey, true, Some("sandbox-meta")));
    assert!(row(&f.env, "choco:sandbox-meta").is_none(), "folded");
}

#[test]
fn every_root_is_protected() {
    let f = seeded();
    let p = &f.env.folders.protected_roots;
    for d in ["scoop", "scoop-global", "choco"] {
        assert!(p.iter().any(|x| uni_core::paths::norm(x) == uni_core::paths::norm(&m(&f).join(d))), "{d}");
    }
    assert!(p.iter().any(|x| uni_core::paths::norm(x) == uni_core::paths::norm(&m(&f).join(r"scoop\apps"))));
}

#[test]
fn describe_gives_the_manager_command_as_the_launch() {
    let f = seeded();
    let d = ops::describe(&f.env, "scoop:sandbox-git").unwrap();
    let l = d.launch.unwrap();
    let run = l.manager.as_ref().unwrap();
    assert!(run.only);
    assert_eq!(run.display, "scoop uninstall sandbox-git");
    assert!(l.args.contains("uninstall sandbox-git"), "{}", l.args);
    assert!(l.exe.ends_with("powershell.exe"));
    let e = ops::describe(&f.env, "scoop:sandbox-nocurrent").unwrap();
    assert!(e.launch.is_none() && e.launch_error.as_deref() == Some(MANAGER_NO_CURRENT), "{:?}", e.launch_error);
    assert_eq!(ops::describe(&f.env, "scoop-global:sandbox-global").unwrap().launch_error.as_deref(), Some(MANAGER_GLOBAL));
    // the mapped program keeps its own uninstaller and gets the manager as the alternative
    let d = ops::describe(&f.env, MAPPED).unwrap();
    let l = d.launch.unwrap();
    assert!(l.manager.as_ref().is_some_and(|r| !r.only && r.display == "choco uninstall sandbox-meta sandbox-choco" && r.id == "sandbox-choco"), "{:?}", l.manager);
}

#[test]
fn a_scoop_uninstall_runs_and_the_state_comes_from_the_folders() {
    let f = seeded();
    let op = ops::begin(&f.env, "scoop:sandbox-git", false).unwrap();
    assert_eq!(op.schema, MANAGER_SCHEMA);
    manager::shown(&op, "scoop uninstall sandbox-git").unwrap();
    assert_eq!(manager::shown(&op, "scoop uninstall other").unwrap_err().0, MANAGER_NOT_SHOWN);
    let op = ops::run_native(&f.env, &op.id, &opts(false)).unwrap();
    let n = op.native.as_ref().unwrap();
    assert_eq!(n.exit_code, Some(0), "{:?}", n.tool);
    assert!(n.quiet && n.tool.as_ref().is_some_and(|t| t.kind == Some(ManagerKind::Scoop)));
    assert_eq!(op.entry_after, Some(EntryState::Gone));
    assert!(!m(&f).join(r"scoop\apps\sandbox-git").exists());
    // the child got its variables from us, not from the process
    let ran = fs::read_to_string(m(&f).join(r"scoop\ran.txt")).unwrap();
    assert!(ran.contains("uninstall sandbox-git"), "{ran}");
    assert!(ran.contains(&format!("SCOOP={}", m(&f).join("scoop").display())), "{ran}");
    assert!(ran.contains("SCOOP_GLOBAL="), "{ran}");
}

#[test]
fn exit_zero_with_the_folder_still_there_is_present() {
    let f = seeded();
    let op = ops::begin(&f.env, "scoop:sandbox-git", false).unwrap();
    // a stand-in that does nothing: the tool says 0 and removes nothing
    let ps = m(&f).join(r"scoop\apps\scoop\0.5.0\bin\scoop.ps1");
    fs::write(&ps, "exit 0\r\n").unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts(false)).unwrap();
    assert_eq!(op.native.as_ref().unwrap().exit_code, Some(0));
    assert_eq!(op.entry_after, Some(EntryState::Present));
    assert_eq!(op.status, OpStatus::Failed, "{:?}", op.status_detail);
}

#[test]
fn a_chocolatey_package_runs_through_the_manager_only_when_asked() {
    let f = seeded();
    let op = ops::begin(&f.env, MAPPED, false).unwrap();
    assert_eq!(op.schema, SCHEMA, "a registry program keeps the old schema");
    manager::shown(&op, "choco uninstall sandbox-meta sandbox-choco").unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts(true)).unwrap();
    let n = op.native.as_ref().unwrap();
    assert_eq!(n.exit_code, Some(0), "{:?}", n.tool);
    let ran = fs::read_to_string(m(&f).join(r"choco\ran.txt")).unwrap();
    assert!(ran.contains("uninstall sandbox-meta sandbox-choco --yes"), "{ran}");
    assert!(ran.contains(&format!("ChocolateyInstall={}", m(&f).join("choco").display())), "{ran}");
    assert!(!ran.contains("SCOOP=") || ran.contains("SCOOP=\r\n"), "no Scoop variable leaks in: {ran}");
    assert!(!m(&f).join(r"choco\lib\sandbox-choco").exists());
    assert!(!m(&f).join(r"choco\.chocolatey\sandbox-choco.1.0.0").exists());
}

#[test]
fn a_chocolatey_only_row_runs_and_leaves() {
    let f = seeded();
    let op = ops::begin(&f.env, "choco:sandbox-portable", false).unwrap();
    assert_eq!(op.schema, MANAGER_SCHEMA);
    let op = ops::run_native(&f.env, &op.id, &opts(false)).unwrap();
    assert_eq!(op.entry_after, Some(EntryState::Gone));
    assert!(row(&f.env, "choco:sandbox-portable").is_none());
}

#[test]
fn via_manager_without_a_manager_launch_is_refused() {
    let f = seeded();
    let op = ops::begin(&f.env, "HKCU64:SandboxNotes", false).unwrap();
    let e = ops::run_native(&f.env, &op.id, &opts(true)).unwrap_err();
    assert_eq!(e.0, MANAGER_CHANGED, "never a silent fall back to the program's own uninstaller");
    assert!(ops::load(&f.env, &op.id).unwrap().native.is_none());
}

#[test]
fn a_running_program_of_the_folder_stops_the_run() {
    let f = seeded();
    let exe = m(&f).join(r"scoop\apps\sandbox-git\2.40.0\sandbox-git.exe");
    fs::copy(r"C:\Windows\System32\ping.exe", &exe).unwrap();
    let mut child = std::process::Command::new(&exe).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let op = ops::begin(&f.env, "scoop:sandbox-git", false).unwrap();
    let e = ops::run_native(&f.env, &op.id, &opts(false)).unwrap_err();
    let _ = child.kill();
    let _ = child.wait();
    assert!(e.0.starts_with(ops::QUIET_RUNNING), "{e}");
    assert!(m(&f).join(r"scoop\apps\sandbox-git").exists(), "nothing started");
    assert!(ops::load(&f.env, &op.id).unwrap().native.is_none());
}

#[test]
fn a_current_junction_that_leaves_the_app_folder_has_no_route() {
    let f = seeded();
    let outside = f.second_dir().join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("manifest.json"), r#"{"version":"9"}"#).unwrap();
    let cur = m(&f).join(r"scoop\apps\sandbox-git\current");
    fs::remove_dir(&cur).unwrap();
    make_junction(&cur, &outside).unwrap();
    let mi = row(&f.env, "scoop:sandbox-git").unwrap().manager.unwrap();
    assert_eq!((mi.route, mi.no_route.as_deref()), (false, Some(MANAGER_NO_CURRENT)));
    assert!(outside.join("manifest.json").exists());
}

#[test]
fn hostile_manifests_do_not_break_the_list() {
    let f = seeded();
    let v = m(&f).join(r"scoop\apps\sandbox-git\2.40.0");
    fs::write(v.join("manifest.json"), vec![b'{'; 2 * 1024 * 1024]).unwrap();
    fs::write(v.join("install.json"), "[1,2").unwrap();
    let mi = row(&f.env, "scoop:sandbox-git").unwrap().manager.unwrap();
    assert_eq!((mi.route, mi.description, mi.bucket), (true, None, None));
    assert_eq!(mi.version.as_deref(), Some("2.40.0"), "the version folder's name when the manifest says nothing");
    fs::write(v.join("manifest.json"), r#"{"version": {"a": 1}, "description": "x\u202ey"}"#).unwrap();
    let mi = row(&f.env, "scoop:sandbox-git").unwrap().manager.unwrap();
    assert_eq!(mi.version.as_deref(), Some("2.40.0"));
    assert_eq!(mi.description.as_deref(), Some("xy"), "bidi controls are dropped");
}

#[test]
fn the_real_system_is_never_seeded() {
    let e = Env::system().unwrap();
    assert!(sandbox::seed_managers(&e).is_err());
}

// ---- places (scan, apply, restore) ----

fn plan_of(f: &Fixture, op_id: &str) -> Plan {
    ops::scan_leftovers(&f.env, op_id).unwrap().plan.unwrap()
}

fn cand<'a>(p: &'a Plan, tail: &str) -> Option<&'a Candidate> {
    p.candidates.iter().find(|c| matches!(&c.target, Target::Path { path, .. } if uni_core::paths::norm(path).ends_with(&tail.to_lowercase())))
}

#[test]
fn scoop_places_are_offered_after_the_program_is_gone_and_never_preselected() {
    let f = seeded();
    let op = ops::begin(&f.env, "scoop:sandbox-git", false).unwrap();
    // before the removal the places wait for it
    let p = ops::preview(&f.env, "scoop:sandbox-git").unwrap();
    let persist = cand(&p, r"persist\sandbox-git").expect("persist");
    assert!(persist.blocks.iter().any(|b| b.code == BlockCode::AppStillInstalled), "{:?}", persist.blocks);
    ops::run_native(&f.env, &op.id, &opts(false)).unwrap();
    // a folder of another program named like the app stays unoffered and unselected (W15)
    let appdata = f.env.folders.app_data[0].join("sandbox-git");
    fs::create_dir_all(&appdata).unwrap();
    fs::write(appdata.join("x.dat"), b"x").unwrap();
    let p = plan_of(&f, &op.id);
    let persist = cand(&p, r"persist\sandbox-git").unwrap();
    assert!(persist.blocks.is_empty(), "{:?}", persist.blocks);
    assert!(persist.selected && persist.group == Group::Data);
    let cache = cand(&p, "sandbox-git#2.40.0#abc.zip").expect("cache file");
    assert!(cache.blocks.is_empty() && cache.selected);
    assert!(p.candidates.iter().all(|c| c.selected == c.blocks.is_empty()));
    if let Some(c) = cand(&p, r"appdata\sandbox-git") {
        assert!(c.tier != Tier::Safe, "a name alone is never Safe: {:?}", c.evidence);
    }
    // apply and restore the persist folder
    let done = ops::apply(&f.env, &op.id, std::slice::from_ref(&persist.id)).unwrap();
    assert!(!m(&f).join(r"scoop\persist\sandbox-git").exists());
    let item = done.items.iter().find(|i| i.candidate_id == persist.id).unwrap();
    assert_eq!(item.status, ItemStatus::Removed, "{:?}", item.detail);
    let seen = vec![SeenItem { id: item.candidate_id.clone(), at_ms: item.at_ms }];
    ops::restore_items(&f.env, &op.id, &seen).unwrap();
    assert!(m(&f).join(r"scoop\persist\sandbox-git\config.txt").exists());
}

#[test]
fn a_place_of_another_name_is_blocked() {
    let f = seeded();
    let op = ops::begin(&f.env, "scoop:sandbox-git", false).unwrap();
    ops::run_native(&f.env, &op.id, &opts(false)).unwrap();
    let other = m(&f).join(r"scoop\persist\other-app");
    fs::create_dir_all(&other).unwrap();
    // a candidate for a path outside the program's places cannot be made by hand into one: the zone rule still holds
    let env = &f.env;
    let app = &ops::load(env, &op.id).unwrap().app;
    assert!(!manager::places::is_place(env, app, &other));
    assert!(manager::places::is_place(env, app, &m(&f).join(r"scoop\persist\sandbox-git")));
}

#[test]
fn the_chocolatey_record_is_one_choice() {
    let f = seeded();
    let op = ops::begin(&f.env, MAPPED, false).unwrap();
    // the program's own uninstaller ran and removed its entry, Chocolatey's record stays
    ops::run_native(&f.env, &op.id, &opts(false)).unwrap();
    let key = f.env.uninstall_roots[0].child("SandboxChoco");
    uni_core::registry::delete_key(&key).unwrap();
    let p = plan_of(&f, &op.id);
    let rec: Vec<&Candidate> = p.candidates.iter().filter(|c| c.together.is_some()).collect();
    assert_eq!(rec.len(), 3, "lib of the package and of its meta, one snapshot: {:?}", p.candidates.iter().map(|c| &c.target).collect::<Vec<_>>());
    assert!(rec.iter().all(|c| c.blocks.is_empty() && c.selected && c.score <= 75), "{:?}", rec.iter().map(|c| &c.blocks).collect::<Vec<_>>());
    let one = vec![rec[0].id.clone()];
    assert_eq!(ops::apply(&f.env, &op.id, &one).unwrap_err().0, manager::MANAGER_RECORD_SPLIT);
    assert!(m(&f).join(r"choco\lib\sandbox-choco").exists(), "nothing was touched");
    let all: Vec<String> = rec.iter().map(|c| c.id.clone()).collect();
    let done = ops::apply(&f.env, &op.id, &all).unwrap();
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Removed), "{:?}", done.items.iter().map(|i| &i.detail).collect::<Vec<_>>());
    assert!(!m(&f).join(r"choco\lib\sandbox-choco").exists() && !m(&f).join(r"choco\.chocolatey\sandbox-choco.1.0.0").exists());
    // restoring one item brings the whole record back
    let i0 = &done.items[0];
    ops::restore_items(&f.env, &op.id, &[SeenItem { id: i0.candidate_id.clone(), at_ms: i0.at_ms }]).unwrap();
    assert!(m(&f).join(r"choco\lib\sandbox-choco").exists() && m(&f).join(r"choco\lib\sandbox-meta").exists() && m(&f).join(r"choco\.chocolatey\sandbox-choco.1.0.0").exists());
}

#[test]
fn the_chocolatey_record_waits_while_the_program_is_installed() {
    let f = seeded();
    let p = ops::preview(&f.env, MAPPED).unwrap();
    let rec: Vec<&Candidate> = p.candidates.iter().filter(|c| c.together.is_some()).collect();
    assert_eq!(rec.len(), 3);
    assert!(rec.iter().all(|c| c.blocks.iter().any(|b| b.code == BlockCode::AppStillInstalled)));
}

#[test]
fn a_path_pick_inside_a_manager_folder_goes_to_the_card_or_is_refused() {
    use uni_core::force;
    let f = seeded();
    // a Scoop app's folder is the listed program
    match force::check(&f.env, &m(&f).join(r"scoop\apps\sandbox-git")).unwrap() {
        ForceCheck::Listed { app, .. } => assert_eq!(app.id, "scoop:sandbox-git"),
        other => panic!("{other:?}"),
    }
    // Chocolatey's package folder and a persist folder are never forced
    for p in [r"choco\lib\sandbox-portable", r"scoop\persist\sandbox-git"] {
        match force::check(&f.env, &m(&f).join(p)).unwrap() {
            ForceCheck::Refused { code, .. } => assert_eq!(code, ForceRefusal::NotAllowed, "{p}"),
            other => panic!("{p}: {other:?}"),
        }
    }
}

// ---- batch ----

fn run_batch(f: &Fixture, b: &mut Batch) {
    use std::sync::atomic::AtomicBool;
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    uni_core::batch::run(&f.env, b, &stop, &after, |it| ops::begin(&f.env, &it.app_id, false), |it, op| ops::run_native(&f.env, &op.id, &opts(it.via_manager)), |_, _| {}).unwrap();
}

#[test]
fn a_batch_runs_manager_commands_and_the_box_decides_for_mapped_programs() {
    let ids: Vec<String> = ["scoop:sandbox-git", MAPPED, "scoop-global:sandbox-global"].map(String::from).to_vec();
    let f = seeded();
    let off = uni_core::batch::prepare(&f.env, &ids, false);
    assert_eq!(off.iter().map(|e| e.via_manager).collect::<Vec<_>>(), [true, false, false], "a manager-only row always, a mapped row only with the box");
    assert_eq!(off[2].excluded.as_deref(), Some(MANAGER_GLOBAL));
    let on = uni_core::batch::prepare(&f.env, &ids, true);
    use uni_core::batch::preview::{Interaction, Method, Quiet, Restart};
    assert_eq!(off[0].preview.method, Method::Scoop);
    assert_eq!(off[1].preview.interaction, Interaction::Installer);
    assert_eq!(on[1].preview.method, Method::Chocolatey);
    assert_eq!(on[1].preview.quiet, Quiet::Manager);
    assert_eq!(on[1].preview.restart, Restart::Possible);
    assert_eq!(on.iter().map(|e| e.via_manager).collect::<Vec<_>>(), [true, true, false]);
    let mut b = uni_core::batch::create(&f.env, &on, false, true).unwrap();
    assert!(b.managers && b.items.len() == 2 && b.items.iter().all(|i| i.via_manager));
    run_batch(&f, &mut b);
    assert!(b.items.iter().all(|i| i.skipped.is_none() && i.op_id.is_some()), "{:?}", b.items.iter().map(|i| &i.skipped).collect::<Vec<_>>());
    assert!(!m(&f).join(r"scoop\apps\sandbox-git").exists() && !m(&f).join(r"choco\lib\sandbox-choco").exists());
    assert!(b.stopped.is_none() && b.ended_ms.is_some());
}

#[test]
fn a_running_program_skips_a_manager_item_and_the_queue_goes_on() {
    let f = seeded();
    let exe = m(&f).join(r"scoop\apps\sandbox-git\2.40.0\sandbox-git.exe");
    fs::copy(r"C:\Windows\System32\ping.exe", &exe).unwrap();
    let mut child = std::process::Command::new(&exe).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let ids: Vec<String> = ["scoop:sandbox-git", "choco:sandbox-portable"].map(String::from).to_vec();
    let entries = uni_core::batch::prepare(&f.env, &ids, false);
    let mut b = uni_core::batch::create(&f.env, &entries, false, false).unwrap();
    run_batch(&f, &mut b);
    let _ = child.kill();
    let _ = child.wait();
    assert!(b.items[0].skipped.as_deref().is_some_and(|s| s.starts_with(ops::QUIET_RUNNING)), "{:?}", b.items[0].skipped);
    assert!(b.stopped.is_none() && b.items[1].status.is_some());
    assert!(!m(&f).join(r"choco\lib\sandbox-portable").exists());
}

#[test]
fn a_missing_manager_never_falls_back_to_the_programs_command() {
    let f = seeded();
    let ids = vec![MAPPED.to_string()];
    let entries = uni_core::batch::prepare(&f.env, &ids, true);
    assert!(entries[0].via_manager);
    let mut b = uni_core::batch::create(&f.env, &entries, false, true).unwrap();
    fs::remove_file(m(&f).join(r"choco\choco.cmd")).unwrap();
    let flag = std::sync::atomic::AtomicBool::new(false);
    uni_core::batch::run(&f.env, &mut b, &flag, &flag, |_| panic!("no begin"), |_, _| panic!("no native call"), |_, _| {}).unwrap();
    assert_eq!(b.items[0].skipped.as_deref(), Some(uni_core::batch::CHANGED));
}

#[test]
fn a_changed_manager_command_skips_the_item() {
    let f = seeded();
    let ids = vec!["scoop:sandbox-git".to_string()];
    let entries = uni_core::batch::prepare(&f.env, &ids, false);
    let mut b = uni_core::batch::create(&f.env, &entries, false, false).unwrap();
    // the app folder is gone between the confirmation and the run
    fs::remove_dir_all(m(&f).join(r"scoop\apps\sandbox-git")).unwrap();
    run_batch(&f, &mut b);
    assert_eq!(b.items[0].skipped.as_deref(), Some(uni_core::batch::GONE));
}

// ---- winget (read and upgrade, against the stand-in) ----

const NOTES: &str = "HKCU64:SandboxNotes";

fn winget_dir(f: &Fixture) -> PathBuf {
    m(f).join("winget")
}

#[test]
fn winget_data_maps_onto_the_list_and_offers_the_upgrade() {
    let f = seeded();
    let info = manager::winget::read(&f.env).unwrap();
    let e = info.by_app.get(NOTES).expect("Sandbox Notes is mapped");
    assert_eq!((e.id.as_str(), e.installed.as_deref(), e.upgrade.as_deref(), e.by_winget), ("Sandbox.Notes", Some("1.2.3"), Some("1.3.0"), true));
    let ran = fs::read_to_string(winget_dir(&f).join("ran.txt"));
    assert!(ran.is_err(), "a read never upgrades or removes anything");
}

#[test]
fn an_upgrade_is_pinned_re_read_and_recorded() {
    let f = seeded();
    let up = manager::winget::upgrade(&f.env, NOTES, "Sandbox.Notes", "1.2.3", "1.3.0", &opts(false)).unwrap();
    assert_eq!((up.status, up.after_version.as_deref()), (UpgradeStatus::Done, Some("1.3.0")), "{:?}", up.run.tool);
    let ran = fs::read_to_string(winget_dir(&f).join("ran.txt")).unwrap();
    assert!(ran.contains("upgrade --id Sandbox.Notes -e -s winget --version 1.3.0 --disable-interactivity"), "{ran}");
    // the record is on disk and History lists it
    assert_eq!(manager::winget::load_upgrade(&f.env, &up.id).unwrap().status, UpgradeStatus::Done);
    assert!(ops::history(&f.env).unwrap().iter().any(|h| matches!(h, HistoryEntry::Upgrade { up: u } if u.id == up.id && u.status == UpgradeStatus::Done)));
    // the same request again: what was shown is no longer true
    let e = manager::winget::upgrade(&f.env, NOTES, "Sandbox.Notes", "1.2.3", "1.3.0", &opts(false)).unwrap_err();
    assert_eq!(e.0, manager::UPGRADE_CHANGED);
}

#[test]
fn an_upgrade_that_changes_nothing_or_fails_says_so() {
    let f = seeded();
    fs::write(winget_dir(&f).join("nochange.flag"), "").unwrap();
    let up = manager::winget::upgrade(&f.env, NOTES, "Sandbox.Notes", "1.2.3", "1.3.0", &opts(false)).unwrap();
    assert_eq!(up.status, UpgradeStatus::NotChanged);
    fs::remove_file(winget_dir(&f).join("nochange.flag")).unwrap();
    fs::write(winget_dir(&f).join("fail.flag"), "").unwrap();
    let up = manager::winget::upgrade(&f.env, NOTES, "Sandbox.Notes", "1.2.3", "1.3.0", &opts(false)).unwrap();
    assert_eq!((up.status, up.run.exit_code), (UpgradeStatus::Failed, Some(1)));
}

#[test]
fn an_upgrade_is_refused_for_text_that_is_not_what_was_shown() {
    let f = seeded();
    for (id, from, to) in [("Sandbox.Other", "1.2.3", "1.3.0"), ("Sandbox.Notes", "1.0", "1.3.0"), ("Sandbox.Notes", "1.2.3", "9.9"), ("-s evil", "1.2.3", "1.3.0"), ("Sandbox.Notes", "1.2.3", "1.3.0 --uninstall")] {
        let e = manager::winget::upgrade(&f.env, NOTES, id, from, to, &opts(false)).unwrap_err();
        assert_eq!(e.0, manager::UPGRADE_CHANGED, "{id} {from} {to}");
    }
    assert!(!winget_dir(&f).join("ran.txt").exists() || !fs::read_to_string(winget_dir(&f).join("ran.txt")).unwrap().contains("upgrade"), "nothing was started");
    assert_eq!(fs::read_to_string(winget_dir(&f).join("version.txt")).unwrap().trim(), "1.2.3");
}

#[test]
fn the_real_system_never_upgrades_in_a_debug_build() {
    let e = Env::system().unwrap();
    assert!(manager::winget::upgrade(&e, NOTES, "Sandbox.Notes", "1.2.3", "1.3.0", &opts(false)).is_err(), "the guard refuses before anything else");
}

#[test]
fn the_upgrades_folder_is_ignored_by_the_list_of_operations() {
    let f = seeded();
    manager::winget::upgrade(&f.env, NOTES, "Sandbox.Notes", "1.2.3", "1.3.0", &opts(false)).unwrap();
    assert!(ops::history(&f.env).unwrap().iter().all(|h| !matches!(h, HistoryEntry::Broken { .. })));
    assert!(f.env.data_dir.join("upgrades").is_dir());
}

#[test]
fn a_run_reported_by_the_window_keeps_its_tool_output_within_the_cap() {
    let f = seeded();
    let op = ops::begin(&f.env, "scoop:sandbox-git", false).unwrap();
    let run = NativeRun { started_ms: 1, ended_ms: 2, exit_code: Some(0), quiet: true, tool: Some(ToolRun { kind: Some(ManagerKind::Scoop), output: "x".repeat(300_000), dropped: 5, truncated: false }), ..Default::default() };
    let json = serde_json::to_string(&run).unwrap();
    let back: NativeRun = serde_json::from_str(&json).unwrap();
    assert_eq!(back, run, "the helper protocol carries it as it is");
    let done = ops::record_native(&f.env, &op.id, back).unwrap();
    assert_eq!(done.native.unwrap().tool.unwrap().output.chars().count(), uni_core::native::TOOL_OUTPUT_MAX);
    // a manifest of an older version has no `tool` and no `manager`: it still loads
    let mut v: serde_json::Value = serde_json::from_str(&serde_json::to_string(&ops::load(&f.env, &op.id).unwrap()).unwrap()).unwrap();
    v["native"].as_object_mut().unwrap().remove("tool");
    v["app"].as_object_mut().unwrap().remove("manager");
    let old: Operation = serde_json::from_value(v).unwrap();
    assert!(old.native.unwrap().tool.is_none() && old.app.manager.is_none());
}
