//! The pure rules of the orphans report (docs/orphans.md, sections 4.2 and 4.3): the allow list, name hints, run records and the groups. No disk, no
//! registry: `orphans::find` feeds these functions with what it read.
use super::{OrphanGroup, RootKind};
use std::collections::HashMap;

/// A name as the matching rules compare it: lower case, letters and digits only.
pub(crate) fn squash_name(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphabetic() || c.is_numeric()).collect()
}

/// The words of a name (at least 3 letters, no stop word), lower case.
pub(crate) fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphabetic() || c.is_numeric()))
        .filter(|t| t.chars().count() >= 3 && !crate::scan::STOP_NAMES.contains(t))
        .map(str::to_string)
        .collect()
}

/// `<app>-updater` (electron-builder's download cache) is judged by `<app>`.
pub(crate) fn judged_name(name: &str) -> &str {
    let low = name.to_lowercase();
    if low.len() > "-updater".len() && low.ends_with("-updater") { &name[..name.len() - "-updater".len()] } else { name }
}

// ---------- the allow list (E3) ----------

const KNOWN_PF: &[&str] = &[
    "windows defender", "windows defender advanced threat protection", "windows mail", "windows media player", "windows multimedia platform", "windows nt",
    "windows photo viewer", "windows portable devices", "windows security", "windows sidebar", "windowspowershell", "internet explorer",
    "microsoft update health tools", "reference assemblies", "uninstall information", "msbuild", "dotnet", "windows kits", "microsoft.net", "microsoft sdks",
    "installshield installation information", "microsoft", "packages", "windows journal", "windows media components",
];
const KNOWN_PD: &[&str] = &[
    "packages", "regid.1991-06.com.microsoft", "ssh", "usoprivate", "usoshared", "softwaredistribution", "comms", "windowsholographicdevices",
    "desktop.ini", "device stage", "mozilla-1de4eec8-1241-4177-a864-e594e8d1fb38", "appv", "dbg", "intel", "amd", "nvidia", "nvidia corporation", "oracle", "sun",
    "templates", "start menu", "application data", "documents", "desktop", "favorites", "microsoft devdiv", "whesvc",
];
const KNOWN_RO: &[&str] = &["adobe", "sun", "oracle", "nvidia", "intel", "amd", "nuget", "mod.io"];
const KNOWN_LO: &[&str] = &[
    "d3dscache", "connecteddevicesplatform", "placeholdertilelogofolder", "publishers", "crashdumps", "virtualstore", "comms", "peerdistrepub", "nvidia",
    "nvidia corporation", "amd", "intel", "history", "temporary internet files", "application data", "elevateddiagnostics", "fontcache", "squirreltemp", "cef",
    "gdipfontcache", "dbg", "sentry", "unreal engine", "dlss5-feeder",
];
const KNOWN_LP: &[&str] = &["common"];
const KNOWN_LL: &[&str] = &["microsoft", "sun", "oracle", "temp"];

// shortcut: the allow list is by name per root, from three machines (docs/orphans.md); extend it with every W row the owner labels.
fn known_list(root: RootKind) -> &'static [&'static str] {
    match root {
        RootKind::ProgramFiles | RootKind::ProgramFilesX86 => KNOWN_PF,
        RootKind::ProgramData => KNOWN_PD,
        RootKind::Roaming => KNOWN_RO,
        RootKind::Local => KNOWN_LO,
        RootKind::LocalPrograms => KNOWN_LP,
        RootKind::LocalLow => KNOWN_LL,
    }
}

/// Windows, a driver or a shared runtime by name (`name` lower case).
pub(crate) fn known(root: RootKind, name: &str) -> bool {
    known_list(root).contains(&name)
}

#[cfg(test)]
pub(crate) fn known_lists() -> Vec<(RootKind, &'static [&'static str])> {
    RootKind::ALL.iter().map(|r| (*r, known_list(*r))).collect()
}

// ---------- hints (C) ----------

struct HintEntry {
    squash: String,
    label: String,
    tokens: Vec<String>,
    /// An exe name: equal to a folder name from 3 characters (`Roaming\vlc` and `vlc.exe`).
    exe: bool,
}

/// What a folder's name can be matched with: the names, publishers, package ids and top-level exe names of the listed programs.
#[derive(Default)]
pub(crate) struct Hints {
    entries: Vec<HintEntry>,
    /// Squashed names of listed programs and the leaves of their folders: a gone run record that names one is that program moved or renamed.
    listed: HashMap<String, String>,
}

/// A name hint: the program or publisher the folder's name looks like, and whether the match is strong (equality).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hint {
    pub text: String,
    pub strong: bool,
}

impl Hints {
    pub fn add_name(&mut self, name: &str, label: &str, also_listed: bool) {
        let sq = squash_name(name);
        if sq.chars().count() >= 3 {
            if also_listed {
                self.listed.insert(sq.clone(), label.to_string());
            }
            self.entries.push(HintEntry { squash: sq, label: label.to_string(), tokens: tokens(name), exe: false });
        }
    }

    /// An exe name from a program's folder (the squashed basename): equality only.
    pub fn add_exe(&mut self, base: &str, label: &str) {
        let sq = squash_name(base);
        if sq.chars().count() >= 3 {
            self.entries.push(HintEntry { squash: sq, label: label.to_string(), tokens: vec![], exe: true });
        }
    }

    /// The leaf of a program's folder.
    pub fn add_leaf(&mut self, leaf: &str, label: &str) {
        let sq = squash_name(leaf);
        if sq.chars().count() >= 3 {
            self.listed.insert(sq, label.to_string());
        }
    }

    pub fn listed_has(&self, squashed: &str) -> Option<&str> {
        self.listed.get(squashed).map(String::as_str)
    }

    /// Strong: the squashed name (at least 4) equals one of the entries. Weak: the words are a subset, the first word (at least 4) is the same, or one
    /// squashed name starts the other (both at least 4).
    pub fn of(&self, name: &str) -> Option<Hint> {
        let n = squash_name(name);
        if let Some(h) = self.entries.iter().find(|h| h.squash == n && (h.exe || n.chars().count() >= 4)) {
            return Some(Hint { text: h.label.clone(), strong: true });
        }
        let ft = tokens(name);
        if !ft.is_empty() {
            for h in &self.entries {
                if !h.tokens.is_empty() && ft.iter().all(|t| h.tokens.contains(t)) {
                    return Some(Hint { text: h.label.clone(), strong: false });
                }
            }
        }
        for h in &self.entries {
            if let (Some(f), Some(g)) = (ft.first(), h.tokens.first())
                && f.chars().count() >= 4
                && f == g
            {
                return Some(Hint { text: h.label.clone(), strong: false });
            }
            if n.chars().count() >= 4 && h.squash.chars().count() >= 4 && (n.starts_with(&h.squash) || h.squash.starts_with(&n)) {
                return Some(Hint { text: h.label.clone(), strong: false });
            }
        }
        None
    }
}

// ---------- run records (E9, A) ----------

/// Squashed path components that name no program.
const GENERIC_PARTS: &[&str] = &[
    "temp", "tmp", "microsoft", "windows", "programfiles", "programfilesx86", "users", "appdata", "local", "roaming", "locallow", "programs", "programdata",
    "downloads", "desktop", "documents", "steamapps", "common", "binaries", "win64", "win32", "bin", "app", "application",
];
/// Folder names inside a program's data folder that name nothing (a child must never match a run record by one of these).
const GENERIC_CHILD: &[&str] = &[
    "cache", "gpucache", "codecache", "logs", "log", "config", "data", "saved", "crashes", "crashpad", "temp", "tmp", "engine", "plugins", "default", "network",
    "userdata", "localstorage", "sessionstorage", "blobstorage", "shadercache", "dawncache", "grshadercache", "settings", "profiles", "backup", "backups",
    "updates", "update", "packages", "bin", "lib", "resources", "locales", "node", "nodemodules", "extensions", "storage",
];

/// One program that ran (a path from a run record, probed once).
#[derive(Clone, Debug)]
pub(crate) struct Run {
    /// Lower case, normalised.
    pub path: String,
    /// As the record spelled it (for display).
    pub shown: String,
    /// The exe is there or the probe could not tell (unknown counts as there).
    pub exists: bool,
    /// The exe and its folder were not found on a present fixed drive.
    pub gone: bool,
    /// The squashed path components (without the drive and the extension) that are not generic.
    pub parts: Vec<String>,
    /// The squashed file name without its extension.
    pub base: String,
    /// The folder above a version folder in the path (`...\OneDrive\25.087.0506.0001\x.exe`) when that folder is still there: the program
    /// updated itself into a new version folder, it was not removed.
    pub updated: Option<String>,
}

/// The squashed components of `path` that can name a program (`user` is the profile's folder name: not generic by itself, but never a program).
pub(crate) fn run_parts(path: &str, user: &str) -> Vec<String> {
    let u = squash_name(user);
    path.split('\\')
        .skip(1)
        .map(|c| squash_name(stem(c)))
        .filter(|c| c.chars().count() >= 3 && !GENERIC_PARTS.contains(&c.as_str()) && *c != u)
        .collect()
}

/// The name without its extension, as .NET's `GetFileNameWithoutExtension` does: `.claude` is an extension with no name.
fn stem(c: &str) -> &str {
    c.rfind('.').map_or(c, |i| &c[..i])
}

/// Exe names every program has (an uninstaller, a setup, a helper): two programs sharing one say nothing about a move.
fn generic_exe(base: &str) -> bool {
    ["unins", "uninstall", "setup", "install", "update", "helper", "crashpad", "crashreport", "elevate", "launcher", "notification", "main", "app"].iter().any(|g| base.starts_with(g))
}

/// The folder above the first version folder of `path` (`1.2.3`, `v1.2`, `app-1.2.3`), when at least two folders lead to it.
pub(crate) fn version_home(path: &str) -> Option<&str> {
    let mut at = 0;
    let comps: Vec<&str> = path.split('\\').collect();
    for (i, c) in comps.iter().enumerate() {
        let v = c.strip_prefix("app-").or_else(|| c.strip_prefix('v')).unwrap_or(c);
        let version = v.starts_with(|ch: char| ch.is_ascii_digit()) && v.contains('.') && v.chars().all(|ch| ch.is_ascii_digit() || ch == '.');
        if version && i >= 3 && i + 1 < comps.len() {
            return Some(&path[..at - 1]);
        }
        at += c.len() + 1;
    }
    None
}

/// The squashed file name of `path` without its extension.
pub(crate) fn run_base(path: &str) -> String {
    squash_name(stem(path.rsplit('\\').next().unwrap_or("")))
}

/// What the run records say about a folder.
pub(crate) struct Runs {
    pub recs: Vec<Run>,
    live_bases: HashMap<String, String>,
}

/// Why a gone program is not group A.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Gone {
    /// No gone run record names the folder.
    No,
    /// The paths of the gone records that name it (at most 3).
    Yes(Vec<String>),
    /// A gone record names it but the program moved or was renamed: group C with this note.
    Demoted(String),
}

impl Runs {
    pub fn new(recs: Vec<Run>) -> Runs {
        let mut live_bases = HashMap::new();
        for r in &recs {
            if r.exists && r.base.chars().count() >= 3 && !generic_exe(&r.base) {
                live_bases.entry(r.base.clone()).or_insert_with(|| r.shown.clone());
            }
        }
        Runs { recs, live_bases }
    }

    /// E9, step 1: an existing exe inside the folder (`folder` and its 8.3 spelling, lower case), whatever its name.
    pub fn inside(&self, folders: &[&str]) -> Option<&Run> {
        self.recs.iter().find(|r| r.exists && folders.iter().any(|f| r.path.starts_with(&format!("{}\\", f.trim_end_matches('\\')))))
    }

    /// E9, step 2: an existing exe whose path has a component named like the folder (equal, or one starting the other with at least 4 characters), or
    /// exactly like one of the folder's first-level children (at least 4 characters, never a generic one).
    pub fn named(&self, name: &str, children: &[String]) -> Option<&Run> {
        let f = squash_name(name);
        let cs: Vec<String> = children
            .iter()
            .map(|c| squash_name(c))
            .filter(|c| c.chars().count() >= 4 && !GENERIC_CHILD.contains(&c.as_str()) && !GENERIC_PARTS.contains(&c.as_str()))
            .collect();
        let fl = f.chars().count();
        self.recs.iter().filter(|r| r.exists).find(|r| {
            r.parts.iter().any(|c| {
                let cl = c.chars().count();
                (fl >= 3 && (*c == f || (fl >= 4 && cl >= 4 && (c.starts_with(&f) || f.starts_with(c.as_str()))))) || cs.contains(c)
            })
        })
    }

    /// Group A (4.3): a gone record has a component exactly equal to the folder's squashed name; demoted when the same exe name still runs elsewhere or
    /// another component names a listed program.
    pub fn gone(&self, name: &str, hints: &Hints) -> Gone {
        let f = squash_name(name);
        if f.chars().count() < 3 {
            return Gone::No;
        }
        let mut yes = Vec::new();
        for r in self.recs.iter().filter(|r| r.gone && r.parts.contains(&f)) {
            if let Some(home) = &r.updated {
                return Gone::Demoted(format!("{} -> {} (another version)", r.shown, home));
            }
            if r.base.chars().count() >= 3
                && let Some(live) = self.live_bases.get(&r.base)
            {
                return Gone::Demoted(format!("{} -> {}", r.shown, live));
            }
            if let Some(c) = r.parts.iter().find(|c| **c != f && hints.listed_has(c).is_some()) {
                return Gone::Demoted(format!("{} ~ {}", r.shown, hints.listed_has(c).unwrap_or_default()));
            }
            if yes.len() < 3 {
                yes.push(r.shown.clone());
            }
        }
        if yes.is_empty() { Gone::No } else { Gone::Yes(yes) }
    }
}

// ---------- groups ----------

/// The group of a folder that no exclusion removed (4.3): gone, then hint (strong, a demoted gone, weak), then empty, binaries, none.
pub(crate) fn group_of(hint: Option<&Hint>, gone: &Gone, files: u64, exes: u32) -> OrphanGroup {
    let strong = hint.is_some_and(|h| h.strong);
    if matches!(gone, Gone::Yes(_)) && !strong {
        OrphanGroup::Gone
    } else if hint.is_some() || matches!(gone, Gone::Demoted(_)) {
        OrphanGroup::Hint
    } else if files == 0 {
        OrphanGroup::Empty
    } else if exes > 0 {
        OrphanGroup::Binaries
    } else {
        OrphanGroup::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(path: &str, exists: bool, gone: bool) -> Run {
        Run { path: path.to_lowercase(), shown: path.to_string(), exists, gone, parts: run_parts(&path.to_lowercase(), "user"), base: run_base(&path.to_lowercase()), updated: None }
    }

    #[test]
    fn known_lowercase_unique() {
        for (root, list) in known_lists() {
            let mut seen = std::collections::HashSet::new();
            for n in list {
                assert_eq!(*n, n.to_lowercase(), "{root:?} {n}");
                assert!(seen.insert(*n), "{root:?} repeats {n}");
            }
        }
        assert!(known(RootKind::Roaming, "nuget") && !known(RootKind::Roaming, "chats"));
        assert!(known(RootKind::ProgramFilesX86, "windows nt"));
    }

    #[test]
    fn names_squash_and_split() {
        assert_eq!(squash_name("Music Transfer"), "musictransfer");
        assert_eq!(squash_name("a-b_c.1"), "abc1");
        assert_eq!(tokens("Microsoft Visual Studio Installer"), vec!["visual", "studio", "installer"]);
        assert_eq!(judged_name("termius-updater"), "termius");
        assert_eq!(judged_name("-updater"), "-updater");
        assert_eq!(judged_name("Zed"), "Zed");
        assert_eq!(run_parts(r"d:\2programs\zed\zed.exe", "user"), vec!["2programs", "zed", "zed"]);
        assert_eq!(run_parts(r"c:\users\user\appdata\local\programs\chats\yandex messenger.exe", "user"), vec!["chats", "yandexmessenger"]);
        assert_eq!(run_base(r"c:\x\yandex messenger.exe"), "yandexmessenger");
    }

    #[test]
    fn version_folders() {
        assert_eq!(version_home(r"c:\users\u\appdata\local\microsoft\onedrive\25.087.0506.0001\filesyncconfig.exe"), Some(r"c:\users\u\appdata\local\microsoft\onedrive"));
        assert_eq!(version_home(r"c:\users\u\appdata\local\discord\app-1.0.9187\discord.exe"), Some(r"c:\users\u\appdata\local\discord"));
        assert_eq!(version_home(r"d:\tools\godot\v4.2\godot.exe"), Some(r"d:\tools\godot"));
        assert_eq!(version_home(r"s:\ai\dash\tools\godot\godot_v4.7.2-stable_win64.exe"), None, "a version in the file name is not a folder");
        assert_eq!(version_home(r"c:\1.2\x.exe"), None, "too close to the drive");
        assert_eq!(version_home(r"c:\games\2024\x.exe"), None, "a number without a dot is not a version");
    }

    #[test]
    fn generic_exes_and_dot_names() {
        // Zed bug: every Inno Setup program has unins000.exe, so it says nothing about a move.
        assert!(generic_exe("unins000") && generic_exe("setup") && !generic_exe("zed"));
        // `.claude` has an empty stem, like .NET's GetFileNameWithoutExtension.
        assert_eq!(stem(".claude"), "");
        assert_eq!(stem("a.b.exe"), "a.b");
    }

    #[test]
    fn hint_strong_and_weak() {
        let mut h = Hints::default();
        h.add_name("VLC media player", "VLC media player", true);
        h.add_name("Logitech G HUB", "Logitech G HUB", true);
        h.add_exe("vlc", "vlc.exe (VLC media player)");
        h.add_name("Saber Interactive", "Saber Interactive", false);
        assert_eq!(h.of("vlc"), Some(Hint { text: "vlc.exe (VLC media player)".into(), strong: true }));
        assert_eq!(h.of("VLC Media Player").map(|x| x.strong), Some(true));
        assert_eq!(h.of("Saber").map(|x| x.strong), Some(false), "prefix is weak");
        assert_eq!(h.of("Logi").map(|x| x.strong), Some(false), "a prefix of 4 is a weak hint");
        assert!(h.of("Log").is_none(), "three letters are never a prefix hint");
        assert_eq!(h.of("Logitech Wheel").map(|x| x.strong), Some(false), "the same first word");
        assert!(h.of("zed").is_none());
        assert!(h.of("ab").is_none());
    }

    #[test]
    fn ran_exists_table() {
        let runs = Runs::new(vec![
            run(r"C:\Program Files\Foo\foo.exe", true, false),
            run(r"C:\Games\Studio\Game One\game.exe", true, false),
            run(r"D:\2Programs\Code\code.exe", true, false),
        ]);
        // step 1: an existing exe inside the folder, whatever the folder is called
        assert!(runs.inside(&[r"c:\program files\foo"]).is_some());
        assert!(runs.inside(&[r"c:\program files\fo"]).is_none());
        // step 2: by name
        assert!(runs.named("Foo", &[]).is_some());
        assert!(runs.named("Fo", &[]).is_none(), "a name of 2 letters never matches");
        // a LocalLow studio folder: excluded by the exact name of a child
        assert!(runs.named("Studio Owner", &["Game One".into()]).is_some());
        // a generic child never matches
        let g = Runs::new(vec![run(r"C:\x\cache\a.exe", true, false)]);
        assert!(g.named("chats", &["Cache".into(), "Code Cache".into()]).is_none());
        // `Roaming\chats` with a child `Code Cache` is not hidden by VS Code's `code.exe`
        assert!(runs.named("chats", &["Code Cache".into(), "GPUCache".into()]).is_none());
        assert!(runs.named("Code", &[]).is_some());
    }

    #[test]
    fn group_table() {
        let mut hints = Hints::default();
        hints.add_name("Steam", "Steam", true);
        hints.add_name("Space Marine 2", "Space Marine 2", true);
        let runs = Runs::new(vec![
            run(r"D:\2Programs\Zed\Zed.exe", false, true),
            run(r"D:\CodeBlocks\codeblocks.exe", false, true),
            run(r"D:\Steam\Games\Game\Game.exe", false, true),
            run(r"E:\SteamLibrary\Games\Game\Game.exe", true, false),
            run(r"C:\ProgramData\pbz\platform\steam\pbz.exe", false, true),
            run(r"C:\Program Files\Code\code.exe", true, false),
            run(r"C:\Users\user\AppData\Local\Programs\chats\yandex messenger.exe", false, true),
        ]);
        assert_eq!(runs.gone("Zed", &hints), Gone::Yes(vec![r"D:\2Programs\Zed\Zed.exe".into()]));
        assert_eq!(runs.gone("chats", &hints), Gone::Yes(vec![r"C:\Users\user\AppData\Local\Programs\chats\yandex messenger.exe".into()]));
        // exact equality only: `Code` is not `codeblocks`
        assert_eq!(runs.gone("Code", &hints), Gone::No);
        // a game moved to another Steam library: demoted
        assert!(matches!(runs.gone("Game", &hints), Gone::Demoted(n) if n.contains("SteamLibrary")));
        // a listed program's name as another component: demoted
        assert!(matches!(runs.gone("PBZ", &hints), Gone::Demoted(n) if n.contains("Steam")));
        assert_eq!(runs.gone("xy", &hints), Gone::No);
        // OneDrive updated itself (PC2, 2026-12-12): the old version folder is gone, the folder above it is there: demoted, not group A
        let mut od = run(r"C:\Users\u\AppData\Local\Microsoft\OneDrive\25.087.0506.0001\FileSyncConfig.exe", false, true);
        od.updated = version_home(&od.path).map(str::to_string);
        assert!(matches!(Runs::new(vec![od]).gone("OneDrive", &hints), Gone::Demoted(n) if n.contains("another version")));
        let strong = Hint { text: "Zed".into(), strong: true };
        let weak = Hint { text: "Zed".into(), strong: false };
        let gone = Gone::Yes(vec!["x".into()]);
        assert_eq!(group_of(None, &gone, 5, 0), OrphanGroup::Gone);
        assert_eq!(group_of(Some(&strong), &gone, 5, 0), OrphanGroup::Hint, "a strong hint beats gone");
        assert_eq!(group_of(Some(&weak), &gone, 5, 0), OrphanGroup::Gone);
        assert_eq!(group_of(None, &Gone::Demoted("n".into()), 5, 0), OrphanGroup::Hint);
        assert_eq!(group_of(Some(&weak), &Gone::No, 5, 0), OrphanGroup::Hint);
        assert_eq!(group_of(None, &Gone::No, 0, 0), OrphanGroup::Empty);
        assert_eq!(group_of(None, &Gone::No, 3, 1), OrphanGroup::Binaries, "binaries before none");
        assert_eq!(group_of(None, &Gone::No, 3, 0), OrphanGroup::None);
    }
}
