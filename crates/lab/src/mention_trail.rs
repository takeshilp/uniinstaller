//! Rule 49. The guest observes its real HKLM views through the read-only CLI.
//! All changes from the broad walk take place here, in a separate seeded HKCU tree.
// shortcut: the guest mutates only a private HKCU fixture, add real guest round trips once the owner opens system review.
use serde_json::{Value, json};
use std::io;
use std::time::Duration;
use uni_core::env::Env;
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::{Result, ops, registry, sandbox};

fn text(name: &str, data: &str) -> RegVal {
    RegVal { name: name.into(), kind: 1, data: data.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() }
}

fn path_list(data: &str) -> RegVal {
    let mut val = text("Path", data);
    val.kind = 2;
    // The part after the first NUL must survive too.
    val.data.extend([9, 0, 0, 0]);
    val
}

fn put(key: &RegPath, val: RegVal) -> Result<()> {
    registry::restore_node(key, &RegNode { name: key.path.clone(), values: vec![val.clone()], keys: vec![] })?;
    if registry::read_value(key, &val.name)? != val {
        return Err("unexpected value in the registry fixture".into());
    }
    Ok(())
}

fn read(t: &Target) -> Result<Option<Ident>> {
    let r = match t {
        Target::RegKey { key } => registry::capture(key).map(|node| Ident::Key { node }),
        Target::RegValue { key, name } | Target::RegRevert { key, name, .. } => registry::read_value(key, name).map(|val| Ident::Value { val }),
        _ => return Err("unsupported fixture target".into()),
    };
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn seed(env: &Env, base: &RegPath) -> Result<Vec<(&'static str, Target)>> {
    let exe = sandbox::notes_dir(env).join("gone.exe").display().to_string();
    let soft = &env.software_roots[0];
    let vendor = soft.child(r"Sandbox Soft\Trail");
    let other = soft.child(r"Orphan Inc.\Trail");
    let unknown = soft.child(r"UnlistedVendor\Trail");
    let machine = base.child(r"MachineSoft\WOW6432Node\Sandbox Soft\Trail");
    let twin = base.child(r"MachineSoft\Sandbox Soft\Trail");
    for key in [&vendor, &other, &unknown, &machine] {
        put(key, text("Program", &exe))?;
    }
    put(&vendor, text("Keep", "sibling"))?;
    put(&twin, text("Program", r"C:\Other\other.exe"))?;
    let classes = &env.classes[0];
    let icon = classes.child(r"Trail.File\DefaultIcon");
    put(&icon, text("", &format!("{exe},0")))?;
    let verb = classes.child(r"Directory\Background\shell\Trail");
    put(&verb.child("command"), text("", &format!("\"{exe}\" \"%1\"")))?;
    let foreign = classes.child(r"Directory\Background\shell\Other");
    put(&foreign, text("Icon", &exe))?;
    put(&foreign.child("command"), text("", r"C:\Other\other.exe"))?;
    let lib = classes.child(r"TypeLib\{2F139900-7C6A-4411-A800-000000000049}");
    let shared = classes.child(r"TypeLib\{2F139900-7C6A-4411-A800-000000000050}");
    for key in [&lib, &shared] {
        put(&key.child(r"1.0\0\win32"), text("", &exe))?;
    }
    put(&shared.child(r"2.0\0\win32"), text("", &env.folders.windows_dir.join(r"SysWOW64\library.ocx").display().to_string()))?;
    let jump = soft.child(r"Microsoft\Windows\CurrentVersion\Search\JumplistData");
    put(&jump, RegVal { name: exe.clone(), kind: 11, data: 17u64.to_le_bytes().to_vec() })?;
    let tray = base.child(r"Control Panel\NotifyIconSettings\49001");
    put(&tray, text("ExecutablePath", &exe))?;
    put(&tray, RegVal { name: "IconSnapshot".into(), kind: 3, data: vec![9, 4, 8, 0] })?;

    let user = &env.orphans.env_vars[0];
    let system = &env.orphans.env_vars[1];
    let folder = sandbox::notes_dir(env);
    put(user, text("TEMP", &folder.display().to_string()))?;
    put(user, path_list(&format!(r#"C:\Tools;;"{}\bin";%TEMP%\lib; C:\Last ;"#, folder.display())))?;
    put(system, path_list(&format!(r"{}\tools;C:\Win;C:\Win", folder.display())))?;
    let value = |key: &RegPath, name: &str| Target::RegValue { key: key.clone(), name: name.into() };
    let list = |key: &RegPath, kept: &str| Target::RegRevert { key: key.clone(), name: "Path".into(), previous: path_list(kept) };
    Ok(vec![
        ("userVendor", value(&vendor, "Program")),
        ("machine32", value(&machine, "Program")),
        ("icon", Target::RegKey { key: icon }),
        ("verb", Target::RegKey { key: verb }),
        ("typeLib", Target::RegKey { key: lib }),
        ("userPath", list(user, r"C:\Tools;;%TEMP%\lib; C:\Last ;")),
        ("machinePath", list(system, r"C:\Win;C:\Win")),
        ("jumpList", value(&jump, &exe)),
        ("tray", Target::RegKey { key: tray }),
        ("sibling", value(&vendor, "Keep")),
        ("machine64", value(&twin, "Program")),
        ("otherVendor", value(&other, "Program")),
        ("otherVerb", Target::RegKey { key: foreign }),
        ("sharedTypeLib", Target::RegKey { key: shared }),
        ("indirect", value(user, "TEMP")),
        ("untied", value(&unknown, "Program")),
    ])
}

pub(super) fn exercise(env: &Env) -> Result<Value> {
    let (_, base) = env.sandbox_scope.as_ref().ok_or("no sandbox scope")?;
    if !env.sandbox || base.hive != Hive::Hkcu || base.view != View::V64 {
        return Err("the mention fixture requires a seeded sandbox".into());
    }
    let samples = seed(env, base)?;
    let started = ops::begin(env, "HKCU64:SandboxNotes", false)?;
    let opts = RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() };
    let op = ops::run_native(env, &started.id, &opts)?;
    let baseline = registry::capture(base)?;
    let before = samples.iter().map(|(_, t)| read(t)?.ok_or_else(|| "missing fixture record".into())).collect::<Result<Vec<_>>>()?;
    let plan = ops::scan_leftovers(env, &op.id)?.plan.ok_or("no fixture plan")?;
    let marked = plan.mention_ids.as_ref().ok_or("no integrated registry section")?;
    let unchanged = registry::capture(base)? == baseline;
    let selected: Vec<_> = super::select(&plan, "default")?.into_iter().filter(|id| marked.contains(id)).collect();
    let applied = ops::apply_seen(env, &op.id, plan.created_ms, &selected)?;
    let after = samples.iter().map(|(_, t)| read(t)).collect::<Result<Vec<_>>>()?;
    let restored = ops::restore(env, &op.id)?;
    let mut rows = vec![];
    for (((label, target), old), now) in samples.into_iter().zip(before).zip(after) {
        let id = ops::target_key(&target);
        let candidates = plan.candidates.iter().filter(|c| c.id == id).collect::<Vec<_>>();
        let item = applied.items.iter().find(|i| i.candidate_id == id);
        let outcome = restored.items.iter().find(|i| i.candidate_id == id);
        let expected = match &target {
            Target::RegRevert { previous, .. } => Some(Ident::Value { val: previous.clone() }),
            _ => None,
        };
        rows.push(json!({
            "label": label, "id": id, "marked": marked.contains(&id), "count": candidates.len(),
            "candidate": candidates.first(), "targetMatches": candidates.first().is_some_and(|c| c.target == target && c.ident == old),
            "status": item.map(|i| i.status), "backupMatches": item.is_some_and(|i| i.reg_backup.as_ref() == Some(&old)),
            "expectedAfter": expected, "before": old, "after": now, "final": read(&target)?,
            "restore": outcome.and_then(|i| i.restore),
        }));
    }
    Ok(json!({
        "rows": rows, "scanUnchanged": unchanged, "exactRestore": registry::capture(base)? == baseline,
        "cut": plan.mentions_cut, "selected": selected, "items": applied.items.len(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Value {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("fixture");
        let tag = format!("trail_{}_{}", std::process::id(), temp.path().file_name().unwrap().to_string_lossy().trim_start_matches('.'));
        let env = sandbox::seed(&root, &tag).unwrap();
        let result = exercise(&env);
        sandbox::clean(&root, &tag).unwrap();
        result.unwrap()
    }

    #[test]
    fn host_rules_reject_changed_reports() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fixture.json");
        std::fs::write(&path, serde_json::to_vec(&report()).unwrap()).unwrap();
        let host_test = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\..\lab\test-mention-rules.ps1");
        let powershell = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let out = std::process::Command::new(powershell)
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(host_test)
            .arg(path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn nine_owned_records_and_every_control_round_trip() {
        let data = report();
        assert_eq!(data["scanUnchanged"], true);
        assert!(data["cut"].is_null());
        let rows = data["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 16);
        let mut selected = vec![];
        for r in rows {
            let name = r["label"].as_str().unwrap();
            assert_eq!(r["before"], r["final"], "{name}");
            assert!(r["before"].is_object());
            if ["sibling", "otherVendor", "machine64", "otherVerb", "sharedTypeLib", "indirect", "untied"].contains(&name) {
                assert_eq!(r["count"], usize::from(name == "untied"), "{name}");
                assert_ne!(r["candidate"]["selected"], true, "{name}");
                assert_eq!(r["before"], r["after"], "{name}");
                assert!(r["status"].is_null() && r["restore"].is_null());
            } else {
                assert_eq!(r["count"], 1, "{name}");
                assert_eq!(r["candidate"]["selected"], true, "{name}");
                assert_eq!(r["targetMatches"], true, "{name}");
                assert_eq!(r["backupMatches"], true, "{name}");
                assert_eq!(r["status"], if name.ends_with("Path") { "reverted" } else { "removed" }, "{name}");
                assert_eq!(r["expectedAfter"], r["after"], "{name}");
                assert_eq!(r["restore"], "restored", "{name}");
                selected.push(&r["id"]);
            }
        }
        assert_eq!(selected.len(), 9);
        assert_eq!(data["items"], 9);
        assert_eq!(data["selected"].as_array().unwrap().len(), 9);
        assert!(selected.iter().all(|id| data["selected"].as_array().unwrap().contains(id)));
        assert_eq!(data["exactRestore"], true);
    }
}
