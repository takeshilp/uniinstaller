//! Launcher games (roadmap 3f, Steam first; docs/launchers.md): a game whose Uninstall entry runs `steam.exe steam://uninstall/<id>`.
//! Steam removes the game itself, later and in its own process, so the process tree says nothing: the state is read from the launcher's files.
//! Everything read here (`libraryfolders.vdf`, `appmanifest_<id>.acf`) lies in a folder every user can write and is untrusted (`kv`).
use crate::kv::{self, ACF_CAP, KvError, Node, VDF_CAP};
use crate::model::{Launch, LauncherGame, LauncherKind};
use crate::paths::{file_id, is_local_abs, norm};
use std::io;
use std::path::{Path, PathBuf};

pub mod epic;

pub const STEAM_NOT_INSTALLED: &str = "STEAM_NOT_INSTALLED";
pub const STEAM_AMBIGUOUS: &str = "STEAM_AMBIGUOUS";

const URI: &str = "steam://uninstall/";

/// The Steam app id when `launch` is `steam.exe steam://uninstall/<1 to 10 digits>` and nothing else: the exact shape of the 12 game entries measured on
/// the owner's machine. Any other argument, a second argument or another exe name is not a Steam game (the unchanged flow).
// shortcut: the bare `steam://uninstall/<id>` form (no exe) is not supported (none on the owner's machine); resolve steam.exe from the Steam
// registry key if one shows up.
pub fn steam_id(launch: &Launch) -> Option<String> {
    if !launch.exe.file_name()?.to_str()?.eq_ignore_ascii_case("steam.exe") {
        return None;
    }
    let [arg] = launch.argv.as_slice() else { return None };
    let (scheme, id) = (arg.get(..URI.len())?, arg.get(URI.len()..)?);
    (scheme.eq_ignore_ascii_case(URI) && (1..=10).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.to_string())
}

/// The Steam root: the folder of the `steam.exe` the entry runs.
pub fn root(launch: &Launch) -> Option<&Path> {
    launch.exe.parent()
}

/// The `steamapps` folders Steam knows: the root's own, plus the `path` of every entry of `libraryfolders.vdf` (the new format
/// `"<n>" { "path" "..." }` and the old one `"<n>" "<path>"`). A path that is not a local absolute one is dropped. Err when the list exists
/// but cannot be read or parsed: the caller then cannot say that a game is gone.
pub fn libraries(root: &Path) -> Result<Vec<PathBuf>, String> {
    let apps = root.join("steamapps");
    let mut out = vec![apps.clone()];
    match kv::read_file(&apps.join("libraryfolders.vdf"), VDF_CAP) {
        Ok(n) => {
            let lf = n.get("libraryfolders").ok_or("libraryfolders.vdf has no libraryfolders")?;
            for (k, v) in lf.pairs() {
                if k.is_empty() || !k.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                let path = match v {
                    Node::Str(s) => Some(s.as_str()),
                    Node::Obj(_) => v.str("path"),
                };
                if let Some(p) = path.map(PathBuf::from).filter(|p| is_local_abs(p)).map(|p| p.join("steamapps"))
                    && !out.iter().any(|o| norm(o) == norm(&p))
                {
                    out.push(p);
                }
            }
        }
        Err(KvError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("libraryfolders.vdf: {e}")),
    }
    Ok(out)
}

/// A name that is one plain folder name: what Steam's `installdir` must be before `<library>\common\<installdir>` is believed.
pub fn valid_install_dir(s: &str) -> bool {
    const DEVICES: &[&str] = &["con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9"];
    let stem = s.split('.').next().unwrap_or("").to_lowercase();
    !s.is_empty()
        && s.chars().count() <= 255
        && s != "."
        && s != ".."
        && !s.ends_with(['.', ' '])
        && !s.chars().any(|c| c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        && !DEVICES.contains(&stem.as_str())
}

pub(crate) fn acf_path(library: &Path, id: &str) -> PathBuf {
    library.join(format!("appmanifest_{id}.acf"))
}

/// The `steamapps` folder an InstallLocation of the form `<library>\steamapps\common\<name>` lies in.
fn library_of_location(loc: &Path) -> Option<PathBuf> {
    let common = loc.parent().filter(|c| c.file_name().is_some_and(|n| n.eq_ignore_ascii_case("common")))?;
    let apps = common.parent().filter(|a| a.file_name().is_some_and(|n| n.eq_ignore_ascii_case("steamapps")))?;
    Some(apps.to_path_buf())
}

/// What the launcher's files say about this game, read before the uninstall (`ops::describe`). `Ok(None)`: not a launcher game. `Err(code)`:
/// it is one, but it cannot be handled (`STEAM_NOT_INSTALLED`: no library holds its acf, or none can be read; `STEAM_AMBIGUOUS`: two different
/// acfs); `describe` makes the code the `launch_error`, so `begin` refuses and the card offers the preview and forced removal.
pub fn detect(launch: &Launch, install_location: Option<&Path>) -> Result<Option<LauncherGame>, String> {
    let Some(id) = steam_id(launch) else { return Ok(None) };
    let Some(root) = root(launch) else { return Err(STEAM_NOT_INSTALLED.into()) };
    // A list that cannot be read still leaves the root's own library and the InstallLocation's: the game may be found there.
    let mut libs = libraries(root).unwrap_or_else(|_| vec![root.join("steamapps")]);
    if let Some(l) = install_location.and_then(library_of_location)
        && is_local_abs(&l)
        && !libs.iter().any(|o| norm(o) == norm(&l))
    {
        libs.push(l);
    }
    let mut found: Vec<(PathBuf, crate::model::FileId, Node)> = Vec::new();
    for lib in libs {
        let acf = acf_path(&lib, &id);
        let Ok(node) = kv::read_file(&acf, ACF_CAP) else { continue };
        if node.get("AppState").and_then(|s| s.str("appid")) != Some(id.as_str()) {
            continue;
        }
        let Ok(fid) = file_id(&acf) else { continue };
        // One library reached through two spellings (8.3, junction) is one library: judged by the acf's identity.
        if !found.iter().any(|(_, f, _)| *f == fid) {
            found.push((lib, fid, node));
        }
    }
    match found.len() {
        0 => Err(STEAM_NOT_INSTALLED.into()),
        1 => {
            let (library, _, node) = found.remove(0);
            let install_dir = node.get("AppState").and_then(|s| s.str("installdir")).filter(|d| valid_install_dir(d)).map(|d| library.join("common").join(d));
            Ok(Some(LauncherGame { kind: LauncherKind::Steam, app_id: id, library, install_dir }))
        }
        _ => Err(STEAM_AMBIGUOUS.into()),
    }
}

const UNREADABLE: &str = "a Steam library file cannot be read";

/// Why `folder` cannot be taken as the game `id`'s folder although it came from the registry or the acf: another game of the library names it too,
/// or a library file could not be read (fail closed: an acf that cannot be read might name it). `library` is the game's `steamapps` folder; an
/// operation made before this feature has none and takes it from the folder's own shape `<library>\common\<name>`, else this check refuses.
pub fn install_dir_problem(folder: &Path, library: Option<&Path>, id: &str) -> Option<&'static str> {
    const MAX_ACF: usize = 2000;
    let lib = match library.map(Path::to_path_buf).or_else(|| library_of_location(folder)) {
        Some(l) => l,
        None => return Some(UNREADABLE),
    };
    let Ok(rd) = std::fs::read_dir(&lib) else { return Some(UNREADABLE) };
    let mut seen = 0;
    for e in rd {
        let Ok(e) = e else { return Some(UNREADABLE) };
        let name = e.file_name().to_string_lossy().to_lowercase();
        let Some(num) = name.strip_prefix("appmanifest_").and_then(|n| n.strip_suffix(".acf")) else { continue };
        if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        seen += 1;
        let Ok(node) = kv::read_file(&e.path(), ACF_CAP) else { return Some(UNREADABLE) };
        if seen > MAX_ACF {
            return Some(UNREADABLE);
        }
        let Some(state) = node.get("AppState") else { return Some(UNREADABLE) };
        if state.str("appid") == Some(id) {
            continue;
        }
        if state.str("installdir").is_some_and(|d| valid_install_dir(d) && norm(&lib.join("common").join(d)) == norm(folder)) {
            return Some("another Steam game uses this folder");
        }
    }
    None
}

/// `<root>\steam\games\<40 hex>.ico`: the icons Steam registers for its games (12 of 12 on the owner's machine). Any other `DisplayIcon` of a
/// launcher game (steam.exe itself, a file in the game's folder) is not offered as the game's.
pub fn is_steam_icon(root: &Path, icon: &Path) -> bool {
    icon.parent().is_some_and(|p| norm(p) == norm(&root.join(r"steam\games")))
        && icon.extension().is_some_and(|e| e.eq_ignore_ascii_case("ico"))
        && icon.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The Steam account number of the signed-in user: `ActiveProcess\ActiveUser` when it is not zero (Steam running), else the `MostRecent "1"` user of
/// `<root>\config\loginusers.vdf` (a steamid64 minus 76561197960265728, which must be a positive 32-bit number). None when neither says: then no
/// account's `userdata` is taken for this user (docs/launchers.md).
pub fn account(env: &crate::env::Env, root: &Path) -> Option<u32> {
    const BASE: u64 = 76_561_197_960_265_728;
    let active = crate::registry::open(&env.steam, winreg::enums::KEY_READ).ok().and_then(|k| crate::registry::read_dword(&k, "ActiveUser")).filter(|n| *n != 0);
    if active.is_some() {
        return active;
    }
    let users = kv::read_file(&root.join(r"config\loginusers.vdf"), VDF_CAP).ok()?;
    users.get("users")?.pairs().iter().find(|(_, u)| u.str("MostRecent") == Some("1")).and_then(|(id, _)| id.parse::<u64>().ok()).and_then(|id| id.checked_sub(BASE)).and_then(|n| u32::try_from(n).ok()).filter(|n| *n != 0)
}

/// One place of a Steam game outside its folder that Steam leaves behind (docs/launchers.md): the path, what it is, and its group.
pub struct Place {
    pub path: PathBuf,
    pub detail: &'static str,
    pub group: crate::model::Group,
}

/// The places Steam keeps per game, as exact paths (not whether they exist): the library's shader cache, Workshop items and record, unfinished
/// download and temporary files, and the signed-in account's `userdata\<id>` only (`account`). Empty for a game whose library is an alias (a
/// junction or short name in the path): nothing is exempted from the zone rule there.
pub fn place_paths(g: &LauncherGame, root: &Path, account: Option<u32>) -> Vec<Place> {
    use crate::model::Group;
    let lib = g.library.as_path();
    let mut v = Vec::new();
    if g.kind != LauncherKind::Steam || !crate::paths::is_canonical(lib) || crate::paths::is_reparse(lib).unwrap_or(true) {
        return v;
    }
    let id = &g.app_id;
    v.push(Place { path: lib.join("shadercache").join(id), detail: "Steam's shader cache of this game", group: Group::ProgramFiles });
    v.push(Place { path: lib.join(r"workshop\content").join(id), detail: "Steam Workshop items of this game", group: Group::ProgramFiles });
    v.push(Place { path: lib.join("workshop").join(format!("appworkshop_{id}.acf")), detail: "Steam's Workshop record of this game", group: Group::ProgramFiles });
    v.push(Place { path: lib.join("downloading").join(id), detail: "Steam's unfinished download of this game", group: Group::ProgramFiles });
    v.push(Place { path: lib.join("temp").join(id), detail: "Steam's temporary files of this game", group: Group::ProgramFiles });
    if let Some(a) = account {
        v.push(Place { path: root.join("userdata").join(a.to_string()).join(id), detail: "this game's folder in your Steam account (may hold saves)", group: Group::Data });
    }
    v
}

/// The most places `saves` and `doc_places` report.
const SAVES_MAX: usize = 20;

/// Documents places that may hold a program's own files, report only (never a candidate): `Documents\<name>`, `Documents\My Games\<name>` and
/// `Saved Games\<name>` for each name. Existing, canonical, plain folders only (a junction is not listed); sorted, no duplicates, at most `SAVES_MAX`.
// shortcut: Documents places only (no Public Documents, no OneDrive copy when Documents is not redirected, no other drive); upgrade when users report
// files elsewhere.
pub(crate) fn doc_places(env: &crate::env::Env, names: &[String]) -> Vec<PathBuf> {
    let plain = |p: &Path| crate::paths::look(p) == crate::paths::Look::Dir && crate::paths::is_canonical(p) && !crate::paths::is_reparse(p).unwrap_or(true) && p.to_str().is_some();
    let named = &env.folders.named;
    let mut out: Vec<PathBuf> = Vec::new();
    for n in names {
        let places = [named.get("Documents").map(|d| d.join(n)), named.get("Documents").map(|d| d.join("My Games").join(n)), named.get("SavedGames").map(|s| s.join(n))];
        for p in places.into_iter().flatten() {
            if plain(&p) && !out.iter().any(|o| norm(o) == norm(&p)) {
                out.push(p);
            }
        }
    }
    out.sort_by_key(|p| norm(p));
    out.truncate(SAVES_MAX);
    out
}

/// Folders that may hold the game's saves, report only (never a candidate): the `doc_places` of the game's name variants and its folder name in
/// `common`, plus every other Steam account's `userdata\<number>\<id>` (all of them when the signed-in account is unknown). Sorted, at most `SAVES_MAX`.
pub fn saves(env: &crate::env::Env, g: &LauncherGame, display: &str, root: &Path, account: Option<u32>) -> Vec<PathBuf> {
    let plain = |p: &Path| crate::paths::look(p) == crate::paths::Look::Dir && crate::paths::is_canonical(p) && !crate::paths::is_reparse(p).unwrap_or(true) && p.to_str().is_some();
    let mut names = crate::scan::name_variants(display);
    names.extend(g.install_dir.as_deref().and_then(Path::file_name).and_then(|n| n.to_str()).map(str::to_string));
    let mut out: Vec<PathBuf> = Vec::new();
    if g.kind == LauncherKind::Steam {
        out = doc_places(env, &names);
        if let Ok(rd) = std::fs::read_dir(root.join("userdata")) {
            for e in rd.flatten().take(200) {
                let who = e.file_name();
                let who = who.to_str().unwrap_or("");
                let p = e.path().join(&g.app_id);
                if !who.is_empty() && who.bytes().all(|b| b.is_ascii_digit()) && Some(who) != account.map(|a| a.to_string()).as_deref() && plain(&p) && !out.iter().any(|o| norm(o) == norm(&p)) {
                    out.push(p);
                }
            }
        }
    }
    out.sort_by_key(|p| norm(p));
    out.truncate(SAVES_MAX);
    out
}

/// Whether `path` is one of this launcher game's places right now: `place_paths` for the signed-in account, or the game's own registered icon.
/// Only such a path loses the `OutsideAllowedZone` block, at scan and at apply.
pub fn is_place(env: &crate::env::Env, launch: &Launch, icon: Option<&Path>, path: &Path) -> bool {
    let (Some(g), Some(root)) = (launch.launcher.as_ref(), root(launch)) else { return false };
    steam_id(launch).is_some()
        && (icon.is_some_and(|i| norm(i) == norm(path) && is_steam_icon(root, i)) || place_paths(g, root, account(env, root)).iter().any(|p| norm(&p.path) == norm(path)))
}

/// `is_place` for a restore: the shape only (any account number). Restore puts back what an apply took, and the account was checked at that apply.
pub fn is_place_shape(launch: &Launch, icon: Option<&Path>, path: &Path) -> bool {
    let (Some(g), Some(root)) = (launch.launcher.as_ref(), root(launch)) else { return false };
    if steam_id(launch).is_none() {
        return false;
    }
    if icon.is_some_and(|i| norm(i) == norm(path) && is_steam_icon(root, i)) {
        return true;
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let p = norm(path);
    let user = p.strip_prefix(&format!("{}\\userdata\\", norm(root))).and_then(|r| r.split_once('\\')).is_some_and(|(a, id)| digits(a) && id == g.app_id);
    user || place_paths(g, root, None).iter().any(|x| norm(&x.path) == p)
}

/// What the launcher's files say about a game right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    /// Some library holds the game's acf: still installed (or being installed, updated, removed).
    Listed,
    /// No current library holds it.
    Gone,
    /// A file or folder could not be read, or the kind is unknown: counts as still installed everywhere (fail closed).
    Unknown,
}

fn has_acf(library: &Path, id: &str) -> GameState {
    match std::fs::metadata(acf_path(library, id)) {
        Ok(_) => GameState::Listed,
        Err(e) if e.kind() == io::ErrorKind::NotFound => GameState::Gone,
        Err(_) => GameState::Unknown,
    }
}

/// `Gone` only when no current library holds `appmanifest_<id>.acf`. The stored library is looked at first (one stat); only when the acf is not
/// there is the library list read, so a game Steam moved to another library is still `Listed`. A list that cannot be read, or a library folder
/// that does not exist (a drive unplugged), is `Unknown`.
pub fn state(root: &Path, id: &str, stored: Option<&Path>) -> GameState {
    if let Some(lib) = stored.filter(|l| crate::paths::look(l) == crate::paths::Look::Dir) {
        match has_acf(lib, id) {
            GameState::Gone => {}
            other => return other,
        }
    }
    let Ok(libs) = libraries(root) else { return GameState::Unknown };
    for lib in libs {
        if crate::paths::look(&lib) != crate::paths::Look::Dir {
            return GameState::Unknown;
        }
        match has_acf(&lib, id) {
            GameState::Gone => {}
            other => return other,
        }
    }
    GameState::Gone
}

// shortcut: operations made before this feature (no stored `launcher`) are read through their argv alone and get the key and the install folder only,
// no Steam places and no acf folder; upgrade if such operations matter after release.
/// The state of a launcher game from its launch record: None when `launch` is not a launcher game. An operation made before this feature
/// has no stored `launcher` and is read through its argv alone; a kind this build does not know is `Unknown`.
pub fn game_state(launch: &Launch) -> Option<GameState> {
    let id = steam_id(launch)?;
    let g = launch.launcher.as_ref();
    if g.is_some_and(|g| g.kind != LauncherKind::Steam) {
        return Some(GameState::Unknown);
    }
    Some(root(launch).map_or(GameState::Unknown, |r| state(r, &id, g.map(|g| g.library.as_path()))))
}

/// An elevated process never starts Steam: with no `steam.exe` running, the hand-off would make Steam run as administrator (docs/launchers.md, D12).
// shortcut: an elevated process with Steam not running refuses (`STEAM_START_FIRST`) instead of starting Steam unelevated; upgrade with a
// de-elevated launch if users run the GUI as administrator. Whether a hand-off from an elevated `steam.exe` to a user-level client works is not
// measured (the owner's manual check).
pub const STEAM_START_FIRST: &str = "STEAM_START_FIRST";
pub fn start_refused(elevated: bool, steam_running: bool) -> bool {
    elevated && !steam_running
}

/// The size of a game's folder as the settle rule sees it: entries, bytes, and whether the walk stopped at its cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sig {
    pub entries: u64,
    pub bytes: u64,
    pub truncated: bool,
}

const SIG_CAP: u64 = 20_000;
/// How often the wait takes a signature, and the gap that makes two of them "the same for a while".
pub const SIG_EVERY_MS: u64 = 2_000;
/// The longest the wait lets a folder keep changing (or a walk stay truncated) after the game left the library.
pub const SETTLE_MAX_MS: u64 = 10 * 60 * 1000;

/// A folder that does not exist is (0, 0): nothing left to delete. A read error counts as truncated (it never settles early).
pub fn signature(dir: Option<&Path>) -> Sig {
    let Some(dir) = dir else { return Sig { entries: 0, bytes: 0, truncated: false } };
    match crate::paths::walk(dir, SIG_CAP) {
        Ok(w) => Sig { entries: w.files, bytes: w.bytes, truncated: w.truncated },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Sig { entries: 0, bytes: 0, truncated: false },
        Err(_) => Sig { entries: 0, bytes: 0, truncated: true },
    }
}

/// When is a launcher removal over? The game has been `Gone` continuously and two signatures at least `SIG_EVERY_MS` apart are equal and not
/// truncated (a folder Steam is still deleting keeps changing; one with mods left in it is stable), or it has been `Gone` for `SETTLE_MAX_MS`.
/// Pure: the clock is the caller's.
// shortcut: completion is the acf plus a stable folder, not Steam's own "uninstalled" event; upgrade if a lab or owner run shows the scan racing
// Steam's deletion.
#[derive(Debug, Default)]
pub struct Settle {
    gone_since: Option<u64>,
    last: Option<(u64, Sig)>,
    /// The time (the caller's clock) when `observe` said done.
    pub gone_ms: u64,
}

impl Settle {
    pub fn observe(&mut self, now: u64, s: GameState, sig: Option<Sig>) -> bool {
        if s != GameState::Gone {
            self.gone_since = None;
            self.last = None;
            return false;
        }
        let since = *self.gone_since.get_or_insert(now);
        if now.saturating_sub(since) >= SETTLE_MAX_MS {
            self.gone_ms = now;
            return true;
        }
        if let Some(sig) = sig {
            if sig.truncated {
                self.last = None;
            } else {
                match self.last {
                    Some((t, prev)) if prev == sig => {
                        if now.saturating_sub(t) >= SIG_EVERY_MS {
                            self.gone_ms = now;
                            return true;
                        }
                    }
                    _ => self.last = Some((now, sig)),
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(exe: &str, argv: &[&str]) -> Launch {
        Launch { raw: String::new(), exe: PathBuf::from(exe), args: String::new(), argv: argv.iter().map(|s| s.to_string()).collect(), msi_product: None, package_full_name: None, launcher: None, ..Default::default() }
    }

    #[test]
    fn steam_id_table() {
        let id = |exe: &str, argv: &[&str]| steam_id(&launch(exe, argv));
        let ok = r"D:\Steam\steam.exe";
        assert_eq!(id(ok, &["steam://uninstall/1"]).as_deref(), Some("1"));
        assert_eq!(id(ok, &["steam://uninstall/1234567890"]).as_deref(), Some("1234567890"));
        assert_eq!(id(r"D:\Steam\STEAM.EXE", &["STEAM://Uninstall/77"]).as_deref(), Some("77"), "case-insensitive scheme and exe");
        for bad in ["steam://uninstall/12345678901", "steam://uninstall/", "steam://uninstall/123/../x", "steam://uninstall/12?x", "steam://uninstall/12 ", "steam://uninstall/1a", "steam://rungameid/12", "steam://uninstall/\u{661}"] {
            assert_eq!(id(ok, &[bad]), None, "{bad}");
        }
        assert_eq!(id(ok, &["steam://uninstall/1", "-silent"]), None, "two arguments");
        assert_eq!(id(ok, &[]), None);
        assert_eq!(id(r"D:\Steam\steam.exe.bak", &["steam://uninstall/1"]), None);
        assert_eq!(id(r"D:\Steam\notsteam.exe", &["steam://uninstall/1"]), None);
    }

    #[test]
    fn install_dir_table() {
        for good in ["Lab Game", "A Plague Tale Requiem", "Ubisoft Connect Services", "x.y", "名前"] {
            assert!(valid_install_dir(good), "{good}");
        }
        for bad in ["", ".", "..", "a\\b", "a/b", "C:x", "a*", "a?", "a\"b", "a<b", "a|b", "trail.", "trail ", "ctl\u{7}", "CON", "nul.txt", "Com1", "LPT9.log"] {
            assert!(!valid_install_dir(bad), "{bad:?}");
        }
        assert!(!valid_install_dir(&"x".repeat(256)) && valid_install_dir(&"x".repeat(255)));
    }

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn acf(id: &str, dir: &str) -> String {
        format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"installdir\"\t\t\"{dir}\"\n}}\n")
    }

    fn vdf(paths: &[&Path]) -> String {
        let body: String = paths.iter().enumerate().map(|(i, p)| format!("\t\"{i}\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n", p.display().to_string().replace('\\', "\\\\"))).collect();
        format!("\"libraryfolders\"\n{{\n{body}}}\n")
    }

    #[test]
    fn libraries_from_both_formats() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Steam");
        let lib2 = t.path().join("Lib2");
        write(&root.join(r"steamapps\libraryfolders.vdf"), &vdf(&[&root, &lib2]));
        assert_eq!(libraries(&root).unwrap(), vec![root.join("steamapps"), lib2.join("steamapps")], "the root once, then the other library");
        let old = format!("\"LibraryFolders\"\n{{\n\t\"TimeNextStatsReport\"\t\"1\"\n\t\"ContentStatsID\"\t\"2\"\n\t\"1\"\t\t\"{}\"\n\t\"2\"\t\t\"relative\\dir\"\n\t\"3\"\t\t\"\\\\host\\share\"\n}}\n", lib2.display().to_string().replace('\\', "\\\\"));
        write(&root.join(r"steamapps\libraryfolders.vdf"), &old);
        assert_eq!(libraries(&root).unwrap(), vec![root.join("steamapps"), lib2.join("steamapps")], "old format; relative and UNC paths dropped");
        write(&root.join(r"steamapps\libraryfolders.vdf"), "\"libraryfolders\" {");
        assert!(libraries(&root).is_err(), "a broken list is an error");
        write(&root.join(r"steamapps\libraryfolders.vdf"), "\"other\" \"x\"");
        assert!(libraries(&root).is_err());
        std::fs::remove_file(root.join(r"steamapps\libraryfolders.vdf")).unwrap();
        assert_eq!(libraries(&root).unwrap(), vec![root.join("steamapps")], "no list: the root's library only");
    }

    #[test]
    fn detect_finds_the_library_and_refuses_the_odd_cases() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Steam");
        let (lib2, lib3) = (t.path().join("Lib2"), t.path().join("Lib3"));
        write(&root.join(r"steamapps\libraryfolders.vdf"), &vdf(&[&root, &lib2, &lib3]));
        let l = launch(root.join("steam.exe").to_str().unwrap(), &["steam://uninstall/4242"]);
        assert_eq!(detect(&launch(r"D:\x\app.exe", &[]), None), Ok(None), "not a Steam game");
        assert_eq!(detect(&l, None), Err(STEAM_NOT_INSTALLED.to_string()), "no acf anywhere");
        write(&lib2.join(r"steamapps\appmanifest_4242.acf"), &acf("4242", "Lab Game"));
        let g = detect(&l, None).unwrap().unwrap();
        assert_eq!(g, LauncherGame { kind: LauncherKind::Steam, app_id: "4242".into(), library: lib2.join("steamapps"), install_dir: Some(lib2.join(r"steamapps\common\Lab Game")) });
        // an installdir that is not one plain name: the game still waits correctly, no folder is taken from Steam
        write(&lib2.join(r"steamapps\appmanifest_4242.acf"), &acf("4242", "..\\\\..\\\\Windows"));
        assert_eq!(detect(&l, None).unwrap().unwrap().install_dir, None);
        // an acf whose appid is another game's does not count
        write(&lib2.join(r"steamapps\appmanifest_4242.acf"), &acf("1", "Lab Game"));
        assert_eq!(detect(&l, None), Err(STEAM_NOT_INSTALLED.to_string()));
        // two different acfs: ambiguous
        write(&lib2.join(r"steamapps\appmanifest_4242.acf"), &acf("4242", "Lab Game"));
        write(&lib3.join(r"steamapps\appmanifest_4242.acf"), &acf("4242", "Lab Game"));
        assert_eq!(detect(&l, None), Err(STEAM_AMBIGUOUS.to_string()));
        // the same library spelled twice (a junction) is one library
        std::fs::remove_dir_all(lib3.join("steamapps")).unwrap();
        crate::paths::make_junction(&lib3.join("steamapps"), &lib2.join("steamapps")).unwrap();
        assert_eq!(detect(&l, None).unwrap().unwrap().library, lib2.join("steamapps"));
        // a broken list still finds a game in the root's library or the InstallLocation's library
        write(&root.join(r"steamapps\libraryfolders.vdf"), "\"libraryfolders\" {");
        assert_eq!(detect(&l, None), Err(STEAM_NOT_INSTALLED.to_string()));
        let loc = lib2.join(r"steamapps\common\Lab Game");
        assert_eq!(detect(&l, Some(&loc)).unwrap().unwrap().library, lib2.join("steamapps"));
    }

    #[test]
    fn state_follows_every_current_library() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Steam");
        let (lib2, lib3) = (t.path().join("Lib2"), t.path().join("Lib3"));
        write(&root.join(r"steamapps\libraryfolders.vdf"), &vdf(&[&root, &lib2, &lib3]));
        std::fs::create_dir_all(lib3.join("steamapps")).unwrap();
        let (a2, a1) = (lib2.join("steamapps"), root.join("steamapps"));
        write(&acf_path(&a2, "7"), &acf("7", "G"));
        assert_eq!(state(&root, "7", Some(&a2)), GameState::Listed);
        std::fs::remove_file(acf_path(&a2, "7")).unwrap();
        assert_eq!(state(&root, "7", Some(&a2)), GameState::Gone);
        // Steam moved the game to library 1: still listed, found through the list
        write(&acf_path(&a1, "7"), &acf("7", "G"));
        assert_eq!(state(&root, "7", Some(&a2)), GameState::Listed, "an acf moved to another library");
        assert_eq!(state(&root, "7", None), GameState::Listed, "an operation with no stored library");
        std::fs::remove_file(acf_path(&a1, "7")).unwrap();
        // a broken list with the game gone from the stored library: cannot say
        write(&root.join(r"steamapps\libraryfolders.vdf"), "\"libraryfolders\" {");
        assert_eq!(state(&root, "7", Some(&a2)), GameState::Unknown);
        write(&root.join(r"steamapps\libraryfolders.vdf"), &vdf(&[&root, &lib2, &lib3]));
        // a library folder that is not there (a drive unplugged)
        std::fs::remove_dir_all(lib3.join("steamapps")).unwrap();
        assert_eq!(state(&root, "7", Some(&a2)), GameState::Unknown);
        // the stored library itself gone, the game in another one
        std::fs::remove_dir_all(&a2).unwrap();
        write(&acf_path(&a1, "7"), &acf("7", "G"));
        assert_eq!(state(&root, "7", Some(&a2)), GameState::Listed);
        let mut l = launch(root.join("steam.exe").to_str().unwrap(), &["steam://uninstall/7"]);
        assert_eq!(game_state(&l), Some(GameState::Listed), "a launch with no stored game is read by its argv");
        l.launcher = Some(LauncherGame { kind: LauncherKind::Unknown, app_id: "7".into(), library: a1, install_dir: None });
        assert_eq!(game_state(&l), Some(GameState::Unknown));
        assert_eq!(game_state(&launch(r"C:\x\app.exe", &[])), None);
    }

    #[test]
    fn settle_rule_with_a_fake_clock() {
        let sig = |e: u64| Some(Sig { entries: e, bytes: e * 10, truncated: false });
        let mut s = Settle::default();
        assert!(!s.observe(0, GameState::Listed, None));
        assert!(!s.observe(1000, GameState::Gone, sig(5)), "the first signature only");
        assert!(!s.observe(1150, GameState::Gone, None));
        assert!(s.observe(3000, GameState::Gone, sig(5)), "two equal signatures 2 s apart");
        assert_eq!(s.gone_ms, 3000);
        // a shrinking folder keeps waiting, until the longest wait
        let mut s = Settle::default();
        for i in 0..100u64 {
            assert!(!s.observe(i * 2000, GameState::Gone, sig(1000 - i)), "step {i}");
        }
        assert!(s.observe(SETTLE_MAX_MS, GameState::Gone, sig(1)), "the longest wait ends it");
        // a truncated walk never settles early
        let mut s = Settle::default();
        let trunc = Some(Sig { entries: 20_001, bytes: 1, truncated: true });
        for i in 0..20u64 {
            assert!(!s.observe(i * 2000, GameState::Gone, trunc));
        }
        assert!(s.observe(SETTLE_MAX_MS + 5, GameState::Gone, trunc));
        // Listed or Unknown after Gone resets
        let mut s = Settle::default();
        assert!(!s.observe(0, GameState::Gone, sig(5)));
        assert!(!s.observe(1000, GameState::Unknown, None));
        assert!(!s.observe(2000, GameState::Gone, sig(5)), "a new first signature");
        assert!(s.observe(4000, GameState::Gone, sig(5)), "two equal signatures 2 s apart, counted from the new first one");
        let mut s = Settle::default();
        assert!(!s.observe(0, GameState::Gone, None));
        assert!(!s.observe(1, GameState::Unknown, None));
        assert!(!s.observe(SETTLE_MAX_MS, GameState::Gone, None), "the longest wait counts from the new gone, not the first");
    }

    #[test]
    fn places_and_their_shapes() {
        let t = tempfile::tempdir().unwrap();
        let base = crate::paths::canonical(t.path()).unwrap();
        let (root, lib) = (base.join("Steam"), base.join(r"Steam\steamapps"));
        std::fs::create_dir_all(&lib).unwrap();
        let g = LauncherGame { kind: LauncherKind::Steam, app_id: "4242".into(), library: lib.clone(), install_dir: None };
        assert_eq!(place_paths(&g, &root, Some(5)).len(), 6);
        let userdata = root.join(r"userdata\5\4242");
        assert!(place_paths(&g, &root, Some(5)).iter().any(|p| p.path == userdata && p.group == crate::model::Group::Data));
        assert_eq!(place_paths(&g, &root, None).len(), 5, "no account: no userdata");
        // a library reached through a junction is an alias: no places at all
        crate::paths::make_junction(&base.join("alias"), &lib).unwrap();
        let alias = LauncherGame { library: base.join("alias"), ..g.clone() };
        assert!(place_paths(&alias, &root, Some(5)).is_empty());
        assert!(place_paths(&LauncherGame { kind: LauncherKind::Unknown, ..g.clone() }, &root, Some(5)).is_empty());
        // the shape check of a restore takes any account number, but only this game's id and only the exact places
        let mut l = launch(root.join("steam.exe").to_str().unwrap(), &["steam://uninstall/4242"]);
        l.launcher = Some(g);
        let icon = root.join(format!(r"steam\games\{}.ico", "a".repeat(40)));
        for (p, want) in [
            (root.join(r"userdata\999\4242"), true),
            (root.join(r"userdata\999\4243"), false),
            (root.join(r"userdata\abc\4242"), false),
            (root.join(r"userdata\999\4242\remote"), false),
            (lib.join(r"shadercache\4242"), true),
            (lib.join(r"shadercache\4343"), false),
            (lib.join(r"common\Game"), false),
            (lib.join(r"workshop\appworkshop_4242.acf"), true),
            (icon.clone(), true),
            (root.join(r"steam\games\other.ico"), false),
        ] {
            assert_eq!(is_place_shape(&l, Some(&icon), &p), want, "{}", p.display());
        }
        assert!(!is_place_shape(&l, None, &icon), "the icon only when it is the entry's own");
        assert!(is_steam_icon(&root, &icon) && !is_steam_icon(&root, &root.join("steam.exe")) && !is_steam_icon(&root, &root.join(r"steam\games\zz.ico")));
    }

    #[test]
    fn start_decision_table() {
        assert!(start_refused(true, false));
        assert!(!start_refused(true, true) && !start_refused(false, false) && !start_refused(false, true));
    }

    #[test]
    fn signature_of_a_folder() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(signature(None), Sig { entries: 0, bytes: 0, truncated: false });
        assert_eq!(signature(Some(&t.path().join("none"))), Sig { entries: 0, bytes: 0, truncated: false });
        write(&t.path().join(r"g\a.txt"), "abc");
        write(&t.path().join(r"g\sub\b.txt"), "de");
        let s = signature(Some(&t.path().join("g")));
        assert_eq!((s.entries, s.truncated), (3, false));
        std::fs::remove_file(t.path().join(r"g\sub\b.txt")).unwrap();
        assert_ne!(signature(Some(&t.path().join("g"))), s, "a deletion changes it");
    }
}
