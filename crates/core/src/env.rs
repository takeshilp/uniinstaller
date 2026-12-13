//! The environment every operation runs against: folders, registry roots, data dir.
//! Real system or a sandbox; destructive code never reads real locations except through `Env`.
use crate::model::{Hive, RegPath, Scope, StartupKind, View};
use crate::paths::{canonical, is_local_abs, norm};
use crate::{Error, Result};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;
use windows::core::GUID;

pub const SANDBOX_MARKER: &str = ".uniinstaller-sandbox";
pub const SANDBOX_VAR: &str = "UNIINSTALLER_SANDBOX";
pub const TEST_KEY_PREFIX: &str = r"Software\uniinstaller-tests";
/// The Tauri identifier (`src-tauri/tauri.conf.json`, kept equal by a test there): the GUI's WebView2 profile lives in
/// `%LOCALAPPDATA%\<identifier>`, so it is a protected tree and never traced.
pub const APP_IDENTIFIER: &str = "io.github.takeshilp.uniinstaller";
const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce";
const APPROVED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const SYSTEM_APP_DATA: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
const POLICY_RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run";
const IFEO: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
const SILENT_EXIT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SilentProcessExit";
const WINLOGON: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";
const NT_WINDOWS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Windows";
const APP_COMPAT_LAYERS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
const APP_COMPAT_STORE: &str = r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store";
const APP_PATHS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
const INSTALLER_DATA: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData";
const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";
const INSTALLER_FOLDERS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\Folders";
const INSTALLER_DEPS: &str = r"SOFTWARE\Classes\Installer\Dependencies";
const SYSTEM_ENV: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
const SHARED_DLLS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs";
pub(crate) const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion";
pub(crate) const PROFILE_LIST: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";

#[derive(Clone, Debug, Default)]
pub struct Folders {
    /// Zones where file leftovers may be proposed.
    pub program_files: Vec<PathBuf>,
    pub app_data: Vec<PathBuf>,
    pub start_menu: Vec<PathBuf>,
    pub desktops: Vec<PathBuf>,
    /// The Startup folders, user and common: read by `who`.
    pub startup: Vec<PathBuf>,
    /// Blocked if equal to or an ancestor of the candidate's path (inside is allowed).
    pub protected_roots: Vec<PathBuf>,
    /// Blocked if equal, ancestor or inside.
    pub protected_trees: Vec<PathBuf>,
    pub windows_dir: PathBuf,
    /// Used to resolve bare exe names; real even in the sandbox.
    pub system_dir: PathBuf,
    /// The folder that holds every user's profile, and the current user's own profile (a forced removal refuses other users').
    pub user_profiles: Option<PathBuf>,
    pub profile: Option<PathBuf>,
    /// `%LOCALAPPDATA%\Packages` when its canonical form lies inside `profile` (docs/store-apps.md, D9); None otherwise: a redirected LocalAppData
    /// gives no data folder, no keep and no `Group::Package` exception.
    pub packages_data: Option<PathBuf>,
    /// `<ProgramFiles>\ModifiableWindowsApps`: a protected root (the mutable folder of a package is report only).
    pub mutable_apps: Option<PathBuf>,
    /// The known folders by name as `Folders::system` read them (`ProgramFilesX86`, `Programs`, `Desktop`, ...); the sandbox's stand-ins in a sandbox.
    /// Read by `usage` to resolve Windows' known-folder prefixes in UserAssist names.
    pub named: HashMap<&'static str, PathBuf>,
    /// The same folders as `SHGetKnownFolderPath` returned them, before canonicalization (a moved ProgramData or a junctioned profile keeps its
    /// own spelling here). Read by the orphans report to know every spelling of a root (docs/orphans.md).
    pub raw: HashMap<&'static str, PathBuf>,
}

impl Folders {
    pub fn zone_roots(&self) -> impl Iterator<Item = &PathBuf> {
        self.program_files.iter().chain(&self.app_data).chain(&self.start_menu).chain(&self.desktops)
    }

    /// Builds the classified folder set from named folders. Folders that exist are canonicalized.
    pub fn build(named: &HashMap<&'static str, PathBuf>, data_dir: &Path) -> Result<Folders> {
        for req in ["Windows", "System", "ProgramFiles", "ProgramData", "Profile", "RoamingAppData", "LocalAppData"] {
            if !named.contains_key(req) {
                return Err(Error(format!("known folder {req} could not be resolved")));
            }
        }
        let n: HashMap<&'static str, PathBuf> =
            named.iter().map(|(k, v)| (*k, if crate::paths::present(v) { canonical(v).unwrap_or_else(|_| v.clone()) } else { v.clone() })).collect();
        let get = |k: &str| n.get(k).cloned();
        let list = |ks: &[&str]| -> Vec<PathBuf> { ks.iter().filter_map(|k| get(k)).collect() };
        let program_files = list(&["ProgramFiles", "ProgramFilesX86", "UserProgramFiles"]);
        let app_data = list(&["RoamingAppData", "LocalAppData", "LocalAppDataLow", "ProgramData"]);
        let start_menu = list(&["Programs", "CommonPrograms"]);
        let desktops = list(&["Desktop", "PublicDesktop"]);
        let startup = list(&["Startup", "CommonStartup"]);

        let mutable_apps = get("ProgramFiles").map(|p| p.join("ModifiableWindowsApps"));
        let packages_data = get("LocalAppData").map(|p| p.join("Packages")).filter(|p| {
            // A folder that exists is judged by its canonical form (a junction out of the profile gives None); one that does not exist yet keeps its parent's.
            let c = if crate::paths::present(p) { canonical(p).unwrap_or_else(|_| p.clone()) } else { p.clone() };
            get("Profile").is_some_and(|prof| crate::paths::is_inside(&c, &prof))
        });
        let mut roots = list(&[
            "UserProfiles", "Profile", "Public", "ProgramFiles", "ProgramFilesX86", "ProgramData", "RoamingAppData", "LocalAppData",
            "LocalAppDataLow", "UserProgramFiles", "Programs", "CommonPrograms", "StartMenu", "CommonStartMenu", "Startup", "CommonStartup",
        ]);
        // An unreadable list of profiles would leave them unprotected: refused (a missing folder is an empty list).
        let profiles = |up: &Path| match std::fs::read_dir(up) {
            Ok(rd) => Ok(rd.flatten().map(|e| e.path()).collect::<Vec<_>>()),
            Err(e) if crate::paths::is_absent_error(&e) => Ok(vec![]),
            Err(e) => Err(Error(format!("cannot list the user profiles in {}: {e}", up.display()))),
        };
        let profile_dirs = match get("UserProfiles") {
            Some(up) => profiles(&up)?,
            None => vec![],
        };
        roots.extend(profile_dirs.iter().filter(|p| crate::paths::look(p) != crate::paths::Look::File).cloned());
        if let Ok(t) = canonical(&std::env::temp_dir()) {
            roots.push(t);
        }
        for z in program_files.iter().chain(&app_data).chain(&start_menu).chain(&desktops) {
            roots.push(z.clone());
        }
        roots.extend(mutable_apps.clone());

        let mut trees = list(&[
            "Windows", "ProgramFilesCommon", "ProgramFilesCommonX86", "Documents", "Pictures", "Videos", "Music", "Downloads", "SavedGames",
            "Desktop", "PublicDesktop", "PublicDocuments", "PublicDownloads", "PublicMusic", "PublicPictures", "PublicVideos", "SkyDrive",
        ]);
        let sub = |k: &str, s: &str| get(k).map(|p| p.join(s));
        trees.extend([
            sub("ProgramFiles", "WindowsApps"),
            sub("ProgramData", "Microsoft"),
            sub("ProgramData", "Package Cache"),
            // per-user Burn bundles (WiX) cache their installers here; another bundle may still need its own
            sub("LocalAppData", "Package Cache"),
            sub("RoamingAppData", "Microsoft"),
            sub("LocalAppData", "Microsoft"),
            sub("LocalAppData", "Packages"),
            // the GUI's WebView2 profile (Tauri identifier)
            sub("LocalAppData", APP_IDENTIFIER),
            sub("RoamingAppData", APP_IDENTIFIER),
            // the protected store (docs/elevation.md) and the user store: an operation never touches either
            sub("ProgramData", crate::store::ROOT),
            sub("LocalAppData", "uniinstaller-data"),
        ]
        .into_iter()
        .flatten());
        trees.push(data_dir.to_path_buf());
        if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
            trees.push(canonical(&d).unwrap_or(d));
        }
        // Other users' profiles and Default: every plain folder in UserProfiles except our own profile and Public is a protected tree (docs/profiles.md).
        // shortcut: a profile folder outside UserProfiles (a moved profile) is not a protected tree (it is outside every zone unless a program's install
        // folder lies in it), and a profile created after the start is not one until the next start; add the ProfileList folders here if one shows up.
        // A folder that cannot be looked at stays a protected tree.
        let mine: Vec<String> = [get("Profile"), get("Public")].into_iter().flatten().map(|p| norm(&p)).collect();
        trees.extend(profile_dirs.iter().filter(|p| crate::paths::real_dir_state(p) != Some(false) && !mine.contains(&norm(p))).cloned());
        Ok(Folders {
            program_files,
            app_data,
            start_menu,
            desktops,
            startup,
            protected_roots: roots,
            protected_trees: trees,
            windows_dir: n["Windows"].clone(),
            system_dir: n["System"].clone(),
            user_profiles: get("UserProfiles"),
            profile: get("Profile"),
            packages_data,
            mutable_apps,
            named: n,
            raw: named.clone(),
        })
    }

    /// The real machine's folders (Known Folders API, never hardcoded drive letters).
    pub fn system(data_dir: &Path) -> Result<Folders> {
        let ids: &[(&'static str, &GUID)] = &[
            ("Windows", &FOLDERID_Windows),
            ("System", &FOLDERID_System),
            ("ProgramFiles", &FOLDERID_ProgramFiles),
            ("ProgramFilesX86", &FOLDERID_ProgramFilesX86),
            ("ProgramFilesCommon", &FOLDERID_ProgramFilesCommon),
            ("ProgramFilesCommonX86", &FOLDERID_ProgramFilesCommonX86),
            ("ProgramData", &FOLDERID_ProgramData),
            ("UserProfiles", &FOLDERID_UserProfiles),
            ("Profile", &FOLDERID_Profile),
            ("Public", &FOLDERID_Public),
            ("RoamingAppData", &FOLDERID_RoamingAppData),
            ("LocalAppData", &FOLDERID_LocalAppData),
            ("LocalAppDataLow", &FOLDERID_LocalAppDataLow),
            ("UserProgramFiles", &FOLDERID_UserProgramFiles),
            ("Programs", &FOLDERID_Programs),
            ("CommonPrograms", &FOLDERID_CommonPrograms),
            ("StartMenu", &FOLDERID_StartMenu),
            ("CommonStartMenu", &FOLDERID_CommonStartMenu),
            ("Startup", &FOLDERID_Startup),
            ("CommonStartup", &FOLDERID_CommonStartup),
            ("Desktop", &FOLDERID_Desktop),
            ("PublicDesktop", &FOLDERID_PublicDesktop),
            ("Documents", &FOLDERID_Documents),
            ("Pictures", &FOLDERID_Pictures),
            ("Videos", &FOLDERID_Videos),
            ("Music", &FOLDERID_Music),
            ("Downloads", &FOLDERID_Downloads),
            ("SavedGames", &FOLDERID_SavedGames),
            ("PublicDocuments", &FOLDERID_PublicDocuments),
            ("PublicDownloads", &FOLDERID_PublicDownloads),
            ("PublicMusic", &FOLDERID_PublicMusic),
            ("PublicPictures", &FOLDERID_PublicPictures),
            ("PublicVideos", &FOLDERID_PublicVideos),
            ("SkyDrive", &FOLDERID_SkyDrive),
        ];
        let mut named = HashMap::new();
        for (name, id) in ids {
            // A folder that fails (for example UserProgramFiles is absent) is skipped.
            if let Some(p) = known_folder(id) {
                named.insert(*name, p);
            }
        }
        Folders::build(&named, data_dir)
    }
}

/// One known folder by id, or None when Windows has none.
pub(crate) fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the returned PWSTR is freed with CoTaskMemFree right after copying.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0 as *const _));
        s.ok().map(PathBuf::from)
    }
}

/// One key that holds startup commands: a value per command (docs/startup.md). `approved` is the StartupApproved key that holds the on/off flag of
/// each value, `None` for a place that has none (RunOnce, policy).
#[derive(Clone, Debug)]
pub struct RunPlace {
    pub key: RegPath,
    pub approved: Option<RegPath>,
    pub scope: Scope,
    pub kind: StartupKind,
}

/// A Startup folder and the StartupApproved key of its files.
#[derive(Clone, Debug)]
pub struct FolderPlace {
    pub dir: PathBuf,
    pub approved: RegPath,
    pub scope: Scope,
}

/// Where the startup manager reads and writes (`startup.rs`). In a sandbox every machine place is an HKCU stand-in; its `scope` says what the
/// real place would be, so the GUI routes it through the helper.
#[derive(Clone, Debug)]
pub struct StartupPlaces {
    pub keys: Vec<RunPlace>,
    pub folders: Vec<FolderPlace>,
    /// `...\AppModel\SystemAppData`: a key per package family, a key per startup task below it with a `State` value.
    pub packages: RegPath,
    /// The sandbox's stand-in for Security Center (a value per protected product folder); `None` on the real system, where WMI is asked.
    pub security: Option<RegPath>,
}

/// Where the Explorer menu verbs and the off marker live: the classes root (`HKCU\Software\Classes`) and Tauri's own product key (`HKCU\Software\github\Uniinstaller`).
#[derive(Clone, Debug)]
pub struct MenuPlaces {
    pub classes: RegPath,
    pub marker: RegPath,
}

/// Places only the orphans report reads (docs/orphans.md): the scan and `who` never do.
#[derive(Clone, Debug)]
pub struct OrphanPlaces {
    /// The user's and the machine's environment variables: one value per variable.
    pub env_vars: Vec<RegPath>,
    /// `...\Installer\Folders`: the value names are folders installers registered.
    pub installer_folders: RegPath,
    /// Burn dependency providers (`...\Classes\Installer\Dependencies`): a key per provider, with a `Dependents` key below it.
    pub installer_deps: Vec<RegPath>,
    /// `...\Windows\CurrentVersion`: `ProgramFilesDir`, `ProgramW6432Dir` and `ProgramFilesDir (x86)` are other spellings of the Program Files roots.
    pub current_version: RegPath,
}

/// How the registry search (`mentions.rs`) maps a physical key to the logical (view, path) the rest of the crate uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootKind {
    /// HKCU: shared between the views, never mapped.
    User,
    /// The user's classes: `Wow6432Node\<redirected name>` is the 32-bit view of that name.
    UserClasses,
    /// HKLM `SOFTWARE`: `WOW6432Node\X` is the 32-bit view of `X`, and the redirected names under `Classes\WOW6432Node` are 32-bit.
    MachineSoftware,
    /// One machine key whose values are read (never its subkeys).
    Machine,
}

/// One root of the registry search. `skip` lists physical key paths (lower case, relative to the hive) that another root owns.
#[derive(Clone, Debug)]
pub struct MentionRoot {
    pub key: RegPath,
    pub kind: RootKind,
    pub recurse: bool,
    pub skip: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Env {
    pub folders: Folders,
    /// Startup places (docs/startup.md).
    pub startup: StartupPlaces,
    /// Preference order: HKLM64, HKLM32, HKCU64, HKCU32.
    pub uninstall_roots: Vec<RegPath>,
    pub run_roots: Vec<RegPath>,
    /// Run, RunOnce and the policy Run keys: one command per value (read by `who`).
    pub autoruns: Vec<RegPath>,
    /// `Image File Execution Options` and `SilentProcessExit`: one key per exe (read by `who`).
    pub ifeo: Vec<RegPath>,
    /// The Winlogon key (read by `who`).
    pub winlogon: Vec<RegPath>,
    /// The `...\Windows NT\CurrentVersion\Windows` key that holds `AppInit_DLLs` (read by `who`).
    pub appinit: Vec<RegPath>,
    /// AppCompatFlags keys whose value names are paths (read by `who`).
    pub app_compat: Vec<RegPath>,
    /// The sandbox's stand-in for WMI event consumers (a key per consumer); `None` on the real system, where WMI is queried.
    pub wmi: Option<RegPath>,
    pub app_paths_roots: Vec<RegPath>,
    pub software_roots: Vec<RegPath>,
    /// `...\Installer\UserData`: Windows Installer's per-user component registrations (read by `force::check`).
    pub installer_data: RegPath,
    /// `...\SharedDLLs` (both views on the real system): reference counts installers keep for shared files (read by `msi::Live`).
    pub shared_dlls: Vec<RegPath>,
    /// `...\Services` (read by `force::check` and `sysobj`).
    pub services: RegPath,
    /// HKLM `ProfileList`: the only source of other users' SIDs and profile folders (docs/profiles.md).
    pub profile_list: RegPath,
    /// `HKEY_USERS`, read only: the hives of the users who are signed in. Below `<SID>` the sandbox mirrors the real layout.
    pub users: RegPath,
    /// The sandbox's stand-in for the Task Scheduler (`sysobj`): a key per task folder and task. `None` on the real system, where
    /// tasks are read and changed through the Task Scheduler API.
    pub tasks: Option<RegPath>,
    /// Classes roots whose `<key>\shell\<verb>\command` values are read for file and protocol handlers (docs/references.md). The 64-bit view only:
    /// ProgIDs are shared between the views (measured: the same 709 commands in both).
    pub classes: Vec<RegPath>,
    /// CLSID roots read for COM servers. CLSID is redirected, so both views of HKLM and HKCU.
    pub clsid: Vec<RegPath>,
    /// The firewall's local rule store: one rule string per value.
    pub firewall_rules: RegPath,
    /// Group Policy and MDM firewall rule stores, read like the local store but never removed: the policy's administrator owns them (docs/firewall.md).
    pub firewall_policy: Vec<RegPath>,
    /// The sandbox's stand-in for the package manager (`msix`): a key per package full name. `None` on the real system, where packages are
    /// read and changed through `Windows.Management.Deployment`. A sandbox without it, or it without a sandbox, is an error in `msix`.
    pub packages: Option<RegPath>,
    /// `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore` (readable without rights): `Applications`, `InboxApplications` and `Deprovisioned` list the
    /// packages Windows installs for every new user (docs/provisioned.md). In a sandbox it is a stand-in below the test key, and the only one Uniinstaller writes.
    pub provisioned: RegPath,
    /// `...\Services\EventLog`: a key per log, a key per event source below it.
    pub event_log: RegPath,
    /// HKCU `...\AppModel\Repository\Packages`: a key per package of this user; `<pkg>\<app>\Capabilities\URLAssociations` lists the schemes it declares
    /// (read by `references::package_declares`; the sandbox's own stand-in, distinct from `packages`).
    pub package_repo: RegPath,
    /// HKCU MuiCache and UserAssist (usage traces, docs/usage-traces.md). Layers and the Compatibility Assistant store are in `app_compat`.
    pub mui_cache: RegPath,
    pub user_assist: RegPath,
    /// HKCU places that name a program by its application ID or its path (docs/usage-traces.md, "By AUMID"): the Start tiles' `TileProperties`,
    /// `Explorer\FeatureUsage`, the notification settings and `Classes\AppUserModelId`.
    pub tile_props: RegPath,
    pub feature_usage: RegPath,
    pub notify_settings: RegPath,
    pub aumid_classes: RegPath,
    /// HKCU `Software\Valve\Steam\ActiveProcess`: `ActiveUser` is the account number of the signed-in Steam user (docs/launchers.md).
    pub steam: RegPath,
    /// Browser extension places (docs/browser-extensions.md): the registry roots browsers read, Group Policy files, management facts.
    pub browsers: crate::browser::BrowserPlaces,
    /// The Explorer menu's places (docs/explorer-menu.md).
    pub menu: MenuPlaces,
    /// Where the package managers live (docs/package-managers.md): plain data; `manager::roots` reads the file system when asked.
    pub managers: crate::manager::Inputs,
    /// The orphans report's own places.
    pub orphans: OrphanPlaces,
    /// Windows Installer's per-product keys, named by the squished product code (`msi::squish`): `[0]` the machine's (`HKLM\SOFTWARE\Classes\Installer\Products`), `[1]` the
    /// user's (`HKCU\Software\Microsoft\Installer\Products`), never the merged `HKCR` view. Read for `ProductIcon` only (`icon.rs`).
    pub installer_products: [RegPath; 2],
    /// `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager`: `PendingFileRenameOperations` and `...2` list the files Windows deletes or renames at the next
    /// restart (docs/locked.md, `pending.rs`). The key is 64-bit by nature (WOW64 does not redirect it): do not "fix" the view.
    pub pending_renames: RegPath,
    /// Where the registry search walks (docs/mentions.md).
    pub mention_roots: Vec<MentionRoot>,
    pub data_dir: PathBuf,
    pub sandbox: bool,
    /// Only a sandbox env: the folder and the registry base key a test or debug run may touch. A lifted block and a no-copy delete outside it are refused
    /// (`OUTSIDE_SANDBOX`, docs/safety.md "Lifting a block by hand"): the sandbox uses the real Windows folders, so a lifted row could otherwise reach the real system.
    pub sandbox_scope: Option<(PathBuf, RegPath)>,
    /// `data_dir` is the protected store, opened and checked by `store::open` (docs/elevation.md). Only `store::open` sets it.
    pub protected: bool,
}

impl Env {
    // shortcut: elevating with a different admin account changes %LOCALAPPDATA% and the SID, so that account has its own stores and its history looks
    // empty; the slice-1b helper works for the original account.
    pub fn system() -> Result<Env> {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or_else(|| Error("LOCALAPPDATA is not set".into()))?;
        let data_dir = local.join("uniinstaller-data");
        let both = |hives: &[(Hive, View)], p: &str| hives.iter().map(|(h, v)| RegPath::new(*h, *v, p)).collect::<Vec<_>>();
        use Hive::*;
        use View::*;
        let mut folders = Folders::system(&data_dir)?;
        let managers = crate::manager::Inputs::real(&folders.named);
        folders.protected_roots.extend(crate::manager::protected_paths(&managers));
        let startup = real_startup(&folders);
        let browsers = crate::browser::real_places(&folders);
        Ok(Env {
            folders,
            startup,
            uninstall_roots: both(&[(Hklm, V64), (Hklm, V32), (Hkcu, V64), (Hkcu, V32)], UNINSTALL),
            run_roots: both(&[(Hkcu, V64), (Hklm, V64), (Hklm, V32)], RUN),
            autoruns: [(Hkcu, V64), (Hklm, V64), (Hklm, V32)]
                .iter()
                .flat_map(|(h, v)| [RUN, RUN_ONCE, POLICY_RUN].map(|p| RegPath::new(*h, *v, p)))
                .collect(),
            ifeo: [both(&[(Hklm, V64), (Hklm, V32)], IFEO), both(&[(Hklm, V64), (Hklm, V32)], SILENT_EXIT)].concat(),
            winlogon: both(&[(Hklm, V64), (Hklm, V32), (Hkcu, V64)], WINLOGON),
            appinit: both(&[(Hklm, V64), (Hklm, V32)], NT_WINDOWS),
            app_compat: [both(&[(Hkcu, V64), (Hklm, V64), (Hklm, V32)], APP_COMPAT_LAYERS), both(&[(Hkcu, V64)], APP_COMPAT_STORE)].concat(),
            wmi: None,
            app_paths_roots: both(&[(Hklm, V64), (Hklm, V32), (Hkcu, V64)], APP_PATHS),
            software_roots: vec![RegPath::new(Hkcu, V64, "Software"), RegPath::new(Hklm, V64, "SOFTWARE"), RegPath::new(Hklm, V32, "SOFTWARE")],
            installer_data: RegPath::new(Hklm, V64, INSTALLER_DATA),
            shared_dlls: both(&[(Hklm, V64), (Hklm, V32)], SHARED_DLLS),
            services: RegPath::new(Hklm, V64, SERVICES),
            profile_list: RegPath::new(Hklm, V64, PROFILE_LIST),
            users: RegPath::new(Hku, V64, ""),
            tasks: None,
            classes: vec![RegPath::new(Hklm, V64, r"SOFTWARE\Classes"), RegPath::new(Hkcu, V64, r"Software\Classes")],
            clsid: [both(&[(Hklm, V64), (Hklm, V32)], r"SOFTWARE\Classes\CLSID"), both(&[(Hkcu, V64), (Hkcu, V32)], r"Software\Classes\CLSID")].concat(),
            firewall_rules: RegPath::new(Hklm, V64, r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules"),
            // shortcut: the MDM path is unverified (absent on the measured machine, which has no MDM rules), upgrade: measure a managed machine.
            firewall_policy: vec![
                RegPath::new(Hklm, V64, r"SOFTWARE\Policies\Microsoft\WindowsFirewall\FirewallRules"),
                RegPath::new(Hklm, V64, r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\Mdm\FirewallRules"),
            ],
            event_log: RegPath::new(Hklm, V64, r"SYSTEM\CurrentControlSet\Services\EventLog"),
            mui_cache: RegPath::new(Hkcu, V64, r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache"),
            user_assist: RegPath::new(Hkcu, V64, r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist"),
            tile_props: RegPath::new(Hkcu, V64, r"Software\Microsoft\Windows\CurrentVersion\Start\TileProperties"),
            feature_usage: RegPath::new(Hkcu, V64, r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage"),
            notify_settings: RegPath::new(Hkcu, V64, r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings"),
            aumid_classes: RegPath::new(Hkcu, V64, r"Software\Classes\AppUserModelId"),
            steam: RegPath::new(Hkcu, V64, r"Software\Valve\Steam\ActiveProcess"),
            package_repo: RegPath::new(Hkcu, V64, r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages"),
            packages: None,
            provisioned: RegPath::new(Hklm, V64, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore"),
            browsers,
            menu: MenuPlaces { classes: RegPath::new(Hkcu, V64, r"Software\Classes"), marker: RegPath::new(Hkcu, V64, r"Software\github\Uniinstaller") },
            managers,
            installer_products: [RegPath::new(Hklm, V64, r"SOFTWARE\Classes\Installer\Products"), RegPath::new(Hkcu, V64, r"Software\Microsoft\Installer\Products")],
            pending_renames: RegPath::new(Hklm, V64, r"SYSTEM\CurrentControlSet\Control\Session Manager"),
            orphans: OrphanPlaces {
                env_vars: vec![RegPath::new(Hkcu, V64, "Environment"), RegPath::new(Hklm, V64, SYSTEM_ENV)],
                installer_folders: RegPath::new(Hklm, V64, INSTALLER_FOLDERS),
                installer_deps: vec![RegPath::new(Hklm, V64, INSTALLER_DEPS), RegPath::new(Hkcu, V64, r"Software\Classes\Installer\Dependencies")],
                current_version: RegPath::new(Hklm, V64, CURRENT_VERSION),
            },
            mention_roots: vec![
                // HKCU\Software\Classes is a registry link: the user's classes are their own root
                MentionRoot { key: RegPath::new(Hkcu, V64, ""), kind: RootKind::User, recurse: true, skip: vec![TEST_KEY_PREFIX.to_lowercase()] },
                MentionRoot { key: RegPath::new(Hkcu, V64, r"Software\Classes"), kind: RootKind::UserClasses, recurse: true, skip: vec![] },
                MentionRoot { key: RegPath::new(Hklm, V64, "SOFTWARE"), kind: RootKind::MachineSoftware, recurse: true, skip: vec![] },
                MentionRoot { key: RegPath::new(Hklm, V64, SYSTEM_ENV), kind: RootKind::Machine, recurse: false, skip: vec![] },
                MentionRoot { key: RegPath::new(Hklm, V64, r"SYSTEM\CurrentControlSet\Control\Session Manager\AppCertDlls"), kind: RootKind::Machine, recurse: false, skip: vec![] },
            ],
            data_dir,
            sandbox: false,
            sandbox_scope: None,
            protected: false,
        })
    }

    /// Folders under `root`, registry under `HKCU\Software\uniinstaller-tests\<tag>`.
    pub fn sandbox(root: &Path, tag: &str) -> Env {
        assert!(valid_tag(tag), "invalid sandbox tag");
        // The root may be an 8.3 path such as C:\Users\LONGNA~1\...
        let root = canonical(root).unwrap_or_else(|_| root.to_path_buf());
        let r = |p: &str| root.join(p);
        let sm = r(r"users\me\AppData\Roaming\Microsoft\Windows\Start Menu");
        let csm = r(r"pd\Microsoft\Windows\Start Menu");
        let real = real_win_dirs();
        let named: HashMap<&'static str, PathBuf> = HashMap::from([
            ("Windows", real.0),
            ("System", real.1),
            ("ProgramFiles", r("pf")),
            ("ProgramFilesX86", r("pfx86")),
            ("ProgramFilesCommon", r(r"pf\Common Files")),
            ("ProgramFilesCommonX86", r(r"pfx86\Common Files")),
            ("ProgramData", r("pd")),
            ("UserProfiles", r("users")),
            ("Profile", r(r"users\me")),
            ("Public", r(r"users\Public")),
            ("RoamingAppData", r(r"users\me\AppData\Roaming")),
            ("LocalAppData", r(r"users\me\AppData\Local")),
            ("LocalAppDataLow", r(r"users\me\AppData\LocalLow")),
            ("UserProgramFiles", r(r"users\me\AppData\Local\Programs")),
            ("Programs", sm.join("Programs")),
            ("CommonPrograms", csm.join("Programs")),
            ("StartMenu", sm.clone()),
            ("CommonStartMenu", csm.clone()),
            ("Startup", sm.join(r"Programs\Startup")),
            ("CommonStartup", csm.join(r"Programs\Startup")),
            ("Desktop", r(r"users\me\Desktop")),
            ("PublicDesktop", r(r"users\Public\Desktop")),
            ("Documents", r(r"users\me\Documents")),
            ("Pictures", r(r"users\me\Pictures")),
            ("Videos", r(r"users\me\Videos")),
            ("Music", r(r"users\me\Music")),
            ("Downloads", r(r"users\me\Downloads")),
            ("SavedGames", r(r"users\me\Saved Games")),
            ("PublicDocuments", r(r"users\Public\Documents")),
            ("PublicDownloads", r(r"users\Public\Downloads")),
            ("PublicMusic", r(r"users\Public\Music")),
            ("PublicPictures", r(r"users\Public\Pictures")),
            ("PublicVideos", r(r"users\Public\Videos")),
        ]);
        let data_dir = r("data");
        let mut folders = Folders::build(&named, &data_dir).expect("sandbox folders are always complete");
        // the stand-in for the protected store (`store::dir`)
        folders.protected_trees.push(r(crate::store::SANDBOX_DIR));
        let managers = crate::manager::Inputs::sandbox(&root, &folders.named);
        folders.protected_roots.extend(crate::manager::protected_paths(&managers));
        let base = format!(r"{TEST_KEY_PREFIX}\{tag}");
        let k = |name: &str, v: View| RegPath::new(Hive::Hkcu, v, format!(r"{base}\{name}"));
        let startup = sandbox_startup(&folders, &k);
        let browsers = crate::browser::sandbox_places(&k, &root);
        Env {
            folders,
            startup,
            uninstall_roots: vec![k("Uninstall", View::V64), k("Uninstall32", View::V32)],
            run_roots: vec![k("Run", View::V64)],
            autoruns: vec![k("Run", View::V64), k("RunOnce", View::V64), k("PolicyRun", View::V64)],
            ifeo: vec![k("Ifeo", View::V64), k("SilentProcessExit", View::V64)],
            winlogon: vec![k("Winlogon", View::V64)],
            appinit: vec![k("AppInit", View::V64)],
            app_compat: vec![k("Layers", View::V64), k("CompatStore", View::V64)],
            wmi: Some(k("Wmi", View::V64)),
            app_paths_roots: vec![k("AppPaths", View::V64)],
            software_roots: vec![k("Software", View::V64)],
            installer_data: k("InstallerUserData", View::V64),
            shared_dlls: vec![k("SharedDLLs", View::V64)],
            services: k("Services", View::V64),
            profile_list: k("ProfileList", View::V64),
            users: k("Users", View::V64),
            tasks: Some(k("Tasks", View::V64)),
            classes: vec![k("Classes", View::V64)],
            clsid: vec![k(r"Classes\CLSID", View::V64), k("Clsid32", View::V32)],
            firewall_rules: k("FirewallRules", View::V64),
            firewall_policy: vec![k("FirewallPolicyRules", View::V64), k("FirewallMdmRules", View::V64)],
            event_log: k("EventLog", View::V64),
            package_repo: k("PackageRepo", View::V64),
            mui_cache: k("MuiCache", View::V64),
            user_assist: k("UserAssist", View::V64),
            tile_props: k("TileProps", View::V64),
            feature_usage: k("FeatureUsage", View::V64),
            notify_settings: k("NotifySettings", View::V64),
            aumid_classes: k("AumidClasses", View::V64),
            steam: k("SteamActive", View::V64),
            packages: Some(k("Packages", View::V64)),
            provisioned: k("AllUserStore", View::V64),
            browsers,
            menu: MenuPlaces { classes: k("MenuClasses", View::V64), marker: k("MenuMarker", View::V64) },
            managers,
            installer_products: [k("InstallerProductsMachine", View::V64), k("InstallerProductsUser", View::V64)],
            pending_renames: k("SessionManager", View::V64),
            orphans: OrphanPlaces {
                env_vars: vec![k("EnvUser", View::V64), k("EnvMachine", View::V64)],
                installer_folders: k("InstallerFolders", View::V64),
                installer_deps: vec![k("InstallerDeps", View::V64)],
                current_version: k("CurrentVersion", View::V64),
            },
            mention_roots: {
                let own = |n: &str| format!(r"{base}\{n}").to_lowercase();
                let root = |n: &str, kind, recurse| MentionRoot { key: k(n, View::V64), kind, recurse, skip: vec![] };
                vec![
                    // the stand-ins of the other roots lie below the base key: the user root leaves them to their own roots, and other users' hives (`Users`) are never walked
                    MentionRoot { key: RegPath::new(Hive::Hkcu, View::V64, base.clone()), kind: RootKind::User, recurse: true, skip: vec![own("MachineSoft"), own("UserClasses"), own("EnvMachine"), own("Users")] },
                    root("UserClasses", RootKind::UserClasses, true),
                    root("MachineSoft", RootKind::MachineSoftware, true),
                    root("EnvMachine", RootKind::Machine, false),
                ]
            },
            data_dir,
            sandbox: true,
            sandbox_scope: Some((root.clone(), RegPath::new(Hive::Hkcu, View::V64, base.clone()))),
            protected: false,
        }
    }

    /// `UNIINSTALLER_SANDBOX=<dir>` selects the sandbox; see `from_sandbox_var`.
    pub fn from_process_env() -> Result<Env> {
        Env::from_sandbox_var(std::env::var_os(SANDBOX_VAR))
    }

    /// Absent -> real system. Present (even empty) -> must be a local absolute existing directory with the
    /// marker file. It never falls back to the real system when the variable is present.
    pub fn from_sandbox_var(value: Option<OsString>) -> Result<Env> {
        let Some(v) = value else { return Env::system() };
        let bad = |why: &str| Err(Error(format!("{SANDBOX_VAR} is set but invalid: {why}")));
        let p = PathBuf::from(&v);
        if v.is_empty() {
            return bad("empty value");
        }
        if !is_local_abs(&p) {
            return bad("not a local absolute path");
        }
        if crate::paths::look(&p) != crate::paths::Look::Dir {
            return bad("directory does not exist");
        }
        if crate::paths::look(&p.join(SANDBOX_MARKER)) != crate::paths::Look::File {
            return bad("directory has no sandbox marker (run `uni sandbox-seed` first)");
        }
        Ok(Env::sandbox(&p, "sandbox"))
    }
}

/// The real places: HKCU and HKLM `Run`, `RunOnce` and the policy `Run` (HKLM `Run` and `RunOnce` in both views), the two Startup folders, and
/// StartupApproved always in the 64-bit view (`Run32` holds the flags of the 32-bit HKLM `Run`).
fn real_startup(folders: &Folders) -> StartupPlaces {
    use Hive::*;
    use View::*;
    let approved = |h: Hive, leaf: &str| RegPath::new(h, V64, format!(r"{APPROVED}\{leaf}"));
    let place = |h: Hive, v: View, p: &str, ap: Option<RegPath>, scope: Scope, kind: StartupKind| RunPlace { key: RegPath::new(h, v, p), approved: ap, scope, kind };
    let keys = vec![
        place(Hkcu, V64, RUN, Some(approved(Hkcu, "Run")), Scope::User, StartupKind::Run),
        place(Hkcu, V64, RUN_ONCE, None, Scope::User, StartupKind::RunOnce),
        place(Hkcu, V64, POLICY_RUN, None, Scope::User, StartupKind::Policy),
        place(Hklm, V64, RUN, Some(approved(Hklm, "Run")), Scope::Machine, StartupKind::Run),
        place(Hklm, V32, RUN, Some(approved(Hklm, "Run32")), Scope::Machine, StartupKind::Run),
        place(Hklm, V64, RUN_ONCE, None, Scope::Machine, StartupKind::RunOnce),
        place(Hklm, V32, RUN_ONCE, None, Scope::Machine, StartupKind::RunOnce),
        place(Hklm, V64, POLICY_RUN, None, Scope::Machine, StartupKind::Policy),
    ];
    let mut dirs = Vec::new();
    if let Some(d) = folders.named.get("Startup") {
        dirs.push(FolderPlace { dir: d.clone(), approved: approved(Hkcu, "StartupFolder"), scope: Scope::User });
    }
    if let Some(d) = folders.named.get("CommonStartup") {
        dirs.push(FolderPlace { dir: d.clone(), approved: approved(Hklm, "StartupFolder"), scope: Scope::Machine });
    }
    StartupPlaces { keys, folders: dirs, packages: RegPath::new(Hkcu, V64, SYSTEM_APP_DATA), security: None }
}

/// The sandbox's stand-ins under `HKCU\Software\uniinstaller-tests\<tag>`: the user `Run` is the one `run_roots` names, the machine places are keys of
/// their own whose `scope` stays `Machine` (the sandbox helper changes them), approved flags under `Approved` and `ApprovedMachine`.
fn sandbox_startup(folders: &Folders, k: &dyn Fn(&str, View) -> RegPath) -> StartupPlaces {
    use View::*;
    let place = |name: &str, v: View, ap: Option<&str>, scope: Scope, kind: StartupKind| RunPlace { key: k(name, v), approved: ap.map(|a| k(a, V64)), scope, kind };
    let keys = vec![
        place("Run", V64, Some(r"Approved\Run"), Scope::User, StartupKind::Run),
        place("RunOnce", V64, None, Scope::User, StartupKind::RunOnce),
        place("PolicyRun", V64, None, Scope::User, StartupKind::Policy),
        place("RunMachine", V64, Some(r"ApprovedMachine\Run"), Scope::Machine, StartupKind::Run),
        place("RunMachine32", V32, Some(r"ApprovedMachine\Run32"), Scope::Machine, StartupKind::Run),
        place("RunOnceMachine", V64, None, Scope::Machine, StartupKind::RunOnce),
        place("PolicyRunMachine", V64, None, Scope::Machine, StartupKind::Policy),
    ];
    let mut dirs = Vec::new();
    if let Some(d) = folders.named.get("Startup") {
        dirs.push(FolderPlace { dir: d.clone(), approved: k(r"Approved\StartupFolder", V64), scope: Scope::User });
    }
    if let Some(d) = folders.named.get("CommonStartup") {
        dirs.push(FolderPlace { dir: d.clone(), approved: k(r"ApprovedMachine\StartupFolder", V64), scope: Scope::Machine });
    }
    StartupPlaces { keys, folders: dirs, packages: k("PackageStartup", V64), security: Some(k("SecurityCenter", V64)) }
}

pub fn valid_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Real Windows and System32 directories (the sandbox needs cmd.exe and msiexec.exe).
fn real_win_dirs() -> (PathBuf, PathBuf) {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    (root.clone(), root.join("System32"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_var_validation() {
        let err = |v: Option<&str>| Env::from_sandbox_var(v.map(OsString::from)).unwrap_err().0;
        assert!(err(Some("")).contains("set but invalid"));
        assert!(err(Some("relative\\dir")).contains("set but invalid"));
        let t = tempfile::tempdir().unwrap();
        let missing = t.path().join("missing");
        assert!(err(Some(missing.to_str().unwrap())).contains("does not exist"));
        assert!(err(Some(t.path().to_str().unwrap())).contains("marker"));
        std::fs::write(t.path().join(SANDBOX_MARKER), b"").unwrap();
        let e = Env::from_sandbox_var(Some(t.path().as_os_str().to_owned())).unwrap();
        assert!(e.sandbox);
        // Env::sandbox canonicalizes the root, so compare against the canonical form (CI temp dirs are 8.3 paths).
        assert!(crate::paths::is_inside(&e.data_dir, &crate::paths::canonical(t.path()).unwrap()));
        // Absent variable -> the real system, read-only.
        let s = Env::from_sandbox_var(None).unwrap();
        assert!(!s.sandbox);
        assert!(s.data_dir.ends_with("uniinstaller-data"));
    }

    #[test]
    fn other_profiles_are_protected_trees() {
        use crate::model::Group;
        let t = tempfile::tempdir().unwrap();
        let root = canonical(t.path()).unwrap();
        for d in [r"users\me", r"users\Public", r"users\bob", "outside"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        crate::paths::make_junction(&root.join(r"users\link"), &root.join("outside")).unwrap();
        let env = Env::sandbox(&root, "pt1");
        let trees = &env.folders.protected_trees;
        let has = |p: &Path| trees.iter().any(|t| norm(t) == norm(p));
        assert!(has(&root.join(r"users\bob")));
        assert!(!has(&root.join(r"users\me")) && !has(&root.join(r"users\Public")) && !has(&root.join(r"users\link")));
        let reason = |p: PathBuf| crate::safety::protected_reason(&env.folders, &p, Group::Data);
        assert!(reason(root.join(r"users\bob\AppData\Roaming\X")).is_some());
        assert!(reason(root.join(r"users\me\AppData\Roaming\X")).is_none());
    }

    #[test]
    fn sandbox_has_no_windows_folder_and_real_system_dir() {
        let t = tempfile::tempdir().unwrap();
        let e = Env::sandbox(t.path(), "x1");
        assert!(!e.folders.windows_dir.starts_with(t.path()));
        assert!(!t.path().join("Windows").exists());
        assert!(e.uninstall_roots[0].path.contains("uniinstaller-tests"));
    }
}
