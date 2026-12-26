//! Manual, local inventory snapshots. The output is descriptive only. No app ID, launch
//! command, registry path, operation or consent token crosses the comparison boundary.
use crate::{Error, Result, env::Env};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod capture;
mod compare;
mod files;

pub use compare::{Change, Comparison, Coverage, Kind, Reason, Totals};
pub use files::{Summary, list, remove};

const SCHEMA: u32 = 1;
// shortcut: bound a single local snapshot to 25,000 records and 16 MiB. Add streaming before raising either cap.
const MAX_ROWS: usize = 25_000;
const MAX_BYTES: u64 = 16 * 1024 * 1024;
pub const CHANGED: &str = "SNAPSHOT_CHANGED";
pub const DAMAGED: &str = "SNAPSHOT_DAMAGED";
pub const STORAGE: &str = "SNAPSHOT_STORAGE";
pub const LIMIT: &str = "SNAPSHOT_LIMIT";
pub const SAME: &str = "SNAPSHOT_SAME";

fn invalid() -> Error { Error(DAMAGED.into()) }

/// Each physical registry scope/view and each independent package source has its own coverage.
/// HKCU Software is shared between registry views. Scoop's two scopes are independent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    User,
    Machine64,
    Machine32,
    Store,
    ScoopUser,
    ScoopGlobal,
    Chocolatey,
}

const SOURCES: [Source; 7] = [
    Source::User, Source::Machine64, Source::Machine32, Source::Store,
    Source::ScoopUser, Source::ScoopGlobal, Source::Chocolatey,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Complete,
    Partial,
    Unavailable,
    NotDetected,
}

/// The only per-program fields returned to the frontend.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Label {
    pub name: String,
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    label: Label,
    identity: String,
    location: Option<String>,
    package: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Records {
    status: Status,
    rows: Vec<Entry>,
}

impl Records {
    fn new(status: Status) -> Self { Self { status, rows: Vec::new() } }

    fn unknown(&self, other: &Self) -> bool {
        !matches!((self.status, other.status), (Status::Complete, Status::Complete) | (Status::NotDetected, Status::NotDetected))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Snapshot {
    schema: u32,
    created_ms: u64,
    sources: BTreeMap<Source, Records>,
}

/// Only per-source coverage crosses into diagnostics. No saved file, labels, or fingerprints.
pub(crate) fn totals(env: &Env) -> BTreeMap<Source, Totals> {
    capture::read(env).sources.into_iter().map(|(source, records)| (source, Totals::from(&records))).collect()
}

/// A separate explicit read. No timer, refresh, launch, trace or install operation calls this.
pub fn create(env: &Env) -> Result<Summary> {
    crate::ops::guard(env)?;
    files::save(env, &capture::read(env))
}

/// A single ID shows just that inventory. Two IDs compare in the order chosen by the user.
/// Both are loaded from this instance's store. This never refreshes the installed-program list.
pub fn inspect(env: &Env, before: &str, after: Option<&str>) -> Result<Comparison> {
    if after == Some(before) { return Err(Error(SAME.into())); }
    let left = files::load(env, before)?;
    let right = after.map(|id| files::load(env, id)).transpose()?;
    Ok(compare::between(&left, right.as_ref()))
}

#[cfg(test)]
mod tests;
