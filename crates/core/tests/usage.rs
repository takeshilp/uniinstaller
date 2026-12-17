#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Usage traces (docs/usage-traces.md): values of MuiCache, the Compatibility Assistant store, Layers and UserAssist that name a removed file of the
//! program. Fixtures write the sandbox places of `env`; the uninstaller of Sandbox Notes deletes `Sandbox Notes.exe`.
mod common;
use common::Fixture;
use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uni_core::env::Env;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::*;
use uni_core::usage::rot13;
use uni_core::{ops, registry};
use winreg::RegValue;
use winreg::enums::{KEY_ALL_ACCESS, RegType};

const NOTES: &str = "HKCU64:SandboxNotes";
const GUID: &str = "{a77f5d77-2e2b-44c3-a6a2-aba601054a51}";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn flow(env: &Env, app: &str) -> Operation {
    let op = ops::begin(env, app, false).unwrap();
    let op = ops::run_native(env, &op.id, &opts()).unwrap();
    ops::scan_leftovers(env, &op.id).unwrap()
}

fn traces(op: &Operation) -> Vec<&Candidate> {
    op.plan.as_ref().unwrap().candidates.iter().filter(|c| c.group == Group::Traces).collect()
}

fn gone_exe(env: &Env) -> PathBuf {
    notes_dir(env).join("Sandbox Notes.exe")
}

fn count_key(env: &Env) -> RegPath {
    env.user_assist.child(GUID).child("Count")
}

fn binary(key: &RegPath, name: &str) {
    let k = registry::create(key, KEY_ALL_ACCESS).unwrap();
    k.set_raw_value(name, &RegValue { bytes: Cow::Owned(vec![1, 2, 3, 4]), vtype: RegType::REG_BINARY }).unwrap();
}

fn text(key: &RegPath, name: &str, v: &str) {
    registry::set_string(&registry::create(key, KEY_ALL_ACCESS).unwrap(), name, v, false).unwrap();
}

/// MuiCache 2, Compatibility Assistant 1, Layers 1, UserAssist 1 for `exe`.
fn seed(env: &Env, exe: &Path) {
    let e = exe.to_string_lossy();
    text(&env.mui_cache, &format!("{e}.FriendlyAppName"), "Sandbox Notes");
    text(&env.mui_cache, &format!("{e}.ApplicationCompany"), "Sandbox Soft");
    binary(&env.app_compat[1], &e);
    text(&env.app_compat[0], &e, "~ RUNASADMIN");
    binary(&count_key(env), &rot13(&e));
}

fn vid(key: &RegPath, name: &str) -> String {
    ops::target_key(&Target::RegValue { key: key.clone(), name: name.to_string() })
}

#[test]
fn traces_of_a_removed_exe_are_offered() {
    let f = Fixture::new();
    seed(&f.env, &gone_exe(&f.env));
    // control values that must stay: another program's file, and a name that is no path
    text(&f.env.mui_cache, r"C:\Other\other.exe.FriendlyAppName", "Other");
    text(&f.env.mui_cache, "LangID", "x");
    let op = flow(&f.env, NOTES);
    let t = traces(&op);
    assert_eq!(t.len(), 5, "{:?}", t.iter().map(|c| &c.id).collect::<Vec<_>>());
    for c in t {
        assert!(c.selected && c.blocks.is_empty(), "{c:?}");
        assert!(matches!(&c.target, Target::RegValue { .. }) && matches!(&c.ident, Ident::Value { .. }), "{c:?}");
    }
}

#[test]
fn known_folder_name_is_resolved() {
    let f = Fixture::new();
    let local = f.env.folders.named["LocalAppData"].clone();
    // {LocalAppData}\Programs\Sandbox Notes\Sandbox Notes.exe is the confirmed folder's exe
    binary(&count_key(&f.env), &rot13(r"{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}\Programs\Sandbox Notes\Sandbox Notes.exe"));
    assert_eq!(local.join(r"Programs\Sandbox Notes\Sandbox Notes.exe"), gone_exe(&f.env));
    let op = flow(&f.env, NOTES);
    assert_eq!(traces(&op).len(), 1);
}

#[test]
fn unknown_guid_is_ignored() {
    let f = Fixture::new();
    binary(&count_key(&f.env), &rot13(r"{12345678-0000-0000-0000-000000000000}\Programs\Sandbox Notes\Sandbox Notes.exe"));
    binary(&count_key(&f.env), &rot13("com.sandbox.notes"));
    let op = flow(&f.env, NOTES);
    assert!(traces(&op).is_empty());
}

#[test]
fn exact_path_only() {
    let f = Fixture::new();
    let d = notes_dir(&f.env);
    let d2 = PathBuf::from(format!("{}2", d.display()));
    text(&f.env.mui_cache, &format!("{}.bak", d.join("app.exe").display()), "x"); // no known suffix
    text(&f.env.mui_cache, &format!("{}.FriendlyAppName", d2.join("app.exe").display()), "x"); // a sibling folder with the same prefix
    text(&f.env.mui_cache, &format!("{}.FriendlyAppName", f.env.folders.named["Downloads"].join("Install App.exe").display()), "x");
    binary(&f.env.app_compat[1], &d.to_string_lossy()); // the folder itself
    let op = flow(&f.env, NOTES);
    assert!(traces(&op).is_empty(), "{:?}", traces(&op).iter().map(|c| &c.id).collect::<Vec<_>>());
}

#[test]
fn preview_before_uninstall_offers_none() {
    let f = Fixture::new();
    seed(&f.env, &gone_exe(&f.env));
    let p = ops::preview(&f.env, NOTES).unwrap();
    assert!(p.candidates.iter().all(|c| c.group != Group::Traces), "the exe is still there");
}

#[test]
fn present_exe_blocks() {
    let f = Fixture::new();
    seed(&f.env, &gone_exe(&f.env));
    let op = flow(&f.env, NOTES);
    fs::write(gone_exe(&f.env), b"MZ back").unwrap();
    let ids: Vec<String> = traces(&op).iter().map(|c| c.id.clone()).collect();
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert_eq!(applied.items.len(), 5);
    for i in &applied.items {
        assert_eq!(i.status, ItemStatus::Blocked, "{i:?}");
        assert!(i.detail.as_deref().unwrap().starts_with("AppStillInstalled"), "{i:?}");
    }
    assert!(registry::read_value(&f.env.mui_cache, &format!("{}.FriendlyAppName", gone_exe(&f.env).display())).is_ok());
}

#[test]
fn nested_program_is_not_ours() {
    let f = Fixture::new();
    let sd = suite_dir(&f.env);
    let tool = sd.join(r"Shared Tool\tool.exe");
    fs::remove_file(&tool).unwrap();
    text(&f.env.mui_cache, &format!("{}.FriendlyAppName", tool.display()), "Shared Tool");
    let op = flow(&f.env, "HKCU64:SandboxSuite");
    let t = traces(&op);
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].blocks.iter().map(|b| b.code).collect::<Vec<_>>(), [BlockCode::SharedWithOtherApp], "{:?}", t[0].blocks);
}

#[test]
fn traces_apply_and_restore_roundtrip() {
    let f = Fixture::new();
    seed(&f.env, &gone_exe(&f.env));
    let before = [&f.env.mui_cache, &f.env.app_compat[0], &f.env.app_compat[1], &count_key(&f.env)].map(|k| registry::capture(k).unwrap());
    let op = flow(&f.env, NOTES);
    let ids: Vec<String> = traces(&op).iter().map(|c| c.id.clone()).collect();
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(applied.items.iter().filter(|i| ids.contains(&i.candidate_id)).all(|i| i.status == ItemStatus::Removed), "{:?}", applied.items);
    assert!(registry::read_value(&f.env.app_compat[1], &gone_exe(&f.env).to_string_lossy()).is_err());
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert!(restored.items.iter().filter(|i| ids.contains(&i.candidate_id)).all(|i| i.restore == Some(RestoreStatus::Restored)), "{:?}", restored.items);
    assert_eq!([&f.env.mui_cache, &f.env.app_compat[0], &f.env.app_compat[1], &count_key(&f.env)].map(|k| registry::capture(k).unwrap()), before);
}

#[test]
fn restore_into_a_missing_place_is_a_conflict() {
    let f = Fixture::new();
    seed(&f.env, &gone_exe(&f.env));
    let op = flow(&f.env, NOTES);
    let name = format!("{}.FriendlyAppName", gone_exe(&f.env).display());
    let want = vid(&f.env.mui_cache, &name);
    ops::apply(&f.env, &op.id, std::slice::from_ref(&want)).unwrap();
    registry::delete_key(&f.env.mui_cache).unwrap();
    let r = ops::restore(&f.env, &op.id).unwrap();
    let i = r.items.iter().find(|i| i.candidate_id == want).unwrap();
    assert_eq!(i.restore, Some(RestoreStatus::Conflict), "{i:?}");
    assert!(!registry::exists(&f.env.mui_cache));
}

#[test]
fn made_up_value_id_is_blocked() {
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    // a value of a place that names a file outside the program: it is no candidate, so an apply with its id records nothing
    text(&f.env.mui_cache, r"C:\Other\other.exe.FriendlyAppName", "Other");
    let id = vid(&f.env.mui_cache, r"C:\Other\other.exe.FriendlyAppName");
    let applied = ops::apply(&f.env, &op.id, &[id]).unwrap();
    assert!(applied.items.is_empty() || applied.items.iter().all(|i| i.status == ItemStatus::Blocked), "{:?}", applied.items);
    assert!(registry::read_value(&f.env.mui_cache, r"C:\Other\other.exe.FriendlyAppName").is_ok());
}

const LINK_TAIL: &str = r"Sandbox Soft\Sandbox Notes.lnk";

fn lnk(env: &Env) -> PathBuf {
    start_menu(env).join(LINK_TAIL)
}

/// UserAssist names the shortcut through the Programs known folder: `{A77F5D77-...}\Sandbox Soft\Sandbox Notes.lnk`.
fn link_trace(env: &Env) {
    binary(&count_key(env), &rot13(&format!(r"{{A77F5D77-2E2B-44C3-A6A2-ABA601054A51}}\{LINK_TAIL}")));
}

#[test]
fn links_are_recorded_at_begin() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert!(op.links.iter().any(|l| l.ends_with(LINK_TAIL)), "{:?}", op.links);
    assert!(op.links.windows(2).all(|w| w[0] < w[1]), "sorted, no duplicates");
    assert_eq!(ops::load(&f.env, &op.id).unwrap().links, op.links);
}

#[test]
fn userassist_by_recorded_link_is_offered() {
    let f = Fixture::new();
    link_trace(&f.env);
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let _ = fs::remove_file(lnk(&f.env));
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert_eq!(traces(&op).len(), 1, "{:?}", traces(&op).iter().map(|c| &c.id).collect::<Vec<_>>());
}

#[test]
fn link_still_present_blocks() {
    let f = Fixture::new();
    link_trace(&f.env);
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let _ = fs::remove_file(lnk(&f.env));
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let ids: Vec<String> = traces(&op).iter().map(|c| c.id.clone()).collect();
    fs::write(lnk(&f.env), b"back").unwrap();
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert_eq!(applied.items.len(), 1);
    assert_eq!(applied.items[0].status, ItemStatus::Blocked, "{:?}", applied.items[0]);
}

#[test]
fn manifest_without_links_is_byte_identical() {
    let f = Fixture::new();
    let mut op = ops::begin(&f.env, NOTES, false).unwrap();
    op.links.clear();
    let json = serde_json::to_string(&op).unwrap();
    assert!(!json.contains("\"links\""));
    // an older manifest has no `links` and loads
    let back: Operation = serde_json::from_str(&json).unwrap();
    assert!(back.links.is_empty());
}

// ---- By application ID (13a): docs/usage-traces.md ----

const ID: &str = NOTES_AUMID;

fn dword(key: &RegPath, name: &str, v: u32) {
    registry::set_dword(&registry::create(key, KEY_ALL_ACCESS).unwrap(), name, v).unwrap();
}

fn desk_lnk(env: &Env) -> PathBuf {
    desktop(env).join("Sandbox Notes.lnk")
}

fn pins(env: &Env) -> PathBuf {
    env.folders.named["RoamingAppData"].join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar")
}

/// A link of another program (a target outside the Notes folder) with an explicit ID, made in `dir`.
fn foreign_link(dir: &Path, id: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let l = dir.join("Other.lnk");
    uni_core::shortcuts::create(&l, Path::new(r"C:\Other\other.exe")).unwrap();
    uni_core::shortcuts::set_aumid(&l, id).unwrap();
    l
}

fn tile_name(env: &Env, p: &Path) -> RegPath {
    env.tile_props.child(&format!("W~{}", p.display()))
}

/// Every flat place for ID: the tile key, FeatureUsage in two subkeys and by path, UserAssist (ROT13), the notification and class keys. 7 candidates.
fn seed_ids(env: &Env) {
    let exe = gone_exe(env);
    dword(&env.tile_props.child(&format!("W~{ID}")), "Category", 2);
    dword(&env.feature_usage.child("AppSwitched"), ID, 4);
    dword(&env.feature_usage.child("ShowJumpView"), ID, 1);
    dword(&env.feature_usage.child("AppSwitched"), &exe.to_string_lossy(), 2);
    binary(&count_key(env), &rot13(ID));
    dword(&env.notify_settings.child(ID), "ShowInActionCenter", 1);
    dword(&env.aumid_classes.child(ID), "ShowInSettings", 1);
}

/// The path trees of the Notes folder, tile and notification settings. 2 candidates, once the folder itself is gone (`flow_without_folder`).
fn seed_trees(env: &Env) {
    let exe = gone_exe(env);
    let dir = notes_dir(env);
    dword(&tile_name(env, &dir), "Category", 3);
    dword(&tile_name(env, &exe), "Category", 3);
    dword(&env.notify_settings.child(&dir.to_string_lossy()), "Enabled", 1);
    dword(&env.notify_settings.child(&exe.to_string_lossy()), "Enabled", 1);
}

/// `flow` after the uninstaller and the removal of the program's folder: its tree keys are offered only when the folder is gone.
fn flow_without_folder(env: &Env) -> Operation {
    let op = ops::begin(env, NOTES, false).unwrap();
    let op = ops::run_native(env, &op.id, &opts()).unwrap();
    fs::remove_dir_all(notes_dir(env)).unwrap();
    ops::scan_leftovers(env, &op.id).unwrap()
}

fn mine(op: &Operation) -> Vec<&Candidate> {
    traces(op).into_iter().filter(|c| c.id.contains(&ID.to_lowercase()) || c.id.contains(&rot13(ID).to_lowercase())).collect()
}

fn places(env: &Env) -> [RegPath; 6] {
    [env.tile_props.clone(), env.feature_usage.clone(), env.user_assist.clone(), env.notify_settings.clone(), env.aumid_classes.clone(), env.mui_cache.clone()]
}

fn capture_places(env: &Env) -> Vec<Option<RegNode>> {
    places(env).iter().map(|k| registry::capture(k).ok()).collect()
}

fn offered(op: &Operation) -> Vec<String> {
    let mut v: Vec<String> = traces(op).iter().map(|c| c.id.clone()).collect();
    v.sort();
    v
}

fn blocked_codes(c: &Candidate) -> Vec<BlockCode> {
    c.blocks.iter().map(|b| b.code).collect()
}

#[test]
fn aumids_are_recorded_at_begin() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert_eq!(op.aumids, vec![LinkAumid { id: ID.into(), exe: gone_exe(&f.env).to_string_lossy().into_owned() }], "the Start Menu and desktop links carry one ID and one exe");
    assert_eq!(ops::load(&f.env, &op.id).unwrap().aumids, op.aumids);
}

#[test]
fn recorded_without_install_location() {
    let f = Fixture::new();
    let nd = notes_dir(&f.env);
    fs::write(nd.join("unins000.exe"), b"MZ").unwrap();
    for root in &f.env.uninstall_roots[..2] {
        let k = root.child("SandboxNotes");
        registry::delete_value(&k, "InstallLocation").unwrap();
        text(&k, "UninstallString", &format!("\"{}\" /S", nd.join("unins000.exe").display()));
    }
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert!(op.app.install_location.is_none());
    assert_eq!(op.aumids.len(), 1, "the folder comes from the uninstaller and the icon: {:?}", op.aumids);
    assert!(op.links.iter().any(|l| l.ends_with(LINK_TAIL)), "{:?}", op.links);
}

#[test]
fn pinned_link_id_is_recorded() {
    let f = Fixture::new();
    fs::create_dir_all(pins(&f.env)).unwrap();
    let pin = pins(&f.env).join("Notes.lnk");
    uni_core::shortcuts::create(&pin, &gone_exe(&f.env)).unwrap();
    uni_core::shortcuts::set_aumid(&pin, "SandboxSoft.NotesPinned").unwrap();
    // A failed load before the pin must not move it into the saved shortcut paths.
    let bad = f.env.folders.desktops[0].join("unreadable.lnk");
    fs::create_dir_all(bad.parent().unwrap()).unwrap();
    fs::write(&bad, b"not a shell link").unwrap();
    assert!(uni_core::shortcuts::link_facts(&bad).is_none());
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert!(op.aumids.iter().any(|a| a.id == "SandboxSoft.NotesPinned"), "{:?}", op.aumids);
    assert!(!op.links.iter().any(|l| l.contains("User Pinned")), "a pin feeds the IDs only: {:?}", op.links);
}

#[test]
fn manifest_without_aumids_is_byte_identical() {
    let f = Fixture::new();
    let mut op = ops::begin(&f.env, NOTES, false).unwrap();
    op.aumids.clear();
    let json = serde_json::to_string(&op).unwrap();
    assert!(!json.contains("aumids"));
    assert!(serde_json::from_str::<Operation>(&json).unwrap().aumids.is_empty(), "an older manifest loads");
    op.aumids.push(LinkAumid { id: "a".into(), exe: "b".into() });
    assert!(serde_json::to_string(&op).unwrap().contains(r#""aumids":[{"id":"a","exe":"b"}]"#));
}

#[test]
fn electron_runtime_id_is_derived() {
    let f = Fixture::new();
    fs::create_dir_all(notes_dir(&f.env).join("resources")).unwrap();
    fs::write(notes_dir(&f.env).join(r"resources\app.asar"), b"x").unwrap();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert!(op.aumids.iter().any(|a| a.id == "electron.app.Sandbox Notes"), "{:?}", op.aumids);
}

#[test]
fn generic_stem_and_missing_asar_derive_nothing() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert!(!op.aumids.iter().any(|a| a.id.starts_with("electron.app.")), "no asar: {:?}", op.aumids);
    drop(op);
    let nd = notes_dir(&f.env);
    fs::create_dir_all(nd.join("resources")).unwrap();
    fs::write(nd.join(r"resources\app.asar"), b"x").unwrap();
    fs::write(nd.join("update.exe"), b"MZ").unwrap();
    let l = start_menu(&f.env).join("Update.lnk");
    uni_core::shortcuts::create(&l, &nd.join("update.exe")).unwrap();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert!(!op.aumids.iter().any(|a| a.id.eq_ignore_ascii_case("electron.app.update")), "a generic stem: {:?}", op.aumids);
}

#[test]
fn pwa_and_path_shaped_ids_are_not_recorded() {
    let f = Fixture::new();
    let l = start_menu(&f.env).join("Notes Pwa.lnk");
    uni_core::shortcuts::create(&l, &gone_exe(&f.env)).unwrap();
    uni_core::shortcuts::set_aumid(&l, "Chrome._crx_abcdef").unwrap();
    let l = start_menu(&f.env).join("Notes Path.lnk");
    uni_core::shortcuts::create(&l, &gone_exe(&f.env)).unwrap();
    uni_core::shortcuts::set_aumid(&l, r"C:\Apps\notes.exe").unwrap();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert_eq!(op.aumids.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), [ID]);
}

#[test]
fn aumid_traces_are_offered() {
    let f = Fixture::new();
    seed_ids(&f.env);
    seed_trees(&f.env);
    // controls: an ID nobody recorded, another program's path, a name that is none of them
    dword(&f.env.feature_usage.child("AppSwitched"), "Other.Vendor.App", 1);
    dword(&f.env.feature_usage.child("AppSwitched"), r"C:\Other\other.exe", 1);
    dword(&f.env.tile_props.child("W~Other.Vendor.App"), "Category", 1);
    dword(&f.env.notify_settings.child("Other.Vendor.App"), "Enabled", 1);
    dword(&f.env.feature_usage.child("AppSwitched"), "Notes.PID1234", 1);
    let op = flow_without_folder(&f.env);
    let t = traces(&op);
    // values: 2 FeatureUsage ids, the path value, UserAssist; keys: tile, notify, class, tile tree, notify tree
    assert_eq!(t.len(), 9, "{:?}", offered(&op));
    for c in &t {
        assert!(c.selected && c.blocks.is_empty(), "{c:?}");
    }
    assert_eq!(t.iter().filter(|c| matches!(c.target, Target::RegKey { .. }) && matches!(c.ident, Ident::Key { .. })).count(), 5);
    assert_eq!(t.iter().filter(|c| matches!(c.target, Target::RegValue { .. }) && matches!(c.ident, Ident::Value { .. })).count(), 4);
    let ids = offered(&op);
    assert!(!ids.iter().any(|i| i.to_lowercase().contains("other")), "{ids:?}");
}

#[test]
fn featureusage_path_value_is_offered() {
    let f = Fixture::new();
    let exe = gone_exe(&f.env);
    dword(&f.env.feature_usage.child("ShowJumpView"), &exe.to_string_lossy(), 1);
    dword(&f.env.feature_usage.child("AppSwitched"), r"{905E63B6-C1BF-494E-B29C-65B732D3D21A}\Elsewhere\x.exe", 1);
    let op = flow(&f.env, NOTES);
    assert_eq!(traces(&op).len(), 1, "{:?}", offered(&op));
}

#[test]
fn reserved_ids_are_blocked() {
    let f = Fixture::new();
    for (n, id) in ["Microsoft.SandboxNotes", "MSEdge"].iter().enumerate() {
        let l = start_menu(&f.env).join(format!("Reserved{n}.lnk"));
        uni_core::shortcuts::create(&l, &gone_exe(&f.env)).unwrap();
        uni_core::shortcuts::set_aumid(&l, id).unwrap();
        dword(&f.env.feature_usage.child("AppSwitched"), id, 1);
        dword(&f.env.tile_props.child(&format!("W~{id}")), "Category", 1);
    }
    let op = flow(&f.env, NOTES);
    let t = traces(&op);
    assert_eq!(t.len(), 4, "{:?}", offered(&op));
    for c in t {
        assert_eq!(blocked_codes(c), [BlockCode::ProtectedRegistry], "{c:?}");
    }
}

fn foreign_blocks(f: &Fixture, dir: PathBuf, expect: BlockCode) {
    seed_ids(&f.env);
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    foreign_link(&dir, ID);
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let flat = mine(&op);
    assert_eq!(flat.len(), 6, "{:?}", offered(&op));
    for c in flat {
        assert_eq!(blocked_codes(c), [expect], "{c:?}");
    }
}

#[test]
fn shared_id_blocks() {
    let f = Fixture::new();
    foreign_blocks(&f, start_menu(&f.env).join("Other Vendor"), BlockCode::SharedWithOtherApp);
}

#[test]
fn shared_by_pin_blocks() {
    let f = Fixture::new();
    foreign_blocks(&f, pins(&f.env), BlockCode::SharedWithOtherApp);
}

#[test]
fn shared_id_that_appears_after_the_scan_blocks_the_apply() {
    let f = Fixture::new();
    seed_ids(&f.env);
    let op = flow(&f.env, NOTES);
    let ids: Vec<String> = traces(&op).iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect();
    assert_eq!(ids.len(), 7);
    foreign_link(&start_menu(&f.env).join("Late"), ID);
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    let flat = applied.items.iter().filter(|i| i.candidate_id.contains(&ID.to_lowercase()) || i.candidate_id.contains(&rot13(ID).to_lowercase())).collect::<Vec<_>>();
    assert_eq!(flat.len(), 6);
    for i in flat {
        assert_eq!(i.status, ItemStatus::Blocked, "{i:?}");
        assert!(i.detail.as_deref().unwrap().starts_with("SharedWithOtherApp"), "{i:?}");
    }
    assert!(registry::exists(&f.env.aumid_classes.child(ID)), "nothing was deleted");
}

#[test]
fn shared_by_targetless_link_blocks() {
    let f = Fixture::new();
    seed_ids(&f.env);
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    // a link whose target is not a local file (what an advertised or non-file link reads as): its ID cannot be judged, so it blocks
    let l = start_menu(&f.env).join("Remote.lnk");
    uni_core::shortcuts::create(&l, Path::new(r"\\localhost\share\x.exe")).unwrap();
    uni_core::shortcuts::set_aumid(&l, ID).unwrap();
    assert_eq!(uni_core::shortcuts::link_facts(&l).unwrap().0, None);
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let c = traces(&op).into_iter().find(|c| c.id.contains(&rot13(ID).to_lowercase())).unwrap();
    assert_eq!(blocked_codes(c), [BlockCode::SharedWithOtherApp]);
    assert!(c.blocks[0].detail.contains("cannot be read"), "{:?}", c.blocks);
}

#[test]
fn still_installed_blocks() {
    let f = Fixture::new();
    seed_ids(&f.env);
    let op = flow(&f.env, NOTES);
    let ids: Vec<String> = traces(&op).iter().map(|c| c.id.clone()).collect();
    fs::write(gone_exe(&f.env), b"MZ back").unwrap();
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert_eq!(applied.items.len(), 7);
    for i in &applied.items {
        assert_eq!(i.status, ItemStatus::Blocked, "{i:?}");
        assert!(i.detail.as_deref().unwrap().starts_with("AppStillInstalled"), "{i:?}");
    }
    assert!(registry::exists(&f.env.notify_settings.child(ID)));
}

#[test]
fn one_of_two_exes_present_blocks() {
    let f = Fixture::new();
    let nd = notes_dir(&f.env);
    fs::write(nd.join("Helper.exe"), b"MZ").unwrap();
    let l = start_menu(&f.env).join("Notes Helper.lnk");
    uni_core::shortcuts::create(&l, &nd.join("Helper.exe")).unwrap();
    uni_core::shortcuts::set_aumid(&l, ID).unwrap();
    dword(&f.env.feature_usage.child("AppSwitched"), ID, 1);
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert_eq!(op.aumids.len(), 2, "{:?}", op.aumids);
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let c = traces(&op).into_iter().find(|c| c.id.contains("AppSwitched") || c.id.to_lowercase().contains("appswitched")).unwrap();
    assert_eq!(blocked_codes(c), [BlockCode::AppStillInstalled], "the helper exe is still there: {c:?}");
}

#[test]
fn leftover_own_link_does_not_block() {
    let f = Fixture::new();
    dword(&f.env.feature_usage.child("AppSwitched"), ID, 1);
    let op = flow(&f.env, NOTES);
    assert!(lnk(&f.env).exists() && desk_lnk(&f.env).exists(), "the program's own links are still there");
    let t = traces(&op);
    assert_eq!(t.len(), 1);
    assert!(t[0].blocks.is_empty(), "{:?}", t[0].blocks);
}

#[test]
fn foreign_id_is_not_offered() {
    let f = Fixture::new();
    dword(&f.env.feature_usage.child("AppSwitched"), "Other.Vendor.App", 1);
    binary(&count_key(&f.env), &rot13("Other.Vendor.App"));
    dword(&f.env.aumid_classes.child("Other.Vendor.App"), "x", 1);
    let op = flow(&f.env, NOTES);
    assert!(traces(&op).is_empty(), "{:?}", offered(&op));
    // and an apply naming them is no candidate: nothing is recorded or deleted
    let id = vid(&f.env.feature_usage.child("AppSwitched"), "Other.Vendor.App");
    let applied = ops::apply(&f.env, &op.id, &[id]).unwrap();
    assert!(applied.items.iter().all(|i| i.status == ItemStatus::Blocked));
    assert!(registry::read_value(&f.env.feature_usage.child("AppSwitched"), "Other.Vendor.App").is_ok());
}

/// The scan context of a finished Notes flow, for judging keys the scan does not offer.
fn judge(f: &Fixture, op: &Operation, key: &RegPath) -> Vec<BlockCode> {
    let nd = notes_dir(&f.env);
    let anchors = uni_core::safety::Anchors { aumids: op.aumids.clone(), ..Default::default() };
    let ctx = uni_core::scan::Ctx { env: &f.env, app: &op.app, launch: None, install_dir: Some(&nd), ref_dir: None, anchors: &anchors, data_volume: uni_core::scan::data_volume(&f.env), msi: None, theirs: Default::default() };
    uni_core::scan::evaluate(&ctx, Group::Traces, &Target::RegKey { key: key.clone() }).blocks.iter().map(|b| b.code).collect()
}

#[test]
fn tree_ancestors_and_strangers_are_blocked() {
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    let nd = notes_dir(&f.env);
    let parent = nd.parent().unwrap().to_path_buf();
    let drive = nd.to_string_lossy()[..2].to_string();
    for p in [PathBuf::from(format!("{drive}\\")), PathBuf::from(&drive), parent.clone(), PathBuf::from(format!("{}2", nd.display())), PathBuf::from(r"C:\Other\Thing")] {
        let k = f.env.tile_props.child(&format!("W~{}", p.display().to_string().trim_end_matches('\\')));
        dword(&k, "Category", 1);
        let blocks = judge(&f, &op, &k);
        assert!(blocks.contains(&BlockCode::OutsideAllowedZone), "{}: {blocks:?}", p.display());
        let k = f.env.notify_settings.child(&p.display().to_string());
        dword(&k, "Enabled", 1);
        assert!(judge(&f, &op, &k).contains(&BlockCode::OutsideAllowedZone), "{}", p.display());
    }
    // the known-folder root of an ancestor, and a package key
    let pfg = "{6D809377-6AF0-444B-8957-A3773F02200E}";
    let k = f.env.tile_props.child(&format!("W~{pfg}"));
    dword(&k, "Category", 1);
    assert!(judge(&f, &op, &k).contains(&BlockCode::OutsideAllowedZone));
    let k = f.env.tile_props.child("P~Vendor.App_8wekyb3d8bbwe!App");
    dword(&k, "Category", 1);
    assert!(judge(&f, &op, &k).contains(&BlockCode::OutsideAllowedZone) || judge(&f, &op, &k).contains(&BlockCode::ProtectedRegistry));
}

#[test]
fn tile_tree_with_present_file_is_blocked_whole() {
    let f = Fixture::new();
    seed_trees(&f.env);
    let dir = notes_dir(&f.env);
    let present = dir.join("data.bin");
    fs::write(&present, b"x").unwrap();
    dword(&tile_name(&f.env, &present), "Category", 3);
    let op = flow(&f.env, NOTES);
    let c = traces(&op).into_iter().find(|c| matches!(&c.target, Target::RegKey { key } if key.same(&tile_name(&f.env, &dir)))).unwrap();
    assert_eq!(blocked_codes(c), [BlockCode::AppStillInstalled], "the folder and the file are there: {c:?}");
}

#[test]
fn nested_program_in_a_tree_is_not_ours() {
    let f = Fixture::new();
    let sd = suite_dir(&f.env);
    let tool = sd.join(r"Shared Tool\tool.exe");
    fs::remove_file(&tool).unwrap();
    dword(&tile_name(&f.env, &sd), "Category", 1);
    dword(&tile_name(&f.env, &tool), "Category", 1);
    let op = flow(&f.env, "HKCU64:SandboxSuite");
    let c = traces(&op).into_iter().find(|c| matches!(&c.target, Target::RegKey { key } if key.same(&tile_name(&f.env, &sd)))).unwrap();
    assert_eq!(blocked_codes(c), [BlockCode::SharedWithOtherApp], "{c:?}");
}

#[test]
fn aumid_traces_apply_and_restore() {
    let f = Fixture::new();
    seed_ids(&f.env);
    seed_trees(&f.env);
    let before = capture_places(&f.env);
    let op = flow_without_folder(&f.env);
    let ids: Vec<String> = traces(&op).iter().map(|c| c.id.clone()).collect();
    assert_eq!(ids.len(), 9);
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(applied.items.iter().filter(|i| ids.contains(&i.candidate_id)).all(|i| i.status == ItemStatus::Removed), "{:?}", applied.items);
    assert!(!registry::exists(&f.env.aumid_classes.child(ID)));
    assert!(!registry::exists(&tile_name(&f.env, &notes_dir(&f.env))), "the whole tree went");
    assert!(registry::read_value(&f.env.feature_usage.child("AppSwitched"), ID).is_err());
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert!(restored.items.iter().filter(|i| ids.contains(&i.candidate_id)).all(|i| i.restore == Some(RestoreStatus::Restored)), "{:?}", restored.items);
    assert_eq!(capture_places(&f.env), before);
}
