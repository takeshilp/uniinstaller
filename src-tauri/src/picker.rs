//! The overlay picker (roadmap 3b, docs/window-pick.md): the user points at a window and clicks; the core is told which one.
//!
//! What it does to the desktop: one transparent topmost window over every monitor (it takes the mouse and the keyboard while it is up), a highlight frame
//! and a name label that never take a click. It sends no input to any window, posts no message to another process and never activates another program.
//! It ends on a click, Enter, Esc, a right click, Tab (the window list), a loss of the foreground, a display change, a session lock or 120 s without
//! input. A watchdog thread makes the overlay harmless from outside if its message loop stops answering, and a guard destroys its windows on any exit.
use super::finder::{BusyGuard, FinderBusy, FinderSlot};
use super::{Res, blocking};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};
use uni_core::finder::{self, Win};
use uni_core::model::FinderVia;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_RETURN, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const IDLE_LIMIT: Duration = Duration::from_secs(120);
const HARD_LIMIT: Duration = Duration::from_secs(130);
const SNAPSHOT_AGE: Duration = Duration::from_millis(500);
const FOCUS_RECHECK: Duration = Duration::from_millis(300);
const WM_TIMER_ID: usize = 1;
const FAILED: &str = "FINDER_FAILED";
const NO_FOCUS: &str = "FINDER_NO_FOCUS";

/// How the pick ended, for the page: the window to map is already bound in the finder slot.
#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum PickEnd {
    #[serde(rename_all = "camelCase")]
    Picked { name: String, title: Option<String> },
    #[serde(rename_all = "camelCase")]
    Cancelled { restored: bool },
    List,
}

/// The texts of the overlay, from `ui/strings.js`: the window title (what a screen reader says) and the label of a process without a name.
#[derive(Deserialize)]
pub(crate) struct PickStrings {
    title: String,
    unknown: String,
}

enum Ending {
    Pick(isize, u32, FinderVia),
    Cancel,
    LostFocus,
    List,
}

enum Msg {
    Ready,
    NoFocus,
    End { ending: Ending, restored: bool },
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------------------------------------------------------------------

// shortcut: the highlight frame is one 3 px line without the 1 px inner contrast line, and the label uses the system GUI font at the system DPI, not the target
// monitor's, upgrade: draw both lines and read SystemParametersInfoForDpi at the monitor DPI if the frame is hard to see on some wallpaper or the label is too small.
/// The frame's line width in pixels at a DPI (3 px at 96).
fn thickness(dpi: u32) -> i32 {
    ((3 * dpi as i32 + 48) / 96).max(2)
}

/// Where the name label goes: below and right of the cursor, flipped to the other side when it would leave the work area, then clamped into it.
fn place_label(cursor: (i32, i32), size: (i32, i32), work: [i32; 4]) -> (i32, i32) {
    let (mut x, mut y) = (cursor.0 + 16, cursor.1 + 24);
    if x + size.0 > work[2] {
        x = cursor.0 - 16 - size.0;
    }
    if y + size.1 > work[3] {
        y = cursor.1 - 24 - size.1;
    }
    (x.clamp(work[0], (work[2] - size.0).max(work[0])), y.clamp(work[1], (work[3] - size.1).max(work[1])))
}

/// The label text: the program file, then the window title, with bidi and invisible characters made visible.
fn label_text(name: Option<&str>, title: &str, unknown: &str) -> String {
    let name = name.unwrap_or(unknown);
    let text = if title.is_empty() { name.to_string() } else { format!("{name} \u{2014} {title}") };
    finder::mark_invisible(&text).chars().take(160).collect()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// The overlay thread
// ---------------------------------------------------------------------------------------------------------------------------------------

struct St {
    overlay: isize,
    frame: isize,
    label: isize,
    own_pid: u32,
    wins: Vec<Win>,
    snap: Instant,
    names: HashMap<u32, String>,
    target: Option<usize>,
    unknown: String,
    text: Vec<u16>,
    ending: Option<Ending>,
    restored: bool,
    armed: bool,
    /// A release of our own mouse capture that must not count as a stolen one.
    releasing: bool,
    recheck: Option<Instant>,
    last_input: Instant,
    last_cursor: (i32, i32),
    started: Instant,
    app: AppHandle,
    main: isize,
    minimized: Arc<AtomicBool>,
}

thread_local! {
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
}

/// Runs `f` on the overlay thread's state; `None` when the state is borrowed (a re-entrant message) or gone.
fn with<R>(f: impl FnOnce(&mut St) -> R) -> Option<R> {
    ST.with(|s| s.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut std::ffi::c_void)
}

fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: plain read of the cursor position into a local.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Destroys the windows of the picker and frees the busy mark on any exit of the thread, a panic included.
struct Guard {
    hwnds: [isize; 3],
    done: Arc<AtomicBool>,
    _busy: BusyGuard,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        for h in self.hwnds {
            // SAFETY: runs on the thread that created the windows; destroying one that is already gone fails harmlessly.
            unsafe { DestroyWindow(hwnd(h)).ok() };
        }
    }
}

fn register() -> Result<(), String> {
    // SAFETY: registers two window classes of this process with their window procedures; the handles are system-owned.
    unsafe {
        let inst = HINSTANCE(GetModuleHandleW(None).map_err(|e| e.to_string())?.0);
        let overlay = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(overlay_proc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_CROSS).map_err(|e| e.to_string())?,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: w!("UniFinderOverlay"),
            ..Default::default()
        };
        let boxed = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(box_proc), hInstance: inst, lpszClassName: w!("UniFinderBox"), ..Default::default() };
        if RegisterClassExW(&overlay) == 0 || RegisterClassExW(&boxed) == 0 {
            return Err("the window classes were not registered".into());
        }
    }
    Ok(())
}

fn register_classes() -> Result<(), String> {
    static REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();
    REGISTERED.get_or_init(register).clone()
}

fn create(ex: WINDOW_EX_STYLE, class: PCWSTR, title: &str, rect: [i32; 4], alpha: u8) -> Result<HWND, String> {
    let t = wide(title).into_iter().chain([0]).collect::<Vec<u16>>();
    // SAFETY: a popup window of a class registered above, owned by this thread; the title is a NUL-terminated copy.
    unsafe {
        let inst = HINSTANCE(GetModuleHandleW(None).map_err(|e| e.to_string())?.0);
        let h = CreateWindowExW(ex, class, PCWSTR(t.as_ptr()), WS_POPUP, rect[0], rect[1], rect[2], rect[3], None, None, Some(inst), None).map_err(|e| e.to_string())?;
        SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA).map_err(|e| e.to_string())?;
        Ok(h)
    }
}

/// The thread of the picker. Its answers go through `tx`; if it dies without one, the command sees the channel close.
fn overlay_main(tx: Sender<Msg>, app: AppHandle, main: isize, strings: PickStrings, busy: BusyGuard, minimized: Arc<AtomicBool>, done: Arc<AtomicBool>) {
    // SAFETY: thread state only; coordinates then match the physical ones the core reads.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let own_pid = std::process::id();
    let wins = finder::windows(own_pid);
    let made = register_classes().and_then(|()| {
        // SAFETY: plain metric reads.
        let [x, y, cx, cy] = unsafe { [GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)] };
        let tool = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        let overlay = create(tool, w!("UniFinderOverlay"), &strings.title, [x, y, cx, cy], 1)?;
        let click_through = tool | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
        let frame = create(click_through, w!("UniFinderBox"), "", [0, 0, 1, 1], 255)?;
        let label = create(click_through, w!("UniFinderBox"), "", [0, 0, 1, 1], 255)?;
        Ok((overlay, frame, label))
    });
    let (overlay, frame, label) = match made {
        Ok(v) => v,
        Err(_) => return, // the sender drops: the command answers FINDER_FAILED
    };
    let guard = Guard { hwnds: [overlay.0 as isize, frame.0 as isize, label.0 as isize], done: done.clone(), _busy: busy };
    // SAFETY: registers this thread's overlay for session notifications; undone below.
    let sessions = unsafe { WTSRegisterSessionNotification(overlay, NOTIFY_FOR_THIS_SESSION).is_ok() };
    let now = Instant::now();
    ST.with(|s| {
        *s.borrow_mut() = Some(St {
            overlay: overlay.0 as isize,
            frame: frame.0 as isize,
            label: label.0 as isize,
            own_pid,
            wins,
            snap: now,
            names: HashMap::new(),
            target: None,
            unknown: strings.unknown,
            text: Vec::new(),
            ending: None,
            restored: false,
            armed: false,
            releasing: false,
            recheck: None,
            last_input: now,
            last_cursor: cursor(),
            started: now,
            app,
            main,
            minimized,
        });
    });
    // The overlay must hold the foreground before anything else happens: without it a click would reach another window.
    // SAFETY: shows and activates this thread's own window; all of it is a request, verified right after.
    let focused = unsafe {
        let _ = ShowWindow(overlay, SW_SHOW);
        let _ = SetForegroundWindow(overlay);
        let _ = SetFocus(Some(overlay));
        (0..10).any(|_| {
            if GetForegroundWindow() == overlay {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
            false
        })
    };
    if !focused {
        ST.with(|s| s.borrow_mut().take());
        drop(guard);
        let _ = tx.send(Msg::NoFocus);
        return;
    }
    with(|st| {
        st.armed = true;
        st.recheck = Some(Instant::now() + FOCUS_RECHECK);
    });
    spawn_watchdog([overlay.0 as isize, frame.0 as isize, label.0 as isize], done.clone());
    // SAFETY: a timer of this thread's window drives the idle limit, the snapshot refresh and the focus recheck.
    unsafe { SetTimer(Some(overlay), WM_TIMER_ID, 100, None) };
    update(cursor(), true);
    let _ = tx.send(Msg::Ready);
    let mut msg = MSG::default();
    // SAFETY: the standard message loop of the thread that owns the windows; it ends on WM_QUIT from the overlay's WM_DESTROY.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if sessions {
            let _ = WTSUnRegisterSessionNotification(overlay);
        }
    }
    let end = ST.with(|s| s.borrow_mut().take()).and_then(|st| st.ending.map(|e| (e, st.restored)));
    drop(guard);
    if let Some((ending, restored)) = end {
        let _ = tx.send(Msg::End { ending, restored });
    }
}

/// Makes the overlay harmless from outside when its loop stops answering or after the hard limit: click-through, then hidden. The main window stays as it is.
fn spawn_watchdog(hwnds: [isize; 3], done: Arc<AtomicBool>) {
    let started = Instant::now();
    let _ = std::thread::Builder::new().name("finder-watchdog".into()).spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            if done.load(Ordering::SeqCst) {
                return;
            }
            let mut out = 0usize;
            // SAFETY: WM_NULL with a timeout never blocks for long and does nothing when answered.
            let answered = unsafe { SendMessageTimeoutW(hwnd(hwnds[0]), WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 1000, Some(&mut out as *mut usize)) }.0 != 0;
            if done.load(Ordering::SeqCst) {
                return;
            }
            if answered && started.elapsed() < HARD_LIMIT {
                continue;
            }
            for h in hwnds {
                // SAFETY: both calls work across threads of one process; a window that is gone makes them fail harmlessly.
                unsafe {
                    let ex = GetWindowLongPtrW(hwnd(h), GWL_EXSTYLE);
                    SetWindowLongPtrW(hwnd(h), GWL_EXSTYLE, ex | WS_EX_TRANSPARENT.0 as isize);
                    let _ = ShowWindowAsync(hwnd(h), SW_HIDE);
                }
            }
            return;
        }
    });
}

fn restore_allowed(overlay: Option<isize>, foreground: isize, now: Instant, deadline: Instant) -> bool {
    now < deadline && overlay.is_none_or(|h| h == foreground)
}

/// Brings the main window back (restore, then activate) on its own thread, while the overlay still holds the foreground. The overlay thread keeps pumping
/// sent messages while it waits, because activating the main window sends the overlay a deactivation.
fn restore_main(app: &AppHandle, main: isize, overlay: Option<isize>) -> bool {
    let (tx, rx) = channel();
    let deadline = Instant::now() + Duration::from_secs(1);
    let queued = app.run_on_main_thread(move || {
        // SAFETY: runs on the thread that owns the main window, so its own state follows.
        let ok = unsafe {
            // The request may have expired in the queue. Restoring can also dispatch messages and change the foreground.
            let allowed = || restore_allowed(overlay, GetForegroundWindow().0 as isize, Instant::now(), deadline);
            if allowed() {
                let _ = ShowWindow(hwnd(main), SW_RESTORE);
                GetForegroundWindow() == hwnd(main) || (allowed() && SetForegroundWindow(hwnd(main)).as_bool())
            } else {
                false
            }
        };
        let _ = tx.send(ok);
    });
    if queued.is_err() {
        return false;
    }
    let mut msg = MSG::default();
    while Instant::now() < deadline {
        if let Ok(ok) = rx.try_recv() {
            return ok;
        }
        // SAFETY: PM_NOREMOVE only lets the system deliver messages sent to this thread's windows.
        let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// Ends the pick once. The main window is brought back only while the overlay still holds the foreground (a pick, Esc, a right click, Tab, idle);
/// after a loss of the foreground nothing is activated, so the user's other program keeps its focus.
fn end(ending: Ending) {
    let may_restore = !matches!(ending, Ending::LostFocus);
    let Some((app, main, minimized, overlay, frame, label)) = with(|st| {
        if st.ending.is_some() {
            return None;
        }
        st.ending = Some(ending);
        Some((st.app.clone(), st.main, st.minimized.clone(), st.overlay, st.frame, st.label))
    })
    .flatten() else {
        return;
    };
    // SAFETY: plain reads and the thread's own windows.
    unsafe {
        let _ = ReleaseCapture();
        if may_restore && GetForegroundWindow() == hwnd(overlay) && minimized.load(Ordering::SeqCst) {
            let restored = restore_main(&app, main, Some(overlay));
            with(|st| st.restored = restored);
        }
        let _ = DestroyWindow(hwnd(frame));
        let _ = DestroyWindow(hwnd(label));
        let _ = DestroyWindow(hwnd(overlay));
    }
}

/// Moves the frame and the label to the window under the point; the snapshot is refreshed when stale, `force` or when the point leaves the cached target.
fn update(pt: (i32, i32), force: bool) {
    struct Plan {
        frame: isize,
        label: isize,
        rect: Option<[i32; 4]>,
        changed: bool,
        text: Vec<u16>,
    }
    let Some(plan) = with(|st| {
        if force || st.snap.elapsed() > SNAPSHOT_AGE {
            st.wins = finder::windows(st.own_pid);
            st.snap = Instant::now();
        }
        let target = finder::top_at(pt, &st.wins, st.own_pid);
        let changed = target != st.target || force;
        st.target = target;
        if changed {
            let (name, title) = match target {
                Some(i) => {
                    let (pid, title) = (st.wins[i].pid, st.wins[i].title.clone());
                    let name = st.names.entry(pid).or_insert_with(|| finder::process(pid).map(|p| p.name).unwrap_or_default()).clone();
                    ((!name.is_empty()).then_some(name), title)
                }
                None => (None, String::new()),
            };
            st.text = wide(&label_text(name.as_deref(), &title, &st.unknown));
        }
        Plan { frame: st.frame, label: st.label, rect: target.map(|i| st.wins[i].rect), changed, text: st.text.clone() }
    }) else {
        return;
    };
    // SAFETY: moves and paints this thread's own click-through windows without activating them.
    unsafe {
        if plan.changed {
            match plan.rect {
                Some([l, t, r, b]) => {
                    let (w, h) = (r - l, b - t);
                    let th = thickness(GetDpiForSystem());
                    let outer = CreateRectRgn(0, 0, w, h);
                    if w > 2 * th && h > 2 * th {
                        let inner = CreateRectRgn(th, th, w - th, h - th);
                        CombineRgn(Some(outer), Some(outer), Some(inner), RGN_DIFF);
                        let _ = DeleteObject(inner.into());
                    }
                    SetWindowRgn(hwnd(plan.frame), Some(outer), true);
                    let _ = SetWindowPos(hwnd(plan.frame), Some(HWND_TOPMOST), l, t, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                }
                None => {
                    let _ = ShowWindow(hwnd(plan.frame), SW_HIDE);
                }
            }
            let _ = InvalidateRect(Some(hwnd(plan.label)), None, true);
        }
        // the label: measured with the font it is drawn in, kept inside the work area of the cursor's monitor
        let dc = GetDC(Some(hwnd(plan.label)));
        let old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
        let mut r = RECT { right: 640, ..Default::default() };
        let mut buf = plan.text.clone();
        DrawTextW(dc, &mut buf, &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, old);
        ReleaseDC(Some(hwnd(plan.label)), dc);
        let size = (r.right - r.left + 16, r.bottom - r.top + 8);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mon = MonitorFromPoint(POINT { x: pt.0, y: pt.1 }, MONITOR_DEFAULTTONEAREST);
        let work = if GetMonitorInfoW(mon, &mut mi).as_bool() { [mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom] } else { [pt.0 - 400, pt.1 - 300, pt.0 + 400, pt.1 + 300] };
        let (x, y) = place_label(pt, size, work);
        let _ = SetWindowPos(hwnd(plan.label), Some(HWND_TOPMOST), x, y, size.0, size.1, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}

/// The window under the cursor right now, for a click or Enter.
fn pick_now() {
    let picked = with(|st| {
        st.wins = finder::windows(st.own_pid);
        st.snap = Instant::now();
        let pt = cursor();
        finder::top_at(pt, &st.wins, st.own_pid).map(|i| (st.wins[i].hwnd, st.wins[i].pid, pt))
    })
    .flatten();
    if let Some((h, pid, pt)) = picked {
        end(Ending::Pick(h, pid, finder::picked_via(h, pt)));
    }
}

fn expired(age: Duration, idle: Duration) -> bool {
    // Leave time for the one-second restore handshake before the watchdog hides the overlay.
    idle >= IDLE_LIMIT || age >= HARD_LIMIT - Duration::from_secs(2)
}

// Moving the highlight or label can generate WM_MOUSEMOVE even when the pointer stayed put.
fn record_motion(previous: &mut (i32, i32), last_input: &mut Instant, point: (i32, i32), now: Instant) -> bool {
    if point == *previous {
        return false;
    }
    *previous = point;
    *last_input = now;
    true
}

fn touch() {
    with(|st| st.last_input = Instant::now());
}

unsafe extern "system" fn overlay_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let live = with(|st| st.ending.is_none()).unwrap_or(false);
    // A busy input queue can delay WM_TIMER, so check the same deadlines on input too.
    let timed_out = || {
        let now = Instant::now();
        with(|st| expired(now.duration_since(st.started), now.duration_since(st.last_input))).unwrap_or(false)
    };
    match msg {
        _ if !live && msg != WM_DESTROY => {}
        WM_TIMER | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_KEYDOWN if timed_out() => {
            end(Ending::Cancel);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let pt = cursor();
            if with(|st| record_motion(&mut st.last_cursor, &mut st.last_input, pt, Instant::now())).unwrap_or(false) {
                update(pt, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            touch();
            // SAFETY: capture for this thread's own window, released on every way out.
            unsafe { SetCapture(h) };
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            pick_now();
            // no window under the point: the pick goes on, the capture is given back
            if with(|st| st.ending.is_none()).unwrap_or(false) {
                with(|st| st.releasing = true);
                // SAFETY: gives back the capture this window took on the button press.
                let _ = unsafe { ReleaseCapture() };
                with(|st| st.releasing = false);
            }
            return LRESULT(0);
        }
        WM_RBUTTONDOWN => {
            end(Ending::Cancel);
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            touch();
            match wp.0 as u16 {
                x if x == VK_ESCAPE.0 => end(Ending::Cancel),
                x if x == VK_RETURN.0 => pick_now(),
                x if x == VK_TAB.0 => end(Ending::List),
                _ => {}
            }
            return LRESULT(0);
        }
        // Deactivation and session lock must never restore the main window.
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE && with(|st| st.armed).unwrap_or(false) => end(Ending::LostFocus),
        WM_CAPTURECHANGED if with(|st| st.releasing).unwrap_or(false) => {}
        WM_CANCELMODE | WM_DISPLAYCHANGE | WM_CAPTURECHANGED => end(Ending::Cancel),
        WM_WTSSESSION_CHANGE if wp.0 as u32 == 7 => end(Ending::LostFocus), // WTS_SESSION_LOCK
        WM_TIMER => {
            let recheck = with(|st| st.recheck.take_if(|t| Instant::now() >= *t)).flatten();
            // The main window was minimized after Ready. If that took the foreground from the overlay, the pick is over.
            // SAFETY: plain read of the foreground window.
            if recheck.is_some() && unsafe { GetForegroundWindow() } != h {
                end(Ending::LostFocus);
            }
            if with(|st| st.ending.is_none()).unwrap_or(false) {
                update(cursor(), false); // refreshes the snapshot when it is stale, so a window that opened or moved is followed
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's message loop; the other two windows go with the guard.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: the default handling of a message for this window.
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// The highlight frame and the label: both only paint.
unsafe extern "system" fn box_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let is_label = with(|st| st.label == h.0 as isize).unwrap_or(false);
            let text = if is_label { with(|st| st.text.clone()).unwrap_or_default() } else { Vec::new() };
            // SAFETY: the standard paint sequence of this window; the brushes and the font are stock or system objects.
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                let mut r = RECT::default();
                let _ = GetClientRect(h, &mut r);
                if is_label {
                    FillRect(dc, &r, GetSysColorBrush(COLOR_INFOBK));
                    SetBkMode(dc, TRANSPARENT);
                    SetTextColor(dc, COLORREF(GetSysColor(COLOR_INFOTEXT)));
                    let old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
                    let mut inner = RECT { left: r.left + 8, top: r.top + 4, right: r.right - 8, bottom: r.bottom - 4 };
                    let mut buf = text;
                    DrawTextW(dc, &mut buf, &mut inner, DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
                    SelectObject(dc, old);
                } else {
                    FillRect(dc, &r, GetSysColorBrush(COLOR_HIGHLIGHT));
                }
                let _ = EndPaint(h, &ps);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: the default handling of a message for this window.
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// The command
// ---------------------------------------------------------------------------------------------------------------------------------------

/// Waits for the overlay's messages; after `Ready` the main window is minimized (without activating anything else) and the wait goes on for the end.
fn drive(rx: Receiver<Msg>, main: isize, minimized: &AtomicBool) -> Result<(Ending, bool), String> {
    match rx.recv() {
        Ok(Msg::Ready) => {}
        Ok(Msg::NoFocus) => return Err(NO_FOCUS.into()),
        _ => return Err(FAILED.into()),
    }
    // SAFETY: a plain read, then a request to minimize that does not activate another window.
    unsafe {
        if !IsIconic(hwnd(main)).as_bool() {
            minimized.store(true, Ordering::SeqCst);
            let _ = ShowWindowAsync(hwnd(main), SW_SHOWMINNOACTIVE);
        }
    }
    match rx.recv() {
        Ok(Msg::End { ending, restored }) => Ok((ending, restored)),
        _ => Err(FAILED.into()),
    }
}

/// Lets the user point at a window. The window the user picked is bound in the slot; the page then asks `finder_resolve` for the program.
// shortcut: a cancel by deactivation (Alt+Tab, a click elsewhere, a lock) leaves the main window minimized, because activating it from a thread that lost the
// foreground would steal the focus from the user's other program; its taskbar button brings it back, upgrade: restore without activation once SW_SHOWNOACTIVATE
// is shown to keep a maximized window maximized.
#[tauri::command]
pub(crate) async fn finder_pick(app: AppHandle, slot: State<'_, FinderSlot>, busy: State<'_, FinderBusy>, strings: PickStrings) -> Res<PickEnd> {
    let guard = busy.take()?;
    let main = app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize).ok_or(FAILED)?;
    let (tx, rx) = channel();
    let (minimized, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (app2, min2) = (app.clone(), minimized.clone());
    let spawned = std::thread::Builder::new().name("finder-overlay".into()).spawn(move || overlay_main(tx, app2, main, strings, guard, min2, done));
    spawned.map_err(|e| e.to_string())?;
    let min3 = minimized.clone();
    let end = blocking(move || drive(rx, main, &min3)).await;
    let (ending, restored) = match end {
        Ok(v) => v,
        Err(e) => {
            // a failed or dead picker: the main window comes back if the picker had minimized it
            if minimized.load(Ordering::SeqCst) {
                let _ = blocking(move || Ok(restore_main(&app, main, None))).await;
            }
            return Err(e);
        }
    };
    Ok(match ending {
        Ending::Cancel | Ending::LostFocus => PickEnd::Cancelled { restored },
        Ending::List => PickEnd::List,
        Ending::Pick(h, pid, via) => {
            slot.get().target = Some((h, pid, via));
            let own = std::process::id();
            let name = finder::process(pid).map(|p| p.name).unwrap_or_else(|| "?".into());
            let title = finder::window_facts(h, own).and_then(|f| f.title).filter(|t| !t.is_empty());
            PickEnd::Picked { name, title }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_or_active_pick_expires_before_the_watchdog() {
        let sec = Duration::from_secs;
        assert!(!expired(sec(119), sec(119)));
        assert!(!expired(sec(127), sec(2)));
        assert!(expired(sec(128), Duration::ZERO));
        assert!(expired(sec(120), sec(120)));
        assert_eq!(HARD_LIMIT, sec(130));
    }

    #[test]
    fn only_a_new_pointer_position_resets_idle_time() {
        let start = Instant::now();
        let mut last_input = start;
        let mut pos = (-50, 75);
        let later = start + Duration::from_secs(20);
        assert!(!record_motion(&mut pos, &mut last_input, (-50, 75), later));
        assert_eq!(last_input, start);
        assert!(record_motion(&mut pos, &mut last_input, (-49, 75), later));
        assert_eq!(last_input, later);
        assert!(!record_motion(&mut pos, &mut last_input, (-49, 75), later + IDLE_LIMIT));
        assert_eq!(last_input, later);
    }

    #[test]
    fn queued_restore_requires_a_live_request_and_the_same_foreground() {
        let now = Instant::now();
        let deadline = now + Duration::from_secs(1);
        assert!(restore_allowed(Some(11), 11, now, deadline));
        assert!(!restore_allowed(Some(11), 12, now, deadline));
        assert!(!restore_allowed(Some(11), 0, now, deadline));
        assert!(!restore_allowed(Some(11), 11, deadline, deadline));
        assert!(restore_allowed(None, 0, now, deadline)); // picker thread failed
        assert!(!restore_allowed(None, 0, deadline, deadline));
    }

    #[test]
    fn frame_thickness_scales_with_dpi() {
        assert_eq!([thickness(96), thickness(144), thickness(192), thickness(48)], [3, 5, 6, 2]);
    }

    #[test]
    fn label_stays_inside_the_work_area() {
        let work = [0, 0, 1920, 1040];
        assert_eq!(place_label((100, 100), (200, 24), work), (116, 124), "below and right of the cursor");
        assert_eq!(place_label((1900, 100), (200, 24), work), (1684, 124), "flipped left at the right edge");
        assert_eq!(place_label((100, 1030), (200, 24), work), (116, 982), "flipped above at the bottom edge");
        assert_eq!(place_label((100, 100), (3000, 24), work), (0, 124), "wider than the area: pinned to its left edge");
        // a monitor to the left has negative coordinates
        assert_eq!(place_label((-1900, 50), (200, 24), [-1920, 0, 0, 1040]), (-1884, 74));
        assert_eq!(place_label((-10, 50), (200, 24), [-1920, 0, 0, 1040]), (-226, 74));
    }

    #[test]
    fn label_text_marks_invisible_characters() {
        assert_eq!(label_text(Some("a.exe"), "Doc", "?"), "a.exe \u{2014} Doc");
        assert_eq!(label_text(None, "", "unknown"), "unknown");
        assert_eq!(label_text(Some("a.exe"), "x\u{202E}y", "?"), "a.exe \u{2014} x\u{27E8}U+202E\u{27E9}y");
        assert_eq!(label_text(Some("a.exe"), &"x".repeat(500), "?").chars().count(), 160);
    }

    #[test]
    fn pick_end_serializes_with_its_tag() {
        let j = |e: PickEnd| serde_json::to_string(&e).unwrap();
        assert_eq!(j(PickEnd::List), r#"{"type":"list"}"#);
        assert_eq!(j(PickEnd::Cancelled { restored: true }), r#"{"type":"cancelled","restored":true}"#);
        assert_eq!(j(PickEnd::Picked { name: "a.exe".into(), title: None }), r#"{"type":"picked","name":"a.exe","title":null}"#);
    }
}
