#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Microsoft products (docs/safety.md, "Microsoft products"): the allow list of `Software\Microsoft\<key>`, judged in the sandbox software root.
//! Package and forced operations and the per-user HKLM rule are covered by the table test `ms_key_rule_table` (the sandbox has no HKLM root).
mod common;
use common::Fixture;
use std::fs;
use uni_core::model::*;
use uni_core::ops;
use uni_core::registry;
use uni_core::safety::registry_blocks;
use uni_core::sandbox::put_package;
use winreg::enums::KEY_ALL_ACCESS;

fn set(key: &RegPath, name: &str, value: &str) {
    registry::set_string(&registry::create(key, KEY_ALL_ACCESS).unwrap(), name, value, false).unwrap();
}

/// An Uninstall entry `id` (key name) with its own folder.
fn app(f: &Fixture, id: &str, name: &str, publisher: &str) {
    let dir = f.root.join("ms").join(id);
    fs::create_dir_all(&dir).unwrap();
    let e = f.env.uninstall_roots[0].child(id);
    set(&e, "DisplayName", name);
    set(&e, "Publisher", publisher);
    set(&e, "InstallLocation", &dir.to_string_lossy());
}

fn ms_key(f: &Fixture, name: &str) -> RegPath {
    let k = f.env.software_roots[0].child("Microsoft").child(name);
    set(&k, "Setting", "x");
    k
}

fn ms_keys(plan: &Plan) -> Vec<&Candidate> {
    plan.candidates.iter().filter(|c| matches!(&c.target, Target::RegKey { key } if key.path.to_lowercase().contains(r"\microsoft\"))).collect()
}

#[test]
fn onedrive_key_is_offered() {
    let f = Fixture::new();
    app(&f, "MsOneDrive", "Microsoft OneDrive", "Microsoft Corporation");
    let key = ms_key(&f, "OneDrive");
    let plan = ops::preview(&f.env, "HKCU64:MsOneDrive").unwrap();
    let c = ms_keys(&plan);
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(matches!(&c[0].target, Target::RegKey { key: k } if k.same(&key)));
    assert!(c[0].group == Group::Data && !c[0].selected && c[0].blocks.is_empty(), "{:?}", c[0]);
}

#[test]
fn unlisted_product_is_never_offered() {
    let f = Fixture::new();
    app(&f, "MsSql", "Microsoft SQL Server 2022", "Microsoft Corporation");
    app(&f, "MsSpeech", "Microsoft Speech", "Microsoft Corporation");
    ms_key(&f, "Microsoft SQL Server");
    ms_key(&f, "Speech");
    for id in ["HKCU64:MsSql", "HKCU64:MsSpeech"] {
        assert!(ms_keys(&ops::preview(&f.env, id).unwrap()).is_empty(), "{id}");
    }
    for name in ["Microsoft SQL Server", "Speech", "Windows"] {
        let b = registry_blocks(&f.env, &Target::RegKey { key: f.env.software_roots[0].child("Microsoft").child(name) });
        assert_eq!(b.first().map(|b| b.code), Some(BlockCode::ProtectedRegistry), "{name}");
    }
    // the shape alone is legal for a listed name, and nothing deeper
    let one = f.env.software_roots[0].child("Microsoft").child("OneDrive");
    assert!(registry_blocks(&f.env, &Target::RegKey { key: one.clone() }).is_empty());
    assert!(!registry_blocks(&f.env, &Target::RegKey { key: one.child("Accounts") }).is_empty());
}

#[test]
fn other_publisher_gets_none() {
    let f = Fixture::new();
    app(&f, "LabOneDrive", "OneDrive", "Lab Vendor");
    app(&f, "MsOther", "Microsoft Office", "Microsoft Corporation");
    ms_key(&f, "OneDrive");
    assert!(ms_keys(&ops::preview(&f.env, "HKCU64:LabOneDrive").unwrap()).is_empty());
    assert!(ms_keys(&ops::preview(&f.env, "HKCU64:MsOther").unwrap()).is_empty(), "the key of another product");
}

#[test]
fn teams_blocked_by_new_teams_package() {
    let f = Fixture::new();
    app(&f, "MsTeams", "Microsoft Teams classic", "Microsoft Corporation");
    ms_key(&f, "Teams");
    let free = ops::preview(&f.env, "HKCU64:MsTeams").unwrap();
    assert!(ms_keys(&free).iter().all(|c| c.blocks.is_empty()) && ms_keys(&free).len() == 1, "{:?}", ms_keys(&free));
    put_package(&f.env, "MSTeams_25001.0.0.0_x64__8wekyb3d8bbwe", "Microsoft Teams", "store", &[], &[("AppIds", &["App"])]).unwrap();
    let held = ops::preview(&f.env, "HKCU64:MsTeams").unwrap();
    let c = ms_keys(&held);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].blocks.iter().map(|b| b.code).collect::<Vec<_>>(), [BlockCode::SharedWithOtherApp], "{:?}", c[0].blocks);
}

#[test]
fn another_owner_installed_blocks() {
    let f = Fixture::new();
    app(&f, "MsOneDrive", "Microsoft OneDrive", "Microsoft Corporation");
    app(&f, "MsOneDrive2", "Microsoft OneDrive", "Microsoft Corporation");
    ms_key(&f, "OneDrive");
    let c = ms_keys(&ops::preview(&f.env, "HKCU64:MsOneDrive").unwrap()).into_iter().cloned().collect::<Vec<_>>();
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].blocks.iter().map(|b| b.code).collect::<Vec<_>>(), [BlockCode::SharedWithOtherApp], "{:?}", c[0].blocks);
}
