//! One CSV format for the CLI and the review window. Report data never comes back from the page.
use super::{Cut, Mentions, csv, for_op};
use crate::env::Env;
use crate::model::{EntryState, OpStatus, Operation};
use crate::store::Other;
use crate::{Error, Result, now_ms, ops, paths};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

// shortcut: the manifest shows state, not when the owner took the sample. Verify the trial log before any system decision.
fn is_review(op: &Operation, plan_ms: u64) -> bool {
    op.status == OpStatus::AwaitingReview && op.entry_after == Some(EntryState::Gone)
        && op.items.is_empty() && op.verify.is_none() && op.forced.is_none() && op.backup_deleted.is_none()
        && op.plan.as_ref().is_some_and(|p| p.created_ms == plan_ms && p.mention_ids.is_none()
            && p.packages_unread.is_none() && p.managers_unread.is_none() && p.still_running.is_empty())
        && op.native.as_ref().is_some_and(|n| !n.uninstaller_missing && !n.timed_out && !n.stopped_by_user && n.launch_error.is_none())
}

fn classified_csv(env: &Env, m: &Mentions, current: Option<&Operation>) -> String {
    let review = !env.sandbox && std::env::var_os("UNIINSTALLER_LAB").is_none() && m.plan_ms != 0
        && current.is_some_and(|op| op.id == m.op_id && is_review(op, m.plan_ms));
    let mut out = csv(m);
    out.push_str(&format!("meta,,,,\"review\",{},,,,,,\n", u8::from(review)));
    out
}

/// The CLI can still print a historical report or a preview. Neither is a measured review.
pub fn checked_csv(env: &Env, other: &Other, m: &Mentions) -> String {
    let current = if m.op_id.is_empty() || env.sandbox { None } else { ops::load_routed(env, other, &m.op_id).ok() };
    classified_csv(env, m, current.as_ref().map(|(op, _)| op))
}

/// Additional checks for a re-opened operation, including an apply that kept the same plan.
#[derive(Clone, PartialEq)]
struct Source {
    protected: bool,
    app: String,
    status: OpStatus,
    items: usize,
    verified: bool,
    at_review: bool,
}

impl Source {
    fn of(op: &Operation, protected: bool, plan_ms: u64) -> Self {
        Self { protected, app: op.app.id.clone(), status: op.status, items: op.items.len(), verified: op.verify.is_some(), at_review: is_review(op, plan_ms) }
    }
}

/// The identifier distinguishes two searches of the very same plan in this window.
/// Only the in-memory report has this field. CLI JSON and the operation on disk are unchanged.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewReport {
    pub report_id: u64,
    #[serde(flatten)]
    report: Mentions,
    #[serde(skip)]
    source: Source,
}

impl ReviewReport {
    pub fn find(env: &Env, op: &Operation, protected: bool, cancel: &AtomicBool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let report = for_op(env, op, cancel);
        let source = Source::of(op, protected, report.plan_ms);
        Self { report_id: NEXT.fetch_add(1, Ordering::Relaxed), report, source }
    }

    pub fn cancelled(&self) -> bool {
        self.report.cut == Some(Cut::Cancel)
    }

    pub fn check(&self, op: &Operation, protected: bool) -> Result<()> {
        let m = &self.report;
        if op.id != m.op_id || op.plan.as_ref().map(|p| p.created_ms) != Some(m.plan_ms) || Source::of(op, protected, m.plan_ms) != self.source {
            return Err(Error(ops::PLAN_CHANGED.into()));
        }
        Ok(())
    }

    /// The user chose a directory in a native picker. The name is independent of the program and registry strings.
    pub fn save(&self, env: &Env, other: &Other, dir: &Path) -> Result<PathBuf> {
        let m = &self.report;
        if m.why.is_some() || self.cancelled() || m.plan_ms == 0 {
            return Err(Error("no registry report to save".into()));
        }
        if !paths::is_local_abs(dir) {
            return Err(Error("choose a local report folder".into()));
        }
        let (op, protected) = ops::load_routed(env, other, &m.op_id)?;
        self.check(&op, protected)?;
        if op.plan.as_ref().is_some_and(|p| p.mention_ids.is_some()) {
            return Err(Error("no registry report to save".into()));
        }
        let dest = dir.join(format!("mentions-{}-{}-{}.csv", m.op_id, now_ms(), self.report_id));
        let mut out = String::from("\u{feff}");
        out.push_str(&classified_csv(env, m, Some(&op)));
        paths::write_new_report(&dest, out.as_bytes()).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => Error("registry report already exists".into()),
            std::io::ErrorKind::InvalidInput => Error("choose a local report folder".into()),
            _ => Error(format!("cannot save the registry report: {e}")),
        })?;
        Ok(dest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measurements_require_a_current_unapplied_review() {
        use crate::{native::RunOptions, sandbox};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("sb");
        let tag = format!("measure_{}", std::process::id());
        let env = sandbox::seed(&root, &tag).unwrap();
        let id = ops::begin(&env, "HKCU64:SandboxNotes", false).unwrap().id;
        ops::run_native(&env, &id, &RunOptions { show_window: false, ..Default::default() }).unwrap();
        let mut op = ops::scan_leftovers(&env, &id).unwrap();
        let m = crate::mentions::for_op(&env, &op, &false.into());
        assert!(checked_csv(&env, &crate::store::other_reader(&env), &m).ends_with("meta,,,,\"review\",0,,,,,,\n"), "the sandbox cannot become a trial");
        sandbox::clean(&root, &tag).unwrap();
        // Exercise the pure predicate with a copy shaped like a system plan. No writes follow.
        assert!(!is_review(&op, m.plan_ms));
        op.plan.as_mut().unwrap().mention_ids = None;
        assert!(is_review(&op, m.plan_ms));
        assert!(!is_review(&op, m.plan_ms + 1));
        op.plan.as_mut().unwrap().managers_unread = Some("unread".into());
        assert!(!is_review(&op, m.plan_ms));
        op.plan.as_mut().unwrap().managers_unread = None;
        op.native.as_mut().unwrap().uninstaller_missing = true;
        assert!(!is_review(&op, m.plan_ms));
        op.native.as_mut().unwrap().uninstaller_missing = false;
        op.status = crate::model::OpStatus::Completed;
        assert!(!is_review(&op, m.plan_ms));
    }
}
