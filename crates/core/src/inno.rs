//! Inno Setup uninstall logs as evidence (docs/inno.md): the manifest `ops::begin` stores before an Inno Setup uninstaller can delete its own
//! `unins###.dat`. Read-only. The log is an untrusted file (often writable by other accounts) and is read in the elevated helper too, so the parser is our
//! own, streaming and bounded: every length is checked against the file, the block and the record before it is used, nothing is allocated from a field
//! beyond a fixed cap, and any violation rejects the whole log (no manifest, as before this stage). Nothing in it is executed, expanded or followed.
// shortcut: versions outside 1048-1055 and the ANSI string forms (marker `0x00..0xFD`, positive `0xFE`) give no evidence; add a version or a form when a
// measured log shows it.
// shortcut: at most MAX_PATHS paths and TEXT_MAX bytes of path text are kept, the rest in log order is dropped; raise them if `real_system_inno_counts`
// nears the cap.
// shortcut: an AppId that is not ASCII, or fills its 128-byte field, gives no evidence.
// shortcut: a path any of whose records carries a flag outside the whitelist (ExistedBeforeInstall, SharedFile, RegisteredServer, fonts, GAC, ...) is
// dropped whole; 18,826 such records were measured on the owner's machine, all inside the install folders.
// shortcut: registry, INI, shared-count and run records are never evidence; upgrade: a `browser.rs` shape for 3-level native-messaging keys (docs/inno.md).
// shortcut: a read blocked inside the kernel (an oplock held by another process) blocks `begin`; only a slow read is cut by the 5 s deadline. Upgrade: an
// overlapped read with cancellation, if a user reports a hang.
// shortcut: the DACL of the log's folder is not read (a writer who can delete and recreate the file through the folder, without a right on the file itself).
// shortcut: a path with `~` anywhere is dropped (8.3 spellings: 0 measured); a real name with `~` gives no evidence.
use crate::env::Env;
use crate::model::{InnoManifest, InstalledApp, InstallerKind, Launch};
use crate::msi::key_path_strict;
use crate::paths::{canonical, is_inside, norm, same_or_inside};
use crate::store::{self, SdReport};
use crate::{Error, Result, elevation, quiet};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 13 times the largest log measured (19.6 MB).
pub(crate) const MAX_FILE: u64 = 256 << 20;
pub const MAX_PATHS: usize = 5000;
const TEXT_MAX: usize = 4 << 20;
/// How long one read of a log may take, checked once per block.
pub(crate) const WAIT: Duration = Duration::from_secs(5);
const HEADER_LEN: usize = 448;
const BLOCK_MAX: usize = 4096;
/// The biggest record whose strings are read; Inno's own limit for any record is `SKIP_MAX`.
const KEPT_MAX: u32 = 256 * 1024;
const SKIP_MAX: u32 = 0x0800_0000;
const STR_MAX: usize = 64 * 1024;
const STRINGS_MAX: usize = 16;
const RECS_MAX: u32 = 4_000_000;
const ID32: &[u8] = b"Inno Setup Uninstall Log (b)";
const ID64: &[u8] = b"Inno Setup Uninstall Log (b) 64-bit";
const VERSIONS: std::ops::RangeInclusive<i32> = 1048..=1055;
/// Record types (`Setup.UninstallLog.pas`): StartInstall, DeleteDirOrFiles, DeleteFile. Every other type is skipped unread.
const T_START: u16 = 0x10;
const T_DIRS: u16 = 0x81;
const T_FILE: u16 = 0x82;
/// The flags a `DeleteFile` record may carry: CallChangeNotify, RestartDelete, RemoveReadOnly, Is64Bit. Anything else (ExistedBeforeInstall, Extra, font,
/// shared file, registered server or type library, GAC, per-user font, opposite bitness) means the file is not simply the program's.
const FILE_FLAGS_OK: u32 = 0x20 | 0x80 | 0x100 | 0x800;
/// The flags a `DeleteDirOrFiles` record may carry: Extra, IsDir, DeleteFiles, DeleteSubdirsAlso, CallChangeNotify, Is64Bit.
const DIRS_FLAGS_OK: u32 = 0x3F;

fn fail<T>(why: &str) -> Result<T> {
    Err(Error(format!("Inno Setup log: {why}")))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// ASCII.
    pub app_id: String,
    pub version: i32,
    pub num_recs: u32,
    pub end_offset: u32,
    pub flags: u32,
    /// How many blocks the stream had (set by `read_log`).
    pub blocks: u32,
}

fn parse_header(h: &[u8], len: u64) -> Result<Header> {
    if h.len() != HEADER_LEN {
        return fail("short header");
    }
    let id = h.get(..64).unwrap_or_default();
    let known = [ID32, ID64].iter().any(|k| id.starts_with(k) && id[k.len()..].iter().all(|&b| b == 0));
    if !known {
        return fail("not an uninstall log");
    }
    if le32(h, 444) != Some(crc32fast::hash(h.get(..444).unwrap_or_default())) {
        return fail("bad header checksum"); // Inno skips the check for `$11111111`; we do not
    }
    let raw_id = h.get(64..192).unwrap_or_default();
    let n = raw_id.iter().position(|&b| b == 0).filter(|&n| n > 0 && raw_id[n..].iter().all(|&b| b == 0));
    let Some(app_id) = n.map(|n| &raw_id[..n]).filter(|s| s.iter().all(|b| (0x20..0x7F).contains(b))) else { return fail("unusable AppId") };
    let version = le32(h, 320).map(|v| v as i32).unwrap_or(0);
    let (Some(num), Some(end), Some(flags)) = (le32(h, 324), le32(h, 328), le32(h, 332)) else { return fail("short header") };
    if !VERSIONS.contains(&version) {
        return fail("unsupported version");
    }
    if num > RECS_MAX {
        return fail("too many records");
    }
    if (end as u64) < HEADER_LEN as u64 || end as u64 > len {
        return fail("EndOffset outside the file");
    }
    Ok(Header { app_id: String::from_utf8_lossy(app_id).into_owned(), version, num_recs: num, end_offset: end, flags, blocks: 0 })
}

/// The log's blocks as one stream: each block's checksum is verified before a byte of it is used, whatever the header flag says.
struct Blocks<R: Read> {
    r: R,
    buf: [u8; BLOCK_MAX],
    len: usize,
    pos: usize,
    file_pos: u64,
    end: u64,
    deadline: Instant,
    blocks: u32,
}

impl<R: Read> Blocks<R> {
    /// Reads the next block; false at `EndOffset`.
    fn fill(&mut self) -> Result<bool> {
        if self.file_pos >= self.end {
            return Ok(false);
        }
        if Instant::now() > self.deadline {
            return fail("read too slow");
        }
        let mut h = [0u8; 12];
        if self.file_pos.checked_add(12).is_none_or(|e| e > self.end) {
            return fail("block header past EndOffset");
        }
        self.r.read_exact(&mut h)?;
        let (Some(size), Some(not), Some(crc)) = (le32(&h, 0), le32(&h, 4), le32(&h, 8)) else { return fail("short block header") };
        if size == 0 || size as usize > BLOCK_MAX || not != !size {
            return fail("bad block size");
        }
        let next = self.file_pos + 12 + size as u64;
        if next > self.end {
            return fail("block past EndOffset");
        }
        let Some(data) = self.buf.get_mut(..size as usize) else { return fail("bad block size") };
        self.r.read_exact(data)?;
        if crc32fast::hash(data) != crc {
            return fail("bad block checksum");
        }
        (self.len, self.pos, self.file_pos) = (size as usize, 0, next);
        self.blocks += 1;
        Ok(true)
    }

    /// Whether at least one more byte is in the stream.
    fn more(&mut self) -> Result<bool> {
        if self.pos < self.len { Ok(true) } else { self.fill() }
    }

    fn take(&mut self, out: &mut [u8]) -> Result<()> {
        let mut done = 0;
        while done < out.len() {
            if !self.more()? {
                return fail("the stream ends inside a record");
            }
            let n = (out.len() - done).min(self.len - self.pos);
            let (Some(src), Some(dst)) = (self.buf.get(self.pos..self.pos + n), out.get_mut(done..done + n)) else { return fail("internal bounds") };
            dst.copy_from_slice(src);
            self.pos += n;
            done += n;
        }
        Ok(())
    }

    fn skip(&mut self, mut n: u64) -> Result<()> {
        while n > 0 {
            if !self.more()? {
                return fail("the stream ends inside a record");
            }
            let k = n.min((self.len - self.pos) as u64) as usize;
            self.pos += k;
            n -= k as u64;
        }
        Ok(())
    }
}

/// The strings of a kept record: `0xFE`, a negative `i32` (the byte length of UTF-16 text), repeated, then `0xFF` as the last byte. `None` when a string
/// is not valid UTF-16 (that record only is dropped); any other form rejects the log.
fn strings(d: &[u8]) -> Result<Option<Vec<String>>> {
    let (mut out, mut i, mut valid) = (Vec::new(), 0usize, true);
    loop {
        match d.get(i) {
            Some(0xFF) if i + 1 == d.len() => break,
            Some(0xFE) => {
                let Some(n) = le32(d, i + 1).map(|v| v as i32).and_then(i32::checked_neg).and_then(|v| usize::try_from(v).ok()) else { return fail("unsupported string form") };
                let start = i + 5;
                let Some(text) = start.checked_add(n).and_then(|end| d.get(start..end)) else { return fail("string past the record") };
                if n % 2 != 0 || n > STR_MAX || out.len() >= STRINGS_MAX {
                    return fail("bad string");
                }
                let units: Vec<u16> = text.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                match String::from_utf16(&units) {
                    Ok(s) => out.push(s),
                    Err(_) => valid = false,
                }
                i = start + n;
            }
            _ => return fail("unsupported string form"),
        }
    }
    Ok(valid.then_some(out))
}

/// Streams a log: `keep(type, ExtraData, strings)` is called for each `StartInstall`, `DeleteDirOrFiles` and `DeleteFile` record, in order. Every other
/// record is skipped unread. The log is accepted only when the record count equals `NumRecs` and the stream ends exactly at `EndOffset`.
pub fn read_log<R: Read>(mut r: R, len: u64, deadline: Instant, mut keep: impl FnMut(u16, u32, &[String])) -> Result<Header> {
    if len > MAX_FILE || len < HEADER_LEN as u64 {
        return fail("size out of range");
    }
    let mut h = [0u8; HEADER_LEN];
    r.read_exact(&mut h)?;
    let hd = parse_header(&h, len)?;
    let mut b = Blocks { r, buf: [0; BLOCK_MAX], len: 0, pos: 0, file_pos: HEADER_LEN as u64, end: hd.end_offset as u64, deadline, blocks: 0 };
    let mut data: Vec<u8> = Vec::new();
    let mut count = 0u32;
    while b.more()? {
        let mut rh = [0u8; 10];
        b.take(&mut rh)?;
        let (kind, extra, size) = (u16::from_le_bytes([rh[0], rh[1]]), le32(&rh, 2).unwrap_or(0), le32(&rh, 6).unwrap_or(u32::MAX));
        count += 1;
        if count > hd.num_recs {
            return fail("more records than NumRecs");
        }
        if matches!(kind, T_START | T_DIRS | T_FILE) {
            if size > KEPT_MAX {
                return fail("record too large");
            }
            data.clear();
            data.reserve_exact(size as usize);
            data.resize(size as usize, 0);
            b.take(&mut data)?;
            if let Some(s) = strings(&data)? {
                keep(kind, extra, &s);
            }
        } else {
            if size > SKIP_MAX {
                return fail("record too large");
            }
            b.skip(size as u64)?;
        }
    }
    if count != hd.num_recs {
        return fail("fewer records than NumRecs");
    }
    Ok(Header { blocks: b.blocks, ..hd })
}

/// A logged path as vendor text that may later be offered for removal: `\\?\X:\` loses its prefix, then exactly `msi::key_path_strict`; no `~` anywhere.
fn clean_path(raw: &str) -> Option<PathBuf> {
    let s = match raw.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1..3) == Some(b":\\") => rest,
        _ => raw,
    };
    if s.contains('~') {
        return None;
    }
    key_path_strict(s).map(|k| k.path)
}

/// What a log said: the header, who installed it where (`StartInstall` records), and the clean paths outside `skip`.
#[derive(Debug)]
pub(crate) struct Logged {
    pub header: Header,
    /// The `{app}` of the last `StartInstall` record, and the user names of all of them.
    pub last_app: Option<String>,
    pub users: Vec<String>,
    /// Sorted by normalised path.
    pub paths: Vec<PathBuf>,
}

pub(crate) fn read_paths<R: Read>(r: R, len: u64, deadline: Instant, skip: &[&Path]) -> Result<Logged> {
    let mut map: HashMap<String, (PathBuf, bool)> = HashMap::new();
    let (mut text, mut last_app, mut users) = (0usize, None, Vec::<String>::new());
    let header = read_log(r, len, deadline, |kind, extra, s| {
        if kind == T_START {
            if let (Some(user), Some(app)) = (s.get(1), s.get(2)) {
                if !users.iter().any(|u| u == user) && users.len() < STRINGS_MAX {
                    users.push(user.clone());
                }
                last_app = Some(app.clone());
            }
            return;
        }
        let ok = extra & !(if kind == T_FILE { FILE_FLAGS_OK } else { DIRS_FLAGS_OK }) == 0;
        let Some(p) = s.first().and_then(|raw| clean_path(raw)) else { return };
        // the program's own folder, what lies in it, and the folders that hold it (`Local\Programs`, a vendor folder): other programs live there too
        if skip.iter().any(|d| same_or_inside(&p, d) || is_inside(d, &p)) {
            return;
        }
        let key = norm(&p);
        if let Some(e) = map.get_mut(&key) {
            e.1 &= ok;
        } else if map.len() < MAX_PATHS && text + key.len() <= TEXT_MAX {
            text += key.len();
            map.insert(key, (p, ok));
        }
    })?;
    // A folder that holds a path with a flagged record (a shared file, a file that existed before the install, ...) is not the program's alone: it is dropped
    // with the path. Found by the lab: a logged folder whose only content is a shared file would otherwise be offered whole.
    let mut holds_flagged: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (key, _) in map.iter().filter(|(_, (_, ok))| !*ok) {
        let mut k = key.as_str();
        while let Some((parent, _)) = k.rsplit_once('\\') {
            holds_flagged.insert(parent);
            k = parent;
        }
    }
    let mut paths: Vec<(String, PathBuf)> = map.iter().filter(|(k, (_, ok))| *ok && !holds_flagged.contains(k.as_str())).map(|(k, (p, _))| (k.clone(), p.clone())).collect();
    paths.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Logged { header, last_app, users, paths: paths.into_iter().map(|(_, p)| p).collect() })
}

/// Who can write the log (docs/inno.md): the tier decides how far its text may steer a scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// Only SYSTEM, Administrators and TrustedInstaller: every path is kept.
    Admin,
    /// The current user and administrators: the user's profile only (whoever can write the log can already delete those).
    User,
    /// Anyone else: only a folder directly in the user's AppData roots named like the program or its AppId.
    Other,
}

/// FILE_WRITE_DATA, FILE_APPEND_DATA, DELETE, WRITE_DAC, WRITE_OWNER, GENERIC_ALL, GENERIC_WRITE.
const WRITE_RIGHTS: u32 = 0x2 | 0x4 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;
const INHERIT_ONLY: u8 = 0x08;

pub fn tier(r: &SdReport, own: &str) -> Tier {
    let mut user = false;
    let mut sids = vec![r.owner.as_str()];
    for a in &r.aces {
        match a.kind {
            1 => {}
            0 if a.flags & INHERIT_ONLY != 0 || a.mask & WRITE_RIGHTS == 0 => {}
            0 => sids.push(a.sid.as_str()),
            _ => return Tier::Other, // an unknown ACE type counts as anyone
        }
    }
    for s in sids {
        if [store::SY, store::BA, store::TI].iter().any(|k| k.eq_ignore_ascii_case(s)) {
            continue;
        }
        if s.eq_ignore_ascii_case(own) {
            user = true;
        } else {
            return Tier::Other;
        }
    }
    if user { Tier::User } else { Tier::Admin }
}

/// The paths a tier keeps. `user_ok`: every `StartInstall` record names this account; without it no path in the profile is kept.
fn select(paths: &[PathBuf], tier: Tier, user_ok: bool, profile: Option<&Path>, roots: &[PathBuf], names: &[String], app_id: &str) -> Vec<PathBuf> {
    let in_profile = |p: &Path| profile.is_some_and(|d| is_inside(p, d));
    let named = |p: &Path| {
        let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        names.iter().any(|v| v.to_lowercase() == n) || (!app_id.starts_with('{') && app_id.to_lowercase() == n)
    };
    let direct = |p: &Path| p.parent().is_some_and(|d| roots.iter().any(|r| norm(r) == norm(d)));
    paths
        .iter()
        .filter(|p| match tier {
            Tier::Admin => user_ok || !in_profile(p),
            Tier::User => user_ok && in_profile(p),
            Tier::Other => user_ok && in_profile(p) && direct(p) && named(p),
        })
        .cloned()
        .collect()
}

fn link_count(f: &std::fs::File) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for the call and `i` is a BY_HANDLE_FILE_INFORMATION.
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut i) }.ok()?;
    Some(i.nNumberOfLinks)
}

/// What the program's Inno Setup log lists outside its folder (docs/inno.md). Checked before reading, on one handle: the file is a plain regular file with
/// one link, the log lies inside the program's folder, its AppId + `_is1` is one of the program's Uninstall keys, and the last install it records
/// went to the folder the registry names. Then the tier of the log's writers decides which paths are kept. Any failure is an error: no manifest.
pub fn capture(env: &Env, app: &InstalledApp, launch: &Launch) -> Result<InnoManifest> {
    capture_detail(env, app, launch).map(|d| d.0)
}

/// `capture` with the tier of the log's writers and the number of clean paths the log listed before the tier chose (for the real-system gate).
pub fn capture_detail(env: &Env, app: &InstalledApp, launch: &Launch) -> Result<(InnoManifest, Tier, usize)> {
    if launch.kind != Some(InstallerKind::Inno) || !quiet::is_inno_name(&launch.exe) || launch.launcher.is_some() || launch.package_full_name.is_some() {
        return fail("not an Inno Setup uninstaller");
    }
    let Some(install) = app.install_location.as_deref().filter(|d| !d.as_os_str().is_empty()) else { return fail("no InstallLocation") };
    if let Some(why) = crate::scan::dir_problem(env, install, &Default::default()) {
        return fail(&format!("InstallLocation: {why}"));
    }
    let log = launch.exe.with_extension("dat");
    if !same_or_inside(&log, install) {
        return fail("the log lies outside the program's folder");
    }
    let Some(f) = quiet::open_plain(&log) else { return fail("cannot open the log") };
    let len = f.metadata()?.len();
    if link_count(&f) != Some(1) {
        return fail("the log has other hard links");
    }
    let own_sid = elevation::user_sid()?;
    let tier = tier(&store::sd_report_handle(&f)?, &own_sid);
    let unins_dir = launch.exe.parent().filter(|d| crate::scan::dir_problem(env, d, &Default::default()).is_none());
    let skip: Vec<&Path> = std::iter::once(install).chain(unins_dir).collect();
    let logged = read_paths(f, len, Instant::now() + WAIT, &skip)?;
    let want = format!("{}_is1", logged.header.app_id);
    if !app.sources.iter().any(|s| s.path.rsplit('\\').next().is_some_and(|leaf| leaf.eq_ignore_ascii_case(&want))) {
        return fail("the AppId does not match the program's Uninstall key");
    }
    if logged.last_app.as_deref().is_none_or(|a| norm(Path::new(a)) != norm(install)) {
        return fail("the last install went to another folder");
    }
    let me = elevation::user_name();
    let user_ok = me.as_deref().is_some_and(|me| !logged.users.is_empty() && logged.users.iter().all(|u| u.eq_ignore_ascii_case(me)));
    let roots: Vec<PathBuf> = ["RoamingAppData", "LocalAppData", "LocalAppDataLow"]
        .iter()
        .filter_map(|k| env.folders.named.get(k))
        .map(|p| canonical(p).unwrap_or_else(|_| p.clone()))
        .collect();
    let names = crate::scan::name_variants(&app.display_name);
    let listed = logged.paths.len();
    let mut paths = select(&logged.paths, tier, user_ok, env.folders.profile.as_deref(), &roots, &names, &logged.header.app_id);
    paths.truncate(MAX_PATHS);
    Ok((InnoManifest { app_id: logged.header.app_id, paths }, tier, listed))
}

/// A log writer for tests (unit and integration): not used by the product. Records are `(type, ExtraData, strings)`.
#[doc(hidden)]
pub mod test_log {
    use super::*;

    pub fn record(kind: u16, extra: u32, strings: &[&str]) -> Vec<u8> {
        let mut d = Vec::new();
        for s in strings {
            d.push(0xFE);
            d.extend(((s.encode_utf16().count() * 2) as i32).wrapping_neg().to_le_bytes());
            d.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
        }
        d.push(0xFF);
        raw_record(kind, extra, &d)
    }

    pub fn raw_record(kind: u16, extra: u32, data: &[u8]) -> Vec<u8> {
        let mut r = Vec::new();
        r.extend(kind.to_le_bytes());
        r.extend(extra.to_le_bytes());
        r.extend((data.len() as u32).to_le_bytes());
        r.extend(data);
        r
    }

    /// The `StartInstall` record: computer, user, `{app}`, a fixed SYSTEMTIME text.
    pub fn start(user: &str, app: &str) -> Vec<u8> {
        record(T_START, 0, &["TESTPC", user, app, "\u{7ea}\n\u{4}\u{1d}\u{5}\u{f}*\u{268}"])
    }

    pub fn blocks(stream: &[u8], block: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for c in stream.chunks(block.clamp(1, BLOCK_MAX)) {
            out.extend((c.len() as u32).to_le_bytes());
            out.extend((!(c.len() as u32)).to_le_bytes());
            out.extend(crc32fast::hash(c).to_le_bytes());
            out.extend(c);
        }
        out
    }

    pub fn header(app_id: &str, id64: bool, num: u32, end: u32, flags: u32) -> Vec<u8> {
        let mut h = vec![0u8; HEADER_LEN];
        let id = if id64 { ID64 } else { ID32 };
        h[..id.len()].copy_from_slice(id);
        h[64..64 + app_id.len()].copy_from_slice(app_id.as_bytes());
        h[192..192 + app_id.len()].copy_from_slice(app_id.as_bytes());
        h[320..324].copy_from_slice(&1054i32.to_le_bytes());
        h[324..328].copy_from_slice(&num.to_le_bytes());
        h[328..332].copy_from_slice(&end.to_le_bytes());
        h[332..336].copy_from_slice(&flags.to_le_bytes());
        fix_crc(&mut h);
        h
    }

    pub fn fix_crc(h: &mut [u8]) {
        let c = crc32fast::hash(&h[..444]);
        h[444..448].copy_from_slice(&c.to_le_bytes());
    }

    /// A whole log from records: the header counts them and ends at the file's end.
    pub fn log(app_id: &str, id64: bool, records: &[Vec<u8>], block: usize) -> Vec<u8> {
        let stream: Vec<u8> = records.concat();
        let body = blocks(&stream, block);
        let mut out = header(app_id, id64, records.len() as u32, (HEADER_LEN + body.len()) as u32, 0x20a1);
        out.extend(body);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_log::*;
    use super::*;
    use crate::store::Ace;

    const APP: &str = r"C:\Program Files\Acme";
    fn parse(b: &[u8]) -> Result<Logged> {
        read_paths(b, b.len() as u64, Instant::now() + WAIT, &[Path::new(APP)])
    }
    fn paths(l: &Logged) -> Vec<String> {
        l.paths.iter().map(|p| p.to_string_lossy().into_owned()).collect()
    }
    fn file(p: &str, flags: u32) -> Vec<u8> {
        record(T_FILE, flags, &[p, "", "", "", ""])
    }
    fn dir(p: &str, flags: u32) -> Vec<u8> {
        record(T_DIRS, flags, &[p])
    }

    #[test]
    fn round_trip_across_block_sizes() {
        let long = format!(r"C:\Data\{}\f.dat", "x".repeat(150));
        let recs = vec![start("me", APP), file(r"C:\Data\a.dat", 0), dir(r"\\?\C:\Data\Folder", 0x2), file(&long, 0x800), record(0x86, 0, &["HKCU", "Software\\X"]), file(r"C:\Program Files\Acme\in.dll", 0)];
        for (id64, block) in [(true, 4096), (false, 4096), (true, 7), (false, 13), (true, 1)] {
            let l = parse(&log("com.acme", id64, &recs, block)).unwrap_or_else(|e| panic!("{id64} {block}: {e}"));
            assert_eq!(paths(&l), vec![r"C:\Data\a.dat".to_string(), r"C:\Data\Folder".into(), long.clone()], "{id64} {block}");
            assert_eq!((l.header.app_id.as_str(), l.last_app.as_deref(), l.users.as_slice()), ("com.acme", Some(APP), ["me".to_string()].as_slice()));
        }
        assert!(parse(&log("a", true, &[], 4096)).unwrap().paths.is_empty(), "no records");
        let many: Vec<Vec<u8>> = (0..3000).map(|i| file(&format!(r"C:\Data\f{i}.dat"), 0)).collect();
        assert_eq!(parse(&log("a", true, &many, 4096)).unwrap().paths.len(), 3000);
    }

    fn good() -> Vec<u8> {
        log("a", true, &[start("me", APP), file(r"C:\Data\a.dat", 0)], 4096)
    }

    #[test]
    fn header_table() {
        let g = good();
        assert!(parse(&g).is_ok());
        let edit = |f: &dyn Fn(&mut Vec<u8>)| {
            let mut b = g.clone();
            f(&mut b);
            fix_crc(&mut b);
            b
        };
        let set32 = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        let n = g.len() as u32;
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("wrong id", edit(&|b| b[0] = b'X')),
            ("id not nul padded", edit(&|b| b[ID64.len()] = b'!')),
            ("version 1047", edit(&|b| set32(b, 320, 1047))),
            ("version 1056", edit(&|b| set32(b, 320, 1056))),
            ("NumRecs -1", edit(&|b| set32(b, 324, u32::MAX))),
            ("NumRecs 4,000,001", edit(&|b| set32(b, 324, 4_000_001))),
            ("NumRecs one too many", edit(&|b| set32(b, 324, 3))),
            ("NumRecs one too few", edit(&|b| set32(b, 324, 1))),
            ("EndOffset 0", edit(&|b| set32(b, 328, 0))),
            ("EndOffset 447", edit(&|b| set32(b, 328, 447))),
            ("EndOffset len+1", edit(&|b| set32(b, 328, n + 1))),
            ("EndOffset max", edit(&|b| set32(b, 328, u32::MAX))),
            ("EndOffset one short", edit(&|b| set32(b, 328, n - 1))),
            ("empty AppId", edit(&|b| b[64] = 0)),
            ("non-ASCII AppId", edit(&|b| b[64] = 0xC3)),
            ("full AppId field", edit(&|b| b[64..192].fill(b'a'))),
            ("bad crc", {
                let mut b = g.clone();
                b[445] ^= 1;
                b
            }),
            ("crc 0x11111111", {
                let mut b = g.clone();
                b[444..448].copy_from_slice(&0x1111_1111u32.to_le_bytes());
                b
            }),
            ("447 bytes", g[..447].to_vec()),
            ("empty", vec![]),
        ];
        for (name, b) in cases {
            assert!(parse(&b).is_err(), "{name}");
        }
        assert!(read_log(&g[..], MAX_FILE + 1, Instant::now() + WAIT, |_, _, _| {}).is_err(), "rejected before any read");
        // bytes after EndOffset are ignored
        let mut tail = g.clone();
        tail.extend([1, 2, 3]);
        assert!(parse(&tail).is_ok());
    }

    #[test]
    fn block_table() {
        let g = good();
        let at = HEADER_LEN;
        let with = |f: &dyn Fn(&mut Vec<u8>)| {
            let mut b = g.clone();
            f(&mut b);
            b
        };
        let set = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        for (name, b) in [
            ("size 0", with(&|b| {
                set(b, at, 0);
                set(b, at + 4, u32::MAX)
            })),
            ("size 4097", with(&|b| {
                set(b, at, 4097);
                set(b, at + 4, !4097)
            })),
            ("size max", with(&|b| {
                set(b, at, u32::MAX);
                set(b, at + 4, 0)
            })),
            ("wrong NotSize", with(&|b| set(b, at + 4, 5))),
            ("wrong crc", with(&|b| b[at + 8] ^= 1)),
            ("flipped data", with(&|b| b[at + 12] ^= 1)),
        ] {
            assert!(parse(&b).is_err(), "{name}");
        }
        // a wrong crc is rejected whatever the header flag says (ufDontCheckRecCRCs = bit 1)
        let mut b = with(&|b| b[at + 8] ^= 1);
        let f = u32::from_le_bytes(b[332..336].try_into().unwrap()) | 2;
        b[332..336].copy_from_slice(&f.to_le_bytes());
        fix_crc(&mut b);
        assert!(parse(&b).is_err(), "ufDontCheckRecCRCs");
        // the header cut at each of its 12 bytes, and short data
        for cut in 1..=12 {
            let mut b = g[..at + cut].to_vec();
            let end = b.len() as u32;
            b[328..332].copy_from_slice(&end.to_le_bytes());
            fix_crc(&mut b);
            assert!(parse(&b).is_err(), "cut {cut}");
        }
        let mut b = g[..g.len() - 1].to_vec();
        let end = b.len() as u32;
        b[328..332].copy_from_slice(&end.to_le_bytes());
        fix_crc(&mut b);
        assert!(parse(&b).is_err(), "short data");
    }

    /// A log with one raw record stream.
    fn stream(records: &[Vec<u8>], num: u32) -> Vec<u8> {
        let mut b = log("a", true, records, 4096);
        b[324..328].copy_from_slice(&num.to_le_bytes());
        fix_crc(&mut b);
        b
    }

    #[test]
    fn record_table() {
        let ok = |recs: &[Vec<u8>]| parse(&stream(recs, recs.len() as u32));
        // a skipped type of 200 KB and an unknown type are accepted
        assert!(ok(&[raw_record(0x20, 0, &vec![7u8; 200_000]), raw_record(0x7777, 5, &[1, 2, 3]), file(r"C:\Data\a", 0)]).is_ok());
        assert!(ok(&[raw_record(T_FILE, 0, &[0xFFu8; 4])]).is_err(), "no strings: the first byte is 0xFF but the record is 4 bytes");
        // rejected
        let mut huge = raw_record(0x20, 0, &[1]);
        huge[6..10].copy_from_slice(&0x0800_0001u32.to_le_bytes());
        assert!(ok(&[huge]).is_err(), "skipped type past Inno's limit");
        let mut past = raw_record(0x20, 0, &[1]);
        past[6..10].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(ok(&[past]).is_err(), "DataSize u32::MAX");
        let mut past = raw_record(0x20, 0, &[1]);
        past[6..10].copy_from_slice(&1000u32.to_le_bytes());
        assert!(ok(&[past]).is_err(), "DataSize past EndOffset");
        assert!(ok(&[raw_record(T_FILE, 0, &vec![0u8; 256 * 1024 + 1])]).is_err(), "kept type over 256 KiB");
        let r = file(r"C:\Data\a", 0);
        let mut partial = r.clone();
        partial.truncate(r.len() - 3);
        assert!(parse(&stream(&[start("me", APP), partial], 2)).is_err(), "partial trailing record");
        assert!(parse(&stream(std::slice::from_ref(&r), 2)).is_err(), "count below NumRecs");
        assert!(parse(&stream(&[r.clone(), r.clone()], 1)).is_err(), "count above NumRecs");
    }

    #[test]
    fn string_table() {
        let raw = |data: &[u8]| parse(&stream(&[raw_record(T_DIRS, 0, data)], 1));
        let ff = [0xFFu8];
        let s = |text: &str| record(T_DIRS, 0, &[text]);
        let utf16 = |n: i32, units: &[u16]| {
            let mut d = vec![0xFE];
            d.extend(n.to_le_bytes());
            d.extend(units.iter().flat_map(|u| u.to_le_bytes()));
            d.extend(ff);
            d
        };
        for (name, d) in [
            ("marker 0x00", [&[0u8][..], &ff].concat()),
            ("marker 0xFC", [&[0xFCu8, 1, 2][..], &ff].concat()),
            ("marker 0xFD", [&[0xFDu8, 1, 0, 65][..], &ff].concat()),
            ("positive 0xFE", [&[0xFEu8, 2, 0, 0, 0, 65, 0][..], &ff].concat()),
            ("i32::MIN", utf16(i32::MIN, &[])),
            ("-1", utf16(-1, &[0x41])),
            ("-(64 KiB + 2)", utf16(-(64 * 1024 + 2), &[0x41])),
            ("past the record", utf16(-100, &[0x41])),
            ("no 0xFF", utf16(-2, &[0x41])[..7].to_vec()),
            ("empty record", vec![]),
        ] {
            assert!(raw(&d).is_err(), "{name}");
        }
        assert!(raw(&utf16(0, &[])).is_ok(), "an empty string is `0xFE` and length 0 (real logs)");
        // bytes after 0xFF
        let mut after = utf16(-2, &[0x41]);
        after.push(0);
        assert!(raw(&after).is_err(), "bytes after 0xFF");
        // 16 strings are fine, 17 are not
        let many = |n: usize| {
            let mut d = Vec::new();
            for _ in 0..n {
                d.extend([0xFE, 0xFE, 0xFF, 0xFF, 0xFF, 0x41, 0]);
            }
            d.push(0xFF);
            d
        };
        assert!(raw(&many(16)).is_ok());
        assert!(raw(&many(17)).is_err());
        // an unpaired surrogate drops that record only
        let l = parse(&stream(&[raw_record(T_DIRS, 0, &utf16(-2, &[0xD800])), s(r"C:\Data\keep")], 2)).unwrap();
        assert_eq!(paths(&l), vec![r"C:\Data\keep"]);
        // an embedded NUL is parsed, and the path filter drops it
        assert!(parse(&stream(&[s("C:\\Data\\a\0b")], 1)).unwrap().paths.is_empty());
    }

    #[test]
    fn capture_filter_table() {
        let keep = |p: &str, extra: u32| parse(&stream(&[dir(p, extra)], 1)).unwrap().paths.len();
        assert_eq!(parse(&stream(&[dir(r"\\?\C:\a", 2)], 1)).unwrap().paths[0], Path::new(r"C:\a"));
        for p in [
            r"\\?\UNC\s\x", r"\\.\C:\a", "C:a", r"a\b", r"C:\a\..\b", r"C:\a\*.pyc", r"C:\a:s", r"C:\", "C:\\a.", "C:\\a ", "C:\\a\u{7}b", r"%APPDATA%\x",
            r"C:\PROGRA~1\x", r"C:\a\b~2", r"C:\Program Files\Acme", r"C:\Program Files\Acme\sub", r"c:\program files\acme\x", &format!(r"C:\{}", "a".repeat(32_765)),
        ] {
            assert_eq!(keep(p, 2), 0, "{p:?}");
        }
        for (kind, flag, want) in [(T_FILE, 0, 1), (T_FILE, 0x20, 1), (T_FILE, 0x80, 1), (T_FILE, 0x100, 1), (T_FILE, 0x800, 1), (T_DIRS, 0x3F, 1), (T_DIRS, 0x2, 1)] {
            let l = parse(&stream(&[record(kind, flag, &[r"C:\Data\a", ""])], 1)).unwrap();
            assert_eq!(l.paths.len(), want, "{kind:x} {flag:x}");
        }
        for flag in [0x1, 0x2, 0x4, 0x8, 0x10, 0x40, 0x200, 0x400, 0x1000, 0x2000, 0x4000, 0x10000, 0x8000_0000] {
            assert_eq!(parse(&stream(&[record(T_FILE, flag, &[r"C:\Data\a", ""])], 1)).unwrap().paths.len(), 0, "file flag {flag:x}");
        }
        assert_eq!(keep(r"C:\Data\a", 0x40), 0, "0x81 with 0x40");
        // one clean record and one flagged record: the path is dropped, in either order
        let (c, f) = (file(r"C:\Data\a", 0), file(r"C:\Data\a", 0x1));
        assert!(parse(&stream(&[c.clone(), f.clone()], 2)).unwrap().paths.is_empty());
        assert!(parse(&stream(&[f, c.clone()], 2)).unwrap().paths.is_empty());
        // a folder that holds a flagged path goes with it, the program's other folders stay
        let recs = [dir(r"C:\Data\Shared", 2), file(r"C:\Data\Shared\s.dll", 0x8), dir(r"C:\Data\Other", 2), file(r"C:\Data\Other\o.dat", 0)];
        assert_eq!(paths(&parse(&stream(&recs, 4)).unwrap()), vec![r"C:\Data\Other", r"C:\Data\Other\o.dat"]);
        // the folders that hold the program's folder are dropped
        let recs = [dir(r"C:\Program Files", 2), dir(r"C:\Program Files\Acme", 2), dir(r"C:\Data\Keep", 2)];
        assert_eq!(paths(&parse(&stream(&recs, 3)).unwrap()), vec![r"C:\Data\Keep"]);
        // duplicate spellings are one path
        let l = parse(&stream(&[c, dir(r"\\?\C:\DATA\A", 2), file(r"C:\Data\a", 0)], 3)).unwrap();
        assert_eq!(l.paths.len(), 1);
    }

    #[test]
    fn caps() {
        let many: Vec<Vec<u8>> = (0..5001).map(|i| file(&format!(r"C:\Data\f{i}"), 0)).collect();
        assert_eq!(parse(&stream(&many, 5001)).unwrap().paths.len(), MAX_PATHS);
        // 4 MiB of text stops adding
        let long = |i: usize| format!(r"C:\Data\{i:04}{}", "x".repeat(20_000));
        let recs: Vec<Vec<u8>> = (0..300).map(|i| file(&long(i), 0)).collect();
        let n = parse(&stream(&recs, 300)).unwrap().paths.len();
        assert!(n < 300 && n * 20_000 <= TEXT_MAX, "{n}");
        // a flagged record of a path past the cap does not matter; one of a kept path still drops it
        let mut recs = many;
        recs.push(file(r"C:\Data\f0", 1));
        assert_eq!(parse(&stream(&recs, 5002)).unwrap().paths.len(), MAX_PATHS - 1);
    }

    fn ace(kind: u8, flags: u8, mask: u32, sid: &str) -> Ace {
        Ace { kind, flags, mask, sid: sid.into() }
    }

    #[test]
    fn tier_table() {
        const ME: &str = "S-1-5-21-1-2-3-1001";
        const AU: &str = "S-1-5-11";
        let r = |owner: &str, aces: Vec<Ace>| SdReport { owner: owner.into(), protected: false, aces };
        let m = 0x1301BF; // modify
        let rx = 0x1200A9;
        let fa = 0x1F01FF;
        assert_eq!(tier(&r(store::BA, vec![ace(0, 0, fa, store::SY), ace(0, 0, fa, store::BA), ace(0, 0, rx, AU)]), ME), Tier::Admin, "Program Files");
        assert_eq!(tier(&r(store::BA, vec![ace(0, 0, fa, store::TI), ace(0, 0, rx, "S-1-5-32-545")]), ME), Tier::Admin);
        assert_eq!(tier(&r(ME, vec![ace(0, 0, fa, ME), ace(0, 0, fa, store::BA), ace(0, 0, rx, "S-1-5-32-545")]), ME), Tier::User, "the user's own log");
        assert_eq!(tier(&r(store::BA, vec![ace(0, 0, fa, ME), ace(0, 0, fa, store::BA)]), ME), Tier::User);
        assert_eq!(tier(&r(store::BA, vec![ace(0, 0, fa, store::BA), ace(0, 0, m, AU)]), ME), Tier::Other, "Authenticated Users: Modify");
        assert_eq!(tier(&r(ME, vec![ace(0, 0, fa, ME), ace(0, 0, m, "S-1-1-0")]), ME), Tier::Other, "Everyone");
        assert_eq!(tier(&r("S-1-5-21-1-2-3-1002", vec![ace(0, 0, fa, store::BA)]), ME), Tier::Other, "another owner");
        assert_eq!(tier(&r(store::BA, vec![ace(0, 0, fa, store::BA), ace(0, 0, rx, "S-1-5-21-1-2-3-1002")]), ME), Tier::Admin, "read only for another account");
        assert_eq!(tier(&r(store::BA, vec![ace(0, 0, fa, store::BA), ace(0, INHERIT_ONLY, m, AU)]), ME), Tier::Admin, "inherit-only");
        assert_eq!(tier(&r(store::BA, vec![ace(0, 0, fa, store::BA), ace(1, 0, m, AU)]), ME), Tier::Admin, "deny");
        assert_eq!(tier(&r(store::BA, vec![ace(0, 0, fa, store::BA), ace(9, 0, 0, "")]), ME), Tier::Other, "unknown type");
        assert_eq!(tier(&r(store::BA, vec![ace(0, 0, 0x4_0000, AU)]), ME), Tier::Other, "WRITE_DAC alone");
        assert_eq!(tier(&r(store::BA, vec![ace(0, 0, 0x4000_0000, AU)]), ME), Tier::Other, "GENERIC_WRITE");
    }

    #[test]
    fn select_by_tier() {
        let p = |s: &str| PathBuf::from(s);
        let all = vec![
            p(r"C:\ProgramData\Acme Data"),
            p(r"C:\Users\me\AppData\Roaming\Acme"),
            p(r"C:\Users\me\AppData\Roaming\com.acme.app"),
            p(r"C:\Users\me\AppData\Roaming\Other"),
            p(r"C:\Users\me\AppData\Roaming\Acme\sub"),
            p(r"C:\Users\me\AppData\Local\Acme"),
            p(r"C:\Users\me\Documents\Acme"),
            p(r"C:\Users\you\AppData\Roaming\Acme"),
        ];
        let roots = vec![p(r"C:\Users\me\AppData\Roaming"), p(r"C:\Users\me\AppData\Local")];
        let names = vec!["Acme".to_string()];
        let run = |t, ok, id: &str| select(&all, t, ok, Some(Path::new(r"C:\Users\me")), &roots, &names, id).iter().map(|x| x.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(run(Tier::Admin, true, "com.acme.app").len(), 8);
        assert_eq!(run(Tier::Admin, false, "com.acme.app"), vec![r"C:\ProgramData\Acme Data", r"C:\Users\you\AppData\Roaming\Acme"], "profile paths dropped, machine paths kept");
        assert_eq!(run(Tier::User, true, "x").len(), 6, "profile only");
        assert!(run(Tier::User, false, "x").is_empty());
        assert_eq!(run(Tier::Other, true, "com.acme.app"), vec![r"C:\Users\me\AppData\Roaming\Acme", r"C:\Users\me\AppData\Roaming\com.acme.app", r"C:\Users\me\AppData\Local\Acme"]);
        assert_eq!(run(Tier::Other, true, "{GUID}").len(), 2, "a GUID AppId is no name");
        assert!(run(Tier::Other, false, "x").is_empty());
    }

    /// A deterministic xorshift for the mutation loops.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    #[test]
    fn mutation_loop() {
        let recs: Vec<Vec<u8>> = std::iter::once(start("me", APP)).chain((0..40).map(|i| file(&format!(r"C:\Data\f{i}.dat"), 0))).chain([dir(r"C:\Data\d", 2), raw_record(0x20, 0, &[9; 300])]).collect();
        let base = log("com.acme", true, &recs, 300);
        assert!(parse(&base).is_ok());
        let check = |b: &[u8]| {
            if let Ok(l) = parse(b) {
                assert!(l.paths.len() <= MAX_PATHS);
            }
        };
        // truncate at every offset
        for n in 0..base.len() {
            check(&base[..n]);
        }
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        // random flips of the raw file
        for _ in 0..20_000 {
            let mut b = base.clone();
            for _ in 0..1 + rng.next() % 3 {
                let i = (rng.next() as usize) % b.len();
                b[i] ^= 1 << (rng.next() % 8);
            }
            check(&b);
        }
        // random flips of the record stream, re-blocked with correct checksums and a correct header
        let stream: Vec<u8> = recs.concat();
        for _ in 0..20_000 {
            let mut s = stream.clone();
            for _ in 0..1 + rng.next() % 3 {
                let i = (rng.next() as usize) % s.len();
                s[i] = rng.next() as u8;
            }
            let body = blocks(&s, 300);
            let mut b = header("com.acme", true, recs.len() as u32, (HEADER_LEN + body.len()) as u32, 0x20a1);
            b.extend(body);
            check(&b);
        }
        // splices of two logs
        let other = log("com.other", false, &[start("you", r"D:\X"), file(r"D:\Y\a", 0)], 50);
        for _ in 0..5_000 {
            let (a, o) = ((rng.next() as usize) % base.len(), (rng.next() as usize) % other.len());
            check(&[&base[..a], &other[o..]].concat());
            check(&[&other[..o], &base[a..]].concat());
        }
    }
}
