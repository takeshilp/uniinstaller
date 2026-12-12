//! The console: whether stdin is one, a prompt, Ctrl+C.
use std::io::{BufRead, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use windows::core::BOOL;
use windows::Win32::System::Console::{CTRL_C_EVENT, SetConsoleCtrlHandler};

pub fn stdin_is_console() -> bool {
    std::io::stdin().is_terminal()
}

/// One line from stdin after the prompt (the prompt goes to stderr, so stdout stays the result). EOF is an empty answer, which every prompt reads as "no".
pub fn ask(prompt: &str) -> String {
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    line
}

static STOP: OnceLock<Arc<AtomicBool>> = OnceLock::new();
static PRESSED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn on_ctrl(kind: u32) -> BOOL {
    // The first Ctrl+C stops the wait: nothing is killed, the uninstaller goes on and its operation stays Running. A second press (or any other event)
    // is left to the default handler, which ends `uni`. The uninstaller is not a console child (ShellExecuteEx), so it never gets the event.
    if kind == CTRL_C_EVENT && !PRESSED.swap(true, Ordering::SeqCst) {
        if let Some(s) = STOP.get() {
            s.store(true, Ordering::SeqCst);
        }
        return BOOL(1);
    }
    BOOL(0)
}

/// Makes the first Ctrl+C set `stop`.
pub fn stop_on_ctrl_c(stop: Arc<AtomicBool>) {
    if STOP.set(stop).is_ok() {
        // SAFETY: the handler only touches statics and returns at once.
        let _ = unsafe { SetConsoleCtrlHandler(Some(on_ctrl), true) };
    }
}
