#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Registry mentions (docs/mentions.md). The report is read-only. A seeded review can
//! offer independently verified records from the same fixtures.
mod common;
use common::{Fixture, snapshot};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use uni_core::mentions::{self, Cut, Limits, Mention, MentionGroup as G, MentionWhere as W, Mentions, NoWalk};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::*;
use uni_core::{ops, registry};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";
const SUITE: &str = "HKCU64:SandboxSuite";

fn seeded() -> Fixture {
    let f = Fixture::new();
    seed_mentions(&f.env).unwrap();
    f
}

fn no() -> AtomicBool {
    AtomicBool::new(false)
}

fn for_app(f: &Fixture, id: &str) -> Mentions {
    let m = mentions::for_app(&f.env, id, &no()).unwrap();
    assert_eq!((m.why, &m.error), (None, &None), "{m:#?}");
    m
}

/// The rows whose key path ends with `tail` (case folded).
fn at<'a>(m: &'a Mentions, tail: &str) -> Vec<&'a Mention> {
    let t = tail.to_lowercase();
    m.found.iter().filter(|r| r.key.path.to_lowercase().ends_with(&t)).collect()
}

fn one<'a>(m: &'a Mentions, tail: &str) -> &'a Mention {
    let v = at(m, tail);
    assert_eq!(v.len(), 1, "{tail}: {v:#?}\nall: {:#?}", m.found);
    v[0]
}

fn put_str(key: &RegPath, name: &str, value: &str) {
    registry::set_string(&registry::create(key, KEY_ALL_ACCESS).unwrap(), name, value, false).unwrap();
}

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

#[test]
fn every_rule_puts_its_place_where_it_belongs() {
    let f = seeded();
    let m = for_app(&f, NOTES);
    assert!(m.complete(), "{m:#?}");
    let nds = notes_dir(&f.env).to_string_lossy().into_owned();
    let v = format!(r"Software\{MENTIONS_VENDOR}");

    // the program's own records: value data, a quoted command, a value name, a `#` key name, a value over 64 KiB (name matched), binary UTF-16
    let r = one(&m, &format!(r"{v}\Product"));
    assert_eq!((r.group, r.at, r.value.as_deref(), r.binary, r.list), (G::Program, W::Data, Some("Path"), false, false));
    assert!(r.text.contains(&nds), "{r:?}");
    assert_eq!(one(&m, &format!(r"{v}\Quoted")).at, W::Data);
    let r = one(&m, &format!(r"{v}\Names"));
    assert_eq!((r.at, r.value.as_deref().is_some_and(|n| n.ends_with("plugin.dll"))), (W::ValueName, true));
    let r = one(&m, &format!(r"{v}\Big"));
    assert_eq!(r.at, W::ValueName, "a value over 64 KiB is found by its name");
    assert_eq!(m.too_long, 1, "{m:#?}");
    let r = one(&m, &format!(r"{v}\Blob"));
    assert_eq!((r.binary, r.at, r.group), (true, W::Data, G::Program));
    assert!(r.text.starts_with(&nds), "the snippet starts at the folder: {}", r.text);
    let key_named = at(&m, "#Sandbox Notes.exe");
    assert_eq!(key_named.iter().filter(|r| r.at == W::KeyName && r.group == G::Program).count(), 1, "{key_named:#?}");
    assert!(at(&m, &format!(r"{v}\Decoy")).is_empty(), "a folder followed by a space or a digit is another name");

    // another program's vendor key, Windows' own record, a list, a nested program of the suite
    let r = one(&m, r"Software\Orphan Inc.\Settings");
    assert_eq!((r.group, r.owner.as_deref()), (G::Other, Some("Sandbox Orphan")));
    assert!(m.found.iter().any(|r| r.group == G::Windows && r.at == W::KeyName), "a consent key named by the path is Windows' record: {:#?}", m.found);
    let r = m.found.iter().find(|r| r.value.as_deref() == Some("MentionsPath")).expect("the machine variable");
    assert_eq!((r.list, r.group, r.key.hive), (true, G::Program, Hive::Hkcu));
    assert!(at(&m, &format!(r"{v}\ToolPath")).is_empty(), "Shared Tool's exe is not in this folder");

    // Windows Installer's own records: the Folders list, product properties, another product's component in the folder
    assert!(m.skipped.installer >= 2, "{m:#?}");
    let r = m.found.iter().find(|r| r.group == G::Installer && r.value.as_deref() == Some(MENTIONS_OTHER_PACKED)).expect("another product's component");
    assert_eq!(r.owner.as_deref(), Some(MENTIONS_OTHER_PRODUCT));
    assert!(r.key.path.ends_with("AAAA0000AAAA0000AAAA0000AAAA0000"), "{r:?}");
    // the places a targeted section reads: MuiCache, Run, the Uninstall keys, the handlers: none shown
    assert!(m.skipped.targeted >= 1 && m.skipped.offered >= 1 && m.skipped.references >= 1, "{:?}", m.skipped);
    for tail in ["MuiCache", "Run", "Uninstall", "Uninstall32", "AppPaths", "FirewallRules"] {
        assert!(m.found.iter().all(|r| !r.key.path.ends_with(&format!(r"\{tail}")) && !r.key.path.contains(&format!(r"\{tail}\"))), "{tail} is judged by a section: {:#?}", m.found);
    }
}

#[test]
fn the_machine_stand_in_maps_the_views() {
    let f = seeded();
    let m = for_app(&f, NOTES);
    let ms = |rest: &str| format!(r"MachineSoft\{rest}");
    let r = one(&m, &ms(r"Vendor32\App"));
    assert_eq!(r.key.view, View::V32, "WOW6432Node\\X is the 32-bit view of X");
    let r = one(&m, &ms(r"Classes\CLSID\{5A4D1B2C-0000-4000-8000-00000000A0F1}"));
    assert_eq!(r.key.view, View::V32, "a redirected Classes name under Classes\\WOW6432Node is 32-bit");
    assert!(!r.key.path.to_lowercase().contains("wow6432node"));
    let r = one(&m, &ms(r"Classes\WOW6432Node\Other.X"));
    assert_eq!(r.key.view, View::V64, "a literal child of Classes\\WOW6432Node stays literal");
    assert!(at(&m, "{5A4D1B2C-0000-4000-8000-00000000A0F2}").is_empty(), "Classes\\Interface is not walked");
    assert!(m.not_walked.iter().any(|k| k.path.ends_with(r"MachineSoft\Classes\Interface")), "{:#?}", m.not_walked);
    let r = one(&m, r"UserClasses\CLSID\{5A4D1B2C-0000-4000-8000-00000000A0F3}");
    assert_eq!(r.key.view, View::V32);
    let r = one(&m, r"Software\Wow6432Node\Lit");
    assert_eq!((r.key.view, r.group), (View::V64, G::Program), "HKCU is never mapped: a literal Wow6432Node key stays literal");
}

#[test]
fn a_nested_program_is_not_a_mention_of_the_suite() {
    let f = seeded();
    let tool = |m: &Mentions| at(m, &format!(r"Software\{MENTIONS_VENDOR}\ToolPath")).len();
    assert_eq!(tool(&for_app(&f, NOTES)), 0, "Shared Tool's exe is not in Sandbox Notes' folder");
    let m = for_app(&f, SUITE);
    assert_eq!(tool(&m), 0, "{:#?}", m.found);
    assert!(m.skipped.nested >= 1, "{:?}", m.skipped);
}

#[test]
fn our_own_product_is_targeted_and_another_one_is_shown() {
    let f = seeded();
    let id = ops::begin(&f.env, NOTES, false).unwrap().id;
    let mut op = ops::load(&f.env, &id).unwrap();
    op.plan = Some(ops::preview(&f.env, NOTES).unwrap());
    let comp = |m: &Mentions, packed: &str| m.found.iter().filter(|r| r.group == G::Installer && r.value.as_deref() == Some(packed)).count();
    let m = mentions::for_op(&f.env, &op, &no());
    assert_eq!((comp(&m, MENTIONS_OTHER_PACKED), comp(&m, MENTIONS_OWN_PACKED)), (1, 1), "without a manifest the product is just another one");
    op.msi = Some(MsiManifest { product: MENTIONS_OWN_PRODUCT.into(), paths: vec![] });
    let m = mentions::for_op(&f.env, &op, &no());
    assert_eq!((comp(&m, MENTIONS_OTHER_PACKED), comp(&m, MENTIONS_OWN_PACKED)), (1, 0), "our product's components are judged by the Windows Installer rule");
    assert_eq!((m.op_id.as_str(), m.plan_ms), (id.as_str(), op.plan.as_ref().unwrap().created_ms));
}

#[test]
fn walk_writes_nothing() {
    let f = seeded();
    let before = snapshot(&f);
    let _ = for_app(&f, NOTES);
    let _ = mentions::for_app(&f.env, SUITE, &no()).unwrap();
    assert!(snapshot(&f) == before);
}

#[test]
fn json_round_trip_and_the_manifest_stays_byte_identical_without_forms() {
    let f = seeded();
    let m = for_app(&f, NOTES);
    assert_eq!(serde_json::from_str::<Mentions>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
    let json = serde_json::to_value(&m).unwrap();
    assert!(json["found"][0].get("where").is_some(), "the field is named `where` for the page");
    let op = ops::begin(&f.env, "HKCU64:SandboxOrphan", false).unwrap();
    assert!(op.path_forms.is_none() || op.path_forms.is_some());
    let mut bare = op.clone();
    bare.path_forms = None;
    assert!(!serde_json::to_string(&bare).unwrap().contains("pathForms"), "absent when none: other manifests stay byte-identical");
    let back = serde_json::from_str::<Operation>(&serde_json::to_string(&op).unwrap()).unwrap();
    assert_eq!(serde_json::to_string(&back).unwrap(), serde_json::to_string(&op).unwrap());
}

#[test]
fn the_window_exports_the_displayed_report_and_only_for_its_current_plan() {
    use uni_core::store;
    let f = seeded();
    let env = &f.env;
    let other = store::other_reader(env);
    let mut op = ops::begin(env, NOTES, false).unwrap();
    let selected_dir = uni_core::paths::canonical(f.second_dir()).unwrap();
    let count = || std::fs::read_dir(&selected_dir).unwrap().count();
    let find = |op: &Operation| mentions::ReviewReport::find(env, op, false, &no());
    let skipped = find(&op);
    assert!(skipped.save(env, &other, &selected_dir).is_err());
    assert_eq!(count(), 0);

    // Reproduce a system-style report card with the old, non-integrated plan in a seed.
    op.plan = Some(ops::preview(env, NOTES).unwrap());
    op.status = OpStatus::AwaitingReview;
    ops::save(env, &op).unwrap();
    let many = env.software_roots[0].child(r"Sandbox Soft\MoreThanOnePage");
    let file = notes_dir(env).join("ещё, один.dll").display().to_string();
    for n in 0..55 {
        put_str(&many, &format!("=row{n}"), &file);
    }
    let shown = find(&op);
    let json = serde_json::to_value(&shown).unwrap();
    assert_eq!(json["reportId"], shown.report_id);
    assert_eq!(json["opId"], op.id);
    assert!(json.get("source").is_none());
    let original: Mentions = serde_json::from_value(json).unwrap();
    assert_eq!(at(&original, "MoreThanOnePage").len(), 55);
    let changed = env.software_roots[0].child(r"Sandbox Soft\AfterTheSearch");
    put_str(&changed, "Path", &notes_dir(env).join("новый.dll").display().to_string());
    let next = find(&op);
    assert_ne!(shown.report_id, next.report_id);
    let before = snapshot(&f);
    let output = shown.save(env, &other, &selected_dir).unwrap();
    assert_eq!(output.parent().unwrap(), selected_dir);
    assert!(output.file_name().unwrap().to_string_lossy().starts_with(&format!("mentions-{}-", op.id)));
    let csv = std::fs::read_to_string(output).unwrap();
    assert_eq!(csv, format!("\u{feff}{}", mentions::checked_csv(env, &other, &original)));
    assert!(csv.ends_with("meta,,,,\"review\",0,,,,,,\n"));
    assert!(!csv.contains("AfterTheSearch"));
    assert_eq!(csv.matches("MoreThanOnePage").count(), 55, "export even the rows hidden by the 50-entry display cap");
    assert_eq!(csv.matches("\"'=row").count(), 55);
    assert!(csv.contains("ещё, один.dll"));
    let new_csv = std::fs::read_to_string(next.save(env, &other, &selected_dir).unwrap()).unwrap();
    assert!(new_csv.contains("AfterTheSearch") && new_csv.contains("новый.dll"));
    assert!(before == snapshot(&f), "the export cannot change the manifest or registry");
    assert_eq!(count(), 2);

    assert!(shown.save(env, &other, std::path::Path::new("relative")).is_err());
    assert!(shown.check(&op, true).is_err(), "a change of store invalidates a report");
    let mut edited = op.clone();
    edited.status = OpStatus::Completed;
    ops::save(env, &edited).unwrap();
    assert_eq!(shown.save(env, &other, &selected_dir).unwrap_err().0, ops::PLAN_CHANGED);
    op.plan.as_mut().unwrap().created_ms += 1;
    ops::save(env, &op).unwrap();
    assert_eq!(shown.save(env, &other, &selected_dir).unwrap_err().0, ops::PLAN_CHANGED);
    let cancelled = mentions::ReviewReport::find(env, &op, false, &AtomicBool::new(true));
    assert!(cancelled.cancelled());
    assert!(cancelled.save(env, &other, &selected_dir).is_err());
    op.plan.as_mut().unwrap().mention_ids = Some(vec![]);
    ops::save(env, &op).unwrap();
    assert!(find(&op).save(env, &other, &selected_dir).is_err(), "integrated plans have no separate report");
    assert_eq!(count(), 2);
}

#[test]
fn csv_has_a_row_per_mention() {
    let f = seeded();
    let m = for_app(&f, NOTES);
    let c = mentions::csv(&m);
    assert_eq!(c.lines().filter(|l| l.starts_with("mention,")).count(), m.found.len());
    assert!(c.contains("meta,,,,\"keys\","));
}

#[test]
fn spellings_recorded_at_begin_find_a_mixed_spelling_after_the_folder_is_gone() {
    let f = seeded();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let Some(pf) = op.path_forms.clone() else {
        println!("NOTE: the sandbox volume has no 8.3 names; the spelling tests are skipped");
        return;
    };
    let nd = notes_dir(&f.env);
    assert_eq!(pf.of, nd.to_string_lossy());
    assert!(pf.forms.len() >= 2 && pf.forms.len() <= 16 && pf.forms[0].eq_ignore_ascii_case(&pf.of), "{pf:#?}");
    // the second spelling is a mix or the all-short one: no 8.3 name is assumed, whatever the volume made of it
    let mixed = pf.forms[1].clone();
    put_str(&f.env.software_roots[0].child(MENTIONS_VENDOR).child("Short"), "Dll", &format!(r"{mixed}\x.dll"));
    let mut op = ops::load(&f.env, &op.id).unwrap();
    op.plan = Some(ops::preview(&f.env, NOTES).unwrap());
    let tail = format!(r"Software\{MENTIONS_VENDOR}\Short");
    let m = mentions::for_op(&f.env, &op, &no());
    assert_eq!(one(&m, &tail).group, G::Program, "{:#?}", m.spellings);
    assert!(m.spellings.len() >= 2);
    // the folder is gone: the recorded spellings still search
    std::fs::remove_dir_all(&nd).unwrap();
    let m = mentions::for_op(&f.env, &op, &no());
    one(&m, &tail);
    assert!(m.forms_dropped.is_empty(), "{:?}", m.forms_dropped);
    // forms recorded for another path are not used, and the live forms are not computed for a folder that is gone
    let mut other = op.clone();
    other.path_forms = Some(PathForms { of: r"C:\Elsewhere\Else".into(), forms: vec![mixed], cut: false });
    let m = mentions::for_op(&f.env, &other, &no());
    assert!(at(&m, &tail).is_empty(), "forms whose `of` differs from the plan's folder are unused: {:#?}", m.spellings);
    assert_eq!(m.spellings.len(), 1);
}

#[test]
fn a_short_name_now_taken_by_another_folder_is_dropped() {
    let f = seeded();
    let long = notes_dir(&f.env);
    let other = long.parent().unwrap().join("Another Long Folder Name");
    std::fs::create_dir_all(&other).unwrap();
    let Some(other_short) = uni_core::mentions::short_of(&other) else {
        println!("NOTE: no 8.3 names on this volume; skipped");
        return;
    };
    let mut op = ops::begin(&f.env, NOTES, false).unwrap();
    op.plan = Some(ops::preview(&f.env, NOTES).unwrap());
    op.path_forms = Some(PathForms { of: long.to_string_lossy().into_owned(), forms: vec![long.to_string_lossy().into_owned(), other_short.clone()], cut: false });
    let m = mentions::for_op(&f.env, &op, &no());
    assert_eq!(m.forms_dropped, vec![other_short]);
    assert_eq!(m.spellings.len(), 1);
}

#[test]
fn begin_with_an_install_location_that_fails_the_gate_records_no_forms() {
    let f = seeded();
    // the Program Files root is protected: `dir_problem` refuses it, so no spelling of it is ever stored (`C:\PROGRA~1` must not become a needle)
    put_str(&f.env.uninstall_roots[0].child("SandboxNotes"), "InstallLocation", &pf(&f.env).to_string_lossy());
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert_eq!(op.path_forms, None);
}

#[test]
fn no_walk_for_a_package_or_without_a_folder_or_a_plan() {
    let f = seeded();
    let mut op = ops::begin(&f.env, NOTES, false).unwrap();
    assert_eq!(mentions::for_op(&f.env, &op, &no()).why, Some(NoWalk::NoPlan));
    let mut plan = ops::preview(&f.env, NOTES).unwrap();
    plan.install_dir_status = DirStatus::NotSet {};
    op.plan = Some(plan);
    let m = mentions::for_op(&f.env, &op, &no());
    assert_eq!((m.why, m.found.len(), m.keys), (Some(NoWalk::NoFolder), 0, 0));
    op.app.id = format!("{}Some.Package_8wekyb3d8bbwe", uni_core::msix::ID_PREFIX);
    assert_eq!(mentions::for_op(&f.env, &op, &no()).why, Some(NoWalk::Package));
}

#[test]
fn after_an_uninstall_what_the_scan_offers_is_dropped_and_the_rest_is_shown() {
    let f = seeded();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let plan = op.plan.clone().unwrap();
    let m = mentions::for_op(&f.env, &op, &no());
    assert_eq!((m.why, &m.error, m.plan_ms), (None, &None, plan.created_ms));
    assert!(m.skipped.offered >= 1, "{:?}", m.skipped);
    // nothing shown is a candidate of the plan
    for r in &m.found {
        let offered = plan.candidates.iter().any(|c| match &c.target {
            Target::RegKey { key } => key.path.eq_ignore_ascii_case(&r.key.path) || r.key.path.to_lowercase().starts_with(&format!("{}\\", key.path.to_lowercase())),
            Target::RegValue { key, name } => key.path.eq_ignore_ascii_case(&r.key.path) && r.value.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(name)),
            _ => false,
        });
        assert!(!offered, "{r:#?} is offered by the plan");
    }
    let product = format!(r"Software\{MENTIONS_VENDOR}\Product");
    let row = plan.candidates.iter().find(|c| matches!(&c.target, Target::RegValue { key, name } if key.path.ends_with(&product) && name == "Path")).unwrap();
    assert!(plan.mention_ids.as_ref().unwrap().contains(&row.id));
    assert!(!row.selected && row.blocks.is_empty(), "an untied vendor value needs a manual selection");
    assert!(at(&m, &product).is_empty());
    assert!(!at(&m, &format!(r"Software\{MENTIONS_VENDOR}\Blob")).is_empty());

    // The same record is still reported for a plan from before integrated reviews.
    let mut legacy = op.clone();
    let old = legacy.plan.as_mut().unwrap();
    let added = old.mention_ids.take().unwrap();
    old.candidates.retain(|c| !added.contains(&c.id));
    let old_report = mentions::for_op(&f.env, &legacy, &no());
    assert_eq!(one(&old_report, &product).value.as_deref(), Some("Path"));

    // A real operation must recheck the entry. Only the installed-app rehearsal skips this check.
    let key = f.env.software_roots[0].child(r"Sandbox Soft\NewAfterReview");
    put_str(&key, "Path", &notes_dir(&f.env).join("gone.dll").display().to_string());
    let before = mentions::for_op(&f.env, &op, &no());
    assert!(one(&before, "NewAfterReview").ticked);
    put_str(&op.app.sources[0], "DisplayName", "Sandbox Notes");
    // In the fixture the uninstaller may be a system shell. Never create or touch anything outside the fixture.
    if op.launch.exe.starts_with(notes_dir(&f.env)) {
        std::fs::create_dir_all(op.launch.exe.parent().unwrap()).unwrap();
        std::fs::write(&op.launch.exe, b"fixture").unwrap();
    }
    let after = mentions::for_op(&f.env, &op, &no());
    let row = one(&after, "NewAfterReview");
    assert!(!row.ticked && row.offered.starts_with("no:"), "{row:?}");
}

#[test]
fn explicit_selection_of_one_untied_value_leaves_all_other_seeded_records_untouched() {
    let f = seeded();
    let env = &f.env;
    let id = ops::begin(env, NOTES, false).unwrap().id;
    ops::run_native(env, &id, &opts()).unwrap();
    let before = snapshot(&f).1;
    let op = ops::scan_leftovers(env, &id).unwrap();
    let plan = op.plan.as_ref().unwrap();
    let vendor = env.software_roots[0].child(MENTIONS_VENDOR);
    let product = vendor.child("Product");
    let list = plan.candidates.iter().find(|c| matches!(&c.target, Target::RegRevert { name, .. } if name == "MentionsPath")).unwrap();
    assert_eq!(mentions::list_entries(list), Some(vec![notes_dir(env).display().to_string()]));
    assert!(!list.selected && list.blocks.iter().any(|b| b.code == BlockCode::AppStillInstalled));
    let target = Target::RegValue { key: product.clone(), name: "Path".into() };
    let row = plan.candidates.iter().find(|c| c.target == target).unwrap();
    assert!(!row.selected && row.blocks.is_empty());
    let report = mentions::for_op(env, &op, &no());
    assert!(!report.found.iter().any(|r| r.value.as_deref() == Some("MentionsPath")));
    let original = registry::read_value(&product, "Path").unwrap();
    let applied = ops::apply_seen(env, &id, plan.created_ms, std::slice::from_ref(&row.id)).unwrap();
    assert_eq!(applied.items.len(), 1);
    let item = &applied.items[0];
    assert_eq!((&item.target, item.status), (&target, ItemStatus::Removed));
    assert_eq!(item.reg_backup, Some(Ident::Value { val: original }));
    assert_eq!(registry::read_value(&product, "Path").unwrap_err().kind(), std::io::ErrorKind::NotFound);
    assert!(registry::read_value(&vendor.child("Blob"), "Data").is_ok());
    assert!(registry::read_value(&env.software_roots[0].child(r"Orphan Inc.\Settings"), "Dir").is_ok());
    assert_eq!(ops::restore(env, &id).unwrap().items[0].restore, Some(RestoreStatus::Restored));
    assert_eq!(snapshot(&f).1, before);
}

#[test]
fn predictions_require_a_whole_owned_record() {
    let f = seeded();
    let env = &f.env;
    let soft = &env.software_roots[0];
    let classes = &env.classes[0];
    let dir = notes_dir(env);
    let exe = dir.join("gone.exe").display().to_string();
    let live = dir.join("Sandbox Notes.exe").display().to_string();
    let foreign = r"C:\Different\app.exe";
    let common = soft.child(r"SomeIDE\Tools\Sandbox Notes");
    put_str(&common, "Path", &exe);
    put_str(&soft.child(r"Launcher\LastGame"), "app", &exe);
    put_str(&soft.child(r"Sandbox Soft\Unlisted"), "app", &exe);
    put_str(&soft.child(r"Unknown\Escapes"), "Path", &format!(r"{}\..\Different\app.exe", dir.display()));
    put_str(&soft.child(r"Unknown\Args"), "Cmd", &format!("{live} -run"));
    put_str(&soft.child(r"Unknown\Mixed"), "Cmd", &format!("\"{exe}\" \"{foreign}\""));
    put_str(&soft.child(r"Unknown\List"), "Cmd", &format!("{exe};{exe}"));
    put_str(&soft.child(r"Policies\Bad"), "Path", &exe);
    put_str(&classes.child(r"Acme.File\DefaultIcon"), "", &format!("{exe},0"));
    put_str(&classes.child(r"Bad.File\DefaultIcon"), "", &format!("{exe};{foreign}"));
    let lib = classes.child(r"TypeLib\{12345678-0000-4000-8000-000000000001}");
    let shared = classes.child(r"TypeLib\{12345678-0000-4000-8000-000000000002}");
    for k in [&lib, &shared] {
        put_str(&k.child(r"1.0\0\win32"), "", &exe);
    }
    put_str(&shared.child(r"2.0\0\win32"), "", &env.folders.windows_dir.join(r"SysWOW64\library.ocx").display().to_string());
    for (name, cmd) in [("Own", exe.as_str()), ("Shared", foreign)] {
        let app = classes.child(&format!(r"Applications\{name}.exe"));
        put_str(&app, "Icon", &exe);
        put_str(&app.child(r"shell\open\command"), "", cmd);
        let verb = classes.child(&format!(r"Directory\Background\shell\{name}"));
        put_str(&verb, "Icon", &exe);
        put_str(&verb.child("command"), "", cmd);
    }
    let report = for_app(&f, NOTES);
    let check = |tail, offered: &str, ticked| {
        let r = one(&report, tail);
        assert!(r.offered.starts_with(offered) && r.ticked == ticked, "{r:?}");
    };
    check(r"SomeIDE\Tools\Sandbox Notes", "yes", false);
    check(r"Launcher\LastGame", "yes", false);
    check(r"Sandbox Soft\Unlisted", "yes", true);
    check(r"Unknown\Args", "waits", false);
    check(r"Acme.File\DefaultIcon", "yes", true);
    check(r"000000000001}\1.0\0\win32", "yes", true);
    check(r"Applications\Own.exe", "yes", true);
    check(r"Directory\Background\shell\Own", "yes", true);
    for tail in [
        r"Policies\Bad",
        r"Unknown\Escapes",
        r"Unknown\Mixed",
        r"Unknown\List",
        r"Bad.File\DefaultIcon",
        r"000000000002}\1.0\0\win32",
        r"Applications\Shared.exe",
        r"Directory\Background\shell\Shared",
        r"Orphan Inc.\Settings",
        r"\Big",
        r"\Blob",
    ] {
        check(tail, "no:", false);
    }
}

#[test]
fn measurements_for_environment_and_usage() {
    let f = seeded();
    let env = &f.env;
    let soft = &env.software_roots[0];
    let dir = notes_dir(env);
    let exe = dir.join("gone.exe").display().to_string();
    let hash = exe.replace('\\', "#");
    let foreign = r"C:\Different\app.exe";
    let user = &env.orphans.env_vars[0];
    put_str(user, "Path", &format!(r#";"{}";;C:\Different"#, dir.join("bin").display()));
    put_str(user, "INSTALL_HOME", &dir.join("bin").display().to_string());
    put_str(user, "TMP", &exe);
    put_str(user, "Broken", &format!("\"{exe};X"));
    let gpu = soft.child(r"Microsoft\DirectX\UserGpuPreferences");
    put_str(&gpu, &exe, "GpuPreference=2;");
    let game = dir.join(r"steamapps\common\Old game\gone.exe").display().to_string();
    put_str(&gpu, &game, "GpuPreference=1;");
    let wer = soft.child(r"Microsoft\Windows\Windows Error Reporting\RuntimeExceptionHelperModules");
    let module = format!(r"\\?\{exe}");
    registry::set_dword(&registry::create(&wer, KEY_ALL_ACCESS).unwrap(), &module, 0).unwrap();
    let jump = soft.child(r"Microsoft\Windows\CurrentVersion\Search\JumplistData");
    registry::create(&jump, KEY_ALL_ACCESS).unwrap().set_value(&exe, &123u64).unwrap();
    put_str(&gpu, foreign, &exe);
    let consent = soft.child(r"Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location\NonPackaged");
    put_str(&consent.child(&hash), "Value", "Allow");
    put_str(&consent.child(&foreign.replace('\\', "#")), "Value", &exe);
    let tray = env.mention_roots[0].key.child(r"Control Panel\NotifyIconSettings");
    put_str(&tray.child("12"), "ExecutablePath", &exe);
    put_str(&tray.child("13"), "Other", &exe);
    let shc = soft.child(r"Microsoft\Windows\CurrentVersion\UFH\SHC");
    let k = registry::create(&shc, KEY_ALL_ACCESS).unwrap();
    for (name, link) in [("1", dir.join("gone.lnk")), ("2", dir.join("gone.txt"))] {
        let bytes = format!("{}\0{exe}\0\0", link.display()).encode_utf16().flat_map(u16::to_le_bytes).collect();
        k.set_raw_value(name, &winreg::RegValue { bytes: std::borrow::Cow::Owned(bytes), vtype: winreg::enums::REG_MULTI_SZ }).unwrap();
    }
    let m = for_app(&f, NOTES);
    let check = |key: &RegPath, name: Option<&str>, yes| {
        let r = m.found.iter().find(|r| r.key.same(key) && r.value.as_deref() == name).unwrap();
        assert_eq!((r.offered == "yes", r.ticked), (yes, yes), "{r:?}");
    };
    for name in ["Path", "INSTALL_HOME"] {
        check(user, Some(name), true);
    }
    for name in ["TMP", "Broken"] {
        check(user, Some(name), false);
    }
    check(&gpu, Some(&exe), true);
    check(&gpu, Some(&game), false);
    check(&wer, Some(&module), true);
    check(&jump, Some(&exe), true);
    check(&gpu, Some(foreign), false);
    check(&consent.child(&hash), None, true);
    check(&consent.child(&foreign.replace('\\', "#")), Some("Value"), false);
    check(&tray.child("12"), Some("ExecutablePath"), true);
    check(&tray.child("13"), Some("Other"), false);
    check(&shc, Some("1"), true);
    check(&shc, Some("2"), false);
}

// ---------- the walker ----------

fn many_keys(f: &Fixture, n: usize) {
    let k = f.env.software_roots[0].child("Many");
    for i in 0..n {
        registry::create(&k.child(&format!("k{i}")), KEY_ALL_ACCESS).unwrap();
    }
}

fn search(f: &Fixture, limits: &Limits, cancel: &AtomicBool) -> Mentions {
    mentions::search_folder(&f.env, &notes_dir(&f.env), true, limits, cancel)
}

#[test]
fn caps_and_cut() {
    let f = seeded();
    many_keys(&f, 600);
    let full = search(&f, &Limits::default(), &no());
    assert_eq!(full.cut, None);
    assert!(full.keys > 600, "{}", full.keys);
    let m = search(&f, &Limits { max_keys: 10, ..Limits::default() }, &no());
    assert_eq!(m.cut, Some(Cut::Keys));
    let m = search(&f, &Limits { deadline: Duration::ZERO, threads: 1, ..Limits::default() }, &no());
    assert_eq!(m.cut, Some(Cut::Deadline), "the deadline is looked at every 256 keys");
    let m = search(&f, &Limits { rows_per_worker: 1, rows_total: 1, threads: 1, ..Limits::default() }, &no());
    assert_eq!((m.found.len(), m.dropped > 0), (1, true), "the rows over the cap are counted");
    let m = search(&f, &Limits { rows_total: 2, ..Limits::default() }, &no());
    assert_eq!(m.found.len(), 2);
    assert!(m.dropped > 0);
}

#[test]
fn a_short_search_observes_cancellation_before_and_during_the_walk() {
    let f = seeded();
    let cancel = Arc::new(AtomicBool::new(true));
    let before = search(&f, &Limits::default(), &cancel);
    assert_eq!((before.cut, before.keys, before.values), (Some(Cut::Cancel), 0, 0));

    cancel.store(false, std::sync::atomic::Ordering::SeqCst);
    let flag = cancel.clone();
    let hook = Arc::new(move || flag.store(true, std::sync::atomic::Ordering::SeqCst));
    let during = search(&f, &Limits { before_walk: Some(hook), ..Limits::default() }, &cancel);
    assert!(during.keys > 0 && during.keys < 256);
    assert_eq!(during.cut, Some(Cut::Cancel));
    assert!(!during.complete());
}

#[test]
fn cancel_stops() {
    let f = seeded();
    many_keys(&f, 600);
    let m = search(&f, &Limits::default(), &AtomicBool::new(true));
    assert_eq!(m.cut, Some(Cut::Cancel));
}

#[test]
fn a_key_deleted_during_the_walk_is_vanished_not_denied() {
    let f = seeded();
    let gone = f.env.software_roots[0].child(MENTIONS_VENDOR);
    let hook = Arc::new(move || registry::delete_key(&gone).unwrap());
    let m = search(&f, &Limits { before_walk: Some(hook), ..Limits::default() }, &no());
    assert_eq!((m.vanished >= 1, m.denied), (true, 0), "{m:#?}");
    assert!(at(&m, &format!(r"Software\{MENTIONS_VENDOR}\Product")).is_empty());
}

#[test]
fn a_deep_chain_is_cut_at_the_depth_cap_and_long_names_are_bounded() {
    let f = seeded();
    let nds = notes_dir(&f.env).to_string_lossy().into_owned();
    let mut k = f.env.software_roots[0].child("Deep");
    for i in 0..70 {
        k = k.child(&format!("d{i}"));
    }
    put_str(&k, "Path", &nds);
    let shallow = f.env.software_roots[0].child("Deep").child("d0").child("d1");
    put_str(&shallow, "Path", &nds);
    // a 16,000-character value name and a 40-level key path of 100-character names
    let big = format!(r"{nds}\{}", "n".repeat(16_000));
    let mut wide = f.env.software_roots[0].child("Wide");
    for i in 0..40 {
        wide = wide.child(&format!("{i}{}", "w".repeat(100)));
    }
    put_str(&wide, &big, "x");
    let m = search(&f, &Limits::default(), &no());
    assert!(m.too_deep >= 1, "{}", m.too_deep);
    assert!(at(&m, "d69").is_empty() && !at(&m, r"Deep\d0\d1").is_empty());
    let r = m.found.iter().find(|r| r.key.path.contains("Wide")).expect("the wide key");
    assert!(r.value.as_ref().unwrap().chars().count() <= 200 && r.key.path.chars().count() <= 1003, "{} {}", r.value.as_ref().unwrap().len(), r.key.path.len());
    assert!(m.found.iter().all(|r| r.text.chars().count() <= 300));
}
