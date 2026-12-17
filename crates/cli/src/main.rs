//! The CLI. Read-only: list, show, plan, provisioned (packages Windows installs for new users), startup, sig (signatures), browser, orphans (folders no program refers to), lookalikes (folders named almost like a listed program), mentions (registry mentions of a removed program's folder), history, refs (who references a file or folder), plus sandbox-seed / sandbox-clean (sandbox only). Writing (roadmap 3r, docs/cli.md): prepare, uninstall, review, apply, restore, holders, close-retry.
use std::path::PathBuf;
use uni_core::env::{Env, SANDBOX_VAR};
use uni_core::{inventory, ops, sandbox, store};

fn sandbox_dir() -> Result<PathBuf, String> {
    let v = std::env::var_os(SANDBOX_VAR).ok_or(format!("{SANDBOX_VAR} is not set"))?;
    let p = PathBuf::from(v);
    if !uni_core::paths::is_local_abs(&p) {
        return Err(format!("{SANDBOX_VAR} must be a local absolute path"));
    }
    Ok(p)
}

/// Read-only reports use the same id routing as the GUI, without starting a helper.
fn read_op(env: &Env, id: &str) -> Result<uni_core::model::Operation, String> {
    let (mut op, protected) = ops::load_routed(env, &store::other_reader(env), id).map_err(|e| e.0)?;
    op.protected = protected;
    Ok(op)
}

/// Classify a CSV after the walk. A rescan or apply during the walk invalidates it
/// as a measurement. Reports themselves remain available in all these cases.
// shortcut: the manifest shows state, not when the owner took the sample. Verify the trial log before any system decision.
fn at_review(env: &Env, m: &uni_core::mentions::Mentions) -> bool {
    if env.sandbox || std::env::var_os("UNIINSTALLER_LAB").is_some() || m.op_id.is_empty() || m.plan_ms == 0 {
        return false;
    }
    read_op(env, &m.op_id).is_ok_and(|op| is_review(&op, m.plan_ms))
}

fn is_review(op: &uni_core::model::Operation, plan_ms: u64) -> bool {
    use uni_core::model::{EntryState, OpStatus};
    op.status == OpStatus::AwaitingReview && op.entry_after == Some(EntryState::Gone)
        && op.items.is_empty() && op.verify.is_none() && op.forced.is_none() && op.backup_deleted.is_none()
        && op.plan.as_ref().is_some_and(|p| p.created_ms == plan_ms && p.mention_ids.is_none()
            && p.packages_unread.is_none() && p.managers_unread.is_none() && p.still_running.is_empty())
        && op.native.as_ref().is_some_and(|n| !n.uninstaller_missing && !n.timed_out && !n.stopped_by_user && n.launch_error.is_none())
}

/// The commands that act (docs/cli.md): their own exit codes, their own errors.
fn write_command(cmd: &str, rest: &[String]) -> i32 {
    use uni_cli::exit::{Fail, R, RIGHTS, fail};
    use uni_cli::flow::{self, Ctx};
    let go = || -> R<i32> {
        let allowed: &[&str] = match cmd {
            "prepare" => &["--managers", "--out", "--json"],
            "uninstall" => &["--seen", "--quiet", "--managers", "--hidden-ok", "--no-keep-data", "--elevate", "--json", "--restore-point"],
            "review" => &["--out", "--json", "--elevate"],
            "apply" => &["--seen", "--select", "--unblock", "--retry", "--confirm-system", "--confirm-reverts", "--confirm-no-copy", "--confirm-lookalike", "--elevate", "--json"],
            "restore" => &["--seen", "--select", "--elevate", "--json"],
            "holders" => &["--out", "--json", "--elevate"],
            "close-retry" => &["--seen", "--elevate", "--json"],
            _ => &["--out"], // history <op-id> --out
        };
        let o = flow::parse_opts(rest, allowed)?;
        let writes = cmd != "prepare" && cmd != "history" && cmd != "holders";
        if writes && flow::service_account(&uni_core::elevation::user_sid().unwrap_or_default(), uni_core::elevation::session().unwrap_or(1)) {
            return Err(fail(RIGHTS, "this command does not run as SYSTEM or in session 0: the programs, the profile and the history would be SYSTEM's (run it as the user)"));
        }
        let base = Env::from_process_env().map_err(|e| fail(2, e.0))?;
        let (own, other, store_error) = uni_core::store::stores(base);
        if let Some(e) = store_error {
            eprintln!("note: the protected folder could not be opened ({e}); only the user store is used");
        }
        let elevated = uni_core::elevation::is_elevated();
        let launch: Option<flow::Launcher> = if o.elevate && !elevated {
            let exe = std::env::current_exe().map_err(|e| fail(RIGHTS, e.to_string()))?;
            let helper = flow::helper_exe(exe.parent().ok_or_else(|| fail(RIGHTS, "uni.exe has no folder"))?)?;
            let for_env = own.clone();
            Some(Box::new(move || uni_core::helper::launch(&helper, &for_env, env!("CARGO_PKG_VERSION"))))
        } else {
            None
        };
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        uni_cli::term::stop_on_ctrl_c(stop.clone());
        let mut ctx = Ctx {
            own,
            other,
            client: None,
            launch,
            console: uni_cli::term::stdin_is_console(),
            ask: Box::new(uni_cli::term::ask),
            stop,
            json: o.json,
            elevated,
            hidden_windows: false,
            points: None,
        };
        match cmd {
            "prepare" => flow::prepare(&mut ctx, &o),
            "uninstall" => flow::uninstall(&mut ctx, &o),
            "review" => flow::review(&mut ctx, &o),
            "apply" => flow::apply(&mut ctx, &o),
            "restore" => flow::restore(&mut ctx, &o),
            "holders" => flow::holders(&mut ctx, &o),
            "close-retry" => flow::close_retry(&mut ctx, &o),
            _ => flow::history(&mut ctx, &o),
        }
    };
    match go() {
        Ok(code) => code,
        Err(Fail { code, msg }) => {
            eprintln!("error: {msg}");
            code
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    match cmd {
        "sandbox-seed" => {
            let dir = sandbox_dir()?;
            let env = sandbox::seed(&dir, "sandbox").map_err(|e| e.0)?;
            sandbox::seed_who(&env).map_err(|e| e.0)?;
            sandbox::seed_packages(&env).map_err(|e| e.0)?;
            sandbox::seed_provisioned(&env).map_err(|e| e.0)?;
            sandbox::seed_steam(&env).map_err(|e| e.0)?;
            sandbox::seed_startup(&env).map_err(|e| e.0)?;
            sandbox::seed_browser(&env).map_err(|e| e.0)?;
            sandbox::seed_quiet(&env).map_err(|e| e.0)?;
            sandbox::seed_managers(&env).map_err(|e| e.0)?;
            sandbox::seed_orphans(&env).map_err(|e| e.0)?;
            sandbox::seed_mentions(&env).map_err(|e| e.0)?;
            println!("sandbox seeded at {}", dir.display());
        }
        "sandbox-clean" => {
            let dir = sandbox_dir()?;
            sandbox::clean(&dir, "sandbox").map_err(|e| e.0)?;
            println!("sandbox cleaned: {}", dir.display());
        }
        "list" => {
            let env = Env::from_process_env().map_err(|e| e.0)?;
            let hidden = args.iter().any(|a| a == "--hidden");
            let apps = inventory::list_apps(&env, hidden).map_err(|e| e.0)?;
            if args.iter().any(|a| a == "--json") {
                println!("{}", serde_json::to_string_pretty(&apps).map_err(|e| e.to_string())?);
            } else if args.iter().any(|a| a == "--csv") {
                print!("{}", apps_csv(&apps));
            } else {
                for a in &apps {
                    println!(
                        "{}\t{}\t{}\t{}{}{}",
                        a.id,
                        a.display_name,
                        a.display_version.as_deref().unwrap_or("-"),
                        a.publisher.as_deref().unwrap_or("-"),
                        if a.hidden.is_some() { "\thidden" } else { "" },
                        match a.package.as_ref() {
                            Some(p) if p.provisioned.is_some() => "\tmsix\tprovisioned",
                            Some(_) => "\tmsix",
                            None => "",
                        }
                    );
                }
                eprintln!("{} programs ({} Store or MSIX packages){}{}", apps.len(), apps.iter().filter(|a| a.package.is_some()).count(), if hidden { " (hidden included)" } else { "" }, if env.sandbox { " (sandbox)" } else { "" });
            }
        }
        "provisioned" => {
            // read only: the packages Windows installs for every new user, whether this user has them, and the families already in `Deprovisioned` (docs/provisioned.md)
            let env = Env::from_process_env().map_err(|e| e.0)?;
            let read = uni_core::msix::provisioned::read(&env).map_err(|e| e.0)?;
            let apps = inventory::list_apps(&env, true).map_err(|e| e.0)?;
            let rows: Vec<_> = read
                .entries
                .iter()
                .map(|e| {
                    let app = apps.iter().find(|a| a.package.as_ref().is_some_and(|p| p.family_name.eq_ignore_ascii_case(&e.family)));
                    let info = app.and_then(|a| a.package.as_ref()).and_then(|p| p.provisioned.as_ref());
                    let only = app.is_some_and(|a| a.hidden == Some(uni_core::model::HiddenReason::ProvisionedOnly));
                    serde_json::json!({
                        "state": if only { "provisionedOnly" } else { "installed" },
                        "family": e.family,
                        "fullName": e.full_name,
                        "bundle": e.bundle,
                        "staged": uni_core::msix::provisioned::staged_by_family(&env, &e.family),
                        "block": info.and_then(|i| i.block.clone()),
                        "warn": info.and_then(|i| i.warn.clone()),
                    })
                })
                .collect();
            if args.iter().any(|a| a == "--json") {
                let out = serde_json::json!({ "provisioned": rows, "deprovisioned": read.deprovisioned, "dropped": read.dropped });
                println!("{}", serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?);
            } else {
                for r in &rows {
                    let s = |k: &str| r[k].as_str().unwrap_or("-").to_string();
                    let staged = match r["staged"].as_bool() { Some(true) => "staged", Some(false) => "not staged", None => "staged: unknown" };
                    println!("{}\t{}\t{}\t{}\t{}\t{}{}", s("state"), s("family"), s("fullName"), if r["bundle"].as_bool() == Some(true) { "bundle" } else { "package" }, staged, s("block"), r["warn"].as_str().map(|w| format!("\twarn {w}")).unwrap_or_default());
                }
                for f in &read.deprovisioned {
                    println!("deprovisioned\t{f}\tfiles kept: unknown");
                }
                eprintln!("{} provisioned ({} provisioned only), {} deprovisioned, {} dropped{}", rows.len(), rows.iter().filter(|r| r["state"] == "provisionedOnly").count(), read.deprovisioned.len(), read.dropped, if env.sandbox { " (sandbox)" } else { "" });
            }
        }
        "show" => {
            let id = args.get(1).ok_or("usage: uni show <id>")?;
            let env = Env::from_process_env().map_err(|e| e.0)?;
            let d = uni_core::ops::describe(&env, id).map_err(|e| e.0)?;
            println!("{}", serde_json::to_string_pretty(&d).map_err(|e| e.to_string())?);
        }
        "plan" => {
            let id = args.get(1).ok_or("usage: uni plan <id>")?;
            let env = Env::from_process_env().map_err(|e| e.0)?;
            let p = uni_core::ops::preview(&env, id).map_err(|e| e.0)?;
            println!("{}", serde_json::to_string_pretty(&p).map_err(|e| e.to_string())?);
        }
        "refs" => {
            let p = args.get(1).ok_or("usage: uni refs <path>")?;
            let env = Env::from_process_env().map_err(|e| e.0)?;
            // the target's signature is read by a worker process (this exe's hidden `sig-worker`), never in this one (docs/signatures.md)
            let cmd = uni_core::sig::WorkerCmd::own(&["sig-worker"]).map_err(|e| e.0)?;
            let report = uni_core::who::find_with(&env, p, Some(&|f, path| uni_core::sig::check_after_hash(&cmd, f, path))).map_err(|e| e.0)?;
            println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
        }
        "sig" => {
            // read only: the Authenticode signature of each file, through a worker process (docs/signatures.md)
            if args.len() < 2 {
                return Err("usage: uni sig <path>...".into());
            }
            let cmd = uni_core::sig::WorkerCmd::own(&["sig-worker"]).map_err(|e| e.0)?;
            let paths: Vec<PathBuf> = args[1..].iter().map(PathBuf::from).collect();
            let sigs = uni_core::sig::check(&cmd, &paths, true);
            if sigs.iter().any(|s| s.isolated == Some(false)) {
                eprintln!("note: no AppContainer could start; the files were checked in a Low-integrity worker without that isolation");
            }
            let rows: Vec<_> = paths.iter().zip(sigs).map(|(p, s)| serde_json::json!({ "path": p, "signature": s })).collect();
            println!("{}", serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?);
        }
        "sig-worker" => {
            // the worker itself, started by `uni sig` and `uni refs` at Low integrity; it exits when its pipe ends
            let pipe = args.get(1).ok_or("usage: uni sig-worker <pipe>")?;
            std::process::exit(uni_core::sig::worker_main(pipe));
        }
        "startup" => {
            let env = Env::from_process_env().map_err(|e| e.0)?;
            let json = if args.iter().any(|a| a == "--journal") {
                // both stores, read only: an unfinished record is judged from the live state, never written (docs/startup.md)
                let rows: Vec<_> = uni_core::startup::journal(&env).into_iter().map(|(change, protected)| serde_json::json!({ "protected": protected, "change": change })).collect();
                serde_json::to_string_pretty(&rows)
            } else {
                serde_json::to_string_pretty(&uni_core::startup::list(&env, None).map_err(|e| e.0)?)
            };
            println!("{}", json.map_err(|e| e.to_string())?);
        }
        "browser" => {
            // read only: the browsers, their profiles' extensions and the registry entries browsers read (docs/browser-extensions.md)
            let env = Env::from_process_env().map_err(|e| e.0)?;
            println!("{}", serde_json::to_string_pretty(&uni_core::browser::list(&env)).map_err(|e| e.to_string())?);
        }
        "orphans" => {
            // read only: folders in Program Files, ProgramData and AppData that no program refers to (docs/orphans.md); --csv is the measuring protocol's format
            let env = Env::from_process_env().map_err(|e| e.0)?;
            let days = match args.iter().position(|a| a == "--days") {
                Some(i) => args.get(i + 1).and_then(|d| d.parse::<u32>().ok()).ok_or("usage: uni orphans [--json|--csv] [--days N]")?,
                None => uni_core::orphans::DEFAULT_DAYS,
            };
            let report = uni_core::orphans::find(&env, days, &std::sync::atomic::AtomicBool::new(false));
            if args.iter().any(|a| a == "--json") {
                println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
            } else if args.iter().any(|a| a == "--csv") {
                print!("{}", uni_core::orphans::csv(&report));
            } else {
                for o in &report.found {
                    println!("{:?}\t{:.1} MB\t{}", o.group, o.size as f64 / 1_048_576.0, o.path.display());
                }
            }
            let n = |g| report.found.iter().filter(|o| o.group == g).count();
            use uni_core::orphans::OrphanGroup as G;
            eprintln!(
                "{} folders: gone {}, hint {}, empty {}, binaries {}, none {}; {} excluded; {} ms; {}{}",
                report.found.len(),
                n(G::Gone),
                n(G::Hint),
                n(G::Empty),
                n(G::Binaries),
                n(G::None),
                report.excluded_counts.iter().map(|c| c.count).sum::<u32>(),
                report.elapsed_ms,
                if report.complete { "complete".to_string() } else { format!("INCOMPLETE ({})", report.incomplete.join(", ")) },
                if env.sandbox { " (sandbox)" } else { "" }
            );
        }
        "lookalikes" => {
            // read only: for every listed registry program, the folders named almost like it (docs/lookalike-names.md); --csv is the measuring protocol's format
            let env = Env::from_process_env().map_err(|e| e.0)?;
            // the offer is measured too (docs/lookalike-names.md): the previews hold the removable rows, nothing is ever applied here
            uni_core::lookalike::measure_only();
            let t = std::time::Instant::now();
            let apps = inventory::list_programs(&env, false).map_err(|e| e.0)?;
            let mut rows: Vec<uni_core::lookalike::Row> = Vec::new();
            for a in &apps {
                match uni_core::ops::preview(&env, &a.id) {
                    Ok(p) => rows.extend(uni_core::lookalike::rows(a, &p)),
                    Err(e) => eprintln!("{}: {}", a.display_name, e.0),
                }
            }
            if args.iter().any(|a| a == "--json") {
                println!("{}", serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?);
            } else if args.iter().any(|a| a == "--csv") {
                print!("{}", uni_core::lookalike::csv(&rows));
            } else {
                for r in &rows {
                    println!("{:?}\t{}\t{}\t{}\t{}", r.lookalike.rule, r.name, r.lookalike.path.display(), if r.lookalike.user_data { "data" } else { "" }, r.offer);
                }
            }
            use uni_core::model::LookalikeRule as R;
            let n = |rule| rows.iter().filter(|r| r.lookalike.rule == rule).count();
            eprintln!("{} rows from {} programs: squashed {}, noPublisher {}, otherVendor {}, suffix {}; {} ms{}", rows.len(), apps.len(), n(R::Squashed), n(R::NoPublisher), n(R::OtherVendor), n(R::Suffix), t.elapsed().as_millis(), if env.sandbox { " (sandbox)" } else { "" });
        }
        "mentions" => {
            // read only: what the registry still says about a removed program's folder (docs/mentions.md); --csv is the measuring protocol's format
            let usage = "usage: uni mentions <op-id> [--json|--csv] | uni mentions --app <id> [--json|--csv]";
            let env = Env::from_process_env().map_err(|e| e.0)?;
            let no = std::sync::atomic::AtomicBool::new(false);
            let m = match (args.get(1).map(String::as_str), args.get(2)) {
                (Some("--app"), Some(id)) => {
                    eprintln!("note: the program is still installed, so its own registrations are all listed");
                    uni_core::mentions::for_app(&env, id, &no).map_err(|e| e.0)?
                }
                (Some(id), _) if !id.starts_with("--") => uni_core::mentions::for_op(&env, &read_op(&env, id)?, &no),
                _ => return Err(usage.into()),
            };
            if args.iter().any(|a| a == "--json") {
                println!("{}", serde_json::to_string_pretty(&m).map_err(|e| e.to_string())?);
            } else if args.iter().any(|a| a == "--csv") {
                let review = u8::from(at_review(&env, &m));
                println!("{}meta,,,,\"review\",{review},,,,,,", uni_core::mentions::csv(&m));
            } else {
                for r in &m.found {
                    println!("{:?}\t{}\t{}\t{}", r.group, r.key.display(), r.value.as_deref().unwrap_or("(key name)"), r.text);
                }
            }
            use uni_core::mentions::MentionGroup as G;
            let n = |g| m.found.iter().filter(|r| r.group == g).count();
            eprintln!(
                "{} mentions: program {}, installer {}, windows {}, other {}; dropped as offered {}, references {}, targeted {}, installer records {}, nested {}; {} keys, {} ms{}{}{}",
                m.found.len(),
                n(G::Program),
                n(G::Installer),
                n(G::Windows),
                n(G::Other),
                m.skipped.offered,
                m.skipped.references,
                m.skipped.targeted,
                m.skipped.installer,
                m.skipped.nested,
                m.keys,
                m.ms,
                m.why.map(|w| format!("; NOT SEARCHED ({w:?})")).unwrap_or_default(),
                if m.complete() || m.why.is_some() { String::new() } else { format!("; INCOMPLETE (cut {:?}, denied {}, dropped {})", m.cut, m.denied, m.dropped) },
                if env.sandbox { " (sandbox)" } else { "" }
            );
        }
        "shared-log" => {
            // a friend's install log as a report (docs/shared-logs.md): writes only the log store and the file the user names
            let env = Env::from_process_env().map_err(|e| e.0)?;
            println!("{}", uni_cli::shared_log::run(&env, &args[1..])?);
        }
        "history" => {
            let env = Env::from_process_env().map_err(|e| e.0)?;
            if args.iter().any(|a| a == "--out") {
                std::process::exit(write_command("history", &args[1..]));
            }
            let json = match args.get(1) {
                Some(id) => serde_json::to_string_pretty(&read_op(&env, id)?),
                None => serde_json::to_string_pretty(&ops::combined_history(&env, &store::other_reader(&env)).map_err(|e| e.0)?),
            };
            println!("{}", json.map_err(|e| e.to_string())?);
        }
        _ => println!(
            "uni {}\nusage: uni list [--json|--csv] [--hidden] | show <id> | plan <id> | provisioned [--json] | refs <path> | sig <path>... | startup [--journal] | browser | orphans [--json|--csv] [--days N] | lookalikes [--json|--csv] | shared-log check|export|import|list|remove (see docs/shared-logs.md) | mentions <op-id>|--app <id> [--json|--csv] | history [<op-id> [--out <file>]] | sandbox-seed | sandbox-clean\n\
             acting (docs/cli.md): prepare <id>... [--managers] [--out f] [--json] | uninstall <id>... [--seen f] [--quiet] [--managers] [--hidden-ok] [--no-keep-data] [--restore-point] [--elevate] [--json] | review <op> [--out f] [--elevate] [--json] | apply <op> --seen f [--select default|N,M] [--unblock N,M] [--retry] [--confirm-system] [--confirm-reverts] [--confirm-no-copy] [--confirm-lookalike (no longer needed)] [--elevate] [--json] | restore <op> --seen f [--select default|N,M] [--elevate] [--json] | holders <op> [--out f] [--elevate] [--json] | close-retry <op> --seen f [--elevate] [--json]",
            env!("CARGO_PKG_VERSION")
        ),
    }
    Ok(())
}

/// The program list as CSV (`;`, every cell quoted, a cell that starts like a formula gets a leading apostrophe), the same columns as the window's export.
fn apps_csv(apps: &[uni_core::model::InstalledApp]) -> String {
    let cell = |v: &str| {
        let v = if v.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{v}") } else { v.to_string() };
        format!("\"{}\"", v.replace('"', "\"\""))
    };
    let mut out = String::from("name;publisher;version;source;install_date;size_bytes;scope;install_folder\r\n");
    for a in apps {
        let source = if a.hidden.is_some() { "hidden" } else if a.package.is_some() { "msix" } else { "program" };
        let folder = a.package.as_ref().and_then(|p| p.installed_path.clone()).or_else(|| a.install_location.clone());
        let row = [
            a.display_name.clone(),
            a.publisher.clone().unwrap_or_default(),
            a.display_version.clone().unwrap_or_default(),
            source.to_string(),
            a.install_date.clone().unwrap_or_default(),
            a.estimated_size_kb.map(|k| (u64::from(k) * 1024).to_string()).unwrap_or_default(),
            if a.per_user { "user" } else { "machine" }.to_string(),
            folder.map(|f| f.display().to_string()).unwrap_or_default(),
        ];
        out += &row.iter().map(|v| cell(v)).collect::<Vec<_>>().join(";");
        out += "\r\n";
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(cmd) = args.first().filter(|c| matches!(c.as_str(), "prepare" | "uninstall" | "review" | "apply" | "restore" | "holders" | "close-retry")) {
        std::process::exit(write_command(cmd, &args[1..]));
    }
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn measurements_require_a_current_unapplied_review() {
        use uni_core::{native::RunOptions, ops, sandbox};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("sb");
        let tag = format!("measure_{}", std::process::id());
        let env = sandbox::seed(&root, &tag).unwrap();
        let id = ops::begin(&env, "HKCU64:SandboxNotes", false).unwrap().id;
        ops::run_native(&env, &id, &RunOptions { show_window: false, ..Default::default() }).unwrap();
        let mut op = ops::scan_leftovers(&env, &id).unwrap();
        let m = uni_core::mentions::for_op(&env, &op, &false.into());
        assert!(!super::at_review(&env, &m), "the sandbox cannot become a trial");
        sandbox::clean(&root, &tag).unwrap();
        // Exercise the pure predicate with a copy shaped like a system plan. No writes follow.
        assert!(!super::is_review(&op, m.plan_ms));
        op.plan.as_mut().unwrap().mention_ids = None;
        assert!(super::is_review(&op, m.plan_ms));
        assert!(!super::is_review(&op, m.plan_ms + 1));
        op.plan.as_mut().unwrap().managers_unread = Some("unread".into());
        assert!(!super::is_review(&op, m.plan_ms));
        op.plan.as_mut().unwrap().managers_unread = None;
        op.native.as_mut().unwrap().uninstaller_missing = true;
        assert!(!super::is_review(&op, m.plan_ms));
        op.native.as_mut().unwrap().uninstaller_missing = false;
        op.status = uni_core::model::OpStatus::Completed;
        assert!(!super::is_review(&op, m.plan_ms));
    }

    #[test]
    fn csv_quotes_and_guards_formulas() {
        let mut a: uni_core::model::InstalledApp = serde_json::from_value(serde_json::json!({
            "id": "HKCU64:x", "keyName": "x", "sources": [], "displayName": "=cmd|' /C calc'!A0", "displayVersion": "1\"2",
            "publisher": "@evil", "installLocation": null, "displayIcon": null, "uninstallString": null, "quietUninstallString": null,
            "modifyPath": null, "installDate": "20261209", "estimatedSizeKb": 2, "windowsInstaller": false, "productCode": null, "perUser": true
        }))
        .unwrap();
        let csv = super::apps_csv(std::slice::from_ref(&a));
        let row = csv.lines().nth(1).unwrap();
        assert_eq!(row, r#""'=cmd|' /C calc'!A0";"'@evil";"1""2";"program";"20261209";"2048";"user";"""#);
        a.display_name = "Plain".into();
        assert!(super::apps_csv(&[a]).contains("\"Plain\";"), "a plain cell is not touched");
    }
}
