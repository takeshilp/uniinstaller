//! Deleting browser registry entries as an operation (docs/browser-extensions.md, the manager): an extension key, a Firefox sideload value, a native
//! messaging host key the user picked by hand. A child module of `ops` like `broken`: it reuses the operation store, the item
//! journal, `apply_seen` and `restore_items`; the synthetic app only gives the operation a name and an id.
//!
//! The entry is judged like any other registry candidate (`scan::evaluate`, which skips the program ties for a manager operation and keeps every other
//! block: the policy rules, Windows' own files, the hard blocks). Nothing is ever preselected; the only evidence is that the file is gone.
use super::*;
use crate::browser::{self as bx, list as blist};
use crate::safety::{W_TARGET_MISSING, tier};
use crate::scan::ev;

/// The synthetic app: no folder, no sources, no uninstaller.
pub(crate) fn app_for(ms: u64) -> InstalledApp {
    InstalledApp {
        shared_component: false,
        id: format!("{}{ms}", bx::MANAGER_ID),
        key_name: String::new(),
        sources: vec![],
        display_name: "Browser extension entries".into(),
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

fn empty_launch() -> Launch {
    Launch { raw: String::new(), exe: PathBuf::new(), args: String::new(), argv: vec![], msi_product: None, package_full_name: None, launcher: None, ..Default::default() }
}

/// The blocks of each (group, target) as an apply would judge them now; the list shows them before anything is picked.
pub(crate) fn judge(env: &Env, items: &[(Group, Target)]) -> Result<(Vec<Vec<Block>>, Vec<InstalledApp>)> {
    let app = app_for(now_ms());
    let launch = empty_launch();
    let (others, _) = others(env, &app)?;
    let anchors = anchors_of(env, &others);
    let ctx = Ctx { env, app: &app, launch: Some(&launch), install_dir: None, ref_dir: None, anchors: &anchors, data_volume: crate::scan::data_volume(env), msi: None, theirs: Default::default() };
    let blocks = items.iter().map(|(group, target)| evaluate(&ctx, *group, target).blocks).collect();
    Ok((blocks, others))
}

/// Recheck cross-entry conflicts and management using just the registry. Never read a profile here.
pub(super) fn permissions(env: &Env) -> std::collections::HashMap<String, Vec<Block>> {
    blist::found_all(env, &mut vec![]).into_iter().map(|f| (f.entry.id, f.entry.blocks)).collect()
}

fn build_plan(env: &Env, op: &Operation, refs: &[BrowserRef], old: Option<&Plan>) -> Result<Plan> {
    let (others, unread) = others(env, &op.app)?;
    let anchors = anchors_of(env, &others);
    let mut candidates = Vec::new();
    let mut current = old.map(|_| permissions(env));
    let ctx = Ctx { env, app: &op.app, launch: Some(&op.launch), install_dir: None, ref_dir: None, anchors: &anchors, data_volume: crate::scan::data_volume(env), msi: None, theirs: Default::default() };
    for r in refs {
        let mut e = evaluate(&ctx, r.group, &r.target);
        if e.blocks.is_empty() && let Some(map) = &mut current {
            e.blocks = map.remove(&target_key(&r.target)).unwrap_or_else(|| vec![Block {
                code: BlockCode::Unverifiable, detail: "the browser entry is no longer listed".into(), path: None,
            }]);
        }
        let evidence = if r.weak { vec![ev(EvidenceCode::TargetMissing, W_TARGET_MISSING, "the file this entry names is gone or the key is empty")] } else { vec![] };
        let score: i32 = evidence.iter().map(|x| x.points).sum();
        let tier = tier(score, !e.blocks.is_empty());
        candidates.push(Candidate { id: target_key(&r.target), group: r.group, target: r.target.clone(), size: e.size, evidence, blocks: e.blocks, score, tier, selected: false, ident: e.ident, together: None, needs_rights: false, no_copy: false, volume: None });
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

/// Starts the deletion of registry entries as the page showed them: every id must be in the live list, deletable, with an equal `seen`, else the whole
/// call is refused (`BROWSER_CHANGED`, `BROWSER_REFUSED:<reason>`). The plan is built at once; `apply_seen` then deletes the chosen candidates and
/// `restore_items` brings them back. The page routes by scope. Policies are read only at any level.
pub fn begin_browser(env: &Env, entries: &[SeenEntry]) -> Result<Operation> {
    begin_checked(env, entries, false)
}

/// Check the helper's scope under the operation lock against the same snapshot used to build the plan.
pub(crate) fn begin_browser_machine(env: &Env, entries: &[SeenEntry]) -> Result<Operation> {
    begin_checked(env, entries, true)
}

fn begin_checked(env: &Env, entries: &[SeenEntry], machine: bool) -> Result<Operation> {
    guard(env)?;
    let _g = lock();
    let found = blist::deletable_items(env, entries)?;
    if machine && found.iter().any(|f| !f.entry.needs_admin) {
        return Err(Error(bx::BROWSER_SCOPE.into()));
    }
    let refs: Vec<BrowserRef> = found.iter().map(|f| BrowserRef { target: f.target.clone(), group: f.group, weak: f.entry.state != "ok" }).collect();
    let mut op = create(env, app_for(now_ms()), empty_launch(), None, None)?;
    op.browser = Some(BrowserOp { entries: refs.clone() });
    // a synthetic run that "finished" at once: nothing offers to start an uninstaller, and the plan is the next step
    op.native = Some(NativeRun { started_ms: op.created_ms, ended_ms: op.created_ms, exit_code: Some(0), ..Default::default() });
    op.entry_after = Some(EntryState::Gone);
    op.plan = Some(build_plan(env, &op, &refs, None)?);
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}

/// The rescan of a manager operation: the entries it was made for that still exist, judged again.
pub(super) fn rescan(env: &Env, mut op: Operation) -> Result<Operation> {
    let refs = op.browser.as_ref().map(|b| b.entries.clone()).ok_or_else(|| Error(bx::BROWSER_LOST.into()))?;
    let refs: Vec<BrowserRef> = refs.into_iter().filter(|r| target_exists(env, &r.target)).collect();
    op.plan = Some(build_plan(env, &op, &refs, op.plan.as_ref())?);
    (op.status, op.status_detail) = overall_status(&op);
    save(env, &op)?;
    Ok(op)
}
