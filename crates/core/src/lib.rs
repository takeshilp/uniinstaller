#![cfg_attr(test, allow(clippy::disallowed_methods))] // unit tests may use the plain existence checks (docs/redirection-guard.md)
//! Uniinstaller core: no UI, shared by the CLI and the GUI.
pub mod batch;
pub mod browser;
pub mod command;
pub mod diagnostics;
pub mod elevation;
pub mod env;
pub mod expand;
pub mod finder;
pub mod firewall;
pub mod force;
pub mod helper;
pub mod icon;
pub mod inno;
pub mod installed_with;
pub mod inventory;
pub mod kv;
pub mod launcher;
pub mod lookalike;
pub mod manager;
pub mod mentions;
pub mod model;
pub mod msi;
pub mod msix;
pub mod native;
pub mod ops;
pub mod open;
pub mod orphans;
pub mod paths;
pub mod pending;
pub mod portable;
pub mod profiles;
pub mod quiet;
pub mod references;
pub mod scan;
pub mod registry;
pub mod restore_point;
pub mod rm;
pub mod sandbox;
pub mod review;
pub mod safety;
pub mod settings;
pub mod shared;
pub mod sig;
pub mod shortcuts;
pub mod snapshots;
pub mod startup;
pub mod store;
pub mod volume;
pub mod sysobj;
pub mod trace;
pub mod usage;
pub mod who;
pub mod wincomp;

use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq)]
pub struct Error(pub String);

pub type Result<T> = std::result::Result<T, Error>;

/// Read-only jobs discard the entire result when superseded. No writer consults a UI cancellation flag.
pub(crate) fn read_checkpoint(stop: &std::sync::atomic::AtomicBool) -> Result<()> {
    if stop.load(std::sync::atomic::Ordering::Relaxed) { Err(Error("READ_CANCELLED".into())) } else { Ok(()) }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error(e.to_string())
    }
}
impl From<windows::core::Error> for Error {
    fn from(e: windows::core::Error) -> Self {
        Error(e.to_string())
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error(e.to_string())
    }
}
impl From<String> for Error {
    fn from(e: String) -> Self {
        Error(e)
    }
}
impl From<&str> for Error {
    fn from(e: &str) -> Self {
        Error(e.to_string())
    }
}

/// Milliseconds since the Unix epoch. The UI formats dates; Rust has no date code.
pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// `s` as a NUL-terminated UTF-16 string for a Windows call.
pub(crate) fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::wide;

    #[test]
    fn wide_is_nul_terminated_utf16() {
        assert_eq!(wide("a\u{e9}"), [0x61, 0xE9, 0]);
        assert_eq!(wide(std::path::Path::new(r"C:\x")), [0x43, 0x3A, 0x5C, 0x78, 0]);
        assert_eq!(wide(""), [0]);
    }
}
