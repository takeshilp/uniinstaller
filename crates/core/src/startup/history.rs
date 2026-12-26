//! The local journal view and its conditional inverse. A journal entry is evidence, never a command to execute.
use super::*;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HistoryState {
    On,
    Off,
    Automatic,
    Delayed,
    Manual,
    Unknown,
}

impl HistoryState {
    fn from_setting(s: &Setting) -> Self {
        match s {
            Setting::Approved { bytes } => {
                let v = bytes.as_ref().map(|b| RegVal {
                    name: String::new(),
                    kind: 3,
                    data: b.clone(),
                });
                match decode_approved(v.as_ref()).on() {
                    OnOff::On => Self::On,
                    OnOff::Off => Self::Off,
                    OnOff::Unknown => Self::Unknown,
                }
            }
            Setting::Task { enabled: true } => Self::On,
            Setting::Task { enabled: false } => Self::Off,
            Setting::Service {
                start: 2,
                delayed: true,
            } => Self::Delayed,
            Setting::Service { start: 2, .. } => Self::Automatic,
            Setting::Service { start: 3, .. } => Self::Manual,
            _ => Self::Unknown,
        }
    }

    fn is(self, on: bool) -> bool {
        self != Self::Unknown && matches!(self, Self::On | Self::Automatic | Self::Delayed) == on
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HistoryReason {
    Ready,
    Older,
    Changed,
    Missing,
    Blocked,
    Legacy,
    Unfinished,
    Failed,
    Incomplete,
}

/// Only these enums can enter the aggregate export. All free text stays on the local page.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct States {
    pub kind: StartupKind,
    pub scope: Scope,
    pub outcome: Option<ChangeOutcome>,
    pub before: HistoryState,
    pub after: HistoryState,
    pub current: HistoryState,
    pub reason: HistoryReason,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub at_ms: u64,
    pub name: String,
    pub program: String,
    pub protected: bool,
    #[serde(flatten)]
    pub states: States,
    pub undo: Option<StartupUndo>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub rows: Vec<Row>,
    pub partial: bool,
}

pub(super) fn matches_entry(c: &StartupChange, it: &Item) -> bool {
    c.entry == it.e.id
        && entry_name(c.kind, &c.name) == entry_name(c.kind, &it.e.name)
        && c.kind == it.e.kind
        && c.scope == it.e.scope
        && c.command == it.raw
        && c.binding
            .as_ref()
            .is_some_and(|b| check_seen(b).is_ok() && *b == binding(it, &c.before))
}

fn reversible(c: &StartupChange) -> bool {
    if !HistoryState::from_setting(&c.before).is(!c.on)
        || !HistoryState::from_setting(&c.after).is(c.on)
    {
        return false;
    }
    match (c.kind, &c.before, &c.after) {
        (StartupKind::Task, Setting::Task { .. }, Setting::Task { .. }) => true,
        (
            StartupKind::Service,
            Setting::Service { delayed: a, .. },
            Setting::Service { delayed: b, .. },
        ) => a == b,
        (
            StartupKind::Run | StartupKind::Folder,
            Setting::Approved { bytes },
            Setting::Approved { bytes: Some(after) },
        ) => {
            bytes
                .as_ref()
                .is_none_or(|v| matches!(v.first(), Some(2 | 3)))
                && matches!(after.first(), Some(2 | 3))
        }
        _ => false,
    }
}

/// A tie across stores is not an ordering. Later failed and interrupted writes count as newer.
fn latest(records: &[(StartupChange, bool)]) -> HashMap<&str, Option<u64>> {
    let mut last = HashMap::new();
    for (c, _) in records.iter().rev() {
        last.entry(c.entry.as_str())
            .and_modify(|ts| {
                if *ts == Some(c.at_ms) {
                    *ts = None;
                }
            })
            .or_insert(Some(c.at_ms));
    }
    last
}

fn reason(c: &StartupChange, live: Option<&Item>, latest: bool, partial: bool) -> HistoryReason {
    use HistoryReason::*;
    match c.outcome {
        None => return Unfinished,
        Some(ChangeOutcome::Done) => {}
        Some(ChangeOutcome::Changed) => return Changed,
        _ => return Failed,
    }
    if partial {
        return Incomplete;
    }
    if !latest {
        return Older;
    }
    let Some(it) = live else { return Missing };
    if it.e.system || it.e.report_only.is_some() || !it.e.blocks.is_empty() {
        return Blocked;
    }
    if c.binding.is_none() {
        return Legacy;
    }
    if !matches_entry(c, it) || it.setting != c.after || !reversible(c) {
        return Changed;
    }
    Ready
}

fn token(c: &StartupChange, protected: bool, live: &Item) -> Option<StartupUndo> {
    let seen = digest(&[
        &serde_json::to_vec(c).ok()?,
        &[u8::from(protected)],
        live.e.seen.as_bytes(),
    ]);
    check_seen(&seen).ok()?;
    Some(StartupUndo {
        change: c.id.clone(),
        protected,
        seen,
    })
}

/// Also used by the short-lived toast. Never replace the reviewed binding with a fresh one.
pub(super) fn offer(env: &Env, c: &StartupChange, it: &Item) -> Option<StartupUndo> {
    let (records, partial) = snapshot(env, !env.protected);
    let latest = latest(&records).get(c.entry.as_str()) == Some(&Some(c.at_ms));
    if reason(c, Some(it), latest, partial) != HistoryReason::Ready
        || !records
            .iter()
            .any(|(stored, p)| *p == env.protected && stored == c)
    {
        return None;
    }
    token(c, env.protected, it)
}

/// Never display arguments (possibly credentials) when the original program no longer has a live entry.
/// Parse only the stored text, without probing a path suggested by the journal.
fn recorded_program(command: &str) -> Option<String> {
    let (path, how) = program_how(command.lines().next()?, &|_| false)?;
    if matches!(how, How::FirstToken) {
        return None;
    }
    Some(path.file_name()?.to_string_lossy().into_owned())
}

pub fn history(env: &Env) -> History {
    let (records, partial) = snapshot(env, true);
    if records.is_empty() {
        return History {
            partial,
            ..Default::default()
        };
    }
    // Read each relevant source once, even for many switches of the same entry.
    let mut reader = Reader::new(env, None);
    let has = |kind| records.iter().any(|(r, _)| r.kind == kind);
    let (run, folder, task) = (
        has(StartupKind::Run),
        has(StartupKind::Folder),
        has(StartupKind::Task),
    );
    let services: std::collections::BTreeSet<_> = records
        .iter()
        .filter(|(r, _)| r.kind == StartupKind::Service)
        .filter_map(|(r, _)| r.entry.strip_prefix("service:"))
        .filter(|s| !s.is_empty() && !s.contains(['/', '\\']))
        .map(str::to_owned)
        .collect();
    reader.journal = Some(records);
    if run {
        reader.run_items();
    }
    if folder {
        reader.folder_items();
    }
    if task {
        reader.task_items();
    }
    for name in services {
        reader.service_items(Some(&name), true);
    }
    let owners = owners(env);
    let mut items = HashMap::new();
    for it in &reader.out {
        items
            .entry(it.e.id.as_str())
            .and_modify(|v| *v = None)
            .or_insert(Some(it));
    }
    let records = reader.journal.as_deref().unwrap_or_default();
    let last = latest(records);
    let rows = records
        .iter()
        .rev()
        .map(|(c, protected)| {
            let current = items.get(c.entry.as_str()).copied().flatten();
            let latest = last.get(c.entry.as_str()) == Some(&Some(c.at_ms));
            let reason = reason(c, current, latest, partial);
            let undo = current
                .filter(|_| reason == HistoryReason::Ready)
                .and_then(|it| token(c, *protected, it));
            let file = current
                .filter(|it| it.raw == c.command && it.e.scope == c.scope && it.e.kind == c.kind)
                .and_then(|it| it.e.file.as_deref());
            let program = file
                .and_then(|f| owner_of(&owners, f))
                .map(|app| app.name)
                .or_else(|| {
                    file.and_then(Path::file_name)
                        .map(|s| s.to_string_lossy().into_owned())
                })
                .or_else(|| recorded_program(&c.command))
                .unwrap_or_default();
            let states = States {
                kind: c.kind,
                scope: c.scope,
                outcome: c.outcome,
                before: HistoryState::from_setting(&c.before),
                after: HistoryState::from_setting(&c.after),
                current: current
                    .map(|it| HistoryState::from_setting(&it.setting))
                    .unwrap_or(HistoryState::Unknown),
                reason,
            };
            Row {
                at_ms: c.at_ms,
                name: c.name.clone(),
                protected: *protected,
                program,
                states,
                undo,
            }
        })
        .collect();
    History {
        rows,
        partial: partial || !reader.unread.is_empty(),
    }
}

pub fn undo(env: &Env, request: &StartupUndo) -> Result<StartupSet> {
    undo_checked(env, request, false)
}

pub fn undo_machine(env: &Env, change: String, seen: String) -> Result<StartupSet> {
    undo_checked(
        env,
        &StartupUndo {
            change,
            protected: true,
            seen,
        },
        true,
    )
}

fn changed() -> Error {
    Error(format!(
        "{STARTUP_CHANGED}: the change or its entry no longer matches"
    ))
}

/// Check the combined order in the GUI before sending a request across the privilege boundary.
/// The helper independently checks the protected journal and the live machine entry under lock.
pub fn check_undo_order(env: &Env, request: &StartupUndo) -> Result<()> {
    check_seen(&request.seen)?;
    if !valid_change_id(&request.change) {
        return Err(changed());
    }
    reviewed_change(env, request, true).map(|_| ())
}

fn reviewed_change(env: &Env, request: &StartupUndo, both: bool) -> Result<StartupChange> {
    let (records, partial) = snapshot(env, both);
    let (c, _) = records
        .iter()
        .find(|(c, p)| *p == request.protected && c.id == request.change)
        .ok_or_else(changed)?;
    let latest = latest(&records).get(c.entry.as_str()) == Some(&Some(c.at_ms));
    if partial || !latest || c.outcome != Some(ChangeOutcome::Done) {
        return Err(changed());
    }
    Ok(c.clone())
}

fn undo_checked(env: &Env, request: &StartupUndo, machine: bool) -> Result<StartupSet> {
    ops::guard(env)?;
    check_seen(&request.seen)?;
    if request.protected != env.protected || !valid_change_id(&request.change) {
        return Err(changed());
    }
    let _guard = lock_journal(env)?;
    let c = reviewed_change(env, request, !machine)?;
    let it = read_one(env, &c.entry, true)?.ok_or_else(changed)?;
    if machine {
        check_machine(&it)?;
    }
    if reason(&c, Some(&it), true, false) != HistoryReason::Ready
        || token(&c, env.protected, &it).as_ref() != Some(request)
    {
        return Err(changed());
    }
    // This is a new, ordinary journalled switch. Never replay a command or copy old bytes into the registry.
    switch_locked(env, it, !c.on)
}
