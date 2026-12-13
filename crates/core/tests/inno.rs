#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Inno Setup log evidence (docs/inno.md, roadmap 7): the manifest `ops::begin` reads from `unins000.dat`, the candidates it gives and the rules around
//! them, on the fixture sandbox. No uninstaller is started: the uninstall is faked and reported with `ops::record_native`. The tier of a log comes from its
//! DACL, which each test sets with `icacls` on its own temp file (the administrator-only tier cannot be built without administrator rights: the pure table
//! in `inno.rs` and `real_system_inno_counts` cover it).
mod common;
use common::Fixture;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use uni_core::inno::test_log::{self as tl};
use uni_core::model::*;
use uni_core::sandbox::*;
use uni_core::{elevation, ops, paths, registry, shortcuts};
use winreg::enums::KEY_ALL_ACCESS;

const T_DIRS: u16 = 0x81;
const T_FILE: u16 = 0x82;

#[derive(Clone, Copy, PartialEq)]
enum Who {
    /// The current user and the system: the user tier.
    User,
    /// Plus Everyone: modify: the third tier.
    Everyone,
}

fn put(p: &Path, content: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn icacls(p: &Path, who: Who) {
    let me = format!("*{}:F", elevation::user_sid().unwrap());
    let mut c = Command::new("icacls");
    c.arg(p).args(["/inheritance:r", "/grant:r", "*S-1-5-18:F", &me]);
    if who == Who::Everyone {
        c.args(["/grant:r", "*S-1-1-0:M"]);
    }
    assert!(c.output().unwrap().status.success(), "icacls");
}

fn file(p: &Path, flags: u32) -> Vec<u8> {
    tl::record(T_FILE, flags, &[&p.to_string_lossy(), "", "", "", ""])
}
fn dir(p: &Path, flags: u32) -> Vec<u8> {
    tl::record(T_DIRS, flags, &[&p.to_string_lossy()])
}

struct Prog {
    /// The id `ops::begin` takes.
    id: String,
    root: PathBuf,
    key: RegPath,
}

/// What an Inno program looks like to the scan: `<root>\unins000.exe` and `.dat`, an Uninstall key `<app_id>_is1` with `InstallLocation` and the
/// uninstall command. `records` follow the `StartInstall` record the helper writes (user and `{app}`); `app_in_log` and `user` may be changed to break it.
struct Spec<'a> {
    display: &'a str,
    publisher: &'a str,
    app_id: &'a str,
    key_app_id: &'a str,
    app_in_log: Option<PathBuf>,
    user: Option<String>,
    who: Who,
}

fn spec<'a>(display: &'a str, publisher: &'a str, app_id: &'a str) -> Spec<'a> {
    Spec { display, publisher, app_id, key_app_id: app_id, app_in_log: None, user: None, who: Who::User }
}

fn install(f: &Fixture, s: &Spec, records: &[Vec<u8>]) -> Prog {
    let root = pf(&f.env).join(s.display);
    put(&root.join("unins000.exe"), b"MZ");
    put(&root.join("app.exe"), b"MZ");
    let user = s.user.clone().unwrap_or_else(|| elevation::user_name().unwrap());
    let app = s.app_in_log.clone().unwrap_or_else(|| root.clone());
    let all: Vec<Vec<u8>> = std::iter::once(tl::start(&user, &app.to_string_lossy())).chain(records.iter().cloned()).collect();
    let log = root.join("unins000.dat");
    fs::write(&log, tl::log(s.app_id, true, &all, 300)).unwrap();
    icacls(&log, s.who);
    let key = f.env.uninstall_roots[0].child(&format!("{}_is1", s.key_app_id));
    let set = |n: &str, v: &str| registry::set_string(&registry::create(&key, KEY_ALL_ACCESS).unwrap(), n, v, false).unwrap();
    set("DisplayName", s.display);
    set("Publisher", s.publisher);
    set("InstallLocation", &format!("{}\\", root.display()));
    set("UninstallString", &format!("\"{}\"", root.join("unins000.exe").display())); // parsed only: it is never started
    Prog { id: format!("HKCU64:{}_is1", s.key_app_id), root, key }
}

/// What a clean uninstall does: the program's own files and its Uninstall key go, then the run is reported as the GUI does.
fn uninstall(f: &Fixture, p: &Prog, op: &Operation) {
    fs::remove_dir_all(&p.root).unwrap();
    registry::delete_key(&p.key).unwrap();
    ops::record_native(&f.env, &op.id, NativeRun { exit_code: Some(0), ..Default::default() }).unwrap();
}

fn norms(v: &[PathBuf]) -> BTreeSet<String> {
    v.iter().map(|p| paths::norm(p)).collect()
}

fn manifest(op: &Operation) -> BTreeSet<String> {
    op.inno.as_ref().map(|m| norms(&m.paths)).unwrap_or_default()
}

fn id(path: &Path) -> String {
    format!("path:{}", paths::norm(path))
}

fn plan(op: &Operation) -> &Plan {
    op.plan.as_ref().unwrap()
}

fn has(op: &Operation, path: &Path) -> bool {
    plan(op).candidates.iter().any(|c| c.id == id(path))
}

fn cand<'a>(op: &'a Operation, path: &Path) -> &'a Candidate {
    plan(op).candidates.iter().find(|c| c.id == id(path)).unwrap_or_else(|| panic!("no candidate {}: {:?}", id(path), plan(op).candidates.iter().map(|c| &c.id).collect::<Vec<_>>()))
}

fn inno_points(c: &Candidate) -> Option<i32> {
    c.evidence.iter().find(|e| e.code == EvidenceCode::InnoLog).map(|e| e.points)
}

#[test]
fn capture_keeps_the_users_outside_paths() {
    let f = Fixture::new();
    let (rm, pd) = (roaming(&f.env), f.env.folders.app_data[3].clone());
    let (pf, outside) = (pf(&f.env), outside_dir(&f.env));
    let app = pf.join("Acme Tool");
    let keep = [rm.join(r"com.acme.tool\layouts\a.json"), rm.join(r"Acme Tool Data\user.cfg"), rm.join("Zeta Cache")];
    let p = install(
        &f,
        &spec("Acme Tool", "Acme Software GmbH", "com.acme.tool"),
        &[
            file(&app.join("in.dll"), 0),                                // inside the program's folder
            file(&keep[0], 0),
            file(&keep[1], 0x800),                                       // Is64Bit is allowed
            dir(&keep[2], 0x2),
            file(&pd.join(r"Acme Runtime\seed.dat"), 0),                 // machine path: not the user tier
            file(&outside.join("o.dat"), 0),
            file(&rm.join(r"Wild\*.pyc"), 0),                            // a wildcard
            file(&rm.join(r"Tilde~1\x.dat"), 0),                         // 8.3 spelling
            file(&rm.join(r"Flagged\f.dat"), 0x1),                       // ExistedBeforeInstall
            file(&rm.join(r"Shared\s.dll"), 0x8),                        // SharedFile
            file(&rm.join(r"Mixed\m.dat"), 0),
            file(&rm.join(r"Mixed\m.dat"), 0x1),                         // one clean and one flagged record of the same path
            tl::record(0x86, 0, &["HKCU", r"Software\Acme"]),            // registry records are never evidence
        ],
    );
    let op = ops::begin(&f.env, &p.id, false).unwrap();
    let m = op.inno.as_ref().expect("a manifest for an Inno uninstaller");
    assert_eq!(m.app_id, "com.acme.tool");
    assert_eq!(norms(&m.paths), norms(&keep), "only the user's clean paths outside the folder");
    assert_eq!(ops::load(&f.env, &op.id).unwrap().inno.unwrap(), *m, "stored");
}

#[test]
fn binding_and_install_records() {
    let f = Fixture::new();
    let rm = roaming(&f.env);
    let one = [file(&rm.join(r"com.acme.tool\a.json"), 0)];
    let ok = |s: &Spec, recs: &[Vec<u8>]| {
        let p = install(&f, s, recs);
        let op = ops::begin(&f.env, &p.id, false).unwrap();
        (p, op)
    };
    // the control: everything right
    let (_, op) = ok(&spec("Acme Tool", "Acme", "com.acme.tool"), &one);
    assert_eq!(manifest(&op).len(), 1);
    // each break gives no manifest and an operation exactly as before this stage
    let cases: Vec<(&str, Spec, Vec<Vec<u8>>)> = vec![
        ("wrong AppId: the key is another program's", Spec { key_app_id: "com.other", ..spec("Beta One", "Beta", "com.acme.tool") }, one.to_vec()),
        ("a different {app}", Spec { app_in_log: Some(pf(&f.env).join("Elsewhere")), ..spec("Beta Two", "Beta", "com.beta.two") }, one.to_vec()),
        ("another account's install", Spec { user: Some("not-me-at-all".into()), ..spec("Beta Three", "Beta", "com.beta.three") }, one.to_vec()),
        ("the third tier with nothing name-bound", Spec { who: Who::Everyone, ..spec("Beta Four", "Beta", "com.beta.four") }, one.to_vec()),
    ];
    for (name, s, recs) in cases {
        let (_, op) = ok(&s, &recs);
        assert!(op.inno.is_none(), "{name}");
    }
    // a bad checksum, a log that is not a log, no log
    let p = install(&f, &spec("Beta Five", "Beta", "com.beta.five"), &one);
    let mut bytes = fs::read(p.root.join("unins000.dat")).unwrap();
    let n = bytes.len();
    bytes[n - 5] ^= 1;
    fs::write(p.root.join("unins000.dat"), &bytes).unwrap();
    assert!(ops::begin(&f.env, &p.id, false).unwrap().inno.is_none(), "bad block checksum");
    let p = install(&f, &spec("Beta Six", "Beta", "com.beta.six"), &one);
    fs::remove_file(p.root.join("unins000.dat")).unwrap();
    assert!(ops::begin(&f.env, &p.id, false).unwrap().inno.is_none(), "no log");
    // a hard link to another program's log: the log has two links
    let p = install(&f, &spec("Beta Seven", "Beta", "com.beta.seven"), &one);
    fs::hard_link(p.root.join("unins000.dat"), f.second_dir().join("linked.dat")).unwrap();
    assert!(ops::begin(&f.env, &p.id, false).unwrap().inno.is_none(), "hard link");
    // a symbolic link as the log (needs the privilege or developer mode: skipped without it)
    let p = install(&f, &spec("Beta Eight", "Beta", "com.beta.eight"), &one);
    let real = f.second_dir().join("real.dat");
    fs::rename(p.root.join("unins000.dat"), &real).unwrap();
    if std::os::windows::fs::symlink_file(&real, p.root.join("unins000.dat")).is_ok() {
        assert!(ops::begin(&f.env, &p.id, false).unwrap().inno.is_none(), "symbolic link");
    }
    // a preview reads nothing and keeps nothing
    let p = install(&f, &spec("Beta Nine", "Beta", "com.beta.nine"), &one);
    let before = ops::history(&f.env).unwrap().len();
    ops::preview(&f.env, &p.id).unwrap();
    assert_eq!(ops::history(&f.env).unwrap().len(), before);
}

#[test]
fn leftovers_from_the_log() {
    let f = Fixture::new();
    let (rm, sm, outside) = (roaming(&f.env), start_menu(&f.env), outside_dir(&f.env));
    let app = pf(&f.env).join("Acme Tool");
    let (appid, plain, own_lnk, other_lnk) = (rm.join("com.acme.tool"), rm.join("Zeta Cache"), sm.join("Acme Tool.lnk"), sm.join("Acme Tool Other Edition.lnk"));
    let (publisher, holder) = (rm.join("Acme Software"), rm.join("Holder"));
    let other_exe = outside.join("other-edition.exe");
    let p = install(
        &f,
        &spec("Acme Tool", "Acme Software GmbH", "com.acme.tool"),
        &[dir(&appid, 0x2), file(&appid.join("a.json"), 0), dir(&plain, 0x2), file(&own_lnk, 0), file(&other_lnk, 0), dir(&publisher, 0x2), dir(&holder, 0x2)],
    );
    put(&other_exe, b"MZ");
    put(&appid.join("a.json"), b"x");
    put(&appid.join("unlisted.cfg"), b"x");
    put(&plain.join("c.bin"), b"x");
    shortcuts::create(&own_lnk, &app.join("app.exe")).unwrap();
    shortcuts::create(&other_lnk, &other_exe).unwrap();
    put(&publisher.join("v.cfg"), b"x");
    // the folder holds the program's icon, which section B offers: a vendor folder must not swallow it
    put(&holder.join("icon.ico"), b"x");
    registry::set_string(&registry::create(&p.key, KEY_ALL_ACCESS).unwrap(), "DisplayIcon", &holder.join("icon.ico").to_string_lossy(), false).unwrap();
    let op = ops::begin(&f.env, &p.id, false).unwrap();
    assert!(op.inno.is_some());
    uninstall(&f, &p, &op);
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();

    let c = cand(&op, &appid);
    assert_eq!((inno_points(c), c.tier, c.selected, c.blocks.is_empty()), (Some(50), Tier::Review, true, true), "AppId-named folder: {:?} {:?}", c.evidence, c.blocks);
    let c = cand(&op, &plain);
    assert_eq!((inno_points(c), c.tier, c.selected), (Some(35), Tier::Weak, true), "{:?} {:?}", c.evidence, c.blocks);
    let c = cand(&op, &own_lnk);
    // section C already found it (Safe); the log only tops up, so it adds nothing
    assert_eq!((inno_points(c), c.group), (Some(0), Group::Shortcuts), "the program's own shortcut: {:?}", c.evidence);
    for (p, why) in [(&other_lnk, "a shortcut of another edition (its target exists elsewhere)"), (&publisher, "a folder named like the publisher"), (&holder, "a folder that holds another candidate")] {
        assert!(!cand_inno(&op, p), "{why}");
    }
    assert!(plan(&op).candidates.iter().all(|c| c.tier != Tier::Safe || c.evidence.iter().any(|e| e.code != EvidenceCode::InnoLog && e.points > 0)), "the log alone never makes a row Safe (D1 ticks Review and Weak rows too)");
    assert!(other_exe.exists());
}

fn cand_inno(op: &Operation, p: &Path) -> bool {
    plan(op).candidates.iter().any(|c| c.id == id(p) && inno_points(c).is_some())
}

/// Critic item 1: an outer vendor folder created by the first product must not swallow a second product's data.
#[test]
fn vendor_chain_offers_the_inner_folder() {
    let f = Fixture::new();
    let rm = roaming(&f.env);
    let (outer, inner, other) = (rm.join("LabV"), rm.join(r"LabV\Keep"), rm.join(r"LabV\Other"));
    let p = install(&f, &spec("Acme Tool", "Acme Software GmbH", "com.acme.tool"), &[dir(&outer, 0x2), dir(&inner, 0x2)]);
    put(&inner.join("k.dat"), b"x");
    put(&other.join("other.cfg"), b"second product");
    let op = ops::begin(&f.env, &p.id, false).unwrap();
    uninstall(&f, &p, &op);
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert!(!has(&op, &outer), "the vendor folder is not offered");
    let c = cand(&op, &inner);
    assert_eq!((inno_points(c), c.tier), (Some(35), Tier::Weak), "{:?} {:?}", c.evidence, c.blocks);
    ops::apply(&f.env, &op.id, &[id(&inner)]).unwrap();
    assert!(!inner.exists() && other.join("other.cfg").exists(), "the second product's data is untouched");
    // a chain whose outer folder is named like the program is offered whole
    let f = Fixture::new();
    let rm = roaming(&f.env);
    let (outer, inner) = (rm.join("com.acme.tool"), rm.join(r"com.acme.tool\layouts"));
    let p = install(&f, &spec("Acme Tool", "Acme Software GmbH", "com.acme.tool"), &[dir(&outer, 0x2), dir(&inner, 0x2)]);
    put(&inner.join("l.json"), b"x");
    let op = ops::begin(&f.env, &p.id, false).unwrap();
    uninstall(&f, &p, &op);
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert_eq!(inno_points(cand(&op, &outer)), Some(50));
    assert!(!has(&op, &inner), "nested in the offered outer folder");
}

/// Option D: a log other accounts can write counts only for a folder directly in the user's AppData roots, named like the program or its AppId.
#[test]
fn third_tier_is_name_bound() {
    let f = Fixture::new();
    let (rm, local) = (roaming(&f.env), f.env.folders.app_data[1].clone());
    let want = [rm.join("com.acme.tool"), local.join("Acme Tool")];
    let p = install(
        &f,
        &Spec { who: Who::Everyone, ..spec("Acme Tool", "Acme Software GmbH", "com.acme.tool") },
        &[dir(&want[0], 0x2), dir(&rm.join("Other"), 0x2), file(&rm.join(r"Other\x.dat"), 0), dir(&want[1], 0x2), dir(&local.join(r"Acme Tool\sub"), 0x2), dir(&rm.join("Plain"), 0x2)],
    );
    let op = ops::begin(&f.env, &p.id, false).unwrap();
    assert_eq!(manifest(&op), norms(&want));
}

#[test]
fn hard_blocks_still_win() {
    let f = Fixture::new();
    let rm = roaming(&f.env);
    let (shared, mine) = (rm.join("Shared Thing"), rm.join("Mine Cache"));
    let p = install(&f, &spec("Acme Tool", "Acme", "com.acme.tool"), &[dir(&shared, 0x2), dir(&mine, 0x2)]);
    put(&shared.join("s.dat"), b"x");
    put(&mine.join("m.dat"), b"x");
    // another listed program installs into the first folder
    let other = f.env.uninstall_roots[0].child("OtherProg");
    let reg = |k: &RegPath, n: &str, v: &str| registry::set_string(&registry::create(k, KEY_ALL_ACCESS).unwrap(), n, v, false).unwrap();
    reg(&other, "DisplayName", "Other Prog");
    reg(&other, "InstallLocation", &shared.to_string_lossy());
    reg(&other, "UninstallString", r"C:\nowhere\u.exe");
    let op = ops::begin(&f.env, &p.id, false).unwrap();
    uninstall(&f, &p, &op);
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let c = cand(&op, &shared);
    assert_eq!(c.tier, Tier::Blocked, "{:?}", c.blocks);
    assert!(c.blocks.iter().any(|b| b.code == BlockCode::SharedWithOtherApp), "{:?}", c.blocks);
    assert_eq!(cand(&op, &mine).tier, Tier::Weak);
    // a program takes the offered folder as its own between the scan and the apply: the item is refused
    let late = f.env.uninstall_roots[0].child("LateProg");
    reg(&late, "DisplayName", "Late Prog");
    reg(&late, "InstallLocation", &mine.to_string_lossy());
    reg(&late, "UninstallString", r"C:\nowhere\u.exe");
    let done = ops::apply(&f.env, &op.id, &[id(&mine)]).unwrap();
    let item = done.items.iter().find(|i| i.candidate_id == id(&mine)).unwrap();
    assert_eq!(item.status, ItemStatus::Blocked, "{:?}", item.detail);
    assert!(mine.exists());
}

#[test]
fn round_trip_and_restore() {
    let f = Fixture::new();
    let rm = roaming(&f.env);
    let folder = rm.join("com.acme.tool");
    let p = install(&f, &spec("Acme Tool", "Acme", "com.acme.tool"), &[dir(&folder, 0x2), file(&folder.join("a.json"), 0)]);
    put(&folder.join("a.json"), b"layout");
    put(&folder.join(r"sub\b.json"), b"more");
    let op = ops::begin(&f.env, &p.id, false).unwrap();
    uninstall(&f, &p, &op);
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let applied = ops::apply(&f.env, &op.id, &[id(&folder)]).unwrap();
    assert!(!folder.exists(), "{:#?}", applied.items);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert!(restored.items.iter().filter(|i| i.quarantine.is_some()).all(|i| i.restore == Some(RestoreStatus::Restored)), "{:#?}", restored.items);
    assert_eq!(fs::read(folder.join("a.json")).unwrap(), b"layout");
    assert_eq!(fs::read(folder.join(r"sub\b.json")).unwrap(), b"more");
}

/// The log a real Inno Setup 6 wrote in the lab guest (`inno-keep`, installed twice; only sandbox names inside): the Rust parser reads what Inno wrote.
/// (`inno-log.dat` of the lab run 20261212-064001, copied as it is: 24 records, two `StartInstall`, the shared file logged in both.)
#[test]
fn real_inno_log_from_the_lab() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/inno/labinnokeep.dat");
    let b = fs::read(&p).unwrap();
    let (mut starts, mut files, mut dirs) = (0, 0, 0);
    let h = uni_core::inno::read_log(&b[..], b.len() as u64, std::time::Instant::now() + std::time::Duration::from_secs(5), |kind, _, _| match kind {
        0x10 => starts += 1,
        0x82 => files += 1,
        _ => dirs += 1,
    })
    .unwrap();
    assert_eq!(h.app_id, "com.labvendor.innokeep");
    assert_eq!(starts, 2, "installed twice");
    assert_eq!((files, dirs), (6, 10), "the records the guest's Inno Setup wrote (0x82 and 0x81 counts)");
}
