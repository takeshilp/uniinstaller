//! Only the synthetic inventory in the disposable fixture. No program, installer or manager is run.
mod common;
use common::Fixture;
use std::fs;
use uni_core::{paths, registry, sandbox, snapshots::{self, Kind, Source, Status}};
use winreg::enums::KEY_ALL_ACCESS;

fn notes(f: &Fixture, version: &str, path: &str) {
    let k = registry::create(&f.env.uninstall_roots[0].child("snapshot-secret-key"), KEY_ALL_ACCESS).unwrap();
    for (name, value) in [
        ("DisplayName", "Snapshot Notes"), ("DisplayVersion", version), ("InstallLocation", path),
        ("UninstallString", "secret-switch"), ("DisplayIcon", "secret-icon"), ("Publisher", "secret-contact"),
    ] {
        registry::set_string(&k, name, value, false).unwrap();
    }
}

#[test]
fn controlled_lifecycle_never_turns_a_twin_or_lost_source_into_a_removal() {
    let f = Fixture::new();
    sandbox::seed_packages(&f.env).unwrap();
    let capture = || snapshots::create(&f.env).unwrap().id;
    let diff = |a: &str, b: &str| snapshots::inspect(&f.env, a, Some(b)).unwrap();
    let expect = |a: &str, b: &str, kind: Kind| {
        let changes = diff(a, b).changes;
        assert_eq!(changes.len(), 1);
        assert_eq!((changes[0].source, changes[0].kind), (Source::User, kind));
    };
    let initial = capture();
    notes(&f, "1.0", r"D:\Notes");
    let installed = capture();
    expect(&initial, &installed, Kind::Added);
    notes(&f, "2.0", r"D:\Notes");
    let updated = capture();
    expect(&installed, &updated, Kind::Updated);
    notes(&f, "2.0", r"E:\Notes");
    let moved = capture();
    expect(&updated, &moved, Kind::Moved);

    // Two new registrations share the old display name. None owns the original identity.
    let root = &f.env.uninstall_roots[0];
    registry::delete_key(&root.child("snapshot-secret-key")).unwrap();
    for key in ["twin-a", "twin-b"] {
        let k = registry::create(&root.child(key), KEY_ALL_ACCESS).unwrap();
        registry::set_string(&k, "DisplayName", "Snapshot Notes", false).unwrap();
    }
    let twins = capture();
    expect(&moved, &twins, Kind::Ambiguous);
    assert_eq!(diff(&moved, &twins).changes[0].after.len(), 2);
    let mut offline = f.env.clone();
    offline.packages = None;
    let gap = snapshots::create(&offline).unwrap().id;
    let unknown = diff(&twins, &gap);
    assert!(unknown.changes.is_empty());
    assert!(unknown.sources.iter().any(|r| r.source == Source::Store && r.unknown));
    for key in ["twin-a", "twin-b"] {
        registry::delete_key(&root.child(key)).unwrap();
    }
    let removed = capture();
    let changes = diff(&twins, &removed).changes;
    assert_eq!(changes.len(), 2);
    assert!(changes.iter().all(|c| c.kind == Kind::Missing && c.source == Source::User));
    assert!(diff(&initial, &removed).changes.is_empty());
    assert!(!paths::present(&f.env.data_dir.join("operations")));
}

#[test]
fn explicit_capture_persists_only_minimal_data_and_a_missing_provider_is_unknown() {
    let f = Fixture::new();
    sandbox::seed_packages(&f.env).unwrap();
    notes(&f, "1.0", r"D:\private-location\Notes");
    let hidden = registry::create(&f.env.uninstall_roots[0].child("secret-hidden"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&hidden, "DisplayName", "secret-hidden", false).unwrap();
    registry::set_dword(&hidden, "SystemComponent", 1).unwrap();
    let before = snapshots::create(&f.env).unwrap();
    let file = f.env.data_dir.join("snapshots").join(format!("inventory-{}.json", before.id));
    let bytes = fs::read_to_string(&file).unwrap();
    for secret in ["secret-", "private-location", "UninstallString", "DisplayIcon", "Publisher", "sbxtest3d8bbw"] {
        assert!(!bytes.contains(secret), "{secret}");
    }
    let one = snapshots::inspect(&f.env, &before.id, None).unwrap();
    assert_eq!(one.changes.len(), before.count);
    assert_eq!(one.changes.iter().filter(|c| c.source == Source::Store).count(), 1);
    assert_eq!(one.changes.iter().filter(|c| c.before[0].name == "Snapshot Notes").count(), 1);

    notes(&f, "2.0", r"E:\private-location\Notes");
    let mut offline = f.env.clone();
    offline.packages = None; // explicitly forbidden to consult the host package manager
    let after = snapshots::create(&offline).unwrap();
    let report = snapshots::inspect(&offline, &before.id, Some(&after.id)).unwrap();
    assert_eq!(report.changes.len(), 1);
    assert_eq!((report.changes[0].kind, report.changes[0].moved), (Kind::Updated, true));
    let store = report.sources.iter().find(|r| r.source == Source::Store).unwrap();
    assert!(store.unknown && store.before.status == Status::Complete && store.after.unwrap().status == Status::Unavailable);
    assert!(snapshots::list(&f.env).unwrap().contains(&after));
    assert_eq!(fs::read_to_string(&file).unwrap(), bytes);
    assert!(!paths::present(&f.env.data_dir.join("operations")));
}

#[test]
fn one_bad_store_identity_prevents_even_a_partial_list_from_implying_a_removal() {
    let f = Fixture::new();
    sandbox::seed_packages(&f.env).unwrap();
    let a = snapshots::create(&f.env).unwrap();
    let k = registry::create(&sandbox::package_key(&f.env, sandbox::STORE_NOTES_FULL), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "Family", "wrong", false).unwrap();
    let b = snapshots::create(&f.env).unwrap();
    let diff = snapshots::inspect(&f.env, &a.id, Some(&b.id)).unwrap();
    assert!(diff.changes.is_empty());
    assert!(diff.sources.iter().any(|r| r.source == Source::Store && r.unknown && r.after.unwrap().status == Status::Partial));
}

#[test]
fn manager_versions_are_fresh_and_a_lost_root_is_not_a_package_removal() {
    let f = Fixture::new();
    let base = sandbox::managers_dir(&f.env);
    let lib = base.join(r"choco\lib\paper");
    let user = base.join(r"scoop\apps\demo");
    let global = base.join(r"scoop-global\apps\demo");
    fs::create_dir_all(&lib).unwrap();
    for d in [&user, &global] {
        fs::create_dir_all(d.join("v1")).unwrap();
        fs::write(d.join(r"v1\manifest.json"), br#"{"version":"1","description":"secret"}"#).unwrap();
        paths::make_junction(&d.join("current"), &d.join("v1")).unwrap();
    }
    let put = |v| fs::write(lib.join("paper.nuspec"), format!("<package><metadata><id>paper</id><version>{v}</version></metadata></package>")).unwrap();
    put("1");
    let a = snapshots::create(&f.env).unwrap();
    put("2");
    fs::write(user.join(r"v1\manifest.json"), br#"{"version":"2"}"#).unwrap();
    fs::rename(base.join("scoop-global"), base.join("away")).unwrap();
    let b = snapshots::create(&f.env).unwrap();
    let diff = snapshots::inspect(&f.env, &a.id, Some(&b.id)).unwrap();
    assert_eq!(diff.changes.len(), 2);
    assert!(diff.sources.iter().any(|r| r.source == Source::ScoopGlobal && r.unknown));
    for src in [Source::ScoopUser, Source::Chocolatey] {
        let c = diff.changes.iter().find(|c| c.source == src).unwrap();
        assert_eq!((c.kind, c.before[0].version.as_deref(), c.after[0].version.as_deref()), (Kind::Updated, Some("1"), Some("2")));
    }
}

#[test]
fn empty_store_reply_and_invalid_registry_names_do_not_count_as_disappearances() {
    let f = Fixture::new();
    sandbox::seed_packages(&f.env).unwrap();
    notes(&f, "1.0", r"D:\Notes");
    let a = snapshots::create(&f.env).unwrap();

    // A provider can return an empty enumeration without returning a failing HRESULT.
    let mut other = f.env.clone();
    let empty = other.packages.as_ref().unwrap().child("empty-source");
    drop(registry::create(&empty, KEY_ALL_ACCESS).unwrap());
    other.packages = Some(empty);
    let broken = registry::create(&other.uninstall_roots[0].child("snapshot-secret-key"), KEY_ALL_ACCESS).unwrap();
    registry::set_dword(&broken, "DisplayName", 1).unwrap();
    let b = snapshots::create(&other).unwrap();

    for (old, new) in [(&a, &b), (&b, &a)] {
        let diff = snapshots::inspect(&other, &old.id, Some(&new.id)).unwrap();
        assert!(diff.changes.is_empty(), "{:?}", diff.changes);
        assert!(diff.sources.iter().any(|r| r.source == Source::Store && r.unknown));
    }
    let one = snapshots::inspect(&other, &b.id, None).unwrap();
    assert!(one.sources.iter().any(|r| r.source == Source::Store && r.before.status == Status::Unavailable));
    assert!(one.sources.iter().any(|r| r.before.status == Status::Partial && r.unknown));
}

#[test]
fn redirected_manager_root_is_unavailable_and_not_followed() {
    let f = Fixture::new();
    let base = sandbox::managers_dir(&f.env);
    let root = base.join("scoop-global");
    fs::create_dir_all(root.join(r"apps\demo")).unwrap();
    let a = snapshots::create(&f.env).unwrap();

    let moved = base.join("moved");
    fs::rename(&root, &moved).unwrap();
    fs::create_dir_all(moved.join(r"apps\redirected")).unwrap();
    paths::make_junction(&root, &moved).unwrap();
    let b = snapshots::create(&f.env).unwrap();

    let diff = snapshots::inspect(&f.env, &a.id, Some(&b.id)).unwrap();
    assert!(diff.changes.is_empty());
    let global = diff.sources.iter().find(|r| r.source == Source::ScoopGlobal).unwrap();
    assert!(global.unknown && global.before.count == 1);
    let inaccessible = global.after.unwrap();
    assert_eq!((inaccessible.status, inaccessible.count), (Status::Unavailable, 0));
}
