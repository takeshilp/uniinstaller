//! Read-only projections for the review screen. Never saved in a plan or accepted back as authorization.
use crate::model::{Operation, Plan};
use crate::{ops, safety};
use serde::Serialize;
use std::collections::HashMap;

/// Only these blocked IDs can be offered for individual selection. Apply rechecks the live target and scope.
pub fn liftable(op: &Operation) -> Vec<String> {
    if !ops::allows_lifts(op) {
        return vec![];
    }
    op.plan.iter().flat_map(|p| &p.candidates)
        .filter(|c| ops::plan_blocked(c) && safety::can_lift(c))
        .map(|c| c.id.clone()).collect()
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    pub before_ms: u64,
    pub root_changed: bool,
    pub incomplete: bool,
    pub added: Vec<String>,
    pub gone: Vec<String>,
    pub changed: Vec<String>,
    pub blocked: Vec<String>,
    /// An annotation on changed or newly blocked rows, never another contribution to the total.
    pub replaced: Vec<String>,
}

fn incomplete(p: &Plan) -> bool {
    p.packages_unread.is_some() || p.managers_unread.is_some() || p.mentions_cut.is_some()
}

/// Compare actual plan rows only. Stable target IDs identify the place; full Rust identities distinguish
/// replacements at that place, including adjacent NTFS file indices above JavaScript's safe integer range.
pub fn compare(before: &Plan, after: &Plan) -> Option<Changes> {
    if before.app_id != after.app_id || before.created_ms >= after.created_ms || before.dry_run || after.dry_run {
        return None;
    }
    let mut previous: HashMap<_, _> = before.candidates.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut changes = Changes {
        before_ms: before.created_ms,
        root_changed: before.install_dir != after.install_dir || before.install_dir_status != after.install_dir_status,
        incomplete: incomplete(before) || incomplete(after),
        ..Changes::default()
    };
    for row in &after.candidates {
        let Some(old) = previous.remove(row.id.as_str()) else {
            changes.added.push(row.id.clone());
            continue;
        };
        if old == row {
            continue;
        }
        if let (Some(a), Some(b)) = (ops::path_id(&old.ident), ops::path_id(&row.ident))
            && a != b
        {
            changes.replaced.push(row.id.clone());
        }
        if !ops::plan_blocked(old) && ops::plan_blocked(row) {
            changes.blocked.push(row.id.clone());
        } else {
            changes.changed.push(row.id.clone());
        }
    }
    changes.gone = before.candidates.iter().filter(|c| previous.contains_key(c.id.as_str())).map(|c| c.id.clone()).collect();
    Some(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, BlockCode, Candidate, FileId, Group, Ident, PathKind, Target, Tier};

    fn file(id: &str, index: u64) -> Candidate {
        Candidate {
            id: id.into(), group: Group::ProgramFiles, target: Target::Path { path: id.into(), kind: PathKind::File },
            size: 15, evidence: vec![], blocks: vec![], score: 40, tier: Tier::Review, selected: true,
            ident: Ident::File { id: FileId { volume: 1, index }, size: 15, mtime: 40 },
            together: None, needs_rights: false, no_copy: false, volume: None,
        }
    }

    fn plan(ms: u64, candidates: Vec<Candidate>) -> Plan {
        let mut p: Plan = serde_json::from_value(serde_json::json!({
            "schema": 1, "createdMs": ms, "appId": "example", "dryRun": false, "stillRunning": [],
            "installDirStatus": {"type": "confirmed"}, "corroborated": true, "candidates": []
        })).unwrap();
        p.candidates = candidates;
        p
    }

    #[test]
    fn compares_exact_file_ids_and_lists_each_target_once() {
        let large = 1 << 60;
        let before = plan(10, vec![file("old", 3), file("same", 4), file("blocked", 5), file("new-id", large), file("size", 8)]);
        let mut other_owner = file("blocked", 7);
        other_owner.blocks.push(Block { code: BlockCode::SharedWithOtherApp, path: None, detail: "other".into() });
        let mut size = file("size", 8);
        size.size += 1;
        let mut after = plan(11, vec![file("added", 3), other_owner, file("new-id", large + 1), size, file("same", 4)]);
        after.managers_unread = Some("unread".into());
        after.install_dir_status = crate::model::DirStatus::NotSet {};
        let d = compare(&before, &after).unwrap();
        assert_eq!(d.before_ms, 10);
        assert!(d.incomplete && d.root_changed);
        assert_eq!(d.added, ["added"]);
        assert_eq!(d.gone, ["old"]);
        assert_eq!(d.blocked, ["blocked"]);
        assert_eq!(d.changed, ["new-id", "size"]);
        assert_eq!(d.replaced, ["blocked", "new-id"]);
    }

    #[test]
    fn same_targets_in_another_order_and_report_only_data_are_not_changes() {
        let before = plan(1, vec![file("one", 1), file("two", 2)]);
        let mut after = plan(2, vec![file("two", 2), file("one", 1)]);
        after.saves.push("report-only".into());
        let d = compare(&before, &after).unwrap();
        assert!(d.added.is_empty() && d.gone.is_empty() && d.blocked.is_empty() && d.changed.is_empty());
        assert!(compare(&after, &before).is_none());
        assert!(compare(&before, &before).is_none());
        after.dry_run = true;
        assert!(compare(&before, &after).is_none());
        after.dry_run = false;
        after.app_id = "another".into();
        assert!(compare(&before, &after).is_none());
    }
}
