#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
mod common;
use common::Fixture;
use uni_core::icon;
use uni_core::inventory::{self, list_apps};
use uni_core::model::*;
use uni_core::registry;
use winreg::enums::*;

fn names(f: &Fixture) -> Vec<String> {
    list_apps(&f.env, false).unwrap().into_iter().map(|a| a.display_name).collect()
}

#[test]
fn reads_both_roots_and_dedupes() {
    let f = Fixture::new();
    let apps = list_apps(&f.env, false).unwrap();
    let notes: Vec<_> = apps.iter().filter(|a| a.display_name == "Sandbox Notes").collect();
    assert_eq!(notes.len(), 1, "registered in both Uninstall roots, listed once");
    assert_eq!(notes[0].sources.len(), 2);
    assert_eq!(notes[0].id, "HKCU64:SandboxNotes");
    assert!(notes[0].per_user);
    assert_eq!(notes[0].publisher.as_deref(), Some("Sandbox Soft"));
    assert_eq!(notes[0].install_location.as_deref(), Some(uni_core::sandbox::notes_dir(&f.env).as_path()));
    assert_eq!(
        names(&f),
        ["Sandbox Broken", "Sandbox Notes", "Sandbox Orphan", "Sandbox Shared Tool", "Sandbox Suite"],
        "sorted case-insensitively"
    );
}

#[test]
fn skips_system_components_updates_and_nameless() {
    let f = Fixture::new();
    let n = names(&f);
    assert!(!n.iter().any(|x| x.contains("System Component") || x.contains("Patch") || x.is_empty()));
    // the raw keys do exist
    for k in ["SandboxSystemComponent", "SandboxPatchKB1", "SandboxNameless"] {
        assert!(registry::exists(&f.env.uninstall_roots[0].child(k)), "{k}");
    }
}

#[test]
fn expands_reg_expand_sz() {
    let f = Fixture::new();
    let k = registry::create(&f.env.uninstall_roots[0].child("ExpandMe"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", "Expand Me", false).unwrap();
    registry::set_string(&k, "InstallLocation", r"%SystemRoot%\Fake", true).unwrap();
    let a = list_apps(&f.env, false).unwrap().into_iter().find(|a| a.display_name == "Expand Me").unwrap();
    let sr = std::env::var("SystemRoot").unwrap();
    assert_eq!(a.install_location.unwrap().to_string_lossy(), format!(r"{sr}\Fake"));
    let notes = list_apps(&f.env, false).unwrap().into_iter().find(|a| a.id == "HKCU64:SandboxNotes").unwrap();
    assert!(notes.uninstall_string.unwrap().starts_with("%SystemRoot%"), "raw string is kept as stored");
}

#[test]
fn hkcu_same_key_two_views_is_one_source() {
    let f = Fixture::new();
    let mut env = f.env.clone();
    let p64 = env.uninstall_roots[0].clone();
    env.uninstall_roots = vec![p64.clone(), RegPath { view: View::V32, ..p64 }];
    let apps = list_apps(&env, false).unwrap();
    let notes = apps.iter().find(|a| a.display_name == "Sandbox Notes").unwrap();
    assert_eq!(notes.sources.len(), 1, "HKCU is one physical key in both views");
    assert_eq!(apps.iter().filter(|a| a.display_name == "Sandbox Suite").count(), 1);
}

fn set(key: &RegPath, name: &str, value: &str) {
    registry::set_string(&registry::create(key, KEY_ALL_ACCESS).unwrap(), name, value, false).unwrap();
}

fn set_dword(key: &RegPath, name: &str, value: u32) {
    registry::set_dword(&registry::create(key, KEY_ALL_ACCESS).unwrap(), name, value).unwrap();
}

#[test]
fn hidden_entries_listed_on_request() {
    let f = Fixture::new();
    let u = &f.env.uninstall_roots;
    let update = u[0].child("SandboxUpdateKB2");
    set(&update, "DisplayName", "Sandbox Update KB2");
    set(&update, "ReleaseType", "Security Update");
    let child = u[0].child("SandboxHiddenChild");
    set(&child, "DisplayName", "Sandbox Hidden Child");
    set(&child, "ParentKeyName", "SandboxNotes");
    set_dword(&child, "SystemComponent", 1);
    let shown = u[0].child("SandboxShown");
    set(&shown, "DisplayName", "Sandbox Shown");
    set_dword(&shown, "SystemComponent", 0);
    // A hidden twin of a listed program: the same name, version, uninstall command and folder.
    let visible = list_apps(&f.env, false).unwrap();
    let suite = visible.iter().find(|a| a.id == "HKCU64:SandboxSuite").unwrap();
    let twin = u[1].child("SandboxSuite");
    set(&twin, "DisplayName", &suite.display_name);
    set(&twin, "DisplayVersion", suite.display_version.as_deref().unwrap());
    set(&twin, "UninstallString", suite.uninstall_string.as_deref().unwrap());
    set(&twin, "InstallLocation", &suite.install_location.as_ref().unwrap().to_string_lossy());
    set_dword(&twin, "SystemComponent", 1);

    let all = list_apps(&f.env, true).unwrap();
    let shown_only: Vec<&InstalledApp> = all.iter().filter(|a| a.hidden.is_none()).collect();
    // Hidden entries never change what the default list holds.
    assert_eq!(serde_json::to_string(&shown_only).unwrap(), serde_json::to_string(&list_apps(&f.env, false).unwrap()).unwrap());
    let hidden: Vec<(&str, Option<HiddenReason>)> = all.iter().filter(|a| a.hidden.is_some()).map(|a| (a.display_name.as_str(), a.hidden)).collect();
    assert_eq!(hidden, [("Sandbox System Component", Some(HiddenReason::SystemComponent))]);
    assert_eq!(all.len(), visible.len() + 1);
    assert!(visible.iter().any(|a| a.display_name == "Sandbox Shown"), "SystemComponent=0 is a visible program");
    let suites: Vec<_> = all.iter().filter(|a| a.display_name == "Sandbox Suite").collect();
    assert_eq!(suites.len(), 1, "the hidden twin is dropped");
    assert_eq!(suites[0].sources.len(), 1);
    assert!(serde_json::to_value(suites[0]).unwrap().get("hidden").is_none(), "no hidden field for a visible program");
    assert_eq!(inventory::find_app(&f.env, "HKCU64:SandboxSystemComponent").unwrap().hidden, Some(HiddenReason::SystemComponent));
}

/// `NoRemove` (a non-zero DWORD) is a hidden kind; zero and a text value are not; `SystemComponent` wins; a twin of a listed program is dropped as for
/// `SystemComponent`.
#[test]
fn no_remove_is_a_hidden_kind() {
    let f = Fixture::new();
    let u = &f.env.uninstall_roots;
    let mk = |key: &str, name: &str| {
        let k = u[0].child(key);
        set(&k, "DisplayName", name);
        k
    };
    set_dword(&mk("NrOne", "Nr One"), "NoRemove", 1);
    set_dword(&mk("NrTwo", "Nr Two"), "NoRemove", 2);
    set_dword(&mk("NrZero", "Nr Zero"), "NoRemove", 0);
    set(&mk("NrText", "Nr Text"), "NoRemove", "1");
    let both = mk("NrBoth", "Nr Both");
    set_dword(&both, "NoRemove", 1);
    set_dword(&both, "SystemComponent", 1);
    let visible = list_apps(&f.env, false).unwrap();
    let suite = visible.iter().find(|a| a.id == "HKCU64:SandboxSuite").unwrap();
    let twin = u[1].child("SandboxSuite");
    set(&twin, "DisplayName", &suite.display_name);
    set(&twin, "DisplayVersion", suite.display_version.as_deref().unwrap());
    set(&twin, "UninstallString", suite.uninstall_string.as_deref().unwrap());
    set(&twin, "InstallLocation", &suite.install_location.as_ref().unwrap().to_string_lossy());
    set_dword(&twin, "NoRemove", 1);

    let all = list_apps(&f.env, true).unwrap();
    let kind = |n: &str| all.iter().find(|a| a.display_name == n).unwrap().hidden;
    assert_eq!(kind("Nr One"), Some(HiddenReason::NoRemove));
    assert_eq!(kind("Nr Two"), Some(HiddenReason::NoRemove));
    assert_eq!(kind("Nr Zero"), None, "NoRemove=0 is a visible program");
    assert_eq!(kind("Nr Text"), None, "a REG_SZ value is not read");
    assert_eq!(kind("Nr Both"), Some(HiddenReason::SystemComponent));
    assert_eq!(serde_json::to_value(all.iter().find(|a| a.display_name == "Nr One").unwrap()).unwrap()["hidden"], "noRemove");
    let shown: Vec<_> = list_apps(&f.env, false).unwrap().into_iter().map(|a| a.display_name).collect();
    assert!(shown.contains(&"Nr Zero".to_string()) && shown.contains(&"Nr Text".to_string()) && !shown.contains(&"Nr One".to_string()));
    let suites: Vec<_> = all.iter().filter(|a| a.display_name == "Sandbox Suite").collect();
    assert_eq!(suites.len(), 1, "a NoRemove twin of a listed program is dropped");
    assert_eq!(suites[0].sources.len(), 1);
    assert!(suites[0].hidden.is_none());
}

/// A name with a driver or runtime word marks the program as a possible shared component (a warning hint, docs/hidden-programs.md); the flag is absent from the
/// JSON of every other program, so manifests of plain programs stay byte-identical.
#[test]
fn shared_component_by_name() {
    let f = Fixture::new();
    let u = &f.env.uninstall_roots;
    let rt = u[0].child("SandboxRuntime");
    set(&rt, "DisplayName", "Sandbox Runtime Redistributable");
    let hidden = u[0].child("SandboxHiddenDriver");
    set(&hidden, "DisplayName", "Sandbox Hidden Driver");
    set_dword(&hidden, "SystemComponent", 1);
    let all = list_apps(&f.env, true).unwrap();
    let get = |n: &str| all.iter().find(|a| a.display_name == n).unwrap();
    assert!(get("Sandbox Runtime Redistributable").shared_component);
    assert!(get("Sandbox Hidden Driver").shared_component && get("Sandbox Hidden Driver").hidden.is_some());
    assert!(!get("Sandbox Notes").shared_component);
    let json = |n: &str| serde_json::to_value(get(n)).unwrap();
    assert_eq!(json("Sandbox Runtime Redistributable")["sharedComponent"], true);
    assert!(json("Sandbox Notes").get("sharedComponent").is_none(), "skipped when false");
    // a record written before the field existed reads as false
    let mut old = json("Sandbox Notes");
    old.as_object_mut().unwrap().remove("sharedComponent");
    assert!(!serde_json::from_value::<InstalledApp>(old).unwrap().shared_component);
}

/// The sandbox programs point at fake files and system tools, so no icon comes out and the GUI keeps the letter tile without an error.
#[test]
fn sandbox_programs_keep_the_letter() {
    let f = Fixture::new();
    let apps = list_apps(&f.env, true).unwrap();
    for a in &apps {
        let got = icon::source(a, &f.env).and_then(|(p, i)| icon::extract(&p, i));
        assert!(got.is_none(), "{} got an icon", a.display_name);
    }
    let notes = apps.iter().find(|a| a.display_name == "Sandbox Notes").unwrap();
    assert_eq!(icon::source(notes, &f.env), Some((uni_core::sandbox::notes_dir(&f.env).join("Sandbox Notes.exe"), 0)));
}
