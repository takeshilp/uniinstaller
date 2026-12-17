//! Usage traces (docs/usage-traces.md): values Windows wrote about a program's files (MuiCache, the Compatibility Assistant store, AppCompat Layers,
//! UserAssist, FeatureUsage) whose own encoding decodes to the exact path of a file of the program that is gone, and what Windows keeps by the
//! program's application IDs (AUMIDs): UserAssist and FeatureUsage values and the Start tile, notification and `AppUserModelId` keys. Read only here,
//! the apply is the ordinary registry value or key delete of `ops`.
use crate::env::Env;
use crate::model::*;
use crate::paths::{Look, is_local_abs, look, look_link, norm, same_or_inside};
use crate::references::hits;
use crate::registry;
use crate::scan::Ctx;
use std::path::{Path, PathBuf};
use winreg::enums::KEY_READ;

// shortcut: at most MAX_READ values are read per place and MAX_KEPT traces are kept in all (measured: MuiCache 762, Compatibility Assistant 211, UserAssist
// a few hundred); raise them if a real machine hits them (the number dropped is not shown).
const MAX_READ: usize = 5_000;
const MAX_KEPT: usize = 300;

/// The places read. `Layers` and `CompatStore` are the keys of `env.app_compat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Layers,
    CompatStore,
    MuiCache,
    UserAssist,
    FeatureUsage,
}

/// The four subkeys of `Explorer\FeatureUsage` read (lower-case): measured on the owner's machine, all others are absent or hold counters of no program.
const FEATURE_SUBS: [&str; 4] = ["appswitched", "showjumpview", "appbadgeupdated", "applaunch"];

/// A trace found by `find`: the value, and what it names (a file path, or "the application ID x").
#[derive(Debug, Clone)]
pub struct Trace {
    pub key: RegPath,
    pub name: String,
    pub subject: String,
    pub place: Place,
}

/// Known folders UserAssist prefixes its names with: FOLDERID (lower-case, braces) -> the name `Folders::named` knows it by. `ProgramFiles` and its
/// X64 twin are one folder on a 64-bit Windows.
const KNOWN_FOLDERS: &[(&str, &str)] = &[
    ("{905e63b6-c1bf-494e-b29c-65b732d3d21a}", "ProgramFiles"),
    ("{6d809377-6af0-444b-8957-a3773f02200e}", "ProgramFiles"),
    ("{7c5a40ef-a0fb-4bfc-874a-c0f2e0b9fa8e}", "ProgramFilesX86"),
    ("{a77f5d77-2e2b-44c3-a6a2-aba601054a51}", "Programs"),
    ("{0139d44e-6afe-49f2-8690-3dafcae6ffb8}", "CommonPrograms"),
    ("{b4bfcc3a-db2c-424c-b029-7fe99a87c641}", "Desktop"),
    ("{c4aa340d-f20f-4863-afef-f87ef2e6ba25}", "PublicDesktop"),
    ("{f1b32785-6fba-4fcf-9d55-7b8e7f157091}", "LocalAppData"),
    ("{3eb685db-65f9-4cf6-a03a-e3ef65729f3d}", "RoamingAppData"),
];

fn guid_shape(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 38
        && b[0] == b'{'
        && b[37] == b'}'
        && [9, 14, 19, 24].iter().all(|&i| b[i] == b'-')
        && b.iter().enumerate().all(|(i, c)| [0, 9, 14, 19, 24, 37].contains(&i) || c.is_ascii_hexdigit())
}

/// ROT13 on ASCII letters (UserAssist's value names). Pure.
pub fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

/// Which place a key is, if it is one: the roots of `env.app_compat`, MuiCache, exactly `<UserAssist>\{GUID}\Count`, or exactly one of the four
/// `<FeatureUsage>` subkeys.
pub fn place_of(env: &Env, key: &RegPath) -> Option<Place> {
    for r in &env.app_compat {
        if key.same(r) {
            return Some(if r.path.to_lowercase().ends_with("layers") { Place::Layers } else { Place::CompatStore });
        }
    }
    if key.same(&env.mui_cache) {
        return Some(Place::MuiCache);
    }
    if let Some(c) = key.below(&env.feature_usage) {
        return (c.len() == 1 && FEATURE_SUBS.contains(&c[0].as_str())).then_some(Place::FeatureUsage);
    }
    let c = key.below(&env.user_assist)?;
    (c.len() == 2 && c[1] == "count" && guid_shape(&c[0])).then_some(Place::UserAssist)
}

/// The folder a known-folder GUID names in `env`.
fn kf_folder<'a>(env: &'a Env, guid: &str) -> Option<&'a PathBuf> {
    let name = KNOWN_FOLDERS.iter().find(|(g, _)| g.eq_ignore_ascii_case(guid)).map(|(_, n)| *n)?;
    env.folders.named.get(name)
}

/// `{known-folder GUID}\rest` as a path; None for an unknown GUID, a bare GUID or any other text.
fn decode_kf(env: &Env, plain: &str) -> Option<PathBuf> {
    let (guid, rest) = plain.split_once('\\')?;
    let rest = rest.trim_start_matches('\\');
    (!rest.is_empty()).then(|| kf_folder(env, guid).map(|f| f.join(rest)))?
}

/// The full path a value name encodes, if it encodes one this version reads. Pure except for the known-folder table of `env`.
// shortcut: UserAssist and FeatureUsage names with a GUID outside KNOWN_FOLDERS are not read (an application ID is read by `aumid_of`); MuiCache names that
// are not a path plus `.FriendlyAppName` or `.ApplicationCompany` are not read; no 8.3 spellings; upgrade: add a GUID when measured.
pub fn path_of(env: &Env, place: Place, name: &str) -> Option<PathBuf> {
    let abs = |s: &str| is_local_abs(Path::new(s)).then(|| PathBuf::from(s));
    match place {
        Place::Layers | Place::CompatStore => abs(name),
        Place::MuiCache => {
            let low = name.to_ascii_lowercase();
            let cut = [".friendlyappname", ".applicationcompany"].iter().find(|s| low.ends_with(*s))?;
            abs(&name[..name.len() - cut.len()])
        }
        Place::UserAssist | Place::FeatureUsage => {
            let plain = if place == Place::UserAssist { rot13(name) } else { name.to_string() };
            abs(&plain).or_else(|| decode_kf(env, &plain))
        }
    }
}

/// The application ID a UserAssist (ROT13) or FeatureUsage value name is, if it is one: the name does not decode to a path, is not a `UEME_*` counter or a
/// `*PID*` process entry, and is 1 to 128 characters without a backslash or control character. Pure.
pub fn aumid_of(env: &Env, place: Place, name: &str) -> Option<String> {
    if !matches!(place, Place::UserAssist | Place::FeatureUsage) || path_of(env, place, name).is_some() {
        return None;
    }
    let id = if place == Place::UserAssist { rot13(name) } else { name.to_string() };
    (aumid_ok(&id) && !id.starts_with("UEME_") && !id.contains("PID")).then_some(id)
}

fn aumid_ok(id: &str) -> bool {
    !id.is_empty() && id.chars().count() <= 128 && !id.contains('\\') && !id.chars().any(char::is_control)
}

/// Application IDs that are never offered, whatever the program (`aumid_problem`): Microsoft's and Windows' own, Edge, package IDs, browser app (PWA)
/// profiles and Electron's own runtime.
// shortcut: Microsoft products' own IDs (VS Code, PowerToys) are never offered, also when that product is removed; upgrade: tie them through safety::ms_product if the owner wants them.
fn reserved(id: &str) -> bool {
    let l = id.to_ascii_lowercase();
    l.starts_with("microsoft.") || l.starts_with("microsoftwindows.") || l.starts_with("windows.") || l == "msedge" || l == "microsoftedge" || crate::shortcuts::split_aumid(id).is_some() || pwa(&l) || l == "electron.app.electron"
}

/// A browser app (PWA) ID: it belongs to a browser profile, never to a program's folder.
fn pwa(lower: &str) -> bool {
    lower.contains("_crx_") || lower.contains(".profile.")
}

/// One value of a place that decodes to a path.
pub(crate) struct Rec {
    pub path: PathBuf,
    #[allow(dead_code)] // the place tests read it
    pub place: Place,
}

/// What `ran` read: every value that decodes to an absolute path, in read order, without any filter and without touching the disk.
pub(crate) struct Ran {
    pub records: Vec<Rec>,
    /// A place that exists but could not be opened (other than missing): the list may be incomplete.
    pub failed: bool,
    /// A place held more than the cap: the rest was not read.
    pub cut: bool,
}

/// Every value name of the places, with its place and key; at most `cap` values are read per place.
struct Names {
    items: Vec<(RegPath, Place, String)>,
    failed: bool,
    cut: bool,
}

/// The read loop: the places of usage traces and their value names. `feature` adds the FeatureUsage subkeys (the orphans report does not read them).
fn names(env: &Env, cap: usize, feature: bool) -> Names {
    let mut places: Vec<(RegPath, Place)> = env.app_compat.iter().filter_map(|r| place_of(env, r).map(|p| (r.clone(), p))).collect();
    places.push((env.mui_cache.clone(), Place::MuiCache));
    if feature {
        places.extend(FEATURE_SUBS.iter().map(|s| (env.feature_usage.child(s), Place::FeatureUsage)));
    }
    let mut out = Names { items: Vec::new(), failed: false, cut: false };
    match registry::open(&env.user_assist, KEY_READ) {
        Ok(ua) => {
            for g in ua.enum_keys().flatten().filter(|g| guid_shape(g)) {
                places.push((env.user_assist.child(&g).child("Count"), Place::UserAssist));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => out.failed = true,
    }
    for (key, place) in places {
        let k = match registry::open(&key, KEY_READ) {
            Ok(k) => k,
            Err(e) => {
                out.failed |= e.kind() != std::io::ErrorKind::NotFound;
                continue;
            }
        };
        let mut seen = 0usize;
        for (name, _) in k.enum_values().flatten() {
            seen += 1;
            if seen > cap {
                out.cut = true;
                break;
            }
            out.items.push((key.clone(), place, name));
        }
    }
    out
}

/// The places of usage traces and the values that decode to a path (the read loop `names` without a filter); at most `cap` values are read per place.
/// The orphans report (docs/orphans.md) reads every program that ran from here.
pub(crate) fn ran(env: &Env, cap: usize) -> Ran {
    let n = names(env, cap, false);
    let records = n.items.into_iter().filter_map(|(_, place, name)| path_of(env, place, &name).map(|path| Rec { path, place })).collect();
    Ran { records, failed: n.failed, cut: n.cut }
}

/// Every trace of the program that is gone, each place, each value (at most MAX_READ per place): a value whose path is inside `dir` (not `dir` itself)
/// or is one of the recorded shortcuts, and nothing is there any more, or a UserAssist or FeatureUsage value named by one of the recorded application IDs.
/// The IDs are judged later, by `problem` (a shared or reserved ID is still offered, blocked).
pub fn find(env: &Env, dir: &Path, links: &[String], aumids: &[LinkAumid]) -> Vec<Trace> {
    let mut out = Vec::new();
    for (key, place, name) in names(env, MAX_READ, true).items {
        let subject = match path_of(env, place, &name) {
            Some(p) if (inside(&p, dir) || is_link(place, &p, links)) && gone(&p) => p.display().to_string(),
            Some(_) => continue,
            None => match aumid_of(env, place, &name) {
                Some(id) if aumids.iter().any(|a| a.id.eq_ignore_ascii_case(&id)) => format!("the application ID {id}"),
                _ => continue,
            },
        };
        out.push(Trace { key, name, subject, place });
        if out.len() >= MAX_KEPT {
            break;
        }
    }
    out
}

fn inside(path: &Path, dir: &Path) -> bool {
    hits(path, dir, true) && norm(path) != norm(dir)
}

/// A UserAssist or FeatureUsage path equal to one of the shortcuts the program had when the operation began (the Programs folder is not the program's folder).
fn is_link(place: Place, path: &Path, links: &[String]) -> bool {
    matches!(place, Place::UserAssist | Place::FeatureUsage) && links.iter().any(|l| norm(Path::new(l)) == norm(path))
}

fn gone(p: &Path) -> bool {
    look_link(p) == Look::Absent
}

fn blk(code: BlockCode, detail: impl Into<String>) -> Block {
    Block { code, detail: detail.into(), path: None }
}

/// A "still there" block that names its file, so `ops::rescan_may_find` can tell when the apply removed it.
fn blk_at(code: BlockCode, detail: impl Into<String>, path: &Path) -> Block {
    Block { code, detail: detail.into(), path: Some(path.to_path_buf()) }
}

/// Why a usage value may not be deleted, if it may not (scan and apply, the same rules): it is one of the places, its name decodes to a path inside the
/// confirmed folder, no other program's folder holds that path, and the file is gone; or it is an application ID of the program (`aumid_problem`).
pub fn problem(ctx: &Ctx, key: &RegPath, name: &str) -> Option<Block> {
    let Some(place) = place_of(ctx.env, key) else { return Some(blk(BlockCode::ProtectedRegistry, "not a place of usage traces")) };
    let Some(dir) = ctx.refs_dir() else { return Some(blk(BlockCode::OutsideAllowedZone, "no confirmed program folder")) };
    let Some(path) = path_of(ctx.env, place, name) else {
        return match aumid_of(ctx.env, place, name) {
            Some(id) => aumid_problem(ctx, &id),
            None => Some(blk(BlockCode::Unsupported, "not a trace this version reads")),
        };
    };
    if !inside(&path, dir) && !is_link(place, &path, &ctx.anchors.links) {
        return Some(blk(BlockCode::OutsideAllowedZone, "not a file of the program"));
    }
    if let Some(why) = crate::safety::points_into(ctx.theirs(), &path.to_string_lossy()) {
        return Some(blk(BlockCode::SharedWithOtherApp, why));
    }
    match look_link(&path) {
        Look::Absent => None,
        Look::Unknown => Some(blk(BlockCode::Unverifiable, format!("cannot look at {}", path.display()))),
        Look::File | Look::Dir => Some(blk_at(BlockCode::AppStillInstalled, format!("{} is still there", path.display()), &path)),
    }
}

// ---- By application ID (AUMID), docs/usage-traces.md ----

const MAX_AUMIDS: usize = 20;

/// Stems of exes that no program names its Electron runtime ID after (`electron.app.<stem>` would tie unrelated programs).
const GENERIC_STEMS: [&str; 8] = ["app", "client", "launcher", "main", "update", "electron", "setup", "uninstall"];

fn path_shaped(id: &str) -> bool {
    id.contains('\\') || id.as_bytes().get(1) == Some(&b':')
}

/// A shortcut or taskbar pin of this machine: its target and its explicit ID, as `shortcuts::link_facts` reads them. A link that cannot be loaded is not listed.
#[derive(Debug, Clone)]
pub struct LiveLink {
    pub lnk: PathBuf,
    pub target: Option<PathBuf>,
    pub id: Option<String>,
}

/// One load per shortcut. Only the Start Menu (depth 4) and desktops (1) may contribute
/// paths. Pins (depth 3) come after the boundary and contribute IDs only. Count successful
/// loads, since an unreadable shortcut before the boundary must never promote a pin.
fn read_links(env: &Env) -> (Vec<LiveLink>, usize) {
    let _com = crate::shortcuts::ComGuard::new();
    let load = |lnk: PathBuf| crate::shortcuts::link_facts(&lnk).map(|(target, id)| LiveLink { lnk, target, id });
    let mut files = crate::shortcuts::list_links(&env.folders.start_menu, 4);
    files.extend(crate::shortcuts::list_links(&env.folders.desktops, 1));
    let mut links: Vec<_> = files.into_iter().filter_map(load).collect();
    let ordinary = links.len();
    if let Some(r) = env.folders.named.get("RoamingAppData") {
        let pins = crate::shortcuts::list_links(&[r.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned")], 3);
        links.extend(pins.into_iter().filter_map(load));
    }
    (links, ordinary)
}

/// Every link of the machine with its facts, each loaded once (one COM apartment for the loop).
pub fn live_links(env: &Env) -> Vec<LiveLink> {
    read_links(env).0
}

/// A single pre-uninstall snapshot supplies the two independent lists. A scan and apply
/// still read the live links again when checking whether an ID is shared.
pub(crate) fn capture_links(env: &Env, dir: &Path) -> (Vec<String>, Vec<LinkAumid>) {
    let (links, ordinary) = read_links(env);
    let mut paths = Vec::new();
    let ids = collect_ids(links.into_iter().enumerate().filter_map(|(i, link)| {
        let target = link.target.filter(|t| crate::scan::target_in(t, dir))?;
        if i < ordinary && let Some(s) = link.lnk.to_str() {
            paths.push(s.to_string());
        }
        Some((target, link.id))
    }));
    paths.sort();
    paths.dedup();
    paths.truncate(50);
    (paths, ids)
}

/// The application IDs the shortcuts and pins into `dir` carry (called by `begin` before the uninstaller runs; `dir` is the confirmed folder as the
/// program wrote it): each explicit ID that is not path-shaped and not a browser app's, with the exe the link opens, plus Electron's runtime ID
/// `electron.app.<exe stem>` for an exe that sits beside `resources\app.asar`. At most 20, sorted; a failed read records nothing.
// shortcut: Electron's runtime ID is derived from the exe stem, generic stems are skipped, the productName in app.asar is not read; upgrade: a bounded asar-header reader when a measured app differs (it is an untrusted-file parser, so it gets its own critic).
// shortcut: an ID set only at run time (SetCurrentProcessExplicitAppUserModelID) without a shortcut or pin is not recorded; upgrade: read the window AUMIDs of the program's processes at begin (finder::window_aumid).
pub fn capture_aumids(env: &Env, dir: &Path) -> Vec<LinkAumid> {
    capture_links(env, dir).1
}

fn collect_ids(links: impl Iterator<Item = (PathBuf, Option<String>)>) -> Vec<LinkAumid> {
    let mut out: Vec<LinkAumid> = Vec::new();
    let mut add = |id: String, exe: &Path| {
        let exe = exe.to_string_lossy().to_string();
        if !out.iter().any(|a| a.id.eq_ignore_ascii_case(&id) && a.exe.eq_ignore_ascii_case(&exe)) {
            out.push(LinkAumid { id, exe });
        }
    };
    for (target, id) in links {
        if let Some(id) = id.filter(|id| !path_shaped(id) && !pwa(&id.to_ascii_lowercase())) {
            add(id, &target);
        }
        let stem = target.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if !stem.is_empty() && !GENERIC_STEMS.iter().any(|g| g.eq_ignore_ascii_case(&stem)) && target.parent().is_some_and(|p| look(&p.join(r"resources\app.asar")) == Look::File) {
            add(format!("electron.app.{stem}"), &target);
        }
    }
    out.sort_by_key(|a| (a.id.to_lowercase(), a.exe.to_lowercase()));
    out.truncate(MAX_AUMIDS);
    out
}

/// Why an application ID's traces may not be deleted, if they may not (scan and apply, the same rules), checked in order: a confirmed folder exists; the ID
/// is not reserved; it is one the program's own shortcuts carried at `begin`; every exe those shortcuts opened is inside the folder and gone; and no shortcut
/// or pin on the machine carries the ID (or, for Electron's runtime ID, opens an exe of that name) other than a leftover of the program itself.
pub fn aumid_problem(ctx: &Ctx, id: &str) -> Option<Block> {
    let Some(dir) = ctx.refs_dir() else { return Some(blk(BlockCode::OutsideAllowedZone, "no confirmed program folder")) };
    if reserved(id) {
        return Some(blk(BlockCode::ProtectedRegistry, format!("{id} is an ID of Windows, a Microsoft product, a package or a browser app")));
    }
    let mine: Vec<&LinkAumid> = ctx.anchors.aumids.iter().filter(|a| a.id.eq_ignore_ascii_case(id)).collect();
    if mine.is_empty() {
        return Some(blk(BlockCode::OutsideAllowedZone, "not an ID the program's shortcuts carried"));
    }
    for a in mine {
        let exe = Path::new(&a.exe);
        if !crate::scan::target_in(exe, dir) {
            return Some(blk(BlockCode::OutsideAllowedZone, format!("{} is not in the program's folder", a.exe)));
        }
        match look_link(exe) {
            Look::Absent => {}
            Look::Unknown => return Some(blk(BlockCode::Unverifiable, format!("cannot look at {}", a.exe))),
            Look::File | Look::Dir => return Some(blk_at(BlockCode::AppStillInstalled, format!("{} is still there", a.exe), exe)),
        }
    }
    let stem = id.get(..13).filter(|p| p.eq_ignore_ascii_case("electron.app.")).map(|_| &id[13..]);
    for l in ctx.anchors.live_links.get_or_init(|| live_links(ctx.env)) {
        let by_id = l.id.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(id));
        let by_stem = stem.is_some_and(|n| l.target.as_deref().and_then(Path::file_stem).is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(n)));
        if !by_id && !by_stem {
            continue;
        }
        let Some(t) = &l.target else {
            return Some(blk(BlockCode::SharedWithOtherApp, format!("the shortcut {} has this ID and its target cannot be read", l.lnk.display())));
        };
        if !crate::scan::target_in(t, dir) {
            return Some(blk(BlockCode::SharedWithOtherApp, format!("the shortcut {} has this ID and opens {}", l.lnk.display(), t.display())));
        }
        if look_link(t) != Look::Absent {
            return Some(blk_at(BlockCode::AppStillInstalled, format!("the shortcut {} opens {}, which is still there", l.lnk.display(), t.display()), t));
        }
    }
    None
}

// ---- Keys: the Start tiles, the notification settings and the AppUserModelId classes ----

/// Which of the three places holds a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRoot {
    Tile,
    Notify,
    Class,
}

/// What a key of those places is: `Id` is a flat key named by an application ID; `Tree` is a key of the path tree Windows makes for a program that has no ID
/// (the path split at `\` into nested keys), with the path it spells. Lower-case, as `RegPath::below` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyPlace {
    Id(KeyRoot, String),
    Tree(KeyRoot, PathBuf),
}

fn drive_shape(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// The path a tree spells: its first component is a drive (`d:`) or a known-folder GUID, the rest are the folders and the file. None for an unknown GUID.
fn tree_path(env: &Env, comps: &[String]) -> Option<PathBuf> {
    let first = comps.first()?;
    let mut p = if drive_shape(first) { PathBuf::from(format!("{first}\\")) } else { kf_folder(env, first)?.clone() };
    p.extend(&comps[1..]);
    Some(p)
}

/// The exact classifier of keys (pure). Below `TileProperties`: `W~<id>` one level down is an ID key, `W~d:` or `W~{guid}` at any depth is a tree. Below the
/// notification settings: `d:` or `{guid}` at any depth is a tree, any other name one level down is an ID key. Below `Classes\AppUserModelId`: any name that is not
/// a GUID, one level down. Everything else is None (package keys `P~`, deeper levels of the flat places, a tree of an unknown GUID).
pub fn key_place_of(env: &Env, key: &RegPath) -> Option<KeyPlace> {
    let tree_root = |s: &str| drive_shape(s) || guid_shape(s);
    if let Some(c) = key.below(&env.tile_props) {
        let first = c[0].strip_prefix("w~")?;
        if tree_root(first) {
            let mut comps = c.clone();
            comps[0] = first.to_string();
            return tree_path(env, &comps).map(|p| KeyPlace::Tree(KeyRoot::Tile, p));
        }
        return (c.len() == 1 && !first.is_empty()).then(|| KeyPlace::Id(KeyRoot::Tile, first.to_string()));
    }
    if let Some(c) = key.below(&env.notify_settings) {
        if tree_root(&c[0]) {
            return tree_path(env, &c).map(|p| KeyPlace::Tree(KeyRoot::Notify, p));
        }
        return (c.len() == 1).then(|| KeyPlace::Id(KeyRoot::Notify, c[0].clone()));
    }
    let c = key.below(&env.aumid_classes)?;
    (c.len() == 1 && !guid_shape(&c[0])).then(|| KeyPlace::Id(KeyRoot::Class, c[0].clone()))
}

/// Why a key of those places may not be deleted, if it may not (scan and apply, the same rules): an `Id` key follows `aumid_problem`; a `Tree` key must be the
/// program's folder or inside it (so `W~D:` and every ancestor are refused), and every key of its subtree that holds a value must spell a path of the folder
/// that is gone and that no other program's folder holds. A capture that fails is the caller's error (`scan::evaluate` reads the key itself).
pub fn key_problem(ctx: &Ctx, key: &RegPath) -> Vec<Block> {
    let Some(place) = key_place_of(ctx.env, key) else { return vec![blk(BlockCode::ProtectedRegistry, "not a place of usage traces")] };
    let one = |b: Option<Block>| b.into_iter().collect();
    match place {
        KeyPlace::Id(_, name) if !aumid_ok(&name) => vec![blk(BlockCode::Unsupported, "not an application ID this version reads")],
        KeyPlace::Id(_, name) => one(aumid_problem(ctx, &name)),
        KeyPlace::Tree(_, path) => one(tree_problem(ctx, key, &path)),
    }
}

fn tree_problem(ctx: &Ctx, key: &RegPath, path: &Path) -> Option<Block> {
    let Some(dir) = ctx.refs_dir() else { return Some(blk(BlockCode::OutsideAllowedZone, "no confirmed program folder")) };
    if !(same_or_inside(path, dir) || same_or_inside(path, &crate::safety::canon_if_exists(dir))) {
        return Some(blk(BlockCode::OutsideAllowedZone, "not the program's folder or inside it"));
    }
    fn walk(n: &RegNode, p: &Path, out: &mut Vec<PathBuf>) {
        if !n.values.is_empty() {
            out.push(p.to_path_buf());
        }
        for k in &n.keys {
            walk(k, &p.join(&k.name), out);
        }
    }
    let node = crate::registry::capture(key).ok()?;
    let mut paths = Vec::new();
    walk(&node, path, &mut paths);
    if let Some(why) = paths.iter().find_map(|p| crate::safety::points_into(ctx.theirs(), &p.to_string_lossy())) {
        return Some(blk(BlockCode::SharedWithOtherApp, why));
    }
    for p in paths {
        match look_link(&p) {
            Look::Absent => {}
            Look::Unknown => return Some(blk(BlockCode::Unverifiable, format!("cannot look at {}", p.display()))),
            Look::File | Look::Dir => return Some(blk_at(BlockCode::AppStillInstalled, format!("{} is still there", p.display()), &p)),
        }
    }
    None
}

/// The keys that exist for the program: the flat ID keys of each recorded ID, and the folder-level key of the path trees (as the drive path and as each
/// known-folder form that contains the folder), with what each is for. `scan::evaluate` judges them (`key_problem`).
// shortcut: the emptied parent keys of a path tree (W~D:\2Programs) stay; they hold no value; upgrade: never.
// shortcut: a tree with a file still present is not offered key by key; a rescan offers the freed rows (the result counts them by `Block.path`,
// `Verify.rescan_may_find`); upgrade: offer the gone keys when measured.
pub fn find_keys(env: &Env, dir: &Path, aumids: &[LinkAumid]) -> Vec<(RegPath, String)> {
    let mut out: Vec<(RegPath, String)> = Vec::new();
    let mut put = |key: RegPath, subject: String| {
        if !out.iter().any(|(k, _)| k.same(&key)) && crate::registry::exists(&key) {
            out.push((key, subject));
        }
    };
    for a in aumids.iter().filter(|a| aumid_ok(&a.id)) {
        let what = format!("the application ID {}", a.id);
        put(env.tile_props.child(&format!("W~{}", a.id)), what.clone());
        put(env.notify_settings.child(&a.id), what.clone());
        put(env.aumid_classes.child(&a.id), what);
    }
    let what = format!("the folder {}", dir.display());
    let mut forms = vec![dir.to_string_lossy().to_string()];
    for (g, n) in KNOWN_FOLDERS {
        if let Some(f) = env.folders.named.get(*n)
            && norm(dir) != norm(f)
            && same_or_inside(dir, f)
            && let Some(rel) = dir.to_string_lossy().get(f.to_string_lossy().len()..)
        {
            forms.push(format!("{}\\{}", g.to_ascii_uppercase(), rel.trim_start_matches('\\')));
        }
    }
    for f in forms {
        put(env.tile_props.child(&format!("W~{f}")), what.clone());
        put(env.notify_settings.child(&f), what.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Same paths, IDs and order on real links, without starting an operation or printing their names.
    #[test]
    #[ignore = "reads the current Start Menu, desktop shortcuts and taskbar pins"]
    fn real_shortcut_loads() {
        let env = Env::system().unwrap();
        let dir = env.folders.program_files.first().unwrap().as_path();
        let separate = || {
            let mut paths: Vec<_> = crate::scan::links_into(&env, dir).into_iter().filter_map(|(p, _)| p.to_str().map(str::to_string)).collect();
            paths.sort();
            paths.dedup();
            paths.truncate(50);
            let ids = collect_ids(live_links(&env).into_iter().filter_map(|l| Some((l.target.filter(|t| crate::scan::target_in(t, dir))?, l.id))));
            (paths, ids)
        };
        let together = || capture_links(&env, dir);
        let timed = |f: &dyn Fn() -> (Vec<String>, Vec<LinkAumid>)| {
            let t = std::time::Instant::now();
            let rows = f();
            (rows, t.elapsed().as_micros())
        };
        let (links, ordinary) = read_links(&env);
        let _com = crate::shortcuts::ComGuard::new();
        for l in &links[..ordinary] {
            assert!(crate::shortcuts::resolve(&l.lnk) == l.target, "target mismatch");
        }
        println!("{ordinary} shortcuts and {} pins", links.len() - ordinary);
        drop(_com);
        for i in 0..11 {
            let ((a, before), (b, after)) = if i % 2 == 0 { (timed(&separate), timed(&together)) } else {
                let b = timed(&together);
                (timed(&separate), b)
            };
            assert!(a == b, "a shortcut path, ID or order changed");
            println!("round {i}, {} paths and {} IDs, separate {before} us, together {after} us", a.0.len(), a.1.len());
        }
    }

    #[test]
    fn rot13_table() {
        assert_eq!(rot13("P:\\Hfref\\zr\\Nccf.rkr"), "C:\\Users\\me\\Apps.exe");
        assert_eq!(rot13(&rot13("{A77F5D77}\\Termius.lnk")), "{A77F5D77}\\Termius.lnk");
        assert_eq!(rot13("UEME_CTLSESSION"), "HRZR_PGYFRFFVBA");
    }

    #[test]
    fn guid_shapes() {
        assert!(guid_shape("{a77f5d77-2e2b-44c3-a6a2-aba601054a51}"));
        assert!(!guid_shape("a77f5d77-2e2b-44c3-a6a2-aba601054a51"));
        assert!(!guid_shape("{a77f5d77-2e2b-44c3-a6a2-aba601054a5}"));
        assert!(!guid_shape("{g77f5d77-2e2b-44c3-a6a2-aba601054a51}"));
    }

    #[test]
    fn mui_name_and_places() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "usage1");
        let d = env.folders.named["ProgramFiles"].join("App");
        let mui = |s: &str| path_of(&env, Place::MuiCache, &format!("{}{s}", d.join("a.exe").display()));
        assert_eq!(mui(".FriendlyAppName"), Some(d.join("a.exe")));
        assert_eq!(mui(".applicationcompany"), Some(d.join("a.exe")));
        assert_eq!(mui(".bak"), None);
        assert_eq!(mui(""), None);
        assert_eq!(path_of(&env, Place::MuiCache, "@shell32.dll,-1.FriendlyAppName"), None, "not an absolute path");
        assert_eq!(path_of(&env, Place::CompatStore, r"C:\x\y.exe"), Some(PathBuf::from(r"C:\x\y.exe")));
        assert_eq!(path_of(&env, Place::Layers, "y.exe"), None);
    }

    #[test]
    fn known_folder_table() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "usage2");
        let pf = env.folders.named["ProgramFiles"].clone();
        let ua = |s: &str| path_of(&env, Place::UserAssist, &rot13(s));
        assert_eq!(ua(r"{905E63B6-C1BF-494E-B29C-65B732D3D21A}\Vendor\app.exe"), Some(pf.join(r"Vendor\app.exe")));
        assert_eq!(ua(r"{6D809377-6AF0-444B-8957-A3773F02200E}\Vendor\app.exe"), Some(pf.join(r"Vendor\app.exe")));
        assert_eq!(ua(r"{A77F5D77-2E2B-44C3-A6A2-ABA601054A51}\Termius.lnk"), Some(env.folders.named["Programs"].join("Termius.lnk")));
        assert_eq!(ua(r"{00000000-0000-0000-0000-000000000000}\Vendor\app.exe"), None, "an unknown GUID");
        assert_eq!(ua("com.termius.mac"), None, "an AUMID");
        assert_eq!(ua(r"{905E63B6-C1BF-494E-B29C-65B732D3D21A}"), None, "the folder itself");
        assert_eq!(ua(r"C:\Apps\x.exe"), Some(PathBuf::from(r"C:\Apps\x.exe")));
    }

    #[test]
    fn place_of_table() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "usage3");
        let g = "{a77f5d77-2e2b-44c3-a6a2-aba601054a51}";
        assert_eq!(place_of(&env, &env.mui_cache), Some(Place::MuiCache));
        assert_eq!(place_of(&env, &env.app_compat[0]), Some(Place::Layers));
        assert_eq!(place_of(&env, &env.app_compat[1]), Some(Place::CompatStore));
        assert_eq!(place_of(&env, &env.user_assist.child(g).child("Count")), Some(Place::UserAssist));
        assert_eq!(place_of(&env, &env.user_assist.child(g).child("Count").child("x")), None);
        assert_eq!(place_of(&env, &env.user_assist.child(g)), None);
        assert_eq!(place_of(&env, &env.user_assist.child("{nope}").child("Count")), None);
        assert_eq!(place_of(&env, &env.user_assist), None);
        assert_eq!(place_of(&env, &env.software_roots[0]), None);
    }

    #[test]
    fn feature_usage_and_aumid_names() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "usage4");
        let pf = env.folders.named["ProgramFiles"].clone();
        let fu = |n: &str| path_of(&env, Place::FeatureUsage, n);
        assert_eq!(fu(r"C:\Apps\x.exe"), Some(PathBuf::from(r"C:\Apps\x.exe")), "plain, not ROT13");
        assert_eq!(fu(r"{6D809377-6AF0-444B-8957-A3773F02200E}\Vendor\app.exe"), Some(pf.join(r"Vendor\app.exe")), "the FeatureUsage known-folder branch");
        assert_eq!(fu(r"{00000000-0000-0000-0000-000000000000}\Vendor\app.exe"), None);
        assert_eq!(fu("electron.app.Termius"), None);
        let id = |p: Place, n: &str| aumid_of(&env, p, n);
        assert_eq!(id(Place::FeatureUsage, "electron.app.Termius").as_deref(), Some("electron.app.Termius"));
        assert_eq!(id(Place::FeatureUsage, "zoom.us.Zoom Video Meetings").as_deref(), Some("zoom.us.Zoom Video Meetings"));
        assert_eq!(id(Place::UserAssist, &rot13("com.termius.mac")).as_deref(), Some("com.termius.mac"));
        assert_eq!(id(Place::UserAssist, &rot13("UEME_CTLSESSION")), None, "a counter");
        assert_eq!(id(Place::FeatureUsage, "Chrome.PID1234"), None, "a process entry");
        assert_eq!(id(Place::FeatureUsage, r"C:\Apps\x.exe"), None, "a path");
        assert_eq!(id(Place::FeatureUsage, &"a".repeat(129)), None);
        assert_eq!(id(Place::FeatureUsage, &"a".repeat(128)).map(|x| x.len()), Some(128));
        assert_eq!(id(Place::FeatureUsage, "a\u{1}b"), None);
        assert_eq!(id(Place::FeatureUsage, ""), None);
        assert_eq!(id(Place::MuiCache, "com.termius.mac"), None, "only UserAssist and FeatureUsage hold IDs");
        let f = |s: &str| place_of(&env, &env.feature_usage.child(s));
        for s in ["AppSwitched", "ShowJumpView", "AppBadgeUpdated", "AppLaunch"] {
            assert_eq!(f(s), Some(Place::FeatureUsage), "{s}");
        }
        assert_eq!(f("Other"), None);
        assert_eq!(place_of(&env, &env.feature_usage.child("AppLaunch").child("x")), None);
        assert_eq!(place_of(&env, &env.feature_usage), None);
    }

    #[test]
    fn reserved_ids() {
        for r in ["Microsoft.Windows.Explorer", "microsoft.VisualStudioCode", "MicrosoftWindows.Client.CBS", "Windows.SystemToast.X", "MSEdge", "msedge", "MicrosoftEdge", "Vendor.App_8wekyb3d8bbwe!App", "Chrome._crx_abcdef", "Brave.profile.Default", "electron.app.electron", "Electron.App.Electron"] {
            assert!(reserved(r), "{r}");
        }
        for ok in ["electron.app.Termius", "com.vendor.app", "md.obsidian", "Chrome", "LabVendor.LabTrail", "zoom.us.Zoom Video Meetings", "MicrosoftLike.Vendor"] {
            assert!(!reserved(ok), "{ok}");
        }
    }

    #[test]
    fn key_places() {
        use KeyRoot::*;
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "usage5");
        let pf = env.folders.named["ProgramFiles"].clone();
        let (tile, notify, class) = (&env.tile_props, &env.notify_settings, &env.aumid_classes);
        let id = |k: RegPath| key_place_of(&env, &k);
        let (pfg, nil) = ("{6D809377-6AF0-444B-8957-A3773F02200E}", "{00000000-0000-0000-0000-000000000000}");
        assert_eq!(id(tile.child("W~Vendor.App")), Some(KeyPlace::Id(Tile, "vendor.app".into())));
        assert_eq!(id(tile.child("W~steam://rungameid/5")), Some(KeyPlace::Id(Tile, "steam://rungameid/5".into())));
        assert_eq!(id(tile.child("W~Microsoft.AutoGenerated.{3F2504E0-4F89-41D3-9A0C-0305E82C3301}")), Some(KeyPlace::Id(Tile, "microsoft.autogenerated.{3f2504e0-4f89-41d3-9a0c-0305e82c3301}".into())), "classified (and then reserved)");
        assert_eq!(id(tile.child("W~")), None);
        assert_eq!(id(tile.child("P~Vendor.App_8wekyb3d8bbwe!App")), None, "a package");
        assert_eq!(id(tile.child("Vendor.App")), None, "no W~");
        assert_eq!(id(tile.child("W~Vendor.App").child("x")), None, "a deeper level of the flat place");
        assert_eq!(id(tile.clone()), None);
        assert_eq!(id(tile.child("W~C:")), Some(KeyPlace::Tree(Tile, PathBuf::from(r"c:\"))), "a drive root is a tree, refused later by its path");
        assert_eq!(id(tile.child(r"W~D:\2Programs\Delegator\delegator.exe")), Some(KeyPlace::Tree(Tile, PathBuf::from(r"d:\2programs\delegator\delegator.exe"))));
        assert_eq!(id(tile.child(&format!("W~{pfg}"))), Some(KeyPlace::Tree(Tile, pf.clone())), "a known folder root");
        assert_eq!(id(tile.child(&format!(r"W~{pfg}\LGHUB\lghub.exe"))), Some(KeyPlace::Tree(Tile, pf.join(r"lghub\lghub.exe"))));
        assert_eq!(id(tile.child(&format!(r"W~{nil}\x"))), None, "an unknown GUID");
        assert_eq!(id(notify.child("Vendor.App")), Some(KeyPlace::Id(Notify, "vendor.app".into())));
        assert_eq!(id(notify.child("Vendor.App").child("x")), None);
        assert_eq!(id(notify.child(r"D:\Apps\Thing\thing.exe")), Some(KeyPlace::Tree(Notify, PathBuf::from(r"d:\apps\thing\thing.exe"))));
        assert_eq!(id(notify.child(&format!(r"{pfg}\Meta\c.exe"))), Some(KeyPlace::Tree(Notify, pf.join(r"meta\c.exe"))), "a GUID name under Notify is a tree");
        assert_eq!(id(notify.child(nil)), None);
        assert_eq!(id(class.child("Vendor.App")), Some(KeyPlace::Id(Class, "vendor.app".into())));
        assert_eq!(id(class.child("{3F2504E0-4F89-41D3-9A0C-0305E82C3301}")), None, "a GUID name under the classes");
        assert_eq!(id(class.child("Vendor.App").child("x")), None);
        assert_eq!(id(env.software_roots[0].child("Vendor")), None);
    }

    struct Seeded {
        root: PathBuf,
        tag: String,
        env: Env,
        _dir: tempfile::TempDir,
    }
    impl Drop for Seeded {
        fn drop(&mut self) {
            let _ = crate::sandbox::clean(&self.root, &self.tag);
        }
    }

    #[test]
    fn ran_decodes_every_place_and_reports_failure() {
        use crate::registry::{create, set_string};
        use winreg::enums::KEY_ALL_ACCESS;
        let dir = tempfile::tempdir().unwrap();
        let tag = format!("usage_ran_{}", std::process::id());
        let env = crate::sandbox::seed(dir.path(), &tag).unwrap();
        let s = Seeded { root: env.data_dir.parent().unwrap().to_path_buf(), tag, env, _dir: dir };
        let env = &s.env;
        let put = |k: &RegPath, n: &str| set_string(&create(k, KEY_ALL_ACCESS).unwrap(), n, "x", false).unwrap();
        put(&env.app_compat[0], r"C:\a\layers.exe");
        put(&env.app_compat[1], r"C:\a\store.exe");
        put(&env.mui_cache, r"C:\a\mui.exe.FriendlyAppName");
        put(&env.mui_cache, "@shell32.dll,-1.FriendlyAppName");
        let g = "{a77f5d77-2e2b-44c3-a6a2-aba601054a51}";
        put(&env.user_assist.child(g).child("Count"), &rot13(r"C:\a\ua.exe"));
        put(&env.user_assist.child(g).child("Count"), "UEME_CTLSESSION");
        let r = ran(env, 100);
        let mut got: Vec<(String, Place)> = r.records.iter().map(|x| (x.path.to_string_lossy().to_lowercase(), x.place)).collect();
        got.sort_by_key(|x| x.0.clone());
        let want = [(r"c:\a\layers.exe", Place::Layers), (r"c:\a\mui.exe", Place::MuiCache), (r"c:\a\store.exe", Place::CompatStore), (r"c:\a\ua.exe", Place::UserAssist)];
        assert_eq!(got, want.iter().map(|(p, pl)| (p.to_string(), *pl)).collect::<Vec<_>>());
        assert!(!r.failed && !r.cut);
        assert!(ran(env, 1).cut, "a cap is reported");
        assert_eq!(find(env, Path::new(r"C:\a"), &[], &[]).len(), 4, "every one of them is a gone file inside C:\\a");
    }
}
