//! Sandbox reviews of registry mentions. All fixtures (including Steam) are stand-ins.
mod common;
use common::Fixture;
use std::time::{Duration, Instant};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::{ops, sandbox};

const NOTES: &str = "HKCU64:SandboxNotes";
const GAME: &str = "HKCU64:Steam App 4242";

fn uninstall_notes(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let opts = RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() };
    ops::run_native(&f.env, &op.id, &opts).unwrap()
}

fn portable(f: &Fixture) -> Operation {
    ops::begin_forced(&f.env, &sandbox::portable_dir(&f.env), "Sandbox Portable", None, None).unwrap()
}

fn game_manifest(f: &Fixture) -> std::path::PathBuf {
    sandbox::steam_lib2(&f.env).join(format!(r"steamapps\appmanifest_{}.acf", sandbox::STEAM_GAME))
}

#[test]
#[ignore = "release timing of seeded sandbox reviews, no real installs"]
fn review_timings() {
    let f = Fixture::new();
    sandbox::seed_mentions(&f.env).unwrap();
    sandbox::seed_steam(&f.env).unwrap();
    let notes = uninstall_notes(&f);
    let forced = portable(&f);
    let game = ops::begin(&f.env, GAME, false).unwrap();
    std::fs::remove_file(game_manifest(&f)).unwrap();
    for (name, op) in [("ordinary", notes), ("forced", forced), ("game", game)] {
        let run = || {
            let start = Instant::now();
            let plan = ops::scan_leftovers(&f.env, &op.id).unwrap().plan.unwrap();
            assert!(matches!(plan.install_dir_status, DirStatus::Confirmed {}));
            start.elapsed().as_micros()
        };
        run();
        let times = [run(), run(), run()];
        eprintln!("{name} (us) {times:?} mean {}", times.iter().sum::<u128>() / 3);
    }
}

use common::snapshot;
use uni_core::registry;
use winreg::enums::KEY_ALL_ACCESS;

fn put(key: &RegPath, name: &str, data: &str) {
    registry::set_string(&registry::create(key, KEY_ALL_ACCESS).unwrap(), name, data, false).unwrap();
}

fn value(key: &RegPath, name: &str) -> Target {
    Target::RegValue { key: key.clone(), name: name.into() }
}

fn tree(key: &RegPath) -> Target {
    Target::RegKey { key: key.clone() }
}

fn read(t: &Target) -> Option<Ident> {
    match t {
        Target::RegKey { key } => Some(Ident::Key { node: registry::capture(key).ok()? }),
        Target::RegValue { key, name } | Target::RegRevert { key, name, .. } => Some(Ident::Value { val: registry::read_value(key, name).ok()? }),
        _ => panic!("not a registry target"),
    }
}

fn row<'a>(plan: &'a Plan, t: &Target) -> &'a Candidate {
    let matches: Vec<_> = plan.candidates.iter().filter(|c| c.target == *t).collect();
    assert_eq!(matches.len(), 1, "{t:?} in {:?}", plan.mention_ids);
    assert!(plan.mention_ids.as_ref().unwrap().contains(&matches[0].id), "{t:?} is not a review row");
    matches[0]
}

fn item<'a>(op: &'a Operation, t: &Target) -> &'a ItemRecord {
    op.items.iter().find(|i| i.target == *t).unwrap_or_else(|| panic!("missing item {t:?}"))
}

#[test]
fn every_place_uses_the_review_journal_and_restore_keeps_survivors() {
    let f = Fixture::new();
    let env = &f.env;
    sandbox::seed_mentions(env).unwrap();
    let soft = &env.software_roots[0];
    let classes = &env.classes[0];
    let dir = sandbox::notes_dir(env);
    let exe = dir.join("gone.exe").display().to_string();
    let hash = exe.replace('\\', "#");
    let other = r"C:\Different\app.exe";

    let vendor = soft.child(r"Sandbox Soft\Unlisted\Files");
    let untied = soft.child(r"SomeIDE\Settings");
    let listed = soft.child(r"Orphan Inc.\Settings");
    let decoy = soft.child(r"Launcher\History");
    put(&vendor, "Executable", &exe);
    put(&vendor, "Keep", "other data");
    put(&untied, "File", &exe);
    put(&decoy, "File", &format!(r"{} Extra\gone.exe", dir.display()));
    put(&decoy, "Mixed", &format!("{exe};{other}"));
    let icon = classes.child(r"Acme.File\DefaultIcon");
    let shared_icon = classes.child(r"Multiple.File\DefaultIcon");
    put(&icon, "", &format!("{exe},0"));
    put(&shared_icon, "", &format!("{exe},1"));
    put(&shared_icon, "Description", "do not remove this value");
    let lib = classes.child(r"TypeLib\{12345678-0000-4000-8000-000000000001}");
    let shared = classes.child(r"TypeLib\{12345678-0000-4000-8000-000000000002}");
    for k in [&lib, &shared] {
        put(&k.child(r"1.0\0\win32"), "", &exe);
        put(&k.child(r"1.0\0\win64"), "", &exe);
    }
    put(&shared.child(r"2.0\0\win32"), "", &env.folders.windows_dir.join(r"SysWOW64\library.ocx").display().to_string());
    let app = classes.child(r"Applications\NotesGone.exe");
    put(&app, "Icon", &exe);
    let verb = classes.child(r"Directory\Background\shell\NotesOpen");
    let foreign_verb = classes.child(r"Directory\Background\shell\ForeignOpen");
    put(&verb.child("command"), "", &format!("\"{exe}\" \"%1\""));
    put(&foreign_verb, "Icon", &exe);
    put(&foreign_verb.child("command"), "", other);
    let user = &env.orphans.env_vars[0];
    put(user, "INSTALL_HOME", &dir.join("bin").display().to_string());
    put(user, "TMP", &exe);
    let gpu = soft.child(r"Microsoft\DirectX\UserGpuPreferences");
    put(&gpu, &exe, "GpuPreference=2;");
    let jump = soft.child(r"Microsoft\Windows\CurrentVersion\Search\JumplistData");
    registry::create(&jump, KEY_ALL_ACCESS).unwrap().set_value(&exe, &123u64).unwrap();
    let wer = soft.child(r"Microsoft\Windows\Windows Error Reporting\RuntimeExceptionHelperModules");
    let module = format!(r"\\?\{exe}");
    registry::set_dword(&registry::create(&wer, KEY_ALL_ACCESS).unwrap(), &module, 0).unwrap();
    let consent = soft.child(r"Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location\NonPackaged").child(&hash);
    put(&consent, "Value", "Allow");
    let tray = env.mention_roots[0].key.child(r"Control Panel\NotifyIconSettings\12");
    put(&tray, "ExecutablePath", &exe);
    let shc = soft.child(r"Microsoft\Windows\CurrentVersion\UFH\SHC");
    let data = format!("{}\0{exe}\0\0", dir.join("gone.lnk").display()).encode_utf16().flat_map(u16::to_le_bytes).collect();
    registry::create(&shc, KEY_ALL_ACCESS).unwrap();
    registry::write_value(&shc, &RegVal { name: "1".into(), kind: 7, data }).unwrap();

    let preview = ops::preview(env, NOTES).unwrap();
    assert!(preview.mention_ids.is_none() && preview.mentions_cut.is_none());
    let op = uninstall_notes(&f);
    let before = snapshot(&f).1;
    let op = ops::scan_leftovers(env, &op.id).unwrap();
    let plan = op.plan.as_ref().unwrap();
    assert_eq!(plan.mentions_cut, None);
    assert_eq!(snapshot(&f).1, before, "the scan only reads");

    let mut owned = vec![];
    for (group, targets) in [
        (Group::Registry, vec![value(&vendor, "Executable"), tree(&icon), value(&shared_icon, ""), tree(&lib), tree(&app), tree(&verb), value(user, "INSTALL_HOME")]),
        (Group::Traces, vec![value(&gpu, &exe), value(&jump, &exe), value(&wer, &module), tree(&consent), tree(&tray), value(&shc, "1")]),
    ] {
        for t in targets {
            let c = row(plan, &t);
            assert!(c.selected && c.blocks.is_empty() && c.group == group, "{c:?}");
            assert_eq!(Some(c.ident.clone()), read(&t));
            owned.push(c);
        }
    }
    let unknown = row(plan, &value(&untied, "File"));
    assert!(!unknown.selected && unknown.blocks.is_empty());
    assert_eq!(unknown.tier, Tier::Review, "a known installation directory cannot establish ownership of an unknown vendor key");
    assert_eq!(unknown.score, 45);
    assert!(!unknown.evidence.iter().any(|e| e.code == EvidenceCode::InstallDirCorroborated));
    let installer = env.installer_data.child(r"S-1-5-18\Components\AAAA0000AAAA0000AAAA0000AAAA0000");
    let controls = [
        value(&vendor, "Keep"), value(&listed, "Dir"), value(&decoy, "File"), value(&decoy, "Mixed"), tree(&foreign_verb), tree(&shared),
        value(&shared_icon, "Description"), value(user, "TMP"), value(&installer, sandbox::MENTIONS_OTHER_PACKED),
        value(&soft.child(sandbox::MENTIONS_VENDOR).child("Blob"), "Data"),
    ].map(|t| {
        assert!(!plan.candidates.iter().any(|c| c.target == t), "{t:?}");
        let data = read(&t).unwrap();
        (t, data)
    });
    let ids = plan.mention_ids.as_ref().unwrap();
    let selected: Vec<_> = plan.candidates.iter().filter(|c| c.selected && ids.contains(&c.id)).map(|c| c.id.clone()).collect();
    let applied = ops::apply_seen(env, &op.id, plan.created_ms, &selected).unwrap();
    for c in &owned {
        let rec = item(&applied, &c.target);
        assert_eq!(rec.status, ItemStatus::Removed, "{rec:?}");
        assert_eq!(rec.reg_backup.as_ref(), Some(&c.ident));
        assert_eq!(read(&c.target), None);
    }
    for (t, data) in &controls {
        assert_eq!(read(t).as_ref(), Some(data), "{t:?}");
    }
    assert_eq!(read(&unknown.target).as_ref(), Some(&unknown.ident));
    let again = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    for c in &owned {
        assert!(!again.candidates.iter().any(|r| r.id == c.id));
    }
    let restored = ops::restore(env, &op.id).unwrap();
    for c in &owned {
        let rec = item(&restored, &c.target);
        assert_eq!(rec.restore, Some(RestoreStatus::Restored), "{rec:?}");
    }
    assert_eq!(snapshot(&f).1, before, "all values, bytes, kinds and subkeys must match");
}

#[test]
fn the_32_bit_vendor_row_edits_only_its_physical_stand_in() {
    let f = Fixture::new();
    let env = &f.env;
    let base = &env.sandbox_scope.as_ref().unwrap().1;
    let machine = base.child("MachineSoft");
    let path = sandbox::notes_dir(env).join("gone.exe").display().to_string();
    let own = machine.child(r"WOW6432Node\Sandbox Soft\Review");
    let twin = machine.child(r"Sandbox Soft\Review");
    let unknown = machine.child(r"WOW6432Node\UnknownVendor\Review");
    let foreign = machine.child(r"WOW6432Node\Orphan Inc.\History");
    let reserved = machine.child(r"WOW6432Node\Microsoft\History");
    let literal = env.software_roots[0].child(r"Wow6432Node\Sandbox Soft\Review");
    for key in [&own, &unknown, &foreign, &reserved, &literal] {
        put(key, "File", &path);
    }
    put(&twin, "File", r"C:\Unrelated\other.exe");
    put(&own, "Keep", "sentinel");
    let report = uni_core::mentions::for_app(env, NOTES, &Default::default()).unwrap();
    let prediction = report.found.iter().find(|r| r.key.view == View::V32 && r.key.path == twin.path && r.value.as_deref() == Some("File")).unwrap();
    assert_eq!(prediction.offered, "yes", "{prediction:?}");
    assert!(prediction.ticked);
    let op = uninstall_notes(&f);
    let before = snapshot(&f).1;
    let plan = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    let target = value(&own, "File");
    let c = row(&plan, &target);
    assert!(c.selected && c.blocks.is_empty());
    assert!(!row(&plan, &value(&unknown, "File")).selected);
    let controls = [value(&own, "Keep"), value(&twin, "File"), value(&foreign, "File"), value(&reserved, "File"), value(&literal, "File")].map(|t| {
        assert!(!plan.candidates.iter().any(|r| r.target == t), "{t:?}");
        let bytes = read(&t).unwrap();
        (t, bytes)
    });
    let applied = ops::apply_seen(env, &op.id, plan.created_ms, std::slice::from_ref(&c.id)).unwrap();
    assert_eq!(item(&applied, &target).status, ItemStatus::Removed);
    assert_eq!(read(&target), None);
    for (t, bytes) in controls {
        assert_eq!(read(&t), Some(bytes), "{t:?}");
    }
    let restored = ops::restore(env, &op.id).unwrap();
    assert_eq!(item(&restored, &target).restore, Some(RestoreStatus::Restored));
    assert_eq!(snapshot(&f).1, before);
}

fn put_owned(f: &Fixture, name: &str, path: &std::path::Path) -> Target {
    let key = f.env.software_roots[0].child(r"Khronos\Review");
    put(&key, name, &path.display().to_string());
    value(&key, name)
}

#[test]
fn forced_review_waits_for_each_file_then_rescans_and_restores() {
    let f = Fixture::new();
    let env = &f.env;
    let dir = sandbox::portable_dir(env);
    let exe = dir.join("portable.exe");
    let t = put_owned(&f, "RunThis", &exe);
    let before = snapshot(&f).1;
    let op = portable(&f);
    let p = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    let wait = row(&p, &t);
    assert!(!wait.selected && wait.tier == Tier::Blocked);
    assert_eq!(wait.blocks.len(), 1);
    assert_eq!(wait.blocks[0].code, BlockCode::AppStillInstalled);
    assert!(wait.blocks[0].path.as_ref().unwrap().to_string_lossy().eq_ignore_ascii_case(&exe.to_string_lossy()));
    let file = p.candidates.iter().find(|c| matches!(&c.target, Target::Path { path, .. } if path == &exe)).unwrap();
    let applied = ops::apply_seen(env, &op.id, p.created_ms, std::slice::from_ref(&file.id)).unwrap();
    assert_eq!(item(&applied, &file.target).status, ItemStatus::Removed);
    assert_eq!(applied.verify.unwrap().rescan_may_find, 1);
    let next = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    let ready = row(&next, &t);
    assert!(ready.selected && ready.blocks.is_empty());
    assert!(ops::apply_seen(env, &op.id, p.created_ms, std::slice::from_ref(&ready.id)).is_err());
    let applied = ops::apply_seen(env, &op.id, next.created_ms, std::slice::from_ref(&ready.id)).unwrap();
    assert_eq!(item(&applied, &t).status, ItemStatus::Removed);
    assert_eq!(read(&t), None);
    let restored = ops::restore(env, &op.id).unwrap();
    assert_eq!(item(&restored, &t).restore, Some(RestoreStatus::Restored));
    assert_eq!(snapshot(&f).1, before);
    assert_eq!(std::fs::read(exe).unwrap(), b"MZ fake");
}

#[test]
fn game_must_leave_the_library_and_stay_gone_until_apply() {
    let f = Fixture::new();
    let env = &f.env;
    sandbox::seed_steam(env).unwrap();
    let dir = sandbox::steam_lib2(env).join(r"steamapps\common\Sandbox Game");
    let t = put_owned(&f, "Game", &dir.join("old.exe"));
    let op = ops::begin(env, GAME, false).unwrap();
    assert!(ops::scan_leftovers(env, &op.id).is_err());
    let acf = game_manifest(&f);
    let saved = std::fs::read(&acf).unwrap();
    std::fs::remove_file(&acf).unwrap();
    let plan = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    let c = row(&plan, &t);
    assert!(c.selected);
    std::fs::write(&acf, saved).unwrap();
    let applied = ops::apply_seen(env, &op.id, plan.created_ms, std::slice::from_ref(&c.id)).unwrap();
    assert_eq!(item(&applied, &t).status, ItemStatus::Blocked);
    assert_eq!(read(&t).as_ref(), Some(&c.ident));
}

#[test]
fn a_new_install_and_changed_data_are_refused() {
    let f = Fixture::new();
    let env = &f.env;
    let dir = sandbox::notes_dir(env);
    let first = put_owned(&f, "Changed", &dir.join("first.exe"));
    let second = put_owned(&f, "NewInstall", &dir.join("second.exe"));
    let op = uninstall_notes(&f);
    let plan = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    let changed = row(&plan, &first);
    let again = row(&plan, &second);
    put_owned(&f, "Changed", &dir.join("third.exe"));
    let new = read(&first).unwrap();
    let op = ops::apply_seen(env, &op.id, plan.created_ms, std::slice::from_ref(&changed.id)).unwrap();
    assert_eq!(item(&op, &first).status, ItemStatus::Changed);
    assert!(item(&op, &first).reg_backup.is_none());
    assert_eq!(read(&first), Some(new));
    put(&op.app.sources[0], "DisplayName", "Sandbox Notes");
    let op = ops::apply_seen(env, &op.id, plan.created_ms, std::slice::from_ref(&again.id)).unwrap();
    assert_eq!(item(&op, &second).status, ItemStatus::Blocked);
    assert!(item(&op, &second).reg_backup.is_none());
    assert_eq!(read(&second).as_ref(), Some(&again.ident));
    assert!(ops::scan_leftovers(env, &op.id).is_err());
}

#[test]
fn blocked_parent_does_not_hide_an_owned_value_and_a_lift_captures_it_once() {
    let f = Fixture::new();
    let env = &f.env;
    let key = env.software_roots[0].child(r"Sandbox Soft\Sandbox Notes");
    let owned = value(&key, "Owned");
    put(&key, "Owned", &sandbox::notes_dir(env).join("gone.exe").display().to_string());
    put(&key, "Other", &sandbox::suite_dir(env).join("suite.exe").display().to_string());
    let op = uninstall_notes(&f);
    let before = registry::capture(&key).unwrap();
    let plan = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    let parent = plan.candidates.iter().find(|c| c.target == tree(&key)).unwrap();
    assert!(parent.blocks.iter().any(|b| b.code == BlockCode::SharedWithOtherApp));
    let child = row(&plan, &owned);
    assert!(child.selected);
    let op = ops::apply_lifting(env, &op.id, plan.created_ms, &[child.id.clone(), parent.id.clone()], std::slice::from_ref(&parent.id)).unwrap();
    assert_eq!(item(&op, &parent.target).status, ItemStatus::Removed, "{:?}", item(&op, &parent.target));
    assert_eq!(item(&op, &owned).status, ItemStatus::NotFound);
    assert!(item(&op, &owned).reg_backup.is_none());
    let op = ops::restore(env, &op.id).unwrap();
    assert_eq!(item(&op, &parent.target).restore, Some(RestoreStatus::Restored));
    assert_eq!(registry::capture(&key).unwrap(), before);
}

#[test]
fn interrupted_before_and_after_deleting_a_value() {
    let f = Fixture::new();
    let env = &f.env;
    let dir = sandbox::notes_dir(env);
    let first = put_owned(&f, "Before", &dir.join("first.exe"));
    let second = put_owned(&f, "After", &dir.join("second.exe"));
    let op = uninstall_notes(&f);
    let before = snapshot(&f).1;
    let plan = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    let ids = [row(&plan, &first).id.clone(), row(&plan, &second).id.clone()];
    let mut op = ops::apply_seen(env, &op.id, plan.created_ms, &ids).unwrap();
    for i in &mut op.items {
        assert!(i.reg_backup.is_some() && i.status == ItemStatus::Removed);
        i.status = ItemStatus::InProgress;
    }
    // The first value is still present at interruption. The other delete ran, but the result was not saved.
    put_owned(&f, "Before", &dir.join("first.exe"));
    ops::save(env, &op).unwrap();
    assert!(ops::scan_leftovers(env, &op.id).is_err());
    let op = ops::apply_seen(env, &op.id, plan.created_ms, &ids).unwrap();
    for t in [&first, &second] {
        assert_eq!(item(&op, t).status, ItemStatus::Removed);
        assert!(item(&op, t).reg_backup.is_some() && read(t).is_none());
    }
    ops::restore(env, &op.id).unwrap();
    assert_eq!(snapshot(&f).1, before);
}

#[test]
fn old_plans_and_a_single_forced_file_have_no_registry_review() {
    let f = Fixture::new();
    let env = &f.env;
    let preview = ops::preview(env, NOTES).unwrap();
    let bytes = serde_json::to_string(&preview).unwrap();
    assert!(!bytes.contains("mentionIds") && !bytes.contains("mentionsCut"));
    let old: Plan = serde_json::from_str(&bytes).unwrap();
    assert_eq!(serde_json::to_string(&old).unwrap(), bytes);
    let lone = sandbox::pf(env).join("alone.exe");
    std::fs::write(&lone, b"fixture").unwrap();
    let t = put_owned(&f, "Alone", &lone);
    let op = ops::begin_forced(env, &lone, "Alone", None, None).unwrap();
    assert!(op.forced.as_ref().unwrap().folder.is_none());
    let p = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    assert!(p.mention_ids.is_none() && p.mentions_cut.is_none());
    assert!(!p.candidates.iter().any(|c| c.target == t));
}

#[test]
fn a_cut_walk_reports_the_reason_but_keeps_the_rest_of_the_plan() {
    let f = Fixture::new();
    let env = &f.env;
    let op = uninstall_notes(&f);
    let at = env.software_roots[0].child("TooDeep").child(&["d"; 66].join("\\"));
    put(&at, "Nested", &sandbox::notes_dir(env).join("nested.exe").display().to_string());
    let t = put_owned(&f, "Found", &sandbox::notes_dir(env).join("ok.exe"));
    let plan = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    assert_eq!(plan.mentions_cut.as_deref(), Some("depth"));
    assert!(row(&plan, &t).selected);
    assert!(!plan.candidates.iter().any(|c| c.target == value(&at, "Nested")));
    assert!(plan.candidates.iter().any(|c| matches!(c.target, Target::Path { .. })));
}

#[test]
fn an_untrusted_plan_cannot_choose_a_descendant_or_an_unrelated_folder() {
    let f = Fixture::new();
    let env = &f.env;
    let lib = env.classes[0].child(r"TypeLib\{12345678-0000-4000-8000-000000000003}");
    let inner = lib.child(r"1.0\0\win32");
    let dir = sandbox::notes_dir(env);
    put(&inner, "", &dir.join("old.ocx").display().to_string());
    let t = put_owned(&f, "Other", &dir.join("gone.exe"));
    let op = uninstall_notes(&f);
    let mut op = ops::scan_leftovers(env, &op.id).unwrap();
    let p = op.plan.as_mut().unwrap();
    let prev = row(p, &tree(&lib)).id.clone();
    let c = p.candidates.iter_mut().find(|c| c.id == prev).unwrap();
    c.target = tree(&inner);
    c.id = ops::target_key(&c.target);
    c.ident = read(&c.target).unwrap();
    let forged = c.id.clone();
    p.mention_ids.as_mut().unwrap().push(forged.clone());
    let ms = p.created_ms;
    let backup = registry::capture(&lib).unwrap();
    ops::save(env, &op).unwrap();
    let mut op = ops::apply_seen(env, &op.id, ms, &[forged]).unwrap();
    assert_eq!(item(&op, &tree(&inner)).status, ItemStatus::Blocked);
    assert_eq!(registry::capture(&lib).unwrap(), backup);
    let p = op.plan.as_mut().unwrap();
    let valid = row(p, &t).clone();
    p.install_dir = Some(dir.parent().unwrap().to_path_buf());
    ops::save(env, &op).unwrap();
    let op = ops::apply_seen(env, &op.id, ms, &[valid.id]).unwrap();
    assert_eq!(item(&op, &t).status, ItemStatus::Blocked);
    assert_eq!(read(&t), Some(valid.ident));
}

#[test]
fn a_foreign_reference_added_to_a_tree_is_never_lifted() {
    let f = Fixture::new();
    let env = &f.env;
    let app = env.classes[0].child(r"Applications\PortableOld.exe");
    put(&app, "Icon", &sandbox::portable_dir(env).join("portable.exe").display().to_string());
    let op = portable(&f);
    let p = ops::scan_leftovers(env, &op.id).unwrap().plan.unwrap();
    let c = row(&p, &tree(&app));
    assert!(c.blocks.iter().any(|b| b.code == BlockCode::AppStillInstalled));
    put(&app.child("Foreign"), "Path", &sandbox::suite_dir(env).join("suite.exe").display().to_string());
    let current = read(&c.target).unwrap();
    let ids = [c.id.clone()];
    let op = ops::apply_lifting(env, &op.id, p.created_ms, &ids, &ids).unwrap();
    let result = item(&op, &c.target);
    assert_eq!(result.status, ItemStatus::Blocked);
    assert!(result.reg_backup.is_none() && result.unblocked_ms.is_none());
    assert_eq!(read(&c.target), Some(current));
}

#[test]
fn a_plan_that_lost_the_review_metadata_cannot_apply_its_new_shapes() {
    let f = Fixture::new();
    let env = &f.env;
    let t = put_owned(&f, "OldReader", &sandbox::notes_dir(env).join("old.exe"));
    let op = uninstall_notes(&f);
    let mut op = ops::scan_leftovers(env, &op.id).unwrap();
    let p = op.plan.as_mut().unwrap();
    let c = row(p, &t).clone();
    let ms = p.created_ms;
    p.mention_ids = None;
    ops::save(env, &op).unwrap();
    let applied = ops::apply_seen(env, &op.id, ms, &[c.id]).unwrap();
    assert_eq!(item(&applied, &t).status, ItemStatus::Blocked);
    assert_eq!(read(&t), Some(c.ident));
}
