//! Leftover scan: install-dir anchor, candidate collection from evidence, hard blocks, scoring -> Plan.
//! Read-only: registry opens use KEY_READ, files are inspected through metadata and `FILE_READ_ATTRIBUTES`.
use crate::command::{parse_uninstall, split_command};
use crate::env::Env;
use crate::inventory::icon_path;
use crate::model::*;
use crate::ops::target_key;
use crate::paths::{self, file_id, has_doc_ext, is_canonical, is_drive_root, is_inside, is_local_abs, is_reparse, norm, same_or_inside};
use crate::registry::{self, read_string};
use crate::safety::*;
use crate::sysobj;
use crate::trace::{self, value_print};
use crate::{Result, now_ms, shortcuts};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use winreg::enums::*;

// shortcut: MSI apps with an empty InstallLocation get program-file leftovers only through the Windows Installer manifest (component
// folders, docs/msi.md); their other folders are not derived.
// shortcut: install dirs given as 8.3, trailing-dot, junction or SUBST paths are rejected, so those apps get no
// file leftovers; accept the alias when its canonical form is fully verified, if users hit it.

pub(crate) const STOP_NAMES: &[&str] = &[
    "app", "application", "program", "programs", "setup", "tools", "update", "updater", "common", "shared", "runtime", "driver", "drivers",
    "microsoft", "windows", "data", "temp", "cache", "user", "users", "documents", "desktop", "system",
];
const ARCH_TOKENS: &[&str] = &["x64", "x86", "64-bit", "32-bit", "amd64"];
const PUBLISHER_SUFFIXES: &[&str] = &[", inc.", " inc.", " llc", " ltd.", " gmbh", " corporation", " corp."];

pub(crate) fn usable_name(s: &str) -> bool {
    let low = s.to_lowercase();
    s.chars().count() >= 3
        && !STOP_NAMES.contains(&low.as_str())
        && !s.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        && s != "."
        && s != ".."
        && !s.ends_with('.')
        && !s.ends_with(' ')
}

fn is_version_token(t: &str) -> bool {
    let t = t.strip_prefix(['v', 'V']).unwrap_or(t);
    !t.is_empty() && t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || c == '.')
}

fn push_unique(v: &mut Vec<String>, s: String) {
    if usable_name(&s) && !v.iter().any(|x| x.to_lowercase() == s.to_lowercase()) {
        v.push(s);
    }
}

/// Product names: the trimmed display name plus a variant without trailing `( ... )` groups, versions and arch tokens.
pub fn name_variants(display: &str) -> Vec<String> {
    let full = display.trim().to_string();
    let mut s = full.clone();
    loop {
        let t = s.trim_end().to_string();
        if t.ends_with(')')
            && let Some(i) = t.rfind('(')
        {
            s = t[..i].to_string();
            continue;
        }
        match t.rsplit_once(char::is_whitespace) {
            Some((head, last)) if is_version_token(last) || ARCH_TOKENS.contains(&last.to_lowercase().as_str()) => s = head.to_string(),
            _ => {
                s = t;
                break;
            }
        }
    }
    let mut out = Vec::new();
    push_unique(&mut out, full);
    push_unique(&mut out, s);
    out
}

/// Publisher names: trimmed, plus a variant without a trailing company suffix.
pub fn publisher_variants(p: &str) -> Vec<String> {
    let full = p.trim().to_string();
    let low = full.to_lowercase();
    let mut out = Vec::new();
    push_unique(&mut out, full.clone());
    for suf in PUBLISHER_SUFFIXES {
        if low.ends_with(suf) {
            push_unique(&mut out, full[..full.len() - suf.len()].trim_end_matches(',').trim().to_string());
        }
    }
    out
}

fn eq_any(s: &str, variants: &[String]) -> bool {
    variants.iter().any(|v| v.to_lowercase() == s.to_lowercase())
}

/// (publisher, name) pairs for settings locations `<root>\<name>` and `<root>\<publisher>\<name>`, every name variant.
/// The same pairs name the target's candidates and other apps' anchors.
pub(crate) fn name_pairs(app: &InstalledApp) -> Vec<(Option<String>, String)> {
    pairs_of(&name_variants(&app.display_name), app.publisher.as_deref())
}

/// The pairs for explicit name variants (a forced target carries its own, see `force::search_names`).
fn pairs_of(names: &[String], publisher: Option<&str>) -> Vec<(Option<String>, String)> {
    let pubs = publisher.map(publisher_variants).unwrap_or_default();
    let mut v: Vec<(Option<String>, String)> = names.iter().map(|n| (None, n.clone())).collect();
    v.extend(pubs.iter().flat_map(|p| names.iter().map(move |n| (Some(p.clone()), n.clone()))));
    v
}

pub(crate) fn data_dir(root: &Path, p: Option<&str>, n: &str) -> PathBuf {
    p.map_or_else(|| root.join(n), |p| root.join(p).join(n))
}

/// None when the first component is a reserved vendor key (Microsoft, Classes, ...).
pub(crate) fn data_key(root: &RegPath, p: Option<&str>, n: &str) -> Option<RegPath> {
    let first = p.unwrap_or(n);
    (!RESERVED_SOFTWARE.contains(&first.to_lowercase().as_str())).then(|| p.map_or_else(|| root.child(n), |p| root.child(p).child(n)))
}

pub(crate) fn ev(code: EvidenceCode, points: i32, detail: impl Into<String>) -> Evidence {
    Evidence { code, points, detail: detail.into() }
}

pub(crate) fn is_microsoft(publisher: Option<&str>) -> bool {
    // `publisher_variants` drops "microsoft" as a stop name, so the suffixes are stripped here.
    publisher.is_some_and(|p| {
        let low = p.trim().to_lowercase();
        let base = PUBLISHER_SUFFIXES.iter().find_map(|s| low.strip_suffix(s)).unwrap_or(&low);
        base.trim_end_matches(',').trim() == "microsoft"
    })
}

/// Microsoft in any language the uninstall entries use ("Корпорация Майкрософт" on a Russian Windows), for the places that EXCLUDE Microsoft
/// programs (look-alike folders, installed together). The allow list of Microsoft keys keeps the English-only `is_microsoft`, so a localized name
/// never opens a reserved key (fail closed).
// shortcut: Russian only besides English; upgrade: more languages when an entry in one is seen.
pub(crate) fn is_microsoft_any(publisher: Option<&str>) -> bool {
    is_microsoft(publisher) || publisher.is_some_and(|p| matches!(p.trim().to_lowercase().as_str(), "корпорация майкрософт" | "майкрософт"))
}

pub(crate) fn is_package(app: &InstalledApp) -> bool {
    app.package.is_some() || app.id.starts_with(crate::msix::ID_PREFIX)
}

/// Whether a name variant of the app equals an owner name of the entry (case-insensitive).
fn owns_ms(app: &InstalledApp, e: &MsProduct) -> bool {
    name_variants(&app.display_name).iter().any(|n| e.owners.iter().any(|o| o.eq_ignore_ascii_case(n)))
}

/// The allow-list entry (docs/safety.md, "Microsoft products") whose key this program may leave behind: a Win32 entry published by Microsoft, never a
/// package or a forced removal, whose name is an owner name of the entry.
pub(crate) fn ms_entry_of(app: &InstalledApp) -> Option<&'static MsProduct> {
    if is_package(app) || app.id.starts_with(crate::force::ID_PREFIX) || !is_microsoft(app.publisher.as_deref()) {
        return None;
    }
    MS_PRODUCTS.iter().find(|e| owns_ms(app, e))
}

/// Other apps' anchors: install dir, uninstaller exe and icon (canonical where they exist), plus their existing settings
/// folders and Software keys under the same name rule as sections E/F, including the version-free variant.
// shortcut: a stale entry of an older version of the same product also blocks the target's version-free settings (fail closed).
pub fn anchors_of(env: &Env, others: &[InstalledApp]) -> Anchors {
    // Every push below depends only on the one program and the environment: contiguous chunks on scoped threads, joined in chunk order, give the vectors the
    // sequential loop gives (measured: 102 ms per scan on 300 other rows, 43-51 ms with the threads). A short list is not worth a thread.
    let threads = if others.len() < 32 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) };
    anchors_in(env, others, threads)
}

/// `anchors_of` on `threads` threads; the result does not depend on the count (`anchors_threads_equal_sequential`).
fn anchors_in(env: &Env, others: &[InstalledApp], threads: usize) -> Anchors {
    if threads <= 1 || others.len() < 2 {
        return anchors_seq(env, others);
    }
    let parts: Vec<Anchors> = std::thread::scope(|s| {
        let workers: Vec<_> = others.chunks(others.len().div_ceil(threads)).map(|chunk| s.spawn(move || anchors_seq(env, chunk))).collect();
        workers.into_iter().map(|w| w.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
    });
    let mut a = Anchors::default();
    for p in parts {
        a.dirs.extend(p.dirs);
        a.files.extend(p.files);
        a.data_dirs.extend(p.data_dirs);
        a.keys.extend(p.keys);
        a.derived_dirs.extend(p.derived_dirs);
        a.names.extend(p.names);
        for (name, owner) in p.vendors {
            a.vendors.entry(name).or_insert(owner);
        }
    }
    a
}

/// Registry components can end in a dot ("Vendor Inc."), so keep the original spelling too.
pub(crate) fn vendor_names(app: &InstalledApp) -> impl Iterator<Item = String> + '_ {
    name_variants(&app.display_name).into_iter()
        .chain(app.publisher.as_deref().map(publisher_variants).unwrap_or_default())
        .chain(std::iter::once(app.display_name.clone()))
        .chain(app.publisher.clone())
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
}

fn anchors_seq(env: &Env, others: &[InstalledApp]) -> Anchors {
    let mut a = Anchors::default();
    for o in others {
        a.names.push(crate::lookalike::Other::of(o));
        for name in vendor_names(o) {
            a.vendors.entry(name).or_insert_with(|| crate::references::clean(&o.display_name));
        }
        if let Some(d) = o.install_location.as_deref().filter(|d| is_local_abs(d)) {
            a.dirs.push(canon_if_exists(d));
        }
        if let Some(l) = o.uninstall_string.as_deref().and_then(|s| parse_uninstall(s, &env.folders.system_dir, o.product_code.as_deref()).ok()) {
            a.files.push(canon_if_exists(&l.exe));
            // No InstallLocation: the uninstaller's folder when the icon sits beside it, as `find_anchor` does for the target.
            // shortcut: an app with neither InstallLocation nor such a folder is not seen by the reference rule; widen the
            // derivation (icon folder, Run or App Paths entries) if a lab run or a user report shows one slipping through.
            if o.install_location.as_deref().is_none_or(|d| d.as_os_str().is_empty())
                && let Some(p) = l.exe.parent()
                && icon_path(o).as_deref().and_then(Path::parent).is_some_and(|ip| norm(ip) == norm(p))
                && is_local_abs(p)
                && !is_inside(p, &env.folders.windows_dir)
            {
                a.derived_dirs.push(canon_if_exists(p));
            }
        }
        if let Some(i) = icon_path(o).filter(|i| is_local_abs(i)) {
            a.files.push(canon_if_exists(&i));
        }
        // A Store or MSIX package owns its installed folder (docs/store-apps.md, D4): a registry text that points into it is another app's.
        // The external folder of a sparse package is not an anchor: it can be a broad folder the owning program shares.
        if let Some(d) = o.package.as_ref().and_then(|p| p.installed_path.as_deref()).filter(|d| is_local_abs(d)) {
            a.dirs.push(canon_if_exists(d));
        }
        // Another app's Uninstall entry is its key too: a trace could otherwise propose it.
        a.keys.extend(o.sources.iter().cloned());
        if let Some(e) = ms_entry_of(o) {
            a.keys.extend(env.software_roots.iter().map(|r| r.child("Microsoft").child(e.key)).filter(registry::exists));
        }
        for (p, n) in name_pairs(o) {
            a.data_dirs.extend(env.folders.app_data.iter().map(|r| data_dir(r, p.as_deref(), &n)).filter(|d| paths::present(d)));
            a.keys.extend(env.software_roots.iter().filter_map(|r| data_key(r, p.as_deref(), &n)).filter(registry::exists));
        }
    }
    a
}

/// The folder a program is seen through when it has no confirmed install folder of its own: its InstallLocation, else its uninstaller's folder when
/// the icon sits beside it (outside the Windows folder), as `anchors_of` derives it. Used by `ops::others` for the sparse-package exclusion.
pub(crate) fn own_folder(env: &Env, app: &InstalledApp) -> Option<PathBuf> {
    own_folder_raw(env, app).map(|d| canon_if_exists(&d))
}

/// `own_folder` as the program wrote it, before any junction, symlink or 8.3 name is resolved: what a gate such as `dir_problem` must judge (judged
/// after resolving, an alias in the raw path passes as its target).
pub(crate) fn own_folder_raw(env: &Env, app: &InstalledApp) -> Option<PathBuf> {
    if let Some(d) = app.install_location.as_deref().filter(|d| !d.as_os_str().is_empty()) {
        return is_local_abs(d).then(|| d.to_path_buf());
    }
    let l = app.uninstall_string.as_deref().and_then(|s| parse_uninstall(s, &env.folders.system_dir, app.product_code.as_deref()).ok())?;
    let p = l.exe.parent()?;
    (icon_path(app).as_deref().and_then(Path::parent).is_some_and(|ip| norm(ip) == norm(p)) && is_local_abs(p) && !is_inside(p, &env.folders.windows_dir)).then(|| p.to_path_buf())
}

/// The folder a package's references are looked for in (docs/store-apps.md, section 7): its installed folder, except for a development-mode package
/// (that folder is the developer's own). Never a removal anchor: nothing inside a package's own folders is ever a candidate.
pub(crate) fn package_root(app: &InstalledApp) -> Option<PathBuf> {
    package_reference_dir(app, false)
}

fn package_reference_dir(app: &InstalledApp, dry_run: bool) -> Option<PathBuf> {
    let p = app.package.as_ref().filter(|p| !p.dev_mode)?;
    // Only a preview may read references for an exact framework row. Operations still require a family id.
    if crate::msix::family_of_id(&app.id).is_none() {
        let exact = dry_run && p.framework && app.id.strip_prefix(crate::msix::ID_PREFIX) == Some(p.full_name.as_str())
            && crate::msix::family_of(&p.full_name).as_ref() == Some(&p.family_name);
        if !exact {
            return None;
        }
    }
    p.installed_path.clone().filter(|d| is_local_abs(d) && !is_drive_root(d))
}

struct Anchor {
    dir: Option<PathBuf>,
    status: DirStatus,
    corroborated: bool,
}

fn rejected(dir: &Path, reason: impl Into<String>) -> Anchor {
    Anchor { dir: Some(dir.to_path_buf()), status: DirStatus::Rejected { reason: reason.into() }, corroborated: false }
}

/// Why `d` cannot be taken as a program's install folder, if it cannot (the gate of a registry InstallLocation, also used by
/// `force::check`).
pub(crate) fn dir_problem(env: &Env, d: &Path, anchors: &Anchors) -> Option<String> {
    if !is_local_abs(d) {
        return Some("not a local absolute path".into());
    }
    if is_drive_root(d) {
        return Some("drive root".into());
    }
    match real_folders() {
        Err(e) => return Some(format!("cannot verify: {e}")),
        Ok(real) => {
            if let Some(why) = protected_reason(real, d, Group::ProgramFiles) {
                return Some(why);
            }
        }
    }
    if let Some(why) = protected_reason(&env.folders, d, Group::ProgramFiles) {
        return Some(why);
    }
    if !is_canonical(d) {
        return Some("alias: 8.3 name, trailing dot or space, junction, symlink or SUBST in the path".into());
    }
    if is_reparse(d).unwrap_or(false) {
        return Some("reparse point".into());
    }
    if anchors.dirs.iter().any(|o| norm(o) == norm(d)) {
        return Some("another program has the same install folder".into());
    }
    if std::env::current_exe().ok().is_some_and(|e| same_or_inside(&e, d)) {
        return Some("contains Uniinstaller itself".into());
    }
    None
}

/// The install folder of a launcher game (docs/launchers.md, D11): never derived from `steam.exe`'s folder (that is the Steam root), never
/// corroborated, taken from InstallLocation or from the acf, and refused when the two disagree, when it is a Steam library folder or when another
/// game of the library names it too.
fn steam_anchor(env: &Env, app: &InstalledApp, l: &Launch, id: &str, anchors: &Anchors) -> Anchor {
    let loc = app.install_location.as_deref().filter(|d| !d.as_os_str().is_empty());
    let from_acf = l.launcher.as_ref().and_then(|g| g.install_dir.as_deref());
    let d = match (loc, from_acf) {
        (Some(a), Some(b)) if norm(a) != norm(b) => return rejected(a, "Steam names another folder for this game"),
        (Some(d), _) | (None, Some(d)) => d,
        (None, None) => return Anchor { dir: None, status: DirStatus::NotSet {}, corroborated: false },
    };
    if let Some(why) = dir_problem(env, d, anchors) {
        return rejected(d, why);
    }
    // the root, every library and its `common` folder: equal to the folder or inside it
    let root = crate::launcher::root(l);
    let mut walls: Vec<PathBuf> = root.map(Path::to_path_buf).into_iter().collect();
    let libs = root.and_then(|r| crate::launcher::libraries(r).ok()).unwrap_or_default().into_iter().chain(l.launcher.as_ref().map(|g| g.library.clone()));
    for lib in libs {
        walls.extend(lib.parent().map(Path::to_path_buf));
        walls.push(lib.join("common"));
        walls.push(lib);
    }
    if walls.iter().any(|w| same_or_inside(w, d)) {
        return rejected(d, "a Steam library folder, not a game's");
    }
    if let Some(why) = crate::launcher::install_dir_problem(d, l.launcher.as_ref().map(|g| g.library.as_path()), id) {
        return rejected(d, why);
    }
    Anchor { dir: Some(d.to_path_buf()), status: DirStatus::Confirmed {}, corroborated: false }
}

/// The folder `find_anchor` puts through its gates for a program that is not a launcher game: its InstallLocation, else the uninstaller's folder when the icon
/// sits beside it (outside the Windows folder). `prefetch` guesses the confirmed folder with it, so the guess and the choice cannot drift apart.
fn anchor_candidate(env: &Env, app: &InstalledApp, launch: Option<&Launch>) -> Option<PathBuf> {
    if let Some(d) = app.install_location.as_deref().filter(|d| !d.as_os_str().is_empty()) {
        return Some(d.to_path_buf());
    }
    let icon = icon_path(app);
    launch.and_then(|l| l.exe.parent()).filter(|p| icon.as_deref().and_then(Path::parent).is_some_and(|ip| norm(ip) == norm(p)) && !is_inside(p, &env.folders.windows_dir)).map(Path::to_path_buf)
}

/// The code of the plan's folder status for a leftovers-only operation (`ops::begin_leftovers`) whose program folder is still on disk: the uninstaller did not
/// run, so that folder is never confirmed and no row inside it is offered (the user goes to "Удалить по пути").
pub const LEFTOVERS_FOLDER_PRESENT: &str = "LEFTOVERS_FOLDER_PRESENT";

/// Whether a folder of the program is still on disk in a leftovers-only operation: the folder `find_anchor` would take, or the folder the missing uninstaller
/// sat in (a trusted install journal is used only when the program's files are gone).
pub(crate) fn leftovers_folder_present(env: &Env, app: &InstalledApp, launch: &Launch) -> bool {
    let real = |d: &Path| is_local_abs(d) && !is_drive_root(d) && paths::present(d);
    anchor_candidate(env, app, Some(launch)).is_some_and(|d| real(&d)) || launch.exe.parent().is_some_and(real)
}

fn find_anchor(env: &Env, app: &InstalledApp, launch: Option<&Launch>, anchors: &Anchors, leftovers_only: bool) -> Anchor {
    if let Some(l) = launch
        && let Some(id) = crate::launcher::steam_id(l)
    {
        return steam_anchor(env, app, l, &id, anchors);
    }
    let icon = icon_path(app);
    let Some(dir) = anchor_candidate(env, app, launch) else { return Anchor { dir: None, status: DirStatus::NotSet {}, corroborated: false } };
    let d = dir.as_path();
    if let Some(why) = dir_problem(env, d, anchors) {
        return rejected(d, why);
    }
    // no uninstaller ran: a folder that is still there is not the program's confirmed folder (an absent one gives the rows of any finished uninstall)
    if leftovers_only && paths::present(d) {
        return rejected(d, LEFTOVERS_FOLDER_PRESENT);
    }
    let corroborated = launch.and_then(|l| l.exe.parent()).is_some_and(|p| norm(p) == norm(d)) || icon.as_deref().and_then(Path::parent).is_some_and(|p| norm(p) == norm(d));
    Anchor { dir: Some(d.to_path_buf()), status: DirStatus::Confirmed {}, corroborated }
}

/// Re-run the same folder gates for an integrated registry row at apply, including Steam's live library checks.
pub(crate) fn confirmed_again(ctx: &Ctx, op: &Operation) -> bool {
    if op.forced.is_none() && op.native.is_none() {
        return false;
    }
    let missing = op.native.as_ref().is_some_and(|n| n.uninstaller_missing);
    let anchor = find_anchor(ctx.env, ctx.app, ctx.launch, ctx.anchors, missing);
    matches!(anchor.status, DirStatus::Confirmed {})
        && anchor.dir.as_deref() == ctx.install_dir
        && op.forced.as_ref().is_none_or(|f| f.folder.as_deref() == ctx.install_dir)
}

/// Whether a shortcut target is, or lies inside, `d`, as written or canonical.
pub(crate) fn target_in(target: &Path, d: &Path) -> bool {
    same_or_inside(target, d) || same_or_inside(&canon_if_exists(target), d)
}

/// Shortcuts (Start Menu to depth 4, desktops to depth 1) whose target is, or lies inside, `d`: (the `.lnk`, its target).
pub(crate) fn links_into(env: &Env, d: &Path) -> Vec<(PathBuf, PathBuf)> {
    link_targets(env).into_iter().filter(|(_, target)| target_in(target, d)).collect()
}

/// Every shortcut (Start Menu to depth 4, desktops to depth 1) whose path is UTF-8 and whose target resolves: (the `.lnk`, its target).
fn link_targets(env: &Env) -> Vec<(PathBuf, PathBuf)> {
    let mut links = shortcuts::list_links(&env.folders.start_menu, 4);
    links.extend(shortcuts::list_links(&env.folders.desktops, 1));
    // One COM apartment for the whole loop: `resolve`'s own guard then only counts up and down instead of starting and stopping COM for every
    // link (measured: 155 links in 414-502 ms before, 60-63 ms with this guard, the same targets).
    let _com = shortcuts::ComGuard::new();
    links.into_iter().filter(|lnk| lnk.to_str().is_some()).filter_map(|lnk| shortcuts::resolve(&lnk).map(|target| (lnk, target))).collect()
}

/// The reads of a scan that do not depend on the other programs, started as soon as the request knows its program, so they run while `others` and
/// `anchors_of` run (docs/research-results.md, section 12). Each is the call the scan would make itself; a read the scan does not need or whose input differs
/// from the guess is dropped (its thread only reads and ends on its own) and the scan reads again, so a wrong guess costs time only. One per request:
/// nothing is kept across requests and nothing is read before the uninstaller has finished (`scan_leftovers` starts it after its live-entry check).
#[derive(Default)]
pub(crate) struct Prefetch {
    /// Only after the operation's live entry check. Previews and installer rehearsals never start it.
    pub(crate) mentions: Option<crate::mentions::review::Review>,
    tasks: Option<std::thread::JoinHandle<std::io::Result<Vec<sysobj::Task>>>>,
    /// The folder the references were started for, and the read.
    refs: Option<(PathBuf, std::thread::JoinHandle<References>)>,
    /// Every shortcut with its target and the target's canonical form (what `target_in` compares).
    links: Option<std::thread::JoinHandle<Vec<(PathBuf, PathBuf, PathBuf)>>>,
    live: Option<std::thread::JoinHandle<Result<crate::msi::Live>>>,
    /// The look-alike folder listing (docs/lookalike-names.md), started only for a program that gets rows.
    lookalikes: Option<std::thread::JoinHandle<Vec<crate::lookalike::Entry>>>,
}

impl Prefetch {
    /// Keep a cancelled dry run's worker permit until the Windows reads it already started have finished.
    pub(crate) fn finish_preview(self) {
        debug_assert!(self.live.is_none() && self.mentions.is_none());
        if let Some(worker) = self.tasks { let _ = worker.join(); }
        if let Some((_, worker)) = self.refs { let _ = worker.join(); }
        if let Some(worker) = self.links { let _ = worker.join(); }
        if let Some(worker) = self.lookalikes { let _ = worker.join(); }
    }
}

/// Starts the prefetch for a scan of `app`: the tasks and shortcuts when the scan can have a folder to look into (the guess below, or a forced target), the
/// references for the guessed folder, the Windows Installer registrations when the operation has a manifest.
// shortcut: the folder is guessed before the gates run (a package's root, else `anchor_candidate`, never for a launcher game or a forced target), so a
// rejected folder is read for nothing; upgrade: none, it costs time only and the scan reads again when the guess is not its folder.
pub(crate) fn prefetch(env: &Env, app: &InstalledApp, launch: Option<&Launch>, forced: Option<&Forced>, msi: Option<&MsiManifest>) -> Prefetch {
    fn start<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<std::thread::JoinHandle<T>> {
        std::thread::Builder::new().spawn(f).ok()
    }
    let steam = launch.is_some_and(|l| crate::launcher::steam_id(l).is_some());
    let guess = package_root(app).or_else(|| if forced.is_none() && !steam { anchor_candidate(env, app, launch).filter(|d| is_local_abs(d) && !is_drive_root(d)) } else { None });
    let folder = guess.is_some() || forced.is_some();
    let mut pre = Prefetch::default();
    if folder {
        let e = env.clone();
        pre.tasks = start(move || sysobj::tasks(&e));
        let e = env.clone();
        pre.links = start(move || link_targets(&e).into_iter().map(|(l, t)| { let c = canon_if_exists(&t); (l, t, c) }).collect());
    }
    if let Some(g) = guess {
        let e = env.clone();
        let t = g.clone();
        pre.refs = start(move || crate::references::find(&e, &t, true)).map(|job| (g, job));
    }
    if let Some(m) = msi {
        let (e, m) = (env.clone(), m.clone());
        pre.live = start(move || crate::msi::Live::read(&e, &m));
    }
    if crate::lookalike::eligible(app, forced.is_some()) {
        let e = env.clone();
        pre.lookalikes = start(move || crate::lookalike::listing(&e));
    }
    pre
}

pub(crate) fn review_prefetch(env: &Env, op: &Operation) -> Prefetch {
    let mut pre = prefetch(env, &op.app, Some(&op.launch), op.forced.as_ref(), op.msi.as_ref());
    pre.mentions = crate::mentions::review::Review::start(env, op, pre.refs.as_ref().map(|(dir, _)| dir.as_path()));
    pre
}

/// Evaluation context shared by scan and apply, so both apply identical rules.
pub struct Ctx<'a> {
    pub env: &'a Env,
    pub app: &'a InstalledApp,
    pub launch: Option<&'a Launch>,
    /// The confirmed install dir only.
    pub install_dir: Option<&'a Path>,
    /// The folder a package's references are judged against (`package_root`); None for every registry program. Never a zone or a removal anchor.
    pub ref_dir: Option<&'a Path>,
    pub anchors: &'a Anchors,
    pub data_volume: std::result::Result<u32, String>,
    /// The Windows Installer rule of an operation with a manifest (docs/msi.md); None for previews and other operations.
    pub msi: Option<&'a crate::msi::Live>,
    /// Other apps' folders as `referenced_in` matches them, built on first use: anchors, folders and install dir are fixed per context.
    pub theirs: std::cell::OnceCell<Vec<(PathBuf, String)>>,
}

impl Ctx<'_> {
    /// The folder services, tasks and file-type shells must refer to: the confirmed install folder, else a package's reference folder.
    pub(crate) fn refs_dir(&self) -> Option<&Path> {
        self.install_dir.or(self.ref_dir)
    }

    pub(crate) fn theirs(&self) -> &[(PathBuf, String)] {
        self.theirs.get_or_init(|| self.anchors.theirs(&self.env.folders, self.install_dir))
    }
}

pub struct Eval {
    pub blocks: Vec<Block>,
    pub ident: Ident,
    pub size: u64,
    pub user_data: bool,
}

/// The detail of an `OtherVolume` block: the object lies on another drive that is not a local NTFS volume (a network drive, exFAT, ReFS). Never liftable.
pub const NOT_LOCAL_NTFS: &str = "NOT_LOCAL_NTFS";

/// Volume serial of the primary store holding `data_dir` and the journal.
// shortcut: legacy no-copy deletion needs local NTFS. New secondary backups require fixed NTFS, pending separate tests of other media.
pub fn data_volume(env: &Env) -> std::result::Result<u32, String> {
    let mut p = env.data_dir.clone();
    while paths::absent(&p) {
        p = p.parent().ok_or("data dir has no existing ancestor")?.to_path_buf();
    }
    file_id(&p).map(|i| i.volume).map_err(|e| e.to_string())
}

/// A record is one choice (docs/package-managers.md): a member stays ticked only when every member of its record is unblocked, so the default apply never
/// meets a record it must refuse as `MANAGER_RECORD_SPLIT`.
pub(crate) fn untick_blocked_records(candidates: &mut [Candidate]) {
    let blocked: HashSet<String> = candidates.iter().filter(|c| c.tier == Tier::Blocked).filter_map(|c| c.together.clone()).collect();
    for c in candidates.iter_mut().filter(|c| c.together.as_ref().is_some_and(|t| blocked.contains(t))) {
        c.selected = false;
    }
}

/// Evidence that makes a far `TraceCreated` more than a background writer: any positive evidence but the trace itself and a look-alike name (defence in depth:
/// a look-alike row never lifts another's score).
fn heuristic(evidence: &[Evidence]) -> bool {
    evidence.iter().any(|x| x.points > 0 && !matches!(x.code, EvidenceCode::TraceCreated | EvidenceCode::Lookalike))
}

fn block(code: BlockCode, detail: impl Into<String>) -> Block {
    Block { code, detail: detail.into(), path: None }
}

fn unverifiable(mut blocks: Vec<Block>, why: impl std::fmt::Display) -> Eval {
    blocks.push(block(BlockCode::Unverifiable, why.to_string()));
    Eval { blocks, ident: Ident::None {}, size: 0, user_data: false }
}

/// All hard blocks plus the identity snapshot for one target. Any failure fails closed (`Unverifiable`).
/// The extra rule for `Software\Microsoft\<product>` keys of the allow list (`ms_key_rule`); empty for every other key.
fn ms_key_problem(ctx: &Ctx, key: &RegPath) -> Vec<Block> {
    let Some(e) = ctx.env.software_roots.iter().find_map(|r| key.below(r).filter(|c| c.len() == 2 && c[0] == "microsoft").and_then(|c| ms_product(&c[1]))) else {
        return vec![];
    };
    let entry_matches = owns_ms(ctx.app, e);
    let mut blocker = None;
    if entry_matches {
        for f in e.blocking_packages {
            match crate::msix::registered(ctx.env, f) {
                Ok(None) => {}
                Ok(Some(_)) => {
                    blocker = Some(*f);
                    break;
                }
                Err(err) => return vec![block(BlockCode::Unverifiable, format!("cannot read the package {f}: {err}"))],
            }
        }
    }
    let has_hklm = ctx.app.sources.iter().any(|s| s.hive == Hive::Hklm);
    let forced = ctx.app.id.starts_with(crate::force::ID_PREFIX);
    let mut out: Vec<Block> = ms_key_rule(key.hive, has_hklm, forced, is_package(ctx.app), is_microsoft(ctx.app.publisher.as_deref()), entry_matches, blocker).into_iter().collect();
    if out.is_empty()
        && key.hive == Hive::Hklm
        && let Ok(k) = registry::open(key, KEY_READ)
    {
        out.extend(crate::references::owner_block(registry::key_owner(&k)));
    }
    out
}

pub fn evaluate(ctx: &Ctx, group: Group, target: &Target) -> Eval {
    match target {
        Target::Path { path, .. } => eval_path(ctx, group, path),
        Target::RegKey { key } => {
            let mut blocks = registry_blocks(ctx.env, target);
            blocks.extend(ms_key_problem(ctx, key));
            let browser = crate::browser::shape_of(ctx.env, target);
            if let Some(sh) = &browser {
                blocks.extend(crate::browser::problem(ctx, sh, target));
            }
            if crate::usage::key_place_of(ctx.env, key).is_some() {
                blocks.extend(crate::usage::key_problem(ctx, key));
            }
            if handler_base(ctx.env, key).is_some() {
                match ctx.refs_dir() {
                    Some(d) => blocks.extend(crate::references::shell_problem(ctx.env, key, d)),
                    None => blocks.push(block(BlockCode::OutsideAllowedZone, "no confirmed program folder")),
                }
            } else if type_base(ctx.env, key).is_some() {
                match ctx.refs_dir() {
                    Some(d) => blocks.extend(crate::references::type_problem(ctx.env, key, d)),
                    None => blocks.push(block(BlockCode::OutsideAllowedZone, "no confirmed program folder")),
                }
            } else if ext_base(ctx.env, key).is_some() {
                match ctx.refs_dir() {
                    Some(d) => blocks.extend(crate::references::ext_problem(ctx.env, key, true, d)),
                    None => blocks.push(block(BlockCode::OutsideAllowedZone, "no confirmed program folder")),
                }
            }
            if ctx.app.sources.iter().any(|s| s.same(key))
                && let Some(l) = ctx.launch
            {
                // A launcher game's uninstaller is the launcher itself, which always exists: the game counts as installed while the launcher lists it.
                match crate::launcher::game_state(l) {
                    Some(crate::launcher::GameState::Gone) => {}
                    Some(_) => blocks.push(block(BlockCode::AppStillInstalled, "the game is still in the Steam library")),
                    None if paths::present(&l.exe) && !is_inside(&l.exe, &ctx.env.folders.windows_dir) => {
                        blocks.push(block(BlockCode::AppStillInstalled, "the program's uninstaller still exists"));
                    }
                    None => {}
                }
            }
            if let Some(why) = ctx.anchors.key_holding(key) {
                blocks.push(block(BlockCode::SharedWithOtherApp, why));
            }
            match registry::capture(key) {
                Ok(node) => {
                    // HKLM App Paths: the default value is run by each user's ShellExecute (docs/services.md, machine-wide text).
                    if key.hive == Hive::Hklm
                        && ctx.env.app_paths_roots.iter().any(|r| key.below(r).is_some_and(|c| c.len() == 1))
                        && let Some(raw) = node.values.iter().find(|v| v.name.is_empty()).and_then(registry::val_raw)
                    {
                        blocks.extend(crate::references::user_dependent_block(key.hive, &raw));
                    }
                    // The target's own Uninstall entry may name another app's folder (a launcher's uninstaller): not shared.
                    // The manager's delete of a browser entry only warns about a program that uses it (docs/browser-extensions.md): its own rules ran above.
                    if !ctx.app.sources.iter().any(|s| s.same(key))
                        && !(browser.is_some() && crate::browser::is_manager(ctx))
                        && let Some(why) = tree_refers(ctx, &node)
                    {
                        blocks.push(block(BlockCode::SharedWithOtherApp, why));
                    }
                    Eval { blocks, ident: Ident::Key { node }, size: 0, user_data: false }
                }
                Err(e) if e.kind() == std::io::ErrorKind::FileTooLarge => {
                    blocks.push(block(BlockCode::TooLarge, "more than 5000 values and subkeys"));
                    Eval { blocks, ident: Ident::None {}, size: 0, user_data: false }
                }
                Err(e) => unverifiable(blocks, e),
            }
        }
        Target::RegValue { key, name } | Target::RegRevert { key, name, .. } => {
            let mut blocks = registry_blocks(ctx.env, target);
            let browser = crate::browser::shape_of(ctx.env, target);
            if let Some(sh) = &browser {
                blocks.extend(crate::browser::problem(ctx, sh, target));
            }
            if matches!(target, Target::RegValue { .. }) && !name.is_empty() && crate::usage::place_of(ctx.env, key).is_some() {
                blocks.extend(crate::usage::problem(ctx, key, name));
            }
            if matches!(target, Target::RegValue { .. }) && name.is_empty() && ext_base(ctx.env, key).is_some() {
                match ctx.refs_dir() {
                    Some(d) => blocks.extend(crate::references::ext_problem(ctx.env, key, false, d)),
                    None => blocks.push(block(BlockCode::OutsideAllowedZone, "no confirmed program folder")),
                }
            }
            if let Some(why) = ctx.anchors.key_inside(key) {
                blocks.push(block(BlockCode::SharedWithOtherApp, why));
            }
            match registry::read_value(key, name) {
                Ok(val) => {
                    if !(browser.is_some() && crate::browser::is_manager(ctx))
                        && let Some(why) = value_refers(ctx, &val)
                    {
                        blocks.push(block(BlockCode::SharedWithOtherApp, why));
                    }
                    // an HKLM Run value is run for every user at logon (machine-wide text)
                    if let Some(raw) = registry::val_raw(&val) {
                        blocks.extend(crate::references::user_dependent_block(key.hive, &raw));
                    }
                    Eval { blocks, ident: Ident::Value { val }, size: 0, user_data: false }
                }
                Err(e) => unverifiable(blocks, e),
            }
        }
        Target::Service { name } => eval_service(ctx, name),
        Target::Task { path } => eval_task(ctx, path),
        Target::FirewallRule { id } => crate::firewall::evaluate(ctx, id),
    }
}

/// Blocks every service and task gets from its command lines (recomputed at apply): it must still refer to the program (a tampered plan
/// cannot name another service), and it must not also name a Program Files place outside the program's folder.
fn system_refs(ctx: &Ctx, text: &str) -> Vec<Block> {
    let own = ctx.refs_dir().map(Path::to_path_buf).or_else(|| icon_path(ctx.app));
    let Some(own) = own.filter(|o| crate::force::names(text, ctx.refs_dir(), o)) else {
        return vec![block(BlockCode::OutsideAllowedZone, "no longer refers to the program's folder")];
    };
    let real = match real_folders() {
        Ok(r) => r,
        Err(e) => return vec![block(BlockCode::Unverifiable, format!("real system folders unavailable: {e}"))],
    };
    let roots: Vec<&Path> = ctx.env.folders.program_files.iter().chain(&real.program_files).map(PathBuf::as_path).collect();
    names_elsewhere(text, &roots, &own).map(|why| vec![block(BlockCode::SharedWithOtherApp, why)]).unwrap_or_default()
}

fn eval_service(ctx: &Ctx, name: &str) -> Eval {
    let env = ctx.env;
    let s = match sysobj::service(env, name) {
        Ok(Some(s)) => s,
        Ok(None) => return unverifiable(vec![], "the service no longer exists"),
        Err(e) => return unverifiable(vec![], e),
    };
    let text = s.dll.iter().fold(s.image.clone(), |t, d| format!("{t}\n{d}"));
    let mut blocks = system_refs(ctx, &text);
    let deps = match sysobj::dependents(env, &s) {
        Ok(d) => d,
        Err(e) => return unverifiable(blocks, format!("cannot check dependent services: {e}")),
    };
    let bin = sysobj::service_binary(&s, &env.folders.system_dir);
    blocks.extend(service_blocks(&s, &deps, program_protected(env, &bin)));
    let running = sysobj::running(env, name).ok();
    match registry::capture(&env.services.child(name)) {
        Ok(node) => {
            if let Some(why) = tree_refers(ctx, &node) {
                blocks.push(block(BlockCode::SharedWithOtherApp, why));
            }
            Eval { blocks, ident: Ident::Service { node, running }, size: 0, user_data: false }
        }
        Err(e) if e.kind() == std::io::ErrorKind::FileTooLarge => {
            blocks.push(block(BlockCode::TooLarge, "more than 5000 values and subkeys"));
            Eval { blocks, ident: Ident::None {}, size: 0, user_data: false }
        }
        // shortcut: non-elevated, a service with an unreadable Security subkey is Unverifiable (9 of 38 third-party services on the owner's
        // machine) and tasks the user cannot read are not seen. The fix is to restart as administrator before removing anything (an operation
        // made without rights cannot be continued with rights, but "Удалить остальное по пути" starts a forced removal of its folder that can run with rights).
        Err(e) if e.raw_os_error() == Some(5) => unverifiable(blocks, "access denied: run as administrator to read the service's settings"),
        Err(e) => unverifiable(blocks, e),
    }
}

fn eval_task(ctx: &Ctx, path: &str) -> Eval {
    let (t, xml) = match sysobj::task(ctx.env, path) {
        Ok(Some(x)) => x,
        Ok(None) => return unverifiable(vec![], "the task no longer exists"),
        Err(e) => return unverifiable(vec![], e),
    };
    let mut blocks = system_refs(ctx, &t.actions.join("\n"));
    blocks.extend(task_blocks(&t));
    if let Some(why) = t.actions.iter().find_map(|a| points_into(ctx.theirs(), a)) {
        blocks.push(block(BlockCode::SharedWithOtherApp, why));
    }
    Eval { blocks, ident: Ident::Task { xml, actions: t.actions, enabled: t.enabled }, size: 0, user_data: false }
}

fn eval_path(ctx: &Ctx, group: Group, path: &Path) -> Eval {
    let mut blocks = path_blocks(ctx.env, path, group, ctx.install_dir, ctx.anchors);
    // A launcher game's own places (Steam's shader cache, Workshop items, the signed-in account's userdata, its registered icon) lie outside every
    // zone: exactly those paths lose that one block, every other block stays; while the launcher still lists the game they are not offered at all.
    if let Some(l) = ctx.launch
        && crate::launcher::is_place(ctx.env, l, icon_path(ctx.app).as_deref(), path)
    {
        blocks.retain(|b| b.code != BlockCode::OutsideAllowedZone);
        if crate::launcher::game_state(l) != Some(crate::launcher::GameState::Gone) {
            blocks.push(block(BlockCode::AppStillInstalled, "the game is still in the Steam library"));
        }
    }
    // A package manager's own places for this program (Scoop's persist folder and cache files, Chocolatey's record): exactly these paths lose that one
    // block, and not while the program is still installed.
    if ctx.app.manager.is_some() && crate::manager::places::is_place(ctx.env, ctx.app, path) {
        blocks.retain(|b| b.code != BlockCode::OutsideAllowedZone);
        if let Some(why) = crate::manager::places::still_installed(ctx.app) {
            blocks.push(block(BlockCode::AppStillInstalled, why));
        }
    }
    // A shortcut that opens a Store app (`shell:AppsFolder\<family>!<app>`) belongs to that package: ours, or another app's (fail closed).
    let aumid = (group == Group::Shortcuts).then(|| shortcuts::aumid(path)).flatten();
    if let Some(name) = &aumid {
        let ours = crate::msix::family_of_id(&ctx.app.id);
        match shortcuts::aumid_parts(name) {
            Some((fam, _)) if ours.is_some_and(|f| f.eq_ignore_ascii_case(&fam)) => {}
            Some((fam, _)) => blocks.push(block(BlockCode::SharedWithOtherApp, format!("the shortcut opens another package: {fam}"))),
            None => blocks.push(block(BlockCode::Unverifiable, "the shortcut's Store app name cannot be read")),
        }
    }
    // The data folder of a package (D9): only the exact folder of the target's own family, and not while that family is registered.
    if group == Group::Package {
        let own = crate::msix::family_of_id(&ctx.app.id);
        match own.and_then(|f| crate::msix::data_folder(ctx.env, f).map(|d| (f, d))) {
            Some((f, d)) if norm(&d) == norm(path) => match crate::msix::registered(ctx.env, f) {
                Ok(None) => {}
                Ok(Some(full)) => blocks.push(block(BlockCode::AppStillInstalled, format!("the package {full} is still installed"))),
                Err(e) => blocks.push(block(BlockCode::Unverifiable, format!("cannot tell whether the package is installed: {e}"))),
            },
            _ => blocks.push(block(BlockCode::ProtectedPath, "not the data folder of this package")),
        }
    }
    // A shortcut whose target is another app's file or folder belongs to that app (recomputed at apply too).
    if group == Group::Shortcuts && aumid.is_none() {
        match shortcuts::resolve(path) {
            Some(t) => {
                if let Some(why) = ctx.anchors.covering(&t, ctx.install_dir) {
                    blocks.push(block(BlockCode::SharedWithOtherApp, why));
                }
            }
            None => blocks.push(block(BlockCode::Unverifiable, "the shortcut's target cannot be read")),
        }
    }
    // A look-alike folder (docs/lookalike-names.md): its own blocks. A blocked row is walked too (capped), so a row the user lifts by hand has an
    // identity, a size and the data warning.
    if group == Group::Lookalike {
        blocks.extend(crate::lookalike::problem(ctx, path));
    }
    let md = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) => return unverifiable(blocks, e),
    };
    let id = match file_id(path) {
        Ok(i) => i,
        Err(e) => return unverifiable(blocks, e),
    };
    if let Some(live) = ctx.msi
        && let Some(b) = live.block(path, md.is_dir())
    {
        blocks.push(b);
    }
    match &ctx.data_volume {
        // The plan chooses secondary quarantine or legacy D2 only after this common block.
        Ok(v) if *v != id.volume && !paths::local_ntfs_at(path) => blocks.push(block(BlockCode::OtherVolume, NOT_LOCAL_NTFS)),
        Err(e) => blocks.push(block(BlockCode::Unverifiable, format!("data folder volume unknown: {e}"))),
        _ => {}
    }
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    use std::os::windows::fs::MetadataExt;
    if md.file_attributes() & paths::REPARSE_ATTR != 0 {
        return Eval { blocks, ident: Ident::Link { id }, size: 0, user_data: false };
    }
    if md.is_dir() {
        let (cap, why) = if group == Group::Lookalike { (crate::lookalike::LOOKALIKE_WALK_MAX, "more than 10000 entries (a folder named like the program)") } else { (200_000, "more than 200000 entries") };
        let w = match paths::walk(path, cap) {
            Ok(w) => w,
            Err(e) => return unverifiable(blocks, e),
        };
        if w.truncated {
            blocks.push(block(BlockCode::TooLarge, why));
        }
        if group == Group::ProgramFiles
            && ctx.install_dir.is_some_and(|d| is_inside(path, d))
            && let Some(u) = w.uninstallers.iter().find(|u| ctx.launch.is_none_or(|l| norm(u) != norm(&l.exe)))
        {
            let rel = u.strip_prefix(path).unwrap_or(u);
            blocks.push(block(BlockCode::SharedWithOtherApp, format!("contains its own uninstaller {}", rel.display())));
        }
        let user_data = w.user_data || DATA_DIR_NAMES.contains(&name.as_str()) || (group == Group::Lookalike && crate::lookalike::likely_data(ctx.env, path));
        Eval { blocks, ident: Ident::Dir { id, print: w.print() }, size: w.file_bytes, user_data }
    } else {
        let user_data = has_doc_ext(&name);
        Eval { blocks, ident: Ident::File { id, size: md.len(), mtime: paths::mtime_ms(&md) }, size: md.len(), user_data }
    }
}

pub(crate) fn path_kind(p: &Path) -> Option<PathKind> {
    use std::os::windows::fs::MetadataExt;
    let md = fs::symlink_metadata(p).ok()?;
    Some(if md.file_attributes() & paths::REPARSE_ATTR != 0 {
        PathKind::Link
    } else if md.is_dir() {
        PathKind::Dir
    } else {
        PathKind::File
    })
}

struct Raw {
    group: Group,
    target: Target,
    evidence: Vec<Evidence>,
}

fn display_key(t: &Target) -> String {
    match t {
        Target::Path { path, .. } => path.to_string_lossy().to_lowercase(),
        Target::RegKey { key } => key.display().to_lowercase(),
        Target::RegValue { key, name } | Target::RegRevert { key, name, .. } => format!("{}\\{}", key.display(), name).to_lowercase(),
        Target::Service { name } => format!("service:{}", name.to_lowercase()),
        Target::Task { path } => path.to_lowercase(),
        Target::FirewallRule { id } => format!("firewall:{}", id.to_lowercase()),
    }
}

/// Why a registry value's text points into another app's install dir, if it does.
/// Both expansions are tried (the process environment and the system one): blocks only add, so a variable that differs cannot hide a reference.
pub(crate) fn value_refers(ctx: &Ctx, v: &RegVal) -> Option<String> {
    [registry::val_text(v), registry::val_text_system(v)]
        .into_iter()
        .flatten()
        .find_map(|s| points_into(ctx.theirs(), &s))
        .map(|why| format!("value '{}' {why}", v.name))
}

/// The same for every value of a captured key tree.
// shortcut: a key or settings folder shared with another app is blocked whole, so the target's own values and files inside it
// are not offered; add per-value and per-file candidates if lab recall asks for them.
pub(crate) fn tree_refers(ctx: &Ctx, n: &RegNode) -> Option<String> {
    n.values.iter().find_map(|v| value_refers(ctx, v)).or_else(|| n.keys.iter().find_map(|k| tree_refers(ctx, k)))
}

pub(crate) fn value_points_inside(k: &winreg::RegKey, dir: &Path) -> bool {
    let needle = format!("{}\\", norm(dir));
    k.enum_values().flatten().any(|(name, _)| {
        read_string(k, &name, true).is_some_and(|v| {
            let low = v.trim().trim_matches('"').replace('/', "\\").to_lowercase();
            same_or_inside(Path::new(v.trim().trim_matches('"')), dir) || low.contains(&needle)
        })
    })
}

/// Whether `p` is, holds or lies inside the confirmed install folder.
fn near_dir(confirmed: Option<&Path>, p: &Path) -> bool {
    confirmed.is_some_and(|d| same_or_inside(p, d) || is_inside(d, p))
}

/// The group of a created or registered file or folder (trace and Windows Installer candidates).
fn path_group(env: &Env, confirmed: Option<&Path>, p: &Path) -> Group {
    let f = &env.folders;
    let is_lnk = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    if is_lnk && (f.start_menu.iter().any(|s| is_inside(p, s)) || p.parent().is_some_and(|d| f.desktops.iter().any(|x| norm(x) == norm(d)))) {
        Group::Shortcuts
    } else if f.program_files.iter().any(|z| is_inside(p, z)) || confirmed.is_some_and(|d| same_or_inside(p, d)) {
        Group::ProgramFiles
    } else {
        Group::Data
    }
}

/// Windows Installer evidence is offered only strictly inside a Program Files or AppData zone and outside every protected tree (env and
/// real folders): Windows folders, Common Files and places outside the zones are never offered or walked for it.
fn msi_place_ok(env: &Env, p: &Path) -> bool {
    env.folders.program_files.iter().chain(&env.folders.app_data).any(|z| is_inside(p, z))
        && protected_reason(&env.folders, p, Group::Data).is_none()
        && real_folders().as_ref().is_ok_and(|r| protected_reason(r, p, Group::Data).is_none())
}

/// The evidence of a manifest read before the uninstaller ran (Windows Installer, Inno Setup log) only tops up: the initial points are the caps
/// (`W_MSI` or `W_MSI_FOLDER`), and together they get the biggest cap minus the other positive evidence, never below 0. So it never makes a candidate
/// Safe or preselected, and two manifests together do not add up (docs/msi.md, docs/inno.md).
// shortcut: W_MSI and W_MSI_FOLDER are not calibrated; recalibrate with lab statistics like the other weights.
fn top_up_manifest(evidence: &mut [Evidence]) {
    let from_manifest = |c: EvidenceCode| matches!(c, EvidenceCode::MsiComponent | EvidenceCode::InnoLog);
    let others: i32 = evidence.iter().filter(|x| x.points > 0 && !from_manifest(x.code)).map(|x| x.points).sum();
    let mut left = (evidence.iter().filter(|x| from_manifest(x.code)).map(|x| x.points).max().unwrap_or(0) - others).max(0);
    for x in evidence.iter_mut().filter(|x| from_manifest(x.code)) {
        x.points = x.points.min(left).max(0);
        left -= x.points;
    }
}

// shortcut: a trace-created folder or key that is blocked as a whole hides the heuristic children inside it (same class as the shared
// containers above); add per-child candidates if lab recall asks for them.
/// Section G: what a trusted trace journal says the install created.
struct TraceScan<'a> {
    env: &'a Env,
    j: &'a TraceJournal,
    created: trace::Created<'a>,
    blind: HashSet<&'a str>,
    /// The Uninstall keys of the program the journal is linked to.
    linked: Vec<&'a RegPath>,
    confirmed: Option<&'a Path>,
    out: Vec<Raw>,
}

impl TraceScan<'_> {
    fn evidence(&self) -> Vec<Evidence> {
        vec![ev(EvidenceCode::TraceCreated, W_TRACE_CREATED, format!("created by the traced install {}", self.j.id))]
    }

    fn reg_group(&self, k: &RegPath) -> Group {
        let env = self.env;
        let under = |r: &RegPath| k.same(r) || k.below(r).is_some();
        if let Some(sh) = crate::browser::shape_of(env, &Target::RegKey { key: k.clone() }) {
            sh.group()
        } else if env.uninstall_roots.iter().chain(&env.app_paths_roots).chain(&env.run_roots).any(under) {
            Group::Registry
        } else if env.software_roots.iter().any(|r| k.below(r).is_some()) {
            Group::Data
        } else {
            Group::Registry
        }
    }

    /// A created file or folder: offered whole when it is exactly what the install made, otherwise (only near the install folder, or
    /// inside a protected folder such as a Start Menu) its created children are considered one by one.
    fn emit_path(&mut self, p: &Path) {
        let Some(kind) = path_kind(p) else { return };
        let group = path_group(self.env, self.confirmed, p);
        let protected = protected_reason(&self.env.folders, p, group).is_some();
        if !protected && trace::unchanged_path(p, &self.created, &self.blind) {
            let evidence = self.evidence();
            self.out.push(Raw { group, target: Target::Path { path: p.to_path_buf(), kind }, evidence });
        } else if kind == PathKind::Dir && (protected || near_dir(self.confirmed, p)) {
            let Ok(rd) = fs::read_dir(p) else { return };
            for e in rd {
                let Ok(e) = e else { return };
                let child = e.path();
                if self.created.get(format!("path:{}", norm(&child)).as_str()).is_some_and(|c| !c.noise) {
                    self.emit_path(&child);
                }
            }
        }
    }

    fn emit_key(&mut self, k: &RegPath) {
        // Another program's Uninstall entry is never ours.
        if trace::one_below_uninstall(self.env, k) && !self.linked.iter().any(|s| s.same(k)) {
            return;
        }
        if !registry::exists(k) {
            return;
        }
        if trace::unchanged_key(k, &self.created, &self.blind) {
            let (group, evidence) = (self.reg_group(k), self.evidence());
            self.out.push(Raw { group, target: Target::RegKey { key: k.clone() }, evidence });
        } else if let Ok(rk) = registry::open(k, KEY_READ) {
            // A changed key's own values are never offered; its created subkeys are looked at one by one.
            let mut subs = Vec::new();
            for n in rk.enum_keys() {
                let Ok(n) = n else { return };
                subs.push(k.child(&n));
            }
            for s in subs {
                let id = target_key(&Target::RegKey { key: s.clone() });
                if self.created.get(id.as_str()).is_some_and(|c| !c.noise) {
                    self.emit_key(&s);
                }
            }
        }
    }

    fn emit(&mut self, c: &TraceChange) {
        match &c.target {
            Target::Path { path, .. } => self.emit_path(path),
            Target::RegKey { key } => self.emit_key(key),
            Target::RegValue { key, name } => {
                if let Ok(live) = registry::read_value(key, name)
                    && value_print(&live).ok() == c.after
                {
                    let group = crate::browser::shape_of(self.env, &c.target).map_or_else(|| self.reg_group(key), |s| s.group());
                    self.out.push(Raw { group, target: c.target.clone(), evidence: self.evidence() });
                }
            }
            Target::RegRevert { .. } | Target::Service { .. } | Target::Task { .. } | Target::FirewallRule { .. } => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn scan(env: &Env, app: &InstalledApp, launch: Option<&Launch>, others: &[InstalledApp], dry_run: bool, trace: Option<&TraceJournal>, forced: Option<&Forced>, msi: Option<&MsiManifest>) -> Result<Plan> {
    scan_links(env, app, launch, others, dry_run, trace, forced, msi, None, &[], &[], &[])
}

/// `scan` with the Inno Setup manifest, the shortcut paths, the extension ids and the application IDs recorded at `begin` (`Operation.inno`,
/// `Operation.links`, `Operation.ext_ids`, `Operation.aumids`); usage traces and browser extension keys may be tied by the last three.
#[allow(clippy::too_many_arguments)]
pub fn scan_links(env: &Env, app: &InstalledApp, launch: Option<&Launch>, others: &[InstalledApp], dry_run: bool, trace: Option<&TraceJournal>, forced: Option<&Forced>, msi: Option<&MsiManifest>, inno: Option<&InnoManifest>, links: &[String], ext_ids: &[ExtId], aumids: &[LinkAumid]) -> Result<Plan> {
    let pre = prefetch(env, app, launch, forced, msi);
    scan_pre(env, app, launch, others, dry_run, trace, forced, msi, inno, links, ext_ids, aumids, pre, false, true)
}

/// `scan_links` with reads that were started earlier (`prefetch`); a caller that read its programs list after starting them overlaps the two.
#[allow(clippy::too_many_arguments)]
pub(crate) fn scan_pre(env: &Env, app: &InstalledApp, launch: Option<&Launch>, others: &[InstalledApp], dry_run: bool, trace: Option<&TraceJournal>, forced: Option<&Forced>, msi: Option<&MsiManifest>, inno: Option<&InnoManifest>, links: &[String], ext_ids: &[ExtId], aumids: &[LinkAumid], mut pre: Prefetch, leftovers_only: bool, volume_policy: bool) -> Result<Plan> {
    let mut anchors = anchors_of(env, others);
    anchors.links = links.to_vec();
    anchors.ext_ids = ext_ids.to_vec();
    anchors.aumids = aumids.to_vec();
    let anchor = find_anchor(env, app, launch, &anchors, leftovers_only);
    let confirmed: Option<PathBuf> = matches!(anchor.status, DirStatus::Confirmed {}).then(|| anchor.dir.clone()).flatten();
    let review = pre.mentions.take().filter(|_| !dry_run).and_then(|r| r.confirm(env, confirmed.as_deref()?));
    // A forced target's folder and name are the user's word, not the registry's (spec 1.5): never corroborated (pre-ticked like every unblocked row, Q1).
    let corroborated = anchor.corroborated && forced.is_none();
    // References point into the confirmed folder, or at the picked file itself for a file-only forced target.
    // A package's references are looked for under its installed folder (`package_root`): a folder, like a confirmed one, but never an anchor.
    let pkg_root = package_reference_dir(app, dry_run);
    let ref_dir: Option<PathBuf> = confirmed.clone().or_else(|| pkg_root.clone());
    let refs: Option<PathBuf> = ref_dir.clone().or_else(|| forced.filter(|f| f.folder.is_none()).map(|f| f.picked.clone()));
    // Section H reads every scheduled task (about 150 ms with its workers on the owner's machine): it runs on another thread, started by `prefetch` when
    // the request knew its program, else here, so it runs while sections A to D and the services read run on this one. Its result is used exactly as
    // before (an error offers no task, a panic is raised again at the join); the thread has its own COM apartment (`sysobj::tasks` holds a ComGuard).
    let tasks_job = if refs.is_some() {
        pre.tasks.take().or_else(|| {
            let env = env.clone();
            std::thread::Builder::new().spawn(move || sysobj::tasks(&env)).ok()
        })
    } else {
        None
    };
    // K (started here, joined at the end): references into the folder or the picked file (docs/references.md). The read takes about 0.3 s,
    // mostly the 13,000 COM class keys, so it runs on a second thread like the tasks (measured: preview median +57 to +64 ms). An early
    // return before the join (only `msi::Live::read` failing in a scan with a Windows Installer manifest) leaves it to finish on its own: it only
    // reads and holds an Env clone.
    // shortcut: every scan reads every reference place again on its own thread (started by `prefetch` before `others` when the folder was guessed
    // right); nothing is cached across scans.
    let refs_job = refs.clone().map(|t| match pre.refs.take() {
        // the prefetch read the folder as a folder: it is the read this scan needs only when this scan's folder is that one
        Some((g, job)) if ref_dir.is_some() && g == t => Some(job),
        _ => {
            let (env, folder) = (env.clone(), ref_dir.is_some());
            std::thread::Builder::new().spawn(move || crate::references::find(&env, &t, folder)).ok()
        }
    });
    let names = name_variants(&app.display_name);
    let pubs = app.publisher.as_deref().map(publisher_variants).unwrap_or_default();
    let mut raw: Vec<Raw> = Vec::new();

    let refers = |detail: String, missing: bool| -> Vec<Evidence> {
        let mut v = vec![ev(EvidenceCode::RefersToInstallDir, W_REFERS, detail)];
        if corroborated {
            v.push(ev(EvidenceCode::InstallDirCorroborated, W_CORROBORATED, "the install folder matches the uninstaller or icon location"));
        }
        if missing {
            v.push(ev(EvidenceCode::TargetMissing, W_TARGET_MISSING, "the referenced file no longer exists"));
        }
        v
    };

    // A. Install-dir children.
    if let Some(d) = &confirmed
        && paths::look(d) == paths::Look::Dir
        && let Ok(rd) = fs::read_dir(d)
    {
        let outside = !env.folders.program_files.iter().chain(&env.folders.app_data).any(|z| is_inside(d, z));
        for e in rd.flatten() {
            let p = e.path();
            let (Some(_), Some(kind)) = (p.to_str(), path_kind(&p)) else { continue };
            let mut evidence = vec![ev(EvidenceCode::InInstallDir, W_IN_INSTALL_DIR, "inside the program's install folder")];
            if outside {
                evidence.push(ev(EvidenceCode::OutsideKnownZones, W_OUTSIDE_ZONES, "the install folder is outside Program Files and AppData"));
            }
            raw.push(Raw { group: Group::ProgramFiles, target: Target::Path { path: p, kind }, evidence });
        }
    }

    // B. The DisplayIcon file outside the install dir. The uninstaller exe is never a candidate. A launcher game's icon counts only when it is one of
    // the icons the launcher registers (`<root>\steam\games\<40 hex>.ico`): its DisplayIcon may as well be `steam.exe` itself; and while the launcher no
    // longer lists the game that is evidence of its own, kept in this one candidate (the places never emit the icon again).
    let launcher_state = launch.and_then(crate::launcher::game_state);
    let launcher_root = launch.filter(|l| crate::launcher::steam_id(l).is_some()).and_then(crate::launcher::root);
    if let Some(i) = icon_path(app)
        && is_local_abs(&i)
        && paths::look(&i) == paths::Look::File
        && confirmed.as_deref().is_none_or(|d| !is_inside(&i, d))
        && !is_inside(&i, &env.folders.windows_dir)
        && i.to_str().is_some()
        && (launch.is_none_or(|l| crate::launcher::steam_id(l).is_none()) || launcher_root.is_some_and(|r| crate::launcher::is_steam_icon(r, &i)))
    {
        let mut evidence = vec![ev(EvidenceCode::ExactAnchor, W_EXACT_ANCHOR, "the program's registered icon file")];
        if launcher_state == Some(crate::launcher::GameState::Gone) {
            evidence.push(ev(EvidenceCode::TargetMissing, W_TARGET_MISSING, "Steam no longer lists the game"));
        }
        raw.push(Raw { group: Group::ProgramFiles, target: Target::Path { path: i, kind: PathKind::File }, evidence });
    }

    // C. Shortcuts that point into the install dir (or at the picked file of a file-only forced target).
    if let Some(d) = &refs {
        let found = match pre.links.take() {
            Some(job) => job.join().unwrap_or_else(|p| std::panic::resume_unwind(p)).into_iter().filter(|(_, target, canon)| same_or_inside(target, d) || same_or_inside(canon, d)).map(|(lnk, target, _)| (lnk, target)).collect(),
            None => links_into(env, d),
        };
        for (lnk, target) in found {
            let mut evidence = refers(format!("shortcut points to {}", target.display()), paths::absent(&target));
            let stem = lnk.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            if eq_any(&stem, &names) {
                evidence.push(ev(EvidenceCode::ExactName, W_EXACT_NAME, "shortcut name equals the program name"));
            }
            let parent_name = lnk.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if eq_any(&parent_name, &pubs) {
                evidence.push(ev(EvidenceCode::PublisherMatch, W_PUBLISHER, "shortcut folder equals the publisher"));
            }
            raw.push(Raw { group: Group::Shortcuts, target: Target::Path { path: lnk, kind: PathKind::File }, evidence });
        }
    }

    // D. Registry: Run values, App Paths keys, the program's own uninstall keys.
    if let Some(d) = &refs {
        let needle = format!("{}\\", norm(d));
        for root in &env.run_roots {
            let Ok(k) = registry::open(root, KEY_READ) else { continue };
            let vnames: Vec<String> = k.enum_values().flatten().map(|(n, _)| n).filter(|n| !n.is_empty()).collect();
            for name in vnames {
                let Some(val) = read_string(&k, &name, true) else { continue };
                let hit = match split_command(&val, &env.folders.system_dir, &paths::look) {
                    Ok((exe, _)) => same_or_inside(&exe, d).then(|| (exe.display().to_string(), paths::absent(&exe))),
                    // No existing file matches any prefix: the referenced file is gone (a path that cannot be looked at is not "gone").
                    Err(e) => val.replace('/', "\\").to_lowercase().contains(&needle).then(|| (val.clone(), e != crate::command::CANNOT_LOOK)),
                };
                if let Some((what, missing)) = hit {
                    raw.push(Raw {
                        group: Group::Registry,
                        target: Target::RegValue { key: root.clone(), name },
                        evidence: refers(format!("autorun runs {what}"), missing),
                    });
                }
            }
        }
        for root in &env.app_paths_roots {
            let Ok(k) = registry::open(root, KEY_READ) else { continue };
            let mut subs: Vec<String> = k.enum_keys().flatten().collect();
            subs.sort();
            for s in subs {
                let Ok(sk) = k.open_subkey_with_flags(&s, KEY_READ) else { continue };
                let Some(def) = read_string(&sk, "", true) else { continue };
                let exe = PathBuf::from(def.trim().trim_matches('"'));
                if is_local_abs(&exe) && same_or_inside(&exe, d) {
                    raw.push(Raw {
                        group: Group::Registry,
                        target: Target::RegKey { key: root.child(&s) },
                        evidence: refers(format!("App Paths entry points to {}", exe.display()), paths::absent(&exe)),
                    });
                }
            }
        }
    }
    for src in &app.sources {
        let Ok(k) = registry::open(src, KEY_READ) else { continue };
        let mut evidence = vec![ev(EvidenceCode::OwnUninstallEntry, W_OWN_ENTRY, "the program's own uninstall entry")];
        if let Some(d) = &confirmed {
            let loc = read_string(&k, "InstallLocation", true).map(PathBuf::from);
            let icon = read_string(&k, "DisplayIcon", true).map(|s| PathBuf::from(s.trim().trim_matches('"')));
            if [loc, icon].into_iter().flatten().any(|p| is_local_abs(&p) && same_or_inside(&p, d)) {
                evidence.extend(refers("the entry points into the install folder".into(), false));
            }
        }
        if launch.is_some_and(|l| paths::absent(&l.exe)) {
            evidence.push(ev(EvidenceCode::TargetMissing, W_TARGET_MISSING, "the uninstaller no longer exists"));
        }
        raw.push(Raw { group: Group::Registry, target: Target::RegKey { key: src.clone() }, evidence });
    }

    // B2. Browser extensions the program registered (docs/browser-extensions.md): external-extension keys and Firefox sideload values that point into the folder or
    // whose id the program's own files named at `begin`, native messaging host keys that point to its manifest or program, and force-install policy values of
    // those ids. Extensions and policies are pre-ticked like every unblocked row (`default_selected`); a host key is an ordinary registry entry. No profile is read.
    if let Some(d) = &refs {
        for t in crate::browser::leftovers(env, d, ext_ids) {
            raw.push(Raw { group: t.shape.group(), target: t.target, evidence: refers(t.detail, t.missing) });
        }
    }

    // H. Windows services and scheduled tasks that run something from the install folder (or the picked file): by reference only
    // (nothing is traced for them), pre-ticked like every unblocked row (`default_selected`); drivers, per-user services and `\Microsoft` tasks are emitted
    // as well and reported as Blocked. A read failure offers nothing, as for Run values.
    // shortcut: detection is by reference only (image, ServiceDll or an exec action into the confirmed folder or picked file): no trace
    // evidence, no name match, and an app without a confirmed folder gets none; capture service names and task paths in the trace
    // when the budget allows.
    if let Some(d) = &refs {
        for s in sysobj::services(env).unwrap_or_default().into_iter().filter(|s| !s.marked) {
            let text = s.dll.iter().fold(s.image.clone(), |t, x| format!("{t}\n{x}"));
            if !crate::force::names(&text, ref_dir.as_deref(), d) {
                continue;
            }
            let bin = sysobj::service_binary(&s, &env.folders.system_dir);
            let evidence = refers(format!("the service runs {}", bin.display()), paths::absent(&bin));
            raw.push(Raw { group: Group::Services, target: Target::Service { name: s.name }, evidence });
        }
        let tasks = match tasks_job {
            Some(job) => job.join().unwrap_or_else(|p| std::panic::resume_unwind(p)),
            None => sysobj::tasks(env), // the thread could not be started
        };
        for t in tasks.unwrap_or_default() {
            let Some(action) = t.actions.iter().find(|a| crate::force::names(a, ref_dir.as_deref(), d)) else { continue };
            let missing = match split_command(action, &env.folders.system_dir, &paths::look) {
                Ok((exe, _)) => paths::absent(&exe),
                Err(e) => e != crate::command::CANNOT_LOOK,
            };
            let evidence = refers(format!("the task runs {action}"), missing);
            raw.push(Raw { group: Group::Services, target: Target::Task { path: t.path }, evidence });
        }
    }

    // E and F. Settings and user data by exact name (Data group, pre-ticked like every unblocked row).
    let pairs = match forced {
        Some(f) => pairs_of(&f.search_names, app.publisher.as_deref()),
        None => name_pairs(app),
    };
    for root in &env.folders.app_data {
        for (p, n) in &pairs {
            let path = data_dir(root, p.as_deref(), n);
            if path.to_str().is_none() || path_kind(&path) != Some(PathKind::Dir) {
                continue;
            }
            if let Some(d) = &confirmed
                && (same_or_inside(&path, d) || same_or_inside(d, &path))
            {
                continue;
            }
            let mut evidence = vec![ev(EvidenceCode::ExactName, W_EXACT_NAME, "folder name equals the program name")];
            if p.is_some() {
                evidence.push(ev(EvidenceCode::PublisherMatch, W_PUBLISHER, "parent folder equals the publisher"));
            }
            raw.push(Raw { group: Group::Data, target: Target::Path { path, kind: PathKind::Dir }, evidence });
        }
    }
    for root in &env.software_roots {
        for (p, n) in &pairs {
            let Some(key) = data_key(root, p.as_deref(), n) else { continue };
            let Ok(k) = registry::open(&key, KEY_READ) else { continue };
            let mut evidence = vec![ev(EvidenceCode::ExactName, W_EXACT_NAME, "key name equals the program name")];
            if p.is_some() {
                evidence.push(ev(EvidenceCode::PublisherMatch, W_PUBLISHER, "parent key equals the publisher"));
            }
            if let Some(d) = &confirmed
                && value_points_inside(&k, d)
            {
                evidence.extend(refers("a value points into the install folder".into(), false));
            }
            raw.push(Raw { group: Group::Data, target: Target::RegKey { key }, evidence });
        }
    }

    // F2. The key of a known Microsoft product (docs/safety.md, "Microsoft products"): only an allow-list entry, only for its own Win32 program.
    if forced.is_none()
        && let Some(e) = ms_entry_of(app)
    {
        for root in &env.software_roots {
            let key = root.child("Microsoft").child(e.key);
            let Ok(k) = registry::open(&key, KEY_READ) else { continue };
            let mut evidence = vec![
                ev(EvidenceCode::ExactName, W_EXACT_NAME, "the key of a known Microsoft product"),
                ev(EvidenceCode::PublisherMatch, W_PUBLISHER, "the publisher is Microsoft"),
            ];
            if let Some(d) = &confirmed
                && value_points_inside(&k, d)
            {
                evidence.extend(refers("a value points into the install folder".into(), false));
            }
            raw.push(Raw { group: Group::Data, target: Target::RegKey { key }, evidence });
        }
    }

    // P. A Store or MSIX package (docs/store-apps.md, section 7): the shortcuts that open its app by name (`shell:AppsFolder\<family>!<app>`; the file
    // shortcuts into its folder are section C), and its data folder when it still exists after the removal (keep-data off and Windows failed to delete
    // it); pre-ticked like every unblocked row, and blocked `AppStillInstalled` while the family is registered.
    // shortcut: Start and taskbar pins, execution aliases, AppX ProgIDs and protocols, AppContainer firewall rules and packaged services and tasks are
    // not scanned (Windows owns them and removes them with the package); a shortcut is found by the family name only, so one made for another
    // package of the same family is the same package, and the data folder is the only package place offered (`MutablePath` is report only); upgrade:
    // read the Start layout if users report leftover pins, offer `MutablePath` if a lab run shows Windows leaving it.
    if let Some(family) = crate::msix::family_of_id(&app.id) {
        let missing = matches!(crate::msix::registered(env, family), Ok(None));
        let mut links = shortcuts::list_links(&env.folders.start_menu, 4);
        links.extend(shortcuts::list_links(&env.folders.desktops, 1));
        let _com = shortcuts::ComGuard::new();
        for lnk in links {
            let Some((fam, id)) = lnk.to_str().and_then(|_| shortcuts::aumid(&lnk)).and_then(|n| shortcuts::aumid_parts(&n)) else { continue };
            let listed = app.package.as_ref().is_some_and(|p| p.app_ids.is_empty() || p.app_ids.iter().any(|a| a.eq_ignore_ascii_case(&id)));
            if !fam.eq_ignore_ascii_case(family) || !listed {
                continue;
            }
            let mut evidence = vec![ev(EvidenceCode::RefersToInstallDir, W_REFERS, format!("the shortcut opens the Store app {fam}!{id}"))];
            if missing {
                evidence.push(ev(EvidenceCode::TargetMissing, W_TARGET_MISSING, "the package is no longer installed"));
            }
            let stem = lnk.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            if eq_any(&stem, &names) {
                evidence.push(ev(EvidenceCode::ExactName, W_EXACT_NAME, "shortcut name equals the app name"));
            }
            raw.push(Raw { group: Group::Shortcuts, target: Target::Path { path: lnk, kind: PathKind::File }, evidence });
        }
        if let Some(d) = crate::msix::data_folder(env, family)
            && d.to_str().is_some()
            && path_kind(&d) == Some(PathKind::Dir)
        {
            let mut evidence = vec![ev(EvidenceCode::ExactAnchor, W_EXACT_ANCHOR, "the package's own data folder")];
            if missing {
                evidence.push(ev(EvidenceCode::TargetMissing, W_TARGET_MISSING, "the package is no longer installed"));
            }
            raw.push(Raw { group: Group::Package, target: Target::Path { path: d, kind: PathKind::Dir }, evidence });
        }
    }

    // G. A trusted trace journal: objects the traced install created and left unchanged (+100 near the install folder or with other
    // evidence, +50 elsewhere), and previous values it overwrote with a reference to this program (pre-ticked like every unblocked row).
    if let Some(j) = trace {
        let created = trace::created(j);
        let mut topmost: Vec<&TraceChange> = created.values().copied().filter(|c| !c.noise && trace::parent_id(&c.target).is_none_or(|p| !created.contains_key(p.as_str()))).collect();
        topmost.sort_by(|a, b| a.id.cmp(&b.id));
        let linked: Vec<&RegPath> = match &j.link {
            TraceLink::Linked { app } => app.sources.iter().collect(),
            _ => vec![],
        };
        let mut g = TraceScan { env, j, created, blind: j.unreadable.iter().map(String::as_str).collect(), linked, confirmed: confirmed.as_deref(), out: vec![] };
        for c in topmost {
            g.emit(c);
        }
        for t in g.out {
            match raw.iter_mut().find(|r| target_key(&r.target) == target_key(&t.target)) {
                Some(r) => r.evidence.extend(t.evidence),
                None => raw.push(t),
            }
        }
        // Values the install overwrote: offered only while the live value is still the one the trace saw, and only when its text
        // points into this program's folder (anything else could be another program's write during the trace window).
        let mut protect: Vec<RegPath> = vec![];
        for m in j.changes.iter().filter(|m| m.change == Change::Modified && !m.noise) {
            let (Target::RegValue { key, name }, Some(prev)) = (&m.target, &m.previous) else { continue };
            let Ok(live) = registry::read_value(key, name) else { continue };
            if value_print(&live).ok() != m.after {
                continue; // changed since the trace
            }
            let Some(d) = confirmed.as_deref() else { continue };
            if !registry::val_text(&live).is_some_and(|t| text_refers_to(&t, d)) {
                continue; // not attributable: report only
            }
            protect.push(key.clone());
            // Windows shares App Paths between views (docs/bugs-scan.md): the 64-bit copy is the same value.
            if key.view == View::V32
                && env.app_paths_roots.iter().any(|r| r.view == View::V32 && key.below(r).is_some())
                && env.app_paths_roots.iter().any(|r| r.hive == key.hive && r.view == View::V64)
            {
                continue;
            }
            raw.retain(|r| !matches!(&r.target, Target::RegValue { key: k, name: n } if k.same(key) && n.eq_ignore_ascii_case(name)));
            raw.push(Raw {
                group: Group::Revert,
                target: Target::RegRevert { key: key.clone(), name: name.clone(), previous: prev.clone() },
                evidence: vec![ev(EvidenceCode::TraceModified, W_TRACE_MODIFIED, "the trace recorded the value before the install")],
            });
        }
        // A key that held a value from before the install is not the program's: never offer to delete it.
        raw.retain(|r| !matches!(&r.target, Target::RegKey { key } if protect.iter().any(|p| p.same(key) || p.below(key).is_some())));
    }

    // J. What Windows Installer registered for the program before its uninstaller ran (`Operation.msi`, docs/msi.md): each registered file
    // and each component folder that still exists, outside the confirmed install folder (section A covers it), once per path. A folder named
    // like the publisher, or one that holds a path candidate sections A to G found, is never offered: a vendor folder must not swallow them.
    // shortcut: a component folder of another name that holds an unlisted program or user data is still offered (Weak, pre-ticked like every unblocked row).
    if let Some(m) = msi {
        let before = raw.len();
        // `tried`: each path is filtered once per kind (a component folder repeats for each of its files and the zone checks are the
        // expensive part). `seen`: the paths offered.
        let mut tried: HashSet<(String, bool)> = HashSet::new();
        let mut seen: HashSet<String> = HashSet::new();
        for e in &m.paths {
            let file = (!e.folder).then_some(e.path.as_path());
            let dir = if e.folder { Some(e.path.as_path()) } else { e.path.parent() };
            // The folder first: a file directly in an offered folder would only be dropped again as nested (below), so it is skipped.
            for (p, is_folder) in dir.map(|d| (d, true)).into_iter().chain(file.map(|f| (f, false))) {
                if !tried.insert((norm(p), is_folder)) || (!is_folder && p.parent().is_some_and(|d| seen.contains(&norm(d)))) {
                    continue;
                }
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let holds_found = raw[..before].iter().any(|r| matches!(&r.target, Target::Path { path, .. } if is_inside(path, p)));
                if near_dir(confirmed.as_deref(), p) || !msi_place_ok(env, p) || (is_folder && (eq_any(&name, &pubs) || holds_found)) || !seen.insert(norm(p)) {
                    continue;
                }
                let (Some(_), Some(kind)) = (p.to_str(), path_kind(p)) else { continue };
                let (cap, detail) = match (is_folder, eq_any(&name, &names)) {
                    (false, _) => (W_MSI, "Windows Installer registered this file for the program"),
                    (true, true) => (W_MSI, "Windows Installer put the program's files into this folder, named like the program"),
                    (true, false) => (W_MSI_FOLDER, "Windows Installer put the program's files into this folder"),
                };
                let t = Raw { group: path_group(env, confirmed.as_deref(), p), target: Target::Path { path: p.to_path_buf(), kind }, evidence: vec![ev(EvidenceCode::MsiComponent, cap, detail)] };
                match raw.iter_mut().find(|r| target_key(&r.target) == target_key(&t.target)) {
                    Some(r) => r.evidence.extend(t.evidence),
                    None => raw.push(t),
                }
            }
        }
    }

    // L. A launcher game's own places outside its folder (docs/launchers.md): the library's shader cache, Workshop items and record, unfinished
    // download and temporary files, and the signed-in account's `userdata\<id>` (other accounts' folders are report only). Exact paths, each only
    // when it exists; the evidence is the game's own id in the path, plus "Steam no longer lists the game" once it is gone. Pre-ticked like every unblocked row
    // (score 75 at most, `userdata` is group Data); the exemption from the zone rule is `launcher::is_place`.
    // shortcut: Steam's `.url` shortcuts (none belongs to a removed game on the owner's machine), `compatdata` (Proton, Linux only) and other
    // games' stale empty Uninstall keys (roadmap 3j) are not offered; add them if a lab or owner run shows them left behind.
    if let Some(l) = launch
        && let Some(g) = l.launcher.as_ref()
        && let Some(root) = crate::launcher::root(l)
        && crate::launcher::steam_id(l).is_some()
    {
        for p in crate::launcher::place_paths(g, root, crate::launcher::account(env, root)) {
            let (Some(_), Some(kind)) = (p.path.to_str(), path_kind(&p.path)) else { continue };
            let mut evidence = vec![ev(EvidenceCode::ExactAnchor, W_EXACT_ANCHOR, p.detail)];
            if launcher_state == Some(crate::launcher::GameState::Gone) {
                evidence.push(ev(EvidenceCode::TargetMissing, W_TARGET_MISSING, "Steam no longer lists the game"));
            }
            raw.push(Raw { group: p.group, target: Target::Path { path: p.path, kind }, evidence });
        }
    }

    // M. A package manager's places (docs/package-managers.md): Scoop's persist folder and cache files, Chocolatey's record of a package whose own
    // uninstaller ran. Exact paths, each only when it exists, Data group (pre-ticked like every unblocked row); the Chocolatey record is one choice (`together`).
    let mut together: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if forced.is_none() {
        for p in crate::manager::places::place_paths(env, app) {
            let (Some(_), Some(kind)) = (p.path.to_str(), path_kind(&p.path)) else { continue };
            let mut evidence = vec![ev(EvidenceCode::ExactAnchor, W_EXACT_ANCHOR, p.detail)];
            if crate::manager::places::still_installed(app).is_none() {
                evidence.push(ev(EvidenceCode::TargetMissing, W_TARGET_MISSING, "the program is no longer installed"));
            }
            if let Some(t) = p.together {
                together.insert(target_key(&Target::Path { path: p.path.clone(), kind }), t);
            }
            raw.push(Raw { group: p.group, target: Target::Path { path: p.path, kind }, evidence });
        }
    }

    // N. What the program's Inno Setup log listed outside its folder (`Operation.inno`, docs/inno.md): only the logged paths themselves, each once and
    // only when it exists now; unlike J the parent of a logged file is never derived. Skipped: what is, holds or lies inside the confirmed folder, a place
    // outside the Program Files and AppData zones (a `.lnk` directly on a desktop or inside a Start Menu is the one exception), a `.lnk` whose target still
    // exists elsewhere (another edition's shortcut), a folder named like the publisher, a folder that holds a candidate of sections A to G, and a folder
    // that holds another logged folder unless it is named like the program or the AppId (the inner folders are considered instead, so a vendor folder made by
    // the first product never swallows a second product's data).
    // shortcut: a logged folder of another name that later holds user data is offered (Weak 35, pre-ticked); a `.url` file in the Common Start Menu
    // is not offered (it lies in the protected `ProgramData\Microsoft`).
    if let Some(m) = inno {
        let before = raw.len();
        let mut seen: HashSet<String> = HashSet::new();
        let live: Vec<(&PathBuf, PathKind)> = m.paths.iter().filter_map(|p| path_kind(p).map(|k| (p, k))).collect();
        let _com = shortcuts::ComGuard::new();
        for (p, kind) in &live {
            let is_folder = *kind == PathKind::Dir;
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let program_named = eq_any(&name, &names) || (!m.app_id.starts_with('{') && name.eq_ignore_ascii_case(&m.app_id));
            let group = path_group(env, confirmed.as_deref(), p);
            let is_lnk = !is_folder && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
            if near_dir(confirmed.as_deref(), p) || !((is_lnk && group == Group::Shortcuts) || msi_place_ok(env, p)) || p.to_str().is_none() {
                continue;
            }
            if is_folder {
                let holds_found = raw[..before].iter().any(|r| matches!(&r.target, Target::Path { path, .. } if is_inside(path, p)));
                let holds_logged = live.iter().any(|(q, k)| *k == PathKind::Dir && is_inside(q, p));
                if eq_any(&name, &pubs) || holds_found || (holds_logged && !program_named) {
                    continue;
                }
            }
            if is_lnk && shortcuts::resolve(p).is_some_and(|t| paths::present(&t) && !confirmed.as_deref().is_some_and(|d| same_or_inside(&t, d))) {
                continue;
            }
            if !seen.insert(norm(p)) {
                continue;
            }
            let (cap, detail) = match (is_folder, program_named) {
                (false, _) => (W_MSI, "the program's Inno Setup log lists this file"),
                (true, true) => (W_MSI, "the program's Inno Setup log lists this folder, named like the program"),
                (true, false) => (W_MSI_FOLDER, "the program's Inno Setup log lists this folder"),
            };
            let t = Raw { group, target: Target::Path { path: (*p).clone(), kind: *kind }, evidence: vec![ev(EvidenceCode::InnoLog, cap, detail)] };
            match raw.iter_mut().find(|r| target_key(&r.target) == target_key(&t.target)) {
                Some(r) => r.evidence.extend(t.evidence),
                None => raw.push(t),
            }
        }
    }

    // Finish: drop nested path candidates (keep the outer one) and duplicates.
    let all_paths: Vec<PathBuf> = raw.iter().filter_map(|r| if let Target::Path { path, .. } = &r.target { Some(path.clone()) } else { None }).collect();
    raw.retain(|r| match &r.target {
        Target::Path { path, .. } => !all_paths.iter().any(|o| is_inside(path, o)),
        _ => true,
    });
    raw.sort_by_key(|r| (r.group, display_key(&r.target)));
    raw.dedup_by(|a, b| target_key(&a.target) == target_key(&b.target));

    let live = match (msi, pre.live.take()) {
        (Some(_), Some(job)) => Some(job.join().unwrap_or_else(|p| std::panic::resume_unwind(p))?),
        (Some(m), None) => Some(crate::msi::Live::read(env, m)?),
        (None, _) => None,
    };
    let ctx = Ctx { env, app, launch, install_dir: confirmed.as_deref(), ref_dir: pkg_root.as_deref(), anchors: &anchors, data_volume: data_volume(env), msi: live.as_ref(), theirs: Default::default() };
    let from_eval = |r: Raw, mut e: Eval| -> Candidate {
        e.blocks = crate::browser::untie(e.blocks, &r.evidence);
        let mut evidence = r.evidence;
        if e.user_data {
            evidence.push(ev(EvidenceCode::UserDataLikely, W_USER_DATA, "looks like documents, saves or other user data"));
        }
        top_up_manifest(&mut evidence);
        // Trace-only evidence away from the program's folder is Review, never preselected (a background writer looks the same).
        let heuristic = heuristic(&evidence);
        let is_near = matches!(&r.target, Target::Path { path, .. } if near_dir(confirmed.as_deref(), path));
        // The one exception to D1 (the owner, 2026-12-13): a far trace row is not pre-ticked, a background writer's folder is another program's.
        let far = !heuristic && !is_near && evidence.iter().any(|x| x.code == EvidenceCode::TraceCreated);
        if far {
            for x in evidence.iter_mut().filter(|x| x.code == EvidenceCode::TraceCreated) {
                x.points = W_TRACE_FAR;
                x.detail.push_str(" (away from the program's folder)");
            }
        }
        let score: i32 = evidence.iter().map(|x| x.points).sum();
        let tier = tier(score, !e.blocks.is_empty());
        // Needs the store's rights: this process cannot delete the path (docs/elevation.md). Probed here, not in `evaluate`, which the apply runs again; a
        // row that is never lifted (a non-canonical path, another drive) is not probed, and neither is the user's own profile (the user can delete there, and Controlled folder access guards some folders in it);
        // a row blocked for another reason is probed, as the user may lift it and the apply then needs the store's rights.
        // shortcut: probed outside the user's profile only; a Controlled folder access folder added outside the profile could make a preview raise a toast and mark the row falsely, upgrade: check on a machine with it on (docs/manual-checks.md).
        // Provisional D2 mark. Before publishing a new plan replace every such mark with a verified route or a hard block.
        let no_copy = matches!(&r.target, Target::Path { .. })
            && matches!((&ctx.data_volume, crate::ops::path_id(&e.ident)), (Ok(v), Some(id)) if *v != id.volume)
            && !e.blocks.iter().any(|b| matches!(b.code, BlockCode::OtherVolume | BlockCode::Unverifiable));
        let needs_rights = !e.blocks.iter().any(|b| crate::safety::never_lifted_code(b.code))
            && matches!(&r.target, Target::Path { path, .. } if !env.folders.profile.as_deref().is_some_and(|p| same_or_inside(path, p)) && paths::delete_denied(path));
        Candidate {
            id: target_key(&r.target),
            group: r.group,
            target: r.target,
            size: e.size,
            evidence,
            blocks: e.blocks,
            score,
            tier,
            selected: default_selected(tier) && !far,
            no_copy, volume: None,
            ident: e.ident,
            together: None,
            needs_rights,
        }
    };
    let make = |r: Raw| {
        let e = evaluate(&ctx, r.group, &r.target);
        from_eval(r, e)
    };
    let mut candidates: Vec<Candidate> = raw.into_iter().map(&make).collect();
    if !together.is_empty() {
        for c in &mut candidates {
            c.together = together.get(&c.id).cloned();
        }
        untick_blocked_records(&mut candidates);
    }

    // I. Other users' profiles (docs/profiles.md): reported, never candidates.
    let other_users = if forced.is_none() && crate::profiles::machine_wide(env.sandbox, app) { crate::profiles::look(env, app, confirmed.as_deref(), others) } else { vec![] };

    // K. References (docs/references.md): reported; K2 offers dangling handler shells. A failed read is reported, not raised: a report must never cost the user the
    // review. A record inside another listed program's folder nested in ours is that program's, by the folders `Anchors::referenced_in` uses
    // (measured: 40 firewall rules of games inside a launcher's folder).
    // shortcut: references into a nested program's folder are dropped after the caps are applied.
    let references = refs.as_ref().map(|t| {
        let mut r = match refs_job.flatten() {
            Some(job) => job.join().unwrap_or_else(|_| References { error: Some("the read failed".into()), ..Default::default() }),
            None => crate::references::find(env, t, confirmed.is_some()), // the thread could not be started
        };
        if let Some(d) = &ref_dir {
            let nested: Vec<&PathBuf> = anchors.dirs.iter().chain(&anchors.derived_dirs).filter(|o| is_inside(o, d)).collect();
            r.found.retain(|x| !nested.iter().any(|o| same_or_inside(&x.path, o)));
        }
        r
    });

    // K2. The command shell of a file type whose every command runs a file of the program that is gone (docs/handlers.md): seeded by the
    // handler records the uninstall left dangling, judged by `evaluate` like every candidate, pre-ticked like every unblocked row (group Handlers).
    // shortcut: only dangling commands are offered: a verb whose file still exists (a leftover this apply removes) is offered by a rescan
    // only, and a file-only forced target (no confirmed folder) gets none; seeds come from the capped, nested-filtered records. The result counts
    // the shells this apply freed (`ops::rescan_may_find`, `Verify.rescan_may_find`) and offers the rescan first.
    if ref_dir.is_some()
        && let Some(r) = &references
    {
        let mut shells: Vec<Raw> = vec![];
        let mut tried: HashSet<String> = HashSet::new();
        for x in r.found.iter().filter(|x| x.kind == RefKind::Handler && x.missing) {
            let Some(key) = handler_shell(env, &x.key) else { continue };
            // A protocol or ProgID key whose command dangles is offered whole instead of its shell (docs/protocols.md, decision 1): one row, one
            // backup. It is kept only when it passes every rule; otherwise the shell is offered exactly as before.
            // shortcut: a blocked protocol or ProgID key is not listed (its shell is); upgrade: list it as a blocked row if users ask why it stays.
            let base = RegPath::new(key.hive, key.view, key.path.rsplit_once('\\').map_or("", |(p, _)| p));
            let whole = Target::RegKey { key: base.clone() };
            if type_base(env, &base).is_some() && tried.insert(target_key(&whole)) {
                let what = if registry::read_value(&base, "URL Protocol").is_ok() { "a protocol's" } else { "a file type's" };
                let evidence = refers(format!("{what} command runs {}", x.path.display()), true);
                if make(Raw { group: Group::Handlers, target: whole.clone(), evidence: evidence.clone() }).blocks.is_empty() {
                    shells.push(Raw { group: Group::Handlers, target: whole, evidence });
                    continue;
                }
            }
            let target = Target::RegKey { key };
            if shells.iter().any(|s| target_key(&s.target) == target_key(&target)) || shells.iter().any(|s| target_key(&s.target) == target_key(&whole)) {
                continue;
            }
            let evidence = refers(format!("a file-type command runs {}", x.path.display()), true);
            shells.push(Raw { group: Group::Handlers, target, evidence });
        }
        // K2b. The extensions that name a ProgID offered whole (docs/protocols.md, rule 2b): the whole extension key, else only its default value.
        // shortcut: only extensions whose default names the ProgID; `OpenWithProgids` values of other extensions and `FileExts\<ext>\UserChoice` are
        // never touched; upgrade: none needed, Windows owns UserChoice (hash-protected).
        let progids: Vec<String> = shells
            .iter()
            .filter_map(|s| match &s.target {
                Target::RegKey { key } if type_base(env, key).is_some() && registry::read_value(key, "URL Protocol").is_err() => key.path.rsplit_once('\\').map(|(_, n)| n.to_string()),
                _ => None,
            })
            .collect();
        if !progids.is_empty() {
            let mut exts: Vec<Raw> = vec![];
            for root in &env.classes {
                let Ok(rk) = registry::open(root, KEY_READ) else { continue };
                for name in rk.enum_keys().flatten().filter(|n| n.starts_with('.')) {
                    let ext = root.child(&name);
                    if ext_base(env, &ext).is_none() {
                        continue;
                    }
                    let Ok(ek) = registry::open(&ext, KEY_READ) else { continue };
                    let Some(p) = read_string(&ek, "", false).map(|p| p.trim().to_string()).filter(|p| progids.iter().any(|q| q.eq_ignore_ascii_case(p))) else { continue };
                    let evidence = refers(format!("the extension {name} opens the file type {p}"), true);
                    let Some(d) = ref_dir.as_deref() else { continue };
                    let target = if crate::references::ext_problem(env, &ext, true, d).is_none() {
                        Target::RegKey { key: ext }
                    } else if crate::references::ext_problem(env, &ext, false, d).is_none() {
                        Target::RegValue { key: ext, name: String::new() }
                    } else {
                        continue;
                    };
                    exts.push(Raw { group: Group::Handlers, target, evidence });
                }
            }
            shells.extend(exts);
        }
        shells.sort_by_key(|s| display_key(&s.target));
        candidates.extend(shells.into_iter().map(&make));
    }

    // K3. Firewall rules that allow a file of the program that is gone (docs/firewall.md): one row per rule id, pre-ticked like every unblocked row. With
    // `firewall::ENABLED` off the rows are `Unsupported` on the real system.
    // shortcut: only the local store's rules the references read, seeded by the capped records; a rule whose fields cannot be put back exactly, and every Group Policy or MDM rule, is report only.
    if ref_dir.is_some()
        && let Some(r) = &references
    {
        let mut rules: Vec<Raw> = vec![];
        // a Group Policy or MDM rule is reported (references) but never offered: its administrator owns it
        for x in r.found.iter().filter(|x| x.kind == RefKind::Firewall && x.missing && x.key == env.firewall_rules) {
            let target = Target::FirewallRule { id: x.value.clone() };
            if !rules.iter().any(|s| target_key(&s.target) == target_key(&target)) {
                rules.push(Raw { group: Group::Firewall, target, evidence: refers(format!("a firewall rule allows {}", x.path.display()), true) });
            }
        }
        rules.sort_by_key(|s| display_key(&s.target));
        candidates.extend(rules.into_iter().map(&make));
    }

    // K4. Usage traces (docs/usage-traces.md): values Windows wrote about files of the program that are gone, by exact path, pre-ticked like every unblocked row.
    if let Some(d) = ref_dir.as_deref() {
        let mut traces: Vec<Raw> = crate::usage::find(env, d, &anchors.links, &anchors.aumids)
            .into_iter()
            .map(|t| Raw { group: Group::Traces, target: Target::RegValue { key: t.key, name: t.name }, evidence: refers(format!("Windows recorded {:?} for {}", t.place, t.subject), true) })
            .collect();
        traces.extend(crate::usage::find_keys(env, d, &anchors.aumids).into_iter().map(|(key, what)| Raw { group: Group::Traces, target: Target::RegKey { key }, evidence: refers(format!("Windows keeps a key for {what}"), true) }));
        traces.sort_by_key(|s| display_key(&s.target));
        candidates.extend(traces.into_iter().map(&make));
    }

    // K5. Registry records not covered by the targeted sections. The identity comes from the same
    // snapshot that passed the content rules, including a DefaultIcon's choice of whole key or value.
    let (mention_ids, mentions_cut) = match review {
        Some(review) => {
            let (rows, cut) = review.finish(&ctx, forced, &candidates);
            let mut ids = Vec::with_capacity(rows.len());
            for row in rows {
                let mut evidence = refers("a registry record names the program's folder".into(), row.eval.blocks.is_empty());
                if !row.tied {
                    // Confirming the directory cannot corroborate who owns a separate vendor's value.
                    evidence.retain(|e| e.code != EvidenceCode::InstallDirCorroborated);
                }
                let mut candidate = from_eval(Raw { group: row.group, target: row.target, evidence }, row.eval);
                // A reference alone does not tie an unknown vendor key to this program.
                candidate.selected &= row.tied;
                ids.push(candidate.id.clone());
                candidates.push(candidate);
            }
            (Some(ids), cut)
        }
        None => (None, None),
    };

    // Look-alike folders (docs/lookalike-names.md): read after every candidate is known so a row never repeats or shadows one. Reported; while the offer is on
    // (`lookalike::offering`) the `otherVendor` and `squashed` rows also become Weak candidates, added after every other section so they never take part in
    // `holds_found`, the nested drop or the dedup above.
    let mut lookalikes = if crate::lookalike::eligible(app, forced.is_some()) {
        let list = match pre.lookalikes.take() {
            Some(job) => job.join().unwrap_or_else(|p| std::panic::resume_unwind(p)),
            None => crate::lookalike::listing(env),
        };
        crate::lookalike::find(&list, app, others, &anchors, confirmed.as_deref(), &candidates)
    } else {
        vec![]
    };
    for l in crate::lookalike::take_offered(env, &mut lookalikes) {
        let rule = serde_json::to_value(l.rule).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        candidates.push(make(Raw { group: Group::Lookalike, target: Target::Path { path: l.path, kind: PathKind::Dir }, evidence: vec![ev(EvidenceCode::Lookalike, W_LOOKALIKE, rule)] }));
    }

    // No directory anchor: a captured key file can explain a Run value, but cannot make a registry
    // target. Append the report only after the last candidate (including K2/K3) has been decided.
    let references = references.or_else(|| {
        if dry_run || forced.is_some() || leftovers_only || is_package(app) || !matches!(anchor.status, DirStatus::NotSet {}) {
            return None;
        }
        let (m, live) = (msi?, ctx.msi?);
        if !launch?.msi_product.as_ref()?.eq_ignore_ascii_case(&m.product) {
            return None;
        }
        crate::references::msi_runs(env, m, &candidates, |p| {
            msi_place_ok(env, p)
                && live.block(p, false).is_none()
                && anchors.covering(p, None).is_none()
                && !anchors.derived_dirs.iter().chain(&anchors.data_dirs).any(|d| same_or_inside(p, d))
        })
    });

    let mut schema = SCHEMA;
    if volume_policy {
        for c in candidates.iter_mut().filter(|c| c.no_copy) {
            c.no_copy = false;
            schema = VOLUME_SCHEMA;
            let source = crate::ops::path_id(&c.ident).ok_or_else(|| crate::Error(crate::volume::UNSAFE.into()))
                .and_then(|id| crate::volume::probe(env, &c.target, id));
            match source {
                Ok(source) => c.volume = Some(source),
                Err(why) => {
                    c.blocks.push(block(BlockCode::OtherVolume, why.0));
                    c.tier = Tier::Blocked;
                    c.selected = false;
                    c.needs_rights = false;
                }
            }
        }
        if schema == VOLUME_SCHEMA { untick_blocked_records(&mut candidates); }
    }

    Ok(Plan {
        schema,
        created_ms: now_ms(),
        app_id: app.id.clone(),
        dry_run,
        install_dir: anchor.dir,
        install_dir_status: anchor.status,
        corroborated,
        still_running: vec![],
        candidates,
        trace: None,
        other_users,
        references,
        packages_unread: None,
        managers_unread: None,
        lookalikes,
        mention_ids,
        mentions_cut,
        // A Steam game: its Documents places and the other accounts' `userdata`. Every other program (a launcher game of another kind included): the Documents
        // places of its names, minus what lies in its own folder. A forced removal: none.
        saves: match launch {
            _ if forced.is_some() => vec![],
            Some(l) if crate::launcher::steam_id(l).is_some() => l.launcher.as_ref().zip(crate::launcher::root(l))
                .map(|(g, root)| crate::launcher::saves(env, g, &app.display_name, root, crate::launcher::account(env, root))).unwrap_or_default(),
            _ => crate::launcher::doc_places(env, &names).into_iter().filter(|p| !confirmed.as_deref().is_some_and(|d| same_or_inside(p, d))).collect(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_framework_directory_is_for_previews_only() {
        let full = crate::sandbox::RUNTIME_FULL;
        let f = crate::msix::parse_full_name(full).unwrap();
        let path = PathBuf::from(r"C:\Program Files\WindowsApps").join(full);
        let mut a = crate::msix::to_app(&crate::msix::Raw {
            full_name: full.into(), family: f.family(), name: f.name.into(), version: f.version.into(), arch: f.arch.into(),
            framework: true, installed_path: path.to_string_lossy().into_owned(), ..Default::default()
        }).unwrap();
        assert_eq!(package_root(&a), Some(path.clone()), "an ordinary family selector");
        a.id = format!("msix:{full}");
        assert_eq!(package_reference_dir(&a, true), Some(path));
        assert_eq!(package_root(&a), None);
        a.package.as_mut().unwrap().framework = false;
        assert_eq!(package_reference_dir(&a, true), None);
        a.package.as_mut().unwrap().framework = true;
        a.id = a.id.replace("_x64_", "_x86_");
        assert_eq!(package_reference_dir(&a, true), None);
    }

    fn cand(id: &str, together: Option<&str>, blocked: bool) -> Candidate {
        Candidate {
            id: id.into(), group: Group::Data, target: Target::Path { path: PathBuf::from(format!(r"C:\x\{id}")), kind: PathKind::Dir }, size: 0, evidence: vec![],
            blocks: vec![], score: 50, tier: if blocked { Tier::Blocked } else { Tier::Review }, selected: !blocked, ident: Ident::None {}, together: together.map(Into::into),
            needs_rights: false, no_copy: false, volume: None,
        }
    }

    #[test]
    fn a_record_with_a_blocked_member_is_not_preselected() {
        let mut v = vec![cand("a", Some("r1"), false), cand("b", Some("r1"), true), cand("c", Some("r2"), false), cand("d", None, false), cand("e", None, true)];
        untick_blocked_records(&mut v);
        let ticked: Vec<&str> = v.iter().filter(|c| c.selected).map(|c| c.id.as_str()).collect();
        assert_eq!(ticked, ["c", "d"], "the whole of r1 is unticked, r2 and a plain row keep their tick, a blocked row never had one");
    }

    #[test]
    fn heuristic_ignores_lookalike() {
        let e = |code, points| ev(code, points, "");
        assert!(!heuristic(&[e(EvidenceCode::Lookalike, 15)]), "a look-alike name alone lifts nothing");
        assert!(!heuristic(&[e(EvidenceCode::TraceCreated, 100), e(EvidenceCode::Lookalike, 15)]), "and never lifts a far trace");
        assert!(heuristic(&[e(EvidenceCode::TraceCreated, 100), e(EvidenceCode::ExactName, 20)]));
    }

    #[test]
    fn microsoft_in_russian_is_excluded_but_never_opens_reserved_keys() {
        assert!(is_microsoft_any(Some("Корпорация Майкрософт")) && is_microsoft_any(Some("Microsoft Corporation")));
        assert!(!is_microsoft(Some("Корпорация Майкрософт")), "the allow list stays English only");
        assert!(!is_microsoft_any(Some("Майкрософт Фан Клаб")) && !is_microsoft_any(None));
    }

    #[test]
    fn name_variants_strip_version_arch_and_stop_words() {
        assert_eq!(name_variants("7-Zip 26.05 (x64)"), vec!["7-Zip 26.05 (x64)", "7-Zip"]);
        assert_eq!(name_variants("Foo Bar v2.1 x64"), vec!["Foo Bar v2.1 x64", "Foo Bar"]);
        assert_eq!(name_variants("Sandbox Notes"), vec!["Sandbox Notes"]);
        assert_eq!(name_variants("Setup"), Vec::<String>::new());
        assert_eq!(name_variants("Updater 3.0"), vec!["Updater 3.0"], "the stripped variant is a stop word");
        assert_eq!(name_variants("Ab"), Vec::<String>::new());
        assert_eq!(publisher_variants("Acme, Inc."), vec!["Acme"], "a name ending with a dot is dropped");
        assert_eq!(publisher_variants("Acme Corporation"), vec!["Acme Corporation", "Acme"]);
        assert_eq!(publisher_variants("Sandbox Soft"), vec!["Sandbox Soft"]);
    }

    #[test]
    fn msi_tops_up_only() {
        use EvidenceCode::*;
        // (evidence before, the Windows Installer points after)
        let msi = |v: &[(EvidenceCode, i32)]| {
            let mut e: Vec<Evidence> = v.iter().map(|(c, p)| ev(*c, *p, "x")).collect();
            top_up_manifest(&mut e);
            e.iter().find(|x| x.code == MsiComponent).map(|x| x.points)
        };
        assert_eq!(msi(&[(MsiComponent, 50)]), Some(50));
        assert_eq!(msi(&[(MsiComponent, 35)]), Some(35));
        assert_eq!(msi(&[(ExactName, 20), (PublisherMatch, 10), (MsiComponent, 50)]), Some(20));
        assert_eq!(msi(&[(ExactName, 20), (PublisherMatch, 10), (MsiComponent, 35)]), Some(5));
        assert_eq!(msi(&[(RefersToInstallDir, 30), (InstallDirCorroborated, 35), (ExactName, 20), (MsiComponent, 50)]), Some(0));
        assert_eq!(msi(&[(TraceCreated, 100), (MsiComponent, 50)]), Some(0));
        assert_eq!(msi(&[(UserDataLikely, -50), (MsiComponent, 50)]), Some(50), "negative evidence is not topped up: the total is 0");
        // Inno Setup log evidence: the same caps, and with Windows Installer evidence on the same path one shared budget
        let both = |v: &[(EvidenceCode, i32)]| {
            let mut e: Vec<Evidence> = v.iter().map(|(c, p)| ev(*c, *p, "x")).collect();
            top_up_manifest(&mut e);
            (e.iter().filter(|x| x.code == MsiComponent).map(|x| x.points).sum::<i32>(), e.iter().filter(|x| x.code == InnoLog).map(|x| x.points).sum::<i32>())
        };
        assert_eq!(both(&[(InnoLog, 50)]), (0, 50));
        assert_eq!(both(&[(InnoLog, 35)]), (0, 35));
        assert_eq!(both(&[(ExactName, 20), (PublisherMatch, 10), (InnoLog, 35)]), (0, 5));
        assert_eq!(both(&[(TraceCreated, 100), (InnoLog, 50)]), (0, 0));
        assert_eq!(both(&[(MsiComponent, 50), (InnoLog, 50)]), (50, 0), "never 80 or more together");
        assert_eq!(both(&[(ExactName, 20), (MsiComponent, 35), (InnoLog, 50)]), (30, 0));
    }

    /// The chunked reader returns the sequential reader's vectors in the same order: 40 programs with existing and missing folders, uninstallers, icons,
    /// settings folders and Software keys.
    #[test]
    fn anchors_threads_equal_sequential() {
        use crate::model::{Hive, View};
        let dir = tempfile::tempdir().unwrap();
        let tag = format!("anch{}", std::process::id());
        let env = crate::sandbox::seed(dir.path(), &tag).unwrap();
        let pf = env.folders.program_files[0].clone();
        let mut apps = Vec::new();
        for i in 0..40 {
            let folder = pf.join(format!("Anchor App {i}"));
            let exe = folder.join("unins000.exe");
            if i % 2 == 0 {
                fs::create_dir_all(&folder).unwrap();
            }
            if i % 6 == 0 {
                fs::write(&exe, b"MZ").unwrap();
            }
            let name = format!("Anchor Program {i}");
            if i % 4 == 0 {
                fs::create_dir_all(env.folders.app_data[0].join("Acme").join(&name)).unwrap();
            }
            if i % 5 == 0 {
                crate::registry::create(&env.software_roots[0].child("Acme").child(&name), winreg::enums::KEY_ALL_ACCESS).unwrap();
            }
            apps.push(InstalledApp {
                shared_component: false,
                id: format!("HKCU64:anchor{i}"),
                key_name: format!("anchor{i}"),
                sources: vec![RegPath::new(Hive::Hkcu, View::V64, format!("Software\\anchor-test\\{i}"))],
                display_name: name,
                display_version: None,
                publisher: Some("Acme".into()),
                install_location: (i % 3 != 0).then(|| folder.clone()),
                display_icon: Some(exe.display().to_string()),
                uninstall_string: Some(format!("\"{}\" /S", exe.display())),
                quiet_uninstall_string: None,
                modify_path: None,
                install_date: None,
                estimated_size_kb: None,
                windows_installer: false,
                product_code: None,
                per_user: true,
                hidden: None,
                package: None,
                manager: None,
            });
        }
        let one = anchors_in(&env, &apps, 1);
        let four = anchors_in(&env, &apps, 4);
        let seven = anchors_in(&env, &apps, 7);
        assert_eq!(one.vendors, four.vendors);
        assert_eq!(one.vendors, seven.vendors);
        assert_eq!(one.vendors["acme"], "Anchor Program 0");
        let show = |a: &Anchors| format!("{:?}|{:?}|{:?}|{:?}|{:?}|{:?}", a.dirs, a.files, a.data_dirs, a.keys, a.derived_dirs, a.names);
        let _ = crate::sandbox::clean(dir.path(), &tag);
        assert!(!one.dirs.is_empty() && !one.files.is_empty() && !one.data_dirs.is_empty() && !one.keys.is_empty() && !one.derived_dirs.is_empty() && one.names.len() == apps.len(), "the fixture reaches every vector");
        assert_eq!(show(&one), show(&four));
        assert_eq!(show(&one), show(&seven));
    }

    /// A scan with the prefetch makes the plan a scan without it makes, for every seeded program and for a program whose folder is another program's (the
    /// guess is wrong: the folder is rejected, the prefetched references and tasks are not used and the scan reads again).
    #[test]
    fn prefetch_equals_scan_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let tag = format!("pref{}", std::process::id());
        let env = crate::sandbox::seed(dir.path(), &tag).unwrap();
        let mut apps = crate::inventory::list_programs(&env, true).unwrap();
        let notes = apps.iter().find(|a| a.display_name == "Sandbox Notes").cloned().expect("the seeded program");
        apps.push(InstalledApp { id: "HKCU64:same-folder".into(), key_name: "same-folder".into(), sources: vec![], display_name: "Same Folder".into(), ..notes });
        let plan_of = |a: &InstalledApp, empty: bool| {
            let d = crate::ops::describe(&env, &a.id).unwrap_or_else(|_| crate::model::AppDetails { app: a.clone(), launch: None, launch_error: None, trace: None, manager_refused: None, pkg_non_removable: false, uninstaller_gone: None });
            let others = crate::ops::others(&env, &d.app).unwrap().0;
            let pre = if empty { Prefetch::default() } else { prefetch(&env, &d.app, d.launch.as_ref(), None, None) };
            let mut p = scan_pre(&env, &d.app, d.launch.as_ref(), &others, true, None, None, None, None, &[], &[], &[], pre, false, true).unwrap();
            p.created_ms = 0;
            serde_json::to_string(&p).unwrap()
        };
        let mut checked = 0;
        for a in &apps {
            assert_eq!(plan_of(a, false), plan_of(a, true), "{}", a.display_name);
            checked += 1;
        }
        let folder_rejected = plan_of(apps.last().unwrap(), false);
        let _ = crate::sandbox::clean(dir.path(), &tag);
        assert!(checked >= 3, "the seed lists programs");
        assert!(folder_rejected.contains("rejected"), "the copy's folder is another program's: {folder_rejected}");
    }

    #[test]
    fn name_variants_reject_path_characters() {
        assert!(name_variants(r"Foo\Bar").is_empty());
        assert!(name_variants("Foo: Bar").is_empty());
        assert!(name_variants("a*b?c").is_empty());
        assert!(name_variants("Foo.").is_empty());
        assert!(name_variants("...").is_empty());
        assert_eq!(name_variants("Foo (beta)"), vec!["Foo (beta)", "Foo"]);
    }
}
