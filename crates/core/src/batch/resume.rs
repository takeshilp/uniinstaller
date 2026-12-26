//! An interrupted queue is evidence, never authority to run stored commands. Only an untouched
//! suffix gets a new preview. The confirmation consumes the parent once, under the queue lock.
use super::*;
use crate::store::Other;
use std::collections::HashMap;

/// Kept by the native UI until the user either confirms this exact preview or leaves it.
pub struct Resume {
    previous: Batch,
}

fn available(env: &Env, other: &Other, b: &Batch) -> Result<()> {
    if !pending(b) || !linked(env, b) {
        return Err(Error(LIST_CHANGED.into()));
    }
    if !summary::project(b, env, other, ops::boot_ms(), false).can_continue {
        return Err(Error(UNRESOLVED.into()));
    }
    Ok(())
}

fn matches_previous(b: &Batch, entries: &[BatchEntry]) -> Result<()> {
    let mut left: HashMap<_, _> = b
        .items
        .iter()
        .filter(|i| summary::untouched(i))
        .map(|i| (&i.app_id, i))
        .collect();
    for e in entries {
        let it = left
            .remove(&e.app_id)
            .ok_or_else(|| Error(LIST_CHANGED.into()))?;
        let (Some(app), Some(launch)) = (&e.app, &e.launch) else {
            return Err(Error(CHANGED.into()));
        };
        if it.name != app.display_name
            || !launch.same_run(&it.launch, b.quiet, it.via_manager)
            || it
                .identity
                .as_ref()
                .is_some_and(|id| identity(app, it.via_manager).as_ref() != Ok(id))
        {
            return Err(Error(CHANGED.into()));
        }
    }
    if !left.is_empty() || entries.is_empty() {
        return Err(Error(LIST_CHANGED.into()));
    }
    Ok(())
}

pub fn prepare_remaining(
    env: &Env,
    other: &Other,
    id: &str,
    ids: &[String],
    managers: bool,
) -> Result<(Resume, Vec<BatchEntry>)> {
    ops::store_guard(env)?;
    let previous = load(env, id)?;
    if summary::writing(env, id)? {
        return Err(Error(RUNNING.into()));
    }
    available(env, other, &previous)?;
    let entries = prepare(env, ids, managers);
    if entries.len() != ids.len() {
        return Err(Error(LIST_CHANGED.into()));
    }
    matches_previous(&previous, &entries)?;
    Ok((Resume { previous }, entries))
}

pub fn continue_from(
    env: &Env,
    other: &Other,
    source: Resume,
    entries: &[BatchEntry],
    quiet: bool,
    managers: bool,
) -> Result<Batch> {
    ops::guard(env)?;
    let _record = record_lock(env, &source.previous.id)?;
    let _queue = queue_lock(env)?;
    let _native = reserve(env)?;
    let mut previous = load(env, &source.previous.id)?;
    if previous != source.previous {
        return Err(Error(LIST_CHANGED.into()));
    }
    available(env, other, &previous)?;
    matches_previous(&previous, entries)?;
    let ids: Vec<_> = entries.iter().map(|e| e.app_id.clone()).collect();
    let live = prepare(env, &ids, managers);
    matches_previous(&previous, &live)?;
    for (a, b) in entries.iter().zip(&live) {
        let (Some(shown), Some(fresh), Some(x), Some(y)) = (&a.app, &b.app, &a.launch, &b.launch)
        else {
            return Err(Error(CHANGED.into()));
        };
        if a.via_manager != b.via_manager
            || a.app_id != b.app_id
            || !x.same_run(y, quiet, a.via_manager)
            || identity(shown, a.via_manager)? != identity(fresh, b.via_manager)?
        {
            return Err(Error(CHANGED.into()));
        }
    }
    // A crash before publishing the backlink leaves only the original prompt usable.
    // Once published, even a stale second window must use the child, never the parent.
    let child = create_record(env, entries, quiet, managers, Some(previous.id.clone()))?;
    previous.continued_by = Some(child.id.clone());
    previous.ended_ms.get_or_insert_with(now_ms);
    previous.stopped.get_or_insert(BatchStop::Interrupted {});
    save(env, &previous)?;
    Ok(child)
}
