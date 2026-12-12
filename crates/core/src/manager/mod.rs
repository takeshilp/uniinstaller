//! Package managers (roadmap 3i, docs/package-managers.md): Scoop and Chocolatey programs as list rows with their own removal command, winget as
//! display and upgrade. Every root, every file the managers keep and every line their tools print is untrusted input: the readers cap and sanitize
//! it, and nothing a manager says ever chooses what is removed. The tools run in the GUI process only, never in the elevated helper.
pub mod choco;
pub mod places;
pub mod scoop;
pub mod winget;

use crate::env::Env;
use crate::model::*;
use crate::paths::{canonical, is_canonical, is_inside, is_local_abs, is_real_dir, norm, read_capped};
use crate::{Error, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// Error codes (English constants, the UI maps them to Russian).
pub const MANAGER_NEEDS_ADMIN: &str = "MANAGER_NEEDS_ADMIN";
pub const MANAGER_NO_ELEVATED_WINGET: &str = "MANAGER_NO_ELEVATED_WINGET";
pub const MANAGER_ROOT_UNTRUSTED: &str = "MANAGER_ROOT_UNTRUSTED";
pub const MANAGER_ROOT_AMBIGUOUS: &str = "MANAGER_ROOT_AMBIGUOUS";
pub const MANAGER_NO_CURRENT: &str = "MANAGER_NO_CURRENT";
pub const MANAGER_GLOBAL: &str = "MANAGER_GLOBAL";
pub const MANAGER_MISSING: &str = "MANAGER_MISSING";
pub const MANAGER_CHANGED: &str = "MANAGER_CHANGED";
pub const MANAGER_NOT_SHOWN: &str = "MANAGER_NOT_SHOWN";
pub const MANAGER_RECORD_SPLIT: &str = "MANAGER_RECORD_SPLIT";
pub const UPGRADE_CHANGED: &str = "UPGRADE_CHANGED";
pub const UPGRADE_BUSY: &str = "UPGRADE_BUSY";

pub const SCOOP_PREFIX: &str = "scoop:";
pub const SCOOP_GLOBAL_PREFIX: &str = "scoop-global:";
pub const CHOCO_PREFIX: &str = "choco:";

/// Whether an id is a manager-only program (no Uninstall entry): derived from the prefix alone, like `ops::is_package_op`.
pub fn is_manager_id(id: &str) -> bool {
    [SCOOP_PREFIX, SCOOP_GLOBAL_PREFIX, CHOCO_PREFIX].iter().any(|p| id.starts_with(p))
}

/// The error a failed `Error` carries when its text is one of our codes (`MANAGER_*:detail` allowed).
pub fn code_of(e: &str) -> Option<&str> {
    let head = e.split(':').next().unwrap_or("");
    (head.starts_with("MANAGER_") || head.starts_with("UPGRADE_")).then_some(head)
}

fn err(code: &str) -> Error {
    Error(code.into())
}

// ------------------------------------------------------------------------------------------------------------------------------------------
// Roots
// ------------------------------------------------------------------------------------------------------------------------------------------

/// What the process knows about where the managers live: process variables, the system variable block, the folders. Plain data, so `roots_with` is a
/// table-testable pure function and there is no elevation input anywhere (B4: the list is the same in every process).
#[derive(Clone, Debug, Default)]
pub struct Inputs {
    pub scoop: Option<String>,
    pub scoop_global: Option<String>,
    pub scoop_cache: Option<String>,
    pub xdg_config_home: Option<String>,
    /// `ChocolateyInstall` in the system variable block, and in this process (a user value overrides the system one there).
    pub choco_system: Option<String>,
    pub choco_process: Option<String>,
    pub profile: PathBuf,
    pub program_data: PathBuf,
    pub local_app_data: PathBuf,
    pub program_files: PathBuf,
    /// The sandbox's stand-in for the winget alias (a `.cmd`); None on the real system.
    pub winget_stand_in: Option<PathBuf>,
}

impl Inputs {
    /// The real machine: the process variables and the system block.
    pub fn real(named: &HashMap<&'static str, PathBuf>) -> Inputs {
        let var = |n: &str| std::env::var(n).ok().filter(|s| !s.trim().is_empty());
        let dir = |k: &str| named.get(k).cloned().unwrap_or_default();
        Inputs {
            scoop: var("SCOOP"),
            scoop_global: var("SCOOP_GLOBAL"),
            scoop_cache: var("SCOOP_CACHE"),
            xdg_config_home: var("XDG_CONFIG_HOME"),
            choco_system: crate::expand::system_vars().get("CHOCOLATEYINSTALL").cloned().filter(|s| !s.trim().is_empty()),
            choco_process: var("ChocolateyInstall"),
            profile: dir("Profile"),
            program_data: dir("ProgramData"),
            local_app_data: dir("LocalAppData"),
            program_files: dir("ProgramFiles"),
            winget_stand_in: None,
        }
    }

    /// The sandbox: stand-in roots under `<root>\managers`, no variable of the real process is read.
    pub fn sandbox(root: &Path, named: &HashMap<&'static str, PathBuf>) -> Inputs {
        let dir = |k: &str| named.get(k).cloned().unwrap_or_default();
        let base = root.join("managers");
        Inputs {
            scoop: Some(base.join("scoop").to_string_lossy().into_owned()),
            scoop_global: Some(base.join("scoop-global").to_string_lossy().into_owned()),
            scoop_cache: None,
            xdg_config_home: None,
            choco_system: Some(base.join("choco").to_string_lossy().into_owned()),
            choco_process: None,
            profile: dir("Profile"),
            program_data: dir("ProgramData"),
            local_app_data: dir("LocalAppData"),
            program_files: dir("ProgramFiles"),
            winget_stand_in: Some(base.join("winget").join("winget.cmd")),
        }
    }
}

/// A manager's root folder and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    pub path: PathBuf,
    pub from: RootFrom,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roots {
    pub scoop: Option<Root>,
    /// Scoop's `config.json` could not be read where it exists, or names a `root_path` we cannot read: the root is the default one, its rows have no route.
    pub scoop_ambiguous: bool,
    pub scoop_cache: Option<PathBuf>,
    pub scoop_global: Option<Root>,
    pub choco: Option<Root>,
    /// The user's own `ChocolateyInstall` differs from the system value.
    pub choco_user_override: bool,
}

/// What `scoop\config.json` held (only the three string fields we use).
#[derive(Clone, Debug, PartialEq)]
pub enum Config {
    Missing,
    Ok { root_path: Option<String>, global_path: Option<String>, cache_path: Option<String> },
    /// The file exists but cannot be used (unreadable, too large, not JSON, a root field of another type).
    Bad,
}

const CONFIG_MAX: u64 = 64 * 1024;

/// The config file as Scoop reads it: `<XDG_CONFIG_HOME or <profile>\.config>\scoop\config.json`.
pub fn read_config(path: &Path) -> Config {
    use crate::paths::CapErr;
    let bytes = match read_capped(path, CONFIG_MAX) {
        Ok(b) => b,
        Err(CapErr::NotFound) => return Config::Missing,
        Err(_) => return Config::Bad,
    };
    let Ok(serde_json::Value::Object(o)) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return Config::Bad };
    let field = |n: &str| match o.get(n) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_string())),
        Some(serde_json::Value::String(_)) => Ok(None),
        Some(_) => Err(()),
    };
    match (field("root_path"), field("global_path"), field("cache_path")) {
        (Ok(root_path), Ok(global_path), Ok(cache_path)) => Config::Ok { root_path, global_path, cache_path },
        _ => Config::Bad,
    }
}

fn config_path(inp: &Inputs) -> PathBuf {
    match inp.xdg_config_home.as_deref().map(Path::new).filter(|p| is_local_abs(p)) {
        Some(x) => x.join(r"scoop\config.json"),
        None => inp.profile.join(r".config\scoop\config.json"),
    }
}

/// The folder as a trusted root: local, absolute, a plain folder (no link of any kind), already in canonical form.
pub fn root_ok(p: &Path) -> bool {
    is_local_abs(p) && is_real_dir(p) && is_canonical(p)
}

/// The manager roots, in Scoop's own order (docs/package-managers.md): the process variable, then `config.json`, then the default. `dir_ok` says
/// whether a folder is usable as a root, `choco_exe` whether `<root>\choco.exe` exists (only the default Chocolatey folder needs it). No elevation
/// input: the list is the same in every process; the rights rules live in `can_run` and `place_trusted`.
pub fn roots_with(inp: &Inputs, config: &dyn Fn(&Path) -> Config, dir_ok: &dyn Fn(&Path) -> bool, choco_exe: &dyn Fn(&Path) -> bool) -> Roots {
    let pick = |v: &Option<String>| v.as_deref().map(PathBuf::from).filter(|p| is_local_abs(p));
    let need_config = inp.scoop.is_none() || inp.scoop_global.is_none() || inp.scoop_cache.is_none();
    let cfg = if need_config { config(&config_path(inp)) } else { Config::Missing };
    let (cfg_root, cfg_global, cfg_cache) = match &cfg {
        Config::Ok { root_path, global_path, cache_path } => (root_path.clone(), global_path.clone(), cache_path.clone()),
        _ => (None, None, None),
    };
    let mut ambiguous = false;
    let user = if let Some(p) = pick(&inp.scoop) {
        Some(Root { path: p, from: RootFrom::Env })
    } else if let Some(p) = pick(&cfg_root) {
        Some(Root { path: p, from: RootFrom::Config })
    } else {
        // a config we cannot read could have named another root: the default one is listed, never run
        ambiguous = cfg == Config::Bad || cfg_root.is_some();
        Some(Root { path: inp.profile.join("scoop"), from: RootFrom::Default })
    }
    .filter(|r| dir_ok(&r.path));
    let global = if let Some(p) = pick(&inp.scoop_global) {
        Root { path: p, from: RootFrom::Env }
    } else if let Some(p) = pick(&cfg_global) {
        Root { path: p, from: RootFrom::Config }
    } else {
        Root { path: inp.program_data.join("scoop"), from: RootFrom::Default }
    };
    let global = Some(global).filter(|r| dir_ok(&r.path));
    let cache = pick(&inp.scoop_cache).or_else(|| pick(&cfg_cache)).or_else(|| user.as_ref().map(|r| r.path.join("cache")));
    // Chocolatey: the system value, else a user-only value, else the default folder when choco.exe is there.
    let (sys, usr) = (pick(&inp.choco_system), pick(&inp.choco_process));
    let user_override = matches!((&sys, &usr), (Some(a), Some(b)) if norm(a) != norm(b));
    let choco = if let Some(p) = sys.clone() {
        Some(Root { path: p, from: RootFrom::Env })
    } else if let Some(p) = usr {
        Some(Root { path: p, from: RootFrom::Env })
    } else {
        let d = inp.program_data.join("chocolatey");
        choco_exe(&d).then_some(Root { path: d, from: RootFrom::Default })
    }
    .filter(|r| dir_ok(&r.path));
    Roots { scoop: user, scoop_ambiguous: ambiguous, scoop_cache: cache, scoop_global: global, choco, choco_user_override: user_override }
}

/// The roots now (the real file system). Cheap: a few stats and at most one 64 KB read.
pub fn roots(env: &Env) -> Roots {
    roots_with(&env.managers, &read_config, &root_ok, &|d| crate::paths::look(&d.join("choco.exe")) == crate::paths::Look::File)
}

/// The folders no candidate may equal or contain (`Folders.protected_roots`): every root found, in every process, existing or not.
pub fn protected_paths(inp: &Inputs) -> Vec<PathBuf> {
    let r = roots_with(inp, &read_config, &|_| true, &|_| true);
    let mut out = Vec::new();
    for root in [r.scoop, r.scoop_global].into_iter().flatten() {
        out.push(root.path.clone());
        out.extend(["apps", "persist", "shims", "buckets", "cache", "modules"].map(|n| root.path.join(n)));
    }
    if let Some(root) = r.choco {
        out.push(root.path.clone());
        out.extend(["lib", "lib-bad", "lib-bkp", ".chocolatey", "bin", "tools", "logs", "extensions", "helpers", "config", "redirects", "cache"].map(|n| root.path.join(n)));
    }
    out
}

// ------------------------------------------------------------------------------------------------------------------------------------------
// Untrusted text
// ------------------------------------------------------------------------------------------------------------------------------------------

/// Text from a manager's file, for display: control and bidi characters dropped, at most `max` characters.
pub fn sanitize(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control() && !matches!(*c, '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')).take(max).collect::<String>().trim().to_string()
}

pub fn valid_scoop_name(n: &str) -> bool {
    let b = n.as_bytes();
    (1..=128).contains(&b.len()) && b[0].is_ascii_alphanumeric() && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-')) && !n.eq_ignore_ascii_case("scoop")
}

pub fn valid_choco_id(n: &str) -> bool {
    let b = n.as_bytes();
    (1..=100).contains(&b.len()) && b[0].is_ascii_alphanumeric() && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-')) && !n.eq_ignore_ascii_case("all") && !n.eq_ignore_ascii_case("chocolatey")
}

// ------------------------------------------------------------------------------------------------------------------------------------------
// Commands
// ------------------------------------------------------------------------------------------------------------------------------------------

/// The command a manager run starts: program, arguments, the environment it gets and the folder it starts in.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCmd {
    pub exe: PathBuf,
    pub args: Vec<String>,
    /// What the dialog shows (`scoop uninstall git`).
    pub display: String,
    pub env_set: Vec<(String, String)>,
    pub env_remove: Vec<String>,
    pub cwd: PathBuf,
}

impl ToolCmd {
    /// The command line as one string, quoted so `CommandLineToArgvW` reads it back (the value of `Launch.args`).
    pub fn args_line(&self) -> String {
        self.args.iter().map(|a| crate::command::quote_arg(a)).collect::<Vec<_>>().join(" ")
    }
}

fn powershell(env: &Env) -> PathBuf {
    env.folders.system_dir.join(r"WindowsPowerShell\v1.0\powershell.exe")
}

/// Rebuilds a manager command from the bound inputs, never from a stored command line. Refuses (`MANAGER_CHANGED`) when the bound root is not the
/// one found now, `MANAGER_ROOT_AMBIGUOUS` for a Scoop root whose config cannot be read, `MANAGER_MISSING` when the tool is not there.
pub fn command(env: &Env, run: &ManagerRun) -> Result<ToolCmd> {
    match run.kind {
        ManagerKind::Scoop => {
            let r = roots(env);
            let root = r.scoop.as_ref().filter(|x| norm(&x.path) == norm(&run.root)).ok_or_else(|| err(MANAGER_CHANGED))?;
            if r.scoop_ambiguous {
                return Err(err(MANAGER_ROOT_AMBIGUOUS));
            }
            if !valid_scoop_name(&run.id) {
                return Err(err(MANAGER_CHANGED));
            }
            let script = root.path.join(r"apps\scoop\current\bin\scoop.ps1");
            if crate::paths::look(&script) != crate::paths::Look::File {
                return Err(err(MANAGER_MISSING));
            }
            // `current` is a junction into `apps\scoop`: what it resolves to must still lie inside the root
            if !canonical(&script).is_ok_and(|c| is_inside(&c, &root.path)) {
                return Err(err(MANAGER_ROOT_UNTRUSTED));
            }
            let cache = r.scoop_cache.clone().ok_or_else(|| err(MANAGER_CHANGED))?;
            let mut env_set = vec![("SCOOP".to_string(), root.path.to_string_lossy().into_owned()), ("SCOOP_CACHE".to_string(), cache.to_string_lossy().into_owned())];
            if let Some(g) = &r.scoop_global {
                env_set.push(("SCOOP_GLOBAL".to_string(), g.path.to_string_lossy().into_owned()));
            }
            let args = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"].map(String::from).into_iter().chain([script.to_string_lossy().into_owned(), "uninstall".into(), run.id.clone()]).collect();
            Ok(ToolCmd { exe: powershell(env), args, display: format!("scoop uninstall {}", run.id), env_set, env_remove: vec![], cwd: root.path.clone() })
        }
        ManagerKind::Chocolatey => {
            let r = roots(env);
            let root = r.choco.as_ref().filter(|x| norm(&x.path) == norm(&run.root)).ok_or_else(|| err(MANAGER_CHANGED))?;
            if !valid_choco_id(&run.id) || run.meta.as_deref().is_some_and(|m| !valid_choco_id(m)) {
                return Err(err(MANAGER_CHANGED));
            }
            // the sandbox's stand-in is a script
            let mut exe = root.path.join("choco.exe");
            if env.sandbox && crate::paths::look(&exe) != crate::paths::Look::File {
                exe = root.path.join("choco.cmd");
            }
            if crate::paths::look(&exe) != crate::paths::Look::File {
                return Err(err(MANAGER_MISSING));
            }
            let ids: Vec<String> = run.meta.iter().chain([&run.id]).cloned().collect();
            let mut args = vec!["uninstall".to_string()];
            args.extend(ids.iter().cloned());
            args.extend(["--yes", "--no-progress", "--no-color"].map(String::from));
            Ok(ToolCmd { exe, args, display: format!("choco uninstall {}", ids.join(" ")), env_set: vec![("ChocolateyInstall".into(), root.path.to_string_lossy().into_owned())], env_remove: vec![], cwd: root.path.clone() })
        }
        ManagerKind::Winget => {
            let alias = winget::alias(env).ok_or_else(|| err(MANAGER_MISSING))?;
            if run.id.is_empty() || run.id.len() > 200 || run.id.chars().any(|c| c.is_control() || c == '"') || run.id.starts_with('-') {
                return Err(err(MANAGER_CHANGED));
            }
            let args = ["uninstall", "--product-code"].map(String::from).into_iter().chain([run.id.clone(), "--disable-interactivity".into()]).collect();
            Ok(ToolCmd { exe: alias, args, display: format!("winget uninstall --product-code {}", run.id), env_set: vec![], env_remove: vec![], cwd: env.folders.system_dir.clone() })
        }
        ManagerKind::Unknown => Err(err(MANAGER_CHANGED)),
    }
}

/// The `ManagerRun` of a listed manager program (`only`: its command is the launch).
pub fn run_of(env: &Env, app: &InstalledApp, only: bool) -> Option<ManagerRun> {
    let m = app.manager.as_ref()?;
    let r = roots(env);
    let (cache, global_root) = if m.kind == ManagerKind::Scoop { (r.scoop_cache.clone(), r.scoop_global.as_ref().map(|g| g.path.clone())) } else { (None, None) };
    Some(ManagerRun { kind: m.kind, id: m.id.clone(), meta: m.meta.clone(), root: m.root.clone(), cache, global_root, only, display: String::new() })
}

/// The `Launch` of a manager-only program (`scoop:`, `choco:`): the manager's command is the launch. `Err` is the code of why there is none.
pub fn launch_of(env: &Env, app: &InstalledApp) -> std::result::Result<Launch, String> {
    let m = app.manager.as_ref().ok_or_else(|| "no uninstall command".to_string())?;
    if let Some(code) = &m.no_route {
        return Err(code.clone());
    }
    if !m.route {
        return Err(MANAGER_MISSING.into());
    }
    let mut run = run_of(env, app, true).ok_or_else(|| MANAGER_MISSING.to_string())?;
    let cmd = command(env, &run).map_err(|e| e.0)?;
    run.display = cmd.display.clone();
    Ok(Launch { raw: cmd.display.clone(), exe: cmd.exe.clone(), args: cmd.args_line(), argv: cmd.args.clone(), manager: Some(run), ..Default::default() })
}

/// The manager command as an alternative route of a program that has its own uninstaller (a Chocolatey-mapped registry program), when it has a route.
pub fn alt_run(env: &Env, app: &InstalledApp) -> Option<ManagerRun> {
    app.manager.as_ref().filter(|m| m.route && m.no_route.is_none())?;
    let mut run = run_of(env, app, false)?;
    run.display = command(env, &run).ok()?.display;
    Some(run)
}

/// The command the dialog showed is the one this operation stored (checked after `begin`, before anything runs).
pub fn shown(op: &Operation, via: &str) -> Result<()> {
    if op.launch.manager.as_ref().is_some_and(|m| !m.display.is_empty() && m.display == via) { Ok(()) } else { Err(err(MANAGER_NOT_SHOWN)) }
}

// ------------------------------------------------------------------------------------------------------------------------------------------
// May it run here
// ------------------------------------------------------------------------------------------------------------------------------------------

/// Where a run happens: the sandbox (everything is a stand-in) and whether this process is elevated.
#[derive(Clone, Copy, Debug)]
pub struct RunCtx {
    pub sandbox: bool,
    pub elevated: bool,
}

impl RunCtx {
    pub fn of(env: &Env) -> RunCtx {
        RunCtx { sandbox: env.sandbox, elevated: crate::elevation::is_elevated() }
    }
}

/// The rights rule as a pure table: `in_profile` is whether the root lies inside the current user's own profile. Chocolatey's `machine` root needs an
/// elevated GUI (its tool is then also checked by `admin_only`), Scoop runs unelevated or, inside the own profile, elevated; winget never in an
/// elevated process; global Scoop never.
pub fn rights(kind: ManagerKind, global: bool, in_profile: bool, ctx: RunCtx) -> std::result::Result<(), &'static str> {
    if ctx.sandbox {
        return Ok(());
    }
    match kind {
        ManagerKind::Scoop if global => Err(MANAGER_GLOBAL),
        ManagerKind::Scoop => (!ctx.elevated || in_profile).then_some(()).ok_or(MANAGER_ROOT_UNTRUSTED),
        ManagerKind::Chocolatey if in_profile => (!ctx.elevated).then_some(()).ok_or(MANAGER_ROOT_UNTRUSTED),
        ManagerKind::Chocolatey => ctx.elevated.then_some(()).ok_or(MANAGER_NEEDS_ADMIN),
        ManagerKind::Winget => (!ctx.elevated).then_some(()).ok_or(MANAGER_NO_ELEVATED_WINGET),
        ManagerKind::Unknown => Err(MANAGER_CHANGED),
    }
}

/// May this run start in this process? Pure rights table plus, for a machine Chocolatey run, the permissions of the folders and the tool.
pub fn can_run(env: &Env, run: &ManagerRun, ctx: RunCtx) -> Result<()> {
    let in_profile = env.folders.profile.as_deref().is_some_and(|p| crate::paths::same_or_inside(&run.root, p));
    let global = run.kind == ManagerKind::Scoop && run.global_root.as_ref().is_some_and(|g| norm(g) == norm(&run.root));
    rights(run.kind, global, in_profile, ctx).map_err(err)?;
    if !ctx.sandbox && run.kind == ManagerKind::Chocolatey && !in_profile && !admin_only_paths(&[run.root.clone(), run.root.join("lib"), run.root.join("choco.exe")]) {
        return Err(err(MANAGER_ROOT_UNTRUSTED));
    }
    Ok(())
}

const SY: &str = "S-1-5-18";
const BA: &str = "S-1-5-32-544";
const TI: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
/// FILE_WRITE_DATA, FILE_APPEND_DATA, FILE_WRITE_EA, FILE_DELETE_CHILD, FILE_WRITE_ATTRIBUTES, DELETE, WRITE_DAC, WRITE_OWNER, GENERIC_ALL, GENERIC_WRITE.
const WRITE_RIGHTS: u32 = 0x2 | 0x4 | 0x10 | 0x40 | 0x100 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;

/// Owner SYSTEM, Administrators or TrustedInstaller, and no allow ACE (inheritable to this object, i.e. not inherit-only) that gives any other SID a
/// right to write, delete, append, change attributes, the DACL or the owner.
pub fn admin_only_report(r: &crate::store::SdReport) -> bool {
    [SY, BA, TI].contains(&r.owner.as_str()) && r.aces.iter().all(|a| a.kind != 0 || a.flags & 8 != 0 || [SY, BA, TI].contains(&a.sid.as_str()) || a.mask & WRITE_RIGHTS == 0) && r.aces.iter().all(|a| a.kind <= 1)
}

/// `admin_only_report` for every path (a path whose permissions cannot be read is not admin-only).
pub fn admin_only_paths(paths: &[PathBuf]) -> bool {
    paths.iter().all(|p| crate::store::sd_report(p).is_ok_and(|r| admin_only_report(&r)))
}

// ------------------------------------------------------------------------------------------------------------------------------------------
// The state after a run
// ------------------------------------------------------------------------------------------------------------------------------------------

/// Where a manager-only program stands, from the manager's own folders only (the tool's exit code and output say nothing: `scoop uninstall` exits 0 on
/// failure). Scoop: `apps\<name>\current` is there -> present; the folder without it -> orphaned; neither -> gone. Chocolatey: `lib\<id>`.
pub fn entry_state(run: &ManagerRun) -> EntryState {
    let exists = crate::paths::present_link; // cannot look: still there
    match run.kind {
        ManagerKind::Scoop => {
            let app = run.root.join("apps").join(&run.id);
            if exists(&app.join("current")) {
                EntryState::Present
            } else if exists(&app) {
                EntryState::Orphaned
            } else {
                EntryState::Gone
            }
        }
        ManagerKind::Chocolatey => {
            if exists(&run.root.join("lib").join(&run.id)) { EntryState::Present } else { EntryState::Gone }
        }
        _ => EntryState::Present,
    }
}

/// The folder whose running programs stop a manager run (`ops::quiet_running` before every manager route): the app's own folder.
pub fn run_folder(run: &ManagerRun, app: &InstalledApp) -> Option<PathBuf> {
    match run.kind {
        ManagerKind::Scoop => Some(run.root.join("apps").join(&run.id)),
        ManagerKind::Chocolatey => app.install_location.clone().or_else(|| Some(run.root.join("lib").join(&run.id))),
        ManagerKind::Winget => app.install_location.clone(),
        ManagerKind::Unknown => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inp() -> Inputs {
        Inputs { profile: PathBuf::from(r"C:\Users\me"), program_data: PathBuf::from(r"C:\ProgramData"), local_app_data: PathBuf::from(r"C:\Users\me\AppData\Local"), program_files: PathBuf::from(r"C:\Program Files"), ..Default::default() }
    }
    fn ok_cfg(root: Option<&str>, global: Option<&str>, cache: Option<&str>) -> Config {
        Config::Ok { root_path: root.map(Into::into), global_path: global.map(Into::into), cache_path: cache.map(Into::into) }
    }
    fn roots_of(i: &Inputs, c: Config) -> Roots {
        roots_with(i, &|_| c.clone(), &|_| true, &|_| true)
    }

    #[test]
    fn scoop_roots_follow_scoops_own_order() {
        // default
        let r = roots_of(&inp(), Config::Missing);
        assert_eq!(r.scoop, Some(Root { path: r"C:\Users\me\scoop".into(), from: RootFrom::Default }));
        assert_eq!(r.scoop_cache, Some(PathBuf::from(r"C:\Users\me\scoop\cache")));
        assert_eq!(r.scoop_global, Some(Root { path: r"C:\ProgramData\scoop".into(), from: RootFrom::Default }));
        assert!(!r.scoop_ambiguous);
        // config
        let r = roots_of(&inp(), ok_cfg(Some(r"D:\S"), Some(r"D:\G"), Some(r"D:\C")));
        assert_eq!(r.scoop.unwrap(), Root { path: r"D:\S".into(), from: RootFrom::Config });
        assert_eq!(r.scoop_global.unwrap(), Root { path: r"D:\G".into(), from: RootFrom::Config });
        assert_eq!(r.scoop_cache, Some(PathBuf::from(r"D:\C")));
        // the variable wins over the config
        let mut i = inp();
        (i.scoop, i.scoop_global, i.scoop_cache) = (Some(r"E:\S".into()), Some(r"E:\G".into()), Some(r"E:\C".into()));
        let r = roots_of(&i, ok_cfg(Some(r"D:\S"), Some(r"D:\G"), Some(r"D:\C")));
        assert_eq!((r.scoop.unwrap().from, r.scoop_cache, r.scoop_global.unwrap().path), (RootFrom::Env, Some(r"E:\C".into()), PathBuf::from(r"E:\G")));
        // a relative or non-local value is ignored
        let mut i = inp();
        i.scoop = Some(r"rel\scoop".into());
        assert_eq!(roots_of(&i, Config::Missing).scoop.unwrap().from, RootFrom::Default);
        // an unusable config makes the default root ambiguous, with the variable it is not
        let r = roots_of(&inp(), Config::Bad);
        assert!(r.scoop_ambiguous && r.scoop.unwrap().from == RootFrom::Default);
        let r = roots_of(&inp(), ok_cfg(Some(r"rel\x"), None, None));
        assert!(r.scoop_ambiguous, "a root_path we cannot use");
        let mut i = inp();
        i.scoop = Some(r"E:\S".into());
        assert!(!roots_of(&i, Config::Bad).scoop_ambiguous);
        // a root that is not a usable folder is absent
        assert!(roots_with(&inp(), &|_| Config::Missing, &|_| false, &|_| true).scoop.is_none());
    }

    #[test]
    fn roots_have_no_elevation_input() {
        // the signature is the proof; the same inputs give the same roots every time
        assert_eq!(roots_of(&inp(), Config::Missing), roots_of(&inp(), Config::Missing));
    }

    #[test]
    fn chocolatey_roots() {
        let mut i = inp();
        assert!(roots_with(&i, &|_| Config::Missing, &|_| true, &|_| false).choco.is_none(), "no variable and no choco.exe");
        assert_eq!(roots_of(&i, Config::Missing).choco.unwrap().from, RootFrom::Default);
        i.choco_system = Some(r"C:\choco".into());
        let r = roots_of(&i, Config::Missing);
        assert_eq!((r.choco.unwrap().path, r.choco_user_override), (PathBuf::from(r"C:\choco"), false));
        i.choco_process = Some(r"C:\choco".into());
        assert!(!roots_of(&i, Config::Missing).choco_user_override);
        i.choco_process = Some(r"D:\mine".into());
        let r = roots_of(&i, Config::Missing);
        assert_eq!((r.choco.unwrap().path, r.choco_user_override), (PathBuf::from(r"C:\choco"), true), "the system value is the root, the override is recorded");
        i.choco_system = None;
        assert_eq!(roots_of(&i, Config::Missing).choco.unwrap().path, PathBuf::from(r"D:\mine"), "a user-only value");
    }

    #[test]
    fn protected_paths_cover_every_root() {
        let mut i = inp();
        i.choco_system = Some(r"C:\choco".into());
        let p: Vec<String> = protected_paths(&i).iter().map(|p| norm(p)).collect();
        for want in [r"c:\users\me\scoop", r"c:\users\me\scoop\persist", r"c:\programdata\scoop\apps", r"c:\choco\lib", r"c:\choco\.chocolatey"] {
            assert!(p.contains(&want.to_string()), "{want}");
        }
    }

    #[test]
    fn names_and_text() {
        assert!(valid_scoop_name("git") && valid_scoop_name("7zip") && valid_scoop_name("a.b_c+d-e"));
        for bad in ["scoop", "Scoop", "", "-x", ".x", "a b", "a/b", "a\\b", "x\u{0}"] {
            assert!(!valid_scoop_name(bad), "{bad:?}");
        }
        assert!(valid_choco_id("git.install") && valid_choco_id("7zip"));
        for bad in ["all", "ALL", "All", "chocolatey", "", "-y", "a b", "a;b", "x\"y"] {
            assert!(!valid_choco_id(bad), "{bad:?}");
        }
        assert_eq!(sanitize("a\u{202E}b\u{7}c  ", 10), "abc");
        assert_eq!(sanitize("abcdef", 3), "abc");
        assert!(is_manager_id("scoop:git") && is_manager_id("scoop-global:git") && is_manager_id("choco:git") && !is_manager_id("HKCU64:x") && !is_manager_id("msix:x"));
    }

    #[test]
    fn rights_table() {
        use ManagerKind::*;
        let c = |sandbox, elevated| RunCtx { sandbox, elevated };
        // sandbox: always
        for k in [Scoop, Chocolatey, Winget] {
            assert!(rights(k, false, false, c(true, true)).is_ok() && rights(k, false, false, c(true, false)).is_ok());
        }
        // Scoop: unelevated yes; elevated only inside the profile; global never
        assert!(rights(Scoop, false, true, c(false, false)).is_ok());
        assert!(rights(Scoop, false, true, c(false, true)).is_ok());
        assert!(rights(Scoop, false, false, c(false, true)).is_err());
        assert_eq!(rights(Scoop, true, true, c(false, false)), Err(MANAGER_GLOBAL));
        assert_eq!(rights(Scoop, true, true, c(false, true)), Err(MANAGER_GLOBAL));
        // Chocolatey: machine root needs elevation, user root needs none
        assert_eq!(rights(Chocolatey, false, false, c(false, false)), Err(MANAGER_NEEDS_ADMIN));
        assert!(rights(Chocolatey, false, false, c(false, true)).is_ok());
        assert!(rights(Chocolatey, false, true, c(false, false)).is_ok());
        assert!(rights(Chocolatey, false, true, c(false, true)).is_err());
        // winget: never elevated
        assert!(rights(Winget, false, false, c(false, false)).is_ok());
        assert_eq!(rights(Winget, false, false, c(false, true)), Err(MANAGER_NO_ELEVATED_WINGET));
    }

    fn ace(sid: &str, mask: u32, flags: u8) -> crate::store::Ace {
        crate::store::Ace { kind: 0, flags, mask, sid: sid.into() }
    }

    #[test]
    fn admin_only_table() {
        use crate::store::SdReport;
        let users = "S-1-5-32-545";
        let good = SdReport { owner: BA.into(), protected: true, aces: vec![ace(SY, 0x1F01FF, 3), ace(BA, 0x1F01FF, 3), ace(users, 0x1200A9, 3)] };
        assert!(admin_only_report(&good), "read and execute for Users is fine");
        let mut w = good.clone();
        w.aces.push(ace(users, 0x2, 3));
        assert!(!admin_only_report(&w), "Users may write");
        let mut inherit_only = good.clone();
        inherit_only.aces.push(ace(users, 0x1F01FF, 8 | 3));
        assert!(admin_only_report(&inherit_only), "an inherit-only ACE does not apply to this object");
        for m in [0x4, 0x10, 0x40, 0x100, 0x1_0000, 0x4_0000, 0x8_0000, 0x1000_0000, 0x4000_0000] {
            let mut x = good.clone();
            x.aces.push(ace(users, m, 0));
            assert!(!admin_only_report(&x), "{m:#x}");
        }
        let mut owner = good.clone();
        owner.owner = users.into();
        assert!(!admin_only_report(&owner));
        let mut odd = good.clone();
        odd.aces.push(crate::store::Ace { kind: 5, flags: 0, mask: 0, sid: String::new() });
        assert!(!admin_only_report(&odd), "an ACE type we do not know");
    }

    #[test]
    fn a_temp_folder_is_not_admin_only() {
        let t = tempfile::tempdir().unwrap();
        assert!(!admin_only_paths(&[t.path().to_path_buf()]), "owned by the user");
        assert!(!admin_only_paths(&[t.path().join("missing")]));
    }

    fn run(kind: ManagerKind, root: &Path, id: &str) -> ManagerRun {
        ManagerRun { kind, id: id.into(), meta: None, root: root.to_path_buf(), cache: None, global_root: None, only: true, display: String::new() }
    }

    #[test]
    fn entry_state_from_folders_only() {
        let t = tempfile::tempdir().unwrap();
        let root = canonical(t.path()).unwrap();
        let r = run(ManagerKind::Scoop, &root, "git");
        assert_eq!(entry_state(&r), EntryState::Gone);
        std::fs::create_dir_all(root.join(r"apps\git\1.0")).unwrap();
        assert_eq!(entry_state(&r), EntryState::Orphaned, "the folder without current");
        crate::paths::make_junction(&root.join(r"apps\git\current"), &root.join(r"apps\git\1.0")).unwrap();
        assert_eq!(entry_state(&r), EntryState::Present);
        let c = run(ManagerKind::Chocolatey, &root, "x");
        assert_eq!(entry_state(&c), EntryState::Gone);
        std::fs::create_dir_all(root.join(r"lib\x")).unwrap();
        assert_eq!(entry_state(&c), EntryState::Present);
    }

    #[test]
    fn config_reading() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("config.json");
        assert_eq!(read_config(&p), Config::Missing);
        std::fs::write(&p, br#"{"root_path":"D:\\S","other":1}"#).unwrap();
        assert_eq!(read_config(&p), ok_cfg(Some(r"D:\S"), None, None));
        for bad in [&b"not json"[..], b"[1]", br#"{"root_path":5}"#, br#"{"global_path":["x"]}"#] {
            std::fs::write(&p, bad).unwrap();
            assert_eq!(read_config(&p), Config::Bad, "{}", String::from_utf8_lossy(bad));
        }
        std::fs::write(&p, vec![b' '; 70_000]).unwrap();
        assert_eq!(read_config(&p), Config::Bad, "over 64 KB");
    }
}
