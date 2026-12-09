//! Runs the program's own uninstaller and waits for its whole process tree.
//! `ShellExecuteExW` handles UAC for `requireAdministrator` uninstallers; descendants are found by Toolhelp polling.
//! Every process handle stays open until the end, so PIDs cannot be reused. Nothing is ever terminated.
// shortcut: Toolhelp polling every 150 ms can miss a grandchild that is spawned and orphaned within one interval,
// upgrade to a job object in the elevated helper (stage 2).
// shortcut: on timeout or "stop waiting" nothing is killed, and scanning is allowed once the uninstall entry is gone
// even if recorded processes still run (the UI warns); a batch queue stops there instead of starting the next uninstaller (batch.rs).
// Upgrade: a job object in the helper.
use crate::model::{Launch, NativeRun, ProcInfo};
use crate::now_ms;
use crate::shortcuts::ComGuard;
use crate::wide;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::{PCWSTR, w};

pub type PollCallback = Box<dyn Fn(&[ProcInfo]) + Send + Sync>;

pub struct RunOptions {
    pub timeout: Duration,
    pub poll: Duration,
    pub show_window: bool,
    /// Set by the UI: stop waiting, kill nothing.
    pub stop: Arc<AtomicBool>,
    /// Called after every poll with the live tracked processes.
    pub on_poll: Option<PollCallback>,
    /// A package removal keeps the app's data (moves its data folder into the backup first, docs/store-apps.md, D5); other operations ignore it.
    pub keep_data: bool,
    /// Called with the percent Windows reports while a package is removed.
    pub on_progress: Option<ProgressCallback>,
    /// Called once the kept data folder is in the backup, before anything else happens (lab and tests: a crash or a race at that exact point).
    pub after_keep: Option<Box<dyn Fn() + Send + Sync>>,
}

pub type ProgressCallback = Box<dyn Fn(u32) + Send + Sync>;

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions { timeout: Duration::from_secs(60 * 60), poll: Duration::from_millis(150), show_window: true, stop: Arc::new(AtomicBool::new(false)), on_poll: None, keep_data: true, on_progress: None, after_keep: None }
    }
}

pub fn reboot_required(code: Option<u32>) -> bool {
    matches!(code, Some(3010) | Some(1641))
}

struct Tracked {
    pid: u32,
    handle: HANDLE,
    created: u64,
    exited: Option<u64>,
    exit_code: Option<u32>,
    image: String,
}

impl Drop for Tracked {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by us and is closed exactly once.
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

pub(crate) fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

fn times(h: HANDLE) -> Option<(u64, u64)> {
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: valid handle and out-pointers.
    unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).ok()? };
    Some((ft(c), ft(e)))
}

fn is_signaled(h: HANDLE) -> bool {
    // SAFETY: valid handle.
    unsafe { WaitForSingleObject(h, 0) == WAIT_OBJECT_0 }
}

fn track(pid: u32, handle: HANDLE, image: String) -> Option<Tracked> {
    let Some((created, _)) = times(handle) else {
        // SAFETY: we own this handle.
        unsafe {
            let _ = CloseHandle(handle);
        }
        return None;
    };
    Some(Tracked { pid, handle, created, exited: None, exit_code: None, image })
}

fn mark_exits(t: &mut [Tracked]) {
    for p in t.iter_mut().filter(|p| p.exited.is_none()) {
        if is_signaled(p.handle) {
            let mut code = 0u32;
            // SAFETY: valid handle and out-pointer.
            if unsafe { GetExitCodeProcess(p.handle, &mut code) }.is_ok() {
                p.exit_code = Some(code);
            }
            p.exited = times(p.handle).map(|x| x.1).or(Some(u64::MAX));
        }
    }
}

/// Every running process as (pid, parent pid, image name), from one Toolhelp snapshot; empty if the snapshot fails.
pub(crate) fn processes() -> Vec<(u32, u32, String)> {
    let mut found = Vec::new();
    // SAFETY: Toolhelp snapshot walk with a properly sized entry; the snapshot handle is closed.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            found.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    found
}

/// Whether another process runs this program's exe (a second window, a helper, a window started as administrator): true also when the
/// snapshot does not list `own_pid` (it failed or is wrong: when in doubt, say yes).
// shortcut: other instances are found by image name, so a renamed copy of the exe is not seen, and one started during the sweep races as
// before (OP_LOCK is per process); upgrade: a named mutex or a lock file shared by every instance and the helper.
pub(crate) fn other_instance(procs: &[(u32, u32, String)], own_pid: u32, own_exe: &str) -> bool {
    !procs.iter().any(|p| p.0 == own_pid) || procs.iter().any(|p| p.0 != own_pid && p.2.eq_ignore_ascii_case(own_exe))
}

/// `other_instance` for this process, from one Toolhelp snapshot; true when this exe's name cannot be read.
pub fn other_instance_running() -> bool {
    let name = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
    name.is_none_or(|n| other_instance(&processes(), std::process::id(), &n))
}

/// Adds processes whose parent is tracked and which were created after it (and, if the parent already exited,
/// before it exited). Returns whether anything new was added.
fn add_descendants(t: &mut Vec<Tracked>) -> bool {
    let mut added = false;
    for (pid, ppid, image) in processes() {
        if t.iter().any(|p| p.pid == pid) {
            continue;
        }
        let Some(parent) = t.iter().find(|p| p.pid == ppid) else { continue };
        let (pcreated, pexited) = (parent.created, parent.exited);
        // SAFETY: opens a process for synchronisation and limited queries; works on elevated children too.
        let Ok(h) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { continue };
        let Some(child) = track(pid, h, image) else { continue };
        let ok = child.created >= pcreated && pexited.is_none_or(|x| child.created <= x);
        if ok {
            t.push(child);
            added = true;
        }
    }
    added
}

fn info<'a>(t: impl Iterator<Item = &'a Tracked>) -> Vec<ProcInfo> {
    t.map(|p| ProcInfo { pid: p.pid, image: p.image.clone(), created: p.created, exit_code: p.exit_code }).collect()
}

pub fn run_uninstaller(launch: &Launch, opts: &RunOptions) -> NativeRun {
    let mut run = NativeRun { started_ms: now_ms(), ..Default::default() };
    // A launcher game: the launcher's own process asks the launcher to remove it and exits, or becomes the launcher and never exits; neither says
    // anything about the game, so the wait is on the launcher's files (docs/launchers.md, D3 and D4).
    let launcher = crate::launcher::steam_id(launch);
    if launcher.is_some() && crate::launcher::start_refused(crate::elevation::is_elevated(), processes().iter().any(|p| p.2.eq_ignore_ascii_case("steam.exe"))) {
        run.launch_error = Some(crate::launcher::STEAM_START_FIRST.to_string());
        run.ended_ms = now_ms();
        return run;
    }
    let _com = ComGuard::new();
    let file = wide(launch.exe.as_os_str());
    let params = wide(std::ffi::OsStr::new(&launch.args));
    let dir = launch.exe.parent().map(|p| wide(p.as_os_str()));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: if launch.args.is_empty() { PCWSTR::null() } else { PCWSTR(params.as_ptr()) },
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: if opts.show_window { SW_SHOWNORMAL.0 } else { SW_HIDE.0 },
        ..Default::default()
    };
    // SAFETY: all string buffers outlive the call.
    if let Err(e) = unsafe { ShellExecuteExW(&mut sei) } {
        run.launch_error = Some(if (e.code().0 as u32 & 0xFFFF) == 1223 { "cancelled at UAC prompt".to_string() } else { e.message() });
        run.ended_ms = now_ms();
        return run;
    }
    if launcher.is_some() {
        // The handle is not tracked: its exit code and its descendants mean nothing here (no processes, no exit code, no restart).
        if !sei.hProcess.is_invalid() {
            // SAFETY: the handle came from ShellExecuteExW and is closed once.
            unsafe {
                let _ = CloseHandle(sei.hProcess);
            }
        }
        return wait_for_launcher(launch, opts, run);
    }
    if sei.hProcess.is_invalid() {
        run.launch_error = Some("no process handle".into());
        run.ended_ms = now_ms();
        return run;
    }
    // SAFETY: a valid process handle returned by ShellExecuteExW.
    let pid = unsafe { GetProcessId(sei.hProcess) };
    let image = launch.exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let Some(root) = track(pid, sei.hProcess, image) else {
        run.launch_error = Some("cannot query the process".into());
        run.ended_ms = now_ms();
        return run;
    };
    let mut tracked = vec![root];
    let start = Instant::now();
    loop {
        mark_exits(&mut tracked);
        add_descendants(&mut tracked);
        mark_exits(&mut tracked);
        if let Some(cb) = &opts.on_poll {
            let live = info(tracked.iter().filter(|p| p.exited.is_none()));
            cb(&live);
        }
        if tracked.iter().all(|p| p.exited.is_some()) {
            // A final look: NSIS-style launchers start the real uninstaller and exit.
            if !add_descendants(&mut tracked) {
                break;
            }
            continue;
        }
        if opts.stop.load(Ordering::Relaxed) {
            run.stopped_by_user = true;
            break;
        }
        if start.elapsed() >= opts.timeout {
            run.timed_out = true;
            break;
        }
        std::thread::sleep(opts.poll);
    }
    run.exit_code = tracked[0].exit_code;
    run.reboot_required = reboot_required(run.exit_code);
    run.processes = info(tracked.iter());
    run.ended_ms = now_ms();
    run
}

/// The wait of a launcher game: poll the launcher's state until the game is gone and its folder has settled (`launcher::Settle`), the user stops
/// waiting, or the timeout. Nothing is ever killed.
// shortcut: a cancel in Steam's own dialog cannot be seen; the wait runs until the user stops waiting or the 60-minute timeout (a batch then stops
// `StillRunning`, the existing rule); upgrade if Steam exposes the dialog's result.
fn wait_for_launcher(launch: &Launch, opts: &RunOptions, mut run: NativeRun) -> NativeRun {
    use crate::launcher::{GameState, SIG_EVERY_MS, Settle, game_state, signature};
    let dir = launch.launcher.as_ref().and_then(|g| g.install_dir.as_deref());
    let mut settle = Settle::default();
    let mut last_sig: Option<Instant> = None;
    let start = Instant::now();
    loop {
        if let Some(cb) = &opts.on_poll {
            cb(&[]);
        }
        let s = game_state(launch).unwrap_or(GameState::Unknown);
        // the folder walk only while the game is gone, at most every 2 s
        let sig = (s == GameState::Gone && last_sig.is_none_or(|t| t.elapsed().as_millis() as u64 >= SIG_EVERY_MS)).then(|| {
            last_sig = Some(Instant::now());
            signature(dir)
        });
        if s != GameState::Gone {
            last_sig = None;
        }
        if settle.observe(now_ms(), s, sig) {
            run.launcher_gone_ms = Some(settle.gone_ms);
            break;
        }
        if opts.stop.load(Ordering::Relaxed) {
            run.stopped_by_user = true;
            break;
        }
        if start.elapsed() >= opts.timeout {
            run.timed_out = true;
            break;
        }
        std::thread::sleep(opts.poll);
    }
    run.ended_ms = now_ms();
    run
}

/// True while the recorded process is still running (same PID and creation time).
pub fn alive(p: &ProcInfo) -> bool {
    // SAFETY: opens, queries and closes a process handle.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, p.pid) else { return false };
        let same = times(h).is_some_and(|(c, _)| c == p.created);
        let running = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
        let _ = CloseHandle(h);
        same && running
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reboot_codes() {
        assert!(reboot_required(Some(3010)));
        assert!(reboot_required(Some(1641)));
        assert!(!reboot_required(Some(0)));
        assert!(!reboot_required(Some(1602)));
        assert!(!reboot_required(None));
    }

    #[test]
    fn other_instance_table() {
        let p = |pid: u32, name: &str| (pid, 0u32, name.to_string());
        let own = "uniinstaller.exe";
        assert!(!other_instance(&[p(4, "System"), p(10, own)], 10, own), "only this process");
        assert!(!other_instance(&[p(10, own), p(11, "explorer.exe")], 10, own), "another name");
        assert!(other_instance(&[p(10, own), p(11, "UNIINSTALLER.EXE")], 10, own), "same name, other case");
        assert!(other_instance(&[], 10, own), "empty snapshot: doubt");
        assert!(other_instance(&[p(11, own)], 10, own), "own pid missing: doubt");
        assert!(other_instance(&[p(10, "renamed.exe"), p(11, own)], 10, own), "own pid under another name plus a same-name process");
    }
}
