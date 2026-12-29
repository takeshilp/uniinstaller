//! The finder's state and commands (roadmap 3b, docs/window-pick.md). The UI never sends a path or a window handle back: what the user pointed at lives
//! here, bound to a request number, and the forced removal is reached only through `finder_force(seq)`, which re-checks exactly the path of the current
//! request. Everything here is read only: no input is sent to any window, no process is touched.
use super::{ForceSlot, ForceState, Res, blocking, s};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, State, Window, WindowEvent};
use uni_core::env::Env;
use uni_core::finder::{self, Source};
use uni_core::model::*;

pub(crate) const BUSY: &str = "FINDER_BUSY";
pub(crate) const STALE: &str = "FINDER_STALE";
pub(crate) const NO_TARGET: &str = "FINDER_NO_TARGET";
pub(crate) const GONE: &str = "FINDER_GONE";

/// What the finder holds between its commands. Every mapping request takes the next `seq`; an answer, a bound path or a window row belongs to the request
/// that made it and to no other.
#[derive(Default)]
pub(crate) struct Finder {
    pub seq: u64,
    /// The window the user picked or chose in the list: handle, pid at that time, how.
    pub target: Option<(isize, u32, FinderVia)>,
    /// The rows of the last window list.
    pub list: Vec<(isize, u32)>,
    /// What was dropped on the window (replaced by the next drop); taken by `finder_dropped`.
    pub dropped: Vec<PathBuf>,
    /// The path of an `Unlisted` answer and the request it belongs to.
    pub unlisted: Option<(u64, PathBuf)>,
}

impl Finder {
    /// A new mapping request: the previous answer can no longer be bound.
    pub fn next(&mut self) -> u64 {
        self.seq += 1;
        self.unlisted = None;
        self.list.clear();
        self.seq
    }

    fn finish_list(&mut self, generation: u64, list: Vec<(isize, u32)>) -> Result<(), &'static str> {
        if self.seq != generation {
            return Err(STALE);
        }
        self.list = list;
        Ok(())
    }

    fn row(&self, generation: u64, index: usize) -> Result<(isize, u32), &'static str> {
        if self.seq != generation {
            return Err(STALE);
        }
        self.list.get(index).copied().ok_or(GONE)
    }

    /// Keeps the path of an `Unlisted` answer, only while its request is still the current one.
    pub fn keep(&mut self, seq: u64, answer: &FinderAnswer) {
        if seq == self.seq
            && let FinderAnswer::Unlisted { found, .. } = answer
        {
            self.unlisted = Some((seq, found.forced.picked.clone()));
        }
    }

    /// The path a forced removal may be bound to: that of request `seq`, and only while it is the current one.
    pub fn bindable(&self, seq: u64) -> Option<PathBuf> {
        if self.seq != seq {
            return None;
        }
        self.unlisted.as_ref().filter(|(n, _)| *n == seq).map(|(_, p)| p.clone())
    }
}

/// Writes `ForceSlot` for request `seq` once its fresh check was `Ok` (so the path is also the checked one, I3); nothing is written when the request is
/// stale or the path differs.
pub(crate) fn commit(finder: &Finder, force: &mut ForceState, seq: u64, path: &Path) -> Result<(), &'static str> {
    if finder.bindable(seq).as_deref() != Some(path) {
        return Err(STALE);
    }
    force.pick(path.to_path_buf());
    force.record_check(path, true);
    Ok(())
}

pub(crate) struct FinderSlot(pub Mutex<Finder>);

impl FinderSlot {
    pub fn get(&self) -> MutexGuard<'_, Finder> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Set while the picker or a mapping command runs; a second call gets `FINDER_BUSY`. Shared with the overlay thread, which clears it on any exit.
#[derive(Clone, Default)]
pub(crate) struct FinderBusy(pub Arc<AtomicBool>);

pub(crate) struct BusyGuard(Arc<AtomicBool>);

impl FinderBusy {
    pub fn take(&self) -> Result<BusyGuard, &'static str> {
        if self.0.swap(true, Ordering::SeqCst) { Err(BUSY) } else { Ok(BusyGuard(self.0.clone())) }
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn own() -> (u32, PathBuf) {
    let exe = std::env::current_exe().unwrap_or_default();
    (std::process::id(), uni_core::paths::canonical(&exe).unwrap_or(exe))
}

/// Runs one mapping on the blocking pool as the current request and returns its answer with the request number.
async fn map(slot: &FinderSlot, seq: u64, work: impl FnOnce(&Env, (u32, &Path)) -> uni_core::Result<FinderAnswer> + Send + 'static, env: Env) -> Res<FinderReply> {
    let answer = blocking(move || {
        let (pid, exe) = own();
        s(work(&env, (pid, &exe)))
    })
    .await?;
    slot.get().keep(seq, &answer);
    Ok(FinderReply { seq, answer })
}

/// Maps the window the user picked or chose (the pid is read again: a window that closed, or whose handle another process reused, is `Gone`).
#[tauri::command]
pub(crate) async fn finder_resolve(env: State<'_, Env>, slot: State<'_, FinderSlot>, busy: State<'_, FinderBusy>) -> Res<FinderReply> {
    let _g = busy.take()?;
    let (seq, target) = {
        let mut f = slot.get();
        (f.next(), f.target.take())
    };
    let (hwnd, pid, via) = target.ok_or(NO_TARGET)?;
    map(
        &slot,
        seq,
        move |env, own| {
            let gone = |name: &str| FinderAnswer::Gone { facts: FinderFacts { via, pid: Some(pid), exe: None, name: name.into(), title: None, no_handle: false, host: None, web_app: false } };
            let Some(w) = finder::window_facts(hwnd, own.0).filter(|w| w.pid == pid) else { return Ok(gone("?")) };
            let via = finder::surface(&w.class, via);
            let src = Source::Process { pid: w.hosted_pid.unwrap_or(w.pid), aumid: w.aumid, title: w.title, via };
            finder::resolve(env, own, src)
        },
        env.inner().clone(),
    )
    .await
}

/// Maps what was dropped on the window. Several paths are not one program.
#[tauri::command]
pub(crate) async fn finder_dropped(env: State<'_, Env>, slot: State<'_, FinderSlot>, busy: State<'_, FinderBusy>) -> Res<FinderReply> {
    let _g = busy.take()?;
    let (seq, paths) = {
        let mut f = slot.get();
        (f.next(), std::mem::take(&mut f.dropped))
    };
    map(&slot, seq, move |env, own| finder::from_paths(env, own, &paths), env.inner().clone()).await
}

/// The UI dropped its drop zone without taking the paths (a drop on another screen).
#[tauri::command]
pub(crate) fn finder_forget(slot: State<FinderSlot>) {
    slot.get().dropped.clear();
}

/// The shell fallback uses the native picker and the same read-only resolver as a drop. Cancel keeps the old answer.
#[tauri::command]
pub(crate) async fn finder_file(app: AppHandle, env: State<'_, Env>, slot: State<'_, FinderSlot>, busy: State<'_, FinderBusy>, title: String, filter: String) -> Res<Option<FinderReply>> {
    let _g = busy.take()?;
    let Some(path) = super::pick_program(app, &env, title, filter, &["exe", "lnk", "url"]).await? else { return Ok(None) };
    let seq = slot.get().next();
    map(&slot, seq, move |env, own| finder::from_path(env, own, &path), env.inner().clone()).await.map(Some)
}

/// One row of the window list: the title and the program file name (untrusted text, the UI marks bidi characters).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WinRow {
    generation: u64,
    index: usize,
    title: String,
    name: String,
}

/// The windows of the Alt+Tab list, in z-order. The handles stay here; the UI gets row numbers.
#[tauri::command]
pub(crate) async fn finder_windows(slot: State<'_, FinderSlot>, busy: State<'_, FinderBusy>) -> Res<Vec<WinRow>> {
    let generation = {
        let _g = busy.take()?;
        let mut f = slot.get();
        f.target = None;
        f.next()
    };
    let (rows, list) = blocking(move || {
        let own = std::process::id();
        let mut names: HashMap<u32, String> = HashMap::new();
        let (mut rows, mut list) = (Vec::new(), Vec::new());
        for w in finder::windows(own).into_iter().filter(|w| finder::listable(w, own)) {
            let name = names.entry(w.pid).or_insert_with(|| finder::process(w.pid).map(|p| p.name).unwrap_or_else(|| "?".into())).clone();
            rows.push(WinRow { generation, index: rows.len(), title: w.title.clone(), name });
            list.push((w.hwnd, w.pid));
        }
        Ok((rows, list))
    })
    .await?;
    slot.get().finish_list(generation, list)?;
    Ok(rows)
}

/// Binds a row of the list as the target: the window must still exist and belong to the same process.
#[tauri::command]
pub(crate) fn finder_window(slot: State<FinderSlot>, busy: State<FinderBusy>, generation: u64, index: usize) -> Res<()> {
    let _g = busy.take()?;
    let mut f = slot.get();
    let (hwnd, pid) = f.row(generation, index)?;
    if finder::window_pid(hwnd) != Some(pid) {
        return Err(GONE.into());
    }
    f.target = Some((hwnd, pid, FinderVia::List));
    Ok(())
}

/// Binds the forced removal to the `Unlisted` answer of request `seq`: the path is checked again (read only) and, only when it is still usable and
/// `seq` is still the current request, written to the slot the confirmation uses. Anything else is `FINDER_STALE`.
#[tauri::command]
pub(crate) async fn finder_force(env: State<'_, Env>, slot: State<'_, FinderSlot>, force: State<'_, ForceSlot>, busy: State<'_, FinderBusy>, seq: u64) -> Res<ForceFound> {
    let _g = busy.take()?;
    let path = slot.get().bindable(seq).ok_or(STALE)?;
    let env = env.inner().clone();
    let p = path.clone();
    let check = blocking(move || s(uni_core::force::check(&env, &p))).await?;
    let ForceCheck::Ok { found } = check else { return Err(STALE.into()) };
    commit(&slot.get(), &mut force.get(), seq, &path)?;
    Ok(*found)
}

/// One slot while the page is starting. A later click replaces the initial target as it would on the programs list.
/// Switching to live delivery and taking the cold target must be one operation: no event before the listener exists.
struct Opening<T> {
    paths: Option<Vec<PathBuf>>,
    live: Option<T>,
}

impl<T: Clone> Opening<T> {
    fn receive(&mut self, path: PathBuf) -> Option<(T, PathBuf)> {
        if let Some(live) = &self.live {
            return Some((live.clone(), path));
        }
        self.paths = Some(vec![path]);
        None
    }

    fn ready(&mut self, live: T) -> Option<Vec<PathBuf>> {
        self.live = Some(live);
        self.paths.take()
    }
}

type SharedOpening = Arc<Mutex<Opening<AppHandle>>>;

/// The page takes its reference once. Only the serving thread then holds the handle, never the app's managed state.
pub(crate) struct OpenPending(Mutex<Option<SharedOpening>>);

pub(crate) fn opening(paths: Option<Vec<PathBuf>>) -> (OpenPending, impl Fn(PathBuf) + Send + 'static) {
    let gate = Arc::new(Mutex::new(Opening { paths, live: None }));
    let pending = OpenPending(Mutex::new(Some(gate.clone())));
    (pending, move |path| {
        let next = super::lock(&gate).receive(path);
        if let Some((app, path)) = next {
            on_open(&app, path);
        }
    })
}

#[tauri::command]
pub(crate) fn finder_ready(app: AppHandle, pending: State<OpenPending>, slot: State<FinderSlot>) -> bool {
    let Some(gate) = super::lock(&pending.0).take() else { return false };
    let mut gate = super::lock(&gate);
    let Some(paths) = gate.ready(app) else { return false };
    slot.get().dropped = paths;
    true
}

/// Stores `paths` for the next mapping, replacing older ones, unless a mapping or the picker runs (then nothing is stored). `false` is the busy answer.
pub(crate) fn store(slot: &FinderSlot, busy: &FinderBusy, paths: Vec<PathBuf>) -> bool {
    if busy.0.load(Ordering::SeqCst) {
        return false;
    }
    slot.get().dropped = paths;
    true
}

/// Paths from outside (a drop, the Explorer menu): kept in the slot and the page is told by `event`; while a mapping or the picker runs only the busy
/// event is sent and nothing is stored.
pub(crate) fn accept(app: &AppHandle, paths: Vec<PathBuf>, event: &str) {
    if store(&app.state::<FinderSlot>(), &app.state::<FinderBusy>(), paths) {
        let _ = app.emit(event, ());
    } else {
        let _ = app.emit("finder-drop-busy", ());
    }
}

/// A path handed over by a second process (`--open-path`, over the pipe of `uni_core::open`). While the picker or a mapping runs the window is not touched at
/// all (the overlay's focus protocol owns it): only the busy toast. Otherwise the window comes to the front and the page decides, as for a drop, whether
/// the screen can take it.
pub(crate) fn on_open(app: &AppHandle, path: PathBuf) {
    if app.state::<FinderBusy>().0.load(Ordering::SeqCst) {
        let _ = app.emit("finder-drop-busy", ());
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    accept(app, vec![path], "finder-open");
}

// shortcut: drag-and-drop does not reach a window started as administrator (UIPI blocks OLE drops from Explorer), upgrade: none, the hint is hidden there.
/// A drop on the window: the paths wait in the slot (replacing older ones) and the page is told; while a mapping or the picker runs nothing is stored.
pub(crate) fn on_drop(window: &Window, event: &WindowEvent) {
    if let Some(paths) = dropped_paths(window.label(), event) {
        accept(window.app_handle(), paths.to_vec(), "finder-drop");
    }
}

// Wry delivers the top-level WebviewWindow's drop as a window event. Child webviews have a separate stream.
fn dropped_paths<'a>(label: &str, event: &'a WindowEvent) -> Option<&'a [PathBuf]> {
    match (label, event) {
        ("main", WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. })) => Some(paths),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unlisted(path: &str) -> FinderAnswer {
        let forced = Forced { picked: PathBuf::from(path), folder: None, search_names: vec![] };
        let found = ForceFound { forced, name: "x".into(), publisher: None, product: None, file_version: None, uninstallers: vec![], shortcuts: vec![], other_volume: false, outside_zones: false };
        FinderAnswer::Unlisted {
            found: Box::new(found),
            facts: FinderFacts { via: FinderVia::Window, pid: None, exe: None, name: "x".into(), title: None, no_handle: false, host: None, web_app: false },
        }
    }

    /// One request that ended `Unlisted`: its seq and the finder holding its path.
    fn answered(f: &mut Finder, path: &str) -> u64 {
        let seq = f.next();
        f.keep(seq, &unlisted(path));
        seq
    }

    #[test]
    fn a_current_request_binds_and_writes_the_slot() {
        let mut f = Finder::default();
        let mut force = ForceState::default();
        let seq = answered(&mut f, r"C:\a\x.exe");
        assert_eq!(commit(&f, &mut force, seq, Path::new(r"C:\a\x.exe")), Ok(()));
        assert_eq!(force.picked.as_deref(), Some(Path::new(r"C:\a\x.exe")));
        assert_eq!(force.checked, force.picked, "the finder checked it just now");
    }

    #[test]
    fn a_stale_seq_is_refused_and_the_slot_stays_untouched() {
        let mut f = Finder::default();
        let sentinel = Some(PathBuf::from(r"C:\earlier\pick.exe"));
        let mut force = ForceState { picked: sentinel.clone(), checked: None };
        let old = answered(&mut f, r"C:\a\old.exe");
        let new = answered(&mut f, r"C:\b\new.exe");
        assert_ne!(old, new);
        // two requests in a row leave only the second bindable
        assert_eq!(f.bindable(old), None);
        assert_eq!(commit(&f, &mut force, old, Path::new(r"C:\a\old.exe")), Err(STALE));
        assert_eq!(force.picked, sentinel, "a refusal never writes the slot");
        assert_eq!(commit(&f, &mut force, new, Path::new(r"C:\a\old.exe")), Err(STALE), "the seq of the new request with the path of the old one");
        assert_eq!(commit(&f, &mut force, new + 1, Path::new(r"C:\b\new.exe")), Err(STALE), "a seq that was never issued");
        assert_eq!(force.picked, sentinel);
        assert_eq!(commit(&f, &mut force, new, Path::new(r"C:\b\new.exe")), Ok(()));
    }

    #[test]
    fn a_newer_request_clears_the_unlisted_path() {
        let mut f = Finder::default();
        let seq = answered(&mut f, r"C:\a\x.exe");
        assert!(f.bindable(seq).is_some());
        let next = f.next();
        assert_eq!(f.bindable(seq), None, "the old request lost its path");
        assert_eq!(f.bindable(next), None, "and the new one has none yet");
        // an answer that arrives after a newer request started is not kept
        f.keep(seq, &unlisted(r"C:\a\x.exe"));
        assert_eq!(f.unlisted, None);
    }

    #[test]
    fn a_call_without_an_unlisted_answer_is_refused() {
        let mut f = Finder::default();
        let mut force = ForceState::default();
        let seq = f.next();
        f.keep(seq, &FinderAnswer::Own { facts: FinderFacts { via: FinderVia::Drop, pid: None, exe: None, name: "x".into(), title: None, no_handle: false, host: None, web_app: false } });
        assert_eq!(f.bindable(seq), None);
        assert_eq!(commit(&f, &mut force, seq, Path::new(r"C:\a\x.exe")), Err(STALE));
        assert_eq!(force.picked, None);
        assert_eq!(commit(&f, &mut force, 0, Path::new(r"C:\a\x.exe")), Err(STALE), "seq 0 is not a request");
    }

    #[test]
    fn a_late_window_list_or_click_cannot_select_another_row_after_refresh() {
        let mut f = Finder::default();
        let old = f.next();
        f.finish_list(old, vec![(11, 12)]).unwrap();
        let fresh = f.next();
        assert_eq!(f.row(old, 0), Err(STALE));
        assert_eq!(f.row(fresh, 0), Err(GONE));
        f.finish_list(fresh, vec![(21, 22)]).unwrap();
        assert_eq!(f.finish_list(old, vec![(31, 32)]), Err(STALE));
        assert_eq!(f.row(old, 0), Err(STALE));
        assert_eq!(f.row(fresh, 0), Ok((21, 22)));
        assert_eq!(f.row(fresh, 1), Err(GONE));
        assert!(f.target.is_none() && f.bindable(fresh).is_none());
    }

    #[test]
    fn cold_clicks_leave_one_target_then_deliver_only_live_events() {
        let mut gate = Opening { paths: Some(vec!["first.exe".into()]), live: None };
        assert_eq!(gate.receive("second.exe".into()), None);
        assert_eq!(gate.ready(1), Some(vec!["second.exe".into()]));
        assert_eq!(gate.receive("third.exe".into()), Some((1, "third.exe".into())));
        assert_eq!(gate.ready(2), None);
        assert_eq!(gate.paths, None);
        let mut malformed = Opening { paths: Some(Vec::new()), live: None };
        assert_eq!(malformed.ready(1), Some(Vec::new()));
    }

    #[test]
    fn the_main_window_only_accepts_a_completed_drop_and_keeps_all_paths() {
        let paths = vec![PathBuf::from("first.exe"), PathBuf::from("second.lnk")];
        let position = tauri::PhysicalPosition::new(1.0, 2.0);
        let enter = WindowEvent::DragDrop(DragDropEvent::Enter { paths: paths.clone(), position });
        let drop = WindowEvent::DragDrop(DragDropEvent::Drop { paths: paths.clone(), position });
        assert_eq!(dropped_paths("main", &enter), None);
        assert_eq!(dropped_paths("main", &WindowEvent::DragDrop(DragDropEvent::Leave)), None);
        assert_eq!(dropped_paths("other", &drop), None);
        assert_eq!(dropped_paths("main", &drop), Some(paths.as_slice()));
    }

    #[test]
    fn paths_from_outside_are_stored_unless_busy_and_the_last_one_wins() {
        let (slot, busy) = (FinderSlot(Mutex::new(Finder::default())), FinderBusy::default());
        let (one, two, three) = (PathBuf::from(r"C:\a\one.exe"), PathBuf::from(r"C:\a\two.exe"), PathBuf::from(r"C:\a\three.exe"));
        assert!(store(&slot, &busy, vec![one]));
        assert!(store(&slot, &busy, vec![two.clone()]));
        assert_eq!(slot.get().dropped, vec![two.clone()], "a second accept replaces the first");
        let g = busy.take().unwrap();
        assert!(!store(&slot, &busy, vec![three]), "busy stores nothing");
        assert_eq!(slot.get().dropped, vec![two]);
        drop(g);
        assert!(store(&slot, &busy, vec![]));
    }

    #[test]
    fn only_one_mapping_runs_at_a_time() {
        let busy = FinderBusy::default();
        let g = busy.take().unwrap();
        assert_eq!(busy.take().err(), Some(BUSY));
        drop(g);
        assert!(busy.take().is_ok(), "the guard frees it, even when the work failed");
    }
}
