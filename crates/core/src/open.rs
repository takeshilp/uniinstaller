//! The Explorer menu "Удалить через Uninstaller" (roadmap 3g, docs/explorer-menu.md): the verb keys, the off marker and the hand-off of a path to a
//! window that is already open. The path is untrusted input from another process: it only opens a view (the 3b mapping), it never acts.
use crate::env::Env;
use crate::model::RegPath;
use crate::{Error, Result, elevation, helper, ops, paths, registry};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
use windows::Win32::System::IO::CancelSynchronousIo;
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, DisconnectNamedPipe, GetNamedPipeClientProcessId, GetNamedPipeClientSessionId, GetNamedPipeServerProcessId, GetNamedPipeServerSessionId, WaitNamedPipeW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, GetShellWindow, GetWindowThreadProcessId};
use winreg::enums::{KEY_ALL_ACCESS, KEY_READ};

/// The argument that carries a path from the menu.
pub const OPEN_FLAG: &str = "--open-path";
/// The verb's key name under `<class>\shell`.
pub const VERB_KEY: &str = "Uniinstaller";
/// The text Explorer shows (a registry value, not page text: it is also an NSIS literal and a test keeps the two equal).
// shortcut: the verb text is a Rust constant and an NSIS literal (a registry value, not page text, so not in ui/strings.js); a test keeps them equal, upgrade: none.
pub const VERB_TEXT: &str = "Удалить через Uninstaller";
/// The classes that carry the verb (lab probe S0, run 20261211-211626: exefile and lnkfile and Directory give one item on `.exe`, `.lnk` and folders,
/// and a `.lnk` gets its own path; `exefile` alone shows the item on a `.lnk` too, with the target's path; `AppliesTo` hides it on the `.exe` itself).
pub const PROGIDS: [&str; 3] = ["exefile", "lnkfile", "Directory"];
/// The value in Tauri's product key that says the user turned the menu off.
pub const MARKER: &str = "ExplorerMenu";
/// `menu_set` refuses both ways from a portable copy (docs/portable.md): a verb pointing at a stick would dangle, and "off" would delete the keys of the installed copy.
pub const MENU_PORTABLE: &str = "MENU_PORTABLE";
/// The longest path frame in bytes (UTF-16LE): 32767 units, the longest path Windows allows.
pub const MAX_OPEN: usize = 65534;
/// What one client may take from the server, start to end.
pub const EXCHANGE: Duration = Duration::from_secs(2);
/// What a second process waits for the hand-off before it opens a window of its own.
pub const HAND_OFF_BOUND: Duration = Duration::from_secs(3);

const HIGH: u32 = 12288;

// ---------- the command line ----------

/// `Some(values)` when the first argument after the program is exactly `--open-path`: every value after it, untouched (no trimming, no working
/// directory, no expansion: `%1`, `C:"`, UNC and nonexistent paths all go to the finder as they are). `None` is an ordinary start.
pub fn open_values(args: &[OsString]) -> Option<Vec<PathBuf>> {
    (args.get(1)? == OPEN_FLAG).then(|| args[2..].iter().map(PathBuf::from).collect())
}

// ---------- the frame ----------

/// A path as the frame body: its UTF-16 units, little endian. Empty, a NUL unit and over `MAX_OPEN` bytes are refused.
pub fn encode_open(path: &OsStr) -> Result<Vec<u8>> {
    let units: Vec<u16> = path.encode_wide().collect();
    if units.is_empty() || units.contains(&0) || units.len() * 2 > MAX_OPEN {
        return Err(Error("the path cannot be handed over".into()));
    }
    Ok(units.iter().flat_map(|u| u.to_le_bytes()).collect())
}

/// The inverse of `encode_open`; an unpaired surrogate survives (the finder refuses such a path as not Unicode).
pub fn decode_open(body: &[u8]) -> Result<PathBuf> {
    if body.is_empty() || !body.len().is_multiple_of(2) || body.len() > MAX_OPEN {
        return Err(Error("bad path frame".into()));
    }
    let units: Vec<u16> = body.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    if units.contains(&0) {
        return Err(Error("bad path frame".into()));
    }
    Ok(PathBuf::from(OsString::from_wide(&units)))
}

// ---------- who talks to whom ----------

/// What a process is, as far as the hand-off cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub sid: String,
    pub session: u32,
    pub integrity: u32,
    /// Canonical image path.
    pub exe: PathBuf,
}

impl Peer {
    pub fn own() -> Result<Peer> {
        let exe = std::env::current_exe()?;
        Ok(Peer { sid: elevation::user_sid()?, session: elevation::session()?, integrity: elevation::integrity()?, exe: paths::canonical(&exe).unwrap_or(exe) })
    }

    /// Another process; an unreadable token is an error (the caller refuses).
    pub fn of_pid(pid: u32) -> Result<Peer> {
        let (sid, session, integrity, exe) = elevation::process_peer(pid)?;
        Ok(Peer { sid, session, integrity, exe: paths::canonical(&exe).unwrap_or(exe) })
    }
}

/// The two ends talk only when they are the same user, in the same session, at the same integrity level, running the same program file.
/// A portable copy, a dev build or another account's process is another program.
pub fn check_peer(own: &Peer, other: &Peer) -> Result<()> {
    if own.sid != other.sid {
        return Err(Error("the peer runs as another account".into()));
    }
    if own.session != other.session {
        return Err(Error("the peer runs in another session".into()));
    }
    if own.integrity != other.integrity {
        return Err(Error("the peer runs at another integrity level".into()));
    }
    if paths::norm(&own.exe) != paths::norm(&other.exe) {
        return Err(Error("the peer runs another program file".into()));
    }
    Ok(())
}

/// `uniinstaller-open-v1-<sid>-<session>-<level>-<mode>`. The name is predictable, so it proves nothing: both ends check the other by token.
/// `level` is `med` or `high`; `mode` is `real` (release), `dev` (a debug build on the real system) or `sb<16 hex of sha256(sandbox data folder)>`.
pub fn pipe_name(env: &Env, sid: &str, session: u32, integrity: u32, debug: bool) -> String {
    let level = if integrity >= HIGH { "high" } else { "med" };
    let mode = if env.sandbox {
        let hash = crate::trace::sha256_hex(paths::norm(&env.data_dir).as_bytes()).unwrap_or_else(|_| "0".repeat(16));
        format!("sb{}", &hash[..16])
    } else if debug {
        "dev".to_string()
    } else {
        "real".to_string()
    };
    format!("uniinstaller-open-v1-{sid}-{session}-{level}-{mode}")
}

// ---------- the server ----------

#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    Serving,
    HandedOff,
    Standby,
}

/// Claim the first pipe instance *before* starting the webview. That same handle arbitrates simultaneous cold starts.
/// Only a single, acknowledged path can end this process. A normal second window or a failed hand-off stays independent
/// and can take over when the owner exits. Every attempt still uses the first-instance flag and the original ACL.
pub fn route(pipe: String, own: Peer, path: Option<&OsStr>, on_path: impl Fn(PathBuf) + Send + 'static) -> Result<Route> {
    if let Ok(file) = helper::create_pipe(&pipe, &own.sid) {
        serve(file, own, on_path)?;
        return Ok(Route::Serving);
    }
    if path.is_some_and(|p| hand_off(&pipe, &own, p, HAND_OFF_BOUND)) {
        return Ok(Route::HandedOff);
    }
    // shortcut: only a second window polls for ownership, so takeover may take half a second. Upgrade to a waitable
    // owner notification if multi-window use becomes common. No client data or failed click is retried.
    std::thread::Builder::new().name("open-standby".into()).spawn(move || loop {
        std::thread::sleep(Duration::from_millis(500));
        if let Ok(file) = helper::create_pipe(&pipe, &own.sid) {
            let _ = serve(file, own, on_path);
            return;
        }
    })?;
    Ok(Route::Standby)
}

/// Creates the pipe now (so a failure, say another window owns the name, comes back to the caller) and serves it on a thread for the life of the
/// process: one instance, created first of its name, local clients only, this account only; the same handle serves every client, so there is no gap for
/// a squatter. A client is accepted only after `check_peer` on its token; a frame is read, handed to `on_path`, answered with one byte and the client
/// leaves. A second thread cuts any exchange that passes `EXCHANGE`.
// shortcut: the server has no stop and no second instance: one client at a time (a slow or silent one is cut after EXCHANGE), upgrade: more instances only if the cut delay is ever felt.
pub fn start_server(pipe: &str, own: Peer, on_path: impl Fn(PathBuf) + Send + 'static) -> Result<()> {
    let file = helper::create_pipe(pipe, &own.sid)?;
    serve(file, own, on_path)
}

fn serve(file: File, own: Peer, on_path: impl Fn(PathBuf) + Send + 'static) -> Result<()> {
    let deadline = Arc::new(AtomicU64::new(0));
    let t0 = Instant::now();
    let dl = deadline.clone();
    std::thread::Builder::new().name("open-pipe".into()).spawn(move || {
        // A real handle of this thread, for the watchdog's CancelSynchronousIo (GetCurrentThread is a pseudo handle that means "the caller").
        let mut me = HANDLE::default();
        // SAFETY: both handles are the current process and thread; the duplicate lives as long as the process.
        let dup = unsafe { DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &mut me, 0, false, DUPLICATE_SAME_ACCESS) };
        if dup.is_ok() {
            let raw = me.0 as usize;
            let _ = std::thread::Builder::new().name("open-pipe-watchdog".into()).spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(100));
                    let d = dl.load(Ordering::SeqCst);
                    if d != 0 && t0.elapsed().as_millis() as u64 > d {
                        dl.store(0, Ordering::SeqCst);
                        // SAFETY: the handle is the server thread's own duplicate, never closed; a cancel with nothing pending is harmless.
                        let _ = unsafe { CancelSynchronousIo(HANDLE(raw as *mut _)) };
                    }
                }
            });
        }
        let h = HANDLE(file.as_raw_handle());
        loop {
            // SAFETY: `h` is the pipe `file` owns for the life of this loop.
            let connected = match unsafe { ConnectNamedPipe(h, None) } {
                Ok(()) => true,
                Err(e) => (e.code().0 as u32 & 0xFFFF) == 535, // ERROR_PIPE_CONNECTED: the client was faster than this call
            };
            if connected {
                deadline.store(t0.elapsed().as_millis() as u64 + EXCHANGE.as_millis() as u64, Ordering::SeqCst);
                let _ = exchange(&file, h, &own, &on_path);
                deadline.store(0, Ordering::SeqCst);
            } else {
                std::thread::sleep(Duration::from_millis(50)); // a per-client error (232, 995): drop the client below and wait for the next
            }
            // SAFETY: as above.
            let _ = unsafe { DisconnectNamedPipe(h) };
        }
    })?;
    Ok(())
}

fn exchange(file: &File, h: HANDLE, own: &Peer, on_path: &dyn Fn(PathBuf)) -> Result<()> {
    let (mut pid, mut session) = (0u32, 0u32);
    // SAFETY: `h` is the connected pipe.
    unsafe {
        GetNamedPipeClientProcessId(h, &mut pid)?;
        GetNamedPipeClientSessionId(h, &mut session)?;
    }
    let peer = Peer::of_pid(pid)?;
    if peer.session != session {
        return Err(Error("the client reports another session".into()));
    }
    check_peer(own, &peer)?; // refused here, before a byte is read: a low-integrity or foreign reader cannot hold the instance
    let mut f = file;
    let body = helper::read_frame(&mut f, MAX_OPEN)?.ok_or_else(|| Error("the client left without a path".into()))?;
    on_path(decode_open(&body)?);
    f.write_all(b"1")?;
    f.flush()?;
    let mut b = [0u8; 1];
    let _ = f.read(&mut b); // the client closes after reading the reply: end of file
    Ok(())
}

// ---------- the client ----------

/// Hands `path` to the window that serves `pipe`. `true` only when a server of the same user, session, integrity level and program file took it and
/// said so within `bound`; every other outcome (no server, a stranger, a bad answer, too slow) is `false` and the caller opens a window of its own.
/// The foreground right is passed only after the server was checked.
pub fn hand_off(pipe: &str, own: &Peer, path: &OsStr, bound: Duration) -> bool {
    let end = Instant::now() + bound;
    let Ok(body) = encode_open(path) else { return false };
    let file = match helper::open_pipe(pipe) {
        Ok(f) => f,
        Err(e) if e.raw_os_error() == Some(231) => {
            // ERROR_PIPE_BUSY: one wait for the instance within the bound, one more try
            let name = crate::wide(format!(r"\\.\pipe\{pipe}"));
            let ms = end.saturating_duration_since(Instant::now()).as_millis().min(u32::MAX as u128) as u32;
            // SAFETY: `name` is NUL-terminated and outlives the call.
            let _ = unsafe { WaitNamedPipeW(windows::core::PCWSTR(name.as_ptr()), ms) };
            match helper::open_pipe(pipe) {
                Ok(f) => f,
                Err(_) => return false,
            }
        }
        Err(_) => return false, // not found: no window serves it
    };
    let h = HANDLE(file.as_raw_handle());
    let (mut spid, mut ssession) = (0u32, 0u32);
    // SAFETY: `h` is the pipe just opened.
    let known = unsafe { GetNamedPipeServerProcessId(h, &mut spid).and(GetNamedPipeServerSessionId(h, &mut ssession)) };
    if known.is_err() {
        return false;
    }
    match Peer::of_pid(spid) {
        Ok(server) if server.session == ssession && check_peer(own, &server).is_ok() => {}
        _ => return false,
    }
    // SAFETY: a plain call; the server is the one process checked above.
    let _ = unsafe { AllowSetForegroundWindow(spid) };
    // The write and the read run on a thread so that a server that stops reading cannot hold this process past the bound.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut f = file;
        let ok = helper::write_frame(&mut f, &body).is_ok() && {
            let mut b = [0u8; 1];
            f.read_exact(&mut b).is_ok() && b[0] == b'1'
        };
        let _ = tx.send(ok);
    });
    rx.recv_timeout(end.saturating_duration_since(Instant::now())).unwrap_or(false)
}

/// The user SID of the process that owns the desktop shell window (Explorer), or None when there is none. A window with administrator rights that
/// came from another account must not write this user's menu.
pub fn shell_user_sid() -> Option<String> {
    // SAFETY: both calls only read; the pid is an output.
    let pid = unsafe {
        let hwnd = GetShellWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid
    };
    (pid != 0).then(|| elevation::process_info(pid).ok().map(|(sid, ..)| sid)).flatten()
}

// ---------- the verb keys ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MenuState {
    /// Every verb key is there, in the shape we write, and runs this program file.
    On,
    /// No verb key is there.
    Off,
    /// Some keys are missing, or one has another shape or runs another file (a portable copy, an older install folder).
    Other,
}

/// `"<exe>" --open-path "%1"`.
pub fn command(exe: &Path) -> String {
    format!("\"{}\" {OPEN_FLAG} \"%1\"", exe.display())
}

fn verb_path(env: &Env, class: &str) -> RegPath {
    env.menu.classes.child(class).child("shell").child(VERB_KEY)
}

/// Read only single-selection verbs with a command of exactly the form `"<x>" --open-path "%1"`.
fn command_exe(env: &Env, class: &str) -> Option<String> {
    let path = verb_path(env, class);
    let verb = registry::open(&path, KEY_READ).ok()?;
    if registry::read_string(&verb, "MultiSelectModel", false)? != "Single" {
        return None;
    }
    let k = registry::open(&path.child("command"), KEY_READ).ok()?;
    let text = registry::read_string(&k, "", false)?;
    let rest = text.strip_prefix('"')?;
    let (exe, tail) = rest.split_once('"')?;
    (!exe.is_empty() && tail == format!(" {OPEN_FLAG} \"%1\"")).then(|| exe.to_string())
}

/// Reads the keys (read only). The program files are compared canonically: the installer writes `$INSTDIR` as it got it, and a junction, an 8.3 name or
/// `subst` must not read as another program.
pub fn menu_state(env: &Env, exe: &Path) -> MenuState {
    let present: Vec<bool> = PROGIDS.iter().map(|c| registry::exists(&verb_path(env, c))).collect();
    if present.iter().all(|p| !p) {
        return MenuState::Off;
    }
    let mine = paths::canonical(exe).unwrap_or_else(|_| exe.to_path_buf());
    let same = |c: &str| command_exe(env, c).is_some_and(|x| paths::norm(&paths::canonical(Path::new(&x)).unwrap_or_else(|_| PathBuf::from(&x))) == paths::norm(&mine));
    if present.iter().all(|p| *p) && PROGIDS.iter().all(|c| same(c)) { MenuState::On } else { MenuState::Other }
}

fn ignore_missing(r: std::io::Result<()>) -> Result<()> {
    match r {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Turns the menu on (writes every verb key and clears the marker; repairs `Other`) or off (deletes the verb keys, marker = 0). `exe` is this program
/// file: absolute, valid Unicode, no quote. The write is guarded like every destructive flow (a debug build outside a sandbox refuses). Returns the
/// state read back.
// shortcut: the empty parent keys a first write created (HKCU\Software\Classes\exefile, ...\shell) stay after off and after uninstall, upgrade: delete them only with a record that we created them.
pub fn menu_set(env: &Env, exe: &Path, on: bool) -> Result<MenuState> {
    ops::guard(env)?;
    if crate::portable::detect(exe).is_some() {
        return Err(Error(MENU_PORTABLE.into()));
    }
    if on {
        let text = exe.to_str().filter(|t| !t.contains('"') && paths::is_local_abs(exe)).ok_or_else(|| Error("the program file path cannot go into a menu command".into()))?;
        for class in PROGIDS {
            let p = verb_path(env, class);
            let k = registry::create(&p, KEY_ALL_ACCESS)?;
            registry::set_string(&k, "", VERB_TEXT, false)?;
            registry::set_string(&k, "Icon", &format!("\"{text}\",0"), false)?;
            registry::set_string(&k, "MultiSelectModel", "Single", false)?;
            registry::set_string(&registry::create(&p.child("command"), KEY_ALL_ACCESS)?, "", &command(exe), false)?;
        }
        if let Ok(k) = registry::open(&env.menu.marker, KEY_ALL_ACCESS) {
            ignore_missing(k.delete_value(MARKER))?;
        }
    } else {
        for class in PROGIDS {
            ignore_missing(registry::delete_key(&verb_path(env, class)))?;
        }
        registry::set_dword(&registry::create(&env.menu.marker, KEY_ALL_ACCESS)?, MARKER, 0)?;
    }
    Ok(menu_state(env, exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> OsString {
        OsString::from(s)
    }
    fn args(v: &[&str]) -> Vec<OsString> {
        v.iter().map(|s| os(s)).collect()
    }
    fn lone() -> OsString {
        OsString::from_wide(&[0x43, 0x3A, 0x5C, 0xD800, 0x78])
    }

    #[test]
    fn open_values_reads_only_the_exact_flag_in_first_place() {
        assert_eq!(open_values(&args(&["u.exe"])), None);
        assert_eq!(open_values(&args(&["u.exe", "--helper"])), None);
        assert_eq!(open_values(&args(&["u.exe", "--OPEN-PATH", r"C:\a"])), None);
        assert_eq!(open_values(&args(&["u.exe", "x", "--open-path", r"C:\a"])), None);
        assert_eq!(open_values(&args(&["u.exe", "--open-path"])), Some(vec![]));
        assert_eq!(open_values(&args(&["u.exe", "--open-path", r"C:\a b\x.exe"])), Some(vec![PathBuf::from(r"C:\a b\x.exe")]));
        assert_eq!(open_values(&args(&["u.exe", "--open-path", "a", "b"])).unwrap().len(), 2);
        // nothing is trimmed, expanded or resolved
        for odd in ["%1", "C:\"", r"\\srv\share\x.exe", r"\\?\C:\x.exe", " C:\\x ", "relative\\x.exe"] {
            assert_eq!(open_values(&args(&["u.exe", "--open-path", odd])), Some(vec![PathBuf::from(odd)]), "{odd}");
        }
        let l = lone();
        let got = open_values(&[os("u.exe"), os("--open-path"), l.clone()]).unwrap();
        assert_eq!(got[0].as_os_str(), l.as_os_str(), "an unpaired surrogate survives");
        assert!(got[0].to_str().is_none());
    }

    #[test]
    fn frames_round_trip_and_refuse_bad_bodies() {
        for s in ["C:\\x.exe", "C:\\\u{416}\u{443}k\\\u{444}\u{430}\u{439}\u{43b}.exe", "C:\\emoji-\u{1F600}\\a.exe"] {
            let b = encode_open(OsStr::new(s)).unwrap();
            assert_eq!(decode_open(&b).unwrap(), PathBuf::from(s), "{s}");
        }
        let l = lone();
        assert_eq!(decode_open(&encode_open(&l).unwrap()).unwrap().as_os_str(), l.as_os_str());
        let long = "a".repeat(32767);
        assert!(encode_open(OsStr::new(&long)).is_ok());
        assert!(encode_open(OsStr::new(&"a".repeat(32768))).is_err());
        assert!(encode_open(OsStr::new("")).is_err());
        assert!(encode_open(OsStr::new("a\0b")).is_err());
        assert!(decode_open(&[]).is_err());
        assert!(decode_open(&[0x61, 0]).is_ok());
        assert!(decode_open(&[0x61, 0, 0x62]).is_err(), "odd length");
        assert!(decode_open(&[0x61, 0, 0, 0]).is_err(), "NUL unit");
        assert!(decode_open(&vec![0x61; MAX_OPEN + 2]).is_err(), "over the cap");
    }

    fn peer(sid: &str, session: u32, integrity: u32, exe: &str) -> Peer {
        Peer { sid: sid.into(), session, integrity, exe: PathBuf::from(exe) }
    }

    #[test]
    fn check_peer_table() {
        let own = peer("S-1-5-21-1", 1, 8192, r"C:\Users\me\AppData\Local\Uniinstaller\uniinstaller.exe");
        assert!(check_peer(&own, &own.clone()).is_ok());
        assert!(check_peer(&own, &peer("S-1-5-21-1", 1, 8192, r"c:\users\ME\appdata\local\uniinstaller\UNIINSTALLER.EXE")).is_ok(), "case and verbatim forms are one file");
        assert!(check_peer(&own, &peer("S-1-5-21-1", 1, 8192, r"\\?\C:\Users\me\AppData\Local\Uniinstaller\uniinstaller.exe")).is_ok());
        let bad = [
            ("another account", peer("S-1-5-21-2", 1, 8192, &own.exe.to_string_lossy())),
            ("another session", peer("S-1-5-21-1", 2, 8192, &own.exe.to_string_lossy())),
            ("lower integrity", peer("S-1-5-21-1", 1, 4096, &own.exe.to_string_lossy())),
            ("higher integrity", peer("S-1-5-21-1", 1, 12288, &own.exe.to_string_lossy())),
            ("a portable copy", peer("S-1-5-21-1", 1, 8192, r"D:\portable\uniinstaller.exe")),
            ("a dev build", peer("S-1-5-21-1", 1, 8192, r"D:\5Claude\uniinstaller\target\debug\uniinstaller.exe")),
        ];
        for (why, other) in bad {
            assert!(check_peer(&own, &other).is_err(), "{why}");
            assert!(check_peer(&other, &own).is_err(), "{why} (the other way)");
        }
        assert!(Peer::of_pid(u32::MAX - 1).is_err(), "an unreadable token is a refusal, not a pass");
        let me = Peer::own().unwrap();
        assert_eq!(Peer::of_pid(std::process::id()).unwrap(), me);
        assert!(check_peer(&me, &me).is_ok());
    }

    #[test]
    fn pipe_names_differ_by_mode_level_root_and_stay_short() {
        let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (a, b) = (Env::sandbox(d1.path(), "open_a"), Env::sandbox(d2.path(), "open_b"));
        let sid = "S-1-5-21-1111111111-2222222222-3333333333-1001";
        let (na, nb) = (pipe_name(&a, sid, 1, 8192, false), pipe_name(&b, sid, 1, 8192, false));
        assert_ne!(na, nb, "two sandbox roots");
        assert!(na.contains("-sb"), "{na}");
        assert_ne!(pipe_name(&a, sid, 1, 8192, false), pipe_name(&a, sid, 1, 12288, false), "levels");
        assert_ne!(pipe_name(&a, sid, 1, 8192, false), pipe_name(&a, sid, 2, 8192, false), "sessions");
        let mut real = a.clone();
        real.sandbox = false;
        let (rel, dev) = (pipe_name(&real, sid, 1, 8192, false), pipe_name(&real, sid, 1, 8192, true));
        assert!(rel.ends_with("-real") && dev.ends_with("-dev"), "{rel} {dev}");
        assert_ne!(rel, na);
        assert!(na.len() < 200 && na.starts_with("uniinstaller-open-v1-"));
    }
}
