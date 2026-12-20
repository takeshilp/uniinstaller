#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Look-alike folders as removable candidates (docs/lookalike-names.md "Removal"): the sandbox is "offering" (`lookalike::offering`), so the rules `squashed` and
//! `otherVendor` give Weak, never selected rows that apply and restore like any folder, and are judged again at apply.
mod common;
use common::Fixture;
use std::collections::BTreeMap;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::*;
use uni_core::{ops, paths, registry};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn lo(f: &Fixture) -> PathBuf {
    orphan_root(&f.env, "LocalAppData")
}

/// The two removable shapes for "Sandbox Notes": `Local\SandboxNotes` (squashed, a file, a subfolder, hidden) and `Roaming\Other Vendor\Sandbox Notes`.
fn folders(f: &Fixture) -> (PathBuf, PathBuf) {
    let sq = lo(f).join("SandboxNotes");
    let ov = roaming(&f.env).join("Other Vendor").join("Sandbox Notes");
    for d in [&sq, &ov] {
        fs::create_dir_all(d.join("cache")).unwrap();
        fs::write(d.join("a.ini"), b"[a]\n").unwrap();
        fs::write(d.join("cache").join("c.bin"), b"cache").unwrap();
    }
    assert!(std::process::Command::new("attrib").arg("+h").arg(sq.join("a.ini")).status().unwrap().success());
    (sq, ov)
}

fn scanned(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    assert!(op.native.as_ref().unwrap().launch_error.is_none());
    ops::scan_leftovers(&f.env, &op.id).unwrap()
}

fn offered(op: &Operation) -> Vec<&Candidate> {
    op.plan.as_ref().unwrap().candidates.iter().filter(|c| c.group == Group::Lookalike).collect()
}

fn id_of(op: &Operation, p: &Path) -> String {
    offered(op).into_iter().find(|c| matches!(&c.target, Target::Path { path, .. } if paths::norm(path) == paths::norm(p))).unwrap_or_else(|| panic!("no look-alike candidate for {}", p.display())).id.clone()
}

fn status(op: &Operation, id: &str) -> ItemStatus {
    op.items.iter().find(|i| i.candidate_id == id).unwrap_or_else(|| panic!("no item {id}")).status
}

#[derive(PartialEq, Debug)]
enum Node {
    File(Vec<u8>, u32),
    Dir,
    Link,
}

/// Every file with its bytes and its hidden attribute, every folder and link of the sandbox, to prove that a restore puts back exactly what was removed.
fn tree(f: &Fixture) -> BTreeMap<String, Node> {
    let mut out = BTreeMap::new();
    let mut stack = vec![f.root.clone()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if paths::norm(&p) == paths::norm(&f.env.data_dir) {
                continue;
            }
            let key = paths::norm(&p);
            if paths::is_reparse(&p).unwrap() {
                out.insert(key, Node::Link);
            } else if p.is_dir() {
                out.insert(key, Node::Dir);
                stack.push(p);
            } else {
                out.insert(key, Node::File(fs::read(&p).unwrap(), fs::metadata(&p).unwrap().file_attributes() & 0x2));
            }
        }
    }
    out
}

/// Registers another listed program.
fn program(f: &Fixture, key: &str, name: &str) {
    let k = registry::create(&f.env.uninstall_roots[0].child(key), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", name, false).unwrap();
    registry::set_string(&k, "UninstallString", "cmd /c exit", false).unwrap();
}

#[test]
fn the_two_rules_give_weak_ticked_rows_that_apply_and_restore() {
    let f = Fixture::new();
    let (sq, ov) = folders(&f);
    let op = scanned(&f);
    let rows = offered(&op);
    assert_eq!(rows.len(), 2, "{:#?}", op.plan.as_ref().unwrap().candidates.iter().map(|c| (&c.id, c.group, &c.blocks)).collect::<Vec<_>>());
    for c in &rows {
        assert_eq!((c.tier, c.selected, c.score), (Tier::Weak, true, 15), "D1: Weak and ticked: {c:?}");
        assert!(c.blocks.is_empty(), "{:?}", c.blocks);
        assert_eq!(c.evidence.len(), 1);
        assert_eq!(c.evidence[0].code, EvidenceCode::Lookalike);
    }
    let rule = |p: &Path| &rows.iter().find(|c| matches!(&c.target, Target::Path { path, .. } if path == p)).unwrap().evidence[0].detail;
    assert_eq!((rule(&sq).as_str(), rule(&ov).as_str()), ("squashed", "otherVendor"));
    assert!(op.plan.as_ref().unwrap().lookalikes.is_empty(), "offered rows leave the report");
    let before = tree(&f);
    let ids = vec![id_of(&op, &sq), id_of(&op, &ov)];
    let done = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(ids.iter().all(|i| status(&done, i) == ItemStatus::Removed), "{:#?}", done.items);
    assert!(!sq.exists() && !ov.exists());
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert!(ids.iter().all(|i| restored.items.iter().find(|x| &x.candidate_id == i).unwrap().restore == Some(RestoreStatus::Restored)), "{:#?}", restored.items);
    let after = tree(&f);
    assert_eq!(before.iter().filter(|(k, _)| k.contains("sandboxnotes") || k.contains("other vendor")).count(), after.iter().filter(|(k, _)| k.contains("sandboxnotes") || k.contains("other vendor")).count());
    for (k, v) in &before {
        if k.contains("other vendor") || k.ends_with("\\sandboxnotes") || k.contains("\\sandboxnotes\\") {
            assert_eq!(after.get(k), Some(v), "{k} is back as it was (bytes, hidden attribute)");
        }
    }
    assert_eq!(fs::metadata(sq.join("a.ini")).unwrap().file_attributes() & 0x2, 0x2, "the hidden attribute came back");
}

#[test]
fn apply_judges_again_with_the_programs_of_that_moment() {
    let f = Fixture::new();
    let (sq, ov) = folders(&f);
    let op = scanned(&f);
    let (a, b) = (id_of(&op, &sq), id_of(&op, &ov));
    // a sibling appears after the scan: its name holds every word of the target's
    program(&f, "NotesBeta", "Sandbox Notes Beta");
    let done = ops::apply(&f.env, &op.id, &[a.clone(), b.clone()]).unwrap();
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Blocked), "{:#?}", done.items);
    assert!(sq.exists() && ov.exists(), "nothing was moved");
}

#[test]
fn a_changed_folder_is_left_untouched_and_a_tampered_row_is_blocked() {
    let f = Fixture::new();
    let (sq, _ov) = folders(&f);
    let op = scanned(&f);
    let a = id_of(&op, &sq);
    fs::write(sq.join("new.txt"), b"later").unwrap();
    let done = ops::apply(&f.env, &op.id, std::slice::from_ref(&a)).unwrap();
    assert_eq!(status(&done, &a), ItemStatus::Changed);
    assert!(sq.join("new.txt").exists());
    // a manifest that names a folder three levels down, or one in Program Files, is judged blocked at apply
    let deep = lo(&f).join("A").join("B").join("SandboxNotes");
    let pfd = pf(&f.env).join("SandboxNotes");
    for d in [&deep, &pfd] {
        fs::create_dir_all(d).unwrap();
        fs::write(d.join("x"), b"x").unwrap();
    }
    let mut o = ops::load(&f.env, &op.id).unwrap();
    for (c, p) in o.plan.as_mut().unwrap().candidates.iter_mut().filter(|c| c.group == Group::Lookalike).zip([deep.clone(), pfd.clone()]) {
        c.target = Target::Path { path: p, kind: PathKind::Dir };
    }
    ops::save(&f.env, &o).unwrap();
    let ids: Vec<String> = offered(&o).iter().map(|c| c.id.clone()).collect();
    let done = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(done.items.iter().filter(|i| ids.contains(&i.candidate_id)).all(|i| i.status == ItemStatus::Blocked), "{:#?}", done.items);
    assert!(deep.join("x").exists() && pfd.join("x").exists());
}

#[test]
fn restore_does_not_judge_anchors_again() {
    let f = Fixture::new();
    let (sq, _ov) = folders(&f);
    let op = scanned(&f);
    let a = id_of(&op, &sq);
    let done = ops::apply(&f.env, &op.id, std::slice::from_ref(&a)).unwrap();
    assert_eq!(status(&done, &a), ItemStatus::Removed);
    program(&f, "NotesBeta", "Sandbox Notes Beta");
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.items.iter().find(|i| i.candidate_id == a).unwrap().restore, Some(RestoreStatus::Restored));
    assert!(sq.join("cache").join("c.bin").exists());
}

#[test]
fn the_switch_decides_what_the_real_system_offers() {
    let f = Fixture::new();
    let (sq, ov) = folders(&f);
    let mut real = f.env.clone();
    real.sandbox = false;
    let app = ops::describe(&f.env, NOTES).unwrap().app;
    let others = uni_core::inventory::list_apps(&f.env, true).unwrap().into_iter().filter(|a| a.id != NOTES).collect::<Vec<_>>();
    let plan = uni_core::scan::scan(&real, &app, None, &others, true, None, None, None).unwrap();
    if uni_core::lookalike::OFFER {
        let mut offered: Vec<PathBuf> = plan.candidates.iter().filter(|c| c.group == Group::Lookalike).filter_map(|c| match &c.target { Target::Path { path, .. } => Some(path.clone()), _ => None }).collect();
        offered.sort();
        let mut want = vec![sq.clone(), ov.clone()];
        want.sort();
        assert_eq!(offered, want, "the switch is on: the real system offers both rows");
        assert!(plan.candidates.iter().filter(|c| c.group == Group::Lookalike).all(|c| c.selected), "D1: pre-checked like every unblocked row");
        return;
    }
    assert!(plan.candidates.iter().all(|c| c.group != Group::Lookalike));
    let mut got: Vec<PathBuf> = plan.lookalikes.iter().map(|l| l.path.clone()).collect();
    got.sort();
    assert!(got.contains(&sq) && got.contains(&ov), "{got:?}");
    // a forged plan that holds such a row never applies it either
    let c = Candidate { id: "x".into(), group: Group::Lookalike, target: Target::Path { path: sq.clone(), kind: PathKind::Dir }, size: 0, evidence: vec![], blocks: vec![], score: 15, tier: Tier::Weak, selected: false, ident: Ident::None {}, together: None, needs_rights: false, no_copy: false, volume: None };
    let anchors = uni_core::scan::anchors_of(&real, &others);
    let ctx = uni_core::scan::Ctx { env: &real, app: &app, launch: None, install_dir: None, ref_dir: None, anchors: &anchors, data_volume: uni_core::scan::data_volume(&f.env), msi: None, theirs: Default::default() };
    let e = uni_core::scan::evaluate(&ctx, c.group, &c.target);
    assert!(e.blocks.iter().any(|b| b.code == BlockCode::Unsupported), "{:?}", e.blocks);
}
