#![allow(clippy::disallowed_methods)] // fixture files only
//! Exercise the real two-way peer check between copies of this test binary. No registry or desktop access.
use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use uni_core::open::{self, Peer, Route};

const ROLE: &str = "UNI_TEST_OPEN_ROLE";
const PIPE: &str = "UNI_TEST_OPEN_PIPE";

fn wait_for(mut condition: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(12);
    while !condition() {
        assert!(Instant::now() < end, "hand-off fixture timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn window(role: &str, pipe: String) {
    let peer = Peer::own().unwrap();
    let role = role.to_owned();
    fs::write(format!("{role}.started"), []).unwrap();
    wait_for(|| Path::new("go").exists());
    let target = (role != "normal").then(|| format!(r"C:\fixture\{role}.exe"));
    let sink = format!("{role}.received");
    let route = open::route(pipe, peer, target.as_deref().map(OsStr::new), move |path| {
        fs::write(&sink, path.to_str().unwrap()).unwrap();
    })
    .unwrap();
    fs::write(format!("{role}.route"), format!("{route:?}")).unwrap();
    if route != Route::HandedOff {
        wait_for(|| Path::new(&format!("{role}.close")).exists());
    }
}

struct Windows(Vec<Child>);
impl Drop for Windows {
    fn drop(&mut self) {
        for child in &mut self.0 {
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

#[test]
fn cold_opens_elect_one_window_and_a_second_window_takes_over() {
    if let (Ok(role), Ok(pipe)) = (std::env::var(ROLE), std::env::var(PIPE)) {
        assert!(matches!(role.as_str(), "left" | "right" | "normal"));
        assert!(pipe.starts_with("uniinstaller-handoff-fixture-"));
        window(&role, pipe);
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let pipe = format!("uniinstaller-handoff-fixture-{}", std::process::id());
    let start = |role: &str| {
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "cold_opens_elect_one_window_and_a_second_window_takes_over",
                "--nocapture",
            ])
            .env(ROLE, role)
            .env(PIPE, &pipe)
            .stdout(std::process::Stdio::null())
            .current_dir(dir.path())
            .spawn()
            .unwrap()
    };
    let mut windows = Windows(vec![]);
    let read = |file: &str| fs::read_to_string(dir.path().join(file)).unwrap_or_default();
    let signal = |file: &str| fs::write(dir.path().join(file), []).unwrap();
    for role in ["left", "right"] {
        windows.0.push(start(role));
    }
    wait_for(|| {
        ["left.started", "right.started"]
            .iter()
            .all(|f| dir.path().join(f).is_file())
    });
    signal("go");
    wait_for(|| !read("left.route").is_empty() && !read("right.route").is_empty());
    let (owner, loser) = match (read("left.route").as_str(), read("right.route").as_str()) {
        ("Serving", "HandedOff") => ("left", "right"),
        ("HandedOff", "Serving") => ("right", "left"),
        routes => panic!("unexpected cold starts: {routes:?}"),
    };
    assert_eq!(
        read(&format!("{owner}.received")),
        format!(r"C:\fixture\{loser}.exe")
    );
    assert!(!dir.path().join(format!("{loser}.received")).exists());
    windows.0.push(start("normal"));
    wait_for(|| read("normal.route") == "Standby");
    signal(&format!("{owner}.close"));
    for child in &mut windows.0[..2] {
        assert!(child.wait().unwrap().success());
    }
    let peer = Peer::own().unwrap();
    let target = r"C:\fixture\новое окно.exe";
    wait_for(|| open::hand_off(&pipe, &peer, OsStr::new(target), open::HAND_OFF_BOUND));
    assert_eq!(read("normal.received"), target);
    signal("normal.close");
    assert!(windows.0[2].wait().unwrap().success());
    assert!(!open::hand_off(
        &pipe,
        &peer,
        OsStr::new(target),
        open::HAND_OFF_BOUND
    ));
}
