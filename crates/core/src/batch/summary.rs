//! Read-only projection shared by the GUI and `uni batch`. Never starts a scan, opens a helper,
//! copies command lines into the report, or treats a successful exit as proof of removal.
use super::*;
use crate::{native, store::Other};
use serde::Serialize;
use std::collections::HashSet;
use std::os::windows::fs::OpenOptionsExt;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Completed,
    Running,
    Uncertain,
    Stopped,
    Skipped,
    NotStarted,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    Finished,
    Interrupted,
    User,
    Failed,
    HelperLost,
    Restart,
    RestartObserved,
    StillRunning,
    Active,
    Dismissed,
    Continued,
    Recorded,
    StillInstalled,
    NoResult,
    MissingOperation,
    DifferentOperation,
    NotStarted,
    StoppedBeforeLaunch,
    TimedOut,
    WaitStopped,
    WaitEnded,
    Untracked,
    Gone,
    Changed,
    ProgramRunning,
    ToolMissing,
    ManagerRefused,
    Skipped,
    InvalidRecord,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub app_id: String,
    pub name: String,
    pub op_id: Option<String>,
    pub state: State,
    pub reason: Reason,
    pub status: Option<OpStatus>,
    pub run: Option<BatchRun>,
    pub can_open: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub version: u32,
    pub id: String,
    pub created_ms: u64,
    pub ended_ms: Option<u64>,
    pub reason: Reason,
    pub items: Vec<Row>,
    pub can_continue: bool,
    pub continued_by: Option<String>,
}

pub(super) fn untouched(it: &BatchItem) -> bool {
    it.op_id.is_none() && it.skipped.is_none() && it.status.is_none() && it.run.is_none()
}

fn skipped(s: &str) -> Reason {
    match s {
        GONE => Reason::Gone,
        CHANGED | crate::manager::MANAGER_CHANGED => Reason::Changed,
        crate::manager::MANAGER_MISSING => Reason::ToolMissing,
        s if s.starts_with(ops::QUIET_RUNNING) || s.starts_with(ops::PKG_RUNNING) => {
            Reason::ProgramRunning
        }
        s if s.starts_with(crate::helper::LOST) || s == crate::helper::NEEDED => Reason::HelperLost,
        s if crate::manager::code_of(s).is_some() => Reason::ManagerRefused,
        _ => Reason::Skipped,
    }
}

fn reason(b: &Batch, active: bool) -> Reason {
    if active {
        return Reason::Active;
    }
    if b.dismissed {
        return Reason::Dismissed;
    }
    if b.continued_by.is_some() {
        return Reason::Continued;
    }
    match &b.stopped {
        Some(BatchStop::Failed { error })
            if error.starts_with(crate::helper::LOST) || error == crate::helper::NEEDED =>
        {
            Reason::HelperLost
        }
        Some(BatchStop::Failed { .. }) => Reason::Failed,
        Some(BatchStop::Restart {}) => Reason::Restart,
        Some(BatchStop::User {}) => Reason::User,
        Some(BatchStop::StillRunning {}) => Reason::StillRunning,
        Some(BatchStop::Interrupted {}) => Reason::Interrupted,
        None if b.ended_ms.is_none() => Reason::Interrupted,
        None => Reason::Finished,
    }
}

impl Row {
    fn mark(mut self, state: State, reason: Reason) -> Self {
        self.state = state;
        self.reason = reason;
        self
    }

    fn unknown(self, why: Reason, restarted: bool) -> Self {
        if restarted {
            self.mark(State::Stopped, Reason::RestartObserved)
        } else {
            self.mark(State::Uncertain, why)
        }
    }
}

pub(super) fn row(
    it: &BatchItem,
    b: &Batch,
    op: Option<&Operation>,
    boot: u64,
    active: bool,
) -> Row {
    let mut r = Row {
        app_id: it.app_id.clone(),
        name: it.name.clone(),
        op_id: it.op_id.clone(),
        status: it.status,
        state: State::NotStarted,
        reason: Reason::NotStarted,
        run: it.run.clone(),
        can_open: false,
    };
    if untouched(it) {
        return r;
    }
    if let Some(why) = &it.skipped {
        if it.status.is_some() || it.run.is_some() {
            return r.mark(State::Uncertain, Reason::InvalidRecord);
        }
        // A skip after begin has an operation, but no dispatch. Never hide a run or a
        // Store removal intent just because the queue file describes the row as skipped.
        if it.op_id.is_some() {
            let Some(op) = op else {
                return r.mark(State::Uncertain, Reason::MissingOperation);
            };
            if op.app.id != it.app_id || op.native.is_some() || op.removal_started.is_some() {
                return r.mark(State::Uncertain, Reason::InvalidRecord);
            }
        }
        return r.mark(State::Skipped, skipped(why));
    }
    if it.op_id.is_none() {
        return r.mark(State::Uncertain, Reason::InvalidRecord);
    }
    if active && it.status.is_none() {
        return r.mark(State::Running, Reason::Active);
    }
    let last = it
        .run
        .as_ref()
        .map_or(b.ended_ms.unwrap_or(b.created_ms), |n| n.ended_ms);
    let Some(op) = op else {
        return r.unknown(
            Reason::MissingOperation,
            boot > last && last >= b.created_ms,
        );
    };
    if !belongs(it, op, b.quiet) {
        return r.mark(State::Uncertain, Reason::DifferentOperation);
    }
    if let Some(run) = &it.run {
        if run.wait == BatchWait::Unknown
            || op
                .native
                .as_ref()
                .is_some_and(|n| BatchRun::from(n) != *run)
            || (run.wait == BatchWait::NotLaunched && op.removal_started.is_some())
        {
            return r.mark(State::Uncertain, Reason::InvalidRecord);
        }
        if run.wait == BatchWait::NotLaunched {
            return r.mark(State::Skipped, Reason::StoppedBeforeLaunch);
        }
    }
    let Some(n) = op.native.as_ref() else {
        let why = if reason(b, false) == Reason::HelperLost {
            Reason::HelperLost
        } else {
            Reason::NoResult
        };
        return r.unknown(why, boot > last.max(op.created_ms));
    };
    let run = BatchRun::from(n);
    let restarted = boot > n.ended_ms && n.ended_ms >= b.created_ms;
    r.run = Some(run.clone());
    r.status = Some(op.status);
    if run.wait == BatchWait::NotLaunched {
        return r.mark(State::Skipped, Reason::StoppedBeforeLaunch);
    }
    if run.restart_started && !restarted {
        return r.mark(State::Uncertain, Reason::Restart);
    }
    if run.wait != BatchWait::Ended {
        let why = match run.wait {
            BatchWait::TimedOut => Reason::TimedOut,
            BatchWait::Stopped => Reason::WaitStopped,
            _ => Reason::Untracked,
        };
        let mut gone = !n.processes.is_empty();
        for p in &n.processes {
            match native::process_running(p) {
                Some(true) => return r.mark(State::Running, why),
                None => gone = false,
                Some(false) => {}
            }
        }
        if gone && !run.restart_started {
            r.can_open = true;
            return r.mark(State::Stopped, Reason::WaitEnded);
        }
        return r.unknown(why, restarted);
    }
    if op.status == OpStatus::Running {
        return r.unknown(Reason::NoResult, restarted);
    }
    r.can_open = true;
    r.mark(
        State::Completed,
        if op.entry_after == Some(EntryState::Present) {
            Reason::StillInstalled
        } else {
            Reason::Recorded
        },
    )
}

fn belongs(it: &BatchItem, op: &Operation, quiet: bool) -> bool {
    op.app.id == it.app_id
        && op.launch.same_run(&it.launch, quiet, it.via_manager)
        && it
            .identity
            .as_ref()
            .is_none_or(|s| identity(&op.app, it.via_manager).as_ref() == Ok(s))
}

pub(super) fn project(b: &Batch, env: &Env, other: &Other, boot: u64, active: bool) -> Summary {
    let mut why = reason(b, active);
    let mut ids = HashSet::new();
    let mut ops = HashSet::new();
    let mut items: Vec<_> = b
        .items
        .iter()
        .map(|it| {
            let op = it
                .op_id
                .as_deref()
                .and_then(|id| ops::load_routed(env, other, id).ok());
            row(it, b, op.as_ref().map(|(op, _)| op), boot, active)
        })
        .collect();
    let mut remaining = false;
    for it in &mut items {
        // Untouched items form a suffix. A repeated id or a hole in it cannot authorize a launch.
        if it.app_id.is_empty()
            || !ids.insert(&it.app_id)
            || it
                .op_id
                .as_ref()
                .is_some_and(|id| crate::ops::valid_op_id(id).is_err() || !ops.insert(id))
            || (remaining && it.state != State::NotStarted)
        {
            it.state = State::Uncertain;
            it.reason = Reason::InvalidRecord;
            it.can_open = false;
            why = Reason::InvalidRecord;
        }
        remaining |= it.state == State::NotStarted;
    }
    let restart = b
        .items
        .iter()
        .filter_map(|it| it.run.as_ref().map(|n| n.ended_ms))
        .max()
        .unwrap_or(b.created_ms);
    if why == Reason::Restart && boot > restart.max(b.created_ms) {
        why = Reason::RestartObserved;
    }
    let unresolved = items
        .iter()
        .any(|it| matches!(it.state, State::Running | State::Uncertain));
    if why == Reason::StillRunning && !unresolved {
        // Only the last dispatched item can explain the stop. A skip is not a wait.
        let last = items
            .iter()
            .rev()
            .find(|it| !matches!(it.state, State::NotStarted | State::Skipped));
        why = match last.map(|it| it.reason) {
            Some(r @ (Reason::RestartObserved | Reason::WaitEnded)) => r,
            _ => Reason::InvalidRecord,
        };
    }
    let can_continue = remaining
        && pending(b)
        && !unresolved
        && !matches!(
            why,
            Reason::Restart | Reason::InvalidRecord | Reason::Active
        );
    Summary {
        version: 1,
        id: b.id.clone(),
        created_ms: b.created_ms,
        ended_ms: b.ended_ms,
        reason: why,
        items,
        can_continue,
        continued_by: b.continued_by.clone(),
    }
}

/// Snapshot the writer's exclusive lock without creating a file or obtaining write access.
/// Reading a busy queue is informative only. Resumption always takes the real lock again.
pub(super) fn writing(env: &Env, id: &str) -> Result<bool> {
    held(&path(env, id).with_extension("lock"))
}

pub(super) fn held(lock: &std::path::Path) -> Result<bool> {
    match fs::OpenOptions::new()
        .read(true)
        .custom_flags(0x0020_0000)
        .open(lock)
    {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) if matches!(e.raw_os_error(), Some(32 | 33)) => Ok(true),
        Err(e) => Err(e.into()),
    }
}

pub fn summary(env: &Env, other: &Other, id: &str) -> Result<Summary> {
    valid_id(id)?;
    let own = paths::look_link(&path(env, id)) != paths::Look::Absent;
    let second = other
        .env
        .as_ref()
        .filter(|e| paths::look_link(&path(e, id)) != paths::Look::Absent);
    let store = match (own, second) {
        (true, Some(_)) => return Err(Error("this batch id exists in both stores".into())),
        (false, Some(e)) => e,
        _ => env,
    };
    let b = load(store, id)?;
    if !linked(store, &b) {
        return Err(Error(LIST_CHANGED.into()));
    }
    let mut summary = project(&b, env, other, ops::boot_ms(), writing(store, id)?);
    if !own {
        summary.can_continue = false;
    }
    Ok(summary)
}
