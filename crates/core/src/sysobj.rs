//! Windows services and scheduled tasks as leftovers: readers (read-only) and the system calls that remove or recreate them.
//!
//! On the real system services are read from `Env.services` (the registry) and the Service Control Manager (`QueryServiceStatus`),
//! tasks through the Task Scheduler 2.0 COM API. In a sandbox both live under the sandbox registry key: a service is
//! `env.services\<name>` (the same layout as the real Services keys, so one reader serves both) and a task is a key
//! `env.tasks\<folder>\<name>` with the values `Xml`, `Actions` (multi-string), `Other` and `Enabled`.
//! Every destructive function branches on `env.sandbox` at the bottom (the house pattern); the real branch is unreachable from tests
//! on the host and runs only through the Windows Sandbox lab.
use crate::command::split_command;
use crate::env::Env;
use crate::model::*;
use crate::expand::{expand_for_me, expand_system};
use crate::registry::{self, read_dword};
use std::io;
use std::path::{Path, PathBuf};
use winreg::RegKey;
use winreg::RegValue;
use winreg::enums::*;

/// `Type & TYPE_DRIVERS`: kernel and file-system drivers.
pub const TYPE_DRIVERS: u32 = 0x0F;
/// `Type & TYPE_WIN32`: own-process and shared-process services.
pub const TYPE_WIN32: u32 = 0x30;
/// `Type & TYPE_USER`: per-user services (user-own, user-share).
pub const TYPE_USER: u32 = 0xC0;
/// Why a removed service is still listed: the SCM only marked it for deletion.
pub const DEFERRED: &str = "marked for deletion: Windows removes it when the last open handle closes, at the latest after a restart";

/// A service as the registry says it (one key under `Services`).
#[derive(Debug, Clone, PartialEq)]
pub struct Svc {
    pub name: String,
    /// `Type`, 0 when missing.
    pub kind: u32,
    /// `ImagePath`, normalised by `image_text` (empty when missing).
    pub image: String,
    /// `Parameters\ServiceDll` (svchost services), normalised.
    pub dll: Option<String>,
    pub group: Option<String>,
    /// `DependOnService` names and `DependOnGroup` names prefixed with `+`.
    pub depends: Vec<String>,
    /// `DeleteFlag` = 1: the SCM removes the key when the last handle closes.
    pub marked: bool,
}

/// What the startup manager reads of a task besides its actions (docs/startup.md).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TaskInfo {
    /// An enabled logon trigger / boot trigger.
    pub logon: bool,
    pub boot: bool,
    /// `LastRunTime` (ms since the Unix epoch), `None` before 2000 or when the task never ran.
    pub last_run_ms: Option<u64>,
    pub principal: Principal,
    /// `TASK_LOGON_TYPE` of the principal (1 and 6 keep a password), 0 when unknown.
    pub logon_type: u32,
}

/// A scheduled task: its path (`\Vendor\Name`), the command line of every exec action, the number of other actions
/// (COM handlers, e-mail, message boxes) and whether it is enabled.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub path: String,
    pub actions: Vec<String>,
    /// The working folder of each exec action, parallel to `actions` (empty = none; stand-ins always empty). Read by `who` only.
    pub dirs: Vec<String>,
    pub other: u32,
    pub enabled: bool,
    pub info: TaskInfo,
}

fn io_err(e: windows::core::Error) -> io::Error {
    let c = e.code().0 as u32;
    if c >> 16 == 0x8007 { io::Error::from_raw_os_error((c & 0xFFFF) as i32) } else { io::Error::other(e.message()) }
}

fn utf16(bytes: &[u8]) -> String {
    let u: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&u)
}

fn multi_text(vtype: RegType, bytes: &[u8]) -> Vec<String> {
    if !matches!(vtype, RegType::REG_MULTI_SZ | RegType::REG_SZ) {
        return vec![];
    }
    utf16(bytes).split('\0').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

fn multi(k: &RegKey, name: &str) -> Vec<String> {
    k.get_raw_value(name).map(|v| multi_text(v.vtype, &v.bytes)).unwrap_or_default()
}

pub(crate) fn check_name(name: &str) -> io::Result<()> {
    if name.is_empty() || name.len() > 256 || name.contains(['\\', '/']) {
        return Err(io::Error::other("invalid service name"));
    }
    Ok(())
}

pub(crate) fn check_path(path: &str) -> io::Result<()> {
    let bad = !path.starts_with('\\') || path[1..].split('\\').any(|c| c.is_empty() || c == "." || c == "..") || path.len() > 520;
    if bad {
        return Err(io::Error::other("invalid task path"));
    }
    Ok(())
}

/// The program text of a service as a path: environment expanded, `\??\` and `\\?\` prefixes dropped (also right after an opening
/// quote), `\SystemRoot\...` and a relative `system32\...` turned into the Windows folder. Pure apart from the system environment.
/// `%VAR%` expands in the system environment, which is what the Service Control Manager uses (docs/services.md): a per-user name stays literal, so
/// the path is not local-absolute and matches nothing, and the process environment (`HKCU\Environment`) never steers it.
pub fn image_text(raw: &str, windows_dir: &Path) -> String {
    let s = expand_system(raw);
    let s = s.trim();
    let (quote, rest) = match s.strip_prefix('"') {
        Some(r) => ("\"", r),
        None => ("", s),
    };
    let lower = rest.to_lowercase();
    let win = windows_dir.display().to_string();
    let win = win.trim_end_matches('\\');
    let rest = if lower.starts_with(r"\??\") || lower.starts_with(r"\\?\") && !lower.starts_with(r"\\?\unc\") {
        rest[4..].to_string()
    } else if lower.starts_with(r"\systemroot\") {
        format!("{win}\\{}", &rest[12..])
    } else if lower.starts_with(r"system32\") {
        format!("{win}\\{rest}")
    } else {
        rest.to_string()
    };
    format!("{quote}{rest}")
}

/// The program a service runs: its ServiceDll, else the exe `split_command` finds in its command line (a bare name resolves to System32),
/// else the command line's first token (quoted, or up to the first space) when no such file exists (a removed program).
pub fn service_binary(s: &Svc, system_dir: &Path) -> PathBuf {
    service_binary_in(s, system_dir, &crate::paths::look)
}

/// `service_binary` with the file test behind `look` (a restore asks whether the program is still in a quarantined folder). A command line that
/// cannot be looked at (`Unknown`) falls back to the first token, as a missing program does.
pub fn service_binary_in(s: &Svc, system_dir: &Path, look: &dyn Fn(&Path) -> crate::paths::Look) -> PathBuf {
    if let Some(d) = &s.dll {
        return PathBuf::from(d.trim().trim_matches('"'));
    }
    if let Ok((exe, _)) = split_command(&s.image, system_dir, look) {
        return exe;
    }
    let t = s.image.trim();
    PathBuf::from(match t.strip_prefix('"') {
        Some(r) => r.split('"').next().unwrap_or(r),
        None => t.split(' ').next().unwrap_or(t),
    })
}

/// True when the first component of the task path is `Microsoft` (any case): Windows' own tasks. Compared by component, so
/// `\Microsoft Office\x` is not Windows'.
pub fn is_windows_task(path: &str) -> bool {
    path.trim_start_matches('\\').split('\\').next().is_some_and(|c| c.eq_ignore_ascii_case("Microsoft"))
}

/// Who a task runs as: it decides whose environment expands its command lines (`task_text`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Principal {
    /// The current user.
    Me,
    /// SYSTEM, LOCAL SERVICE or NETWORK SERVICE.
    System,
    /// Another user or a group (not told apart: the rule is the same).
    Other,
    /// No principal, or one that could not be resolved.
    #[default]
    Unknown,
}

impl Principal {
    pub fn name(self) -> &'static str {
        match self {
            Principal::Me => "me",
            Principal::System => "system",
            Principal::Other => "other",
            Principal::Unknown => "unknown",
        }
    }
}

/// The principal of a SID string (`S-1-...`), `me` being the current user's SID. Pure.
pub fn principal_of_sid(sid: &str, me: &str) -> Principal {
    if !me.is_empty() && sid.eq_ignore_ascii_case(me) {
        Principal::Me
    } else if ["S-1-5-18", "S-1-5-19", "S-1-5-20"].iter().any(|s| s.eq_ignore_ascii_case(sid)) {
        Principal::System
    } else if sid.to_ascii_uppercase().starts_with("S-1-") {
        Principal::Other
    } else {
        Principal::Unknown
    }
}

/// The text of a task command line or working folder: a task of the current user expands in that user's environment, accepted only where it is
/// the trusted default of the profile (`expand_for_me`); any other task, or a text that does not pass, in the system environment, where a per-user
/// name stays literal and so matches nothing. `profile` is `Some` only for a task of the current user. Pure apart from the environments.
// shortcut: a per-user variable of a task whose principal is not the current user is not expanded, so such a task is not found (the Task Scheduler
// would expand it in that user's environment, which is not read); read other users' environments if a lab run or a user report shows one.
pub fn task_text(raw: &str, profile: Option<&Path>) -> String {
    match profile {
        Some(p) => expand_for_me(raw, p).unwrap_or_else(|_| expand_system(raw)),
        None => expand_system(raw),
    }
}

/// The current user's profile folder: HKLM `ProfileList\<own SID>\ProfileImagePath`, expanded in the system environment (administrator-writable,
/// unlike `%USERPROFILE%`). `None` when it is absent or not a local absolute path.
pub fn own_profile(env: &Env) -> Option<PathBuf> {
    let sid = crate::elevation::user_sid().ok()?;
    let k = registry::open(&env.profile_list.child(&sid), KEY_READ).ok()?;
    let p = PathBuf::from(expand_system(registry::read_string(&k, "ProfileImagePath", false)?.trim()));
    crate::paths::is_local_abs(&p).then_some(p)
}

fn dword(v: &RegVal) -> Option<u32> {
    (v.kind == 4 && v.data.len() == 4).then(|| u32::from_le_bytes([v.data[0], v.data[1], v.data[2], v.data[3]]))
}

fn node_text(n: &RegNode, name: &str) -> Option<String> {
    let v = n.values.iter().find(|v| v.name.eq_ignore_ascii_case(name))?;
    matches!(v.kind, 1 | 2).then(|| utf16(&v.data).trim_end_matches('\0').to_string())
}

/// A `Svc` from a captured key (a backup): the same fields `read_svc` reads from the live key; no dependencies, never marked.
pub fn svc_of_node(name: &str, node: &RegNode, windows_dir: &Path) -> Svc {
    let kind = node.values.iter().find(|v| v.name.eq_ignore_ascii_case("Type")).and_then(dword).unwrap_or(0);
    let dll = node.keys.iter().find(|k| k.name.eq_ignore_ascii_case("Parameters")).and_then(|p| node_text(p, "ServiceDll")).map(|d| image_text(&d, windows_dir));
    Svc {
        name: name.to_string(),
        kind,
        image: node_text(node, "ImagePath").map(|i| image_text(&i, windows_dir)).unwrap_or_default(),
        dll,
        group: node_text(node, "Group").filter(|g| !g.is_empty()),
        depends: vec![],
        marked: false,
    }
}

fn read_svc(name: &str, k: &RegKey, windows_dir: &Path) -> Svc {
    let dll = k
        .open_subkey_with_flags("Parameters", KEY_READ)
        .ok()
        .and_then(|p| registry::read_string(&p, "ServiceDll", false))
        .map(|d| image_text(&d, windows_dir));
    let mut depends = multi(k, "DependOnService");
    depends.extend(multi(k, "DependOnGroup").into_iter().map(|g| format!("+{g}")));
    Svc {
        name: name.to_string(),
        kind: read_dword(k, "Type").unwrap_or(0),
        image: registry::read_string(k, "ImagePath", false).map(|i| image_text(&i, windows_dir)).unwrap_or_default(),
        dll,
        group: registry::read_string(k, "Group", false).filter(|g| !g.is_empty()),
        depends,
        marked: read_dword(k, "DeleteFlag") == Some(1),
    }
}

/// Every service key under `Env.services` (marked ones included) and how many keys could not be opened (skipped).
fn read_services(env: &Env) -> io::Result<(Vec<Svc>, usize)> {
    let root = match registry::open(&env.services, KEY_READ) {
        Ok(k) => k,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((vec![], 0)),
        Err(e) => return Err(io::Error::new(e.kind(), format!("cannot read the services: {e}"))),
    };
    let (mut out, mut unreadable) = (Vec::new(), 0);
    for name in root.enum_keys() {
        let Ok(name) = name else {
            unreadable += 1;
            continue;
        };
        match root.open_subkey_with_flags(&name, KEY_READ) {
            Ok(k) => out.push(read_svc(&name, &k, &env.folders.windows_dir)),
            Err(_) => unreadable += 1,
        }
    }
    Ok((out, unreadable))
}

/// Lenient: detection and force rule 11 (a key we cannot open is not offered).
// shortcut: each scan enumerates all services and tasks once; cache them per session if previews get slow (timings in docs/services.md).
pub fn services(env: &Env) -> io::Result<Vec<Svc>> {
    read_services(env).map(|x| x.0)
}

/// Strict: a service is offered only when every other key could be read (fail closed).
// shortcut: any dependent blocks, including one of the same program and a group dependency; remove the program that owns the dependent
// first; that removal frees it, so search again after the apply.
pub fn dependents(env: &Env, s: &Svc) -> io::Result<Vec<String>> {
    let (all, unreadable) = read_services(env)?;
    dependents_of(&all, unreadable, s)
}

/// Pure: names of non-marked services that depend on `s` by name (DependOnService) or on its group (DependOnGroup, stored as `+group`).
fn dependents_of(all: &[Svc], unreadable: usize, s: &Svc) -> io::Result<Vec<String>> {
    if unreadable > 0 {
        return Err(io::Error::other(format!("{unreadable} service keys cannot be read")));
    }
    Ok(all
        .iter()
        .filter(|o| !o.marked && !o.name.eq_ignore_ascii_case(&s.name))
        .filter(|o| {
            o.depends.iter().any(|d| d.eq_ignore_ascii_case(&s.name) || s.group.as_deref().is_some_and(|g| d.strip_prefix('+').is_some_and(|x| x.eq_ignore_ascii_case(g))))
        })
        .map(|o| o.name.clone())
        .collect())
}

/// One service, `None` when its key is absent or marked for deletion.
pub fn service(env: &Env, name: &str) -> io::Result<Option<Svc>> {
    check_name(name)?;
    match registry::open(&env.services.child(name), KEY_READ) {
        Ok(k) => Ok(Some(read_svc(name, &k, &env.folders.windows_dir)).filter(|s| !s.marked)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether the service is not stopped. Sandbox stand-ins never run.
pub fn running(env: &Env, name: &str) -> io::Result<bool> {
    check_name(name)?;
    if env.sandbox {
        return Ok(false);
    }
    real::running(name)
}

/// Every task the scheduler lists (hidden ones too). Errors of single tasks and folders are skipped.
pub fn tasks(env: &Env) -> io::Result<Vec<Task>> {
    tasks_counted(env).map(|(t, _)| t)
}

/// `tasks` and how many tasks and folders the real reader skipped (a failed `GetTasks`, `get_Item` or `GetFolders`, a definition it could not read);
/// stand-ins skip none. `who` says "not all tasks were looked at" with it.
pub fn tasks_counted(env: &Env) -> io::Result<(Vec<Task>, u32)> {
    tasks_read(env, |profile| real::tasks(profile, None))
}

/// `tasks_counted` read as the scheduler was read before the workers: one connection, one walk. For measurements only (`tests/real_system.rs` checks that
/// both readers return the same tasks).
pub fn tasks_sequential(env: &Env) -> io::Result<(Vec<Task>, u32)> {
    tasks_read(env, |profile| real::tasks_walk(profile, None))
}

fn tasks_read(env: &Env, real_read: impl FnOnce(Option<&Path>) -> windows::core::Result<(Vec<Task>, u32)>) -> io::Result<(Vec<Task>, u32)> {
    let (mut out, skipped) = match &env.tasks {
        Some(root) => (stand_in_tasks(root, own_profile(env).as_deref())?, 0),
        None => real_read(own_profile(env).as_deref()).map_err(io_err)?,
    };
    out.sort_by_key(|t| t.path.to_lowercase());
    Ok((out, skipped))
}

/// For measurements only (`tests/real_system.rs`): the raw text of every exec action and working folder of every task the real scheduler lists,
/// with the task's principal. Real system only.
pub fn measure_tasks(env: &Env) -> io::Result<Vec<(String, Principal)>> {
    if env.tasks.is_some() {
        return Err(io::Error::other("measured on the real scheduler only"));
    }
    let mut sink = Vec::new();
    real::tasks(own_profile(env).as_deref(), Some(&mut sink)).map_err(io_err)?;
    Ok(sink)
}

/// One task and its XML, `None` when it does not exist.
pub fn task(env: &Env, path: &str) -> io::Result<Option<(Task, String)>> {
    check_path(path)?;
    match &env.tasks {
        Some(root) => stand_in_task(root, path, own_profile(env).as_deref()),
        None => real::task(path, own_profile(env).as_deref()).map_err(io_err),
    }
}

// ---------- sandbox stand-ins ----------

fn stand_in_key(root: &RegPath, path: &str) -> RegPath {
    path.split('\\').filter(|c| !c.is_empty()).fold(root.clone(), |k, c| k.child(c))
}

/// The stand-in's principal: its optional `User` value (a SID string); without one it is another principal.
fn stand_in_principal(k: &RegKey) -> Principal {
    let me = crate::elevation::user_sid().unwrap_or_default();
    registry::read_string(k, "User", false).map_or(Principal::Unknown, |u| principal_of_sid(u.trim(), &me))
}

fn task_of_key(path: &str, k: &RegKey, profile: Option<&Path>) -> Option<(Task, String)> {
    let xml = registry::read_string(k, "Xml", false)?;
    let mine = if stand_in_principal(k) == Principal::Me { profile } else { None };
    let actions = multi(k, "Actions").iter().map(|a| task_text(a, mine).trim().to_string()).collect();
    let triggers = multi(k, "Triggers");
    let has = |t: &str| triggers.iter().any(|x| x.eq_ignore_ascii_case(t));
    let info = TaskInfo {
        logon: has("logon"),
        boot: has("boot"),
        last_run_ms: k.get_value::<u64, _>("LastRun").ok().filter(|m| *m > 0),
        principal: stand_in_principal(k),
        logon_type: read_dword(k, "LogonType").unwrap_or(0),
    };
    let task = Task { path: path.to_string(), actions, dirs: vec![], other: read_dword(k, "Other").unwrap_or(0), enabled: read_dword(k, "Enabled").unwrap_or(1) != 0, info };
    Some((task, xml))
}

fn stand_in_task(root: &RegPath, path: &str, profile: Option<&Path>) -> io::Result<Option<(Task, String)>> {
    match registry::open(&stand_in_key(root, path), KEY_READ) {
        Ok(k) => Ok(task_of_key(path, &k, profile)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn stand_in_tasks(root: &RegPath, profile: Option<&Path>) -> io::Result<Vec<Task>> {
    fn walk(k: &RegKey, folder: &str, out: &mut Vec<Task>, profile: Option<&Path>) {
        for n in k.enum_keys().flatten() {
            let Ok(sub) = k.open_subkey_with_flags(&n, KEY_READ) else { continue };
            let path = format!("{folder}\\{n}");
            match task_of_key(&path, &sub, profile) {
                Some((t, _)) => out.push(t),
                None => walk(&sub, &path, out, profile),
            }
        }
    }
    let k = match registry::open(root, KEY_READ) {
        Ok(k) => k,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    walk(&k, "", &mut out, profile);
    Ok(out)
}

/// Writes a task stand-in under the sandbox's task key (seed and tests). Refuses a real environment. The XML is a fixed comment: the
/// stand-in has no scheduler behind it.
pub fn sandbox_task(env: &Env, path: &str, actions: &[String], other: u32) -> crate::Result<()> {
    let Some(root) = env.tasks.as_ref().filter(|_| env.sandbox) else { return Err("task stand-ins exist only in a sandbox".into()) };
    check_path(path)?;
    Ok(write_stand_in(root, path, &format!("<Task><!-- sandbox stand-in: {path} --></Task>"), actions, other, true)?)
}

/// Sets the stand-in's `User` value (a SID string): the principal that decides whose environment expands its actions. Sandbox only.
pub fn sandbox_task_user(env: &Env, path: &str, sid: &str) -> crate::Result<()> {
    let Some(root) = env.tasks.as_ref().filter(|_| env.sandbox) else { return Err("task stand-ins exist only in a sandbox".into()) };
    check_path(path)?;
    let k = registry::open(&stand_in_key(root, path), KEY_ALL_ACCESS)?;
    Ok(registry::set_string(&k, "User", sid, false)?)
}

/// Sets the startup-manager values of a task stand-in: its triggers (`logon`, `boot`), its last run (ms) and its logon type (1 and 6 keep a password).
/// Sandbox only.
pub fn sandbox_task_startup(env: &Env, path: &str, triggers: &[&str], last_run_ms: Option<u64>, logon_type: u32) -> crate::Result<()> {
    let Some(root) = env.tasks.as_ref().filter(|_| env.sandbox) else { return Err("task stand-ins exist only in a sandbox".into()) };
    check_path(path)?;
    let k = registry::open(&stand_in_key(root, path), KEY_ALL_ACCESS)?;
    let mut bytes: Vec<u8> = triggers.iter().flat_map(|a| a.encode_utf16().chain(Some(0))).flat_map(u16::to_le_bytes).collect();
    bytes.extend([0, 0]);
    k.set_raw_value("Triggers", &RegValue { bytes: std::borrow::Cow::Owned(bytes), vtype: RegType::REG_MULTI_SZ })?;
    if let Some(ms) = last_run_ms {
        k.set_value("LastRun", &ms)?;
    }
    registry::set_dword(&k, "LogonType", logon_type)?;
    // the stand-in's Xml carries these values, so that a task recreated from its backup keeps them (`recreate_task`)
    let user = registry::read_string(&k, "User", false).unwrap_or_default();
    let xml = format!("<Task><!-- sandbox stand-in: {path} |triggers={}|logon={logon_type}|user={user}|last={} --></Task>", triggers.join(","), last_run_ms.unwrap_or(0));
    registry::set_string(&k, "Xml", &xml, false)?;
    Ok(())
}

/// Puts back the startup values a stand-in's Xml carries (`sandbox_task_startup`); a plain stand-in has none.
fn restore_stand_in_extras(root: &RegPath, path: &str, xml: &str) -> io::Result<()> {
    let Some(marks) = xml.split_once('|').map(|x| x.1) else { return Ok(()) };
    let get = |name: &str| marks.split('|').find_map(|m| m.strip_prefix(name).and_then(|v| v.strip_prefix('='))).map(|v| v.trim_end_matches(" -->").trim_end_matches("-->").trim().to_string());
    let k = registry::open(&stand_in_key(root, path), KEY_ALL_ACCESS)?;
    if let Some(u) = get("user").filter(|u| !u.is_empty()) {
        registry::set_string(&k, "User", &u, false)?;
    }
    let triggers: Vec<String> = get("triggers").unwrap_or_default().split(',').filter(|t| !t.is_empty()).map(str::to_string).collect();
    let mut bytes: Vec<u8> = triggers.iter().flat_map(|a| a.encode_utf16().chain(Some(0))).flat_map(u16::to_le_bytes).collect();
    bytes.extend([0, 0]);
    k.set_raw_value("Triggers", &RegValue { bytes: std::borrow::Cow::Owned(bytes), vtype: RegType::REG_MULTI_SZ })?;
    if let Some(ms) = get("last").and_then(|v| v.parse::<u64>().ok()).filter(|m| *m > 0) {
        k.set_value("LastRun", &ms)?;
    }
    registry::set_dword(&k, "LogonType", get("logon").and_then(|v| v.parse().ok()).unwrap_or(0))
}

fn write_stand_in(root: &RegPath, path: &str, xml: &str, actions: &[String], other: u32, enabled: bool) -> io::Result<()> {
    let k = registry::create(&stand_in_key(root, path), KEY_ALL_ACCESS)?;
    registry::set_string(&k, "Xml", xml, false)?;
    let mut bytes: Vec<u8> = actions.iter().flat_map(|a| a.encode_utf16().chain(Some(0))).flat_map(u16::to_le_bytes).collect();
    bytes.extend([0, 0]);
    k.set_raw_value("Actions", &RegValue { bytes: std::borrow::Cow::Owned(bytes), vtype: RegType::REG_MULTI_SZ })?;
    registry::set_dword(&k, "Other", other)?;
    registry::set_dword(&k, "Enabled", u32::from(enabled))
}

// ---------- removing and recreating ----------
// Callers: `ops::apply` and `ops::restore` only, both behind `ops::guard`. The real branches never run in a debug build and, in a
// release build, are exercised only inside Windows Sandbox through the lab (`lab/lab.ps1`).

/// A real service or task is never changed by a debug build, whatever the caller does (tests and `tauri dev` run in debug).
pub(crate) fn real_guard() -> io::Result<()> {
    if cfg!(debug_assertions) {
        return Err(io::Error::other("debug build: real services and tasks are never changed"));
    }
    Ok(())
}

/// How long a running service is given to stop.
// shortcut: the stop waits 30 s with no stop button and never kills; services are not registered with the Restart Manager, so a service that
// does not stop ends Locked and can be retried by hand or after a restart (docs/locked.md); add a "stop waiting" button when users meet one.
const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Stops the service if it runs (never kills it: after `STOP_WAIT` the call fails with 1053 and nothing is deleted) and deletes it
/// through the Service Control Manager. Returns true when the SCM only marked it for deletion and the key is still there.
// shortcut: a service the SCM only marked for deletion ends `Removed` with the `DEFERRED` detail; there is no per-item PendingReboot status.
pub fn remove_service(env: &Env, name: &str) -> io::Result<bool> {
    check_name(name)?;
    if env.sandbox {
        registry::delete_key(&env.services.child(name))?;
        return Ok(false);
    }
    real_guard()?;
    real::remove_service(name, &env.services.child(name))
}

/// The "DACL" of a sandbox task folder that carries no `Sddl` value.
pub(crate) const STAND_IN_SDDL: &str = "D:(stand-in)";

/// Whether the folder that held a removed task may go with it: not the root, and not `\Microsoft` or anything below it (whole segments, any case:
/// `\MicrosoftEdgeUpdate` is another folder). Pure. Only the direct parent is ever considered.
pub(crate) fn folder_may_go(parent: &str) -> bool {
    let first = parent.split('\\').find(|s| !s.is_empty());
    first.is_some_and(|f| !f.eq_ignore_ascii_case("Microsoft"))
}

/// Deletes the task through the Task Scheduler, then its direct parent folder when that is now empty and not the root or `\Microsoft` (`folder_may_go`).
/// Returns the folder that went (its path and DACL, for the restore); any problem with the folder keeps it and never fails the task's deletion.
// shortcut: the TaskCache tree entry and the svchost group list entries stay; only the direct parent folder goes, so an emptied vendor folder above it
// stays (`\GoogleSystem` after `\GoogleSystem\GoogleUpdater`); History does not show that a folder went (the record has it).
pub fn delete_task(env: &Env, path: &str) -> io::Result<Option<TaskFolder>> {
    check_path(path)?;
    let parent = path.rsplit_once('\\').map_or("", |(p, _)| p);
    match &env.tasks {
        Some(root) if env.sandbox => {
            registry::delete_key(&stand_in_key(root, path))?;
            Ok(folder_may_go(parent).then(|| stand_in_folder_go(root, parent)).flatten())
        }
        _ => {
            real_guard()?;
            real::delete_task(path).map_err(io_err)?;
            Ok(folder_may_go(parent).then(|| real::delete_folder_if_empty(parent)).flatten())
        }
    }
}

/// The sandbox's stand-in for the emptied folder: the key with no subkey goes, with the `Sddl` value it carries (or the fixed stand-in text).
fn stand_in_folder_go(root: &RegPath, parent: &str) -> Option<TaskFolder> {
    let key = stand_in_key(root, parent);
    let k = registry::open(&key, KEY_ALL_ACCESS).ok()?;
    if k.enum_keys().next().is_some() || k.get_raw_value("Xml").is_ok() {
        return None; // a folder with a subfolder, or not a folder at all
    }
    let sddl = registry::read_string(&k, "Sddl", false).unwrap_or_else(|| STAND_IN_SDDL.to_string());
    drop(k);
    registry::delete_key(&key).ok()?;
    Some(TaskFolder { path: parent.to_string(), sddl })
}

/// Enables or disables a task (the startup manager, docs/startup.md): the stand-in's `Enabled` value, or `IRegisteredTask::put_Enabled`. Nothing else
/// about the task changes, and a running task is not stopped.
pub fn set_task_enabled(env: &Env, path: &str, on: bool) -> io::Result<()> {
    check_path(path)?;
    match &env.tasks {
        Some(root) if env.sandbox => registry::set_dword(&registry::open(&stand_in_key(root, path), KEY_ALL_ACCESS)?, "Enabled", u32::from(on)),
        _ => {
            real_guard()?;
            real::set_task_enabled(path, on).map_err(io_err)
        }
    }
}

/// Sets a service's start type to automatic (2) or manual (3), and its delayed flag when `delayed` is given: the only two values the startup manager
/// ever writes (never disabled, boot or system). A running service is not stopped.
pub fn set_service_start(env: &Env, name: &str, start: u32, delayed: Option<bool>) -> io::Result<()> {
    check_name(name)?;
    if !matches!(start, 2 | 3) {
        return Err(io::Error::other("only the automatic and manual start types are set"));
    }
    if env.sandbox {
        let k = registry::open(&env.services.child(name), KEY_ALL_ACCESS)?;
        registry::set_dword(&k, "Start", start)?;
        return match delayed {
            Some(d) => registry::set_dword(&k, "DelayedAutostart", u32::from(d)),
            None => Ok(()),
        };
    }
    real_guard()?;
    real::set_service_start(name, start, delayed)
}

type Restored = (RestoreStatus, Option<String>);

/// Names of the values (and "subkeys") in which two captures of a service key differ.
fn differs(a: &RegNode, b: &RegNode) -> Vec<String> {
    let find = |n: &RegNode, name: &str| n.values.iter().find(|v| v.name.eq_ignore_ascii_case(name)).cloned();
    let mut out: Vec<String> = a.values.iter().chain(&b.values).filter(|v| find(a, &v.name) != find(b, &v.name)).map(|v| v.name.clone()).collect();
    out.dedup();
    if a.keys != b.keys {
        out.push("(subkeys)".into());
    }
    out
}

// Read-only. Only a free name allows creation. Existing objects and failed probes are final outcomes.
pub(crate) fn check_service_restore(env: &Env, name: &str, node: &RegNode) -> std::result::Result<(), Restored> {
    let fail = |m: String| (RestoreStatus::Failed, Some(m));
    if let Err(e) = check_name(name) {
        return Err(fail(e.to_string()));
    }
    let key = env.services.child(name);
    match registry::open(&key, KEY_READ) {
        Ok(k) => {
            if read_dword(&k, "DeleteFlag") == Some(1) {
                return Err(fail("the removed service is still marked for deletion; restart Windows and restore again".into()));
            }
            return Err(match registry::capture(&key) {
                Ok(now) if &now == node => (RestoreStatus::Restored, None),
                Ok(_) => (RestoreStatus::Conflict, Some("a service with this name exists again; it was not changed".into())),
                Err(e) => fail(e.to_string()),
            });
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(fail(e.to_string())),
    }
    Ok(())
}

/// Recreates a service from its key backup: `CreateServiceW` for the fields the SCM owns, then the key's values and subkeys are merged
/// back (existing values are kept, so the exact bytes land), then the key is compared with the backup. Nothing is started.
// shortcut: restore sets only the CreateServiceW fields and delayed start through the API; the other values (description, failure
// actions, triggers, parameters, security descriptor) are written into the key and apply at the latest after a restart. Account
// passwords are not restored.
pub fn recreate_service(env: &Env, name: &str, node: &RegNode) -> Restored {
    if let Err(outcome) = check_service_restore(env, name, node) {
        return outcome;
    }
    let fail = |m: String| (RestoreStatus::Failed, Some(m));
    let key = env.services.child(name);
    let made = if env.sandbox {
        Ok(())
    } else {
        real_guard().and_then(|()| real::create_service(name, node))
    };
    match made {
        Ok(()) => {}
        Err(e) if matches!(e.raw_os_error(), Some(1073 | 1078)) => return (RestoreStatus::Conflict, Some("a service with this name exists again; it was not changed".into())),
        Err(e) if e.raw_os_error() == Some(1072) => return fail("the removed service is still marked for deletion; restart Windows and restore again".into()),
        Err(e) => return fail(e.to_string()),
    }
    if let Err(e) = registry::restore_node(&key, node) {
        return fail(e.to_string());
    }
    match registry::capture(&key) {
        Ok(now) if &now == node => {
            let account = node_text(node, "ObjectName").filter(|a| !a.eq_ignore_ascii_case("LocalSystem") && !a.to_uppercase().starts_with("NT AUTHORITY\\") && !a.to_uppercase().starts_with("NT SERVICE\\"));
            (RestoreStatus::Restored, account.map(|a| format!("recreated; set the password of account {a} again")))
        }
        // shortcut: a recreated service or task that differs from its backup ends Conflict although it exists again.
        Ok(now) => {
            let d: Vec<String> = differs(node, &now).into_iter().take(3).collect();
            (RestoreStatus::Conflict, Some(format!("recreated, but it differs from the backup in: {}", d.join(", "))))
        }
        Err(e) => fail(e.to_string()),
    }
}

/// The first differing line of two task definitions, each cut to 120 characters.
fn first_diff(a: &str, b: &str) -> String {
    let cut = |s: &str| s.chars().take(120).collect::<String>();
    let (mut x, mut y) = (a.lines(), b.lines());
    loop {
        match (x.next(), y.next()) {
            (Some(p), Some(q)) if p == q => {}
            (None, None) => return "(line endings or trailing text)".into(),
            (p, q) => return format!("backup `{}` now `{}`", cut(p.unwrap_or("")), cut(q.unwrap_or(""))),
        }
    }
}

/// The detail of a restored task whose folder came back with the default permissions.
pub const FOLDER_DACL_NOTE: &str = "the task folder was created again with default permissions, not the ones it had";

// Read-only. Only a free name allows creation. Existing objects and failed probes are final outcomes.
pub(crate) fn check_task_restore(env: &Env, path: &str, xml: &str) -> std::result::Result<(), Restored> {
    let fail = |m: String| (RestoreStatus::Failed, Some(m));
    if let Err(e) = check_path(path) {
        return Err(fail(e.to_string()));
    }
    match task(env, path) {
        Ok(Some((_, live))) if live == xml => return Err((RestoreStatus::Restored, None)),
        Ok(Some(_)) => return Err((RestoreStatus::Conflict, Some("a task with this name exists again; it was not changed".into()))),
        Ok(None) => {}
        Err(e) => return Err(fail(e.to_string())),
    }
    Ok(())
}

/// Recreates a task from its backup XML through `RegisterTask` (the XML is registered as it is). A task that ran with a stored
/// password cannot be recreated. The live definition is compared with the backup afterwards. A missing folder is created again with the DACL the apply
/// recorded (`folder`, only when it is the task's own parent); when that DACL is refused the folder gets the default one and the detail says so.
// shortcut: tasks with a stored password cannot be recreated, a task's security descriptor is not backed up, and a recreated folder's owner is not restored
// (the creator owns it; setting another owner needs a privilege); upgrade: back up the task's descriptor, and the folder's owner if a measured case needs it.
pub fn recreate_task(env: &Env, path: &str, xml: &str, actions: &[String], enabled: bool, folder: Option<&TaskFolder>) -> Restored {
    if let Err(outcome) = check_task_restore(env, path, xml) {
        return outcome;
    }
    let fail = |m: String| (RestoreStatus::Failed, Some(m));
    let conflict = || (RestoreStatus::Conflict, Some("a task with this name exists again; it was not changed".into()));
    let parent = path.rsplit_once('\\').map_or("", |(p, _)| p);
    let folder = folder.filter(|f| f.path.eq_ignore_ascii_case(parent));
    let mut note = None;
    match &env.tasks {
        Some(root) if env.sandbox => {
            let made = write_stand_in(root, path, xml, actions, 0, enabled).and_then(|()| restore_stand_in_extras(root, path, xml));
            // a folder that had no `Sddl` value is recreated without one (`stand_in_folder_go` named it with the fixed text)
            let sddl = folder.filter(|f| f.sddl != STAND_IN_SDDL).map(|f| registry::open(&stand_in_key(root, parent), KEY_ALL_ACCESS).and_then(|k| registry::set_string(&k, "Sddl", &f.sddl, false)));
            if let Err(e) = made.and(sddl.unwrap_or(Ok(()))) {
                return fail(e.to_string());
            }
        }
        _ => match real_guard().and_then(|()| real::create_task(path, xml, folder).map_err(io_err)) {
            Ok(real::Made::Done) => {}
            Ok(real::Made::DoneDefaultFolder) => note = Some(FOLDER_DACL_NOTE.to_string()),
            Ok(real::Made::Password) => return fail("the task runs with a stored password; recreate it by hand from the backup in the operation's manifest".into()),
            Ok(real::Made::Exists) => return conflict(),
            Err(e) => return fail(e.to_string()),
        },
    }
    match task(env, path) {
        Ok(Some((_, live))) if live == xml => (RestoreStatus::Restored, note),
        Ok(Some((_, live))) => (RestoreStatus::Conflict, Some(format!("recreated, but its definition differs from the backup: {}", first_diff(xml, &live)))),
        Ok(None) => fail("the task was not found after it was created".into()),
        Err(e) => fail(e.to_string()),
    }
}

// ---------- the real system ----------

mod real {
    use super::*;
    use crate::shortcuts::ComGuard;
    use crate::wide;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::Security::{DACL_SECURITY_INFORMATION, LookupAccountNameW, PSID};
    use windows::Win32::System::Services::*;
    use windows::Win32::System::TaskScheduler::*;
    use windows::Win32::System::Variant::VARIANT;
    use windows::core::{BSTR, Interface, PCWSTR, PWSTR};

    /// RAII for an SCM or service handle.
    struct Sc(SC_HANDLE);
    impl Drop for Sc {
        fn drop(&mut self) {
            // SAFETY: the handle came from OpenSCManagerW or OpenServiceW and is closed exactly once.
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }

    pub fn running(name: &str) -> io::Result<bool> {
        let n = wide(name);
        // SAFETY: `n` is NUL-terminated and outlives the calls; the handles are closed by `Sc`.
        unsafe {
            let scm = Sc(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).map_err(io_err)?);
            let svc = Sc(OpenServiceW(scm.0, PCWSTR(n.as_ptr()), SERVICE_QUERY_STATUS).map_err(io_err)?);
            let mut st = SERVICE_STATUS::default();
            QueryServiceStatus(svc.0, &mut st).map_err(io_err)?;
            Ok(st.dwCurrentState != SERVICE_STOPPED)
        }
    }

    fn scheduler() -> windows::core::Result<ITaskService> {
        // SAFETY: plain COM activation of the in-process Task Scheduler proxy; Connect with empty arguments is the local machine.
        unsafe {
            let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            s.Connect(&VARIANT::default(), &VARIANT::default(), &VARIANT::default(), &VARIANT::default())?;
            Ok(s)
        }
    }

    /// The SID string of a task principal's `UserId`: a SID text as it is, else the account name looked up.
    fn user_sid_of(user: &str) -> Option<String> {
        let u = user.trim();
        if u.is_empty() {
            return None;
        }
        if u.to_ascii_uppercase().starts_with("S-1-") {
            return Some(u.to_string());
        }
        let name = wide(u);
        let (mut sid_len, mut dom_len, mut kind) = (0u32, 0u32, windows::Win32::Security::SID_NAME_USE::default());
        // SAFETY: the first call only asks for the sizes; the buffers are sized by them and outlive the second call.
        unsafe {
            let _ = LookupAccountNameW(PCWSTR::null(), PCWSTR(name.as_ptr()), None, &mut sid_len, None, &mut dom_len, &mut kind);
            if sid_len == 0 {
                return None;
            }
            let mut sid = vec![0u8; sid_len as usize];
            let mut dom = vec![0u16; dom_len as usize];
            LookupAccountNameW(PCWSTR::null(), PCWSTR(name.as_ptr()), Some(PSID(sid.as_mut_ptr() as *mut _)), &mut sid_len, Some(PWSTR(dom.as_mut_ptr())), &mut dom_len, &mut kind).ok()?;
            crate::elevation::sid_string(PSID(sid.as_mut_ptr() as *mut _)).ok()
        }
    }

    /// The principal of a task definition.
    fn principal(def: &ITaskDefinition) -> Principal {
        let me = crate::elevation::user_sid().unwrap_or_default();
        // SAFETY: COM calls on live interfaces owned by this thread's apartment.
        let user = unsafe {
            def.Principal().ok().and_then(|p| {
                let mut u = BSTR::new();
                p.UserId(&mut u).ok().map(|()| u.to_string())
            })
        };
        match user.as_deref().and_then(user_sid_of) {
            Some(sid) => principal_of_sid(&sid, &me),
            None => Principal::Unknown,
        }
    }

    /// The task and its exec action command lines (`task_text`: the principal decides the environment); `None` when its definition cannot be read.
    /// `sink` collects every raw text with the principal, for measurements.
    fn describe(t: &IRegisteredTask, profile: Option<&Path>, mut sink: Option<&mut Vec<(String, Principal)>>) -> Option<Task> {
        // SAFETY: COM calls on live interfaces owned by this thread's apartment.
        unsafe {
            let path = t.Path().ok()?.to_string();
            let enabled = t.Enabled().ok()?.as_bool();
            let def = t.Definition().ok()?;
            let who = principal(&def);
            let mine = if who == Principal::Me { profile } else { None };
            let acts = def.Actions().ok()?;
            let mut n = 0;
            acts.Count(&mut n).ok()?;
            let (mut actions, mut dirs, mut other) = (Vec::new(), Vec::new(), 0);
            for i in 1..=n {
                let a = acts.get_Item(i).ok()?;
                let mut kind = TASK_ACTION_TYPE(0);
                a.Type(&mut kind).ok()?;
                if kind != TASK_ACTION_EXEC {
                    other += 1;
                    continue;
                }
                let e: IExecAction = a.cast().ok()?;
                let (mut p, mut args) = (BSTR::new(), BSTR::new());
                e.Path(&mut p).ok()?;
                e.Arguments(&mut args).ok()?;
                // the working folder is read for `who` only: its failure must not drop a task that is listed today
                let mut wd = BSTR::new();
                let _ = e.WorkingDirectory(&mut wd);
                let (a, w) = (format!("{p} {args}"), wd.to_string());
                if let Some(s) = sink.as_mut() {
                    s.extend([(a.clone(), who), (w.clone(), who)]);
                }
                actions.push(task_text(&a, mine).trim().to_string());
                dirs.push(task_text(&w, mine).trim().to_string());
            }
            let info = task_info(t, &def, who);
            Some(Task { path, actions, dirs, other, enabled, info })
        }
    }

    /// Triggers, last run and logon type of a definition. Every read that fails leaves its default: the task is still listed.
    fn task_info(t: &IRegisteredTask, def: &ITaskDefinition, principal: Principal) -> TaskInfo {
        let mut info = TaskInfo { principal, ..Default::default() };
        // SAFETY: COM calls on live interfaces owned by this thread's apartment.
        unsafe {
            if let Ok(ts) = def.Triggers() {
                let mut n = 0;
                if ts.Count(&mut n).is_ok() {
                    for i in 1..=n {
                        let Ok(tr) = ts.get_Item(i) else { continue };
                        let (mut kind, mut on) = (TASK_TRIGGER_TYPE2(0), windows::Win32::Foundation::VARIANT_BOOL(0));
                        if tr.Type(&mut kind).is_err() || tr.Enabled(&mut on).is_err() || !on.as_bool() {
                            continue;
                        }
                        info.logon |= kind == TASK_TRIGGER_LOGON;
                        info.boot |= kind == TASK_TRIGGER_BOOT;
                    }
                }
            }
            // an OLE date; 36526 is 2000-01-01, anything earlier means "never ran" (30 December 1899 is the default)
            if let Ok(last) = t.LastRunTime()
                && last > 36526.0
            {
                info.last_run_ms = Some(((last - 25569.0) * 86_400_000.0) as u64);
            }
            if let Ok(p) = def.Principal() {
                let mut lt = TASK_LOGON_TYPE(0);
                if p.LogonType(&mut lt).is_ok() {
                    info.logon_type = lt.0 as u32;
                }
            }
        }
        info
    }

    /// How many workers read tasks, each with its own Task Scheduler connection (measured on 199 tasks: 381-406 ms sequential, 237 ms with 2 workers, 149-150 ms with 4,
    /// 125-131 ms with 8; 4 keeps most of the gain and half of the load on the Task Scheduler service).
    const TASK_THREADS: usize = 4;

    /// Every task, in no particular order (the caller sorts): one connection lists the folders, `TASK_THREADS` workers read the tasks of the folders, each on its
    /// own connection and apartment (no interface crosses a thread, only folder paths do). A `sink` (measurements) reads sequentially.
    // shortcut: tasks are read by workers after one folder listing; a task moved to another folder, or a folder deleted, while the workers run can be missed or
    // read twice (the sequential walk has the same window, narrower); upgrade: dedupe by path if a lab or real run shows a duplicate.
    pub fn tasks(profile: Option<&Path>, sink: Option<&mut Vec<(String, Principal)>>) -> windows::core::Result<(Vec<Task>, u32)> {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        if sink.is_some() {
            return tasks_walk(profile, sink);
        }
        let (folders, mut skipped) = {
            let _com = ComGuard::new();
            let svc = scheduler()?;
            let (mut paths, mut skipped) = (Vec::new(), 0u32);
            // SAFETY: COM calls on live interfaces owned by this thread's apartment.
            unsafe {
                let mut stack = vec![svc.GetFolder(&BSTR::from("\\"))?];
                while let Some(f) = stack.pop() {
                    match f.Path() {
                        Ok(p) => paths.push(p.to_string()),
                        Err(_) => skipped += 1,
                    }
                    match f.GetFolders(0) {
                        Ok(subs) => {
                            let n = subs.Count().unwrap_or(0);
                            for i in 1..=n {
                                match subs.get_Item(&VARIANT::from(i)) {
                                    Ok(s) => stack.push(s),
                                    Err(_) => skipped += 1,
                                }
                            }
                        }
                        Err(_) => skipped += 1,
                    }
                }
            }
            (paths, skipped)
        };
        let next = AtomicUsize::new(0);
        let results: Vec<windows::core::Result<(Vec<Task>, u32)>> = std::thread::scope(|sc| {
            let workers: Vec<_> = (0..TASK_THREADS.min(folders.len())).map(|_| sc.spawn(|| read_folders(&folders, &next, profile))).collect();
            workers.into_iter().map(|w| w.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
        });
        let (mut out, mut first_err) = (Vec::new(), None);
        for r in results {
            match r {
                Ok((t, n)) => {
                    out.extend(t);
                    skipped += n;
                }
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        // a worker whose connection failed took no folder; when every worker failed the folders were never read: the outcome of today's `scheduler()?`
        match first_err {
            Some(e) if next.load(SeqCst) < folders.len() => Err(e),
            _ => Ok((out, skipped)),
        }
    }

    /// One worker of `tasks`: takes folder paths from the shared queue until it is empty. Fails only when its own connection cannot be made.
    fn read_folders(folders: &[String], next: &std::sync::atomic::AtomicUsize, profile: Option<&Path>) -> windows::core::Result<(Vec<Task>, u32)> {
        use std::sync::atomic::Ordering::SeqCst;
        let _com = ComGuard::new();
        let svc = scheduler()?;
        let (mut out, mut skipped) = (Vec::new(), 0u32);
        loop {
            let i = next.fetch_add(1, SeqCst);
            let Some(path) = folders.get(i) else { break };
            // SAFETY: COM calls on live interfaces owned by this thread's apartment.
            unsafe {
                let Ok(f) = svc.GetFolder(&BSTR::from(path.as_str())) else {
                    skipped += 1;
                    continue;
                };
                match f.GetTasks(TASK_ENUM_HIDDEN.0) {
                    Ok(ts) => {
                        let n = ts.Count().unwrap_or(0);
                        for i in 1..=n {
                            match ts.get_Item(&VARIANT::from(i)).ok().and_then(|t| describe(&t, profile, None)) {
                                Some(t) => out.push(t),
                                None => skipped += 1,
                            }
                        }
                    }
                    Err(_) => skipped += 1,
                }
            }
        }
        Ok((out, skipped))
    }

    /// The whole walk on the calling thread: what the reader did before the workers (kept for the `sink` and for `tasks_sequential`).
    pub fn tasks_walk(profile: Option<&Path>, mut sink: Option<&mut Vec<(String, Principal)>>) -> windows::core::Result<(Vec<Task>, u32)> {
        let _com = ComGuard::new();
        let svc = scheduler()?;
        let (mut out, mut skipped) = (Vec::new(), 0u32);
        // SAFETY: COM calls on live interfaces owned by this thread's apartment.
        unsafe {
            let mut stack = vec![svc.GetFolder(&BSTR::from("\\"))?];
            while let Some(f) = stack.pop() {
                match f.GetTasks(TASK_ENUM_HIDDEN.0) {
                    Ok(ts) => {
                        let n = ts.Count().unwrap_or(0);
                        for i in 1..=n {
                            match ts.get_Item(&VARIANT::from(i)).ok().and_then(|t| describe(&t, profile, sink.as_deref_mut())) {
                                Some(t) => out.push(t),
                                None => skipped += 1,
                            }
                        }
                    }
                    Err(_) => skipped += 1,
                }
                match f.GetFolders(0) {
                    Ok(subs) => {
                        let n = subs.Count().unwrap_or(0);
                        for i in 1..=n {
                            match subs.get_Item(&VARIANT::from(i)) {
                                Ok(s) => stack.push(s),
                                Err(_) => skipped += 1,
                            }
                        }
                    }
                    Err(_) => skipped += 1,
                }
            }
        }
        Ok((out, skipped))
    }

    pub fn remove_service(name: &str, key: &RegPath) -> io::Result<bool> {
        use std::time::{Duration, Instant};
        let n = wide(name);
        // SAFETY: `n` is NUL-terminated and outlives the calls; the handles are closed by `Sc`. Nothing is killed: a service that
        // does not stop within STOP_WAIT is left alone and the call fails.
        unsafe {
            let scm = Sc(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).map_err(io_err)?);
            let svc = match OpenServiceW(scm.0, PCWSTR(n.as_ptr()), SERVICE_STOP | SERVICE_QUERY_STATUS | 0x0001_0000 /* DELETE */) {
                Ok(h) => Sc(h),
                Err(e) => {
                    let e = io_err(e);
                    // 1060: the SCM does not know it. Gone for real only when its key is gone too.
                    return Err(if e.raw_os_error() == Some(1060) && !registry::exists(key) { io::Error::from_raw_os_error(2) } else { e });
                }
            };
            let mut st = SERVICE_STATUS::default();
            QueryServiceStatus(svc.0, &mut st).map_err(io_err)?;
            if st.dwCurrentState != SERVICE_STOPPED {
                if let Err(e) = ControlService(svc.0, SERVICE_CONTROL_STOP, &mut st) {
                    let e = io_err(e);
                    if e.raw_os_error() != Some(1062) {
                        return Err(e);
                    }
                }
                let deadline = Instant::now() + super::STOP_WAIT;
                loop {
                    QueryServiceStatus(svc.0, &mut st).map_err(io_err)?;
                    if st.dwCurrentState == SERVICE_STOPPED {
                        break;
                    }
                    if Instant::now() >= deadline {
                        return Err(io::Error::from_raw_os_error(1053));
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
            DeleteService(svc.0).map_err(io_err)?;
            drop(svc);
            drop(scm);
        }
        for _ in 0..10 {
            if !registry::exists(key) {
                return Ok(false);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Ok(true)
    }

    pub fn create_service(name: &str, node: &RegNode) -> io::Result<()> {
        let val = |n: &str| node.values.iter().find(|v| v.name.eq_ignore_ascii_case(n));
        let num = |n: &str, default: u32| val(n).and_then(super::dword).unwrap_or(default);
        let text = |n: &str| node_text(node, n).filter(|t| !t.is_empty());
        let list = |n: &str| val(n).and_then(|v| registry::to_regtype(v.kind).map(|t| multi_text(t, &v.data))).unwrap_or_default();
        let image = text("ImagePath").ok_or_else(|| io::Error::other("the backup has no ImagePath"))?;
        let (n, img) = (wide(name), wide(&image));
        let display = text("DisplayName").map(|d| wide(&d));
        let group = text("Group").map(|g| wide(&g));
        let account = text("ObjectName").map(|a| wide(&a));
        let mut deps: Vec<u16> = list("DependOnService").into_iter().chain(list("DependOnGroup").into_iter().map(|g| format!("+{g}"))).flat_map(|d| d.encode_utf16().chain(Some(0)).collect::<Vec<u16>>()).collect();
        if !deps.is_empty() {
            deps.push(0);
        }
        let opt = |v: &Option<Vec<u16>>| v.as_ref().map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr()));
        // SAFETY: every buffer is NUL-terminated (the dependency list is double-NUL-terminated) and outlives the call; the handles are
        // closed by `Sc`. The password is None: an account other than a built-in one needs it set again by hand.
        unsafe {
            let scm = Sc(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE).map_err(io_err)?);
            let svc = Sc(CreateServiceW(
                scm.0,
                PCWSTR(n.as_ptr()),
                opt(&display),
                SERVICE_ALL_ACCESS,
                ENUM_SERVICE_TYPE(num("Type", 0x10)),
                SERVICE_START_TYPE(num("Start", 3)),
                SERVICE_ERROR(num("ErrorControl", 1)),
                PCWSTR(img.as_ptr()),
                opt(&group),
                None,
                if deps.is_empty() { PCWSTR::null() } else { PCWSTR(deps.as_ptr()) },
                opt(&account),
                PCWSTR::null(),
            )
            .map_err(io_err)?);
            if num("DelayedAutostart", 0) == 1 {
                let info = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: windows::core::BOOL(1) };
                ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(&info as *const _ as *const core::ffi::c_void)).map_err(io_err)?;
            }
        }
        Ok(())
    }

    pub fn set_task_enabled(path: &str, on: bool) -> windows::core::Result<()> {
        let _com = ComGuard::new();
        let svc = scheduler()?;
        let (parent, leaf) = path.rsplit_once('\\').unwrap_or(("", path));
        let parent = if parent.is_empty() { "\\" } else { parent };
        // SAFETY: COM calls on live interfaces owned by this thread's apartment.
        unsafe { svc.GetFolder(&BSTR::from(parent))?.GetTask(&BSTR::from(leaf))?.SetEnabled(windows::Win32::Foundation::VARIANT_BOOL::from(on)) }
    }

    pub fn set_service_start(name: &str, start: u32, delayed: Option<bool>) -> io::Result<()> {
        let n = wide(name);
        // SAFETY: `n` is NUL-terminated and outlives the calls; the handles are closed by `Sc`. Every field but the start type is "no change".
        unsafe {
            let scm = Sc(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).map_err(io_err)?);
            let svc = Sc(OpenServiceW(scm.0, PCWSTR(n.as_ptr()), SERVICE_CHANGE_CONFIG | SERVICE_QUERY_CONFIG).map_err(io_err)?);
            ChangeServiceConfigW(svc.0, ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE), SERVICE_START_TYPE(start), SERVICE_ERROR(SERVICE_NO_CHANGE), PCWSTR::null(), PCWSTR::null(), None, PCWSTR::null(), PCWSTR::null(), PCWSTR::null(), PCWSTR::null()).map_err(io_err)?;
            if let Some(d) = delayed {
                let info = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: windows::core::BOOL(i32::from(d)) };
                ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(&info as *const _ as *const core::ffi::c_void)).map_err(io_err)?;
            }
        }
        Ok(())
    }

    pub fn delete_task(path: &str) -> windows::core::Result<()> {
        let _com = ComGuard::new();
        let svc = scheduler()?;
        let (parent, leaf) = path.rsplit_once('\\').unwrap_or(("", path));
        let parent = if parent.is_empty() { "\\" } else { parent };
        // SAFETY: COM calls on live interfaces owned by this thread's apartment.
        unsafe { svc.GetFolder(&BSTR::from(parent))?.DeleteTask(&BSTR::from(leaf), 0) }
    }

    /// Removes the folder `parent` (a direct parent of a task just deleted) when it holds nothing, and returns it with its DACL. The enumeration is an
    /// optimisation only (an unelevated caller does not see every task): the guard is `DeleteFolder`, which the Task Scheduler refuses for a folder that
    /// is not empty (proved in the lab, rule 48). Any error keeps the folder.
    pub fn delete_folder_if_empty(parent: &str) -> Option<TaskFolder> {
        let _com = ComGuard::new();
        let svc = scheduler().ok()?;
        let (grand, leaf) = parent.rsplit_once('\\')?;
        let grand = if grand.is_empty() { "\\" } else { grand };
        // SAFETY: COM calls on live interfaces owned by this thread's apartment.
        unsafe {
            let folder = svc.GetFolder(&BSTR::from(parent)).ok()?;
            let sddl = folder.GetSecurityDescriptor(DACL_SECURITY_INFORMATION.0 as i32).ok()?.to_string();
            if folder.GetTasks(TASK_ENUM_HIDDEN.0).ok()?.Count().ok()? != 0 || folder.GetFolders(0).ok()?.Count().ok()? != 0 {
                return None;
            }
            svc.GetFolder(&BSTR::from(grand)).ok()?.DeleteFolder(&BSTR::from(leaf), 0).ok()?;
            Some(TaskFolder { path: parent.to_string(), sddl })
        }
    }

    pub enum Made {
        Done,
        /// Done, but the folder it needed was created with the default permissions: the recorded ones were refused.
        DoneDefaultFolder,
        /// The task runs with a stored password (logon type 1 or 6): it cannot be recreated without it.
        Password,
        Exists,
    }

    /// Registers the XML as it is (`TASK_CREATE`: never overwrites). `NewTask` + `SetXmlText` are used only to read the logon type.
    pub fn create_task(path: &str, xml: &str, folder: Option<&TaskFolder>) -> windows::core::Result<Made> {
        let _com = ComGuard::new();
        let svc = scheduler()?;
        let (parent, leaf) = path.rsplit_once('\\').unwrap_or(("", path));
        let parent = if parent.is_empty() { "\\" } else { parent };
        // SAFETY: COM calls on live interfaces owned by this thread's apartment.
        unsafe {
            let def = svc.NewTask(0)?;
            def.SetXmlText(&BSTR::from(xml))?;
            let mut lt = TASK_LOGON_TYPE(0);
            def.Principal()?.LogonType(&mut lt)?;
            if lt == TASK_LOGON_PASSWORD || lt == TASK_LOGON_INTERACTIVE_TOKEN_OR_PASSWORD {
                return Ok(Made::Password);
            }
            let mut default_folder = false;
            let made = match svc.GetFolder(&BSTR::from(parent)) {
                Ok(f) => f,
                Err(e) if e.code().0 as u32 == 0x8007_0002 => {
                    let (root, name) = (svc.GetFolder(&BSTR::from("\\"))?, BSTR::from(parent.trim_start_matches('\\')));
                    match folder.map(|f| root.CreateFolder(&name, &VARIANT::from(BSTR::from(f.sddl.as_str())))) {
                        Some(Ok(f)) => f,
                        // the recorded DACL is refused (or there is none): the default one, said in the detail
                        other => {
                            default_folder = other.is_some();
                            root.CreateFolder(&name, &VARIANT::default())?
                        }
                    }
                }
                Err(e) => return Err(e),
            };
            match made.RegisterTask(&BSTR::from(leaf), &BSTR::from(xml), TASK_CREATE.0, &VARIANT::default(), &VARIANT::default(), lt, &VARIANT::default()) {
                Ok(_) if default_folder => Ok(Made::DoneDefaultFolder),
                Ok(_) => Ok(Made::Done),
                Err(e) if e.code().0 as u32 == 0x8007_00B7 => Ok(Made::Exists),
                Err(e) => Err(e),
            }
        }
    }

    pub fn task(path: &str, profile: Option<&Path>) -> windows::core::Result<Option<(Task, String)>> {
        let _com = ComGuard::new();
        let svc = scheduler()?;
        // SAFETY: COM calls on live interfaces owned by this thread's apartment.
        unsafe {
            let root = svc.GetFolder(&BSTR::from("\\"))?;
            match root.GetTask(&BSTR::from(path)) {
                Ok(t) => {
                    let xml = t.Xml()?.to_string();
                    Ok(describe(&t, profile, None).map(|d| (d, xml)))
                }
                Err(e) if e.code().0 as u32 == 0x8007_0002 || e.code().0 as u32 == 0x8007_0003 => Ok(None),
                Err(e) => Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win() -> PathBuf {
        PathBuf::from(r"C:\Windows")
    }

    fn svc(image: &str, dll: Option<&str>, group: Option<&str>, depends: &[&str]) -> Svc {
        Svc { name: "S".into(), kind: 0x10, image: image.into(), dll: dll.map(str::to_string), group: group.map(str::to_string), depends: depends.iter().map(|d| d.to_string()).collect(), marked: false }
    }

    #[test]
    fn folders_that_may_go_with_a_task() {
        for (p, ok) in [
            ("", false),
            (r"\Microsoft", false),
            (r"\microsoft", false),
            (r"\Microsoft\Windows\Defrag", false),
            (r"\MicrosoftEdgeUpdate", true),
            (r"\Vendor", true),
            (r"\Vendor\Sub", true),
            (r"\Vendor\Microsoft", true),
        ] {
            assert_eq!(folder_may_go(p), ok, "{p}");
        }
    }

    #[test]
    fn image_forms() {
        let f = |s: &str| image_text(s, &win());
        assert_eq!(f(r"\??\C:\x\y.sys"), r"C:\x\y.sys");
        assert_eq!(f(r"\\?\C:\x\y.exe"), r"C:\x\y.exe");
        assert_eq!(f(r#""\??\C:\x\y.exe" -a"#), r#""C:\x\y.exe" -a"#);
        assert_eq!(f(r"\SystemRoot\System32\drivers\a.sys"), r"C:\Windows\System32\drivers\a.sys");
        assert_eq!(f(r"\systemroot\x.sys"), r"C:\Windows\x.sys");
        assert_eq!(f(r"system32\drivers\a.sys"), r"C:\Windows\system32\drivers\a.sys");
        assert_eq!(f(r#""System32\svchost.exe" -k x"#), r#""C:\Windows\System32\svchost.exe" -k x"#);
        assert_eq!(f(r"C:\Program Files\A\a.exe /s"), r"C:\Program Files\A\a.exe /s");
        assert_eq!(f(r"\\srv\share\a.exe"), r"\\srv\share\a.exe", "UNC is not a device prefix");
        assert_eq!(f(""), "");
        let root = std::env::var("SystemRoot").unwrap();
        assert_eq!(f(r"%SystemRoot%\System32\svchost.exe -k x"), format!(r"{root}\System32\svchost.exe -k x"));
        assert_eq!(f(r#"  "C:\a b\c.exe"  "#), r#""C:\a b\c.exe""#);
    }

    #[test]
    fn windows_task_rule() {
        for t in [r"\Microsoft\Windows\X", r"\MICROSOFT\x", r"\Microsoft", r"Microsoft\x"] {
            assert!(is_windows_task(t), "{t}");
        }
        for t in [r"\Microsoft Office\x", r"\Lab Vendor\x", r"\x", r"\Vendor\Microsoft\x", ""] {
            assert!(!is_windows_task(t), "{t}");
        }
    }

    #[test]
    fn service_binary_forms() {
        let sys = PathBuf::from(r"C:\Windows\System32");
        assert_eq!(service_binary(&svc(r"C:\x\a.exe", Some(r#""C:\d\w.dll""#), None, &[]), &sys), PathBuf::from(r"C:\d\w.dll"), "the dll wins");
        assert_eq!(service_binary(&svc(r#""C:\Program Files\X\x.exe" --service"#, None, None, &[]), &sys), PathBuf::from(r"C:\Program Files\X\x.exe"), "quoted");
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("a b").join("x.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"x").unwrap();
        assert_eq!(service_binary(&svc(&format!("{} /s", exe.display()), None, None, &[]), &sys), exe, "an unquoted existing path with spaces");
        assert_eq!(service_binary(&svc(r"C:\gone dir\x.exe /s", None, None, &[]), &sys), PathBuf::from(r"C:\gone"), "a missing unquoted path gives its first token");
        // a bare name resolves to System32 only when the file exists there
        let real = std::env::var("SystemRoot").map(|r| PathBuf::from(r).join("System32")).unwrap();
        assert_eq!(service_binary(&svc("svchost.exe -k x", None, None, &[]), &real), real.join("svchost.exe"));
    }

    #[test]
    fn dependents_rule() {
        let s = svc("x", None, Some("Grp"), &[]);
        let mut a = svc("a", None, None, &["Other", "S"]);
        a.name = "A".into();
        let mut b = svc("b", None, None, &["+grp"]);
        b.name = "B".into();
        let mut m = svc("m", None, None, &["s"]);
        m.name = "M".into();
        m.marked = true;
        let mut me = svc("me", None, None, &["S", "+Grp"]);
        me.name = "s".into();
        let mut c = svc("c", None, None, &["+Elsewhere", "Else"]);
        c.name = "C".into();
        let all = [a, b, m, me, c];
        assert_eq!(dependents_of(&all, 0, &s).unwrap(), vec!["A", "B"], "by name in any case, by group; marked and itself ignored");
        assert!(dependents_of(&all, 1, &s).unwrap_err().to_string().contains("1 service keys"), "an unreadable key fails closed");
        assert!(dependents_of(&[], 0, &s).unwrap().is_empty());
    }

    #[test]
    fn shape_checks() {
        assert!(check_name("LabSvc").is_ok());
        for bad in ["", "a\\b", "a/b"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        assert!(check_name(&"x".repeat(257)).is_err());
        for ok in [r"\a", r"\a\b c"] {
            assert!(check_path(ok).is_ok(), "{ok}");
        }
        for bad in ["", "a", r"\", r"\a\", r"\\a", r"\a\..\b", r"\.", r"\a\.\b"] {
            assert!(check_path(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn node_to_svc() {
        let sz = |n: &str, kind: u32, t: &str| RegVal { name: n.into(), kind, data: t.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect() };
        let node = RegNode {
            name: "S".into(),
            values: vec![RegVal { name: "Type".into(), kind: 4, data: 0x20u32.to_le_bytes().to_vec() }, sz("ImagePath", 2, r"\SystemRoot\System32\svchost.exe -k a"), sz("Group", 1, "Grp")],
            keys: vec![RegNode { name: "parameters".into(), values: vec![sz("ServiceDll", 2, r"C:\d\w.dll")], keys: vec![] }],
        };
        let s = svc_of_node("S", &node, &win());
        assert_eq!((s.kind, s.group.as_deref(), s.dll.as_deref(), s.marked), (0x20, Some("Grp"), Some(r"C:\d\w.dll"), false));
        assert_eq!(s.image, r"C:\Windows\System32\svchost.exe -k a");
    }

    /// Read-only: the readers' data shapes on the real machine (nothing is changed).
    #[test]
    fn real_readers_see_windows_objects() {
        let env = Env::system().unwrap();
        let s = service(&env, "EventLog").unwrap().expect("EventLog exists");
        assert_eq!(s.kind & TYPE_WIN32, 0x20, "a share-process Win32 service");
        let dll = s.dll.as_deref().expect("a ServiceDll");
        assert!(dll.to_lowercase().contains(r"\system32\"), "{dll}");
        assert!(!s.marked);
        let bin = service_binary(&s, &env.folders.system_dir);
        assert!(crate::safety::program_protected(&env, &bin).is_some(), "Windows' own program is protected: {bin:?}");
        assert!(running(&env, "EventLog").unwrap());
        assert!(service(&env, "No Such Service 4711").unwrap().is_none());
        assert!(services(&env).unwrap().len() > 100);
        let all = tasks(&env).unwrap();
        let ms = all.iter().find(|t| is_windows_task(&t.path)).expect("a \\Microsoft task");
        let (t, xml) = task(&env, &ms.path).unwrap().expect("it can be read again");
        assert_eq!(t.path.to_lowercase(), ms.path.to_lowercase());
        assert!(xml.contains("<Task"), "{xml:.80}");
        assert!(task(&env, r"\No Such Folder 4711\No Such Task").unwrap().is_none());
    }

    #[test]
    fn stand_ins_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::sandbox(dir.path(), "sysobj1");
        struct Cleanup(RegPath);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = registry::delete_key(&self.0);
            }
        }
        let _clean = Cleanup(RegPath::new(Hive::Hkcu, View::V64, format!(r"{}\sysobj1", crate::env::TEST_KEY_PREFIX)));
        sandbox_task(&env, r"\Lab Vendor\Update", &[r#""C:\a\b.exe" --x"#.to_string(), "c.exe".into()], 1).unwrap();
        sandbox_task(&env, r"\Top", &[], 0).unwrap();
        let all = tasks(&env).unwrap();
        assert_eq!(all.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), vec![r"\Lab Vendor\Update", r"\Top"]);
        assert_eq!((all[0].actions.clone(), all[0].other, all[0].enabled), (vec![r#""C:\a\b.exe" --x"#.to_string(), "c.exe".to_string()], 1, true));
        let (t, xml) = task(&env, r"\lab vendor\UPDATE").unwrap().unwrap();
        assert_eq!(t.actions.len(), 2);
        assert!(xml.contains("sandbox stand-in"));
        assert!(task(&env, r"\Lab Vendor\Nope").unwrap().is_none());
        assert!(task(&env, r"\Lab Vendor").unwrap().is_none(), "a folder is not a task");
        assert!(sandbox_task(&env, r"Lab", &[], 0).is_err(), "a bad path");
        let k = registry::create(&env.services.child("StandIn"), KEY_ALL_ACCESS).unwrap();
        registry::set_string(&k, "ImagePath", r"\??\C:\x\d.sys", true).unwrap();
        registry::set_dword(&k, "Type", 1).unwrap();
        let s = service(&env, "standin").unwrap().unwrap();
        assert_eq!((s.kind, s.image.as_str()), (1, r"C:\x\d.sys"));
        registry::set_dword(&k, "DeleteFlag", 1).unwrap();
        assert!(service(&env, "StandIn").unwrap().is_none(), "marked means absent");
        assert!(services(&env).unwrap().iter().any(|s| s.marked), "but listed by services()");
        assert!(!running(&env, "StandIn").unwrap());
    }
}
