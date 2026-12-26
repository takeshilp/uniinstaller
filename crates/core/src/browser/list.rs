//! The manager's read (docs/browser-extensions.md): the browsers found on this machine, their profiles' extensions (read only, from the profile files),
//! and the registry entries the browsers read, each judged like an apply would judge it. Nothing is written here.
//!
//! A profile file is untrusted input: it is opened without following a link, capped at 16 MiB and parsed into typed structs that skip every field not
//! needed (`IgnoredAny`). A file that cannot be read says why (`unread`); it never reads as "no extensions". An elevated process reads no profile at
//! all (it could be tricked into reading another user's files through a link).
use super::*;
use crate::browser::{BROWSERS, BrowserDef};
use crate::{Error, Result};
use serde::de::IgnoredAny;
use std::collections::BTreeMap;

mod sources;

// shortcut: a Chromium profile's extensions come from `Preferences` and `Secure Preferences` as the browser wrote them (no integrity check); a damaged or hand-edited file can misreport; upgrade: none (the list is for the eye, a deletion re-reads the registry).
// shortcut: at most 100 profiles per browser and 5 000 extensions per profile are listed; upgrade: page the list.
// shortcut: "running" is any process of the browser's exe name (a second program of the same name counts); upgrade: compare the image path (QueryFullProcessImageName).
const MAX_PROFILES: usize = 100;
const MAX_EXTS: usize = 5_000;
const MAX_PROFILE_FILE: u64 = 16 * 1024 * 1024;
const MAX_INI: u64 = 256 * 1024;
const MAX_SELECTED: usize = 200;

/// A registry entry with the facts the delete needs.
#[derive(Debug, Clone)]
pub struct Found {
    pub entry: BrowserEntry,
    pub target: Target,
    pub group: Group,
    ids: Vec<String>,
    owners: Vec<AppRef>,
    probe: Option<PathBuf>,
}

fn digest(parts: &[&[u8]]) -> String {
    let mut b = Vec::new();
    for p in parts {
        b.extend((p.len() as u32).to_le_bytes());
        b.extend_from_slice(p);
    }
    crate::trace::sha256_hex(&b).unwrap_or_default()
}

/// The text a registry value or a path shows, with the control characters taken out (the page shows it as it is).
fn show(s: &str) -> String {
    paths::show_text(s, 300)
}

/// Every registry entry of the four shapes, judged. `unread` collects the roots that could not be read.
pub fn found_all(env: &Env, unread: &mut Vec<String>) -> Vec<Found> {
    registry_report(env, unread, &mut [])
}

fn registry_report(env: &Env, unread: &mut Vec<String>, browsers: &mut [BrowserInfo]) -> Vec<Found> {
    let roots = &env.browsers.roots;
    // (kind, name, place, target text, state, probe path, target, shape, root index)
    struct Raw {
        kind: &'static str,
        name: String,
        target_text: Option<String>,
        state: &'static str,
        probe: Option<PathBuf>,
        target: Target,
        shape: Shape,
        root: usize,
        ids: Vec<String>,
    }
    let mut raw: Vec<Raw> = Vec::new();
    for e in ext_entries(env, unread) {
        let r = &roots[e.root];
        let is_key = r.kind == RootKind::Ext;
        let (target, shape) = if is_key {
            (Target::RegKey { key: e.key.clone() }, Shape::Ext { root: e.root, id: e.id.clone() })
        } else {
            (Target::RegValue { key: e.key.clone(), name: e.name.clone() }, Shape::Moz { root: e.root, id: e.id.clone() })
        };
        let state = if e.empty {
            "empty"
        } else if e.path.as_deref().is_some_and(crate::paths::absent) {
            "broken"
        } else {
            "ok"
        };
        raw.push(Raw { kind: if is_key { "ext" } else { "moz" }, name: e.id.clone(), target_text: e.path.as_deref().map(|p| p.display().to_string()), state, probe: e.path, target, shape, root: e.root, ids: vec![e.id] });
    }
    for h in host_entries(env, unread) {
        let state = if !h.live || h.exe.as_deref().is_some_and(crate::paths::absent) { "broken" } else { "ok" };
        let probe = h.exe.clone().or_else(|| h.manifest.clone());
        raw.push(Raw {
            kind: "host",
            name: h.name.clone(),
            target_text: h.manifest.as_deref().map(|p| p.display().to_string()),
            state,
            probe,
            target: Target::RegKey { key: h.key.clone() },
            shape: Shape::Host { root: h.root, name: h.name.clone() },
            root: h.root,
            ids: h.reader_ids,
        });
    }
    for (i, r) in roots.iter().enumerate().filter(|(_, r)| r.kind == RootKind::Policy) {
        match values(r) {
            Ok(vs) => {
                for (name, data) in vs.into_iter().filter(|(n, _)| valid_list_name(n)) {
                    raw.push(Raw {
                        kind: "force",
                        name: name.clone(),
                        ids: data.as_deref().filter(|_| !r.firefox).and_then(parse_force).map(|(id, _)| vec![id]).unwrap_or_default(),
                        probe: data.as_deref().filter(|_| r.firefox).and_then(path_of),
                        target_text: data,
                        state: "ok",
                        target: Target::RegValue { key: r.key.clone(), name: name.clone() },
                        shape: Shape::Force { root: i, name },
                        root: i,
                    });
                }
            }
            Err(e) => unread.push(read_err(&r.key.display(), &e)),
        }
    }
    let items: Vec<(Group, Target)> = raw.iter().map(|r| (r.shape.group(), r.target.clone())).collect();
    let (blocks, apps) = match crate::ops::judge(env, &items) {
        Ok(b) => b,
        Err(e) => {
            unread.push(format!("the entries could not be judged: {}", e.0));
            return vec![];
        }
    };
    let owners = sources::owners(env, apps);
    let mut found: Vec<_> = raw.into_iter()
        .zip(blocks)
        .map(|(r, blocks)| {
            let root = &roots[r.root];
            let id = crate::ops::target_key(&r.target);
            let place = if r.kind == "ext" || r.kind == "host" { show(&root.key.child(&r.name).display()) } else { show(&root.key.display()) };
            let possible = if r.kind == "force" { vec![] } else { sources::possible(&owners, r.probe.as_deref()) };
            let seen = digest(&[
                id.as_bytes(),
                r.kind.as_bytes(),
                r.state.as_bytes(),
                r.target_text.as_deref().unwrap_or("").as_bytes(),
                r.probe.as_deref().map(paths::norm).unwrap_or_default().as_bytes(),
                r.ids.join("\n").as_bytes(),
                &serde_json::to_vec(&possible).unwrap_or_default(),
                &blocks.iter().flat_map(|b| format!("{:?}", b.code).into_bytes()).collect::<Vec<u8>>(),
            ]);
            let group = r.shape.group();
            let entry = BrowserEntry {
                id,
                kind: r.kind.into(),
                name: show(&r.name),
                place,
                target: r.target_text.as_deref().map(show),
                state: r.state.into(),
                readers: root.readers.iter().map(|s| s.to_string()).collect(),
                verified: root.verified,
                scope: root.scope(),
                needs_admin: root.needs_admin,
                owner: (possible.len() == 1).then(|| possible[0].name.clone()),
                deletable: blocks.is_empty(),
                blocks,
                seen,
            };
            Found { entry, target: r.target, group, ids: r.ids, owners: possible, probe: r.probe }
        })
        .collect();
    sources::attach(&mut found, browsers, managed(env), !unread.is_empty());
    found
}

/// A point lookup for a read-only client. Use `deletable_items` once for a whole change.
pub fn read_entry(env: &Env, id: &str) -> Option<BrowserEntry> {
    found_all(env, &mut vec![]).into_iter().find(|f| f.entry.id == id).map(|f| f.entry)
}

/// The entries a deletion may start from: each must be in the live list, deletable and with an equal `seen`, else the whole call is refused.
pub fn deletable_items(env: &Env, asked: &[SeenEntry]) -> Result<Vec<Found>> {
    if asked.is_empty() || asked.len() > MAX_SELECTED {
        return Err(Error(format!("between 1 and {MAX_SELECTED} browser entries")));
    }
    let mut ids = std::collections::BTreeSet::new();
    for a in asked {
        if a.id.is_empty() || a.id.len() > 1024 || a.seen.len() != 64 {
            return Err(Error(format!("{}: not a browser entry", BROWSER_REFUSED)));
        }
        if !ids.insert(a.id.as_str()) {
            return Err(Error("the same browser entry twice".into()));
        }
    }
    let mut live = BTreeMap::new();
    for f in found_all(env, &mut vec![]) {
        if ids.contains(f.entry.id.as_str()) && live.insert(f.entry.id.clone(), f).is_some() {
            return Err(Error(BROWSER_CHANGED.into()));
        }
    }
    let mut out = Vec::with_capacity(asked.len());
    for a in asked {
        let Some(f) = live.remove(&a.id) else { return Err(Error(BROWSER_CHANGED.into())) };
        if f.entry.seen != a.seen {
            return Err(Error(BROWSER_CHANGED.into()));
        }
        if !f.entry.deletable {
            let why = f.entry.blocks.first().map(|b| format!("{:?}", b.code)).unwrap_or_default();
            return Err(Error(format!("{BROWSER_REFUSED}:{why}")));
        }
        out.push(f);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Browsers and profiles
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// The command a `StartMenuInternet` key opens the browser with, as its program: (key name, display name, exe).
fn internet_browsers(env: &Env) -> Vec<(String, String, PathBuf)> {
    let mut out = Vec::new();
    for root in &env.browsers.internet {
        let Ok(k) = registry::open(root, KEY_READ) else { continue };
        for name in k.enum_keys().take(200).flatten() {
            let Ok(sub) = registry::open(&root.child(&name), KEY_READ) else { continue };
            let display = registry::read_string(&sub, "", false).unwrap_or_else(|| name.clone());
            let Ok(cmd) = registry::open(&root.child(&name).child(r"shell\open\command"), KEY_READ) else { continue };
            let Some(text) = registry::read_string(&cmd, "", true) else { continue };
            if let Ok((exe, _)) = crate::command::split_command(&text, &env.folders.system_dir, &crate::paths::look) {
                out.push((name, display, exe));
            }
        }
    }
    out
}

fn is_running(env: &Env, key: &str, exe_name: &str) -> bool {
    if let Some(f) = &env.browsers.running_fake {
        return registry::open(f, KEY_READ).ok().is_some_and(|k| registry::read_string(&k, key, false).is_some() || registry::read_dword(&k, key).is_some());
    }
    crate::native::processes().iter().any(|(_, _, n)| n.eq_ignore_ascii_case(exe_name))
}

fn unread_code(e: CapErr) -> &'static str {
    match e {
        CapErr::NotFound => "notFound",
        CapErr::Io => "io",
        CapErr::Link => "link",
        CapErr::TooLarge => "tooLarge",
    }
}

#[derive(Deserialize)]
struct LocalState {
    profile: Option<LsProfile>,
}
#[derive(Deserialize)]
struct LsProfile {
    info_cache: Option<BTreeMap<String, InfoCache>>,
}
#[derive(Deserialize)]
struct InfoCache {
    name: Option<String>,
}

#[derive(Deserialize)]
struct Prefs {
    extensions: Option<PrefExt>,
}
#[derive(Deserialize)]
struct PrefExt {
    settings: Option<BTreeMap<String, ExtRec>>,
}
#[derive(Deserialize)]
struct ExtRec {
    location: Option<i64>,
    state: Option<i64>,
    manifest: Option<Man>,
    #[allow(dead_code)]
    path: Option<IgnoredAny>,
}
#[derive(Deserialize)]
struct Man {
    name: Option<String>,
    version: Option<String>,
}

fn chromium_kind(location: Option<i64>) -> Option<&'static str> {
    match location {
        Some(1) => Some("store"),
        Some(2 | 3) => Some("external"),
        Some(6 | 8) => Some("policy"),
        Some(4) => Some("unpacked"),
        // built-in components (5, 9) are not extensions the user installed
        Some(5 | 9) => None,
        _ => Some("unknown"),
    }
}

/// The extensions of one Chromium profile. `Preferences` and `Secure Preferences` are merged by id (the name and version are in either).
fn chromium_extensions(dir: &Path) -> std::result::Result<Vec<ProfileExt>, &'static str> {
    let mut merged: BTreeMap<String, ProfileExt> = BTreeMap::new();
    let mut any = false;
    for file in ["Secure Preferences", "Preferences"] {
        let bytes = match paths::read_capped_at(&dir.join(file), MAX_PROFILE_FILE) {
            Ok(b) => b,
            Err(CapErr::NotFound) => continue,
            Err(e) => return Err(unread_code(e)),
        };
        any = true;
        let p: Prefs = serde_json::from_slice(&bytes).map_err(|_| "parse")?;
        for (id, rec) in p.extensions.and_then(|e| e.settings).unwrap_or_default().into_iter().take(MAX_EXTS) {
            if !valid_chromium_id(&id) {
                continue;
            }
            let Some(kind) = chromium_kind(rec.location) else { continue };
            let slot = merged.entry(id.clone()).or_insert(ProfileExt { id, name: None, version: None, kind: kind.into(), enabled: None, sources: Default::default() });
            // Either preferences file can mark a policy. Never let a store hint hide it.
            if slot.kind != kind && slot.kind != "unknown" && kind != "unknown" {
                slot.sources.ambiguous = true;
            }
            if kind == "policy" { slot.kind = kind.into(); }
            if let Some(m) = rec.manifest {
                if let (Some(a), Some(b)) = (&slot.version, &m.version) && *a != show(b) {
                    slot.sources.ambiguous = true;
                }
                slot.name = slot.name.take().or_else(|| m.name.map(|n| show(&n)));
                slot.version = slot.version.take().or_else(|| m.version.map(|n| show(&n)));
            }
            if let Some(s) = rec.state {
                slot.enabled = Some(s == 1);
            }
        }
    }
    if !any {
        return Err("notFound");
    }
    Ok(merged.into_values().collect())
}

#[derive(Deserialize)]
struct FfJson {
    addons: Option<Vec<FfAddon>>,
}
#[derive(Deserialize)]
struct FfAddon {
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    active: Option<bool>,
    version: Option<String>,
    location: Option<String>,
    #[serde(rename = "defaultLocale")]
    default_locale: Option<FfLocale>,
}
#[derive(Deserialize)]
struct FfLocale {
    name: Option<String>,
}

fn firefox_extensions(dir: &Path, budget: &mut xpi::Budget) -> std::result::Result<Vec<ProfileExt>, &'static str> {
    let bytes = paths::read_capped_at(&dir.join("extensions.json"), MAX_PROFILE_FILE).map_err(unread_code)?;
    let j: FfJson = serde_json::from_slice(&bytes).map_err(|_| "parse")?;
    let mut out = Vec::new();
    for a in j.addons.unwrap_or_default().into_iter().take(MAX_EXTS) {
        let (Some(id), Some("extension")) = (a.id, a.kind.as_deref()) else { continue };
        let kind = match a.location.as_deref() {
            Some("app-profile") => "store",
            Some("app-system-share" | "app-global" | "app-system-local" | "app-system-user") => "external",
            // the browser's own and its bundled add-ons are not the user's
            Some("app-builtin" | "app-builtin-addons" | "app-system-defaults") => continue,
            _ => "unknown",
        };
        let xpi = (kind == "store").then(|| budget.read(dir, &id, a.version.as_deref())).flatten();
        let sources = ExtensionSources { ambiguous: !valid_firefox_id(&id), xpi, ..Default::default() };
        out.push(ProfileExt { id: show(&id), name: a.default_locale.and_then(|l| l.name).map(|n| show(&n)), version: a.version.map(|v| show(&v)), kind: kind.into(), enabled: a.active, sources });
    }
    let mut ids = BTreeMap::new();
    for x in &out {
        *ids.entry(x.id.to_ascii_lowercase()).or_insert(0) += 1;
    }
    for x in &mut out {
        x.sources.ambiguous |= ids[&x.id.to_ascii_lowercase()] > 1;
    }
    Ok(out)
}

/// Firefox's `profiles.ini`: the folders of its `[ProfileN]` sections, relative ones resolved against the ini's folder. Nothing outside the data folder.
fn firefox_profiles(root: &Path) -> std::result::Result<Vec<(String, PathBuf)>, &'static str> {
    let bytes = paths::read_capped_at(&root.join("profiles.ini"), MAX_INI).map_err(unread_code)?;
    let text = String::from_utf8_lossy(&bytes);
    let (mut name, mut path, mut rel, mut in_profile) = (String::new(), String::new(), true, false);
    let mut out = Vec::new();
    let flush = |name: &mut String, path: &mut String, rel: &mut bool, out: &mut Vec<(String, PathBuf)>| {
        if !path.is_empty() {
            let p = path.replace('/', "\\");
            let full = if *rel { root.join(&p) } else { PathBuf::from(&p) };
            // a profile lies in the data folder: an absolute path elsewhere is not followed
            if same_or_inside(&full, root) && !p.split('\\').any(|c| c == "..") && out.len() < MAX_PROFILES {
                let n = if name.is_empty() { p.rsplit('\\').next().unwrap_or("").to_string() } else { std::mem::take(name) };
                out.push((n, full));
            }
        }
        name.clear();
        path.clear();
        *rel = true;
    };
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            if in_profile {
                flush(&mut name, &mut path, &mut rel, &mut out);
            }
            in_profile = l.to_ascii_lowercase().starts_with("[profile");
        } else if in_profile && let Some((k, v)) = l.split_once('=') {
            match k.trim().to_ascii_lowercase().as_str() {
                "name" => name = v.trim().to_string(),
                "path" => path = v.trim().to_string(),
                "isrelative" => rel = v.trim() != "0",
                _ => {}
            }
        }
    }
    if in_profile {
        flush(&mut name, &mut path, &mut rel, &mut out);
    }
    Ok(out)
}

fn chromium_profiles(data: &Path, elevated: bool) -> (Vec<BrowserProfile>, Option<String>) {
    if elevated {
        return (vec![], Some("elevated".into()));
    }
    let bytes = match paths::read_capped_at(&data.join("Local State"), MAX_PROFILE_FILE) {
        Ok(b) => b,
        Err(CapErr::NotFound) => return (vec![], Some("notFound".into())),
        Err(e) => return (vec![], Some(unread_code(e).into())),
    };
    let ls: LocalState = match serde_json::from_slice(&bytes) {
        Ok(l) => l,
        Err(_) => return (vec![], Some("parse".into())),
    };
    let mut out = Vec::new();
    for (dir, info) in ls.profile.and_then(|p| p.info_cache).unwrap_or_default().into_iter().take(MAX_PROFILES) {
        // the folder is a direct child of the data folder with a plain name: it is never a link or a path with parts
        if !valid_profile_dir(&dir) {
            continue;
        }
        let full = data.join(&dir);
        let name = show(&info.name.unwrap_or_else(|| dir.clone()));
        match chromium_extensions(&full) {
            Ok(extensions) => out.push(BrowserProfile { dir, name, extensions, unread: None }),
            Err(why) => out.push(BrowserProfile { dir, name, extensions: vec![], unread: Some(why.into()) }),
        }
    }
    (out, None)
}

fn firefox_profile_list(data: &Path, elevated: bool) -> (Vec<BrowserProfile>, Option<String>) {
    if elevated {
        return (vec![], Some("elevated".into()));
    }
    let list = match firefox_profiles(data) {
        Ok(l) => l,
        Err(why) => return (vec![], Some(why.into())),
    };
    let mut budget = xpi::Budget::default();
    let out = list
        .into_iter()
        .map(|(name, full)| {
            let dir = full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match firefox_extensions(&full, &mut budget) {
                Ok(extensions) => BrowserProfile { dir, name: show(&name), extensions, unread: None },
                Err(why) => BrowserProfile { dir, name: show(&name), extensions: vec![], unread: Some(why.into()) },
            }
        })
        .collect();
    (out, None)
}

fn data_dir_of(env: &Env, def: &BrowserDef) -> Option<PathBuf> {
    def.data.iter().find_map(|(known, sub)| env.folders.named.get(known).map(|p| p.join(sub))).filter(|p| crate::paths::look(p) == crate::paths::Look::Dir)
}

/// The program of a table browser among the `StartMenuInternet` commands: the same file name, and for Chromium (which shares `chrome.exe` with Chrome) a path with a `Chromium` folder.
fn exe_in(internet: &[(String, String, PathBuf)], def: &BrowserDef) -> Option<PathBuf> {
    internet
        .iter()
        .find(|(_, _, e)| e.file_name().is_some_and(|n| n.eq_ignore_ascii_case(def.exe)) && (def.key == "chromium") == e.to_string_lossy().to_ascii_lowercase().contains("\\chromium\\"))
        .map(|(_, _, e)| e.clone())
}

/// The program of a listed browser, by its key (`chrome`, `fork:<name>`), as the list found it.
pub(super) fn exe_of(env: &Env, key: &str) -> Option<PathBuf> {
    let internet = internet_browsers(env);
    if let Some(def) = BROWSERS.iter().find(|d| d.key == key) {
        return exe_in(&internet, def);
    }
    let name = key.strip_prefix("fork:")?;
    internet.into_iter().find(|(k, _, _)| show(k) == name).map(|(_, _, e)| e)
}

/// The browsers found (a table row whose data folder or program exists, or a `StartMenuInternet` fork with a probe layout) and their profiles.
pub fn browsers(env: &Env, elevated: bool) -> Vec<BrowserInfo> {
    let internet = internet_browsers(env);
    let mut out = Vec::new();
    for def in BROWSERS {
        let exe = exe_in(&internet, def);
        let data = data_dir_of(env, def);
        if exe.is_none() && data.is_none() {
            continue;
        }
        let (profiles, unread) = match &data {
            Some(d) if def.chromium => chromium_profiles(d, elevated),
            Some(d) => firefox_profile_list(d, elevated),
            None => (vec![], Some("notFound".into())),
        };
        out.push(BrowserInfo {
            key: def.key.into(),
            name: def.name.into(),
            chromium: def.chromium,
            exe: exe.map(|e| show(&e.display().to_string())),
            running: is_running(env, def.key, def.exe),
            verified: def.verified,
            profiles,
            unread,
        });
    }
    // forks: a registered browser the table does not know, with a portable layout beside its program
    for (key, display, exe) in &internet {
        let name = exe.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if BROWSERS.iter().any(|d| d.exe == name) {
            continue;
        }
        let Some(dir) = exe.parent() else { continue };
        // Build the known sibling names without accepting a parent step in any untrusted profile input.
        let parent = dir.parent().unwrap_or(dir);
        let layouts = [dir.join("User Data"), parent.join("Data"), parent.join("profile")];
        let Some(data) = layouts.iter().find(|l| crate::paths::look(&l.join("Local State")) == crate::paths::Look::File) else { continue };
        let (profiles, unread) = chromium_profiles(data, elevated);
        out.push(BrowserInfo { key: format!("fork:{}", show(key)), name: show(display), chromium: true, exe: Some(show(&exe.display().to_string())), running: is_running(env, key, &name), verified: false, profiles, unread });
    }
    out
}

/// The whole manager read. Profiles are not read by an elevated process.
pub fn list(env: &Env) -> BrowserList {
    list_with(env, crate::elevation::is_elevated())
}

pub fn list_with(env: &Env, elevated: bool) -> BrowserList {
    let mut unread = Vec::new();
    let mut browsers = browsers(env, elevated);
    let entries = registry_report(env, &mut unread, &mut browsers).into_iter().map(|f| f.entry).collect();
    BrowserList { browsers, entries, unread, elevated }
}

/// Where each of the given extension ids is installed, from the profile files: for the review of a removed program ("this extension is installed in
/// Chrome, Default"). An elevated process answers nothing.
pub fn usage(env: &Env, ids: &[String]) -> Vec<ExtUse> {
    if crate::elevation::is_elevated() {
        return vec![];
    }
    let wanted: Vec<&String> = ids.iter().filter(|i| valid_ext_id(i)).take(MAX_IDS).collect();
    let mut out = Vec::new();
    for b in browsers(env, false) {
        for p in &b.profiles {
            for e in &p.extensions {
                if wanted.iter().any(|w| **w == e.id) {
                    out.push(ExtUse { id: e.id.clone(), browser: b.name.clone(), profile: p.name.clone(), enabled: e.enabled });
                }
            }
        }
    }
    out
}
