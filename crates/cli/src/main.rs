//! Read-only CLI: list, show, plan, history, refs (who references a file or folder), plus sandbox-seed / sandbox-clean (sandbox only).
use std::path::PathBuf;
use uni_core::env::{Env, SANDBOX_VAR};
use uni_core::{inventory, sandbox};

fn sandbox_dir() -> Result<PathBuf, String> {
    let v = std::env::var_os(SANDBOX_VAR).ok_or(format!("{SANDBOX_VAR} is not set"))?;
    let p = PathBuf::from(v);
    if !uni_core::paths::is_local_abs(&p) {
        return Err(format!("{SANDBOX_VAR} must be a local absolute path"));
    }
    Ok(p)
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
            } else {
                for a in &apps {
                    println!(
                        "{}\t{}\t{}\t{}{}{}",
                        a.id,
                        a.display_name,
                        a.display_version.as_deref().unwrap_or("-"),
                        a.publisher.as_deref().unwrap_or("-"),
                        if a.hidden.is_some() { "\thidden" } else { "" },
                        if a.package.is_some() { "\tmsix" } else { "" }
                    );
                }
                eprintln!("{} programs ({} Store or MSIX packages){}{}", apps.len(), apps.iter().filter(|a| a.package.is_some()).count(), if hidden { " (hidden included)" } else { "" }, if env.sandbox { " (sandbox)" } else { "" });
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
            let report = uni_core::who::find(&env, p).map_err(|e| e.0)?;
            println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
        }
        "history" => {
            let env = Env::from_process_env().map_err(|e| e.0)?;
            let json = match args.get(1) {
                Some(id) => serde_json::to_string_pretty(&uni_core::ops::load(&env, id).map_err(|e| e.0)?),
                None => serde_json::to_string_pretty(&uni_core::ops::history(&env).map_err(|e| e.0)?),
            };
            println!("{}", json.map_err(|e| e.to_string())?);
        }
        _ => println!("uni {}\nusage: uni list [--json] [--hidden] | show <id> | plan <id> | refs <path> | history [<op-id>] | sandbox-seed | sandbox-clean", env!("CARGO_PKG_VERSION")),
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
