//! Startup watchdog (docs/explorer-menu.md, "The hang"). Tauri builds the configured window before the `setup` hook, and wry waits for the WebView2
//! environment with no timeout, so a machine where WebView2 never comes up leaves a process with no window and no way to tell the user. A thread
//! waits for `setup` to run; if it has not run in `TIMEOUT`, a native message box says what is wrong and the process ends with `EXIT_CODE`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW};
use windows::core::{HSTRING, w};

/// 30 s: a cold WebView2 start on a slow machine (first run, antivirus scan, a busy disk) takes a few seconds, rarely ten; a start that took 30 s is not coming.
pub const TIMEOUT: Duration = Duration::from_secs(30);
/// The exit code after the box was closed; the helper uses its own codes (`helper::exit`), 2 is a bad sandbox variable.
pub const EXIT_CODE: i32 = 3;
/// The one native-only string of the program: it is shown before any webview exists, so `ui/strings.js` cannot serve it (docs/ui.md).
pub const MESSAGE: &str = "Окно программы не открылось за 30 секунд. Похоже, компонент Microsoft Edge WebView2 не работает. Переустановите WebView2 Runtime с сайта Microsoft и запустите программу снова.";

/// The exit code after a portable start was refused or its window could not be built (docs/portable.md). The signature worker and the helper's `STORE`
/// code are also 4; those are other process modes and never read together with this one.
pub const PORTABLE_EXIT: i32 = 4;
/// Native-only strings of the portable copy (docs/portable.md, docs/ui.md): shown before any webview exists, or when it could not be built.
pub const PORTABLE_NETWORK: &str = "Переносная версия не запускается из сетевой папки. Скопируйте папку программы на этот компьютер.";
pub fn portable_read_only(path: &str) -> String {
    format!("Переносная версия не может писать в свою папку {path}. Скопируйте папку туда, где есть права на запись.")
}
pub fn portable_window_failed(error: &str) -> String {
    format!("Окно не открылось: {error}. Установите Microsoft Edge WebView2 Runtime с сайта Microsoft.")
}

/// A topmost error box with no owner window (none exists yet).
pub fn message_box(text: &str) {
    let text = HSTRING::from(text);
    // SAFETY: both strings are NUL-terminated and outlive the call; no owner window.
    unsafe { MessageBoxW(None, &text, w!("Uniinstaller"), MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND) };
}

/// Waits up to `timeout` for `ready`; `on_stuck` runs once, only if the flag stayed unset. The thread ends quietly when the flag is set.
pub fn watch(ready: Arc<AtomicBool>, timeout: Duration, on_stuck: impl FnOnce() + Send + 'static) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if ready.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !ready.load(Ordering::SeqCst) {
            on_stuck();
        }
    })
}

/// The real watchdog: the box (no owner window exists, so it is topmost and takes the foreground), then the exit unless setup ran while it was open. `log` gets one line when it fires.
// shortcut: while a box is open a later menu click starts another process that waits and shows its own box after 30 s (the pipe exists only after `setup`), upgrade: create the pipe before the window and let a stuck first process refuse hand-offs, or end the second one when it finds a stuck first.
pub fn start(ready: Arc<AtomicBool>, log: fn(&str)) {
    let late = ready.clone();
    watch(ready, TIMEOUT, move || {
        log("watchdog fired: setup did not run in time, showing the message box");
        message_box(MESSAGE);
        // A slow WebView2 may have come up while the box was open: then the window works and the process stays.
        if late.load(Ordering::SeqCst) {
            log("watchdog: box closed, setup ran meanwhile, staying");
            return;
        }
        log("watchdog: box closed, exiting");
        std::process::exit(EXIT_CODE);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn the_callback_runs_once_only_when_the_flag_stays_unset() {
        let hits = Arc::new(AtomicU32::new(0));
        let h = hits.clone();
        watch(Arc::new(AtomicBool::new(false)), Duration::from_millis(150), move || {
            h.fetch_add(1, Ordering::SeqCst);
        })
        .join()
        .unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // set before the end: the thread ends quietly
        let ready = Arc::new(AtomicBool::new(false));
        let h = hits.clone();
        let t = watch(ready.clone(), Duration::from_secs(5), move || {
            h.fetch_add(10, Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(120));
        ready.store(true, Ordering::SeqCst);
        let t0 = Instant::now();
        t.join().unwrap();
        assert!(t0.elapsed() < Duration::from_secs(1), "the thread ended at once, not at the timeout");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // set from the start: never fires
        watch(Arc::new(AtomicBool::new(true)), Duration::from_millis(100), || panic!("must not run")).join().unwrap();
    }

    #[test]
    fn the_portable_messages_are_russian_and_carry_their_values() {
        assert!(PORTABLE_NETWORK.contains("сетевой папки"));
        assert!(portable_read_only(r"D:\Uni").contains(r"D:\Uni") && portable_read_only("x").contains("права на запись"));
        assert!(portable_window_failed("boom").contains("boom") && portable_window_failed("x").contains("WebView2"));
        assert_ne!(PORTABLE_EXIT, 0);
    }

    #[test]
    fn the_message_is_russian_and_names_webview2() {
        assert!(MESSAGE.contains("WebView2") && MESSAGE.contains("30 секунд"));
        assert_ne!(EXIT_CODE, 0);
    }
}
