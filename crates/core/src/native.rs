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
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::{PCWSTR, PWSTR, w};

pub type PollCallback = Box<dyn Fn(&[ProcInfo]) + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NativeWait {
    WindowsInstaller,
    Winget,
    Starting,
    Launcher,
}

pub struct RunOptions {
    pub timeout: Duration,
    pub poll: Duration,
    pub show_window: bool,
    /// Set by the UI: stop waiting, kill nothing.
    pub stop: Arc<AtomicBool>,
    /// Called after every poll with the live tracked processes.
    pub on_poll: Option<PollCallback>,
    /// State changes outside the process-tree poll (a pre-launch wait or a launcher hand-off).
    pub on_wait: Option<Box<dyn Fn(NativeWait) + Send + Sync>>,
    /// A package removal keeps the app's data (moves its data folder into the backup first, docs/store-apps.md, D5); other operations ignore it.
    pub keep_data: bool,
    /// Called with the percent Windows reports while a package is removed.
    pub on_progress: Option<ProgressCallback>,
    /// Called once the kept data folder is in the backup, before anything else happens (lab and tests: a crash or a race at that exact point).
    pub after_keep: Option<Box<dyn Fn() + Send + Sync>>,
    /// Called once a provision operation's intent is saved, before Windows is asked (lab and tests: a crash at that exact point, docs/provisioned.md).
    pub after_intent: Option<Box<dyn Fn() + Send + Sync>>,
    /// Run the program's command without windows (`launch.quiet`, docs/quiet.md); `ops` resolves and checks it, this module only carries the flag.
    pub quiet: bool,
    /// Run the package manager's command instead of the program's own uninstaller (`launch.manager`, docs/package-managers.md). A manager-only program
    /// runs it whatever this says.
    pub via_manager: bool,
}

pub type ProgressCallback = Box<dyn Fn(u32) + Send + Sync>;

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions { timeout: Duration::from_secs(60 * 60), poll: Duration::from_millis(150), show_window: true, stop: Arc::new(AtomicBool::new(false)), on_poll: None, on_wait: None, keep_data: true, on_progress: None, after_keep: None, after_intent: None, quiet: false, via_manager: false }
    }
}

impl RunOptions {
    pub(crate) fn waiting(&self, phase: NativeWait) {
        if let Some(cb) = &self.on_wait {
            cb(phase);
        }
    }

    pub(crate) fn wait_for_msi(&self) -> bool {
        watch_mutex(MSI_MUTEX, MSI_WAIT, Duration::from_millis(500), &self.stop, || self.waiting(NativeWait::WindowsInstaller))
    }
}

pub fn reboot_required(code: Option<u32>) -> bool {
    matches!(code, Some(3010) | Some(1641))
}

const NO_HANDLE: &str = "no process handle";
const NO_QUERY: &str = "cannot query the process";
const NOT_LAUNCHED: &str = "stopped before launch";

/// Positive evidence that the stop arrived before dispatch. An empty process list alone
/// cannot prove this, e.g. after a launcher hand-off or a missing process handle.
pub(crate) fn cancelled(quiet: bool) -> NativeRun {
    let now = now_ms();
    NativeRun { started_ms: now, ended_ms: now, quiet, stopped_by_user: true,
        launch_error: Some(NOT_LAUNCHED.into()), ..Default::default() }
}

pub(crate) fn not_launched(n: &NativeRun) -> bool {
    n.stopped_by_user && n.launch_error.as_deref() == Some(NOT_LAUNCHED)
        && n.processes.is_empty() && n.exit_code.is_none() && n.package.is_none() && !n.timed_out
}

/// The launch succeeded but no reliable wait was possible. Older manager runs could also
/// lose the child while opening a second handle or starting the output reader after launch.
pub(crate) fn untracked(n: &NativeRun) -> bool {
    matches!(n.launch_error.as_deref(), Some(NO_HANDLE | NO_QUERY | "cannot open the process" | "cannot start the output reader"))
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

/// The image names of the two programs that share one install folder: the window (and its helper) and the command line.
const SIBLINGS: [&str; 2] = ["uniinstaller.exe", "uni.exe"];

/// Whether another process runs this program's exe or its command-line sibling from the same folder (a second window, a helper, a window started as
/// administrator, a `uni.exe` next to it): true also when the snapshot does not list `own[0]` (it failed or is wrong: when in doubt, say yes), and
/// when the folder of a process with such a name cannot be read (an elevated one: when in doubt, say yes). A copy of the exe in another folder is another
/// program and does not count. `own` is this process first, then any other process that is part of this instance (the helper's client, which may
/// already be gone); a process whose parent is an own one, however deep, is own too (the GUI's `--sig-worker` children). `dir_of` is the folder of a
/// process by id.
// shortcut: a renamed copy of the exe is not seen, and one started during the sweep races as before (OP_LOCK is per process); upgrade: a named mutex or
// a lock file shared by every instance and the helper.
pub(crate) fn other_instance(procs: &[(u32, u32, String)], own: &[u32], own_dir: &Path, own_exe: &str, dir_of: &dyn Fn(u32) -> Option<PathBuf>) -> bool {
    let ours = |name: &str| name.eq_ignore_ascii_case(own_exe) || SIBLINGS.iter().any(|s| name.eq_ignore_ascii_case(s));
    let same_dir = |pid: u32| dir_of(pid).is_none_or(|d| d.as_os_str().eq_ignore_ascii_case(own_dir.as_os_str()));
    let mut mine: Vec<u32> = own.to_vec();
    while let Some(p) = procs.iter().find(|p| !mine.contains(&p.0) && mine.contains(&p.1)) {
        mine.push(p.0);
    }
    own.first().is_none_or(|first| !procs.iter().any(|p| p.0 == *first)) || procs.iter().any(|p| !mine.contains(&p.0) && ours(&p.2) && same_dir(p.0))
}

/// `other_instance` for this process, from one Toolhelp snapshot; true when this exe's name or folder cannot be read. `also` are the pids of other
/// processes that belong to this instance (the helper passes its client).
pub fn other_instance_running(also: &[u32]) -> bool {
    let Ok(exe) = std::env::current_exe() else { return true };
    let (Some(name), Some(dir)) = (exe.file_name().map(|n| n.to_string_lossy().to_string()), exe.parent()) else { return true };
    let dir_of = |pid: u32| crate::elevation::process_info(pid).ok().and_then(|i| i.2.parent().map(Path::to_path_buf));
    let own: Vec<u32> = std::iter::once(std::process::id()).chain(also.iter().copied()).collect();
    other_instance(&processes(), &own, dir, &name, &dir_of)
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
    run_command(launch, &launch.exe, &launch.args, opts)
}

/// `run_uninstaller` with the program and parameters to start (`ops` passes the resolved quiet command); `launch` stays the record (launcher game,
/// image name of the root).
pub fn run_command(launch: &Launch, exe: &Path, args: &str, opts: &RunOptions) -> NativeRun {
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
    let file = wide(exe.as_os_str());
    let params = wide(std::ffi::OsStr::new(args));
    let dir = exe.parent().map(|p| wide(p.as_os_str()));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: if args.is_empty() { PCWSTR::null() } else { PCWSTR(params.as_ptr()) },
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: if opts.show_window { SW_SHOWNORMAL.0 } else { SW_HIDE.0 },
        ..Default::default()
    };
    // shortcut: a UAC prompt blocks this call, so "stop waiting" and the timeout cannot end it, and a prompt answered with another account's credentials runs the
    // uninstaller as that account (docs/quiet.md); upgrade: start it on a thread and let the wait end.
    opts.waiting(NativeWait::Starting);
    if opts.stop.load(Ordering::SeqCst) {
        return cancelled(opts.quiet);
    }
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
        opts.waiting(NativeWait::Launcher);
        return wait_for_launcher(launch, opts, run);
    }
    if sei.hProcess.is_invalid() {
        run.launch_error = Some(NO_HANDLE.into());
        run.ended_ms = now_ms();
        return run;
    }
    let image = exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    wait_tree(sei.hProcess, image, opts, run)
}

/// Waits for a started process and everything it starts: the shared wait of the uninstaller run and of the commands of other kinds (3i's package
/// managers). `root` is a process handle opened with `PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION` (or the one `ShellExecuteExW`
/// returns); it is owned from here on and closed at the end. Polls every `opts.poll`, adopts descendants (also those of an exited parent), calls
/// `opts.on_poll`, ends when every tracked process has exited, the user stopped waiting or `opts.timeout` passed; nothing is ever killed. Fills
/// `exit_code` (the root's), `reboot_required`, `processes`, `stopped_by_user`, `timed_out` and `ended_ms` of `run`.
pub(crate) fn wait_tree(root: HANDLE, image: String, opts: &RunOptions, mut run: NativeRun) -> NativeRun {
    // SAFETY: a valid process handle owned by the caller.
    let pid = unsafe { GetProcessId(root) };
    let Some(root) = track(pid, root, image) else {
        run.launch_error = Some(NO_QUERY.into());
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

// ------------------------------------------------------------------------------------------------------------------------------------------
// Package managers' tools (docs/package-managers.md): a hidden process with its output captured.
// ------------------------------------------------------------------------------------------------------------------------------------------

/// The most characters of a tool's output a record keeps when a client reports a run (two kept ends of 32 KB each, with room for the marker).
pub const TOOL_OUTPUT_MAX: usize = 70_000;

/// How much of a tool's output is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    /// The first and the last `each` bytes (a removal run).
    HeadTail { each: usize },
    /// The first `max` bytes (a read that is parsed); the rest is read and dropped.
    Whole { max: usize },
}

/// The shared buffer a tool's reader thread fills. The reader never stops reading, so the child never blocks on a full pipe.
#[derive(Debug)]
pub(crate) struct Capture {
    mode: CaptureMode,
    head: Vec<u8>,
    tail: Vec<u8>,
    pub(crate) dropped: u64,
    pub(crate) done: bool,
}

impl Capture {
    pub(crate) fn new(mode: CaptureMode) -> Capture {
        Capture { mode, head: Vec::new(), tail: Vec::new(), dropped: 0, done: false }
    }

    pub(crate) fn push(&mut self, mut data: &[u8]) {
        match self.mode {
            CaptureMode::Whole { max } => {
                let room = max.saturating_sub(self.head.len()).min(data.len());
                self.head.extend_from_slice(data.get(..room).unwrap_or_default());
                self.dropped += (data.len() - room) as u64;
            }
            CaptureMode::HeadTail { each } => {
                let room = each.saturating_sub(self.head.len()).min(data.len());
                self.head.extend_from_slice(data.get(..room).unwrap_or_default());
                data = data.get(room..).unwrap_or_default();
                self.tail.extend_from_slice(data);
                if self.tail.len() > each {
                    let cut = self.tail.len() - each;
                    self.tail.drain(..cut);
                    self.dropped += cut as u64;
                }
            }
        }
    }

    /// The text so far: head, a line break, tail, decoded and cleaned. `truncated` is true when the whole-mode limit cut the output.
    pub(crate) fn snapshot(&self) -> crate::model::ToolRun {
        let mut text = clean_output(&decode_output(&self.head));
        if !self.tail.is_empty() {
            text.push('\n');
            text.push_str(&clean_output(&decode_output(&self.tail)));
        }
        crate::model::ToolRun { kind: None, output: text, dropped: self.dropped, truncated: matches!(self.mode, CaptureMode::Whole { .. }) && self.dropped > 0 }
    }
}

/// UTF-8 when the bytes are valid, else the OEM code page (what console tools print).
pub(crate) fn decode_output(b: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_string();
    }
    use windows::Win32::Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
    // SAFETY: the first call sizes the buffer, the second fills exactly that many UTF-16 units.
    unsafe {
        let n = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None);
        if n <= 0 {
            return String::from_utf8_lossy(b).into_owned();
        }
        let mut w = vec![0u16; n as usize];
        let m = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut w));
        String::from_utf16_lossy(w.get(..m.max(0) as usize).unwrap_or_default())
    }
}

/// Strips ANSI escape sequences and control characters (but `\n` and `\t`), `\r\n` becomes `\n`, a lone `\r` starts a line.
pub(crate) fn clean_output(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\u{1b}' => {
                if it.peek() == Some(&'[') {
                    it.next();
                    // CSI: parameter and intermediate bytes, then one final byte 0x40..=0x7E
                    for x in it.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&x) {
                            break;
                        }
                    }
                }
            }
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                out.push('\n');
            }
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Starts a manager's command hidden, with its output captured, and waits for its whole process tree like an uninstaller run (`wait_tree`): the child
/// gets the command's environment, no window, no stdin; stdout and stderr share one pipe whose reader thread always reads to the end. When the tree has
/// ended the reader gets 2 more seconds (a descendant may hold the pipe). A stop or a timeout stops waiting only: nothing is killed and the reader keeps
/// draining. `NativeRun.quiet` is true and `tool` holds the output.
// shortcut: the output is kept as the first and last 32 KB (the middle is counted, not kept); upgrade: spill the whole output to a file next to the manifest.
pub fn run_tool(cmd: &crate::manager::ToolCmd, opts: &RunOptions, mode: CaptureMode) -> NativeRun {
    use std::os::windows::io::IntoRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::Mutex;
    let mut run = NativeRun { started_ms: now_ms(), quiet: true, ..Default::default() };
    let fail = |mut run: NativeRun, e: String| {
        run.launch_error = Some(e);
        run.ended_ms = now_ms();
        run
    };
    let (mut reader, writer) = match std::io::pipe() {
        Ok(p) => p,
        Err(e) => return fail(run, e.to_string()),
    };
    // Start the reader first. If it cannot start, no uninstall has been launched. On any
    // later failure dropping the writers gives the reader EOF.
    let cap = Arc::new(Mutex::new(Capture::new(mode)));
    let reader_cap = cap.clone();
    let spawned = std::thread::Builder::new().spawn(move || {
        use std::io::Read;
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => reader_cap.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(buf.get(..n).unwrap_or_default()),
            }
        }
        reader_cap.lock().unwrap_or_else(std::sync::PoisonError::into_inner).done = true;
    });
    if let Err(e) = spawned {
        return fail(run, e.to_string());
    }
    let child = {
        let mut c = Command::new(&cmd.exe);
        c.args(&cmd.args).current_dir(&cmd.cwd).stdin(Stdio::null()).creation_flags(0x0800_0000 /* CREATE_NO_WINDOW */);
        match writer.try_clone() {
            Ok(w2) => c.stdout(writer).stderr(w2),
            Err(e) => return fail(run, e.to_string()),
        };
        for (k, v) in &cmd.env_set {
            c.env(k, v);
        }
        for k in &cmd.env_remove {
            c.env_remove(k);
        }
        // `c` (and the write ends it holds) drops at the end of this block: only the child keeps them, so the reader sees the end of the output
        opts.waiting(NativeWait::Starting);
        if opts.stop.load(Ordering::SeqCst) {
            return cancelled(true);
        }
        match c.spawn() {
            Ok(ch) => ch,
            Err(e) => return fail(run, e.to_string()),
        }
    };
    // Transfer the exact child handle to `wait_tree`. Never lose a live child to a PID reopen.
    let handle = HANDLE(child.into_raw_handle());
    let image = cmd.exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    run = wait_tree(handle, image, opts, run);
    run.quiet = true;
    if !run.stopped_by_user && !run.timed_out {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(2) && !cap.lock().unwrap_or_else(std::sync::PoisonError::into_inner).done {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    run.tool = Some(cap.lock().unwrap_or_else(std::sync::PoisonError::into_inner).snapshot());
    run
}

/// The name Windows Installer holds while it runs a transaction.
pub const MSI_MUTEX: &str = r"Global\_MSIExecute";
/// Longest wait for another Windows Installer run (`wait_msi_idle`); after it the run starts anyway and msiexec answers 1618 itself.
pub const MSI_WAIT: Duration = Duration::from_secs(120);

/// Waits while the named mutex exists, i.e. another owner holds it: opened with `SYNCHRONIZE` only, never created, so this process never takes the
/// name. Polls every `poll`, at most `max`; the stop flag ends it. True when the name was free at the end, false after the maximum or a stop.
pub fn wait_mutex_free(name: &str, max: Duration, poll: Duration, stop: &AtomicBool) -> bool {
    watch_mutex(name, max, poll, stop, || {})
}

fn watch_mutex(name: &str, max: Duration, poll: Duration, stop: &AtomicBool, waiting: impl FnOnce()) -> bool {
    let n = wide(name);
    let start = Instant::now();
    let mut notify = Some(waiting);
    loop {
        // SAFETY: a NUL-terminated name; a handle that is opened is closed at once.
        match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(n.as_ptr())) } {
            Ok(h) => unsafe {
                let _ = CloseHandle(h);
            },
            Err(_) => return true,
        }
        if let Some(notify) = notify.take() {
            notify();
        }
        if stop.load(Ordering::Relaxed) || start.elapsed() >= max {
            return false;
        }
        std::thread::sleep(poll);
    }
}

/// The Windows Installer wait before a quiet MSI run (and, in 3i, before Chocolatey): one transaction at a time system-wide.
// shortcut: after `MSI_WAIT` the run starts anyway (msiexec answers 1618, that item fails); upgrade: retry the item once if users hit it.
pub fn wait_msi_idle(stop: &AtomicBool) -> bool {
    wait_mutex_free(MSI_MUTEX, MSI_WAIT, Duration::from_millis(500), stop)
}

/// The image names of the running processes whose executable lies inside `dir` (`QueryFullProcessImageNameW` of every process of one Toolhelp
/// snapshot that can be opened), sorted, without repeats, this process left out. Used by `ops::quiet_running`.
// shortcut: a process this one cannot open (an elevated one, a protected one) is not seen, and a service host or a shell extension inside
// explorer.exe is not inside the folder by image; upgrade: the Restart Manager registration (`locked.rs`) for the folder's files.
pub fn images_inside(dir: &Path) -> Vec<String> {
    let me = std::process::id();
    let mut names: Vec<String> = processes()
        .into_iter()
        .filter(|p| p.0 != me && p.0 != 0)
        .filter_map(|(pid, _, _)| {
            // SAFETY: opens, queries and closes one process handle; the buffer is sized for the call.
            unsafe {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
                let mut buf = [0u16; 1024];
                let mut n = buf.len() as u32;
                let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
                let _ = CloseHandle(h);
                let path = PathBuf::from(String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]));
                (ok && crate::paths::is_inside(&path, dir)).then(|| path.file_name().map(|f| f.to_string_lossy().to_string())).flatten()
            }
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names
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
    process_running(p) == Some(true)
}

/// A denied query cannot prove that a timed-out process is gone. Keep this distinction when
/// deciding whether a different installer may be started after an interrupted wait.
pub(crate) fn process_running(p: &ProcInfo) -> Option<bool> {
    if p.pid == 0 || p.created == 0 {
        return None;
    }
    // SAFETY: opens, queries and closes a process handle.
    unsafe {
        let h = match OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, p.pid) {
            Ok(h) => h,
            Err(e) if e.code() == windows::core::HRESULT::from_win32(87) => return Some(false), // no process with this PID
            Err(_) => return None,
        };
        let state = match times(h) {
            Some((created, _)) if created != p.created => Some(false),
            Some(_) => match WaitForSingleObject(h, 0) {
                WAIT_TIMEOUT => Some(true),
                WAIT_OBJECT_0 => Some(false),
                _ => None,
            },
            None => None,
        };
        let _ = CloseHandle(h);
        state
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
    fn capture_keeps_head_and_tail() {
        let mut c = Capture::new(CaptureMode::HeadTail { each: 4 });
        c.push(b"ab");
        c.push(b"cdefgh");
        c.push(b"ijkl");
        let t = c.snapshot();
        assert_eq!((t.output.as_str(), t.dropped, t.truncated), ("abcd\nijkl", 4, false));
        let mut w = Capture::new(CaptureMode::Whole { max: 5 });
        w.push(b"abc");
        w.push(b"defgh");
        let t = w.snapshot();
        assert_eq!((t.output.as_str(), t.dropped, t.truncated), ("abcde", 3, true));
    }

    #[test]
    fn output_is_decoded_and_cleaned() {
        assert_eq!(decode_output("caf\u{e9}".as_bytes()), "caf\u{e9}");
        // not UTF-8: read with the OEM page, never panics or loses the rest
        assert!(decode_output(&[b'a', 0xff, 0xfe, b'b']).starts_with('a'));
        assert_eq!(clean_output("a\r\nb\rc\u{1b}[31mred\u{1b}[0m\u{7}\td\u{1b}"), "a\nb\ncred\td");
        assert_eq!(clean_output("\u{1b}[31"), "", "an unfinished escape ends the text, nothing is read past it");
    }

    #[test]
    fn other_instance_table() {
        let p = |pid: u32, name: &str| (pid, 0u32, name.to_string());
        let own = "uniinstaller.exe";
        let dir = Path::new(r"C:\Apps\Uni");
        let here = |_: u32| Some(PathBuf::from(r"c:\apps\uni"));
        let elsewhere = |_: u32| Some(PathBuf::from(r"D:\Other"));
        let unknown = |_: u32| None;
        let other = |procs: &[(u32, u32, String)], f: &dyn Fn(u32) -> Option<PathBuf>| other_instance(procs, &[10], dir, own, f);
        assert!(!other(&[p(4, "System"), p(10, own)], &here), "only this process");
        assert!(!other(&[p(10, own), p(11, "explorer.exe")], &here), "another name");
        assert!(other(&[p(10, own), p(11, "UNIINSTALLER.EXE")], &here), "same name, other case, same folder");
        assert!(other(&[p(10, own), p(11, "uni.exe")], &here), "the command-line sibling in the same folder");
        assert!(!other(&[p(10, own), p(11, "uni.exe")], &elsewhere), "a uni.exe elsewhere is another program");
        assert!(!other(&[p(10, own), p(11, own)], &elsewhere), "a copy of the exe in another folder is another program");
        assert!(other(&[p(10, own), p(11, "uni.exe")], &unknown), "a folder that cannot be read: doubt");
        assert!(other(&[], &here), "empty snapshot: doubt");
        assert!(other(&[p(11, own)], &here), "own pid missing: doubt");
        assert!(other(&[p(10, "renamed.exe"), p(11, own)], &here), "own pid under another name plus a same-name process");
        // the helper's view: its own pid first, its client (maybe already gone) next, and the processes below either of them are own
        let kid = |pid: u32, parent: u32, name: &str| (pid, parent, name.to_string());
        let helper = |procs: &[(u32, u32, String)], client: u32| other_instance(procs, &[10, client], dir, own, &here);
        assert!(!helper(&[p(10, own), p(11, own)], 11), "the client's exe in the same folder is own");
        assert!(!helper(&[p(10, own)], 11), "the client has left");
        assert!(!helper(&[p(10, own), p(11, own), kid(12, 11, own)], 11), "a sig worker below the client is own");
        assert!(!helper(&[p(10, own), kid(12, 11, own), kid(13, 12, own)], 11), "a child of a client that has left, and its child, are own");
        assert!(!helper(&[p(10, own), kid(12, 10, "uni.exe")], 11), "a child of the helper is own");
        assert!(helper(&[p(10, own), p(11, own), p(12, own)], 11), "a third exe is another instance");
        assert!(helper(&[p(10, own), p(11, own), p(13, "uni.exe")], 11), "a uni.exe in the folder is another instance");
        assert!(helper(&[p(11, own)], 11), "the helper's own pid is not listed: doubt");
        assert!(helper(&[p(10, own), kid(12, 99, own)], 11), "a child of an unrelated process is another instance");
    }
}
