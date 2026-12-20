//! uni-lab: lab-only driver over `uni_core::ops`, run inside Windows Sandbox by `lab/guest/run.ps1`. Never shipped.
//! Every command except `check` needs the fixture sandbox (`UNIINSTALLER_SANDBOX`) or a Windows Sandbox guest.
mod mention_trail;
mod volume_quarantine;

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;
use uni_core::env::{Env, SANDBOX_VAR};
use uni_core::model::{EvidenceCode, ForceCheck, Group, Plan, SeenEntry, SeenItem};
use uni_core::native::RunOptions;
use uni_core::helper::{self, Client, Reply, Request};
use uni_core::{elevation, force, inventory, ops, paths, startup, store, trace};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::System::WindowsProgramming::GetUserNameW;
use windows::core::PWSTR;

const GUEST_USER: &str = "WDAGUtilityAccount";
const LAB_VAR: &str = "UNIINSTALLER_LAB";
const LAB_MARKER: &str = ".uniinstaller-lab";
const REFUSED: i32 = 2;
const CRASH_CODE: u32 = 99;
/// `force` found the path Listed or Refused: the check result is printed instead of an operation.
const CHECK_REFUSED: i32 = 3;
const USAGE: &str = "usage: uni-lab check | volume-fixture <phase> <letter> <marker> <spare> <spare-marker> | mention-fixture | store-probe <op> <out-dir> | helper-serve <pipe> <nonce> | helper-client <pipe> <nonce> <server-pid> <op> <out-dir> [<target-type>,...|remove-package|reconcile|reinstall|restore-data|reprovision|components-list|component-details=<feature|update>=<name>|prov-info=<app-id>|deprovision=<app-id>=<full-name>|deprovision-loss=<app-id>=<full-name>] [--point=<app-id>] | remove-package <op> [--no-keep-data] [--crash-after-keep] | reconcile <op> | reinstall <op> [--with-data] | pkg-state <family> [<op>] | non-removable | provisioned | prov-state <family> | deprovision <app-id> <full-name> [--loss-ok] [--hidden-ok] [--crash-after-intent] | reprovision <op> | prov-reconcile <op> | restore-items <op> <candidate-id>... | list | trace <installer> | begin <app-id> | force <path> <name> [--publisher <p>] [--run] | native <op> [--quiet] [--via-manager] | batch [--quiet] [--managers] <name>... | scan <op> | apply <op> default|default+reverts|default+system|unblocked [--crash-after-first-move] | holders <op> | close-retry <op> | restore <op> | purge <op> | show <op> | startup list | startup set <id> on|off | startup delete <id>... | sig [--container|--low] [--fresh] <file>... | sig-control <file>... | sig-contain <container|low> <action>... | sig-worker <pipe> | sig-probe-worker <pipe> | sig-spawn-diag | sig-container-remove | policy <pid>|self | spawn-medium [--window] <exe> [<arg>...] | location <exe> | plant <link> <target> | set-aumid <lnk> <id> | guard-probe <out-dir> | guard-child <path>";

/// Pure. The token user must be the Windows Sandbox account (it exists disabled on a normal host) and
/// UNIINSTALLER_LAB must name a local folder with the lab marker (explicit intent, not a location proof).
fn check_guest(user: &str, lab: Option<OsString>) -> Result<(), String> {
    if !user.eq_ignore_ascii_case(GUEST_USER) {
        return Err(format!("not a Windows Sandbox guest (token user is '{user}')"));
    }
    let lab = lab.ok_or(format!("{LAB_VAR} is not set"))?;
    let p = PathBuf::from(&lab);
    if lab.is_empty() || !paths::is_local_abs(&p) || paths::look(&p.join(LAB_MARKER)) != paths::Look::File {
        return Err(format!("{LAB_VAR} must be a local absolute folder containing {LAB_MARKER}"));
    }
    Ok(())
}

/// The process token's user (GetUserNameW), never %USERNAME%. Empty on failure, which fails the check.
fn token_user() -> String {
    let mut buf = [0u16; 257];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` outlives the call and `len` holds its capacity in characters.
    match unsafe { GetUserNameW(Some(PWSTR(buf.as_mut_ptr())), &mut len) } {
        Ok(()) => String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]),
        Err(_) => String::new(),
    }
}

/// Fixture sandbox when UNIINSTALLER_SANDBOX is set (same rule as the GUI and `uni`); otherwise the real system, guest only. The guest
/// is elevated, so, like every elevated process, it works only on the protected store (`store::open`, docs/elevation.md).
fn lab_env(cmd: &str) -> Result<Env, String> {
    if std::env::var_os(SANDBOX_VAR).is_some() {
        return Env::from_process_env().map_err(|e| e.0);
    }
    check_guest(&token_user(), std::env::var_os(LAB_VAR))?;
    // The guest may remove and restore firewall rules through WMI before `firewall::ENABLED` flips (docs/firewall.md); outside the guest nothing sets this.
    uni_core::firewall::allow_in_guest();
    // The guest offers look-alike folders as removable rows before `lookalike::OFFER` flips (docs/lookalike-names.md "The switch"); the same guest check.
    uni_core::lookalike::allow_in_guest();
    let env = Env::system().map_err(|e| e.0)?;
    // Only the volume fixture also runs under a restricted medium guest token.
    if cmd == "volume-fixture" && !elevation::is_elevated() {
        return Ok(env);
    }
    store::open(&env).map_err(|e| e.0)
}

/// The commands that run the product's own flows with RedirectionGuard on, as the helper does (docs/redirection-guard.md): the guard is turned on right after the
/// guard of the lab (`lab_env`), before the first path is read. The rest start programs of the guest (uninstallers, installers, tools: children inherit the guard) or
/// are probes that turn it on themselves or never need it.
const GUARDED: &[&str] = &["volume-fixture", "mention-fixture", "begin", "force", "scan", "apply", "holders", "close-retry", "restore", "restore-items", "purge", "remove-package", "reconcile", "reinstall", "startup", "deprovision", "reprovision", "prov-reconcile"];
#[cfg(test)]
const UNGUARDED: &[&str] = &[
    "check", "list", "trace", "native", "batch", "show", "pkg-state", "non-removable", "provisioned", "prov-state", "sig", "sig-control", "sig-contain", "sig-worker", "sig-probe-worker", "sig-spawn-diag", "sig-container-remove",
    "store-probe", "helper-serve", "helper-client", "policy", "spawn-medium", "location", "plant", "set-aumid", "guard-probe", "guard-child",
];

fn guarded(cmd: &str) -> bool {
    GUARDED.contains(&cmd)
}

/// A process of the guest started with the standard user's token of `lowtoken` (Medium integrity, Administrators deny-only, no privileges): a primary copy of
/// this process's own token, which `CreateProcessAsUserW` accepts without a privilege. What every elevated guest process is not: the Restart Manager holders
/// of `nsis-user`, the maker of a junction (RedirectionGuard trusts what an administrator made). `wait` waits (60 s) and returns the exit code.
fn spawn_medium(exe: &std::path::Path, args: &[String], window: bool, hidden: bool, wait: bool) -> Result<(u32, Option<u32>, serde_json::Value), String> {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{DETACHED_PROCESS, CreateProcessAsUserW, GetExitCodeProcess, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW, WaitForSingleObject};
    use windows::core::PCWSTR;
    let own = lowtoken::own()?;
    let tok = if window { lowtoken::window_primary(own.0)? } else { lowtoken::restricted_primary(own.0, 8192)? };
    let info = serde_json::json!({ "elevated": elevation::token_elevated(tok.0), "integrity": elevation::integrity_rid(tok.0).ok() });
    let w = |s: &std::ffi::OsStr| -> Vec<u16> { std::os::windows::ffi::OsStrExt::encode_wide(s).chain(Some(0)).collect() };
    let mut line = uni_core::command::quote_arg(&exe.to_string_lossy());
    for a in args {
        line.push(' ');
        line.push_str(&uni_core::command::quote_arg(a));
    }
    let (exe_w, mut cmd_w, mut desktop) = (w(exe.as_os_str()), w(std::ffi::OsStr::new(&line)), w(std::ffi::OsStr::new(r"winsta0\default")));
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desktop.as_mut_ptr()), ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    // A lower-integrity console worker cannot use the guest runner's console (0xC0000142).
    let flags = if hidden { DETACHED_PROCESS } else { PROCESS_CREATION_FLAGS(0) };
    // SAFETY: every buffer outlives the call; the process and thread handles are closed below; the token is a restricted copy of our own.
    unsafe {
        CreateProcessAsUserW(Some(tok.0), PCWSTR(exe_w.as_ptr()), Some(PWSTR(cmd_w.as_mut_ptr())), None, None, false, flags, None, PCWSTR::null(), &si, &mut pi)
            .map_err(|e| format!("CreateProcessAsUserW: {e}"))?;
        let _ = CloseHandle(pi.hThread);
        let mut code = None;
        if wait && WaitForSingleObject(pi.hProcess, 60_000) == WAIT_OBJECT_0 {
            let mut c = 0u32;
            if GetExitCodeProcess(pi.hProcess, &mut c).is_ok() {
                code = Some(c);
            }
        }
        let _ = CloseHandle(pi.hProcess);
        Ok((pi.dwProcessId, code, info))
    }
}

/// `plant <link> <target>`: a junction made by the standard user's token (what any program of a standard user can do), so RedirectionGuard counts it untrusted.
/// Prints `{integrity, elevated, adminEnabled, exit, created}`; `adminEnabled` is read from the same derivation under impersonation.
fn plant(link: &str, target: &str) -> Result<i32, String> {
    let (link, target) = (std::path::Path::new(link), std::path::Path::new(target));
    if !paths::is_local_abs(link) || !paths::is_local_abs(target) {
        return Err("plant needs two local absolute paths".into());
    }
    let own = lowtoken::own()?;
    let imp = lowtoken::restricted(own.0, 8192)?;
    let admin_enabled = {
        let _g = lowtoken::Impersonating::start(&imp)?;
        elevation::admin_enabled()
    };
    // in-process, on a thread that impersonates the standard user: no child process (a console program under that token fails to start in the guest, 0xC0000142)
    let made = {
        let _g = lowtoken::Impersonating::start(&imp)?;
        paths::make_mount_point(link, target)
    };
    let mut info = serde_json::json!({ "elevated": elevation::token_elevated(imp.0), "integrity": elevation::integrity_rid(imp.0).ok() });
    info["error"] = made.as_ref().err().map(|e| e.to_string()).into();
    let code = Some(if made.is_ok() { 0 } else { 1 });
    info["adminEnabled"] = admin_enabled.into();
    info["exit"] = code.into();
    info["created"] = (paths::look_link(link) == paths::Look::Dir).into();
    println!("{}", pretty(&info)?);
    Ok(if code == Some(0) { 0 } else { 1 })
}

/// `guard-probe <out-dir>` (docs/redirection-guard.md, rule 39): two junctions to the same folder, one made by the standard user's token and one by this
/// (elevated administrator) process; what each read gives before and after the guard is turned on in this process, and what the guard's own contract says
/// (it cannot be turned off, a junction can still be deleted, a child inherits it). Writes `guard-probe.json`.
fn guard_probe(out_dir: &str) -> Result<i32, String> {
    use std::process::Command;
    let base = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("no LOCALAPPDATA")?).join("LabGuardProbe");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let etc = std::path::Path::new(&std::env::var_os("SystemRoot").ok_or("no SystemRoot")?).join(r"System32\drivers\etc");
    let (user, admin) = (base.join("userlink"), base.join("adminlink"));
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    // the user's junction through `plant` (the standard user's token); the administrator's by this process
    let planted = Command::new(&me).arg("plant").arg(&user).arg(&etc).output().map_err(|e| e.to_string())?;
    let plant_json: serde_json::Value = serde_json::from_slice(&planted.stdout).unwrap_or(serde_json::Value::Null);
    paths::make_junction(&admin, &etc).map_err(|e| e.to_string())?;
    let read = |p: &std::path::Path| -> serde_json::Value {
        match std::fs::metadata(p.join("hosts")) {
            Ok(_) => "ok".into(),
            Err(e) => e.raw_os_error().map_or_else(|| format!("{:?}", e.kind()), |c| c.to_string()).into(),
        }
    };
    let mut v = serde_json::json!({ "plant": plant_json, "beforeUser": read(&user), "beforeAdmin": read(&admin) });
    let g = elevation::redirection_guard();
    v["guard"] = format!("{g:?}").into();
    v["flags"] = elevation::redirection_flags(None).into();
    v["userRead"] = read(&user);
    v["adminRead"] = read(&admin);
    v["userPresent"] = format!("{:?}", paths::look(&user.join("hosts"))).into();
    let want = paths::canonical(&etc).map_err(|e| e.to_string())?.join("hosts");
    v["userCanonical"] = (paths::canonical(&user.join("hosts")).ok().as_deref() == Some(want.as_path())).into();
    // a child of this guarded process: the same read, through this exe (guard-child)
    let child = Command::new(&me).arg("guard-child").arg(user.join("hosts")).output().map_err(|e| e.to_string())?;
    v["childRead"] = serde_json::from_slice::<serde_json::Value>(&child.stdout).ok().map_or(serde_json::Value::Null, |c| c["code"].clone());
    v["linkRemovable"] = std::fs::remove_dir(&user).is_ok().into();
    let off = 0u32;
    // SAFETY: a u32 policy buffer of the stated size, for this process.
    v["offRefused"] = unsafe { windows::Win32::System::Threading::SetProcessMitigationPolicy(windows::Win32::System::Threading::ProcessRedirectionTrustPolicy, &off as *const u32 as *const _, 4) }.is_err().into();
    let _ = std::fs::remove_dir(&admin);
    std::fs::write(std::path::Path::new(out_dir).join("guard-probe.json"), pretty(&v)?).map_err(|e| e.to_string())?;
    Ok(0)
}

/// A standard user's view of this process's token, built in-process (no `runas`: SAFER "Basic User" keeps the guest's elevated flag and High
/// integrity, docs/bugs-lab.md): a copy with the Administrators group deny-only, every privilege removed and the integrity level set to `rid`
/// (Medium is 8192). It only ever lowers: a result above the source's level is refused. Guest-only tool; the host never runs it outside
/// the unit test, which lowers privileges and writes nothing.
mod lowtoken {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
    use windows::Win32::Security::{
        CreateRestrictedToken, CreateWellKnownSid, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx, GetLengthSid, LUA_TOKEN, PSID, RevertToSelf, SID_AND_ATTRIBUTES,
        SecurityImpersonation, SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_MANDATORY_LABEL,
        TOKEN_QUERY, TokenImpersonation, TokenIntegrityLevel, TokenPrimary, WinBuiltinAdministratorsSid,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken, SetThreadToken};
    use windows::core::PCWSTR;

    /// A token handle, closed on drop.
    pub struct Token(pub HANDLE);

    impl Drop for Token {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    /// The token of this process, opened for what `restricted` needs.
    pub fn own() -> Result<Token, String> {
        let mut h = HANDLE::default();
        // SAFETY: the handle is returned to the caller, who owns it.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY, &mut h) }.map_err(|e| format!("OpenProcessToken: {e}"))?;
        Ok(Token(h))
    }

    /// The thread's token is `t` until the guard is dropped (every file call of this thread then runs as that token).
    pub struct Impersonating;

    impl Impersonating {
        pub fn start(t: &Token) -> Result<Impersonating, String> {
            // SAFETY: a null thread means the calling thread; the token is an impersonation token.
            unsafe { SetThreadToken(None, Some(t.0)) }.map_err(|e| format!("SetThreadToken: {e}"))?;
            Ok(Impersonating)
        }
    }

    impl Drop for Impersonating {
        fn drop(&mut self) {
            // SAFETY: no arguments.
            let _ = unsafe { RevertToSelf() };
        }
    }

    /// An impersonation token derived from `source`: Administrators deny-only, privileges removed, integrity `rid`.
    pub fn restricted(source: HANDLE, rid: u32) -> Result<Token, String> {
        build(source, rid, false)
    }

    /// The same as a primary token, for `CreateProcessAsUserW` (a restricted version of the caller's token needs no privilege there).
    pub fn restricted_primary(source: HANDLE, rid: u32) -> Result<Token, String> {
        build(source, rid, true)
    }

    /// The guest runner's default DACL gives Administrators full access. A filtered Medium user cannot use that ACE
    /// for the objects it creates. Limit the default ACL of this synthetic window's new objects to the same user and SYSTEM.
    pub fn window_primary(source: HANDLE) -> Result<Token, String> {
        use uni_core::elevation;
        use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
        use windows::Win32::Security::{GetSecurityDescriptorDacl, PSECURITY_DESCRIPTOR, TOKEN_DEFAULT_DACL, TokenDefaultDacl};

        let token = restricted_primary(source, 8192)?;
        if elevation::token_elevated(token.0) || elevation::enabled_privileges(token.0).map_err(|e| e.0)? != 0 {
            return Err("the window token is not restricted".into());
        }
        let sid = elevation::token_sid(token.0).map_err(|e| e.0)?;
        let text: Vec<u16> = format!("D:(A;;GA;;;SY)(A;;GA;;;{sid})").encode_utf16().chain(Some(0)).collect();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the ACL points into descriptor until SetTokenInformation copies it. Free the descriptor also on failure.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(text.as_ptr()), SDDL_REVISION_1, &mut descriptor, None).map_err(|e| e.to_string())?;
            let mut acl = TOKEN_DEFAULT_DACL::default();
            let mut present = windows::core::BOOL::default();
            let result = GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl.DefaultDacl, &mut windows::core::BOOL::default())
                .map_err(|e| e.to_string())
                .and_then(|_| {
                    if !present.as_bool() || acl.DefaultDacl.is_null() {
                        return Err("missing window ACL".to_string());
                    }
                    SetTokenInformation(token.0, TokenDefaultDacl, &acl as *const _ as *const c_void, std::mem::size_of_val(&acl) as u32).map_err(|e| e.to_string())
                });
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
            result?;
        }
        Ok(token)
    }

    fn build(source: HANDLE, rid: u32, primary: bool) -> Result<Token, String> {
        let step = |what: &str, e: windows::core::Error| format!("{what}: {e}");
        let mut admin = [0u32; 17]; // SECURITY_MAX_SID_SIZE is 68 bytes
        let mut size = 68u32;
        let admin_sid = PSID(admin.as_mut_ptr() as *mut c_void);
        let (mut restricted, mut imp) = (HANDLE::default(), HANDLE::default());
        // SAFETY: every buffer outlives the calls; the handles are wrapped in `Token` right away; the label SID is freed with LocalFree.
        unsafe {
            CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(admin_sid), &mut size).map_err(|e| step("CreateWellKnownSid", e))?;
            let disable = [SID_AND_ATTRIBUTES { Sid: admin_sid, Attributes: 0 }];
            // LUA_TOKEN makes a filtered (limited) token like UAC's: DISABLE_MAX_PRIVILEGE alone keeps the source's elevated flag (measured in the guest)
            CreateRestrictedToken(source, DISABLE_MAX_PRIVILEGE | LUA_TOKEN, Some(&disable), None, None, &mut restricted).map_err(|e| step("CreateRestrictedToken", e))?;
            let restricted = Token(restricted);
            let (access, kind) = if primary { (TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT | TOKEN_DUPLICATE, TokenPrimary) } else { (TOKEN_QUERY | TOKEN_IMPERSONATE | TOKEN_ADJUST_DEFAULT | TOKEN_DUPLICATE, TokenImpersonation) };
            DuplicateTokenEx(restricted.0, access, None, SecurityImpersonation, kind, &mut imp).map_err(|e| step("DuplicateTokenEx", e))?;
            let imp = Token(imp);
            // The integrity level: lowering needs no privilege, raising is refused by Windows (and below).
            let text: Vec<u16> = format!("S-1-16-{rid}").encode_utf16().chain(Some(0)).collect();
            let mut label_sid = PSID::default();
            ConvertStringSidToSidW(PCWSTR(text.as_ptr()), &mut label_sid).map_err(|e| step("ConvertStringSidToSidW", e))?;
            let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: label_sid, Attributes: 0x20 } }; // SE_GROUP_INTEGRITY
            let len = std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(label_sid);
            let r = SetTokenInformation(imp.0, TokenIntegrityLevel, &label as *const _ as *const c_void, len);
            let _ = LocalFree(Some(HLOCAL(label_sid.0)));
            r.map_err(|e| step("SetTokenInformation(integrity)", e))?;
            let rid_of = |t: HANDLE| uni_core::elevation::integrity_rid(t).map_err(|e| e.0);
            let (got, was) = (rid_of(imp.0)?, rid_of(source)?);
            if got != rid || got > was {
                return Err(format!("the token has integrity {got}, wanted {rid}, the source has {was}"));
            }
            Ok(imp)
        }
    }
}

/// What a standard user's token (Medium integrity, Administrators deny-only, no privileges, built in-process by `lowtoken`) can do to the
/// protected store the elevated flow just used: every write must fail and the manifest must stay readable. The probe runs on the thread
/// under that token and records the token's own `elevated`, `adminEnabled` and `integrity`, so rule 20 can refuse a probe that was not
/// a medium client. Guest only (the guest check is the first line); it never creates the store (`store::dir` only resolves the path) and
/// never calls `lab_env`. Writes `store-probe.json` into `out_dir` after it has reverted to the process token.
fn store_probe(op: &str, out_dir: &str) -> Result<i32, String> {
    use std::os::windows::fs::OpenOptionsExt;
    check_guest(&token_user(), std::env::var_os(LAB_VAR))?;
    ops::valid_op_id(op).map_err(|e| e.0)?;
    let writable = |dir: &std::path::Path| {
        let probe = dir.join(format!("probe-{}.txt", std::process::id()));
        let ok = std::fs::write(&probe, b"probe").is_ok();
        if ok {
            let _ = std::fs::remove_file(&probe);
        }
        ok
    };
    let mut v = serde_json::json!({ "user": token_user() });
    let mut error: Option<String> = None;
    // Everything that needs the process token happens before the impersonation.
    let dir = Env::system().and_then(|env| store::dir(&env)).map_err(|e| error = Some(e.0)).ok();
    let own = lowtoken::own()?;
    match lowtoken::restricted(own.0, 8192) {
        Err(e) => error = Some(e),
        Ok(tok) => {
            v["sid"] = elevation::token_sid(tok.0).ok().into();
            v["elevated"] = elevation::token_elevated(tok.0).into();
            v["integrity"] = elevation::integrity_rid(tok.0).ok().into();
            match lowtoken::Impersonating::start(&tok) {
                Err(e) => error = Some(e),
                Ok(guard) => {
                    v["adminEnabled"] = elevation::admin_enabled().into(); // the calling thread's token
                    if let Some(dir) = &dir {
                        let manifest = dir.join("operations").join(op).join("manifest.json");
                        v["rootWritable"] = dir.parent().is_some_and(writable).into();
                        v["userDirWritable"] = writable(dir).into();
                        v["manifestWritable"] = std::fs::OpenOptions::new().append(true).open(&manifest).is_ok().into();
                        v["manifestDacWritable"] = std::fs::OpenOptions::new().access_mode(0x0004_0000).open(&manifest).is_ok().into(); // WRITE_DAC
                        v["manifestReadable"] = std::fs::read(&manifest).is_ok().into();
                        v["manifestOwner"] = match store::sd_report(&manifest) {
                            Ok(r) => r.owner.into(),
                            Err(e) => format!("unreadable: {e}").into(),
                        };
                    }
                    drop(guard);
                }
            }
        }
    }
    v["error"] = error.into();
    std::fs::write(std::path::Path::new(out_dir).join("store-probe.json"), pretty(&v)?).map_err(|e| e.to_string())?;
    Ok(0)
}

/// The helper as the guest's elevated administrator, exactly as the GUI's grant starts it (real mode: `helper::run_main` checks that this
/// process is elevated, same account, and opens the protected store). Guest only. Runs until its client leaves; the exit code is the helper's.
fn helper_serve(pipe: &str, nonce: &str) -> Result<i32, String> {
    check_guest(&token_user(), std::env::var_os(LAB_VAR))?;
    // The first thing after the guard of the lab, as in the product's `--helper` branch.
    elevation::system32_dlls_only();
    let g = elevation::redirection_guard();
    eprintln!("redirection guard: {g:?}");
    let sid = elevation::user_sid().map_err(|e| e.0)?;
    let args: Vec<String> = ["--pipe", pipe, "--nonce", nonce, "--client-sid", &sid].iter().map(|s| s.to_string()).collect();
    std::process::exit(helper::run_main(&args, env!("CARGO_PKG_VERSION")));
}

/// A client of the helper that is a standard user: the pipe work runs on a thread under the medium-integrity, non-administrator token of
/// `lowtoken` (the property the owner's machine needs: a medium client talking to a high-integrity helper). It records that token's `elevated`,
/// `adminEnabled` and `integrity`, whether it connected (`hello` is the helper's version), then asks the helper to restore `op`. Never calls
/// `lab_env` or `store::open`. Writes `helper-client.json` and `op-restore.json` after it has reverted to the process token.
/// With `kinds` (target types such as `service,task`) it first restores just those items, bound to the records in `<out-dir>\op-rescan.json` (else `op-apply.json`)
/// (the guest's copy of the rescan or apply result: the client cannot read the protected store), and writes the answer as `op-restore-items.json`.
/// With `point` (`--point=<app id>`) it is a session of its own, run while the program is still installed (the helper refuses an id it does not know):
/// it only asks for a restore point (docs/restore-point.md), restores nothing, and writes `helper-point.json` (`restorePoint`, `error`) instead of
/// `helper-client.json`. Any outcome that is an answer, not a crash, is a result to report, so it never sets `error`.
fn helper_client(pipe: &str, nonce: &str, server_pid: &str, op: &str, out_dir: &str, kinds: Option<&str>, point: Option<&str>) -> Result<i32, String> {
    check_guest(&token_user(), std::env::var_os(LAB_VAR))?;
    ops::valid_op_id(op).map_err(|e| e.0)?;
    let server_pid: u32 = server_pid.parse().map_err(|_| "the server pid is not a number".to_string())?;
    let own = lowtoken::own()?;
    let mut v = serde_json::json!({ "user": token_user() });
    // the server's RedirectionGuard flags, read under this process's own token (a Medium client cannot open the elevated server) before the impersonation.
    // The client starts right after the server, so the guard may not be on yet: wait up to 10 s for the helper's first act (a helper that never sets it stays 0 and fails).
    let wait = std::time::Instant::now() + Duration::from_secs(10);
    let flags = loop {
        let f = elevation::redirection_flags(Some(server_pid));
        if f.is_some_and(|f| f != 0) || std::time::Instant::now() >= wait {
            break f;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    v["helperGuard"] = flags.into();
    let (mut error, mut restored): (Option<String>, Option<uni_core::model::Operation>) = (None, None);
    let mut by_item: Option<uni_core::model::Operation> = None;
    let mut prov_facts: Option<uni_core::model::ProvisionFacts> = None;
    let pkg = kinds.and_then(|k| package_request(k, op));
    let restore_data = kinds == Some("restore-data");
    // `hello`: connect, say Hello and ask for nothing (the helper started through a junction, docs/redirection-guard.md rule 39)
    let hello_only = kinds == Some("hello");
    let chosen = match kinds.filter(|_| pkg.is_none() && !restore_data && !hello_only) {
        Some(k) => {
            // the newest copy of the operation the guest holds: the rescan after the apply, else the apply itself
            let dir = std::path::Path::new(out_dir);
            let file = match paths::look(&dir.join("op-rescan.json")) {
                paths::Look::File => "op-rescan.json",
                paths::Look::Unknown => return Err("op-rescan.json: cannot look at it".into()),
                _ => "op-apply.json",
            };
            let text = std::fs::read_to_string(dir.join(file)).map_err(|e| format!("{file}: {e}"))?;
            Some(items_of_kinds(&text, k)?)
        }
        None => None,
    };
    match lowtoken::restricted(own.0, 8192) {
        Err(e) => error = Some(e),
        Ok(tok) => {
            v["elevated"] = elevation::token_elevated(tok.0).into();
            v["integrity"] = elevation::integrity_rid(tok.0).ok().into();
            match lowtoken::Impersonating::start(&tok) {
                Err(e) => error = Some(e),
                Ok(guard) => {
                    v["adminEnabled"] = elevation::admin_enabled().into(); // the calling thread's token
                    let deadline = std::time::Instant::now() + Duration::from_secs(30);
                    match Client::connect(pipe, nonce, server_pid, deadline, &mut || true) {
                        Err(e) => error = Some(format!("connect: {}", e.0)),
                        Ok(mut c) => {
                            v["hello"] = c.version.clone().into();
                            if let Some(app_id) = point {
                                match c.call(&Request::RestorePoint { app_ids: vec![app_id.to_string()] }) {
                                    Ok(Reply::Point { point }) => v["restorePoint"] = serde_json::to_value(&point).map_err(|e| e.to_string())?,
                                    Ok(Reply::Error { message }) => error = Some(format!("restore point: {message}")),
                                    Ok(other) => error = Some(format!("unexpected answer: {other:?}")),
                                    Err(e) => error = Some(format!("restore point call: {e}")),
                                }
                            }
                            if error.is_some() || point.is_some() || hello_only {
                                // a failed point, or a point-only session: no restores
                            } else if restore_data {
                                // The kept data folder of a package, bound to the record the helper shows now (a settled operation's `Reconcile` changes nothing).
                                match c.call(&Request::Reconcile { op_id: op.into() }) {
                                    Ok(Reply::Op { op: shown }) => match data_seen(&shown) {
                                        Some(items) => match c.call(&Request::RestoreItems { op_id: op.into(), items }) {
                                            Ok(Reply::Op { op }) => by_item = Some(*op),
                                            Ok(Reply::Error { message }) => error = Some(message),
                                            Ok(other) => error = Some(format!("unexpected answer: {other:?}")),
                                            Err(e) => error = Some(format!("call: {e}")),
                                        },
                                        None => error = Some("no kept data item in the operation".into()),
                                    },
                                    Ok(Reply::Error { message }) => error = Some(message),
                                    Ok(other) => error = Some(format!("unexpected answer: {other:?}")),
                                    Err(e) => error = Some(format!("call: {e}")),
                                }
                            } else if let Some(req) = &pkg {
                                match c.call(req) {
                                    Ok(Reply::Op { op }) => by_item = Some(*op),
                                    Ok(Reply::Provision { facts }) => prov_facts = Some(*facts),
                                    Ok(Reply::Components { list }) => v["components"] = serde_json::to_value(&*list).map_err(|e| e.to_string())?,
                                    Ok(Reply::ComponentDetails { details }) => v["componentDetails"] = serde_json::to_value(&*details).map_err(|e| e.to_string())?,
                                    Ok(Reply::Error { message }) => error = Some(message),
                                    Ok(other) => error = Some(format!("unexpected answer: {other:?}")),
                                    Err(e) => error = Some(format!("call: {e}")),
                                }
                            } else if let Some(items) = chosen {
                                match c.call(&Request::RestoreItems { op_id: op.into(), items }) {
                                    Ok(Reply::Op { op }) => by_item = Some(*op),
                                    Ok(Reply::Error { message }) => error = Some(format!("restore items: {message}")),
                                    Ok(other) => error = Some(format!("unexpected answer: {other:?}")),
                                    Err(e) => error = Some(format!("call: {e}")),
                                }
                            }
                            if error.is_none() && pkg.is_none() && !restore_data && point.is_none() && !hello_only {
                                match c.call(&Request::Restore { op_id: op.into() }) {
                                    Ok(Reply::Op { op }) => restored = Some(*op),
                                    Ok(Reply::Error { message }) => error = Some(format!("restore: {message}")),
                                    Ok(other) => error = Some(format!("unexpected answer: {other:?}")),
                                    Err(e) => error = Some(format!("call: {e}")),
                                }
                            }
                        }
                    }
                    drop(guard);
                }
            }
        }
    }
    v["error"] = error.clone().into();
    let out = std::path::Path::new(out_dir);
    if let Some(op) = &by_item {
        let name = if pkg.is_some() || restore_data { format!("op-{}.json", kinds.map(|k| k.split('=').next().unwrap_or(k)).unwrap_or("package")) } else { "op-restore-items.json".to_string() };
        std::fs::write(out.join(name), pretty(op)?).map_err(|e| e.to_string())?;
    }
    if let Some(f) = &prov_facts {
        std::fs::write(out.join("prov-info.json"), pretty(f)?).map_err(|e| e.to_string())?;
    }
    if let Some(op) = &restored {
        std::fs::write(out.join("op-restore.json"), pretty(op)?).map_err(|e| e.to_string())?;
    }
    std::fs::write(out.join(if point.is_some() { "helper-point.json" } else { "helper-client.json" }), pretty(&v)?).map_err(|e| e.to_string())?;
    Ok(if error.is_none() { 0 } else { 1 })
}

/// The kept data folder of a package operation as the user would have seen it: the item whose backup is a family folder.
fn data_seen(op: &uni_core::model::Operation) -> Option<Vec<SeenItem>> {
    let fam = uni_core::msix::family_of_id(&op.app.id)?;
    let i = op.items.iter().find(|i| i.quarantine.is_some() && matches!(&i.target, uni_core::model::Target::Path { path, .. } if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(fam))))?;
    Some(vec![SeenItem { id: i.candidate_id.clone(), at_ms: i.at_ms }])
}

/// The package request a `helper-client` kind stands for (`remove-package`, `remove-package-nokeep`, `reconcile`, `reinstall`,
/// `reinstall-data`); any other kind is a list of item types for `RestoreItems`.
fn package_request(kind: &str, op: &str) -> Option<Request> {
    let op_id = op.to_string();
    Some(match kind {
        "remove-package" => Request::RemovePackage { op_id, keep_data: true },
        "remove-package-nokeep" => Request::RemovePackage { op_id, keep_data: false },
        "reconcile" => Request::Reconcile { op_id },
        "reinstall" => Request::Reinstall { op_id, with_data: false },
        "reinstall-data" => Request::Reinstall { op_id, with_data: true },
        // provisioned packages (docs/provisioned.md): the app id and the full name travel in the kind (`op` is a placeholder id for the first three)
        "reprovision" => Request::Reprovision { op_id },
        // Windows components (docs/windows-components.md): the list, or the facts of one row (`component-details=feature=<name>` or `=update=<package>`)
        "components-list" => Request::ComponentsList {},
        _ => {
            if let Some(rest) = kind.strip_prefix("component-details=") {
                let (k, name) = rest.split_once('=')?;
                let kind = match k {
                    "feature" => uni_core::wincomp::ComponentKind::Feature,
                    "update" => uni_core::wincomp::ComponentKind::Update,
                    _ => return None,
                };
                return Some(Request::ComponentDetails { kind, name: name.to_string() });
            }
            if let Some(app_id) = kind.strip_prefix("prov-info=") {
                return Some(Request::ProvisionInfo { app_id: app_id.to_string() });
            }
            let (loss_ok, rest) = match (kind.strip_prefix("deprovision-loss="), kind.strip_prefix("deprovision=")) {
                (Some(r), _) => (true, r),
                (None, Some(r)) => (false, r),
                _ => return None,
            };
            let (app_id, full_name) = rest.split_once('=')?;
            Request::Deprovision { app_id: app_id.to_string(), full_name: full_name.to_string(), hidden_ok: false, loss_ok }
        }
    })
}

/// `default`: the product's preselection. `default+reverts`: the preselection plus every unblocked revert, like a user who also
/// confirms the "previous values" group. `default+lookalike`: the preselection plus every unblocked look-alike folder (docs/lookalike-names.md). `default+system`: the preselection plus every unblocked service, task, file-type command shell, usage trace, firewall rule, browser extension key and policy value (since the simplify review `default` ticks every unblocked row, so the three `default+` policies pick the
/// same rows; the names stay for the scenario files). `unblocked`: every candidate without a hard block and without a user-data warning, i.e. a
/// user who ticks everything the product does not warn about.
fn select(plan: &Plan, policy: &str) -> Result<Vec<String>, String> {
    if !matches!(policy, "default" | "default+reverts" | "default+system" | "default+lookalike" | "unblocked") {
        return Err(format!("unknown policy '{policy}'"));
    }
    Ok(plan
        .candidates
        .iter()
        .filter(|c| match policy {
            "default" => c.selected,
            "default+reverts" => c.selected || (c.group == Group::Revert && c.blocks.is_empty()),
            "default+lookalike" => c.selected || (c.group == Group::Lookalike && c.blocks.is_empty()),
            "default+system" => c.selected || (matches!(c.group, Group::Services | Group::Handlers | Group::Traces | Group::Firewall | Group::Browser | Group::Policies) && c.blocks.is_empty()),
            _ => c.blocks.is_empty() && !c.evidence.iter().any(|e| e.code == EvidenceCode::UserDataLikely),
        })
        .map(|c| c.id.clone())
        .collect())
}

/// Traces one installer: snapshot, install (waits for the whole process tree), snapshot, journal. Fails when the installer did not
/// start, timed out or exited with an error, because nothing can be measured from such a run.
fn trace_install(env: &Env, installer: &str) -> Result<String, String> {
    let core = |e: uni_core::Error| e.0;
    let launch = trace::installer_launch(env, std::path::Path::new(installer)).map_err(core)?;
    let mut session = trace::begin(env, launch).map_err(core)?;
    let opts = RunOptions { timeout: Duration::from_secs(300), ..Default::default() };
    trace::install(env, &mut session, &opts).map_err(core)?;
    let run = session.native.clone().ok_or("the installer did not run")?;
    if let Some(e) = &run.launch_error {
        return Err(format!("the installer did not start: {e}"));
    }
    if run.timed_out || run.exit_code != Some(0) {
        return Err(format!("the installer did not finish cleanly (exit {:?}, timed out {})", run.exit_code, run.timed_out));
    }
    pretty(&trace::finish(env, session).map_err(core)?)
}

/// Kills this process as soon as the first payload lands in `operations\<op>\q`, mid-apply, like an external kill.
// shortcut: the kill point is only "after the first quarantined path", add a registry-phase point if resume bugs appear there.
fn crash_after_first_move(env: &Env, op_id: &str) {
    let q = env.data_dir.join("operations").join(op_id).join("q");
    std::thread::spawn(move || {
        loop {
            if std::fs::read_dir(&q).is_ok_and(|mut r| r.next().is_some()) {
                // SAFETY: terminates the current process immediately.
                unsafe {
                    let _ = TerminateProcess(GetCurrentProcess(), CRASH_CODE);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
}

/// The items of an operation (its JSON as `uni-lab apply` printed it) whose target type is one of `kinds` (comma separated: `service,task`), as
/// the user would have seen them: id and `atMs`. Only items that list a backup; none at all is an error (the scenario would prove nothing).
fn items_of_kinds(op_json: &str, kinds: &str) -> Result<Vec<SeenItem>, String> {
    let v: serde_json::Value = serde_json::from_str(op_json).map_err(|e| e.to_string())?;
    let kinds: Vec<&str> = kinds.split(',').map(str::trim).collect();
    let items: Vec<SeenItem> = v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["target"]["type"].as_str().is_some_and(|t| kinds.contains(&t)) && !i["regBackup"].is_null())
        .filter_map(|i| Some(SeenItem { id: i["candidateId"].as_str()?.to_string(), at_ms: i["atMs"].as_u64()? }))
        .collect();
    if items.is_empty() { Err(format!("no item of type {kinds:?} with a backup in the operation")) } else { Ok(items) }
}

fn pretty(v: &impl serde::Serialize) -> Result<String, String> {
    serde_json::to_string_pretty(v).map_err(|e| e.to_string())
}

/// `uni-lab sig [--fresh] <file>...` (rule 37, docs/signatures.md): the product's `sig::check` through its own worker (`uni-lab sig-worker`), from this process's own
/// rights (the elevated guest). Prints each path with its answer. The worker's hello is checked by the product before any answer is believed
/// (Low, not elevated, every mitigation on), so a non-`failed` answer means a Low worker ran.
fn sig_run(args: &[String]) -> Result<i32, String> {
    let fresh = args.iter().any(|a| a == "--fresh");
    let paths: Vec<PathBuf> = args.iter().filter(|a| !a.starts_with("--")).map(PathBuf::from).collect();
    if paths.is_empty() {
        return Err(USAGE.to_string());
    }
    let mut cmd = uni_core::sig::WorkerCmd::own(&["sig-worker"]).map_err(|e| e.0)?;
    // roadmap 6b: `--container` runs the worker in its own AppContainer, `--low` forces the Low worker; with neither, the product's default
    if args.iter().any(|a| a == "--container") {
        cmd.container = true;
    }
    if args.iter().any(|a| a == "--low") {
        cmd.container = false;
    }
    let container = cmd.container;
    let mut checker = uni_core::sig::Checker::new(cmd);
    let got = checker.check(&paths, fresh);
    let rows: Vec<_> = paths.iter().zip(&got).map(|(p, s)| serde_json::json!({ "path": p, "signature": s })).collect();
    let v = serde_json::json!({ "elevated": elevation::is_elevated(), "container": container, "workers": checker.pids().len(), "lastError": checker.last_error(), "files": rows });
    println!("{}", pretty(&v)?);
    Ok(0)
}

/// Lab-only positive control (never in the product): the same files through WinVerifyTrust in this process with full chain revocation and URL retrieval
/// allowed, to prove that each observer of the `sig-offline` scenario can see the traffic the product must not cause. Prints the result code per file.
fn sig_control(files: &[String]) -> Result<i32, String> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{GetLastError, HWND, INVALID_HANDLE_VALUE};
    use windows::Win32::Security::WinTrust::*;
    use windows::core::PCWSTR;
    let mut rows = vec![];
    for f in files {
        let wide: Vec<u16> = f.encode_utf16().chain(Some(0)).collect();
        let mut info = WINTRUST_FILE_INFO { cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(wide.as_ptr()), ..Default::default() };
        let mut data = WINTRUST_DATA {
            cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
            dwUnionChoice: WTD_CHOICE_FILE,
            dwStateAction: WTD_STATEACTION_VERIFY,
            dwUIContext: WTD_UICONTEXT_EXECUTE,
            ..Default::default()
        };
        data.Anonymous.pFile = &mut info;
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let hwnd = HWND(INVALID_HANDLE_VALUE.0);
        // SAFETY: `info` and `wide` outlive both calls; the state is closed right after the verify.
        let (code, last) = unsafe {
            let r = WinVerifyTrust(hwnd, &mut action, &mut data as *mut _ as *mut c_void) as u32;
            let last = GetLastError().0;
            data.dwStateAction = WTD_STATEACTION_CLOSE;
            WinVerifyTrust(hwnd, &mut action, &mut data as *mut _ as *mut c_void);
            (r, last)
        };
        rows.push(serde_json::json!({ "path": f, "code": code, "lastError": last }));
    }
    println!("{}", pretty(&serde_json::json!({ "files": rows }))?);
    Ok(0)
}

/// The probe actions of `sig-probe-worker` (lab only, docs/signatures.md rule 38): what a worker in this process's rights can reach. Each answer is one short text.
fn probe(action: &str) -> String {
    use std::net::{SocketAddr, ToSocketAddrs};
    let (kind, arg) = action.split_once(':').unwrap_or((action, ""));
    let err = |e: std::io::Error| format!("err:{}", e.raw_os_error().map_or_else(|| e.kind().to_string(), |c| c.to_string()));
    match kind {
        "read" => std::fs::read(arg).map_or_else(err, |b| format!("ok:{}", b.len())),
        "list" => std::fs::read_dir(arg).map_or_else(err, |d| format!("ok:{}", d.count())),
        "tcp" => match arg.parse::<SocketAddr>() {
            Ok(a) => std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_secs(3)).map_or_else(err, |_| "ok".to_string()),
            Err(e) => format!("bad address: {e}"),
        },
        "udp" => match arg.parse::<SocketAddr>() {
            Ok(a) => {
                let bind = if a.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
                std::net::UdpSocket::bind(bind).and_then(|s| s.send_to(b"uni-probe", a)).map_or_else(err, |n| format!("sent:{n}"))
            }
            Err(e) => format!("bad address: {e}"),
        },
        "dns" => (arg, 80).to_socket_addrs().map_or_else(err, |a| format!("resolved:{}", a.count())),
        "pipe" => std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\{arg}")).map_or_else(err, |_| "ok".to_string()),
        // whether this worker may open another process (its own container's worker, or the parent): the answer is a fact of the container's rules
        "openproc" => {
            use windows::Win32::Foundation::CloseHandle;
            use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ};
            match arg.parse::<u32>() {
                // SAFETY: the handle is opened and closed here.
                Ok(pid) => match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, false, pid) } {
                    Ok(h) => {
                        let _ = unsafe { CloseHandle(h) };
                        "ok".to_string()
                    }
                    Err(e) => format!("err:{}", e.code().0 as u32 & 0xFFFF),
                },
                Err(e) => format!("bad pid: {e}"),
            }
        }
        "listpipes" => std::fs::read_dir(r"\\.\pipe\").map_or_else(err, |d| format!("ok:{}", d.count())),
        _ => format!("unknown action {kind}"),
    }
}

/// `uni-lab sig-spawn-diag` (lab only): starts a tiny process in an AppContainer with different SIDs (derived only, or with a profile made here) and tokens
/// (Low filtered, or none) and prints the error of each, to tell what a container worker needs. Used when `sig-contain` cannot start a worker.
fn sig_spawn_diag() -> Result<i32, String> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName};
    use windows::Win32::Security::{PSID, SECURITY_CAPABILITIES};
    use windows::Win32::System::Threading::{
        CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
        LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
    };
    use windows::core::{PCWSTR, PWSTR};
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let token = elevation::worker_token().map_err(|e| e.0)?;
    let cmd_exe = format!(r"{sys}\System32\cmd.exe");
    let derived = unsafe { DeriveAppContainerSidFromAppContainerName(PCWSTR(wide("Uniinstaller.SigWorker.diag").as_ptr())) }.map_err(|e| e.to_string())?;
    let prof_name = wide("Uniinstaller.SigWorker.diagprofile");
    // a profile made in this disposable guest (deleted at the end): does a container with a real profile start?
    let (profile, profile_note) = match unsafe { CreateAppContainerProfile(PCWSTR(prof_name.as_ptr()), PCWSTR(prof_name.as_ptr()), PCWSTR(prof_name.as_ptr()), None) } {
        Ok(sid) => (Some(sid), "created".to_string()),
        Err(e) => (None, format!("CreateAppContainerProfile failed: {e}")),
    };
    // (name, token, exe, command line, container SID, detached)
    // (label, token, exe, command line, container SID, detached)
    type Case<'a> = (&'a str, Option<HANDLE>, String, String, Option<PSID>, bool);
    let mut cases: Vec<Case> = vec![
        ("system cmd, derived SID, Low token", Some(token.0), cmd_exe.clone(), "cmd.exe /c exit 7".into(), Some(derived), true),
        ("system cmd, derived SID, no DETACHED_PROCESS", Some(token.0), cmd_exe.clone(), "cmd.exe /c exit 7".into(), Some(derived), false),
        ("system cmd, derived SID, no token (CreateProcess)", None, cmd_exe.clone(), "cmd.exe /c exit 7".into(), Some(derived), true),
        ("system cmd, no container, Low token", Some(token.0), cmd_exe.clone(), "cmd.exe /c exit 7".into(), None, true),
        ("uni-lab check, derived SID, Low token", Some(token.0), me.display().to_string(), "uni-lab check".into(), Some(derived), true),
    ];
    if let Some(p) = profile {
        cases.push(("system cmd, profile SID, Low token", Some(token.0), cmd_exe.clone(), "cmd.exe /c exit 7".into(), Some(p), true));
        cases.push(("system cmd, profile SID, no token", None, cmd_exe.clone(), "cmd.exe /c exit 7".into(), Some(p), true));
        cases.push(("uni-lab check, profile SID, Low token", Some(token.0), me.display().to_string(), "uni-lab check".into(), Some(p), true));
    }
    let mut rows = vec![];
    for (name, tok, exe, line, sid, detached) in cases {
        let (exe_w, mut line_w, cwd) = (wide(&exe), wide(&line), wide(&format!(r"{sys}\System32")));
        let caps = sid.map(|sid| SECURITY_CAPABILITIES { AppContainerSid: sid, Capabilities: std::ptr::null_mut(), CapabilityCount: 0, Reserved: 0 });
        let mut size = 0usize;
        // SAFETY: the attribute list buffer, the structures and the strings outlive the calls; the process handles are closed.
        let row = unsafe {
            let n = u32::from(caps.is_some());
            let _ = InitializeProcThreadAttributeList(None, n, None, &mut size);
            let mut buf = vec![0u8; size];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(buf.as_mut_ptr() as *mut c_void);
            InitializeProcThreadAttributeList(Some(list), n, None, &mut size).map_err(|e| e.to_string())?;
            if let Some(c) = &caps {
                UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize, Some(c as *const _ as *const c_void), std::mem::size_of::<SECURITY_CAPABILITIES>(), None, None)
                    .map_err(|e| e.to_string())?;
            }
            let mut si = STARTUPINFOEXW::default();
            si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            si.lpAttributeList = list;
            let mut pi = PROCESS_INFORMATION::default();
            let mut cf = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
            if detached {
                cf |= DETACHED_PROCESS;
            }
            let r = CreateProcessAsUserW(tok, PCWSTR(exe_w.as_ptr()), Some(PWSTR(line_w.as_mut_ptr())), None, None, false, cf, None, PCWSTR(cwd.as_ptr()), &si as *const _ as *const _, &mut pi);
            let row = match r {
                Ok(()) => {
                    let w = WaitForSingleObject(pi.hProcess, 10_000);
                    let mut code = 0u32;
                    let _ = GetExitCodeProcess(pi.hProcess, &mut code);
                    let _ = CloseHandle(pi.hThread);
                    let _ = CloseHandle(pi.hProcess);
                    format!("started, wait {} exit code {code:#x}", w.0)
                }
                Err(e) => format!("failed: {e}"),
            };
            DeleteProcThreadAttributeList(list);
            row
        };
        rows.push(serde_json::json!({ "case": name, "exe": exe, "result": row }));
    }
    if profile.is_some() {
        // SAFETY: the profile was made above by name.
        let _ = unsafe { DeleteAppContainerProfile(PCWSTR(prof_name.as_ptr())) };
    }
    println!("{}", pretty(&serde_json::json!({ "profile": profile_note, "rows": rows }))?);
    Ok(0)
}

/// `uni-lab sig-contain <container|low> <action>...` (rule 38): starts one worker of the mode (and a second one for the `pipe:@other` action, which tries to open the
/// other worker's pipe), runs each probe action in it and prints the hello and the answers.
fn sig_contain(args: &[String]) -> Result<i32, String> {
    use uni_core::sig::{RawSession, WorkerCmd};
    let container = match args.first().map(String::as_str) {
        Some("container") => true,
        Some("low") => false,
        _ => return Err(USAGE.to_string()),
    };
    let mut cmd = WorkerCmd::own(&["sig-probe-worker"]).map_err(|e| e.0)?;
    cmd.container = container;
    let mut a = RawSession::start(&cmd)?;
    let mut other = if args.iter().any(|x| x == "pipe:@other" || x == "openproc:@other") { Some(RawSession::start(&cmd)?) } else { None };
    let mut results = vec![];
    for action in &args[1..] {
        let real = match (&other, action.as_str()) {
            (Some(b), "pipe:@other") => format!("pipe:{}", b.pipe_name()),
            (Some(b), "openproc:@other") => format!("openproc:{}", b.pid()),
            (_, "openproc:@parent") => format!("openproc:{}", std::process::id()),
            // pipes nobody is connected to: the open is decided by the DACL alone (no ACE for the worker's container, and the control with one)
            (_, "pipe:@decoy-no-ace") => format!("pipe:{}", a.decoy_pipe(false)?),
            (_, "pipe:@decoy-ace") => format!("pipe:{}", a.decoy_pipe(true)?),
            _ => action.clone(),
        };
        let r = a.probe(&real, std::time::Duration::from_secs(20)).unwrap_or_else(|e| format!("worker error: {e}"));
        results.push(serde_json::json!({ "action": action, "result": r }));
    }
    let v = serde_json::json!({ "mode": args[0], "pid": a.pid(), "hello": a.hello(), "containerName": a.container_name(), "containerSid": a.container_sid(),
        "otherSid": other.as_ref().and_then(|b| b.container_sid()), "results": results });
    drop(other.take());
    println!("{}", pretty(&v)?);
    Ok(0)
}

fn run(args: &[String]) -> Result<i32, String> {
    let arg = |i: usize| args.get(i).map(String::as_str).ok_or_else(|| USAGE.to_string());
    let cmd = arg(0)?;
    if cmd == "check" {
        let user = token_user();
        let res = check_guest(&user, std::env::var_os(LAB_VAR));
        let guest = res.is_ok();
        let v = serde_json::json!({ "user": user, "guest": guest, "reason": res.err(),
            "elevated": elevation::is_elevated(), "release": !cfg!(debug_assertions) });
        println!("{v}");
        return Ok(if guest { 0 } else { REFUSED });
    }
    // The signature worker (docs/signatures.md) is the product's own: it verifies the file handle it is given and does nothing else, so it carries no guest check.
    if cmd == "sig-worker" {
        return Ok(uni_core::sig::worker_main(arg(1)?));
    }
    // The child of `guard-probe` (it inherits the guard): one metadata read of the path it is given, nothing else.
    if cmd == "guard-child" {
        let code = std::fs::metadata(arg(1)?).err().and_then(|e| e.raw_os_error());
        println!("{}", serde_json::json!({ "code": code, "flags": elevation::redirection_flags(None) }));
        return Ok(0);
    }
    // The commands that never go through `lab_env`: the same refusal outside the guest, before anything else happens.
    // The probe worker reads files and opens sockets on request, so it is guest-only; inside its container it cannot read the lab folder, so the guard here is
    // the token user (the Windows Sandbox account) and the lab variable only. The parent that starts it (`sig-contain`) has the full guard.
    if cmd == "sig-probe-worker" {
        if !token_user().eq_ignore_ascii_case(GUEST_USER) || std::env::var_os(LAB_VAR).is_none() {
            eprintln!("refused: not a Windows Sandbox guest");
            return Ok(REFUSED);
        }
        return Ok(uni_core::sig::worker_main_with(arg(1)?, Some(&probe)));
    }
    if matches!(cmd, "store-probe" | "helper-serve" | "helper-client" | "sig" | "sig-control" | "sig-contain" | "sig-spawn-diag" | "sig-container-remove" | "policy" | "spawn-medium" | "location" | "plant" | "set-aumid" | "guard-probe") {
        if let Err(e) = check_guest(&token_user(), std::env::var_os(LAB_VAR)) {
            eprintln!("refused: {e}");
            return Ok(REFUSED);
        }
        // The helper restores firewall rules too (the scenario key `helper`); same guest check as `lab_env`.
        uni_core::firewall::allow_in_guest();
        uni_core::lookalike::allow_in_guest();
        return match cmd {
            "store-probe" => store_probe(arg(1)?, arg(2)?),
            "policy" => {
                let pid = if arg(1)? == "self" { None } else { Some(arg(1)?.parse::<u32>().map_err(|_| "the pid is not a number".to_string())?) };
                let who = pid.unwrap_or_else(std::process::id);
                let peer = elevation::process_info(who).ok().map(|(_, e, _)| e);
                let integrity = elevation::process_peer(who).ok().map(|(_, _, i, _)| i);
                println!("{}", serde_json::json!({ "pid": who, "flags": elevation::redirection_flags(pid), "elevated": peer, "integrity": integrity }));
                Ok(0)
            }
            "spawn-medium" => {
                let window = arg(1)? == "--window";
                let exe = if window { 2 } else { 1 };
                let (pid, _, info) = spawn_medium(std::path::Path::new(arg(exe)?), &args[exe + 1..], window, false, false)?;
                println!("{}", serde_json::json!({ "pid": pid, "elevated": info["elevated"], "integrity": info["integrity"] }));
                Ok(0)
            }
            // docs/portable.md: the location rule's answer for a program file, as this token sees it, plus the security report of the path it names (the lab's diagnosis)
            "location" => {
                let loc = uni_core::portable::location(std::path::Path::new(arg(1)?));
                let named = match &loc {
                    uni_core::portable::Location::Shared { path } | uni_core::portable::Location::Unknown { path } => Some(path.clone()),
                    _ => None,
                };
                let report = named.map(|p| format!("{:?}", uni_core::store::sd_report(std::path::Path::new(&p))));
                println!("{}", serde_json::json!({ "location": loc, "report": report }));
                Ok(0)
            }
            "plant" => plant(arg(1)?, arg(2)?),
            // roadmap 13a: the explicit application ID of a link the lab made (docs/usage-traces.md), written as Windows writes it
            "set-aumid" => uni_core::shortcuts::set_aumid(std::path::Path::new(arg(1)?), arg(2)?).map(|()| 0).map_err(|e| e.to_string()),
            "guard-probe" => guard_probe(arg(1)?),
            "helper-serve" => helper_serve(arg(1)?, arg(2)?),
            "sig" => sig_run(&args[1..]),
            "sig-control" => sig_control(&args[1..]),
            "sig-contain" => sig_contain(&args[1..]),
            "sig-spawn-diag" => sig_spawn_diag(),
            // the guest's cleanup of the per-user profile (what the uninstaller's `--remove-sig-container` does)
            "sig-container-remove" => uni_core::sig::remove_container_profile().map(|()| 0),
            _ => {
                // after the five fixed arguments: item types for `RestoreItems` or a package kind, and `--point=<app id>`, in any order
                let rest = &args[6.min(args.len())..];
                let point = rest.iter().find_map(|a| a.strip_prefix("--point="));
                let kinds = rest.iter().map(String::as_str).find(|a| !a.starts_with("--point="));
                helper_client(arg(1)?, arg(2)?, arg(3)?, arg(4)?, arg(5)?, kinds, point)
            }
        };
    }
    let env = match lab_env(cmd) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("refused: {e}");
            return Ok(REFUSED);
        }
    };
    // RedirectionGuard for the flows the helper runs (docs/redirection-guard.md); an unavailable policy is reported, not fatal (as in the helper).
    if guarded(cmd) {
        let g = elevation::redirection_guard();
        eprintln!("redirection guard: {g:?}");
    }
    let core = |e: uni_core::Error| e.0;
    let out = match cmd {
        // A separate seed inside the guest, after the last normal snapshot. No command
        // changes the scope of registry review or enables it for a system environment.
        "volume-fixture" => {
            check_guest(&token_user(), std::env::var_os(LAB_VAR))?;
            if cfg!(debug_assertions) || env.sandbox || std::env::var_os(SANDBOX_VAR).is_some() {
                return Err("volume fixture requires a release lab guest".into());
            }
            pretty(&volume_quarantine::run(&env, args).map_err(core)?)
        }
        "mention-fixture" => {
            check_guest(&token_user(), std::env::var_os(LAB_VAR))?;
            let root = std::path::Path::new(r"C:\lab-mention-fixture");
            if env.sandbox || paths::look(root) != paths::Look::Absent {
                return Err("mention-fixture needs a fresh guest".into());
            }
            let fixture = uni_core::sandbox::seed(root, "lab_mentions").map_err(core)?;
            pretty(&mention_trail::exercise(&fixture).map_err(core)?)
        }
        "list" => pretty(&inventory::list_apps(&env, true).map_err(core)?), // a hidden target is found by name like any other
        "trace" => trace_install(&env, arg(1)?),
        "begin" => pretty(&ops::begin(&env, arg(1)?, true).map_err(core)?), // the lab acts as a user who ticked the hidden-component confirmation; the refusal is tested in tests/ops.rs
        // Forced removal of a program the list does not know: the check result (exit 3) when the path is Listed or Refused, else the new
        // operation; `--run` chooses the first uninstaller found in the folder.
        "force" => {
            let path = PathBuf::from(arg(1)?);
            let publisher = args.iter().position(|a| a == "--publisher").and_then(|i| args.get(i + 1)).map(String::as_str);
            match force::check(&env, &path).map_err(core)? {
                ForceCheck::Ok { found } => {
                    let uninstaller = if args.iter().any(|a| a == "--run") { Some(found.uninstallers.first().cloned().ok_or("--run: no uninstaller was found in the folder")?) } else { None };
                    pretty(&ops::begin_forced(&env, &path, arg(2)?, publisher, uninstaller.as_deref()).map_err(core)?)
                }
                other => {
                    println!("{}", pretty(&other)?);
                    return Ok(CHECK_REFUSED);
                }
            }
        }
        // `--quiet` runs the stored quiet command (docs/quiet.md); the core refuses it when the program has none.
        "native" => {
            let opts = RunOptions { timeout: Duration::from_secs(300), quiet: args.iter().any(|a| a == "--quiet"), via_manager: args.iter().any(|a| a == "--via-manager"), ..Default::default() };
            pretty(&ops::run_native(&env, arg(1)?, &opts).map_err(core)?)
        }
        // The queue of docs/batch.md as the GUI runs it, locally: the programs are named by display name (the lab acts as a user who confirmed the
        // list `prepare` returned), a quiet queue runs the quiet command of the items that have one. Prints the batch record.
        "batch" => {
            let quiet = args.iter().any(|a| a == "--quiet");
            // `--managers`: the queue's "remove through Chocolatey where possible" box (docs/package-managers.md)
            let managers = args.iter().any(|a| a == "--managers");
            let apps = inventory::list_apps(&env, true).map_err(core)?;
            let ids = args[1..]
                .iter()
                .filter(|a| *a != "--quiet" && *a != "--managers")
                .map(|n| apps.iter().find(|a| &a.display_name == n).map(|a| a.id.clone()).ok_or_else(|| format!("no program named {n}")))
                .collect::<Result<Vec<_>, _>>()?;
            let entries = uni_core::batch::prepare(&env, &ids, managers);
            let mut b = uni_core::batch::create(&env, &entries, quiet, managers).map_err(core)?;
            let mut opts = RunOptions { timeout: Duration::from_secs(300), ..Default::default() };
            let (stop, stop_after) = (std::sync::atomic::AtomicBool::new(false), std::sync::atomic::AtomicBool::new(false));
            let native = |it: &uni_core::model::BatchItem, op: &uni_core::model::Operation| {
                opts.quiet = quiet && op.launch.quiet.is_some();
                opts.via_manager = it.via_manager;
                ops::run_native(&env, &op.id, &opts)
            };
            uni_core::batch::run(&env, &mut b, &stop, &stop_after, |it| ops::begin(&env, &it.app_id, true), native, |_, _| {}).map_err(core)?;
            pretty(&b)
        }
        // Packages (docs/store-apps.md): the removal for the current user, with `--crash-after-keep` the process is killed (exit 99) as soon as the
        // data folder is in the backup, like a crash in the middle of a removal; `reconcile` and `reinstall` as the GUI's buttons do.
        "remove-package" => {
            let id = arg(1)?;
            let mut opts = RunOptions { timeout: Duration::from_secs(300), ..Default::default() };
            if args.iter().any(|a| a == "--crash-after-keep") {
                // the hook runs right after the data folder is in the backup: no race with the removal that follows
                opts.after_keep = Some(Box::new(|| {
                    // SAFETY: terminates the current process immediately.
                    unsafe {
                        let _ = TerminateProcess(GetCurrentProcess(), CRASH_CODE);
                    }
                }));
            }
            pretty(&ops::remove_package(&env, id, !args.iter().any(|a| a == "--no-keep-data"), &opts).map_err(core)?)
        }
        "reconcile" => pretty(&ops::reconcile_package(&env, arg(1)?).map_err(core)?),
        // Packages Windows installs for new users (docs/provisioned.md): `deprovision` as the dialog's go button with the confirmations the flags stand for,
        // `--crash-after-intent` kills the process (exit 99) right after the intent is saved, before Windows is called.
        "deprovision" => {
            let mut opts = RunOptions { timeout: Duration::from_secs(300), ..Default::default() };
            if args.iter().any(|a| a == "--crash-after-intent") {
                opts.after_intent = Some(Box::new(|| {
                    // SAFETY: terminates the current process immediately.
                    unsafe {
                        let _ = TerminateProcess(GetCurrentProcess(), CRASH_CODE);
                    }
                }));
            }
            pretty(&ops::deprovision(&env, arg(1)?, arg(2)?, args.iter().any(|a| a == "--hidden-ok"), args.iter().any(|a| a == "--loss-ok"), &opts).map_err(core)?)
        }
        "reprovision" => pretty(&ops::reprovision(&env, arg(1)?, &RunOptions { timeout: Duration::from_secs(300), ..Default::default() }).map_err(core)?),
        "prov-reconcile" => pretty(&ops::reconcile_provision(&env, arg(1)?).map_err(core)?),
        "provisioned" => {
            let read = uni_core::msix::provisioned::read(&env).map_err(core)?;
            let apps = uni_core::inventory::list_apps(&env, true).map_err(core)?;
            let rows: Vec<_> = read
                .entries
                .iter()
                .map(|e| {
                    let app = apps.iter().find(|a| a.package.as_ref().is_some_and(|p| p.family_name.eq_ignore_ascii_case(&e.family)));
                    let info = app.and_then(|a| a.package.as_ref()).and_then(|p| p.provisioned.as_ref());
                    serde_json::json!({
                        "state": if app.is_some_and(|a| a.hidden == Some(uni_core::model::HiddenReason::ProvisionedOnly)) { "provisionedOnly" } else { "installed" },
                        "family": e.family, "fullName": e.full_name, "bundle": e.bundle,
                        "displayName": app.map(|a| a.display_name.clone()),
                        "block": info.and_then(|i| i.block.clone()), "warn": info.and_then(|i| i.warn.clone()),
                    })
                })
                .collect();
            pretty(&serde_json::json!({ "provisioned": rows, "deprovisioned": read.deprovisioned, "dropped": read.dropped }))
        }
        "prov-state" => {
            let family = arg(1)?;
            if !uni_core::msix::valid_family(family) {
                return Err("not a package family name".into());
            }
            let (provisioned, deprovisioned) = uni_core::msix::provisioned::live(&env, family).map_err(core)?;
            let windows = uni_core::msix::provisioned::windows_families(&env).map(|l| l.iter().any(|f| f.eq_ignore_ascii_case(family)));
            let holders = uni_core::msix::provisioned::holders(&env, family);
            pretty(&serde_json::json!({
                "family": family,
                "provisionedKey": provisioned,
                "deprovisionedKey": deprovisioned,
                "windowsList": windows.as_ref().ok(),
                "windowsListError": windows.as_ref().err().map(|e| e.0.clone()),
                "registered": uni_core::msix::registered(&env, family).map_err(core)?,
                "stagedByFamily": uni_core::msix::provisioned::staged_by_family(&env, family),
                "holders": holders.as_ref().ok().map(|h| &h.users),
                "holdersUnknown": holders.as_ref().ok().map(|h| h.unknown),
                "holdersError": holders.as_ref().err().map(|e| e.0.clone()),
            }))
        }
        "reinstall" => pretty(&ops::reinstall_package(&env, arg(1)?, args.iter().any(|a| a == "--with-data")).map_err(core)?),
        // The families `msix::likely_non_removable` warns about and the Store-signed ones, for the analyzer's drift check against Windows' NonRemovable flag (rule 41).
        "non-removable" => {
            let read = uni_core::msix::read(&env).map_err(core)?;
            let pk = |a: &uni_core::model::InstalledApp| a.package.clone().expect("a package");
            let warned: Vec<_> = read.apps.iter().map(pk).filter(uni_core::msix::likely_non_removable).map(|p| p.family_name).collect();
            let store_signed: Vec<_> = read.apps.iter().map(pk).filter(|p| p.signature == uni_core::model::PackageSignature::Store).map(|p| p.family_name).collect();
            pretty(&serde_json::json!({ "warned": warned, "storeSigned": store_signed }))
        }
        "pkg-state" => {
            let family = arg(1)?;
            if !uni_core::msix::valid_family(family) {
                return Err("not a package family name".into());
            }
            // while the package is not registered, the copy Windows still stores is found through the operation's record (the install folder)
            let installed = match args.get(2) {
                Some(op) => ops::load(&env, op).map_err(core)?.app.package,
                None => uni_core::msix::family(&env, family).map_err(core)?.and_then(|a| a.package),
            };
            let staged = installed.as_ref().and_then(|p| p.installed_path.as_deref()).is_some_and(uni_core::msix::staged);
            pretty(&serde_json::json!({
                "family": family,
                "registered": uni_core::msix::registered(&env, family).map_err(core)?,
                "servicing": uni_core::msix::servicing(&env, family).map_err(core)?,
                "running": uni_core::msix::running(&env, family).map_err(core)?.0,
                "staged": staged,
                "dataFolder": uni_core::msix::data_folder(&env, family).map(|d| paths::look(&d) == paths::Look::Dir),
            }))
        }
        "scan" => pretty(&ops::scan_leftovers(&env, arg(1)?).map_err(core)?),
        "apply" => {
            let id = arg(1)?;
            let plan = ops::load(&env, id).map_err(core)?.plan.ok_or("no plan: run scan first")?;
            let ids = select(&plan, arg(2)?)?;
            if args.iter().any(|a| a == "--crash-after-first-move") {
                ops::valid_op_id(id).map_err(core)?;
                crash_after_first_move(&env, id);
            }
            pretty(&ops::apply(&env, id, &ids).map_err(core)?)
        }
        "holders" => pretty(&ops::lock_holders(&env, arg(1)?).map_err(core)?),
        // The lab acts as a user who confirmed the list it was shown: every holder `holders` reports is confirmed, and the core still refuses
        // anything blocked or any holder that changed in between.
        "close-retry" => {
            let id = arg(1)?;
            let confirmed: Vec<_> = ops::lock_holders(&env, id).map_err(core)?.into_iter().flat_map(|i| i.holders).collect();
            pretty(&ops::close_and_retry(&env, id, &confirmed).map_err(core)?)
        }
        "restore" => pretty(&ops::restore(&env, arg(1)?).map_err(core)?),
        // The records' `at_ms` come from the manifest: the lab is the caller that saw them.
        "restore-items" => {
            let op = ops::load(&env, arg(1)?).map_err(core)?;
            let items = args[2..]
                .iter()
                .map(|id| op.items.iter().find(|i| &i.candidate_id == id).map(|i| SeenItem { id: id.clone(), at_ms: i.at_ms }).ok_or_else(|| format!("no item {id}")))
                .collect::<Result<Vec<_>, _>>()?;
            pretty(&ops::restore_items(&env, &op.id, &items).map_err(core)?)
        }
        "purge" => pretty(&ops::purge(&env, arg(1)?).map_err(core)?),
        // The startup manager (docs/startup.md): the core's own functions, run as the guest's administrator, so the machine places take their real route.
        // The lab acts as a user who saw the entry just now: `seen` is read here, and the core still refuses an entry that is blocked or no longer what it read.
        "startup" => match arg(1)? {
            "list" => pretty(&startup::list(&env, None).map_err(core)?),
            "set" => {
                let (id, on) = (arg(2)?, match arg(3)? { "on" => true, "off" => false, _ => return Err(USAGE.to_string()) });
                let e = startup::read_entry(&env, id).map_err(core)?.ok_or_else(|| format!("no startup entry {id}"))?;
                pretty(&startup::set(&env, id, &e.seen, on).map_err(core)?)
            }
            "delete" => {
                let entries = args[2..]
                    .iter()
                    .map(|id| startup::read_entry(&env, id).map_err(core)?.map(|e| SeenEntry { id: id.clone(), seen: e.seen_delete }).ok_or_else(|| format!("no startup entry {id}")))
                    .collect::<Result<Vec<_>, _>>()?;
                let op = ops::begin_startup(&env, &entries).map_err(core)?;
                let ids = select(op.plan.as_ref().ok_or("no plan")?, "unblocked")?;
                pretty(&ops::apply(&env, &op.id, &ids).map_err(core)?)
            }
            _ => Err(USAGE.to_string()),
        },
        "show" => pretty(&ops::load(&env, arg(1)?).map_err(core)?),
        _ => Err(USAGE.to_string()),
    }?;
    println!("{out}");
    Ok(0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = run(&args).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        1
    });
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    use uni_core::model::*;

    /// Only the host's synthetic checks are run here, never a guest script.
    pub(super) fn check_host_rules(script: &str, fixture: Option<&std::path::Path>) {
        let host_test = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\..\lab").join(script);
        let powershell = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let out = std::process::Command::new(powershell)
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(host_test)
            .args(fixture)
            .output()
            .unwrap();
        assert!(out.status.success(), "{script}: {}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn volume_evidence_requires_both_stores_and_the_full_sequence() {
        check_host_rules("test-volume-rules.ps1", None);
    }

    #[test]
    fn host_rules_require_installed_and_portable_windows() {
        check_host_rules("test-window-launch.ps1", None);
    }

    #[test]
    fn host_rules_check_a_second_apply_and_restore_of_the_freed_trees() {
        check_host_rules("test-rescan-trees.ps1", None);
    }

    #[test]
    fn host_rules_measure_msi_tables_against_the_registered_and_installed_files() {
        check_host_rules("test-msi-tables.ps1", None);
    }

    fn lab_dir() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(LAB_MARKER), b"").unwrap();
        d
    }

    /// Every command of the usage text is either run guarded or listed as unguarded, never both and never neither.
    #[test]
    fn every_command_is_classified_for_the_guard() {
        let text = USAGE.strip_prefix("usage: uni-lab ").unwrap();
        let cmds: std::collections::BTreeSet<&str> = text.split(" | ").map(|c| c.split([' ', '<']).next().unwrap()).collect();
        assert!(cmds.len() > 30, "{cmds:?}");
        for c in &cmds {
            assert!(GUARDED.contains(c) ^ UNGUARDED.contains(c), "{c} must be in exactly one list");
        }
        for c in GUARDED.iter().chain(UNGUARDED) {
            assert!(cmds.contains(c), "{c} is not a command of the usage text");
        }
        assert!(guarded("close-retry") && guarded("apply") && !guarded("native") && !guarded("trace") && !guarded("batch"));
    }

    #[test]
    fn items_of_kinds_picks_services_and_tasks_with_their_records() {
        let op = r#"{"items":[
            {"candidateId":"service:s","target":{"type":"service","name":"S"},"regBackup":{"type":"service"},"atMs":11},
            {"candidateId":"task:\\t","target":{"type":"task","path":"\\t"},"regBackup":{"type":"task"},"atMs":12},
            {"candidateId":"key:k","target":{"type":"regKey"},"regBackup":{"type":"key"},"atMs":13},
            {"candidateId":"service:none","target":{"type":"service","name":"N"},"regBackup":null,"atMs":14}]}"#;
        let got = items_of_kinds(op, "service, task").unwrap();
        assert_eq!(got, vec![SeenItem { id: "service:s".into(), at_ms: 11 }, SeenItem { id: "task:\\t".into(), at_ms: 12 }]);
        assert_eq!(items_of_kinds(op, "regKey").unwrap().len(), 1);
        assert!(items_of_kinds(op, "path").is_err(), "no such item: the scenario would prove nothing");
        assert!(items_of_kinds("not json", "service").is_err());
    }

    #[test]
    fn guest_check_needs_the_sandbox_account_and_the_lab_folder() {
        let d = lab_dir();
        let ok = || Some(d.path().as_os_str().to_owned());
        assert!(check_guest("WDAGUtilityAccount", ok()).is_ok());
        assert!(check_guest("wdagutilityaccount", ok()).is_ok());
        for user in ["theme", "", "WDAGUtilityAccount2", r"x\WDAGUtilityAccount", "Administrator"] {
            let e = check_guest(user, ok()).unwrap_err();
            assert!(e.contains("not a Windows Sandbox guest"), "{user}: {e}");
        }
        let bare = tempfile::tempdir().unwrap();
        let missing = d.path().join("nope");
        for lab in [None, Some(OsString::new()), Some(OsString::from(r"relative\lab")), Some(bare.path().as_os_str().to_owned()), Some(missing.into_os_string())] {
            assert!(check_guest("WDAGUtilityAccount", lab.clone()).is_err(), "{lab:?}");
        }
    }

    #[test]
    fn a_guest_window_stays_medium_and_has_no_administrative_privileges() {
        let own = lowtoken::own().unwrap();
        let tok = lowtoken::window_primary(own.0).unwrap();
        assert_eq!(elevation::token_sid(tok.0).unwrap(), elevation::token_sid(own.0).unwrap());
        assert_eq!(elevation::integrity_rid(tok.0).unwrap(), 8192);
        assert!(!elevation::token_elevated(tok.0));
        assert_eq!(elevation::enabled_privileges(tok.0).unwrap(), 0);
        let restricted = lowtoken::restricted(own.0, 4096).unwrap();
        assert!(lowtoken::window_primary(restricted.0).is_err(), "never raise a lower-integrity token");
    }

    /// The token builder only lowers: Medium, Administrators deny-only, never above the process, and a level it was asked for is the level it
    /// gets (a Low token comes out Low, so skipping the integrity step fails here even on this non-elevated host). It impersonates on this test's
    /// own thread only and writes nothing.
    #[test]
    fn medium_token_builder_only_lowers() {
        let own = lowtoken::own().unwrap();
        let mine = elevation::integrity_rid(own.0).unwrap();
        let t = lowtoken::restricted(own.0, 8192).unwrap();
        let rid = elevation::integrity_rid(t.0).unwrap();
        assert_eq!(rid, 8192, "a standard user's token is Medium");
        assert!(rid <= mine, "never above the process ({mine})");
        assert!(!elevation::token_elevated(t.0), "a medium token is not elevated");
        {
            let _g = lowtoken::Impersonating::start(&t).unwrap();
            assert!(!elevation::admin_enabled(), "Administrators is deny-only on this thread");
        }
        let low = lowtoken::restricted(own.0, 4096).unwrap();
        assert_eq!(elevation::integrity_rid(low.0).unwrap(), 4096, "the requested level is applied");
        assert!(lowtoken::restricted(low.0, 8192).is_err(), "raising is refused");
        assert!(lowtoken::restricted(own.0, mine + 4096).is_err(), "a level above the process is refused");
    }

    #[test]
    fn this_machine_is_not_a_guest() {
        let user = token_user();
        assert!(!user.is_empty());
        if !user.eq_ignore_ascii_case(GUEST_USER) {
            let d = lab_dir();
            assert!(check_guest(&user, Some(d.path().as_os_str().to_owned())).is_err());
        }
    }

    fn cand(id: &str, selected: bool, blocks: Vec<Block>, evidence: Vec<Evidence>) -> Candidate {
        Candidate {
            id: id.to_string(),
            group: Group::ProgramFiles,
            target: Target::Path { path: PathBuf::from(id), kind: PathKind::File },
            size: 0,
            evidence,
            blocks,
            score: 0,
            tier: Tier::Review,
            selected,
            ident: Ident::None {},
            together: None,
            needs_rights: false,
            no_copy: false, volume: None,
        }
    }

    #[test]
    fn select_policies() {
        let doc = Evidence { code: EvidenceCode::UserDataLikely, points: -50, detail: String::new() };
        let block = Block { code: BlockCode::ProtectedPath, detail: String::new(), path: None };
        let mut revert = cand("revert", false, vec![], vec![]);
        revert.group = Group::Revert;
        let mut blocked_revert = cand("blocked-revert", false, vec![block.clone()], vec![]);
        blocked_revert.group = Group::Revert;
        let plan = Plan {
            schema: SCHEMA,
            created_ms: 0,
            app_id: "x".into(),
            dry_run: false,
            install_dir: None,
            install_dir_status: DirStatus::NotSet {},
            corroborated: false,
            still_running: vec![],
            trace: None,
            other_users: vec![],
            references: None,
            packages_unread: None,
            saves: vec![],
            managers_unread: None,
            lookalikes: vec![],
            mention_ids: None, mentions_cut: None,
            candidates: vec![
                cand("safe", true, vec![], vec![]),
                cand("review", false, vec![], vec![]),
                cand("doc", false, vec![], vec![doc]),
                cand("blocked", false, vec![block], vec![]),
                revert,
                blocked_revert,
            ],
        };
        assert_eq!(select(&plan, "default").unwrap(), ["safe"]);
        assert_eq!(select(&plan, "default+reverts").unwrap(), ["safe", "revert"], "only an unblocked revert is added");
        assert_eq!(select(&plan, "unblocked").unwrap(), ["safe", "review", "revert"]);
        assert!(select(&plan, "all").is_err());
    }

    #[test]
    fn system_policy() {
        let block = Block { code: BlockCode::ProtectedPath, detail: String::new(), path: None };
        let mut svc = cand("service", false, vec![], vec![]);
        svc.group = Group::Services;
        let mut blocked_svc = cand("blocked-service", false, vec![block], vec![]);
        blocked_svc.group = Group::Services;
        let mut shell = cand("shell", false, vec![], vec![]);
        shell.group = Group::Handlers;
        let mut blocked_shell = cand("blocked-shell", false, vec![Block { code: BlockCode::Unsupported, detail: String::new(), path: None }], vec![]);
        blocked_shell.group = Group::Handlers;
        let mut trace = cand("trace", false, vec![], vec![]);
        trace.group = Group::Traces;
        let mut rule = cand("rule", false, vec![], vec![]);
        rule.group = Group::Firewall;
        let mut ext = cand("ext", false, vec![], vec![]);
        ext.group = Group::Browser;
        let mut force = cand("force", false, vec![], vec![]);
        force.group = Group::Policies;
        let mut look = cand("look", false, vec![], vec![]);
        look.group = Group::Lookalike;
        let mut blocked_look = cand("blocked-look", false, vec![Block { code: BlockCode::SharedWithOtherApp, detail: String::new(), path: None }], vec![]);
        blocked_look.group = Group::Lookalike;
        let plan = Plan {
            schema: SCHEMA,
            created_ms: 0,
            app_id: "x".into(),
            dry_run: false,
            install_dir: None,
            install_dir_status: DirStatus::NotSet {},
            corroborated: false,
            still_running: vec![],
            trace: None,
            other_users: vec![],
            references: None,
            packages_unread: None,
            saves: vec![],
            managers_unread: None,
            lookalikes: vec![],
            mention_ids: None, mentions_cut: None,
            candidates: vec![cand("safe", true, vec![], vec![]), cand("review", false, vec![], vec![]), svc, blocked_svc, shell, blocked_shell, trace, rule, ext, force, look, blocked_look],
        };
        assert_eq!(select(&plan, "default").unwrap(), ["safe"], "a service or a shell is never preselected");
        assert_eq!(select(&plan, "default+system").unwrap(), ["safe", "service", "shell", "trace", "rule", "ext", "force"], "only an unblocked service, task, shell, trace, rule, extension key or policy value is added");
        assert_eq!(select(&plan, "default+lookalike").unwrap(), ["safe", "look"], "an unblocked look-alike folder is added, nothing else");
        assert!(select(&plan, "unblocked").unwrap().contains(&"look".to_string()), "a user who ticks everything not warned about takes it");
    }
}
