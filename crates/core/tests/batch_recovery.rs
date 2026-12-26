#![allow(clippy::disallowed_methods)]
mod common;
use common::Fixture;
use std::fs;
use std::sync::atomic::AtomicBool;
use uni_core::batch::{self, Reason, State};
use uni_core::model::*;
use uni_core::{Error, now_ms, ops, registry, store};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";
const SUITE: &str = "HKCU64:SandboxSuite";
const SHARED: &str = "HKCU64:SandboxSharedTool";
const ORPHAN: &str = "HKCU64:SandboxOrphan";

fn interrupted(f: &Fixture) -> Batch {
    let ids = [NOTES, SHARED, SUITE, ORPHAN].map(String::from);
    let entries = batch::prepare(&f.env, &ids, false);
    let mut b = batch::create(&f.env, &entries, false, false).unwrap();
    let mut op = ops::begin(&f.env, NOTES, false).unwrap();
    assert!(op.plan.is_none());
    let run = NativeRun {
        started_ms: now_ms(),
        ended_ms: now_ms(),
        exit_code: Some(0),
        ..Default::default()
    };
    op.entry_after = Some(EntryState::Present);
    op.status = OpStatus::PartiallyCompleted;
    op.native = Some(run.clone());
    ops::save(&f.env, &op).unwrap();
    b.items[0].op_id = Some(op.id);
    b.items[0].status = Some(op.status);
    b.items[0].run = Some(BatchRun::from(&run));
    b.items[1].skipped = Some(batch::CHANGED.into());
    batch::save(&f.env, &b).unwrap();
    b
}

fn report(f: &Fixture, b: &Batch) -> batch::Summary {
    batch::summary(&f.env, &store::other_reader(&f.env), &b.id).unwrap()
}

#[test]
fn the_read_only_summary_preserves_partial_outcomes_and_never_rescans() {
    let f = Fixture::new();
    let b = interrupted(&f);
    let s = report(&f, &b);
    assert_eq!(s.reason, Reason::Interrupted);
    assert_eq!(s.version, 1);
    assert_eq!(s.items[0].status, Some(OpStatus::PartiallyCompleted));
    assert_eq!(s.items[0].state, State::Completed);
    assert_eq!(s.items[0].reason, Reason::StillInstalled);
    assert_eq!(s.items[1].state, State::Skipped);
    assert_eq!(s.items[1].reason, Reason::Changed);
    assert!(s.items[2..].iter().all(|i| i.state == State::NotStarted));
    assert!(s.can_continue);
    let json = serde_json::to_string(&s).unwrap();
    assert!(
        !json.contains("launch") && !json.contains("UninstallString") && !json.contains("identity")
    );
    let other = store::other_reader(&f.env);
    let op_id = b.items[0].op_id.as_deref().unwrap();
    let op = batch::operation(&f.env, &other, &b.id, op_id).unwrap().0;
    assert!(op.plan.is_none() && op.items.is_empty());
    assert_eq!(batch::load(&f.env, &b.id).unwrap(), b);
    assert!(batch::operation(&f.env, &other, &b.id, "op-99").is_err());
    let mut different = op;
    different.app.display_version = Some("new".into());
    ops::save(&f.env, &different).unwrap();
    assert!(batch::operation(&f.env, &other, &b.id, op_id).is_err());
    assert!(!report(&f, &b).can_continue);
}

#[test]
fn continuing_requires_exactly_the_remaining_ids_and_a_single_fresh_confirmation() {
    let f = Fixture::new();
    let b = interrupted(&f);
    let other = store::other_reader(&f.env);
    let prepare = |ids: &[String]| batch::prepare_remaining(&f.env, &other, &b.id, ids, false);
    for ids in [
        vec![NOTES, SUITE],
        vec![SHARED, ORPHAN],
        vec![ORPHAN],
        vec![ORPHAN, SUITE, SUITE],
    ] {
        assert!(prepare(&ids.into_iter().map(String::from).collect::<Vec<_>>()).is_err());
    }
    let ids = [ORPHAN, SUITE].map(String::from);
    drop(prepare(&ids).unwrap()); // Cancel before confirming.
    assert_eq!(batch::load(&f.env, &b.id).unwrap(), b);
    let (a, ea) = prepare(&ids).unwrap();
    let (stale, eb) = prepare(&ids).unwrap();
    let child = batch::continue_from(&f.env, &other, a, &ea, false, false).unwrap();
    assert_eq!(child.resume_of.as_ref(), Some(&b.id));
    assert_eq!(
        child.items.iter().map(|i| &i.app_id).collect::<Vec<_>>(),
        ids.iter().collect::<Vec<_>>()
    );
    assert!(batch::continue_from(&f.env, &other, stale, &eb, false, false).is_err());
    assert!(prepare(&ids).is_err());
    assert!(!report(&f, &b).can_continue);
    assert_eq!(
        batch::interrupted(&f.env).unwrap(),
        std::slice::from_ref(&child)
    );
    assert_eq!(ops::history(&f.env).unwrap().len(), 1);
    let mut child = child;
    let flag = AtomicBool::new(false);
    let mut begun = Vec::new();
    batch::run(
        &f.env,
        &mut child,
        &flag,
        &flag,
        |i| {
            begun.push(i.app_id.clone());
            Err(Error("fixture refusal".into()))
        },
        |_, _| panic!("no native call"),
        |_, _| {},
    )
    .unwrap();
    assert_eq!(begun, ids);
    assert!(batch::interrupted(&f.env).unwrap().is_empty());
}

#[test]
fn a_new_version_or_dismissal_between_confirmation_and_start_revokes_the_preview() {
    let f = Fixture::new();
    let b = interrupted(&f);
    let other = store::other_reader(&f.env);
    let ids = [SUITE, ORPHAN].map(String::from);
    let (source, entries) = batch::prepare_remaining(&f.env, &other, &b.id, &ids, false).unwrap();
    let key = registry::create(
        &f.env.uninstall_roots[0].child("SandboxSuite"),
        KEY_ALL_ACCESS,
    )
    .unwrap();
    registry::set_string(&key, "DisplayVersion", "replacement", false).unwrap();
    assert!(batch::continue_from(&f.env, &other, source, &entries, false, false).is_err());
    assert!(batch::prepare_remaining(&f.env, &other, &b.id, &ids, false).is_err());
    assert_eq!(batch::load(&f.env, &b.id).unwrap(), b);
    let b = interrupted(&f);
    let (source, entries) = batch::prepare_remaining(&f.env, &other, &b.id, &ids, false).unwrap();
    batch::close(&f.env, &b.id).unwrap();
    assert!(batch::continue_from(&f.env, &other, source, &entries, false, false).is_err());
    assert_eq!(report(&f, &b).reason, Reason::Dismissed);
}

#[test]
fn lost_helper_and_missing_process_evidence_require_resolution_before_continuing() {
    let f = Fixture::new();
    let mut b = interrupted(&f);
    let mut op = ops::load(&f.env, b.items[0].op_id.as_ref().unwrap()).unwrap();
    b.items[0].run = None;
    b.items[0].status = None;
    b.items[1].skipped = None;
    b.stopped = Some(BatchStop::Failed {
        error: "helper connection lost".into(),
    });
    b.ended_ms = Some(now_ms());
    op.native = None;
    op.status = OpStatus::Running;
    ops::save(&f.env, &op).unwrap();
    batch::save(&f.env, &b).unwrap();
    let s = report(&f, &b);
    assert_eq!(
        (s.items[0].state, s.items[0].reason),
        (State::Uncertain, Reason::HelperLost)
    );
    assert!(!s.can_continue && !s.items[0].can_open);
    let ids = [SHARED, SUITE, ORPHAN].map(String::from);
    assert!(
        batch::prepare_remaining(&f.env, &store::other_reader(&f.env), &b.id, &ids, false).is_err()
    );
    op.native = Some(NativeRun {
        timed_out: true,
        ended_ms: now_ms(),
        ..Default::default()
    });
    ops::save(&f.env, &op).unwrap();
    assert!(!report(&f, &b).can_continue);
    op.native.as_mut().unwrap().processes = vec![ProcInfo {
        pid: 0,
        image: "unknown".into(),
        created: 0,
        exit_code: None,
    }];
    ops::save(&f.env, &op).unwrap();
    assert!(!report(&f, &b).can_continue);
    // A later matching journal proves that the helper completed. Only untouched rows are eligible.
    op.native = Some(NativeRun {
        ended_ms: now_ms(),
        exit_code: Some(0),
        ..Default::default()
    });
    op.status = OpStatus::AwaitingReview;
    ops::save(&f.env, &op).unwrap();
    assert!(report(&f, &b).can_continue);
    assert!(
        batch::prepare_remaining(&f.env, &store::other_reader(&f.env), &b.id, &ids, false).is_ok()
    );
}

#[test]
fn a_timed_out_process_blocks_the_suffix_until_its_identity_is_gone() {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut start = FILETIME::default();
    let (mut exit, mut kernel, mut user) = Default::default();
    // SAFETY: query this fixture's own process and four live FILETIME buffers.
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut start,
            &mut exit,
            &mut kernel,
            &mut user,
        )
        .unwrap()
    };
    let created = (u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime);
    let f = Fixture::new();
    let mut b = interrupted(&f);
    let mut op = ops::load(&f.env, b.items[0].op_id.as_ref().unwrap()).unwrap();
    let run = op.native.as_mut().unwrap();
    run.timed_out = true;
    run.exit_code = None;
    run.processes = vec![ProcInfo {
        created,
        pid: std::process::id(),
        image: "test.exe".into(),
        exit_code: None,
    }];
    b.items[0].run = Some(BatchRun::from(&*run));
    b.stopped = Some(BatchStop::StillRunning {});
    b.ended_ms = Some(now_ms());
    op.status = OpStatus::Running;
    ops::save(&f.env, &op).unwrap();
    batch::save(&f.env, &b).unwrap();
    let s = report(&f, &b);
    assert_eq!(
        (s.items[0].state, s.items[0].reason),
        (State::Running, Reason::TimedOut)
    );
    assert!(!s.can_continue && !s.items[0].can_open);
    let ids = [SUITE, ORPHAN].map(String::from);
    let other = store::other_reader(&f.env);
    assert!(batch::operation(&f.env, &other, &b.id, &op.id).is_err());
    assert!(batch::prepare_remaining(&f.env, &other, &b.id, &ids, false).is_err());
    op.native.as_mut().unwrap().processes[0].created -= 1;
    ops::save(&f.env, &op).unwrap();
    let done = report(&f, &b);
    assert_eq!(
        (done.items[0].state, done.items[0].reason),
        (State::Stopped, Reason::WaitEnded)
    );
    assert_eq!(done.reason, Reason::WaitEnded);
    assert!(done.can_continue);
    assert!(batch::prepare_remaining(&f.env, &other, &b.id, &ids, false).is_ok());
    // An unsupported receipt or a forged "never launched" must not bypass live evidence.
    for wrong in [BatchWait::NotLaunched, BatchWait::Unknown] {
        b.items[0].run.as_mut().unwrap().wait = wrong;
        batch::save(&f.env, &b).unwrap();
        let invalid = report(&f, &b);
        assert_eq!(invalid.items[0].reason, Reason::InvalidRecord);
        assert!(!invalid.can_continue);
    }
}

#[test]
fn a_restart_must_actually_happen_and_a_previous_exit_code_is_kept() {
    let f = Fixture::new();
    let mut b = interrupted(&f);
    let mut op = ops::load(&f.env, b.items[0].op_id.as_ref().unwrap()).unwrap();
    b.stopped = Some(BatchStop::Restart {});
    op.native.as_mut().unwrap().exit_code = Some(1641);
    let persist = |b: &mut Batch, op: &Operation| {
        b.items[0].run = op.native.as_ref().map(BatchRun::from);
        ops::save(&f.env, op).unwrap();
        batch::save(&f.env, b).unwrap();
    };
    persist(&mut b, &op);
    assert!(!report(&f, &b).can_continue);
    b.created_ms = ops::boot_ms() - 10_000;
    op.native.as_mut().unwrap().ended_ms = b.created_ms + 1_000;
    persist(&mut b, &op);
    assert!(report(&f, &b).can_continue);
    assert_eq!(report(&f, &b).reason, Reason::RestartObserved);
    assert!(
        report(&f, &b).items[0]
            .run
            .as_ref()
            .unwrap()
            .reboot_required
    );
}

#[test]
fn a_skip_cannot_hide_a_recorded_dispatch_or_a_missing_operation() {
    let f = Fixture::new();
    let mut b = interrupted(&f);
    let mut op = ops::load(&f.env, b.items[0].op_id.as_ref().unwrap()).unwrap();
    b.items[0].status = None;
    b.items[0].run = None;
    b.items[0].skipped = Some(batch::CHANGED.into());
    batch::save(&f.env, &b).unwrap();
    let other = store::other_reader(&f.env);
    let ids = [SUITE, ORPHAN].map(String::from);
    let blocked = || {
        let s = report(&f, &b);
        assert_eq!(s.items[0].state, State::Uncertain);
        assert!(!s.can_continue && !s.items[0].can_open);
        assert!(batch::prepare_remaining(&f.env, &other, &b.id, &ids, false).is_err());
    };
    blocked();
    op.status = OpStatus::Running;
    op.native = None;
    op.removal_started = Some(now_ms());
    ops::save(&f.env, &op).unwrap();
    blocked();
    op.removal_started = None;
    ops::save(&f.env, &op).unwrap();
    // A real skip after begin has a journal with no dispatch, so the suffix remains usable.
    assert_eq!(report(&f, &b).items[0].state, State::Skipped);
    assert!(batch::prepare_remaining(&f.env, &other, &b.id, &ids, false).is_ok());
    // A skip cannot stand in for proof that an interrupted wait ended.
    b.stopped = Some(BatchStop::StillRunning {});
    batch::save(&f.env, &b).unwrap();
    assert_eq!(report(&f, &b).reason, Reason::InvalidRecord);
    assert!(!report(&f, &b).can_continue);
    b.stopped = None;
    b.items[0].op_id = Some("op-99".into());
    batch::save(&f.env, &b).unwrap();
    assert!(!report(&f, &b).can_continue);
}

#[test]
fn a_corrupt_or_unlinked_record_never_supplies_a_continuation() {
    let f = Fixture::new();
    let mut b = interrupted(&f);
    let receipt = b.items[0].run.clone();
    b.items[0].run.as_mut().unwrap().wait = BatchWait::TimedOut;
    batch::save(&f.env, &b).unwrap();
    assert!(!report(&f, &b).can_continue);
    b.items[0].run = receipt;
    b.items[2].status = Some(OpStatus::Failed);
    batch::save(&f.env, &b).unwrap();
    assert!(!report(&f, &b).can_continue);
    b.items[2].status = None;
    b.items[3].app_id = NOTES.into();
    batch::save(&f.env, &b).unwrap();
    assert!(!report(&f, &b).can_continue);
    b.resume_of = Some("b-1".into());
    batch::save(&f.env, &b).unwrap();
    assert!(batch::interrupted(&f.env).unwrap().is_empty());
    assert!(batch::summary(&f.env, &store::other_reader(&f.env), &b.id).is_err());
    let path = f
        .env
        .data_dir
        .join("batches")
        .join(format!("{}.json", b.id));
    fs::hard_link(path, f.env.data_dir.join("linked-batch.json")).unwrap();
    assert!(batch::load(&f.env, &b.id).is_err());
}
