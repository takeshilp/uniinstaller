//! Read-only facts from a single journal snapshot. No probing, recovery, retries or clock-dependent decisions.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NativeOutcome {
    NotApplicable,
    Missing,
    Unknown,
    LaunchFailed,
    StillInstalled,
    Stopped,
    Finished,
    Restart,
    OtherExit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Recorded,
    Native,
    Scanned,
    Cleanup,
    Restore,
    Purge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Next {
    Inspect,
    CheckProgram,
    Scan,
    CheckRestore,
    CheckLocks,
    CheckRestart,
    FinishPurge,
    CheckPackage,
    None,
}

/// Removal counts describe journalled outcomes. Restore results and current availability are separate axes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    pub native: NativeOutcome,
    pub exit_code: Option<u32>,
    pub last: Step,
    pub next: Next,
    pub interrupted: bool,
    pub restart: bool,
    pub partial: bool,
    pub quarantined: usize,
    pub captured: usize,
    pub permanent: usize,
    pub missing: usize,
    pub locked: usize,
    pub skipped: usize,
    pub failed: usize,
    pub unknown: usize,
    pub restored: usize,
    pub remaining: usize,
    pub conflicts: usize,
    pub lost: usize,
    pub restore_failed: usize,
    pub restoring: usize,
}

fn requested_restart(run: &NativeRun) -> bool {
    run.reboot_required || (run.package.is_none() && crate::native::reboot_required(run.exit_code))
}

fn native_outcome(op: &Operation) -> NativeOutcome {
    use NativeOutcome::*;
    if skips_native(op) || is_package_op(op) {
        return NotApplicable;
    }
    let Some(n) = &op.native else { return Unknown };
    if n.uninstaller_missing {
        return Missing;
    }
    if crate::native::untracked(n) {
        return Unknown;
    }
    if crate::native::not_launched(n) {
        return Stopped;
    }
    if n.launch_error.is_some() {
        return LaunchFailed;
    }
    if n.stopped_by_user || n.timed_out {
        return Stopped;
    }
    if op.entry_after == Some(EntryState::Present) {
        return StillInstalled;
    }
    if requested_restart(n) {
        return Restart;
    }
    match n.exit_code {
        Some(0) => Finished,
        _ if n.launcher_gone_ms.is_some() => Finished,
        Some(_) => OtherExit,
        None => Unknown,
    }
}

/// Add transient facts after reading the operation and before redacting any payloads.
pub fn present(mut op: Operation, protected: bool) -> Operation {
    op.protected = protected;
    op.backup_bytes = backup_bytes(&op);
    op.recovery = Some(describe(&op));
    op
}

pub fn describe(op: &Operation) -> Box<Recovery> {
    use ItemStatus::*;
    let native = native_outcome(op);
    let mut r = Recovery {
        native,
        exit_code: op.native.as_ref().and_then(|n| n.exit_code),
        last: Step::Recorded,
        next: Next::None,
        interrupted: false,
        partial: false,
        // The restart request and whether the program is still installed are independent.
        // The vendor's original exit code remains visible even after the post-reboot scan.
        // Unrelated pending renames are not a restart request for this application.
        restart: op.continue_after_reboot.is_some()
            || op.native.as_ref().is_some_and(|n| n.restart_finishes > 0)
            || (op.plan.is_none() && (op.status == OpStatus::PendingReboot || op.native.as_ref().is_some_and(requested_restart))),
        quarantined: 0,
        captured: 0,
        permanent: 0,
        missing: 0,
        locked: 0,
        skipped: 0,
        failed: 0,
        unknown: 0,
        restored: 0,
        remaining: 0,
        conflicts: 0,
        lost: 0,
        restore_failed: 0,
        restoring: 0,
    };
    let mut last_cleanup = None;
    let mut last_restore = None;
    for item in &op.items {
        match item.status {
            NotFound => r.missing += 1,
            Locked => r.locked += 1,
            Changed | Blocked => r.skipped += 1,
            AccessDenied | Failed => r.failed += 1,
            InProgress => r.unknown += 1,
            Removed if item.no_copy.is_some() => r.permanent += 1,
            Removed if item.has_payload() || (op.backup_deleted.is_some() && matches!(item.target, Target::Path { .. })) => r.quarantined += 1,
            Removed | Reverted if item.reg_backup.is_some() || op.backup_deleted.is_some() => r.captured += 1,
            Removed | Reverted => r.unknown += 1,
        }
        if item.status != InProgress {
            last_cleanup = last_cleanup.max(Some(item.at_ms));
        }
        if item.restore == Some(RestoreStatus::Restored) {
            last_restore = last_restore.max(Some(item.restore_ms.unwrap_or(item.at_ms)));
        }
        match item.restore {
            Some(RestoreStatus::Restored) => r.restored += 1,
            Some(RestoreStatus::Conflict) => r.conflicts += 1,
            Some(RestoreStatus::Missing) => r.lost += 1,
            Some(RestoreStatus::Failed) => r.restore_failed += 1,
            None if restore_interrupted(item) => r.restoring += 1,
            None => {}
        }
        if op.backup_deleted.is_none() && backed_up(item) && item.restore != Some(RestoreStatus::Restored) {
            r.remaining += 1;
        }
    }
    let purging = op.backup_deleted.is_some() && has_backup(op);
    r.interrupted = purging
        || op.status == OpStatus::Running
        || r.restoring > 0
        || op.items.iter().any(|i| i.status == InProgress && i.restore != Some(RestoreStatus::Restored));
    r.partial = op.status == OpStatus::PartiallyRestored || (r.restored > 0 && (r.remaining > 0 || r.permanent > 0));
    let scan = op.plan.as_ref().map(|p| p.created_ms);
    r.last = if op.backup_deleted.is_some() && !purging {
        Step::Purge
    } else if scan > last_cleanup.max(last_restore) {
        Step::Scanned
    } else if last_restore.is_some() && last_restore >= last_cleanup {
        Step::Restore
    } else if last_cleanup.is_some() {
        Step::Cleanup
    } else if scan.is_some() {
        Step::Scanned
    } else if op.native.is_some()
        && !matches!(native, NativeOutcome::Unknown | NativeOutcome::Stopped | NativeOutcome::LaunchFailed | NativeOutcome::Missing)
    {
        Step::Native
    } else {
        Step::Recorded
    };
    r.next = if purging {
        Next::FinishPurge
    } else if is_provision_op(op) || package::is_unsettled(op) {
        Next::CheckPackage
    } else if op.backup_deleted.is_some() {
        Next::None
    } else if r.restoring > 0 {
        Next::CheckRestore
    } else if op.status == OpStatus::Running && skips_native(op) {
        Next::Inspect
    } else if op.status == OpStatus::Running
        || matches!(native, NativeOutcome::Stopped | NativeOutcome::Unknown | NativeOutcome::StillInstalled | NativeOutcome::LaunchFailed)
    {
        Next::CheckProgram
    } else if r.interrupted {
        Next::Inspect
    } else if r.restart {
        Next::CheckRestart
    } else if r.locked > 0 && !restore_done(op) {
        Next::CheckLocks
    } else if matches!(op.status, OpStatus::AwaitingReview | OpStatus::PendingReboot) {
        Next::Scan
    } else if r.remaining > 0 {
        Next::CheckRestore
    } else if r.failed + r.unknown + r.skipped > 0 || r.partial || r.permanent > 0 {
        Next::Inspect
    } else {
        Next::None
    };
    Box::new(r)
}
