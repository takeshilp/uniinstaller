#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! 3k "installed together" (docs/installed-with.md): mates come from the trace journal of one installer run, nothing else.
mod common;
use common::Fixture;
use std::fs;
use std::time::Duration;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::traced_setup;
use uni_core::{installed_with, ops, registry, trace};

const ALPHA: &str = "HKCU64:SandboxAlpha";
const BETA: &str = "HKCU64:SandboxBeta";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

/// One sandbox `.cmd` installer that creates visible entries: two of different publishers, one of Alpha's publisher, a runtime, a driver, a
/// Microsoft one and a hidden one. Returns the journal of the traced run (`SeveralPrograms`).
fn traced_bundle(f: &Fixture) -> TraceJournal {
    let un = format!(r"HKCU\{}", f.env.uninstall_roots[0].path);
    let uninstall = traced_setup(&f.env).with_file_name("bundle-uninstall.cmd");
    fs::write(&uninstall, "@echo off\r\n").unwrap();
    let mut lines = vec!["@echo off".to_string()];
    for (key, name, publisher, hidden) in [
        ("SandboxAlpha", "Sandbox Alpha", "Alpha Works", false),
        ("SandboxBeta", "Sandbox Beta", "Beta Works", false),
        ("SandboxAlphaExtras", "Sandbox Alpha Extras", "Alpha Works Inc.", false),
        ("SandboxBundleRuntime", "Sandbox Bundle Runtime 1.0 Redistributable", "Runtime Maker", false),
        ("SandboxBundleDriver", "Sandbox Audio Driver", "Driver Maker", false),
        ("SandboxBundleMs", "Sandbox Tool for Windows", "Microsoft Corporation", false),
        ("SandboxBundleHidden", "Sandbox Hidden Part", "Hidden Maker", true),
    ] {
        let k = format!(r"{un}\{key}");
        lines.push(format!("reg add \"{k}\" /v DisplayName /d \"{name}\" /f >nul"));
        lines.push(format!("reg add \"{k}\" /v Publisher /d \"{publisher}\" /f >nul"));
        lines.push(format!("reg add \"{k}\" /v UninstallString /d \"\\\"{}\\\"\" /f >nul", uninstall.display()));
        if hidden {
            lines.push(format!("reg add \"{k}\" /v SystemComponent /t REG_DWORD /d 1 /f >nul"));
        }
    }
    let setup = traced_setup(&f.env).with_file_name("bundle-setup.cmd");
    fs::write(&setup, format!("{}\r\n", lines.join("\r\n"))).unwrap();
    let launch = trace::installer_launch(&f.env, &setup).unwrap();
    let mut s = trace::begin(&f.env, launch).unwrap();
    trace::install(&f.env, &mut s, &opts()).unwrap();
    assert_eq!(s.native.as_ref().unwrap().exit_code, Some(0), "{:?}", s.native);
    trace::finish(&f.env, s).unwrap()
}

fn names(w: &InstalledWith) -> Vec<&str> {
    w.mates.iter().map(|m| m.name.as_str()).collect()
}

#[test]
fn mates_from_one_journal() {
    let f = Fixture::new();
    let j = traced_bundle(&f);
    assert!(matches!(&j.link, TraceLink::SeveralPrograms { names } if names.len() == 6), "{:?}", j.link);

    let w = installed_with::for_app(&f.env, ALPHA).unwrap();
    assert_eq!(names(&w), ["Sandbox Beta"], "{w:#?}");
    let m = &w.mates[0];
    assert_eq!((m.app_id.as_str(), m.trace_id.as_str(), m.created_ms, m.publisher.as_deref()), (BETA, j.id.as_str(), j.created_ms, Some("Beta Works")));
    assert!(m.installer.ends_with("bundle-setup.cmd"), "{}", m.installer);
    // runtime, driver and the hidden part are components; Microsoft and the same publisher are counted apart
    assert_eq!(w.excluded, Excluded { components: 3, microsoft: 1, same_publisher: 1, other: 0 }, "{w:#?}");

    // from Beta's side Alpha and its same-publisher extra are suggested; the order is the registry list's (by name)
    let b = installed_with::for_app(&f.env, BETA).unwrap();
    assert_eq!(names(&b), ["Sandbox Alpha", "Sandbox Alpha Extras"]);
    assert_eq!((b.excluded.components, b.excluded.same_publisher), (3, 0));

    // a second journal naming the same program: listed once, with the newest journal; nothing counted twice
    let mut j2 = j.clone();
    j2.id = format!("tr-{}", j.id[3..].parse::<u64>().unwrap() + 1000);
    j2.created_ms += 1000;
    trace::save(&f.env, &j2).unwrap();
    let w2 = installed_with::for_app(&f.env, ALPHA).unwrap();
    assert_eq!((names(&w2), w2.mates[0].trace_id.as_str(), &w2.excluded), (vec!["Sandbox Beta"], j2.id.as_str(), &w.excluded));

    // the seeded programs have no journal: nothing
    let none = installed_with::for_app(&f.env, "HKCU64:SandboxNotes").unwrap();
    assert_eq!(none, InstalledWith::default());
}

#[test]
fn linked_untrusted_gives_nothing() {
    let f = Fixture::new();
    let mut j = traced_bundle(&f);
    let alpha = uni_core::inventory::find_app(&f.env, ALPHA).unwrap();
    // the journal of a single-program install: linked to Alpha, which still created Beta's key
    j.link = TraceLink::Linked { app: Box::new(alpha.clone()) };
    trace::save(&f.env, &j).unwrap();
    assert_eq!(names(&installed_with::for_app(&f.env, ALPHA).unwrap()), ["Sandbox Beta"], "trusted while the program is the same");
    // the program changed since: its version no longer matches the recorded one
    registry::set_string(&registry::create(&alpha.sources[0], winreg::enums::KEY_ALL_ACCESS).unwrap(), "DisplayVersion", "9.9", false).unwrap();
    assert_eq!(installed_with::for_app(&f.env, ALPHA).unwrap(), InstalledWith::default());
}

#[test]
fn altered_journal_ignored() {
    let f = Fixture::new();
    let mut j = traced_bundle(&f);
    assert_eq!(installed_with::for_app(&f.env, ALPHA).unwrap().mates.len(), 1);
    // a kept previous value that does not hash to the recorded "before" fingerprint
    let key = f.env.software_roots[0].child("Sandbox Alpha");
    j.changes.push(TraceChange {
        id: ops::target_key(&Target::RegValue { key: key.clone(), name: "v".into() }),
        change: Change::Modified,
        target: Target::RegValue { key, name: "v".into() },
        before: None,
        after: None,
        previous: Some(RegVal { name: "v".into(), kind: 1, data: b"x\0".to_vec() }),
        noise: false,
    });
    trace::save(&f.env, &j).unwrap();
    assert_eq!(installed_with::for_app(&f.env, ALPHA).unwrap(), InstalledWith::default());
}

#[test]
fn damaged_file_skipped() {
    let f = Fixture::new();
    let j = traced_bundle(&f);
    let dir = f.env.data_dir.join("traces");
    let mut bytes = fs::read(dir.join(format!("{}.json", j.id))).unwrap();
    let last = bytes.len() - 3;
    bytes[last] ^= 1;
    fs::write(dir.join(format!("tr-{}.json", j.id[3..].parse::<u64>().unwrap() + 5000)), &bytes).unwrap();
    fs::write(dir.join("tr-notanid.json"), b"x").unwrap();
    let w = installed_with::for_app(&f.env, ALPHA).unwrap();
    assert_eq!((names(&w), w.mates[0].trace_id.as_str()), (vec!["Sandbox Beta"], j.id.as_str()), "the damaged newer file is skipped, the older one used");
    // damaged alone: nothing
    fs::remove_file(dir.join(format!("{}.json", j.id))).unwrap();
    assert_eq!(installed_with::for_app(&f.env, ALPHA).unwrap(), InstalledWith::default());
}

#[test]
fn after_uninstall() {
    let f = Fixture::new();
    traced_bundle(&f);
    let op = ops::begin(&f.env, ALPHA, false).unwrap();
    // the program's own uninstaller removed its key (the mate stays installed)
    registry::delete_key(&f.env.uninstall_roots[0].child("SandboxAlpha")).unwrap();
    assert!(installed_with::for_app(&f.env, ALPHA).is_err(), "the program is gone");
    let w = installed_with::for_op(&f.env, &op.id).unwrap();
    assert_eq!(names(&w), ["Sandbox Beta"], "{w:#?}");
    // a re-created target key is not its own mate
    let k = registry::create(&f.env.uninstall_roots[0].child("SandboxAlpha"), winreg::enums::KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", "Sandbox Alpha", false).unwrap();
    registry::set_string(&k, "UninstallString", &format!("\"{}\"", traced_setup(&f.env).with_file_name("bundle-uninstall.cmd").display()), false).unwrap();
    assert_eq!(names(&installed_with::for_op(&f.env, &op.id).unwrap()), ["Sandbox Beta"]);
    // a mate that was uninstalled meanwhile is not offered
    registry::delete_key(&f.env.uninstall_roots[0].child("SandboxBeta")).unwrap();
    assert!(installed_with::for_op(&f.env, &op.id).unwrap().mates.is_empty());
}

#[test]
fn no_journal_no_block() {
    let f = Fixture::new();
    assert_eq!(installed_with::for_app(&f.env, "HKCU64:SandboxNotes").unwrap(), InstalledWith::default());
    // synthetic targets have no registry entry a journal could name
    assert_eq!(installed_with::for_app(&f.env, "scoop:git").unwrap(), InstalledWith::default());
    assert_eq!(installed_with::for_app(&f.env, "msix:Sandbox.StoreNotes_sbxtest3d8bbw").unwrap(), InstalledWith::default());
    assert!(installed_with::for_op(&f.env, "op-1").is_err(), "a missing operation");
}
