#![allow(dead_code)]
//! Test fixture: a sandbox seeded under a temp dir with a unique registry tag. Drop cleans both.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use tempfile::TempDir;
use uni_core::env::Env;
use uni_core::model::{Hive, RegNode, RegPath, View};
use uni_core::paths::{self, file_id};
use uni_core::{registry, sandbox};

// shortcut: only registry plumbing is tested (HKCU is not redirected between views), test HKLM WOW64 redirection in a VM lab.
static COUNTER: AtomicU32 = AtomicU32::new(0);

pub struct Fixture {
    pub root: PathBuf,
    pub tag: String,
    pub env: Env,
    _dir: TempDir,
    second: TempDir,
    _data: Option<TempDir>,
}

fn tag() -> String {
    format!("t{}_{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst))
}

impl Fixture {
    pub fn new() -> Fixture {
        Self::seeded(tempfile::tempdir().unwrap(), None)
    }

    fn seeded(dir: TempDir, data: Option<TempDir>) -> Fixture {
        let tag = tag();
        let mut env = sandbox::seed(dir.path(), &tag).unwrap();
        if let Some(d) = &data {
            env.data_dir = uni_core::paths::canonical(d.path()).unwrap();
        }
        let root = env.data_dir.parent().unwrap().to_path_buf();
        let root = if data.is_some() { uni_core::paths::canonical(dir.path()).unwrap() } else { root };
        Fixture { root, tag, env, _dir: dir, second: tempfile::tempdir().unwrap(), _data: data }
    }

    /// An extra temp dir for "outside" targets, owned by the fixture.
    pub fn second_dir(&self) -> &Path {
        self.second.path()
    }

    /// A private base owned by this test user. Build folders often inherit Modify rights for a group,
    /// which the secondary quarantine must refuse. The primary store is always a separate temp directory.
    pub fn private_volume() -> Fixture {
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let data = tempfile::tempdir().unwrap();
        let root = dir.path().join("seed");
        let sid = uni_core::elevation::user_sid().unwrap();
        uni_core::store::create_secured(&root, &format!("O:{sid}D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{sid})")).unwrap();
        let root = paths::canonical(&root).unwrap();
        let tag = tag();
        let mut env = sandbox::seed(&root, &tag).unwrap();
        env.data_dir = paths::canonical(data.path()).unwrap();
        Fixture { root, tag, env, _dir: dir, second: tempfile::tempdir().unwrap(), _data: Some(data) }
    }

    /// Fixture under the target tmp dir with `data_dir` in %TEMP%. None when both are on the same volume.
    pub fn other_volume() -> Option<Fixture> {
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let data = tempfile::tempdir().unwrap();
        if file_id(dir.path()).unwrap().volume == file_id(data.path()).unwrap().volume {
            return None;
        }
        Some(Self::seeded(dir, Some(data)))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = sandbox::clean(&self.root, &self.tag);
    }
}

/// Every file (size and time) and the whole registry key of the sandbox, to prove that an operation read only.
pub fn snapshot(f: &Fixture) -> (Vec<(String, u64)>, RegNode) {
    let mut files = Vec::new();
    let mut stack = vec![f.root.clone()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let md = fs::symlink_metadata(e.path()).unwrap();
            files.push((paths::norm(&e.path()), md.len() ^ paths::mtime_ms(&md)));
            if md.is_dir() && !paths::is_reparse(&e.path()).unwrap() {
                stack.push(e.path());
            }
        }
    }
    files.sort();
    let key = RegPath::new(Hive::Hkcu, View::V64, format!(r"Software\uniinstaller-tests\{}", f.tag));
    (files, registry::capture(&key).unwrap())
}

/// How a test binary starts itself as a signature worker (docs/signatures.md): the test binary must hold a test named `sig_worker_entry` that calls
/// `uni_core::sig::worker_main` when `UNIINSTALLER_SIG_WORKER` is set (the pipe name travels in the environment: libtest would take an argument for a filter).
pub fn sig_cmd() -> uni_core::sig::WorkerCmd {
    let mut c = uni_core::sig::WorkerCmd::own(&["--exact", "sig_worker_entry", "--nocapture"]).unwrap();
    c.args.pop();
    c.env = vec![("UNIINSTALLER_SIG_WORKER".into(), "{pipe}".into()), ("UNIINSTALLER_SIG_TEST".into(), "1".into())];
    c
}
