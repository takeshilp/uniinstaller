mod common;
use common::Fixture;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uni_core::model::*;
use uni_core::native::*;
use uni_core::registry;
use winreg::enums::*;

fn cmd() -> PathBuf {
    PathBuf::from(std::env::var("SystemRoot").unwrap()).join(r"System32\cmd.exe")
}

fn launch(args: &str) -> Launch {
    Launch { raw: format!("cmd {args}"), exe: cmd(), args: args.to_string(), argv: vec![], msi_product: None, package_full_name: None, launcher: None, ..Default::default() }
}

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

#[test]
fn waits_for_child_after_root_exits() {
    let f = Fixture::new();
    let key = RegPath::new(Hive::Hkcu, View::V64, format!(r"Software\uniinstaller-tests\{}\NativeTest", f.tag));
    registry::create(&key, KEY_ALL_ACCESS).unwrap();
    let bat = f.second_dir().join("child.bat");
    std::fs::write(&bat, format!("@echo off\r\nping -n 3 127.0.0.1 >nul\r\nreg delete \"HKCU\\{}\" /f\r\n", key.path)).unwrap();
    let t = Instant::now();
    let run = run_uninstaller(&launch(&format!("/c start \"\" /b cmd /c \"{}\"", bat.display())), &opts());
    assert_eq!(run.launch_error, None);
    assert!(t.elapsed() >= Duration::from_millis(1800), "returned after {:?}", t.elapsed());
    assert!(run.processes.len() >= 2, "{:?}", run.processes);
    assert!(!registry::exists(&key), "the child finished its work before we returned");
    assert!(!run.timed_out && !run.stopped_by_user);
}

#[test]
fn exit_code_and_reboot() {
    let run = run_uninstaller(&launch("/c exit 3010"), &opts());
    assert_eq!(run.exit_code, Some(3010));
    assert!(run.reboot_required);
    let run = run_uninstaller(&launch("/c exit 0"), &opts());
    assert_eq!(run.exit_code, Some(0));
    assert!(!run.reboot_required);
    assert!(run.ended_ms >= run.started_ms);
}

#[test]
fn timeout_does_not_kill() {
    let o = RunOptions { timeout: Duration::from_secs(1), ..opts() };
    let t = Instant::now();
    let run = run_uninstaller(&launch("/c ping -n 4 127.0.0.1 >nul"), &o);
    assert!(run.timed_out);
    assert!(t.elapsed() < Duration::from_millis(2500));
    assert!(run.processes.iter().any(alive), "the uninstaller was not killed");
    std::thread::sleep(Duration::from_secs(4)); // let it finish so nothing outlives the test
}

#[test]
fn stop_flag_returns_without_killing() {
    let seen = Arc::new(AtomicUsize::new(0));
    let s2 = seen.clone();
    let o = RunOptions { on_poll: Some(Box::new(move |p| { s2.fetch_max(p.len(), Ordering::SeqCst); })), ..opts() };
    let stop = o.stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
    });
    let t = Instant::now();
    let run = run_uninstaller(&launch("/c ping -n 4 127.0.0.1 >nul"), &o);
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    assert!(run.stopped_by_user);
    assert!(!run.timed_out);
    assert!(seen.load(Ordering::SeqCst) >= 1, "on_poll saw a live process");
    assert!(run.processes.iter().any(alive), "the child is still alive");
    std::thread::sleep(Duration::from_secs(4));
}

#[test]
fn missing_exe_is_launch_error() {
    let l = Launch { raw: "x".into(), exe: PathBuf::from(r"C:\nonexistent dir\un.exe"), args: "/S".into(), argv: vec![], msi_product: None, package_full_name: None, launcher: None, ..Default::default() };
    let run = run_uninstaller(&l, &opts());
    assert!(run.launch_error.is_some());
    assert!(run.processes.is_empty());
    let _ = Mutex::new(());
}

#[test]
fn run_command_uses_the_given_parameters() {
    // the record (`launch`) says one thing, the resolved command another: the started program gets the resolved parameters
    let l = launch("/c exit 5");
    let run = run_command(&l, &l.exe, "/c exit 7", &opts());
    assert_eq!(run.exit_code, Some(7));
    assert!(!run.quiet, "the flag is set by `ops`, not here");
    assert_eq!(run_uninstaller(&l, &opts()).exit_code, Some(5));
}

fn own_mutex(name: &str) -> windows::Win32::Foundation::HANDLE {
    use windows::Win32::System::Threading::CreateMutexW;
    let n: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated name; the handle is closed by `drop_mutex`.
    unsafe { CreateMutexW(None, false, windows::core::PCWSTR(n.as_ptr())).unwrap() }
}

fn drop_mutex(h: windows::Win32::Foundation::HANDLE) {
    // SAFETY: the handle came from `own_mutex`.
    unsafe {
        let _ = windows::Win32::Foundation::CloseHandle(h);
    }
}

#[test]
fn the_installer_mutex_wait() {
    let name = format!("Local\\uni-test-msi-{}", std::process::id());
    let stop = std::sync::atomic::AtomicBool::new(false);
    let (max, poll) = (Duration::from_secs(5), Duration::from_millis(20));
    // absent: no delay
    let t = Instant::now();
    assert!(wait_mutex_free(&name, max, poll, &stop));
    assert!(t.elapsed() < Duration::from_millis(500));
    // held, then released after 400 ms: the wait ends when it is free
    let h = own_mutex(&name);
    let h2 = h.0 as usize;
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        drop_mutex(windows::Win32::Foundation::HANDLE(h2 as *mut _));
    });
    let t = Instant::now();
    assert!(wait_mutex_free(&name, max, poll, &stop));
    assert!(t.elapsed() >= Duration::from_millis(350) && t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
    releaser.join().unwrap();
    // held for good: the maximum ends the wait (false), and the stop flag ends it early (false)
    let h = own_mutex(&name);
    let t = Instant::now();
    assert!(!wait_mutex_free(&name, Duration::from_millis(300), poll, &stop));
    assert!(t.elapsed() >= Duration::from_millis(250));
    stop.store(true, Ordering::SeqCst);
    let t = Instant::now();
    assert!(!wait_mutex_free(&name, max, poll, &stop));
    assert!(t.elapsed() < Duration::from_secs(1));
    // the wait never creates the name: once the owner is gone it is free again
    drop_mutex(h);
    stop.store(false, Ordering::SeqCst);
    assert!(wait_mutex_free(&name, max, poll, &stop));
}

#[test]
fn images_inside_a_folder() {
    let f = Fixture::new();
    let exe = f.second_dir().join("Probe.exe");
    std::fs::copy(cmd().with_file_name("ping.exe"), &exe).unwrap();
    assert!(images_inside(f.second_dir()).is_empty());
    let null = std::process::Stdio::null;
    let mut c = std::process::Command::new(&exe).args(["-n", "20", "127.0.0.1"]).stdin(null()).stdout(null()).stderr(null()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(images_inside(f.second_dir()), ["Probe.exe"]);
    assert!(images_inside(&f.second_dir().join("sub")).is_empty(), "a folder beside it");
    let _ = c.kill();
    let _ = c.wait();
}
