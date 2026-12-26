//! The finder (roadmap 3b, docs/window-pick.md): from a window, a process or a dropped file to the listed program that owns it. Read only:
//! nothing here starts, closes or changes anything, and no input is sent to any window. An answer is always a value; `Err` is only for an unexpected
//! read failure. The owner of a path is `force::check` (rules unchanged); this module adds what that check cannot know: the process itself, package
//! identity, the Windows and temp folders, and Steam's library folders.
use crate::command::parse_uninstall;
use crate::env::Env;
use crate::inventory::list_programs;
use crate::launcher;
use crate::model::*;
use crate::paths::{canonical, is_local_abs, is_reparse, norm, same_or_inside};
use crate::safety::real_folders;
use crate::shortcuts::{self, ComGuard};
use crate::{Result, force, msix, wide, who};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// The longest window title kept (characters); control characters are dropped.
const MAX_TITLE: usize = 300;
/// A `.url` file is read up to this many bytes.
const URL_CAP: u64 = 64 * 1024;

// ---------------------------------------------------------------------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------------------------------------------------------------------

/// A window title for display: control characters dropped, at most `MAX_TITLE` characters. Bidi and invisible characters stay (the UI marks them).
pub fn clean_title(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_control()).take(MAX_TITLE).collect()
}

/// Bidi and invisible characters as `⟨U+XXXX⟩`, so a label cannot be reversed or hidden (the same set the UI's `vis()` marks).
pub fn mark_invisible(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c as u32, 0x061C | 0x200B..=0x200F | 0x202A..=0x202E | 0x2066..=0x2069 | 0xFEFF) {
            out.push_str(&format!("\u{27E8}U+{:04X}\u{27E9}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// What an image name says it is: a host that runs other code, a language runtime or a browser. By name only.
// shortcut: hosts, runtimes and browsers are recognised by image name only; the hosted program (rundll32 DLL, javaw -jar, COM surrogate, PWA id) is not read,
// upgrade: NtQueryInformationProcess(ProcessCommandLineInformation) with PROCESS_QUERY_LIMITED_INFORMATION.
pub fn host_of(name: &str) -> Option<HostKind> {
    let l = name.to_lowercase();
    let stem = l.strip_suffix(".exe").unwrap_or(&l);
    match stem {
        "rundll32" | "dllhost" | "mmc" | "svchost" | "conhost" | "openconsole" | "wscript" | "cscript" | "mshta" | "msiexec" | "applicationframehost" => Some(HostKind::Host),
        "java" | "javaw" | "python" | "pythonw" | "node" => Some(HostKind::Runtime),
        "msedge" | "chrome" | "brave" | "firefox" | "opera" | "vivaldi" => Some(HostKind::Browser),
        _ => None,
    }
}

/// Whether a window of a browser process names its own application: an explicit AUMID that is not a package's and not the browser's default one
/// (a PWA or `--app` window carries its own).
// shortcut: the browsers' default AUMIDs are a short table (`MSEdge`, `Chrome`, ...); one that is missing only adds the "may belong to another program" note.
pub fn is_web_app(host: Option<HostKind>, aumid: Option<&str>) -> bool {
    const DEFAULTS: [&str; 9] = ["msedge", "chrome", "chromium", "brave", "brave.browser", "firefox", "opera", "vivaldi", "microsoftedge"];
    let Some(a) = aumid.map(str::trim).filter(|a| !a.is_empty()) else { return false };
    host == Some(HostKind::Browser) && shortcuts::split_aumid(a).is_none() && !DEFAULTS.contains(&a.to_lowercase().as_str())
}

/// Whether the path lies in a Steam library's `steamapps\common` (or is that folder itself).
pub fn steam_common(p: &Path) -> bool {
    let c: Vec<String> = p
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    c.windows(2).any(|w| w[0] == "steamapps" && w[1] == "common")
}

/// `X:\rest` for the NT path `\Device\HarddiskVolumeN\rest` when `drives` (drive letter and its `QueryDosDevice` target) holds `\Device\HarddiskVolumeN`.
/// The device must match a whole component (`...Volume3` never matches `...Volume30\x`); shadow copies, network and every other device give None.
pub fn nt_to_dos(nt: &str, drives: &[(char, String)]) -> Option<PathBuf> {
    const VOL: &str = r"\device\harddiskvolume";
    let lower = nt.to_ascii_lowercase();
    for (letter, dev) in drives {
        let d = dev.to_ascii_lowercase();
        let Some(tail) = d.strip_prefix(VOL) else { continue };
        if tail.is_empty() || !tail.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Some(rest) = lower.strip_prefix(&d) else { continue };
        if rest.is_empty() || rest.starts_with('\\') {
            let tail = &nt[dev.len()..];
            return Some(PathBuf::from(format!("{}:{}", letter.to_ascii_uppercase(), if tail.is_empty() { "\\" } else { tail })));
        }
    }
    None
}

/// The advertised MSI link's product code: the listed program that has it. Pure.
pub fn app_by_product<'a>(apps: &'a [InstalledApp], code: &str) -> Option<&'a InstalledApp> {
    apps.iter().find(|a| a.product_code.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(code)))
}

/// The Steam app id of a `.url` file's text: `URL=steam://rungameid/<1 to 10 digits>` and nothing else.
pub fn url_steam_id(text: &str) -> Option<String> {
    const URI: &str = "steam://rungameid/";
    let line = text.lines().find_map(|l| {
        let l = l.trim_start_matches('\u{feff}').trim();
        l.get(..4).filter(|p| p.eq_ignore_ascii_case("URL=")).map(|_| l[4..].trim())
    })?;
    let id = line.get(URI.len()..).filter(|_| line[..URI.len()].eq_ignore_ascii_case(URI))?;
    ((1..=10).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.to_string())
}

/// Where a path sits for the finder (rule 4 and 5 of the plan).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Own,
    Windows,
    Temporary,
    SteamCommon,
    Other,
}

/// The pure part of the mapping: our own program, the Windows folder, the temp folder, a Steam library, else the path rules of `force::check`.
pub fn classify(image: &Path, own_exe: &Path, windows: &[PathBuf], temp: &[PathBuf]) -> Place {
    if norm(image) == norm(own_exe) {
        Place::Own
    } else if windows.iter().any(|w| same_or_inside(image, w)) {
        Place::Windows
    } else if temp.iter().any(|t| same_or_inside(image, t)) {
        Place::Temporary
    } else if steam_common(image) {
        Place::SteamCommon
    } else {
        Place::Other
    }
}

fn windows_dirs(env: &Env) -> Vec<PathBuf> {
    let mut v = vec![env.folders.windows_dir.clone()];
    if let Ok(r) = real_folders() {
        v.push(r.windows_dir.clone());
    }
    v
}

/// The temp folder: the real one, or the sandbox's own `temp` stand-in (a sandbox lives under the real temp folder, so that would swallow it all).
// shortcut: the temp folder is a plain `Temporary` answer; the installer's own product is not looked up, upgrade: map a running installer to the
// program it installs through the trace module.
fn temp_dirs(env: &Env) -> Vec<PathBuf> {
    if env.sandbox {
        return env.data_dir.parent().map(|r| vec![r.join("temp")]).unwrap_or_default();
    }
    let t = std::env::temp_dir();
    vec![canonical(&t).unwrap_or(t)]
}

fn app_ref(a: &InstalledApp) -> AppRef {
    AppRef { id: a.id.clone(), name: a.display_name.clone() }
}

fn how_of(h: ListedHow) -> FinderHow {
    match h {
        ListedHow::Folder => FinderHow::Folder,
        ListedHow::Inside => FinderHow::Inside,
        ListedHow::Installer => FinderHow::Installer,
        ListedHow::Shortcut => FinderHow::Shortcut,
    }
}

fn program(a: &InstalledApp, how: FinderHow, facts: FinderFacts) -> FinderAnswer {
    FinderAnswer::Program { app: app_ref(a), how, hidden: a.hidden.is_some(), facts }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// Mapping
// ---------------------------------------------------------------------------------------------------------------------------------------

/// What the user pointed at: a process (with what its window said) or a path (a drop).
#[derive(Debug, Clone)]
pub enum Source {
    Process {
        pid: u32,
        /// The window's `System.AppUserModel.ID`, raw (a package's has the form `Family!App`).
        aumid: Option<String>,
        title: Option<String>,
        via: FinderVia,
    },
    Path {
        path: PathBuf,
    },
}

/// The listed games of a Steam library that hold `image`.
fn steam_games(env: &Env, image: &Path) -> Result<Vec<InstalledApp>> {
    let mut out: Vec<InstalledApp> = Vec::new();
    for a in list_programs(env, true)? {
        let Some(cmd) = a.uninstall_string.as_deref() else { continue };
        let Ok(launch) = parse_uninstall(cmd, &env.folders.system_dir, a.product_code.as_deref()) else { continue };
        if launcher::steam_id(&launch).is_none() {
            continue;
        }
        let Ok(Some(g)) = launcher::detect(&launch, a.install_location.as_deref()) else { continue };
        let Some(dir) = g.install_dir.as_deref() else { continue };
        if launcher::install_dir_problem(dir, Some(&g.library), &g.app_id).is_some() {
            continue;
        }
        if same_or_inside(image, dir) && !out.iter().any(|o| o.id == a.id) {
            out.push(a);
        }
    }
    Ok(out)
}

/// Rules 4 to 6 for an image or a folder: the system places, Steam, then `force::check`.
fn by_image(env: &Env, own_exe: &Path, image: &Path, facts: FinderFacts) -> Result<FinderAnswer> {
    let image = canonical(image).unwrap_or_else(|_| image.to_path_buf());
    match classify(&image, own_exe, &windows_dirs(env), &temp_dirs(env)) {
        Place::Own => return Ok(FinderAnswer::Own { facts }),
        Place::Windows => return Ok(FinderAnswer::Windows { facts }),
        Place::Temporary => return Ok(FinderAnswer::Temporary { facts }),
        Place::SteamCommon => {
            // Final: a game no listed program claims is Steam's to remove. It never reaches `force::check`, which would hand it to Steam's own
            // card (`Listed Inside`, whose uninstaller removes every game) or to a forced removal of a folder Steam manages.
            let games = steam_games(env, &image)?;
            return Ok(match games.as_slice() {
                [] => FinderAnswer::SteamUnlisted { facts },
                [one] => program(one, FinderHow::SteamGame, facts),
                many => FinderAnswer::Several { apps: many.iter().map(|a| FinderCandidate::new(a, FinderHow::SteamGame)).collect(), facts },
            });
        }
        Place::Other => {}
    }
    Ok(match force::check(env, &image)? {
        ForceCheck::Listed { app, how } => program(&app, how_of(how), facts),
        ForceCheck::Refused { code: ForceRefusal::Package, detail, .. } => match msix::owner_of(env, &image)? {
            Some(a) => program(&a, FinderHow::Package, facts),
            None => FinderAnswer::Refused { code: ForceRefusal::Package, detail, facts },
        },
        ForceCheck::Refused { code: ForceRefusal::OtherPrograms, apps, .. } if !apps.is_empty() => FinderAnswer::Several { apps, facts },
        ForceCheck::Refused { code, detail, .. } => FinderAnswer::Refused { code, detail, facts },
        ForceCheck::Ok { found } => FinderAnswer::Unlisted { found, facts },
    })
}

/// The package a family names: its card, or `SystemPackage` when this user has no such package. A sparse package whose external folder holds the
/// image gives way to the path rules (the Win32 program owns its files), and keeps the package card only when they find nothing.
fn by_family(env: &Env, own_exe: &Path, family: &str, image: Option<&Path>, facts: FinderFacts) -> Result<FinderAnswer> {
    let Some(app) = msix::family(env, family)? else { return Ok(FinderAnswer::SystemPackage { family: family.to_string(), facts }) };
    let ext = app.package.as_ref().and_then(|p| p.external_path.as_deref());
    if let (Some(e), Some(i)) = (ext, image)
        && same_or_inside(i, e)
    {
        let r = by_image(env, own_exe, i, facts.clone())?;
        if matches!(r, FinderAnswer::Program { .. } | FinderAnswer::Several { .. }) {
            return Ok(r);
        }
    }
    Ok(program(&app, FinderHow::Package, facts))
}

fn path_facts(path: &Path, via: FinderVia) -> FinderFacts {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "?".into());
    FinderFacts { via, pid: None, exe: Some(path.to_path_buf()), host: host_of(&name), name, title: None, no_handle: false, web_app: false }
}

/// Maps a source to its answer. `own` is our own pid and exe (our own windows are never a program to remove).
pub fn resolve(env: &Env, own: (u32, &Path), src: Source) -> Result<FinderAnswer> {
    match src {
        Source::Path { path } => from_path(env, own, &path),
        Source::Process { pid, aumid, title, via } => {
            let Some(p) = process(pid) else {
                return Ok(FinderAnswer::Gone { facts: FinderFacts { via, pid: Some(pid), exe: None, name: "?".into(), title: title.as_deref().map(clean_title), no_handle: false, host: None, web_app: false } });
            };
            let host = host_of(&p.name);
            let facts = FinderFacts {
                via,
                pid: Some(pid),
                exe: p.image.clone(),
                name: p.name.clone(),
                title: title.as_deref().map(clean_title),
                no_handle: p.no_handle,
                host,
                web_app: is_web_app(host, aumid.as_deref()),
            };
            // 1. our own process or our own exe
            if pid == own.0 || p.image.as_deref().is_some_and(|i| norm(i) == norm(own.1)) {
                return Ok(FinderAnswer::Own { facts });
            }
            // A taskbar button or notification icon does not establish a link to the program it represents.
            // A class name can only narrow the answer to a report, never establish program ownership.
            if matches!(via, FinderVia::Taskbar | FinderVia::Tray | FinderVia::Shell)
                || (matches!(p.name.to_ascii_lowercase().as_str(), "explorer.exe" | "shellexperiencehost.exe" | "startmenuexperiencehost.exe" | "shellhost.exe" | "searchhost.exe")
                    && p.image.as_deref().is_some_and(|image| windows_dirs(env).iter().any(|d| same_or_inside(image, d))))
            {
                return Ok(FinderAnswer::Windows { facts });
            }
            // 2. package identity: the process token's family, else the window's AUMID
            let family = p.family.clone().or_else(|| aumid.as_deref().and_then(shortcuts::split_aumid).map(|(f, _)| f));
            if let Some(f) = family {
                return by_family(env, own.1, &f, p.image.as_deref(), facts);
            }
            // 3. no image
            let Some(image) = p.image.as_deref() else { return Ok(FinderAnswer::Unreadable { facts }) };
            // 4 to 6
            by_image(env, own.1, image, facts)
        }
    }
}

/// A dropped path: a program, a folder, a shortcut or a Steam `.url` file; anything else is `NotProgram`.
pub fn from_path(env: &Env, own: (u32, &Path), path: &Path) -> Result<FinderAnswer> {
    let refused = |detail: &str, facts| Ok(FinderAnswer::Refused { code: ForceRefusal::BadPath, detail: detail.into(), facts });
    // A path that is not valid Unicode (NTFS allows an unpaired surrogate in a name) cannot be serialized to the page: refused before anything is read,
    // with facts that carry no path (the name is shown lossy).
    if path.to_str().is_none() {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "?".into());
        return refused("not valid Unicode", FinderFacts { via: FinderVia::Drop, pid: None, exe: None, host: None, name, title: None, no_handle: false, web_app: false });
    }
    let facts = path_facts(path, FinderVia::Drop);
    // Before anything is read: a local absolute path, not on a network drive.
    if !is_local_abs(path) || who::on_network_drive(path) {
        return refused("not a local absolute path", facts);
    }
    // "Gone" only for a path that is certainly not there; one that cannot be looked at is refused, never called gone
    let md = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if crate::paths::is_absent_error(&e) => return Ok(FinderAnswer::Gone { facts }),
        Err(_) => return refused("cannot look at the path", facts),
    };
    if is_reparse(path).unwrap_or(true) {
        return refused("a junction or symbolic link", facts);
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if md.is_dir() || ext == "exe" {
        return by_image(env, own.1, path, facts);
    }
    match ext.as_str() {
        "lnk" => from_lnk(env, own, path, facts),
        "url" => from_url(env, path, facts),
        _ => Ok(FinderAnswer::NotProgram { many: false, facts }),
    }
}

/// Several dropped paths are not one program.
pub fn from_paths(env: &Env, own: (u32, &Path), paths: &[PathBuf]) -> Result<FinderAnswer> {
    match paths {
        [one] => from_path(env, own, one),
        many => Ok(FinderAnswer::NotProgram {
            many: many.len() > 1,
            facts: FinderFacts { via: FinderVia::Drop, pid: None, exe: None, name: "?".into(), title: None, no_handle: false, host: None, web_app: false },
        }),
    }
}

/// The product code of an advertised MSI shortcut (`MsiGetShortcutTargetW`, an in-process reader of the file); None for an ordinary link.
fn msi_product(lnk: &Path) -> Option<String> {
    use windows::Win32::System::ApplicationInstallationAndServicing::MsiGetShortcutTargetW;
    use windows::core::{PCWSTR, PWSTR};
    let w = wide(lnk);
    let mut product = [0u16; 39];
    // SAFETY: `w` is NUL-terminated; the product buffer has the 39 characters (GUID and NUL) the API documents; the feature and component are not asked for.
    let rc = unsafe { MsiGetShortcutTargetW(PCWSTR(w.as_ptr()), Some(PWSTR(product.as_mut_ptr())), None, None) };
    if rc != 0 {
        return None;
    }
    let s = String::from_utf16_lossy(&product[..product.iter().position(|&c| c == 0).unwrap_or(product.len())]);
    (s.len() == 38 && s.starts_with('{') && s.ends_with('}')).then_some(s)
}

fn from_lnk(env: &Env, own: (u32, &Path), lnk: &Path, facts: FinderFacts) -> Result<FinderAnswer> {
    // An advertised link points into `C:\Windows\Installer\{GUID}`, which the Windows rule would wrongly name: the product code comes first.
    // shortcut: an advertised MSI shortcut maps by product code only to a listed program, upgrade: read the product's own entry when it is not listed.
    if let Some(code) = msi_product(lnk) {
        let apps = list_programs(env, true)?;
        return Ok(match app_by_product(&apps, &code) {
            Some(a) => program(a, FinderHow::MsiShortcut, facts),
            None => FinderAnswer::NotProgram { many: false, facts },
        });
    }
    if let Some((family, _)) = shortcuts::aumid(lnk).as_deref().and_then(shortcuts::aumid_parts) {
        return by_family(env, own.1, &family, None, facts);
    }
    match shortcuts::resolve(lnk) {
        Some(target) => {
            let facts = FinderFacts { exe: Some(target.clone()), ..facts };
            by_image(env, own.1, &target, facts)
        }
        None => Ok(FinderAnswer::NotProgram { many: false, facts }),
    }
}

fn from_url(env: &Env, path: &Path, facts: FinderFacts) -> Result<FinderAnswer> {
    let mut buf = Vec::new();
    if std::fs::File::open(path).and_then(|f| f.take(URL_CAP).read_to_end(&mut buf)).is_err() {
        return Ok(FinderAnswer::NotProgram { many: false, facts });
    }
    let Some(id) = url_steam_id(&String::from_utf8_lossy(&buf)) else { return Ok(FinderAnswer::NotProgram { many: false, facts }) };
    let key = format!("Steam App {id}");
    Ok(match list_programs(env, true)?.iter().find(|a| a.key_name.eq_ignore_ascii_case(&key)) {
        Some(a) => program(a, FinderHow::SteamLink, facts),
        None => FinderAnswer::SteamUnlisted { facts },
    })
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// Processes (read only: PROCESS_QUERY_LIMITED_INFORMATION, or no handle at all)
// ---------------------------------------------------------------------------------------------------------------------------------------

/// What is known about a process: nothing but its image, name and package family. No modules, no command line, no memory.
#[derive(Debug, Clone)]
pub struct Proc {
    pub image: Option<PathBuf>,
    pub name: String,
    pub family: Option<String>,
    /// The image came from `SystemProcessIdInformation`, because `OpenProcess` was denied.
    pub no_handle: bool,
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}

#[repr(C)]
struct ProcessIdInformation {
    process_id: usize,
    image_name: UnicodeString,
}

/// The drive table for `nt_to_dos`: every drive letter's `QueryDosDevice` target.
fn drive_table() -> Vec<(char, String)> {
    ('A'..='Z').filter_map(|l| who::dos_device(l).map(|d| (l, d))).collect()
}

/// The image of a process by `NtQuerySystemInformation(SystemProcessIdInformation)`, which needs no handle: 152 of 369 processes on the owner's machine
/// deny `OpenProcess`, and this named 149 of them. None when the process is gone or the name is not on a local volume.
pub(crate) fn nt_image(pid: u32) -> Option<PathBuf> {
    use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
    const PROCESS_ID_INFORMATION: i32 = 88;
    let mut cap = 1024usize;
    for _ in 0..2 {
        let mut buf = vec![0u16; cap / 2];
        let mut info = ProcessIdInformation { process_id: pid as usize, image_name: UnicodeString { length: 0, maximum_length: cap as u16, buffer: buf.as_mut_ptr() } };
        // SAFETY: `info` is the `SYSTEM_PROCESS_ID_INFORMATION` layout (a process id and a UNICODE_STRING) whose buffer outlives the call; the call writes at most
        // `maximum_length` bytes into it and reports the needed size in `maximum_length` when it is too small.
        let st = unsafe { NtQuerySystemInformation(SYSTEM_INFORMATION_CLASS(PROCESS_ID_INFORMATION), (&mut info as *mut ProcessIdInformation).cast(), std::mem::size_of::<ProcessIdInformation>() as u32, std::ptr::null_mut()) };
        if st.0 == 0 {
            let n = (info.image_name.length as usize / 2).min(buf.len());
            let nt = String::from_utf16_lossy(&buf[..n]);
            return nt_to_dos(&nt, &drive_table());
        }
        // STATUS_INFO_LENGTH_MISMATCH: retry once at the length it asked for
        if st.0 as u32 == 0xC000_0004 && (info.image_name.maximum_length as usize) > cap && (info.image_name.maximum_length as usize) <= 32 * 1024 {
            cap = info.image_name.maximum_length as usize;
            continue;
        }
        return None;
    }
    None
}

/// The executable name Toolhelp lists for a pid (the only read that works for every process), None when no such process exists.
fn toolhelp_name(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    // SAFETY: a snapshot handle closed below; PROCESSENTRY32W is filled by the API.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        let mut found = None;
        while more {
            if e.th32ProcessID == pid {
                let n = e.szExeFile.iter().take_while(|c| **c != 0).copied().collect::<Vec<u16>>();
                found = Some(String::from_utf16_lossy(&n));
                break;
            }
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// Image, name and package family of a process; None when no process has this pid.
pub fn process(pid: u32) -> Option<Proc> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER};
    use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    use windows::core::PWSTR;
    let mut image: Option<PathBuf> = None;
    let mut family: Option<String> = None;
    let mut no_handle = false;
    // SAFETY: the handle is opened with query rights only and closed here; every buffer is passed with its length.
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => {
                let mut buf = vec![0u16; 1024];
                let mut n = buf.len() as u32;
                if QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut n).is_ok() {
                    let p = PathBuf::from(String::from_utf16_lossy(&buf[..n as usize]));
                    image = Some(canonical(&p).unwrap_or(p));
                }
                let mut len = 0u32;
                if GetPackageFamilyName(h, &mut len, None) == ERROR_INSUFFICIENT_BUFFER && len > 0 && len < 1024 {
                    let mut f = vec![0u16; len as usize];
                    if GetPackageFamilyName(h, &mut len, Some(PWSTR(f.as_mut_ptr()))).0 == 0 {
                        family = Some(String::from_utf16_lossy(&f[..(len as usize).saturating_sub(1)]));
                    }
                }
                let _ = CloseHandle(h);
            }
            Err(_) => {
                no_handle = true;
                image = nt_image(pid).map(|p| canonical(&p).unwrap_or(p));
            }
        }
    }
    let name = image.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().to_string());
    let name = match name {
        Some(n) => n,
        None => toolhelp_name(pid)?,
    };
    Some(Proc { image, name, family, no_handle })
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// Windows
// ---------------------------------------------------------------------------------------------------------------------------------------

const WS_EX_TRANSPARENT: u32 = 0x20;
const WS_EX_TOOLWINDOW: u32 = 0x80;
const WS_EX_APPWINDOW: u32 = 0x4_0000;
const WS_EX_LAYERED: u32 = 0x8_0000;

/// One top-level window as the z-order walk sees it. `rect` is `[left, top, right, bottom]` in physical screen pixels (the DWM visible bounds).
#[derive(Debug, Clone)]
pub struct Win {
    pub hwnd: isize,
    pub pid: u32,
    pub visible: bool,
    pub iconic: bool,
    pub cloaked: bool,
    pub ex_style: u32,
    pub has_owner: bool,
    pub rect: [i32; 4],
    /// Empty for a window of our own process (its text is never read).
    pub title: String,
}

/// The topmost window under a screen point, in z-order (`wins` is topmost first): our own process, invisible, minimized, cloaked, click-through
/// (layered and transparent) and empty windows are skipped. Pure.
pub fn top_at(pt: (i32, i32), wins: &[Win], own_pid: u32) -> Option<usize> {
    wins.iter().position(|w| {
        let [l, t, r, b] = w.rect;
        w.pid != own_pid
            && w.visible
            && !w.iconic
            && !w.cloaked
            && w.ex_style & (WS_EX_LAYERED | WS_EX_TRANSPARENT) != (WS_EX_LAYERED | WS_EX_TRANSPARENT)
            && r > l
            && b > t
            && (l..r).contains(&pt.0)
            && (t..b).contains(&pt.1)
    })
}

/// The Alt+Tab filter: visible, not cloaked, owner-less or an app window, not a tool window, titled, not ours. Pure.
pub fn listable(w: &Win, own_pid: u32) -> bool {
    w.visible && !w.cloaked && w.pid != own_pid && !w.title.is_empty() && w.ex_style & WS_EX_TOOLWINDOW == 0 && (!w.has_owner || w.ex_style & WS_EX_APPWINDOW != 0)
}

/// Restores the thread's DPI awareness context on drop.
struct DpiGuard(Option<windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT>);

impl DpiGuard {
    /// Per-monitor v2 for this thread, so `GetWindowRect` and `DWMWA_EXTENDED_FRAME_BOUNDS` are both physical pixels even in a DPI-unaware process.
    fn per_monitor() -> DpiGuard {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
        // SAFETY: plain thread state; the previous context is restored on drop.
        let old = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        DpiGuard((!old.0.is_null()).then_some(old))
    }
}

impl Drop for DpiGuard {
    fn drop(&mut self) {
        if let Some(old) = self.0 {
            // SAFETY: restores the context this guard replaced.
            unsafe { windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(old) };
        }
    }
}

fn hwnd_of(h: isize) -> windows::Win32::Foundation::HWND {
    windows::Win32::Foundation::HWND(h as *mut std::ffi::c_void)
}

/// The window text of a window of another process: the system hands out the stored text without sending the window a message. Bounded.
fn title_of(h: windows::Win32::Foundation::HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut buf = [0u16; 1024];
    // SAFETY: the buffer is passed with its length.
    let n = unsafe { GetWindowTextW(h, &mut buf) } as usize;
    clean_title(&String::from_utf16_lossy(&buf[..n.min(buf.len())]))
}

fn dwm_bounds(h: windows::Win32::Foundation::HWND) -> Option<[i32; 4]> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    let mut r = RECT::default();
    // SAFETY: the out buffer is a RECT of the size passed.
    unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut r as *mut RECT).cast(), std::mem::size_of::<RECT>() as u32) }.ok()?;
    Some([r.left, r.top, r.right, r.bottom])
}

fn dwm_cloaked(h: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    let mut v = 0u32;
    // SAFETY: the out buffer is a u32 of the size passed.
    unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&mut v as *mut u32).cast(), 4) }.is_ok() && v != 0
}

unsafe extern "system" fn enum_cb(h: windows::Win32::Foundation::HWND, lp: windows::Win32::Foundation::LPARAM) -> windows::core::BOOL {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::*;
    // SAFETY: `lp` is the `(Vec<Win>, u32)` that `windows` passed; it lives across the EnumWindows call.
    let (out, own) = unsafe { &mut *(lp.0 as *mut (Vec<Win>, u32)) };
    // SAFETY: plain reads of window state by handle.
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return true.into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let ex_style = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let has_owner = GetWindow(h, GW_OWNER).is_ok_and(|o| !o.0.is_null());
        let rect = dwm_bounds(h).unwrap_or_else(|| {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            [r.left, r.top, r.right, r.bottom]
        });
        let title = if pid == *own { String::new() } else { title_of(h) };
        out.push(Win { hwnd: h.0 as isize, pid, visible: true, iconic: IsIconic(h).as_bool(), cloaked: dwm_cloaked(h), ex_style, has_owner, rect, title });
    }
    true.into()
}

/// Only an observation for a running batch. No titles, window handles, focus changes or messages.
/// A transient window, UAC on another desktop or an inaccessible process may not be observable.
pub fn tracked_window(processes: &[crate::model::ProcInfo]) -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::*;
    if processes.is_empty() {
        return false;
    }
    struct Probe<'a> {
        processes: &'a [crate::model::ProcInfo],
        found: bool,
    }
    unsafe extern "system" fn inspect(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        // SAFETY: EnumWindows is synchronous and the probe lives for the full iteration.
        let probe = unsafe { &mut *(lp.0 as *mut Probe<'_>) };
        let mut pid = 0u32;
        // SAFETY: reads only. A window that vanished between calls does not qualify.
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            let Some(p) = probe.processes.iter().find(|p| p.pid == pid) else { return true.into() };
            let mut r = RECT::default();
            if IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && !dwm_cloaked(h)
                && GetWindowRect(h, &mut r).is_ok() && r.right > r.left && r.bottom > r.top
                && crate::native::alive(p) && window_pid(h.0 as isize) == Some(pid)
            {
                probe.found = true;
                return false.into();
            }
        }
        true.into()
    }
    let mut probe = Probe { processes, found: false };
    // SAFETY: the stack probe and the process slice outlive all callbacks.
    unsafe { let _ = EnumWindows(Some(inspect), LPARAM((&mut probe as *mut Probe<'_>) as isize)); }
    probe.found
}

/// The visible top-level windows in z-order, topmost first, with physical bounds (the thread is made per-monitor-v2 aware while it runs).
pub fn windows(own_pid: u32) -> Vec<Win> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
    let _dpi = DpiGuard::per_monitor();
    let mut state: (Vec<Win>, u32) = (Vec::new(), own_pid);
    // SAFETY: the callback only reads window state and pushes into `state`, which outlives the call.
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM((&mut state as *mut (Vec<Win>, u32)) as isize));
    }
    state.0
}

/// The pid that owns a live window (None when the handle is no longer a window).
pub fn window_pid(hwnd: isize) -> Option<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow};
    // SAFETY: plain reads by handle.
    unsafe {
        let h = hwnd_of(hwnd);
        if !IsWindow(Some(h)).as_bool() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

/// What a window says about the program behind it.
#[derive(Debug, Clone, Default)]
pub struct WinFacts {
    pub pid: u32,
    pub class: String,
    pub title: Option<String>,
    /// The window's `System.AppUserModel.ID`, raw.
    pub aumid: Option<String>,
    /// For a UWP frame (`ApplicationFrameWindow`) without an AUMID: a child window of another process, the app's own.
    pub hosted_pid: Option<u32>,
}

/// A conservative hint, independent of the window title, icon and AUMID. Unknown classes keep the normal path checks.
pub fn surface(class: &str, fallback: FinderVia) -> FinderVia {
    match class {
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" if fallback != FinderVia::Tray => FinderVia::Taskbar,
        "TrayNotifyWnd" | "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowXamlIsland" => FinderVia::Tray,
        "Progman" | "WorkerW" | "CabinetWClass" | "ExploreWClass" => FinderVia::Shell,
        _ => fallback,
    }
}

/// At click time the cursor and child rectangle are both in physical screen coordinates.
/// shortcut: shell classes are hints. When the tray has no separate child, report the whole taskbar. Upgrade only
/// with an unambiguous owner supplied by Windows, never by matching an icon caption to an executable.
pub fn picked_via(hwnd: isize, point: (i32, i32)) -> FinderVia {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowRect};
    use windows::core::w;
    let h = hwnd_of(hwnd);
    let via = surface(&class_of(h), FinderVia::Window);
    if via == FinderVia::Taskbar {
        let mut r = RECT::default();
        // SAFETY: class-only lookup of a direct child and a rectangle read. A disappearing window leaves the fallback.
        unsafe {
            if let Ok(tray) = FindWindowExW(Some(h), None, w!("TrayNotifyWnd"), None)
                && GetWindowRect(tray, &mut r).is_ok()
                && (r.left..r.right).contains(&point.0) && (r.top..r.bottom).contains(&point.1)
            {
                return FinderVia::Tray;
            }
        }
    }
    via
}

fn class_of(h: windows::Win32::Foundation::HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 256];
    // SAFETY: the buffer is passed with its length.
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

/// `System.AppUserModel.ID` of a window of another process, through the shell's property store for the window.
fn window_aumid(h: windows::Win32::Foundation::HWND) -> Option<String> {
    use windows::Win32::System::Com::StructuredStorage::PropVariantToString;
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
    let _com = ComGuard::new();
    let key = shortcuts::PKEY_APP_ID;
    // SAFETY: COM calls on an interface created here; the string buffer is passed with its length.
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let pv = store.GetValue(&key).ok()?;
        let mut buf = [0u16; 512];
        PropVariantToString(&pv, &mut buf).ok()?;
        let s = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]);
        let s = clean_title(&s);
        (!s.is_empty()).then_some(s)
    }
}

unsafe extern "system" fn child_cb(h: windows::Win32::Foundation::HWND, lp: windows::Win32::Foundation::LPARAM) -> windows::core::BOOL {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    // SAFETY: `lp` is the `(frame pid, found)` pair `window_facts` passed.
    let st = unsafe { &mut *(lp.0 as *mut (u32, Option<u32>)) };
    let mut pid = 0u32;
    // SAFETY: a plain read by handle.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    if pid != 0 && pid != st.0 {
        st.1 = Some(pid);
        return false.into();
    }
    true.into()
}

/// The facts of a window. A window of our own process gives its pid and nothing else (neither its text nor its properties are read).
pub fn window_facts(hwnd: isize, own_pid: u32) -> Option<WinFacts> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetWindowThreadProcessId, IsWindow};
    let h = hwnd_of(hwnd);
    let mut pid = 0u32;
    // SAFETY: plain reads by handle.
    unsafe {
        if !IsWindow(Some(h)).as_bool() {
            return None;
        }
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    if pid == 0 {
        return None;
    }
    if pid == own_pid {
        return Some(WinFacts { pid, ..Default::default() });
    }
    let class = class_of(h);
    let title = Some(title_of(h)).filter(|t| !t.is_empty());
    let aumid = window_aumid(h);
    let mut hosted_pid = None;
    if class == "ApplicationFrameWindow" && aumid.is_none() {
        let mut st: (u32, Option<u32>) = (pid, None);
        // SAFETY: the callback only reads window state and writes into `st`, which outlives the call.
        unsafe {
            let _ = EnumChildWindows(Some(h), Some(child_cb), LPARAM((&mut st as *mut (u32, Option<u32>)) as isize));
        }
        hosted_pid = st.1;
    }
    Some(WinFacts { pid, class, title, aumid, hosted_pid })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(hwnd: isize, pid: u32, rect: [i32; 4]) -> Win {
        Win { hwnd, pid, visible: true, iconic: false, cloaked: false, ex_style: 0, has_owner: false, rect, title: format!("w{hwnd}") }
    }

    #[test]
    fn nt_to_dos_table() {
        let d = |l: char, t: &str| (l, t.to_string());
        let drives = vec![d('C', r"\Device\HarddiskVolume3"), d('D', r"\Device\HarddiskVolume30"), d('E', r"\Device\HarddiskVolumeShadowCopy2"), d('Z', r"\Device\LanmanRedirector\;Z:0\srv\share")];
        let p = |s: &str| nt_to_dos(s, &drives);
        assert_eq!(p(r"\Device\HarddiskVolume3\Windows\System32\lsass.exe"), Some(PathBuf::from(r"C:\Windows\System32\lsass.exe")));
        assert_eq!(p(r"\Device\HarddiskVolume30\x\y.exe"), Some(PathBuf::from(r"D:\x\y.exe")), "Volume30 is not Volume3");
        assert_eq!(p(r"\device\harddiskvolume3\a"), Some(PathBuf::from(r"C:\a")), "case-insensitive device, the rest keeps its case");
        assert_eq!(p(r"\Device\HarddiskVolume3"), Some(PathBuf::from(r"C:\")));
        assert_eq!(p(r"\Device\HarddiskVolume300\x"), None, "no such drive");
        assert_eq!(p(r"\Device\HarddiskVolumeShadowCopy2\x"), None, "shadow copies never map");
        assert_eq!(p(r"\Device\LanmanRedirector\;Z:0\srv\share\x"), None, "network never maps");
        assert_eq!(p(r"C:\already\dos"), None);
        assert_eq!(p(""), None);
    }

    #[test]
    fn classify_table() {
        let own = Path::new(r"C:\Prog\uni.exe");
        let (win, tmp) = (vec![PathBuf::from(r"C:\Windows")], vec![PathBuf::from(r"C:\Users\u\AppData\Local\Temp")]);
        let c = |p: &str| classify(Path::new(p), own, &win, &tmp);
        assert_eq!(c(r"C:\PROG\UNI.exe"), Place::Own, "our own exe, any case");
        assert_eq!(c(r"C:\Windows\System32\notepad.exe"), Place::Windows);
        assert_eq!(c(r"C:\Windows"), Place::Windows);
        assert_eq!(c(r"C:\Windows2\x.exe"), Place::Other, "a sibling is not inside");
        assert_eq!(c(r"C:\Users\u\AppData\Local\Temp\setup\a.exe"), Place::Temporary);
        assert_eq!(c(r"C:\Users\u\AppData\Local\Temp2\a.exe"), Place::Other);
        assert_eq!(c(r"D:\Lib\steamapps\common\Game\g.exe"), Place::SteamCommon);
        assert_eq!(c(r"D:\Lib\steamapps\music\x.exe"), Place::Other);
        assert_eq!(c(r"C:\Program Files\Tool\t.exe"), Place::Other);
    }

    #[test]
    fn steam_common_table() {
        for yes in [r"D:\Steam\steamapps\common\Game\g.exe", r"d:\x\STEAMAPPS\Common\g", r"D:\x\steamapps\common"] {
            assert!(steam_common(Path::new(yes)), "{yes}");
        }
        for no in [r"D:\Steam\steamapps\workshop\x", r"D:\common\steamapps", r"D:\Steam\steam.exe", r"D:\steamappsx\common\g", r"C:\Games\Common"] {
            assert!(!steam_common(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn url_steam_id_table() {
        let t = |s: &str| url_steam_id(s);
        assert_eq!(t("[InternetShortcut]\r\nURL=steam://rungameid/4242\r\nIconFile=x.ico\r\n"), Some("4242".into()));
        assert_eq!(t("[InternetShortcut]\nurl=STEAM://RUNGAMEID/7\n"), Some("7".into()));
        assert_eq!(t("\u{feff}[InternetShortcut]\nURL=steam://rungameid/1234567890\n"), Some("1234567890".into()));
        for bad in ["URL=steam://rungameid/12345678901", "URL=steam://rungameid/", "URL=steam://rungameid/12a", "URL=steam://rungameid/12//-fullscreen", "URL=https://example.org/", "URL=steam://run/1", "no url here", ""] {
            assert_eq!(t(bad), None, "{bad}");
        }
    }

    #[test]
    fn host_names() {
        assert_eq!(host_of("rundll32.exe"), Some(HostKind::Host));
        assert_eq!(host_of("ApplicationFrameHost.exe"), Some(HostKind::Host));
        assert_eq!(host_of("javaw.exe"), Some(HostKind::Runtime));
        assert_eq!(host_of("Chrome.EXE"), Some(HostKind::Browser));
        assert_eq!(host_of("msedge"), Some(HostKind::Browser));
        assert_eq!(host_of("notepad.exe"), None);
        assert_eq!(host_of("?"), None);
    }

    #[test]
    fn web_app_table() {
        let b = Some(HostKind::Browser);
        assert!(is_web_app(b, Some("Chrome._crx_abcdef")), "a PWA's own id");
        assert!(!is_web_app(b, Some("MSEdge")) && !is_web_app(b, Some("Chrome")), "the browser's default id");
        assert!(!is_web_app(b, Some("Vendor.App_8wekyb3d8bbwe!App")), "a package's id is the package rule's");
        assert!(!is_web_app(b, None) && !is_web_app(b, Some("  ")));
        assert!(!is_web_app(None, Some("Chrome._crx_abcdef")) && !is_web_app(Some(HostKind::Runtime), Some("X.y")), "only a browser process");
    }

    #[test]
    fn mark_invisible_table() {
        assert_eq!(mark_invisible("plain \u{43f}\u{440}"), "plain \u{43f}\u{440}");
        assert_eq!(mark_invisible("a\u{202E}b"), "a\u{27E8}U+202E\u{27E9}b");
        assert_eq!(mark_invisible("\u{200B}\u{FEFF}\u{061C}\u{2066}"), "\u{27E8}U+200B\u{27E9}\u{27E8}U+FEFF\u{27E9}\u{27E8}U+061C\u{27E9}\u{27E8}U+2066\u{27E9}");
        assert_eq!(clean_title("a\tb\r\nc\u{0}d"), "abcd");
        assert_eq!(clean_title(&"x".repeat(400)).chars().count(), MAX_TITLE);
    }

    #[test]
    fn product_code_picks_the_listed_program() {
        let mk = |id: &str, code: Option<&str>| InstalledApp {
            shared_component: false,
            id: id.into(),
            key_name: String::new(),
            sources: vec![],
            display_name: id.into(),
            display_version: None,
            publisher: None,
            install_location: None,
            display_icon: None,
            uninstall_string: None,
            quiet_uninstall_string: None,
            modify_path: None,
            install_date: None,
            estimated_size_kb: None,
            windows_installer: true,
            product_code: code.map(str::to_string),
            per_user: false,
            hidden: None,
            package: None,
            manager: None,
        };
        let apps = vec![mk("a", None), mk("b", Some("{12345678-9ABC-DEF0-1234-56789ABCDEF0}")), mk("c", Some("{11111111-1111-1111-1111-111111111111}"))];
        assert_eq!(app_by_product(&apps, "{12345678-9abc-def0-1234-56789abcdef0}").map(|a| a.id.as_str()), Some("b"));
        assert!(app_by_product(&apps, "{99999999-9999-9999-9999-999999999999}").is_none());
    }

    #[test]
    fn top_at_table() {
        let mut wins = vec![win(1, 10, [100, 100, 300, 300]), win(2, 11, [0, 0, 400, 400]), win(3, 12, [-1920, 0, 0, 1080])];
        let at = |w: &[Win], p: (i32, i32)| top_at(p, w, 99).map(|i| w[i].hwnd);
        assert_eq!(at(&wins, (150, 150)), Some(1), "z-order: the first match wins");
        assert_eq!(at(&wins, (350, 350)), Some(2));
        assert_eq!(at(&wins, (-500, 500)), Some(3), "a monitor left of the primary has negative coordinates");
        assert_eq!(at(&wins, (500, 500)), None);
        assert_eq!(at(&wins, (300, 150)).map(|h| h != 1), Some(true), "the right edge is outside");
        // filters
        wins[0].cloaked = true;
        assert_eq!(at(&wins, (150, 150)), Some(2), "cloaked windows are skipped");
        wins[0].cloaked = false;
        wins[0].iconic = true;
        assert_eq!(at(&wins, (150, 150)), Some(2), "minimized windows are skipped");
        wins[0].iconic = false;
        wins[0].ex_style = WS_EX_LAYERED | WS_EX_TRANSPARENT;
        assert_eq!(at(&wins, (150, 150)), Some(2), "click-through windows are skipped");
        wins[0].ex_style = WS_EX_LAYERED;
        assert_eq!(at(&wins, (150, 150)), Some(1), "layered alone is a real window");
        wins[0].ex_style = 0;
        wins[0].pid = 99;
        assert_eq!(at(&wins, (150, 150)), Some(2), "our own process is skipped");
        wins[0].pid = 10;
        wins[0].rect = [150, 150, 150, 300];
        assert_eq!(at(&wins, (150, 200)), Some(2), "an empty rectangle holds no point");
        wins[0].rect = [100, 100, 300, 300];
        wins[0].visible = false;
        assert_eq!(at(&wins, (150, 150)), Some(2));
        // the DWM visible bounds, not the invisible resize border: a point in the border falls through
        let framed = vec![win(5, 10, [108, 100, 292, 292]), win(6, 11, [0, 0, 400, 400])];
        assert_eq!(top_at((102, 150), &framed, 99).map(|i| framed[i].hwnd), Some(6));
    }

    #[test]
    fn listable_table() {
        let base = win(1, 10, [0, 0, 10, 10]);
        let l = |f: &dyn Fn(&mut Win)| {
            let mut w = base.clone();
            f(&mut w);
            listable(&w, 99)
        };
        assert!(l(&|_| {}));
        assert!(!l(&|w| w.visible = false));
        assert!(!l(&|w| w.cloaked = true));
        assert!(!l(&|w| w.pid = 99), "our own window");
        assert!(!l(&|w| w.title.clear()), "no title");
        assert!(!l(&|w| w.ex_style = WS_EX_TOOLWINDOW));
        assert!(!l(&|w| w.has_owner = true), "an owned window");
        assert!(l(&|w| {
            w.has_owner = true;
            w.ex_style = WS_EX_APPWINDOW;
        }), "an owned app window is listed");
        assert!(l(&|w| w.iconic = true), "minimized windows are in Alt+Tab");
    }

    #[test]
    fn process_of_self() {
        let me = std::process::id();
        let p = process(me).expect("our own process");
        let exe = canonical(&std::env::current_exe().unwrap()).unwrap();
        assert_eq!(p.image.as_deref().map(norm), Some(norm(&exe)));
        assert!(!p.no_handle && p.family.is_none());
        assert_eq!(p.name, exe.file_name().unwrap().to_string_lossy());
        assert!(process(0xFFFF_FFF0).is_none(), "no such process");
    }

    #[test]
    fn nt_image_of_self() {
        let me = std::process::id();
        let nt = nt_image(me).expect("the handle-less read names our own process");
        let exe = canonical(&std::env::current_exe().unwrap()).unwrap();
        assert_eq!(norm(&nt), norm(&exe), "the fallback path equals the LIMITED path");
        assert!(nt_image(0xFFFF_FFF0).is_none());
    }

    #[test]
    fn windows_of_our_own_process_are_skipped() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP};
        use windows::core::w;
        let me = std::process::id();
        // SAFETY: a hidden STATIC-class popup made and destroyed on this thread.
        let h = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("secret title"), WS_POPUP, 10, 10, 50, 40, None, None, None, None) }.expect("a hidden window");
        let f = window_facts(h.0 as isize, me).expect("facts");
        assert_eq!((f.pid, f.title, f.aumid, f.hosted_pid), (me, None, None, None), "neither the text nor the properties of our own window are read");
        assert!(windows(me).iter().all(|w| w.pid != me || w.title.is_empty()), "the title of our own window is never read");
        // SAFETY: destroys the window made above.
        unsafe { DestroyWindow(h).unwrap() };
        assert!(window_facts(h.0 as isize, me).is_none(), "a destroyed window is gone");
        assert!(window_pid(h.0 as isize).is_none());
    }

    #[test]
    fn windows_have_physical_bounds_in_a_dpi_unaware_process() {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GetWindowRect, WINDOW_EX_STYLE, WS_POPUP, WS_VISIBLE};
        use windows::core::w;
        // SAFETY: a visible borderless tool popup made and destroyed on this thread, far off every monitor so nothing shows on the desktop
        // (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).
        let h = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0x0800_0080), w!("STATIC"), w!("probe"), WS_POPUP | WS_VISIBLE, -30000, -30000, 120, 80, None, None, None, None) }.expect("a window");
        let wins = windows(0xFFFF_FFF0);
        let mine = wins.iter().find(|w| w.hwnd == h.0 as isize).map(|w| w.rect);
        // the same window through GetWindowRect with the thread made per-monitor-v2 aware, as `windows` does
        let _dpi = DpiGuard::per_monitor();
        let mut r = RECT::default();
        // SAFETY: reads the rectangle of the window made above.
        unsafe { GetWindowRect(h, &mut r).unwrap() };
        // SAFETY: destroys the window made above.
        unsafe { DestroyWindow(h).unwrap() };
        let mine = mine.expect("the visible popup is enumerated");
        assert_eq!(mine, [r.left, r.top, r.right, r.bottom], "a borderless window: the DWM bounds and GetWindowRect agree, both physical");
    }
}
