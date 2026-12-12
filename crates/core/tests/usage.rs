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
        assert!(!c.selected && c.blocks.is_empty(), "{c:?}");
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
