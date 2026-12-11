//! The run of a program's command without windows (roadmap 3e, docs/quiet.md). A child module of `ops`: `ops::quiet_command` is the only source of
//! a quiet command line, and `run_quiet` the only place that starts one. Nothing here asks for rights: the uninstaller's own manifest (or msiexec's
//! `/qb-!` prompt) does, as in every other run.
use super::*;
use crate::native::{run_command, wait_msi_idle};
use crate::quiet::msi_args;

pub const QUIET_CHANGED: &str = "the command without windows changed after it was shown; look at it again";
/// Prefix of the answer when a program of the folder runs (`QUIET_RUNNING:a.exe, b.exe`); the UI maps it, like `PKG_RUNNING`.
pub const QUIET_RUNNING: &str = "QUIET_RUNNING";

/// The program and the parameters of a quiet run, from the stored `Launch` only. A Windows Installer command is rebuilt here (system `msiexec.exe`,
/// the product code only when it is exactly one GUID) and must equal what was stored and shown; no part of it comes from manifest text. Other kinds
/// run `launch.exe` with the stored args: the trust `launch.args` has today (no run gains rights from it, the verb stays `open`). A missing command,
/// or a kind or source written by a later build, is `QUIET_CHANGED`.
pub fn quiet_command(env: &Env, launch: &Launch) -> Result<(PathBuf, String)> {
    let changed = || Error(QUIET_CHANGED.into());
    let q = launch.quiet.as_ref().filter(|q| q.from != QuietFrom::Unknown).ok_or_else(changed)?;
    if launch.kind == Some(InstallerKind::Unknown) || launch.exe.as_os_str().is_empty() {
        return Err(changed());
    }
    if launch.kind == Some(InstallerKind::Msi) {
        let g = launch.msi_product.as_deref().filter(|g| crate::command::find_guid(g).as_deref() == Some(*g)).ok_or_else(changed)?;
        let args = msi_args(g);
        return if args == q.args { Ok((env.folders.system_dir.join("msiexec.exe"), args)) } else { Err(changed()) };
    }
    Ok((launch.exe.clone(), q.args.clone()))
}

/// Whether the command the dialog showed is the one this operation stored (checked after `begin`, before anything runs).
pub fn quiet_shown(op: &Operation, shown: &str) -> Result<()> {
    let ok = op.launch.kind != Some(InstallerKind::Unknown) && op.launch.quiet.as_ref().is_some_and(|q| q.from != QuietFrom::Unknown && q.args == shown);
    if ok { Ok(()) } else { Err(Error(QUIET_CHANGED.into())) }
}

/// The folder whose running programs stop a quiet run: the program's own confirmed folder, else the uninstaller's folder unless that is shared (the
/// Windows folder, a `Package Cache`). Never a folder `scan::dir_problem` rejects (Program Files itself, a drive root).
fn quiet_folder(env: &Env, app: &InstalledApp, launch: &Launch) -> Option<PathBuf> {
    let own = crate::scan::own_folder(env, app);
    let dir = own.or_else(|| {
        let d = launch.exe.parent()?;
        let shared = paths::same_or_inside(d, &env.folders.windows_dir) || d.components().any(|c| c.as_os_str().eq_ignore_ascii_case("Package Cache"));
        (!shared).then(|| d.to_path_buf())
    })?;
    crate::scan::dir_problem(env, &dir, &Default::default()).is_none().then_some(dir)
}

/// The image names of the running programs inside the program's folder; empty when none runs or the folder is not known.
pub fn quiet_running(env: &Env, app: &InstalledApp, launch: &Launch) -> Vec<String> {
    quiet_folder(env, app, launch).map(|d| crate::native::images_inside(&d)).unwrap_or_default()
}

/// `quiet_running` for a listed program (the dialog's re-check and the queue's look before `begin`).
pub fn quiet_running_for(env: &Env, app_id: &str) -> Result<Vec<String>> {
    let d = describe(env, app_id)?;
    Ok(d.launch.map(|l| quiet_running(env, &d.app, &l)).unwrap_or_default())
}

/// The error of a run that was not started because a program of the folder runs.
pub fn running_error(names: &[String]) -> Error {
    Error(format!("{QUIET_RUNNING}:{}", names.join(", ")))
}

/// Resolves the quiet command, refuses while a program of the folder runs, waits for Windows Installer when the command is its own, and starts it.
/// Every refusal happens before anything starts, so the caller records no run.
pub(super) fn run_quiet(env: &Env, app: &InstalledApp, launch: &Launch, opts: &RunOptions) -> Result<NativeRun> {
    let (exe, args) = quiet_command(env, launch)?;
    let names = quiet_running(env, app, launch);
    if !names.is_empty() {
        return Err(running_error(&names));
    }
    if launch.kind == Some(InstallerKind::Msi) && !wait_msi_idle(&opts.stop) && opts.stop.load(std::sync::atomic::Ordering::Relaxed) {
        // "do not wait" pressed while another Windows Installer run goes on: nothing was started
        let now = now_ms();
        return Ok(NativeRun { started_ms: now, ended_ms: now, stopped_by_user: true, quiet: true, ..Default::default() });
    }
    let mut run = run_command(launch, &exe, &args, opts);
    run.quiet = true;
    Ok(run)
}
