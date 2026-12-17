//! "Installed together" (roadmap 3k, docs/installed-with.md): the programs the same traced installer run created an Uninstall entry for.
//! Evidence is the trace journal only (`trace.rs`): exact, no threshold. A time-based rule was measured on three machines and rejected.
//! Read-only: nothing here removes anything; choosing the suggestions hands off to the batch confirmation.
use crate::env::Env;
use crate::inventory::{find_app, list_programs};
use crate::model::*;
use crate::ops;
use crate::trace;
use crate::{Error, Result};
use std::collections::HashSet;

/// Words dropped from a publisher before two publishers are compared.
const COMPANY_WORDS: [&str; 12] = ["inc", "corp", "corporation", "co", "ltd", "llc", "gmbh", "limited", "computer", "technology", "technologies", "software"];

/// Name words of drivers and shared runtimes: the installer did create them, but other programs may depend on them.
const COMPONENT_WORDS: [&str; 12] = ["redistributable", "runtime", "sdk", "directx", "xna", "openal", "physx", "vulkan", "java", "webview2", "driver", "drivers"];

// shortcut: one suffix list; two spellings beyond it ("ASUS" and "ASUSTeK") count as different publishers, upgrade: a vendor alias table if it shows up.
/// A publisher reduced to its words: lowercase, `.` and `,` as spaces, company words dropped. Empty means "unknown", never "same".
pub(crate) fn pub_key(publisher: &str) -> String {
    let lower = publisher.to_lowercase().replace(['.', ','], " ");
    lower.split_whitespace().filter(|w| !COMPANY_WORDS.contains(w)).collect::<Vec<_>>().join(" ")
}

/// A driver or a runtime by its name or key name; `looks_shared` (the hedged "looks like a shared component" warning, docs/hidden-programs.md) builds on it. Words are split on non-alphanumerics (Unicode), so Cyrillic names tokenise too.
// shortcut: by name words only, so a driver or runtime named without them ("Realtek USB Audio") is still suggested (never pre-ticked); upgrade:
// driver-store links or MSI UpgradeCode families.
pub(crate) fn component_name(display_name: &str, key_name: &str) -> bool {
    let lower = display_name.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| COMPONENT_WORDS.contains(w) || w.starts_with("драйвер"))
        || (words.contains(&"python") && words.contains(&"launcher"))
        || key_name.to_lowercase().ends_with(".driver")
}

/// Extra name words for the hedged warning only (`looks_shared`): frameworks, prerequisites, codec packs and capture drivers. Never part of `component_name`, which
/// also decides `why_not`.
const WARN_WORDS: [&str; 8] = ["framework", "prerequisite", "prerequisites", "codec", "codecs", "npcap", "winpcap", "vcredist"];

/// The "looks like a shared component" warning (`InstalledApp.shared_component`): `component_name` plus `WARN_WORDS`, the .NET host and pack names and the
/// `vcpp_crt` ClickOnce redistributables. A hint for a hedged warning, never a block and never used to decide what is suggested.
// shortcut: name words only; "framework" also matches application frameworks that are not runtimes ("Qt Framework", "Game Framework Tools"), a hedged warning
// at worst; still missed: .NET Framework 4.x rows without those words, vendor services without them, packages and manager rows (Chocolatey `vcredist140`
// has the key only); upgrade: MSI UpgradeCode families or driver-store links, if users report more.
pub(crate) fn looks_shared(display_name: &str, key_name: &str) -> bool {
    if component_name(display_name, key_name) {
        return true;
    }
    let lower = display_name.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |w: &str| words.contains(&w);
    words.iter().any(|w| WARN_WORDS.contains(w))
        || (has("net") && has("host"))
        || (has("targeting") && has("pack"))
        || (has("apphost") && has("pack"))
        || lower.contains("vcpp_crt")
        || key_name.to_lowercase().contains("vcpp_crt")
}

/// Why a program of the same installer run is not suggested; `None` makes it a mate.
fn why_not(env: &Env, app: &InstalledApp, target_pub: &str) -> Option<&'static str> {
    let runnable = app.uninstall_string.as_deref().is_some_and(|raw| {
        crate::command::parse_uninstall(raw, &env.folders.system_dir, app.product_code.as_deref()).is_ok_and(|l| crate::launcher::steam_id(&l).is_none())
    });
    if ops::is_self(app) || !runnable || app.manager.is_some() {
        return Some("other");
    }
    let key = if crate::scan::is_microsoft_any(app.publisher.as_deref()) { "microsoft".to_string() } else { app.publisher.as_deref().map(pub_key).unwrap_or_default() };
    if app.hidden.is_some() || component_name(&app.display_name, &app.key_name) {
        // shortcut: Microsoft is never suggested even when the traced installer created it (VS Code bundled by another installer); upgrade: show it collapsed.
        Some(if key == "microsoft" { "microsoft" } else { "components" })
    } else if key == "microsoft" {
        Some("microsoft")
    } else if !key.is_empty() && key == target_pub {
        Some("same_publisher")
    } else {
        None
    }
}

// shortcut: parses every journal on each call (as `trace::find_for`); upgrade: an index if users keep hundreds.
// shortcut: only installs traced through Uniinstaller give mates and only journals the process may read (`store_guard`: an elevated GUI ignores
// user-store journals); untraced bundles are not found (the time rule was measured and rejected); upgrade: an install monitor would give the same evidence.
// shortcut: a mate's key that a later, different install re-created under the same name is not detected (Uninstall key names are product-specific).
/// The mates of `target` from the journals, newest first; a program two journals name is listed once, with the newest. `live`: the target is still
/// installed, so a `Linked` journal of it must still match it (`trace::trust`); after its uninstall the journal's own record is the evidence.
pub(crate) fn journal_mates(env: &Env, target: &InstalledApp, live: bool) -> InstalledWith {
    let mut out = InstalledWith::default();
    // an elevated process reads journals only from the protected store (as `trace::find_for`)
    if ops::store_guard(env).is_err() || target.sources.is_empty() {
        return out;
    }
    let is_target = |a: &InstalledApp| a.id == target.id || a.sources.iter().any(|s| target.sources.iter().any(|x| x.same(s)));
    let target_pub = if crate::scan::is_microsoft_any(target.publisher.as_deref()) { "microsoft".to_string() } else { target.publisher.as_deref().map(pub_key).unwrap_or_default() };
    let mut programs: Option<Vec<InstalledApp>> = None;
    let mut seen: HashSet<String> = HashSet::new();
    for id in trace::journal_ids(env) {
        let Ok(j) = trace::load(env, &id) else { continue };
        if !trace::consistent(&j) {
            continue;
        }
        match &j.link {
            TraceLink::NoProgram {} => continue,
            TraceLink::Linked { app: t } if live && t.sources.iter().any(|s| target.sources.iter().any(|x| x.same(s))) && trace::trust(t, target).is_some() => continue,
            _ => {}
        }
        let keys: Vec<&RegPath> = j
            .changes
            .iter()
            .filter(|c| c.change == Change::Created && !c.noise)
            .filter_map(|c| match &c.target {
                Target::RegKey { key } if trace::one_below_uninstall(env, key) => Some(key),
                _ => None,
            })
            .collect();
        if !keys.iter().any(|k| target.sources.iter().any(|s| s.same(k))) {
            continue;
        }
        let all = programs.get_or_insert_with(|| {
            let mut all = list_programs(env, true).unwrap_or_default();
            // programs Chocolatey installed carry their package (3i): never suggested
            crate::manager::choco::attach(env, &mut all, false);
            all
        });
        for app in all.iter().filter(|a| !is_target(a) && a.sources.iter().any(|s| keys.iter().any(|k| k.same(s)))) {
            if !seen.insert(app.id.clone()) {
                continue;
            }
            match why_not(env, app, &target_pub) {
                None => out.mates.push(Mate {
                    app_id: app.id.clone(),
                    name: app.display_name.clone(),
                    publisher: app.publisher.clone(),
                    version: app.display_version.clone(),
                    trace_id: j.id.clone(),
                    created_ms: j.created_ms,
                    installer: j.installer.raw.clone(),
                }),
                Some("components") => out.excluded.components += 1,
                Some("microsoft") => out.excluded.microsoft += 1,
                Some("same_publisher") => out.excluded.same_publisher += 1,
                Some(_) => out.excluded.other += 1,
            }
        }
    }
    out
}

/// A Store package, a package-manager program or another synthetic target has no registry entry a journal could name.
fn registry_id(id: &str) -> bool {
    !id.starts_with(crate::msix::ID_PREFIX) && !crate::manager::is_manager_id(id)
}

/// The mates of an installed program (the target is live: its journal must still match it).
pub fn for_app(env: &Env, app_id: &str) -> Result<InstalledWith> {
    if !registry_id(app_id) {
        return Ok(InstalledWith::default());
    }
    let app = find_app(env, app_id)?;
    Ok(journal_mates(env, &app, true))
}

/// The mates of the program an operation uninstalled, by the sources the operation stored before the uninstaller ran. Nothing for a forced
/// removal, a package, a manager program, a startup or a browser operation.
pub fn for_op(env: &Env, op_id: &str) -> Result<InstalledWith> {
    let op = ops::load(env, op_id)?;
    if op.forced.is_some() || ops::is_package_op(&op) || ops::is_manager_op(&op) || ops::is_startup_op(&op) || ops::is_browser_op(&op) {
        return Ok(InstalledWith::default());
    }
    if !registry_id(&op.app.id) {
        return Err(Error("not a program operation".into()));
    }
    Ok(journal_mates(env, &op.app, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_warning_knows_the_measured_names() {
        for name in [
            "Microsoft .NET Host - 8.0.5 (x64)",
            "Microsoft .NET Host FX Resolver - 8.0.5 (x64)",
            "Microsoft ASP.NET Core 8.0.32 Shared Framework (x64)",
            "Microsoft .NET Targeting Pack - 8.0.5 (x64)",
            "Microsoft .NET AppHost Pack - 8.0.5 (x64)",
            "UE4 Prerequisites (x64)",
            "vcpp_crt.redist.clickonce",
            "ASUS Framework Service",
            "Elytra Anti-Cheat Framework",
            "Npcap 1.79",
            "K-Lite Codec Pack",
            "NVIDIA PhysX System Software 9.23.1019",
        ] {
            assert!(looks_shared(name, "k"), "{name}");
        }
        assert!(looks_shared("x", "vcpp_crt.redist.clickonce_x64"));
        for name in ["Wallpaper Engine", "Cheat Engine 7.7", "GitHub CLI", "Node.js", "Host Tools", "Net Speed Monitor", "Pack Manager"] {
            assert!(!looks_shared(name, "k"), "{name}");
        }
    }

    #[test]
    fn exclusion_names() {
        for name in [
            "Microsoft Visual C++ 2015-2022 Redistributable (x64)",
            "NVIDIA PhysX System Software 9.23.1019",
            "NVIDIA Graphics Driver 566.14",
            "Драйвер графики NVIDIA 566.14",
            "Драйверы устройств",
            "Windows Driver Package - Sample (1.0)",
            "Java 8 Update 401",
            "Microsoft Windows Desktop Runtime - 8.0.5",
            "Windows Software Development Kit SDK",
            "Microsoft XNA Framework Redistributable 4.0",
            "OpenAL",
            "Vulkan Run Time Libraries 1.3",
            "DirectX Runtime",
            "Microsoft Edge WebView2 Runtime",
            "Python Launcher",
        ] {
            assert!(component_name(name, "K"), "{name}");
        }
        assert!(component_name("Sample", "Sample.Driver"), "key name suffix");
        for name in ["Node.js", "Git", "MSI Afterburner", "RivaTuner Statistics Server", "SnDDR", "Bonjour", "Telegram Desktop", "Python 3.12", "JavaScript Editor", "Driverless Cars"] {
            assert!(!component_name(name, "K"), "{name}");
        }
    }

    #[test]
    fn publisher_keys() {
        assert_eq!(pub_key("ASUSTeK COMPUTER INC."), "asustek");
        assert_eq!(pub_key("ASUSTeK Computer Inc"), pub_key("asustek computer inc."));
        assert_eq!(pub_key("Microsoft Corporation"), "microsoft");
        assert_eq!(pub_key("Acme, Inc."), "acme");
        assert_eq!(pub_key("Игровая студия Ltd."), "игровая студия");
        assert_ne!(pub_key("ASUS"), pub_key("ASUSTeK Computer Inc."), "two spellings beyond the list differ");
        assert_eq!(pub_key(""), "");
        assert_eq!(pub_key("Inc."), "", "only company words: unknown, never the same");
    }
}
