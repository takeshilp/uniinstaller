//! Deleting broken startup entries as an operation (docs/startup.md): a Run or RunOnce value, a Startup shortcut, a task or a service whose program
//! file is gone. A child module of `ops`: it reuses the operation store, the item journal, `apply_seen` and `restore_items`; the synthetic app only
//! gives the operation a name and an id, so History, the result screen and the restore work unchanged.
use super::*;
use crate::safety::{W_TARGET_MISSING, tier};
use crate::scan::ev;
use crate::startup::{self, Item};

/// At most this many entries in one operation.
pub const MAX_ENTRIES: usize = 200;

/// The synthetic app: no folder, no sources, no uninstaller.
fn app_for(ms: u64) -> InstalledApp {
    InstalledApp {
        shared_component: false,
        id: format!("{STARTUP_ID}{ms}"),
        key_name: String::new(),
        sources: vec![],
        display_name: "Startup entries".into(),
        display_version: None,
        publisher: None,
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
        manager: None,
    }
}

fn group_of(t: &Target) -> Group {
    match t {
        Target::Path { .. } => Group::Shortcuts,
        Target::Service { .. } | Target::Task { .. } => Group::Services,
        _ => Group::Registry,
    }
}

/// The plan of the given entries: one candidate per entry, judged by `scan::evaluate` against the folder its missing file lay in. The only evidence is
/// that the file is gone (15 points: Weak), so nothing is ever preselected.
fn build_plan(env: &Env, op: &Operation, items: &[Item], old: Option<&Plan>) -> Result<Plan> {
    let (others, unread) = others(env, &op.app)?;
    let anchors = anchors_of(env, &others);
    let mut candidates = Vec::new();
    for it in items {
        let Some(target) = it.del.clone() else { continue };
        let group = group_of(&target);
        let ref_dir = it.e.file.as_deref().and_then(Path::parent).map(Path::to_path_buf);
        let ctx = Ctx { env, app: &op.app, launch: Some(&op.launch), install_dir: None, ref_dir: ref_dir.as_deref(), anchors: &anchors, data_volume: crate::scan::data_volume(env), msi: None, theirs: Default::default() };
        let e = evaluate(&ctx, group, &target);
        let evidence = vec![ev(EvidenceCode::TargetMissing, W_TARGET_MISSING, "the program file of this startup entry no longer exists")];
        let score: i32 = evidence.iter().map(|x| x.points).sum();
        let tier = tier(score, !e.blocks.is_empty());
        candidates.push(Candidate { id: target_key(&target), group, target, size: e.size, evidence, blocks: e.blocks, score, tier, selected: false, ident: e.ident, together: None, needs_rights: false, no_copy: false, volume: None });
    }
    candidates.sort_by_key(|c| (c.group, c.id.clone()));
    let mut plan = Plan {
        schema: SCHEMA,
        created_ms: now_ms().max(op.created_ms),
        app_id: op.app.id.clone(),
        dry_run: false,
        install_dir: None,
        install_dir_status: DirStatus::NotSet {},
        corroborated: false,
        still_running: vec![],
        candidates,
        trace: None,
        other_users: vec![],
        references: None,
        packages_unread: None,
        saves: vec![],
        managers_unread: None,
        lookalikes: vec![],
        mention_ids: None, mentions_cut: None,
    };
    note_unread(&mut plan, unread);
    if let Some(o) = old {
        plan.created_ms = plan.created_ms.max(o.created_ms + 1);
    }
    Ok(plan)
}

/// Starts the deletion of broken startup entries as the page showed them: every id must be in the live list, deletable, with an equal `seen_delete`,
/// else the whole call is refused. The plan is built at once; `apply_seen` then deletes the chosen candidates and `restore_items` brings them back.
pub fn begin_startup(env: &Env, entries: &[SeenEntry]) -> Result<Operation> {
    guard(env)?;
    let _g = lock();
    if entries.is_empty() || entries.len() > MAX_ENTRIES {
        return Err(Error(format!("between 1 and {MAX_ENTRIES} startup entries")));
    }
    let mut ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    ids.sort();
    if ids.windows(2).any(|w| w[0] == w[1]) {
        return Err(Error("the same startup entry twice".into()));
    }
    let items = startup::deletable_items(env, entries)?;
    let mut op = create(env, app_for(now_ms()), Launch { raw: String::new(), exe: PathBuf::new(), args: String::new(), argv: vec![], msi_product: None, package_full_name: None, launcher: None, ..Default::default() }, None, None)?;
    op.startup = Some(StartupDelete { entries: items.iter().map(|i| i.e.id.clone()).collect() });
    // a synthetic run that "finished" at once: nothing offers to start an uninstaller, and the plan is the next step
    op.native = Some(NativeRun { started_ms: op.created_ms, ended_ms: op.created_ms, exit_code: Some(0), ..Default::default() });
    op.entry_after = Some(EntryState::Gone);
    op.plan = Some(build_plan(env, &op, &items, None)?);
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

/// The rescan of a startup operation: the entries it was made for that are still broken, judged again.
pub(super) fn rescan(env: &Env, mut op: Operation) -> Result<Operation> {
    let ids = op.startup.as_ref().map(|s| s.entries.clone()).ok_or_else(|| Error(startup::STARTUP_LOST.into()))?;
    let mut items = Vec::new();
    for id in &ids {
        if let Some(it) = startup::read_one(env, id, true)?.filter(|i| i.e.deletable) {
            items.push(it);
        }
    }
    op.plan = Some(build_plan(env, &op, &items, op.plan.as_ref())?);
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

/// The context folder of one candidate at apply time: where its program file lay (the entry is read again; its file is still the missing one).
pub(super) fn ref_dir(env: &Env, id: &str) -> Option<PathBuf> {
    startup::read_one(env, id, true).ok().flatten().and_then(|i| i.e.file).and_then(|f| f.parent().map(Path::to_path_buf))
}
