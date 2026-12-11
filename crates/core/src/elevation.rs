//! Administrator rights: token facts and the `runas` launch. Debug builds and tests never elevate.
// shortcut: the trust root of every elevated process is the per-user install folder (`%LOCALAPPDATA%\Uniinstaller`): on a machine that
// elevates without a prompt any same-user writer can replace that exe or simply elevate itself, so the protected store defends against
// other users and data-only writers, not against same-user code; upgrade to a per-machine install with Authenticode (docs/elevation.md).
// shortcut: elevating with a different admin account changes %LOCALAPPDATA% and the SID, so that account's history is its own
// (its own protected store); a helper that works for the original account replaces the restart in slice 1b.
use crate::{Error, Result};
use crate::wide;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    CheckTokenMembership, CreateWellKnownSid, GetTokenInformation, PSID, TOKEN_ELEVATION, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER, TokenElevation,
    TokenIntegrityLevel, TokenSessionId, TokenUser, WinBuiltinAdministratorsSid,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, GetProcessId, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{BOOL, PCWSTR, PWSTR, w};

pub const DEBUG_NO_ELEVATION: &str = "debug build: Uniinstaller never asks for administrator rights";
pub const UAC_CANCELLED: &str = "cancelled at UAC prompt";

/// Runs `f` with the current process token (opened for query and closed afterwards).
fn with_own_token<T>(f: impl FnOnce(HANDLE) -> T) -> Option<T> {
    // SAFETY: the token handle is opened, used and closed here.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let r = f(token);
        let _ = CloseHandle(token);
        Some(r)
    }
}

pub fn is_elevated() -> bool {
    with_own_token(token_elevated).unwrap_or(false)
}

pub fn token_elevated(token: HANDLE) -> bool {
    let mut e = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    // SAFETY: the output buffer is a TOKEN_ELEVATION of the stated size.
    let ok = unsafe { GetTokenInformation(token, TokenElevation, Some(&mut e as *mut _ as *mut _), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut len) }.is_ok();
    ok && e.TokenIsElevated != 0
}

/// A token information block of `class`, 8-byte aligned (the structures hold pointers).
fn token_info(token: HANDLE, class: windows::Win32::Security::TOKEN_INFORMATION_CLASS) -> Result<Vec<u64>> {
    let mut len = 0u32;
    // SAFETY: the first call only asks for the size.
    let _ = unsafe { GetTokenInformation(token, class, None, 0, &mut len) };
    if len == 0 {
        return Err(Error("cannot read the process token".into()));
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: `buf` holds at least `len` bytes.
    unsafe { GetTokenInformation(token, class, Some(buf.as_mut_ptr() as *mut _), len, &mut len) }?;
    Ok(buf)
}

/// `S-1-5-...` text of a SID.
pub fn sid_string(sid: PSID) -> Result<String> {
    let mut p = PWSTR::null();
    // SAFETY: `sid` is a valid SID; the returned string is freed with LocalFree right after copying.
    unsafe {
        ConvertSidToStringSidW(sid, &mut p)?;
        let s = p.to_string();
        let _ = LocalFree(Some(HLOCAL(p.0 as *mut _)));
        s.map_err(|e| Error(e.to_string()))
    }
}

pub fn token_sid(token: HANDLE) -> Result<String> {
    let buf = token_info(token, TokenUser)?;
    // SAFETY: the buffer holds a TOKEN_USER written by GetTokenInformation; the SID it points to lives in the same buffer.
    sid_string(unsafe { (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid })
}

/// The user SID of this process.
pub fn user_sid() -> Result<String> {
    with_own_token(token_sid).ok_or_else(|| Error("cannot open the process token".into()))?
}

/// The terminal session of a token.
pub fn token_session(token: HANDLE) -> Result<u32> {
    let buf = token_info(token, TokenSessionId)?;
    Ok(buf[0] as u32) // the DWORD sits in the first four bytes
}

/// The terminal session of this process.
pub fn session() -> Result<u32> {
    with_own_token(token_session).ok_or_else(|| Error("cannot open the process token".into()))?
}

/// Another process by id: its user SID, whether its token is elevated and its image path (read-only: query-limited access, token query).
pub fn process_info(pid: u32) -> Result<(String, bool, PathBuf)> {
    // SAFETY: the handles are opened, used and closed here; the path buffer is passed with its length.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let r = (|| {
            let mut token = HANDLE::default();
            OpenProcessToken(p, TOKEN_QUERY, &mut token)?;
            let t = (token_sid(token), token_elevated(token));
            let _ = CloseHandle(token);
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)?;
            Ok((t.0?, t.1, PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]))))
        })();
        let _ = CloseHandle(p);
        r
    }
}

/// Another process by id, for the Explorer menu's hand-off: its user SID, terminal session, integrity RID and image path. An unreadable token (a process of
/// a higher integrity level, say) is an error, and the caller refuses.
pub fn process_peer(pid: u32) -> Result<(String, u32, u32, PathBuf)> {
    // SAFETY: the handles are opened, used and closed here; the path buffer is passed with its length.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let r = (|| {
            let mut token = HANDLE::default();
            OpenProcessToken(p, TOKEN_QUERY, &mut token)?;
            let t = (token_sid(token), token_session(token), integrity_rid(token));
            let _ = CloseHandle(token);
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)?;
            Ok((t.0?, t.1?, t.2?, PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]))))
        })();
        let _ = CloseHandle(p);
        r
    }
}

/// The mandatory integrity level (the last component of the label SID): 8192 medium, 12288 high.
pub fn integrity_rid(token: HANDLE) -> Result<u32> {
    let buf = token_info(token, TokenIntegrityLevel)?;
    // SAFETY: as in `token_sid`.
    let s = sid_string(unsafe { (*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL)).Label.Sid })?;
    s.rsplit('-').next().and_then(|n| n.parse().ok()).ok_or_else(|| Error(format!("unexpected integrity label {s}")))
}

/// The integrity level of this process (see `integrity_rid`).
pub fn integrity() -> Result<u32> {
    with_own_token(integrity_rid).ok_or_else(|| Error("cannot open the process token".into()))?
}

/// Whether the Administrators group is enabled in this token (a filtered or restricted token has it "deny only"): a lab probe.
pub fn admin_enabled() -> bool {
    let mut sid = [0u32; 17]; // SECURITY_MAX_SID_SIZE is 68 bytes
    let mut size = 68u32;
    let psid = PSID(sid.as_mut_ptr() as *mut _);
    let mut member = BOOL(0);
    // SAFETY: `sid` is large enough for any well-known SID; a null token means the calling thread's effective token.
    unsafe {
        if CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(psid), &mut size).is_err() {
            return false;
        }
        CheckTokenMembership(None, psid, &mut member).is_ok() && member.as_bool()
    }
}

/// A process started with the `runas` verb.
pub struct Elevated(HANDLE);

// SAFETY: a process handle may be used from any thread.
unsafe impl Send for Elevated {}

impl Elevated {
    pub fn pid(&self) -> u32 {
        // SAFETY: the handle is ours and open.
        unsafe { GetProcessId(self.0) }
    }

    /// The exit code once the process has ended, else None.
    pub fn exit_code(&self) -> Option<u32> {
        let mut code = 0u32;
        // SAFETY: the handle is ours and open.
        unsafe { (WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 && GetExitCodeProcess(self.0, &mut code).is_ok()).then_some(code) }
    }
}

impl Drop for Elevated {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Starts `exe` elevated with a hidden window and returns its process. The one place that asks Windows for administrator rights (UAC, or
/// silently where `ConsentPromptBehaviorAdmin=0`).
pub fn run_elevated(exe: &Path, params: &str) -> Result<Elevated> {
    // This machine elevates without a prompt: a debug build or a test must never reach the API.
    if cfg!(debug_assertions) {
        return Err(Error(DEBUG_NO_ELEVATION.into()));
    }
    let file = wide(exe.as_os_str());
    let args = wide(std::ffi::OsStr::new(params));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: if params.is_empty() { PCWSTR::null() } else { PCWSTR(args.as_ptr()) },
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the file and parameter buffers outlive the call.
    unsafe { ShellExecuteExW(&mut sei) }.map_err(|e| Error(if (e.code().0 as u32 & 0xFFFF) == 1223 { UAC_CANCELLED.into() } else { e.message() }))?;
    if sei.hProcess.is_invalid() {
        return Err(Error("Windows started no process".into()));
    }
    Ok(Elevated(sei.hProcess))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_token_and_process_info() {
        let (sid, elevated, exe) = process_info(std::process::id()).unwrap();
        assert_eq!(sid, user_sid().unwrap());
        assert_eq!(elevated, is_elevated());
        assert_eq!(exe, std::env::current_exe().unwrap());
        assert_eq!(session().unwrap(), with_own_token(token_session).unwrap().unwrap());
        assert!(process_info(u32::MAX - 1).is_err());
    }

    #[test]
    fn own_token() {
        let sid = user_sid().unwrap();
        assert!(sid.starts_with("S-1-5-"), "{sid}");
        let rid = integrity().unwrap();
        assert!(rid >= 8192, "{rid}");
        if is_elevated() {
            assert!(rid >= 12288, "an elevated token has high integrity: {rid}");
        }
    }

    /// The exe is missing on purpose: if the debug guard were broken, this would fail with "file not found" instead of elevating.
    #[cfg(debug_assertions)]
    #[test]
    fn run_elevated_refuses_in_debug() {
        let e = run_elevated(Path::new(r"C:\uniinstaller-test-missing\none.exe"), "").err().unwrap();
        assert_eq!(e.0, DEBUG_NO_ELEVATION);
    }
}
