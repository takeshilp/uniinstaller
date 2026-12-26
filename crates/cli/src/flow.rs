//! The commands (docs/cli.md), over an `Env`, the other store and an optional helper connection, so tests run them in process. Nothing here decides what is
//! acted on from a token file: lists, order, statuses and rows come from the store or a live read; the file only supplies values to compare.
use crate::exit::*;
use crate::select::{self, Confirms};
use crate::seen::Seen;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use uni_core::env::Env;
use uni_core::helper::{self, Client, HelperState, Reply, Request};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::ops::{self, Route};
use uni_core::store::Other;
use uni_core::{batch, now_ms, restore_point};

pub type Launcher = Box<dyn FnMut() -> Result<Client, HelperState>>;

/// Everything a command works on.
pub struct Ctx {
    pub own: Env,
    pub other: Other,
    /// The helper, once started (one per `uni` process).
    pub client: Option<Client>,
    /// Starts the helper on the first need; `Some` only with `--elevate` in a process that is not elevated.
    pub launch: Option<Launcher>,
    /// Stdin is a console: the command may ask instead of needing `--seen`.
    pub console: bool,
    pub ask: Box<dyn FnMut(&str) -> String>,
    /// The first Ctrl+C: stop waiting for the uninstaller (nothing is killed).
    pub stop: Arc<AtomicBool>,
    pub json: bool,
    /// This process has administrator rights (an elevated console).
    pub elevated: bool,
    /// Tests only: the uninstaller's window is not shown.
    pub hidden_windows: bool,
    /// The restore point made for the programs about to be begun here (the helper keeps its own).
    pub points: Option<restore_point::Pending>,
}

#[derive(Default, Debug, Clone)]
pub struct Opts {
    pub ids: Vec<String>,
    pub seen: Option<PathBuf>,
    pub out: Option<PathBuf>,
    pub select: Option<String>,
    /// `--unblock N,M`: the blocked rows to remove anyway (docs/cli.md).
    pub unblock: Option<String>,
    pub quiet: bool,
    pub managers: bool,
    pub hidden_ok: bool,
    pub no_keep_data: bool,
    pub elevate: bool,
    pub json: bool,
    pub retry: bool,
    pub confirm_system: bool,
    pub confirm_reverts: bool,
    pub confirm_no_copy: bool,
    pub restore_point: bool,
}

/// Parses the arguments after the command name; only the flags in `allowed` are accepted (anything else is a usage error).
pub fn parse_opts(args: &[String], allowed: &[&str]) -> R<Opts> {
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if !a.starts_with("--") {
            o.ids.push(a.clone());
            continue;
        }
        if !allowed.contains(&a.as_str()) {
            return Err(usage(format!("unknown option {a}")));
        }
        let mut value = || it.next().cloned().ok_or_else(|| usage(format!("{a} needs a value")));
        match a.as_str() {
            "--seen" => o.seen = Some(value()?.into()),
            "--out" => o.out = Some(value()?.into()),
            "--select" => o.select = Some(value()?),
            "--unblock" => o.unblock = Some(value()?),
            "--quiet" => o.quiet = true,
            "--managers" => o.managers = true,
            "--hidden-ok" => o.hidden_ok = true,
            "--no-keep-data" => o.no_keep_data = true,
            "--elevate" => o.elevate = true,
            "--json" => o.json = true,
            "--retry" => o.retry = true,
            "--confirm-system" => o.confirm_system = true,
            "--confirm-reverts" => o.confirm_reverts = true,
            "--confirm-no-copy" => o.confirm_no_copy = true,
            "--confirm-lookalike" => {} // no longer needed: a look-alike folder is in the default choice (docs/cli.md); the flag is accepted so old scripts run
            "--restore-point" => o.restore_point = true,
            _ => return Err(usage(format!("unknown option {a}"))),
        }
    }
    Ok(o)
}

/// The portable copy's folder could not be shown to be private (docs/portable.md): other accounts may change it, or it is on FAT, exFAT or a share.
const LOCATION_TEXT: &str = "--elevate is not available here: other accounts may change this program's folder (or it is on a network share or a disk without permissions); copy the folder into your profile";

fn state_text(s: &HelperState) -> String {
    match s {
        HelperState::Unavailable { why } if why == "debug" => "--elevate is not available in a debug build outside the sandbox".into(),
        HelperState::Unavailable { why } if why == "location" => LOCATION_TEXT.into(),
        HelperState::Unavailable { why } => format!("--elevate is not available here ({why})"),
        HelperState::Refused {} => "the request for administrator rights was declined".into(),
        HelperState::OtherAccount {} => "the helper started as another account".into(),
        HelperState::StoreBad { path } => format!("the protected folder is not ours or its permissions were changed: {path}"),
        HelperState::Failed { error } if error == "helper of another version" => "helper of another version: reinstall or update Uniinstaller".into(),
        HelperState::Failed { error } => format!("the helper failed: {error}"),
        other => format!("the helper is not available ({other:?})"),
    }
}

fn size(n: u64) -> String {
    match n {
        0 => "-".into(),
        n if n < 1024 => format!("{n} B"),
        n if n < 1 << 20 => format!("{:.1} KB", n as f64 / 1024.0),
        n if n < 1 << 30 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        n => format!("{:.1} GB", n as f64 / 1_073_741_824.0),
    }
}

/// Where a change to an operation runs: a store this process may change (with whether it is the protected one), or through the helper.
// An `Env` is large but lives for one command: boxing it would only add noise.
#[allow(clippy::large_enum_variant)]
pub enum Dest {
    Local(Env, bool),
    Helper,
}

impl Ctx {
    fn say(&self, s: impl AsRef<str>) {
        if self.json { eprintln!("{}", s.as_ref()) } else { println!("{}", s.as_ref()) }
    }

    fn note(&self, s: impl AsRef<str>) {
        eprintln!("{}", s.as_ref());
    }

    fn yes(&mut self, prompt: &str) -> bool {
        matches!((self.ask)(prompt).trim().to_ascii_lowercase().as_str(), "y" | "yes")
    }

    fn json_out(&self, v: &impl serde::Serialize) -> R<()> {
        println!("{}", serde_json::to_string_pretty(v).map_err(|e| fail(ERROR, e.to_string()))?);
        Ok(())
    }

    /// Starts the helper if it is not running and `--elevate` was given; else the answer is "rights are needed".
    fn ensure_helper(&mut self) -> R<()> {
        if self.client.is_some() {
            return Ok(());
        }
        if self.launch.is_none() {
            return Err(from_text(helper::NEEDED));
        }
        self.note("starting the administrator helper (one rights prompt for this run)...");
        let Some(launch) = self.launch.as_mut() else { return Err(from_text(helper::NEEDED)) };
        match launch() {
            Ok(c) => {
                self.client = Some(c);
                Ok(())
            }
            Err(st) => Err(fail(RIGHTS, state_text(&st))),
        }
    }

    fn call(&mut self, req: &Request) -> R<Reply> {
        self.ensure_helper()?;
        let client = self.client.as_mut().ok_or_else(|| from_text(helper::NEEDED))?;
        match client.call(req) {
            Ok(Reply::Error { message }) => Err(from_text(&message)),
            Ok(r) => Ok(r),
            Err(e) => {
                self.client = None;
                Err(fail(ERROR, format!("{}: {e}", helper::LOST)))
            }
        }
    }

    fn op_call(&mut self, req: &Request) -> R<Operation> {
        match self.call(req)? {
            Reply::Op { op } => Ok(protected(*op, true)),
            other => Err(fail(ERROR, format!("unexpected answer of the helper: {other:?}"))),
        }
    }

    pub fn dest(&mut self, op_id: &str) -> R<Dest> {
        Ok(match ops::route(&self.own, &self.other, op_id)? {
            Route::Own => Dest::Local(self.own.clone(), self.own.protected),
            Route::Other => Dest::Local(self.other.env.clone().ok_or_else(|| fail(ERROR, "the other store is not available"))?, self.other.protected),
            Route::Helper => {
                self.ensure_helper()?;
                Dest::Helper
            }
        })
    }

    /// The stored operation and whether its store is the protected one (read only, no helper needed).
    pub fn read_op(&self, op_id: &str) -> R<Operation> {
        let (op, prot) = ops::load_routed(&self.own, &self.other, op_id)?;
        Ok(protected(op, prot))
    }

    fn rights_missing(&self, op: &Operation) -> bool {
        select::rights_missing(self.own.sandbox, self.elevated, op.protected)
    }

    fn restore_point(&mut self, ids: &[String]) -> R<()> {
        if ids.iter().all(|i| i.starts_with(uni_core::msix::ID_PREFIX)) {
            self.note("no restore point: Windows removes Store packages itself, and a restore point does not bring them back");
            return Ok(());
        }
        let point = if self.client.is_some() {
            match self.call(&Request::RestorePoint { app_ids: ids.to_vec() })? {
                Reply::Point { point } => point,
                other => return Err(fail(ERROR, format!("unexpected answer of the helper: {other:?}"))),
            }
        } else {
            let p = restore_point::create(&self.own, ids, restore_point::POINT_WAIT)?;
            self.points = Some(restore_point::Pending::new(ids.to_vec(), p.clone(), now_ms()));
            p
        };
        match point.outcome {
            PointOutcome::Created | PointOutcome::Skipped => {
                self.note(format!("restore point: {:?}", point.outcome));
                Ok(())
            }
            other => Err(refused(format!("no restore point was made ({other:?}); nothing was started. Run without --restore-point to go on"))),
        }
    }

    fn begin(&mut self, app_id: &str, hidden_ok: bool) -> uni_core::Result<Operation> {
        if self.client.is_some() {
            return self.op_call(&Request::Begin { app_id: app_id.into(), hidden_ok }).map_err(|f| uni_core::Error(f.msg));
        }
        let op = ops::begin(&self.own, app_id, hidden_ok)?;
        let op = match restore_point::take(&mut self.points, app_id, now_ms()) {
            Some(p) => ops::note_restore_point(&self.own, &op.id, &p).unwrap_or(op),
            None => op,
        };
        Ok(protected(op, self.own.protected))
    }

    fn native(&mut self, op: &Operation, opts: &RunOptions) -> uni_core::Result<Operation> {
        let fail_text = |f: Fail| uni_core::Error(f.msg);
        if self.client.is_none() {
            return ops::run_confirmed_native(&self.own, op, opts).map(|o| protected(o, self.own.protected));
        }
        // The operation lives in the protected store: the helper removes a package itself; the uninstaller runs here, unelevated, and its result goes back.
        if ops::is_package_op(op) {
            return self.op_call(&Request::RemovePackage { op_id: op.id.clone(), keep_data: opts.keep_data }).map_err(fail_text);
        }
        let run = ops::run_launch_op(&self.own, op, opts)?;
        self.op_call(&Request::Native { op_id: op.id.clone(), run }).map_err(|f| uni_core::Error(format!("{}; the uninstaller ran, but its result was not recorded: {NOT_RECORDED}", f.msg)))
    }
}

const NOT_RECORDED: &str = "the operation stays Running, use forced removal in the window";

fn protected(mut op: Operation, p: bool) -> Operation {
    op.protected = p;
    op
}

// ---------- prepare ----------

fn entry_line(e: &BatchEntry) -> String {
    let p = &e.preview;
    let details = format!("method={:?} quiet={:?} rights={:?} interaction={:?} restart={:?}", p.method, p.quiet, p.rights, p.interaction, p.restart);
    let Some(app) = &e.app else { return format!("{}\t(not in the list)\t{}\t{details}", e.app_id, e.excluded.as_deref().unwrap_or("")) };
    let how = match (&e.launch, &e.excluded) {
        (Some(l), _) => {
            let mut s = if let Some(m) = l.manager.as_ref().filter(|_| e.via_manager) {
                m.display.clone()
            } else if let Some(full) = &l.package_full_name {
                full.clone()
            } else { l.raw.clone() };
            if let Some(q) = l.quiet.as_ref().filter(|_| !e.via_manager) {
                s += &format!("  [quiet: {} {}]", l.exe.display(), q.args);
            }
            s
        }
        (None, Some(why)) => format!("excluded: {why}"),
        (None, None) => "excluded".into(),
    };
    let hidden = app.hidden.map(|h| format!("  [hidden: {h:?}, needs --hidden-ok]")).unwrap_or_default();
    let shared = if app.shared_component { "  [looks like a shared component: other programs may need it]" } else { "" };
    let warning = if p.package_warning { "  [Windows may refuse removal]" } else { "" };
    let manager = p.manager_refused.as_ref().map(|why| format!("  [manager unavailable: {why}]")).unwrap_or_default();
    format!("{}\t{}\t{how}{hidden}{shared}{warning}{manager}\t{details}", e.app_id, app.display_name)
}

fn package_lines(ctx: &Ctx, entries: &[BatchEntry]) -> Vec<String> {
    let mut out = vec![];
    for e in entries.iter().filter(|e| e.launch.is_some()) {
        if let Some(family) = uni_core::msix::family_of_id(&e.app_id) {
            let line = match uni_core::msix::data_folder(&ctx.own, family).filter(|d| uni_core::paths::look(d) == uni_core::paths::Look::Dir) {
                Some(d) => format!("{}: its data folder {} ({}) is kept in the backup unless --no-keep-data", e.app_id, d.display(), size(uni_core::msix::folder_size(&d).unwrap_or(0))),
                None => format!("{}: no data folder", e.app_id),
            };
            out.push(line);
        }
    }
    out
}

pub fn prepare(ctx: &mut Ctx, o: &Opts) -> R<i32> {
    if o.ids.is_empty() {
        return Err(usage("usage: uni prepare <app-id>... [--managers] [--out <file>] [--json]"));
    }
    let entries = batch::prepare(&ctx.own, &o.ids, o.managers);
    for e in &entries {
        ctx.say(entry_line(e));
    }
    for l in package_lines(ctx, &entries) {
        ctx.say(l);
    }
    if !ctx.own.protected && !ctx.own.sandbox && entries.iter().any(|e| e.app.as_ref().is_some_and(|a| !a.per_user) && e.launch.is_some()) {
        ctx.note("machine-wide leftovers need --elevate (on uninstall)");
    }
    if o.json {
        ctx.json_out(&entries)?;
    }
    if let Some(p) = &o.out {
        Seen::prepared(&entries).write(p)?;
    }
    if entries.iter().all(|e| e.launch.is_none()) {
        return Err(refused(batch::NOTHING));
    }
    Ok(if entries.iter().any(|e| e.launch.is_none()) { ATTENTION } else { DONE })
}

// ---------- uninstall ----------

/// The token of `prepare` against fresh entries: the same programs in the same order, each with the same command, route and exclusion.
fn check_prepared(token: &Seen, fresh: &[BatchEntry]) -> R<()> {
    let shown = token.entries.as_deref().ok_or_else(|| refused("the file has no program list"))?;
    let ids = |v: Vec<&str>| v.join(", ");
    if !shown.iter().map(|t| t.app_id.as_str()).eq(fresh.iter().map(|e| e.app_id.as_str())) {
        return Err(refused(format!("the programs differ from the file: it lists [{}], the command line names [{}]", ids(shown.iter().map(|t| t.app_id.as_str()).collect()), ids(fresh.iter().map(|e| e.app_id.as_str()).collect()))));
    }
    if let Some((_, e)) = shown.iter().zip(fresh).find(|(t, e)| !t.matches(e)) {
        return Err(refused(format!("{} changed since it was shown (its command, route or state); run `uni prepare` again", e.app_id)));
    }
    Ok(())
}

pub fn uninstall(ctx: &mut Ctx, o: &Opts) -> R<i32> {
    if o.ids.is_empty() {
        return Err(usage("usage: uni uninstall <app-id>... [--seen <file>] [--quiet] [--managers] [--hidden-ok] [--no-keep-data] [--elevate] [--restore-point] [--json]"));
    }
    let entries = batch::prepare(&ctx.own, &o.ids, o.managers);
    let runnable: Vec<&BatchEntry> = entries.iter().filter(|e| e.launch.is_some()).collect();
    // what was shown
    match &o.seen {
        Some(path) => check_prepared(&Seen::read(path, "prepare")?, &entries)?,
        None if ctx.console => {
            for e in &entries {
                ctx.say(entry_line(e));
            }
            for l in package_lines(ctx, &entries) {
                ctx.say(l);
            }
            if runnable.is_empty() {
                return Err(refused(batch::NOTHING));
            }
            if o.no_keep_data {
                ctx.note("--no-keep-data: the data of Store packages is NOT kept");
            }
            if !ctx.yes(&format!("Uninstall {} program(s) by running their own uninstallers? [y/N] ", runnable.len())) {
                return Err(refused("cancelled"));
            }
        }
        None => return Err(refused("needs --seen <file> (made by `uni prepare <ids> --out <file>`): a script shows first, then acts")),
    }
    if runnable.is_empty() {
        return Err(refused(batch::NOTHING));
    }
    if let Some(h) = runnable.iter().find(|e| e.app.as_ref().is_some_and(|a| a.hidden.is_some())).filter(|_| !o.hidden_ok) {
        return Err(refused(format!("{} is a hidden component (Windows or an installer part): add --hidden-ok if you mean it", h.app_id)));
    }
    let ids: Vec<String> = runnable.iter().map(|e| e.app_id.clone()).collect();
    if o.no_keep_data && ids.iter().any(|i| uni_core::msix::family_of_id(i).is_some()) {
        ctx.note("--no-keep-data: the data of the Store packages in this queue is NOT kept");
    }
    // Every refusal is above: from here on the rights prompt, the restore point and the queue.
    if ctx.launch.is_some() {
        ctx.ensure_helper()?;
    }
    if o.restore_point {
        ctx.restore_point(&ids)?;
    }
    let mut b = batch::create(&ctx.own, &entries, o.quiet, o.managers)?;
    ctx.stop.store(false, Ordering::SeqCst);
    let (stop, stop_after) = (ctx.stop.clone(), AtomicBool::new(false));
    let mut opts = RunOptions { stop: stop.clone(), keep_data: !o.no_keep_data, show_window: !ctx.hidden_windows, poll: std::time::Duration::from_millis(if ctx.hidden_windows { 40 } else { 150 }), ..Default::default() };
    let (quiet, hidden_ok, json) = (o.quiet, o.hidden_ok, ctx.json);
    let env = ctx.own.clone();
    let shared = RefCell::new(&mut *ctx);
    let run = batch::run(
        &env,
        &mut b,
        &stop,
        &stop_after,
        |it| shared.borrow_mut().begin(&it.app_id, hidden_ok),
        |it, op| {
            // a quiet queue runs the quiet command of the items that have one; the others show their own window; a manager item runs the manager's command
            opts.quiet = quiet && !it.via_manager && op.launch.quiet.is_some();
            opts.via_manager = it.via_manager;
            shared.borrow_mut().native(op, &opts)
        },
        |b, current| {
            if let Some(i) = current {
                let line = format!("[{}/{}] {} ...", i + 1, b.items.len(), b.items[i].name);
                if json { eprintln!("{line}") } else { println!("{line}") }
            }
        },
    );
    run?;
    ctx.say(format!("Batch {} (read-only report: uni batch {})", b.id, b.id));
    let mut code = b.stopped.as_ref().map_or(DONE, of_stop);
    for it in &b.items {
        let line = match (&it.skipped, it.status, &it.op_id) {
            (Some(why), _, _) => {
                code = worst(code, ATTENTION);
                format!("{}: skipped: {why}", it.name)
            }
            (None, Some(s), Some(op)) => {
                let read = ctx.read_op(op).ok();
                let still = read.as_ref().is_some_and(|x| x.entry_after == Some(EntryState::Present));
                if let Some(n) = read.as_ref().and_then(restart_note) {
                    ctx.note(n);
                }
                code = worst(code, if still { ATTENTION } else { of_status(s) });
                format!("{}: {s:?}{} ({op})", it.name, if still { ", the program is still installed" } else { "" })
            }
            (None, None, Some(op)) => {
                // when the queue stopped, its own code says why (a restart, a stopped wait, a package whose data cannot be kept)
                if b.stopped.is_none() {
                    code = worst(code, STILL_RUNNING);
                }
                format!("{}: not finished ({op})", it.name)
            }
            _ => format!("{}: not started", it.name),
        };
        ctx.say(line);
    }
    match &b.stopped {
        Some(BatchStop::Failed { error }) if error.starts_with(ops::PKG_KEEP_FAILED) => {
            ctx.note(format!("KEEP_CANT: the data of a package cannot be kept ({error}); nothing of it was removed. Add --no-keep-data to remove it without its data"));
        }
        Some(BatchStop::Failed { error }) => ctx.note(format!("the queue stopped: {error}")),
        Some(s) => ctx.note(format!("the queue stopped: {s:?}")),
        None => {}
    }
    if ctx.json {
        ctx.json_out(&b)?;
    }
    if ctx.console {
        for op in b.items.iter().filter(|i| i.status.is_some()).filter_map(|i| i.op_id.clone()) {
            match review_interactive(ctx, &op) {
                Ok(c) => code = worst(code, c),
                Err(f) => {
                    ctx.note(format!("{op}: {}", f.msg));
                    code = worst(code, f.code);
                }
            }
        }
    } else {
        for op in b.items.iter().filter_map(|i| i.op_id.as_deref()) {
            ctx.note(format!("next: uni review {op} --out plan.json"));
        }
    }
    Ok(code)
}

// ---------- review and apply ----------

fn note_secondary(ctx: &mut Ctx, plan: &Plan, ids: &[String]) {
    let (n, bytes) = select::count_size(plan, ids, |c| c.volume.is_some());
    if n > 0 {
        ctx.say(format!("{n} item(s) ({}) will stay in quarantine on the original drive. Unavailable drives stop the action.", size(bytes)));
    }
}

/// The notes of one plan row (`i` is its index): every block, what a lift would do, the confirmation flags it needs, and the `no copy` and `user data` marks (docs/cli.md).
fn row_notes(i: usize, c: &Candidate, missing: bool, protected: bool, mention_ids: &[String]) -> Vec<String> {
    let mut notes = vec![];
    if select::plan_blocked(c) {
        // every block of the row, then what the apply would do with it (docs/cli.md)
        let why: Vec<String> = c.blocks.iter().map(|b| format!("{:?}: {}", b.code, b.detail)).collect();
        let lift = match select::lift_refusal(c) {
            Some(r) => format!("cannot be removed: {r}"),
            None => format!("remove anyway with --unblock {}", i + 1),
        };
        notes.push(format!("BLOCKED ({}); {lift}", if why.is_empty() { "no reason given".to_string() } else { why.join("; ") }));
    } else if !c.selected && matches!(c.target, Target::RegValue { .. }) && mention_ids.contains(&c.id) {
        notes.push("publisher link unconfirmed, check this value before selecting it by number".into());
    }
    if missing && select::needs_rights_row(c) {
        notes.push(format!("needs administrator rights: {}", select::rights_advice(Some(protected))));
    }
    if select::is_system(&c.target) {
        notes.push("service/task: needs --confirm-system".into());
    }
    if let Some(entries) = uni_core::mentions::list_entries(c) {
        notes.push(format!("remove list entries: {}", entries.join(";")));
    } else if select::is_revert(c) {
        notes.push("revert: needs --confirm-reverts".into());
    }
    if c.volume.is_some() {
        notes.push("quarantine on the original fixed NTFS drive. Restore requires that drive at its original letter".into());
    }
    if c.no_copy {
        notes.push("no copy: another drive, deleted for good and cannot be restored; needs --confirm-no-copy".into());
    }
    if c.evidence.iter().any(|e| e.code == EvidenceCode::UserDataLikely) {
        notes.push("user data: looks like your documents, saves or profile".into());
    }
    if c.group == Group::Lookalike {
        // the rule that named the folder, and the data warning (docs/lookalike-names.md): look at the folder first
        let rule = c.evidence.iter().find(|e| e.code == EvidenceCode::Lookalike).map_or("?", |e| e.detail.as_str());
        notes.push(format!("named like the program, not proven (rule {rule})"));
    }
    notes
}

/// One line when the uninstaller left files for Windows to delete at the next restart (`NativeRun.restart_finishes`) and its exit code did not ask for one.
fn restart_note(op: &Operation) -> Option<String> {
    let n = op.native.as_ref().filter(|n| n.restart_finishes > 0 && !n.reboot_required)?.restart_finishes;
    Some(format!("note: Windows deletes {n} more object(s) of the program only at the next restart; restart the computer (Restart, not Shut down), then search again, or they will show as locked"))
}

fn print_plan(ctx: &Ctx, op: &Operation) {
    let Some(plan) = &op.plan else {
        ctx.say("no plan");
        return;
    };
    let missing = ctx.rights_missing(op);
    let default = select::default_rows(plan, missing, &Confirms { system: false, reverts: false, no_copy: false });
    ctx.say(format!("{} ({}): {:?}; plan {} with {} rows, {} preselected", op.app.display_name, op.id, op.status, plan.created_ms, plan.candidates.len(), default.len()));
    if let Some(n) = restart_note(op) {
        ctx.say(n);
    }
    if let Some(w) = &plan.packages_unread {
        ctx.say(format!("note: Store packages could not be read ({w}); nothing is preselected"));
    }
    if let Some(w) = &plan.managers_unread {
        ctx.say(format!("note: Chocolatey could not be read ({w}); nothing is preselected"));
    }
    if let Some(reason) = &plan.mentions_cut {
        ctx.say(format!("note: incomplete registry search ({reason})"));
    }
    for (i, c) in plan.candidates.iter().enumerate() {
        let notes = row_notes(i, c, missing, op.protected, plan.mention_ids.as_deref().unwrap_or_default());
        ctx.say(format!("{:>3} {} {:?}/{:?}\t{}\t{}\t{}", i + 1, if default.contains(&i) { "*" } else { " " }, c.group, c.tier, size(c.size), select::target_text(&c.target), notes.join("; ")));
    }
    ctx.say("(* = chosen by default; a row that needs a --confirm flag is left out of the default and named when it is applied)");
}

/// The default choice leaves out the preselected rows this process cannot change or that need a `--confirm` flag it does not carry, and says so, one line
/// each: the apply used to try them and end with `ATTENTION`, and a script still sees that code. True when any row was left out. Not for an explicit
/// `--select` or `--retry`.
fn note_skipped(ctx: &Ctx, op: &Operation, plan: &Plan, missing: bool, ok: &Confirms) -> bool {
    let rows = select::skipped(plan, missing, ok);
    for (i, why) in &rows {
        let advice = if why.starts_with("needs administrator") { format!("; {}", select::rights_advice(Some(op.protected))) } else { String::new() };
        ctx.note(format!("row {} skipped: {why}{advice}", i + 1));
    }
    !rows.is_empty()
}

fn print_items(ctx: &Ctx, op: &Operation) {
    use std::collections::BTreeMap;
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for i in &op.items {
        *by.entry(format!("{:?}", i.status)).or_default() += 1;
    }
    ctx.say(format!("{} ({}): {:?}{}; items: {}", op.app.display_name, op.id, op.status, op.status_detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default(), by.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ")));
    for i in op.items.iter().filter(|i| !matches!(i.status, ItemStatus::Removed | ItemStatus::NotFound | ItemStatus::Reverted)) {
        ctx.say(format!("  {:?}\t{}\t{}", i.status, select::target_text(&i.target), i.detail.as_deref().unwrap_or("")));
    }
    if op.items.iter().any(|i| i.status == ItemStatus::Locked) {
        ctx.say(format!("locked items: uni holders {} --out holders.json, then uni close-retry {} --seen holders.json", op.id, op.id));
    }
    if op.status == OpStatus::PendingReboot {
        ctx.say(format!("a restart is needed; after it run: uni review {}", op.id));
    }
    if select::no_copy_items(op) > 0 {
        ctx.say(select::no_copy_line(select::no_copy_items(op)));
    }
    if op.items.iter().any(|i| i.has_backup()) {
        ctx.say(format!("to undo: uni history {} --out op.json, then uni restore {} --seen op.json", op.id, op.id));
    }
}

/// Searches leftovers (writes the plan into the operation, never touches the system).
fn scan(ctx: &mut Ctx, op_id: &str) -> R<Operation> {
    match ctx.dest(op_id)? {
        Dest::Local(env, prot) => Ok(protected(ops::scan_leftovers(&env, op_id)?, prot)),
        Dest::Helper => ctx.op_call(&Request::Scan { op_id: op_id.into() }),
    }
}

pub fn review(ctx: &mut Ctx, o: &Opts) -> R<i32> {
    let id = one_op(o, "uni review <op-id> [--out <file>] [--json] [--elevate]")?;
    let op = scan(ctx, &id)?;
    print_plan(ctx, &op);
    if let Some(p) = &o.out {
        Seen::reviewed(&op).write(p)?;
        ctx.note(format!("wrote {}: apply with `uni apply {id} --seen {}`", p.display(), p.display()));
    }
    if ctx.json {
        ctx.json_out(&op)?;
    }
    Ok(DONE)
}

fn one_op(o: &Opts, usage_line: &str) -> R<String> {
    match o.ids.as_slice() {
        [id] => {
            ops::valid_op_id(id).map_err(|_| usage(format!("`{id}` is not an operation id like op-1700000000000")))?;
            Ok(id.clone())
        }
        _ => Err(usage(format!("usage: {usage_line}"))),
    }
}

/// The apply itself: the plan binding, the chosen ids and the result.
fn apply_ids(ctx: &mut Ctx, op: &Operation, plan_ms: u64, ids: &[String], unblock: &[String]) -> R<Operation> {
    match ctx.dest(&op.id)? {
        Dest::Local(env, prot) => Ok(protected(ops::apply_lifting(&env, &op.id, plan_ms, ids, unblock)?, prot)),
        Dest::Helper => ctx.op_call(&Request::Apply { op_id: op.id.clone(), plan_ms, ids: ids.to_vec(), unblock: unblock.to_vec() }),
    }
}

pub fn apply(ctx: &mut Ctx, o: &Opts) -> R<i32> {
    let id = one_op(o, "uni apply <op-id> --seen <file> [--select default|N,M,...] [--unblock N,M,...] [--retry] [--confirm-system] [--confirm-reverts] [--confirm-no-copy] [--confirm-lookalike (no longer needed)] [--elevate] [--json]")?;
    if o.retry && (o.select.is_some() || o.unblock.is_some()) {
        return Err(usage("--retry cannot be combined with --select or --unblock (a retry takes the lifts its records carry)"));
    }
    let op = ctx.read_op(&id)?;
    let plan = op.plan.as_ref().ok_or_else(|| refused("no plan: run `uni review <op>` first"))?;
    let plan_ms = plan.created_ms;
    match &o.seen {
        Some(path) => {
            let t = Seen::read(path, "review")?;
            if t.op.as_deref() != Some(id.as_str()) {
                return Err(refused(format!("the file was made for {}, not for {id}", t.op.as_deref().unwrap_or("another operation"))));
            }
            if t.plan_ms != Some(plan_ms) {
                return Err(refused(format!("{}; run `uni review {id}` again", ops::PLAN_CHANGED)));
            }
        }
        None if ctx.console => print_plan(ctx, &op),
        None => return Err(refused("needs --seen <file> (made by `uni review <op-id> --out <file>`): a script shows first, then acts")),
    }
    let missing = ctx.rights_missing(&op);
    let default_choice = !o.retry && matches!(o.select.as_deref(), None | Some(select::DEFAULT));
    let ok = Confirms { system: o.confirm_system, reverts: o.confirm_reverts, no_copy: o.confirm_no_copy };
    let skipped = default_choice && note_skipped(ctx, &op, plan, missing, &ok);
    let (ids, unblock) = if o.retry {
        let ids = select::retry_ids(&op, missing);
        if ids.is_empty() {
            return Err(refused("nothing to retry: no item failed in a way a second try can fix"));
        }
        (ids, vec![])
    } else {
        select::apply_ids(plan, o.select.as_deref(), o.unblock.as_deref(), missing, select::rights_advice(Some(op.protected)), &ok)?
    };
    note_secondary(ctx, plan, &ids);
    if o.seen.is_none() && !ctx.yes(&format!("Apply {} item(s)? [y/N] ", ids.len())) {
        return Err(refused("cancelled"));
    }
    // a console run asks once for the rows that were blocked and once for those that cannot be restored
    if o.seen.is_none() && !confirm_risky(ctx, plan, &ids, &unblock) {
        return Err(refused("cancelled"));
    }
    let after = apply_ids(ctx, &op, plan_ms, &ids, &unblock)?;
    print_items(ctx, &after);
    if ctx.json {
        ctx.json_out(&after)?;
    }
    Ok(if skipped { worst(of_status(after.status), ATTENTION) } else { of_status(after.status) })
}

/// The questions of the console flow for rows that were blocked and are lifted, and rows deleted without a copy (the window's dialog); true when nothing needs asking
/// or the user agreed to each.
fn confirm_risky(ctx: &mut Ctx, plan: &Plan, ids: &[String], unblock: &[String]) -> bool {
    let (n, bytes) = select::count_size(plan, ids, |c| unblock.contains(&c.id));
    if n > 0 && !ctx.yes(&format!("{n} blocked item(s) ({}) will be removed anyway, although Uniinstaller judged them not safe to remove. Remove them? [y/N] ", size(bytes))) {
        return false;
    }
    let (n, bytes) = select::count_size(plan, ids, |c| c.no_copy);
    n == 0 || ctx.yes(&format!("{n} item(s) ({}) lie on another drive and are deleted without a copy: they cannot be restored. Delete them? [y/N] ", size(bytes)))
}

/// The console flow after a queue: search, show the numbered plan, ask once, apply the default choice.
fn review_interactive(ctx: &mut Ctx, op_id: &str) -> R<i32> {
    let op = scan(ctx, op_id)?;
    let Some(plan) = op.plan.clone() else { return Ok(DONE) };
    let missing = ctx.rights_missing(&op);
    print_plan(ctx, &op);
    // the questions below stand in for the flags: services and tasks, reverts and no-copy rows each ask on their own
    let yes_all = Confirms { system: true, reverts: true, no_copy: true };
    let skipped = note_skipped(ctx, &op, &plan, missing, &yes_all);
    let ids = select::apply_ids(&plan, None, None, missing, select::rights_advice(Some(op.protected)), &yes_all);
    let Ok((ids, _)) = ids else {
        ctx.note(format!("nothing is chosen by default; choose rows with: uni apply {op_id} --seen plan.json --select N,M"));
        return Ok(if skipped { ATTENTION } else { DONE });
    };
    note_secondary(ctx, &plan, &ids);
    // services and tasks, and values put back, ask separately (the window's two dialogs)
    let (sys, rev, nc) = (
        plan.candidates.iter().any(|c| ids.contains(&c.id) && select::is_system(&c.target)),
        plan.candidates.iter().any(|c| ids.contains(&c.id) && select::is_revert(c)),
        plan.candidates.iter().filter(|c| ids.contains(&c.id) && c.no_copy).count(),
    );
    loop {
        let a = (ctx.ask)(&format!("Apply {} item(s)? [y/N/list] ", ids.len()));
        match a.trim().to_ascii_lowercase().as_str() {
            "list" | "l" => print_plan(ctx, &op),
            "y" | "yes" => break,
            _ => {
                ctx.note(format!("not applied; later: uni review {op_id} --out plan.json, then uni apply {op_id} --seen plan.json"));
                return Ok(DONE);
            }
        }
    }
    if sys && !ctx.yes("The choice includes Windows services or scheduled tasks. Remove them too? [y/N] ")
        || rev && !ctx.yes("The choice puts back old registry values. Do it? [y/N] ")
        || nc > 0 && !ctx.yes(&format!("{nc} item(s) lie on another drive and are deleted without a copy: they cannot be restored. Delete them? [y/N] "))
    {
        ctx.note("not applied");
        return Ok(DONE);
    }
    let after = apply_ids(ctx, &op, plan.created_ms, &ids, &[])?;
    print_items(ctx, &after);
    Ok(if skipped { worst(of_status(after.status), ATTENTION) } else { of_status(after.status) })
}

// ---------- history, restore ----------

/// `uni history <op-id> [--out <file>]`: the operation's restorable items, numbered, and the token file `restore` needs.
pub fn history(ctx: &mut Ctx, o: &Opts) -> R<i32> {
    let id = one_op(o, "uni history <op-id> [--out <file>]")?;
    let op = ctx.read_op(&id)?;
    let rows = select::restorable(&op);
    ctx.say(format!("{} ({}): {:?}; {} item(s) with a recorded backup to check", op.app.display_name, op.id, op.status, rows.len()));
    let r = ops::recovery::describe(&op);
    ctx.say(format!("native: {:?}, exit: {}, last: {:?}, next: {:?}, restart requested: {}, interrupted: {}",
        r.native, r.exit_code.map_or_else(|| "-".into(), |code| code.to_string()), r.last, r.next, r.restart, r.interrupted));
    ctx.say(format!("quarantined: {}, settings: {}, permanent: {}, already absent: {}, locked: {}, unknown: {}, restored: {}",
        r.quarantined, r.captured, r.permanent, r.missing, r.locked, r.unknown, r.restored));
    ctx.say(format!("skipped: {}, failed: {}, partial restore: {}, remaining: {}, conflicts: {}, missing copies: {}, restore failures: {}, interrupted restores: {}",
        r.skipped, r.failed, r.partial, r.remaining, r.conflicts, r.lost, r.restore_failed, r.restoring));
    if select::no_copy_items(&op) > 0 {
        ctx.say(select::no_copy_line(select::no_copy_items(&op)));
    }
    for (i, it) in rows.iter().enumerate() {
        let note = if it.volume_backup.is_some() { " [original drive required]" } else { "" };
        ctx.say(format!("{:>3} {:?}\t{}{note}", i + 1, it.status, select::target_text(&it.target)));
    }
    if let Some(p) = &o.out {
        Seen::history(&op).write(p)?;
        ctx.note(format!("wrote {}: restore with `uni restore {id} --seen {}`", p.display(), p.display()));
    }
    Ok(DONE)
}

pub fn restore(ctx: &mut Ctx, o: &Opts) -> R<i32> {
    let id = one_op(o, "uni restore <op-id> --seen <file> [--select default|N,M,...] [--elevate] [--json]")?;
    let op = ctx.read_op(&id)?;
    let rows = select::restorable(&op);
    if rows.is_empty() {
        return Err(refused(match select::no_copy_items(&op) {
            0 => "nothing can be restored in this operation".to_string(),
            n => select::no_copy_line(n),
        }));
    }
    let chosen: Vec<usize> = match o.select.as_deref() {
        None | Some(select::DEFAULT) => (0..rows.len()).collect(),
        Some(spec) => select::parse_rows(spec, rows.len())?,
    };
    // each chosen row is bound to the record that is stored now; a token that does not hold it is a stale or foreign one
    let items: Vec<SeenItem> = chosen.iter().map(|&i| SeenItem { id: rows[i].candidate_id.clone(), at_ms: rows[i].at_ms }).collect();
    match &o.seen {
        Some(path) => {
            let t = Seen::read(path, "history")?;
            if t.op.as_deref() != Some(id.as_str()) {
                return Err(refused(format!("the file was made for {}, not for {id}", t.op.as_deref().unwrap_or("another operation"))));
            }
            let shown = t.items.unwrap_or_default();
            if let Some(i) = items.iter().find(|i| !shown.iter().any(|(sid, at)| *sid == i.id && *at == i.at_ms)) {
                return Err(refused(format!("{}: item {} changed since it was shown; run `uni history {id} --out` again", ops::RESTORE_CHANGED, i.id)));
            }
        }
        None if ctx.console => {
            ctx.say(format!("{} ({}): restoring {} of {} item(s)", op.app.display_name, op.id, items.len(), rows.len()));
            for &i in &chosen {
                ctx.say(format!("{:>3} {}", i + 1, select::target_text(&rows[i].target)));
            }
            if !ctx.yes("Restore these? [y/N] ") {
                return Err(refused("cancelled"));
            }
        }
        None => return Err(refused("needs --seen <file> (made by `uni history <op-id> --out <file>`): a script shows first, then acts")),
    }
    let after = match ctx.dest(&id)? {
        Dest::Local(env, prot) => protected(ops::restore_items(&env, &id, &items)?, prot),
        Dest::Helper => ctx.op_call(&Request::RestoreItems { op_id: id.clone(), items })?,
    };
    ctx.say(format!("{} ({}): {:?}{}", after.app.display_name, after.id, after.status, after.status_detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default()));
    for i in &after.items {
        if let Some(r) = i.restore {
            ctx.say(format!("  {r:?}\t{}\t{}", select::target_text(&i.target), i.restore_detail.as_deref().unwrap_or("")));
        }
    }
    if ctx.json {
        ctx.json_out(&after)?;
    }
    Ok(of_status(after.status))
}

// ---------- holders, close-retry ----------

fn holders_of(ctx: &mut Ctx, id: &str) -> R<Vec<ItemHolders>> {
    match ctx.dest(id)? {
        Dest::Local(env, _) => Ok(ops::lock_holders(&env, id)?),
        // the helper looks at the holders itself (it sees elevated ones) and keeps the list it showed for the close
        Dest::Helper => match ctx.call(&Request::Holders { op_id: id.into() })? {
            Reply::Holders { items } => Ok(items),
            other => Err(fail(ERROR, format!("unexpected answer of the helper: {other:?}"))),
        },
    }
}

fn flat(items: &[ItemHolders]) -> Vec<Holder> {
    let mut v: Vec<Holder> = items.iter().flat_map(|i| i.holders.clone()).collect();
    v.sort_by_key(|h| (h.pid, h.started));
    v.dedup_by_key(|h| (h.pid, h.started));
    v
}

pub fn holders(ctx: &mut Ctx, o: &Opts) -> R<i32> {
    let id = one_op(o, "uni holders <op-id> [--out <file>] [--json] [--elevate]")?;
    let items = holders_of(ctx, &id)?;
    for it in &items {
        ctx.say(format!("{}: {} file(s), {} folder(s){}", it.candidate_id, it.files, it.folders, it.error.as_ref().map(|e| format!(" ({e})")).unwrap_or_default()));
        for h in &it.holders {
            ctx.say(format!("    pid {}\t{}\t{:?}{}", h.pid, h.name, h.kind, h.block.map(|b| format!("\tNOT CLOSED: {b:?}")).unwrap_or_default()));
        }
        if it.reasons != 0 {
            ctx.say("    only a restart frees this item");
        }
    }
    if let Some(p) = &o.out {
        Seen::holders(&id, flat(&items)).write(p)?;
        ctx.note(format!("wrote {}: close and retry with `uni close-retry {id} --seen {}`", p.display(), p.display()));
    }
    if ctx.json {
        ctx.json_out(&items)?;
    }
    Ok(DONE)
}

pub fn close_retry(ctx: &mut Ctx, o: &Opts) -> R<i32> {
    let id = one_op(o, "uni close-retry <op-id> --seen <file> [--elevate] [--json]")?;
    let path = o.seen.as_ref().ok_or_else(|| refused("needs --seen <file> (made by `uni holders <op-id> --out <file>`): it closes exactly the programs that were shown"))?;
    let t = Seen::read(path, "holders")?;
    if t.op.as_deref() != Some(id.as_str()) {
        return Err(refused(format!("the file was made for {}, not for {id}", t.op.as_deref().unwrap_or("another operation"))));
    }
    // the holders are read again now, in this session (the helper's close needs its own session's list), and must be exactly the ones that were shown
    let items = holders_of(ctx, &id)?;
    let mut shown = t.holders.unwrap_or_default();
    shown.sort_by_key(|h| (h.pid, h.started));
    if flat(&items) != shown {
        return Err(refused("the programs that hold the files changed since they were shown; run `uni holders` again"));
    }
    let pids: Vec<u32> = shown.iter().map(|h| h.pid).collect();
    let closed = match ctx.dest(&id)? {
        Dest::Local(env, prot) => {
            let confirmed = ops::confirmed_holders(Some((id.clone(), items)), &id, pids)?;
            let mut c = ops::close_and_retry(&env, &id, &confirmed)?;
            c.op = protected(c.op, prot);
            c
        }
        Dest::Helper => match ctx.call(&Request::CloseRetry { op_id: id.clone(), pids })? {
            Reply::Closed { closed } => {
                let mut c = *closed;
                c.op = protected(c.op, true);
                c
            }
            other => return Err(fail(ERROR, format!("unexpected answer of the helper: {other:?}"))),
        },
    };
    ctx.say(format!("closed {} program(s), {} still running", closed.closed.len(), closed.still_running.len()));
    for e in [&closed.shutdown_error, &closed.restart_error].into_iter().flatten() {
        ctx.note(e);
    }
    print_items(ctx, &closed.op);
    if ctx.json {
        ctx.json_out(&closed)?;
    }
    Ok(worst(of_status(closed.op.status), if closed.still_running.is_empty() { DONE } else { ATTENTION }))
}

// ---------- the helper's program ----------

/// The `uniinstaller.exe` next to `uni.exe`: a plain file in the same folder, not a link and not a folder.
pub fn helper_exe(dir: &std::path::Path) -> R<PathBuf> {
    use std::os::windows::fs::MetadataExt;
    let p = dir.join("uniinstaller.exe");
    match std::fs::symlink_metadata(&p) {
        Ok(m) if m.is_file() && m.file_attributes() & 0x400 == 0 => Ok(p),
        Ok(_) => Err(fail(RIGHTS, format!("{} is not a plain file: --elevate refuses to start it", p.display()))),
        Err(_) => Err(fail(RIGHTS, format!("{} is missing: --elevate needs the window's program next to uni.exe", p.display()))),
    }
}

/// Write commands refuse the SYSTEM account and session 0 (a deployment tool): HKCU, the profile folders and the per-user store would be SYSTEM's, so a
/// user's programs are invisible and the history is apart.
// shortcut: no deployment-tool mode; upgrade with a measured design for SYSTEM (machine programs only, a machine store).
pub fn service_account(sid: &str, session: u32) -> bool {
    sid == "S-1-5-18" || session == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_table_shows_every_block_and_the_marks() {
        let mut c = Candidate {
            id: "x".into(), group: Group::Data, target: Target::Path { path: "C:\\x".into(), kind: PathKind::Dir }, size: 5,
            evidence: vec![Evidence { code: EvidenceCode::UserDataLikely, points: 0, detail: "saves".into() }],
            blocks: vec![Block { code: BlockCode::OutsideAllowedZone, detail: "first".into(), path: None }, Block { code: BlockCode::SharedWithOtherApp, detail: "second".into(), path: None }],
            score: 0, tier: Tier::Blocked, selected: false, ident: Ident::None {}, together: None, needs_rights: false, no_copy: true, volume: None,
        };
        let text = row_notes(2, &c, false, true, &[]).join(" | ");
        assert!(text.contains("OutsideAllowedZone: first") && text.contains("SharedWithOtherApp: second"), "every block: {text}");
        assert!(text.contains("remove anyway with --unblock 3") && text.contains("no copy:") && text.contains("user data:"), "{text}");
        c.blocks = vec![Block { code: BlockCode::NonCanonicalPath, detail: "odd".into(), path: None }];
        assert!(row_notes(0, &c, false, true, &[]).join(" | ").contains("cannot be removed: its path does not name"), "a block no lift passes");
    }

    #[test]
    fn only_a_manual_registry_mention_has_a_publisher_note() {
        let mut c = Candidate {
            id: "x".into(), group: Group::Registry, size: 0,
            target: Target::RegValue { key: RegPath::new(Hive::Hkcu, View::V64, r"Software\Vendor"), name: "Path".into() },
            evidence: vec![], blocks: vec![], score: 45, tier: Tier::Review, selected: false,
            ident: Ident::None {}, together: None, needs_rights: false, no_copy: false, volume: None,
        };
        let ids = [c.id.clone()];
        assert!(row_notes(0, &c, false, false, &ids).join(" ").contains("publisher link unconfirmed"));
        assert!(row_notes(0, &c, false, false, &[]).is_empty());
        c.selected = true;
        assert!(row_notes(0, &c, false, false, &ids).is_empty());
    }

    #[test]
    fn options_are_closed() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let o = parse_opts(&a(&["HKCU64:X", "--seen", "f.json", "--quiet", "HKCU64:Y"]), &["--seen", "--quiet"]).unwrap();
        assert_eq!((o.ids.len(), o.quiet, o.seen.as_deref().and_then(|p| p.to_str())), (2, true, Some("f.json")));
        assert_eq!(parse_opts(&a(&["--hidden-ok"]), &["--seen"]).unwrap_err().code, 64, "a flag the command does not take");
        assert_eq!(parse_opts(&a(&["--seen"]), &["--seen"]).unwrap_err().code, 64, "a missing value");
        assert_eq!(parse_opts(&a(&["--nope"]), &["--seen"]).unwrap_err().code, 64);
    }

    #[test]
    fn the_location_reason_has_its_own_text() {
        let t = state_text(&HelperState::Unavailable { why: "location".into() });
        assert!(t.contains("copy the folder into your profile") && !t.contains("administrator"), "{t}");
        assert!(state_text(&HelperState::Unavailable { why: "debug".into() }).contains("debug build"));
    }

    #[test]
    fn service_accounts_are_refused() {
        assert!(service_account("S-1-5-18", 1) && service_account("S-1-5-21-1-2-3-1001", 0));
        assert!(!service_account("S-1-5-21-1-2-3-1001", 1));
    }

    #[test]
    fn the_helper_program_is_a_plain_file_next_to_us() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(helper_exe(d.path()).unwrap_err().code, RIGHTS, "missing");
        std::fs::create_dir(d.path().join("uniinstaller.exe")).unwrap();
        assert_eq!(helper_exe(d.path()).unwrap_err().code, RIGHTS, "a folder");
        std::fs::remove_dir(d.path().join("uniinstaller.exe")).unwrap();
        std::fs::write(d.path().join("uniinstaller.exe"), b"x").unwrap();
        assert_eq!(helper_exe(d.path()).unwrap(), d.path().join("uniinstaller.exe"));
        // a junction named like the program is a reparse point, not a plain file
        let other = tempfile::tempdir().unwrap();
        std::fs::remove_file(d.path().join("uniinstaller.exe")).unwrap();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(d.path().join("uniinstaller.exe")).arg(other.path()).output().map(|o| o.status.success()).unwrap_or(false);
        if made {
            assert_eq!(helper_exe(d.path()).unwrap_err().code, RIGHTS, "a junction");
        }
    }
}
