//! Environment edits use sandbox stand-ins. No process or user environment variable is changed.
mod common;
use common::Fixture;
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::{ops, registry, sandbox};
use winreg::enums::KEY_ALL_ACCESS;

fn val(text: &str) -> RegVal {
    let mut data: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    data.extend([0, 0, 12, 0, 0, 0, 255]);
    RegVal { name: "Path".into(), kind: 2, data }
}

fn put(key: &RegPath, v: &RegVal) {
    registry::create(key, KEY_ALL_ACCESS).unwrap();
    registry::write_value(key, v).unwrap();
    assert_eq!(registry::read_value(key, &v.name).unwrap(), *v);
}

fn review(f: &Fixture) -> Operation {
    let op = ops::begin(&f.env, "HKCU64:SandboxNotes", false).unwrap();
    let opts = RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() };
    ops::run_native(&f.env, &op.id, &opts).unwrap();
    ops::scan_leftovers(&f.env, &op.id).unwrap()
}

fn row<'a>(op: &'a Operation, key: &RegPath, var: &str) -> &'a Candidate {
    let plan = op.plan.as_ref().unwrap();
    let c = plan.candidates.iter().find(|c| matches!(&c.target, Target::RegRevert { key: k, name, .. } if k == key && name == var))
        .unwrap_or_else(|| panic!("missing list edit for {var}: {:?}", plan.mention_ids));
    assert!(plan.mention_ids.as_ref().unwrap().contains(&c.id));
    assert!(c.selected && c.blocks.is_empty() && c.group == Group::Registry, "{c:?}");
    c
}

fn apply(f: &Fixture, op: &Operation, ids: &[String]) -> Operation {
    ops::apply_seen(&f.env, &op.id, op.plan.as_ref().unwrap().created_ms, ids).unwrap()
}

#[test]
fn edit_keeps_other_elements_type_and_tail_then_restores_exact_bytes() {
    let f = Fixture::new();
    let dir = sandbox::notes_dir(&f.env);
    let own = dir.join("bin").display().to_string();
    let user = &f.env.orphans.env_vars[0];
    let machine = &f.env.orphans.env_vars[1];
    let neighbour = format!(r"{} Extra\bin", dir.display());
    let original = val(&format!(r#"A;;"{own}";;C:\Different;{own};%MINE%\bin;{own} Extra;{neighbour};"#));
    let left = val(&format!(r"A;;;C:\Different;%MINE%\bin;{neighbour};"));
    put(user, &original);
    put(machine, &RegVal { name: "MINE".into(), ..val(&own) });
    let single = RegVal { kind: 1, ..val(&own) };
    put(machine, &single);
    let custom = RegVal { name: "SearchList".into(), ..val(&format!(r"X;{};Y", dir.join("other").display())) };
    put(machine, &custom);
    let broken = RegVal { name: "Malformed".into(), ..val(&format!("\"{own};Y")) };
    put(machine, &broken);
    let op = review(&f);
    let a = row(&op, user, "Path");
    let b = row(&op, machine, "Path");
    let c = row(&op, machine, "SearchList");
    assert_eq!(a.ident, Ident::Value { val: original.clone() });
    assert_eq!(uni_core::mentions::list_entries(a), Some(vec![format!("\"{own}\""), own.clone(), format!("{own} Extra")]));
    assert!(matches!(&a.target, Target::RegRevert { previous, .. } if *previous == left));
    assert!(!op.plan.as_ref().unwrap().candidates.iter().any(|c| matches!(&c.target,
        Target::RegValue { name, .. } if name == "Path" || name == "Malformed")
        || matches!(&c.target, Target::RegRevert { name, .. } if name == "Malformed")));
    let done = apply(&f, &op, &[a.id.clone(), b.id.clone(), c.id.clone()]);
    assert_eq!(done.items.len(), 3);
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Reverted && i.reg_backup.is_some()), "{:?}", done.items);
    assert!(done.verify.unwrap().reappeared.is_empty());
    assert_eq!(registry::read_value(user, "Path").unwrap(), left);
    assert_eq!(registry::read_value(machine, "Path").unwrap(), RegVal { kind: 1, ..val("") });
    assert_eq!(registry::read_value(machine, "SearchList").unwrap(), RegVal { name: "SearchList".into(), ..val("X;Y") });
    assert_eq!(registry::read_value(machine, "Malformed").unwrap(), broken);
    let after = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert!(!after.plan.unwrap().candidates.iter().any(|x| [a, b, c].iter().any(|r| r.id == x.id)));
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert!(restored.items.iter().all(|i| i.restore == Some(RestoreStatus::Restored)), "{:?}", restored.items);
    assert_eq!(registry::read_value(user, "Path").unwrap(), original);
    assert_eq!(registry::read_value(machine, "Path").unwrap(), single);
    assert_eq!(registry::read_value(machine, "SearchList").unwrap(), custom);
}

#[test]
fn a_forged_edit_may_not_drop_any_other_entry_even_with_the_original_live_identity() {
    let f = Fixture::new();
    let key = &f.env.orphans.env_vars[0];
    let original = val(&format!(r"A;{}\bin;B", sandbox::notes_dir(&f.env).display()));
    put(key, &original);
    let mut op = review(&f);
    let id = row(&op, key, "Path").id.clone();
    let c = op.plan.as_mut().unwrap().candidates.iter_mut().find(|c| c.id == id).unwrap();
    assert_eq!(c.ident, Ident::Value { val: original.clone() });
    let Target::RegRevert { previous, .. } = &mut c.target else { unreachable!() };
    assert_eq!(*previous, val("A;B"));
    *previous = val("A");
    ops::save(&f.env, &op).unwrap();
    let done = apply(&f, &op, &[id]);
    assert_eq!(done.items[0].status, ItemStatus::Blocked);
    assert!(done.items[0].reg_backup.is_none());
    assert_eq!(registry::read_value(key, "Path").unwrap(), original);
}

#[test]
fn restore_appends_only_missing_entries_preserves_user_bytes_and_is_idempotent() {
    let f = Fixture::new();
    let key = &f.env.orphans.env_vars[0];
    let bin = sandbox::notes_dir(&f.env).join("bin").display().to_string();
    let lib = sandbox::notes_dir(&f.env).join("lib").display().to_string();
    let original = val(&format!("A;{bin};{lib};{lib};B"));
    put(key, &original);
    let op = review(&f);
    let done = apply(&f, &op, std::slice::from_ref(&row(&op, key, "Path").id));
    assert_eq!(done.items[0].status, ItemStatus::Reverted);
    let user = format!(r"C:\New;;{};B;", bin.to_uppercase());
    let changed = |text: &str| {
        let mut v = val(text);
        *v.data.last_mut().unwrap() = 89;
        v
    };
    put(key, &changed(&user));
    let op = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(op.items[0].restore, Some(RestoreStatus::Restored));
    assert!(op.items[0].restore_detail.as_deref().is_some_and(|s| s.contains("end of the list")));
    let expected = changed(&format!("{user};{lib}"));
    assert_eq!(registry::read_value(key, "Path").unwrap(), expected);
    // A restore interrupted after the write may be retried.
    let mut interrupted = op.clone();
    interrupted.items[0].restore = None;
    ops::save(&f.env, &interrupted).unwrap();
    let again = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(again.items[0].restore, Some(RestoreStatus::Restored));
    assert_eq!(registry::read_value(key, "Path").unwrap(), expected);
}

#[test]
fn restore_reports_a_missing_variable_or_type_change_without_overwriting() {
    let f = Fixture::new();
    let user = &f.env.orphans.env_vars[0];
    let machine = &f.env.orphans.env_vars[1];
    let own = sandbox::notes_dir(&f.env).join("bin").display().to_string();
    let original = val(&format!("{own};B"));
    put(user, &original);
    put(machine, &original);
    let op = review(&f);
    let done = apply(&f, &op, &[row(&op, user, "Path").id.clone(), row(&op, machine, "Path").id.clone()]);
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Reverted));
    registry::delete_value(user, "Path").unwrap();
    let changed = RegVal { kind: 1, ..val("B") };
    put(machine, &changed);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    for i in &restored.items {
        assert_eq!(i.restore, Some(RestoreStatus::Conflict), "{i:?}");
        assert!(i.restore_detail.as_deref().unwrap().contains(&own));
    }
    assert!(registry::read_value(user, "Path").is_err());
    assert_eq!(registry::read_value(machine, "Path").unwrap(), changed);
}

#[test]
fn an_interruption_followed_by_a_user_edit_keeps_the_only_backup_on_retry() {
    let f = Fixture::new();
    let key = &f.env.orphans.env_vars[0];
    let own = sandbox::notes_dir(&f.env).join("bin").display().to_string();
    let original = val(&format!("A;{own};B"));
    put(key, &original);
    let op = review(&f);
    let ids = [row(&op, key, "Path").id.clone()];
    let mut op = apply(&f, &op, &ids);
    assert_eq!(registry::read_value(key, "Path").unwrap(), val("A;B"));
    op.items[0].status = ItemStatus::InProgress;
    ops::save(&f.env, &op).unwrap();
    put(key, &val("A;B;NEW"));
    for _ in 0..2 {
        let retry = apply(&f, &op, &ids);
        assert!(retry.items[0].reg_backup.is_some(), "the interrupted write lost its only backup");
        assert_eq!(retry.items[0].status, ItemStatus::Changed);
        assert_eq!(retry.items[0].reg_backup, Some(Ident::Value { val: original.clone() }));
        assert_eq!(registry::read_value(key, "Path").unwrap(), val("A;B;NEW"));
    }
    let restored = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(restored.items[0].restore, Some(RestoreStatus::Restored));
    assert_eq!(registry::read_value(key, "Path").unwrap(), val(&format!("A;B;NEW;{own}")));
}
