//! Only synthetic records and the existing disposable sandbox. No launcher is started.
mod common;
use common::Fixture;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use uni_core::launcher::epic::{
    Budget, Record,
    links::{Evidence, Group, Installation, Reason::*, Row, compare},
};
use uni_core::model::InstalledApp;
use uni_core::{inventory, paths, registry};
use winreg::enums::KEY_ALL_ACCESS;

const ITEM: &str = "0123456789abcdef0123456789abcdef";
const KEY: &str = "HKCU64:TestDesktop";

fn record(n: usize, game: &str, path: &Path) -> Record {
    let value = json!({
        "FormatVersion": 0, "bIsApplication": true, "bIsExecutable": true,
        "bIsIncompleteInstall": false, "bNeedsValidation": false,
        "AppCategories": ["games", "applications"],
        "AppName": game, "MainGameAppName": game,
        "CatalogNamespace": "Sample", "CatalogItemId": ITEM,
        "DisplayName": "Fictional Game", "AppVersionString": "1.0",
        "InstallLocation": path, "LaunchCommand": "NEVER_DISPLAY"
    });
    Budget::default()
        .parse(n, value.to_string().as_bytes())
        .unwrap()
}

fn directory(f: &Fixture, relative: &str) -> PathBuf {
    let path = f.root.join(relative);
    fs::create_dir_all(&path).unwrap();
    path
}

fn register(f: &Fixture, key: &str, path: &Path, hidden: bool) {
    let key = registry::create(&f.env.uninstall_roots[0].child(key), KEY_ALL_ACCESS).unwrap();
    for (name, value) in [
        ("DisplayName", "Fictional Game"),
        ("Publisher", "Fictional Publisher"),
        ("InstallLocation", path.to_str().unwrap()),
        ("UninstallString", "INERT_DESKTOP_TEXT"),
    ] {
        registry::set_string(&key, name, value, false).unwrap();
    }
    registry::set_dword(&key, "EstimatedSize", 100).unwrap();
    if hidden {
        registry::set_dword(&key, "SystemComponent", 1).unwrap();
    }
}

fn install<'a>(folder: &'a Path, game: &'a str, registration: Option<&'a str>) -> Installation<'a> {
    let root = folder.parent().unwrap();
    Installation {
        identity: ("Sample", ITEM, game),
        library: (root, paths::file_id(root).unwrap()),
        folder: (folder, paths::file_id(folder).unwrap()),
        registration,
    }
}

fn run(
    f: &Fixture,
    records: &[Record],
    apps: &[InstalledApp],
    installations: &[Installation<'_>],
) -> Vec<Row> {
    compare(
        records,
        Evidence::Sandbox {
            env: &f.env,
            apps,
            installations,
        },
    )
}

#[test]
fn exact_links_keep_equal_titles_separate_and_the_inventory_unchanged() {
    let f = Fixture::new();
    let a = directory(&f, r"Library\Game");
    let b = directory(&f, r"Library\GameExtra");
    register(&f, "TestDesktop", &a, false);
    register(&f, "Second", &b, true);
    let mut installs = [
        install(&a, "A", Some(KEY)),
        install(&b, "B", Some("HKCU64:Second")),
    ];
    let mut apps = inventory::list_programs(&f.env, true).unwrap();
    let visible = inventory::list_programs(&f.env, false).unwrap();
    let before = common::snapshot(&f);
    let mut records = [
        record(20, "A", Path::new(&paths::norm(&a).replace('\\', "/"))),
        record(10, "B", &b),
    ];
    let rows = run(&f, &records, &apps, &installs);
    assert_eq!(rows.iter().map(|r| r.source).collect::<Vec<_>>(), [10, 20]);
    assert!(
        rows.iter()
            .all(|r| r.group == Group::Confirmed && r.reason == Matched)
    );
    assert_eq!(
        serde_json::to_value(&rows[0]).unwrap(),
        json!({
            "source": 10, "title": "Fictional Game", "version": "1.0", "incomplete": false,
            "group": "confirmed", "reason": "matched"
        })
    );
    records.reverse();
    apps.reverse();
    installs.reverse();
    assert_eq!(run(&f, &records, &apps, &installs), rows);
    apps.reverse();
    assert_eq!(inventory::list_programs(&f.env, true).unwrap(), apps);
    assert_eq!(inventory::list_programs(&f.env, false).unwrap(), visible);
    assert_eq!(common::snapshot(&f), before);
}

#[test]
fn ordinary_lists_convey_only_observations_and_never_promote_a_path_or_name() {
    let f = Fixture::new();
    let folder = directory(&f, r"Library\Game");
    register(&f, "TestDesktop", &folder, false);
    let apps = inventory::list_programs(&f.env, true).unwrap();
    let mut records = [record(1, "A", &folder)];
    let row = compare(&records, Evidence::Unavailable).remove(0);
    assert_eq!(
        (row.group, row.reason),
        (Group::Incomplete, DesktopUnavailable)
    );
    let row = compare(&records, Evidence::Limited(&apps)).remove(0);
    assert_eq!(
        (row.group, row.reason),
        (Group::Incomplete, RegistrationUnverified)
    );
    let other = record(2, "B", Path::new(r"Q:\MadeUp\Game"));
    let row = compare(&[other], Evidence::Limited(&apps)).remove(0);
    assert_eq!(
        (row.group, row.reason),
        (Group::ClientOnly, NoIndependentLibrary)
    );
    let known = install(&folder, "A", None);
    assert_eq!(
        run(&f, &records, &apps, &[known])[0].reason,
        RegistrationUnverified
    );
    records[0].incomplete = true;
    let r = run(&f, &records, &apps, &[install(&folder, "A", Some(KEY))]).remove(0);
    assert_eq!(
        (r.group, r.reason, r.incomplete),
        (Group::Incomplete, InstallPending, true)
    );
}

#[test]
fn stale_and_duplicate_manifests_are_kept_without_a_winner() {
    let f = Fixture::new();
    let a = directory(&f, r"First\Game");
    let b = directory(&f, r"Second\Game");
    register(&f, "TestDesktop", &a, false);
    let apps = inventory::list_programs(&f.env, true).unwrap();
    let installs = [install(&a, "A", Some(KEY)), install(&b, "A", None)];
    for other in [
        record(2, "A", &b),
        record(2, "A", &a),
        record(2, "B", &a),
        record(1, "B", &b),
        record(2, "B", &a.join("nested")),
    ] {
        let mut records = [record(1, "A", &a), other];
        let result = run(&f, &records, &apps, &installs);
        assert_eq!(result.len(), 2);
        assert!(
            result
                .iter()
                .all(|r| r.group == Group::Ambiguous && r.reason == ConflictingManifests)
        );
        records.reverse();
        assert_eq!(run(&f, &records, &apps, &installs), result);
    }
    let one = [record(1, "A", &a)];
    assert_eq!(
        run(&f, &one, &apps, &installs)[0].reason,
        ConflictingLibraries
    );
    assert_eq!(
        run(&f, &one, &apps, &[installs[1], installs[0]])[0].reason,
        ConflictingLibraries
    );
}

#[test]
fn stale_registration_and_moved_directory_are_rechecked_on_each_read() {
    let f = Fixture::new();
    let old = directory(&f, r"First\Game");
    let new = directory(&f, "Second").join("Game");
    register(&f, "TestDesktop", &old, false);
    let apps = inventory::list_programs(&f.env, true).unwrap();
    let old_install = [install(&old, "A", Some(KEY))];
    let records = [record(1, "A", &old)];
    assert_eq!(run(&f, &records, &apps, &old_install)[0].reason, Matched);
    let lost = run(&f, &records, &[], &old_install).remove(0);
    assert_eq!(
        (lost.group, lost.reason),
        (Group::ClientOnly, NoRegistrationObserved)
    );
    fs::rename(&old, &new).unwrap();
    let moved = [install(&new, "A", Some(KEY))];
    assert_eq!(
        run(&f, &records, &apps, &old_install)[0].reason,
        DirectoryUnavailable
    );
    assert_eq!(
        run(&f, &records, &apps, &moved)[0].reason,
        ConflictingLibraries
    );
    let current = [record(2, "A", &new)];
    assert_eq!(
        run(&f, &current, &apps, &moved)[0].reason,
        ConflictingRegistrations
    );
    register(&f, "TestDesktop", &new, false);
    let fresh = inventory::list_programs(&f.env, true).unwrap();
    assert_eq!(run(&f, &current, &fresh, &moved)[0].reason, Matched);
}

#[test]
fn every_identity_field_and_the_registration_source_must_agree() {
    let f = Fixture::new();
    let folder = directory(&f, r"Library\Game");
    register(&f, "TestDesktop", &folder, false);
    let mut apps = inventory::list_programs(&f.env, true).unwrap();
    let original = install(&folder, "A", Some(KEY));
    let records = [record(1, "A", &folder)];
    for identity in [
        ("sample", ITEM, "A"),
        ("Sample", "fedcba9876543210fedcba9876543210", "A"),
        ("Sample", ITEM, "a"),
    ] {
        assert_eq!(
            run(
                &f,
                &records,
                &apps,
                &[Installation {
                    identity,
                    ..original
                }]
            )[0]
            .reason,
            ConflictingLibraries
        );
    }
    let other = Installation {
        registration: Some("HKCU64:Another"),
        ..original
    };
    assert_eq!(
        run(&f, &records, &apps, &[other])[0].reason,
        ConflictingRegistrations
    );
    let i = apps.iter().position(|a| a.id == KEY).unwrap();
    let mut hidden = apps[i].clone();
    hidden.id = "HKCU64:Hidden".into();
    hidden.hidden = Some(uni_core::model::HiddenReason::SystemComponent);
    apps.push(hidden);
    assert_eq!(
        run(&f, &records, &apps, &[original])[0].reason,
        ConflictingRegistrations
    );
    apps.reverse();
    assert_eq!(
        run(&f, &records, &apps, &[original])[0].reason,
        ConflictingRegistrations
    );
    apps.reverse();
    apps.pop();
    apps[i]
        .sources
        .push(f.env.uninstall_roots[1].child("Other"));
    assert_eq!(
        run(&f, &records, &apps, &[original])[0].reason,
        ConflictingRegistrations
    );
}

#[test]
fn a_foreign_registration_root_and_a_conflicting_library_id_cannot_be_ignored() {
    let f = Fixture::new();
    let a = directory(&f, r"Library\A");
    let b = directory(&f, r"Library\B");
    register(&f, "TestDesktop", &a, false);
    let records = [record(1, "A", &a)];
    let mut apps = inventory::list_programs(&f.env, true).unwrap();
    let first = install(&a, "A", Some(KEY));
    let mut second = install(&b, "B", None);
    second.library.1.index ^= 1;
    let contradictory = run(&f, &records, &apps, &[first, second])[0].reason;
    let row = apps.iter_mut().find(|app| app.id == KEY).unwrap();
    row.sources[0].path = r"Software\Foreign\TestDesktop".into();
    let foreign = run(&f, &records, &apps, &[first])[0].reason;
    assert_eq!(
        (contradictory, foreign),
        (ConflictingLibraries, ConflictingRegistrations)
    );
}

#[test]
fn refuse_a_replaced_library_even_when_the_game_itself_has_not_changed() {
    let f = Fixture::new();
    let folder = directory(&f, r"Library\Game");
    let original = install(&folder, "A", None);
    let records = [record(1, "A", &folder)];
    let check = |i| run(&f, &records, &[], &[i]).remove(0).reason;
    let mut wrong_volume = original;
    wrong_volume.folder.1.volume ^= 1;
    assert_eq!(check(wrong_volume), DirectoryChanged);
    fs::rename(original.library.0, f.root.join("Old")).unwrap();
    assert_eq!(check(original), DirectoryUnavailable);
    fs::create_dir(original.library.0).unwrap();
    fs::rename(f.root.join(r"Old\Game"), &folder).unwrap();
    assert_eq!(paths::file_id(&folder).unwrap(), original.folder.1);
    assert_eq!(check(original), DirectoryChanged);
    let refreshed = install(&folder, "A", None);
    fs::rename(&folder, f.root.join("Moved")).unwrap();
    fs::create_dir(&folder).unwrap();
    assert_eq!(check(refreshed), DirectoryChanged);
}

#[test]
fn no_network_devices_escape_or_probes_outside_the_sandbox() {
    let mut f = Fixture::new();
    let folder = directory(&f, r"Library\Game");
    let mut sample = install(&folder, "A", None);
    let records = [record(1, "A", &folder)];
    for invalid in [
        r"\\example.invalid\share",
        r"\\?\C:\Data",
        r"\\.\NUL",
        r"Q:\Wrong",
        r"C:\..\Other",
        r"C:\aux",
        r"C:\Name:stream",
    ] {
        sample.library.0 = Path::new(invalid);
        assert_eq!(run(&f, &records, &[], &[sample])[0].reason, UnsafeLocation);
    }
    let other = f.second_dir().join("Outside");
    fs::create_dir(&other).unwrap();
    let outside = install(&other, "B", None);
    assert_eq!(
        run(&f, &[record(1, "B", &other)], &[], &[outside])[0].reason,
        UnsafeLocation
    );
    let valid = [install(&folder, "A", None)];
    f.env.sandbox = false;
    assert_eq!(run(&f, &records, &[], &valid)[0].reason, UnsafeLocation);
    f.env.sandbox = true;
}

#[test]
fn junctions_are_ambiguous_even_with_matching_destination_ids() {
    let f = Fixture::new();
    let target = directory(&f, r"Other\Game");
    let library = f.root.join("Linked");
    let location = library.join("Game");
    paths::make_junction(&library, target.parent().unwrap()).unwrap();
    let real = install(&target, "A", None);
    let alias = Installation {
        library: (&library, real.library.1),
        folder: (&location, real.folder.1),
        ..real
    };
    let row = run(&f, &[record(1, "A", &location)], &[], &[alias]).remove(0);
    assert_eq!((row.group, row.reason), (Group::Ambiguous, UnsafeLocation));
    let parent = directory(&f, "Plain");
    let link = parent.join("Alias");
    paths::make_junction(&link, &target).unwrap();
    let alias = Installation {
        library: (&parent, paths::file_id(&parent).unwrap()),
        folder: (&link, real.folder.1),
        ..real
    };
    assert_eq!(
        run(&f, &[record(1, "A", &link)], &[], &[alias])[0].reason,
        UnsafeLocation
    );
}
