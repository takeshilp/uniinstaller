#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! The finder (roadmap 3b, docs/window-pick.md): paths, shortcuts and processes mapped to listed programs, all on the fixture sandbox. Read only:
//! every test ends with the same snapshot it began with.
mod common;
use common::{Fixture, snapshot};
use std::fs;
use std::path::{Path, PathBuf};
use uni_core::finder::{self, Source};
use uni_core::model::*;
use uni_core::sandbox::*;
use uni_core::{registry, shortcuts};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";
const GAME_ID: &str = "HKCU64:Steam App 4242";
const CONTROL_ID: &str = "HKCU64:Steam App 4343";

fn own() -> (u32, PathBuf) {
    (std::process::id(), uni_core::paths::canonical(&std::env::current_exe().unwrap()).unwrap())
}

fn path(f: &Fixture, p: &Path) -> FinderAnswer {
    let o = own();
    finder::resolve(&f.env, (o.0, &o.1), Source::Path { path: p.to_path_buf() }).unwrap()
}

fn put(p: &Path, content: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn list_app(f: &Fixture, key: &str, name: &str, dir: Option<&Path>) {
    let k = f.env.uninstall_roots[0].child(key);
    registry::set_string(&registry::create(&k, KEY_ALL_ACCESS).unwrap(), "DisplayName", name, false).unwrap();
    if let Some(d) = dir {
        registry::set_string(&registry::create(&k, KEY_ALL_ACCESS).unwrap(), "InstallLocation", &d.to_string_lossy(), false).unwrap();
    }
}

fn program(a: FinderAnswer) -> (String, FinderHow) {
    match a {
        FinderAnswer::Program { app, how, .. } => (app.id, how),
        other => panic!("expected Program, got {other:?}"),
    }
}

/// A running child (a copy of `ping.exe` at `exe`, which pings for a few seconds) whose pid and image the finder can read.
struct Child(std::process::Child);

impl Child {
    fn start(exe: &Path) -> Child {
        put(exe, &[]);
        fs::copy(Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\PING.EXE"), exe).unwrap();
        let null = std::process::Stdio::null;
        Child(std::process::Command::new(exe).args(["-n", "30", "127.0.0.1"]).stdin(null()).stdout(null()).stderr(null()).spawn().unwrap())
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn process(f: &Fixture, pid: u32, aumid: Option<&str>) -> FinderAnswer {
    let o = own();
    finder::resolve(&f.env, (o.0, &o.1), Source::Process { pid, aumid: aumid.map(str::to_string), title: Some("A title".into()), via: FinderVia::Window }).unwrap()
}

#[test]
fn files_folders_and_shortcuts_map_to_the_program() {
    let f = Fixture::new();
    let notes = notes_dir(&f.env);
    put(&notes.join(r"bin\helper.exe"), b"MZ");
    let lnk = f.root.join("Notes link.lnk");
    shortcuts::create(&lnk, &notes.join("Sandbox Notes.exe")).unwrap();
    let so = f.root.join("so");
    put(&so.join("app.exe"), b"MZ");
    list_app(&f, "ShortcutOnly", "Shortcut Only", None);
    shortcuts::create(&start_menu(&f.env).join("Shortcut Only.lnk"), &so.join("app.exe")).unwrap();
    let before = snapshot(&f);
    assert_eq!(program(path(&f, &notes.join("Sandbox Notes.exe"))), (NOTES.into(), FinderHow::Folder), "the exe stands for its folder");
    assert_eq!(program(path(&f, &notes)), (NOTES.into(), FinderHow::Folder));
    assert_eq!(program(path(&f, &notes.join(r"bin\helper.exe"))), (NOTES.into(), FinderHow::Inside));
    // a shortcut resolves to its target, never `Resolve()`d
    assert_eq!(program(path(&f, &lnk)), (NOTES.into(), FinderHow::Folder));
    // a folder with a shortcut named after a program
    assert_eq!(program(path(&f, &so)), ("HKCU64:ShortcutOnly".into(), FinderHow::Shortcut));
    assert_eq!(snapshot(&f), before, "the finder is read only");
}

#[test]
fn an_unknown_program_is_unlisted_and_nothing_is_written() {
    let f = Fixture::new();
    let (pd, exe) = (portable_dir(&f.env), portable_dir(&f.env).join("portable.exe"));
    let before = snapshot(&f);
    match path(&f, &exe) {
        FinderAnswer::Unlisted { found, facts } => {
            assert_eq!(found.forced.folder.as_deref(), Some(pd.as_path()));
            assert_eq!(found.forced.picked, exe);
            assert_eq!((facts.via, facts.pid, facts.name.as_str()), (FinderVia::Drop, None, "portable.exe"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(snapshot(&f), before, "the finder is read only");
}

#[test]
fn several_programs_are_offered_by_name() {
    let f = Fixture::new();
    let twin = f.root.join("twin");
    put(&twin.join("a.dll"), b"x");
    list_app(&f, "TwinA", "Twin A", Some(&twin));
    list_app(&f, "TwinB", "Twin B", Some(&twin));
    let b = f.env.uninstall_roots[0].child("TwinB");
    registry::set_string(&registry::create(&b, KEY_ALL_ACCESS).unwrap(), "Publisher", "Twin House", false).unwrap();
    put(&twin.join(r"bin\app.exe"), b"MZ");
    let before = snapshot(&f);
    match path(&f, &twin) {
        FinderAnswer::Several { apps, .. } => {
            assert_eq!(apps.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["HKCU64:TwinA", "HKCU64:TwinB"]);
            assert_eq!(apps[0].publisher, None);
            assert_eq!(apps[1].publisher.as_deref(), Some("Twin House"));
            assert!(apps.iter().all(|a| a.how == FinderHow::Folder));
        }
        other => panic!("{other:?}"),
    }
    let FinderAnswer::Several { apps, .. } = path(&f, &twin.join(r"bin\app.exe")) else { panic!("nested tie was resolved") };
    assert_eq!(apps.len(), 2);
    assert!(apps.iter().all(|a| a.how == FinderHow::Inside));
    assert_eq!(snapshot(&f), before);
    // a refusal that names no program stays a refusal (rule 7)
    let group = f.root.join("vendor-group");
    put(&group.join(r"Grouped App\g.exe"), b"MZ");
    list_app(&f, "Grouped", "Grouped", Some(&group.join("Grouped App")));
    assert!(matches!(path(&f, &group), FinderAnswer::Refused { code: ForceRefusal::OtherPrograms, .. }));
}

#[test]
fn steam_games_are_matched_and_never_forced() {
    let f = Fixture::new();
    seed_steam(&f.env).unwrap();
    let (sr, l2) = (steam_root(&f.env), steam_lib2(&f.env));
    let unknowns = [sr.join(r"steamapps\common\Unknown\u.exe"), f.root.join(r"lib3\steamapps\common\Other\o.exe")];
    for u in &unknowns {
        put(u, b"MZ");
    }
    let url = |name: &str, text: &str| {
        let p = f.root.join(name);
        put(&p, text.as_bytes());
        p
    };
    let urls = [
        url("a.url", "[InternetShortcut]\r\nURL=steam://rungameid/4242\r\n"),
        url("b.url", "[InternetShortcut]\r\nURL=steam://rungameid/9999\r\n"),
        url("c.url", "[InternetShortcut]\r\nURL=https://example.org/\r\n"),
    ];
    let before = snapshot(&f);
    // listed: the control game (InstallLocation set) and the game of the second library (empty InstallLocation, the acf names the folder)
    assert_eq!(program(path(&f, &sr.join(r"steamapps\common\Sandbox Control Game\control.exe"))), (CONTROL_ID.into(), FinderHow::SteamGame));
    assert_eq!(program(path(&f, &l2.join(r"steamapps\common\Sandbox Game\game.exe"))), (GAME_ID.into(), FinderHow::SteamGame));
    assert_eq!(program(path(&f, &l2.join(r"steamapps\common\Sandbox Game\data"))), (GAME_ID.into(), FinderHow::SteamGame), "a folder inside the game");
    // an unlisted game (no key, no acf), in Steam's own library and in a library outside the Steam folder: Steam's to remove, never a forced removal
    for unknown in &unknowns {
        assert!(matches!(path(&f, unknown), FinderAnswer::SteamUnlisted { .. }), "{}", unknown.display());
    }
    // a folder dropped inside `common`, and `common` itself
    assert!(matches!(path(&f, &sr.join(r"steamapps\common\Unknown")), FinderAnswer::SteamUnlisted { .. }));
    assert!(matches!(path(&f, &sr.join(r"steamapps\common")), FinderAnswer::SteamUnlisted { .. }));
    // `.url` files: a listed game, an unlisted one, and something else
    assert_eq!(program(path(&f, &urls[0])), (GAME_ID.into(), FinderHow::SteamLink));
    assert!(matches!(path(&f, &urls[1]), FinderAnswer::SteamUnlisted { .. }));
    assert!(matches!(path(&f, &urls[2]), FinderAnswer::NotProgram { many: false, .. }));
    assert_eq!(snapshot(&f), before, "the finder is read only");
}

#[test]
fn packages_are_found_by_path_and_by_window() {
    let f = Fixture::new();
    seed_packages(&f.env).unwrap();
    let id = uni_core::msix::app_id(STORE_NOTES_FAMILY);
    // a path in the installed folder, or in the data folder
    assert_eq!(program(path(&f, &package_dir(&f.env, STORE_NOTES_FULL))), (id.clone(), FinderHow::Package));
    assert_eq!(program(path(&f, &package_data(&f.env, STORE_NOTES_FAMILY))), (id.clone(), FinderHow::Package));
    // a window of a process: the AUMID of the window names the family (a UWP frame), or says it is a package this user does not have
    let child = Child::start(&f.root.join(r"kids\ping.exe"));
    let pid = child.0.id();
    let aumid = format!("{STORE_NOTES_FAMILY}!App");
    assert_eq!(program(process(&f, pid, Some(&aumid))), (id.clone(), FinderHow::Package));
    match process(&f, pid, Some("Other.Vendor_8wekyb3d8bbwe!App")) {
        FinderAnswer::SystemPackage { family, .. } => assert_eq!(family, "Other.Vendor_8wekyb3d8bbwe"),
        other => panic!("{other:?}"),
    }
    // a desktop program's AUMID is no package: the path rules decide (the image is in the sandbox but unlisted)
    assert!(matches!(process(&f, pid, Some("Vendor.DesktopApp")), FinderAnswer::Unlisted { .. }));
}

#[test]
fn a_sparse_package_gives_way_to_the_program_that_owns_the_files() {
    let f = Fixture::new();
    seed_packages(&f.env).unwrap();
    let child = Child::start(&notes_dir(&f.env).join("np.exe"));
    let sparse = format!("{}!App", uni_core::msix::family_of(SPARSE_FULL).unwrap());
    // the identity is the sparse package's, the image lies in its external folder, which Sandbox Notes owns
    assert_eq!(program(process(&f, child.0.id(), Some(&sparse))), (NOTES.into(), FinderHow::Inside));
    // an image outside the external folder keeps the package card
    let other = Child::start(&f.root.join(r"kids\ping.exe"));
    assert_eq!(program(process(&f, other.0.id(), Some(&sparse))).1, FinderHow::Package);
}

#[test]
fn shell_surfaces_cannot_turn_a_title_or_a_package_id_into_a_target() {
    let f = Fixture::new();
    let child = Child::start(&notes_dir(&f.env).join("np.exe"));
    let before = snapshot(&f);
    let o = own();
    let aumid = format!("{}!App", uni_core::msix::family_of(SPARSE_FULL).unwrap());
    for (class, via) in [
        ("Shell_TrayWnd", FinderVia::Taskbar),
        ("Shell_SecondaryTrayWnd", FinderVia::Taskbar),
        ("TrayNotifyWnd", FinderVia::Tray),
        ("NotifyIconOverflowWindow", FinderVia::Tray),
        ("TopLevelWindowForOverflowXamlIsland", FinderVia::Tray),
        ("Progman", FinderVia::Shell),
        ("WorkerW", FinderVia::Shell),
        ("CabinetWClass", FinderVia::Shell),
    ] {
        assert_eq!(finder::surface(class, FinderVia::Window), via);
        let src = Source::Process { pid: child.0.id(), aumid: Some(aumid.clone()), title: Some("Sandbox Notes".into()), via };
        assert!(matches!(finder::resolve(&f.env, (o.0, &o.1), src).unwrap(), FinderAnswer::Windows { facts } if facts.via == via));
    }
    assert_eq!(finder::surface("Shell_TrayWnd", FinderVia::Tray), FinderVia::Tray);
    assert_eq!(finder::surface("ApplicationFrameWindow", FinderVia::List), FinderVia::List);
    assert_eq!(finder::surface("Windows.UI.Core.CoreWindow", FinderVia::Window), FinderVia::Window);
    assert_eq!(program(process(&f, child.0.id(), None)).0, NOTES);
    assert_eq!(snapshot(&f), before);
}

#[test]
fn a_process_maps_through_its_image() {
    let f = Fixture::new();
    let child = Child::start(&notes_dir(&f.env).join("np.exe"));
    let before = snapshot(&f);
    let a = process(&f, child.0.id(), None);
    match &a {
        FinderAnswer::Program { app, how, facts, .. } => {
            assert_eq!((app.id.as_str(), *how), (NOTES, FinderHow::Inside));
            assert_eq!((facts.pid, facts.name.as_str(), facts.title.as_deref(), facts.no_handle, facts.web_app), (Some(child.0.id()), "np.exe", Some("A title"), false, false));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(snapshot(&f), before);
    // our own process, and a pid that does not exist
    let me = std::process::id();
    assert!(matches!(process(&f, me, None), FinderAnswer::Own { .. }));
    assert!(matches!(process(&f, 0xFFFF_FFF0, None), FinderAnswer::Gone { .. }));
}

#[test]
fn places_that_are_never_a_program() {
    let f = Fixture::new();
    // the Windows folder, even though a sandbox refuses every real path
    let sys = Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\notepad.exe");
    assert!(matches!(path(&f, &sys), FinderAnswer::Windows { .. }));
    assert!(matches!(path(&f, &f.env.folders.windows_dir), FinderAnswer::Windows { .. }));
    // the sandbox's temp stand-in: usually a running installer
    let setup = f.root.join(r"temp\setup\s.exe");
    put(&setup, b"MZ");
    assert!(matches!(path(&f, &setup), FinderAnswer::Temporary { .. }));
    // outside the sandbox folder; not a local path; not a program
    let outside = f.second_dir().join("x.exe");
    put(&outside, b"MZ");
    assert!(matches!(path(&f, &outside), FinderAnswer::Refused { code: ForceRefusal::OutsideSandbox, .. }));
    assert!(matches!(path(&f, Path::new(r"\\server\share\x.exe")), FinderAnswer::Refused { code: ForceRefusal::BadPath, .. }));
    assert!(matches!(path(&f, Path::new(r"relative\x.exe")), FinderAnswer::Refused { code: ForceRefusal::BadPath, .. }));
    let txt = f.root.join("notes.txt");
    put(&txt, b"x");
    assert!(matches!(path(&f, &txt), FinderAnswer::NotProgram { many: false, .. }));
    assert!(matches!(path(&f, &f.root.join("missing.exe")), FinderAnswer::Gone { .. }));
    let alias = f.root.join("alias");
    uni_core::paths::make_junction(&alias, &suite_dir(&f.env)).unwrap();
    assert!(matches!(path(&f, &alias), FinderAnswer::Refused { code: ForceRefusal::BadPath, .. }));
    // several drops are not one program
    let o = own();
    let many = finder::from_paths(&f.env, (o.0, &o.1), &[txt.clone(), setup.clone()]).unwrap();
    assert!(matches!(many, FinderAnswer::NotProgram { many: true, .. }));
    assert!(matches!(finder::from_paths(&f.env, (o.0, &o.1), &[]).unwrap(), FinderAnswer::NotProgram { many: false, .. }));
    // our own exe
    assert!(matches!(path(&f, &o.1), FinderAnswer::Own { .. }));
}

/// A path from another process (the Explorer menu, roadmap 3g) may not be valid Unicode: NTFS allows an unpaired surrogate in a name. It is refused
/// before anything is read, and the answer must serialize (the facts carry no path).
#[test]
fn a_path_that_is_not_unicode_is_refused_and_serializes() {
    use std::os::windows::ffi::OsStringExt;
    let f = Fixture::new();
    let bad = PathBuf::from(std::ffi::OsString::from_wide(&[0x43, 0x3A, 0x5C, 0x61, 0xD800, 0x2E, 0x65, 0x78, 0x65]));
    assert!(bad.to_str().is_none());
    let a = path(&f, &bad);
    let FinderAnswer::Refused { code: ForceRefusal::BadPath, detail, facts } = &a else { panic!("{a:?}") };
    assert_eq!(detail, "not valid Unicode");
    assert!(facts.exe.is_none());
    serde_json::to_string(&a).expect("the refusal reaches the page");
    // odd values the menu can deliver: an unexpanded %1, a stray quote, an empty string
    for odd in ["%1", "C:\\\"", "", "C:\\x\\", "\\\\?\\C:\\none\\x.exe"] {
        let a = path(&f, Path::new(odd));
        assert!(matches!(a, FinderAnswer::Refused { .. } | FinderAnswer::Gone { .. }), "{odd}: {a:?}");
        serde_json::to_string(&a).unwrap();
    }
}
