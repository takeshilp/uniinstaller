//! `uni shared-log check|export|import|list|remove` (roadmap 3l, docs/shared-logs.md): a friend's install log is a report, never a removal. Nothing here
//! changes the system: import and remove write only the log store (`<data>\shared-logs`), export writes the file the user names (never over an existing one
//! without `--force`). No string from a log file is printed.
use uni_core::env::Env;
use uni_core::{inventory, shared};

pub const USAGE: &str = "usage: uni shared-log check <file> [--app <id>] [--json] | export <trace-id> <file> [--force] [--include-marked] | import <file> --app <id> [--replace] | list [--json] | remove <id>";

fn flag(a: &[String], f: &str) -> bool {
    a.iter().any(|x| x == f)
}

fn value<'a>(a: &'a [String], f: &str) -> Option<&'a str> {
    a.iter().position(|x| x == f).and_then(|i| a.get(i + 1)).map(String::as_str)
}

/// The positional arguments: everything that is not a flag or a flag's value.
fn positional(a: &[String]) -> Vec<&str> {
    let mut out = vec![];
    let mut skip = false;
    for x in a {
        if skip {
            skip = false;
        } else if x == "--app" {
            skip = true;
        } else if !x.starts_with("--") {
            out.push(x.as_str());
        }
    }
    out
}

/// Runs one sub-command and returns the text to print.
pub fn run(env: &Env, args: &[String]) -> Result<String, String> {
    let (cmd, rest) = args.split_first().ok_or(USAGE)?;
    let pos = positional(rest);
    let json = flag(rest, "--json");
    let e = |x: uni_core::Error| x.0;
    match (cmd.as_str(), pos.as_slice()) {
        ("check", [file]) => {
            let log = shared::read(std::path::Path::new(file)).map_err(e)?;
            let mut out = format!("ok: {} entries, traced {}", log.entries.len(), log.traced);
            if let Some(id) = value(rest, "--app") {
                let apps = inventory::list_programs(env, true).map_err(e)?;
                let app = apps.iter().find(|a| a.id == id).ok_or(format!("{}: program", shared::NO_MATCH))?;
                if let Some(f) = shared::mismatch(&log.program, app) {
                    return Err(format!("{}: {f}", shared::NO_MATCH));
                }
                out += "; matches the program";
            }
            Ok(out)
        }
        ("export", [trace, file]) => {
            let pv = shared::export_preview(env, trace).map_err(e)?;
            let all = flag(rest, "--include-marked");
            let ids: Vec<String> = pv.rows.iter().filter(|r| all || r.mark.is_none()).map(|r| r.id.clone()).collect();
            let left = pv.rows.len() - ids.len();
            shared::export_write(env, trace, &ids, std::path::Path::new(file), flag(rest, "--force")).map_err(e)?;
            Ok(format!("written: {} entries{}", ids.len(), if left > 0 { format!("; {left} marked rows left out (name the user or look like another program; --include-marked adds them)") } else { String::new() }))
        }
        ("import", [file]) => {
            let id = value(rest, "--app").ok_or(USAGE)?;
            let done = shared::import(env, std::path::Path::new(file), id, flag(rest, "--replace")).map_err(e)?;
            Ok(format!("imported {} (traced {}, {} entries){}", done.log.id, done.log.traced, done.log.entries, done.replaced.map(|r| format!("; replaced {r}")).unwrap_or_default()))
        }
        ("list", []) => {
            let apps = inventory::list_programs(env, true).map_err(e)?;
            let rows: Vec<serde_json::Value> = shared::list(env)
                .into_iter()
                .map(|(id, l)| {
                    // the program is named by the local entry it matches, never by the file
                    let local = apps.iter().find(|a| shared::mismatch(&l.program, a).is_none());
                    serde_json::json!({ "id": id, "traced": l.traced, "entries": l.entries.len(), "program": local.map(|a| a.display_name.clone()), "appId": local.map(|a| a.id.clone()) })
                })
                .collect();
            if json {
                return serde_json::to_string_pretty(&rows).map_err(|x| x.to_string());
            }
            Ok(rows.iter().map(|r| format!("{}\t{}\t{} entries\t{}", r["id"].as_str().unwrap_or(""), r["traced"].as_str().unwrap_or(""), r["entries"], r["program"].as_str().unwrap_or("(no matching program installed)"))).collect::<Vec<_>>().join("\n"))
        }
        ("remove", [id]) => {
            shared::remove(env, id).map_err(e)?;
            Ok(format!("removed {id}"))
        }
        _ => Err(USAGE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_split_into_positionals_and_flags() {
        let a: Vec<String> = ["f.json", "--app", "HKCU64:x", "--json"].iter().map(|s| s.to_string()).collect();
        assert_eq!(positional(&a), ["f.json"]);
        assert_eq!(value(&a, "--app"), Some("HKCU64:x"));
        assert!(flag(&a, "--json") && !flag(&a, "--replace"));
    }
}
