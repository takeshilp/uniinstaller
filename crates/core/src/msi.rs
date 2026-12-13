//! Windows Installer registrations (docs/msi.md): the manifest `ops::begin` stores before an MSI product's uninstaller runs, and
//! the rule that blocks paths another product still registers (`Live`, applied by `scan::eval_path`). Read-only.
use crate::env::Env;
use crate::model::{Block, BlockCode, MsiManifest, MsiPath};
use crate::paths::{canonical, is_inside, is_local_abs, norm};
use crate::registry;
use crate::{Error, Result};
use std::path::{Path, PathBuf};
use winreg::enums::{KEY_QUERY_VALUE, KEY_READ};

/// Per-machine installations register under this SID.
const MACHINE_SID: &str = "S-1-5-18";
// shortcut: at most MAX_PATHS key paths per product are kept; the rest give no evidence; raise it if `real_system_msi_counts` shows a
// listed product above it.
pub const MAX_PATHS: usize = 5000;

/// One component registration: under `UserData\<sid>\Components\<component key>`, value `<client>` (a squished product code, all zeros
/// for a permanent component) = `<raw>` key path (REG_SZ or REG_EXPAND_SZ, not expanded). The component key name is not kept: nothing
/// uses it.
pub(crate) struct Reg {
    pub sid: String,
    pub client: String,
    pub raw: String,
}

/// Every text value of every component key of every SID. A missing key is empty, any other read error fails (fail closed).
// shortcut: reads every component key on each check (25,087 keys, 25,418 values on the owner's machine), the keys' values on up to 8 threads; cache per
// session if slow.
pub(crate) fn registrations(env: &Env) -> Result<Vec<Reg>> {
    registrations_in(env, std::thread::available_parallelism().map_or(1, |n| n.get()).min(8))
}

/// `registrations` with the component keys' values read on `threads` threads, in contiguous chunks put together in the order of the sequential walk (the SIDs
/// and component names are listed on the calling thread); the result does not depend on the count (`registrations_threads_equal_sequential`). On errors the
/// one of the first chunk that failed is returned: the one the sequential walk meets first.
fn registrations_in(env: &Env, threads: usize) -> Result<Vec<Reg>> {
    let root = match registry::open(&env.installer_data, KEY_READ) {
        Ok(k) => k,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error(format!("cannot read the Windows Installer registrations: {e}"))),
    };
    // (sid, component key name) in order
    let mut keys: Vec<(String, String)> = Vec::new();
    for sid in root.enum_keys() {
        let sid = sid?;
        let comps = match root.open_subkey_with_flags(format!(r"{sid}\Components"), KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(Error(format!("cannot read the Windows Installer registrations: {e}"))),
        };
        for c in comps.enum_keys() {
            keys.push((sid.clone(), c?));
        }
    }
    // the values of a run of component keys, each opened below this thread's own handle to the root
    let read = |chunk: &[(String, String)]| -> Result<Vec<Reg>> {
        let root = registry::open(&env.installer_data, KEY_READ)?;
        let mut out = Vec::new();
        for (sid, c) in chunk {
            let ck = root.open_subkey_with_flags(format!(r"{sid}\Components\{c}"), KEY_QUERY_VALUE)?;
            for v in ck.enum_values() {
                let (client, value) = v?;
                let Some(raw) = registry::raw_text(&value) else { continue };
                out.push(Reg { sid: sid.clone(), client, raw });
            }
        }
        Ok(out)
    };
    if threads <= 1 || keys.len() < 2 {
        return read(&keys);
    }
    let parts: Vec<Result<Vec<Reg>>> = std::thread::scope(|s| {
        let workers: Vec<_> = keys.chunks(keys.len().div_ceil(threads)).map(|chunk| s.spawn(|| read(chunk))).collect();
        workers.into_iter().map(|w| w.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
    });
    let mut out = Vec::new();
    for p in parts {
        out.extend(p?);
    }
    Ok(out)
}

/// Every product code Windows Installer knows (`UserData\<sid>\Products` key names, unsquished, upper case). A missing key is empty, any other read
/// error fails. The orphans report (docs/orphans.md) uses it to tell a known GUID folder from an unknown one.
pub(crate) fn product_codes(env: &Env) -> Result<Vec<String>> {
    let fail = |e: std::io::Error| Error(format!("cannot read the Windows Installer products: {e}"));
    let root = match registry::open(&env.installer_data, KEY_READ) {
        Ok(k) => k,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(fail(e)),
    };
    let mut out = Vec::new();
    for sid in root.enum_keys() {
        match root.open_subkey_with_flags(format!(r"{}\Products", sid.map_err(fail)?), KEY_READ) {
            Ok(p) => out.extend(p.enum_keys().flatten().filter_map(|n| unsquish(&n))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(fail(e)),
        }
    }
    Ok(out)
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` from the squished form Windows Installer uses as a registry key name (the digits of the
/// first three groups reversed, the last eight pairs swapped), or None.
pub(crate) fn unsquish(s: &str) -> Option<String> {
    if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut groups = Vec::new();
    let mut at = 0;
    for n in [8, 4, 4, 2, 2, 2, 2, 2, 2, 2, 2] {
        groups.push(s[at..at + n].chars().rev().collect::<String>());
        at += n;
    }
    Some(format!("{{{}-{}-{}-{}{}-{}}}", groups[0], groups[1], groups[2], groups[3], groups[4], groups[5..].concat()).to_uppercase())
}

/// The squished form of `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` (the key name Windows Installer uses under `Installer\Products`), or None for any other text.
/// The same digit shuffle as `unsquish`, so it is its own inverse.
pub(crate) fn squish(guid: &str) -> Option<String> {
    let groups: Vec<&str> = guid.strip_prefix('{')?.strip_suffix('}')?.split('-').collect();
    if groups.iter().map(|g| g.len()).collect::<Vec<_>>() != [8, 4, 4, 4, 12] {
        return None;
    }
    // `unsquish` checks the hex digits; its output holds the shuffled digits
    Some(unsquish(&groups.concat())?.chars().filter(char::is_ascii_hexdigit).collect())
}

/// The all-zero client name marks a permanent component.
fn permanent(client: &str) -> bool {
    client.bytes().all(|b| b == b'0')
}

/// Whether `client` is the squished form of `product`.
fn client_is(client: &str, product: &str) -> bool {
    unsquish(client).is_some_and(|c| c.eq_ignore_ascii_case(product))
}

/// A local key path: the registered file, or the folder of a folder component (Windows Installer writes it with a trailing `\`).
#[derive(Debug, PartialEq)]
pub(crate) struct KeyPath {
    pub path: PathBuf,
    pub folder: bool,
}

/// For the blocking rule (fail closed): trimmed; `X:\...`, or the SharedDLLs-counted form `X?\...` read as `X:\...`; anything
/// `paths::is_local_abs` accepts. Registry (`00:`..`23:`), assembly (`<\`, `>\`), empty, UNC and relative forms give None.
pub(crate) fn key_path_loose(raw: &str) -> Option<KeyPath> {
    let t = raw.trim();
    let s = match t.as_bytes() {
        // byte 0 is ASCII and byte 1 is `?`, so both slices are on char boundaries
        [drive, b'?', b'\\', ..] if drive.is_ascii_alphabetic() => format!("{}:{}", &t[..1], &t[2..]),
        _ => t.to_string(),
    };
    let p = Path::new(&s);
    is_local_abs(p).then(|| KeyPath { path: p.components().collect(), folder: s.ends_with(['\\', '/']) })
}

/// For evidence (vendor text that may be offered for removal): exactly `X:\` followed by plain names. None for white space around it, an
/// empty, `.` or `..` component, a component ending with `.` or a space, a `:` after the drive (alternate streams), `* ? " < > | /`, a
/// control character, a drive root, the `X?\` form, or more than 32,767 bytes. Never expanded.
pub(crate) fn key_path_strict(raw: &str) -> Option<KeyPath> {
    let b = raw.as_bytes();
    if raw.len() > 32_767 || b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' || raw.trim() != raw {
        return None;
    }
    let rest = &raw[3..];
    if rest.chars().any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|' | '/')) {
        return None;
    }
    let body = rest.strip_suffix('\\').unwrap_or(rest);
    if body.is_empty() || body.split('\\').any(|p| p.is_empty() || p == "." || p == ".." || p.ends_with('.') || p.ends_with(' ')) {
        return None;
    }
    Some(KeyPath { path: Path::new(&raw[..3]).join(body), folder: rest.ends_with('\\') })
}

/// `S-1-5-18` and this process's user (the helper refuses other accounts, so it is the GUI's user).
fn own_sids() -> Vec<String> {
    std::iter::once(MACHINE_SID.to_string()).chain(crate::elevation::user_sid().ok()).collect()
}

/// What Windows Installer registered for `product` (`{GUID}`): per-machine key paths, and this user's per-user key paths inside the user's
/// own profile folder, that pass `key_path_strict`; deduplicated, sorted by normalised path, at most MAX_PATHS. Read-only; `ops::begin`
/// calls it before the uninstaller can remove the registrations.
// shortcut: a per-user package is installed without rights and decides what it registers, so its paths count only inside the user's own
// profile; a per-user program that installs elsewhere gets no evidence.
pub fn capture(env: &Env, product: &str) -> Result<MsiManifest> {
    let own = own_sids();
    let mut paths: Vec<MsiPath> = registrations(env)?
        .iter()
        .filter(|r| own.iter().any(|s| s.eq_ignore_ascii_case(&r.sid)) && client_is(&r.client, product))
        .filter_map(|r| {
            let k = key_path_strict(&r.raw)?;
            let machine = r.sid.eq_ignore_ascii_case(MACHINE_SID);
            (machine || env.folders.profile.as_deref().is_some_and(|p| is_inside(&k.path, p))).then_some(MsiPath { path: k.path, folder: k.folder })
        })
        .collect();
    paths.sort_by_cached_key(|p| norm(&p.path));
    paths.dedup_by(|a, b| norm(&a.path) == norm(&b.path));
    paths.truncate(MAX_PATHS);
    Ok(MsiManifest { product: product.to_uppercase(), paths })
}

#[derive(Clone, Copy)]
enum Why {
    Ours,
    Permanent,
    Other,
}

/// A registration the rule must respect: its key path and its component folder (normalised), how it is shown and why it blocks.
struct Hit {
    path: String,
    dir: String,
    shown: String,
    why: Why,
}

/// The canonical form of a path spelled with an 8.3 name (`~`), when it differs.
fn long_form(p: &Path) -> Option<PathBuf> {
    let n = norm(p);
    if !n.contains('~') {
        return None;
    }
    canonical(p).ok().filter(|c| norm(c) != n)
}

/// Registrations and SharedDLLs entries, read once per scan and once per apply call, for an operation with a manifest (docs/msi.md).
pub struct Live {
    hits: Vec<Hit>,
    shared: Vec<String>,
}

impl Live {
    /// Reads every registration (all SIDs) and both SharedDLLs views. Any read error other than a missing key fails (fail closed).
    // shortcut: every scan and apply of an MSI operation reads all registrations (about 0.18 s on 8 threads, 0.5 s on one, release; a scan starts the read
    // early, `scan::prefetch`); cache per session together with force.rs if it gets slow.
    pub fn read(env: &Env, m: &MsiManifest) -> Result<Live> {
        Ok(Live::build(&registrations(env)?, &m.product, &own_sids(), shared_dlls(env)?))
    }

    /// Our live registrations give AppStillInstalled; permanent ones (ours included: the package keeps them on purpose) and everything else
    /// (other products, the same product under another user's SID) give SharedWithOtherApp.
    // shortcut: hits are compared as normalised text; an 8.3 spelling (`~`) is also resolved with `paths::canonical`, a key path reached
    // through a junction or SUBST is not; resolve every hit if `real_system_msi_counts` shows such paths.
    pub(crate) fn build(regs: &[Reg], product: &str, own: &[String], shared: Vec<String>) -> Live {
        let mut hits = Vec::new();
        for r in regs {
            let Some(k) = key_path_loose(&r.raw) else { continue };
            let why = if own.iter().any(|s| s.eq_ignore_ascii_case(&r.sid)) && client_is(&r.client, product) {
                Why::Ours
            } else if permanent(&r.client) {
                Why::Permanent
            } else {
                Why::Other
            };
            let shown = k.path.display().to_string();
            let hit = |p: &Path| {
                let path = norm(p);
                let dir = if k.folder { path.clone() } else { p.parent().map(norm).unwrap_or_default() };
                Hit { path, dir, shown: shown.clone(), why }
            };
            hits.extend(long_form(&k.path).map(|c| hit(&c)));
            hits.push(hit(&k.path));
        }
        Live { hits, shared }
    }

    /// The block for a candidate path, if any: a registration at or below it, a registration whose component folder holds a non-folder
    /// candidate directly (it may be an unregistered file of that component), or a SharedDLLs entry at or below it. The first match wins.
    // Paths are normalised once, so a scan with 25,000 registrations stays cheap.
    pub fn block(&self, path: &Path, is_dir: bool) -> Option<Block> {
        let p = norm(path);
        let pre = if p.ends_with('\\') { p.clone() } else { format!("{p}\\") };
        let under = |x: &str| x == p || x.starts_with(&pre);
        let parent = path.parent().map(norm);
        if let Some(h) = self.hits.iter().find(|h| under(&h.path) || (!is_dir && parent.as_deref() == Some(h.dir.as_str()))) {
            let (code, detail) = match h.why {
                Why::Ours => (BlockCode::AppStillInstalled, format!("Windows Installer still lists the program for {}", h.shown)),
                Why::Permanent => (BlockCode::SharedWithOtherApp, format!("Windows Installer keeps {} as a permanent component", h.shown)),
                Why::Other => (BlockCode::SharedWithOtherApp, format!("Windows Installer registers {} for another product or another user", h.shown)),
            };
            return Some(Block { code, detail, path: None });
        }
        let s = self.shared.iter().find(|s| under(s))?;
        Some(Block { code: BlockCode::SharedWithOtherApp, detail: format!("another installer counts a reference to {s} (SharedDLLs)"), path: None })
    }
}

/// The value names of both SharedDLLs views that are local paths, normalised (8.3 spellings also canonical).
// shortcut: SharedDLLs is writable by any signed-in user and unbounded: a huge list only slows an elevated scan (it can only add blocks);
// cap it if it shows up.
pub(crate) fn shared_dlls(env: &Env) -> Result<Vec<String>> {
    let fail = |e: std::io::Error| Error(format!("cannot read SharedDLLs: {e}"));
    let mut out = Vec::new();
    for key in &env.shared_dlls {
        let k = match registry::open(key, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(fail(e)),
        };
        for v in k.enum_values() {
            let (name, _) = v.map_err(fail)?;
            let Some(k) = key_path_loose(&name) else { continue };
            out.extend(long_form(&k.path).map(|c| norm(&c)));
            out.push(norm(&k.path));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The chunked reader returns the sequential reader's registrations in the same order: 3 SIDs and 300 component keys with text, expandable text, numbers
    /// and several values each.
    #[test]
    fn registrations_threads_equal_sequential() {
        use winreg::RegValue;
        use winreg::enums::{KEY_ALL_ACCESS, RegType};
        let dir = tempfile::tempdir().unwrap();
        let tag = format!("msir{}", std::process::id());
        let env = crate::sandbox::seed(dir.path(), &tag).unwrap();
        for (n, sid) in ["S-1-5-18", "S-1-5-21-1-2-3-1001", "S-1-5-21-1-2-3-1002"].into_iter().enumerate() {
            let comps = env.installer_data.child(sid).child("Components");
            for i in 0..100 {
                let k = registry::create(&comps.child(&format!("{i:03}comp{n}")), KEY_ALL_ACCESS).unwrap();
                k.set_value("11111111111111111111111111111111", &format!(r"C:\PF\App{n}\{i}.dll")).unwrap();
                if i % 3 == 0 {
                    let text: Vec<u8> = format!(r"%ProgramFiles%\x{i}").encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
                    k.set_raw_value("22222222222222222222222222222222", &RegValue { bytes: std::borrow::Cow::Owned(text), vtype: RegType::REG_EXPAND_SZ }).unwrap();
                }
                if i % 4 == 0 {
                    k.set_value("33333333333333333333333333333333", &(i as u32)).unwrap();
                }
            }
        }
        // a SID without a Components key is skipped
        registry::create(&env.installer_data.child("S-1-5-21-9-9-9-1"), KEY_ALL_ACCESS).unwrap();
        let show = |r: Vec<Reg>| r.into_iter().map(|r| format!("{}|{}|{}", r.sid, r.client, r.raw)).collect::<Vec<_>>();
        let one = show(registrations_in(&env, 1).unwrap());
        let (four, seven) = (show(registrations_in(&env, 4).unwrap()), show(registrations_in(&env, 7).unwrap()));
        let _ = crate::sandbox::clean(dir.path(), &tag);
        assert_eq!(one.len(), 300 + 3 * 34, "text values only: one per key and 34 expandable ones per SID (the numbers are skipped)");
        assert_eq!(one, four);
        assert_eq!(one, seven);
    }

    /// Read-only, real machine: both readers return the same registrations; prints the milliseconds of each.
    #[test]
    #[ignore = "reads the real Windows Installer registrations"]
    fn registrations_real_system() {
        let env = Env::system().unwrap();
        let time = |n: usize| {
            let t = std::time::Instant::now();
            let r = registrations_in(&env, n).unwrap();
            (t.elapsed().as_millis(), r.into_iter().map(|r| format!("{}|{}|{}", r.sid, r.client, r.raw)).collect::<Vec<_>>())
        };
        for _ in 0..3 {
            let (a, one) = time(1);
            let (b, eight) = time(8);
            println!("registrations: {} values, 1 thread {a} ms, 8 threads {b} ms", one.len());
            assert_eq!(one, eight);
        }
    }

    #[test]
    fn unsquish_product_codes() {
        // The real Node.js product, and a synthetic one.
        assert_eq!(unsquish("BDC6334C04C08B84F92B32335DE85C5C").as_deref(), Some("{C4336CDB-0C40-48B8-9FB2-2333D58EC5C5}"));
        assert_eq!(unsquish("87654321CBA90FED21436587A9CBED0F").as_deref(), Some("{12345678-9ABC-DEF0-1234-56789ABCDEF0}"));
        assert_eq!(unsquish("87654321CBA90FED21436587A9CBED0"), None, "31 digits");
        assert_eq!(unsquish("87654321CBA90FED21436587A9CBED0FF"), None, "33 digits");
        assert_eq!(unsquish("87654321CBA90FED21436587A9CBED0G"), None, "not hex");
        assert_eq!(unsquish(""), None);
    }

    #[test]
    fn squish_is_the_inverse_of_unsquish() {
        for (sq, guid) in [
            ("BDC6334C04C08B84F92B32335DE85C5C", "{C4336CDB-0C40-48B8-9FB2-2333D58EC5C5}"),
            ("87654321CBA90FED21436587A9CBED0F", "{12345678-9ABC-DEF0-1234-56789ABCDEF0}"),
        ] {
            assert_eq!(squish(guid).as_deref(), Some(sq));
            assert_eq!(squish(&guid.to_lowercase()).as_deref(), Some(sq), "case does not matter");
            assert_eq!(unsquish(&squish(guid).unwrap()).as_deref(), Some(guid));
        }
        for bad in ["", "SandboxNotes", "C4336CDB-0C40-48B8-9FB2-2333D58EC5C5", "{C4336CDB-0C40-48B8-9FB2-2333D58EC5C}", "{C4336CDB0C4048B89FB22333D58EC5C5}", "{C4336CDB-0C40-48B8-9FB2-2333D58EC5CG}"] {
            assert_eq!(squish(bad), None, "{bad}");
        }
    }

    #[test]
    fn strict_key_paths() {
        let long = format!(r"C:\{}", "a".repeat(297));
        for (raw, path, folder) in [
            (r"C:\PF\App\a.exe", r"C:\PF\App\a.exe", false),
            (r"C:\PF\App\", r"C:\PF\App", true),
            (r"d:\x y\z.dll", r"d:\x y\z.dll", false),
            (long.as_str(), long.as_str(), false),
        ] {
            let k = key_path_strict(raw).unwrap_or_else(|| panic!("{raw}"));
            assert_eq!((k.path.to_str().unwrap(), k.folder), (path, folder), "{raw}");
        }
        let huge = format!(r"C:\{}", "a".repeat(32_765));
        for raw in [
            "", r"\", "C:", r"C:\", r"C:\\", "C:relative", "C:/x/y", r"\\server\share\x", r"\\?\C:\x", r"\??\C:\x", r"C?\x\y.dll",
            r"02:\SOFTWARE\x", r"22:\SOFTWARE\x\", "20:x", r"01:\x", r"<\Microsoft.VC90.CRT", r">\x", r" C:\x", r"C:\x ", r"C:\x\..\y",
            r"C:\x\.\y", r"C:\x\\y", r"C:\x\a.txt:s", r"C:\x\*.dll", r"C:\x\a?b", r#""C:\x""#, r"C:\x|y", r"C:\x.\y", r"C:\x \y",
            "C:\\x\\a\u{0}b", "C:\\x\\a\u{7}", huge.as_str(), "ä:\\x", "C\u{e4}\\x",
        ] {
            assert_eq!(key_path_strict(raw), None, "{:?}", raw.chars().take(60).collect::<String>());
        }
    }

    #[test]
    fn loose_key_paths() {
        let get = |raw: &str| key_path_loose(raw).map(|k| (k.path.to_string_lossy().to_string(), k.folder));
        assert_eq!(get(r"C?\x\y.dll"), Some((r"C:\x\y.dll".to_string(), false)));
        assert_eq!(get(r" C:\x\y.dll "), Some((r"C:\x\y.dll".to_string(), false)));
        assert!(get(r"C:\x\").unwrap().1);
        assert!(get(r"\\?\C:\x").is_some(), "fail closed");
        for raw in [r"02:\SOFTWARE\x", r"<\a", "", r"\\server\x"] {
            assert_eq!(get(raw), None, "{raw}");
        }
    }

    #[test]
    fn live_rules() {
        const P: &str = "{12345678-9ABC-DEF0-1234-56789ABCDEF0}";
        const PS: &str = "87654321CBA90FED21436587A9CBED0F";
        const Q: &str = "11111111111111111111111111111111";
        const ZERO: &str = "00000000000000000000000000000000";
        const ME: &str = "S-1-5-21-1-2-3-1001";
        let reg = |sid: &str, client: &str, raw: &str| Reg { sid: sid.into(), client: client.into(), raw: raw.into() };
        let regs = [
            reg(MACHINE_SID, Q, r"C:\PF\V\Other\o.dll"),
            reg(MACHINE_SID, ZERO, r"C:\PD\Keep\keep.dat"),
            reg("S-1-5-21-1000-1000-1000-1101", PS, r"C:\PD\Bob\b.dat"),
            reg(MACHINE_SID, PS, r"C:\PF\V\App\a.exe"),
            reg(MACHINE_SID, Q, r"C:\PF\V\Folder\"),
            reg(MACHINE_SID, Q, r"02:\SOFTWARE\x"),
            reg(MACHINE_SID, Q, r"C?\PD\Ref\r.dll"),
        ];
        let own = [MACHINE_SID.to_string(), ME.to_string()];
        let live = Live::build(&regs, P, &own, vec![norm(Path::new(r"C:\PD\Shared\s.dll"))]);
        let check = |path: &str, is_dir: bool, want: Option<(BlockCode, &str)>| {
            let got = live.block(Path::new(path), is_dir);
            match (got, want) {
                (None, None) => {}
                (Some(b), Some((code, part))) => assert!(b.code == code && b.detail.contains(part), "{path}: {b:?}"),
                (got, want) => panic!("{path}: got {got:?}, wanted {want:?}"),
            }
        };
        let shared = |part: &'static str| Some((BlockCode::SharedWithOtherApp, part));
        check(r"C:\PF\V\Other", true, shared("another product or another user"));
        check(r"c:\pf\v\other", true, shared(""));
        check(r"C:\PF\V\Other\x.txt", false, shared(""));
        check(r"C:\PF\V\Other\Sub", true, None);
        check(r"C:\PF\V\Other2", true, None);
        check(r"C:\PD\Keep", true, shared("permanent"));
        check(r"C:\PD\Keep\other.txt", false, shared("permanent"));
        check(r"C:\PD\Bob", true, shared("another product or another user"));
        check(r"C:\PF\V\App", true, Some((BlockCode::AppStillInstalled, "still lists the program")));
        check(r"C:\PF\V\Folder", true, shared(""));
        check(r"C:\PF\V\Folder\f.txt", false, shared(""));
        check(r"C:\PD\Ref", true, shared(""));
        check(r"C:\PD\Shared", true, shared("SharedDLLs"));
        check(r"C:\PD\Elsewhere", true, None);
        assert!(live.block(Path::new(r"C:\PF\V"), true).is_some(), "two hits match");
    }
}
