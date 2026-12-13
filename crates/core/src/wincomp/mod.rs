//! Windows updates and optional features (roadmap 3n and 3o, docs/windows-components.md): the list, the safety rules, the journal and the changes.
//!
//! The read has two sources: the DISM API in the helper (`dism.rs`, elevated, the only writer) and the documented unelevated ones (`read.rs`: WMI
//! `Win32_OptionalFeature` and `Win32_QuickFixEngineering`, the Windows Update history for titles). The sandbox gets a fake (`fake.rs`) that keeps its
//! state in `<sandbox root>\wincomp.json`; tests and agents use only that.
//
// The known limits of the module (the list is in docs/shortcuts-system.md, "Windows components"; the ones tied to one line sit at that line):
// shortcut: the feature list is flat (no parent tree); the parents and dependents are read lazily for the selected row; upgrade: a tree when the per-feature read is cheap.
// shortcut: an update's kind is known only from the DISM package name and release type; the unelevated list shows every update as "Обновление"; upgrade: none needed, rights give the kind.
use crate::env::Env;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

pub mod dism;
pub mod fake;
pub mod read;
pub mod rules;

/// A DISM name (a feature name or a package identity): 1 to 256 characters of the set Windows uses for them (letters, digits and `. _ - ~ ,` in package names).
pub const NAME_MAX: usize = 256;

pub const COMP_BUSY: &str = "Windows ещё выполняет изменение компонента";
pub const COMP_NO_RIGHTS: &str = "изменять компоненты Windows можно только с правами администратора";

/// The state DISM reports for a feature or a package (`DismPackageFeatureState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    NotPresent,
    UninstallPending,
    /// A feature that is off and keeps its files.
    Staged,
    /// A feature that is off and whose files are removed (`DisabledWithPayloadRemoved`).
    Removed,
    Installed,
    InstallPending,
    Superseded,
    PartiallyInstalled,
    /// A value the reader does not know.
    Unknown,
}

impl State {
    /// A change is waiting for a restart.
    pub fn pending(self) -> bool {
        matches!(self, State::UninstallPending | State::InstallPending)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateKind {
    /// `Package_for_RollupFix`: the monthly cumulative update.
    Rollup,
    Security,
    DotNet,
    /// `Package_for_ServicingStack`: never removable.
    ServicingStack,
    /// An enablement package that turns a feature update on.
    Enablement,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// The DISM API in the helper.
    Dism,
    /// WMI and the update history, no rights.
    Unelevated,
    /// The sandbox fake.
    Fake,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feature {
    pub name: String,
    /// WMI's localized caption, empty when not read.
    #[serde(default)]
    pub caption: String,
    pub state: State,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    /// The DISM package identity; empty in the unelevated list (writes need it).
    #[serde(default)]
    pub package: String,
    /// `KB1234567` (upper case), when the name, the hot fix id or the title carries one.
    #[serde(default)]
    pub kb: Option<String>,
    #[serde(default)]
    pub title: String,
    pub kind: UpdateKind,
    pub state: State,
    #[serde(default)]
    pub installed_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentList {
    pub source: Source,
    pub features: Vec<Feature>,
    pub updates: Vec<Update>,
    /// Any listed item waits for a restart.
    pub pending: bool,
    /// What could not be read, one line each (a source that failed does not fail the list).
    #[serde(default)]
    pub errors: Vec<String>,
}

impl ComponentList {
    pub fn new(source: Source, features: Vec<Feature>, updates: Vec<Update>, errors: Vec<String>) -> ComponentList {
        let pending = features.iter().any(|f| f.state.pending()) || updates.iter().any(|u| u.state.pending());
        ComponentList { source, features, updates, pending, errors }
    }
}

/// `KB` and 6 to 8 digits in a package name, a hot fix id or a title: the number, upper case.
pub fn kb_of(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut i = 0;
    while i + 2 < b.len() {
        if b[i].eq_ignore_ascii_case(&b'k') && b[i + 1].eq_ignore_ascii_case(&b'b') {
            let digits = b[i + 2..].iter().take_while(|c| c.is_ascii_digit()).count();
            if (6..=8).contains(&digits) && !b.get(i + 2 + digits).is_some_and(|c| c.is_ascii_alphanumeric()) {
                return Some(format!("KB{}", &text[i + 2..i + 2 + digits]));
            }
        }
        i += 1;
    }
    None
}

/// The kind of an update from its DISM package identity and release type (`SecurityUpdate`, `Update`, ... as the header names them, spaces ignored).
pub fn update_kind(package: &str, release: &str) -> UpdateKind {
    let p = package.to_ascii_lowercase();
    let r: String = release.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    if p.starts_with("package_for_servicingstack") {
        UpdateKind::ServicingStack
    } else if p.starts_with("package_for_rollupfix") {
        UpdateKind::Rollup
    } else if p.starts_with("package_for_dotnetrollup") || p.contains("netfx") {
        UpdateKind::DotNet
    } else if r == "securityupdate" {
        UpdateKind::Security
    } else if p.contains("enablement") {
        UpdateKind::Enablement
    } else {
        UpdateKind::Other
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComponentKind {
    Feature,
    Update,
}

/// `DismRestartType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Restart {
    No,
    Possible,
    Required,
}

/// The lazy facts of one row (the selected one, and the target at confirm time).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub kind: ComponentKind,
    /// The live spelling of the name.
    pub name: String,
    pub state: State,
    /// An update package's release type as the header names it (`SecurityUpdate`); empty for a feature.
    #[serde(default)]
    pub release: String,
    #[serde(default)]
    pub display: String,
    #[serde(default)]
    pub description: String,
    pub restart: Restart,
    /// An update's support text (a link Windows names) and its KB when one can be told.
    #[serde(default)]
    pub support: String,
    #[serde(default)]
    pub kb: Option<String>,
    /// The features that must be on for this one (`DismGetFeatureParent`).
    #[serde(default)]
    pub parents: Vec<String>,
}

/// A feature name or a package identity as the helper accepts it: 1 to `NAME_MAX` characters of the set Windows uses (letters, digits, `. _ - ~`).
pub fn valid_name(name: &str) -> bool {
    (1..=NAME_MAX).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'~'))
}

/// The backend `env` selects: the fake in a sandbox, Windows otherwise.
pub fn is_fake(env: &Env) -> bool {
    env.sandbox
}

/// The list as `env` can read it without rights: the fake in a sandbox, else the documented sources (WMI, hot fixes, update history).
pub fn list_unelevated(env: &Env) -> ComponentList {
    if is_fake(env) {
        return fake::list(env);
    }
    read::list()
}

/// The list as the helper reads it: the fake in a sandbox, else the DISM API (`dism::list`, which refuses anything but the protected store).
pub fn list(env: &Env) -> Result<ComponentList> {
    if is_fake(env) {
        return Ok(fake::list(env));
    }
    dism::list(env)
}

/// The lazy facts of one row, from the same backend as `list`.
pub fn details(env: &Env, kind: ComponentKind, name: &str) -> Result<Details> {
    if !valid_name(name) {
        return Err(Error("the component name is not valid".into()));
    }
    if is_fake(env) {
        return fake::details(env, kind, name);
    }
    dism::details(env, kind, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kb_forms() {
        assert_eq!(kb_of("Package_for_KB5121794~31bf3856ad364e35~amd64~~26100.1").as_deref(), Some("KB5121794"));
        assert_eq!(kb_of("2026-11 Cumulative Update (kb5132057)").as_deref(), Some("KB5132057"));
        assert_eq!(kb_of("KB123"), None);
        assert_eq!(kb_of("KB123456789"), None);
        assert_eq!(kb_of("KB12345678x"), None);
        assert_eq!(kb_of("no number"), None);
    }

    #[test]
    fn names() {
        assert!(valid_name("Printing-Foundation-Features"));
        assert!(valid_name("Package_for_RollupFix~31bf3856ad364e35~amd64~~26100.10075.1.25"));
        assert!(!valid_name(""));
        assert!(!valid_name("a b"));
        assert!(!valid_name("a\\b"));
        assert!(!valid_name("a;b"));
        assert!(!valid_name(&"a".repeat(NAME_MAX + 1)));
        assert!(valid_name(&"a".repeat(NAME_MAX)));
    }

    #[test]
    fn kinds() {
        assert_eq!(update_kind("Package_for_RollupFix~31bf3856ad364e35~amd64~~26100.10075.1.25", "Update"), UpdateKind::Rollup);
        assert_eq!(update_kind("Package_for_ServicingStack_10248~31bf3856ad364e35~amd64~~26100.10248.1.1", "Update"), UpdateKind::ServicingStack);
        assert_eq!(update_kind("Package_for_DotNetRollup~31bf3856ad364e35~amd64~~26100.1.1", "Update"), UpdateKind::DotNet);
        assert_eq!(update_kind("Package_for_KB1234567~31bf3856ad364e35~amd64~~1.0.1.0", "Security Update"), UpdateKind::Security);
        assert_eq!(update_kind("Package_for_KB5121794~x", "Update"), UpdateKind::Other);
    }
}
