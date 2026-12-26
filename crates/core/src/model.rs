//! Serde types shared by the CLI and the GUI. Rust sends codes; the UI maps them to Russian.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Operations and plans. Schema-1 (0.1.x) manifests still load; a newer one is refused (`ops::load`).
// shortcut: there is no downgrade path: 0.1.x lists a schema-2 manifest that uses the new variants as Broken; keep new variants additive
// (the service and task variants are additive too: an older build lists an operation whose plan holds one as Broken).
pub const SCHEMA: u32 = 2;
/// The schema of an operation on a package-manager program (`scoop:`, `scoop-global:` and `choco:` ids, docs/package-managers.md): older builds refuse it
/// instead of judging the program gone from its empty `sources`. Every other manifest keeps `SCHEMA`; `ops::load` accepts both.
pub const MANAGER_SCHEMA: u32 = 3;
/// The schema of a provision operation ("do not install for new users", `provision:<family>` ids, docs/provisioned.md): older builds refuse it and list it as
/// `Broken`, so they never save over it. Written only into the protected store.
pub const PROVISION_SCHEMA: u32 = 4;
/// An older reader must refuse a plan or payload whose backup is not in the primary q folder.
pub const VOLUME_SCHEMA: u32 = 5;
/// Trace journals (`trace::load` refuses a newer one).
pub const TRACE_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hive {
    Hklm,
    Hkcu,
    /// `HKEY_USERS`; only read (docs/profiles.md).
    Hku,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum View {
    #[serde(rename = "64")]
    V64,
    #[serde(rename = "32")]
    V32,
}

/// A registry key: hive, WOW64 view and a path relative to the hive.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegPath {
    pub hive: Hive,
    pub view: View,
    pub path: String,
}

impl RegPath {
    pub fn new(hive: Hive, view: View, path: impl Into<String>) -> RegPath {
        RegPath { hive, view, path: path.into() }
    }
    pub fn child(&self, name: &str) -> RegPath {
        let path = if self.path.is_empty() { name.to_string() } else { format!("{}\\{}", self.path, name) };
        RegPath { hive: self.hive, view: self.view, path }
    }
    /// `HKLM\SOFTWARE\...\X (64)`
    pub fn display(&self) -> String {
        let h = match self.hive {
            Hive::Hklm => "HKLM",
            Hive::Hkcu => "HKCU",
            Hive::Hku => "HKU",
        };
        let v = match self.view {
            View::V64 => "64",
            View::V32 => "32",
        };
        format!("{h}\\{} ({v})", self.path)
    }
    pub fn same(&self, other: &RegPath) -> bool {
        self.hive == other.hive && self.view == other.view && self.path.eq_ignore_ascii_case(&other.path)
    }
    /// Lowercased components below `base`, if `self` is strictly inside `base` (same hive and view).
    pub fn below(&self, base: &RegPath) -> Option<Vec<String>> {
        if self.hive != base.hive || self.view != base.view {
            return None;
        }
        let a = self.path.to_lowercase();
        let b = base.path.to_lowercase();
        let rest = a.strip_prefix(&b)?.strip_prefix('\\')?;
        Some(rest.split('\\').map(str::to_string).collect())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledApp {
    pub id: String,
    pub key_name: String,
    pub sources: Vec<RegPath>,
    pub display_name: String,
    pub display_version: Option<String>,
    pub publisher: Option<String>,
    pub install_location: Option<PathBuf>,
    pub display_icon: Option<String>,
    pub uninstall_string: Option<String>,
    pub quiet_uninstall_string: Option<String>,
    pub modify_path: Option<String>,
    pub install_date: Option<String>,
    pub estimated_size_kb: Option<u32>,
    pub windows_installer: bool,
    pub product_code: Option<String>,
    pub per_user: bool,
    /// Only for entries Apps & Features hides; absent in manifests and journals of visible programs (0.2.0 ignores it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<HiddenReason>,
    /// Only for a Store or MSIX package (id `msix:<family>`, docs/store-apps.md); absent for every registry program, so those manifests stay
    /// byte-identical. An older build drops it at its next save: `ops::is_package_op` derives the kind from the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<PackageInfo>,
    /// Only for a program a package manager (Scoop, Chocolatey) knows (docs/package-managers.md); absent for every other program, so those manifests stay
    /// byte-identical. An older build drops it at its next save: `ops::is_manager_op` derives the kind from the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager: Option<ManagerInfo>,
    /// The name looks like a driver or a runtime other programs may use (`installed_with::looks_shared`); a hint for a warning, never a block.
    /// Only for registry programs; absent when false, so manifests of other programs stay byte-identical (an older build ignores it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared_component: bool,
}

/// Which package manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ManagerKind {
    Scoop,
    Chocolatey,
    Winget,
    /// A kind written by a later build: no route (fail closed).
    #[serde(other)]
    Unknown,
}

/// Where a manager's root folder was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RootFrom {
    Env,
    Config,
    Default,
}

/// What a package manager says about a program (`manager::scoop::read`, `manager::choco::read`). Everything but `kind`, `id`, `root` and `route` is display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerInfo {
    pub kind: ManagerKind,
    /// The Scoop app name or the Chocolatey package id.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// A Scoop app installed for all users: listed, never run (docs/package-managers.md, B3).
    #[serde(default, skip_serializing_if = "is_false")]
    pub global: bool,
    pub root: PathBuf,
    pub root_from: RootFrom,
    /// Untrusted text from the app's manifest, sanitized and cut: shown as plain text only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bucket: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The meta package of a Chocolatey package folded into its row (`git` for `git.install`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
    /// Chocolatey dependencies that stay installed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deps: Vec<String>,
    /// The manager can remove this program from here (`manager::can_run` says whether it may in this process).
    pub route: bool,
    /// Why there is no route: an error code of `manager`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_route: Option<String>,
    /// The user's own `ChocolateyInstall` differs from the system's: the run goes to the system folder.
    #[serde(default, skip_serializing_if = "is_false")]
    pub user_override: bool,
}

/// Why Apps & Features hides an Uninstall entry that the program list shows only on request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HiddenReason {
    /// `SystemComponent` = 1: runtimes, drivers, parts of bundles, and software that hides itself.
    SystemComponent,
    /// Package kinds (docs/store-apps.md, D3). Appended: an older build lists such an operation as `Broken`.
    Framework,
    SystemPackage,
    Optional,
    Stub,
    Sparse,
    NoAppEntry,
    /// A part of a Chocolatey package that is not a program of its own: `*.extension`, `*.template`, an unmapped dependency. Appended: an older build
    /// lists such an operation as `Broken`.
    ManagerPart,
    /// A package Windows installs for every new user that the current user does not have (docs/provisioned.md). Appended: an older build lists such an
    /// operation as `Broken`.
    ProvisionedOnly,
    /// `NoRemove` is a non-zero DWORD (Settings hides the remove button): hidden like `SystemComponent`, which wins when both are set. Appended: an older build
    /// lists such an operation as `Broken`.
    NoRemove,
}

/// How a package is signed (`PackageSignatureKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PackageSignature {
    Store,
    Developer,
    Enterprise,
    None,
    System,
    #[serde(other)]
    Unknown,
}

/// What Windows says about one installed package of the current user (`msix::packages`, docs/store-apps.md).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageInfo {
    pub full_name: String,
    pub family_name: String,
    pub name: String,
    /// The certificate subject.
    pub publisher: String,
    pub version: String,
    pub arch: String,
    pub signature: PackageSignature,
    #[serde(default, skip_serializing_if = "is_false")]
    pub framework: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub stub: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dev_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutable_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub app_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_users: Option<u32>,
    /// Untrusted text (the App Installer source), at most 2048 characters; shown as plain text only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installer_uri: Option<String>,
    /// The family is also provisioned for every new user (docs/provisioned.md); absent otherwise, so other manifests stay byte-identical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provisioned: Option<ProvisionedInfo>,
}

/// The provisioned entry of a package family: its full name (the bundle's, for a bundle) and manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionedInfo {
    pub full_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest: Option<PathBuf>,
    /// The code why it may not be deprovisioned (`PKG_SYSTEM`, `PROV_ESSENTIAL`...) known without administrator rights, and the warning code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warn: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Launch {
    pub raw: String,
    pub exe: PathBuf,
    pub args: String,
    pub argv: Vec<String>,
    pub msi_product: Option<String>,
    /// The registered full name of a package the user saw (`describe` fills it, `begin` copies it); the removal is refused unless the live
    /// name is the same. Absent for registry programs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_full_name: Option<String>,
    /// A game of a launcher (Steam) whose own uninstall command only asks the launcher to remove it (docs/launchers.md). `describe` fills it, `begin`
    /// copies it. Absent for every other program, so those manifests stay byte-identical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launcher: Option<LauncherGame>,
    /// The installer type `quiet::detect` recognised (docs/quiet.md). `describe` fills it, `begin` copies it. Absent when nothing was recognised, so
    /// those manifests stay byte-identical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<InstallerKind>,
    /// The command that removes the program without windows (args only; the exe is `exe`, and an MSI run rebuilds its whole command). The user opts in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet: Option<QuietCmd>,
    /// The package manager's command for this program (docs/package-managers.md): the bound inputs `manager::command` rebuilds the command from. On a
    /// manager-only row (`only`) `exe`, `args` and `raw` are that command; on a program with its own uninstaller it is the alternative the user may
    /// choose. Absent otherwise, so other manifests stay byte-identical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager: Option<ManagerRun>,
}

/// The inputs of a package manager's command, bound at `describe` and compared by `Launch::same_run`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerRun {
    pub kind: ManagerKind,
    /// The Scoop app name, the Chocolatey package id, or the Uninstall key name of a winget portable package.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
    /// The manager's root folder the command acts on: set into the child's environment (`SCOOP`, `ChocolateyInstall`).
    pub root: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global_root: Option<PathBuf>,
    /// The manager's command is the program's only way (`exe`, `args` and `raw` of the launch are it).
    #[serde(default, skip_serializing_if = "is_false")]
    pub only: bool,
    /// The command as the dialog shows it (`scoop uninstall git`); `manager::shown` compares it with what the dialog showed.
    #[serde(default)]
    pub display: String,
}

impl Launch {
    /// Whether `other` is the same run to start: every field but `kind` (a detection that differs between the elevated helper and the unelevated GUI
    /// must not stop a normal run); `quiet` is compared only when `quiet` is true (a quiet queue binds the quiet command). Destructured, so a new
    /// field cannot be forgotten. `manager` is compared whenever this launch is a manager-only command, and for a program with its own uninstaller when
    /// the run is via the manager (`via_manager`, the same flag as `quiet`'s).
    pub fn same_run(&self, other: &Launch, quiet: bool, via_manager: bool) -> bool {
        let Launch { raw, exe, args, argv, msi_product, package_full_name, launcher, kind: _, quiet: q, manager } = self;
        *raw == other.raw
            && *exe == other.exe
            && *args == other.args
            && *argv == other.argv
            && *msi_product == other.msi_product
            && *package_full_name == other.package_full_name
            && *launcher == other.launcher
            && (!quiet || *q == other.quiet)
            && (!(via_manager || manager.as_ref().is_some_and(|m| m.only)) || *manager == other.manager)
    }
}

/// The installer a program's uninstaller was built with, by evidence (`quiet::detect`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallerKind {
    Msi,
    Nsis,
    Inno,
    Burn,
    InstallShield,
    /// A kind written by a later build: a quiet run is refused (fail closed).
    #[serde(other)]
    Unknown,
}

/// Where a quiet command came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuietFrom {
    /// Our rule for the detected kind.
    Rule,
    /// The program's own `QuietUninstallString` (same exe as `UninstallString`).
    Registered,
    /// A source written by a later build: a quiet run is refused.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuietCmd {
    pub from: QuietFrom,
    pub args: String,
    pub argv: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LauncherKind {
    Steam,
    /// A kind written by a later build: no state, no places (fail closed).
    #[serde(other)]
    Unknown,
}

/// What `describe` read from the launcher's own files about one game (docs/launchers.md). The Steam root is `launch.exe.parent()`, not stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherGame {
    pub kind: LauncherKind,
    /// 1 to 10 ASCII digits.
    pub app_id: String,
    /// The `steamapps` folder that held `appmanifest_<id>.acf` when the game was described.
    pub library: PathBuf,
    /// `<library>\common\<installdir>`, only when the acf's `installdir` passed `launcher::valid_install_dir`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDetails {
    pub app: InstalledApp,
    pub launch: Option<Launch>,
    pub launch_error: Option<String>,
    #[serde(default)]
    pub trace: Option<TraceUse>,
    /// The code why the package manager's command in `launch.manager` may not run in this process (rights, a root that is not trusted); None when it may,
    /// or when the launch has no manager command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager_refused: Option<String>,
    /// A package Windows most likely refuses to remove (`msix::likely_non_removable`): a warning before the click, never a block. Display only; not stored in a manifest.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pkg_non_removable: bool,
    /// The file the program's uninstall command names is gone from a mounted local NTFS volume (`ops::uninstaller_gone`): the card offers "Удалить остатки"
    /// instead of an uninstall. Display and routing only; `ops::begin_leftovers` judges again. Not stored in a manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uninstaller_gone: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcInfo {
    pub pid: u32,
    pub image: String,
    pub created: u64,
    pub exit_code: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeRun {
    pub started_ms: u64,
    pub ended_ms: u64,
    pub exit_code: Option<u32>,
    pub timed_out: bool,
    pub stopped_by_user: bool,
    pub launch_error: Option<String>,
    pub reboot_required: bool,
    pub processes: Vec<ProcInfo>,
    /// Only for a Store or MSIX package removal (docs/store-apps.md, D7); absent otherwise, so other manifests stay byte-identical and older
    /// builds ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<PackageRun>,
    /// A launcher game's removal was seen: the ms when the launcher stopped listing it and its folder settled (docs/launchers.md). Such a run
    /// records no processes, no exit code and no restart. Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launcher_gone_ms: Option<u64>,
    /// The uninstaller was started with its command without windows (docs/quiet.md). Absent (false) otherwise.
    #[serde(default, skip_serializing_if = "is_false")]
    pub quiet: bool,
    /// The output of a package manager's tool (docs/package-managers.md); absent for every other run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolRun>,
    /// Sources of the `PendingFileRenameOperations` entries (files Windows deletes or renames at the next restart) that appeared while the run was
    /// going, at most 100 (docs/locked.md, `pending.rs`). Absent when none, so other manifests stay byte-identical; text, not a path, so a name that
    /// is not valid Unicode can never fail a save.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_renames: Vec<String>,
    /// How many of `pending_renames` lie in the program's own folder: the restart finishes that many objects of the removal. Always computed by
    /// `ops::record_locked`, never taken from a client. Absent when 0.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub restart_finishes: usize,
    /// The uninstaller's file was gone and no uninstaller ran: a leftovers-only operation (`ops::begin_leftovers`, docs/force.md). Set by the core when it makes the
    /// operation, never taken from a client (`record_native` clears it). Absent (false) otherwise; an older build reads the operation as one whose uninstaller ran.
    #[serde(default, skip_serializing_if = "is_false")]
    pub uninstaller_missing: bool,
}

/// What a package manager's command printed: the first and last 32 KB (`native::run_tool`), decoded and cleaned.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRun {
    pub kind: Option<ManagerKind>,
    pub output: String,
    /// Bytes between the kept head and tail that were read and dropped.
    pub dropped: u64,
    /// More than the whole capture limit was printed (the winget read keeps 4 MB at most).
    pub truncated: bool,
}

/// What a package removal adds to its `NativeRun`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageRun {
    /// The deployment's activity id, for the Windows event log (None for the stand-in and for an outcome reconstructed by reconcile).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_id: Option<String>,
    /// The data folder was moved into the backup before the removal.
    #[serde(default, skip_serializing_if = "is_false")]
    pub kept_data: bool,
    /// Windows says the removal waits for a restart (`IsPackageRemovalPending`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub pending: bool,
    /// The outcome was not seen by the process that started the removal: reconcile worked it out afterwards.
    #[serde(default, skip_serializing_if = "is_false")]
    pub interrupted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryState {
    Gone,
    Orphaned,
    Present,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Group {
    ProgramFiles,
    Shortcuts,
    Registry,
    Data,
    /// Previous values of registry values an install changed (trace only), pre-ticked like every unblocked row (D1).
    Revert,
    /// Windows services and scheduled tasks that run the program, pre-ticked like every unblocked row (D1). Appended last: it sorts after every other group.
    Services,
    /// The command shell of a file type whose every command runs a file of the program that is gone (docs/handlers.md); pre-ticked like every unblocked row (D1).
    /// Appended last: it sorts after every other group.
    Handlers,
    /// The exact data folder `%LOCALAPPDATA%\Packages\<family>` of a removed Store or MSIX package (docs/store-apps.md, D9); pre-ticked like every unblocked row (D1).
    /// Appended last: it sorts after every other group.
    Package,
    /// Values Windows wrote about the program's removed files (MuiCache, Compatibility Assistant, UserAssist; docs/usage-traces.md); pre-ticked like every unblocked row (D1).
    /// Appended last: it sorts after every other group.
    Traces,
    /// Firewall rules that allow a file of the program that is gone (docs/firewall.md); pre-ticked like every unblocked row (D1), administrator rights.
    /// Appended last: it sorts after every other group.
    Firewall,
    /// Browser extensions the program installed by registry: external-extension keys and Firefox sideload values (docs/browser-extensions.md). Removing
    /// one makes a browser uninstall the extension and its data, so the window and the CLI ask before they act (D1: pre-ticked like every unblocked row). Appended last.
    Browser,
    /// Extension force-install policy values (docs/browser-extensions.md); pre-ticked like every unblocked row (D1), administrator rights. Appended last.
    Policies,
    /// A folder named like the program (`otherVendor` or `squashed` rule only, docs/lookalike-names.md "Removal"); Weak by construction, pre-ticked like every unblocked row (D1),
    /// offered only while `lookalike::offering`. Appended last.
    Lookalike,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tier {
    Safe,
    Review,
    Weak,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PathKind {
    File,
    Dir,
    Link,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Target {
    Path { path: PathBuf, kind: PathKind },
    RegKey { key: RegPath },
    RegValue { key: RegPath, name: String },
    /// Write `previous` into an existing value. A trace uses the pre-install value. A sandbox
    /// Environment list edit uses the retained entries, recomputed from live data at apply.
    RegRevert { key: RegPath, name: String, previous: RegVal },
    /// A Windows service, removed through the Service Control Manager.
    Service { name: String },
    /// A scheduled task (`\Vendor\Name`), removed through the Task Scheduler.
    Task { path: String },
    /// One rule of the firewall's local store, by its id (the registry value name of `FirewallRules`; docs/firewall.md).
    FirewallRule { id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileId {
    pub volume: u32,
    pub index: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirPrint {
    pub files: u64,
    pub bytes: u64,
    pub newest_mtime: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegVal {
    pub name: String,
    pub kind: u32,
    pub data: Vec<u8>,
}

/// A captured registry key tree. Values and keys are sorted by lowercase name so `==` is deterministic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegNode {
    pub name: String,
    pub values: Vec<RegVal>,
    pub keys: Vec<RegNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Ident {
    None {},
    File { id: FileId, size: u64, mtime: u64 },
    Dir { id: FileId, print: DirPrint },
    Link { id: FileId },
    Key { node: RegNode },
    Value { val: RegVal },
    /// The whole service key (everything `QueryServiceConfig` returns, plus parameters and security) and the running state at the scan
    /// (display only: `running` is not part of the identity, see `ops::same_ident`).
    Service { node: RegNode, running: Option<bool> },
    /// The task definition as the scheduler returns it, its exec action command lines and whether it was enabled.
    Task { xml: String, actions: Vec<String>, enabled: bool },
    /// The rule string as the firewall store holds it (docs/firewall.md); the backup and the revalidation compare it exactly.
    Rule { text: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EvidenceCode {
    InInstallDir,
    InstallDirCorroborated,
    RefersToInstallDir,
    TargetMissing,
    OwnUninstallEntry,
    ExactAnchor,
    ExactName,
    PublisherMatch,
    UserDataLikely,
    OutsideKnownZones,
    TraceCreated,
    TraceModified,
    /// Registered by Windows Installer before the uninstaller ran (docs/msi.md).
    MsiComponent,
    /// Listed by the program's Inno Setup log before its uninstaller ran (docs/inno.md).
    InnoLog,
    /// The folder's name is a look-alike of the program's (`detail` is the rule's JSON name); the weakest evidence there is (docs/lookalike-names.md).
    Lookalike,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub code: EvidenceCode,
    pub points: i32,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlockCode {
    ProtectedPath,
    OutsideAllowedZone,
    NonCanonicalPath,
    SharedWithOtherApp,
    AppStillInstalled,
    ProtectedRegistry,
    /// Browser policies and managed registrations are evidence only, even after an explicit lift.
    BrowserPolicy,
    TooLarge,
    Unverifiable,
    OtherVolume,
    /// A driver, a per-user service, an unknown service type or a task with actions other than a program: report only.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub code: BlockCode,
    pub detail: String,
    /// The one file a "still there" block is about (`AppStillInstalled` from usage traces, firewall rules and handler commands); `rescan_may_find`
    /// uses it to tell when the apply freed the row. Absent for every other block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub group: Group,
    pub target: Target,
    pub size: u64,
    pub evidence: Vec<Evidence>,
    pub blocks: Vec<Block>,
    pub score: i32,
    pub tier: Tier,
    pub selected: bool,
    pub ident: Ident,
    /// Candidates with the same value are applied and restored only together (the Chocolatey record of a package, docs/package-managers.md). Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub together: Option<String>,
    /// This process could not delete or move the path when the plan was made (`paths::delete_denied`): a path outside the user's profile whose
    /// DELETE open was refused. The GUI and the CLI treat the row like a service or an HKLM row: it needs the store's rights. False, and absent from
    /// the JSON, otherwise and in plans of older builds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_rights: bool,
    /// Legacy D2 only. The reviewed row can be deleted without a copy on its original local NTFS volume
    /// (`ops::no_copy_branch`, docs/no-copy.md). New operations reject this flag.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_copy: bool,
    /// Read-only binding of a secondary NTFS source. It is rechecked at apply, never a destination from the UI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<crate::volume::Source>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DirStatus {
    Confirmed {},
    NotSet {},
    Rejected { reason: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub schema: u32,
    pub created_ms: u64,
    pub app_id: String,
    pub dry_run: bool,
    pub install_dir: Option<PathBuf>,
    pub install_dir_status: DirStatus,
    pub corroborated: bool,
    pub still_running: Vec<String>,
    pub candidates: Vec<Candidate>,
    /// The trace journal the plan used or skipped, if the program has one.
    #[serde(default)]
    pub trace: Option<TraceUse>,
    /// Other users' profiles and what was found there (docs/profiles.md): report only, never candidates. Empty, and absent from the JSON,
    /// for a per-user program, a forced removal or a machine with no other profile, so those plans stay byte-identical.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_users: Vec<OtherProfile>,
    /// What still points into the program's folder (or at the picked file of a file-only forced removal) from firewall rules, handlers, COM servers
    /// and event sources (docs/references.md): report only, never candidates. None, and absent from the JSON, when the scan had neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub references: Option<References>,
    /// Why the Store and MSIX packages could not be read when this plan was made (docs/store-apps.md, D4): they are then not seen as other apps,
    /// so nothing is preselected. None, and absent from the JSON, otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packages_unread: Option<String>,
    /// Folders that may hold a launcher game's saves (docs/launchers.md): report only, never candidates. Empty, and absent from the JSON, for every
    /// other program.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saves: Vec<PathBuf>,
    /// Why Chocolatey could not be read when this plan was made (docs/package-managers.md): its packages are then not seen as other programs, so nothing
    /// is preselected. None, and absent from the JSON, otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managers_unread: Option<String>,
    /// Folders named almost like the program (docs/lookalike-names.md): report only, never candidates. Empty, and absent from the JSON, for a forced
    /// removal, a package, a Microsoft program and every program with none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lookalikes: Vec<Lookalike>,
    /// IDs from the integrated registry walk. Some(empty) means it ran but added no rows. Never a grant to write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mention_ids: Option<Vec<String>>,
    /// A short reason code when the integrated walk returned only partial results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions_cut: Option<String>,
}

/// Which look-alike rule found a folder (docs/lookalike-names.md). Display only: a build that does not know a rule reads it as `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LookalikeRule {
    /// The name without spaces and punctuation equals the program's.
    Squashed,
    /// The program's name starts with its publisher's name; the folder carries the rest.
    NoPublisher,
    /// The program's exact name inside another vendor's folder.
    OtherVendor,
    /// The program's name plus `-updater` or `-desktop`.
    Suffix,
    #[serde(other)]
    Unknown,
}

/// One folder that looks like the program's own and is not any known place of it. Never removed, moved or restored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lookalike {
    pub path: PathBuf,
    pub rule: LookalikeRule,
    /// The folder or one of its direct children is named like a profile or a save folder (`DATA_DIR_NAMES`).
    #[serde(default)]
    pub user_data: bool,
}

/// One other user's profile as the report sees it (docs/profiles.md). Nothing in it is ever removed, moved or restored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherProfile {
    /// From HKLM `ProfileList` only.
    pub sid: String,
    /// Empty when `ProfileImagePath` was unusable.
    pub path: PathBuf,
    pub folders: ProfileAccess,
    pub registry: ProfileAccess,
    /// English: why the profile was skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The name of the user's own per-user entry of this program; nothing is listed then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_copy: Option<String>,
    pub found: Vec<OtherItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileAccess {
    Read,
    /// Registry only: the user is not signed in and their hive is never loaded.
    NotLoaded,
    NoAccess,
    Skipped,
}

/// A finding in another user's profile: evidence for a tooltip, no score, no tier, no selection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherItem {
    /// `ops::target_key`.
    pub id: String,
    pub target: Target,
    pub size: u64,
    pub evidence: Vec<Evidence>,
}

/// What still points into a program's folder, or at one file, from places Windows keeps elsewhere (docs/references.md). Report only: nothing in it
/// is ever a candidate, selected, removed or restored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct References {
    pub found: Vec<Reference>,
    /// Keys that could not be read (rights or another error): the report says "not checked" for them, never "nothing found".
    pub unchecked: Vec<Unchecked>,
    /// Records over the caps (`references::HARD_CAP`, `references::MAX_PER_KIND`), counted only.
    pub dropped: u32,
    /// Unreadable keys over `references::MAX_UNCHECKED`, counted only.
    pub dropped_keys: u32,
    /// The read itself failed (its thread panicked): nothing is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RefKind {
    Firewall,
    Handler,
    Com,
    EventSource,
    /// Exact startup command for a missing Windows Installer key file, with no install folder.
    Run,
    /// A kind a later build adds (stage 5b, stage 6): read as this so the operation still loads; never produced here.
    #[serde(other)]
    Other,
}

/// One registry entry that names the target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reference {
    pub kind: RefKind,
    /// The key that holds it: the firewall's rule store, `<key>\shell\<verb>\command`, `CLSID\<class>\InprocServer32` or `LocalServer32`,
    /// `EventLog\<log>\<source>` or a `Run` key.
    pub key: RegPath,
    /// The value in `key`: the rule id or the message-file value; empty = the default value.
    pub value: String,
    /// What the place calls the entry: raw registry text without control characters, at most 200 characters (resource names are never resolved).
    pub label: String,
    /// The referenced file, environment variables expanded.
    pub path: PathBuf,
    /// The file is not on disk now (one that cannot be looked at counts as present).
    pub missing: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unchecked {
    pub kind: RefKind,
    pub key: RegPath,
    /// Access denied.
    pub denied: bool,
    /// The error text as Windows formats it.
    pub detail: String,
}

/// "Who references this file" (docs/who-references.md): built on request, never stored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhoReport {
    /// The input after trimming spaces and quotes.
    pub input: String,
    /// The path searched for: long names where the walk could look, the rest as typed; a SUBST drive replaced by where it points.
    pub target: PathBuf,
    pub folder: bool,
    /// Other spellings searched for in 5b's own places (as typed on a SUBST drive, 8.3, the bare file name).
    pub spellings: Vec<String>,
    pub notes: Vec<WhoNote>,
    pub facts: FileFacts,
    pub found: Vec<WhoHit>,
    pub unchecked: Vec<WhoUnchecked>,
    /// Hits over `who::MAX_PER_SOURCE` and stage 5 records over its caps, counted only.
    pub dropped: u32,
    /// Unchecked entries over `who::MAX_UNCHECKED`, counted only.
    pub dropped_unchecked: u32,
    pub elevated: bool,
    pub created_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WhoNote {
    NotOnDisk,
    ThroughLink,
    IsLink,
    Cloud,
    Denied,
    NoDisk,
    Subst,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileFacts {
    pub exists: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_ms: Option<u64>,
    pub hidden: bool,
    pub system: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash_skipped: Option<HashSkip>,
    /// Windows' error text for `HashSkip::Error`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash_detail: Option<String>,
    /// The Authenticode signature of the file (docs/signatures.md), only after a hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<Signer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HashSkip {
    Folder,
    Missing,
    Link,
    Cloud,
    NoDisk,
    Denied,
    InUse,
    TooBig,
    Antivirus,
    Changed,
    Error,
}

/// Display order = declaration order (derive Ord): what runs now, autostart places, registrations, traces.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WhoSource {
    #[default]
    Process,
    Run,
    Startup,
    Service,
    Task,
    Wmi,
    Ifeo,
    Winlogon,
    AppInit,
    AppPaths,
    Firewall,
    Handler,
    Com,
    EventSource,
    AppCompat,
    /// The file or folder lies in an installed Store or MSIX package (its installed folder or its data folder).
    Package,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhoHit {
    pub source: WhoSource,
    /// Registry key (`RegPath::display`, plus ` → <value>` where the value name matters), a `.lnk` or script path, a Startup folder, a task
    /// path, a WMI namespace, `PID <n>`.
    pub place: String,
    /// What a person recognises: value name, service name, IFEO exe, App Paths name, `<Class>.Name="<n>"`, process name; may be empty.
    pub name: String,
    /// The text that names the target, environment expanded (the decoded text when `decoded`); control characters dropped, at most
    /// `who::SHOW_TEXT` characters.
    pub text: String,
    pub decoded: bool,
    /// Matched by the file name alone (bare name of a file in a Windows folder; an IFEO or SilentProcessExit key named like the target).
    pub by_name: bool,
    /// The entry is off: task disabled, service Start = 4, AppInit_DLLs with LoadAppInit_DLLs != 1.
    pub disabled: bool,
    /// The target itself lies in this Startup folder.
    pub inside: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WhyUnchecked {
    Denied,
    Error,
    /// A text over `who::MAX_TEXT` bytes was not searched.
    TooLong,
    /// Without administrator rights Windows hides part of this source (tasks).
    Rights,
    /// Searched for the full path only (stage 5 places for a file in a Windows folder: bare names such as `shell32.dll` are not matched there).
    FullPathOnly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhoUnchecked {
    pub source: WhoSource,
    /// The key, folder, file or namespace; empty when the entry stands for the whole source or for `count` items.
    pub place: String,
    pub why: WhyUnchecked,
    /// Windows' error text (system language), or empty.
    pub detail: String,
    /// How many items this entry stands for (processes whose path cannot be read, tasks the scheduler skipped); 0 = one place.
    pub count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemStatus {
    InProgress,
    Removed,
    NotFound,
    Changed,
    Blocked,
    AccessDenied,
    Locked,
    Failed,
    Reverted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RestoreStatus {
    Restored,
    Conflict,
    Missing,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemRecord {
    pub candidate_id: String,
    pub target: Target,
    pub status: ItemStatus,
    pub detail: Option<String>,
    pub quarantine: Option<PathBuf>,
    /// The exact object passed to move_checked. Independent of a later scan. Absent in older journals and redacted reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_id: Option<FileId>,
    /// The scan size of the payload moved to `quarantine` (what deleting the backup frees). Absent on other items and in older records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// A registry, service or task backup.
    pub reg_backup: Option<Ident>,
    pub restore: Option<RestoreStatus>,
    pub restore_detail: Option<String>,
    pub at_ms: u64,
    /// When the last restore of this item started (ms). Saved before the item is touched; with `restore` still None it marks an interrupted
    /// restore. Absent on items never restored and in older records, so those manifests stay byte-identical and older builds ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_ms: Option<u64>,
    /// A package's data folder that a swap moved aside (the fresh folder Windows or the app made, docs/store-apps.md, D5): its slot in the backup,
    /// named and saved before the move. Absent on every other item, so other manifests stay byte-identical; an older build ignores it (the payload
    /// stays in `q` and is deleted with it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub displaced: Option<PathBuf>,
    /// A path deleted without a quarantine copy (another local NTFS drive): saved before the delete starts, so an interrupted one is finished only by
    /// the next apply of this operation. Absent on every other item; an older build reads it as a removed item with no backup, which is right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_copy: Option<NoCopy>,
    /// Exclusive of the legacy no-copy record and the primary store's quarantine path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_backup: Option<crate::volume::Backup>,
    /// The creation time of the plan whose blocked row the user lifted by hand for this item (`ops::apply_seen`, docs/safety.md "Lifting a block by hand"),
    /// set only when the lift was accepted. A later apply of the same plan (a retry) re-applies the lift from here; a rescan makes a newer plan and lapses it.
    /// Restore relaxes its zone checks for such an item. Absent on every other item; an older build ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unblocked_ms: Option<u64>,
    /// A scheduled task's emptied folder that the apply removed after the task (docs/services.md): its path and its DACL, so a restore creates the folder
    /// again as it was. Absent on every other item and in older records, so other manifests stay byte-identical; an older build ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_folder: Option<TaskFolder>,
}

impl ItemRecord {
    pub fn has_payload(&self) -> bool {
        self.quarantine.is_some() || self.volume_backup.is_some()
    }

    pub fn has_backup(&self) -> bool {
        self.has_payload() || self.reg_backup.is_some()
    }
}

/// A Task Scheduler folder the apply removed (`sysobj::delete_task`): its path (`\Vendor`) and its security descriptor as SDDL text (the DACL only; the owner is
/// not kept, the creator owns the folder again).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskFolder {
    pub path: String,
    pub sddl: String,
}

/// What a no-copy delete needs to be finished or closed after a crash: the identity it was bound to, and the short name the folder was renamed to
/// first. The name is never a free path: it is `~uni<digits>` and lives in the parent of the target (`ops::tomb_name_ok`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoCopy {
    pub id: FileId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tomb: Option<String>,
}

/// An item the user chose to restore, as it was shown: the candidate id and the record's `at_ms` (binds the request to that record).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeenItem {
    pub id: String,
    pub at_ms: u64,
}

/// One dependency between two items of an operation, by candidate id (`ops::restore_links`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Link {
    pub from: String,
    pub to: String,
}

/// What restoring some items drags along; read-only, never stored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreLinks {
    /// Absent containers that must be restored with the chosen items, transitively (`from` is the chosen or needed item, `to` its container);
    /// the containers are not among the chosen ids.
    pub needs: Vec<Link>,
    /// Path items holding the program file of a chosen service or task (`from` the service or task, `to` the path item); a hint only.
    pub uses: Vec<Link>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Verify {
    pub app_still_listed: bool,
    pub reappeared: Vec<String>,
    /// How many rows the removed files freed (blocked "still there" rows and handler commands): a rescan may now offer them. 0 when none, and after a rescan.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub rescan_may_find: u32,
}

fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpStatus {
    Running,
    AwaitingReview,
    Completed,
    CompletedWithWarnings,
    PendingReboot,
    PartiallyCompleted,
    Failed,
    Restored,
    PartiallyRestored,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    pub schema: u32,
    /// New removals keep this policy across rescans. An operation begun by an older build keeps its original D2 rules.
    #[serde(default, skip_serializing_if = "is_false")]
    pub volume_policy: bool,
    pub id: String,
    pub created_ms: u64,
    /// Anchors captured BEFORE the uninstaller runs.
    pub app: InstalledApp,
    pub launch: Launch,
    pub native: Option<NativeRun>,
    pub entry_after: Option<EntryState>,
    pub plan: Option<Plan>,
    pub items: Vec<ItemRecord>,
    pub empty_dirs_removed: Vec<PathBuf>,
    pub verify: Option<Verify>,
    pub status: OpStatus,
    pub status_detail: Option<String>,
    /// Only on a forced removal ("remove by path"); absent in every other manifest, so those stay byte-identical and older builds
    /// (0.2.0, hidden-apps) ignore it and list the operation as a normal one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forced: Option<Forced>,
    /// When the operation started waiting for a restart (ms): its uninstaller asked for one, or the user asked to retry locked items after
    /// one. Absent otherwise, so other manifests stay byte-identical and older builds ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continue_after_reboot: Option<u64>,
    /// When a package removal started (ms), saved right before `RemovePackage`: with no recorded run it marks a removal whose outcome is unknown
    /// ("unsettled", docs/store-apps.md, 8.4). Only on package operations; absent otherwise, so other manifests stay byte-identical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal_started: Option<u64>,
    /// The shortcuts (`.lnk` paths) that pointed into the program's folder when the operation began, at most 50, read before the uninstaller ran so
    /// usage values that name a removed shortcut can be matched later (docs/usage-traces.md). Absent when none, so other manifests stay byte-identical.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    /// The Windows restore point the user asked for before this uninstall, and what came of it (docs/restore-point.md). Display only: nothing ever acts
    /// on it. Absent when the user did not ask, so other manifests stay byte-identical; an older build ignores it and drops it on its next save.
    // shortcut: an older build drops `restorePoint` when it next saves the manifest (display only); upgrade: none needed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_point: Option<RestorePoint>,
    /// What Windows Installer registered for the program, read by `ops::begin` before the uninstaller ran (docs/msi.md). Only on operations
    /// whose uninstaller is msiexec; absent otherwise, so other manifests stay byte-identical and older builds ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msi: Option<MsiManifest>,
    /// What the program's Inno Setup log listed outside its folder, read by `ops::begin` before its uninstaller ran (docs/inno.md). Only on operations
    /// whose uninstaller is an Inno Setup `unins###.exe` with a log that passed every check; absent otherwise, so other manifests stay byte-identical.
    /// An older build ignores it, and lists a plan that holds the evidence code `innoLog` as Broken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inno: Option<InnoManifest>,
    /// When the user deleted this operation's backup (`ops::purge`). Saved before anything is deleted: the quarantine payloads, the registry,
    /// service and task backups and the registry data of the plan are then gone or going, and the operation takes no further step, restore
    /// included. Absent otherwise, so other manifests stay byte-identical and older builds ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_deleted: Option<u64>,
    /// Set for display after loading: the operation lives in the protected store (docs/elevation.md). Never read from a manifest,
    /// absent when false, so manifests stay byte-identical and there is no schema bump.
    #[serde(default, skip_deserializing, skip_serializing_if = "is_false")]
    pub protected: bool,
    /// Set only by the GUI after loading (`ops::backup_bytes`), like `protected`: never read from or written to a manifest.
    #[serde(default, skip_deserializing, skip_serializing_if = "is_zero")]
    pub backup_bytes: u64,
    /// Recomputed from the journal for a display or an export. Never trusted on input.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Box<crate::ops::recovery::Recovery>>,
    /// Only on an operation that deletes broken startup entries (docs/startup.md): the ids that were offered. Absent otherwise, so other manifests
    /// stay byte-identical; an older build drops it at its next save, so `ops::is_startup_op` also reads the app id (`startup:<ms>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup: Option<StartupDelete>,
    /// Only on an operation of the browser extension manager (docs/browser-extensions.md): the entries it was made for. Absent otherwise; an older build
    /// drops it at its next save, so `ops::is_browser_op` also reads the app id (`browser:<ms>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<BrowserOp>,
    /// The extension ids the program's own native messaging host manifests and external-extension keys named, read by `begin` before the uninstaller ran
    /// (docs/browser-extensions.md): they tie an extension key to the removed program. At most 100; absent when none, so other manifests stay
    /// byte-identical; an older build drops it at its next save (fewer ties: fails closed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ext_ids: Vec<ExtId>,
    /// The application IDs (AUMIDs) the program's own shortcuts and taskbar pins carried when the operation began, each with the exe the shortcut
    /// opens (docs/usage-traces.md, "By AUMID"). At most 20; absent when none, so other manifests stay byte-identical; an older build ignores it,
    /// drops it at its next save and blocks the candidates it ties at apply (fewer ties: fails closed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aumids: Vec<LinkAumid>,
    /// The spellings of the program's folder (the long form and the mixes of long and 8.3 names) recorded by `begin` and `begin_forced` while the
    /// folder exists, for the registry search (docs/mentions.md). Absent when the folder has no 8.3 name, so other manifests stay byte-identical;
    /// an older build ignores it and drops it at its next save (the search then uses the long form only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_forms: Option<PathForms>,
    /// Only on a provision operation (docs/provisioned.md). An older build refuses the schema and lists it as `Broken`; `ops::is_provision_op` also reads the
    /// app id (`provision:<family>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provision: Option<Provision>,
}

/// What a provision operation did: Windows stops installing the package for new users (`deprovision`) and, on the undo, installs it for them again.
/// No SID or account name is stored: the count and two flags only (the names live in the transient `ProvisionFacts`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provision {
    pub family: String,
    pub full_name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bundle: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest: Option<PathBuf>,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher_display: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<PackageSignature>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warn: Option<String>,
    /// How many users have the package installed (with rights only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub users_installed: Option<u32>,
    /// Nobody has it installed / it could not be read.
    #[serde(default, skip_serializing_if = "is_false")]
    pub nobody: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unknown: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub in_deprovisioned_before: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden_ok: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub loss_ok: bool,
    pub started_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprovision: Option<ProvOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<ProvFacts>,
    /// Settled by reconcile, not seen finishing.
    #[serde(default, skip_serializing_if = "is_false")]
    pub interrupted: bool,
    /// Windows did it after `PROV_NOT_RUN` was recorded.
    #[serde(default, skip_serializing_if = "is_false")]
    pub late: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reprovision_started_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reprovision: Option<ProvOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reprovision_after: Option<ProvFacts>,
    /// The full name that was provisioned again (it differs from `full_name` after a Store update).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provisioned_full_name: Option<String>,
}

/// How one provision call ended.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvOutcome {
    pub hresult: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_id: Option<String>,
    pub ended_ms: u64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub timed_out: bool,
    /// The family was already in the wanted state: Windows was not called.
    #[serde(default, skip_serializing_if = "is_false")]
    pub already: bool,
}

/// The live state of a family after a call.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvFacts {
    pub at_ms: u64,
    pub provisioned: bool,
    pub deprovisioned_key: bool,
    /// Some package of the family is staged (None: not readable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged: Option<bool>,
}

/// What the deprovision dialog needs, read live (`ops::provision_facts`). Never stored: `users` carries account names.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionFacts {
    pub family: String,
    pub full_name: String,
    pub bundle: bool,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher_display: Option<String>,
    /// The package is provisioned right now.
    pub provisioned: bool,
    pub in_deprovisioned: bool,
    /// The current user has the family registered.
    pub installed_for_me: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<PackageSignature>,
    /// A code that refuses the deprovision (`PKG_SYSTEM`, `PROV_ESSENTIAL`, `PROV_NEEDED:<name>`, `PROV_UNSURE`...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warn: Option<String>,
    /// The helper read it: who has the package. None without administrator rights.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub users: Option<Vec<String>>,
    pub nobody: bool,
    pub unknown: bool,
    /// Some package of the family is staged for any user (None: not readable here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged: Option<bool>,
    /// The facts were read with administrator rights (the helper or an elevated protected store).
    pub rights: bool,
}

/// Whether the undo can work: Windows still stores a package of the family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CanReturn {
    Yes,
    No,
    Unknown,
}

/// What the result and History of a provision operation need, read live without rights (`ops::provision_options`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionOptions {
    pub provisioned: bool,
    pub in_deprovisioned: bool,
    pub can_return: CanReturn,
}

/// The spellings of a folder or file path (`of` is the path as given) the registry search looks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathForms {
    pub of: String,
    pub forms: Vec<String>,
    /// More than four components had a distinct 8.3 name: only the all-long and the all-short spellings are kept.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cut: bool,
}

/// An application ID a shortcut of the removed program carried (`id`) and the exe that shortcut opened (`exe`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkAumid {
    pub id: String,
    pub exe: String,
}

/// An extension id a removed program's files named, and what named it (a manifest path or a registry key, for display).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtId {
    pub id: String,
    pub by: String,
}

/// What came of a request for a Windows restore point (`restore_point::create`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePoint {
    pub outcome: PointOutcome,
    /// Windows' sequence number of the point (for a skip: the earlier point's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// The point's creation time as Windows lists it (for a skip: the earlier point's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
    /// When we asked.
    pub asked_ms: u64,
    /// `nStatus` of a failed BEGIN.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<u32>,
    /// `nStatus` of the END call after a good BEGIN (the outcome stays).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_code: Option<u32>,
    /// The helper's `CoInitializeSecurity` HRESULT when it failed (docs/restore-point.md): a broken setup shows in the result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub com_code: Option<i32>,
    /// The point of an earlier request of this process, given again instead of making another one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reused: bool,
}

impl RestorePoint {
    pub fn of(outcome: PointOutcome, asked_ms: u64) -> RestorePoint {
        RestorePoint { outcome, seq: None, at_ms: None, asked_ms, code: None, end_code: None, com_code: None, reused: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PointOutcome {
    /// Windows made a new point.
    Created,
    /// Windows made no new point: it keeps one in each interval (or this process gave its own point again, `reused`).
    Skipped,
    /// System protection is off (the System Restore service is disabled).
    Off,
    /// The Windows API for restore points could not be loaded.
    Unavailable,
    NeedsRights,
    Failed,
    /// Windows did not answer in time; the point may still appear.
    TimedOut,
    /// An outcome a later build adds: read as this so the operation still loads; never produced here.
    #[serde(other)]
    Unknown,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A process that has a file of a locked item open, as the Restart Manager reports it. Transient: never stored in a manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Holder {
    pub pid: u32,
    /// Creation time as a FILETIME; with the pid it is the process identity (a reused pid is another process).
    pub started: u64,
    pub name: String,
    pub image: String,
    pub service: Option<String>,
    pub kind: HolderKind,
    pub block: Option<HolderBlock>,
}

/// The Restart Manager's application type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HolderKind {
    MainWindow,
    OtherWindow,
    Service,
    Explorer,
    Console,
    Critical,
    Unknown,
}

/// Why Uniinstaller will not close a holder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HolderBlock {
    Ours,
    Uninstaller,
    Critical,
    Service,
    Explorer,
    Console,
    NeedsForce,
}

/// Who holds the files of one locked item. Transient: never stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemHolders {
    pub candidate_id: String,
    /// Blocking files found.
    pub files: usize,
    /// Blocking folders found (a folder that is open cannot be named by the Restart Manager).
    pub folders: usize,
    pub truncated: bool,
    pub holders: Vec<Holder>,
    /// `RmRebootReason` bits; non-zero means only a restart frees the item.
    pub reasons: u32,
    pub error: Option<String>,
}

/// The result of closing the confirmed holders and retrying.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Closed {
    pub op: Operation,
    pub closed: Vec<Holder>,
    pub still_running: Vec<Holder>,
    pub shutdown_error: Option<String>,
    pub restart_error: Option<String>,
}

/// What is stored on a forced operation: only what the scan needs again. Absent on every other operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forced {
    /// The program file or folder the user picked, canonical.
    pub picked: PathBuf,
    /// The folder treated as the install folder; None = file-only identity.
    pub folder: Option<PathBuf>,
    /// Name variants that settings folders and keys may be looked for by (`force::search_names`); empty = no name search.
    pub search_names: Vec<String>,
}

/// What Windows Installer registered for a product before its uninstaller ran (docs/msi.md). Stored on the operation only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MsiManifest {
    /// The product code msiexec removes, `{GUID}` in upper case.
    pub product: String,
    /// Local file and folder key paths of its components, sorted by normalised path, at most `msi::MAX_PATHS`.
    pub paths: Vec<MsiPath>,
}

/// What a program's Inno Setup log listed outside its folder (docs/inno.md). Stored on the operation only. The kind (file or folder) is not
/// stored: the scan reads the live one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InnoManifest {
    /// The log's `AppId` (ASCII); the Uninstall key is `<AppId>_is1`.
    pub app_id: String,
    /// Sorted by normalised path, at most `inno::MAX_PATHS`.
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MsiPath {
    pub path: PathBuf,
    /// A folder component: the key path is the folder itself.
    pub folder: bool,
}

/// How a picked path belongs to a listed program (hidden ones included).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListedHow {
    Folder,
    Inside,
    Installer,
    Shortcut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ForceRefusal {
    BadPath,
    OutsideSandbox,
    NotAllowed,
    OtherPrograms,
    Installed,
    Service,
    /// The pick is inside an installed Store or MSIX package: the app is removed from the program list.
    Package,
}

/// What `force::check` found for a usable path: shown on the confirm screen, never stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForceFound {
    /// `search_names` here are for the suggested name; `begin_forced` recomputes them for the confirmed one.
    pub forced: Forced,
    pub name: String,
    pub publisher: Option<String>,
    pub product: Option<String>,
    pub file_version: Option<String>,
    pub uninstallers: Vec<PathBuf>,
    pub shortcuts: Vec<PathBuf>,
    pub other_volume: bool,
    pub outside_zones: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ForceCheck {
    Ok { found: Box<ForceFound> },
    Listed { app: Box<InstalledApp>, how: ListedHow },
    /// `apps`: the competing programs of the three "several programs" refusals (rules 4, 9 and 10), for the finder; empty for every other refusal.
    Refused {
        code: ForceRefusal,
        detail: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        apps: Vec<FinderCandidate>,
    },
}

/// A listed program named by id and name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRef {
    pub id: String,
    pub name: String,
}

/// How the finder was pointed at a program (docs/window-pick.md). Transient: never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinderVia {
    Window,
    List,
    Taskbar,
    Tray,
    Shell,
    Drop,
}

/// What an image name says about the program that shows the window (by name only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostKind {
    /// Runs other code: rundll32, dllhost, mmc, svchost, ...; the window belongs to the hosted program.
    Host,
    Runtime,
    Browser,
}

/// What is known about the thing the user pointed at. Untrusted text: `title` is bounded and has no control characters, the UI marks bidi characters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinderFacts {
    pub via: FinderVia,
    pub pid: Option<u32>,
    /// The canonical image, or the dropped path.
    pub exe: Option<PathBuf>,
    pub name: String,
    pub title: Option<String>,
    /// The image came from the handle-less `SystemProcessIdInformation` (the process denies `OpenProcess`).
    pub no_handle: bool,
    pub host: Option<HostKind>,
    /// A browser process whose window has its own explicit non-package AUMID (a PWA or `--app` window).
    pub web_app: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinderHow {
    Folder,
    Inside,
    Installer,
    Shortcut,
    Package,
    SteamGame,
    SteamLink,
    MsiShortcut,
}

/// Read-only alternatives, with the evidence that produced the tie. A publisher is display text, never an identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinderCandidate {
    pub id: String,
    pub name: String,
    pub publisher: Option<String>,
    pub how: FinderHow,
}

impl FinderCandidate {
    pub(crate) fn new(app: &InstalledApp, how: FinderHow) -> Self {
        Self { id: app.id.clone(), name: app.display_name.clone(), publisher: app.publisher.clone(), how }
    }
}

/// The finder's answer: always a value, never an error for "not a program" (`Err` is only for an unexpected read failure).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FinderAnswer {
    Program { app: AppRef, how: FinderHow, hidden: bool, facts: FinderFacts },
    Several { apps: Vec<FinderCandidate>, facts: FinderFacts },
    /// No listed program owns it: `found.forced.picked` is the path the forced removal would take. The caller keeps it and binds it to the request.
    Unlisted { found: Box<ForceFound>, facts: FinderFacts },
    /// A path under `steamapps\common` that no listed game claims: Steam's to remove, never a forced removal.
    SteamUnlisted { facts: FinderFacts },
    Windows { facts: FinderFacts },
    Temporary { facts: FinderFacts },
    SystemPackage { family: String, facts: FinderFacts },
    Own { facts: FinderFacts },
    Unreadable { facts: FinderFacts },
    Refused { code: ForceRefusal, detail: String, facts: FinderFacts },
    NotProgram { many: bool, facts: FinderFacts },
    Gone { facts: FinderFacts },
}

/// A finder answer with the number of the request it belongs to (the UI drops an answer whose number is not the current one).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinderReply {
    pub seq: u64,
    pub answer: FinderAnswer,
}

/// One row of History: what the list shows. The whole operation is read when it is opened (`ops::load`; the GUI's `load_op`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpSummary {
    pub id: String,
    pub created_ms: u64,
    pub app_name: String,
    pub status: OpStatus,
    pub item_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Box<crate::ops::recovery::Recovery>>,
    pub forced: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continue_after_reboot: Option<u64>,
    /// Set for display in the combined history when the operation lives in the protected store.
    #[serde(default, skip_serializing_if = "is_false")]
    pub protected: bool,
    /// What the payloads still listed take (`ops::backup_bytes`).
    pub backup_bytes: u64,
    /// The record still lists a quarantine payload or a registry, service or task backup.
    pub has_backup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_deleted: Option<u64>,
    /// A Store or MSIX package operation (the History list shows its pill).
    #[serde(default, skip_serializing_if = "is_false")]
    pub package: bool,
    /// A startup-entries operation (the History list shows its pill).
    #[serde(default, skip_serializing_if = "is_false")]
    pub startup: bool,
    /// A browser-extension-entries operation (the History list shows its pill).
    #[serde(default, skip_serializing_if = "is_false")]
    pub browser: bool,
    /// A provision operation (the History list shows its pill).
    #[serde(default, skip_serializing_if = "is_false")]
    pub provision: bool,
    /// The operation ran a package manager's command (the History list shows its pill).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager: Option<ManagerKind>,
    /// The operation never ran an uninstaller: its file was gone and the leftovers were searched alone (the History list shows its pill).
    #[serde(default, skip_serializing_if = "is_false")]
    pub uninstaller_missing: bool,
    /// Set only by `ops::history`: when the backup starts to age (`ops::retention_from`); None when the sweep never ages it out. Never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention_from_ms: Option<u64>,
}

/// What `ops::retention` did, for the start-up notice; never stored.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Retained {
    /// The period in days when automatic deletion was on for what was deleted; None while nothing was deleted, and when only unfinished
    /// deletions were finished with automatic deletion off (the notice then names no period).
    pub days: Option<u32>,
    /// Rows taken before the deletion, so `backup_bytes` is what was freed.
    pub purged: Vec<OpSummary>,
    /// Deletion started but not finished (a held file, access denied, an aliased folder): retried at the next start.
    pub failed: Vec<OpSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HistoryEntry {
    Ok { op: OpSummary },
    Broken { id: String, path: PathBuf, error: String, #[serde(default)] protected: bool },
    Unavailable { protected: bool, error: String },
    /// A winget upgrade record (docs/package-managers.md): appended; the GUI is the only consumer.
    Upgrade { up: UpgradeSummary },
}

/// How a winget upgrade ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpgradeStatus {
    Done,
    Failed,
    NotChanged,
    StillRunning,
    /// Saved before the run and never settled (a crash), or written by a later build.
    #[serde(other)]
    Unknown,
}

/// `upgrades\up-<ms>.json` in the user store: one winget upgrade the user started (docs/package-managers.md). Older builds never read that folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Upgrade {
    pub schema: u32,
    pub id: String,
    pub app_id: String,
    pub name: String,
    pub winget_id: String,
    pub from_version: String,
    pub to_version: String,
    pub started_ms: u64,
    pub run: NativeRun,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_version: Option<String>,
    pub status: UpgradeStatus,
}

/// One row of History for an upgrade record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeSummary {
    pub id: String,
    pub started_ms: u64,
    pub name: String,
    pub from_version: String,
    pub to_version: String,
    pub status: UpgradeStatus,
}

/// Why a trace journal was found but not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Distrust {
    VersionChanged,
    FolderChanged,
    UninstallerChanged,
    ComponentStillInstalled,
    /// A kept previous value does not hash to the fingerprint the journal recorded for it: the journal was damaged or edited after it was written.
    Altered,
}

/// What a plan or a card says about the trace journal of a program.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceUse {
    pub id: String,
    pub created_ms: u64,
    pub trusted: bool,
    pub distrust: Option<Distrust>,
    /// Non-noise Modified files and Deleted objects: shown in the journal, never acted on.
    pub reported: usize,
}

/// One program the same traced installer run created an Uninstall entry for (`installed_with`, docs/installed-with.md). Transient, never stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mate {
    pub app_id: String,
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub trace_id: String,
    /// When the traced install started (ms).
    pub created_ms: u64,
    /// The installer as the journal recorded it (`Launch.raw`).
    pub installer: String,
}

/// What the same installer run created and is not suggested, by reason (counted, never listed).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Excluded {
    /// Hidden entries, drivers and runtimes by name.
    pub components: usize,
    pub microsoft: usize,
    pub same_publisher: usize,
    /// Uniinstaller itself, launcher games, programs without a usable uninstall command, package-manager programs.
    pub other: usize,
}

/// The programs a traced installer run installed together with a program: read-only suggestions, never pre-selected.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledWith {
    pub mates: Vec<Mate>,
    pub excluded: Excluded,
}

/// What a traced install did to one object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Created,
    Modified,
    Deleted,
}

/// A cheap fingerprint of one object in a snapshot. Directory times are ignored (they change with every child), links and keys
/// have no contents of their own, values carry their type and a SHA-256 of type + data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Print {
    File { size: u64, mtime: u64 },
    Dir {},
    Link {},
    Key {},
    Value { kind: u32, sha256: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceChange {
    /// `ops::target_key` of the target.
    pub id: String,
    pub change: Change,
    pub target: Target,
    pub before: Option<Print>,
    pub after: Option<Print>,
    /// Full value data from before the install; kept only where a revert could use it (`trace::finish`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<RegVal>,
    /// A browser cache, a GPU shader cache and the like: kept in the journal, never evidence.
    pub noise: bool,
}

/// Which program a trace journal belongs to. Only `Linked` journals are ever used.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum TraceLink {
    /// Exactly one new visible Uninstall entry appeared: a copy of the program as it was listed right after the install.
    Linked { app: Box<InstalledApp> },
    /// No new visible entry (an update, a reinstall, a hidden component).
    NoProgram {},
    /// Several new visible entries: a bundle; we cannot tell what belongs to whom.
    SeveralPrograms { names: Vec<String> },
}

/// One traced install: the delta between two snapshots.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceJournal {
    pub schema: u32,
    /// `tr-<ms>`
    pub id: String,
    pub created_ms: u64,
    pub finished_ms: u64,
    pub installer: Launch,
    pub native: Option<NativeRun>,
    pub link: TraceLink,
    /// Objects in the "after" snapshot.
    pub objects: u64,
    pub before_ms: u64,
    pub after_ms: u64,
    /// Folders and keys that could not be read in either snapshot; nothing below them is in `changes`.
    pub unreadable: Vec<String>,
    pub changes: Vec<TraceChange>,
}

/// What the GUI shows after a trace.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceSummary {
    pub id: String,
    pub created_ms: u64,
    pub link: TraceLink,
    pub native: Option<NativeRun>,
    pub objects: u64,
    pub before_ms: u64,
    pub after_ms: u64,
    /// Non-noise Created objects.
    pub created: usize,
    /// Display strings of non-noise Modified registry values.
    pub modified_values: Vec<String>,
    /// How many of them carry their previous data (a revert could use it).
    pub restorable_values: usize,
    pub modified_files: Vec<String>,
    pub deleted: Vec<String>,
    pub noise: usize,
    pub unreadable: usize,
}

/// One program on the batch confirmation screen (`batch::prepare`). Never stored. `launch` is the exact command that will be started;
/// None = excluded, and `excluded` says why (an English core text the UI translates).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchEntry {
    pub app_id: String,
    #[serde(default)]
    pub preview: crate::batch::preview::Preview,
    /// None when the id is no longer listed.
    pub app: Option<InstalledApp>,
    pub launch: Option<Launch>,
    pub excluded: Option<String>,
    /// The package manager's command will run instead of the program's own uninstaller (a manager-only row always; a program with its own
    /// uninstaller when the queue's "via Chocolatey" box is ticked and the manager may run here).
    #[serde(default, skip_serializing_if = "is_false")]
    pub via_manager: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchItem {
    pub app_id: String,
    pub name: String,
    /// Binding to the installed program behind the command. Old records are for display only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// Evidence observed at the end of the wait. An exit code is not an uninstall result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<BatchRun>,
    /// The command the confirmation listed; the program is started only while its live command is exactly this one.
    pub launch: Launch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op_id: Option<String>,
    /// The operation's status right after its uninstaller ran (the operation itself moves on with its review).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<OpStatus>,
    /// Why it was not started (an English core text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
    /// The item runs the package manager's command (see `BatchEntry.via_manager`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub via_manager: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchRun {
    pub ended_ms: u64,
    pub elapsed_ms: u64,
    pub wait: BatchWait,
    pub reboot_required: bool,
    pub restart_finishes: usize,
    pub restart_started: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BatchWait {
    Ended,
    TimedOut,
    Stopped,
    Untracked,
    NotLaunched,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum BatchStop {
    User {},
    StillRunning {},
    Restart {},
    Failed { error: String },
    /// Closed by the user after an interruption.
    Interrupted {},
}

/// `batches\b-<ms>.json` in the store of the GUI process that ran it. UI metadata: the helper never reads it; continuing needs a new confirmation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub id: String,
    pub created_ms: u64,
    pub items: Vec<BatchItem>,
    /// Continuations are separate, freshly confirmed queues. A child is valid only after the parent points back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_of: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_by: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dismissed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<BatchStop>,
    /// None while the queue runs, after a crash or a closed window, and after an uninstaller started a restart: the next start offers the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    /// The queue was confirmed with "without windows" (summary text and pills); never used to pre-tick anything.
    #[serde(default, skip_serializing_if = "is_false")]
    pub quiet: bool,
    /// The queue was confirmed with "remove through Chocolatey where possible" (summary text and pills).
    #[serde(default, skip_serializing_if = "is_false")]
    pub managers: bool,
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The startup manager (docs/startup.md). Transient unless marked stored.
// ---------------------------------------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartupKind {
    Run,
    RunOnce,
    Policy,
    Folder,
    Package,
    Task,
    Service,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    User,
    Machine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnOff {
    On,
    Off,
    Unknown,
}

/// What the file an entry runs looks like now (`startup::file_state`): `Gone` only for a confident path (docs/startup.md, D8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileState {
    Present,
    Gone,
    Unavailable,
    Unresolved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskTrigger {
    Logon,
    Boot,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceStart {
    pub delayed: bool,
    pub triggered: bool,
}

/// `State` of a package startup task: 0 to 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PkgState {
    Disabled,
    DisabledByUser,
    Enabled,
    DisabledByPolicy,
    EnabledByPolicy,
    #[serde(other)]
    Unknown,
}

/// What the signature check of a file found (docs/signatures.md). Display only: never evidence, a block or a permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SigState {
    Valid,
    None,
    Bad,
    /// A signature Windows does not trust on this machine without the network (unknown root, broken chain, expired, distrusted).
    Untrusted,
    Unchecked,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SigKind {
    Embedded,
    Catalog,
}

/// Why a signature is `bad`, `untrusted` or `unchecked`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SigWhy {
    // bad
    Digest,
    Malformed,
    // untrusted
    Distrusted,
    Root,
    Chain,
    Expired,
    Other,
    // unchecked
    NotPe,
    Packaged,
    TooBig,
    Cloud,
    Link,
    InUse,
    Denied,
    Antivirus,
    Missing,
    NoDisk,
    Changed,
    CatalogUnavailable,
    Timeout,
    Failed,
    #[serde(other)]
    Unknown,
}

/// The signature of a file (`sig`). `name` is the signer's display name from the certificate; `microsoft` means the chain passed the Microsoft
/// root policy (a name alone proves nothing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signer {
    pub name: String,
    pub microsoft: bool,
    pub state: SigState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<SigKind>,
    /// Signing time from the timestamp, ms since 1970; only when a timestamp exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<SigWhy>,
    /// The HRESULT behind the state, for "Подробнее".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<u32>,
    /// Which worker answered (roadmap 6b): `true` an AppContainer worker, `false` the Low-rights worker (the fallback, or a test's Low mode), absent when no
    /// worker was asked (a skip). Never stored; a cache hit keeps the value of the run that made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolated: Option<bool>,
}

impl Signer {
    /// A result with no signature facts: `state`, an optional reason.
    pub fn bare(state: SigState, why: Option<SigWhy>) -> Signer {
        Signer { name: String::new(), microsoft: false, state, kind: None, signed_ms: None, why, code: None, isolated: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupEntry {
    pub id: String,
    pub kind: StartupKind,
    pub scope: Scope,
    pub name: String,
    /// Where it lives, for display: a registry key, a folder, a task folder, "Services" or the package family.
    pub place: String,
    pub command: String,
    pub file: Option<PathBuf>,
    pub file_state: FileState,
    pub state: OnOff,
    pub pkg_state: Option<PkgState>,
    pub disabled_ms: Option<u64>,
    pub last_run_ms: Option<u64>,
    pub owner: Option<AppRef>,
    pub signer: Option<Signer>,
    /// Hidden by default (display only, D9).
    pub system: bool,
    /// Why it is shown but never changed (an English code the page maps: `policy`, `once`, `link`, `package`, `flags`, `protected`, `service`).
    pub report_only: Option<String>,
    pub trigger: Option<TaskTrigger>,
    pub start: Option<ServiceStart>,
    pub blocks: Vec<Block>,
    pub deletable: bool,
    /// The journal record that switched it off, when it was Uniinstaller.
    pub by_us: Option<String>,
    /// 64 hex: binds a toggle to what was read (`startup::seen_toggle`).
    pub seen: String,
    /// 64 hex: binds a deletion to what was read, the file state included.
    pub seen_delete: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupList {
    pub entries: Vec<StartupEntry>,
    /// English notes of places that could not be read.
    pub unread: Vec<String>,
}

/// A request to change or delete one entry as it was shown (`startup_set`, `startup_begin`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeenEntry {
    pub id: String,
    pub seen: String,
}

/// What one switch wrote and read back (stored in the journal).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Setting {
    /// The raw bytes of a StartupApproved value (None = absent).
    Approved { bytes: Option<Vec<u8>> },
    Task { enabled: bool },
    Service { start: u32, delayed: bool },
    Package { state: u32 },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeOutcome {
    Done,
    Failed,
    Changed,
    #[serde(other)]
    Unknown,
}

/// Stored: `<store>\startup\sc-<ms>.json`, one per switch (docs/startup.md, "The journal").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupChange {
    pub schema: u32,
    pub id: String,
    pub at_ms: u64,
    pub entry: String,
    pub kind: StartupKind,
    pub scope: Scope,
    pub name: String,
    /// The raw command (for a service the raw `ImagePath`, which the enable check compares).
    pub command: String,
    /// Binding of the original entry and setting. Older records are still readable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<String>,
    /// The state the switch aimed at.
    pub on: bool,
    pub before: Setting,
    pub after: Setting,
    pub outcome: Option<ChangeOutcome>,
    pub detail: Option<String>,
}

/// Stored in an `Operation` that deletes broken startup entries: the entry ids that were offered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupDelete {
    pub entries: Vec<String>,
}

/// What `startup::set` answers: the journal record and the entry as read back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupSet {
    pub change: StartupChange,
    pub entry: Option<StartupEntry>,
    #[serde(default)]
    pub undo: Option<StartupUndo>,
}

/// Bound to one completed change in its original store. No command, entry or setting comes from the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartupUndo {
    pub change: String,
    pub protected: bool,
    pub seen: String,
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The browser extension manager (docs/browser-extensions.md). Transient unless marked stored.
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// Stored in an `Operation` of the manager: the registry entries it was made for (rescan reads them again).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserOp {
    pub entries: Vec<BrowserRef>,
}

/// One entry of a manager operation: what to delete and whether it was shown as broken or empty (the only evidence it gets).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserRef {
    pub target: Target,
    pub group: Group,
    pub weak: bool,
}

/// One registry entry the browsers read (an extension key, a Firefox value, a native messaging host key, a force-install value).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserEntry {
    /// The candidate id of its target (`ops::target_key`).
    pub id: String,
    /// `ext`, `moz`, `host` or `force`.
    pub kind: String,
    /// The extension id, the host name or the list number.
    pub name: String,
    /// The registry place as Windows spells it, with the hive.
    pub place: String,
    /// What it points at: the file or folder, the manifest, or the policy text.
    pub target: Option<String>,
    /// `ok`, `broken` (the file it names is gone) or `empty` (a key with nothing in it).
    pub state: String,
    /// The browsers (`BROWSERS` keys) that read this place; empty when none is known to.
    pub readers: Vec<String>,
    /// The readers were measured.
    pub verified: bool,
    pub scope: Scope,
    pub needs_admin: bool,
    /// The program whose folder the file lies in (its display name), when one is installed there.
    pub owner: Option<String>,
    pub blocks: Vec<Block>,
    pub deletable: bool,
    /// 64 hex: binds a deletion to what was read.
    pub seen: String,
}

/// An extension of one browser profile, read from the profile's files (never written).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileExt {
    pub id: String,
    pub name: Option<String>,
    pub version: Option<String>,
    /// `store`, `external`, `policy`, `unpacked` or `unknown`; built-in components are not listed.
    pub kind: String,
    pub enabled: Option<bool>,
    #[serde(default)]
    pub sources: ExtensionSources,
}

/// Read-only associations for one exact browser, profile and extension id. No paths to act on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionSources {
    pub registrations: Vec<String>,
    pub policies: Vec<String>,
    pub hosts: Vec<String>,
    pub owners: Vec<String>,
    pub managed: bool,
    pub ambiguous: bool,
    pub limited: bool,
    pub xpi: Option<XpiReport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum XpiState {
    Matched,
    Unverified,
    Mismatch,
    Invalid,
    TooLarge,
    Unsafe,
    Unreadable,
    Limit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XpiReport {
    pub state: XpiState,
    pub name: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserProfile {
    /// The folder name below the browser's data folder (`Default`, `Profile 1`); a Firefox profile's last path part.
    pub dir: String,
    pub name: String,
    pub extensions: Vec<ProfileExt>,
    /// Why the extensions are not known: `tooLarge`, `io`, `notFound`, `parse`, `link` or `elevated`. Never "no extensions".
    pub unread: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserInfo {
    pub key: String,
    pub name: String,
    pub chromium: bool,
    pub exe: Option<String>,
    pub running: bool,
    pub verified: bool,
    pub profiles: Vec<BrowserProfile>,
    /// Why the profiles are not known (see `BrowserProfile.unread`).
    pub unread: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserList {
    pub browsers: Vec<BrowserInfo>,
    pub entries: Vec<BrowserEntry>,
    /// English notes of places that could not be read.
    pub unread: Vec<String>,
    /// This process has administrator rights: profiles are not read.
    pub elevated: bool,
}

/// Where an extension id is installed (`browser_usage`): one line per browser and profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtUse {
    pub id: String,
    pub browser: String,
    pub profile: String,
    pub enabled: Option<bool>,
}
