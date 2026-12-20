//! Scoop apps as list rows (docs/package-managers.md): `<root>\apps\<name>` with its `current` junction, `manifest.json` and `install.json`. Every file is
//! untrusted: capped, parsed into narrow types, sanitized. Nothing here runs Scoop.
use super::*;
use crate::paths::{is_reparse, mtime_ms};
use std::fs;

const APPS_MAX: usize = 2000;
const MANIFEST_MAX: u64 = 1024 * 1024;
const INSTALL_MAX: u64 = 64 * 1024;

fn string_field(v: &serde_json::Value, name: &str, max: usize) -> Option<String> {
    v.get(name).and_then(|x| x.as_str()).map(|s| sanitize(s, max)).filter(|s| !s.is_empty())
}

fn json(path: &Path, max: u64) -> Option<serde_json::Value> {
    serde_json::from_slice(&read_capped(path, max).ok()?).ok().filter(serde_json::Value::is_object)
}

fn valid_bucket(b: &str) -> bool {
    (1..=64).contains(&b.len()) && b.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// `apps\<name>\current`: a junction or symlink whose canonical target is a direct child folder of `apps\<name>`; that folder.
pub(crate) fn current_dir(app_dir: &Path) -> Option<PathBuf> {
    let cur = app_dir.join("current");
    if !is_reparse(&cur).unwrap_or(false) {
        return None;
    }
    let target = canonical(&cur).ok()?;
    (target.parent().is_some_and(|p| norm(p) == norm(app_dir)) && is_real_dir(&target)).then_some(target)
}

/// The newest child folder of the app (`current` excluded): where the manifest is read when `current` is missing or bad.
fn newest_child(app_dir: &Path) -> Option<PathBuf> {
    fs::read_dir(app_dir)
        .ok()?
        .flatten()
        .filter(|e| !e.file_name().eq_ignore_ascii_case("current") && is_real_dir(&e.path()))
        .max_by_key(|e| e.metadata().map(|m| mtime_ms(&m)).unwrap_or(0))
        .map(|e| e.path())
}

/// The apps of one Scoop root (user or global), sorted by name.
// shortcut: a missing or foreign `current` (Scoop's `no_junction` setting) gives a row without a route: the user runs `scoop uninstall` themselves; upgrade:
// read `no_junction` and run through the version folder if users ask.
pub fn read_root(root: &Root, global: bool, ambiguous: bool) -> Vec<InstalledApp> {
    let apps = root.path.join("apps");
    if !root_ok(&root.path) || !is_real_dir(&apps) {
        return vec![];
    }
    let Ok(rd) = fs::read_dir(&apps) else { return vec![] };
    let mut out = Vec::new();
    for e in rd.flatten().take(APPS_MAX) {
        let name = e.file_name().to_string_lossy().into_owned();
        let dir = e.path();
        if !valid_scoop_name(&name) || !is_real_dir(&dir) {
            continue;
        }
        let cur = current_dir(&dir);
        let version_dir = cur.clone().or_else(|| newest_child(&dir));
        let manifest = version_dir.as_ref().and_then(|d| json(&d.join("manifest.json"), MANIFEST_MAX));
        let install = version_dir.as_ref().and_then(|d| json(&d.join("install.json"), INSTALL_MAX));
        let version = manifest.as_ref().and_then(|m| match m.get("version") {
            Some(serde_json::Value::String(s)) => Some(sanitize(s, 64)).filter(|s| !s.is_empty()),
            _ => None,
        }).or_else(|| version_dir.as_ref().and_then(|d| d.file_name()).map(|n| sanitize(&n.to_string_lossy(), 64)).filter(|s| !s.is_empty()));
        let no_route = if global {
            Some(MANAGER_GLOBAL)
        } else if cur.is_none() {
            Some(MANAGER_NO_CURRENT)
        } else if ambiguous {
            Some(MANAGER_ROOT_AMBIGUOUS)
        } else {
            None
        };
        out.push(InstalledApp {
            shared_component: false,
            id: format!("{}{name}", if global { SCOOP_GLOBAL_PREFIX } else { SCOOP_PREFIX }),
            key_name: name.clone(),
            sources: vec![],
            display_name: name.clone(),
            display_version: version.clone(),
            publisher: None,
            install_location: Some(dir),
            display_icon: None,
            uninstall_string: None,
            quiet_uninstall_string: None,
            modify_path: None,
            install_date: None,
            estimated_size_kb: None,
            windows_installer: false,
            product_code: None,
            per_user: !global,
            hidden: None,
            package: None,
            manager: Some(ManagerInfo {
                kind: ManagerKind::Scoop,
                id: name,
                version,
                global,
                root: root.path.clone(),
                root_from: root.from,
                bucket: install.as_ref().and_then(|i| string_field(i, "bucket", 64)).filter(|b| valid_bucket(b)),
                description: manifest.as_ref().and_then(|m| string_field(m, "description", 512)),
                meta: None,
                deps: vec![],
                route: no_route.is_none(),
                no_route: no_route.map(String::from),
                user_override: false,
            }),
        });
    }
    out.sort_by_key(|a| a.display_name.to_lowercase());
    out
}

/// Every Scoop app, user root first, then the global one.
pub fn read(env: &Env) -> Vec<InstalledApp> {
    let r = roots(env);
    let mut out = r.scoop.as_ref().map(|x| read_root(x, false, r.scoop_ambiguous)).unwrap_or_default();
    out.extend(r.scoop_global.as_ref().map(|x| read_root(x, true, false)).unwrap_or_default());
    out
}

/// One Scoop app by list id (`scoop:<name>` or `scoop-global:<name>`).
pub fn find(env: &Env, id: &str) -> Option<InstalledApp> {
    let (global, name) = match (id.strip_prefix(SCOOP_PREFIX), id.strip_prefix(SCOOP_GLOBAL_PREFIX)) {
        (Some(n), _) => (false, n),
        (_, Some(n)) => (true, n),
        _ => return None,
    };
    if !valid_scoop_name(name) {
        return None;
    }
    let r = roots(env);
    let (root, amb) = if global { (r.scoop_global.as_ref()?, false) } else { (r.scoop.as_ref()?, r.scoop_ambiguous) };
    read_root(root, global, amb).into_iter().find(|a| a.manager.as_ref().is_some_and(|m| m.id == name))
}
