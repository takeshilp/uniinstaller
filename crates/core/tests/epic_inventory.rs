//! Synthetic manifests only. Do not query a desktop registry or client outside the fixture.
mod common;
use common::Fixture;
use serde_json::json;
use std::fs::{self, File};
use std::os::windows::fs::{OpenOptionsExt, symlink_file};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use uni_core::env::{Env, SANDBOX_MARKER};
use uni_core::launcher::epic::{
    inventory::{Issue, Problem::*, Report, Status, read},
    links::{Group, Reason},
};
use uni_core::{inventory, paths};
use windows::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

fn data(f: &Fixture) -> PathBuf {
    f.root.join(r"pd\Epic\EpicGamesLauncher\Data\Manifests")
}

fn fixture() -> Fixture {
    let f = Fixture::new();
    fs::create_dir_all(data(&f)).unwrap();
    f
}

fn item(n: usize) -> Vec<u8> {
    json!({
        "FormatVersion": 0, "bIsApplication": true, "bIsExecutable": true,
        "bIsIncompleteInstall": false, "bNeedsValidation": false,
        "AppCategories": ["games", "applications"],
        "AppName": format!("Sample{n}"), "MainGameAppName": format!("Sample{n}"),
        "CatalogNamespace":"Sample", "CatalogItemId":format!("{n:032x}"),
        "DisplayName": format!("Invented Game {n}"), "AppVersionString":"1.0",
        "InstallLocation": format!(r"Q:\Invented{n}\Game"),
        "LaunchCommand":"PRIVATE_FIXTURE", "InstallSessionId":"NEVER_RETURN"
    })
    .to_string()
    .into_bytes()
}

fn run(f: &Fixture) -> Report {
    read(&f.env, Some(&[]), &AtomicBool::new(false)).unwrap()
}

#[test]
fn absent_empty_partial_and_error_are_distinct() {
    let f = Fixture::new();
    fs::create_dir_all(f.root.join("pd")).unwrap();
    assert_eq!(run(&f).status, Status::Absent);
    fs::create_dir_all(data(&f)).unwrap();
    fs::write(data(&f).join("unrelated.json"), item(1)).unwrap();
    fs::create_dir(data(&f).join("nested")).unwrap();
    fs::write(data(&f).join(r"nested\other.item"), item(2)).unwrap();
    assert_eq!(run(&f).status, Status::Empty);
    fs::write(data(&f).join("damaged.item"), b"{").unwrap();
    let partial = run(&f);
    assert_eq!(partial.status, Status::Partial);
    assert!(partial.rows.is_empty());
    assert_eq!(
        partial.issues,
        [Issue {
            source: Some(1),
            reason: Corrupt
        }]
    );
    fs::rename(data(&f), f.root.join("Moved")).unwrap();
    fs::write(data(&f), b"inert").unwrap();
    assert_eq!(run(&f).status, Status::Error);
}

#[test]
fn two_libraries_stable_ordinals_and_no_change_to_inventory_or_commands() {
    let f = fixture();
    let locations = ["LibraryA", "LibraryB"].map(|name| f.root.join(name).join("Game"));
    for (i, name) in [(1, "z.item"), (0, "A.ITEM")] {
        fs::create_dir_all(&locations[i]).unwrap();
        let mut value: serde_json::Value = serde_json::from_slice(&item(i)).unwrap();
        value["InstallLocation"] = json!(locations[i]);
        fs::write(data(&f).join(name), value.to_string()).unwrap();
    }
    let before = common::snapshot(&f);
    let shown = inventory::list_programs(&f.env, false).unwrap();
    let all = inventory::list_programs(&f.env, true).unwrap();
    let mut snapshot = all.clone();
    snapshot[0].install_location = Some(locations[1].clone());
    let report = read(&f.env, Some(&snapshot), &AtomicBool::new(false)).unwrap();
    assert_eq!(report.status, Status::Complete, "{:?}", report.issues);
    assert_eq!(report.rows.len(), 2);
    assert_eq!(report.rows[0].title, "Invented Game 0");
    assert_eq!(report.rows[0].source, 1);
    assert_eq!(report.rows[0].group, Group::ClientOnly);
    assert_eq!(report.rows[1].reason, Reason::RegistrationUnverified);
    assert_eq!(
        read(&f.env, Some(&snapshot), &AtomicBool::new(false)).unwrap(),
        report
    );
    let no_list = read(&f.env, None, &AtomicBool::new(false)).unwrap();
    assert_eq!(no_list.status, Status::Partial);
    assert_eq!(
        no_list.issues,
        [Issue {
            source: None,
            reason: DesktopUnavailable
        }]
    );
    assert!(
        no_list
            .rows
            .iter()
            .all(|row| row.reason == Reason::DesktopUnavailable)
    );
    let text = serde_json::to_string(&report).unwrap();
    for forbidden in [
        "ITEM",
        "LibraryA",
        "LibraryB",
        "PRIVATE_FIXTURE",
        "NEVER_RETURN",
        "HKCU",
        "cmd.exe",
        "InstallLocation",
        "Sample",
        "uninstall",
    ] {
        assert!(!text.contains(forbidden));
    }
    assert_eq!(shown, inventory::list_programs(&f.env, false).unwrap());
    assert_eq!(all, inventory::list_programs(&f.env, true).unwrap());
    assert_eq!(before, common::snapshot(&f));
}

#[test]
fn refusing_an_unsafe_or_redirected_root_never_falls_back_to_another_source() {
    let mut f = fixture();
    let outside = f.second_dir().join("Outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("foreign.item"), item(8)).unwrap();
    let dir = data(&f);
    fs::rename(&dir, f.root.join("Original")).unwrap();
    paths::make_junction(&dir, &outside).unwrap();
    let report = run(&f);
    assert_eq!(report.status, Status::Error);
    assert_eq!(report.issues[0].reason, UnsafeSource);
    assert!(report.rows.is_empty());
    f.env.folders.raw.insert("ProgramData", outside.clone());
    f.env.folders.named.insert("ProgramData", outside);
    assert_eq!(run(&f).status, Status::Error);
    f.env
        .folders
        .raw
        .insert("ProgramData", PathBuf::from(r"\\example.invalid\test"));
    assert_eq!(run(&f).status, Status::Error);
    f.env.sandbox_scope = None;
    assert_eq!(run(&f).status, Status::Error);
}

#[test]
fn bad_names_and_links_cannot_hide_a_good_record_or_expose_outside_data() {
    let f = fixture();
    let dir = data(&f);
    let outside = f.second_dir().join("outside.item");
    fs::write(&outside, item(99)).unwrap();
    fs::hard_link(&outside, dir.join("hard.item")).unwrap();
    paths::make_junction(&dir.join("junction.item"), f.second_dir()).unwrap();
    fs::create_dir(dir.join("directory.item")).unwrap();
    fs::write(dir.join("bad.name.item"), item(2)).unwrap();
    fs::write(dir.join(format!("{}.item", "a".repeat(65))), item(3)).unwrap();
    fs::write(dir.join(format!("{}.item", "b".repeat(64))), item(4)).unwrap();
    fs::write(dir.join("unknown.item"), br#"{"unknown":true}"#).unwrap();
    let report = run(&f);
    assert_eq!(report.status, Status::Partial);
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].title, "Invented Game 4");
    assert_eq!(
        report
            .issues
            .iter()
            .filter(|x| x.reason == UnsafeEntry)
            .count(),
        5
    );
    assert_eq!(
        report
            .issues
            .iter()
            .filter(|x| x.reason == Unsupported)
            .count(),
        1
    );
}

#[test]
#[ignore = "requires file symlink privilege in an isolated guest"]
fn file_symlink_is_never_followed() {
    let temp = tempfile::tempdir().unwrap();
    let env = Env::sandbox(temp.path(), "epic_symlink");
    fs::write(temp.path().join(SANDBOX_MARKER), b"synthetic").unwrap();
    let dir = env.folders.raw["ProgramData"].join(r"Epic\EpicGamesLauncher\Data\Manifests");
    fs::create_dir_all(&dir).unwrap();
    let target = tempfile::tempdir().unwrap();
    let outside = target.path().join("outside.item");
    fs::write(&outside, item(7)).unwrap();
    symlink_file(&outside, dir.join("link.item")).unwrap();
    fs::write(dir.join("plain.item"), item(1)).unwrap();
    let _locked = File::options()
        .read(true)
        .share_mode(0)
        .open(outside)
        .unwrap();
    let report = read(&env, Some(&[]), &AtomicBool::new(false)).unwrap();
    assert_eq!(report.status, Status::Partial);
    assert_eq!(
        report.issues,
        [Issue {
            source: Some(1),
            reason: UnsafeEntry
        }]
    );
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].title, "Invented Game 1");
}

#[test]
#[ignore = "requires a restricted guest token denied the fixture drive mapping"]
fn denied_drive_query_refuses_the_source() {
    use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
    use windows::core::PCWSTR;

    let f = fixture();
    fs::write(data(&f).join("control.item"), item(1)).unwrap();
    let prefix = f.root.to_str().unwrap().as_bytes();
    assert!(matches!(prefix, [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic()));
    let drive = [u16::from(prefix[0]), u16::from(b':'), 0];
    let mut device = [0; 1024];
    // SAFETY: the name is a NUL-terminated drive letter and device is a writable buffer.
    let length = unsafe { QueryDosDeviceW(PCWSTR(drive.as_ptr()), Some(&mut device)) };
    let code = std::io::Error::last_os_error().raw_os_error();
    assert_eq!((length, code), (0, Some(5)));
    assert_unreadable(&run(&f));
}

fn assert_unreadable(report: &Report) {
    assert_eq!(report.status, Status::Error);
    assert!(report.rows.is_empty());
    assert_eq!(
        serde_json::to_value(report).unwrap(),
        json!({
            "status": "error",
            "rows": [],
            "issues": [{"source": null, "reason": "unreadable"}]
        })
    );
}

#[test]
fn inaccessible_source_or_ancestor_discards_previous_results() {
    let f = fixture();
    let dir = data(&f);
    fs::write(dir.join("valid.item"), item(1)).unwrap();
    let expected = run(&f);
    assert_eq!(expected.status, Status::Complete, "{:?}", expected.issues);
    for folder in [&f.root, &dir] {
        let exclusive = File::options()
            .read(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(folder)
            .unwrap();
        assert_unreadable(&run(&f));
        drop(exclusive);
        assert_eq!(run(&f), expected);
    }
}

#[test]
fn locked_file_and_oversized_file_are_local_failures() {
    let f = fixture();
    let dir = data(&f);
    let file = dir.join("a.item");
    fs::write(&file, item(1)).unwrap();
    let _hold = File::options().read(true).share_mode(0).open(file).unwrap();
    for (n, size) in [(2, 16384), (3, 16385)] {
        let mut bytes = item(n);
        bytes.resize(size, b' ');
        fs::write(dir.join(format!("b{n}.item")), bytes).unwrap();
    }
    let report = run(&f);
    assert_eq!(report.status, Status::Partial);
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].source, 2);
    assert_eq!(
        report.issues,
        [
            Issue {
                source: Some(1),
                reason: Unreadable
            },
            Issue {
                source: Some(3),
                reason: FileLimit
            }
        ]
    );
}

#[test]
fn all_entries_count_toward_the_limit_including_folders_and_unrelated_extensions() {
    let f = fixture();
    let dir = data(&f);
    for n in 0..511 {
        fs::write(dir.join(format!("unrelated{n}.txt")), b"").unwrap();
    }
    fs::create_dir(dir.join("folder")).unwrap();
    assert_eq!(run(&f).status, Status::Empty);
    fs::write(dir.join("extra.item"), item(1)).unwrap();
    let report = run(&f);
    assert_eq!(report.status, Status::Partial);
    assert_eq!(
        report.issues,
        [Issue {
            source: None,
            reason: EntryLimit
        }]
    );
    assert!(report.rows.is_empty());
}

#[test]
fn exact_combined_budget_and_one_byte_over() {
    let f = fixture();
    let dir = data(&f);
    for n in 0..256 {
        let mut bytes = item(n);
        bytes.resize(16384, b' ');
        fs::write(dir.join(format!("n{n:03}.item")), bytes).unwrap();
    }
    let start = Instant::now();
    let all = run(&f);
    eprintln!("256 protected manifests, 4 MiB: {:?}", start.elapsed());
    assert_eq!(all.status, Status::Complete);
    assert_eq!(all.rows.len(), 256);
    fs::write(dir.join("zz.item"), b"1").unwrap();
    let truncated = run(&f);
    assert_eq!(truncated.status, Status::Partial);
    assert_eq!(truncated.rows, all.rows);
    assert_eq!(
        truncated.issues,
        [Issue {
            source: Some(257),
            reason: TotalLimit
        }]
    );
}

#[test]
fn largest_entry_count_with_full_byte_budget() {
    let f = fixture();
    let dir = data(&f);
    for n in 0..512 {
        let mut bytes = item(n);
        bytes.resize(8192, b' ');
        fs::write(dir.join(format!("n{n:03}.item")), bytes).unwrap();
    }
    let start = Instant::now();
    let report = run(&f);
    eprintln!("512 protected manifests, 4 MiB: {:?}", start.elapsed());
    assert_eq!(report.status, Status::Complete);
    assert_eq!(report.rows.len(), 512);
}

#[test]
fn cancellation_takes_precedence_over_a_previously_complete_result() {
    let f = fixture();
    fs::write(data(&f).join("game.item"), item(1)).unwrap();
    assert_eq!(run(&f).status, Status::Complete);
    assert_eq!(
        read(&f.env, Some(&[]), &AtomicBool::new(true))
            .unwrap_err()
            .0,
        "READ_CANCELLED"
    );
}

#[test]
fn sandbox_marker_and_source_depth_are_required() {
    let temp = tempfile::tempdir().unwrap();
    let root = paths::canonical(temp.path()).unwrap();
    let read_at = |base: &std::path::Path| {
        let env = Env::sandbox(base, "epic_depth");
        read(&env, Some(&[]), &AtomicBool::new(false)).unwrap()
    };
    assert_eq!(read_at(&root).status, Status::Error);
    fs::write(root.join(SANDBOX_MARKER), b"synthetic").unwrap();
    assert_eq!(read_at(&root).status, Status::Absent);
    let mut at = root;
    while at.components().count() + 5 < 32 {
        at.push("a");
    }
    fs::create_dir_all(&at).unwrap();
    fs::write(at.join(SANDBOX_MARKER), b"synthetic").unwrap();
    assert_eq!(read_at(&at).status, Status::Absent);
    at.push("b");
    fs::create_dir(&at).unwrap();
    fs::write(at.join(SANDBOX_MARKER), b"synthetic").unwrap();
    let over = read_at(&at);
    assert_eq!(over.status, Status::Error);
    assert_eq!(over.issues[0].reason, UnsafeSource);
}
