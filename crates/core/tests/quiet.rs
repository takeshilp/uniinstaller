#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Quiet uninstall (roadmap 3e, docs/quiet.md): detection by evidence on synthetic installers (nothing here starts a real installer or msiexec),
//! the stored command, its checks and the run of the sandbox's own "Sandbox Quiet" program.
mod common;
use common::Fixture;
use std::fs;
use std::path::{Path, PathBuf};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox;
use uni_core::{ops, registry};
use winreg::enums::KEY_ALL_ACCESS;

const QUIET: &str = "HKCU64:SandboxQuiet";
const G: &str = "{8B1E2B3A-0000-4C4C-9999-ABCDEF012345}";

fn opts(quiet: bool) -> RunOptions {
    RunOptions { show_window: false, poll: std::time::Duration::from_millis(50), quiet, ..Default::default() }
}

/// A PE image with one section ending at 0x1000 and an NSIS first header (`flags`) right behind it.
fn nsis_pe(flags: u32) -> Vec<u8> {
    let mut b = vec![0u8; 0x1000];
    b[..2].copy_from_slice(b"MZ");
    b[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    b[0x80..0x84].copy_from_slice(b"PE\0\0");
    b[0x86..0x88].copy_from_slice(&1u16.to_le_bytes());
    b[0x94..0x96].copy_from_slice(&0xE0u16.to_le_bytes());
    let sec = 0x80 + 24 + 0xE0;
    b[sec + 16..sec + 20].copy_from_slice(&0xC00u32.to_le_bytes());
    b[sec + 20..sec + 24].copy_from_slice(&0x400u32.to_le_bytes());
    b.extend(flags.to_le_bytes());
    b.extend(0xDEAD_BEEFu32.to_le_bytes());
    b.extend(b"NullsoftInst");
    b.extend([0u8; 64]);
    b
}

fn put(p: &Path, bytes: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

/// Registers `HKCU64:<key>` with an uninstall string, a quiet string (maybe) and extra string values; returns the app id.
fn program(f: &Fixture, key: &str, uninstall: &str, quiet: Option<&str>, extra: &[(&str, &str)]) -> String {
    let k = registry::create(&f.env.uninstall_roots[0].child(key), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", key, false).unwrap();
    registry::set_string(&k, "UninstallString", uninstall, false).unwrap();
    if let Some(q) = quiet {
        registry::set_string(&k, "QuietUninstallString", q, false).unwrap();
    }
    for (n, v) in extra {
        registry::set_string(&k, n, v, false).unwrap();
    }
    format!("HKCU64:{key}")
}

fn launch(f: &Fixture, id: &str) -> Launch {
    ops::describe(&f.env, id).unwrap().launch.unwrap_or_else(|| panic!("{:?}", ops::describe(&f.env, id).unwrap().launch_error))
}

fn kind_and_args(f: &Fixture, id: &str) -> (Option<InstallerKind>, Option<(QuietFrom, String)>) {
    let l = launch(f, id);
    (l.kind, l.quiet.map(|q| (q.from, q.args)))
}

fn dir(f: &Fixture, name: &str) -> PathBuf {
    f.second_dir().join(name)
}

#[test]
fn nsis_by_overlay_flag() {
    let f = Fixture::new();
    let exe = dir(&f, "nsis").join("uninst.exe");
    put(&exe, &nsis_pe(1));
    let id = program(&f, "N1", &format!("\"{}\"", exe.display()), None, &[]);
    assert_eq!(kind_and_args(&f, &id), (Some(InstallerKind::Nsis), Some((QuietFrom::Rule, "/S".into()))));
    // the vendor's quiet string carries vendor flags: it wins when it starts the same exe
    let id = program(&f, "N2", &format!("\"{}\"", exe.display()), Some(&format!("\"{}\" /S /currentuser", exe.display())), &[]);
    assert_eq!(kind_and_args(&f, &id), (Some(InstallerKind::Nsis), Some((QuietFrom::Registered, "/S /currentuser".into()))));
    // `_?=` stays last
    let id = program(&f, "N3", &format!("\"{}\" _?={}", exe.display(), exe.parent().unwrap().display()), None, &[]);
    assert_eq!(kind_and_args(&f, &id).1, Some((QuietFrom::Rule, format!("/S _?={}", exe.parent().unwrap().display()))));
    // an installer-only header (flags = 2), a not 512-aligned header and a plain file are not NSIS uninstallers; flags = 3 is
    let two = dir(&f, "two").join("setup.exe");
    put(&two, &nsis_pe(2));
    assert_eq!(kind_and_args(&f, &program(&f, "N4", &format!("\"{}\"", two.display()), None, &[])), (None, None));
    let three = dir(&f, "three").join("setup.exe");
    put(&three, &nsis_pe(3));
    assert_eq!(kind_and_args(&f, &program(&f, "N5", &format!("\"{}\"", three.display()), None, &[])).0, Some(InstallerKind::Nsis));
    let mut shifted = nsis_pe(1);
    let (head, tail) = (shifted[..0x1000].to_vec(), shifted[0x1000..].to_vec());
    shifted = [head, vec![0u8; 100], tail].concat();
    let sh = dir(&f, "shifted").join("setup.exe");
    put(&sh, &shifted);
    assert_eq!(kind_and_args(&f, &program(&f, "N6", &format!("\"{}\"", sh.display()), None, &[])), (None, None));
    let plain = dir(&f, "plain").join("setup.exe");
    put(&plain, b"MZ not a real program");
    assert_eq!(kind_and_args(&f, &program(&f, "N7", &format!("\"{}\"", plain.display()), None, &[])), (None, None));
}

#[test]
fn inno_by_log_or_registry_value() {
    let f = Fixture::new();
    let args = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART";
    let good = dir(&f, "inno1").join("unins000.exe");
    put(&good, b"MZ");
    put(&good.with_extension("dat"), b"Inno Setup Uninstall Log (b)\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    let id = program(&f, "I1", &format!("\"{}\"", good.display()), Some(&format!("\"{}\" /SILENT", good.display())), &[]);
    assert_eq!(kind_and_args(&f, &id), (Some(InstallerKind::Inno), Some((QuietFrom::Rule, args.into()))), "our rule beats the registered /SILENT");
    for (name, dat) in [("inno2", b"Not an Inno log at all".to_vec()), ("inno3", b"Inno".to_vec()), ("inno4", vec![])] {
        let exe = dir(&f, name).join("unins000.exe");
        put(&exe, b"MZ");
        put(&exe.with_extension("dat"), &dat);
        assert_eq!(kind_and_args(&f, &program(&f, name, &format!("\"{}\"", exe.display()), None, &[])), (None, None), "{name}");
    }
    // no .dat, but the live entry has the setup version value
    let exe = dir(&f, "inno5").join("unins001.exe");
    put(&exe, b"MZ");
    let id = program(&f, "I5", &format!("\"{}\"", exe.display()), None, &[("Inno Setup: Setup Version", "6.2.0")]);
    assert_eq!(kind_and_args(&f, &id).0, Some(InstallerKind::Inno));
    // the value on an exe that is not named unins###: no match (a name alone is no evidence, neither is a value alone)
    let other = dir(&f, "inno6").join("uninstall.exe");
    put(&other, b"MZ");
    let id = program(&f, "I6", &format!("\"{}\"", other.display()), None, &[("Inno Setup: Setup Version", "6.2.0")]);
    assert_eq!(kind_and_args(&f, &id), (None, None));
}

#[test]
fn burn_by_bundle_values() {
    let f = Fixture::new();
    let exe = dir(&f, "burn").join("vc_redist.x64.exe");
    put(&exe, b"MZ");
    let un = format!("\"{}\" /uninstall", exe.display());
    let cache = exe.display().to_string();
    let id = program(&f, "B1", &un, Some(&format!("\"{}\" /uninstall /quiet", exe.display())), &[("BundleCachePath", &cache), ("BundleProviderKey", "{abc}")]);
    assert_eq!(kind_and_args(&f, &id), (Some(InstallerKind::Burn), Some((QuietFrom::Rule, "/uninstall /quiet /norestart".into()))), "/norestart added to the registered string");
    let id = program(&f, "B2", &un, None, &[("BundleCachePath", &cache), ("BundleUpgradeCode", "{abc}")]);
    assert_eq!(kind_and_args(&f, &id).0, Some(InstallerKind::Burn));
    let id = program(&f, "B3", &un, None, &[("BundleCachePath", &cache)]);
    assert_eq!(kind_and_args(&f, &id), (None, None), "no provider key and no upgrade code");
    let id = program(&f, "B4", &un, None, &[("BundleCachePath", r"C:\elsewhere\other.exe"), ("BundleProviderKey", "{abc}")]);
    assert_eq!(kind_and_args(&f, &id), (None, None), "the cache path is another exe");
}

#[test]
fn installshield_and_unknown_types_get_no_quiet() {
    let f = Fixture::new();
    let exe = dir(&f, r"InstallShield Installation Information\{ABC}").join("setup.exe");
    put(&exe, b"MZ");
    let id = program(&f, "S1", &format!("\"{}\" -runfromtemp -l0x0409 -removeonly", exe.display()), Some(&format!("\"{}\" -s", exe.display())), &[]);
    assert_eq!(kind_and_args(&f, &id), (Some(InstallerKind::InstallShield), None), "never quiet, even with a registered string");
    // rule 6: no kind, the program's own quiet command; another exe in the quiet string is ignored (rule Q)
    let own = dir(&f, "own").join("remove.exe");
    put(&own, b"MZ");
    let id = program(&f, "O1", &format!("\"{}\"", own.display()), Some(&format!("\"{}\" --quiet", own.display())), &[]);
    assert_eq!(kind_and_args(&f, &id), (None, Some((QuietFrom::Registered, "--quiet".into()))));
    let id = program(&f, "O2", &format!("\"{}\"", own.display()), Some(&format!("\"{}\" --quiet", exe.display())), &[]);
    assert_eq!(kind_and_args(&f, &id), (None, None));
    let id = program(&f, "O3", &format!("\"{}\"", own.display()), None, &[]);
    assert_eq!(kind_and_args(&f, &id), (None, None));
    // a junction named like an exe is not followed: the command does not even resolve
    let target = dir(&f, "jt");
    put(&target.join("x.txt"), b"x");
    let link = dir(&f, "jl").join("unins000.exe");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    uni_core::paths::make_junction(&link, &target).unwrap();
    let id = program(&f, "J1", &format!("\"{}\"", link.display()), None, &[]);
    let d = ops::describe(&f.env, &id).unwrap();
    assert!(d.launch.is_none() && d.launch_error.is_some(), "{d:?}");
}

#[test]
fn msi_command_is_rebuilt_from_the_product_code() {
    let f = Fixture::new();
    let id = program(&f, "M1", &format!("msiexec.exe /I{G}"), None, &[]);
    let l = launch(&f, &id);
    assert_eq!(l.kind, Some(InstallerKind::Msi));
    let q = l.quiet.clone().unwrap();
    assert_eq!((q.from, q.args.as_str()), (QuietFrom::Rule, format!("/X{G} /qb-! /norestart MSIRESTARTMANAGERCONTROL=Disable").as_str()));
    assert_eq!(q.argv, ["/X{8B1E2B3A-0000-4C4C-9999-ABCDEF012345}", "/qb-!", "/norestart", "MSIRESTARTMANAGERCONTROL=Disable"]);
    let (exe, args) = ops::quiet_command(&f.env, &l).unwrap();
    assert_eq!(exe, f.env.folders.system_dir.join("msiexec.exe"));
    assert_eq!(args, q.args);
    // edited text (another GUID, an extra switch, a different exe) is never run
    for bad in ["/X{11111111-2222-3333-4444-555555555555} /qb-! /norestart MSIRESTARTMANAGERCONTROL=Disable".to_string(), format!("/X{G} /qn /norestart & calc"), String::new()] {
        let mut x = l.clone();
        x.quiet.as_mut().unwrap().args = bad;
        assert_eq!(ops::quiet_command(&f.env, &x).unwrap_err().0, ops::QUIET_CHANGED);
    }
    let mut x = l.clone();
    x.msi_product = Some(format!("{G} /x calc"));
    assert_eq!(ops::quiet_command(&f.env, &x).unwrap_err().0, ops::QUIET_CHANGED, "not exactly one GUID");
}

#[test]
fn launcher_games_and_packages_have_none() {
    let f = Fixture::new();
    sandbox::seed_steam(&f.env).unwrap();
    sandbox::seed_packages(&f.env).unwrap();
    let g = launch(&f, "HKCU64:Steam App 4242");
    assert!(g.launcher.is_some() && g.kind.is_none() && g.quiet.is_none());
    let pk = ops::describe(&f.env, &uni_core::inventory::list_apps(&f.env, false).unwrap().into_iter().find(|a| a.package.is_some()).unwrap().id).unwrap();
    if let Some(l) = pk.launch {
        assert!(l.kind.is_none() && l.quiet.is_none());
    }
}

#[test]
fn describe_is_stable_and_stored_shape_is_unchanged() {
    let f = Fixture::new();
    let exe = dir(&f, "nsis").join("uninst.exe");
    put(&exe, &nsis_pe(1));
    let id = program(&f, "D1", &format!("\"{}\"", exe.display()), None, &[]);
    assert_eq!(launch(&f, &id), launch(&f, &id));
    // a program without a detected kind keeps the old stored shape (no new keys)
    let notes = serde_json::to_value(launch(&f, "HKCU64:SandboxNotes")).unwrap();
    assert!(notes.get("kind").is_none() && notes.get("quiet").is_none(), "{notes}");
    let detected = serde_json::to_value(launch(&f, &id)).unwrap();
    assert_eq!(detected["kind"], "nsis");
    assert_eq!(detected["quiet"]["from"], "rule");
}

#[test]
fn values_from_a_later_build_load_and_are_refused() {
    let f = Fixture::new();
    let mut v = serde_json::to_value(launch(&f, "HKCU64:SandboxNotes")).unwrap();
    v["kind"] = "futureKind".into();
    v["quiet"] = serde_json::json!({ "from": "somewhereNew", "args": "/Z", "argv": ["/Z"] });
    let l: Launch = serde_json::from_value(v).unwrap();
    assert_eq!(l.kind, Some(InstallerKind::Unknown));
    assert_eq!(l.quiet.as_ref().unwrap().from, QuietFrom::Unknown);
    assert_eq!(ops::quiet_command(&f.env, &l).unwrap_err().0, ops::QUIET_CHANGED);
    let mut k = launch(&f, "HKCU64:SandboxNotes");
    k.kind = Some(InstallerKind::Unknown);
    k.quiet = Some(QuietCmd { from: QuietFrom::Rule, args: "/S".into(), argv: vec!["/S".into()] });
    assert_eq!(ops::quiet_command(&f.env, &k).unwrap_err().0, ops::QUIET_CHANGED, "an unknown kind");
}

#[test]
fn same_run_table() {
    let base = Launch { raw: "r".into(), exe: PathBuf::from(r"C:\a\u.exe"), args: "/x".into(), argv: vec!["/x".into()], ..Default::default() };
    let with_quiet = |args: &str| Launch { kind: Some(InstallerKind::Nsis), quiet: Some(QuietCmd { from: QuietFrom::Rule, args: args.into(), argv: vec![args.into()] }), ..base.clone() };
    assert!(base.same_run(&base, false, false) && base.same_run(&base, true, false));
    // kind is never compared; quiet only in a quiet queue
    assert!(base.same_run(&with_quiet("/S"), false, false), "a normal queue ignores a different detection");
    assert!(!base.same_run(&with_quiet("/S"), true, false));
    assert!(with_quiet("/S").same_run(&with_quiet("/S"), true, false));
    assert!(!with_quiet("/S").same_run(&with_quiet("/S /x"), true, false));
    assert!(with_quiet("/S").same_run(&with_quiet("/S /x"), false, false));
    let mut other_kind = with_quiet("/S");
    other_kind.kind = Some(InstallerKind::Inno);
    assert!(with_quiet("/S").same_run(&other_kind, true, false), "kind is ignored even in a quiet queue");
    // every other field is compared
    for edit in [
        (|l: &mut Launch| l.raw = "x".into()) as fn(&mut Launch),
        |l| l.exe = PathBuf::from(r"C:\b\u.exe"),
        |l| l.args = "/y".into(),
        |l| l.argv = vec![],
        |l| l.msi_product = Some(G.into()),
        |l| l.package_full_name = Some("p".into()),
        |l| l.launcher = Some(LauncherGame { kind: LauncherKind::Steam, app_id: "1".into(), library: PathBuf::new(), install_dir: None }),
    ] {
        let mut x = base.clone();
        edit(&mut x);
        assert!(!base.same_run(&x, false, false) && !base.same_run(&x, true, false));
    }
}

fn seeded() -> Fixture {
    let f = Fixture::new();
    sandbox::seed_quiet(&f.env).unwrap();
    f
}

fn marker(f: &Fixture) -> String {
    fs::read_to_string(sandbox::quiet_dir(&f.env).join("ran.marker")).unwrap().trim().to_string()
}

#[test]
fn sandbox_quiet_runs_the_programs_own_quiet_command() {
    let f = seeded();
    let l = launch(&f, QUIET);
    assert_eq!((l.kind, l.quiet.as_ref().map(|q| (q.from, q.args.as_str()))), (None, Some((QuietFrom::Registered, "/quiet"))));
    let op = ops::begin(&f.env, QUIET, false).unwrap();
    ops::quiet_shown(&op, "/quiet").unwrap();
    assert_eq!(ops::quiet_shown(&op, "/quiet /extra").unwrap_err().0, ops::QUIET_CHANGED);
    let op = ops::run_native(&f.env, &op.id, &opts(true)).unwrap();
    assert_eq!(marker(&f), "quiet");
    let n = op.native.unwrap();
    assert!(n.quiet && n.launch_error.is_none() && n.exit_code == Some(0), "{n:?}");
    assert_eq!(op.entry_after, Some(EntryState::Gone));
    // the run is recorded as quiet in the stored manifest too
    assert!(ops::load(&f.env, &op.id).unwrap().native.unwrap().quiet);
}

#[test]
fn a_normal_run_keeps_the_programs_window_command() {
    let f = seeded();
    let op = ops::begin(&f.env, QUIET, false).unwrap();
    let op = ops::run_native(&f.env, &op.id, &opts(false)).unwrap();
    assert_eq!(marker(&f), "window");
    assert!(!op.native.unwrap().quiet);
}

#[test]
fn quiet_without_a_stored_command_starts_nothing() {
    let f = seeded();
    let op = ops::begin(&f.env, "HKCU64:SandboxNotes", false).unwrap();
    assert_eq!(ops::quiet_shown(&op, "/S").unwrap_err().0, ops::QUIET_CHANGED);
    assert_eq!(ops::run_native(&f.env, &op.id, &opts(true)).unwrap_err().0, ops::QUIET_CHANGED);
    let after = ops::load(&f.env, &op.id).unwrap();
    assert!(after.native.is_none(), "nothing ran and nothing was recorded");
    assert!(sandbox::notes_dir(&f.env).join("Sandbox Notes.exe").exists());
    // the same through the helper route's call
    assert_eq!(ops::run_launch_op(&f.env, &after, &opts(true)).unwrap_err().0, ops::QUIET_CHANGED);
}

#[test]
fn an_edited_manifest_is_refused_before_anything_runs() {
    let f = seeded();
    let op = ops::begin(&f.env, QUIET, false).unwrap();
    // each refusal is checked on a copy of the stored operation
    for (name, change) in [
        ("kind from a later build", (|l: &mut Launch| l.kind = Some(InstallerKind::Unknown)) as fn(&mut Launch)),
        ("source from a later build", |l| l.quiet.as_mut().unwrap().from = QuietFrom::Unknown),
        ("quiet removed", |l| l.quiet = None),
    ] {
        let mut o = op.clone();
        change(&mut o.launch);
        ops::save(&f.env, &o).unwrap();
        assert_eq!(ops::run_native(&f.env, &o.id, &opts(true)).unwrap_err().0, ops::QUIET_CHANGED, "{name}");
        assert!(ops::load(&f.env, &o.id).unwrap().native.is_none(), "{name}");
        assert!(!sandbox::quiet_dir(&f.env).join("ran.marker").exists(), "{name}");
    }
}

/// A running copy of a harmless program inside the program's folder: the quiet run is refused, nothing starts, and the names are reported.
#[test]
fn a_program_running_from_the_folder_stops_a_quiet_run() {
    let f = seeded();
    let runner = sandbox::quiet_dir(&f.env).join("Runner.exe");
    fs::copy(f.env.folders.system_dir.join("ping.exe"), &runner).unwrap();
    let null = std::process::Stdio::null;
    let mut child = std::process::Command::new(&runner).args(["-n", "30", "127.0.0.1"]).stdin(null()).stdout(null()).stderr(null()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let l = launch(&f, QUIET);
    let app = ops::describe(&f.env, QUIET).unwrap().app;
    let seen = ops::quiet_running(&f.env, &app, &l);
    assert_eq!(seen, ["Runner.exe"]);
    assert_eq!(ops::quiet_running_for(&f.env, QUIET).unwrap(), ["Runner.exe"]);
    let op = ops::begin(&f.env, QUIET, false).unwrap();
    let e = ops::run_native(&f.env, &op.id, &opts(true)).unwrap_err().0;
    assert_eq!(e, "QUIET_RUNNING:Runner.exe");
    assert!(ops::load(&f.env, &op.id).unwrap().native.is_none() && !sandbox::quiet_dir(&f.env).join("ran.marker").exists());
    let _ = child.kill();
    let _ = child.wait();
    assert!(ops::quiet_running_for(&f.env, QUIET).unwrap().is_empty(), "gone after it exits");
}
