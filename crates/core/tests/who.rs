#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Who references this file (docs/who-references.md): report only. The sandbox seeds stand-ins for every place (`sandbox::seed_who`); nothing is
//! written, removed or run by the search.
mod common;
use common::{Fixture, snapshot};
use std::path::Path;
use uni_core::model::*;
use uni_core::paths::{norm, same_or_inside};
use uni_core::sandbox::{seed_who, suspect_dir};
use uni_core::who;

const AGENT_SHA: &str = "057bd61b4b37e9ae8edbe95898d6941e03091bbdfb966d56fc0d79f9d873b893";

fn seeded() -> Fixture {
    let f = Fixture::new();
    seed_who(&f.env).unwrap();
    f
}

fn find(f: &Fixture, p: &Path) -> WhoReport {
    who::find(&f.env, &p.to_string_lossy()).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// (source, name, decoded, by_name, disabled) of every hit, in the report's order.
fn rows(r: &WhoReport) -> Vec<(WhoSource, String, bool, bool, bool)> {
    r.found.iter().map(|h| (h.source, h.name.clone(), h.decoded, h.by_name, h.disabled)).collect()
}

fn count(r: &WhoReport, s: WhoSource) -> usize {
    r.found.iter().filter(|h| h.source == s).count()
}

fn row(s: WhoSource, name: &str, decoded: bool, by_name: bool, disabled: bool) -> (WhoSource, String, bool, bool, bool) {
    (s, name.to_string(), decoded, by_name, disabled)
}

#[test]
fn finds_every_seeded_place_for_the_agent() {
    let f = seeded();
    let agent = suspect_dir(&f.env).join("agent.exe");
    let r = find(&f, &agent);
    use WhoSource::*;
    let a = agent.display().to_string();
    let want = vec![
        row(Run, "SandboxAgent", false, false, false),
        row(Run, "SandboxAgentOnce", false, false, false),
        row(Startup, "Agent.lnk", false, false, false),
        row(Startup, "agent.vbs", false, false, false),
        row(Service, "SandboxAgentSvc", false, false, true),
        row(Task, "", true, false, false),
        row(Wmi, "CommandLineEventConsumer.Name=\"SandboxAgentConsumer\"", false, false, false),
        row(Ifeo, "agent.exe", false, true, false),
        row(Ifeo, "notepad.exe", false, false, false),
        row(Ifeo, "calc.exe", false, false, false),
        row(Winlogon, "Userinit", false, false, false),
        row(AppPaths, "agentx.exe", false, false, false),
        row(Firewall, "Sandbox Agent", false, false, false),
        row(AppCompat, &a, false, false, false),
        row(AppCompat, &a, false, false, false),
    ];
    assert_eq!(rows(&r), want, "{:#?}", r.found);
    let svc = r.found.iter().find(|h| h.source == Service).unwrap();
    assert!(svc.place.ends_with("\u{2192} FailureCommand"), "{}", svc.place);
    let places: Vec<&str> = r.found.iter().filter(|h| h.source == AppCompat).map(|h| h.place.as_str()).collect();
    assert!(places[0].contains("CompatStore") && places[1].contains("Layers"), "{places:?}");
    let task = r.found.iter().find(|h| h.source == Task).unwrap();
    assert!(task.text.contains("agent.exe") && task.text.contains("-quiet"), "the decoded command: {}", task.text);
    assert_eq!(count(&r, Process), 0);
    // not elevated: the only thing not looked at is the tasks the scheduler hides
    let rights = WhoUnchecked { source: Task, place: String::new(), why: WhyUnchecked::Rights, detail: String::new(), count: 0 };
    if r.elevated {
        assert!(r.unchecked.is_empty(), "{:?}", r.unchecked);
    } else {
        assert_eq!(r.unchecked, vec![rights]);
    }
    assert_eq!((r.dropped, r.dropped_unchecked), (0, 0));
    assert!(r.facts.exists && !r.folder && r.notes.is_empty(), "{:?}", r.notes);
    assert_eq!((r.facts.size, r.facts.sha256.as_deref(), r.facts.hash_skipped), (Some(13), Some(AGENT_SHA), None));
}

#[test]
fn a_missing_file_is_still_searched() {
    let f = seeded();
    let r = find(&f, &suspect_dir(&f.env).join("gone.dll"));
    assert!(r.notes.contains(&WhoNote::NotOnDisk) && !r.facts.exists && !r.folder, "{:?}", r.notes);
    assert_eq!((r.facts.hash_skipped, r.facts.sha256.as_deref()), (Some(HashSkip::Missing), None));
    let run: Vec<_> = r.found.iter().filter(|h| h.source == WhoSource::Run).collect();
    assert_eq!(run.len(), 1);
    assert_eq!(run[0].name, "1", "the policy Run value");
    let svc: Vec<_> = r.found.iter().filter(|h| h.source == WhoSource::Service).collect();
    assert!(svc.len() == 1 && svc[0].place.ends_with("\u{2192} ServiceDll") && svc[0].disabled, "{svc:?}");
    let ai: Vec<_> = r.found.iter().filter(|h| h.source == WhoSource::AppInit).collect();
    assert!(ai.len() == 1 && ai[0].disabled, "{ai:?}");
    assert_eq!(r.found.len(), 3, "{:#?}", r.found);
}

#[test]
fn a_folder_target() {
    let f = seeded();
    let dir = suspect_dir(&f.env);
    let r = find(&f, &dir);
    assert!(r.folder && r.facts.exists);
    assert_eq!((r.facts.hash_skipped, r.facts.sha256.as_deref(), r.facts.size), (Some(HashSkip::Folder), None, None));
    let mut got = rows(&r);
    let mut want = rows(&find(&f, &dir.join("agent.exe")));
    want.extend(rows(&find(&f, &dir.join("gone.dll"))));
    want.retain(|w| !w.3); // the by-name IFEO hit exists for a file target only
    got.sort();
    want.sort();
    assert_eq!(got, want);
    assert!(r.unchecked.iter().all(|u| u.place != "Restart Manager"), "{:?}", r.unchecked);
    assert!(r.found.iter().all(|h| h.source != WhoSource::Process), "nothing runs from the folder");
}

#[test]
fn who_is_read_only() {
    let f = seeded();
    let before = snapshot(&f);
    let dir = suspect_dir(&f.env);
    for p in [dir.join("agent.exe"), dir.join("gone.dll"), dir.clone()] {
        find(&f, &p);
    }
    assert!(before == snapshot(&f), "the search changed the sandbox");
}

#[test]
fn refuses_bad_input() {
    let f = Fixture::new();
    let err = |s: &str| who::find(&f.env, s).unwrap_err().0;
    assert_eq!(err(r"\\server\share\x.exe"), "who: not a local absolute path");
    assert_eq!(err(r"x\y.exe"), "who: not a local absolute path");
    assert_eq!(err(r"C:\"), "who: a drive root");
    assert_eq!(err(r"\\.\PhysicalDrive0"), "who: not a local absolute path");
    assert_eq!(err(r"\Device\HarddiskVolume1\x"), "who: not a local absolute path");
    assert_eq!(err(""), "who: empty path");
}

#[test]
fn the_running_test_binary_is_found() {
    let f = Fixture::new();
    let exe = std::env::current_exe().unwrap();
    let pid = format!("PID {}", std::process::id());
    let r = find(&f, &exe);
    assert!(r.found.iter().any(|h| h.source == WhoSource::Process && h.place == pid), "{:#?}", r.found);
    // the folder: found through the image path comparison
    let r = find(&f, exe.parent().unwrap());
    assert!(r.folder && r.found.iter().any(|h| h.source == WhoSource::Process && h.place == pid), "{:#?}", r.found);
}

#[test]
fn report_round_trips() {
    let f = seeded();
    let r = find(&f, &suspect_dir(&f.env).join("agent.exe"));
    let json = serde_json::to_string_pretty(&r).unwrap();
    assert_eq!(serde_json::from_str::<WhoReport>(&json).unwrap(), r);
    assert!(json.contains("\"createdMs\"") && json.contains("\"byName\""), "camelCase fields");
}

#[test]
fn a_windows_file_is_full_path_only() {
    let f = seeded();
    let target = f.env.folders.system_dir.join("systray.exe");
    let r = find(&f, &target);
    for src in [WhoSource::Firewall, WhoSource::Handler, WhoSource::Com, WhoSource::EventSource] {
        assert!(r.unchecked.iter().any(|u| u.source == src && u.why == WhyUnchecked::FullPathOnly), "{src:?}: {:?}", r.unchecked);
    }
    assert!(r.spellings.iter().any(|s| s == "systray.exe"), "{:?}", r.spellings);
    let ifeo: Vec<_> = r.found.iter().filter(|h| h.source == WhoSource::Ifeo).collect();
    assert!(ifeo.len() == 1 && ifeo[0].name == "agent.exe", "{ifeo:?}");
}

#[test]
fn stage5_never_looks_at_the_disk() {
    // `references::find` marks a record whose file is gone; the no-disk form marks nothing, even for files that exist or do not
    let f = Fixture::new();
    let notes = uni_core::sandbox::notes_dir(&f.env);
    let with = uni_core::references::find(&f.env, &notes, true);
    let without = uni_core::references::find_no_disk(&f.env, &notes, true);
    assert!(with.found.iter().any(|r| r.missing), "the seeded rule for a file that is not there");
    assert!(without.found.iter().all(|r| !r.missing));
    assert_eq!(with.found.len(), without.found.len());
    assert!(!without.found.is_empty() && norm(&without.found[0].path).len() > 3 && same_or_inside(&without.found[0].path, &notes));
}

/// The report as JSON with what varies per run replaced: the sandbox root, the clock and the file times.
fn golden(f: &Fixture, p: &Path) -> serde_json::Value {
    fn walk(v: &mut serde_json::Value, subs: &[(&str, &str)]) {
        match v {
            serde_json::Value::String(s) => {
                for (from, to) in subs {
                    while let Some(i) = s.to_lowercase().find(&from.to_lowercase()) {
                        *s = format!("{}{to}{}", &s[..i], &s[i + from.len()..]);
                    }
                }
                // the 8.3 spelling of the sandbox folder (`<temp>\TMPBSS~1`, or `~2` and up when parallel tests made folders with the same
                // prefix): the temp folder is the machine's
                if let Some(i) = s.find("\\TMP") {
                    let seg = s[i + 1..].split('\\').next().unwrap_or("");
                    if seg.split_once('~').is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
                        *s = format!("<8.3>{}", &s[i + 1 + seg.len()..]);
                    }
                }
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(|x| walk(x, subs)),
            serde_json::Value::Object(o) => o.values_mut().for_each(|x| walk(x, subs)),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(find(f, p)).unwrap();
    v["createdMs"] = 0.into();
    v["elevated"] = false.into();
    for k in ["createdMs", "modifiedMs"] {
        if v["facts"].get(k).is_some_and(|x| !x.is_null()) {
            v["facts"][k] = 0.into();
        }
    }
    // how many processes of this machine cannot be read changes from run to run; the entry itself stays in the comparison
    if let Some(u) = v["unchecked"].as_array_mut() {
        // an elevated process (the CI runner) reads every scheduled task; a plain one gets task/rights: token-dependent, so dropped
        u.retain(|e| !(e["source"] == "task" && e["why"] == "rights"));
        for e in u.iter_mut().filter(|e| e["source"] == "process") {
            e["count"] = 0.into();
        }
    }
    walk(&mut v, &[(&f.root.to_string_lossy(), "<SBX>"), (&f.tag, "<TAG>")]);
    v
}

/// The shared readers gained a sink for the orphans report (docs/orphans.md); `who::find` must stay exactly what it was. The golden file was taken
/// before that refactor.
#[test]
fn who_find_unchanged_on_seed_who() {
    let f = seeded();
    let dir = suspect_dir(&f.env);
    let all: Vec<_> = [dir.join("agent.exe"), dir.join("gone.dll"), dir.clone()].iter().map(|p| golden(&f, p)).collect();
    let got = serde_json::to_string_pretty(&all).unwrap().replace("\r\n", "\n");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/who-golden.json");
    if std::env::var_os("UNI_WRITE_GOLDEN").is_some() {
        std::fs::write(&path, &got).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    assert_eq!(got.trim(), want.trim(), "who::find changed");
}

/// The worker's entry (see `common::sig_cmd`).
#[test]
fn sig_worker_entry() {
    let Ok(pipe) = std::env::var("UNIINSTALLER_SIG_WORKER") else { return };
    std::process::exit(uni_core::sig::worker_main(&pipe));
}

/// The signature is read right after the hash, from the hashed file (docs/signatures.md): the seeded `agent.exe` is unsigned, a System32 file is valid
/// from a catalog; `find` without the closure is the same report with no signature.
#[test]
fn the_signature_comes_with_the_hash_and_only_when_asked() {
    let f = seeded();
    let cmd = common::sig_cmd();
    let after = |file: &std::fs::File, p: &Path| uni_core::sig::check_after_hash(&cmd, file, p);
    let agent = suspect_dir(&f.env).join("agent.exe");
    let r = who::find_with(&f.env, &agent.to_string_lossy(), Some(&after)).unwrap();
    let s = r.facts.signature.clone().expect("hashed, so checked");
    assert_eq!((s.state, s.why), (SigState::None, None), "the seeded agent.exe starts with MZ and carries no signature: {s:?}");
    assert_eq!(r.facts.sha256.as_deref(), Some(AGENT_SHA));
    let cmd_exe = Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\cmd.exe");
    let r = who::find_with(&f.env, &cmd_exe.to_string_lossy(), Some(&after)).unwrap();
    let s = r.facts.signature.expect("signature");
    assert_eq!((s.state, s.kind, s.microsoft), (SigState::Valid, Some(SigKind::Catalog), true), "{s:?}");
    let plain = find(&f, &agent);
    assert!(plain.facts.signature.is_none());
    let mut with = who::find_with(&f.env, &agent.to_string_lossy(), None).unwrap();
    with.created_ms = plain.created_ms;
    assert_eq!(with, plain, "no closure, the same report as `find`");
    // a target that was not hashed has no signature either
    let folder = who::find_with(&f.env, &format!("{}\\", suspect_dir(&f.env).display()), Some(&after)).unwrap();
    assert!(folder.facts.signature.is_none());
}
