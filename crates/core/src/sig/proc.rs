//! The worker process and its channel (docs/signatures.md). A worker is born inside a job, under its mitigations, with a Low filtered token and no
//! inherited handle; it talks over a named pipe with a random name that this side creates (first instance, one instance, a DACL for the user, a Low label)
//! and whose client process id is checked. All I/O on the pipe is overlapped, so a read that waits for a hung worker is cancelled with `CancelIoEx` and
//! nothing is ever left blocked: no reader thread and no `TerminateThread`.
use super::{Fail, HelloMsg, MAX_LINE, WorkerCmd};
use crate::elevation::{self, OwnedToken};
use crate::wide;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CloseHandle, DUPLICATE_HANDLE_OPTIONS, DuplicateHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOB_OBJECT_UILIMIT, JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, DETACHED_PROCESS, CreateEventW, CreateProcessAsUserW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROCESS_INFORMATION, STARTUPINFOEXW,
    UpdateProcThreadAttribute, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

// `PROCESS_CREATION_MITIGATION_POLICY_*_ALWAYS_ON` (two bits each: 1 on, 2 off).
pub(crate) const MIT_STRICT_HANDLE_CHECKS: u64 = 1 << 24;
pub(crate) const MIT_EXTENSION_POINT_DISABLE: u64 = 1 << 32;
pub(crate) const MIT_PROHIBIT_DYNAMIC_CODE: u64 = 1 << 36;
pub(crate) const MIT_BLOCK_NON_MICROSOFT: u64 = 1 << 44;
pub(crate) const MIT_NO_REMOTE_IMAGES: u64 = 1 << 52;
pub(crate) const MIT_NO_LOW_LABEL_IMAGES: u64 = 1 << 56;
pub(crate) const MIT_PREFER_SYSTEM32: u64 = 1 << 60;
/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED`.
const CHILD_RESTRICTED: u32 = 1;
/// `FILE_GENERIC_READ`: all the worker gets of a file.
const FILE_GENERIC_READ: u32 = 0x0012_0089;
pub(super) const WORKER_MEMORY: usize = 512 << 20;

struct H(HANDLE);

impl H {
    fn none() -> H {
        H(HANDLE::default())
    }
}

impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: the handle is ours and closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// The job of one worker: kill on close, one process, 512 MiB, die on an unhandled exception, every UI limit.
fn make_job() -> Result<H, String> {
    // SAFETY: the structures are plain data of the stated sizes; the handle is wrapped at once.
    unsafe {
        let job = H(CreateJobObjectW(None, PCWSTR::null()).map_err(|e| format!("CreateJobObjectW: {e}"))?);
        let mut ext = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        ext.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        ext.BasicLimitInformation.ActiveProcessLimit = 1;
        ext.ProcessMemoryLimit = WORKER_MEMORY;
        SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, &ext as *const _ as *const c_void, std::mem::size_of_val(&ext) as u32)
            .map_err(|e| format!("SetInformationJobObject(limits): {e}"))?;
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: JOB_OBJECT_UILIMIT(0xFF) }; // JOB_OBJECT_UILIMIT_ALL: handles, clipboard, system parameters, display settings, atoms, desktop, exit windows;
        SetInformationJobObject(job.0, JobObjectBasicUIRestrictions, &ui as *const _ as *const c_void, std::mem::size_of_val(&ui) as u32)
            .map_err(|e| format!("SetInformationJobObject(ui): {e}"))?;
        Ok(job)
    }
}

/// 128 random bits as hex.
fn random_name() -> Result<String, String> {
    use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    let mut b = [0u8; 16];
    // SAFETY: the buffer is ours; no algorithm handle with the system preferred RNG flag.
    let st = unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if st.is_err() {
        return Err(format!("BCryptGenRandom failed ({:#x})", st.0));
    }
    Ok(format!("uni-sig-{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>()))
}

/// The one instance, first of its name, local clients only, overlapped. The DACL grants this user only and carries a Low label so the Low worker may
/// write to it.
fn make_pipe(name: &str) -> Result<H, String> {
    let sid = elevation::user_sid().map_err(|e| e.0)?;
    let sddl = wide(format!("D:P(A;;GA;;;{sid})S:(ML;;NW;;;LW)"));
    let full = wide(format!(r"\\.\pipe\{name}"));
    let mut psd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: both buffers are NUL-terminated and outlive the calls; the descriptor is freed on every path; the handle is wrapped at once.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut psd, None).map_err(|e| format!("pipe security: {e}"))?;
        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: psd.0, bInheritHandle: false.into() };
        let h = CreateNamedPipeW(
            PCWSTR(full.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            65536,
            0,
            Some(&sa),
        );
        let err = std::io::Error::last_os_error();
        let _ = LocalFree(Some(HLOCAL(psd.0)));
        if h.is_invalid() {
            return Err(format!("cannot create the pipe: {err}"));
        }
        Ok(H(h))
    }
}

/// The environment block of the worker: ours plus `extra`.
fn env_block(extra: &[(String, String)]) -> Vec<u16> {
    let mut vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os().filter(|(k, _)| !extra.iter().any(|(e, _)| k.eq_ignore_ascii_case(e))).collect();
    vars.extend(extra.iter().map(|(k, v)| (k.into(), v.into())));
    let mut out: Vec<u16> = vec![];
    for (k, v) in vars {
        use std::os::windows::ffi::OsStrExt;
        out.extend(k.encode_wide());
        out.push(b'=' as u16);
        out.extend(v.encode_wide());
        out.push(0);
    }
    out.push(0);
    out
}

fn quote(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"']) { a.to_string() } else { format!("\"{}\"", a.replace('"', "\\\"")) }
}

/// What came back from one overlapped operation.
enum Io {
    Done(u32),
    Timeout,
    Broken,
    Failed(u32),
}

/// One worker: process, job, pipe. Dropping it ends the process (EOF first, then the job).
pub(super) struct Worker {
    process: H,
    job: H,
    pipe: H,
    event: H,
    pub(super) pid: u32,
    left: Vec<u8>,
    pub(super) hello: HelloMsg,
}

impl Worker {
    /// Starts a worker and waits for its hello. `token` is the Low filtered token of `elevation::worker_token`.
    pub(super) fn start(cmd: &WorkerCmd, token: &OwnedToken, hello_wait: Duration) -> Result<Worker, String> {
        let job = make_job()?;
        let name = random_name()?;
        let pipe = make_pipe(&name)?;
        // SAFETY: the event is wrapped at once.
        let event = H(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(|e| format!("CreateEventW: {e}"))?);
        let mut w = Worker { process: H::none(), job, pipe, event, pid: 0, left: vec![], hello: HelloMsg::default() };
        // the pipe waits for the client before the process exists, so the first connect cannot be missed
        let mut ov = OVERLAPPED { hEvent: w.event.0, ..Default::default() };
        // SAFETY: `ov` outlives the operation: it is waited for or cancelled before this function returns.
        let connect = unsafe { ConnectNamedPipe(w.pipe.0, Some(&mut ov)) };
        let pending = match &connect {
            Ok(()) => false,
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => false,
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => true,
            Err(e) => return Err(format!("ConnectNamedPipe: {e}")),
        };
        let spawned = w.spawn(cmd, token, &name);
        let mut ready = !pending;
        if spawned.is_ok() && pending {
            // SAFETY: both handles are open; the wait is bounded.
            let r = unsafe { WaitForMultipleObjects(&[w.event.0, w.process.0], false, hello_wait.as_millis() as u32) };
            ready = r == WAIT_OBJECT_0;
        }
        if !ready {
            // SAFETY: cancels our own pending connect and waits for its completion, so `ov` is free to go.
            unsafe {
                let _ = CancelIoEx(w.pipe.0, Some(&ov));
                let mut n = 0u32;
                let _ = GetOverlappedResult(w.pipe.0, &ov, &mut n, true);
            }
        }
        spawned?;
        if !ready {
            let mut code = 259u32;
            // SAFETY: the process handle is ours.
            let _ = unsafe { windows::Win32::System::Threading::GetExitCodeProcess(w.process.0, &mut code) };
            return Err(format!("the worker did not connect (exit code {code:#x})"));
        }
        let mut pid = 0u32;
        // SAFETY: the pipe is connected and ours.
        unsafe { GetNamedPipeClientProcessId(w.pipe.0, &mut pid) }.map_err(|e| format!("GetNamedPipeClientProcessId: {e}"))?;
        if pid != w.pid {
            return Err(format!("the pipe was taken by process {pid}, not the worker {}", w.pid));
        }
        let line = w.read_line(hello_wait).map_err(|f| format!("no hello: {f:?}"))?;
        w.hello = serde_json::from_str(&line).map_err(|e| format!("bad hello: {e}"))?;
        Ok(w)
    }

    fn spawn(&mut self, cmd: &WorkerCmd, token: &OwnedToken, pipe_name: &str) -> Result<(), String> {
        let sub = |s: &String| s.replace("{pipe}", pipe_name);
        let mut line = quote(&cmd.exe.to_string_lossy());
        for a in &cmd.args {
            line.push(' ');
            line.push_str(&quote(&sub(a)));
        }
        let mut cmdline = wide(&line);
        let exe = wide(cmd.exe.as_os_str());
        let extra: Vec<(String, String)> = cmd.env.iter().map(|(k, v)| (k.clone(), sub(v))).collect();
        let env = env_block(&extra);
        let cwd = wide(std::path::Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32").as_os_str());
        let mut size = 0usize;
        // SAFETY: the first call only asks for the size; the buffer, the values and the strings outlive `CreateProcessAsUserW`; the list is deleted on every path.
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, 3, None, &mut size);
            let mut buf = vec![0u8; size];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(buf.as_mut_ptr() as *mut c_void);
            InitializeProcThreadAttributeList(Some(list), 3, None, &mut size).map_err(|e| format!("InitializeProcThreadAttributeList: {e}"))?;
            let (job, mitigations, child) = (self.job.0, cmd.mitigations, CHILD_RESTRICTED);
            let set = |attr: u32, p: *const c_void, n: usize, what: &str| UpdateProcThreadAttribute(list, 0, attr as usize, Some(p), n, None, None).map_err(|e| format!("{what}: {e}"));
            let r = (|| {
                set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &job as *const _ as *const c_void, std::mem::size_of::<HANDLE>(), "job attribute")?;
                set(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &mitigations as *const _ as *const c_void, 8, "mitigation attribute")?;
                set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &child as *const _ as *const c_void, 4, "child process attribute")?;
                let mut si = STARTUPINFOEXW::default();
                si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
                si.lpAttributeList = list;
                let mut pi = PROCESS_INFORMATION::default();
                CreateProcessAsUserW(
                    Some(token.0),
                    PCWSTR(exe.as_ptr()),
                    Some(PWSTR(cmdline.as_mut_ptr())),
                    None,
                    None,
                    false, // nothing of ours is inherited; DETACHED_PROCESS: no console, because the console host would be a child process the child policy refuses (0xC0000142)
                    EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS | CREATE_UNICODE_ENVIRONMENT,
                    Some(env.as_ptr() as *const c_void),
                    PCWSTR(cwd.as_ptr()),
                    &si as *const _ as *const _,
                    &mut pi,
                )
                .map_err(|e| format!("CreateProcessAsUserW: {e}"))?;
                let _ = CloseHandle(pi.hThread);
                self.process = H(pi.hProcess);
                self.pid = pi.dwProcessId;
                Ok(())
            })();
            DeleteProcThreadAttributeList(list);
            r
        }
    }

    pub(super) fn alive(&self) -> bool {
        // SAFETY: the process handle is ours.
        unsafe { WaitForSingleObject(self.process.0, 0) == WAIT_TIMEOUT }
    }

    /// Waits for one started overlapped operation; a timeout cancels it and waits for the cancellation, so `ov` is free when this returns.
    fn finish(&self, ov: &mut OVERLAPPED, started: windows::core::Result<()>, wait: Duration) -> Io {
        if let Err(e) = &started
            && e.code() != ERROR_IO_PENDING.to_hresult()
        {
            return if e.code() == ERROR_BROKEN_PIPE.to_hresult() { Io::Broken } else { Io::Failed(e.code().0 as u32 & 0xFFFF) };
        }
        let mut n = 0u32;
        // SAFETY: the event and the pipe are ours; `ov` is the operation's own structure and stays valid until it is complete or cancelled.
        unsafe {
            if WaitForSingleObject(self.event.0, wait.as_millis().min(u128::from(u32::MAX - 1)) as u32) != WAIT_OBJECT_0 {
                let _ = CancelIoEx(self.pipe.0, Some(ov));
                let _ = GetOverlappedResult(self.pipe.0, ov, &mut n, true);
                return Io::Timeout;
            }
            match GetOverlappedResult(self.pipe.0, ov, &mut n, false) {
                Ok(()) => Io::Done(n),
                Err(e) if e.code() == ERROR_BROKEN_PIPE.to_hresult() => Io::Broken,
                Err(e) => Io::Failed(e.code().0 as u32 & 0xFFFF),
            }
        }
    }

    fn write_all(&self, bytes: &[u8], wait: Duration) -> Result<(), Fail> {
        let mut ov = OVERLAPPED { hEvent: self.event.0, ..Default::default() };
        // SAFETY: the buffer and `ov` outlive the operation, which `finish` completes or cancels.
        let started = unsafe { WriteFile(self.pipe.0, Some(bytes), None, Some(&mut ov)) };
        match self.finish(&mut ov, started, wait) {
            Io::Done(n) if n as usize == bytes.len() => Ok(()),
            Io::Timeout => Err(Fail::Timeout),
            Io::Broken => Err(Fail::Dead("the worker closed the pipe".into())),
            _ => Err(Fail::Dead("cannot write to the worker".into())),
        }
    }

    /// One line from the worker, at most `MAX_LINE` bytes, within `wait`.
    fn read_line(&mut self, wait: Duration) -> Result<String, Fail> {
        let end = Instant::now() + wait;
        loop {
            if let Some(i) = self.left.iter().position(|&b| b == b'\n') {
                let rest = self.left.split_off(i + 1);
                let line = std::mem::replace(&mut self.left, rest);
                return String::from_utf8(line[..i].to_vec()).map_err(|_| Fail::Dead("the worker sent bytes that are not UTF-8".into()));
            }
            if self.left.len() > MAX_LINE {
                return Err(Fail::Dead("the worker sent a line that is too long".into()));
            }
            let left = end.saturating_duration_since(Instant::now());
            let mut chunk = [0u8; 4096];
            let mut ov = OVERLAPPED { hEvent: self.event.0, ..Default::default() };
            // SAFETY: the buffer and `ov` outlive the operation, which `finish` completes or cancels.
            let started = unsafe { ReadFile(self.pipe.0, Some(&mut chunk), None, Some(&mut ov)) };
            match self.finish(&mut ov, started, left) {
                Io::Done(0) | Io::Broken => return Err(Fail::Dead("the worker ended".into())),
                Io::Done(n) => self.left.extend_from_slice(&chunk[..n as usize]),
                Io::Timeout => return Err(Fail::Timeout),
                Io::Failed(c) => return Err(Fail::Dead(format!("pipe error {c}"))),
            }
        }
    }

    /// A read-only duplicate of `h` inside the worker: its value there. The worker gets no more than `FILE_GENERIC_READ`.
    pub(super) fn give(&self, h: HANDLE) -> Result<u64, String> {
        let mut out = HANDLE::default();
        // SAFETY: both processes are open; the target value is only an integer here.
        unsafe { DuplicateHandle(GetCurrentProcess(), h, self.process.0, &mut out, FILE_GENERIC_READ, false, DUPLICATE_HANDLE_OPTIONS(0)) }.map_err(|e| format!("DuplicateHandle: {e}"))?;
        Ok(out.0 as usize as u64)
    }

    /// One request line, one reply line.
    pub(super) fn call(&mut self, request: &str, wait: Duration) -> Result<String, Fail> {
        let start = Instant::now();
        self.write_all(format!("{request}\n").as_bytes(), wait)?;
        self.read_line(wait.saturating_sub(start.elapsed()).max(Duration::from_millis(1)))
    }

    /// Ends the job and waits for the process.
    pub(super) fn kill(&mut self) {
        // SAFETY: the job and the process are ours.
        unsafe {
            let _ = TerminateJobObject(self.job.0, 1);
            WaitForSingleObject(self.process.0, 5000);
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // EOF first: an idle worker leaves by itself. Then the job, whatever happened.
        self.pipe = H::none();
        // SAFETY: the process handle is ours.
        let gone = unsafe { !self.process.0.is_invalid() && WaitForSingleObject(self.process.0, 2000) == WAIT_OBJECT_0 };
        if !gone {
            self.kill();
        }
    }
}
