#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! The differential test of RedirectionGuard (docs/redirection-guard.md): the same seeded sandbox is read by two children of this test binary, one without the
//! guard and one with it, and every difference of the dry run (`ops::preview` of every listed program) and of the startup list must be on the list below, with
//! its reason. The sandbox seeds its own junctions with this unelevated process, so the guard counts them untrusted: that is the point of the test.
//! A difference not on the list fails the test: either a regression or a new expected difference (add it with its reason).
use std::path::Path;
use std::process::Command;
use uni_core::env::Env;
use uni_core::{elevation, inventory, ops, startup};

const CHILD: &str = "UNI_GUARD_DIFF_CHILD";

/// Lines (by id prefix) that may differ between the runs, each with the reason. A fragment found anywhere in the line covers the line (ids carry the run's tag).
const EXPECTED_DIFFS: &[(&str, &str)] = &[(
    "|orphalias\t",
    "a Run value whose program sits behind a junction made without rights: unguarded it is 'Present', guarded it cannot be looked at ('Unavailable', never 'Gone')",
)];

fn dump(env: &Env) -> Vec<String> {
    let mut lines = Vec::new();
    for a in inventory::list_programs(env, true).unwrap() {
        match ops::preview(env, &a.id) {
            Err(e) => lines.push(format!("{}\tERROR\t{e}", a.id)),
            Ok(p) => {
                lines.push(format!("{}\tDIR\t{:?}", a.id, p.install_dir_status));
                for c in &p.candidates {
                    let mut b: Vec<String> = c.blocks.iter().map(|b| format!("{:?}: {}", b.code, b.detail)).collect();
                    b.sort();
                    lines.push(format!("{}\t{}\t{:?}\t{}\t{}\t{}", a.id, c.id, c.tier, c.score, c.selected, b.join(" | ")));
                }
            }
        }
    }
    let list = startup::list(env, None).unwrap();
    for e in &list.entries {
        let mut b: Vec<String> = e.blocks.iter().map(|b| format!("{:?}", b.code)).collect();
        b.sort();
        lines.push(format!("startup:{}\t{:?}\t{:?}\t{:?}\t{}", e.id, e.file_state, e.report_only, e.deletable, b.join(",")));
    }
    for u in &list.unread {
        lines.push(format!("startup-unread\t{u}"));
    }
    lines
}

/// The child: reads the sandbox named by the environment (the guard on or off by the mode) and writes the dump.
#[test]
fn child_dump() {
    let Ok(spec) = std::env::var(CHILD) else { return };
    let mut it = spec.splitn(4, '|');
    let (mode, root, tag, out) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
    if mode == "guarded" {
        assert_eq!(elevation::redirection_guard(), elevation::Guard::On);
    }
    let env = Env::sandbox(Path::new(root), tag);
    let lines = dump(&env);
    std::fs::write(out, lines.join("\n") + "\n").unwrap();
}

fn run_child(mode: &str, root: &Path, tag: &str, out: &Path) -> Vec<String> {
    let exe = std::env::current_exe().unwrap();
    let st = Command::new(exe)
        .args(["--exact", "child_dump", "--nocapture", "--test-threads=1"])
        .env(CHILD, format!("{mode}|{}|{tag}|{}", root.display(), out.display()))
        .status()
        .unwrap();
    assert!(st.success(), "the {mode} child failed");
    std::fs::read_to_string(out).unwrap().replace(&root.display().to_string(), "<root>").lines().map(str::to_string).collect()
}

#[test]
fn guarded_and_unguarded_dry_runs_differ_only_where_expected() {
    // the guard must be available, or there is nothing to compare
    {
        let probe = Command::new(std::env::current_exe().unwrap()).args(["--exact", "guard_available", "--nocapture"]).env(CHILD, "probe").output().unwrap();
        if !String::from_utf8_lossy(&probe.stdout).contains("GUARD-ON") {
            eprintln!("skipped: RedirectionGuard is not available on this build");
            return;
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let tag = format!("gd{}", std::process::id());
    let root = uni_core::paths::canonical(dir.path()).unwrap();
    let env = uni_core::sandbox::seed(&root, &tag).unwrap();
    // the extra seeds that hold junctions made by this process (the startup 'Junction App' and 'Sandbox Link', the Scoop and winget links)
    uni_core::sandbox::seed_startup(&env).unwrap();
    uni_core::sandbox::seed_managers(&env).unwrap();
    uni_core::sandbox::seed_steam(&env).unwrap();
    uni_core::sandbox::seed_quiet(&env).unwrap();
    uni_core::sandbox::seed_orphans(&env).unwrap();
    uni_core::sandbox::seed_browser(&env).unwrap();
    let outs = tempfile::tempdir().unwrap();
    let plain = run_child("plain", &root, &tag, &outs.path().join("plain.txt"));
    let guarded = run_child("guarded", &root, &tag, &outs.path().join("guarded.txt"));
    let _ = uni_core::sandbox::clean(&root, &tag);
    drop(env);
    assert!(plain.len() > 100, "the dump is suspiciously short: {}", plain.len());
    let diffs: Vec<String> = diff(&plain, &guarded);
    println!("{} lines unguarded, {} guarded, {} differences", plain.len(), guarded.len(), diffs.len());
    for d in &diffs {
        println!("{d}");
    }
    let unexpected: Vec<&String> = diffs.iter().filter(|d| !EXPECTED_DIFFS.iter().any(|(p, _)| d[2..].contains(p))).collect();
    assert!(unexpected.is_empty(), "unexpected differences between the guarded and the unguarded run:\n{}", unexpected.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"));
    if elevation::is_elevated() {
        // an elevated process makes its junctions with rights, so the guard trusts them all: the runs must not differ at all
        assert!(diffs.is_empty(), "an elevated run made trusted junctions, yet the guarded run differs");
        return;
    }
    for (p, why) in EXPECTED_DIFFS {
        assert!(diffs.iter().any(|d| d[2..].contains(p)), "the expected difference {p} ({why}) no longer happens: remove it from the list");
    }
}

/// Run by the parent in a child process to learn whether the policy can be set (it is irreversible, so never in the parent).
#[test]
fn guard_available() {
    if std::env::var(CHILD).as_deref() == Ok("probe") && elevation::redirection_guard() == elevation::Guard::On {
        println!("GUARD-ON");
    }
}

/// `- line` only in the first, `+ line` only in the second (a changed line shows as both).
fn diff(a: &[String], b: &[String]) -> Vec<String> {
    let (sa, sb): (std::collections::HashSet<&String>, std::collections::HashSet<&String>) = (a.iter().collect(), b.iter().collect());
    let mut v: Vec<String> = a.iter().filter(|l| !sb.contains(l)).map(|l| format!("- {l}")).collect();
    v.extend(b.iter().filter(|l| !sa.contains(l)).map(|l| format!("+ {l}")));
    v
}
