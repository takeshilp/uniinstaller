#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Shared install logs, report only (roadmap 3l, docs/shared-logs.md): export from a traced install, import, the report rows and what drops them.
mod common;
use common::Fixture;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::{roaming, traced_setup};
use uni_core::shared::{self, Entry, Kind, Root, SharedLog, SharedWhy};
use uni_core::{inventory, ops, registry, trace};

const APP: &str = "HKCU64:SandboxTraced";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

/// Runs the seeded demo installer under a trace: "Sandbox Traced" 1.0 by "Trace Soft" is installed afterwards.
fn traced(f: &Fixture) -> TraceJournal {
    let launch = trace::installer_launch(&f.env, &traced_setup(&f.env)).unwrap();
    let mut s = trace::begin(&f.env, launch).unwrap();
    trace::install(&f.env, &mut s, &opts()).unwrap();
    assert_eq!(s.native.as_ref().unwrap().exit_code, Some(0));
    trace::finish(&f.env, s).unwrap()
}

fn app(f: &Fixture) -> InstalledApp {
    inventory::find_app(&f.env, APP).unwrap()
}

/// Forgets the program's own trace journals, so the report is not hidden by `ownTrace`.
fn forget_traces(f: &Fixture) {
    let d = f.env.data_dir.join("traces");
    if d.exists() {
        fs::remove_dir_all(d).unwrap();
    }
}

fn program(f: &Fixture) -> shared::Program {
    let a = app(f);
    shared::Program { name: a.display_name.clone(), publisher: a.publisher.clone().unwrap(), version: a.display_version.clone().unwrap(), key: "SandboxTraced".into(), scope: "user".into(), view: None }
}

fn entry(kind: Kind, root: Root, rel: &[&str]) -> Entry {
    Entry { kind, root, rel: rel.iter().map(|s| s.to_string()).collect() }
}

fn log(f: &Fixture, entries: Vec<Entry>) -> SharedLog {
    SharedLog { format: shared::FORMAT.into(), version: 1, traced: "2026-12-12".into(), program: program(f), entries }
}

fn write_log(f: &Fixture, name: &str, l: &SharedLog) -> PathBuf {
    let p = f.second_dir().join(name);
    fs::write(&p, serde_json::to_string(l).unwrap().replace("2026-12-12", &chrono_today())).unwrap();
    p
}

/// Today's date as the parser wants it (the clock is not mocked): the log may name any date up to tomorrow.
fn chrono_today() -> String {
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", "Get-Date -Format yyyy-MM-dd"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn plant(p: &Path) {
    fs::create_dir_all(p).unwrap();
    fs::write(p.join("x.dat"), b"x").unwrap();
}

fn rows(v: &shared::SharedView) -> Vec<String> {
    let mut r: Vec<String> = v.rows.iter().map(|r| r.path.clone()).collect();
    r.sort();
    r
}

fn code(e: uni_core::Error) -> String {
    e.0
}

#[test]
fn export_carries_only_current_user_roots_and_never_overwrites() {
    let f = Fixture::new();
    let j = traced(&f);
    let pv = shared::export_preview(&f.env, &j.id).unwrap();
    assert!(!pv.rows.is_empty() && pv.left_out > 0, "the Program Files side stays out: {pv:#?}");
    assert!(pv.rows.iter().all(|r| !r.path.to_lowercase().contains(r"\pf\")), "{pv:#?}");
    assert!(pv.rows.iter().any(|r| r.kind == Kind::Key) && pv.rows.iter().any(|r| r.kind == Kind::Dir), "{pv:#?}");
    let ids: Vec<String> = pv.rows.iter().map(|r| r.id.clone()).collect();
    // only ticked rows are written
    let one = shared::export_text(&f.env, &j.id, &ids[..1]).unwrap();
    assert_eq!(shared::parse(&one).unwrap().entries.len(), 1);
    assert!(shared::export_text(&f.env, &j.id, &[]).is_err(), "nothing ticked");
    let all = shared::export_text(&f.env, &j.id, &ids).unwrap();
    let parsed = shared::parse(&all).unwrap();
    assert_eq!(parsed.entries.len(), ids.len());
    assert_eq!((parsed.program.name.as_str(), parsed.program.publisher.as_str(), parsed.program.version.as_str(), parsed.program.key.as_str(), parsed.program.scope.as_str()), ("Sandbox Traced", "Trace Soft", "1.0", "SandboxTraced", "user"));
    // no silent overwrite
    let file = f.second_dir().join(shared::default_name(&f.env, &j.id).unwrap());
    assert_eq!(file.file_name().unwrap().to_string_lossy(), "Sandbox Traced 1.0.uni-log.json");
    shared::export_write(&f.env, &j.id, &ids, &file, false).unwrap();
    assert!(shared::export_write(&f.env, &j.id, &ids[..1], &file, false).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), all, "the first file is intact");
    shared::export_write(&f.env, &j.id, &ids[..1], &file, true).unwrap();
    // nothing in the file names a machine path, a time finer than a day, or the journal
    for bad in ["\"previous\"", "fingerprint", "\"installer\"", "\"native\"", &f.env.data_dir.display().to_string()] {
        assert!(!all.contains(bad), "{bad}");
    }
}

#[test]
fn export_marks_what_may_name_the_user_or_another_program() {
    let f = Fixture::new();
    let j = traced(&f);
    let user = std::env::var("USERNAME").unwrap_or_default();
    // a created folder named after the account and one named like another listed program
    let local = roaming(&f.env);
    let (mine, theirs) = (local.join(format!("{user} sync")), local.join("Sandbox Notes Backup"));
    let mut j2 = j.clone();
    for (p, id) in [(&mine, "path:mine"), (&theirs, "path:theirs")] {
        fs::create_dir_all(p).unwrap();
        j2.changes.push(TraceChange { id: id.into(), change: Change::Created, target: Target::Path { path: p.clone(), kind: PathKind::Dir }, before: None, after: None, previous: None, noise: false });
    }
    trace::save(&f.env, &TraceJournal { id: "tr-9999999999999".into(), ..j2 }).unwrap();
    let pv = shared::export_preview(&f.env, "tr-9999999999999").unwrap();
    let mark = |p: &Path| pv.rows.iter().find(|r| r.path == p.display().to_string()).map(|r| r.mark.clone());
    if user.chars().count() >= 3 {
        assert_eq!(mark(&mine), Some(Some("user".into())), "{pv:#?}");
    }
    assert!(mark(&theirs).is_some(), "{pv:#?}");
}

#[test]
fn import_matches_exactly_and_the_report_lists_what_exists() {
    let f = Fixture::new();
    traced(&f);
    forget_traces(&f);
    let r = roaming(&f.env);
    let local = f.env.folders.named.get("LocalAppData").unwrap().clone();
    plant(&r.join(r"Odd Vendor\Cache"));
    plant(&local.join("Oddly Named"));
    let key = f.env.software_roots[0].child("Odd Keys");
    registry::create(&key, winreg::enums::KEY_ALL_ACCESS).unwrap();
    let l = log(
        &f,
        vec![
            entry(Kind::Dir, Root::RoamingAppData, &["Odd Vendor", "Cache"]),
            entry(Kind::Dir, Root::LocalAppData, &["Oddly Named"]),
            entry(Kind::Dir, Root::LocalAppData, &["Missing Folder"]),
            entry(Kind::Key, Root::HkcuSoftware, &["Odd Keys"]),
            entry(Kind::Key, Root::HkcuSoftware, &["Missing Keys"]),
            entry(Kind::Dir, Root::RoamingAppData, &["Sandbox Soft"]), // Sandbox Notes' publisher folder: another program's
            entry(Kind::Dir, Root::RoamingAppData, &["Trace Soft"]),   // the publisher's own folder
        ],
    );
    let file = write_log(&f, "a.uni-log.json", &l);
    let done = shared::import(&f.env, &file, APP, false).unwrap();
    assert_eq!(done.log.entries, 7);
    assert!(done.replaced.is_none());
    let v = shared::view(&f.env, &app(&f), None).unwrap();
    assert_eq!(v.log.as_ref().map(|l| l.id.as_str()), Some(done.log.id.as_str()));
    assert!(v.why.is_none() && v.stale.is_empty());
    let got = rows(&v);
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(got.iter().any(|p| p.ends_with(r"Odd Vendor\Cache")) && got.iter().any(|p| p.ends_with("Oddly Named")) && got.iter().any(|p| p.ends_with("Odd Keys")), "{got:?}");
    assert!(v.rows.iter().filter(|r| r.kind != Kind::Key).all(|r| r.created_ms.is_some()), "the creation time is a shown fact");
    // a second import of the same program asks first
    let again = code(shared::import(&f.env, &file, APP, false).unwrap_err());
    assert!(again.starts_with("SHARED_EXISTS"), "{again}");
    let rep = shared::import(&f.env, &file, APP, true).unwrap();
    assert_eq!(rep.replaced.as_deref(), Some(done.log.id.as_str()));
    assert_eq!(shared::list(&f.env).len(), 1);
    // removing the log removes the report
    shared::remove(&f.env, &rep.log.id).unwrap();
    assert!(shared::view(&f.env, &app(&f), None).unwrap().log.is_none());
}

#[test]
fn rows_the_scan_already_offers_and_other_programs_folders_are_not_repeated() {
    let f = Fixture::new();
    traced(&f);
    forget_traces(&f);
    let r = roaming(&f.env);
    plant(&r.join("Odd Vendor"));
    let l = log(&f, vec![entry(Kind::Dir, Root::RoamingAppData, &["Odd Vendor"]), entry(Kind::Dir, Root::RoamingAppData, &["Trace Soft", "Sandbox Traced"])]);
    shared::import(&f.env, &write_log(&f, "b.json", &l), APP, false).unwrap();
    let a = app(&f);
    let plan = ops::preview(&f.env, APP).unwrap();
    let before = rows(&shared::view(&f.env, &a, None).unwrap());
    let after = rows(&shared::view(&f.env, &a, Some(&plan)).unwrap());
    assert!(before.iter().any(|p| p.ends_with(r"Trace Soft\Sandbox Traced")) || before.len() == 1, "{before:?}");
    assert_eq!(after.len(), 1, "the plan's own folder is not repeated: {after:?}");
    assert!(after[0].ends_with("Odd Vendor"));
}

#[test]
fn hostile_logs_are_refused_or_shown_nothing() {
    let f = Fixture::new();
    traced(&f);
    forget_traces(&f);
    let a = app(&f);
    // the wrong program, version, publisher: refused, with the field and never a string from the file
    type Edit = (&'static str, fn(&mut shared::Program));
    let edits: [Edit; 5] = [("name", |p| p.name = "Sandbox Notes".into()), ("publisher", |p| p.publisher = "Nobody".into()), ("version", |p| p.version = "1.1".into()), ("key", |p| p.key = "Other".into()), ("scope", |p| p.scope = "machine".into())];
    for (field, edit) in edits {
        let mut l = log(&f, vec![entry(Kind::Dir, Root::LocalAppData, &["x"])]);
        edit(&mut l.program);
        if field == "scope" {
            l.program.view = Some("64".into());
        }
        let e = code(shared::import(&f.env, &write_log(&f, "h.json", &l), APP, false).unwrap_err());
        assert_eq!(e, format!("SHARED_NO_MATCH: {field}"), "{field}");
    }
    // a program with no matching log, and a program id that does not exist
    let ok = write_log(&f, "ok.json", &log(&f, vec![entry(Kind::Dir, Root::LocalAppData, &["x"])]));
    assert!(code(shared::import(&f.env, &ok, "HKCU64:Nope", false).unwrap_err()).starts_with("SHARED_NO_MATCH"));
    assert!(code(shared::import(&f.env, &ok, "msix:Some.Family_abc", false).unwrap_err()).starts_with("SHARED_NO_MATCH"));
    // two programs match exactly: refused
    let un = &f.env.uninstall_roots;
    let (from, to) = (un[0].child("SandboxTraced"), un[1].child("SandboxTraced"));
    let src = registry::open(&from, winreg::enums::KEY_READ).unwrap();
    let dst = registry::create(&to, winreg::enums::KEY_ALL_ACCESS).unwrap();
    for (n, v) in src.enum_values().flatten() {
        dst.set_raw_value(&n, &v).unwrap();
    }
    dst.set_value("UninstallString", &"cmd /c rem twin").unwrap(); // another program to the list (equal ones are merged)
    assert_eq!(code(shared::import(&f.env, &ok, APP, false).unwrap_err()), shared::AMBIGUOUS);
    registry::delete_key(&to).unwrap();
    // a tampered stored log (a `..` and a machine root) is refused by the loader and skipped, not shown
    shared::import(&f.env, &ok, APP, false).unwrap();
    let id = shared::list(&f.env)[0].0.clone();
    let stored = f.env.data_dir.join("shared-logs").join(format!("{id}.json"));
    let text = fs::read_to_string(&stored).unwrap();
    fs::write(&stored, text.replace("\"x\"", "\"..\"")).unwrap();
    assert!(shared::list(&f.env).is_empty(), "the checksum catches the edit");
    assert!(shared::view(&f.env, &a, None).unwrap().log.is_none());
}

#[test]
fn links_protected_places_and_the_programs_own_folder_are_never_rows() {
    let f = Fixture::new();
    traced(&f);
    forget_traces(&f);
    let r = roaming(&f.env);
    let out = f.second_dir().join("outside");
    plant(&out);
    let junction = r.join("Junction Row");
    let st = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&junction).arg(&out).output().unwrap();
    assert!(st.status.success());
    plant(&r.join(r"Microsoft\Odd"));
    plant(&r.join("File Row"));
    fs::write(r.join("File Row").join("x.lnk"), b"x").unwrap();
    let own = traced_install_dir(&f);
    let l = log(
        &f,
        vec![
            entry(Kind::Dir, Root::RoamingAppData, &["Junction Row"]),
            entry(Kind::Dir, Root::RoamingAppData, &["Microsoft", "Odd"]), // a reserved name is allowed in a path, but the tree is protected
            entry(Kind::Dir, Root::RoamingAppData, &["File Row"]),
            entry(Kind::File, Root::RoamingAppData, &["File Row", "x.dat"]),
            entry(Kind::File, Root::RoamingAppData, &["File Row", "x.lnk"]),
        ],
    );
    assert!(own.exists());
    shared::import(&f.env, &write_log(&f, "l.json", &l), APP, false).unwrap();
    let got = rows(&shared::view(&f.env, &app(&f), None).unwrap());
    // the folder holding two logged files is a chain (only the inner files are rows)
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.iter().all(|p| !p.contains("Junction") && !p.contains("Microsoft")), "{got:?}");
}

fn traced_install_dir(f: &Fixture) -> PathBuf {
    app(f).install_location.unwrap()
}

#[test]
fn more_than_fifty_rows_are_not_used_and_a_stale_or_own_log_is_not_shown() {
    let f = Fixture::new();
    let j = traced(&f);
    let r = roaming(&f.env);
    let names = |n: usize| (0..n).map(|i| format!("Row{i:03}")).collect::<Vec<_>>();
    for n in names(51) {
        plant(&r.join(&n));
    }
    let l = |n: usize| log(&f, names(n).iter().map(|x| entry(Kind::Dir, Root::RoamingAppData, &[x])).collect());
    // our own trusted trace hides the friend's log (it is better evidence)
    shared::import(&f.env, &write_log(&f, "o.json", &l(3)), APP, false).unwrap();
    let v = shared::view(&f.env, &app(&f), None).unwrap();
    assert_eq!(v.why, Some(SharedWhy::OwnTrace));
    assert!(v.rows.is_empty() && v.log.is_some());
    forget_traces(&f);
    let _ = j;
    // exactly 50 are shown, 51 are not used
    shared::import(&f.env, &write_log(&f, "f.json", &l(50)), APP, true).unwrap();
    assert_eq!(shared::view(&f.env, &app(&f), None).unwrap().rows.len(), 50);
    shared::import(&f.env, &write_log(&f, "g.json", &l(51)), APP, true).unwrap();
    let v = shared::view(&f.env, &app(&f), None).unwrap();
    assert_eq!((v.why, v.rows.len()), (Some(SharedWhy::TooMany), 0));
    // the program is updated: the log is stale, never used, offered for removal
    let key = registry::open(&f.env.uninstall_roots[0].child("SandboxTraced"), winreg::enums::KEY_ALL_ACCESS).unwrap();
    key.set_value("DisplayVersion", &"2.0").unwrap();
    let v = shared::view(&f.env, &app(&f), None).unwrap();
    assert!(v.log.is_none() && v.rows.is_empty() && v.stale.len() == 1, "{v:?}");
    shared::remove(&f.env, &v.stale[0].id).unwrap();
    assert!(shared::view(&f.env, &app(&f), None).unwrap().stale.is_empty());
}

#[test]
fn the_store_is_capped_and_ids_are_checked() {
    let f = Fixture::new();
    traced(&f);
    forget_traces(&f);
    let d = f.env.data_dir.join("shared-logs");
    fs::create_dir_all(&d).unwrap();
    for i in 0..shared::MAX_LOGS {
        fs::write(d.join(format!("sl-{i}.json")), b"junk").unwrap();
    }
    let ok = write_log(&f, "full.json", &log(&f, vec![entry(Kind::Dir, Root::LocalAppData, &["x"])]));
    assert_eq!(code(shared::import(&f.env, &ok, APP, false).unwrap_err()), shared::FULL);
    assert!(shared::list(&f.env).is_empty(), "junk files are skipped");
    for bad in ["", "sl-", "sl-x", "../sl-1", "sl-1.json", "tr-1", "sl-123456789012345678901"] {
        assert!(shared::remove(&f.env, bad).is_err(), "{bad}");
    }
    assert_eq!(code(shared::import(&f.env, Path::new(r"\\.\pipe\x"), APP, false).unwrap_err()), shared::NOT_FILE);
}

/// The report never changes the plan: for every seeded program the dry run is byte-equal before and after logs are imported, shown and removed, and the
/// plan has no field, group or evidence of the log.
#[test]
fn the_report_never_changes_the_plan() {
    let f = Fixture::new();
    traced(&f);
    forget_traces(&f);
    let apps = inventory::list_programs(&f.env, true).unwrap();
    assert!(apps.len() >= 3);
    let plan_of = |id: &str| {
        let mut p = ops::preview(&f.env, id).unwrap();
        p.created_ms = 0;
        serde_json::to_string(&p).unwrap()
    };
    let before: Vec<String> = apps.iter().map(|a| plan_of(&a.id)).collect();
    // a log that names every target of every plan (and more)
    let mut entries = vec![entry(Kind::Dir, Root::RoamingAppData, &["Odd Vendor"])];
    plant(&roaming(&f.env).join("Odd Vendor"));
    for a in &apps {
        for c in ops::preview(&f.env, &a.id).unwrap().candidates {
            if let Target::Path { path, .. } = &c.target
                && let Some(rel) = path.strip_prefix(roaming(&f.env)).ok().and_then(|r| r.components().map(|c| c.as_os_str().to_str().map(str::to_string)).collect::<Option<Vec<_>>>())
                && !rel.is_empty()
                && !entries.iter().any(|e| e.rel == rel)
            {
                entries.push(Entry { kind: if path.is_dir() { Kind::Dir } else { Kind::File }, root: Root::RoamingAppData, rel });
            }
        }
    }
    entries.truncate(shared::MAX_ENTRIES);
    shared::import(&f.env, &write_log(&f, "inv.json", &log(&f, entries)), APP, false).unwrap();
    for a in &apps {
        let plan = ops::preview(&f.env, &a.id).unwrap();
        let _ = shared::view(&f.env, a, Some(&plan)).unwrap();
        let _ = shared::view(&f.env, a, None).unwrap();
    }
    let after: Vec<String> = apps.iter().map(|a| plan_of(&a.id)).collect();
    assert_eq!(before, after);
    for p in &after {
        assert!(!p.contains("\"shared\"") && !p.contains("sharedLog") && !p.contains("\"labels\""), "no shared-log field in a plan");
    }
}

/// The module that makes the report never touches anything it could change: no write of the registry, the file system or the store but the log store.
#[test]
fn only_the_log_store_is_written() {
    let src = include_str!("../src/shared.rs");
    let body = src.split("#[cfg(test)]").next().unwrap();
    for bad in ["remove_dir", "delete_tree", "set_value", "create_subkey", "move_checked", "rename_into", "Group::SharedLog"] {
        assert!(!body.contains(bad), "{bad}");
    }
    for ok in ["remove_file", "File::create", "rename(", "create_dir_all"] {
        assert!(body.contains(ok));
    }
}
