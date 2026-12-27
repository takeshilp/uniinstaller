//! Read-only restore preview. Load by store and operation ID, never by a path supplied by a caller.
//! No operation lock (it creates a file), settling, store setup, elevation, journal save or write probe.
use super::*;
use crate::paths::Look;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Ready,
    Conflict,
    Unavailable,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    Clear,
    InPlace,
    CreateParent,
    NeedsParent,
    Merge,
    Swap,
    Occupied,
    ParentGone,
    ParentFile,
    Missing,
    BackupChanged,
    AdminOnly,
    Blocked,
    Package,
    Dependency,
    Helper,
    UserStore,
    ReadOnly,
    Unreadable,
    Unverified,
    VolumeOffline,
    VolumeChanged,
    VolumeUnsafe,
    VolumeParent,
}

type Finding = (State, Reason);
const READY: Finding = (State::Ready, Reason::Clear);
const UNSURE: Finding = (State::Unknown, Reason::Unreadable);
const BLOCKED: Finding = (State::Unavailable, Reason::Blocked);
const OCCUPIED: Finding = (State::Conflict, Reason::Occupied);
const MATCH: Finding = (State::Ready, Reason::InPlace);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub at_ms: u64,
    pub state: State,
    pub reason: Reason,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub rows: Vec<Row>,
    pub needs: Vec<Link>,
    pub uses: Vec<Link>,
}

/// Read with this process's token even if a helper is connected. Only the subsequent explicit restore may use it.
pub fn routed(own: &Env, other: &crate::store::Other, op_id: &str, protected: bool, items: &[SeenItem], connected: bool) -> Result<Check> {
    let (env, actual, helper) = match route(own, other, op_id)? {
        Route::Own => (own, own.protected, false),
        route => {
            (other.env.as_ref().ok_or_else(|| Error("the other store is not available".into()))?, other.protected, matches!(route, Route::Helper))
        }
    };
    if actual != protected {
        return Err(Error(RESTORE_CHANGED.into()));
    }
    let denied = if cfg!(debug_assertions) && !env.sandbox {
        Some(Reason::ReadOnly)
    } else if helper {
        (!connected).then_some(Reason::Helper)
    } else {
        store_guard(env).err().map(|_| Reason::UserStore)
    };
    let op = load_generic(env, op_id)?;
    not_purged(&op)?;
    assess(env, &op, items, denied, actual)
}

// A missing parent can bring another group with it. Expand until stable and expose every addition for consent.
fn assess(env: &Env, op: &Operation, items: &[SeenItem], denied: Option<Reason>, protected: bool) -> Result<Check> {
    let mut chosen = items.to_vec();
    let requested = items.iter().map(|i| i.id.as_str()).collect::<HashSet<_>>();
    let (sel, links) = loop {
        let sel = restore_selection(op, &chosen)?;
        let ids = sel.iter().map(|&i| op.items[i].candidate_id.clone()).collect::<Vec<_>>();
        let links = links_for(env, op, &ids, true);
        let mut have = ids.iter().map(String::as_str).collect::<HashSet<_>>();
        let before = chosen.len();
        for l in &links.needs {
            if have.insert(&l.to) {
                let item = op.items.iter().find(|i| i.candidate_id == l.to).ok_or_else(|| Error(RESTORE_UNKNOWN.into()))?;
                chosen.push(SeenItem { id: l.to.clone(), at_ms: item.at_ms });
            }
        }
        if before == chosen.len() {
            break (sel, links);
        }
    };
    if !requested.iter().all(|id| sel.iter().any(|&i| op.items[i].candidate_id == *id)) {
        return Err(Error(RESTORE_CHANGED.into()));
    }
    let mut edges = links.needs;
    let mut groups = HashMap::new();
    let mut rows = Vec::with_capacity(sel.len());
    let mut by_id = HashMap::new();
    for &idx in &sel {
        let item = &op.items[idx];
        let id = &item.candidate_id;
        by_id.insert(id.as_str(), rows.len());
        let parent = edges.iter().any(|l| l.from == *id);
        let (state, reason) = if let Some(reason) = denied {
            (State::Unavailable, reason)
        } else if !protected && !env.sandbox && needs_admin(op, item) {
            (State::Unavailable, Reason::AdminOnly)
        } else if item.volume_backup.is_some() {
            volume_check(env, op, item, protected, parent)
        } else if matches!(item.target, Target::Path { .. }) {
            path_check(env, op, idx, parent)
        } else {
            settings_check(env, op, item, parent)
        };
        rows.push(Row { id: id.clone(), at_ms: item.at_ms, state, reason });
        if let Some(group) = restore_together(op, idx) {
            let first = groups.entry(group).or_insert_with(|| id.clone());
            if first != id {
                edges.push(Link { from: first.clone(), to: id.clone() });
                edges.push(Link { from: id.clone(), to: first.clone() });
            }
        }
    }
    // Never offer to restore a ready child on its own if an unavailable parent or group peer would be added.
    loop {
        let mut changed = false;
        for l in &edges {
            let from = by_id[l.from.as_str()];
            let to = by_id[l.to.as_str()];
            if rows[from].state == State::Ready && rows[to].state != State::Ready {
                rows[from].state = State::Unavailable;
                rows[from].reason = Reason::Dependency;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    edges.retain(|l| !requested.contains(l.to.as_str()));
    Ok(Check { rows, needs: edges, uses: links.uses })
}

// No elevation can give a helper write access to the user store, even with an active session.
fn needs_admin(op: &Operation, item: &ItemRecord) -> bool {
    match &item.target {
        Target::Service { .. } | Target::Task { .. } | Target::FirewallRule { .. } => true,
        Target::RegKey { key } | Target::RegValue { key, .. } | Target::RegRevert { key, .. } => {
            key.hive == Hive::Hklm || key.path.to_ascii_lowercase().starts_with("software\\policies\\")
        }
        Target::Path { .. } => op.plan.as_ref().is_some_and(|p| p.candidates.iter().any(|c| c.id == item.candidate_id && c.needs_rights)),
    }
}

fn volume_check(env: &Env, op: &Operation, item: &ItemRecord, protected: bool, parent: bool) -> Finding {
    let Target::Path { path, .. } = &item.target else { return BLOCKED };
    let group = restore_group(env, op, &item.candidate_id, path);
    let install = op.plan.as_ref().filter(|p| matches!(p.install_dir_status, DirStatus::Confirmed {})).and_then(|p| p.install_dir.as_deref());
    match volume::check_restore(env, &op.id, item, protected) {
        Ok(volume::Position::Original) => MATCH,
        Ok(volume::Position::Stored) => {
            if restore_block(env, path, group, install, Some(op), item.unblocked_ms.is_some()).is_some() { BLOCKED } else { READY }
        }
        Err(e) => match e.0.as_str() {
            volume::OFFLINE => (State::Unavailable, Reason::VolumeOffline),
            volume::DIFFERENT | volume::UNSUPPORTED => (State::Unavailable, Reason::VolumeChanged),
            volume::UNSAFE => (State::Unavailable, Reason::VolumeUnsafe),
            volume::PARENT if parent => (State::Unknown, Reason::NeedsParent),
            volume::PARENT => (State::Unavailable, Reason::VolumeParent),
            volume::MODIFIED => (State::Unavailable, Reason::BackupChanged),
            volume::OCCUPIED => OCCUPIED,
            volume::MISSING => (State::Unavailable, Reason::Missing),
            _ => UNSURE,
        },
    }
}

fn path_check(env: &Env, op: &Operation, idx: usize, needs_parent: bool) -> Finding {
    let item = &op.items[idx];
    let (Target::Path { path, kind }, Some(q)) = (&item.target, &item.quarantine) else { return BLOCKED };
    let Some(parent) = path.parent() else { return BLOCKED };
    if !paths::is_local_abs(path)
        || !paths::is_local_abs(q)
        || !is_inside(q, &op_dir(env, &op.id).join("q"))
        || !q.parent().is_some_and(is_canonical)
        || item.no_copy.is_some()
    {
        return BLOCKED;
    }
    let package = package::is_data_item(op, idx);
    let group = restore_group(env, op, &item.candidate_id, path);
    let install = op.plan.as_ref().filter(|p| matches!(p.install_dir_status, DirStatus::Confirmed {})).and_then(|p| p.install_dir.as_deref());
    let container = paths::look_link(parent);
    if container == Look::File {
        return (State::Conflict, Reason::ParentFile);
    }
    if container == Look::Unknown {
        return UNSURE;
    }
    if !is_canonical(parent) || restore_block(env, path, group, install, Some(op), item.unblocked_ms.is_some()).is_some() {
        return BLOCKED;
    }
    let source = paths::look_link(q);
    let dest = paths::look_link(path);
    if source == Look::Unknown || dest == Look::Unknown {
        return UNSURE;
    }
    if source == Look::Absent {
        return match dest {
            Look::Absent => (State::Unavailable, Reason::Missing),
            _ => match original_matches(op, item, path) {
                Some(true) => MATCH,
                Some(false) => OCCUPIED,
                None => (State::Unknown, Reason::Unverified),
            },
        };
    }
    if let Some(reason) = payload_problem(item, q) {
        return if reason == PAYLOAD_CHANGED { (State::Unavailable, Reason::BackupChanged) } else { UNSURE };
    }
    if package && package::data_waits(env, op).is_some() {
        return (State::Unavailable, Reason::Package);
    }
    if dest != Look::Absent {
        if package {
            return (State::Ready, Reason::Swap);
        }
        if *kind == PathKind::Dir && source == Look::Dir && dest == Look::Dir && paths::is_real_dir(q) && paths::is_real_dir(path) {
            return merge_check(q, path);
        }
        return OCCUPIED;
    }
    if needs_parent {
        return (State::Ready, Reason::NeedsParent);
    }
    if container == Look::Absent {
        return (State::Ready, Reason::CreateParent);
    }
    READY
}

// Only descend into overlapping real directories. A preview never follows a junction or touches the contents.
fn merge_check(q: &Path, path: &Path) -> Finding {
    let mut work = vec![(q.to_path_buf(), path.to_path_buf())];
    // shortcut: bound directory comparisons in the preview; add cancellation before allowing unbounded trees.
    let mut left = 4096;
    while let Some((src, dst)) = work.pop() {
        let Ok(entries) = fs::read_dir(src) else { return UNSURE };
        for e in entries {
            if left == 0 {
                return (State::Unknown, Reason::Unverified);
            }
            left -= 1;
            let Ok(e) = e else { return UNSURE };
            let target = dst.join(e.file_name());
            match paths::look_link(&target) {
                Look::Absent => {}
                Look::Unknown => return UNSURE,
                Look::Dir if paths::is_real_dir(&e.path()) && paths::is_real_dir(&target) => work.push((e.path(), target)),
                _ => return OCCUPIED,
            }
        }
    }
    (State::Ready, Reason::Merge)
}

fn outcome((status, detail): (RestoreStatus, Option<String>)) -> Finding {
    match status {
        RestoreStatus::Conflict => OCCUPIED,
        RestoreStatus::Restored => MATCH,
        RestoreStatus::Missing => (State::Unavailable, Reason::Missing),
        RestoreStatus::Failed if detail.is_some_and(|s| s.starts_with("blocked: ")) => BLOCKED,
        RestoreStatus::Failed => UNSURE,
    }
}

fn settings_check(env: &Env, op: &Operation, item: &ItemRecord, needs_parent: bool) -> Finding {
    let Some(backup) = &item.reg_backup else { return BLOCKED };
    let t = &item.target;
    match t {
        Target::Service { .. } | Target::Task { .. } => {
            if system_restore_block(env, t, backup).is_some() {
                return BLOCKED;
            }
            let check = match (t, backup) {
                (Target::Service { name }, Ident::Service { node, .. }) => sysobj::check_service_restore(env, name, node),
                (Target::Task { path }, Ident::Task { xml, .. }) => sysobj::check_task_restore(env, path, xml),
                _ => return BLOCKED,
            };
            return check.map_or_else(outcome, |()| READY);
        }
        Target::FirewallRule { .. } => return crate::firewall::check_restore(env, op, t, backup, item.status).map_or_else(outcome, |_| READY),
        Target::RegKey { key } | Target::RegRevert { key, .. } | Target::RegValue { key, .. } if key.hive == Hive::Hku => return BLOCKED,
        _ if crate::browser::touches_policy(env, t) => return BLOCKED,
        _ => {}
    }
    // Compute the live list merge with the same checks, but no editor.
    let mut would_edit = false;
    if let Some(result) = crate::mentions::review::restore_list_with(env, t, backup, |_, _, _| {
        would_edit = true;
        Ok(true)
    }) {
        return if would_edit { (State::Ready, Reason::Merge) } else { outcome(result) };
    }
    if item.unblocked_ms.is_none() && !registry_blocks(env, t).is_empty() && !crate::mentions::review::restorable(env, t, backup) {
        return BLOCKED;
    }
    let missing_parent = if needs_parent { (State::Ready, Reason::NeedsParent) } else { (State::Conflict, Reason::ParentGone) };
    match (t, backup) {
        (Target::RegKey { key }, Ident::Key { node }) => {
            if is_assoc_key(env, key) {
                let parent = RegPath::new(key.hive, key.view, key.path.rsplit_once('\\').map_or("", |(p, _)| p));
                if let Err(e) = registry::open(&parent, winreg::enums::KEY_QUERY_VALUE) {
                    return if e.kind() == ErrorKind::NotFound { missing_parent } else { UNSURE };
                }
            }
            match registry::capture(key) {
                Ok(live) if live == *node => MATCH,
                Ok(_) => OCCUPIED,
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    if needs_parent {
                        missing_parent
                    } else {
                        READY
                    }
                }
                Err(_) => UNSURE,
            }
        }
        (Target::RegValue { key, name }, Ident::Value { val }) if val.name == *name => {
            if let Err(e) = registry::open(key, winreg::enums::KEY_QUERY_VALUE) {
                return if e.kind() == ErrorKind::NotFound { missing_parent } else { UNSURE };
            }
            match registry::read_value(key, name) {
                Ok(live) if registry::same_data(&live, val) => MATCH,
                Ok(_) => OCCUPIED,
                Err(e) if e.kind() == ErrorKind::NotFound => READY,
                Err(_) => UNSURE,
            }
        }
        (Target::RegRevert { key, name, previous }, Ident::Value { val }) if val.name == *name => match registry::read_value(key, name) {
            Ok(live) if registry::same_data(&live, val) => MATCH,
            Ok(live) if registry::same_data(&live, previous) => READY,
            Ok(_) => OCCUPIED,
            Err(e) if e.kind() == ErrorKind::NotFound => missing_parent,
            Err(_) => UNSURE,
        },
        _ => BLOCKED,
    }
}
