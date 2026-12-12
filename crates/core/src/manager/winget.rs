//! winget (docs/package-managers.md): display (which program winget installed, which upgrade it knows) and the one write we offer, `winget upgrade` of
//! one package the user chose. winget is used only by an unelevated process: its alias lives in a user-writable folder, so the check of the alias is a sanity
//! check, not a trust boundary, and an elevated process never runs it.
//!
//! The data is `winget list --details -s winget` read as English text: the only output that links a package to a program of our list (its `Local Identifier`)
//! without a network call. Nothing winget says ever chooses what is removed; the upgrade re-reads its package right before it runs and is pinned to the
//! version the user saw.
use super::*;
use crate::inventory::list_apps;
use crate::native::{CaptureMode, run_tool};
use crate::native::RunOptions;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

const APPEXECLINK_TAG: u32 = 0x8000_001B;
const REPARSE_MAX: usize = 16 * 1024;
const PFN: &str = "Microsoft.DesktopAppInstaller_8wekyb3d8bbwe";
const BLOCKS_MAX: usize = 10_000;
const LINE_MAX: usize = 4096;
const READ_WAIT: Duration = Duration::from_secs(30);
const OUTPUT_MAX: usize = 4 * 1024 * 1024;
/// `winget` exits with this HRESULT for arguments it does not know (an old winget).
const INVALID_ARGS: u32 = 0x8A15_0002;

/// The three strings of an `APPEXECLINK` reparse point (package family, app id, target), with every length checked.
pub fn parse_appexeclink(buf: &[u8]) -> Option<[String; 3]> {
    if buf.len() > REPARSE_MAX || buf.len() < 12 {
        return None;
    }
    let u32_at = |o: usize| buf.get(o..o.checked_add(4)?).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let tag = u32_at(0)?;
    let data_len = usize::from(u16::from_le_bytes([*buf.get(4)?, *buf.get(5)?]));
    if tag != APPEXECLINK_TAG || 8usize.checked_add(data_len)? > buf.len() {
        return None;
    }
    let data = buf.get(8..8 + data_len)?;
    if u32::from_le_bytes([*data.first()?, *data.get(1)?, *data.get(2)?, *data.get(3)?]) != 3 {
        return None;
    }
    let units: Vec<u16> = data.get(4..)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let mut strings = units.split(|u| *u == 0).take(8);
    let mut next = || strings.next().map(String::from_utf16_lossy).filter(|s| !s.is_empty());
    Some([next()?, next()?, next()?])
}

/// The measured shape of the real alias: `Microsoft.DesktopAppInstaller_8wekyb3d8bbwe`, `..!winget`, and the exe under
/// `<ProgramFiles>\WindowsApps\Microsoft.DesktopAppInstaller_<version>_<arch>__8wekyb3d8bbwe\winget.exe`.
pub fn alias_strings_ok(s: &[String; 3], program_files: &Path) -> bool {
    if s[0] != PFN || s[1] != format!("{PFN}!winget") {
        return false;
    }
    let want = format!(r"{}\windowsapps\microsoft.desktopappinstaller_", norm(program_files));
    let Some(rest) = norm(Path::new(&s[2])).strip_prefix(&want).map(str::to_string) else { return false };
    let Some(mid) = rest.strip_suffix(r"__8wekyb3d8bbwe\winget.exe") else { return false };
    let Some((ver, arch)) = mid.split_once('_') else { return false };
    !ver.is_empty() && ver.chars().all(|c| c.is_ascii_digit() || c == '.') && !arch.is_empty() && arch.chars().all(|c| c.is_ascii_alphanumeric())
}

fn read_reparse(path: &Path) -> Option<Vec<u8>> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::IO::DeviceIoControl;
    let f = std::fs::OpenOptions::new().read(true).share_mode(7).custom_flags(0x0020_0000 /* FILE_FLAG_OPEN_REPARSE_POINT */).open(path).ok()?;
    let mut buf = vec![0u8; REPARSE_MAX];
    let mut n = 0u32;
    // SAFETY: the buffer is `REPARSE_MAX` bytes and the handle is valid for the call; FSCTL_GET_REPARSE_POINT = 0x900A8.
    unsafe { DeviceIoControl(HANDLE(f.as_raw_handle()), 0x0009_00A8, None, 0, Some(buf.as_mut_ptr().cast()), REPARSE_MAX as u32, Some(&mut n), None) }.ok()?;
    buf.truncate(n as usize);
    Some(buf)
}

/// The winget program: the real alias after the checks, or the sandbox's stand-in. None when there is none.
// shortcut: the alias is a sanity check, not a trust boundary (its folder is user-writable), so winget is used only by an unelevated process; running the
// WindowsApps target directly from an elevated one is not measured; upgrade: measure it with package identity and allow it if it works.
pub fn alias(env: &Env) -> Option<PathBuf> {
    if let Some(s) = &env.managers.winget_stand_in {
        return (crate::paths::look(s) == crate::paths::Look::File).then(|| s.clone());
    }
    let alias = env.managers.local_app_data.join(r"Microsoft\WindowsApps\winget.exe");
    let strings = parse_appexeclink(&read_reparse(&alias)?)?;
    (alias_strings_ok(&strings, &env.managers.program_files) && crate::paths::look(Path::new(&strings[2])) == crate::paths::Look::File).then_some(alias)
}

/// A winget portable package's Uninstall entry (`UninstallString` = `winget uninstall --product-code <key>`, `WinGetInstallerType` = `portable`, user scope):
/// its launch with the command rebuilt from the key name, never from the stored text (docs/package-managers.md, 2G). None for anything else.
// shortcut: only user-scope portable packages get a route (a machine-scope one needs rights, and winget never runs elevated); the values come from winget's
// source, not measured on a real portable package here; upgrade: measure one and widen.
pub fn portable_launch(env: &Env, app: &InstalledApp) -> Option<Launch> {
    use winreg::enums::KEY_READ;
    let raw = app.uninstall_string.as_deref()?;
    let toks: Vec<&str> = raw.split_whitespace().collect();
    let [exe, "uninstall", "--product-code", code] = toks[..] else { return None };
    let exe = exe.trim_matches('"').to_lowercase();
    if !(exe == "winget" || exe == "winget.exe") || code.trim_matches('"') != app.key_name || app.sources.is_empty() || app.sources.iter().any(|s| s.hive != Hive::Hkcu) {
        return None;
    }
    let k = crate::registry::open(&app.sources[0], KEY_READ).ok()?;
    if !crate::registry::read_string(&k, "WinGetInstallerType", false).is_some_and(|t| t.trim().eq_ignore_ascii_case("portable")) {
        return None;
    }
    let mut run = ManagerRun { kind: ManagerKind::Winget, id: app.key_name.clone(), meta: None, root: alias(env)?.parent()?.to_path_buf(), cache: None, global_root: None, only: true, display: String::new() };
    let cmd = command(env, &run).ok()?;
    run.display = cmd.display.clone();
    Some(Launch { raw: raw.to_string(), exe: cmd.exe.clone(), args: cmd.args_line(), argv: cmd.args.clone(), manager: Some(run), ..Default::default() })
}

// ------------------------------------------------------------------------------------------------------------------------------------------
// Reading
// ------------------------------------------------------------------------------------------------------------------------------------------

/// One package block of `winget list --details`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Block {
    pub name: String,
    pub id: String,
    pub version: Option<String>,
    pub local_id: Option<String>,
    pub family: Option<String>,
    pub upgrade: Option<String>,
}

/// Parses the English `--details` output. Lines over 4096 characters are skipped, at most 10 000 blocks are read; nothing is trusted beyond its shape.
pub fn parse_details(text: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut in_upgrades = false;
    for line in text.lines().filter(|l| l.chars().count() <= LINE_MAX) {
        let t = line.trim_end();
        if let Some(h) = t.strip_prefix('(').and_then(|r| r.split_once(") ")).filter(|(n, _)| n.split_once('/').is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok())) {
            if out.len() >= BLOCKS_MAX {
                break;
            }
            // `<name> [<id>]`: the id is the last bracket
            let (name, id) = match h.1.strip_suffix(']').and_then(|x| x.rsplit_once(" [")) {
                Some((n, i)) => (n.to_string(), i.to_string()),
                None => (h.1.to_string(), String::new()),
            };
            out.push(Block { name: sanitize(&name, 200), id: sanitize(&id, 200), ..Default::default() });
            in_upgrades = false;
            continue;
        }
        let Some(b) = out.last_mut() else { continue };
        if t.starts_with("  ") && in_upgrades {
            // `  winget [1.2.3]`
            if b.upgrade.is_none()
                && let Some(v) = t.trim().strip_suffix(']').and_then(|x| x.rsplit_once(" [")).map(|(_, v)| sanitize(v, 64)).filter(|v| !v.is_empty())
            {
                b.upgrade = Some(v);
            }
            continue;
        }
        in_upgrades = false;
        if let Some((k, v)) = t.split_once(':') {
            let v = v.trim();
            match k.trim() {
                "Version" => b.version = Some(sanitize(v, 64)).filter(|v| !v.is_empty()),
                "Local Identifier" => b.local_id = Some(sanitize(v, 400)).filter(|v| !v.is_empty()),
                "Package Family Name" => b.family = Some(sanitize(v, 200)).filter(|v| !v.is_empty()),
                "Available Upgrades" => in_upgrades = true,
                _ => {}
            }
        }
    }
    out
}

/// Which program of the list a block is: `ARP\Machine\X64\<key>` -> HKLM 64-bit, `X86` -> HKLM 32-bit, `ARP\User\*\<key>` -> HKCU (either view),
/// `MSIX\...` -> the package family. The app id, or None.
pub fn map_block(b: &Block, apps: &[InstalledApp]) -> Option<String> {
    let lid = b.local_id.as_deref()?;
    let mut parts = lid.splitn(4, '\\');
    match (parts.next()?, parts.next(), parts.next(), parts.next()) {
        ("ARP", Some(scope), Some(arch), Some(key)) if !key.is_empty() => {
            let (hive, view) = match (scope, arch) {
                ("Machine", "X64") => (Hive::Hklm, Some(View::V64)),
                ("Machine", "X86") => (Hive::Hklm, Some(View::V32)),
                ("User", _) => (Hive::Hkcu, None),
                _ => return None,
            };
            let mut hit = apps.iter().filter(|a| a.package.is_none() && a.sources.iter().any(|s| s.hive == hive && view.is_none_or(|v| v == s.view) && s.path.rsplit('\\').next().is_some_and(|n| n.eq_ignore_ascii_case(key))));
            let first = hit.next()?;
            // two programs with that key name: no mapping
            hit.next().is_none().then(|| first.id.clone())
        }
        ("MSIX", ..) => {
            let fam = b.family.as_deref()?;
            let mut hit = apps.iter().filter(|a| a.package.as_ref().is_some_and(|p| p.family_name.eq_ignore_ascii_case(fam)));
            let first = hit.next()?;
            hit.next().is_none().then(|| first.id.clone())
        }
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WingetEntry {
    pub id: String,
    pub name: String,
    pub installed: Option<String>,
    /// Always true for what `-s winget` lists; kept as a field so a later source can say no.
    pub by_winget: bool,
    pub upgrade: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WingetInfo {
    pub by_app: BTreeMap<String, WingetEntry>,
    pub read_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WingetError {
    /// The alias is not there or did not pass the checks.
    Missing,
    /// winget does not know `--details` or an option.
    TooOld,
    /// It did not answer in time, exited with an error, or printed nothing we know.
    Failed,
    /// Elevated, or an operation or queue is running: nothing was started.
    Refused(&'static str),
}

impl WingetError {
    /// The code the UI maps to a Russian line.
    pub fn code(&self) -> String {
        match self {
            WingetError::Missing => "WINGET_MISSING".into(),
            WingetError::TooOld => "WINGET_TOO_OLD".into(),
            WingetError::Failed => "WINGET_FAILED".into(),
            WingetError::Refused(c) => (*c).into(),
        }
    }
}

fn entries(blocks: Vec<Block>, apps: &[InstalledApp]) -> BTreeMap<String, WingetEntry> {
    let mut by_app = BTreeMap::new();
    for b in blocks {
        let Some(app) = map_block(&b, apps) else { continue };
        by_app.entry(app).or_insert(WingetEntry { id: b.id, name: b.name, installed: b.version, by_winget: true, upgrade: b.upgrade });
    }
    by_app
}

/// What an exit code and the text mean for a read.
pub fn classify(exit: Option<u32>, text: &str, blocks: usize) -> std::result::Result<(), WingetError> {
    if exit == Some(INVALID_ARGS) || text.contains("Unrecognized command") || text.contains("unrecognized argument") {
        return Err(WingetError::TooOld);
    }
    match (exit, blocks) {
        (Some(0), _) | (_, 1..) => Ok(()),
        _ if text.contains("No installed package found") => Ok(()),
        _ => Err(WingetError::Failed),
    }
}

static READING: AtomicBool = AtomicBool::new(false);

/// Whether a winget read is still running (it may outlive its 30 s wait).
pub fn reading() -> bool {
    READING.load(Ordering::SeqCst)
}

fn read_args(extra: &[&str]) -> Vec<String> {
    ["list", "--details", "-s", "winget"].into_iter().chain(extra.iter().copied()).chain(["--disable-interactivity", "--output-locale", "en-US"]).map(String::from).collect()
}

fn tool_cmd(env: &Env, args: Vec<String>) -> Option<ToolCmd> {
    let exe = alias(env)?;
    Some(ToolCmd { display: format!("winget {}", args.join(" ")), exe, args, env_set: vec![], env_remove: vec![], cwd: env.folders.system_dir.clone() })
}

fn refuse(env: &Env) -> Option<WingetError> {
    if !env.sandbox && (env.protected || crate::elevation::is_elevated()) {
        return Some(WingetError::Refused(MANAGER_NO_ELEVATED_WINGET));
    }
    if crate::ops::is_busy() || reading() {
        return Some(WingetError::Refused(UPGRADE_BUSY));
    }
    None
}

/// Runs one winget read on a thread and waits for it at most 30 s. The 30 s limit stops waiting only: the tool is never killed (it holds its own
/// databases), the thread runs it to its end, and no second read starts meanwhile.
// shortcut: a read that passes 30 s is left running (never killed: winget holds `installed.db` for writing); no new read starts until it exits; a stale
// winget source is updated by winget itself over the network, per its own setting; upgrade: show the late result when it arrives.
fn run_read(env: &Env, args: Vec<String>) -> std::result::Result<(Option<u32>, String), WingetError> {
    let cmd = tool_cmd(env, args).ok_or(WingetError::Missing)?;
    if READING.swap(true, Ordering::SeqCst) {
        return Err(WingetError::Refused(UPGRADE_BUSY));
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .spawn(move || {
            let run = run_tool(&cmd, &RunOptions { show_window: false, ..Default::default() }, CaptureMode::Whole { max: OUTPUT_MAX });
            READING.store(false, Ordering::SeqCst);
            let _ = tx.send(run);
        })
        .map_err(|_| {
            READING.store(false, Ordering::SeqCst);
            WingetError::Failed
        })?;
    let run = rx.recv_timeout(READ_WAIT).map_err(|_| WingetError::Failed)?;
    if run.launch_error.is_some() {
        return Err(WingetError::Failed);
    }
    Ok((run.exit_code, run.tool.map(|t| t.output).unwrap_or_default()))
}

/// The package blocks of one read, with the exit classification applied.
fn read_blocks(env: &Env, args: Vec<String>) -> std::result::Result<Vec<Block>, WingetError> {
    let (exit, text) = run_read(env, args)?;
    let blocks = parse_details(&text);
    classify(exit, &text, blocks.len())?;
    Ok(blocks)
}

/// `winget list --details -s winget` mapped onto the program list. Refused in an elevated or protected process, while an operation runs, and while another
/// read goes on.
pub fn read(env: &Env) -> std::result::Result<WingetInfo, WingetError> {
    if let Some(r) = refuse(env) {
        return Err(r);
    }
    let started = std::time::Instant::now();
    let blocks = read_blocks(env, read_args(&[]))?;
    let apps = list_apps(env, true).map_err(|_| WingetError::Failed)?;
    Ok(WingetInfo { by_app: entries(blocks, &apps), read_ms: started.elapsed().as_millis() as u64 })
}

// ------------------------------------------------------------------------------------------------------------------------------------------
// The upgrade
// ------------------------------------------------------------------------------------------------------------------------------------------

pub const UPGRADE_SCHEMA: u32 = 1;

fn valid_id_text(s: &str, max: usize) -> bool {
    (1..=max).contains(&s.len()) && !s.starts_with(['-', '.']) && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-'))
}

fn dir(env: &Env) -> PathBuf {
    env.data_dir.join("upgrades")
}

fn valid_up_id(id: &str) -> bool {
    id.strip_prefix("up-").is_some_and(|n| (1..=20).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn save_upgrade(env: &Env, u: &Upgrade) -> Result<()> {
    use std::io::Write;
    if !valid_up_id(&u.id) {
        return Err(Error("invalid upgrade id".into()));
    }
    std::fs::create_dir_all(dir(env))?;
    let target = dir(env).join(format!("{}.json", u.id));
    let tmp = target.with_extension("json.tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(serde_json::to_string_pretty(u)?.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, target)?;
    Ok(())
}

pub fn load_upgrade(env: &Env, id: &str) -> Result<Upgrade> {
    if !valid_up_id(id) {
        return Err(Error("invalid upgrade id".into()));
    }
    let bytes = read_capped(&dir(env).join(format!("{id}.json")), 1024 * 1024).map_err(|_| Error("the upgrade record cannot be read".into()))?;
    let u: Upgrade = serde_json::from_slice(&bytes)?;
    if u.id != id || u.schema > UPGRADE_SCHEMA {
        return Err(Error("the upgrade record is not one this version knows".into()));
    }
    Ok(u)
}

/// The History rows of the upgrade records, newest first; a record that cannot be read is skipped.
pub fn upgrades(env: &Env) -> Vec<UpgradeSummary> {
    let Ok(rd) = std::fs::read_dir(dir(env)) else { return vec![] };
    let mut v: Vec<UpgradeSummary> = rd
        .flatten()
        .filter_map(|e| e.path().file_stem().and_then(|s| s.to_str()).map(str::to_string))
        .filter(|s| valid_up_id(s))
        .filter_map(|id| load_upgrade(env, &id).ok())
        .map(|u| UpgradeSummary { id: u.id, started_ms: u.started_ms, name: u.name, from_version: u.from_version, to_version: u.to_version, status: u.status })
        .collect();
    v.sort_by_key(|u| std::cmp::Reverse(u.started_ms));
    v
}

/// The block of one package re-read: the same program, the installed version and the upgrade the user saw, or `UPGRADE_CHANGED`.
fn reread(env: &Env, app_id: &str, winget_id: &str) -> Result<WingetEntry> {
    let blocks = read_blocks(env, read_args(&["--id", winget_id, "-e"])).map_err(|e| match e {
        WingetError::Refused(c) => err(c),
        _ => err(UPGRADE_CHANGED),
    })?;
    let apps = list_apps(env, true)?;
    entries(blocks, &apps).remove(app_id).filter(|e| e.id == winget_id).ok_or_else(|| err(UPGRADE_CHANGED))
}

/// Upgrades one package to the version the user saw (docs/package-managers.md, 5.4): the guard first, rights, the busy check, a re-read that must show
/// exactly the shown installed and upgrade versions, then `winget upgrade --id <id> -e -s winget --version <to> --disable-interactivity`. The record is
/// saved before the run (status `unknown`) and again after it. Nothing is ever killed; an upgrade cannot be undone.
pub fn upgrade(env: &Env, app_id: &str, winget_id: &str, from: &str, to: &str, opts: &RunOptions) -> Result<Upgrade> {
    crate::ops::guard(env)?;
    if !valid_id_text(winget_id, 128) || !valid_id_text(to, 64) || from.len() > 64 {
        return Err(err(UPGRADE_CHANGED));
    }
    let run_ctx = RunCtx::of(env);
    rights(ManagerKind::Winget, false, false, run_ctx).map_err(err)?;
    if crate::ops::is_busy() || reading() {
        return Err(err(UPGRADE_BUSY));
    }
    let _g = crate::ops::lock();
    let app = crate::inventory::find_app(env, app_id).map_err(|_| err(UPGRADE_CHANGED))?;
    let now = reread(env, app_id, winget_id)?;
    if now.installed.as_deref() != Some(from) || now.upgrade.as_deref() != Some(to) {
        return Err(err(UPGRADE_CHANGED));
    }
    let cmd = tool_cmd(env, ["upgrade", "--id", winget_id, "-e", "-s", "winget", "--version", to, "--disable-interactivity"].map(String::from).to_vec()).ok_or_else(|| err(MANAGER_MISSING))?;
    let mut ms = crate::now_ms();
    while !crate::paths::free(&dir(env).join(format!("up-{ms}.json")))? {
        ms += 1;
    }
    let mut up = Upgrade {
        schema: UPGRADE_SCHEMA,
        id: format!("up-{ms}"),
        app_id: app_id.into(),
        name: app.display_name,
        winget_id: winget_id.into(),
        from_version: from.into(),
        to_version: to.into(),
        started_ms: ms,
        run: NativeRun::default(),
        after_version: None,
        status: UpgradeStatus::Unknown,
    };
    save_upgrade(env, &up)?;
    let mut run = run_tool(&cmd, opts, CaptureMode::HeadTail { each: 32 * 1024 });
    if let Some(t) = run.tool.as_mut() {
        t.kind = Some(ManagerKind::Winget);
    }
    up.after_version = reread(env, app_id, winget_id).ok().and_then(|e| e.installed).or_else(|| crate::inventory::find_app(env, app_id).ok().and_then(|a| a.display_version));
    up.status = if run.stopped_by_user || run.timed_out {
        UpgradeStatus::StillRunning
    } else if run.launch_error.is_some() || run.exit_code != Some(0) {
        UpgradeStatus::Failed
    } else if up.after_version.as_deref() == Some(to) {
        UpgradeStatus::Done
    } else {
        UpgradeStatus::NotChanged
    };
    up.run = run;
    save_upgrade(env, &up)?;
    Ok(up)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(strings: &[&str], version: u32) -> Vec<u8> {
        let mut data = version.to_le_bytes().to_vec();
        for s in strings {
            data.extend(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        let mut b = APPEXECLINK_TAG.to_le_bytes().to_vec();
        b.extend((data.len() as u16).to_le_bytes());
        b.extend([0, 0]);
        b.extend(data);
        b
    }

    const T3: &str = r"C:\Program Files\WindowsApps\Microsoft.DesktopAppInstaller_1.30.320.0_x64__8wekyb3d8bbwe\winget.exe";

    #[test]
    fn appexeclink_parse_and_check() {
        let pf = Path::new(r"C:\Program Files");
        let good = [PFN.to_string(), format!("{PFN}!winget"), T3.to_string()];
        assert_eq!(parse_appexeclink(&link(&[PFN, &format!("{PFN}!winget"), T3, "0"], 3)), Some(good.clone()));
        assert!(alias_strings_ok(&good, pf));
        let mut s = good.clone();
        s[0] = format!("{PFN}!winget");
        assert!(!alias_strings_ok(&s, pf), "the first string must not carry the app id");
        let mut s = good.clone();
        s[1] = PFN.into();
        assert!(!alias_strings_ok(&s, pf), "the second must be the app id");
        for t3 in [r"C:\Users\me\evil\winget.exe", r"C:\Program Files\WindowsApps\Other.App_1.0_x64__8wekyb3d8bbwe\winget.exe", r"C:\Program Files\WindowsApps\Microsoft.DesktopAppInstaller_1.0_x64__8wekyb3d8bbwe\evil.exe", r"D:\Program Files\WindowsApps\Microsoft.DesktopAppInstaller_1.30.320.0_x64__8wekyb3d8bbwe\winget.exe", r"C:\Program Files\WindowsApps\Microsoft.DesktopAppInstaller_x.y_x64__8wekyb3d8bbwe\winget.exe"] {
            let mut s = good.clone();
            s[2] = t3.into();
            assert!(!alias_strings_ok(&s, pf), "{t3}");
        }
        // bad buffers
        assert_eq!(parse_appexeclink(&link(&["a", "b", "c"], 2)), None, "version");
        assert_eq!(parse_appexeclink(&link(&["a", "b"], 3)), None, "two strings");
        assert_eq!(parse_appexeclink(&[]), None);
        assert_eq!(parse_appexeclink(&[0; 11]), None, "short");
        let mut huge = link(&["a", "b", "c"], 3);
        huge.resize(REPARSE_MAX + 1, 0);
        assert_eq!(parse_appexeclink(&huge), None, "oversized");
        let mut lie = link(&["a", "b", "c"], 3);
        lie[4] = 0xFF;
        lie[5] = 0xFF;
        assert_eq!(parse_appexeclink(&lie), None, "a length past the buffer");
        let mut wrong_tag = link(&["a", "b", "c"], 3);
        wrong_tag[3] = 0;
        assert_eq!(parse_appexeclink(&wrong_tag), None);
    }

    #[test]
    fn appexeclink_random_bytes_never_panic() {
        let mut seed = 12345u32;
        for n in 0..3000 {
            let len = (n * 7) % 300;
            let v: Vec<u8> = (0..len).map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            }).collect();
            let _ = parse_appexeclink(&v);
            let mut w = link(&["a", "b", "c"], 3);
            if let Some(b) = w.get_mut(n % 40) {
                *b = v.first().copied().unwrap_or(0);
            }
            let _ = parse_appexeclink(&w);
        }
    }

    const SAMPLE: &str = "(1/3) Sample App [Vendor.Sample]\nVersion: 1.2.3\nPublisher: V\nLocal Identifier: ARP\\Machine\\X64\\SampleKey\nProduct Code: {x}\nAvailable Upgrades:\n  winget [1.3.0]\n\n(2/3) Store Thing [9NBLGGH4NNS1]\nVersion: 5\nLocal Identifier: MSIX\\Thing_1.0_x64__abc\nPackage Family Name: Thing_abc\n\n(3/3) No Id\nVersion: 1\n";

    #[test]
    fn details_parse() {
        let b = parse_details(SAMPLE);
        assert_eq!(b.len(), 3);
        assert_eq!((b[0].name.as_str(), b[0].id.as_str(), b[0].version.as_deref(), b[0].upgrade.as_deref()), ("Sample App", "Vendor.Sample", Some("1.2.3"), Some("1.3.0")));
        assert_eq!(b[0].local_id.as_deref(), Some(r"ARP\Machine\X64\SampleKey"));
        assert_eq!(b[1].family.as_deref(), Some("Thing_abc"));
        assert_eq!(b[1].upgrade, None);
        assert_eq!(b[2].id, "");
        assert!(parse_details("").is_empty() && parse_details("garbage\nVersion: 1").is_empty(), "no header, no block");
        let long = format!("(1/1) X [Y]\nVersion: {}\n", "9".repeat(5000));
        assert_eq!(parse_details(&long)[0].version, None, "a line over 4096 characters is skipped");
    }

    fn app(id: &str, hive: Hive, view: View, key: &str) -> InstalledApp {
        InstalledApp {
            shared_component: false,
            id: id.into(), key_name: key.into(), sources: vec![RegPath::new(hive, view, format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{key}"))], display_name: key.into(), display_version: None,
            publisher: None, install_location: None, display_icon: None, uninstall_string: None, quiet_uninstall_string: None, modify_path: None, install_date: None,
            estimated_size_kb: None, windows_installer: false, product_code: None, per_user: false, hidden: None, package: None, manager: None,
        }
    }

    #[test]
    fn blocks_map_onto_the_list() {
        let apps = vec![app("HKLM64:SampleKey", Hive::Hklm, View::V64, "SampleKey"), app("HKLM32:Old", Hive::Hklm, View::V32, "Old"), app("HKCU64:Mine", Hive::Hkcu, View::V64, "Mine"), app("HKLM64:Dup", Hive::Hklm, View::V64, "Dup"), app("HKLM64:DUP2", Hive::Hklm, View::V64, "dup")];
        let blk = |l: &str| Block { local_id: Some(l.into()), ..Default::default() };
        assert_eq!(map_block(&blk(r"ARP\Machine\X64\SampleKey"), &apps).as_deref(), Some("HKLM64:SampleKey"));
        assert_eq!(map_block(&blk(r"ARP\Machine\X86\Old"), &apps).as_deref(), Some("HKLM32:Old"));
        assert_eq!(map_block(&blk(r"ARP\Machine\X64\Old"), &apps), None, "the wrong view");
        assert_eq!(map_block(&blk(r"ARP\User\X64\Mine"), &apps).as_deref(), Some("HKCU64:Mine"));
        assert_eq!(map_block(&blk(r"ARP\User\X86\Mine"), &apps).as_deref(), Some("HKCU64:Mine"), "HKCU in any view");
        assert_eq!(map_block(&blk(r"ARP\Machine\X64\Dup"), &apps), None, "two programs with that key name");
        assert_eq!(map_block(&blk(r"ARP\Machine\X64"), &apps), None);
        assert_eq!(map_block(&blk(r"ARP\Other\X64\Mine"), &apps), None);
        assert_eq!(map_block(&Block::default(), &apps), None);
    }

    #[test]
    fn classification() {
        assert_eq!(classify(Some(0), "", 3), Ok(()));
        assert_eq!(classify(Some(INVALID_ARGS), "", 0), Err(WingetError::TooOld));
        assert_eq!(classify(Some(1), "Unrecognized command: --details", 0), Err(WingetError::TooOld));
        assert_eq!(classify(Some(1), "boom", 0), Err(WingetError::Failed));
        assert_eq!(classify(Some(1), "a source agreement must be accepted", 0), Err(WingetError::Failed));
        assert_eq!(classify(Some(0x8A15_0014), "No installed package found matching input criteria.", 0), Ok(()));
        assert_eq!(classify(None, "", 0), Err(WingetError::Failed));
    }

    #[test]
    fn id_text() {
        assert!(valid_id_text("Vendor.Sample", 128) && valid_id_text("9NBLGGH4NNS1", 128) && valid_id_text("1.3.0-beta+1", 64));
        for bad in ["", "-x", ".x", "a b", "a\"b", "a;b", "a\\b"] {
            assert!(!valid_id_text(bad, 128), "{bad:?}");
        }
    }
}
