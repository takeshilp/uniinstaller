//! References into a program's folder, or to one file, from places Windows keeps outside it (docs/references.md): firewall rules, file and protocol
//! handlers, COM servers and event log sources. The records themselves are never candidates: keys are opened with KEY_READ and nothing is written,
//! run, loaded or resolved. `shell_problem` lets the scan offer a handler's whole `shell` key (docs/handlers.md); it only reads too. `find` takes a
//! target and returns plain records, so the "who references this file" screen (research stage 5b) can reuse it unchanged.
// shortcut: only handler shells, protocol and file-type keys and the local firewall rules are removable (docs/handlers.md, docs/firewall.md); COM
// servers, event sources and the Group Policy and MDM firewall rules stay report only, upgrade: a remover per place when its lab run shows it works.
// shortcut: the report records (firewall, handler, COM, event source) expand `%VAR%` in the process environment, what this user sees; a removal
// decision never relies on them (`shell_problem` re-judges a machine-wide command with `expand::expand_agreed`); expand them the way the owner of
// each record does if the list is ever wrong for another user.
use crate::env::Env;
use crate::model::*;
use crate::paths::{is_drive_root, is_local_abs, norm, same_or_inside};
use crate::registry::{self, expand_env, read_string};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{SyncSender, sync_channel};
use winreg::RegKey;
use winreg::enums::{KEY_READ, RegType};

// shortcut: values over MAX_TEXT bytes are skipped; past HARD_CAP matches of a kind nothing more is looked at on disk; at most MAX_PER_KIND records
// per kind (measured maximum 144) and MAX_UNCHECKED unreadable keys are kept; the rest is only counted. Raise them if a real program needs more.
pub const MAX_TEXT: usize = 2048;
pub const MAX_PER_KIND: usize = 300;
pub const HARD_CAP: usize = 10 * MAX_PER_KIND;
pub const MAX_UNCHECKED: usize = 20;
const LABEL_MAX: usize = 200;
// shortcut: only the first two CLSID roots (machine views) use workers. Remeasure if the user views grow.
const COM_READERS: usize = 2;
pub(crate) const PROGRAM_EXT: &[&str] = &["exe", "com", "bat", "cmd", "dll", "ocx", "cpl", "scr"];
const EVENT_VALUES: [&str; 3] = ["EventMessageFile", "CategoryMessageFile", "ParameterMessageFile"];
/// EventLog keys that are never read: `State` and `Parameters` are not logs; `Security` is readable by administrators only, so a preview (always
/// without rights) would say "not checked" every time while a scan with rights might read it.
// shortcut: the Security event log is never read, with or without rights (registering a source there needs the audit privilege); read it in the
// helper if a program is seen with its own security source.
const SKIPPED_LOGS: [&str; 3] = ["Security", "State", "Parameters"];

/// The only way `Finder` looks at the disk, never following the last link: Ok(true) for a plain file, Ok(false) for anything else that exists.
type Probe<'a> = &'a dyn Fn(&Path) -> io::Result<bool>;

/// Whether `p` (registry text, environment already expanded) is the target folder or inside it, or, for a file target, that file.
// shortcut: matching is lexical: 8.3, junction and SUBST spellings are not resolved (no hit on the owner's machine needed 8.3).
pub fn hits(p: &Path, target: &Path, folder: bool) -> bool {
    is_local_abs(p) && if folder { same_or_inside(p, target) } else { norm(p) == norm(target) }
}

/// Lowercase, `/` as `\`, runs of `\` collapsed: for the cheap filter only.
pub(crate) fn squash(s: &str) -> String {
    s.replace('/', "\\").split('\\').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\\").to_lowercase()
}

/// A field of a firewall rule string (`v2.31|Action=Allow|...|App=C:\x.exe|Name=...|`): the first one with that key, blank values excluded.
pub fn rule_field<'a>(rule: &'a str, field: &str) -> Option<&'a str> {
    rule.split('|').find_map(|f| f.split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case(field)).map(|(_, v)| v)).filter(|v| !v.trim().is_empty())
}

/// The file a command line names: for rundll32 its DLL, for msiexec its package, otherwise the program. An unquoted program is the longest
/// prefix ending at a space that `exists` accepts, else the first one ending in a program extension (the file may be gone), else the whole text.
// shortcut: only rundll32 and msiexec are understood as hosts and other arguments are not matched (1 handler on the owner's machine names the folder
// only in an argument); msiexec's unquoted package path is cut at the first space.
pub fn program_of(cmd: &str, exists: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    program_how(cmd, exists).map(|x| x.0)
}

/// How `program_how` found the program: the startup manager calls a file gone only for a path it is sure of (docs/startup.md, D8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// A quoted first token.
    Quoted,
    /// The longest unquoted prefix that exists.
    ExistingPrefix,
    /// The first unquoted prefix that ends in a program extension (the file may be gone).
    ExtensionCut,
    /// The file a host (rundll32, msiexec) is told to load.
    Host,
    /// The whole text, or up to the first space: a guess.
    FirstToken,
}

/// `program_of` and how the path was found.
pub fn program_how(cmd: &str, exists: &dyn Fn(&Path) -> bool) -> Option<(PathBuf, How)> {
    let s = cmd.trim();
    if s.is_empty() {
        return None;
    }
    let (first, rest) = match s.strip_prefix('"') {
        Some(r) => {
            let end = r.find('"')?;
            (&r[..end], &r[end + 1..])
        }
        None => s.split_once(char::is_whitespace).unwrap_or((s, "")),
    };
    let name = Path::new(first.trim()).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    match name.as_str() {
        "rundll32.exe" | "rundll32" => {
            let a = rest.trim();
            let dll = match a.strip_prefix('"') {
                Some(r) => &r[..r.find('"')?],
                None => a.split(',').next().unwrap_or(""),
            };
            let dll = dll.trim();
            return (!dll.is_empty()).then(|| (PathBuf::from(dll), How::Host));
        }
        "msiexec.exe" | "msiexec" => {
            let mut t = rest.trim_start();
            while !t.is_empty() {
                let (tok, next) = match t.strip_prefix('"') {
                    Some(r) => {
                        let end = r.find('"')?;
                        (&r[..end], &r[end + 1..])
                    }
                    None => t.split_once(char::is_whitespace).unwrap_or((t, "")),
                };
                if is_local_abs(Path::new(tok)) {
                    return Some((PathBuf::from(tok), How::Host));
                }
                t = next.trim_start();
            }
            return None;
        }
        _ => {}
    }
    if s.starts_with('"') {
        let f = first.trim();
        return (!f.is_empty()).then(|| (PathBuf::from(f), How::Quoted));
    }
    let mut cuts: Vec<usize> = s.match_indices(' ').map(|(i, _)| i).collect();
    cuts.push(s.len());
    let has_ext = |p: &str| Path::new(p).extension().and_then(|e| e.to_str()).is_some_and(|e| PROGRAM_EXT.contains(&e.to_ascii_lowercase().as_str()));
    if let Some(c) = cuts.iter().rev().copied().find(|&c| is_local_abs(Path::new(&s[..c])) && exists(Path::new(&s[..c]))) {
        return Some((PathBuf::from(&s[..c]), How::ExistingPrefix));
    }
    match cuts.iter().copied().find(|&c| has_ext(&s[..c])) {
        Some(c) => Some((PathBuf::from(&s[..c]), How::ExtensionCut)),
        None => Some((PathBuf::from(s), How::FirstToken)),
    }
}

/// A value of a 32-bit COM root as a 32-bit process sees it: %ProgramFiles% and %CommonProgramFiles% name the x86 folders and the Windows System32
/// folder is SysWOW64. Then environment variables are expanded.
// shortcut: only those two variables and System32 are redirected; Sysnative and bare names (`shell32.dll`, found through the DLL search order) are
// not resolved; resolve bare names for a stage 5b target in System32 or SysWOW64.
pub fn wow32(raw: &str, windows_dir: &Path) -> String {
    let mut s = raw.to_string();
    for (from, to) in [("%programfiles%", "%ProgramFiles(x86)%"), ("%commonprogramfiles%", "%CommonProgramFiles(x86)%")] {
        while let Some(i) = s.to_ascii_lowercase().find(from) {
            s.replace_range(i..i + from.len(), to);
        }
    }
    let mut s = expand_env(&s);
    let win = windows_dir.to_string_lossy().trim_end_matches('\\').to_string();
    let (from, to) = (format!(r"{}\system32\", win.to_ascii_lowercase()), format!(r"{win}\SysWOW64\"));
    while let Some(i) = s.to_ascii_lowercase().find(&from) {
        s.replace_range(i..i + from.len(), &to);
    }
    s
}

/// The items of a `;` list of paths (event message files).
pub fn list_paths(text: &str) -> Vec<PathBuf> {
    text.split(';').map(|x| x.trim().trim_matches('"').trim()).filter(|x| !x.is_empty()).map(PathBuf::from).collect()
}

/// Untrusted registry text for display: control characters dropped, at most LABEL_MAX characters.
pub fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(LABEL_MAX).collect()
}

/// Every reference to `target` in the places `env` names: the folder and everything inside it when `folder`, else that one file. `target` must be a
/// canonical local path (long names, no link in it); a drive root or a non-local path gives nothing. Never fails: a key that cannot be read is
/// listed in `unchecked`.
// shortcut: the target is matched as written; 5b resolves its input itself and searches 8.3 and bare-name spellings only in its own places, so
// here 8.3, bare names and a host's own exe (rundll32.exe, msiexec.exe) are still not found.
pub fn find(env: &Env, target: &Path, folder: bool) -> References {
    // Windows follows intermediate links in a path, as in every other read of the scan; the last component is never followed.
    find_with(env, target, folder, &|p: &Path| std::fs::symlink_metadata(p).map(|m| m.is_file()), COM_READERS)
}

/// `find` without any disk access (stage 5b: the target may be a hostile folder whose links lead anywhere). Nothing is `missing`; an unquoted
/// program falls back to the extension rule.
pub fn find_no_disk(env: &Env, target: &Path, folder: bool) -> References {
    find_with(env, target, folder, &no_disk, COM_READERS)
}

fn no_disk(_: &Path) -> io::Result<bool> {
    Err(io::Error::other("not looked at"))
}

/// Only a literal first executable. The regular program parser can legitimately guess an unquoted
/// prefix or return a host's argument. Neither is evidence for an MSI with no folder.
fn run_exe(cmd: &str) -> Option<&str> {
    if cmd.len() > MAX_TEXT || cmd.contains(['\0', '\u{fffd}']) {
        return None;
    }
    let s = cmd.trim_start_matches([' ', '\t']);
    let exe = if let Some(q) = s.strip_prefix('"') {
        let (first, rest) = q.split_once('"')?;
        if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
            return None;
        }
        first
    } else {
        s.split([' ', '\t']).next()?
    };
    (!exe.contains('%') && exe.to_ascii_lowercase().ends_with(".exe")).then_some(exe)
}

/// Walk the saved, zone-checked path from the volume down. Stop before any link, including a
/// junction whose target disappeared. An offline drive or an unreadable component proves nothing.
fn missing_key_file(p: &Path) -> bool {
    let mut parts = p.ancestors().collect::<Vec<_>>().into_iter().rev();
    let Some(root) = parts.next() else { return false };
    if !crate::paths::local_ntfs_at(root) || !crate::paths::is_real_dir(root) || !crate::paths::is_canonical(root) {
        return false;
    }
    for part in parts {
        match crate::paths::is_reparse(part) {
            Ok(false) => {}
            Ok(true) => return false,
            Err(e) => return e.kind() == io::ErrorKind::NotFound,
        }
    }
    false
}

/// A fallback for a post-uninstall MSI scan with no folder. Never turn a Run value into a path
/// to probe: look up the literal spelling first, then check only the key file saved at begin.
// shortcut: only direct, literal Run commands for absent MSI EXE key files on local NTFS. Extend
// to other places or spellings only after a measured miss with independently verified ownership.
pub(crate) fn msi_runs(env: &Env, m: &MsiManifest, candidates: &[Candidate], eligible: impl Fn(&Path) -> bool) -> Option<References> {
    let mut targets = BTreeMap::new();
    for x in m.paths.iter().filter(|x| !x.folder) {
        let Some(s) = x.path.to_str() else { continue };
        if s.to_ascii_lowercase().ends_with(".exe") && crate::msi::key_path_strict(s).is_some() {
            targets.insert(s.to_lowercase(), (x.path.as_path(), None));
        }
    }
    if targets.is_empty() {
        return None;
    }
    let user = crate::mentions::read_user_roots(env);
    let kind = RefKind::Run;
    let (mut found, mut unchecked, mut dropped) = (Vec::new(), Vec::new(), 0);
    for root in &env.run_roots {
        let mut read = || -> io::Result<()> {
            if root.hive == Hive::Hkcu && !user {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let key = match registry::open(root, KEY_READ) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                k => k?,
            };
            for v in key.enum_values() {
                let (name, value) = v?;
                if name.is_empty() || value.bytes.len() > MAX_TEXT * 2 + 2 || !value.bytes.len().is_multiple_of(2) {
                    continue;
                }
                let Some(cmd) = registry::raw_text(&value) else { continue };
                let Some(exe) = run_exe(&cmd) else { continue };
                let Some((path, missing)) = targets.get_mut(&exe.to_lowercase()) else { continue };
                if !*missing.get_or_insert_with(|| eligible(path) && missing_key_file(path)) {
                    continue;
                }
                if found.len() < HARD_CAP {
                    found.push(Reference { kind, key: root.clone(), label: clean(&name), value: name, path: path.to_path_buf(), missing: true });
                } else {
                    dropped += 1;
                }
            }
            Ok(())
        };
        if let Err(e) = read() {
            unchecked.push(Unchecked { kind, key: root.clone(), denied: e.kind() == io::ErrorKind::PermissionDenied, detail: e.to_string() });
        }
    }
    crate::mentions::review::omit_offered_values(&mut found, candidates);
    (!found.is_empty() || !unchecked.is_empty()).then(|| finish_report(found, unchecked, dropped, 0))
}

/// Verbs a menu entry can run without a plain `command` line: a COM handler or a submenu.
const COM_VERB_VALUES: [&str; 4] = ["SubCommands", "ExtendedSubCommandsKey", "ExplorerCommandHandler", "DelegateExecute"];

fn blk(code: BlockCode, detail: impl Into<String>) -> Block {
    Block { code, detail: detail.into(), path: None }
}

/// A "still there" block that names its file, so `ops::rescan_may_find` can tell when the apply removed it.
fn blk_at(code: BlockCode, detail: impl Into<String>, path: &Path) -> Block {
    Block { code, detail: detail.into(), path: Some(path.to_path_buf()) }
}

/// Machine-wide text (an HKLM shell command, Run value or App Paths default) that Windows expands per user is judged only when every variable
/// in it has the same value for everyone (`agreed`, normally `expand::expand_agreed`): else `Unsupported`, never a candidate and never a removal.
/// Only HKLM text is checked; the user's own objects stay judged in the user's own environment.
pub fn machine_text_block(hive: Hive, raw: &str, agreed: &dyn Fn(&str) -> Result<String, String>) -> Option<Block> {
    if hive != Hive::Hklm || !raw.contains('%') {
        return None;
    }
    agreed(raw).err().map(|name| blk(BlockCode::Unsupported, format!("a machine-wide command uses %{name}%, whose value depends on the user")))
}

/// `machine_text_block` with the real environments.
pub fn user_dependent_block(hive: Hive, raw: &str) -> Option<Block> {
    machine_text_block(hive, raw, &crate::expand::expand_agreed)
}

/// Why the `shell` key of a file type (`safety::handler_base` accepts it) may not be removed whole, if it may not (docs/handlers.md, rules 1 and 2).
/// Rule 1: it has a verb, and every verb is one plain command line of a file inside `dir` that is gone; under HKLM the command must also mean the
/// same for every user (`machine_text_block`), no key of the tree may be owned by TrustedInstaller, and the file may not lie in a Windows component
/// folder. Rule 2: the same file type in every other Classes root has no verb or passes rule 1 too. Read only: keys are opened with KEY_READ,
/// nothing is run, loaded or resolved, and the disk is probed only for paths inside `dir`, never through the last link.
pub fn shell_problem(env: &Env, shell: &RegPath, dir: &Path) -> Option<Block> {
    let Some((i, base)) = crate::safety::handler_base(env, shell) else { return Some(blk(BlockCode::Unsupported, "not a file type's command shell")) };
    if let Some(b) = verbs_problem(env, shell, dir, false) {
        return Some(b);
    }
    let rel = format!(r"{base}\shell");
    env.classes.iter().enumerate().filter(|(j, _)| *j != i).find_map(|(_, other)| {
        verbs_problem(env, &other.child(&rel), dir, true).map(|b| match b.code {
            BlockCode::Unverifiable => b,
            _ => blk(BlockCode::SharedWithOtherApp, format!("the same file type has other commands in {}: {}", other.display(), b.detail)),
        })
    })
}

/// Rule 1 for one `shell` key. `absent_ok`: a missing key or one without a verb is fine (the other Classes roots). A read error is `Unverifiable`.
fn verbs_problem(env: &Env, key: &RegPath, dir: &Path, absent_ok: bool) -> Option<Block> {
    verbs_check(env, key, dir, absent_ok).unwrap_or_else(|e| Some(blk(BlockCode::Unverifiable, format!("cannot read {}: {e}", key.display()))))
}

/// Why a key of a shell tree may not be deleted because of who owns it: TrustedInstaller owns Windows' own file types; an owner that cannot be read
/// is `Unverifiable`. Pure.
pub fn owner_block(owner: io::Result<String>) -> Option<Block> {
    match owner {
        Ok(sid) if sid == crate::force::TRUSTED_INSTALLER => Some(blk(BlockCode::ProtectedRegistry, "the file type belongs to Windows (owned by TrustedInstaller)")),
        Ok(_) => None,
        Err(e) => Some(blk(BlockCode::Unverifiable, format!("cannot read the owner of a key: {e}"))),
    }
}

/// Whether `p` lies in a Windows component folder: under the Windows folder, or directly under a Program Files root in `Windows *` (Windows NT,
/// Defender, Mail, Media Player...), `WindowsPowerShell`, `WindowsApps` or `Internet Explorer`. Measured (docs/handlers.md): 130 of 140 HKLM shells
/// whose command lies there are owned by SYSTEM, not TrustedInstaller, so the owner check alone would not see them.
pub fn windows_component(env: &Env, p: &Path) -> bool {
    if same_or_inside(p, &env.folders.windows_dir) {
        return true;
    }
    let real = crate::safety::real_folders().as_ref().ok();
    let low = norm(p);
    env.folders.program_files.iter().chain(real.iter().flat_map(|r| &r.program_files)).any(|pf| {
        let root = format!("{}\\", norm(pf).trim_end_matches('\\'));
        low.strip_prefix(&root).and_then(|rest| rest.split('\\').next()).is_some_and(|c| c.starts_with("windows ") || ["internet explorer", "windowspowershell", "windowsapps"].contains(&c))
    })
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Protocol keys and ProgID keys (docs/protocols.md)
// ----------------------------------------------------------------------------------------------------------------------------------------

/// Pure rule of the values of a protocol key (`scheme`: has `URL Protocol`) or a ProgID key: only the default, `URL Protocol`, `EditFlags`,
/// `UseOriginalUrlEncoding` (scheme) or `FriendlyTypeName` (ProgID) in the registry types listed; any other value is a setting this code does not know.
pub fn type_values_problem(scheme: bool, values: &[(String, RegType)]) -> Option<Block> {
    let sz = |t: &RegType| matches!(t, RegType::REG_SZ | RegType::REG_EXPAND_SZ);
    for (n, t) in values {
        let ok = match n.to_ascii_lowercase().as_str() {
            "" => sz(t),
            "url protocol" => scheme && *t == RegType::REG_SZ,
            "editflags" => matches!(t, RegType::REG_DWORD | RegType::REG_BINARY),
            "useoriginalurlencoding" => scheme && *t == RegType::REG_DWORD,
            "friendlytypename" => !scheme && sz(t),
            _ => false,
        };
        if !ok {
            return Some(blk(BlockCode::Unsupported, format!("the key holds other settings ({})", clean(n))));
        }
    }
    None
}

/// The file an icon text names (`DefaultIcon` default): surrounding quotes and a trailing `,<index>` dropped. `None` for a bare name or anything that is
/// not a local absolute path. The environment is expanded by the caller. Pure.
pub fn icon_file(text: &str) -> Option<PathBuf> {
    let unquote = |s: &str| s.trim().trim_matches('"').trim().to_string();
    let cut = |s: String| match s.rsplit_once(',') {
        Some((head, tail)) if tail.trim().parse::<i32>().is_ok() => head.to_string(),
        _ => s,
    };
    let p = unquote(&cut(unquote(text)));
    (!p.is_empty() && is_local_abs(Path::new(&p))).then(|| PathBuf::from(p))
}

/// Whether a package of this user declares the URL scheme (`Capabilities\URLAssociations` of any `<package>\<app>` in the repository). A missing
/// repository is no package. Read only.
// shortcut: only the current user's package repository is read (not other users', not provisioned packages), measured on the owner's machine:
// 162 packages in 42 ms; upgrade: read the machine-wide package list too if a scheme of another user's package is ever offered.
pub fn package_declares(env: &Env, scheme: &str) -> io::Result<bool> {
    let missing = |e: &io::Error| e.kind() == io::ErrorKind::NotFound;
    let root = match registry::open(&env.package_repo, KEY_READ) {
        Ok(k) => k,
        Err(e) if missing(&e) => return Ok(false),
        Err(e) => return Err(e),
    };
    for pkg in root.enum_keys() {
        let pk = match root.open_subkey_with_flags(pkg?, KEY_READ) {
            Ok(k) => k,
            Err(e) if missing(&e) => continue,
            Err(e) => return Err(e),
        };
        for app in pk.enum_keys() {
            match pk.open_subkey_with_flags(format!(r"{}\Capabilities\URLAssociations", app?), KEY_READ) {
                Ok(u) => {
                    for v in u.enum_values() {
                        if v?.0.eq_ignore_ascii_case(scheme) {
                            return Ok(true);
                        }
                    }
                }
                Err(e) if missing(&e) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(false)
}

/// Why a protocol key or a ProgID key (`safety::type_base` accepts it) may not be removed whole, if it may not (docs/protocols.md, rule 2). Read only;
/// every read error is `Unverifiable`. A key with `URL Protocol` is judged as a protocol, any other as a ProgID.
// shortcut: a protocol or ProgID key is offered only with a dangling shell and no other value, subkey or foreign icon; anything else falls back to the
// shell row; upgrade per value if a measurement shows dangling keys that carry it (docs/protocols.md).
pub fn type_problem(env: &Env, key: &RegPath, dir: &Path) -> Option<Block> {
    let Some((i, base)) = crate::safety::type_base(env, key) else { return Some(blk(BlockCode::Unsupported, "not a protocol or file type key")) };
    type_check(env, key, dir, &base, None).unwrap_or_else(|e| Some(blk(BlockCode::Unverifiable, format!("cannot read {}: {e}", key.display())))).or_else(|| {
        // 5. The same name in every other Classes root: absent, or as dangling as this one (HKCR merges the roots: a live twin is another registration).
        env.classes.iter().enumerate().filter(|(j, _)| *j != i).find_map(|(_, other)| {
            let twin = other.child(&base);
            match type_check(env, &twin, dir, &base, Some(i)) {
                Ok(None) => None,
                Ok(Some(b)) if b.code == BlockCode::Unverifiable => Some(b),
                Ok(Some(b)) => Some(blk(BlockCode::SharedWithOtherApp, format!("another registration of {base} in {} still exists: {}", other.display(), b.detail))),
                Err(e) => Some(blk(BlockCode::Unverifiable, format!("cannot read {}: {e}", twin.display()))),
            }
        })
    })
}

/// Steps 0 to 4 and 6 of the rule for one key. `twin_of`: the key is the same name in another root, judged as a twin: absent is fine, no scheme, package
/// or owner rule. A missing key is `NotFound` for the primary and `Ok(None)` for a twin.
fn type_check(env: &Env, key: &RegPath, dir: &Path, base: &str, twin_of: Option<usize>) -> io::Result<Option<Block>> {
    let k = match registry::open(key, KEY_READ) {
        Ok(k) => k,
        Err(e) if twin_of.is_some() && e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let values = k.enum_values().map(|r| r.map(|(n, v)| (n, v.vtype))).collect::<io::Result<Vec<_>>>()?;
    let scheme = values.iter().any(|(n, _)| n.eq_ignore_ascii_case("URL Protocol"));
    if scheme && twin_of.is_none() && crate::safety::system_scheme(base) {
        return Ok(Some(blk(BlockCode::ProtectedRegistry, "a scheme Windows and many programs share")));
    }
    if let Some(b) = type_values_problem(scheme, &values) {
        return Ok(Some(b));
    }
    if !scheme && read_string(&k, "FriendlyTypeName", false).is_some_and(|t| t.trim_start().starts_with('@')) {
        return Ok(Some(blk(BlockCode::Unsupported, "the file type's name is a Windows resource")));
    }
    let subs = k.enum_keys().collect::<io::Result<Vec<String>>>()?;
    if let Some(s) = subs.iter().find(|s| !s.eq_ignore_ascii_case("shell") && !s.eq_ignore_ascii_case("DefaultIcon")) {
        return Ok(Some(blk(BlockCode::Unsupported, format!("the key holds {}", clean(s)))));
    }
    if !subs.iter().any(|s| s.eq_ignore_ascii_case("shell")) {
        return Ok(Some(blk(BlockCode::Unsupported, "no command")));
    }
    let shell = key.child("shell");
    let shell_block = if twin_of.is_some() { verbs_problem(env, &shell, dir, false) } else { shell_problem(env, &shell, dir) };
    if shell_block.is_some() {
        return Ok(shell_block);
    }
    let icon = key.child("DefaultIcon");
    if subs.iter().any(|s| s.eq_ignore_ascii_case("DefaultIcon"))
        && let Some(b) = icon_problem(env, &icon, dir, twin_of.is_none())?
    {
        return Ok(Some(b));
    }
    if twin_of.is_none() {
        if scheme && package_declares(env, base)? {
            return Ok(Some(blk(BlockCode::SharedWithOtherApp, format!("a Store app also registers the {base} protocol"))));
        }
        if key.hive == Hive::Hklm
            && let Some(b) = owner_block(registry::key_owner(&k))
        {
            return Ok(Some(b));
        }
    }
    Ok(None)
}

/// Why an extension key (`safety::ext_base`) or its default value may not be removed, if it may not (docs/protocols.md, rule 2b). The default `P` names a
/// file type; every Classes root must hold no `P`, or a `P` that passes `type_problem` (it is as dangling as the one this extension belongs to). `whole`:
/// the key goes with its subkey, so it may hold nothing but the default and an `OpenWithProgids` that lists only `P`, and the same extension in another
/// root must be absent or name `P` too; otherwise only the default value goes and the rest of the key stays. HKLM: not owned by TrustedInstaller.
// shortcut: an extension that cannot go whole loses only its default value, and UserChoice and other extensions' `OpenWithProgids` values are never
// touched; upgrade: none needed, Windows owns UserChoice (docs/protocols.md).
pub fn ext_problem(env: &Env, key: &RegPath, whole: bool, dir: &Path) -> Option<Block> {
    ext_check(env, key, whole, dir).unwrap_or_else(|e| Some(blk(BlockCode::Unverifiable, format!("cannot read {}: {e}", key.display()))))
}

fn ext_check(env: &Env, key: &RegPath, whole: bool, dir: &Path) -> io::Result<Option<Block>> {
    let Some((i, ext)) = crate::safety::ext_base(env, key) else { return Ok(Some(blk(BlockCode::Unsupported, "not an extension key"))) };
    let k = registry::open(key, KEY_READ)?;
    let progid = read_string(&k, "", false).map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    let Some(p) = progid else { return Ok(Some(blk(BlockCode::Unsupported, "the extension names no file type"))) };
    for root in &env.classes {
        let pk = root.child(&p);
        if crate::safety::type_base(env, &pk).is_none() {
            return Ok(Some(blk(BlockCode::Unsupported, format!("the extension names {}, which is no plain file type name", clean(&p)))));
        }
        if registry::exists(&pk)
            && let Some(b) = type_problem(env, &pk, dir)
        {
            return Ok(Some(match b.code {
                BlockCode::Unverifiable => b,
                _ => blk(BlockCode::SharedWithOtherApp, format!("the extension's file type {} still has commands", clean(&p))),
            }));
        }
    }
    if key.hive == Hive::Hklm
        && let Some(b) = owner_block(registry::key_owner(&k))
    {
        return Ok(Some(b));
    }
    if !whole {
        return Ok(None);
    }
    let values = k.enum_values().map(|r| r.map(|(n, v)| (n, v.vtype))).collect::<io::Result<Vec<_>>>()?;
    if let Some((n, _)) = values.iter().find(|(n, t)| !n.is_empty() || *t != RegType::REG_SZ) {
        return Ok(Some(blk(BlockCode::Unsupported, format!("the extension holds other settings ({})", clean(n)))));
    }
    for s in k.enum_keys().collect::<io::Result<Vec<String>>>()? {
        if !s.eq_ignore_ascii_case("OpenWithProgids") {
            return Ok(Some(blk(BlockCode::Unsupported, format!("the extension holds {}", clean(&s)))));
        }
        let ow = k.open_subkey_with_flags(&s, KEY_READ)?;
        let names = ow.enum_values().map(|r| r.map(|(n, _)| n)).collect::<io::Result<Vec<_>>>()?;
        if ow.enum_keys().next().is_some() || names.iter().any(|n| !n.eq_ignore_ascii_case(&p)) {
            return Ok(Some(blk(BlockCode::SharedWithOtherApp, "another program is offered in Open with for this extension")));
        }
        if key.hive == Hive::Hklm
            && let Some(b) = owner_block(registry::key_owner(&ow))
        {
            return Ok(Some(b));
        }
    }
    // The same extension in another root: absent, or naming the same file type (HKCR merges the roots).
    for other in env.classes.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, r)| r) {
        match registry::open(&other.child(&ext), KEY_READ) {
            Ok(o) => {
                if read_string(&o, "", false).is_some_and(|d| !d.trim().eq_ignore_ascii_case(&p)) {
                    return Ok(Some(blk(BlockCode::SharedWithOtherApp, format!("the extension names another file type in {}", other.display()))));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// The `DefaultIcon` key: no subkey, no named value, its default names a full path inside `dir` (the file may be there or not).
fn icon_problem(env: &Env, icon: &RegPath, dir: &Path, owner: bool) -> io::Result<Option<Block>> {
    let k = registry::open(icon, KEY_READ)?;
    if k.enum_keys().next().is_some() || k.enum_values().map(|r| r.map(|(n, _)| n)).collect::<io::Result<Vec<_>>>()?.iter().any(|n| !n.is_empty()) {
        return Ok(Some(blk(BlockCode::Unsupported, "the icon key holds more than its default value")));
    }
    if owner && icon.hive == Hive::Hklm && let Some(b) = owner_block(registry::key_owner(&k)) {
        return Ok(Some(b));
    }
    let raw = read_string(&k, "", false).unwrap_or_default();
    if let Some(b) = user_dependent_block(icon.hive, &raw) {
        return Ok(Some(b));
    }
    let Some(p) = icon_file(&expand_env(&raw)) else { return Ok(Some(blk(BlockCode::Unsupported, "the icon names no full path"))) };
    let shown = clean(&p.to_string_lossy());
    if windows_component(env, &p) {
        return Ok(Some(blk(BlockCode::ProtectedPath, format!("the icon is {shown} in a Windows component folder"))));
    }
    if !hits(&p, dir, true) {
        return Ok(Some(blk(BlockCode::SharedWithOtherApp, format!("the icon is {shown} outside the program's folder"))));
    }
    Ok(None)
}

fn verbs_check(env: &Env, key: &RegPath, dir: &Path, absent_ok: bool) -> io::Result<Option<Block>> {
    let sk = match registry::open(key, KEY_READ) {
        Ok(k) => k,
        Err(e) if absent_ok && e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let subkeys = |k: &RegKey| k.enum_keys().collect::<io::Result<Vec<String>>>();
    let value_names = |k: &RegKey| k.enum_values().map(|r| r.map(|(n, _)| n)).collect::<io::Result<Vec<String>>>();
    let mut verbs = subkeys(&sk)?;
    if verbs.is_empty() {
        return Ok((!absent_ok).then(|| blk(BlockCode::Unsupported, "no command left")));
    }
    // the owner of each key of the tree is read for the shell's own root only (the other roots are looked at for commands)
    let owned = |k: &RegKey| if absent_ok { None } else { owner_block(registry::key_owner(k)) };
    if let Some(b) = owned(&sk) {
        return Ok(Some(b));
    }
    verbs.sort_by_key(|v| v.to_lowercase());
    for verb in verbs {
        let vk = sk.open_subkey_with_flags(&verb, KEY_READ)?;
        if let Some(b) = owned(&vk) {
            return Ok(Some(b));
        }
        let subs = subkeys(&vk)?;
        if value_names(&vk)?.iter().any(|n| COM_VERB_VALUES.iter().any(|c| c.eq_ignore_ascii_case(n))) || subs.iter().any(|s| !s.eq_ignore_ascii_case("command")) {
            return Ok(Some(blk(BlockCode::Unsupported, "a menu entry runs through a COM handler or a submenu")));
        }
        if subs.is_empty() {
            return Ok(Some(blk(BlockCode::Unsupported, "a menu entry has no command line")));
        }
        let ck = vk.open_subkey_with_flags("command", KEY_READ)?;
        if let Some(b) = owned(&ck) {
            return Ok(Some(b));
        }
        if !subkeys(&ck)?.is_empty() || value_names(&ck)?.iter().any(|n| !n.is_empty()) {
            return Ok(Some(blk(BlockCode::Unsupported, "a command with extra values (a Windows Installer descriptor or a COM handler)")));
        }
        // REG_SZ and REG_EXPAND_SZ alike; the raw text is judged first (HKLM: it must mean the same for every user), then expanded as the reader does
        let Some(raw) = read_string(&ck, "", false).filter(|c| !c.trim().is_empty()) else {
            return Ok(Some(blk(BlockCode::Unsupported, "a menu entry has no command line")));
        };
        if !absent_ok && let Some(b) = user_dependent_block(key.hive, &raw) {
            return Ok(Some(b));
        }
        let cmd = expand_env(&raw);
        // The program test is the one `Finder::command` uses; only paths inside `dir` are probed, never through their last link.
        let found = |p: &Path| hits(p, dir, true) && fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
        let Some(p) = program_of(&cmd, &found) else { return Ok(Some(blk(BlockCode::SharedWithOtherApp, "a command runs no file"))) };
        let shown = clean(&p.to_string_lossy());
        if !hits(&p, dir, true) {
            return Ok(Some(blk(BlockCode::SharedWithOtherApp, format!("a command runs {shown} outside the program's folder"))));
        }
        if !absent_ok && windows_component(env, &p) {
            return Ok(Some(blk(BlockCode::ProtectedPath, format!("a command runs {shown} in a Windows component folder"))));
        }
        if !matches!(fs::symlink_metadata(&p), Err(e) if e.kind() == io::ErrorKind::NotFound) {
            return Ok(Some(blk_at(BlockCode::AppStillInstalled, format!("a command runs {shown} of the program, which is still there"), &p)));
        }
    }
    Ok(None)
}

/// A path text a place holds, as `collect_all` hands it over.
pub(crate) struct Collected {
    pub kind: RefKind,
    /// The key or rule it came from, for the report's own use only.
    pub place: String,
    pub text: String,
}

/// Every path text of the firewall, handler (command and `DefaultIcon`), COM and event-source places, unmatched and uncapped, for the orphans report
/// (docs/orphans.md): no target, no probe, no disk access at all. The second value counts the places (root keys) that could not be read whole.
/// `find` and `find_no_disk` are unchanged.
pub(crate) fn collect_all(env: &Env) -> (Vec<Collected>, usize, References) {
    let mut f = Finder::new(Path::new(""), true, &env.folders.windows_dir, &no_disk);
    f.collect = Some(vec![]);
    f.firewall(&env.firewall_rules);
    for r in &env.firewall_policy {
        f.firewall(r);
    }
    for r in &env.classes {
        f.handlers(r);
    }
    for r in &env.clsid {
        f.com(r, None);
    }
    f.events(&env.event_log);
    let (got, failed) = (f.collect.take().unwrap_or_default(), f.failed_roots);
    (got, failed, f.finish())
}

/// A registry text that passed the substring filter. Parsing, path checks and disk
/// probes still happen on the caller, in root order and under one shared hard cap.
struct ComServer {
    key: RegPath,
    label: String,
    text: String,
    command: bool,
}

fn find_with(env: &Env, target: &Path, folder: bool, probe: Probe, readers: usize) -> References {
    if !is_local_abs(target) || is_drive_root(target) {
        return References::default();
    }
    let windows = &env.folders.windows_dir;
    let mut f = Finder::new(target, folder, windows, probe);
    std::thread::scope(|scope| {
        // Keep only a few matches in flight per view, even for a very broad target.
        // On spawn failure that view is read inline. Dropping a receiver stops its sender.
        let mut jobs = env.clsid.iter().take(readers).map(|root| {
            let (send, receive) = sync_channel(16);
            std::thread::Builder::new().spawn_scoped(scope, move || {
                let mut reader = Finder::new(target, folder, windows, &no_disk);
                reader.com(root, Some(&send));
                (reader.unchecked, reader.dropped_keys)
            }).ok().map(|job| (receive, job))
        }).collect::<Vec<_>>().into_iter();

        f.firewall(&env.firewall_rules);
        // After the local store so a policy rule never crowds out a local one.
        for r in &env.firewall_policy {
            f.firewall(r);
        }
        for r in &env.classes {
            f.handlers(r);
        }
        for root in &env.clsid {
            let Some((receive, job)) = jobs.next().flatten() else {
                f.com(root, None);
                continue;
            };
            for server in receive {
                f.server(server);
            }
            let (unchecked, dropped) = job.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
            f.append_unchecked(unchecked, dropped);
        }
    });
    f.events(&env.event_log);
    f.finish()
}

struct Finder<'a> {
    target: &'a Path,
    folder: bool,
    needle: String,
    windows_dir: &'a Path,
    probe: Probe<'a>,
    found: Vec<Reference>,
    unchecked: Vec<Unchecked>,
    /// Matches per kind so far, past the hard cap included.
    matched: BTreeMap<RefKind, usize>,
    dropped: usize,
    dropped_keys: usize,
    /// Collect-all mode (`collect_all`): every path text is kept instead of matched against the target.
    collect: Option<Vec<Collected>>,
    /// Root keys that could not be opened (not "missing"): the collect-all result is then incomplete.
    failed_roots: usize,
}

impl<'a> Finder<'a> {
    fn new(target: &'a Path, folder: bool, windows_dir: &'a Path, probe: Probe<'a>) -> Self {
        Finder { target, folder, needle: norm(target), windows_dir, probe, found: vec![], unchecked: vec![], matched: BTreeMap::new(), dropped: 0, dropped_keys: 0, collect: None, failed_roots: 0 }
    }

    /// A missing key is empty; any other error lists the key as not checked (at most MAX_UNCHECKED, the rest counted).
    fn opened(&mut self, kind: RefKind, key: impl FnOnce() -> RegPath, r: io::Result<RegKey>) -> Option<RegKey> {
        match r {
            Ok(k) => Some(k),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => {
                if self.unchecked.len() < MAX_UNCHECKED {
                    self.unchecked.push(Unchecked { kind, key: key(), denied: e.kind() == io::ErrorKind::PermissionDenied, detail: e.to_string() });
                } else {
                    self.dropped_keys += 1;
                }
                None
            }
        }
    }

    fn open(&mut self, kind: RefKind, key: &RegPath) -> Option<RegKey> {
        let r = registry::open(key, KEY_READ);
        self.failed_roots += usize::from(matches!(&r, Err(e) if e.kind() != io::ErrorKind::NotFound));
        self.opened(kind, || key.clone(), r)
    }

    /// `rel` below an open key; the WOW64 view is the parent's.
    fn sub(&mut self, kind: RefKind, parent: &RegKey, at: &RegPath, rel: &str) -> Option<RegKey> {
        self.opened(kind, || at.child(rel), parent.open_subkey_with_flags(rel, KEY_READ))
    }

    /// The cheap filter before any parsing or disk call: the text names the target and is not over the cap.
    fn wanted(&self, text: &str) -> bool {
        text.len() <= MAX_TEXT && squash(text).contains(&self.needle)
    }

    /// `wanted`, or in collect-all mode: keep the text (with where it came from) and say no, so the caller goes on to the next record.
    fn see(&mut self, kind: RefKind, place: impl FnOnce() -> String, text: &str) -> bool {
        match &mut self.collect {
            Some(c) => {
                c.push(Collected { kind, place: place(), text: text.to_string() });
                false
            }
            None => self.wanted(text),
        }
    }

    fn add(&mut self, kind: RefKind, key: RegPath, value: &str, label: &str, path: PathBuf) {
        if !hits(&path, self.target, self.folder) {
            return;
        }
        let n = self.matched.entry(kind).or_default();
        *n += 1;
        if *n > HARD_CAP {
            self.dropped += 1;
            return;
        }
        let missing = matches!((self.probe)(&path), Err(e) if e.kind() == io::ErrorKind::NotFound);
        self.found.push(Reference { kind, key, value: value.to_string(), label: clean(label), path, missing });
    }

    fn command(&mut self, kind: RefKind, key: RegPath, value: &str, label: &str, text: &str) {
        let (target, folder, probe) = (self.target, self.folder, self.probe);
        // Only paths inside the target are ever looked at on disk, and never through their last link.
        if let Some(p) = program_of(text, &|p: &Path| hits(p, target, folder) && probe(p).is_ok_and(|file| file)) {
            self.add(kind, key, value, label, p);
        }
    }

    // shortcut: the firewall's local store and the Group Policy and MDM stores (`firewall_policy`), read as their rule strings; the app-isolation and
    // service-hardening stores are not read, `@` resource names are shown raw, and %VAR% expands with our environment.
    fn firewall(&mut self, root: &RegPath) {
        let Some(k) = self.open(RefKind::Firewall, root) else { return };
        for (id, v) in k.enum_values().flatten() {
            let Some(rule) = registry::raw_text(&v) else { continue };
            let Some(app) = rule_field(&rule, "App") else { continue };
            let app = if app.contains('%') { expand_env(app) } else { app.to_string() };
            if self.see(RefKind::Firewall, || id.clone(), &app) {
                let label = rule_field(&rule, "Name").unwrap_or(&id).to_string();
                self.add(RefKind::Firewall, root.clone(), &id, &label, PathBuf::from(app.trim().trim_matches('"').trim()));
            }
        }
    }

    // shortcut: handlers are `<key>\shell\<verb>\command` of every Classes key plus Applications\*, SystemFileAssociations\* and Directory\Background;
    // DelegateExecute verbs, DefaultIcon, OpenWithProgids, UserChoice and the extension keys that only name a ProgID are not read.
    fn handlers(&mut self, root: &RegPath) {
        let Some(k) = self.open(RefKind::Handler, root) else { return };
        let mut bases: Vec<String> = vec![];
        for n in k.enum_keys().flatten().collect::<Vec<_>>() {
            if n.eq_ignore_ascii_case("CLSID") || n.eq_ignore_ascii_case("Wow6432Node") {
                continue;
            }
            if (n.eq_ignore_ascii_case("Applications") || n.eq_ignore_ascii_case("SystemFileAssociations"))
                && let Some(sub) = self.sub(RefKind::Handler, &k, root, &n)
            {
                bases.extend(sub.enum_keys().flatten().map(|c| format!(r"{n}\{c}")));
            }
            bases.push(n);
        }
        // The menu of a folder's empty space sits one level deeper than the other verbs.
        bases.push(r"Directory\Background".to_string());
        for b in bases {
            if self.collect.is_some() {
                // collect-all also reads the file type's icon: a handler's `DefaultIcon` names a file of the program
                let rel = format!(r"{b}\DefaultIcon");
                if let Some(ik) = self.sub(RefKind::Handler, &k, root, &rel)
                    && let Some(t) = read_string(&ik, "", true)
                {
                    self.see(RefKind::Handler, || rel.clone(), &t);
                }
            }
            let shell = format!(r"{b}\shell");
            let Some(sk) = self.sub(RefKind::Handler, &k, root, &shell) else { continue };
            for verb in sk.enum_keys().flatten().collect::<Vec<_>>() {
                let rel = format!(r"{shell}\{verb}\command");
                let Some(ck) = self.sub(RefKind::Handler, &k, root, &rel) else { continue };
                let Some(cmd) = read_string(&ck, "", true) else { continue };
                if self.see(RefKind::Handler, || format!("{b} ({verb})"), &cmd) {
                    self.command(RefKind::Handler, root.child(&rel), "", &format!("{b} ({verb})"), &cmd);
                }
            }
        }
    }

    // Merge before the final sort. A later view cannot take an earlier unreadable key's slot.
    fn append_unchecked(&mut self, rows: Vec<Unchecked>, dropped: usize) {
        self.unchecked.extend(rows);
        self.dropped_keys += dropped + self.unchecked.len().saturating_sub(MAX_UNCHECKED);
        self.unchecked.truncate(MAX_UNCHECKED);
    }

    fn server(&mut self, row: ComServer) {
        if row.command {
            self.command(RefKind::Com, row.key, "", &row.label, &row.text);
        } else {
            self.add(RefKind::Com, row.key, "", &row.label, PathBuf::from(row.text.trim().trim_matches('"').trim()));
        }
    }

    // shortcut: COM servers are the default values of InprocServer32 and LocalServer32 only; CodeBase (.NET), InprocHandler32, AppID and TypeLib
    // paths are not read (TypeLib: 23 references in 5 programs on the owner's machine, 15 to files that are gone).
    fn com(&mut self, root: &RegPath, sink: Option<&SyncSender<ComServer>>) {
        let Some(k) = self.open(RefKind::Com, root) else { return };
        for n in k.enum_keys().flatten().collect::<Vec<_>>() {
            for (server, command) in [("InprocServer32", false), ("LocalServer32", true)] {
                let rel = format!(r"{n}\{server}");
                let Some(sk) = self.sub(RefKind::Com, &k, root, &rel) else { continue };
                let Some(raw) = read_string(&sk, "", false) else { continue };
                let text = if root.view == View::V32 { wow32(&raw, self.windows_dir) } else { expand_env(&raw) };
                if !self.see(RefKind::Com, || format!("{n}\\{server}"), &text) {
                    continue;
                }
                let class = k.open_subkey_with_flags(&n, KEY_READ).ok().and_then(|c| read_string(&c, "", false)).unwrap_or_default();
                let label = format!("{n} {class}");
                let row = ComServer { key: root.child(&rel), label: clean(label.trim()), text, command };
                if let Some(send) = sink {
                    if send.send(row).is_err() {
                        return;
                    }
                } else {
                    self.server(row);
                }
            }
        }
    }

    // shortcut: event sources are the message files of classic EventLog\<log>\<source> keys; manifest publishers (WINEVT\Publishers, 2,074 on the
    // owner's machine, none into a program folder) are not read.
    fn events(&mut self, root: &RegPath) {
        let Some(k) = self.open(RefKind::EventSource, root) else { return };
        let logs: Vec<String> = k.enum_keys().flatten().filter(|l| !SKIPPED_LOGS.iter().any(|s| s.eq_ignore_ascii_case(l))).collect();
        for log in logs {
            let Some(lk) = self.sub(RefKind::EventSource, &k, root, &log) else { continue };
            let at = root.child(&log);
            for src in lk.enum_keys().flatten().collect::<Vec<_>>() {
                let Some(sk) = self.sub(RefKind::EventSource, &lk, &at, &src) else { continue };
                for value in EVENT_VALUES {
                    let Some(text) = read_string(&sk, value, true) else { continue };
                    if !self.see(RefKind::EventSource, || format!("{log}\\{src}"), &text) {
                        continue;
                    }
                    let mut seen: Vec<String> = vec![];
                    for p in list_paths(&text) {
                        if !seen.contains(&norm(&p)) {
                            seen.push(norm(&p));
                            self.add(RefKind::EventSource, at.child(&src), value, &format!(r"{log}\{src}"), p);
                        }
                    }
                }
            }
        }
    }

    fn finish(self) -> References {
        finish_report(self.found, self.unchecked, self.dropped, self.dropped_keys)
    }
}

fn finish_report(mut found: Vec<Reference>, mut unchecked: Vec<Unchecked>, mut dropped: usize, dropped_keys: usize) -> References {
    found.sort_by_cached_key(|r| (r.kind, r.key.display().to_lowercase(), r.value.to_lowercase(), norm(&r.path)));
    let mut per: BTreeMap<RefKind, usize> = BTreeMap::new();
    found.retain(|r| {
        let n = per.entry(r.kind).or_default();
        *n += 1;
        dropped += usize::from(*n > MAX_PER_KIND);
        *n <= MAX_PER_KIND
    });
    unchecked.sort_by_cached_key(|u| (u.kind, u.key.display().to_lowercase()));
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    References { found, unchecked, dropped: count(dropped), dropped_keys: count(dropped_keys), error: None }
}

#[cfg(test)]
mod measurement;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::HashSet;

    /// A fake file system for `program_of`: only these files exist; probing a non-local path fails the test.
    fn fs(files: &[&str]) -> impl Fn(&Path) -> bool {
        let set: HashSet<String> = files.iter().map(|f| f.to_lowercase()).collect();
        move |p: &Path| {
            assert!(is_local_abs(p), "exists() called with a non-local path: {}", p.display());
            set.contains(&p.to_string_lossy().to_lowercase())
        }
    }

    fn prog(cmd: &str, files: &[&str]) -> Option<String> {
        program_of(cmd, &fs(files)).map(|p| p.to_string_lossy().to_string())
    }

    #[test]
    fn run_requires_a_literal_first_exe() {
        for cmd in [r"C:\a.exe", "  C:\\a.exe\t/x", r#""C:\a.exe" -x"#] {
            assert_eq!(run_exe(cmd), Some(r"C:\a.exe"));
        }
        for cmd in [r"C:\a b\a.exe", r#""C:\a b\a.exe"x"#, r#""C:\a.exe"#, r"%TEMP%\a.exe", "C:\\a.exe\0ignored", r"a.cmd", r""] {
            assert_eq!(run_exe(cmd), None, "{cmd}");
        }
        assert_eq!(run_exe(&format!(r"C:\a.exe {}", "x".repeat(MAX_TEXT))), None);
    }

    #[test]
    fn missing_key_file_needs_plain_parents() {
        let d = tempfile::tempdir().unwrap();
        let base = crate::paths::canonical(d.path()).unwrap();
        let target = base.join("real");
        let link = base.join("redirect");
        std::fs::create_dir(&target).unwrap();
        crate::paths::make_junction(&link, &target).unwrap();
        assert!(missing_key_file(&target.join("absent.exe")));
        assert!(!missing_key_file(&link.join("absent.exe")));
        std::fs::remove_dir(&target).unwrap();
        assert!(!missing_key_file(&link.join("absent.exe")));
        std::fs::remove_dir(&link).unwrap();
    }

    #[test]
    fn program_of_table() {
        let s = |x: &str| Some(x.to_string());
        assert_eq!(prog(r#""C:\PF\A\a.exe" "%1""#, &[]), s(r"C:\PF\A\a.exe"), "quoted: the file need not exist");
        assert_eq!(prog(r"C:\Program Files\A B\a.exe %1", &[r"C:\Program Files\A B\a.exe"]), s(r"C:\Program Files\A B\a.exe"), "unquoted, existing");
        assert_eq!(prog(r"C:\Program Files\A B\a.exe %1", &[]), s(r"C:\Program Files\A B\a.exe"), "unquoted and gone: cut after the extension");
        assert_eq!(prog(r"C:\Program Files\A\a.exe -x", &[r"C:\Program.exe", r"C:\Program Files\A\a.exe"]), s(r"C:\Program Files\A\a.exe"), "the longest existing prefix");
        assert_eq!(prog(r"C:\PF\A\tool --x", &[]), s(r"C:\PF\A\tool --x"), "no extension and nothing exists: the whole text");
        assert_eq!(prog(r#"rundll32.exe "C:\X Y\a.dll",Run %1"#, &[]), s(r"C:\X Y\a.dll"));
        assert_eq!(prog(r"C:\Windows\System32\rundll32.exe C:\X\a.dll,Run", &[]), s(r"C:\X\a.dll"));
        assert_eq!(prog(r#""C:\Windows\System32\RUNDLL32.EXE" C:\Program Files\X\a.dll,Run"#, &[]), s(r"C:\Program Files\X\a.dll"), "unquoted DLL up to the comma");
        assert_eq!(prog("rundll32.exe", &[]), None);
        assert_eq!(prog(r#"msiexec.exe /i "C:\X Y\a.msi" /qn"#, &[]), s(r"C:\X Y\a.msi"));
        assert_eq!(prog(r"C:\Windows\System32\msiexec.exe /package C:\X\a.msi", &[]), s(r"C:\X\a.msi"));
        assert_eq!(prog("msiexec /x {8B1E2B3A-0000-4C4C-9999-ABCDEF012345}", &[]), None, "a product code is not a file");
        for bad in ["", "   ", "\"", "\"\"", r#""C:\PF\A\a.exe"#, r#"rundll32.exe "C:\x"#, r#"msiexec /i "C:\x"#] {
            assert_eq!(prog(bad, &[]), None, "{bad:?}");
        }
        assert_eq!(prog(r"\\srv\share\a.exe /x", &[]), s(r"\\srv\share\a.exe"), "returned but never probed; hits() refuses it");
        assert_eq!(prog("a.exe /x", &[]), s("a.exe"), "relative: returned but never probed");
    }

    #[test]
    fn hits_table() {
        let d = Path::new(r"C:\PF\App");
        let f = |p: &str| hits(Path::new(p), d, true);
        assert!(f(r"C:\PF\App\a.exe") && f(r"c:/pf/APP/sub/a.dll") && f(r"C:\PF\App") && f(r"C:\\PF\\App\\a.exe"));
        assert!(!f(r"C:\PF\App2\a.exe"), "a name prefix is not containment");
        assert!(!f(r"C:\PF\App\..\Other\a.exe"), "dot-dot leaves the folder");
        assert!(!f(r"\\srv\C$\PF\App\a.exe") && !f(r"PF\App\a.exe") && !f(""), "UNC, relative and empty never match");
        let file = Path::new(r"C:\PF\App\a.exe");
        let g = |p: &str| hits(Path::new(p), file, false);
        assert!(g(r"c:\pf\app\A.EXE"));
        assert!(!g(r"C:\PF\App\b.exe") && !g(r"C:\PF\App\a.exe.bak") && !g(r"C:\PF\App"), "a file target matches only itself");
    }

    #[test]
    fn rule_field_table() {
        let r = r"v2.31|Action=Allow|Active=TRUE|Dir=In|Protocol=6|App=C:\PF\A\a.exe|Name=A rule|";
        assert_eq!(rule_field(r, "App"), Some(r"C:\PF\A\a.exe"));
        assert_eq!(rule_field(r, "Name"), Some("A rule"));
        assert_eq!(rule_field(r"v2.31|app=C:\x.exe|", "App"), Some(r"C:\x.exe"), "any case");
        assert_eq!(rule_field(r"v2.31|App=C:\a=b\x.exe|", "App"), Some(r"C:\a=b\x.exe"), "an = inside the value");
        assert_eq!(rule_field(r"v2.31|App=C:\1.exe|App=C:\2.exe|", "App"), Some(r"C:\1.exe"), "the first one");
        assert_eq!(rule_field(r"v2.31|Application=C:\x.exe|Name=App=C:\y.exe|", "App"), None, "only the App field");
        for blank in [r"v2.31|App=|", r"v2.31|App=   |", "", "no fields at all"] {
            assert_eq!(rule_field(blank, "App"), None, "{blank:?}");
        }
    }

    #[test]
    fn wow32_table() {
        let w = Path::new(r"C:\Windows");
        let pf86 = std::env::var("ProgramFiles(x86)").unwrap();
        let cpf86 = std::env::var("CommonProgramFiles(x86)").unwrap();
        assert_eq!(wow32(r"%ProgramFiles%\A\a.dll", w), format!(r"{pf86}\A\a.dll"));
        assert_eq!(wow32(r"%programfiles%\A\a.dll", w), format!(r"{pf86}\A\a.dll"), "any case");
        assert_eq!(wow32(r"%CommonProgramFiles%\A\a.dll", w), format!(r"{cpf86}\A\a.dll"));
        assert_eq!(wow32(r#""c:\windows\system32\a.exe" -x"#, w), r#""C:\Windows\SysWOW64\a.exe" -x"#);
        assert_eq!(wow32(r"C:\Windows\System32Extra\a.dll", w), r"C:\Windows\System32Extra\a.dll", "only the System32 folder itself");
        assert_eq!(wow32(r"C:\Program Files\A\a.dll", w), r"C:\Program Files\A\a.dll", "a literal path is not redirected");
        assert_eq!(wow32("shell32.dll", w), "shell32.dll");
    }

    #[test]
    fn lists_labels_and_the_prefilter() {
        assert_eq!(list_paths(r#"C:\a.dll; "C:\b c\d.dll" ;;"#), vec![PathBuf::from(r"C:\a.dll"), PathBuf::from(r"C:\b c\d.dll")]);
        assert!(list_paths("").is_empty() && list_paths(" ; ").is_empty());
        assert_eq!(clean("a\u{7}b\nc\td"), "abcd");
        assert_eq!(clean(&"x".repeat(500)).chars().count(), LABEL_MAX);
        let probe = |_: &Path| -> io::Result<bool> { panic!("the prefilter never looks at the disk") };
        let f = Finder::new(Path::new(r"C:\PF\App"), true, Path::new(r"C:\Windows"), &probe);
        assert!(f.wanted(r#""C:\PF\App\a.exe" %1"#) && f.wanted(r"C:\\PF\\App\\a.exe") && f.wanted("c:/pf/app/a.exe"));
        assert!(!f.wanted(r"C:\PF\Other\a.exe") && !f.wanted(&format!(r"C:\PF\App\{}", "x".repeat(MAX_TEXT))));
    }

    /// The probe panics on any path outside the target: the parser and the records never touch the disk elsewhere.
    #[test]
    fn disk_is_touched_only_inside_the_target() {
        let target = Path::new(r"C:\Program Files\App");
        let probe = |p: &Path| -> io::Result<bool> {
            assert!(hits(p, target, true), "looked at outside the target: {}", p.display());
            if norm(p) == norm(Path::new(r"C:\Program Files\App\a.exe")) { Ok(true) } else { Err(io::ErrorKind::NotFound.into()) }
        };
        let mut f = Finder::new(target, true, Path::new(r"C:\Windows"), &probe);
        let key = RegPath::new(Hive::Hkcu, View::V64, "K");
        for cmd in [r"\\srv\share\a.exe /x", r"C:\Other\a.exe", r"C:\Program Files\App\..\..\x.exe", r"C:\Program Files\App\a.exe -x", r#""C:\Program Files\App\gone.exe" %1"#] {
            f.command(RefKind::Handler, key.clone(), "", cmd, cmd);
        }
        for p in [r"\\srv\share\x.dll", r"C:\Other\x.dll", r"C:\Program Files\App\..\..\x.dll", r"C:\Program Files\App\x.dll"] {
            f.add(RefKind::Com, key.clone(), "", p, PathBuf::from(p));
        }
        let got: Vec<(String, bool)> = f.finish().found.iter().map(|x| (x.path.to_string_lossy().to_string(), x.missing)).collect();
        assert_eq!(got, vec![(r"C:\Program Files\App\a.exe".to_string(), false), (r"C:\Program Files\App\gone.exe".to_string(), true), (r"C:\Program Files\App\x.dll".to_string(), true)]);
    }

    /// The orphans report reads every path text of the places: no cap on rows, no disk (docs/orphans.md).
    #[test]
    fn collect_all_has_no_caps() {
        use crate::registry::{create, set_string};
        use winreg::enums::KEY_ALL_ACCESS;
        let dir = tempfile::tempdir().unwrap();
        let tag = format!("refs_all_{}", std::process::id());
        let env = crate::sandbox::seed(dir.path(), &tag).unwrap();
        let root = env.data_dir.parent().unwrap().to_path_buf();
        let n = HARD_CAP + 50;
        let k = create(&env.firewall_rules, KEY_ALL_ACCESS).unwrap();
        for i in 0..n {
            set_string(&k, &format!("{{R{i}}}"), &format!(r"v2.31|Action=Allow|App=C:\Orph\Many\a{i}.exe|Name=r{i}|"), false).unwrap();
        }
        let ico = create(&env.classes[0].child(r".orphz\DefaultIcon"), KEY_ALL_ACCESS).unwrap();
        set_string(&ico, "", r"C:\Orph\Icon\i.ico,0", false).unwrap();
        let (texts, failed, _) = collect_all(&env);
        let _ = crate::sandbox::clean(&root, &tag);
        assert_eq!(failed, 0);
        let fw = texts.iter().filter(|t| t.kind == RefKind::Firewall && t.text.contains(r"C:\Orph\Many")).count();
        assert_eq!(fw, n, "every rule is collected, past the caps of `find`");
        assert!(texts.iter().any(|t| t.kind == RefKind::Handler && t.text.contains(r"C:\Orph\Icon")), "DefaultIcon is read in collect-all");
    }

    #[test]
    fn class_readers_preserve_the_probe_sequence_and_the_report() {
        use crate::registry::{create, set_string};
        use std::cell::RefCell;
        use winreg::enums::KEY_ALL_ACCESS;
        let dir = tempfile::tempdir().unwrap();
        let tag = format!("refs_views_{}", std::process::id());
        let env = crate::sandbox::seed(dir.path(), &tag).unwrap();
        let target = Path::new(r"C:\ClassReadTarget");
        // Both views have more matches than a channel can hold. A class can have both servers.
        for (view, root) in env.clsid.iter().enumerate() {
            for i in 0..24 {
                let key = root.child(&format!("Class-{i:02}"));
                let k = create(&key, KEY_ALL_ACCESS).unwrap();
                set_string(&k, "", &format!("Class\n{view}-{i}"), false).unwrap();
                let dll = create(&key.child("InprocServer32"), KEY_ALL_ACCESS).unwrap();
                set_string(&dll, "", &format!(r"C:\ClassReadTarget\{view}-{i}.dll"), false).unwrap();
                let exe = create(&key.child("LocalServer32"), KEY_ALL_ACCESS).unwrap();
                set_string(&exe, "", &format!(r#""C:\ClassReadTarget\{view}-{i}.exe" /arg"#), false).unwrap();
            }
        }
        let run = |readers| {
            let paths = RefCell::new(Vec::new());
            let found = find_with(&env, target, true, &|p| {
                assert!(hits(p, target, true));
                paths.borrow_mut().push(p.to_path_buf());
                Ok(p.extension().is_some_and(|ext| ext == "exe"))
            }, readers);
            (found, paths.into_inner())
        };
        let serial = run(0);
        let one = run(1);
        let both = run(COM_READERS);
        let offline = find_no_disk(&env, target, true);
        let serial_offline = find_with(&env, target, true, &no_disk, 0);
        crate::sandbox::clean(env.data_dir.parent().unwrap(), &tag).unwrap();
        assert_eq!(serial.0.found.len(), 48 * env.clsid.len());
        assert!(!serial.1.is_empty());
        assert_eq!(one, serial);
        assert_eq!(both, serial);
        assert_eq!(offline, serial_offline);
    }

    #[test]
    fn class_views_share_caps_and_keep_the_first_unreadable_keys() {
        let calls = Cell::new(0);
        let probe = |_: &Path| { calls.set(calls.get() + 1); Ok(true) };
        let mut f = Finder::new(Path::new(r"C:\A"), true, Path::new(r"C:\Windows"), &probe);
        let key = |i| RegPath::new(Hive::Hkcu, View::V64, format!(r"K\{i:05}"));
        let error = |i| Unchecked { kind: RefKind::Com, key: key(i), denied: true, detail: "denied".into() };
        f.opened(RefKind::Handler, || key(0), Err(io::ErrorKind::PermissionDenied.into()));
        f.append_unchecked((1..=MAX_UNCHECKED).map(error).collect(), 2);
        f.append_unchecked(vec![error(0)], 3);
        for i in 0..HARD_CAP + 2 {
            f.server(ComServer { key: key(i), label: "a".into(), text: r"C:\A\lib.dll".into(), command: false });
        }
        let r = f.finish();
        assert_eq!(calls.get(), HARD_CAP);
        assert_eq!(r.dropped as usize, HARD_CAP + 2 - MAX_PER_KIND);
        assert_eq!((r.unchecked.len(), r.dropped_keys), (MAX_UNCHECKED, 7));
        assert_eq!(r.unchecked[0].kind, RefKind::Handler);
        assert!(r.unchecked.iter().enumerate().all(|(i, u)| u.key == key(i)));
    }

    /// Alternate schedules and compare every field. Keep paths, class names and labels out of the log.
    #[test]
    #[ignore = "reads the real machine and user classes"]
    fn real_class_views() {
        let env = Env::system().unwrap();
        let apps = crate::inventory::list_programs(&env, false).unwrap();
        let folders: Vec<_> = apps.iter().filter_map(|app| crate::scan::own_folder(&env, app)).take(11).collect();
        assert!(!folders.is_empty());
        for (i, target) in folders.iter().enumerate() {
            let read = |workers| {
                let started = std::time::Instant::now();
                let report = find_with(&env, target, true, &|p| fs::symlink_metadata(p).map(|m| m.is_file()), workers);
                (report, started.elapsed().as_micros())
            };
            let (serial, joined) = if i % 2 == 0 { (read(0), read(COM_READERS)) } else {
                let joined = read(COM_READERS);
                (read(0), joined)
            };
            assert!(serial.0 == joined.0, "reference report changed for sample {i}");
            println!("class views {i}: {} vs {} us, {} records", serial.1, joined.1, serial.0.found.len());
        }
    }

    /// A broad target on the two system views exercises caps across roots. No file probe
    /// and no logging of individual records, even if a comparison fails.
    #[test]
    #[ignore = "reads the real machine and user classes without probing targets"]
    fn real_class_views_broad_target() {
        let env = Env::system().unwrap();
        let target = &env.folders.windows_dir;
        let serial = find_with(&env, target, true, &no_disk, 0);
        let joined = find_no_disk(&env, target, true);
        assert!(serial == joined, "different reports for a broad target");
        let classes = serial.found.iter().filter(|r| r.kind == RefKind::Com).count();
        assert!(classes > 0 && classes <= MAX_PER_KIND);
        println!("broad target: {classes} class rows, {} total, {} dropped, {} unchecked, {} unreadable keys dropped",
            serial.found.len(), serial.dropped, serial.unchecked.len(), serial.dropped_keys);
    }

    #[test]
    fn caps_and_order() {
        let calls = Cell::new(0usize);
        let probe = |_: &Path| -> io::Result<bool> {
            calls.set(calls.get() + 1);
            Ok(true)
        };
        let mut f = Finder::new(Path::new(r"C:\A"), true, Path::new(r"C:\Windows"), &probe);
        let key = |i: usize| RegPath::new(Hive::Hkcu, View::V64, format!(r"K\{i:05}"));
        for i in 0..HARD_CAP + 3 {
            f.add(RefKind::Handler, key(i), "", "x", PathBuf::from(r"C:\A\a.exe"));
        }
        f.add(RefKind::Firewall, key(0), "", "x", PathBuf::from(r"C:\A\a.exe"));
        for i in 0..MAX_UNCHECKED + 2 {
            f.opened(RefKind::EventSource, || key(i), Err(io::ErrorKind::PermissionDenied.into()));
        }
        let r = f.finish();
        assert_eq!(calls.get(), HARD_CAP + 1, "nothing past the hard cap is looked at on disk");
        assert_eq!(r.found.len(), MAX_PER_KIND + 1);
        assert_eq!(r.found[0].kind, RefKind::Firewall, "sorted by kind first, although it came last");
        assert_eq!(r.found[1].key, key(0), "then by key");
        assert_eq!(r.dropped as usize, HARD_CAP + 3 - MAX_PER_KIND);
        assert_eq!((r.unchecked.len(), r.dropped_keys), (MAX_UNCHECKED, 2));
        assert!(r.unchecked.iter().all(|u| u.denied));
    }

    #[test]
    fn machine_text_block_table() {
        // a stand-in for `expand_agreed`: LOCALAPPDATA and TEMP depend on the user, the rest is machine-wide
        let agreed = |raw: &str| -> Result<String, String> {
            for n in ["LOCALAPPDATA", "TEMP"] {
                if raw.to_lowercase().contains(&format!("%{}%", n.to_lowercase())) {
                    return Err(n.to_string());
                }
            }
            Ok(raw.to_string())
        };
        let code = |h: Hive, raw: &str| machine_text_block(h, raw, &agreed).map(|b| (b.code, b.detail));
        assert_eq!(code(Hive::Hklm, r"%LOCALAPPDATA%\x.exe"), Some((BlockCode::Unsupported, "a machine-wide command uses %LOCALAPPDATA%, whose value depends on the user".into())));
        assert_eq!(code(Hive::Hklm, r"%SystemRoot%\x.exe %TEMP%").map(|b| b.0), Some(BlockCode::Unsupported));
        assert_eq!(code(Hive::Hklm, r"%SystemRoot%\x.exe"), None, "agreed names are fine");
        assert_eq!(code(Hive::Hklm, r#""C:\a\x.exe" "%1""#), None, "only %1: nothing depends on the user");
        assert_eq!(code(Hive::Hkcu, r"%LOCALAPPDATA%\x.exe"), None, "the user's own objects are judged in the user's environment");
        assert_eq!(code(Hive::Hku, "%TEMP%"), None);
    }

    #[test]
    fn owner_decision() {
        let ti = crate::force::TRUSTED_INSTALLER.to_string();
        assert_eq!(owner_block(Ok(ti)).map(|b| b.code), Some(BlockCode::ProtectedRegistry));
        for sid in ["S-1-5-18", "S-1-5-32-544", "S-1-5-21-1-2-3-1001"] {
            assert!(owner_block(Ok(sid.into())).is_none(), "{sid}");
        }
        let b = owner_block(Err(io::Error::from(io::ErrorKind::PermissionDenied))).unwrap();
        assert_eq!(b.code, BlockCode::Unverifiable);
    }

    #[test]
    fn windows_component_table() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "wc1");
        let win = env.folders.windows_dir.clone();
        let pf = env.folders.program_files[0].clone();
        let real_pf = std::env::var("ProgramFiles").unwrap();
        for p in [win.join(r"System32\x.exe"), win.join("x.exe"), pf.join(r"Windows Defender\x.exe"), pf.join(r"windows nt\Accessories\wordpad.exe"), pf.join(r"Internet Explorer\iexplore.exe"), pf.join(r"WindowsPowerShell\a.exe"), PathBuf::from(format!(r"{real_pf}\Windows Mail\wab.exe"))] {
            assert!(windows_component(&env, &p), "{}", p.display());
        }
        for p in [pf.join(r"Lab Vendor\x.exe"), pf.join(r"Windowsfoo\x.exe"), pf.join(r"Vendor\Windows Tool\x.exe"), pf.join("Windows"), PathBuf::from(format!(r"{real_pf}\Lab\x.exe")), PathBuf::from(r"D:\Windows Mail\x.exe")] {
            assert!(!windows_component(&env, &p), "{}", p.display());
        }
    }
}
