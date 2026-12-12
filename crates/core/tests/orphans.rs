#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Leftovers with no program (docs/orphans.md): report only. `sandbox::seed_orphans` makes one folder per rule; the search must put each where the rules
//! say, and write nothing.
mod common;
use common::{Fixture, snapshot};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use uni_core::model::{Hive, RegPath, View};
use uni_core::orphans::{self, ExclReason, Orphan, OrphanGroup, OrphanReport, RootKind};
use uni_core::sandbox::{orphan_root, seed_orphans};

fn seeded() -> Fixture {
    let f = Fixture::new();
    seed_orphans(&f.env).unwrap();
    f
}

fn find(f: &Fixture) -> OrphanReport {
    orphans::find(&f.env, 30, &AtomicBool::new(false))
}

enum Want {
    Group(OrphanGroup),
    Excluded(ExclReason),
}
use ExclReason::*;
use Want::*;

fn named(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

fn verdict(r: &OrphanReport, root: RootKind, name: &str) -> Option<Want> {
    if let Some(o) = r.found.iter().find(|o| o.root == root && named(&o.path) == name) {
        return Some(Group(o.group));
    }
    r.excluded.iter().find(|x| x.root == root && named(&x.path) == name).map(|x| Excluded(x.reason))
}

fn found<'a>(r: &'a OrphanReport, root: RootKind, name: &str) -> &'a Orphan {
    r.found.iter().find(|o| o.root == root && named(&o.path) == name).unwrap_or_else(|| panic!("{name} is not in the report"))
}

#[test]
fn every_rule_puts_its_folder_where_it_belongs() {
    let f = seeded();
    let r = find(&f);
    assert!(r.complete, "every place of the sandbox can be read: {:?}", r.incomplete);
    assert_eq!(r.error, None);
    use OrphanGroup as G;
    use RootKind::*;
    let table: Vec<(RootKind, &str, Want)> = vec![
        (ProgramFiles, "Plain Orphan", Group(G::None)),
        (ProgramFiles, "Portable Thing", Group(G::Binaries)),
        (ProgramFiles, "Empty Folder", Group(G::Empty)),
        (ProgramFiles, "Dead Ref Run", Group(G::None)),
        (ProgramFiles, "{3F2504E0-4F89-41D3-9A0C-0305E82C3302}", Group(G::None)),
        (ProgramFiles, "Live Ref Run", Excluded(Referenced)),
        (ProgramFiles, "Service Ref", Excluded(Referenced)),
        (ProgramFiles, "Task Ref", Excluded(Referenced)),
        (ProgramFiles, "Link Ref", Excluded(Referenced)),
        (ProgramFiles, "Handler Ref", Excluded(Referenced)),
        (ProgramFiles, "Icon Ref", Excluded(Referenced)),
        (ProgramFiles, "Vendor Ref", Excluded(Referenced)),
        (ProgramFiles, "Env Ref", Excluded(Referenced)),
        (ProgramFiles, "Owned App", Excluded(Owned)),
        (ProgramFiles, "Suite", Excluded(Owned)),
        (ProgramFiles, "Installed Only", Excluded(Installed)),
        (ProgramFiles, "{3F2504E0-4F89-41D3-9A0C-0305E82C3301}", Excluded(Installed)),
        (ProgramFiles, "Ran Exists", Excluded(RanExists)),
        (ProgramFiles, "Windows NT", Excluded(Known)),
        (ProgramFiles, "Common Files", Excluded(Protected)),
        (ProgramFiles, "Junction Folder", Excluded(Link)),
        (ProgramFiles, "Fresh Folder", Excluded(Recent)),
        (ProgramFilesX86, "Old Tool", Group(G::None)),
        (ProgramData, "Shared Data", Group(G::None)),
        (Roaming, "Stray Cache Folder", Group(G::None)),
        (Roaming, "Gone App", Group(G::Gone)),
        (Roaming, "Moved App", Group(G::Hint)),
        (Roaming, "Orphan Owned App Cache", Group(G::Hint)),
        (Roaming, "Alias Ref", Excluded(Referenced)),
        (Local, "Game Saves", Group(G::None)),
        (LocalLow, "Game Studio", Group(G::None)),
        (LocalPrograms, "Portable Local", Group(G::Binaries)),
    ];
    for (root, name, want) in table {
        let got = verdict(&r, root, name);
        match (&got, &want) {
            (Some(Group(a)), Group(b)) if a == b => {}
            (Some(Excluded(a)), Excluded(b)) if a == b => {}
            _ => {
                let d = |w: &Option<Want>| match w {
                    Some(Group(g)) => format!("group {g:?}"),
                    Some(Excluded(e)) => format!("excluded {e:?}"),
                    None => "nothing".to_string(),
                };
                let wanted = Some(match want {
                    Group(g) => Group(g),
                    Excluded(e) => Excluded(e),
                });
                let detail = r.excluded.iter().find(|x| named(&x.path) == name).map(|x| x.detail.clone()).unwrap_or_default();
                panic!("{root:?} {name}: wanted {}, got {} ({detail})", d(&wanted), d(&got));
            }
        }
    }
    // the facts on the rows
    assert!(found(&r, ProgramData, "Shared Data").shared, "other users have profiles, so a machine-wide folder is shared");
    assert!(!found(&r, Roaming, "Stray Cache Folder").shared);
    assert!(found(&r, Local, "Game Saves").saves, "a child named Saved");
    assert!(found(&r, LocalLow, "Game Studio").saves, "LocalLow holds saves");
    assert!(!found(&r, ProgramFiles, "Plain Orphan").saves);
    let gone = found(&r, Roaming, "Gone App");
    assert_eq!(gone.ran_gone.len(), 1);
    assert!(gone.ran_gone[0].to_lowercase().ends_with(r"gone app\gone.exe"), "{:?}", gone.ran_gone);
    assert!(found(&r, Roaming, "Moved App").ran_note.as_deref().is_some_and(|n| n.to_lowercase().contains("elsewhere")));
    let hinted = found(&r, Roaming, "Orphan Owned App Cache");
    assert!(hinted.weak_hint && hinted.hint.as_deref() == Some("Orphan Owned App"), "{hinted:?}");
    assert_eq!(found(&r, ProgramFiles, "Portable Thing").exes, 1);
    assert_eq!(found(&r, ProgramFiles, "Plain Orphan").files, 1);
    // a name that is not Unicode is counted, not listed
    assert_eq!(r.unchecked.iter().find(|u| u.kind == "badName").map(|u| u.count), Some(1), "{:?}", r.unchecked);
    // every first-level folder is either in the report or excluded (nothing is lost)
    let listed: u32 = r.found.len() as u32 + r.excluded_counts.iter().map(|c| c.count).sum::<u32>();
    assert!(listed >= 40, "{listed}");
    assert_eq!(r.excluded_counts.iter().map(|c| c.count).sum::<u32>(), r.excluded.len() as u32 + r.excluded_more);
    assert!(r.roots.iter().any(|x| x.kind == LocalPrograms) && r.roots.len() == 7, "{:?}", r.roots);
    assert!(r.other_profiles >= 2);
}

#[test]
fn a_process_that_runs_from_the_folder_excludes_it() {
    let f = seeded();
    let dir = orphan_root(&f.env, "ProgramFiles").join("Running App");
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("runner.exe");
    std::fs::copy(std::env::var_os("ComSpec").unwrap(), &exe).unwrap();
    uni_core::sandbox::age_tree(&dir, 200).unwrap();
    // `pause` waits for a line on a pipe nobody writes to
    let mut child = std::process::Command::new(&exe).args(["/c", "pause"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
    let r = find(&f);
    let _ = child.kill();
    let _ = child.wait();
    assert!(matches!(verdict(&r, RootKind::ProgramFiles, "Running App"), Some(Excluded(Running))), "{:?}", r.excluded.iter().find(|x| named(&x.path) == "Running App"));
}

#[test]
fn the_search_writes_nothing_and_the_report_round_trips() {
    let f = seeded();
    let before = snapshot(&f);
    let r = find(&f);
    let after = snapshot(&f);
    assert_eq!(before, after, "the search is read only");
    let j = serde_json::to_string(&r).unwrap();
    let back: OrphanReport = serde_json::from_str(&j).unwrap();
    assert_eq!(back, r);
    // the view: B and B2 are a count until the ship condition passes
    let shown = r.shown(orphans::SHOW_NONE_GROUP);
    assert!(shown.found.iter().all(|o| !matches!(o.group, OrphanGroup::None | OrphanGroup::Binaries)));
    assert_eq!(shown.found.len() + shown.withheld.iter().map(|c| c.count as usize).sum::<usize>(), r.found.len());
}

#[test]
fn days_decide_what_is_recent() {
    let f = seeded();
    let all_old = orphans::find(&f.env, 0, &AtomicBool::new(false));
    assert!(matches!(verdict(&all_old, RootKind::ProgramFiles, "Fresh Folder"), Some(Group(OrphanGroup::None))), "no window, nothing is recent");
    let all_new = orphans::find(&f.env, 3650, &AtomicBool::new(false));
    assert!(matches!(verdict(&all_new, RootKind::ProgramFiles, "Plain Orphan"), Some(Excluded(Recent))), "a 200-day-old folder is recent within 3650 days");
}

#[test]
fn a_cancelled_search_says_so() {
    let f = seeded();
    let r = orphans::find(&f.env, 30, &AtomicBool::new(true));
    assert!(!r.complete && r.incomplete.contains(&"cancel".to_string()), "{:?}", r.incomplete);
    assert!(r.found.is_empty());
}

/// A place that cannot be opened (the SAM hive denies every user) makes the report incomplete and hides A, B and B2.
#[test]
fn an_unreadable_place_makes_the_report_incomplete() {
    let f = seeded();
    let sam = RegPath::new(Hive::Hklm, View::V64, r"SAM\SAM");
    for (place, mutate) in [
        ("msi", Box::new(|e: &mut uni_core::env::Env| e.installer_data = RegPath::new(Hive::Hklm, View::V64, r"SAM\SAM")) as Box<dyn Fn(&mut uni_core::env::Env)>),
        ("services", Box::new(|e: &mut uni_core::env::Env| e.services = RegPath::new(Hive::Hklm, View::V64, r"SAM\SAM"))),
        ("uninstall", Box::new(|e: &mut uni_core::env::Env| e.uninstall_roots.push(RegPath::new(Hive::Hklm, View::V64, r"SAM\SAM")))),
    ] {
        let mut env = f.env.clone();
        mutate(&mut env);
        let r = orphans::find(&env, 30, &AtomicBool::new(false));
        assert!(!r.complete && r.incomplete.contains(&place.to_string()), "{place}: {:?}", r.incomplete);
        let shown = r.shown(true);
        assert!(shown.found.iter().all(|o| matches!(o.group, OrphanGroup::Hint | OrphanGroup::Empty)), "{place}: only C and D stay");
        assert!(shown.withheld.iter().map(|c| c.count).sum::<u32>() > 0);
    }
    let _ = sam;
}

#[test]
fn csv_has_the_script_columns_and_escapes_formulas() {
    let f = seeded();
    let r = find(&f);
    let csv = orphans::csv(&r);
    let mut lines = csv.lines();
    let header = lines.next().unwrap();
    assert!(header.starts_with("\"kind\",\"root\",\"depth\",\"path\",\"name\"") && header.ends_with("\"stage\",\"label\",\"note\""), "{header}");
    assert!(csv.contains("\"RO\",\"1\"") && csv.contains("\"9-report\"") && csv.contains("\"5-refLive\"") && csv.contains("\"meta\",\"complete\",\"1\""));
    assert!(csv.contains("\"'=Formula\""), "a name that starts with = is escaped");
    let cols = header.matches("\",\"").count() + 1;
    for l in csv.lines().filter(|l| l.starts_with("\"cand\"")) {
        assert_eq!(l.matches("\",\"").count() + 1, cols, "{l}");
    }
}

#[test]
fn only_the_known_roots_are_read() {
    let f = seeded();
    let r = find(&f);
    let roots: Vec<PathBuf> = r.roots.iter().map(|x| x.path.clone()).collect();
    for x in r.found.iter().map(|o| &o.path).chain(r.excluded.iter().map(|x| &x.path)) {
        assert!(roots.iter().any(|root| x.parent().is_some_and(|p| uni_core::paths::norm(p) == uni_core::paths::norm(root))), "{}", x.display());
    }
}
