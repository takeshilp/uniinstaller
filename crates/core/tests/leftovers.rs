#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Leftovers of a program whose uninstaller file is gone (roadmap 14 round 3, U1, docs/force.md "Leftovers only"): the verdict, `begin_leftovers`, the scan
//! that never offers a present program folder, apply and restore. Everything runs on the fixture sandbox; no uninstaller is ever started.
mod common;
use common::Fixture;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::traced_setup;
use uni_core::{ops, paths, registry, store, trace};
use winreg::enums::KEY_ALL_ACCESS;

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn set(key: &RegPath, name: &str, value: &str) {
    registry::set_string(&registry::create(key, KEY_ALL_ACCESS).unwrap(), name, value, false).unwrap();
}

/// A program in the first (HKCU, 64-bit) Uninstall root; returns its id.
fn put(f: &Fixture, key: &str, name: &str, uninstall: &str, location: Option<&Path>) -> String {
    let k = f.env.uninstall_roots[0].child(key);
    set(&k, "DisplayName", name);
    set(&k, "UninstallString", uninstall);
    if let Some(l) = location {
        set(&k, "InstallLocation", &l.to_string_lossy());
    }
    format!("HKCU64:{key}")
}

fn quoted(p: &Path) -> String {
    format!("\"{}\" /S", p.display())
}

fn gone(f: &Fixture, id: &str) -> Option<PathBuf> {
    ops::describe(&f.env, id).unwrap().uninstaller_gone
}

fn plan(op: &Operation) -> &Plan {
    op.plan.as_ref().unwrap()
}

fn selectable(op: &Operation) -> Vec<String> {
    plan(op).candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect()
}

/// A dead program with a settings folder named like it.
fn dead(f: &Fixture) -> (String, PathBuf, PathBuf) {
    let exe = f.root.join("Dead Tool").join("unins000.exe");
    let id = put(f, "DeadTool", "Dead Tool", &quoted(&exe), None);
    let settings = f.env.folders.app_data[0].join("Dead Tool");
    fs::create_dir_all(&settings).unwrap();
    fs::write(settings.join("settings.ini"), b"[x]").unwrap();
    (id, exe, settings)
}

#[test]
fn dead_program_leftovers_round_trip() {
    let f = Fixture::new();
    let (id, exe, settings) = dead(&f);
    let d = ops::describe(&f.env, &id).unwrap();
    assert!(d.launch.is_none() && d.launch_error.as_deref() == Some("executable not found"));
    assert_eq!(d.uninstaller_gone.as_deref().map(paths::norm), Some(paths::norm(&exe)));
    assert_eq!(serde_json::to_value(&d).unwrap()["uninstallerGone"], exe.to_string_lossy().as_ref());
    assert!(ops::begin(&f.env, &id, false).is_err(), "the uninstall route still refuses a program without a command");

    let op = ops::begin_leftovers(&f.env, &id, false, &exe).unwrap();
    let n = op.native.as_ref().unwrap();
    assert!(n.uninstaller_missing && n.launch_error.is_none() && n.exit_code.is_none());
    assert_eq!(op.status, OpStatus::AwaitingReview);
    assert!(ops::run_native(&f.env, &op.id, &opts()).is_err(), "no uninstaller is ever run for it");

    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert_eq!(op.entry_after, Some(EntryState::Orphaned));
    let key = format!(r"software\uniinstaller-tests\{}\uninstall\deadtool", f.tag.to_lowercase());
    let own = plan(&op).candidates.iter().find(|c| c.id.to_lowercase().ends_with(&key)).unwrap_or_else(|| panic!("the own key is offered: {:#?}", plan(&op).candidates));
    assert!(own.blocks.is_empty(), "{:?}", own.blocks);
    let folder = plan(&op).candidates.iter().find(|c| paths::norm(Path::new(c.id.trim_start_matches("path:"))) == paths::norm(&settings) || c.id.to_lowercase().ends_with("dead tool")).expect("the settings folder is offered");
    assert!(folder.blocks.is_empty(), "{:?}", folder.blocks);

    let before = fs::read_dir(&f.env.folders.app_data[0]).unwrap().count();
    let done = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    assert_eq!(done.status, OpStatus::Completed, "{:?}", done.status_detail);
    assert!(!registry::exists(&f.env.uninstall_roots[0].child("DeadTool")) && !settings.exists());
    assert_eq!(fs::read_dir(&f.env.folders.app_data[0]).unwrap().count(), before - 1);

    let back = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(back.status, OpStatus::Restored);
    assert!(registry::exists(&f.env.uninstall_roots[0].child("DeadTool")) && settings.join("settings.ini").is_file(), "both come back");
}

#[test]
fn a_present_folder_is_never_offered_and_warns() {
    let f = Fixture::new();
    let home = f.root.join("Dead Home");
    fs::create_dir_all(home.join("data")).unwrap();
    fs::write(home.join("app.dll"), b"x").unwrap();
    let exe = home.join("unins000.exe");
    let id = put(&f, "DeadHome", "Dead Home", &quoted(&exe), Some(&home));
    assert_eq!(gone(&f, &id).as_deref().map(paths::norm), Some(paths::norm(&exe)), "the file is gone, the folder is not");
    let op = ops::begin_leftovers(&f.env, &id, false, &exe).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert_eq!(plan(&op).install_dir_status, DirStatus::Rejected { reason: uni_core::scan::LEFTOVERS_FOLDER_PRESENT.into() });
    assert!(plan(&op).candidates.iter().all(|c| !c.id.to_lowercase().contains("dead home") || c.id.to_lowercase().contains("uninstall")), "no row in or for the folder: {:#?}", plan(&op).candidates);
    let done = ops::apply(&f.env, &op.id, &selectable(&op)).unwrap();
    assert_eq!(done.status, OpStatus::CompletedWithWarnings);
    assert_eq!(done.status_detail.as_deref(), Some(uni_core::scan::LEFTOVERS_FOLDER_PRESENT));
    assert!(home.join("app.dll").is_file() && home.join("data").is_dir(), "the folder stays untouched");
    assert!(!registry::exists(&f.env.uninstall_roots[0].child("DeadHome")), "the entry went");
}

/// The trusted install journal is used only when the program's files are gone.
#[test]
fn the_install_journal_is_used_only_when_the_folder_is_gone() {
    let f = Fixture::new();
    let launch = trace::installer_launch(&f.env, &traced_setup(&f.env)).unwrap();
    let mut session = trace::begin(&f.env, launch).unwrap();
    trace::install(&f.env, &mut session, &opts()).unwrap();
    trace::finish(&f.env, session).unwrap();
    let id = "HKCU64:SandboxTraced";
    let live = ops::describe(&f.env, id).unwrap();
    let dir = live.app.install_location.clone().unwrap();
    let uninstaller = live.launch.as_ref().unwrap().exe.clone();
    fs::remove_file(&uninstaller).unwrap();
    // the setup's hidden runtime would make the journal untrusted (a component the program left installed): it is gone in this scenario
    registry::delete_key(&f.env.uninstall_roots[0].child("SandboxTracedRuntime")).unwrap();
    assert_eq!(gone(&f, id).as_deref().map(paths::norm), Some(paths::norm(&uninstaller)));
    let traced = |op: &Operation| plan(op).candidates.iter().filter(|c| c.evidence.iter().any(|e| e.code == EvidenceCode::TraceCreated)).count();

    let op = ops::begin_leftovers(&f.env, id, false, &uninstaller).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert!(plan(&op).trace.as_ref().is_some_and(|t| t.trusted), "the journal's facts stay on the plan: {:?}", plan(&op).trace);
    assert_eq!(traced(&op), 0, "but the scan got no journal while the folder is there");
    assert!(dir.is_dir());

    fs::remove_dir_all(&dir).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert!(traced(&op) > 0, "the folder is gone: the journal is used: {:#?}", plan(&op).candidates);
}

#[test]
fn no_verdict_when_something_else_explains_the_missing_file() {
    let f = Fixture::new();
    let dead = |k: &str, cmd: &str| {
        let id = put(&f, k, &format!("Case {k}"), cmd, None);
        gone(&f, &id)
    };
    let miss = f.root.join("Missing").join("un.exe");
    let q = quoted(&miss);
    assert!(dead("Plain", &q).is_some(), "the control: a plain dead program");
    // the uninstaller is there
    let there = f.root.join("There");
    fs::create_dir_all(&there).unwrap();
    fs::write(there.join("un.exe"), b"MZ").unwrap();
    assert!(dead("Present", &quoted(&there.join("un.exe"))).is_none());
    // another disk's letter, UNC, the Windows folder, bare names
    let unused = ('D'..='Z').rev().map(|c| format!("{c}:\\")).find(|d| paths::look(Path::new(d)) == paths::Look::Absent).expect("a free drive letter");
    assert!(dead("Unmounted", &format!("\"{unused}Tool\\un.exe\" /S")).is_none(), "an unmounted drive says nothing about the file");
    assert!(dead("Unc", r#""\\server\share\un.exe""#).is_none());
    assert!(dead("InWindows", &format!("\"{}\"", f.env.folders.windows_dir.join("nothere").join("un.exe").display())).is_none());
    assert!(dead("Rundll", "rundll32.exe D:\\x\\y.dll,Uninstall").is_none());
    assert!(dead("Msi", "MsiExec.exe /X{11111111-2222-3333-4444-555555555555}").is_none());
    assert!(dead("Wild", &format!("\"{}\"", f.root.join("M").join("*.exe").display())).is_none());
    // a launcher game whose launcher is gone
    assert!(dead("Steam", &format!("\"{}\" steam://uninstall/1", f.root.join("Steam").join("steam.exe").display())).is_none());
    // Burn and InstallShield
    let burn = put(&f, "Burn", "Case Burn", &quoted(&f.root.join("B").join("setup.exe")), None);
    set(&f.env.uninstall_roots[0].child("Burn"), "BundleProviderKey", "x");
    assert!(gone(&f, &burn).is_none());
    assert!(dead("Cache", &quoted(&f.root.join("Package Cache").join("{x}").join("setup.exe"))).is_none());
    assert!(dead("Shield", &quoted(&f.root.join("InstallShield Installation Information").join("{x}").join("setup.exe"))).is_none());
    // a shared host: two entries name the same missing file
    let host = quoted(&f.root.join("Host").join("uninst.exe"));
    let (a, b) = (put(&f, "HostA", "Host A", &host, None), put(&f, "HostB", "Host B", &host, None));
    assert!(gone(&f, &a).is_none() && gone(&f, &b).is_none());
    // a reparse point on the way: a junction whose target is gone must not make a present file look absent
    let target = f.root.join("JTarget");
    fs::create_dir_all(&target).unwrap();
    let link = f.root.join("JLink");
    paths::make_junction(&link, &target).unwrap();
    fs::remove_dir_all(&target).unwrap();
    assert!(dead("Junction", &quoted(&link.join("un.exe"))).is_none());
    // the first control still holds after all of it
    assert_eq!(gone(&f, "HKCU64:Plain").as_deref().map(paths::norm), Some(paths::norm(&miss)));
}

/// Two or more programs on one drive whose uninstallers are all absent say the drive is gone, not the programs.
#[test]
fn the_drive_rule() {
    let f = Fixture::new();
    // on the fixture's drive every sandbox program still resolves (cmd.exe), so one dead program is judged alone
    let (id, exe, _) = dead(&f);
    assert!(gone(&f, &id).is_some());
    let two = ops::uninstallers_gone(&f.env, &uni_core::inventory::list_programs(&f.env, true).unwrap());
    assert!(two.iter().any(|(i, p)| *i == id && paths::norm(p) == paths::norm(&exe)));
    // the same list with every other program's uninstaller absent as well: the drive is judged missing
    let mut all: Vec<InstalledApp> = uni_core::inventory::list_programs(&f.env, true).unwrap();
    for a in &mut all {
        a.uninstall_string = Some(quoted(&f.root.join("Alone").join(format!("{}.exe", a.key_name))));
    }
    assert!(all.len() >= 2);
    assert!(ops::uninstallers_gone(&f.env, &all).is_empty(), "every program on the drive is absent: none is judged gone");
    all.truncate(1);
    assert_eq!(ops::uninstallers_gone(&f.env, &all).len(), 1, "one program alone on its drive is judged");
}

#[test]
fn refusals() {
    let f = Fixture::new();
    let (id, exe, _) = dead(&f);
    // a program whose uninstaller is there
    assert_eq!(ops::begin_leftovers(&f.env, "HKCU64:SandboxNotes", false, &exe).unwrap_err().0, ops::UNINSTALLER_PRESENT);
    // the shown path must be the core's own
    assert_eq!(ops::begin_leftovers(&f.env, &id, false, &f.root.join("Other").join("unins000.exe")).unwrap_err().0, ops::LEFTOVERS_CHANGED);
    // a hidden entry needs the confirmation
    registry::set_dword(&registry::create(&f.env.uninstall_roots[0].child("DeadTool"), KEY_ALL_ACCESS).unwrap(), "SystemComponent", 1).unwrap();
    assert!(ops::begin_leftovers(&f.env, &id, false, &exe).unwrap_err().0.contains("hidden"));
    assert!(ops::history(&f.env).unwrap().is_empty(), "a refusal leaves no record");
    assert!(ops::begin_leftovers(&f.env, &id, true, &exe).is_ok());
    // the protected store takes no entry only the user can write
    let prot = store::open(&f.env).unwrap();
    assert!(prot.protected);
    assert_eq!(ops::begin_leftovers(&prot, &id, true, &exe).unwrap_err().0, ops::LEFTOVERS_USER_ENTRY);
}

/// A client cannot say an uninstaller was missing: `record_native` clears the flag of a run it records.
#[test]
fn a_clients_run_never_carries_the_missing_flag() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, "HKCU64:SandboxNotes", false).unwrap();
    let run = NativeRun { exit_code: Some(0), started_ms: 1, ended_ms: 2, uninstaller_missing: true, ..Default::default() };
    let op = ops::record_native(&f.env, &op.id, run).unwrap();
    assert!(!op.native.as_ref().unwrap().uninstaller_missing);
    let text = String::from_utf8(fs::read(f.env.data_dir.join("operations").join(&op.id).join("manifest.json")).unwrap()).unwrap();
    assert!(!text.contains("uninstallerMissing"), "absent from a normal manifest");
}

/// The helper's request: the protected store takes no user-only entry, a client that lives in the program's folder is refused, and the request is bound to
/// the shown path (the helper judges nothing the client says beyond it).
#[test]
fn the_helper_request() {
    use uni_core::helper::{Reply, Request, Session, dispatch};
    let f = Fixture::new();
    let (id, exe, _) = dead(&f);
    let prot = store::open(&f.env).unwrap();
    let ask = |env: &uni_core::env::Env, s: &mut Session, shown: &Path| dispatch(env, s, Request::BeginLeftovers { app_id: id.clone(), hidden_ok: false, shown: shown.to_path_buf() });
    let msg = |r: Reply| match r {
        Reply::Error { message } => message,
        other => panic!("expected an error, got {other:?}"),
    };
    let mut s = Session::new(PathBuf::from(r"C:\Windows\System32\cmd.exe"));
    assert_eq!(msg(ask(&prot, &mut s, &exe)), ops::LEFTOVERS_USER_ENTRY, "an HKCU-only entry is the user store's");
    assert!(ops::history(&prot).unwrap().is_empty());
    // a client whose exe sits in the program's folder: refused before anything is made (InstallLocation is the folder of the client)
    let home = f.root.join("Client Home");
    fs::create_dir_all(&home).unwrap();
    let exe2 = home.join("unins000.exe");
    let id2 = put(&f, "ClientHome", "Client Home", &quoted(&exe2), Some(&home));
    let mut inside = Session::new(home.join("uniinstaller.exe"));
    let r = dispatch(&prot, &mut inside, Request::BeginLeftovers { app_id: id2, hidden_ok: false, shown: exe2 });
    assert_eq!(msg(r), "refusing to uninstall Uniinstaller itself");
}
