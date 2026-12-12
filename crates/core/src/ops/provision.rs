//! Provision operations (docs/provisioned.md): Windows stops installing a package for new users ("deprovision") and, as the undo, installs it for them
//! again. A child module of `ops`: it uses its store, lock and status rules. Nothing here runs against the real system from an agent; every write goes
//! through `msix::provisioned`, whose stand-in the sandbox uses, and the real system is reached only inside the protected store (the helper or an elevated
//! GUI), never from a user store.
use super::*;
use crate::msix::{self, provisioned};

/// The id prefix of the synthetic app of a provision operation: `provision:<family>`.
pub const PROV_ID: &str = "provision:";
pub const PROV_ONLY: &str = "PROV_ONLY";
pub const PROV_OP: &str = "PROV_OP";
pub const PROV_NOT_PROVISIONED: &str = "PROV_NOT_PROVISIONED";
pub const PROV_UNSURE: &str = "PROV_UNSURE";
pub const PROV_NEEDED: &str = "PROV_NEEDED";
pub const PROV_LOSS_UNCONFIRMED: &str = "PROV_LOSS_UNCONFIRMED";
pub const PROV_BUSY: &str = "another Uniinstaller process is changing the list of packages for new users; try again when it finishes";
pub const PROV_NOT_RUN: &str = "PROV_NOT_RUN";
pub const PROV_LATE: &str = "PROV_LATE";
pub const PROV_ALREADY: &str = "PROV_ALREADY";
pub const PROV_UNKNOWN: &str = "PROV_UNKNOWN";
pub const PROV_REPROVISION_FAILED: &str = "PROV_REPROVISION_FAILED";
pub const PROV_UNSUPPORTED: &str = msix::provisioned::PROV_UNSUPPORTED;
pub const PROV_AMBIGUOUS: &str = msix::provisioned::PROV_AMBIGUOUS;

/// Windows' deployment queue cannot be cancelled and can run late; the package timeout (the helper's) and the floor are the same 15 minutes.
// shortcut: PROV_FLOOR and PROV_TIMEOUT are the package values (15 minutes); a deployment that runs later than that is caught by reconcile (`PROV_LATE`), which cannot prove who did it; upgrade: a measured value.
pub const PROV_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);
const PROV_FLOOR_MS: u64 = 15 * 60 * 1000;

/// `provision.lock` of this store: one deprovision, re-provision or package removal at a time across Uniinstaller's own processes (`hold_lock_file`).
// shortcut: the lock serialises Uniinstaller's processes on one store only; a removal or a deployment started by another tool is caught only by the `Status` re-read under the lock; upgrade: none known.
pub(crate) fn prov_lock(env: &Env) -> Result<fs::File> {
    fs::create_dir_all(&env.data_dir)?;
    hold_lock_file(&env.data_dir.join("provision.lock"), PROV_BUSY)
}

/// A real-system provision operation exists only in the protected store (an elevated GUI or the helper), never in a user store: an older build, which
/// ignores `provision`, never reads that store (docs/provisioned.md).
fn store_rule(env: &Env) -> Result<()> {
    if env.sandbox || env.protected { Ok(()) } else { Err(Error(crate::helper::NEEDED.into())) }
}

fn family_of_op(op: &Operation) -> Result<String> {
    op.provision.as_ref().map(|p| p.family.clone()).or_else(|| op.app.id.strip_prefix(PROV_ID).filter(|f| msix::valid_family(f)).map(str::to_string)).ok_or_else(|| Error("this is not a provision operation".into()))
}

fn load_prov(env: &Env, op_id: &str) -> Result<Operation> {
    let op = load(env, op_id)?;
    if is_provision_op(&op) && op.provision.is_some() { Ok(op) } else { Err(Error("this is not a provision operation".into())) }
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// What the dialog needs
// ----------------------------------------------------------------------------------------------------------------------------------------

struct Seen {
    facts: ProvisionFacts,
    app: Option<InstalledApp>,
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// The live facts of a family, with the blocks in the plan's order. `rights` says that the all-users reads may run (the helper, the elevated store, the
/// sandbox); without them the cross-check and the holders stay unread and the answer says so.
fn read_facts(env: &Env, family: &str, rights: bool) -> Result<Seen> {
    if !msix::valid_family(family) {
        return Err(Error("invalid package family name".into()));
    }
    let read = provisioned::read(env)?;
    let entry = read.of_family(family).first().copied().cloned();
    let app = msix::family(env, family)?;
    let pkg = app.as_ref().and_then(|a| a.package.as_ref());
    let mf = entry.as_ref().map(|e| provisioned::manifest_facts(env, e));
    let name = family.split('_').next().unwrap_or(family).to_string();
    let mut f = ProvisionFacts {
        family: family.to_string(),
        full_name: entry.as_ref().map(|e| e.full_name.clone()).unwrap_or_default(),
        bundle: entry.as_ref().is_some_and(|e| e.bundle),
        display_name: app.as_ref().map(|a| a.display_name.clone()).or_else(|| mf.as_ref().and_then(|m| m.display_name.clone())).unwrap_or(name),
        publisher_display: app.as_ref().and_then(|a| a.publisher.clone()).or_else(|| mf.as_ref().and_then(|m| m.publisher_display.clone())),
        provisioned: entry.is_some(),
        in_deprovisioned: read.is_deprovisioned(family),
        installed_for_me: pkg.is_some(),
        signature: pkg.map(|p| p.signature),
        rights,
        ..Default::default()
    };
    // Windows' own list against the registry's, by family: a disagreement is `PROV_UNSURE`, an old Windows is `PROV_UNSUPPORTED`.
    let unsure = if rights {
        match provisioned::windows_families(env) {
            Err(e) if e.0 == PROV_UNSUPPORTED => Some(PROV_UNSUPPORTED.to_string()),
            Err(_) => Some(PROV_UNSURE.to_string()),
            Ok(list) => (list.iter().any(|x| same(x, family)) != entry.is_some()).then(|| PROV_UNSURE.to_string()),
        }
    } else {
        None
    };
    let in_flight = msix::in_flight(family);
    f.warn = crate::safety::provision_warn(family).map(str::to_string).or_else(|| {
        let win32 = matches!(pkg.map(|p| p.signature), Some(PackageSignature::Developer | PackageSignature::Enterprise | PackageSignature::None)) && !f.bundle;
        win32.then(|| crate::safety::PROV_WARN_WIN32.to_string())
    });
    f.block = unsure.or_else(|| {
        let e = entry.as_ref()?;
        if read.is_ambiguous(family) {
            return Some(PROV_AMBIGUOUS.to_string());
        }
        let system_path = e.manifest.to_string_lossy().to_ascii_lowercase().contains(r"\systemapps\");
        if read.is_inbox(family) || system_path || pkg.is_some_and(|p| p.signature == PackageSignature::System) {
            return Some(msix::PKG_SYSTEM.to_string());
        }
        if let Some(code) = crate::safety::provision_read_block(family) {
            // the Windows publisher is a part of Windows; the keep list is `PROV_ESSENTIAL`; a framework comes before the keep list
            if code == msix::PKG_SYSTEM || !(pkg.is_some_and(|p| p.framework) || mf.as_ref().is_some_and(|m| m.framework)) {
                return Some(code.to_string());
            }
        }
        if pkg.is_some_and(|p| p.framework) || mf.as_ref().is_some_and(|m| m.framework) {
            return Some(msix::PKG_FRAMEWORK.to_string());
        }
        // another provisioned entry depends on this family: removing the app for new users would break it
        let mine: Vec<&String> = read.entries.iter().filter(|x| same(&x.family, family)).map(|x| &x.full_name).collect();
        if let Some(dep) = read.entries.iter().find(|x| !same(&x.family, family) && x.depends_on.iter().any(|d| mine.iter().any(|m| same(m, d)))) {
            return Some(format!("{PROV_NEEDED}:{}", dep.family.split('_').next().unwrap_or(&dep.family)));
        }
        if let Some(a) = &app
            && let Ok(Some(code)) = msix::block_code(env, a)
        {
            return Some(code);
        }
        in_flight.then(|| msix::PKG_SERVICING.to_string())
    });
    if rights {
        match provisioned::holders(env, family) {
            Ok(h) => {
                f.nobody = h.users.is_empty() && !h.unknown;
                f.unknown = h.unknown;
                f.staged = h.staged;
                f.users = Some(h.users);
            }
            Err(_) => f.unknown = true,
        }
    } else {
        f.staged = provisioned::staged_by_family(env, family);
    }
    Ok(Seen { facts: f, app })
}

/// The facts for a card or the confirm dialog (`app_id` is `msix:<family>`), read only. `rights` is the caller's: the helper and an elevated protected store
/// pass true, a process without rights passes false and gets registry facts only (`users: None`).
pub fn provision_facts(env: &Env, app_id: &str, rights: bool) -> Result<ProvisionFacts> {
    let family = msix::family_of_id(app_id).ok_or_else(|| Error("not a package id".into()))?;
    let rights = rights && (env.sandbox || env.protected || crate::elevation::is_elevated());
    Ok(read_facts(env, family, rights)?.facts)
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Deprovision
// ----------------------------------------------------------------------------------------------------------------------------------------

fn live_facts(env: &Env, family: &str) -> ProvFacts {
    let (provisioned_now, key) = provisioned::live(env, family).unwrap_or((true, false));
    ProvFacts { at_ms: now_ms(), provisioned: provisioned_now, deprovisioned_key: key, staged: provisioned::staged_by_family(env, family) }
}

fn outcome_of(out: &msix::PackageOutcome) -> ProvOutcome {
    ProvOutcome { hresult: out.hresult, error_text: out.error_text.clone(), activity_id: out.activity_id.clone(), ended_ms: now_ms(), timed_out: out.timed_out || out.stopped, already: false }
}

/// Stops Windows from installing the family for new users (docs/provisioned.md, 2.3). Only in the protected store or a sandbox. Every refusal comes before the
/// intent is saved and creates nothing. `seen_full_name` is the provisioned full name the user saw; `hidden_ok` and `loss_ok` are the user's confirmations
/// (the hidden component, and "Windows may delete the files if nobody has the package").
// shortcut: one family per operation, no batch; upgrade: multi-select as a follow-up item. Whether new users get the app at their first sign-in and whether `Deprovisioned` stops a feature update are Microsoft's documentation, not lab-proven.
pub fn deprovision(env: &Env, app_id: &str, seen_full_name: &str, hidden_ok: bool, loss_ok: bool, opts: &RunOptions) -> Result<Operation> {
    store_rule(env)?;
    guard(env)?;
    let _g = lock();
    let family = msix::family_of_id(app_id).ok_or_else(|| Error("not a package id".into()))?.to_string();
    if !msix::valid_full_name(seen_full_name) {
        return Err(Error("invalid package full name".into()));
    }
    let check = |env: &Env| -> Result<Seen> {
        let seen = read_facts(env, &family, true)?;
        let f = &seen.facts;
        if let Some(b) = f.block.as_deref().filter(|b| matches!(*b, PROV_UNSUPPORTED | PROV_UNSURE | PROV_AMBIGUOUS)) {
            return Err(Error(b.into()));
        }
        if !f.provisioned {
            return Err(Error(PROV_NOT_PROVISIONED.into()));
        }
        if !same(&f.full_name, seen_full_name) {
            return Err(Error(super::package::PKG_CHANGED.into()));
        }
        if let Some(b) = &f.block {
            return Err(Error(b.clone()));
        }
        if seen.app.as_ref().is_some_and(|a| a.hidden.is_some_and(|h| h != HiddenReason::ProvisionedOnly)) && !hidden_ok {
            return Err(Error("a hidden component is uninstalled only after an explicit confirmation".into()));
        }
        Ok(seen)
    };
    check(env)?;
    let _file = prov_lock(env)?;
    // under the lock again: the entry, the full name, the status and the gate may have changed since
    let seen = check(env)?;
    let f = &seen.facts;
    if (f.nobody || f.unknown) && !loss_ok {
        return Err(Error(PROV_LOSS_UNCONFIRMED.into()));
    }
    let started = now_ms();
    let record = Provision {
        family: family.clone(),
        full_name: f.full_name.clone(),
        bundle: f.bundle,
        manifest: provisioned::read(env)?.of_family(&family).first().map(|e| e.manifest.clone()),
        display_name: f.display_name.clone(),
        publisher_display: f.publisher_display.clone(),
        signature: f.signature,
        warn: f.warn.clone(),
        users_installed: f.users.as_ref().map(|u| u.len() as u32),
        nobody: f.nobody,
        unknown: f.unknown,
        in_deprovisioned_before: f.in_deprovisioned,
        hidden_ok,
        loss_ok,
        started_ms: started,
        ..Default::default()
    };
    let app = InstalledApp {
        shared_component: false,
        manager: None,
        id: format!("{PROV_ID}{family}"),
        key_name: family.clone(),
        sources: vec![],
        display_name: f.display_name.clone(),
        display_version: None,
        publisher: f.publisher_display.clone(),
        install_location: None,
        display_icon: None,
        uninstall_string: None,
        quiet_uninstall_string: None,
        modify_path: None,
        install_date: None,
        estimated_size_kb: None,
        windows_installer: false,
        product_code: None,
        per_user: false,
        hidden: None,
        package: None,
    };
    let mut op = create_with(env, app, Launch::default(), None, None, |op| op.provision = Some(record))?;
    if let Some(hook) = &opts.after_intent {
        hook();
    }
    let out = match provisioned::deprovision(env, &family, opts) {
        Ok(o) => o,
        Err(e) => msix::PackageOutcome { hresult: 0x8000_4005, error_text: Some(e.0), ..Default::default() },
    };
    let p = op.provision.as_mut().ok_or_else(|| Error("the provision record is missing".into()))?;
    p.deprovision = Some(outcome_of(&out));
    p.after = Some(live_facts(env, &family));
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Statuses, read only options, reconcile and the undo
// ----------------------------------------------------------------------------------------------------------------------------------------

/// The rows of docs/provisioned.md 2.5, before the generic rules. Pure.
pub(super) fn status(op: &Operation) -> Option<(OpStatus, Option<String>)> {
    let p = op.provision.as_ref()?;
    if let Some(r) = &p.reprovision {
        if r.already {
            return Some((OpStatus::Restored, Some(PROV_ALREADY.into())));
        }
        if r.timed_out {
            return Some((OpStatus::Running, Some(PROV_UNKNOWN.into())));
        }
        if r.hresult == 0 && p.reprovision_after.as_ref().is_some_and(|a| a.provisioned) {
            return Some((OpStatus::Restored, None));
        }
        let why = r.error_text.clone().unwrap_or_else(|| PROV_NOT_RUN.into());
        return Some((OpStatus::Completed, Some(format!("{PROV_REPROVISION_FAILED}: {why}"))));
    }
    if p.reprovision_started_ms.is_some() {
        return Some((OpStatus::Running, Some(PROV_UNKNOWN.into())));
    }
    let Some(d) = &p.deprovision else { return Some((OpStatus::Running, Some(PROV_UNKNOWN.into()))) };
    if d.timed_out {
        return Some((OpStatus::Running, Some(PROV_UNKNOWN.into())));
    }
    let provisioned_after = p.after.as_ref().is_none_or(|a| a.provisioned);
    Some(match (provisioned_after, d.hresult) {
        (false, 0) => (OpStatus::Completed, p.late.then(|| PROV_LATE.to_string())),
        (false, _) => (OpStatus::CompletedWithWarnings, p.late.then(|| PROV_LATE.to_string()).or_else(|| d.error_text.clone())),
        (true, _) => (OpStatus::Failed, Some(d.error_text.clone().unwrap_or_else(|| PROV_NOT_RUN.into()))),
    })
}

/// Whether Windows may still be working on the family: a deployment of ours in flight, or its `Status` says servicing.
fn busy(env: &Env, family: &str) -> bool {
    msix::in_flight(family) || msix::servicing(env, family).unwrap_or(true)
}

/// What the result screen and History need to offer the undo, read live without rights (docs/provisioned.md, 2.3.3). `can_return` is `Yes` when the current
/// user has the family with a readable manifest and `Unknown` otherwise: only the helper's `provision_facts` can say `No`.
// shortcut: without rights `can_return` is `Unknown` unless the current user has the family; only the helper's `provision_facts` can say `No`; upgrade: none needed.
pub fn provision_options(env: &Env, op: &Operation) -> Result<ProvisionOptions> {
    let family = family_of_op(op)?;
    let (provisioned_now, key) = provisioned::live(env, &family)?;
    let mine = msix::family(env, &family)?.and_then(|a| a.package).and_then(|p| p.installed_path).is_some_and(|d| msix::staged(&d));
    Ok(ProvisionOptions { provisioned: provisioned_now, in_deprovisioned: key, can_return: if mine { CanReturn::Yes } else { CanReturn::Unknown } })
}

/// Works out a provision operation whose outcome is not known from the live state (docs/provisioned.md, 2.3.5). Not provisioned any more: it happened
/// (`interrupted`). Still provisioned, nothing in flight, not servicing and older than `PROV_FLOOR`: it did not run (`PROV_NOT_RUN`, not final: a later
/// reconcile that finds the family gone turns it into `Completed`, `late`).
pub fn reconcile_provision(env: &Env, op_id: &str) -> Result<Operation> {
    store_rule(env)?;
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let op = load_prov(env, op_id)?;
    reconcile_locked(env, op)
}

pub(super) fn reconcile_locked(env: &Env, mut op: Operation) -> Result<Operation> {
    let family = family_of_op(&op)?;
    let (now_provisioned, _) = provisioned::live(env, &family)?;
    let now = now_ms();
    let Some(p) = op.provision.as_mut() else { return Ok(op) };
    let before = p.clone();
    let stale = |started: u64| now >= started.saturating_add(PROV_FLOOR_MS) && !busy(env, &family);
    if p.reprovision_started_ms.is_some() && p.reprovision.as_ref().is_none_or(|r| r.timed_out) {
        // an undo whose outcome was never seen
        if now_provisioned {
            p.reprovision = Some(ProvOutcome { ended_ms: now, ..Default::default() });
            p.reprovision_after = Some(live_facts(env, &family));
            p.provisioned_full_name = provisioned::read(env)?.of_family(&family).first().map(|e| e.full_name.clone());
            p.interrupted = true;
        } else if stale(p.reprovision_started_ms.unwrap_or(0)) {
            p.reprovision = Some(ProvOutcome { hresult: 0x8000_4005, error_text: Some(PROV_NOT_RUN.into()), ended_ms: now, ..Default::default() });
            p.reprovision_after = Some(live_facts(env, &family));
        }
    } else if p.reprovision.is_none() {
        if p.deprovision.as_ref().is_none_or(|d| d.timed_out) {
            if !now_provisioned {
                p.deprovision = Some(ProvOutcome { ended_ms: now, ..Default::default() });
                p.after = Some(live_facts(env, &family));
                p.interrupted = true;
            } else if stale(p.started_ms) {
                p.deprovision = Some(ProvOutcome { ended_ms: now, ..Default::default() });
                p.after = Some(live_facts(env, &family));
            }
        } else if !now_provisioned && p.after.as_ref().is_some_and(|a| a.provisioned) {
            // it did not run when we looked, and it is not provisioned now: Windows did it later
            p.after = Some(live_facts(env, &family));
            p.interrupted = true;
            p.late = true;
        }
    }
    if *p != before {
        (op.status, op.status_detail) = overall_status(&op);
        save(env, &op)?;
    }
    Ok(op)
}

/// The start-up sweep (own store): reconciles every provision operation that is not settled. Returns the operations it changed.
pub fn reconcile_provision_all(env: &Env) -> Result<Vec<OpSummary>> {
    store_rule(env)?;
    guard(env)?;
    let mut out = Vec::new();
    let Some(rd) = paths::read_dir_opt(&ops_dir(env))? else { return Ok(out) };
    let mut ids: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|id| valid_op_id(id).is_ok()).collect();
    ids.sort();
    for id in ids {
        let Ok(_g) = lock_op(env, &id) else { continue };
        let Ok(op) = load(env, &id) else { continue };
        if !is_provision_op(&op) || op.provision.is_none() || !matches!(op.status, OpStatus::Running | OpStatus::Failed) {
            continue;
        }
        let before = op.status;
        if let Ok(after) = reconcile_locked(env, op)
            && after.status != before
        {
            out.push(summary(&after));
        }
    }
    Ok(out)
}

/// Installs the package for new users again (the undo), through the same family: `ProvisionPackageForAllUsersAsync` needs the package staged. A family that is
/// provisioned already is never passed to Windows (that would be a clean reprovision that re-offers the app): the record says `already`. Windows' own error
/// (a package off the system volume included) stays with its text (`PROV_REPROVISION_FAILED`); `NOT_STORED` only when the helper's all-users read found no
/// package of the family. Windows may install the app again for users who removed it (docs/provisioned.md, owner question 7).
// shortcut: the undo may make Windows install the app again for users who removed it (documented for a clean re-provision, not lab-proven) and the staged files may be deleted by Windows at any time ("kept for at least N seconds" is all the lab says); the dialog says so; upgrade: none known.
pub fn reprovision(env: &Env, op_id: &str, opts: &RunOptions) -> Result<Operation> {
    store_rule(env)?;
    guard(env)?;
    valid_op_id(op_id)?;
    let _g = lock_op(env, op_id)?;
    let mut op = load_prov(env, op_id)?;
    let family = family_of_op(&op)?;
    {
        let p = op.provision.as_ref().ok_or_else(|| Error("the provision record is missing".into()))?;
        if p.deprovision.is_none() || p.deprovision.as_ref().is_some_and(|d| d.timed_out) || p.reprovision.as_ref().is_some_and(|r| r.already || r.hresult == 0 && !r.timed_out) {
            return Err(Error("this operation cannot be undone now".into()));
        }
        if p.reprovision_started_ms.is_some() && p.reprovision.is_none() {
            return Err(Error("the undo of this operation did not finish; check it again".into()));
        }
    }
    let _file = prov_lock(env)?;
    let (now_provisioned, _) = provisioned::live(env, &family)?;
    if now_provisioned {
        let p = op.provision.as_mut().ok_or_else(|| Error("the provision record is missing".into()))?;
        p.reprovision = Some(ProvOutcome { ended_ms: now_ms(), already: true, ..Default::default() });
        p.reprovision_after = Some(live_facts(env, &family));
        p.provisioned_full_name = provisioned::read(env)?.of_family(&family).first().map(|e| e.full_name.clone());
        (op.status, op.status_detail) = overall_status(&op);
        save(env, &op)?;
        return Ok(op);
    }
    if provisioned::holders(env, &family).is_ok_and(|h| h.staged == Some(false)) {
        return Err(Error(NOT_STORED.into()));
    }
    if busy(env, &family) {
        return Err(Error(msix::PKG_SERVICING.into()));
    }
    {
        let p = op.provision.as_mut().ok_or_else(|| Error("the provision record is missing".into()))?;
        p.reprovision_started_ms = Some(now_ms());
        p.reprovision = None;
        p.reprovision_after = None;
        p.provisioned_full_name = None;
    }
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    if let Some(hook) = &opts.after_intent {
        hook();
    }
    let out = match provisioned::provision(env, &family, opts) {
        Ok(o) => o,
        Err(e) => msix::PackageOutcome { hresult: 0x8000_4005, error_text: Some(e.0), ..Default::default() },
    };
    let after = live_facts(env, &family);
    let full = provisioned::read(env)?.of_family(&family).first().map(|e| e.full_name.clone());
    let p = op.provision.as_mut().ok_or_else(|| Error("the provision record is missing".into()))?;
    p.reprovision = Some(outcome_of(&out));
    p.reprovision_after = Some(after);
    p.provisioned_full_name = full;
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(hresult: u32) -> ProvOutcome {
        ProvOutcome { hresult, error_text: (hresult != 0).then(|| "Windows says no".to_string()), ..Default::default() }
    }

    fn op_with(p: Provision) -> Operation {
        let mut op: Operation = serde_json::from_str(include_str!("../../tests/fixtures/manifest-0.1.1.json")).unwrap();
        op.provision = Some(p);
        op
    }

    fn status_of(p: Provision) -> (OpStatus, Option<String>) {
        status(&op_with(p)).unwrap()
    }

    fn after(provisioned: bool) -> Option<ProvFacts> {
        Some(ProvFacts { provisioned, ..Default::default() })
    }

    /// The rows of docs/provisioned.md 2.5, in order.
    #[test]
    fn provision_status_rows() {
        let base = Provision { family: "A_sbxtest3d8bbw".into(), ..Default::default() };
        let with = |f: &dyn Fn(&mut Provision)| {
            let mut p = base.clone();
            f(&mut p);
            status_of(p)
        };
        // intent, no outcome: running
        assert_eq!(with(&|_| {}).0, OpStatus::Running);
        // outcome 0 and not provisioned: completed; a nonzero code with the family gone: completed with warnings
        assert_eq!(with(&|p| (p.deprovision, p.after) = (Some(done(0)), after(false))), (OpStatus::Completed, None));
        assert_eq!(with(&|p| (p.deprovision, p.after) = (Some(done(5)), after(false))).0, OpStatus::CompletedWithWarnings);
        // still provisioned after the call: failed, with Windows' text, or `PROV_NOT_RUN` when there is none
        assert_eq!(with(&|p| (p.deprovision, p.after) = (Some(done(5)), after(true))), (OpStatus::Failed, Some("Windows says no".into())));
        assert_eq!(with(&|p| (p.deprovision, p.after) = (Some(done(0)), after(true))), (OpStatus::Failed, Some(PROV_NOT_RUN.into())));
        // a call that timed out is not an outcome
        assert_eq!(with(&|p| p.deprovision = Some(ProvOutcome { timed_out: true, ..Default::default() })).0, OpStatus::Running);
        // reconcile found it gone later: completed with the honest note
        assert_eq!(with(&|p| (p.deprovision, p.after, p.late) = (Some(done(0)), after(false), true)), (OpStatus::Completed, Some(PROV_LATE.into())));
        // the undo: intent only, ok, already, failed, timed out
        let undone = |f: &dyn Fn(&mut Provision)| with(&|p| {
            (p.deprovision, p.after) = (Some(done(0)), after(false));
            f(p);
        });
        assert_eq!(undone(&|p| p.reprovision_started_ms = Some(1)).0, OpStatus::Running);
        assert_eq!(undone(&|p| (p.reprovision, p.reprovision_after) = (Some(done(0)), after(true))), (OpStatus::Restored, None));
        assert_eq!(undone(&|p| p.reprovision = Some(ProvOutcome { already: true, ..Default::default() })), (OpStatus::Restored, Some(PROV_ALREADY.into())));
        assert_eq!(undone(&|p| (p.reprovision, p.reprovision_after) = (Some(done(7)), after(false))), (OpStatus::Completed, Some(format!("{PROV_REPROVISION_FAILED}: Windows says no"))));
        assert_eq!(undone(&|p| p.reprovision = Some(ProvOutcome { timed_out: true, ..Default::default() })).0, OpStatus::Running);
        // "ok" without the family provisioned afterwards is not a restore
        assert_eq!(undone(&|p| (p.reprovision, p.reprovision_after) = (Some(done(0)), after(false))).0, OpStatus::Completed);
    }

    #[test]
    fn a_user_store_is_refused_before_anything_is_created() {
        let t = tempfile::tempdir().unwrap();
        let mut env = Env::sandbox(t.path(), "prov_store_rule");
        env.sandbox = false;
        env.protected = false;
        assert_eq!(store_rule(&env).unwrap_err().0, crate::helper::NEEDED);
        assert_eq!(deprovision(&env, "msix:A.B_sbxtest3d8bbw", "A.B_1.0.0.0_x64__sbxtest3d8bbw", false, false, &RunOptions::default()).unwrap_err().0, crate::helper::NEEDED);
        assert_eq!(reprovision(&env, "op-1", &RunOptions::default()).unwrap_err().0, crate::helper::NEEDED);
        assert_eq!(reconcile_provision(&env, "op-1").unwrap_err().0, crate::helper::NEEDED);
        env.protected = true;
        assert!(store_rule(&env).is_ok());
        env.protected = false;
        env.sandbox = true;
        assert!(store_rule(&env).is_ok());
        assert!(!env.data_dir.join("operations").exists());
    }
}
