//! Shared install logs, report only (roadmap 3l, docs/shared-logs.md): a user who traced an install exports what it created in their own profile; a friend with
//! the same program imports the file, and its review shows which of those folders, files and HKCU keys exist here, as a report ("Из журнала друга").
//! Nothing here is a candidate: no group, no evidence, no score, no operation field and no helper request. The plan is never read back or changed.
//! The file is untrusted: it is parsed by a closed, bounded parser, only the current user's roots are representable, and no string from it is ever shown.
use crate::env::Env;
use crate::model::*;
use crate::orphans::disk;
use crate::paths::{self, is_inside, norm, same_or_inside};
use crate::{Error, Result, now_ms, ops, registry, trace};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const FORMAT: &str = "uniinstaller-shared-log";
pub const VERSION: u32 = 1;
pub const MAX_FILE: u64 = 256 * 1024;
pub const MAX_ENTRIES: usize = 500;
/// More rows than this after every filter: the log is not used at all (`SharedWhy::TooMany`).
pub const MAX_ROWS: usize = 50;
pub const MAX_LOGS: usize = 200;
const MAX_REL: usize = 16;
const MAX_REL_UNITS: usize = 1024;
const HEADER: &str = "uniinstaller-shared";
const RESERVED_KEYS: [&str; 6] = ["microsoft", "classes", "policies", "wow6432node", "clients", "registeredapplications"];

/// Error codes (the GUI maps them to Russian text by prefix; a code may be followed by `: <field name>`, never by a string from the file).
pub const TOO_BIG: &str = "SHARED_TOO_BIG";
pub const NOT_FILE: &str = "SHARED_NOT_FILE";
pub const NOT_JSON: &str = "SHARED_NOT_JSON";
pub const SCHEMA: &str = "SHARED_SCHEMA";
pub const NEWER: &str = "SHARED_NEWER";
pub const LIMIT: &str = "SHARED_LIMIT";
pub const BAD_PATH: &str = "SHARED_BAD_PATH";
pub const BAD_TEXT: &str = "SHARED_BAD_TEXT";
pub const NO_MATCH: &str = "SHARED_NO_MATCH";
pub const AMBIGUOUS: &str = "SHARED_AMBIGUOUS";
pub const FULL: &str = "SHARED_FULL";
pub const EXISTS: &str = "SHARED_EXISTS";
pub const TOO_MANY: &str = "SHARED_TOO_MANY";
pub const NO_IDENTITY: &str = "SHARED_NO_IDENTITY";

fn err(code: &str) -> Error {
    Error(code.into())
}

// ---------- the format ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Dir,
    File,
    Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Root {
    RoamingAppData,
    LocalAppData,
    LocalAppDataLow,
    UserPrograms,
    StartMenuPrograms,
    HkcuSoftware,
}

impl Root {
    /// The key of `Folders::named`; none for the registry root.
    fn folder(self) -> Option<&'static str> {
        match self {
            Root::RoamingAppData => Some("RoamingAppData"),
            Root::LocalAppData => Some("LocalAppData"),
            Root::LocalAppDataLow => Some("LocalAppDataLow"),
            Root::UserPrograms => Some("UserProgramFiles"),
            Root::StartMenuPrograms => Some("Programs"),
            Root::HkcuSoftware => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub kind: Kind,
    pub root: Root,
    pub rel: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Program {
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// The leaf of the program's Uninstall key.
    pub key: String,
    /// `machine` or `user`: the program's Uninstall scope (a machine-wide program also leaves per-user folders); used for matching only.
    pub scope: String,
    /// `64` or `32` for a machine entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SharedLog {
    pub format: String,
    pub version: u32,
    /// `YYYY-MM-DD`.
    pub traced: String,
    pub program: Program,
    pub entries: Vec<Entry>,
}

// ---------- validation (parse and expand run the same functions) ----------

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Free text of the file: 1 to 256 characters, no white space around it, no control character.
fn text_ok(s: &str) -> bool {
    (1..=256).contains(&s.chars().count()) && s.trim() == s && !s.chars().any(char::is_control)
}

/// One path component: a plain name Windows treats as itself.
pub fn component_ok(c: &str) -> bool {
    if c.is_empty() || units(c) > 255 || c == "." || c == ".." || c.trim() != c || c.ends_with('.') {
        return false;
    }
    if c.chars().any(|ch| ch.is_control() || matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '~')) {
        return false;
    }
    let stem = c.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
    !device
}

fn key_comp_ok(c: &str) -> bool {
    (1..=255).contains(&c.chars().count()) && !c.contains('\\') && !c.chars().any(char::is_control)
}

/// The entry's shape: the kind and root pair, the depth, every component and the whole path.
pub fn entry_ok(e: &Entry) -> bool {
    let rel_units: usize = e.rel.iter().map(|c| units(c) + 1).sum();
    match (e.kind, e.root) {
        (Kind::Key, Root::HkcuSoftware) => {
            (1..=2).contains(&e.rel.len()) && e.rel.iter().all(|c| key_comp_ok(c)) && !RESERVED_KEYS.contains(&e.rel[0].to_lowercase().as_str()) && rel_units <= MAX_REL_UNITS
        }
        (Kind::Dir | Kind::File, r) if r != Root::HkcuSoftware => {
            (1..=MAX_REL).contains(&e.rel.len())
                && rel_units <= MAX_REL_UNITS
                && e.rel.iter().all(|c| component_ok(c))
                && crate::msi::key_path_strict(&format!(r"C:\r\{}", e.rel.join("\\"))).is_some()
        }
        _ => false,
    }
}

fn id_of(e: &Entry) -> String {
    format!("{:?}:{:?}:{}", e.kind, e.root, e.rel.join("\\").to_lowercase())
}

/// `YYYY-MM-DD` of the day `days` after 1970-01-01 (Hinnant's civil_from_days).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn date_of(ms: u64) -> String {
    let (y, m, d) = civil((ms / 86_400_000) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A real calendar date, not after tomorrow (clocks differ between machines).
fn date_ok(s: &str, now: u64) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return false;
    }
    let (y, m, d): (i64, i64, i64) = (s[..4].parse().unwrap_or(0), s[5..7].parse().unwrap_or(0), s[8..].parse().unwrap_or(0));
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let dim = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    y >= 2000 && (1..=12).contains(&m) && d >= 1 && d <= dim[(m - 1) as usize] && s <= date_of(now + 86_400_000).as_str()
}

/// The closed parser: any violation rejects the whole text. Never reads a file or the environment (but the clock).
pub fn parse(text: &str) -> Result<SharedLog> {
    parse_at(text, now_ms())
}

fn parse_at(text: &str, now: u64) -> Result<SharedLog> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.len() as u64 > MAX_FILE {
        return Err(err(TOO_BIG));
    }
    // a syntax error is "not JSON"; a well-formed text of the wrong shape (an unknown or duplicated field, a wrong type) is a schema error, unless it says it is newer
    let log: SharedLog = match serde_json::from_str(text) {
        Ok(l) => l,
        Err(e) if matches!(e.classify(), serde_json::error::Category::Data) => {
            let newer = serde_json::from_str::<serde_json::Value>(text).ok().and_then(|v| v.get("version").and_then(serde_json::Value::as_u64)).is_some_and(|n| n > u64::from(VERSION));
            return Err(err(if newer { NEWER } else { SCHEMA }));
        }
        Err(_) => return Err(err(NOT_JSON)),
    };
    if log.format != FORMAT {
        return Err(err(SCHEMA));
    }
    if log.version > VERSION {
        return Err(err(NEWER));
    }
    if log.version != VERSION {
        return Err(err(SCHEMA));
    }
    let p = &log.program;
    for (field, t) in [("name", &p.name), ("publisher", &p.publisher), ("version", &p.version), ("key", &p.key)] {
        if !text_ok(t) {
            return Err(Error(format!("{BAD_TEXT}: {field}")));
        }
    }
    if !matches!(p.scope.as_str(), "machine" | "user") || p.view.as_deref().is_some_and(|v| !matches!(v, "64" | "32")) || (p.scope == "user" && p.view.is_some()) || (p.scope == "machine" && p.view.is_none()) {
        return Err(Error(format!("{BAD_TEXT}: scope")));
    }
    if !date_ok(&log.traced, now) {
        return Err(Error(format!("{BAD_TEXT}: traced")));
    }
    if log.entries.is_empty() || log.entries.len() > MAX_ENTRIES {
        return Err(err(LIMIT));
    }
    let mut seen = HashSet::new();
    for e in &log.entries {
        if !entry_ok(e) {
            return Err(err(BAD_PATH));
        }
        if !seen.insert(id_of(e)) {
            return Err(err(LIMIT));
        }
    }
    Ok(log)
}

/// Reads a log file the user picked: a plain local file, at most `MAX_FILE`, read through one handle that follows no link. A pipe, a device, a share, a
/// placeholder or a link is refused before a byte is read.
pub fn read(path: &Path) -> Result<SharedLog> {
    if !paths::is_local_abs(path) || paths::look(path) != paths::Look::File {
        return Err(err(NOT_FILE));
    }
    let f = crate::quiet::open_plain(path).ok_or_else(|| err(NOT_FILE))?;
    if !f.metadata().is_ok_and(|m| m.len() <= MAX_FILE) {
        return Err(err(TOO_BIG));
    }
    let mut bytes = Vec::new();
    f.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|_| err(NOT_FILE))?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(err(TOO_BIG));
    }
    parse(std::str::from_utf8(&bytes).map_err(|_| err(NOT_JSON))?)
}

/// What an entry names on this machine, built from validated components only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Path(PathBuf),
    Key(RegPath),
}

/// The entry in this environment, validated again (a stored log is a user-writable file too). None: invalid or the root is unknown here.
pub fn expand(env: &Env, e: &Entry) -> Option<Place> {
    if !entry_ok(e) {
        return None;
    }
    match e.root.folder() {
        Some(k) => {
            let mut p = env.folders.named.get(k)?.clone();
            p.extend(&e.rel);
            Some(Place::Path(p))
        }
        None => {
            let root = env.software_roots.iter().find(|r| r.hive == Hive::Hkcu)?;
            Some(Place::Key(e.rel.iter().fold(root.clone(), |k, c| k.child(c))))
        }
    }
}

// ---------- matching ----------

fn eq(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

// shortcut: matching is exact after trim and lowercase (no Unicode normalisation, no version ranges, no renamed programs), so a log of an older or localised
// build is refused or stale, upgrade: a compare rule per field once measured on real friends' logs.
/// The first field of the log's program that is not this program's, in the order name, publisher, scope, key, version (exact, case-insensitive, trimmed).
pub fn mismatch(p: &Program, app: &InstalledApp) -> Option<&'static str> {
    if !eq(&p.name, &app.display_name) {
        return Some("name");
    }
    if app.publisher.as_deref().is_none_or(|x| !eq(x, &p.publisher)) {
        return Some("publisher");
    }
    if app.per_user != (p.scope == "user") {
        return Some("scope");
    }
    let view = |v: View| if v == View::V64 { "64" } else { "32" };
    if !app.sources.iter().any(|s| s.path.rsplit('\\').next().is_some_and(|l| eq(l, &p.key)) && (app.per_user || p.view.as_deref() == Some(view(s.view)))) {
        return Some("key");
    }
    if app.display_version.as_deref().is_none_or(|v| !eq(v, &p.version)) {
        return Some("version");
    }
    None
}

/// Registry programs only: a package, a manager program or a forced removal has no Uninstall key to match.
fn eligible(app: &InstalledApp) -> bool {
    !app.sources.is_empty() && !app.id.starts_with(crate::msix::ID_PREFIX) && !crate::manager::is_manager_id(&app.id) && !app.id.starts_with(crate::force::ID_PREFIX)
}

// ---------- the store ----------

fn dir(env: &Env) -> PathBuf {
    env.data_dir.join("shared-logs")
}

/// `^sl-[0-9]{1,20}$` without a regex crate.
pub fn valid_id(id: &str) -> Result<()> {
    match id.strip_prefix("sl-") {
        Some(n) if (1..=20).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) => Ok(()),
        _ => Err(Error("invalid shared log id".into())),
    }
}

/// Line 1 `uniinstaller-shared 1 sha256:<hex>` (damage only), then the normalised log. A stored log is parsed again on every load; a bad file is skipped.
fn load(env: &Env, id: &str) -> Result<SharedLog> {
    valid_id(id)?;
    let f = crate::quiet::open_plain(&dir(env).join(format!("{id}.json"))).ok_or_else(|| err(NOT_FILE))?;
    let mut bytes = Vec::new();
    f.take(MAX_FILE + 512).read_to_end(&mut bytes).map_err(|_| err(NOT_FILE))?;
    let nl = bytes.iter().position(|&b| b == b'\n').ok_or_else(|| err(SCHEMA))?;
    let head = std::str::from_utf8(&bytes[..nl]).map_err(|_| err(SCHEMA))?;
    let mut parts = head.split(' ');
    let (Some(HEADER), Some("1"), Some(hash), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return Err(err(SCHEMA)) };
    let body = &bytes[nl + 1..];
    if hash.strip_prefix("sha256:") != Some(trace::sha256_hex(body)?.as_str()) {
        return Err(err(SCHEMA));
    }
    parse(std::str::from_utf8(body).map_err(|_| err(NOT_JSON))?)
}

/// The stored logs, newest first. A damaged or unparsable file is skipped. Empty when the store is unreadable or this process may not read it
/// (an elevated process never reads the user store).
// shortcut: the store is the current user's `shared-logs` folder, one log per program and version, logs of uninstalled programs stay until removed by hand or
// `uni shared-log remove`, and an elevated process reads none, upgrade: expire with the 90-day backup retention if the folder grows.
pub fn list(env: &Env) -> Vec<(String, SharedLog)> {
    if ops::store_guard(env).is_err() {
        return vec![];
    }
    let Ok(rd) = std::fs::read_dir(dir(env)) else { return vec![] };
    let mut ids: Vec<(u64, String)> = rd
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().strip_suffix(".json")?.to_string();
            valid_id(&id).ok()?;
            Some((id[3..].parse().ok()?, id))
        })
        .collect();
    ids.sort_by_key(|x| std::cmp::Reverse(x.0));
    ids.into_iter().filter_map(|(_, id)| load(env, &id).ok().map(|l| (id, l))).collect()
}

fn save(env: &Env, log: &SharedLog) -> Result<String> {
    ops::store_guard(env)?;
    if std::fs::read_dir(dir(env)).map_or(0, |rd| rd.flatten().count()) >= MAX_LOGS {
        return Err(err(FULL));
    }
    std::fs::create_dir_all(dir(env))?;
    let mut ms = now_ms();
    while !paths::free(&dir(env).join(format!("sl-{ms}.json")))? || !paths::free(&dir(env).join(format!("sl-{ms}.json.tmp")))? {
        ms += 1;
    }
    let id = format!("sl-{ms}");
    let body = serde_json::to_vec(log)?;
    let header = format!("{HEADER} 1 sha256:{}\n", trace::sha256_hex(&body)?);
    let (path, tmp) = (dir(env).join(format!("{id}.json")), dir(env).join(format!("{id}.json.tmp")));
    let mut f = std::fs::File::create_new(&tmp)?;
    std::io::Write::write_all(&mut f, header.as_bytes())?;
    std::io::Write::write_all(&mut f, &body)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, &path)?;
    Ok(id)
}

/// Deletes one stored log by id.
pub fn remove(env: &Env, id: &str) -> Result<()> {
    ops::store_guard(env)?;
    valid_id(id)?;
    std::fs::remove_file(dir(env).join(format!("{id}.json"))).map_err(|e| Error(format!("cannot remove the log: {e}")))
}

/// One stored log as the card shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogInfo {
    pub id: String,
    pub traced: String,
    pub entries: usize,
}

fn info(id: &str, l: &SharedLog) -> LogInfo {
    LogInfo { id: id.to_string(), traced: l.traced.clone(), entries: l.entries.len() }
}

/// What an import did: the stored id, the date and entry count of the log, and the id of the log it replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub log: LogInfo,
    pub replaced: Option<String>,
}

/// Imports a file for the program `app_id`: it must match that program and no other registry program (exactly), else a code names the field. A log of the
/// same program already stored needs `replace` (`SHARED_EXISTS: <date>`). No matching program, no import.
pub fn import(env: &Env, file: &Path, app_id: &str, replace: bool) -> Result<Imported> {
    ops::store_guard(env)?;
    let log = read(file)?;
    let apps = crate::inventory::list_programs(env, true)?;
    let app = apps.iter().find(|a| a.id == app_id).filter(|a| eligible(a)).ok_or_else(|| Error(format!("{NO_MATCH}: program")))?;
    if let Some(f) = mismatch(&log.program, app) {
        return Err(Error(format!("{NO_MATCH}: {f}")));
    }
    if apps.iter().any(|a| a.id != app.id && eligible(a) && mismatch(&log.program, a).is_none()) {
        return Err(err(AMBIGUOUS));
    }
    let same = list(env).into_iter().find(|(_, l)| l.program == log.program);
    if let Some((_, old)) = &same
        && !replace
    {
        return Err(Error(format!("{EXISTS}: {}", old.traced)));
    }
    if let Some((id, _)) = &same {
        remove(env, id)?;
    }
    let id = save(env, &log)?;
    Ok(Imported { log: info(&id, &log), replaced: same.map(|(id, _)| id) })
}

// ---------- the report ----------

/// Why a stored log is not used for the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SharedWhy {
    /// Our own trusted trace of this program exists: it is better evidence.
    OwnTrace,
    /// More than `MAX_ROWS` rows survived every filter: a log that names that much is not used.
    TooMany,
}

/// One logged object that exists here. `path` is a local path (or `HKCU\...` key) built from validated components of an existing object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedRow {
    pub kind: Kind,
    pub path: String,
    /// When the folder or file was created here (a fact, not a rule); none for a key.
    pub created_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedView {
    /// The log that matches the program exactly (the newest).
    pub log: Option<LogInfo>,
    /// Logs of the same program in another version: never used, offered for removal.
    pub stale: Vec<LogInfo>,
    pub why: Option<SharedWhy>,
    pub rows: Vec<SharedRow>,
}

fn named_like(n: &str, list: &[String]) -> bool {
    list.iter().any(|x| x.eq_ignore_ascii_case(n))
}

fn created_ms(p: &Path) -> Option<u64> {
    std::fs::symlink_metadata(p).and_then(|m| m.created()).ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
}

/// The rows of `log` for `app`: the logged objects that exist here, are plain (no link), lie where the log may point, belong to no other listed program, do
/// not touch the program's own folder, and are not found by the scan already (`plan`). Read only; never changes the plan.
// shortcut: only the current user's roots (Roaming, Local, Local\Programs, LocalLow, the user's Start menu, HKCU\Software) can be rows; ProgramData, Program Files and
// HKLM are not representable in the file, upgrade: a machine-wide class needs its own measurement and threat model (docs/shared-logs.md, why removal was rejected).
fn rows_of(env: &Env, app: &InstalledApp, log: &SharedLog, plan: Option<&Plan>) -> Result<Option<Vec<SharedRow>>> {
    let (others, _) = ops::others(env, app)?;
    let anchors = crate::scan::anchors_of(env, &others);
    let own = crate::scan::own_folder(env, app);
    let names = crate::scan::name_variants(&app.display_name);
    let pubs = app.publisher.as_deref().map(crate::scan::publisher_variants).unwrap_or_default();
    let cand_paths: Vec<&Path> = plan.iter().flat_map(|p| p.candidates.iter()).filter_map(|c| if let Target::Path { path, .. } = &c.target { Some(path.as_path()) } else { None }).collect();
    let cand_keys: Vec<&RegPath> = plan.iter().flat_map(|p| p.candidates.iter()).filter_map(|c| if let Target::RegKey { key } = &c.target { Some(key) } else { None }).collect();
    let mut entries: Vec<&Entry> = log.entries.iter().collect();
    entries.sort_by_key(|e| id_of(e));
    // (entry, place, folder-like, named like the program)
    let mut kept: Vec<(&Entry, Place, bool, bool)> = vec![];
    for e in entries {
        let Some(place) = expand(env, e) else { continue };
        let comps: Vec<&str> = e.rel.iter().map(String::as_str).collect();
        let leaf = comps.last().copied().unwrap_or("");
        let program_named = named_like(leaf, &names);
        // a vendor folder or key at depth 1 is not the program's
        if comps.len() == 1 && e.kind != Kind::File && named_like(leaf, &pubs) {
            continue;
        }
        match &place {
            Place::Path(p) => {
                let want = if e.kind == Kind::Dir { paths::Look::Dir } else { paths::Look::File };
                if paths::look_link(p) != want || paths::is_reparse(p).unwrap_or(true) || !paths::is_canonical(p) {
                    continue;
                }
                let group = if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) { Group::Shortcuts } else { Group::Data };
                if crate::safety::protected_reason(&env.folders, p, group).is_some() {
                    continue;
                }
                if own.as_deref().is_some_and(|o| same_or_inside(p, o) || same_or_inside(o, p)) || cand_paths.iter().any(|c| same_or_inside(p, c) || same_or_inside(c, p)) {
                    continue;
                }
                let a = &anchors;
                if a.covering(p, own.as_deref()).is_some() || a.data_dirs.iter().chain(&a.derived_dirs).any(|d| same_or_inside(p, d)) {
                    continue;
                }
                let kids: Vec<String> = if e.kind == Kind::Dir { disk::list_dir(p).map(|l| l.into_iter().take(5_000).map(|k| k.name).collect()).unwrap_or_default() } else { vec![] };
                let kid_refs: Vec<&str> = kids.iter().map(String::as_str).collect();
                if crate::lookalike::claimed_by(&comps, &kid_refs, &[], &anchors.names).is_some() {
                    continue;
                }
            }
            Place::Key(k) => {
                if !registry::exists(k) || anchors.key_holding(k).is_some() || anchors.key_inside(k).is_some() || cand_keys.iter().any(|c| c.same(k) || c.below(k).is_some() || k.below(c).is_some()) {
                    continue;
                }
                if crate::lookalike::claimed_by(&comps, &[], &[], &anchors.names).is_some() {
                    continue;
                }
            }
        }
        kept.push((e, place, e.kind != Kind::File, program_named));
    }
    // chain rule: a folder or key that holds another surviving object is skipped unless it is named like the program (the inner objects are the rows)
    let holds = |a: &Place, b: &Place| match (a, b) {
        (Place::Path(x), Place::Path(y)) => is_inside(y, x),
        (Place::Key(x), Place::Key(y)) => y.below(x).is_some(),
        _ => false,
    };
    let rows: Vec<SharedRow> = kept
        .iter()
        .filter(|(_, p, folder, named)| !(*folder && !*named && kept.iter().any(|(_, q, _, _)| holds(p, q))))
        .map(|(e, p, _, _)| match p {
            Place::Path(path) => SharedRow { kind: e.kind, path: path.display().to_string(), created_ms: created_ms(path) },
            Place::Key(k) => SharedRow { kind: Kind::Key, path: k.display().trim_end_matches(" (64)").to_string(), created_ms: None },
        })
        .collect();
    Ok((rows.len() <= MAX_ROWS).then_some(rows))
}

/// The card and the rows for a program. `plan` (the dry run or the review's plan) only removes rows the scan already offers or reports; it is never changed.
/// An empty view for a program with no stored log, a process that may not read the store, and every program that has no Uninstall key of its own.
// shortcut: no provenance and no signature: a file says who traced it only in words nobody checks, so the card is a report the reader must judge, upgrade: a signed
// journal if friends' logs are ever to be trusted more than a hint. Our own trusted trace of the program hides the log (`SharedWhy::OwnTrace`).
pub fn view(env: &Env, app: &InstalledApp, plan: Option<&Plan>) -> Result<SharedView> {
    let mut v = SharedView::default();
    if !eligible(app) {
        return Ok(v);
    }
    let mut mine = None;
    for (id, l) in list(env) {
        match mismatch(&l.program, app) {
            None if mine.is_none() => mine = Some((id, l)),
            Some("version") => v.stale.push(info(&id, &l)),
            _ => {}
        }
    }
    let Some((id, log)) = mine else { return Ok(v) };
    v.log = Some(info(&id, &log));
    if trace::find_for(env, app, false).is_some_and(|(_, u)| u.trusted) {
        v.why = Some(SharedWhy::OwnTrace);
        return Ok(v);
    }
    match rows_of(env, app, &log, plan)? {
        Some(rows) => v.rows = rows,
        None => v.why = Some(SharedWhy::TooMany),
    }
    Ok(v)
}

/// The report for an installed program (the dry run is made here and only read).
pub fn for_app(env: &Env, app_id: &str) -> Result<SharedView> {
    let app = crate::inventory::find_app(env, app_id)?;
    if !eligible(&app) || list(env).is_empty() {
        return Ok(SharedView::default());
    }
    let plan = ops::preview(env, app_id).ok();
    view(env, &app, plan.as_ref())
}

/// The report for an operation: the program as it was at `begin`, and the plan the review shows.
pub fn for_op(env: &Env, op_id: &str) -> Result<SharedView> {
    let op = ops::load(env, op_id)?;
    view(env, &op.app, op.plan.as_ref())
}

// ---------- the export ----------

/// One object the traced install created that the file may carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRow {
    pub id: String,
    pub kind: Kind,
    /// The path as the exporter's own machine has it (the dialog shows it so the user can see what leaves).
    pub path: String,
    /// Starts unticked: the path holds the user name, the profile folder name, the computer name or an account SID (`user`), or it looks like another
    /// installed program's (`other`).
    pub mark: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportPreview {
    pub trace_id: String,
    pub rows: Vec<ExportRow>,
    /// What stayed out: protected or outside the allowed roots, inside the program's own folders, or too deep for a key.
    pub left_out: usize,
}

fn tokenise(env: &Env, p: &Path) -> Option<(Root, Vec<String>)> {
    // the longest root wins (`Local\Programs` before `Local`)
    let all = [Root::RoamingAppData, Root::LocalAppData, Root::LocalAppDataLow, Root::UserPrograms, Root::StartMenuPrograms];
    let (root, base) = all.iter().filter_map(|r| env.folders.named.get(r.folder()?).filter(|d| is_inside(p, d)).map(|d| (*r, d))).max_by_key(|(_, d)| norm(d).len())?;
    let rel: Vec<String> = p.strip_prefix(base).ok().or_else(|| p.strip_prefix(paths::canonical(base).ok()?).ok())?.components().map(|c| c.as_os_str().to_str().map(str::to_string)).collect::<Option<_>>()?;
    Some((root, rel))
}

fn identity(app: &InstalledApp) -> Result<Program> {
    let (Some(publisher), Some(version), Some(src)) = (app.publisher.clone().filter(|p| !p.trim().is_empty()), app.display_version.clone().filter(|v| !v.trim().is_empty()), app.sources.first()) else {
        return Err(err(NO_IDENTITY));
    };
    let p = Program {
        name: app.display_name.trim().to_string(),
        publisher: publisher.trim().to_string(),
        version: version.trim().to_string(),
        key: src.path.rsplit('\\').next().unwrap_or("").to_string(),
        scope: if app.per_user { "user" } else { "machine" }.into(),
        view: (!app.per_user).then(|| if src.view == View::V64 { "64" } else { "32" }.to_string()),
    };
    [&p.name, &p.publisher, &p.version, &p.key].iter().all(|t| text_ok(t)).then_some(p).ok_or_else(|| err(NO_IDENTITY))
}

/// The entries of a linked, consistent journal with their marks. Created, not noise, topmost objects in the user's roots, plus the created children of a
/// topmost folder or key that is not named like the program (so a vendor container never hides what the install made inside it).
/// The exportable entries with their mark (`user` or `other`), and how many objects stayed out.
type Exportable = (Program, Vec<(Entry, Option<String>)>, usize);

fn candidates(env: &Env, j: &TraceJournal) -> Result<Exportable> {
    let TraceLink::Linked { app } = &j.link else { return Err(Error("the install was not linked to one program".into())) };
    if !trace::consistent(j) {
        return Err(Error("the journal is altered".into()));
    }
    let prog = identity(app)?;
    let created = trace::created(j);
    let own = trace::app_dirs(env, app);
    let names = crate::scan::name_variants(&app.display_name);
    let (others, _) = ops::others(env, app)?;
    let anchors = crate::scan::anchors_of(env, &others);
    let secrets: Vec<String> = [std::env::var("USERNAME").ok(), env.folders.profile.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()), std::env::var("COMPUTERNAME").ok()]
        .into_iter()
        .flatten()
        .map(|s| s.to_lowercase())
        .filter(|s| s.chars().count() >= 3)
        .collect();
    let mut out: Vec<(Entry, Option<String>)> = vec![];
    let mut left = 0usize;
    let take = |t: &Target, out: &mut Vec<(Entry, Option<String>)>, left: &mut usize| {
        let entry = match t {
            Target::Path { path, kind } => {
                let k = *kind;
                let tok = tokenise(env, path);
                let ok = tok.is_some() && matches!(k, PathKind::Dir | PathKind::File) && own.iter().all(|d| !same_or_inside(path, d) && !same_or_inside(d, path)) && crate::safety::protected_reason(&env.folders, path, Group::Data).is_none();
                match tok {
                    Some((root, rel)) if ok => Entry { kind: if k == PathKind::Dir { Kind::Dir } else { Kind::File }, root, rel },
                    _ => {
                        *left += 1;
                        return;
                    }
                }
            }
            Target::RegKey { key } => {
                let sw = env.software_roots.iter().find(|r| r.hive == Hive::Hkcu);
                match sw.and_then(|r| key.below(r)) {
                    // `below` lowercases; the key's own spelling is the path after the root
                    Some(rel) if (1..=2).contains(&rel.len()) => Entry { kind: Kind::Key, root: Root::HkcuSoftware, rel: key.path.split('\\').skip(sw.map_or(0, |r| r.path.split('\\').count())).map(str::to_string).collect() },
                    _ => {
                        *left += 1;
                        return;
                    }
                }
            }
            _ => return,
        };
        if !entry_ok(&entry) {
            *left += 1;
            return;
        }
        let mark = match expand(env, &entry) {
            Some(Place::Path(p)) if anchors.covering(&p, None).is_some() => Some("other"),
            Some(Place::Key(k)) if anchors.key_holding(&k).is_some() || anchors.key_inside(&k).is_some() => Some("other"),
            _ => None,
        };
        let comps: Vec<&str> = entry.rel.iter().map(String::as_str).collect();
        let mark = mark.or_else(|| crate::lookalike::claimed_by(&comps, &[], &[], &anchors.names).map(|_| "other")).or_else(|| {
            entry.rel.iter().any(|c| secrets.iter().any(|s| c.to_lowercase().contains(s.as_str())) || c.to_uppercase().contains("S-1-5-21-")).then_some("user")
        });
        out.push((entry, mark.map(str::to_string)));
    };
    let mut tops: Vec<&TraceChange> = created.values().copied().filter(|c| !c.noise && trace::parent_id(&c.target).is_none_or(|p| !created.contains_key(p.as_str()))).collect();
    tops.sort_by(|a, b| a.id.cmp(&b.id));
    for c in tops {
        take(&c.target, &mut out, &mut left);
        let leaf = match &c.target {
            Target::Path { path, .. } => path.file_name().map(|n| n.to_string_lossy().to_string()),
            Target::RegKey { key } => key.path.rsplit('\\').next().map(str::to_string),
            _ => None,
        }
        .unwrap_or_default();
        let folderish = matches!(&c.target, Target::RegKey { .. } | Target::Path { kind: PathKind::Dir, .. });
        if folderish && !named_like(&leaf, &names) {
            let mut kids: Vec<&&TraceChange> = created.values().filter(|k| !k.noise && trace::parent_id(&k.target).as_deref() == Some(c.id.as_str())).collect();
            kids.sort_by(|a, b| a.id.cmp(&b.id));
            for k in kids {
                take(&k.target, &mut out, &mut left);
            }
        }
    }
    out.sort_by_key(|(e, _)| id_of(e));
    out.dedup_by(|a, b| id_of(&a.0) == id_of(&b.0));
    Ok((prog, out, left))
}

/// What a trace would put into a shared file, for the per-row checkboxes. More than `MAX_ENTRIES` rows: nothing (`SHARED_TOO_MANY`).
// shortcut: the export scrub knows the user name, the profile folder name, the computer name and `S-1-5-21-` only: nicknames and transliterations are marked by the
// user's own eyes in the dialog, and more than `MAX_ENTRIES` rows export nothing; upgrade: a user-supplied word list if a real leak is reported.
pub fn export_preview(env: &Env, trace_id: &str) -> Result<ExportPreview> {
    let j = trace::load(env, trace_id)?;
    let (_, rows, left_out) = candidates(env, &j)?;
    if rows.len() > MAX_ENTRIES {
        return Err(err(TOO_MANY));
    }
    if rows.is_empty() {
        return Err(Error("nothing of this install can be shared".into()));
    }
    let rows = rows
        .into_iter()
        .map(|(e, mark)| {
            let path = match expand(env, &e) {
                Some(Place::Path(p)) => p.display().to_string(),
                Some(Place::Key(k)) => k.display().trim_end_matches(" (64)").to_string(),
                None => String::new(),
            };
            ExportRow { id: id_of(&e), kind: e.kind, path, mark }
        })
        .collect();
    Ok(ExportPreview { trace_id: trace_id.to_string(), rows, left_out })
}

/// The text of the file for the ticked rows (`ids` of `export_preview`); at least one row, at most `MAX_ENTRIES`, at most `MAX_FILE` bytes. Only ticked rows are written.
pub fn export_text(env: &Env, trace_id: &str, ids: &[String]) -> Result<String> {
    let j = trace::load(env, trace_id)?;
    let (program, rows, _) = candidates(env, &j)?;
    let want: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let entries: Vec<Entry> = rows.into_iter().map(|(e, _)| e).filter(|e| want.contains(id_of(e).as_str())).collect();
    if entries.is_empty() {
        return Err(Error("no row is ticked".into()));
    }
    let log = SharedLog { format: FORMAT.into(), version: VERSION, traced: date_of(now_ms()), program, entries };
    let text = serde_json::to_string_pretty(&log)?;
    // what leaves is what the importer accepts
    parse(&text)?;
    Ok(text)
}

/// Writes the file: a new file only (`create_new`), unless `force`. A chosen name that exists is never silently replaced.
pub fn export_write(env: &Env, trace_id: &str, ids: &[String], file: &Path, force: bool) -> Result<()> {
    let text = export_text(env, trace_id, ids)?;
    if !paths::is_local_abs(file) {
        return Err(Error("a local file name is needed".into()));
    }
    let mut f = if force { std::fs::File::create(file) } else { std::fs::File::create_new(file) }.map_err(|e| Error(format!("cannot create the file: {e}")))?;
    std::io::Write::write_all(&mut f, text.as_bytes())?;
    f.sync_all()?;
    Ok(())
}

/// The default file name offered by the save dialog: `<program> <version>.uni-log.json` with characters Windows does not allow in a name replaced.
pub fn default_name(env: &Env, trace_id: &str) -> Result<String> {
    let j = trace::load(env, trace_id)?;
    let p = identity_of(&j)?;
    let clean: String = format!("{} {}", p.name, p.version).chars().map(|c| if c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
    Ok(format!("{}.uni-log.json", clean.trim().trim_end_matches('.')))
}

fn identity_of(j: &TraceJournal) -> Result<Program> {
    match &j.link {
        TraceLink::Linked { app } => identity(app),
        _ => Err(Error("the install was not linked to one program".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_797_000_000_000; // 2026-12-11

    fn good() -> String {
        r#"{"format":"uniinstaller-shared-log","version":1,"traced":"2026-12-12","program":{"name":"Example App","publisher":"Example Ltd","version":"1.2.3","key":"{1B2C}","scope":"machine","view":"64"},
        "entries":[{"kind":"dir","root":"roamingAppData","rel":["ExmplSoft","Cache"]},{"kind":"file","root":"startMenuPrograms","rel":["Example","Example Help.lnk"]},{"kind":"key","root":"hkcuSoftware","rel":["ExmplSoft"]}]}"#
            .to_string()
    }

    fn code(r: Result<SharedLog>) -> String {
        r.expect_err("must be refused").0
    }

    #[test]
    fn a_good_log_parses_and_round_trips() {
        let l = parse_at(&good(), NOW).unwrap();
        assert_eq!(l.entries.len(), 3);
        let back = serde_json::to_string(&l).unwrap();
        assert_eq!(parse_at(&back, NOW).unwrap(), l);
        assert!(parse_at(&format!("\u{feff}{}", good()), NOW).is_ok(), "one BOM is accepted");
    }

    fn with(from: &str, to: &str) -> String {
        let g = good();
        assert!(g.contains(from), "{from}");
        g.replacen(from, to, 1)
    }

    #[test]
    fn schema_table() {
        let c = |t: String| code(parse_at(&t, NOW));
        assert_eq!(c("{".into()), NOT_JSON);
        assert_eq!(c("[]".into()), SCHEMA);
        assert_eq!(c(with("uniinstaller-shared-log", "other")), SCHEMA);
        assert_eq!(c(with("\"version\":1", "\"version\":2")), NEWER);
        assert_eq!(c(with("\"version\":1", "\"version\":0")), SCHEMA);
        assert_eq!(c(with("\"version\":1,", "\"version\":1,\"extra\":1,")), SCHEMA, "an unknown field");
        assert_eq!(c(with("\"version\":1,", "\"version\":1,\"version\":1,")), SCHEMA, "a duplicate field");
        assert_eq!(c(with("\"kind\":\"dir\"", "\"kind\":\"service\"")), SCHEMA, "an unknown kind");
        assert_eq!(c(with("roamingAppData", "programFiles")), SCHEMA, "an unknown root");
        assert_eq!(c(with("\"traced\":\"2026-12-12\"", "\"traced\":\"2026-02-30\"")), format!("{BAD_TEXT}: traced"));
        assert_eq!(c(with("\"traced\":\"2026-12-12\"", "\"traced\":\"2027-01-01\"")), format!("{BAD_TEXT}: traced"), "in the future");
        assert_eq!(c(with("\"name\":\"Example App\"", "\"name\":\" Example App\"")), format!("{BAD_TEXT}: name"));
        assert_eq!(c(with("\"name\":\"Example App\"", "\"name\":\"\"")), format!("{BAD_TEXT}: name"));
        assert_eq!(c(with("\"name\":\"Example App\"", "\"name\":\"a\\u0001b\"")), format!("{BAD_TEXT}: name"));
        assert_eq!(c(with("\"scope\":\"machine\"", "\"scope\":\"both\"")), format!("{BAD_TEXT}: scope"));
        assert_eq!(c(with(",\"view\":\"64\"", "")), format!("{BAD_TEXT}: scope"), "a machine entry needs its view");
        assert_eq!(c(with("\"entries\":[", "\"entries\":[{\"kind\":\"dir\",\"root\":\"roamingAppData\",\"rel\":[\"ExmplSoft\",\"Cache\"]},")), LIMIT, "a duplicate entry");
        assert_eq!(c(with("\"entries\":[{\"kind\":\"dir\",\"root\":\"roamingAppData\",\"rel\":[\"ExmplSoft\",\"Cache\"]},", "\"entries\":[{\"kind\":\"dir\",\"root\":\"roamingAppData\",\"rel\":[\"ExmplSoft\",\"CACHE\"]},{\"kind\":\"dir\",\"root\":\"roamingAppData\",\"rel\":[\"exmplsoft\",\"cache\"]},")), LIMIT, "duplicates ignore case");
        assert_eq!(c(with("\"entries\":[", "\"entries\":[],\"x\":[")), SCHEMA);
    }

    #[test]
    fn limits_hold_at_n_and_n_plus_one() {
        let many = |n: usize| {
            let e: Vec<String> = (0..n).map(|i| format!(r#"{{"kind":"dir","root":"localAppData","rel":["App{i}"]}}"#)).collect();
            format!(r#"{{"format":"{FORMAT}","version":1,"traced":"2026-12-12","program":{{"name":"A b","publisher":"P p","version":"1","key":"k","scope":"user"}},"entries":[{}]}}"#, e.join(","))
        };
        assert!(parse_at(&many(500), NOW).is_ok());
        assert_eq!(code(parse_at(&many(501), NOW)), LIMIT);
        assert_eq!(code(parse_at(&many(0), NOW)), LIMIT);
        assert_eq!(code(parse_at(&" ".repeat(MAX_FILE as usize + 1), NOW)), TOO_BIG);
        let deep = |n: usize| format!(r#"{{"kind":"dir","root":"localAppData","rel":[{}]}}"#, (0..n).map(|_| "\"a\"").collect::<Vec<_>>().join(","));
        let one = |e: String| good().replace(r#"{"kind":"dir","root":"roamingAppData","rel":["ExmplSoft","Cache"]}"#, &e);
        assert!(parse_at(&one(deep(16)), NOW).is_ok());
        assert_eq!(code(parse_at(&one(deep(17)), NOW)), BAD_PATH);
        let long = |n: usize| format!(r#"{{"kind":"dir","root":"localAppData","rel":["{}"]}}"#, "a".repeat(n));
        assert!(parse_at(&one(long(255)), NOW).is_ok());
        assert_eq!(code(parse_at(&one(long(256)), NOW)), BAD_PATH);
        // the whole relative path: five components of 255 units are over 1,024
        assert_eq!(code(parse_at(&one(format!(r#"{{"kind":"dir","root":"localAppData","rel":["{0}","{0}","{0}","{0}","{0}"]}}"#, "a".repeat(255))), NOW)), BAD_PATH);
    }

    #[test]
    fn components_table() {
        for bad in ["", ".", "..", "a:b", "a\\b", "a/b", "a*", "a?", "a\"b", "a<b", "a>b", "a|b", "PROGRA~1", "con", "CON", "nul.txt", "COM1", "lpt9.log", "Aux ", " a", "a ", "a.", "a\u{1}", "a\u{7f}", "\u{202e}\u{1}"] {
            assert!(!component_ok(bad), "{bad:?}");
        }
        for good in ["a", "Example App", "a.b", "COM10", "COMX", "console", "ünï", "Папка", "a b.lnk"] {
            assert!(component_ok(good), "{good}");
        }
    }

    #[test]
    fn kind_root_depth_table() {
        let e = |kind, root, rel: &[&str]| Entry { kind, root, rel: rel.iter().map(|s| s.to_string()).collect() };
        assert!(entry_ok(&e(Kind::Dir, Root::LocalAppDataLow, &["a"])));
        assert!(entry_ok(&e(Kind::File, Root::UserPrograms, &["a", "b.exe"])));
        assert!(entry_ok(&e(Kind::Key, Root::HkcuSoftware, &["Vendor", "App"])));
        assert!(!entry_ok(&e(Kind::Key, Root::HkcuSoftware, &["a", "b", "c"])), "a key is two deep at most");
        assert!(!entry_ok(&e(Kind::Key, Root::HkcuSoftware, &["Microsoft"])), "a reserved first key");
        assert!(!entry_ok(&e(Kind::Key, Root::HkcuSoftware, &["classes", "x"])));
        assert!(!entry_ok(&e(Kind::Key, Root::LocalAppData, &["a"])), "a key under a folder root");
        assert!(!entry_ok(&e(Kind::Dir, Root::HkcuSoftware, &["a"])), "a folder under the registry root");
        assert!(!entry_ok(&e(Kind::Dir, Root::LocalAppData, &[])));
        assert!(!entry_ok(&e(Kind::Key, Root::HkcuSoftware, &["a\\b"])));
        assert!(!entry_ok(&e(Kind::Dir, Root::LocalAppData, &["a", ".."])));
        // no machine root can even be written down
        for root in ["programFiles", "programData", "hklm", "commonStartMenu", "desktop", "hku", "run", "uninstall", "classes", "services", "tasks"] {
            let t = good().replace("roamingAppData", root);
            assert_eq!(code(parse_at(&t, NOW)), SCHEMA, "{root}");
        }
    }

    #[test]
    fn expand_checks_again() {
        let dir = tempfile::tempdir().unwrap();
        let env = crate::sandbox::seed(dir.path(), &format!("shx{}", std::process::id())).unwrap();
        let ok = Entry { kind: Kind::Dir, root: Root::RoamingAppData, rel: vec!["Vendor".into(), "App".into()] };
        let Some(Place::Path(p)) = expand(&env, &ok) else { panic!("a good entry expands") };
        assert!(p.ends_with(r"Vendor\App") && is_inside(&p, env.folders.named.get("RoamingAppData").unwrap()));
        let k = Entry { kind: Kind::Key, root: Root::HkcuSoftware, rel: vec!["Vendor".into()] };
        assert!(matches!(expand(&env, &k), Some(Place::Key(k)) if k.hive == Hive::Hkcu && k.path.ends_with("Vendor")));
        for bad in [vec!["..".to_string()], vec!["a".into(), "..".into(), "b".into()], vec!["con".into()], vec!["a:b".into()], vec![]] {
            assert!(expand(&env, &Entry { kind: Kind::Dir, root: Root::RoamingAppData, rel: bad.clone() }).is_none(), "{bad:?}");
        }
        let _ = crate::sandbox::clean(dir.path(), &format!("shx{}", std::process::id()));
    }

    #[test]
    fn matching_is_exact() {
        let app = InstalledApp {
            shared_component: false,
            id: "HKLM64:{1B2C}".into(),
            key_name: "{1B2C}".into(),
            sources: vec![RegPath::new(Hive::Hklm, View::V64, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{1b2c}")],
            display_name: "example app".into(),
            display_version: Some("1.2.3".into()),
            publisher: Some(" Example Ltd ".into()),
            install_location: None,
            display_icon: None,
            uninstall_string: None,
            quiet_uninstall_string: None,
            modify_path: None,
            install_date: None,
            estimated_size_kb: None,
            windows_installer: false,
            product_code: None,
            per_user: false,
            hidden: None,
            package: None,
            manager: None,
        };
        let p = parse_at(&good(), NOW).unwrap().program;
        assert_eq!(mismatch(&p, &app), None);
        let ch = |f: fn(&mut InstalledApp)| {
            let mut a = app.clone();
            f(&mut a);
            mismatch(&p, &a)
        };
        assert_eq!(ch(|a| a.display_name = "Example App 2".into()), Some("name"));
        assert_eq!(ch(|a| a.publisher = None), Some("publisher"));
        assert_eq!(ch(|a| a.per_user = true), Some("scope"));
        assert_eq!(ch(|a| a.sources[0].view = View::V32), Some("key"));
        assert_eq!(ch(|a| a.sources[0].path = "x\\other".into()), Some("key"));
        assert_eq!(ch(|a| a.display_version = Some("1.2.4".into())), Some("version"));
        assert_eq!(ch(|a| a.display_version = None), Some("version"));
    }

    /// Truncation at every offset, byte flips and token mutations never panic, and anything accepted meets every limit and re-serialises to itself.
    #[test]
    fn hostile_mutations_never_panic() {
        let base = good();
        let check = |t: &str| {
            if let Ok(l) = parse_at(t, NOW) {
                assert!(l.entries.len() <= MAX_ENTRIES && l.entries.iter().all(entry_ok), "{t}");
                assert_eq!(parse_at(&serde_json::to_string(&l).unwrap(), NOW).unwrap(), l);
            }
        };
        for i in 0..base.len() {
            if base.is_char_boundary(i) {
                check(&base[..i]);
            }
        }
        let bytes = base.as_bytes();
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let mut b = bytes.to_vec();
            let n = (next() % 3 + 1) as usize;
            for _ in 0..n {
                let i = (next() as usize) % b.len();
                b[i] = (next() & 0xFF) as u8;
            }
            if let Ok(t) = std::str::from_utf8(&b) {
                check(t);
            }
        }
        let tokens = ["\"", ",", ":", "{", "}", "[", "]", "null", "1", "-1", "1e999", "\"\\ud800\"", "\"\\u0000\"", "true", "\"..\"", "\"con\"", "\"a\\\\b\""];
        let parts: Vec<&str> = base.split_inclusive([',', ':', '[', ']', '{', '}']).collect();
        for _ in 0..5_000 {
            let mut p = parts.clone();
            let i = (next() as usize) % p.len();
            p[i] = tokens[(next() as usize) % tokens.len()];
            check(&p.concat());
        }
    }

    #[test]
    fn dates_are_calendar_dates() {
        assert_eq!(date_of(NOW), "2026-12-11");
        assert!(date_ok("2024-02-29", NOW) && !date_ok("2023-02-29", NOW) && !date_ok("2026-13-01", NOW) && !date_ok("2026-12-1", NOW) && !date_ok("1999-12-31", NOW));
        assert!(date_ok("2026-12-12", NOW), "tomorrow is allowed");
        assert!(!date_ok("2026-12-13", NOW));
    }

    #[test]
    fn read_refuses_what_is_not_a_plain_file() {
        assert_eq!(code(read(Path::new(r"\\.\pipe\x"))), NOT_FILE);
        assert_eq!(code(read(Path::new(r"\\server\share\x.json"))), NOT_FILE);
        assert_eq!(code(read(Path::new("relative.json"))), NOT_FILE);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(code(read(dir.path())), NOT_FILE, "a folder");
        let p = dir.path().join("big.json");
        std::fs::write(&p, vec![b' '; MAX_FILE as usize + 1]).unwrap();
        assert_eq!(code(read(&p)), TOO_BIG);
        let ok = dir.path().join("ok.json");
        std::fs::write(&ok, good().replace("2026-12-12", &date_of(now_ms()))).unwrap();
        assert!(read(&ok).is_ok());
    }
}
