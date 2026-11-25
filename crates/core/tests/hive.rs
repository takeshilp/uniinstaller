//! `hive.rs` (docs/profiles.md): a private copy of a hive file is read, the original is never loaded or written. Runs unelevated in temp dirs; the
//! sample hive is a new application hive (`hive::create_new`), so no privilege and no committed binary is needed.
use std::fs;
use std::io;
use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use uni_core::env::Env;
use uni_core::hive::{self, UserHive};
use uni_core::model::{Hive, RegPath, View};
use uni_core::{paths, registry};

fn base() -> RegPath {
    RegPath::new(Hive::Hku, View::V64, "S-1-5-21-1000-1000-1000-1999")
}

fn tmp() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let root = paths::canonical(t.path()).unwrap();
    (t, root)
}

/// `<dir>\NTUSER.DAT`, a new hive with a settings key, a Run value, an Uninstall entry and a WOW6432Node key.
fn sample(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let file = dir.join(hive::HIVE_FILE);
    hive::create_new(&file, |root| {
        registry::set_string(&root.create_subkey(r"Software\Lab Vendor\Lab Machine")?.0, "InstallDir", r"C:\Lab", false)?;
        registry::set_string(&root.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?.0, "LabMachineUser", r"C:\Lab\lab.exe --tray", false)?;
        registry::set_string(&root.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\X")?.0, "DisplayName", "Lab X", false)?;
        registry::set_string(&root.create_subkey(r"Software\WOW6432Node\Y")?.0, "V", "1", false)
    })
    .unwrap();
    file
}

type Files = Vec<(String, Vec<u8>, SystemTime)>;

fn files(dir: &Path) -> Files {
    let mut v: Files = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_type().unwrap().is_file())
        .map(|e| (e.file_name().to_string_lossy().to_string(), fs::read(e.path()).unwrap(), e.metadata().unwrap().modified().unwrap()))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn entries(dir: &Path) -> Vec<String> {
    fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()
}

fn err(r: io::Result<UserHive>) -> io::Error {
    match r {
        Ok(_) => panic!("expected an error"),
        Err(e) => e,
    }
}

fn read(h: &UserHive, rel: &str, name: &str) -> Option<String> {
    registry::read_string(&h.open(&base().child(rel)).ok()?, name, false)
}

#[test]
fn reads_a_copy_and_leaves_the_original_alone() {
    let (_t, root) = tmp();
    let src = sample(&root.join("src"));
    let work = root.join("work");
    fs::create_dir(&work).unwrap();
    let before = files(src.parent().unwrap());
    println!("source folder after create_new: {:?}", before.iter().map(|f| (f.0.clone(), f.1.len())).collect::<Vec<_>>());
    {
        let h = UserHive::copy_of(&src, &work, &base()).unwrap();
        assert_eq!(read(&h, r"Software\Lab Vendor\Lab Machine", "InstallDir").as_deref(), Some(r"C:\Lab"));
        assert_eq!(read(&h, r"Software\Microsoft\Windows\CurrentVersion\Run", "LabMachineUser").as_deref(), Some(r"C:\Lab\lab.exe --tray"));
        assert_eq!(read(&h, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\X", "DisplayName").as_deref(), Some("Lab X"));
        assert_eq!(read(&h, r"Software\WOW6432Node\Y", "V").as_deref(), Some("1"));
        assert_eq!(h.open(&base().child(r"Software\Nope")).unwrap_err().kind(), io::ErrorKind::NotFound);
        let outside = RegPath::new(Hive::Hku, View::V64, "S-1-5-21-1-1-1-1");
        assert_eq!(h.open(&outside.child("Software")).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        let copies = entries(&work);
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert!(copies[0].len() == 32 && copies[0].chars().all(|c| c.is_ascii_hexdigit()), "{copies:?}");
        // The kernel holds the loaded copy, so only metadata can be read.
        let inside: Vec<(String, u64)> = fs::read_dir(work.join(&copies[0])).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().to_string(), e.metadata().unwrap().len())).collect();
        println!("the copy folder while the hive is loaded: {inside:?}");
    }
    assert!(entries(&work).is_empty(), "the copy folder is deleted after the hive closes: {:?}", entries(&work));
    assert_eq!(files(src.parent().unwrap()), before, "the original files (bytes and mtime) are unchanged");
    fs::OpenOptions::new().write(true).share_mode(7).open(&src).expect("the source handle is closed");
}

#[test]
fn create_new_refuses_an_existing_file() {
    let (_t, root) = tmp();
    let src = sample(&root.join("src"));
    let before = files(src.parent().unwrap());
    let e = hive::create_new(&src, |_| Ok(())).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("NTUSER.DAT.LOG1"), b"log").unwrap();
    let e = hive::create_new(&other.join("NTUSER.DAT"), |_| Ok(())).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
    assert!(!other.join("NTUSER.DAT").exists());
    assert_eq!(files(src.parent().unwrap()), before);
}

#[test]
fn garbage_and_truncated_hives() {
    let (_t, root) = tmp();
    let work = root.join("work");
    fs::create_dir(&work).unwrap();
    let case = |name: &str, bytes: &[u8]| {
        let d = root.join(name);
        fs::create_dir(&d).unwrap();
        fs::write(d.join(hive::HIVE_FILE), bytes).unwrap();
        d.join(hive::HIVE_FILE)
    };
    let e = err(UserHive::copy_of(&case("garbage", &[0xAB; 64 * 1024]), &work, &base()));
    println!("64 KB of 0xAB: {e}");
    assert!(entries(&work).is_empty());
    let e = err(UserHive::copy_of(&case("empty", b""), &work, &base()));
    assert!(e.to_string().contains("too small"), "{e}");
    let e = err(UserHive::copy_of(&case("short", &[0u8; 4095]), &work, &base()));
    assert!(e.to_string().contains("too small"), "{e}");
    assert!(entries(&work).is_empty());
    let good = sample(&root.join("src"));
    let cut = fs::read(&good).unwrap()[..4096].to_vec();
    let r = UserHive::copy_of(&case("cut", &cut), &work, &base());
    println!("the first 4096 bytes of a real hive: {}", match &r { Ok(_) => "loads".to_string(), Err(e) => format!("refused: {e}") });
    drop(r);
    assert!(entries(&work).is_empty(), "{:?}", entries(&work));
}

#[test]
fn links_are_refused() {
    let (_t, root) = tmp();
    let work = root.join("work");
    fs::create_dir(&work).unwrap();
    let good = sample(&root.join("src"));
    // a hard link: the file has two names
    let hl = root.join("hl");
    fs::create_dir(&hl).unwrap();
    fs::write(hl.join("orig"), vec![0u8; 8192]).unwrap();
    fs::hard_link(hl.join("orig"), hl.join(hive::HIVE_FILE)).unwrap();
    let e = err(UserHive::copy_of(&hl.join(hive::HIVE_FILE), &work, &base()));
    assert!(e.to_string().contains("more than one name"), "{e}");
    assert!(entries(&work).is_empty());
    // a junction as the parent folder
    let jx = root.join("jx");
    paths::make_junction(&jx, good.parent().unwrap()).unwrap();
    let e = err(UserHive::copy_of(&jx.join(hive::HIVE_FILE), &work, &base()));
    assert!(e.to_string().contains("reached through"), "{e}");
    assert!(entries(&work).is_empty());
    // a folder named like the hive
    let fd = root.join("fd");
    fs::create_dir_all(fd.join(hive::HIVE_FILE)).unwrap();
    err(UserHive::copy_of(&fd.join(hive::HIVE_FILE), &work, &base()));
    assert!(entries(&work).is_empty());
    // a file symlink (needs a privilege or developer mode)
    let sl = root.join("sl");
    fs::create_dir(&sl).unwrap();
    match std::os::windows::fs::symlink_file(&good, sl.join(hive::HIVE_FILE)) {
        Ok(()) => {
            let e = err(UserHive::copy_of(&sl.join(hive::HIVE_FILE), &work, &base()));
            assert!(e.to_string().contains("is a link"), "{e}");
        }
        Err(e) => println!("symlink test skipped: {e}"),
    }
    assert!(entries(&work).is_empty());
}

#[test]
fn oversize_is_refused() {
    let (_t, root) = tmp();
    let work = root.join("work");
    fs::create_dir(&work).unwrap();
    let big = root.join("big");
    fs::create_dir(&big).unwrap();
    fs::File::create(big.join(hive::HIVE_FILE)).unwrap().set_len(hive::MAX_BYTES + 1).unwrap();
    let e = err(UserHive::copy_of(&big.join(hive::HIVE_FILE), &work, &base()));
    assert_eq!(e.kind(), io::ErrorKind::FileTooLarge, "{e}");
    assert!(entries(&work).is_empty());
    // the budget is shared by the hive and its logs
    let src = sample(&root.join("src"));
    for log in ["NTUSER.DAT.LOG1", "NTUSER.DAT.LOG2"] {
        let _ = fs::remove_file(root.join("src").join(log));
    }
    fs::File::create(root.join(r"src\NTUSER.DAT.LOG1")).unwrap().set_len(hive::MAX_BYTES).unwrap();
    let e = err(UserHive::copy_of(&src, &work, &base()));
    assert_eq!(e.kind(), io::ErrorKind::FileTooLarge, "{e}");
    assert!(entries(&work).is_empty());
}

#[test]
fn in_use_is_refused() {
    let (_t, root) = tmp();
    let work = root.join("work");
    fs::create_dir(&work).unwrap();
    let src = sample(&root.join("src"));
    let held = fs::OpenOptions::new().read(true).share_mode(0).open(&src).unwrap();
    let e = err(UserHive::copy_of(&src, &work, &base()));
    assert_ne!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
    println!("a hive file held exclusively: {e}");
    assert!(entries(&work).is_empty());
    drop(held);
    UserHive::copy_of(&src, &work, &base()).unwrap();
    assert!(entries(&work).is_empty());
}

#[test]
fn work_dir_gate_and_sweep() {
    assert!(hive::work_dir(&Env::system().unwrap()).unwrap().is_none(), "an unprotected process never copies");
    let (_t, root) = tmp();
    let env = Env::sandbox(&root, "hv1");
    let d = hive::work_dir(&env).unwrap().unwrap();
    assert_eq!(d, root.join(r"data\hive-tmp"));
    assert!(d.is_dir());
    let (old, fresh) = (d.join("old"), d.join("fresh"));
    fs::create_dir(&old).unwrap();
    fs::create_dir(&fresh).unwrap();
    let dir = fs::OpenOptions::new().access_mode(0x100).custom_flags(0x0200_0000).open(&old).unwrap(); // FILE_WRITE_ATTRIBUTES, BACKUP_SEMANTICS
    dir.set_times(fs::FileTimes::new().set_created(SystemTime::now() - Duration::from_secs(3600))).unwrap();
    drop(dir);
    hive::work_dir(&env).unwrap().unwrap();
    assert!(!old.exists(), "a stale copy is swept");
    assert!(fresh.exists(), "a fresh one is kept");
}
