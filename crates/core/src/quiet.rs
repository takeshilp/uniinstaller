//! Quiet uninstall (roadmap 3e, docs/quiet.md): which installer built a program's uninstaller, and the command that removes the program without
//! windows. Detection is by evidence, never by a name alone; unknown means unknown and gets no switches (a program of an unknown type shows its own
//! window). The pure rules are unit-tested; the file reads are bounded, panic-free and run on a worker thread with a timeout.
// shortcut: five installer types only (Windows Installer, NSIS, Inno Setup, WiX Burn, InstallShield, the last never quiet); Chromium
// `setup.exe --force-uninstall`, Squirrel without a quiet string, Visual Studio Installer and OneDrive show their window; upgrade: a measured table of
// vendor commands.
// shortcut: file reads that take longer than `PROBE_WAIT` (an oplock, a slow share) count as no match and the worker thread is left to finish on its
// own (bounded buffers, nothing shared); upgrade: overlapped reads with a cancel if a real machine shows it.
// shortcut: the NSIS marker is searched only in the 64 KB after the last section (all ten measured uninstallers are there); upgrade: a walk of the
// whole overlay if a build is found with the header further out.
use crate::command::{argv_of, find_guid, parse_with};
use crate::env::Env;
use crate::model::{InstalledApp, InstallerKind, Launch, QuietCmd, QuietFrom};
use crate::paths::norm;
use crate::registry::{self, expand_env, read_string};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;
use winreg::enums::KEY_READ;

/// Longest wait for the file reads of one `detect`.
const PROBE_WAIT: Duration = Duration::from_secs(2);
/// The NSIS first header: `u32 flags, u32 0xDEADBEEF, "NullsoftInst"`; `flags & FH_FLAGS_UNINSTALL` marks an uninstaller.
const NSIS_SIG: u32 = 0xDEAD_BEEF;
const NSIS_MAGIC: &[u8; 12] = b"NullsoftInst";
const NSIS_UNINSTALL_FLAG: u32 = 1;
/// How far behind the last section the NSIS header is looked for.
const NSIS_SCAN: usize = 64 * 1024;
const HEADER_READ: usize = 4096;
const MAX_SECTIONS: usize = 96;
const INNO_LOG: &[u8] = b"Inno Setup Uninstall Log (";

/// The quiet tail of a Windows Installer product: basic UI without buttons (msiexec itself asks for administrator rights), no restart, and no
/// Restart Manager shutdown of programs (files in use wait for the next restart, exit 3010).
// shortcut: `/qb-!` shows a small progress window per product (and msiexec's own UAC prompt for a per-machine one in an unelevated GUI); upgrade: `/qn` from an
// elevated GUI, if the owner wants no window at all.
pub const MSI_QUIET: &str = "/qb-! /norestart MSIRESTARTMANAGERCONTROL=Disable";

/// The whole quiet argument string of a product code (`{8-4-4-4-12}`).
pub fn msi_args(guid: &str) -> String {
    format!("/X{guid} {MSI_QUIET}")
}

fn cmd(from: QuietFrom, args: String) -> QuietCmd {
    let argv = argv_of(&args);
    QuietCmd { from, args, argv }
}

/// `tail` with each of `extra` appended unless a token equals it (case-insensitive when `fold`): no repeated switches.
fn add_missing(tail: &str, extra: &[&str], fold: bool) -> String {
    let tokens = argv_of(tail);
    let mut out = tail.trim().to_string();
    for e in extra {
        if !tokens.iter().any(|t| if fold { t.eq_ignore_ascii_case(e) } else { t == e }) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(e);
        }
    }
    out
}

/// Inno Setup: no window, no message boxes, no restart (the registered `/SILENT` still shows a progress window and message boxes).
pub fn inno_args(tail: &str) -> String {
    add_missing(tail, &["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"], true)
}

/// WiX Burn: `/quiet` and `/norestart` (the registered string has no `/norestart`).
pub fn burn_args(tail: &str) -> String {
    add_missing(tail, &["/quiet", "/norestart"], true)
}

// shortcut: a `MessageBox` without `/SD` in a silent NSIS script still shows; upgrade: a visible-window hint while it runs. (A restart that an NSIS or Inno
// uninstaller schedules is not in its exit code either; `pending.rs` diffs `PendingFileRenameOperations` around the run and `ops::restart_finishes` has its limits.)
/// NSIS: `/S` (case-sensitive in NSIS) goes first, so a `_?=<dir>` that the registered command ends with stays last, as NSIS requires.
pub fn nsis_args(tail: &str) -> String {
    if argv_of(tail).iter().any(|t| t == "/S") {
        return tail.trim().to_string();
    }
    if tail.trim().is_empty() { "/S".into() } else { format!("/S {}", tail.trim()) }
}

/// Rule Q: the program's own `QuietUninstallString` counts only when it starts the same exe as `UninstallString`, is not msiexec, and has parameters
/// that differ from the normal command's (otherwise it is not quiet). Pure: the filesystem is behind `look` (a path that cannot be looked at gives no quiet command).
// shortcut: a quiet string that names another exe is ignored (0 of 48 measured on the owner's machine); upgrade: accept a vendor table of wrappers.
pub fn registered(raw: &str, launch: &Launch, system_dir: &Path, look: &dyn Fn(&Path) -> crate::paths::Look) -> Option<QuietCmd> {
    let q = parse_with(&expand_env(raw), system_dir, None, look).ok()?;
    let same = q.msi_product.is_none() && launch.msi_product.is_none() && norm(&q.exe) == norm(&launch.exe);
    let differs = !q.args.trim().is_empty() && !q.args.trim().eq_ignore_ascii_case(launch.args.trim());
    (same && differs).then(|| QuietCmd { from: QuietFrom::Registered, args: q.args.trim().to_string(), argv: q.argv })
}

/// `unins000.exe` to `unins999.exe`.
pub(crate) fn is_inno_name(exe: &Path) -> bool {
    exe.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        let n = n.to_ascii_lowercase();
        n.len() == 12 && n.starts_with("unins") && n.ends_with(".exe") && n[5..8].bytes().all(|b| b.is_ascii_digit())
    })
}

fn is_installshield(exe: &Path) -> bool {
    norm(exe).contains(r"\installshield installation information\")
}

/// The first bytes of a file's header or a log: reads at most `buf.len()` bytes, fewer when the file is shorter.
fn read_up_to<R: Read>(r: &mut R, buf: &mut [u8]) -> usize {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    n
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

/// Whether a PE file ends in an NSIS overlay whose first header marks an uninstaller. Reads at most `HEADER_READ + NSIS_SCAN + 20` bytes; every field
/// is bounds-checked, nothing is allocated from a file value, and nothing but the marker is looked at. A short file, a bad field or an overflow is `false`.
pub fn is_nsis_uninstaller<R: Read + Seek>(r: &mut R) -> bool {
    let mut head = [0u8; HEADER_READ];
    let n = read_up_to(r, &mut head);
    let h = &head[..n];
    let table_end = (|| {
        if h.get(..2)? != b"MZ" {
            return None;
        }
        let pe = le32(h, 0x3C)? as usize;
        if h.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
            return None;
        }
        let sections = le16(h, pe.checked_add(6)?)? as usize;
        let optional = le16(h, pe.checked_add(20)?)? as usize;
        if sections == 0 || sections > MAX_SECTIONS {
            return None;
        }
        let table = pe.checked_add(24)?.checked_add(optional)?;
        let mut end = 0u64;
        for i in 0..sections {
            let at = table.checked_add(i * 40)?;
            let size = le32(h, at.checked_add(16)?)? as u64;
            let ptr = le32(h, at.checked_add(20)?)? as u64;
            end = end.max(ptr.checked_add(size)?);
        }
        Some(end)
    })();
    let Some(end) = table_end else { return false };
    // sections are file-aligned (512 in every NSIS stub) and NSIS looks for its header at multiples of 512 from the start of the file
    let start = (end + 511) & !511;
    if r.seek(SeekFrom::Start(start)).is_err() {
        return false;
    }
    let mut buf = Vec::new();
    if r.take((NSIS_SCAN + 20) as u64).read_to_end(&mut buf).is_err() {
        return false;
    }
    (0..buf.len()).step_by(512).any(|off| {
        le32(&buf, off).is_some_and(|flags| flags & NSIS_UNINSTALL_FLAG != 0)
            && le32(&buf, off + 4) == Some(NSIS_SIG)
            && buf.get(off + 8..off + 20).is_some_and(|m| m == NSIS_MAGIC)
    })
}

/// Opens a plain file for reading without following a link or hydrating a cloud placeholder: refuses a reparse point, an offline or recall-on-access
/// file and anything that is not a regular file (checked on the handle). Shares everything, so an installer that holds it open does not matter.
pub(crate) fn open_plain(p: &Path) -> Option<fs::File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const REFUSED: u32 = 0x400 /* REPARSE_POINT */ | 0x1000 /* OFFLINE */ | 0x4_0000 /* RECALL_ON_OPEN */ | 0x40_0000 /* RECALL_ON_DATA_ACCESS */;
    let f = fs::OpenOptions::new().read(true).share_mode(7).custom_flags(OPEN_REPARSE_POINT).open(p).ok()?;
    let md = f.metadata().ok()?;
    (md.is_file() && md.file_attributes() & REFUSED == 0).then_some(f)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Facts {
    nsis: bool,
    inno_log: bool,
}

/// All the file reads of one `detect`, in this thread.
fn read_facts(exe: &Path) -> Facts {
    let nsis = open_plain(exe).is_some_and(|mut f| is_nsis_uninstaller(&mut f));
    let inno_log = is_inno_name(exe)
        && open_plain(&exe.with_extension("dat")).is_some_and(|mut f| {
            let mut b = [0u8; 64];
            let n = read_up_to(&mut f, &mut b);
            b[..n].starts_with(INNO_LOG)
        });
    Facts { nsis, inno_log }
}

/// `read_facts` on a worker thread with a 2 s wait: a timeout is "no evidence" and the thread finishes on its own.
fn probe(exe: &Path) -> Facts {
    let (tx, rx) = mpsc::channel();
    let p = exe.to_path_buf();
    std::thread::spawn(move || {
        let _ = tx.send(read_facts(&p));
    });
    rx.recv_timeout(PROBE_WAIT).unwrap_or_default()
}

/// What the program's live Uninstall key says (the same trust as `UninstallString`): an Inno marker value, and the Burn bundle values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RegFacts {
    inno_value: bool,
    burn: bool,
}

fn reg_facts(app: &InstalledApp, launch: &Launch) -> RegFacts {
    let Some(k) = app.sources.first().and_then(|s| registry::open(s, KEY_READ).ok()) else { return RegFacts::default() };
    let burn = read_string(&k, "BundleCachePath", true).is_some_and(|c| norm(Path::new(c.trim().trim_matches('"'))) == norm(&launch.exe))
        && (read_string(&k, "BundleProviderKey", false).is_some() || read_string(&k, "BundleUpgradeCode", false).is_some());
    RegFacts { inno_value: read_string(&k, "Inno Setup: Setup Version", false).is_some(), burn }
}

/// The installer kind and the quiet command of a registry program (packages and launcher games get none). First match wins; any read error is no match.
pub fn detect(env: &Env, app: &InstalledApp, launch: &Launch) -> (Option<InstallerKind>, Option<QuietCmd>) {
    if launch.package_full_name.is_some() || launch.launcher.is_some() || launch.exe.as_os_str().is_empty() {
        return (None, None);
    }
    let registered_cmd = || app.quiet_uninstall_string.as_deref().and_then(|q| registered(q, launch, &env.folders.system_dir, &crate::paths::look));
    // 1. Windows Installer: the command is ours (`parse_with` rewrote it to `/X{GUID}`); the GUID must be exactly one product code.
    if let Some(g) = launch.msi_product.as_deref() {
        let whole = find_guid(g).as_deref() == Some(g);
        return (Some(InstallerKind::Msi), whole.then(|| cmd(QuietFrom::Rule, msi_args(g))));
    }
    // 2. InstallShield: a `setup.exe` in its own information folder answers only recorded responses (`-s` needs a `setup.iss`): never quiet.
    if is_installshield(&launch.exe) {
        return (Some(InstallerKind::InstallShield), None);
    }
    let reg = reg_facts(app, launch);
    let mut facts: Option<Facts> = None;
    let mut facts = || *facts.get_or_insert_with(|| probe(&launch.exe));
    // 3. Inno Setup
    if is_inno_name(&launch.exe) && (reg.inno_value || facts().inno_log) {
        return (Some(InstallerKind::Inno), Some(cmd(QuietFrom::Rule, inno_args(&launch.args))));
    }
    // 4. WiX Burn
    if reg.burn {
        return (Some(InstallerKind::Burn), Some(cmd(QuietFrom::Rule, burn_args(&launch.args))));
    }
    // 5. NSIS: the vendor's own quiet string carries vendor flags (`/currentuser`), so it wins when it passes rule Q
    if facts().nsis {
        return (Some(InstallerKind::Nsis), Some(registered_cmd().unwrap_or_else(|| cmd(QuietFrom::Rule, nsis_args(&launch.args)))));
    }
    // 6. no kind, but the program's own quiet command; 7. nothing
    (None, registered_cmd())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Look;
    use std::io::Cursor;
    use std::path::PathBuf;

    const SYS: &str = r"C:\Windows\System32";
    const G: &str = "{8B1E2B3A-0000-4C4C-9999-ABCDEF012345}";

    fn launch(exe: &str, args: &str) -> Launch {
        Launch { raw: format!("\"{exe}\" {args}"), exe: PathBuf::from(exe), args: args.into(), argv: argv_of(args), ..Default::default() }
    }

    #[test]
    fn argument_rules_per_kind() {
        assert_eq!(msi_args(G), format!("/X{G} /qb-! /norestart MSIRESTARTMANAGERCONTROL=Disable"));
        assert_eq!(inno_args(""), "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART");
        assert_eq!(inno_args("/SILENT"), "/SILENT /VERYSILENT /SUPPRESSMSGBOXES /NORESTART");
        assert_eq!(inno_args("/verysilent /norestart"), "/verysilent /norestart /SUPPRESSMSGBOXES", "no repeated tokens, case-insensitive");
        assert_eq!(burn_args("/uninstall"), "/uninstall /quiet /norestart");
        assert_eq!(burn_args("/uninstall /quiet"), "/uninstall /quiet /norestart");
        assert_eq!(burn_args("/uninstall /QUIET /NoRestart"), "/uninstall /QUIET /NoRestart");
        assert_eq!(nsis_args(""), "/S");
        assert_eq!(nsis_args("/currentuser"), "/S /currentuser");
        assert_eq!(nsis_args("/S"), "/S");
        assert_eq!(nsis_args(r"_?=C:\Program Files\X"), r"/S _?=C:\Program Files\X", "/S goes before _?=");
        assert_eq!(nsis_args("/s"), "/S /s", "/S is case-sensitive in NSIS");
    }

    fn fs(files: &[&str]) -> impl Fn(&Path) -> Look {
        let set: Vec<String> = files.iter().map(|f| f.to_lowercase()).collect();
        move |p: &Path| if set.contains(&p.to_string_lossy().to_lowercase()) { Look::File } else { Look::Absent }
    }

    #[test]
    fn rule_q_table() {
        let un = r"C:\Program Files\A\un.exe";
        let files = [un, r"C:\Program Files\A\other.exe", r"C:\Windows\System32\msiexec.exe"];
        let l = launch(un, "");
        let ok = registered(&format!("\"{un}\" /S /currentuser"), &l, Path::new(SYS), &fs(&files)).unwrap();
        assert_eq!((ok.from, ok.args.as_str(), ok.argv.as_slice()), (QuietFrom::Registered, "/S /currentuser", ["/S".to_string(), "/currentuser".to_string()].as_slice()));
        assert!(registered(r#""C:\Program Files\A\other.exe" /S"#, &l, Path::new(SYS), &fs(&files)).is_none(), "another exe");
        assert!(registered(&format!("\"{un}\""), &l, Path::new(SYS), &fs(&files)).is_none(), "no parameters is not quiet");
        assert!(registered(&format!("\"{un}\" /x"), &launch(un, "/X"), Path::new(SYS), &fs(&files)).is_none(), "the same parameters is not quiet");
        assert!(registered(&format!("msiexec /x{G} /quiet"), &l, Path::new(SYS), &fs(&files)).is_none(), "msiexec");
        assert!(registered(r"C:\missing\un.exe /S", &l, Path::new(SYS), &fs(&files)).is_none(), "does not exist");
        assert!(registered(&format!("\"{}\" /S", un.to_uppercase()), &l, Path::new(SYS), &|p: &Path| if p.to_string_lossy().eq_ignore_ascii_case(un) { Look::File } else { Look::Absent }).is_some(), "case-insensitive exe");
        assert!(registered(&format!("\"{un}\" /S /currentuser"), &l, Path::new(SYS), &|_: &Path| Look::Unknown).is_none(), "cannot look: no quiet command");
    }

    #[test]
    fn inno_names() {
        for (n, want) in [("unins000.exe", true), ("UNINS012.EXE", true), ("unins00.exe", false), ("unins0000.exe", false), ("uninsabc.exe", false), ("unins000.dat", false), ("uninstall.exe", false)] {
            assert_eq!(is_inno_name(Path::new(&format!(r"C:\a\{n}"))), want, "{n}");
        }
        assert!(is_installshield(Path::new(r"C:\Program Files (x86)\InstallShield Installation Information\{ABC}\setup.exe")));
        assert!(!is_installshield(Path::new(r"C:\Program Files\X\setup.exe")));
    }

    /// A PE image: DOS header with `e_lfanew`, one section table entry per `(ptr, size)` and a file of `total` bytes with `at` bytes written.
    fn pe(sections: &[(u32, u32)], total: usize, writes: &[(usize, &[u8])]) -> Vec<u8> {
        let (pe_at, optional) = (0x80usize, 0xE0usize);
        let mut b = vec![0u8; total.max(pe_at + 24 + optional + sections.len() * 40)];
        b[..2].copy_from_slice(b"MZ");
        b[0x3C..0x40].copy_from_slice(&(pe_at as u32).to_le_bytes());
        b[pe_at..pe_at + 4].copy_from_slice(b"PE\0\0");
        b[pe_at + 6..pe_at + 8].copy_from_slice(&(sections.len() as u16).to_le_bytes());
        b[pe_at + 20..pe_at + 22].copy_from_slice(&(optional as u16).to_le_bytes());
        for (i, (ptr, size)) in sections.iter().enumerate() {
            let at = pe_at + 24 + optional + i * 40;
            b[at + 16..at + 20].copy_from_slice(&size.to_le_bytes());
            b[at + 20..at + 24].copy_from_slice(&ptr.to_le_bytes());
        }
        for (at, bytes) in writes {
            if b.len() < at + bytes.len() {
                b.resize(at + bytes.len(), 0);
            }
            b[*at..*at + bytes.len()].copy_from_slice(bytes);
        }
        b
    }

    fn nsis_header(flags: u32) -> Vec<u8> {
        let mut v = flags.to_le_bytes().to_vec();
        v.extend(NSIS_SIG.to_le_bytes());
        v.extend(NSIS_MAGIC);
        v
    }

    fn nsis(file: &[u8]) -> bool {
        is_nsis_uninstaller(&mut Cursor::new(file))
    }

    #[test]
    fn nsis_overlay_table() {
        // last section ends at 0x3000 (512-aligned); the header sits right behind it or some multiples of 512 later
        let secs = [(0x400u32, 0x1000u32), (0x1400, 0x1C00)];
        let at = 0x3000usize;
        assert!(nsis(&pe(&secs, 0, &[(at, &nsis_header(1))])), "uninstaller flag");
        assert!(nsis(&pe(&secs, 0, &[(at, &nsis_header(3))])), "flags = 3");
        assert!(!nsis(&pe(&secs, 0, &[(at, &nsis_header(2))])), "an installer only (flags = 2)");
        assert!(!nsis(&pe(&secs, 0, &[(at, &nsis_header(0))])));
        assert!(nsis(&pe(&secs, 0, &[(at + 512 * 5, &nsis_header(1))])), "a few blocks further");
        assert!(nsis(&pe(&secs, 0, &[(at + NSIS_SCAN - 512, &nsis_header(1))])), "last block inside the window");
        assert!(!nsis(&pe(&secs, 0, &[(at + NSIS_SCAN + 512, &nsis_header(1))])), "beyond 64 KB");
        assert!(!nsis(&pe(&secs, 0, &[(at + 100, &nsis_header(1))])), "not 512-aligned");
        assert!(!nsis(&pe(&secs, at, &[])), "no marker at all");
        let mut wrong = nsis_header(1);
        wrong[8] = b'X';
        assert!(!nsis(&pe(&secs, 0, &[(at, &wrong)])), "wrong magic");
        let mut sig = nsis_header(1);
        sig[4] = 0;
        assert!(!nsis(&pe(&secs, 0, &[(at, &sig)])), "wrong signature");
        let full = pe(&secs, 0, &[(at, &nsis_header(1))]);
        for cut in [0, 1, 2, 0x3C, 0x80, 0x100, at, at + 1, at + 8, at + 19] {
            assert!(!nsis(&full[..cut.min(full.len())]), "truncated at {cut}");
        }
        assert!(nsis(&full[..at + 20]));
    }

    #[test]
    fn nsis_bad_pe_fields_are_no_match() {
        let base = pe(&[(0x400, 0x2C00)], 0, &[(0x3000, &nsis_header(1))]);
        let good = |writes: &[(usize, &[u8])]| {
            let mut b = base.clone();
            for (at, w) in writes {
                b[*at..*at + w.len()].copy_from_slice(w);
            }
            b
        };
        assert!(nsis(&good(&[])));
        assert!(!nsis(&good(&[(0x3C, &0xFFFF_FFFFu32.to_le_bytes())])), "e_lfanew out of range");
        assert!(!nsis(&good(&[(0x3C, &0xFFFF_FFFEu32.to_le_bytes())])), "e_lfanew near the top of u32");
        assert!(!nsis(&good(&[(0x3C, &0x0FFCu32.to_le_bytes())])), "e_lfanew at the end of the header read");
        assert!(!nsis(&good(&[(0x80, b"PX\0\0")])), "no PE signature");
        assert!(!nsis(&good(&[(0x86, &0u16.to_le_bytes())])), "no sections");
        assert!(!nsis(&good(&[(0x86, &0xFFFFu16.to_le_bytes())])), "too many sections");
        assert!(!nsis(&good(&[(0x94, &0xFFFFu16.to_le_bytes())])), "optional header size past the read");
        // the only section: PointerToRawData + SizeOfRawData overflows u32 (computed in u64: a far, harmless offset)
        let table = 0x80 + 24 + 0xE0;
        assert!(!nsis(&good(&[(table + 16, &u32::MAX.to_le_bytes()), (table + 20, &u32::MAX.to_le_bytes())])), "overflowing section fields");
    }

    #[test]
    fn nsis_arbitrary_bytes_never_panic() {
        // a simple deterministic generator: random bytes, random bytes behind a valid-looking start, every length near the read limits
        let mut x = 0x1234_5678_9ABC_DEF0u64;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for round in 0..400 {
            let len = [0usize, 1, 2, 63, 64, 65, 200, 4095, 4096, 4097, 9000, 70_000][round % 12];
            let mut b: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            if round % 3 == 0 && b.len() > 0x200 {
                b[..2].copy_from_slice(b"MZ");
                b[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
                b[0x80..0x84].copy_from_slice(b"PE\0\0");
                b[0x86..0x88].copy_from_slice(&((next() % 100) as u16).to_le_bytes());
                b[0x94..0x96].copy_from_slice(&((next() % 600) as u16).to_le_bytes());
            }
            let _ = nsis(&b);
        }
    }
}
