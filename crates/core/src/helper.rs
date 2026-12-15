//! The elevated helper: the same exe run as `uniinstaller.exe --helper ...`. It serves exactly one client over a named pipe, takes only ids
//! (plus one picked path for forced removal, which `force::check` re-checks), and works only on the protected store (docs/elevation.md).
//! The native uninstaller is never run here: the unelevated GUI runs it and reports the result.
// shortcut: the same account only: the helper exits with `OTHER_ACCOUNT` when its SID differs from the GUI's; upgrade by mapping HKCU to
// `HKEY_USERS\<SID>` and resolving known folders through the client token.
// shortcut: a connected helper can be driven by same-user code that reads the GUI's memory (the nonce) or elevates itself: UAC is not a
// boundary under Admin Approval Mode; what a hijacked connection can do is bounded in docs/elevation.md. No upgrade exists.
// shortcut: the client-exe protected tree comes from the pipe client's image path, which is the GUI's own exe; there is no signature check
// (releases are unsigned). Upgrade with Authenticode.
// shortcut: one helper per GUI process and one client per helper (`rm::also_ours` is process-wide); a second GUI starts a second helper
// on the same store; `ops::lock_op`'s per-operation file lock serialises their changes to one operation.
// shortcut: the helper has no idle timeout: it ends when the GUI drops the connection or exits, or 60 s after start without a valid Hello.
use crate::env::Env;
use crate::wincomp::{self, ComponentKind, ComponentList, Details};
use crate::model::{Closed, ItemHolders, NativeRun, Operation, ProvisionFacts, RestorePoint, Scope, SeenEntry, SeenItem, StartupList, StartupSet};
use crate::native::RunOptions;
use crate::portable::{self, Location};
use crate::{Error, Result, elevation, now_ms, ops, paths, restore_point, rm, settings, startup, store};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use crate::wide;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeClientSessionId, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::core::{BOOL, PCWSTR};

pub const PROTO: u32 = 1;
pub const MAX_REQUEST: usize = 4 << 20;
pub const MAX_REPLY: usize = 64 << 20;
pub const PIPE_PREFIX: &str = "uniinstaller-helper-";
pub const ACCEPT_DEADLINE: Duration = Duration::from_secs(60);
pub const NEEDED: &str = "helper: administrator rights are needed for this operation";
pub const LOST: &str = "helper connection lost";
/// Most programs one `RestorePoint` request may name.
pub const MAX_POINT_IDS: usize = 1000;

pub mod exit {
    pub const OK: i32 = 0;
    pub const ERROR: i32 = 1;
    pub const REFUSED: i32 = 2;
    pub const OTHER_ACCOUNT: i32 = 3;
    pub const STORE: i32 = 4;
    pub const NO_CLIENT: i32 = 5;
    pub const ENVIRONMENT: i32 = 6;
}

/// What the GUI may ask. Ids and one picked path only: there is no command line, registry key, service name, quarantine path or backup in
/// here, and unknown fields are refused, so a path cannot be smuggled into `apply`, `restore` or `begin`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Request {
    Hello { proto: u32, nonce: String },
    Begin { app_id: String, hidden_ok: bool },
    /// Starts a leftovers-only operation for a program whose uninstaller file is gone (`ops::begin_leftovers`, docs/force.md): an id, the hidden confirmation and the
    /// path the user was shown (the core compares it with its own verdict and uses its own path). HKCU-only entries are refused (`LEFTOVERS_USER_ENTRY`: the user
    /// store's). Additive, so `PROTO` stays 1.
    BeginLeftovers { app_id: String, hidden_ok: bool, shown: PathBuf },
    BeginForced { picked: PathBuf, name: String, publisher: Option<String>, uninstaller: Option<PathBuf> },
    Native { op_id: String, run: NativeRun },
    Scan { op_id: String },
    /// `unblock` is the blocked rows the user lifted by hand, a subset of `ids` (`ops::apply_seen`); absent in older clients. The helper takes no
    /// fresh consent for a lift: the pipe's owner is the one who already may ask it for any removal.
    // shortcut: a lift needs no fresh UAC consent in the helper, so a hijacked same-user connection can have a blocked row removed as administrator
    // (bounded by plan binding, the never-lifted list and `force::check`, docs/elevation.md); ask once per apply on a secure desktop if accounts that
    // use password UAC matter.
    Apply { op_id: String, plan_ms: u64, ids: Vec<String>, #[serde(default, skip_serializing_if = "Vec::is_empty")] unblock: Vec<String> },
    Holders { op_id: String },
    CloseRetry { op_id: String, pids: Vec<u32> },
    Remind { op_id: String, on: bool },
    Restore { op_id: String },
    /// Restores the chosen items of an operation, each bound to the record the user saw (`ops::restore_items`): ids and the record's `atMs`,
    /// nothing else.
    RestoreItems { op_id: String, items: Vec<SeenItem> },
    Purge { op_id: String },
    /// Removes a package of the operation for the current user (`ops::remove_package`): the one request that runs a removal in the helper; the
    /// GUI never sends a package's result through `Native`.
    RemovePackage { op_id: String, keep_data: bool },
    /// Works out an unsettled package removal from the live state (`ops::reconcile_package`).
    Reconcile { op_id: String },
    /// Registers a removed package again while Windows still stores it (`ops::reinstall_package`).
    Reinstall { op_id: String, with_data: bool },
    /// Writes the protected store's backup settings (`settings::set`): a switch and a period, nothing else. The helper writes only its own
    /// store, so there is no path or store choice; the period is checked in `set` (7 to 3650 days), and a less safe value needs `confirmed`.
    SetBackupSettings { seen_ms: u64, auto_delete: bool, days: u32, confirmed: bool },
    /// Makes a Windows restore point before the uninstall of these programs (`restore_point::create`, docs/restore-point.md): ids only, 1 to
    /// `MAX_POINT_IDS` of them, each 1 to 512 characters. The helper checks each id (it must describe, none may be Uniinstaller itself, one must not be
    /// a package), names the point from the first program and makes at most one point in 10 minutes. The next `Begin` of a listed id notes the point on its
    /// operation. Additive, so `PROTO` stays 1.
    RestorePoint { app_ids: Vec<String> },
    /// The machine-scope startup entries (`startup::list`): nothing to send. Additive, so `PROTO` stays 1.
    StartupList {},
    /// Switches one machine-scope startup entry or any task as it was shown (`startup::set_machine`, docs/startup.md): an id of 1 to 1024 characters with a
    /// known prefix and a `seen` of 64 hex characters. The helper reads the entry itself and compares `seen`; a user-scope id is refused (`STARTUP_SCOPE`).
    StartupSet { id: String, seen: String, on: bool },
    /// Starts the deletion of broken startup entries (`ops::begin_startup`): 1 to 200 ids, each with the `seenDelete` it was shown with. Apply and restore
    /// are the existing requests.
    BeginStartup { items: Vec<SeenEntry> },
    /// Starts the deletion of browser registry entries picked in the manager (`ops::begin_browser`, docs/browser-extensions.md): 1 to 200 ids, each with
    /// the `seen` it was shown with. Only entries of a place that needs administrator rights are accepted (`BROWSER_SCOPE` otherwise: a user's own key is
    /// the client's to delete); the helper reads every entry again and recomputes the blocks, and it never reads a browser profile. Additive, so
    /// `PROTO` stays 1.
    BeginBrowser { items: Vec<SeenEntry> },
    /// What the "do not install for new users" dialog needs (`ops::provision_facts`, docs/provisioned.md): a package id `msix:<family>` of 1 to 512 characters.
    /// The helper reads the registry, Windows' own list and who has the package; the reply carries account names, which are never stored. Additive.
    ProvisionInfo { app_id: String },
    /// Stops Windows from installing the family for new users (`ops::deprovision`): the package id, the provisioned full name the user saw, and the two
    /// confirmations (a hidden component; "Windows may delete the files if nobody has it"). The helper reads the entry itself, recomputes every block and
    /// binds to `fullName`. Additive.
    Deprovision { app_id: String, full_name: String, hidden_ok: bool, loss_ok: bool },
    /// Installs the family for new users again (`ops::reprovision`), for an operation the helper made. Additive.
    Reprovision { op_id: String },
    /// The Windows features and updates as the DISM API lists them (`wincomp::list`, docs/windows-components.md): nothing to send. Additive, so `PROTO` stays 1.
    ComponentsList {},
    /// The lazy facts of one feature or update package (`wincomp::details`): the kind and a name of 1 to 256 characters of `[A-Za-z0-9._~-]`. Additive.
    ComponentDetails { kind: ComponentKind, name: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Reply {
    Hello { proto: u32, version: String },
    /// The settings section as written.
    Settings { backups: settings::Backups },
    Op { op: Box<Operation> },
    /// What came of a `RestorePoint` request.
    Point { point: RestorePoint },
    /// The machine-scope startup entries.
    Startup { list: StartupList },
    /// What one startup switch wrote and read back.
    StartupSet { set: Box<StartupSet> },
    Holders { items: Vec<ItemHolders> },
    /// The facts of a `ProvisionInfo` request.
    Provision { facts: Box<ProvisionFacts> },
    Closed { closed: Box<Closed> },
    /// The features and updates DISM lists.
    Components { list: Box<ComponentList> },
    /// The facts of one component.
    ComponentDetails { details: Box<Details> },
    Error { message: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub pid: u32,
    pub sid: String,
    pub session: u32,
    pub elevated: bool,
    pub exe: PathBuf,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Served {
    pub client: Option<ClientInfo>,
    pub requests: u32,
}

/// What a session remembers between requests: the client's exe (never uninstalled) and the last list of holders it was shown.
pub struct Session {
    pub client_exe: PathBuf,
    holders: Option<(String, Vec<ItemHolders>)>,
    /// The restore point made for programs that are not begun yet (`restore_point::take`).
    point: Option<restore_point::Pending>,
}

impl Session {
    pub fn new(client_exe: PathBuf) -> Session {
        Session { client_exe, holders: None, point: None }
    }
}

#[derive(Debug, PartialEq)]
pub struct Args {
    pub pipe: String,
    pub nonce: String,
    pub client_sid: String,
    pub sandbox: Option<PathBuf>,
}

// ---------- framing ----------

/// A `u32` little-endian length, then the JSON bytes.
pub fn write_frame(w: &mut impl Write, body: &[u8]) -> io::Result<()> {
    let len = u32::try_from(body.len()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame too large"))?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(body)?;
    w.flush()
}

/// `None` is a clean end before a header. A header above `max` or of length 0 is refused before anything is allocated; a truncated header or
/// body is `UnexpectedEof`.
pub fn read_frame(r: &mut impl Read, max: usize) -> io::Result<Option<Vec<u8>>> {
    let mut head = [0u8; 4];
    let mut got = 0;
    while got < head.len() {
        match r.read(&mut head[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let len = u32::from_le_bytes(head) as usize;
    if len == 0 || len > max {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("bad frame length {len}")));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok(Some(body))
}

pub fn parse_request(bytes: &[u8]) -> Result<Request> {
    serde_json::from_slice(bytes).map_err(|e| Error(format!("bad request: {e}")))
}

fn send(w: &mut impl Write, reply: &Reply) -> io::Result<()> {
    write_frame(w, &serde_json::to_vec(reply).map_err(io::Error::other)?)
}

// ---------- authentication ----------

/// Equal text, compared over every byte (length first: the nonce length is public).
pub fn nonce_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The pipe's client must be this account in this session. (The pipe's DACL already admits only this SID.)
pub fn check_client(own_sid: &str, own_session: u32, c: &ClientInfo) -> Result<()> {
    if c.sid != own_sid {
        return Err(Error("the client runs as another account".into()));
    }
    if c.session != own_session {
        return Err(Error("the client runs in another session".into()));
    }
    Ok(())
}

pub fn random_hex(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    // SAFETY: the buffer is passed with its length.
    unsafe { BCryptGenRandom(None, &mut buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().map_err(|e| Error(format!("no random numbers: {e}")))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn new_pipe_name() -> Result<String> {
    Ok(format!("{PIPE_PREFIX}{}", random_hex(16)?))
}

/// SYSTEM and this account, nobody else. The access mask is read and write of data, extended attributes and attributes, no
/// `FILE_CREATE_PIPE_INSTANCE`: the client cannot create instances. There is no explicit integrity label, so a medium client may write.
pub fn pipe_sddl(sid: &str) -> String {
    format!("D:P(A;;GA;;;SY)(A;;0x12019b;;;{sid})")
}

fn lower_hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `--pipe <PIPE_PREFIX + 32 hex> --nonce <64 hex> --client-sid <S-1-...> [--sandbox <local absolute folder>]`, nothing else: an unknown or
/// duplicate flag, a missing value or an extra word is refused.
pub fn parse_args(args: &[String]) -> Result<Args> {
    let (mut pipe, mut nonce, mut sid, mut sandbox) = (None, None, None, None);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let slot = match flag.as_str() {
            "--pipe" => &mut pipe,
            "--nonce" => &mut nonce,
            "--client-sid" => &mut sid,
            "--sandbox" => &mut sandbox,
            other => return Err(Error(format!("unknown argument {other}"))),
        };
        let value = it.next().ok_or_else(|| Error(format!("{flag} needs a value")))?;
        if slot.replace(value.clone()).is_some() {
            return Err(Error(format!("{flag} was given twice")));
        }
    }
    let need = |v: Option<String>, name: &str| v.ok_or_else(|| Error(format!("{name} is missing")));
    let (pipe, nonce, client_sid) = (need(pipe, "--pipe")?, need(nonce, "--nonce")?, need(sid, "--client-sid")?);
    if !pipe.strip_prefix(PIPE_PREFIX).is_some_and(|h| lower_hex(h, 32)) {
        return Err(Error("bad pipe name".into()));
    }
    if !lower_hex(&nonce, 64) {
        return Err(Error("bad nonce".into()));
    }
    let digits = client_sid.strip_prefix("S-1-").unwrap_or("");
    if client_sid.len() > 200 || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return Err(Error("bad SID".into()));
    }
    let sandbox = match sandbox {
        Some(p) if paths::is_local_abs(std::path::Path::new(&p)) => Some(PathBuf::from(p)),
        Some(_) => return Err(Error("the sandbox folder is not a local absolute path".into())),
        None => None,
    };
    Ok(Args { pipe, nonce, client_sid, sandbox })
}

// ---------- the process ----------

/// `main()` of `--helper`: checks, then serves one client. The exit code says why it ended (`exit`).
pub fn run_main(args: &[String], version: &str) -> i32 {
    static CONNECTED: AtomicBool = AtomicBool::new(false);
    let Ok(a) = parse_args(args) else { return exit::REFUSED };
    // A debug build serves only the sandbox: `tauri dev` never gets administrator rights, and nothing here elevates.
    if cfg!(debug_assertions) && a.sandbox.is_none() {
        return exit::REFUSED;
    }
    // Process-wide COM security for System Restore's callbacks, set before anything else touches COM (docs/restore-point.md, D5a).
    restore_point::keep_com_security();
    let base = match &a.sandbox {
        Some(root) => Env::from_sandbox_var(Some(root.as_os_str().to_owned())),
        None => {
            if store::system_env_check().is_err() {
                return exit::ENVIRONMENT;
            }
            Env::system()
        }
    };
    let Ok(base) = base else { return exit::ERROR };
    if !base.sandbox && !elevation::is_elevated() {
        return exit::REFUSED;
    }
    let Ok(own_sid) = elevation::user_sid() else { return exit::ERROR };
    if own_sid != a.client_sid {
        return exit::OTHER_ACCOUNT;
    }
    let Ok(env) = store::open(&base) else { return exit::STORE };
    // No valid Hello within the deadline: nobody is coming. The watchdog lives here and not in `serve`, so tests cannot be killed by it.
    std::thread::spawn(|| {
        std::thread::sleep(ACCEPT_DEADLINE);
        if !CONNECTED.load(Ordering::SeqCst) {
            std::process::exit(exit::NO_CLIENT);
        }
    });
    match serve(env, Some(&base), &a.pipe, &a.nonce, &own_sid, version, Some(&CONNECTED)) {
        Ok(_) => exit::OK,
        Err(_) => exit::ERROR,
    }
}

/// The one pipe instance, first of its name, local clients only.
pub(crate) fn create_pipe(pipe: &str, own_sid: &str) -> Result<File> {
    let (name, sddl) = (wide(format!(r"\\.\pipe\{pipe}")), wide(pipe_sddl(own_sid)));
    let mut psd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: both buffers are NUL-terminated and outlive the calls; the descriptor is freed on every path; the handle is wrapped in a File
    // right away, which closes it.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut psd, None)?;
        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: psd.0, bInheritHandle: BOOL(0) };
        let h = CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            65536,
            0,
            Some(&sa),
        );
        let err = io::Error::last_os_error();
        let _ = LocalFree(Some(HLOCAL(psd.0)));
        if h.is_invalid() {
            return Err(Error(format!("cannot create the pipe: {err}")));
        }
        Ok(File::from_raw_handle(h.0))
    }
}

/// Serves one client: waits for it, authenticates it (a valid `Hello`: the protocol version, the nonce in constant time, the same account in
/// the same session), then answers requests until it leaves. A logic error is a `Reply::Error` and the connection stays; anything that
/// breaks the protocol (garbled or oversized frame, a second `Hello`) ends the session.
/// `connected` is set only after a valid `Hello`. When the client leaves cleanly the protected store's overdue backups are swept (`sweep_at_end`);
/// `user_env` is the user's store, read for its settings file only.
pub fn serve(env: Env, user_env: Option<&Env>, pipe: &str, nonce: &str, own_sid: &str, version: &str, connected: Option<&AtomicBool>) -> Result<Served> {
    let own_session = elevation::session()?;
    let mut file = create_pipe(pipe, own_sid)?;
    let h = HANDLE(file.as_raw_handle());
    // SAFETY: the handle is the pipe we just created, owned by `file`.
    let (pid, session) = unsafe {
        if let Err(e) = ConnectNamedPipe(h, None)
            && (e.code().0 as u32 & 0xFFFF) != 535
        {
            return Err(e.into()); // 535 (ERROR_PIPE_CONNECTED): the client was faster than this call
        }
        let (mut pid, mut session) = (0u32, 0u32);
        GetNamedPipeClientProcessId(h, &mut pid)?;
        GetNamedPipeClientSessionId(h, &mut session)?;
        (pid, session)
    };
    let (sid, elevated, exe) = elevation::process_info(pid)?;
    let info = ClientInfo { pid, sid, session, elevated, exe };
    let refuse = |file: &mut File, why: &str| -> Error {
        let _ = send(file, &Reply::Error { message: why.into() });
        Error(why.into())
    };
    let Some(first) = read_frame(&mut file, MAX_REQUEST)? else { return Err(Error("the client left without a Hello".into())) };
    match parse_request(&first) {
        Ok(Request::Hello { proto, nonce: n }) if proto == PROTO && nonce_eq(&n, nonce) => check_client(own_sid, own_session, &info).map_err(|e| refuse(&mut file, &e.0))?,
        Ok(Request::Hello { .. }) => return Err(refuse(&mut file, "bad hello")),
        Ok(_) => return Err(refuse(&mut file, "a Hello must come first")),
        Err(e) => return Err(refuse(&mut file, &e.0)),
    }
    if let Some(c) = connected {
        c.store(true, Ordering::SeqCst);
    }
    rm::also_ours(info.pid);
    send(&mut file, &Reply::Hello { proto: PROTO, version: version.into() })?;
    // The GUI's install folder is a protected tree for this session: nothing in it is ever offered for removal.
    let mut env = env;
    if let Some(dir) = info.exe.parent() {
        env.folders.protected_trees.push(paths::canonical(dir).unwrap_or_else(|_| dir.to_path_buf()));
    }
    let mut s = Session::new(info.exe.clone());
    let mut served = Served { client: Some(info), requests: 0 };
    loop {
        let Some(bytes) = read_frame(&mut file, MAX_REQUEST)? else {
            let client = served.client.as_ref().map_or(0, |c| c.pid);
            sweep_at_end(&env, user_env, &|| crate::native::other_instance_running(&[client]));
            return Ok(served);
        };
        let req = match parse_request(&bytes) {
            Ok(Request::Hello { .. }) => return Err(refuse(&mut file, "hello was already sent")),
            Ok(r) => r,
            Err(e) => return Err(refuse(&mut file, &e.0)),
        };
        let reply = dispatch(&env, &mut s, req);
        send(&mut file, &reply)?;
        served.requests += 1;
    }
}

/// The end of a helper session, after the client left cleanly (never after a protocol error): deletes the protected store's backups that are due
/// (`ops::retention`, docs/backups.md "Protected store"), unless another instance of the program runs (`other_running`; the helper, its client and
/// their child processes do not count). It takes no request and sends nothing (nobody is left to read it): the eligibility rule, the settings and the
/// per-operation lock are those of `Purge` and of the start-up sweep. A skipped sweep changes nothing; the next session's end tries again. Never on a
/// user store (checked first).
// shortcut: the protected store is swept when a helper session ends with no other instance (a second window, a `uni.exe`) running, or in an elevated
// window; a user who never grants rights again keeps overdue protected backups, and the deletion is told by History only (the row shows "копия
// удалена"), not by a notice; upgrade: a notice at the next start from the operations' `backupDeleted` times.
pub fn sweep_at_end(env: &Env, user_env: Option<&Env>, other_running: &dyn Fn() -> bool) -> Option<crate::model::Retained> {
    if !env.protected || other_running() {
        return None;
    }
    ops::retention(env, user_env, now_ms()).ok()
}

/// A package id of 1 to 512 characters with the `msix:` prefix (the core checks the family itself).
fn prov_id(id: &str) -> Result<()> {
    if id.is_empty() || id.chars().count() > 512 || !id.starts_with(crate::msix::ID_PREFIX) {
        return Err(Error("a package id of 1 to 512 characters that starts with msix: is needed".into()));
    }
    Ok(())
}

fn op_reply(r: Result<Operation>) -> Result<Reply> {
    r.map(|op| Reply::Op { op: Box::new(op) })
}

/// One request on the protected store. Exhaustive: a new request type must be decided here.
pub fn dispatch(env: &Env, s: &mut Session, req: Request) -> Reply {
    let r: Result<Reply> = match req {
        Request::Hello { .. } => Err(Error("hello was already sent".into())),
        Request::Begin { app_id, hidden_ok } => begin(env, s, &app_id, hidden_ok),
        Request::BeginLeftovers { app_id, hidden_ok, shown } => begin_leftovers(env, s, &app_id, hidden_ok, &shown),
        Request::RestorePoint { app_ids } => point(env, s, app_ids),
        Request::BeginForced { picked, name, publisher, uninstaller } => op_reply(ops::begin_forced(env, &picked, &name, publisher.as_deref(), uninstaller.as_deref())),
        Request::Native { op_id, run } => op_reply(ops::record_native(env, &op_id, run)),
        Request::Scan { op_id } => op_reply(ops::scan_leftovers(env, &op_id)),
        Request::Apply { op_id, plan_ms, ids, unblock } => op_reply(ops::apply_lifting(env, &op_id, plan_ms, &ids, &unblock)),
        Request::Holders { op_id } => ops::lock_holders(env, &op_id).map(|items| {
            s.holders = Some((op_id, items.clone()));
            Reply::Holders { items }
        }),
        Request::CloseRetry { op_id, pids } => {
            ops::confirmed_holders(s.holders.take(), &op_id, pids).and_then(|confirmed| ops::close_and_retry(env, &op_id, &confirmed)).map(|c| Reply::Closed { closed: Box::new(c) })
        }
        Request::Remind { op_id, on } => op_reply(ops::remind_after_reboot(env, &op_id, on)),
        Request::Restore { op_id } => op_reply(ops::restore(env, &op_id)),
        Request::RestoreItems { op_id, items } => op_reply(ops::restore_items(env, &op_id, &items)),
        Request::Purge { op_id } => op_reply(ops::purge(env, &op_id)),
        // shortcut: the helper waits 15 minutes for a package removal and the client cannot stop it; upgrade: a stop request on the pipe.
        Request::RemovePackage { op_id, keep_data } => op_reply(ops::remove_package(env, &op_id, keep_data, &RunOptions { timeout: Duration::from_secs(15 * 60), ..Default::default() })),
        Request::Reconcile { op_id } => {
            // one request for both kinds: a provision operation is settled by its own rules
            if ops::load(env, &op_id).is_ok_and(|o| ops::is_provision_op(&o)) { op_reply(ops::reconcile_provision(env, &op_id)) } else { op_reply(ops::reconcile_package(env, &op_id)) }
        }
        Request::ProvisionInfo { app_id } => prov_id(&app_id).and_then(|()| ops::provision_facts(env, &app_id, true)).map(|facts| Reply::Provision { facts: Box::new(facts) }),
        Request::Deprovision { app_id, full_name, hidden_ok, loss_ok } => prov_id(&app_id).and_then(|()| ops::deprovision(env, &app_id, &full_name, hidden_ok, loss_ok, &RunOptions { timeout: ops::PROV_TIMEOUT, ..Default::default() })).map(|op| Reply::Op { op: Box::new(op) }),
        Request::Reprovision { op_id } => op_reply(ops::reprovision(env, &op_id, &RunOptions { timeout: ops::PROV_TIMEOUT, ..Default::default() })),
        Request::Reinstall { op_id, with_data } => op_reply(ops::reinstall_package(env, &op_id, with_data)),
        Request::ComponentsList {} => wincomp::list(env).map(|list| Reply::Components { list: Box::new(list) }),
        Request::ComponentDetails { kind, name } => wincomp::details(env, kind, &name).map(|details| Reply::ComponentDetails { details: Box::new(details) }),
        Request::StartupList {} => startup::list(env, Some(Scope::Machine)).map(|list| Reply::Startup { list }),
        Request::StartupSet { id, seen, on } => startup::set_machine(env, &id, &seen, on).map(|set| Reply::StartupSet { set: Box::new(set) }),
        Request::BeginStartup { items } => op_reply(ops::begin_startup(env, &items)),
        Request::BeginBrowser { items } => begin_browser(env, &items).map(|op| Reply::Op { op: Box::new(op) }),
        Request::SetBackupSettings { seen_ms, auto_delete, days, confirmed } => {
            settings::set(env, seen_ms, auto_delete, days, confirmed).map(|backups| Reply::Settings { backups })
        }
    };
    r.unwrap_or_else(|e| Reply::Error { message: e.0 })
}

/// The helper takes only the machine places: each entry must exist and need administrator rights (a user's own key is the client's to delete).
fn begin_browser(env: &Env, items: &[SeenEntry]) -> Result<Operation> {
    for it in items {
        let e = crate::browser::read_entry(env, &it.id).ok_or_else(|| Error(crate::browser::BROWSER_CHANGED.into()))?;
        if !e.needs_admin {
            return Err(Error(crate::browser::BROWSER_SCOPE.into()));
        }
    }
    ops::begin_browser(env, items)
}

/// Refuses the program the client itself lives in.
fn refuse_own_client(env: &Env, s: &Session, app_id: &str) -> Result<()> {
    if let Ok(d) = ops::describe(env, app_id)
        && let Some(dir) = d.app.install_location.as_deref()
        && paths::same_or_inside(&s.client_exe, dir)
    {
        return Err(Error("refusing to uninstall Uniinstaller itself".into()));
    }
    Ok(())
}

/// A leftovers-only operation (the helper's own verdict, bound to the shown path), never for the program the client lives in.
fn begin_leftovers(env: &Env, s: &Session, app_id: &str, hidden_ok: bool, shown: &Path) -> Result<Reply> {
    refuse_own_client(env, s, app_id)?;
    Ok(Reply::Op { op: Box::new(ops::begin_leftovers(env, app_id, hidden_ok, shown)?) })
}

/// Starts an operation, but never for the program the client itself lives in.
fn begin(env: &Env, s: &mut Session, app_id: &str, hidden_ok: bool) -> Result<Reply> {
    refuse_own_client(env, s, app_id)?;
    let op = ops::begin(env, app_id, hidden_ok)?;
    // The point the client asked for before this program (display only): a failed note never fails the begin.
    let op = match restore_point::take(&mut s.point, app_id, now_ms()) {
        Some(p) => ops::note_restore_point(env, &op.id, &p).unwrap_or(op),
        None => op,
    };
    Ok(Reply::Op { op: Box::new(op) })
}

/// Makes the restore point (the wait is bounded, `restore_point::POINT_WAIT`) and remembers it for the `Begin`s that follow.
fn point(env: &Env, s: &mut Session, app_ids: Vec<String>) -> Result<Reply> {
    if app_ids.is_empty() || app_ids.len() > MAX_POINT_IDS || app_ids.iter().any(|i| i.is_empty() || i.chars().count() > 512) {
        return Err(Error(format!("a restore point needs 1 to {MAX_POINT_IDS} program ids of 1 to 512 characters")));
    }
    let point = restore_point::create(env, &app_ids, restore_point::POINT_WAIT)?;
    s.point = Some(restore_point::Pending::new(app_ids, point.clone(), now_ms()));
    Ok(Reply::Point { point })
}

// ---------- the client (the GUI and the lab) ----------

/// Opens the pipe for read and write at identification level: the server may learn who we are but cannot act as us.
pub fn open_pipe(pipe: &str) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION.0).open(format!(r"\\.\pipe\{pipe}"))
}

pub struct Client {
    file: File,
    pub version: String,
}

impl Client {
    /// Opens the pipe (retrying while it does not exist yet, until `deadline` or while `alive()`), checks that the process serving it is the one
    /// that was started, and says `Hello`. A busy pipe or any other error fails at once.
    pub fn connect(pipe: &str, nonce: &str, server_pid: u32, deadline: Instant, alive: &mut dyn FnMut() -> bool) -> Result<Client> {
        let mut file = loop {
            match open_pipe(pipe) {
                Ok(f) => break f,
                Err(e) if e.raw_os_error() == Some(2) && Instant::now() < deadline && alive() => std::thread::sleep(Duration::from_millis(100)),
                Err(e) => return Err(Error(format!("cannot open the helper pipe: {e}"))),
            }
        };
        let mut pid = 0u32;
        // SAFETY: the handle is the pipe we just opened, owned by `file`.
        unsafe { GetNamedPipeServerProcessId(HANDLE(file.as_raw_handle()), &mut pid) }?;
        if pid != server_pid {
            return Err(Error("the pipe is not served by the helper that was started".into()));
        }
        let hello = serde_json::to_vec(&Request::Hello { proto: PROTO, nonce: nonce.into() })?;
        write_frame(&mut file, &hello)?;
        let bytes = read_frame(&mut file, MAX_REPLY)?.ok_or_else(|| Error("the helper closed the pipe".into()))?;
        match serde_json::from_slice::<Reply>(&bytes)? {
            Reply::Hello { proto, version } if proto == PROTO => Ok(Client { file, version }),
            Reply::Error { message } => Err(Error(message)),
            _ => Err(Error("the helper speaks another protocol".into())),
        }
    }

    /// One request, one reply. An I/O error means the connection is lost; `Reply::Error` is the helper refusing.
    pub fn call(&mut self, req: &Request) -> io::Result<Reply> {
        write_frame(&mut self.file, &serde_json::to_vec(req).map_err(io::Error::other)?)?;
        let bytes = read_frame(&mut self.file, MAX_REPLY)?.ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

// ---------- starting the helper (shared by the window and `uni --elevate`) ----------

/// What a client shows about the administrator rights ("helper"): one elevated process of the same program, started on request.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HelperState {
    /// This process cannot ask for rights: `why` is `elevated` (it already has them) or `debug` (a debug build outside the sandbox).
    Unavailable { why: String },
    Off {},
    Starting {},
    On { version: String },
    /// The request for rights was declined.
    Refused {},
    /// The helper started but runs as another account.
    OtherAccount {},
    /// The protected folder is not ours or its permissions were changed.
    StoreBad { path: String },
    Lost {},
    Failed { error: String },
}

#[derive(Debug, PartialEq)]
pub enum Mode {
    /// Sandbox mode: a child of this process, not elevated, serving the sandbox's stand-in store.
    Spawn,
    /// The real system: the same exe through `runas` (release builds only).
    Elevate,
}

/// How a grant of rights would start. Pure, so that the decision is tested without starting anything. `location` is `Some` only for a copy the location
/// rule applies to (`portable::rule_applies`): a grant by `runas` from a place other accounts can change is `Unavailable{why:"location"}`. The sandbox's
/// unelevated child is never gated.
pub fn start_mode(debug: bool, sandbox: bool, elevated: bool, location: Option<&Location>) -> std::result::Result<Mode, HelperState> {
    let no = |why: &str| Err(HelperState::Unavailable { why: why.into() });
    if elevated {
        return no("elevated");
    }
    if debug && !sandbox {
        return no("debug");
    }
    if !sandbox && location.is_some_and(|l| *l != Location::Private) {
        return no("location");
    }
    Ok(if sandbox { Mode::Spawn } else { Mode::Elevate })
}

/// The location of `exe` when the rule applies to it (a portable copy), else None. I/O; computed again on every grant.
pub fn location_of(exe: &std::path::Path) -> Option<Location> {
    portable::rule_applies(exe).then(|| portable::location(exe))
}

/// A process that may or may not be elevated, started for the helper.
enum Child {
    Spawned(std::process::Child),
    Elevated(elevation::Elevated),
}

impl Child {
    fn pid(&self) -> u32 {
        match self {
            Child::Spawned(c) => c.id(),
            Child::Elevated(e) => e.pid(),
        }
    }

    fn exit_code(&mut self) -> Option<u32> {
        match self {
            Child::Spawned(c) => c.try_wait().ok().flatten().map(|s| s.code().unwrap_or(1) as u32),
            Child::Elevated(e) => e.exit_code(),
        }
    }
}

/// The protected folder a helper that exited with `STORE` complained about.
fn store_root(own: &Env) -> String {
    match store::dir(own) {
        Ok(d) if own.sandbox => d.display().to_string(),
        Ok(d) => d.parent().unwrap_or(&d).display().to_string(),
        Err(e) => e.0,
    }
}

/// The helper's version must be the caller's: a helper of another version is refused (a window and its helper are one build; so are a `uni.exe`
/// and the `uniinstaller.exe` next to it, which is why the caller passes its own version, never this crate's).
pub fn accept_version(client: Client, version: &str) -> std::result::Result<Client, HelperState> {
    if client.version == version { Ok(client) } else { Err(HelperState::Failed { error: "helper of another version".into() }) }
}

/// Starts the helper (`exe --helper ...`) and connects to it (blocking: up to 20 s). The only place that asks for rights; `start_mode` decides how.
/// The error is the state to show. `version` is the caller's own (`env!("CARGO_PKG_VERSION")` of the caller's crate).
pub fn launch(exe: &std::path::Path, own: &Env, version: &str) -> std::result::Result<Client, HelperState> {
    use std::os::windows::process::CommandExt;
    let mode = start_mode(cfg!(debug_assertions), own.sandbox, elevation::is_elevated(), location_of(exe).as_ref())?;
    let failed = |e: String| HelperState::Failed { error: e };
    let (Ok(pipe), Ok(nonce), Ok(sid)) = (new_pipe_name(), random_hex(32), elevation::user_sid()) else {
        return Err(failed("no random numbers or no user SID".into()));
    };
    let common = format!("--helper --pipe {pipe} --nonce {nonce} --client-sid {sid}");
    let started = match mode {
        Mode::Spawn => {
            let Some(root) = own.data_dir.parent() else { return Err(failed("the sandbox folder has no parent".into())) };
            std::process::Command::new(exe)
                .args(common.split(' ').chain(["--sandbox", &root.display().to_string()]))
                .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
                .spawn()
                .map(Child::Spawned)
                .map_err(|e| e.to_string())
        }
        // The canonical path is what is judged above, so a junction in the spelled path cannot be retargeted between the check and the launch.
        Mode::Elevate => elevation::run_elevated(&paths::canonical(exe).unwrap_or_else(|_| exe.to_path_buf()), &common).map(Child::Elevated).map_err(|e| e.0),
    };
    let mut child = match started {
        Ok(c) => c,
        Err(e) if e == elevation::UAC_CANCELLED => return Err(HelperState::Refused {}),
        Err(e) => return Err(failed(e)),
    };
    let connected = Client::connect(&pipe, &nonce, child.pid(), Instant::now() + Duration::from_secs(20), &mut || child.exit_code().is_none());
    match connected {
        Ok(c) => accept_version(c, version),
        Err(e) => {
            std::thread::sleep(Duration::from_millis(300)); // an exiting helper needs a moment to report its code
            Err(match child.exit_code() {
                Some(c) if c as i32 == exit::OTHER_ACCOUNT => HelperState::OtherAccount {},
                Some(c) if c as i32 == exit::STORE => HelperState::StoreBad { path: store_root(own) },
                Some(c) if c as i32 == exit::ENVIRONMENT => failed("environment".into()),
                Some(c) => failed(format!("the helper exited with code {c}")),
                None => failed(e.0),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frame(body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        write_frame(&mut v, body).unwrap();
        v
    }

    #[test]
    fn frames() {
        let mut buf = frame(b"{\"a\":1}");
        buf.extend(frame(b"x"));
        let mut r = Cursor::new(buf);
        assert_eq!(read_frame(&mut r, 100).unwrap().unwrap(), b"{\"a\":1}");
        assert_eq!(read_frame(&mut r, 100).unwrap().unwrap(), b"x");
        assert_eq!(read_frame(&mut r, 100).unwrap(), None, "a clean end before a header");
    }

    #[test]
    fn frame_limits() {
        // a header above the maximum is refused before any body is read or allocated
        let huge = u32::MAX.to_le_bytes().to_vec();
        assert_eq!(read_frame(&mut Cursor::new(huge), MAX_REQUEST).unwrap_err().kind(), io::ErrorKind::InvalidData);
        let over = (MAX_REQUEST as u32 + 1).to_le_bytes().to_vec();
        assert_eq!(read_frame(&mut Cursor::new(over), MAX_REQUEST).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(read_frame(&mut Cursor::new(frame(&vec![b'x'; MAX_REQUEST])), MAX_REQUEST).is_ok(), "exactly the maximum is fine");
        // length 0
        assert_eq!(read_frame(&mut Cursor::new(vec![0, 0, 0, 0]), 10).unwrap_err().kind(), io::ErrorKind::InvalidData);
        // a truncated body and a truncated header
        let mut cut = frame(b"hello");
        cut.truncate(6);
        assert_eq!(read_frame(&mut Cursor::new(cut), 10).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(read_frame(&mut Cursor::new(vec![5, 0]), 10).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(read_frame(&mut Cursor::new(Vec::new()), 10).unwrap(), None);
    }

    #[test]
    fn requests_parse_strictly() {
        assert!(parse_request(b"{bad").is_err());
        assert!(parse_request(b"").is_err());
        assert!(parse_request(br#"{"type":"runCommand","command":"cmd.exe"}"#).is_err(), "an unknown request type");
        assert!(parse_request(br#"{"type":"scan"}"#).is_err(), "a missing field");
        // an extra field is refused on the requests that take an id, so no path can ride along
        for body in [
            r#"{"type":"apply","opId":"op-1","planMs":1,"ids":[],"path":"C:\\Windows"}"#,
            r#"{"type":"restore","opId":"op-1","key":"HKLM\\SOFTWARE"}"#,
            r#"{"type":"begin","appId":"HKCU64:X","hiddenOk":false,"command":"cmd.exe"}"#,
            r#"{"type":"scan","opId":"op-1","path":"C:\\x"}"#,
            r#"{"type":"purge","opId":"op-1","path":"C:\\x"}"#,
            r#"{"type":"hello","proto":1,"nonce":"x","extra":1}"#,
            r#"{"type":"restoreItems","opId":"op-1","items":[],"path":"C:\\x"}"#,
            r#"{"type":"restoreItems","opId":"op-1","items":[{"id":"a","atMs":5,"path":"C:\\x"}]}"#,
            r#"{"type":"restoreItems","opId":"op-1","items":[{"id":"a"}]}"#,
            r#"{"type":"restoreItems","opId":"op-1"}"#,
        ] {
            assert!(parse_request(body.as_bytes()).is_err(), "{body}");
        }
        assert_eq!(
            parse_request(br#"{"type":"restoreItems","opId":"op-1","items":[{"id":"a","atMs":5}]}"#).unwrap(),
            Request::RestoreItems { op_id: "op-1".into(), items: vec![SeenItem { id: "a".into(), at_ms: 5 }] }
        );
        assert_eq!(parse_request(br#"{"type":"purge","opId":"op-1"}"#).unwrap(), Request::Purge { op_id: "op-1".into() });
        assert_eq!(parse_request(br#"{"type":"removePackage","opId":"op-1","keepData":true}"#).unwrap(), Request::RemovePackage { op_id: "op-1".into(), keep_data: true });
        assert_eq!(parse_request(br#"{"type":"reinstall","opId":"op-1","withData":false}"#).unwrap(), Request::Reinstall { op_id: "op-1".into(), with_data: false });
        for body in [
            r#"{"type":"removePackage","opId":"op-1","keepData":true,"family":"X_1"}"#,
            r#"{"type":"removePackage","opId":"op-1"}"#,
            r#"{"type":"reconcile","opId":"op-1","path":"C:\x"}"#,
            r#"{"type":"reinstall","opId":"op-1","withData":true,"package":"X"}"#,
        ] {
            assert!(parse_request(body.as_bytes()).is_err(), "{body}");
        }
        let set = Request::SetBackupSettings { seen_ms: 7, auto_delete: true, days: 30, confirmed: false };
        assert_eq!(parse_request(br#"{"type":"setBackupSettings","seenMs":7,"autoDelete":true,"days":30,"confirmed":false}"#).unwrap(), set);
        assert_eq!(parse_request(&serde_json::to_vec(&set).unwrap()).unwrap(), set, "round trip");
        for body in [
            r#"{"type":"setBackupSettings","seenMs":7,"autoDelete":true,"days":30,"confirmed":false,"path":"C:\\x"}"#,
            r#"{"type":"setBackupSettings","seenMs":7,"autoDelete":true,"days":30}"#,
            r#"{"type":"setBackupSettings","seenMs":7,"autoDelete":true,"days":-1,"confirmed":true}"#,
            r#"{"type":"setBackupSettings","seenMs":7,"autoDelete":true,"days":30,"confirmed":false,"store":"user"}"#,
        ] {
            assert!(parse_request(body.as_bytes()).is_err(), "{body}");
        }
        // a restore point is asked for by program ids and nothing else
        assert_eq!(parse_request(br#"{"type":"restorePoint","appIds":["HKCU64:X"]}"#).unwrap(), Request::RestorePoint { app_ids: vec!["HKCU64:X".into()] });
        for body in [
            r#"{"type":"restorePoint","appIds":["a"],"path":"C:\\x"}"#,
            r#"{"type":"restorePoint","appIds":["a"],"description":"x"}"#,
            r#"{"type":"restorePoint","appIds":["a"],"seq":3}"#,
            r#"{"type":"restorePoint"}"#,
            r#"{"type":"restorePoint","appIds":"a"}"#,
        ] {
            assert!(parse_request(body.as_bytes()).is_err(), "{body}");
        }
        // the components reads take a kind and a name, nothing else
        assert_eq!(parse_request(br#"{"type":"componentsList"}"#).unwrap(), Request::ComponentsList {});
        assert_eq!(
            parse_request(br#"{"type":"componentDetails","kind":"feature","name":"TelnetClient"}"#).unwrap(),
            Request::ComponentDetails { kind: ComponentKind::Feature, name: "TelnetClient".into() }
        );
        for body in [
            r#"{"type":"componentsList","path":"C:\x"}"#,
            r#"{"type":"componentDetails","kind":"feature"}"#,
            r#"{"type":"componentDetails","kind":"driver","name":"x"}"#,
            r#"{"type":"componentDetails","kind":"update","name":"x","image":"C:\x"}"#,
        ] {
            assert!(parse_request(body.as_bytes()).is_err(), "{body}");
        }
        assert_eq!(parse_request(br#"{"type":"apply","opId":"op-1","planMs":5,"ids":["a"]}"#).unwrap(), Request::Apply { op_id: "op-1".into(), plan_ms: 5, ids: vec!["a".into()], unblock: vec![] });
        // `unblock` is additive: an older client's request parses, a newer one's round-trips, and an unknown field next to it is still refused
        let lift = Request::Apply { op_id: "op-1".into(), plan_ms: 5, ids: vec!["a".into()], unblock: vec!["a".into()] };
        assert_eq!(parse_request(&serde_json::to_vec(&lift).unwrap()).unwrap(), lift);
        assert!(!String::from_utf8(serde_json::to_vec(&Request::Apply { op_id: "o".into(), plan_ms: 1, ids: vec![], unblock: vec![] }).unwrap()).unwrap().contains("unblock"), "an empty list is not sent");
        assert!(parse_request(br#"{"type":"apply","opId":"op-1","planMs":5,"ids":["a"],"unblock":["a"],"path":"C:\x"}"#).is_err());
        let native = Request::Native { op_id: "op-2".into(), run: NativeRun { exit_code: Some(0), started_ms: 1, ..Default::default() } };
        assert_eq!(parse_request(&serde_json::to_vec(&native).unwrap()).unwrap(), native, "a native run round-trips");
        let forced = Request::BeginForced { picked: PathBuf::from(r"C:\x\y.exe"), name: "N".into(), publisher: None, uninstaller: None };
        assert_eq!(parse_request(&serde_json::to_vec(&forced).unwrap()).unwrap(), forced);
        let leftovers = Request::BeginLeftovers { app_id: "HKLM64:X".into(), hidden_ok: false, shown: PathBuf::from(r"D:\x\un.exe") };
        assert_eq!(parse_request(&serde_json::to_vec(&leftovers).unwrap()).unwrap(), leftovers);
        assert!(parse_request(br#"{"type":"beginLeftovers","appId":"a","hiddenOk":false,"shown":"D:\\x","exe":"C:\\y"}"#).is_err(), "an unknown field is refused");
    }

    /// The size limits of a restore point request are the helper's own, checked before anything is described or made.
    #[test]
    fn restore_point_request_limits() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "helper_point_limits");
        let mut s = Session::new(PathBuf::new());
        let ask = |s: &mut Session, ids: Vec<String>| dispatch(&env, s, Request::RestorePoint { app_ids: ids });
        let bad = |r: Reply| matches!(&r, Reply::Error { message } if message.contains("1 to 1000"));
        assert!(bad(ask(&mut s, vec![])), "no ids");
        assert!(bad(ask(&mut s, vec!["a".to_string(); MAX_POINT_IDS + 1])), "1001 ids");
        assert!(bad(ask(&mut s, vec![String::new()])), "an empty id");
        assert!(bad(ask(&mut s, vec!["x".repeat(513)])), "a long id");
        assert!(s.point.is_none(), "a refusal leaves no pending point");
        // an id that does not describe is refused by the core, with nothing pending either
        assert!(matches!(ask(&mut s, vec!["HKCU64:NoSuchProgram".into()]), Reply::Error { .. }));
        assert!(s.point.is_none());
    }

    fn client(sid: &str, session: u32) -> ClientInfo {
        ClientInfo { pid: 1, sid: sid.into(), session, elevated: false, exe: PathBuf::new() }
    }

    #[test]
    fn client_check_table() {
        assert!(check_client("S-1-5-21-1", 2, &client("S-1-5-21-1", 2)).is_ok());
        assert!(check_client("S-1-5-21-1", 2, &client("S-1-5-21-2", 2)).unwrap_err().0.contains("another account"));
        assert!(check_client("S-1-5-21-1", 2, &client("S-1-5-21-1", 3)).unwrap_err().0.contains("another session"));
        assert!(check_client("S-1-5-21-1", 2, &client("", 0)).is_err());
    }

    #[test]
    fn nonce_eq_table() {
        let n = "ab".repeat(32);
        assert!(nonce_eq(&n, &n));
        assert!(!nonce_eq(&n, &format!("{}ac", "ab".repeat(31))), "the last byte differs");
        assert!(!nonce_eq(&n, &format!("ac{}", "ab".repeat(31))), "the first byte differs");
        assert!(!nonce_eq(&n, &n[..63]), "shorter");
        assert!(!nonce_eq(&n[..63], &n), "longer");
        assert!(!nonce_eq(&n, ""));
        assert!(nonce_eq("", ""));
    }

    #[test]
    fn random_and_names() {
        let a = random_hex(16).unwrap();
        assert_eq!(a.len(), 32);
        assert!(lower_hex(&a, 32));
        assert_ne!(a, random_hex(16).unwrap());
        let n = new_pipe_name().unwrap();
        assert!(n.starts_with(PIPE_PREFIX) && lower_hex(&n[PIPE_PREFIX.len()..], 32));
        assert_eq!(pipe_sddl("S-1-5-21-1-2-3-1001"), "D:P(A;;GA;;;SY)(A;;0x12019b;;;S-1-5-21-1-2-3-1001)");
    }

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// The checks of `run_main` that end before anything is opened or served.
    #[test]
    fn run_main_exit_codes() {
        let pipe = format!("{PIPE_PREFIX}{}", "0a".repeat(16));
        let nonce = "1f".repeat(32);
        let base = argv(&["--pipe", &pipe, "--nonce", &nonce, "--client-sid", "S-1-5-21-1-2-3-1001"]);
        assert_eq!(run_main(&argv(&["--install"]), "t"), exit::REFUSED, "bad arguments");
        assert_eq!(run_main(&[], "t"), exit::REFUSED);
        #[cfg(debug_assertions)]
        assert_eq!(run_main(&base, "t"), exit::REFUSED, "a debug build serves only the sandbox, and never reaches the real system");
        // another account: the SID differs, so nothing is opened (a sandbox folder is needed to get that far in a debug build)
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join(crate::env::SANDBOX_MARKER), b"").unwrap();
        let with_sandbox = [base, argv(&["--sandbox", t.path().to_str().unwrap()])].concat();
        assert_eq!(run_main(&with_sandbox, "t"), exit::OTHER_ACCOUNT);
        assert!(!t.path().join(store::SANDBOX_DIR).exists(), "the store of another account is not even created");
        let missing = t.path().join("nope");
        let gone = argv(&["--pipe", &pipe, "--nonce", &nonce, "--client-sid", "S-1-5-18", "--sandbox", missing.to_str().unwrap()]);
        assert_eq!(run_main(&gone, "t"), exit::ERROR, "an invalid sandbox folder never falls back to the real system");
    }

    #[test]
    fn args_table() {
        let pipe = format!("{PIPE_PREFIX}{}", "0a".repeat(16));
        let nonce = "1f".repeat(32);
        let good = argv(&["--pipe", &pipe, "--nonce", &nonce, "--client-sid", "S-1-5-21-1-2-3-1001"]);
        let a = parse_args(&good).unwrap();
        assert_eq!((a.pipe.as_str(), a.nonce.as_str(), a.client_sid.as_str(), a.sandbox.clone()), (pipe.as_str(), nonce.as_str(), "S-1-5-21-1-2-3-1001", None));
        // flag order does not matter, and a sandbox folder is accepted
        let sb = parse_args(&argv(&["--client-sid", "S-1-5-18", "--sandbox", r"C:\sb", "--nonce", &nonce, "--pipe", &pipe])).unwrap();
        assert_eq!(sb.sandbox, Some(PathBuf::from(r"C:\sb")));
        let with = |extra: &[&str]| parse_args(&[good.clone(), argv(extra)].concat());
        for (what, bad) in [
            ("an unknown flag", with(&["--install"])),
            ("a duplicate", with(&["--pipe", &pipe])),
            ("a relative sandbox", with(&["--sandbox", r"sb\x"])),
            ("a UNC sandbox", with(&["--sandbox", r"\\srv\sh"])),
            ("a bare word", with(&["x"])),
            ("a flag without value", with(&["--sandbox"])),
        ] {
            assert!(bad.is_err(), "{what}");
        }
        let set = |i: usize, v: &str| {
            let mut a = good.clone();
            a[i] = v.to_string();
            parse_args(&a)
        };
        assert!(set(1, "uniinstaller-helper-xyz").is_err(), "a bad pipe name");
        assert!(set(1, &format!("other-{}", "0a".repeat(16))).is_err(), "a bad prefix");
        assert!(set(1, &format!("{PIPE_PREFIX}{}", "0A".repeat(16))).is_err(), "an uppercase pipe name");
        assert!(set(3, &"1F".repeat(32)).is_err(), "an uppercase nonce");
        assert!(set(3, &"1f".repeat(31)).is_err(), "a short nonce");
        for sid in ["", "S-1-", "S-2-5-1", "S-1-5-x", "s-1-5-18", &format!("S-1-{}", "5-".repeat(120))] {
            assert!(set(5, sid).is_err(), "{sid}");
        }
        assert!(parse_args(&good[..4]).is_err(), "a missing SID");
        assert!(parse_args(&[]).is_err());
    }

    #[test]
    fn start_mode_table() {
        let un = |why: &str| Err(HelperState::Unavailable { why: why.into() });
        // (debug, sandbox, elevated, location)
        assert_eq!(start_mode(false, false, false, None), Ok(Mode::Elevate), "a release build on the real system asks for rights");
        assert_eq!(start_mode(true, false, false, None), un("debug"), "a debug build never does");
        assert_eq!(start_mode(true, true, false, None), Ok(Mode::Spawn), "in the sandbox a debug build spawns an unelevated child");
        assert_eq!(start_mode(false, true, false, None), Ok(Mode::Spawn));
        for (debug, sandbox) in [(false, false), (true, false), (true, true), (false, true)] {
            assert_eq!(start_mode(debug, sandbox, true, None), un("elevated"), "an elevated process already has the rights (debug {debug}, sandbox {sandbox})");
            assert_eq!(start_mode(debug, sandbox, true, Some(&Location::Network)), un("elevated"), "elevated wins over the location");
        }
        // the location rule gates `runas` only
        let bad = [Location::Shared { path: "D:/x".into() }, Location::NoAcl, Location::Network, Location::Unknown { path: "p".into() }];
        assert_eq!(start_mode(false, false, false, Some(&Location::Private)), Ok(Mode::Elevate));
        for l in &bad {
            assert_eq!(start_mode(false, false, false, Some(l)), un("location"), "{l:?}");
            assert_eq!(start_mode(false, true, false, Some(l)), Ok(Mode::Spawn), "the sandbox's child is never gated ({l:?})");
            assert_eq!(start_mode(true, false, false, Some(l)), un("debug"), "a debug build says debug first ({l:?})");
        }
    }

    #[test]
    fn location_of_follows_the_marker() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("uniinstaller.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        assert_eq!(location_of(&exe), None, "an installed copy is not judged (portable::rule_applies)");
        std::fs::write(t.path().join(portable::MARKER), b"").unwrap();
        assert!(location_of(&exe).is_some(), "a portable copy is");
    }

    #[test]
    fn helper_state_json() {
        let j = |s: HelperState| serde_json::to_string(&s).unwrap();
        assert_eq!(j(HelperState::On { version: "x".into() }), r#"{"state":"on","version":"x"}"#);
        assert_eq!(j(HelperState::StoreBad { path: "C:/pd/uniinstaller".into() }), r#"{"state":"storeBad","path":"C:/pd/uniinstaller"}"#);
        assert_eq!(j(HelperState::Off {}), r#"{"state":"off"}"#);
        assert_eq!(j(HelperState::OtherAccount {}), r#"{"state":"otherAccount"}"#);
        assert_eq!(j(HelperState::Unavailable { why: "debug".into() }), r#"{"state":"unavailable","why":"debug"}"#);
        assert_eq!(j(HelperState::Unavailable { why: "location".into() }), r#"{"state":"unavailable","why":"location"}"#);
        assert_eq!(j(HelperState::Failed { error: "e".into() }), r#"{"state":"failed","error":"e"}"#);
    }
}
