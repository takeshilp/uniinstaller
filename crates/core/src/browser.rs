//! Browser extensions (roadmap 3d, docs/browser-extensions.md): the registry places browsers read extensions from (external-extension keys, Firefox
//! sideload values, native messaging host keys, force-install policy values), what a removed program left there, and the manager's read of them.
//!
//! Part 1 (leftovers) never reads a browser profile: a key is tied to a removed program by a path into its folder or by an extension id its own host
//! manifests named before the uninstaller ran. Unblocked extension keys follow the ordinary review rule. Policy and managed
//! entries are reports only. Native messaging hosts go with the program's other registry entries.
//!
//! Reading is plain and never writes. The destructive calls are the ordinary registry deletes of `ops`, which refuse a real system in a debug build.
//
// The known limits of the module (the list is in docs/shortcuts-scan.md, "Browser extensions"; the ones tied to one line sit at that line):
// shortcut: Brave, Vivaldi, Opera, Yandex and Mozilla roots are listed from memory (`verified` false), not measured; upgrade: measure the DLL strings or a test key on each.
// shortcut: forks outside the table are found only by the `StartMenuInternet` probe layouts (`User Data`, `..\Data`, `..\profile`); upgrade: more layouts when one shows up.
// shortcut: policy roots are read in the 64-bit view only; upgrade: the 32-bit Policies view if a program writes there.
// shortcut: a host whose manifest lies outside the program's folder is offered only when its exe lies inside; the manifest file itself is not offered; upgrade: offer it with the key.
// shortcut: `ExtensionSettings`, `policies.json` and `ExtensionInstallAllowlist` are not parsed. Add read-only associations when their formats are measured.
// shortcut: read at most 5,000 names per registry root. Refuse manager changes on overflow. Revisit with large profile measurements.
// shortcut: extension keys written before this release have no id tie (no `Operation.ext_ids`), only a path tie; upgrade: none (the trace or the path ties them).
// shortcut: the extension's own data (`Local Extension Settings`) is not backed up; restore brings back the registry entry only; upgrade: none (the browser owns it).
// shortcut: manifests are read at most 64 KB, a profile file at most 16 MiB, Registry.pol at most 4 MB and 64 files; a bigger one is unread, never "no extensions".
// shortcut: HKCU keys do not feed the id capture in an elevated or protected-store operation (a user could tie a foreign key); upgrade: none (fail closed).
// shortcut: every `problem` call reads the host manifests and extension keys again (about 25 manifests); upgrade: cache them per scan if it ever shows.
use crate::env::Env;
use crate::expand::expand_system;
use crate::model::*;
use crate::paths::{self, CapErr, is_inside, is_local_abs, same_or_inside};
use crate::registry;
use crate::scan::Ctx;
use serde::Deserialize;

pub mod list;
mod xpi;
pub use list::*;
pub mod open;
pub use open::*;
use std::path::{Path, PathBuf};
use winreg::enums::*;

/// The id prefix of the synthetic app of the manager's delete operation (`browser:<ms>`).
pub const MANAGER_ID: &str = "browser:";
/// At most this many ids are stored with an operation.
pub const MAX_IDS: usize = 100;
/// Error codes of the manager (`ops::begin_browser`, the Tauri commands, the helper): the page maps them to Russian texts.
pub const BROWSER_CHANGED: &str = "BROWSER_CHANGED";
pub const BROWSER_LOST: &str = "BROWSER_LOST";
pub const BROWSER_REFUSED: &str = "BROWSER_REFUSED";
pub const BROWSER_SCOPE: &str = "BROWSER_SCOPE";
pub const BROWSER_ELEVATED: &str = "BROWSER_ELEVATED";
/// A host manifest bigger than this is not read.
const MAX_MANIFEST: u64 = 64 * 1024;
/// A Registry.pol bigger than this is `Unverifiable`, and at most this many are read.
const MAX_POL: u64 = 4 * 1024 * 1024;
const MAX_POLS: usize = 64;
/// The most keys or values read from one root.
const MAX_ENTRIES: usize = 5_000;
/// The text of a block that says the key is no longer tied to the program; a traced install's evidence lifts it (`untie`).
pub const UNTIED: &str = "no longer tied to the program";

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Validators
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// A Chromium extension id: 32 characters `a` to `p`.
pub fn valid_chromium_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// A Firefox extension id (an address or a GUID in braces): 1 to 80 of `A-Za-z0-9._@{}+-`.
pub fn valid_firefox_id(s: &str) -> bool {
    (1..=80).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._@{}+-".contains(&b))
}

/// An extension id of either browser family.
pub fn valid_ext_id(s: &str) -> bool {
    valid_chromium_id(s) || valid_firefox_id(s)
}

/// A native messaging host name: 1 to 128 of `a-z0-9_.`, no leading, trailing or doubled dot (Chromium's own rule).
pub fn valid_host_name(s: &str) -> bool {
    (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.') && !s.starts_with('.') && !s.ends_with('.') && !s.contains("..")
}

/// A Chromium profile folder name: 1 to 64 of `A-Za-z0-9 _.-`, no leading `-` (it could become a command-line switch), not `.` or `..`, no trailing
/// space or dot.
pub fn valid_profile_dir(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b" _.-".contains(&b))
        && !s.starts_with('-')
        && !s.starts_with('.')
        && !s.ends_with([' ', '.'])
}

/// The name of a forcelist value: a decimal number of 1 to 4 digits.
pub fn valid_list_name(s: &str) -> bool {
    (1..=4).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Places
// ---------------------------------------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootKind {
    /// `<root>\<chromium id>`: a key per external extension (`path` or `update_url`).
    Ext,
    /// `<root>\<host name>`: a key per native messaging host (its default value is the manifest path).
    Host,
    /// `Mozilla\Firefox\Extensions`: a value per extension (the id), its data a path.
    Moz,
    /// A forcelist: numbered values.
    Policy,
}

/// Which hive and view a root lives in. HKCU is read once: its `Software` key is one key in both views (measured).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Hkcu,
    Hklm64,
    Hklm32,
}

/// One registry root browsers read.
#[derive(Debug, Clone)]
pub struct Root {
    pub kind: RootKind,
    pub slot: Slot,
    /// Where it lives (a stand-in under the sandbox's test key in a sandbox).
    pub key: RegPath,
    /// The path as Windows and a Group Policy file spell it (`Software\Google\Chrome\Extensions`), whatever the sandbox does.
    pub logical: String,
    /// The browser keys (`BROWSERS`) known to read this root. Empty for `Chromium\Extensions`: no reader was measured.
    pub readers: &'static [&'static str],
    /// The readers were measured (strings of the browsers' DLLs); false means "from memory".
    pub verified: bool,
    /// Rights classification for routing. Policies remain read-only at any level.
    pub needs_admin: bool,
    /// HKLM: machine-wide text is expanded in the system environment.
    pub machine: bool,
    /// A Firefox root (its ids are Firefox ids, its policy list holds paths or addresses).
    pub firefox: bool,
}

impl Root {
    pub fn scope(&self) -> Scope {
        if self.needs_admin { Scope::Machine } else { Scope::User }
    }
}

struct Row {
    kind: RootKind,
    /// The path below `Software` (below `Software\Policies` for a policy root), the root's own leaf included.
    path: &'static str,
    readers: &'static [&'static str],
    verified: bool,
    firefox: bool,
}

const fn row(kind: RootKind, path: &'static str, readers: &'static [&'static str], verified: bool) -> Row {
    Row { kind, path, readers, verified, firefox: false }
}

const fn frow(kind: RootKind, path: &'static str, readers: &'static [&'static str], verified: bool) -> Row {
    Row { kind, path, readers, verified, firefox: true }
}

/// The roots. Readers of the `verified` rows were measured in the DLLs of Chrome 156, Edge 158, portable Chromium and Helium (docs/browser-extensions.md).
const ROWS: &[Row] = &[
    row(RootKind::Ext, r"Google\Chrome\Extensions", &["chrome", "chromium", "helium"], true),
    row(RootKind::Ext, r"Chromium\Extensions", &[], true),
    row(RootKind::Ext, r"Microsoft\Edge\Extensions", &["edge"], false),
    row(RootKind::Ext, r"BraveSoftware\Brave-Browser\Extensions", &["brave"], false),
    row(RootKind::Ext, r"Vivaldi\Extensions", &["vivaldi"], false),
    row(RootKind::Ext, r"Yandex\YandexBrowser\Extensions", &["yandex"], false),
    row(RootKind::Host, r"Google\Chrome\NativeMessagingHosts", &["chrome", "edge", "chromium", "helium"], true),
    row(RootKind::Host, r"Chromium\NativeMessagingHosts", &["edge", "chromium", "helium"], true),
    row(RootKind::Host, r"Microsoft\Edge\NativeMessagingHosts", &["edge"], true),
    row(RootKind::Host, r"BraveSoftware\Brave-Browser\NativeMessagingHosts", &["brave"], false),
    row(RootKind::Host, r"Vivaldi\NativeMessagingHosts", &["vivaldi"], false),
    row(RootKind::Host, r"Yandex\YandexBrowser\NativeMessagingHosts", &["yandex"], false),
    frow(RootKind::Host, r"Mozilla\NativeMessagingHosts", &["firefox"], false),
    frow(RootKind::Moz, r"Mozilla\Firefox\Extensions", &["firefox"], false),
    row(RootKind::Policy, r"Google\Chrome\ExtensionInstallForcelist", &["chrome", "chromium", "helium"], false),
    row(RootKind::Policy, r"Microsoft\Edge\ExtensionInstallForcelist", &["edge"], false),
    row(RootKind::Policy, r"BraveSoftware\Brave\ExtensionInstallForcelist", &["brave"], false),
    frow(RootKind::Policy, r"Mozilla\Firefox\Extensions\Install", &["firefox"], false),
];

/// A browser the manager knows. `data` are the places of its profile folder: a known-folder name and a path below it.
#[derive(Debug, Clone, Copy)]
pub struct BrowserDef {
    pub key: &'static str,
    pub name: &'static str,
    pub chromium: bool,
    pub exe: &'static str,
    /// The page scheme of its extension page (`chrome://`), or `about:` for Firefox.
    pub scheme: &'static str,
    pub data: &'static [(&'static str, &'static str)],
    pub verified: bool,
}

pub const BROWSERS: &[BrowserDef] = &[
    BrowserDef { key: "chrome", name: "Google Chrome", chromium: true, exe: "chrome.exe", scheme: "chrome://", data: &[("LocalAppData", r"Google\Chrome\User Data")], verified: true },
    BrowserDef { key: "edge", name: "Microsoft Edge", chromium: true, exe: "msedge.exe", scheme: "edge://", data: &[("LocalAppData", r"Microsoft\Edge\User Data")], verified: true },
    BrowserDef { key: "chromium", name: "Chromium", chromium: true, exe: "chrome.exe", scheme: "chrome://", data: &[("LocalAppData", r"Chromium\User Data")], verified: false },
    BrowserDef { key: "brave", name: "Brave", chromium: true, exe: "brave.exe", scheme: "brave://", data: &[("LocalAppData", r"BraveSoftware\Brave-Browser\User Data")], verified: false },
    BrowserDef { key: "vivaldi", name: "Vivaldi", chromium: true, exe: "vivaldi.exe", scheme: "vivaldi://", data: &[("LocalAppData", r"Vivaldi\User Data")], verified: false },
    BrowserDef { key: "yandex", name: "Yandex Browser", chromium: true, exe: "browser.exe", scheme: "browser://", data: &[("LocalAppData", r"Yandex\YandexBrowser\User Data")], verified: false },
    BrowserDef { key: "opera", name: "Opera", chromium: true, exe: "opera.exe", scheme: "opera://", data: &[("RoamingAppData", r"Opera Software\Opera Stable")], verified: false },
    BrowserDef { key: "firefox", name: "Mozilla Firefox", chromium: false, exe: "firefox.exe", scheme: "about:", data: &[("RoamingAppData", r"Mozilla\Firefox")], verified: false },
];

/// Where Group Policy keeps its `Registry.pol` files: `<dir>\Machine`, `<dir>\User`, and `<users>\<SID>\User`.
#[derive(Debug, Clone)]
pub struct GpPlaces {
    pub dir: PathBuf,
    pub users: PathBuf,
}

/// The facts that say a machine is managed by an organisation (`managed`).
#[derive(Debug, Clone)]
pub struct ManagedPlaces {
    /// The sandbox's stand-in for the domain join: the value `Domain` of this key. `None` on the real system, where `NetGetJoinInformation` is asked.
    pub domain: Option<RegPath>,
    /// `...\CloudDomainJoin\JoinInfo`: a subkey per Entra join.
    pub aad: RegPath,
    /// `...\Enrollments`: a subkey per enrolment, with `ProviderID`, `UPN` and `DiscoveryServiceFullURL`.
    pub enrollments: RegPath,
    /// `...\Group Policy\History`: a key per client-side extension, a key per applied policy below it with `DSPath`.
    pub gpo_history: RegPath,
    /// A cloud management enrolment token: (key, value name).
    pub tokens: Vec<(RegPath, &'static str)>,
}

/// Everything the browser module reads and writes outside the profiles (docs/browser-extensions.md, "Places").
#[derive(Debug, Clone)]
pub struct BrowserPlaces {
    pub roots: Vec<Root>,
    pub gp: GpPlaces,
    pub managed: ManagedPlaces,
    /// `...\Clients\StartMenuInternet`: a key per registered browser, its `shell\open\command` the command line.
    pub internet: Vec<RegPath>,
    /// The sandbox's stand-in for "this browser is running": a value per browser key (`chrome`). `None` on the real system, where processes are listed.
    pub running_fake: Option<RegPath>,
    /// In a sandbox (and in a debug build) the manager writes "would launch" here instead of starting a browser.
    pub launched: Option<PathBuf>,
}

fn slots(kind: RootKind) -> &'static [Slot] {
    match kind {
        RootKind::Policy => &[Slot::Hkcu, Slot::Hklm64],
        _ => &[Slot::Hkcu, Slot::Hklm64, Slot::Hklm32],
    }
}

fn build_roots(key_of: &dyn Fn(Slot, &Row) -> RegPath) -> Vec<Root> {
    let mut out = Vec::new();
    for r in ROWS {
        for &slot in slots(r.kind) {
            let logical = if r.kind == RootKind::Policy { format!(r"Software\Policies\{}", r.path) } else { format!(r"Software\{}", r.path) };
            out.push(Root {
                kind: r.kind,
                slot,
                key: key_of(slot, r),
                logical,
                readers: r.readers,
                verified: r.verified,
                needs_admin: slot != Slot::Hkcu || r.kind == RootKind::Policy,
                machine: slot != Slot::Hkcu,
                firefox: r.firefox,
            });
        }
    }
    out
}

/// The real places. Policies live below `Software\Policies`, the others below `Software` (`SOFTWARE` in HKLM).
pub fn real_places(folders: &crate::env::Folders) -> BrowserPlaces {
    use Hive::*;
    use View::*;
    let key_of = |slot: Slot, r: &Row| {
        let sub = if r.kind == RootKind::Policy { format!(r"Policies\{}", r.path) } else { r.path.to_string() };
        match slot {
            Slot::Hkcu => RegPath::new(Hkcu, V64, format!(r"Software\{sub}")),
            Slot::Hklm64 => RegPath::new(Hklm, V64, format!(r"SOFTWARE\{sub}")),
            Slot::Hklm32 => RegPath::new(Hklm, V32, format!(r"SOFTWARE\{sub}")),
        }
    };
    let h = |p: &str| RegPath::new(Hklm, V64, p);
    let sys = folders.system_dir.clone();
    BrowserPlaces {
        roots: build_roots(&key_of),
        gp: GpPlaces { dir: sys.join("GroupPolicy"), users: sys.join("GroupPolicyUsers") },
        managed: ManagedPlaces {
            domain: None,
            aad: h(r"SYSTEM\CurrentControlSet\Control\CloudDomainJoin\JoinInfo"),
            enrollments: h(r"SOFTWARE\Microsoft\Enrollments"),
            gpo_history: h(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Group Policy\History"),
            tokens: vec![
                (h(r"SOFTWARE\Policies\Google\Chrome"), "CloudManagementEnrollmentToken"),
                (h(r"SOFTWARE\Policies\Microsoft\Edge"), "EdgeManagementEnrollmentToken"),
            ],
        },
        internet: vec![h(r"SOFTWARE\Clients\StartMenuInternet"), RegPath::new(Hkcu, V64, r"Software\Clients\StartMenuInternet")],
        running_fake: None,
        launched: None,
    }
}

/// The sandbox's stand-ins under `HKCU\Software\uniinstaller-tests\<tag>\Browser`: a subtree per slot that mirrors the real layout, the management facts,
/// the `StartMenuInternet` keys, and fixture folders under `<root>\browser` and `<root>\gp`. The machine places keep `needs_admin`.
pub fn sandbox_places(k: &dyn Fn(&str, View) -> RegPath, root: &Path) -> BrowserPlaces {
    use View::*;
    let key_of = |slot: Slot, r: &Row| {
        let sub = if r.kind == RootKind::Policy { format!(r"Policies\{}", r.path) } else { r.path.to_string() };
        match slot {
            Slot::Hkcu => k(&format!(r"Browser\hkcu\{sub}"), V64),
            Slot::Hklm64 => k(&format!(r"Browser\hklm64\{sub}"), V64),
            Slot::Hklm32 => k(&format!(r"Browser\hklm32\{sub}"), V32),
        }
    };
    BrowserPlaces {
        roots: build_roots(&key_of),
        gp: GpPlaces { dir: root.join(r"gp\GroupPolicy"), users: root.join(r"gp\GroupPolicyUsers") },
        managed: ManagedPlaces {
            domain: Some(k(r"Browser\Managed", V64)),
            aad: k(r"Browser\Managed\Aad", V64),
            enrollments: k(r"Browser\Managed\Enrollments", V64),
            gpo_history: k(r"Browser\Managed\GpoHistory", V64),
            tokens: vec![(k(r"Browser\Managed\Tokens", V64), "CloudManagementEnrollmentToken"), (k(r"Browser\Managed\Tokens", V64), "EdgeManagementEnrollmentToken")],
        },
        internet: vec![k(r"Browser\Internet\hklm", V64), k(r"Browser\Internet\hkcu", V64)],
        running_fake: Some(k(r"Browser\Running", V64)),
        launched: Some(root.join(r"browser\launched.txt")),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// What the product may touch in a browser root, at the exact depth only (docs/safety.md): the roots are indexes into `env.browsers.roots`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// `<ext root>\<chromium id>`
    Ext { root: usize, id: String },
    /// `<host root>\<name>`
    Host { root: usize, name: String },
    /// A named value of `Mozilla\Firefox\Extensions`
    Moz { root: usize, id: String },
    /// A decimal-named value directly in a policy root
    Force { root: usize, name: String },
}

impl Shape {
    pub fn root(&self) -> usize {
        match self {
            Shape::Ext { root, .. } | Shape::Host { root, .. } | Shape::Moz { root, .. } | Shape::Force { root, .. } => *root,
        }
    }

    /// Hosts go with the program's registry entries. Extensions and policies have separate groups.
    pub fn group(&self) -> Group {
        match self {
            Shape::Host { .. } => Group::Registry,
            Shape::Ext { .. } | Shape::Moz { .. } => Group::Browser,
            Shape::Force { .. } => Group::Policies,
        }
    }

    /// The extension id the entry stands for, when it has one.
    pub fn id(&self) -> Option<&str> {
        match self {
            Shape::Ext { id, .. } | Shape::Moz { id, .. } => Some(id),
            _ => None,
        }
    }
}

/// A policy may also be reached through an old plan, a traced value revert or a parent key.
/// Protect the whole browser policy branch, including sibling settings that we do not parse.
/// The two views of Policies are shared. Do not rely on the candidate group or a valid list number.
pub(crate) fn touches_policy(env: &Env, target: &Target) -> bool {
    let (key, tree) = match target {
        Target::RegKey { key } => (key, true),
        Target::RegValue { key, .. } | Target::RegRevert { key, .. } => (key, false),
        _ => return false,
    };
    let mut parts = key.path.split('\\').filter(|s| !s.is_empty()).peekable();
    if parts.peek().is_none() {
        return tree;
    }
    let path = parts.collect::<Vec<_>>().join("\\").to_lowercase();
    let under = |child: &str, parent: &str| child == parent || child.strip_prefix(parent).is_some_and(|p| p.starts_with('\\'));
    env.browsers.roots.iter().filter(|r| r.kind == RootKind::Policy && r.key.hive == key.hive).any(|r| {
        let root = r.key.path.to_lowercase();
        let suffix = if r.firefox { r"\extensions\install" } else { r"\extensioninstallforcelist" };
        let branch = root.strip_suffix(suffix).unwrap_or(&root);
        under(&path, branch) || tree && under(branch, &path)
    })
}

/// The shape of a registry target, if it is one. Policy values are recognised for reporting only.
pub fn shape_of(env: &Env, t: &Target) -> Option<Shape> {
    let roots = &env.browsers.roots;
    match t {
        Target::RegKey { key } => roots.iter().enumerate().find_map(|(i, r)| {
            let c = key.below(&r.key)?;
            let [name] = c.as_slice() else { return None };
            match r.kind {
                RootKind::Ext if valid_chromium_id(name) => Some(Shape::Ext { root: i, id: name.clone() }),
                RootKind::Host if valid_host_name(name) => Some(Shape::Host { root: i, name: name.clone() }),
                _ => None,
            }
        }),
        Target::RegValue { key, name } => roots.iter().enumerate().find_map(|(i, r)| {
            if !key.same(&r.key) {
                return None;
            }
            match r.kind {
                RootKind::Moz if valid_firefox_id(name) => Some(Shape::Moz { root: i, id: name.clone() }),
                RootKind::Policy if valid_list_name(name) => Some(Shape::Force { root: i, name: name.clone() }),
                _ => None,
            }
        }),
        _ => None,
    }
}

/// Whether the context is the manager's delete operation (no tie to a removed program, claims are warnings).
pub fn is_manager(ctx: &Ctx) -> bool {
    ctx.app.id.starts_with(MANAGER_ID)
}

/// `blocks` without the "no longer tied" block when the candidate's evidence says a traced install created it.
pub fn untie(blocks: Vec<Block>, evidence: &[Evidence]) -> Vec<Block> {
    if evidence.iter().any(|e| e.code == EvidenceCode::TraceCreated) {
        blocks.into_iter().filter(|b| b.detail != UNTIED).collect()
    } else {
        blocks
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Parsers
// ---------------------------------------------------------------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct RawManifest {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    allowed_origins: Vec<String>,
    #[serde(default)]
    allowed_extensions: Vec<String>,
}

/// What a native messaging host manifest says that matters here: the program and the extensions allowed to call it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostManifest {
    pub path: Option<String>,
    /// Valid ids only, at most `MAX_IDS`: Chromium ids from `chrome-extension://<id>/`, Firefox ids from `allowed_extensions`.
    pub ids: Vec<String>,
}

/// A host manifest, parsed with typed fields only (unknown fields are skipped, no value tree). `None` when it does not parse.
pub fn parse_manifest(bytes: &[u8]) -> Option<HostManifest> {
    manifest_sources(bytes).map(|(all, _, _)| all)
}

fn manifest_sources(bytes: &[u8]) -> Option<(HostManifest, Vec<String>, Vec<String>)> {
    let m: RawManifest = serde_json::from_slice(bytes).ok()?;
    let mut ids: Vec<String> = Vec::new();
    for o in &m.allowed_origins {
        if let Some(id) = o.strip_prefix("chrome-extension://").map(|r| r.trim_end_matches('/')).filter(|id| valid_chromium_id(id))
            && ids.len() < MAX_IDS && !ids.iter().any(|x| x == id)
        {
            ids.push(id.to_string());
        }
    }
    let chromium = ids.clone();
    let mut firefox = Vec::new();
    for e in m.allowed_extensions.into_iter().filter(|e| valid_firefox_id(e)) {
        if ids.len() < MAX_IDS && !ids.contains(&e) {
            ids.push(e.clone());
        }
        if firefox.len() < MAX_IDS && !firefox.contains(&e) {
            firefox.push(e);
        }
    }
    Some((HostManifest { path: m.path, ids }, chromium, firefox))
}

/// The manifest file at `p`, read capped and parsed; `None` when it is missing, a link, too big or not a manifest.
pub fn read_manifest(p: &Path) -> Option<HostManifest> {
    parse_manifest(&paths::read_capped(p, MAX_MANIFEST).ok()?)
}

/// The program a manifest names: absolute, or relative to the manifest's folder. A path with `..` is not resolved (no tie).
pub fn manifest_exe(manifest: &Path, m: &HostManifest) -> Option<PathBuf> {
    let p = Path::new(m.path.as_deref()?);
    if p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return None;
    }
    let full = if is_local_abs(p) { p.to_path_buf() } else { manifest.parent()?.join(p) };
    is_local_abs(&full).then_some(full)
}

/// A forcelist value: `<id>` or `<id>;<update url>`. `None` when the id is not a Chromium id.
pub fn parse_force(text: &str) -> Option<(String, Option<String>)> {
    let (id, url) = match text.split_once(';') {
        Some((i, u)) => (i.trim(), Some(u.trim().to_string()).filter(|u| !u.is_empty())),
        None => (text.trim(), None),
    };
    valid_chromium_id(id).then(|| (id.to_string(), url))
}

fn lower16(c: u16) -> u16 {
    if (b'A' as u16..=b'Z' as u16).contains(&c) { c + 32 } else { c }
}

/// Whether `hay` (UTF-16LE text, as Registry.pol stores key paths) holds `needle`, ASCII case folded. At even offsets only.
pub fn utf16_ci_contains(hay: &[u8], needle: &str) -> bool {
    let n: Vec<u16> = needle.encode_utf16().map(lower16).collect();
    if n.is_empty() {
        return false;
    }
    let h: Vec<u16> = hay.as_chunks::<2>().0.iter().map(|c| lower16(u16::from_le_bytes(*c))).collect();
    h.windows(n.len()).any(|w| w == n.as_slice())
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Management and local Group Policy (policy rules 1 and 2)
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// Whether the machine is managed by an organisation: a policy is then written back, or means something to somebody else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Managed {
    No,
    Yes(String),
    /// A fact could not be read: treated as managed (fail closed).
    Unverifiable(String),
}

/// The three Windows-own enrolment authorities: an enrolment whose provider is one of them (or empty) is no MDM server (measured: 35 to 38 keys).
const AUTHORITIES: &[&str] = &["deploy authority", "cloud authority", "local authority"];

fn domain_joined() -> std::result::Result<bool, String> {
    use windows::Win32::NetworkManagement::NetManagement::{NetApiBufferFree, NetGetJoinInformation, NetSetupDomainName, NETSETUP_JOIN_STATUS};
    use windows::core::{PCWSTR, PWSTR};
    let mut name = PWSTR::null();
    let mut status = NETSETUP_JOIN_STATUS(0);
    // SAFETY: both out pointers are valid; the buffer the call returns is freed with NetApiBufferFree.
    let rc = unsafe { NetGetJoinInformation(PCWSTR::null(), &mut name, &mut status) };
    if !name.is_null() {
        // SAFETY: `name` came from NetGetJoinInformation.
        unsafe { NetApiBufferFree(Some(name.0 as *const _)) };
    }
    if rc != 0 {
        return Err(format!("NetGetJoinInformation failed ({rc})"));
    }
    Ok(status == NetSetupDomainName)
}

fn read_err(what: &str, e: &std::io::Error) -> String {
    format!("cannot read {what}: {}", e.kind())
}

/// Every fact in turn; the first "yes" wins, then a read error, else `No`. A missing key is a "no", any other failure is not.
pub fn managed(env: &Env) -> Managed {
    let m = &env.browsers.managed;
    let mut unread: Option<String> = None;
    let mut note = |s: String| {
        unread.get_or_insert(s);
    };
    // domain join
    match &m.domain {
        Some(k) => match registry::open(k, KEY_READ) {
            Ok(rk) => {
                if registry::read_string(&rk, "Domain", false).is_some_and(|d| !d.trim().is_empty()) {
                    return Managed::Yes("joined to a domain".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => note(read_err("the domain stand-in", &e)),
        },
        None => match domain_joined() {
            Ok(true) => return Managed::Yes("joined to a domain".into()),
            Ok(false) => {}
            Err(e) => note(e),
        },
    }
    // Entra join
    match registry::open(&m.aad, KEY_READ) {
        Ok(k) => match k.enum_keys().next() {
            Some(Ok(_)) => return Managed::Yes("joined to Microsoft Entra ID".into()),
            Some(Err(e)) => note(read_err("the Entra join", &e)),
            None => {}
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => note(read_err("the Entra join", &e)),
    }
    // MDM enrolments: any provider that is not a Windows authority, any user or discovery address
    match registry::open(&m.enrollments, KEY_READ) {
        Ok(k) => {
            for sub in k.enum_keys().flatten() {
                match k.open_subkey_with_flags(&sub, KEY_READ) {
                    Ok(sk) => {
                        let text = |n: &str| registry::read_string(&sk, n, false).map(|s| s.trim().to_string()).unwrap_or_default();
                        let provider = text("ProviderID");
                        if (!provider.is_empty() && !AUTHORITIES.contains(&provider.to_lowercase().as_str())) || !text("UPN").is_empty() || !text("DiscoveryServiceFullURL").is_empty() {
                            return Managed::Yes("enrolled in device management".into());
                        }
                    }
                    Err(e) => note(read_err("an enrolment", &e)),
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => note(read_err("the enrolments", &e)),
    }
    // browser cloud management tokens
    for (key, name) in &m.tokens {
        match registry::open(key, KEY_READ) {
            Ok(k) => {
                if k.get_raw_value(name).is_ok() {
                    return Managed::Yes("a browser cloud management token is set".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => note(read_err("a management token", &e)),
        }
    }
    // a domain Group Policy object applied (a local one is no management)
    match registry::open(&m.gpo_history, KEY_READ) {
        Ok(k) => {
            for cse in k.enum_keys().flatten() {
                let Ok(ck) = k.open_subkey_with_flags(&cse, KEY_READ) else {
                    note("cannot read a Group Policy history key".into());
                    continue;
                };
                for n in ck.enum_keys().flatten() {
                    let Ok(nk) = ck.open_subkey_with_flags(&n, KEY_READ) else {
                        note("cannot read a Group Policy history key".into());
                        continue;
                    };
                    if registry::read_string(&nk, "DSPath", false).is_some_and(|d| d.trim_start().to_uppercase().starts_with("LDAP:")) {
                        return Managed::Yes("a domain Group Policy object is applied".into());
                    }
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => note(read_err("the Group Policy history", &e)),
    }
    match unread {
        Some(why) => Managed::Unverifiable(why),
        None => Managed::No,
    }
}

/// The answer of `local_gp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gp {
    Clean,
    /// A local Registry.pol names the key (Windows writes the value back).
    Hit(PathBuf),
    Unverifiable(String),
}

/// Whether a local Group Policy file (`Machine`, `User`, or a per-user `GroupPolicyUsers\<SID>\User`) names `logical_key`.
pub fn local_gp(env: &Env, logical_key: &str) -> Gp {
    let g = &env.browsers.gp;
    let mut files = vec![g.dir.join(r"Machine\Registry.pol"), g.dir.join(r"User\Registry.pol")];
    match std::fs::read_dir(&g.users) {
        Ok(rd) => {
            for e in rd {
                match e {
                    Ok(e) => files.push(e.path().join(r"User\Registry.pol")),
                    Err(_) => return Gp::Unverifiable("cannot list the per-user Group Policy folders".into()),
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Gp::Unverifiable("cannot list the per-user Group Policy folders".into()),
    }
    if files.len() > MAX_POLS {
        return Gp::Unverifiable("too many Group Policy files".into());
    }
    for f in files {
        match paths::read_capped(&f, MAX_POL) {
            Ok(b) => {
                if utf16_ci_contains(&b, logical_key) {
                    return Gp::Hit(f);
                }
            }
            Err(CapErr::NotFound) => {}
            Err(_) => return Gp::Unverifiable(format!("cannot read {}", f.display())),
        }
    }
    Gp::Clean
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Reading the roots
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// A registry text, expanded the way the browser's own host does: machine-wide text in the system environment, a user's in the process one.
fn expand_in(root: &Root, raw: &str) -> String {
    if root.machine { expand_system(raw) } else { registry::expand_env(raw) }
}

fn text_at(root: &Root, key: &RegPath, name: &str) -> Option<String> {
    let k = registry::open(key, KEY_READ).ok()?;
    registry::read_string(&k, name, false).map(|r| expand_in(root, &r))
}

/// A local absolute path from a registry text (quotes stripped), if it is one.
fn path_of(text: &str) -> Option<PathBuf> {
    let p = PathBuf::from(text.trim().trim_matches('"'));
    is_local_abs(&p).then_some(p)
}

/// An incomplete root might hide a policy or a second registration. Count one past the cap.
fn bounded_entries<T>(iter: impl Iterator<Item = std::io::Result<T>>) -> std::io::Result<Vec<T>> {
    let rows = iter.take(MAX_ENTRIES + 1).collect::<std::io::Result<Vec<_>>>()?;
    if rows.len() > MAX_ENTRIES {
        return Err(std::io::Error::other("too many browser registry entries"));
    }
    Ok(rows)
}

/// The subkeys of a root; a missing root is empty. At most `MAX_ENTRIES`.
fn subkeys(root: &Root) -> std::io::Result<Vec<String>> {
    match registry::open(&root.key, KEY_READ) {
        Ok(k) => bounded_entries(k.enum_keys()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}

/// The values of a root as (name, text): REG_SZ and REG_EXPAND_SZ only, expanded. At most `MAX_ENTRIES`.
fn values(root: &Root) -> std::io::Result<Vec<(String, Option<String>)>> {
    match registry::open(&root.key, KEY_READ) {
        Ok(k) => Ok(bounded_entries(k.enum_values())?.into_iter().map(|(n, v)| (n, registry::raw_text(&v).map(|t| expand_in(root, &t)))).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}

/// One native messaging host key as read now.
#[derive(Debug, Clone)]
pub struct HostEntry {
    pub root: usize,
    pub key: RegPath,
    pub name: String,
    /// The manifest path the key's default value names.
    pub manifest: Option<PathBuf>,
    /// The manifest exists, is a plain file and parses.
    pub live: bool,
    /// The program it names (`manifest_exe`).
    pub exe: Option<PathBuf>,
    pub ids: Vec<String>,
    /// Only the allow-list this browser family reads. Never used to capture removal anchors.
    reader_ids: Vec<String>,
}

/// Every host key of every host root (HKCU once, HKLM both views). A root that cannot be read is skipped; `unread` collects their notes.
pub fn host_entries(env: &Env, unread: &mut Vec<String>) -> Vec<HostEntry> {
    let mut out = Vec::new();
    for (i, r) in env.browsers.roots.iter().enumerate().filter(|(_, r)| r.kind == RootKind::Host) {
        let names = match subkeys(r) {
            Ok(n) => n,
            Err(e) => {
                unread.push(read_err(&r.key.display(), &e));
                continue;
            }
        };
        for name in names.into_iter().filter(|n| valid_host_name(n)) {
            let key = r.key.child(&name);
            let manifest = text_at(r, &key, "").and_then(|t| path_of(&t));
            let parsed = manifest.as_deref().and_then(|m| manifest_sources(&paths::read_capped(m, MAX_MANIFEST).ok()?));
            let exe = parsed.as_ref().and_then(|(p, _, _)| manifest_exe(manifest.as_deref()?, p));
            let live = parsed.is_some();
            let (all, chrome, firefox) = parsed.unwrap_or_default();
            let reader_ids = if !manifest.as_deref().is_some_and(paths::is_canonical) { vec![] } else if r.firefox { firefox } else { chrome };
            out.push(HostEntry { root: i, key, name, manifest, live, exe, ids: all.ids, reader_ids });
        }
    }
    out
}

/// One external-extension key, or one Firefox sideload value, as read now.
#[derive(Debug, Clone)]
pub struct ExtEntry {
    pub root: usize,
    /// The key (an `Ext` entry) or the key that holds the value (a `Moz` entry).
    pub key: RegPath,
    /// The value name of a `Moz` entry; empty for an `Ext` key.
    pub name: String,
    pub id: String,
    /// The file or folder it names (`path`, or the sideload value's data), expanded.
    pub path: Option<PathBuf>,
    pub update_url: bool,
    /// An `Ext` key with no values and no subkeys.
    pub empty: bool,
}

/// Every external-extension key and Firefox sideload value of every root.
pub fn ext_entries(env: &Env, unread: &mut Vec<String>) -> Vec<ExtEntry> {
    let mut out = Vec::new();
    for (i, r) in env.browsers.roots.iter().enumerate() {
        match r.kind {
            RootKind::Ext => {
                let names = match subkeys(r) {
                    Ok(n) => n,
                    Err(e) => {
                        unread.push(read_err(&r.key.display(), &e));
                        continue;
                    }
                };
                for id in names.into_iter().filter(|n| valid_chromium_id(n)) {
                    let key = r.key.child(&id);
                    let k = registry::open(&key, KEY_READ).ok();
                    let empty = k.as_ref().is_some_and(|k| k.enum_values().next().is_none() && k.enum_keys().next().is_none());
                    let update_url = k.as_ref().is_some_and(|k| registry::read_string(k, "update_url", false).is_some());
                    let path = k.as_ref().and_then(|k| registry::read_string(k, "path", false)).and_then(|t| path_of(&expand_in(r, &t)));
                    out.push(ExtEntry { root: i, key, name: String::new(), id, path, update_url, empty });
                }
            }
            RootKind::Moz => match values(r) {
                Ok(vs) => {
                    for (name, data) in vs.into_iter().filter(|(n, _)| valid_firefox_id(n)) {
                        out.push(ExtEntry { root: i, key: r.key.clone(), id: name.clone(), name, path: data.as_deref().and_then(path_of), update_url: false, empty: false });
                    }
                }
                Err(e) => unread.push(read_err(&r.key.display(), &e)),
            },
            _ => {}
        }
    }
    out
}

/// The extension ids a program's own files name, read before its uninstaller ran (`ops::begin`, `begin_forced`): the allowed ids of host manifests that
/// lie inside `dir`, and external-extension keys whose `path` lies inside it. With `trusted_only` (an elevated process or the protected store) only
/// machine-wide keys count: a user-writable key could otherwise tie a foreign extension to the program.
pub fn capture_ids(env: &Env, dir: &Path, trusted_only: bool) -> Vec<ExtId> {
    let mut out: Vec<ExtId> = Vec::new();
    let mut add = |id: &str, by: String| {
        if out.len() < MAX_IDS && valid_ext_id(id) && !out.iter().any(|x| x.id == id) {
            out.push(ExtId { id: id.to_string(), by });
        }
    };
    let roots = &env.browsers.roots;
    let mut unread = vec![];
    for h in host_entries(env, &mut unread) {
        if trusted_only && !roots[h.root].machine {
            continue;
        }
        if let Some(m) = h.manifest.as_deref().filter(|m| h.live && same_or_inside(m, dir)) {
            for id in &h.ids {
                add(id, m.display().to_string());
            }
        }
    }
    for e in ext_entries(env, &mut unread) {
        if trusted_only && !roots[e.root].machine {
            continue;
        }
        if e.path.as_deref().is_some_and(|p| same_or_inside(p, dir)) {
            add(&e.id, e.key.display());
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Leftovers (scan section B2)
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// A key or value tied to the removed program.
#[derive(Debug, Clone)]
pub struct Tie {
    pub target: Target,
    pub shape: Shape,
    pub detail: String,
    /// The file it points to is gone (evidence `TargetMissing`).
    pub missing: bool,
}

/// Every key or value of the four shapes that points into `dir` (or at the file `dir` names), or whose id the program's files named at `begin`
/// (`ext_ids`). Each entry is looked at once. Never reads a profile.
pub fn leftovers(env: &Env, dir: &Path, ext_ids: &[ExtId]) -> Vec<Tie> {
    let mut out = Vec::new();
    let listed = |id: &str| ext_ids.iter().find(|e| e.id == id);
    let mut unread = vec![];
    for e in ext_entries(env, &mut unread) {
        let r = &env.browsers.roots[e.root];
        let (target, shape) = if r.kind == RootKind::Ext {
            (Target::RegKey { key: e.key.clone() }, Shape::Ext { root: e.root, id: e.id.clone() })
        } else {
            (Target::RegValue { key: e.key.clone(), name: e.name.clone() }, Shape::Moz { root: e.root, id: e.id.clone() })
        };
        if let Some(p) = e.path.as_deref().filter(|p| same_or_inside(p, dir)) {
            out.push(Tie { target, shape, detail: format!("a browser extension is installed from {}", p.display()), missing: crate::paths::absent(p) });
        } else if e.path.is_none()
            && let Some(x) = listed(&e.id)
        {
            // an id tie holds only for a key with no file of its own: a key that installs from another place is not the program's
            out.push(Tie { target, shape, detail: format!("the program's files named this extension ({})", x.by), missing: false });
        }
    }
    for h in host_entries(env, &mut unread) {
        let target = Target::RegKey { key: h.key.clone() };
        let shape = Shape::Host { root: h.root, name: h.name.clone() };
        if let Some(m) = h.manifest.as_deref().filter(|m| same_or_inside(m, dir)) {
            out.push(Tie { target, shape, detail: format!("a native messaging host manifest at {}", m.display()), missing: crate::paths::absent(m) });
        } else if h.live && let Some(x) = h.exe.as_deref().filter(|x| same_or_inside(x, dir)) {
            out.push(Tie { target, shape, detail: format!("a native messaging host runs {}", x.display()), missing: false });
        }
    }
    // policy values: the force-install list of an extension the program's files named, or (Firefox) a path into the program's folder
    for (i, r) in env.browsers.roots.iter().enumerate().filter(|(_, r)| r.kind == RootKind::Policy) {
        let Ok(vs) = values(r) else { continue };
        for (name, data) in vs.into_iter().filter(|(n, _)| valid_list_name(n)) {
            let target = Target::RegValue { key: r.key.clone(), name: name.clone() };
            let shape = Shape::Force { root: i, name };
            let Some(text) = data else { continue };
            if r.firefox {
                if let Some(p) = path_of(&text).filter(|p| same_or_inside(p, dir)) {
                    out.push(Tie { target, shape, detail: format!("a force-install policy points to {}", p.display()), missing: crate::paths::absent(&p) });
                }
            } else if let Some((id, _)) = parse_force(&text)
                && let Some(x) = listed(&id)
            {
                out.push(Tie { target, shape, detail: format!("the program's files named this extension ({})", x.by), missing: false });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Blocks (scan and apply)
// ---------------------------------------------------------------------------------------------------------------------------------------------

fn block(code: BlockCode, detail: impl Into<String>) -> Block {
    Block { code, detail: detail.into(), path: None }
}

/// A file Windows owns: the Windows folder and `ProgramData\Microsoft` (BrowserCore, Defender's host).
fn windows_own(env: &Env, p: &Path) -> bool {
    is_inside(p, &env.folders.windows_dir) || env.folders.named.get("ProgramData").is_some_and(|pd| is_inside(p, &pd.join("Microsoft")))
}

/// Why a key or value of one of the shapes may not be removed, beyond what `safety::registry_blocks` says (scan and apply, the same rules):
/// it must still be tied to the program (the manager's delete skips this rule), no other program may use it, it is not Windows' own, and a policy
/// value also reports any takeover or management risks. `ctx.anchors.ext_ids` are the ids the program's files named.
pub fn problem(ctx: &Ctx, shape: &Shape, target: &Target) -> Vec<Block> {
    let env = ctx.env;
    let root = &env.browsers.roots[shape.root()];
    let manager = is_manager(ctx);
    let dir = ctx.refs_dir();
    let inside = |p: &Path| dir.is_some_and(|d| same_or_inside(p, d));
    let (key, name) = match target {
        Target::RegKey { key } => (key, ""),
        Target::RegValue { key, name } => (key, name.as_str()),
        _ => return vec![block(BlockCode::OutsideAllowedZone, "not a registry target")],
    };
    let mut out = Vec::new();
    let listed = |id: &str| ctx.anchors.ext_ids.iter().any(|e| e.id == id);
    let mut unread = vec![];
    // the entry's own facts
    let mut own_files: Vec<PathBuf> = Vec::new();
    let (tied, id): (bool, Option<String>) = match shape {
        Shape::Ext { id, .. } => {
            let path = text_at(root, key, "path").and_then(|t| path_of(&t));
            own_files.extend(path.clone());
            (path.as_deref().is_some_and(inside) || (path.is_none() && listed(id)), Some(id.clone()))
        }
        Shape::Moz { id, .. } => {
            let path = text_at(root, key, name).and_then(|t| path_of(&t));
            own_files.extend(path.clone());
            (path.as_deref().is_some_and(inside) || (path.is_none() && listed(id)), Some(id.clone()))
        }
        Shape::Host { .. } => {
            let manifest = text_at(root, key, "").and_then(|t| path_of(&t));
            let parsed = manifest.as_deref().and_then(|m| read_manifest(m).map(|p| (m.to_path_buf(), p)));
            let exe = parsed.as_ref().and_then(|(m, p)| manifest_exe(m, p));
            own_files.extend(manifest.clone());
            own_files.extend(exe.clone());
            if !manager && let Some(why) = exe.as_deref().and_then(|x| crate::safety::points_into(ctx.theirs(), &x.to_string_lossy())) {
                out.push(block(BlockCode::SharedWithOtherApp, format!("the host's program: {why}")));
            }
            (manifest.as_deref().is_some_and(inside) || exe.as_deref().is_some_and(inside), None)
        }
        Shape::Force { .. } => {
            let text = text_at(root, key, name).unwrap_or_default();
            if root.firefox {
                let path = path_of(&text);
                own_files.extend(path.clone());
                (path.as_deref().is_some_and(inside), None)
            } else {
                let id = parse_force(&text).map(|(i, _)| i);
                (id.as_deref().is_some_and(listed), id)
            }
        }
    };
    if !manager && !tied {
        out.push(block(BlockCode::OutsideAllowedZone, UNTIED));
    }
    // another program may rely on the same extension: a live host manifest or another extension key of the same id outside our folder
    if !manager && let Some(id) = &id {
        if let Some(h) = host_entries(env, &mut unread).into_iter().find(|h| h.live && h.ids.iter().any(|i| i == id) && !h.manifest.as_deref().is_some_and(inside)) {
            out.push(block(BlockCode::SharedWithOtherApp, format!("a native messaging host manifest outside the program's folder names this extension: {}", h.manifest.map(|m| m.display().to_string()).unwrap_or_default())));
        }
        if let Some(e) = ext_entries(env, &mut unread).into_iter().find(|e| e.id == *id && !(e.key.same(key) && e.name == name) && e.path.as_deref().is_some_and(|p| !inside(p))) {
            out.push(block(BlockCode::SharedWithOtherApp, format!("another key installs this extension from {}", e.path.map(|p| p.display().to_string()).unwrap_or_default())));
        }
    }
    if own_files.iter().any(|p| windows_own(env, p)) {
        out.push(block(BlockCode::ProtectedPath, "a file of Windows"));
    }
    if matches!(shape, Shape::Force { .. }) {
        out.extend(policy_problem(env, root, key, name));
    } else if !manager {
        // The manager already checks this once per inventory. An ordinary scan and its apply
        // must also respect management, including a change since the plan was displayed.
        match managed(env) {
            Managed::Yes(why) | Managed::Unverifiable(why) => out.push(block(BlockCode::BrowserPolicy, why)),
            Managed::No => {}
        }
        if !unread.is_empty() {
            out.push(block(BlockCode::Unverifiable, "incomplete browser registry inventory"));
        }
    }
    out
}

/// The five rules of a force-install policy value (docs/browser-extensions.md, "Policies"): management, local Group Policy, a gap in the numbered list,
/// another list that would take over, and data that does not parse. Additional detail alongside the permanent policy block.
fn policy_problem(env: &Env, root: &Root, key: &RegPath, name: &str) -> Vec<Block> {
    let mut out = Vec::new();
    match managed(env) {
        Managed::No => {}
        Managed::Yes(why) => out.push(block(BlockCode::ProtectedRegistry, format!("managed by an organisation: {why}"))),
        Managed::Unverifiable(why) => out.push(block(BlockCode::Unverifiable, why)),
    }
    match local_gp(env, &root.logical) {
        Gp::Clean => {}
        Gp::Hit(f) => out.push(block(BlockCode::ProtectedRegistry, format!("set by local Group Policy; Windows writes it back ({})", f.display()))),
        Gp::Unverifiable(why) => out.push(block(BlockCode::Unverifiable, why)),
    }
    let Ok(rk) = registry::open(key, KEY_READ) else { return out };
    let names: Vec<String> = rk.enum_values().flatten().map(|(n, _)| n).collect();
    let nums: Vec<u32> = names.iter().filter(|n| valid_list_name(n)).filter_map(|n| n.parse().ok()).collect();
    let mine: u32 = name.parse().unwrap_or(0);
    if nums.len() != names.len() || nums.iter().any(|&n| n > mine) {
        out.push(block(BlockCode::Unsupported, "removing it would break the numbered list"));
    } else if names.len() == 1 {
        // the last value: emptying this list may switch on the other hive's (HKLM normally overrides HKCU: from memory, unverified; the rule is safe either way)
        let other = env.browsers.roots.iter().any(|o| o.kind == RootKind::Policy && o.logical == root.logical && o.key != *key && o.machine != root.machine && registry::open(&o.key, KEY_READ).is_ok_and(|k| k.enum_values().next().is_some()));
        if other {
            out.push(block(BlockCode::Unsupported, "another list of this browser would take effect"));
        }
    }
    if !root.firefox {
        let ok = registry::read_value(key, name).ok().and_then(|v| registry::val_raw(&v)).is_some_and(|t| parse_force(&t).is_some());
        if !ok {
            out.push(block(BlockCode::Unsupported, "the value does not hold an extension id"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validators() {
        assert!(valid_chromium_id("abcdefghijklmnopabcdefghijklmnop"));
        assert!(!valid_chromium_id("abcdefghijklmnopabcdefghijklmnoq"), "q is outside a-p");
        assert!(!valid_chromium_id("ABCDEFGHIJKLMNOPABCDEFGHIJKLMNOP"));
        assert!(!valid_chromium_id("abcdefghijklmnopabcdefghijklmno"));
        assert!(valid_firefox_id("lab@labvendor.test") && valid_firefox_id("{ec8030f7-c20a-464f-9b0e-13a3a9e97384}"));
        assert!(!valid_firefox_id("") && !valid_firefox_id("a b") && !valid_firefox_id(&"a".repeat(81)) && !valid_firefox_id(r"a\b"));
        assert!(valid_host_name("com.vendor.host_1") && !valid_host_name("Com.Vendor") && !valid_host_name(".a") && !valid_host_name("a.") && !valid_host_name("a..b") && !valid_host_name(""));
        assert!(valid_profile_dir("Default") && valid_profile_dir("Profile 1"));
        assert!(!valid_profile_dir("-x") && !valid_profile_dir("--user-data-dir=x") && !valid_profile_dir("..") && !valid_profile_dir("a/b") && !valid_profile_dir("a\\b") && !valid_profile_dir("x ") && !valid_profile_dir(""));
        assert!(valid_list_name("1") && valid_list_name("1000") && !valid_list_name("10000") && !valid_list_name("a") && !valid_list_name(""));
    }

    #[test]
    fn manifest_parser_takes_valid_ids_and_ignores_the_rest() {
        let a = "a".repeat(32);
        let b = "b".repeat(32);
        let text = format!(
            r#"{{"name":"com.x.h","description":"d","path":"host.exe","type":"stdio","allowed_origins":["chrome-extension://{a}/","chrome-extension://{b}/","chrome-extension://bad/","https://x/"],"allowed_extensions":["lab@labvendor.test","bad id"],"future":{{"a":[1,2]}}}}"#
        );
        let m = parse_manifest(text.as_bytes()).unwrap();
        assert_eq!(m.ids, vec![a, b, "lab@labvendor.test".to_string()]);
        assert_eq!(m.path.as_deref(), Some("host.exe"));
        assert!(parse_manifest(b"not json").is_none());
        assert!(parse_manifest(br#"{"allowed_origins":"x"}"#).is_none(), "wrong type is not a manifest");
        assert_eq!(parse_manifest(b"{}").unwrap(), HostManifest::default());
        let many: Vec<String> = (0..300).map(|i| format!("\"x{i}@t\"")).collect();
        let big = format!(r#"{{"allowed_extensions":[{}]}}"#, many.join(","));
        assert_eq!(parse_manifest(big.as_bytes()).unwrap().ids.len(), MAX_IDS);
    }

    #[test]
    fn manifest_exe_is_relative_to_the_manifest() {
        let m = |p: &str| HostManifest { path: Some(p.into()), ids: vec![] };
        let at = Path::new(r"C:\PF\App\host.json");
        assert_eq!(manifest_exe(at, &m("host.exe")), Some(PathBuf::from(r"C:\PF\App\host.exe")));
        assert_eq!(manifest_exe(at, &m(r"D:\x\h.exe")), Some(PathBuf::from(r"D:\x\h.exe")));
        assert_eq!(manifest_exe(at, &m(r"..\other\h.exe")), None, "a parent step is never resolved");
        assert_eq!(manifest_exe(at, &HostManifest::default()), None);
    }

    #[test]
    fn force_values() {
        let a = "a".repeat(32);
        assert_eq!(parse_force(&a), Some((a.clone(), None)));
        assert_eq!(parse_force(&format!("{a};https://x/update.xml")), Some((a.clone(), Some("https://x/update.xml".into()))));
        assert_eq!(parse_force(&format!("{a};")), Some((a, None)));
        assert_eq!(parse_force("nope;https://x"), None);
        assert_eq!(parse_force(""), None);
    }

    #[test]
    fn registry_pol_search_is_utf16_and_case_insensitive() {
        let enc = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let mut pol = b"PReg\x01\x00\x00\x00".to_vec();
        pol.extend(enc(r"[Software\Policies\Google\Chrome\ExtensionInstallForcelist;1;"));
        assert!(utf16_ci_contains(&pol, r"software\policies\google\chrome\extensioninstallforcelist"));
        assert!(!utf16_ci_contains(&pol, r"Software\Policies\Microsoft\Edge\ExtensionInstallForcelist"));
        assert!(!utf16_ci_contains(b"ASCII Software\\Policies\\Google", r"Software\Policies\Google"), "ASCII bytes are not UTF-16 text");
        assert!(!utf16_ci_contains(&pol, ""));
    }
}
