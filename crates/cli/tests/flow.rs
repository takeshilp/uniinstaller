#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! The write commands in process on a sandbox: the binding between a showing step and an acting step, the refusals, the exit codes.
mod common;
use common::*;
use uni_cli::exit::*;
use uni_cli::flow::{self, Opts};
use uni_core::model::*;
use uni_core::{batch, ops, registry};
use winreg::enums::KEY_ALL_ACCESS;

fn code(r: R<i32>) -> i32 {
    match r {
        Ok(c) => c,
        Err(f) => f.code,
    }
}

/// prepare -> uninstall of `ids` with the token; returns the exit code of the uninstall.
fn uninstalled(f: &Fx, ids: &[&str], tweak: impl FnOnce(&mut Opts)) -> i32 {
    let mut c = f.ctx(false, &[]);
    let tok = f.tok("list.json");
    assert_eq!(code(flow::prepare(&mut c, &Opts { out: Some(tok.clone()), ..opts(ids) })), 0);
    let mut o = Opts { seen: Some(tok), ..opts(ids) };
    tweak(&mut o);
    code(flow::uninstall(&mut c, &o))
}

fn ops_count(f: &Fx) -> usize {
    std::fs::read_dir(f.env.data_dir.join("operations")).map(|r| r.count()).unwrap_or(0)
}

#[test]
fn the_whole_flow_with_tokens() {
    let f = Fx::new();
    assert_eq!(uninstalled(&f, &[NOTES], |_| {}), 0);
    let op = f.only_op();
    assert_eq!(f.load(&op).status, OpStatus::AwaitingReview);
    let mut c = f.ctx(false, &[]);
    let plan_tok = f.tok("plan.json");
    assert_eq!(code(flow::review(&mut c, &Opts { out: Some(plan_tok.clone()), ..opts(&[&op]) })), 0);
    // a rescan makes the first token stale: nothing moves
    let before = serde_json::to_value(f.load(&op)).unwrap();
    let first = f.tok("first.json");
    std::fs::copy(&plan_tok, &first).unwrap();
    assert_eq!(code(flow::review(&mut c, &opts(&[&op]))), 0);
    assert_eq!(code(flow::apply(&mut c, &Opts { seen: Some(first), ..opts(&[&op]) })), REFUSED, "a plan made before the last rescan");
    let after_rescan = f.load(&op);
    assert!(after_rescan.items.is_empty() && after_rescan.status == OpStatus::AwaitingReview, "nothing was applied");
    assert_ne!(before["plan"]["createdMs"], serde_json::to_value(&after_rescan).unwrap()["plan"]["createdMs"], "the rescan made a newer plan");
    // the fresh token applies the default choice
    assert_eq!(code(flow::review(&mut c, &Opts { out: Some(plan_tok.clone()), ..opts(&[&op]) })), 0);
    let r = code(flow::apply(&mut c, &Opts { seen: Some(plan_tok.clone()), ..opts(&[&op]) }));
    assert!(r == DONE || r == ATTENTION, "{r}");
    let done = f.load(&op);
    assert!(done.items.iter().any(|i| i.status == ItemStatus::Removed), "{:?}", done.items.iter().map(|i| i.status).collect::<Vec<_>>());
    // the same token again: the plan is the same (apply does not rescan), the final items are skipped, nothing breaks
    assert!(matches!(code(flow::apply(&mut c, &Opts { seen: Some(plan_tok), ..opts(&[&op]) })), 0 | 3));
    // restore all through a history token, then a changed record is refused
    let hist = f.tok("op.json");
    assert_eq!(code(flow::history(&mut c, &Opts { out: Some(hist.clone()), ..opts(&[&op]) })), 0);
    assert_eq!(code(flow::restore(&mut c, &Opts { seen: Some(hist.clone()), ..opts(&[&op]) })), 0);
    assert_eq!(f.load(&op).status, OpStatus::Restored);
    assert_eq!(code(flow::restore(&mut c, &Opts { seen: Some(hist), ..opts(&[&op]) })), REFUSED, "nothing is left to restore");
}

#[test]
fn a_script_needs_a_showing_step() {
    let f = Fx::new();
    let mut c = f.ctx(false, &[]);
    assert_eq!(code(flow::uninstall(&mut c, &opts(&[NOTES]))), REFUSED, "not a console and no --seen");
    assert_eq!(ops_count(&f), 0);
    assert!(!f.env.data_dir.join("batches").exists());
    assert_eq!(code(flow::apply(&mut c, &opts(&["op-1"]))), ERROR, "an unknown operation is an error, not a run");
    assert_eq!(code(flow::uninstall(&mut c, &opts(&[]))), USAGE);
}

#[test]
fn a_token_of_another_program_or_an_edited_one_starts_nothing() {
    let f = Fx::new();
    let other = f.program("TokenY", "Token Y", &format!("{} /c exit 0", f.cmd()));
    let mut c = f.ctx(false, &[]);
    // Y's token given to a command that names X
    assert_eq!(code(flow::prepare(&mut c, &Opts { out: Some(f.tok("y.json")), ..opts(&[&other]) })), 0);
    assert_eq!(code(flow::uninstall(&mut c, &Opts { seen: Some(f.tok("y.json")), ..opts(&[NOTES]) })), REFUSED);
    // viaManager edited: the fresh prepare (no --managers) differs
    assert_eq!(code(flow::prepare(&mut c, &Opts { out: Some(f.tok("n.json")), ..opts(&[NOTES]) })), 0);
    let text = std::fs::read_to_string(f.tok("n.json")).unwrap().replace("\"viaManager\": false", "\"viaManager\": true");
    assert!(text.contains("\"viaManager\": true"));
    std::fs::write(f.tok("n.json"), text).unwrap();
    assert_eq!(code(flow::uninstall(&mut c, &Opts { seen: Some(f.tok("n.json")), ..opts(&[NOTES]) })), REFUSED);
    // an unknown field, and a file of another command
    std::fs::write(f.tok("x.json"), r#"{"kind":"uni-seen","version":1,"of":"prepare","entries":[],"extra":1}"#).unwrap();
    assert_eq!(code(flow::uninstall(&mut c, &Opts { seen: Some(f.tok("x.json")), ..opts(&[NOTES]) })), REFUSED);
    std::fs::write(f.tok("big.json"), vec![b' '; (uni_cli::seen::MAX_BYTES + 1) as usize]).unwrap();
    assert_eq!(code(flow::uninstall(&mut c, &Opts { seen: Some(f.tok("big.json")), ..opts(&[NOTES]) })), REFUSED);
    assert_eq!(code(flow::review(&mut c, &Opts { seen: Some(f.tok("n.json")), ..opts(&[NOTES]) })), USAGE, "a flag the command does not take is parsed by main; here an id that is no operation");
    assert_eq!(ops_count(&f), 0, "nothing started");
    assert!(!f.env.data_dir.join("batches").exists());
}

#[test]
fn batch_report_is_versioned_read_only_and_refuses_action_flags() {
    let f = Fx::new();
    let root = f.env.data_dir.parent().unwrap();
    let call = |args: &[&str]| std::process::Command::new(env!("CARGO_BIN_EXE_uni"))
        .env("UNIINSTALLER_SANDBOX", root).args(args).output().unwrap();
    let directory = f.env.data_dir.join("batches");
    assert_eq!(call(&["batch", "b-99"]).status.code(), Some(1));
    assert!(!directory.exists());
    let prepared = batch::prepare(&f.env, &[NOTES.into(), "HKCU64:SandboxSuite".into()], false);
    let mut b = batch::create(&f.env, &prepared, false, false).unwrap();
    b.items[0].skipped = Some(batch::CHANGED.into());
    batch::save(&f.env, &b).unwrap();
    let file = directory.join(format!("{}.json", b.id));
    let before = std::fs::read(&file).unwrap();
    let r = call(&["batch", &b.id, "--json"]);
    assert_eq!(r.status.code(), Some(0), "{}", String::from_utf8_lossy(&r.stderr));
    let json: serde_json::Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(json["version"], 1);
    assert_eq!(json["reason"], "interrupted");
    assert_eq!(json["items"][0]["state"], "skipped");
    assert_eq!(json["items"][0]["reason"], "changed");
    assert_eq!(json["items"][1]["state"], "notStarted");
    assert_eq!(json["canContinue"], true);
    assert!(!String::from_utf8_lossy(&r.stdout).contains("cmd.exe"));
    let plain = call(&["batch", &b.id]);
    assert!(plain.status.success() && String::from_utf8_lossy(&plain.stdout).contains("NotStarted"));
    for bad in ["--elevate", "--seen", "--out", "--apply", "--json-extra"] {
        assert_eq!(call(&["batch", &b.id, bad]).status.code(), Some(1));
    }
    assert_eq!(call(&["batch", "..\\b-1"]).status.code(), Some(1));
    assert_eq!(std::fs::read(file).unwrap(), before);
    assert_eq!(std::fs::read_dir(directory).unwrap().count(), 1);
    assert_eq!(ops_count(&f), 0);
    b.items[0].op_id = Some("op-1\nextra line".into());
    batch::save(&f.env, &b).unwrap();
    let malformed = call(&["batch", &b.id]);
    let plain = String::from_utf8_lossy(&malformed.stdout);
    assert!(malformed.status.success() && plain.contains("InvalidRecord"));
    assert!(!plain.contains("extra line"));
}

#[test]
fn reused_key_and_command_or_legacy_token_requires_a_new_preview() {
    let f = Fx::new();
    let mut c = f.ctx(false, &[]);
    let tok = f.tok("approved.json");
    let old = f.tok("legacy.json");
    assert_eq!(code(flow::prepare(&mut c, &Opts { out: Some(tok.clone()), ..opts(&[NOTES]) })), 0);
    let mut data: serde_json::Value = serde_json::from_slice(&std::fs::read(&tok).unwrap()).unwrap();
    data["entries"][0].as_object_mut().unwrap().remove("identity").unwrap();
    std::fs::write(&old, serde_json::to_vec(&data).unwrap()).unwrap();
    assert_eq!(code(flow::uninstall(&mut c, &Opts { seen: Some(old), ..opts(&[NOTES]) })), REFUSED);
    let k = registry::create(&f.env.uninstall_roots[0].child("SandboxNotes"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayVersion", "replacement", false).unwrap();
    assert_eq!(code(flow::uninstall(&mut c, &Opts { seen: Some(tok), ..opts(&[NOTES]) })), REFUSED);
    assert_eq!(ops_count(&f), 0);
    assert!(!f.env.data_dir.join("batches").exists());
}

#[test]
fn a_changed_uninstall_command_is_refused_before_anything_starts() {
    let f = Fx::new();
    let mut c = f.ctx(false, &[]);
    let tok = f.tok("list.json");
    assert_eq!(code(flow::prepare(&mut c, &Opts { out: Some(tok.clone()), ..opts(&[NOTES]) })), 0);
    let k = registry::create(&f.env.uninstall_roots[0].child("SandboxNotes"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "UninstallString", &format!("{} /c exit 7", f.cmd()), false).unwrap();
    assert_eq!(code(flow::uninstall(&mut c, &Opts { seen: Some(tok), ..opts(&[NOTES]) })), REFUSED);
    assert_eq!(ops_count(&f), 0);
}

#[test]
fn a_hidden_component_needs_hidden_ok() {
    let f = Fx::new();
    let id = f.program("HiddenOne", "Hidden One", &format!("{} /c exit 0", f.cmd()));
    registry::set_dword(&registry::create(&f.env.uninstall_roots[0].child("HiddenOne"), KEY_ALL_ACCESS).unwrap(), "SystemComponent", 1).unwrap();
    assert_eq!(uninstalled(&f, &[&id], |_| {}), REFUSED);
    assert_eq!(ops_count(&f), 0);
    // this uninstaller removes nothing, so the program is still listed: attention, not done
    assert_eq!(uninstalled(&f, &[&id], |o| o.hidden_ok = true), ATTENTION);
    assert_eq!(ops_count(&f), 1);
}

#[test]
fn the_debug_guard_stands() {
    let f = Fx::new();
    let mut c = f.ctx(true, &["y"]);
    // the same programs, but an environment that says "real system": a debug build refuses before anything is created
    c.own.sandbox = false;
    let r = flow::uninstall(&mut c, &opts(&[NOTES]));
    let e = r.unwrap_err();
    assert!(e.msg.contains("debug build"), "{e:?}");
    assert_eq!(ops_count(&f), 0);
    assert!(!f.env.data_dir.join("batches").exists());
}

#[test]
fn choices_that_need_a_confirmation_are_refused_whole() {
    let f = Fx::new();
    assert_eq!(uninstalled(&f, &[NOTES], |_| {}), 0);
    let op = f.only_op();
    let mut c = f.ctx(false, &[]);
    let tok = f.tok("plan.json");
    assert_eq!(code(flow::review(&mut c, &Opts { out: Some(tok.clone()), ..opts(&[&op]) })), 0);
    let stored = f.load(&op);
    let plan = stored.plan.as_ref().unwrap();
    let row = |pred: &dyn Fn(&Candidate) -> bool| plan.candidates.iter().position(pred).map(|i| (i + 1).to_string()).expect("a row of that kind");
    let svc = row(&|c| matches!(c.target, Target::Service { .. }));
    let at = |sel: &str, confirm: bool| code(flow::apply(&mut f.ctx(false, &[]), &Opts { seen: Some(tok.clone()), select: Some(sel.into()), confirm_system: confirm, ..opts(&[&op]) }));
    assert_eq!(at(&svc, false), REFUSED, "a service without --confirm-system");
    assert_eq!(at("999", true), REFUSED, "a row that does not exist");
    assert_eq!(at("x", true), USAGE, "a bad list");
    let after = f.load(&op);
    assert!(after.items.is_empty() && after.status == OpStatus::AwaitingReview, "nothing was applied");
    // --retry with nothing failed, and a token with an extra field (statuses are never read from it)
    assert_eq!(code(flow::apply(&mut c, &Opts { seen: Some(tok.clone()), retry: true, ..opts(&[&op]) })), REFUSED);
    let widened = std::fs::read_to_string(&tok).unwrap().replacen('{', r#"{"statuses":["locked"],"#, 1);
    std::fs::write(f.tok("wide.json"), widened).unwrap();
    assert_eq!(code(flow::apply(&mut c, &Opts { seen: Some(f.tok("wide.json")), retry: true, ..opts(&[&op]) })), REFUSED);
    assert_eq!(code(flow::apply(&mut c, &Opts { seen: Some(tok), retry: true, select: Some("1".into()), ..opts(&[&op]) })), USAGE);
}

#[test]
fn the_console_flow_asks_and_applies() {
    let f = Fx::new();
    // D1: the services and tasks are ticked like every row, and the console asks about them on their own (the 4th answer)
    let mut c = f.ctx(true, &["y", "list", "y", "y"]);
    let r = code(flow::uninstall(&mut c, &opts(&[NOTES])));
    assert!(r == DONE || r == ATTENTION, "{r}");
    let done = f.load(&f.only_op());
    assert!(done.items.iter().any(|i| i.status == ItemStatus::Removed), "the interactive review applied the default choice");
    assert!(done.items.iter().any(|i| matches!(i.target, Target::Service { .. }) && i.status == ItemStatus::Removed), "the service was removed after its own question");
    // a "no" at the question about services applies nothing, as before
    let k = Fx::new();
    let r = code(flow::uninstall(&mut k.ctx(true, &["y", "y", "n"]), &opts(&[NOTES])));
    assert_eq!(r, DONE);
    assert!(k.load(&k.only_op()).items.is_empty(), "nothing was applied");
    // a "no" at the first question starts nothing
    let g = Fx::new();
    assert_eq!(code(flow::uninstall(&mut g.ctx(true, &["n"]), &opts(&[NOTES]))), REFUSED);
    assert_eq!(ops_count(&g), 0);
    // a "no" at the review leaves the plan for later
    let h = Fx::new();
    let r = code(flow::uninstall(&mut h.ctx(true, &["y", "n"]), &opts(&[NOTES])));
    assert_eq!(r, DONE);
    assert!(h.load(&h.only_op()).items.is_empty());
}

#[test]
fn a_package_whose_data_cannot_be_kept_is_not_removed() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fx::new();
    uni_core::sandbox::seed_packages(&f.env).unwrap();
    let id = uni_core::msix::app_id(uni_core::sandbox::STORE_NOTES_FAMILY);
    let data = uni_core::sandbox::package_data(&f.env, uni_core::sandbox::STORE_NOTES_FAMILY);
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(data.join(r"LocalState\notes.txt")).unwrap();
    assert_eq!(uninstalled(&f, &[&id], |_| {}), ATTENTION, "KEEP_CANT");
    drop(held);
    assert!(data.join(r"LocalState\notes.txt").is_file(), "the data is untouched");
    assert!(uni_core::msix::registered(&f.env, uni_core::sandbox::STORE_NOTES_FAMILY).unwrap().is_some(), "the package is still there");
    assert!(batch::interrupted(&f.env).unwrap().is_empty());
}

#[test]
fn holders_and_close_retry_are_bound_to_what_was_shown() {
    let f = Fx::new();
    assert_eq!(uninstalled(&f, &[NOTES], |_| {}), 0);
    let op = f.only_op();
    let mut c = f.ctx(false, &[]);
    // a token of holders made for another operation, and a missing --seen
    assert_eq!(code(flow::holders(&mut c, &Opts { out: Some(f.tok("h.json")), ..opts(&[&op]) })), 0);
    assert_eq!(code(flow::close_retry(&mut c, &opts(&[&op]))), REFUSED, "no --seen");
    assert_eq!(code(flow::close_retry(&mut c, &Opts { seen: Some(f.tok("h.json")), ..opts(&["op-1"]) })), REFUSED, "another operation");
    // no locked items: nothing to close
    let r = flow::close_retry(&mut c, &Opts { seen: Some(f.tok("h.json")), ..opts(&[&op]) });
    assert!(r.is_err(), "no locked files: nothing to close");
    // holders that differ from the live ones: a token that names a process nobody holds
    let doctored = serde_json::json!({"kind":"uni-seen","version":1,"of":"holders","op":op,"holders":[{"pid":4242,"started":1,"name":"x","image":"x.exe","service":null,"kind":"mainWindow","block":null}]});
    std::fs::write(f.tok("d.json"), doctored.to_string()).unwrap();
    assert_eq!(code(flow::close_retry(&mut c, &Opts { seen: Some(f.tok("d.json")), ..opts(&[&op]) })), REFUSED);
}

#[test]
fn a_restore_point_is_attached_to_every_operation_of_the_queue() {
    let f = Fx::new();
    let b = f.program("RpTwo", "Rp Two", &format!("{} /c exit 0", f.cmd()));
    assert_eq!(uninstalled(&f, &[NOTES, &b], |o| o.restore_point = true), ATTENTION, "the second program stays listed");
    let ids: Vec<String> = std::fs::read_dir(f.env.data_dir.join("operations")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(ids.len(), 2);
    for id in ids {
        let p = f.load(&id).restore_point.expect("every operation of the queue carries the point");
        assert_eq!(p.outcome, PointOutcome::Created);
    }
    // a point that cannot be made refuses the whole queue before anything starts
    let g = Fx::new();
    std::fs::write(g.env.data_dir.parent().unwrap().join("restore-point-mode"), "off").unwrap();
    assert_eq!(uninstalled(&g, &[NOTES], |o| o.restore_point = true), REFUSED);
    assert_eq!(ops_count(&g), 0);
}

/// `uni shared-log` over the sandbox (roadmap 3l): import needs the matching program and never replaces silently, `check` never prints a string of the file,
/// export never overwrites, remove takes an id.
#[test]
fn shared_log_commands() {
    use uni_cli::shared_log::run;
    let fx = Fx::new();
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let today = std::process::Command::new("powershell").args(["-NoProfile", "-Command", "Get-Date -Format yyyy-MM-dd"]).output().unwrap();
    let today = String::from_utf8_lossy(&today.stdout).trim().to_string();
    let notes = uni_core::inventory::find_app(&fx.env, NOTES).unwrap();
    let file = fx.dir.join("friend.uni-log.json");
    let text = serde_json::json!({
        "format": "uniinstaller-shared-log", "version": 1, "traced": today,
        "program": { "name": notes.display_name, "publisher": notes.publisher, "version": notes.display_version, "key": "SandboxNotes", "scope": "user" },
        "entries": [{ "kind": "dir", "root": "localAppData", "rel": ["Some Odd Folder"] }]
    });
    std::fs::write(&file, text.to_string()).unwrap();
    let f = file.to_str().unwrap();
    let out = run(&fx.env, &args(&["check", f, "--app", NOTES])).unwrap();
    assert!(out.starts_with("ok: 1 entries") && out.contains("matches the program"), "{out}");
    assert!(!out.contains("Some Odd Folder") && !out.contains(&notes.display_name), "no string of the file is printed: {out}");
    assert_eq!(run(&fx.env, &args(&["check", f, "--app", "HKCU64:Nope"])).unwrap_err(), "SHARED_NO_MATCH: program");
    assert!(run(&fx.env, &args(&["import", f])).is_err(), "--app is needed");
    let done = run(&fx.env, &args(&["import", f, "--app", NOTES])).unwrap();
    assert!(done.starts_with("imported sl-"), "{done}");
    assert!(run(&fx.env, &args(&["import", f, "--app", NOTES])).unwrap_err().starts_with("SHARED_EXISTS"), "a second import asks first");
    assert!(run(&fx.env, &args(&["import", f, "--app", NOTES, "--replace"])).unwrap().contains("replaced sl-"));
    let list = run(&fx.env, &args(&["list"])).unwrap();
    assert!(list.contains(&notes.display_name) && list.contains("1 entries"), "{list}");
    assert!(run(&fx.env, &args(&["list", "--json"])).unwrap().contains(NOTES));
    let id = list.split('\t').next().unwrap().to_string();
    assert!(run(&fx.env, &args(&["remove", "../x"])).is_err());
    assert_eq!(run(&fx.env, &args(&["remove", &id])).unwrap(), format!("removed {id}"));
    assert_eq!(run(&fx.env, &args(&["list"])).unwrap(), "");
    assert!(run(&fx.env, &args(&["check", r"\\.\pipe\x"])).unwrap_err().starts_with("SHARED_NOT_FILE"));
    assert!(run(&fx.env, &args(&["bogus"])).is_err());
}

/// A reviewed operation whose plan the token binds, with two rows blocked in the stored plan as a scan that saw those blocks would have made them: `config.ini`
/// (liftable) and `logs` (a non-canonical path, never lifted). Returns the operation, the token and the two row numbers.
fn blocked_plan(f: &Fx) -> (String, std::path::PathBuf, String, String) {
    assert_eq!(uninstalled(f, &[NOTES], |_| {}), 0);
    let op = f.only_op();
    let tok = f.tok("plan.json");
    assert_eq!(code(flow::review(&mut f.ctx(false, &[]), &Opts { out: Some(tok.clone()), ..opts(&[&op]) })), 0);
    let mut o = f.load(&op);
    let mut rows = vec![];
    for (name, code) in [("config.ini", BlockCode::OutsideAllowedZone), ("logs", BlockCode::NonCanonicalPath)] {
        let plan = o.plan.as_mut().unwrap();
        let i = plan.candidates.iter().position(|c| matches!(&c.target, Target::Path { path, .. } if path.file_name().is_some_and(|n| n == name))).unwrap();
        let c = &mut plan.candidates[i];
        c.blocks = vec![Block { code, detail: "shown".into(), path: None }];
        c.tier = Tier::Blocked;
        c.selected = false;
        rows.push((i + 1).to_string());
    }
    ops::save(&f.env, &o).unwrap();
    (op, tok, rows.remove(0), rows.remove(0))
}

fn file_of(f: &Fx, op: &str, row: &str) -> std::path::PathBuf {
    match &f.load(op).plan.unwrap().candidates[row.parse::<usize>().unwrap() - 1].target {
        Target::Path { path, .. } => path.clone(),
        t => panic!("{t:?}"),
    }
}

#[test]
fn a_blocked_row_is_removed_only_with_unblock_and_a_row_no_lift_passes_is_refused() {
    let f = Fx::new();
    let (op, tok, row, nc_row) = blocked_plan(&f);
    let (file, logs) = (file_of(&f, &op, &row), file_of(&f, &op, &nc_row));
    let at = |sel: &str, unblock: Option<&str>| code(flow::apply(&mut f.ctx(false, &[]), &Opts { seen: Some(tok.clone()), select: Some(sel.into()), unblock: unblock.map(Into::into), ..opts(&[&op]) }));
    assert_eq!(at(&row, None), REFUSED, "a blocked row without --unblock");
    assert_eq!(at(&nc_row, Some(&nc_row)), REFUSED, "a row no lift passes");
    assert_eq!(at(&row, Some("999")), REFUSED, "an --unblock row that does not exist");
    assert_eq!(at(&row, Some("x")), USAGE, "a bad --unblock list");
    assert!(f.load(&op).items.is_empty() && file.exists() && logs.exists(), "nothing was applied");
    assert_eq!(code(flow::apply(&mut f.ctx(false, &[]), &Opts { seen: Some(tok.clone()), retry: true, unblock: Some(row.clone()), ..opts(&[&op]) })), USAGE);
    // the lift: the row is removed and the record names the plan
    let r = at(&row, Some(&row));
    assert!(r == DONE || r == ATTENTION, "{r}");
    let done = f.load(&op);
    let it = done.items.iter().find(|i| i.target == Target::Path { path: file.clone(), kind: PathKind::File }).expect("the item");
    assert_eq!((it.status, it.unblocked_ms), (ItemStatus::Removed, Some(done.plan.as_ref().unwrap().created_ms)), "{it:?}");
    assert!(!file.exists() && logs.exists());
}

#[test]
fn a_stale_token_lifts_nothing() {
    let f = Fx::new();
    let (op, tok, row, _) = blocked_plan(&f);
    let file = file_of(&f, &op, &row);
    // a rescan makes the token stale (and the new plan has no blocks): the lift is refused whole
    assert_eq!(code(flow::review(&mut f.ctx(false, &[]), &opts(&[&op]))), 0);
    let r = code(flow::apply(&mut f.ctx(false, &[]), &Opts { seen: Some(tok), select: Some(row.clone()), unblock: Some(row), ..opts(&[&op]) }));
    assert_eq!(r, REFUSED);
    assert!(f.load(&op).items.is_empty() && file.exists());
}

#[test]
fn the_console_asks_before_a_lift() {
    let f = Fx::new();
    let (op, _, row, _) = blocked_plan(&f);
    let file = file_of(&f, &op, &row);
    let go = |answers: &[&str]| code(flow::apply(&mut f.ctx(true, answers), &Opts { select: Some(row.clone()), unblock: Some(row.clone()), ..opts(&[&op]) }));
    assert_eq!(go(&["y", "n"]), REFUSED, "a no at the blocked-rows question");
    assert_eq!(go(&["n"]), REFUSED, "a no at the first question");
    assert!(f.load(&op).items.is_empty() && file.exists(), "nothing was applied");
    let r = go(&["y", "y"]);
    assert!(r == DONE || r == ATTENTION, "{r}");
    assert!(!file.exists());
}

#[test]
fn the_default_skips_a_row_that_needs_its_flag_and_ends_with_3() {
    let f = Fx::new();
    assert_eq!(uninstalled(&f, &[NOTES], |_| {}), 0);
    let op = f.only_op();
    let tok = f.tok("plan.json");
    assert_eq!(code(flow::review(&mut f.ctx(false, &[]), &Opts { out: Some(tok.clone()), ..opts(&[&op]) })), 0);
    let mut o = f.load(&op);
    let c = o.plan.as_mut().unwrap().candidates.iter_mut().find(|c| matches!(&c.target, Target::Path { path, .. } if path.ends_with("config.ini"))).unwrap();
    c.no_copy = true;
    o.volume_policy = false; // Recreate a plan from before per-volume quarantine.
    let file = match &c.target {
        Target::Path { path, .. } => path.clone(),
        _ => unreachable!(),
    };
    ops::save(&f.env, &o).unwrap();
    assert_eq!(code(flow::apply(&mut f.ctx(false, &[]), &Opts { seen: Some(tok), confirm_system: true, confirm_reverts: true, ..opts(&[&op]) })), ATTENTION);
    assert!(file.exists(), "the no-copy row was left out of the default");
    assert!(f.load(&op).items.iter().any(|i| i.status == ItemStatus::Removed), "the rest was applied");
}

#[test]
fn an_operation_of_only_no_copy_items_offers_no_restore() {
    let f = Fx::new();
    assert_eq!(uninstalled(&f, &[NOTES], |_| {}), 0);
    let op = f.only_op();
    let tok = f.tok("plan.json");
    assert_eq!(code(flow::review(&mut f.ctx(false, &[]), &Opts { out: Some(tok.clone()), ..opts(&[&op]) })), 0);
    let r = code(flow::apply(&mut f.ctx(false, &[]), &Opts { seen: Some(tok), confirm_system: true, confirm_reverts: true, ..opts(&[&op]) }));
    assert!(r == DONE || r == ATTENTION, "{r}");
    // Every item is rewritten as a legacy D2 deletion: nothing is backed up.
    let mut o = f.load(&op);
    o.volume_policy = false;
    for i in &mut o.items {
        i.quarantine = None;
        i.reg_backup = None;
        i.no_copy = Some(NoCopy { id: FileId { volume: 1, index: 1 }, tomb: None });
        i.status = ItemStatus::Removed;
    }
    ops::save(&f.env, &o).unwrap();
    assert_eq!(code(flow::restore(&mut f.ctx(false, &[]), &Opts { seen: Some(f.tok("none.json")), ..opts(&[&op]) })), REFUSED);
}

#[test]
fn an_environment_edit_uses_the_plan_token_without_a_trace_revert_confirmation() {
    let f = Fx::new();
    let env = &f.env;
    let key = &env.orphans.env_vars[0];
    let own = uni_core::sandbox::notes_dir(env).join("bin").display().to_string();
    let original = format!(r"A;{own};B");
    let k = registry::create(key, KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "Path", &original, true).unwrap();
    let before = registry::read_value(key, "Path").unwrap();
    assert_eq!(uninstalled(&f, &[NOTES], |_| {}), DONE);
    let id = f.only_op();
    let mut ctx = f.ctx(false, &[]);
    let token = f.tok("review.json");
    assert_eq!(code(flow::review(&mut ctx, &Opts { out: Some(token.clone()), ..opts(&[&id]) })), DONE);
    let plan = f.load(&id).plan.unwrap();
    let (n, c) = plan.candidates.iter().enumerate().find(|(_, c)| matches!(&c.target, Target::RegRevert { key: k, name, .. } if k == key && name == "Path")).unwrap();
    assert_eq!(uni_core::mentions::list_entries(c), Some(vec![own]));
    let select = (n + 1).to_string();
    let options = Opts { seen: Some(token), select: Some(select), ..opts(&[&id]) };
    assert!(!options.confirm_reverts);
    assert_eq!(code(flow::apply(&mut ctx, &options)), DONE);
    assert_eq!(f.load(&id).items[0].status, ItemStatus::Reverted);
    assert_eq!(registry::read_string(&k, "Path", false).as_deref(), Some("A;B"));
    let history = f.tok("history.json");
    assert_eq!(code(flow::history(&mut ctx, &Opts { out: Some(history.clone()), ..opts(&[&id]) })), DONE);
    assert_eq!(code(flow::restore(&mut ctx, &Opts { seen: Some(history), ..opts(&[&id]) })), DONE);
    assert_eq!(registry::read_value(key, "Path").unwrap(), before);
}

#[test]
fn secondary_quarantine_is_bound_to_the_review_and_restore_tokens_without_a_d2_flag() {
    use uni_core::paths;
    let mut f = Fx::private_volume();
    let data = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    if paths::file_id(data.path()).unwrap().volume == paths::file_id(&f.dir).unwrap().volume {
        eprintln!("SKIPPED: two volumes required");
        return;
    }
    f.env.data_dir = paths::canonical(data.path()).unwrap();
    assert_eq!(uninstalled(&f, &[NOTES], |_| {}), DONE);
    let id = f.only_op();
    let mut ctx = f.ctx(false, &[]);
    let plan = f.tok("review.json");
    assert_eq!(code(flow::review(&mut ctx, &Opts { out: Some(plan.clone()), ..opts(&[&id]) })), DONE);
    let scanned = f.load(&id);
    let (index, row) = scanned.plan.as_ref().unwrap().candidates.iter().enumerate()
        .find(|(_, c)| matches!(&c.target, Target::Path { path, .. } if path.ends_with("config.ini"))).unwrap();
    assert!(row.volume.is_some() && !row.no_copy, "{:?}", row.blocks);
    let Target::Path { path, .. } = &row.target else { unreachable!() };
    let original = paths::file_id(path).unwrap();
    let apply = Opts { seen: Some(plan), select: Some((index + 1).to_string()), ..opts(&[&id]) };
    assert!(matches!(code(flow::apply(&mut ctx, &apply)), DONE | ATTENTION));
    let moved = f.load(&id);
    assert_eq!(moved.items.len(), 1);
    assert!(moved.items[0].volume_backup.is_some() && moved.items[0].no_copy.is_none() && paths::absent(path));
    let history = f.tok("history.json");
    assert_eq!(code(flow::history(&mut ctx, &Opts { out: Some(history.clone()), ..opts(&[&id]) })), DONE);
    let text = std::fs::read_to_string(&history).unwrap();
    assert!(!text.contains("slot") && !text.contains("volumeBackup"));
    let restore = Opts { seen: Some(history), ..opts(&[&id]) };
    assert_eq!(code(flow::restore(&mut ctx, &restore)), DONE);
    assert_eq!(paths::file_id(path).unwrap(), original);
    assert_eq!(code(flow::restore(&mut ctx, &restore)), REFUSED);
}
