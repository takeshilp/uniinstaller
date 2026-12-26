//! The run of a package manager's command (roadmap 3i, docs/package-managers.md). A child module of `ops`: `manager::command` is the only source of the
//! command and `run_manager` the only place that starts one. The tools run in the GUI process only; nothing here asks for rights.
use super::*;
use crate::manager::{self, MANAGER_CHANGED, RunCtx};
use crate::native::{CaptureMode, images_inside, run_tool};
use std::time::{Duration, Instant};

/// Whether this launch is a manager-only command (`exe`, `args` and `raw` are the manager's): a Scoop or Chocolatey program without an Uninstall entry, or
/// a winget portable package whose entry names `winget` itself.
pub fn is_manager_launch(l: &Launch) -> bool {
    l.manager.as_ref().is_some_and(|m| m.only)
}

/// The image names of the running programs inside the folders a manager run removes: the program's own folder (the mapped row's, `apps\<name>`,
/// `InstallLocation`) and, for Chocolatey, `lib\<id>`. Same check as the quiet run's (`quiet_running`), before every manager route.
pub fn manager_running(env: &Env, app: Option<&InstalledApp>, launch: &Launch, run: &ManagerRun) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(a) = app {
        names.extend(quiet_run::quiet_running(env, a, launch));
    }
    let own = app.and_then(|a| manager::run_folder(run, a)).or_else(|| match run.kind {
        ManagerKind::Scoop => Some(run.root.join("apps").join(&run.id)),
        _ => None,
    });
    for d in own.into_iter().chain((run.kind == ManagerKind::Chocolatey).then(|| run.root.join("lib").join(&run.id))) {
        names.extend(images_inside(&d));
    }
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names
}

/// Checks, then starts the manager's command: may it run here, is it the command that was bound and shown, does a program of the folder run, is Windows
/// Installer free (Chocolatey). Every refusal happens before anything starts, so the caller records no run.
pub(super) fn run_manager(env: &Env, app: Option<&InstalledApp>, launch: &Launch, opts: &RunOptions) -> Result<NativeRun> {
    let run = launch.manager.as_ref().ok_or_else(|| Error(MANAGER_CHANGED.into()))?;
    manager::can_run(env, run, RunCtx::of(env))?;
    let cmd = manager::command(env, run)?;
    // what is started is what the launch stored and the dialog showed
    if cmd.display != run.display || (run.only && (cmd.exe != launch.exe || cmd.args_line() != launch.args)) {
        return Err(Error(MANAGER_CHANGED.into()));
    }
    let names = manager_running(env, app, launch, run);
    if !names.is_empty() {
        return Err(quiet_run::running_error(&names));
    }
    if run.kind == ManagerKind::Winget {
        // a winget read holds winget's databases: wait for it to end, a bounded time
        let t = Instant::now();
        let mut notified = false;
        while manager::winget::reading() {
            if !notified {
                opts.waiting(crate::native::NativeWait::Winget);
                notified = true;
            }
            if opts.stop.load(std::sync::atomic::Ordering::Relaxed) {
                return Ok(crate::native::cancelled(true));
            }
            if t.elapsed() > Duration::from_secs(60) {
                return Err(Error(manager::UPGRADE_BUSY.into()));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    if run.kind == ManagerKind::Chocolatey && !opts.wait_for_msi() && opts.stop.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(crate::native::cancelled(true));
    }
    let mut r = run_tool(&cmd, opts, CaptureMode::HeadTail { each: 32 * 1024 });
    if let Some(t) = r.tool.as_mut() {
        t.kind = Some(run.kind);
    }
    r.quiet = true;
    Ok(r)
}
