//! Sandbox review of registry mentions. A walk is a source of addresses only. The live checks
//! decide the unit, its identity and every file it waits on, both at review and immediately before apply.
use super::places::{Checked, Rules, Unit};
use super::{Ctx, Limits, Walked, current_user_prefix, is_under, phys_of, read_user_roots, spellings, walk};
use crate::env::Env;
use crate::model::*;
use crate::{ops, paths, registry, safety, scan};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::thread::JoinHandle;
use std::time::Duration;

/// No command-line flag, plan field or stored path may opt a real machine into the experiment.
fn base(env: &Env) -> Option<&RegPath> {
    let (_, base) = env.sandbox_scope.as_ref()?;
    (env.sandbox && base.hive == Hive::Hkcu && registry::sandbox_base(&base.path) == Some(base.path.as_str())).then_some(base)
}

fn eligible(env: &Env, op: &Operation) -> bool {
    base(env).is_some()
        && !ops::is_package_op(op)
        && !ops::is_browser_op(op)
        && !ops::is_startup_op(op)
        && !ops::is_provision_op(op)
        && !ops::is_manager_op(op)
        // shortcut: a single picked file is not a folder. Add exact-file rules only after measuring that case.
        && op.forced.as_ref().is_none_or(|f| f.folder.is_some())
}

fn in_scope(env: &Env, dir: &Path) -> bool {
    env.sandbox_scope.as_ref().is_some_and(|(root, _)| paths::is_inside(dir, root))
}

fn allowed_key(env: &Env, u: &Unit, restoring: bool) -> bool {
    base(env).is_some_and(|b| u.key().below(b).is_some())
        && !u.key().path.contains('|')
        && registry::sandbox_record(u.key(), u.name().is_none(), restoring)
}

fn search_for(env: &Env, dir: &Path, recorded: Option<&PathForms>) -> Ctx {
    let (mut forms, ..) = spellings(dir, recorded);
    // Keep an 8.3 spelling only if its existing sandbox prefix still resolves to this fixture.
    // Components below it must correspond one-for-one, even if the program's directory vanished.
    let depth = env.sandbox_scope.as_ref().map_or(0, |(root, _)| root.components().count());
    forms.retain(|f| {
        let p = Path::new(f);
        if p == dir {
            return true;
        }
        let prefix: PathBuf = p.components().take(depth).collect();
        p.components().count() == dir.components().count()
            && env.sandbox_scope.as_ref().is_some_and(|(root, _)| paths::canonical(&prefix).is_ok_and(|v| paths::norm(&v) == paths::norm(root)))
            && p.components().zip(dir.components()).skip(depth).all(|(short, long)| {
                let s = short.as_os_str().to_string_lossy();
                s.eq_ignore_ascii_case(&long.as_os_str().to_string_lossy()) || (s.contains('~') && s.len() <= 12)
            })
    });
    Ctx::for_walk(env, &forms, true)
}

struct Job {
    dir: PathBuf,
    handle: Option<JoinHandle<(Ctx, Walked)>>,
}

impl Job {
    fn start(env: &Env, dir: &Path, recorded: Option<PathForms>) -> Self {
        let (e, d) = (env.clone(), dir.to_path_buf());
        let handle = std::thread::Builder::new().spawn(move || {
            let search = search_for(&e, &d, recorded.as_ref());
            // shortcut: the review walk has a ten-second deadline. Revisit after measuring larger registries.
            let limits = Limits { deadline: Duration::from_secs(10), ..Default::default() };
            let found = walk(&e, &search, &limits, &AtomicBool::new(false), read_user_roots(&e));
            (search, found)
        }).ok();
        Self { dir: dir.into(), handle }
    }
}

pub(crate) struct Review {
    recorded: Option<PathForms>,
    job: Option<Job>,
    pub inventory_unread: bool,
}

impl Review {
    pub(crate) fn start(env: &Env, op: &Operation, guess: Option<&Path>) -> Option<Self> {
        if !eligible(env, op) {
            return None;
        }
        let recorded = op.path_forms.clone();
        let job = guess.filter(|d| in_scope(env, d)).map(|d| Job::start(env, d, recorded.clone()));
        Some(Self { recorded, job, inventory_unread: false })
    }

    /// Guessing is an optimization only. Steam and forced targets first have a folder here.
    pub(crate) fn confirm(mut self, env: &Env, dir: &Path) -> Option<Self> {
        if !in_scope(env, dir) {
            return None;
        }
        if !self.inventory_unread && self.job.as_ref().is_none_or(|j| j.dir != dir) {
            self.job = Some(Job::start(env, dir, self.recorded.take()));
        }
        Some(self)
    }

    pub(crate) fn finish(self, ctx: &scan::Ctx, forced: Option<&Forced>, candidates: &[Candidate]) -> (Vec<Checked>, Option<String>) {
        if self.inventory_unread {
            return (vec![], Some("inventory".into()));
        }
        let Some((mut search, found)) = self.job.and_then(|j| j.handle).and_then(|h| h.join().ok()) else {
            return (vec![], Some("failed".into()));
        };
        search.set_names(ctx.app, forced);
        let rules = Rules::review(ctx, &search, forced.is_some());
        collect(ctx.env, &rules, candidates, found)
    }
}

/// A blocked parent may leave an independently owned value available. A parent which can already be
/// removed, including one only waiting for a file, owns its whole subtree. Never shadow an existing child.
#[derive(Default)]
struct Existing {
    whole: Vec<String>,
    keys: HashSet<String>,
    values: HashSet<(String, String)>,
}

impl Existing {
    fn from_plan(candidates: &[Candidate], prefix: &str) -> Self {
        let mut existing = Self::default();
        for c in candidates {
            match &c.target {
                Target::RegKey { key } => {
                    let p = phys_of(key, prefix);
                    if c.blocks.iter().all(|b| b.code == BlockCode::AppStillInstalled && b.path.is_some()) {
                        existing.whole.push(p.clone());
                    }
                    existing.keys.insert(p);
                }
                Target::RegValue { key, name } | Target::RegRevert { key, name, .. } => {
                    existing.values.insert((phys_of(key, prefix), name.to_lowercase()));
                }
                _ => {}
            }
        }
        existing
    }

    fn overlaps(&self, phys: &str, name: Option<&str>) -> bool {
        if self.whole.iter().any(|k| is_under(phys, k)) {
            return true;
        }
        match name {
            Some(n) => self.values.contains(&(phys.into(), n.to_lowercase())),
            None => self.keys.iter().any(|k| is_under(k, phys)) || self.values.iter().any(|(k, _)| is_under(k, phys)),
        }
    }
}

/// A traced installation can already account for a Run value even without an install folder.
/// Reuse the physical key comparison so an alias cannot show it again as report-only.
pub(crate) fn omit_offered_values(rows: &mut Vec<Reference>, candidates: &[Candidate]) {
    if rows.is_empty() || candidates.is_empty() {
        return;
    }
    let prefix = current_user_prefix();
    let existing = Existing::from_plan(candidates, &prefix);
    rows.retain(|r| !existing.overlaps(&phys_of(&r.key, &prefix), Some(&r.value)));
}

fn collect(env: &Env, rules: &Rules, candidates: &[Candidate], found: Walked) -> (Vec<Checked>, Option<String>) {
    let Walked { acc, cut } = found;
    let mut why = match cut {
        Some(super::Cut::Deadline) => Some("deadline"),
        Some(super::Cut::Keys) => Some("keys"),
        Some(super::Cut::Cancel) => Some("cancel"),
        _ if !read_user_roots(env) => Some("user"),
        _ if acc.root_failed => Some("failed"),
        _ if acc.dropped > 0 => Some("rows"),
        _ if acc.too_deep > 0 => Some("depth"),
        _ => None,
    };
    let prefix = current_user_prefix();
    let existing = Existing::from_plan(candidates, &prefix);
    let mut ids: HashSet<_> = candidates.iter().map(|c| c.id.clone()).collect();
    let mut seen = HashSet::new();
    let mut rows = vec![];
    let cap = Limits::default().rows_total;
    for hit in acc.hits {
        let Ok(unit) = Unit::from_hit(env, &hit) else { continue };
        let phys = phys_of(unit.key(), &prefix);
        if !seen.insert((phys.clone(), unit.name().map(str::to_lowercase)))
            || existing.overlaps(&phys, unit.name())
            || !allowed_key(env, &unit, false)
        {
            continue;
        }
        let Ok(c) = rules.inspect(&unit) else { continue };
        // This section adds new shapes only. Run, file types, trace reverts and the other targeted sections keep their own rules.
        if safety::registry_blocks(env, &c.target).is_empty()
            || matches!(&c.eval.ident, Ident::Key { node } if !valid_tree(node))
        {
            continue;
        }
        if !ids.insert(ops::target_key(&c.target)) {
            continue;
        }
        if rows.len() == cap {
            why.get_or_insert("rows");
            break;
        }
        rows.push(c);
    }
    rows.sort_by_cached_key(|c| ops::target_key(&c.target));
    (rows, why.map(str::to_owned))
}

/// Re-derive the exact target and its identity. An invalid target cannot turn into a hand-liftable block.
pub(crate) fn recheck(ctx: &scan::Ctx, op: &Operation, c: &Candidate, inventory_unread: bool) -> Result<scan::Eval, &'static str> {
    let env = ctx.env;
    let dir = ctx.install_dir.ok_or("no confirmed program folder")?;
    if inventory_unread || !eligible(env, op) || !in_scope(env, dir) || !read_user_roots(env)
        || op.plan.as_ref().is_none_or(|p| p.dry_run || p.app_id != op.app.id)
        || !scan::confirmed_again(ctx, op)
        || c.id != ops::target_key(&c.target)
        || safety::registry_blocks(env, &c.target).is_empty()
    {
        return Err("unverified registry review");
    }
    let unit = Unit::from_target(env, &c.target).ok_or("outside registry review table")?;
    if !allowed_key(env, &unit, false) {
        return Err("registry target outside sandbox or linked");
    }
    let mut search = search_for(env, dir, op.path_forms.as_ref());
    search.set_names(&op.app, op.forced.as_ref());
    let live = Rules::review(ctx, &search, op.forced.is_some()).inspect(&unit)?;
    if live.target != c.target || live.group != c.group {
        return Err("the reviewed registry record changed");
    }
    Ok(live.eval)
}

/// Saving a journal may take longer than the registry operation itself. Compare once more after
/// that save, including the exact names, data and value kinds that would have to be restored.
pub(crate) fn unchanged(t: &Target, backup: &Ident) -> bool {
    match (t, backup) {
        (Target::RegKey { key }, Ident::Key { node }) => registry::sandbox_record(key, true, false)
            && registry::capture(key).is_ok_and(|now| &now == node),
        (Target::RegValue { key, name } | Target::RegRevert { key, name, .. }, Ident::Value { val }) => registry::sandbox_record(key, false, false)
            && registry::read_value(key, name).is_ok_and(|now| &now == val),
        _ => false,
    }
}

/// A list is an edit of one existing variable. It never uses the generic trace revert restore,
/// which cannot merge an intervening user edit. A hand-lifted list has the same checks.
pub(crate) fn restore_list_with(
    env: &Env, t: &Target, backup: &Ident,
    edit: impl FnOnce(&RegPath, &RegVal, &RegVal) -> std::io::Result<bool>,
) -> Option<(RestoreStatus, Option<String>)> {
    let Target::RegRevert { key, name, previous } = t else { return None };
    if !env.sandbox || !env.orphans.env_vars.iter().any(|k| k.same(key)) {
        return None;
    }
    if let Ident::Value { val } = backup
        && val.name == *name
        && Unit::from_target(env, t).is_some_and(|u| allowed_key(env, &u, true))
    {
        return Some(super::places::environment::restore_with(key, val, previous, edit));
    }
    Some((RestoreStatus::Failed, Some("invalid Environment list target or backup".into())))
}

/// A rescan may have replaced the plan. Recovery uses the journalled target and backup, never the current rows.
pub(crate) fn restorable(env: &Env, t: &Target, backup: &Ident) -> bool {
    let Some(u) = Unit::from_target(env, t) else { return false };
    if !allowed_key(env, &u, true) {
        return false;
    }
    match (t, backup) {
        (Target::RegKey { key }, Ident::Key { node }) => key.path.rsplit('\\').next() == Some(&node.name) && valid_tree(node),
        (Target::RegValue { name, .. }, Ident::Value { val }) => val.name == *name,
        _ => false,
    }
}

fn valid_tree(node: &RegNode) -> bool {
    !node.name.is_empty() && !node.name.contains(['\\', '\0', '\u{fffd}'])
        && node.values.iter().all(|v| !v.name.contains(['\0', '\u{fffd}']) && registry::to_regtype(v.kind).is_some())
        && node.keys.iter().all(valid_tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_sandbox_scope_can_integrate_records() {
        let d = tempfile::tempdir().unwrap();
        let mut env = Env::sandbox(d.path(), "mention_scope");
        assert!(base(&env).is_some());
        env.sandbox = false;
        assert!(base(&env).is_none());
        env.sandbox = true;
        let scope = env.sandbox_scope.as_mut().unwrap();
        scope.1 = RegPath::new(Hive::Hkcu, View::V64, "Software");
        assert!(base(&env).is_none());
        env.sandbox_scope = None;
        assert!(base(&env).is_none());
    }

    #[test]
    fn only_the_exact_unit_can_be_restored() {
        let d = tempfile::tempdir().unwrap();
        let env = Env::sandbox(d.path(), "mention_shapes");
        let classes = &env.classes[0];
        let icon = classes.child(r"Acme.File\DefaultIcon");
        let verb = classes.child(r"Directory\shell\Acme");
        for key in [&icon, &verb] {
            assert!(Unit::from_target(&env, &Target::RegKey { key: key.clone() }).is_some());
            assert!(Unit::from_target(&env, &Target::RegKey { key: key.child("command") }).is_none());
        }
        let value = |key: &RegPath, name: &str| Target::RegValue { key: key.clone(), name: name.into() };
        assert!(Unit::from_target(&env, &value(&icon, "")).is_some());
        assert!(Unit::from_target(&env, &value(&icon, "Other")).is_none());
        assert!(Unit::from_target(&env, &value(&verb, "")).is_none());
        assert!(Unit::from_target(&env, &value(&env.software_roots[0].child("Microsoft"), "Other")).is_none());
    }
}
