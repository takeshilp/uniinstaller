//! Leftovers with no program (roadmap 3j, docs/orphans.md): a read-only report of the first-level folders of the seven roots (Program Files, Program
//! Files (x86), `%LOCALAPPDATA%\Programs`, ProgramData, Roaming, Local, LocalLow) that no installed program, service, task, shortcut, handler or registry
//! place refers to. One pass: every place that can name a folder is read once into a reverse index, then each folder is judged by a fixed, ordered list of
//! exclusions (cheap ones first, the tree walk last). Nothing is removed, moved or written; the report is never stored (the export is the user's own request).
// shortcut: depth 1 only: a container (a folder that holds a listed program's folder) is owned whole, so its other children are not looked at (18 depth-2 rows
// on the first machine, 0 orphans); upgrade when a machine shows orphans there.
// shortcut: the roots are the seven known folders of the current user; other drives, drive tops, Documents and other users' profiles are not scanned; upgrade
// with the scan of other drives (roadmap).
// shortcut: no cache: each search reads every place again (a few seconds), one pass at a time; upgrade with a session cache shared with the scan (7b).
// shortcut: the deadline is 60 s per pass, fixed (the owner's answer to Q10); upgrade to a setting if a slow disk needs more.
pub(crate) mod disk;
mod index;
pub(crate) mod rules;

use crate::env::Env;
use crate::inventory;
use crate::model::{Group, InstalledApp, RefKind, WhoSource, WhoUnchecked};
use crate::paths::{is_drive_root, norm, same_or_inside};
use crate::registry;
use crate::safety::{self, Anchors};
use index::{Class, Index, RootForms, Src};
use rules::{Gone, Hint, Hints, Run, Runs};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use winreg::enums::KEY_READ;

/// Days a folder must stay unchanged before it can be listed (Q1).
pub const DEFAULT_DAYS: u32 = 30;
const DEADLINE: Duration = Duration::from_secs(60);
/// Excluded folders kept with their reason; the rest is only counted.
const EXCLUDED_KEPT: usize = 2_000;
const VENDOR_KEYS: usize = 300_000;
const VENDOR_DEPTH: u8 = 6;
const RUN_CAP: usize = 20_000;
/// Group B and B2 ("no program refers to it") are shown only after the owner's measurements pass the ship condition (docs/orphans.md, section 11): until
/// then the view gets a count.
// shortcut: groups B and B2 are a count in the GUI until the ship condition passes on the held-out machine; flip this and ship the rows then.
pub const SHOW_NONE_GROUP: bool = false;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RootKind {
    ProgramFiles,
    ProgramFilesX86,
    LocalPrograms,
    ProgramData,
    Roaming,
    Local,
    LocalLow,
}

impl RootKind {
    pub const ALL: [RootKind; 7] = [
        RootKind::ProgramFiles,
        RootKind::ProgramFilesX86,
        RootKind::LocalPrograms,
        RootKind::ProgramData,
        RootKind::Roaming,
        RootKind::Local,
        RootKind::LocalLow,
    ];

    /// The key of the index.
    pub(crate) fn code(self) -> &'static str {
        match self {
            RootKind::ProgramFiles => "pf",
            RootKind::ProgramFilesX86 => "pf86",
            RootKind::LocalPrograms => "lp",
            RootKind::ProgramData => "pd",
            RootKind::Roaming => "ro",
            RootKind::Local => "lo",
            RootKind::LocalLow => "ll",
        }
    }

    /// The root's name in the CSV (the measuring script's names).
    pub fn csv_code(self) -> &'static str {
        match self {
            RootKind::ProgramFiles => "PF",
            RootKind::ProgramFilesX86 => "PF86",
            RootKind::LocalPrograms => "LP",
            RootKind::ProgramData => "PD",
            RootKind::Roaming => "RO",
            RootKind::Local => "LO",
            RootKind::LocalLow => "LL",
        }
    }

    /// The known folder of the root.
    fn named(self) -> &'static str {
        match self {
            RootKind::ProgramFiles => "ProgramFiles",
            RootKind::ProgramFilesX86 => "ProgramFilesX86",
            RootKind::LocalPrograms => "LocalAppData",
            RootKind::ProgramData => "ProgramData",
            RootKind::Roaming => "RoamingAppData",
            RootKind::Local => "LocalAppData",
            RootKind::LocalLow => "LocalAppDataLow",
        }
    }

    fn machine_wide(self) -> bool {
        matches!(self, RootKind::ProgramFiles | RootKind::ProgramFilesX86 | RootKind::ProgramData)
    }
}

/// The first exclusion that removed a folder, in the order the rules run (docs/orphans.md, section 4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExclReason {
    Link,
    Protected,
    Known,
    Windows,
    Owned,
    Installed,
    Referenced,
    Running,
    RanExists,
    Recent,
}

impl ExclReason {
    fn stage(self) -> &'static str {
        match self {
            ExclReason::Link => "1-link",
            ExclReason::Protected => "1-protected",
            ExclReason::Known => "2-allow",
            ExclReason::Windows => "2-trustedInstaller",
            ExclReason::Owned => "3-anchored",
            ExclReason::Installed => "4-installed",
            ExclReason::Referenced => "5-refLive",
            ExclReason::Running => "6-process",
            ExclReason::RanExists => "7-ranExists",
            ExclReason::Recent => "8-recent",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OrphanGroup {
    /// A: a run record names the folder and its program is gone.
    Gone,
    /// C: the name looks like an installed program (or a gone program that moved or was renamed).
    Hint,
    /// D: no files.
    Empty,
    /// B2: nothing refers to it, but programs are inside.
    Binaries,
    /// B: nothing refers to it.
    None,
}

impl OrphanGroup {
    fn csv(self) -> &'static str {
        match self {
            OrphanGroup::Gone => "gone",
            OrphanGroup::Hint => "hint",
            OrphanGroup::Empty => "empty",
            OrphanGroup::Binaries => "binaries",
            OrphanGroup::None => "none",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanRoot {
    pub kind: RootKind,
    pub path: PathBuf,
    /// Directory entries looked at (files and cloud placeholders included in the listing, names that are not Unicode too).
    pub children: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Orphan {
    pub path: PathBuf,
    pub root: RootKind,
    pub group: OrphanGroup,
    pub size: u64,
    pub files: u64,
    /// `.exe` and `.dll` files inside.
    pub exes: u32,
    pub newest_ms: u64,
    /// `unins*.exe` and `uninstall*.exe` directly inside.
    pub uninstallers: Vec<String>,
    /// A child named `Saved`, or the root is LocalLow: probably game saves or settings.
    pub saves: bool,
    /// The root is machine-wide and other users have profiles here.
    pub shared: bool,
    /// Group A: the exe paths Windows remembers that are gone (at most 3).
    pub ran_gone: Vec<String>,
    /// A gone program that probably moved or was renamed.
    pub ran_note: Option<String>,
    /// The program or publisher the name looks like.
    pub hint: Option<String>,
    /// The hint is weak (a prefix, a shared first word or a subset of the words).
    pub weak_hint: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Excluded {
    pub path: PathBuf,
    pub root: RootKind,
    pub reason: ExclReason,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasonCount {
    pub reason: ExclReason,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupCount {
    pub group: OrphanGroup,
    pub count: u32,
}

/// What the pass did not look at: `badName`, `cut`, `placeholder`, `textCut`, `deadline`, `processes`, `keys`, `links`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanUnchecked {
    pub kind: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Phase {
    pub name: String,
    pub ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    pub name: String,
    pub value: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanReport {
    pub created_ms: u64,
    pub elapsed_ms: u64,
    pub days: u32,
    pub elevated: bool,
    /// Every place was read whole and the pass was not cut: groups A, B and B2 can be believed.
    pub complete: bool,
    /// The places that were not read (`uninstall`, `msi`, `services`, `tasks`, `wmi`, `packages`, `references`, `runs`, `vendor`, `deadline`, `cancel`).
    pub incomplete: Vec<String>,
    pub roots: Vec<OrphanRoot>,
    pub found: Vec<Orphan>,
    /// Groups the view does not show (an incomplete report, or B and B2 before the ship condition): only counted.
    pub withheld: Vec<GroupCount>,
    pub excluded: Vec<Excluded>,
    pub excluded_counts: Vec<ReasonCount>,
    pub excluded_more: u32,
    pub unchecked: Vec<OrphanUnchecked>,
    /// Places `who` could not read (tasks hidden without administrator rights...).
    pub who_unchecked: Vec<WhoUnchecked>,
    pub other_profiles: u32,
    pub phases: Vec<Phase>,
    /// What the places held, for the measuring protocol: `texts`, `hits`, `runRecords`, `runRecordsExisting`, `runRecordsGone`, `indexKeys`, `rootForms`...
    pub facts: Vec<Fact>,
    pub error: Option<String>,
}

impl OrphanReport {
    /// What the view shows: an incomplete report hides groups A, B and B2, and B and B2 stay a count until `show_none` (the ship condition, Q2).
    pub fn shown(&self, show_none: bool) -> OrphanReport {
        let mut r = self.clone();
        let hide = |g: OrphanGroup| (!self.complete && matches!(g, OrphanGroup::Gone | OrphanGroup::None | OrphanGroup::Binaries)) || (!show_none && matches!(g, OrphanGroup::None | OrphanGroup::Binaries));
        let mut counts: Vec<GroupCount> = Vec::new();
        r.found.retain(|o| {
            if !hide(o.group) {
                return true;
            }
            match counts.iter_mut().find(|c| c.group == o.group) {
                Some(c) => c.count += 1,
                None => counts.push(GroupCount { group: o.group, count: 1 }),
            }
            false
        });
        r.withheld = counts;
        r
    }
}

// ---------- the places ----------

/// What one reader thread brings back.
#[derive(Default)]
struct Part {
    texts: Vec<(Src, String, String)>,
    guids: Vec<String>,
    /// Places that failed whole.
    failed: Vec<&'static str>,
    unchecked: Vec<(&'static str, u32)>,
    who: Vec<WhoUnchecked>,
}

impl Part {
    fn note(&mut self, kind: &'static str, count: u32) {
        if count > 0 {
            self.unchecked.push((kind, count));
        }
    }
}

fn not_found(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::NotFound
}

/// The text values of one key that can name a program's folder.
fn app_texts(k: &winreg::RegKey) -> Vec<String> {
    ["InstallLocation", "UninstallString", "QuietUninstallString", "DisplayIcon", "ModifyPath"].iter().filter_map(|v| registry::read_string(k, v, false)).collect()
}

fn guid_text(s: &str) -> Vec<String> {
    index::guids_in(s)
}

/// Every Uninstall key's texts (listed or not: nameless entries, updates and children too, forced-removal rule 8) and its GUID name.
fn read_uninstall(env: &Env) -> Part {
    let mut p = Part::default();
    let mut denied = 0;
    for root in &env.uninstall_roots {
        let rk = match registry::open(root, KEY_READ) {
            Ok(k) => k,
            Err(e) if not_found(&e) => continue,
            Err(_) => {
                p.failed.push("uninstall");
                continue;
            }
        };
        for name in rk.enum_keys().flatten() {
            p.guids.extend(guid_text(&name));
            match rk.open_subkey_with_flags(&name, KEY_READ) {
                Ok(k) => {
                    for t in app_texts(&k) {
                        p.texts.push((Src::Uninstall, format!("{}\\{name}", root.display()), t));
                    }
                }
                Err(_) => denied += 1,
            }
        }
    }
    p.note("keys", denied);
    p
}

/// Windows Installer: component key paths, `Installer\Folders`, SharedDLLs, product codes and dependency providers.
fn read_msi(env: &Env) -> Part {
    let mut p = Part::default();
    match crate::msi::registrations(env) {
        Ok(regs) => p.texts.extend(regs.into_iter().map(|r| (Src::MsiComponent, r.client, r.raw))),
        Err(_) => p.failed.push("msi"),
    }
    match crate::msi::product_codes(env) {
        Ok(codes) => p.guids.extend(codes.iter().flat_map(|c| guid_text(c))),
        Err(_) => p.failed.push("msi"),
    }
    match crate::msi::shared_dlls(env) {
        Ok(v) => p.texts.extend(v.into_iter().map(|t| (Src::SharedDll, "SharedDLLs".to_string(), t))),
        Err(_) => p.failed.push("msi"),
    }
    match registry::open(&env.orphans.installer_folders, KEY_READ) {
        Ok(k) => p.texts.extend(k.enum_values().flatten().map(|(n, _)| (Src::MsiFolder, "Installer\\Folders".to_string(), n))),
        Err(e) if not_found(&e) => {}
        Err(_) => p.failed.push("msi"),
    }
    for root in &env.orphans.installer_deps {
        let Ok(rk) = registry::open(root, KEY_READ) else { continue };
        for n in rk.enum_keys().flatten() {
            p.guids.extend(guid_text(&n));
            if let Ok(k) = rk.open_subkey_with_flags(&n, KEY_READ) {
                p.guids.extend(registry::read_string(&k, "", false).iter().flat_map(|t| guid_text(t)));
                if let Ok(d) = k.open_subkey_with_flags("Dependents", KEY_READ) {
                    p.guids.extend(d.enum_keys().flatten().flat_map(|x| guid_text(&x)));
                }
            }
        }
    }
    p
}

/// Vendor registry keys (string values, depth 6, 300,000 keys), environment variables and the signed-in other users' Uninstall entries.
fn read_vendor(env: &Env, cancel: &AtomicBool) -> Part {
    let mut p = Part::default();
    let mut denied = 0;
    for key in &env.orphans.env_vars {
        match registry::open(key, KEY_READ) {
            Ok(k) => {
                for (name, v) in k.enum_values().flatten() {
                    if let Some(t) = registry::raw_text(&v) {
                        p.texts.push((Src::Env, format!("{}\\{name}", key.display()), t));
                    }
                }
            }
            Err(e) if not_found(&e) => {}
            Err(_) => denied += 1,
        }
    }
    // other users who are signed in (their hive is already loaded; read only, never load a hive)
    if let Ok(users) = registry::open(&env.users, KEY_READ) {
        let own = crate::elevation::user_sid().ok();
        for sid in users.enum_keys().flatten() {
            if !crate::profiles::is_user_sid(&sid) || own.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(&sid)) {
                continue;
            }
            let un = env.users.child(&sid).child(r"Software\Microsoft\Windows\CurrentVersion\Uninstall");
            let Ok(rk) = registry::open(&un, KEY_READ) else { continue };
            for name in rk.enum_keys().flatten() {
                match rk.open_subkey_with_flags(&name, KEY_READ) {
                    Ok(k) => p.texts.extend(app_texts(&k).into_iter().map(|t| (Src::OtherUser, format!("HKU\\{sid}\\{name}"), t))),
                    Err(_) => denied += 1,
                }
            }
        }
    }
    const SKIP: [&str; 6] = ["microsoft", "classes", "policies", "wow6432node", "clients", "registeredapplications"];
    let mut keys = 0usize;
    'roots: for root in &env.software_roots {
        let Ok(rk) = registry::open(root, KEY_READ) else { continue };
        let label = root.display();
        for vendor in rk.enum_keys().flatten() {
            if SKIP.contains(&vendor.to_lowercase().as_str()) {
                continue;
            }
            let mut stack = vec![(vendor, 1u8)];
            while let Some((rel, depth)) = stack.pop() {
                if keys >= VENDOR_KEYS {
                    p.failed.push("vendor");
                    break 'roots;
                }
                if keys.is_multiple_of(256) && cancel.load(Ordering::Relaxed) {
                    break 'roots;
                }
                let Ok(k) = rk.open_subkey_with_flags(&rel, KEY_READ) else {
                    denied += 1;
                    continue;
                };
                keys += 1;
                for (_, v) in k.enum_values().flatten() {
                    if let Some(t) = registry::raw_text(&v).filter(|t| t.len() < 4096 && t.contains(":\\")) {
                        p.texts.push((Src::Vendor, format!("{label}\\{rel}"), t));
                    }
                }
                if depth < VENDOR_DEPTH {
                    stack.extend(k.enum_keys().flatten().map(|s| (format!("{rel}\\{s}"), depth + 1)));
                }
            }
        }
    }
    p.note("keys", denied);
    p
}

fn who_src(s: WhoSource) -> Src {
    match s {
        WhoSource::Service => Src::Service,
        WhoSource::Task => Src::Task,
        WhoSource::Wmi => Src::Wmi,
        WhoSource::Ifeo => Src::Ifeo,
        WhoSource::Winlogon => Src::Winlogon,
        WhoSource::AppInit => Src::AppInit,
        WhoSource::AppPaths => Src::AppPaths,
        _ => Src::Run,
    }
}

/// `who`'s place readers (run keys, services, tasks, WMI, IFEO, Winlogon, AppInit, App Paths) with no target: every path text, no disk.
fn read_who(env: &Env) -> Part {
    let mut p = Part::default();
    if let Err(e) = registry::open(&env.services, KEY_READ)
        && !not_found(&e)
    {
        p.failed.push("services");
    }
    let fed = crate::who::feed(env);
    p.texts.extend(fed.texts.into_iter().map(|(s, place, text)| (who_src(s), place, text)));
    p.failed.extend(fed.failed);
    p.who = fed.unchecked;
    p
}

/// `references`' places (firewall, handlers with `DefaultIcon`, COM servers, event sources) with no target: every path text, uncapped, no disk.
fn read_refs(env: &Env) -> Part {
    let mut p = Part::default();
    let (texts, failed, _) = crate::references::collect_all(env);
    if failed > 0 {
        p.failed.push("references");
    }
    p.texts.extend(texts.into_iter().map(|c| {
        let src = match c.kind {
            RefKind::Firewall => Src::Firewall,
            RefKind::Handler => Src::FileType,
            RefKind::EventSource => Src::EventSource,
            RefKind::Run => Src::Run,
            RefKind::Com | RefKind::Other => Src::Com,
        };
        (src, c.place, c.text)
    }));
    p
}

/// The listed programs: registry, packages, Scoop and Chocolatey (a Scoop app is a listed program). A package read that fails makes the report incomplete.
fn read_apps(env: &Env) -> (Vec<InstalledApp>, Vec<&'static str>) {
    let mut failed = Vec::new();
    let mut apps = match inventory::list_programs(env, true) {
        Ok(a) => a,
        Err(_) => {
            failed.push("uninstall");
            Vec::new()
        }
    };
    match crate::msix::read(env) {
        Ok(r) => apps.extend(r.apps),
        Err(_) => failed.push("packages"),
    }
    apps.extend(crate::manager::scoop::read(env));
    crate::manager::choco::attach(env, &mut apps, true);
    (apps, failed)
}

const EXE_SKIP: [&str; 9] = ["unins", "uninstall", "setup", "update", "updater", "crashpad", "crashreport", "helper", "elevate"];

fn useful_name(n: &str) -> bool {
    n.chars().count() >= 3 && !crate::scan::STOP_NAMES.contains(&n.to_lowercase().as_str()) && !n.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) && !n.ends_with(['.', ' '])
}

/// Name hints from the listed programs, and the leaves of their folders.
fn hints_of(apps: &[InstalledApp]) -> Hints {
    let mut h = Hints::default();
    for a in apps {
        for n in crate::scan::name_variants(&a.display_name).into_iter().filter(|n| useful_name(n)) {
            h.add_name(&n, &a.display_name, true);
        }
        if let Some(p) = a.publisher.as_deref() {
            for n in crate::scan::publisher_variants(p).into_iter().filter(|n| useful_name(n)) {
                h.add_name(&n, p, false);
            }
        }
        if let Some(pk) = &a.package {
            h.add_name(&pk.name, &pk.name, false);
        }
        if let Some(loc) = a.install_location.as_deref().filter(|l| crate::paths::is_local_abs(l) && !is_drive_root(l)) {
            if let Some(leaf) = loc.file_name().and_then(|n| n.to_str()) {
                h.add_leaf(leaf, &a.display_name);
            }
            if let Ok(es) = disk::list_dir(loc) {
                for e in es.iter().filter(|e| !e.is_dir() && e.name.to_lowercase().ends_with(".exe")).take(64) {
                    let b = e.name[..e.name.len() - 4].to_lowercase();
                    if !EXE_SKIP.iter().any(|s| b.starts_with(s)) && b != "notification_helper" {
                        h.add_exe(&b, &format!("{b}.exe ({})", a.display_name));
                    }
                }
            }
        }
    }
    h
}

/// The other apps' anchors, without the ones that are a drive root or a protected root (they would claim every folder under them; `Anchors::theirs`).
fn anchors(env: &Env, apps: &[InstalledApp]) -> Anchors {
    let mut a = crate::scan::anchors_of(env, apps);
    let f = &env.folders;
    a.dirs.retain(|d| !is_drive_root(d) && !f.protected_roots.iter().any(|r| same_or_inside(r, d)));
    a
}

fn parent_of(p: &str) -> Option<&str> {
    let i = p.rfind('\\')?;
    (i > 2).then(|| &p[..i])
}

/// The programs Windows remembers running, probed once each (docs/orphans.md, 4.3). Fails whole when a place could not be read.
fn read_runs(env: &Env) -> (Vec<Run>, bool) {
    let ran = crate::usage::ran(env, RUN_CAP);
    let user = env.folders.profile.as_deref().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("").to_string();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for r in ran.records {
        if !crate::paths::is_local_abs(&r.path) {
            continue;
        }
        let low = norm(&r.path);
        if !seen.insert(low.clone()) {
            continue;
        }
        let pe = disk::probe(&low);
        let pp = parent_of(&low).map(disk::probe);
        let gone = pe == disk::Probe::NotFound && pp == Some(disk::Probe::NotFound) && disk::fixed_drive(&low);
        // only a gone record needs the version check; the folder above the version folder counts as there unless it is surely not found
        let updated = if gone { rules::version_home(&low).filter(|h| disk::probe(h) != disk::Probe::NotFound).map(str::to_string) } else { None };
        out.push(Run {
            exists: pe != disk::Probe::NotFound,
            gone,
            updated,
            parts: rules::run_parts(&low, &user),
            base: rules::run_base(&low),
            shown: r.path.to_string_lossy().into_owned(),
            path: low,
        });
    }
    (out, ran.failed || ran.cut)
}

/// Every running process image (the ones that cannot be read without rights are counted).
fn read_processes() -> (Vec<(Src, String, String)>, u32) {
    let mut buf = vec![0u16; 32_768];
    let (mut out, mut unreadable) = (Vec::new(), 0);
    for (pid, _, _) in crate::native::processes() {
        match crate::who::image_of(pid, &mut buf) {
            Some(img) => out.push((Src::Process, format!("PID {pid}"), img)),
            None => unreadable += 1,
        }
    }
    (out, unreadable)
}

fn link_dirs(env: &Env) -> Vec<(PathBuf, usize)> {
    let f = &env.folders;
    let mut v: Vec<(PathBuf, usize)> = f.start_menu.iter().map(|p| (p.clone(), 4)).collect();
    v.extend(f.desktops.iter().chain(&f.startup).map(|p| (p.clone(), 1)));
    if let Some(r) = f.named.get("RoamingAppData") {
        v.push((r.join(r"Microsoft\Internet Explorer\Quick Launch"), 4));
    }
    v
}

/// The profiles of other users (`ProfileList`, not this user, not `.bak`).
fn other_profiles(env: &Env) -> u32 {
    let Ok(pl) = registry::open(&env.profile_list, KEY_READ) else { return 0 };
    let own = crate::elevation::user_sid().ok();
    pl.enum_keys().flatten().filter(|s| crate::profiles::is_user_sid(s) && !s.to_lowercase().ends_with(".bak") && !own.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(s))).count() as u32
}

// ---------- roots and their spellings ----------

fn roots_of(env: &Env) -> Vec<(RootKind, PathBuf)> {
    let n = &env.folders.named;
    let mut out: Vec<(RootKind, PathBuf)> = Vec::new();
    for kind in RootKind::ALL {
        let Some(base) = n.get(kind.named()) else { continue };
        let p = if kind == RootKind::LocalPrograms { base.join("Programs") } else { base.clone() };
        if out.iter().all(|(_, o)| norm(o) != norm(&p)) && disk::is_dir(&p) {
            out.push((kind, p));
        }
    }
    out
}

/// Every spelling of the roots a reference may use (docs/orphans.md, 4.1): canonical, raw known folders, environment and registry values, 8.3 names and
/// the junction aliases Windows keeps. A sandbox has no real-machine spellings (the process environment, `<sys>\...` aliases).
fn forms_of(env: &Env, roots: &[(RootKind, PathBuf)]) -> RootForms {
    let mut v: Vec<(String, RootKind)> = Vec::new();
    let mut add = |p: &str, k: RootKind| v.push((p.to_string(), k));
    let f = &env.folders;
    for (k, p) in roots {
        add(&p.to_string_lossy(), *k);
        if let Some(raw) = f.raw.get(k.named()) {
            let raw = if *k == RootKind::LocalPrograms { raw.join("Programs") } else { raw.clone() };
            add(&raw.to_string_lossy(), *k);
        }
    }
    let kind_of = |n: &str| roots.iter().find(|(k, _)| k.named() == n && *k != RootKind::LocalPrograms).map(|(k, _)| *k);
    if !env.sandbox {
        for (var, name) in [
            ("ProgramFiles", "ProgramFiles"),
            ("ProgramW6432", "ProgramFiles"),
            ("ProgramFiles(x86)", "ProgramFilesX86"),
            ("ProgramData", "ProgramData"),
            ("ALLUSERSPROFILE", "ProgramData"),
            ("APPDATA", "RoamingAppData"),
            ("LOCALAPPDATA", "LocalAppData"),
        ] {
            if let (Some(val), Some(k)) = (std::env::var_os(var), kind_of(name)) {
                add(&val.to_string_lossy(), k);
            }
        }
    }
    if let Ok(cv) = registry::open(&env.orphans.current_version, KEY_READ) {
        for (val, name) in [("ProgramFilesDir", "ProgramFiles"), ("ProgramW6432Dir", "ProgramFiles"), ("ProgramFilesDir (x86)", "ProgramFilesX86")] {
            if let (Some(s), Some(k)) = (registry::read_string(&cv, val, false), kind_of(name)) {
                add(&s, k);
            }
        }
    }
    let has = |k: RootKind| roots.iter().any(|(r, _)| *r == k);
    if let Some(prof) = f.profile.as_deref().map(|p| p.to_string_lossy().into_owned()) {
        if has(RootKind::Roaming) {
            add(&format!(r"{prof}\Application Data"), RootKind::Roaming);
        }
        if has(RootKind::Local) {
            add(&format!(r"{prof}\Local Settings"), RootKind::Local);
            add(&format!(r"{prof}\Local Settings\Application Data"), RootKind::Local);
        }
        if has(RootKind::LocalPrograms) {
            add(&format!(r"{prof}\Local Settings\Programs"), RootKind::LocalPrograms);
            add(&format!(r"{prof}\Local Settings\Application Data\Programs"), RootKind::LocalPrograms);
        }
        if !env.sandbox {
            let sys: String = f.windows_dir.to_string_lossy().chars().take(2).collect();
            let user = Path::new(&prof).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let ds = format!(r"{sys}\Documents and Settings");
            if has(RootKind::ProgramData) {
                for a in [format!(r"{sys}\Users\All Users"), format!(r"{ds}\All Users"), format!(r"{ds}\All Users\Application Data")] {
                    add(&a, RootKind::ProgramData);
                }
            }
            if has(RootKind::Roaming) {
                add(&format!(r"{ds}\{user}\Application Data"), RootKind::Roaming);
            }
            if has(RootKind::Local) {
                add(&format!(r"{ds}\{user}\Local Settings"), RootKind::Local);
                add(&format!(r"{ds}\{user}\Local Settings\Application Data"), RootKind::Local);
            }
            if has(RootKind::LocalPrograms) {
                add(&format!(r"{ds}\{user}\Local Settings\Application Data\Programs"), RootKind::LocalPrograms);
            }
        }
    }
    // the 8.3 form of every spelling that exists
    let shorts: Vec<(String, RootKind)> = v.iter().filter_map(|(p, k)| disk::short_path(Path::new(p)).map(|s| (s.to_string_lossy().into_owned(), *k))).collect();
    v.extend(shorts);
    RootForms::new(v)
}

// ---------- the judge ----------

/// Why a folder is a link or a cloud placeholder, or None.
fn link_reason(e: &disk::Entry) -> Option<&'static str> {
    if e.is_link() {
        Some("a link (reparse point)")
    } else if e.attrs & disk::PLACEHOLDER != 0 {
        Some("a cloud placeholder (never opened)")
    } else if e.name.ends_with(['.', ' ']) {
        Some("a name that ends with a dot or a space")
    } else {
        None
    }
}

fn clip(s: String) -> String {
    s.chars().take(200).collect()
}

/// Everything the rules need that does not change while folders are judged.
struct Judge<'a> {
    env: &'a Env,
    index: &'a Index,
    guids: &'a HashSet<String>,
    anchors: &'a Anchors,
    probes: HashMap<String, disk::Probe>,
}

impl Judge<'_> {
    fn probe(&mut self, p: &str) -> disk::Probe {
        *self.probes.entry(p.to_string()).or_insert_with(|| disk::probe(p))
    }

    /// Whether the text a hit read still names something that is there: the token whole, then cut at spaces from the right; any form that is not
    /// plainly gone makes it live. No token (an absurdly long text) counts as live.
    fn live(&mut self, token: Option<&str>) -> bool {
        let Some(t) = token else { return true };
        index::token_cuts(t).into_iter().any(|c| self.probe(c) != disk::Probe::NotFound)
    }

    fn protected(&self, p: &Path) -> Option<String> {
        if let Some(r) = safety::protected_reason(&self.env.folders, p, Group::ProgramFiles) {
            return Some(r);
        }
        if let Ok(real) = safety::real_folders() {
            return safety::protected_reason(real, p, Group::ProgramFiles);
        }
        None
    }

    /// E1 to E7 for one folder: the exclusion that applies, or None.
    fn cheap(&mut self, root: RootKind, path: &Path, e: &disk::Entry) -> Option<(ExclReason, String)> {
        if let Some(why) = link_reason(e) {
            return Some((ExclReason::Link, why.into()));
        }
        let low = e.name.to_lowercase();
        if let Some(why) = self.protected(path) {
            return Some((ExclReason::Protected, clip(why)));
        }
        // `%LOCALAPPDATA%\Package Cache` (finding F1, docs/orphans.md): bootstrappers' installers, protected here until the whole product protects it
        if root == RootKind::Local && low == "package cache" {
            return Some((ExclReason::Protected, "the bootstrappers' package cache".into()));
        }
        if rules::known(root, &low) {
            return Some((ExclReason::Known, "Windows, a driver or a shared runtime (allow list)".into()));
        }
        match disk::owner(path) {
            None => return Some((ExclReason::Windows, "the owner cannot be read".into())),
            Some(sid) if sid == crate::force::TRUSTED_INSTALLER => return Some((ExclReason::Windows, "owned by TrustedInstaller".into())),
            Some(_) => {}
        }
        if let Some(why) = self.anchors.covering(path, None) {
            return Some((ExclReason::Owned, clip(why)));
        }
        let mut keys = vec![low.clone()];
        let short = e.short.to_lowercase();
        if !short.is_empty() && short != low {
            keys.push(short);
        }
        let mut hits: Vec<(Class, Src, String, Option<String>)> = Vec::new();
        for slot in keys.iter().filter_map(|k| self.index.slot(root, k)) {
            hits.extend(slot.hits.iter().map(|h| (h.src.class(), h.src, h.place.to_string(), h.token.as_deref().map(str::to_string))));
            if slot.overflow {
                // more hits than the index keeps: it counts as referenced
                hits.push((Class::Live, Src::Vendor, "too many references".into(), None));
            }
        }
        if let Some(h) = hits.iter().find(|h| h.0 == Class::Installed) {
            return Some((ExclReason::Installed, clip(format!("{}: {}", h.1.name(), h.2))));
        }
        if index::guid_of(&e.name).is_some_and(|g| self.guids.contains(&g)) {
            return Some((ExclReason::Installed, "a GUID Windows still knows (an Uninstall key, a product code or a dependency)".into()));
        }
        for h in hits.iter().filter(|h| matches!(h.0, Class::Live | Class::Vendor)) {
            if self.live(h.3.as_deref()) {
                return Some((ExclReason::Referenced, clip(format!("{}: {}", h.1.name(), h.2))));
            }
        }
        if let Some(h) = hits.iter().find(|h| h.0 == Class::Running) {
            return Some((ExclReason::Running, clip(h.2.to_string())));
        }
        None
    }
}

/// A folder no cheap rule removed.
struct Survivor {
    root: RootKind,
    path: PathBuf,
    name: String,
    own_ms: u64,
    short: String,
    children: Vec<String>,
}

fn is_saves(root: RootKind, children: &[String]) -> bool {
    root == RootKind::LocalLow || children.iter().any(|c| c.eq_ignore_ascii_case("saved"))
}

/// Records one excluded folder.
struct Excl {
    list: Vec<Excluded>,
    counts: HashMap<ExclReason, u32>,
    more: u32,
}

impl Excl {
    fn add(&mut self, root: RootKind, path: &Path, reason: ExclReason, detail: String) {
        *self.counts.entry(reason).or_insert(0) += 1;
        if self.list.len() < EXCLUDED_KEPT {
            self.list.push(Excluded { path: path.to_path_buf(), root, reason, detail });
        } else {
            self.more += 1;
        }
    }
}

fn lap(phases: &mut Vec<Phase>, t: &mut Instant, name: &str) {
    phases.push(Phase { name: name.into(), ms: t.elapsed().as_millis() as u64 });
    *t = Instant::now();
}

/// The search. Read only: it lists folders, reads registry places, task, WMI and package data and probes names; it never opens a file it is not told to
/// read (shortcuts and `.url` files only), never follows a link and never opens a cloud placeholder. `cancel` is checked between places and inside walks.
pub fn find(env: &Env, days: u32, cancel: &AtomicBool) -> OrphanReport {
    let started = Instant::now();
    let deadline = started + DEADLINE;
    let now_ms = crate::now_ms();
    let mut rep = OrphanReport {
        created_ms: now_ms,
        elapsed_ms: 0,
        days,
        elevated: crate::elevation::is_elevated(),
        complete: true,
        incomplete: vec![],
        roots: vec![],
        found: vec![],
        withheld: vec![],
        excluded: vec![],
        excluded_counts: vec![],
        excluded_more: 0,
        unchecked: vec![],
        who_unchecked: vec![],
        other_profiles: 0,
        phases: vec![],
        facts: vec![],
        error: None,
    };
    let mut t = Instant::now();
    let mut incomplete: Vec<&'static str> = Vec::new();
    let mut unchecked: HashMap<&'static str, u32> = HashMap::new();

    let roots = roots_of(env);
    let forms = forms_of(env, &roots);
    lap(&mut rep.phases, &mut t, "roots");

    // ---- the places, on reader threads; the main thread reads the programs, run records, shortcuts and processes ----
    let mut parts: Vec<Part> = Vec::new();
    let mut apps: Vec<InstalledApp> = Vec::new();
    let mut runs: (Vec<Run>, bool) = (Vec::new(), false);
    let mut links = disk::Links::default();
    let mut procs: (Vec<(Src, String, String)>, u32) = (Vec::new(), 0);
    let mut app_failed: Vec<&'static str> = Vec::new();
    let mut panicked = false;
    std::thread::scope(|s| {
        let hs = [
            s.spawn(|| read_who(env)),
            s.spawn(|| read_refs(env)),
            s.spawn(|| read_msi(env)),
            s.spawn(|| read_vendor(env, cancel)),
            s.spawn(|| read_uninstall(env)),
        ];
        (apps, app_failed) = read_apps(env);
        runs = read_runs(env);
        links = disk::links(&link_dirs(env));
        procs = read_processes();
        for h in hs {
            match h.join() {
                Ok(p) => parts.push(p),
                Err(_) => panicked = true,
            }
        }
    });
    if panicked {
        rep.error = Some("a place reader stopped unexpectedly".into());
        incomplete.push("references");
    }
    incomplete.extend(app_failed);
    if runs.1 {
        incomplete.push("runs");
    }
    lap(&mut rep.phases, &mut t, "places");
    if cancel.load(Ordering::Relaxed) {
        return finish(rep, incomplete, unchecked, started, Some("cancel"));
    }

    // ---- the index ----
    let mut index = Index::default();
    let mut guids: HashSet<String> = HashSet::new();
    for p in parts {
        incomplete.extend(p.failed);
        guids.extend(p.guids);
        rep.who_unchecked.extend(p.who);
        for (kind, n) in p.unchecked {
            *unchecked.entry(kind).or_insert(0) += n;
        }
        for (src, place, text) in p.texts {
            index.add(&forms, src, &place, &text);
        }
    }
    for (src, place, text) in procs.0 {
        index.add(&forms, src, &place, &text);
    }
    for (place, text) in &links.texts {
        index.add(&forms, Src::Shortcut, place, text);
    }
    *unchecked.entry("processes").or_insert(0) += procs.1;
    *unchecked.entry("placeholder").or_insert(0) += links.placeholders;
    *unchecked.entry("links").or_insert(0) += links.dir_errors + links.unreadable;
    let c = index.counts;
    let mut fact = |name: &str, value: usize| rep.facts.push(Fact { name: name.into(), value: value as u64 });
    fact("rootForms", forms.len());
    fact("texts", c.texts as usize);
    fact("rootHits", c.hits as usize);
    fact("indexKeys", index.keys());
    fact("prefixCut", c.prefix_cut as usize);
    fact("occurrenceCut", c.occurrence_cut as usize);
    fact("textTooLong", c.text_cut as usize);
    fact("runRecords", runs.0.len());
    fact("runRecordsExisting", runs.0.iter().filter(|r| r.exists).count());
    fact("runRecordsGone", runs.0.iter().filter(|r| r.gone).count());
    fact("programs", apps.len());
    fact("guids", guids.len());
    *unchecked.entry("textCut").or_insert(0) += c.text_cut + c.prefix_cut + c.occurrence_cut;
    lap(&mut rep.phases, &mut t, "index");

    let hints = hints_of(&apps);
    let anchors = anchors(env, &apps);
    let runs = Runs::new(runs.0);
    rep.other_profiles = other_profiles(env);
    lap(&mut rep.phases, &mut t, "programs");

    // ---- the folders: E1 to E7 in memory ----
    let mut judge = Judge { env, index: &index, guids: &guids, anchors: &anchors, probes: HashMap::new() };
    let mut excl = Excl { list: vec![], counts: HashMap::new(), more: 0 };
    let mut survivors: Vec<Survivor> = Vec::new();
    for (kind, root) in &roots {
        let mut children = 0u32;
        let mut entries = Vec::new();
        match disk::list_dir(root) {
            Ok(es) => entries = es,
            Err(_) => *unchecked.entry("cut").or_insert(0) += 1,
        }
        for e in entries {
            children += 1;
            if e.bad_name {
                *unchecked.entry("badName").or_insert(0) += 1;
                continue;
            }
            if !e.is_dir() && !e.is_link() {
                continue;
            }
            // Local\Programs is its own root, not a candidate of Local
            if *kind == RootKind::Local && e.name.eq_ignore_ascii_case("Programs") {
                continue;
            }
            if cancel.load(Ordering::Relaxed) {
                return finish(rep, incomplete, unchecked, started, Some("cancel"));
            }
            let path = root.join(&e.name);
            match judge.cheap(*kind, &path, &e) {
                Some((r, d)) => excl.add(*kind, &path, r, d),
                None => survivors.push(Survivor { root: *kind, path, name: e.name.clone(), own_ms: e.newest_ms(), short: e.short.clone(), children: vec![] }),
            }
        }
        rep.roots.push(OrphanRoot { kind: *kind, path: root.clone(), children });
    }
    lap(&mut rep.phases, &mut t, "judge");

    // ---- E9: a program of the folder still exists (memory and one listing) ----
    let mut left: Vec<Survivor> = Vec::new();
    for mut s in survivors {
        if cancel.load(Ordering::Relaxed) {
            return finish(rep, incomplete, unchecked, started, Some("cancel"));
        }
        let low = norm(&s.path);
        let short = (!s.short.is_empty()).then(|| format!("{}\\{}", parent_of(&low).unwrap_or(""), s.short.to_lowercase()));
        let spellings: Vec<&str> = std::iter::once(low.as_str()).chain(short.as_deref()).collect();
        let hit = runs.inside(&spellings).map(|r| format!("inside: {}", r.shown));
        let hit = hit.or_else(|| {
            s.children = disk::list_dir(&s.path).map(|es| es.into_iter().filter(|e| e.is_dir() && !e.bad_name).take(64).map(|e| e.name).collect()).unwrap_or_default();
            runs.named(rules::judged_name(&s.name), &s.children).map(|r| format!("name: {}", r.shown))
        });
        match hit {
            Some(d) => excl.add(s.root, &s.path, ExclReason::RanExists, clip(d)),
            None => left.push(s),
        }
    }
    lap(&mut rep.phases, &mut t, "ran");

    // ---- E8 and the facts: the light walk, largest root first ----
    let sizes: Vec<(RootKind, u32)> = rep.roots.iter().map(|r| (r.kind, r.children)).collect();
    left.sort_by_key(|s| std::cmp::Reverse(sizes.iter().find(|(k, _)| *k == s.root).map_or(0, |(_, n)| *n)));
    let lim = disk::Limits { now_ms, days, cap: disk::WALK_CAP, deadline, cancel };
    let shared_ok = rep.other_profiles > 0;
    let mut not_walked = 0u32;
    let total = left.len();
    for (i, s) in left.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return finish(rep, incomplete, unchecked, started, Some("cancel"));
        }
        if Instant::now() >= deadline {
            not_walked = (total - i) as u32;
            break;
        }
        match disk::walk_light(&s.path, s.own_ms, &lim) {
            disk::Walk::Fresh => excl.add(s.root, &s.path, ExclReason::Recent, format!("changed within {days} days")),
            disk::Walk::Cut(disk::CutWhy::Cancel) => return finish(rep, incomplete, unchecked, started, Some("cancel")),
            disk::Walk::Cut(disk::CutWhy::Deadline) => {
                not_walked = (total - i) as u32;
                break;
            }
            disk::Walk::Cut(why) => {
                *unchecked.entry("cut").or_insert(0) += 1;
                excl.add(s.root, &s.path, ExclReason::Recent, format!("not walked to the end ({why:?}): counted as recent"));
            }
            disk::Walk::Done(tree) => {
                let hname = rules::judged_name(&s.name);
                let hint: Option<Hint> = hints.of(hname);
                let gone = runs.gone(hname, &hints);
                let group = rules::group_of(hint.as_ref(), &gone, tree.files, tree.exes);
                let (ran_gone, ran_note) = match gone {
                    Gone::Yes(v) => (v, None),
                    Gone::Demoted(n) => (vec![], Some(n)),
                    Gone::No => (vec![], None),
                };
                rep.found.push(Orphan {
                    group,
                    size: tree.bytes,
                    files: tree.files,
                    exes: tree.exes,
                    newest_ms: tree.newest_ms,
                    uninstallers: tree.uninstallers,
                    saves: is_saves(s.root, &s.children),
                    shared: s.root.machine_wide() && shared_ok,
                    ran_gone,
                    ran_note,
                    weak_hint: hint.as_ref().is_some_and(|h| !h.strong),
                    hint: hint.map(|h| h.text),
                    path: s.path,
                    root: s.root,
                })
            }
        }
    }
    if not_walked > 0 {
        *unchecked.entry("deadline").or_insert(0) += not_walked;
        incomplete.push("deadline");
    }
    lap(&mut rep.phases, &mut t, "walk");

    rep.found.sort_by_key(|o| std::cmp::Reverse(o.size));
    rep.excluded = excl.list;
    rep.excluded_more = excl.more;
    let mut counts: Vec<ReasonCount> = excl.counts.into_iter().map(|(reason, count)| ReasonCount { reason, count }).collect();
    counts.sort_by_key(|c| c.reason);
    rep.excluded_counts = counts;
    finish(rep, incomplete, unchecked, started, None)
}

fn finish(mut rep: OrphanReport, mut incomplete: Vec<&'static str>, unchecked: HashMap<&'static str, u32>, started: Instant, cancelled: Option<&'static str>) -> OrphanReport {
    incomplete.extend(cancelled);
    let mut seen = HashSet::new();
    rep.incomplete = incomplete.into_iter().filter(|p| seen.insert(*p)).map(String::from).collect();
    rep.complete = rep.incomplete.is_empty();
    let mut u: Vec<OrphanUnchecked> = unchecked.into_iter().filter(|(_, n)| *n > 0).map(|(kind, count)| OrphanUnchecked { kind: kind.into(), count }).collect();
    u.sort_by(|a, b| a.kind.cmp(&b.kind));
    rep.unchecked = u;
    rep.elapsed_ms = started.elapsed().as_millis() as u64;
    rep
}

// ---------- the CSV (the measuring protocol, docs/orphans.md section 10) ----------

/// A CSV cell: control and bidi characters removed, and a leading `= + - @`, tab or CR gets a `'` (a spreadsheet would run it as a formula).
pub fn csv_cell(s: &str) -> String {
    let bad = |c: char| c.is_control() || matches!(c, '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let clean: String = s.chars().filter(|c| !bad(*c)).collect();
    let risky = |c: char| matches!(c, '=' | '+' | '-' | '@');
    let prefix = s.chars().next().is_some_and(|c| risky(c) || c == '\t' || c == '\r') || clean.chars().next().is_some_and(risky);
    let cell = if prefix { format!("'{clean}") } else { clean };
    format!("\"{}\"", cell.replace('"', "\"\""))
}

fn ymd(ms: u64) -> String {
    let z = (ms / 86_400_000) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

const CSV_COLS: [&str; 41] = [
    "kind", "root", "depth", "path", "name", "parent", "created", "lastWrite", "owner", "link", "protected", "allow", "trustedInstaller", "anchored",
    "anchorExact", "anchorInside", "anchoredBy", "installed", "refLive", "refDead", "vendorKey", "process", "refs", "nameHint", "vendorHint", "group",
    "ranExists", "ranGone", "goneNote", "guid", "uninstallers", "sizeMB", "files", "exes", "newest", "ageDays", "walkCut", "recall", "stage", "label", "note",
];

/// The report as the measuring script's CSV: one `cand` row per folder (the excluded ones with their stage, the survivors as `9-report` with their
/// group), then `meta` rows. Columns the product does not know are empty. `label` and `note` are the owner's.
pub fn csv(rep: &OrphanReport) -> String {
    let mut out = String::new();
    let line = |cells: &[String], out: &mut String| {
        out.push_str(&cells.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(","));
        out.push('\n');
    };
    line(&CSV_COLS.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &mut out);
    let row = |path: &Path, root: RootKind, set: &dyn Fn(&mut HashMap<&'static str, String>)| -> Vec<String> {
        let mut m: HashMap<&'static str, String> = HashMap::new();
        m.insert("kind", "cand".into());
        m.insert("root", root.csv_code().into());
        m.insert("depth", "1".into());
        m.insert("path", norm(path));
        m.insert("name", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        set(&mut m);
        CSV_COLS.iter().map(|c| m.remove(c).unwrap_or_default()).collect()
    };
    for x in &rep.excluded {
        let cells = row(&x.path, x.root, &|m| {
            m.insert("stage", x.reason.stage().into());
            let flag = match x.reason {
                ExclReason::Link => "link",
                ExclReason::Protected => "protected",
                ExclReason::Known => "allow",
                ExclReason::Windows => "trustedInstaller",
                ExclReason::Running => "process",
                _ => "",
            };
            if !flag.is_empty() {
                m.insert(flag, "1".into());
            }
            match x.reason {
                ExclReason::Owned => {
                    m.insert("anchored", "1".into());
                    m.insert("anchoredBy", x.detail.clone());
                }
                ExclReason::Installed => {
                    m.insert("installed", x.detail.clone());
                }
                ExclReason::Referenced => {
                    m.insert("refLive", x.detail.clone());
                    if x.detail.starts_with("vendorKey") {
                        m.insert("vendorKey", "1".into());
                    }
                }
                ExclReason::RanExists => {
                    m.insert("ranExists", x.detail.clone());
                }
                _ => {}
            }
            m.insert("refs", x.detail.clone());
        });
        line(&cells, &mut out);
    }
    for o in &rep.found {
        let cells = row(&o.path, o.root, &|m| {
            m.insert("stage", "9-report".into());
            m.insert("group", o.group.csv().into());
            if let Some(h) = &o.hint {
                m.insert(if o.weak_hint { "vendorHint" } else { "nameHint" }, h.clone());
            }
            m.insert("ranGone", o.ran_gone.join(" | "));
            m.insert("goneNote", o.ran_note.clone().unwrap_or_default());
            m.insert("uninstallers", o.uninstallers.len().to_string());
            m.insert("sizeMB", format!("{:.2}", o.size as f64 / 1_048_576.0));
            m.insert("files", o.files.to_string());
            m.insert("exes", o.exes.to_string());
            if o.newest_ms > 0 {
                m.insert("newest", ymd(o.newest_ms));
                m.insert("ageDays", (rep.created_ms.saturating_sub(o.newest_ms) / 86_400_000).to_string());
            }
        });
        line(&cells, &mut out);
    }
    let mut meta = |k: String, v: String| {
        out.push_str(&format!("\"meta\",{},{}\n", csv_cell(&k), csv_cell(&v)));
    };
    for r in &rep.roots {
        meta(format!("root:{}", r.kind.csv_code()), norm(&r.path));
        meta(format!("count:children:{}", r.kind.csv_code()), r.children.to_string());
    }
    for p in &rep.phases {
        meta(format!("ms:{}", p.name), p.ms.to_string());
    }
    for f in &rep.facts {
        meta(format!("count:{}", f.name), f.value.to_string());
    }
    for u in &rep.unchecked {
        meta(format!("count:{}", u.kind), u.count.to_string());
    }
    for c in &rep.excluded_counts {
        meta(format!("excluded:{}", c.reason.stage()), c.count.to_string());
    }
    meta("excluded:more".into(), rep.excluded_more.to_string());
    meta("machine:otherProfiles".into(), rep.other_profiles.to_string());
    meta("param:days".into(), rep.days.to_string());
    meta("complete".into(), u8::from(rep.complete).to_string());
    meta("incompletePlaces".into(), rep.incomplete.join(","));
    meta("elapsedMs".into(), rep.elapsed_ms.to_string());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_cells() {
        assert_eq!(csv_cell("plain"), "\"plain\"");
        assert_eq!(csv_cell("=cmd|' /c calc'!A1"), "\"'=cmd|' /c calc'!A1\"");
        assert_eq!(csv_cell("+1"), "\"'+1\"");
        assert_eq!(csv_cell("-1"), "\"'-1\"");
        assert_eq!(csv_cell("@sum"), "\"'@sum\"");
        assert_eq!(csv_cell("\tx"), "\"'x\"", "a tab leads: prefixed, then the control character is removed");
        assert_eq!(csv_cell("\rx"), "\"'x\"");
        assert_eq!(csv_cell("a\u{202E}b\u{0007}c\n d"), "\"abc d\"", "bidi and control characters are removed");
        assert_eq!(csv_cell("\u{200E}=x"), "\"'=x\"", "a formula hidden behind a bidi mark");
        assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_cell("c:\\a-b"), "\"c:\\a-b\"");
    }

    #[test]
    fn dates() {
        assert_eq!(ymd(0), "1970-01-01");
        assert_eq!(ymd(1_000_000_000_000), "2001-09-09");
        assert_eq!(ymd(1_797_033_600_000), "2026-12-12");
    }

    fn orphan(group: OrphanGroup) -> Orphan {
        Orphan {
            path: PathBuf::from(r"C:\x"),
            root: RootKind::Roaming,
            group,
            size: 1,
            files: 1,
            exes: 0,
            newest_ms: 0,
            uninstallers: vec![],
            saves: false,
            shared: false,
            ran_gone: vec![],
            ran_note: None,
            hint: None,
            weak_hint: false,
        }
    }

    fn report(complete: bool) -> OrphanReport {
        OrphanReport {
            created_ms: 0,
            elapsed_ms: 0,
            days: 30,
            elevated: false,
            complete,
            incomplete: if complete { vec![] } else { vec!["msi".into()] },
            roots: vec![],
            found: [OrphanGroup::Gone, OrphanGroup::Hint, OrphanGroup::Empty, OrphanGroup::Binaries, OrphanGroup::None].into_iter().map(orphan).collect(),
            withheld: vec![],
            excluded: vec![],
            excluded_counts: vec![],
            excluded_more: 0,
            unchecked: vec![],
            who_unchecked: vec![],
            other_profiles: 0,
            phases: vec![],
            facts: vec![],
            error: None,
        }
    }

    #[test]
    fn incomplete_hides_a_and_b() {
        let groups = |r: &OrphanReport| r.found.iter().map(|o| o.group).collect::<Vec<_>>();
        let full = report(true).shown(true);
        assert_eq!(full.found.len(), 5);
        assert!(full.withheld.is_empty());
        let inc = report(false).shown(true);
        assert_eq!(groups(&inc), vec![OrphanGroup::Hint, OrphanGroup::Empty], "C and D stay");
        assert_eq!(inc.withheld.iter().map(|c| c.count).sum::<u32>(), 3);
        let before_ship = report(true).shown(false);
        assert_eq!(groups(&before_ship), vec![OrphanGroup::Gone, OrphanGroup::Hint, OrphanGroup::Empty], "B and B2 are a count until the ship condition");
        assert_eq!(before_ship.withheld.len(), 2);
    }

    #[test]
    fn report_round_trips_as_json() {
        let r = report(true);
        let j = serde_json::to_string(&r).unwrap();
        assert!(j.contains("\"complete\":true") && j.contains("\"group\":\"gone\"") && j.contains("\"root\":\"roaming\""));
        assert_eq!(serde_json::from_str::<OrphanReport>(&j).unwrap(), r);
    }
}
