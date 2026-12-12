#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! The signature worker end to end (docs/signatures.md): real Windows files (copied to a temp folder where they are changed), real worker processes at
//! Low integrity. Read only: nothing here writes outside the temp folder, nothing elevates.
mod common;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uni_core::model::*;
use uni_core::sig::{Cache, Checker, Limits, RawSession, WorkerCmd};

/// The worker's entry: a test binary started as a worker returns here at once unless the pipe variable is set.
#[test]
fn sig_worker_entry() {
    let Ok(pipe) = std::env::var("UNIINSTALLER_SIG_WORKER") else { return };
    std::process::exit(uni_core::sig::worker_main_with(&pipe, Some(&probe)));
}

/// What a worker of the container tests can be asked to reach (`RawSession::probe`): a file, or a TCP port.
fn probe(action: &str) -> String {
    let (kind, arg) = action.split_once(':').unwrap_or((action, ""));
    match kind {
        "read" => std::fs::read(arg).map_or_else(|e| format!("err:{}", e.raw_os_error().unwrap_or(0)), |b| format!("ok:{}", b.len())),
        "tcp" => match arg.parse::<std::net::SocketAddr>() {
            Ok(a) => std::net::TcpStream::connect_timeout(&a, Duration::from_secs(3)).map_or_else(|e| format!("err:{}", e.raw_os_error().unwrap_or(0)), |_| "ok".into()),
            Err(e) => format!("bad address: {e}"),
        },
        "pipe" => std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\{arg}")).map_or_else(|e| format!("err:{}", e.raw_os_error().unwrap_or(0)), |_| "ok".into()),
        _ => "unknown".into(),
    }
}

fn low() -> WorkerCmd {
    let mut c = cmd();
    c.container = false;
    c
}

fn cmd() -> WorkerCmd {
    common::sig_cmd()
}

fn sys(p: &str) -> PathBuf {
    Path::new(&std::env::var("SystemRoot").unwrap()).join(p)
}

fn quick() -> Limits {
    Limits { file_base: Duration::from_millis(1500), per_64mib: Duration::ZERO, ..Limits::default() }
}

fn checker() -> (Checker, Arc<Cache>) {
    let cache = Arc::new(Cache::default());
    (Checker::with(cmd(), Limits::default(), cache.clone()), cache)
}

fn alive(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: the handle is opened, queried and closed here.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let r = GetExitCodeProcess(h, &mut code).is_ok() && code == 259;
        let _ = CloseHandle(h);
        r
    }
}

/// A copy of `System32\ntdll.dll` named `name` in `dir`.
fn copy_ntdll(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::copy(sys(r"System32\ntdll.dll"), &p).unwrap();
    p
}

fn state(s: &Signer) -> (SigState, Option<SigWhy>) {
    (s.state, s.why)
}

#[test]
fn embedded_and_catalog_are_valid_and_microsoft() {
    let (mut c, _) = checker();
    let r = c.check(&[sys(r"System32\ntdll.dll"), sys(r"System32\cmd.exe")], false);
    assert_eq!((r[0].state, r[0].kind), (SigState::Valid, Some(SigKind::Embedded)), "{r:?} {:?}", c.last_error());
    assert_eq!((r[1].state, r[1].kind), (SigState::Valid, Some(SigKind::Catalog)));
    assert!(r[0].microsoft && r[1].microsoft && r[0].name.contains("Microsoft"), "{r:?}");
    let ms = r[0].signed_ms.expect("ntdll carries a timestamp");
    assert!((631_152_000_000..uni_core::now_ms() + 86_400_000).contains(&ms), "{ms}");
}

#[test]
fn bad_digest_unsigned_and_not_pe() {
    let t = tempfile::tempdir().unwrap();
    let broken = copy_ntdll(t.path(), "broken.dll");
    let mut b = std::fs::read(&broken).unwrap();
    let lfanew = u32::from_le_bytes(b[0x3C..0x40].try_into().unwrap()) as usize;
    let opt = u16::from_le_bytes(b[lfanew + 20..lfanew + 22].try_into().unwrap()) as usize;
    let sec = lfanew + 24 + opt;
    let (size, ptr) = (u32::from_le_bytes(b[sec + 16..sec + 20].try_into().unwrap()) as usize, u32::from_le_bytes(b[sec + 20..sec + 24].try_into().unwrap()) as usize);
    b[ptr + size / 2] ^= 0xFF;
    std::fs::write(&broken, b).unwrap();
    let text = t.path().join("note.txt");
    std::fs::write(&text, "not an executable").unwrap();
    let (mut c, _) = checker();
    let r = c.check(&[broken, std::env::current_exe().unwrap(), text], false);
    assert_eq!(state(&r[0]), (SigState::Bad, Some(SigWhy::Digest)), "{:?}", r[0]);
    assert_eq!(r[1].state, SigState::None, "the test binary is unsigned: {:?} {:?}", r[1], c.last_error());
    assert_eq!(state(&r[2]), (SigState::Unchecked, Some(SigWhy::NotPe)));
}

#[test]
fn skips_are_answered_without_a_worker() {
    let t = tempfile::tempdir().unwrap();
    let (mut c, _) = checker();
    let big = t.path().join("big.exe");
    std::fs::write(&big, b"MZ and more bytes").unwrap();
    let junction = t.path().join("j");
    uni_core::paths::make_junction(&junction, Path::new(&std::env::var("SystemRoot").unwrap())).unwrap();
    let busy = t.path().join("busy.exe");
    std::fs::write(&busy, b"MZ").unwrap();
    let _lock = std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(&busy).unwrap();
    let offline = t.path().join("offline.exe");
    std::fs::write(&offline, b"MZ").unwrap();
    {
        use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW};
        use windows::core::PCWSTR;
        let w: Vec<u16> = offline.to_string_lossy().encode_utf16().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated path of a temp file.
        unsafe { SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(0x1000)) }.unwrap(); // FILE_ATTRIBUTE_OFFLINE
    }
    let cases: Vec<(PathBuf, SigWhy)> = vec![
        (junction.join(r"System32\cmd.exe"), SigWhy::Link),
        (offline.clone(), SigWhy::Cloud),
        (busy, SigWhy::InUse),
        (PathBuf::from(r"\\localhost\c$\Windows\System32\cmd.exe"), SigWhy::NoDisk),
        (PathBuf::from(r"\\?\GLOBALROOT\Device\HarddiskVolume1\Windows\System32\cmd.exe"), SigWhy::NoDisk),
        (PathBuf::from(r"relative\cmd.exe"), SigWhy::NoDisk),
        (PathBuf::from(r"C:\Program Files\WindowsApps\Some.Package_1.0_x64__abc\app.exe"), SigWhy::Packaged),
        (t.path().join("missing.exe"), SigWhy::Missing),
        (t.path().to_path_buf(), SigWhy::Missing),
    ];
    let paths: Vec<PathBuf> = cases.iter().map(|c| c.0.clone()).collect();
    let r = c.check(&paths, false);
    for ((p, why), got) in cases.iter().zip(&r) {
        assert_eq!(state(got), (SigState::Unchecked, Some(*why)), "{}", p.display());
    }
    assert!(c.pids().is_empty(), "no skip needs a worker");
    let mut small = Checker::with(cmd(), Limits { max_bytes: 4, ..Limits::default() }, Arc::new(Cache::default()));
    assert_eq!(state(&small.check(&[big], false)[0]), (SigState::Unchecked, Some(SigWhy::TooBig)));
}

#[test]
fn the_worker_is_an_appcontainer_and_gone_after_drop() {
    let (mut c, _) = checker();
    c.check(&[sys(r"System32\ntdll.dll")], false);
    let pid = c.pids()[0];
    let (sid, _, rid, _) = uni_core::elevation::process_peer(pid).unwrap();
    assert_eq!(rid, 4096, "the worker runs at Low integrity");
    assert_eq!(sid, uni_core::elevation::user_sid().unwrap());
    let container = uni_core::elevation::process_app_container_sid(pid).unwrap();
    assert!(container.is_some_and(|c| c.starts_with("S-1-15-2-")), "the worker runs in an AppContainer (a fallback would fail here: {:?})", c.last_error());
    assert!(alive(pid));
    let t = Instant::now();
    drop(c);
    assert!(t.elapsed() < Duration::from_secs(10));
    assert!(!alive(pid), "the worker ends with its checker");
}

#[test]
fn no_handle_is_inherited_and_drop_does_not_wait_for_a_stray_child() {
    let (mut c, _) = checker();
    c.check(&[sys(r"System32\ntdll.dll")], false);
    let pid = c.pids()[0];
    // an unrelated child that inherits every inheritable handle of ours while the worker runs
    let mut child = std::process::Command::new(sys(r"System32\cmd.exe")).args(["/c", "ping -n 6 127.0.0.1 >nul"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let t = Instant::now();
    drop(c);
    assert!(t.elapsed() < Duration::from_secs(10));
    assert!(!alive(pid), "the worker is gone though a child started after it is still running");
    assert!(child.try_wait().unwrap().is_none(), "the stray child still runs");
    let _ = child.kill();
}

#[test]
fn hang_times_out_and_is_remembered() {
    let t = tempfile::tempdir().unwrap();
    let hang = copy_ntdll(t.path(), "hangme.dll");
    let fine = copy_ntdll(t.path(), "fine.dll");
    let cache = Arc::new(Cache::default());
    let mut c = Checker::with(cmd(), quick(), cache);
    c.test_hook("hangme", "hang");
    let t0 = Instant::now();
    let r = c.check(&[hang.clone(), fine.clone()], false);
    assert_eq!(state(&r[0]), (SigState::Unchecked, Some(SigWhy::Timeout)));
    assert_eq!(r[1].state, SigState::Valid, "the next file in the same call still verifies: {:?}", c.last_error());
    assert!(t0.elapsed() < Duration::from_secs(10));
    let workers = c.pids().len();
    assert!(workers >= 2, "a new worker took over");
    let again = c.check(&[hang], false);
    assert_eq!(state(&again[0]), (SigState::Unchecked, Some(SigWhy::Timeout)), "answered from the session deny list");
    assert_eq!(c.pids().len(), workers, "without starting a worker");
    let pids = c.pids().to_vec();
    drop(c);
    assert!(pids.iter().all(|p| !alive(*p)), "after drop no worker is left");
}

#[test]
fn crash_is_contained() {
    let t = tempfile::tempdir().unwrap();
    let crash = copy_ntdll(t.path(), "crashme.dll");
    let fine = copy_ntdll(t.path(), "fine.dll");
    let mut c = Checker::with(cmd(), quick(), Arc::new(Cache::default()));
    c.test_hook("crashme", "crash");
    let r = c.check(&[crash.clone(), fine], false);
    assert_eq!(state(&r[0]), (SigState::Unchecked, Some(SigWhy::Failed)));
    assert_eq!(r[1].state, SigState::Valid);
    let n = c.pids().len();
    assert_eq!(state(&c.check(&[crash], false)[0]), (SigState::Unchecked, Some(SigWhy::Failed)));
    assert_eq!(c.pids().len(), n);
}

#[test]
fn four_hangs_do_not_silence_the_rest() {
    let t = tempfile::tempdir().unwrap();
    let mut paths: Vec<PathBuf> = (0..4).map(|i| copy_ntdll(t.path(), &format!("hangme{i}.dll"))).collect();
    paths.push(copy_ntdll(t.path(), "fine.dll"));
    let mut c = Checker::with(cmd(), Limits { file_base: Duration::from_millis(600), per_64mib: Duration::ZERO, ..Limits::default() }, Arc::new(Cache::default()));
    c.test_hook("hangme", "hang");
    let r = c.check(&paths, false);
    for s in &r[..4] {
        assert_eq!(state(s), (SigState::Unchecked, Some(SigWhy::Timeout)));
    }
    assert_eq!(r[4].state, SigState::Valid, "{:?}", c.last_error());
}

#[test]
fn canary_failure_turns_none_into_unavailable_and_caches_nothing() {
    let (mut c, cache) = checker();
    c.set_canary(std::env::current_exe().unwrap()); // unsigned: the canary cannot come back valid
    let me = std::env::current_exe().unwrap();
    let r = c.check(std::slice::from_ref(&me), false);
    assert_eq!(state(&r[0]), (SigState::Unchecked, Some(SigWhy::CatalogUnavailable)));
    let r = c.check(std::slice::from_ref(&me), false);
    assert_eq!(state(&r[0]), (SigState::Unchecked, Some(SigWhy::CatalogUnavailable)));
    assert_eq!(cache.stats().0, 0, "nothing was cached");
    // with the real canary the same file is `none`, and cached
    let (mut ok, cache) = checker();
    assert_eq!(ok.check(std::slice::from_ref(&me), false)[0].state, SigState::None);
    assert_eq!(ok.check(&[me], false)[0].state, SigState::None);
    assert_eq!(cache.stats().0, 1);
}

#[test]
fn cache_hits_misses_and_fresh() {
    let t = tempfile::tempdir().unwrap();
    let p = copy_ntdll(t.path(), "a.dll");
    let (mut c, cache) = checker();
    assert_eq!(c.check(std::slice::from_ref(&p), false)[0].state, SigState::Valid);
    assert_eq!(cache.stats(), (0, 1));
    assert_eq!(c.check(std::slice::from_ref(&p), false)[0].state, SigState::Valid);
    assert_eq!(cache.stats(), (1, 1), "the second call is a hit");
    assert_eq!(c.check(std::slice::from_ref(&p), true)[0].state, SigState::Valid);
    assert_eq!(cache.stats(), (1, 1), "fresh skips the lookup");
    // the same size, one byte changed: a miss, and the new answer
    let mut b = std::fs::read(&p).unwrap();
    let lfanew = u32::from_le_bytes(b[0x3C..0x40].try_into().unwrap()) as usize;
    let opt = u16::from_le_bytes(b[lfanew + 20..lfanew + 22].try_into().unwrap()) as usize;
    let sec = lfanew + 24 + opt;
    let (size, ptr) = (u32::from_le_bytes(b[sec + 16..sec + 20].try_into().unwrap()) as usize, u32::from_le_bytes(b[sec + 20..sec + 24].try_into().unwrap()) as usize);
    b[ptr + size / 2] ^= 0xFF;
    std::fs::write(&p, b).unwrap();
    assert_eq!(state(&c.check(&[p], false)[0]), (SigState::Bad, Some(SigWhy::Digest)));
}

/// The real machine, read only (docs/signatures.md, measurements): every present startup file through `sig::Checker`, with counts per state and reason,
/// the agreement with `Get-AuthenticodeSignature` and the timings: the worker's start, a cold pass (empty cache), a warm pass (every file a cache hit).
/// `cargo test -p uni-core --test sig real_system_sig -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real machine and runs PowerShell"]
fn real_system_sig() {
    use std::collections::BTreeMap;
    let env = uni_core::env::Env::system().unwrap();
    let list = uni_core::startup::list(&env, None).unwrap();
    let mut files: Vec<PathBuf> = list.entries.iter().filter(|e| e.file_state == FileState::Present).filter_map(|e| e.file.clone()).collect();
    files.sort_by_key(|f| f.to_string_lossy().to_lowercase());
    files.dedup_by_key(|f| f.to_string_lossy().to_lowercase());
    println!("{} entries, {} distinct present files", list.entries.len(), files.len());
    let cache = Arc::new(Cache::default());
    let real = WorkerCmd::own(&["--exact", "sig_worker_entry", "--nocapture"]).map(|mut c| {
        c.args.pop();
        c.env = vec![("UNIINSTALLER_SIG_WORKER".into(), "{pipe}".into())];
        c
    });
    let mut c = Checker::with(real.unwrap(), Limits::default(), cache.clone());
    let t = Instant::now();
    c.check(&[sys(r"System32\cmd.exe")], true);
    println!("worker start + canary + one catalog file: {:?}", t.elapsed());
    let t = Instant::now();
    let mut c = Checker::with(cmd(), Limits::default(), cache.clone());
    let cold = c.check(&files, false);
    println!("cold pass: {:?} for {} files", t.elapsed(), files.len());
    let t = Instant::now();
    let warm = c.check(&files, false);
    println!("warm pass (cache hits): {:?}, cache {:?}", t.elapsed(), cache.stats());
    assert_eq!(cold, warm);
    assert!(cold.iter().all(|s| s.isolated != Some(false)) && cold.iter().any(|s| s.isolated == Some(true)), "the default pass must run in the container; a skip has no worker, `isolated` None (is it unavailable on this machine?): {:?}", c.last_error());
    // the same files in the Low worker: the container may only say less than Low did (never "valid" where Low said otherwise), docs/signatures.md
    let t = Instant::now();
    let mut lowc = Checker::with(low(), Limits::default(), Arc::new(Cache::default()));
    let lowr = lowc.check(&files, false);
    println!("low cold pass: {:?}", t.elapsed());
    let (mut same, mut safer) = (0, 0);
    for ((f, a), b) in files.iter().zip(&cold).zip(&lowr) {
        if (a.state, a.kind, a.microsoft, &a.name) == (b.state, b.kind, b.microsoft, &b.name) {
            same += 1;
        } else {
            safer += 1;
            println!("  container {:?}/{:?}/{:?} low {:?}/{:?}/{:?}: {}", a.state, a.why, a.microsoft, b.state, b.why, b.microsoft, f.display());
            assert!(a.state != SigState::Valid || b.state == SigState::Valid, "the container said valid where Low did not: {}", f.display());
        }
    }
    println!("container against low: {same} equal, {safer} different");
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for (f, s) in files.iter().zip(&cold) {
        *counts.entry(format!("{:?}/{:?}/{:?}", s.state, s.kind, s.why)).or_default() += 1;
        if s.state != SigState::Valid {
            println!("  {:?} {:?} {}", s.state, s.why, f.display());
        }
    }
    println!("{counts:#?}");
    let ms = cold.iter().filter(|s| s.microsoft).count();
    let mut names: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for s in cold.iter().filter(|s| s.state == SigState::Valid) {
        let e = names.entry(s.name.clone()).or_default();
        e.0 += 1;
        e.1 += usize::from(s.microsoft);
    }
    for (f, s) in files.iter().zip(&cold) {
        if s.state == SigState::Valid && s.name.starts_with("Microsoft") && !s.microsoft {
            println!("  MS name without the policy: {} {}", s.name, f.display());
        }
    }
    println!("signers (files, microsoft policy passed): {names:#?}");
    println!("microsoft policy: {ms} of {} valid", cold.iter().filter(|s| s.state == SigState::Valid).count());
    let valid = cold.iter().filter(|s| s.state == SigState::Valid).count();
    println!("valid with a signing time: {} of {valid}", cold.iter().filter(|s| s.state == SigState::Valid && s.signed_ms.is_some()).count());
    // the oracle
    let list_file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(list_file.path(), files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join("\n")).unwrap();
    let script = format!("Get-Content -LiteralPath '{}' | ForEach-Object {{ $s = Get-AuthenticodeSignature -LiteralPath $_; \"$($s.Status)|$($s.SignerCertificate.Subject)|$_\" }}", list_file.path().display());
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut disagree = 0;
    for (f, s) in files.iter().zip(&cold) {
        let Some(line) = text.lines().find(|l| l.ends_with(&f.display().to_string())) else { continue };
        let status = line.split('|').next().unwrap_or("");
        let ours = match s.state {
            SigState::Valid => "Valid",
            SigState::None => "NotSigned",
            _ => "other",
        };
        if (status == "Valid") != (ours == "Valid") || (status == "NotSigned") != (ours == "NotSigned") {
            disagree += 1;
            println!("  DISAGREE oracle {status} ours {:?}/{:?}: {}", s.state, s.why, f.display());
        }
    }
    println!("oracle disagreements: {disagree}");
}

/// The GUI exe and the CLI exe, when built, work as the worker too: `--sig-worker <pipe>` and `sig-worker <pipe>` (they are dispatched before any window or
/// state). Skipped when the debug builds are not there.
#[test]
fn the_gui_and_cli_exes_work_as_workers() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug");
    for (exe, arg) in [("uniinstaller.exe", "--sig-worker"), ("uni.exe", "sig-worker")] {
        let exe = dir.join(exe);
        if !exe.exists() {
            println!("{} is not built: skipped", exe.display());
            continue;
        }
        let mut c = Checker::with(WorkerCmd::new(exe.clone(), &[arg]), Limits::default(), Arc::new(Cache::default()));
        let r = c.check(&[sys(r"System32\ntdll.dll"), sys(r"System32\cmd.exe")], false);
        assert_eq!((r[0].state, r[1].state), (SigState::Valid, SigState::Valid), "{}: {r:?} {:?}", exe.display(), c.last_error());
    }
}

/// All workers of a user run in the one per-user profile (a derived SID alone cannot start a process: docs/signatures.md); each has its own pipe, which is busy
/// once its worker is connected, so a second worker cannot use it.
#[test]
fn workers_share_the_profile_container_but_not_pipes() {
    let (mut a, _) = checker();
    let (mut b, _) = checker();
    assert_eq!(a.check(&[sys(r"System32\ntdll.dll")], false)[0].isolated, Some(true), "{:?}", a.last_error());
    b.check(&[sys(r"System32\ntdll.dll")], false);
    let sa = uni_core::elevation::process_app_container_sid(a.pids()[0]).unwrap().expect("a container");
    let sb = uni_core::elevation::process_app_container_sid(b.pids()[0]).unwrap().expect("a container");
    assert_eq!(sa, sb, "one profile per user");
    let mut x = RawSession::start(&cmd()).expect("a container worker");
    let y = RawSession::start(&cmd()).expect("a second container worker");
    assert_ne!(x.pipe_name(), y.pipe_name());
    let r = x.probe(&format!("pipe:{}", y.pipe_name()), Duration::from_secs(10)).unwrap();
    assert!(r.starts_with("err:"), "a worker opened another worker's pipe: {r}");
}

/// The cleanup of the per-user profile that the tests made (what the uninstaller's `--remove-sig-container` does):
/// `cargo test -p uni-core --test sig remove_the_profile -- --ignored`.
#[test]
#[ignore = "removes the per-user AppContainer profile of the signature workers"]
fn remove_the_profile() {
    uni_core::sig::remove_container_profile().unwrap();
}

#[test]
fn low_mode_still_verifies_embedded_and_catalog() {
    let mut c = Checker::with(low(), Limits::default(), Arc::new(Cache::default()));
    let r = c.check(&[sys(r"System32\ntdll.dll"), sys(r"System32\cmd.exe")], false);
    assert_eq!((r[0].state, r[0].kind, r[0].isolated), (SigState::Valid, Some(SigKind::Embedded), Some(false)), "{r:?} {:?}", c.last_error());
    assert_eq!((r[1].state, r[1].kind, r[1].isolated), (SigState::Valid, Some(SigKind::Catalog), Some(false)));
    assert!(uni_core::elevation::process_app_container_sid(c.pids()[0]).unwrap().is_none(), "the Low worker is no container");
}

#[test]
fn isolated_is_set_by_mode_kept_by_the_cache_and_absent_for_a_skip() {
    let t = tempfile::tempdir().unwrap();
    let p = copy_ntdll(t.path(), "a.dll");
    let cache = Arc::new(Cache::default());
    let mut c = Checker::with(cmd(), Limits::default(), cache.clone());
    assert_eq!(c.check(std::slice::from_ref(&p), false)[0].isolated, Some(true), "{:?}", c.last_error());
    let mut l = Checker::with(low(), Limits::default(), cache.clone());
    let hit = l.check(std::slice::from_ref(&p), false);
    assert_eq!((cache.stats().0, hit[0].isolated), (1, Some(true)), "a cache hit keeps the value of the run that made it");
    let skip = l.check(&[t.path().join("missing.exe")], false);
    assert_eq!(skip[0].isolated, None, "a skip asks no worker");
}

/// A container worker cannot read a file of the profile (a `%TEMP%` file, which has the user's ACEs and no AppContainer one) or connect to a loopback listener;
/// the Low control worker can do both.
#[test]
fn container_cannot_read_a_profile_file_or_connect() {
    let t = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(t.path(), "profile data").unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (read, tcp) = (format!("read:{}", t.path().display()), format!("tcp:{addr}"));
    let mut c = RawSession::start(&cmd()).expect("a container worker");
    assert!(uni_core::elevation::process_app_container_sid(c.pid()).unwrap().is_some());
    let r = c.probe(&read, Duration::from_secs(10)).unwrap();
    assert!(r.starts_with("err:"), "the container read a file of the profile: {r}");
    let n = c.probe(&tcp, Duration::from_secs(10)).unwrap();
    assert!(n.starts_with("err:"), "the container connected to a loopback listener: {n}");
    let mut l = RawSession::start(&low()).expect("a Low worker");
    assert_eq!(l.probe(&read, Duration::from_secs(10)).unwrap(), "ok:12", "the Low control reads it");
    assert_eq!(l.probe(&tcp, Duration::from_secs(10)).unwrap(), "ok", "the Low control connects");
}

/// The negative control of the pipe: with no ACE for the container in its DACL the worker cannot connect (debug builds only).
#[test]
#[cfg(debug_assertions)]
fn pipe_refuses_a_container_without_its_ace() {
    let mut c = cmd();
    c.no_pipe_ace = true;
    let e = RawSession::start(&c).err().expect("the worker must not connect");
    assert!(e.contains("did not connect"), "{e}");
}

/// A first start that fails (a container name that cannot be a profile) is answered by one Low worker, said so in `isolated` and `last_error`.
#[test]
fn first_start_failure_falls_back_once() {
    let mut c = cmd();
    c.container_name_override = Some("x".repeat(200));
    let mut k = Checker::with(c, Limits::default(), Arc::new(Cache::default()));
    let r = k.check(&[sys(r"System32\ntdll.dll"), sys(r"System32\cmd.exe")], false);
    assert_eq!((r[0].state, r[0].isolated), (SigState::Valid, Some(false)), "{r:?}");
    assert_eq!(r[1].isolated, Some(false));
    assert!(k.last_error().is_some_and(|e| e.contains("CreateAppContainerProfile")), "{:?}", k.last_error());
    assert_eq!(k.pids().len(), 1, "one Low worker, no second attempt");
}

/// After a container worker passed, a later start that fails does not go to the Low worker: the answer is `unchecked/failed`.
#[test]
fn failure_after_a_container_start_fails_closed() {
    let t = tempfile::tempdir().unwrap();
    let crash = copy_ntdll(t.path(), "crashme.dll");
    let fine = copy_ntdll(t.path(), "fine.dll");
    let mut k = Checker::with(cmd(), quick(), Arc::new(Cache::default()));
    k.test_hook("crashme", "crash");
    assert_eq!(k.check(&[sys(r"System32\ntdll.dll")], false)[0].isolated, Some(true), "{:?}", k.last_error());
    k.set_container_name_override(Some("x".repeat(200))); // every later start now fails
    let r = k.check(&[crash, fine], false);
    assert_eq!(state(&r[0]), (SigState::Unchecked, Some(SigWhy::Failed)), "the crash");
    assert_eq!(state(&r[1]), (SigState::Unchecked, Some(SigWhy::Failed)), "the next start fails, and a Low worker must not answer: {:?}", r[1]);
    assert_eq!(k.pids().len(), 1, "no Low worker was started");
}
