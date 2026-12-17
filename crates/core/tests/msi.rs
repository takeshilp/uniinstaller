#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Windows Installer evidence (docs/msi.md): the manifest `ops::begin` reads, the candidates it gives and the shared-component rule, all
//! on the fixture sandbox. msiexec is never started: `ops::run_native` is not called, the uninstall is faked and reported with
//! `ops::record_native`.
mod common;
use common::Fixture;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use uni_core::model::*;
use uni_core::sandbox::*;
use uni_core::{elevation, ops, paths, registry};
use winreg::enums::KEY_ALL_ACCESS;

const P: &str = "{12345678-9ABC-DEF0-1234-56789ABCDEF0}";
const PS: &str = "87654321CBA90FED21436587A9CBED0F";
const QS: &str = "11111111111111111111111111111111";
const RS: &str = "22222222222222222222222222222222";
const ZERO: &str = "00000000000000000000000000000000";
const MACHINE: &str = "S-1-5-18";

fn set(key: &RegPath, name: &str, value: &str) {
    registry::set_string(&registry::create(key, KEY_ALL_ACCESS).unwrap(), name, value, false).unwrap();
}

fn put(p: &Path, content: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn del_value(key: &RegPath, name: &str) {
    registry::open(key, KEY_ALL_ACCESS).unwrap().delete_value(name).unwrap();
}

fn comp(f: &Fixture, sid: &str, name: &str) -> RegPath {
    f.env.installer_data.child(&format!(r"{sid}\Components\{name}"))
}

fn id(path: &Path) -> String {
    format!("path:{}", paths::norm(path))
}

fn plan(op: &Operation) -> &Plan {
    op.plan.as_ref().unwrap()
}

fn cand<'a>(op: &'a Operation, path: &Path) -> &'a Candidate {
    let id = id(path);
    plan(op).candidates.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no candidate {id}: {:?}", plan(op).candidates.iter().map(|c| &c.id).collect::<Vec<_>>()))
}

fn has(op: &Operation, path: &Path) -> bool {
    let id = id(path);
    plan(op).candidates.iter().any(|c| c.id == id)
}

fn msi_points(c: &Candidate) -> Option<i32> {
    c.evidence.iter().find(|e| e.code == EvidenceCode::MsiComponent).map(|e| e.points)
}

/// The block of this code whose detail holds `part`.
fn blocked(c: &Candidate, code: BlockCode, part: &str) {
    assert_eq!(c.tier, Tier::Blocked, "{}: {:?}", c.id, c.blocks);
    assert!(c.blocks.iter().any(|b| b.code == code && b.detail.contains(part)), "{}: {:?}", c.id, c.blocks);
}

struct Msi {
    pf: PathBuf,
    pd: PathBuf,
    outside: PathBuf,
    /// The component registrations `capture` must take, in no particular order.
    own: Vec<PathBuf>,
}

/// "Msi Bare" of "Msi Vendor": an MSI product with an empty InstallLocation whose components lie in many places.
fn msi_app(f: &Fixture) -> Msi {
    let me = elevation::user_sid().unwrap();
    let (pf, pd, outside) = (pf(&f.env), f.env.folders.app_data[3].clone(), outside_dir(&f.env));
    let k = f.env.uninstall_roots[0].child(P);
    set(&k, "DisplayName", "Msi Bare");
    set(&k, "Publisher", "Msi Vendor");
    set(&k, "UninstallString", &format!("MsiExec.exe /X{P}")); // parsed only: msiexec is never started

    let reg = |sid: &str, name: &str, clients: &[&str], raw: &str| {
        for c in clients {
            set(&comp(f, sid, name), c, raw);
        }
    };
    let file = |sid: &str, name: &str, clients: &[&str], path: &Path| {
        put(path, b"x");
        reg(sid, name, clients, &path.to_string_lossy());
    };
    let bare = pf.join(r"Msi Vendor\Msi Bare");
    let app = bare.join("app.exe");
    let keep = pd.join(r"Msi Keep Data\keep.dat");
    let shared = pd.join(r"Msi Shared\shared.dat");
    let common = pf.join(r"Common Files\Msi Vendor\c.dll");
    let reference = pd.join(r"Msi Ref\ref.dll");
    let settings = pd.join(r"Msi Vendor\Msi Bare\settings.xml");
    let perm = pd.join(r"Msi Permanent\perm.dat");
    let vendor_ini = pd.join(r"Msi Vendor\vendor.ini");
    let o2 = outside.join("o2.dat");
    let mine = roaming(&f.env).join(r"Msi Bare Data\d.dat"); // inside the sandbox profile users\me

    file(MACHINE, "C1", &[PS], &app);
    put(&bare.join(r"logs\app.log"), b"log");
    file(MACHINE, "C2", &[PS], &keep);
    put(&pd.join(r"Msi Keep Data\cache.bin"), b"cache");
    file(MACHINE, "C3", &[PS, QS], &shared);
    file(MACHINE, "C4", &[PS], &common);
    file(MACHINE, "C5", &[PS], &reference);
    set(&f.env.shared_dlls[0], &reference.to_string_lossy(), "1");
    file(MACHINE, "C6", &[QS], &pf.join(r"Msi Vendor\Other\o.dll"));
    reg(MACHINE, "C7", &[PS], r"02:\SOFTWARE\Msi Vendor\Msi Bare\InstallDir");
    reg(MACHINE, "C8", &[PS], &format!(r"{}\Msi Vendor\Msi Bare\..\..\..\outside\keep.txt", pf.display()));
    file(MACHINE, "C9", &[PS], &settings);
    put(&pd.join(r"Msi Vendor\Msi Bare\user.cfg"), b"user");
    file(MACHINE, "C12", &[PS, ZERO], &perm);
    file(MACHINE, "C13", &[PS], &vendor_ini);
    put(&pd.join(r"Msi Vendor\Other Tool\tool.cfg"), b"tool");
    file(MACHINE, "C14", &[PS], &o2);
    // Per-user registrations count only inside the user's own profile.
    reg(&me, "C15", &[PS], &pf.join(r"Msi Vendor\Victim\v.dll").to_string_lossy());
    file(&me, "C16", &[PS], &mine);
    Msi { own: vec![app, keep, shared, common, reference, settings, perm, vendor_ini, o2, mine], pf, pd, outside }
}

/// What a clean msiexec uninstall would do, then the run reported like the unelevated GUI does.
fn uninstall(f: &Fixture, m: &Msi, op: &Operation) {
    let me = elevation::user_sid().unwrap();
    for p in [m.pf.join(r"Msi Vendor\Msi Bare\app.exe"), m.pd.join(r"Msi Keep Data\keep.dat"), m.pd.join(r"Msi Vendor\Msi Bare\settings.xml"), m.pd.join(r"Msi Vendor\vendor.ini")] {
        fs::remove_file(p).unwrap();
    }
    registry::delete_key(&f.env.uninstall_roots[0].child(P)).unwrap();
    for name in ["C1", "C2", "C3", "C4", "C5", "C9", "C12", "C13", "C14"] {
        del_value(&comp(f, MACHINE, name), PS);
    }
    del_value(&comp(f, &me, "C16"), PS);
    ops::record_native(&f.env, &op.id, NativeRun { exit_code: Some(0), ..Default::default() }).unwrap();
}

fn begin(f: &Fixture) -> Operation {
    ops::begin(&f.env, &format!("HKCU64:{P}"), false).unwrap()
}

#[test]
fn capture_takes_only_the_programs_local_paths() {
    let f = Fixture::new();
    let m = msi_app(&f);
    let op = begin(&f);
    let manifest = op.msi.expect("a manifest for an msiexec uninstaller");
    assert_eq!(manifest.product, P);
    let got: Vec<String> = manifest.paths.iter().map(|p| paths::norm(&p.path)).collect();
    let mut sorted = got.clone();
    sorted.sort();
    assert_eq!(got, sorted);
    // Not there: another product (C6), a registry key path (C7), `..` (C8), per-user outside the profile (C15).
    let want: BTreeSet<String> = m.own.iter().map(|p| paths::norm(p)).collect();
    assert_eq!(got.into_iter().collect::<BTreeSet<_>>(), want);
    assert_eq!(manifest.paths.len(), 10);
    assert!(manifest.paths.iter().all(|p| !p.folder));
    assert_eq!(ops::load(&f.env, &op.id).unwrap().msi.unwrap(), manifest, "stored");
}

#[test]
fn leftovers_from_the_manifest() {
    let f = Fixture::new();
    let m = msi_app(&f);
    let (pf, pd) = (&m.pf, &m.pd);
    let op = begin(&f);
    uninstall(&f, &m, &op);
    let rescan = || ops::scan_leftovers(&f.env, &op.id).unwrap();
    let op = rescan();

    let bare = pf.join(r"Msi Vendor\Msi Bare");
    let keep = pd.join("Msi Keep Data");
    let settings = pd.join(r"Msi Vendor\Msi Bare");
    let c = cand(&op, &bare);
    assert_eq!((c.evidence.iter().map(|e| (e.code, e.points)).collect::<Vec<_>>(), c.tier, c.group, c.selected), (vec![(EvidenceCode::MsiComponent, 50)], Tier::Review, Group::ProgramFiles, true), "named like the program: {:?}", c.blocks);
    assert!(c.blocks.is_empty(), "{:?}", c.blocks);
    let c = cand(&op, &keep);
    assert_eq!((c.evidence.iter().map(|e| (e.code, e.points)).collect::<Vec<_>>(), c.tier, c.group, c.selected), (vec![(EvidenceCode::MsiComponent, 35)], Tier::Weak, Group::Data, true), "{:?}", c.blocks);
    assert!(c.blocks.is_empty(), "{:?}", c.blocks);
    // Section E found it by name: Windows Installer only tops it up.
    let c = cand(&op, &settings);
    assert_eq!((c.score, msi_points(c), c.tier, c.selected), (50, Some(20), Tier::Review, true), "{:?} {:?}", c.evidence, c.blocks);

    blocked(cand(&op, &pd.join("Msi Shared")), BlockCode::SharedWithOtherApp, "another product or another user");
    blocked(cand(&op, &pd.join("Msi Permanent")), BlockCode::SharedWithOtherApp, "permanent");
    blocked(cand(&op, &pd.join("Msi Ref")), BlockCode::SharedWithOtherApp, "SharedDLLs");
    for p in [
        pd.join("Msi Vendor"), // the publisher's name, and it holds section E's candidate
        pf.join(r"Common Files\Msi Vendor"), // a protected tree
        pf.join(r"Common Files\Msi Vendor\c.dll"),
        m.outside.clone(), // outside the zones
        m.outside.join("o2.dat"),
        pf.join("Msi Vendor"),
        pf.join(r"Msi Vendor\Other"),
        pf.join(r"Msi Vendor\Victim"),
        m.outside.join("keep.txt"),
    ] {
        assert!(!has(&op, &p), "{} must not be offered", p.display());
    }
    assert!(plan(&op).candidates.iter().all(|c| !(c.tier == Tier::Safe && msi_points(c).is_some())), "Windows Installer evidence alone never makes a row Safe (D1 ticks the weaker ones)");

    // Windows Installer lists the program again: nothing it registers may go.
    set(&comp(&f, MACHINE, "C1"), PS, &bare.join("app.exe").to_string_lossy());
    blocked(cand(&rescan(), &bare), BlockCode::AppStillInstalled, "still lists the program");
    del_value(&comp(&f, MACHINE, "C1"), PS);
    // The same product installed for another user.
    let bob = comp(&f, BOB_SID, "C11");
    set(&bob, PS, &keep.join("bob.dat").to_string_lossy());
    blocked(cand(&rescan(), &keep), BlockCode::SharedWithOtherApp, "another product or another user");
    registry::delete_key(&bob).unwrap();
    let op = rescan();
    assert!(cand(&op, &bare).blocks.is_empty() && cand(&op, &keep).blocks.is_empty());

    // Another product registers a file in the folder between the scan and the apply.
    let late = comp(&f, MACHINE, "C10");
    set(&late, RS, &bare.join(r"plugin\p.dll").to_string_lossy());
    let applied = ops::apply(&f.env, &op.id, &[id(&bare), id(&keep)]).unwrap();
    let item = |op: &Operation, p: &Path| op.items.iter().find(|i| i.candidate_id == id(p)).unwrap().clone();
    let first = item(&applied, &bare);
    assert_eq!(first.status, ItemStatus::Blocked, "{:?}", first.detail);
    assert!(first.detail.as_deref().unwrap().starts_with("SharedWithOtherApp"), "{:?}", first.detail);
    assert_eq!(item(&applied, &keep).status, ItemStatus::Removed, "{:#?}", applied.items);
    assert!(bare.exists() && !keep.exists());
    registry::delete_key(&late).unwrap();
    let op = rescan();
    let applied = ops::apply_seen(&f.env, &op.id, plan(&op).created_ms, &[id(&bare)]).unwrap();
    assert_eq!(item(&applied, &bare).status, ItemStatus::Removed, "{:#?}", applied.items);
    assert!(!bare.exists());

    // Everything the plan does not block, and nothing else.
    let unblocked: Vec<String> = plan(&op).candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect();
    ops::apply(&f.env, &op.id, &unblocked).unwrap();
    for p in [r"Msi Vendor\Other Tool\tool.cfg", r"Msi Shared\shared.dat", r"Msi Permanent\perm.dat", r"Msi Ref\ref.dll"] {
        assert!(pd.join(p).exists(), "{p}");
    }
    let restored = ops::restore(&f.env, &op.id).unwrap();
    let moved: Vec<&ItemRecord> = restored.items.iter().filter(|i| i.quarantine.is_some()).collect();
    assert!(!moved.is_empty() && moved.iter().all(|i| i.restore == Some(RestoreStatus::Restored)), "{:#?}", restored.items);
    for p in [bare.join(r"logs\app.log"), keep.join("cache.bin"), settings.join("user.cfg")] {
        assert!(p.exists(), "{}", p.display());
    }
}

#[test]
fn missing_key_file_explains_run_without_adding_a_candidate() {
    let f = Fixture::new();
    let m = msi_app(&f);
    let exe = m.pf.join(r"Msi Vendor\Msi Bare\app.exe");
    let run = &f.env.run_roots[0];
    let direct = format!("\"{}\" /tray /private-argument", exe.display().to_string().to_uppercase());
    let op = begin(&f);
    uninstall(&f, &m, &op);
    let scan = || ops::scan_leftovers(&f.env, &op.id).unwrap();
    let before = scan();
    assert!(matches!(plan(&before).install_dir_status, DirStatus::NotSet {}));
    assert!(plan(&before).references.is_none());
    set(run, "Tray", &direct);
    set(run, "Argument", &format!("other.exe {direct}"));
    set(run, "Sibling", &format!("\"{}\" /tray", exe.with_file_name("other.exe").display()));
    set(run, "Unquoted", &exe.to_string_lossy());
    set(run, "Unclosed", &format!("\"{}", exe.display()));
    set(run, "Suffix", &format!("\"{}\".bak", exe.display()));
    set(run, "NonExe", &format!("\"{}\"", m.pd.join(r"Msi Keep Data\keep.dat").display()));
    let reviewed = scan();
    let report = plan(&reviewed).references.as_ref().unwrap();
    assert_eq!(report.found, vec![Reference { kind: RefKind::Run, key: run.clone(), value: "Tray".into(), label: "Tray".into(), path: exe, missing: true }]);
    assert!(report.unchecked.is_empty());
    assert_eq!(plan(&before).candidates, plan(&reviewed).candidates);
    assert_eq!(plan(&ops::load(&f.env, &op.id).unwrap()).references.as_ref(), Some(report));
    assert!(!serde_json::to_string(report).unwrap().contains("private-argument"));
    let ids: Vec<_> = plan(&reviewed).candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect();
    assert!(!ids.is_empty());
    let current = || registry::read_string(&registry::open(run, KEY_ALL_ACCESS).unwrap(), "Tray", false).unwrap();
    ops::apply_seen(&f.env, &op.id, plan(&reviewed).created_ms, &ids).unwrap();
    assert_eq!(current(), direct);
    ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(current(), direct);
}

#[test]
fn traced_run_value_keeps_its_own_candidate_without_a_second_report() {
    let f = Fixture::new();
    let m = msi_app(&f);
    let exe = m.pf.join(r"Msi Vendor\Msi Bare\app.exe");
    let run = &f.env.run_roots[0];
    set(run, "Tray", &format!("\"{}\"", exe.display()));
    let op = begin(&f);
    uninstall(&f, &m, &op);
    let target = Target::RegValue { key: run.clone(), name: "TRAY".into() };
    let change = TraceChange {
        id: ops::target_key(&target), target: target.clone(), change: Change::Created, noise: false, before: None, previous: None,
        after: Some(uni_core::trace::value_print(&registry::read_value(run, "Tray").unwrap()).unwrap()),
    };
    let journal = TraceJournal {
        schema: TRACE_SCHEMA, id: "tr-100".into(), created_ms: 100, finished_ms: 101, installer: op.launch.clone(),
        native: None, link: TraceLink::Linked { app: Box::new(op.app.clone()) },
        objects: 1, before_ms: 0, after_ms: 0, unreadable: vec![], changes: vec![change],
    };
    let result = uni_core::scan::scan(&f.env, &op.app, Some(&op.launch), &[], false, Some(&journal), None, op.msi.as_ref()).unwrap();
    let row = result.candidates.iter().find(|c| c.target == target).unwrap();
    assert!(row.evidence.iter().any(|e| e.code == EvidenceCode::TraceCreated));
    assert!(result.references.is_none(), "a trace candidate must not also be described as report-only");
    set(run, "OtherTray", &format!("\"{}\" /other", exe.display()));
    let again = uni_core::scan::scan(&f.env, &op.app, Some(&op.launch), &[], false, Some(&journal), None, op.msi.as_ref()).unwrap();
    let refs = again.references.unwrap();
    assert_eq!(refs.found.len(), 1);
    assert_eq!(refs.found[0].value, "OtherTray");
}

#[test]
fn run_fallback_needs_a_disappeared_unclaimed_exe_and_the_matching_product() {
    let f = Fixture::new();
    let m = msi_app(&f);
    let exe = m.pf.join(r"Msi Vendor\Msi Bare\app.exe");
    let run = &f.env.run_roots[0];
    set(run, "Tray", &format!("\"{}\"", exe.display()));
    let op = begin(&f);
    uninstall(&f, &m, &op);
    let scan = |launch: &Launch, others: &[InstalledApp], preview| {
        uni_core::scan::scan(&f.env, &op.app, Some(launch), others, preview, None, None, op.msi.as_ref()).unwrap().references
    };
    let report = || scan(&op.launch, &[], false);
    assert!(report().is_some());
    assert!(scan(&op.launch, &[], true).is_none());
    let mut neighbour = op.app.clone();
    neighbour.id = "other".into();
    neighbour.install_location = Some(exe.parent().unwrap().to_path_buf());
    assert!(scan(&op.launch, &[neighbour], false).is_none());
    let mut other_launch = op.launch.clone();
    other_launch.msi_product = Some("{11111111-1111-1111-1111-111111111111}".into());
    assert!(scan(&other_launch, &[], false).is_none());
    put(&exe, b"still here");
    assert!(report().is_none());
    fs::remove_file(&exe).unwrap();
    let client = comp(&f, MACHINE, "C1");
    for id in [PS, QS, ZERO] {
        set(&client, id, &exe.to_string_lossy());
        assert!(report().is_none(), "{id}");
        del_value(&client, id);
    }
    let shared = &f.env.shared_dlls[0];
    set(shared, &exe.to_string_lossy(), "1");
    assert!(report().is_none());
    del_value(shared, &exe.to_string_lossy());
    assert!(report().is_some());
}

/// The two folder skips, each on its own: a folder named like the publisher, and one that holds a candidate of another section (here the
/// icon file of section B). Offered as folders, either would swallow the precise candidates inside.
#[test]
fn publisher_and_holding_folders_are_skipped() {
    let f = Fixture::new();
    let m = msi_app(&f);
    let (named, held) = (m.pf.join(r"Msi Vendor\v.dll"), m.pd.join(r"Msi Holder\h.dat"));
    for (name, p) in [("C17", &named), ("C18", &held)] {
        put(p, b"x");
        set(&comp(&f, MACHINE, name), PS, &p.to_string_lossy());
    }
    let icon = m.pd.join(r"Msi Holder\icon.ico");
    put(&icon, b"x");
    set(&f.env.uninstall_roots[0].child(P), "DisplayIcon", &icon.to_string_lossy());
    let op = begin(&f);
    uninstall(&f, &m, &op);
    for name in ["C17", "C18"] {
        del_value(&comp(&f, MACHINE, name), PS);
    }
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    for p in [&icon, &named, &held] {
        assert!(has(&op, p), "{}", p.display());
    }
    for p in [m.pf.join("Msi Vendor"), m.pd.join("Msi Holder")] {
        assert!(!has(&op, &p), "{} must not be offered", p.display());
    }
}

#[test]
fn no_manifest_for_previews_forced_and_other_programs() {
    let f = Fixture::new();
    msi_app(&f);
    let preview = ops::preview(&f.env, &format!("HKCU64:{P}")).unwrap();
    assert!(preview.candidates.iter().all(|c| msi_points(c).is_none()), "{:?}", preview.candidates.iter().map(|c| &c.id).collect::<Vec<_>>());
    let op = ops::begin(&f.env, "HKCU64:SandboxNotes", false).unwrap();
    assert_eq!(op.msi, None);
    let text = fs::read_to_string(f.env.data_dir.join("operations").join(&op.id).join("manifest.json")).unwrap();
    assert!(!text.contains("\"msi\""), "a manifest of another program is unchanged");
    let exe = portable_dir(&f.env).join("portable.exe");
    let op = ops::begin_forced(&f.env, &exe, "Sandbox Portable", None, None).unwrap();
    assert_eq!(op.msi, None);
}
