#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Launcher games (roadmap 3f, docs/launchers.md): detection, the launcher-aware wait, entry state and leftovers, all against the fake Steam of
//! `sandbox::seed_steam` (a root and a second library outside every sandbox zone). Nothing here starts a real Steam.
mod common;
use common::Fixture;
use std::fs;
use std::path::{Path, PathBuf};
use uni_core::env::Env;
use uni_core::launcher::{STEAM_AMBIGUOUS, STEAM_NOT_INSTALLED};
use uni_core::model::*;
use uni_core::sandbox::{self, STEAM_GAME};
use uni_core::{inventory, ops};

const GAME_ID: &str = "HKCU64:Steam App 4242";
const CONTROL_ID: &str = "HKCU64:Steam App 4343";

fn steam() -> Fixture {
    let f = Fixture::new();
    sandbox::seed_steam(&f.env).unwrap();
    steam_client_when_elevated();
    f
}

/// The hand-off these tests model needs a running Steam. Elevated (GitHub runners are), the cold-start refusal D12 fires when no `steam.exe`
/// runs, so stand one up once per test binary: a copy of cmd.exe named steam.exe that pings for two minutes. Unelevated nothing is started.
#[allow(clippy::zombie_processes)] // the stand-in must outlive the tests; ping ends by itself
fn steam_client_when_elevated() {
    static CLIENT: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        if !uni_core::elevation::is_elevated() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("uni-steam-client-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("steam.exe");
        fs::copy(std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into()), &exe).unwrap();
        let null = std::process::Stdio::null;
        std::process::Command::new(&exe).args(["/c", "ping -n 120 127.0.0.1"]).stdin(null()).stdout(null()).stderr(null()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
    });
}

fn acf(env: &Env, id: &str) -> PathBuf {
    let lib = if id == STEAM_GAME { sandbox::steam_lib2(env) } else { sandbox::steam_root(env) };
    lib.join(format!(r"steamapps\appmanifest_{id}.acf"))
}

#[test]
fn describe_fills_the_launcher_game() {
    let f = steam();
    let d = ops::describe(&f.env, GAME_ID).unwrap();
    assert_eq!(d.launch_error, None);
    let g = d.launch.unwrap().launcher.expect("a Steam game");
    assert_eq!(g.kind, LauncherKind::Steam);
    assert_eq!(g.app_id, STEAM_GAME);
    assert_eq!(g.library, sandbox::steam_lib2(&f.env).join("steamapps"));
    assert_eq!(g.install_dir, Some(sandbox::steam_lib2(&f.env).join(r"steamapps\common\Sandbox Game")), "from the acf: the entry has no InstallLocation");
    // the control game keeps its own library; an ordinary program has no launcher
    let c = ops::describe(&f.env, CONTROL_ID).unwrap().launch.unwrap().launcher.unwrap();
    assert_eq!(c.library, sandbox::steam_root(&f.env).join("steamapps"));
    let notes = inventory::list_programs(&f.env, false).unwrap().into_iter().find(|a| a.display_name == "Sandbox Notes").unwrap();
    assert_eq!(ops::describe(&f.env, &notes.id).unwrap().launch.unwrap().launcher, None);
}

#[test]
fn describe_refuses_a_game_steam_does_not_list() {
    let f = steam();
    fs::remove_file(acf(&f.env, STEAM_GAME)).unwrap();
    let d = ops::describe(&f.env, GAME_ID).unwrap();
    assert_eq!((d.launch.is_none(), d.launch_error.as_deref()), (true, Some(STEAM_NOT_INSTALLED)));
    assert!(ops::begin(&f.env, GAME_ID, false).is_err(), "begin refuses: nothing is started");
    // the same acf in two libraries: ambiguous
    let text = "\"AppState\"\n{\n\t\"appid\"\t\t\"4242\"\n\t\"installdir\"\t\t\"Sandbox Game\"\n}\n";
    fs::write(acf(&f.env, STEAM_GAME), text).unwrap();
    fs::write(sandbox::steam_root(&f.env).join(r"steamapps\appmanifest_4242.acf"), text).unwrap();
    assert_eq!(ops::describe(&f.env, GAME_ID).unwrap().launch_error.as_deref(), Some(STEAM_AMBIGUOUS));
}

#[test]
fn begin_stores_the_launcher_in_the_manifest() {
    let f = steam();
    let op = ops::begin(&f.env, GAME_ID, false).unwrap();
    let g = op.launch.launcher.clone().unwrap();
    assert_eq!(g.app_id, STEAM_GAME);
    let text = fs::read_to_string(f.env.data_dir.join("operations").join(&op.id).join("manifest.json")).unwrap();
    assert!(text.contains("\"launcher\"") && text.contains("\"appId\": \"4242\""), "{text}");
    assert_eq!(ops::load(&f.env, &op.id).unwrap().launch.launcher, Some(g));
    // an ordinary program's manifest does not mention it
    let notes = inventory::list_programs(&f.env, false).unwrap().into_iter().find(|a| a.display_name == "Sandbox Notes").unwrap();
    let n = ops::begin(&f.env, &notes.id, false).unwrap();
    let text = fs::read_to_string(f.env.data_dir.join("operations").join(&n.id).join("manifest.json")).unwrap();
    assert!(!text.contains("launcher") && !text.contains("launcherGoneMs"), "other manifests stay byte-identical");
}

#[test]
fn a_manifest_of_a_later_launcher_kind_still_loads() {
    let json = r#"{"kind":"gog","appId":"7","library":"C:\\x"}"#;
    let g: LauncherGame = serde_json::from_str(json).unwrap();
    assert_eq!(g.kind, LauncherKind::Unknown);
}


// ---- the wait, the entry state and the scan of a game that Steam removed (S2) ----

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uni_core::model::EntryState;
use uni_core::native::RunOptions;
use uni_core::sandbox::STEAM_CONTROL;
use uni_core::{registry, batch};
use winreg::enums::KEY_ALL_ACCESS;

fn key(f: &Fixture, id: &str) -> RegPath {
    f.env.uninstall_roots[0].child(&format!("Steam App {id}"))
}

/// What Steam leaves behind: the key stays with no value.
fn empty_key(f: &Fixture, id: &str) {
    let k = registry::open(&key(f, id), KEY_ALL_ACCESS).unwrap();
    for (n, _) in k.enum_values().flatten().collect::<Vec<_>>() {
        k.delete_value(n).unwrap();
    }
}

/// `steam.exe` of the fake Steam becomes a copy of cmd.exe, so a run can really start, exit or stay alive.
fn steam_is_cmd(f: &Fixture) {
    fs::copy(f.env.folders.system_dir.join("cmd.exe"), sandbox::steam_root(&f.env).join("steam.exe")).unwrap();
}

/// The stored launch keeps its Steam argv; only the command line the shell starts is replaced.
fn run_args(f: &Fixture, op: &Operation, args: &str) {
    let mut op = ops::load(&f.env, &op.id).unwrap();
    op.launch.args = args.to_string();
    ops::save(&f.env, &op).unwrap();
}

fn fast(timeout_ms: u64) -> RunOptions {
    RunOptions { timeout: Duration::from_millis(timeout_ms), show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

/// What Steam does to a game after the user confirms: the acf goes, the key is emptied.
fn steam_removes(f: &Fixture, id: &str) {
    fs::remove_file(acf(&f.env, id)).unwrap();
    empty_key(f, id);
}

fn entry(f: &Fixture, op: &Operation) -> EntryState {
    uni_core::inventory::entry_state(&op.app, &op.launch, None, &f.env.folders.windows_dir)
}

#[test]
fn entry_state_table() {
    // (what the test does to the fake Steam, the expected state)
    type Act = Box<dyn Fn(&Fixture)>;
    let cases: Vec<(&str, Act, EntryState)> = vec![
        ("listed", Box::new(|_| {}), EntryState::Present),
        ("key gone", Box::new(|f| registry::delete_key(&key(f, STEAM_GAME)).unwrap()), EntryState::Gone),
        ("acf gone, key emptied", Box::new(|f| steam_removes(f, STEAM_GAME)), EntryState::Gone),
        ("acf gone, values left", Box::new(|f| fs::remove_file(acf(&f.env, STEAM_GAME)).unwrap()), EntryState::Orphaned),
        ("library folder removed", Box::new(|f| fs::remove_dir_all(sandbox::steam_lib2(&f.env).join("steamapps")).unwrap()), EntryState::Present),
        (
            "acf moved to library 1",
            Box::new(|f| {
                let text = fs::read(acf(&f.env, STEAM_GAME)).unwrap();
                fs::remove_file(acf(&f.env, STEAM_GAME)).unwrap();
                fs::write(sandbox::steam_root(&f.env).join(r"steamapps\appmanifest_4242.acf"), text).unwrap();
                empty_key(f, STEAM_GAME);
            }),
            EntryState::Present,
        ),
        (
            "broken list, acf gone",
            Box::new(|f| {
                steam_removes(f, STEAM_GAME);
                fs::write(sandbox::steam_root(&f.env).join(r"steamapps\libraryfolders.vdf"), "\"libraryfolders\" {").unwrap();
            }),
            EntryState::Present,
        ),
    ];
    for (name, act, want) in cases {
        for stored in [true, false] {
            let f = steam();
            let mut op = ops::begin(&f.env, GAME_ID, false).unwrap();
            if !stored {
                op.launch.launcher = None; // made before this feature: recognised by its argv
            }
            act(&f);
            assert_eq!(entry(&f, &op), want, "{name} (stored launcher: {stored})");
        }
    }
}

#[test]
fn the_wait_follows_the_library_not_the_process() {
    // (a) the hand-off: the root exits at once, Steam deletes the game a second later
    let f = steam();
    steam_is_cmd(&f);
    let op = ops::begin(&f.env, GAME_ID, false).unwrap();
    run_args(&f, &op, "/c exit 0");
    let env = f.env.clone();
    let (deleted, t0) = (Arc::new(std::sync::atomic::AtomicU64::new(0)), Instant::now());
    let d = deleted.clone();
    let th = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1000));
        fs::remove_file(sandbox::steam_lib2(&env).join(r"steamapps\appmanifest_4242.acf")).unwrap();
        d.store(uni_core::now_ms(), SeqCst);
        let k = registry::open(&env.uninstall_roots[0].child("Steam App 4242"), KEY_ALL_ACCESS).unwrap();
        for (n, _) in k.enum_values().flatten().collect::<Vec<_>>() {
            k.delete_value(n).unwrap();
        }
    });
    let done = ops::run_native(&f.env, &op.id, &fast(60_000)).unwrap();
    th.join().unwrap();
    let n = done.native.clone().unwrap();
    assert!(t0.elapsed() >= Duration::from_millis(1000), "it did not return when the root exited");
    assert!(n.launcher_gone_ms.unwrap() >= deleted.load(SeqCst), "{n:?}");
    assert!(n.processes.is_empty() && n.exit_code.is_none() && !n.reboot_required && !n.timed_out && !n.stopped_by_user, "{n:?}");
    assert_eq!(done.entry_after, Some(EntryState::Gone));
    assert_eq!(done.status, OpStatus::AwaitingReview, "{:?}", done.status_detail);
    // the scan is allowed and the plan is a game's, not the program-still-installed refusal
    assert!(ops::scan_leftovers(&f.env, &op.id).is_ok());
}

#[test]
fn a_launcher_that_stays_alive_does_not_hold_the_wait() {
    // (b) the Steam that was not running: our steam.exe becomes the client and never exits; nothing is killed
    let f = steam();
    steam_is_cmd(&f);
    let op = ops::begin(&f.env, GAME_ID, false).unwrap();
    run_args(&f, &op, "/c ping -n 12 127.0.0.1 >nul");
    let env = f.env.clone();
    let th = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        fs::remove_file(sandbox::steam_lib2(&env).join(r"steamapps\appmanifest_4242.acf")).unwrap();
    });
    let done = ops::run_native(&f.env, &op.id, &fast(60_000)).unwrap();
    th.join().unwrap();
    assert!(done.native.as_ref().unwrap().launcher_gone_ms.is_some());
    let steam_exe = sandbox::steam_root(&f.env).join("steam.exe");
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", "(Get-CimInstance Win32_Process -Filter \"Name='steam.exe'\").ExecutablePath"]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).to_lowercase().contains(&steam_exe.to_string_lossy().to_lowercase()), "the root is still alive after the wait");
    std::thread::sleep(Duration::from_secs(12)); // let it finish so nothing outlives the test
}

#[test]
fn stop_and_timeout_keep_the_operation_running_until_steam_is_done() {
    // (c) the user stops waiting while the game is still listed
    let f = steam();
    steam_is_cmd(&f);
    let op = ops::begin(&f.env, GAME_ID, false).unwrap();
    run_args(&f, &op, "/c exit 0");
    // The operation lock can delay dispatch longer than the stop timer. Exercise a
    // real hand-off first, separately from the pre-launch cancellation test.
    let mut o = fast(60_000);
    let (started, waiting) = std::sync::mpsc::sync_channel(1);
    o.on_wait = Some(Box::new(move |phase| {
        if phase == uni_core::native::NativeWait::Launcher {
            started.try_send(()).unwrap();
        }
    }));
    let stop = o.stop.clone();
    let th = std::thread::spawn(move || {
        waiting.recv_timeout(Duration::from_secs(60)).expect("the launcher wait never started");
        std::thread::sleep(Duration::from_millis(500));
        stop.store(true, SeqCst);
    });
    let done = ops::run_native(&f.env, &op.id, &o).unwrap();
    th.join().unwrap();
    assert!(done.native.as_ref().unwrap().stopped_by_user);
    assert_eq!(BatchRun::from(done.native.as_ref().unwrap()).wait, BatchWait::Stopped);
    assert_eq!(done.status, OpStatus::Running);
    let err = ops::scan_leftovers(&f.env, &op.id).unwrap_err().0;
    assert!(err.contains("still installed"), "{err}");
    steam_removes(&f, STEAM_GAME);
    assert!(ops::scan_leftovers(&f.env, &op.id).is_ok(), "the same operation is scanned once Steam is done");
    // (d) the timeout
    let f = steam();
    steam_is_cmd(&f);
    let op = ops::begin(&f.env, GAME_ID, false).unwrap();
    run_args(&f, &op, "/c exit 0");
    let done = ops::run_native(&f.env, &op.id, &fast(1500)).unwrap();
    assert!(done.native.unwrap().timed_out);
}

#[test]
fn a_restart_code_of_the_hand_off_means_nothing() {
    // (e) the root's exit code 3010 is neither recorded nor a restart
    let f = steam();
    steam_is_cmd(&f);
    let op = ops::begin(&f.env, GAME_ID, false).unwrap();
    run_args(&f, &op, "/c exit 3010");
    let env = f.env.clone();
    let th = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        fs::remove_file(sandbox::steam_lib2(&env).join(r"steamapps\appmanifest_4242.acf")).unwrap();
    });
    let done = ops::run_native(&f.env, &op.id, &fast(60_000)).unwrap();
    th.join().unwrap();
    let n = done.native.clone().unwrap();
    assert!(n.exit_code.is_none() && !n.reboot_required);
    assert_ne!(done.status, OpStatus::PendingReboot);
    assert!(ops::scan_leftovers(&f.env, &op.id).is_ok());
}

#[test]
fn a_window_closed_during_the_wait_can_be_continued() {
    // (f) no run on record
    let f = steam();
    let op = ops::begin(&f.env, GAME_ID, false).unwrap();
    let err = ops::scan_leftovers(&f.env, &op.id).unwrap_err().0;
    assert!(err.contains("has not run yet"), "the game is still listed: {err}");
    steam_removes(&f, STEAM_GAME);
    let after = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let n = after.native.expect("the removal was recorded");
    assert!(n.launcher_gone_ms.is_some() && n.processes.is_empty() && n.exit_code.is_none());
    assert_eq!(after.entry_after, Some(EntryState::Gone));
    assert!(after.plan.is_some());
}

#[test]
fn the_elevated_cold_start_decision() {
    // D12 as a pure decision; the real elevated path is not run by an agent
    use uni_core::launcher::start_refused;
    assert!(start_refused(true, false));
    assert!(!start_refused(true, true) && !start_refused(false, false) && !start_refused(false, true));
}

fn plan_after_removal(f: &Fixture, id: &str, app_id: &str, empty: bool) -> Plan {
    let op = ops::begin(&f.env, app_id, false).unwrap();
    if empty {
        steam_removes(f, id);
    } else {
        fs::remove_file(acf(&f.env, id)).unwrap();
    }
    ops::scan_leftovers(&f.env, &op.id).unwrap().plan.unwrap()
}

fn paths_of(p: &Plan) -> Vec<PathBuf> {
    p.candidates.iter().filter_map(|c| if let Target::Path { path, .. } = &c.target { Some(path.clone()) } else { None }).collect()
}

#[test]
fn the_folder_comes_from_the_acf_and_the_control_game_is_left_alone() {
    let f = steam();
    let lib2 = sandbox::steam_lib2(&f.env).join("steamapps");
    let p = plan_after_removal(&f, STEAM_GAME, GAME_ID, true);
    assert_eq!(p.install_dir, Some(lib2.join(r"common\Sandbox Game")));
    assert!(matches!(p.install_dir_status, DirStatus::Confirmed {}) && !p.corroborated);
    let paths = paths_of(&p);
    assert!(paths.iter().any(|x| x.ends_with("game.exe")), "{paths:?}");
    let root = sandbox::steam_root(&f.env);
    assert!(!paths.iter().any(|x| uni_core::paths::is_inside(x, &root.join(r"steamapps\common\Sandbox Control Game"))), "the control game's files are never offered");
    // the emptied key is offered at 60 (Review); D1 ticks it like every unblocked row, so the score and tier are what the review shows
    let k = p.candidates.iter().find(|c| matches!(&c.target, Target::RegKey { key: k } if k.path.ends_with("Steam App 4242"))).unwrap();
    assert_eq!((k.score, k.tier, k.blocks.is_empty()), (60, Tier::Review, true), "{:?}", k.evidence);
    assert!(p.candidates.iter().all(|c| c.tier != Tier::Safe && c.selected == c.blocks.is_empty()), "{:?}", p.candidates.iter().map(|c| (&c.id, c.tier)).collect::<Vec<_>>());
}

#[test]
fn the_key_is_blocked_while_steam_lists_the_game_and_only_its_own_key_is_safe() {
    let f = steam();
    // listed: preview offers the key with the block
    let before = ops::preview(&f.env, GAME_ID).unwrap();
    let k = before.candidates.iter().find(|c| matches!(&c.target, Target::RegKey { key: k } if k.path.ends_with("Steam App 4242"))).unwrap();
    assert!(k.blocks.iter().any(|b| b.code == BlockCode::AppStillInstalled && b.detail.contains("Steam library")), "{:?}", k.blocks);
    // D8: the only Safe candidate of a Steam game is its own key with values that point into the confirmed folder (D1 ticks the weaker rows too)
    let f = steam();
    let p = plan_after_removal(&f, STEAM_CONTROL, CONTROL_ID, false);
    let selected: Vec<&str> = p.candidates.iter().filter(|c| c.tier == Tier::Safe).map(|c| c.id.as_str()).collect();
    assert_eq!(selected.len(), 1, "{selected:?}");
    assert!(selected[0].starts_with("key:hkcu64:") && selected[0].ends_with("steam app 4343"), "{selected:?}");
    let k = p.candidates.iter().find(|c| c.tier == Tier::Safe).unwrap();
    assert_eq!((k.score, k.tier, k.selected), (90, Tier::Safe, true), "{:?}", k.evidence);
}

#[test]
fn steam_root_and_library_folders_are_never_a_games_folder() {
    // D11: the entry's InstallLocation or DisplayIcon names steam.exe's folder; the acf's installdir is unusable
    let bad_acf = |f: &Fixture| fs::write(acf(&f.env, STEAM_GAME), "\"AppState\"\n{\n\t\"appid\"\t\t\"4242\"\n\t\"installdir\"\t\t\"..\"\n}\n").unwrap();
    let set = |f: &Fixture, name: &str, v: &Path| registry::set_string(&registry::open(&key(f, STEAM_GAME), KEY_ALL_ACCESS).unwrap(), name, &v.to_string_lossy(), false).unwrap();
    let f = steam();
    bad_acf(&f);
    let root = sandbox::steam_root(&f.env);
    set(&f, "DisplayIcon", &root.join("steam.exe"));
    let p = plan_after_removal(&f, STEAM_GAME, GAME_ID, false);
    assert!(matches!(p.install_dir_status, DirStatus::NotSet {}) && p.install_dir.is_none());
    let under_root: Vec<PathBuf> = paths_of(&p).into_iter().filter(|x| uni_core::paths::same_or_inside(x, &root)).collect();
    assert_eq!(under_root, [root.join(r"userdata\12345\4242")], "nothing under the Steam root but the game's own place is offered");
    type Place = fn(&Env) -> PathBuf;
    let places: [(&str, Place); 5] = [
        ("root", sandbox::steam_root),
        ("steamapps", |e| sandbox::steam_root(e).join("steamapps")),
        ("common", |e| sandbox::steam_root(e).join(r"steamapps\common")),
        ("library root", sandbox::steam_lib2),
        ("library steamapps", |e| sandbox::steam_lib2(e).join("steamapps")),
    ];
    for (what, place) in places {
        let f = steam();
        bad_acf(&f);
        let loc = place(&f.env);
        set(&f, "InstallLocation", &loc);
        let p = plan_after_removal(&f, STEAM_GAME, GAME_ID, false);
        assert!(matches!(&p.install_dir_status, DirStatus::Rejected { reason } if reason.contains("library folder")), "{what}: {:?}", p.install_dir_status);
        // (the game's own places lie under the root too; what is never offered is a child of the rejected folder as such)
        assert!(p.candidates.iter().all(|c| c.evidence.iter().all(|e| e.code != EvidenceCode::InInstallDir)), "{what}: no child of it is offered");
    }
}

#[test]
fn another_folder_or_another_game_in_the_acf_means_no_folder() {
    let f = steam();
    let other = f.second_dir().join("elsewhere");
    fs::create_dir_all(&other).unwrap();
    registry::set_string(&registry::open(&key(&f, STEAM_GAME), KEY_ALL_ACCESS).unwrap(), "InstallLocation", &other.to_string_lossy(), false).unwrap();
    let p = plan_after_removal(&f, STEAM_GAME, GAME_ID, false);
    assert!(matches!(&p.install_dir_status, DirStatus::Rejected { reason } if reason.contains("another folder")), "{:?}", p.install_dir_status);
    // another game's acf names the same folder: rejected, for an InstallLocation folder too
    for with_location in [false, true] {
        let f = steam();
        let lib2 = sandbox::steam_lib2(&f.env).join("steamapps");
        fs::write(lib2.join("appmanifest_9999.acf"), "\"AppState\"\n{\n\t\"appid\"\t\t\"9999\"\n\t\"installdir\"\t\t\"Sandbox Game\"\n}\n").unwrap();
        if with_location {
            registry::set_string(&registry::open(&key(&f, STEAM_GAME), KEY_ALL_ACCESS).unwrap(), "InstallLocation", &lib2.join(r"common\Sandbox Game").to_string_lossy(), false).unwrap();
        }
        let p = plan_after_removal(&f, STEAM_GAME, GAME_ID, false);
        assert!(matches!(&p.install_dir_status, DirStatus::Rejected { reason } if reason.contains("another Steam game")), "{with_location}: {:?}", p.install_dir_status);
    }
    // an acf that cannot be read: fail closed
    let f = steam();
    let lib2 = sandbox::steam_lib2(&f.env).join("steamapps");
    fs::write(lib2.join("appmanifest_9998.acf"), "\"AppState\" {").unwrap();
    let p = plan_after_removal(&f, STEAM_GAME, GAME_ID, false);
    assert!(matches!(&p.install_dir_status, DirStatus::Rejected { reason } if reason.contains("cannot be read")), "{:?}", p.install_dir_status);
}

#[test]
fn a_queue_of_steam_games_waits_on_each_library() {
    let f = steam();
    steam_is_cmd(&f);
    // two Steam games and one normal program
    let list = [GAME_ID, CONTROL_ID, "HKCU64:SandboxOrphan"].map(String::from);
    let entries = batch::prepare(&f.env, &list, false);
    assert_eq!(entries[0].preview.method, batch::preview::Method::Steam);
    assert_eq!(entries[0].preview.interaction, batch::preview::Interaction::Launcher);
    assert!(entries.iter().all(|e| e.launch.is_some() && e.excluded.is_none()), "{entries:?}");
    let mut b = batch::create(&f.env, &entries, false, false).unwrap();
    let env = f.env.clone();
    let th = std::thread::spawn(move || {
        // Steam finishes each game only after the queue has begun it. Wait for the operation, not a fixed time: `ops::lock` is process-wide,
        // so under a full run another test can delay `begin` past any fixed sleep (the acf gone before `begin` stopped the queue and this
        // loop then spun forever). Bounded, so a stopped queue fails the test instead of hanging it.
        let began = |n: usize| {
            let t = Instant::now();
            while fs::read_dir(env.data_dir.join("operations")).map_or(0, |r| r.count()) < n {
                assert!(t.elapsed() < Duration::from_secs(60), "the queue never began game {n}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        began(1);
        std::thread::sleep(Duration::from_millis(800));
        let _ = fs::remove_file(sandbox::steam_lib2(&env).join(r"steamapps\appmanifest_4242.acf"));
        began(2);
        std::thread::sleep(Duration::from_millis(500));
        let _ = fs::remove_file(sandbox::steam_root(&env).join(r"steamapps\appmanifest_4343.acf"));
    });
    let (stop, after) = (AtomicBool::new(false), AtomicBool::new(false));
    let o = fast(60_000);
    let begin = |it: &BatchItem| {
        let op = ops::begin(&f.env, &it.app_id, false)?;
        if it.app_id != "HKCU64:SandboxOrphan" {
            run_args(&f, &op, "/c exit 0");
        }
        Ok(op)
    };
    batch::run(&f.env, &mut b, &stop, &after, begin, |_, op| ops::run_native(&f.env, &op.id, &o), |_, _| {}).unwrap();
    th.join().unwrap();
    assert!(b.stopped.is_none(), "{:?}", b.stopped);
    let statuses: Vec<_> = b.items.iter().map(|i| i.status).collect();
    assert_eq!(statuses[0], Some(OpStatus::AwaitingReview), "{statuses:?} {:?}", b.items.iter().map(|i| i.skipped.clone()).collect::<Vec<_>>());
    assert_eq!(statuses[1], Some(OpStatus::AwaitingReview), "{statuses:?}");
    // a game that Steam never finishes stops the queue (the existing StillRunning rule)
    let f = steam();
    steam_is_cmd(&f);
    let entries = batch::prepare(&f.env, &[GAME_ID.to_string(), "HKCU64:SandboxOrphan".to_string()], false);
    let mut b = batch::create(&f.env, &entries, false, false).unwrap();
    let o = fast(1200);
    let begin = |it: &BatchItem| {
        let op = ops::begin(&f.env, &it.app_id, false)?;
        run_args(&f, &op, "/c exit 0");
        Ok(op)
    };
    batch::run(&f.env, &mut b, &stop, &after, begin, |_, op| ops::run_native(&f.env, &op.id, &o), |_, _| {}).unwrap();
    assert!(matches!(b.stopped, Some(BatchStop::StillRunning {})), "{:?}", b.stopped);
    assert!(b.items[1].op_id.is_none(), "the queue did not go on");
}

// ---- the places Steam keeps per game (S3) ----

fn op_after_removal(f: &Fixture, id: &str, app_id: &str) -> Operation {
    let op = ops::begin(&f.env, app_id, false).unwrap();
    steam_removes(f, id);
    ops::scan_leftovers(&f.env, &op.id).unwrap()
}

fn candidate<'a>(p: &'a Plan, path: &Path) -> Option<&'a Candidate> {
    p.candidates.iter().find(|c| matches!(&c.target, Target::Path { path: x, .. } if uni_core::paths::norm(x) == uni_core::paths::norm(path)))
}

#[test]
fn places_are_offered_for_the_signed_in_account_only() {
    let f = steam();
    let (root, lib2) = (sandbox::steam_root(&f.env), sandbox::steam_lib2(&f.env).join("steamapps"));
    let p = op_after_removal(&f, STEAM_GAME, GAME_ID).plan.unwrap();
    for (path, group) in [
        (lib2.join(r"shadercache\4242"), Group::ProgramFiles),
        (lib2.join(r"workshop\content\4242"), Group::ProgramFiles),
        (lib2.join(r"workshop\appworkshop_4242.acf"), Group::ProgramFiles),
        (root.join(r"userdata\12345\4242"), Group::Data),
    ] {
        let c = candidate(&p, &path).unwrap_or_else(|| panic!("{} is offered", path.display()));
        assert_eq!(c.group, group, "{}", path.display());
        assert!(c.blocks.is_empty() && c.selected, "{}: {:?}", path.display(), c.blocks);
        assert!(c.evidence.iter().any(|e| e.code == EvidenceCode::ExactAnchor) && c.evidence.iter().any(|e| e.code == EvidenceCode::TargetMissing && e.detail.contains("no longer lists")));
        assert!(c.score <= 75 && c.tier != Tier::Safe, "{}: {} {:?}", path.display(), c.score, c.tier);
    }
    // never offered: another account's folder, the control game's places, places that do not exist
    for path in [root.join(r"userdata\777\4242"), root.join(r"steamapps\shadercache\4343"), root.join(r"userdata\12345\4343"), lib2.join(r"downloading\4242"), lib2.join(r"temp\4242")] {
        assert!(candidate(&p, &path).is_none(), "{}", path.display());
    }
    // the icon is one candidate holding both pieces of evidence (the places never emit it again)
    let icon: Vec<&Candidate> = p.candidates.iter().filter(|c| matches!(&c.target, Target::Path { path, .. } if path.extension().is_some_and(|e| e == "ico"))).collect();
    assert_eq!(icon.len(), 1);
    let codes: Vec<EvidenceCode> = icon[0].evidence.iter().map(|e| e.code).collect();
    assert_eq!(codes, [EvidenceCode::ExactAnchor, EvidenceCode::TargetMissing], "{:?}", icon[0].evidence);
    assert!(icon[0].blocks.is_empty(), "{:?}", icon[0].blocks);
    assert!(p.candidates.iter().all(|c| c.tier != Tier::Safe && c.selected), "only an orphaned key with values is ever Safe");
}

#[test]
fn saves_are_reported_and_never_offered() {
    let f = steam();
    let (root, docs) = (sandbox::steam_root(&f.env), sandbox::documents(&f.env));
    let p = op_after_removal(&f, STEAM_GAME, GAME_ID).plan.unwrap();
    let mut want = vec![docs.join(r"My Games\Sandbox Game"), root.join(r"userdata\777\4242")];
    want.sort_by_key(|x| uni_core::paths::norm(x));
    assert_eq!(p.saves, want, "Documents by name and the other account's folder; not the signed-in account's own (a candidate)");
    for s in &p.saves {
        assert!(p.candidates.iter().all(|c| !matches!(&c.target, Target::Path { path, .. } if uni_core::paths::is_inside(path, s) || uni_core::paths::is_inside(s, path))), "{}", s.display());
    }
    // another program has no saves list at all
    let q = op_after_removal(&f, STEAM_CONTROL, CONTROL_ID).plan.unwrap();
    assert!(q.saves.is_empty(), "{:?}", q.saves);
    assert!(!serde_json::to_string(&uni_core::model::Plan { saves: vec![], ..q }).unwrap().contains("\"saves\":"));
}

#[test]
fn the_account_comes_from_the_active_user_then_from_loginusers() {
    let f = steam();
    let root = sandbox::steam_root(&f.env);
    assert_eq!(uni_core::launcher::account(&f.env, &root), Some(12345));
    registry::set_dword(&registry::open(&f.env.steam, KEY_ALL_ACCESS).unwrap(), "ActiveUser", 0).unwrap();
    assert_eq!(uni_core::launcher::account(&f.env, &root), None, "Steam not running and no loginusers.vdf: no account");
    let users = |id: &str, recent: &str| format!("\"users\"\n{{\n\t\"{id}\"\n\t{{\n\t\t\"AccountName\"\t\t\"x\"\n\t\t\"MostRecent\"\t\t\"{recent}\"\n\t}}\n}}\n");
    let put = |text: String| {
        fs::create_dir_all(root.join("config")).unwrap();
        fs::write(root.join(r"config\loginusers.vdf"), text).unwrap();
    };
    put(users("76561197960278073", "1"));
    assert_eq!(uni_core::launcher::account(&f.env, &root), Some(12345), "steamid64 minus 76561197960265728");
    for bad in [users("76561197960278073", "0"), users("76561197960265728", "1"), users("76561197960265727", "1"), users("76561202255233024", "1"), users("not a number", "1")] {
        put(bad);
        assert_eq!(uni_core::launcher::account(&f.env, &root), None);
    }
    // with an account the userdata of that account is offered; with none, nothing is offered and both accounts' folders are left alone
    put(users("76561197960278073", "1"));
    let p = op_after_removal(&f, STEAM_GAME, GAME_ID).plan.unwrap();
    assert!(candidate(&p, &root.join(r"userdata\12345\4242")).is_some() && candidate(&p, &root.join(r"userdata\777\4242")).is_none());
    let f = steam();
    registry::set_dword(&registry::open(&f.env.steam, KEY_ALL_ACCESS).unwrap(), "ActiveUser", 0).unwrap();
    let p = op_after_removal(&f, STEAM_GAME, GAME_ID).plan.unwrap();
    assert!(paths_of(&p).iter().all(|x| !x.to_string_lossy().contains("userdata")), "no account: no userdata candidate");
}

#[test]
fn places_are_blocked_while_steam_still_lists_the_game() {
    let f = steam();
    let lib2 = sandbox::steam_lib2(&f.env).join("steamapps");
    let p = ops::preview(&f.env, GAME_ID).unwrap();
    let c = candidate(&p, &lib2.join(r"shadercache\4242")).unwrap();
    assert!(c.blocks.iter().any(|b| b.code == BlockCode::AppStillInstalled && b.detail.contains("Steam library")), "{:?}", c.blocks);
    assert_eq!(c.tier, Tier::Blocked);
}

#[test]
fn apply_and_restore_work_outside_every_zone() {
    let f = steam();
    let (root, lib2) = (sandbox::steam_root(&f.env), sandbox::steam_lib2(&f.env).join("steamapps"));
    let op = op_after_removal(&f, STEAM_GAME, GAME_ID);
    let plan = op.plan.unwrap();
    let wanted = [lib2.join(r"shadercache\4242"), root.join(r"userdata\12345\4242"), sandbox::steam_icon(&f.env, STEAM_GAME), lib2.join(r"workshop\appworkshop_4242.acf")];
    let ids: Vec<String> = wanted.iter().map(|w| candidate(&plan, w).unwrap_or_else(|| panic!("{}", w.display())).id.clone()).collect();
    let done = ops::apply(&f.env, &op.id, &ids).unwrap();
    for (w, i) in wanted.iter().zip(&done.items) {
        assert_eq!(i.status, ItemStatus::Removed, "{}: {:?}", w.display(), i.detail);
        assert!(!w.exists(), "{}", w.display());
    }
    // the control game's identical places were never touched
    assert!(root.join(r"userdata\12345\4343\remote\save.dat").exists() && root.join(r"steamapps\shadercache\4343").exists());
    let back = ops::restore(&f.env, &op.id).unwrap();
    for (w, i) in wanted.iter().zip(&back.items) {
        assert_eq!(i.restore, Some(RestoreStatus::Restored), "{}: {:?}", w.display(), i.restore_detail);
        assert!(w.exists(), "{} came back", w.display());
    }
    assert!(root.join(r"userdata\12345\4242\remote\save.dat").is_file());
}

#[test]
fn a_tampered_place_is_blocked_at_apply() {
    // only exact places lose the zone block: another game's folder in the same library, and another account's userdata, stay blocked
    let f = steam();
    let root = sandbox::steam_root(&f.env);
    let op = op_after_removal(&f, STEAM_GAME, GAME_ID);
    let mut stored = ops::load(&f.env, &op.id).unwrap();
    let plan = stored.plan.as_mut().unwrap();
    let template = candidate(plan, &root.join(r"userdata\12345\4242")).unwrap().clone();
    for (n, path) in [root.join(r"userdata\777\4242"), root.join(r"steamapps\shadercache\4343"), root.join(r"userdata\12345\4343")].into_iter().enumerate() {
        let md = fs::symlink_metadata(&path).unwrap();
        assert!(md.is_dir());
        let mut c = template.clone();
        c.target = Target::Path { path: path.clone(), kind: PathKind::Dir };
        c.id = format!("path:tampered{n}");
        // the identity the scan would have recorded, so only the rules can refuse it
        c.ident = uni_core::scan::evaluate(&uni_core::scan::Ctx { env: &f.env, app: &stored.app, launch: Some(&stored.launch), install_dir: None, ref_dir: None, anchors: &Default::default(), data_volume: uni_core::scan::data_volume(&f.env), msi: None, theirs: Default::default() }, Group::Data, &c.target).ident;
        plan.candidates.push(c);
    }
    ops::save(&f.env, &stored).unwrap();
    let ids: Vec<String> = (0..3).map(|n| format!("path:tampered{n}")).collect();
    let done = ops::apply(&f.env, &op.id, &ids).unwrap();
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Blocked), "{:?}", done.items.iter().map(|i| (&i.status, &i.detail)).collect::<Vec<_>>());
    assert!(root.join(r"userdata\777\4242").exists() && root.join(r"steamapps\shadercache\4343").exists());
}

#[test]
fn a_library_inside_documents_keeps_its_protected_blocks() {
    let f = steam();
    let root = sandbox::steam_root(&f.env);
    let lib = sandbox::documents(&f.env).join("SteamLib");
    let steamapps = lib.join("steamapps");
    let put = |p: PathBuf, text: &str| {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    // the game now lives in a library inside the sandbox's Documents; the old library no longer holds it
    fs::remove_file(acf(&f.env, STEAM_GAME)).unwrap();
    put(steamapps.join("appmanifest_4242.acf"), "\"AppState\"\n{\n\t\"appid\"\t\t\"4242\"\n\t\"installdir\"\t\t\"Sandbox Game\"\n}\n");
    put(steamapps.join(r"common\Sandbox Game\game.exe"), "x");
    put(steamapps.join(r"shadercache\4242\cache.bin"), "x");
    let esc = |p: &Path| p.display().to_string().replace('\\', "\\\\");
    put(root.join(r"steamapps\libraryfolders.vdf"), &format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n", esc(&root), esc(&lib)));
    let op = ops::begin(&f.env, GAME_ID, false).unwrap();
    assert_eq!(op.launch.launcher.as_ref().unwrap().library, steamapps);
    fs::remove_file(steamapps.join("appmanifest_4242.acf")).unwrap();
    empty_key(&f, STEAM_GAME);
    let p = ops::scan_leftovers(&f.env, &op.id).unwrap().plan.unwrap();
    assert!(matches!(&p.install_dir_status, DirStatus::Rejected { reason } if reason.contains("protected")), "{:?}", p.install_dir_status);
    let c = candidate(&p, &steamapps.join(r"shadercache\4242")).expect("offered, but blocked");
    let codes: Vec<BlockCode> = c.blocks.iter().map(|b| b.code).collect();
    assert_eq!(codes, [BlockCode::ProtectedPath], "only the zone block is lifted: {:?}", c.blocks);
    assert_eq!(c.tier, Tier::Blocked);
}
