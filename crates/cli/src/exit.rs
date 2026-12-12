//! Exit codes and the failure type of the write commands (docs/cli.md). Old read-only commands keep 0 and 1.
use uni_core::model::{BatchStop, OpStatus};
use uni_core::{batch, helper, ops};

pub const DONE: i32 = 0;
pub const ERROR: i32 = 1;
/// Refused, nothing changed: a stale or foreign token file, a missing confirmation, a blocked row, a hidden program without `--hidden-ok`.
pub const REFUSED: i32 = 2;
/// Done, but needs attention: warnings, a partial result, a program still installed, a skipped item, data that cannot be kept.
pub const ATTENTION: i32 = 3;
pub const RESTART: i32 = 4;
pub const BUSY: i32 = 5;
/// Rights or account: the helper is needed, `--elevate` is unavailable or declined, SYSTEM or session 0.
pub const RIGHTS: i32 = 6;
/// The uninstaller is still running, or the wait was stopped.
pub const STILL_RUNNING: i32 = 7;
/// EX_USAGE: unknown command or flag, a bad `--select`.
pub const USAGE: i32 = 64;

/// A command that ends early: the code and the text for stderr.
#[derive(Debug, Clone, PartialEq)]
pub struct Fail {
    pub code: i32,
    pub msg: String,
}

pub type R<T> = Result<T, Fail>;

pub fn fail(code: i32, msg: impl Into<String>) -> Fail {
    Fail { code, msg: msg.into() }
}

pub fn usage(msg: impl Into<String>) -> Fail {
    fail(USAGE, msg)
}

pub fn refused(msg: impl Into<String>) -> Fail {
    fail(REFUSED, msg)
}

/// The code of a core refusal, by its fixed text (no new error type in the core for this).
pub fn from_text(msg: &str) -> Fail {
    let code = if msg == ops::OP_BUSY || msg == batch::RUNNING {
        BUSY
    } else if msg == helper::NEEDED || msg == ops::ELEVATED_USER_STORE {
        RIGHTS
    } else if msg == ops::PLAN_CHANGED
        || msg == ops::RESTORE_CHANGED
        || msg == ops::RESTORE_UNKNOWN
        || msg == ops::RESTORE_NONE
        || msg == batch::LIST_CHANGED
        || msg == batch::CHANGED
        || msg == batch::NOTHING
        || msg.starts_with(ops::RESTORE_NEEDS)
    {
        REFUSED
    } else {
        ERROR
    };
    fail(code, if msg == helper::NEEDED { format!("{msg}; add --elevate") } else { msg.to_string() })
}

impl From<uni_core::Error> for Fail {
    fn from(e: uni_core::Error) -> Fail {
        from_text(&e.0)
    }
}

/// The code of an operation's status. Exhaustive: a new status must be decided here (the table test below lists them all).
pub fn of_status(s: OpStatus) -> i32 {
    match s {
        OpStatus::AwaitingReview | OpStatus::Completed | OpStatus::Restored => DONE,
        OpStatus::CompletedWithWarnings | OpStatus::PartiallyCompleted | OpStatus::Failed | OpStatus::PartiallyRestored => ATTENTION,
        OpStatus::PendingReboot => RESTART,
        OpStatus::Running => STILL_RUNNING,
    }
}

/// The code of why a queue stopped. Exhaustive like `of_status`. A package whose data cannot be kept stops the queue before anything of it changed.
pub fn of_stop(s: &BatchStop) -> i32 {
    match s {
        BatchStop::User {} | BatchStop::StillRunning {} => STILL_RUNNING,
        BatchStop::Restart {} => RESTART,
        BatchStop::Failed { error } if error.starts_with(uni_core::ops::PKG_KEEP_FAILED) => ATTENTION,
        BatchStop::Failed { .. } | BatchStop::Interrupted {} => ERROR,
    }
}

/// The worse of two result codes: an error, then a run that is not over, then a restart, then attention, then done.
pub fn worst(a: i32, b: i32) -> i32 {
    let rank = |c: i32| match c {
        DONE => 0,
        ATTENTION => 1,
        RESTART => 2,
        STILL_RUNNING => 3,
        _ => 4,
    };
    if rank(b) > rank(a) { b } else { a }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_and_stop_has_a_code() {
        use OpStatus::*;
        let all = [Running, AwaitingReview, Completed, CompletedWithWarnings, PendingReboot, PartiallyCompleted, Failed, Restored, PartiallyRestored];
        let want = [7, 0, 0, 3, 4, 3, 3, 0, 3];
        for (s, w) in all.into_iter().zip(want) {
            assert_eq!(of_status(s), w, "{s:?}");
        }
        let stops = [
            (BatchStop::User {}, 7),
            (BatchStop::StillRunning {}, 7),
            (BatchStop::Restart {}, 4),
            (BatchStop::Failed { error: "x".into() }, 1),
            (BatchStop::Failed { error: format!("{}: the data folder is outside your profile", ops::PKG_KEEP_FAILED) }, 3),
            (BatchStop::Interrupted {}, 1),
        ];
        for (s, w) in stops {
            assert_eq!(of_stop(&s), w, "{s:?}");
        }
    }

    #[test]
    fn core_refusals_map_to_codes() {
        assert_eq!(from_text(ops::OP_BUSY).code, BUSY);
        assert_eq!(from_text(batch::RUNNING).code, BUSY);
        assert_eq!(from_text(helper::NEEDED).code, RIGHTS);
        assert_eq!(from_text(ops::ELEVATED_USER_STORE).code, RIGHTS);
        assert_eq!(from_text(ops::PLAN_CHANGED).code, REFUSED);
        assert_eq!(from_text(&format!("{}x.y", ops::RESTORE_NEEDS)).code, REFUSED);
        assert_eq!(from_text("something else").code, ERROR);
        assert_eq!((worst(0, 3), worst(3, 4), worst(4, 7), worst(7, 1), worst(1, 0)), (3, 4, 7, 1, 1));
    }
}
