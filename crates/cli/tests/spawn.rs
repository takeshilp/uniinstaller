#![allow(clippy::disallowed_methods)]
//! The process-level proof of `--elevate` in sandbox mode: the built `uni.exe` starts its sibling `uniinstaller.exe --helper --sandbox` (the locator, the
//! start mode, the Hello version check, the exit-code mapping). It needs the window's program built next to it and uses the fixed sandbox tag `sandbox`
//! (the developer's own seed), so it is never part of `cargo test --workspace`. Run by hand (docs/cli.md):
//!
//!   cargo build -p uniinstaller -p uni-cli && cargo test -p uni-cli --test spawn -- --ignored --nocapture
//!
//! `run_elevated` from `uni` is not covered here (the sandbox spawns a non-elevated child); it is the owner's manual check.
use std::process::{Command, Stdio};
use uni_core::sandbox;

fn uni(root: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_uni")).args(args).env("UNIINSTALLER_SANDBOX", root).stdin(Stdio::null()).output().unwrap()
}

#[test]
#[ignore = "starts uniinstaller.exe as a sandbox helper; needs `cargo build -p uniinstaller`, uses the fixed tag `sandbox`"]
fn cli_spawns_sandbox_helper() {
    let exe = std::path::PathBuf::from(env!("CARGO_BIN_EXE_uni"));
    assert!(exe.with_file_name("uniinstaller.exe").is_file(), "build the window's program first: cargo build -p uniinstaller");
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("sb");
    let env = sandbox::seed(&root, "sandbox").unwrap();
    let root = env.data_dir.parent().unwrap().to_path_buf();
    let list = t.path().join("list.json");
    let id = "HKCU64:SandboxNotes";
    let p = uni(&root, &["prepare", id, "--out", list.to_str().unwrap()]);
    assert!(p.status.success(), "{}", String::from_utf8_lossy(&p.stderr));
    let u = uni(&root, &["uninstall", id, "--seen", list.to_str().unwrap(), "--elevate"]);
    let (out, err) = (String::from_utf8_lossy(&u.stdout).to_string(), String::from_utf8_lossy(&u.stderr).to_string());
    let made = std::fs::read_dir(root.join("pstore").join("operations")).map(|r| r.count()).unwrap_or(0);
    let _ = sandbox::clean(&root, "sandbox");
    assert_eq!(u.status.code(), Some(0), "stdout: {out}\nstderr: {err}");
    assert_eq!(made, 1, "the operation lives in the protected store: the helper began it");
}
