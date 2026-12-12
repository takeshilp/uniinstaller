//! Portable mode (roadmap 3p, docs/portable.md): a file named `portable` beside `uniinstaller.exe` makes the window keep its own UI state in
//! `portable-data` beside the exe and install nothing. Removals, backups and history stay on this computer (docs/portable.md, D1).
//! This module holds the marker, the pure start plan and the location rule: a grant of administrator rights is allowed only when no other
//! account can change the exe, its folders or `portable-data` (docs/elevation.md).
// shortcut: only the exact name `portable` is a marker, `portable.txt` is not, upgrade: accept the extension if users trip over it.
// shortcut: a network or read-only folder refuses to start (no temporary profile), upgrade: a profile under %TEMP% if users ask for it.
// shortcut: every SID outside {the token user, SYSTEM, Administrators, TrustedInstaller, OWNER RIGHTS} counts as a writer, foreign SIDs on NTFS sticks
// included, upgrade: resolve local accounts if technicians need grants from NTFS sticks.
// shortcut: the rule applies to portable copies only (`rule_applies`), upgrade: every copy, one line, after the owner's decision (docs/portable.md Q2).
// shortcut: a profile carrying a "Domain Admins" full-control ACE reads as Shared, upgrade: trust domain admin groups if a managed machine needs grants.
// shortcut: a volume mounted in a folder is judged through its outer path components down to `X:\`, the mount point's own volume root ACL is the component's, upgrade: judge the volume root as well.
// shortcut: operations, quarantine and backups stay on the machine, only the window state travels (docs/portable.md D1), upgrade: the per-volume quarantine (roadmap 3f-7) if the owner wants them on the stick.
// shortcut: "Run as administrator" on a portable copy is not gated by the location rule and is not advised, upgrade: together with a per-machine signed install.
// shortcut: a marker placed in the installed folder makes that copy portable and the NSIS uninstall leaves `portable-data`, upgrade: delete it in the uninstall hook if anyone does this.
// shortcut: the signature AppContainer profile of a portable copy is left behind (it is a Windows profile by name), upgrade: none planned.
use crate::paths::{self, Look};
use crate::store::{BA, OW, PARENT_DANGER, SY, SdReport, TI, sd_report};
use crate::{elevation, wide};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW, GetVolumePathNameW};
use windows::core::PCWSTR;

/// The marker: a plain file with this exact name beside the exe (any content).
pub const MARKER: &str = "portable";
/// The folder beside the exe that holds the window's own state (the WebView2 profile, optionally the window place).
pub const DATA_DIR: &str = "portable-data";

/// The exe's canonical folder, when it holds a plain file `portable`. `Look::Unknown` counts as not portable (either mode is safe); `marker_look`
/// tells the caller to log it.
pub fn detect(exe: &Path) -> Option<PathBuf> {
    let dir = exe_dir(exe)?;
    (marker_look(&dir) == Look::File).then(|| dir.join(DATA_DIR))
}

pub fn marker_look(dir: &Path) -> Look {
    paths::look(&dir.join(MARKER))
}

fn exe_dir(exe: &Path) -> Option<PathBuf> {
    let exe = paths::canonical(exe).unwrap_or_else(|_| exe.to_path_buf());
    exe.parent().map(Path::to_path_buf)
}

/// The one switch of the location rule (docs/portable.md Q2): today only a portable copy is judged.
pub fn rule_applies(exe: &Path) -> bool {
    detect(exe).is_some()
}

/// Whether a grant of rights may start from this exe's place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Location {
    Private,
    /// Another account can change `path` (an ancestor, the folder, `portable-data` or the exe).
    Shared { path: String },
    /// FAT, exFAT, CDFS or UDF: no permissions to judge.
    NoAcl,
    Network,
    /// The permissions of `path` could not be read.
    Unknown { path: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A folder above the exe's folder: nobody else may delete it, re-permission it or take it over.
    Ancestor,
    /// The exe's folder and `portable-data`: also nobody else may add files or folders (DLL planting) or write to it.
    ExeDir,
    File,
}

const FILE_ADD_FILE: u32 = 0x2;
const FILE_ADD_SUBDIRECTORY: u32 = 0x4;
const GENERIC_WRITE: u32 = 0x4000_0000;
const DELETE: u32 = 0x1_0000;
const WRITE_DAC_OWNER: u32 = 0x000C_0000;
const GENERIC_ALL: u32 = 0x1000_0000;

fn danger(role: Role) -> u32 {
    match role {
        Role::Ancestor => PARENT_DANGER,
        Role::ExeDir => PARENT_DANGER | FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY | GENERIC_WRITE,
        // WRITE_DATA 0x2, APPEND 0x4
        Role::File => FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY | DELETE | WRITE_DAC_OWNER | GENERIC_ALL | GENERIC_WRITE,
    }
}

/// Pure: the first entry of `chain` that another account can change, or `Ok`. The owner must be SYSTEM, Administrators, TrustedInstaller or `me`;
/// inherit-only and deny ACEs are ignored; an allow ACE of any other SID must not hold the role's mask; an ACE of another type is refused.
pub fn judge(chain: &[(Role, SdReport)], me: &str) -> Result<(), usize> {
    let trusted = |sid: &str| [SY, BA, TI, OW, me].contains(&sid);
    for (i, (role, r)) in chain.iter().enumerate() {
        if ![SY, BA, TI, me].contains(&r.owner.as_str()) {
            return Err(i);
        }
        for a in &r.aces {
            let bad = match a.kind {
                1 => false,
                0 if a.flags & 8 != 0 || trusted(&a.sid) => false,
                0 => a.mask & danger(*role) != 0,
                _ => true,
            };
            if bad {
                return Err(i);
            }
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Vol {
    Local,
    Network,
    NoAcl,
    Unknown,
}

/// The drive type and the file system flags of the volume the exe lives on (`GetVolumePathNameW`, which also names a folder a volume is mounted in).
fn volume_kind(exe: &Path) -> Vol {
    if !paths::is_local_abs(exe) {
        return Vol::Network;
    }
    const DRIVE_REMOTE: u32 = 4;
    const FILE_PERSISTENT_ACLS: u32 = 0x8;
    let name = wide(exe.as_os_str());
    let mut root = [0u16; 1024];
    // SAFETY: `name` is NUL-terminated and `root` is a writable buffer of the stated length.
    unsafe {
        if GetVolumePathNameW(PCWSTR(name.as_ptr()), &mut root).is_err() {
            return Vol::Unknown;
        }
        if GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_REMOTE {
            return Vol::Network;
        }
        let mut flags = 0u32;
        if GetVolumeInformationW(PCWSTR(root.as_ptr()), None, None, None, Some(&mut flags), None).is_err() {
            return Vol::Unknown;
        }
        if flags & FILE_PERSISTENT_ACLS == 0 { Vol::NoAcl } else { Vol::Local }
    }
}

/// Whether a grant may start from this exe's place. I/O; `helper::launch` recomputes it on every grant. The canonical exe path is judged, so a junction in
/// the spelled path is followed here and by the launch alike.
pub fn location(exe: &Path) -> Location {
    let exe = paths::canonical(exe).unwrap_or_else(|_| exe.to_path_buf());
    match volume_kind(&exe) {
        Vol::Network => return Location::Network,
        Vol::NoAcl => return Location::NoAcl,
        Vol::Unknown => return Location::Unknown { path: exe.display().to_string() },
        Vol::Local => {}
    }
    let (Some(dir), Ok(me)) = (exe.parent(), elevation::user_sid()) else { return Location::Unknown { path: exe.display().to_string() } };
    // The exe, `portable-data` (when it exists), the folder, then every path component down to the drive root `X:\`.
    let mut items: Vec<(Role, PathBuf)> = vec![(Role::File, exe.clone())];
    let data = dir.join(DATA_DIR);
    match paths::look(&data) {
        Look::Absent => {}
        Look::Unknown => return Location::Unknown { path: data.display().to_string() },
        _ => items.push((Role::ExeDir, data)),
    }
    items.push((Role::ExeDir, dir.to_path_buf()));
    items.extend(dir.ancestors().skip(1).map(|a| (Role::Ancestor, a.to_path_buf())));
    let mut chain = Vec::with_capacity(items.len());
    for (role, p) in &items {
        match sd_report(p) {
            Ok(r) => chain.push((*role, r)),
            Err(_) => return Location::Unknown { path: p.display().to_string() },
        }
    }
    match judge(&chain, &me) {
        Ok(()) => Location::Private,
        Err(i) => Location::Shared { path: items[i].1.display().to_string() },
    }
}

// ---------- the start plan ----------

/// What the start probe found beside the exe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Ok,
    Network,
    ReadOnly,
}

/// Why a portable start is refused (a native box, then exit 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refuse {
    Network,
    ReadOnly,
}

/// What `main()` does, decided by a pure function so that a table can test it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartPlan {
    pub refuse: Option<Refuse>,
    pub data_dir: Option<PathBuf>,
    /// The window is built inside `setup` with its own data directory instead of by the config.
    pub build_in_setup: bool,
    pub window_state_plugin: bool,
    /// The Explorer menu's pipe server and hand-off.
    pub open_server: bool,
    /// The update commands and the automatic check.
    pub updates: bool,
}

pub fn plan(detected: Option<PathBuf>, probe: Probe) -> StartPlan {
    let Some(data) = detected else {
        return StartPlan { refuse: None, data_dir: None, build_in_setup: false, window_state_plugin: true, open_server: true, updates: true };
    };
    let refuse = match probe {
        Probe::Ok => None,
        Probe::Network => Some(Refuse::Network),
        Probe::ReadOnly => Some(Refuse::ReadOnly),
    };
    StartPlan { refuse, data_dir: Some(data), build_in_setup: true, window_state_plugin: false, open_server: false, updates: false }
}

/// Network (by the exe's volume) or read-only (create `portable-data`, then create and delete `.probe` in it).
pub fn probe(exe: &Path, data_dir: &Path) -> Probe {
    let exe = paths::canonical(exe).unwrap_or_else(|_| exe.to_path_buf());
    if volume_kind(&exe) == Vol::Network {
        return Probe::Network;
    }
    let ok = (|| -> std::io::Result<()> {
        match std::fs::create_dir(data_dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let probe = data_dir.join(".probe");
        std::fs::write(&probe, b"")?;
        std::fs::remove_file(&probe)
    })();
    if ok.is_ok() { Probe::Ok } else { Probe::ReadOnly }
}

// ---------- the window place (optional, docs/portable.md) ----------

/// `portable-data\window.json`: where the window was last closed, in physical pixels. Our own file, read leniently: anything unusable means the defaults.
pub const WINDOW_FILE: &str = "window.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowPlace {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    #[serde(default)]
    pub maximized: bool,
}

/// A place a person could have made: a size from a small window to a very large screen and a corner not absurdly far away.
pub fn parse_place(text: &str) -> Option<WindowPlace> {
    let p: WindowPlace = serde_json::from_str(text).ok()?;
    ((200..=16384).contains(&p.w) && (200..=16384).contains(&p.h) && (-32768..=32767).contains(&p.x) && (-32768..=32767).contains(&p.y)).then_some(p)
}

/// The saved place of `data_dir`, if there is a usable one (a file over 4 KB is not ours).
pub fn read_place(data_dir: &Path) -> Option<WindowPlace> {
    let path = data_dir.join(WINDOW_FILE);
    (std::fs::metadata(&path).ok()?.len() <= 4096).then(|| std::fs::read_to_string(&path).ok()).flatten().and_then(|t| parse_place(&t))
}

/// Writes the place through a temp file and a rename. Best effort for the caller: a failure only loses the place.
pub fn write_place(data_dir: &Path, place: &WindowPlace) -> std::io::Result<()> {
    let tmp = data_dir.join(format!("{WINDOW_FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec(place).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, data_dir.join(WINDOW_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Ace, report_from_sddl};

    const ME: &str = "S-1-5-21-1-2-3-1001";
    const OTHER: &str = "S-1-5-21-1-2-3-1004";

    // Measured with Get-Acl on the owner's machine (2026-12-12); the account SIDs are replaced by the placeholders above.
    const C_ROOT: &str = "O:S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464D:PAI(A;;LC;;;AU)(A;OICIIO;SDGXGWGR;;;AU)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)(A;;0x1000a1;;;S-1-15-3-65536-1888954469-739942743-1668119174-2468466756-4239452838-1296943325-355587736-700089176)";
    const USERS: &str = "O:SYD:PAI(A;OICIIO;GXGR;;;WD)(A;;0x1200a9;;;WD)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200a9;;;BU)(A;OICIIO;GXGR;;;BU)(A;;0x100021;;;S-1-15-3-65536-4045685566-1323397456-4055816110-285687253-194181-4019357623-1925838800-191844675)";
    const PROFILE: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;S-1-5-21-1-2-3-1001)(A;;0x100020;;;S-1-15-3-65536-599108337-2355189375-1353122160-3480128286-3345335107-485756383-4087318168-230526575)";
    const APPDATA: &str = "O:S-1-5-21-1-2-3-1001D:AI(A;OICI;0x1200a9;;;S-1-5-21-1-2-3-1004)(A;OICIID;FA;;;SY)(A;OICIID;FA;;;BA)(A;OICIID;FA;;;S-1-5-21-1-2-3-1001)";
    const LOCAL: &str = "O:S-1-5-21-1-2-3-1001D:(A;;LO;;;S-1-5-21-1-2-3-1005)(A;;LO;;;S-1-5-21-1-2-3-1006)(A;OICIID;0x1200a9;;;S-1-5-21-1-2-3-1004)(A;OICIID;FA;;;SY)(A;OICIID;FA;;;BA)(A;OICIID;FA;;;S-1-5-21-1-2-3-1001)";
    const APP_DIR: &str = "O:S-1-5-21-1-2-3-1001D:AI(A;OICIID;0x1200a9;;;S-1-5-21-1-2-3-1004)(A;OICIID;FA;;;SY)(A;OICIID;FA;;;BA)(A;OICIID;FA;;;S-1-5-21-1-2-3-1001)";
    const APP_EXE: &str = "O:S-1-5-21-1-2-3-1001D:AI(A;ID;0x1200a9;;;S-1-5-21-1-2-3-1004)(A;ID;FA;;;SY)(A;ID;FA;;;BA)(A;ID;FA;;;S-1-5-21-1-2-3-1001)";
    const D_ROOT: &str = "O:SYD:(A;OICIIO;SDGXGWGR;;;AU)(A;;0x1301bf;;;AU)(A;;FA;;;SY)(A;OICIIO;GA;;;SY)(A;OICIIO;GA;;;BA)(A;;FA;;;BA)(A;;0x1200a9;;;BU)(A;OICIIO;GXGR;;;BU)";
    const D_DIR: &str = "O:S-1-5-21-1-2-3-1001D:(A;ID;FA;;;BA)(A;OICIIOID;GA;;;BA)(A;ID;FA;;;SY)(A;OICIIOID;GA;;;SY)(A;ID;0x1301bf;;;AU)(A;OICIIOID;SDGXGWGR;;;AU)(A;ID;0x1200a9;;;BU)(A;OICIIOID;GXGR;;;BU)";

    fn r(sddl: &str) -> SdReport {
        report_from_sddl(sddl)
    }

    /// The installed chain: exe, folder, then the ancestors up to the drive root.
    fn installed() -> Vec<(Role, SdReport)> {
        vec![
            (Role::File, r(APP_EXE)),
            (Role::ExeDir, r(APP_DIR)),
            (Role::Ancestor, r(LOCAL)),
            (Role::Ancestor, r(APPDATA)),
            (Role::Ancestor, r(PROFILE)),
            (Role::Ancestor, r(USERS)),
            (Role::Ancestor, r(C_ROOT)),
        ]
    }

    #[test]
    fn judge_table() {
        assert_eq!(judge(&installed(), ME), Ok(()), "the installed chain is Private");
        // `D:\5Claude\x`: AU holds DELETE and FILE_DELETE_CHILD on the folder, and on the drive root
        let on_d = vec![(Role::File, r(APP_EXE)), (Role::ExeDir, r(D_DIR)), (Role::Ancestor, r(D_ROOT))];
        assert_eq!(judge(&on_d, ME), Err(1), "the folder is the first Shared entry");
        assert_eq!(judge(&on_d[2..], ME), Err(0), "so is the drive root");
        let with = |i: usize, f: &dyn Fn(&mut SdReport)| {
            let mut c = installed();
            f(&mut c[i].1);
            judge(&c, ME)
        };
        let ace = |kind: u8, flags: u8, mask: u32, sid: &str| Ace { kind, flags, mask, sid: sid.into() };
        assert_eq!(with(2, &|x| x.owner = OTHER.into()), Err(2), "a foreign owner");
        assert_eq!(with(2, &|x| x.owner = TI.into()), Ok(()), "TrustedInstaller may own a folder");
        // AU 0x4 (FILE_ADD_SUBDIRECTORY) is the measured `C:\` ACE: fine on an ancestor, refused on the exe's folder
        assert_eq!(with(6, &|x| x.aces.push(ace(0, 0, 0x4, "S-1-5-11"))), Ok(()));
        assert_eq!(with(1, &|x| x.aces.push(ace(0, 0, 0x4, "S-1-5-11"))), Err(1));
        assert_eq!(with(1, &|x| x.aces.push(ace(0, 0, 0x2, "S-1-5-32-545"))), Err(1), "FILE_ADD_FILE in the exe's folder plants a DLL");
        assert_eq!(with(1, &|x| x.aces.push(ace(0, 3, 0x4000_0000, "S-1-1-0"))), Err(1), "GENERIC_WRITE for Everyone");
        assert_eq!(with(0, &|x| x.aces.push(ace(0, 0, 0x2, "S-1-5-32-545"))), Err(0), "write on the file");
        assert_eq!(with(0, &|x| x.aces.push(ace(0, 0, 0x4, "S-1-5-32-545"))), Err(0), "append on the file");
        assert_eq!(with(0, &|x| x.aces.push(ace(0, 0, 0x1200a9, "S-1-5-32-545"))), Ok(()), "read and execute is fine");
        assert_eq!(with(1, &|x| x.aces.push(ace(0, 0xB, 0x1F_01FF, "S-1-5-32-545"))), Ok(()), "inherit-only applies to children");
        assert_eq!(with(1, &|x| x.aces.push(ace(1, 3, 0x1F_01FF, "S-1-5-32-545"))), Ok(()), "a deny ACE is no way in");
        assert_eq!(with(1, &|x| x.aces.push(ace(5, 0, 0, ""))), Err(1), "an ACE of another type is refused");
        assert_eq!(with(3, &|x| x.aces.push(ace(0, 0, 0x40, "S-1-5-32-545"))), Err(3), "FILE_DELETE_CHILD on an ancestor");
        assert_eq!(with(3, &|x| x.aces.push(ace(0, 0, 0x40000, "S-1-5-32-545"))), Err(3), "WRITE_DAC on an ancestor");
        assert_eq!(with(3, &|x| x.aces.push(ace(0, 0, 0x1F_01FF, ME))), Ok(()), "the user's own full control");
        assert_eq!(with(3, &|x| x.aces.push(ace(0, 0, 0x1F_01FF, OW))), Ok(()), "OWNER RIGHTS");
        assert_eq!(with(3, &|x| x.aces.push(ace(0, 0, 0x1F_01FF, "S-1-5-83-0"))), Err(3), "a foreign SID is a writer");
        // an AppContainer ACE with read and execute is the measured profile
        assert_eq!(with(4, &|x| x.aces.push(ace(0, 0, 0x1200a9, "S-1-15-3-1024-1"))), Ok(()));
        // `portable-data` is judged like the folder: a Shared one under a Private exe folder refuses
        let mut c = installed();
        let mut shared = r(APP_DIR);
        shared.aces.push(ace(0, 3, 0x1301bf, "S-1-5-11"));
        c.insert(1, (Role::ExeDir, shared));
        assert_eq!(judge(&c, ME), Err(1));
        // a Shared component above a Private mount-point folder refuses (the mount point's ancestors are judged too)
        let mount = vec![(Role::File, r(APP_EXE)), (Role::ExeDir, r(APP_DIR)), (Role::Ancestor, r(APP_DIR)), (Role::Ancestor, r(D_ROOT))];
        assert_eq!(judge(&mount, ME), Err(3));
    }

    fn temp_exe(root: &Path) -> PathBuf {
        let dir = root.join("Uni");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("uniinstaller.exe"), b"MZ").unwrap();
        dir.join("uniinstaller.exe")
    }

    #[test]
    fn detect_table() {
        let t = tempfile::tempdir().unwrap();
        let exe = temp_exe(t.path());
        let dir = exe.parent().unwrap().to_path_buf();
        let canon = paths::canonical(&dir).unwrap();
        assert_eq!(detect(&exe), None, "no marker");
        assert!(!rule_applies(&exe));
        std::fs::create_dir(dir.join(MARKER)).unwrap();
        assert_eq!(detect(&exe), None, "a folder of that name does not count");
        std::fs::remove_dir(dir.join(MARKER)).unwrap();
        std::fs::write(dir.join("portable.txt"), b"").unwrap();
        assert_eq!(detect(&exe), None, "portable.txt does not count");
        std::fs::write(dir.join(MARKER), b"anything").unwrap();
        assert_eq!(detect(&exe), Some(canon.join(DATA_DIR)), "any content, answered in canonical form");
        assert!(rule_applies(&exe));
        assert_eq!(detect(&dir.join("..").join("Uni").join("uniinstaller.exe")), Some(canon.join(DATA_DIR)), "a spelled path is canonicalised");
    }

    #[test]
    fn plan_table() {
        let data = || Some(PathBuf::from(r"C:\Portable\portable-data"));
        let off = plan(None, Probe::Ok);
        assert_eq!(off, plan(None, Probe::Network), "no marker: the probe is not even looked at");
        assert!(off.refuse.is_none() && off.data_dir.is_none() && !off.build_in_setup && off.window_state_plugin && off.open_server && off.updates);
        let on = plan(data(), Probe::Ok);
        assert!(on.refuse.is_none() && on.data_dir == data() && on.build_in_setup && !on.window_state_plugin && !on.open_server && !on.updates);
        assert_eq!(plan(data(), Probe::Network).refuse, Some(Refuse::Network));
        assert_eq!(plan(data(), Probe::ReadOnly).refuse, Some(Refuse::ReadOnly));
    }

    #[test]
    fn probe_writes_and_cleans_up() {
        let t = tempfile::tempdir().unwrap();
        let exe = temp_exe(t.path());
        let data = exe.parent().unwrap().join(DATA_DIR);
        assert_eq!(probe(&exe, &data), Probe::Ok);
        assert!(data.is_dir() && !data.join(".probe").exists(), "the folder stays, the probe file goes");
        assert_eq!(probe(&exe, &data), Probe::Ok, "an existing folder is fine");
        // a file where the folder should be: not writable
        let bad = t.path().join("blocked");
        std::fs::write(&bad, b"").unwrap();
        assert_eq!(probe(&exe, &bad), Probe::ReadOnly);
    }

    /// A scratch folder in the profile's local app data: %TEMP% is not used because it is writable by other accounts on the owner's machine (measured).
    fn scratch() -> tempfile::TempDir {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        tempfile::Builder::new().prefix("uni-portable-test").tempdir_in(local).unwrap()
    }

    fn icacls(path: &Path, grant: &str) {
        let out = std::process::Command::new("icacls").arg(path).args(["/grant", grant]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    }

    /// A scratch folder in the profile is Private (when the machine's own chain is: a CI runner may differ, then the test says so and stops).
    #[test]
    fn location_real_temp() {
        let t = scratch();
        let exe = temp_exe(t.path());
        std::fs::write(exe.parent().unwrap().join(MARKER), b"").unwrap();
        if location(&exe) != Location::Private {
            eprintln!("skipped: the scratch chain is not Private here ({:?})", location(&exe));
            return;
        }
        // Builtin Users may modify the folder itself (CI = this container only, no inheritance to the exe)
        icacls(exe.parent().unwrap(), "*S-1-5-32-545:(CI)M");
        let dir = paths::canonical(exe.parent().unwrap()).unwrap().display().to_string();
        assert_eq!(location(&exe), Location::Shared { path: dir });
        // a missing exe's place still gives an answer, never a panic
        let _ = location(&t.path().join("nope").join("x.exe"));
    }

    /// Moving a folder keeps the ACEs it inherited at its old place, so the docs say "copy, do not move".
    #[test]
    fn moved_folder_keeps_its_aces() {
        let (a, b) = (scratch(), scratch());
        let probe_exe = temp_exe(b.path());
        if location(&probe_exe) != Location::Private {
            eprintln!("skipped: the scratch chain is not Private here");
            return;
        }
        icacls(a.path(), "*S-1-5-32-545:(OI)(CI)M");
        let exe = temp_exe(a.path());
        let moved = b.path().join("Moved");
        std::fs::rename(exe.parent().unwrap(), &moved).unwrap();
        let loc = location(&moved.join("uniinstaller.exe"));
        assert!(matches!(loc, Location::Shared { .. }), "the moved folder still carries Modify for Users: {loc:?}");
    }

    #[test]
    fn location_json() {
        let j = |l: Location| serde_json::to_string(&l).unwrap();
        assert_eq!(j(Location::Private), r#"{"kind":"private"}"#);
        assert_eq!(j(Location::Shared { path: "D:\\x".into() }), r#"{"kind":"shared","path":"D:\\x"}"#);
        assert_eq!(j(Location::NoAcl), r#"{"kind":"noAcl"}"#);
        assert_eq!(j(Location::Unknown { path: "p".into() }), r#"{"kind":"unknown","path":"p"}"#);
    }

    #[test]
    fn window_place_is_read_leniently() {
        let ok = WindowPlace { x: -1200, y: 40, w: 1180, h: 800, maximized: true };
        assert_eq!(parse_place(r#"{"x":-1200,"y":40,"w":1180,"h":800,"maximized":true}"#), Some(ok));
        assert_eq!(parse_place(r#"{"x":1,"y":2,"w":900,"h":620}"#), Some(WindowPlace { x: 1, y: 2, w: 900, h: 620, maximized: false }), "maximized defaults to false");
        for bad in ["", "{", "null", "[]", r#"{"x":1}"#, r#"{"x":"a","y":2,"w":900,"h":620}"#, r#"{"x":1,"y":2,"w":10,"h":620}"#, r#"{"x":1,"y":2,"w":900,"h":99999}"#, r#"{"x":99999,"y":2,"w":900,"h":620}"#, r#"{"x":1,"y":2,"w":-900,"h":620}"#] {
            assert_eq!(parse_place(bad), None, "{bad:?}");
        }
        let t = tempfile::tempdir().unwrap();
        assert_eq!(read_place(t.path()), None, "no file");
        write_place(t.path(), &ok).unwrap();
        assert_eq!(read_place(t.path()), Some(ok), "written and read back");
        assert!(!t.path().join("window.json.tmp").exists(), "the temp file is renamed away");
        std::fs::write(t.path().join(WINDOW_FILE), vec![b' '; 5000]).unwrap();
        assert_eq!(read_place(t.path()), None, "a big file is not ours");
        std::fs::write(t.path().join(WINDOW_FILE), b"garbage").unwrap();
        assert_eq!(read_place(t.path()), None);
    }
}
