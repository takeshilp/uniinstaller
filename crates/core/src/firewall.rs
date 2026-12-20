//! Firewall rules as leftovers (docs/firewall.md): one rule of the local store, by its id (the registry value name = the WMI `InstanceID`), removed when
//! it allows a file of the program that is gone, put back with the same id. The unit never is "every rule named X": display names are not unique.
//! This file holds the pure rule parser, the judgement (`evaluate`, scan and apply alike), the sandbox stand-in (the store is a test key) and the real
//! system's WMI calls (`wmi`, on since the lab showed delete and create-with-id work: `ENABLED`, docs/firewall.md).
use crate::env::Env;
use crate::model::*;
use crate::ops::NOT_REMOVED;
use crate::references::{hits, user_dependent_block, windows_component};
use crate::registry;
use crate::scan::{Ctx, Eval};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use winreg::enums::{KEY_READ, RegType};

/// The switch of real-system removal and restore: on since lab run 20261209-012122 (`nsis-machine-svc`, docs/firewall.md) showed that a WMI delete
/// removes exactly one rule and a WMI create puts it back with its id and body. Set it to `false` to make every firewall row `Unsupported` again.
pub const ENABLED: bool = true;
/// Set by the lab driver inside Windows Sandbox only (its guest check), so the lab tests the real path even while `ENABLED` is off.
static GUEST: AtomicBool = AtomicBool::new(false);

/// The lab driver calls this after its guest check (token user `WDAGUtilityAccount` plus `UNIINSTALLER_LAB`); nothing else may.
pub fn allow_in_guest() {
    GUEST.store(true, Ordering::SeqCst);
}

fn enabled() -> bool {
    ENABLED || GUEST.load(Ordering::SeqCst)
}

// Rules with several local ports or a port range: on since lab run 20261212-073909 proved the create puts them back (docs/firewall.md).
// Set it to `false` again to make them report only if a release finds a shape the create does not keep.
pub const PORT_LISTS: bool = true;

fn ports_enabled() -> bool {
    PORT_LISTS || GUEST.load(Ordering::SeqCst)
}

pub const FW_EXISTS: &str = "a firewall rule with this id exists with other contents now; left untouched";
pub const FW_DIFFERS: &str = "the firewall stored the rule differently";
const NOT_ENABLED: &str = "removing firewall rules is not enabled yet";
const PORTS_OFF: &str = "removing rules with port ranges or several ports is not enabled yet";
pub const TOO_LONG: &str = "the rule is too long";
/// Size limits of an untrusted rule text (the backup is user-writable): characters of the text, port values in one rule.
// shortcut: 4096 characters and 64 port values; a longer rule is report only, upgrade: raise them when a real rule needs it (the longest on the owner's machine is far below).
const MAX_TEXT: usize = 4096;
const MAX_PORTS: usize = 64;

/// A rule string normalized: the version prefix and the field order are gone, repeated fields are sorted. Equal rules have equal `Rule`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    fields: BTreeMap<String, Vec<String>>,
}

/// Fields that may repeat in a rule string.
const MULTI: &[&str] = &["profile", "lport", "lport2_10", "rport", "la4", "la6", "ra4", "ra6", "icmp4", "icmp6"];
const SINGLE: &[&str] = &["action", "active", "dir", "protocol", "app", "name", "desc", "svc", "embedctxt", "edge", "defer"];

impl Rule {
    pub fn one(&self, field: &str) -> Option<&str> {
        self.fields.get(field).and_then(|v| v.first()).map(String::as_str)
    }

    pub fn all(&self, field: &str) -> &[String] {
        self.fields.get(field).map_or(&[], Vec::as_slice)
    }
}

/// A canonical port value: `n` or `lo-hi` with lo < hi, decimal, no leading zero, 1..=65535. Keywords (`RPC`, `IPTLSIn`) are not ports.
fn port_range(v: &str) -> Option<(u32, u32)> {
    let num = |s: &str| if s.starts_with('0') || s.len() > 5 || !s.bytes().all(|b| b.is_ascii_digit()) { None } else { s.parse::<u32>().ok().filter(|n| *n <= 65535) };
    match v.split_once('-') {
        None => num(v).map(|n| (n, n)),
        Some((a, b)) => Some((num(a)?, num(b)?)).filter(|(a, b)| a < b),
    }
}

fn valid_value(field: &str, v: &str) -> bool {
    let addr = |a: &str| {
        const KEYWORDS: [&str; 5] = ["LocalSubnet", "DNS", "DHCP", "WINS", "DefaultGateway"];
        KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(a)) || (!a.is_empty() && a.bytes().all(|b| b.is_ascii_hexdigit() || matches!(b, b'.' | b':' | b'/' | b'-')))
    };
    match field {
        "action" => ["allow", "block"].iter().any(|x| x.eq_ignore_ascii_case(v)),
        "active" | "edge" => ["true", "false"].iter().any(|x| x.eq_ignore_ascii_case(v)),
        "dir" => ["in", "out"].iter().any(|x| x.eq_ignore_ascii_case(v)),
        "protocol" => !v.is_empty() && v.len() <= 3 && v.bytes().all(|b| b.is_ascii_digit()),
        "profile" => ["domain", "private", "public"].iter().any(|x| x.eq_ignore_ascii_case(v)),
        "defer" => ["app", "user"].iter().any(|x| x.eq_ignore_ascii_case(v)),
        "lport" | "lport2_10" | "rport" => port_range(v).is_some(),
        "la4" | "la6" | "ra4" | "ra6" => addr(v),
        "icmp4" | "icmp6" => !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit() || matches!(b, b':' | b'*' | b',')),
        _ => !v.is_empty(), // app, name, desc, svc, embedctxt: free text, never empty
    }
}

/// Parses a rule string (`v2.31|Action=Allow|Active=TRUE|Dir=In|...|`). Any field or value outside the whitelist is `Err(<field>)`: such a rule cannot
/// be put back exactly (`LUOwn`, `RMauth`, `LPort=RPC`, ...), so it is never removable.
pub fn parse(text: &str) -> Result<Rule, String> {
    if text.chars().count() > MAX_TEXT {
        return Err(TOO_LONG.into());
    }
    let mut parts = text.split('|');
    let version = parts.next().unwrap_or("");
    let ok = version.strip_prefix('v').and_then(|v| v.split_once('.')).is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit()));
    if !ok {
        return Err("version".into());
    }
    let mut fields: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in parts.filter(|p| !p.is_empty()) {
        let Some((k, v)) = p.split_once('=') else { return Err(p.chars().take(40).collect()) };
        let key = k.to_ascii_lowercase();
        let multi = MULTI.contains(&key.as_str());
        if !(multi || SINGLE.contains(&key.as_str())) || !valid_value(&key, v) {
            return Err(k.to_string());
        }
        let slot = fields.entry(key).or_default();
        if !multi && !slot.is_empty() {
            return Err(k.to_string());
        }
        slot.push(v.to_string());
    }
    // mpssvc puts a range into `LPort2_10` and a single port into `LPort`; the create cannot choose, so both fold into `lport`.
    if let Some(v) = fields.remove("lport2_10") {
        fields.entry("lport".into()).or_default().extend(v);
    }
    let ports: usize = ["lport", "rport"].iter().map(|f| fields.get(*f).map_or(0, Vec::len)).sum();
    if ports > MAX_PORTS {
        return Err("LPort".into());
    }
    for (k, v) in &mut fields {
        if matches!(k.as_str(), "lport" | "rport") {
            v.sort_by_key(|x| port_range(x));
            // no duplicate value; an overlap stays allowed: Zoom's own `airhost.exe` rules hold `8888` next to `7200-17210` (measured on the owner's machine)
            if v.windows(2).any(|w| w[0] == w[1]) {
                return Err(if k.as_str() == "lport" { "LPort" } else { "RPort" }.into());
            }
        } else if MULTI.contains(&k.as_str()) {
            v.sort_by_key(|x| x.to_ascii_lowercase());
        }
    }
    Ok(Rule { fields })
}

/// Why `parse` refused a rule, for a person.
pub fn parse_problem(f: &str) -> String {
    if f == TOO_LONG { TOO_LONG.to_string() } else { format!("the rule uses {}, which cannot be put back exactly", crate::references::clean(f)) }
}

/// More than one local port value or any port range: what `PORT_LISTS` gates (on the normalized rule, so the field a range was stored in does not matter).
fn uses_port_lists(rule: &Rule) -> bool {
    rule.all("lport").len() > 1 || rule.all("lport").iter().chain(rule.all("rport")).any(|p| p.contains('-'))
}

fn blk(code: BlockCode, detail: impl Into<String>) -> Block {
    Block { code, detail: detail.into(), path: None }
}

/// A "still there" block that names its file, so `ops::rescan_may_find` can tell when the apply removed it.
fn blk_at(code: BlockCode, detail: impl Into<String>, path: &Path) -> Block {
    Block { code, detail: detail.into(), path: Some(path.to_path_buf()) }
}

// shortcut: only the local persistent store is read (the registry value), never Group Policy rules or the active store, and a rule Windows regenerates is not detected; upgrade: read the active store too if the lab or a user shows it.
fn read_rule(env: &Env, id: &str) -> io::Result<Option<String>> {
    let k = registry::open(&env.firewall_rules, KEY_READ)?;
    match k.get_raw_value(id) {
        Ok(v) if v.bytes.len() > 2 * MAX_TEXT + 2 => Err(io::Error::new(io::ErrorKind::InvalidData, TOO_LONG)),
        Ok(v) if matches!(v.vtype, RegType::REG_SZ | RegType::REG_EXPAND_SZ) => Ok(Some(String::from_utf16_lossy(&v.bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()).trim_end_matches('\0').to_string())),
        Ok(_) => Err(io::Error::other("the rule is not text")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The program path of a rule: its `App` field with `%VAR%` expanded the same way for every user (`expand_agreed`).
fn app_of(rule: &Rule) -> Result<Option<PathBuf>, Block> {
    let Some(raw) = rule.one("app") else { return Ok(None) };
    if let Some(b) = user_dependent_block(Hive::Hklm, raw) {
        return Err(b);
    }
    let text = if raw.contains('%') { crate::expand::expand_agreed(raw).map_err(|n| blk(BlockCode::Unsupported, format!("the rule uses %{n}%")))? } else { raw.to_string() };
    Ok(Some(PathBuf::from(text.trim().trim_matches('"').trim())))
}

/// The rules that do not depend on the operation: shared by the scan, the apply and the restore (which re-checks a backup it reads from a manifest).
fn static_problem(env: &Env, rule: &Rule) -> Option<Block> {
    if rule.one("name").is_some_and(|n| n.starts_with('@')) || rule.one("embedctxt").is_some_and(|n| n.starts_with('@')) {
        return Some(blk(BlockCode::ProtectedRegistry, "a Windows rule"));
    }
    if let Err(f) = create_plan(rule) {
        return Some(blk(BlockCode::Unsupported, format!("the rule uses {f}, which cannot be put back exactly")));
    }
    if !env.sandbox && uses_port_lists(rule) && !ports_enabled() {
        return Some(blk(BlockCode::Unsupported, PORTS_OFF));
    }
    let app = match app_of(rule) {
        Ok(Some(a)) => a,
        Ok(None) => return Some(blk(BlockCode::SharedWithOtherApp, "the rule applies to every program")),
        Err(b) => return Some(b),
    };
    if !crate::paths::is_local_abs(&app) {
        return Some(blk(BlockCode::OutsideAllowedZone, "the rule names no full path"));
    }
    windows_component(env, &app).then(|| blk(BlockCode::ProtectedPath, format!("the rule allows {} in a Windows component folder", app.display())))
}

/// Why a rule may not be removed, if it may not (scan and apply, the same rules). The ident is the rule text as stored.
pub fn evaluate(ctx: &Ctx, id: &str) -> Eval {
    let fail = |blocks: Vec<Block>| Eval { blocks, ident: Ident::None {}, size: 0, user_data: false };
    let env = ctx.env;
    if !env.sandbox {
        if !enabled() {
            return fail(vec![blk(BlockCode::Unsupported, NOT_ENABLED)]);
        }
        match crate::sysobj::running(env, "mpssvc") {
            Ok(true) => {}
            Ok(false) => return fail(vec![blk(BlockCode::Unverifiable, "the firewall service is not running")]),
            Err(e) => return fail(vec![blk(BlockCode::Unverifiable, format!("cannot query the firewall service: {e}"))]),
        }
    }
    let Some(dir) = ctx.refs_dir() else { return fail(vec![blk(BlockCode::OutsideAllowedZone, "no confirmed program folder")]) };
    let text = match read_rule(env, id) {
        Ok(Some(t)) => t,
        Ok(None) => return fail(vec![blk(BlockCode::Unverifiable, "the rule is not in the store")]),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => return fail(vec![blk(BlockCode::Unsupported, TOO_LONG)]),
        Err(e) => return fail(vec![blk(BlockCode::Unverifiable, format!("cannot read the rule: {e}"))]),
    };
    let ident = Ident::Rule { text: text.clone() };
    let done = |blocks: Vec<Block>| Eval { blocks, ident: ident.clone(), size: 0, user_data: false };
    let rule = match parse(&text) {
        Ok(r) => r,
        Err(f) => return done(vec![blk(BlockCode::Unsupported, parse_problem(&f))]),
    };
    if let Some(b) = static_problem(env, &rule) {
        return done(vec![b]);
    }
    let Ok(Some(app)) = app_of(&rule) else { return done(vec![blk(BlockCode::Unsupported, "the rule names no usable program")]) };
    if !hits(&app, dir, true) {
        return done(vec![blk(BlockCode::OutsideAllowedZone, "the rule allows a file outside the program's folder")]);
    }
    if let Some(why) = crate::safety::points_into(ctx.theirs(), &app.to_string_lossy()) {
        return done(vec![blk(BlockCode::SharedWithOtherApp, why)]);
    }
    match std::fs::symlink_metadata(&app) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => done(vec![]),
        Err(e) => done(vec![blk(BlockCode::Unverifiable, format!("cannot look at {}: {e}", app.display()))]),
        Ok(_) => done(vec![blk_at(BlockCode::AppStillInstalled, format!("{} is still there", app.display()), &app)]),
    }
}

type Snapshot = BTreeMap<String, (u32, Vec<u8>)>;

/// Every value of the store, name (lower-case) -> (type, bytes).
fn snapshot(env: &Env) -> io::Result<Snapshot> {
    let k = registry::open(&env.firewall_rules, KEY_READ)?;
    let mut out = Snapshot::new();
    for r in k.enum_values() {
        let (n, v) = r?;
        out.insert(n.to_lowercase(), (v.vtype as u32, v.bytes.into_owned()));
    }
    Ok(out)
}

type Hook = Box<dyn Fn(&Env)>;

thread_local! {
    /// Test hook: runs between the create and the read-back of `restore` on the calling thread (`restore_deletes_a_rule_that_reads_back_differently`).
    #[doc(hidden)]
    pub static AFTER_CREATE: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) };
    /// Test hook: runs between the two snapshots of `remove` on the calling thread (`apply_fails_when_another_rule_changes`).
    #[doc(hidden)]
    pub static BETWEEN: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) };
}

/// Removes exactly one rule, by id. Returns Ok(false) when the stored text is not the one that was judged (the apply records `Changed`). Before and
/// after, the whole store is snapshotted: afterwards it must equal the first snapshot minus this one value, else the item is `Failed` and nothing is retried.
pub fn remove(env: &Env, id: &str, text: &str) -> io::Result<bool> {
    let before = snapshot(env)?;
    let key = id.to_lowercase();
    let same = read_rule(env, id)?.is_some_and(|t| t == text);
    if !same {
        return Ok(false);
    }
    if env.sandbox {
        registry::delete_value(&env.firewall_rules, id)?;
    } else if enabled() {
        wmi::delete(id)?;
    } else {
        return Err(io::Error::other(NOT_ENABLED));
    }
    BETWEEN.with(|h| {
        if let Some(f) = h.borrow().as_ref() {
            f(env);
        }
    });
    let mut want = before;
    want.remove(&key);
    if snapshot(env)? != want {
        return Err(io::Error::other("the firewall store changed beyond this rule"));
    }
    Ok(true)
}

// Free, supported rules proceed to create. The preview stops here, including when a matching rule already exists.
pub(crate) fn check_restore(env: &Env, op: &Operation, target: &Target, backup: &Ident, status: ItemStatus) -> Result<Rule, (RestoreStatus, Option<String>)> {
    let (Target::FirewallRule { id }, Ident::Rule { text }) = (target, backup) else { return Err((RestoreStatus::Failed, Some("backup does not match the target".into()))) };
    let fail = |why: String| (RestoreStatus::Failed, Some(format!("blocked: {why}")));
    // A manifest is user-writable: the backup is judged again, as `restore_system` does for services.
    let rule = match parse(text) {
        Ok(r) => r,
        Err(f) => return Err(fail(if f == TOO_LONG { f } else { format!("the rule uses {f}") })),
    };
    if let Some(b) = static_problem(env, &rule) {
        return Err(fail(b.detail));
    }
    let dir = match op.plan.as_ref().map(|p| (&p.install_dir_status, &p.install_dir)) {
        Some((DirStatus::Confirmed {}, Some(d))) => d.clone(),
        _ => return Err(fail("the operation has no confirmed program folder".into())),
    };
    match app_of(&rule) {
        Ok(Some(app)) if hits(&app, &dir, true) => {}
        _ => return Err(fail("the rule allows a file outside the operation's folder".into())),
    }
    if !env.sandbox && !enabled() {
        return Err((RestoreStatus::Failed, Some(NOT_ENABLED.into())));
    }
    match read_rule(env, id) {
        Ok(Some(now)) => {
            return Err(match parse(&now) {
                Ok(n) if n == rule => (RestoreStatus::Restored, (status != ItemStatus::Removed).then(|| NOT_REMOVED.to_string())),
                _ => (RestoreStatus::Conflict, Some(FW_EXISTS.into())),
            });
        }
        Ok(None) => {}
        Err(e) => return Err((RestoreStatus::Failed, Some(e.to_string()))),
    }
    Ok(rule)
}

/// Restores one rule under its original id: `Restored` when the id already holds an equal rule, `Conflict` when it holds another, else a create (the
/// sandbox writes the value back, the real system asks WMI) that is read back and must equal the backup in normalized form.
pub fn restore(env: &Env, op: &Operation, target: &Target, backup: &Ident, status: ItemStatus) -> (RestoreStatus, Option<String>) {
    let rule = match check_restore(env, op, target, backup, status) {
        Ok(rule) => rule,
        Err(outcome) => return outcome,
    };
    let (Target::FirewallRule { id }, Ident::Rule { text }) = (target, backup) else { return (RestoreStatus::Failed, Some("backup does not match the target".into())) };
    let made = if env.sandbox {
        registry::open(&env.firewall_rules, winreg::enums::KEY_SET_VALUE).and_then(|k| registry::set_string(&k, id, text, false))
    } else {
        wmi::create(id, &rule)
    };
    if let Err(e) = made {
        return (RestoreStatus::Failed, Some(e.to_string()));
    }
    AFTER_CREATE.with(|h| {
        if let Some(f) = h.borrow().as_ref() {
            f(env);
        }
    });
    // The id was free and the create was create-only, so a rule now stored under it is ours: one that reads back differently is deleted again
    // (a broader rule than the one removed must never stay).
    // shortcut: an equal rule re-created under another id (the program was reinstalled) is not detected, so the old id is created too; a duplicate allow rule is harmless, upgrade: skip it when users report duplicates.
    match read_rule(env, id).map(|t| t.map(|t| parse(&t))) {
        Ok(Some(Ok(n))) if n == rule => (RestoreStatus::Restored, None),
        Ok(None) => (RestoreStatus::Failed, Some(FW_DIFFERS.into())),
        Ok(Some(_)) => {
            let gone = if env.sandbox { registry::delete_value(&env.firewall_rules, id) } else { wmi::delete(id) };
            (RestoreStatus::Failed, Some(match gone {
                Ok(()) => FW_DIFFERS.to_string(),
                Err(e) => format!("{FW_DIFFERS} and could not be deleted again: {e}"),
            }))
        }
        Err(e) => (RestoreStatus::Failed, Some(e.to_string())),
    }
}

/// How a parsed rule is created through WMI (`New-NetFirewallRule`'s own mapping): class properties and the operation options (the cdxml passes the
/// filters that way). `Err` names what the create cannot set; such a rule is never removable, because it could not be put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Create {
    pub props: Vec<(&'static str, Prop)>,
    pub options: Vec<(&'static str, Vec<String>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prop {
    Text(String),
    Num(i32),
}

// shortcut: the create sets the rule's own fields: one program, one protocol, local ports (several values and ranges, behind `PORT_LISTS`), at most one
// remote port without a range and a service; addresses, ICMP types and remote port lists are not removable (they could not be put back), upgrade: map them
// when the lab shows the create keeps ids and bodies (WMI has one `RemoteAddress` list for both address families, so `RA4` alone would come back as v4 and v6).
pub fn create_plan(rule: &Rule) -> Result<Create, String> {
    for f in ["la4", "la6", "ra4", "ra6", "icmp4", "icmp6"] {
        if !rule.all(f).is_empty() {
            return Err(f.to_ascii_uppercase());
        }
    }
    if rule.all("rport").len() > 1 || rule.all("rport").iter().any(|p| p.contains('-')) {
        return Err("RPORT".into());
    }
    let pick = |f: &str, table: &[(&str, i32)]| -> Result<i32, String> {
        let v = rule.one(f).ok_or_else(|| f.to_string())?;
        table.iter().find(|(k, _)| k.eq_ignore_ascii_case(v)).map(|(_, n)| *n).ok_or_else(|| f.to_string())
    };
    let profiles = rule.all("profile").iter().fold(0, |m, p| m | [("domain", 1), ("private", 2), ("public", 4)].iter().find(|(k, _)| k.eq_ignore_ascii_case(p)).map_or(0, |(_, n)| *n));
    let edge = match (rule.one("defer").map(str::to_ascii_lowercase).as_deref(), rule.one("edge").map(str::to_ascii_lowercase).as_deref()) {
        (Some("user"), _) => 2, // DeferToUser (measured against Get-NetFirewallRule: Defer=User reads back 2)
        (Some("app"), _) => 3,
        (_, Some("true")) => 1,
        _ => 0,
    };
    let mut props = vec![
        ("ElementName", Prop::Text(rule.one("name").ok_or("Name")?.to_string())),
        ("Direction", Prop::Num(pick("dir", &[("in", 1), ("out", 2)])?)),
        ("Action", Prop::Num(pick("action", &[("allow", 2), ("block", 4)])?)),
        ("Enabled", Prop::Num(if rule.one("active").is_some_and(|a| a.eq_ignore_ascii_case("false")) { 2 } else { 1 })),
        ("Profiles", Prop::Num(profiles)),
        ("EdgeTraversalPolicy", Prop::Num(edge)),
    ];
    if let Some(d) = rule.one("desc") {
        props.push(("Description", Prop::Text(d.to_string())));
    }
    if let Some(g) = rule.one("embedctxt") {
        props.push(("RuleGroup", Prop::Text(g.to_string())));
    }
    let mut options = vec![];
    for (name, field) in [("Program", "app"), ("Service", "svc"), ("Protocol", "protocol"), ("LocalPort", "lport"), ("RemotePort", "rport")] {
        let vals = rule.all(field);
        if vals.is_empty() {
            continue;
        }
        // WMI reports the protocol by name (measured: 6 reads back as TCP), so the create sends the name as the cmdlet does.
        let one = |v: &str| if field == "protocol" { match v { "6" => "TCP", "17" => "UDP", "1" => "ICMPv4", "58" => "ICMPv6", n => n }.to_string() } else { v.to_string() };
        options.push((name, if field == "lport" { vals.iter().map(|v| one(v)).collect() } else { vec![one(&vals[0])] }));
    }
    Ok(Create { props, options })
}

/// READ ONLY, real system only: the rule `id` as WMI reports it (`Ok(None)`: WMI has no such rule). For `real_system_firewall_mapping`.
pub fn wmi_get(env: &Env, id: &str) -> io::Result<Option<Create>> {
    if env.sandbox {
        return Err(io::Error::other("WMI is read only on the real system"));
    }
    wmi::get(id)
}

/// The real system's WMI calls (`root\StandardCimv2`, `MSFT_NetFirewallRule`, `PolicyStore = PersistentStore`), through the COM apartment of this
/// thread. Used only when `enabled()` (the lab guest, or `ENABLED`); the sandbox never reaches this code.
mod wmi {
    use super::{Create, PORTS_OFF, Prop, Rule, create_plan, ports_enabled, uses_port_lists};
    use crate::shortcuts::ComGuard;
    use std::io;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, CoTaskMemFree, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE};
    use windows::Win32::System::Variant::{InitVariantFromStringArray, VARIANT, VariantGetElementCount, VariantGetStringElem};
    use windows::Win32::System::Wmi::*;
    use windows::core::{BSTR, PCWSTR};

    fn err(e: windows::core::Error) -> io::Error {
        let kind = match e.code().0 as u32 {
            0x8004_1003 | 0x8007_0005 => io::ErrorKind::PermissionDenied, // WBEM_E_ACCESS_DENIED, E_ACCESSDENIED
            0x8004_1002 => io::ErrorKind::NotFound,                       // WBEM_E_NOT_FOUND
            _ => io::ErrorKind::Other,
        };
        // a WMI error can come with no text (the lab's first range-only create): then the code is all there is
        let text = e.message();
        io::Error::new(kind, if text.is_empty() { format!("WMI error 0x{:08X}", e.code().0 as u32) } else { text })
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// An option value as the cdxml passes it: `LocalPort` and `RemotePort` are `string[]` properties and always go as a string array (the lab's first
    /// run: a range alone as a plain BSTR failed to create, lists as arrays worked); every other option is one plain BSTR.
    pub(super) fn variant(vals: &[String], array: bool) -> io::Result<VARIANT> {
        if let ([one], false) = (vals, array) {
            return Ok(VARIANT::from(BSTR::from(one.as_str())));
        }
        let w: Vec<Vec<u16>> = vals.iter().map(|v| wide(v)).collect();
        let p: Vec<PCWSTR> = w.iter().map(|v| PCWSTR(v.as_ptr())).collect();
        // SAFETY: `p` points into `w`, which outlives the call; the array is copied into the VARIANT.
        unsafe { InitVariantFromStringArray(&p) }.map_err(err)
    }

    /// The strings of a VARIANT: a string array (`LocalPort` is `string[]`) or one BSTR. Nothing else is read.
    pub(super) fn strings(v: &VARIANT) -> Vec<String> {
        // SAFETY: propsys reads the VARIANT we own; each element is a CoTaskMem string we free.
        unsafe {
            (0..VariantGetElementCount(v))
                .filter_map(|i| {
                    let p = VariantGetStringElem(v, i).ok()?;
                    let s = p.to_string().ok();
                    CoTaskMemFree(Some(p.0 as *const _));
                    s
                })
                .collect()
        }
    }

    /// The connection with the context every call carries. `_com` is last: it is dropped after the interfaces.
    struct Conn {
        svc: IWbemServices,
        ctx: IWbemContext,
        _com: ComGuard,
    }

    fn connect(options: &[(&str, Vec<String>)]) -> io::Result<Conn> {
        let com = ComGuard::new();
        // SAFETY: COM calls on interfaces created here, on this thread's apartment; names are NUL-terminated and outlive the calls.
        unsafe {
            let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            let svc = loc.ConnectServer(&BSTR::from(r"ROOT\StandardCimv2"), &BSTR::new(), &BSTR::new(), &BSTR::new(), WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &BSTR::new(), None::<&IWbemContext>).map_err(err)?;
            CoSetProxyBlanket(&svc, 10 /* RPC_C_AUTHN_WINNT */, 0 /* RPC_C_AUTHZ_NONE */, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).map_err(err)?;
            let ctx: IWbemContext = CoCreateInstance(&WbemContext, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            let set = |name: &str, value: &[String]| ctx.SetValue(PCWSTR(wide(name).as_ptr()), 0, &variant(value, matches!(name, "LocalPort" | "RemotePort"))?).map_err(err);
            set("PolicyStore", &["PersistentStore".to_string()])?;
            for (n, v) in options {
                set(n, v)?;
            }
            Ok(Conn { svc, ctx, _com: com })
        }
    }

    /// The object path of a rule: the class keys of `MSFT_NetFirewallRule`, the id escaped as WMI wants it inside a quoted key.
    fn path(id: &str) -> String {
        let esc = format!("MSFT|FW|FirewallRule|{id}").replace('\\', "\\\\").replace('"', "\\\"");
        format!("MSFT_NetFirewallRule.CreationClassName=\"{esc}\",PolicyRuleName=\"\",SystemCreationClassName=\"\",SystemName=\"\"")
    }

    pub fn delete(id: &str) -> io::Result<()> {
        let c = connect(&[])?;
        // SAFETY: a plain call on the interface made above.
        unsafe { c.svc.DeleteInstance(&BSTR::from(path(id)), WBEM_GENERIC_FLAG_TYPE(0), &c.ctx, None) }.map_err(err)
    }

    /// `Get` of a property as text (any type is converted); missing or null is None.
    unsafe fn text(o: &IWbemClassObject, prop: &str) -> Option<String> {
        let mut v = VARIANT::default();
        // SAFETY: the caller guarantees `o` is a live object; the name is NUL-terminated.
        unsafe {
            o.Get(PCWSTR(wide(prop).as_ptr()), 0, &mut v, None, None).ok()?;
            BSTR::try_from(&v).ok().map(|b| b.to_string()).filter(|t| !t.is_empty())
        }
    }

    /// `Get` of a string-array property (`LocalPort`): its elements; a scalar is one element; missing or null is empty.
    unsafe fn texts(o: &IWbemClassObject, prop: &str) -> Vec<String> {
        let mut v = VARIANT::default();
        // SAFETY: the caller guarantees `o` is a live object; the name is NUL-terminated.
        unsafe {
            if o.Get(PCWSTR(wide(prop).as_ptr()), 0, &mut v, None, None).is_err() {
                return vec![];
            }
        }
        let got = strings(&v);
        if got.is_empty() { BSTR::try_from(&v).ok().map(|b| b.to_string()).filter(|t| !t.is_empty()).into_iter().collect() } else { got }
    }

    /// READ ONLY: the rule `id` as the create would have to set it, read back from WMI (its own properties and the first application and protocol-port
    /// filters). None when WMI has no such rule. Used by the ignored test `real_system_firewall_mapping` to prove the mapping without writing.
    pub fn get(id: &str) -> io::Result<Option<Create>> {
        let c = connect(&[])?;
        // SAFETY: COM calls on the interfaces made above.
        unsafe {
            let mut obj = None;
            match c.svc.GetObject(&BSTR::from(path(id)), WBEM_GENERIC_FLAG_TYPE(0), &c.ctx, Some(&mut obj), None) {
                Ok(()) => {}
                Err(e) if e.code().0 as u32 == 0x8004_1002 => return Ok(None),
                Err(e) => return Err(err(e)),
            }
            let Some(o) = obj else { return Ok(None) };
            let num = |o: &IWbemClassObject, n: &'static str| text(o, n).and_then(|t| t.parse::<i32>().ok()).map(|v| (n, Prop::Num(v)));
            let mut props: Vec<(&'static str, Prop)> = ["Direction", "Action", "Enabled", "Profiles", "EdgeTraversalPolicy"].iter().filter_map(|n| num(&o, n)).collect();
            props.insert(0, ("ElementName", Prop::Text(text(&o, "ElementName").unwrap_or_default())));
            for n in ["Description", "RuleGroup"] {
                if let Some(t) = text(&o, n) {
                    props.push((n, Prop::Text(t)));
                }
            }
            let mut options = vec![];
            let assoc = |class: &str| -> io::Result<Option<IWbemClassObject>> {
                let q = format!("ASSOCIATORS OF {{{}}} WHERE ResultClass = {class}", path(id));
                let flags = WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
                let en = c.svc.ExecQuery(&BSTR::from("WQL"), &BSTR::from(q), flags, &c.ctx).map_err(err)?;
                CoSetProxyBlanket(&en, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).map_err(err)?;
                let (mut objs, mut n) = ([None::<IWbemClassObject>], 0u32);
                let hr = en.Next(5000, &mut objs, &mut n);
                if hr.is_err() {
                    return Err(err(windows::core::Error::from(hr)));
                }
                Ok(objs[0].take().filter(|_| n > 0))
            };
            if let Some(f) = assoc("MSFT_NetApplicationFilter")?
                && let Some(t) = text(&f, "AppPath")
            {
                options.push(("Program", vec![t]));
            }
            if let Some(f) = assoc("MSFT_NetServiceFilter")?
                && let Some(t) = text(&f, "ServiceName")
            {
                options.push(("Service", vec![t]));
            }
            if let Some(f) = assoc("MSFT_NetProtocolPortFilter")? {
                if let Some(t) = text(&f, "Protocol").filter(|t| !t.eq_ignore_ascii_case("any")) {
                    options.push(("Protocol", vec![t]));
                }
                for (name, prop) in [("LocalPort", "LocalPort"), ("RemotePort", "RemotePort")] {
                    let ports: Vec<String> = texts(&f, prop).into_iter().filter(|t| !t.eq_ignore_ascii_case("any")).collect();
                    if !ports.is_empty() {
                        options.push((name, ports));
                    }
                }
            }
            Ok(Some(Create { props, options }))
        }
    }

    pub fn create(id: &str, rule: &Rule) -> io::Result<()> {
        if uses_port_lists(rule) && !ports_enabled() {
            return Err(io::Error::other(PORTS_OFF));
        }
        let Create { props, options } = create_plan(rule).map_err(|f| io::Error::other(format!("the rule uses {f}, which cannot be put back exactly")))?;
        let c = connect(&options)?;
        // SAFETY: COM calls on the interfaces made above; names are NUL-terminated and outlive the calls.
        unsafe {
            let mut class = None;
            c.svc.GetObject(&BSTR::from("MSFT_NetFirewallRule"), WBEM_GENERIC_FLAG_TYPE(0), &c.ctx, Some(&mut class), None).map_err(err)?;
            let inst = class.ok_or_else(|| io::Error::other("no class object"))?.SpawnInstance(0).map_err(err)?;
            let put = |name: &str, v: VARIANT| inst.Put(PCWSTR(wide(name).as_ptr()), 0, &v, 0).map_err(err);
            put("InstanceID", VARIANT::from(BSTR::from(id)))?;
            for (n, p) in props {
                put(n, match p {
                    Prop::Text(t) => VARIANT::from(BSTR::from(t)),
                    Prop::Num(n) => VARIANT::from(n),
                })?;
            }
            c.svc.PutInstance(&inst, WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_CREATE_ONLY.0), &c.ctx, None).map_err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TCP: &str = "v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|Profile=Public|App=C:\\Users\\me\\AppData\\Local\\Programs\\Termius\\Termius.exe|Name=termius.exe|Defer=User|";
    const UDP: &str = "v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=17|Profile=Public|App=C:\\Users\\me\\AppData\\Local\\Programs\\Termius\\Termius.exe|Name=termius.exe|Defer=User|";

    #[test]
    fn parse_table() {
        let t = parse(TCP).unwrap();
        assert_eq!((t.one("action"), t.one("protocol"), t.one("name"), t.one("defer")), (Some("Allow"), Some("6"), Some("termius.exe"), Some("User")));
        assert!(parse(UDP).is_ok());
        let two = parse("v2.10|Action=Allow|Active=TRUE|Dir=In|Profile=Public|Profile=Private|App=C:\\a.exe|Name=a|").unwrap();
        assert_eq!(two.all("profile"), ["Private", "Public"]);
        assert_eq!(parse("v2.10|Action=Allow|Active=TRUE|Dir=In|App=C:\\a.exe|Name=a|").unwrap().all("profile").len(), 0);
        assert_eq!(parse("v2.10|Action=Allow|LPort=RPC|App=C:\\a.exe|Name=a|").unwrap_err(), "LPort");
        assert_eq!(parse("v2.10|Action=Allow|LUOwn=S-1-5-21|App=C:\\a.exe|Name=a|").unwrap_err(), "LUOwn");
        assert_eq!(parse("v2.10|Action=Allow|Action=Block|App=C:\\a.exe|").unwrap_err(), "Action");
        assert_eq!(parse("v2.10|Action=Maybe|").unwrap_err(), "Action");
        assert_eq!(parse("Action=Allow|").unwrap_err(), "version");
        assert!(parse("v2.10|Action=Allow|LPort=80|LPort=443-444|RA4=10.0.0.0/255.0.0.0|RA4=LocalSubnet|ICMP4=8:*|EmbedCtxt=@x.dll,-1|Name=a|").is_ok());
        assert!(parse("v2.10|Action=Allow|App=|").is_err(), "an empty value");
    }

    #[test]
    fn create_plan_maps_the_query_user_rule() {
        let c = create_plan(&parse(TCP).unwrap()).unwrap();
        assert_eq!(
            c.props,
            [("ElementName", Prop::Text("termius.exe".into())), ("Direction", Prop::Num(1)), ("Action", Prop::Num(2)), ("Enabled", Prop::Num(1)), ("Profiles", Prop::Num(4)), ("EdgeTraversalPolicy", Prop::Num(2))]
        );
        assert_eq!(c.options, [("Program", vec!["C:\\Users\\me\\AppData\\Local\\Programs\\Termius\\Termius.exe".to_string()]), ("Protocol", vec!["TCP".to_string()])]);
        let two = create_plan(&parse("v2.10|Action=Block|Active=FALSE|Dir=Out|Profile=Domain|Profile=Private|LPort=80|App=C:\\a.exe|Name=a|Desc=d|").unwrap()).unwrap();
        assert!(two.props.contains(&("Profiles", Prop::Num(3))) && two.props.contains(&("Enabled", Prop::Num(2))) && two.props.contains(&("Description", Prop::Text("d".into()))));
        assert!(two.options.contains(&("LocalPort", vec!["80".to_string()])));
    }

    #[test]
    fn create_plan_refuses_what_it_cannot_set() {
        let p = |t: &str| create_plan(&parse(t).unwrap());
        assert!(p("v2.10|Action=Allow|Dir=In|LPort=80|LPort=443|Name=a|App=C:\\a.exe|").is_ok(), "several local ports are set (behind the gate)");
        assert_eq!(p("v2.10|Action=Allow|Dir=In|RPort=80|RPort=443|Name=a|App=C:\\a.exe|").unwrap_err(), "RPORT");
        assert_eq!(p("v2.10|Action=Allow|Dir=In|RPort=80-90|Name=a|App=C:\\a.exe|").unwrap_err(), "RPORT");
        assert_eq!(p("v2.10|Action=Allow|Dir=In|RA4=LocalSubnet|Name=a|App=C:\\a.exe|").unwrap_err(), "RA4");
        assert_eq!(p("v2.10|Action=Allow|Name=a|App=C:\\a.exe|").unwrap_err(), "dir");
        assert_eq!(p("v2.10|Action=Allow|Dir=In|App=C:\\a.exe|").unwrap_err(), "Name");
    }

    #[test]
    fn normalized_body_ignores_version_and_order() {
        let a = parse("v2.33|Action=Allow|Active=TRUE|Dir=In|Profile=Public|Profile=Private|App=C:\\a.exe|Name=a|").unwrap();
        let b = parse("v2.10|Name=a|App=C:\\a.exe|Profile=Private|Profile=Public|Dir=In|Active=TRUE|Action=Allow|").unwrap();
        assert_eq!(a, b);
        assert_ne!(a, parse("v2.10|Name=a|App=C:\\b.exe|Profile=Private|Profile=Public|Dir=In|Active=TRUE|Action=Allow|").unwrap());
    }

    const AIRHOST: &str = "v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|Profile=Public|LPort=7000|LPort=5000|LPort2_10=7200-17210|App=C:\\z\\airhost.exe|Name=airhost.exe|Defer=User|";

    #[test]
    fn ranges_fold_into_the_local_ports() {
        let a = parse(AIRHOST).unwrap();
        assert_eq!(a.all("lport"), ["5000", "7000", "7200-17210"]);
        assert!(a.all("lport2_10").is_empty());
        let b = parse("v2.10|Name=airhost.exe|LPort2_10=7200-17210|LPort=5000|LPort=7000|App=C:\\z\\airhost.exe|Defer=User|Profile=Public|Protocol=6|Dir=In|Active=TRUE|Action=Allow|").unwrap();
        assert_eq!(a, b, "the field a range was stored in does not matter");
        let c = parse("v2.10|Action=Allow|Active=TRUE|Dir=In|Protocol=6|Profile=Public|LPort=5000|LPort=7000|LPort=7200-17210|App=C:\\z\\airhost.exe|Name=airhost.exe|Defer=User|").unwrap();
        assert_eq!(a, c);
        let fewer = parse("v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|Profile=Public|LPort=7000|LPort=5000|App=C:\\z\\airhost.exe|Name=airhost.exe|Defer=User|").unwrap();
        assert_ne!(a, fewer);
    }

    #[test]
    fn ports_must_be_canonical() {
        let p = |f: &str| parse(&format!("v2.10|Action=Allow|Dir=In|{f}|Name=a|App=C:\\a.exe|"));
        for bad in ["LPort=0", "LPort=65536", "LPort=007", "LPort=9-3", "LPort=5-5", "LPort=80|LPort=80", "LPort=1-5|LPort2_10=1-5", "LPort=-5", "LPort=5-", "LPort=1-2-3", "LPort=+5", "LPort2_10=IPTLSIn", "RPort2_10=IPHTTPSOut", "RPort2_10=1-2", "LPort2_20=1", "LPort=RPC", "RPort=80|RPort=80"] {
            assert!(p(bad).is_err(), "{bad} must be refused");
        }
        for good in ["LPort=1", "LPort=65535", "LPort=1-65535", "LPort=80|LPort=443|LPort=8000-8010", "LPort=8888|LPort2_10=7200-17210", "LPort=1-9|LPort2_10=5-12", "LPort2_10=1000-2000", "RPort=443"] {
            assert!(p(good).is_ok(), "{good} must be accepted");
        }
    }

    #[test]
    fn size_limits_apply_before_parsing() {
        let long = format!("v2.10|Action=Allow|Dir=In|Name={}|App=C:\\a.exe|", "x".repeat(MAX_TEXT));
        assert_eq!(parse(&long).unwrap_err(), TOO_LONG);
        let ports = |n: usize| format!("v2.10|Action=Allow|Dir=In|{}Name=a|App=C:\\a.exe|", (1..=n).map(|i| format!("LPort={i}|")).collect::<String>());
        assert!(parse(&ports(MAX_PORTS)).is_ok());
        assert!(parse(&ports(MAX_PORTS + 1)).is_err());
    }

    #[test]
    fn create_plan_lists_the_local_ports() {
        let c = create_plan(&parse(AIRHOST).unwrap()).unwrap();
        assert!(c.options.contains(&("LocalPort", ["5000", "7000", "7200-17210"].map(String::from).to_vec())), "{:?}", c.options);
        let one = create_plan(&parse("v2.10|Action=Allow|Dir=In|LPort=80|Name=a|App=C:\\a.exe|").unwrap()).unwrap();
        assert!(one.options.contains(&("LocalPort", vec!["80".to_string()])));
        let range = create_plan(&parse("v2.10|Action=Allow|Dir=In|Protocol=17|LPort2_10=7300-7310|Name=a|App=C:\\a.exe|").unwrap()).unwrap();
        assert!(range.options.contains(&("LocalPort", vec!["7300-7310".to_string()])));
    }

    #[test]
    fn the_gate_names_lists_and_ranges_only() {
        let g = |t: &str| uses_port_lists(&parse(t).unwrap());
        assert!(!g("v2.10|Action=Allow|Dir=In|Name=a|App=C:\\a.exe|"));
        assert!(!g("v2.10|Action=Allow|Dir=In|LPort=80|Name=a|App=C:\\a.exe|"));
        assert!(!g("v2.10|Action=Allow|Dir=In|RPort=443|Name=a|App=C:\\a.exe|"));
        assert!(g("v2.10|Action=Allow|Dir=In|LPort=80|LPort=443|Name=a|App=C:\\a.exe|"));
        assert!(g("v2.10|Action=Allow|Dir=In|LPort2_10=7300-7310|Name=a|App=C:\\a.exe|"));
        assert!(g(AIRHOST));
    }

    #[test]
    fn a_string_array_variant_round_trips() {
        let _com = crate::shortcuts::ComGuard::new();
        let want = ["5000", "7000", "7200-17210"].map(String::from).to_vec();
        assert_eq!(wmi::strings(&wmi::variant(&want, true).unwrap()), want);
        let one = ["80".to_string()];
        assert_eq!(wmi::strings(&wmi::variant(&one, true).unwrap()), one, "a single port is still an array");
        assert_eq!(wmi::strings(&wmi::variant(&one, false).unwrap()), one);
    }
}
