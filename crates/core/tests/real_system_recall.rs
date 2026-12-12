#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Read-only checks of the registry recall items against the real machine (docs/protocols.md, docs/usage-traces.md, docs/safety.md). Run with:
//! `cargo test -p uni-core --test real_system_recall -- --ignored --nocapture`
//! Nothing is written: `preview` is a dry run and the places are only enumerated.
use std::collections::BTreeMap;
use uni_core::env::Env;
use uni_core::inventory::list_apps;
use uni_core::model::*;
use uni_core::safety::MS_PRODUCTS;
use uni_core::usage::{self, Place};
use uni_core::{ops, registry};
use winreg::enums::KEY_READ;

fn places(env: &Env) -> Vec<(RegPath, Place)> {
    let mut v: Vec<(RegPath, Place)> = env.app_compat.iter().filter_map(|r| usage::place_of(env, r).map(|p| (r.clone(), p))).collect();
    v.push((env.mui_cache.clone(), Place::MuiCache));
    if let Ok(ua) = registry::open(&env.user_assist, KEY_READ) {
        for g in ua.enum_keys().flatten() {
            let k = env.user_assist.child(&g).child("Count");
            if let Some(p) = usage::place_of(env, &k) {
                v.push((k, p));
            }
        }
    }
    v
}

/// Per place: values, values that decode to a path, and paths whose file is gone.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_usage_traces() {
    let env = Env::system().unwrap();
    for (key, place) in places(&env) {
        let Ok(k) = registry::open(&key, KEY_READ) else { continue };
        let (mut all, mut decoded, mut gone) = (0, 0, 0);
        for (name, _) in k.enum_values().flatten() {
            all += 1;
            if let Some(p) = usage::path_of(&env, place, &name) {
                decoded += 1;
                gone += usize::from(matches!(std::fs::symlink_metadata(&p), Err(e) if e.kind() == std::io::ErrorKind::NotFound));
            }
        }
        println!("{:?} {}: {all} values, {decoded} decode to a path, {gone} of them gone", place, key.display());
    }
}

/// Every Microsoft-published program: the Microsoft keys the dry run offers (only allow-list names may appear), and the state of each allow-list key.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_microsoft_keys() {
    let env = Env::system().unwrap();
    for e in MS_PRODUCTS {
        let present: Vec<String> = env.software_roots.iter().map(|r| r.child("Microsoft").child(e.key)).filter(registry::exists).map(|k| k.display()).collect();
        println!("{}: keys {:?}", e.key, present);
    }
    let mut n = 0;
    for a in list_apps(&env, true).unwrap() {
        if !a.publisher.as_deref().is_some_and(|p| p.to_lowercase().starts_with("microsoft")) {
            continue;
        }
        n += 1;
        let Ok(plan) = ops::preview(&env, &a.id) else { continue };
        for c in &plan.candidates {
            if let Target::RegKey { key } = &c.target
                && env.software_roots.iter().any(|r| key.below(r).is_some_and(|p| p.len() == 2 && p[0] == "microsoft"))
            {
                println!("{}: offers {} ({:?}, blocks {:?})", a.display_name, key.display(), c.tier, c.blocks.iter().map(|b| b.code).collect::<Vec<_>>());
                let name = key.path.rsplit('\\').next().unwrap_or("");
                assert!(MS_PRODUCTS.iter().any(|p| p.key.eq_ignore_ascii_case(name)), "a Microsoft key outside the allow list is offered: {}", key.display());
            }
        }
    }
    println!("{n} Microsoft-published programs read");
}

/// The handler candidates the dry run offers for every listed program, by kind of key.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_type_keys() {
    let env = Env::system().unwrap();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for a in list_apps(&env, true).unwrap() {
        let Ok(plan) = ops::preview(&env, &a.id) else { continue };
        for c in plan.candidates.iter().filter(|c| c.group == Group::Handlers) {
            let kind = match &c.target {
                Target::RegKey { key } if uni_core::safety::handler_base(&env, key).is_some() => "shell",
                Target::RegKey { key } if uni_core::safety::type_base(&env, key).is_some() => "protocol or ProgID key",
                Target::RegKey { key } if uni_core::safety::ext_base(&env, key).is_some() => "extension key",
                Target::RegValue { .. } => "extension default value",
                _ => "other",
            };
            *kinds.entry(kind.to_string()).or_default() += 1;
            println!("{}: {kind} {:?}", a.display_name, c.id);
        }
    }
    println!("offered by kind: {kinds:?}");
}

/// READ ONLY (docs/firewall.md): for every non-Windows rule of the real store that parses and that the create could set (the local port lists and ranges
/// included), the rule as WMI reports it must equal what `create_plan` would send. Proves the field mapping without writing a rule. Counts are printed;
/// a difference is listed, and so is every rule with a program that the port or size rules refuse (to see what the canonical-port rule newly costs).
#[test]
#[ignore = "reads the real firewall store and WMI"]
fn real_system_firewall_mapping() {
    use uni_core::firewall::{create_plan, parse, wmi_get};
    let env = Env::system().unwrap();
    let k = registry::open(&env.firewall_rules, KEY_READ).unwrap();
    let (mut total, mut unparsed, mut unsettable, mut equal, mut differ, mut missing, mut lists) = (0, 0, 0, 0, 0, 0, 0);
    for (id, v) in k.enum_values().flatten() {
        total += 1;
        let Some(text) = registry::val_text(&RegVal { name: id.clone(), kind: v.vtype as u32, data: v.bytes.to_vec() }) else { continue };
        let Ok(rule) = parse(&text) else {
            unparsed += 1;
            if let Err(f) = parse(&text) {
                let own = text.contains("|App=") && !text.contains("Name=@") && !text.contains("EmbedCtxt=@");
                if own && (matches!(f.as_str(), "LPort" | "RPort" | "LPort2_10" | "RPort2_10") || f == uni_core::firewall::TOO_LONG) {
                    println!("REFUSED by the port or size rules ({f}) {id}: {text}");
                }
            }
            continue;
        };
        if rule.one("name").is_some_and(|n| n.starts_with('@')) {
            continue; // Windows' own rules: WMI shows their localized texts, they are never removable
        }
        if rule.one("app").is_some_and(|a| a.to_ascii_lowercase().starts_with(r"c:\windows\")) {
            continue; // WMI reports `%SystemRoot%` for these; never removable (ProtectedPath)
        }
        let Ok(want) = create_plan(&rule) else {
            unsettable += 1;
            continue;
        };
        lists += usize::from(rule.all("lport").len() > 1 || rule.all("lport").iter().any(|p| p.contains('-')));
        match wmi_get(&env, &id) {
            Ok(Some(mut got)) => {
                let mut want = want;
                want.props.sort_by_key(|p| p.0);
                got.props.sort_by_key(|p| p.0);
                for o in want.options.iter_mut().chain(got.options.iter_mut()) {
                    o.1.sort();
                }
                want.options.sort();
                got.options.sort();
                if want == got {
                    equal += 1;
                } else {
                    differ += 1;
                    println!("DIFFERS {id}\n  rule: {text}\n  want: {want:?}\n  got:  {got:?}");
                }
            }
            Ok(None) => missing += 1,
            Err(e) => panic!("WMI read failed: {e}"),
        }
    }
    println!("{total} rules: {unparsed} not parsed, {unsettable} not settable by the create; non-Windows rules checked: {equal} equal ({lists} with several local ports or a range), {differ} different, {missing} not in WMI");
}
