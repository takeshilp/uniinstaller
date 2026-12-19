//! Startup watchdog (docs/explorer-menu.md). The same thread owns the early error and the 30 s
//! timeout, so a runtime failure can never leave a second box waiting behind the first one.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW};
use windows::core::{HSTRING, w};

pub const TIMEOUT: Duration = Duration::from_secs(30);
/// The helper uses its own codes (`helper::exit`), 2 is a bad sandbox variable.
pub const EXIT_CODE: i32 = 3;
pub const MESSAGE: &str = env!("UNI_STARTUP_WEBVIEW_TIMEOUT");

/// The exit code after a portable start was refused or its window could not be built (docs/portable.md). The signature worker and the helper's `STORE`
/// code are also 4; those are other process modes and never read together with this one.
pub const PORTABLE_EXIT: i32 = 4;
pub const PORTABLE_NETWORK: &str = env!("UNI_STARTUP_PORTABLE_NETWORK");
pub fn portable_read_only(path: &str) -> String {
    env!("UNI_STARTUP_PORTABLE_READ_ONLY").replace("{path}", path)
}
pub fn portable_window_failed(error: &str) -> String {
    env!("UNI_STARTUP_PORTABLE_WINDOW_FAILED").replace("{error}", error)
}

/// A topmost error box with no owner window (none exists yet).
pub fn message_box(text: &str) {
    let text = HSTRING::from(text);
    // SAFETY: both strings are NUL-terminated and outlive the call; no owner window.
    unsafe { MessageBoxW(None, &text, w!("Uniinstaller"), MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND) };
}

enum Startup {
    Ready,
    Failed(String, i32),
}

fn runtime_error(version: Option<&str>, portable: bool) -> Option<Startup> {
    version.filter(|s| !s.trim().is_empty()).is_none().then(|| Startup::Failed(env!("UNI_STARTUP_WEBVIEW_MISSING").into(), if portable { PORTABLE_EXIT } else { EXIT_CODE }))
}

/// Only a working window can cancel the timeout while its message box is open.
fn wait_for_window(rx: Receiver<Startup>, timeout: Duration, show: impl FnOnce(&str), log: fn(&str)) -> Option<i32> {
    match rx.recv_timeout(timeout) {
        Ok(Startup::Ready) | Err(RecvTimeoutError::Disconnected) => None,
        Ok(Startup::Failed(text, code)) => {
            show(&text);
            Some(code)
        }
        Err(RecvTimeoutError::Timeout) => {
            log("watchdog fired: setup did not run in time, showing the message box");
            show(MESSAGE);
            match rx.try_recv() {
                Ok(Startup::Ready) => {
                    log("watchdog: box closed, setup ran meanwhile, staying");
                    None
                }
                Ok(Startup::Failed(_, code)) => Some(code),
                Err(_) => Some(EXIT_CODE),
            }
        }
    }
}

pub struct Watchdog {
    tx: Sender<Startup>,
    thread: std::thread::JoinHandle<()>,
}

impl Watchdog {
    pub fn ready(&self) {
        let _ = self.tx.send(Startup::Ready);
    }

    fn fail(self, failure: Startup) -> ! {
        let _ = self.tx.send(failure);
        // Keep the main thread alive until the box is dismissed. Normally the watchdog exits the process.
        let _ = self.thread.join();
        std::process::exit(EXIT_CODE)
    }

    pub fn portable_failed(self, error: &str) -> ! {
        self.fail(Startup::Failed(portable_window_failed(error), PORTABLE_EXIT))
    }
}

/// Check the same loader as Tauri before it can open its own blocking "Runtime not installed" dialog.
/// No search for executables or change to the user's WebView2 configuration.
// shortcut: while a startup error box is open a later menu click can start another process with its own box (the pipe exists only after `setup`), upgrade: create the pipe before the window and let a stuck first process refuse hand-offs, or end the second one when it finds a stuck first.
pub fn start(portable: bool, log: fn(&str)) -> Watchdog {
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        if let Some(code) = wait_for_window(rx, TIMEOUT, message_box, log) {
            log("watchdog: box closed, exiting");
            std::process::exit(code);
        }
    });
    let watchdog = Watchdog { tx, thread };
    if let Some(error) = runtime_error(tauri::webview_version().ok().as_deref(), portable) {
        log("WebView2 runtime unavailable");
        watchdog.fail(error);
    }
    watchdog
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn the_callback_runs_once_only_when_the_window_is_not_ready() {
        let (tx, rx) = mpsc::channel();
        let mut hits = 0;
        let start = Instant::now();
        let timeout = Duration::from_millis(150);
        assert_eq!(wait_for_window(rx, timeout, |_| hits += 1, |_| {}), Some(EXIT_CODE));
        assert!(start.elapsed() >= timeout);
        assert_eq!(hits, 1);
        drop(tx);

        // Signalling before the deadline ends the wait promptly, whether it arrives before or during the wait.
        for delay in [Duration::ZERO, Duration::from_millis(120)] {
            let (tx, rx) = mpsc::channel();
            let t = std::thread::spawn(move || wait_for_window(rx, Duration::from_secs(5), |_| panic!("must not run"), |_| {}));
            std::thread::sleep(delay);
            tx.send(Startup::Ready).unwrap();
            let t0 = Instant::now();
            assert_eq!(t.join().unwrap(), None);
            assert!(t0.elapsed() < Duration::from_secs(1), "the thread ended at once, not at the timeout");
        }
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

    #[test]
    fn a_missing_runtime_gets_one_immediate_localized_error_in_either_mode() {
        assert!(runtime_error(Some("159.0.4402.72"), false).is_none());
        for (version, portable, code) in [(None, false, EXIT_CODE), (None, true, PORTABLE_EXIT), (Some("  "), true, PORTABLE_EXIT)] {
            let failure = runtime_error(version, portable).unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(failure).unwrap();
            let mut shown = Vec::new();
            let result = wait_for_window(rx, Duration::ZERO, |text| shown.push(text.to_owned()), |_| {});
            assert_eq!(result, Some(code));
            assert_eq!(shown.len(), 1);
            assert!(shown[0].contains("WebView2 Runtime") && shown[0].contains("Установите") && !shown[0].contains("30 секунд"));
        }
    }

    #[test]
    fn only_a_late_success_keeps_the_app_open_after_the_timeout_box() {
        for (late, code) in [(Startup::Ready, None), (Startup::Failed("late error".into(), PORTABLE_EXIT), Some(PORTABLE_EXIT))] {
            let (tx, rx) = std::sync::mpsc::channel();
            let result = wait_for_window(
                rx,
                Duration::ZERO,
                |text| {
                    assert_eq!(text, MESSAGE);
                    tx.send(late).unwrap();
                },
                |_| {},
            );
            assert_eq!(result, code);
        }
    }
}
