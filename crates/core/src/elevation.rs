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
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW};
use windows::Win32::Security::{
    CheckTokenMembership, CreateRestrictedToken, CreateWellKnownSid, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx, GetLengthSid, GetTokenInformation, IsTokenRestricted, LUA_TOKEN, PSID, RevertToSelf,
    SID_AND_ATTRIBUTES, SecurityImpersonation, SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_IMPERSONATE, TOKEN_MANDATORY_LABEL,
    TOKEN_APPCONTAINER_INFORMATION, TOKEN_GROUPS, TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenAppContainerSid, TokenCapabilities, TokenElevation, TokenIsAppContainer, TokenImpersonation, TokenIntegrityLevel, TokenPrimary, TokenPrivileges, TokenSessionId, TokenUser, WinBuiltinAdministratorsSid,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, GetProcessId, GetProcessMitigationPolicy, OpenProcess, ProcessRedirectionTrustPolicy, SetProcessMitigationPolicy, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, SetThreadToken,
    WaitForSingleObject,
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

/// The account name (no domain) of this process's user, from `LookupAccountSidW`: what Inno Setup's `GetUserName` wrote into its log.
pub fn user_name() -> Option<String> {
    use windows::Win32::Security::{LookupAccountSidW, SID_NAME_USE};
    with_own_token(|token| {
        let buf = token_info(token, TokenUser).ok()?;
        // SAFETY: the buffer holds a TOKEN_USER written by GetTokenInformation; the SID it points to lives in the same buffer. The name buffer is
        // passed with its length in characters.
        unsafe {
            let sid = (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid;
            let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
            let (mut nl, mut dl, mut kind) = (name.len() as u32, domain.len() as u32, SID_NAME_USE::default());
            LookupAccountSidW(PCWSTR::null(), sid, Some(PWSTR(name.as_mut_ptr())), &mut nl, Some(PWSTR(domain.as_mut_ptr())), &mut dl, &mut kind).ok()?;
            String::from_utf16(name.get(..nl as usize)?).ok()
        }
    })?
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

/// Whether `token` is an AppContainer (lowbox) token, and how many capability SIDs it carries (docs/signatures.md, roadmap 6b).
pub fn token_app_container(token: HANDLE) -> Result<(bool, u32)> {
    let (mut v, mut len) = (0u32, 0u32);
    // SAFETY: the output is a DWORD of the stated size.
    unsafe { GetTokenInformation(token, TokenIsAppContainer, Some(&mut v as *mut _ as *mut _), 4, &mut len) }?;
    if v == 0 {
        return Ok((false, 0));
    }
    let buf = token_info(token, TokenCapabilities)?;
    // SAFETY: the buffer holds a TOKEN_GROUPS written by GetTokenInformation.
    Ok((true, unsafe { (*(buf.as_ptr() as *const TOKEN_GROUPS)).GroupCount }))
}

/// This process's own `token_app_container`; an unreadable token reads as no container (a parent that asked for one then refuses the hello).
pub fn own_app_container() -> (bool, u32) {
    with_own_token(token_app_container).and_then(Result::ok).unwrap_or((false, 0))
}

/// The AppContainer SID of `token` as text, `None` for a token that is not a lowbox.
pub fn token_app_container_sid(token: HANDLE) -> Result<Option<String>> {
    let buf = token_info(token, TokenAppContainerSid)?;
    // SAFETY: the buffer holds a TOKEN_APPCONTAINER_INFORMATION; a null SID means no container.
    let sid = unsafe { (*(buf.as_ptr() as *const TOKEN_APPCONTAINER_INFORMATION)).TokenAppContainer };
    if sid.0.is_null() { Ok(None) } else { sid_string(sid).map(Some) }
}

/// The AppContainer SID of another process by id (read-only: query-limited access, token query); tests compare two workers with it.
pub fn process_app_container_sid(pid: u32) -> Result<Option<String>> {
    // SAFETY: the handles are opened, used and closed here.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let mut token = HANDLE::default();
        let r = OpenProcessToken(p, TOKEN_QUERY, &mut token).map_err(Error::from).and_then(|_| token_app_container_sid(token));
        if !token.is_invalid() {
            let _ = CloseHandle(token);
        }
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

/// Whether RedirectionGuard is on for this process (docs/redirection-guard.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guard {
    On,
    /// The policy could not be set or did not read back as enforce; the Win32 error (0 when only the read-back differed).
    Unavailable(u32),
}

/// From now on a DLL loaded by name comes from System32 only, never from the exe's own folder. Call it before `redirection_guard`: a guarded helper whose exe was
/// started through a junction made without rights (`%LOCALAPPDATA%\Uniinstaller` itself a junction, say) would otherwise fail its first lazy load (profapi.dll,
/// measured in lab `guard-junction`, docs/redirection-guard.md) because the loader's probe of the exe folder fails with 448 instead of "not found". Also closes
/// DLL planting next to the exe for everything loaded later.
pub fn system32_dlls_only() {
    // SAFETY: a process-wide flag with no pointers; the default search order only narrows.
    let _ = unsafe { windows::Win32::System::LibraryLoader::SetDefaultDllDirectories(windows::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

/// Turns on RedirectionGuard (`ProcessRedirectionTrustPolicy`, enforce) for this process: a junction made by a non-administrator can no longer be
/// traversed (error 448). IRREVERSIBLE for the process, and every child process inherits it: call it only as the first statement of an entry point
/// that starts no program needing the user's junctions, and never in a shared test process. Calling it again is harmless. The result is read back.
pub fn redirection_guard() -> Guard {
    let enforce = 1u32;
    // SAFETY: the buffer is a u32 of the stated size; the policy applies to this process only.
    let set = unsafe { SetProcessMitigationPolicy(ProcessRedirectionTrustPolicy, &enforce as *const u32 as *const _, 4) };
    if let Err(e) = set {
        return Guard::Unavailable(e.code().0 as u32 & 0xFFFF);
    }
    if redirection_flags(None) == Some(1) { Guard::On } else { Guard::Unavailable(0) }
}

/// The RedirectionGuard flags (bit 0 enforce, bit 1 audit) of this process (`None`) or of process `pid`; `None` when unreadable.
pub fn redirection_flags(pid: Option<u32>) -> Option<u32> {
    let mut flags = 0u32;
    // SAFETY: the process handle is opened, used and closed here; the buffer is a u32 of the stated size.
    unsafe {
        let (h, own) = match pid {
            None => (GetCurrentProcess(), true),
            Some(pid) => (OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?, false),
        };
        let r = GetProcessMitigationPolicy(h, ProcessRedirectionTrustPolicy, &mut flags as *mut u32 as *mut _, 4);
        if !own {
            let _ = CloseHandle(h);
        }
        r.ok().map(|_| flags)
    }
}

/// A token handle, closed on drop.
pub struct OwnedToken(pub HANDLE);

// SAFETY: a token handle may be used from any thread.
unsafe impl Send for OwnedToken {}
unsafe impl Sync for OwnedToken {}

impl Drop for OwnedToken {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The integrity RID of the low level (a process the user started may always lower itself).
pub const LOW_RID: u32 = 4096;

/// A primary token for the signature worker (docs/signatures.md), derived from this process's own token: Low integrity and a filtered token as UAC makes it
/// (Administrators deny-only, no privileges but the bypass of traverse checking). `CreateProcessAsUserW` accepts it without a privilege because it is a
/// restricted version of the caller's token. The result is read back: Low, not elevated, not restricted. Never raises rights.
// shortcut: no restricting SIDs: with Everyone, Users and RESTRICTED (also with Authenticated Users, Interactive, Local, Service and the logon SID) a native
// worker starts and verifies embedded signatures but the catalog lookup fails (the call to the cryptographic service gets error 1062), so a Low worker can
// still read the user's own files; this token is the lowbox base of the AppContainer worker (roadmap 6b) and the fallback when no container starts.
pub fn worker_token() -> Result<OwnedToken> {
    let step = |what: &str, e: windows::core::Error| Error(format!("{what}: {e}"));
    let mut admin = [0u32; 17]; // SECURITY_MAX_SID_SIZE is 68 bytes
    let mut size = 68u32;
    let (mut own, mut restricted, mut primary) = (HANDLE::default(), HANDLE::default(), HANDLE::default());
    // SAFETY: every buffer outlives its call; each handle is wrapped in `OwnedToken` right away; the label SID is freed with LocalFree.
    unsafe {
        CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(PSID(admin.as_mut_ptr() as *mut _)), &mut size).map_err(|e| step("CreateWellKnownSid", e))?;
        let disable = [SID_AND_ATTRIBUTES { Sid: PSID(admin.as_mut_ptr() as *mut _), Attributes: 0 }];
        OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY, &mut own).map_err(|e| step("OpenProcessToken", e))?;
        let own = OwnedToken(own);
        // LUA_TOKEN makes a filtered token like UAC's: DISABLE_MAX_PRIVILEGE alone keeps the source's elevated flag (measured in the lab)
        CreateRestrictedToken(own.0, DISABLE_MAX_PRIVILEGE | LUA_TOKEN, Some(&disable), None, None, &mut restricted).map_err(|e| step("CreateRestrictedToken", e))?;
        let restricted = OwnedToken(restricted);
        DuplicateTokenEx(restricted.0, TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT, None, SecurityImpersonation, TokenPrimary, &mut primary)
            .map_err(|e| step("DuplicateTokenEx", e))?;
        let primary = OwnedToken(primary);
        let text: Vec<u16> = format!("S-1-16-{LOW_RID}").encode_utf16().chain(Some(0)).collect();
        let mut label_sid = PSID::default();
        ConvertStringSidToSidW(PCWSTR(text.as_ptr()), &mut label_sid).map_err(|e| step("ConvertStringSidToSidW", e))?;
        let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: label_sid, Attributes: 0x20 } }; // SE_GROUP_INTEGRITY
        let len = std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(label_sid);
        let r = SetTokenInformation(primary.0, TokenIntegrityLevel, &label as *const _ as *const _, len);
        let _ = LocalFree(Some(HLOCAL(label_sid.0)));
        r.map_err(|e| step("SetTokenInformation(integrity)", e))?;
        let (rid, was) = (integrity_rid(primary.0)?, integrity_rid(own.0)?);
        if rid != LOW_RID || rid > was || token_elevated(primary.0) || IsTokenRestricted(primary.0).is_ok() {
            return Err(Error(format!("the worker token is not what was asked for (integrity {rid}, source {was})")));
        }
        Ok(primary)
    }
}

/// An impersonation copy of `t` (for `Impersonating`).
pub fn impersonation_copy(t: &OwnedToken) -> Result<OwnedToken> {
    let mut out = HANDLE::default();
    // SAFETY: the out handle is wrapped at once.
    unsafe { DuplicateTokenEx(t.0, TOKEN_QUERY | TOKEN_IMPERSONATE, None, SecurityImpersonation, TokenImpersonation, &mut out) }.map_err(|e| Error(format!("DuplicateTokenEx: {e}")))?;
    Ok(OwnedToken(out))
}

/// The calling thread runs as token `t` until the guard is dropped (every file call of this thread then runs with its rights). Not `Send`: it ends on the
/// thread that started it.
pub struct Impersonating(std::marker::PhantomData<*const ()>);

impl Impersonating {
    pub fn start(t: &OwnedToken) -> Result<Impersonating> {
        // SAFETY: a null thread means the calling thread; the token is an impersonation token.
        unsafe { SetThreadToken(None, Some(t.0)) }.map_err(|e| Error(format!("SetThreadToken: {e}")))?;
        Ok(Impersonating(std::marker::PhantomData))
    }
}

impl Drop for Impersonating {
    fn drop(&mut self) {
        // SAFETY: no arguments.
        let _ = unsafe { RevertToSelf() };
    }
}

/// How many privileges of `token` are enabled besides the bypass of traverse checking (a unit test's probe).
pub fn enabled_privileges(token: HANDLE) -> Result<usize> {
    let buf = token_info(token, TokenPrivileges)?;
    // SAFETY: the buffer holds a TOKEN_PRIVILEGES written by GetTokenInformation: a count and that many entries.
    let tp = unsafe { &*(buf.as_ptr() as *const TOKEN_PRIVILEGES) };
    // SAFETY: `PrivilegeCount` entries follow the header in the same buffer.
    let all = unsafe { std::slice::from_raw_parts(tp.Privileges.as_ptr(), tp.PrivilegeCount as usize) };
    // SE_PRIVILEGE_ENABLED is 2; SeChangeNotifyPrivilege has the LUID 23
    Ok(all.iter().filter(|p| p.Attributes.0 & 2 != 0 && p.Luid.LowPart != 23).count())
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

    /// The worker token (docs/signatures.md): Low, filtered, no privileges, Administrators deny-only, restricted exactly when asked; an impersonating
    /// thread really runs as it and reverts on drop.
    #[test]
    fn worker_token_is_low_and_impersonation_reverts() {
        {
            let t = worker_token().unwrap();
            assert_eq!(integrity_rid(t.0).unwrap(), LOW_RID);
            assert!(!token_elevated(t.0));
            assert_eq!(enabled_privileges(t.0).unwrap(), 0);
            assert_eq!(token_sid(t.0).unwrap(), user_sid().unwrap());
            let imp = impersonation_copy(&t).unwrap();
            let before = admin_enabled();
            {
                let _g = Impersonating::start(&imp).unwrap();
                assert!(!admin_enabled(), "Administrators is deny-only under the worker token");
            }
            assert_eq!(admin_enabled(), before, "the thread is back on the process token");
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
