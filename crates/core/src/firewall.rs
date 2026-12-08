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
// shortcut: real-system removal and restore are off, upgrade: flip this const in its own commit once a lab report that shows delete and create-with-id working is linked in docs/firewall.md.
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

// shortcut: only the local persistent store is read (the registry value), never Group Policy rules or the active store, and a rule Windows regenerates is not detected; upgrade: read the active store too if the lab or a user shows it.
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
    if let Err(f) = create_plan(rule) {
        return Some(blk(BlockCode::Unsupported, format!("the rule uses {f}, which cannot be put back exactly")));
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
    // shortcut: a created rule that reads back differently stays in the store and the item is a Conflict (the lab counts how often); upgrade: delete it and report Failed if that ever happens.
    match read_rule(env, id).map(|t| t.map(|t| parse(&t))) {
        Ok(Some(Ok(n))) if n == rule => (RestoreStatus::Restored, None),
        Ok(_) => (RestoreStatus::Conflict, Some(FW_DIFFERS.into())),
        Err(e) => (RestoreStatus::Failed, Some(e.to_string())),
    }
}

/// How a parsed rule is created through WMI (`New-NetFirewallRule`'s own mapping): class properties and the operation options (the cdxml passes the
/// filters that way). `Err` names what the create cannot set; such a rule is never removable, because it could not be put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Create {
    pub props: Vec<(&'static str, Prop)>,
    pub options: Vec<(&'static str, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prop {
    Text(String),
    Num(i32),
}

// shortcut: the create sets the rule's own fields, one program, one protocol, at most one local and one remote port and a service; rules with several
// ports, addresses or ICMP types are not removable (they could not be put back), upgrade: pass the arrays (SAFEARRAY option values) once the lab shows
// the single-valued create keeps ids and bodies.
pub fn create_plan(rule: &Rule) -> Result<Create, String> {
    for f in ["la4", "la6", "ra4", "ra6", "icmp4", "icmp6"] {
        if !rule.all(f).is_empty() {
            return Err(f.to_ascii_uppercase());
        }
    }
    for f in ["lport", "rport"] {
        if rule.all(f).len() > 1 {
            return Err(f.to_ascii_uppercase());
        }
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
        if let Some(v) = rule.all(field).first().map(String::as_str).or_else(|| rule.one(field)) {
            // WMI reports the protocol by name (measured: 6 reads back as TCP), so the create sends the name as the cmdlet does.
            let v = if field == "protocol" { match v { "6" => "TCP", "17" => "UDP", "1" => "ICMPv4", "58" => "ICMPv6", n => n } } else { v };
            options.push((name, v.to_string()));
        }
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
    use super::{Create, Prop, Rule, create_plan};
    use crate::shortcuts::ComGuard;
    use std::io;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::System::Wmi::*;
    use windows::core::{BSTR, PCWSTR};

    fn err(e: windows::core::Error) -> io::Error {
        let kind = match e.code().0 as u32 {
            0x8004_1003 | 0x8007_0005 => io::ErrorKind::PermissionDenied, // WBEM_E_ACCESS_DENIED, E_ACCESSDENIED
            0x8004_1002 => io::ErrorKind::NotFound,                       // WBEM_E_NOT_FOUND
            _ => io::ErrorKind::Other,
        };
        io::Error::new(kind, e.message())
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// The connection with the context every call carries. `_com` is last: it is dropped after the interfaces.
    struct Conn {
        svc: IWbemServices,
        ctx: IWbemContext,
        _com: ComGuard,
    }

    fn connect(options: &[(&str, String)]) -> io::Result<Conn> {
        let com = ComGuard::new();
        // SAFETY: COM calls on interfaces created here, on this thread's apartment; names are NUL-terminated and outlive the calls.
        unsafe {
            let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            let svc = loc.ConnectServer(&BSTR::from(r"ROOT\StandardCimv2"), &BSTR::new(), &BSTR::new(), &BSTR::new(), WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &BSTR::new(), None::<&IWbemContext>).map_err(err)?;
            CoSetProxyBlanket(&svc, 10 /* RPC_C_AUTHN_WINNT */, 0 /* RPC_C_AUTHZ_NONE */, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).map_err(err)?;
            let ctx: IWbemContext = CoCreateInstance(&WbemContext, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            let set = |name: &str, value: &str| ctx.SetValue(PCWSTR(wide(name).as_ptr()), 0, &VARIANT::from(BSTR::from(value))).map_err(err);
            set("PolicyStore", "PersistentStore")?;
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
                options.push(("Program", t));
            }
            if let Some(f) = assoc("MSFT_NetServiceFilter")?
                && let Some(t) = text(&f, "ServiceName")
            {
                options.push(("Service", t));
            }
            if let Some(f) = assoc("MSFT_NetProtocolPortFilter")? {
                for (name, prop) in [("Protocol", "Protocol"), ("LocalPort", "LocalPort"), ("RemotePort", "RemotePort")] {
                    if let Some(t) = text(&f, prop).filter(|t| !t.eq_ignore_ascii_case("any")) {
                        options.push((name, t));
                    }
                }
            }
            Ok(Some(Create { props, options }))
        }
    }

    pub fn create(id: &str, rule: &Rule) -> io::Result<()> {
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
        assert_eq!(c.options, [("Program", "C:\\Users\\me\\AppData\\Local\\Programs\\Termius\\Termius.exe".to_string()), ("Protocol", "TCP".into())]);
        let two = create_plan(&parse("v2.10|Action=Block|Active=FALSE|Dir=Out|Profile=Domain|Profile=Private|LPort=80|App=C:\\a.exe|Name=a|Desc=d|").unwrap()).unwrap();
        assert!(two.props.contains(&("Profiles", Prop::Num(3))) && two.props.contains(&("Enabled", Prop::Num(2))) && two.props.contains(&("Description", Prop::Text("d".into()))));
        assert!(two.options.contains(&("LocalPort", "80".into())));
    }

    #[test]
    fn create_plan_refuses_what_it_cannot_set() {
        let p = |t: &str| create_plan(&parse(t).unwrap());
        assert_eq!(p("v2.10|Action=Allow|Dir=In|LPort=80|LPort=443|Name=a|App=C:\\a.exe|").unwrap_err(), "LPORT");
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
}
