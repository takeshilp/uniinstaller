//! Other users' profiles (docs/profiles.md): report only. Bob is signed in (his hive stand-in exists), carol is not (her registry is read through a
//! private copy of `users\carol\NTUSER.DAT`); neither is ever touched.
mod common;
use common::Fixture;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::*;
use uni_core::{hive, ops, paths, registry};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn users(f: &Fixture) -> PathBuf {
    f.env.folders.user_profiles.clone().unwrap()
}

fn dir_id(p: &Path) -> String {
    ops::target_key(&Target::Path { path: p.to_path_buf(), kind: PathKind::Dir })
}

fn found_ids(p: &OtherProfile) -> BTreeSet<String> {
    p.found.iter().map(|i| i.id.clone()).collect()
}

fn profile<'a>(plan: &'a Plan, sid: &str) -> &'a OtherProfile {
    plan.other_users.iter().find(|p| p.sid == sid).unwrap_or_else(|| panic!("no profile {sid}: {:#?}", plan.other_users))
}

fn codes(i: &OtherItem) -> Vec<EvidenceCode> {
    i.evidence.iter().map(|e| e.code).collect()
}

/// A ProfileList entry of the sandbox stand-in.
fn entry(f: &Fixture, sid: &str, image: &str, state: Option<u32>) {
    let k = registry::create(&f.env.profile_list.child(sid), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "ProfileImagePath", image, true).unwrap();
    if let Some(s) = state {
        registry::set_dword(&k, "State", s).unwrap();
    }
}

/// Everything below a folder: relative path, size, mtime.
type Snapshot = BTreeMap<String, (u64, Option<std::time::SystemTime>)>;

fn snapshot(root: &Path) -> Snapshot {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let md = fs::symlink_metadata(e.path()).unwrap();
            out.insert(e.path().strip_prefix(root).unwrap().to_string_lossy().to_lowercase(), (md.len(), md.modified().ok()));
            if md.is_dir() {
                stack.push(e.path());
            }
        }
    }
    out
}

fn untouched(f: &Fixture) -> (Snapshot, Snapshot, Vec<u8>, RegNode, RegNode) {
    let hive = fs::read(users(f).join(r"carol\NTUSER.DAT")).unwrap();
    (snapshot(&users(f).join("bob")), snapshot(&users(f).join("carol")), hive, registry::capture(&f.env.users).unwrap(), registry::capture(&f.env.profile_list).unwrap())
}

/// Nothing of a hive copy stays behind.
fn no_copies(f: &Fixture) {
    let d = f.env.data_dir.join(hive::WORK_DIR);
    assert!(!d.exists() || fs::read_dir(&d).unwrap().next().is_none(), "a copy was left in {d:?}");
}

/// Carol's hive file and its logs are replaced by `bytes` (or removed).
fn set_carol_hive(f: &Fixture, bytes: Option<&[u8]>) {
    let file = users(f).join(r"carol\NTUSER.DAT");
    for log in ["", ".LOG1", ".LOG2"] {
        let _ = fs::remove_file(format!("{}{log}", file.display()));
    }
    if let Some(b) = bytes {
        fs::write(&file, b).unwrap();
    }
}

#[test]
fn reports_other_users_and_offers_nothing_there() {
    let f = Fixture::new();
    let plan = ops::preview(&f.env, NOTES).unwrap();
    assert_eq!(plan.other_users.iter().map(|p| p.sid.as_str()).collect::<Vec<_>>(), [BOB_SID, CAROL_SID]);
    let (bob_dir, carol_dir) = (users(&f).join("bob"), users(&f).join("carol"));
    let rel = |p: &Path, s: &str| p.join(s);

    let bob = profile(&plan, BOB_SID);
    assert_eq!((bob.path.as_path(), bob.folders, bob.registry), (bob_dir.as_path(), ProfileAccess::Read, ProfileAccess::Read), "{bob:#?}");
    assert!(bob.detail.is_none() && bob.own_copy.is_none());
    let roaming = rel(&bob_dir, r"AppData\Roaming\Sandbox Soft\Sandbox Notes");
    let key = Target::RegKey { key: f.env.users.child(BOB_SID).child(r"Software\Sandbox Soft\Sandbox Notes") };
    let run = Target::RegValue { key: f.env.users.child(BOB_SID).child(r"Software\Microsoft\Windows\CurrentVersion\Run"), name: "SandboxNotes".into() };
    let want: BTreeSet<String> = [dir_id(&roaming), dir_id(&rel(&bob_dir, r"AppData\Local\Sandbox Soft\Sandbox Notes")), ops::target_key(&key), ops::target_key(&run)].into();
    assert_eq!(found_ids(bob), want, "{bob:#?}");
    let item = |id: &str| bob.found.iter().find(|i| i.id == id).unwrap();
    let c = codes(item(&dir_id(&roaming)));
    assert!(c.contains(&EvidenceCode::ExactName) && c.contains(&EvidenceCode::PublisherMatch) && c.contains(&EvidenceCode::UserDataLikely), "{c:?}");
    assert_eq!(item(&dir_id(&roaming)).size, 2 + 4, "settings.json and the save");
    assert!(codes(item(&ops::target_key(&key))).contains(&EvidenceCode::RefersToInstallDir));
    assert!(codes(item(&ops::target_key(&run))).contains(&EvidenceCode::RefersToInstallDir));

    // Carol is signed out: her registry is read from a private copy of her hive file.
    let carol = profile(&plan, CAROL_SID);
    assert_eq!((carol.path.as_path(), carol.folders, carol.registry), (carol_dir.as_path(), ProfileAccess::Read, ProfileAccess::Read), "{carol:#?}");
    assert!(carol.detail.is_none() && carol.own_copy.is_none());
    let ckey = Target::RegKey { key: f.env.users.child(CAROL_SID).child(r"Software\Sandbox Soft\Sandbox Notes") };
    let crun = Target::RegValue { key: f.env.users.child(CAROL_SID).child(r"Software\Microsoft\Windows\CurrentVersion\Run"), name: "SandboxNotes".into() };
    let croaming = dir_id(&rel(&carol_dir, r"AppData\Roaming\Sandbox Soft\Sandbox Notes"));
    assert_eq!(found_ids(carol), [croaming, ops::target_key(&ckey), ops::target_key(&crun)].into(), "{carol:#?}");
    let citem = |t: &Target| carol.found.iter().find(|i| i.id == ops::target_key(t)).unwrap();
    assert!(codes(citem(&ckey)).contains(&EvidenceCode::RefersToInstallDir));
    assert!(codes(citem(&crun)).contains(&EvidenceCode::RefersToInstallDir));
    no_copies(&f);

    // Nothing there is a candidate: not a path in either profile, not a key in the Users stand-in.
    for c in &plan.candidates {
        match &c.target {
            Target::Path { path, .. } => assert!(!paths::is_inside(path, &bob_dir) && !paths::is_inside(path, &carol_dir), "{path:?}"),
            Target::RegKey { key } | Target::RegValue { key, .. } | Target::RegRevert { key, .. } => assert!(key.below(&f.env.users).is_none(), "{key:?}"),
            _ => {}
        }
    }
    let back: Plan = serde_json::from_str(&serde_json::to_string(&plan).unwrap()).unwrap();
    assert_eq!(back, plan);
}

#[test]
fn skipped_and_unlisted_profiles() {
    let f = Fixture::new();
    let u = users(&f);
    let sid = |n: u32| format!("S-1-5-21-1000-1000-1000-{n}");
    let outside = f.second_dir().join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    paths::make_junction(&u.join("jx"), &outside).unwrap();
    let p = |name: &str| u.join(name).to_string_lossy().to_string();
    // not listed: our own folder, a service account
    entry(&f, &sid(1201), &p("me"), None);
    entry(&f, "S-1-5-18", &p("bob"), None);
    // a .bak pair, a temporary and a mandatory profile, a missing folder, a junction, an unresolvable variable, a second SID for bob's folder
    entry(&f, &sid(1301), &p("bob2"), None);
    entry(&f, &format!("{}.bak", sid(1301)), &p("bob2"), None);
    entry(&f, &sid(1302), &p("bob"), Some(0x800));
    entry(&f, &sid(1303), &p("bob"), Some(0x1));
    entry(&f, &sid(1304), &p("missing"), None);
    entry(&f, &sid(1305), &p("jx"), None);
    entry(&f, &sid(1306), r"%USERPROFILE%\x", None);
    entry(&f, &sid(1103), &p("bob"), None);
    let plan = ops::preview(&f.env, NOTES).unwrap();
    let sids: Vec<&str> = plan.other_users.iter().map(|p| p.sid.as_str()).collect();
    assert!(!sids.contains(&sid(1201).as_str()) && !sids.contains(&"S-1-5-18"), "{sids:?}");
    assert_eq!(sids.iter().filter(|s| s.starts_with(&sid(1301))).count(), 1, "the .bak twin is not listed");
    let why = |n: u32| {
        let pr = profile(&plan, &sid(n));
        assert_eq!((pr.folders, pr.registry), (ProfileAccess::Skipped, ProfileAccess::Skipped), "{pr:#?}");
        assert!(pr.found.is_empty());
        pr.detail.clone().unwrap()
    };
    assert!(why(1301).contains(".bak"));
    assert!(why(1302).contains("temporary"));
    assert!(why(1303).contains("mandatory"));
    assert!(why(1304).starts_with("the folder cannot be read"), "{}", why(1304));
    assert!(why(1305).contains("not a folder"));
    assert!(why(1306).contains("cannot resolve"));
    assert!(why(1103).contains("same folder"));
    assert_eq!(profile(&plan, BOB_SID).found.len(), 4, "bob is listed once, from his own entry");
}

#[test]
fn own_copy_hides_findings() {
    let f = Fixture::new();
    let k = registry::create(&f.env.users.child(BOB_SID).child(UNINSTALL).child("BobNotes"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", "Sandbox Notes 2.0", false).unwrap();
    let plan = ops::preview(&f.env, NOTES).unwrap();
    let bob = profile(&plan, BOB_SID);
    assert_eq!(bob.own_copy.as_deref(), Some("Sandbox Notes 2.0"), "{bob:#?}");
    assert!(bob.found.is_empty());
    assert_eq!((bob.folders, bob.registry), (ProfileAccess::Read, ProfileAccess::Read));
    let carol = profile(&plan, CAROL_SID);
    assert!(carol.own_copy.is_none() && carol.found.len() == 3, "{carol:#?}");
}

#[test]
fn signed_out_hive_problems() {
    let f = Fixture::new();
    let roaming = dir_id(&users(&f).join(r"carol\AppData\Roaming\Sandbox Soft\Sandbox Notes"));
    // a hive file that is not a hive: the registry is Skipped with a reason, the folder findings stay
    set_carol_hive(&f, Some(&[0xAB; 64 * 1024]));
    let plan = ops::preview(&f.env, NOTES).unwrap();
    let carol = profile(&plan, CAROL_SID);
    assert_eq!((carol.folders, carol.registry), (ProfileAccess::Read, ProfileAccess::Skipped), "{carol:#?}");
    assert!(carol.detail.is_some());
    assert_eq!(found_ids(carol), [roaming.clone()].into(), "{carol:#?}");
    no_copies(&f);
    // no hive file at all
    set_carol_hive(&f, None);
    let plan = ops::preview(&f.env, NOTES).unwrap();
    let carol = profile(&plan, CAROL_SID);
    assert_eq!(carol.registry, ProfileAccess::Skipped, "{carol:#?}");
    assert!(carol.detail.as_deref().unwrap().contains("NTUSER.DAT"), "{carol:#?}");
    assert_eq!(found_ids(carol), [roaming].into());
    // her own per-user copy of the program is found inside the copy of her hive
    hive::create_new(&users(&f).join(r"carol\NTUSER.DAT"), |root| {
        registry::set_string(&root.create_subkey(format!(r"{UNINSTALL}\CarolNotes"))?.0, "DisplayName", "Sandbox Notes", false)
    })
    .unwrap();
    let plan = ops::preview(&f.env, NOTES).unwrap();
    let carol = profile(&plan, CAROL_SID);
    assert_eq!(carol.own_copy.as_deref(), Some("Sandbox Notes"), "{carol:#?}");
    assert!(carol.found.is_empty() && carol.registry == ProfileAccess::Read);
    no_copies(&f);
}

#[test]
fn a_name_another_program_uses_is_not_reported() {
    let f = Fixture::new();
    let dup = users(&f).join(r"bob\AppData\Roaming\Sandbox Notes");
    fs::create_dir_all(&dup).unwrap();
    fs::write(dup.join("a.ini"), b"x").unwrap();
    let plan = ops::preview(&f.env, NOTES).unwrap();
    assert!(found_ids(profile(&plan, BOB_SID)).contains(&dir_id(&dup)), "a folder named after the program is reported");
    // Another listed program with the same display name claims that settings folder.
    let k = registry::create(&f.env.uninstall_roots[0].child("SandboxNotesTwin"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", "Sandbox Notes", false).unwrap();
    let plan = ops::preview(&f.env, NOTES).unwrap();
    assert!(!found_ids(profile(&plan, BOB_SID)).contains(&dir_id(&dup)), "{:#?}", profile(&plan, BOB_SID));
    assert_eq!(profile(&plan, BOB_SID).found.len(), 4, "the other findings stay");
}

#[test]
fn forced_removal_has_no_section() {
    let f = Fixture::new();
    let bob = users(&f).join(r"bob\AppData\Roaming\Sandbox Portable");
    fs::create_dir_all(&bob).unwrap();
    fs::write(bob.join("settings.ini"), b"x").unwrap();
    let pd = portable_dir(&f.env);
    let op = ops::begin_forced(&f.env, &pd.join("portable.exe"), "Sandbox Portable", None, Some(&pd.join("unins000.cmd"))).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert!(op.plan.as_ref().unwrap().other_users.is_empty());
    let json = serde_json::to_string(op.plan.as_ref().unwrap()).unwrap();
    assert!(!json.contains("otherUsers"), "the field is absent from the JSON when empty");
}

#[test]
fn apply_and_restore_never_touch_other_profiles() {
    let f = Fixture::new();
    let before = untouched(&f);
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert_eq!(op.plan.as_ref().unwrap().other_users.len(), 2);
    assert_eq!(untouched(&f), before, "after the scan");
    no_copies(&f);
    let ids: Vec<String> = op.plan.as_ref().unwrap().candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect();
    assert!(ids.len() >= 10);
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(applied.items.iter().all(|i| i.status == ItemStatus::Removed), "{:#?}", applied.items);
    assert_eq!(untouched(&f), before, "after apply");
    ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(untouched(&f), before, "after restore");
}

#[test]
fn a_zone_redirected_into_another_profile_is_blocked() {
    let f = Fixture::new();
    // A same-user User Shell Folders write that points AppData into bob's profile would make it a zone.
    let bob = users(&f).join(r"bob\AppData\Roaming");
    let mut env = f.env.clone();
    env.folders.app_data.push(bob.clone());
    let plan = ops::preview(&env, NOTES).unwrap();
    let c = plan.candidates.iter().find(|c| matches!(&c.target, Target::Path { path, .. } if paths::is_inside(path, &bob))).expect("the redirected zone is searched");
    assert!(c.blocks.iter().any(|b| b.code == BlockCode::ProtectedPath), "{c:#?}");
    assert!(!c.selected);
}
