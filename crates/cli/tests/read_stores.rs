//! The plain JSON and CSV commands must find an operation created with rights without
//! creating a protected store, starting a helper or choosing between two equal ids.
mod common;
use common::{Fx, NOTES};
use serde_json::Value;
use std::process::{Command, Output, Stdio};
use uni_core::{ops, paths, store};

fn uni(f: &Fx, args: &[&str]) -> Output {
    let root = f.env.data_dir.parent().unwrap();
    Command::new(env!("CARGO_BIN_EXE_uni")).args(args).env("UNIINSTALLER_SANDBOX", root).stdin(Stdio::null()).output().unwrap()
}

fn json(f: &Fx, args: &[&str]) -> Value {
    let out = uni(f, args);
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn the_version_is_one_line_and_needs_no_store() {
    let empty = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_uni")).arg("--version").env("UNIINSTALLER_SANDBOX", empty.path()).stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), format!("uni {}\n", env!("CARGO_PKG_VERSION")));
    assert_eq!(std::fs::read_dir(empty.path()).unwrap().count(), 0);
}

#[test]
fn the_read_only_commands_route_by_id_and_never_create_the_other_store() {
    let f = Fx::new();
    let user = ops::begin(&f.env, NOTES, false).unwrap();
    let dir = store::dir(&f.env).unwrap();
    assert_eq!(json(&f, &["mentions", &user.id, "--json"])["opId"], user.id);
    assert_eq!(json(&f, &["history"])[0]["op"]["id"], user.id);
    assert_eq!(paths::look(&dir), paths::Look::Absent);

    let protected = store::open(&f.env).unwrap();
    let mut op = user.clone();
    op.id = "op-42".into();
    op.created_ms = 42;
    ops::save(&protected, &op).unwrap();
    let manifest = dir.join("operations").join(&op.id).join("manifest.json");
    let bytes = std::fs::read(&manifest).unwrap();
    // No plan yet, so the report must stop before any registry walk.
    let m = json(&f, &["mentions", &op.id, "--json"]);
    assert_eq!(m["opId"], op.id);
    assert_eq!(m["why"], "noPlan");
    let out = uni(&f, &["mentions", &op.id, "--csv"]);
    assert!(out.status.success());
    assert!(out.stdout.starts_with(b"kind,group,where,view,key,value,"));
    let csv = String::from_utf8(out.stdout).unwrap();
    assert!(csv.contains("meta,,,,\"opId\",\"op-42\""));
    assert!(csv.contains("meta,,,,\"notRun\",1,"));
    assert!(csv.ends_with("meta,,,,\"review\",0,,,,,,\n"));
    let all = json(&f, &["history"]);
    assert_eq!(all.as_array().unwrap().len(), 2);
    assert_eq!(all[0]["op"]["id"], user.id);
    assert_eq!(all[1]["op"]["id"], op.id);
    assert_eq!(all[1]["op"]["protected"], true);
    let detail = json(&f, &["history", &op.id]);
    assert_eq!(detail["protected"], true);
    assert_eq!(all[1]["op"]["recovery"], detail["recovery"]);
    assert_eq!(detail["recovery"]["interrupted"], true);
    assert_eq!(detail["recovery"]["native"], "unknown");
    assert_eq!(detail["recovery"]["next"], "checkProgram");
    assert!(!String::from_utf8_lossy(&bytes).contains("recovery"));
    assert_eq!(std::fs::read(&manifest).unwrap(), bytes);
    assert_eq!(ops::history(&f.env).unwrap().len(), 1);
    assert_eq!(ops::history(&protected).unwrap().len(), 1);

    ops::save(&f.env, &op).unwrap();
    for cmd in ["mentions", "history"] {
        let out = uni(&f, &[cmd, &op.id]);
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("both stores"));
    }
    assert_eq!(std::fs::read(manifest).unwrap(), bytes);
}
