//! The current page may save only the immutable preview it requested. The folder comes from a native dialog.
use crate::read_job::{Flag, Key, Reads};
use crate::{Res, blocking, s, windows_build};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use uni_core::diagnostics::{self, Report};
use uni_core::{env::Env, store::Other};

const CHANGED: &str = "DIAGNOSTIC_CHANGED";
pub type Previews = Slot<Report>;

pub struct Slot<R> {
    ready: Mutex<Option<(Key, R)>>,
    picker: Mutex<()>,
}

impl<R> Default for Slot<R> {
    fn default() -> Self {
        Self {
            ready: Mutex::new(None),
            picker: Mutex::new(()),
        }
    }
}

impl<R: Clone> Slot<R> {
    fn publish(&self, read: Key, flag: &Flag, report: R) -> Res<R> {
        let mut ready = self.ready.lock().map_err(|_| CHANGED)?;
        flag.check()?;
        *ready = Some((read, report.clone()));
        Ok(report)
    }

    fn clear(&self, read: Key) {
        if let Ok(mut ready) = self.ready.lock() {
            ready.take_if(|(key, _)| *key == read);
        }
    }

    fn save(
        &self,
        reads: &Reads,
        read: Key,
        pick: impl FnOnce() -> Option<PathBuf>,
        write: impl FnOnce(&R, &Path) -> Res<String>,
    ) -> Res<Option<String>> {
        let _dialog = self.picker.try_lock().map_err(|_| CHANGED)?;
        let flag = reads.diagnostics.follow(read).map_err(|_| CHANGED)?;
        let report = self
            .ready
            .lock()
            .map_err(|_| CHANGED)?
            .as_ref()
            .filter(|(key, _)| *key == read)
            .map(|(_, r)| r.clone())
            .ok_or(CHANGED)?;
        let Some(dir) = pick() else { return Ok(None) };
        // A page reload, navigation or a newer preview while the picker was open retires the old request.
        flag.check().map_err(|_| CHANGED)?;
        let name = write(&report, &dir)?;
        self.clear(read);
        Ok(Some(name))
    }
}

#[tauri::command]
pub async fn diagnostic_preview(
    env: State<'_, Env>,
    other: State<'_, Other>,
    reads: State<'_, Reads>,
    slot: State<'_, Previews>,
    read: Key,
) -> Res<Report> {
    let flag = reads.diagnostics.begin(read)?;
    let own = env.inner().clone();
    let inventory = flag
        .clone()
        .run(&reads.inventories, move |_| {
            Ok(diagnostics::inventory(&own))
        })
        .await?;
    let (own, other) = (env.inner().clone(), other.inner().clone());
    let report = flag
        .clone()
        .run(&reads.histories, move |stop| {
            let version = [
                env!("CARGO_PKG_VERSION_MAJOR"),
                env!("CARGO_PKG_VERSION_MINOR"),
                env!("CARGO_PKG_VERSION_PATCH"),
            ]
            .map(|part| part.parse().expect("numeric Cargo version"));
            s(inventory.preview(&own, &other, version, windows_build(), stop))
        })
        .await?;
    slot.publish(read, &flag, report)
}

#[tauri::command]
pub async fn startup_history(
    env: State<'_, Env>,
    reads: State<'_, Reads>,
    slot: State<'_, Previews>,
    read: Key,
) -> Res<(uni_core::startup::History, Report)> {
    let flag = reads.diagnostics.begin(read)?;
    let own = env.inner().clone();
    let (history, report) = flag.clone().run(&reads.inventories, move |_| {
        let history = uni_core::startup::history(&own);
        let report = s(Report::startup(&history))?;
        Ok((history, report))
    }).await?;
    Ok((history, slot.publish(read, &flag, report)?))
}

#[tauri::command]
pub fn diagnostic_cancel(reads: State<Reads>, slot: State<Previews>, read: Key) {
    reads.diagnostics.cancel(read);
    slot.clear(read);
}

#[tauri::command]
pub async fn diagnostic_save(app: AppHandle, read: Key, title: String) -> Res<Option<String>> {
    blocking(move || {
        app.state::<Previews>().save(
            &app.state::<Reads>(),
            read,
            || {
                let mut dialog = app.dialog().file().set_title(title);
                if let Some(window) = app.get_webview_window("main") {
                    dialog = dialog.set_parent(&window);
                }
                let env = app.state::<Env>();
                if env.sandbox
                    && let Some(root) = env.data_dir.parent()
                {
                    dialog = dialog.set_directory(root);
                }
                dialog
                    .blocking_pick_folder()
                    .and_then(|f| f.into_path().ok())
            },
            |report, dir| {
                let path = s(report.save(dir))?;
                path.file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_owned)
                    .ok_or_else(|| diagnostics::WRITE.into())
            },
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(page: u64, seq: u64) -> Key {
        serde_json::from_value(serde_json::json!({ "page": page, "seq": seq })).unwrap()
    }

    #[test]
    fn only_a_current_preview_can_open_the_picker_and_only_one_save_consumes_it() {
        let slot = Slot::default();
        let reads = Reads::default();
        let k = key(reads.new_page(), 1);
        let flag = reads.diagnostics.begin(k).unwrap();
        let never = || -> Option<PathBuf> { panic!("no picker") };
        let no_write = |_: &&str, _: &Path| -> Res<String> { panic!("no write") };
        assert!(slot.save(&reads, k, never, no_write).is_err());
        slot.publish(k, &flag, "shown").unwrap();
        assert_eq!(slot.save(&reads, k, || None, no_write), Ok(None));
        let folder = || Some(PathBuf::from("chosen"));
        assert!(
            slot.save(&reads, k, folder, |_, _| Err("WRITE".into()))
                .is_err()
        );
        let saved = slot.save(
            &reads,
            k,
            || {
                assert!(slot.save(&reads, k, never, no_write).is_err());
                folder()
            },
            |text, dir| {
                assert_eq!((*text, dir), ("shown", Path::new("chosen")));
                Ok("file.json".into())
            },
        );
        assert_eq!(saved, Ok(Some("file.json".into())));
        assert!(slot.save(&reads, k, never, no_write).is_err());
    }

    #[test]
    fn late_publish_old_cancel_and_page_reload_cannot_substitute_a_report() {
        let slot = Slot::default();
        let reads = Reads::default();
        let page = reads.new_page();
        let (first, next) = (key(page, 1), key(page, 2));
        let flag = reads.diagnostics.begin(first).unwrap();
        slot.publish(first, &flag, 1).unwrap();
        let no_write = |_: &u32, _: &Path| -> Res<String> { panic!("no stale write") };
        assert!(
            slot.save(
                &reads,
                first,
                || {
                    let later = reads.diagnostics.begin(next).unwrap();
                    slot.publish(next, &later, 2).unwrap();
                    Some(PathBuf::from("obsolete"))
                },
                no_write
            )
            .is_err()
        );
        assert!(slot.publish(first, &flag, 3).is_err());
        reads.diagnostics.cancel(first);
        slot.clear(first);
        assert_eq!(slot.save(&reads, next, || None, no_write), Ok(None));
        assert!(
            slot.save(
                &reads,
                next,
                || {
                    reads.new_page();
                    Some(PathBuf::from("obsolete"))
                },
                no_write
            )
            .is_err()
        );
        assert!(
            slot.save(&reads, next, || panic!("no stale picker"), no_write)
                .is_err()
        );
    }
}
