//! Same-cohort check for docs/research.md, section 4. Never print registry contents or program identities.
use super::*;
use crate::{inventory, ops, paths, usage};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Source {
    Reference(RefKind),
    AppCompat,
}

fn programs(env: &Env) -> Vec<(String, PathBuf)> {
    inventory::list_programs(env, false).unwrap().into_iter().filter_map(|app| {
        let dir = app.install_location.filter(|p| is_local_abs(p) && !is_drive_root(p))?;
        Some((app.id, dir))
    }).collect()
}

fn complete(r: &References) {
    assert!(r.error.is_none() && r.unchecked.is_empty() && r.dropped == 0 && r.dropped_keys == 0, "incomplete reference read");
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct Input {
    source: Source,
    text: String,
    // Preserve the actual AppCompat decoder's answer. Squashing separators for a substring
    // comparison can otherwise turn a malformed name into something that looks local.
    compat: Option<PathBuf>,
}

// Collect the same four kinds of text the product parses, plus AppCompat value names. The
// collector's DefaultIcon reads belong to the orphan report, not this comparison.
fn inputs(env: &Env) -> Vec<Input> {
    let (all, failed, report) = collect_all(env);
    assert_eq!(failed, 0);
    complete(&report);
    let mut rows: Vec<_> = all.into_iter()
        .filter(|r| r.kind != RefKind::Handler || !r.place.ends_with(r"\DefaultIcon"))
        .map(|r| Input { source: Source::Reference(r.kind), text: squash(&r.text), compat: None }).collect();
    for root in &env.app_compat {
        let key = match registry::open(root, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => panic!("incomplete AppCompat read"),
        };
        let place = usage::place_of(env, root).expect("unknown AppCompat key");
        for value in key.enum_values() {
            let (name, _) = value.expect("AppCompat value read");
            rows.push(Input { source: Source::AppCompat, text: squash(&name), compat: usage::path_of(env, place, &name) });
        }
    }
    rows.sort_unstable();
    rows
}

type Kinds = BTreeSet<Source>;

fn count(stages: [&Kinds; 4], totals: &mut BTreeMap<Option<Source>, [usize; 4]>) {
    // Program counts, not path or record counts. A program can occur in more than one source.
    for (i, kinds) in stages.iter().enumerate() {
        totals.entry(None).or_default()[i] += usize::from(!kinds.is_empty());
        for &s in *kinds {
            totals.entry(Some(s)).or_default()[i] += 1;
        }
    }
}

#[test]
#[ignore = "read-only comparison of visible program folders, registry text and normal previews"]
fn real_reference_coverage() {
    let env = Env::system().unwrap();
    let apps = programs(&env);
    assert!(!apps.is_empty());
    let rows = inputs(&env);
    let mut totals = BTreeMap::new();
    let mut confirmed = 0;
    for (id, dir) in &apps {
        let needle = norm(dir);
        let matches: Kinds = rows.iter().filter(|r| r.text.contains(&needle)).map(|r| r.source).collect();
        let p = ops::preview(&env, id).unwrap_or_else(|_| panic!("program preview failed"));
        assert!(p.dry_run && p.packages_unread.is_none() && p.managers_unread.is_none());
        let mut anchored = Kinds::new();
        let mut parsed = Kinds::new();
        let mut retained = Kinds::new();
        if matches!(p.install_dir_status, DirStatus::Confirmed {}) && p.install_dir.as_ref().is_some_and(|p| norm(p) == needle) {
            confirmed += 1;
            anchored.clone_from(&matches);
            // Probe only a folder the product confirmed. The initial text pass never touches the paths it reads.
            let before = find(&env, dir, true);
            let after = p.references.as_ref().expect("confirmed folder has no report");
            complete(&before);
            complete(after);
            parsed.extend(before.found.iter().map(|r| Source::Reference(r.kind)));
            retained.extend(after.found.iter().map(|r| Source::Reference(r.kind)));
            // AppCompat is a trace. A path must be inside, then its file must also be gone for a preview row.
            if rows.iter().filter_map(|r| r.compat.as_ref()).any(|p| paths::is_inside(p, dir)) {
                parsed.insert(Source::AppCompat);
            }
            if p.candidates.iter().any(|c| c.group == Group::Traces && matches!(&c.target,
                Target::RegValue { key, name } if usage::place_of(&env, key).is_some_and(|place| {
                    matches!(place, usage::Place::Layers | usage::Place::CompatStore)
                        && usage::path_of(&env, place, name).is_some_and(|path| paths::is_inside(&path, dir))
                }))) {
                retained.insert(Source::AppCompat);
            }
            assert!(parsed.is_subset(&anchored) && retained.is_subset(&parsed), "changed inputs or incomparable matches");
        }
        count([&matches, &anchored, &parsed, &retained], &mut totals);
    }
    assert!(programs(&env) == apps && inputs(&env) == rows, "the programs or registry texts changed during the comparison");
    println!("{} registered local folders, {confirmed} confirmed at the same path", apps.len());
    println!("program counts: substring, confirmed, parsed, present in preview");
    for (source, values) in totals {
        let label = match source {
            None => "Any source".to_string(),
            Some(Source::AppCompat) => "AppCompat".to_string(),
            Some(Source::Reference(kind)) => format!("{kind:?}"),
        };
        println!("{label}: {values:?}");
    }
}

#[test]
fn one_program_can_contribute_to_several_sources_but_only_once_to_the_total() {
    let handler = Source::Reference(RefKind::Handler);
    let compat = Source::AppCompat;
    let both = Kinds::from([handler, compat, handler]);
    let one = Kinds::from([handler]);
    let empty = Kinds::new();
    let mut totals = BTreeMap::new();
    count([&both, &both, &both, &one], &mut totals);
    count([&one, &empty, &empty, &empty], &mut totals);
    assert_eq!(totals[&None], [2, 1, 1, 1]);
    assert_eq!(totals[&Some(handler)], [2, 1, 1, 1]);
    assert_eq!(totals[&Some(compat)], [1, 1, 1, 0]);
}
