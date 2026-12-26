//! Opt-in diagnostics. Construct a new aggregate from typed facts rather than redacting a journal.
//! No application, error, path, command, metadata string or identifier is a report field or map key.
use crate::env::Env;
use crate::model::{HistoryEntry, OpStatus, UpgradeStatus};
use crate::ops::{self, recovery::NativeOutcome};
use crate::snapshots::{self, Source, Status};
use crate::store::Other;
use crate::{Error, Result, paths};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

pub const FAILED: &str = "DIAGNOSTIC_FAILED";
pub const FOLDER: &str = "DIAGNOSTIC_FOLDER";
pub const WRITE: &str = "DIAGNOSTIC_WRITE";
pub const EXISTS: &str = "DIAGNOSTIC_EXISTS";

type Counts = BTreeMap<&'static str, usize>;

fn add(counts: &mut Counts, code: &'static str, n: usize) {
    if n > 0 {
        *counts.entry(code).or_default() += n;
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Build {
    version: String,
    windows: Option<NonZeroU32>,
    architecture: &'static str,
    debug: bool,
    sandbox: bool,
}

#[derive(Serialize)]
struct Coverage {
    status: Status,
    count: Option<usize>,
}

#[derive(Serialize)]
struct Durations {
    inventory: u64,
    history: u64,
}

#[derive(Serialize)]
struct History {
    user: Status,
    protected: Status,
    operations: usize,
    items: usize,
    broken: usize,
    states: Counts,
    upgrades: Counts,
}

impl History {
    fn summarize(rows: &[HistoryEntry], errors: &mut Counts) -> Self {
        let mut h = Self {
            user: Status::Complete,
            protected: Status::Complete,
            operations: 0,
            items: 0,
            broken: 0,
            states: Counts::new(),
            upgrades: Counts::new(),
        };
        for row in rows {
            match row {
                HistoryEntry::Ok { op } => {
                    h.operations += 1;
                    h.items += op.item_count;
                    let state = match op.status {
                        OpStatus::Running => "running",
                        OpStatus::AwaitingReview => "awaitingReview",
                        OpStatus::Completed => "completed",
                        OpStatus::CompletedWithWarnings => "completedWithWarnings",
                        OpStatus::PendingReboot => "pendingReboot",
                        OpStatus::PartiallyCompleted => "partiallyCompleted",
                        OpStatus::Failed => "failed",
                        OpStatus::Restored => "restored",
                        OpStatus::PartiallyRestored => "partiallyRestored",
                    };
                    add(&mut h.states, state, 1);
                    if op.status == OpStatus::Failed {
                        add(errors, "OPERATION_FAILED", 1);
                    }
                    if let Some(r) = &op.recovery {
                        // An arbitrary native exit code is untrusted metadata. Use the core's classification.
                        match r.native {
                            NativeOutcome::Missing => add(errors, "UNINSTALLER_MISSING", 1),
                            NativeOutcome::LaunchFailed => add(errors, "LAUNCH_FAILED", 1),
                            NativeOutcome::OtherExit => add(errors, "UNEXPECTED_EXIT", 1),
                            _ => {}
                        }
                        add(errors, "ITEM_LOCKED", r.locked);
                        add(errors, "ITEM_FAILED", r.failed);
                        add(errors, "RESTORE_FAILED", r.restore_failed);
                        add(errors, "RESTORE_CONFLICT", r.conflicts);
                        add(errors, "BACKUP_LOST", r.lost);
                    }
                }
                HistoryEntry::Broken { protected, .. } => {
                    let status = if *protected {
                        &mut h.protected
                    } else {
                        &mut h.user
                    };
                    if *status == Status::Complete {
                        *status = Status::Partial;
                    }
                    h.broken += 1;
                    add(errors, "MANIFEST_UNREADABLE", 1);
                }
                HistoryEntry::Unavailable { protected, .. } => {
                    let status = if *protected {
                        &mut h.protected
                    } else {
                        &mut h.user
                    };
                    *status = Status::Unavailable;
                    add(errors, "HISTORY_UNAVAILABLE", 1);
                }
                HistoryEntry::Upgrade { up } => {
                    let state = match up.status {
                        UpgradeStatus::Done => "done",
                        UpgradeStatus::Failed => "failed",
                        UpgradeStatus::NotChanged => "notChanged",
                        UpgradeStatus::StillRunning => "stillRunning",
                        UpgradeStatus::Unknown => "unknown",
                    };
                    add(&mut h.upgrades, state, 1);
                    if up.status == UpgradeStatus::Failed {
                        add(errors, "UPGRADE_FAILED", 1);
                    }
                }
            }
        }
        h
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    schema: u32,
    build: Build,
    durations_ms: Durations,
    sources: BTreeMap<Source, Coverage>,
    history: History,
    error_codes: Counts,
}

/// An intermediate read so the window can release its inventory permit before requesting history.
pub struct Inventory {
    counts: BTreeMap<Source, snapshots::Totals>,
    ms: u64,
}

pub fn inventory(env: &Env) -> Inventory {
    let start = Instant::now();
    let counts = snapshots::totals(env);
    Inventory {
        counts,
        ms: start.elapsed().as_millis() as u64,
    }
}

/// An immutable UTF-8 preview. Only this module can construct one. The webview never supplies its bytes.
#[derive(Clone, Serialize)]
#[serde(transparent)]
pub struct Report(String, #[serde(skip)] &'static str);

impl Inventory {
    pub fn preview(
        self,
        env: &Env,
        other: &Other,
        version: [u32; 3],
        windows: u32,
        stop: &AtomicBool,
    ) -> Result<Report> {
        let start = Instant::now();
        let rows = ops::combined_history_while_current(env, other, stop)?;
        let durations_ms = Durations {
            inventory: self.ms,
            history: start.elapsed().as_millis() as u64,
        };
        let [major, minor, patch] = version;
        let build = Build {
            version: format!("{major}.{minor}.{patch}"),
            windows: NonZeroU32::new(windows),
            architecture: std::env::consts::ARCH,
            debug: cfg!(debug_assertions),
            sandbox: env.sandbox,
        };
        let mut error_codes = Counts::new();
        let mut sources = BTreeMap::new();
        for (source, totals) in self.counts {
            let status = totals.status;
            let count = match status {
                Status::Complete => Some(totals.count),
                Status::Partial => {
                    add(&mut error_codes, "SOURCE_PARTIAL", 1);
                    Some(totals.count)
                }
                Status::Unavailable => {
                    add(&mut error_codes, "SOURCE_UNAVAILABLE", 1);
                    None
                }
                Status::NotDetected => None,
            };
            sources.insert(source, Coverage { status, count });
        }
        let history = History::summarize(&rows, &mut error_codes);
        let document = Document {
            schema: 1,
            build,
            durations_ms,
            sources,
            history,
            error_codes,
        };
        serde_json::to_string_pretty(&document)
            .map(|text| Report(text, "diagnostics"))
            .map_err(|_| Error(FAILED.into()))
    }
}

impl Report {
    /// Count identical transitions, discarding row order, names, ids, absolute times and raw settings.
    pub fn startup(history: &crate::startup::History) -> Result<Self> {
        let mut groups = std::collections::BTreeMap::new();
        for row in &history.rows {
            let key = serde_json::to_string(&row.states)?;
            let (_, count) = groups.entry(key).or_insert((&row.states, 0usize));
            *count += 1;
        }
        let transitions: Vec<_> = groups.into_values().map(|(states, count)| {
            serde_json::json!({ "states": states, "count": count })
        }).collect();
        let document = serde_json::json!({
            "schema": 1, "partial": history.partial, "total": history.rows.len(), "startup": transitions,
        });
        Ok(Report(serde_json::to_string_pretty(&document)?, "startup"))
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    /// The native picker supplies a directory. No name, id, account or timestamp from a record is used.
    pub fn save(&self, dir: &Path) -> Result<PathBuf> {
        if !paths::is_local_abs(dir) {
            return Err(Error(FOLDER.into()));
        }
        // shortcut: stop after 100 occupied names. Offer a native name picker if large report collections need it.
        for n in 1..=100 {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!("-{n}")
            };
            let dest = dir.join(format!("uniinstaller-{}{suffix}.json", self.1));
            match paths::write_new_report(&dest, self.0.as_bytes()) {
                Ok(()) => return Ok(dest),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) if e.kind() == ErrorKind::InvalidInput => return Err(Error(FOLDER.into())),
                Err(_) => return Err(Error(WRITE.into())),
            }
        }
        Err(Error(EXISTS.into()))
    }
}
