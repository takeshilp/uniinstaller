//! The numbered rows of a plan or an operation and what a command may choose from them (docs/cli.md). The table is built from the stored operation; a row
//! number means "the n-th row of the table this command prints", so a token file never decides what is acted on.
use crate::exit::{R, refused, usage};
use uni_core::model::*;

pub const DEFAULT: &str = "default";

pub fn is_system(t: &Target) -> bool {
    matches!(t, Target::Service { .. } | Target::Task { .. })
}

pub fn is_revert(c: &Candidate) -> bool {
    matches!(c.target, Target::RegRevert { .. }) && uni_core::mentions::list_entries(c).is_none()
}

/// Rows only a process with administrator rights can change: services, tasks, firewall rules and registry records under HKLM or `Software\Policies`.
// shortcut: mirrors `needsRights` in ui/app.js (a path row is marked by the scan's own probe, `Candidate.needs_rights`, see `needs_rights_row`); move
// both into the core with roadmap 2 (interface overhaul).
pub fn needs_rights(t: &Target) -> bool {
    let key = |k: &RegPath| k.hive == Hive::Hklm || k.path.to_ascii_lowercase().starts_with(r"software\policies\");
    match t {
        Target::Service { .. } | Target::Task { .. } | Target::FirewallRule { .. } => true,
        Target::RegKey { key: k } | Target::RegValue { key: k, .. } | Target::RegRevert { key: k, .. } => key(k),
        Target::Path { .. } => false,
    }
}

/// A row of a plan that needs the store's rights: by its target, or because the scan found that this process cannot delete the path (docs/cli.md).
pub fn needs_rights_row(c: &Candidate) -> bool {
    needs_rights(&c.target) || c.needs_rights
}

/// What to do about a row that needs rights. `--elevate` helps a protected operation only: a user-store operation is changed by this process whatever
/// the flag says, so its row is removed by path in the window, with rights. `None`: no operation yet.
pub fn rights_advice(op_protected: Option<bool>) -> &'static str {
    match op_protected {
        Some(false) => "this operation was started without administrator rights and cannot change this row; remove the rest by path with rights in the window (\"Удалить по пути\")",
        _ => "add --elevate",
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

/// The row needs a confirmation flag the command does not carry, and says which one (the window asks for the same things in dialogs).
fn guard(c: &Candidate, ok: &Confirms) -> Option<&'static str> {
    if is_system(&c.target) && !ok.system {
        Some("it is a service or a task; add --confirm-system")
    } else if is_revert(c) && !ok.reverts {
        Some("it puts back an old registry value; add --confirm-reverts")
    } else if c.no_copy && !ok.no_copy {
        Some("it is deleted without a copy and cannot be restored; add --confirm-no-copy")
    } else {
        None
    }
}

/// The rows of `apply` that nobody has to choose: preselected, no block, a process that may change them (the window's `initialSelection`), and no
/// confirmation missing for them.
pub fn default_rows(plan: &Plan, rights_missing: bool, ok: &Confirms) -> Vec<usize> {
    let unblocked = |c: &Candidate| c.selected && c.blocks.is_empty() && c.tier != Tier::Blocked;
    plan.candidates.iter().enumerate().filter(|(_, c)| unblocked(c) && !(rights_missing && needs_rights_row(c)) && guard(c, ok).is_none()).map(|(i, _)| i).collect()
}

/// The preselected, unblocked rows the default choice leaves out, each with the reason: this process lacks the rights, or a confirmation flag is missing.
/// The command says so, one line each, and ends with `ATTENTION` (docs/cli.md).
pub fn skipped(plan: &Plan, rights_missing: bool, ok: &Confirms) -> Vec<(usize, String)> {
    let unblocked = |c: &Candidate| c.selected && c.blocks.is_empty() && c.tier != Tier::Blocked;
    plan.candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| unblocked(c))
        .filter_map(|(i, c)| if rights_missing && needs_rights_row(c) { Some((i, "needs administrator rights".to_string())) } else { guard(c, ok).map(|g| (i, g.to_string())) })
        .collect()
}

/// A row the scan blocked (any block, or tier `Blocked`): removed only when lifted by hand (`--unblock`, docs/safety.md "Lifting a block by hand").
pub fn plan_blocked(c: &Candidate) -> bool {
    !c.blocks.is_empty() || c.tier == Tier::Blocked
}

/// The block codes of a row, each once, in the order they appear.
pub fn block_codes(c: &Candidate) -> String {
    let mut codes: Vec<String> = Vec::new();
    for b in &c.blocks {
        let t = format!("{:?}", b.code);
        if !codes.contains(&t) {
            codes.push(t);
        }
    }
    if codes.is_empty() { "blocked".into() } else { codes.join(", ") }
}

/// Why no `--unblock` can lift this row (`safety::can_lift`); `None` when it may be tried. The core judges it again at apply.
pub fn lift_refusal(c: &Candidate) -> Option<&'static str> {
    if uni_core::safety::can_lift(c) {
        return None;
    }
    Some(if c.blocks.iter().any(|b| b.code == BlockCode::NonCanonicalPath) {
        "its path does not name the object it seems to"
    } else if c.blocks.iter().any(|b| b.detail.starts_with("VOLUME_")) {
        "safe quarantine is unavailable on this drive. Check the original fixed NTFS volume and its permissions"
    } else {
        "it is on a drive that is not a local NTFS volume"
    })
}

pub struct Confirms {
    pub system: bool,
    pub reverts: bool,
    pub no_copy: bool,
}

/// The candidate ids `apply` acts on, and the ids among them to lift (`unblock`, from `--unblock N,M`: those rows are added, records expanded). The Chocolatey
/// record of a package is one choice: a chosen part brings the others. Refused whole, nothing applied, when
/// a chosen row has a block and is not in `--unblock`, has a block no lift passes (`lift_refusal`), is a rights row this process cannot change, is a service or task without `--confirm-system`, a revert without `--confirm-reverts`, or a
/// row deleted without a copy without `--confirm-no-copy`. The default choice leaves such rows out instead (`skipped`).
pub fn apply_ids(plan: &Plan, select: Option<&str>, unblock: Option<&str>, rights_missing: bool, advice: &str, ok: &Confirms) -> R<(Vec<String>, Vec<String>)> {
    let rows = match select {
        None | Some(DEFAULT) => default_rows(plan, rights_missing, ok),
        Some(spec) => parse_rows(spec, plan.candidates.len())?,
    };
    let lifted = match unblock {
        Some(spec) => parse_rows(spec, plan.candidates.len())?,
        None => vec![],
    };
    let expand = |i: usize| -> Vec<usize> {
        match &plan.candidates[i].together {
            Some(t) => plan.candidates.iter().enumerate().filter(|(_, x)| x.together.as_ref() == Some(t)).map(|(j, _)| j).collect(),
            None => vec![i],
        }
    };
    let lift: Vec<usize> = lifted.iter().flat_map(|&i| expand(i)).collect();
    let mut chosen: Vec<usize> = rows.into_iter().chain(lifted).flat_map(expand).collect();
    chosen.sort_unstable();
    chosen.dedup();
    for &i in &chosen {
        let c = &plan.candidates[i];
        let row = i + 1;
        if plan_blocked(c) {
            if !lift.contains(&i) {
                return Err(refused(format!("row {row} is blocked ({}): add --unblock {row} to remove it anyway", block_codes(c))));
            }
            if let Some(why) = lift_refusal(c) {
                return Err(refused(format!("row {row} cannot be removed: {why}")));
            }
        }
        if rights_missing && needs_rights_row(c) {
            return Err(refused(format!("row {row} needs administrator rights: {advice}")));
        }
        if is_system(&c.target) && !ok.system {
            return Err(refused(format!("row {row} is a service or a task: add --confirm-system to remove it")));
        }
        if is_revert(c) && !ok.reverts {
            return Err(refused(format!("row {row} puts back an old registry value: add --confirm-reverts to do it")));
        }
        if c.no_copy && !ok.no_copy {
            return Err(refused(format!("row {row} is on another drive and is deleted without a copy, so it cannot be restored: add --confirm-no-copy to remove it")));
        }
    }
    if chosen.is_empty() {
        return Err(refused("nothing is chosen to remove"));
    }
    let lifted_ids = chosen.iter().filter(|i| lift.contains(i) && plan_blocked(&plan.candidates[**i])).map(|&i| plan.candidates[i].id.clone()).collect();
    Ok((chosen.into_iter().map(|i| plan.candidates[i].id.clone()).collect(), lifted_ids))
}

/// How many of the chosen rows satisfy `pred`, and their size: the question the console asks before rows that cannot be undone or that were blocked.
pub fn count_size(plan: &Plan, ids: &[String], pred: impl Fn(&Candidate) -> bool) -> (usize, u64) {
    plan.candidates.iter().filter(|c| ids.contains(&c.id) && pred(c)).fold((0, 0), |(n, b), c| (n + 1, b + c.size))
}

/// Whether `--retry` tries an item again: it failed for a reason a second try can fix.
fn retryable(i: &ItemRecord) -> bool {
    match i.status {
        ItemStatus::AccessDenied | ItemStatus::Locked | ItemStatus::Changed => true,
        // a folder deleted part-way is back under its own name: a scan shows what is left, a retry would not
        ItemStatus::Failed => i.detail.as_deref() != Some(uni_core::ops::PARTLY_DELETED),
        // The core reconciles the recorded rename (or finishes a legacy D2 tomb) before retrying.
        ItemStatus::InProgress => i.no_copy.is_some() || i.volume_backup.is_some() && i.restore_ms.is_none() && i.restore.is_none(),
        _ => false,
    }
}

/// The items `--retry` tries again, from the stored operation: those that failed for a reason a second try can fix, minus rows this process cannot change.
pub fn retry_ids(op: &Operation, rights_missing: bool) -> Vec<String> {
    if op.backup_deleted.is_some() {
        return vec![];
    }
    // a path row the scan found undeletable for this process is as hopeless for it now as it was then
    let probed = |id: &str| op.plan.as_ref().is_some_and(|p| p.candidates.iter().any(|c| c.id == id && c.needs_rights));
    op.items.iter().filter(|i| retryable(i) && !(rights_missing && (needs_rights(&i.target) || probed(&i.candidate_id)))).map(|i| i.candidate_id.clone()).collect()
}

/// How many items were deleted without a copy: nothing restores them.
pub fn no_copy_items(op: &Operation) -> usize {
    op.items.iter().filter(|i| i.no_copy.is_some() && i.status == ItemStatus::Removed).count()
}

/// The sentence `uni history` and `uni restore` print for them.
pub fn no_copy_line(n: usize) -> String {
    format!("{n} item(s) were deleted without a backup and cannot be restored")
}

/// The items of an operation that a restore can bring back, in the stored order: the rows of the restore table.
pub fn restorable(op: &Operation) -> Vec<&ItemRecord> {
    if op.backup_deleted.is_some() {
        return vec![];
    }
    op.items.iter().filter(|i| i.has_backup() && i.restore != Some(RestoreStatus::Restored)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const ELEV: &str = "add --elevate";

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
            needs_rights: false,
            no_copy: false, volume: None,
        }
    }

    fn path(p: &str) -> Target {
        Target::Path { path: PathBuf::from(p), kind: PathKind::File }
    }

    fn plan(c: Vec<Candidate>) -> Plan {
        Plan {
            schema: 1, created_ms: 1, app_id: "x".into(), dry_run: false, install_dir: None, install_dir_status: DirStatus::NotSet {}, corroborated: false, still_running: vec![],
            candidates: c, trace: None, other_users: vec![], references: None, packages_unread: None, saves: vec![], managers_unread: None, lookalikes: vec![],
            mention_ids: None, mentions_cut: None,
        }
    }

    #[test]
    fn only_a_verified_list_edit_avoids_the_trace_confirmation() {
        let make = |s: &str| RegVal { name: "Path".into(), kind: 2, data: s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let key = RegPath::new(Hive::Hkcu, View::V64, r"Software\uniinstaller-tests\cli\EnvUser");
        let target = Target::RegRevert { key, name: "Path".into(), previous: make("B") };
        let mut c = cand("r", target, true, false);
        c.group = Group::Registry;
        c.ident = Ident::Value { val: make(r"C:\Owned;B") };
        let ok = Confirms { system: false, reverts: false, no_copy: false };
        assert_eq!(default_rows(&plan(vec![c.clone()]), false, &ok), vec![0]);
        c.group = Group::Revert;
        assert!(is_revert(&c));
        c.group = Group::Registry;
        c.evidence.push(Evidence { code: EvidenceCode::TraceModified, points: 50, detail: "trace".into() });
        assert!(is_revert(&c));
        assert!(apply_ids(&plan(vec![c.clone()]), Some("1"), None, false, ELEV, &ok).unwrap_err().msg.contains("--confirm-reverts"));
        c.evidence.clear();
        let Target::RegRevert { key, .. } = &mut c.target else { unreachable!() };
        key.path = r"Software\Vendor\EnvUser".into();
        assert!(is_revert(&c));
    }

    #[test]
    fn rows_and_rules() {
        let hklm = Target::RegKey { key: RegPath::new(Hive::Hklm, View::V64, r"SOFTWARE\X") };
        let svc = Target::Service { name: "svc".into() };
        let rev = Target::RegRevert { key: RegPath::new(Hive::Hkcu, View::V64, "Software\\Y"), name: "v".into(), previous: RegVal { name: "v".into(), kind: 1, data: vec![] } };
        let p = plan(vec![cand("a", path(r"C:\a"), true, false), cand("b", path(r"C:\b"), true, true), cand("c", hklm.clone(), true, false), cand("d", svc, false, false), cand("e", rev, false, false), cand("f", path(r"C:\f"), false, false)]);
        let none = Confirms { system: false, reverts: false, no_copy: false };
        let all = Confirms { system: true, reverts: true, no_copy: true };
        assert_eq!(apply_ids(&p, None, None, false, ELEV, &none).unwrap().0, ["a", "c"], "the default: preselected, no block");
        assert_eq!(apply_ids(&p, Some("default"), None, true, ELEV, &none).unwrap().0, ["a"], "a rights row is not in the default without rights");
        assert_eq!(apply_ids(&p, Some("6,1"), None, true, ELEV, &none).unwrap().0, ["a", "f"], "rows sorted, 1-based");
        assert!(apply_ids(&p, Some("2"), None, false, ELEV, &all).unwrap_err().msg.contains("blocked"), "a blocked row");
        assert!(apply_ids(&p, Some("3"), None, true, ELEV, &all).unwrap_err().msg.contains("--elevate"), "a rights row without rights");
        assert!(apply_ids(&p, Some("4"), None, false, ELEV, &none).unwrap_err().msg.contains("--confirm-system"));
        assert_eq!(apply_ids(&p, Some("4"), None, false, ELEV, &all).unwrap().0, ["d"]);
        assert!(apply_ids(&p, Some("5"), None, false, ELEV, &Confirms { system: true, reverts: false, no_copy: false }).unwrap_err().msg.contains("--confirm-reverts"));
        assert_eq!(apply_ids(&p, Some("7"), None, false, ELEV, &all).unwrap_err().code, 2, "a row that does not exist");
        assert_eq!(apply_ids(&p, Some("x"), None, false, ELEV, &all).unwrap_err().code, 64, "a bad list");
        assert_eq!(apply_ids(&p, Some("0"), None, false, ELEV, &all).unwrap_err().code, 2);
        assert!(needs_rights(&Target::RegValue { key: RegPath::new(Hive::Hkcu, View::V64, r"Software\Policies\Google\Chrome"), name: "x".into() }));
        assert!(!needs_rights(&path(r"C:\Program Files\X")));
        assert!(rights_missing(false, false, false) && !rights_missing(true, false, false) && !rights_missing(false, true, false) && !rights_missing(false, false, true));
    }

    fn blocked_with(c: &mut Candidate, code: BlockCode) {
        c.blocks = vec![Block { code, detail: "shown".into(), path: None }];
        c.tier = Tier::Blocked;
        c.selected = false;
    }

    #[test]
    fn a_blocked_row_needs_unblock_and_a_row_no_lift_passes_is_refused() {
        let mut zone = cand("z", path(r"C:\z"), false, false);
        blocked_with(&mut zone, BlockCode::OutsideAllowedZone);
        let mut nc = cand("n", path(r"C:\n"), false, false);
        blocked_with(&mut nc, BlockCode::NonCanonicalPath);
        let mut ov = cand("o", path(r"Z:\o"), false, false);
        blocked_with(&mut ov, BlockCode::OtherVolume);
        let p = plan(vec![cand("a", path(r"C:\a"), true, false), zone, nc, ov]);
        let ok = Confirms { system: true, reverts: true, no_copy: true };
        // the default never includes a blocked row, with or without a lift of another
        assert_eq!(apply_ids(&p, None, None, false, ELEV, &ok).unwrap(), (vec!["a".to_string()], vec![]));
        // chosen without the flag: refused, naming the codes and the flag
        let e = apply_ids(&p, Some("2"), None, false, ELEV, &ok).unwrap_err();
        assert!(e.code == 2 && e.msg.contains("row 2 is blocked (OutsideAllowedZone)") && e.msg.contains("--unblock 2"), "{}", e.msg);
        // --unblock adds the row and lifts it, the default rows stay
        assert_eq!(apply_ids(&p, None, Some("2"), false, ELEV, &ok).unwrap(), (vec!["a".to_string(), "z".to_string()], vec!["z".to_string()]));
        // a row no lift passes is refused up front, with the reason
        for (row, why) in [("3", "does not name the object"), ("4", "not a local NTFS volume")] {
            let e = apply_ids(&p, None, Some(row), false, ELEV, &ok).unwrap_err();
            assert!(e.code == 2 && e.msg.contains(&format!("row {row} cannot be removed")) && e.msg.contains(why), "{}", e.msg);
        }
        // the other guards still stand for a lifted row
        let mut sys = cand("s", Target::Service { name: "svc".into() }, false, false);
        blocked_with(&mut sys, BlockCode::Unsupported);
        let q = plan(vec![sys]);
        let none = Confirms { system: false, reverts: false, no_copy: false };
        assert!(apply_ids(&q, None, Some("1"), false, ELEV, &none).unwrap_err().msg.contains("--confirm-system"));
        assert_eq!(apply_ids(&q, None, Some("1"), false, ELEV, &ok).unwrap().1, ["s"]);
        // a row that does not exist, and a bad list
        assert_eq!(apply_ids(&p, None, Some("9"), false, ELEV, &ok).unwrap_err().code, 2);
        assert_eq!(apply_ids(&p, None, Some("x"), false, ELEV, &ok).unwrap_err().code, 64);
        // a row that is not blocked is added and lifts nothing
        assert_eq!(apply_ids(&p, Some("1"), Some("1"), false, ELEV, &ok).unwrap(), (vec!["a".to_string()], vec![]));
    }

    #[test]
    fn a_lift_takes_the_whole_chocolatey_record() {
        let mut a = cand("a", path(r"C:\a"), false, false);
        let mut b = cand("b", path(r"C:\b"), false, false);
        blocked_with(&mut b, BlockCode::SharedWithOtherApp);
        a.together = Some("choco:x".into());
        b.together = Some("choco:x".into());
        let p = plan(vec![a, b]);
        let ok = Confirms { system: true, reverts: true, no_copy: true };
        // lifting the blocked member brings the whole record; only the blocked member is in the lift list
        assert_eq!(apply_ids(&p, None, Some("2"), false, ELEV, &ok).unwrap(), (vec!["a".to_string(), "b".to_string()], vec!["b".to_string()]));
        // choosing the free member alone brings the blocked one, which then needs its lift
        let e = apply_ids(&p, Some("1"), None, false, ELEV, &ok).unwrap_err();
        assert!(e.msg.contains("row 2 is blocked") && e.msg.contains("--unblock 2"), "{}", e.msg);
        // a member no lift passes refuses the record
        let mut c = p.clone();
        blocked_with(&mut c.candidates[1], BlockCode::OtherVolume);
        assert!(apply_ids(&c, None, Some("1"), false, ELEV, &ok).unwrap_err().msg.contains("cannot be removed"));
    }

    #[test]
    fn default_skips_guarded_rows_with_a_reason() {
        let mut nc = cand("n", path(r"D:\n"), true, false);
        nc.no_copy = true;
        let sys = cand("s", Target::Service { name: "svc".into() }, true, false);
        let rev = cand("r", Target::RegRevert { key: RegPath::new(Hive::Hkcu, View::V64, "Software\\Y"), name: "v".into(), previous: RegVal { name: "v".into(), kind: 1, data: vec![] } }, true, false);
        let mut z = cand("z", path(r"C:\z"), false, false);
        blocked_with(&mut z, BlockCode::ProtectedPath);
        let p = plan(vec![cand("a", path(r"C:\a"), true, false), nc, sys, rev, z]);
        let none = Confirms { system: false, reverts: false, no_copy: false };
        let why: Vec<(usize, String)> = skipped(&p, false, &none);
        assert_eq!(why.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [1, 2, 3], "a blocked row is never preselected, so it is never 'skipped'");
        assert!(why[0].1.contains("--confirm-no-copy") && why[1].1.contains("--confirm-system") && why[2].1.contains("--confirm-reverts"));
        assert_eq!(default_rows(&p, false, &none), [0]);
        assert!(skipped(&p, false, &Confirms { system: true, reverts: true, no_copy: true }).is_empty());
    }

    #[test]
    fn a_chocolatey_record_is_one_choice() {
        let mut a = cand("a", path(r"C:\a"), false, false);
        let mut b = cand("b", path(r"C:\b"), false, false);
        a.together = Some("choco:x".into());
        b.together = Some("choco:x".into());
        let p = plan(vec![a, cand("c", path(r"C:\c"), false, false), b]);
        let none = Confirms { system: false, reverts: false, no_copy: false };
        assert_eq!(apply_ids(&p, Some("1"), None, false, ELEV, &none).unwrap().0, ["a", "b"]);
    }

    #[test]
    fn a_lookalike_folder_is_in_the_default_and_a_no_copy_row_waits_for_its_flag() {
        let mut l = cand("l", path(r"C:\l"), true, false);
        l.group = Group::Lookalike;
        let mut n = cand("n", path(r"D:\n"), true, false);
        n.no_copy = true;
        let p = plan(vec![cand("a", path(r"C:\a"), true, false), l, n, cand("z", path(r"C:\z"), false, false)]);
        let none = Confirms { system: true, reverts: true, no_copy: false };
        let yes = Confirms { no_copy: true, ..none };
        // D1: a look-alike folder is ticked like every unblocked row, and no flag is asked for it any more
        assert_eq!(apply_ids(&p, None, None, false, ELEV, &none).unwrap().0, ["a", "l"], "the default leaves the no-copy row out");
        assert_eq!(skipped(&p, false, &none), [(2, "it is deleted without a copy and cannot be restored; add --confirm-no-copy".to_string())]);
        assert_eq!(apply_ids(&p, None, None, false, ELEV, &yes).unwrap().0, ["a", "l", "n"]);
        let e = apply_ids(&p, Some("3"), None, false, ELEV, &none).unwrap_err();
        assert!(e.code == 2 && e.msg.contains("--confirm-no-copy"), "an explicit choice without the flag is refused: {}", e.msg);
        assert_eq!(apply_ids(&p, Some("2"), None, false, ELEV, &none).unwrap().0, ["l"]);
    }

    #[test]
    fn retry_takes_a_stranded_no_copy_item_and_leaves_a_partly_deleted_one() {
        let item = |status, detail: Option<&str>, no_copy: bool| ItemRecord {
            candidate_id: "x".into(), target: path(r"D:\x"), status, detail: detail.map(Into::into), quarantine: None, size: None, reg_backup: None, restore: None, restore_detail: None, at_ms: 1,
            restore_ms: None, displaced: None, volume_backup: None, no_copy: no_copy.then(|| NoCopy { id: FileId { volume: 1, index: 1 }, tomb: Some("~uni1".into()) }), unblocked_ms: None, payload_id: None, task_folder: None,
        };
        assert!(retryable(&item(ItemStatus::InProgress, Some("PARTLY_DELETED"), true)), "stranded under its tomb: the retry finishes it");
        assert!(!retryable(&item(ItemStatus::InProgress, None, false)), "an interrupted ordinary item is recovered, not retried");
        assert!(!retryable(&item(ItemStatus::Failed, Some("PARTLY_DELETED"), true)), "back under its own name, partly deleted: scan again");
        assert!(retryable(&item(ItemStatus::Failed, Some("x"), false)) && retryable(&item(ItemStatus::Locked, None, true)));
    }

    #[test]
    fn a_probed_path_row_follows_the_rights_rule_and_the_advice_follows_the_store() {
        let mut denied = cand("d", path(r"C:\Program Files\X"), true, false);
        denied.needs_rights = true;
        let p = plan(vec![cand("a", path(r"C:\a"), true, false), denied]);
        let none = Confirms { system: false, reverts: false, no_copy: false };
        assert_eq!(default_rows(&p, true, &none), [0], "dropped from the default without rights");
        assert_eq!(default_rows(&p, false, &none), [0, 1]);
        assert_eq!(skipped(&p, true, &none).iter().map(|(i, _)| *i).collect::<Vec<_>>(), [1], "the row that was dropped only for rights");
        assert!(skipped(&p, false, &none).is_empty());
        let user = rights_advice(Some(false));
        let e = apply_ids(&p, Some("2"), None, true, user, &none).unwrap_err();
        assert!(e.msg.contains("row 2 needs administrator rights") && e.msg.contains("by path") && !e.msg.contains("--elevate"), "{}", e.msg);
        assert_eq!(rights_advice(Some(true)), "add --elevate");
        assert_eq!(rights_advice(None), "add --elevate");
        // an HKLM row gets the same advice
        let hklm = Target::RegKey { key: RegPath::new(Hive::Hklm, View::V64, r"SOFTWARE\X") };
        let q = plan(vec![cand("h", hklm, true, false)]);
        assert!(apply_ids(&q, Some("1"), None, true, user, &none).unwrap_err().msg.contains("by path"));
        assert!(apply_ids(&q, Some("1"), None, true, rights_advice(Some(true)), &none).unwrap_err().msg.ends_with("add --elevate"));
    }
}
