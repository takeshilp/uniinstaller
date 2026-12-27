//! The second feed read can withdraw the displayed offer, but cannot replace what the user approved.
mod offer;
mod progress;

use crate::read_job::{Flag, Key, Reads};
use crate::{Portable, Res, lock, update_guard, update_ready, update_wait_reason};
use offer::Offer;
use progress::{CANCELLED, Progress};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, EventTarget, Manager, State, WebviewWindow};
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
    owner: isize,
    offer: Offer,
    url: String,
    signature: String,
}

impl Package {
    fn from_update(u: &Update, owner: isize) -> Self {
        Self {
            owner,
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
    fn show(&self, read: Key, flag: &Flag, package: Option<Package>) -> Res<Option<Offer>> {
        let mut shown = lock(&self.shown);
        flag.check()?;
        *shown = package.map(|p| (read, p));
        Ok(shown.as_ref().map(|(_, p)| p.offer.clone()))
    }

    fn cancel(&self, reads: &Reads, read: Key) {
        reads.updates.cancel(read);
        lock(&self.shown).take_if(|(key, _)| *key == read);
    }

    // Consume this read before a fallible check. A late click cannot discard a newer page's offer.
    fn take(&self, read: Key, flag: &Flag, version: &str, owner: isize) -> Res<Package> {
        let mut shown = lock(&self.shown);
        flag.check().map_err(|_| CHANGED)?;
        if shown
            .as_ref()
            .is_none_or(|(key, p)| *key != read || p.owner != owner)
        {
            return Err(CHANGED.into());
        }
        let (_, package) = shown.take().ok_or(CHANGED)?;
        if package.offer.offered != version {
            return Err(CHANGED.into());
        }
        if let Some(reason) = package.offer.wait_reason {
            return Err(reason.into());
        }
        Ok(package)
    }
}

impl Package {
    fn confirm(&self, fresh: &Self) -> Res<()> {
        if self != fresh {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}

// Tauri compares windows by label only. A replacement under the same label cannot claim an old offer.
fn owner(window: &WebviewWindow) -> Res<isize> {
    window
        .hwnd()
        .map(|hwnd| hwnd.0 as isize)
        .map_err(|_| CANCELLED.into())
}

fn current(window: &WebviewWindow, id: isize, flag: &Flag) -> bool {
    window
        .get_webview_window(window.label())
        .is_some_and(|w| owner(&w) == Ok(id))
        && flag.check().is_ok()
}

// Callback return values cannot cancel a stalled updater. Drop its pending future when consent expires.
async fn while_current<T>(live: impl Fn() -> bool, work: impl Future<Output = T>) -> Res<T> {
    let mut work = std::pin::pin!(work);
    while live() {
        if let Ok(result) = tokio::time::timeout(Duration::from_millis(250), &mut work).await {
            if live() {
                return Ok(result);
            }
            break;
        }
    }
    Err(CANCELLED.into())
}

async fn check(app: &AppHandle) -> Res<Option<Update>> {
    app.updater()
        .map_err(|_| "UPDATE_CHECK")?
        .check()
        .await
        .map_err(|_| "UPDATE_CHECK".into())
}

#[tauri::command]
pub async fn update_check(
    window: WebviewWindow,
    reads: State<'_, Reads>,
    offers: State<'_, Offers>,
    read: Key,
) -> Res<Option<Offer>> {
    let app = window.app_handle();
    update_guard(app.state::<Portable>().active())?;
    let id = owner(&window)?;
    let flag = reads.updates.begin(read)?;
    let result = while_current(|| current(&window, id, &flag), check(app)).await??;
    let package = result.as_ref().map(|update| {
        let mut package = Package::from_update(update, id);
        package.offer.wait_reason = update_wait_reason(app);
        package
    });
    offers.show(read, &flag, package)
}

#[tauri::command]
pub fn update_cancel(reads: State<'_, Reads>, offers: State<'_, Offers>, read: Key) {
    offers.cancel(&reads, read);
}

// shortcut: the updater has no automatic rollback. Revisit after a tested recovery across journal versions.
#[tauri::command]
pub async fn update_install(
    window: WebviewWindow,
    reads: State<'_, Reads>,
    offers: State<'_, Offers>,
    read: Key,
    version: String,
) -> Res<()> {
    let app = window.app_handle();
    update_guard(app.state::<Portable>().active())?;
    let _exclusive = offers.installing.try_lock().map_err(|_| "operation")?;
    let flag = reads.updates.follow(read).map_err(|_| CHANGED)?;
    let id = owner(&window)?;
    let shown = offers.take(read, &flag, &version, id)?;
    let live = || current(&window, id, &flag);
    let mut progress = Progress::start(read, |event| {
        live()
            && window
                .emit_to(
                    EventTarget::webview_window(window.label()),
                    "update-progress",
                    event,
                )
                .is_ok()
    })?;
    progress.check(update_ready(app))?;
    let result = while_current(live, check(app)).await?;
    let update =
        progress.check(result.and_then(|offer| offer.ok_or_else(|| "UPDATE_WITHDRAWN".into())))?;
    progress.check(shown.confirm(&Package::from_update(&update, id)))?;
    progress.check(update_ready(app))?;
    let progress = Mutex::new(progress);
    let bytes = while_current(
        || live() && lock(&progress).connected(),
        update.download(
            |size, total| lock(&progress).chunk(size, total, Instant::now()),
            || lock(&progress).eof(),
        ),
    )
    .await?;
    // A long download can outlive the page or overlap a new helper, CLI, trace or queue.
    let progress = progress
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    progress.handoff(
        bytes.ok(),
        || update_ready(app),
        live,
        |bytes| update.install(bytes).map_err(|_| "UPDATE_INSTALL".into()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn losing_the_window_or_key_drops_even_a_stalled_transfer() {
        use std::{cell::Cell, future::pending};
        tauri::async_runtime::block_on(async {
            let open = Cell::new(true);
            let mut installs = 0;
            let stalled = async {
                open.set(false);
                pending::<()>().await;
            };
            let result = while_current(|| open.get(), stalled).await;
            if result.is_ok() {
                installs += 1;
            }
            assert_eq!(result, Err(CANCELLED.into()));

            let reads = Reads::default();
            let read = serde_json::from_value(serde_json::json!({"page":reads.new_page(),"seq":1}))
                .unwrap();
            let flag = reads.updates.begin(read).unwrap();
            let result = while_current(|| flag.check().is_ok(), async {
                reads.updates.cancel(read)
            })
            .await;
            if result.is_ok() {
                installs += 1;
            }
            assert_eq!(result, Err(CANCELLED.into()));
            assert_eq!(installs, 0);
        });
    }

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

    fn trace_fixture() -> uni_core::trace::Session {
        uni_core::trace::Session {
            launch: Default::default(),
            before: Default::default(),
            started_ms: 0,
            native: None,
        }
    }

    #[test]
    fn trace_workers_exclude_updates_and_other_phases_even_without_a_session() {
        let slot = crate::TraceSlot::default();
        let phase = |worker: &crate::TraceSlot| {
            assert!(worker.get().session.is_none());
            assert!(worker.blocks_update());
            assert!(worker.reserve().is_err());
        };
        tauri::async_runtime::block_on(async {
            let begin = slot.reserve().unwrap();
            begin
                .run(move |worker| {
                    phase(worker);
                    worker.publish(trace_fixture())
                })
                .await
                .unwrap();
            assert!(slot.blocks_update());
            let install = slot.reserve().unwrap();
            let mut session = slot.get().session.take().unwrap();
            install
                .run(move |worker| {
                    phase(worker);
                    session.native = Some(Default::default());
                    worker.publish(session)
                })
                .await
                .unwrap();
            assert!(slot.blocks_update());
            let finish = slot.reserve().unwrap();
            assert!(slot.get().session.take().unwrap().native.is_some());
            let result: Res<()> = finish
                .run(move |worker| {
                    phase(worker);
                    Err("fixture journal error".into())
                })
                .await;
            assert_eq!(result, Err("fixture journal error".into()));
            assert!(!slot.blocks_update());

            let queued = slot.reserve().unwrap();
            slot.cancel();
            assert!(slot.blocks_update());
            let result: Res<()> = queued.run(|_| panic!("cancelled worker started")).await;
            assert_eq!(result, Err("cancelled".into()));
            assert!(!slot.blocks_update());
        });
    }

    #[test]
    fn cancelling_a_trace_and_dropping_the_awaiter_does_not_release_the_worker() {
        use std::sync::mpsc::channel;
        use std::task::{Context, Waker};
        use std::time::{Duration, Instant};

        let timeout = Duration::from_secs(10);
        let slot = crate::TraceSlot::default();
        let (entered, started) = channel();
        let (release, wait) = channel();
        let (completed, result) = channel();
        let work = slot.reserve().unwrap();
        let mut future = Box::pin(work.run(move |worker| {
            entered.send(()).unwrap();
            wait.recv_timeout(timeout).unwrap();
            completed.send(worker.publish(trace_fixture())).unwrap();
            Ok(())
        }));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut cx).is_pending());
        started.recv_timeout(timeout).unwrap();
        drop(future);
        slot.cancel();
        assert!(slot.blocks_update());
        assert!(slot.reserve().is_err());
        release.send(()).unwrap();
        assert_eq!(
            result.recv_timeout(timeout).unwrap(),
            Err("cancelled".into())
        );
        let deadline = Instant::now() + timeout;
        while slot.blocks_update() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!slot.blocks_update());
        assert!(slot.get().session.is_none());
    }

    #[test]
    fn cancelling_a_check_rejects_late_replies_and_install_ipc_only_for_that_read() {
        let reads = Reads::default();
        let offers = Offers::default();
        let page = reads.new_page();
        let key = |seq| serde_json::from_value(serde_json::json!({"page":page,"seq":seq})).unwrap();
        let package = || Package {
            owner: 1,
            offer: Offer::new("0.3.0", "0.4.0", None),
            url: "local-test".into(),
            signature: "test".into(),
        };
        let mut attempts = 0;
        let mut request = |read| -> Res<()> {
            let flag = reads.updates.follow(read)?;
            offers.take(read, &flag, "0.4.0", 1)?;
            attempts += 1;
            Ok(())
        };
        offers.cancel(&reads, key(1));
        assert!(reads.updates.begin(key(1)).is_err());
        assert!(request(key(1)).is_err());

        let running = reads.updates.begin(key(2)).unwrap();
        offers.cancel(&reads, key(2));
        assert!(offers.show(key(2), &running, Some(package())).is_err());
        assert!(request(key(2)).is_err());

        let displayed = reads.updates.begin(key(3)).unwrap();
        offers.show(key(3), &displayed, Some(package())).unwrap();
        offers.cancel(&reads, key(3));
        assert!(lock(&offers.shown).is_none());
        assert!(request(key(3)).is_err());

        let fresh = reads.updates.begin(key(4)).unwrap();
        offers.show(key(4), &fresh, Some(package())).unwrap();
        offers.cancel(&reads, key(3));
        assert!(request(key(3)).is_err());
        assert_eq!(request(key(4)), Ok(()));
        assert_eq!(attempts, 1);
    }

    #[test]
    fn helper_startup_already_blocks_an_update_before_the_client_connects() {
        use crate::{HelperSlot, HelperState};
        let helper = HelperSlot::new(HelperState::Starting {});
        assert!(!helper.connected());
        assert!(helper.blocks_update());
        *lock(&helper.state) = HelperState::On {
            version: "fixture".into(),
        };
        assert!(helper.blocks_update());
        *lock(&helper.state) = HelperState::Off {};
        assert!(!helper.blocks_update());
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
            owner: 1,
            offer: Offer::new("1.0.0", "2.0.0", None),
            url: "local-test".into(),
            signature: "test".into(),
        };
        assert!(offers.take(first, &flag, "2.0.0", 1).is_err());
        let shown = offers.show(first, &flag, Some(package())).unwrap().unwrap();
        assert!(shown == package().offer);
        assert!(offers.take(key(page, 2), &flag, "2.0.0", 1).is_err());
        assert!(offers.take(first, &flag, "2.0.0", 2).is_err());
        let approved = offers.take(first, &flag, "2.0.0", 1).unwrap();
        assert!(approved.confirm(&package()).is_ok());
        // A failed second feed read, a withdrawal or a failed download cannot reuse consent.
        assert!(offers.take(first, &flag, "2.0.0", 1).is_err());
        offers.show(first, &flag, Some(package())).unwrap();
        assert!(offers.take(first, &flag, "1.0.0", 1).is_err());
        assert!(offers.take(first, &flag, "2.0.0", 1).is_err());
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
            assert_eq!(approved.confirm(&changed), Err(CHANGED.into()));
        }
        let _held = offers.installing.try_lock().unwrap();
        assert!(offers.installing.try_lock().is_err());
        let next = reads.updates.begin(key(page, 2)).unwrap();
        assert!(flag.check().is_err());
        assert!(reads.updates.follow(first).is_err());
        let reloaded = key(reads.new_page(), 1);
        assert!(next.check().is_err());
        assert!(offers.take(reloaded, &next, "2.0.0", 1).is_err());
        let current = reads.updates.begin(reloaded).unwrap();
        offers.show(reloaded, &current, Some(package())).unwrap();
        assert!(offers.show(first, &flag, None).is_err());
        assert!(offers.take(first, &flag, "2.0.0", 1).is_err());
        assert!(offers.take(reloaded, &current, "2.0.0", 1).is_ok());
        let next = key(reads.new_page(), 1);
        let active = reads.updates.begin(next).unwrap();
        offers.show(next, &active, Some(package())).unwrap();
        let last = key(reads.new_page(), 1);
        let active = reads.updates.begin(last).unwrap();
        assert!(offers.show(last, &active, None).unwrap().is_none());
        assert!(lock(&offers.shown).is_none());
        assert!(offers.take(reloaded, &current, "2.0.0", 1).is_err());
    }

    #[test]
    fn a_displayable_blocked_offer_cannot_be_claimed_even_after_the_blocker_clears() {
        let offers = Offers::default();
        let reads = Reads::default();
        let page = reads.new_page();
        for (i, code) in [
            "portable",
            "helper",
            "operation",
            "trace",
            "batch",
            "restorePoint",
            "otherInstance",
            "unknown",
        ]
        .into_iter()
        .enumerate()
        {
            let read =
                serde_json::from_value(serde_json::json!({"page": page, "seq": i+1})).unwrap();
            let flag = reads.updates.begin(read).unwrap();
            let mut offer = Offer::new("0.15.0", "0.15.1", Some("Notes"));
            offer.wait_reason = Some(code);
            let package = Package {
                owner: 1,
                offer,
                url: "local-test".into(),
                signature: "test".into(),
            };
            let shown = offers.show(read, &flag, Some(package)).unwrap().unwrap();
            assert_eq!(shown.wait_reason, Some(code));
            assert_eq!(
                offers.take(read, &flag, "0.15.1", 1).err().as_deref(),
                Some(code)
            );
            assert!(offers.take(read, &flag, "0.15.1", 1).is_err());
        }
    }
}
