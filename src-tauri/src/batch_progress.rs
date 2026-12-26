//! Live feedback for a single confirmed list. Send a completed row once, never a copy of the
//! entire queue on each step. Process images and window observations do not enter the record.
use super::{lock, read_job::Key};
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use uni_core::model::{Batch, BatchItem, Operation, ProcInfo};
use uni_core::native::{NativeWait, RunOptions};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Advance<'a> {
    read: Key,
    current: usize,
    previous: Option<&'a BatchItem>,
}

pub fn advance(app: &AppHandle, read: Key, batch: &Batch, current: Option<usize>) {
    if let Some(current) = current {
        let previous = current.checked_sub(1).map(|i| &batch.items[i]);
        let _ = app.emit(
            "batch-progress",
            Advance {
                read,
                current,
                previous,
            },
        );
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Preparing,
    WindowsInstaller,
    Winget,
    Starting,
    Package,
    Launcher,
    Processes,
    Window,
    Recording,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status<'a> {
    read: Key,
    app_id: &'a str,
    phase: Phase,
    images: Vec<&'a str>,
    percent: Option<u32>,
}

#[derive(Clone)]
pub struct Reporter {
    app: AppHandle,
    read: Key,
    id: String,
}

#[derive(Default)]
struct LastPoll {
    when: Option<Instant>,
    processes: Vec<ProcInfo>,
    visible: bool,
}

impl LastPoll {
    /// Keep a quiet tree off the renderer's event loop. Check a new process immediately.
    fn change(
        &mut self,
        now: Instant,
        processes: &[ProcInfo],
        observe: impl FnOnce(&[ProcInfo]) -> bool,
    ) -> Option<Phase> {
        let changed = self.processes != processes;
        if !changed
            && self
                .when
                .is_some_and(|t| now.duration_since(t) < Duration::from_millis(600))
        {
            return None;
        }
        let visible = !processes.is_empty() && observe(processes);
        self.when = Some(now);
        if !changed && visible == self.visible {
            return None;
        }
        if changed {
            self.processes = processes.to_vec();
        }
        self.visible = visible;
        Some(if visible {
            Phase::Window
        } else if processes.is_empty() {
            Phase::Recording
        } else {
            Phase::Processes
        })
    }
}

impl Reporter {
    pub fn new(app: &AppHandle, read: Key, it: &BatchItem) -> Self {
        Self {
            app: app.clone(),
            read,
            id: it.app_id.clone(),
        }
    }

    fn send(&self, phase: Phase, processes: &[ProcInfo], percent: Option<u32>) {
        let images = processes.iter().map(|p| p.image.as_str()).collect();
        let _ = self.app.emit(
            "batch-wait",
            Status {
                read: self.read,
                app_id: &self.id,
                phase,
                images,
                percent,
            },
        );
    }

    pub fn phase(&self, phase: Phase) {
        self.send(phase, &[], None);
    }

    pub fn watch(&self, opts: &mut RunOptions, op: &Operation) {
        let reporter = self.clone();
        opts.on_wait = Some(Box::new(move |wait| {
            reporter.phase(match wait {
                NativeWait::Starting => Phase::Starting,
                NativeWait::WindowsInstaller => Phase::WindowsInstaller,
                NativeWait::Winget => Phase::Winget,
                NativeWait::Launcher => Phase::Launcher,
            })
        }));
        opts.on_poll = None;
        opts.on_progress = None;
        let reporter = self.clone();
        if uni_core::ops::is_package_op(op) {
            self.phase(Phase::Package);
            opts.on_progress = Some(Box::new(move |p| {
                reporter.send(Phase::Package, &[], Some(p.min(100)))
            }));
        } else if op.launch.launcher.is_none() {
            let last = Mutex::new(LastPoll::default());
            opts.on_poll = Some(Box::new(move |ps| {
                let phase =
                    lock(&last).change(Instant::now(), ps, uni_core::finder::tracked_window);
                if let Some(phase) = phase {
                    reporter.send(phase, ps, None);
                }
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_observed_changes_are_sent_and_new_processes_are_checked_immediately() {
        let mut last = LastPoll::default();
        let t = Instant::now();
        let mut ps = [ProcInfo {
            pid: 3,
            image: "fixture".into(),
            created: 1,
            exit_code: None,
        }];
        assert!(matches!(
            last.change(t, &ps, |_| false),
            Some(Phase::Processes)
        ));
        assert!(last.change(t, &ps, |_| panic!("throttled")).is_none());
        ps[0].created = 2;
        assert!(matches!(last.change(t, &ps, |_| true), Some(Phase::Window)));
        assert!(
            last.change(t + Duration::from_secs(1), &ps, |_| true)
                .is_none()
        );
        assert!(matches!(
            last.change(t + Duration::from_secs(2), &ps, |_| false),
            Some(Phase::Processes)
        ));
        assert!(matches!(
            last.change(t + Duration::from_secs(2), &[], |_| panic!("no pids")),
            Some(Phase::Recording)
        ));
    }
}
