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
