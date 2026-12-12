//! Fake apps for tests, the CLI and the GUI demo: temp folders, a junction, .lnk files and keys under
//! `HKCU\Software\uniinstaller-tests\<tag>`. Nothing here touches the real system.
use crate::env::{Env, SANDBOX_MARKER, TEST_KEY_PREFIX, valid_tag};
use crate::model::RegPath;
use crate::paths::{canonical, is_local_abs, make_junction};
use crate::registry::{self, set_dword, set_string};
use crate::shortcuts;
use crate::sysobj;
use crate::{Error, Result};
use std::fs;
use std::path::{Path, PathBuf};
use winreg::RegValue;
use winreg::enums::*;

/// Two other users of the sandbox (docs/profiles.md): bob is signed in (his hive stand-in exists), carol is not.
pub const BOB_SID: &str = "S-1-5-21-1000-1000-1000-1101";
pub const CAROL_SID: &str = "S-1-5-21-1000-1000-1000-1102";
/// COM classes of Sandbox Notes' stand-in references (docs/references.md): a local server and a 32-bit in-process server whose DLL is not there.
pub const NOTES_CLSID: &str = "{5A4D1B2C-0000-4000-8000-00000000A001}";
/// The explicit application ID of the Sandbox Notes shortcuts.
pub const NOTES_AUMID: &str = "SandboxSoft.Notes";
pub const NOTES_SHELL_CLSID: &str = "{5A4D1B2C-0000-4000-8000-00000000A002}";

pub fn pf(env: &Env) -> PathBuf {
    env.folders.program_files[0].clone()
}
pub fn user_programs(env: &Env) -> PathBuf {
    env.folders.program_files[2].clone()
}
pub fn notes_dir(env: &Env) -> PathBuf {
    user_programs(env).join("Sandbox Notes")
}
/// "Sandbox Portable": a program no Uninstall entry knows (the forced-removal demo); see `seed`.
pub fn portable_dir(env: &Env) -> PathBuf {
    user_programs(env).join("Sandbox Portable")
}
pub fn suite_dir(env: &Env) -> PathBuf {
    pf(env).join("Sandbox Soft")
}
pub fn roaming(env: &Env) -> PathBuf {
    env.folders.app_data[0].clone()
}
pub fn documents(env: &Env) -> PathBuf {
    roaming(env).parent().and_then(Path::parent).expect("sandbox profile").join("Documents")
}
pub fn desktop(env: &Env) -> PathBuf {
    env.folders.desktops[0].clone()
}
pub fn start_menu(env: &Env) -> PathBuf {
    env.folders.start_menu[0].clone()
}
pub fn outside_dir(env: &Env) -> PathBuf {
    env.data_dir.parent().expect("sandbox root").join("outside")
}

fn write(p: &Path, content: &[u8]) -> Result<()> {
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    fs::write(p, content)?;
    Ok(())
}

struct Entry<'a> {
    key: &'a str,
    name: Option<&'a str>,
    version: &'a str,
    publisher: &'a str,
    location: Option<&'a Path>,
    icon: Option<&'a Path>,
    uninstall: Option<String>,
}

fn register(env: &Env, e: &Entry, both_views: bool) -> Result<()> {
    let roots = if both_views { &env.uninstall_roots[..2] } else { &env.uninstall_roots[..1] };
    for root in roots {
        let k = registry::create(&root.child(e.key), KEY_ALL_ACCESS)?;
        if let Some(n) = e.name {
            set_string(&k, "DisplayName", n, false)?;
        }
        set_string(&k, "DisplayVersion", e.version, false)?;
        set_string(&k, "Publisher", e.publisher, false)?;
        if let Some(l) = e.location {
            set_string(&k, "InstallLocation", &l.to_string_lossy(), false)?;
        }
        if let Some(i) = e.icon {
            set_string(&k, "DisplayIcon", &i.to_string_lossy(), false)?;
        }
        if let Some(u) = &e.uninstall {
            // REG_EXPAND_SZ with %SystemRoot%, which also exercises expansion.
            set_string(&k, "UninstallString", u, true)?;
        }
    }
    Ok(())
}

fn hkcu(env: &Env, name: &str) -> String {
    // The reg.exe path of a key under the sandbox's Uninstall roots.
    let r = &env.uninstall_roots[0];
    let base = r.path.rsplit_once('\\').map(|x| x.0).unwrap_or("");
    format!(r"HKCU\{base}\{name}")
}

pub fn seed(root: &Path, tag: &str) -> Result<Env> {
    if !valid_tag(tag) {
        return Err(Error("invalid sandbox tag".into()));
    }
    fs::create_dir_all(root)?;
    let root = canonical(root)?;
    write(&root.join(SANDBOX_MARKER), b"uniinstaller sandbox\n")?;
    let env = Env::sandbox(&root, tag);
    let sr = "%SystemRoot%\\System32\\cmd.exe";

    // 1. Sandbox Notes: both views, files, junction, shortcuts, autorun, App Paths, settings.
    let nd = notes_dir(&env);
    let exe = nd.join("Sandbox Notes.exe");
    write(&exe, b"MZ fake")?;
    write(&nd.join(r"resources\app.dat"), b"data")?;
    write(&nd.join("config.ini"), b"[x]\n")?;
    write(&nd.join(r"logs\today.log"), b"log")?;
    write(&nd.join(r"Saves\slot1.sav"), b"save")?;
    let outside = outside_dir(&env);
    write(&outside.join("keep.txt"), b"keep me")?;
    make_junction(&nd.join("link-out"), &outside)?;
    let un = format!(
        r#"{sr} /c del /q "{exe}" & reg delete "{a}" /f & reg delete "{b}" /f"#,
        exe = exe.display(),
        a = hkcu(&env, "Uninstall\\SandboxNotes"),
        b = hkcu(&env, "Uninstall32\\SandboxNotes"),
    );
    register(&env, &Entry { key: "SandboxNotes", name: Some("Sandbox Notes"), version: "1.2.3", publisher: "Sandbox Soft", location: Some(&nd), icon: Some(&exe), uninstall: Some(un) }, true)?;
    let lnk_dir = start_menu(&env).join("Sandbox Soft");
    fs::create_dir_all(&lnk_dir)?;
    shortcuts::create(&lnk_dir.join("Sandbox Notes.lnk"), &exe)?;
    fs::create_dir_all(desktop(&env))?;
    shortcuts::create(&desktop(&env).join("Sandbox Notes.lnk"), &exe)?;
    // its explicit application ID, as an installer writes it (docs/usage-traces.md, "By AUMID")
    for l in [lnk_dir.join("Sandbox Notes.lnk"), desktop(&env).join("Sandbox Notes.lnk")] {
        shortcuts::set_aumid(&l, NOTES_AUMID)?;
    }
    let run = registry::create(&env.run_roots[0], KEY_ALL_ACCESS)?;
    set_string(&run, "SandboxNotes", &format!("\"{}\" --tray", exe.display()), false)?;
    // Its Windows service and scheduled task: stand-ins under the sandbox keys (`sysobj`), so the flow can be walked and tested without
    // touching the real Service Control Manager or Task Scheduler.
    let svc = registry::create(&env.services.child("SandboxNotesSvc"), KEY_ALL_ACCESS)?;
    set_dword(&svc, "Type", 0x10)?;
    set_dword(&svc, "Start", 3)?;
    set_dword(&svc, "ErrorControl", 1)?;
    set_string(&svc, "ImagePath", &format!("\"{}\" --service", exe.display()), true)?;
    set_string(&svc, "ObjectName", "LocalSystem", false)?;
    set_string(&svc, "DisplayName", "Sandbox Notes Service", false)?;
    sysobj::sandbox_task(&env, r"\Sandbox Soft\Sandbox Notes Update", &[format!("\"{}\" --update", exe.display())], 0)?;
    let ap = registry::create(&env.app_paths_roots[0].child("Sandbox Notes.exe"), KEY_ALL_ACCESS)?;
    set_string(&ap, "", &exe.to_string_lossy(), false)?;
    let sw = registry::create(&env.software_roots[0].child("Sandbox Soft").child("Sandbox Notes"), KEY_ALL_ACCESS)?;
    set_string(&sw, "InstallDir", &nd.to_string_lossy(), false)?;
    write(&roaming(&env).join(r"Sandbox Soft\Sandbox Notes\settings.json"), b"{}")?;

    // 2. Sandbox Suite (parent of Shared Tool) with an unregistered foreign uninstaller dir.
    let sd = suite_dir(&env);
    write(&sd.join("suite.exe"), b"MZ fake")?;
    write(&sd.join(r"Portable Thing\unins000.exe"), b"")?;
    write(&sd.join(r"Portable Thing\data.bin"), b"bin")?;
    let un = format!(r#"{sr} /c del /q "{}" & reg delete "{}" /f"#, sd.join("suite.exe").display(), hkcu(&env, "Uninstall\\SandboxSuite"));
    register(&env, &Entry { key: "SandboxSuite", name: Some("Sandbox Suite"), version: "2.0", publisher: "Sandbox Soft", location: Some(&sd), icon: Some(&sd.join("suite.exe")), uninstall: Some(un) }, false)?;
    set_string(&run, "SandboxSuite", &format!("\"{}\"", sd.join("suite.exe").display()), false)?;

    // 3. Sandbox Shared Tool: the uninstaller leaves the key, so it stays "installed".
    let td = sd.join("Shared Tool");
    write(&td.join("tool.exe"), b"MZ fake")?;
    register(&env, &Entry { key: "SandboxSharedTool", name: Some("Sandbox Shared Tool"), version: "0.9", publisher: "Sandbox Soft", location: Some(&td), icon: Some(&td.join("tool.exe")), uninstall: Some(format!("{sr} /c exit 0")) }, false)?;

    // 4. Sandbox Orphan: a batch uninstaller that deletes the program and itself but leaves the key.
    let od = pf(&env).join("Orphan App");
    write(&od.join("orphan.exe"), b"MZ fake")?;
    write(&od.join("uninstall.bat"), b"@echo off\r\ndel /q \"%~dp0orphan.exe\"\r\n(goto) 2>nul & del \"%~f0\"\r\n")?;
    register(&env, &Entry { key: "SandboxOrphan", name: Some("Sandbox Orphan"), version: "3.1", publisher: "Orphan Inc.", location: Some(&od), icon: Some(&od.join("orphan.exe")), uninstall: Some(format!("\"{}\"", od.join("uninstall.bat").display())) }, false)?;

    // 5. Sandbox Broken: the uninstaller does not exist.
    register(&env, &Entry { key: "SandboxBroken", name: Some("Sandbox Broken"), version: "1.0", publisher: "Broken Ltd", location: None, icon: None, uninstall: Some(r"C:\nonexistent dir\un.exe /S".into()) }, false)?;

    // 6. Filter fixtures: system component, update (ParentKeyName), nameless.
    register(&env, &Entry { key: "SandboxSystemComponent", name: Some("Sandbox System Component"), version: "1", publisher: "x", location: None, icon: None, uninstall: None }, false)?;
    set_dword(&registry::create(&env.uninstall_roots[0].child("SandboxSystemComponent"), KEY_ALL_ACCESS)?, "SystemComponent", 1)?;
    register(&env, &Entry { key: "SandboxPatchKB1", name: Some("Sandbox Patch KB1"), version: "1", publisher: "x", location: None, icon: None, uninstall: None }, false)?;
    set_string(&registry::create(&env.uninstall_roots[0].child("SandboxPatchKB1"), KEY_ALL_ACCESS)?, "ParentKeyName", "Sandbox Notes", false)?;
    register(&env, &Entry { key: "SandboxNameless", name: None, version: "1", publisher: "x", location: None, icon: None, uninstall: None }, false)?;

    // 6b. Sandbox Portable: a program with no Uninstall entry (forced removal). Its folder holds an `unins000.cmd` that deletes the exe, and a
    // Start Menu link, a Run value, a settings folder and a vendorless key name it. None of them points into another seeded app.
    let pd = portable_dir(&env);
    let pexe = pd.join("portable.exe");
    write(&pexe, b"MZ fake")?;
    write(&pd.join(r"data\cache.bin"), b"cache")?;
    write(&pd.join("unins000.cmd"), format!("@echo off\r\ndel /q \"{}\"\r\n", pexe.display()).as_bytes())?;
    fs::create_dir_all(start_menu(&env))?;
    shortcuts::create(&start_menu(&env).join("Sandbox Portable.lnk"), &pexe)?;
    set_string(&run, "SandboxPortable", &format!("\"{}\"", pexe.display()), false)?;
    write(&roaming(&env).join(r"Sandbox Portable\settings.ini"), b"[x]\n")?;
    let psw = registry::create(&env.software_roots[0].child("Sandbox Portable"), KEY_ALL_ACCESS)?;
    set_string(&psw, "Path", &pd.to_string_lossy(), false)?;

    // 7. Sandbox Traced: a demo installer for install tracing. The values it overwrites exist before it runs; the two scripts in
    // `installers\` install and uninstall it. Nothing runs until the GUI or a test runs the setup script.
    let soft = &env.software_roots[0];
    set_string(&registry::create(&soft.child("Shared Soft").child("Common"), KEY_ALL_ACCESS)?, "Handler", r"C:\old\handler.exe", false)?;
    set_string(&registry::create(&soft.child("Other Soft").child("Updater"), KEY_ALL_ACCESS)?, "LastCheck", "old", false)?;
    set_string(&run, "SandboxTraced", r#""C:\old\traced-helper.exe""#, false)?;
    set_string(&registry::create(&env.app_paths_roots[0].child("shared-tool.exe"), KEY_ALL_ACCESS)?, "", r"C:\old\shared-tool.exe", false)?;
    write_traced_scripts(&env)?;

    // 8. Other users' profiles (report only, docs/profiles.md): bob (signed in) and carol (signed out) both have Sandbox Notes settings; only bob has
    // saves, a cache folder, a Software key and a Run value (carol's hive is not loaded, so none of that is visible for her).
    let users = env.folders.user_profiles.clone().expect("sandbox profiles folder");
    for (sid, name) in [(BOB_SID, "bob"), (CAROL_SID, "carol")] {
        write(&users.join(name).join(r"AppData\Roaming\Sandbox Soft\Sandbox Notes\settings.json"), b"{}")?;
        let k = registry::create(&env.profile_list.child(sid), KEY_ALL_ACCESS)?;
        set_string(&k, "ProfileImagePath", &users.join(name).to_string_lossy(), true)?;
    }
    let bob = users.join("bob");
    write(&bob.join(r"AppData\Roaming\Sandbox Soft\Sandbox Notes\Saves\slot1.sav"), b"save")?;
    write(&bob.join(r"AppData\Local\Sandbox Soft\Sandbox Notes\cache.bin"), b"cache")?;
    let hive = env.users.child(BOB_SID);
    let sw = registry::create(&hive.child(r"Software\Sandbox Soft\Sandbox Notes"), KEY_ALL_ACCESS)?;
    set_string(&sw, "InstallDir", &nd.to_string_lossy(), false)?;
    let run = registry::create(&hive.child(r"Software\Microsoft\Windows\CurrentVersion\Run"), KEY_ALL_ACCESS)?;
    set_string(&run, "SandboxNotes", &format!("\"{}\" --tray", exe.display()), false)?;

    // 9. References into Sandbox Notes' folder (report only, docs/references.md): firewall rules for the exe and for a file that is not there, a ProgID
    // and an Open With entry, a COM local server and a 32-bit in-process server whose DLL is not there, an event source; plus rules for Sandbox Suite
    // and for Shared Tool, whose folder lies inside the suite's (the suite's report must not list it).
    let fw = registry::create(&env.firewall_rules, KEY_ALL_ACCESS)?;
    let rule = |app: &Path, name: &str| format!("v2.31|Action=Allow|Active=TRUE|Dir=In|Protocol=6|App={}|Name={name}|", app.display());
    set_string(&fw, "{SANDBOX-NOTES-IN}", &rule(&exe, "Sandbox Notes"), false)?;
    set_string(&fw, "{SANDBOX-NOTES-OLD}", &rule(&nd.join(r"old\notes.exe"), "Sandbox Notes (old)"), false)?;
    set_string(&fw, "{SANDBOX-SUITE}", &rule(&sd.join("suite.exe"), "Sandbox Suite"), false)?;
    set_string(&fw, "{SANDBOX-TOOL}", &rule(&td.join("tool.exe"), "Sandbox Shared Tool"), false)?;
    let open_with = format!("\"{}\" \"%1\"", exe.display());
    for k in [r"SandboxNotes.note\shell\open\command", r"Applications\Sandbox Notes.exe\shell\open\command"] {
        set_string(&registry::create(&env.classes[0].child(k), KEY_ALL_ACCESS)?, "", &open_with, false)?;
    }
    // InfoTip keeps this ProgID on the shell-only path (tests/handlers.rs); whole ProgIDs are covered in tests/file_types.rs.
    set_string(&registry::create(&env.classes[0].child("SandboxNotes.note"), KEY_ALL_ACCESS)?, "InfoTip", "Sandbox Notes note", false)?;
    set_string(&registry::create(&env.clsid[0].child(NOTES_CLSID), KEY_ALL_ACCESS)?, "", "Sandbox Notes Document", false)?;
    set_string(&registry::create(&env.clsid[0].child(NOTES_CLSID).child("LocalServer32"), KEY_ALL_ACCESS)?, "", &format!("\"{}\" -Embedding", exe.display()), false)?;
    set_string(&registry::create(&env.clsid[1].child(NOTES_SHELL_CLSID).child("InprocServer32"), KEY_ALL_ACCESS)?, "", &nd.join("notes-shell.dll").to_string_lossy(), false)?;
    let src = registry::create(&env.event_log.child(r"Application\Sandbox Notes"), KEY_ALL_ACCESS)?;
    set_string(&src, "EventMessageFile", &format!(r"{};%SystemRoot%\System32\kernel32.dll", exe.display()), true)?;
    // The folders now exist, so the returned env protects them (`Folders::build` reads UserProfiles).
    Ok(Env::sandbox(&root, tag))
}

/// The fake Steam of `seed_steam` (docs/launchers.md): a root and a second library, both beside `data\`, so outside every zone of the sandbox
/// (as `D:\3Steam` is outside every zone of the real machine).
pub fn steam_root(env: &Env) -> PathBuf {
    env.data_dir.parent().expect("sandbox root").join("steamroot")
}
pub fn steam_lib2(env: &Env) -> PathBuf {
    env.data_dir.parent().expect("sandbox root").join("steamlib2")
}
/// The signed-in Steam account (`HKCU\...\ActiveProcess\ActiveUser`) and another account that has a `userdata` folder.
pub const STEAM_ACCOUNT: u32 = 12345;
pub const STEAM_OTHER_ACCOUNT: u32 = 777;
/// The game with its files in the second library and an empty InstallLocation, and the control game in the root library.
pub const STEAM_GAME: &str = "4242";
pub const STEAM_CONTROL: &str = "4343";
/// `<root>\steam\games\<40 hex>.ico` of a game, as Steam names the icons it registers.
pub fn steam_icon(env: &Env, id: &str) -> PathBuf {
    let hex: String = id.bytes().map(|b| format!("{b:02x}")).collect();
    steam_root(env).join(r"steam\games").join(format!("{hex:0>40}.ico"))
}
/// "Sandbox Game" (`STEAM_GAME`) and "Sandbox Control Game" (`STEAM_CONTROL`): not in `seed`, so the counts of what `seed` made do not move.
/// `steam.exe` is a fake file; a test that runs a launcher puts a copy of `cmd.exe` over it. Refuses a real environment.
pub fn seed_steam(env: &Env) -> Result<()> {
    if !env.sandbox {
        return Err(Error("the Steam stand-in exists only in a sandbox".into()));
    }
    let (sr, l2) = (steam_root(env), steam_lib2(env));
    write(&sr.join("steam.exe"), b"MZ fake steam")?;
    let esc = |p: &Path| p.display().to_string().replace('\\', "\\\\");
    let vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
        esc(&sr),
        esc(&l2)
    );
    write(&sr.join(r"steamapps\libraryfolders.vdf"), vdf.as_bytes())?;
    let acf = |id: &str, dir: &str| format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"installdir\"\t\t\"{dir}\"\n\t\"StateFlags\"\t\t\"4\"\n}}\n");
    // the game: library 2, InstallLocation empty (Steam leaves it empty for some games), its places and two accounts' userdata
    let lib = l2.join("steamapps");
    write(&lib.join(format!("appmanifest_{STEAM_GAME}.acf")), acf(STEAM_GAME, "Sandbox Game").as_bytes())?;
    write(&lib.join(r"common\Sandbox Game\game.exe"), b"MZ fake")?;
    write(&lib.join(r"common\Sandbox Game\data\level1.pak"), b"pak")?;
    write(&lib.join(format!(r"shadercache\{STEAM_GAME}\cache.bin")), b"cache")?;
    write(&lib.join(format!(r"workshop\content\{STEAM_GAME}\1\item.bin")), b"item")?;
    write(&lib.join(format!(r"workshop\appworkshop_{STEAM_GAME}.acf")), b"\"AppWorkshop\"\n{\n}\n")?;
    write(&steam_icon(env, STEAM_GAME), b"ico")?;
    // the control game: the root library, InstallLocation set
    let lib1 = sr.join("steamapps");
    write(&lib1.join(format!("appmanifest_{STEAM_CONTROL}.acf")), acf(STEAM_CONTROL, "Sandbox Control Game").as_bytes())?;
    let control_dir = lib1.join(r"common\Sandbox Control Game");
    write(&control_dir.join("control.exe"), b"MZ fake")?;
    write(&lib1.join(format!(r"shadercache\{STEAM_CONTROL}\cache.bin")), b"cache")?;
    write(&steam_icon(env, STEAM_CONTROL), b"ico")?;
    for (acct, id) in [(STEAM_ACCOUNT, STEAM_GAME), (STEAM_ACCOUNT, STEAM_CONTROL), (STEAM_OTHER_ACCOUNT, STEAM_GAME)] {
        write(&sr.join(format!(r"userdata\{acct}\{id}\remote\save.dat")), b"cloud save")?;
    }
    write(&documents(env).join(r"My Games\Sandbox Game\save.sav"), b"save")?;
    let steam_key = registry::create(&env.steam, KEY_ALL_ACCESS)?;
    set_dword(&steam_key, "ActiveUser", STEAM_ACCOUNT)?;
    let uninstall = |id: &str| format!("\"{}\" steam://uninstall/{id}", sr.join("steam.exe").display());
    register(env, &Entry { key: "Steam App 4242", name: Some("Sandbox Game"), version: "", publisher: "Sandbox Studio", location: None, icon: Some(&steam_icon(env, STEAM_GAME)), uninstall: Some(uninstall(STEAM_GAME)) }, false)?;
    register(env, &Entry { key: "Steam App 4343", name: Some("Sandbox Control Game"), version: "", publisher: "Sandbox Studio", location: Some(&control_dir), icon: Some(&steam_icon(env, STEAM_CONTROL)), uninstall: Some(uninstall(STEAM_CONTROL)) }, false)?;
    Ok(())
}

/// "Sandbox Quiet" (`seed_quiet`): a program with a `QuietUninstallString` of its own; its uninstaller is a script that records which of the two
/// commands ran.
pub fn quiet_dir(env: &Env) -> PathBuf {
    pf(env).join("Sandbox Quiet")
}

/// "Sandbox Quiet": `UninstallString` is `"<dir>\uninst.cmd"` and `QuietUninstallString` the same script with `/quiet`, so no installer type is
/// detected and the program's own quiet command is offered (docs/quiet.md, rule 6). The script writes `ran.marker` (`window` or `quiet`) and removes
/// its own entry. Not in `seed`, so the counts of what `seed` made do not move. Refuses a real environment.
pub fn seed_quiet(env: &Env) -> Result<()> {
    if !env.sandbox {
        return Err(Error("the quiet stand-in exists only in a sandbox".into()));
    }
    let qd = quiet_dir(env);
    write(&qd.join("quiet.exe"), b"MZ fake")?;
    let script = format!(
        "@echo off\r\nif /i \"%~1\"==\"/quiet\" (echo quiet> \"%~dp0ran.marker\") else (echo window> \"%~dp0ran.marker\")\r\nreg delete \"{}\" /f >nul\r\n",
        hkcu(env, "Uninstall\\SandboxQuiet")
    );
    let cmd = qd.join("uninst.cmd");
    write(&cmd, script.as_bytes())?;
    register(env, &Entry { key: "SandboxQuiet", name: Some("Sandbox Quiet"), version: "1.0", publisher: "Sandbox Soft", location: Some(&qd), icon: Some(&qd.join("quiet.exe")), uninstall: Some(format!("\"{}\"", cmd.display())) }, false)?;
    set_string(&registry::create(&env.uninstall_roots[0].child("SandboxQuiet"), KEY_ALL_ACCESS)?, "QuietUninstallString", &format!("\"{}\" /quiet", cmd.display()), false)?;
    Ok(())
}

/// The folder of the package-manager stand-ins (`seed_managers`): `scoop`, `scoop-global`, `choco` and `winget` under it (docs/package-managers.md).
pub fn managers_dir(env: &Env) -> PathBuf {
    // the same folder `manager::Inputs::sandbox` names
    env.managers.winget_stand_in.as_deref().and_then(|p| p.parent()).and_then(|p| p.parent()).map(Path::to_path_buf).expect("a sandbox Env")
}

/// Stand-ins for the package managers (roadmap 3i): a Scoop root with `scoop.ps1`, apps with and without a `current` junction, a global root, a
/// Chocolatey root with `choco.cmd` (a registry-mapped package, a portable one, a meta package) and a `winget.cmd`. The scripts do what the real tools do
/// to the folders and write `ran.txt` (the arguments and the variables they got) beside the root. Not in `seed`, so the counts of what `seed` made do
/// not move. Refuses a real environment.
pub fn seed_managers(env: &Env) -> Result<()> {
    if !env.sandbox {
        return Err(Error("the package manager stand-ins exist only in a sandbox".into()));
    }
    let m = managers_dir(env);
    let app = |root: &Path, name: &str, version: &str, with_current: bool| -> Result<()> {
        let d = root.join("apps").join(name);
        write(&d.join(version).join("manifest.json"), format!("{{\"version\": \"{version}\", \"description\": \"stand-in {name}\"}}").as_bytes())?;
        write(&d.join(version).join("install.json"), br#"{"bucket": "main", "architecture": "64bit"}"#)?;
        write(&d.join(version).join(format!("{name}.exe")), b"MZ fake")?;
        if with_current {
            make_junction(&d.join("current"), &d.join(version))?;
        }
        Ok(())
    };
    // Scoop
    let sc = m.join("scoop");
    let ps = "param([string]$Cmd, [string]$Name)\r\n\
$o = \"$Cmd $Name`r`nSCOOP=$env:SCOOP`r`nSCOOP_CACHE=$env:SCOOP_CACHE`r`nSCOOP_GLOBAL=$env:SCOOP_GLOBAL`r`nChocolateyInstall=$env:ChocolateyInstall\"\r\n\
Set-Content -LiteralPath (Join-Path $env:SCOOP 'ran.txt') -Value $o\r\n\
if ($Cmd -eq 'uninstall') { & cmd.exe /c rmdir /s /q (Join-Path (Join-Path $env:SCOOP 'apps') $Name); exit $LASTEXITCODE }\r\n\
exit 1\r\n";
    write(&sc.join(r"apps\scoop\0.5.0\bin\scoop.ps1"), ps.as_bytes())?;
    make_junction(&sc.join(r"apps\scoop\current"), &sc.join(r"apps\scoop\0.5.0"))?;
    app(&sc, "sandbox-git", "2.40.0", true)?;
    write(&sc.join(r"persist\sandbox-git\config.txt"), b"keep")?;
    write(&sc.join(r"cache\sandbox-git#2.40.0#abc.zip"), b"zip")?;
    app(&sc, "sandbox-nocurrent", "1.0", false)?;
    app(&m.join("scoop-global"), "sandbox-global", "3.0", true)?;
    // Chocolatey
    let ch = m.join("choco");
    let ck = hkcu(env, "Uninstall\\SandboxChoco");
    let cmd = format!(
        "@echo off\r\n(echo %*& echo ChocolateyInstall=%ChocolateyInstall%& echo SCOOP=%SCOOP%) > \"%~dp0ran.txt\"\r\n\
for %%a in (%*) do (\r\n  if /i not \"%%a\"==\"uninstall\" if /i not \"%%a\"==\"--yes\" if /i not \"%%a\"==\"--no-progress\" if /i not \"%%a\"==\"--no-color\" (\r\n    rmdir /s /q \"%~dp0lib\\%%a\" 2>nul\r\n    for /d %%d in (\"%~dp0.chocolatey\\%%a.*\") do rmdir /s /q \"%%d\"\r\n  )\r\n)\r\n\
reg delete \"{ck}\" /f >nul 2>nul\r\necho done\r\nexit /b 0\r\n"
    );
    write(&ch.join("choco.cmd"), cmd.as_bytes())?;
    let nuspec = |id: &str, deps: &[&str]| {
        let d: String = deps.iter().map(|x| format!("<dependency id=\"{x}\" version=\"1.0\" />")).collect();
        format!("<?xml version=\"1.0\"?>\r\n<package><metadata><id>{id}</id><version>1.0.0</version><title>{id}</title><authors>Sandbox Soft</authors><dependencies>{d}</dependencies></metadata></package>\r\n")
    };
    let lib = |id: &str, deps: &[&str], payload: bool| -> Result<()> {
        write(&ch.join("lib").join(id).join(format!("{id}.nuspec")), nuspec(id, deps).as_bytes())?;
        if payload {
            write(&ch.join("lib").join(id).join(r"tools\app.exe"), b"MZ fake")?;
        }
        Ok(())
    };
    lib("sandbox-choco", &[], true)?;
    write(
        &ch.join(r".chocolatey\sandbox-choco.1.0.0\.registry"),
        b"<?xml version=\"1.0\"?>\r\n<registrySnapshot><keys><key><KeyPath>HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\SandboxChoco</KeyPath></key></keys></registrySnapshot>\r\n",
    )?;
    lib("sandbox-portable", &[], true)?;
    write(&ch.join(r".chocolatey\sandbox-portable.1.0.0\.registry"), b"<?xml version=\"1.0\"?>\r\n<registrySnapshot><keys /></registrySnapshot>\r\n")?;
    lib("sandbox-meta", &["sandbox-choco"], false)?;
    write(&ch.join(r"lib\sandbox-meta\sandbox-meta.1.0.0.nupkg"), b"PK")?;
    let cd = ch.join("lib").join("sandbox-choco");
    register(env, &Entry { key: "SandboxChoco", name: Some("Sandbox Choco"), version: "1.0.0", publisher: "Sandbox Soft", location: Some(&cd), icon: None, uninstall: Some(format!("{} /c exit 0", "%SystemRoot%\\System32\\cmd.exe")) }, false)?;
    // winget: `list` prints the block of "Sandbox Notes" (installed version from `version.txt`, the upgrade to 1.3.0 while it is older); `upgrade` writes
    // `ran.txt`, then, unless a `fail.flag` or `nochange.flag` is there, sets the version in `version.txt` and in the program's Uninstall key.
    let key = hkcu(env, "Uninstall\\SandboxNotes");
    let wg = format!(
        "@echo off\r\nsetlocal\r\nset /p V=<\"%~dp0version.txt\"\r\n\
if /i \"%~1\"==\"list\" goto list\r\nif /i \"%~1\"==\"upgrade\" goto up\r\necho %* > \"%~dp0ran.txt\"\r\nexit /b 0\r\n\
:list\r\necho (1/1) Sandbox Notes [Sandbox.Notes]\r\necho Version: %V%\r\necho Local Identifier: ARP\\User\\X64\\SandboxNotes\r\n\
if not \"%V%\"==\"1.3.0\" (echo Available Upgrades:& echo   winget [1.3.0])\r\nexit /b 0\r\n\
:up\r\necho %* > \"%~dp0ran.txt\"\r\nif exist \"%~dp0fail.flag\" exit /b 1\r\nif exist \"%~dp0nochange.flag\" exit /b 0\r\n\
echo 1.3.0> \"%~dp0version.txt\"\r\nreg add \"{key}\" /v DisplayVersion /d 1.3.0 /f >nul\r\nexit /b 0\r\n"
    );
    write(&m.join(r"winget\winget.cmd"), wg.as_bytes())?;
    write(&m.join(r"winget\version.txt"), b"1.2.3\r\n")?;
    Ok(())
}

/// The folder of the "who references this file" stand-ins (`seed_who`).
pub fn suspect_dir(env: &Env) -> PathBuf {
    env.data_dir.parent().expect("sandbox root").join("suspect")
}

/// Stand-ins for the "who references this file" view (docs/who-references.md): `suspect\agent.exe` is named by a place of every source, and
/// `suspect\gone.dll` is named but never created. Separate from `seed` on purpose: tests that count what `seed` made (for example the tasks) must
/// not see these. Refuses a real environment.
pub fn seed_who(env: &Env) -> Result<()> {
    if !env.sandbox {
        return Err(Error("who stand-ins exist only in a sandbox".into()));
    }
    let dir = suspect_dir(env);
    let agent = dir.join("agent.exe");
    let gone = dir.join("gone.dll");
    write(&agent, b"MZ fake agent")?;
    let (a, g) = (agent.display().to_string(), gone.display().to_string());
    let sys = &env.folders.system_dir;
    let put = |key: &RegPath, name: &str, value: &str, expand: bool| -> Result<()> {
        set_string(&registry::create(key, KEY_ALL_ACCESS)?, name, value, expand)?;
        Ok(())
    };
    // autostart values
    put(&env.autoruns[0], "SandboxAgent", &format!("\"{a}\" /min"), false)?;
    put(&env.autoruns[1], "SandboxAgentOnce", &format!("cmd /c start \"\" {a}"), false)?;
    put(&env.autoruns[2], "1", &format!("rundll32.exe \"{g}\",Start"), false)?;
    // the user's Startup folder: a link with arguments and a script
    let startup = &env.folders.startup[0];
    fs::create_dir_all(startup)?;
    shortcuts::create_args(&startup.join("Agent.lnk"), &sys.join("cmd.exe"), &format!("/c \"{a}\""))?;
    write(&startup.join("agent.vbs"), format!("CreateObject(\"WScript.Shell\").Run \"\"\"{a}\"\"\", 0").as_bytes())?;
    // a disabled service that names the agent only in its failure command, and a DLL that is not there
    let svc = registry::create(&env.services.child("SandboxAgentSvc"), KEY_ALL_ACCESS)?;
    set_dword(&svc, "Type", 0x20)?;
    set_dword(&svc, "Start", 4)?;
    set_string(&svc, "ImagePath", r"%SystemRoot%\System32\svchost.exe -k netsvcs", true)?;
    set_string(&svc, "FailureCommand", &format!("\"{a}\" --recover"), false)?;
    put(&env.services.child("SandboxAgentSvc").child("Parameters"), "ServiceDll", &g, false)?;
    // a task whose command is a Base64 PowerShell command
    let cmd: Vec<u8> = format!("& '{a}' -quiet").encode_utf16().flat_map(u16::to_le_bytes).collect();
    let action = format!(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -enc {}", crate::who::encode_b64(&cmd));
    sysobj::sandbox_task(env, r"\Agent\Updater", &[action], 0)?;
    // Image File Execution Options: a debugger, a key named like the target, a silent-exit monitor
    put(&env.ifeo[0].child("notepad.exe"), "Debugger", &format!("\"{a}\""), false)?;
    put(&env.ifeo[0].child("agent.exe"), "Debugger", &sys.join("systray.exe").to_string_lossy(), false)?;
    put(&env.ifeo[1].child("calc.exe"), "MonitorProcess", &format!("\"{a}\" -m"), false)?;
    put(&env.winlogon[0], "Userinit", &format!(r"C:\Windows\system32\userinit.exe,{a},"), false)?;
    put(&env.winlogon[0], "Shell", "explorer.exe", false)?;
    let ai = registry::create(&env.appinit[0], KEY_ALL_ACCESS)?;
    set_string(&ai, "AppInit_DLLs", &g, false)?;
    set_dword(&ai, "LoadAppInit_DLLs", 0)?;
    put(&env.app_paths_roots[0].child("agentx.exe"), "", &a, false)?;
    // compatibility settings: value names are paths
    put(&env.app_compat[0], &a, "~ RUNASADMIN", false)?;
    let store = registry::create(&env.app_compat[1], KEY_ALL_ACCESS)?;
    store.set_raw_value(&a, &RegValue { bytes: std::borrow::Cow::Owned(vec![0; 4]), vtype: RegType::REG_BINARY })?;
    put(&env.firewall_rules, "{SANDBOX-AGENT}", &format!("v2.31|Action=Allow|Active=TRUE|Dir=In|Protocol=6|App={a}|Name=Sandbox Agent|"), false)?;
    // a WMI event consumer stand-in
    let w = registry::create(&env.wmi.as_ref().expect("sandbox WMI stand-in").child("SandboxAgentConsumer"), KEY_ALL_ACCESS)?;
    set_string(&w, "Namespace", r"ROOT\subscription", false)?;
    set_string(&w, "Class", "CommandLineEventConsumer", false)?;
    set_string(&w, "Name", "SandboxAgentConsumer", false)?;
    set_string(&w, "CommandLineTemplate", &format!("\"{a}\" /wmi"), false)?;
    Ok(())
}

/// Sets the creation and write time of `p` and everything inside it (links are not followed) to `days` days ago: the orphans report (docs/orphans.md)
/// leaves out folders changed within the last N days. Sandbox helper.
pub fn age_tree(p: &Path, days: u64) -> Result<()> {
    use std::fs::FileTimes;
    use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
    let then = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
    if fs::symlink_metadata(p)?.is_dir() {
        for e in fs::read_dir(p)?.flatten() {
            if !crate::paths::is_reparse(&e.path()).unwrap_or(true) {
                age_tree(&e.path(), days)?;
            }
        }
    }
    // FILE_FLAG_BACKUP_SEMANTICS (a directory can be opened) | FILE_FLAG_OPEN_REPARSE_POINT
    let f = fs::OpenOptions::new().write(true).custom_flags(0x0200_0000 | 0x0020_0000).open(p)?;
    f.set_times(FileTimes::new().set_modified(then).set_accessed(then).set_created(then))?;
    Ok(())
}

/// The sandbox's `Local\Programs`, Roaming, Local, LocalLow, ProgramData and Program Files (x86): the roots of the orphans report.
pub fn orphan_root(env: &Env, name: &str) -> PathBuf {
    env.folders.named[name].clone()
}

/// Stand-ins for the orphans report (docs/orphans.md): one folder per rule, aged 200 days unless it says otherwise. See `crates/core/tests/orphans.rs` for
/// what each must come out as. Separate from `seed`: tests that count what `seed` made must not see these. Refuses a real environment.
pub fn seed_orphans(env: &Env) -> Result<()> {
    if !env.sandbox {
        return Err(Error("orphan stand-ins exist only in a sandbox".into()));
    }
    let (pfd, x86, pd) = (pf(env), orphan_root(env, "ProgramFilesX86"), orphan_root(env, "ProgramData"));
    let (ro, lo, ll) = (roaming(env), orphan_root(env, "LocalAppData"), orphan_root(env, "LocalAppDataLow"));
    let lp = user_programs(env);
    let put = |key: &RegPath, name: &str, value: &str| -> Result<()> {
        set_string(&registry::create(key, KEY_ALL_ACCESS)?, name, value, false)?;
        Ok(())
    };
    let file = |dir: &Path, name: &str, body: &[u8]| write(&dir.join(name), body);
    // plain orphans of every shape
    file(&pfd.join("Plain Orphan"), "data.bin", b"data")?;
    file(&pfd.join("Portable Thing"), "thing.exe", b"MZ")?;
    file(&pfd.join("Portable Thing"), "readme.txt", b"hi")?;
    fs::create_dir_all(pfd.join("Empty Folder"))?;
    file(&x86.join("Old Tool"), "tool.bin", b"x")?;
    file(&pd.join("Shared Data"), "cache.bin", b"x")?;
    file(&ro.join("Stray Cache Folder"), "c.bin", b"x")?;
    file(&ro.join("=Formula"), "c.bin", b"x")?;
    file(&lo.join("Game Saves").join("Saved"), "slot1.sav", b"save")?;
    file(&ll.join("Game Studio"), "data.bin", b"x")?;
    file(&lp.join("Portable Local"), "x.dll", b"MZ")?;
    // referenced by a live place: every folder holds the exe its place names
    let names = ["Live Ref Run", "Service Ref", "Task Ref", "Link Ref", "Handler Ref", "Icon Ref", "Vendor Ref", "Env Ref", "Alias Ref"];
    for n in names {
        file(&pfd.join(n), "app.exe", b"MZ")?;
    }
    let exe = |n: &str| pfd.join(n).join("app.exe").to_string_lossy().into_owned();
    put(&env.autoruns[0], "Orph1", &format!("\"{}\" /x", exe("Live Ref Run")))?;
    let svc = registry::create(&env.services.child("OrphSvc"), KEY_ALL_ACCESS)?;
    set_dword(&svc, "Type", 0x10)?;
    set_dword(&svc, "Start", 3)?;
    set_string(&svc, "ImagePath", &format!("\"{}\" -svc", exe("Service Ref")), false)?;
    sysobj::sandbox_task(env, r"\Orph\T", &[format!("\"{}\"", exe("Task Ref"))], 0)?;
    let menu = env.folders.start_menu[0].join("Orph");
    fs::create_dir_all(&menu)?;
    shortcuts::create(&menu.join("Link Ref.lnk"), &pfd.join("Link Ref").join("app.exe"))?;
    let classes = &env.classes[0];
    put(&classes.child(r".orphx\shell\open\command"), "", &format!("\"{}\" \"%1\"", exe("Handler Ref")))?;
    put(&classes.child(r".orphy\DefaultIcon"), "", &format!("{},0", exe("Icon Ref")))?;
    put(&env.software_roots[0].child(r"OrphVendor\Thing"), "InstallDir", &pfd.join("Vendor Ref").to_string_lossy())?;
    put(&env.orphans.env_vars[0], "ORPH_HOME", &pfd.join("Env Ref").to_string_lossy())?;
    // a junction that is an alias of Roaming (`<profile>\Application Data`), used by one reference
    let alias = env.folders.profile.clone().expect("sandbox profile").join("Application Data");
    make_junction(&alias, &ro)?;
    file(&ro.join("Alias Ref"), "a.exe", b"MZ")?;
    put(&env.autoruns[0], "OrphAlias", &format!("\"{}\"", alias.join(r"Alias Ref\a.exe").display()))?;
    // a dead reference hides nothing
    file(&pfd.join("Dead Ref Run"), "x.bin", b"x")?;
    put(&env.autoruns[0], "Orph2", &format!("\"{}\"", pfd.join(r"Dead Ref Run\gone.exe").display()))?;
    // registered by an installer
    file(&pfd.join("Owned App"), "o.exe", b"MZ")?;
    register(env, &Entry { key: "OrphOwned", name: Some("Orphan Owned App"), version: "1.0", publisher: "Orph Soft", location: Some(&pfd.join("Owned App")), icon: None, uninstall: None }, false)?;
    file(&pfd.join("Suite").join("Inner"), "i.exe", b"MZ")?;
    file(&pfd.join("Suite"), "readme.txt", b"x")?;
    register(env, &Entry { key: "OrphInner", name: Some("Orphan Inner App"), version: "1.0", publisher: "Orph Soft", location: Some(&pfd.join("Suite").join("Inner")), icon: None, uninstall: None }, false)?;
    file(&pfd.join("Installed Only"), "u.bin", b"x")?;
    register(env, &Entry { key: "OrphNameless", name: None, version: "1", publisher: "", location: None, icon: None, uninstall: Some(format!("\"{}\"", pfd.join(r"Installed Only\unins000.exe").display())) }, false)?;
    let guid = "{3F2504E0-4F89-41D3-9A0C-0305E82C3301}";
    file(&pfd.join(guid), "g.bin", b"x")?;
    file(&pfd.join("{3F2504E0-4F89-41D3-9A0C-0305E82C3302}"), "g.bin", b"x")?;
    registry::create(&env.uninstall_roots[0].child(guid), KEY_ALL_ACCESS)?;
    // run records: an exe that still exists, a gone program (group A) and one that moved (group C with a note)
    let mui = |p: &Path| put(&env.mui_cache, &format!("{}.FriendlyAppName", p.display()), "x");
    file(&pfd.join("Ran Exists"), "prog.exe", b"MZ")?;
    file(&pfd.join("Ran Exists"), "other.bin", b"x")?;
    mui(&pfd.join(r"Ran Exists\prog.exe"))?;
    file(&ro.join("Gone App"), "settings.json", b"{}")?;
    mui(&lp.join(r"Gone App\gone.exe"))?;
    file(&ro.join("Moved App"), "settings.json", b"{}")?;
    mui(&lp.join(r"Moved App\zork.exe"))?;
    file(&pfd.join("Elsewhere"), "zork.exe", b"MZ")?;
    mui(&pfd.join(r"Elsewhere\zork.exe"))?;
    // a name that looks like an installed program
    file(&ro.join("Orphan Owned App Cache"), "c.bin", b"x")?;
    // known, protected, a link, a name that is not Unicode
    file(&pfd.join("Windows NT"), "x.bin", b"x")?;
    file(&pfd.join("Common Files"), "x.bin", b"x")?;
    let target = outside_dir(env).join("junction-target");
    fs::create_dir_all(&target)?;
    make_junction(&pfd.join("Junction Folder"), &target)?;
    {
        use std::os::windows::ffi::OsStringExt;
        let bad = std::ffi::OsString::from_wide(&[0x42, 0x61, 0x64, 0xD800]);
        fs::create_dir_all(lo.join(&bad))?;
        fs::write(lo.join(&bad).join("x.bin"), b"x")?;
    }
    // everything above is old; one folder is fresh
    for root in [&pfd, &x86, &pd, &ro, &lo, &ll, &lp] {
        for e in fs::read_dir(root)?.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let p = e.path();
            let seeded_here = !crate::paths::is_reparse(&p).unwrap_or(true) && crate::paths::look(&p) == crate::paths::Look::Dir && !n.starts_with("Sandbox") && n != "Microsoft" && n != "Programs";
            if seeded_here {
                age_tree(&p, 200)?;
            }
        }
    }
    file(&pfd.join("Fresh Folder"), "f.bin", b"x")?;
    Ok(())
}

/// The publisher id of the stand-in packages (13 characters of the real alphabet).
pub const PKG_PUB: &str = "sbxtest3d8bbw";
/// "Sandbox Store Notes": a Store-signed package with data, settings and a Software key (`seed_packages`).
pub const STORE_NOTES_FAMILY: &str = "Sandbox.StoreNotes_sbxtest3d8bbw";
pub const STORE_NOTES_FULL: &str = "Sandbox.StoreNotes_1.4.0.0_x64__sbxtest3d8bbw";
pub const RUNTIME_FULL: &str = "Sandbox.Runtime_2.0.0.0_x64__sbxtest3d8bbw";
pub const SYSTEM_FULL: &str = "Sandbox.SystemApp_10.0.0.1_x64__sbxtest3d8bbw";
pub const SPARSE_FULL: &str = "Sandbox.NotesIdentity_1.0.0.0_x64__sbxtest3d8bbw";

/// The stand-in key of one package (`Env.packages`).
pub fn package_key(env: &Env, full: &str) -> RegPath {
    env.packages.as_ref().expect("sandbox package stand-in").child(full)
}

/// `%LOCALAPPDATA%\Packages\<family>` of the sandbox.
pub fn package_data(env: &Env, family: &str) -> PathBuf {
    env.folders.packages_data.clone().expect("sandbox data folder").join(family)
}

/// The folder a stand-in package is "installed" in: `<pf>\WindowsApps\<full name>`.
pub fn package_dir(env: &Env, full: &str) -> PathBuf {
    pf(env).join("WindowsApps").join(full)
}

/// One stand-in package: the identity values from the full name plus `extra` (name, value) strings and `multi` lists.
pub fn put_package(env: &Env, full: &str, display: &str, signature: &str, extra: &[(&str, &str)], multi: &[(&str, &[&str])]) -> Result<()> {
    if !env.sandbox {
        return Err(Error("package stand-ins exist only in a sandbox".into()));
    }
    let f = crate::msix::parse_full_name(full).ok_or_else(|| Error("bad stand-in package name".into()))?;
    let k = registry::create(&package_key(env, full), KEY_ALL_ACCESS)?;
    let dir = package_dir(env, full);
    let strs: [(&str, String); 10] = [
        ("Family", f.family()),
        ("Name", f.name.to_string()),
        ("Publisher", "CN=Sandbox Store Vendor".into()),
        ("PublisherName", "Sandbox Store Vendor".into()),
        ("DisplayName", display.into()),
        ("Version", f.version.to_string()),
        ("Arch", f.arch.to_string()),
        ("Signature", signature.into()),
        ("InstalledPath", dir.to_string_lossy().to_string()),
        ("InstalledDate", "20261201".into()),
    ];
    for (n, v) in strs {
        set_string(&k, n, &v, false)?;
    }
    for (n, v) in extra {
        set_string(&k, n, v, false)?;
    }
    for (n, v) in multi {
        let items: Vec<String> = v.iter().map(|x| x.to_string()).collect();
        k.set_value(n, &items)?;
    }
    write(&dir.join("AppxManifest.xml"), b"<Package/>")?;
    Ok(())
}

/// A 1x1 PNG (a package logo stand-in).
const LOGO_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00,
    0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D,
    0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// Stand-ins for the package manager (docs/store-apps.md): "Sandbox Store Notes" (Store-signed, with a data folder, a settings folder and a
/// Software key), "Sandbox Runtime" (a framework), a system package and a sparse package whose external folder is Sandbox Notes' folder (so
/// `seed` must have run). On request only, like `seed_who`: tests that count what `seed` made never see them. Refuses a real environment.
pub fn seed_packages(env: &Env) -> Result<()> {
    if !env.sandbox || env.packages.is_none() {
        return Err(Error("package stand-ins exist only in a sandbox".into()));
    }
    let logo = package_dir(env, STORE_NOTES_FULL).join(r"Assets\StoreLogo.png");
    write(&logo, LOGO_PNG)?;
    put_package(
        env,
        STORE_NOTES_FULL,
        "Sandbox Store Notes",
        "store",
        &[("Logo", &logo.to_string_lossy()), ("MutablePath", &package_data(env, STORE_NOTES_FAMILY).join("LocalCache").to_string_lossy())],
        &[("AppIds", &["App"])],
    )?;
    // Its data folder, a settings folder named like the app and a vendor key.
    let data = package_data(env, STORE_NOTES_FAMILY);
    write(&data.join(r"LocalState\notes.txt"), b"my notes")?;
    write(&data.join(r"Settings\settings.dat"), b"s")?;
    write(&env.folders.app_data[1].join(r"Sandbox Store Notes\cache.dat"), b"cache")?;
    let sw = registry::create(&env.software_roots[0].child("Sandbox Store Vendor").child("Sandbox Store Notes"), KEY_ALL_ACCESS)?;
    set_string(&sw, "Theme", "dark", false)?;
    put_package(env, RUNTIME_FULL, "Sandbox Runtime", "store", &[], &[("Kinds", &["framework"])])?;
    put_package(env, SYSTEM_FULL, "Sandbox System App", "system", &[], &[("AppIds", &["App"])])?;
    put_package(env, SPARSE_FULL, "Sandbox Notes Identity", "developer", &[("ExternalPath", &notes_dir(env).to_string_lossy())], &[("AppIds", &["App"])])?;
    Ok(())
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Stand-ins for the provisioned list (docs/provisioned.md): `Env.provisioned` holds `Applications`, `InboxApplications` and `Deprovisioned`.
// ----------------------------------------------------------------------------------------------------------------------------------------

/// A provisioned-only bundle with an `ms-resource` name (its main package is x64, with another version than the bundle), and its main package.
pub const PROV_TOOLS_BUNDLE: &str = "Sandbox.ProvTools_2026.1005.1447.0_neutral_~_sbxtest3d8bbw";
pub const PROV_TOOLS_MAIN: &str = "Sandbox.ProvTools_19.2610.35011.0_x64__sbxtest3d8bbw";
pub const PROV_TOOLS_FAMILY: &str = "Sandbox.ProvTools_sbxtest3d8bbw";
/// A part of Windows: listed in `InboxApplications` too.
pub const PROV_INBOX_FULL: &str = "Sandbox.InboxApp_10.0.0.1_x64__sbxtest3d8bbw";
/// Microsoft Windows' publisher id: a part of Windows (`PKG_SYSTEM`).
pub const PROV_WINDOWS_FULL: &str = "Sandbox.WinFeature_1.0.0.0_x64__cw5n1h2txyewy";
pub const PROV_STORE_FULL: &str = "Microsoft.WindowsStore_22601.1401.2.0_x64__8wekyb3d8bbwe";
pub const PROV_WARN_FULL: &str = "Microsoft.ScreenSketch_2022.2601.1.0_x64__8wekyb3d8bbwe";
/// `PROV_NEEDS` has `PROV_LIB` as a dependency: `PROV_LIB` may not be deprovisioned.
pub const PROV_NEEDS_FULL: &str = "Sandbox.NeedsLib_1.0.0.0_x64__sbxtest3d8bbw";
pub const PROV_LIB_FULL: &str = "Sandbox.SharedLib_1.0.0.0_x64__sbxtest3d8bbw";
pub const PROV_TWIN_A: &str = "Sandbox.TwoVer_1.0.0.0_x64__sbxtest3d8bbw";
pub const PROV_TWIN_B: &str = "Sandbox.TwoVer_2.0.0.0_x64__sbxtest3d8bbw";
/// A plain package (not a bundle) that nobody but the stand-in knows: provisioned and installed for the current user.
pub const PROV_GONE_FAMILY: &str = "Sandbox.Gone_sbxtest3d8bbw";

/// The stand-in key of one provisioned entry (`Env.provisioned\Applications\<full>`).
pub fn provisioned_key(env: &Env, full: &str) -> RegPath {
    env.provisioned.child("Applications").child(full)
}

fn manifest_xml(full: &str, display: &str) -> String {
    let f = crate::msix::parse_full_name(full).expect("stand-in full name");
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Package><Identity Name=\"{}\" Version=\"{}\" ProcessorArchitecture=\"{}\" Publisher=\"CN=Sandbox Store Vendor\"/><Properties><DisplayName>{display}</DisplayName><PublisherDisplayName>Sandbox Store Vendor</PublisherDisplayName><Logo>Assets\\StoreLogo.png</Logo></Properties></Package>",
        f.name, f.version, f.arch
    )
}

/// One provisioned entry: a key under `Applications` with `Path` and `Regions`, its manifest in `<pf>\WindowsApps\<full>`, and `extra` (name, value) strings,
/// `dwords` (name, value) and `deps` (dependency full names, as subkeys). A bundle gets a bundle manifest whose main package is `main`.
pub fn put_provisioned(env: &Env, full: &str, display: &str, extra: &[(&str, &str)], dwords: &[(&str, u32)], deps: &[&str]) -> Result<PathBuf> {
    if !env.sandbox {
        return Err(Error("provisioned stand-ins exist only in a sandbox".into()));
    }
    let f = crate::msix::parse_full_name(full).ok_or_else(|| Error("bad stand-in package name".into()))?;
    let dir = package_dir(env, full);
    let manifest = if f.arch == "neutral" && f.resource == "~" {
        write(&dir.join(r"AppxMetadata\AppxBundleManifest.xml"), format!(
            "<?xml version=\"1.0\"?>\n<Bundle xmlns=\"http://schemas.microsoft.com/appx/2013/bundle\"><Identity Name=\"{}\" Publisher=\"CN=Sandbox Store Vendor\" Version=\"{}\"/><Packages><Package Type=\"resource\" Version=\"19.2610.35011.0\" Architecture=\"neutral\" ResourceId=\"de\"/><Package Type=\"application\" Version=\"19.2610.35011.0\" Architecture=\"x64\" FileName=\"main.msix\"/></Packages></Bundle>",
            f.name, f.version
        ).as_bytes())?;
        dir.join(r"AppxMetadata\AppxBundleManifest.xml")
    } else {
        write(&dir.join("AppxManifest.xml"), manifest_xml(full, display).as_bytes())?;
        dir.join("AppxManifest.xml")
    };
    let k = registry::create(&provisioned_key(env, full), KEY_ALL_ACCESS)?;
    set_string(&k, "Path", &manifest.to_string_lossy(), false)?;
    set_string(&k, "Regions", "all", false)?;
    for (n, v) in extra {
        if *n == "Users" {
            k.set_value(n, &v.split(';').map(str::to_string).collect::<Vec<String>>())?;
        } else {
            set_string(&k, n, v, false)?;
        }
    }
    for (n, v) in dwords {
        set_dword(&k, n, *v)?;
    }
    for d in deps {
        registry::create(&provisioned_key(env, full).child(d), KEY_ALL_ACCESS)?;
    }
    Ok(manifest)
}

/// The main package of `PROV_TOOLS_BUNDLE`: its own folder next to the bundle's, with an `ms-resource` display name that the sandbox cannot resolve.
fn put_prov_tools_main(env: &Env) -> Result<()> {
    let dir = package_dir(env, PROV_TOOLS_MAIN);
    write(&dir.join("AppxManifest.xml"), manifest_xml(PROV_TOOLS_MAIN, "ms-resource:AppName").as_bytes())?;
    write(&dir.join(r"Assets\StoreLogo.png"), LOGO_PNG)?;
    Ok(())
}

/// Stand-ins for the provisioned list: a provisioned-only bundle ("Sandbox Provisioned Tools": the bundle's version differs from its main package's, the
/// display name is an `ms-resource`), "Sandbox Store Notes" (provisioned and installed for the current user, with another user who has it), a part of Windows
/// (inbox), a Windows-publisher package, a Store stand-in on the keep list, a warned one, a needed one, two versions of one family, a hostile name, a hostile
/// path and a `Deprovisioned` family. On request only: tests that count what `seed` made never see them. Refuses a real environment.
pub fn seed_provisioned(env: &Env) -> Result<()> {
    if !env.sandbox {
        return Err(Error("provisioned stand-ins exist only in a sandbox".into()));
    }
    seed_packages(env)?;
    put_provisioned(env, PROV_TOOLS_BUNDLE, "Sandbox Provisioned Tools", &[], &[], &[])?;
    put_prov_tools_main(env)?;
    put_provisioned(env, STORE_NOTES_FULL, "Sandbox Store Notes", &[("Users", "Alice")], &[], &[])?;
    // the installed package's own manifest is the stand-in's `<Package/>`: the provisioned entry points at it
    put_provisioned(env, PROV_INBOX_FULL, "Sandbox Inbox App", &[], &[], &[])?;
    registry::create(&env.provisioned.child("InboxApplications").child(PROV_INBOX_FULL), KEY_ALL_ACCESS)?;
    put_provisioned(env, PROV_WINDOWS_FULL, "Sandbox Windows Feature", &[("Users", "Alice")], &[], &[])?;
    put_provisioned(env, PROV_STORE_FULL, "Microsoft Store", &[("Users", "Alice")], &[], &[])?;
    put_provisioned(env, PROV_WARN_FULL, "Snipping Tool", &[("Users", "Alice")], &[], &[])?;
    put_provisioned(env, PROV_LIB_FULL, "Sandbox Shared Library", &[("Users", "Alice")], &[], &[])?;
    put_provisioned(env, PROV_NEEDS_FULL, "Sandbox Needs Library", &[("Users", "Alice")], &[], &[PROV_LIB_FULL])?;
    put_provisioned(env, PROV_TWIN_A, "Sandbox Two Versions", &[("Users", "Alice")], &[], &[])?;
    put_provisioned(env, PROV_TWIN_B, "Sandbox Two Versions", &[("Users", "Alice")], &[], &[])?;
    // hostile entries: a name that is no package, a path with `..`, a manifest in another package's folder
    let apps = env.provisioned.child("Applications");
    set_string(&registry::create(&apps.child("not a package"), KEY_ALL_ACCESS)?, "Path", r"C:\x\AppxManifest.xml", false)?;
    let dots = "Sandbox.Dots_1.0.0.0_x64__sbxtest3d8bbw";
    set_string(&registry::create(&apps.child(dots), KEY_ALL_ACCESS)?, "Path", &format!(r"C:\x\..\{dots}\AppxManifest.xml"), false)?;
    let other = "Sandbox.Other_1.0.0.0_x64__sbxtest3d8bbw";
    set_string(&registry::create(&apps.child(other), KEY_ALL_ACCESS)?, "Path", &package_dir(env, PROV_TOOLS_MAIN).join("AppxManifest.xml").to_string_lossy(), false)?;
    registry::create(&env.provisioned.child("Deprovisioned").child(PROV_GONE_FAMILY), KEY_ALL_ACCESS)?;
    Ok(())
}

/// The stand-in for Windows' features and updates (docs/windows-components.md): `<root>\wincomp.json`, with one row of every kind (a feature with a dependent, a
/// feature with no files, the cumulative update, the servicing stack, a .NET rollup, a security update, an enablement package, a plain and a permanent
/// update). On request only. Refuses a real environment.
pub fn seed_components(env: &Env) -> Result<()> {
    if !env.sandbox {
        return Err(Error("the components stand-in exists only in a sandbox".into()));
    }
    crate::wincomp::fake::save(env, &crate::wincomp::fake::sample())
}

/// Where the startup manager's stand-in programs live (`seed_startup`).
pub fn startup_dir(env: &Env) -> PathBuf {
    pf(env).join("Sandbox Startup")
}

/// A StartupApproved value: the flag byte and a FILETIME (12 bytes, REG_BINARY).
fn approved_value(flag: u8, ms: u64) -> Vec<u8> {
    let mut b = vec![0u8; 12];
    b[0] = flag;
    if ms > 0 {
        b[4..12].copy_from_slice(&((ms + 11_644_473_600_000) * 10_000).to_le_bytes());
    }
    b
}

fn put_binary(key: &RegPath, name: &str, bytes: &[u8]) -> Result<()> {
    let k = registry::create(key, KEY_ALL_ACCESS)?;
    k.set_raw_value(name, &RegValue { bytes: std::borrow::Cow::Borrowed(bytes), vtype: RegType::REG_BINARY })?;
    Ok(())
}

/// Stand-ins for the startup manager (docs/startup.md): Run, RunOnce and policy values (user and machine), approved flags, Startup folder files, package
/// startup tasks, scheduled tasks with logon and boot triggers, and automatic services. On request only, like `seed_who`: tests that count what `seed`
/// made never see them. Needs `seed` (the Sandbox Notes program). Refuses a real environment.
pub fn seed_startup(env: &Env) -> Result<()> {
    if !env.sandbox || env.startup.security.is_none() {
        return Err(Error("startup stand-ins exist only in a sandbox".into()));
    }
    seed_packages(env)?;
    let sd = startup_dir(env);
    let keep = sd.join("keep.exe");
    write(&keep, b"MZ fake")?;
    let spaced = sd.join("Spaced App").join("Space App.exe");
    write(&spaced, b"MZ fake")?;
    let gone = sd.join("Gone App").join("gone.exe");
    let notes = notes_dir(env).join("Sandbox Notes.exe");
    let (user_run, once, policy) = (&env.startup.keys[0], &env.startup.keys[1], &env.startup.keys[2]);
    let (mrun, mrun32, monce, mpolicy) = (&env.startup.keys[3], &env.startup.keys[4], &env.startup.keys[5], &env.startup.keys[6]);
    let sz = |key: &RegPath, name: &str, v: &str| -> Result<()> { Ok(set_string(&registry::create(key, KEY_ALL_ACCESS)?, name, v, false)?) };
    // the user Run key: a program on, a Windows program, a gone one, an unquoted path with spaces (exists), a guess that cannot be judged, and a path behind
    // a junction whose target is gone
    sz(&user_run.key, "Sandbox Startup App", &format!("\"{}\" --background", keep.display()))?;
    sz(&user_run.key, "Sandbox System Notepad", r"%SystemRoot%\System32\notepad.exe")?;
    sz(&user_run.key, "Sandbox Broken Entry", &format!("\"{}\" --tray", gone.display()))?;
    sz(&user_run.key, "Sandbox Spaces", &format!("{} --RunInBackground", spaced.display()))?;
    sz(&user_run.key, "Sandbox First Token", &format!("{} --go", sd.join("Nowhere Dir").join("tool").display()))?;
    let (target, link) = (sd.join("Junction Target"), sd.join("Junction App"));
    fs::create_dir_all(&target)?;
    make_junction(&link, &target)?;
    fs::remove_dir(&target)?;
    sz(&user_run.key, "Sandbox Junction", &format!("\"{}\"", link.join("app.exe").display()))?;
    sz(&once.key, "Sandbox Once", &format!("\"{}\" --first-run", keep.display()))?;
    sz(&policy.key, "Sandbox Policy", &format!("\"{}\"", keep.display()))?;
    // machine places: a program, a gone one; the 32-bit view holds a System32 file that exists natively only
    sz(&mrun.key, "Sandbox Machine App", &format!("\"{}\" --service-mode", keep.display()))?;
    sz(&mrun.key, "Sandbox Machine Gone", &format!("\"{}\"", gone.display()))?;
    sz(&mrun32.key, "Sandbox Run32", r"%SystemRoot%\System32\ntoskrnl.exe")?;
    sz(&monce.key, "Sandbox Machine Once", &format!("\"{}\"", keep.display()))?;
    sz(&mpolicy.key, "Sandbox Machine Policy", &format!("\"{}\"", keep.display()))?;
    // the approved flags: the parent keys exist (Windows makes them), the values are what Task Manager left
    let ua = user_run.approved.as_ref().expect("approved key of the user Run");
    for k in env.startup.keys.iter().filter_map(|p| p.approved.as_ref()).chain(env.startup.folders.iter().map(|f| &f.approved)) {
        registry::create(&RegPath::new(k.hive, k.view, k.path.rsplit_once('\\').map_or("", |x| x.0)), KEY_ALL_ACCESS)?;
    }
    registry::create(ua, KEY_ALL_ACCESS)?;
    put_binary(ua, "Sandbox System Notepad", &approved_value(3, 1_700_000_000_000))?;
    put_binary(ua, "Sandbox Spaces", &approved_value(7, 1_700_000_000_000))?;
    put_binary(ua, "Sandbox First Token", &[2, 0, 0, 0, 0, 0, 0, 0])?;
    put_binary(ua, "Sandbox Orphan", &approved_value(2, 0))?;
    registry::create(mrun.approved.as_ref().expect("approved key"), KEY_ALL_ACCESS)?;
    registry::create(mrun32.approved.as_ref().expect("approved key"), KEY_ALL_ACCESS)?;
    // the Startup folders: a shortcut that works, one whose target is gone, a script, desktop.ini, a link; the common folder has one shortcut
    let (user_dir, common_dir) = (&env.startup.folders[0].dir, &env.startup.folders[1].dir);
    fs::create_dir_all(user_dir)?;
    fs::create_dir_all(common_dir)?;
    shortcuts::create(&user_dir.join("Sandbox Startup.lnk"), &keep)?;
    shortcuts::create(&user_dir.join("Sandbox Gone Link.lnk"), &gone)?;
    write(&user_dir.join("Sandbox Script.bat"), b"@echo off\r\n")?;
    write(&user_dir.join("desktop.ini"), b"[.ShellClassInfo]\r\n")?;
    let jt = sd.join("Link Target");
    fs::create_dir_all(&jt)?;
    make_junction(&user_dir.join("Sandbox Link"), &jt)?;
    shortcuts::create(&common_dir.join("Sandbox Common.lnk"), &keep)?;
    put_binary(&env.startup.folders[0].approved, "Sandbox Script.bat", &approved_value(3, 1_700_000_100_000))?;
    registry::create(&env.startup.folders[1].approved, KEY_ALL_ACCESS)?;
    // package startup tasks of Sandbox Store Notes: enabled, disabled by the user, disabled, disabled by policy; the manifest names the first
    let dir = package_dir(env, STORE_NOTES_FULL);
    write(
        &dir.join("AppxManifest.xml"),
        b"<Package><Applications><Application><Extensions><uap5:Extension Category=\"windows.startupTask\" Executable=\"Notes\\notes.exe\"><uap5:StartupTask TaskId=\"NotesTask\" Enabled=\"false\" DisplayName=\"Notes\"/></uap5:Extension></Extensions></Application></Applications></Package>",
    )?;
    for (task, state) in [("NotesTask", 2), ("NotesUser", 1), ("NotesOff", 0), ("NotesPolicy", 3)] {
        set_dword(&registry::create(&env.startup.packages.child(STORE_NOTES_FAMILY).child(task), KEY_ALL_ACCESS)?, "State", state)?;
    }
    // a key of a package that is not registered: never listed
    set_dword(&registry::create(&env.startup.packages.child("Sandbox.Unregistered_sbxtest3d8bbw").child("Task"), KEY_ALL_ACCESS)?, "State", 2)?;
    // scheduled tasks
    let me = crate::elevation::user_sid()?;
    let act = |p: &Path| vec![format!("\"{}\" --startup", p.display())];
    let mk = |path: &str, p: &Path, triggers: &[&str], user: &str, logon_type: u32, last: Option<u64>| -> Result<()> {
        sysobj::sandbox_task(env, path, &act(p), 0)?;
        sysobj::sandbox_task_user(env, path, user)?;
        sysobj::sandbox_task_startup(env, path, triggers, last, logon_type)
    };
    mk(r"\Sandbox Soft\Sandbox Notes Logon", &notes, &["logon"], &me, 3, Some(1_700_000_000_000))?;
    mk(r"\Sandbox Soft\Boot Check", &notes, &["boot"], "S-1-5-18", 5, None)?;
    mk(r"\Sandbox Soft\Gone Boot", &gone, &["boot"], "S-1-5-18", 5, None)?;
    mk(r"\Sandbox Soft\Password Logon", &gone, &["logon"], &me, 1, None)?;
    mk(r"\Sandbox Soft\Daily", &notes, &[], &me, 3, None)?;
    mk(r"\Microsoft\Windows\Sandbox Logon", &notes, &["logon", "boot"], "S-1-5-18", 5, None)?;
    // services: delayed automatic, gone, gone under an account with a password, launch-protected, a security product, a Windows one; a driver and a
    // per-user template (never listed)
    let av_dir = pf(env).join("Sandbox AV");
    let av = av_dir.join("av.exe");
    write(&av, b"MZ fake")?;
    registry::create(env.startup.security.as_ref().expect("security key"), KEY_ALL_ACCESS)?;
    sz(env.startup.security.as_ref().expect("security key"), "av", &av_dir.to_string_lossy())?;
    let svc = |name: &str, kind: u32, start: u32, image: &str, account: &str| -> Result<winreg::RegKey> {
        let k = registry::create(&env.services.child(name), KEY_ALL_ACCESS)?;
        set_dword(&k, "Type", kind)?;
        set_dword(&k, "Start", start)?;
        set_dword(&k, "ErrorControl", 1)?;
        set_string(&k, "ImagePath", image, true)?;
        set_string(&k, "ObjectName", account, false)?;
        set_string(&k, "DisplayName", &format!("{name} display"), false)?;
        Ok(k)
    };
    let q = |p: &Path| format!("\"{}\" --service", p.display());
    set_dword(&svc("SandboxStartSvc", 0x10, 2, &q(&keep), "LocalSystem")?, "DelayedAutostart", 1)?;
    svc("SandboxGoneSvc", 0x10, 2, &q(&gone), "LocalSystem")?;
    svc("SandboxAcctSvc", 0x10, 2, &q(&gone), r".\svcuser")?;
    set_dword(&svc("SandboxProtSvc", 0x10, 2, &q(&keep), "LocalSystem")?, "LaunchProtected", 2)?;
    svc("SandboxAvSvc", 0x10, 2, &q(&av), "LocalSystem")?;
    svc("SandboxWinSvc", 0x10, 2, r"%SystemRoot%\System32\sandboxwin.exe", "LocalSystem")?;
    svc("SandboxDriverSvc", 0x01, 2, r"\SystemRoot\System32\drivers\sandbox.sys", "")?;
    svc("SandboxTemplateSvc", 0x50, 2, &q(&keep), "LocalSystem")?;
    Ok(())
}

/// Stand-ins for the browser extension places (docs/browser-extensions.md): the Group Policy folders, the management key and the "running" key, all empty:
/// the browser roots are created by whoever puts an entry there. On request only, like `seed_who`. Refuses a real environment.
pub fn seed_browser(env: &Env) -> Result<()> {
    let b = &env.browsers;
    if !env.sandbox || b.running_fake.is_none() || b.managed.domain.is_none() {
        return Err(Error("browser stand-ins exist only in a sandbox".into()));
    }
    for d in [b.gp.dir.join("Machine"), b.gp.dir.join("User"), b.gp.users.clone()] {
        fs::create_dir_all(d)?;
    }
    for k in [b.managed.domain.as_ref(), b.running_fake.as_ref()].into_iter().flatten().chain([&b.managed.enrollments, &b.managed.aad, &b.managed.gpo_history]) {
        registry::create(k, KEY_ALL_ACCESS)?;
    }
    seed_browser_manager(env)?;
    Ok(())
}

/// Chrome's fixture for the manager (docs/browser-extensions.md): a program file, its `StartMenuInternet` key, a data folder with two profiles
/// (`Default` with a store extension, an external one, a component and an unpacked one; `Profile 1` unreadable on purpose) and an empty extension key.
/// The ids: `STORE_EXT`, `EXTERNAL_EXT`, `COMPONENT_EXT`, `UNPACKED_EXT`.
pub const FIXTURE_STORE_EXT: &str = "pppppppppppppppppppppppppppppppp";
pub const FIXTURE_EXTERNAL_EXT: &str = "ooooooooooooooooooooooooooooooop";
pub const FIXTURE_COMPONENT_EXT: &str = "nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnp";
pub const FIXTURE_UNPACKED_EXT: &str = "mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmp";
pub const FIXTURE_EMPTY_KEY: &str = "llllllllllllllllllllllllllllllll";

fn seed_browser_manager(env: &Env) -> Result<()> {
    let b = &env.browsers;
    let exe = env.folders.program_files[0].join(r"Google\Chrome\Application\chrome.exe");
    if let Some(d) = exe.parent() {
        fs::create_dir_all(d)?;
    }
    fs::write(&exe, b"stand-in")?;
    if let Some(root) = b.internet.first() {
        let k = registry::create(&root.child("Google Chrome"), KEY_ALL_ACCESS)?;
        k.set_value("", &"Google Chrome")?;
        let c = registry::create(&root.child(r"Google Chrome\shell\open\command"), KEY_ALL_ACCESS)?;
        c.set_value("", &format!("\"{}\"", exe.display()))?;
    }
    let data = env.folders.named.get("LocalAppData").ok_or_else(|| Error("no LocalAppData".into()))?.join(r"Google\Chrome\User Data");
    fs::create_dir_all(data.join("Default"))?;
    fs::create_dir_all(data.join("Profile 1"))?;
    fs::write(
        data.join("Local State"),
        r#"{"profile":{"info_cache":{"Default":{"name":"Person 1"},"Profile 1":{"name":"Work"}}}}"#,
    )?;
    let rec = |id: &str, location: u8, name: &str| format!(r#""{id}":{{"location":{location},"state":1,"path":"{id}\\1.0","manifest":{{"name":"{name}","version":"1.0"}}}}"#);
    let settings = [
        rec(FIXTURE_STORE_EXT, 1, "Store Extension"),
        rec(FIXTURE_EXTERNAL_EXT, 3, "External Extension"),
        rec(FIXTURE_COMPONENT_EXT, 5, "Component"),
        rec(FIXTURE_UNPACKED_EXT, 4, "Unpacked Extension"),
    ]
    .join(",");
    fs::write(data.join(r"Default\Secure Preferences"), format!(r#"{{"extensions":{{"settings":{{{settings}}}}}}}"#))?;
    fs::write(data.join(r"Default\Preferences"), r#"{"extensions":{"ui":{"developer_mode":true}}}"#)?;
    // `Profile 1` has a Preferences file that does not parse: the manager says so and never reads it as "no extensions"
    fs::write(data.join(r"Profile 1\Preferences"), b"{ not json")?;
    // an external extension key with nothing in it, in the user's own Chrome root
    if let Some(r) = b.roots.iter().find(|r| r.kind == crate::browser::RootKind::Ext && r.slot == crate::browser::Slot::Hkcu && r.readers.contains(&"chrome")) {
        registry::create(&r.key.child(FIXTURE_EMPTY_KEY), KEY_ALL_ACCESS)?;
    }
    Ok(())
}

fn installers(env: &Env) -> PathBuf {
    env.data_dir.parent().expect("sandbox root").join("installers")
}

/// The demo installer's uninstall script.
pub fn traced_uninstall(env: &Env) -> PathBuf {
    installers(env).join("sandbox-traced-uninstall.cmd")
}

/// The demo installer: what the GUI's "trace an install" picks in sandbox mode, and what the trace tests run.
pub fn traced_setup(env: &Env) -> PathBuf {
    installers(env).join("sandbox-traced-setup.cmd")
}

/// Batch files with CRLF. cmd toggles its quote state on every `"`, and a path never holds `&`, so nothing special sits outside
/// quotes; reg.exe reads `\"` as a literal quote.
fn write_traced_scripts(env: &Env) -> Result<()> {
    let dir = pf(env).join(r"Trace Soft\Sandbox Traced");
    let exe = dir.join(r"bin\traced.exe");
    let un = format!(r"HKCU\{}", env.uninstall_roots[0].path);
    let (run, ap, sw) = (format!(r"HKCU\{}", env.run_roots[0].path), format!(r"HKCU\{}", env.app_paths_roots[0].path), format!(r"HKCU\{}", env.software_roots[0].path));
    let (own, runtime) = (format!(r"{un}\SandboxTraced"), format!(r"{un}\SandboxTracedRuntime"));
    let settings = roaming(env).join(r"Trace Soft\Sandbox Traced");
    let other = env.folders.program_files[1].join("Other Updater");
    let (dir, exe) = (dir.display(), exe.display());
    let uninstall = [
        "@echo off".to_string(),
        format!("del /q \"{exe}\""),
        format!("reg delete \"{own}\" /f >nul"),
        format!("reg delete \"{runtime}\" /f >nul"),
    ];
    write(&traced_uninstall(env), format!("{}\r\n", uninstall.join("\r\n")).as_bytes())?;
    let reg = |key: &str, args: &str| format!("reg add \"{key}\" {args} /f >nul");
    let setup = [
        "@echo off".to_string(),
        format!("mkdir \"{dir}\\bin\""),
        format!("echo MZ> \"{exe}\""),
        format!("echo x> \"{dir}\\data.bin\""),
        format!("copy /y \"{}\" \"{dir}\\uninstall.cmd\" >nul", traced_uninstall(env).display()),
        format!("mkdir \"{}\\Cache\"", settings.display()),
        format!("echo {{}}> \"{}\\settings.json\"", settings.display()),
        format!("echo x> \"{}\\Cache\\blob.bin\"", settings.display()),
        reg(&own, "/v DisplayName /d \"Sandbox Traced\""),
        reg(&own, "/v DisplayVersion /d 1.0"),
        reg(&own, "/v Publisher /d \"Trace Soft\""),
        reg(&own, &format!("/v InstallLocation /d \"{dir}\"")),
        reg(&own, &format!("/v DisplayIcon /d \"{exe}\"")),
        reg(&own, &format!("/v UninstallString /d \"\\\"{dir}\\uninstall.cmd\\\"\"")),
        // A hidden component: SystemComponent keeps it out of the program list.
        reg(&runtime, "/v DisplayName /d \"Sandbox Traced Runtime\""),
        reg(&runtime, "/v SystemComponent /t REG_DWORD /d 1"),
        // Overwrites a pre-existing value and points it at this program: offered as a revert.
        reg(&run, &format!("/v SandboxTraced /d \"\\\"{exe}\\\" /tray\"")),
        reg(&format!(r"{ap}\traced.exe"), &format!("/ve /d \"{exe}\"")),
        // Overwrites a pre-existing App Paths default: a revert, and the key itself must not be offered for deletion.
        reg(&format!(r"{ap}\shared-tool.exe"), &format!("/ve /d \"{exe}\"")),
        reg(&format!(r"{sw}\Trace Soft\Sandbox Traced"), &format!("/v InstallDir /d \"{dir}\"")),
        reg(&format!(r"{sw}\Shared Soft\Common"), &format!("/v Handler /d \"{exe}\"")),
        // Overwrites a value of another installed app (Sandbox Notes): blocked as SharedWithOtherApp.
        reg(&format!(r"{sw}\Sandbox Soft\Sandbox Notes"), &format!("/v InstallDir /d \"{dir}\"")),
        // Stands in for a background writer: unrelated to this program, so neither preselected nor reverted.
        format!("mkdir \"{}\"", other.display()),
        format!("echo x> \"{}\\update.dat\"", other.display()),
        reg(&format!(r"{sw}\Other Soft\Updater"), "/v LastCheck /d new"),
    ];
    write(&traced_setup(env), format!("{}\r\n", setup.join("\r\n")).as_bytes())
}

/// Another Windows Installer product and Sandbox Notes' own (docs/mentions.md): the packed forms Windows Installer uses as value names under `UserData`.
pub const MENTIONS_OTHER_PRODUCT: &str = "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}";
pub const MENTIONS_OTHER_PACKED: &str = "AAAAAAAABBBBCCCCDDDDEEEEEEEEEEEE";
pub const MENTIONS_OWN_PRODUCT: &str = "{11111111-2222-3333-4444-555555555555}";
pub const MENTIONS_OWN_PACKED: &str = "11111111222233334444555555555555";
/// The vendor key name nothing owns: the `program` group's rows lie under it.
pub const MENTIONS_VENDOR: &str = "Unrelated Vendor";

/// Stand-ins for the registry search (docs/mentions.md): one place per rule, all naming Sandbox Notes' folder (and one Shared Tool's), under the
/// sandbox roots of the search (`Env.mention_roots`): the user root, `MachineSoft` (with its `WOW6432Node` and `Classes\WOW6432Node` branches),
/// `UserClasses` and `EnvMachine`. See `crates/core/tests/mentions.rs` for what each must come out as. Needs `seed`. Refuses a real environment.
pub fn seed_mentions(env: &Env) -> Result<()> {
    if !env.sandbox {
        return Err(Error("registry-search stand-ins exist only in a sandbox".into()));
    }
    let nd = notes_dir(env);
    let nds = nd.to_string_lossy().into_owned();
    let tool = suite_dir(env).join(r"Shared Tool\tool.exe").to_string_lossy().into_owned();
    let hash = nds.replace('\\', "#");
    let soft = &env.software_roots[0];
    let base = soft.path.rsplit_once('\\').map(|x| x.0).unwrap_or("").to_string();
    let at = |name: &str| RegPath::new(soft.hive, soft.view, format!(r"{base}\{name}"));
    let put = |key: &RegPath, name: &str, value: &str| -> Result<()> {
        set_string(&registry::create(key, KEY_ALL_ACCESS)?, name, value, false)?;
        Ok(())
    };
    let v = soft.child(MENTIONS_VENDOR);
    // the program's own records the targeted sections do not reach: value data, a quoted command, a value name, a `#` key name
    put(&v.child("Product"), "Path", &format!(r"{nds}\bin"))?;
    put(&v.child("Quoted"), "Command", &format!("\"{nds}\\Sandbox Notes.exe\" --x"))?;
    put(&v.child("Names"), &format!(r"{nds}\plugin.dll"), "x")?;
    put(&v.child("KeyNames").child(&format!("{hash}#Sandbox Notes.exe")), "Flag", "1")?;
    // names that look alike and are not the folder
    put(&v.child("Decoy"), "Space", &format!(r"{nds} Extra\x"))?;
    put(&v.child("Decoy"), "Digit", &format!(r"{nds}2\x"))?;
    // a value over 64 KiB: its name is still matched
    put_binary(&v.child("Big"), &format!(r"{nds}\big.dat"), &vec![7u8; 70_000])?;
    // a binary value that holds the folder as UTF-16
    let mut blob = vec![1u8, 2, 3];
    blob.extend(format!(r"{nds}\x.dll").encode_utf16().flat_map(u16::to_le_bytes));
    blob.extend([0, 0]);
    put_binary(&v.child("Blob"), "Data", &blob)?;
    // another program's history naming the folder: `other`, owned by Sandbox Orphan
    put(&soft.child("Orphan Inc.").child("Settings"), "Dir", &nds)?;
    // a program inside the folder of another (Shared Tool inside Sandbox Suite): `nested` for the suite
    put(&v.child("ToolPath"), "Path", &tool)?;
    // Windows' own record about the program: a privacy consent key named by the program's path
    put(&soft.child(r"Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged").child(&format!("{hash}#Sandbox Notes.exe")), "Value", "Allow")?;
    // usage records a targeted section reads: MuiCache
    put(&env.mui_cache, &format!(r"{nds}\Sandbox Notes.exe.FriendlyAppName"), "Sandbox Notes")?;
    // Windows Installer's own records: the Folders list, another product's component in the folder, our own product's, a product property
    put(&env.orphans.installer_folders, &format!(r"{nds}\"), "")?;
    let comps = env.installer_data.child("S-1-5-18").child("Components");
    put(&comps.child("AAAA0000AAAA0000AAAA0000AAAA0000"), MENTIONS_OTHER_PACKED, &format!(r"{nds}\other-product.dll"))?;
    put(&comps.child("BBBB0000BBBB0000BBBB0000BBBB0000"), MENTIONS_OWN_PACKED, &format!(r"{nds}\Sandbox Notes.exe"))?;
    put(&env.installer_data.child("S-1-5-18").child(r"Products\11111111222233334444555555555555\InstallProperties"), "InstallLocation", &format!(r"{nds}\"))?;
    // a machine variable that lists the folder among others
    let envm = &env.orphans.env_vars[1];
    put(envm, "MentionsPath", &format!(r"C:\Windows;{nds};D:\other"))?;
    // HKLM\SOFTWARE stand-in: a 32-bit branch, a redirected Classes name, a literal child of `Classes\WOW6432Node`, a skipped tree, a literal `Wow6432Node` in HKCU
    let ms = at("MachineSoft");
    put(&ms.child(r"WOW6432Node\Vendor32\App"), "Dir", &nds)?;
    put(&ms.child(r"Classes\WOW6432Node\CLSID\{5A4D1B2C-0000-4000-8000-00000000A0F1}"), "Path", &nds)?;
    put(&ms.child(r"Classes\WOW6432Node\Other.X"), "Path", &nds)?;
    put(&ms.child(r"Classes\Interface\{5A4D1B2C-0000-4000-8000-00000000A0F2}"), "Path", &nds)?;
    put(&at("UserClasses").child(r"WOW6432Node\CLSID\{5A4D1B2C-0000-4000-8000-00000000A0F3}"), "Path", &nds)?;
    put(&soft.child(r"Wow6432Node\Lit"), "Dir", &nds)?;
    Ok(())
}

/// Removes the sandbox registry subtree and the root folder. Refuses unless the root carries the marker.
pub fn clean(root: &Path, tag: &str) -> Result<()> {
    if !valid_tag(tag) {
        return Err(Error("invalid sandbox tag".into()));
    }
    if !is_local_abs(root) || crate::paths::look(&root.join(SANDBOX_MARKER)) != crate::paths::Look::File {
        return Err(Error(format!("refusing to clean {}: no sandbox marker", root.display())));
    }
    let key = RegPath::new(crate::model::Hive::Hkcu, crate::model::View::V64, format!(r"{TEST_KEY_PREFIX}\{tag}"));
    match registry::delete_key(&key) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    // std remove_dir_all does not follow junctions.
    fs::remove_dir_all(root)?;
    Ok(())
}
