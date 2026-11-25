//! Other users' leftovers of a program (docs/profiles.md): report only. Reads other users' profile folders, the hives of signed-in users
//! (HKEY_USERS) and, with rights, a private copy of a signed-out user's hive (`hive.rs`). Never writes; never loads another user's hive file; the
//! findings are never candidates.
// shortcut: report only: removal needs handle-based moves and per-user known-folder blocks first; writing another user's hive would need their real file loaded, which stays forbidden.
// shortcut: a signed-out user's hive is read only by an elevated process with the protected store open (helper, elevated GUI, lab) or in the sandbox; the unelevated preview says notLoaded; upgrade: a preview request in the helper.
// shortcut: only AppData\{Roaming,Local,LocalLow} are looked at and User Shell Folders redirects are not followed; upgrade: read the redirects from a loaded hive.
// shortcut: only exact-name folders and keys, and Run values into the confirmed folder; no other users' shortcuts, App Paths, services or trace evidence.
// shortcut: other programs claim names by settings name only, plus that user's per-user apps and folders while signed in.
// shortcut: the folder name is shown, not the account (LookupAccountSid could reach a domain controller).
// shortcut: per-user programs and forced removals get no section; the sandbox counts every program as machine-wide.
// shortcut: other users' REG_EXPAND_SZ values expand with our environment.
// shortcut: every scan re-reads every profile; cache it per session if a machine has hundreds.
// shortcut: an unreadable ProfileList gives no section.
// shortcut: the GUI preview runs without rights, so it shows "no access"; only the helper or an elevated scan reads other profiles.
use crate::env::Env;
use crate::hive::{self, UserHive};
use crate::inventory::read_app;
use crate::model::*;
use crate::ops::target_key;
use crate::paths::{self, is_canonical, is_local_abs, is_real_dir, norm, same_or_inside};
use crate::registry::{self, read_dword, read_string};
use crate::safety::{DATA_DIR_NAMES, W_EXACT_NAME, W_PUBLISHER, W_REFERS, W_USER_DATA, text_refers_to};
use crate::scan::{data_dir, data_key, ev, name_pairs, name_variants, path_kind, value_points_inside};
use crate::{elevation, store};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use winreg::enums::KEY_READ;

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const ROOTS: [&str; 3] = [r"AppData\Roaming", r"AppData\Local", r"AppData\LocalLow"];
const RESERVED_DIRS: [&str; 2] = ["microsoft", "packages"];
const STATE_MANDATORY: u32 = 0x1;
const STATE_TEMPORARY: u32 = 0x800;
const WALK_LIMIT: u64 = 200_000;

/// Only a program whose every source is HKLM can be a leftover in another user's profile: a per-user program of another user is theirs.
/// A mixed HKLM and HKCU entry fails closed. The sandbox has only HKCU, so it counts every program as machine-wide.
pub fn machine_wide(sandbox: bool, app: &InstalledApp) -> bool {
    sandbox || (!app.sources.is_empty() && app.sources.iter().all(|s| s.hive == Hive::Hklm))
}

/// Domain, local and Microsoft-account SIDs (`S-1-5-21-`) and Entra ID SIDs (`S-1-12-1-`); never a service, virtual or system account.
pub fn is_user_sid(sid: &str) -> bool {
    let s = sid.to_ascii_uppercase();
    s.starts_with("S-1-5-21-") || s.starts_with("S-1-12-1-")
}

/// The profile folder of a `ProfileList` entry, or why the entry is not looked at.
pub fn profile_dir(raw: Option<&str>, state: u32, has_bak: bool, drive: &str) -> Result<PathBuf, String> {
    if has_bak {
        return Err("a .bak copy of the entry exists: the profile is damaged or temporary".into());
    }
    if state & STATE_MANDATORY != 0 {
        return Err("a mandatory profile".into());
    }
    if state & STATE_TEMPORARY != 0 {
        return Err("a temporary profile".into());
    }
    let raw = raw.map(str::trim).filter(|r| !r.is_empty()).ok_or("no ProfileImagePath")?;
    let dir = PathBuf::from(store::expand(raw, drive)?);
    if is_local_abs(&dir) { Ok(dir) } else { Err("not a local folder".into()) }
}

/// The lowercase settings name as `n` or `p\n`.
fn rel(p: Option<&str>, n: &str) -> String {
    p.map_or_else(|| n.to_lowercase(), |p| format!("{}\\{}", p.to_lowercase(), n.to_lowercase()))
}

/// Another program claims this name when it is exactly `rel` or lies inside it.
pub fn claimed(rel: &str, taken: &[String]) -> bool {
    let inside = format!("{rel}\\");
    taken.iter().any(|t| t == rel || t.starts_with(&inside))
}

/// How an error from opening a user's hive maps to what the report says.
pub fn hive_access(e: &io::Error) -> (ProfileAccess, Option<String>) {
    match e.kind() {
        io::ErrorKind::NotFound => (ProfileAccess::NotLoaded, None),
        io::ErrorKind::PermissionDenied => (ProfileAccess::NoAccess, None),
        _ => (ProfileAccess::Skipped, Some(e.to_string())),
    }
}

fn skipped(sid: &str, path: PathBuf, why: impl Into<String>) -> OtherProfile {
    OtherProfile {
        sid: sid.to_string(),
        path,
        folders: ProfileAccess::Skipped,
        registry: ProfileAccess::Skipped,
        detail: Some(why.into()),
        own_copy: None,
        found: vec![],
    }
}

/// Other users' profiles and what a gone program left in them. Empty when `ProfileList` cannot be read.
pub fn look(env: &Env, app: &InstalledApp, confirmed: Option<&Path>, others: &[InstalledApp]) -> Vec<OtherProfile> {
    let Ok(pl) = registry::open(&env.profile_list, KEY_READ) else { return vec![] };
    let own = elevation::user_sid().ok();
    let drive: String = env.folders.windows_dir.to_string_lossy().chars().take(2).collect();
    let mut sids: Vec<String> = pl.enum_keys().flatten().collect();
    sids.sort_by_key(|s| s.to_lowercase());
    let all: HashSet<String> = sids.iter().map(|s| s.to_lowercase()).collect();
    let taken: Vec<String> = others.iter().flat_map(name_pairs).map(|(p, n)| rel(p.as_deref(), &n)).collect();
    let (pairs, names) = (name_pairs(app), name_variants(&app.display_name));
    let mine = env.folders.profile.as_deref().map(norm);
    let mut used: Vec<String> = vec![];
    let mut out = vec![];
    for sid in &sids {
        let low = sid.to_lowercase();
        if low.ends_with(".bak") || !is_user_sid(sid) || own.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(sid)) {
            continue;
        }
        let Ok(k) = pl.open_subkey_with_flags(sid, KEY_READ) else {
            out.push(skipped(sid, PathBuf::new(), "the ProfileList entry cannot be read"));
            continue;
        };
        let raw = read_string(&k, "ProfileImagePath", false);
        let state = read_dword(&k, "State").unwrap_or(0);
        let dir = match profile_dir(raw.as_deref(), state, all.contains(&format!("{low}.bak")), &drive) {
            Ok(d) => d,
            Err(why) => {
                out.push(skipped(sid, PathBuf::new(), why));
                continue;
            }
        };
        if mine.as_deref() == Some(norm(&dir).as_str()) {
            continue;
        }
        if used.contains(&norm(&dir)) {
            out.push(skipped(sid, dir, "the same folder as another profile entry"));
            continue;
        }
        used.push(norm(&dir));
        out.push(look_one(env, sid, dir, &Look { pairs: &pairs, names: &names, taken: &taken, confirmed }));
    }
    out.sort_by_key(|p| (norm(&p.path), p.sid.to_lowercase()));
    out
}

struct Look<'a> {
    pairs: &'a [(Option<String>, String)],
    names: &'a [String],
    taken: &'a [String],
    confirmed: Option<&'a Path>,
}

fn look_one(env: &Env, sid: &str, dir: PathBuf, l: &Look) -> OtherProfile {
    let mut out = skipped(sid, dir.clone(), "");
    out.detail = None;
    // The folder: a plain, canonical directory that can be listed.
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => out.folders = ProfileAccess::NoAccess,
        Err(e) => {
            out.detail = Some(format!("the folder cannot be read: {e}"));
            return out;
        }
        Ok(_) if !is_real_dir(&dir) => {
            out.detail = Some("a link or a file, not a folder".into());
            return out;
        }
        Ok(_) => match fs::read_dir(&dir) {
            Ok(_) => out.folders = ProfileAccess::Read,
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => out.folders = ProfileAccess::NoAccess,
            Err(e) => {
                out.detail = Some(format!("the folder cannot be read: {e}"));
                return out;
            }
        },
    }
    if out.folders == ProfileAccess::Read && !is_canonical(&dir) {
        out.folders = ProfileAccess::Skipped;
        out.detail = Some("an alias: 8.3 name, junction or SUBST in the path".into());
        return out;
    }
    // The hive: where Windows loaded it (signed in), or a private copy of NTUSER.DAT (signed out; only with rights, `hive::work_dir`).
    let base = env.users.child(sid);
    let hive = match UserHive::loaded(&base) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => signed_out(env, &dir, &base),
        r => r.map_err(|e| hive_access(&e)),
    };
    let hive = match hive {
        Ok(h) => {
            out.registry = ProfileAccess::Read;
            Some(h)
        }
        Err((access, why)) => {
            out.registry = access;
            out.detail = out.detail.or(why);
            None
        }
    };
    let theirs = hive.as_ref().map(|h| their_apps(h, &base)).unwrap_or_default();
    // Their own copy of the program: their data is not a leftover.
    let own = theirs.iter().find(|t| name_variants(&t.display_name).iter().any(|v| l.names.iter().any(|n| n.eq_ignore_ascii_case(v))));
    if let Some(t) = own {
        out.own_copy = Some(t.display_name.clone());
        return out;
    }
    let taken: Vec<String> = l.taken.iter().cloned().chain(theirs.iter().flat_map(name_pairs).map(|(p, n)| rel(p.as_deref(), &n))).collect();
    let their_dirs: Vec<PathBuf> = theirs.iter().filter_map(|t| t.install_location.clone()).filter(|d| is_local_abs(d)).collect();
    if let Some(h) = &hive {
        for (p, n) in l.pairs {
            if claimed(&rel(p.as_deref(), n), &taken) {
                continue;
            }
            let Some(key) = data_key(&base.child("Software"), p.as_deref(), n) else { continue };
            let Ok(k) = h.open(&key) else { continue };
            let mut evidence = vec![ev(EvidenceCode::ExactName, W_EXACT_NAME, "key name equals the program name")];
            if p.is_some() {
                evidence.push(ev(EvidenceCode::PublisherMatch, W_PUBLISHER, "parent key equals the publisher"));
            }
            if l.confirmed.is_some_and(|d| value_points_inside(&k, d)) {
                evidence.push(ev(EvidenceCode::RefersToInstallDir, W_REFERS, "a value points into the install folder"));
            }
            let target = Target::RegKey { key };
            out.found.push(OtherItem { id: target_key(&target), target, size: 0, evidence });
        }
        if let Some(d) = l.confirmed {
            let run = base.child(RUN);
            if let Ok(k) = h.open(&run) {
                for (name, _) in k.enum_values().flatten().filter(|(n, _)| !n.is_empty()) {
                    let Some(v) = read_string(&k, &name, true) else { continue };
                    if text_refers_to(&v, d) {
                        let target = Target::RegValue { key: run.clone(), name };
                        let evidence = vec![ev(EvidenceCode::RefersToInstallDir, W_REFERS, format!("autorun runs {v}"))];
                        out.found.push(OtherItem { id: target_key(&target), target, size: 0, evidence });
                    }
                }
            }
        }
    }
    drop(hive); // the copy is deleted before the folder walk
    if matches!(out.folders, ProfileAccess::Read) {
        for r in ROOTS {
            let root = dir.join(r);
            match fs::symlink_metadata(&root) {
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                    out.folders = ProfileAccess::NoAccess;
                    continue;
                }
                Err(_) => continue,
                Ok(_) if !is_real_dir(&root) || !is_canonical(&root) => continue,
                Ok(_) => {}
            }
            for (p, n) in l.pairs {
                if RESERVED_DIRS.contains(&p.as_deref().unwrap_or(n).to_lowercase().as_str()) || claimed(&rel(p.as_deref(), n), &taken) {
                    continue;
                }
                let d = data_dir(&root, p.as_deref(), n);
                if d.to_str().is_none() || path_kind(&d) != Some(PathKind::Dir) || !is_canonical(&d) {
                    continue;
                }
                if their_dirs.iter().any(|t| same_or_inside(&d, t) || same_or_inside(t, &d)) {
                    continue;
                }
                let w = paths::walk(&d, WALK_LIMIT).unwrap_or_default();
                let mut evidence = vec![ev(EvidenceCode::ExactName, W_EXACT_NAME, "folder name equals the program name")];
                if p.is_some() {
                    evidence.push(ev(EvidenceCode::PublisherMatch, W_PUBLISHER, "parent folder equals the publisher"));
                }
                if w.user_data || DATA_DIR_NAMES.contains(&n.to_lowercase().as_str()) {
                    evidence.push(ev(EvidenceCode::UserDataLikely, W_USER_DATA, "looks like documents, saves or other user data"));
                }
                let target = Target::Path { path: d, kind: PathKind::Dir };
                out.found.push(OtherItem { id: target_key(&target), target, size: w.bytes, evidence });
            }
        }
    }
    out.found.sort_by(|a, b| a.id.cmp(&b.id));
    out.found.dedup_by(|a, b| a.id == b.id);
    out
}

fn signed_out(env: &Env, dir: &Path, base: &RegPath) -> Result<UserHive, (ProfileAccess, Option<String>)> {
    match hive::work_dir(env) {
        Ok(None) => Err((ProfileAccess::NotLoaded, None)),
        Err(e) => Err((ProfileAccess::Skipped, Some(format!("no private folder for a copy of the hive: {e}")))),
        Ok(Some(work)) => UserHive::copy_of(&dir.join(hive::HIVE_FILE), &work, base).map_err(|e| {
            (if e.kind() == io::ErrorKind::PermissionDenied { ProfileAccess::NoAccess } else { ProfileAccess::Skipped }, Some(e.to_string()))
        }),
    }
}

/// That user's own per-user programs (their hive's Uninstall key), sorted by name as `list_apps` sorts them.
fn their_apps(h: &UserHive, base: &RegPath) -> Vec<InstalledApp> {
    let root = base.child(UNINSTALL);
    let Ok(k) = h.open(&root) else { return vec![] };
    let mut v: Vec<InstalledApp> =
        k.enum_keys().flatten().filter_map(|n| read_app(root.child(&n), &n, &k.open_subkey_with_flags(&n, KEY_READ).ok()?)).collect();
    v.sort_by_key(|a| a.display_name.to_lowercase());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(sources: &[Hive]) -> InstalledApp {
        InstalledApp {
            id: "x".into(),
            key_name: "x".into(),
            sources: sources.iter().map(|h| RegPath::new(*h, View::V64, "x")).collect(),
            display_name: "X".into(),
            display_version: None,
            publisher: None,
            install_location: None,
            display_icon: None,
            uninstall_string: None,
            quiet_uninstall_string: None,
            modify_path: None,
            install_date: None,
            estimated_size_kb: None,
            windows_installer: false,
            product_code: None,
            per_user: false,
            hidden: None,
        }
    }

    #[test]
    fn machine_wide_table() {
        use Hive::*;
        assert!(machine_wide(false, &app(&[Hklm])));
        assert!(!machine_wide(false, &app(&[Hkcu])));
        assert!(!machine_wide(false, &app(&[Hklm, Hkcu])), "a mixed entry fails closed");
        assert!(!machine_wide(false, &app(&[])));
        assert!(machine_wide(true, &app(&[Hkcu])), "the sandbox counts every program as machine-wide");
    }

    #[test]
    fn user_sid_table() {
        for s in ["S-1-5-21-1-2-3-1000", "s-1-5-21-1-2-3-1000", "S-1-12-1-1-2-3-4"] {
            assert!(is_user_sid(s), "{s}");
        }
        for s in ["S-1-5-18", "S-1-5-19", "S-1-5-20", "S-1-5-80-1", "S-1-5-82-1", "S-1-5-90-0-1", "S-1-5-96-0-1", "S-1-5-21", "S-1-5-32-544"] {
            assert!(!is_user_sid(s), "{s}");
        }
    }

    #[test]
    fn profile_dir_table() {
        let ok = |raw: &str| profile_dir(Some(raw), 0, false, "C:");
        assert_eq!(ok(r"%SystemDrive%\Users\Bob"), Ok(PathBuf::from(r"C:\Users\Bob")));
        assert_eq!(ok(r"D:\Users\Bob"), Ok(PathBuf::from(r"D:\Users\Bob")));
        assert!(ok(r"%USERPROFILE%\x").is_err(), "only %SystemDrive% is expanded");
        assert_eq!(ok(r"\\server\share\bob"), Err("not a local folder".into()));
        assert_eq!(ok("relative"), Err("not a local folder".into()));
        assert_eq!(profile_dir(None, 0, false, "C:"), Err("no ProfileImagePath".into()));
        assert_eq!(profile_dir(Some("  "), 0, false, "C:"), Err("no ProfileImagePath".into()));
        assert!(profile_dir(Some(r"C:\Users\Bob"), 0, true, "C:").unwrap_err().contains(".bak"));
        assert_eq!(profile_dir(Some(r"C:\Users\Bob"), 1, false, "C:"), Err("a mandatory profile".into()));
        assert_eq!(profile_dir(Some(r"C:\Users\Bob"), 0x800, false, "C:"), Err("a temporary profile".into()));
        assert_eq!(profile_dir(Some(r"C:\Users\Bob"), 0x100, false, "C:"), Ok(PathBuf::from(r"C:\Users\Bob")), "other state bits are ignored");
    }

    #[test]
    fn claimed_table() {
        let t = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(claimed("foo", &t(&["foo"])));
        assert!(claimed("foo", &t(&["bar", r"foo\bar"])));
        assert!(!claimed("foo", &t(&["foobar"])));
        assert!(!claimed(r"foo\bar", &t(&["foo"])), "ours inside theirs stays reported");
        assert_eq!(rel(Some("Acme"), "Tool"), r"acme\tool");
        assert_eq!(rel(None, "Tool"), "tool");
    }

    #[test]
    fn hive_access_table() {
        assert_eq!(hive_access(&io::Error::from_raw_os_error(2)), (ProfileAccess::NotLoaded, None));
        assert_eq!(hive_access(&io::Error::from_raw_os_error(5)), (ProfileAccess::NoAccess, None));
        let (a, why) = hive_access(&io::Error::from_raw_os_error(87));
        assert_eq!(a, ProfileAccess::Skipped);
        assert!(why.is_some());
    }
}
