#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Firewall rules as leftovers (docs/firewall.md), on the sandbox store `env.firewall_rules`: the real firewall is never touched. The seed holds
//! `{SANDBOX-NOTES-IN}` (Sandbox Notes.exe, gone after the uninstall) and `{SANDBOX-NOTES-OLD}` (old\notes.exe, never there).
mod common;
use common::Fixture;
use std::fs;
use std::path::Path;
use std::time::Duration;
use uni_core::firewall::{self, FW_EXISTS};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::*;
use uni_core::{ops, registry};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";
const IN: &str = "firewall:{sandbox-notes-in}";
const OLD: &str = "firewall:{sandbox-notes-old}";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn flow(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts()).unwrap();
    ops::scan_leftovers(&f.env, &op.id).unwrap()
}

fn rule(app: &Path, name: &str) -> String {
    format!("v2.31|Action=Allow|Active=TRUE|Dir=In|Protocol=6|App={}|Name={name}|", app.display())
}

fn put(f: &Fixture, id: &str, text: &str) {
    registry::set_string(&registry::create(&f.env.firewall_rules, KEY_ALL_ACCESS).unwrap(), id, text, false).unwrap();
}

fn stored(f: &Fixture) -> RegNode {
    registry::capture(&f.env.firewall_rules).unwrap()
}

fn rules(op: &Operation) -> Vec<&Candidate> {
    op.plan.as_ref().unwrap().candidates.iter().filter(|c| c.group == Group::Firewall).collect()
}

fn item<'a>(op: &'a Operation, id: &str) -> &'a ItemRecord {
    op.items.iter().find(|i| i.candidate_id == id).unwrap_or_else(|| panic!("no item {id}: {:?}", op.items))
}

fn edit_backup(f: &Fixture, op: &Operation, edit: impl FnOnce(&mut Vec<ItemRecord>)) {
    let mut o = ops::load(&f.env, &op.id).unwrap();
    edit(&mut o.items);
    ops::save(&f.env, &o).unwrap();
}

#[test]
fn dangling_rules_are_offered_one_by_one() {
    let f = Fixture::new();
    let op = flow(&f);
    let c = rules(&op);
    assert_eq!(c.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), [IN, OLD]);
    for c in c {
        assert!(c.selected && c.blocks.is_empty(), "D1: ticked; the apply still asks the window's confirmation for firewall rules: {c:?}");
        assert!(matches!(&c.target, Target::FirewallRule { .. }) && matches!(&c.ident, Ident::Rule { .. }), "{c:?}");
    }
}

#[test]
fn same_name_rule_of_another_folder_stays() {
    let f = Fixture::new();
    put(&f, "{OTHER-FOLDER}", &rule(&outside_dir(&f.env).join("notes.exe"), "Sandbox Notes"));
    let op = flow(&f);
    assert!(rules(&op).iter().all(|c| c.id != "firewall:{other-folder}"));
    let ids: Vec<String> = rules(&op).iter().map(|c| c.id.clone()).collect();
    ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(registry::read_value(&f.env.firewall_rules, "{OTHER-FOLDER}").is_ok());
    assert!(registry::read_value(&f.env.firewall_rules, "{SANDBOX-SUITE}").is_ok());
}

#[test]
fn windows_group_blocks() {
    let f = Fixture::new();
    put(&f, "{WIN-RULE}", &format!("v2.31|Action=Allow|Active=TRUE|Dir=In|App={}|Name=@{{x.dll,-1}}|", notes_dir(&f.env).join("Sandbox Notes.exe").display()));
    let op = flow(&f);
    let c = rules(&op).into_iter().find(|c| c.id == "firewall:{win-rule}").expect("listed, blocked");
    assert_eq!(c.blocks.iter().map(|b| b.code).collect::<Vec<_>>(), [BlockCode::ProtectedRegistry], "{:?}", c.blocks);
}

#[test]
fn live_exe_blocks() {
    let f = Fixture::new();
    let op = flow(&f);
    fs::write(notes_dir(&f.env).join("Sandbox Notes.exe"), b"MZ back").unwrap();
    let applied = ops::apply(&f.env, &op.id, &[IN.to_string()]).unwrap();
    let i = item(&applied, IN);
    assert_eq!(i.status, ItemStatus::Blocked, "{i:?}");
    assert!(i.detail.as_deref().unwrap().starts_with("AppStillInstalled"), "{i:?}");
    assert!(registry::read_value(&f.env.firewall_rules, "{SANDBOX-NOTES-IN}").is_ok());
}

#[test]
fn firewall_apply_and_restore_roundtrip() {
    let f = Fixture::new();
    let before = stored(&f);
    let op = flow(&f);
    let applied = ops::apply(&f.env, &op.id, &[IN.to_string(), OLD.to_string()]).unwrap();
    assert!(applied.items.iter().all(|i| i.status == ItemStatus::Removed), "{:?}", applied.items);
    let now = stored(&f);
    assert_eq!(now.values.len(), before.values.len() - 2);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert!(restored.items.iter().all(|i| i.restore == Some(RestoreStatus::Restored)), "{:?}", restored.items);
    assert_eq!(stored(&f), before, "the same ids, the same texts");
}

#[test]
fn apply_revalidates() {
    let f = Fixture::new();
    let op = flow(&f);
    put(&f, "{SANDBOX-NOTES-IN}", &rule(&notes_dir(&f.env).join("Sandbox Notes.exe"), "Sandbox Notes edited"));
    let applied = ops::apply(&f.env, &op.id, &[IN.to_string()]).unwrap();
    assert_eq!(item(&applied, IN).status, ItemStatus::Changed, "{:?}", applied.items);
    assert!(registry::read_value(&f.env.firewall_rules, "{SANDBOX-NOTES-IN}").is_ok());
}

#[test]
fn apply_fails_when_another_rule_changes() {
    let f = Fixture::new();
    let op = flow(&f);
    firewall::BETWEEN.with(|h| *h.borrow_mut() = Some(Box::new(|env| registry::set_string(&registry::create(&env.firewall_rules, KEY_ALL_ACCESS).unwrap(), "{SOMEONE-ELSE}", "v2.31|Action=Allow|", false).unwrap())));
    let applied = ops::apply(&f.env, &op.id, &[IN.to_string()]).unwrap();
    firewall::BETWEEN.with(|h| *h.borrow_mut() = None);
    let i = item(&applied, IN);
    assert_eq!(i.status, ItemStatus::Failed, "{i:?}");
    assert!(i.detail.as_deref().unwrap().contains("beyond this rule"), "{i:?}");
}

#[test]
fn restore_after_a_partial_firewall_remove() {
    let f = Fixture::new();
    let before = stored(&f);
    let op = flow(&f);
    // the first rule goes cleanly; the second is deleted too, but another value changes meanwhile, so it is recorded Failed
    let first = ops::apply(&f.env, &op.id, &[IN.to_string()]).unwrap();
    assert_eq!(item(&first, IN).status, ItemStatus::Removed);
    firewall::BETWEEN.with(|h| *h.borrow_mut() = Some(Box::new(|env| registry::set_string(&registry::create(&env.firewall_rules, KEY_ALL_ACCESS).unwrap(), "{SOMEONE-ELSE}", "v2.31|Action=Allow|", false).unwrap())));
    let second = ops::apply(&f.env, &op.id, &[OLD.to_string()]).unwrap();
    firewall::BETWEEN.with(|h| *h.borrow_mut() = None);
    assert_eq!(item(&second, OLD).status, ItemStatus::Failed, "{:?}", second.items);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    for id in [IN, OLD] {
        assert_eq!(item(&restored, id).restore, Some(RestoreStatus::Restored), "{id}: {:?}", item(&restored, id));
    }
    let mut want = before;
    want.values.push(registry::capture(&f.env.firewall_rules).unwrap().values.into_iter().find(|v| v.name == "{SOMEONE-ELSE}").unwrap());
    let mut now = stored(&f);
    now.values.sort_by(|a, b| a.name.cmp(&b.name));
    want.values.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(now, want, "only the rules this operation removed came back; the other value stays");
}

#[test]
fn restore_refuses_a_tampered_backup() {
    let nd = |f: &Fixture| notes_dir(&f.env);
    for case in ["windows name", "windows folder", "outside folder"] {
        let f = Fixture::new();
        let op = flow(&f);
        ops::apply(&f.env, &op.id, &[IN.to_string()]).unwrap();
        let app = match case {
            "windows folder" => f.env.folders.windows_dir.join("notes.exe"),
            "outside folder" => outside_dir(&f.env).join("notes.exe"),
            _ => nd(&f).join("Sandbox Notes.exe"),
        };
        let name = if case == "windows name" { "@{x.dll,-1}" } else { "Sandbox Notes" };
        edit_backup(&f, &op, |items| {
            items.iter_mut().find(|i| i.candidate_id == IN).unwrap().reg_backup = Some(Ident::Rule { text: rule(&app, name) });
        });
        let r = ops::restore(&f.env, &op.id).unwrap();
        let i = item(&r, IN);
        assert_eq!(i.restore, Some(RestoreStatus::Failed), "{case}: {i:?}");
        assert!(i.restore_detail.as_deref().unwrap().starts_with("blocked:"), "{case}: {i:?}");
        assert!(registry::read_value(&f.env.firewall_rules, "{SANDBOX-NOTES-IN}").is_err(), "{case}: nothing was created");
    }
}

#[test]
fn restore_into_a_taken_id_is_a_conflict() {
    let f = Fixture::new();
    let op = flow(&f);
    ops::apply(&f.env, &op.id, &[IN.to_string()]).unwrap();
    let other = rule(&outside_dir(&f.env).join("else.exe"), "Someone else");
    put(&f, "{SANDBOX-NOTES-IN}", &other);
    let r = ops::restore(&f.env, &op.id).unwrap();
    let i = item(&r, IN);
    assert_eq!(i.restore, Some(RestoreStatus::Conflict), "{i:?}");
    assert_eq!(i.restore_detail.as_deref(), Some(FW_EXISTS));
    assert_eq!(registry::read_value(&f.env.firewall_rules, "{SANDBOX-NOTES-IN}").unwrap().data, other.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
}

#[test]
fn made_up_firewall_id_is_ignored() {
    let f = Fixture::new();
    let op = flow(&f);
    let applied = ops::apply(&f.env, &op.id, &["firewall:{sandbox-suite}".to_string(), "firewall:{nothing}".to_string()]).unwrap();
    assert!(applied.items.is_empty() || applied.items.iter().all(|i| i.status == ItemStatus::Blocked), "{:?}", applied.items);
    assert!(registry::read_value(&f.env.firewall_rules, "{SANDBOX-SUITE}").is_ok());
}

const ZOOM: &str = "firewall:{sandbox-zoom}";

fn zoom_rule(f: &Fixture) -> String {
    format!("v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=17|Profile=Public|LPort=5353|LPort=7000|LPort2_10=7200-17210|App={}|Name=airhost.exe|Defer=User|", notes_dir(&f.env).join("airhost.exe").display())
}

/// Parse, judgement and backup of a rule with several local ports and a range. The sandbox writes the raw text back and never runs the create:
/// the lab (`nsis-machine-svc`) is the only proof of the create (docs/firewall.md).
#[test]
fn a_rule_with_several_ports_and_a_range_is_removed_and_restored() {
    let f = Fixture::new();
    put(&f, "{SANDBOX-ZOOM}", &zoom_rule(&f));
    let before = stored(&f);
    let op = flow(&f);
    let c = rules(&op).into_iter().find(|c| c.id == ZOOM).expect("offered");
    assert!(c.blocks.is_empty() && c.selected, "{c:?}");
    let applied = ops::apply(&f.env, &op.id, &[ZOOM.to_string()]).unwrap();
    assert_eq!(item(&applied, ZOOM).status, ItemStatus::Removed, "{:?}", applied.items);
    assert!(registry::read_value(&f.env.firewall_rules, "{SANDBOX-ZOOM}").is_err());
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(item(&restored, ZOOM).restore, Some(RestoreStatus::Restored), "{:?}", item(&restored, ZOOM));
    assert_eq!(stored(&f), before, "the same id, the same text");
}

#[test]
fn an_invalid_port_list_stays_report_only() {
    let f = Fixture::new();
    put(&f, "{SANDBOX-ZOOM}", &zoom_rule(&f).replace("LPort=7000", "LPort=7000|LPort=7000"));
    let op = flow(&f);
    let c = rules(&op).into_iter().find(|c| c.id == ZOOM).expect("listed, blocked");
    assert_eq!(c.blocks.iter().map(|b| b.code).collect::<Vec<_>>(), [BlockCode::Unsupported], "{:?}", c.blocks);
}

#[test]
fn restore_deletes_a_rule_that_reads_back_differently() {
    let f = Fixture::new();
    let op = flow(&f);
    ops::apply(&f.env, &op.id, &[IN.to_string()]).unwrap();
    let removed = stored(&f);
    // the firewall "stores" a broader rule than the one backed up: no program any more
    firewall::AFTER_CREATE.with(|h| *h.borrow_mut() = Some(Box::new(|env| registry::set_string(&registry::create(&env.firewall_rules, KEY_ALL_ACCESS).unwrap(), "{SANDBOX-NOTES-IN}", "v2.31|Action=Allow|Active=TRUE|Dir=In|Name=Sandbox Notes|", false).unwrap())));
    let r = ops::restore(&f.env, &op.id).unwrap();
    firewall::AFTER_CREATE.with(|h| *h.borrow_mut() = None);
    let i = item(&r, IN);
    assert_eq!(i.restore, Some(RestoreStatus::Failed), "{i:?}");
    assert_eq!(i.restore_detail.as_deref(), Some(firewall::FW_DIFFERS));
    assert_eq!(stored(&f), removed, "the mismatched rule was deleted again; the rest of the store is unchanged");
}

#[test]
fn restore_fails_when_the_created_rule_vanishes() {
    let f = Fixture::new();
    let op = flow(&f);
    ops::apply(&f.env, &op.id, &[IN.to_string()]).unwrap();
    // the rule vanishes between the create and the read back: nothing to delete, still a Failed item
    firewall::AFTER_CREATE.with(|h| *h.borrow_mut() = Some(Box::new(|env| registry::delete_value(&env.firewall_rules, "{SANDBOX-NOTES-IN}").unwrap())));
    let r = ops::restore(&f.env, &op.id).unwrap();
    firewall::AFTER_CREATE.with(|h| *h.borrow_mut() = None);
    assert_eq!(item(&r, IN).restore, Some(RestoreStatus::Failed), "{:?}", item(&r, IN));
    assert_eq!(item(&r, IN).restore_detail.as_deref(), Some(firewall::FW_DIFFERS));
}

#[test]
fn group_policy_rules_are_reported_never_offered() {
    let f = Fixture::new();
    let text = rule(&notes_dir(&f.env).join("Sandbox Notes.exe"), "Policy rule");
    for (n, root) in f.env.firewall_policy.iter().enumerate() {
        registry::set_string(&registry::create(root, KEY_ALL_ACCESS).unwrap(), &format!("{{POLICY-{n}}}"), &text, false).unwrap();
    }
    let before: Vec<RegNode> = f.env.firewall_policy.iter().map(|r| registry::capture(r).unwrap()).collect();
    let op = flow(&f);
    let refs = op.plan.as_ref().unwrap().references.as_ref().expect("references");
    for root in &f.env.firewall_policy {
        assert!(refs.found.iter().any(|x| x.kind == RefKind::Firewall && &x.key == root), "{root:?} is reported: {:?}", refs.found);
    }
    assert!(rules(&op).iter().all(|c| !c.id.contains("policy")), "never a candidate");
    let ids: Vec<String> = rules(&op).iter().map(|c| c.id.clone()).collect();
    ops::apply(&f.env, &op.id, &ids).unwrap();
    ops::restore(&f.env, &op.id).unwrap();
    let after: Vec<RegNode> = f.env.firewall_policy.iter().map(|r| registry::capture(r).unwrap()).collect();
    assert_eq!(before, after, "the policy stores are untouched");
}
