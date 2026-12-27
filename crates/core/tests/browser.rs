#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Browser extensions as leftovers (docs/browser-extensions.md), on the sandbox stand-ins of `env.browsers`: no real browser key, policy or profile is
//! ever read or written. The seeded program is Sandbox Notes (`HKCU64:SandboxNotes`); its folder survives the stand-in uninstaller (only the exe goes).
mod common;
use common::Fixture;
use std::fs;
use std::path::Path;
use std::time::Duration;
use uni_core::browser::{self, RootKind, Slot};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::*;
use uni_core::{ops, registry};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";
const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccc";
const OTHER: &str = "dddddddddddddddddddddddddddddddd";
const CHROME_EXT: &str = r"Software\Google\Chrome\Extensions";
const CHROME_HOST: &str = r"Software\Google\Chrome\NativeMessagingHosts";
const EDGE_HOST: &str = r"Software\Microsoft\Edge\NativeMessagingHosts";
const CHROME_LIST: &str = r"Software\Policies\Google\Chrome\ExtensionInstallForcelist";
const EDGE_LIST: &str = r"Software\Policies\Microsoft\Edge\ExtensionInstallForcelist";

/// The runner of CI is elevated, and an elevated process (or the protected store) captures extension ids from machine-wide keys only (HKCU is user-writable);
/// in the sandbox the machine places are HKCU stand-ins, flagged `machine`. So a host key that must name its ids goes into a machine slot when elevated.
fn elevated() -> bool {
    uni_core::elevation::is_elevated()
}

fn host_slot() -> Slot {
    if elevated() { Slot::Hklm64 } else { Slot::Hkcu }
}

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn fixture() -> Fixture {
    let f = Fixture::new();
    seed_browser(&f.env).unwrap();
    f
}

fn root(f: &Fixture, logical: &str, slot: Slot) -> uni_core::browser::Root {
    f.env.browsers.roots.iter().find(|r| r.logical == logical && r.slot == slot).unwrap_or_else(|| panic!("no root {logical} {slot:?}")).clone()
}

fn key(f: &Fixture, logical: &str, slot: Slot, child: &str) -> RegPath {
    let r = root(f, logical, slot).key;
    if child.is_empty() { r } else { r.child(child) }
}

fn put(k: &RegPath, vals: &[(&str, &str)]) {
    let rk = registry::create(k, KEY_ALL_ACCESS).unwrap();
    for (n, v) in vals {
        registry::set_string(&rk, n, v, false).unwrap();
    }
}

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn manifest(ids: &[&str], exe: &str) -> String {
    let o: Vec<String> = ids.iter().map(|i| format!("\"chrome-extension://{i}/\"")).collect();
    format!("{{\"name\":\"x\",\"path\":{exe:?},\"type\":\"stdio\",\"allowed_origins\":[{}]}}", o.join(","))
}

fn flow(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    ops::scan_leftovers(&f.env, &op.id).unwrap()
}

fn cand<'a>(op: &'a Operation, k: &RegPath) -> Option<&'a Candidate> {
    op.plan.as_ref().unwrap().candidates.iter().find(|c| matches!(&c.target, Target::RegKey { key } if key.same(k)))
}

fn cand_value<'a>(op: &'a Operation, k: &RegPath, name: &str) -> Option<&'a Candidate> {
    op.plan.as_ref().unwrap().candidates.iter().find(|c| matches!(&c.target, Target::RegValue { key, name: n } if key.same(k) && n == name))
}

fn blocked_by(c: &Candidate, code: BlockCode) -> bool {
    c.blocks.iter().any(|b| b.code == code)
}

#[test]
fn an_extension_key_pointing_into_the_folder_is_offered_and_ticked_by_d1() {
    let f = fixture();
    let crx = notes_dir(&f.env).join("ext.crx");
    write(&crx, "crx");
    let k = key(&f, CHROME_EXT, Slot::Hklm64, A);
    put(&k, &[("path", &crx.to_string_lossy())]);
    let other = key(&f, CHROME_EXT, Slot::Hklm64, B);
    put(&other, &[("path", &outside_dir(&f.env).join("o.crx").to_string_lossy())]);
    let op = flow(&f);
    let c = cand(&op, &k).expect("offered");
    assert_eq!(c.group, Group::Browser);
    assert!(c.blocks.is_empty(), "{:?}", c.blocks);
    assert!(c.selected, "D1: an unblocked extension key is ticked; the apply of a browser group asks the window's dialog first");
    assert!(c.evidence.iter().any(|e| e.code == EvidenceCode::RefersToInstallDir));
    assert!(cand(&op, &other).is_none(), "a key of another path is not ours");
    // apply and restore
    let before = registry::capture(&k).unwrap();
    let op = ops::apply(&f.env, &op.id, std::slice::from_ref(&c.id)).unwrap();
    assert!(!registry::exists(&k));
    assert!(registry::exists(&other));
    assert_eq!(op.items.iter().find(|i| i.candidate_id == c.id).unwrap().status, ItemStatus::Removed);
    ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(registry::capture(&k).unwrap(), before, "the restore is exact");
}

#[test]
fn a_key_is_tied_by_the_id_a_host_manifest_named_before_the_uninstall() {
    let f = fixture();
    let m = notes_dir(&f.env).join("host.json");
    write(&m, &manifest(&[A, B], "host.exe"));
    put(&key(&f, CHROME_HOST, host_slot(), "com.sandbox.host"), &[("", &m.to_string_lossy())]);
    let a = key(&f, CHROME_EXT, Slot::Hklm64, A);
    put(&a, &[("update_url", "https://clients2.google.com/service/update2/crx")]);
    let stranger = key(&f, CHROME_EXT, Slot::Hklm64, C);
    put(&stranger, &[("update_url", "https://clients2.google.com/service/update2/crx")]);
    let begun = ops::begin(&f.env, NOTES, false).unwrap();
    assert_eq!(begun.ext_ids.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), [A, B]);
    assert!(begun.ext_ids[0].by.ends_with("host.json"), "{:?}", begun.ext_ids);
    let op = ops::run_native(&f.env, &begun.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let c = cand(&op, &a).expect("offered by id");
    assert!(c.evidence.iter().any(|e| e.code == EvidenceCode::RefersToInstallDir && e.detail.contains("host.json")), "{:?}", c.evidence);
    assert!(c.blocks.is_empty() && c.selected, "{c:?}");
    assert!(cand(&op, &stranger).is_none(), "an id nobody named is not ours");
    // the stored op survives a reload with its ids
    assert_eq!(ops::load(&f.env, &op.id).unwrap().ext_ids.len(), 2);
}

#[test]
fn an_install_location_that_is_a_junction_yields_no_extension_ids() {
    let f = fixture();
    // a real folder holding a host manifest, and a program whose InstallLocation is a junction to it
    // the long form of the temp dir: a CI runner's %TEMP% is an 8.3 path (RUNNER~1), which `dir_problem` rejects on its own
    let base = uni_core::paths::canonical(f.second_dir()).unwrap();
    let real = base.join("real");
    write(&real.join("host.json"), &manifest(&[A], "host.exe"));
    let link = base.join("link");
    uni_core::paths::make_junction(&link, &real).unwrap();
    put(&key(&f, CHROME_HOST, host_slot(), "com.sandbox.junction"), &[("", &real.join("host.json").to_string_lossy())]);
    let k = registry::create(&f.env.uninstall_roots[0].child("JunctionApp"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", "Junction App", false).unwrap();
    registry::set_string(&k, "UninstallString", "cmd.exe /c exit 0", false).unwrap();
    registry::set_string(&k, "InstallLocation", &link.to_string_lossy(), false).unwrap();
    let begun = ops::begin(&f.env, "HKCU64:JunctionApp", false).unwrap();
    assert!(begun.ext_ids.is_empty(), "{:?}", begun.ext_ids);
    // the same program with the real folder named directly does capture the id (the test would pass vacuously otherwise)
    registry::set_string(&k, "InstallLocation", &real.to_string_lossy(), false).unwrap();
    let begun = ops::begin(&f.env, "HKCU64:JunctionApp", false).unwrap();
    assert_eq!(begun.ext_ids.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), [A], "{:?}", begun.ext_ids);
}

#[test]
fn another_programs_manifest_outside_the_folder_blocks_the_key() {
    let f = fixture();
    let m = notes_dir(&f.env).join("host.json");
    write(&m, &manifest(&[A], "host.exe"));
    put(&key(&f, CHROME_HOST, host_slot(), "com.sandbox.host"), &[("", &m.to_string_lossy())]);
    let a = key(&f, CHROME_EXT, Slot::Hklm64, A);
    put(&a, &[("update_url", "u")]);
    // an orphan program (no Uninstall entry) in ProgramData names the same id
    let theirs = f.env.folders.named["ProgramData"].join(r"Other Vendor\other.json");
    write(&theirs, &manifest(&[A], "other.exe"));
    put(&key(&f, EDGE_HOST, Slot::Hklm32, "com.othervendor.host"), &[("", &theirs.to_string_lossy())]);
    let op = flow(&f);
    let c = cand(&op, &a).unwrap();
    assert!(blocked_by(c, BlockCode::SharedWithOtherApp), "{:?}", c.blocks);
    assert!(c.blocks.iter().any(|b| b.detail.contains("Other Vendor")));
    // once their manifest is gone nothing claims it
    fs::remove_file(&theirs).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert!(cand(&op, &a).unwrap().blocks.is_empty());
}

#[test]
fn the_same_id_installed_from_another_path_blocks_the_key() {
    let f = fixture();
    let crx = notes_dir(&f.env).join("ext.crx");
    write(&crx, "crx");
    let ours = key(&f, CHROME_EXT, Slot::Hklm64, A);
    put(&ours, &[("path", &crx.to_string_lossy())]);
    let theirs = key(&f, "Software\\Microsoft\\Edge\\Extensions", Slot::Hkcu, A);
    put(&theirs, &[("path", &outside_dir(&f.env).join("e.crx").to_string_lossy())]);
    let op = flow(&f);
    let c = cand(&op, &ours).unwrap();
    assert!(blocked_by(c, BlockCode::SharedWithOtherApp), "{:?}", c.blocks);
    assert!(cand(&op, &theirs).is_none());
}

#[test]
fn a_host_key_whose_manifest_is_gone_is_safe_and_ticked() {
    let f = fixture();
    let m = notes_dir(&f.env).join("host.json");
    write(&m, &manifest(&[A], "host.exe"));
    let h = key(&f, CHROME_HOST, Slot::Hkcu, "com.sandbox.host");
    put(&h, &[("", &m.to_string_lossy())]);
    let h2 = key(&f, CHROME_HOST, Slot::Hklm64, "com.sandbox.host2");
    put(&h2, &[("", &m.to_string_lossy())]);
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    fs::remove_file(&m).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    for k in [&h, &h2] {
        let c = cand(&op, k).unwrap();
        assert_eq!(c.group, Group::Registry);
        assert!(c.blocks.is_empty(), "{:?}", c.blocks);
        assert_eq!((c.tier, c.selected), (Tier::Safe, true), "{c:?}");
        assert!(c.evidence.iter().any(|e| e.code == EvidenceCode::TargetMissing));
    }
}

#[test]
fn a_host_key_with_a_live_manifest_is_review_not_safe() {
    let f = fixture();
    let m = notes_dir(&f.env).join("host.json");
    write(&m, &manifest(&[A], "host.exe"));
    let h = key(&f, CHROME_HOST, Slot::Hkcu, "com.sandbox.host");
    put(&h, &[("", &m.to_string_lossy())]);
    let op = flow(&f);
    let c = cand(&op, &h).unwrap();
    assert!(c.blocks.is_empty() && c.selected && c.tier != Tier::Safe, "a live manifest keeps the key out of Safe, the tick follows D1: {c:?}");
}

#[test]
fn a_host_that_names_another_programs_exe_is_blocked() {
    let f = fixture();
    let m = notes_dir(&f.env).join("host.json");
    write(&m, &manifest(&[A], &suite_dir(&f.env).join("suite.exe").to_string_lossy()));
    let h = key(&f, CHROME_HOST, Slot::Hkcu, "com.sandbox.host");
    put(&h, &[("", &m.to_string_lossy())]);
    let op = flow(&f);
    assert!(blocked_by(cand(&op, &h).unwrap(), BlockCode::SharedWithOtherApp));
}

#[test]
fn windows_own_files_block_a_host() {
    let f = fixture();
    let windows = f.env.folders.windows_dir.join("BrowserCoreSandbox.json");
    let h = key(&f, CHROME_HOST, Slot::Hkcu, "com.sandbox.core");
    put(&h, &[("", &windows.to_string_lossy())]);
    // not tied to the folder either, so it is not offered; the block is judged directly
    let op = flow(&f);
    assert!(cand(&op, &h).is_none());
    let app = op.app.clone();
    let anchors = uni_core::scan::anchors_of(&f.env, &[]);
    let ctx = uni_core::scan::Ctx { env: &f.env, app: &app, launch: None, install_dir: Some(&notes_dir(&f.env)), ref_dir: None, anchors: &anchors, data_volume: uni_core::scan::data_volume(&f.env), msi: None, theirs: Default::default() };
    let e = uni_core::scan::evaluate(&ctx, Group::Registry, &Target::RegKey { key: h });
    assert!(e.blocks.iter().any(|b| b.code == BlockCode::ProtectedPath), "{:?}", e.blocks);
}

#[test]
fn the_exact_depth_only() {
    let f = fixture();
    let t = |k: RegPath| Target::RegKey { key: k };
    let edge = |c: &str| key(&f, r"Software\Microsoft\Edge\Extensions", Slot::Hklm64, c);
    assert!(uni_core::safety::registry_blocks(&f.env, &t(edge(A))).is_empty(), "the Edge extension key itself");
    assert!(!uni_core::safety::registry_blocks(&f.env, &t(edge(A).child("sub"))).is_empty(), "a subkey of it");
    let edge_root = key(&f, r"Software\Microsoft\Edge\Extensions", Slot::Hklm64, "");
    let other = RegPath::new(edge_root.hive, edge_root.view, edge_root.path.replace("Extensions", "Other"));
    assert!(!uni_core::safety::registry_blocks(&f.env, &t(other.child(A))).is_empty(), "another Microsoft key keeps its block");
    assert!(!uni_core::safety::registry_blocks(&f.env, &t(edge("not-an-id"))).is_empty(), "an invalid id");
    let list = key(&f, CHROME_LIST, Slot::Hklm64, "");
    let v = |n: &str| Target::RegValue { key: list.clone(), name: n.into() };
    assert!(matches!(browser::shape_of(&f.env, &v("2")), Some(browser::Shape::Force { .. })));
    assert!(browser::shape_of(&f.env, &v("two")).is_none());
    assert!(browser::shape_of(&f.env, &v("")).is_none());
    let revert = Target::RegRevert { key: list.clone(), name: "2".into(), previous: RegVal { name: "2".into(), kind: 1, data: vec![] } };
    let parent = RegPath::new(list.hive, View::V32, list.path.rsplit_once('\\').unwrap().0);
    let settings = Target::RegValue { key: parent.clone(), name: "ExtensionSettings".into() };
    for target in [v("2"), t(list.clone()), t(list.child("nested")), t(parent.child("ExtensionInstallAllowlist")), t(parent), settings, revert] {
        assert!(uni_core::safety::registry_blocks(&f.env, &target).iter().any(|b| b.code == BlockCode::BrowserPolicy));
    }
    assert!(!uni_core::safety::registry_blocks(&f.env, &v("two")).is_empty(), "a name that is not a number");
    assert!(!uni_core::safety::registry_blocks(&f.env, &v("")).is_empty(), "the default value");
}

#[test]
fn hkcu_is_one_root_and_hklm_has_two_views() {
    let f = fixture();
    let count = |kind: RootKind, slot: Slot| f.env.browsers.roots.iter().filter(|r| r.kind == kind && r.slot == slot && r.logical.ends_with("Google\\Chrome\\Extensions") || r.kind == kind && r.slot == slot && r.logical.ends_with("Google\\Chrome\\NativeMessagingHosts")).count();
    assert_eq!((count(RootKind::Ext, Slot::Hkcu), count(RootKind::Ext, Slot::Hklm64), count(RootKind::Ext, Slot::Hklm32)), (1, 1, 1));
    assert!(f.env.browsers.roots.iter().filter(|r| r.kind == RootKind::Policy).all(|r| r.needs_admin && r.slot != Slot::Hklm32), "every policy root needs rights, 64-bit only");
    assert!(f.env.browsers.roots.iter().filter(|r| r.kind == RootKind::Ext).all(|r| r.needs_admin == r.machine));
    // one key in HKCU is one candidate
    let crx = notes_dir(&f.env).join("ext.crx");
    write(&crx, "crx");
    put(&key(&f, CHROME_EXT, Slot::Hkcu, A), &[("path", &crx.to_string_lossy())]);
    let ties = browser::leftovers(&f.env, &notes_dir(&f.env), &[]);
    assert_eq!(ties.len(), 1, "{ties:?}");
}

#[test]
fn a_machine_path_expands_in_the_system_environment() {
    let f = fixture();
    // SAFETY: a variable name used by this test only; no other thread reads it.
    unsafe { std::env::set_var("UNI_BROWSER_TEST_DIR", notes_dir(&f.env)) };
    let (user, machine) = (key(&f, CHROME_EXT, Slot::Hkcu, A), key(&f, CHROME_EXT, Slot::Hklm64, B));
    for k in [&user, &machine] {
        let rk = registry::create(k, KEY_ALL_ACCESS).unwrap();
        registry::set_string(&rk, "path", r"%UNI_BROWSER_TEST_DIR%\ext.crx", true).unwrap();
    }
    let ties = browser::leftovers(&f.env, &notes_dir(&f.env), &[]);
    assert!(ties.iter().any(|t| t.shape.id() == Some(A)), "a user text expands in the process environment: {ties:?}");
    assert!(ties.iter().all(|t| t.shape.id() != Some(B)), "a machine text does not (the variable is not a system one): {ties:?}");
    // SAFETY: as above.
    unsafe { std::env::remove_var("UNI_BROWSER_TEST_DIR") };
}

#[test]
fn the_capture_of_a_trusted_process_ignores_user_keys() {
    let f = fixture();
    let crx = notes_dir(&f.env).join("ext.crx");
    write(&crx, "crx");
    put(&key(&f, CHROME_EXT, Slot::Hkcu, A), &[("path", &crx.to_string_lossy())]);
    put(&key(&f, CHROME_EXT, Slot::Hklm64, B), &[("path", &crx.to_string_lossy())]);
    let m = notes_dir(&f.env).join("host.json");
    write(&m, &manifest(&[C], "h.exe"));
    put(&key(&f, CHROME_HOST, Slot::Hkcu, "com.user.host"), &[("", &m.to_string_lossy())]);
    let ids = |trusted: bool| browser::capture_ids(&f.env, &notes_dir(&f.env), trusted).into_iter().map(|e| e.id).collect::<Vec<_>>();
    let mut all = ids(false);
    all.sort();
    assert_eq!(all, [A, B, C]);
    assert_eq!(ids(true), [B], "only machine-wide keys count in an elevated process or the protected store");
}

/// The same rule through `ops::begin`, on the protected-store branch (`env.protected`) so it runs unelevated too; elevated it holds for the token alone.
#[test]
fn begin_captures_machine_wide_host_keys_only_when_protected_or_elevated() {
    for protected in [false, true] {
        let mut f = fixture();
        f.env.protected = protected;
        let m = notes_dir(&f.env).join("host.json");
        write(&m, &manifest(&[A], "host.exe"));
        let m2 = notes_dir(&f.env).join("host2.json");
        write(&m2, &manifest(&[B], "host.exe"));
        put(&key(&f, CHROME_HOST, Slot::Hkcu, "com.user.host"), &[("", &m.to_string_lossy())]);
        put(&key(&f, CHROME_HOST, Slot::Hklm64, "com.machine.host"), &[("", &m2.to_string_lossy())]);
        let ids: Vec<String> = ops::begin(&f.env, NOTES, false).unwrap().ext_ids.into_iter().map(|e| e.id).collect();
        if protected || elevated() {
            assert_eq!(ids, [B], "protected {protected}, elevated {}: the HKCU key names nothing", elevated());
        } else {
            assert_eq!(ids, [A, B], "a plain user process reads both");
        }
    }
}

#[test]
fn a_forced_begin_captures_the_picked_folder() {
    let f = fixture();
    let dir = f.second_dir().join("Vendor App");
    let m = dir.join("host.json");
    write(&m, &manifest(&[A], "h.exe"));
    write(&dir.join("app.exe"), "MZ");
    put(&key(&f, CHROME_HOST, Slot::Hklm64, "com.vendor.host"), &[("", &m.to_string_lossy())]);
    // a forced pick must lie in the sandbox
    let inside = outside_dir(&f.env).join("Vendor App");
    fs::create_dir_all(&inside).unwrap();
    write(&inside.join("app.exe"), "MZ");
    let m2 = inside.join("host.json");
    write(&m2, &manifest(&[B], "h.exe"));
    put(&key(&f, CHROME_HOST, Slot::Hklm64, "com.vendor.host2"), &[("", &m2.to_string_lossy())]);
    match uni_core::force::check(&f.env, &inside) {
        Ok(ForceCheck::Ok { .. }) => {
            let op = ops::begin_forced(&f.env, &inside, "Vendor App", None, None).unwrap();
            assert_eq!(op.ext_ids.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), [B]);
        }
        other => panic!("the forced check refused the fixture folder: {other:?}"),
    }
}

#[test]
fn a_trace_created_extension_key_is_tied_and_a_blocked_one_is_never_ticked() {
    // D1: a traced extension key is ticked like any unblocked row; the tie block is the only thing that kept the untraced one out.
    assert!(uni_core::safety::default_selected(Tier::Safe));
    assert!(!uni_core::safety::default_selected(Tier::Blocked));
    let tie = Block { code: BlockCode::OutsideAllowedZone, detail: browser::UNTIED.into(), path: None };
    let traced = [Evidence { code: EvidenceCode::TraceCreated, points: 100, detail: "x".into() }];
    assert!(browser::untie(vec![tie.clone()], &traced).is_empty(), "a traced install ties the key");
    assert_eq!(browser::untie(vec![tie.clone()], &[]).len(), 1);
    let other = Block { code: BlockCode::SharedWithOtherApp, detail: "x".into(), path: None };
    assert_eq!(browser::untie(vec![tie, other], &traced).len(), 1, "only the tie block is lifted");
}

// ---------- policies (S3) ----------

fn forcelist(f: &Fixture, logical: &str, slot: Slot, entries: &[(&str, &str)]) -> RegPath {
    let k = key(f, logical, slot, "");
    put(&k, entries);
    k
}

/// A forcelist value tied to the program by the id its manifest named, judged on a plan made right after the uninstall.
fn policy_flow(f: &Fixture) -> Operation {
    let m = notes_dir(&f.env).join("host.json");
    write(&m, &manifest(&[A], "host.exe"));
    put(&key(f, CHROME_HOST, host_slot(), "com.sandbox.host"), &[("", &m.to_string_lossy())]);
    flow(f)
}

#[test]
fn even_the_last_forcelist_value_is_a_report_through_apply_and_an_explicit_lift() {
    let f = fixture();
    let k = forcelist(&f, CHROME_LIST, Slot::Hklm64, &[("1", &format!("{OTHER};https://x/u.xml")), ("2", &format!("{A};https://x/u.xml"))]);
    let op = policy_flow(&f);
    let c = cand_value(&op, &k, "2").expect("offered");
    assert_eq!(c.group, Group::Policies);
    assert!(!c.selected && !uni_core::safety::can_lift(c), "{c:?}");
    assert!(cand_value(&op, &k, "1").is_none(), "the other id is not ours");
    let before = registry::capture(&k).unwrap();
    let ids = std::slice::from_ref(&c.id);
    let applied = ops::apply_lifting(&f.env, &op.id, op.plan.as_ref().unwrap().created_ms, ids, ids).unwrap();
    assert_eq!(applied.items[0].status, ItemStatus::Blocked);
    assert_eq!(registry::capture(&k).unwrap(), before);
}

#[test]
fn an_older_plan_with_a_selected_policy_is_rechecked_before_writing() {
    let f = fixture();
    let k = forcelist(&f, CHROME_LIST, Slot::Hklm64, &[("1", A)]);
    let mut op = policy_flow(&f);
    let c = op.plan.as_mut().unwrap().candidates.iter_mut().find(|c| c.group == Group::Policies).unwrap();
    c.blocks.clear();
    c.tier = Tier::Safe;
    c.selected = true;
    let id = c.id.clone();
    ops::save(&f.env, &op).unwrap();
    let before = registry::capture(&k).unwrap();
    let op = ops::apply(&f.env, &op.id, &[id]).unwrap();
    assert_eq!(op.items[0].status, ItemStatus::Blocked);
    assert_eq!(registry::capture(&k).unwrap(), before);
}

#[test]
fn legacy_approval_cannot_write_a_missing_policy_during_restore() {
    use ops::restore_check::{Reason, State, routed};

    let f = fixture();
    let key = forcelist(&f, CHROME_LIST, Slot::Hklm64, &[("1", A)]);
    let op = policy_flow(&f);
    let id = cand_value(&op, &key, "1").unwrap().id.clone();
    let mut op = ops::apply(&f.env, &op.id, &[id]).unwrap();
    assert_eq!(op.items[0].status, ItemStatus::Blocked);
    // Simulate an older journal with a manual exception. Only the stand-in registry is touched.
    let val = registry::read_value(&key, "1").unwrap();
    op.items[0].reg_backup = Some(Ident::Value { val });
    op.items[0].status = ItemStatus::Removed;
    op.items[0].unblocked_ms = Some(op.plan.as_ref().unwrap().created_ms);
    registry::delete_value(&key, "1").unwrap();
    ops::save(&f.env, &op).unwrap();
    let before = registry::capture(&key).unwrap();
    let seen = SeenItem { id: op.items[0].candidate_id.clone(), at_ms: op.items[0].at_ms };
    let other = uni_core::store::other_reader(&f.env);
    let check = routed(&f.env, &other, &op.id, false, &[seen], false).unwrap();
    assert_eq!(check.rows.len(), 1);
    assert_eq!((check.rows[0].state, check.rows[0].reason), (State::Unavailable, Reason::Blocked));
    assert_eq!(registry::capture(&key).unwrap(), before);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.items[0].restore, Some(RestoreStatus::Failed));
    assert_eq!(registry::capture(&key).unwrap(), before);
    assert_eq!(restored.items[0].reg_backup, op.items[0].reg_backup);
}

#[test]
fn a_gap_in_the_numbered_list_is_unsupported() {
    let f = fixture();
    let k = forcelist(&f, EDGE_LIST, Slot::Hklm64, &[("1", A), ("2", OTHER)]);
    let op = policy_flow(&f);
    let c = cand_value(&op, &k, "1").unwrap();
    assert!(blocked_by(c, BlockCode::Unsupported) && c.blocks.iter().any(|b| b.detail.contains("numbered list")), "{:?}", c.blocks);
    let k2 = forcelist(&f, CHROME_LIST, Slot::Hklm64, &[("1", OTHER), ("2", A), ("note", "x")]);
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert!(blocked_by(cand_value(&op, &k2, "2").unwrap(), BlockCode::Unsupported), "a non-numbered name in the list");
}

#[test]
fn the_last_value_is_kept_while_another_hives_list_would_take_over() {
    let f = fixture();
    let ours = forcelist(&f, CHROME_LIST, Slot::Hkcu, &[("1", A)]);
    let op = policy_flow(&f);
    assert!(!uni_core::safety::can_lift(cand_value(&op, &ours, "1").unwrap()));
    forcelist(&f, CHROME_LIST, Slot::Hklm64, &[("1", OTHER)]);
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let c = cand_value(&op, &ours, "1").unwrap();
    assert!(c.blocks.iter().any(|b| b.code == BlockCode::Unsupported && b.detail.contains("another list")), "{:?}", c.blocks);
    assert!(!c.selected, "a blocked row is never ticked");
}

#[test]
fn a_value_that_does_not_hold_an_id_is_unsupported() {
    let f = fixture();
    let k = forcelist(&f, CHROME_LIST, Slot::Hklm64, &[("1", "garbage")]);
    // not tied (no id), so not offered at all
    let op = policy_flow(&f);
    assert!(cand_value(&op, &k, "1").is_none());
}

fn managed_case(f: &Fixture, set: impl FnOnce(&uni_core::browser::ManagedPlaces)) -> Operation {
    let k = forcelist(f, CHROME_LIST, Slot::Hklm64, &[("1", A)]);
    set(&f.env.browsers.managed);
    let op = policy_flow(f);
    let c = cand_value(&op, &k, "1").unwrap();
    assert_eq!(c.group, Group::Policies);
    op
}

fn managed_block(op: &Operation, f: &Fixture) -> bool {
    let k = key(f, CHROME_LIST, Slot::Hklm64, "");
    cand_value(op, &k, "1").unwrap().blocks.iter().any(|b| b.code == BlockCode::ProtectedRegistry && b.detail.contains("managed by an organisation"))
}

#[test]
fn a_managed_registration_is_also_read_only_in_the_ordinary_leftover_flow() {
    for late in [false, true] {
        let f = fixture();
        let crx = notes_dir(&f.env).join("ext.crx");
        write(&crx, "crx");
        let k = key(&f, CHROME_EXT, Slot::Hklm64, A);
        put(&k, &[("path", &crx.to_string_lossy())]);
        let join = || put(f.env.browsers.managed.domain.as_ref().unwrap(), &[("Domain", "corp.example")]);
        if !late { join(); }
        let op = flow(&f);
        let c = cand(&op, &k).unwrap();
        if late {
            assert!(c.selected);
            join();
        } else {
            assert!(!c.selected && blocked_by(c, BlockCode::BrowserPolicy) && !uni_core::safety::can_lift(c));
        }
        let before = registry::capture(&k).unwrap();
        let ids = std::slice::from_ref(&c.id);
        let applied = ops::apply_lifting(&f.env, &op.id, op.plan.as_ref().unwrap().created_ms, ids, if late { &[] } else { ids }).unwrap();
        assert_eq!(applied.items[0].status, ItemStatus::Blocked);
        assert_eq!(registry::capture(&k).unwrap(), before);
    }
}

#[test]
fn a_managed_machine_keeps_its_policies() {
    // the Windows authorities with an empty provider: not managed
    let f = fixture();
    let op = managed_case(&f, |m| {
        for (i, p) in ["Deploy Authority", "Cloud Authority", "Local Authority", ""].iter().enumerate() {
            put(&m.enrollments.child(&i.to_string()), &[("ProviderID", p), ("UPN", ""), ("DiscoveryServiceFullURL", "")]);
        }
    });
    assert!(!managed_block(&op, &f), "{:?}", browser::managed(&f.env));
    assert_eq!(browser::managed(&f.env), browser::Managed::No);
    // each fact alone
    type Case = (&'static str, Box<dyn Fn(&uni_core::browser::ManagedPlaces)>);
    let cases: Vec<Case> = vec![
        ("domain", Box::new(|m| put(m.domain.as_ref().unwrap(), &[("Domain", "corp.example")]))),
        ("entra", Box::new(|m| put(&m.aad.child("tenant"), &[("TenantId", "x")]))),
        ("mdm provider", Box::new(|m| put(&m.enrollments.child("9"), &[("ProviderID", "AirWatchMDM")]))),
        ("upn", Box::new(|m| put(&m.enrollments.child("9"), &[("UPN", "a@corp.example")]))),
        ("discovery", Box::new(|m| put(&m.enrollments.child("9"), &[("DiscoveryServiceFullURL", "https://enroll.corp.example/")]))),
        ("chrome token", Box::new(|m| put(&m.tokens[0].0, &[("CloudManagementEnrollmentToken", "tok")]))),
        ("edge token", Box::new(|m| put(&m.tokens[1].0, &[("EdgeManagementEnrollmentToken", "tok")]))),
        ("domain gpo", Box::new(|m| put(&m.gpo_history.child("cse").child("0"), &[("DSPath", "LDAP://CN=x,DC=corp")]))),
    ];
    for (name, set) in cases {
        let f = fixture();
        let op = managed_case(&f, set);
        assert!(managed_block(&op, &f), "{name}: {:?}", browser::managed(&f.env));
    }
    // a local Group Policy object is not management
    let f = fixture();
    let op = managed_case(&f, |m| put(&m.gpo_history.child("cse").child("0"), &[("DSPath", r"C:\Windows\System32\GroupPolicy\Machine")]));
    assert!(!managed_block(&op, &f));
}

fn pol(path: &str) -> Vec<u8> {
    let mut b = b"PReg\x01\x00\x00\x00".to_vec();
    b.extend(format!("[{path};1;").encode_utf16().flat_map(u16::to_le_bytes));
    b
}

#[test]
fn local_group_policy_writes_the_value_back() {
    for place in [r"GroupPolicy\Machine", r"GroupPolicy\User", r"GroupPolicyUsers\S-1-5-21-1\User"] {
        let f = fixture();
        let gp = &f.env.browsers.gp;
        let file = gp.dir.parent().unwrap().join(place).join("Registry.pol");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, pol(CHROME_LIST)).unwrap();
        let op = managed_case(&f, |_| {});
        let k = key(&f, CHROME_LIST, Slot::Hklm64, "");
        let c = cand_value(&op, &k, "1").unwrap();
        assert!(c.blocks.iter().any(|b| b.code == BlockCode::ProtectedRegistry && b.detail.contains("local Group Policy")), "{place}: {:?}", c.blocks);
    }
    // Another key does not add a Group Policy finding. An unreadable file still does (fail closed).
    let f = fixture();
    let gp = &f.env.browsers.gp;
    fs::write(gp.dir.join(r"Machine\Registry.pol"), pol(EDGE_LIST)).unwrap();
    let op = managed_case(&f, |_| {});
    let c = cand_value(&op, &key(&f, CHROME_LIST, Slot::Hklm64, ""), "1").unwrap();
    assert_eq!(c.blocks.iter().map(|b| b.code).collect::<Vec<_>>(), vec![BlockCode::BrowserPolicy]);
    fs::create_dir_all(gp.dir.join(r"User\Registry.pol")).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let c = cand_value(&op, &key(&f, CHROME_LIST, Slot::Hklm64, ""), "1").unwrap();
    assert!(blocked_by(c, BlockCode::Unverifiable), "{:?}", c.blocks);
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The manager (docs/browser-extensions.md)
// ---------------------------------------------------------------------------------------------------------------------------------------------

fn entry<'a>(l: &'a BrowserList, id: &str) -> Option<&'a BrowserEntry> {
    l.entries.iter().find(|e| e.name == id)
}

#[test]
fn the_fixture_ids_are_chromium_ids() {
    for id in [FIXTURE_STORE_EXT, FIXTURE_EXTERNAL_EXT, FIXTURE_COMPONENT_EXT, FIXTURE_UNPACKED_EXT, FIXTURE_EMPTY_KEY] {
        assert!(browser::valid_chromium_id(id), "{id}");
    }
}

#[test]
fn the_list_reads_the_fixture_profiles_and_never_calls_an_unreadable_one_empty() {
    let f = fixture();
    let l = browser::list_with(&f.env, false);
    let chrome = l.browsers.iter().find(|b| b.key == "chrome").expect("chrome found by its StartMenuInternet key and its data folder");
    assert!(chrome.exe.as_deref().is_some_and(|e| e.ends_with("chrome.exe")));
    assert!(!chrome.running);
    let def = chrome.profiles.iter().find(|p| p.dir == "Default").unwrap();
    assert_eq!(def.name, "Person 1");
    assert_eq!(def.unread, None);
    let kinds: Vec<(&str, &str)> = def.extensions.iter().map(|e| (e.id.as_str(), e.kind.as_str())).collect();
    assert!(kinds.contains(&(FIXTURE_STORE_EXT, "store")));
    assert!(kinds.contains(&(FIXTURE_EXTERNAL_EXT, "external")));
    assert!(kinds.contains(&(FIXTURE_UNPACKED_EXT, "unpacked")));
    assert!(!kinds.iter().any(|(id, _)| *id == FIXTURE_COMPONENT_EXT), "a built-in component is not listed");
    assert_eq!(def.extensions.iter().find(|e| e.id == FIXTURE_STORE_EXT).unwrap().name.as_deref(), Some("Store Extension"));
    let work = chrome.profiles.iter().find(|p| p.dir == "Profile 1").unwrap();
    assert_eq!(work.unread.as_deref(), Some("parse"));
    assert!(work.extensions.is_empty());
}

#[test]
fn an_elevated_process_reads_no_profile() {
    let f = fixture();
    let l = browser::list_with(&f.env, true);
    assert!(l.elevated);
    let chrome = l.browsers.iter().find(|b| b.key == "chrome").unwrap();
    assert!(chrome.profiles.is_empty());
    assert_eq!(chrome.unread.as_deref(), Some("elevated"));
    assert!(entry(&l, FIXTURE_EMPTY_KEY).is_some(), "the registry is still read");
}

#[test]
fn a_profile_file_over_the_cap_is_unread() {
    let f = fixture();
    let data = f.env.folders.named.get("LocalAppData").unwrap().join(r"Google\Chrome\User Data");
    let big = fs::File::create(data.join(r"Profile 1\Preferences")).unwrap();
    big.set_len(16 * 1024 * 1024 + 1).unwrap();
    drop(big);
    let l = browser::list_with(&f.env, false);
    let work = l.browsers.iter().find(|b| b.key == "chrome").unwrap().profiles.iter().find(|p| p.dir == "Profile 1").unwrap().clone();
    assert_eq!(work.unread.as_deref(), Some("tooLarge"));
}

#[test]
fn usage_names_the_profile_an_id_is_installed_in() {
    let f = fixture();
    let u = browser::usage(&f.env, &[FIXTURE_STORE_EXT.to_string(), "short".to_string()]);
    if elevated() {
        // an elevated process reads no profile (`an_elevated_process_reads_no_profile` covers the same rule through `list_with`)
        assert!(u.is_empty(), "{u:?}");
        return;
    }
    assert_eq!(u.len(), 1);
    assert_eq!((u[0].browser.as_str(), u[0].profile.as_str()), ("Google Chrome", "Person 1"));
}

#[test]
fn the_empty_key_and_a_broken_key_are_listed_and_deleted_and_restored() {
    let f = fixture();
    let gone = key(&f, CHROME_EXT, Slot::Hklm64, A);
    put(&gone, &[("path", &outside_dir(&f.env).join("gone.crx").to_string_lossy())]);
    let l = browser::list_with(&f.env, false);
    let empty = entry(&l, FIXTURE_EMPTY_KEY).expect("the empty key");
    assert_eq!((empty.kind.as_str(), empty.state.as_str(), empty.deletable, empty.needs_admin), ("ext", "empty", true, false));
    let broken = entry(&l, A).expect("the broken key");
    assert_eq!((broken.state.as_str(), broken.deletable, broken.needs_admin), ("broken", true, true));
    let seen = |e: &BrowserEntry| SeenEntry { id: e.id.clone(), seen: e.seen.clone() };
    let op = ops::begin_browser(&f.env, &[seen(empty), seen(broken)]).unwrap();
    assert!(op.app.id.starts_with("browser:"));
    let plan = op.plan.as_ref().unwrap();
    assert_eq!(plan.candidates.len(), 2);
    assert!(plan.candidates.iter().all(|c| !c.selected && c.blocks.is_empty() && c.group == Group::Browser), "{:?}", plan.candidates);
    let before = (registry::capture(&gone).unwrap(), registry::capture(&key(&f, CHROME_EXT, Slot::Hkcu, FIXTURE_EMPTY_KEY)).unwrap());
    let ids: Vec<String> = plan.candidates.iter().map(|c| c.id.clone()).collect();
    let op = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(op.items.iter().all(|i| i.status == ItemStatus::Removed), "{:?}", op.items);
    assert!(!registry::exists(&gone));
    assert!(!registry::exists(&key(&f, CHROME_EXT, Slot::Hkcu, FIXTURE_EMPTY_KEY)));
    ops::restore(&f.env, &op.id).unwrap();
    assert_eq!((registry::capture(&gone).unwrap(), registry::capture(&key(&f, CHROME_EXT, Slot::Hkcu, FIXTURE_EMPTY_KEY)).unwrap()), before, "the restore is exact");
    // the History row knows what it was
    assert!(ops::history(&f.env).unwrap().iter().any(|h| matches!(h, HistoryEntry::Ok { op } if op.browser)));
}

#[test]
fn a_changed_entry_a_made_up_id_and_a_blocked_entry_are_refused() {
    let f = fixture();
    let l = browser::list_with(&f.env, false);
    let empty = entry(&l, FIXTURE_EMPTY_KEY).unwrap().clone();
    let stale = SeenEntry { id: empty.id.clone(), seen: "0".repeat(64) };
    assert!(ops::begin_browser(&f.env, &[stale]).unwrap_err().0.contains(browser::BROWSER_CHANGED));
    let made_up = SeenEntry { id: "key:hkcu64:software\\google\\chrome\\extensions\\bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(), seen: empty.seen.clone() };
    assert!(ops::begin_browser(&f.env, &[made_up]).is_err());
    let twice = SeenEntry { id: empty.id.clone(), seen: empty.seen.clone() };
    assert!(ops::begin_browser(&f.env, &[twice.clone(), twice]).is_err(), "the same entry twice");
    assert!(ops::begin_browser(&f.env, &[]).is_err());
    // a managed machine keeps its policies: the value is listed, blocked and refused
    let list = forcelist(&f, CHROME_LIST, Slot::Hklm64, &[("1", &format!("{B};https://u"))]);
    let m = f.env.browsers.managed.domain.clone().unwrap();
    registry::set_string(&registry::create(&m, KEY_ALL_ACCESS).unwrap(), "Domain", "corp.example", false).unwrap();
    let l = browser::list_with(&f.env, false);
    let v = l.entries.iter().find(|e| e.kind == "force" && e.name == "1").expect("the forcelist value");
    assert!(!v.deletable && !v.blocks.is_empty(), "{:?}", v.blocks);
    let _ = list;
    let err = ops::begin_browser(&f.env, &[SeenEntry { id: v.id.clone(), seen: v.seen.clone() }]).unwrap_err();
    assert!(err.0.contains(browser::BROWSER_REFUSED), "{}", err.0);
}

#[test]
fn a_key_of_another_programs_folder_is_a_manager_entry_with_its_owner() {
    let f = fixture();
    let crx = notes_dir(&f.env).join("ext.crx");
    write(&crx, "crx");
    put(&key(&f, CHROME_EXT, Slot::Hkcu, A), &[("path", &crx.to_string_lossy())]);
    let l = browser::list_with(&f.env, false);
    let e = entry(&l, A).unwrap();
    assert_eq!(e.state, "ok");
    assert!(e.deletable, "the manager is the user's own choice: the program ties do not apply: {:?}", e.blocks);
    assert!(e.owner.as_deref().is_some_and(|o| o.contains("Notes")), "{:?}", e.owner);
}

#[test]
fn the_page_launch_is_checked_against_the_list_and_never_starts_a_browser_in_a_test() {
    let f = fixture();
    let l = browser::page_launch(&f.env, "chrome", "Default", FIXTURE_STORE_EXT).unwrap();
    assert!(l.exe.ends_with("chrome.exe"));
    assert_eq!(l.args, vec!["--profile-directory=Default".to_string(), "--".to_string(), format!("chrome://extensions/?id={FIXTURE_STORE_EXT}")]);
    for (b, p, id) in [("chrome", "Nope", FIXTURE_STORE_EXT), ("chrome", "-Default", FIXTURE_STORE_EXT), ("chrome", "Default", "not an id"), ("opera", "Default", FIXTURE_STORE_EXT), ("chrome", "..", FIXTURE_STORE_EXT)] {
        let e = browser::page_launch(&f.env, b, p, id).unwrap_err();
        assert!(e.0.contains(browser::BROWSER_REFUSED), "{b} {p} {id}: {}", e.0);
    }
    if elevated() {
        // an elevated process never starts a browser (it would run with administrator rights), and nothing is written to the launch file
        assert_eq!(browser::launch(&f.env, &l).unwrap_err().0, browser::BROWSER_ELEVATED);
        assert!(!f.env.browsers.launched.clone().unwrap().exists());
        return;
    }
    browser::launch(&f.env, &l).unwrap();
    let text = fs::read_to_string(f.env.browsers.launched.clone().unwrap()).unwrap();
    assert!(text.contains("--profile-directory=Default") && text.contains(FIXTURE_STORE_EXT), "{text}");
}

#[test]
fn policy_roots_exist_in_the_64_bit_view_and_hkcu_only() {
    // HKLM\SOFTWARE\Policies is shared between the views: a 32-bit policy root would list every value twice (lab run 20261211-210838)
    let f = fixture();
    let pol: Vec<_> = f.env.browsers.roots.iter().filter(|r| r.kind == RootKind::Policy).collect();
    assert!(!pol.is_empty() && pol.iter().all(|r| r.slot != Slot::Hklm32));
}
