//! The second feed read can withdraw the displayed offer, but cannot replace what the user approved.
mod offer;

use crate::read_job::{Flag, Key, Reads};
use crate::{Res, lock, own_portable, update_guard, update_ready};
use offer::Offer;
use std::sync::Mutex;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

const CHANGED: &str = "UPDATE_CHANGED";

/// The updater forwards Manager::env().args_os[1..] to NSIS. Explorer arguments are one-shot input, even when
/// an old path looks like another installer switch. Keep argv[0] and leave the actual process arguments untouched.
pub(crate) fn relaunch_env(mut env: tauri::Env) -> tauri::Env {
    env.args_os.truncate(1);
    env
}

#[derive(PartialEq)]
struct Package {
    offer: Offer,
    url: String,
    signature: String,
}

impl From<&Update> for Package {
    fn from(u: &Update) -> Self {
        Self {
            offer: Offer::new(&u.current_version, &u.version, u.body.as_deref()),
            url: u.download_url.to_string(),
            signature: u.signature.clone(),
        }
    }
}

#[derive(Default)]
pub struct Offers {
    shown: Mutex<Option<(Key, Package)>>,
    installing: tokio::sync::Mutex<()>,
}

impl Offers {
    fn show(&self, read: Key, flag: &Flag, package: Option<Package>) -> Res<Option<String>> {
        let mut shown = lock(&self.shown);
        flag.check()?;
        *shown = package.map(|p| (read, p));
        // Keep the version-only reply until the page can display the full offer.
        Ok(shown.as_ref().map(|(_, p)| p.offer.offered.clone()))
    }

    fn confirm(&self, read: Key, version: &str, fresh: &Package) -> Res<()> {
        if version != fresh.offer.offered
            || !lock(&self.shown)
                .as_ref()
                .is_some_and(|(key, shown)| *key == read && shown == fresh)
        {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}

async fn check(app: &AppHandle) -> Res<Option<Update>> {
    app.updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_check(
    app: AppHandle,
    reads: State<'_, Reads>,
    offers: State<'_, Offers>,
    read: Key,
) -> Res<Option<String>> {
    update_guard(own_portable().is_some())?;
    let flag = reads.updates.begin(read)?;
    let result = check(&app).await?;
    offers.show(read, &flag, result.as_ref().map(Package::from))
}

// shortcut: the updater has no automatic rollback. Revisit after a tested recovery across journal versions.
#[tauri::command]
pub async fn update_install(
    app: AppHandle,
    reads: State<'_, Reads>,
    offers: State<'_, Offers>,
    read: Key,
    version: String,
) -> Res<()> {
    let _exclusive = offers
        .installing
        .try_lock()
        .map_err(|_| "operation in progress")?;
    update_ready(&app)?;
    let flag = reads.updates.follow(read).map_err(|_| CHANGED)?;
    let Some(update) = check(&app).await? else {
        return Err("UPDATE_WITHDRAWN".into());
    };
    offers.confirm(read, &version, &Package::from(&update))?;
    flag.check().map_err(|_| CHANGED)?;
    update_ready(&app)?;
    let bytes = update
        .download(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    // A long download can outlive the page or overlap a new helper, CLI, trace or queue.
    flag.check().map_err(|_| CHANGED)?;
    update_ready(&app)?;
    update.install(bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_relaunch_has_no_explorer_target_or_extra_switch() {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        let exe = OsString::from(r"C:\Program Files\Uniinstaller\uniinstaller.exe");
        let mut env = tauri::Env::default();
        env.args_os = vec![
            exe.clone(),
            "--open-path".into(),
            "C:\\old.exe".into(),
            "/S".into(),
            OsString::from_wide(&[0xd800]),
        ];
        let clean = relaunch_env(env);
        assert_eq!(clean.args_os, [exe]);
        assert!(uni_core::open::open_values(&clean.args_os).is_none());
    }

    #[test]
    fn only_the_shown_release_of_the_current_page_can_be_downloaded() {
        let offers = Offers::default();
        let reads = Reads::default();
        let page = reads.new_page();
        let key = |page, seq| {
            serde_json::from_value(serde_json::json!({"page": page, "seq": seq})).unwrap()
        };
        let first = key(page, 1);
        let flag = reads.updates.begin(first).unwrap();
        let package = || Package {
            offer: Offer::new("1.0.0", "2.0.0", None),
            url: "local-test".into(),
            signature: "test".into(),
        };
        assert!(offers.confirm(first, "2.0.0", &package()).is_err());
        assert_eq!(
            offers.show(first, &flag, Some(package())),
            Ok(Some("2.0.0".into()))
        );
        assert!(offers.confirm(first, "2.0.0", &package()).is_ok());
        assert!(offers.confirm(key(page, 2), "2.0.0", &package()).is_err());
        assert!(offers.confirm(first, "1.0.0", &package()).is_err());
        for changed in [
            Package {
                offer: Offer::new("1.0.0", "3.0.0", None),
                ..package()
            },
            Package {
                offer: Offer::new("1.0.0", "2.0.0", Some("Changed notes")),
                ..package()
            },
            Package {
                url: "other".into(),
                ..package()
            },
            Package {
                signature: "different".into(),
                ..package()
            },
        ] {
            assert_eq!(
                offers.confirm(first, &changed.offer.offered, &changed),
                Err(CHANGED.into())
            );
        }
        let _held = offers.installing.try_lock().unwrap();
        assert!(offers.installing.try_lock().is_err());
        let next = reads.updates.begin(key(page, 2)).unwrap();
        assert!(flag.check().is_err());
        assert!(reads.updates.follow(first).is_err());
        let reloaded = key(reads.new_page(), 1);
        assert!(next.check().is_err());
        assert!(offers.confirm(reloaded, "2.0.0", &package()).is_err());
        let current = reads.updates.begin(reloaded).unwrap();
        offers.show(reloaded, &current, Some(package())).unwrap();
        assert!(offers.show(first, &flag, None).is_err());
        assert!(offers.confirm(reloaded, "2.0.0", &package()).is_ok());
        assert!(offers.confirm(first, "2.0.0", &package()).is_err());
        let last = key(reads.new_page(), 1);
        let active = reads.updates.begin(last).unwrap();
        assert_eq!(offers.show(last, &active, None), Ok(None));
        assert!(offers.confirm(reloaded, "2.0.0", &package()).is_err());
    }
}
