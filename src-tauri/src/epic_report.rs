//! Explicit Epic reads. The page supplies only the read generation.
use crate::Res;
use crate::read_job::{Key, Reads};
use std::sync::atomic::AtomicBool;
use tauri::State;
use uni_core::launcher::epic::inventory::{self as epic, Report};
use uni_core::{env::Env, inventory};

fn report(env: &Env, stop: &AtomicBool) -> uni_core::Result<Report> {
    // The ordinary registry list skips unreadable entries. No visible rows means no usable evidence.
    // Never use the icon cache, hidden entries, packages or manager commands for this comparison.
    let desktop = inventory::list_programs(env, false)
        .ok()
        .filter(|apps| !apps.is_empty());
    epic::read(env, desktop.as_deref(), stop)
}

#[tauri::command]
pub async fn epic_report(env: State<'_, Env>, reads: State<'_, Reads>, read: Key) -> Res<Report> {
    let flag = reads.epic.begin(read)?;
    let own = env.inner().clone();
    let result = flag
        .clone()
        .run(&reads.epic_reports, move |stop| {
            crate::s(report(&own, stop))
        })
        .await;
    flag.check()?;
    // Neither native worker failures nor OS errors belong in the webview.
    result.map_err(|_| "EPIC_READ_FAILED".to_owned())
}

#[tauri::command]
pub fn epic_report_cancel(reads: State<Reads>, read: Key) {
    reads.epic.cancel(read);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uni_core::env::SANDBOX_MARKER;
    use uni_core::launcher::epic::inventory::{Problem, Status};

    #[test]
    fn report_without_desktop_evidence_keeps_only_safe_observations() {
        let root = std::env::temp_dir().join(format!("uni-epic-report-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let mut env = Env::sandbox(&root, "epic_report");
        env.uninstall_roots.clear();
        let marker = root.join(SANDBOX_MARKER);
        fs::write(&marker, b"synthetic").unwrap();
        let dir = env.folders.raw["ProgramData"].join(r"Epic\EpicGamesLauncher\Data\Manifests");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("private.item");
        let body = serde_json::json!({
            "FormatVersion": 0, "bIsApplication": true, "bIsExecutable": true,
            "bIsIncompleteInstall": false, "bNeedsValidation": false,
            "AppCategories": ["games", "applications"],
            "AppName": "PrivateGame", "MainGameAppName": "PrivateGame",
            "CatalogNamespace":"Private", "CatalogItemId":"0123456789abcdef0123456789abcdef",
            "DisplayName": "Test Game", "AppVersionString":"1.0",
            "InstallLocation": r"Q:\Synthetic\Game", "LaunchCommand":"PRIVATE_FIXTURE"
        })
        .to_string();
        fs::write(&file, &body).unwrap();
        let result = report(&env, &AtomicBool::new(false)).unwrap();
        assert_eq!(result.status, Status::Partial);
        assert_eq!(result.issues[0].reason, Problem::DesktopUnavailable);
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::json!({
                "status":"partial",
                "issues":[{"source":null, "reason":"desktopUnavailable"}],
                "rows":[{"source":1, "title":"Test Game", "version":"1.0", "incomplete":false,
                         "group":"incomplete", "reason":"desktopUnavailable"}]
            })
        );
        assert_eq!(
            report(&env, &AtomicBool::new(true)).unwrap_err().0,
            "READ_CANCELLED"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), body);
        fs::remove_dir_all(&root).unwrap();
    }
}
