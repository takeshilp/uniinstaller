#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! References into a program's folder (docs/references.md). The sandbox seeds them for Sandbox Notes, plus rules for Sandbox Suite and for Shared
//! Tool inside the suite's folder. The records are never candidates; the only thing offered under a reference root is a handler's dangling `shell`
//! key (docs/handlers.md), and nothing else in the stand-ins is touched by apply and restore.
mod common;
use common::Fixture;
use std::path::Path;
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::safety::handler_base;
use uni_core::sandbox::*;
use uni_core::{ops, references, registry};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

/// (kind, label, missing) of every record, sorted.
fn rows(r: &References) -> Vec<(RefKind, String, bool)> {
    let mut v: Vec<_> = r.found.iter().map(|x| (x.kind, x.label.clone(), x.missing)).collect();
    v.sort();
    v
}

fn labels(f: &Fixture, id: &str) -> Vec<String> {
    ops::preview(&f.env, id).unwrap().references.unwrap().found.into_iter().map(|x| x.label).collect()
}

/// The stand-in trees (the CLSID stand-in of the 64-bit view lies inside `classes[0]`).
fn stand_ins(f: &Fixture) -> Vec<RegNode> {
    [&f.env.firewall_rules, &f.env.classes[0], &f.env.clsid[1], &f.env.event_log].into_iter().map(|k| registry::capture(k).unwrap()).collect()
}

#[test]
fn reports_references_into_the_folder() {
    let f = Fixture::new();
    let plan = ops::preview(&f.env, NOTES).unwrap();
    let r = plan.references.clone().expect("a section for a confirmed folder");
    assert_eq!((r.unchecked.len(), r.dropped, r.dropped_keys, &r.error), (0, 0, 0, &None), "{r:#?}");
    let mut want = vec![
        (RefKind::Firewall, "Sandbox Notes".to_string(), false),
        (RefKind::Firewall, "Sandbox Notes (old)".to_string(), true),
        (RefKind::Handler, r"Applications\Sandbox Notes.exe (open)".to_string(), false),
        (RefKind::Handler, "SandboxNotes.note (open)".to_string(), false),
        (RefKind::Com, format!("{NOTES_CLSID} Sandbox Notes Document"), false),
        (RefKind::Com, NOTES_SHELL_CLSID.to_string(), true),
        (RefKind::EventSource, r"Application\Sandbox Notes".to_string(), false),
    ];
    want.sort();
    assert_eq!(rows(&r), want);

    let nd = notes_dir(&f.env);
    let rule = r.found.iter().find(|x| x.value == "{SANDBOX-NOTES-IN}").unwrap();
    assert_eq!((&rule.key, &rule.path), (&f.env.firewall_rules, &nd.join("Sandbox Notes.exe")));
    let shell = r.found.iter().find(|x| x.label == NOTES_SHELL_CLSID).unwrap();
    assert_eq!((shell.key.view, &shell.path), (View::V32, &nd.join("notes-shell.dll")));
    assert_eq!(r.found.iter().find(|x| x.kind == RefKind::EventSource).unwrap().value, "EventMessageFile");

    assert_eq!(serde_json::from_str::<Plan>(&serde_json::to_string(&plan).unwrap()).unwrap(), plan);
    assert_eq!(serde_json::from_str::<RefKind>("\"runValue\"").unwrap(), RefKind::Other, "a later build's kind still loads");
}

/// The entry point of stage 5b: any path, also a single file.
#[test]
fn a_file_target_matches_only_that_file() {
    let f = Fixture::new();
    let exe = notes_dir(&f.env).join("Sandbox Notes.exe");
    let r = references::find(&f.env, &exe, false);
    assert_eq!(r.found.len(), 5, "{:#?}", r.found);
    assert!(r.found.iter().all(|x| !x.missing));
    assert_eq!(references::find(&f.env, &notes_dir(&f.env), true).found.len(), 7);
    assert_eq!(references::find(&f.env, Path::new(""), true), References::default());
    assert_eq!(references::find(&f.env, Path::new(r"C:\"), true), References::default(), "a drive root is no target");
}

#[test]
fn a_nested_programs_references_are_its_own() {
    let f = Fixture::new();
    assert_eq!(labels(&f, "HKCU64:SandboxSuite"), ["Sandbox Suite"]);
    assert_eq!(labels(&f, "HKCU64:SandboxSharedTool"), ["Sandbox Shared Tool"]);
}

#[test]
fn no_folder_no_section() {
    let f = Fixture::new();
    let plan = ops::preview(&f.env, "HKCU64:SandboxBroken").unwrap();
    assert_eq!(plan.references, None);
    assert!(!serde_json::to_string(&plan).unwrap().contains("\"references\""));
}

#[test]
fn folder_background_menu_and_skipped_logs() {
    let f = Fixture::new();
    let exe = notes_dir(&f.env).join("Sandbox Notes.exe");
    let k = registry::create(&f.env.classes[0].child(r"Directory\Background\shell\notes\command"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "", &format!("\"{}\" \"%V\"", exe.display()), false).unwrap();
    for log in ["Security", "State", "Parameters"] {
        let k = registry::create(&f.env.event_log.child(log).child("Sandbox Notes"), KEY_ALL_ACCESS).unwrap();
        registry::set_string(&k, "EventMessageFile", &exe.to_string_lossy(), false).unwrap();
    }
    let r = ops::preview(&f.env, NOTES).unwrap().references.unwrap();
    assert!(r.found.iter().any(|x| x.kind == RefKind::Handler && x.label == r"Directory\Background (notes)"), "{:#?}", r.found);
    assert!(r.found.iter().filter(|x| x.kind == RefKind::EventSource).all(|x| x.label == r"Application\Sandbox Notes"), "{:#?}", r.found);
    assert_eq!(r.found.len(), 8);
}

/// The stand-ins that are never candidates: the 32-bit CLSID root and the event log (`classes[0]` is judged on its own; the firewall rules of the
/// program's folder are candidates since docs/firewall.md).
fn untouchable(f: &Fixture) -> Vec<RegNode> {
    [&f.env.clsid[1], &f.env.event_log].into_iter().map(|k| registry::capture(k).unwrap()).collect()
}

/// Only dangling records are candidates under a reference root (handler shells, protocol and file-type keys, firewall rules); the CLSID-32 and
/// EventLog stand-ins the records name are never touched.
#[test]
fn only_dangling_records_become_candidates() {
    let f = Fixture::new();
    let before = stand_ins(&f);
    let keep = untouchable(&f);
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let plan = op.plan.clone().unwrap();
    let r = plan.references.clone().expect("a section after the uninstall");
    assert_eq!(r.found.len(), 7);
    assert!(r.found.iter().all(|x| x.missing), "the uninstaller deleted the exe: {:#?}", r.found);
    let roots: Vec<&RegPath> = [&f.env.firewall_rules, &f.env.event_log].into_iter().chain(&f.env.classes).chain(&f.env.clsid).collect();
    let mut shells = vec![];
    for c in &plan.candidates {
        if let Target::RegKey { key } | Target::RegValue { key, .. } | Target::RegRevert { key, .. } = &c.target {
            if !roots.iter().any(|r| key.same(r) || key.below(r).is_some()) {
                continue;
            }
            assert!(c.group == Group::Handlers && !c.selected && matches!(&c.target, Target::RegKey { key } if handler_base(&f.env, key).is_some()), "{c:?}");
            shells.push(c.id.clone());
        }
    }
    let classes = f.env.classes[0].path.to_lowercase();
    assert_eq!(shells, [format!(r"key:hkcu64:{classes}\applications\sandbox notes.exe\shell"), format!(r"key:hkcu64:{classes}\sandboxnotes.note\shell")]);
    assert_eq!(stand_ins(&f), before, "after the scan");
    // Ids built from the references are not candidates, so apply ignores them.
    let fake: Vec<String> = r.found.iter().flat_map(|x| [ops::target_key(&Target::RegKey { key: x.key.clone() }), ops::target_key(&Target::RegValue { key: x.key.clone(), name: x.value.clone() })]).collect();
    let mut ids: Vec<String> = plan.candidates.iter().filter(|c| c.blocks.is_empty()).map(|c| c.id.clone()).collect();
    ids.extend(fake.iter().cloned());
    let applied = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(!applied.items.is_empty() && applied.items.iter().all(|i| !fake.contains(&i.candidate_id)));
    for id in &shells {
        assert_eq!(applied.items.iter().find(|i| &i.candidate_id == id).map(|i| i.status), Some(ItemStatus::Removed), "{id}");
    }
    assert_eq!(untouchable(&f), keep, "after apply");
    ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(untouchable(&f), keep, "after restore");
    assert_eq!(stand_ins(&f), before, "after restore");
}
