//! Firewall rules as leftovers (docs/firewall.md): one rule of the local store, by its id (the registry value name = the WMI `InstanceID`), removed when
//! it allows a file of the program that is gone, put back with the same id. The unit never is "every rule named X": 63 of 88 names were shared.
//! This file holds the pure rule parser, the judgement (`evaluate`, scan and apply alike), the sandbox stand-in (the store is a test key) and the real
//! system's WMI calls (`wmi`, off until the lab shows delete and create-with-id work: `ENABLED`).
use crate::env::Env;
use crate::model::*;
use crate::ops::NOT_REMOVED;
use crate::references::{hits, user_dependent_block, windows_component};
use crate::registry;
use crate::scan::{Ctx, Eval};
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use winreg::enums::{KEY_READ, RegType};

/// The switch of real-system removal and restore. Off until the lab (`registry-trail` and `nsis-machine-svc`, docs/firewall.md) shows that a WMI delete
/// removes exactly one rule and a WMI create keeps its id; then it is flipped in its own commit with the lab report linked.
pub const ENABLED: bool = false;
/// Set by the lab driver inside Windows Sandbox only (its guest check), so the lab can test the real path before `ENABLED` flips.
static GUEST: AtomicBool = AtomicBool::new(false);

/// The lab driver calls this after its guest check (token user `WDAGUtilityAccount` plus `UNIINSTALLER_LAB`); nothing else may.
pub fn allow_in_guest() {
    GUEST.store(true, Ordering::SeqCst);
}

fn enabled() -> bool {
    ENABLED || GUEST.load(Ordering::SeqCst)
}

pub const FW_EXISTS: &str = "a firewall rule with this id exists with other contents now; left untouched";
pub const FW_DIFFERS: &str = "the firewall stored the rule differently";
const NOT_ENABLED: &str = "removing firewall rules is not enabled yet";

/// A rule string normalized: the version prefix and the field order are gone, repeated fields are sorted. Equal rules have equal `Rule`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    fields: BTreeMap<String, Vec<String>>,
}

/// Fields that may repeat in a rule string.
const MULTI: &[&str] = &["profile", "lport", "rport", "la4", "la6", "ra4", "ra6", "icmp4", "icmp6"];
const SINGLE: &[&str] = &["action", "active", "dir", "protocol", "app", "name", "desc", "svc", "embedctxt", "edge", "defer"];

impl Rule {
    pub fn one(&self, field: &str) -> Option<&str> {
        self.fields.get(field).and_then(|v| v.first()).map(String::as_str)
    }

    pub fn all(&self, field: &str) -> &[String] {
        self.fields.get(field).map_or(&[], Vec::as_slice)
    }
}

fn valid_value(field: &str, v: &str) -> bool {
    let port = |p: &str| p.split('-').count() <= 2 && p.split('-').all(|n| !n.is_empty() && n.len() <= 5 && n.bytes().all(|b| b.is_ascii_digit()));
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
        "lport" | "rport" => port(v),
        "la4" | "la6" | "ra4" | "ra6" => addr(v),
        "icmp4" | "icmp6" => !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit() || matches!(b, b':' | b'*' | b',')),
        _ => !v.is_empty(), // app, name, desc, svc, embedctxt: free text, never empty
    }
}

/// Parses a rule string (`v2.31|Action=Allow|Active=TRUE|Dir=In|...|`). Any field or value outside the whitelist is `Err(<field>)`: such a rule cannot
/// be put back exactly (`LUOwn`, `RMauth`, `LPort=RPC`, ...), so it is never removable.
pub fn parse(text: &str) -> Result<Rule, String> {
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
    for (k, v) in &mut fields {
        if MULTI.contains(&k.as_str()) {
            v.sort_by_key(|x| x.to_ascii_lowercase());
        }
    }
    Ok(Rule { fields })
}

fn blk(code: BlockCode, detail: impl Into<String>) -> Block {
    Block { code, detail: detail.into() }
}

fn read_rule(env: &Env, id: &str) -> io::Result<Option<String>> {
    let k = registry::open(&env.firewall_rules, KEY_READ)?;
    match k.get_raw_value(id) {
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
        Err(e) => return fail(vec![blk(BlockCode::Unverifiable, format!("cannot read the rule: {e}"))]),
    };
    let ident = Ident::Rule { text: text.clone() };
    let done = |blocks: Vec<Block>| Eval { blocks, ident: ident.clone(), size: 0, user_data: false };
    let rule = match parse(&text) {
        Ok(r) => r,
        Err(f) => return done(vec![blk(BlockCode::Unsupported, format!("the rule uses {}, which cannot be put back exactly", crate::references::clean(&f)))]),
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
        Ok(_) => done(vec![blk(BlockCode::AppStillInstalled, format!("{} is still there", app.display()))]),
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

/// Restores one rule under its original id: `Restored` when the id already holds an equal rule, `Conflict` when it holds another, else a create (the
/// sandbox writes the value back, the real system asks WMI) that is read back and must equal the backup in normalized form.
pub fn restore(env: &Env, op: &Operation, target: &Target, backup: &Ident, status: ItemStatus) -> (RestoreStatus, Option<String>) {
    let (Target::FirewallRule { id }, Ident::Rule { text }) = (target, backup) else { return (RestoreStatus::Failed, Some("backup does not match the target".into())) };
    let fail = |why: String| (RestoreStatus::Failed, Some(format!("blocked: {why}")));
    // A manifest is user-writable: the backup is judged again, as `restore_system` does for services.
    let rule = match parse(text) {
        Ok(r) => r,
        Err(f) => return fail(format!("the rule uses {f}")),
    };
    if let Some(b) = static_problem(env, &rule) {
        return fail(b.detail);
    }
    let dir = match op.plan.as_ref().map(|p| (&p.install_dir_status, &p.install_dir)) {
        Some((DirStatus::Confirmed {}, Some(d))) => d.clone(),
        _ => return fail("the operation has no confirmed program folder".into()),
    };
    match app_of(&rule) {
        Ok(Some(app)) if hits(&app, &dir, true) => {}
        _ => return fail("the rule allows a file outside the operation's folder".into()),
    }
    if !env.sandbox && !enabled() {
        return (RestoreStatus::Failed, Some(NOT_ENABLED.into()));
    }
    match read_rule(env, id) {
        Ok(Some(now)) => {
            return match parse(&now) {
                Ok(n) if n == rule => (RestoreStatus::Restored, (status != ItemStatus::Removed).then(|| NOT_REMOVED.to_string())),
                _ => (RestoreStatus::Conflict, Some(FW_EXISTS.into())),
            };
        }
        Ok(None) => {}
        Err(e) => return (RestoreStatus::Failed, Some(e.to_string())),
    }
    let made = if env.sandbox {
        registry::open(&env.firewall_rules, winreg::enums::KEY_SET_VALUE).and_then(|k| registry::set_string(&k, id, text, false))
    } else {
        wmi::create(id, &rule)
    };
    if let Err(e) = made {
        return (RestoreStatus::Failed, Some(e.to_string()));
    }
    match read_rule(env, id).map(|t| t.map(|t| parse(&t))) {
        Ok(Some(Ok(n))) if n == rule => (RestoreStatus::Restored, None),
        Ok(_) => (RestoreStatus::Conflict, Some(FW_DIFFERS.into())),
        Err(e) => (RestoreStatus::Failed, Some(e.to_string())),
    }
}

/// The real system's WMI calls (`root\StandardCimv2`, `MSFT_NetFirewallRule`, `PolicyStore = PersistentStore`). Filled in by docs/firewall.md slice 6.
mod wmi {
    use super::Rule;
    use std::io;

    pub fn delete(_id: &str) -> io::Result<()> {
        Err(io::Error::other("WMI is not wired yet"))
    }

    pub fn create(_id: &str, _rule: &Rule) -> io::Result<()> {
        Err(io::Error::other("WMI is not wired yet"))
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
    fn normalized_body_ignores_version_and_order() {
        let a = parse("v2.33|Action=Allow|Active=TRUE|Dir=In|Profile=Public|Profile=Private|App=C:\\a.exe|Name=a|").unwrap();
        let b = parse("v2.10|Name=a|App=C:\\a.exe|Profile=Private|Profile=Public|Dir=In|Active=TRUE|Action=Allow|").unwrap();
        assert_eq!(a, b);
        assert_ne!(a, parse("v2.10|Name=a|App=C:\\b.exe|Profile=Private|Profile=Public|Dir=In|Active=TRUE|Action=Allow|").unwrap());
    }
}
