//! All inputs are synthetic. These tests never enumerate a machine or call a package manager.
use super::*;
use std::fs;
use std::path::Path;
use crate::{msix, paths};

fn item(key: &str, name: &str, version: &str, folder: &str) -> Entry {
    capture::entry(key, name, Some(version), Some(Path::new(folder)), None).unwrap()
}

fn inventory(created_ms: u64, source: Source, rows: Vec<Entry>) -> Snapshot {
    let mut sources = SOURCES.map(|s| (s, Records::new(Status::NotDetected))).into_iter().collect::<BTreeMap<_, _>>();
    sources.insert(source, Records { status: Status::Complete, rows });
    Snapshot { schema: SCHEMA, created_ms, sources }
}

#[test]
fn distinguishes_add_remove_update_and_move_without_inferring_cause() {
    let left = inventory(100, Source::User, vec![
        item("Notes", "Notes", "2.0", r"C:\Notes"),
        item("Paint", "Paint", "5", r"C:\Paint"),
        item("Editor", "Editor", "1", r"C:\Editor"),
        item("Browser", "Browser", "3", r"C:\Browser"),
        item("Viewer", "Viewer", "7", r"C:\Viewer"),
    ]);
    let right = inventory(200, Source::User, vec![
        item("browser", "Browser", "3", r"c:/BROWSER/"),
        item("NOTES", "Notes", "1.5", r"C:\Notes"),
        item("Paint", "Paint", "5", r"D:\Paint"),
        item("Editor", "Editor", "2", r"E:\Editor"),
        item("Player", "Player", "1", ""),
    ]);
    let diff = compare::between(&left, Some(&right));
    assert_eq!(diff.unchanged, 1);
    let kinds: Vec<_> = diff.changes.iter().map(|c| (c.kind, c.moved)).collect();
    assert_eq!(kinds, [(Kind::Updated, true), (Kind::Updated, false), (Kind::Moved, true), (Kind::Added, false), (Kind::Missing, false)]);
    let notes = &diff.changes[1];
    assert_eq!(notes.before[0].version.as_deref(), Some("2.0"));
    assert_eq!(notes.after[0].version.as_deref(), Some("1.5"));
    let reverse = compare::between(&right, Some(&left));
    assert_eq!(reverse.changes[3].kind, Kind::Missing);
    assert_eq!(reverse.changes[4].kind, Kind::Added);
}

#[test]
fn scope_is_part_of_identity_and_a_known_empty_source_is_valid_evidence() {
    let row = item("same", "Kit", "1", "");
    let mut a = inventory(1, Source::Machine32, vec![row.clone()]);
    let mut b = inventory(2, Source::Machine32, vec![]);
    a.sources.insert(Source::User, Records::new(Status::Complete));
    b.sources.insert(Source::User, Records { status: Status::Complete, rows: vec![row] });
    let r = compare::between(&a, Some(&b));
    assert_eq!(r.changes.iter().map(|c| (c.source, c.kind)).collect::<Vec<_>>(),
        [(Source::User, Kind::Added), (Source::Machine32, Kind::Missing)]);
    assert!(!r.sources.iter().any(|c| c.unknown));
}

#[test]
fn never_guesses_a_pair_from_the_name_or_the_position_of_a_twin() {
    let left = inventory(1, Source::User, vec![
        item("key1", "Notes", "1", ""), item("key2", "Notes", "2", ""),
        item("same", "Twin", "1", ""), item("same", "Twin", "3", ""),
        item("text", "Text", "", ""), item("app", "App", "1", ""),
    ]);
    let right = inventory(2, Source::User, vec![
        item("key3", "NOTES", "2", ""), item("same", "Twin", "4", ""),
        item("text", "Text", "2", r"C:\Text"), item("app", "New App", "1", ""),
    ]);
    let r = compare::between(&left, Some(&right));
    assert_eq!(r.changes.len(), 4);
    assert!(r.changes.iter().all(|c| c.kind == Kind::Ambiguous && !c.moved));
    assert_eq!(r.changes.iter().map(|c| c.reason.unwrap()).collect::<Vec<_>>(),
        [Reason::Metadata, Reason::Identity, Reason::Incomplete, Reason::Twins]);
    assert_eq!(r.changes[1].before.len(), 2);
    assert_eq!(r.changes[3].before.len(), 2);
    let mut reordered = inventory(3, Source::User, left.sources[&Source::User].rows.clone());
    reordered.sources.get_mut(&Source::User).unwrap().rows.reverse();
    let same = compare::between(&left, Some(&reordered));
    assert!(same.changes.is_empty());
    assert_eq!(same.unchanged, 6);
}

#[test]
fn a_missing_store_never_reports_thousands_of_removals_or_new_installs() {
    let mut a = inventory(10, Source::User, vec![item("kit", "Kit", "1", "")]);
    let mut b = inventory(20, Source::User, vec![item("kit", "Kit", "2", "")]);
    let rows = (0..5_000).map(|i| {
        let name = format!("Example{i}");
        capture::entry(&name, &name, Some("1"), None, Some(&format!("{name}_1"))).unwrap()
    }).collect();
    a.sources.insert(Source::Store, Records { status: Status::Complete, rows });
    let mut partial = capture::packages(Ok(msix::PackageRead { apps: vec![], dropped: 3 }));
    partial.rows.push(a.sources[&Source::Store].rows[123].clone());
    for unread in [
        capture::packages(Err(Error("private failure text".into()))),
        capture::packages(Ok(msix::PackageRead::default())),
        partial,
        Records::new(Status::NotDetected),
    ] {
        b.sources.insert(Source::Store, unread);
        for (old, new) in [(&a, &b), (&b, &a)] {
            let r = compare::between(old, Some(new));
            assert_eq!(r.changes.len(), 1);
            assert_eq!((r.changes[0].kind, r.changes[0].source), (Kind::Updated, Source::User));
            let gaps = r.sources.iter().filter(|s| s.unknown).collect::<Vec<_>>();
            assert_eq!(gaps.len(), 1);
            assert_eq!(gaps[0].source, Source::Store);
            assert!(!serde_json::to_string(&r).unwrap().contains("private failure text"));
        }
    }
}

fn package(ver: &str, drive: &str, family: &str) -> Records {
    let full_name = format!("Demo.Notes_{ver}_x64__{family}");
    let raw = msix::Raw {
        family: format!("Demo.Notes_{family}"), name: "Demo.Notes".into(), display_name: "Notes".into(),
        arch: "x64".into(), version: ver.into(), installed_path: format!(r"{drive}:\WindowsApps\{full_name}"),
        full_name, ..Default::default()
    };
    let app = msix::to_app(&raw).expect("valid synthetic package");
    capture::packages(Ok(msix::PackageRead { apps: vec![app], dropped: 0 }))
}

#[test]
fn package_family_survives_a_version_folder_change_but_a_different_family_does_not_match() {
    let left = inventory(10, Source::Store, package("1.0.0.0", "C", "abcde12345678").rows);
    for (ver, drive, family, kind) in [
        ("2.0.0.0", "C", "abcde12345678", Kind::Updated),
        ("1.0.0.0", "D", "abcde12345678", Kind::Moved),
        ("2.0.0.0", "C", "abcde23456789", Kind::Ambiguous),
    ] {
        let right = inventory(20, Source::Store, package(ver, drive, family).rows);
        let r = compare::between(&left, Some(&right));
        assert_eq!(r.changes.len(), 1);
        assert_eq!((r.changes[0].kind, r.changes[0].moved), (kind, kind == Kind::Moved));
    }
}

#[test]
fn a_successful_read_of_hidden_packages_is_not_an_outage() {
    let raw = msix::Raw {
        family: "Test.Runtime_abcde12345678".into(), name: "Test.Runtime".into(),
        full_name: "Test.Runtime_1.0.0.0_x64__abcde12345678".into(),
        arch: "x64".into(), version: "1.0.0.0".into(), framework: true, ..Default::default()
    };
    let app = msix::to_app(&raw).expect("valid synthetic framework");
    let hidden = capture::packages(Ok(msix::PackageRead { apps: vec![app], dropped: 0 }));
    assert_eq!(hidden.status, Status::Complete);
    assert!(hidden.rows.is_empty());
}

fn store() -> (tempfile::TempDir, Env, Snapshot) {
    let dir = tempfile::tempdir().unwrap();
    let env = Env::sandbox(dir.path(), "inventory_test");
    let snap = inventory(1000, Source::Store, vec![capture::entry("secret-key", "Notes", Some("1.0"),
        Some(Path::new(r"C:\private\sentinel")), Some("secret-package-family")).unwrap()]);
    (dir, env, snap)
}

#[test]
fn save_reload_compare_and_forget_are_local_and_only_publish_the_requested_data() {
    let (_dir, env, mut s) = store();
    assert!(list(&env).unwrap().is_empty());
    assert!(!env.data_dir.join("snapshots").exists());
    let first = files::save(&env, &s).unwrap();
    assert!(files::save(&env, &s).is_err(), "never overwrite an existing snapshot");
    let folder = env.data_dir.join("snapshots");
    let bytes = fs::read_to_string(folder.join(format!("inventory-{}.json", first.id))).unwrap();
    for forbidden in ["secret-key", "sentinel", "secret-package-family", "private", "uninstall", "publisher", "command"] {
        assert!(!bytes.contains(forbidden));
    }
    s.created_ms += 1;
    s.sources.insert(Source::Store, Records::new(Status::Unavailable));
    let second = files::save(&env, &s).unwrap();
    assert_eq!(list(&env).unwrap(), [second.clone(), first.clone()]);
    let r = inspect(&env, &first.id, None).unwrap();
    let json = serde_json::to_string(&r).unwrap();
    assert!(json.contains("Notes") && !json.contains("identity") && !json.contains("location"));
    let diff = inspect(&env, &first.id, Some(&second.id)).unwrap();
    assert!(diff.sources.iter().any(|c| c.source == Source::Store && c.unknown));
    assert!(diff.changes.is_empty());
    assert_eq!(inspect(&env, &first.id, Some(&first.id)).unwrap_err().0, SAME);
    remove(&env, &first.id).unwrap();
    assert_eq!(list(&env).unwrap(), [second]);
    assert_eq!(inspect(&env, &first.id, None).unwrap_err().0, CHANGED);
}

#[test]
fn refuse_a_replaced_or_linked_file_a_changed_source_set_and_a_redirected_folder() {
    let (dir, env, mut s) = store();
    let id = files::save(&env, &s).unwrap().id;
    let folder = env.data_dir.join("snapshots");
    let file = folder.join(format!("inventory-{id}.json"));
    let other = dir.path().join("unrelated.json");
    fs::write(&other, b"untouched").unwrap();
    for bad in ["..", r"..\unrelated.json", r"\\?\C:\", "1-1-0-..", &format!("{id}:stream")] {
        assert!(inspect(&env, bad, None).is_err());
        assert!(remove(&env, bad).is_err());
    }
    let bytes = fs::read(&file).unwrap();
    s.created_ms += 1;
    fs::write(&file, serde_json::to_vec(&s).unwrap()).unwrap();
    assert_eq!(inspect(&env, &id, None).unwrap_err().0, DAMAGED);
    assert!(remove(&env, &id).is_err());
    s.schema += 1;
    assert!(files::save(&env, &s).is_err());
    s.schema = SCHEMA;
    s.sources.remove(&Source::Store);
    assert!(files::save(&env, &s).is_err());
    fs::write(&file, bytes).unwrap();
    fs::hard_link(&file, dir.path().join("alias")).unwrap();
    assert!(inspect(&env, &id, None).is_err());
    assert!(remove(&env, &id).is_err());
    let away = dir.path().join("away");
    fs::rename(&folder, &away).unwrap();
    paths::make_junction(&folder, &away).unwrap();
    assert!(list(&env).is_err());
    assert!(inspect(&env, &id, None).is_err());
    assert!(remove(&env, &id).is_err());
    let next = inventory(2000, Source::User, vec![]);
    assert!(files::save(&env, &next).is_err());
    assert_eq!(fs::read_dir(away).unwrap().count(), 1);
    assert_eq!(fs::read(other).unwrap(), b"untouched");
}

#[test]
fn incomplete_and_oversized_captures_leave_the_previous_snapshot_intact() {
    let (_dir, env, mut s) = store();
    let first = files::save(&env, &s).unwrap();
    let folder = env.data_dir.join("snapshots");
    let path = |id: &str| folder.join(format!("inventory-{id}.json"));
    let original = fs::read(path(&first.id)).unwrap();
    fs::write(folder.join(format!("inventory-{}.json.tmp", first.id)), b"{").unwrap();
    fs::write(folder.join("inventory-1-2-3-short.json"), b"{}").unwrap();
    assert_eq!(list(&env).unwrap(), std::slice::from_ref(&first));

    s.created_ms += 1;
    let sample = s.sources[&Source::Store].rows[0].clone();
    s.sources.get_mut(&Source::Store).unwrap().rows = vec![sample.clone(); MAX_ROWS + 1];
    assert_eq!(files::save(&env, &s).unwrap_err().0, LIMIT);
    assert_eq!(list(&env).unwrap(), std::slice::from_ref(&first));

    s.sources.get_mut(&Source::Store).unwrap().rows = vec![sample];
    let second = files::save(&env, &s).unwrap();
    let file = path(&second.id);
    fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(MAX_BYTES + 1).unwrap();
    assert_eq!(inspect(&env, &first.id, Some(&second.id)).unwrap_err().0, DAMAGED);
    assert_eq!(remove(&env, &second.id).unwrap_err().0, DAMAGED);
    assert_eq!(fs::metadata(&file).unwrap().len(), MAX_BYTES + 1);
    assert_eq!(fs::read(path(&first.id)).unwrap(), original);
    assert_eq!(inspect(&env, &first.id, None).unwrap().changes.len(), 1);
}
