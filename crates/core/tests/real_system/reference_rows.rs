//! Independent, read-only checks for registry candidates under the reference roots.
//! A shared parent (notably Software\Classes) is never sufficient evidence for a candidate.
use std::path::Path;
use uni_core::env::Env;
use uni_core::model::*;
use uni_core::safety::{ext_base, handler_base, handler_shell, type_base};
use uni_core::{ops, paths, references, registry, safety, usage};
use winreg::enums::KEY_READ;

#[derive(Default)]
pub(super) struct Counts {
    pub shells: usize,
    pub blocked_shells: usize,
    pub types: usize,
    pub extensions: usize,
    pub mui: usize,
}

fn has_command(env: &Env, plan: &Plan, shell: &RegPath, dir: &Path) -> bool {
    plan.references.as_ref().is_some_and(|r| r.found.iter().any(|x| {
        x.kind == RefKind::Handler && x.missing && handler_shell(env, &x.key).is_some_and(|s| s.same(shell))
            && references::hits(&x.path, dir, true) && paths::look_link(&x.path) == paths::Look::Absent
    }))
}

// An extension is a second hop. Its default must name a whole ProgID offered in this plan.
// A protocol with the same spelling is not evidence.
fn linked_extension(env: &Env, plan: &Plan, key: &RegPath) -> bool {
    let Some(value) = registry::open(key, KEY_READ).ok().and_then(|k| registry::read_string(&k, "", false)) else { return false };
    plan.candidates.iter().any(|c| {
        let Target::RegKey { key: k } = &c.target else { return false };
        c.group == Group::Handlers && c.blocks.is_empty()
            && type_base(env, k).is_some_and(|(_, name)| name.eq_ignore_ascii_case(value.trim()))
            && registry::read_value(k, "URL Protocol").is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    })
}

pub(super) fn check(env: &Env, app: &InstalledApp, plan: &Plan) -> Result<Counts, &'static str> {
    if !plan.dry_run || plan.app_id != app.id {
        return Err("wrong program or non-preview plan");
    }
    let mut counts = Counts::default();
    let dir = match plan.install_dir_status {
        DirStatus::Confirmed {} => plan.install_dir.as_deref(),
        _ => app.package.as_ref().filter(|p| !p.dev_mode).and_then(|p| p.installed_path.as_deref()),
    };
    let protected = [&env.firewall_rules, &env.event_log].into_iter().chain(&env.firewall_policy).chain(&env.clsid);
    for c in &plan.candidates {
        let (key, name) = match &c.target {
            Target::RegKey { key } => (key, None),
            Target::RegValue { key, name } | Target::RegRevert { key, name, .. } => (key, Some(name.as_str())),
            _ => continue,
        };
        let under = |r: &RegPath| key.same(r) || key.below(r).is_some();
        if protected.clone().any(under) {
            return Err("a direct registry edit under a COM, firewall or event source root");
        }
        if !env.classes.iter().any(under) {
            continue;
        }
        let dir = dir.filter(|d| paths::is_local_abs(d) && !paths::is_drive_root(d)).ok_or("no reference folder")?;
        let blocked = !c.blocks.is_empty();
        let incomplete = plan.packages_unread.is_some() || plan.managers_unread.is_some();
        if c.selected != (!blocked && !incomplete) || c.tier != safety::tier(c.score, blocked) {
            return Err("reference row violates the block, selection or incomplete-read rule");
        }
        let has = |code| c.evidence.iter().any(|e| e.code == code);
        if !has(EvidenceCode::RefersToInstallDir) || !has(EvidenceCode::TargetMissing)
            || c.score != c.evidence.iter().map(|e| e.points).sum::<i32>() || c.id != ops::target_key(&c.target)
        {
            return Err("reference row lacks its path, missing-target evidence, score or identity");
        }
        if matches!(c.target, Target::RegRevert { .. }) || (!blocked && !matches!((name, &c.ident),
            (Some(_), Ident::Value { .. }) | (None, Ident::Key { .. })))
        {
            return Err("unexpected edit or missing backup identity");
        }
        match (c.group, name) {
            (Group::Traces, Some(n)) if key.same(&env.mui_cache) => {
                let p = usage::path_of(env, usage::Place::MuiCache, n).ok_or("malformed MuiCache name")?;
                if !paths::is_inside(&p, dir) || paths::look_link(&p) != paths::Look::Absent {
                    return Err("MuiCache entry is not for a missing program file");
                }
                counts.mui += 1;
            }
            (Group::Handlers, None) if handler_base(env, key).is_some() => {
                if !has_command(env, plan, key, dir) || (!blocked && references::shell_problem(env, key, dir).is_some()) {
                    return Err("handler shell has no matching missing command or failed its recheck");
                }
                counts.shells += 1;
                counts.blocked_shells += usize::from(blocked);
            }
            (Group::Handlers, None) if type_base(env, key).is_some() => {
                if blocked || !has_command(env, plan, &key.child("shell"), dir) || references::type_problem(env, key, dir).is_some() {
                    return Err("whole type has no matching missing command or failed its recheck");
                }
                counts.types += 1;
            }
            (Group::Handlers, None | Some("")) if ext_base(env, key).is_some() => {
                if !linked_extension(env, plan, key) || references::ext_problem(env, key, name.is_none(), dir).is_some() {
                    return Err("extension is not tied to an eligible whole ProgID");
                }
                counts.extensions += 1;
            }
            _ => return Err("unknown registry candidate under a reference root"),
        }
    }
    Ok(counts)
}

#[test]
fn classes_overlap_is_not_a_blanket_exception() {
    use crate::common::Fixture;
    use winreg::enums::KEY_ALL_ACCESS;
    let mut f = Fixture::new();
    let env = &mut f.env;
    let root = env.classes[0].clone();
    // In the default fixture MuiCache is separate. Make the real nesting explicit for this test.
    env.mui_cache = root.child(r"Local Settings\Software\Microsoft\Windows\Shell\MuiCache");
    let missing = uni_core::sandbox::notes_dir(env).join("No longer here.exe");
    let write = |path: &RegPath, name: &str, data: &str| {
        registry::set_string(&registry::create(path, KEY_ALL_ACCESS).unwrap(), name, data, false).unwrap();
    };
    write(&env.mui_cache, &format!("{}.FriendlyAppName", missing.display()), "Notes");
    let id = "HKCU64:SandboxNotes";
    let app = uni_core::inventory::find_app(env, id).unwrap();
    let plan = ops::preview(env, id).unwrap();
    assert_eq!(check(env, &app, &plan).unwrap().mui, 1);
    let at = plan.candidates.iter().position(|c| matches!(&c.target, Target::RegValue { key, .. } if key.same(&env.mui_cache))).unwrap();
    let Target::RegValue { name, .. } = &plan.candidates[at].target else { unreachable!() };
    let invalid = |bad: Target| {
        let mut p = plan.clone();
        p.candidates[at].id = ops::target_key(&bad);
        p.candidates[at].target = bad;
        assert!(check(env, &app, &p).is_err());
    };
    for key in [root.child("Foreign"), env.mui_cache.child("Subkey"), env.clsid[0].child("Class"), env.event_log.clone(), env.firewall_rules.clone(), env.firewall_policy[0].clone()] {
        invalid(Target::RegValue { key, name: name.clone() });
    }
    for value in ["LangID", r"C:\Unrelated\gone.exe.ApplicationCompany"] {
        invalid(Target::RegValue { key: env.mui_cache.clone(), name: value.into() });
    }
    let mut bad = plan.clone();
    bad.candidates[at].evidence.clear();
    assert!(check(env, &app, &bad).is_err());
    let mut incomplete = plan.clone();
    incomplete.packages_unread = Some("fixture".into());
    assert!(check(env, &app, &incomplete).is_err());
    for c in &mut incomplete.candidates {
        c.selected = false;
    }
    assert!(check(env, &app, &incomplete).is_ok());
    std::fs::write(missing, b"back").unwrap();
    assert!(check(env, &app, &plan).is_err());
}

#[test]
fn missing_commands_and_extensions_require_their_own_evidence() {
    use crate::common::Fixture;
    use winreg::enums::KEY_ALL_ACCESS;
    let f = Fixture::new();
    let env = &f.env;
    let root = &env.classes[0];
    let write = |rel: &str, name: &str, data: &str| {
        registry::set_string(&registry::create(&root.child(rel), KEY_ALL_ACCESS).unwrap(), name, data, false).unwrap();
    };
    let dir = uni_core::sandbox::notes_dir(env);
    let command = format!(r#""{}" "%1""#, dir.join("gone.exe").display());
    write("Sample.Local", "", "Fixture");
    write(r"Sample.Local\shell\open\command", "", &command);
    write(".samplelocal", "", "Sample.Local");
    write(".samplesecond", "", "Sample.Local");
    write(".samplesecond", "Content Type", "text/plain");
    write(r"Applications\gone.exe\shell\open\command", "", &command);
    write(r"Applications\mixed.exe\shell\open\command", "", &command);
    write(r"Applications\mixed.exe\shell\print\command", "", r#""C:\Windows\System32\notepad.exe" /p "%1""#);
    let id = "HKCU64:SandboxNotes";
    let app = uni_core::inventory::find_app(env, id).unwrap();
    let plan = ops::preview(env, id).unwrap();
    let counts = check(env, &app, &plan).unwrap();
    assert_eq!((counts.types, counts.extensions, counts.shells, counts.blocked_shells), (1, 2, 2, 1));
    let mut selected = plan.clone();
    selected.candidates.iter_mut().find(|c| c.group == Group::Handlers && !c.blocks.is_empty()).unwrap().selected = true;
    assert!(check(env, &app, &selected).is_err());
    let mut bad = plan.clone();
    bad.references.as_mut().unwrap().found.clear();
    assert!(check(env, &app, &bad).is_err());
    let mut unlinked = plan.clone();
    unlinked.candidates.retain(|c| !matches!(&c.target, Target::RegKey { key } if key.same(&root.child("Sample.Local"))));
    assert!(check(env, &app, &unlinked).is_err());
    write(".samplelocal", "", "Some.Other.Type");
    assert!(check(env, &app, &plan).is_err());
}
