#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
mod common;
use common::Fixture;
use uni_core::env::Env;
use uni_core::inventory::{find_app, list_apps, list_programs, list_with_status};
use uni_core::model::*;
use uni_core::sandbox::{self, RUNTIME_FULL, SPARSE_FULL, STORE_NOTES_FAMILY, STORE_NOTES_FULL, SYSTEM_FULL};
use uni_core::{msix, ops, registry};
use winreg::enums::*;

fn with_packages() -> Fixture {
    let f = Fixture::new();
    sandbox::seed_packages(&f.env).unwrap();
    f
}

fn by_name(apps: &[InstalledApp], name: &str) -> InstalledApp {
    apps.iter().find(|a| a.display_name == name).unwrap_or_else(|| panic!("{name} not listed")).clone()
}

#[test]
fn listing_kinds() {
    let f = with_packages();
    let visible = list_apps(&f.env, false).unwrap();
    assert!(visible.iter().any(|a| a.display_name == "Sandbox Store Notes"), "a Store app is listed");
    for hidden in ["Sandbox Runtime", "Sandbox System App", "Sandbox Notes Identity"] {
        assert!(!visible.iter().any(|a| a.display_name == hidden), "{hidden} is hidden");
    }
    let all = list_apps(&f.env, true).unwrap();
    let notes = by_name(&all, "Sandbox Store Notes");
    assert_eq!(notes.id, format!("msix:{STORE_NOTES_FAMILY}"));
    assert!(notes.hidden.is_none() && notes.install_location.is_none() && notes.sources.is_empty() && notes.uninstall_string.is_none() && notes.per_user);
    assert_eq!(notes.publisher.as_deref(), Some("Sandbox Store Vendor"));
    let p = notes.package.as_ref().unwrap();
    assert_eq!((p.full_name.as_str(), p.signature, p.app_ids.as_slice()), (STORE_NOTES_FULL, PackageSignature::Store, ["App".to_string()].as_slice()));
    assert_eq!(notes.install_date.as_deref(), Some("20261201"));
    let hid = |n: &str| by_name(&all, n).hidden;
    assert_eq!(hid("Sandbox Runtime"), Some(HiddenReason::Framework));
    assert_eq!(hid("Sandbox System App"), Some(HiddenReason::SystemPackage));
    assert_eq!(hid("Sandbox Notes Identity"), Some(HiddenReason::Sparse));
    // registry programs stay as they were, sorted together by name
    assert!(all.iter().any(|a| a.id == "HKCU64:SandboxNotes"));
    let names: Vec<String> = all.iter().map(|a| a.display_name.to_lowercase()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    // the registry-only reader never shows a package
    assert!(list_programs(&f.env, true).unwrap().iter().all(|a| a.package.is_none()));

    // D3 blocks, by describe
    let code = |full: &str| {
        let fam = msix::family_of(full).unwrap();
        ops::describe(&f.env, &msix::app_id(&fam)).unwrap()
    };
    let d = code(STORE_NOTES_FULL);
    assert!(d.launch_error.is_none());
    assert_eq!(d.launch.unwrap().package_full_name.as_deref(), Some(STORE_NOTES_FULL), "the version the user saw is bound");
    assert_eq!(code(RUNTIME_FULL).launch_error.as_deref(), Some("PKG_FRAMEWORK"));
    assert_eq!(code(SYSTEM_FULL).launch_error.as_deref(), Some("PKG_SYSTEM"));
    // a sparse package whose folder exists is blocked with the owner's name; once the folder is gone it can be confirmed
    assert_eq!(code(SPARSE_FULL).launch_error.as_deref(), Some("PKG_OWNED:Sandbox Notes"));
    std::fs::remove_dir_all(sandbox::notes_dir(&f.env)).unwrap();
    let d = code(SPARSE_FULL);
    assert!(d.launch_error.is_none() && d.launch.is_some() && d.app.hidden == Some(HiddenReason::Sparse), "an orphaned identity can be removed after the hidden confirmation");
}

/// A package Windows most likely refuses to remove carries the warning flag; the removal is still allowed (a warning, never a block).
#[test]
fn non_removable_package_warns_but_is_not_blocked() {
    let f = with_packages();
    let full = "Microsoft.SecHealthUI_10.0.1.0_x64__8wekyb3d8bbwe";
    sandbox::put_package(&f.env, full, "Windows Security", "store", &[], &[("AppIds", &["App"])]).unwrap();
    let id = msix::app_id(&msix::family_of(full).unwrap());
    let d = ops::describe(&f.env, &id).unwrap();
    assert!(d.pkg_non_removable && d.launch_error.is_none() && d.launch.is_some());
    assert_eq!(serde_json::to_value(&d).unwrap()["pkgNonRemovable"], true);
    assert!(ops::begin(&f.env, &id, false).is_ok(), "the attempt stays allowed");
    let notes = ops::describe(&f.env, &format!("msix:{STORE_NOTES_FAMILY}")).unwrap();
    assert!(!notes.pkg_non_removable);
    assert!(serde_json::to_value(&notes).unwrap().get("pkgNonRemovable").is_none(), "absent when false");
}

#[test]
fn optional_stub_and_no_entry_kinds_are_hidden_and_confirmable() {
    let f = Fixture::new();
    let put = |full: &str, kinds: &[&str], ids: &[&str]| sandbox::put_package(&f.env, full, "X", "store", &[], &[("Kinds", kinds), ("AppIds", ids)]).unwrap();
    put("Sandbox.Opt_1.0.0.0_x64__sbxtest3d8bbw", &["optional"], &["App"]);
    put("Sandbox.Stub_1.0.0.0_x64__sbxtest3d8bbw", &["stub"], &["App"]);
    put("Sandbox.NoEntry_1.0.0.0_x64__sbxtest3d8bbw", &[], &[]);
    put("Sandbox.Res_1.0.0.0_x64__sbxtest3d8bbw", &["resource"], &["App"]);
    put("Sandbox.Bundle_1.0.0.0_x64__sbxtest3d8bbw", &["bundle"], &["App"]);
    put("Sandbox.Dev_1.0.0.0_x64__sbxtest3d8bbw", &["dev"], &["App"]);
    let all = list_apps(&f.env, true).unwrap();
    let get = |n: &str| all.iter().find(|a| a.package.as_ref().is_some_and(|p| p.name == n)).cloned();
    assert_eq!(get("Sandbox.Opt").unwrap().hidden, Some(HiddenReason::Optional));
    assert_eq!(get("Sandbox.Stub").unwrap().hidden, Some(HiddenReason::Stub));
    assert_eq!(get("Sandbox.NoEntry").unwrap().hidden, Some(HiddenReason::NoAppEntry));
    assert!(get("Sandbox.Res").is_none() && get("Sandbox.Bundle").is_none(), "resource packages and bundle records are not listed");
    let dev = get("Sandbox.Dev").unwrap();
    assert!(dev.hidden.is_none() && dev.package.unwrap().dev_mode, "a development-mode package is listed with its flag");
    for n in ["Sandbox.Opt", "Sandbox.Stub", "Sandbox.NoEntry"] {
        let a = get(n).unwrap();
        assert!(msix::block_code(&f.env, &a).unwrap().is_none(), "{n} is confirmable, not blocked");
    }
}

#[test]
fn hostile_stand_in_values_are_dropped() {
    let f = Fixture::new();
    // a family that is not the full name's, an architecture that is not one, a path traversal in the key name, a bad version
    let ok = "Sandbox.Good_1.0.0.0_x64__sbxtest3d8bbw";
    sandbox::put_package(&f.env, ok, "Good", "store", &[], &[("AppIds", &["App"])]).unwrap();
    let k = registry::create(&sandbox::package_key(&f.env, ok), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "Logo", r"..\..\evil.png", false).unwrap();
    registry::set_string(&k, "InstalledPath", "relative\\dir", false).unwrap();
    registry::set_string(&k, "DisplayName", "Good\u{7}\nName", false).unwrap();
    registry::set_string(&k, "InstallerUri", &"u".repeat(msix::MAX_INSTALLER_URI + 1), false).unwrap();
    for (name, edits) in [
        ("Sandbox.WrongFamily_1.0.0.0_x64__sbxtest3d8bbw", ("Family", "Other.Name_sbxtest3d8bbw")),
        ("Sandbox.WrongArch_1.0.0.0_x64__sbxtest3d8bbw", ("Arch", "mips")),
        ("Sandbox.WrongVersion_1.0.0.0_x64__sbxtest3d8bbw", ("Version", "9.9.9.9")),
    ] {
        sandbox::put_package(&f.env, name, "Bad", "store", &[edits], &[]).unwrap();
    }
    // a key whose own name is not a valid full name
    registry::create(&f.env.packages.clone().unwrap().child("..\\Windows_1.0.0.0_x64__sbxtest3d8bbw"), KEY_ALL_ACCESS).ok();
    registry::create(&f.env.packages.clone().unwrap().child("not a package"), KEY_ALL_ACCESS).unwrap();
    let read = msix::read(&f.env).unwrap();
    assert_eq!(read.apps.len(), 1, "only the good package survives: {:?}", read.apps.iter().map(|a| &a.id).collect::<Vec<_>>());
    assert!(read.dropped >= 4, "dropped and counted: {}", read.dropped);
    let p = read.apps[0].package.clone().unwrap();
    assert!(p.logo.is_none() && p.installed_path.is_none() && p.installer_uri.is_none());
    assert_eq!(read.apps[0].display_name, "GoodName");
    // names are checked again where they become an argument
    assert!(msix::family(&f.env, "..\\x").is_err());
    assert!(msix::registered(&f.env, "a/b_sbxtest3d8bbw").is_err());
    assert!(msix::running(&f.env, "bad").is_err());
    assert!(find_app(&f.env, "msix:..\\x").is_err());
}

#[test]
fn registry_manifests_stay_byte_identical() {
    let f = Fixture::new();
    sandbox::seed_packages(&f.env).unwrap();
    let op = ops::begin(&f.env, "HKCU64:SandboxNotes", false).unwrap();
    let text = std::fs::read_to_string(f.env.data_dir.join("operations").join(&op.id).join("manifest.json")).unwrap();
    for absent in ["package", "packageFullName", "removalStarted", "displaced"] {
        assert!(!text.contains(absent), "{absent} must not appear in a registry program's manifest");
    }
    // a package app serializes `package` only when it has one
    let apps = list_apps(&f.env, true).unwrap();
    let json = serde_json::to_string(&by_name(&apps, "Sandbox Notes")).unwrap();
    assert!(!json.contains("package"));
}

#[test]
fn list_status_belongs_to_the_rows_even_across_a_package_read_failure() {
    let f = with_packages();
    let broken = Env { packages: None, ..f.env.clone() };
    for hidden in [false, true] {
        let partial = list_with_status(&broken, hidden).unwrap();
        assert!(partial.packages_error.as_deref().is_some_and(|e| e.contains("stand-in")));
        assert!(partial.apps.iter().all(|a| a.package.is_none()));
        assert!(partial.apps.iter().any(|a| a.display_name == "Sandbox Notes"));
        let current = list_with_status(&f.env, hidden).unwrap();
        assert!(current.packages_error.is_none());
        assert!(current.apps.iter().any(|a| a.package.is_some()));
        let rows = serde_json::to_value(list_apps(&f.env, hidden).unwrap()).unwrap();
        let reply = serde_json::to_value(current).unwrap();
        assert!(rows.is_array());
        assert_eq!(reply["apps"], rows);
        assert!(reply.get("packagesError").unwrap().is_null());
        let stale = serde_json::to_value(partial).unwrap();
        assert!(stale["packagesError"].as_str().unwrap().contains("stand-in"));
    }
}

#[test]
fn profiles_and_trace_do_not_see_packages() {
    let f = with_packages();
    // other users' hives read the registry list only
    let theirs = list_programs(&Env { uninstall_roots: vec![f.env.users.child(sandbox::BOB_SID).child(r"Software\Microsoft\Windows\CurrentVersion\Uninstall")], ..f.env.clone() }, true).unwrap();
    assert!(theirs.iter().all(|a| a.package.is_none()));
    // a registry id never reads the stand-in: with the stand-in gone (a read error) describe of a registry program is unchanged
    let broken = Env { packages: None, ..f.env.clone() };
    assert!(msix::read(&broken).is_err(), "a sandbox without its stand-in is an error");
    let d = ops::describe(&broken, "HKCU64:SandboxNotes").unwrap();
    assert!(d.launch.is_some() && d.app.package.is_none());
    assert!(find_app(&broken, &format!("msix:{STORE_NOTES_FAMILY}")).is_err());
    // the programs are still listed when the packages cannot be read
    assert!(list_apps(&broken, false).unwrap().iter().any(|a| a.display_name == "Sandbox Notes"));
}

#[test]
fn stand_in_and_real_system_are_kept_apart() {
    let f = Fixture::new();
    // a stand-in without the sandbox flag is an error and never reaches the real package manager
    let fake_real = Env { sandbox: false, ..f.env.clone() };
    assert!(msix::read(&fake_real).unwrap_err().0.contains("only in a sandbox"));
    assert!(msix::family(&fake_real, STORE_NOTES_FAMILY).is_err());
    assert!(msix::registered(&fake_real, STORE_NOTES_FAMILY).is_err());
    assert!(msix::running(&fake_real, STORE_NOTES_FAMILY).is_err());
    assert!(msix::on_mta(|| 7).unwrap() == 7);
}

#[test]
fn live_state_queries() {
    let f = with_packages();
    assert_eq!(msix::registered(&f.env, STORE_NOTES_FAMILY).unwrap().as_deref(), Some(STORE_NOTES_FULL));
    assert_eq!(msix::registered(&f.env, "Absent.App_sbxtest3d8bbw").unwrap(), None);
    assert!(!msix::servicing(&f.env, STORE_NOTES_FAMILY).unwrap());
    assert_eq!(msix::running(&f.env, STORE_NOTES_FAMILY).unwrap(), (vec![], 0));
    let k = registry::create(&sandbox::package_key(&f.env, STORE_NOTES_FULL), KEY_ALL_ACCESS).unwrap();
    k.set_value("Running", &vec!["notes.exe".to_string(), "notes.exe".to_string(), "helper.exe".to_string()]).unwrap();
    registry::set_dword(&k, "Servicing", 1).unwrap();
    registry::set_dword(&k, "OtherUsers", 2).unwrap();
    assert_eq!(msix::running(&f.env, STORE_NOTES_FAMILY).unwrap().0, ["helper.exe", "notes.exe"]);
    assert!(msix::servicing(&f.env, STORE_NOTES_FAMILY).unwrap());
    assert_eq!(msix::other_users(&f.env, STORE_NOTES_FULL), Some(2));
    // a servicing package is blocked
    let d = ops::describe(&f.env, &msix::app_id(STORE_NOTES_FAMILY)).unwrap();
    assert_eq!(d.launch_error.as_deref(), Some("PKG_SERVICING"));
    // the data folder exists only for a valid family inside the profile
    assert_eq!(msix::data_folder(&f.env, STORE_NOTES_FAMILY), Some(sandbox::package_data(&f.env, STORE_NOTES_FAMILY)));
    assert!(msix::data_folder(&f.env, "..").is_none());
    // owner of a path: the install folder and the data folder
    let installed = sandbox::package_dir(&f.env, STORE_NOTES_FULL).join("AppxManifest.xml");
    assert_eq!(msix::owner_of(&f.env, &installed).unwrap().unwrap().id, msix::app_id(STORE_NOTES_FAMILY));
    let data = sandbox::package_data(&f.env, STORE_NOTES_FAMILY).join(r"LocalState\notes.txt");
    assert_eq!(msix::owner_of(&f.env, &data).unwrap().unwrap().id, msix::app_id(STORE_NOTES_FAMILY));
    assert!(msix::owner_of(&f.env, &sandbox::notes_dir(&f.env)).unwrap().is_none());
}

#[test]
fn data_folder_needs_the_profile() {
    let f = Fixture::new();
    let canon = |p: &std::path::Path| uni_core::paths::canonical(p).unwrap();
    assert_eq!(f.env.folders.packages_data.as_deref(), Some(canon(&f.env.folders.app_data[1]).join("Packages").as_path()));
    assert!(f.env.folders.mutable_apps.as_deref().is_some_and(|m| f.env.folders.protected_roots.iter().any(|r| uni_core::paths::norm(r) == uni_core::paths::norm(m))));
}

#[test]
fn logo_and_sizes() {
    let f = with_packages();
    let apps = list_apps(&f.env, true).unwrap();
    let notes = by_name(&apps, "Sandbox Store Notes");
    let png = msix::logo_png(&notes).expect("the stand-in logo decodes");
    assert_eq!(&png[1..4], b"PNG");
    let p = notes.package.clone().unwrap();
    let logo = p.logo.clone().unwrap();
    let dir = logo.parent().unwrap().to_path_buf();
    // a missing plain file falls back to a scale-qualified variant in the same folder
    std::fs::rename(&logo, dir.join("StoreLogo.scale-200.png")).unwrap();
    assert!(msix::logo_png(&notes).is_some());
    // garbage under a .png name, a huge file and a path outside the package are refused
    std::fs::write(dir.join("StoreLogo.scale-200.png"), b"not a png at all").unwrap();
    assert!(msix::logo_png(&notes).is_none());
    std::fs::write(&logo, vec![0u8; 600 * 1024]).unwrap();
    assert!(msix::logo_png(&notes).is_none());
    let outside = f.second_dir().join("logo.png");
    std::fs::write(&outside, &png).unwrap();
    let mut moved = notes.clone();
    moved.package.as_mut().unwrap().logo = Some(outside);
    assert!(msix::logo_png(&moved).is_none(), "a logo outside the installed folder is never read");
    // sizes: the installed folder, files only
    let sz = msix::sizes(&apps);
    assert!(sz.iter().any(|(id, b)| id == &notes.id && *b > 0));
    assert!(msix::data_size(&f.env, STORE_NOTES_FAMILY).is_some_and(|b| b >= "my notes".len() as u64));
    assert_eq!(msix::data_size(&f.env, "Absent.App_sbxtest3d8bbw"), None);
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// S4: leftovers of a package, and packages as other apps.
// ---------------------------------------------------------------------------------------------------------------------------------------

fn has_block(c: &Candidate, code: BlockCode) -> bool {
    c.blocks.iter().any(|b| b.code == code)
}

fn find<'a>(plan: &'a Plan, part: &str) -> Option<&'a Candidate> {
    plan.candidates.iter().find(|c| c.id.to_lowercase().contains(&part.to_lowercase()))
}

/// A Store-app shortcut in the sandbox's Start Menu, in the hand-made form (`explorer.exe shell:AppsFolder\<family>!<app>`).
fn aumid_link(f: &Fixture, name: &str, family: &str, app: &str) -> std::path::PathBuf {
    let lnk = f.env.folders.start_menu[0].join(name);
    uni_core::shortcuts::create_args(&lnk, &f.env.folders.windows_dir.join("explorer.exe"), &format!(r"shell:AppsFolder\{family}!{app}")).unwrap();
    lnk
}

#[test]
fn package_scan_offers_settings_shortcut_and_data_folder() {
    let f = with_packages();
    let id = msix::app_id(STORE_NOTES_FAMILY);
    let lnk = aumid_link(&f, "Sandbox Store Notes.lnk", STORE_NOTES_FAMILY, "App");
    let other_lnk = aumid_link(&f, "Other App.lnk", "Other.App_sbxtest3d8bbw", "App");

    // Installed: the preview offers the settings folder and the vendor key (Review or Weak, never preselected), the shortcut by name, and the data
    // folder in the Package group, blocked while the family is registered.
    let app = find_app(&f.env, &id).unwrap();
    let launch = ops::describe(&f.env, &id).unwrap().launch.unwrap();
    let plan = ops::preview(&f.env, &id).unwrap();
    let data = sandbox::package_data(&f.env, STORE_NOTES_FAMILY);
    let c = plan.candidates.iter().find(|c| c.group == Group::Package).expect("the data folder is offered");
    assert!(matches!(&c.target, Target::Path { path, .. } if uni_core::paths::norm(path) == uni_core::paths::norm(&data)));
    assert!(has_block(c, BlockCode::AppStillInstalled) && c.tier == Tier::Blocked && !c.selected);
    assert!(plan.candidates.iter().all(|c| c.selected == c.blocks.is_empty()), "D1: ticked unless blocked");
    assert!(plan.candidates.iter().all(|c| c.tier != Tier::Safe || c.group != Group::Package), "the package's data folder is never Safe");
    assert!(plan.candidates.iter().all(|c| !c.id.to_lowercase().contains("windowsapps")), "nothing inside the package's own folders");
    let settings = plan.candidates.iter().find(|c| matches!(&c.target, Target::Path { path, .. } if path.ends_with("Sandbox Store Notes") && c.group == Group::Data)).expect("the settings folder");
    assert!(settings.blocks.is_empty());
    let key = plan.candidates.iter().find(|c| matches!(&c.target, Target::RegKey { key } if key.path.ends_with(r"Sandbox Store Vendor\Sandbox Store Notes"))).expect("the vendor key");
    assert!(key.blocks.is_empty() && key.selected);
    let link = find(&plan, &uni_core::paths::norm(&lnk)).expect("the app shortcut");
    assert_eq!((link.group, link.tier, link.selected), (Group::Shortcuts, Tier::Review, true), "{:?}", link.evidence);
    assert!(link.blocks.is_empty(), "an AUMID shortcut of the package's own family is not blocked: {:?}", link.blocks);
    assert!(find(&plan, &uni_core::paths::norm(&other_lnk)).is_none(), "another package's shortcut is not ours");

    // After the removal (the stand-in key gone) the same scan, from the app as it was: the data folder that Windows left is Review 75, unblocked,
    // ticked by D1 like every unblocked row, and the shortcut gains the missing-target points.
    registry::delete_key(&sandbox::package_key(&f.env, STORE_NOTES_FULL)).unwrap();
    let others: Vec<InstalledApp> = list_apps(&f.env, true).unwrap();
    let plan = uni_core::scan::scan(&f.env, &app, Some(&launch), &others, false, None, None, None).unwrap();
    let c = plan.candidates.iter().find(|c| c.group == Group::Package).unwrap();
    assert_eq!((c.score, c.tier, c.selected), (75, Tier::Review, true), "{:?}", c.evidence);
    assert!(c.blocks.is_empty());
    let link = find(&plan, &uni_core::paths::norm(&lnk)).unwrap();
    assert_eq!((link.score, link.tier), (65, Tier::Review), "{:?}", link.evidence);
    // the shape check at apply time: a tampered candidate in the Package group for any other path stays blocked
    let ctx_app = app.clone();
    let evil = f.env.folders.packages_data.clone().unwrap().join("Other.App_sbxtest3d8bbw");
    std::fs::create_dir_all(&evil).unwrap();
    let t = Target::Path { path: evil, kind: PathKind::Dir };
    let others = list_apps(&f.env, true).unwrap();
    let anchors = uni_core::scan::anchors_of(&f.env, &others);
    let ctx = uni_core::scan::Ctx { env: &f.env, app: &ctx_app, launch: Some(&launch), install_dir: None, ref_dir: None, anchors: &anchors, data_volume: uni_core::scan::data_volume(&f.env), msi: None, theirs: Default::default() };
    let e = uni_core::scan::evaluate(&ctx, Group::Package, &t);
    assert!(e.blocks.iter().any(|b| b.code == BlockCode::ProtectedPath), "another family's data folder is never offered: {:?}", e.blocks);
}

#[test]
fn win32_app_never_gets_a_package_group_candidate() {
    let f = with_packages();
    let app = find_app(&f.env, "HKCU64:SandboxNotes").unwrap();
    let launch = ops::describe(&f.env, &app.id).unwrap().launch.unwrap();
    let data = sandbox::package_data(&f.env, STORE_NOTES_FAMILY);
    let anchors = uni_core::scan::anchors_of(&f.env, &[]);
    let ctx = uni_core::scan::Ctx { env: &f.env, app: &app, launch: Some(&launch), install_dir: None, ref_dir: None, anchors: &anchors, data_volume: uni_core::scan::data_volume(&f.env), msi: None, theirs: Default::default() };
    let e = uni_core::scan::evaluate(&ctx, Group::Package, &Target::Path { path: data.clone(), kind: PathKind::Dir });
    assert!(e.blocks.iter().any(|b| b.code == BlockCode::ProtectedPath), "a registry program's plan cannot offer a package's data folder");
    let e = uni_core::scan::evaluate(&ctx, Group::Data, &Target::Path { path: data, kind: PathKind::Dir });
    assert!(e.blocks.iter().any(|b| b.code == BlockCode::ProtectedPath), "nor under another group");
}

/// The settings folder of the seeded "Sandbox Notes" program (`Roaming\Sandbox Soft\Sandbox Notes`).
fn notes_settings(plan: &Plan) -> &Candidate {
    plan.candidates.iter().find(|c| matches!(&c.target, Target::Path { path, .. } if path.ends_with(r"Sandbox Soft\Sandbox Notes"))).expect("the settings folder is offered")
}

#[test]
fn others_include_packages() {
    let f = with_packages();
    let before = ops::preview(&f.env, "HKCU64:SandboxNotes").unwrap();
    assert!(notes_settings(&before).blocks.is_empty());
    // A package that names the same publisher and name owns that settings folder too: the Win32 scan blocks it.
    sandbox::put_package(&f.env, "Sandbox.NotesTwin_1.0.0.0_x64__sbxtest3d8bbw", "Sandbox Notes", "store", &[("PublisherName", "Sandbox Soft")], &[("AppIds", &["App"])]).unwrap();
    let after = ops::preview(&f.env, "HKCU64:SandboxNotes").unwrap();
    assert!(has_block(notes_settings(&after), BlockCode::SharedWithOtherApp), "{:?}", notes_settings(&after).blocks);
    assert!(after.packages_unread.is_none());
    // Display-only app entry discovery must not decide ownership. A hidden app with no
    // app list entry is still a claimant, immediately after a previously visible one.
    let twin = "Sandbox.NotesTwin_1.0.0.0_x64__sbxtest3d8bbw";
    registry::delete_key(&sandbox::package_key(&f.env, twin)).unwrap();
    sandbox::put_package(&f.env, twin, "Sandbox Notes", "store", &[("PublisherName", "Sandbox Soft")], &[]).unwrap();
    let no_entry = msix::packages(&f.env).unwrap().into_iter().find(|a| a.package.as_ref().unwrap().full_name == twin).unwrap();
    assert_eq!(no_entry.hidden, Some(HiddenReason::NoAppEntry));
    let hidden = ops::preview(&f.env, "HKCU64:SandboxNotes").unwrap();
    assert!(has_block(notes_settings(&hidden), BlockCode::SharedWithOtherApp));
    // A framework is no other app.
    sandbox::put_package(&f.env, "Sandbox.FrameTwin_1.0.0.0_x64__sbxtest3d8bbw", "Sandbox Notes", "store", &[("PublisherName", "Sandbox Soft")], &[("Kinds", &["framework"])]).unwrap();
    registry::delete_key(&sandbox::package_key(&f.env, "Sandbox.NotesTwin_1.0.0.0_x64__sbxtest3d8bbw")).unwrap();
    let again = ops::preview(&f.env, "HKCU64:SandboxNotes").unwrap();
    assert!(notes_settings(&again).blocks.is_empty(), "frameworks are not other apps");
}

#[test]
fn own_sparse_package_is_not_another_app() {
    let f = with_packages();
    let twin = |full: &str, ext: &std::path::Path| {
        sandbox::put_package(&f.env, full, "Sandbox Notes", "developer", &[("PublisherName", "Sandbox Soft"), ("ExternalPath", &ext.to_string_lossy())], &[("AppIds", &["App"])]).unwrap();
    };
    // the program's own sparse identity (its external folder is the program's install folder): its settings folder is still offered
    let own = "Sandbox.OwnSparse_1.0.0.0_x64__sbxtest3d8bbw";
    twin(own, &sandbox::notes_dir(&f.env));
    let plan = ops::preview(&f.env, "HKCU64:SandboxNotes").unwrap();
    assert!(notes_settings(&plan).blocks.is_empty(), "{:?}", notes_settings(&plan).blocks);
    // the same identity pointing at another folder is another app's
    registry::delete_key(&sandbox::package_key(&f.env, own)).unwrap();
    twin("Sandbox.OtherSparse_1.0.0.0_x64__sbxtest3d8bbw", f.second_dir());
    let plan = ops::preview(&f.env, "HKCU64:SandboxNotes").unwrap();
    assert!(has_block(notes_settings(&plan), BlockCode::SharedWithOtherApp));
}

#[test]
fn packages_unread_scans_without_them() {
    let f = with_packages();
    let healthy = ops::preview(&f.env, "HKCU64:SandboxNotes").unwrap();
    assert!(healthy.packages_unread.is_none() && healthy.candidates.iter().any(|c| c.selected), "the program's own files are preselected as before");
    // a stand-in that cannot be read: the scan runs on the registry list, says so, and preselects nothing
    let broken = Env { packages: None, ..f.env.clone() };
    let plan = ops::preview(&broken, "HKCU64:SandboxNotes").unwrap();
    assert!(plan.packages_unread.as_deref().is_some_and(|e| e.contains("stand-in")), "{:?}", plan.packages_unread);
    assert!(plan.candidates.iter().all(|c| !c.selected));
    assert_eq!(plan.candidates.len(), healthy.candidates.len(), "the same candidates are found");
    assert!(!serde_json::to_string(&healthy).unwrap().contains("packagesUnread"), "absent from a plan with no problem");
}

#[test]
fn side_by_side_framework_rows_address_the_exact_version_and_never_grant_a_write() {
    let f = with_packages();
    let env = &f.env;
    let family = msix::family_of(RUNTIME_FULL).unwrap();
    let old_id = msix::app_id(&family);
    let sibling = RUNTIME_FULL.replace("_x64_", "_x86_");
    let older = RUNTIME_FULL.replace("_2.0.", "_1.0.");
    for full in [&sibling, &older] {
        sandbox::put_package(env, full, "Sandbox Runtime", "store", &[], &[("Kinds", &["framework"])]).unwrap();
    }
    sandbox::put_provisioned(env, &sibling, "Sandbox Runtime", &[], &[], &[]).unwrap();
    std::fs::write(sandbox::package_dir(env, &sibling).join("x86.dat"), [0; 257]).unwrap();
    let rows: Vec<_> = list_apps(env, true).unwrap().into_iter()
        .filter(|a| a.package.as_ref().is_some_and(|p| p.family_name == family)).collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows.iter().map(|a| &a.id).collect::<std::collections::HashSet<_>>().len(), 3);
    assert!(!list_apps(env, false).unwrap().iter().any(|a| a.package.as_ref().is_some_and(|p| p.family_name == family)));
    assert!(find_app(env, &old_id).is_err(), "a family is not a version selector");
    assert!(msix::registered(env, &family).is_err());
    let sizes = msix::sizes(&rows);
    assert_eq!(sizes.len(), 3);
    for a in &rows {
        let p = a.package.as_ref().unwrap();
        assert_eq!(a.id, format!("msix:{}", p.full_name));
        assert!(msix::family_of_id(&a.id).is_none(), "read-only selectors are not operation ids");
        let d = ops::describe(env, &a.id).unwrap();
        assert_eq!(d.app.id, a.id);
        let card = d.app.package.as_ref().unwrap();
        for package in [p, card] {
            let expected = (p.full_name == sibling).then_some(sibling.as_str());
            assert_eq!(package.provisioned.as_ref().map(|pr| pr.full_name.as_str()), expected);
        }
        assert_eq!((&card.full_name, &card.installed_path, &card.arch), (&p.full_name, &p.installed_path, &p.arch));
        assert_eq!(d.launch_error.as_deref(), Some(msix::PKG_FRAMEWORK));
        assert!(d.launch.is_none());
        let plan = ops::preview(env, &a.id).unwrap();
        assert!(plan.dry_run && plan.app_id == a.id && plan.references.is_some());
        assert!(!plan.candidates.iter().any(|c| c.group == Group::Package));
        assert!(ops::begin(env, &a.id, true).is_err());
        assert!(ops::provision_facts(env, &a.id, false).is_err());
        assert!(ops::deprovision(env, &a.id, &p.full_name, true, true, &Default::default()).is_err());
        let size = sizes.iter().find(|(id, _)| id == &a.id).unwrap().1;
        assert_eq!(Some(size), msix::folder_size(&sandbox::package_dir(env, &p.full_name)));
    }
    assert!(ops::begin(env, &old_id, true).is_err());
    registry::delete_key(&sandbox::package_key(env, &sibling)).unwrap();
    assert!(find_app(env, &format!("msix:{sibling}")).is_err(), "never fall back to another architecture");
    registry::delete_key(&sandbox::package_key(env, &older)).unwrap();
    assert_eq!(find_app(env, &old_id).unwrap().id, old_id, "one registration keeps its family lookup");
    registry::delete_key(&sandbox::package_key(env, RUNTIME_FULL)).unwrap();
    assert_eq!(find_app(env, &old_id).unwrap().hidden, Some(HiddenReason::ProvisionedOnly));
    assert!(find_app(env, &format!("msix:{sibling}")).is_err(), "never fall back to a provisioned-only package");
}

#[test]
fn full_name_is_not_an_alternate_id_for_an_uninstallable_application() {
    let f = with_packages();
    let id = format!("msix:{STORE_NOTES_FULL}");
    assert!(find_app(&f.env, &id).is_err());
    assert!(ops::begin(&f.env, &id, true).is_err());
    assert!(msix::family_of_id(&id).is_none());
    assert_eq!(find_app(&f.env, &msix::app_id(STORE_NOTES_FAMILY)).unwrap().id, msix::app_id(STORE_NOTES_FAMILY));
}
