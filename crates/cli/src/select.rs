//! The numbered rows of a plan or an operation and what a command may choose from them (docs/cli.md). The table is built from the stored operation; a row
//! number means "the n-th row of the table this command prints", so a token file never decides what is acted on.
use crate::exit::{R, refused, usage};
use uni_core::model::*;

pub const DEFAULT: &str = "default";

pub fn is_system(t: &Target) -> bool {
    matches!(t, Target::Service { .. } | Target::Task { .. })
}

/// A folder named like the program (docs/lookalike-names.md): the name is evidence, not proof, so an explicit choice needs `--confirm-lookalike`.
pub fn is_lookalike(c: &Candidate) -> bool {
    c.group == Group::Lookalike
}

pub fn is_revert(t: &Target) -> bool {
    matches!(t, Target::RegRevert { .. })
}

/// Rows only a process with administrator rights can change: services, tasks, firewall rules and registry records under HKLM or `Software\Policies`.
// shortcut: mirrors `needsRights` in ui/app.js (files under Program Files and other admin-only folders are not marked, nothing knows a path's ACL); move
// both into the core with roadmap 2 (interface overhaul).
pub fn needs_rights(t: &Target) -> bool {
    let key = |k: &RegPath| k.hive == Hive::Hklm || k.path.to_ascii_lowercase().starts_with(r"software\policies\");
    match t {
        Target::Service { .. } | Target::Task { .. } | Target::FirewallRule { .. } => true,
        Target::RegKey { key: k } | Target::RegValue { key: k, .. } | Target::RegRevert { key: k, .. } => key(k),
        Target::Path { .. } => false,
    }
}

/// This process cannot change an operation of the store it lives in: no administrator rights and not the protected store (the window's `rightsMissing`).
pub fn rights_missing(sandbox: bool, elevated: bool, op_protected: bool) -> bool {
    !sandbox && !elevated && !op_protected
}

pub fn target_text(t: &Target) -> String {
    match t {
        Target::Path { path, .. } => path.display().to_string(),
        Target::RegKey { key } => key.display(),
        Target::RegValue { key, name } | Target::RegRevert { key, name, .. } => format!("{} -> {}", key.display(), if name.is_empty() { "(default)" } else { name }),
        Target::Service { name } => format!("service {name}"),
        Target::Task { path } => format!("task {path}"),
        Target::FirewallRule { id } => format!("firewall rule {id}"),
    }
}

/// `default`, or a comma list of 1-based rows. Rows come back as indexes, sorted, without repeats. A bad list is a usage error; a row that does not exist is
/// a refusal.
pub fn parse_rows(spec: &str, rows: usize) -> R<Vec<usize>> {
    let mut out = Vec::new();
    for part in spec.split(',') {
        let n: usize = part.trim().parse().map_err(|_| usage(format!("--select takes `{DEFAULT}` or row numbers like 1,4,9, not `{spec}`")))?;
        if n == 0 || n > rows {
            return Err(refused(format!("row {n} does not exist: the table has {rows} rows")));
        }
        out.push(n - 1);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// The rows of `apply` that nobody has to choose: preselected, no block, and a process that may change them (the window's `initialSelection`).
pub fn default_rows(plan: &Plan, rights_missing: bool) -> Vec<usize> {
    plan.candidates.iter().enumerate().filter(|(_, c)| c.selected && c.blocks.is_empty() && c.tier != Tier::Blocked && !(rights_missing && needs_rights(&c.target))).map(|(i, _)| i).collect()
}

pub struct Confirms {
    pub system: bool,
    pub reverts: bool,
    pub lookalike: bool,
}

/// The candidate ids `apply` acts on. The Chocolatey record of a package is one choice: a chosen part brings the others. Refused whole, nothing applied, when
/// a chosen row has a block, is a rights row this process cannot change, is a service or task without `--confirm-system`, a revert without `--confirm-reverts`, or a
/// look-alike folder without `--confirm-lookalike` (such a row is never in the default).
pub fn apply_ids(plan: &Plan, select: Option<&str>, rights_missing: bool, ok: &Confirms) -> R<Vec<String>> {
    let rows = match select {
        None | Some(DEFAULT) => default_rows(plan, rights_missing),
        Some(spec) => parse_rows(spec, plan.candidates.len())?,
    };
    let mut chosen: Vec<usize> = Vec::new();
    for i in rows {
        let c = &plan.candidates[i];
        let group: Vec<usize> = match &c.together {
            Some(t) => plan.candidates.iter().enumerate().filter(|(_, x)| x.together.as_ref() == Some(t)).map(|(j, _)| j).collect(),
            None => vec![i],
        };
        chosen.extend(group);
    }
    chosen.sort_unstable();
    chosen.dedup();
    for &i in &chosen {
        let c = &plan.candidates[i];
        let row = i + 1;
        if !c.blocks.is_empty() || c.tier == Tier::Blocked {
            return Err(refused(format!("row {row} is blocked: {}", c.blocks.first().map(|b| b.detail.as_str()).unwrap_or("not allowed"))));
        }
        if rights_missing && needs_rights(&c.target) {
            return Err(refused(format!("row {row} needs administrator rights: add --elevate")));
        }
        if is_system(&c.target) && !ok.system {
            return Err(refused(format!("row {row} is a service or a task: add --confirm-system to remove it")));
        }
        if is_revert(&c.target) && !ok.reverts {
            return Err(refused(format!("row {row} puts back an old registry value: add --confirm-reverts to do it")));
        }
        if is_lookalike(c) && !ok.lookalike {
            return Err(refused(format!("row {row} is a folder only named like the program, not proven to be its own: look at it, then add --confirm-lookalike to remove it")));
        }
    }
    if chosen.is_empty() {
        return Err(refused("nothing is chosen to remove"));
    }
    Ok(chosen.into_iter().map(|i| plan.candidates[i].id.clone()).collect())
}

/// The items `--retry` tries again, from the stored operation: those that failed for a reason a second try can fix, minus rows this process cannot change.
pub fn retry_ids(op: &Operation, rights_missing: bool) -> Vec<String> {
    if op.backup_deleted.is_some() {
        return vec![];
    }
    let again = |s: ItemStatus| matches!(s, ItemStatus::AccessDenied | ItemStatus::Locked | ItemStatus::Failed | ItemStatus::Changed);
    op.items.iter().filter(|i| again(i.status) && !(rights_missing && needs_rights(&i.target))).map(|i| i.candidate_id.clone()).collect()
}

/// The items of an operation that a restore can bring back, in the stored order: the rows of the restore table.
pub fn restorable(op: &Operation) -> Vec<&ItemRecord> {
    if op.backup_deleted.is_some() {
        return vec![];
    }
    op.items.iter().filter(|i| (i.quarantine.is_some() || i.reg_backup.is_some()) && i.restore != Some(RestoreStatus::Restored)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn cand(id: &str, target: Target, selected: bool, blocked: bool) -> Candidate {
        Candidate {
            id: id.into(),
            group: Group::Data,
            target,
            size: 0,
            evidence: vec![],
            blocks: if blocked { vec![Block { code: BlockCode::ProtectedPath, detail: "protected".into(), path: None }] } else { vec![] },
            score: 0,
            tier: if blocked { Tier::Blocked } else { Tier::Safe },
            selected,
            ident: Ident::None {},
            together: None,
        }
    }

    fn path(p: &str) -> Target {
        Target::Path { path: PathBuf::from(p), kind: PathKind::File }
    }

    fn plan(c: Vec<Candidate>) -> Plan {
        Plan {
            schema: 1, created_ms: 1, app_id: "x".into(), dry_run: false, install_dir: None, install_dir_status: DirStatus::NotSet {}, corroborated: false, still_running: vec![],
            candidates: c, trace: None, other_users: vec![], references: None, packages_unread: None, saves: vec![], managers_unread: None, lookalikes: vec![],
        }
    }

    #[test]
    fn rows_and_rules() {
        let hklm = Target::RegKey { key: RegPath::new(Hive::Hklm, View::V64, r"SOFTWARE\X") };
        let svc = Target::Service { name: "svc".into() };
        let rev = Target::RegRevert { key: RegPath::new(Hive::Hkcu, View::V64, "Software\\Y"), name: "v".into(), previous: RegVal { name: "v".into(), kind: 1, data: vec![] } };
        let p = plan(vec![cand("a", path(r"C:\a"), true, false), cand("b", path(r"C:\b"), true, true), cand("c", hklm.clone(), true, false), cand("d", svc, false, false), cand("e", rev, false, false), cand("f", path(r"C:\f"), false, false)]);
        let none = Confirms { system: false, reverts: false, lookalike: false };
        let all = Confirms { system: true, reverts: true, lookalike: true };
        assert_eq!(apply_ids(&p, None, false, &none).unwrap(), ["a", "c"], "the default: preselected, no block");
        assert_eq!(apply_ids(&p, Some("default"), true, &none).unwrap(), ["a"], "a rights row is not in the default without rights");
        assert_eq!(apply_ids(&p, Some("6,1"), true, &none).unwrap(), ["a", "f"], "rows sorted, 1-based");
        assert!(apply_ids(&p, Some("2"), false, &all).unwrap_err().msg.contains("blocked"), "a blocked row");
        assert!(apply_ids(&p, Some("3"), true, &all).unwrap_err().msg.contains("--elevate"), "a rights row without rights");
        assert!(apply_ids(&p, Some("4"), false, &none).unwrap_err().msg.contains("--confirm-system"));
        assert_eq!(apply_ids(&p, Some("4"), false, &all).unwrap(), ["d"]);
        assert!(apply_ids(&p, Some("5"), false, &Confirms { system: true, reverts: false, lookalike: false }).unwrap_err().msg.contains("--confirm-reverts"));
        assert_eq!(apply_ids(&p, Some("7"), false, &all).unwrap_err().code, 2, "a row that does not exist");
        assert_eq!(apply_ids(&p, Some("x"), false, &all).unwrap_err().code, 64, "a bad list");
        assert_eq!(apply_ids(&p, Some("0"), false, &all).unwrap_err().code, 2);
        assert!(needs_rights(&Target::RegValue { key: RegPath::new(Hive::Hkcu, View::V64, r"Software\Policies\Google\Chrome"), name: "x".into() }));
        assert!(!needs_rights(&path(r"C:\Program Files\X")));
        assert!(rights_missing(false, false, false) && !rights_missing(true, false, false) && !rights_missing(false, true, false) && !rights_missing(false, false, true));
    }

    #[test]
    fn a_chocolatey_record_is_one_choice() {
        let mut a = cand("a", path(r"C:\a"), false, false);
        let mut b = cand("b", path(r"C:\b"), false, false);
        a.together = Some("choco:x".into());
        b.together = Some("choco:x".into());
        let p = plan(vec![a, cand("c", path(r"C:\c"), false, false), b]);
        let none = Confirms { system: false, reverts: false, lookalike: false };
        assert_eq!(apply_ids(&p, Some("1"), false, &none).unwrap(), ["a", "b"]);
    }

    #[test]
    fn a_lookalike_folder_needs_its_own_confirmation_and_is_never_default() {
        let mut l = cand("l", path(r"C:\l"), true, false);
        l.group = Group::Lookalike;
        // even a forged "selected" look-alike row is not the default's business here: the core never sets it, and an explicit choice is confirmed
        let p = plan(vec![cand("a", path(r"C:"), true, false), l, cand("z", path(r"C:\z"), false, false)]);
        let none = Confirms { system: true, reverts: true, lookalike: false };
        let yes = Confirms { lookalike: true, ..none };
        assert!(apply_ids(&p, Some("2"), false, &none).unwrap_err().msg.contains("--confirm-lookalike"));
        assert_eq!(apply_ids(&p, Some("2"), false, &yes).unwrap(), ["l"]);
        assert!(apply_ids(&p, Some("1,2"), false, &none).is_err(), "refused whole");
        assert!(is_lookalike(&p.candidates[1]) && !is_lookalike(&p.candidates[0]));
    }
}
