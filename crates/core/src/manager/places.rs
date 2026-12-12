//! The places a package manager keeps outside a program's own folder (docs/package-managers.md): Scoop's `persist\<name>` and cache files, and the
//! record Chocolatey leaves of a package whose own uninstaller ran (`lib\<id>`, `.chocolatey\<id>.*`, the meta package's two). Exact paths only: each
//! loses the one `OutsideAllowedZone` block, at scan, at apply (same `evaluate`) and at restore (by shape). Nothing a manager file says picks a path.
use super::*;
use crate::paths::same_or_inside;

pub struct Place {
    pub path: PathBuf,
    pub group: Group,
    pub detail: String,
    /// The Chocolatey record is one choice: its folders are applied and restored together.
    pub together: Option<String>,
}

const CACHE_MAX: usize = 200;
const SNAPSHOTS_MAX: usize = 5000;

/// May places under this program's manager root lose the zone block in this process (B4)? The root is the one found now; an elevated or protected
/// process also needs the root to lie in the own profile or be writable by administrators only (otherwise a standard user could make an elevated
/// process delete what they chose by planting a root).
pub fn place_trusted(env: &Env, info: &ManagerInfo) -> bool {
    let r = roots(env);
    let current = match info.kind {
        ManagerKind::Scoop => r.scoop,
        ManagerKind::Chocolatey => r.choco,
        _ => None,
    };
    if !current.is_some_and(|c| norm(&c.path) == norm(&info.root)) {
        return false;
    }
    if env.sandbox || !(env.protected || crate::elevation::is_elevated()) {
        return true;
    }
    env.folders.profile.as_deref().is_some_and(|p| same_or_inside(&info.root, p)) || admin_only_paths(std::slice::from_ref(&info.root))
}

/// Present or cannot be told: a place that cannot be looked at still counts as there.
fn exists(p: &Path) -> bool {
    crate::paths::present_link(p)
}

/// The folder names `<id>.<version>` under `.chocolatey` (the rest starts with a digit, so `git.install.2.0` is not a snapshot of `git`).
fn snapshot_names(root: &Path, id: &str) -> Vec<String> {
    let prefix = format!("{}.", id.to_lowercase());
    let Ok(rd) = std::fs::read_dir(root.join(".chocolatey")) else { return vec![] };
    rd.flatten().take(SNAPSHOTS_MAX).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.to_lowercase().strip_prefix(&prefix).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))).collect()
}

/// Which package ids a Chocolatey program's record names: its own and its folded meta package.
fn choco_ids(info: &ManagerInfo) -> Vec<&str> {
    info.meta.iter().chain([&info.id]).map(String::as_str).filter(|i| valid_choco_id(i)).collect()
}

/// The places of a program that has a manager label, now: only the ones that exist. Global Scoop never has any.
// shortcut: Scoop's own cache folder `<root>\cache` only (a custom SCOOP_CACHE is not offered), at most 200 cache files; Chocolatey's record only for a
// program with an Uninstall entry of its own (a `choco:` row is removed by Chocolatey, which cleans its own record); upgrade: when the lab or users
// show a leftover there.
pub fn place_paths(env: &Env, app: &InstalledApp) -> Vec<Place> {
    let Some(info) = app.manager.as_ref().filter(|i| !i.global) else { return vec![] };
    if !place_trusted(env, info) {
        return vec![];
    }
    let mut out = Vec::new();
    match info.kind {
        ManagerKind::Scoop if valid_scoop_name(&info.id) => {
            let persist = info.root.join("persist").join(&info.id);
            if exists(&persist) {
                out.push(Place { path: persist, group: Group::Data, detail: "Scoop's persist folder of this program".into(), together: None });
            }
            let prefix = format!("{}#", info.id.to_lowercase());
            if let Ok(rd) = std::fs::read_dir(info.root.join("cache")) {
                for e in rd.flatten().take(CACHE_MAX * 20) {
                    if out.len() > CACHE_MAX {
                        break;
                    }
                    if e.file_name().to_string_lossy().to_lowercase().starts_with(&prefix) && e.file_type().is_ok_and(|t| t.is_file()) {
                        out.push(Place { path: e.path(), group: Group::Data, detail: "a download Scoop kept for this program".into(), together: None });
                    }
                }
            }
        }
        ManagerKind::Chocolatey if !app.sources.is_empty() => {
            let together = Some(format!("choco:{}", info.id));
            for id in choco_ids(info) {
                let lib = info.root.join("lib").join(id);
                if exists(&lib) {
                    out.push(Place { path: lib, group: Group::Data, detail: format!("Chocolatey's folder of the package {id}"), together: together.clone() });
                }
                for n in snapshot_names(&info.root, id) {
                    out.push(Place { path: info.root.join(".chocolatey").join(n), group: Group::Data, detail: format!("Chocolatey's record of the package {id}"), together: together.clone() });
                }
            }
        }
        _ => {}
    }
    out
}

/// Whether `path` is one of this program's manager places right now (scan and apply).
pub fn is_place(env: &Env, app: &InstalledApp, path: &Path) -> bool {
    app.manager.is_some() && place_paths(env, app).iter().any(|p| norm(&p.path) == norm(path))
}

/// `is_place` by shape for a restore: it puts back what an apply took, under the root the operation recorded.
pub fn is_place_shape(app: &InstalledApp, path: &Path) -> bool {
    let Some(info) = app.manager.as_ref().filter(|i| !i.global) else { return false };
    let (Some(parent), Some(name)) = (path.parent(), path.file_name().map(|n| n.to_string_lossy().to_lowercase())) else { return false };
    let under = |d: &str| norm(parent) == norm(&info.root.join(d));
    let snapshot = |id: &str| name.strip_prefix(&format!("{}.", id.to_lowercase())).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
    match info.kind {
        ManagerKind::Scoop if valid_scoop_name(&info.id) => (under("persist") && name == info.id.to_lowercase()) || (under("cache") && name.starts_with(&format!("{}#", info.id.to_lowercase()))),
        ManagerKind::Chocolatey if !app.sources.is_empty() => choco_ids(info).into_iter().any(|id| (under("lib") && name == id.to_lowercase()) || (under(".chocolatey") && snapshot(id))),
        _ => false,
    }
}

/// Why a place must wait: the program is still there (Scoop's app folder, a Chocolatey program's Uninstall entry), or None.
pub fn still_installed(app: &InstalledApp) -> Option<String> {
    let info = app.manager.as_ref()?;
    match info.kind {
        ManagerKind::Scoop if exists(&info.root.join("apps").join(&info.id)) => Some("the program is still installed in Scoop".into()),
        ManagerKind::Chocolatey if app.sources.iter().any(crate::registry::exists) => Some("the program's own entry still exists".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choco_app(root: &Path, meta: Option<&str>) -> InstalledApp {
        let mut a = InstalledApp {
            shared_component: false,
            id: "HKCU64:Foo".into(), key_name: "Foo".into(), sources: vec![RegPath::new(Hive::Hkcu, View::V64, r"Software\x\Uninstall\Foo".to_string())], display_name: "Foo".into(), display_version: None,
            publisher: None, install_location: None, display_icon: None, uninstall_string: None, quiet_uninstall_string: None, modify_path: None, install_date: None,
            estimated_size_kb: None, windows_installer: false, product_code: None, per_user: true, hidden: None, package: None, manager: None,
        };
        a.manager = Some(ManagerInfo { kind: ManagerKind::Chocolatey, id: "foo".into(), version: None, global: false, root: root.to_path_buf(), root_from: RootFrom::Env, bucket: None, description: None, meta: meta.map(String::from), deps: vec![], route: true, no_route: None, user_override: false });
        a
    }

    #[test]
    fn shapes() {
        let root = Path::new(r"C:\ProgramData\chocolatey");
        let a = choco_app(root, Some("foo-meta"));
        let p = |s: &str| root.join(s);
        for ok in [r"lib\foo", r"lib\FOO-META", r".chocolatey\foo.1.0.0", r".chocolatey\foo-meta.2"] {
            assert!(is_place_shape(&a, &p(ok)), "{ok}");
        }
        for bad in [r"lib\other", r"lib", r".chocolatey\foo.install.1.0", r".chocolatey\foo", r"lib\foo\tools", r"bin\foo", r".chocolatey\foox.1.0"] {
            assert!(!is_place_shape(&a, &p(bad)), "{bad}");
        }
        assert!(!is_place_shape(&a, &Path::new(r"C:\other").join(r"lib\foo")), "another root");
        let mut s = a.clone();
        s.sources.clear();
        assert!(!is_place_shape(&s, &p(r"lib\foo")), "a choco: row has no places");
    }
}
