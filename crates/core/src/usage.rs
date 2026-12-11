//! Usage traces (docs/usage-traces.md): values Windows wrote about a program's files (MuiCache, the Compatibility Assistant store, AppCompat Layers,
//! UserAssist) whose own encoding decodes to the exact path of a file of the program that is gone. Values only, never keys; read only here, the apply
//! is the ordinary registry value delete of `ops`.
use crate::env::Env;
use crate::model::*;
use crate::paths::{is_local_abs, norm};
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
}

/// A trace found by `find`: the value, and the file it names.
#[derive(Debug, Clone)]
pub struct Trace {
    pub key: RegPath,
    pub name: String,
    pub path: PathBuf,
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

/// Which place a key is, if it is one: the roots of `env.app_compat`, MuiCache, or exactly `<UserAssist>\{GUID}\Count`.
pub fn place_of(env: &Env, key: &RegPath) -> Option<Place> {
    for r in &env.app_compat {
        if key.same(r) {
            return Some(if r.path.to_lowercase().ends_with("layers") { Place::Layers } else { Place::CompatStore });
        }
    }
    if key.same(&env.mui_cache) {
        return Some(Place::MuiCache);
    }
    let c = key.below(&env.user_assist)?;
    (c.len() == 2 && c[1] == "count" && guid_shape(&c[0])).then_some(Place::UserAssist)
}

/// The full path a value name encodes, if it encodes one this version reads. Pure except for the known-folder table of `env`.
// shortcut: UserAssist names with a GUID outside KNOWN_FOLDERS and AUMID names (`com.vendor.app`) are not read; MuiCache names that are not a path plus
// `.FriendlyAppName` or `.ApplicationCompany` are not read; no 8.3 spellings; upgrade: add a GUID or the AUMID places (docs/next-plan.md) when measured.
pub fn path_of(env: &Env, place: Place, name: &str) -> Option<PathBuf> {
    let abs = |s: &str| is_local_abs(Path::new(s)).then(|| PathBuf::from(s));
    match place {
        Place::Layers | Place::CompatStore => abs(name),
        Place::MuiCache => {
            let low = name.to_ascii_lowercase();
            let cut = [".friendlyappname", ".applicationcompany"].iter().find(|s| low.ends_with(*s))?;
            abs(&name[..name.len() - cut.len()])
        }
        Place::UserAssist => {
            let plain = rot13(name);
            if let Some(p) = abs(&plain) {
                return Some(p);
            }
            let (guid, rest) = plain.split_once('\\')?;
            let folder = KNOWN_FOLDERS.iter().find(|(g, _)| g.eq_ignore_ascii_case(guid)).map(|(_, n)| *n)?;
            let rest = rest.trim_start_matches('\\');
            (!rest.is_empty()).then(|| env.folders.named.get(folder).map(|f| f.join(rest)))?
        }
    }
}

/// One value of a place that decodes to a path.
pub(crate) struct Rec {
    pub key: RegPath,
    pub name: String,
    pub path: PathBuf,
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

/// The places of usage traces and the values they hold (the read loop of `find` without its filter); at most `cap` values are read per place.
/// The orphans report (docs/orphans.md) reads every program that ran from here.
pub(crate) fn ran(env: &Env, cap: usize) -> Ran {
    let mut places: Vec<(RegPath, Place)> = env.app_compat.iter().filter_map(|r| place_of(env, r).map(|p| (r.clone(), p))).collect();
    places.push((env.mui_cache.clone(), Place::MuiCache));
    let mut out = Ran { records: Vec::new(), failed: false, cut: false };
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
            if let Some(path) = path_of(env, place, &name) {
                out.records.push(Rec { key: key.clone(), name, path, place });
            }
        }
    }
    out
}

/// Every trace of a gone file of the program: each place, each value (at most MAX_READ per place), kept when its path is inside `dir` (not `dir`
/// itself) and nothing is there any more.
pub fn find(env: &Env, dir: &Path, links: &[String]) -> Vec<Trace> {
    ran(env, MAX_READ)
        .records
        .into_iter()
        .filter(|r| (inside(&r.path, dir) || is_link(r.place, &r.path, links)) && gone(&r.path))
        .take(MAX_KEPT)
        .map(|r| Trace { key: r.key, name: r.name, path: r.path, place: r.place })
        .collect()
}

fn inside(path: &Path, dir: &Path) -> bool {
    hits(path, dir, true) && norm(path) != norm(dir)
}

/// A UserAssist path equal to one of the shortcuts the program had when the operation began (the Programs folder is not the program's folder).
fn is_link(place: Place, path: &Path, links: &[String]) -> bool {
    place == Place::UserAssist && links.iter().any(|l| norm(Path::new(l)) == norm(path))
}

fn gone(p: &Path) -> bool {
    matches!(std::fs::symlink_metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

fn blk(code: BlockCode, detail: impl Into<String>) -> Block {
    Block { code, detail: detail.into() }
}

/// Why a usage value may not be deleted, if it may not (scan and apply, the same rules): it is one of the places, its name decodes to a path inside the
/// confirmed folder, no other program's folder holds that path, and the file is gone.
pub fn problem(ctx: &Ctx, key: &RegPath, name: &str) -> Option<Block> {
    let Some(place) = place_of(ctx.env, key) else { return Some(blk(BlockCode::ProtectedRegistry, "not a place of usage traces")) };
    let Some(dir) = ctx.refs_dir() else { return Some(blk(BlockCode::OutsideAllowedZone, "no confirmed program folder")) };
    let Some(path) = path_of(ctx.env, place, name) else { return Some(blk(BlockCode::Unsupported, "not a trace this version reads")) };
    if !inside(&path, dir) && !is_link(place, &path, &ctx.anchors.links) {
        return Some(blk(BlockCode::OutsideAllowedZone, "not a file of the program"));
    }
    if let Some(why) = crate::safety::points_into(ctx.theirs(), &path.to_string_lossy()) {
        return Some(blk(BlockCode::SharedWithOtherApp, why));
    }
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(blk(BlockCode::Unverifiable, format!("cannot look at {}: {e}", path.display()))),
        Ok(_) => Some(blk(BlockCode::AppStillInstalled, format!("{} is still there", path.display()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(find(env, Path::new(r"C:\a"), &[]).len(), 4, "every one of them is a gone file inside C:\\a");
    }
}
