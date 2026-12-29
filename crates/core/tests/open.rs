#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! The Explorer menu (roadmap 3g, docs/explorer-menu.md): the verb keys on the fixture sandbox (never the real HKCU) and the hand-off over a pipe, in this
//! process, with a fresh pipe name per test. Every wait is bounded and timed with a margin; the process's own integrity level is used, never assumed medium.
mod common;
use common::Fixture;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use uni_core::env::Env;
use uni_core::model::RegPath;
use uni_core::open::*;
use uni_core::{helper, paths, registry};
use winreg::enums::{KEY_ALL_ACCESS, KEY_READ};

// ---------- the verb keys ----------

const DLL: &[u8] = b"fixture only, never loaded";

fn exe(f: &Fixture) -> PathBuf {
    let p = f.root.join(r"pf\Uniinstaller\uniinstaller.exe");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, b"MZ").unwrap();
    std::fs::write(p.with_file_name(MENU_DLL), DLL).unwrap();
    p
}

fn verb(env: &Env, class: &str) -> RegPath {
    env.menu.classes.child(class).child("shell").child(VERB_KEY)
}

fn handler(env: &Env, class: &str) -> RegPath {
    env.menu.classes.child(class).child("shellex").child("ContextMenuHandlers").child(VERB_KEY)
}

fn server(env: &Env) -> RegPath {
    env.menu.classes.child("CLSID").child(MENU_CLSID).child("InprocServer32")
}

fn text(p: &RegPath, name: &str) -> Option<String> {
    let k = registry::open(p, KEY_READ).ok()?;
    let value = k.get_raw_value(name).ok()?;
    assert!(matches!(value.vtype, winreg::enums::RegType::REG_SZ));
    registry::raw_text(&value)
}

fn marker(env: &Env) -> Option<u32> {
    registry::read_dword(&registry::open(&env.menu.marker, KEY_READ).ok()?, MARKER)
}

/// A marker beside the exe: both directions are refused and nothing is written (docs/portable.md; "off" would delete the installed copy's keys).
#[test]
fn a_portable_copy_never_touches_the_menu() {
    let f = Fixture::new();
    let e = exe(&f);
    menu_set(&f.env, &e, true, DLL).unwrap();
    let before = registry::capture(&env_root(&f)).unwrap();
    std::fs::write(e.parent().unwrap().join(uni_core::portable::MARKER), b"").unwrap();
    assert!(!menu_install_ready(&e, DLL));
    for on in [true, false] {
        assert_eq!(menu_set(&f.env, &e, on, DLL).unwrap_err().0, MENU_PORTABLE, "on={on}");
    }
    assert_eq!(registry::capture(&env_root(&f)).unwrap(), before, "nothing was written");
    assert_eq!(marker(&f.env), None, "not even the off marker");
}

#[test]
fn on_writes_the_exact_keys_and_off_removes_them() {
    let f = Fixture::new();
    let e = exe(&f);
    assert!(menu_install_ready(&e, DLL));
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Off, "nothing written yet");
    assert_eq!(marker(&f.env), None);
    assert_eq!(menu_set(&f.env, &e, true, DLL).unwrap(), MenuState::On);
    assert_eq!(STATIC_PROGID, "lnkfile");
    assert_eq!(HANDLER_PROGIDS, ["exefile", "Directory"]);
    assert_eq!(MENU_DLL, "UninstallerMenu.dll");
    assert_eq!(MENU_CLSID, "{b45f0d37-76ef-40ca-8cc8-d800e79d48e4}");
    {
        let p = verb(&f.env, STATIC_PROGID);
        assert_eq!(text(&p, ""), Some(VERB_TEXT.to_string()));
        assert_eq!(text(&p, "Icon"), Some(format!("\"{}\",0", e.display())));
        assert_eq!(text(&p, "MultiSelectModel"), Some("Single".to_string()));
        assert_eq!(text(&p.child("command"), ""), Some(format!("\"{}\" --open-path \"%1\"", e.display())));
    }
    for class in HANDLER_PROGIDS {
        assert!(!registry::exists(&verb(&f.env, class)));
        assert_eq!(text(&handler(&f.env, class), "").as_deref(), Some(MENU_CLSID));
    }
    assert!(!registry::exists(&handler(&f.env, STATIC_PROGID)));
    assert_eq!(text(&server(&f.env), ""), Some(e.with_file_name(MENU_DLL).display().to_string()));
    assert_eq!(text(&server(&f.env), "ThreadingModel").as_deref(), Some("Apartment"));
    assert_eq!(PROGIDS, ["exefile", "lnkfile", "Directory"], "the key set of the lab probe S0");
    let first = registry::capture(&env_root(&f)).unwrap();
    assert_eq!(menu_set(&f.env, &e, true, DLL).unwrap(), MenuState::On);
    assert_eq!(registry::capture(&env_root(&f)).unwrap(), first, "on twice is the same");
    assert_eq!(marker(&f.env), None, "on leaves no marker");
    // off: the keys go, the marker says 0, the parents stay
    assert_eq!(menu_set(&f.env, &e, false, DLL).unwrap(), MenuState::Off);
    for class in PROGIDS {
        assert!(!registry::exists(&verb(&f.env, class)), "{class}");
        assert!(!registry::exists(&handler(&f.env, class)), "{class}");
    }
    assert!(!registry::exists(&server(&f.env)));
    assert!(!registry::exists(&f.env.menu.classes.child("CLSID").child(MENU_CLSID)));
    assert!(registry::exists(&f.env.menu.classes.child(STATIC_PROGID).child("shell")));
    for class in HANDLER_PROGIDS {
        assert!(registry::exists(&f.env.menu.classes.child(class).child("shellex").child("ContextMenuHandlers")));
    }
    assert!(registry::exists(&f.env.menu.classes.child("CLSID")));
    assert_eq!(marker(&f.env), Some(0));
    assert_eq!(menu_set(&f.env, &e, false, DLL).unwrap(), MenuState::Off, "off twice");
    assert_eq!(marker(&f.env), Some(0));
    // on clears the marker
    assert_eq!(menu_set(&f.env, &e, true, DLL).unwrap(), MenuState::On);
    assert_eq!(marker(&f.env), None);
    assert!(registry::exists(&f.env.menu.marker), "only the value goes, Tauri's key stays");
}

fn env_root(f: &Fixture) -> RegPath {
    RegPath::new(uni_core::model::Hive::Hkcu, uni_core::model::View::V64, format!(r"Software\uniinstaller-tests\{}", f.tag))
}

#[test]
fn another_program_file_or_shape_or_a_missing_key_is_other_and_on_repairs_it() {
    let f = Fixture::new();
    let e = exe(&f);
    let other = f.second_dir().join("uniinstaller.exe");
    std::fs::write(&other, b"MZ").unwrap();
    std::fs::write(other.with_file_name(MENU_DLL), DLL).unwrap();
    menu_set(&f.env, &e, true, DLL).unwrap();
    assert_eq!(menu_state(&f.env, &other, DLL), MenuState::Other, "keys that run another file");
    assert_eq!(menu_set(&f.env, &other, true, DLL).unwrap(), MenuState::On, "on again points them here");
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other);
    menu_set(&f.env, &e, true, DLL).unwrap();
    // a wrong shape: no quotes, a changed argument, a trailing word
    for bad in [format!("{} --open-path \"%1\"", e.display()), format!("\"{}\" --open-path %1", e.display()), format!("\"{}\" --open-path \"%1\" --x", e.display()), format!("\"{}\" --OPEN-PATH \"%1\"", e.display()), "\"\" --open-path \"%1\"".to_string()] {
        let c = registry::create(&verb(&f.env, "lnkfile").child("command"), KEY_ALL_ACCESS).unwrap();
        registry::set_string(&c, "", &bad, false).unwrap();
        assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other, "{bad}");
    }
    assert_eq!(menu_set(&f.env, &e, true, DLL).unwrap(), MenuState::On, "repaired");
    // one key gone
    registry::delete_key(&handler(&f.env, "Directory")).unwrap();
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other);
    assert_eq!(menu_set(&f.env, &e, true, DLL).unwrap(), MenuState::On);
}

#[test]
fn a_missing_or_changed_single_selection_rule_needs_repair() {
    let f = Fixture::new();
    let e = exe(&f);
    menu_set(&f.env, &e, true, DLL).unwrap();
    {
        let class = STATIC_PROGID;
        let p = verb(&f.env, class);
        let key = registry::open(&p, KEY_ALL_ACCESS).unwrap();
        for rule in [None, Some("Document"), Some("Player")] {
            match rule {
                None => key.delete_value("MultiSelectModel").unwrap(),
                Some(value) => registry::set_string(&key, "MultiSelectModel", value, false).unwrap(),
            }
            assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other, "{class} {rule:?}");
            assert_eq!(menu_set(&f.env, &e, true, DLL).unwrap(), MenuState::On);
            assert_eq!(text(&p, "MultiSelectModel").as_deref(), Some("Single"));
        }
    }
}

#[test]
fn a_disabled_or_corrupt_marker_cannot_report_a_working_menu() {
    let f = Fixture::new();
    let e = exe(&f);
    menu_set(&f.env, &e, true, DLL).unwrap();
    let key = registry::create(&f.env.menu.marker, KEY_ALL_ACCESS).unwrap();
    registry::set_dword(&key, MARKER, 1).unwrap();
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::On);
    registry::set_dword(&key, MARKER, 0).unwrap();
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other);
    registry::set_string(&key, MARKER, "1", false).unwrap();
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other);
    assert_eq!(menu_set(&f.env, &e, true, DLL).unwrap(), MenuState::On);
    assert_eq!(key.get_raw_value(MARKER).unwrap_err().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn the_entire_embedded_image_must_match_including_its_last_partial_chunk() {
    let f = Fixture::new();
    let e = exe(&f);
    let dll = e.with_file_name(MENU_DLL);
    let expected = vec![0x5a; 32_769];
    std::fs::write(&dll, &expected).unwrap();
    assert_eq!(menu_set(&f.env, &e, true, &expected).unwrap(), MenuState::On);
    let mut changed = expected.clone();
    *changed.last_mut().unwrap() ^= 1;
    std::fs::write(&dll, &changed).unwrap();
    assert_eq!(menu_state(&f.env, &e, &expected), MenuState::Other);
    assert_eq!(menu_set(&f.env, &e, true, &expected).unwrap_err().0, MENU_DLL_UNTRUSTED);
}

#[test]
fn old_verbs_migrate_or_disappear_without_touching_neighbors() {
    let f = Fixture::new();
    let e = exe(&f);
    let classes = &f.env.menu.classes;
    let clsid = classes.child("CLSID").child(MENU_CLSID);
    let foreign = [
        classes.child("exefile").child("shell").child("Other"),
        classes.child("Directory").child("shellex").child("ContextMenuHandlers").child("Other"),
        classes.child("CLSID").child("{11111111-2222-3333-4444-555555555555}").child("InprocServer32"),
        clsid.child("Neighbor"),
        f.env.menu.marker.clone(),
    ];
    for key in &foreign {
        registry::set_string(&registry::create(key, KEY_ALL_ACCESS).unwrap(), "Keep", "unrelated", false).unwrap();
    }
    for on in [true, false] {
        for class in PROGIDS {
            let path = verb(&f.env, class);
            registry::set_string(&registry::create(&path, KEY_ALL_ACCESS).unwrap(), "MultiSelectModel", "Single", false).unwrap();
            registry::set_string(&registry::create(&path.child("command"), KEY_ALL_ACCESS).unwrap(), "", &command(&e), false).unwrap();
        }
        assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other);
        assert_eq!(menu_set(&f.env, &e, on, DLL).unwrap(), if on { MenuState::On } else { MenuState::Off });
        for class in HANDLER_PROGIDS {
            assert!(!registry::exists(&verb(&f.env, class)));
            assert!(registry::exists(&classes.child(class).child("shell")));
            assert_eq!(registry::exists(&handler(&f.env, class)), on);
        }
        assert_eq!(registry::exists(&server(&f.env)), on);
        assert_eq!(registry::exists(&verb(&f.env, STATIC_PROGID)), on);
        for key in &foreign {
            assert_eq!(text(key, "Keep").as_deref(), Some("unrelated"));
        }
    }
}

#[test]
fn repairs_missing_wrong_or_expandable_handler_values_and_orphans() {
    let f = Fixture::new();
    let e = exe(&f);
    let dll = e.with_file_name(MENU_DLL).display().to_string();
    let inproc = server(&f.env);
    registry::create(&inproc, KEY_ALL_ACCESS).unwrap();
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other, "orphan registration");
    menu_set(&f.env, &e, true, DLL).unwrap();
    for (p, name, wrong) in [
        (handler(&f.env, "exefile"), "", "{00000000-0000-0000-0000-000000000000}"),
        (handler(&f.env, "Directory"), "", ""),
        (inproc.clone(), "", &format!("\"{dll}\"")),
        (inproc.clone(), "ThreadingModel", "Both"),
    ] {
        let expected = text(&p, name).unwrap();
        for bad in [None, Some((wrong, false)), Some((expected.as_str(), true))] {
            let key = registry::open(&p, KEY_ALL_ACCESS).unwrap();
            match bad {
                None => key.delete_value(name).unwrap(),
                Some((value, expand)) => registry::set_string(&key, name, value, expand).unwrap(),
            }
            assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other, "{name} {bad:?}");
            assert_eq!(menu_set(&f.env, &e, true, DLL).unwrap(), MenuState::On);
            assert_eq!(text(&p, name), Some(expected.clone()));
        }
    }
}

#[test]
fn missing_replaced_or_busy_handler_cannot_be_enabled_but_can_be_removed() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    let e = exe(&f);
    let dll = e.with_file_name(MENU_DLL);
    menu_set(&f.env, &e, false, DLL).unwrap();
    let before = registry::capture(&env_root(&f)).unwrap();
    let refused = || {
        assert!(!menu_install_ready(&e, DLL));
        assert_eq!(menu_set(&f.env, &e, true, DLL).unwrap_err().0, MENU_DLL_UNTRUSTED);
        assert_eq!(registry::capture(&env_root(&f)).unwrap(), before);
        assert_eq!(marker(&f.env), Some(0));
    };
    assert!(!menu_install_ready(&e, b""));
    assert!(menu_set(&f.env, &e, true, b"").is_err());
    std::fs::remove_file(&dll).unwrap();
    refused();
    std::fs::create_dir(&dll).unwrap();
    refused();
    std::fs::remove_dir(&dll).unwrap();
    for bad in [b"".as_slice(), &DLL[..DLL.len() - 1], &[DLL, b"!"].concat(), &vec![0; DLL.len()]] {
        std::fs::write(&dll, bad).unwrap();
        refused();
    }
    std::fs::write(&dll, DLL).unwrap();
    let held = std::fs::File::options().read(true).share_mode(0).open(&dll).unwrap();
    refused();
    drop(held);
    let alias = f.root.join("unrelated.bin");
    std::fs::hard_link(&dll, &alias).unwrap();
    refused();
    std::fs::remove_file(alias).unwrap();
    assert_eq!(menu_set(&f.env, &e, true, DLL).unwrap(), MenuState::On);
    std::fs::write(&dll, b"invalid").unwrap();
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other);
    std::fs::remove_file(dll).unwrap();
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Other);
    assert_eq!(menu_set(&f.env, &e, false, DLL).unwrap(), MenuState::Off);
    assert_eq!(marker(&f.env), Some(0));
}

#[test]
fn the_module_must_be_private_to_the_installing_account() {
    let f = Fixture::new();
    let dir = f.root.join("shared");
    let sid = uni_core::elevation::user_sid().unwrap();
    // Only the disposable fixture is shared. No DLL is loaded.
    uni_core::store::create_secured(&dir, &format!("D:P(A;OICI;FA;;;{sid})(A;OICI;FW;;;BU)")).unwrap();
    let e = dir.join("uniinstaller.exe");
    std::fs::write(&e, b"MZ").unwrap();
    std::fs::write(dir.join(MENU_DLL), DLL).unwrap();
    assert!(!menu_install_ready(&e, DLL));
    assert!(menu_set(&f.env, &e, true, DLL).is_err());
    // Moving on the same volume preserves the file ACL. A private folder alone cannot make either file trustworthy.
    let installed = exe(&f);
    for name in [MENU_DLL, "uniinstaller.exe"] {
        let local = installed.with_file_name(name);
        let source = dir.join(name);
        assert!(menu_install_ready(&installed, DLL));
        std::fs::rename(&source, &local).unwrap();
        assert!(!menu_install_ready(&installed, DLL), "{name}");
        assert_eq!(menu_set(&f.env, &installed, true, DLL).unwrap_err().0, MENU_DLL_UNTRUSTED);
        std::fs::rename(&local, &source).unwrap();
        std::fs::copy(&source, &local).unwrap();
    }
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Off);
}

#[test]
fn unreadable_registration_is_not_off_and_a_denied_marker_must_not_be_ignored() {
    fn restrict(key: &winreg::RegKey, deny: bool) {
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
        use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
        use windows::Win32::System::Registry::{HKEY, RegSetKeySecurity};
        let sid = uni_core::elevation::user_sid().unwrap();
        let mask = if deny { format!("(D;;0x3;;;{sid})") } else { String::new() };
        let sddl: Vec<u16> = format!("D:P{mask}(A;;KA;;;{sid})").encode_utf16().chain(Some(0)).collect();
        let mut psd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the terminated string and fixture key live through both calls. Free the descriptor once.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(windows::core::PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut psd, None).unwrap();
            let r = RegSetKeySecurity(HKEY(key.raw_handle() as *mut _), DACL_SECURITY_INFORMATION, psd);
            let _ = LocalFree(Some(HLOCAL(psd.0)));
            assert_eq!(r.0, 0);
        }
    }
    let f = Fixture::new();
    let e = exe(&f);
    let server = registry::create(&server(&f.env), KEY_ALL_ACCESS).unwrap();
    restrict(&server, true);
    let status = menu_state(&f.env, &e, DLL);
    let enabled = menu_set(&f.env, &e, true, DLL);
    restrict(&server, false);
    assert_eq!(status, MenuState::Other);
    assert!(enabled.is_err());
    drop(server);
    menu_set(&f.env, &e, false, DLL).unwrap();
    let key = registry::open(&f.env.menu.marker, KEY_ALL_ACCESS).unwrap();
    restrict(&key, true);
    let enabled = menu_set(&f.env, &e, true, DLL);
    restrict(&key, false);
    assert!(enabled.is_err());
    assert_eq!(marker(&f.env), Some(0));
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::Off);
}

#[test]
fn the_same_file_through_a_junction_is_still_on() {
    let f = Fixture::new();
    let e = exe(&f);
    menu_set(&f.env, &e, true, DLL).unwrap();
    let link = f.root.join("alias");
    paths::make_junction(&link, e.parent().unwrap()).unwrap();
    let via = link.join("uniinstaller.exe");
    assert!(via.exists());
    assert_eq!(menu_state(&f.env, &via, DLL), MenuState::On, "a junction spelling of the same file");
    assert!(!menu_install_ready(&via, DLL), "never publish a redirectable alias during installation");
    // A previous registration can retain the junction's spelling. Both entries must name the same directory.
    let p = verb(&f.env, STATIC_PROGID);
    registry::set_string(&registry::open(&p.child("command"), KEY_ALL_ACCESS).unwrap(), "", &command(&via), false).unwrap();
    registry::set_string(&registry::open(&p, KEY_ALL_ACCESS).unwrap(), "Icon", &format!("\"{}\",0", via.display()), false).unwrap();
    registry::set_string(&registry::open(&server(&f.env), KEY_ALL_ACCESS).unwrap(), "", &via.with_file_name(MENU_DLL).to_string_lossy(), false).unwrap();
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::On);
    menu_set(&f.env, &via, true, DLL).unwrap();
    assert_eq!(menu_state(&f.env, &e, DLL), MenuState::On);
}

#[test]
fn bad_program_paths_and_the_debug_guard() {
    let f = Fixture::new();
    for bad in [PathBuf::from("C:\\a\\b\\x\"y.exe"), PathBuf::from(r"relative\uniinstaller.exe"), PathBuf::from(r"\\srv\share\u.exe")] {
        assert!(!menu_install_ready(&bad, DLL));
        assert!(menu_set(&f.env, &bad, true, DLL).is_err(), "{}", bad.display());
    }
    assert_eq!(menu_state(&f.env, &exe(&f), DLL), MenuState::Off, "a refusal wrote nothing");
    // a debug build refuses any Env that is not a sandbox, before it writes (this Env still points at the fixture's keys, so a broken guard would be harmless)
    #[cfg(debug_assertions)]
    {
        let real = Env { sandbox: false, ..f.env.clone() };
        assert!(menu_set(&real, &exe(&f), true, DLL).is_err());
        assert!(menu_set(&real, &exe(&f), false, DLL).is_err());
        assert_eq!(menu_state(&f.env, &exe(&f), DLL), MenuState::Off);
        assert_eq!(marker(&f.env), None);
    }
}

// ---------- the hand-off ----------

static N: AtomicU32 = AtomicU32::new(0);

fn name() -> String {
    format!("uniinstaller-open-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst))
}

fn serve(pipe: &str) -> Receiver<PathBuf> {
    let (tx, rx) = channel();
    start_server(pipe, Peer::own().unwrap(), move |p| {
        let _ = tx.send(p);
    })
    .unwrap();
    rx
}

/// A client that is not `hand_off`: the instance may still be finishing the last exchange (busy, 231), so it retries within a bound.
fn raw(pipe: &str) -> std::fs::File {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match helper::open_pipe(pipe) {
            Err(e) if e.raw_os_error() == Some(231) && Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
            r => return r.unwrap(),
        }
    }
}

fn hand(pipe: &str, path: &str) -> bool {
    hand_off(pipe, &Peer::own().unwrap(), OsStr::new(path), Duration::from_secs(6))
}

#[test]
fn a_path_arrives_exactly() {
    let pipe = name();
    let rx = serve(&pipe);
    for p in [r"C:\x\a.exe".to_string(), "C:\\\u{416}\u{443}k\\\u{444}\u{430}\u{439}\u{43b}.exe".to_string(), "C:\\emoji-\u{1F600}\\b.exe".to_string(), format!("C:\\{}\\y.exe", "d".repeat(300))] {
        assert!(hand(&pipe, &p));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), PathBuf::from(&p));
    }
}

#[test]
fn no_server_is_false_at_once() {
    let t = Instant::now();
    assert!(!hand(&name(), r"C:\x.exe"));
    assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
    assert!(!hand_off(&name(), &Peer::own().unwrap(), OsStr::new(""), Duration::from_secs(1)), "an empty path is never sent");
}

#[test]
fn the_reply_is_read_by_every_client() {
    let pipe = name();
    let rx = serve(&pipe);
    for i in 0..50 {
        assert!(hand(&pipe, &format!(r"C:\run\{i}.exe")), "run {i}");
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), PathBuf::from(format!(r"C:\run\{i}.exe")));
    }
}

#[test]
fn a_client_that_leaves_at_once_or_stays_silent_or_sends_garbage_does_not_block_the_next() {
    let pipe = name();
    let rx = serve(&pipe);
    // connects and closes at once
    drop(raw(&pipe));
    assert!(hand(&pipe, r"C:\after\close.exe"));
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), PathBuf::from(r"C:\after\close.exe"));
    // a bad frame: a zero length, an odd body, a NUL unit, a huge header
    use std::io::Write;
    for bad in [vec![0u8, 0, 0, 0], [3u32.to_le_bytes().to_vec(), vec![0x61, 0, 0x62]].concat(), [4u32.to_le_bytes().to_vec(), vec![0x61, 0, 0, 0]].concat(), u32::MAX.to_le_bytes().to_vec()] {
        let mut c = raw(&pipe);
        c.write_all(&bad).unwrap();
        drop(c);
        assert!(hand(&pipe, r"C:\after\bad.exe"));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), PathBuf::from(r"C:\after\bad.exe"), "nothing came out of the bad frame");
    }
    // a silent client holds the instance: the watchdog cuts it after EXCHANGE and the next client is served
    let silent = raw(&pipe);
    let t = Instant::now();
    assert!(hand_off(&pipe, &Peer::own().unwrap(), OsStr::new(r"C:\after\silent.exe"), Duration::from_secs(8)));
    let took = t.elapsed();
    assert!(took < EXCHANGE + Duration::from_secs(3), "{took:?}");
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), PathBuf::from(r"C:\after\silent.exe"));
    drop(silent);
}

#[test]
fn a_second_server_of_the_same_name_fails() {
    let pipe = name();
    let _rx = serve(&pipe);
    assert!(start_server(&pipe, Peer::own().unwrap(), |_| {}).is_err());
}

#[test]
fn both_ends_refuse_a_stranger() {
    let me = Peer::own().unwrap();
    // the server does not accept a client it takes for another account: the path never arrives and the client sees no reply
    let pipe = name();
    let (tx, rx) = channel();
    start_server(&pipe, Peer { sid: "S-1-5-21-1-2-3-9999".into(), ..me.clone() }, move |p| {
        let _ = tx.send(p);
    })
    .unwrap();
    assert!(!hand(&pipe, r"C:\x.exe"));
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    // the client does not hand a path to a server it takes for another program, level, session or account
    let pipe = name();
    let rx = serve(&pipe);
    for other in [Peer { exe: PathBuf::from(r"D:\portable\uniinstaller.exe"), ..me.clone() }, Peer { integrity: me.integrity + 4096, ..me.clone() }, Peer { session: me.session + 1, ..me.clone() }, Peer { sid: "S-1-5-21-0".into(), ..me.clone() }] {
        assert!(!hand_off(&pipe, &other, OsStr::new(r"C:\x.exe"), Duration::from_secs(2)));
    }
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "no byte was sent to a server that failed the check");
    assert!(hand(&pipe, r"C:\x.exe"), "and the right client is still served");
}
