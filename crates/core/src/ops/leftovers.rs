//! Leftovers of a program whose uninstaller file is gone (roadmap 14 round 3, U1, docs/force.md "Leftovers only"). A child module of `ops`.
//!
//! The verdict `uninstaller_gone` says the file an entry's uninstall command names is absent from a mounted local NTFS volume and that nothing else explains
//! it (a launcher URL, a Burn or InstallShield entry, a shared host, a whole missing disk). `begin_leftovers` then makes an operation that runs no uninstaller:
//! it removes the entry and the traces the scan finds, never a program folder that is still there.
use super::*;
use crate::command::{EXE_EXT, EXE_NOT_FOUND};
use std::collections::HashMap;
use winreg::enums::KEY_READ;

pub const UNINSTALLER_PRESENT: &str = "UNINSTALLER_PRESENT";
pub const LEFTOVERS_CHANGED: &str = "LEFTOVERS_CHANGED";
pub const LEFTOVERS_USER_ENTRY: &str = "LEFTOVERS_USER_ENTRY";
pub use crate::scan::LEFTOVERS_FOLDER_PRESENT;

/// The file a command line names as its program: the quoted first token, or for an unquoted line the shortest prefix that ends in an executable extension
/// followed by the end or a space. Pure. None for a bare name (rundll32, msiexec), a relative or UNC path, a path with a character no file name holds
/// (`"`, `?`, `*`, `<`, `>`, `|`, `%` left unexpanded, a `.` or `..` segment): error 123 counts as absent in `paths::is_absent_error`, so a mis-cut prefix must never reach `look`.
// shortcut: an unquoted command with a space before its extension is cut at the shortest prefix (`C:\a.exe b\x.exe` is read as `C:\a.exe`); the caller needs the
// longest-first probe (`command::parse_uninstall`) to say the file is absent as well, so a wrong cut can only give "not gone"; upgrade: none.
pub fn missing_uninstaller(raw: &str) -> Option<PathBuf> {
    let s = raw.trim();
    let first = match s.strip_prefix('"') {
        Some(rest) => &rest[..rest.find('"')?],
        None => {
            let low = s.to_ascii_lowercase();
            let cut = EXE_EXT
                .iter()
                .filter_map(|ext| {
                    let dot = format!(".{ext}");
                    low.match_indices(&dot).map(|(i, _)| i + dot.len()).find(|&end| end == low.len() || low.as_bytes()[end] == b' ')
                })
                .min()?;
            &s[..cut]
        }
    };
    let first = first.trim();
    if first.is_empty() || first.contains(['"', '?', '*', '<', '>', '|', '%']) || first.split(['\\', '/']).any(|seg| seg == "." || seg == "..") {
        return None;
    }
    let ext_ok = Path::new(first).extension().and_then(|e| e.to_str()).is_some_and(|e| EXE_EXT.contains(&e.to_ascii_lowercase().as_str()));
    let p = PathBuf::from(first);
    (ext_ok && paths::is_local_abs(&p)).then_some(p)
}

/// The names that make a `%ProgramFiles%`-family variable mean something else in the 32-bit view.
const PROGRAM_FILES_VARS: &[&str] = &["%programfiles%", "%commonprogramfiles%", "%programw6432%", "%commonprogramw6432%"];

/// The file a registry program's uninstall command names, expanded the way the entry may be judged (U1-1.2, U1-2); None when the entry is not a plain
/// registry program or the command says something else (a launcher URL, a variable that depends on the user).
fn named_path(app: &InstalledApp) -> Option<PathBuf> {
    if !crate::inventory::is_registry_id(&app.id) || app.package.is_some() || app.windows_installer {
        return None;
    }
    let raw = app.uninstall_string.as_deref()?;
    if raw.contains("://") {
        return None; // steam://uninstall/, com.epicgames.launcher://, uplay://: a launcher game
    }
    missing_uninstaller(&expand_for(app.sources.first()?, raw)?)
}

/// The command text as the entry may be judged: a machine-wide command only in the system environment and only when no name in it depends on the user
/// (`expand_agreed`, docs/bugs-scan.md); a per-user command in the user's own; in the 32-bit view a `%ProgramFiles%`-family name is another folder, so None.
fn expand_for(src: &RegPath, raw: &str) -> Option<String> {
    if src.view == View::V32 && PROGRAM_FILES_VARS.iter().any(|v| raw.to_ascii_lowercase().contains(v)) {
        return None;
    }
    if src.hive == Hive::Hklm { crate::expand::expand_agreed(raw).ok() } else { Some(registry::expand_env(raw)) }
}

/// A Burn bundle or an InstallShield entry: their command names a stub in a cache that is removed and recreated, so a missing file says nothing.
fn cache_kind(app: &InstalledApp, p: &Path) -> bool {
    let seg = |n: &str| norm(p).split('\\').any(|s| s.eq_ignore_ascii_case(n));
    if seg("Package Cache") || seg("InstallShield Installation Information") {
        return true;
    }
    // a source key that cannot be read is judged as a Burn entry (fail closed)
    app.sources.iter().any(|s| match registry::open(s, KEY_READ) {
        Ok(k) => ["BundleCachePath", "BundleProviderKey", "BundleUpgradeCode"].iter().any(|v| k.get_raw_value(v).is_ok()),
        Err(_) => true,
    })
}

/// The volume of `p` is there and plain: the drive root is a folder on a local NTFS volume and the nearest existing ancestor is a plain folder (not a link:
/// a junction whose target is gone would make a present file look absent).
fn volume_ok(p: &Path) -> bool {
    let s = p.to_string_lossy();
    let Some(root) = s.get(..2).map(|d| PathBuf::from(format!("{d}\\"))) else { return false };
    if paths::look(&root) != paths::Look::Dir || !paths::local_ntfs_at(&root) {
        return false;
    }
    for a in p.ancestors().skip(1) {
        match paths::look_link(a) {
            paths::Look::Absent => continue,
            paths::Look::Dir => return paths::is_plain_dir_at(a),
            _ => return false,
        }
    }
    false
}

/// The verdict for one program (everything but the drive rule): the path of its uninstaller when that file is absent for no other reason, else None.
fn verdict(env: &Env, app: &InstalledApp, programs: &[InstalledApp]) -> Option<PathBuf> {
    let p = named_path(app)?;
    let raw = app.uninstall_string.as_deref()?;
    if is_self(app) || cache_kind(app, &p) {
        return None;
    }
    // a shared host: another listed entry (a hidden one too) names the same missing file
    if programs.iter().any(|o| o.id != app.id && named_path(o).is_some_and(|q| norm(&q) == norm(&p))) {
        return None;
    }
    // `describe` found no launch for exactly this reason (and none for another)
    if parse_uninstall(raw, &env.folders.system_dir, app.product_code.as_deref()).err().as_deref() != Some(EXE_NOT_FOUND) {
        return None;
    }
    if paths::is_inside(&p, &env.folders.windows_dir) || paths::look(&p) != paths::Look::Absent || !volume_ok(&p) {
        return None;
    }
    Some(p)
}

fn drive(p: &Path) -> String {
    norm(p).chars().take(2).collect()
}

/// The programs whose uninstaller file is gone, with its path (one read of the list, shared by `describe` and the list marker). Where two or more listed
/// programs name an uninstaller on one drive and every one of them is absent, it is the drive that is missing or another disk under its letter, not the
/// programs: none of them is judged gone (U1-5).
// shortcut: the verdict needs the uninstaller's file absent on a mounted local NTFS volume; another disk given the same letter makes a program on the missing disk
// look gone when other programs on that letter still resolve (the dialog shows the path; everything is backed up); considered: the drive rule above catches a whole
// missing disk; upgrade: the volume serial at install time.
// shortcut: launcher URLs, Burn, InstallShield and shared hosts are never judged gone, so their dead entries keep today's dead end; upgrade: a rule per kind with its own test.
pub fn uninstallers_gone(env: &Env, programs: &[InstalledApp]) -> Vec<(String, PathBuf)> {
    let mut drives: HashMap<String, (usize, usize)> = HashMap::new();
    for p in programs.iter().filter_map(named_path) {
        let e = drives.entry(drive(&p)).or_default();
        e.0 += 1;
        e.1 += usize::from(paths::look(&p) == paths::Look::Absent);
    }
    programs
        .iter()
        .filter_map(|a| verdict(env, a, programs).map(|p| (a.id.clone(), p)))
        .filter(|(_, p)| drives.get(&drive(p)).is_none_or(|&(all, absent)| !(all >= 2 && absent == all)))
        .collect()
}

/// `AppDetails.uninstaller_gone` of one program: its entry in `uninstallers_gone`, over the snapshot a batch request shares or a fresh read.
pub(super) fn gone_of(env: &Env, app: &InstalledApp, programs: Option<&[InstalledApp]>) -> Option<PathBuf> {
    let fresh;
    let all = match programs {
        Some(p) => p,
        None => {
            fresh = list_programs(env, true).ok()?;
            &fresh
        }
    };
    uninstallers_gone(env, all).into_iter().find(|(id, _)| *id == app.id).map(|(_, p)| p)
}

/// Starts a leftovers-only operation for a program whose uninstaller is gone: no uninstaller runs, the operation records that (`NativeRun.uninstaller_missing`)
/// and goes to the scan. `shown` is the path the user was shown; it only has to equal the core's own verdict (the path used is the core's).
// shortcut: a dead program is removed in the window only: no batch, no CLI, no restore point; upgrade: `uni uninstall --leftovers-only` with its own `--seen` binding.
pub fn begin_leftovers(env: &Env, app_id: &str, hidden_ok: bool, shown: &Path) -> Result<Operation> {
    guard(env)?;
    let _g = lock();
    let d = describe(env, app_id)?;
    if d.app.hidden.is_some() && !hidden_ok {
        return Err(Error("a hidden component is uninstalled only after an explicit confirmation".into()));
    }
    let gone = d.uninstaller_gone.ok_or_else(|| Error(UNINSTALLER_PRESENT.into()))?;
    if norm(shown) != norm(&gone) {
        return Err(Error(LEFTOVERS_CHANGED.into()));
    }
    // the protected store holds machine-wide operations: an entry only the user can write is the user store's
    if env.protected && d.app.sources.iter().all(|s| s.hive == Hive::Hkcu) {
        return Err(Error(LEFTOVERS_USER_ENTRY.into()));
    }
    if is_self(&d.app) {
        return Err(Error(SELF.into()));
    }
    let launch = Launch { raw: d.app.uninstall_string.clone().unwrap_or_default(), exe: gone, ..Default::default() };
    let c = captures(env, &d.app, &launch);
    let now = now_ms();
    // the run is set before the first save: there is no moment in which the operation waits for an uninstaller that will never run
    let mut op = create_with(env, d.app, launch, None, c.msi, |op| op.native = Some(NativeRun { started_ms: now, ended_ms: now, uninstaller_missing: true, ..Default::default() }))?;
    let ext_ids = c.ext_ids.unwrap_or_default();
    if c.links.as_ref().is_some_and(|v| !v.is_empty()) || !ext_ids.is_empty() || !c.aumids.is_empty() || c.inno.is_some() || c.path_forms.is_some() {
        op.links = c.links.unwrap_or_default();
        op.ext_ids = ext_ids;
        op.aumids = c.aumids;
        op.path_forms = c.path_forms;
        op.inno = c.inno;
        save(env, &op)?;
    }
    Ok(op)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_uninstaller_table() {
        let p = |s: &str| missing_uninstaller(s).map(|p| p.to_string_lossy().to_string());
        assert_eq!(p(r#""D:\qwen\lmstudio\Uninstall LM Studio.exe" /allusers"#).as_deref(), Some(r"D:\qwen\lmstudio\Uninstall LM Studio.exe"));
        assert_eq!(p(r"D:\Apps\Tool\unins000.exe /SILENT").as_deref(), Some(r"D:\Apps\Tool\unins000.exe"));
        assert_eq!(p(r"D:\Program Files\Tool\unins000.EXE").as_deref(), Some(r"D:\Program Files\Tool\unins000.EXE"), "spaces in the folder, upper-case extension, the end of the line");
        assert_eq!(p(r"D:\Tool\un.cmd /x").as_deref(), Some(r"D:\Tool\un.cmd"));
        assert_eq!(p(r"D:\a.exe b\x.exe").as_deref(), Some(r"D:\a.exe"), "the shortest prefix");
        assert_eq!(p(r"D:\Tool\x.exes y"), None, "the extension must end the token");
        assert_eq!(p("MsiExec.exe /X{00000000-0000-0000-0000-000000000000}"), None, "a bare name");
        assert_eq!(p("rundll32.exe shell32.dll,Control_RunDLL"), None);
        assert_eq!(p(r"rundll32 D:\x\y.dll,Uninstall"), None);
        assert_eq!(p(r#""unins.exe" /S"#), None, "a quoted bare name");
        assert_eq!(p(r"\\server\share\un.exe"), None, "UNC");
        assert_eq!(p(r"relative\un.exe"), None);
        assert_eq!(p(r"D:\x\*.exe"), None, "a wildcard");
        assert_eq!(p(r#""D:\x\a?b.exe""#), None);
        assert_eq!(p(r"D:\x\%nosuch%\un.exe"), None, "an unexpanded variable");
        assert_eq!(p(r"D:\x\..\y\un.exe"), None, "a dot segment");
        assert_eq!(p(r#""D:\x\un.exe"#), None, "an unbalanced quote");
        assert_eq!(p(r#""D:\x\un.txt""#), None, "not an executable type");
        assert_eq!(p(""), None);
        assert_eq!(p("   "), None);
    }

    /// A name only the user's environment has (as a user-set `ProgramFiles` would be) never judges a machine-wide command.
    #[test]
    fn expansion_follows_the_source() {
        // SAFETY: a name nothing else reads, set once by this test.
        unsafe { std::env::set_var("UNI_LEFTOVERS_TEST_ROOT", r"D:\Vendor") };
        let raw = r"%UNI_LEFTOVERS_TEST_ROOT%\App\un.exe /S";
        let at = |hive, view| RegPath { hive, view, path: String::new() };
        assert_eq!(expand_for(&at(Hive::Hkcu, View::V64), raw).as_deref(), Some(r"D:\Vendor\App\un.exe /S"), "a per-user entry is judged in the user's environment");
        assert_eq!(expand_for(&at(Hive::Hklm, View::V64), raw), None, "a machine-wide one is not");
        assert!(expand_for(&at(Hive::Hklm, View::V64), r"C:\Program Files\App\un.exe").is_some());
        let pf = r"%ProgramFiles%\App\un.exe";
        assert_eq!(expand_for(&at(Hive::Hklm, View::V32), pf), None, "the 32-bit view reads %ProgramFiles% as another folder");
        assert_eq!(expand_for(&at(Hive::Hkcu, View::V32), r"%CommonProgramW6432%\x\un.exe"), None);
        assert!(expand_for(&at(Hive::Hklm, View::V64), pf).is_some());
    }

    #[test]
    fn drive_is_the_first_two_characters() {
        assert_eq!(drive(Path::new(r"D:\a\b.exe")), "d:");
        assert_eq!(drive(Path::new(r"d:\X.exe")), "d:");
    }
}
