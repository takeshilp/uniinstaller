#![allow(dead_code, clippy::disallowed_methods)]
//! A sandbox seeded under a temp dir with a unique registry tag, and a `Ctx` over it that answers prompts from a script.
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use tempfile::TempDir;
use uni_cli::flow::{Ctx, Opts};
use uni_core::env::Env;
use uni_core::model::*;
use uni_core::{ops, registry, sandbox, store};
use winreg::enums::KEY_ALL_ACCESS;

pub const NOTES: &str = "HKCU64:SandboxNotes";
static COUNTER: AtomicU32 = AtomicU32::new(0);

pub struct Fx {
    pub env: Env,
    pub dir: PathBuf,
    root: PathBuf,
    tag: String,
    _t: TempDir,
}

impl Fx {
    pub fn new() -> Fx {
        Self::seed(false)
    }

    pub fn private_volume() -> Fx {
        Self::seed(true)
    }

    fn seed(private: bool) -> Fx {
        let t = tempfile::tempdir().unwrap();
        if private {
            // A temp folder with a broad inherited ACL cannot stand in for a trusted volume root.
            let sid = uni_core::elevation::user_sid().unwrap();
            store::create_secured(&t.path().join("sb"), &format!("O:{sid}D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{sid})")).unwrap();
        }
        let tag = format!("c{}_{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst));
        let env = sandbox::seed(&t.path().join("sb"), &tag).unwrap();
        let root = env.data_dir.parent().unwrap().to_path_buf();
        let dir = t.path().join("tokens");
        std::fs::create_dir_all(&dir).unwrap();
        Fx { env, dir, root, tag, _t: t }
    }

    /// `console`: stdin is a console and `answers` are what the prompts get, in order (an empty queue answers "").
    pub fn ctx(&self, console: bool, answers: &[&str]) -> Ctx {
        let (own, other, _) = store::stores(self.env.clone());
        let q: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(answers.iter().rev().map(|s| s.to_string()).collect()));
        Ctx {
            own,
            other,
            client: None,
            launch: None,
            console,
            ask: Box::new(move |_| q.borrow_mut().pop().unwrap_or_default()),
            stop: Default::default(),
            json: false,
            elevated: false,
            hidden_windows: true,
            points: None,
        }
    }

    pub fn tok(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// The only operation of the store (the one the last uninstall made).
    pub fn only_op(&self) -> String {
        let mut v: Vec<String> = std::fs::read_dir(self.env.data_dir.join("operations")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(v.len(), 1, "{v:?}");
        v.remove(0)
    }

    pub fn load(&self, op: &str) -> Operation {
        ops::load(&self.env, op).unwrap()
    }

    /// Registers `HKCU64:<key>` with a name and an uninstall command line; returns its app id.
    pub fn program(&self, key: &str, name: &str, cmdline: &str) -> String {
        let k = registry::create(&self.env.uninstall_roots[0].child(key), KEY_ALL_ACCESS).unwrap();
        registry::set_string(&k, "DisplayName", name, false).unwrap();
        registry::set_string(&k, "UninstallString", cmdline, false).unwrap();
        format!("HKCU64:{key}")
    }

    pub fn cmd(&self) -> String {
        format!("\"{}\"", self.env.folders.system_dir.join("cmd.exe").display())
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = sandbox::clean(&self.root, &self.tag);
    }
}

pub fn opts(ids: &[&str]) -> Opts {
    Opts { ids: ids.iter().map(|s| s.to_string()).collect(), ..Default::default() }
}
