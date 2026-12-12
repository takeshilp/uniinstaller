//! Safety rules: protected paths, registry shapes, hard blocks, tiers. Single source of truth;
//! `docs/safety.md` mirrors these tables. Pure functions, no side effects.
use crate::env::{Env, Folders};
use crate::model::*;
use crate::paths::{canonical, is_canonical, is_drive_root, is_inside, is_local_abs, norm, same_or_inside};
use crate::registry;
use crate::sysobj::{Svc, TYPE_DRIVERS, TYPE_USER, TYPE_WIN32, Task, is_windows_task};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

// shortcut: weights, thresholds and the two lists below are not calibrated because there is no VM lab,
// recalibrate when the lab exists.
pub const DOC_EXT: &[&str] = &[
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "pdf", "odt", "ods", "odp", "rtf", "psd", "kra", "blend", "sav", "mp4", "mkv", "mov", "mp3",
    "flac", "wav",
];
// shortcut: user-data heuristic is extension and folder-name lists; a trace cannot tell user data from program data, add stage-3 adapters.
pub const DATA_DIR_NAMES: &[&str] = &[
    "saves", "savegames", "save", "projects", "documents", "backups", "backup", "profiles", "user data", "userdata", "screenshots", "mods",
    "worlds", "recordings",
];
/// First registry components under a software root that are never offered.
pub const RESERVED_SOFTWARE: &[&str] = &["microsoft", "classes", "policies", "wow6432node", "clients", "registeredapplications"];

/// A Microsoft product whose own key `Software\Microsoft\<key>` may be offered after its removal (docs/safety.md, "Microsoft products").
pub struct MsProduct {
    pub key: &'static str,
    /// Display names (case-insensitive, after `scan::name_variants`) of the Uninstall entries that own the key.
    pub owners: &'static [&'static str],
    /// Package families that may share the key; one registered for the user blocks the offer.
    pub blocking_packages: &'static [&'static str],
}

/// The allow list: every other key under `Software\Microsoft` stays `ProtectedRegistry "reserved vendor key"`. Adding a product = one line here and a
/// measurement in docs/safety.md.
// shortcut: only the three measured products (OneDrive, PowerToys, Teams), the whole key only, for the product's own Win32 program; add a line per measured product.
pub const MS_PRODUCTS: &[MsProduct] = &[
    MsProduct { key: "OneDrive", owners: &["Microsoft OneDrive"], blocking_packages: &[] },
    MsProduct { key: "PowerToys", owners: &["PowerToys", "PowerToys (Preview)"], blocking_packages: &[] },
    MsProduct {
        key: "Teams",
        owners: &["Microsoft Teams classic", "Microsoft Teams", "Teams Machine-Wide Installer"],
        blocking_packages: &["MSTeams_8wekyb3d8bbwe", "MicrosoftTeams_8wekyb3d8bbwe"],
    },
];

/// The allow-list entry whose key is named `name` (case-insensitive).
pub fn ms_product(name: &str) -> Option<&'static MsProduct> {
    MS_PRODUCTS.iter().find(|p| p.key.eq_ignore_ascii_case(name))
}

/// The rule for a `Software\Microsoft\<product>` key, as a table (`scan::evaluate` supplies the facts). `blocker` is a registered package family that
/// may share the key. The owner of an HKLM key is checked separately (TrustedInstaller).
pub fn ms_key_rule(hive: Hive, has_hklm_source: bool, forced: bool, package: bool, microsoft: bool, entry_matches: bool, blocker: Option<&str>) -> Option<Block> {
    let b = |code, d: String| Some(Block { code, detail: d, path: None });
    if forced || package || !microsoft || !entry_matches {
        return b(BlockCode::ProtectedRegistry, "reserved vendor key".into());
    }
    if let Some(f) = blocker {
        return b(BlockCode::SharedWithOtherApp, format!("a Store app {f} may use this key"));
    }
    if hive == Hive::Hklm && !has_hklm_source {
        return b(BlockCode::OutsideAllowedZone, "a per-user entry does not reach HKLM".into());
    }
    None
}

pub const W_IN_INSTALL_DIR: i32 = 45;
pub const W_CORROBORATED: i32 = 35;
pub const W_REFERS: i32 = 30;
pub const W_TARGET_MISSING: i32 = 15;
pub const W_OWN_ENTRY: i32 = 60;
pub const W_EXACT_ANCHOR: i32 = 60;
pub const W_EXACT_NAME: i32 = 20;
pub const W_PUBLISHER: i32 = 10;
pub const W_USER_DATA: i32 = -50;
pub const W_OUTSIDE_ZONES: i32 = -20;
/// Created by a traced install, near the program's folder or backed by other evidence (calibration, not measured).
pub const W_TRACE_CREATED: i32 = 100;
/// Created by a traced install, away from the program's folder: Review, never preselected.
pub const W_TRACE_FAR: i32 = 50;
/// A revert candidate: the trace recorded the value before the install.
pub const W_TRACE_MODIFIED: i32 = 50;
/// The most Windows Installer evidence tops a registered file, or a component folder named like the program, up to: Review, never Safe
/// (docs/msi.md; calibration, not measured).
pub const W_MSI: i32 = 50;
/// The same for any other component folder: Weak, so only an individual tick takes it (a vendor or shared folder must not go with the group).
pub const W_MSI_FOLDER: i32 = 35;
/// A folder named like the program (docs/lookalike-names.md): always Weak, with or without `UserDataLikely`.
pub const W_LOOKALIKE: i32 = 15;
pub const SAFE_AT: i32 = 80;
pub const REVIEW_AT: i32 = 40;
const _: () = assert!(W_LOOKALIKE < REVIEW_AT);

pub fn tier(score: i32, has_blocks: bool) -> Tier {
    if has_blocks {
        Tier::Blocked
    } else if score >= SAFE_AT {
        Tier::Safe
    } else if score >= REVIEW_AT {
        Tier::Review
    } else {
        Tier::Weak
    }
}

/// The settings and user-data group, previous-value reverts, services and tasks, file-type command shells, and anything that looks like
/// user data are never preselected: stopping and deleting a system object has effects beyond files, and nothing is traced for it
/// (spec 7, stage 3); a removed shell makes Windows ask how to open the file type (docs/handlers.md); a removed extension key makes a browser uninstall
/// the extension and its data, and a removed policy value changes what every user's browser enforces (docs/browser-extensions.md).
// shortcut: install-dir leftovers are never preselected unless a trace journal confirms them (they score at most Review otherwise),
// the user ticks them.
pub fn default_selected(tier: Tier, group: Group, user_data: bool) -> bool {
    tier == Tier::Safe && !matches!(group, Group::Data | Group::Revert | Group::Services | Group::Handlers | Group::Package | Group::Traces | Group::Firewall | Group::Browser | Group::Policies | Group::Lookalike) && !user_data
}

/// Top-level Classes keys that are no file type: never the base of a handler shell.
const NOT_BASES: [&str; 4] = ["clsid", "wow6432node", "applications", "systemfileassociations"];
/// Windows' own shared bases: their shells hold Windows verbs (`Directory\shell` = `none`), never a shape.
const SHARED_BASES: [&str; 7] = ["*", "directory", "folder", "drive", "allfilesystemobjects", "desktopbackground", "unknown"];

/// The one registry shape of a handler shell (docs/handlers.md): `<Classes root>\<base>\shell`, where `<base>` is one name (a ProgID or a
/// protocol, not an extension, not a shared Windows base) or `Applications\<name>`. Returns the index of the root in `env.classes` and the
/// lower-case base. Every root of `env.classes` qualifies, HKLM and HKCU alike (variant F, docs/handlers.md); only the 64-bit view, because
/// `env.classes` lists only that one. What an HKLM shell needs on top (a machine-wide command that does not depend on the user, no Windows-owned
/// key) is checked by `references::shell_problem`.
// shortcut: shared Windows bases, SystemFileAssociations, Directory\Background and extension keys are no shape (0 dangling measured, their shells
// hold Windows verbs); add per-verb candidates there if a measurement shows dangling ones.
pub fn handler_base(env: &Env, key: &RegPath) -> Option<(usize, String)> {
    let (i, c) = env.classes.iter().enumerate().find_map(|(i, r)| key.below(r).map(|c| (i, c)))?;
    if c.iter().any(String::is_empty) {
        return None;
    }
    let ok = match c.as_slice() {
        [b, s] => s == "shell" && !b.starts_with('.') && !NOT_BASES.contains(&b.as_str()) && !SHARED_BASES.contains(&b.as_str()),
        [a, _, s] => a == "applications" && s == "shell",
        _ => false,
    };
    ok.then(|| (i, c[..c.len() - 1].join("\\")))
}

/// Schemes Windows and many programs share: such a protocol key is never offered whole, only its shell (docs/protocols.md). Every `ms-*` name too.
// shortcut: a fixed list: a scheme Windows adds later is protected only by the other rules (docs/protocols.md); extend it when one shows up.
const SYSTEM_SCHEMES: &[&str] = &[
    "http", "https", "ftp", "ftps", "file", "mailto", "news", "nntp", "snews", "telnet", "tel", "callto", "sip", "sips", "im", "ldap", "ldaps", "irc", "ircs", "xmpp", "sms", "mms", "rtsp",
    "webcal", "feed", "feeds", "about", "res", "javascript", "vbscript", "mk", "its", "local", "shell", "search", "search-ms", "microsoft-edge", "windowsdefender",
];

/// Whether a protocol name is one Windows or many programs share (`SYSTEM_SCHEMES`, the `ms-` prefix). Case-insensitive.
pub fn system_scheme(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("ms-") || SYSTEM_SCHEMES.contains(&n.as_str())
}

/// Extensions that are never offered, whole or as a default value: Windows' own and the ones that run or open as programs (docs/protocols.md).
pub const SYSTEM_EXTS: &[&str] = &[
    "exe", "com", "bat", "cmd", "lnk", "pif", "scr", "cpl", "dll", "sys", "msi", "msp", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "reg", "url", "inf", "hta", "msc",
];

/// A protocol or ProgID key: `<Classes root>\<name>`, one name that is not an extension and not a Windows base (the names `handler_base` refuses
/// are refused here too). Shape only, like `handler_base`; the content rules are `references::type_problem`, run by `scan::evaluate`.
pub fn type_base(env: &Env, key: &RegPath) -> Option<(usize, String)> {
    let (i, c) = env.classes.iter().enumerate().find_map(|(i, r)| key.below(r).map(|c| (i, c)))?;
    match c.as_slice() {
        [b] if !b.is_empty() && !b.starts_with('.') && !NOT_BASES.contains(&b.as_str()) && !SHARED_BASES.contains(&b.as_str()) => Some((i, b.clone())),
        _ => None,
    }
}

/// An extension key: `<Classes root>\.<ext>`, not a system extension. Returns the root index and the lower-case name with its dot.
pub fn ext_base(env: &Env, key: &RegPath) -> Option<(usize, String)> {
    let (i, c) = env.classes.iter().enumerate().find_map(|(i, r)| key.below(r).map(|c| (i, c)))?;
    match c.as_slice() {
        [b] if b.len() > 1 && b.starts_with('.') && !b[1..].contains('.') && !SYSTEM_EXTS.contains(&&b[1..]) => Some((i, b.clone())),
        _ => None,
    }
}

/// The shell of a handler's `...\<verb>\command` key: the key minus its last two components, when `handler_base` accepts it.
pub fn handler_shell(env: &Env, command_key: &RegPath) -> Option<RegPath> {
    let (rest, last) = command_key.path.rsplit_once('\\')?;
    let (shell, _verb) = rest.rsplit_once('\\')?;
    let shell = RegPath::new(command_key.hive, command_key.view, shell);
    (last.eq_ignore_ascii_case("command") && handler_base(env, &shell).is_some()).then_some(shell)
}

/// Folders of the real system, canonicalized, computed once. An `Err` makes every path `Unverifiable`.
pub fn real_folders() -> &'static Result<Folders, String> {
    static REAL: OnceLock<Result<Folders, String>> = OnceLock::new();
    REAL.get_or_init(|| {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or("LOCALAPPDATA is not set")?;
        Folders::system(&local.join("uniinstaller-data")).map_err(|e| e.0)
    })
}

/// Why `path` is protected under `f`, if it is. Pure.
/// `lnk_exception`: a Shortcuts-group `.lnk` file directly on a desktop or inside a Start Menu is exempt from the tree rule.
pub fn protected_reason(f: &Folders, path: &Path, group: Group) -> Option<String> {
    if !is_local_abs(path) {
        return Some("not a local absolute path".into());
    }
    if is_drive_root(path) {
        return Some("drive root".into());
    }
    for r in &f.protected_roots {
        if same_or_inside(r, path) {
            return Some(format!("equals or contains protected root {}", r.display()));
        }
    }
    // The one exception (docs/store-apps.md, D9): the exact data folder of a package family, directly inside `Folders.packages_data`, lifts that one
    // tree. Every root and every other tree is still checked, so a `packages_data` that lies inside another profile stays blocked by that profile's tree.
    let lifted = (group == Group::Package)
        .then_some(f.packages_data.as_deref())
        .flatten()
        .filter(|d| path.parent().is_some_and(|p| norm(p) == norm(d)) && path.file_name().and_then(|n| n.to_str()).is_some_and(crate::msix::valid_family));
    let is_lnk = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    let lnk_exception = group == Group::Shortcuts
        && is_lnk
        && path.parent().is_some_and(|p| {
            f.desktops.iter().any(|d| norm(d) == norm(p)) || f.start_menu.iter().any(|s| same_or_inside(p, s))
        });
    if lnk_exception {
        return None;
    }
    for t in &f.protected_trees {
        if lifted.is_some_and(|d| norm(t) == norm(d)) {
            continue;
        }
        if same_or_inside(t, path) || is_inside(path, t) {
            return Some(format!("inside or around protected tree {}", t.display()));
        }
    }
    None
}

/// What other installed apps own: install dirs, uninstaller exes and icons (canonical where they exist), plus their existing
/// settings folders and Software keys named by the scan's own rule (`scan::name_pairs`), plus derived install dirs.
#[derive(Debug, Default, Clone)]
pub struct Anchors {
    pub dirs: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
    /// Existing `<AppData root>\[<publisher>\]<name>` folders of other apps, every name variant.
    pub data_dirs: Vec<PathBuf>,
    /// Existing `<Software root>\[<publisher>\]<name>` keys of other apps, every name variant, plus the Uninstall entries
    /// (`sources`) of every other listed app.
    pub keys: Vec<RegPath>,
    /// Install dirs derived for other apps that have no InstallLocation (uninstaller and icon share a folder, as `find_anchor`
    /// does for the target). Used only by `referenced_in`: as path anchors they would block the files of apps such as Steam.
    pub derived_dirs: Vec<PathBuf>,
    /// The target's own shortcut paths recorded at `begin` (`Operation.links`); a usage trace may name one of them. Empty for every other use.
    pub links: Vec<String>,
    /// The extension ids the target's own files named at `begin` (`Operation.ext_ids`); read by `browser::problem`. Empty for every other use.
    pub ext_ids: Vec<ExtId>,
    /// The application IDs the target's own shortcuts carried at `begin` (`Operation.aumids`); read by `usage::aumid_problem`. Empty for every other use.
    pub aumids: Vec<LinkAumid>,
    /// Every shortcut and taskbar pin on this machine with its target and ID, read on first use only (`usage::live_links`): the shared-ID rule needs it
    /// only when a recorded ID matched a value.
    pub live_links: std::cell::OnceCell<Vec<crate::usage::LiveLink>>,
    /// Every other program's names as a look-alike folder is judged against them (`lookalike::claimed_by`); read by nothing else, so no other rule changes.
    pub names: Vec<crate::lookalike::Other>,
}

impl Anchors {
    /// Why `path` (or a target it references) touches another app, if it does.
    pub fn covering(&self, path: &Path, own_dir: Option<&Path>) -> Option<String> {
        for a in self.dirs.iter().chain(&self.files) {
            if same_or_inside(a, path) {
                return Some(format!("contains another app's files: {}", a.display()));
            }
        }
        if let Some(a) = self.data_dirs.iter().find(|a| same_or_inside(a, path)) {
            return Some(format!("holds another app's settings folder {}", a.display()));
        }
        for d in &self.dirs {
            let ours_inside = own_dir.is_some_and(|o| same_or_inside(o, d));
            if is_inside(path, d) && !ours_inside {
                return Some(format!("inside another app's install dir {}", d.display()));
            }
        }
        None
    }

    /// Why a registry key is or holds another app's settings key, if it does (same hive and view).
    // shortcut: `RegPath::same` compares ASCII-case-insensitively while `below` lowercases Unicode, so two non-ASCII names that
    // differ only in case are not seen as equal; compare lowercased paths if such a vendor name shows up.
    pub fn key_holding(&self, key: &RegPath) -> Option<String> {
        self.keys.iter().find(|k| k.same(key) || k.below(key).is_some()).map(|k| format!("holds another app's settings key {}", k.display()))
    }

    /// Why a registry key is, or lies inside, another app's key (settings key or Uninstall entry), if it does (same hive and view).
    pub fn key_inside(&self, key: &RegPath) -> Option<String> {
        self.keys.iter().find(|k| k.same(key) || key.below(k).is_some()).map(|k| format!("inside another app's key {}", k.display()))
    }

    /// Why registry text (one path per line or `;` item) equals or points into another app's install dir, if it does.
    /// A drive root or a protected root is never an app's own folder here (it would claim every value that names any path under it);
    /// the path rule `covering` keeps blocking such folders.
    // shortcut: references are matched as normalized text, so 8.3 and other alias spellings of another app's folder are missed,
    // and so is a folder reached through a junction or SUBST (anchors are canonical, registry text is not); comma-separated lists,
    // a folder followed by arguments without a trailing backslash (`C:\PF\Plugin /S`) and unexpanded REG_MULTI_SZ items are missed
    // too; resolve each path-like token and keep the raw InstallLocation if a lab run or a user report shows one slipping through.
    pub fn referenced_in(&self, f: &Folders, text: &str, own_dir: Option<&Path>) -> Option<String> {
        points_into(&self.theirs(f, own_dir), text)
    }

    /// The other apps' folders as `referenced_in` matches them: (folder, `folder\` needle). Build it once and call `points_into` per text.
    pub fn theirs(&self, f: &Folders, own_dir: Option<&Path>) -> Vec<(PathBuf, String)> {
        // As in `covering`: an app whose dir holds ours (a host and its plugin) does not claim what we reference.
        self.dirs
            .iter()
            .chain(&self.derived_dirs)
            .filter(|d| !own_dir.is_some_and(|o| same_or_inside(o, d)) && !is_drive_root(d) && !f.protected_roots.iter().any(|r| same_or_inside(r, d)))
            .map(|d| (d.clone(), format!("{}\\", norm(d).trim_end_matches('\\'))))
            .collect()
    }
}

/// The matching half of `Anchors::referenced_in`: why `text` points into one of the folders of `theirs`, if it does.
pub fn points_into(theirs: &[(PathBuf, String)], text: &str) -> Option<String> {
    let low = text.replace('/', "\\").to_lowercase();
    low.split(['\n', ';']).find_map(|part| {
        let bare = Path::new(part.trim().trim_matches('"'));
        theirs
            .iter()
            .find(|(d, needle)| same_or_inside(bare, d) || part.contains(needle.as_str()))
            .map(|(d, _)| format!("points into another app's install dir {}", d.display()))
    })
}

/// Whether registry text (one path per line or `;` item) equals or points into `dir`. Used to attribute a changed value to a program.
pub fn text_refers_to(text: &str, dir: &Path) -> bool {
    let needle = format!("{}\\", norm(dir).trim_end_matches('\\'));
    text.replace('/', "\\").to_lowercase().split(['\n', ';']).any(|part| same_or_inside(Path::new(part.trim().trim_matches('"')), dir) || part.contains(&needle))
}

/// Hard blocks that depend only on the path itself and the environment.
pub fn path_blocks(env: &Env, path: &Path, group: Group, install_dir: Option<&Path>, anchors: &Anchors) -> Vec<Block> {
    let mut out = Vec::new();
    let mut add = |code, detail: String| out.push(Block { code, detail, path: None });
    match real_folders() {
        Err(e) => add(BlockCode::Unverifiable, format!("real system folders unavailable: {e}")),
        Ok(real) => {
            if let Some(why) = protected_reason(real, path, group) {
                add(BlockCode::ProtectedPath, why);
            }
        }
    }
    if let Some(why) = protected_reason(&env.folders, path, group) {
        add(BlockCode::ProtectedPath, why);
    }
    let in_zone = env.folders.zone_roots().any(|z| is_inside(path, z)) || install_dir.is_some_and(|d| is_inside(path, d));
    if !in_zone {
        add(BlockCode::OutsideAllowedZone, "not inside a known zone or the install dir".into());
    }
    if !path.parent().is_some_and(is_canonical) {
        add(BlockCode::NonCanonicalPath, "parent folder is an alias, short name or not canonical".into());
    }
    if let Some(why) = anchors.covering(path, install_dir) {
        add(BlockCode::SharedWithOtherApp, why);
    }
    out
}

/// Registry shapes the product may touch; anything else is blocked.
pub fn registry_blocks(env: &Env, target: &Target) -> Vec<Block> {
    let block = |code, d: &str| vec![Block { code, detail: d.to_string(), path: None }];
    match target {
        // Services and tasks are removed only through the Service Control Manager and the Task Scheduler, never as registry keys (spec 9.7):
        // their Services keys stay `ProtectedRegistry` below, and nothing routes these targets here.
        Target::Path { .. } | Target::Service { .. } | Target::Task { .. } | Target::FirewallRule { .. } => block(BlockCode::OutsideAllowedZone, "not a registry target"),
        Target::RegKey { .. } | Target::RegValue { .. } if crate::browser::shape_of(env, target).is_some() => vec![], // the shape only; `browser::problem` judges the content
        Target::RegKey { key } if crate::usage::key_place_of(env, key).is_some() => vec![], // the shape only; `usage::key_problem` judges the content
        Target::RegKey { key } => {
            // The command shell of a file type, or a protocol or file-type key: their own rules (`references::shell_problem`, `type_problem`) run
            // in `scan::evaluate`; every other key under Classes keeps the blocks below.
            if handler_base(env, key).is_some() || type_base(env, key).is_some() || ext_base(env, key).is_some() {
                return vec![];
            }
            for r in env.uninstall_roots.iter().chain(&env.app_paths_roots) {
                if let Some(c) = key.below(r) {
                    return if c.len() == 1 { vec![] } else { block(BlockCode::ProtectedRegistry, "must be exactly one level below Uninstall or App Paths") };
                }
            }
            for r in &env.software_roots {
                if let Some(c) = key.below(r) {
                    if c.len() > 2 {
                        return block(BlockCode::ProtectedRegistry, "deeper than two levels below Software");
                    }
                    if c[0] == "microsoft" && c.len() == 2 && ms_product(&c[1]).is_some() {
                        return vec![]; // the shape only; `scan::evaluate` applies `ms_key_rule`
                    }
                    if RESERVED_SOFTWARE.contains(&c[0].as_str()) {
                        return block(BlockCode::ProtectedRegistry, "reserved vendor key");
                    }
                    return vec![];
                }
            }
            let is_root = env
                .uninstall_roots
                .iter()
                .chain(&env.app_paths_roots)
                .chain(&env.software_roots)
                .chain(&env.run_roots)
                .any(|r| key.same(r));
            if is_root {
                block(BlockCode::ProtectedRegistry, "a whole root key is never touched")
            } else {
                block(BlockCode::OutsideAllowedZone, "registry key outside the allowed shapes")
            }
        }
        // shortcut: previous values are restored only in Run, App Paths and vendor keys; Classes (file associations), Services and Uninstall values
        // are report-only, add per-adapter rules in stage 3.
        Target::RegRevert { key, name, previous } => {
            if registry::to_regtype(previous.kind).is_none() {
                return block(BlockCode::Unverifiable, "the previous value has an unknown type");
            }
            let run = !name.is_empty() && env.run_roots.iter().any(|r| key.same(r));
            let app_paths = name.is_empty() && env.app_paths_roots.iter().any(|r| key.below(r).is_some_and(|c| c.len() == 1));
            let vendor = env.software_roots.iter().any(|r| key.below(r).is_some_and(|c| !RESERVED_SOFTWARE.contains(&c[0].as_str())));
            if run || app_paths || vendor {
                vec![]
            } else {
                block(BlockCode::ProtectedRegistry, "previous values are restored only in Run, App Paths and vendor keys")
            }
        }
        Target::RegValue { key, name } => {
            // the default value of an extension key is a shape too (`references::ext_problem` judges it in `scan::evaluate`)
            // a named value of a Run or RunOnce key (never the policy key) is a shape too: the startup manager deletes broken ones (docs/startup.md)
            let startup = !name.is_empty() && env.startup.keys.iter().any(|p| p.kind != StartupKind::Policy && key.same(&p.key));
            if startup || (!name.is_empty() && env.run_roots.iter().any(|r| key.same(r))) || (name.is_empty() && ext_base(env, key).is_some()) || (!name.is_empty() && crate::usage::place_of(env, key).is_some()) {
                vec![]
            } else {
                block(BlockCode::ProtectedRegistry, "only named values directly inside a Run key are allowed")
            }
        }
    }
}

/// Why a command line also names a place under a Program Files root (env or real) outside `own` (the confirmed folder, or the picked
/// file of a file-only forced target), if it does: such a place belongs to a program the list may not know (an unregistered vendor
/// folder, measured: NvDriverUpdateCheckDaily runs NvContainer with `-d "...\NVIDIA App\..."`). ProgramData and other drives are not checked.
// shortcut: Program Files roots only, fail closed: the program's own second folder (its x86 half, the vendor's Common Files) blocks too;
// widen `own` to the program's other registered folders if users report blocked services of their own program.
pub fn names_elsewhere(text: &str, roots: &[&Path], own: &Path) -> Option<String> {
    let low = text.replace('/', "\\").to_lowercase();
    let own = norm(own);
    for r in roots {
        let needle = format!("{}\\", norm(r).trim_end_matches('\\'));
        let mut from = 0;
        while let Some(i) = low[from..].find(&needle) {
            let at = &low[from + i..];
            let inside = at.starts_with(&own) && at[own.len()..].chars().next().is_none_or(|c| matches!(c, '\\' | '"' | ' ' | ',' | ';' | '\n'));
            if !inside {
                let end = at.find(['"', ',', ';', '\n']).unwrap_or(at.len());
                return Some(format!("also refers to {} outside the program's folder", at[..end].trim_end()));
            }
            from += i + needle.len();
        }
    }
    None
}

/// Why a service's program belongs to Windows, if it does: it lies in a protected tree of the env or the real folders (Windows, Common
/// Files, `ProgramData\Microsoft`, WindowsApps, Package Cache, ...), or it exists and is owned by TrustedInstaller, or its owner cannot be
/// read. A missing program (the usual leftover) is judged by its path only.
// shortcut: an existing program whose owner cannot be read blocks the service (fail closed); measure on real data before relaxing.
pub fn program_protected(env: &Env, bin: &Path) -> Option<String> {
    let real = match real_folders() {
        Ok(r) => r,
        Err(e) => return Some(format!("cannot verify: {e}")),
    };
    let canon = canon_if_exists(bin);
    for f in [&env.folders, real] {
        // The canonical spelling too: an 8.3 name or a junction in the path must not hide a protected tree.
        if let Some(why) = protected_reason(f, bin, Group::ProgramFiles).or_else(|| protected_reason(f, &canon, Group::ProgramFiles)) {
            return Some(format!("its program is in a protected Windows folder ({why})"));
        }
    }
    // a program that cannot be looked at has an owner that cannot be read: blocked below
    if crate::paths::present(bin) {
        match crate::force::owner_sid(bin) {
            None => return Some("the owner of its program cannot be read".into()),
            Some(s) if s == crate::force::TRUSTED_INSTALLER => return Some("its program belongs to Windows (owned by TrustedInstaller)".into()),
            Some(_) => {}
        }
    }
    None
}

/// Hard blocks of a Windows service, pure: drivers and per-user services are not supported, a program that belongs to Windows
/// (`program_protected`) is Windows' own, and a service another service depends on stays.
// shortcut: drivers and per-user services are report-only (Unsupported); add their removal with its own safety rules if users need it.
pub fn service_blocks(s: &Svc, dependents: &[String], protected: Option<String>) -> Vec<Block> {
    let mut out = Vec::new();
    let mut add = |code, d: String| out.push(Block { code, detail: d, path: None });
    if s.kind & TYPE_DRIVERS != 0 {
        add(BlockCode::Unsupported, "a driver: drivers are not removed".into());
    } else if s.kind & TYPE_USER != 0 {
        add(BlockCode::Unsupported, "a per-user service".into());
    } else if s.kind & TYPE_WIN32 == 0 {
        add(BlockCode::Unsupported, format!("not a service process (Type {:#x})", s.kind));
    }
    if let Some(why) = protected {
        add(BlockCode::ProtectedPath, why);
    }
    if !dependents.is_empty() {
        add(BlockCode::SharedWithOtherApp, format!("other services depend on it: {}", dependents.join(", ")));
    }
    out
}

/// Hard blocks of a scheduled task, pure: Windows' own tasks (the `\Microsoft` folder) and tasks with an action other than a program.
// shortcut: a task's other actions (COM handlers, e-mail, message boxes) are not matched, so such a task is Unsupported; its working
// directory is not matched either.
pub fn task_blocks(t: &Task) -> Vec<Block> {
    let mut out = Vec::new();
    if is_windows_task(&t.path) {
        out.push(Block { code: BlockCode::ProtectedPath, detail: "a Windows task (the \\Microsoft folder)".into(), path: None });
    }
    if t.other > 0 {
        out.push(Block { code: BlockCode::Unsupported, detail: "it also runs actions other than a program".into(), path: None });
    }
    out
}

/// The zone root (or install dir) that contains `path`, used to stop empty-folder cleanup.
pub fn zone_root_of(env: &Env, install_dir: Option<&Path>, path: &Path) -> Option<PathBuf> {
    env.folders.zone_roots().find(|z| is_inside(path, z)).cloned().or_else(|| install_dir.filter(|d| is_inside(path, d)).map(Path::to_path_buf))
}

/// Canonical form when the path exists, otherwise unchanged.
pub fn canon_if_exists(p: &Path) -> PathBuf {
    if crate::paths::present(p) { canonical(p).unwrap_or_else(|_| p.to_path_buf()) } else { p.to_path_buf() }
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Provisioned packages (docs/provisioned.md, docs/safety.md): which packages Windows may stop installing for new users.
// ----------------------------------------------------------------------------------------------------------------------------------------

/// The publisher id of Microsoft's own packages and of Microsoft Windows' (`8wekyb3d8bbwe`, `cw5n1h2txyewy`).
pub const MS_PUBLISHER: &str = "8wekyb3d8bbwe";
pub const WINDOWS_PUBLISHER: &str = "cw5n1h2txyewy";

/// Families (`Name_<publisher id>` of Microsoft Corporation) whose deprovisioning is refused: the Store, its purchase helper, App Installer, Windows Security
/// and Edge. Compared case-insensitively.
// shortcut: a fixed list in code, not read from Windows; upgrade: when a feature update adds an essential package (docs/provisioned.md).
pub const PROVISION_KEEP: &[&str] = &["Microsoft.WindowsStore", "Microsoft.StorePurchaseApp", "Microsoft.DesktopAppInstaller", "Microsoft.SecHealthUI", "Microsoft.MicrosoftEdge.Stable"];
/// Name prefixes of runtimes and frameworks (publisher `8wekyb3d8bbwe`) that are refused too: other packages depend on them.
pub const PROVISION_KEEP_PREFIX: &[&str] = &[
    "MicrosoftCorporationII.WinAppRuntime.",
    "Microsoft.WindowsAppRuntime.",
    "Microsoft.VCLibs.",
    "Microsoft.UI.Xaml.",
    "Microsoft.NET.Native.",
    "Microsoft.DirectXRuntime",
    "Microsoft.Services.Store.Engagement",
];
pub const PROV_ESSENTIAL: &str = "PROV_ESSENTIAL";

/// Packages that may be deprovisioned but whose absence a new user notices: (family name, warning code). The dialog adds the line of the code.
pub const PROVISION_WARN: &[(&str, &str)] = &[
    ("Microsoft.ScreenSketch", "PROV_WARN_SNIP"),
    ("Microsoft.WindowsTerminal", "PROV_WARN_DEFAULT_APP"),
    ("Microsoft.WindowsNotepad", "PROV_WARN_DEFAULT_APP"),
    ("Microsoft.Windows.Photos", "PROV_WARN_DEFAULT_APP"),
    ("Microsoft.XboxIdentityProvider", "PROV_WARN_XBOX"),
    ("Microsoft.Xbox.TCUI", "PROV_WARN_XBOX"),
    ("Microsoft.HEVCVideoExtension", "PROV_WARN_PAID"),
];
/// A package laid down by a Win32 installer (not Store-signed): only that installer brings it back.
pub const PROV_WARN_WIN32: &str = "PROV_WARN_WIN32";

fn split_family(family: &str) -> Option<(&str, &str)> {
    family.rsplit_once('_')
}

/// `PROV_ESSENTIAL` for a family on the keep list (the publisher must be Microsoft's), None otherwise.
pub fn provision_keep(family: &str) -> Option<&'static str> {
    let (name, publisher) = split_family(family)?;
    if !publisher.eq_ignore_ascii_case(MS_PUBLISHER) {
        return None;
    }
    let low = name.to_ascii_lowercase();
    (PROVISION_KEEP.iter().any(|k| k.eq_ignore_ascii_case(name)) || PROVISION_KEEP_PREFIX.iter().any(|p| low.starts_with(&p.to_ascii_lowercase()))).then_some(PROV_ESSENTIAL)
}

/// The warning code of a family on `PROVISION_WARN`.
pub fn provision_warn(family: &str) -> Option<&'static str> {
    let (name, publisher) = split_family(family)?;
    if !publisher.eq_ignore_ascii_case(MS_PUBLISHER) {
        return None;
    }
    PROVISION_WARN.iter().find(|(f, _)| f.eq_ignore_ascii_case(name)).map(|(_, c)| *c)
}

/// The block known from the family alone, without rights: the Windows publisher (`cw5n1h2txyewy`: Widgets, Cross Device...) is a part of Windows, then the keep list.
pub fn provision_read_block(family: &str) -> Option<&'static str> {
    let (_, publisher) = split_family(family)?;
    if publisher.eq_ignore_ascii_case(WINDOWS_PUBLISHER) {
        return Some("PKG_SYSTEM");
    }
    provision_keep(family)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake() -> Folders {
        let p = |s: &str| PathBuf::from(s);
        Folders {
            user_profiles: Some(p(r"C:\Users")),
            profile: Some(p(r"C:\Users\me")),
            program_files: vec![p(r"C:\Program Files")],
            app_data: vec![p(r"C:\Users\me\AppData\Roaming"), p(r"C:\ProgramData")],
            start_menu: vec![p(r"C:\Users\me\AppData\Roaming\Microsoft\Windows\Start Menu\Programs"), p(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs")],
            desktops: vec![p(r"C:\Users\me\Desktop")],
            startup: vec![],
            protected_roots: vec![p(r"C:\Users"), p(r"C:\Users\me"), p(r"C:\Users\Other"), p(r"C:\Program Files"), p(r"C:\Temp"), p(r"C:\ProgramData")],
            protected_trees: vec![
                p(r"C:\Windows"),
                p(r"C:\Users\me\Documents"),
                p(r"C:\Users\me\Desktop"),
                p(r"C:\Users\me\OneDrive"),
                p(r"C:\ProgramData\Microsoft"),
                p(r"C:\Users\me\AppData\Roaming\Microsoft"),
            ],
            windows_dir: p(r"C:\Windows"),
            system_dir: p(r"C:\Windows\System32"),
            packages_data: None,
            mutable_apps: None,
            named: Default::default(),
            raw: Default::default(),
        }
    }

    #[test]
    fn package_group_lifts_only_the_exact_data_folder() {
        let fam = "Vendor.App_8wekyb3d8bbwe";
        let mut f = fake();
        f.packages_data = Some(PathBuf::from(r"C:\Users\me\AppData\Local\Packages"));
        f.protected_trees.push(PathBuf::from(r"C:\Users\me\AppData\Local\Packages"));
        f.protected_roots.push(PathBuf::from(r"C:\Users\me\AppData\Local"));
        f.protected_trees.push(PathBuf::from(r"C:\Users\Other")); // as `Folders::build`: another user's profile is a tree
        let blocked = |f: &Folders, g: Group, p: &str| protected_reason(f, Path::new(p), g).is_some();
        let data = format!(r"C:\Users\me\AppData\Local\Packages\{fam}");
        assert!(!blocked(&f, Group::Package, &data), "the exact data folder passes");
        assert!(blocked(&f, Group::Data, &data), "any other group stays blocked");
        assert!(blocked(&f, Group::Package, r"C:\Users\me\AppData\Local\Packages"), "Packages itself");
        assert!(blocked(&f, Group::Package, &format!(r"{data}\LocalState")), "inside the data folder");
        assert!(blocked(&f, Group::Package, r"C:\Users\me\AppData\Local\Packages\not a family"), "an invalid leaf");
        assert!(blocked(&f, Group::Package, r"C:\Users\Other\AppData\Local\Packages\Vendor.App_8wekyb3d8bbwe"), "another profile's Packages");
        // A packages folder that lies inside another profile's tree is still blocked by that tree.
        f.packages_data = Some(PathBuf::from(r"C:\Users\Other\AppData\Local\Packages"));
        assert!(blocked(&f, Group::Package, r"C:\Users\Other\AppData\Local\Packages\Vendor.App_8wekyb3d8bbwe"), "even when it is the lifted tree's folder");
        // Without packages_data nothing is lifted.
        f.packages_data = None;
        assert!(blocked(&f, Group::Package, &data));
    }

    #[test]
    fn anchors_settings_rules() {
        let k = |v: View, s: &str| RegPath::new(Hive::Hklm, v, s);
        let a = Anchors { data_dirs: vec![PathBuf::from(r"C:\R\Vendor\Editor")], keys: vec![k(View::V64, r"SOFTWARE\Vendor\Editor")], ..Default::default() };
        let c = |s: &str| a.covering(Path::new(s), None).is_some();
        assert!(c(r"C:\R\Vendor\Editor"), "equal");
        assert!(c(r"C:\R\Vendor"), "a vendor folder holding another product");
        assert!(!c(r"C:\R\Vendor\Editor 1"), "sibling");
        assert!(!c(r"C:\R\Vendor\Editor\sub"), "a product folder inside a folder named after another app stays offered");
        assert!(a.key_holding(&k(View::V64, r"software\vendor\editor")).is_some(), "equal, any case");
        assert!(a.key_holding(&k(View::V64, r"SOFTWARE\Vendor")).is_some(), "a vendor key holding another product");
        assert!(a.key_holding(&k(View::V64, r"SOFTWARE\Vendor\Editor 1")).is_none());
        assert!(a.key_holding(&k(View::V64, r"SOFTWARE\Vendor\Editor\Sub")).is_none());
        assert!(a.key_holding(&k(View::V32, r"SOFTWARE\Vendor\Editor")).is_none(), "the other view is another key");
    }

    #[test]
    fn anchors_reference_rule() {
        let p = PathBuf::from;
        let f = fake();
        let a = Anchors { dirs: vec![p(r"C:\PF\Suite\Plugin"), p(r"C:\PF\Host"), p(r"C:\")], derived_dirs: vec![p(r"C:\PF\Bare")], ..Default::default() };
        let suite = Some(Path::new(r"C:\PF\Suite"));
        let r = |t: &str, own: Option<&Path>| a.referenced_in(&f, t, own).is_some();
        assert!(r(r#""C:\PF\Suite\Plugin\p.exe" /tray"#, suite), "command line into a nested app");
        assert!(r("c:/pf/suite/PLUGIN", suite), "equal, slashes and case");
        assert!(r("C:\\X\nC:\\PF\\Host\\h.dll", suite), "second line of a multi-string");
        assert!(r(r"C:\X;C:\PF\Host", suite), "path list");
        assert!(r(r"C:\PF\Bare\b.exe", suite), "a derived dir of an app without InstallLocation");
        assert!(!r(r"C:\PF\Suite\suite.exe", suite), "our file; a drive root is never an app's folder");
        assert!(!r(r"C:\X\y.exe", None), "a drive-root anchor claims nothing, even without a dir of our own");
        assert!(!r(r"C:\PF\Suite", suite), "our dir, although it holds the plugin");
        assert!(!r(r"C:\PF\Suite\Plugin2\x.exe", suite), "a name prefix is not containment");
        assert!(!r(r"C:\PF\Host\Ext\e.exe", Some(Path::new(r"C:\PF\Host\Ext"))), "a host does not claim its plugin's files");
        assert!(r(r"C:\PF\Suite\Plugin\p.exe", None), "no confirmed dir of our own: fail closed");
        let broad = Anchors { dirs: vec![p(r"C:\Program Files"), p(r"C:\Users")], ..Default::default() };
        assert!(broad.referenced_in(&f, r"C:\Program Files\V\x.exe", None).is_none(), "a protected root is never an app's folder");
        assert!(broad.referenced_in(&f, r"C:\Users\me\x.exe", None).is_none(), "nor an ancestor of one");
    }

    #[test]
    fn tiers_thresholds_and_block_overrides_any_score() {
        assert_eq!(tier(80, false), Tier::Safe);
        assert_eq!(tier(79, false), Tier::Review);
        assert_eq!(tier(40, false), Tier::Review);
        assert_eq!(tier(39, false), Tier::Weak);
        assert_eq!(tier(-5, false), Tier::Weak);
        assert_eq!(tier(200, true), Tier::Blocked);
    }

    #[test]
    fn data_group_never_preselected() {
        assert!(default_selected(Tier::Safe, Group::Shortcuts, false));
        assert!(default_selected(Tier::Safe, Group::Registry, false));
        assert!(!default_selected(Tier::Safe, Group::Data, false));
        assert!(!default_selected(Tier::Review, Group::Shortcuts, false));
        assert!(!default_selected(Tier::Blocked, Group::Registry, false));
        // Anything that looks like user data is never preselected, whatever its score, and a revert never is.
        assert!(!default_selected(Tier::Safe, Group::ProgramFiles, true));
        assert!(!default_selected(Tier::Safe, Group::Shortcuts, true));
        assert!(!default_selected(Tier::Safe, Group::Revert, false));
        // Windows services and scheduled tasks are never preselected, whatever their tier.
        assert!(!default_selected(Tier::Safe, Group::Services, false));
        assert!(!default_selected(Tier::Review, Group::Services, false));
        // So are file-type command shells.
        assert!(!default_selected(Tier::Safe, Group::Handlers, false));
        assert!(!default_selected(Tier::Review, Group::Handlers, false));
        assert!(!default_selected(Tier::Safe, Group::Package, false));
    }

    fn svc(kind: u32) -> Svc {
        Svc { name: "S".into(), kind, image: r"C:\x\a.exe".into(), dll: None, group: None, depends: vec![], marked: false }
    }

    #[test]
    fn service_block_rules() {
        let codes = |s: &Svc, deps: &[&str], prot: Option<&str>| -> Vec<(BlockCode, String)> {
            let d: Vec<String> = deps.iter().map(|d| d.to_string()).collect();
            service_blocks(s, &d, prot.map(str::to_string)).into_iter().map(|b| (b.code, b.detail)).collect()
        };
        assert!(codes(&svc(0x10), &[], None).is_empty(), "a clean own-process service");
        assert!(codes(&svc(0x20), &[], None).is_empty(), "a clean share-process service");
        assert!(codes(&svc(0x110), &[], None).is_empty(), "interactive own-process");
        let drv = codes(&svc(0x01), &[], None);
        assert_eq!((drv[0].0, drv.len()), (BlockCode::Unsupported, 1));
        assert!(drv[0].1.contains("driver"));
        assert_eq!(codes(&svc(0x02), &[], None)[0].0, BlockCode::Unsupported, "a file-system driver");
        assert!(codes(&svc(0x50), &[], None)[0].1.contains("per-user"), "user-own process");
        assert!(codes(&svc(0xD0), &[], None)[0].1.contains("per-user"));
        assert!(codes(&svc(0), &[], None)[0].1.contains("not a service process"), "a missing Type");
        let p = codes(&svc(0x10), &[], Some("its program is in a protected Windows folder (x)"));
        assert_eq!((p[0].0, p.len()), (BlockCode::ProtectedPath, 1));
        let d = codes(&svc(0x10), &["A", "B"], None);
        assert_eq!((d[0].0, d[0].1.as_str()), (BlockCode::SharedWithOtherApp, "other services depend on it: A, B"));
        assert_eq!(codes(&svc(0x01), &["A"], Some("w")).len(), 3, "every rule adds its own block");
    }

    #[test]
    fn task_block_rules() {
        let t = |path: &str, other: u32| Task { path: path.into(), actions: vec![r"C:\x\a.exe".into()], dirs: vec![], other, enabled: true, info: Default::default() };
        assert!(task_blocks(&t(r"\Lab Vendor\Update", 0)).is_empty());
        assert!(task_blocks(&t(r"\Microsoft Office\Update", 0)).is_empty(), "compared by component");
        let w = task_blocks(&t(r"\Microsoft\Windows\X", 0));
        assert_eq!((w[0].code, w.len()), (BlockCode::ProtectedPath, 1));
        let o = task_blocks(&t(r"\Lab\X", 1));
        assert_eq!((o[0].code, o.len()), (BlockCode::Unsupported, 1));
        assert_eq!(task_blocks(&t(r"\MICROSOFT\X", 2)).len(), 2);
    }

    #[test]
    fn names_elsewhere_rule() {
        let roots = [Path::new(r"C:\PF"), Path::new(r"C:\PF86")];
        let own = Path::new(r"C:\PF\App");
        let r = |text: &str, own: &Path| names_elsewhere(text, &roots, own);
        assert!(r(r#""C:\PF\App\a.exe" --run"#, own).is_none(), "inside the own folder");
        assert!(r(r"C:\PF\App", own).is_none(), "the folder itself");
        assert!(r(r#""C:\PF\App\a.exe" --data "C:\PF\App2\x""#, own).unwrap().contains(r"c:\pf\app2\x"), "a sibling folder with the same prefix");
        assert!(r(r"C:\PF86\App\a.exe", own).is_some(), "the x86 root");
        assert!(r(r#""C:\PF\App\a.exe" -d "C:\PF\NVIDIA App\x""#, own).unwrap().ends_with("outside the program's folder"));
        assert!(r(r"C:\ProgramData\V\x.log", own).is_none(), "ProgramData is not a Program Files root");
        assert!(r(r"D:\Tools\x.exe", own).is_none(), "other drives are not checked");
        assert!(r("C:/PF/App/a.exe", own).is_none(), "slashes");
        let file = Path::new(r"C:\PF\App\app.exe");
        assert!(r(r#""C:\PF\App\app.exe" --x"#, file).is_none(), "a file-only pick with the exe itself");
        assert!(r(r"C:\PF\App\app.exe", file).is_none(), "the exe at the end of the text");
        assert!(r(r#""C:\PF\App\app.exe" --cfg "C:\PF\App\app.ini""#, file).is_some(), "a sibling file of a file-only pick");
        assert!(r(r"C:\PF\App\a.exe;C:\PF\Other\b.exe", own).is_some(), "one inside and one outside");
        assert!(r("C:\\PF\\App\\a.exe\nC:\\PF\\Other\\b.dll", own).is_some(), "a second line");
    }

    /// Read-only: the real Windows folders and the owner of real files.
    #[test]
    fn program_protected_rule() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::sandbox(dir.path(), "prot1");
        let var = |n: &str| PathBuf::from(std::env::var(n).unwrap());
        let sys = var("SystemRoot").join(r"System32\cmd.exe");
        assert!(program_protected(&env, &sys).unwrap().contains("protected Windows folder"), "the Windows tree");
        assert!(program_protected(&env, &var("CommonProgramFiles").join(r"x\y.exe")).is_some(), "Common Files, a missing file");
        assert!(program_protected(&env, &var("ProgramData").join(r"Microsoft\Windows Defender\x.exe")).is_some(), "ProgramData\\Microsoft");
        let f = dir.path().join("own.exe");
        std::fs::write(&f, b"x").unwrap();
        assert!(program_protected(&env, &f).is_none(), "an existing file of ours");
        assert!(program_protected(&env, &dir.path().join("missing.exe")).is_none(), "a missing path outside every protected tree");
        assert!(program_protected(&env, Path::new(r"relative\x.exe")).unwrap().contains("not a local absolute path"));
    }

    /// Class A: a program that cannot be looked at is protected (its owner cannot be read), and so is a startup entry's "system" verdict.
    #[test]
    fn a_program_that_cannot_be_looked_at_is_protected() {
        let Some(denied) = crate::paths::denied() else {
            eprintln!("skipped: no denied path");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let env = Env::sandbox(dir.path(), "prot2");
        assert!(program_protected(&env, &denied).unwrap().contains("owner of its program cannot be read"));
        assert!(crate::startup::windows_place(&env, &denied), "an entry that cannot be looked at counts as the system's");
        assert!(!crate::startup::windows_place(&env, &dir.path().join("missing.exe")));
        assert_eq!(canon_if_exists(&denied).file_name(), denied.file_name());
    }

    #[test]
    fn text_refers_to_rule() {
        let d = Path::new(r"C:\PF\Lab Trace");
        let r = |t: &str| text_refers_to(t, d);
        assert!(r(r#""C:\PF\Lab Trace\app.exe" /tray"#), "a command line");
        assert!(r(r"C:\PF\Lab Trace\app.exe /tray"), "an unquoted command line");
        assert!(r(r"C:\X;C:\PF\Lab Trace\bin"), "a list");
        assert!(r("C:\\X\nC:\\PF\\Lab Trace"), "a multi-line string, a bare folder");
        assert!(r("c:/pf/LAB TRACE/app.exe"), "slashes and case");
        assert!(!r(r"C:\PF\Lab Trace2\app.exe"), "a lookalike name prefix");
        assert!(!r(r"C:\PF\Lab Tracer"), "a lookalike bare name");
        assert!(!r(r"C:\old\app.exe"));
        assert!(!r(""));
    }

    #[test]
    fn key_inside_rule() {
        let k = |v: View, s: &str| RegPath::new(Hive::Hklm, v, s);
        let a = Anchors { keys: vec![k(View::V64, r"SOFTWARE\Vendor\Editor"), k(View::V64, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Other")], ..Default::default() };
        let inside = |x: RegPath| a.key_inside(&x).is_some();
        assert!(inside(k(View::V64, r"software\vendor\editor")), "equal, any case");
        assert!(inside(k(View::V64, r"SOFTWARE\Vendor\Editor\Sub\Deep")), "inside");
        assert!(inside(k(View::V64, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Other")), "another app's Uninstall entry");
        assert!(!inside(k(View::V64, r"SOFTWARE\Vendor")), "the parent is not inside (key_holding covers it)");
        assert!(!inside(k(View::V64, r"SOFTWARE\Vendor\Editor 2")), "a sibling");
        assert!(!inside(k(View::V32, r"SOFTWARE\Vendor\Editor")), "the other view is another key");
    }

    #[test]
    fn protected_roots_trees_and_desktop_lnk_exception() {
        let f = fake();
        let r = |s: &str, g: Group| protected_reason(&f, Path::new(s), g);
        // roots: equal or ancestor blocked, inside allowed
        assert!(r(r"C:\Program Files", Group::ProgramFiles).is_some());
        assert!(r(r"C:\Users", Group::Data).is_some());
        assert!(r(r"C:\", Group::Data).is_some());
        assert!(r(r"C:\Program Files\Vendor", Group::ProgramFiles).is_none());
        // other profile root and the temp root
        assert!(r(r"C:\Users\Other", Group::Data).is_some());
        assert!(r(r"C:\Temp", Group::Data).is_some());
        assert!(r(r"C:\Temp\x", Group::Data).is_none());
        // trees: equal, inside and ancestor blocked
        assert!(r(r"C:\Windows\System32\x.dll", Group::ProgramFiles).is_some());
        assert!(r(r"C:\Users\me\Documents\a.doc", Group::Data).is_some());
        assert!(r(r"C:\Users\me\OneDrive\x", Group::Data).is_some());
        assert!(r(r"C:\ProgramData\Microsoft\x", Group::Data).is_some());
        // not local absolute
        assert!(r(r"\\srv\share\x", Group::Data).is_some());
        assert!(r(r"relative\x", Group::Data).is_some());
        // lnk exception: desktop root and Start Menu, only for Shortcuts-group .lnk
        assert!(r(r"C:\Users\me\Desktop\App.lnk", Group::Shortcuts).is_none());
        assert!(r(r"C:\Users\me\Desktop\App.lnk", Group::Data).is_some());
        assert!(r(r"C:\Users\me\Desktop\App.txt", Group::Shortcuts).is_some());
        assert!(r(r"C:\Users\me\Desktop\Sub\App.lnk", Group::Shortcuts).is_some());
        assert!(r(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\V\App.lnk", Group::Shortcuts).is_none());
        // a drive-root install dir is protected
        assert!(r(r"D:\", Group::ProgramFiles).is_some());
    }

    #[test]
    fn revert_shapes() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "shape2");
        let sz = |name: &str, kind: u32| RegVal { name: name.into(), kind, data: vec![] };
        let rev = |k: RegPath, name: &str| Target::RegRevert { key: k, name: name.into(), previous: sz(name, 1) };
        let ok = |t: Target| registry_blocks(&env, &t).is_empty();
        let code = |t: Target| registry_blocks(&env, &t)[0].code;
        let run = &env.run_roots[0];
        assert!(ok(rev(run.clone(), "App")), "a named Run value");
        assert_eq!(code(rev(run.clone(), "")), BlockCode::ProtectedRegistry, "the default value of Run");
        assert_eq!(code(rev(run.child("Sub"), "App")), BlockCode::ProtectedRegistry, "a value in a key below Run");
        let ap = &env.app_paths_roots[0];
        assert!(ok(rev(ap.child("tool.exe"), "")), "the default value of an App Paths child");
        assert_eq!(code(rev(ap.child("tool.exe"), "Path")), BlockCode::ProtectedRegistry, "a named value there");
        assert_eq!(code(rev(ap.child("a").child("b"), "")), BlockCode::ProtectedRegistry, "two levels below App Paths");
        assert_eq!(code(rev(ap.clone(), "")), BlockCode::ProtectedRegistry, "the App Paths root itself");
        let sw = &env.software_roots[0];
        assert!(ok(rev(sw.child("Vendor"), "Mode")), "a value in a vendor key");
        assert!(ok(rev(sw.child("A").child("B").child("C").child("D"), "Mode")), "any depth below a vendor key");
        assert_eq!(code(rev(sw.clone(), "Mode")), BlockCode::ProtectedRegistry, "the Software root itself");
        for reserved in ["Microsoft", "Classes", "Policies", "Wow6432Node", "Clients", "RegisteredApplications"] {
            assert_eq!(code(rev(sw.child(reserved).child("X"), "Mode")), BlockCode::ProtectedRegistry, "{reserved}");
        }
        assert_eq!(code(rev(env.uninstall_roots[0].child("App"), "DisplayName")), BlockCode::ProtectedRegistry, "an Uninstall entry");
        let outside = RegPath::new(Hive::Hkcu, View::V64, format!(r"{}\shape2\Outside\X", crate::env::TEST_KEY_PREFIX));
        assert_eq!(code(rev(outside, "Mode")), BlockCode::ProtectedRegistry, "outside every root");
        let weird = Target::RegRevert { key: run.clone(), name: "App".into(), previous: sz("App", 99) };
        assert_eq!(code(weird), BlockCode::Unverifiable, "an unknown value type");
    }

    /// The one shape of a handler shell (docs/handlers.md: HKLM and HKCU roots), in the sandbox root and in a clone with the real Classes roots.
    /// Blocked shapes keep the code they had before the shape existed: `ProtectedRegistry` on the real roots, `OutsideAllowedZone` in the sandbox.
    #[test]
    fn handler_shapes() {
        let t = tempfile::tempdir().unwrap();
        let sandbox = Env::sandbox(t.path(), "shape3");
        let mut real = sandbox.clone();
        let (hklm, hkcu) = (RegPath::new(Hive::Hklm, View::V64, r"SOFTWARE\Classes"), RegPath::new(Hive::Hkcu, View::V64, r"Software\Classes"));
        real.classes = vec![hklm.clone(), hkcu.clone()];
        real.software_roots = vec![RegPath::new(Hive::Hkcu, View::V64, "Software"), RegPath::new(Hive::Hklm, View::V64, "SOFTWARE"), RegPath::new(Hive::Hklm, View::V32, "SOFTWARE")];
        let key = |k: RegPath| Target::RegKey { key: k };
        let codes = |env: &Env, root: &RegPath, rel: &str| registry_blocks(env, &key(root.child(rel))).iter().map(|b| b.code).collect::<Vec<_>>();
        let revert = |root: &RegPath| Target::RegRevert { key: root.child(r"Foo.Doc\shell"), name: "x".into(), previous: RegVal { name: "x".into(), kind: 1, data: vec![] } };
        for (env, root, blocked) in [(&sandbox, &sandbox.classes[0], BlockCode::OutsideAllowedZone), (&real, &hkcu, BlockCode::ProtectedRegistry), (&real, &hklm, BlockCode::ProtectedRegistry)] {
            for ok in [r"Foo.Doc\shell", r"FOO.doc\SHELL", r"zoommtg\shell", r"Applications\a.exe\shell", r"APPLICATIONS\A.EXE\Shell"] {
                assert!(codes(env, root, ok).is_empty(), "{ok}");
            }
            for bad in [
                r"*\shell",
                r"Directory\shell",
                r"Directory\Background\shell",
                r"Folder\shell",
                r"Drive\shell",
                r"AllFilesystemObjects\shell",
                r"DesktopBackground\shell",
                r"Unknown\shell",
                r".txt\shell",
                r"SystemFileAssociations\.txt\shell",
                r"Applications\shell",
                r"SystemFileAssociations\shell",
                r"CLSID\shell",
                r"Wow6432Node\shell",
                r"Foo.Doc\DefaultIcon", // "Foo.Doc" alone is a shape since protocol and ProgID keys can go whole (`type_shapes`)
                r"Foo.Doc\shell\open",
                r"Foo\Bar\shell",
                r"Applications\a.exe",
            ] {
                // the code is the one the key had before the shape existed
                assert_eq!(codes(env, root, bad).first(), Some(&blocked), "{bad}");
            }
            // an empty component, the Classes root itself
            let empty = RegPath::new(root.hive, root.view, format!(r"{}\\shell", root.path));
            assert!(!registry_blocks(env, &key(empty.clone())).is_empty());
            assert!(handler_base(env, &empty).is_none());
            assert!(!registry_blocks(env, &key(root.clone())).is_empty());
            assert!(handler_base(env, root).is_none());
            // values and reverts under a shell stay blocked
            assert!(!registry_blocks(env, &Target::RegValue { key: root.child(r"Foo.Doc\shell"), name: "x".into() }).is_empty());
            assert_eq!(registry_blocks(env, &revert(root))[0].code, BlockCode::ProtectedRegistry);
        }
        // exact codes on both root kinds: a key that is no shape keeps what it had
        assert_eq!(codes(&real, &hkcu, r"Foo.Doc\shell\open")[0], BlockCode::ProtectedRegistry);
        assert_eq!(codes(&real, &hkcu, r"Foo.Doc\DefaultIcon")[0], BlockCode::ProtectedRegistry);
        assert_eq!(codes(&real, &hkcu, r"Directory\shell")[0], BlockCode::ProtectedRegistry);
        assert_eq!(codes(&sandbox, &sandbox.classes[0], r"Directory\shell")[0], BlockCode::OutsideAllowedZone);
        assert_eq!(codes(&sandbox, &sandbox.classes[0], r".txt\shell")[0], BlockCode::OutsideAllowedZone);
        // HKLM shells are a shape too (variant F); the 32-bit views, the WOW6432Node copy and HKU are not
        assert!(codes(&real, &hklm, r"Foo.Doc\shell").is_empty());
        assert_eq!(handler_base(&real, &hklm.child(r"Applications\a.exe\shell")), Some((0, r"applications\a.exe".to_string())));
        assert_eq!(handler_base(&real, &hklm.child(r"Foo.Doc\shell")), Some((0, "foo.doc".to_string())));
        for wow in [RegPath::new(Hive::Hklm, View::V32, r"SOFTWARE\Classes\Foo.Doc\shell"), RegPath::new(Hive::Hklm, View::V64, r"SOFTWARE\WOW6432Node\Classes\Foo.Doc\shell"), RegPath::new(Hive::Hklm, View::V32, r"SOFTWARE\WOW6432Node\Classes\Foo.Doc\shell")] {
            assert!(handler_base(&real, &wow).is_none(), "{}", wow.display());
            assert_eq!(registry_blocks(&real, &key(wow.clone()))[0].code, BlockCode::ProtectedRegistry, "{}", wow.display());
        }
        let hku = RegPath::new(Hive::Hku, View::V64, r"S-1-5-21-1_Classes\Foo.Doc\shell");
        assert!(handler_base(&real, &hku).is_none());
        assert!(!registry_blocks(&real, &key(hku)).is_empty());
        let v32 = RegPath::new(Hive::Hklm, View::V32, r"SOFTWARE\Classes\Foo.Doc\shell");
        assert_eq!(registry_blocks(&real, &key(v32.clone()))[0].code, BlockCode::ProtectedRegistry);
        assert!(handler_base(&real, &v32).is_none());
        assert!(handler_base(&real, &RegPath::new(Hive::Hkcu, View::V32, r"Software\Classes\Foo.Doc\shell")).is_none(), "the other view is no shape");
        assert_eq!(handler_base(&real, &hkcu.child(r"Applications\a.exe\shell")), Some((1, r"applications\a.exe".to_string())));
        assert_eq!(handler_base(&sandbox, &sandbox.classes[0].child(r"Foo.Doc\shell")), Some((0, "foo.doc".to_string())));
        let shell = |p: &str| handler_shell(&real, &hkcu.child(p)).map(|k| k.path);
        assert_eq!(shell(r"Foo.Doc\shell\open\command"), Some(r"Software\Classes\Foo.Doc\shell".to_string()));
        assert_eq!(shell(r"Applications\a.exe\shell\edit\command"), Some(r"Software\Classes\Applications\a.exe\shell".to_string()));
        assert_eq!(shell(r"CLSID\{1}\LocalServer32"), None);
        assert_eq!(shell(r"Foo.Doc\shell\open\Command\x"), None);
        assert_eq!(shell(r"Directory\Background\shell\x\command"), None);
        assert_eq!(shell(r"Directory\shell\x\command"), None);
        assert_eq!(shell(r"Foo.Doc\shell\command"), None, "no verb: the shell would be Foo.Doc");
        let hklm_shell = |p: &str| handler_shell(&real, &hklm.child(p)).map(|k| k.path);
        assert_eq!(hklm_shell(r"Foo.Doc\shell\open\command"), Some(r"SOFTWARE\Classes\Foo.Doc\shell".to_string()));
        assert_eq!(hklm_shell(r"Directory\shell\x\command"), None);
    }

    #[test]
    fn type_shapes() {
        let t = tempfile::tempdir().unwrap();
        let sandbox = Env::sandbox(t.path(), "shape2");
        let real = Env::system().unwrap();
        let hkcu = &real.classes[1];
        let hklm = &real.classes[0];
        for root in [hkcu, hklm, &sandbox.classes[0]] {
            let env = if std::ptr::eq(root, &sandbox.classes[0]) { &sandbox } else { &real };
            for ok in ["termius", "ZoomMail.mailto", "LabTrail.File", "ssh"] {
                assert_eq!(type_base(env, &root.child(ok)).map(|b| b.1), Some(ok.to_lowercase()), "{ok}");
                assert!(registry_blocks(env, &Target::RegKey { key: root.child(ok) }).is_empty(), "{ok}");
            }
            for bad in [".exe", "clsid", "*", "Directory", "Applications", r"Applications\x", "Wow6432Node", "SystemFileAssociations", "Unknown"] {
                assert!(type_base(env, &root.child(bad)).is_none(), "{bad}");
                assert!(!registry_blocks(env, &Target::RegKey { key: root.child(bad) }).is_empty(), "{bad}");
            }
            assert!(type_base(env, &root.child(r"termius\shell")).is_none(), "the shell below it is the handler shape");
            let empty = RegPath::new(root.hive, root.view, format!(r"{}\\", root.path));
            assert!(type_base(env, &empty).is_none());
            assert!(type_base(env, root).is_none());
        }
        assert!(type_base(&real, &RegPath::new(Hive::Hklm, View::V32, r"SOFTWARE\Classes\termius")).is_none(), "the 32-bit view is no shape");
        assert!(type_base(&real, &RegPath::new(Hive::Hklm, View::V64, r"SOFTWARE\WOW6432Node\Classes\termius")).is_none());
        assert!(type_base(&real, &RegPath::new(Hive::Hku, View::V64, r"S-1-5-21-1_Classes\termius")).is_none());
        assert_eq!(ext_base(&real, &hkcu.child(".labtrail")).map(|b| b.1), Some(".labtrail".to_string()));
        for bad in [".exe", ".LNK", ".", ".a.b", "labtrail", r".labtrail\OpenWithProgids"] {
            assert!(ext_base(&real, &hkcu.child(bad)).is_none(), "{bad}");
        }
    }

    #[test]
    fn system_scheme_table() {
        for s in ["http", "HTTPS", "mailto", "ms-settings", "MS-Lab", "microsoft-edge", "search-ms", "sip"] {
            assert!(system_scheme(s), "{s}");
        }
        for s in ["termius", "ssh", "labtrail", "zoommtg", "msx", "mscom"] {
            assert!(!system_scheme(s), "{s}");
        }
    }

    #[test]
    fn registry_shapes() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "shape1");
        let u = &env.uninstall_roots[0];
        let key = |k: RegPath| Target::RegKey { key: k };
        assert!(registry_blocks(&env, &key(u.child("App"))).is_empty());
        assert!(registry_blocks(&env, &key(u.child("app"))).is_empty());
        assert_eq!(registry_blocks(&env, &key(u.clone()))[0].code, BlockCode::ProtectedRegistry);
        assert_eq!(registry_blocks(&env, &key(u.child("A").child("B")))[0].code, BlockCode::ProtectedRegistry);
        // wrong view for the same path is a different root
        let mut wrong = u.child("App");
        wrong.view = View::V32;
        assert!(!registry_blocks(&env, &key(wrong)).is_empty());
        let s = &env.software_roots[0];
        assert!(registry_blocks(&env, &key(s.child("Vendor").child("Prod"))).is_empty());
        assert!(registry_blocks(&env, &key(s.child("Vendor"))).is_empty());
        assert!(!registry_blocks(&env, &key(s.child("Vendor").child("Prod").child("Deep"))).is_empty());
        assert!(!registry_blocks(&env, &key(s.child("Microsoft").child("X"))).is_empty());
        assert!(!registry_blocks(&env, &key(s.clone())).is_empty());
        let run = &env.run_roots[0];
        let val = |k: RegPath, n: &str| Target::RegValue { key: k, name: n.into() };
        assert!(registry_blocks(&env, &val(run.clone(), "App")).is_empty());
        assert!(!registry_blocks(&env, &key(run.clone())).is_empty(), "a whole Run key is never removed");
        assert!(!registry_blocks(&env, &val(run.clone(), "")).is_empty());
        assert!(!registry_blocks(&env, &val(u.child("App"), "X")).is_empty());
        let outside = RegPath::new(Hive::Hkcu, View::V64, format!(r"{}\{}\Outside\X", crate::env::TEST_KEY_PREFIX, "shape1"));
        assert_eq!(registry_blocks(&env, &key(outside))[0].code, BlockCode::OutsideAllowedZone);
    }

    #[test]
    fn ms_products_lowercase_unique() {
        let mut seen = std::collections::HashSet::new();
        for p in MS_PRODUCTS {
            assert!(seen.insert(p.key.to_lowercase()), "{}", p.key);
            assert!(!p.owners.is_empty(), "{}", p.key);
            assert_eq!(ms_product(&p.key.to_uppercase()).map(|x| x.key), Some(p.key));
        }
        assert!(ms_product("Speech").is_none());
    }

    #[test]
    fn ms_key_rule_table() {
        let code = |r: Option<Block>| r.map(|b| b.code);
        let ok = |h, src, forced, pkg, ms, own, blocker| code(ms_key_rule(h, src, forced, pkg, ms, own, blocker));
        assert_eq!(ok(Hive::Hkcu, false, false, false, true, true, None), None);
        assert_eq!(ok(Hive::Hklm, true, false, false, true, true, None), None);
        assert_eq!(ok(Hive::Hklm, false, false, false, true, true, None), Some(BlockCode::OutsideAllowedZone));
        assert_eq!(ok(Hive::Hkcu, false, true, false, true, true, None), Some(BlockCode::ProtectedRegistry), "forced");
        assert_eq!(ok(Hive::Hkcu, false, false, true, true, true, None), Some(BlockCode::ProtectedRegistry), "package");
        assert_eq!(ok(Hive::Hkcu, false, false, false, false, true, None), Some(BlockCode::ProtectedRegistry), "not Microsoft");
        assert_eq!(ok(Hive::Hkcu, false, false, false, true, false, None), Some(BlockCode::ProtectedRegistry), "another product's key");
        assert_eq!(ok(Hive::Hkcu, false, false, false, true, true, Some("MSTeams_8wekyb3d8bbwe")), Some(BlockCode::SharedWithOtherApp));
    }
}
