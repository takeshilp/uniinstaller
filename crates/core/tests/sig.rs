//! The signature worker end to end (docs/signatures.md): real Windows files (copied to a temp folder where they are changed), real worker processes at
//! Low integrity. Read only: nothing here writes outside the temp folder, nothing elevates.
mod common;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uni_core::model::*;
use uni_core::sig::{Cache, Checker, Limits, WorkerCmd};

/// The worker's entry: a test binary started as a worker returns here at once unless the pipe variable is set.
#[test]
fn sig_worker_entry() {
    let Ok(pipe) = std::env::var("UNIINSTALLER_SIG_WORKER") else { return };
    std::process::exit(uni_core::sig::worker_main(&pipe));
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
fn the_worker_is_low_and_gone_after_drop() {
    let (mut c, _) = checker();
    c.check(&[sys(r"System32\ntdll.dll")], false);
    let pid = c.pids()[0];
    let (sid, _, rid, _) = uni_core::elevation::process_peer(pid).unwrap();
    assert_eq!(rid, 4096, "the worker runs at Low integrity");
    assert_eq!(sid, uni_core::elevation::user_sid().unwrap());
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
