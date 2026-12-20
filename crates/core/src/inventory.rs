//! Installed-program inventory from the four Uninstall roots, with filters and de-duplication.
use crate::env::Env;
use crate::model::*;
use crate::paths::{is_inside, norm};
use crate::registry::{self, read_dword, read_string};
use crate::{Error, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use winreg::enums::*;

fn hive_name(h: Hive) -> &'static str {
    match h {
        Hive::Hklm => "HKLM",
        Hive::Hkcu => "HKCU",
        Hive::Hku => "HKU",
    }
}

pub(crate) fn is_guid(s: &str) -> bool {
    let b = s.as_bytes();
    s.len() == 38
        && b[0] == b'{'
        && b[37] == b'}'
        && [9, 14, 19, 24].iter().all(|&i| b[i] == b'-')
        && s[1..37].chars().enumerate().all(|(i, c)| [8, 13, 18, 23].contains(&i) || c.is_ascii_hexdigit())
}

pub fn app_id(src: &RegPath, key_name: &str) -> String {
    let v = if src.view == View::V64 { "64" } else { "32" };
    format!("{}{}:{}", hive_name(src.hive), v, key_name)
}

// shortcut: only SystemComponent and NoRemove entries are listed as hidden; nameless entries, updates (ReleaseType) and ParentKeyName children stay invisible and are not other apps either (none of the last two on the owner's machine, 2026-11-18); list them if unwanted software is seen hiding that way.
fn read_app(src: RegPath, key_name: &str, k: &winreg::RegKey) -> Option<InstalledApp> {
    let name = read_string(k, "DisplayName", true)?.trim().to_string();
    if name.is_empty() || read_string(k, "ParentKeyName", false).is_some() {
        return None;
    }
    if let Some(rt) = read_string(k, "ReleaseType", false)
        && ["update", "hotfix", "security update"].contains(&rt.trim().to_lowercase().as_str())
    {
        return None;
    }
    let s = |n: &str| read_string(k, n, false).map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
    let shared_component = crate::installed_with::looks_shared(&name, key_name);
    Some(InstalledApp {
        id: app_id(&src, key_name),
        key_name: key_name.to_string(),
        per_user: src.hive == Hive::Hkcu,
        sources: vec![src],
        display_name: name,
        display_version: s("DisplayVersion"),
        publisher: s("Publisher"),
        install_location: read_string(k, "InstallLocation", true).map(|x| x.trim().trim_matches('"').to_string()).filter(|x| !x.is_empty()).map(PathBuf::from),
        display_icon: s("DisplayIcon"),
        uninstall_string: s("UninstallString"),
        quiet_uninstall_string: s("QuietUninstallString"),
        modify_path: s("ModifyPath"),
        install_date: s("InstallDate"),
        estimated_size_kb: read_dword(k, "EstimatedSize"),
        windows_installer: read_dword(k, "WindowsInstaller") == Some(1),
        product_code: is_guid(key_name).then(|| key_name.to_string()),
        // shortcut: `NoRemove` is read as a non-zero REG_DWORD only; a REG_SZ value is not read and the entry stays visible; upgrade: read it as text if a vendor writes one.
        hidden: if read_dword(k, "SystemComponent") == Some(1) {
            Some(HiddenReason::SystemComponent)
        } else {
            read_dword(k, "NoRemove").filter(|&v| v != 0).map(|_| HiddenReason::NoRemove)
        },
        package: None,
        manager: None,
        shared_component,
    })
}

/// The programs Apps & Features lists, sorted by name; include_hidden adds the SystemComponent and NoRemove entries it hides. Registry programs only:
/// the other users' hives (`profiles`), trace linking and the force view read this one (docs/store-apps.md, D2).
pub fn list_programs(env: &Env, include_hidden: bool) -> Result<Vec<InstalledApp>> {
    let mut found: Vec<InstalledApp> = Vec::new();
    for root in &env.uninstall_roots {
        let Ok(rk) = registry::open(root, KEY_READ) else { continue }; // a missing root is skipped
        let mut names: Vec<String> = rk.enum_keys().flatten().collect();
        names.sort_by_key(|n| n.to_lowercase());
        for name in names {
            let Ok(k) = rk.open_subkey_with_flags(&name, KEY_READ) else { continue };
            if let Some(app) = read_app(root.child(&name), &name, &k)
                && (include_hidden || app.hidden.is_none())
            {
                found.push(app);
            }
        }
    }
    // Visible entries first; the sort is stable, so the default list is built exactly as before.
    found.sort_by_key(|a| a.hidden.is_some());
    let mut apps: Vec<InstalledApp> = Vec::new();
    let mut seen: HashMap<(String, String, String, String), usize> = HashMap::new();
    for app in found {
        let key = (
            app.display_name.to_lowercase(),
            app.display_version.clone().unwrap_or_default(),
            app.uninstall_string.as_deref().unwrap_or("").trim().to_lowercase(),
            app.install_location.as_deref().map(norm).unwrap_or_default(),
        );
        match seen.get(&key) {
            None => {
                seen.insert(key, apps.len());
                apps.push(app);
            }
            // shortcut: a hidden twin of a listed program (same name, version, uninstall command and folder) is dropped, not merged as a
            // source, so it never changes the program's id or sources; once the program is gone a leftover twin counts as another app and
            // rejects the shared folder (fail closed). Merge it if such twins show up as leftovers.
            Some(&i) if apps[i].hidden.is_none() && app.hidden.is_some() => {}
            Some(&i) => {
                let src = app.sources[0].clone();
                // HKCU\Software is shared between the 32- and 64-bit views since Windows 7, so the same
                // path read through both views is one physical key (Microsoft, "Registry Keys Affected by WOW64").
                let same_physical = src.hive == Hive::Hkcu
                    && apps[i].sources.iter().any(|x| x.hive == Hive::Hkcu && x.path.eq_ignore_ascii_case(&src.path));
                if !same_physical {
                    apps[i].sources.push(src);
                }
            }
        }
    }
    apps.sort_by_key(|a| a.display_name.to_lowercase());
    Ok(apps)
}

/// Rows and the status of the same package read. This response is never persisted in a plan or operation.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppList {
    pub apps: Vec<InstalledApp>,
    pub packages_error: Option<String>,
}

/// Registry programs, Store and MSIX packages and the Scoop and Chocolatey programs, sorted by name.
/// The CLI and core consumers still receive just the rows. Ownership checks always read their own live list.
pub fn list_apps(env: &Env, include_hidden: bool) -> Result<Vec<InstalledApp>> {
    Ok(list_with_status(env, include_hidden)?.apps)
}

/// A failed package read keeps the other rows visible. A second read could give a different answer.
pub fn list_with_status(env: &Env, include_hidden: bool) -> Result<AppList> {
    list_while_current(env, include_hidden, &std::sync::atomic::AtomicBool::new(false))
}

/// Let Windows finish the current read. A superseded refresh skips the remaining package and manager enrichment.
pub fn list_while_current(env: &Env, include_hidden: bool, stop: &std::sync::atomic::AtomicBool) -> Result<AppList> {
    crate::read_checkpoint(stop)?;
    let (programs, packages) = crate::msix::read_alongside(env, || list_programs(env, include_hidden));
    crate::read_checkpoint(stop)?;
    let list = combine_sources(env, include_hidden, programs?, packages);
    crate::read_checkpoint(stop)?;
    Ok(list)
}

fn combine_sources(env: &Env, include_hidden: bool, mut apps: Vec<InstalledApp>, packages: Result<crate::msix::PackageRead>) -> AppList {
    let packages_error = match packages {
        Ok(read) => {
            // A failed read must never turn every provisioned family into a "provisioned only" entry.
            let mut pk = read.apps;
            attach_provisioned(env, &mut pk, None);
            apps.extend(pk.into_iter().filter(|a| include_hidden || a.hidden.is_none()));
            None
        }
        Err(e) => Some(e.0),
    };
    // shortcut: the manager reads run after the registry and package reads, one after the other, and a Chocolatey read keeps a 60 s per-process cache; upgrade:
    // read them on their own threads if the list gets slower.
    apps.extend(crate::manager::scoop::read(env));
    crate::manager::choco::attach(env, &mut apps, true);
    apps.retain(|a| include_hidden || a.hidden.is_none());
    apps.sort_by_key(|a| a.display_name.to_lowercase());
    AppList { apps, packages_error }
}

/// Merges the provisioned list (packages Windows installs for every new user, docs/provisioned.md) into a list of the current user's packages: a package
/// the user has gets its entry (`PackageInfo.provisioned`), a provisioned family the user does not have becomes a hidden row (`provisionedOnly`). `only`
/// limits it to one family. An unreadable list changes nothing; it never fails the program list.
// shortcut: the provisioned list is read again for every list and card (4.7 ms measured in PowerShell for 45 entries); upgrade: cache it if the measurement in docs/provisioned.md grows.
pub(crate) fn attach_provisioned(env: &Env, apps: &mut Vec<InstalledApp>, only: Option<&str>) {
    use crate::msix::provisioned;
    let Ok(r) = provisioned::read(env) else { return };
    for e in r.entries.iter().filter(|e| only.is_none_or(|f| e.family.eq_ignore_ascii_case(f))) {
        let (block, warn) = provisioned::read_codes(&r, e);
        let in_family = |a: &InstalledApp| a.package.as_ref().is_some_and(|p| p.family_name.eq_ignore_ascii_case(&e.family));
        let have = apps.iter().position(|a| in_family(a) && a.package.as_ref().is_some_and(|p| p.full_name.eq_ignore_ascii_case(&e.full_name)))
            .or_else(|| apps.iter().position(in_family));
        match have {
            Some(i) => {
                // Never attach a different version's provisioning to an exact framework row.
                let exact = crate::msix::family_of_id(&apps[i].id).is_none();
                if let Some(p) = apps[i].package.as_mut().filter(|p| p.provisioned.is_none() && (!exact || p.full_name.eq_ignore_ascii_case(&e.full_name))) {
                    p.provisioned = Some(ProvisionedInfo { full_name: e.full_name.clone(), manifest: Some(e.manifest.clone()), block, warn });
                }
            }
            None => apps.extend(provisioned::to_app(env, e, block, warn)),
        }
    }
}

/// One program by id. A package id reads only its family; a registry id never reads packages, so `describe` and `begin` of a Win32 program
/// cost nothing new.
pub fn find_app(env: &Env, id: &str) -> Result<InstalledApp> {
    let missing = || Error(format!("program not found: {id}"));
    if let Some(selector) = id.strip_prefix(crate::msix::ID_PREFIX) {
        // Only a family selector can fall back to a hidden `provisionedOnly` row (docs/provisioned.md).
        let owner = crate::msix::family_of(selector);
        let mut one = if owner.is_some() {
            vec![crate::msix::framework(env, selector)?.ok_or_else(missing)?]
        } else {
            crate::msix::family(env, selector)?.into_iter().collect()
        };
        attach_provisioned(env, &mut one, Some(owner.as_deref().unwrap_or(selector)));
        return one.into_iter().next().ok_or_else(missing);
    }
    if id.starts_with(crate::manager::SCOOP_PREFIX) || id.starts_with(crate::manager::SCOOP_GLOBAL_PREFIX) {
        return crate::manager::scoop::find(env, id).ok_or_else(missing);
    }
    if id.starts_with(crate::manager::CHOCO_PREFIX) {
        return crate::manager::choco::find(env, id).ok_or_else(missing);
    }
    registry_programs(env)?.into_iter().find(|a| a.id == id).ok_or_else(missing)
}

/// Whether `find_app` finds `id` in the registry program list (`registry_programs`): not a package, a Scoop or a Chocolatey program.
pub(crate) fn is_registry_id(id: &str) -> bool {
    !(id.starts_with(crate::msix::ID_PREFIX) || id.starts_with(crate::manager::SCOOP_PREFIX) || id.starts_with(crate::manager::SCOOP_GLOBAL_PREFIX) || id.starts_with(crate::manager::CHOCO_PREFIX))
}

/// What `find_app` searches for a registry id: every program, hidden ones too, with the Chocolatey package a registry program carries (one read of the packages,
/// cached; none at all without a Chocolatey folder). `batch::prepare` reads it once for all its ids.
pub(crate) fn registry_programs(env: &Env) -> Result<Vec<InstalledApp>> {
    let mut all = list_programs(env, true)?;
    crate::manager::choco::attach(env, &mut all, false);
    Ok(all)
}

/// Whether the program's uninstall entry is gone, orphaned (entry kept, program gone) or still present.
pub fn entry_state(app: &InstalledApp, launch: &Launch, exit_code: Option<u32>, windows_dir: &Path) -> EntryState {
    if !app.sources.first().is_some_and(registry::exists) {
        return EntryState::Gone;
    }
    if launch.msi_product.is_some() && exit_code == Some(1605) {
        return EntryState::Orphaned;
    }
    // A launcher game (Steam): `steam.exe` always exists, so the question is whether the launcher still lists the game. Steam empties the key
    // and leaves it (53 such keys on the owner's machine), so an emptied key counts as gone; one that still holds values is an orphan.
    if let Some(s) = crate::launcher::game_state(launch) {
        return match s {
            crate::launcher::GameState::Listed | crate::launcher::GameState::Unknown => EntryState::Present,
            crate::launcher::GameState::Gone => match registry::is_empty(&app.sources[0]) {
                Ok(true) => EntryState::Gone,
                _ => EntryState::Orphaned,
            },
        };
    }
    if is_inside(&launch.exe, windows_dir) {
        return EntryState::Present;
    }
    // cannot look: still present (the entry is never offered as orphaned on a guess)
    if crate::paths::absent(&launch.exe) { EntryState::Orphaned } else { EntryState::Present }
}

/// The DisplayIcon file path: expanded, unquoted, without the trailing `,<index>`.
pub fn icon_path(app: &InstalledApp) -> Option<PathBuf> {
    icon_path_of(app.display_icon.as_deref()?)
}

/// `icon_path` for the text of an icon value (`DisplayIcon`, `ProductIcon`).
pub fn icon_path_of(value: &str) -> Option<PathBuf> {
    let raw = registry::expand_env(value.trim());
    let s = raw.trim();
    let s = match s.rsplit_once(',') {
        Some((a, b)) if b.trim().trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) => a,
        _ => s,
    };
    let s = s.trim().trim_matches('"');
    (!s.is_empty()).then(|| PathBuf::from(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads the real program registry, managers and packages, without printing their contents"]
    fn real_inventory_source_timing() {
        let env = Env::system().unwrap();
        for i in 0..22 {
            let hidden = i % 2 == 1;
            let timed = |parallel| {
                let t = std::time::Instant::now();
                let list = if parallel {
                    list_with_status(&env, hidden).unwrap()
                } else {
                    let programs = list_programs(&env, hidden).unwrap();
                    combine_sources(&env, hidden, programs, crate::msix::read(&env))
                };
                let elapsed = t.elapsed().as_micros();
                assert!(list.packages_error.is_none() && !list.apps.is_empty());
                (serde_json::to_vec(&list).unwrap(), list.apps.len(), elapsed)
            };
            let ((a, n, serial), (b, _, parallel)) = if i % 4 < 2 { (timed(false), timed(true)) } else {
                let b = timed(true);
                (timed(false), b)
            };
            assert!(a == b, "the two program lists differ at pair {i}");
            println!("list pair={i} hidden={hidden} rows={n} serial_us={serial} parallel_us={parallel}");
        }
    }

    #[test]
    fn guid_and_icon_path() {
        assert!(is_guid("{8B1E2B3A-0000-4C4C-9999-ABCDEF012345}"));
        assert!(!is_guid("SandboxNotes"));
        let mut a = InstalledApp {
            shared_component: false,
            id: "x".into(), key_name: "x".into(), sources: vec![], display_name: "n".into(), display_version: None, publisher: None,
            install_location: None, display_icon: Some(r#""C:\A B\app.exe",0"#.into()), uninstall_string: None, quiet_uninstall_string: None,
            modify_path: None, install_date: None, estimated_size_kb: None, windows_installer: false, product_code: None, per_user: true, hidden: None, package: None, manager: None,
        };
        assert_eq!(icon_path(&a).unwrap(), PathBuf::from(r"C:\A B\app.exe"));
        a.display_icon = Some(r"C:\a\b.ico".into());
        assert_eq!(icon_path(&a).unwrap(), PathBuf::from(r"C:\a\b.ico"));
    }
}
