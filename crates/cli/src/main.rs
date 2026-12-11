//! Read-only CLI: list, show, plan, startup, browser, history, refs (who references a file or folder), plus sandbox-seed / sandbox-clean (sandbox only).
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
            sandbox::seed_steam(&env).map_err(|e| e.0)?;
            sandbox::seed_startup(&env).map_err(|e| e.0)?;
            sandbox::seed_browser(&env).map_err(|e| e.0)?;
            sandbox::seed_quiet(&env).map_err(|e| e.0)?;
            sandbox::seed_managers(&env).map_err(|e| e.0)?;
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
        "history" => {
            let env = Env::from_process_env().map_err(|e| e.0)?;
            let json = match args.get(1) {
                Some(id) => serde_json::to_string_pretty(&uni_core::ops::load(&env, id).map_err(|e| e.0)?),
                None => serde_json::to_string_pretty(&uni_core::ops::history(&env).map_err(|e| e.0)?),
            };
            println!("{}", json.map_err(|e| e.to_string())?);
        }
        _ => println!("uni {}\nusage: uni list [--json|--csv] [--hidden] | show <id> | plan <id> | refs <path> | startup [--journal] | browser | history [<op-id>] | sandbox-seed | sandbox-clean", env!("CARGO_PKG_VERSION")),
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
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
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
